//! Особые сведения корабля: записи скриптов у любого корабля, по порядку
//! добавления, — вид (имя блока `ShipInfo.AddInfo.CustomInfos.<вид>` в `Lang.dat`), описание, три числа, три строки,
//! признак «к удалению». Код действия вида — пункт 2 цепочки рассылки кораблю (`events.rs`), `CurInfo()` — сведения,
//! чей код исполняется.
//!
//! «Кто» у функций — строка (первая запись этого вида), ссылка на запись (число больше 10 000, не −1; её вернул
//! `ShipAddCustomShipInfo`) или номер с 0; записи «к удалению» функции не видят, кроме чтения и записи описания, `Data` и
//! `TextData` ([`find_marked`]). Удаление только помечает запись — из
//! списка она уходит в начале рассылки кораблю вне событий и при записи слепка.
//!
//! Решение движка: ссылка — номер записи из счётчика мира (`AiWorld::last_info`, от 10 001), а не адрес записи.

use super::*;
use serde::{Deserialize, Serialize};

/// Особые сведения корабля.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomInfo {
    /// Ссылка на запись (больше 10 000); в сейве её нет — раздаётся при загрузке.
    #[serde(default)]
    pub id: u32,
    /// Вид — имя блока `ShipInfo.AddInfo.CustomInfos.<вид>`.
    pub kind: String,
    /// Описание; пустое — строка `Description` блока вида.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub desc: String,
    #[serde(default)]
    pub data: [i32; 3],
    #[serde(default)]
    pub texts: [String; 3],
    /// Помечена к удалению: функции и события её не видят.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
}

/// Слепок без помеченных к удалению.
pub(crate) fn ser_infos<S: serde::Serializer>(v: &[CustomInfo], s: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    let mut seq = s.serialize_seq(None)?;
    for i in v.iter().filter(|i| !i.deleted) {
        seq.serialize_element(i)?;
    }
    seq.end()
}

/// Наименьшая ссылка на запись.
const FIRST_REF: u32 = 10_001;

impl World {
    /// Новая ссылка на запись сведений.
    pub(crate) fn new_info_ref(&mut self) -> u32 {
        self.ai.last_info = self.ai.last_info.max(FIRST_REF - 1) + 1;
        self.ai.last_info
    }

    /// Есть ли у вида сведений блок в `Lang.dat` (хоть одна строка `ShipInfo.AddInfo.CustomInfos.<вид>.…`).
    pub(crate) fn info_kind_known(&self, kind: &str) -> bool {
        let pre = format!("{}.", events::info_block(kind));
        self.ai
            .texts
            .range(pre.clone()..)
            .next()
            .is_some_and(|(k, _)| k.starts_with(&pre))
            || self.act_blocks.contains_key(&events::info_block(kind))
    }

    /// У вида есть строка `StatusEffect` — сведения дают строку состояния в карточке корабля (`Data1 ≥ 1`).
    pub(crate) fn info_status_text(&self, info: &CustomInfo) -> Option<String> {
        if info.deleted || info.data[0] < 1 {
            return None;
        }
        self.lines_opt(&format!("{}.StatusEffect", events::info_block(&info.kind)))
    }

    /// Строки панели доп. сведений экрана корабля `ship`:
    /// ссылка сведений, название (`Name` блока), описание с подстановками `<Data1>`…`<TextData3>` жёлтым, значок (`Icon`).
    /// Описание `NoShow` и помеченные к удалению — без строки.
    pub fn info_lines(&self, ship: ShipId) -> Vec<(u32, String, String, String)> {
        let Some(s) = self.ships.get(&ship) else {
            return Vec::new();
        };
        let block = |i: &CustomInfo, key: &str| {
            self.ai
                .texts
                .get(&format!("{}.{key}", events::info_block(&i.kind)))
                .cloned()
                .unwrap_or_default()
        };
        s.ai.infos
            .iter()
            .filter(|i| !i.deleted)
            .filter_map(|i| {
                let desc = self.info_description(i);
                if desc == "NoShow" {
                    return None;
                }
                // Подстановки — и в названии, и в описании.
                let subst = |mut t: String| {
                    for (k, v) in i.data.iter().enumerate() {
                        t = t.replace(
                            &format!("<Data{}>", k + 1),
                            &crate::talk::yellow(&v.to_string()),
                        );
                    }
                    for (k, v) in i.texts.iter().enumerate() {
                        t = t.replace(&format!("<TextData{}>", k + 1), &crate::talk::yellow(v));
                    }
                    t
                };
                Some((i.id, subst(block(i, "Name")), subst(desc), block(i, "Icon")))
            })
            .collect()
    }

    /// Описание сведений: своё или строка `Description` блока вида; нет обеих — пусто.
    pub(crate) fn info_description(&self, info: &CustomInfo) -> String {
        if !info.desc.is_empty() {
            return info.desc.clone();
        }
        // Описание бывает в несколько строк (диски `ExpProgramsNPC`) — тогда это части `Description:0`, `:1`….
        self.lines_opt(&format!("{}.Description", events::info_block(&info.kind)))
            .unwrap_or_default()
    }

    /// Убрать записи, у вида которых нет блока в `Lang.dat`, — после того как
    /// загрузчик подложил тексты; строка в журнал скриптов на каждую.
    pub fn drop_unknown_infos(&mut self) {
        let mut gone = Vec::new();
        let kinds: Vec<(ShipId, String)> = self
            .ships
            .values()
            .flat_map(|s| s.ai.infos.iter().map(move |i| (s.id, i.kind.clone())))
            .collect();
        for (sid, kind) in kinds {
            if !self.info_kind_known(&kind) {
                if let Some(s) = self.ships.get_mut(&sid) {
                    s.ai.infos.retain(|i| i.kind != kind);
                }
                gone.push(format!(
                    "сведения корабля {sid}: вида {kind} нет в Lang.dat — убраны"
                ));
            }
        }
        self.script_log.extend(gone);
    }
}

/// То же у описания, `Data` и `TextData`: помеченную к удалению, пока она в списке, берёт ссылка, а строка вида — только
/// последнюю запись списка, когда непомеченных этого вида нет.
fn find_marked(list: &[CustomInfo], who: &Value) -> Option<usize> {
    find(list, who).or_else(|| match who {
        Value::Str(kind) => (list.last()?.kind == *kind).then(|| list.len() - 1),
        v => {
            let n = v.as_i64();
            (n > 10_000)
                .then(|| list.iter().position(|i| i64::from(i.id) == n))
                .flatten()
        }
    })
}

/// Номер записи «кто» среди видимых: строка — первая этого вида; ссылка (> 10 000, не −1) — по ссылке; иначе номер с 0.
fn find(list: &[CustomInfo], who: &Value) -> Option<usize> {
    let vis = || {
        list.iter()
            .enumerate()
            .filter(|(_, i)| !i.deleted)
            .map(|(k, _)| k)
    };
    match who {
        Value::Str(kind) => vis().find(|&k| list[k].kind == *kind),
        v => {
            let n = v.as_i64();
            if n > 10_000 && n != -1 {
                vis().find(|&k| i64::from(list[k].id) == n)
            } else {
                usize::try_from(n).ok().and_then(|n| vis().nth(n))
            }
        }
    }
}

impl Host<'_> {
    /// Функции сведений корабля; `None` — не отсюда.
    pub(super) fn info_api(&mut self, name: &str, a: &[Value]) -> Option<Result<Value, String>> {
        let need = match name {
            "ShipAddCustomShipInfo"
            | "ShipDeleteCustomShipInfo"
            | "ShipFindCustomShipInfoByType"
            | "ShipCustomShipInfoDescription" => 2,
            "ShipCustomShipInfosCount" => 1,
            "ShipCustomShipInfoData" | "ShipCustomShipInfoTextData" => 3,
            "StarMapCustomSelectionMode" => 10,
            _ => return None,
        };
        if a.len() < need {
            return Some(Err(format!("Error.Script {name}")));
        }
        Some(self.info_call(name, a))
    }

    /// Корабль аргумента 0 (0 — нет).
    fn info_ship(&self, a: &[Value]) -> ShipId {
        Self::obj(&a[0], REF_SHIP)
            .filter(|id| self.w.ships.contains_key(id))
            .unwrap_or(0)
    }

    /// Запись «кто» (аргумент 1): корабль и номер в его списке. При корабле 0 ссылка ищется у всех кораблей.
    fn info_target(
        &self,
        a: &[Value],
        find: impl Fn(&[CustomInfo], &Value) -> Option<usize>,
    ) -> Option<(ShipId, usize)> {
        let ship = self.info_ship(a);
        if ship != 0 {
            return find(&self.w.ships[&ship].ai.infos, &a[1]).map(|k| (ship, k));
        }
        let n = a[1].as_i64();
        if !matches!(a[1], Value::Str(_)) && n > 10_000 && n != -1 {
            return self
                .w
                .ships
                .values()
                .find_map(|s| find(&s.ai.infos, &a[1]).map(|k| (s.id, k)));
        }
        None
    }

    fn info_call(&mut self, name: &str, a: &[Value]) -> Result<Value, String> {
        let text = |v: &Value| match v {
            Value::Str(s) => s.clone(),
            Value::Empty => String::new(),
            v => v.as_i64().to_string(),
        };
        match name {
            // Своя цель на карте: режим игроку скриптов; «кто» — предмет или вид сведений.
            "StarMapCustomSelectionMode" => {
                let (item, info_kind) = match &a[0] {
                    Value::Dword(x) if x & 0xF000_0000 == super::REF_ITEM => {
                        (x & 0x0FFF_FFFF, String::new())
                    }
                    v => (0, text(v)),
                };
                let t = crate::act_screens::CustomTarget {
                    item,
                    info_kind,
                    radius: a[1].as_f64(),
                    cursor_ok: text(&a[2]),
                    cursor_no: text(&a[3]),
                    text_ok: text(&a[4]),
                    text_far: text(&a[5]),
                    text_fail: text(&a[6]),
                    color: [7, 8, 9].map(|i| a[i].as_i64() as i32),
                    last: None,
                };
                if let Some(sid) = super::script_player(self.w)
                    && let Some(p) = self.w.players.values_mut().find(|p| p.ship == sid)
                {
                    p.custom_target = Some(t);
                    p.custom_hint = None;
                }
                Ok(Value::Empty)
            }
            "ShipAddCustomShipInfo" => {
                let ship = self.info_ship(a);
                let kind = text(&a[1]);
                let id = self.w.new_info_ref();
                let num = |i: usize| a.get(i).map_or(0, |v| v.as_i64() as i32);
                let st = |i: usize| a.get(i).map(text).unwrap_or_default();
                let rec = CustomInfo {
                    id,
                    kind: kind.clone(),
                    desc: st(2),
                    data: [num(3), num(4), num(5)],
                    texts: [st(6), st(7), st(8)],
                    deleted: false,
                };
                if let Some(s) = self.w.ships.get_mut(&ship) {
                    s.ai.infos.push(rec);
                }
                // Вида нет в `Lang.dat` — ошибка скрипта, но запись уже добавлена.
                if !self.w.info_kind_known(&kind) {
                    return Err(format!(
                        "Error.Script {name}: нет блока {}",
                        events::info_block(&kind)
                    ));
                }
                Ok(Value::Dword(id))
            }
            "ShipDeleteCustomShipInfo" => {
                if let Some((s, k)) = self.info_target(a, find) {
                    self.w.ships.get_mut(&s).expect("корабль есть").ai.infos[k].deleted = true;
                }
                Ok(Value::Empty)
            }
            "ShipCustomShipInfosCount" => {
                let ship = self.info_ship(a);
                let n = self
                    .w
                    .ships
                    .get(&ship)
                    .map_or(0, |s| s.ai.infos.iter().filter(|i| !i.deleted).count());
                Ok(Value::Int(n as i32))
            }
            "ShipFindCustomShipInfoByType" => {
                let ship = self.info_ship(a);
                let kind = text(&a[1]);
                let n = self.w.ships.get(&ship).and_then(|s| {
                    s.ai.infos
                        .iter()
                        .filter(|i| !i.deleted)
                        .position(|i| i.kind == kind)
                });
                Ok(Value::Int(n.map_or(-1, |n| n as i32)))
            }
            "ShipCustomShipInfoDescription" => {
                let Some((s, k)) = self.info_target(a, find_marked) else {
                    return Ok(Value::Str(String::new()));
                };
                let rec = self.w.ships[&s].ai.infos[k].clone();
                let old = self.w.info_description(&rec);
                if let Some(v) = a.get(2) {
                    self.w.ships.get_mut(&s).expect("корабль есть").ai.infos[k].desc = text(v);
                }
                Ok(Value::Str(old))
            }
            _ => {
                let is_text = name == "ShipCustomShipInfoTextData";
                let Some((s, k)) = self.info_target(a, find_marked) else {
                    return Ok(if is_text {
                        Value::Str(String::new())
                    } else {
                        Value::Int(0)
                    });
                };
                let n = a[2].as_i64();
                if !(1..=3).contains(&n) {
                    return Err("Error.Script ShipCustomShipInfoData ind".into());
                }
                let i = (n - 1) as usize;
                let rec = &mut self.w.ships.get_mut(&s).expect("корабль есть").ai.infos[k];
                Ok(if is_text {
                    let old = rec.texts[i].clone();
                    if let Some(v) = a.get(3) {
                        rec.texts[i] = text(v);
                    }
                    Value::Str(old)
                } else {
                    let old = rec.data[i];
                    if let Some(v) = a.get(3) {
                        rec.data[i] = v.as_i64() as i32;
                    }
                    Value::Int(old)
                })
            }
        }
    }
}
