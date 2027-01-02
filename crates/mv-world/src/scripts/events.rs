//! Коды действий: события кораблей и предметов для скриптов.
//!
//! Событие `ev` посылается кораблю `К` с объектами 1, 2 и целым параметром; по очереди исполняются коды действий:
//! 1. игрок — коды состояний всех его привязок к скриптам, с последней к первой; иначе — код состояния его привязки;
//! 2. коды особых сведений корабля, по порядку;
//! 3. трюм с конца: у предмета код из данных, затем код привязки (у орудия коды привязки событий 1, 2, 10 — только
//!    если объект 2 — это орудие; 11, 23 — только если ракета выпущена этим орудием);
//! 4. артефакты с конца: код из данных — только у надетого, затем код привязки — и у снятого.
//!
//! Параметр идёт по цепочке: каждый код видит, что оставил предыдущий (`ScriptItemActParam`), и может его сменить;
//! что осталось — итог события. Корпус `К` разбит посреди цепочки — цепочка обрывается (кроме `OnDeath`). Обход трюма
//! и артефактов — по снимку номеров предметов: удалённый посреди цепочки предмет пропускается.
//!
//! Код начинается фильтром `[события|шаги]`; код состояния — строка «код действия» состояния, код привязки — `ItemOnActCode`. Код из
//! данных — подблок `OnActCode` блока предмета или вида сведений в `Lang.dat`, фильтр — строки
//! `OnActCodeTypes` и `OnActStepTypes` ([`World::attach_act_blocks`]); у предмета с привязкой он исполняется в
//! переменных её скрипта.
//!
//! Виды рассылки: К — кораблю целиком ([`World::ship_event`]), П — код привязки одного предмета
//! ([`World::link_event`]), Д — код из данных одного предмета ([`World::data_event`]), С — код одних сведений корабля
//! ([`World::info_event`]); у П, Д и С корабль события может быть 0 («без корабля»).
//!
//! Вложенные вызовы:
//! - рассылка К очищает текущий скрипт на время цепочки, П, Д и С сохраняют его; на время каждого кода привязки и кода из
//!   данных привязанного предмета текущий скрипт — скрипт этой привязки;
//! - переменные скрипта на время вызова функции мира возвращаются в мир ([`super::Host::call_vars`]), поэтому код
//!   действия того же скрипта, вызванный изнутри его блока, видит и меняет их. После кода прежний текущий скрипт получает
//!   назад свои `CurShip` и `EndState`; внутри рассылки К он пуст, и в `CurShip` скрипта привязки остаётся корабль события.
//!
//! В партии `Player()` кода событий корабля игрока — этот игрок.

use super::*;
use mv_script::lang::Stmt;

/// Имена событий по номеру: фильтр сравнивает их с учётом регистра.
pub const EVENTS: [&str; 62] = [
    "OnStep",
    "OnWeaponShot",
    "OnMissileShot",
    "OnDealingDamage",
    "OnDealingFatalDamage",
    "OnDealingKamikazeDamage",
    "OnTakingDamage",
    "OnTakingDamageEn",
    "OnTakingDamageSp",
    "OnTakingDamageMi",
    "OnWeaponShot2",
    "OnMissileShot2",
    "OnGettingWeaponHit",
    "OnGettingMissileHit",
    "OnDroidRepair",
    "OnItemPickUp",
    "OnScan",
    "OnChameleonConfusion",
    "OnScanPossibility",
    "OnAnotherItem",
    "OnAnotherItem2",
    "OnAnotherGoods",
    "OnItemHit",
    "OnMissileHittingObject",
    "OnEnteringForm",
    "OnLeavingForm",
    "OnReEnteringForm",
    "OnEnteringOtherShip",
    "OnLeavingOtherShip",
    "OnReEnteringOtherShip",
    "OnPlayerSkillIncrease",
    "OnPlayerTalkedWithShip",
    "OnShipTalkedWithPlayer",
    "OnDropItem",
    "OnDropItemFixed",
    "OnMovingItemToStorage",
    "OnReduceEqBattle",
    "OnReduceEqUse",
    "OnReduceEqForce",
    "OnReduceEqForsage",
    "OnItemDestroy",
    "OnPlayerChangeHull",
    "OnPlayerUseMM",
    "OnPlayerBuyEq",
    "OnItemEquip",
    "OnItemDeEquip",
    "OnTrancPacking",
    "OnShipBuysGoods",
    "OnShipSellsGoods",
    "OnShowingItemInfo",
    "OnShowingShipInfo",
    "OnShowingStarInfo",
    "OnNonStandartEqChange",
    "OnCustomTargetting",
    "OnCustomTargettingCheck",
    "OnStartAB",
    "OnABItemDrop",
    "OnGovItemReward",
    "OnCheckingUsability",
    "OnCheckingUsability2",
    "OnCheckingUsabilityGoods",
    "OnDeath",
];

pub const ON_STEP: u8 = 0;
pub const ON_WEAPON_SHOT: u8 = 1;
pub const ON_MISSILE_SHOT: u8 = 2;
pub const ON_DEALING_DAMAGE: u8 = 3;
pub const ON_DEALING_FATAL_DAMAGE: u8 = 4;
pub const ON_DEALING_KAMIKAZE_DAMAGE: u8 = 5;
pub const ON_TAKING_DAMAGE: u8 = 6;
/// События 7, 8, 9 — урон энергией, осколками, ракетой (`OnTakingDamageEn/Sp/Mi`).
pub const ON_TAKING_DAMAGE_EN: u8 = 7;
pub const ON_WEAPON_SHOT2: u8 = 10;
pub const ON_MISSILE_SHOT2: u8 = 11;
pub const ON_GETTING_WEAPON_HIT: u8 = 12;
pub const ON_GETTING_MISSILE_HIT: u8 = 13;
pub const ON_DROID_REPAIR: u8 = 14;
pub const ON_ITEM_PICK_UP: u8 = 15;
pub const ON_SCAN: u8 = 16;
pub const ON_CHAMELEON_CONFUSION: u8 = 17;
pub const ON_SCAN_POSSIBILITY: u8 = 18;
pub const ON_ANOTHER_ITEM: u8 = 19;
pub const ON_ANOTHER_GOODS: u8 = 21;
pub const ON_PLAYER_SKILL_INCREASE: u8 = 30;
pub const ON_PLAYER_TALKED_WITH_SHIP: u8 = 31;
pub const ON_SHIP_TALKED_WITH_PLAYER: u8 = 32;
pub const ON_ITEM_HIT: u8 = 22;
pub const ON_ENTERING_FORM: u8 = 24;
pub const ON_LEAVING_FORM: u8 = 25;
pub const ON_RE_ENTERING_FORM: u8 = 26;
pub const ON_ENTERING_OTHER_SHIP: u8 = 27;
pub const ON_LEAVING_OTHER_SHIP: u8 = 28;
pub const ON_RE_ENTERING_OTHER_SHIP: u8 = 29;
pub const ON_MISSILE_HITTING_OBJECT: u8 = 23;
pub const ON_REDUCE_EQ_BATTLE: u8 = 36;
pub const ON_REDUCE_EQ_USE: u8 = 37;
pub const ON_DROP_ITEM: u8 = 33;
pub const ON_DROP_ITEM_FIXED: u8 = 34;
pub const ON_MOVING_ITEM_TO_STORAGE: u8 = 35;
pub const ON_REDUCE_EQ_FORCE: u8 = 38;
pub const ON_REDUCE_EQ_FORSAGE: u8 = 39;
pub const ON_ITEM_DESTROY: u8 = 40;
pub const ON_PLAYER_CHANGE_HULL: u8 = 41;
pub const ON_PLAYER_USE_MM: u8 = 42;
pub const ON_PLAYER_BUY_EQ: u8 = 43;
pub const ON_ITEM_EQUIP: u8 = 44;
pub const ON_ITEM_DE_EQUIP: u8 = 45;
pub const ON_TRANC_PACKING: u8 = 46;
pub const ON_SHIP_BUYS_GOODS: u8 = 47;
pub const ON_SHIP_SELLS_GOODS: u8 = 48;
pub const ON_SHOWING_ITEM_INFO: u8 = 49;
pub const ON_SHOWING_SHIP_INFO: u8 = 50;
pub const ON_SHOWING_STAR_INFO: u8 = 51;
pub const ON_NON_STANDART_EQ_CHANGE: u8 = 52;
pub const ON_CUSTOM_TARGETTING: u8 = 53;
pub const ON_CUSTOM_TARGETTING_CHECK: u8 = 54;
pub const ON_START_AB: u8 = 55;
pub const ON_AB_ITEM_DROP: u8 = 56;
pub const ON_GOV_ITEM_REWARD: u8 = 57;
pub const ON_CHECKING_USABILITY: u8 = 58;
pub const ON_CHECKING_USABILITY2: u8 = 59;
pub const ON_CHECKING_USABILITY_GOODS: u8 = 60;
pub const ON_DEATH: u8 = 61;

/// Вид ссылки «снаряд звезды» (номер снаряда в младших битах).
pub const REF_MISSILE: u32 = 0xB000_0000;
/// Вид ссылки «астероид звезды».
pub const REF_ASTEROID: u32 = 0xC000_0000;

/// Номер события по имени `t_On…`.
pub fn event_const(name: &str) -> Option<i32> {
    let n = name.strip_prefix("t_")?;
    EVENTS.iter().position(|e| *e == n).map(|i| i as i32)
}

const ALL_EVENTS: u64 = (1 << EVENTS.len()) - 1;
const ALL_STEPS: u16 = 0x0FFF;

/// Фильтр кода действия: события (бит — номер) и шаги `OnStep` 0…11.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActFilter {
    pub events: u64,
    pub steps: u16,
}

impl ActFilter {
    /// Разобрать текст кода: фильтр и сам код. Нет префикса — все события и все шаги.
    pub fn split(text: &str) -> (Self, &str) {
        let t = text.trim_start();
        let Some((head, code)) = t.strip_prefix('[').and_then(|r| r.split_once(']')) else {
            return (Self::parts("", ""), text);
        };
        let (ev, st) = head.split_once('|').unwrap_or((head, ""));
        (Self::parts(ev, st), code)
    }

    /// Фильтр по списку событий `ev` и шагов `st` (префикс `[события|шаги]` или строки блока данных): оба пусты — все
    /// события и все шаги.
    pub fn parts(ev: &str, st: &str) -> Self {
        let all = Self {
            events: ALL_EVENTS,
            steps: ALL_STEPS,
        };
        if ev.is_empty() && st.is_empty() {
            all
        } else if ev == "Any" {
            Self {
                events: ALL_EVENTS,
                steps: steps_mask(st),
            }
        } else if ev.is_empty() {
            Self {
                events: 1 << ON_STEP,
                steps: steps_mask(st),
            }
        } else {
            // Имена — целые слова между запятыми, с учётом регистра: пробел внутри списка ломает совпадение.
            let mut events = ev
                .split(',')
                // В фильтре модов встречается и имя константы t_On….
                .map(|n| n.strip_prefix("t_").unwrap_or(n))
                .filter_map(|n| EVENTS.iter().position(|e| *e == n))
                .fold(0u64, |m, i| m | 1 << i);
            if !st.is_empty() {
                events |= 1 << ON_STEP;
            }
            Self {
                events,
                steps: steps_mask(st),
            }
        }
    }

    /// Код откликается на событие `ev` с параметром `param` (у `OnStep` параметр — номер шага).
    pub fn takes(&self, ev: u8, param: i32) -> bool {
        if ev >= 64 || self.events & (1 << ev) == 0 {
            return false;
        }
        ev != ON_STEP || (0..12).contains(&param) && self.steps & (1 << param) != 0
    }
}

/// Шаги через запятую: из каждой части — её цифры, годны 0…11; пусто или `Any` — все.
fn steps_mask(s: &str) -> u16 {
    if s.is_empty() || s == "Any" {
        return ALL_STEPS;
    }
    s.split(',')
        .filter_map(|p| {
            let d: String = p.chars().filter(char::is_ascii_digit).collect();
            d.parse::<u32>().ok().filter(|n| *n < 12)
        })
        .fold(0u16, |m, n| m | 1 << n)
}

/// Код из данных: склейка подблока `OnActCode` и строки фильтра `OnActCodeTypes`,
/// `OnActStepTypes`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DataAct {
    pub code: String,
    pub events: String,
    pub steps: String,
    /// Фильтр по `events` и `steps`, разобранный при подключении.
    pub filter: ActFilter,
    /// Номер блока: ключ его переменных.
    pub number: usize,
}

/// Событие рассылки: номер, объекты, параметр.
#[derive(Clone, Debug, PartialEq)]
pub struct Fire {
    pub ev: u8,
    pub o1: Value,
    pub o2: Value,
    pub param: i32,
}

impl Fire {
    pub fn new(ev: u8, o1: Value, o2: Value, param: i32) -> Self {
        Self { ev, o1, o2, param }
    }

    /// Событие без объектов.
    pub fn bare(ev: u8, param: i32) -> Self {
        Self::new(ev, Value::Dword(0), Value::Dword(0), param)
    }
}

/// Блок кода из данных предмета вида `kind` с именем блока `name`: свои артефакты (виды 8, 9) —
/// `Artefacts.CustomArtefacts.<имя>`, прочие артефакты — `Artefacts.<имя вида>`, бесполезный — `UselessItems.<имя>`;
/// у прочих предметов кода из данных нет.
pub(crate) fn data_block(kind: u8, name: &str) -> Option<String> {
    match kind {
        8 | 9 if !name.is_empty() => Some(format!("Artefacts.CustomArtefacts.{name}")),
        10..=41 => Some(format!(
            "Artefacts.{}",
            crate::storage_page::ART_NAMES[usize::from(kind - 8)]
        )),
        crate::gov::USELESS if !name.is_empty() => Some(format!("UselessItems.{name}")),
        _ => None,
    }
}

/// Блок сведений вида `kind`.
pub(crate) fn info_block(kind: &str) -> String {
    format!("ShipInfo.AddInfo.CustomInfos.{kind}")
}

/// Ссылка на корабль события; 0 — «без корабля».
fn ship_or_zero(ship: ShipId) -> Value {
    if ship == 0 {
        Value::Dword(0)
    } else {
        ship_ref(ship)
    }
}

/// Скомпилированный код действия (кэш по тексту, `World::act_cache`).
#[derive(Debug)]
pub struct ActCode {
    pub filter: ActFilter,
    pub code: Vec<Stmt>,
}

/// Событие, чья цепочка сейчас исполняется; вложенные события — стопкой (`World::act_stack`), функции видят верхнее.
#[derive(Clone, Debug, PartialEq)]
pub struct ActFrame {
    pub ev: u8,
    pub o1: Value,
    pub o2: Value,
    pub ship: ShipId,
    pub param: i32,
    /// Предмет кода (`CurItem()`): предмет привязки или предмет кода из данных; 0 — код состояния.
    pub item: u32,
    /// Особое сведение кода (`CurInfo()`); 0 — нет.
    pub info: u32,
}

/// Код привязки предмета: скрипт, текст, чьи переменные ([`World::link_code_now`]).
pub(crate) struct LinkCode {
    script: usize,
    text: String,
    key: usize,
}

/// Откуда код цепочки.
enum Src {
    /// Код состояния или привязки скрипта номер `script`; `key` — чьи переменные.
    Script {
        script: usize,
        text: String,
        key: usize,
    },
    /// Код из данных блока `path` (предмета или вида сведений); у предмета с привязкой — в переменных её скрипта.
    Data { path: String, script: Option<usize> },
}

/// Предел записей кэша кодов: тексты, собранные скриптами на лету, не копятся без конца.
const CACHE_MAX: usize = 4096;

impl World {
    /// Скомпилированный код по тексту (из кэша); не компилируется — `None` (строка в журнал скриптов).
    fn act_code(&mut self, text: &str) -> Option<Arc<ActCode>> {
        if let Some(c) = self.act_cache.get(text) {
            return Some(c.clone());
        }
        let (filter, body) = ActFilter::split(text);
        let code = match compile(body) {
            Ok(c) => c,
            Err(e) => {
                // Негодный текст запоминается пустым кодом: иначе он разбирался бы заново при каждом событии.
                self.script_log.push(format!("код действия: {e}"));
                Vec::new()
            }
        };
        if self.act_cache.len() >= CACHE_MAX {
            self.act_cache.clear();
        }
        let c = Arc::new(ActCode { filter, code });
        self.act_cache.insert(text.to_string(), c.clone());
        Some(c)
    }

    /// Подложить коды из данных: путь блока → (код, `OnActCodeTypes`, `OnActStepTypes`)
    /// (`mv_data::scr::act_blocks`).
    pub fn attach_act_blocks(&mut self, blocks: BTreeMap<String, (String, String, String)>) {
        self.act_blocks = Arc::new(
            blocks
                .into_iter()
                .enumerate()
                .map(|(number, (k, (code, events, steps)))| {
                    (
                        k,
                        DataAct {
                            number,
                            filter: ActFilter::parts(&events, &steps),
                            code,
                            events,
                            steps,
                        },
                    )
                })
                .collect(),
        );
        self.act_cache.clear();
        self.ai.scripts.data_vars.clear();
    }

    /// Блок кода из данных предмета, если код в данных есть.
    fn data_path(&self, kind: u8, name: &str) -> Option<String> {
        data_block(kind, name).filter(|p| self.act_blocks.contains_key(p))
    }

    /// Скомпилированный код из данных блока `path` (кэш по пути: все предметы с одним блоком делят код); нет — `None`.
    fn data_code(&mut self, path: &str) -> Option<Arc<ActCode>> {
        let key = format!("\u{1}{path}");
        if let Some(c) = self.act_cache.get(&key) {
            return Some(c.clone());
        }
        let d = self.act_blocks.get(path)?.clone();
        let code = match compile(&d.code) {
            // Переменные — одни на блок.
            Ok(mut c) => {
                c.insert(0, Stmt::Scope(super::DATA_VARS | d.number));
                c
            }
            Err(e) => {
                self.script_log.push(format!("код действия {path}: {e}"));
                return None;
            }
        };
        if self.act_cache.len() >= CACHE_MAX {
            self.act_cache.clear();
        }
        let c = Arc::new(ActCode {
            filter: d.filter,
            code,
        });
        self.act_cache.insert(key, c.clone());
        Some(c)
    }

    /// Скрипт, к которому привязан предмет `item` (любая привязка, с кодом или без).
    pub(crate) fn item_link_script(&self, item: u32) -> Option<usize> {
        if item == 0 {
            return None;
        }
        self.ai
            .scripts
            .scripts
            .iter()
            .position(|r| r.items.iter().any(|l| l.id == item))
    }

    /// Вид и имя блока предмета `id` где угодно: корабли, склады, предметы скриптов, звёзды.
    pub(crate) fn item_meta(&self, id: u32) -> Option<(u8, String)> {
        if id == 0 {
            return None;
        }
        let gear = |i: &GearItem| (i.id == id).then(|| (i.kind, i.name.clone()));
        self.ships
            .values()
            .flat_map(|s| s.gear.equipment.iter().chain(&s.gear.artifacts))
            .find_map(gear)
            .or_else(|| self.stored_items.iter().find_map(|r| gear(&r.item)))
            .or_else(|| {
                self.ai
                    .script_items
                    .get(&id)
                    .map(|i| (i.kind, i.name.clone()))
            })
            .or_else(|| {
                self.stars
                    .values()
                    .flat_map(|st| st.items.iter())
                    .find(|i| i.id == id)
                    .map(|i| (i.kind, i.config_name.clone()))
            })
    }

    /// Код действия состояния корабля `ship` в скрипте номер `script`; пусто — `None`.
    fn state_act_code(&self, script: usize, ship: ShipId) -> Option<String> {
        let rec = self.ai.scripts.scripts.get(script)?;
        let state = rec.ships.iter().find(|s| s.ship == ship)?.state;
        let code = self.script_code.get(&rec.file)?;
        let st = code.file.states.get(usize::try_from(state).ok()?)?;
        if code.file.is_dialog(&st.text) && st.action.chars().count() < 32 {
            return None;
        }
        (!st.action.trim().is_empty()).then(|| st.action.clone())
    }

    /// Привязка предмета `item` с непустым кодом действия: скрипт и текст.
    pub(crate) fn link_act_code(&self, item: u32) -> Option<(usize, String)> {
        if item == 0 {
            return None;
        }
        self.ai
            .scripts
            .scripts
            .iter()
            .enumerate()
            .find_map(|(k, r)| {
                r.items
                    .iter()
                    .find(|l| l.id == item)
                    .map(|l| (k, l.action_text.clone()))
            })
            .filter(|(_, t)| !t.trim().is_empty())
    }

    /// Код привязки предмета `item` как есть сейчас — исполнить его после того, как привязка снята
    /// ([`World::freed_event`]).
    pub(crate) fn link_code_now(&self, item: u32) -> Option<LinkCode> {
        if !self.act_ready() {
            return None;
        }
        let (script, text) = self.link_act_code(item)?;
        let key = self.link_vars_key(script, item, &text);
        Some(LinkCode { script, text, key })
    }

    /// Событие 40 предмета, который уничтожил `FreeItem`: привязка `link` уже снята. Код данных
    /// предмет видит, в коде привязки `CurItem()` — 0.
    pub(crate) fn freed_event(
        &mut self,
        (kind, name, id): (u8, &str, u32),
        link: Option<LinkCode>,
    ) {
        self.destroyed_event(kind, name, id);
        // Готовность кодов смотрели до снятия привязки: эта могла быть последней.
        if let Some(LinkCode { script, text, key }) = link
            && self.any_player()
        {
            let f = Fire::bare(ON_ITEM_DESTROY, 0);
            self.act_one(0, f, 0, 0, Src::Script { script, text, key });
        }
    }

    /// Чьи переменные у кода состояния корабля `ship` в скрипте `script` — состояния.
    fn state_vars_key(&self, script: usize, ship: ShipId) -> usize {
        let rec = self.ai.scripts.scripts.get(script);
        let bound = rec.and_then(|r| r.ships.iter().find(|s| s.ship == ship));
        super::STATE_VARS | bound.map_or(0, |s| s.state.max(0) as usize)
    }

    /// То же у кода привязки предмета `item`: у каждой свои, даже при одинаковом тексте `text`; новый текст — новый код.
    fn link_vars_key(&self, script: usize, item: u32, text: &str) -> usize {
        let rec = self.ai.scripts.scripts.get(script);
        let link = rec.and_then(|r| r.items.iter().position(|l| l.id == item));
        // FNV-1a.
        let hash = text.bytes().fold(0x811C_9DC5u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
        super::LINK_VARS | link.unwrap_or(0) << super::LINK_SHIFT | hash as usize
    }

    /// Есть ли у корабля `s` хоть один код цепочки К (фильтры не смотрятся): дешёвая проверка до рассылки в бою, где
    /// сама рассылка дорога (`combat_events.rs`).
    pub(crate) fn act_any_on(&self, s: &Ship) -> bool {
        self.act_any(s, |_| true)
    }

    /// Нужна ли кораблю `s` рассылка события `ev` с параметром `param`: событие берёт фильтр хоть одного кода цепочки
    /// К. Удалённые сведения уходят из списка в начале рассылки — с ними она нужна, как только коды есть.
    pub(crate) fn act_takes(&self, s: &Ship, ev: u8, param: i32) -> bool {
        self.act_any(s, |f| f.takes(ev, param))
            || s.ai.infos.iter().any(|i| i.deleted) && self.act_any_on(s)
    }

    /// Есть ли в цепочке К корабля `s` код, фильтр которого проходит `ok`.
    fn act_any(&self, s: &Ship, ok: impl Fn(ActFilter) -> bool) -> bool {
        if !self.ai.scripts_on {
            return false;
        }
        let text_ok = |t: &str| ok(ActFilter::split(t).0);
        let block_ok = |p: &str| self.act_blocks.get(p).is_some_and(|d| ok(d.filter));
        let scripts = &self.ai.scripts.scripts;
        if self
            .player_links(s.id)
            .into_iter()
            .any(|(k, bound)| self.state_act_code(k, bound).is_some_and(|t| text_ok(&t)))
        {
            return true;
        }
        // Снятый артефакт отвечает только кодом привязки.
        let worn = || {
            let arts = s.gear.artifacts.iter().filter(|a| a.installed);
            s.gear.equipment.iter().chain(arts)
        };
        if !self.act_blocks.is_empty()
            && (s
                .ai
                .infos
                .iter()
                .any(|i| !i.deleted && block_ok(&info_block(&i.kind)))
                || worn().any(|it| data_block(it.kind, &it.name).is_some_and(|p| block_ok(&p))))
        {
            return true;
        }
        // Привязок у модов сотни, а вопрос идёт за каждый корабль на каждом шаге боя: сперва номер, фильтр кода — только
        // у предметов самого корабля.
        let gear = s.gear.equipment.iter().chain(&s.gear.artifacts);
        let own: Vec<u32> = gear.map(|it| it.id).filter(|&id| id != 0).collect();
        scripts.iter().flat_map(|r| r.items.iter()).any(|l| {
            own.contains(&l.id) && !l.action_text.trim().is_empty() && text_ok(&l.action_text)
        })
    }

    /// Есть ли у предмета вида `kind` с блоком `name` и номером `id` код П или Д.
    pub(crate) fn item_has_act(&self, kind: u8, name: &str, id: u32) -> bool {
        self.ai.scripts_on
            && (self.data_path(kind, name).is_some() || self.link_act_code(id).is_some())
    }

    /// Берёт ли событие `ev` с параметром `param` код предмета — из данных или привязки.
    pub(crate) fn item_takes(&self, kind: u8, name: &str, id: u32, ev: u8, param: i32) -> bool {
        self.ai.scripts_on
            && (data_block(kind, name)
                .and_then(|p| self.act_blocks.get(&p))
                .is_some_and(|d| d.filter.takes(ev, param))
                || (self.link_act_code(id))
                    .is_some_and(|(_, t)| ActFilter::split(&t).0.takes(ev, param)))
    }

    /// Есть ли у мира хоть один код действия, который может откликнуться (привязки, состояния, данные).
    pub(crate) fn act_codes_exist(&self) -> bool {
        if !self.act_blocks.is_empty() {
            return true;
        }
        self.ai.scripts.scripts.iter().enumerate().any(|(k, r)| {
            r.items
                .iter()
                .any(|l| l.id != 0 && !l.action_text.trim().is_empty())
                || r.ships
                    .iter()
                    .any(|s| self.state_act_code(k, s.ship).is_some())
        })
    }

    /// Событие `ev` кораблю `ship` с объектами `o1`, `o2` и параметром `param`; итог — параметр после
    /// всей цепочки. Без скриптов, без кораблей и без кодов — параметр как был.
    pub fn ship_event(&mut self, ship: ShipId, ev: u8, o1: Value, o2: Value, param: i32) -> i32 {
        if !self.ai.scripts_on || !self.ships.contains_key(&ship) || !self.act_codes_exist() {
            return param;
        }
        // Помеченные к удалению сведения уходят из списка в начале рассылки, если не идёт ни одно событие.
        if self.act_stack.is_empty()
            && let Some(s) = self.ships.get_mut(&ship)
        {
            s.ai.infos.retain(|i| !i.deleted);
        }
        self.act_stack.push(ActFrame {
            ev,
            o1,
            o2,
            ship,
            param,
            item: 0,
            info: 0,
        });
        let previous = self.current_script.replace(usize::MAX);
        let speaker = self.event_speaker(ship);
        let speaker = std::mem::replace(&mut self.script_speaker, speaker);
        self.act_chain(ship, ev);
        self.script_speaker = speaker;
        self.current_script = previous;
        self.act_stack.pop().map_or(param, |f| f.param)
    }

    /// Обход цепочки кодов события на вершине стопки.
    fn act_chain(&mut self, ship: ShipId, ev: u8) {
        // 1. Коды состояний: у игрока — все привязки с последней к первой, у прочих — единственная.
        let player = self
            .ships
            .get(&ship)
            .is_some_and(|s| self.is_player_ship(s));
        let mut links = self.player_links(ship);
        if !player {
            links.truncate(1);
        }
        for (k, bound) in links.into_iter().rev() {
            if let Some(text) = self.state_act_code(k, bound) {
                self.act_set_item(0, 0);
                let key = self.state_vars_key(k, bound);
                let script = k;
                // После кода привязки не-игрока корпус не проверяется.
                if !self.act_run(ship, ev, Src::Script { script, text, key }, player) {
                    return;
                }
            }
        }
        // 2. Особые сведения корабля по порядку: снимок ссылок, помеченные к удалению молчат.
        let infos: Vec<(u32, String)> = self.ships.get(&ship).map_or(Vec::new(), |s| {
            s.ai.infos
                .iter()
                .filter(|i| !i.deleted)
                .map(|i| (i.id, i.kind.clone()))
                .collect()
        });
        for (id, kind) in infos {
            let alive = self
                .ships
                .get(&ship)
                .is_some_and(|s| s.ai.infos.iter().any(|i| i.id == id && !i.deleted));
            let path = info_block(&kind);
            if !alive || !self.act_blocks.contains_key(&path) || self.party_mutes(ship, &kind, ev) {
                continue;
            }
            self.act_set_item(0, id);
            let ui = self.ui_owner;
            self.ui_owner = self.info_ui_owner(ship, &kind).or(ui);
            let go_on = self.act_run(ship, ev, Src::Data { path, script: None }, true);
            self.ui_owner = ui;
            if !go_on {
                return;
            }
        }
        // 3. Трюм с конца: код из данных, затем код привязки.
        let items: Vec<u32> = self.ships.get(&ship).map_or(Vec::new(), |s| {
            s.gear.equipment.iter().map(|i| i.id).collect()
        });
        for id in items.into_iter().rev() {
            if !self.act_item(ship, ev, id, false) {
                return;
            }
        }
        // 4. Артефакты с конца, и снятые: у них молчит только код из данных (`act_item`).
        let arts: Vec<u32> = self.ships.get(&ship).map_or(Vec::new(), |s| {
            s.gear.artifacts.iter().map(|a| a.id).collect()
        });
        for id in arts.into_iter().rev() {
            if !self.act_item(ship, ev, id, true) {
                return;
            }
        }
    }

    /// Коды предмета `id` корабля `ship` (из данных, затем привязки); `false` — цепочка оборвана. У артефакта код из
    /// данных — только у надетого, код привязки — у любого.
    fn act_item(&mut self, ship: ShipId, ev: u8, id: u32, art: bool) -> bool {
        let Some(s) = self.ships.get(&ship) else {
            return false;
        };
        let list = if art {
            &s.gear.artifacts
        } else {
            &s.gear.equipment
        };
        // Предмет ушёл с корабля посреди цепочки — пропустить.
        let Some(it) = list.iter().find(|i| i.id == id) else {
            return true;
        };
        let weapon = !art && crate::shipcmd::is_weapon(it.kind);
        let worn = !art || it.installed;
        if let Some(path) = self.data_path(it.kind, &it.name).filter(|_| worn) {
            self.act_set_item(id, 0);
            let script = self.item_link_script(id);
            if !self.act_run(ship, ev, Src::Data { path, script }, true) {
                return false;
            }
        }
        let Some((script, text)) = self.link_act_code(id) else {
            return true;
        };
        if weapon && !self.act_weapon_takes(ev, id) {
            return true;
        }
        self.act_set_item(id, 0);
        let key = self.link_vars_key(script, id, &text);
        self.act_run(ship, ev, Src::Script { script, text, key }, true)
    }

    /// Мир с кодами действий и включёнными скриптами: иначе рассылки молчат.
    pub fn act_ready(&self) -> bool {
        self.ai.scripts_on && self.act_codes_exist()
    }

    /// Рассылка П: код привязки предмета `item`, корабль события `ship` (0 — без корабля); итог —
    /// параметр после кода.
    pub fn link_event(&mut self, item: u32, ship: ShipId, f: Fire) -> i32 {
        if !self.act_ready() {
            return f.param;
        }
        let Some((script, text)) = self.link_act_code(item) else {
            return f.param;
        };
        let key = self.link_vars_key(script, item, &text);
        self.act_one(ship, f, item, 0, Src::Script { script, text, key })
    }

    /// Рассылка Д: код из данных предмета `item` вида `kind` с именем блока `name`.
    pub fn data_event(
        &mut self,
        (kind, name, item): (u8, &str, u32),
        ship: ShipId,
        f: Fire,
    ) -> i32 {
        if !self.act_ready() {
            return f.param;
        }
        let Some(path) = self.data_path(kind, name) else {
            return f.param;
        };
        let script = self.item_link_script(item);
        self.act_one(ship, f, item, 0, Src::Data { path, script })
    }

    /// Рассылки П и Д предмета одной цепочкой (вторая видит итог первой): `data_first` — сначала Д.
    pub fn item_event(
        &mut self,
        (kind, name, item): (u8, &str, u32),
        ship: ShipId,
        f: Fire,
        data_first: bool,
    ) -> i32 {
        if !self.act_ready() {
            return f.param;
        }
        let mut f = f;
        if data_first {
            f.param = self.data_event((kind, name, item), ship, f.clone());
            self.link_event(item, ship, f)
        } else {
            f.param = self.link_event(item, ship, f.clone());
            self.data_event((kind, name, item), ship, f)
        }
    }

    /// Рассылка С: код особых сведений `info` корабля `ship` (помеченные к удалению молчат).
    pub fn info_event(&mut self, ship: ShipId, info: u32, f: Fire) -> i32 {
        if !self.act_ready() {
            return f.param;
        }
        let kind = self
            .ships
            .values()
            .flat_map(|s| s.ai.infos.iter())
            .find(|i| i.id == info && !i.deleted)
            .map(|i| i.kind.clone());
        let Some(path) = kind.map(|k| info_block(&k)) else {
            return f.param;
        };
        if !self.act_blocks.contains_key(&path) {
            return f.param;
        }
        self.act_one(ship, f, 0, info, Src::Data { path, script: None })
    }

    /// Один код события: кадр на вершину стопки, код, итог — параметр кадра.
    fn act_one(&mut self, ship: ShipId, f: Fire, item: u32, info: u32, src: Src) -> i32 {
        let ev = f.ev;
        let param = f.param;
        self.act_stack.push(ActFrame {
            ev,
            o1: f.o1,
            o2: f.o2,
            ship,
            param,
            item,
            info,
        });
        let speaker = self.event_speaker(ship);
        let speaker = std::mem::replace(&mut self.script_speaker, speaker);
        self.act_run(ship, ev, src, false);
        self.script_speaker = speaker;
        self.act_stack.pop().map_or(param, |f| f.param)
    }

    /// Код привязки орудия `id`: события 1, 2, 10 — только если объект 2 — это орудие; 11, 23 — только если ракета
    /// выпущена этим орудием (объект — ракета с номером орудия).
    fn act_weapon_takes(&self, ev: u8, id: u32) -> bool {
        let Some(f) = self.act_stack.last() else {
            return true;
        };
        match ev {
            ON_WEAPON_SHOT | ON_MISSILE_SHOT | ON_WEAPON_SHOT2 => {
                f.o2 == Value::Dword(REF_ITEM | id)
            }
            ON_MISSILE_SHOT2 | ON_MISSILE_HITTING_OBJECT => [&f.o1, &f.o2]
                .into_iter()
                .any(|o| self.missile_weapon(o) == Some(id)),
            _ => true,
        }
    }

    /// Номер орудия, выпустившего ракету-объект `o`; не ракета — `None`.
    fn missile_weapon(&self, o: &Value) -> Option<u32> {
        let Value::Dword(x) = o else {
            return None;
        };
        if x & REF_MASK != REF_MISSILE {
            return None;
        }
        self.stars
            .values()
            .flat_map(|st| st.missiles.iter())
            .find(|m| m.id == x & !REF_MASK)
            .map(|m| m.weapon)
    }

    fn act_set_item(&mut self, item: u32, info: u32) {
        if let Some(f) = self.act_stack.last_mut() {
            f.item = item;
            f.info = info;
        }
    }

    /// Исполнить код `src` события `ev` кораблю `ship`, если фильтр его берёт. С проверкой `check` — после кода
    /// (взятого фильтром или нет) корпус `ship`: разбит (кроме `OnDeath`) или корабля больше нет — `false`, цепочка
    /// обрывается.
    fn act_run(&mut self, ship: ShipId, ev: u8, src: Src, check: bool) -> bool {
        let code = match &src {
            Src::Script { text, .. } => self.act_code(text),
            Src::Data { path, .. } => self.data_code(path),
        };
        let param = self.act_stack.last().map_or(0, |f| f.param);
        if let Some(code) = code.filter(|c| c.filter.takes(ev, param)) {
            self.act_runs += 1;
            match src {
                Src::Script { script, key, .. } => {
                    self.run_link_code_keyed(script, &code.code, ship, Some(key));
                }
                Src::Data {
                    script: Some(script),
                    ..
                } => self.run_link_code(script, &code.code, ship),
                Src::Data { path, script: None } => {
                    let mut locals = vec![Var {
                        name: "CurShip".into(),
                        value: ship_or_zero(ship),
                    }];
                    if let (_, Some(e)) = self.run_loose(&code.code, &mut locals) {
                        self.script_log.push(format!("код действия {path}: {e}"));
                    }
                }
            }
        }
        if !check {
            return true;
        }
        let Some(s) = self.ships.get(&ship) else {
            return false;
        };
        ev == ON_DEATH
            || s.gear
                .equipment
                .iter()
                .find(|i| i.kind == crate::speed::HULL)
                .is_none_or(|h| h.hp > 0)
    }

    /// Код привязки скрипта номер `script` с `CurShip` = `ship`: на его время скрипт — текущий. После кода прежний
    /// текущий скрипт получает назад свои `CurShip` и `EndState`; прежнего нет (рассылка К) — ничего.
    pub(crate) fn run_link_code(&mut self, script: usize, code: &[Stmt], ship: ShipId) {
        self.run_link_code_keyed(script, code, ship, None);
    }

    /// То же с ключом переменных кода `key`: без него они у каждого запуска свои.
    fn run_link_code_keyed(
        &mut self,
        script: usize,
        code: &[Stmt],
        ship: ShipId,
        key: Option<usize>,
    ) {
        const KEPT: [&str; 2] = ["CurShip", "EndState"];
        let saved: Option<(usize, [Option<Value>; 2])> = self
            .current_script
            .filter(|&k| k < self.ai.scripts.scripts.len())
            .map(|k| {
                let vars = &self.ai.scripts.scripts[k].init_vars;
                let of = |n: &str| vars.iter().find(|v| v.name == n).map(|v| v.value.clone());
                (k, KEPT.map(of))
            });
        self.run_block_keyed(script, code, ship, None, key);
        let Some((k, values)) = saved else {
            return;
        };
        let Some(rec) = self.ai.scripts.scripts.get_mut(k) else {
            return;
        };
        for (n, v) in KEPT.iter().zip(values) {
            if let Some(v) = v
                && let Some(slot) = rec.init_vars.iter_mut().find(|x| x.name == *n)
            {
                slot.value = v;
            }
        }
    }

    pub(crate) fn wear_event(&mut self, ship: ShipId, ev: u8, item: u32, x: f64) -> f64 {
        if !self.ai.scripts_on || !self.act_codes_exist() {
            return x;
        }
        let y = (x * 1000.0)
            .round_ties_even()
            .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
        let r = self.ship_event(ship, ev, Value::Dword(REF_ITEM | item), Value::Dword(0), y);
        if r == y { x } else { f64::from(r) / 1000.0 }
    }

    /// `OnStep` звезды `star` с шагом `step`: корабли с последнего по списку к первому, кроме
    /// разбитых (К), — и те, что в гипере: они в списке своей звезды; затем предметы в космосе звезды с последнего к первому, кроме уничтоженных за сутки `gone`: Д, затем
    /// П, без корабля, объект 1 — звезда (Д убрал предмет из звезды — П не зовётся). Стазис (чит) — только игрок, без
    /// предметов.
    pub(crate) fn act_step(&mut self, star: StarId, step: i32, gone: &[u32]) {
        if !self.ai.scripts_on || !self.act_codes_exist() {
            return;
        }
        let stasis = self.cheat_stasis();
        let mut ids: Vec<(u32, ShipId)> = self
            .ships
            .in_star(star)
            .filter(|s| !stasis || self.is_player_ship(s))
            .map(|s| (s.list_pos, s.id))
            .collect();
        ids.sort();
        for (_, id) in ids.into_iter().rev() {
            let broken = self.ships.get(&id).is_none_or(|s| {
                s.gear
                    .equipment
                    .iter()
                    .find(|i| i.kind == crate::speed::HULL)
                    .is_some_and(|h| h.hp <= 0)
            });
            if !broken {
                self.ship_event(id, ON_STEP, Value::Dword(0), Value::Dword(0), step);
            }
        }
        if stasis {
            return;
        }
        let items: Vec<(u32, u8, String)> = self.stars.get(&star).map_or(Vec::new(), |st| {
            st.items
                .iter()
                .filter(|i| !gone.contains(&i.id))
                .map(|i| (i.id, i.kind, i.config_name.clone()))
                .collect()
        });
        let here = |w: &World, id: u32| {
            w.stars
                .get(&star)
                .is_some_and(|st| st.items.iter().any(|i| i.id == id))
        };
        for (id, kind, name) in items.into_iter().rev() {
            if !here(self, id) || !self.item_has_act(kind, &name, id) {
                continue;
            }
            let f = Fire::new(
                ON_STEP,
                Value::Dword(REF_STAR | star),
                Value::Dword(0),
                step,
            );
            let r = self.data_event((kind, &name, id), 0, f.clone());
            if here(self, id) {
                self.link_event(id, 0, Fire { param: r, ..f });
            }
        }
    }

    /// Есть ли в звезде `star` хоть один код, которому `OnStep` может прийти: у кораблей звезды (копии боя — `work`) или у
    /// предметов в космосе.
    pub(crate) fn act_step_wanted(
        &self,
        star: StarId,
        work: &BTreeMap<ShipId, Ship>,
        step: i32,
    ) -> bool {
        // Тот же первый фильтр, что и в act_step. В мире без обработчиков
        // не нужны одиннадцать обходов всех кораблей на каждую звезду.
        if !self.act_ready() {
            return false;
        }
        let ships = self
            .ships
            .in_star(star)
            .any(|s| self.act_takes(work.get(&s.id).unwrap_or(s), ON_STEP, step));
        ships
            || self.stars.get(&star).is_some_and(|st| {
                st.items
                    .iter()
                    .any(|i| self.item_takes(i.kind, &i.config_name, i.id, ON_STEP, step))
            })
    }
}

/// Текст аргумента.
fn text_of(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Empty => String::new(),
        v => v.as_i64().to_string(),
    }
}

impl Host<'_> {
    /// Функции кодов действий и привязок; `None` — не отсюда.
    pub(super) fn act_api(&mut self, name: &str, a: &[Value]) -> Option<Result<Value, String>> {
        let top = self.w.act_stack.last().cloned();
        Some(Ok(match name {
            "ScriptItemActionType" => {
                // Итог — без знака.
                let Some(f) = top else {
                    return Some(Ok(Value::Dword(0)));
                };
                Value::Dword(match a {
                    [] => u32::from(f.ev),
                    [n] => u32::from(n.as_i64() == i64::from(f.ev)),
                    [n, p, ..] => {
                        u32::from(n.as_i64() == i64::from(f.ev) && p.as_i64() == i64::from(f.param))
                    }
                })
            }
            "ScriptItemActObject1" => top.map_or(Value::Dword(0), |f| f.o1),
            "ScriptItemActObject2" => top.map_or(Value::Dword(0), |f| f.o2),
            "ScriptItemActShip" => top.map_or(Value::Dword(0), |f| ship_or_zero(f.ship)),
            "CreateActCodeEvent" => return Some(self.create_act_event(name, a)),
            "ScriptItemActParam" => {
                let Some(f) = self.w.act_stack.last_mut() else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = f.param;
                if let Some(v) = a.first() {
                    f.param = v.as_i64() as i32;
                }
                // У покупки параметр — ссылка на получателя. Скрипт проверяет
                // IsPlayer и переносит покупку из трюма либо со склада.
                if f.ev == ON_PLAYER_BUY_EQ {
                    Value::Dword(old as u32)
                } else {
                    Value::Int(old)
                }
            }
            "CurItem" => match top {
                Some(f) if f.item != 0 => Value::Dword(REF_ITEM | f.item),
                Some(_) => Value::Dword(0),
                None => self
                    .w
                    .item_in_use
                    .map_or(Value::Dword(0), |id| Value::Dword(REF_ITEM | id)),
            },
            "CurInfo" => match top {
                Some(f) if f.info != 0 => Value::Dword(f.info),
                _ => Value::Dword(0),
            },

            "ItemOnActCode" => return Some(self.link_text(name, a, true)),
            "ItemOnUseCode" => return Some(self.link_text(name, a, false)),
            "ScriptItemData" => return Some(self.link_data(name, a, false)),
            "ScriptItemTextData" => return Some(self.link_data(name, a, true)),
            "ScriptItemToItem" => match a.first() {
                Some(Value::Dword(x)) if x & REF_MASK == REF_ITEM => Value::Dword(*x),
                Some(v) => self
                    .link_of(v)
                    .map(|(s, k)| self.w.ai.scripts.scripts[s].items[k].id)
                    .filter(|id| *id != 0)
                    .map_or(Value::Dword(0), |id| Value::Dword(REF_ITEM | id)),
                None => return Some(Err(format!("Error.Script {name}: мало аргументов"))),
            },
            _ => return None,
        }))
    }

    /// `CreateActCodeEvent(вид, кому, …)`: кому — корабль (рассылка К), предмет (П, затем Д,
    /// каждая с исходного параметра) или строка-вид сведений (С первых таких сведений корабля); иное — 0.
    fn create_act_event(&mut self, name: &str, a: &[Value]) -> Result<Value, String> {
        if a.len() < 2 {
            return Err(format!("Error.Script {name}: мало аргументов"));
        }
        // Номер вне 0…61 — ни один фильтр его не берёт.
        let ev = u8::try_from(a[0].as_i64()).unwrap_or(u8::MAX);
        let arg = |i: usize| a.get(i).cloned().unwrap_or(Value::Dword(0));
        let num = |i: usize| a.get(i).map_or(0, |v| v.as_i64() as i32);
        Ok(Value::Int(match &a[1] {
            v @ Value::Dword(_) if Self::obj(v, REF_SHIP).is_some() => {
                let ship = Self::obj(v, REF_SHIP).unwrap_or(0);
                self.w.ship_event(ship, ev, arg(2), arg(3), num(4))
            }
            v @ Value::Dword(_) if Self::obj(v, REF_ITEM).is_some() => {
                let id = Self::obj(v, REF_ITEM).unwrap_or(0);
                let ship = Self::obj(&arg(2), REF_SHIP).unwrap_or(0);
                let f = Fire::new(ev, arg(3), arg(4), num(5));
                let link = self.w.link_act_code(id).is_some();
                let linked = self.w.link_event(id, ship, f.clone());
                let (kind, nm) = self.w.item_meta(id).unwrap_or_default();
                match data_block(kind, &nm) {
                    Some(_) => {
                        let has = self.w.data_path(kind, &nm).is_some();
                        if !link && !has {
                            0
                        } else {
                            self.w.data_event((kind, &nm, id), ship, f)
                        }
                    }
                    None if link => linked,
                    None => 0,
                }
            }
            Value::Str(kind) => {
                let ship = Self::obj(&arg(2), REF_SHIP)
                    .filter(|s| self.w.ships.contains_key(s))
                    .ok_or_else(|| format!("Error.Script {name}: нет корабля"))?;
                let info = self.w.ships[&ship]
                    .ai
                    .infos
                    .iter()
                    .find(|i| !i.deleted && i.kind == *kind)
                    .map(|i| i.id);
                match info {
                    Some(id) => self
                        .w
                        .info_event(ship, id, Fire::new(ev, arg(3), arg(4), num(5))),
                    None => 0,
                }
            }
            _ => 0,
        }))
    }

    /// Привязка по аргументу: предмет (его привязка в любом скрипте) или ссылка на привязку текущего скрипта:
    /// (скрипт, номер записи).
    fn link_of(&self, v: &Value) -> Option<(usize, usize)> {
        match v {
            Value::Dword(x) if x & REF_MASK == REF_ITEM => {
                let id = x & !REF_MASK;
                if id == 0 {
                    return None;
                }
                self.w
                    .ai
                    .scripts
                    .scripts
                    .iter()
                    .enumerate()
                    .find_map(|(s, r)| r.items.iter().position(|l| l.id == id).map(|k| (s, k)))
            }
            Value::Dword(x) if x & REF_MASK == super::tutorial::REF_SITEM => {
                let k = (x & !REF_MASK) as usize;
                self.rec()
                    .filter(|r| k < r.items.len())
                    .map(|_| (self.script, k))
            }
            _ => None,
        }
    }

    /// `ItemOnActCode(п[, код[, события[, шаги]]])` и `ItemOnUseCode(п[, код])`: итог — прежний текст; с
    /// аргументом — новый (у кода действия с `события` — `[события|шаги]код`). Без привязки — пусто, запись не делается.
    fn link_text(&mut self, name: &str, a: &[Value], act: bool) -> Result<Value, String> {
        let v = a
            .first()
            .ok_or_else(|| format!("Error.Script {name}: мало аргументов"))?;
        let Some((s, k)) = self.link_of(v) else {
            return Ok(Value::Str(String::new()));
        };
        let new = a.get(1).map(|c| {
            let code = text_of(c);
            match (act, a.get(2)) {
                (true, Some(ev)) => {
                    let st = a.get(3).map(text_of).unwrap_or_default();
                    format!("[{}|{st}]{code}", text_of(ev))
                }
                _ => code,
            }
        });
        let l = &mut self.w.ai.scripts.scripts[s].items[k];
        let slot = if act {
            &mut l.action_text
        } else {
            &mut l.use_text
        };
        let old = slot.clone();
        if let Some(t) = new {
            *slot = t;
        }
        Ok(Value::Str(old))
    }

    /// `ScriptItemData(п, n[, знач])` и `ScriptItemTextData(п, n[, знач])`: `n` = 1…3, иное — исключение; итог
    /// — прежнее, с аргументом — запись. Без привязки — пусто.
    fn link_data(&mut self, name: &str, a: &[Value], text: bool) -> Result<Value, String> {
        if a.len() < 2 {
            return Err(format!("Error.Script {name}: мало аргументов"));
        }
        let n = a[1].as_i64();
        if !(1..=3).contains(&n) {
            return Err(format!("Error.Script {name}: номер {n} вне 1…3"));
        }
        let Some((s, k)) = self.link_of(&a[0]) else {
            return Ok(if text {
                Value::Str(String::new())
            } else {
                Value::Int(0)
            });
        };
        let i = (n - 1) as usize;
        let l = &mut self.w.ai.scripts.scripts[s].items[k];
        Ok(if text {
            let old = l.strs[i].clone();
            if let Some(v) = a.get(2) {
                l.strs[i] = text_of(v);
            }
            Value::Str(old)
        } else {
            let old = l.nums[i];
            if let Some(v) = a.get(2) {
                l.nums[i] = v.as_i64() as i32;
            }
            Value::Int(old)
        })
    }
}
