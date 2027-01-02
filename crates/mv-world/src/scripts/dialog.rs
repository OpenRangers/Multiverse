//! Разговор скрипта и тексты: `SkipGreeting`, `DChange`, `DText`, `DAddText`, `DAdd`,
//! `DAnswer` — в буфер разговора [`DialogBuf`]; `CT` (тексты `Lang.dat`, подложенные загрузчиком), `Format`, `Name`,
//! `ShortName`, `GroupToShip`, `Ether`, `EtherState`, `Tips` — в любом коде.
//!
//! `DAdd(k)` исполняет код текста ответа `k` сразу, по месту вызова (как вложенный код `ChangeState`), с номером
//! текущего ответа `k`; `DAnswer` внутри него привязывает ответ к `k`.
//!
//! `Name` корабля — полное имя (вид + имя), `ShortName` — собственное. `Tips` — только клиент, мир не меняет.

use super::{Host, REF_MASK, REF_PLANET, REF_SHIP, REF_STAR};
use mv_script::Value;

/// Обычные ответы и вставки реплики идут в порядке вызовов DAnswer и InjectAnswer.
#[derive(Clone, Debug, PartialEq)]
pub enum DialogChoice {
    Answer(u32, String),
    Inject(Box<crate::talk::third::Inject>),
}

/// Буфер разговора скрипта: номер реплики (−1 — не поставлена), текст, ответы,
/// номер текущего ответа (`DAdd`), «пропустить приветствие».
#[derive(Clone, Debug, PartialEq)]
pub struct DialogBuf {
    pub reply: i32,
    pub text: String,
    pub answers: Vec<DialogChoice>,
    /// Правила `AddDialogBlock`, стоявшие в миг добавления каждого из `answers`.
    pub rules: Vec<crate::talk::third::BlockRules>,
    pub current: u32,
    pub skip: bool,
}

impl Default for DialogBuf {
    fn default() -> Self {
        DialogBuf {
            reply: -1,
            text: String::new(),
            answers: Vec::new(),
            rules: Vec::new(),
            current: 0,
            skip: false,
        }
    }
}

/// `<clr>` → жёлтый, `<clrEnd>` → конец цвета.
fn colorize(s: &str) -> String {
    s.replace("<clr>", "<color=255,240,100>")
        .replace("<clrEnd>", "</color>")
}

/// Значение как текст (подстановки `Format`).
fn text_of(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Int(x) => x.to_string(),
        Value::Dword(x) => x.to_string(),
        Value::Float(x) => mv_script::value::float_text(*x),
        _ => String::new(),
    }
}

impl Host<'_> {
    /// Вызовы разговора и текстов; `None` — не отсюда.
    pub(super) fn dialog_api(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        let s = |i: usize| a.get(i).map(text_of).unwrap_or_default();
        Some(match name {
            "CT" => {
                let key = s(0);
                // Моды перебирают блок Lang с помощью ArrayDim и GetVariableName.
                // Одноаргументный CT по-прежнему возвращает текст с подстановками.
                if let [_, Value::Empty | Value::Array(_)] = a {
                    let (count, cells) = super::api2_p3::config_array(&self.w.cfg_lang, &key);
                    self.w.script_out.push((1, cells));
                    return Some(Value::Int(count));
                }
                // Многострочный ключ лежит частями `ключ:0`, `ключ:1`… — склейка через перевод строки, как
                // `World::lines`.
                // Инициализатор AutoSearch запрашивает в CT также необязательные
                // параметры шаблонов. Не все они входят в словарь реплик.
                if key.starts_with("MicroModuls.") && self.w.cfg_lang.block("MicroModuls").is_some()
                {
                    return Some(Value::Str(
                        self.w.cfg_lang.get(&key).unwrap_or_default().to_owned(),
                    ));
                }
                match self.w.lines_opt(&key) {
                    Some(t) => {
                        let t = t.replace("<Player>", &crate::talk::yellow(&self.player_name()));
                        let t = if t.contains("<PlayerFull>") {
                            let me = super::script_player(self.w);
                            let full = me.map(|s| self.w.full_ship_name(s)).unwrap_or_default();
                            t.replace("<PlayerFull>", &crate::talk::yellow(&full))
                        } else {
                            t
                        };
                        Value::Str(t.replace("\n ", "\n"))
                    }
                    // Ключа нет — пустая строка: в таблицах модов она включает запасной вариант.
                    None => Value::Str(self.w.cfg_lang.get(&key).unwrap_or_default().to_owned()),
                }
            }
            "Format" => Value::Str(self.format(a)),
            "Name" => Value::Str(self.name_of(a.first(), true)),
            "ShortName" => Value::Str(self.name_of(a.first(), false)),
            "GroupToShip" => {
                // Первый не игрок, в партии — не человек; только игроки — первый из них.
                let g = Self::arg_i(a, 0) as i32;
                let list = self.rec().map_or_else(Vec::new, |r| {
                    let of = r.ships.iter().filter(|x| x.group == g);
                    of.map(|x| x.ship).collect()
                });
                let human = |id: &u32| {
                    let s = self.w.ships.get(id);
                    s.is_some_and(|s| s.human || self.w.is_player_ship(s))
                };
                let first = list.iter().find(|id| !human(id)).or(list.first());
                first.map_or(Value::Dword(0), |id| Value::Dword(REF_SHIP | id))
            }
            "Ether" => self.ether(None, a),
            "EtherState" => {
                let key = s(0);
                let ship = super::script_player(self.w);
                let kind = ship
                    .and_then(|sid| self.w.ships.get(&sid))
                    .and_then(|x| x.ai.messages.iter().find(|m| m.key == key))
                    // Пузыря нет — −1: моды пишут `~EtherState(ключ)`.
                    .map_or(-1, |m| i32::from(m.kind));
                Value::Int(kind)
            }
            _ => return self.dialog_calls(name, a),
        })
    }

    /// Вызовы буфера разговора; вне разговора — строка в журнал.
    fn dialog_calls(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        if !matches!(
            name,
            "SkipGreeting" | "DChange" | "DText" | "DAddText" | "DAdd" | "DAnswer"
        ) {
            return None;
        }
        let code = self.code.clone();
        let Some(buf) = self.dialog.as_mut() else {
            self.log(format!("{name} вне разговора"));
            return Some(Value::Empty);
        };
        let text = a.first().map(text_of).unwrap_or_default();
        match name {
            "SkipGreeting" => buf.skip = true,
            "DChange" => buf.reply = Self::arg_i(a, 0) as i32,
            "DText" => buf.text = colorize(&text),
            "DAddText" => buf.text.push_str(&colorize(&text)),
            "DAnswer" => {
                buf.answers.push(DialogChoice::Answer(buf.current, text));
                buf.rules.push(self.w.dialog_blocks.clone());
            }
            _ => {
                let k = Self::arg_i(a, 0);
                buf.current = k as u32;
                match usize::try_from(k)
                    .ok()
                    .and_then(|k| code.answer_text.get(k))
                {
                    Some(c) => self.pending_code.push(c.clone()),
                    None => self.log(format!("DAdd({k}): нет ответа")),
                }
            }
        }
        Some(Value::Empty)
    }

    /// Имя корабля игрока скриптов.
    fn player_name(&self) -> String {
        super::script_player(self.w)
            .and_then(|s| self.w.ships.get(&s))
            .map(|s| s.name.clone())
            .unwrap_or_default()
    }

    /// `Format(текст, метка1, значение1, … [, цвет])`: есть пары — каждая метка заменяется
    /// значением в цвете (по умолчанию жёлтый; нечётный последний аргумент — свой цвет `"r,g,b"`, пустой — без цвета);
    /// пар нет — разворачиваются `<br>`, `<ll>`, `<Player>` жёлтым.
    fn format(&self, a: &[Value]) -> String {
        let mut out = a.first().map(text_of).unwrap_or_default();
        let rest = &a[1.min(a.len())..];
        if rest.is_empty() {
            return crate::talk::prep_text(&out)
                .replace("<Player>", &crate::talk::yellow(&self.player_name()));
        }
        let color = if rest.len() % 2 == 1 {
            rest.last().map(text_of).unwrap_or_default()
        } else {
            "255,240,100".to_string()
        };
        for [tag, v] in rest.as_chunks::<2>().0 {
            let v = text_of(v);
            let v = if color.is_empty() {
                v
            } else {
                format!("<color={color}>{v}</color>")
            };
            let tag = text_of(tag);
            // Метка в одну букву и длинное значение умножали бы текст без предела.
            if out.len() + out.matches(&tag).count() * v.len() > 1 << 20 {
                break;
            }
            out = out.replace(&tag, &v);
        }
        out
    }

    /// Имена объектов без цвета (scr_dialog, «Имена объектов»).
    fn name_of(&mut self, v: Option<&Value>, full: bool) -> String {
        if full && let Some(id) = self.item_of3(v) {
            let item = self
                .w
                .ai
                .space_gear
                .get(&id)
                .cloned()
                .or_else(|| self.item_for_text(id));
            return item
                .map(|i| super::api17::delete_tags(&self.w.item_name(&i)))
                .unwrap_or_default();
        }
        let Some(Value::Dword(x)) = v else {
            return String::new();
        };
        let (kind, id) = (x & REF_MASK, x & !REF_MASK);
        let w = &*self.w;
        match kind {
            // `Name` корабля и станции — полное имя (вид + имя), `ShortName` — собственное.
            REF_SHIP if full => w.ships.get(&id).map(|_| w.full_ship_name(id)),
            REF_SHIP => w.ships.get(&id).map(|s| s.name.clone()),
            REF_PLANET => w.planets.get(&id).map(|p| p.name.clone()),
            REF_STAR => w.stars.get(&id).map(|s| s.name.clone()),
            super::api_more2::REF_CON if full => {
                w.ai.constellations
                    .iter()
                    .position(|c| c.id == id)
                    .map(|i| w.lines(&format!("Constellations.Name.{}", i + 1)))
            }
            _ => None,
        }
        .unwrap_or_default()
    }

    /// `Ether(вид, ключ, текст [, объект1, объект2, объект3])` и `CustomEther` с картинкой `pic` — сообщение игроку
    /// скриптов: завести или обновить по ключу; объект `n` — цель в слот `n` кораблей
    /// или планет, незаданные слоты прежние; вид 1, где игрок среди кораблей, — сразу вид 10.
    /// Итог — 1, а без сообщения 0: объект 1 = 0, или вид 1 / 10 с объектом не в звезде игрока.
    pub(super) fn ether(&mut self, pic: Option<String>, a: &[Value]) -> Value {
        let none = Value::Int(0);
        let kind = Self::arg_i(a, 0).clamp(0, 255) as u8;
        let key = a.get(1).map(text_of).unwrap_or_default();
        let text = a.get(2).map(text_of).unwrap_or_default();
        let Some(sid) = super::script_player(self.w) else {
            return none;
        };
        if let Some(o) = a.get(3) {
            if o.as_i64() == 0 {
                return none;
            }
            let open = |s: &&crate::model::Ship| s.in_space() && s.docked.is_none();
            let here = self.w.ships.get(&sid).filter(open).map(|s| s.star);
            let near = match o {
                Value::Dword(x) if x & REF_MASK == REF_SHIP => {
                    (self.w.ships.get(&(x & !REF_MASK)).filter(open)).map(|s| s.star)
                }
                Value::Dword(x) if x & REF_MASK == REF_PLANET => {
                    self.w.planets.get(&(x & !REF_MASK)).map(|p| p.star)
                }
                _ => None,
            };
            if matches!(kind, 1 | 10) && (here.is_none() || here != near) {
                return none;
            }
        }
        let (mut ships, mut planets) = ([0u32; 3], [0u32; 3]);
        for (n, v) in a.iter().skip(3).take(3).enumerate() {
            if let Value::Dword(x) = v {
                match x & REF_MASK {
                    REF_SHIP => ships[n] = x & !REF_MASK,
                    REF_PLANET => planets[n] = x & !REF_MASK,
                    _ => {}
                }
            }
        }
        let shown = if kind == 1 && ships.contains(&sid) {
            10
        } else {
            kind
        };
        let day = self.w.day as i32;
        let Some(i) = self.w.upsert_message(sid, &key, shown, day, text) else {
            return none;
        };
        if let Some(m) = (self.w.ships.get_mut(&sid)).and_then(|s| s.ai.messages.get_mut(i)) {
            for n in 0..3 {
                if ships[n] != 0 {
                    m.ships[n] = ships[n];
                }
                if planets[n] != 0 {
                    m.planets[n] = planets[n];
                }
            }
            if let Some(pic) = pic {
                m.pic = pic;
            }
        }
        // Ключ вида 3 — в список эфира скрипта: при снятии скрипта его «текущие задания» станут «проваленными».
        if kind == 3
            && let Some(rec) = self.w.ai.scripts.scripts.get_mut(self.script)
            && !key.is_empty()
            && !rec.ether.iter().any(|(k, _)| *k == key)
        {
            rec.ether.push((key, i32::from(kind)));
        }
        Value::Int(1)
    }
}
