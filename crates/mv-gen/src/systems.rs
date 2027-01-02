//! Этап 2а генератора: содержимое систем — имена и виды звёзд, планеты целиком (устройство,
//! правление, экономика, изобретения, рынок, магазин, поверхность, находки), астероиды, дом игрока и звезда Террона,
//! имена планет. Скрытие созвездия 20 — отдельно.
//!
//! Генераторы: `Г` — галактики (зерно планеты, серия корпуса в магазине, зерно транклюкатора, имена планет);
//! `С` — системный (вид звезды, вид орудия магазина, вид снаряжения в находках); `З` — звезды; `П` — планеты. Одна
//! лишняя или недостающая тяга `Г` или `С` сбивает всё дальше, поэтому каждая планета повторяется целиком.

use crate::data::{Data, PlanetTemplate};
use crate::geom::{self, contains};
use crate::layout::{Layout, STARS};
use mv_core::Rng;
use mv_world::Asteroid;
use mv_world::ai::rng::ShipRng;
use mv_world::ai::shop::{GEAR_BLOCKS, OFFER_HULL, weapon_candidates_for};
use mv_world::ai::view::View;
use mv_world::econ::{next_invention_with, rd, remap};
use mv_world::model::{GearItem, PlanetEcon};
use mv_world::shopdata::{ShopTables, pick_series_with};

/// Владельцы: 0…4 — расы, 6 — никто (необитаема), 7 — пираты.
pub const OWNER_NONE: u8 = 6;
pub const OWNER_PIRATES: u8 = 7;
/// Звёзд пиратов: 70 — главная пиратская, 71 — пиратская.
const PIRATE_MAIN_STAR: usize = 70;
const PIRATE_STAR: usize = 71;
/// Шагов движения астероида при создании.
const ROCK_STEPS: usize = 301;
/// Множитель времени этих шагов: вместе около 30 суток полёта.
const ROCK_TIME_SCALE: f32 = 20.0;

#[derive(Clone, Debug)]
pub struct Rules {
    pub asteroid_mod: Option<i32>,
    /// Доли аграрных, смешанных, промышленных планет.
    pub planet_weights: (i32, i32, i32),
    /// `ExtraInventions`.
    pub extra_inventions: i32,
    /// Сложность технологии (индекс 4).
    pub tech_difficulty: u8,
    /// «Старт в центре».
    pub center_start: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            asteroid_mod: None,
            planet_weights: (1, 1, 1),
            extra_inventions: 0,
            tech_difficulty: 0,
            center_start: false,
        }
    }
}

impl Rules {
    pub fn from_party(r: &[u8]) -> Self {
        if r.first() != Some(&1) || r.len() < 16 {
            return Self::default();
        }
        Self {
            asteroid_mod: Some(i32::from(r[6])),
            planet_weights: (i32::from(r[13]), i32::from(r[14]), i32::from(r[15])),
            extra_inventions: i32::from(r[8]),
            tech_difficulty: 0,
            center_start: r.get(28) == Some(&1),
        }
    }
}

/// Входы этапа 2а.
pub struct Input<'a> {
    pub data: &'a Data,
    pub shop: &'a ShopTables,
    /// Раса игрока 0…4.
    pub race: u8,
    pub rules: Rules,
    /// Запас товаров галактики `Z` по видам — для рынка и товаров в находках.
    pub stock: [i32; 8],
}

use mv_world::moons::Orbit;
pub use mv_world::moons::Sat;

/// Предмет магазина при создании: вид 42…50, номер орудия, серия корпуса, уровень, размер.
#[derive(Clone, Debug, Default)]
pub struct ShopItem {
    /// Производитель в момент создания планеты, до смены сторон.
    pub owner: u8,
    pub kind: u8,
    pub weapon: u8,
    pub hull_type: u8,
    pub series: i32,
    pub level: i32,
    pub size: i32,
}

impl ShopItem {
    /// Первый магазин. Серия уже выбрана, улучшений и модулей нет.
    pub fn make(&self, v: &View, id: u32) -> GearItem {
        if self.kind == OFFER_HULL {
            let mut hull = mv_world::birth::hull_item(
                v,
                self.hull_type,
                self.level,
                self.size,
                self.owner,
                self.series,
                id,
            );
            hull.installed = false;
            hull
        } else {
            mv_world::loot::equipment_with(
                (&v.w.rules.shop, &v.w.rules.balance.economy),
                self.kind,
                self.weapon,
                self.level,
                self.size,
                self.owner,
                id,
            )
        }
    }
}

/// Состояния генераторов планеты (П), системного (С) и галактики (Г) там, где на необитаемую кладутся находки, и после
/// них. Сами предметы создаёт мир ([`mv_world::World::newgame_finds`]): генератор только проходит их тяги.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindsAt {
    pub start: [u32; 3],
    pub end: [u32; 3],
}

/// Планета после этапа 2а.
#[derive(Clone, Debug, Default)]
pub struct GPlanet {
    pub star: usize,
    pub k: usize,
    pub seed: i32,
    /// Состояние генератора планеты после создания.
    pub rng: u32,
    pub name: String,
    pub owner: u8,
    pub race: u8,
    pub main_pirate: bool,
    pub template: Option<usize>,
    pub radius: i32,
    pub graph: String,
    pub surface: [i32; 3],
    pub ring: u8,
    pub orbit: i32,
    pub speed: f32,
    pub angle: i32,
    pub spin: i32,
    pub spin_step: i32,
    pub sats: Vec<Sat>,
    pub government: u8,
    pub economy: u8,
    pub population: u32,
    pub money: u32,
    pub econ: PlanetEcon,
    pub market: [i32; 8],
    pub shop: Vec<ShopItem>,
    pub probe_orbits: i32,
    /// У необитаемой — где начались и кончились тяги находок.
    pub finds: Option<FindsAt>,
    pub system_draws: u64,
}

impl GPlanet {
    /// Полный шаг прогресса изобретений.
    fn extra_invention(&mut self, data: &Data, difficulty: u8, p: &mut ShipRng) {
        let rate = mv_world::econ::tech_rate(
            &data.economy,
            f64::from(self.radius),
            self.economy,
            usize::from(self.race.min(4)),
            i32::from(difficulty),
        );
        self.econ.invention_points = data.generation.invention_start;
        mv_world::econ::tech_day_with(&data.economy, &mut self.econ, rate, p);
    }

    fn inhabited(&self) -> bool {
        self.owner != OWNER_NONE
    }

    /// Шаблон, который планета занимает при выборе соседних: у главной пиратской своего нет, но занятым
    /// считается номер 0.
    fn busy_template(&self) -> Option<usize> {
        if self.main_pirate {
            Some(0)
        } else {
            self.template
        }
    }
}

/// Астероид: графика и состояние.
#[derive(Clone, Debug)]
pub struct GAsteroid {
    pub graph: String,
    /// Положение, скорость, масса, минералы — после перерождения и 301 шага движения.
    pub rock: Asteroid,
}

/// Звезда после этапа 2а.
#[derive(Clone, Debug, Default)]
pub struct GStar {
    pub name: String,
    pub kind: Option<usize>,
    pub graph: String,
    pub radius: i32,
    pub safe_radius: i32,
    pub damage_radius: i32,
    pub bg: u8,
    /// Номера планет в общем списке, по порядку звезды.
    pub planets: Vec<usize>,
    pub dominator_series: i32,
    pub asteroids: Vec<GAsteroid>,
    pub rng: u32,
}

/// Итог этапа 2а.
#[derive(Clone, Debug)]
pub struct Systems {
    pub(crate) generation: mv_world::balance::Generation,
    pub stars: Vec<GStar>,
    pub planets: Vec<GPlanet>,
    pub home_star: Option<usize>,
    pub home_planet: Option<usize>,
    pub terron_star: Option<usize>,
    pub galaxy: ShipRng,
    pub system: Rng,
    pub kind_draw: Vec<Option<u64>>,
    /// Тяг системного генератора на этапе 2а.
    pub system_draws: u64,
    /// Транклюкаторов в находках: их корабли-дроны берут номера кораблей 1…k до игрока.
    pub tranclucators: u32,
}

/// «Дробь по зерну» `ДЗ = f32(((s mod 1000) + 1) / 1000)` — без сдвига.
fn dz(r: &ShipRng) -> f64 {
    f64::from((f64::from(r.0 % 1000 + 1) / 1000.0) as f32)
}

/// `RI(a, b)` системного генератора.
fn ri(s: &mut Rng, a: i32, b: i32) -> i32 {
    a + s.below((b - a + 1) as u32) as i32
}

/// «Положить на поверхность»: клетка, столбец, строка — три тяги `П`.
fn put(p: &mut ShipRng, cells: i32) {
    p.int(1, cells.max(1));
    p.int(0, 13);
    p.int(0, 6);
}

/// Только транклюкатор тянет зерно дрона. Пустой пул не занимает клетки.
fn put_treasure(
    pool: &mv_world::loot::TreasurePool,
    z: u32,
    g: &mut ShipRng,
    p: &mut ShipRng,
    cells: i32,
) -> bool {
    let Some(drone) = pool.drone(z) else {
        return false;
    };
    if drone {
        g.int(100_000, i32::MAX);
    }
    put(p, cells);
    drone
}

struct Gen<'a> {
    inp: &'a Input<'a>,
    lay: &'a Layout,
    g: ShipRng,
    s: Rng,
    /// Тяг системного генератора на этапе 2а.
    s_draws: u64,
    kind_draw: Vec<Option<u64>>,
    stars: Vec<GStar>,
    planets: Vec<GPlanet>,
    tranclucators: u32,
}

/// Первый подходящий шаблон после `q` по кругу: не солнечный (`Style = 1, …`), подходящего размера и не
/// занятый рядом. Без радиуса — обрубок описания (мод `NotSoMiniIcons` правит одну картинку у планет, полные описания
/// которых — в другом моде): планета вышла бы с диском посадки 0, и на неё не сесть; берётся, только если других нет.
/// Подходящих нет — за второй круг годен любой не солнечный, а нет и таких (набор мода) — любой.
fn next_template(
    t: &[PlanetTemplate],
    mut q: usize,
    skip: impl Fn(&PlanetTemplate) -> bool,
    used: impl Fn(usize) -> bool,
) -> usize {
    let n = t.len();
    let whole = t.iter().any(|tp| tp.radius > 0);
    let solar =
        |tp: &PlanetTemplate| tp.style.is_some_and(|(a, _)| a == 1) || (whole && tp.radius <= 0);
    let mut steps = 0;
    loop {
        q = (q + 1) % n;
        steps += 1;
        if solar(&t[q]) && steps <= 2 * n {
            continue;
        }
        // У мода может не быть подходящего размера. После полного круга допускаем любой размер.
        if skip(&t[q]) && steps <= n {
            continue;
        }
        if steps < n && used(q) {
            continue;
        }
        return q;
    }
}

impl Gen<'_> {
    /// `RI(a, b)` системного генератора со счётом тяг.
    fn sri(&mut self, a: i32, b: i32) -> i32 {
        self.s_draws += 1;
        ri(&mut self.s, a, b)
    }

    fn star_xy(&self, i: usize) -> [f32; 2] {
        [self.lay.stars[i].x, self.lay.stars[i].y]
    }

    /// Вид звезды: Террона — `Terron`, звезда 2 — `04`, иначе взвешенно по `Priority` среди видов фона (С).
    fn star_kind(&mut self, i: usize, terron: bool) -> Option<usize> {
        let kinds = &self.inp.data.star_kinds;
        if terron {
            return kinds.iter().position(|k| k.name == "Terron");
        }
        if i == 2 {
            return kinds.iter().position(|k| k.name == "04");
        }
        let style = self.inp.data.style_star(self.stars[i].bg).to_string();
        let cand: Vec<usize> = (0..kinds.len())
            .filter(|&k| style.contains(kinds[k].name.as_str()))
            .collect();
        let total: i32 = cand.iter().map(|&k| kinds[k].priority).sum();
        if total <= 0 {
            return None;
        }
        self.kind_draw[i] = Some(self.s_draws);
        let mut v = self.sri(0, total - 1);
        for &k in &cand {
            v -= kinds[k].priority;
            if v < 0 {
                return Some(k);
            }
        }
        cand.last().copied()
    }

    /// Созвездие, в чьих треугольниках лежит звезда (первое по списку).
    fn star_constellation(&self, i: usize) -> Option<usize> {
        let p = self.star_xy(i);
        self.lay
            .consts
            .iter()
            .position(|c| c.triangles.iter().any(|t| contains(t, p)))
    }

    /// Обитаемых с расой `r` и необитаемых в галактике (созданных до этой планеты).
    fn same_kind(&self, inhabited: bool, race: u8) -> usize {
        self.planets
            .iter()
            .filter(|q| {
                if inhabited {
                    q.inhabited() && q.race == race
                } else {
                    !q.inhabited()
                }
            })
            .count()
    }

    /// Шаблон.
    fn template(&self, p: &mut ShipRng, star: usize, k: usize, inhabited: bool, race: u8) -> usize {
        let t = &self.inp.data.planet_templates;
        let n = t.len();
        let s = self.same_kind(inhabited, race);
        let prev_r = self.stars[star]
            .planets
            .last()
            .map(|&q| self.planets[q].radius);
        let here = self.star_xy(star);
        let near_stars: Vec<usize> = (0..self.stars.len())
            .filter(|&j| {
                let q = self.star_xy(j);
                let (dx, dy) = (here[0] - q[0], here[1] - q[1]);
                j == star || dx * dx + dy * dy < self.inp.data.generation.template_squared
            })
            .collect();
        let used = |q: usize| {
            near_stars.iter().any(|&j| {
                self.stars[j]
                    .planets
                    .iter()
                    .any(|&pl| self.planets[pl].busy_template() == Some(q))
            })
        };
        let skip = |tp: &PlanetTemplate| {
            if s == 0 {
                tp.radius > self.inp.data.generation.template_small
            } else if s == 1 && inhabited {
                tp.radius < self.inp.data.generation.template_large
            } else if k > 0 {
                prev_r
                    .is_some_and(|r| (tp.radius - r).abs() < self.inp.data.generation.template_gap)
            } else {
                false
            }
        };
        next_template(t, p.int(0, n as i32 - 1) as usize, skip, used)
    }

    /// Изобретения при создании.
    fn inventions(&self, p: &mut ShipRng, promotions: u32) -> PlanetEcon {
        let cfg = &self.inp.data.generation;
        let mut e = PlanetEcon {
            inventions: [1; 20],
            invention_current: 0,
            invention_points: 0.0,
            research_ceiling: cfg.ceiling,
            ..PlanetEcon::default()
        };
        // Повышение без потолка 8, очки 0, сразу выбор следующего; подъёма потолка нет — шаг ещё 0, и `next_invention`
        // его не двигает.
        for _ in 0..promotions {
            let cur = usize::from(e.invention_current).min(19);
            e.inventions[cur] += 1;
            e.invention_points = 0.0;
            next_invention_with(&self.inp.data.economy, &mut e, p);
        }
        e.research_ceiling = p.int(cfg.ceiling_min, cfg.ceiling_max) as u8;
        e.research_step = p.int(cfg.step_min, cfg.step_max) as u8;
        e
    }

    /// Правление: `I[0, 4]`, затем `x = I[0, 100]` и пороги расы — наибольшее с порогом ≤ x.
    fn government(&self, p: &mut ShipRng, race: u8) -> u8 {
        let first = p.int(0, 4) as u8;
        let x = p.int(0, 100);
        let thr = &self.inp.data.economy.revolution_threshold[usize::from(race.min(4))];
        (0..5u8)
            .rev()
            .find(|&c| thr[usize::from(c)] <= x)
            .unwrap_or(first)
    }

    fn economy(&self, p: &mut ShipRng) -> u8 {
        // Все три доли 0 — каждая 1.
        let (a, m, i) = match self.inp.rules.planet_weights {
            (0, 0, 0) => (1, 1, 1),
            w => w,
        };
        let x = p.int(1, a + m + i);
        if x <= a {
            0
        } else if x <= 2 * a {
            1
        } else {
            2
        }
    }

    /// Рынок: по товару `I[Z div 2, Z]`.
    fn market(&self, p: &mut ShipRng) -> [i32; 8] {
        let cfg = &self.inp.data.generation;
        std::array::from_fn(|k| {
            let z = self.inp.stock[k];
            p.int(z / cfg.stock_divisor, z)
        })
    }

    fn shop(&mut self, p: &mut ShipRng, pl: &GPlanet) -> Vec<ShopItem> {
        let cfg = &self.inp.data.generation;
        let mut out = Vec::new();
        let inv = |i: usize| i32::from(pl.econ.inventions[i]);
        let race = pl.race.min(4);
        for _ in 0..p.int(1, cfg.shop_hulls) {
            let x = p.int(0, 5) as u8;
            let series = pick_series_with(
                (self.inp.shop, &self.inp.data.economy.market),
                &mut self.g,
                race,
                x,
                0,
                1,
                100,
            );
            let level = p.int(1, inv(0));
            let size = p.int(cfg.shop_hull_min, cfg.shop_hull_max);
            out.push(ShopItem {
                // Даже у пиратов корпус изготовлен расой планеты без признака пиратской сборки.
                owner: race,
                kind: OFFER_HULL,
                hull_type: x,
                series,
                level,
                size,
                ..ShopItem::default()
            });
        }
        for (i, block) in GEAR_BLOCKS.iter().enumerate() {
            let kind = 43 + i as u8;
            let base = self
                .inp
                .shop
                .item_avg_size
                .get(*block)
                .copied()
                .unwrap_or(40.0);
            let n = if kind == 44 {
                p.int(1, cfg.shop_engines)
            } else {
                p.int(1, cfg.shop_gear)
            };
            for _ in 0..n {
                let level = p.int(1, inv(1 + i));
                let size = p.int(rd(base * cfg.shop_size_min), rd(base * cfg.shop_size_max));
                out.push(ShopItem {
                    owner: pl.owner,
                    kind,
                    level,
                    size,
                    ..ShopItem::default()
                });
            }
        }
        let l7 = inv(7);
        let cand = weapon_candidates_for(&self.inp.data.economy.weapon_level, false, false, l7);
        for _ in 0..p.int(cfg.shop_weapons, l7 + cfg.shop_weapons) {
            let v = self.sri(1, 100_000);
            let w = cand[(v as usize) % cand.len().max(1)];
            let base = self.weapon_base(w);
            let level = p.int(1, l7);
            let size = p.int(rd(base * cfg.shop_size_min), rd(base * cfg.shop_size_max));
            out.push(ShopItem {
                owner: pl.owner,
                kind: 50,
                weapon: w,
                level,
                size,
                ..ShopItem::default()
            });
        }
        out
    }

    fn weapon_base(&self, w: u8) -> f64 {
        self.inp
            .shop
            .item_avg_size
            .get(&format!("Weapon.{w}"))
            .copied()
            .unwrap_or(30.0)
    }

    /// Цена находки — общая функция А мира, владелец 6 — множитель 1.
    fn find_price(&self, kind: u8, weapon: u8, size: i32, level: i32) -> i32 {
        mv_world::loot::equipment_with(
            (self.inp.shop, &self.inp.data.economy),
            kind,
            weapon,
            level,
            size,
            6,
            0,
        )
        .price as i32
    }

    /// Находки на необитаемой: тяги `П` (и `Г` у транклюкатора, `С` у снаряжения).
    fn finds(&mut self, p: &mut ShipRng, pl: &GPlanet) {
        let cfg = &self.inp.data.generation;
        let cells: i32 = pl.surface.iter().sum();
        if cells <= cfg.find_cells {
            return;
        }
        let r = f64::from(pl.radius);
        // Артефакты.
        let n = p.int(
            1,
            rd(remap(r, cfg.radius_min, cfg.radius_max, 1.0, cfg.art_limit)),
        );
        for _ in 0..n {
            if dz(p) < cfg.art_skip {
                continue;
            }
            let z = (767 + p.int(1, cfg.treasure_roll)) as u32;
            if put_treasure(&self.inp.data.treasures, z, &mut self.g, p, cells) {
                self.tranclucators += 1;
            }
        }
        // Микромодули.
        let n = p.int(
            1,
            rd(remap(
                r,
                cfg.radius_min,
                cfg.radius_max,
                1.0,
                cfg.module_limit,
            )),
        );
        for _ in 0..n {
            if dz(p) < cfg.module_skip {
                continue;
            }
            p.int(0, cfg.module_max);
            put(p, cells);
        }
        // Цистерны.
        let n = rd(remap(
            r,
            cfg.radius_min,
            cfg.radius_max,
            cfg.tank_min,
            cfg.tank_max,
        ));
        for a in 0..n {
            if a > 0 && dz(p) < cfg.tank_skip {
                continue;
            }
            let cap = p.int(cfg.tank_fuel_min, cfg.tank_fuel_max);
            p.int(0, cap);
            put(p, cells);
        }
        // Снаряжение и орудия.
        let top = p.int(cfg.tech_min, cfg.tech_max);
        let t = p.int(1, top);
        let n = rd(remap(
            r,
            cfg.radius_min,
            cfg.radius_max,
            cfg.gear_min,
            cfg.gear_max,
        ));
        for a in 0..n {
            if a > 0 && dz(p) < cfg.gear_skip {
                continue;
            }
            for probe in 1..=cfg.last {
                let (kind, weapon) = if p.int(1, cfg.gear_roll) > cfg.gear_cut {
                    let lo = (t - 1).max(1);
                    let hi = (t + cfg.extra_level).min(8);
                    let cand: Vec<u8> = (1..=12u8)
                        .filter(|&k| {
                            (lo..=hi).contains(&i32::from(
                                self.inp.data.economy.weapon_level[usize::from(k - 1)],
                            ))
                        })
                        .collect();
                    let w = if cand.is_empty() {
                        1
                    } else {
                        cand[(p.0 as usize) % cand.len()]
                    };
                    (50u8, w)
                } else {
                    (42 + self.sri(1, 7) as u8, 0)
                };
                let base = if kind == 50 {
                    self.weapon_base(weapon)
                } else {
                    self.inp
                        .shop
                        .item_avg_size
                        .get(GEAR_BLOCKS[usize::from(kind - 43)])
                        .copied()
                        .unwrap_or(40.0)
                };
                let size = p.int(rd(base * cfg.find_size_min), rd(base * cfg.find_size_max));
                let level = p.int(1, cfg.find_level);
                let price = self.find_price(kind, weapon, size, level);
                if price < cfg.price_first
                    || (probe >= cfg.third && price < cfg.price_third)
                    || (probe >= cfg.fourth && price < cfg.price_fourth)
                    || probe == cfg.last
                {
                    break;
                }
            }
            put(p, cells);
        }
        // Товары: все части ложатся в одну клетку — состояние после товара = запомненное + «положить».
        let n = rd(remap(
            r,
            cfg.radius_min,
            cfg.radius_max,
            cfg.goods_min,
            cfg.goods_max,
        ));
        for a in 0..n {
            if a >= cfg.guaranteed && dz(p) < cfg.goods_skip {
                continue;
            }
            let kind = p.int(0, 7) as usize;
            let z = self.inp.stock[kind];
            let cnt = p.int(
                (z / cfg.goods_divisor).max(1),
                rd(remap(
                    r,
                    cfg.radius_min,
                    cfg.radius_max,
                    f64::from(z / cfg.goods_small),
                    f64::from(z / cfg.goods_large),
                )),
            );
            let saved = *p;
            if cnt < cfg.goods_split {
                p.int(1, cfg.goods_small_parts);
            } else {
                p.int(1, cfg.goods_large_parts);
            }
            *p = saved;
            put(p, cells);
        }
    }

    /// Графика спутника вида `kind` — имя блока `Data.SE.Sputnik` с этим номером (`19…21` — `Mars0`, `Mars1`, `Moon`).
    fn sputnik_graph(&self, kind: i32) -> String {
        let name = usize::try_from(kind)
            .ok()
            .and_then(|i| self.inp.data.sputniks.get(i).cloned())
            .unwrap_or_else(|| format!("{kind:02}"));
        format!("Sputnik.{name}")
    }

    /// Кольцо.
    fn ring(&self, p: &mut ShipRng, star: usize, r: i32, inhabited: bool) -> u8 {
        let cfg = &self.inp.data.generation;
        let prev: Vec<u8> = self.stars[star]
            .planets
            .iter()
            .map(|&q| self.planets[q].ring)
            .filter(|&x| x != 0)
            .collect();
        if prev.len() > 1 {
            return 0;
        }
        let e = prev.last().copied().unwrap_or(0);
        if p.unit() < cfg.inhabited_ring
            && r > cfg.ring_radius
            && ![1, 4, 5].contains(&e)
            && inhabited
        {
            let mut x = 0;
            for _ in 0..cfg.ring_tries {
                x = p.int(1, 9);
                if [1, 4, 5].contains(&x) {
                    break;
                }
            }
            return x as u8;
        }
        if p.unit() < cfg.large_ring && r > cfg.ring_radius {
            return if [21, 22].contains(&e) {
                0
            } else {
                p.int(21, 22) as u8
            };
        }
        if inhabited && r > cfg.other_radius && p.unit() < cfg.other_ring {
            return if (1..=9).contains(&e) {
                0
            } else {
                p.int(1, 9) as u8
            };
        }
        0
    }

    /// Общая часть: у «Солнца» правление и экономика заданы.
    fn common(&mut self, p: &mut ShipRng, pl: &mut GPlanet, sun: bool) {
        let cfg = &self.inp.data.generation;
        let r = f64::from(pl.radius);
        if !sun {
            pl.government = self.government(p, if pl.inhabited() { pl.race } else { 0 });
            pl.economy = self.economy(p);
            pl.population = rd(remap(
                r,
                cfg.radius_min,
                cfg.radius_max,
                cfg.population_min,
                cfg.population_max,
            )) as u32;
        }
        // Число повышений — по полю расы планеты: у обычной необитаемой раса 0 (5 повышений), у необитаемых планет
        // Солнца — люди.
        let promotions = cfg.promotions()[usize::from(pl.race.min(4))];
        pl.econ = self.inventions(p, promotions);
        pl.market = self.market(p);
        pl.money = rd(remap(
            r,
            cfg.radius_min,
            cfg.radius_max,
            cfg.money_min,
            cfg.money_max,
        )) as u32;
        if pl.inhabited() {
            pl.shop = self.shop(p, pl);
        }
        pl.probe_orbits = rd(remap(
            r,
            cfg.radius_min,
            cfg.radius_max,
            cfg.orbits_min,
            cfg.orbits_max,
        )) + i32::from(dz(p) < cfg.orbit_first)
            + i32::from(dz(p) < cfg.orbit_second);
        if !pl.inhabited() {
            let now = |w: &Self, p: &ShipRng| [p.0, w.s.seed(), w.g.0];
            let start = now(self, p);
            self.finds(p, pl);
            pl.finds = Some(FindsAt {
                start,
                end: now(self, p),
            });
        }
        for _ in 0..=self.inp.rules.extra_inventions {
            pl.extra_invention(self.inp.data, self.inp.rules.tech_difficulty, p);
        }
    }

    /// Планета «Солнца».
    fn sun_planet(&mut self, star: usize, k: usize, seed: i32) -> GPlanet {
        let cfg = &self.inp.data.generation;
        let mut p = ShipRng(seed as u32);
        let mut pl = GPlanet {
            star,
            k,
            seed,
            race: 2,
            ..GPlanet::default()
        };
        pl.name = self
            .inp
            .data
            .names("Solar")
            .get(k)
            .cloned()
            .unwrap_or_default();
        pl.speed =
            ((p.int(1, 1) * 2 - 1) as f32) * (cfg.orbit_speed - k as f32 / cfg.orbit_divisor);
        pl.angle = p.int(0, 359);
        let t = self
            .inp
            .data
            .planet_templates
            .iter()
            .position(|t| t.style == Some((1, k as i32 + 1)));
        pl.template = t;
        if let Some(t) = t {
            let tp = &self.inp.data.planet_templates[t];
            pl.radius = tp.radius;
            pl.surface = tp.space;
            pl.graph = format!("Planet.{}", tp.name);
        }
        pl.spin = cfg.sun_spin + (3 * k as i32 + 47) % cfg.sun_range;
        pl.spin_step = -1;
        let prev = self.stars[star].planets.last().map(|&q| &self.planets[q]);
        let sys = self.stars[star].radius;
        pl.orbit = match (k, prev) {
            (0, _) | (_, None) => pl.radius + sys + cfg.sun_first,
            (_, Some(q)) => {
                let base = q.orbit + q.radius + pl.radius + cfg.sun_gap;
                if k >= 3 {
                    base + rd(cfg.sun_extra - remap(k as f64, 1.0, 6.0, 0.0, cfg.sun_extra))
                } else {
                    base
                }
            }
        };
        let (owner, gov, econ, pop) = match k {
            0 => (OWNER_NONE, 0, 0, 0),
            1 => (
                2,
                4,
                0,
                rd(remap(
                    f64::from(pl.radius),
                    cfg.venus_radius_min,
                    cfg.venus_radius_max,
                    cfg.venus_min,
                    cfg.venus_max,
                )) as u32,
            ),
            2 => (2, 4, 2, cfg.earth),
            3 => (2, 1, 2, cfg.mars),
            4 => (OWNER_NONE, 0, 0, 0),
            5 => (OWNER_NONE, 3, 1, cfg.saturn),
            _ => (OWNER_NONE, 0, 0, 0),
        };
        pl.owner = owner;
        pl.government = gov;
        pl.economy = econ;
        pl.population = pop;
        let n = match k {
            2 | 6 => 1,
            3 => 2,
            4 => 4,
            _ => 0,
        };
        for j in 0..n {
            let (kind, graph) = match k {
                2 => (21, "Sputnik.Moon".into()),
                3 => (19 + j, format!("Sputnik.Mars{j}")),
                _ => {
                    let v = p.int(0, 21);
                    (v, self.sputnik_graph(v))
                }
            };
            let angle = if k == 2 { 180. } else { p.int(0, 360) as f32 };
            let step = if k == 2 {
                cfg.moon_step
            } else {
                1. + p.unit() as f32
            };
            let timer = if k == 4 {
                p.int(cfg.satellite_timer, cfg.jupiter_timer)
            } else {
                cfg.satellite_timer
            };
            let tilt = if k == 2 {
                cfg.moon_tilt
            } else {
                p.int(cfg.tilt_min, cfg.tilt_max) as f32
            };
            let rot = match k {
                2 => cfg.moon_rotation,
                6 => p.int(1, 359) as f32,
                _ => p.int(cfg.rotation_min, cfg.rotation_max) as f32,
            };
            let size = match k {
                2 => (cfg.moon_small, cfg.moon_large),
                3 => (cfg.sun_small, cfg.mars_large),
                4 => (
                    cfg.sun_small,
                    rd(remap(p.unit(), 0., 1., cfg.jupiter_min, cfg.jupiter_max)),
                ),
                _ => (
                    cfg.sun_small,
                    rd(remap(p.unit(), 0., 1., cfg.remote_min, cfg.remote_max)),
                ),
            };
            let r = f64::from(pl.radius);
            let orbit = rd(remap(
                f64::from(j),
                0.,
                3.,
                cfg.sun_orbit_min * r,
                cfg.sun_orbit_max * r,
            ));
            let state = Orbit {
                tilt,
                rot,
                step,
                timer,
                radius: orbit,
                size,
                spin: 1,
            }
            .state(j);
            pl.sats.push(Sat {
                kind,
                graph,
                angle,
                state,
                orbit,
            });
        }
        if k == 5 {
            pl.ring = 22;
        }
        self.common(&mut p, &mut pl, true);
        pl.rng = p.0;
        pl
    }

    /// Обычная планета.
    fn planet(&mut self, star: usize, k: usize, n: i32, h: i32, seed: i32) -> GPlanet {
        let cfg = &self.inp.data.generation;
        let mut p = ShipRng(seed as u32);
        let mut pl = GPlanet {
            star,
            k,
            seed,
            ..GPlanet::default()
        };
        // Владелец и раса.
        if h > 3 {
            if h == 10 && k == 1 {
                pl.owner = OWNER_PIRATES;
                pl.race = 2;
                pl.main_pirate = true;
            } else if h == 11 && k < 5 {
                pl.owner = OWNER_PIRATES;
                pl.race = k as u8;
            } else {
                pl.owner = OWNER_NONE;
            }
        } else {
            let here: Vec<&GPlanet> = self.stars[star]
                .planets
                .iter()
                .map(|&q| &self.planets[q])
                .collect();
            let c = here.iter().filter(|q| q.inhabited()).count() as i32;
            let inhabited = if h == c {
                false
            } else {
                n - k as i32 <= h - c || p.unit() < cfg.inhabited || (star < 5 && k == 0)
            };
            if inhabited {
                let num = self.star_constellation(star);
                let mut race = match num {
                    Some(0 | 6) => 0,
                    Some(1 | 5) => 1,
                    Some(2 | 7) => 2,
                    Some(3 | 8) => 3,
                    Some(4 | 9) => 4,
                    _ => p.int(0, 4) as u8,
                };
                let num = num.map_or(i64::MAX, |v| v as i64);
                if (c > 0 || num > 4) && (p.unit() < cfg.other_race || num > 9) && star > 4 {
                    // «Занятые» — разные владельцы планет звезды кроме необитаемых; счёт — все планеты галактики с
                    // владельцем.
                    let mut owners: Vec<u8> = here
                        .iter()
                        .filter(|q| q.owner != OWNER_NONE)
                        .map(|q| q.owner)
                        .collect();
                    owners.sort_unstable();
                    owners.dedup();
                    let count = |o: u8| self.planets.iter().filter(|q| q.owner == o).count();
                    let mut best: Option<(usize, u8)> = None;
                    for o in 0..5u8 {
                        if owners.len() == 2 && !owners.contains(&o) {
                            continue;
                        }
                        let v = count(o);
                        if best.is_none_or(|(b, _)| v < b) {
                            best = Some((v, o));
                        }
                    }
                    if let Some((_, o)) = best {
                        race = o;
                    }
                }
                pl.owner = race;
                pl.race = race;
            } else {
                pl.owner = OWNER_NONE;
            }
        }
        if pl.owner == OWNER_PIRATES {
            let q = if pl.main_pirate { 0 } else { k + 1 };
            pl.name = self
                .inp
                .data
                .names("PirateClan")
                .get(q)
                .cloned()
                .unwrap_or_default();
        }
        let prev_i = self.stars[star].planets.last().copied();
        let sys = self.stars[star].radius;
        if pl.main_pirate {
            pl.speed =
                ((p.int(0, 1) * 2 - 1) as f32) * (cfg.orbit_speed - k as f32 / cfg.orbit_divisor);
            pl.angle = p.int(0, 359);
            pl.radius = cfg.special_radius;
            pl.graph = "Ruins.RG".into();
            pl.spin = p.int(cfg.spin_min, cfg.spin_max);
            pl.spin_step = p.int(0, 1) * 2 - 1;
            pl.orbit = prev_i.map_or(cfg.special_radius + sys + cfg.first_gap, |q| {
                self.planets[q].orbit + self.planets[q].radius + cfg.special_radius + cfg.planet_gap
            });
        } else {
            let t = self.template(&mut p, star, k, pl.inhabited(), pl.race);
            let tp = &self.inp.data.planet_templates[t];
            pl.template = Some(t);
            pl.radius = tp.radius;
            pl.surface = tp.space;
            pl.graph = format!("Planet.{}", tp.name);
            pl.ring = self.ring(&mut p, star, pl.radius, pl.inhabited());
            pl.orbit = match prev_i {
                None => pl.radius + sys + cfg.first_gap,
                Some(q) => {
                    let q = &self.planets[q];
                    q.orbit
                        + q.radius
                        + pl.radius
                        + cfg.planet_gap
                        + rd(cfg.planet_extra - remap(k as f64, 1.0, 6.0, 0.0, cfg.planet_extra))
                }
            };
            pl.speed =
                ((p.int(0, 1) * 2 - 1) as f32) * (cfg.orbit_speed - k as f32 / cfg.orbit_divisor);
            pl.angle = p.int(0, 359);
            pl.spin = p.int(cfg.spin_min, cfg.spin_max);
            pl.spin_step = p.int(0, 1) * 2 - 1;
            let prev = prev_i.map(|q| self.planets[q].clone());
            pl.sats = mv_world::moons::satellites_with(
                &self.inp.data.generation,
                &mut p,
                i32::from(pl.ring),
                pl.radius,
                pl.inhabited(),
                prev.as_ref().is_some_and(|x| !x.sats.is_empty()),
                |kind| self.sputnik_graph(kind),
            );
        }
        self.common(&mut p, &mut pl, false);
        pl.rng = p.0;
        pl
    }

    /// Астероиды звезды: генератор звезды.
    fn asteroids(&self, z: &mut ShipRng, star: usize) -> Vec<GAsteroid> {
        let cfg = &self.inp.data.generation;
        let pairs = self.inp.data.style_asteroid(self.stars[star].bg);
        if pairs.is_empty() {
            return vec![];
        }
        let (color, variants) = pairs[z.int(0, pairs.len() as i32 - 1) as usize].clone();
        let m = self
            .inp
            .rules
            .asteroid_mod
            .map_or(1.0, |a| 0.5 + f64::from(a) * 0.0625);
        let mut count = rd(f64::from(z.int(cfg.asteroids_min, cfg.asteroids_max)) * m);
        if self.lay.stars[star].constellation == 19 {
            count += cfg.hidden_asteroids;
        }
        let mut out: Vec<GAsteroid> = Vec::new();
        let mut used: Vec<i32> = Vec::new();
        for _ in 0..count {
            let mut v = 0;
            for _ in 0..cfg.rock_tries {
                v = z.int(0, variants - 1);
                if !used.contains(&v) {
                    break;
                }
            }
            used.push(v);
            // Перерождение при диаметре карты 0 — 7 тяг звезды; затем 301 шаг движения с множителем времени
            // 20, без тяг.
            let graph = format!("Asteroid.{color}{v:02}");
            let mut rock = Asteroid {
                id: 0,
                graph: graph.clone(),
                px: 0.0,
                py: 0.0,
                vx: 0.0,
                vy: 0.0,
                mass: 0.0,
                minerals: 0,
                world: None,
            };
            rock.respawn(z, 0.0);
            for _ in 0..ROCK_STEPS {
                rock.step(ROCK_TIME_SCALE);
            }
            out.push(GAsteroid { graph, rock });
        }
        out
    }

    /// «Старт в центре»: звезда с наименьшей оценкой `d²(Ц, з) − 10·жилых(з) − 0,25·d²(Т, з)` (всё в `f32`)
    /// среди звёзд с двумя и больше планетами расы игрока; начальная — прежняя домашняя, замена — только при строго
    /// меньшей оценке. Новая домашняя планета — первая планета звезды с владельцем — расой игрока. `None` — дом прежний.
    fn center_start(&self, home: usize, terron: usize, race: u8) -> Option<(usize, usize)> {
        let cfg = &self.inp.data.generation;
        let d2 = |a: [f32; 2], b: [f32; 2]| {
            let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
            dx * dx + dy * dy
        };
        let center = [145.0f32 * 0.5, 100.0f32 * 0.5];
        let t = self.star_xy(terron);
        let score = |z: usize| {
            let lived = self.stars[z]
                .planets
                .iter()
                .filter(|&&q| self.planets[q].owner != OWNER_NONE)
                .count() as f32;
            d2(center, self.star_xy(z))
                - cfg.inhabited_weight * lived
                - cfg.terron_weight * d2(t, self.star_xy(z))
        };
        let mine = |z: usize| {
            self.stars[z]
                .planets
                .iter()
                .filter(|&&q| self.planets[q].owner == race)
                .count()
        };
        let (mut best, mut best_score) = (home, score(home));
        for z in 0..STARS {
            if z == terron || z == best || mine(z) < cfg.home_planets {
                continue;
            }
            let v = score(z);
            if v < best_score {
                (best, best_score) = (z, v);
            }
        }
        if best == home {
            return None;
        }
        let planet = self.stars[best]
            .planets
            .iter()
            .copied()
            .find(|&q| self.planets[q].owner == race)?;
        Some((best, planet))
    }

    /// Поиск дома игрока и звезды Террона после звезды `i`.
    fn find_home(&self, i: usize, race: u8) -> Option<(usize, usize, usize)> {
        let mine: Vec<usize> = self.stars[i]
            .planets
            .iter()
            .copied()
            .filter(|&q| self.planets[q].inhabited() && self.planets[q].race == race)
            .collect();
        let home = *mine.get(1)?;
        let here = self.star_xy(i);
        let edge = |j: usize| {
            let q = self.star_xy(j);
            let (a, b) = ((145.0 - q[0]).min(q[0]), (100.0 - q[1]).min(q[1]));
            a * a + b * b
        };
        let mut best: Option<(i32, f32, usize)> = None;
        for j in i + 1..STARS {
            let d = geom::idist(here, self.star_xy(j));
            let e = edge(j);
            if best.is_none_or(|(bd, be, _)| d > bd || (d == bd && e < be)) {
                best = Some((d, e, j));
            }
        }
        Some((i, home, best?.2))
    }
}

/// Этап 2а по итогу этапа 1 (`lay` — генераторы галактики и системный продолжаются оттуда).
pub fn stage2a(inp: &Input, lay: &Layout) -> Systems {
    let mut ctx = Gen {
        inp,
        lay,
        g: lay.galaxy,
        s: lay.system.clone(),
        s_draws: 0,
        kind_draw: vec![None; STARS],
        stars: lay
            .stars
            .iter()
            .map(|z| GStar {
                bg: z.bg,
                rng: z.seed as u32,
                ..GStar::default()
            })
            .collect(),
        planets: Vec::new(),
        tranclucators: 0,
    };
    let names = &inp.data.star_names;
    let mut home: Option<(usize, usize, usize)> = None;
    for i in 0..STARS {
        let terron = home.is_some_and(|(_, _, t)| t == i);
        if terron {
            ctx.stars[i].bg = 71;
        }
        ctx.stars[i].name = names.get(i % 73).cloned().unwrap_or_default();
        let kind = ctx.star_kind(i, terron);
        if let Some(k) = kind {
            let sk = &inp.data.star_kinds[k];
            let st = &mut ctx.stars[i];
            st.kind = Some(k);
            st.graph = sk.graph.clone();
            st.radius = sk.radius;
            st.safe_radius = sk.safe_radius;
            st.damage_radius = sk.damage_radius;
        }
        let mut z = ShipRng(ctx.stars[i].rng);
        let (n, h) = match i {
            2 => (7, 0),
            0 | 1 | 3 | 4 => (6, 3),
            PIRATE_MAIN_STAR => (3, 10),
            PIRATE_STAR => (5, 11),
            _ => {
                let n = z.int(
                    inp.data.generation.planets_min,
                    inp.data.generation.planets_max,
                );
                let mut h = rd(f64::from(
                    n / inp.data.generation.settled_population + z.int(0, 1),
                ));
                if f64::from(h)
                    > f64::from(inp.data.generation.settled_share * n)
                        / inp.data.generation.settled_scale
                {
                    h = rd(f64::from(inp.data.generation.settled_share * n)
                        / inp.data.generation.settled_scale);
                }
                (n, h.min(inp.data.generation.settled_maximum))
            }
        };
        for k in 0..n as usize {
            let seed = ctx.g.int(100_000, i32::MAX);
            let before = ctx.s_draws;
            let mut pl = if i == 2 {
                ctx.sun_planet(i, k, seed)
            } else {
                ctx.planet(i, k, n, h, seed)
            };
            pl.system_draws = ctx.s_draws - before;
            ctx.planets.push(pl);
            let id = ctx.planets.len() - 1;
            ctx.stars[i].planets.push(id);
        }
        ctx.stars[i].dominator_series = z.int(0, 2);
        ctx.stars[i].asteroids = ctx.asteroids(&mut z, i);
        ctx.stars[i].rng = z.0;
        if home.is_none() {
            home = ctx.find_home(i, inp.race);
        }
    }
    // Последняя звезда получает имя звезды Террона по её номеру.
    if let Some((_, _, t)) = home {
        ctx.stars[STARS - 1].name = names.get(t % 73).cloned().unwrap_or_default();
    }
    // Имена планет.
    let mut lists: Vec<(String, Vec<String>)> = inp.data.planet_names.clone();
    for i in 0..STARS {
        for &q in &ctx.stars[i].planets.clone() {
            if !ctx.planets[q].name.is_empty() {
                continue;
            }
            let section = match ctx.planets[q].owner {
                0 => "Maloc",
                1 => "Peleng",
                2 => "People",
                3 => "Fei",
                4 => "Gaal",
                _ => "None",
            };
            let Some(list) = lists.iter_mut().find(|(n, _)| n == section).map(|(_, l)| l) else {
                continue;
            };
            ctx.planets[q].name = if list.is_empty() {
                format!("Звезда-{q}")
            } else if i < 5 {
                list.remove(0)
            } else {
                let x = ctx.g.int(0, list.len() as i32 - 1) as usize;
                list.remove(x)
            };
        }
    }
    // «Старт в центре»: после имён планет, без тяг; звезда Террона остаётся прежней.
    if inp.rules.center_start
        && let Some((h, _, t)) = home
        && let Some((star, planet)) = ctx.center_start(h, t, inp.race)
    {
        home = Some((star, planet, t));
    }
    Systems {
        generation: inp.data.generation.clone(),
        stars: ctx.stars,
        planets: ctx.planets,
        home_star: home.map(|h| h.0),
        home_planet: home.map(|h| h.1),
        terron_star: home.map(|h| h.2),
        galaxy: ctx.g,
        system: ctx.s,
        kind_draw: ctx.kind_draw,
        system_draws: ctx.s_draws,
        tranclucators: ctx.tranclucators,
    }
}
