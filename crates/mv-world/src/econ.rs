//! Суточный шаг экономики планет и станций: рынок, события дефицита и избытка, революция,
//! население, деньги, технология, смена зерна планеты.
//!
//! Порядок суток жилой планеты: рост населения, выбор события,
//! пересчёт рынка — по пять тяг на товар в порядке товаров, деньги, проверки появления кораблей с порождением при успехе ([`crate::birth`]), технология, последняя тяга
//! — смена зерна. Пиратская планета — свой хвост: проверки появления, `U < 0,85` на технологию, U недельного
//! магазина. Доминаторская — технология, U недельного магазина, проверка порождения доминатора. Станция до рынка берёт тяги суток корабля. Генератор планеты — `AiPlanet::rng` с
//! рецептами тяг корабля ([`ShipRng`]). Недельное обновление магазина и гарнизон —
//! [`crate::ai::shop_week`]. События рынка и революция добавляют новости галактики.
//!
//! Когда шаг идёт в сутках, решает [`crate::sim`]: планеты обычной звезды — после движения её кораблей, звезды
//! игрока — в подготовке следующего дня с его номером. Границы цен считаются по
//! `World::price_bounds_day`.

use crate::ai::rng::ShipRng;
use crate::ai::view::{
    DROID, FORBIDDEN_CONSTELLATION, OWNER_DOMINATORS, OWNER_PIRATES, SIDE_COALITION,
    SIDE_DOMINATORS, SIDE_PIRATES,
};
use crate::model::*;
use crate::path::r24;
use crate::speed::HULL;

/// Товаров на рынке.
pub const GOODS: usize = 8;

/// Необитаемые планеты.
pub const OWNER_EMPTY: i32 = 6;

/// База товара: запас, цена мин, средняя, макс.
pub(crate) const BASE: [(f64, f64, f64, f64); GOODS] = [
    (300.0, 17.0, 30.0, 43.0),
    (160.0, 27.0, 40.0, 53.0),
    (100.0, 62.0, 80.0, 98.0),
    (60.0, 160.0, 200.0, 240.0),
    (250.0, 8.0, 12.0, 16.0),
    (120.0, 25.0, 40.0, 55.0),
    (70.0, 75.0, 100.0, 125.0),
    (30.0, 250.0, 400.0, 550.0),
];

/// Множитель экономики товара (аграрная, смешанная, промышленная), `f32`.
#[rustfmt::skip]
pub(crate) const ECON_MULT: [[f32; 3]; GOODS] = [
    [1.15, 1.0, 0.85],
    [1.1, 1.0, 0.9],
    [0.85, 1.0, 1.15],
    [1.0, 1.1, 1.05],
    [1.15, 1.0, 0.85],
    [1.2, 1.0, 0.8],
    [0.85, 1.0, 1.15],
    [1.1, 1.0, 0.9],
];

/// Множитель пиратской планеты, `f32`.
pub(crate) const PIRATE_MULT: [f32; GOODS] = [0.9, 0.7, 0.8, 0.8, 2.5, 1.3, 1.5, 2.0];

/// Раса населения: (множитель цены, множитель запаса) по товарам.
#[rustfmt::skip]
pub(crate) const RACE: [[(f64, f64); GOODS]; 5] = [
    [(0.85, 1.1), (1.1, 1.1), (1.15, 0.5), (0.85, 0.4), (0.87, 0.7), (1.1, 0.1), (1.2, 0.5), (0.8, 0.2)],
    [(0.95, 1.2), (1.05, 1.0), (1.07, 0.9), (1.15, 1.2), (0.95, 0.8), (1.05, 1.1), (1.1, 0.8), (0.95, 0.6)],
    [(1.0, 1.0), (1.0, 1.5), (1.0, 1.0), (1.0, 1.0), (1.0, 1.0), (1.0, 0.8), (1.0, 1.0), (1.0, 1.0)],
    [(1.05, 0.7), (0.85, 0.9), (0.87, 1.4), (1.0, 0.8), (1.15, 0.5), (1.15, 0.4), (0.9, 0.4), (1.1, 0.5)],
    [(1.1, 0.5), (0.8, 0.5), (0.8, 0.8), (0.85, 0.5), (1.1, 0.3), (0.9, 0.3), (0.84, 0.1), (1.15, 0.4)],
];

/// Правительство: (множитель цены, множитель запаса) по товарам.
#[rustfmt::skip]
pub(crate) const GOV: [[(f64, f64); GOODS]; 5] = [
    [(1.0, 0.7), (1.0, 0.7), (1.0, 0.7), (1.1, 1.0), (0.8, 0.8), (0.8, 1.0), (1.1, 1.0), (0.9, 1.0)],
    [(1.0, 0.7), (1.0, 0.7), (1.0, 0.7), (1.0, 1.0), (0.9, 1.0), (0.9, 0.9), (1.0, 0.9), (0.9, 0.9)],
    [(1.0, 0.9), (1.0, 1.0), (1.0, 1.0), (1.0, 1.0), (1.0, 1.0), (1.0, 0.8), (1.0, 0.8), (1.0, 0.8)],
    [(1.0, 1.0), (1.0, 1.0), (1.0, 1.0), (1.0, 1.0), (1.1, 1.0), (1.0, 0.8), (1.0, 0.7), (1.1, 0.7)],
    [(1.0, 1.0), (1.0, 1.0), (1.0, 1.0), (1.0, 1.0), (1.1, 1.0), (1.0, 0.8), (1.0, 0.5), (1.1, 0.6)],
];

/// Станция вида 6…13: (множитель цены, множитель запаса) по товарам.
#[rustfmt::skip]
pub(crate) const STATION: [[(f64, f64); GOODS]; 8] = [
    [(1.0, 0.05), (1.0, 0.1), (1.0, 0.1), (1.0, 0.15), (0.8, 0.1), (1.0, 0.1), (1.0, 0.1), (0.5, 0.01)],
    [(0.9, 0.15), (1.0, 0.1), (1.0, 0.2), (1.0, 0.05), (0.8, 0.15), (0.9, 0.2), (0.9, 0.3), (0.9, 0.2)],
    [(1.1, 0.1), (1.0, 0.05), (1.0, 0.1), (0.4, 0.1), (1.0, 0.05), (1.0, 0.05), (0.8, 0.3), (0.5, 0.01)],
    [(1.0, 0.05), (1.0, 0.05), (0.8, 0.3), (0.8, 0.05), (1.0, 0.05), (1.1, 0.05), (1.0, 0.1), (0.5, 0.01)],
    [(0.9, 0.1), (1.0, 0.1), (0.9, 0.3), (1.1, 0.1), (0.8, 0.1), (0.9, 0.1), (1.0, 0.2), (1.1, 0.1)],
    [(0.8, 0.2), (0.8, 0.3), (1.0, 0.2), (1.0, 0.05), (0.8, 0.05), (0.9, 0.15), (0.9, 0.1), (0.7, 0.2)],
    [(1.1, 0.05), (1.1, 0.05), (0.9, 0.25), (1.0, 0.1), (0.8, 0.3), (0.9, 0.3), (0.8, 0.3), (0.8, 0.25)],
    [(1.0, 0.01); GOODS],
];

/// Шанс революции по расе населения.
/// Вид новости революции.
const REVOLUTION_NEWS: u8 = 1;

pub(crate) const REVOLUTION_CHANCE: [f64; 5] = [0.002, 0.006, 0.004, 0.003, 0.002];

/// Пороги правительств при революции: раса → анархия … демократия.
pub const REVOLUTION_THRESHOLD: [[i32; 5]; 5] = [
    [10, 30, 50, 90, 95],
    [20, 40, 70, 85, 90],
    [10, 30, 40, 60, 80],
    [5, 10, 15, 30, 70],
    [5, 8, 10, 30, 60],
];

/// Ветка цепочки событий.
struct Branch {
    k: u32,
    /// Допустимые типы экономики и расы — битами.
    econ: u8,
    races: u8,
    /// Только при этом правительстве.
    gov: Option<u8>,
    scarcity: &'static [usize],
    surplus: &'static [usize],
    news: u8,
    /// Ключ текста новости.
    key: &'static str,
}

const ANY_ECON: u8 = 0b111;
const ANY_RACE: u8 = 0b1_1111;

const BRANCHES: [Branch; 14] = [
    Branch {
        k: 1117,
        econ: 0b110,
        races: ANY_RACE,
        gov: None,
        scarcity: &[2],
        surplus: &[4],
        news: 6,
        key: "GalaxyNews.Planet.MineralDeposit",
    },
    Branch {
        k: 1127,
        econ: 0b100,
        races: ANY_RACE,
        gov: None,
        scarcity: &[4],
        surplus: &[],
        news: 7,
        key: "GalaxyNews.Planet.NeedMineral",
    },
    Branch {
        k: 1217,
        econ: 0b110,
        races: 0b0_1101,
        gov: None,
        scarcity: &[2],
        surplus: &[6],
        news: 8,
        key: "GalaxyNews.Planet.ManyArms",
    },
    Branch {
        k: 1227,
        econ: 0b010,
        races: 0b0_0111,
        gov: None,
        scarcity: &[6],
        surplus: &[],
        news: 9,
        key: "GalaxyNews.Planet.NeedArms",
    },
    Branch {
        k: 1237,
        econ: 0b010,
        races: 0b0_1111,
        gov: Some(4),
        scarcity: &[6],
        surplus: &[],
        news: 9,
        key: "GalaxyNews.Planet.NeedArmsForRevolution",
    },
    Branch {
        k: 1317,
        econ: 0b110,
        races: 0b1_1100,
        gov: None,
        scarcity: &[],
        surplus: &[2, 6],
        news: 10,
        key: "GalaxyNews.Planet.ManyTechnics",
    },
    Branch {
        k: 71417,
        econ: 0b011,
        races: ANY_RACE,
        gov: None,
        scarcity: &[],
        surplus: &[0],
        news: 11,
        key: "GalaxyNews.Planet.ManyFood",
    },
    Branch {
        k: 31427,
        econ: 0b001,
        races: ANY_RACE,
        gov: None,
        scarcity: &[2],
        surplus: &[0],
        news: 11,
        key: "GalaxyNews.Planet.ManyFoodNeedTechnics",
    },
    Branch {
        k: 21437,
        econ: ANY_ECON,
        races: 0b0_1111,
        gov: None,
        scarcity: &[0, 1, 7],
        surplus: &[],
        news: 12,
        key: "GalaxyNews.Planet.NeedFood",
    },
    Branch {
        k: 1517,
        econ: 0b010,
        races: 0b1_1100,
        gov: None,
        scarcity: &[],
        surplus: &[1],
        news: 13,
        key: "GalaxyNews.Planet.ManyMedicine",
    },
    Branch {
        k: 1617,
        econ: ANY_ECON,
        races: 0b1_1110,
        gov: None,
        scarcity: &[],
        surplus: &[3],
        news: 14,
        key: "GalaxyNews.Planet.ManyLuxury",
    },
    Branch {
        k: 1717,
        econ: 0b011,
        races: 0b1_1100,
        gov: None,
        scarcity: &[3],
        surplus: &[],
        news: 15,
        key: "GalaxyNews.Planet.NeedLuxury",
    },
    Branch {
        k: 1817,
        econ: 0b011,
        races: 0b0_0110,
        gov: None,
        scarcity: &[],
        surplus: &[5],
        news: 16,
        key: "GalaxyNews.Planet.ManyAlcohol",
    },
    Branch {
        k: 1917,
        econ: 0b110,
        races: 0b1_0100,
        gov: None,
        scarcity: &[5],
        surplus: &[],
        news: 17,
        key: "GalaxyNews.Planet.NeedAlcohol",
    },
];

/// Ставка технологии: экономика и раса.
pub(crate) const TECH_ECON: [f64; 3] = [0.7, 1.0, 1.4];
pub(crate) const TECH_RACE: [f64; 5] = [0.85, 0.95, 1.0, 1.1, 1.15];

/// Изобретений у планеты; общий технологический уровень — номер 7; потолок уровня.
pub const INVENTIONS: usize = 20;
const GENERAL: usize = 7;
const MAX_LEVEL: u8 = 8;
/// Нужный общий уровень изобретения: треки 0…7 — 1, оружие 1…12 — по таблице.
pub(crate) const NEED_GENERAL: [u8; INVENTIONS] =
    [1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8];

/// `rd(x)`: к ближайшему целому, половины — к чётному.
pub fn rd(x: f64) -> i32 {
    x.round_ties_even() as i32
}

/// `рм(x; a, b; c, d)` рынка: 24 бита на каждом действии; края — как есть.
pub(crate) fn remap24(v: f64, a: f64, b: f64, c: f64, d: f64) -> f64 {
    if v <= a {
        c
    } else if v >= b {
        d
    } else {
        r24(r24(r24(r24(v - a) / r24(b - a)) * r24(d - c)) + c)
    }
}

/// `remap(v; a, b; c, d)`.
pub fn remap(v: f64, a: f64, b: f64, c: f64, d: f64) -> f64 {
    if v <= a {
        c
    } else if v >= b {
        d
    } else {
        c + (d - c) * (v - a) / (b - a)
    }
}

/// Уровень сложности по индексу массива сложности партии.
pub(crate) fn level(w: &World, index: usize) -> i32 {
    i32::from(w.ai.difficulty.get(index).copied().unwrap_or(0))
}

/// Сжатие вилки цен по уровню — число `f32` при любом поводе пересчёта.
fn squeeze(values: &[f64; 5], l: i32) -> f64 {
    match l {
        ..=0 => r24(values[0]),
        1 => r24(values[1]),
        2 => r24(values[2]),
        _ => r24(values[3] + r24(values[4] * f64::from(l - 3))),
    }
}

/// Множитель длительности событий.
pub(crate) fn duration_mult(values: &[f64; 5], l: i32) -> f64 {
    match l {
        ..=0 => values[0],
        1 => values[1],
        2 => values[2],
        _ => values[3] + values[4] * f64::from(l - 3),
    }
}

/// Множитель скорости технологии.
fn tech_mult(values: &[f64; 4], l: i32) -> f64 {
    match l {
        ..=0 => values[0],
        1 => values[1],
        2 => values[2],
        _ => values[3] * (values[3] / values[2]).powi(l - 3),
    }
}

/// Границы товара галактики: целевой запас и вилка цен.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bound {
    pub stock: i32,
    pub min: i32,
    pub mid: i32,
    pub max: i32,
}

/// Границы всех товаров по номеру дня пересчёта `t` и уровню сложности индекса 1: день 0 и кратный 365 — новая партия
/// и сутки, прочие — загрузка.
pub fn bounds(t: u32, difficulty1: i32, rules: &GoodsRules) -> [Bound; GOODS] {
    let loaded = !t.is_multiple_of(365);
    bounds_with(&Default::default(), t, difficulty1, rules, loaded)
}

pub fn bounds_with(
    ruleset: &crate::balance::Economy,
    t: u32,
    difficulty1: i32,
    rules: &GoodsRules,
    loaded: bool,
) -> [Bound; GOODS] {
    let r24 = |x: f64| if loaded { x } else { r24(x) };
    let (t0, t1) = rules.turns;
    let t = f64::from(t);
    let scale = |base: f64, (low, high): (f64, f64)| {
        let (low, high) = (r24(base * low), r24(base * high));
        rd(if t <= t0 {
            low
        } else if t >= t1 {
            high
        } else {
            r24(r24(r24(r24(t - t0) / r24(t1 - t0)) * r24(high - low)) + low)
        })
    };
    let price = |base| scale(base, rules.inflation);
    let q = squeeze(&ruleset.squeeze, difficulty1);
    let mut out = [Bound::default(); GOODS];
    for (o, &(stock, min, mid, max)) in out.iter_mut().zip(&ruleset.base) {
        let (mut lo, md, mut hi) = (price(min), price(mid), price(max));
        let d = rd(r24(f64::from(md - lo) * q));
        lo += d;
        if lo >= md - 1 {
            lo = md - 2;
        }
        hi -= d;
        if hi <= md + 1 {
            hi = md + 2;
        }
        *o = Bound {
            stock: scale(stock, rules.stock),
            min: lo,
            mid: md,
            max: hi,
        };
    }
    out
}

/// Дефицит товара: цена на верхний край, запас не больше десятой части галактического. `launch` — запуск
/// события на `days` дней; иначе — остаточное действие (остаток дней −1).
pub fn scarcity(m: &mut MarketSlot, b: &Bound, launch: Option<u8>) {
    scarcity_with(&Default::default(), m, b, launch)
}
pub(crate) fn scarcity_with(
    params: &crate::balance::Market,
    m: &mut MarketSlot,
    b: &Bound,
    launch: Option<u8>,
) {
    m.price_state = b.max as f32;
    m.count = m.count.min(b.stock.div_euclid(params.scarcity_div));
    m.buy = b.max;
    m.sale = 1.max(rd(f64::from(b.max) * params.event_sale - 1.0));
    match launch {
        Some(days) => {
            m.scarcity_days = days;
            m.surplus_days = 0;
        }
        None => m.scarcity_days = m.scarcity_days.saturating_sub(1),
    }
}

/// Избыток товара: цена на нижний край, запас растёт на пятую часть галактического (до трёх галактических).
pub fn surplus(m: &mut MarketSlot, b: &Bound, launch: Option<u8>) {
    surplus_with(&Default::default(), m, b, launch)
}
pub(crate) fn surplus_with(
    params: &crate::balance::Market,
    m: &mut MarketSlot,
    b: &Bound,
    launch: Option<u8>,
) {
    m.price_state = b.min as f32;
    m.count = m
        .count
        .max((m.count + b.stock.div_euclid(params.surplus_div)).min(params.surplus_max * b.stock));
    m.buy = b.min;
    m.sale = 1.max(rd(f64::from(b.min) * params.event_sale - 1.0));
    match launch {
        Some(days) => {
            m.surplus_days = days;
            m.scarcity_days = 0;
        }
        None => m.surplus_days = m.surplus_days.saturating_sub(1),
    }
}

/// Планета для пересчёта рынка: раса, правительство, экономика, размер, пиратская ли.
#[derive(Clone, Copy, Debug)]
pub struct MarketPlanet {
    pub race: usize,
    pub gov: usize,
    pub econ: usize,
    pub size: f64,
    pub pirate: bool,
}

/// Целевой запас товара `k`: 24 бита на каждом действии, банкирское округление.
/// `regress_menu_A` 304, 320: пиратская планета 319, товар 2 — `64,4 · 1,25` в `f32` ровно 80,5 → 80.
fn target_stock(
    ruleset: &crate::balance::Economy,
    p: &MarketPlanet,
    k: usize,
    b: &Bound,
    em: f32,
) -> i32 {
    let a = r24(f64::from(b.stock) * ruleset.race[p.race][k].1);
    let a = r24(a * ruleset.government[p.gov][k].1);
    let a = r24(a * f64::from(em));
    rd(r24(a * remap24(
        p.size,
        ruleset.market.small_size,
        ruleset.market.large_size,
        ruleset.market.small_stock,
        ruleset.market.large_stock,
    )))
}

/// Обрезка целевой цены вилкой.
fn clamp_target(tc: f64, b: &Bound) -> f64 {
    if f64::from(b.min) < tc {
        tc.min(f64::from(b.max + 1))
    } else {
        tc.max(f64::from(b.min - 1))
    }
}

/// Шаг цены к цели: `F1`, затем `I[1, 100]` — 70 % к цели, 20 % на месте, 10 % от цели; края.
fn price_step(
    params: &crate::balance::Market,
    m: &mut MarketSlot,
    tc: f64,
    b: &Bound,
    f1: (f64, f64),
    rng: &mut ShipRng,
) {
    let f = rng.real(f1.0, f1.1);
    let s = f64::from(m.price_state);
    let step = r24(if s >= tc { tc * f } else { -tc * f });
    let r = rng.int(1, 100);
    let s = if r <= params.price_toward {
        (s - step) as f32
    } else if r >= params.price_away {
        (s + step) as f32
    } else {
        m.price_state
    };
    let (lo, hi) = (
        b.min.div_euclid(params.price_floor_div) as f32,
        (params.price_ceiling * b.max) as f32,
    );
    m.price_state = if s < lo {
        lo
    } else if s > hi {
        hi
    } else {
        s
    };
}

/// Шаг запаса: `F[0,0025; 0,005]`, `U`, затем `I[1, 100]` — 20 % минус шаг, 5 % плюс шаг.
fn stock_step(
    params: &crate::balance::Market,
    m: &mut MarketSlot,
    held: i32,
    target: i32,
    rng: &mut ShipRng,
) {
    let f = rng.real(params.stock_min, params.stock_max);
    let u = rng.unit();
    let t = f64::from(target);
    let sh = if held >= target {
        rd(r24(r24(t * f) + u))
    } else {
        rd(r24(r24(-t * f) - u))
    };
    let r = rng.int(1, 100);
    if r <= params.stock_toward {
        m.count -= sh;
    } else if r >= params.stock_away {
        m.count += sh;
    }
    m.count = m.count.max(0);
}

/// Суточный пересчёт рынка жилой или пиратской планеты: по пять тяг на товар, товары по порядку.
/// `held` — запас игрока на планете по товарам.
pub fn market_day(
    ruleset: &crate::balance::Economy,
    market: &mut [MarketSlot; GOODS],
    p: &MarketPlanet,
    b: &[Bound; GOODS],
    held: &[i32; GOODS],
    rng: &mut ShipRng,
) {
    for k in 0..GOODS {
        let m = &mut market[k];
        let bk = &b[k];
        if m.scarcity_days > 0 {
            scarcity_with(&ruleset.market, m, bk, None);
        }
        if m.surplus_days > 0 {
            surplus_with(&ruleset.market, m, bk, None);
        }
        let u = m.count + held[k];
        let mut em = ruleset.economy[k][p.econ];
        if p.pirate {
            em = (f64::from(em) * f64::from(ruleset.pirate[k])) as f32;
        }
        let target = target_stock(ruleset, p, k, bk, em);
        let tc = r24(f64::from(bk.mid) * ruleset.race[p.race][k].0);
        let tc = r24(r24(tc * ruleset.government[p.gov][k].0) / f64::from(em));
        let (uf, t) = (f64::from(u), f64::from(target));
        let scarce = if u < target {
            remap24(
                uf,
                r24(ruleset.market.empty * t),
                t,
                ruleset.market.shortage,
                1.0,
            )
        } else {
            remap24(
                uf,
                t,
                r24(ruleset.market.full * t),
                1.0,
                ruleset.market.excess,
            )
        };
        // Делитель — тоже в 24 битах, иначе `/ 0,8` округлится дважды.
        let tc = clamp_target(r24(tc / r24(scarce)), bk);
        price_step(
            &ruleset.market,
            m,
            tc,
            bk,
            (ruleset.market.price_min, ruleset.market.price_max),
            rng,
        );
        m.buy = ruleset.market.minimum.max(rd(f64::from(m.price_state)));
        let share = remap24(
            uf,
            t,
            r24(ruleset.market.full_buy * t),
            ruleset.market.buy_normal,
            ruleset.market.buy_full,
        );
        let sale = rd(r24(r24(f64::from(m.price_state) * share) - 1.0));
        m.sale = (m.buy.div_euclid(ruleset.market.sale_div) + 1).max(sale);
        stock_step(&ruleset.market, m, u, target, rng);
    }
}

/// Суточный пересчёт рынка станции вида `kind` (6…13) с пилотом расы `race`.
pub fn station_day(
    ruleset: &crate::balance::Economy,
    market: &mut [MarketSlot; GOODS],
    kind: i32,
    race: usize,
    b: &[Bound; GOODS],
    rng: &mut ShipRng,
) {
    let Some(table) = usize::try_from(kind - 6)
        .ok()
        .and_then(|i| ruleset.station.get(i))
    else {
        return;
    };
    for k in 0..GOODS {
        let m = &mut market[k];
        let bk = &b[k];
        let stock = r24(f64::from(bk.stock) * ruleset.race[race][k].1);
        let target = rd(r24(stock * table[k].1));
        let (c, t) = (f64::from(m.count), f64::from(target));
        let tc = r24(f64::from(bk.mid) * ruleset.race[race][k].0);
        let scarce = remap24(
            c,
            r24(ruleset.market.base_empty * t),
            r24(ruleset.market.base_full * t),
            ruleset.market.station_shortage,
            ruleset.market.station_excess,
        );
        let tc = clamp_target(r24(r24(tc * table[k].0) / r24(scarce)), bk);
        price_step(
            &ruleset.market,
            m,
            tc,
            bk,
            (ruleset.market.station_min, ruleset.market.station_max),
            rng,
        );
        m.buy = ruleset.market.minimum.max(rd(f64::from(m.price_state)));
        let share = remap24(
            c,
            t,
            r24(ruleset.market.base_full_buy * t),
            ruleset.market.station_buy,
            ruleset.market.station_full,
        );
        let sale = rd(r24(r24(f64::from(m.price_state) * share) - 1.0));
        m.sale = (m.buy.div_euclid(ruleset.market.sale_div) + 1).max(sale);
        let own = m.count;
        stock_step(&ruleset.market, m, own, target, rng);
    }
}

/// Событие суток планеты.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    None,
    Revolution,
    /// Ветка цепочки (с 0).
    Branch(usize),
}

/// `Х(K) = (N · зерно · K) mod 2³²`.
fn x(day: u32, seed: i32, k: u32) -> u32 {
    day.wrapping_mul(seed as u32).wrapping_mul(k)
}

/// Выбор события по номеру дня и зерну: сначала революция, потом первая подходящая ветка цепочки.
/// `blocked` — вид новости уже в списке (д2): такая ветка не срабатывает, и проверяется следующая. Условия (а) —
/// делимость — и (б)–(д1) проверяет вызывающий.
pub fn pick_event(
    ruleset: &crate::balance::Economy,
    day: u32,
    seed: i32,
    econ: u8,
    race: usize,
    gov: u8,
    blocked: impl Fn(u8) -> bool,
) -> Pick {
    let rev = f64::from(x(day, seed, 1017) % 1001 + 1) / 1000.0;
    if rev < ruleset.revolution_chance[race] {
        return Pick::Revolution;
    }
    for (i, br) in BRANCHES.iter().enumerate() {
        if x(day, seed, br.k) % 101 < ruleset.market.event_chance
            && br.econ & (1 << econ.min(2)) != 0
            && br.races & (1 << race) != 0
            && br.gov.is_none_or(|g| g == gov)
            && !blocked(br.news)
        {
            return Pick::Branch(i);
        }
    }
    Pick::None
}

/// Вид новости ветки.
pub fn branch_news(i: usize) -> u8 {
    BRANCHES[i].news
}

/// Революция: новое правительство и кандидат, по которому рынок получает события.
pub fn revolution(
    ruleset: &crate::balance::Economy,
    old: u8,
    race: usize,
    rng: &mut ShipRng,
) -> (u8, u8) {
    let thr = &ruleset.revolution_threshold[race];
    let mut tries = 0;
    loop {
        let ya = rng.int(0, 100);
        let cand = (0..5u8).rev().find(|&c| thr[usize::from(c)] <= ya);
        let new = cand.unwrap_or(old);
        tries += 1;
        if new != old {
            return (new, cand.unwrap_or(0));
        }
        if tries > 100 {
            return (if old == 0 { 4 } else { 0 }, cand.unwrap_or(0));
        }
    }
}

/// События рынка по кандидату революции.
fn revolution_events(
    params: &crate::balance::Market,
    market: &mut [MarketSlot; GOODS],
    cand: u8,
    b: &[Bound; GOODS],
    days: u8,
) {
    let (sc, su): (&[usize], Vec<usize>) = match cand {
        0 => (&[0, 1, 2, 6], Vec::new()),
        1 => (&[0, 1, 6], Vec::new()),
        2 => {
            let mut v = vec![0];
            v.extend(
                (1..GOODS).filter(|&k| f64::from(b[k].mid) > f64::from(market[k].price_state)),
            );
            (&[], v)
        }
        3 => (&[4], vec![2, 6]),
        _ => (&[3, 4], vec![2, 6]),
    };
    for &k in sc {
        scarcity_with(params, &mut market[k], &b[k], Some(days));
    }
    for k in su {
        surplus_with(params, &mut market[k], &b[k], Some(days));
    }
}

/// Рост населения и денег.
pub fn population_day(r: &crate::balance::Market, e: &mut PlanetEcon, size: f64) {
    let base = rd(remap(
        size,
        r.planet_min,
        r.planet_max,
        r.small_pop,
        r.large_pop,
    ));
    if i64::from(base) < i64::from(e.population) {
        e.population = e.population.saturating_add(r.growth_above);
    } else {
        let g = (f64::from(e.population) * r.growth).trunc() as u32;
        e.population = e.population.saturating_add(g);
    }
}

fn money_day(r: &crate::balance::Market, e: &mut PlanetEcon) {
    let g = (f64::from(e.population) * r.income).trunc() as u32;
    e.money = e.money.saturating_add(g);
}

/// Ставка технологии в сутки.
pub fn tech_rate(
    ruleset: &crate::balance::Economy,
    size: f64,
    econ: u8,
    race: usize,
    difficulty4: i32,
) -> f64 {
    remap(
        size,
        ruleset.market.planet_min,
        ruleset.market.planet_max,
        ruleset.market.tech_small,
        ruleset.market.tech_large,
    ) * ruleset.tech_economy[usize::from(econ.min(2))]
        * ruleset.tech_race[race]
        * tech_mult(&ruleset.technology, difficulty4)
}

/// Допустимо ли изобретение `t` при текущем потолке.
fn admissible_with(rules: &crate::balance::Economy, e: &PlanetEcon, t: usize) -> bool {
    let lv = e.inventions[t];
    let general = e.inventions[GENERAL];
    lv < MAX_LEVEL
        && i32::from(e.research_ceiling) > rd(f64::from(lv) * 12.5)
        && rules.need_general[t] <= general
        && lv <= general
}

/// Средний «процент» изученных треков: `уровень·12,5` по трекам, чей нужный общий уровень не выше общего.
fn studied_mean_with(rules: &crate::balance::Economy, e: &PlanetEcon) -> Option<f64> {
    let general = e.inventions[GENERAL];
    let (sum, n) = (0..INVENTIONS)
        .filter(|&t| rules.need_general[t] <= general)
        .fold((0.0, 0u32), |(s, n), t| {
            (s + f64::from(e.inventions[t]) * 12.5, n + 1)
        });
    (n > 0).then(|| sum / f64::from(n))
}

/// Выбор следующего изобретения после повышения уровня: сначала без тяг поднимается потолок — пока нет
/// допустимого изобретения или потолок строго ниже среднего процента изученных треков; затем круги выбора с
/// тягами `I[0,19]` и U на каждое допустимое изобретение обхода, шанс растёт на 0,03 за круг.
pub fn next_invention_with(rules: &crate::balance::Economy, e: &mut PlanetEcon, rng: &mut ShipRng) {
    loop {
        let raise = !(0..INVENTIONS).any(|t| admissible_with(rules, e, t))
            || studied_mean_with(rules, e).is_some_and(|m| f64::from(e.research_ceiling) < m);
        if !raise {
            break;
        }
        let up = u16::from(e.research_ceiling) + u16::from(e.research_step);
        let new = if up < 100 { up as u8 } else { 100 };
        if new == e.research_ceiling {
            break;
        }
        e.research_ceiling = new;
    }
    let mut chance = rules.selection_step;
    for _ in 0..rules.market.checks {
        let mut i = rng.int(0, INVENTIONS as i32 - 1) as usize;
        for _ in 0..INVENTIONS {
            i = (i + 1) % INVENTIONS;
            if admissible_with(rules, e, i) && rng.unit() <= chance {
                e.invention_current = i as u8;
                return;
            }
        }
        chance += rules.selection_step;
    }
}

/// Рост технологии: очки растут на ставку; больше 100 — повышение уровня текущего изобретения и выбор
/// следующего.
pub fn tech_day_with(
    rules: &crate::balance::Economy,
    e: &mut PlanetEcon,
    rate: f64,
    rng: &mut ShipRng,
) {
    if e.inventions.iter().all(|&l| l >= MAX_LEVEL) {
        return;
    }
    e.invention_points = (f64::from(e.invention_points) + rate) as f32;
    if e.invention_points <= rules.market.threshold {
        return;
    }
    let cur = usize::from(e.invention_current).min(INVENTIONS - 1);
    e.inventions[cur] = (e.inventions[cur] + 1).min(MAX_LEVEL);
    e.invention_points = 0.0;
    if e.inventions.iter().all(|&l| l >= MAX_LEVEL) {
        return;
    }
    next_invention_with(rules, e, rng);
}

/// Какие проверки появления кораблей звезды берут тягу U. Числа кораблей — на момент суток планет звезды.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SpawnDraws {
    /// Жилая планета: рейнджер, торговец, пират (воин тянет всегда).
    pub ranger: bool,
    pub trader: bool,
    pub pirate: bool,
    /// Пиратская планета: пират клана, воин пиратов, торговец.
    pub clan: bool,
    pub clan_warrior: bool,
    pub clan_trader: bool,
    /// Звезда — цель исследования Келлера, и его корабль в её обычном
    /// пространстве.
    pub keller: bool,
    /// Цель живого Келлера до его прибытия.
    pub keller_away: bool,
    /// Шансы появления пирата клана `Шп` и воина пиратов `Шг`: тип
    /// победы пиратов 0 — `1 + 0,125r`; × сложность `L0`; вне созвездия 20 × `remap(С; −10, 20; 0,5, 2)`; × сбитые
    /// пираты `1 − K/15` (вне созвездия 20 или в звезде игрока); бой × 0,4; теснота `/ max(n₀/9, 1)`, `/ max(n₁₃/21, 1)`.
    pub clan_chance: f64,
    pub warrior_chance: f64,
    /// Число `С` по десяти ближайшим звёздам и созвездие 20 — для доли бюджета пирата пиратской планеты.
    pub neighbourhood: i32,
    pub forbidden: bool,
}

/// Сведения звезды для суток её планет.
struct StarDay {
    day: u32,
    bounds: [Bound; GOODS],
    event_days: u8,
    tech4: i32,
    has_player: bool,
    faction: bool,
    days_without_player: i32,
    visible: bool,
    /// Планеты пишут новости: созвездие видно, коалиция не разгромлена.
    news: bool,
    constellation: u32,
    /// Торговцы и пираты в космосе звезды — запасённый до первой планеты счёт.
    in_space: [i32; 2],
}

/// Корабль-пират клана в обычном пространстве: вид пирата 0 или 1…3; игрок-пират идёт как вид 0. `None` —
/// не пират клана.
fn clan_kind(s: &Ship) -> Option<u8> {
    if s.owner != OWNER_PIRATES || s.ai.standing == 9 {
        return None;
    }
    if s.human || s.player.is_some() {
        return Some(0);
    }
    (s.ship_type == 3).then_some(s.look.pirate_kind)
}

impl World {
    /// Границы цен и запаса галактики на сегодня.
    /// Начальный рынок станции вида `kind` 6…13: запас `rd(Z[k] · зап_станции[вид][k])`, состояние цены — `сред`,
    /// покупка `rd(сред)`, продажа `rd(сред · 0,98 − 1)`.
    pub(crate) fn initial_station_market(&self, kind: u8) -> [MarketSlot; GOODS] {
        let b = self.price_bounds();
        let row = self.rules.balance.economy.station[usize::from(kind.clamp(6, 13) - 6)];
        std::array::from_fn(|k| {
            let mid = f64::from(b[k].mid);
            MarketSlot {
                count: (f64::from(b[k].stock) * row[k].1).round_ties_even() as i32,
                price_state: mid as f32,
                buy: mid.round_ties_even() as i32,
                sale: (mid * self.rules.balance.economy.market.initial_sale - 1.0).round_ties_even()
                    as i32,
                ..MarketSlot::default()
            }
        })
    }

    /// Длительность событий рынка в сутках: `rd(30 · множитель длительности по уровню 1)`.
    pub(crate) fn event_days(&self) -> u8 {
        rd(self.rules.balance.economy.market.event_days
            * duration_mult(&self.rules.balance.economy.duration, level(self, 1)))
        .clamp(0, 255) as u8
    }

    pub fn price_bounds(&self) -> [Bound; GOODS] {
        let day = self.price_bounds_day;
        bounds_with(
            &self.rules.balance.economy,
            day,
            level(self, 1),
            &self.rules.goods,
            // В сутках и новой партии день — 0 или кратный 365: другой бывает только от загрузки, и в старых партиях.
            self.price_bounds_loaded || !day.is_multiple_of(365),
        )
    }

    /// Запас игрока на планете: товары склада на ней и груз кораблей игроков `landed`, стоящих на ней
    /// больше суток (планета, трюм).
    fn held_on(&self, pid: PlanetId, landed: &[(PlanetId, [i32; GOODS])]) -> [i32; GOODS] {
        let mut held = [0i32; GOODS];
        for g in self
            .storage
            .iter()
            .filter(|g| g.place_kind == 0 && g.place == pid)
        {
            if let Some(h) = held.get_mut(usize::from(g.kind)) {
                *h += g.count;
            }
        }
        for (_, cargo) in landed.iter().filter(|(p, _)| *p == pid) {
            for (h, c) in held.iter_mut().zip(cargo) {
                *h += c;
            }
        }
        held
    }

    /// Сумма `С` по десяти ближайшим к `sid` звёздам (без неё самой): −1 за звезду доминаторов или со своей
    /// фракцией, +2 за коалиционную.
    fn neighbourhood(&self, sid: StarId) -> i32 {
        let local: Vec<_>;
        let ids = if let Some(ids) = self.economic_neighbours(sid) {
            ids
        } else {
            let mut v: Vec<(i64, StarId)> = self
                .stars
                .keys()
                .filter(|&&s| s != sid)
                .filter_map(|&s| {
                    self.star_dist(sid, s)
                        .map(|d| (crate::speed::round_even(d) as i64, s))
                })
                .collect();
            v.sort_unstable();
            local = v.into_iter().map(|(_, id)| id).collect();
            &local
        };
        ids.iter()
            .take(self.rules.balance.economy.market.nearby)
            .filter_map(|s| self.stars.get(s))
            .map(|st| {
                if st.ai.faction || st.ai.control[0] == SIDE_DOMINATORS {
                    -1
                } else if st.ai.control[0] == SIDE_COALITION {
                    self.rules.balance.economy.market.score
                } else {
                    0
                }
            })
            .sum()
    }

    /// Торговцы и пираты в обычном космосе звезды: счёт на все её планеты.
    pub(crate) fn traders_and_pirates(&self, sid: StarId) -> [i32; 2] {
        let mut n = [0, 0];
        for s in (self.ships.in_star(sid)).filter(|s| crate::targets::in_space(s)) {
            match s.ship_type {
                2 => n[0] += 1,
                3 => n[1] += 1,
                _ => {}
            }
        }
        n
    }

    /// Условия тяг проверок появления кораблей звезды `sid` — заново у каждой планеты: корабль,
    /// рождённый у предыдущей, уже учтён. Заранее — только `[торговцы, пираты]` в космосе звезды
    /// ([`World::traders_and_pirates`]). Числа кораблей галактики — корневые поля сейва 32–34 из слепка; «тип победы
    /// пиратов» — поле сейва 54 «вид победы пиратов».
    pub(crate) fn spawn_draws(
        &self,
        sid: StarId,
        constellation: u32,
        [traders, pirates]: [i32; 2],
    ) -> SpawnDraws {
        let population = &self.rules.balance.population;
        let (mut coal, mut pir) = (0usize, 0usize);
        for st in self.stars.values().filter(|st| !st.ai.faction) {
            match st.ai.control[0] {
                SIDE_COALITION => coal += 1,
                SIDE_PIRATES => pir += 1,
                _ => {}
            }
        }
        let (mut rangers, mut clan0, mut clan13) = (0, 0, 0);
        // Сбитые пираты `K`: у кораблей звезды не-пиратов с «обычной» частью (метки 1…4 и игрок) —
        // их «победы в текущей системе: пиратов».
        let mut shot_pirates = 0u32;
        let research = self.ai.boss_turns.get(5).copied().unwrap_or(0);
        let boss = self.ai.bosses[1];
        let target = (sid != 0 && research == i64::from(sid) && boss != 0)
            .then(|| self.ships.get(&boss))
            .flatten();
        let keller = target.is_some_and(|s| s.star == sid && crate::targets::in_space(s));
        for s in self.ships.in_star(sid).filter(|s| !s.hyper) {
            if s.owner != 7 && ((1..=4).contains(&s.look.label) || s.human || s.player.is_some()) {
                shot_pirates += u32::from(s.ai.system_wins[1]);
            }
            if s.planet.is_some() || s.docked.is_some() {
                continue;
            }
            // Рейнджер «вне рейтинга» рождению не мешает.
            if s.ship_type == 1 && !s.ai.unrated {
                rangers += 1;
            }
            match clan_kind(s) {
                Some(0) => clan0 += 1,
                Some(1..=3) => clan13 += 1,
                _ => {}
            }
        }
        let rated = self
            .ai
            .ranger_ids
            .iter()
            .filter(|id| self.ships.get(id).is_none_or(|s| !s.ai.unrated))
            .count();
        let [from_races, clan_galaxy, transports] = self.ai.pirate_counts.map(f64::from);
        let forbidden = constellation == FORBIDDEN_CONSTELLATION;
        let (coal_f, pir_f) = (coal as f64, pir as f64);
        let trade_room =
            population.pirate_trade * pir_f + population.coal_trade * coal_f > transports;
        // Пороги и шансы пиратской планеты по виду победы пиратов: 0 — `Кп = Кг = 1`, `Шп = Шг = 1 + 0,125r`.
        let r = if pir == 0 {
            0.0
        } else {
            coal_f / (pir_f - 1.0).max(1.0)
        };
        let birth = &self.rules.balance.new_ship;
        let (kp0, kg0, cp0, cg0) = match self.boss_turn(12) {
            1 => (
                1.0 - birth.loss * r,
                1.0 + birth.gain * r,
                1.0 - birth.loss * r,
                1.0 + birth.gain * r,
            ),
            2 => (
                1.0 + birth.gain * r,
                1.0 - birth.loss * r,
                1.0 + birth.gain * r,
                1.0 - birth.loss * r,
            ),
            3 => (
                1.0 - birth.loss * r,
                1.0 - population.defeat * r,
                1.0 - birth.loss * r,
                1.0 - population.defeat * r,
            ),
            // Победа вида 4: все четыре — 1, от `r` не зависят.
            4 => (1.0, 1.0, 1.0, 1.0),
            5 => (
                birth.pirate_strength,
                birth.warrior_strength,
                birth.pirate_strength,
                birth.warrior_strength,
            ),
            _ => (
                1.0,
                1.0,
                1.0 + population.no_victory * r,
                1.0 + population.no_victory * r,
            ),
        };
        let war = (1.0 + birth.ratio * r * r).min(birth.ratio_cap);
        let (mut kp, mut kg) = (kp0 * war, kg0 * war);
        // Шансы: вид победы, сложность `L0`, соседи, сбитые пираты, бой; общий множитель
        // `chance` — на шансы `Шп`/`Шг` своего вида.
        let l0 = self.ai.difficulty[0];
        let level = match l0 {
            0 => population.easy,
            1 => population.mild,
            2 => population.normal,
            _ => population.hard + population.increment * f64::from(l0 - 3),
        };
        let (mut chance, mut near) = (level, 0);
        if !forbidden {
            near = self.neighbourhood(sid);
            let c = f64::from(near);
            let m = remap(
                c,
                -birth.hostile,
                birth.friendly,
                population.quota_min,
                population.quota_max,
            );
            kp *= m;
            kg *= m;
            chance *= remap(
                c,
                -birth.hostile,
                birth.friendly,
                population.chance_min,
                population.chance_max,
            );
        }
        if !forbidden || self.is_player_star(sid) {
            chance *= 1.0 - f64::from(shot_pirates) / population.shot;
        }
        if self.stars.get(&sid).is_some_and(|st| st.ai.battle) {
            chance *= population.battle;
        }
        // Теснота (п. 6) — только в обычной ветке; ветка Келлера проверок появления не делает.
        let clan_chance = cp0 * chance / (f64::from(clan0) / population.clan_scale).max(1.0);
        let warrior_chance = cg0 * chance / (f64::from(clan13) / population.warrior_scale).max(1.0);
        let extra = self.rule(16).unwrap_or(0);
        SpawnDraws {
            // Доп. рейнджеры: потолок `+ доп`, в космосе звезды — меньше `доп + 1`.
            ranger: !forbidden
                && (rated as f64)
                    < (population.rangers * coal_f).min(population.ranger_cap) + f64::from(extra)
                && rangers < population.local_ranger + i64::from(extra),
            trader: !forbidden && traders < population.local_trader && trade_room,
            pirate: !forbidden && pirates < population.local_pirate && coal_f > from_races,
            clan: f64::from(clan0) < population.clan * kp
                && clan_galaxy < (population.clan * kp + population.galaxy_warrior * kg) * pir_f,
            clan_warrior: f64::from(clan13) < population.warrior * kg,
            clan_trader: !forbidden
                && clan13 > 0
                && traders < population.local_trader
                && if self.coalition_beaten() {
                    let quota = if population.pirate_trade
                        == crate::balance::Population::default().pirate_trade
                    {
                        5.0
                    } else {
                        population.pirate_trade
                    };
                    quota * pir_f > transports
                } else {
                    trade_room
                },
            keller,
            keller_away: target.is_some() && !keller,
            clan_chance,
            warrior_chance,
            neighbourhood: near,
            forbidden,
        }
    }

    /// Звезда игрока для экономики: в ней корабль игрока, в том числе идущий в гипере к ней.
    pub(crate) fn is_player_star(&self, sid: StarId) -> bool {
        self.player_stars().contains(&sid)
    }

    /// Суточный шаг экономики планет и станций звезды `sid` (номер дня — `self.day`).
    pub fn economy_star(&mut self, sid: StarId) {
        self.economy_star_with(sid, Some(&mut crate::ai::galaxy::GalaxyLog::default()));
    }

    pub(crate) fn economy_star_with(
        &mut self,
        sid: StarId,
        log: Option<&mut crate::ai::galaxy::GalaxyLog>,
    ) {
        let Some(star) = self.stars.get(&sid) else {
            return;
        };
        let constellation = star.ai.constellation;
        let visible = self
            .ai
            .constellations
            .iter()
            .find(|c| c.id == constellation)
            .is_some_and(|c| c.visible);
        // Один проход по кораблям: есть ли игрок, игроки на планетах звезды (станции — в
        // [`World::station_turns`]).
        let has_player = self.ships.values().any(|s| s.human || s.player.is_some());
        let mut landed: Vec<(PlanetId, [i32; GOODS])> = Vec::new();
        for s in self.ships.in_star(sid) {
            let player = s.human || s.player.is_some();
            if s.hyper {
                continue;
            }
            if let Some(pid) = s.planet
                && player
                && s.ai.days_docked > 1
            {
                landed.push((pid, s.ai.cargo.map(|c| c.count as i32)));
            }
        }
        let in_space = self.traders_and_pirates(sid);
        // Счётчик «дней без порождения» растёт в начале суток звезды.
        if let Some(st) = self.stars.get_mut(&sid) {
            st.days_without_birth = st.days_without_birth.saturating_add(1);
        }
        let star = &self.stars[&sid];
        let sd = StarDay {
            day: self.day,
            bounds: self.price_bounds(),
            event_days: self.event_days(),
            tech4: level(self, 4),
            has_player,
            faction: star.ai.faction,
            days_without_player: star.days_without_player,
            visible,
            news: visible && !self.coalition_beaten(),
            constellation,
            in_space,
        };
        let planets = star.planets.clone();
        self.planets_day(&planets, &sd, &landed, log);
    }
}

impl World {
    /// Сутки планет звезды по порядку списка: `landed` — трюмы игроков на планетах.
    /// Сутки планеты идут на копии: порождение кораблей меняет мир.
    fn planets_day(
        &mut self,
        planets: &[PlanetId],
        sd: &StarDay,
        landed: &[(PlanetId, [i32; GOODS])],
        mut log: Option<&mut crate::ai::galaxy::GalaxyLog>,
    ) {
        for &pid in planets {
            let held = self.held_on(pid, landed);
            let Some(mut p) = self.planets.get(&pid).cloned() else {
                continue;
            };
            if p.owner == OWNER_PIRATES && p.ai.main_pirate && !sd.faction && !self.pirates_won_3()
            {
                main_pirate_hate(&mut p, self);
                if let Some(log) = log.as_deref_mut() {
                    crate::ai::galaxy::planet_raids(self, pid, log);
                    p.ai.rng = self.planets[&pid].ai.rng;
                }
                p.econ.government = 0;
                p.econ.economy = 2;
            }
            let gone = planet_day(&mut p, sd, &held, self);
            self.planets.insert(pid, p);
            // Убранное недельным обновлением магазина уничтожено: код предмета видит уже новый магазин.
            for it in &gone {
                self.destroyed_gear(it);
            }
        }
    }
}

/// Начало суток станции до выбора целей: ремонт дроидом (две U, при сработавшей блокировке — одна), общая часть (`real`, `I[1,60]`); итог — `I[1, 60] = 1`
/// (ветка ремонта и перезарядки, [`station_service`]).
pub(crate) fn station_prefix(s: &Ship, rng: &mut ShipRng) -> bool {
    let hull = s.gear.equipment.iter().find(|i| i.kind == HULL);
    let damaged = hull.is_some_and(|h| h.hp < h.size);
    let droid = s
        .gear
        .equipment
        .iter()
        .any(|i| i.kind == DROID && i.installed && !i.broken);
    if damaged && droid {
        let block = f64::from(crate::effects::effect(s, crate::effects::BLOCK_DROID));
        if rng.unit() + crate::balance::Swarm::default().block >= block {
            rng.unit();
        }
    }
    rng.real(0.1, 0.3);
    station_service_due(&Default::default(), rng)
}

/// Первая тяга своей логики станции — после общей части суток ([`World::station_common_day`]).
fn station_service_due(params: &crate::balance::Market, rng: &mut ShipRng) -> bool {
    rng.int(1, params.repair_cycle) == 1
}

fn station_service_with(
    balance: &crate::balance::Balance,
    custom: &[crate::custom_weapons::CustomWeapon],
    s: &mut Ship,
) {
    let sponsor = s.ai.sponsored;
    let know = i32::from(s.gear.tech_knowledge);
    let fixed = if sponsor { 1.0 } else { 100.0 };
    let worn = |it: &GearItem| it.broken || it.condition < 1.0;
    for it in s.gear.equipment.iter_mut().filter(|i| i.kind != HULL) {
        let tech_ok = crate::talk::repair::repair_tech_with(balance, custom, it, know);
        if worn(it) && tech_ok && !crate::custom_weapons::node_weapon(custom, it) {
            it.broken = false;
            it.condition = fixed;
        }
        if let Some((left, cap)) = it.ammo.as_mut()
            && *left < *cap
        {
            *left = if sponsor { *left + 1 } else { *cap };
        }
    }
    for it in s.gear.artifacts.iter_mut().filter(|i| worn(i)) {
        it.broken = false;
        it.condition = fixed;
    }
}

/// Тяга U станции «стрелять по кораблям» без сдвига её генератора: та же U, что берут сутки
/// станции в звезде без игрока ([`station_draws`]).
pub(crate) fn station_fire_roll(s: &Ship) -> f64 {
    let mut rng = ShipRng(s.ai.rng);
    station_prefix(s, &mut rng);
    rng.unit()
}

/// Тяги своей логики станции до такта магазина: ремонт, выбор целей орудиям, у базы `CB` дома —
/// цикл похищений и переставление, предложение спутника;
/// недельный такт магазина — `station_tact.rs`. У пиратской базы после целей орудий — рост запаса узлов (п. 4,
/// [`pirate_nodes_cap`]).
/// Итог — смена предложения зонда: тип и зерно (состояние ГПСЧ сразу после тяги типа), дом базы
/// `CB`, прибавка запаса узлов и цели орудий.
fn station_draws(
    v: &crate::ai::view::View,
    s: &Ship,
    before: &StationBefore,
    player_star: bool,
    rng: &mut ShipRng,
) -> (
    Option<(i32, u32)>,
    crate::teleport::CbHome,
    i32,
    crate::targets::Aims,
) {
    let w = v.w;
    station_service_due(&w.rules.balance.economy.market, rng);
    let aims = w.station_aims(
        v,
        before
            .modules
            .as_deref()
            .or(before.sale.as_deref())
            .unwrap_or(s),
        player_star,
        rng,
    );
    let nodes = pirate_nodes_cap(w, s).map_or(0, |cap| rng.int(0, cap));
    let home = w.cb_home_draws(before.sale.as_deref().unwrap_or(s), rng);
    (
        (rng.int(1, w.rules.balance.economy.market.probe_cycle) == 1)
            .then(|| (w.probe_type(rng), rng.0)),
        home,
        nodes,
        aims,
    )
}

/// Рост запаса узлов пиратской базы: верх тяги
/// `I[0, Round(250 / м)]` ГПСЧ станции или `None` — тяги нет. Условия (без тяг): хоть одна серия доминаторов не разбита,
/// `N mod 60 = 0`, «дней без игрока» базы > 30, запас < `max(500, опыт игрока div 10)` и запас < `200 / м`; `м` —
/// длительность событий рынка по уровню сложности с индексом 7. Правило «узлы у пиратов» рост не читает. Игрок партии —
/// игрок скриптов (первый вошедший).
fn pirate_nodes_cap(w: &World, s: &Ship) -> Option<i32> {
    let population = &w.rules.balance.population;
    if w.station_kind(s.id) != "PB" {
        return None;
    }
    let open = [8, 9, 10]
        .iter()
        .any(|&i| w.ai.boss_turns.get(i).copied().unwrap_or(0) == 0);
    let m = duration_mult(&w.rules.balance.economy.duration, level(w, 7));
    let exp = crate::scripts::script_player(w)
        .and_then(|id| w.ships.get(&id))
        .map_or(0, |p| p.ai.exp.max(0));
    let stock = i64::from(s.ai.nodes);
    (open
        && w.day.is_multiple_of(population.node_days)
        && s.ai.no_player_days > population.node_absence
        && stock < population.node_floor.max(exp / population.node_exp)
        && (stock as f64) < population.node_threshold / m)
        .then(|| rd(population.node_target / m))
}

/// Сутки одной планеты; `p` — копия планеты, `w` — мир для новостей и порождения кораблей.
/// Суточное −1 главной пиратской: доли звёзд без своей фракции под пиратами `Дп` и
/// под коалицией `Дк` — `Round(n / всех звёзд · 100)`; проход 1 — `Дп > 2·Дк` и `Дп > 10`, проход 2 — `Дп > 4·Дк` и
/// `Дп > 20`, оба — пока коалиция не разбита. Проход — рейнджеры галактики по порядку, кроме «вне рейтинга», пиратов
/// (владелец 7) и сидящих в тюрьме: отношение главной к рейнджеру −1 (правило
/// планеты: без обаяния, зажим). Тяг нет.
fn main_pirate_hate(p: &mut Planet, w: &World) {
    if w.coalition_beaten() {
        return;
    }
    let all = w.stars.len().max(1) as f64;
    let share = |side: u8| {
        let n = w
            .stars
            .values()
            .filter(|st| !st.ai.faction && st.ai.control[0] == side)
            .count();
        rd(n as f64 / all * 100.0)
    };
    let (dp, dk) = (share(SIDE_PIRATES), share(SIDE_COALITION));
    let passes = usize::from(
        dp > w.rules.balance.economy.market.pirate_dominance * dk
            && dp > w.rules.balance.economy.market.pirate_low,
    ) + usize::from(
        dp > w.rules.balance.economy.market.pirate_strong * dk
            && dp > w.rules.balance.economy.market.pirate_high,
    );
    for _ in 0..passes {
        for (i, id) in w.ai.ranger_ids.iter().enumerate() {
            let Some(s) = w.ships.get(id) else {
                continue;
            };
            if s.ai.unrated || s.owner == OWNER_PIRATES || s.ai.jailed() {
                continue;
            }
            if let Some(r) = p.ai.relations.get_mut(i) {
                *r = r.saturating_sub(1);
            }
        }
    }
}

/// Отношения планеты к рейнджерам после революции: каждому рейнджеру рейтинга — по новому правлению
/// и главной карьере, обычным правилом планеты.
fn revolution_relations(w: &World, relations: &mut [u8], government: u8) {
    /// Правление × карьера: торговец, пират, воин.
    const SHIFT: [[i32; 3]; 5] = [
        [-30, 30, 0],
        [-40, 20, 20],
        [-10, 0, 10],
        [10, -20, 0],
        [15, -30, 0],
    ];
    let row = SHIFT[usize::from(government.min(4))];
    for (id, r) in w.ai.ranger_ids.iter().zip(relations) {
        let Some(s) = w.ships.get(id).filter(|s| !s.ai.unrated) else {
            continue;
        };
        let mut delta = match crate::gov::main_career(s) {
            "Trader" => row[0],
            "Pirate" => row[1],
            _ => row[2],
        };
        if delta > 0 {
            let charm = f64::from(crate::ai::buy::skill_of(w, s, 4).max(0));
            delta += crate::speed::round_even(
                charm * f64::from(delta) * w.rules.balance.authority.charm,
            ) as i32;
        }
        *r = (i32::from(*r) + delta).clamp(0, 100) as u8;
    }
}

fn planet_day(p: &mut Planet, sd: &StarDay, held: &[i32; GOODS], w: &mut World) -> Vec<GearItem> {
    let mut rng = ShipRng(p.ai.rng);
    // Что ушло из магазина при недельном обновлении.
    let mut gone = Vec::new();
    let size = f64::from(p.size);
    let race = p.race.clamp(0, 4) as usize;
    let econ = &mut p.econ;
    let tech_of = |w: &World, e: &PlanetEcon| {
        tech_rate(&w.rules.balance.economy, size, e.economy, race, sd.tech4)
    };
    let no_spawn = p.ai.flags & 0b100 != 0;
    if p.owner == OWNER_EMPTY {
        // Необитаемая: ни рынка, ни населения, ни денег.
    } else if sd.faction {
        // Звезда со своей фракцией: только технология с вероятностью 70 %; тяги зерна нет.
        if rng.unit() < w.rules.balance.economy.market.faction_tech {
            let r = tech_of(w, econ);
            tech_day_with(&w.rules.balance.economy, econ, r, &mut rng);
        }
        p.ai.rng = rng.0;
        return gone;
    } else if p.owner == OWNER_DOMINATORS {
        // Доминаторская: товар и деньги обнуляются, цены стоят; технология с
        // вероятностью 70 %; `U < 0,2` — недельное обновление магазина той же процедурой, что у жилой; проверка порождения доминатора; взлёт при враждебных.
        for m in &mut econ.market {
            m.count = 0;
        }
        econ.money = 0;
        if rng.unit() < w.rules.balance.economy.market.dom_tech {
            let r = tech_of(w, econ);
            tech_day_with(&w.rules.balance.economy, econ, r, &mut rng);
        }
        if rng.unit() < w.rules.balance.economy.market.dom_shop {
            gone = crate::ai::shop_week::weekly_shop(w, p, sd.day, &mut rng);
        }
        if !no_spawn {
            w.dominator_birth(p, &mut rng);
        }
        w.dominator_takeoff(p);
    } else if (0..=4).contains(&p.owner) || p.owner == OWNER_PIRATES {
        let pirate = p.owner == OWNER_PIRATES;
        population_day(&w.rules.balance.economy.market, econ, size);
        if !pirate
            && (i64::from(sd.day) + i64::from(p.seed))
                .rem_euclid(w.rules.balance.economy.market.event_period)
                == 0
            // (б) — готовый счёт звезды по виду «доминатор»: только обычный космос, рождённый у прежней планеты — сразу
            // +1.
            && w.stars.get(&p.star).is_none_or(|s| s.ai.ship_counts[0] == 0)
            && sd.days_without_player >= w.rules.balance.economy.market.event_gap
            && !p.ai.main_pirate
            && p.ai.flags & 0b1000 == 0
            && (!sd.visible || w.ai.news.len() < w.rules.balance.economy.market.event_limit)
        {
            let gov = econ.government.min(4);
            // (д2): ветка с видом новости, уже стоящим в списке видимого созвездия, не срабатывает — проверяется
            // следующая.
            let blocked = |kind: u8| sd.visible && w.ai.news.contains(&kind);
            match pick_event(
                &w.rules.balance.economy,
                sd.day,
                p.seed,
                econ.economy,
                race,
                gov,
                blocked,
            ) {
                Pick::None => {}
                Pick::Revolution => {
                    let (new, cand) = revolution(&w.rules.balance.economy, gov, race, &mut rng);
                    revolution_events(
                        &w.rules.balance.economy.market,
                        &mut econ.market,
                        cand,
                        &sd.bounds,
                        sd.event_days,
                    );
                    econ.government = new;
                    revolution_relations(w, &mut p.ai.relations, new);
                    if sd.news {
                        let subs = [("Star", w.star_name(p.star)), ("Planet", p.name.clone())];
                        let key = format!("GalaxyNews.Planet.Revolution.{new}");
                        w.galaxy_news(
                            REVOLUTION_NEWS,
                            &key,
                            (sd.day as i32 / 10).wrapping_mul(p.seed),
                            &subs,
                            false,
                        );
                    }
                }
                Pick::Branch(i) => {
                    let br = &BRANCHES[i];
                    for &k in br.scarcity {
                        scarcity_with(
                            &w.rules.balance.economy.market,
                            &mut econ.market[k],
                            &sd.bounds[k],
                            Some(sd.event_days),
                        );
                    }
                    for &k in br.surplus {
                        surplus_with(
                            &w.rules.balance.economy.market,
                            &mut econ.market[k],
                            &sd.bounds[k],
                            Some(sd.event_days),
                        );
                    }
                    if sd.news {
                        let subs = [("Star", w.star_name(p.star)), ("Planet", p.name.clone())];
                        let off = (sd.day as i32 / 10).wrapping_mul(p.seed);
                        w.galaxy_news(br.news, br.key, off, &subs, false);
                    }
                }
            }
        }
        let mode = p.ai.flags & 0b11;
        if sd.has_player && mode != 1 && mode != 2 {
            let mp = MarketPlanet {
                race,
                gov: usize::from(econ.government.min(4)),
                econ: usize::from(econ.economy.min(2)),
                size,
                pirate,
            };
            market_day(
                &w.rules.balance.economy,
                &mut econ.market,
                &mp,
                &sd.bounds,
                held,
                &mut rng,
            );
        }
        money_day(&w.rules.balance.economy.market, econ);
        let dr = &w.spawn_draws(p.star, sd.constellation, sd.in_space);
        if !pirate {
            // Хвост жилой планеты: проверки рейнджера, торговца, пирата — U при своих
            // условиях, воина — всегда, при успехе — порождение; затем технология без тяги.
            if !p.ai.main_pirate && !no_spawn {
                w.coalition_births(p, &mut rng, dr);
            }
            let econ = &mut p.econ;
            let r = tech_of(w, econ);
            tech_day_with(&w.rules.balance.economy, econ, r, &mut rng);
            // Недельное обновление магазина и гарнизон.
            gone = crate::ai::shop_week::weekly_shop(w, p, sd.day, &mut rng);
            crate::ai::shop_week::garrison_day(w, p, sd.day, &mut rng);
        } else {
            let main = p.ai.main_pirate;
            if dr.keller {
                if !no_spawn {
                    w.dominator_birth(p, &mut rng);
                }
                let econ = &mut p.econ;
                let r = tech_of(w, econ);
                tech_day_with(&w.rules.balance.economy, econ, r, &mut rng);
                for _ in w
                    .ships
                    .in_star(p.star)
                    .filter(|s| s.owner == OWNER_DOMINATORS && !s.hyper && s.planet == Some(p.id))
                {
                    if rng.unit() < w.rules.balance.economy.market.pirate_change {
                        econ.government = rng.int(0, 4) as u8;
                    }
                }
            } else if !dr.keller_away && !no_spawn {
                // Проверки появления пирата клана, воина пиратов и торговца и порождение.
                w.pirate_planet_births(p, &mut rng, dr);
            }
            // У главной пиратской технология растёт при любом `U` (тяга — всегда).
            if rng.unit() < w.rules.balance.economy.market.pirate_tech || main {
                let econ = &mut p.econ;
                let r = tech_of(w, econ);
                tech_day_with(&w.rules.balance.economy, econ, r, &mut rng);
            }
            if rng.unit() < w.rules.balance.economy.market.pirate_shop || main {
                gone = crate::ai::shop_week::weekly_shop(w, p, sd.day, &mut rng);
            }
        }
    }
    // Последняя тяга суток: с вероятностью 1 % зерно планеты — текущее состояние генератора.
    if rng.unit() < w.rules.balance.economy.market.seed_change {
        p.seed = rng.0 as i32;
    }
    p.ai.rng = rng.0;
    gone
}

/// Расчёт станции между двумя группами покупателей в обратном списке звезды.
/// Результат сначала видят следующие покупатели, затем он один раз записывается в мир.
pub(crate) struct StationTurn {
    /// Генератор станции после общей части суток.
    pub(crate) after_common: u32,
    hull_hp: Option<i32>,
    market_before: Option<[MarketSlot; GOODS]>,
    /// Входы такта магазина, который может отменить код ремонта.
    shop_before: Option<(u32, u32, Vec<GearItem>)>,
    pub(crate) rng: u32,
    market: Option<[MarketSlot; GOODS]>,
    tact: Option<crate::station_tact::Tact>,
    probe: Option<(i32, u32)>,
    home: crate::teleport::CbHome,
    nodes: i32,
    aims: crate::targets::Aims,
}

/// Состояние для ранних решений станции, если позже сменилось снаряжение.
#[derive(Default)]
struct StationBefore {
    modules: Option<Box<Ship>>,
    sale: Option<Box<Ship>>,
    deals: Vec<crate::ai::trade::GoodsDeal>,
}

/// Станция после ремонта, покупки и модулей ([`World::station_prepared`]).
struct Prepared {
    ship: Ship,
    before: StationBefore,
    /// Уничтоженное: снятое при покупке и истраченные модули.
    gone: Vec<GearItem>,
    /// Снаряжение сменилось — показатели пересчитать.
    refit: bool,
}

impl World {
    /// Идут ли сутки станции: не в гипере и не в сутки прихода.
    pub(crate) fn station_due(&self, s: &Ship) -> bool {
        !s.hyper && s.market.is_some() && s.ai.teleport_day != self.day
    }

    /// Генератор станции после общей части её суток ([`World::station_common_day`]).
    fn station_after_common(&self, s: &mut Ship) -> u32 {
        let mut rng = ShipRng(self.station_after_repair(s));
        if self.tank_leaks(s) {
            rng.unit();
        }
        if s.planet.is_none() && s.docked.is_none() {
            rng.real(0.1, 0.3);
        }
        rng.0
    }

    /// Общая часть суток корабля у станции: ремонт дроидом, утечка сломанного бака, в
    /// космосе — `F[0,1; 0,3]` износа артефактов. Идёт каждые сутки, и под управлением скрипта.
    fn station_common_day(&mut self, id: ShipId) {
        // Раскладка: надето то же, но события «снял» и «надел» идут.
        self.rewear_events(id);
        // Раскладка кончается полным пересчётом; скорость дня уже посчитана.
        if let Some(s) = self.ships.get(&id) {
            let measures = self.measure_ship(s);
            self.ships.get_mut(&id).expect("станция есть").ai.measures = Some(measures);
        }
        self.common_ship_day(id);
    }

    /// Общая часть суток станции и дрона без раскладки: ремонт дроидом, утечка
    /// бака, износ артефактов, сглаженные скорости.
    pub(crate) fn common_ship_day(&mut self, id: ShipId) {
        self.repair_by_droid(id);
        let Some(s) = self.ships.get(&id) else { return };
        let mut rng = ShipRng(s.ai.rng);
        let loss = if self.tank_leaks(s) {
            crate::gal_events::leaked(&self.rules.balance.attrition, rng.unit())
        } else {
            0
        };
        let mut wear = None;
        if s.planet.is_none() && s.docked.is_none() {
            let x = rng.real(0.1, 0.3);
            wear = crate::wear::wears_artifacts(s).then_some(x);
        }
        // Сглаженные скорости — как у всех: у станции новой галактики своя начинается с 0 и растёт
        // к расчётной.
        let speeds = crate::ai::smooth_speeds(&crate::ai::view::View::light(self), s);
        let Some(s) = self.ships.get_mut(&id) else {
            return;
        };
        (s.ai.smooth_speed, s.ai.enemy_speed) = speeds;
        s.ai.rng = rng.0;
        if loss > 0 {
            for t in (s.gear.equipment.iter_mut())
                .filter(|i| i.kind == crate::speed::TANK && i.installed)
            {
                t.fuel = t.fuel.saturating_sub(loss);
            }
        }
        if let Some(x) = wear {
            self.wear_artifacts(id, x);
        }
    }

    /// Враг станции числится в другой звезде или его нет; корабль в
    /// гипере уже числится в звезде назначения, ушедший в гарнизон — в звезде своей планеты.
    pub(crate) fn station_enemy_gone(&self, s: &Ship) -> bool {
        s.ai.enemy != 0 && self.enemy_star(s.ai.enemy) != Some(s.star)
    }

    /// Звезда, за которой числится корабль `id`, стоящий и в гарнизоне: ссылка «враг» ведёт и к нему.
    pub(crate) fn enemy_star(&self, id: ShipId) -> Option<StarId> {
        let guard = || self.garrison.values().flatten().find(|g| g.id == id);
        self.ships.get(&id).or_else(guard).map(|e| e.star)
    }

    /// Сутки станции до целей орудиям, магазина и рынка, без своих тяг: ветка «раз в ≈ 60 суток»
    /// (`I[1, 60]` подсматривается от `after_common`, тянет её [`station_draws`]) — ремонт, перезарядка, при правиле
    /// `RuinsUseShop` (байт 33) и не у «спонсора модернизации» — покупка из своего магазина и ещё раз ремонт; затем у
    /// базы клана — микромодули трюма, уже и на купленное. Недельный такт видит магазин после этого. Ничего не
    /// меняется — `None`.
    fn station_prepared(
        &self,
        v: &crate::ai::view::View,
        s: &Ship,
        after_common: u32,
    ) -> Option<Prepared> {
        use crate::shipcmd::implant::MODULE;
        let service = station_service_due(
            &self.rules.balance.economy.market,
            &mut ShipRng(after_common),
        );
        let modules = self.station_kind(s.id) == "CB"
            && (s.gear.equipment.iter()).any(|m| m.kind == MODULE && !m.installed);
        let overloaded = |s: &Ship| s.market.is_some() && crate::ai::items::free_space(s) < 0;
        if !service && !modules && v.hook(s).is_none() && !overloaded(s) {
            return None;
        }
        let mut ship = s.clone();
        let mut gone = Vec::new();
        let mut refit = false;
        if service {
            let mend = |s: &mut Ship| {
                station_service_with(&self.rules.balance, &self.ai.custom_weapons, s);
            };
            mend(&mut ship);
            if self.rule_on(33) && !s.ai.sponsored {
                let v = crate::ai::view::View::light(self);
                let before = ship.gear.equipment.clone();
                if crate::ai::buy::station_buy(&v, &mut ship).is_some() {
                    refit = true;
                    let kept = |i: &GearItem| ship.gear.equipment.iter().any(|x| x.id == i.id);
                    gone.extend(before.into_iter().filter(|i| !kept(i)));
                    mend(&mut ship);
                }
            }
        }
        let mut before = StationBefore::default();
        if modules {
            before.modules = Some(Box::new(ship.clone()));
        }
        if v.hook(&ship).is_some() {
            ship.ai.pickups = crate::ai::items::pickup_list(v, &ship);
        }
        if modules {
            let used = self.cb_modules(&mut ship);
            refit |= !used.is_empty();
            gone.extend(used);
        }
        if overloaded(&ship) {
            use crate::ai::shop::Seller;
            let seller = ship.clone();
            let log = std::mem::take(&mut ship.ai.wear_log);
            let trade = crate::ai::overload::sell_at(v, &mut ship, Seller::Station(&seller), None);
            ship.ai.wear_log = log;
            if let (Some(t), Some(market)) = (trade, &mut ship.market) {
                before.deals = t.log;
                for (slot, sold) in market.iter_mut().zip(t.stock) {
                    slot.count = slot.count.saturating_add(sold);
                }
            }
            // События уничтожения исполняет общий проход станции при записи.
            for it in seller.gear.equipment.iter().chain(&seller.gear.artifacts) {
                if !ship
                    .gear
                    .equipment
                    .iter()
                    .chain(&ship.gear.artifacts)
                    .any(|g| g.id == it.id)
                {
                    gone.push(it.clone());
                }
            }
            before.sale = Some(Box::new(seller));
            refit = true;
        }
        Some(Prepared {
            ship,
            gone,
            refit,
            before,
        })
    }

    /// Микромодули трюма базы клана, без тяг: сначала на своё
    /// снаряжение — наибольшая выгода > 0 ([`World::best_cargo_module`]), затем оставшиеся по порядку — на первый
    /// подходящий предмет магазина, без проверки выгоды и места. Итог — истраченные модули.
    fn cb_modules(&self, s: &mut Ship) -> Vec<GearItem> {
        use crate::shipcmd::implant::MODULE;
        let mut used = Vec::new();
        while let Some((mi, k, item)) = self.best_cargo_module(s) {
            s.gear.equipment[k] = item;
            used.push(s.gear.equipment.remove(mi));
        }
        let v = crate::ai::view::View::light(self);
        while let Some((mi, k, pos)) = (s.gear.equipment.iter().enumerate())
            .filter(|(_, m)| m.kind == MODULE && !m.installed)
            .find_map(|(mi, m)| {
                let pos = usize::try_from(m.mm?.index.checked_sub(1)?).ok()?;
                let k = s.shop.iter().position(|it| self.module_fits(m, it))?;
                Some((mi, k, pos))
            })
        {
            let it = &mut s.shop[k];
            crate::ai::buy::install(&v, it, pos, &self.rules.shop.modules[pos]);
            if it.kind == HULL {
                it.hp = it.hp.min(it.size);
            }
            used.push(s.gear.equipment.remove(mi));
        }
        used
    }

    /// Обычный ход без ИИ, например при прокрутке без решений кораблей.
    pub(crate) fn station_turns(&mut self, sid: StarId) {
        if !self.stars.contains_key(&sid) {
            return;
        }
        let mut stations: Vec<_> = self
            .ships
            .in_star(sid)
            .filter(|s| self.station_due(s))
            .map(|s| (s.list_pos, s.id))
            .collect();
        stations.sort_unstable();
        for (_, id) in stations.into_iter().rev() {
            self.run_station_turn(id, None, false);
        }
    }

    fn plan_station(
        &self,
        v: &crate::ai::view::View,
        s: &Ship,
        before: &StationBefore,
        after_common: u32,
        galaxy: u32,
        next_id: u32,
    ) -> StationTurn {
        let mut rng = ShipRng(after_common);
        let (probe, home, nodes, aims) =
            station_draws(v, s, before, self.is_player_star(s.star), &mut rng);
        // Недельный такт магазина до рынка, режимы 1 и 3 отключают такт.
        let tact = self.station_tact_at(s, &mut rng, galaxy, next_id);
        let mut market = s.market;
        if let Some(m) = market.as_mut().filter(|_| !matches!(s.ai.shop_mode, 1 | 2)) {
            station_day(
                &self.rules.balance.economy,
                m,
                s.ship_type,
                s.race.clamp(0, 4) as usize,
                &self.price_bounds(),
                &mut rng,
            );
        }
        StationTurn {
            after_common,
            market_before: s.market,
            hull_hp: s
                .gear
                .equipment
                .iter()
                .find(|i| i.kind == HULL)
                .map(|i| i.hp),
            shop_before: tact.as_ref().map(|_| (galaxy, next_id, s.shop.clone())),
            rng: rng.0,
            market,
            tact,
            probe,
            home,
            nodes,
            aims,
        }
    }

    /// Учитываем предложения уже ходивших кораблей. Более поздние видят и новый рынок,
    /// и новый магазин, и состояния обоих генераторов, и поход с вылетом. Под управлением скрипта и
    /// у стоящей — только общая часть суток, итога нет.
    pub(crate) fn preview_station(
        v: &mut crate::ai::view::View<'_>,
        id: ShipId,
    ) -> Option<StationTurn> {
        let mut s = v.ship(id)?.clone();
        // Дроид ходит раньше покупки и модулей: модуль корпуса меняет его вес, а с ним — повреждён ли он.
        let common = v.w.station_after_common(&mut s);
        if s.planet.is_some() || s.docked.is_some() || v.w.script_holds(id) {
            s.ai.rng = common;
            v.put(s);
            return None;
        }
        if v.w.cb_ages(&s) {
            s.ai.station_age = s.ai.station_age.saturating_add(1);
        }
        s.shop.retain(|it| !v.shop_taken(it.id));
        if v.w.station_enemy_gone(&s) {
            s.ai.enemy = 0;
        }
        let mut before = StationBefore::default();
        if let Some(p) = v.w.station_prepared(v, &s, common) {
            s = p.ship;
            before = p.before;
        }
        let turn =
            v.w.plan_station(v, &s, &before, common, v.galaxy_rng(), v.next_item_id());
        s.ai.rng = turn.rng;
        crate::targets::set_aims(&mut s, &turn.aims);
        s.market = turn.market;
        if let Some(t) = &turn.tact {
            v.set_galaxy_rng(t.galaxy);
            v.set_item_counter(t.next_id);
            s.shop = t.shop.clone();
        }
        if turn.probe.is_some() && s.ai.probe_offer.is_none() {
            v.set_item_counter(v.next_item_id().wrapping_add(1));
        }
        // Приказ и звезда перелёта, которые дают ветки «база дома», в прогноз не идут.
        if turn.home == crate::teleport::CbHome::Stay {
            v.w.station_end(&mut s);
        }
        v.put(s);
        Some(turn)
    }

    /// Сутки станции на её месте среди кораблей звезды: общая часть, затем своя логика — если
    /// станция не под управлением скрипта.
    pub(crate) fn apply_station_turn(&mut self, id: ShipId, plan: Option<StationTurn>) {
        self.run_station_turn(id, plan, true);
    }

    fn run_station_turn(&mut self, id: ShipId, plan: Option<StationTurn>, aiming: bool) {
        self.station_ended.insert(id);
        self.station_common_day(id);
        if !self.script_holds(id) {
            self.station_own_turn(id, plan, aiming);
        }
    }

    /// Своя логика станции после общей части суток, с возрастом базы `CB` и концом суток — походом и вылетом.
    pub(crate) fn station_own_turn(&mut self, id: ShipId, plan: Option<StationTurn>, aiming: bool) {
        // Севшая или пристыкованная — взлёт, и сутки кончены.
        if self
            .ships
            .get(&id)
            .is_some_and(|s| s.planet.is_some() || s.docked.is_some())
        {
            self.give_order(
                id,
                Order {
                    kind: OrderKind::TakeOff,
                    ..Order::none()
                },
            );
            return;
        }
        self.cb_age_day(id);
        let Some(s) = self.ships.get(&id) else { return };
        // Враг, который числится в другой звезде, снимается.
        if self.station_enemy_gone(s)
            && let Some(s) = self.ships.get_mut(&id)
        {
            s.ai.enemy = 0;
        }
        // Ремонт, покупка из своего магазина, микромодули базы клана — до недельного такта магазина.
        let prepared = (self.ships.get(&id))
            .and_then(|s| self.station_prepared(&crate::ai::view::View::light(self), s, s.ai.rng));
        let mut before = StationBefore::default();
        if let Some(p) = prepared {
            before = p.before;
            self.ships.insert(id, p.ship);
            if p.refit {
                self.refresh_without_slots(id);
            }
            for it in &p.gone {
                self.destroyed_gear(it);
            }
            if let Some(seller) = &before.sale {
                self.npc_deal_events(id, seller, None, &before.deals);
            }
        }
        let Some(s) = self.ships.get(&id) else { return };
        // Обработчик ремонта мог создать предмет, изменить магазин или сдвинуть генератор.
        // Цели орудий — часть суток станции только при ИИ: прокрутка без решений целей не назначает.
        let turn = plan
            .filter(|t| {
                t.after_common == s.ai.rng
                    && t.market_before == s.market
                    && t.hull_hp
                        == s.gear
                            .equipment
                            .iter()
                            .find(|i| i.kind == HULL)
                            .map(|i| i.hp)
                    && t.shop_before.as_ref().is_none_or(|(galaxy, next, shop)| {
                        *galaxy == self.ai.rng && *next == self.ai.next_item_id && *shop == s.shop
                    })
            })
            .unwrap_or_else(|| {
                let v = crate::ai::view::View::new(self);
                self.plan_station(&v, s, &before, s.ai.rng, self.ai.rng, self.ai.next_item_id)
            });
        let StationTurn {
            rng,
            market,
            tact,
            probe,
            home,
            nodes,
            aims,
            ..
        } = turn;
        if aiming {
            self.ai.aimed.insert(id);
        }
        let mut gone = Vec::new();
        if let Some(t) = tact {
            self.ai.rng = t.galaxy;
            self.ai.next_item_id = self.ai.next_item_id.max(t.next_id);
            if let Some(s) = self.ships.get_mut(&id) {
                s.shop = t.shop;
            }
            gone = t.gone;
        }
        if let Some(s) = self.ships.get_mut(&id) {
            s.market = market;
            s.ai.rng = rng;
            if aiming {
                crate::targets::set_aims(s, &aims);
            }
            s.ai.nodes =
                s.ai.nodes
                    .saturating_add(nodes.clamp(0, i32::from(u16::MAX)) as u16);
        }
        // Код уничтоженного (событие 40) видит станцию после этих её суток: его правки рынка, целей и генератора остаются.
        for it in &gone {
            self.destroyed_gear(it);
        }
        self.cb_home_apply(id, home);
        // Смена предложения зонда: тот же номер предмета; предложения нет (станция без сейва) — новый номер.
        if let Some((t, seed)) = probe {
            let pid = self
                .ships
                .get(&id)
                .and_then(|s| s.ai.probe_offer.as_ref().map(|p| p.id));
            let pid = pid.unwrap_or_else(|| self.take_item_id());
            self.set_probe_offer(id, t, seed, pid);
        }
        self.station_day_end(id);
    }
}

/// Выбор изобретения без модов.
pub fn next_invention(e: &mut PlanetEcon, rng: &mut ShipRng) {
    next_invention_with(&crate::balance::Economy::default(), e, rng);
}
/// Сутки изобретений без модов.
pub fn tech_day(e: &mut PlanetEcon, rate: f64, rng: &mut ShipRng) {
    tech_day_with(&crate::balance::Economy::default(), e, rate, rng);
}
