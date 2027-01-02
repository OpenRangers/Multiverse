//! Данные магазина и покупок:
//! таблицы установки из `Lang.dat`, таблицы из текста спецификации (квоты рас и
//! базовые слоты корпусов) и технологический уровень галактики. Поведения мира здесь нет — только данные и функции
//! над ними для будущих наборов предложений и покупки.

use crate::model::*;
use crate::stock_guns::StockGuns;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Серия корпусов — блок `HullType.<число>` из `Lang.dat`. Номер серии в записи корпуса — место в списке
/// [`ShopTables::hull_series`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HullSeries {
    /// Число в имени блока.
    pub number: u32,
    /// Исходное имя блока для серий с нечисловым ключом.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// `CRC32` имени блока в UTF-16LE — контрольная сумма серии корпуса.
    pub crc: u32,
    /// `Race` как в `Lang.dat`: `Maloc`, `Peleng`, `People`, `Fei`, `Gaal`, `Pirate`, `Any`.
    #[serde(default)]
    pub races: Vec<String>,
    /// `ShipType`: `Ranger`, `Warrior`, `Pirate`, `Transport`, `Liner`, `Diplomat`.
    #[serde(default)]
    pub ship_types: Vec<String>,
    #[serde(default)]
    pub year: i32,
    /// Вес вероятности (`Probability`).
    #[serde(default)]
    pub probability: i32,
    /// Бонусы слотов: радар, сканер, дроид, захват, защита (`Radar`, `Scaner`, `Droid`, `Hook`, `Def`).
    #[serde(default)]
    pub slots: [i32; 5],
    #[serde(default)]
    pub weapon: i32,
    #[serde(default)]
    pub artefact: i32,
    #[serde(default)]
    pub forsage: i32,
    #[serde(default)]
    pub size: i32,
    #[serde(default)]
    pub cost: i32,
    #[serde(default)]
    pub fragility: i32,
}

/// Особый модуль планет: блок `MicroModuls.<число>` с `Special` и `OnPlanets` не 0.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanetModule {
    /// Номер шаблона в сейве (с 1) и `CRC32` имени — как в ссылке `module`.
    pub index: i32,
    pub hash: u32,
    /// `Equipments` (`W01` — орудие 1, …), `Owner` (пусто — производители по умолчанию).
    #[serde(default)]
    pub equipments: Vec<String>,
    #[serde(default)]
    pub owners: Vec<String>,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub size: i32,
    #[serde(default)]
    pub cost: i32,
}

/// Блок `MicroModuls.<число>` для выбора обычного микромодуля. Список [`ShopTables::modules`] — все
/// блоки по возрастанию числа в имени: номер шаблона в сейве — место в списке плюс 1.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MicroModule {
    pub hash: u32,
    /// `Name` модуля.
    #[serde(default)]
    pub name: String,
    /// Описание модуля (`MicroModuls.N.Text`, `<Text>` центра рейнджеров).
    #[serde(default)]
    pub text: String,
    /// `Special` не 0: модуль только особый — в случайный подбор обычного не идёт, но вживить его обычным можно.
    #[serde(default)]
    pub special: bool,
    /// BlockImp запрещает улучшение, только когда модуль стоит как особый.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub block_imp: bool,
    /// Есть бонус акрина (`bonExtraAkrinEff`, `bonExtraAkrinPenalty`): обычным ставится только на предмет с особым
    /// модулем. В `Lang.dat` такой блок один, и он особый.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub akrin: bool,
    /// `Priority` (в `Lang.dat` нет — 100).
    pub priority: i32,
    #[serde(default)]
    pub equipments: Vec<String>,
    /// `Owner`: `Maloc`, `Peleng`, `People`, `Fei`, `Gaal`, `PirateClan`; пусто или `Any` — любой производитель.
    #[serde(default)]
    pub owners: Vec<String>,
    /// `Size`, `Cost` — проценты (в `Lang.dat` нет — 100).
    pub size: i32,
    pub cost: i32,
    /// `CustomTag` и `KindGraph` — номер картинки
    /// особого корпуса `Ship.Akrin.<n>`.
    #[serde(default)]
    pub custom_tag: String,
    #[serde(default)]
    pub kind_graph: i32,
    /// `Ruins` — виды станций, у которых модуль бывает особым; сборка пирата на базе
    /// `CB` берёт особый корпус только с модулем своего вида.
    #[serde(default)]
    pub ruins: Vec<String>,
    /// `TextReplace` — текст особого модуля вместо строк предмета; у орудия по нему же — имя модуля вместо названия, а без него — строка «Модификация:» в выдаче поиска.
    #[serde(default)]
    pub text_replace: String,
    /// `RacialRestriction` не 0 — расовое ограничение шаблона.
    #[serde(default)]
    pub racial: bool,
    /// `Fragility` — множитель хрупкости предмета в процентах; 0 — нет в данных
    /// (как 100).
    #[serde(default)]
    pub fragility: i32,
    /// Энергия, ракеты, осколки. Нет поля — общий процент.
    #[serde(default)]
    pub fragility_by_class: [Option<i32>; 3],
}

/// Имена рас 0…4 в списке `Owner` модуля.
const OWNER_NAMES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];

/// Серии доминаторов 0…2 в списке `Owner` модуля.
const SERIES_NAMES: [&str; 3] = ["Blazer", "Keller", "Terron"];

/// Что проверка «модуль подходит» читает в предмете, кроме вида: изготовитель,
/// корпус «пиратской постройки», серия доминаторов, своя фракция, особый модуль и его запрет обычного.
#[derive(Clone, Copy, Debug, Default)]
pub struct ModuleItem<'a> {
    pub maker: u8,
    pub pirate_built: bool,
    pub series: u8,
    pub faction: &'a str,
    /// У предмета есть особый модуль — модулю с бонусом акрина без него не место.
    pub special: bool,
    /// Особый модуль предмета занимает и место обычного (`BlockMM`, [`World::blocks_module`]): обычный не подходит.
    pub taken: bool,
}

impl ModuleItem<'_> {
    /// Предмет магазина изготовителя `maker`: своей фракции нет.
    pub fn made_by(maker: u8) -> Self {
        Self {
            maker,
            ..Self::default()
        }
    }
}

impl<'a> From<&'a GearItem> for ModuleItem<'a> {
    fn from(it: &'a GearItem) -> Self {
        Self {
            maker: it.owner,
            pirate_built: it.kind == crate::speed::HULL && it.pirate_built,
            series: it.dom_series,
            faction: &it.faction,
            special: it.special.is_some(),
            // Запрет `BlockMM` — в `Lang.dat`, предмет о нём не знает: полная проверка — [`World::module_fitter`].
            taken: false,
        }
    }
}

impl MicroModule {
    /// `Owner` пуст или `Any`.
    fn any_owner(&self) -> bool {
        self.owners.is_empty() || self.names("Any")
    }

    fn names(&self, name: &str) -> bool {
        self.owners.iter().any(|t| t == name)
    }

    /// Разрешённые серии доминаторов: названные в `Owner`; ни одной — все три.
    fn series(&self) -> [bool; 3] {
        let named = SERIES_NAMES.map(|n| self.names(n));
        if self.any_owner() || named == [false; 3] {
            [true; 3]
        } else {
            named
        }
    }

    /// Своя фракция названа в `Owner`: фракции — все имена списка, кроме рас, пиратов, «без расы», доминаторов и серий.
    fn names_faction(&self, faction: &str) -> bool {
        !faction.is_empty()
            && !self.any_owner()
            && self.names(faction)
            && !OWNER_NAMES.contains(&faction)
            && !SERIES_NAMES.contains(&faction)
            && !["PirateClan", "None", "Kling", "NonKling"].contains(&faction)
    }

    /// Изготовитель (владелец) `owner` разрешён списком `Owner`. Пустой список или `Any` — расы 0…4 и пираты (7), у
    /// обычного модуля ещё доминаторы (5). Иначе — расы и пираты по имени, `None` — 6; доминаторы у обычного модуля —
    /// если нет `NonKling`, у особого — по `Kling` или имени серии.
    pub fn owner_fits(&self, owner: u8) -> bool {
        let any = self.any_owner();
        match owner {
            0..=4 => any || self.names(OWNER_NAMES[usize::from(owner)]),
            5 if self.special => {
                !any && (self.names("Kling") || SERIES_NAMES.iter().any(|n| self.names(n)))
            }
            5 => any || !self.names("NonKling"),
            6 => !any && self.names("None"),
            7 => any || self.names("PirateClan"),
            _ => false,
        }
    }

    /// Фильтр опоры общего выбора: шаблон с расовым ограничением годен, только если владелец опоры
    /// `owner` в его списке; без ограничения — всегда.
    pub fn base_fits(&self, owner: u8) -> bool {
        !self.racial || self.owner_fits(owner)
    }

    /// Вид предмета (любое из имён `tokens`) есть в `Equipments`; пусто или `Any` — любой.
    fn kind_fits(&self, tokens: &[&str]) -> bool {
        self.equipments.is_empty()
            || self
                .equipments
                .iter()
                .any(|e| e == "Any" || tokens.contains(&e.as_str()))
    }

    /// Изготовитель, серия и своя фракция предмета подходят `Owner` модуля:
    /// 1. фракция предмета названа — подходит; 2. не названа — изготовителю 6 нет, изготовителю 5 нет, если разрешены не
    ///    все серии; 3. изготовитель в списке (корпусу «пиратской постройки» хватает пиратов); 4. у доминатора — ещё серия.
    fn made_fits(&self, it: &ModuleItem) -> bool {
        if self.names_faction(it.faction) {
            return true;
        }
        let series = self.series();
        if !it.faction.is_empty() && (it.maker == 6 || it.maker == 5 && series != [true; 3]) {
            return false;
        }
        (self.owner_fits(it.maker) || it.pirate_built && self.owner_fits(7))
            && (it.maker != 5 || series.get(usize::from(it.series)).copied().unwrap_or(false))
    }

    /// Модуль ставится обычным микромодулем на свежий предмет: вид предмета и его
    /// изготовитель подходят, особый модуль предмета его не запрещает, а модулю с бонусом акрина — есть. «Только особый»
    /// (`Special`) не смотрится: такие отсеивает подбор случайного модуля и
    /// проверка «игроку модуль нужен».
    pub fn fits_item(&self, tokens: &[&str], it: &ModuleItem) -> bool {
        !it.taken && (!self.akrin || it.special) && self.kind_fits(tokens) && self.made_fits(it)
    }

    /// Только вид и изготовитель предмета: занятое место, бонусы акрина и «только
    /// особый» не смотрятся.
    pub(crate) fn suits_item(&self, tokens: &[&str], it: &ModuleItem) -> bool {
        self.kind_fits(tokens) && self.made_fits(it)
    }

    /// [`MicroModule::fits_item`] предмета магазина: без своей фракции.
    pub fn fits(&self, tokens: &[&str], owner: u8) -> bool {
        self.fits_item(tokens, &ModuleItem::made_by(owner))
    }

    /// Особый модуль подходит предмету — одна проверка для планеты,
    /// станции, главной пиратской планеты и скриптов.
    pub fn fits_special_item(&self, tokens: &[&str], it: &ModuleItem) -> bool {
        self.special && self.kind_fits(tokens) && self.made_fits(it)
    }

    /// [`MicroModule::fits_special_item`] предмета магазина: без своей фракции.
    pub fn fits_special(&self, tokens: &[&str], maker: u8, pirate_built: bool) -> bool {
        self.fits_special_item(
            tokens,
            &ModuleItem {
                pirate_built,
                ..ModuleItem::made_by(maker)
            },
        )
    }
}

impl World {
    /// Подходит ли корабль `s` под расовое ограничение особого модуля предмета `it`; шаблон без ограничения — да. Не подходит — в сумму корабля не
    /// идёт ни один бонус предмета, а его синергия в оценке NPC — 0.
    pub(crate) fn module_suits(&self, s: &Ship, it: &GearItem) -> bool {
        use crate::ai::view::LABEL_DOMINATOR;
        const DRONE: u8 = 5;
        let Some(m) = it
            .special
            .as_ref()
            .and_then(|r| self.rules.shop.module_by(r))
            .filter(|m| m.racial)
        else {
            return true;
        };
        // Списки читаются как у особого модуля: доминаторы — только названные.
        let listed = |owner: u8| match owner {
            5 => !m.any_owner() && (m.names("Kling") || SERIES_NAMES.iter().any(|n| m.names(n))),
            6 => !m.any_owner() && m.names("None"),
            o => m.owner_fits(o),
        };
        let series = m.series();
        let dominator = s.look.label == LABEL_DOMINATOR;
        let drone = s.look.label == DRONE;
        // 1. Фракция скрипта.
        if let Some(text) = self.script_state_text(s.id) {
            if m.names_faction(text) {
                return true;
            }
            if !text.starts_with("SubFaction") || dominator && series != [true; 3] || drone {
                return false;
            }
        }
        // 2. Доминатор своей серии.
        if dominator {
            let own = s.look.dominator.map_or(0, |d| usize::from(d.1));
            return listed(5) && series.get(own).copied().unwrap_or(false);
        }
        // 3. Раса пилота или пиратский клан; 4. рас в списке нет, а сам владелец есть; 5. дрон — `None`.
        let owner = u8::try_from(s.owner).unwrap_or(6);
        let pilot = u8::try_from(s.race).is_ok_and(|r| r < 5 && listed(r));
        (!drone && (pilot || owner == 7 && listed(7)))
            || !(0..5).any(listed) && listed(owner)
            || drone && listed(6)
    }
}

/// Где предлагают предмет: от места зависит список особых модулей.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialPlace<'a> {
    /// Планета — модули с `OnPlanets`.
    Planet,
    /// Главная пиратская планета — модули станций `PB` и `CB`; `OnPlanets` не нужен.
    MainPirate,
    /// Станция — модули с её видом (у станции мода — с её именем) в `Ruins`.
    Station(&'a str),
}

/// Предмет, которому ищут особый модуль.
#[derive(Clone, Copy, Debug)]
pub struct SpecialFor<'a> {
    pub place: SpecialPlace<'a>,
    /// Имена предмета в `Equipments`: вид оборудования, а у орудия — номер или имя описания и классы урона.
    pub tokens: &'a [&'a str],
    pub maker: u8,
    /// Корпус пиратской постройки.
    pub pirate_built: bool,
    /// Изобретение 7 планеты (у станции — опорной): потолок приоритета `Round(изобр · 100 / 8)`.
    pub inv7: i32,
}

impl ShopTables {
    /// Кандидаты особого модуля предмета по порядку списка: места в [`ShopTables::modules`].
    pub fn specials(&self, item: &SpecialFor) -> Vec<usize> {
        let cap = (f64::from(item.inv7) * 100.0 / 8.0).round_ties_even() as i32;
        let offered = |i: usize, m: &MicroModule| {
            let ruins = |tag: &str| m.ruins.iter().any(|r| r == tag);
            match item.place {
                SpecialPlace::Planet => self.planet_modules.iter().any(|p| p.index == i as i32 + 1),
                SpecialPlace::MainPirate => ruins("PB") || ruins("CB") || ruins("Any"),
                SpecialPlace::Station(tag) => ruins(tag) || ruins("Any"),
            }
        };
        self.modules
            .iter()
            .enumerate()
            .filter(|(i, m)| {
                m.priority <= cap
                    && m.fits_special(item.tokens, item.maker, item.pirate_built)
                    && offered(*i, m)
            })
            .map(|(i, _)| i)
            .collect()
    }
}

/// Имена орудия для `Equipments` модуля: своё имя и каждый класс урона из меток `marks`.
pub(crate) fn gun_tokens(name: String, marks: u32) -> Vec<String> {
    let classes = ["WEnergy", "WSplinter", "WMissile"];
    let own = (0..).zip(classes).filter(|(bit, _)| marks >> bit & 1 != 0);
    std::iter::once(name)
        .chain(own.map(|(_, class)| class.to_string()))
        .collect()
}

/// Общий выбор микромодуля по зерну: тяги `I[0, n−1]`
/// на копии зерна до первого модуля с приоритетом в `[lo, hi]` — его место в списке. Без фильтра опоры — см.
/// [`pick_module_by`].
pub fn pick_module(modules: &[MicroModule], seed: u32, lo: i32, hi: i32) -> Option<usize> {
    pick_module_by(modules, seed, lo, hi, |_| true)
}

/// Тот же выбор с фильтром опоры `ok`: не прошедшие фильтр пропускаются, как особые.
pub fn pick_module_by(
    modules: &[MicroModule],
    seed: u32,
    lo: i32,
    hi: i32,
    ok: impl Fn(&MicroModule) -> bool,
) -> Option<usize> {
    pick_module_by_with(&Default::default(), modules, seed, lo, hi, ok)
}

pub fn pick_module_by_with(
    cfg: &crate::balance::Stock,
    modules: &[MicroModule],
    seed: u32,
    lo: i32,
    hi: i32,
    ok: impl Fn(&MicroModule) -> bool,
) -> Option<usize> {
    pick(cfg, modules, seed, (lo, hi), cfg.pick_attempts, ok, |_| {
        true
    })
}

/// Вариант «под предмет»: `fits` — ставится ли на предмет модуль с этим местом
/// в таблице ([`World::module_fitter`]). Непригодный — не
/// пропуск: такая попытка доходит до проверок запасного и окна. Без запасного перебор идёт до 2000 попыток, и тогда
/// берётся вытянутый — на предмет он может и не встать.
pub fn pick_module_for_item(
    cfg: &crate::balance::Stock,
    modules: &[MicroModule],
    seed: u32,
    window: (i32, i32),
    ok: impl Fn(&MicroModule) -> bool,
    fits: impl Fn(usize) -> bool,
) -> Option<usize> {
    pick(cfg, modules, seed, window, cfg.pick_item_attempts, ok, fits)
}

/// Перебор общего выбора. Попытка `n` = 1, 2, …: особый или не прошедший фильтр опоры `ok` — сразу следующая (в счёт
/// входит, но до проверок не доходит); приоритет в окне и `fits` — он; `n > pick_attempts` и запасной есть —
/// запасной; `n > last` — сам вытянутый; приоритет выше окна, `fits` и меньше, чем у запасного, — новый запасной; `n`
/// кратно 99 — окно шире на 10 в обе стороны в пределах 0…100, и запасной, попавший под новый потолок, берётся.
fn pick(
    cfg: &crate::balance::Stock,
    modules: &[MicroModule],
    seed: u32,
    (mut lo, mut hi): (i32, i32),
    last: i32,
    ok: impl Fn(&MicroModule) -> bool,
    fits: impl Fn(usize) -> bool,
) -> Option<usize> {
    let passed: Vec<bool> = modules.iter().map(|m| !m.special && ok(m)).collect();
    if !passed.contains(&true) {
        return None;
    }
    let mut rng = crate::ai::rng::ShipRng(seed);
    let mut spare: Option<usize> = None;
    // Предел — страховка от короткого круга генератора.
    for n in 1..=1_000_000 {
        let i = rng.int(0, modules.len() as i32 - 1) as usize;
        if !passed[i] {
            continue;
        }
        let m = &modules[i];
        if (lo..=hi).contains(&m.priority) && fits(i) {
            return Some(i);
        }
        if n > cfg.pick_attempts && spare.is_some() {
            return spare;
        }
        if n > last {
            return Some(i);
        }
        if m.priority > hi && spare.is_none_or(|j| m.priority < modules[j].priority) && fits(i) {
            spare = Some(i);
        }
        if n % cfg.pick_step == 0 {
            lo = (lo - cfg.pick_width).max(0);
            hi = (hi + cfg.pick_width).min(100);
            if let Some(j) = spare.filter(|&j| modules[j].priority <= hi) {
                return Some(j);
            }
        }
    }
    None
}

/// Таблицы установки для магазина: пусто, если слепок их не несёт (снят без папки игры или старой схемой).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShopTables {
    /// Серии корпусов по номеру серии (в эталонной установке — 89).
    #[serde(default)]
    pub hull_series: Vec<HullSeries>,
    #[serde(default)]
    pub planet_modules: Vec<PlanetModule>,
    /// Все блоки `MicroModuls` по порядку номера (в эталонной установке — 274).
    #[serde(default)]
    pub modules: Vec<MicroModule>,
    /// Уровни параметров: `"<блок Items>.<параметр>"` → значения уровней 1…8.
    #[serde(default)]
    pub item_levels: BTreeMap<String, Vec<f64>>,
    /// `Items.<блок>.AverageSize`.
    #[serde(default)]
    pub item_avg_size: BTreeMap<String, f64>,
    #[serde(default)]
    pub ship_names: BTreeMap<String, Vec<String>>,
    #[serde(skip)]
    pub mod_ship_names: BTreeMap<String, Vec<String>>,
    #[serde(skip)]
    pub mod_ruin_names: BTreeMap<String, Vec<String>>,
    /// Вид выстрела и метки обычных орудий.
    #[serde(default, skip_serializing_if = "StockGuns::is_stock")]
    pub guns: StockGuns,
}

/// Квоты набора по расе населения планеты 0…4: корпус, бак, двигатель, радар, сканер, дроид,
/// захват, защита, оружие.
pub const RACE_QUOTA: [[u8; 9]; 5] = [
    [3, 2, 2, 2, 1, 2, 2, 2, 6],
    [4, 2, 2, 2, 1, 2, 2, 2, 5],
    [4, 2, 2, 2, 2, 1, 2, 2, 5],
    [3, 2, 2, 1, 1, 2, 2, 1, 4],
    [3, 2, 2, 2, 2, 1, 2, 2, 4],
];

/// Базовые слоты радара, сканера, дроида, захвата, защиты по типу корпуса 0…5 (рейнджер, воин, пират, торговец,
/// лайнер, дипломат) и владельцу корпуса 0…4; у владельцев 5…7 «есть всё».
pub const BASE_SLOTS: [[[u8; 5]; 5]; 6] = [
    [
        [1, 1, 1, 1, 1],
        [1, 1, 1, 1, 1],
        [1, 1, 1, 1, 1],
        [1, 1, 1, 1, 1],
        [1, 1, 1, 1, 1],
    ],
    [
        [1, 1, 0, 0, 1],
        [1, 1, 0, 1, 1],
        [1, 1, 1, 0, 1],
        [1, 1, 1, 0, 1],
        [1, 1, 1, 1, 1],
    ],
    [
        [1, 1, 0, 1, 1],
        [1, 1, 1, 1, 0],
        [1, 1, 1, 1, 1],
        [1, 1, 1, 1, 0],
        [1, 1, 1, 1, 1],
    ],
    [
        [1, 0, 0, 1, 0],
        [1, 0, 1, 1, 1],
        [1, 0, 1, 1, 0],
        [1, 0, 1, 1, 1],
        [1, 0, 1, 1, 1],
    ],
    [
        [1, 0, 1, 0, 1],
        [1, 0, 1, 0, 1],
        [1, 0, 1, 0, 0],
        [1, 1, 1, 0, 0],
        [1, 1, 0, 0, 0],
    ],
    [
        [1, 1, 1, 1, 1],
        [1, 1, 1, 1, 0],
        [1, 1, 1, 0, 1],
        [1, 1, 1, 0, 1],
        [1, 1, 1, 0, 1],
    ],
];

impl World {
    /// Старые версии пропускали именованные серии модов. Дополняем таблицу
    /// только при точном совпадении всех прежних строк. У импортированного
    /// корпуса номер мог быть уже верным, у купленного в движке — старым.
    /// Их различает контрольная сумма имени, которая сохранялась в обоих случаях.
    pub fn restore_named_series(&mut self, series: Vec<HullSeries>) {
        let old = &self.rules.shop.hull_series;
        if old.is_empty()
            || old.len() >= series.len()
            || !old.iter().eq(series.iter().filter(|s| s.key.is_empty()))
        {
            return;
        }
        let indices: BTreeMap<_, _> = series
            .iter()
            .enumerate()
            .map(|(i, s)| (s.crc, i as i32))
            .collect();
        if indices.len() != series.len() {
            return;
        }
        let mut rebind = |it: &mut GearItem| {
            if let Some((i, crc)) = &mut it.series
                && *crc != 0
                && let Some(&n) = indices.get(crc)
            {
                *i = n;
            }
        };
        self.each_item(&mut rebind);
        self.rules.shop.hull_series = series;
    }

    /// Перевод номеров шаблонов при загрузке сейва: номер верен, только если под
    /// ним шаблон с тем же хэшем имени; иначе — первый шаблон с этим хэшем. Не нашёлся: микромодуля и особого модуля
    /// нет, у дополнительного модуля и предмета-микромодуля — первый шаблон, серии корпуса нет. Корпус вида 9 без
    /// особого модуля — рейнджерский (вид 0). Числа предметов не меняются. Таблицы нет в слепке — её номера прежние.
    /// Копия вида корпуса в облике корабля ([`crate::look::HullLook`]) — за предметом.
    pub(crate) fn restore_templates(&mut self) {
        /// Место хэша: сначала под номером `i`, иначе первое в таблице.
        fn place(table: &[u32], first: &BTreeMap<u32, usize>, i: i32, hash: u32) -> Option<i32> {
            let here = usize::try_from(i).ok().and_then(|i| table.get(i));
            if here == Some(&hash) {
                return Some(i);
            }
            first.get(&hash).map(|&i| i as i32)
        }
        let index = |hashes: Vec<u32>| {
            let mut first = BTreeMap::new();
            for (i, &h) in hashes.iter().enumerate() {
                first.entry(h).or_insert(i);
            }
            (hashes, first)
        };
        let t = &self.rules.shop;
        let (mods, mods_at) = index(t.modules.iter().map(|m| m.hash).collect());
        let (series, series_at) = index(t.hull_series.iter().map(|s| s.crc).collect());
        let find = |r: ModRef| {
            if mods.is_empty() || r.hash == 0 {
                return Some(r);
            }
            let i = place(&mods, &mods_at, r.index.saturating_sub(1), r.hash)?;
            Some(ModRef {
                index: i + 1,
                hash: r.hash,
            })
        };
        let first = mods.first().map(|&hash| ModRef { index: 1, hash });
        self.each_item(&mut |it| {
            it.special = it.special.and_then(find);
            it.mm = it.mm.and_then(find);
            if it.kind == crate::shipcmd::implant::MODULE {
                it.mm = it.mm.or(first);
            }
            for (m, _) in &mut it.extra {
                if let Some(r) = find(*m).or(first) {
                    *m = r;
                }
            }
            if it.kind == crate::speed::HULL {
                it.series = it.series.and_then(|(n, crc)| {
                    if series.is_empty() || crc == 0 {
                        return Some((n, crc));
                    }
                    place(&series, &series_at, n, crc).map(|n| (n, crc))
                });
                if it.hull_kind == 9 && it.special.is_none() {
                    it.hull_kind = 0;
                }
            }
        });
        for s in self
            .ships
            .values_mut()
            .chain(self.garrison.values_mut().flatten())
            .chain(self.drone_records.values_mut())
            .chain(self.bridges.values_mut().map(|b| &mut b.station))
        {
            let hull = s
                .gear
                .equipment
                .iter()
                .find(|i| i.kind == crate::speed::HULL);
            if let (Some(h), Some(look)) = (hull, &mut s.look.hull) {
                look.kind = h.hull_kind;
            }
        }
        for m in self.stars.values_mut().flat_map(|s| &mut s.missiles) {
            m.mm = m.mm.and_then(find);
            m.special = m.special.and_then(find);
        }
    }
}

impl ShopTables {
    /// Имена вида предмета для `Equipments` модуля ([`MicroModule::fits`]).
    pub(crate) fn module_tokens(&self, kind: u8) -> Vec<String> {
        const GEAR: [&str; 8] = [
            "Hull",
            "FuelTank",
            "Engine",
            "Radar",
            "Scaner",
            "Droid",
            "Hook",
            "DefGenerator",
        ];
        match kind {
            42..=49 => vec![GEAR[usize::from(kind - 42)].to_string()],
            50..=67 => gun_tokens(format!("W{:02}", kind - 49), self.guns.marks(kind)),
            _ => Vec::new(),
        }
    }

    pub(crate) fn blocks_improvement(&self, it: &crate::model::GearItem) -> bool {
        self.special_blocks_improvement(it.special)
    }

    /// То же по самой ссылке на особый модуль: у предложения предмета ещё нет.
    pub(crate) fn special_blocks_improvement(&self, special: Option<ModRef>) -> bool {
        (special.as_ref())
            .and_then(|m| self.module_by(m))
            .is_some_and(|m| m.block_imp)
    }

    /// Микромодуль по ссылке предмета: по хэшу имени, иначе по номеру (с 1).
    pub fn module_by(&self, r: &ModRef) -> Option<&MicroModule> {
        let here = usize::try_from(r.index.saturating_sub(1))
            .ok()
            .and_then(|i| self.modules.get(i));
        // Обычно номер и хэш согласованы ([`World::restore_templates`]) — без перебора таблицы.
        here.filter(|m| m.hash == r.hash)
            .or_else(|| {
                self.modules
                    .iter()
                    .find(|m| r.hash != 0 && m.hash == r.hash)
            })
            .or(here)
    }
}

/// Вес или цена `x` с процентом `p` серии корпуса или модуля: сначала деление на 100, потом умножение, каждое действие — в `f32`. На половинах это не то же,
/// что точный счёт: 455 и 110 % — 501, 118 и 25 % — 29.
pub(crate) fn percent(x: i64, p: i32) -> f64 {
    let part = (x as f64 / 100.0) as f32;
    f64::from((f64::from(part) * f64::from(p)) as f32)
}

/// Наибольшая цена предмета после процентов.
const TOP_PRICE: i64 = 100_000_000;

/// Вес с процентом модуля, особого или обычного: `Round(max(1, в))`.
pub(crate) fn module_weight(weight: i32, p: i32) -> i32 {
    percent(weight.into(), p).max(1.0).round_ties_even() as i32
}

/// Цена с процентом особого модуля: `⌊Round(max(floor, ц)) / 10⌋ · 10`, не больше 10⁸ (`floor` — 10).
pub(crate) fn special_price(price: i64, p: i32, floor: f64) -> i64 {
    let x = percent(price, p).max(floor).round_ties_even() as i64;
    (x.div_euclid(10) * 10).min(TOP_PRICE)
}

/// Число до процента `p`: `Round(max(1, f32(x · 100 / p)))`, произведение — 32 бита со знаком. Нулевой процент — без изменений.
pub(crate) fn before_percent(x: i32, p: i32) -> i32 {
    if p == 0 {
        return x;
    }
    let n = (f64::from(x.wrapping_mul(100)) / f64::from(p)) as f32;
    n.max(1.0).round_ties_even() as i32
}

/// Цена с процентом обычного микромодуля: `Round(max(1, ц))` без десятков, не больше 10⁸.
pub(crate) fn module_price(price: i64, p: i32) -> i64 {
    (percent(price, p).max(1.0).round_ties_even() as i64).min(TOP_PRICE)
}

/// Базовый слот вида `v` (0 радар, 1 сканер, 2 дроид, 3 захват, 4 защита) у корпуса типа `hull_type` (0…5) и
/// владельца `owner`; особый (9) — 1; типа вне таблицы — `None` (флагман 10 в спецификации не
/// дан).
pub fn base_slot(hull_type: u8, owner: u8, v: usize) -> Option<u8> {
    // Особый корпус (тип 9): все пять слотов есть.
    if hull_type == 9 {
        return Some(1);
    }
    let row = BASE_SLOTS.get(usize::from(hull_type))?;
    if owner >= 5 {
        return Some(1);
    }
    row.get(usize::from(owner))?.get(v).copied()
}

/// Ключи бонусов «слот вида» для 0 радар, 1 сканер, 2 дроид, 3 захват, 4 защита.
const SLOT_KEYS: [&str; 5] = [
    "bonSlotRadar",
    "bonSlotScaner",
    "bonSlotDroid",
    "bonSlotHook",
    "bonSlotDef",
];

/// Серия корпуса по её номеру в таблице.
fn series_of<'a>(tables: &'a ShopTables, hull: &GearItem) -> Option<&'a HullSeries> {
    tables
        .hull_series
        .get(usize::try_from(hull.series?.0).ok()?)
}

/// Число слотов вида `key` у корпуса: базовое `base`, затем по шагу — особый модуль, сумма
/// дополнительных (`Σ бонус · число`), серия, обычный микромодуль и бонус самого корабля `own`; границы `range` — после
/// каждого шага, внутри списка дополнительных модулей их нет.
fn slot_steps(
    w: &World,
    hull: &GearItem,
    key: &str,
    (base, series, own): (i32, i32, i32),
    range: (i32, i32),
) -> i32 {
    let number = crate::speed::bonus_number(key);
    let bonus = |m: &ModRef| w.micro.bonus(m, key, number);
    let special = hull.special.as_ref().map_or(0, bonus);
    let extra = hull.extra.iter().fold(0i32, |sum, (m, n)| {
        sum.saturating_add(bonus(m).saturating_mul(*n))
    });
    let micro = hull.mm.as_ref().map_or(0, bonus);
    [special, extra, series, micro, own]
        .iter()
        .fold(base, |n, add| {
            n.saturating_add(*add).clamp(range.0, range.1)
        })
}

/// Слот вида `v` (0 радар … 4 защита) полным счётом: база по типу и владельцу корпуса и шаги [`slot_steps`] в пределах 0…1; `own` — бонус самого корабля (виды
/// 13…17). Тип корпуса вне таблицы — `None` (слот есть).
pub fn gear_slot(w: &World, hull: &GearItem, own: i32, v: usize) -> Option<bool> {
    let base = i32::from(base_slot(hull.hull_kind, hull.owner, v)?);
    let key = SLOT_KEYS.get(v)?;
    let series = series_of(&w.rules.shop, hull).map_or(0, |s| s.slots[v]);
    Some(slot_steps(w, hull, key, (base, series, own), (0, 1)) >= 1)
}

/// Собственные бонусы корабля «слот вида» 0 радар … 4 защита (виды 13…17 списка бонусов корабля).
pub fn own_slot_bonuses(s: &Ship) -> [i32; 5] {
    std::array::from_fn(|v| {
        s.gear
            .bonuses
            .iter()
            .filter(|b| usize::from(b.0) == 13 + v)
            .map(|b| b.1)
            .sum()
    })
}

/// Слот вида `v` у корабля: `clamp(база + бонус серии, 0, 1)`.
pub fn hull_slot(tables: &ShopTables, hull: &GearItem, v: usize) -> Option<bool> {
    let base = i32::from(base_slot(hull.hull_kind, hull.owner, v)?);
    let bonus = hull
        .series
        .and_then(|(n, _)| usize::try_from(n).ok())
        .and_then(|n| tables.hull_series.get(n))
        .map_or(0, |s| s.slots[v]);
    Some((base + bonus).clamp(0, 1) == 1)
}

/// Базовое число слотов орудий по типу корпуса 0…5 и владельцу корпуса 0…4; у
/// владельцев 5…7 — 4.
const BASE_WEAPON_SLOTS: [[i32; 5]; 6] = [
    [4, 3, 3, 3, 3],
    [5, 4, 4, 4, 3],
    [4, 5, 4, 3, 3],
    [3, 2, 2, 2, 2],
    [4, 4, 4, 3, 3],
    [4, 3, 2, 3, 2],
];

/// База слотов орудий по типу и владельцу корпуса; типы без владельца (доминатор, транклюкатор, станция, особый,
/// флагман) — 5.
fn base_weapon_slots(hull: &GearItem) -> i32 {
    match BASE_WEAPON_SLOTS.get(usize::from(hull.hull_kind)) {
        Some(row) => row.get(usize::from(hull.owner)).copied().unwrap_or(4),
        None => 5,
    }
}

/// Слоты орудий по базе и серии `Weapon`, в пределах 1…5 — для цены корпуса. Число мест корабля —
/// [`gun_slots`].
pub fn weapon_slots(tables: &ShopTables, hull: &GearItem) -> i32 {
    let bonus = series_of(tables, hull).map_or(0, |s| s.weapon);
    (base_weapon_slots(hull) + bonus).clamp(1, 5)
}

/// Число слотов орудий корпуса полным счётом: база, особый, дополнительные модули, серия, микромодуль
/// (`bonSlotWeapon`) и бонус самого корабля `own` (вид 18), после каждого шага — 1…5.
pub fn gun_slots(w: &World, hull: &GearItem, own: i32) -> i32 {
    let series = series_of(&w.rules.shop, hull).map_or(0, |s| s.weapon);
    let base = base_weapon_slots(hull);
    slot_steps(w, hull, "bonSlotWeapon", (base, series, own), (1, 5))
}

/// Базовое число мест артефактов по типу корпуса 0…5 и владельцу корпуса 0…4; у владельцев 5…7 и типов без владельца — 4.
const BASE_ARTIFACT_SLOTS: [[i32; 5]; 6] = [
    [2, 2, 3, 4, 3],
    [1, 0, 1, 0, 1],
    [2, 3, 1, 2, 3],
    [0, 1, 0, 0, 0],
    [0, 0, 0, 2, 2],
    [1, 1, 1, 1, 3],
];

/// Число мест артефактов корпуса: база по типу и владельцу плюс бонус серии `Artefact`, в пределах
/// 0…4 (без модулей корпуса и бонусов корабля).
pub fn artifact_slots(tables: &ShopTables, hull: &GearItem) -> i32 {
    let (base, series) = artifact_base(tables, hull);
    (base + series).clamp(0, 4)
}

fn artifact_base(tables: &ShopTables, hull: &GearItem) -> (i32, i32) {
    let base = BASE_ARTIFACT_SLOTS
        .get(usize::from(hull.hull_kind))
        .and_then(|row| row.get(usize::from(hull.owner)))
        .copied()
        .unwrap_or(4);
    let bonus = hull
        .series
        .and_then(|(n, _)| usize::try_from(n).ok())
        .and_then(|n| tables.hull_series.get(n))
        .map_or(0, |s| s.artefact);
    (base, bonus)
}

impl World {
    pub(crate) fn max_art_slots(&self) -> u8 {
        self.artifact_number(("MaxSlots", 4.0)).clamp(4., 32.) as u8
    }

    /// Число мест артефактов корпуса полным счётом: [`slot_steps`] в пределах 0…`MaxSlots`.
    pub(crate) fn hull_art_slots(&self, hull: &GearItem) -> u8 {
        let (base, series) = artifact_base(&self.rules.shop, hull);
        let max = i32::from(self.max_art_slots());
        slot_steps(self, hull, "bonSlotArt", (base, series, 0), (0, max)) as u8
    }
}

/// Базовый слот форсажа по типу корпуса 0…5 и владельцу корпуса 0…4; у владельцев 5…7 — 1.
const BASE_FORSAGE: [[i32; 5]; 6] = [
    [0, 0, 1, 1, 0],
    [0, 1, 1, 1, 1],
    [1, 1, 1, 0, 1],
    [0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0],
    [0, 1, 1, 1, 0],
];

/// У корпуса доминатора строку слотов выбирает вид самого корабля.
/// Из доминаторов базовый слот форсажа есть только у «Клига» (вид 7).
fn base_forsage(hull: &GearItem, dominator: Option<u8>) -> i32 {
    match BASE_FORSAGE.get(usize::from(hull.hull_kind)) {
        Some(row) => row.get(usize::from(hull.owner)).copied().unwrap_or(1),
        None => i32::from(hull.hull_kind == 9 || hull.hull_kind == 6 && dominator == Some(7)),
    }
}

/// Слот форсажа корпуса для оценки покупки: база по типу и владельцу и бонус серии `Forsage`,
/// в пределах 0…1 (без модулей и бонусов корабля); типы без владельца — «особый» (9) 1, прочие 0.
pub fn hull_forsage(tables: &ShopTables, hull: &GearItem) -> i32 {
    let base = base_forsage(hull, None);
    let series = hull
        .series
        .and_then(|(n, _)| usize::try_from(n).ok())
        .and_then(|n| tables.hull_series.get(n))
        .map_or(0, |x| x.forsage);
    (base.clamp(0, 1) + series).clamp(0, 1)
}

/// Есть ли у корабля слот форсажа: база по
/// типу и владельцу корпуса, затем по очереди бонусы «слот форсажа» особого и дополнительных модулей корпуса,
/// серии (`Forsage`), обычного микромодуля корпуса и самого корабля (вид 20) — после каждой прибавки итог
/// держится в пределах 0…1.
pub fn forsage_slot(w: &World, s: &Ship) -> bool {
    let Some(hull) = s
        .gear
        .equipment
        .iter()
        .find(|i| i.kind == crate::speed::HULL)
    else {
        return false;
    };
    let own = s.gear.bonuses.iter().find(|b| b.0 == 20).map_or(0, |b| b.1);
    forsage_with_bonuses(w, hull, own, s.look.dominator.map(|(kind, _)| kind))
}

/// Слот форсажа корпуса `hull` (как [`forsage_slot`]) с бонусом корабля `own` (вид 20); у карточки корпуса — 0.
pub fn hull_has_forsage(w: &World, hull: &GearItem, own: i32) -> bool {
    forsage_with_bonuses(w, hull, own, None)
}

fn forsage_with_bonuses(w: &World, hull: &GearItem, own: i32, dominator: Option<u8>) -> bool {
    let base = base_forsage(hull, dominator);
    let series = series_of(&w.rules.shop, hull).map_or(0, |x| x.forsage);
    slot_steps(w, hull, "bonSlotForsage", (base, series, own), (0, 1)) >= 1
}

/// Технологический уровень галактики `Т`: по планетам владельцев 0…4 и 7 в порядке общего списка
/// планет галактики (`ai.planet_order`; без него — по номеру), уровень планеты — `inventions[7]`. На время повтора
/// порождения группы скрипта — с прибавкой [`World::tech_add`], не выше 8.
pub fn tech_level(w: &World) -> i32 {
    with_add(w, w.galaxy_tech)
}

/// Уровень галактики, каким он станет после пересчёта по планетам ([`World::restore_galaxy_tech`]).
pub(crate) fn fresh_tech_level(w: &World) -> i32 {
    with_add(w, tech_base(w))
}

fn with_add(w: &World, t: i32) -> i32 {
    if w.tech_add > 0 {
        (t + w.tech_add).min(8).max(t)
    } else {
        t
    }
}

impl World {
    /// После чтения сейва, в конце суток галактики (Г7) и при наполнении боя дыры или заказа скрипта
    /// ([`World::arcade_entered`]).
    pub fn restore_galaxy_tech(&mut self) {
        self.galaxy_tech = tech_base(self);
    }
}

/// Уровень `Т` по планетам, без прибавки повтора порождения.
fn tech_base(w: &World) -> i32 {
    let order: Vec<PlanetId> = if w.ai.planet_order.is_empty() {
        w.planets.keys().copied().collect()
    } else {
        w.ai.planet_order.clone()
    };
    let (mut h, mut n, mut below) = (0i32, 0i32, 0i32);
    for p in order.iter().filter_map(|id| w.planets.get(id)) {
        if !matches!(p.owner, 0..=4 | 7) {
            continue;
        }
        let v = i32::from(p.econ.inventions[7]);
        if v > h {
            below = if v == h + 1 { n } else { 0 };
            n = 1;
            h = v;
        } else if v == h {
            n += 1;
        } else if v == h - 1 {
            below += 1;
        }
    }
    if n >= w.rules.balance.stock.tech_full {
        h.max(1)
    } else if n >= w.rules.balance.stock.tech_lower || n + below >= w.rules.balance.stock.tech_full
    {
        (h - 1).max(1)
    } else {
        (h - w.rules.balance.stock.tech_penalty).max(1)
    }
}

/// Код владельца по слову `Race` серии: `Maloc`…`Gaal` — 0…4; `Any` — все (`None`). `Pirate`
/// в спецификации не назван — взят 7.
fn race_code(r: &str) -> Option<Option<u8>> {
    Some(match r.trim() {
        "Maloc" => Some(0),
        "Peleng" => Some(1),
        "People" => Some(2),
        "Fei" => Some(3),
        "Gaal" => Some(4),
        "Pirate" => Some(7),
        "Any" => None,
        _ => return None,
    })
}

/// Код типа корпуса по слову `ShipType`.
fn ship_type_code(t: &str) -> Option<u8> {
    Some(match t.trim() {
        "Ranger" => 0,
        "Warrior" => 1,
        "Pirate" => 2,
        "Transport" => 3,
        "Liner" => 4,
        "Diplomat" => 5,
        _ => return None,
    })
}

impl HullSeries {
    pub(crate) fn lang_key(&self) -> String {
        if self.key.is_empty() {
            self.number.to_string()
        } else {
            self.key.clone()
        }
    }

    /// Серия допускает владельца `o` и тип корпуса `x`.
    pub fn fits(&self, o: u8, x: u8) -> bool {
        let race = self.races.iter().any(|r| match race_code(r) {
            Some(None) => true,
            Some(Some(c)) => c == o,
            None => false,
        });
        race && self.ship_types.iter().any(|t| ship_type_code(t) == Some(x))
    }
}

/// Выбор серии корпуса из генератора галактики: владелец `o`, тип `x`, технологический уровень
/// `tech`, допустимый вес `[wmin, wmax]`. Перестановка из `Ns` тяг `I[0, Ns−1]`, затем проба серий по её порядку: у
/// подходящей по владельцу и типу — `I[0,20]`, при годном годе и весе — `U`, ответ при `U ≤ 1/вес`. Нет ответа — `−1`.
#[cfg_attr(feature = "rngtrace", track_caller)]
pub fn pick_series(
    tables: &ShopTables,
    rng: &mut crate::ai::rng::ShipRng,
    o: u8,
    x: u8,
    tech: i32,
    wmin: i32,
    wmax: i32,
) -> i32 {
    pick_series_with((tables, &Default::default()), rng, o, x, tech, wmin, wmax)
}
#[cfg_attr(feature = "rngtrace", track_caller)]
pub fn pick_series_with(
    input: (&ShopTables, &crate::balance::Market),
    rng: &mut crate::ai::rng::ShipRng,
    o: u8,
    x: u8,
    tech: i32,
    wmin: i32,
    wmax: i32,
) -> i32 {
    #[cfg(feature = "rngtrace")]
    let start = rng.0;
    let r = pick_series_inner(input, rng, o, x, tech, wmin, wmax);
    #[cfg(feature = "rngtrace")]
    crate::ai::rng::trace::push_pick((start, rng.0, o, x, tech, wmin, wmax));
    r
}

#[cfg_attr(feature = "rngtrace", track_caller)]
fn pick_series_inner(
    (tables, cfg): (&ShopTables, &crate::balance::Market),
    rng: &mut crate::ai::rng::ShipRng,
    o: u8,
    x: u8,
    tech: i32,
    wmin: i32,
    wmax: i32,
) -> i32 {
    let n = tables.hull_series.len();
    if n == 0 {
        return -1;
    }
    let mut p: Vec<usize> = (0..n).collect();
    for i in 0..n {
        p[i] = i;
        let j = rng.int(0, n as i32 - 1) as usize;
        if j < i {
            p[i] = p[j];
            p[j] = i;
        }
    }
    let year_cap =
        ((f64::from(tech) - cfg.series_start) / cfg.series_span).clamp(0.0, 1.0) * cfg.series_year;
    for &c in &p {
        let s = &tables.hull_series[c];
        if !s.fits(o, x) {
            continue;
        }
        let y = rng.int(0, cfg.series_spread);
        if f64::from(s.year) <= year_cap + f64::from(y)
            && (wmin..=wmax).contains(&s.probability)
            && rng.unit() <= 1.0 / f64::from(s.probability)
        {
            return c as i32;
        }
    }
    -1
}
