//! Набор предложений планеты кораблю: только тяги.
//!
//! Корабль на планете (рейнджер, торговец, пират) после работы с грузом и ремонта корпуса «покупает снаряжение»: планета
//! выдумывает набор предложений из своего генератора, каждое предложение корпуса — ещё выбор серии из
//! генератора галактики. Здесь только тяги и то, что они выбрали; значения предметов и покупка —
//! в `buy`.
//!
//! На главной пиратской планете правила свои: владелец предложения корпуса — владелец корпуса корабля, особый
//! модуль орудия выбирается всегда, а после пробы улучшения у каждого предложения — ветка «обычный микромодуль».
//!
//! Набор у станции — в `station_shop`; продавец набора — [`Seller`].
//!
//! Необходимый комплект собирает общий код покупки в `buy`.

use super::rng::ShipRng;
use super::view::*;
use crate::custom_weapons::{Access, COALITION, FREE, NODES, PIRATE, Pool, race_access};
use crate::model::*;
use crate::shopdata::{
    MicroModule, ModuleItem, ShopTables, SpecialFor, SpecialPlace, gear_slot, own_slot_bonuses,
    pick_module_by_with, pick_series_with,
};
use crate::speed::{lerp_clamped, round_even};

/// Корпус, первый вид оборудования (бак), орудие в нумерации предложений.
pub const OFFER_HULL: u8 = 42;
pub const OFFER_WEAPON: u8 = 50;
/// Проба улучшения предложения «орудие флагмана»: вместо `I[0,100]` — «подвид 3» без тяг.
pub const UPGRADE_FLAGSHIP: i32 = -3;

/// Пробы улучшения у предложения не было.
pub(super) const NO_UPGRADE: i32 = -1;

/// Блоки `Items` для `AverageSize` видов 43…49.
pub const GEAR_BLOCKS: [&str; 7] = [
    "FuelTanks",
    "Engine",
    "Radar",
    "Scaner",
    "RepairRobot",
    "CargoHook",
    "DefGenerator",
];

/// Имена видов 43…49 в списке `Equipments` микромодуля.
pub const GEAR_TOKENS: [&str; 7] = [
    "FuelTank",
    "Engine",
    "Radar",
    "Scaner",
    "Droid",
    "Hook",
    "DefGenerator",
];

/// Уровни орудий 1…18.
pub const WEAPON_LEVEL: [u8; 18] = [1, 2, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 9, 9, 8, 7, 3, 5];

/// Число кандидатов особого модуля для орудий 1…18 у стокового `Lang.dat`: производитель — раса 0…4 и пират 7. Набор считает кандидатов по списку ([`weapon_special`]); таблица — для слепков без него.
pub const WEAPON_SPECIALS: [[u8; 18]; 2] = [
    [2, 1, 4, 2, 1, 2, 3, 2, 3, 2, 2, 2, 0, 0, 0, 2, 2, 1],
    [2, 3, 2, 3, 2, 2, 1, 2, 2, 2, 1, 2, 0, 0, 0, 3, 3, 3],
];

/// Созвездие, где уровень предмета не ниже `Т`.
pub(super) const TECH_CONSTELLATION: u32 = 20;

/// Предложение набора — временный предмет со значениями, как вытянуты.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    /// Вид: 42 корпус, 43…49 оборудование, 50 орудие.
    pub kind: u8,
    /// Номер орудия 1…18 (у прочих 0).
    pub weapon: u8,
    pub level: i32,
    pub size: i32,
    /// Владелец (производитель) и тип корпуса — у корпуса.
    pub owner: u8,
    pub hull_type: u8,
    /// Модуль корпуса покупателя для переноса до улучшения.
    pub hull_special: Option<ModRef>,
    /// Серия корпуса (−1 — нет).
    pub series: i32,
    /// Проба особого модуля `I[1,100]` и выбранный модуль — место в [`ShopTables::modules`].
    pub special: Option<(i32, Option<i32>)>,
    /// Проба улучшения `I[0,100]`.
    pub upgrade: i32,
    /// Обычный микромодуль главной пиратской планеты: место в списке [`ShopTables::modules`].
    pub mm: Option<usize>,
    /// Номер предмета, который предложение взяло бы из счётчика.
    pub id: u32,
    /// Вид станции 6…13, выдумавшей предложение; 0 — планета.
    pub station: u8,
    /// Состояние предмета, %.
    pub condition: i32,
    /// Корпус «построен пиратами»: планета владельца 7 или станция звезды пиратов без своей фракции.
    pub pirate_built: bool,
}

impl Offer {
    /// Улучшение по пробе: 0 малое, 1 среднее, 2 большое; `None` — нет. Планета — 0…5 и 6…7; станция —
    /// по виду: научная база 0…70, 71…90, 91…100; центр рейнджеров 0…10, 11…20, 21…22; прочие 0…10, 11…20,
    /// 21…23.
    pub fn grade(&self) -> Option<u32> {
        self.grade_with(&Default::default())
    }
    pub(crate) fn grade_with(&self, rules: &crate::balance::Economy) -> Option<u32> {
        let [a, b, c] = rules.upgrade[match self.station {
            0 => 0,
            9 => 1,
            6 => 2,
            _ => 3,
        }];
        match self.upgrade {
            x if x < 0 => None,
            x if x <= a => Some(0),
            x if x <= b => Some(1),
            x if x <= c => Some(2),
            _ => None,
        }
    }
}

/// Генераторы станции в наборе у станции: станция и её состояние генератора, звезда и состояние генератора
/// звезды (выбор опорной планеты).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StationDraws {
    pub ship: ShipId,
    pub rng: u32,
    pub star: StarId,
    pub star_rng: u32,
}

/// Продавец набора: планета, на которой стоит корабль, или станция вида 6…13, к которой он пристыкован.
#[derive(Clone, Copy, Debug)]
pub enum Seller<'a> {
    Planet(&'a Planet),
    Station(&'a Ship),
}

/// Состояния генераторов продавца перед набором: свой (планеты или станции), звезды (у планеты не нужен),
/// галактики (`rng`, по номеру `d[0]`…`d[2]`); у станции — ещё генераторы опорных планет, сдвинутые корпусом вида 13 в прежних наборах того же вызова.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draws {
    pub rng: [u32; 3],
    pub planets: Vec<(PlanetId, u32)>,
}

impl From<[u32; 3]> for Draws {
    fn from(rng: [u32; 3]) -> Self {
        Draws {
            rng,
            planets: Vec::new(),
        }
    }
}

impl std::ops::Index<usize> for Draws {
    type Output = u32;
    fn index(&self, i: usize) -> &u32 {
        &self.rng[i]
    }
}

impl std::ops::IndexMut<usize> for Draws {
    fn index_mut(&mut self, i: usize) -> &mut u32 {
        &mut self.rng[i]
    }
}

impl Seller<'_> {
    /// Генераторы продавца сейчас (с учётом наборов кораблей, решивших раньше).
    pub fn draws(&self, v: &View) -> Draws {
        match self {
            Seller::Planet(p) => [v.planet_rng(p), 0, v.galaxy_rng()].into(),
            Seller::Station(st) => {
                let own = v.ship(st.id).map_or(st.ai.rng, |x| x.ai.rng);
                let star = v.w.stars.get(&st.star).map_or(0, |x| v.star_rng(x));
                [own, star, v.galaxy_rng()].into()
            }
        }
    }

    /// Набор продавца кораблю `s` от генераторов `d` и первого номера предмета.
    pub fn offer_set(&self, v: &View, s: &Ship, d: &Draws, first_id: u32) -> Option<OfferSet> {
        match self {
            Seller::Planet(p) => offer_set_at(v, s, p, d[0], d[2], first_id),
            Seller::Station(st) => super::station_shop::offer_set_at(v, s, st, d, first_id),
        }
    }
}

/// Вызов выбора серии корпуса: владелец, тип, ответ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeriesCall {
    /// Состояние генератора галактики перед выбором.
    pub rng: u32,
    pub owner: u8,
    pub hull_type: u8,
    pub series: i32,
}

/// Набор предложений планеты (или станции) кораблю и новые состояния генераторов.
#[derive(Clone, Debug, PartialEq)]
pub struct OfferSet {
    /// Планета-продавец; у набора станции — 0.
    pub planet: PlanetId,
    pub planet_rng: u32,
    pub galaxy_rng: u32,
    pub offers: Vec<Offer>,
    pub series: Vec<SeriesCall>,
    /// Набор станции: её генератор и генератор звезды после набора.
    pub station: Option<StationDraws>,
    /// Набор станции: генераторы опорных планет после корпусов вида 13, с прежними наборами того же вызова.
    pub ref_planets: Vec<(PlanetId, u32)>,
}

impl OfferSet {
    /// Генераторы продавца после набора — для следующего набора того же вызова.
    pub fn draws(&self) -> Draws {
        match self.station {
            Some(d) => Draws {
                rng: [d.rng, d.star_rng, self.galaxy_rng],
                planets: self.ref_planets.clone(),
            },
            None => [self.planet_rng, 0, self.galaxy_rng].into(),
        }
    }
}

/// `Round` игры: к ближайшему, половина — к чётному.
fn rd(x: f64) -> i32 {
    x.round_ties_even() as i32
}

pub(super) fn can_special(s: &Ship, tech: i32) -> bool {
    if !matches!(s.look.label, LABEL_RANGER | LABEL_PIRATE | LABEL_MILITARY) {
        return false;
    }
    let worn: Vec<&GearItem> = s
        .gear
        .equipment
        .iter()
        .filter(|i| i.installed && i.kind != crate::speed::HULL)
        .collect();
    let specials = worn.iter().filter(|i| i.special.is_some()).count() as f64;
    let r24 = |x: f64| f64::from(x as f32);
    let p = r24(r24(((f64::from(tech) - 1.0) / 7.0).clamp(0.0, 1.0)) * 100.0);
    specials * 100.0 < r24(p * worn.len() as f64)
}

/// Особый модуль предложения главной пиратской планеты: пробы `I[1,100]` нет; кандидаты —
/// особые модули станций (`Ruins` — `PB`, `CB` или `Any`, `OnPlanets` не нужен) с видом предмета в `Equipments`,
/// производителем в `Owner` (пусто или `Any` — расы 0…4 и 7; корпусу «пиратской постройки» годится и `PirateClan`) и
/// приоритетом не выше `Round(L7·100/8)` — [`ShopTables::specials`]. Ответ — место в [`ShopTables::modules`].
pub(super) fn main_pirate_special(
    cfg: &crate::balance::Stock,
    rng: &mut ShipRng,
    tables: &ShopTables,
    tokens: &[&str],
    owner: u8,
    pirate_built: bool,
    inv7: i32,
) -> Option<usize> {
    let cands = tables.specials(&SpecialFor {
        place: SpecialPlace::MainPirate,
        tokens,
        maker: owner,
        pirate_built,
        inv7,
    });
    draw_special(rng, tables, &cands, cfg.priority, cfg.draws)
}

/// Выбор особого модуля из кандидатов: до `tries` тяг `I[0, n − 1]`, первый вытянутый с
/// приоритетом ≥ `max(0, наибольший − width)`. Кандидатов нет — тяг нет.
pub(super) fn draw_special(
    rng: &mut ShipRng,
    tables: &ShopTables,
    cands: &[usize],
    width: i32,
    tries: usize,
) -> Option<usize> {
    let priority = |i: usize| tables.modules[i].priority;
    let top = cands.iter().map(|&i| priority(i)).max()?;
    let min = (top - width).max(0);
    (0..tries)
        .map(|_| cands[rng.int(0, cands.len() as i32 - 1) as usize])
        .find(|&i| priority(i) >= min)
}

/// Особый модуль предложения-орудия `n` изготовителя `maker` — после пробы `I[1, 100]`: счёт кандидатов
/// по живому списку места, у обычных и своих орудий один. Ответ — место в [`ShopTables::modules`].
pub(crate) fn weapon_special(
    w: &World,
    rng: &mut ShipRng,
    place: SpecialPlace,
    n: u8,
    maker: u8,
    inv7: i32,
) -> Option<i32> {
    let tables = &w.rules.shop;
    let row = usize::from(i32::from(maker) == OWNER_PIRATES);
    let k = usize::from(n.checked_sub(1)?);
    let limit = w.rules.balance.economy.variants[row].get(k).copied();
    if tables.modules.is_empty()
        && tables.planet_modules.is_empty()
        && tables.item_levels.is_empty()
    {
        let count = i32::from(limit?);
        return (count > 0).then(|| rng.int(0, count - 1));
    }
    let tokens = w.weapon_tokens(n);
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let mut cands = tables.specials(&SpecialFor {
        place,
        tokens: &tokens,
        maker,
        pirate_built: false,
        inv7,
    });
    if let Some(limit) = limit
        && limit < WEAPON_SPECIALS[row][k]
    {
        cands.truncate(limit.into());
    }
    let cfg = &w.rules.balance.stock;
    let (width, tries) = match place {
        SpecialPlace::Station(_) => (cfg.special_width, cfg.special_tries),
        _ => (cfg.priority, cfg.draws),
    };
    draw_special(rng, tables, &cands, width, tries).map(|i| i as i32)
}

/// Проба особого модуля предмета обычной планеты: `I[1, 100]`, и при удаче — выбор
/// среди особых модулей с `OnPlanets`, как у орудий. У корпусов и оборудования стокового `Lang.dat` таких
/// модулей нет, и после пробы тяг нет; их добавляют моды SRU.
/// Ответ — проба и место модуля в [`ShopTables::modules`].
pub(super) fn planet_special(
    w: &World,
    rng: &mut ShipRng,
    tokens: &[&str],
    maker: u8,
    pirate_built: bool,
    inv7: i32,
) -> (i32, Option<usize>) {
    let roll = rng.int(1, 100);
    if roll > w.akrin() {
        return (roll, None);
    }
    let tables = &w.rules.shop;
    let cands = tables.specials(&SpecialFor {
        place: SpecialPlace::Planet,
        tokens,
        maker,
        pirate_built,
        inv7,
    });
    let cfg = &w.rules.balance.stock;
    let pick = draw_special(rng, tables, &cands, cfg.priority, cfg.draws);
    (roll, pick)
}

/// Две пробы особого модуля корпуса обычной планеты: вторая — только если первая не дала модуля.
/// Второй ответ — модуль с первой пробы: серия тогда не выбирается, как у станций и у главной пиратской планеты.
pub(super) fn planet_hull_module(
    v: &View,
    p: &Planet,
    rng: &mut ShipRng,
    owner: u8,
    pirate_built: bool,
) -> (Option<ModRef>, bool) {
    let inv7 = i32::from(p.econ.inventions[7]);
    let mut probe = || planet_special(v.w, rng, &["Hull"], owner, pirate_built, inv7).1;
    let first = probe();
    let module = first.or_else(probe).map(|m| ModRef {
        index: m as i32 + 1,
        hash: v.w.rules.shop.modules[m].hash,
    });
    (module, first.is_some())
}

pub(super) fn pirate_hull_module(
    v: &View,
    p: &Planet,
    rng: &mut ShipRng,
    owner: u8,
    pirate_built: bool,
) -> (Option<ModRef>, bool) {
    let tables = &v.w.rules.shop;
    let pick = |rng: &mut ShipRng| {
        main_pirate_special(
            &v.w.rules.balance.stock,
            rng,
            tables,
            &["Hull"],
            owner,
            pirate_built,
            i32::from(p.econ.inventions[7]),
        )
    };
    let first = pick(rng);
    let module = first.or_else(|| pick(rng)).map(|m| ModRef {
        index: m as i32 + 1,
        hash: tables.modules[m].hash,
    });
    (module, first.is_some())
}

/// Уровень `I[max(1, M div 2 − 1), M]`, `M` уже с поправкой созвездия 20.
pub(super) fn level(cfg: &crate::balance::Stock, rng: &mut ShipRng, m: i32) -> i32 {
    rng.int((m / cfg.level_divisor - cfg.level_discount).max(1), m)
}

/// Размер `I[rd(В·0,5), rd(В·2,0)]`; у флагмана оба коэффициента ×2.
pub(super) fn size(
    cfg: &crate::balance::Stock,
    rng: &mut ShipRng,
    base: f64,
    flagship: bool,
) -> i32 {
    let k = if flagship { cfg.flagship } else { 1.0 };
    rng.int(rd(base * cfg.gear_min * k), rd(base * cfg.gear_max * k))
}

/// Опорный размер `W` корпуса покупателя: в
/// режимах 0 и 2 — вес корпуса; в режиме 1 — вместимость без бонусов: из веса по очереди сняты проценты размера
/// доп. модулей, обычного микромодуля, особого модуля и серии (`W := Round(W · 100 / процент)` при проценте > 0).
pub(crate) fn hull_basis(t: &ShopTables, mode: u8, hull: &GearItem) -> i32 {
    if mode != 1 {
        return hull.size;
    }
    let module = |r: &ModRef| {
        t.modules
            .iter()
            .find(|m| m.hash == r.hash)
            .or_else(|| {
                usize::try_from(r.index - 1)
                    .ok()
                    .and_then(|i| t.modules.get(i))
            })
            .map_or(0, |m| m.size)
    };
    let mut w = f64::from(hull.size);
    let mut cut = |p: i32| {
        if p > 0 {
            w = (w * 100.0 / f64::from(p)).round_ties_even();
        }
    };
    for (r, _) in &hull.extra {
        cut(module(r));
    }
    if let Some(r) = &hull.mm {
        cut(module(r));
    }
    if let Some(r) = &hull.special {
        cut(module(r));
    }
    if let Some((n, _)) = hull.series {
        cut(usize::try_from(n)
            .ok()
            .and_then(|n| t.hull_series.get(n))
            .map_or(0, |s| s.size));
    }
    w as i32
}

pub(crate) fn hull_bounds_with(
    rules: &crate::balance::Balance,
    mode: u8,
    w: i32,
    x: u8,
    tech: i32,
    station: Option<bool>,
) -> (i32, i32) {
    let cfg = &rules.stock;
    let t = f64::from(tech);
    let mix = |a: f64, b: f64| rd(lerp_clamped(t, cfg.start, a, cfg.end, b));
    let ceil =
        |a: f64| rd(cfg.limit * rules.economy.hull_factor[mix(a, 1.0).clamp(1, 5) as usize - 1]);
    let bk = station == Some(true);
    let floor = if bk { cfg.bank_floor } else { cfg.floor };
    match mode {
        1 => {
            let add = match x {
                3 | 4 => (if bk { cfg.bank_step } else { cfg.planet_step }) * tech,
                5 => cfg.small_step * tech,
                _ => cfg.step * tech,
            };
            (
                (w / cfg.hull_divisor).max(floor),
                mix(cfg.initial, f64::from(w + add)),
            )
        }
        2 => (floor, w.min(ceil(rules.conduct.growth))),
        _ => {
            let add = match x {
                3 | 4 if bk => cfg.bank,
                3 | 4 => cfg.ordinary,
                5 => cfg.small,
                _ => cfg.other,
            };
            let top = if station.is_some() {
                rules.conduct.station
            } else {
                rules.conduct.planet
            };
            ((w / cfg.hull_divisor).max(floor), (w + add).min(ceil(top)))
        }
    }
}

/// Размер корпуса-предложения кораблю NPC у планеты: опорный размер `W` по режиму роста корпусов (у
/// флагмана `W div 2`), границы [`hull_bounds`], тяга `I[мин, макс]`, у флагмана `I[2·мин, 2·макс]`.
pub(super) fn hull_size(
    rng: &mut ShipRng,
    v: &View,
    hull: &GearItem,
    x: u8,
    flagship: bool,
    tech: i32,
) -> i32 {
    let mode = v.w.rule(35).unwrap_or(0);
    let w = hull_basis(&v.w.rules.shop, mode, hull);
    let w = if flagship {
        w / v.w.rules.balance.stock.flagship_hull
    } else {
        w
    };
    let (lo, hi) = hull_bounds_with(&v.w.rules.balance, mode, w, x, tech, None);
    let k = if flagship {
        v.w.rules.balance.stock.flagship_hull
    } else {
        1
    };
    rng.int(k * lo, k * hi)
}

/// Тип корпуса `I[0,5]` с отбраковкой по правительству и владельцу планеты.
pub(super) fn hull_type(cfg: &crate::balance::Stock, rng: &mut ShipRng, p: &Planet) -> u8 {
    let mut x = 0;
    for _ in 0..cfg.hull_draws {
        x = rng.int(0, 5);
        let su = f64::from((f64::from(1 + rng.0 % 1000) / 1000.0) as f32);
        let bad = match p.econ.government {
            0 => x == 1 || x == 5,
            1 => x == 4 || x == 5,
            3 => p.owner != 1 && su < cfg.reject && x == 2,
            4 => p.owner != 1 && x == 2,
            _ => false,
        } || (p.owner == OWNER_PIRATES && x == 1);
        if !bad {
            break;
        }
    }
    x as u8
}

/// Опора общего выбора микромодуля на планете — её владелец.
pub(super) fn planet_base(p: &Planet) -> u8 {
    p.owner.clamp(0, 7) as u8
}

/// Обычный микромодуль предложения главной пиратской планеты: проба `I[0,100]`, при значении
/// больше 50 — до 51 попытки. Попытка `k`: сдвиг генератора планеты, по новому состоянию как по зерну выбирается
/// модуль с приоритетом в `[база + k div 7, min(100, база + 10 + 3k)]`, `база` — по технологическому уровню галактики
/// (3 → 70, 7 → 0), опора — планета владельца `base`; если он ставится на предмет `item` (имена вида и изготовитель),
/// попытки кончаются. Без списка модулей в слепке остаётся одна проба.
pub(crate) fn ordinary_module(
    cfg: &crate::balance::Stock,
    rng: &mut ShipRng,
    tables: &ShopTables,
    tech: i32,
    item: (&[&str], ModuleItem),
    base: u8,
) -> Option<usize> {
    let window = |b: i32, k: i32| {
        (
            b + k / cfg.window_step,
            (b + cfg.window_span + cfg.window_growth * k).min(100),
        )
    };
    module_attempts(cfg, rng, tables, tech, item, |m| m.base_fits(base), window)
}

/// Цикл подбора обычного микромодуля с окном приоритетов `window(база, попытка)`: у главной пиратской
/// планеты — [`ordinary_module`]; `ok` — фильтр опоры. У станции вида 12 — `[p + k div 5, min(100, p + 20 + 4k)]`.
pub(super) fn module_attempts(
    cfg: &crate::balance::Stock,
    rng: &mut ShipRng,
    tables: &ShopTables,
    tech: i32,
    (tokens, item): (&[&str], ModuleItem),
    ok: impl Fn(&MicroModule) -> bool,
    window: impl Fn(i32, i32) -> (i32, i32),
) -> Option<usize> {
    if rng.int(0, 100) <= cfg.module_skip || tables.modules.is_empty() {
        return None;
    }
    let base = round_even(lerp_clamped(
        f64::from(tech),
        3.0,
        cfg.module_base,
        7.0,
        0.0,
    )) as i32;
    for k in 0..=cfg.module_retries {
        let _ = rng.int(0, 1);
        let (lo, hi) = window(base, k);
        if let Some(i) = pick_module_by_with(cfg, &tables.modules, rng.0, lo, hi, &ok)
            && tables.modules[i].fits_item(tokens, &item)
        {
            return Some(i);
        }
    }
    None
}

/// Кандидаты выбора орудия: допущенные — «свободные» 1…12 и при `pirate_ok` пиратские 16…18; из них с
/// уровнем не выше `l7`, а если таких нет — допущенное с ближайшим уровнем.
pub fn weapon_candidates(pirate_ok: bool, l7: i32) -> Vec<u8> {
    weapon_candidates_for(&WEAPON_LEVEL, pirate_ok, false, l7)
}

/// Обычные орудия 1…18 с доступностью для данного набора предложений — без своих орудий модов: так
/// заполняет магазины новая галактика, у неё таблица своих ещё пуста.
pub fn weapon_candidates_for(
    levels: &[u8; 18],
    pirate_ok: bool,
    dominator_ok: bool,
    l7: i32,
) -> Vec<u8> {
    let access = FREE | if pirate_ok { PIRATE } else { 0 } | if dominator_ok { NODES } else { 0 };
    let pool = Pool {
        levels,
        custom: &[],
    };
    pool.candidates(access, 1, l7)
}

/// Доступность орудий планеты владельца `owner` покупателю вида `label`: «свободные» —
/// всем; пиратские — рейнджеру и пирату у пиратов; «за узлы» — доминатору у доминаторов; коалиционные и расовые
/// владельца — видам 1…4 у коалиции.
pub(super) fn planet_access(owner: i32, label: u8) -> Access {
    let mut a = FREE;
    if owner == OWNER_PIRATES && matches!(label, LABEL_RANGER | LABEL_PIRATE) {
        a |= PIRATE;
    }
    if owner == OWNER_DOMINATORS && label == LABEL_DOMINATOR {
        a |= NODES;
    }
    if (0..=4).contains(&owner) && (LABEL_RANGER..=LABEL_MILITARY).contains(&label) {
        a |= COALITION | race_access(owner);
    }
    a
}

/// Изобретение планеты, ограничивающее уровень орудия `k`.
pub fn weapon_invention(k: u8) -> usize {
    match k {
        1..=12 => 7 + usize::from(k),
        13..=15 => 19,
        16 => 16,
        17 => 10,
        _ => 11,
    }
}

/// Набор предложений планеты `p` кораблю `s`: генераторы планеты и галактики — из слоя `v`.
/// Корабль без корпуса набора не получает.
pub fn offer_set(v: &View, s: &Ship, p: &Planet) -> Option<OfferSet> {
    offer_set_at(v, s, p, v.planet_rng(p), v.galaxy_rng(), v.next_item_id())
}

/// Проба улучшения `I[0,100]`; особый модуль запрещает улучшение — тяги нет, улучшения тоже.
pub(super) fn improve_roll(tables: &ShopTables, rng: &mut ShipRng, special: Option<ModRef>) -> i32 {
    if tables.special_blocks_improvement(special) {
        NO_UPGRADE
    } else {
        rng.int(0, 100)
    }
}

/// Владелец (производитель) предмета набора, не корпуса: раса населения планеты, а на планете
/// владельца 7 — пираты.
pub(super) fn maker_owner(p: &Planet, race: usize) -> u8 {
    if p.owner == OWNER_PIRATES {
        OWNER_PIRATES as u8
    } else {
        race as u8
    }
}

/// Набор предложений от заданных состояний генераторов планеты и галактики и первого номера предмета.
pub fn offer_set_at(
    v: &View,
    s: &Ship,
    p: &Planet,
    planet_rng: u32,
    galaxy_rng: u32,
    first_id: u32,
) -> Option<OfferSet> {
    let hull = v.hull(s)?;
    let tables = &v.w.rules.shop;
    let tech = v.tech;
    let mut rng = ShipRng(planet_rng);
    let mut grng = ShipRng(galaxy_rng);
    let mut next_id = first_id;
    let race = usize::try_from(p.race).ok().filter(|r| *r < 5)?;
    let quota = v.w.rules.balance.supply.quota[race];
    let inv = |i: usize| i32::from(p.econ.inventions[i]);
    let in20 =
        v.w.stars
            .get(&p.star)
            .is_some_and(|st| st.ai.constellation == TECH_CONSTELLATION);
    let fix = |m: i32| if in20 { m.max(tech) } else { m };
    // Флагман — по подвиду военного: с особым модулем тип его корпуса 9.
    let flagship = s.is_military_flagship();
    let own_slots = own_slot_bonuses(s);
    let special_ok = can_special(s, tech);
    // Главная пиратская планета: свои правила владельца корпуса, особого модуля орудия и обычный микромодуль.
    let main = p.ai.main_pirate;
    let mut offers = Vec::new();
    let mut series = Vec::new();
    let mut take_id = || {
        let id = next_id;
        next_id = next_id.wrapping_add(1);
        id
    };

    // Корпуса.
    for _ in 0..quota[0] {
        if let Some((mut o, call)) =
            planet_hull_one(v, hull, p, &mut rng, &mut grng, true, flagship)
        {
            series.push(call);
            o.id = take_id();
            offers.push(o);
        }
    }

    // Оборудование 43…49: виды 45…49 — только при слоте.
    for (i, block) in GEAR_BLOCKS.iter().enumerate() {
        let kind = 43 + i as u8;
        // Слот — полным счётом корабля, с модулями и микромодулем корпуса.
        if kind >= RADAR {
            let k = usize::from(kind - RADAR);
            if gear_slot(v.w, hull, own_slots[k], k) == Some(false) {
                continue;
            }
        }
        let base = tables.item_avg_size.get(*block).copied().unwrap_or(40.0);
        for _ in 0..quota[1 + i] {
            let lv = level(&v.w.rules.balance.stock, &mut rng, fix(inv(1 + i)));
            let sz = size(&v.w.rules.balance.stock, &mut rng, base, flagship);
            let owner = maker_owner(p, race);
            // Главная пиратская — без пробы, выбор особого модуля станций; номер кандидата — место модуля.
            let special = special_ok.then(|| {
                if main {
                    let pick = main_pirate_special(
                        &v.w.rules.balance.stock,
                        &mut rng,
                        tables,
                        &[GEAR_TOKENS[i]],
                        owner,
                        false,
                        inv(7),
                    );
                    (0, pick.map(|m| m as i32))
                } else {
                    let tokens = &[GEAR_TOKENS[i]];
                    let (roll, pick) = planet_special(v.w, &mut rng, tokens, owner, false, inv(7));
                    (roll, pick.map(|m| m as i32))
                }
            });
            let place = special.and_then(|(_, place)| place);
            let upgrade = improve_roll(tables, &mut rng, place.map(ModRef::at_place));
            let mm = main
                .then(|| {
                    ordinary_module(
                        &v.w.rules.balance.stock,
                        &mut rng,
                        tables,
                        tech,
                        (
                            &[GEAR_TOKENS[i]],
                            v.w.module_offer_at(owner, special.and_then(|(_, place)| place)),
                        ),
                        planet_base(p),
                    )
                })
                .flatten();
            offers.push(Offer {
                kind,
                weapon: 0,
                level: lv,
                size: sz,
                owner,
                hull_type: 0,
                hull_special: None,
                series: -1,
                special,
                upgrade,
                mm,
                id: take_id(),
                station: 0,
                condition: 100,
                pirate_built: false,
            });
        }
    }

    // Орудия.
    let l7 = inv(7);
    let cand =
        v.w.weapon_pool()
            .candidates(planet_access(p.owner, s.look.label), 1, l7);
    for _ in 0..quota[8] {
        let k = cand[(rng.0 as usize) % cand.len()];
        let _ = rng.int(0, 1);
        let i = v.w.weapon_invention(k);
        let lv = level(&v.w.rules.balance.stock, &mut rng, fix(l7.min(inv(i))));
        let base = v.w.weapon_avg_size(k);
        let sz = size(&v.w.rules.balance.stock, &mut rng, base, flagship);
        let owner = maker_owner(p, race);
        // Главная пиратская — без пробы, сразу выбор.
        let special = (special_ok && !flagship).then(|| {
            if main {
                let pick = weapon_special(v.w, &mut rng, SpecialPlace::MainPirate, k, owner, l7);
                return (0, pick);
            }
            let a = rng.int(1, 100);
            let pick = (a <= v.w.akrin())
                .then(|| weapon_special(v.w, &mut rng, SpecialPlace::Planet, k, owner, l7));
            (a, pick.flatten())
        });
        // Орудие флагмана — «подвид 3» без тяг вместо особого модуля; параметры уже не стандартные, пробы улучшения
        // `I[0,100]` нет.
        let upgrade = if flagship {
            UPGRADE_FLAGSHIP
        } else {
            let place = special.and_then(|(_, place)| place);
            improve_roll(tables, &mut rng, place.map(ModRef::at_place))
        };
        let tokens = v.w.weapon_tokens(k);
        let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
        let mm = main
            .then(|| {
                ordinary_module(
                    &v.w.rules.balance.stock,
                    &mut rng,
                    tables,
                    tech,
                    (
                        &tokens,
                        v.w.module_offer_at(owner, special.and_then(|(_, place)| place)),
                    ),
                    planet_base(p),
                )
            })
            .flatten();
        offers.push(Offer {
            kind: OFFER_WEAPON,
            weapon: k,
            level: lv,
            size: sz,
            owner,
            hull_type: 0,
            hull_special: None,
            series: -1,
            special,
            upgrade,
            mm,
            id: take_id(),
            station: 0,
            condition: 100,
            pirate_built: false,
        });
    }

    Some(OfferSet {
        planet: p.id,
        planet_rng: rng.0,
        galaxy_rng: grng.0,
        offers,
        series,
        station: None,
        ref_planets: Vec::new(),
    })
}

/// Одно предложение корпуса планеты `p` покупателю с корпусом `hull`: тип, владелец, пробы модуля,
/// серия (генератор галактики `grng`), уровень, размер, проба улучшения (только при `upgrade`), обычный микромодуль
/// главной пиратской планеты; тяги — генератора планеты `rng`. Тип или владелец не совпали — `None`. Номер предмета
/// ставит вызывающий. Станция вида 13 зовёт его с опорной планетой и без пробы улучшения. `flagship` — покупатель
/// флагман: тип 10 при любом корпусе (п. 2).
pub(super) fn planet_hull_one(
    v: &View,
    hull: &GearItem,
    p: &Planet,
    rng: &mut ShipRng,
    grng: &mut ShipRng,
    upgrade: bool,
    flagship: bool,
) -> Option<(Offer, SeriesCall)> {
    let tables = &v.w.rules.shop;
    let tech = v.tech;
    let race = usize::try_from(p.race).ok().filter(|r| *r < 5)?;
    // У корпуса берётся изобретение планеты. Подъём до ТУ в созвездии 20 относится к прочему снаряжению.
    let m = i32::from(p.econ.inventions[0]);
    let main = p.ai.main_pirate;
    let mut x = hull_type(&v.w.rules.balance.stock, rng, p);
    if flagship {
        x = 10;
    }
    if hull.hull_kind != 9 && hull.hull_kind != x {
        return None;
    }
    let mut owner = race as u8;
    let u = rng.unit();
    if u < v.w.rules.balance.conduct.random_owner || main {
        owner = rng.int(0, 4) as u8;
    }
    if main {
        owner = hull.owner;
    }
    if hull.owner != owner {
        return None;
    }
    // Главная пиратская: вместо двух проб — выбор особого модуля станций, при неудаче второй; модуль
    // нашёлся с первого раза — серия не выбирается (генератор галактики не тянется, серия −1).
    // Корпус-предложение планеты пиратов «построен пиратами» — модули с `PirateClan` ему годны.
    let pirate_built = p.owner == OWNER_PIRATES;
    // Обычная планета — две пробы, и серии с первой удачной тоже нет.
    let mut found = None;
    let special = hull.special.is_some().then(|| {
        let modules = if main {
            pirate_hull_module
        } else {
            planet_hull_module
        };
        let (module, first) = modules(v, p, rng, owner, pirate_built);
        found = module;
        (i32::from(first), found.map(|m| m.index - 1))
    });
    let before = grng.0;
    let ser = if special.is_some_and(|(first, _)| first == 1) {
        -1
    } else {
        pick_series_with(
            (tables, &v.w.rules.balance.economy.market),
            grng,
            owner,
            x,
            tech,
            1,
            100,
        )
    };
    let call = SeriesCall {
        rng: before,
        owner,
        hull_type: x,
        series: ser,
    };
    let lv = level(&v.w.rules.balance.stock, rng, m);
    let sz = hull_size(rng, v, hull, x, flagship, tech);
    let hull_special = found.or(hull.special);
    let up = if upgrade {
        improve_roll(tables, rng, hull_special)
    } else {
        NO_UPGRADE
    };
    let mm = main
        .then(|| {
            ordinary_module(
                &v.w.rules.balance.stock,
                rng,
                tables,
                tech,
                (
                    &["Hull"],
                    ModuleItem {
                        pirate_built,
                        ..v.w.module_offer(owner, hull_special)
                    },
                ),
                planet_base(p),
            )
        })
        .flatten();
    Some((
        Offer {
            kind: OFFER_HULL,
            weapon: 0,
            level: lv,
            size: sz,
            owner,
            hull_type: x,
            hull_special,
            series: ser,
            special,
            upgrade: up,
            mm,
            id: 0,
            station: 0,
            condition: 100,
            pirate_built,
        },
        call,
    ))
}
