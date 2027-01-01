//! `CreatePlanet(звезда [, радиус])` — новая необитаемая планета: своя процедура,
//! короче генерации галактики и с другими тягами.
//!
//! Генераторы: **Г** — ГПСЧ галактики (`World::ai.rng`, одна тяга — зерно); **С** — системный ГПСЧ игры: в партии его
//! состояние в сейв не пишется, у движка — свой явный ГПСЧ мира `ai.sys_rng`, он же тянет вид
//! снаряжения находок; **П** — ГПСЧ новой планеты (зерно), его состояние после создания — генератор планеты.
//!
//! Шаги: номер и зерно; владелец 6, раса 0, имя `New Planet`; шаблон `Data.SE.Planet` (тяга С, у «Солнца» `Style = 1` —
//! снова); кольцо (одна тяга U); орбита за последней планетой звезды, скорость, угол, вращение, шаг; спутники как у
//! необитаемой; анархия, смешанная экономика, население; изобретения (5 повышений), потолок и шаг; рынок от запаса
//! галактики; деньги; орбиты зонда; находки; отношения к рейнджерам (строка малоков таблицы 8×8); вставка в список галактики (в конец) и
//! звезды (по радиусу).
//!
//! Решения движка: звезда без планет — ошибка скрипта;
//! с радиусом, равным орбите последней планеты, планета встаёт в конец списка звезды.

use super::Host;
use crate::ai::rng::ShipRng;
use crate::ai::shop::{GEAR_BLOCKS, OFFER_WEAPON};
use crate::custom_weapons::{FREE, Pool};
use crate::econ::{OWNER_EMPTY, next_invention_with, rd, remap};
use crate::model::*;
use mv_core::Rng;

/// Шаблон планеты `Data.SE.Planet`: имя блока, `Style` (первое число), `Radius`, `Space` (вода, суша, горы). Ключа
/// кольца загрузчик шаблона не читает.
struct Template {
    name: String,
    style: Option<i32>,
    radius: i32,
    space: [i32; 3],
}

impl Template {
    /// Годен для планеты: не «Солнце» и описан целиком (мод `NotSoMiniIcons` держит обрубки без радиуса).
    fn usual(&self) -> bool {
        self.style != Some(1) && self.radius > 0
    }
}

/// Состояние цифр «доли» `ДЗ` генератора: `f32((s mod 1000 + 1) / 1000)`, без тяги.
pub(crate) fn dz(r: &ShipRng) -> f64 {
    f64::from((f64::from(r.0 % 1000 + 1) / 1000.0) as f32)
}

/// Владелец «необитаемо» — у находок-снаряжения и микромодулей.
const UNINHABITED: u8 = 6;

/// «Положить на поверхность» при создании: три тяги П — вид клетки `I[1, всего]` по
/// накопленным границам «вода, суша, горы», столбец `I[0, 13]`, строка `I[0, 6]`; номер клетки `Si[1, клеток вида]` по
/// состоянию П без сдвига (исследованного ещё нет).
fn lay(p: &mut ShipRng, cells: [i32; 3], item: GearItem) -> PlanetFind {
    let x = p.int(1, cells.iter().sum());
    let t = if x <= cells[0] {
        0
    } else if x <= cells[0] + cells[1] {
        1
    } else {
        2
    };
    let col = p.int(0, i32::from(crate::planet_finds::FIND_COLS) - 1) as u8;
    let row = p.int(0, i32::from(crate::planet_finds::FIND_ROWS) - 1) as u8;
    let span = cells[t].max(1) as u32;
    PlanetFind {
        col,
        row,
        terrain: t as u8,
        cell: 1 + (p.0 % span) as i32,
        blocked: false,
        item,
    }
}

fn find_weapon(pool: Pool, z: u32, t: i32, extra: i32) -> u8 {
    pool.pick(FREE, (t - 1).max(1), (t + extra).min(8), z)
}

fn ints(s: &str) -> Vec<i32> {
    s.split(',')
        .filter_map(|x| x.trim().parse::<f64>().ok().map(|v| v as i32))
        .collect()
}

impl World {
    /// Шаблоны планет `Data.SE.Planet` дерева `Main.dat` (подкладывает сервер), по порядку блоков.
    fn planet_templates(&self) -> Vec<Template> {
        let Some(b) = self.cfg_main.block("Data.SE.Planet") else {
            return Vec::new();
        };
        b.blocks()
            .map(|(name, t)| {
                let num = |k: &str| {
                    t.get(k)
                        .and_then(|v| v.trim().parse::<f64>().ok())
                        .map(|v| v as i32)
                };
                let space = ints(t.get("Space").unwrap_or(""));
                Template {
                    name: name.to_string(),
                    style: t.get("Style").and_then(|s| ints(s).first().copied()),
                    radius: num("Radius").unwrap_or(0),
                    space: std::array::from_fn(|k| space.get(k).copied().unwrap_or(0)),
                }
            })
            .collect()
    }

    /// Тяга `RI(a, b)` системного ГПСЧ мира (С).
    pub(crate) fn sys_ri(&mut self, a: i32, b: i32) -> i32 {
        let mut s = Rng::new(self.ai.sys_rng);
        let v = a + s.below((b - a + 1).max(1) as u32) as i32;
        self.ai.sys_rng = s.seed();
        v
    }

    /// Новая необитаемая планета звезды `star`; `radius` — орбита, куда её поставить. Итог — номер планеты.
    pub(crate) fn create_planet(
        &mut self,
        star: StarId,
        radius: Option<f64>,
    ) -> Result<PlanetId, String> {
        let cfg = self.rules.balance.generation.clone();
        let st = self
            .stars
            .get(&star)
            .ok_or("Error.Script CreatePlanet - star")?;
        let k = st.planets.len();
        let prev = st
            .planets
            .last()
            .and_then(|p| self.planets.get(p))
            .ok_or("Error.Script CreatePlanet - star has no planets")?;
        let (prev_orbit, prev_r, prev_sats) = (prev.orbit_r, prev.size, prev.sats);
        let rings: Vec<i32> = st
            .planets
            .iter()
            .filter_map(|p| self.planets.get(p))
            .map(|p| p.ring)
            .filter(|&r| r != 0)
            .collect();
        let templates = self.planet_templates();
        if templates.is_empty() {
            return Err("Error.Script CreatePlanet - no planet templates".into());
        }
        // 1. Номер и зерно (Г, одна тяга).
        let mut id = self.planets.keys().max().map_or(1, |m| m + 1);
        // Партия без загрузок: один номер занял источник доминаторов.
        if self.ai.loads == 0 {
            id = id.max(self.ai.next_planet_id);
        }
        let seed = self.draw_seed() as i32;
        let mut p = ShipRng(seed as u32);
        // 3. Шаблон: тяга С; шаблон «Солнца» (`Style = 1`) и обрубок без радиуса — новая тяга.
        let n = templates.len() as i32;
        let whole = templates.iter().any(Template::usual);
        let tp = loop {
            let t = &templates[self.sys_ri(0, n - 1) as usize];
            if t.usual() || (!whole && t.style != Some(1)) {
                break t;
            }
        };
        let r = tp.radius;
        let rf = f64::from(r);
        // 4. Кольцо: «разрешено» — колец звезды не больше одного; `Е` — последнее. Тяга U (П).
        let mut ring = 0;
        if rings.len() <= 1 {
            let e = rings.last().copied().unwrap_or(0);
            // У шаблонов кольца нет: при `Е ∈ {21, 22}` — 0.
            if p.unit() < cfg.large_ring && r > cfg.ring_radius && ![21, 22].contains(&e) {
                ring = p.int(21, 22);
            }
        }
        // 5. Орбита за последней планетой звезды; скорость, угол, вращение, шаг (П).
        let mut orbit = prev_orbit
            + f64::from(prev_r + r + cfg.planet_gap)
            + f64::from(rd(
                cfg.planet_extra - remap(k as f64, 1.0, 6.0, 0.0, cfg.planet_extra)
            ));
        let speed = f64::from(
            ((p.int(0, 1) * 2 - 1) as f32) * (cfg.orbit_speed - k as f32 / cfg.orbit_divisor),
        );
        let angle = p.int(0, 359);
        let spin = p.int(cfg.spin_min, cfg.spin_max);
        let spin_step = p.int(0, 1) * 2 - 1;
        // 6. Спутники — как у необитаемой.
        let moons: Vec<_> = crate::moons::satellites_with(
            &self.rules.balance.generation,
            &mut p,
            ring,
            r,
            false,
            prev_sats > 0,
            |k| self.satellite_graph(k),
        )
        .into_iter()
        .map(|m| (m.graph, m.state, m.angle))
        .collect();
        // 7. Правление — анархия, экономика — смешанная, без тяг; население.
        let mut econ = PlanetEcon {
            economy: 1,
            government: 0,
            population: rd(remap(
                rf,
                cfg.radius_min,
                cfg.radius_max,
                cfg.population_min,
                cfg.population_max,
            )) as u32,
            inventions: [1; 20],
            invention_current: 0,
            invention_points: 0.0,
            research_ceiling: cfg.ceiling,
            ..PlanetEcon::default()
        };
        // 8. Изобретения: раса 0 — 5 повышений; потолок и шаг.
        for _ in 0..cfg.promotions0 {
            let cur = usize::from(econ.invention_current).min(19);
            econ.inventions[cur] += 1;
            econ.invention_points = 0.0;
            next_invention_with(&self.rules.balance.economy, &mut econ, &mut p);
        }
        econ.research_ceiling = p.int(cfg.ceiling_min, cfg.ceiling_max) as u8;
        econ.research_step = p.int(cfg.step_min, cfg.step_max) as u8;
        // 9. Рынок от запаса галактики; деньги.
        let bounds = self.price_bounds();
        for (slot, b) in econ.market.iter_mut().zip(bounds.iter()) {
            let z = b.stock;
            let mid = f64::from(b.mid);
            *slot = MarketSlot {
                count: p.int(z / cfg.stock_divisor, z),
                price_state: mid as f32,
                buy: rd(mid),
                sale: rd(mid * self.rules.balance.economy.market.initial_sale - 1.0),
                ..MarketSlot::default()
            };
        }
        econ.money = rd(remap(
            rf,
            cfg.radius_min,
            cfg.radius_max,
            cfg.money_min,
            cfg.money_max,
        )) as u32;
        // 10. Поверхность и орбиты зонда.
        let orbits = rd(remap(
            rf,
            cfg.radius_min,
            cfg.radius_max,
            cfg.orbits_min,
            cfg.orbits_max,
        )) + i32::from(dz(&p) < cfg.orbit_first)
            + i32::from(dz(&p) < cfg.orbit_second);
        // 12. Отношения к рейнджерам — строка малоков таблицы отношений.
        let relations = self.new_planet_relations();
        let planet = Planet {
            id,
            star,
            name: "New Planet".into(),
            orbit_r: orbit,
            orbit_angle: f64::from(angle),
            orbit_speed: speed,
            size: r,
            graph: format!("Planet.{}", tp.name),
            race: 0,
            owner: OWNER_EMPTY,
            spin_ms: spin,
            spin_step,
            ring,
            seed,
            graph_radius: r,
            no_landing: false,
            surface: [tp.space[0], 0, tp.space[1], 0, tp.space[2], 0],
            orbits: orbits.clamp(0, 255) as u8,
            sats: moons.len() as u8,
            moons,
            finds: Vec::new(),
            ai: crate::aidata::AiPlanet {
                rng: p.0,
                relations,
                text_quest: None,
                ..Default::default()
            },
            econ,
            shop: Vec::new(),
        };
        self.keep_diameter(star);
        self.planets.insert(id, planet);
        // Находки — тягами генератора планеты, он же «положить».
        self.lay_new_finds(id);
        // 13. Куда встаёт: в галактику — в конец; в звезду — по радиусу.
        let mut list = self.stars[&star].planets.clone();
        let at = match radius {
            None => list.len(),
            Some(rad) => {
                orbit = rad;
                if let Some(pl) = self.planets.get_mut(&id) {
                    pl.orbit_r = rad;
                }
                let last = list
                    .last()
                    .and_then(|q| self.planets.get(q))
                    .map_or(0.0, |q| q.orbit_r);
                if last < orbit {
                    list.len()
                } else {
                    list.iter()
                        .position(|q| self.planets.get(q).is_some_and(|q| q.orbit_r > orbit))
                        .unwrap_or(list.len())
                }
            }
        };
        list.insert(at, id);
        if let Some(st) = self.stars.get_mut(&star) {
            st.planets = list;
        }
        self.ai.planet_order.push(id);
        Ok(id)
    }

    /// Те же блоки Main.dat в порядке файла, что при генерации галактики.
    fn satellite_graph(&self, kind: i32) -> String {
        let name = self
            .cfg_main
            .block("Data.SE.Sputnik")
            .and_then(|b| b.blocks().nth(kind as usize).map(|(k, _)| k.to_string()))
            .unwrap_or_else(|| format!("{kind:02}"));
        format!("Sputnik.{name}")
    }

    /// Отношения новой планеты к рейнджерам: по рейнджерам галактики в порядке списка —
    /// таблица 8×8, строка — владелец по расе планеты (0), столбец — по расе пилота 0…4.
    fn new_planet_relations(&self) -> Vec<u8> {
        self.ai
            .ranger_ids
            .iter()
            .map(|id| {
                let race = self.ships.get(id).map_or(0, |s| s.race.clamp(0, 4)) as usize;
                self.rules.balance.relations.table[0][race].clamp(0, 255) as u8
            })
            .collect()
    }

    fn lay_new_finds(&mut self, id: PlanetId) {
        let Some(p) = self.planets.get(&id).map(|p| ShipRng(p.ai.rng)) else {
            return;
        };
        let p = self.create_planet_finds(id, p);
        if let Some(pl) = self.planets.get_mut(&id) {
            pl.ai.rng = p.0;
        }
    }

    pub(crate) fn heal_flat_planets(&mut self) {
        let templates = self.planet_templates();
        let usual: Vec<&Template> = templates.iter().filter(|t| t.usual()).collect();
        if usual.is_empty() {
            return;
        }
        let mut healed = 0;
        for p in self.planets.values_mut().filter(|p| p.size <= 0) {
            let Some(name) = p.graph.strip_prefix("Planet.") else {
                continue;
            };
            let whole = templates.iter().find(|t| t.name == name && t.radius > 0);
            let t = whole.unwrap_or_else(|| usual[p.seed as u32 as usize % usual.len()]);
            p.graph = format!("Planet.{}", t.name);
            (p.size, p.graph_radius) = (t.radius, t.radius);
            if [0, 2, 4].iter().all(|&k| p.surface[k] <= 0) {
                p.surface = [t.space[0], 0, t.space[1], 0, t.space[2], 0];
            }
            healed += 1;
        }
        if healed > 0 {
            (self.script_log).push(format!("загрузка: планет без размера исправлено: {healed}"));
        }
    }

    /// Находки необитаемой планеты `id` новой партии. `at` — состояния П, С и Г там, где
    /// генератор галактики прошёл их тяги; у мира эти состояния не меняются. Итог — состояния после находок.
    pub fn newgame_finds(&mut self, id: PlanetId, at: [u32; 3]) -> [u32; 3] {
        let keep = (self.ai.sys_rng, self.ai.rng);
        (self.ai.sys_rng, self.ai.rng) = (at[1], at[2]);
        // Этап 2а предшествует расчёту уровня галактики. К моменту переноса в мир он
        // уже восстановлен по планетам и завысил бы цены артефактов и микромодулей.
        let tech = (self.galaxy_tech, self.tech_add);
        (self.galaxy_tech, self.tech_add) = (0, 0);
        let p = self.create_planet_finds(id, ShipRng(at[0]));
        (self.galaxy_tech, self.tech_add) = tech;
        let end = [p.0, self.ai.sys_rng, self.ai.rng];
        (self.ai.sys_rng, self.ai.rng) = keep;
        end
    }

    pub(crate) fn heal_finds(&mut self) {
        if std::mem::replace(&mut self.finds_ready, true) {
            return;
        }
        let limit = self.rules.balance.generation.find_cells;
        let wild: Vec<PlanetId> = (self.planets.values())
            .filter(|p| p.owner == i32::from(UNINHABITED))
            .filter(|p| p.surface[0] + p.surface[2] + p.surface[4] > limit)
            .map(|p| p.id)
            .collect();
        let fresh = wild.iter().map(|id| &self.planets[id]);
        let fresh: Vec<bool> = (fresh.filter(|p| [1, 3, 5].iter().all(|&k| p.surface[k] == 0)))
            .map(|p| !(p.finds.iter()).any(|f| f.item.kind == crate::item_look::CISTERN))
            .collect();
        let poor = fresh.iter().filter(|x| **x).count();
        if poor * 2 <= fresh.len() {
            return;
        }
        for &id in &wild {
            let seed = self.planets[&id].seed as u32;
            self.newgame_finds(id, [seed, seed, seed]);
        }
        self.script_log.push(format!(
            "загрузка: в партии не было кладов — положены на планеты: {}",
            wild.len()
        ));
    }

    /// Находки новой необитаемой: клеток
    /// больше 50 — пять групп по порядку тягами П (артефакты, микромодули, цистерны, снаряжение и орудия, товары);
    /// у пропущенной попытки тяг нет, поэтому после первого пропуска пропускаются и остальные попытки группы. В конце —
    /// сортировка по номеру клетки и развод совпавших клеток сетки ([`crate::planet_finds::order_finds`]).
    /// `p` — П до находок, итог — после.
    fn create_planet_finds(&mut self, id: PlanetId, mut p: ShipRng) -> ShipRng {
        let cfg = self.rules.balance.generation.clone();
        let Some(pl) = self.planets.get(&id) else {
            return p;
        };
        let cells = [pl.surface[0], pl.surface[2], pl.surface[4]].map(|c| c.max(0));
        if cells.iter().sum::<i32>() <= cfg.find_cells {
            return p;
        }
        let rf = f64::from(pl.size);
        // Владелец по расе планеты: у новой планеты раса 0 — малоки.
        let race = pl.race.clamp(0, 4) as u8;
        let receiver = super::script_player(self);
        let mut finds = Vec::new();
        // 1. Артефакты-клад: зерно `767 + I[1, 3000]`, пул клада; транклюкатор берёт номер корабля и зерно из Г.
        let n = p.int(
            1,
            rd(remap(
                rf,
                cfg.radius_min,
                cfg.radius_max,
                1.0,
                cfg.art_limit,
            )),
        );
        for _ in 0..n {
            if dz(&p) < cfg.art_skip {
                break;
            }
            let z = (767 + p.int(1, cfg.treasure_roll)) as u32;
            if let Some(it) = self.loot(crate::loot::POOL_TREASURE, race, z, receiver) {
                finds.push(lay(&mut p, cells, it));
            }
        }
        // 2. Микромодули: нижний приоритет `I[0, 50]`, выбор — на копии П; «только особые» и расовые — мимо.
        let n = p.int(
            1,
            rd(remap(
                rf,
                cfg.radius_min,
                cfg.radius_max,
                1.0,
                cfg.module_limit,
            )),
        );
        for _ in 0..n {
            if dz(&p) < cfg.module_skip {
                break;
            }
            // Копия до тяги приоритета. Первый кандидат и порог используют одну тягу. Дальнейшие пробы на положение клада не влияют.
            let seed = p.0;
            let m = p.int(0, cfg.module_max);
            let pick = crate::shopdata::pick_module_by_with(
                &self.rules.balance.stock,
                &self.rules.shop.modules,
                seed,
                m,
                100,
                |md| !md.racial,
            );
            let Some(pos) = pick else {
                continue;
            };
            let item_id = self.take_item_id();
            let it = self.module_item_id(pos, UNINHABITED, item_id);
            finds.push(lay(&mut p, cells, it));
        }
        // 3. Цистерны: ёмкость `I[5, 20]`, при `ДЗ < 0,2` — `(2е div 5)·5`, при `ДЗ < 0,1` — ещё раз; топливо `I[0, е]`.
        let n = rd(remap(
            rf,
            cfg.radius_min,
            cfg.radius_max,
            cfg.tank_min,
            cfg.tank_max,
        ));
        for k in 0..n {
            if k >= 1 && dz(&p) < cfg.tank_skip {
                break;
            }
            let mut e = p.int(cfg.tank_fuel_min, cfg.tank_fuel_max);
            let d = dz(&p);
            if d < self.rules.balance.scenarios.tank {
                e = self.rules.balance.scenarios.double * e / self.rules.balance.scenarios.quantum
                    * self.rules.balance.scenarios.quantum;
                if d < self.rules.balance.scenarios.tank_twice {
                    e = self.rules.balance.scenarios.double * e
                        / self.rules.balance.scenarios.quantum
                        * self.rules.balance.scenarios.quantum;
                }
            }
            let fuel = p.int(0, e);
            let it = GearItem {
                id: self.take_item_id(),
                kind: crate::item_look::CISTERN,
                size: e,
                price: (self.rules.balance.scenarios.fuel * e).max(0),
                owner: race,
                condition: 100.0,
                cap: e.clamp(0, 255) as u8,
                fuel: fuel.max(0) as u32,
                ..GearItem::default()
            };
            finds.push(lay(&mut p, cells, it));
        }
        // 4. Снаряжение и орудия: техника `т = I[1, I[2, 4]]`; попытка — до пяти проб, каждая берёт номер предмета.
        let inner = p.int(cfg.tech_min, cfg.tech_max);
        let t = p.int(1, inner);
        let n = rd(remap(
            rf,
            cfg.radius_min,
            cfg.radius_max,
            cfg.gear_min,
            cfg.gear_max,
        ));
        for k in 0..n {
            if k >= 1 && dz(&p) < cfg.gear_skip {
                break;
            }
            let mut got = None;
            for probe in 1..=cfg.last {
                let avg = |w: &World, key: &str, def: f64| {
                    w.rules.shop.item_avg_size.get(key).copied().unwrap_or(def)
                };
                let (kind, weapon, base) = if p.int(1, cfg.gear_roll) > cfg.gear_cut {
                    let w = find_weapon(self.weapon_pool(), p.0, t, cfg.extra_level);
                    (OFFER_WEAPON, w, self.weapon_avg_size(w))
                } else {
                    let kind = 42 + self.sys_ri(1, 7) as u8;
                    (
                        kind,
                        0,
                        avg(self, GEAR_BLOCKS[usize::from(kind - 43)], 40.0),
                    )
                };
                let size = p.int(rd(base * cfg.find_size_min), rd(base * cfg.find_size_max));
                let lv = p.int(1, cfg.find_level);
                let item_id = self.take_item_id();
                let mut it = self.new_gear(kind, weapon, lv, size, UNINHABITED, item_id);
                // Износ — в процентах, по номеру предмета, без тяг; в сейве `f32`.
                it.condition = f64::from(
                    (item_id % self.rules.balance.scenarios.span
                        + self.rules.balance.scenarios.condition) as f32
                        / 1000.0,
                );
                let price = it.price;
                if price < cfg.price_first
                    || (probe >= cfg.third && price < cfg.price_third)
                    || (probe >= cfg.fourth && price < cfg.price_fourth)
                    || probe == cfg.last
                {
                    got = Some(it);
                    break;
                }
            }
            if let Some(it) = got {
                finds.push(lay(&mut p, cells, it));
            }
        }
        // 5. Товары: вид и количество, `З := П`, число частей; каждая часть — количество и цена по зёрнам, «положить» от
        // `З` (все части ложатся в одну клетку). Цена — средняя галактики с поправкой на возраст.
        let bounds = self.price_bounds();
        let n = rd(remap(
            rf,
            cfg.radius_min,
            cfg.radius_max,
            cfg.goods_min,
            cfg.goods_max,
        ));
        for k in 0..n {
            if k >= cfg.guaranteed && dz(&p) < cfg.goods_skip {
                break;
            }
            let g = p.int(0, 7).clamp(0, 7) as usize;
            let z = bounds[g].stock;
            let count = p.int(
                (z / cfg.goods_divisor).max(1),
                rd(remap(
                    rf,
                    cfg.radius_min,
                    cfg.radius_max,
                    f64::from(z / cfg.goods_small),
                    f64::from(z / cfg.goods_large),
                )),
            );
            let saved = p.0;
            let parts = if count < cfg.goods_split {
                p.int(1, cfg.goods_small_parts)
            } else {
                p.int(1, cfg.goods_large_parts)
            };
            let gk = g as u32;
            for j in 1..=parts.max(0) as u32 {
                let zk = p.0.wrapping_mul(j).wrapping_mul(gk);
                let q = count / (zk % self.rules.balance.scenarios.count + 1) as i32 + 1;
                p = ShipRng(saved);
                let zc = saved.wrapping_mul(j).wrapping_mul(gk).wrapping_mul(3);
                let price = i64::from(bounds[g].mid) * i64::from(q)
                    / i64::from(
                        zc % self.rules.balance.scenarios.price
                            + self.rules.balance.scenarios.price_add,
                    );
                let it = GearItem {
                    id: self.take_item_id(),
                    kind: g as u8,
                    size: q,
                    price: price.clamp(0, i64::from(i32::MAX)) as i32,
                    // У груза в кладе нулевой владелец, даже на планетах Солнца.
                    owner: 0,
                    condition: 100.0,
                    ..GearItem::default()
                };
                finds.push(lay(&mut p, cells, it));
            }
        }
        if let Some(pl) = self.planets.get_mut(&id) {
            pl.finds.extend(finds);
            crate::planet_finds::order_finds(pl);
        }
        p
    }
}

impl Host<'_> {
    /// `CreatePlanet(звезда [, радиус])`.
    pub(super) fn create_planet_api(
        &mut self,
        star: StarId,
        radius: Option<f64>,
    ) -> Result<u32, String> {
        self.w.create_planet(star, radius)
    }
}
