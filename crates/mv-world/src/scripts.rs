pub(crate) mod flow;
mod free_flight;
pub(crate) mod ship_dialog;

use crate::model::*;
use mv_script::file::ScrFile;
use mv_script::lang::{Stmt, compile};
use mv_script::run::Ctx;
use mv_script::{ScriptHost, Value, Var};
use std::collections::BTreeMap;
use std::sync::Arc;

mod api16;
mod libraries;
pub(crate) use libraries::Search;
pub use libraries::supported as library_supported;

mod api17;
mod api2_p1;
mod api2_p2;
mod api2_p3;
mod api2_p4;
mod api2_p5;
mod api2_p6;
mod api2_p7;
mod api2_p8;
mod api387_gal;
mod api387_ship;
mod api_count;
mod api_more;
mod api_more2;

/// В строке и общей массе должен поместиться один и тот же прирост.
fn cargo_delta(ship: &Ship, k: usize, change: i64) -> i64 {
    let row = ship.ai.cargo[k].count;
    let room = (u32::MAX - ship.gear.cargo).min((i32::MAX as u32).saturating_sub(row));
    change.clamp(-i64::from(row), i64::from(room))
}
mod api_more3;
mod api_more4;
mod api_more5;
pub(crate) mod api_more6;
mod api_more7;
mod api_more8;
mod arcade;
mod create_planet;
mod dialog;
pub(crate) mod events;
pub use events::ActFilter;
mod gear;
mod group_rel;
pub(crate) mod infos;
mod launch;
mod launch_items;
mod mod_api;
mod objects;
pub(crate) mod own;
mod party_rules;
pub use own::{player_group, player_info};
mod projectiles;
mod quest_places;
pub(crate) use api_more::REF_HOLE;
pub use requests::NextBattle;
pub(crate) mod requests;
mod sru;
pub use requests::VideoWait;
mod hand;
mod tutorial;

/// Не записывать в мир числа, которые при сохранении в JSON превратятся в null.
fn finite_number(value: &Value) -> Option<f64> {
    let n = value.as_f64();
    n.is_finite().then_some(n)
}

fn finite_single(value: &Value) -> Option<f32> {
    let n = value.as_f64() as f32;
    n.is_finite().then_some(n)
}

/// Номер в скрипте с нуля, в снаряжении с единицы. Отрицательный снимает модуль.
fn script_module(slot: &mut Option<ModRef>, number: Option<i64>, hash: u32) -> i32 {
    let old = slot.filter(|m| m.index > 0).map_or(-1, |m| m.index - 1);
    if let Some(n) = number {
        if n < 0 {
            *slot = None;
        } else if let Some(index) = i32::try_from(n).ok().and_then(|i| i.checked_add(1)) {
            *slot = Some(ModRef { index, hash });
        }
    }
    old
}
pub(crate) mod uicode;

pub(crate) use api17::PIRATE_TOP;
pub use dialog::{DialogBuf, DialogChoice};

/// Вид ссылки в старших битах dword.
pub const REF_STAR: u32 = 0x1000_0000;
pub const REF_PLANET: u32 = 0x2000_0000;
pub const REF_SHIP: u32 = 0x3000_0000;
pub const REF_ITEM: u32 = 0x4000_0000;
pub(crate) const REF_MASK: u32 = 0xF000_0000;

/// Скомпилированный скрипт: файл, код дня, коды входа и дня состояний.
#[derive(Debug)]
pub struct Compiled {
    /// Новый файл мода (не замена штатного скрипта). Источник — список установки.
    pub from_mod: bool,
    pub file: ScrFile,
    /// Начальный код: исполняется при запуске (`launch.rs`); здесь — для функций `g_<имя>`.
    pub init: Vec<Stmt>,
    pub turn: Vec<Stmt>,
    /// Третий блок: перехваты и вставки разговора.
    pub third: Vec<Stmt>,
    /// Переменные, которые он присваивает, по порядку имён (`talk/view.rs`).
    pub entry: Vec<String>,
    /// Счётчики ответов (`talk/view.rs`).
    pub counters: std::collections::BTreeSet<String>,
    /// Что из переменных страниц переживает сутки; считается при первой надобности (`talk/view.rs`).
    pub(crate) pages: std::sync::OnceLock<crate::talk::view::PageVars>,
    pub enter: Vec<Vec<Stmt>>,
    pub day: Vec<Vec<Stmt>>,
    /// Код диалогов и реплик; у ответов — код текста (`DAnswer`) и код выбора.
    pub dialogs: Vec<Vec<Stmt>>,
    pub replies: Vec<Vec<Stmt>>,
    pub answer_text: Vec<Vec<Stmt>>,
    pub answer_choose: Vec<Vec<Stmt>>,
    /// В коде есть модальные окна или код из строки (`crate::modal`: единицы работы идут с копией мира).
    pub modal: bool,
}

/// Функции, которые могут ждать ответа игрока (`crate::modal`): окна и код, собранный во время исполнения.
const MODAL_CALLS: [&str; 19] = [
    "MusicControls",
    "StartMusic",
    "ListBox",
    "CurrentForm",
    "FormCurShip",
    "StarMapCurPosX",
    "StarMapCurPosY",
    "FormChange",
    "ButtonClick",
    "UICheckElement",
    "RunChildForm",
    "OpenCustomForm",
    "MessageBox",
    "MessageBoxYesNo",
    "NumberBox",
    "TextBox",
    "CountBox",
    "ExecuteCodeFromString",
    "RunFunctionFromScript",
];

/// Ключи переменных кодов действий в [`mv_script::state::ScriptRec::block_vars`] рядом с номерами блоков: код состояния —
/// номер состояния; код привязки — её номер (со сдвигом [`LINK_SHIFT`]) и свёртка текста: другой текст — другой код.
/// [`DATA_VARS`] — код из данных: номер блока, переменные у него одни на всю галактику.
const STATE_VARS: usize = 1 << 61;
const LINK_VARS: usize = 1 << 62;
const LINK_SHIFT: u32 = 32;
const DATA_VARS: usize = 1 << 60;

/// Скомпилировать файл; блок, который не компилируется, — пустой.
pub fn compile_file(file: ScrFile) -> Compiled {
    let c = |s: &str| compile(s).unwrap_or_default();
    let mut out = Compiled {
        from_mod: false,
        init: c(&file.init),
        turn: c(&file.turn),
        third: c(&file.third),
        entry: Vec::new(),
        counters: Default::default(),
        pages: Default::default(),
        enter: file.states.iter().map(|s| c(&s.enter)).collect(),
        day: file.states.iter().map(|s| c(&s.day)).collect(),
        dialogs: file.dialogs.iter().map(|d| c(&d.code)).collect(),
        replies: file.replies.iter().map(|d| c(&d.code)).collect(),
        answer_text: file.answers.iter().map(|d| c(&d.code)).collect(),
        answer_choose: file.answers.iter().map(|d| c(&d.choose)).collect(),
        file,
        modal: false,
    };
    if !out.third.is_empty() {
        out.entry = crate::talk::view::entry_vars(&out.third, &out.init);
    }
    let talks = (out.dialogs.iter())
        .chain(&out.replies)
        .chain(&out.answer_choose);
    out.counters = crate::talk::view::counters(talks, &out.init);
    // Блоки копируются для вложенных вызовов. Номер однозначен даже
    // у двух состояний с одинаковым текстом.
    for (key, code) in std::iter::once(&mut out.third)
        .chain(&mut out.enter)
        .chain(&mut out.day)
        .chain(&mut out.dialogs)
        .chain(&mut out.replies)
        .chain(&mut out.answer_text)
        .chain(&mut out.answer_choose)
        .enumerate()
    {
        if !code.is_empty() {
            code.insert(0, Stmt::Scope(key));
        }
    }
    let mut names = Vec::new();
    for code in [&out.init, &out.turn, &out.third]
        .into_iter()
        .chain(&out.enter)
        .chain(&out.day)
        .chain(&out.dialogs)
        .chain(&out.replies)
        .chain(&out.answer_text)
        .chain(&out.answer_choose)
    {
        mv_script::lang::calls(code, &mut names);
    }
    out.modal = names
        .iter()
        .any(|n| MODAL_CALLS.contains(&n.as_str()) || libraries::CLIENT.contains(&n.as_str()));
    out
}

/// Имена видов предметов `t_…` (кроме снаряжения и орудий — их строит [`item_kind`]).
const ITEM_NAMED: [(&str, u8); 51] = [
    ("t_ArtefactFuel", 11),
    ("t_ArtefactSpeed", 12),
    ("t_ArtefactPower", 13),
    ("t_ArtefactRadar", 14),
    ("t_ArtefactScaner", 15),
    ("t_ArtefactDroid", 16),
    ("t_ArtefactNano", 17),
    ("t_ArtefactHook", 18),
    ("t_ArtefactDef", 19),
    ("t_ArtefactAnalyzer", 20),
    ("t_ArtefactMiniExpl", 21),
    ("t_ArtEnergyPulse", 27),
    ("t_ArtEnergyDef", 28),
    ("t_ArtSplinter", 29),
    ("t_ArtDecelerate", 30),
    ("t_ArtMissileDef", 31),
    ("t_ArtForsage", 32),
    ("t_ArtWeaponToSpeed", 33),
    ("t_ArtGiperJump", 34),
    ("t_ArtBlackHole", 35),
    ("t_ArtDefToArms1", 36),
    ("t_ArtDefToArms2", 37),
    ("t_ArtArtefactor", 38),
    ("t_ArtBio", 39),
    ("t_ArtPDTurret", 40),
    ("UselessItem", 70),
    ("t_Food", 0),
    ("t_Medicine", 1),
    ("t_Technics", 2),
    ("t_Luxury", 3),
    ("t_Minerals", 4),
    ("t_Alcohol", 5),
    ("t_Arms", 6),
    ("t_Narcotics", 7),
    ("t_Artefact", 8),
    ("t_Artefact2", 9),
    ("t_ArtefactHull", 10),
    ("t_ArtefactAntigrav", 22),
    ("t_ArtefactTransmitter", 23),
    ("t_ArtefactBomb", 24),
    ("t_ArtefactTranclucator", 25),
    ("t_ArtDefToEnergy", 26),
    ("t_ArtFastRacks", 41),
    ("t_CustomWeapon", 68),
    ("t_Protoplasm", 69),
    ("t_UselessItem", 70),
    ("t_MicroModule", 71),
    ("t_Cistern", 72),
    ("t_Satellite", 73),
    ("t_UselessCountableItem", 75),
    ("t_Hull", 42),
];

/// Вид предмета по имени `t_…`: все 0…75, кроме `t_TreasureMap` (74
/// постоянной нет); синоним `UselessItem` = 70.
fn item_kind(name: &str) -> Option<u8> {
    const GEAR: [&str; 7] = [
        "t_FuelTanks",
        "t_Engine",
        "t_Radar",
        "t_Scaner",
        "t_RepairRobot",
        "t_CargoHook",
        "t_DefGenerator",
    ];
    if let Some((_, k)) = ITEM_NAMED.iter().find(|(n, _)| *n == name) {
        return Some(*k);
    }
    if let Some(i) = GEAR.iter().position(|n| *n == name) {
        return Some(43 + i as u8);
    }
    let w: u8 = name.strip_prefix("t_Weapon")?.parse().ok()?;
    (1..=18).contains(&w).then_some(49 + w)
}

/// Прочие встроенные постоянные: виды кораблей и станций, владельцы, программы, вид разговора, виды бонусов, отношения, карьеры, виды наград.
/// 62 вида событий предметов мода `t_On…` — номера событий кодов действий.
/// Имя вида предмета `kind` без `t_`: обратное к [`item_kind`].
fn item_kind_name(kind: u8) -> Option<String> {
    const GEAR: [&str; 7] = [
        "FuelTanks",
        "Engine",
        "Radar",
        "Scaner",
        "RepairRobot",
        "CargoHook",
        "DefGenerator",
    ];
    if let Some(n) = kind.checked_sub(43).and_then(|i| GEAR.get(usize::from(i))) {
        return Some(n.to_string());
    }
    if (50..=67).contains(&kind) {
        return Some(format!("Weapon{}", kind - 49));
    }
    ITEM_NAMED
        .iter()
        .find(|(n, k)| *k == kind && n.starts_with("t_"))
        .map(|(n, _)| n["t_".len()..].to_string())
}

fn named_const(name: &str) -> Option<i32> {
    if let Some(v) = events::event_const(name) {
        return Some(v);
    }
    const NAMED: [(&str, i32); 46] = [
        ("t_Kling", 0),
        ("t_Ranger", 1),
        ("t_Transport", 2),
        ("t_Pirate", 3),
        ("t_Warrior", 4),
        ("t_Tranclucator", 5),
        ("t_RC", 6),
        ("t_PB", 7),
        ("t_WB", 8),
        ("t_SB", 9),
        ("t_BK", 10),
        ("t_MC", 11),
        ("t_CB", 12),
        ("t_UB", 13),
        ("Maloc", 0),
        ("Peleng", 1),
        ("People", 2),
        ("Fei", 3),
        ("Gaal", 4),
        ("Kling", 5),
        ("None", 6),
        ("PirateClan", 7),
        ("progKellerCall", 0),
        ("progLogicalNegation", 1),
        ("progDematerial", 2),
        ("progEnergotron", 3),
        ("progSabCrack", 4),
        ("progIntercom", 5),
        ("TalkMoney", 0),
        ("TalkGoods", 1),
        ("TalkTruce", 2),
        ("TalkAttack", 3),
        ("TalkBreakPartner", 4),
        ("TalkPartnerTheEnd", 5),
        ("TalkPartnerRiot", 6),
        ("ReWar", 0),
        ("ReBad", 1),
        ("ReNormal", 2),
        ("ReGood", 3),
        ("ReBest", 4),
        ("Trader", 0),
        ("Pirate", 1),
        ("Warrior", 2),
        ("ForLiberationSystem", 0),
        ("ForAccomplishment", 1),
        ("ForSecretMission", 2),
    ];
    const REWARDS: [(&str, i32); 3] = [
        ("ForCowardice", 3),
        ("ForPerfidy", 4),
        ("ForPlanetBattle", 5),
    ];
    if let Some((_, v)) = NAMED.iter().chain(&REWARDS).find(|(n, _)| *n == name) {
        return Some(*v);
    }
    if name == "bonNull" {
        return Some(42);
    }
    api_more3::BONUS_KEYS
        .iter()
        .position(|k| *k == name)
        .map(|i| i as i32)
}

/// Игрок скриптов `Player()`: свой корабль слепка,
/// иначе первый вошедший; пока партия пуста — корабль человека слепка (как у `World::player_stars`). На время события экрана, посадки или
/// разговора в бою аркады приоритет имеет его участник (`World::script_speaker`).
pub fn script_player(w: &World) -> Option<ShipId> {
    w.script_speaker
        .filter(|id| w.ships.contains_key(id))
        .or_else(|| default_script_player(w))
}

pub(crate) fn default_script_player(w: &World) -> Option<ShipId> {
    w.local_ship
        .or_else(|| w.players.values().next().map(|p| p.ship))
        .or_else(|| w.ships.values().find(|s| s.human).map(|s| s.id))
}

impl World {
    /// IdToShip. Нулевой корпус сам по себе не исключает корабль; рейнджер, спасённый при гибели и ещё не
    /// перенесённый, — тоже есть.
    fn script_ship_present(&self, id: ShipId) -> bool {
        self.ships.contains_key(&id)
            || self.garrison.values().flatten().any(|s| s.id == id)
            || self.packed_script_drone(id).is_some()
    }

    /// Артефакт, который хранит дрона `id`. Где он лежит, функциям кораблей не важно: ссылка на дрона годится и у ничейного
    /// артефакта, и у клада, и в магазине.
    fn drone_key(&self, id: ShipId) -> Option<u32> {
        let (&item, _) = self.drone_records.iter().find(|(_, s)| s.id == id)?;
        Some(item)
    }

    /// То же для `IdToShip`: только дрон, чей артефакт лежит на корабле, на складе или в космосе.
    fn packed_script_drone(&self, id: ShipId) -> Option<u32> {
        let item = self.drone_key(id)?;
        let present = self
            .ships
            .values()
            .any(|s| s.gear.artifacts.iter().any(|a| a.id == item))
            || self.stars.values().any(|s| {
                s.items.iter().any(|i| i.id == item)
                    || s.ai.items.iter().chain(&s.ai.flying).any(|i| i.id == item)
            })
            || self.stored_items.iter().any(|i| i.item.id == item);
        present.then_some(item)
    }

    /// Звезду держит под защитой идущий скрипт: у звезды скрипта сейва (`ScriptRec::stars`,
    /// по имени) в описании файла `.scr` стоит «защищать». Скрипт без подложенного файла — по списку слепка
    /// `AiWorld::script_protected` (тот же признак, прочитанный при разборе сейва).
    pub fn script_protects(&self, star: StarId) -> bool {
        self.ai.scripts.scripts.iter().any(|rec| {
            let mine = rec.stars.iter().filter(|st| st.star == star);
            match self.script_code.get(&rec.file) {
                Some(code) => mine.into_iter().any(|st| {
                    code.file
                        .stars
                        .iter()
                        .any(|f| f.protect && f.name == st.name)
                }),
                None => mine.count() > 0 && self.ai.script_protected.contains(&star),
            }
        }) || (self.ai.scripts.scripts.is_empty() && self.ai.script_protected.contains(&star))
    }

    /// Звезда защищена от доминаторов и клана: признак
    /// `NoComeKlingToStar` или идущий сейчас скрипт с «защищать».
    pub(crate) fn star_protected(&self, star: StarId) -> bool {
        self.stars.get(&star).is_some_and(|s| s.ai.no_dominators) || self.script_protects(star)
    }

    /// Конец игры: первый поставленный остаётся. Сведения для текста причины 4 (коалиция,
    /// победа пиратов, серии боссов) клиенту даёт вид игрока.
    pub fn end_game(&mut self, reason: i32, custom: Option<crate::aidata::CustomEnd>) {
        if self.ai.game_end.is_some() {
            return;
        }
        // Код ответа, который сам ставит следующий экран: событие своего конца остаётся, конца игры
        // нет.
        let kept = self.script_flow.no_end.is_some();
        if kept {
            self.script_flow.no_end = Some(Some(if custom.is_some() { -1 } else { reason }));
        }
        self.script_log
            .push(format!("конец игры: причина {reason}"));
        // Свой конец скрипта — событие галактики: текст и картинка.
        if let Some(c) = &custom {
            let kind = if c.win { "CustomWin" } else { "CustomLose" };
            self.galaxy_event(kind, Vec::new(), vec![c.text.clone(), c.pic.clone()]);
        }
        if kept {
            return;
        }
        self.ai.game_end = Some(crate::aidata::GameEnd {
            reason,
            day: self.day as i32,
            custom,
        });
        // Ключи «победы».
        self.ach_victory();
    }

    /// `NoJump([v])`: признак «прыжки запрещены» у игрока скрипта (`Player()`; в
    /// кооперативе у каждого свой). Итог — признак до изменения; `Some(v)` — признак := `v`. Игрока нет — `false`.
    pub(crate) fn script_no_jump(&mut self, v: Option<bool>) -> bool {
        let Some(s) = script_player(self).and_then(|id| self.ships.get_mut(&id)) else {
            return false;
        };
        let was = s.ai.no_jump;
        if let Some(v) = v {
            s.ai.no_jump = v;
        }
        was
    }
}

/// Предметы корабля по порядку `ShipItems`: корпус первым, затем остальные по списку.
fn ship_item_ids(s: &Ship) -> Vec<u32> {
    let eq = &s.gear.equipment;
    let hull = eq.iter().filter(|i| i.kind == 42).map(|i| i.id);
    hull.chain(eq.iter().filter(|i| i.kind != 42).map(|i| i.id))
        .collect()
}

fn ship_ref(id: u32) -> Value {
    Value::Dword(ship_ref_raw(id))
}

fn ship_ref_raw(id: u32) -> u32 {
    REF_SHIP | id
}

/// Служебная функция хоста: приказы состояния корабля после `ChangeState`. Имени с `$`
/// в скриптах игры нет.
const STATE_ORDERS: &str = "$StateOrders";

/// Хост скрипта номер `script` в мире.
struct Host<'a> {
    w: &'a mut World,
    script: usize,
    code: Arc<Compiled>,
    /// Смены состояния, ждущие кода входа и дня: (корабль, состояние).
    pending: Vec<(u32, i32)>,
    /// `CurShip` блока (для кода, исполняемого по месту вызова: `DAdd`).
    cur: u32,
    /// Код текста ответов, ждущий исполнения по месту `DAdd`.
    pending_code: Vec<Vec<Stmt>>,
    /// Буфер разговора — у кода диалога, реплики и ответа (`scripts/dialog.rs`); иначе `None`.
    dialog: Option<DialogBuf>,
    /// Код вызвал `GRun()` — запросить запуск.
    grun: bool,
    form_req: Option<String>,
}

impl Host<'_> {
    fn obj(v: &Value, kind: u32) -> Option<u32> {
        match v {
            Value::Dword(x) if x & REF_MASK == kind => Some(x & !REF_MASK),
            _ => None,
        }
    }

    fn arg_i(args: &[Value], i: usize) -> i64 {
        args.get(i).map_or(0, Value::as_i64)
    }

    fn rec(&self) -> Option<&mv_script::state::ScriptRec> {
        self.w.ai.scripts.scripts.get(self.script)
    }

    fn modal(&mut self, ask: crate::modal::Ask) -> Result<Value, String> {
        // Автобот без хозяина: отвечать некому, ждать нечего.
        if self.w.autobot_screen().is_some() {
            return Ok(ask.value(&crate::modal::Answer::Cancel));
        }
        let player = script_player(self.w);
        if let crate::modal::Ask::Message { text, .. } = &ask
            && !self.w.modal.can_wait()
        {
            if let Some(sid) = player {
                self.w.script_boxes.push((sid, text.clone()));
            }
            return Ok(Value::Empty);
        }
        self.w
            .modal
            .take(ask, player)
            .ok_or_else(|| "окно ждёт ответа игрока".to_string())
    }

    /// Клиентская функция `func` с итогом (`crate::modal::Ask::Ui`): вопрос клиенту игрока скриптов; ответ с
    /// [`crate::modal::UI_ERROR`] — исключение скрипта.
    fn ui_ask(&mut self, func: &str, a: &[Value]) -> Result<Value, String> {
        let args = a
            .iter()
            .map(|v| match v {
                Value::Str(s) => s.clone(),
                Value::Int(x) => x.to_string(),
                Value::Dword(x) => x.to_string(),
                Value::Float(x) => x.to_string(),
                _ => String::new(),
            })
            .collect();
        let v = self.modal(crate::modal::Ask::Ui {
            func: func.to_string(),
            args,
        })?;
        match v {
            Value::Str(s) if s.starts_with(crate::modal::UI_ERROR) => {
                Err(s[crate::modal::UI_ERROR.len()..].to_string())
            }
            // Кнопка закрыла экран корабля: остаток кода не исполняется.
            Value::Str(s) if s == crate::modal::UI_STOP => {
                self.w.script_flow.stop = true;
                Ok(Value::Empty)
            }
            v => Ok(v),
        }
    }

    /// `CurrentForm()`: имя верхнего экрана — у события экрана известно миру, иначе вопрос клиенту.
    fn current_form(&mut self) -> Result<Value, String> {
        match self.w.form_now.or_else(|| self.w.autobot_screen()) {
            Some(f) => Ok(Value::Str(f.to_string())),
            None => self.ui_ask("CurrentForm", &[]),
        }
    }

    /// Клиентское событие без итога — игроку скриптов.
    /// Клиентское событие скрипта игроку скриптов. Эффект посреди плёнки суток его звезды — в плёнку на кадре шага; иначе — сразу.
    fn ui_event(&mut self, e: crate::modal::ScriptUi) {
        let Some(sid) = script_player(self.w) else {
            return;
        };
        if let (Some((star, frame)), crate::modal::ScriptUi::Effect { name, x, y, scale }) =
            (self.player_film(), &e)
        {
            self.w.film_fx.push((
                star,
                mv_film::ScriptFx {
                    frame,
                    name: name.clone(),
                    x: *x as f32,
                    y: *y as f32,
                    scale: *scale,
                    ..Default::default()
                },
            ));
            return;
        }
        // Вспышки кода дня Г5 идут поверх начатой плёнки: в партии их видят все игроки этой звезды.
        use crate::modal::ScriptUi::{Effect, Shot};
        if let Some((star, mv_film::TAIL_START)) = self.w.film_step
            && matches!(e, Effect { .. } | Shot(_))
        {
            let others: Vec<ShipId> = (self.w.players.values().map(|p| p.ship))
                .filter(|&id| id != sid && self.w.ships.get(&id).is_some_and(|s| s.star == star))
                .collect();
            for id in others {
                self.w.script_ui.push((id, e.clone()));
            }
        }
        self.w.script_ui.push((sid, e));
    }

    fn log(&mut self, s: String) {
        self.w.script_log.push(s);
    }
}

/// Функции, которые меняют снаряжение или груз корабля игрока, а показателей не пересчитывают; корпус кораблю без корпуса `AddItemToShip` считает сама.
const QUIET_GEAR: [&str; 8] = [
    "PlayerEqSet",
    "AddItemToShip",
    "GetItemFromShip",
    "GetArtFromShip",
    "GoodsAdd",
    "DropItem",
    "DropScriptItem",
    "GoodsDrop",
];

impl ScriptHost for Host<'_> {
    fn library_call(&mut self, signature: &str, args: &[Value]) -> Result<Value, String> {
        // PlanetWarriors возвращает ссылку на обычный корабль, в том
        // числе для функций библиотек. Возвращаем его и при ошибке вызова.
        let lent = self.lend_garrison(args);
        let result = self.invoke_library(signature, args);
        self.return_garrison(lent);
        result
    }
    fn library_import(&self, lib: &str, name: Option<&str>) -> Result<Vec<Var>, String> {
        let tree = &self.w.cfg_main;
        match name {
            Some(n) => Ok(vec![Var {
                name: n.to_owned(),
                value: libraries::import(tree, lib, n)?,
            }]),
            None => libraries::all(tree, lib),
        }
    }
    fn system_seed(&mut self) -> &mut u32 {
        &mut self.w.ai.sys_rng
    }

    fn rnd(&mut self, a: i32, b: i32) -> i32 {
        let mut r = crate::ai::rng::ShipRng(self.w.ai.rng);
        let v = r.int(a, b);
        self.w.ai.rng = r.0;
        v
    }

    fn state_number(&self, name: &str) -> i32 {
        self.code
            .file
            .states
            .iter()
            .position(|s| s.name == name)
            .map_or(-1, |i| i as i32)
    }

    fn try_change_state(&mut self, ship: u32, target: &Value) -> Result<(), String> {
        let state = match target {
            Value::Str(name) => {
                let i = self.state_number(name);
                if i < 0 {
                    return Err(format!("Error.Script ChangeState {name}"));
                }
                i
            }
            _ => target.as_i64() as i32,
        };
        if ship & !REF_MASK == 0 || !self.w.ships.contains_key(&(ship & !REF_MASK)) {
            return Err("Error.Script ChangeState: нет корабля".into());
        }
        self.change_state(ship, state);
        Ok(())
    }

    fn change_state(&mut self, ship: u32, state: i32) {
        let ship = ship & !REF_MASK;
        // У NPC только одна привязка. Код входа и дня остаётся кодом вызывающего скрипта.
        let player = self
            .w
            .ships
            .get(&ship)
            .is_some_and(|s| s.human || s.player.is_some() || self.w.is_player_ship(s));
        let scripts = &mut self.w.ai.scripts.scripts;
        let record = if player {
            scripts.get_mut(self.script)
        } else {
            scripts
                .iter_mut()
                .find(|r| r.ships.iter().any(|s| s.ship == ship))
        };
        if let Some(rec) = record
            && let Some(s) = rec.ships.iter_mut().find(|s| s.ship == ship)
        {
            s.state = state;
            self.pending.push((ship, state));
            if let Some(b) = self
                .w
                .ai
                .script_ships
                .iter_mut()
                .find(|b| b.ship == ship && b.script == rec.file)
            {
                b.state = state;
            }
        }
    }

    fn out_args(&mut self) -> Vec<(usize, Value)> {
        std::mem::take(&mut self.w.script_out)
    }

    fn arg_names(&mut self, names: Vec<String>) {
        self.w.script_names = names;
    }

    fn operator_kinds(&mut self, key: Option<usize>, code: &[Stmt]) -> Option<&mut Vec<u8>> {
        let all = &mut self.w.ai.scripts;
        if let Some(k) = key
            && k & DATA_VARS != 0
        {
            if !all.data_vars.contains_key(&k) {
                all.data_kinds.remove(&k);
            }
            return Some(all.data_kinds.entry(k).or_default());
        }
        if key.is_none() && !std::ptr::eq(code, self.code.turn.as_slice()) {
            return None;
        }
        let kinds = &mut all.scripts.get_mut(self.script)?.operator_kinds;
        if let Some(k) = key
            && k & LINK_VARS != 0
        {
            let link = k >> LINK_SHIFT;
            kinds.retain(|&old, _| old.is_none_or(|v| v == k || v >> LINK_SHIFT != link));
        }
        Some(kinds.entry(key).or_default())
    }

    fn load_vars(&mut self, key: usize) -> Vec<Var> {
        self.vars_slot(key).map(std::mem::take).unwrap_or_default()
    }

    fn store_vars(&mut self, key: usize, vars: Vec<Var>) {
        if let Some(slot) = self.vars_slot(key) {
            *slot = vars;
        }
    }

    fn park_vars(&mut self, key: usize, vars: Vec<Var>) -> Result<(), Vec<Var>> {
        let owner = self.vars_owner(key);
        self.w.script_flow.live.push((owner, key, vars));
        Ok(())
    }

    fn unpark_vars(&mut self) -> Vec<Var> {
        self.w.script_flow.live.pop().map_or(Vec::new(), |l| l.2)
    }

    fn switch_ship(&mut self, ship: &Value) -> Value {
        let id = Self::obj(ship, REF_SHIP).unwrap_or(0);
        let old = std::mem::replace(&mut self.cur, id);
        if old == 0 {
            Value::Dword(0)
        } else {
            ship_ref(old)
        }
    }

    fn nested(&mut self) -> Vec<(Value, Vec<Stmt>)> {
        let code = self.code.clone();
        let mut out = Vec::new();
        for (ship, state) in std::mem::take(&mut self.pending) {
            let Ok(i) = usize::try_from(state) else {
                continue;
            };
            // `CurShip`, текущий корабль и `EndState` кода входа — ещё вызвавшего кода.
            if let Some(c) = code.enter.get(i) {
                out.push((Value::Empty, c.clone()));
            }
            out.push((
                ship_ref(ship),
                vec![mv_script::lang::Stmt::Expr(mv_script::lang::Expr::Call(
                    Box::new(mv_script::lang::Expr::Name(STATE_ORDERS.into())),
                    vec![mv_script::lang::Expr::Dword(ship_ref_raw(ship))],
                ))],
            ));
            if let Some(c) = code.day.get(i) {
                out.push((ship_ref(ship), c.clone()));
            }
        }
        let cur = if self.cur == 0 {
            Value::Dword(0)
        } else {
            ship_ref(self.cur)
        };
        for c in std::mem::take(&mut self.pending_code) {
            out.push((cur.clone(), c));
        }
        out
    }

    /// Вызов функции мира с переменными блока: на время вызова переменные возвращаются в мир — код действия того же
    /// скрипта, вызванный изнутри функции, видит и меняет их.
    fn try_call_vars(
        &mut self,
        name: &str,
        args: &[Value],
        globals: &mut Vec<Var>,
        locals: &mut Vec<Var>,
    ) -> Result<Option<Value>, String> {
        if matches!(name, "MusicControls" | "StartMusic")
            && let Some(result) = self.api17(name, args)
        {
            return result.map(Some);
        }
        // Эти вызовы не меняют переменные вызывающего блока. Отдаём
        // скрипту причину отказа, в том числе имя недостающего орудия.
        let result = match name {
            "CreateCustomWeapon" => self.api2_p2(name, args),
            "StarHostileFaction" => self.mod_api(name, args),
            _ => None,
        };
        if let Some(result) = result {
            return result.map(Some);
        }
        if name == "CT" && args.is_empty() {
            return Err("Error.Script CT".into());
        }
        if name == "ScriptRun" && args.len() < 3 {
            return Err("Error.Script ScriptRun".into());
        }
        if name == "IdToShip" && args.is_empty() {
            return Err("Count variable : IdToShip".into());
        }
        let result = self.call_vars(name, args, globals, locals);
        if std::mem::take(&mut self.w.script_flow.stop) {
            return Err(mv_script::STOP.into());
        }
        if name == "IdToShip"
            && args.get(1).is_some_and(|v| mv_script::run::to_int(v) != 0)
            && mv_script::run::to_int(&args[0]) != 0
            && result == Some(Value::Dword(0))
        {
            return Err(format!(
                "function TGalaxy.IdToShip, id = {}",
                mv_script::run::to_int(&args[0]) as u32
            ));
        }
        Ok(result)
    }

    fn call_vars(
        &mut self,
        name: &str,
        args: &[Value],
        globals: &mut Vec<Var>,
        locals: &mut Vec<Var>,
    ) -> Option<Value> {
        let own = self.script < self.w.ai.scripts.scripts.len()
            && self.w.ai.scripts.scripts[self.script].init_vars.is_empty();
        self.w.ai.scripts.globals = std::mem::take(globals);
        if own {
            self.w.ai.scripts.scripts[self.script].init_vars = std::mem::take(locals);
        }
        let owner = self.script;
        self.script = self.w.current_script.unwrap_or(owner);
        let previous_code = self.code.clone();
        if self.script != owner
            && let Some(code) = self.rec().and_then(|r| self.w.script_code.get(&r.file))
        {
            self.code = code.clone();
        }
        let r = if self.script == usize::MAX
            && owner != usize::MAX
            && matches!(
                name,
                "ShipOut"
                    | "ShipJoin"
                    | "GroupToShip"
                    | "ChangeState"
                    | "StateIs"
                    | "LinkItemToScript"
            ) {
            self.log(format!(
                "ошибка {name}: после ScriptRun нет текущего скрипта"
            ));
            self.w.script_flow.stop = true;
            Some(Value::Empty)
        } else {
            self.call(name, args)
        };
        self.code = previous_code;
        self.script = owner;
        *globals = std::mem::take(&mut self.w.ai.scripts.globals);
        if own && let Some(rec) = self.w.ai.scripts.scripts.get_mut(self.script) {
            *locals = std::mem::take(&mut rec.init_vars);
        }
        r
    }

    fn constant(&mut self, name: &str) -> Option<Value> {
        item_kind(name)
            .map(|k| Value::Dword(u32::from(k)))
            .or_else(|| named_const(name).map(Value::Int))
    }

    fn call(&mut self, name: &str, args: &[Value]) -> Option<Value> {
        // Выдача и изъятие показателей не пересчитывают: общий пересчёт после
        // команды игрока ловит только то, что изменили до них и после.
        if QUIET_GEAR.contains(&name)
            && let Some(b) = self.w.counted.take()
        {
            let owed = self.w.uncounted(&b);
            let r = self.call(name, args);
            let now = (self.w.ships.get(&b.0))
                .filter(|_| !owed)
                .map(|s| Box::new((s.id, s.gear.clone(), s.ai.cargo)));
            self.w.counted = Some(now.unwrap_or(b));
            return r;
        }
        // Код держит ссылку и в целой переменной:
        // функции узнают ссылку по виду dword. Число то же самое.
        let whole = |v: &Value| match v {
            Value::Int(x) if (REF_STAR as i32..(REF_ITEM + 0x1000_0000) as i32).contains(x) => {
                Value::Dword(*x as u32)
            }
            v => v.clone(),
        };
        let refs: Vec<Value>;
        let args = if (args.iter()).any(|v| matches!(v, Value::Int(x) if *x >= REF_STAR as i32)) {
            refs = args.iter().map(whole).collect();
            &refs[..]
        } else {
            args
        };
        let args = &*self.bound_items(name, args);
        // Вступивший в группу или отправленный к звезде воин остаётся в списке звезды. Некорректная цель не меняет гарнизон.
        let enlisted = match name {
            "ShipJoin" if self.rec().is_some() => args.get(1),
            "MakeShipEnterStar" | "ShipChangeStar"
                if (name == "ShipChangeStar" || args.len() >= 4)
                    && args
                        .get(1)
                        .and_then(|v| Self::obj(v, REF_STAR))
                        .is_some_and(|id| self.w.stars.contains_key(&id)) =>
            {
                args.first()
            }
            _ => None,
        };
        if let Some(id) = enlisted.and_then(|v| Self::obj(v, REF_SHIP))
            && !self.w.ships.contains_key(&id)
            && let Some(pid) = self
                .w
                .garrison
                .iter()
                .find_map(|(&p, g)| g.iter().any(|s| s.id == id).then_some(p))
        {
            crate::ai::galaxy::enlist_from_garrison(self.w, pid, id);
        }
        // При переносе действующий воин снимается с гарнизона насовсем. Перенос сам
        // проверит назначение до изъятия. Упакованный дрон по-прежнему предоставляется на время.
        let transfer = name == "TransferShip"
            && args
                .first()
                .and_then(|v| Self::obj(v, REF_SHIP))
                .is_some_and(|id| {
                    !self.w.ships.contains_key(&id) && self.w.drone_key(id).is_none()
                });
        let lent = self.lend_garrison(if transfer { &args[1..] } else { args });
        let r = self.call_api(name, args);
        self.return_garrison(lent);
        r
    }
}

/// Функции, которые требуют ровно столько аргументов: у них и лишний — ошибка
/// кода. Прочим лишнее не мешает, а недостачу каждая проверяет сама.
fn exact_args(name: &str) -> Option<usize> {
    Some(match name {
        "AutoBattle"
        | "BlazerLanding"
        | "BlinkingWarning"
        | "ConName"
        | "ConStars"
        | "DAdd"
        | "DChange"
        | "EtherDelete"
        | "EtherIdAdd"
        | "EtherIdDelete"
        | "GCntRun"
        | "GalaxyStar"
        | "GameDateTxtByTurn"
        | "GetGameOptions"
        | "GetOwner"
        | "GroupCount"
        | "GroupToShip"
        | "HaveProgramm"
        | "Hitpoints"
        | "HullDamage"
        | "Id"
        | "IdToItem"
        | "IdToPlanet"
        | "IsPlayer"
        | "ItemExist"
        | "Name"
        | "NearCivilPlanet"
        | "NewsAdd"
        | "PlanetName"
        | "RangerPlaceInRating"
        | "ResourceExist"
        | "ShipArmor"
        | "ShipCntWeapon"
        | "ShipDestroyType"
        | "ShipDroidRepair"
        | "ShipFind"
        | "ShipFreeSpace"
        | "ShipFuelLow"
        | "ShipGroup"
        | "ShipHookPower"
        | "ShipHookRange"
        | "ShipInCurScript"
        | "ShipInGameEvent"
        | "ShipInNormalSpace"
        | "ShipIsTakeoff"
        | "ShipJump"
        | "ShipName"
        | "ShipProtectability"
        | "ShipRadarRange"
        | "ShipRank"
        | "ShipScanerPower"
        | "ShipSpeed"
        | "ShipStar"
        | "ShipStrengthInAverageRanger"
        | "ShipStrengthInBestRanger"
        | "ShipWealth"
        | "ShortName"
        | "Sound"
        | "StarMapBlinkingMessage"
        | "StarName"
        | "StarToCon"
        | "Tips"
        | "TipsState" => 1,
        "ConStar" | "CountTurn" | "DecayGoods" | "DeleteEquipment" | "Dist2Star"
        | "DropScriptItem" | "GetRelationPlanet" | "GoodsCost" | "GoodsCount"
        | "GoodsRuinsForBuy" | "GroupIn" | "GroupSetBad" | "HoleCreate" | "ItemCount"
        | "ItemIn" | "MsgAdd" | "SetName" | "ShipInPlanet" | "ShipInStar" | "ShipSetBad"
        | "ShipWeapon" | "StarAngle" | "UpsurgeGoods" => 2,
        "ConChangeRelationToRanger"
        | "GlobalRelationsPlanets"
        | "GoodsAdd"
        | "PlanetSetGoods"
        | "SetRelationGroup"
        | "SetRelationPlanet"
        | "ShipSetPartner" => 3,
        "GlobalRelationsShips" => 4,
        "ChangeGlobalRelationsPlanets" | "StarAngleBetween" => 5,
        "ChangeGlobalRelationsShips" => 6,
        _ => return None,
    })
}

/// Аргумент номер `i` функции `name` — сама привязка предмета (её запись), а не предмет в ней.
fn takes_binding(name: &str, i: usize) -> bool {
    match name {
        "UselessItemCreate" | "LinkItemToScript" => i == 1,
        "GoodsDrop" => i == 3,
        "DropItem" => i >= 2,
        // Только прямые ссылки на предмет.
        "ItemCharge" | "FindItemInStorage" | "SetName" => i == 0,
        // В списке корабля, магазина и звезды запись не находится, на корабль её не положить.
        "GetItemFromShip" | "GetArtFromShip" | "GetItemFromShop" | "GetItemFromStar"
        | "AddItemToShip" => i == 1,
        "WeaponHit" => i == 2,
        "CanSellItem"
        | "ItemOnActCode"
        | "ItemOnUseCode"
        | "ScriptItemData"
        | "ScriptItemTextData"
        | "ItemInScript"
        | "ReleaseItemFromScript" => i == 0,
        _ => false,
    }
}

impl Host<'_> {
    /// Чей ключ переменных: скрипт кода; у кода из данных — ничей.
    fn vars_owner(&self, key: usize) -> usize {
        if key & DATA_VARS != 0 {
            usize::MAX
        } else {
            self.script
        }
    }

    /// Где лежат переменные кода `key`: у идущего кода, который позвал мир, — в [`flow::ScriptFlow::live`], иначе — в
    /// записи скрипта или, у кода из данных, галактики.
    fn vars_slot(&mut self, key: usize) -> Option<&mut Vec<Var>> {
        let owner = self.vars_owner(key);
        let live = &mut self.w.script_flow.live;
        if let Some(l) = (live.iter_mut().rev()).find(|l| (l.0, l.1) == (owner, key)) {
            return Some(&mut l.2);
        }
        let all = &mut self.w.ai.scripts;
        if key & DATA_VARS != 0 {
            return Some(all.data_vars.entry(key).or_default());
        }
        let vars = &mut all.scripts.get_mut(owner)?.block_vars;
        if key & LINK_VARS != 0 {
            // Текст привязки сменился — переменные прежнего кода не нужны.
            let link = key >> LINK_SHIFT;
            vars.retain(|&k, _| k == key || k >> LINK_SHIFT != link);
        }
        Some(vars.entry(key).or_default())
    }

    /// Имя предмета скрипта — привязка. Функции предметов берут её наравне с предметом: отдаём им сам
    /// предмет; пустая привязка остаётся собой.
    fn bound_items<'a>(&self, name: &str, args: &'a [Value]) -> std::borrow::Cow<'a, [Value]> {
        let item = |i: usize, v: &Value| {
            if takes_binding(name, i) {
                return None;
            }
            let (_, id) = self.script_item_id(Some(v))?;
            (id != 0).then_some(Value::Dword(REF_ITEM | id))
        };
        if !args.iter().enumerate().any(|(i, v)| item(i, v).is_some()) {
            return args.into();
        }
        args.iter()
            .enumerate()
            .map(|(i, v)| item(i, v).unwrap_or_else(|| v.clone()))
            .collect()
    }

    /// Запись в мир. Номер суток
    /// (`CurTurn(v)`) партия не переписывает: по нему идут ходы, плёнки и сохранения всех игроков.
    fn write_world(&mut self, name: &str, a: &[Value]) {
        let day = self.w.day;
        match (name, a) {
            ("PlanetOwner" | "PlanetEco" | "PlanetRace", [p, v, ..]) => {
                let v = v.as_i64() as i32;
                let Some(p) = Self::obj(p, REF_PLANET).and_then(|id| self.w.planets.get_mut(&id))
                else {
                    return;
                };
                match name {
                    "PlanetOwner" => p.owner = v,
                    "PlanetRace" => p.race = v,
                    _ => p.econ.economy = v as u8,
                }
            }
            ("CoalitionDefeated", [v, ..]) => {
                if let Some(d) = self.w.ai.boss_turns.get_mut(13) {
                    *d = if v.as_i64() == 1 { day as _ } else { 0 };
                }
            }
            ("CurTurn", [v]) => {
                let v = v.as_i64();
                self.log(format!("CurTurn({v}): номер суток партии не меняется"));
            }
            _ => {}
        }
    }

    fn lend_garrison(&mut self, args: &[Value]) -> Vec<ShipId> {
        let mut out = Vec::new();
        for v in args {
            let Some(id) = Self::obj(v, REF_SHIP).filter(|&id| id != 0) else {
                continue;
            };
            if self.w.ships.contains_key(&id) {
                continue;
            }
            let found = self
                .w
                .garrison
                .values()
                .flatten()
                .find(|s| s.id == id)
                .or_else(|| {
                    self.w
                        .drone_key(id)
                        .and_then(|key| self.w.drone_records.get(&key))
                })
                .cloned();
            if let Some(s) = found {
                self.w.ships.insert(id, s);
                out.push(id);
            }
        }
        out
    }

    /// Воины гарнизонов — назад из списка кораблей на свои места; уничтоженный вызовом — и из гарнизона.
    fn return_garrison(&mut self, lent: Vec<ShipId>) {
        for id in lent {
            let back = self.w.ships.remove(&id);
            if let Some((&key, _)) = self.w.drone_records.iter().find(|(_, s)| s.id == id) {
                if let Some(s) = back {
                    self.w.drone_records.insert(key, s);
                } else {
                    self.w.drone_records.remove(&key);
                }
                continue;
            }
            for list in self.w.garrison.values_mut() {
                if let Some(i) = list.iter().position(|s| s.id == id) {
                    match back {
                        Some(s) => list[i] = s,
                        None => {
                            list.remove(i);
                        }
                    }
                    break;
                }
            }
        }
    }

    /// Функция игры. Мод держит ссылку и в переменной, объявленной целой (`int goods = CreateGoods(…)` у `ExpBK`, артефакт
    /// наёмника у `ShuMercs`): для игры это те же четыре байта. Целое, которое указывает на живой объект, — ссылка.
    fn call_api(&mut self, name: &str, args: &[Value]) -> Option<Value> {
        if !args
            .iter()
            .any(|v| matches!(v, Value::Int(x) if *x as u32 & REF_MASK != 0))
        {
            return self.call_api_with(name, args);
        }
        let args: Vec<Value> = args.iter().map(|v| self.int_ref(v)).collect();
        self.call_api_with(name, &args)
    }

    fn int_ref(&mut self, v: &Value) -> Value {
        let Value::Int(x) = v else {
            return v.clone();
        };
        let raw = *x as u32;
        let id = raw & !REF_MASK;
        let alive = match raw & REF_MASK {
            REF_STAR => self.w.stars.contains_key(&id),
            REF_PLANET => self.w.planets.contains_key(&id),
            REF_SHIP => self.w.ships.contains_key(&id),
            REF_ITEM => id != 0 && self.item_mut(id).is_some(),
            _ => false,
        };
        if alive { Value::Dword(raw) } else { v.clone() }
    }

    /// Ошибка вызова — в журнал, с именем скрипта и кораблём: без них её не найти.
    fn log_error(&mut self, what: &str) {
        let file = self.rec().map_or("—", |r| r.file.as_str());
        self.log(format!(
            "ОШИБКА Error.Script {what} — {file}, CurShip={}",
            self.cur
        ));
    }

    /// На границе try_call_vars сигнал прерывает именно исполняемый блок.
    fn object_error(&mut self, name: &str) -> Value {
        self.log_error(name);
        self.w.script_flow.stop = true;
        Value::Empty
    }

    fn call_api_with(&mut self, name: &str, args: &[Value]) -> Option<Value> {
        let ship = || args.first().and_then(|v| Self::obj(v, REF_SHIP));
        let bad = match name {
            "ShipStar" | "GetShipPlanet" => ship().is_none_or(|id| {
                !self.w.ships.contains_key(&id)
                    && !(name == "GetShipPlanet"
                        && self
                            .w
                            .bridges
                            .values()
                            .any(|b| b.mode > 0 && b.station.id == id && id != 0))
            }),
            "PlanetToStar" => args
                .first()
                .and_then(|v| Self::obj(v, REF_PLANET))
                .is_none_or(|id| !self.w.planets.contains_key(&id)),
            "ShipStatus" => !ship()
                .and_then(|id| self.w.ships.get(&id))
                .is_some_and(|s| self.w.is_ranger_ship(s)),
            _ => false,
        };
        if bad {
            return Some(self.object_error(name));
        }
        if (name == "EtherState" && args.is_empty())
            || (name == "Ether" && args.len() < 3)
            || (name == "RelationToRanger" && args.len() < 2)
        {
            self.log_error(name);
            return None;
        }
        if let Some(n) = exact_args(name).filter(|&n| n != args.len()) {
            self.log_error(&format!("{name}: ровно {n} арг., а их {}", args.len()));
            return None;
        }
        if name == STATE_ORDERS {
            if let Some(ship) = args.first().and_then(|v| Self::obj(v, REF_SHIP))
                && self
                    .w
                    .ships
                    .get(&ship)
                    .is_some_and(|s| !s.human && s.player.is_none())
            {
                self.w.apply_state_order(ship);
                self.w.state_guns(ship);
                // Затем проверка выполнения и подбора.
                self.w.state_pickup(ship);
            }
            return Some(Value::Empty);
        }
        if let Some(r) = self.strict_api(name, args) {
            return match r {
                Ok(v) => Some(v),
                Err(e) => {
                    self.log(format!("ОШИБКА {e}"));
                    None
                }
            };
        }
        if let Some(v) = self.dialog_api(name, args) {
            return Some(v);
        }
        if let Some(v) = self.read_world(name, args) {
            // Итог — прежнее значение, запись — после чтения.
            self.write_world(name, args);
            return Some(v);
        }
        if let Some(v) = self.read_groups(name, args) {
            self.write_world(name, args);
            return Some(v);
        }
        if let Some(v) = self.places(name, args) {
            return Some(v);
        }
        if let Some(v) = self.births(name, args) {
            return Some(v);
        }
        if let Some(v) = self.ship_fields(name, args) {
            return Some(v);
        }
        if let Some(v) = self.gear_api(name, args) {
            return Some(v);
        }
        if let Some(v) = self.launch_api(name, args) {
            return Some(v);
        }
        if let Some(v) = self.tutorial_api(name, args) {
            return Some(v);
        }
        if let Some(v) = self.arcade_api(name, args) {
            return Some(v);
        }
        if let Some(v) = self.end_api(name, args) {
            return Some(v);
        }
        match self
            .hand_api(name, args)
            .or_else(|| self.ui_code_api(name, args))
            .or_else(|| self.api16(name, args))
            .or_else(|| self.api17(name, args))
            .or_else(|| self.api_more(name, args))
            .or_else(|| self.api_more2(name, args))
            .or_else(|| self.api_more3(name, args))
            .or_else(|| self.api_more4(name, args))
            .or_else(|| self.api_places(name, args))
            .or_else(|| self.api_more5(name, args))
            .or_else(|| self.api_more6(name, args))
            .or_else(|| self.api_more7(name, args))
            .or_else(|| self.api_more8(name, args))
            .or_else(|| self.api_count(name, args))
            .or_else(|| self.api2_p1(name, args))
            .or_else(|| self.api2_p2(name, args))
            .or_else(|| self.api2_p3(name, args))
            .or_else(|| self.api2_p4(name, args))
            .or_else(|| self.api2_p5(name, args))
            .or_else(|| self.api2_p6(name, args))
            .or_else(|| self.api2_p7(name, args))
            .or_else(|| self.objects(name, args))
            .or_else(|| self.api2_p8(name, args))
            .or_else(|| self.sru_api(name, args))
            .or_else(|| self.mod_api(name, args))
            .or_else(|| self.projectile_api(name, args))
            .or_else(|| self.api_requests(name, args))
            .or_else(|| self.act_api(name, args))
            .or_else(|| self.info_api(name, args))
            .or_else(|| self.api387_gal(name, args))
            .or_else(|| self.api387_ship(name, args))
        {
            Some(Ok(v)) => return Some(v),
            Some(Err(e)) => {
                // Окно скрипта ждёт ответа: блок обрывается молча, единица работы откатится (`crate::modal`).
                if !self.w.modal.asking() {
                    self.log(format!("ОШИБКА {e}"));
                }
                return None;
            }
            None => {}
        }
        // При совместном запуске модов одна и та же функция может прийти из разных файлов.
        let file = self.rec().map_or("—", |r| r.file.as_str());
        self.log(format!(
            "ЗАГЛУШКА {name}({} арг.) — {file}, CurShip={}",
            args.len(),
            self.cur
        ));
        Some(Value::Empty)
    }
}

impl Host<'_> {
    /// Чтение мира.
    fn read_world(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        let w = &*self.w;
        let stars: Vec<StarId> = w.stars.keys().copied().collect();
        Some(match name {
            // Игрок: свой корабль, иначе первый вошедший; пока партия пуста — корабль человека слепка (как у
            // `World::player_stars`).
            "Player" => script_player(w).map_or(Value::Dword(0), ship_ref),
            "CurTurn" => Value::Int(w.day as i32),
            "GalaxyStars" => Value::Int(stars.len() as i32),
            "GalaxyStar" => usize::try_from(Self::arg_i(a, 0))
                .ok()
                .and_then(|i| stars.get(i))
                .map_or(Value::Dword(0), |s| Value::Dword(REF_STAR | s)),
            "StarPlanets" => {
                let st = a.first().and_then(|v| Self::obj(v, REF_STAR));
                let Some(list) = st.and_then(|s| w.stars.get(&s)).map(|s| &s.planets) else {
                    return Some(Value::Empty);
                };
                match a.get(1) {
                    None => Value::Int(list.len() as i32),
                    Some(i) => usize::try_from(i.as_i64())
                        .ok()
                        .and_then(|i| list.get(i))
                        .map_or(Value::Dword(0), |p| Value::Dword(REF_PLANET | p)),
                }
            }
            "PlanetOwner" | "PlanetEco" | "PlanetRace" => {
                let p = a.first().and_then(|v| Self::obj(v, REF_PLANET));
                let Some(p) = p.and_then(|p| w.planets.get(&p)) else {
                    return Some(Value::Empty);
                };
                Value::Int(match name {
                    "PlanetOwner" => p.owner,
                    "PlanetRace" => p.race,
                    _ => i32::from(p.econ.economy),
                })
            }
            "GetShipPlanet" => {
                // Мостик: планета игрока — у станции-двойника, у самого игрока — 0.
                let id = a.first().and_then(|v| Self::obj(v, REF_SHIP)).unwrap_or(0);
                let owner = w
                    .bridges
                    .iter()
                    .find(|(_, b)| b.mode > 0 && b.station.id == id)
                    .map(|(&sid, _)| sid);
                let id = match owner {
                    Some(sid) => sid,
                    None if w.bridge_mode(id) > 0 => 0,
                    None => id,
                };
                w.ships
                    .get(&id)
                    .and_then(|s| s.planet)
                    .map_or(Value::Dword(0), |p| Value::Dword(REF_PLANET | p))
            }
            "ShipStar" => {
                let s = a.first().and_then(|v| Self::obj(v, REF_SHIP));
                s.and_then(|s| w.ships.get(&s))
                    .map_or(Value::Dword(0), |s| Value::Dword(REF_STAR | s.star))
            }
            "ShipInNormalSpace" | "ShipIsTakeoff" => {
                let s = a.first().and_then(|v| Self::obj(v, REF_SHIP));
                let s = s.and_then(|s| w.ships.get(&s));
                Value::Int(i32::from(s.is_some_and(|s| {
                    if name == "ShipIsTakeoff" {
                        s.order.kind == OrderKind::TakeOff
                    } else {
                        s.in_space() && s.docked.is_none()
                    }
                })))
            }
            _ => return None,
        })
    }

    /// Группы скрипта, фракции, техника, id.
    fn read_groups(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        let w = &*self.w;
        Some(match name {
            "GroupCount" | "GroupShip" => {
                let g = Self::arg_i(a, 0) as i32;
                let ships: Vec<u32> = self
                    .rec()
                    .map(|r| {
                        r.ships
                            .iter()
                            .filter(|s| s.group == g)
                            .map(|s| s.ship)
                            .collect()
                    })
                    .unwrap_or_default();
                if name == "GroupCount" {
                    Value::Int(ships.len() as i32)
                } else {
                    usize::try_from(Self::arg_i(a, 1))
                        .ok()
                        .and_then(|k| ships.get(k))
                        .map_or(Value::Dword(0), |s| ship_ref(*s))
                }
            }
            "ControlledSystems" => {
                let f = Self::arg_i(a, 0) as u8;
                Value::Int(
                    w.stars
                        .values()
                        .filter(|s| !s.ai.faction && s.ai.control[0] == f)
                        .count() as i32,
                )
            }
            "CoalitionDefeated" => {
                Value::Int(i32::from(w.ai.boss_turns.get(13).is_some_and(|d| *d != 0)))
            }
            "GalaxyTechLevel" => Value::Int(crate::shopdata::tech_level(w)),
            "Id" => Value::Dword(match a.first() {
                Some(Value::Dword(x)) => x & !REF_MASK,
                Some(v) => v.as_i64() as u32,
                None => 0,
            }),
            "IdToShip" => {
                // В частности, GetParFromString возвращает номер дрона строкой.
                let id = a.first().map_or(0, mv_script::run::to_int) as u32;
                if id != 0 && w.script_ship_present(id) {
                    ship_ref(id)
                } else {
                    Value::Dword(0)
                }
            }
            _ => return None,
        })
    }

    /// Положение объекта для `Dist`: звезда — на карте галактики, прочее — в системе; (звезда или 0, x, y).
    fn position(&self, v: &Value) -> Option<(StarId, f64, f64, bool)> {
        let Value::Dword(x) = v else {
            return None;
        };
        let (kind, id) = (x & REF_MASK, x & !REF_MASK);
        let w = &*self.w;
        match kind {
            REF_STAR => w.stars.get(&id).map(|s| (s.id, s.x, s.y, true)),
            // Место скрипта — та же точка системы для Dist и Angle.
            tutorial::REF_PLACE => self
                .place_pos(id as usize)
                .map(|(star, x, y)| (star, x, y, false)),
            REF_PLANET => w.planets.get(&id).map(|p| {
                let (x, y) = p.pos_at(0.0);
                (p.star, x, y, false)
            }),
            REF_SHIP => w.ships.get(&id).map(|s| {
                let (x, y) = match s.planet.and_then(|p| w.planets.get(&p)) {
                    Some(p) => p.pos_at(0.0),
                    None => (s.x, s.y),
                };
                (s.star, x, y, false)
            }),
            _ => None,
        }
    }

    /// Места и пути: `ItemIn`, `Dist`, `IdToPlanet`, `PlanetToStar`,
    /// `StarOwner`, `PlanetPirateClan`, `RelationToRanger`.
    fn places(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        let zero = |v: Option<&Value>| v.is_none_or(|v| v.as_i64() == 0);
        Some(match name {
            "ItemIn" => Value::Int(i32::from(self.item_in(a))),
            "Dist" => {
                if zero(a.first()) || zero(a.get(1)) {
                    return Some(Value::Int(0));
                }
                match (self.point(&a[0]), self.point(&a[1])) {
                    (Some((x, y)), Some((u, v))) => {
                        Value::Int((x - u).hypot(y - v).round_ties_even() as i32)
                    }
                    _ => self.object_error("Dist"),
                }
            }
            "IdToPlanet" => {
                let id = Self::arg_i(a, 0) as u32;
                if self.w.planets.contains_key(&id) {
                    Value::Dword(REF_PLANET | id)
                } else {
                    Value::Dword(0)
                }
            }
            "PlanetToStar" => {
                let p = Self::obj(&a[0], REF_PLANET)?;
                Value::Dword(REF_STAR | self.w.planets.get(&p)?.star)
            }
            "StarOwner" => self.star_owner(a),
            "PlanetPirateClan" => {
                // Главная пиратская планета галактики; нет — 0. Владелец любой: `PC_final` открывает
                // на неё посадку, когда `PlanetOwner(PlanetPirateClan())` стал коалиционным.
                let p = self.w.planets.values().find(|p| p.ai.main_pirate);
                p.map_or(Value::Dword(0), |p| Value::Dword(REF_PLANET | p.id))
            }
            "RelationToRanger" => self.relation_to_ranger(a),
            _ => return None,
        })
    }

    /// `RelationToRanger(объект, рейнджер [, v])`: отношение планеты или корабля к
    /// рейнджеру по его месту в списке рейнджеров галактики; с `v` — записать `v` (0…100), итог — старое. Объект или
    /// рейнджер 0 — итог 0. Корабль без своей таблицы — вычисленное отношение корабля к кораблю, без записи. Рейнджер
    /// не из списка у планеты и корабля со своей таблицей — ошибка кода: прервать блок.
    fn relation_to_ranger(&mut self, a: &[Value]) -> Value {
        let ranger = a
            .get(1)
            .and_then(|v| Self::obj(v, REF_SHIP))
            .filter(|r| *r != 0);
        let (Some(obj), Some(ranger)) = (a.first().filter(|v| v.as_i64() != 0), ranger) else {
            return Value::Int(0);
        };
        let idx = self.w.ai.ranger_ids.iter().position(|x| *x == ranger);
        let new = a.get(2).map(|v| v.as_i64().clamp(0, 100) as u8);
        if let Some(s) = Self::obj(obj, REF_SHIP).and_then(|s| self.w.ships.get(&s))
            && s.ai.relations.is_empty()
        {
            let (s, r) = (s.clone(), self.w.ships.get(&ranger).cloned());
            let v = r.map_or(0, |r| {
                crate::ai::relation::relation(&crate::ai::view::View::new(self.w), &s, &r)
            });
            return Value::Int(v);
        }
        let list = match (Self::obj(obj, REF_SHIP), Self::obj(obj, REF_PLANET)) {
            (Some(s), _) => self.w.ships.get_mut(&s).map(|s| &mut s.ai.relations),
            (_, Some(p)) => self.w.planets.get_mut(&p).map(|p| &mut p.ai.relations),
            _ => None,
        };
        let Some(list) = list else {
            return Value::Int(0);
        };
        match idx.and_then(|i| list.get_mut(i)) {
            Some(r) => {
                let old = *r;
                if let Some(v) = new {
                    *r = v;
                }
                Value::Int(i32::from(old))
            }
            None => self.object_error(&format!(
                "RelationToRanger: {ranger} не в списке рейнджеров ({obj:?})"
            )),
        }
    }

    // У службы доставки SRU проверка маршрута передаёт обеим функциям
    // ссылку GalaxyStar через строковую переменную. Сохраняем проверку вида
    // объекта: голый номер, ссылка на планету и пустая строка не годятся.
    fn route_star(v: &Value) -> Option<u32> {
        match v {
            Value::Str(s) => Self::obj(&Value::Dword(s.parse().ok()?), REF_STAR),
            _ => Self::obj(v, REF_STAR),
        }
    }

    /// `StarOwner(звезда [, v])`: сторона-хозяин звезды — 0 коалиция, 1 доминаторы, 2 пираты
    /// (текущая сторона контроля); с `v` — записать, без иных пересчётов. Звезда 0 — 0.
    fn star_owner(&mut self, a: &[Value]) -> Value {
        let new = a.get(1).map(|v| v.as_i64().clamp(0, 255) as u8);
        let st = a.first().and_then(Self::route_star);
        let Some(st) = st.and_then(|z| self.w.stars.get_mut(&z)) else {
            return Value::Int(0);
        };
        let old = st.ai.control[0];
        if let Some(v) = new {
            st.ai.control[0] = v;
        }
        Value::Int(i32::from(old))
    }

    /// `ItemIn(предмет, где)`: группа скрипта (число < 65 536, кроме первого места каждого списка), звезда, корабль, магазин планеты.
    fn item_in(&self, a: &[Value]) -> bool {
        let Some(item) = self.item_or_record(a.first()) else {
            return false;
        };
        let w = &*self.w;
        let in_ship = |sid: u32, group: bool| {
            let skip = usize::from(group);
            w.ships.get(&sid).is_some_and(|s| {
                s.gear
                    .equipment
                    .iter()
                    .skip(skip)
                    .chain(s.gear.artifacts.iter().skip(skip))
                    .any(|i| i.id == item)
            })
        };
        match a.get(1) {
            Some(Value::Dword(x)) if x & REF_MASK == REF_STAR => w
                .stars
                .get(&(x & !REF_MASK))
                .is_some_and(|s| s.items.iter().any(|i| i.id == item)),
            Some(Value::Dword(x)) if x & REF_MASK == REF_SHIP => in_ship(x & !REF_MASK, false),
            Some(Value::Dword(x)) if x & REF_MASK == REF_PLANET => w
                .planets
                .get(&(x & !REF_MASK))
                .is_some_and(|p| p.shop.iter().any(|i| i.id == item)),
            g => {
                let g = g.map_or(0, Value::as_i64) as i32;
                self.rec().is_some_and(|r| {
                    r.ships
                        .iter()
                        .filter(|s| s.group == g)
                        .any(|s| in_ship(s.ship, true))
                })
            }
        }
    }

    /// `ShipCanJump(s, звезда1, звезда2[, …][, 1])`: нет бака или двигателя — 0; иначе каждый
    /// отрезок между соседними звёздами списка не длиннее дальности прыжка; звезда самого корабля не участвует. С флагом 1
    /// дальность перед отрезком — не больше остатка топлива, и остаток убывает на его длину. Расстояние — округлённое, как
    /// у прыжков ИИ: рейнджерша мода EvoFemRangers с дальностью 21 в игре SRU летит за 21,1. Корабль или звезда
    /// 0 — ошибка кода.
    pub(crate) fn can_jump(&self, a: &[Value]) -> Result<bool, String> {
        if a.len() < 3 {
            return Err("Error.Script CanJump".into());
        }
        let w = &*self.w;
        let empty = |what: &str| format!("Error.Script CanJump: {what} нет");
        let s = Self::obj(&a[0], REF_SHIP).and_then(|id| w.ships.get(&id));
        let s = s.ok_or_else(|| empty("корабля"))?;
        let part = |k: u8| s.gear.equipment.iter().find(|i| i.kind == k && i.installed);
        let (Some(tank), Some(_)) = (part(crate::speed::TANK), part(crate::speed::ENGINE)) else {
            return Ok(false);
        };
        let flag = matches!(a.last(), Some(Value::Int(1)));
        let stars = &a[1..a.len() - usize::from(flag)];
        let stars: Option<Vec<StarId>> = (stars.iter())
            .map(|v| Self::obj(v, REF_STAR).filter(|z| w.stars.contains_key(z)))
            .collect();
        let stars = stars.ok_or_else(|| empty("звезды"))?;
        let mut range = w.jump_range(s);
        let mut fuel = f64::from(tank.fuel);
        for pair in stars.windows(2) {
            let d = (w.star_dist(pair[0], pair[1])).map_or(f64::MAX, f64::round_ties_even);
            if flag {
                range = range.min(fuel);
                fuel -= d;
            }
            if d > range {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Порождение и группа: `BuyRanger`, `ShipJoin`; предметы корабля `ShipItems`, `ItemType`.
    fn births(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        Some(match name {
            "BuyRanger" => {
                let pid = a.first().and_then(|v| Self::obj(v, REF_PLANET))?;
                let p = self.w.planets.get(&pid)?.clone();
                let mut rng = crate::ai::rng::ShipRng(p.ai.rng);
                // Бюджет: не больше 500 000, затем × процент; второй аргумент — процент.
                let percent = a.get(1).map_or(100, Value::as_i64);
                let birth = crate::birth::Birth::Ranger;
                let id = self.w.birth_with(
                    &p,
                    &mut rng,
                    birth,
                    Some((self.w.rules.balance.script_events.ranger_limit, percent)),
                );
                if let Some(pl) = self.w.planets.get_mut(&pid) {
                    pl.ai.rng = rng.0;
                }
                // make_ranger уже добавил столбец отношений и учёл родную планету.
                self.log(format!("BuyRanger({pid}) → {id}"));
                ship_ref(id)
            }
            "ShipFreeFlight" => {
                let ship = a.first().and_then(|v| Self::obj(v, REF_SHIP))?;
                let star = self.w.ships.get(&ship)?.star;
                match Self::arg_i(a, 1) {
                    0 => {
                        // Внутри вызова действует свободный ИИ. После него скрипт
                        // продолжает прежнее состояние и может тут же его сменить.
                        self.w.ai.free_flight.push(ship);
                        self.w.rerun_ship_day(ship);
                        self.w.ai.free_flight.pop();
                    }
                    // У станции — со сдвигом её генератора.
                    1 if self.w.ships[&ship].is_station() => self.w.station_aims_now(ship),
                    1 => self
                        .w
                        .assign_targets_where(star, false, |_, s| s.id == ship),
                    k @ (2 | 3) => {
                        self.w.free_flight_combat(ship, k == 2);
                    }
                    5 => self.w.free_flight_modules(ship),
                    4 => {
                        let s = &self.w.ships[&ship];
                        let mut rng = crate::ai::rng::ShipRng(s.ai.rng);
                        let view = crate::ai::view::View::new(self.w);
                        if let Some(drops) = crate::ai::overload::shed_any(
                            &view,
                            s,
                            &mut rng,
                            self.w.ai.next_item_id,
                        ) {
                            let s = self.w.ships.get_mut(&ship).unwrap();
                            drops.apply(s);
                            s.ai.rng = rng.0;
                            self.w.overload_out(ship, &drops);
                            self.w.refresh(ship);
                        }
                    }
                    6 => {
                        let list = crate::ai::items::pickup_list(
                            &crate::ai::view::View::new(self.w),
                            &self.w.ships[&ship],
                        );
                        self.w.ships.get_mut(&ship).unwrap().ai.pickups = list;
                    }
                    k => self.log(format!("ЗАГЛУШКА ShipFreeFlight({ship}, {k})")),
                }
                Value::Empty
            }
            "ShipItems" => {
                // Ссылка 0 или нет корабля — пусто.
                let Some(s) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_SHIP))
                    .and_then(|sid| self.w.ships.get(&sid))
                else {
                    return Some(Value::Empty);
                };
                let list = ship_item_ids(s);
                match a.get(1) {
                    None => Value::Int(list.len() as i32),
                    Some(i) => usize::try_from(i.as_i64())
                        .ok()
                        .and_then(|i| list.get(i))
                        .map_or(Value::Dword(0), |id| Value::Dword(REF_ITEM | id)),
                }
            }
            "ItemType" => {
                let id = a.first().and_then(|v| Self::obj(v, REF_ITEM));
                let kind = id.and_then(|id| {
                    self.item_mut(id)
                        .map(|i| u32::from(i.kind))
                        .or_else(|| self.space_goods(id).map(|i| u32::from(i.kind)))
                });
                Value::Dword(kind.unwrap_or(0))
            }
            _ => return None,
        })
    }

    /// `ShipJoin(g, s [, состояние [, d0…d3]])`: корабль, кроме игроков партии, выходит из скрипта, где
    /// он есть, и входит в группу `g` этого — без состояния. Затем состояние: начальное группы (нет аргумента или пустая
    /// строка) или по имени (строка; нет такого — ошибка), и, как `ChangeState`, код входа и дня; не строка — состояния
    /// нет и код не исполняется. У игрока, который уже в этом скрипте, числа и состояние получает первая, прежняя
    /// привязка.
    fn ship_join(&mut self, a: &[Value]) -> Result<(), String> {
        if a.len() < 2 {
            return Err("Error.Script ShipJoin".into());
        }
        let g = Self::arg_i(a, 0) as i32;
        let Some(ship) = Self::obj(&a[1], REF_SHIP).filter(|&id| id != 0) else {
            return Ok(());
        };
        let player = (self.w.ships.get(&ship)).is_some_and(|s| self.w.is_player_ship(s));
        if !player {
            let mut other = None;
            for (i, rec) in self.w.ai.scripts.scripts.iter_mut().enumerate() {
                let n = rec.ships.len();
                rec.ships.retain(|s| s.ship != ship);
                if rec.ships.len() < n && i != self.script {
                    other = Some(rec.file.clone());
                }
            }
            self.w.ai.script_ships.retain(|s| s.ship != ship);
            if let Some(file) = other {
                self.log(format!("ShipJoin: корабль {ship} вышел из скрипта {file}"));
            }
        }
        let Some(rec) = self.w.ai.scripts.scripts.get_mut(self.script) else {
            return Ok(());
        };
        rec.ships.push(mv_script::state::ScriptShipRec {
            group: g,
            ship,
            state: -1,
            ..Default::default()
        });
        let file = rec.file.clone();
        let first = rec
            .ships
            .iter_mut()
            .find(|s| s.ship == ship)
            .expect("привязка только что добавлена");
        for (d, v) in first.data.iter_mut().zip(a.iter().skip(3)) {
            *d = v.as_i64() as u32;
        }
        let group = first.group;
        self.w.ai.script_ships.push(crate::aidata::ScriptShip {
            script: file.clone(),
            group: g,
            ship,
            state: -1,
        });
        let state = match a.get(2) {
            Some(Value::Str(n)) if !n.is_empty() => self
                .code
                .file
                .states
                .iter()
                .position(|s| s.name == *n)
                .map(|i| i as i32)
                .ok_or_else(|| format!("Error.Script ShipJoin: нет состояния {n}"))?,
            None | Some(Value::Str(_)) => usize::try_from(group)
                .ok()
                .and_then(|g| self.code.file.groups.get(g))
                .map_or(-1, |gr| gr.state),
            Some(_) => return Ok(()),
        };
        if state < 0 {
            return Ok(());
        }
        let rec = &mut self.w.ai.scripts.scripts[self.script];
        if let Some(s) = rec.ships.iter_mut().find(|s| s.ship == ship) {
            s.state = state;
        }
        // Рабочий список мира (его читает ИИ) — то же состояние.
        let list = &mut self.w.ai.script_ships;
        if let Some(b) = (list.iter_mut()).find(|b| b.ship == ship && b.script == file) {
            b.state = state;
        }
        self.pending.push((ship, state));
        Ok(())
    }

    /// Поля корабля: имя, статусы карьеры — прочитать и, с аргументом, записать.
    fn ship_fields(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        if !matches!(name, "ShipName" | "ShipStatus" | "SetName") {
            return None;
        }
        // `SetName(x, строка)`: имя корабля, планеты, звезды или «своё имя» предмета.
        if name == "SetName"
            && let (Some(x), Some(Value::Str(n))) = (a.first(), a.get(1))
        {
            if Self::obj(x, tutorial::REF_SITEM).is_some() {
                return Some(Value::Empty);
            }
            if let Some(p) = Self::obj(x, REF_PLANET) {
                if let Some(p) = self.w.planets.get_mut(&p) {
                    p.name = n.clone();
                }
                return Some(Value::Empty);
            }
            if let Some(st) = Self::obj(x, REF_STAR) {
                if let Some(st) = self.w.stars.get_mut(&st) {
                    st.name = n.clone();
                }
                return Some(Value::Empty);
            }
            if let Some(id) = Self::obj(x, REF_ITEM) {
                let it = if self.w.ai.space_gear.contains_key(&id) {
                    self.w.ai.space_gear.get_mut(&id)
                } else {
                    self.item_mut(id)
                };
                if let Some(it) = it {
                    it.custom_name = n.clone();
                }
                return Some(Value::Empty);
            }
        }
        let sid = a.first().and_then(|v| Self::obj(v, REF_SHIP))?;
        let s = self.w.ships.get_mut(&sid)?;
        Some(match name {
            "ShipName" => Value::Str(s.name.clone()),
            "SetName" => {
                if let Some(Value::Str(n)) = a.get(1) {
                    s.name = n.clone();
                }
                Value::Empty
            }
            _ => {
                let k = usize::try_from(Self::arg_i(a, 1)).ok().filter(|k| *k < 3)?;
                let old = s.ai.career[k];
                if let Some(v) = a.get(2) {
                    s.ai.career[k] = v.as_i64().clamp(0, 255) as u8;
                }
                Value::Int(i32::from(old))
            }
        })
    }
}

/// Функции, которые исполняет само ядро языка (`mv-script`, `run.rs`), а не мир.
const CORE_API: [&str; 13] = [
    "Rnd",
    "min",
    "max",
    "ArrayDim",
    "ChangeState",
    "ArrayAdd",
    "ArrayDelete",
    "ArrayClear",
    "ArraySort",
    "ArraySortPartial",
    "ArrayRandomize",
    "ArrayFind",
    "ArrayFindInSorted",
];

impl World {
    /// Знает ли мир функцию скрипта `name` (опись API): пробный вызов без аргументов вне скрипта не уходит в заглушку.
    /// Вызов может менять мир — звать на копии.
    pub fn script_api_known(&mut self, name: &str) -> bool {
        if CORE_API.contains(&name)
            || mv_script::run::known_builtin(name)
            || name == "ImportAll"
            || library_supported(name)
        {
            return true;
        }
        let before = self.script_log.cursor();
        let mut host = Host {
            w: self,
            script: usize::MAX,
            code: Arc::new(compile_file(ScrFile::default())),
            pending: Vec::new(),
            cur: 0,
            pending_code: Vec::new(),
            dialog: None,
            grun: false,
            form_req: None,
        };
        let r = host.call(name, &[]);
        let lines = self.script_log.since(before);
        let stub = format!("ЗАГЛУШКА {name}(");
        // Обработчик с обязательными аргументами при пустой пробе
        // возвращает ошибку скрипта. Имя при этом движку известно.
        !lines.iter().any(|l| l.starts_with(&stub))
            && (r.is_some() || lines.iter().any(|l| l.starts_with("ОШИБКА Error.Script ")))
    }

    /// Вызов функции скрипта `name` вне скрипта (проверки на сейвах: `ShipRefit` у станции и т. п.); `None` — функции
    /// нет.
    pub fn script_call(&mut self, name: &str, args: &[Value]) -> Option<Value> {
        let mut host = Host {
            w: self,
            script: usize::MAX,
            code: Arc::new(compile_file(ScrFile::default())),
            pending: Vec::new(),
            cur: 0,
            pending_code: Vec::new(),
            dialog: None,
            grun: false,
            form_req: None,
        };
        let r = host.call(name, args);
        // Кода вокруг нет — прерывать нечего.
        self.script_flow.stop = false;
        r
    }

    /// Подложить исходники скриптов: файл `Script.<имя>` → разобранный `.scr`.
    pub fn attach_scripts(&mut self, files: BTreeMap<String, ScrFile>) {
        self.attach_scripts_with_mods(files, &[]);
    }

    /// Имена дополнительных файлов приходят от загрузчика. Они нужны для личных окон
    /// модов в разговоре, в том числе после загрузки партии.
    pub fn attach_scripts_with_mods(&mut self, files: BTreeMap<String, ScrFile>, extra: &[String]) {
        self.script_code = files
            .into_iter()
            .map(|(k, mut f)| {
                party_rules::repair(&k, &mut f);
                let mut code = compile_file(f);
                code.from_mod = extra.contains(&k);
                // Своё у каждого игрока возвращает `own.rs`, а не сведения разговора.
                let own = own::own_names(&k);
                code.entry.retain(|n| !own.contains(&n.as_str()));
                (k, Arc::new(code))
            })
            .collect();
        self.modal.scripts = self.script_code.values().any(|c| c.modal);
        self.script_refs();
    }

    fn script_refs(&mut self) {
        for rec in &mut self.ai.scripts.scripts {
            let Some(code) = self.script_code.get(&rec.file) else {
                continue;
            };
            let mut refs: Vec<(String, u32)> = Vec::new();
            for st in &rec.stars {
                refs.push((st.name.clone(), REF_STAR | st.star));
                for (n, p) in &st.planets {
                    refs.push((n.clone(), REF_PLANET | p));
                }
            }
            for (k, n) in code.file.places.iter().enumerate() {
                refs.push((n.clone(), tutorial::REF_PLACE | k as u32));
            }
            for (k, n) in code.file.items.iter().enumerate() {
                refs.push((n.clone(), tutorial::REF_SITEM | k as u32));
            }
            for v in &mut rec.init_vars {
                if let Some((_, r)) = refs.iter().find(|(n, _)| !n.is_empty() && *n == v.name) {
                    v.value = Value::Dword(*r);
                }
            }
        }
    }

    /// Исполнить блок `code` скрипта номер `script` с кораблём `cur` в `CurShip`; затем — коды входа и дня
    /// состояний, в которые блок перевёл корабли (`ChangeState`).
    fn run_script_block(&mut self, script: usize, code: &[Stmt], cur: u32) {
        self.run_block(script, code, cur, None);
    }

    /// То же с буфером разговора `dialog` (код диалога, реплики, ответа); итог — буфер после кода.
    pub(crate) fn run_block(
        &mut self,
        script: usize,
        code: &[Stmt],
        cur: u32,
        dialog: Option<DialogBuf>,
    ) -> Option<DialogBuf> {
        self.run_block_keyed(script, code, cur, dialog, None)
    }

    /// То же с ключом переменных `key` ([`LINK_VARS`], [`STATE_VARS`]): код действия хранится текстом, один на многих.
    fn run_block_keyed(
        &mut self,
        script: usize,
        code: &[Stmt],
        cur: u32,
        dialog: Option<DialogBuf>,
        key: Option<usize>,
    ) -> Option<DialogBuf> {
        let file = self
            .ai
            .scripts
            .scripts
            .get(script)
            .map(|r| r.file.clone())?;
        let compiled = self.script_code.get(&file).cloned()?;
        let previous = self.current_script.replace(script);
        // Запуск за одного игрока: кто бы ни вызвал его код, `Player()` — он (`clan_story.rs`).
        let owner = self.ai.scripts.scripts[script].owner;
        let speaker = self.script_speaker;
        if owner != 0 {
            self.script_speaker = Some(owner);
        }
        let own = self.own_enter(script);
        if std::ptr::eq(code, compiled.init.as_slice()) {
            self.own_start(&own);
        }
        let mut locals = std::mem::take(&mut self.ai.scripts.scripts[script].init_vars);
        let seen = !self.talk_views.is_empty() && self.script_flow.third_now.is_none();
        let shared =
            (seen && owner == 0).then(|| crate::talk::view::plain(&locals, &compiled.entry));
        let note = self.step_before(code, &compiled, &locals);
        let mut globals = std::mem::take(&mut self.ai.scripts.globals);
        if let Some(v) = locals.iter_mut().find(|v| v.name == "CurShip") {
            v.value = if cur == 0 {
                Value::Dword(0)
            } else {
                ship_ref(cur)
            };
        }
        let mut host = Host {
            w: self,
            script,
            code: compiled.clone(),
            pending: Vec::new(),
            cur,
            pending_code: Vec::new(),
            dialog,
            grun: false,
            form_req: None,
        };
        host.w.script_running.push(script);
        let is_day = std::ptr::eq(code, compiled.turn.as_slice());
        let mut day = if is_day && !code.is_empty() {
            std::mem::take(&mut host.w.ai.scripts.scripts[script].turn_vars)
        } else {
            vec![]
        };
        let mut ctx = Ctx::new(&mut globals, &mut locals, &mut host);
        let r = if std::ptr::eq(code, compiled.init.as_slice()) {
            ctx.run_init(code)
        } else {
            ctx.bind_init(&compiled.init);
            if is_day && !code.is_empty() {
                let r = ctx.run_saved(code, &mut day);
                if let Some(rec) = host.w.ai.scripts.scripts.get_mut(script) {
                    rec.turn_vars = day;
                }
                r
            } else {
                ctx.run_keyed(code, key)
            }
        };
        let dialog = host.dialog.take();
        self.current_script = previous;
        if let Err(e) = r {
            let kind = if dialog.is_some() {
                "диалога"
            } else if cur != 0 {
                "состояния"
            } else {
                "блока"
            };
            let ship = if cur != 0 {
                let ships = self.ai.scripts.scripts.get(script).map(|s| &s.ships);
                let state = ships.and_then(|l| l.iter().find(|s| s.ship == cur));
                format!(", корабль {cur}, состояние {:?}", state.map(|s| s.state))
            } else {
                String::new()
            };
            self.script_log
                .push(format!("ошибка в коде {kind} скрипта {file}: {e}{ship}"));
        }
        self.ai.scripts.globals = globals;
        if let Some(was) = shared {
            self.view_share(
                &file,
                &was,
                &crate::talk::view::plain(&locals, &compiled.entry),
            );
        }
        if let Some(rec) = self.ai.scripts.scripts.get_mut(script) {
            rec.init_vars = locals;
        }
        self.own_leave(own);
        if owner != 0 {
            self.script_speaker = speaker;
        }
        if let Some(note) = note {
            let third = self.script_flow.third_now.is_some();
            self.step_note(&file, &compiled.counters, note, third);
        }
        if let Some(k) = self.script_running.iter().rposition(|&s| s == script) {
            self.script_running.remove(k);
        }
        // Статус, который скрипт поставил себе посреди блока (`StartAB`, `StartRobots`, `StartVideo`), — в его
        // переменные после блока.
        if !self.script_running.contains(&script) {
            let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.status_deferred)
                .into_iter()
                .partition(|(s, _, _)| *s == script);
            self.status_deferred = rest;
            for (_, name, v) in mine {
                self.set_script_status(script, &name, v);
            }
        }
        if !self.script_dialogs.is_empty() {
            self.open_script_dialogs();
        }
        dialog
    }

    /// Код дня одного скрипта номер `i`.
    pub(crate) fn run_script_turn(&mut self, i: usize) {
        let Some(file) = self.ai.scripts.scripts.get(i).map(|r| r.file.clone()) else {
            return;
        };
        if let Some(c) = self.script_code.get(&file).cloned() {
            self.run_script_block(i, &c.turn, 0);
        }
    }

    /// Коды дня скриптов между сутками — взлёт игрока `sid` и его вход в чёрную дыру: по
    /// порядку списка, `Player()` — он; скрипты без кораблей удаляет только Г5. В партии код скрипта идёт по событию
    /// того игрока, который к нему привязан, а у скрипта без привязанных игроков — по событию игрока скриптов.
    pub(crate) fn player_scripts_turn(&mut self, sid: ShipId) {
        if !self.ai.scripts_on {
            return;
        }
        let host = default_script_player(self) == Some(sid);
        let old = self.script_speaker.replace(sid);
        let n = self.ai.scripts.scripts.len();
        for i in 0..n {
            let Some(rec) = self.ai.scripts.scripts.get(i) else {
                break;
            };
            let mut players = (rec.ships.iter())
                .filter(|b| (self.ships.get(&b.ship)).is_some_and(|s| self.is_player_ship(s)))
                .map(|b| b.ship)
                .peekable();
            let mine = if players.peek().is_none() {
                host
            } else {
                players.any(|id| id == sid)
            };
            if mine && !self.story_silent(i) {
                self.run_script_turn(i);
            }
        }
        self.script_speaker = old;
    }

    /// Код дня скриптов (шаг Г5): по порядку списка скриптов, до смены номера суток.
    pub fn scripts_turn(&mut self) {
        if !self.ai.scripts_on {
            return;
        }
        self.own_bind();
        let mut i = 0;
        while i < self.ai.scripts.scripts.len() {
            let file = self.ai.scripts.scripts[i].file.clone();
            let Some(c) = self.script_code.get(&file).cloned() else {
                i += 1;
                continue;
            };
            if !self.story_silent(i) {
                self.run_script_block(i, &c.turn, 0);
                self.own_guest_days(i);
            }
            // Погибшие корабли уходят из скрипта; скрипт без кораблей удаляется.
            let ships = &self.ships;
            let rec = &mut self.ai.scripts.scripts[i];
            // Упакованный транклюкатор и воин в гарнизоне остаются живыми.
            rec.ships.retain(|s| {
                ships.contains_key(&s.ship)
                    || self.drone_records.values().any(|d| d.id == s.ship)
                    || self.garrison.values().flatten().any(|g| g.id == s.ship)
            });
            if rec.ships.is_empty() {
                self.remove_script(i);
            } else {
                i += 1;
            }
        }
    }

    /// Скрипт ушёл или перезапущен. Запись его эфира могла появиться у любого участника.
    fn close_script_messages(&mut self, rec: &mv_script::state::ScriptRec) {
        if rec.ether.is_empty() {
            return;
        }
        for sid in self.message_ships() {
            if rec.owner != 0 && rec.owner != sid {
                continue;
            }
            // Ключ у всех запусков файла один: задание другого запуска этого игрока остаётся.
            let host = self.story_host() == Some(sid);
            let kept: Vec<String> = (self.ai.scripts.scripts.iter())
                .filter(|r| r.file == rec.file && r.owner != rec.owner)
                .filter(|r| r.owner == sid || r.owner == 0 && host)
                .flat_map(|r| r.ether.iter().map(|(k, _)| k.clone()))
                .collect();
            let s = self.ships.get_mut(&sid).expect("корабль игрока");
            for m in &mut s.ai.messages {
                let ours = rec.ether.iter().any(|(k, _)| *k == m.key);
                if m.kind == 3 && ours && !kept.contains(&m.key) {
                    m.set_kind_silent(5);
                }
            }
        }
    }

    /// Снять скрипт номер `i` вместе с привязками его кораблей.
    pub(crate) fn script_release(&mut self, i: usize) {
        let rec = &self.ai.scripts.scripts[i];
        let (file, ships) = (rec.file.clone(), rec.ships.clone());
        for s in ships {
            let player = (self.ships.get(&s.ship)).is_some_and(|x| self.is_player_ship(x));
            (self.ai.script_ships).retain(|b| b.ship != s.ship || player && b.script != file);
        }
        self.remove_script(i);
    }

    /// Удалить скрипт номер `i`: сообщения его эфира вида 3 («текущее задание») — вид 5
    /// («провалено»), непрочитанные; номера активной копии у шаблонов поправляются (на удалённый — −1, дальше — на
    /// один меньше).
    fn remove_script(&mut self, i: usize) {
        self.request_script_removed(i);
        let rec = self.ai.scripts.scripts.remove(i);
        self.script_log
            .push(format!("скрипт {} удалён: кораблей нет", rec.file));
        self.close_script_messages(&rec);
        let i = i as i32;
        for t in &mut self.ai.scripts.templates {
            if t.active == i {
                // У каждого игрока своя предыстория. Последний вошедший
                // может закончить её раньше хозяина партии.
                t.active = if rec.file == "Script.Mod_EvoNewBeginnings" {
                    self.ai
                        .scripts
                        .scripts
                        .iter()
                        .rposition(|s| s.file == rec.file)
                        .map_or(-1, |j| j as i32)
                } else {
                    -1
                };
            } else if t.active > i {
                t.active -= 1;
            }
        }
    }

    /// Скрипт, чьи сутки идут в сутках корабля `id` звезды `star`: первая привязка с состоянием.
    /// Не у игрока.
    pub(crate) fn script_turn_of(&self, star: StarId, id: ShipId) -> Option<usize> {
        if !self.ai.scripts_on {
            return None;
        }
        self.ships
            .get(&id)
            .filter(|s| s.star == star && !s.human && !self.is_player_ship(s))?;
        (self.ai.scripts.scripts.iter())
            .position(|r| r.ships.iter().any(|s| s.ship == id && s.state >= 0))
    }

    /// Привязан ли корабль к какому-нибудь скрипту.
    pub(crate) fn script_bound_to(&self, id: ShipId) -> bool {
        (self.ai.scripts.scripts.iter()).any(|r| r.ships.iter().any(|s| s.ship == id))
    }

    /// Корабль под управлением скрипта: вид состояния не 5 «обычный ИИ» или замок приказов.
    pub(crate) fn script_holds(&self, id: ShipId) -> bool {
        self.script_bound_to(id)
            && ((self.ships.get(&id)).is_some_and(|s| s.ai.script_absolute != 0)
                || (self.script_state_order(id)).is_some_and(|o| o != StateOrder::Ai))
    }

    pub(crate) fn script_state_holds(&self, s: &Ship) -> bool {
        if self.is_player_ship(s) {
            return false;
        }
        if let Some(o) = self.script_state_order(s.id) {
            return o != StateOrder::Ai;
        }
        (self.ai.script_ships.iter())
            .find(|b| b.ship == s.id && b.state > 0)
            .is_some_and(|b| crate::ai::ranger::script_kind(&b.script, b.state, s) != Some(None))
    }

    /// Корабль под управлением скрипта, причём одного замка приказов без привязки достаточно.
    pub(crate) fn under_script(&self, s: &Ship) -> bool {
        s.ai.script_absolute != 0 || self.script_state_holds(s)
    }

    /// Привязка и управление вместе, замок без привязки не считается.
    pub(crate) fn script_led(&self, s: &Ship) -> bool {
        self.script_state_holds(s) || (s.ai.script_absolute != 0 && self.script_bound(s))
    }

    /// Сутки скрипта корабля `id` в его собственных сутках. `aim` — цели орудиям: у «обычного ИИ» они ставятся до кода
    /// (часть решений), под управлением скрипта — после него, с приказами состояния;
    /// босса под управлением целит его логика.
    pub(crate) fn script_ship_day(&mut self, star: StarId, id: ShipId, aim: bool) {
        let Some(i) = self.script_turn_of(star, id) else {
            return;
        };
        if !(self.script_code).contains_key(&self.ai.scripts.scripts[i].file) {
            return;
        }
        let held = self.script_holds(id);
        if aim {
            self.script_aimed.insert(id);
        }
        // Обычно их уже поставило само решение ([`crate::aidata::AiWorld::aimed`]).
        if aim
            && !held
            && !self.ai.aimed.contains(&id)
            && !(self.ships.get(&id)).is_some_and(|s| self.aims_held(s))
        {
            self.assign_targets_where(star, false, |_, s| s.id == id);
        }
        self.script_day_aimed(i, id, aim);
    }

    /// Код дня состояний кораблей скриптов звезды `star` одним проходом после решений — без ИИ, который ведёт его в
    /// сутках самих кораблей ([`World::script_ship_day`]): корабли в порядке суток кораблей звезды — список звезды
    /// (`list_pos`, id) с конца, как решения ИИ (`ai::View::ships_in`).
    pub(crate) fn scripts_star(&mut self, star: StarId) {
        if !self.ai.scripts_on {
            return;
        }
        let mut here: Vec<&Ship> = self
            .ships
            .values()
            // Корабль в гипере числится в звезде назначения: код дня идёт, не действуют только приказы.
            .filter(|x| x.star == star)
            .collect();
        here.sort_by_key(|x| (x.list_pos, x.id));
        let mut todo = Vec::new();
        for x in here.iter().rev() {
            if self.is_player_ship(x) {
                continue;
            }
            let rec = self
                .ai
                .scripts
                .scripts
                .iter()
                .enumerate()
                .find_map(|(i, r)| {
                    r.ships
                        .iter()
                        .find(|s| s.ship == x.id && s.state >= 0)
                        .map(|_| i)
                });
            // Босс под управлением скрипта — его сутки скрипта уже прошли до решений (`scripts_bosses`).
            if let Some(i) = rec
                && !self.held_boss(x.id)
            {
                todo.push((i, x.id));
            }
        }
        for (i, ship) in todo {
            self.script_refuel(ship);
            self.script_day(i, ship);
        }
    }

    /// Код состояний у людей сейва, пока партия пуста;
    /// у игроков партии и у заведённого игрока в предпрогоне он идёт в их сутках ([`World::player_day`]).
    pub(crate) fn scripts_before_health(&mut self, include: impl Fn(StarId) -> bool) {
        if !self.ai.scripts_on || !self.players.is_empty() || self.ai.prerun {
            return;
        }
        let mut ids: Vec<_> = self
            .ships
            .values()
            .filter(|s| self.is_player_ship(s) && include(s.star))
            .map(|s| (s.star, std::cmp::Reverse((s.list_pos, s.id))))
            .collect();
        ids.sort_unstable();
        for (_, std::cmp::Reverse((_, id))) in ids {
            self.player_script_days(id);
        }
    }

    /// Код дня состояния у каждой привязки корабля игрока к скриптам, с последней к первой: игрок бывает в группах многих скриптов сразу. «Состояние выполнено», подбора и приказов состояния у
    /// него нет. Идёт перед проверкой здоровья, при закрытии экрана корабля и по форсажу.
    pub(crate) fn player_script_days(&mut self, ship: ShipId) {
        if !self.ai.scripts_on {
            return;
        }
        let bound = |w: &World| -> Vec<(usize, i32)> {
            let scripts = w.ai.scripts.scripts.iter().enumerate();
            scripts
                .flat_map(|(i, r)| r.ships.iter().map(move |s| (i, s)))
                .filter(|(_, s)| s.ship == ship && s.state >= 0)
                .map(|(i, s)| (i, s.state))
                .collect()
        };
        let old = self.script_speaker.replace(ship);
        let mut left = bound(self).len();
        while left > 0 {
            // Код мог вывести игрока из скрипта: дальше — с новой последней привязки.
            let list = bound(self);
            left = left.min(list.len());
            let Some(&(i, state)) = left.checked_sub(1).and_then(|k| list.get(k)) else {
                break;
            };
            left -= 1;
            let file = &self.ai.scripts.scripts[i].file;
            let code = self.script_code.get(file).cloned();
            if let Some(day) = code
                .as_ref()
                .filter(|_| !self.story_silent(i))
                .and_then(|c| c.day.get(usize::try_from(state).ok()?))
            {
                // Служебная переменная относится к текущему кораблю.
                // У игрока нет проверки выполнения, чужая единица не переносится.
                self.set_script_end(i, false);
                self.run_script_block(i, day, ship);
            }
        }
        self.script_speaker = old;
    }

    /// Сутки скриптов звезды `star` заново после разговора игрока с кораблём:
    /// у всех кораблей скриптов звезды, кроме Келлера, Блазера и игроков, в порядке суток кораблей звезды.
    pub(crate) fn scripts_star_again(&mut self, star: StarId) {
        if !self.ai.scripts_on {
            return;
        }
        let [blazer, keller, _] = self.ai.bosses;
        let mut here: Vec<&Ship> = self
            .ships
            .values()
            .filter(|x| x.star == star && x.id != blazer && x.id != keller)
            .filter(|x| !self.is_player_ship(x))
            .collect();
        here.sort_by_key(|x| (x.list_pos, x.id));
        let todo: Vec<(usize, ShipId)> = here
            .iter()
            .filter_map(|x| {
                self.ai
                    .scripts
                    .scripts
                    .iter()
                    .position(|r| r.ships.iter().any(|s| s.ship == x.id && s.state >= 0))
                    .map(|i| (i, x.id))
            })
            .collect();
        for (i, ship) in todo {
            self.script_day_aimed(i, ship, true);
        }
    }

    /// Сутки скрипта корабля `ship` скрипта номер `i`: «состояние выполнено» и
    /// подбор предметов состояния ([`World::state_pickup`]), затем код состояния и приказы состояния.
    fn script_day(&mut self, i: usize, ship: ShipId) {
        self.script_day_aimed(i, ship, false);
    }

    /// `aim` — с приказами состояния назначить цели орудий по звезде, если корабль и после кода под управлением скрипта
    /// ([`Self::state_guns`]); без него действуют только группы-враги.
    fn script_day_aimed(&mut self, i: usize, ship: ShipId, aim: bool) {
        let Some(rec) = self.ai.scripts.scripts.get(i) else {
            return;
        };
        let file = rec.file.clone();
        let Some(c) = self.script_code.get(&file).cloned() else {
            return;
        };
        // Состояние могло смениться кодом раньше в этих же сутках.
        let state = self.ai.scripts.scripts[i]
            .ships
            .iter()
            .find(|s| s.ship == ship)
            .map_or(-1, |s| s.state);
        self.check_script_state(i, ship);
        if let Some(day) = usize::try_from(state).ok().and_then(|k| c.day.get(k)) {
            self.run_script_block(i, day, ship);
        }
        self.apply_state_order(ship);
        if aim {
            self.state_guns(ship);
        } else {
            self.state_targets(ship);
        }
    }

    /// Орудия в приказах состояния — в конце суток скрипта и при каждой
    /// смене состояния: у корабля под управлением скрипта, не доминатора, с надетым орудием — полное
    /// назначение со своими тягами (у станции — та же проба «стреляет ли сегодня», что в своих сутках), затем группы-враги.
    /// Код перевёл корабль в «обычный ИИ», и замка нет — только группы-враги.
    pub(crate) fn state_guns(&mut self, ship: ShipId) {
        let armed = |s: &Ship| {
            (s.gear.equipment.iter()).any(|i| i.installed && crate::shipcmd::is_weapon(i.kind))
        };
        if self.script_holds(ship)
            && let Some(s) = self.ships.get(&ship)
            && s.look.label != crate::ai::view::LABEL_DOMINATOR
            && armed(s)
        {
            if s.is_station() {
                self.station_aims_now(ship);
            } else {
                self.assign_targets_where(s.star, false, |_, s| s.id == ship);
            }
        }
        self.state_targets(ship);
    }

    /// Корабль под скриптом на планете — бак полный каждые сутки: решений у него нет,
    /// заправки вместе с ними тоже. Рейнджер платит полную цену заправки этой планеты; не хватает денег — не
    /// заправляется, прочим — бесплатно.
    pub(crate) fn script_refuel(&mut self, ship: ShipId) {
        if let Some(s) = self.ships.get(&ship)
            && s.look.label == crate::ai::view::LABEL_RANGER
        {
            let Some(p) = s.planet.and_then(|p| self.planets.get(&p)) else {
                return;
            };
            let cost = crate::ai::trade::fuel_cost(self, s, p);
            if cost <= 0 || cost > i64::from(s.ai.money) {
                return;
            }
            if let Some(s) = self.ships.get_mut(&ship) {
                s.ai.money -= cost as u32;
            }
        }
        if let Some(s) = self.ships.get_mut(&ship).filter(|s| s.planet.is_some())
            && let Some(t) = s
                .gear
                .equipment
                .iter_mut()
                .find(|i| i.kind == crate::speed::TANK && i.installed)
        {
            t.fuel = u32::from(t.cap);
        }
    }

    /// Орудия — часть приказов состояния при любом его виде: в гипере и у Блазера с
    /// абсолютным приказом ничего; на планете и в стыковке цели снимаются; у доминатора при виде не 5 — тоже, затем босс
    /// назначит их своей логикой; у состояния есть группы-враги — каждому
    /// годному орудию ближний корабль этих групп в обычном космосе звезды и в дальности орудия, нет такого — цель прежняя.
    fn state_targets(&mut self, ship: ShipId) {
        let Some(s) = self.ships.get(&ship) else {
            return;
        };
        if s.hyper || ship == self.ai.bosses[0] && s.ai.absolute {
            return;
        }
        if s.planet.is_some() || s.docked.is_some() {
            if self.script_state_order(ship).is_some()
                && let Some(s) = self.ships.get_mut(&ship)
            {
                for it in &mut s.gear.equipment {
                    it.target = (0, 0);
                }
            }
            return;
        }
        if s.look.label == crate::ai::view::LABEL_DOMINATOR
            && (self.script_state_order(ship)).is_some_and(|o| o != StateOrder::Ai)
            && let Some(s) = self.ships.get_mut(&ship)
        {
            for it in &mut s.gear.equipment {
                it.target = (0, 0);
            }
        }
        let s = &self.ships[&ship];
        let foes: Vec<(ShipId, f64)> = {
            let scripts = &self.ai.scripts.scripts;
            let Some((rec, at)) =
                (scripts.iter()).find_map(|r| Some((r, r.ships.iter().find(|x| x.ship == ship)?)))
            else {
                return;
            };
            let Some(file) = self.script_code.get(&rec.file).map(|c| &c.file) else {
                return;
            };
            let Some(st) = usize::try_from(at.state)
                .ok()
                .and_then(|k| file.states.get(k))
                .filter(|st| !st.enemies.is_empty())
            else {
                return;
            };
            let enemy = |g: i32| {
                usize::try_from(g)
                    .ok()
                    .and_then(|g| file.groups.get(g))
                    .is_some_and(|g| {
                        (st.enemies.iter()).any(|e| e.to_lowercase() == g.name.to_lowercase())
                    })
            };
            (rec.ships.iter())
                .filter(|x| x.ship != ship && enemy(x.group))
                .filter_map(|x| self.ships.get(&x.ship))
                .filter(|x| x.star == s.star && crate::ship_talk::in_open_space(x))
                .map(|x| (x.id, (x.x - s.x).powi(2) + (x.y - s.y).powi(2)))
                .collect()
        };
        let aims: Vec<(usize, ShipId)> = (s.gear.equipment.iter().enumerate())
            .filter(|(_, it)| crate::ai::power::weapon_usable(self, s, it))
            .filter_map(|(i, it)| {
                let r = self.weapon_range(s, it);
                (foes.iter())
                    .filter(|f| f.1 <= r * r)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|f| (i, f.0))
            })
            .collect();
        if let Some(s) = self.ships.get_mut(&ship) {
            for (i, t) in aims {
                s.gear.equipment[i].target = (crate::targets::TARGET_SHIP, t);
            }
        }
    }

    fn check_script_state(&mut self, i: usize, ship: ShipId) {
        self.set_script_end(i, self.end_state(ship));
        self.state_pickup(ship);
    }

    fn set_script_end(&mut self, i: usize, end: bool) {
        if let Some(v) = self.ai.scripts.scripts[i]
            .init_vars
            .iter_mut()
            .find(|v| v.name == "EndState")
        {
            v.value = Value::Int(i32::from(end));
        }
    }

    /// Босс (Блазер, Келлер, Террон) под скриптом с видом состояния не 5 — «под управлением».
    pub(crate) fn held_boss(&self, ship: ShipId) -> bool {
        ship != 0
            && self.ai.bosses.contains(&ship)
            && self
                .script_state_order(ship)
                .is_some_and(|o| o != StateOrder::Ai)
    }

    /// Сутки скрипта боссов звезды под управлением скрипта — до решений звезды: приказ состояния
    /// (вид 0 — «нет приказа»), затем в тех же сутках своя логика босса (решения ИИ) ставит свой приказ.
    pub(crate) fn scripts_bosses(&mut self, star: StarId) {
        if !self.ai.scripts_on {
            return;
        }
        let bosses = self.ai.bosses;
        for id in bosses {
            let here = self.ships.get(&id).is_some_and(|x| x.star == star);
            if !here || !self.held_boss(id) {
                continue;
            }
            let rec = self
                .ai
                .scripts
                .scripts
                .iter()
                .position(|r| r.ships.iter().any(|s| s.ship == id && s.state >= 0));
            if let Some(i) = rec {
                self.script_day(i, id);
            }
        }
    }
}

/// Вид состояния скрипта с целью: что велит состояние кораблю. Цель — по имени: звезда и
/// планета — из звёзд скрипта в сейве, группа — номер в файле; точка — звезда, координаты и радиус.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StateOrder {
    /// Вид 0: ждать.
    Wait,
    /// Вид 1: к месту (планета, если цель — планета; иначе точка — `None`).
    Place(Option<PlanetId>),
    /// Вид 1 к точке места скрипта: звезда, `(x, y)`, радиус места; у точек видов 4 и 5 — отодвигать случайную точку
    /// от центра звезды; у вида 4 — предмета места нет в звезде корабля (приказ снимается). Место вида 2 (планета) —
    /// [`StateOrder::Place`].
    Point(StarId, f64, f64, f64, bool, bool),
    /// Вид 2: за группой (номер группы скрипта, −1 — нет такой).
    Follow(i32),
    /// Вид 3: прыжок к звезде.
    Jump(Option<StarId>),
    /// Вид 4: сесть на планету.
    Land(Option<PlanetId>),
    /// Вид 5: обычный ИИ.
    Ai,
}

impl World {
    /// Вид состояния корабля под скриптом по исходнику скрипта; `None` — не под скриптом, исходника нет или исполнение
    /// скриптов выключено (тогда ИИ берёт свою таблицу видов, `ai::ranger::scripted`).
    pub fn script_state_order(&self, ship: ShipId) -> Option<StateOrder> {
        if self.ai.free_flight.last() == Some(&ship)
            && self
                .ai
                .decide_only
                .as_ref()
                .is_some_and(|ids| ids.contains(&ship))
        {
            return Some(StateOrder::Ai);
        }
        if !self.ai.scripts_on {
            return None;
        }
        let (ri, rec, s) = self
            .ai
            .scripts
            .scripts
            .iter()
            .enumerate()
            .find_map(|(ri, r)| r.ships.iter().find(|s| s.ship == ship).map(|s| (ri, r, s)))?;
        let code = self.script_code.get(&rec.file)?;
        let st = code.file.states.get(usize::try_from(s.state).ok()?)?;
        let t = st.target.to_lowercase();
        let star = rec
            .stars
            .iter()
            .find(|x| x.name.to_lowercase() == t)
            .map(|x| x.star)
            .filter(|z| *z != 0);
        let planet = rec
            .stars
            .iter()
            .flat_map(|x| &x.planets)
            .find(|(n, _)| n.to_lowercase() == t)
            .map(|(_, p)| *p)
            .filter(|p| *p != 0);
        let point = || {
            let k = code
                .file
                .place_defs
                .iter()
                .position(|p| p.name.to_lowercase() == t)?;
            let (z, x, y) = self.script_place(ri, k)?;
            let def = self.place_def(ri, k)?;
            if def.kind == 2 {
                return Some(StateOrder::Place(self.script_place_planet(ri, k)));
            }
            let here = self.ships.get(&ship).and_then(|s| self.stars.get(&s.star));
            let item = self.script_place_item(ri, k);
            Some(StateOrder::Point(
                z,
                x,
                y,
                f64::from(def.radius),
                matches!(def.kind, 4 | 5),
                def.kind == 4 && !here.is_some_and(|z| z.items.iter().any(|i| Some(i.id) == item)),
            ))
        };
        Some(match st.kind {
            0 => StateOrder::Wait,
            1 if planet.is_none() => point().unwrap_or(StateOrder::Place(None)),
            1 => StateOrder::Place(planet),
            2 => StateOrder::Follow(
                code.file
                    .groups
                    .iter()
                    .position(|g| g.name.to_lowercase() == t)
                    .map_or(-1, |g| g as i32),
            ),
            3 => StateOrder::Jump(star),
            4 => StateOrder::Land(planet),
            _ => StateOrder::Ai,
        })
    }

    /// Первый корабль группы `g` скрипта корабля `ship` в звезде `star`, сам он тоже (цель вида 2).
    fn group_leader(&self, ship: ShipId, g: i32, star: StarId) -> Option<ShipId> {
        let rec = self
            .ai
            .scripts
            .scripts
            .iter()
            .find(|r| r.ships.iter().any(|s| s.ship == ship))?;
        // Себя корабль не исключает, гипер не проверяется.
        rec.ships
            .iter()
            .filter(|s| s.group == g)
            .map(|s| s.ship)
            .find(|id| self.ships.get(id).is_some_and(|x| x.star == star))
    }

    /// Приказы состояния: после кода состояния —
    /// приказ по виду состояния. Не трогаются игрок, корабль в гипере, корабль с абсолютным приказом скрипта и вид 5.
    /// Вид 1 к точке места — к случайной точке места, к месту-планете — посадка, без
    /// места или его предмета — снять приказ; вид 2 — за первым кораблём группы в той же звезде, себя не исключая; вид 3 — взлёт только с планеты, в
    /// своей звезде приказ не меняется; Блазер с абсолютным приказом не трогается; цели
    /// орудий доминатора при виде не 5 снимаются.
    fn apply_state_order(&mut self, ship: ShipId) {
        let Some(o) = self.script_state_order(ship) else {
            return;
        };
        if ship == self.ai.bosses[0] && self.ships.get(&ship).is_some_and(|s| s.ai.absolute) {
            return;
        }
        // У доминатора при виде не 5 цели всех орудий снимаются; у босса их затем ставит своя
        // логика (конец решений звезды).
        if o != StateOrder::Ai
            && let Some(s) = self.ships.get_mut(&ship)
            && !s.hyper
            && s.look.label == crate::ai::view::LABEL_DOMINATOR
            && s.player.is_none()
        {
            for it in &mut s.gear.equipment {
                it.target = (0, 0);
            }
        }
        let Some(s) = self.ships.get(&ship) else {
            return;
        };
        // Приказы не ставятся в гипере и Блазеру с абсолютным приказом; транклюкаторам —
        // ставятся. Кораблю с замком приказа `OrderLock` (> 0) приказ состояния не ставится: замок отказывает всем
        // приказам, кроме прыжка в чёрную дыру; функции приказов скрипта снимают его на время вызова.
        if s.human
            || s.player.is_some()
            || s.hyper
            || s.ai.script_absolute != 0
            || self.is_player_ship(s)
        {
            return;
        }
        let grounded = s.planet.is_some() || s.docked.is_some();
        let order = |kind, obj| Order {
            kind,
            obj,
            ..Order::default()
        };
        let want = match o {
            StateOrder::Ai => return,
            StateOrder::Wait => Order::none(),
            StateOrder::Land(Some(p)) | StateOrder::Place(Some(p)) if s.planet == Some(p) => {
                Order::none()
            }
            // Нет самого места или предмета места в звезде корабля — снять приказ.
            StateOrder::Place(None) | StateOrder::Point(.., true) => Order::none(),
            // Вид 3 пристыковку не проверяет: взлёт — только с планеты.
            StateOrder::Jump(_) if s.planet.is_some() => order(OrderKind::TakeOff, 0),
            StateOrder::Jump(_) if grounded => return,
            _ if grounded => order(OrderKind::TakeOff, 0),
            StateOrder::Point(_, x, y, r, push, _) => {
                let (x, y) = self.place_point(s, x, y, r, push);
                Order::fly(x, y)
            }
            StateOrder::Land(Some(p)) | StateOrder::Place(Some(p)) => Order::land(p),
            StateOrder::Jump(Some(z)) if z != s.star && s.speed <= 0.0 => {
                self.give_order_unlocked(ship, order(OrderKind::Jump, z));
                return;
            }
            StateOrder::Jump(Some(z)) if z != s.star => order(OrderKind::Jump, z),
            StateOrder::Follow(g) => match self.group_leader(ship, g, s.star) {
                Some(t) => order(OrderKind::Follow, t),
                None => Order::none(),
            },
            _ => return,
        };
        if s.order.kind == want.kind
            && s.order.obj == want.obj
            && (want.kind != OrderKind::Follow || (s.order.state == 0 && !s.ai.absolute))
            && (want.kind != OrderKind::Fly || (s.order.x == want.x && s.order.y == want.y))
        {
            return;
        }
        let follow = want.kind == OrderKind::Follow;
        if self.give_order(ship, want)
            && follow
            && let Some(s) = self.ships.get_mut(&ship)
        {
            s.ai.absolute = false;
        }
    }

    /// Случайная точка места с центром `(x, y)` и радиусом `r` для корабля `s`:
    /// зерно = (зерно корабля + зерно его звезды) · номер суток (`u32` с переполнением, без тяг), угол
    /// `g = зерно mod 361` (> 180 → `g − 360`), точка — центр + `0,9 · r · (sin g, −cos g)`; `r = 0` — центр.
    /// Номер суток меняется — точка тоже. У точек видов 4 и 5 (`push`): вышло ближе `√2 · R_без` к центру звезды —
    /// вычитается `1,8 · r` в том же направлении.
    pub(crate) fn place_point(&self, s: &Ship, x: f64, y: f64, r: f64, push: bool) -> (f64, f64) {
        if r == 0.0 {
            return (x, y);
        }
        let star = self.stars.get(&s.star).map_or(0, |z| z.seed as u32);
        let seed = (s.seed.wrapping_add(star)).wrapping_mul(self.day);
        let mut g = f64::from(seed % 361);
        if g > 180.0 {
            g -= 360.0;
        }
        #[allow(clippy::approx_constant)]
        let a = g * 3.141_592_6 / 180.0;
        let d = 0.9 * r;
        let (px, py) = (x + d * a.sin(), y - d * a.cos());
        let safe = self.stars.get(&s.star).map_or(0.0, |z| z.safe_radius);
        if push && px.hypot(py) < 2f64.sqrt() * safe {
            let back = 1.8 * r;
            return (px - back * a.sin(), py + back * a.cos());
        }
        (px, py)
    }

    /// «Состояние выполнено» по виду состояния корабля: 0 — да; 1 — в месте; 2 — некого преследовать; 3 — не в гипере и в целевой звезде; 4 — на
    /// целевой планете; 5 — нет (при входе в состояние — «нет», дальше не трогается).
    /// Подбор предметов состояния: у не-игрока в обычном космосе с годным крюком
    /// предмет подбора состояния (именованный предмет скрипта), лежащий в звезде в дальности крюка, и при «подбирать
    /// ближние» — предметы звезды, которые корабль хочет и может взять в дальности крюка, — в список подбора.
    pub(crate) fn state_pickup(&mut self, ship: ShipId) {
        if !self.ai.scripts_on {
            return;
        }
        let Some(s) = self.ships.get(&ship) else {
            return;
        };
        if s.human || s.player.is_some() || s.hyper || s.planet.is_some() || s.docked.is_some() {
            return;
        }
        let Some((rec, st)) = self.ai.scripts.scripts.iter().find_map(|r| {
            let x = r.ships.iter().find(|x| x.ship == ship)?;
            let code = self.script_code.get(&r.file)?;
            let st = code.file.states.get(usize::try_from(x.state).ok()?)?;
            Some((r, st))
        }) else {
            return;
        };
        let v = crate::ai::view::View::new(self);
        if v.hook(s).is_none() {
            return;
        }
        let range = f64::from(v.hook_range(s).unwrap_or(0));
        let Some(star) = self.stars.get(&s.star) else {
            return;
        };
        let near = |x: f64, y: f64| (x - s.x).powi(2) + (y - s.y).powi(2) <= range * range;
        let mut list = s.ai.pickups.clone();
        let name = st.item.to_lowercase();
        let own = (!name.is_empty())
            .then(|| rec.items.iter().find(|r| r.name.to_lowercase() == name))
            .flatten()
            .map(|r| r.id)
            .filter(|&id| id != 0);
        if let Some(id) = own
            && !list.contains(&id)
            && star.ai.items.iter().any(|i| i.id == id && near(i.x, i.y))
        {
            list.push(id);
        }
        if st.pick_near {
            crate::ai::items::add_near(&v, s, &mut list);
        }
        if let Some(s) = self.ships.get_mut(&ship) {
            s.ai.pickups = list;
        }
    }

    fn end_state(&self, ship: ShipId) -> bool {
        let Some(s) = self.ships.get(&ship) else {
            return false;
        };
        match self.script_state_order(ship) {
            Some(StateOrder::Wait) => true,
            Some(StateOrder::Place(Some(p)) | StateOrder::Land(Some(p))) => s.planet == Some(p),
            // Звезда места не проверяется.
            Some(StateOrder::Point(_, x, y, r, ..)) => {
                !s.hyper
                    && s.planet.is_none()
                    && s.docked.is_none()
                    && (s.x - x).powi(2) + (s.y - y).powi(2) <= r * r
            }
            Some(StateOrder::Follow(g)) => self.group_leader(ship, g, s.star).is_none(),
            Some(StateOrder::Jump(Some(z))) => !s.hyper && s.star == z,
            _ => false,
        }
    }
}

/// Переменная скрипта по имени.
pub fn var<'a>(vars: &'a [Var], name: &str) -> Option<&'a Value> {
    vars.iter().find(|v| v.name == name).map(|v| &v.value)
}
