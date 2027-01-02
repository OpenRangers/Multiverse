use super::{default_script_player, script_player};
use crate::clan_story::STORY_VARS;
use crate::model::*;
use mv_script::{Value, Var};

/// Мод с данными игрока: скрипт и его переменные.
struct OwnMod {
    file: &'static str,
    vars: &'static [&'static str],
    /// Код дня идёт за каждого игрока, а не за одного хозяина.
    days: bool,
}

const TERMINAL: &str = "Script.Mod_ExpBK";
const AUTOBOT: &str = "Script.Mod_AutoBot";
const NUKES: &str = "Script.Mod_ShuNukes";
const IMPLANTS: &str = "Script.Mod_ExpImplants";
const ELECTION: &str = "Script.Mod_RevElection";
const SCIENCE: &str = "Script.Mod_ExpScienceRanks";
/// Сведения корабля об учёной степени: у кого они есть, тот и записан в исследователи чёрных дыр.
const SCIENCE_INFO: &str = "Science_rank_infos";
/// Особые сведения корабля о ядерных торпедах: шахты, перезарядка, выбранная цель. Их код действий — всё управление.
const NUKES_INFO: &str = "ShuNukes_NuclearMissiles";
const BRIDGE: &str = "Script.Mod_ExpPilotBridge";
/// Сведения корабля с мостиком: их код рисует рубку, прячет на мостике «конец хода» и ставит мостик на новый корпус.
pub(super) const BRIDGE_INFO: &str = "PlayerBridgeHV_infos";
/// Признак «свой мостик мода» на корпусе: его ставит начальный код мода.
const BRIDGE_MARK: u8 = 3;
/// Сведения, чей код меняет экраны своего игрока. `ExpSkills` и `ExpScienceRanks` включают им кнопку навыков и значок
/// степени на время, пока открыт экран корабля: пока его держал хозяин, они мерцали и у гостя.
const UI_INFOS: [&str; 4] = [NUKES_INFO, "ExpSkillsInfos", SCIENCE_INFO, BRIDGE_INFO];
/// Надписи, которые эти сведения записали всем, пока игрок был один или до этой правки: они — хозяина.
const HOST_UI: [(&str, &str); 4] = [
    ("Ship", "PerksUpPanel"),
    ("Ship", "CustomRankImage_2"),
    ("Ship", "CustomRankImage_2_NR"),
    ("StarMap", "TickHullModeSwitcher"),
];
/// Доп. свойство корпуса «пусковая шахта» того же мода.
const NUKES_SHAFT: &str = "ShuNukes_NukeShaft";

/// `ExpImplants`: «сейчас разговор о вспышке (1) или страхе (2)» — мод ставит его перед `Dialog` и ждёт в третьем блоке.
const HAIL_FLAG: &str = "GExpImplantsDialog";
/// Сведения корабля, из которых мод берёт слова такого разговора.
const HAIL_INFOS: [&str; 2] = ["bioMM_FL_NPC", "bioMM_FS_NPC"];

/// Сообщение тому, чья удалённая закупка не открылась.
const SHOP_BUSY: &str = "Терминал удалённых закупок занят: на этой станции через него уже покупает другой игрок. \
                         Попробуйте, когда он закончит.";

/// Скрипты, чей код игрока идёт и для гостя, со своими переменными.
const MODS: [OwnMod; 11] = [
    OwnMod {
        file: AUTOBOT,
        vars: &[],
        days: true,
    },
    OwnMod {
        file: NUKES,
        vars: &[],
        days: true,
    },
    OwnMod {
        file: TERMINAL,
        // Терминал удалённых закупок: место, комиссия, счёт покупок, «открыто меню игры», предмет-противовес в трюме,
        // признак «нельзя выбросить» корпуса и сколько предметов магазина спрятано.
        vars: &[
            "is_equip_purchase",
            "cur_store",
            "cur_commission",
            "buy_count",
            "buy_day_goods",
            "buy_day_equip",
            "LTradeLicenseCheck",
            "in_menu",
            "hull_size_changed",
            "tint2",
            "tint3",
        ],
        days: false,
    },
    OwnMod {
        file: IMPLANTS,
        // Счётчики поставленных имплантов с ежедневным действием, срок и место каждого, свободные места тела в разговоре.
        // Какие из них общие, а какие скрипта, решает сам мод ([`GLOBALS`]).
        vars: &[
            "open_hole",
            "open_hole_star",
            "open_hole_count",
            "open_hole_data",
            "broot_data",
            "add_dialog_cd",
            "cur_stama",
            "free_brain",
            "free_eye",
            "free_hand",
        ],
        // «Королевская воля», «Брутфорс» и «Варпер» работают кодом дня; проход по новым
        // кораблям в нём второй раз за сутки ничего не находит (`lastShipId`).
        days: true,
    },
    // Наборы мест под артефакты: номер набора мод держит в надписи экрана корабля — своей у каждого игрока.
    OwnMod {
        file: "Script.Mod_ExtraArtSlots",
        vars: &[],
        days: false,
    },
    // Помехи на радаре игрока — по его кораблю.
    OwnMod {
        file: "Script.Mod_EvoJamming",
        vars: &[],
        days: false,
    },
    OwnMod {
        file: "Script.Mod_ShuPrison",
        vars: &["last_turn_in_prison"],
        days: false,
    },
    OwnMod {
        file: "Script.Mod_EvoMC",
        vars: &["illness_note", "stimulants_note"],
        days: false,
    },
    OwnMod {
        file: "Script.Mod_EvoComfyCamo",
        vars: &["confusedShip", "recognizedShip"],
        days: false,
    },
    // Навыки сверх шести — в общей переменной ([`GLOBALS`]); код дня заводит игроку сведения, без которых они не
    // действуют.
    OwnMod {
        file: "Script.Mod_ExpSkills",
        vars: &[],
        days: true,
    },
    // Учёная степень: чёрные дыры считает код дня, наны и шансы опытов копит разговор, списки предметов — выбор в нём.
    OwnMod {
        file: SCIENCE,
        vars: &[
            "EXP_science_status",
            "add_complete",
            "player_bh_score",
            "num_experiments",
            "destruct_chance",
            "acrin_lvl_chance",
            "hull_damage",
            "Klesh_mon",
            "cur_item",
            "chosen_akrin",
            "akrin_num_array",
            "bh_items",
            "bh_item_names",
            "bh_item_indexes",
            "bh_item_costs",
            "bh_item_types",
            "bh_item_sizes",
            "bh_items_page",
            "num_bh_items",
            "bh_total_cost",
            "bh_total_size",
        ],
        days: true,
    },
];

/// Переменные, которым начальный код даёт не ноль: ячейка массива и число (`None` — сама переменная).
const STARTS: [(&str, &str, Option<usize>, i32); 2] = [
    (SCIENCE, "destruct_chance", None, 70),
    (SCIENCE, "acrin_lvl_chance", Some(1), 100),
];

/// Значение у игрока, о котором мод ещё ничего не записал.
#[derive(Clone, Copy)]
enum Fresh {
    /// Объявленное в скрипте.
    Declared,
    /// Раса его корабля.
    Race,
    /// Случайное из промежутка по зерну корабля — как `RndObject` начального кода у хозяина.
    Between(i32, i32),
    /// Такое же, как у остальных, но эти ячейки вложенных массивов — 0.
    Like(&'static [&'static str]),
    /// Массив того же вида, все числа — 0.
    Blank,
}

/// Общие переменные скриптов с данными игрока.
const GLOBALS: [(&str, Fresh); 16] = [
    (HAIL_FLAG, Fresh::Declared),
    ("IsAutoBotCheatOn", Fresh::Declared),
    ("ModAutoBot_TakeOffFlag", Fresh::Declared),
    // Свойства торпед у всех одни; закупка за год и «впервые заговорил» — свои.
    (
        "g_NukeParams",
        Fresh::Like(&["NukesPerYear", "NukesSold", "DialogStatus"]),
    ),
    ("CurrentPlayerRace_Global", Fresh::Race),
    ("GlobalImplantsEnduranceBonus", Fresh::Declared),
    // `ExpImplants`: нагрузка имплантов и сколько стоит «Брутфорсов», «Королевских воль», имплантов с разговором.
    ("stama_count", Fresh::Declared),
    ("broot", Fresh::Declared),
    ("king_will", Fresh::Declared),
    ("add_dialog", Fresh::Blank),
    (
        "GQuestVarExt_PrisonPhysicalStrength",
        Fresh::Between(41, 59),
    ),
    ("GQuestVarExt_PrisonIntelligence", Fresh::Between(41, 59)),
    ("GQuestVarExt_PrisonCockroach", Fresh::Declared),
    ("GQuestVarExt_PrisonQuestBegunMark", Fresh::Declared),
    ("ExpSkillsArray", Fresh::Blank),
    // Сколько дыр нужно до степени, у всех одно; степень и счёт дыр — свои.
    (
        "PlayerScienceRank",
        Fresh::Like(&["CurrentRank", "HolesExplored", "HolesToNextRankLeft"]),
    ),
];

/// Ключ общих переменных среди скриптов.
const SHARED: &str = "";
/// Ключ общих переменных сюжета клана — там же.
const STORY: &str = "сюжет клана";

/// Что вернуть после кода: чьи были значения скрипта и общие, чьи экраны.
#[derive(Default)]
pub(crate) struct OwnBack {
    vars: Option<(String, ShipId)>,
    globals: Option<ShipId>,
    story: Option<ShipId>,
    ui: Option<Option<PlayerId>>,
}

/// Надбавки умений `bonSkill1`…`bonSkill6` среди надбавок корабля; четвёртая — торговля.
const FIRST_SKILL: u8 = 22;
const SKILLS: usize = 6;
const TRADE: usize = 3;
/// Ниже этого надбавка умения не бывает: самый большой штраф смены расы — 10, и он снимается отдельно; прочие (болезнь
/// имплантов, стимуляторы) — до 6.
const WORST: i32 = -8;
const REHAB: &str = "ExpImplants_ChangeRaceRehabilitation";
const LICENSE: &str = "Trade_license";

fn skill_slot(k: u8) -> Option<usize> {
    let k = usize::from(k.checked_sub(FIRST_SKILL)?);
    (k < SKILLS).then_some(k)
}

/// Обнулить ячейки `names` массива `v` и вложенных в него.
fn clear_cells(v: &mut Value, names: &[&str]) {
    let Value::Array(a) = v else {
        return;
    };
    let mut cells = a.items().to_vec();
    for c in &mut cells {
        if names.contains(&c.name.as_str()) {
            c.value = Value::Int(0);
        } else {
            clear_cells(&mut c.value, names);
        }
    }
    *v = Value::array(cells);
}

/// Обнулить все числа массива `v` и вложенных в него.
fn blank(v: &mut Value) {
    let Value::Array(a) = v else {
        *v = Value::Int(0);
        return;
    };
    let mut cells = a.items().to_vec();
    for c in &mut cells {
        blank(&mut c.value);
    }
    *v = Value::array(cells);
}

/// Импланты `ExpImplants`, которые мод считает переменными: `Uni_code` описания → переменная и её ячейка.
const IMPLANT_COUNTS: [(i64, &str, Option<usize>); 5] = [
    (11, "broot", None),
    (19, "king_will", None),
    (20, "open_hole", None),
    (28, "add_dialog", Some(2)),
    (29, "add_dialog", Some(1)),
];

/// Идёт ли код дня скрипта `file` за каждого игрока партии.
pub(crate) fn own_days(file: &str) -> bool {
    MODS.iter().any(|m| m.days && m.file == file)
}

/// Особые сведения, которые есть только у игроков: рейнджеру, который был игроком, в сохранении для обычной игры они
/// не нужны — их код там сработал бы за хозяина сохранения.
pub fn player_info(kind: &str) -> bool {
    matches!(kind, NUKES_INFO | BRIDGE_INFO)
}

/// Группа этого скрипта — игроки партии, каждый со своим состоянием ([`World::own_bind`]).
pub fn player_group(file: &str) -> bool {
    file == AUTOBOT
}

/// Переменные игрока в скрипте `file`.
pub(crate) fn own_names(file: &str) -> &'static [&'static str] {
    if file == ELECTION {
        return &["vTalkAgit"];
    }
    MODS.iter().find(|m| m.file == file).map_or(&[], |m| m.vars)
}

impl World {
    /// Перед кодом скрипта номер `script` (`usize::MAX` — код вне скрипта): переменные игрока — того, чей это код.
    pub(crate) fn own_enter(&mut self, script: usize) -> OwnBack {
        let mut back = OwnBack::default();
        let owner = self.script_owner(script);
        if owner != 0 {
            // Новичок входит с предысторией пирата: игроком партии он ещё не числится, а вербовка уже идёт за него.
            let host = self.story_host().filter(|&h| h != self.own_host);
            if let Some(h) = host.filter(|_| self.own_now.is_empty()) {
                self.own_move(h);
            }
            back.story = self.own_turn(STORY, owner);
        }
        if self.players.len() < 2 {
            return back;
        }
        let (Some(me), Some(host)) = (script_player(self), default_script_player(self)) else {
            return back;
        };
        let Some(&player) = (self.players.iter())
            .find(|(_, p)| p.ship == me)
            .map(|(id, _)| id)
        else {
            return back;
        };
        let file = self.ai.scripts.scripts.get(script).map(|r| &r.file);
        if file.is_some_and(|f| MODS.iter().any(|m| m.file == f)) {
            back.ui = Some(self.ui_owner.replace(player));
        }
        if self.own_host != host {
            self.own_move(host);
        }
        // Код хозяина, и чужих значений на месте нет — обычный случай.
        if me == host && self.own_now.is_empty() {
            return back;
        }
        if let Some(file) = self.ai.scripts.scripts.get(script).map(|r| r.file.clone())
            && !own_names(&file).is_empty()
        {
            back.vars = self.own_turn(&file, me).map(|was| (file, was));
        }
        back.globals = self.own_turn(SHARED, me);
        if owner == 0 {
            let whose = if self.story_vars_ready(me) {
                me
            } else {
                self.own_host
            };
            back.story = self.own_turn(STORY, whose);
        }
        back
    }

    /// Есть ли у игрока корабля `me` свои переменные сюжета клана.
    pub(crate) fn story_vars_ready(&self, me: ShipId) -> bool {
        self.own_now.get(STORY) == Some(&me)
            || (self.own_vars.get(&me)).is_some_and(|m| m.contains_key(STORY))
    }

    /// Хозяин партии сменился: в переменных скриптов — значения нового, прежнего — отложены.
    fn own_move(&mut self, host: ShipId) {
        if self.own_host != 0 && self.own_now.is_empty() {
            let files = MODS.iter().filter(|m| !m.vars.is_empty()).map(|m| m.file);
            for key in files.chain([ELECTION, SHARED, STORY]) {
                self.own_turn(key, host);
            }
            self.own_now.clear();
        }
        self.own_host = host;
    }

    /// После кода: прежние значения на место.
    pub(crate) fn own_leave(&mut self, back: OwnBack) {
        if let Some(ui) = back.ui {
            self.ui_owner = ui;
        }
        if let Some(was) = back.globals {
            self.own_turn(SHARED, was);
        }
        if let Some(was) = back.story {
            self.own_turn(STORY, was);
        }
        if let Some((file, was)) = back.vars {
            self.own_turn(&file, was);
        }
    }

    /// Поставить в переменные `key` (скрипт или [`SHARED`]) значения игрока `me`; итог — чьи были.
    fn own_turn(&mut self, key: &str, me: ShipId) -> Option<ShipId> {
        let was = self.own_now.get(key).copied().unwrap_or(self.own_host);
        if was == me {
            return None;
        }
        let names: Vec<&'static str> = match key {
            SHARED => GLOBALS.iter().map(|g| g.0).collect(),
            STORY => STORY_VARS.to_vec(),
            _ => own_names(key).to_vec(),
        };
        let common = matches!(key, SHARED | STORY);
        let list: &[Var] = if common {
            &self.ai.scripts.globals
        } else {
            let rec = self.ai.scripts.scripts.iter().find(|r| r.file == key)?;
            &rec.init_vars
        };
        let now: Vec<(String, Value)> = (list.iter())
            .filter(|v| names.contains(&v.name.as_str()))
            .map(|v| (v.name.clone(), v.value.clone()))
            .collect();
        if now.is_empty() {
            return None;
        }
        let mut next = (self.own_vars.get_mut(&me))
            .and_then(|m| m.remove(key))
            .unwrap_or_default();
        for (name, v) in &now {
            if !next.iter().any(|(n, _)| n == name) {
                next.push((name.clone(), self.own_fresh(key, name, me, v)));
            }
        }
        self.own_vars
            .entry(was)
            .or_default()
            .insert(key.into(), now);
        self.own_vars.retain(|_, m| !m.is_empty());
        let list = if common {
            &mut self.ai.scripts.globals
        } else {
            let rec = self.ai.scripts.scripts.iter_mut().find(|r| r.file == key)?;
            &mut rec.init_vars
        };
        for (name, value) in next {
            if let Some(v) = list.iter_mut().find(|v| v.name == name) {
                v.value = value;
            }
        }
        if me == self.own_host {
            self.own_now.remove(key);
        } else {
            self.own_now.insert(key.into(), me);
        }
        Some(was)
    }

    /// Первое значение переменной `name` у игрока `me`; `other` — нынешнее, другого игрока.
    fn own_fresh(&self, key: &str, name: &str, me: ShipId, other: &Value) -> Value {
        let declared = |list: &[Var]| {
            (list.iter().find(|v| v.name == name)).map_or(Value::Int(0), |v| v.value.clone())
        };
        let zeroed = || {
            let mut v = other.clone();
            blank(&mut v);
            v
        };
        // Записан в исследователи до того, как счёт стал своим: общий счёт — и его.
        let science = key == SCIENCE || key == SHARED && name == "PlayerScienceRank";
        let known = |s: &Ship| (s.ai.infos.iter()).any(|i| i.kind == SCIENCE_INFO && !i.deleted);
        if science && self.ships.get(&me).is_some_and(known) {
            return other.clone();
        }
        if let Some((_, _, cell, n)) = STARTS.iter().find(|s| s.0 == key && s.1 == name) {
            let Value::Array(a) = zeroed() else {
                return Value::Int(*n);
            };
            let mut cells = a.items().to_vec();
            if let Some(c) = cell.and_then(|k| cells.get_mut(k)) {
                c.value = Value::Int(*n);
            }
            return Value::array(cells);
        }
        if !matches!(key, SHARED | STORY) {
            let v = (self.script_code.get(key)).map_or(Value::Int(0), |c| declared(&c.file.locals));
            // Массив переменная получает в начальном коде, а он второй раз не идёт.
            return match (&v, other) {
                (Value::Array(_), _) | (_, Value::Array(_)) => zeroed(),
                _ => v,
            };
        }
        let ship = self.ships.get(&me);
        match GLOBALS.iter().find(|g| g.0 == name).map(|g| g.1) {
            Some(Fresh::Race) => Value::Int(ship.map_or(0, |s| s.race)),
            Some(Fresh::Between(a, b)) => {
                let seed = ship.map_or(0, |s| s.seed).wrapping_add(name.len() as u32);
                Value::Int(a + (seed % (b - a + 1) as u32) as i32)
            }
            Some(Fresh::Blank) => zeroed(),
            Some(Fresh::Like(zero)) => {
                let mut v = other.clone();
                clear_cells(&mut v, zero);
                v
            }
            _ => (self.script_code.values())
                .find(|c| c.file.globals.iter().any(|v| v.name == name))
                .map_or(Value::Int(0), |c| declared(&c.file.globals)),
        }
    }

    /// Дать каждому игроку партии то, что скрипт завёл одному хозяину: место в группе `AutoBot`, запись о ядерных
    /// торпедах и мостик. Кто игроком быть перестал, из группы выходит: корабль дальше ведёт свой ИИ.
    pub(crate) fn own_bind(&mut self) {
        if !self.ai.scripts_on || self.players.is_empty() {
            return;
        }
        let mut people: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        people.retain(|id| self.ships.contains_key(id));
        let host = default_script_player(self);
        self.own_split_ui(host);
        let (mut nukes, mut bridge) = (false, false);
        for r in &mut self.ai.scripts.scripts {
            nukes |= r.file == NUKES;
            bridge |= r.file == BRIDGE;
            if r.file != AUTOBOT {
                continue;
            }
            let Some(group) = r.ships.first().map(|s| s.group) else {
                continue;
            };
            let first = usize::try_from(group).ok().and_then(|g| {
                let c = self.script_code.get(&r.file)?;
                c.file.groups.get(g).map(|g| g.state)
            });
            (r.ships).retain(|s| people.contains(&s.ship) || Some(s.ship) == host);
            for &ship in &people {
                if !r.ships.iter().any(|s| s.ship == ship) {
                    r.ships.push(mv_script::state::ScriptShipRec {
                        group,
                        ship,
                        state: first.unwrap_or(0),
                        ..Default::default()
                    });
                }
            }
        }
        if people.len() < 2 {
            return;
        }
        if bridge && self.info_kind_known(BRIDGE_INFO) {
            self.own_bridges(&people);
        }
        if !nukes || !self.info_kind_known(NUKES_INFO) {
            return;
        }
        // Число шахт мод пишет в запись только при смене корпуса (`t_OnPlayerChangeHull`): у корпуса, надетого до
        // записи, оно берётся с него самого.
        let shaft = super::api_more6::module_block_hash(NUKES_SHAFT);
        for id in people {
            let has = |s: &Ship| (s.ai.infos.iter()).any(|i| i.kind == NUKES_INFO && !i.deleted);
            if self.ships.get(&id).is_none_or(has) {
                continue;
            }
            let shafts: i32 = (self.ships[&id].gear.equipment.iter())
                .find(|i| i.kind == crate::speed::HULL)
                .into_iter()
                .flat_map(|i| &i.extra)
                .filter(|(m, _)| m.hash == shaft)
                .map(|(_, n)| n)
                .sum();
            let info = self.new_info_ref();
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.infos.push(crate::scripts::infos::CustomInfo {
                    id: info,
                    kind: NUKES_INFO.into(),
                    desc: "NoShow".into(),
                    data: [0; 3],
                    texts: ["NukeTorpedo".into(), format!("{shafts},0"), String::new()],
                    deleted: false,
                });
            }
        }
    }

    /// Мостик каждому из `people` — как начальный код `ExpPilotBridge` своему `Player()`. У кого
    /// запись уже есть, тому корпус ведёт сам мод.
    fn own_bridges(&mut self, people: &[ShipId]) {
        for &id in people {
            let has = |s: &Ship| (s.ai.infos.iter()).any(|i| i.kind == BRIDGE_INFO && !i.deleted);
            if self.ships.get(&id).is_none_or(has) {
                continue;
            }
            let info = self.new_info_ref();
            let Some(s) = self.ships.get_mut(&id) else {
                continue;
            };
            s.ai.infos.push(crate::scripts::infos::CustomInfo {
                id: info,
                kind: BRIDGE_INFO.into(),
                desc: "NoShow".into(),
                ..Default::default()
            });
            // Флагман «Тень Империи» (1) остаётся собой.
            let hull = (s.gear.equipment.iter_mut()).find(|i| i.kind == crate::speed::HULL);
            if let Some(h) = hull.filter(|h| matches!(h.flagship, 0 | 2)) {
                h.flagship = BRIDGE_MARK;
                World::sync_hull_look(s);
            }
        }
    }

    /// В партии больше одного игрока: надписи [`HOST_UI`] из общих становятся надписями хозяина.
    fn own_split_ui(&mut self, host: Option<ShipId>) {
        let player = (self.players.values().find(|p| Some(p.ship) == host)).map(|p| p.id);
        let Some(player) = player.filter(|_| self.players.len() > 1) else {
            return;
        };
        for (form, path) in HOST_UI {
            crate::uiform::hand_over(
                &mut self.ai.interface_state,
                || &mut self.ai.player_ui.entry(player).or_default().state,
                form,
                path,
            );
        }
    }

    /// Новости кода дня, который идёт за каждого игрока, — тому, за кого он идёт: «вы изучили 7 чёрных дыр».
    pub(crate) fn own_news(&self) -> Option<ShipId> {
        let k = self.current_script.filter(|_| self.players.len() > 1)?;
        let mine = (self.ai.scripts.scripts.get(k)).is_some_and(|r| r.file == SCIENCE);
        script_player(self).filter(|_| mine)
    }

    /// Код дня скрипта номер `i` ещё и от имени каждого гостя ([`own_days`]).
    pub(crate) fn own_guest_days(&mut self, i: usize) {
        let host = default_script_player(self);
        let guests: Vec<ShipId> = (self.players.values().map(|p| p.ship))
            .filter(|&s| Some(s) != host && self.ships.contains_key(&s))
            .collect();
        let Some(file) = self.ai.scripts.scripts.get(i).map(|r| r.file.clone()) else {
            return;
        };
        if guests.is_empty() || !own_days(&file) {
            return;
        }
        let Some(c) = self.script_code.get(&file).cloned() else {
            return;
        };
        let old = self.script_speaker;
        for ship in guests {
            self.script_speaker = Some(ship);
            self.run_script_block(i, &c.turn, 0);
        }
        self.script_speaker = old;
    }

    /// Разговор с кораблём `k`: флаг `ExpImplants` остался от разговора, который к игроку не попал (он сел, погиб, его
    /// занял другой оклик), а у `k` слов для него нет — флаг снимается, иначе окно вышло бы пустым.
    pub(crate) fn own_stray_hail(&mut self, k: ShipId) {
        let back = self.own_enter(usize::MAX);
        let flag = (self.ai.scripts.globals.iter_mut()).find(|v| v.name == HAIL_FLAG);
        if let Some(v) = flag
            && let Some(kind) = usize::try_from(v.value.as_i64() - 1).ok()
            && let Some(kind) = HAIL_INFOS.get(kind)
        {
            let has = |s: &Ship| (s.ai.infos.iter()).any(|i| i.kind == *kind && !i.deleted);
            if !self.ships.get(&k).is_some_and(has) {
                v.value = Value::Int(0);
            }
        }
        self.own_leave(back);
    }

    /// Начальный код скрипта — за всю партию, а не за хозяина: экраны, которые он готовит, — у всех.
    pub(crate) fn own_start(&mut self, back: &OwnBack) {
        if back.ui.is_some() {
            self.ui_owner = None;
        }
    }

    /// Видит ли код мода событие галактики `kind` с числами `data` суток `day`: сданное задание — того, кто его сдал.
    /// «Королевская воля» `ExpImplants` платит за каждое, а код дня идёт за каждого игрока.
    pub(crate) fn own_sees_event(&self, kind: &str, day: i32, data: &[i32]) -> bool {
        if kind != "PlayerFinishesQuest" || self.players.len() < 2 {
            return true;
        }
        let mine = (self.current_script)
            .and_then(|k| self.ai.scripts.scripts.get(k))
            .is_some_and(|r| r.file == IMPLANTS);
        if !mine {
            return true;
        }
        let me = script_player(self);
        let mut who = (self.ai.quests_done.iter())
            .filter(|q| q.day == day && q.data == data)
            .map(|q| q.ship)
            .peekable();
        who.peek().is_none() || who.any(|s| Some(s) == me)
    }

    /// Удалённая закупка `ExpBK` на одной станции — одна: мод прячет товар станции под именами по её номеру, и вторая
    /// закупка уничтожила бы спрятанное первой. Перед входом игрока корабля `sid` в магазин:
    /// другой уже закупает здесь — закупка входящего отменяется, ему открывается магазин как есть.
    pub(crate) fn own_shop_enter(&mut self, sid: ShipId) {
        if self.players.len() < 2
            || !self.ai.scripts_on
            || !self.ai.scripts.scripts.iter().any(|r| r.file == TERMINAL)
        {
            return;
        }
        let dock = |w: &World, id: ShipId| {
            let s = w.ships.get(&id)?;
            s.docked.filter(|_| w.bridge_mode(id) <= 0)
        };
        let Some(place) = dock(self, sid) else {
            return;
        };
        // Магазин закупки открыт: в трюме служебный предмет, а место закупки названо (0, 1 и −1 — не названо).
        let open =
            |w: &mut World, id: ShipId| w.own_var(TERMINAL, "hull_size_changed", id, None) != 0;
        let wants = |w: &mut World, id: ShipId| {
            let at = w.own_var(TERMINAL, "is_equip_purchase", id, None);
            at > 1 && at != i64::from(u32::MAX)
        };
        if !wants(self, sid) || open(self, sid) {
            return;
        }
        let others: Vec<ShipId> = (self.players.values().map(|p| p.ship))
            .filter(|&id| id != sid && dock(self, id) == Some(place))
            .collect();
        if !others
            .into_iter()
            .any(|id| wants(self, id) && open(self, id))
        {
            return;
        }
        self.own_var(TERMINAL, "is_equip_purchase", sid, Some(Value::Int(0)));
        let day = self.day as i32;
        self.upsert_message(sid, "", 0, day, SHOP_BUSY.into());
    }

    /// Чьи экраны меняет код действий сведений `kind` корабля `ship`: у [`UI_INFOS`] — самого игрока.
    pub(crate) fn info_ui_owner(&self, ship: ShipId, kind: &str) -> Option<PlayerId> {
        let own = UI_INFOS.contains(&kind) && self.players.len() > 1;
        own.then(|| self.players.values().find(|p| p.ship == ship))?
            .map(|p| p.id)
    }

    /// Автобот останавливает время галактики на сутки взлёта (режим `ZAWARUDO`), чтобы его игрок не потерял ход. На
    /// двоих и больше это остановило бы и остальных: режим автобот не трогает, взлёт — на ход позже.
    pub(crate) fn own_time_stop(&self) -> bool {
        self.players.len() > 1 && self.autobot_context()
    }

    pub(crate) fn autobot_context(&self) -> bool {
        self.current_script
            .and_then(|k| self.ai.scripts.scripts.get(k))
            .is_some_and(|r| r.file == AUTOBOT)
    }

    /// Включён ли автобот у игрока корабля `ship`.
    fn autobot_on(&self, ship: ShipId) -> bool {
        const NAME: &str = "IsAutoBotCheatOn";
        let bound = |r: &mv_script::state::ScriptRec| {
            r.file == AUTOBOT && r.ships.iter().any(|s| s.ship == ship)
        };
        if !self.ai.scripts_on || !self.ai.scripts.scripts.iter().any(bound) {
            return false;
        }
        // Чьи значения сейчас в общих переменных: переменные других отложены.
        let now = (self.own_now.get(SHARED).copied())
            .or((self.own_host != 0).then_some(self.own_host))
            .or_else(|| default_script_player(self));
        let v = if now == Some(ship) {
            (self.ai.scripts.globals.iter().find(|v| v.name == NAME)).map(|v| &v.value)
        } else {
            (self.own_vars.get(&ship).and_then(|m| m.get(SHARED)))
                .and_then(|l| l.iter().find(|(n, _)| n == NAME))
                .map(|(_, v)| v)
        };
        v.is_some_and(|v| v.as_i64() != 0)
    }

    /// Автобот игрока `p` ведёт корабль и без хозяина — тот не в сети или отошёл. Не ведёт, когда гибель откатывает к
    /// сохранению всю партию: корабль без присмотра откатывал бы её раз за разом.
    pub fn autobot_flies(&self, p: PlayerId) -> bool {
        let ship = self.players.get(&p).map(|p| p.ship);
        !self.death_reload() && ship.is_some_and(|s| self.autobot_on(s))
    }

    /// Код автобота идёт за корабль `ship`, хозяина которого нет в сети.
    fn autobot_alone(&self, ship: ShipId) -> bool {
        self.absent(ship)
            && (self.current_script)
                .and_then(|k| self.ai.scripts.scripts.get(k))
                .is_some_and(|r| r.file == AUTOBOT)
    }

    /// Автобот без хозяина не действует ([`Self::autobot_flies`]): решений за корабль `ship` нет.
    pub(crate) fn autobot_waits(&self, ship: ShipId) -> bool {
        self.death_reload() && self.autobot_alone(ship)
    }

    /// Экран, который автобот без хозяина спрашивает у клиента: взлетает мод только с экрана планеты или станции. В
    /// космосе, в тюрьме и когда автобот не действует — пусто. `None` — спросить клиента.
    pub(crate) fn autobot_screen(&self) -> Option<&'static str> {
        let ship = script_player(self).filter(|&s| self.autobot_alone(s))?;
        let s = self.ships.get(&ship)?;
        let planet = s.planet.and_then(|p| self.planets.get(&p));
        Some(match planet {
            _ if self.death_reload() || s.ai.in_prison => "",
            Some(p) if p.owner == i32::from(crate::loot::OWNER_NOBODY) => "PlanetNO",
            Some(_) => "Planet",
            None if s.docked.is_some() => "RuinsTalk",
            None => "",
        })
    }

    /// Переменные `vars` скрипта `file` ([`None`] — общие) такими, какими их видит игрок корабля `me`: для его
    /// сохранения в формате обычной игры.
    pub fn own_seen(&self, file: Option<&str>, vars: &[Var], me: ShipId) -> Vec<Var> {
        let mut out = vars.to_vec();
        let host = self.own_host;
        if self.players.len() < 2 || host == 0 || me == host {
            return out;
        }
        let key = file.unwrap_or(SHARED);
        let of = |key: &str| self.own_vars.get(&me).and_then(|m| m.get(key));
        let (own, story) = (of(key), of(STORY).filter(|_| file.is_none()));
        for v in &mut out {
            let mine = match file {
                Some(f) => own_names(f).contains(&v.name.as_str()),
                None => GLOBALS.iter().any(|g| g.0 == v.name),
            };
            if mine {
                let set = own.and_then(|l| l.iter().find(|(n, _)| *n == v.name));
                v.value = match set {
                    Some((_, x)) => x.clone(),
                    None => self.own_fresh(key, &v.name, me, &v.value),
                };
            } else if let Some((_, x)) = story.and_then(|l| l.iter().find(|(n, _)| *n == v.name)) {
                v.value = x.clone();
            }
        }
        out
    }

    /// Исполнить `f` с общими переменными игрока корабля `ship` (квесты с внешними переменными).
    pub(crate) fn with_own<R>(&mut self, ship: ShipId, f: impl FnOnce(&mut World) -> R) -> R {
        let old = self.script_speaker.replace(ship);
        let back = self.own_enter(usize::MAX);
        let r = f(self);
        self.own_leave(back);
        self.script_speaker = old;
        r
    }

    /// Переменная `name` скрипта `file` у игрока корабля `ship`; `set` — записать.
    fn own_var(&mut self, file: &str, name: &str, ship: ShipId, set: Option<Value>) -> i64 {
        let Some(k) = self.ai.scripts.scripts.iter().position(|r| r.file == file) else {
            return 0;
        };
        let old = self.script_speaker.replace(ship);
        let back = self.own_enter(k);
        let v = (self.ai.scripts.scripts[k].init_vars.iter_mut()).find(|v| v.name == name);
        let now = v.map_or(0, |v| {
            if let Some(x) = set {
                v.value = x;
            }
            v.value.as_i64()
        });
        self.own_leave(back);
        self.script_speaker = old;
        now
    }

    /// Игрок ушёл из партии (или партия загружена) с открытым магазином `ExpBK`: мод считает магазин закрытым. Пока тот
    /// открыт, в трюме лежит служебный предмет размера −999 999, а товар выбранной планеты — на станции; без закрытия
    /// место в трюме оставалось бы бесконечным.
    pub fn leave_mod_shop(&mut self, player: PlayerId) {
        let Some(ship) = self.players.get(&player).map(|p| p.ship) else {
            return;
        };
        let file = TERMINAL;
        if self.ai.scripts_on && self.own_var(file, "hull_size_changed", ship, None) != 0 {
            self.form_now = Some("EquipmentShop");
            self.form_event(ship, false);
            self.form_now = None;
            self.own_var(file, "in_menu", ship, Some(Value::Int(0)));
            self.shop_screen_gone(player);
        }
        self.screens_gone(player, ship);
    }

    /// Чьими глазами код действий события корабля `ship`: игрока партии — его самого, прочих — как было.
    pub(crate) fn event_speaker(&self, ship: ShipId) -> Option<ShipId> {
        if self.players.len() > 1 && self.players.values().any(|p| p.ship == ship) {
            Some(ship)
        } else {
            self.script_speaker
        }
    }

    pub(crate) fn player_links(&self, ship: ShipId) -> Vec<(usize, ShipId)> {
        let scripts = &self.ai.scripts.scripts;
        let bound = |k: usize, id: ShipId| scripts[k].ships.iter().any(|s| s.ship == id);
        let host = (self.players.len() > 1)
            .then(|| default_script_player(self))
            .flatten()
            .filter(|&h| h != ship && self.players.values().any(|p| p.ship == ship));
        (0..scripts.len())
            .filter_map(|k| {
                if bound(k, ship) {
                    return Some((k, ship));
                }
                let host = host.filter(|&h| bound(k, h))?;
                (MODS.iter().any(|m| m.file == scripts[k].file)).then_some((k, host))
            })
            .collect()
    }

    pub(crate) fn own_heal(&mut self) {
        self.own_heal_shop();
        // Партия, записанная между остановкой времени автоботом и её снятием: снять стало некому, сутки не росли никогда.
        if self.players.len() > 1
            && self.ai.cheat_modes[5] != 0
            // У старых партий без источника оставляем прежнее восстановление.
            && self.ai.stopped_by_autobot.unwrap_or_else(|| self.ai.scripts.scripts.iter().any(|r| r.file == AUTOBOT))
        {
            self.ai.cheat_modes[5] = 0;
            self.ai.stopped_by_autobot = None;
            self.script_log
                .push("загрузка: остановка времени автоботом снята".into());
        }
        self.own_heal_skills();
        self.own_heal_implants();
        // После умений: закрытие заводит игрокам свои записи, а по их отсутствию видно невылеченную партию.
        for p in self.players.keys().copied().collect::<Vec<_>>() {
            self.leave_mod_shop(p);
        }
    }

    /// Штрафы умений от чужих данных: партия двоих и больше, ни у кого ещё нет своих записей.
    fn own_heal_skills(&mut self) {
        let runs = |f: &str| self.ai.scripts.scripts.iter().any(|r| r.file == f);
        if self.players.len() < 2
            || !self.own_vars.is_empty()
            || !(runs("Script.Mod_ExpImplants") || runs(TERMINAL))
        {
            return;
        }
        let Some(host) = default_script_player(self) else {
            return;
        };
        let mut lost = [0; SKILLS];
        let mut fixed = false;
        let mut ids: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        ids.sort_by_key(|&id| id == host);
        for id in ids {
            let Some(s) = self.ships.get_mut(&id) else {
                continue;
            };
            let mut skills = [0; SKILLS];
            for (k, v) in &s.gear.bonuses {
                if let Some(x) = skill_slot(*k).and_then(|k| skills.get_mut(k)) {
                    *x = *v;
                }
            }
            let was = skills;
            s.ai.infos.retain(|i| {
                if i.kind != REHAB {
                    return true;
                }
                let list = i.texts.first().map_or("", String::as_str);
                for (x, p) in skills.iter_mut().zip(list.split(',')) {
                    *x += p.trim().parse::<i32>().unwrap_or(0);
                }
                false
            });
            let license = i32::from((s.ai.infos.iter()).any(|i| i.kind == LICENSE && !i.deleted));
            for (k, x) in skills.iter_mut().enumerate() {
                let base = if k == TRADE { license } else { 0 };
                if *x <= WORST {
                    if id != host {
                        lost[k] += base - *x;
                    }
                    *x = base;
                } else if id == host && lost[k] > 0 {
                    *x = (*x).min((*x - lost[k]).max(base));
                }
            }
            if skills == was {
                continue;
            }
            fixed = true;
            s.gear.bonuses.retain(|b| skill_slot(b.0).is_none());
            s.gear.bonuses.extend(
                (skills.iter().enumerate())
                    .filter(|x| *x.1 != 0)
                    .map(|(k, v)| (FIRST_SKILL + k as u8, *v)),
            );
        }
        let race = self.ships.get(&host).map_or(0, |s| s.race);
        for v in &mut self.ai.scripts.globals {
            match v.name.as_str() {
                "CurrentPlayerRace_Global" => v.value = Value::Int(race),
                "GlobalImplantsEnduranceBonus" if fixed => v.value = Value::Int(0),
                _ => {}
            }
        }
        if fixed {
            self.script_log
                .push("загрузка: штрафы умений от чужих данных модов сняты".into());
        }
    }

    /// Счётчики имплантов `ExpImplants` до v2.0.7 были одни на партию: каждому игроку — по его собственным сведениям об
    /// имплантах. Своё значение хоть у одного уже есть — партия вылечена.
    fn own_heal_implants(&mut self) {
        const LOAD: &str = "stama_count";
        let done = (self.own_vars.values())
            .filter_map(|m| m.get(SHARED))
            .any(|l| l.iter().any(|(n, _)| n == LOAD));
        let known = self.ai.scripts.globals.iter().any(|v| v.name == LOAD)
            && self.ai.scripts.scripts.iter().any(|r| r.file == IMPLANTS);
        // Без текстов игры не узнать, какой имплант какой.
        let texts = !self.cfg_lang.is_empty() || !self.ai.texts.is_empty();
        if self.players.len() < 2 || default_script_player(self).is_none() || !texts {
            return;
        }
        let main = |s: &Ship| (s.ai.infos.iter()).any(|i| !i.deleted && i.kind == "bioMM");
        let ids: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        if done || !known || !ids.iter().any(|id| self.ships.get(id).is_some_and(main)) {
            return;
        }
        for id in ids {
            let mut load = 0;
            let mut counts = [0; IMPLANT_COUNTS.len()];
            let infos = self.ships.get(&id).map_or(&[][..], |s| &s.ai.infos);
            for i in infos.iter().filter(|i| !i.deleted) {
                let Some(path) = i.texts.get(1).filter(|t| t.starts_with("Biomodules")) else {
                    continue;
                };
                load += i.data[0];
                let key = format!("{path}.Uni_code");
                let code = (self.cfg_lang.get(&key))
                    .or_else(|| self.ai.texts.get(&key).map(String::as_str))
                    .and_then(|t| t.trim().parse::<i64>().ok());
                for (n, c) in counts.iter_mut().zip(IMPLANT_COUNTS) {
                    *n += i32::from(code == Some(c.0));
                }
            }
            // Мод берёт нагрузку отсюда при каждом входе в свой разговор.
            let main = (self.ships.get_mut(&id))
                .and_then(|s| (s.ai.infos.iter_mut()).find(|i| !i.deleted && i.kind == "bioMM"));
            if let Some(i) = main {
                i.texts[2] = load.to_string();
            }
            let old = self.script_speaker.replace(id);
            let k = (self.ai.scripts.scripts.iter()).position(|r| r.file == IMPLANTS);
            let back = self.own_enter(k.unwrap_or(usize::MAX));
            let rec = k.and_then(|k| self.ai.scripts.scripts.get_mut(k));
            let list = (self.ai.scripts.globals.iter_mut())
                .chain(rec.into_iter().flat_map(|r| &mut r.init_vars));
            for v in list {
                if v.name == LOAD {
                    v.value = Value::Int(load);
                }
                for (n, (_, name, cell)) in counts.iter().zip(IMPLANT_COUNTS) {
                    if v.name != name {
                        continue;
                    }
                    match (cell, &mut v.value) {
                        (None, x) => *x = Value::Int(*n),
                        (Some(k), Value::Array(a)) => {
                            let mut cells = a.items().to_vec();
                            if let Some(c) = cells.get_mut(k) {
                                c.value = Value::Int(*n);
                            }
                            v.value = Value::array(cells);
                        }
                        _ => {}
                    }
                }
            }
            self.own_leave(back);
            self.script_speaker = old;
        }
        self.script_log
            .push("загрузка: счётчики имплантов — у каждого игрока свои".into());
    }

    /// Загрузка партии: удалённая закупка `ExpBK`, которая застряла открытой. Терминал гостя до v2.0.6 её открывал, а
    /// закрывал только код хозяина — и обычные покупки хозяина уходили на планету гостя. Пока
    /// закупка правда идёт, магазин той планеты пуст: товар перенесён на станцию.
    fn own_heal_shop(&mut self) {
        let Some(rec) = (self.ai.scripts.scripts.iter()).find(|r| r.file == TERMINAL) else {
            return;
        };
        let at = (rec.init_vars.iter()).find(|v| v.name == "is_equip_purchase");
        let Some(at) = at.and_then(|v| match v.value {
            Value::Dword(x) => Some(x),
            Value::Int(x) => u32::try_from(x).ok(),
            _ => None,
        }) else {
            return;
        };
        if at < 2 || at == u32::MAX {
            return;
        }
        let full = if at.is_multiple_of(2) {
            (self.planets.get(&(at / 2))).is_none_or(|p| !p.shop.is_empty())
        } else {
            (self.ships.get(&(at / 2))).is_none_or(|s| !s.shop.is_empty())
        };
        if !full {
            return;
        }
        for r in &mut self.ai.scripts.scripts {
            if r.file != TERMINAL {
                continue;
            }
            for v in &mut r.init_vars {
                if matches!(v.name.as_str(), "is_equip_purchase" | "in_menu") {
                    v.value = Value::Int(0);
                }
            }
        }
        self.script_log.push(format!(
            "загрузка: застрявшая удалённая закупка ExpBK ({at}) закрыта"
        ));
    }
}
