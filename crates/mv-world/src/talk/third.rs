//! Третий блок скриптов: перехваты `AddDialogOverride` и вставки
//! `AddDialogInject`. Перед каждой сборкой меню разговора оба списка очищаются и наполняются заново третьим блоком всех
//! запущенных скриптов по порядку списка; в сейв списки не пишутся.
//!
//! - **Перехват** с наибольшим приоритетом (при равных — первый): `GAnswerData` его скрипта := данные; диалог поставил
//!   реплику — сразу разговор скрипта; нет — обычное меню без перехватов.
//! - **Вставки** (без перехвата): замена приветствия — вставка с флагом «заменить» наибольшего приоритета; тексты
//!   прочих дописываются строками; ответы — строки меню выше встроенных, по убыванию приоритета (при равном — по порядку
//!   добавления); `block~текст` — серая строка без действия, `snap~текст` — строка `текст`, прочие — ответ целиком.
//! - **Выбор вставки**: код вставки — в переменных вызвавшего скрипта; `GAnswerData` := данные; диалог вставки — реплика
//!   или меню заново «с сохранённым текстом» (без замены приветствия и текстов вставок); перехваты смотрятся и тут: код
//!   вставки мог запустить скрипт, который ставит свой (`PC_part6` → задания правителей).
//!
//! - **Правительство**: после привязок диалогов к планете. Перехват без реплики — встроенные
//!   ответы правительства без вставок. Вставки — поверх экрана правительства ([`GovOverlay`]): текст правительства
//!   строит клиент, сервер шлёт замену и тексты вставок, строки идут над встроенными ответами. Возврат к правительству
//!   после разговора скрипта (или вставки без реплики) — строки вставок «с сохранённым текстом».
//!
//! - **Правила `AddDialogBlock`**: действуют на каждую строку, добавленную после
//!   правила, — вставки, встроенное меню, разделы и подменю, ответы реплик — до следующей сборки главного меню. Строки
//!   правительства, которые строит клиент, — по правилам из [`GovOverlay::rules`].
//!
//! - **Космос**: после приветствия или кода состояния корабля — перехват (диалог с `CurShip` — собеседник;
//!   без реплики — встроенные ответы) или вставки над встроенными ответами; выбор вставки с пустым именем диалога —
//!   её код и окно закрывается; без реплики — снова третий блок под прежним текстом, без состояния корабля.
//!
//! Третий блок исполняется только у игрока скриптов; у гостя — скрипты
//! модов и запуски, которые идут за него самого ([`World::script_heard`]). Текущий корабль
//! диалога перехвата и вставки — станция. После отказа правительства третий блок исполняется заново (возврат в главное меню, `gov.rs`).

use super::{Act, StationTalk, TalkLine, prep_text};
use crate::model::*;
use crate::scripts::{DialogBuf, flow::TalkCode, script_player};
use mv_script::Value;

/// Перехват разговора (`AddDialogOverride`): скрипт, диалог (нет — имя пустое), приоритет, данные.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Override {
    pub script: usize,
    pub dialog: Option<usize>,
    pub prio: i32,
    pub data: u32,
}

/// Правила `AddDialogBlock`: скрипт, подстрока, режим.
pub(crate) type BlockRules = Vec<(usize, String, i32)>;

/// Режим правил `rules` для строки `text`: наибольший среди правил, чей текст в неё входит; нет
/// таких — 0.
pub(crate) fn block_mode(rules: &[(usize, String, i32)], text: &str) -> i32 {
    (rules.iter().filter(|r| text.contains(r.1.as_str())))
        .map(|r| r.2)
        .max()
        .unwrap_or(0)
}

/// Вставки поверх экрана правительства: строки разговора — над встроенными ответами правительства, его текст
/// — дописать к тексту окна с новой строки; `replace` — сначала заменить текст окна.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GovOverlay {
    pub replace: Option<String>,
    /// Правила `AddDialogBlock` (подстрока, режим) — строкам, которые строит клиент: меню правительства и его вопросам.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<(String, i32)>,
}

impl StationTalk {
    /// Вставки поверх правительства без текста: ни замены, ни дописанного.
    pub(crate) fn is_bare_text(&self) -> bool {
        self.overlay.as_ref().is_some_and(|o| o.replace.is_none()) && self.text.is_empty()
    }

    /// Вставки поверх правительства, в которых ничего нет.
    pub(crate) fn is_bare_overlay(&self) -> bool {
        self.is_bare_text()
            && self.answers.is_empty()
            && self.overlay.as_ref().is_some_and(|o| o.rules.is_empty())
    }
}

/// Наибольший приоритет, при равных — первый.
fn best<'a, T: 'a>(it: impl Iterator<Item = &'a T>, prio: impl Fn(&T) -> i32) -> Option<&'a T> {
    it.fold(None, |b: Option<&'a T>, x| match b {
        Some(b) if prio(b) >= prio(x) => Some(b),
        _ => Some(x),
    })
}

/// Подпись строки вставки и «серая» (`block~текст` — серая без действия, `snap~текст` — строка `текст`, прочие — ответ
/// целиком).
fn inject_label(answer: &str) -> (&str, bool) {
    match answer.split_once('~') {
        Some(("block", t)) => (t, true),
        Some(("snap", t)) => (t, false),
        _ => (answer, false),
    }
}

/// Строки `InjectAnswer` из третьего блока, добавленные сразу, — выше всех прочих.
fn now_lines(now: Vec<Inject>) -> Vec<TalkLine> {
    (now.into_iter().filter(|i| !i.answer.is_empty()).enumerate())
        .map(|(k, i)| Box::new(i).talk_line(k as u32))
        .collect()
}

/// То же для разговора в космосе.
fn ship_lines(lines: Vec<TalkLine>) -> Vec<crate::ship_talk::ShipLine> {
    use crate::ship_talk::{ShipAct, ShipLine};
    (lines.into_iter())
        .filter_map(|l| match l.act {
            Act::Inject(_) if l.blocked => Some(ShipLine {
                text: l.text,
                act: ShipAct::Blocked,
            }),
            Act::Inject(i) => Some(ShipLine {
                text: l.text,
                act: ShipAct::Inject(i),
            }),
            _ => None,
        })
        .collect()
}

fn inject_lines(inj: &[Inject], keep: bool) -> (Option<String>, Vec<String>, Vec<TalkLine>) {
    let replace = if keep {
        None
    } else {
        best(inj.iter().filter(|i| i.replace), |i| i.prio).map(|r| prep_text(&r.text))
    };
    let mut order: Vec<&Inject> = inj.iter().collect();
    order.sort_by_key(|i| std::cmp::Reverse(i.prio));
    let mut texts = Vec::new();
    let mut answers = Vec::new();
    for i in order {
        if !keep && !i.replace && !i.text.is_empty() {
            texts.push(prep_text(&i.text));
        }
        if i.answer.is_empty() {
            continue;
        }
        answers.push(Box::new(i.clone()).talk_line(answers.len() as u32));
    }
    (replace, texts, answers)
}

/// Вставка в разговор (`AddDialogInject`): скрипт и диалог, текст, ответ, приоритет, «заменить приветствие», данные,
/// код выбора — со скриптом, который его дал.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Inject {
    pub script: usize,
    pub dialog: Option<usize>,
    pub text: String,
    pub answer: String,
    pub prio: i32,
    pub replace: bool,
    pub data: u32,
    pub code: Option<(usize, String)>,
}

impl Inject {
    /// Режим строки `snap`.
    pub(crate) fn keeps_scroll(&self) -> bool {
        (self.answer.split_once('~')).is_some_and(|(m, _)| m.eq_ignore_ascii_case("snap"))
    }

    /// Строка, добавляемая при правилах `rules`: скрытая — `None`, серая — `block~`.
    pub(crate) fn under(mut self, rules: &[(usize, String, i32)]) -> Option<Self> {
        let label = inject_label(&self.answer).0;
        match block_mode(rules, &prep_text(label)) {
            2.. => return None,
            1 => self.answer = format!("block~{label}"),
            _ => {}
        }
        Some(self)
    }

    pub(super) fn talk_line(self: Box<Self>, id: u32) -> TalkLine {
        let (label, blocked) = inject_label(&self.answer);
        TalkLine {
            id,
            text: prep_text(label),
            blocked,
            act: Act::Inject(self),
        }
    }

    pub(crate) fn ship_line(self: Box<Self>) -> crate::ship_talk::ShipLine {
        use crate::ship_talk::{ShipAct, ShipLine};
        let (label, blocked) = inject_label(&self.answer);
        ShipLine {
            text: prep_text(label),
            act: if blocked {
                ShipAct::Blocked
            } else {
                ShipAct::Inject(self)
            },
        }
    }
}

impl World {
    /// Скрипт номер `i` — мода, а не самой игры.
    pub(crate) fn script_from_mod(&self, i: usize) -> bool {
        (self.ai.scripts.scripts.get(i))
            .and_then(|r| self.script_code.get(&r.file))
            .is_some_and(|c| c.from_mod)
    }

    /// Исполнить `f` от имени игрока корабля `me`: `Player()` в кодах — он. Второй довод `f` — «только моды»: разговоры
    /// сюжета самой игры ведёт игрок скриптов, а строки, перехваты и привязки модов есть и у
    /// гостя, как на станциях. Разговор, который скрипт сам
    /// открыл гостю, — целиком его.
    pub(crate) fn as_speaker<T>(&mut self, me: ShipId, f: impl FnOnce(&mut World, bool) -> T) -> T {
        let host = crate::scripts::default_script_player(self) == Some(me)
            || (script_player(self) == Some(me) && !self.script_flow.mods_only);
        // Ни модов, ни своих запусков — говорить от имени гостя некому.
        let guest =
            !host && (self.script_code.values().any(|c| c.from_mod) || self.owns_scripts(me));
        let old = (self.script_speaker, self.script_flow.mods_only);
        if guest {
            (self.script_speaker, self.script_flow.mods_only) = (Some(me), true);
        }
        let r = f(self, !host);
        if guest {
            (self.script_speaker, self.script_flow.mods_only) = old;
        }
        r
    }

    /// Третий блок всех запущенных скриптов по порядку списка (`CurShip` — `cur`): списки перехватов и вставок
    /// наполняются заново. Третьим — строки, которые `InjectAnswer` поставил сразу. `mods_only` — разговор гостя
    /// ([`World::script_heard`]).
    pub(crate) fn third_block_for(
        &mut self,
        cur: ShipId,
        mods_only: bool,
    ) -> (Vec<Override>, Vec<Inject>, Vec<TalkLine>) {
        let outer = self.script_flow.third_now.replace(Vec::new());
        self.dialog_overrides.clear();
        self.dialog_injects.clear();
        self.dialog_blocks.clear();
        self.script_flow.ruled = true;
        let me = script_player(self).unwrap_or(0);
        if self.ai.scripts_on {
            for i in 0..self.ai.scripts.scripts.len() {
                let file = &self.ai.scripts.scripts[i].file;
                let Some(code) = self.script_code.get(file).cloned() else {
                    continue;
                };
                if !code.third.is_empty() && self.script_heard(i, me, mods_only) {
                    self.run_block(i, &code.third, cur, None);
                }
            }
        }
        let now = std::mem::replace(&mut self.script_flow.third_now, outer);
        self.view_save(mods_only);
        (
            std::mem::take(&mut self.dialog_overrides),
            std::mem::take(&mut self.dialog_injects),
            now_lines(now.unwrap_or_default()),
        )
    }

    /// Новый вход в разговор или сборка главного меню у игрока корабля `me`: прежние правила `AddDialogBlock` сняты.
    pub(crate) fn blocks_clear(&mut self, me: ShipId) {
        self.dialog_blocks.clear();
        self.blocks_store(me);
    }

    /// Скрипт поставил правило: в партии на нескольких оно — игрока, чей разговор идёт.
    pub(crate) fn blocks_keep(&mut self) {
        if let Some(me) = script_player(self) {
            self.blocks_store(me);
        }
    }

    fn block_mode(&self, text: &str) -> i32 {
        block_mode(&self.dialog_blocks, text)
    }

    /// Правила к строкам встроенного раздела или подменю станции, если их не собрал третий блок или реплика скрипта — те
    /// смотрят правила сами.
    pub(super) fn section_ruled(&self, mut t: StationTalk) -> StationTalk {
        if !self.script_flow.ruled && t.exit.is_none() && !self.dialog_blocks.is_empty() {
            self.block_lines(&mut t.answers);
            for (k, l) in t.answers.iter_mut().enumerate() {
                l.id = k as u32;
            }
        }
        t
    }

    /// Правила `AddDialogBlock` к строкам меню: режим ≥ 2 — строки нет, 1 — серая без действия.
    pub(crate) fn block_lines(&self, lines: &mut Vec<TalkLine>) {
        if self.dialog_blocks.is_empty() {
            return;
        }
        lines.retain(|l| self.block_mode(&l.text) < 2);
        for l in lines.iter_mut() {
            if self.block_mode(&l.text) == 1 {
                l.blocked = true;
            }
        }
    }

    /// То же для строк разговора в космосе.
    pub(crate) fn block_ship_lines(
        &self,
        me: ShipId,
        k: ShipId,
        lines: &mut Vec<crate::ship_talk::ShipLine>,
    ) {
        self.block_ship_lines_by(&self.dialog_blocks, me, k, lines);
    }

    /// То же по правилам `rules`.
    pub(crate) fn block_ship_lines_by(
        &self,
        rules: &[(usize, String, i32)],
        me: ShipId,
        k: ShipId,
        lines: &mut Vec<crate::ship_talk::ShipLine>,
    ) {
        if rules.is_empty() {
            return;
        }
        lines.retain(|l| block_mode(rules, &l.text) < 2);
        for l in lines.iter_mut() {
            if block_mode(rules, &l.text) == 1 {
                // Серая строка быстрого выхода кнопку «закрыть» всё равно включает.
                l.act = if self.quick_exit(me, k, &l.act) {
                    crate::ship_talk::ShipAct::BlockedExit
                } else {
                    crate::ship_talk::ShipAct::Blocked
                };
            }
        }
    }

    /// `InjectAnswer`: строка вставки сразу в открытый экран игрока скриптов — у станции или на
    /// планете — в разговор станции или правительства, иначе — в разговор в космосе; экран не открыт — ничего.
    pub(crate) fn inject_answer_now(&mut self, inj: Inject) {
        let Some(sid) = script_player(self) else {
            return;
        };
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        let in_space = s.docked.is_none() && s.planet.is_none();
        self.blocks_load();
        let Some(inj) = inj.under(&self.dialog_blocks) else {
            return;
        };
        let Some(pl) = self.players.values_mut().find(|p| p.ship == sid) else {
            return;
        };
        if in_space {
            if let Some(t) = pl.ship_talk.as_mut() {
                t.answers.push(Box::new(inj).ship_line());
            }
        } else if let Some(t) = pl.station.as_mut() {
            t.answers
                .push(Box::new(inj).talk_line(t.answers.len() as u32));
        }
    }

    /// `GAnswerData` скрипта номер `script` := `data` (переменная скрипта, сохраняется с ним).
    fn set_answer_data(&mut self, script: usize, data: u32) {
        let Some(rec) = self.ai.scripts.scripts.get_mut(script) else {
            return;
        };
        match rec.init_vars.iter_mut().find(|v| v.name == "GAnswerData") {
            Some(v) => v.value = Value::Dword(data),
            None => rec.init_vars.push(mv_script::Var {
                name: "GAnswerData".into(),
                value: Value::Dword(data),
            }),
        }
    }

    /// Исполнить диалог номер `d` скрипта `script` с `CurShip` = `st`; итог — буфер (реплика −1 — не поставил).
    fn run_dialog(&mut self, script: usize, d: usize, st: ShipId) -> DialogBuf {
        let code = self
            .ai
            .scripts
            .scripts
            .get(script)
            .and_then(|r| self.script_code.get(&r.file))
            .and_then(|c| c.dialogs.get(d).cloned());
        let Some(code) = code else {
            return DialogBuf {
                reply: -1,
                ..DialogBuf::default()
            };
        };
        self.last_dialog.insert(script, d);
        let start = DialogBuf {
            reply: -1,
            ..DialogBuf::default()
        };
        self.run_block(script, &code, st, Some(start))
            .unwrap_or_default()
    }

    /// Третий блок в разговоре с кораблём `k`: `text` — приветствие, текст кода состояния или прежний текст
    /// окна. `sub` — возврат из встроенного подменю: тексты вставок дописываются, только если приветствие заменено; вход, `main`, `restart` и вставка без реплики — всегда.
    pub(crate) fn ship_menu3(
        &mut self,
        me: ShipId,
        k: ShipId,
        text: String,
        sub: bool,
    ) -> crate::ship_talk::ShipTalk {
        self.with_talk_code(TalkCode::Space, |w| {
            w.as_speaker(me, |w, mods| w.ship_menu3_now(me, k, text, sub, mods))
        })
    }

    fn ship_menu3_now(
        &mut self,
        me: ShipId,
        k: ShipId,
        text: String,
        sub: bool,
        mods_only: bool,
    ) -> crate::ship_talk::ShipTalk {
        let mut base = self.base_menu(me, k, text);
        if script_player(self) != Some(me) || !self.ai.scripts_on {
            self.blocks_clear(me);
            return base;
        }
        self.own_stray_hail(k);
        let (ovr, inj, mut now) = self.third_block_for(0, mods_only);
        // Строки `InjectAnswer` третьего блока (`now`) уже прошли правила, стоявшие тогда.
        if !ovr.is_empty() {
            if let Some((script, reply)) = self.override_reply(&ovr, k) {
                return self.ship_script_reply(me, script, k, reply);
            }
            // Перехват без реплики: вставок нет, строка `InjectAnswer` остаётся одна.
            let mut answers = ship_lines(now);
            self.block_ship_lines(me, k, &mut base.answers);
            answers.append(&mut base.answers);
            base.answers = answers;
            return base;
        }
        let (replace, mut texts, mut lines) = inject_lines(&inj, false);
        if sub && replace.is_none() {
            texts.clear();
        }
        if let Some(r) = replace {
            base.text = r;
        }
        for t in texts {
            base.text.push_str("\r\n");
            base.text.push_str(&t);
        }
        self.block_lines(&mut lines);
        now.append(&mut lines);
        let mut answers = ship_lines(now);
        self.block_ship_lines(me, k, &mut base.answers);
        answers.append(&mut base.answers);
        base.answers = answers;
        base
    }

    /// Выбор строки вставки в космосе: `block~` — ничего; код вставки; пустое имя диалога — окно закрывается
    /// (`None`); реплика диалога — разговор скрипта; нет — третий блок и встроенные ответы под прежним текстом: это не
    /// «вход», состояние корабля не исполняется, приветствия нет.
    pub(crate) fn ship_inject(
        &mut self,
        me: ShipId,
        k: ShipId,
        i: &Inject,
        talk: &crate::ship_talk::ShipTalk,
    ) -> Option<crate::ship_talk::ShipTalk> {
        if i.answer.starts_with("block~") {
            // Прежнее окно: правила к его строкам применены, когда их добавляли.
            self.script_flow.ruled = true;
            return Some(talk.clone());
        }
        if let Some((caller, code)) = &i.code
            && let Ok(stmts) = mv_script::lang::compile(code)
        {
            self.run_block(*caller, &stmts, k, None);
        }
        let d = i.dialog?;
        self.set_answer_data(i.script, i.data);
        let buf = self.run_dialog(i.script, d, k);
        if buf.reply >= 0 {
            return Some(self.ship_script_reply(me, i.script, k, buf.reply));
        }
        // Разговор с планетой: меню нет, окно остаётся как было.
        if talk.planet.is_some() {
            self.script_flow.ruled = true;
            return Some(talk.clone());
        }
        // Особый случай: реплика скрипта в разговоре уже шла, собеседник под скриптом — перед третьим блоком
        // заново последний вызванный диалог его скрипта; поставил реплику — разговор скрипта.
        if talk.scripted
            && let Some((s, _)) = self.script_of(k)
            && let Some(&last) = self.last_dialog.get(&s)
        {
            let buf = self.run_dialog(s, last, k);
            if buf.reply >= 0 {
                return Some(self.ship_script_reply(me, s, k, buf.reply));
            }
        }
        let mut t = self.ship_menu3(me, k, talk.text.clone(), false);
        t.scripted |= talk.scripted;
        Some(t)
    }

    /// Перехват с наибольшим приоритетом: `GAnswerData` его скрипта := данные; диалог поставил реплику —
    /// (скрипт, реплика), иначе строка журнала и `None`.
    fn override_reply(&mut self, ovr: &[Override], cur: ShipId) -> Option<(usize, i32)> {
        let o = best(ovr.iter(), |o| o.prio)?.clone();
        self.set_answer_data(o.script, o.data);
        if let Some(d) = o.dialog {
            let buf = self.run_dialog(o.script, d, cur);
            if buf.reply >= 0 {
                return Some((o.script, buf.reply));
            }
        }
        self.script_log.push(format!(
            "разговор: перехват скрипта {} без реплики",
            o.script
        ));
        None
    }

    /// Третий блок при сборке меню правительства планеты `p`: перехват —
    /// сразу реплика скрипта, без реплики — встроенные ответы правительства (вставки не показываются); иначе вставки
    /// поверх правительства ([`GovOverlay`]; `keep` — «с сохранённым текстом»: только строки). `text` — текст окна от
    /// прежней реплики (пусто — текст правительства): меню стоит под ним, если замены нет.
    pub(crate) fn gov_menu3(
        &mut self,
        sid: ShipId,
        p: PlanetId,
        keep: bool,
        overrides: bool,
        text: &str,
    ) -> StationTalk {
        self.as_speaker(sid, |w, mods| {
            w.gov_menu3_by(sid, p, keep, overrides, text, mods)
        })
    }

    fn gov_menu3_by(
        &mut self,
        sid: ShipId,
        p: PlanetId,
        keep: bool,
        overrides: bool,
        text: &str,
        mods_only: bool,
    ) -> StationTalk {
        let said = || (!text.is_empty()).then(|| text.to_string());
        let mut t = StationTalk {
            planet: Some(p),
            overlay: Some(GovOverlay {
                replace: said(),
                ..GovOverlay::default()
            }),
            ..StationTalk::default()
        };
        if script_player(self) != Some(sid) || !self.ai.scripts_on {
            self.blocks_clear(sid);
            return t;
        }
        let (ovr, inj, mut now) = self.third_block_for(0, mods_only);
        if overrides && !ovr.is_empty() {
            if let Some((script, reply)) = self.override_reply(&ovr, 0) {
                let mut r = self.script_reply(sid, script, 0, reply);
                // Реплика без текста — под прежним: текст окна остаётся.
                if r.text.is_empty() {
                    r.text = text.to_string();
                }
                if r.exit.as_deref() == Some(super::GOV_MAIN) {
                    return self.gov_main(sid, p, r);
                }
                if r.exit.as_deref() == Some(super::GOV_NEXT) {
                    // Реплика без ответов: полная сборка заново под её текстом.
                    return self.gov_after(sid, p, r.text, usize::MAX, None);
                }
                r.planet = Some(p);
                return r;
            }
            t.answers = now;
            t.overlay = Some(GovOverlay {
                replace: said(),
                rules: self.client_rules(),
            });
            return t;
        }
        let (replace, texts, mut lines) = inject_lines(&inj, keep);
        self.block_lines(&mut lines);
        now.append(&mut lines);
        let mut answers = now;
        for (k, l) in answers.iter_mut().enumerate() {
            l.id = k as u32;
        }
        t.text = texts.join("\r\n");
        t.answers = answers;
        t.overlay = Some(GovOverlay {
            replace: replace.or_else(said),
            rules: self.client_rules(),
        });
        t
    }

    /// Правила `AddDialogBlock` без скриптов — клиенту.
    fn client_rules(&self) -> Vec<(String, i32)> {
        (self.dialog_blocks.iter())
            .filter(|r| r.2 > 0)
            .map(|r| (r.1.clone(), r.2))
            .collect()
    }

    /// Третий блок поверх меню станции `base`: `keep` — возврат «с сохранённым текстом» (без замены приветствия и
    /// текстов вставок); `overrides` — смотреть перехваты (сборка зашла слишком глубоко — нет, чтобы не уйти в повтор).
    pub(super) fn station_third(
        &mut self,
        sid: ShipId,
        st: ShipId,
        base: StationTalk,
        keep: bool,
        overrides: bool,
    ) -> StationTalk {
        // Разговор штатного скрипта по-прежнему у игрока скриптов. Вставка
        // мода (например, окно поиска в БЦ) доступна и второму посетителю.
        let mods_only = crate::scripts::default_script_player(self) != Some(sid);
        let silent =
            |w: &World| !(0..w.ai.scripts.scripts.len()).any(|i| w.script_heard(i, sid, true));
        if !self.ai.scripts_on || (mods_only && silent(self)) {
            return base;
        }
        let old = self.script_speaker.replace(sid);
        let (ovr, inj, mut now) = self.third_block_for(st, mods_only);
        let reply = overrides
            .then(|| self.override_reply(&ovr, st))
            .flatten()
            .map(|(script, reply)| self.script_reply(sid, script, st, reply));
        self.script_speaker = old;
        if let Some(reply) = reply {
            return reply;
        }
        // В режиме скриптового мостика базовое приветствие — заглушка.
        // После вложенного окна восстанавливаем текст вставки вместе с ответами.
        let keep = keep && !(self.is_bridge_twin(sid, st) && self.bridge_mode(sid) > 1);
        let (replace, texts, mut lines) = inject_lines(&inj, keep);
        self.block_lines(&mut lines);
        now.append(&mut lines);
        let mut answers = now;
        let mut text = replace.unwrap_or(base.text);
        for t in texts {
            text.push_str("\r\n");
            text.push_str(&t);
        }
        // Военная база под доминаторами: тексты вставок остаются, их ответы стёрты.
        if self.station_kind(st) == "WB" && self.wb_under_dominators(st) {
            answers.clear();
        }
        let mut built = base.answers;
        self.block_lines(&mut built);
        answers.append(&mut built);
        for (k, l) in answers.iter_mut().enumerate() {
            l.id = k as u32;
        }
        StationTalk {
            text,
            answers,
            ..base
        }
    }

    /// Выбор строки вставки. В правительстве (`st` = 0) без реплики — пустой разговор:
    /// возврат к правительству собирает [`World::talk_answer`]; на станции — меню под прежним текстом `said`.
    pub(crate) fn inject_chosen(
        &mut self,
        sid: ShipId,
        st: ShipId,
        i: &Inject,
        said: &str,
    ) -> StationTalk {
        if let Some((caller, code)) = &i.code
            && let Ok(stmts) = mv_script::lang::compile(code)
        {
            // Вставка мода может вести в штатный скрипт. Её собственный код
            // всё равно исполняет выбравший строку игрок.
            let old = self.script_speaker;
            if self.script_from_mod(*caller) {
                self.script_speaker = Some(sid);
            }
            self.run_block(*caller, &stmts, st, None);
            self.script_speaker = old;
        }
        self.set_answer_data(i.script, i.data);
        if let Some(d) = i.dialog {
            let buf = self.run_dialog(i.script, d, st);
            if buf.reply >= 0 {
                return self.script_reply(sid, i.script, st, buf.reply);
            }
        }
        if st == 0 {
            return StationTalk::default();
        }
        self.station_build(sid, st, Some(said.to_string()))
    }
}
