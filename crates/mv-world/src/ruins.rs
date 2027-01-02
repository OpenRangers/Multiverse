//! Г6 «появление станций»: каждые сутки, когда номер суток уже N+1, —
//! тяги генератора галактики `U`, `U` на каждый вид станции 6…12 без станции в видимых созвездиях и `I[0, звёзд − 1]`
//! на каждое проверяемое созвездие; изредка — новая станция.
//!
//! «Игрок не был в звезде ≥ 70 суток» — счётчик звезды «дней без игрока» `≥ 70` и игрока там
//! нет сейчас.
//!
//! Станция получает навыки перед событием создания, снаряжение — после такта собственного магазина.

use crate::ai::rng::ShipRng;
use crate::ai::shop::{GEAR_BLOCKS, OFFER_WEAPON};
use crate::ai::view::{DEFENSE, DROID, HOOK};
use crate::ai::view::{LABEL_DOMINATOR, SIDE_COALITION, SIDE_DOMINATORS, SIDE_PIRATES};
use crate::econ::{rd, remap};
use crate::model::*;
use crate::speed::HULL;

/// Созвездие, где станции не появляются.
const HIDDEN_SECTOR: u32 = 20;
/// Порог тяг `U` шага.
pub(crate) const CHANCE: f64 = 0.3;
/// Имена видов 6…12 (`Ruins.<вид>`, `RuinName.<вид>`).
pub(crate) const KINDS: [&str; 7] = ["RC", "PB", "WB", "SB", "BK", "MC", "CB"];
/// Пары рас пилота по видам 6…12: 0 малоки, 1 пеленги, 2 люди, 3 фэяне, 4 гаальцы.
const RACES: [(i32, i32); 7] = [(3, 4), (2, 1), (0, 1), (3, 4), (2, 2), (4, 4), (3, 3)];
/// Корпус по видам 6…12: вес мин…макс, уровень мин…макс.
pub(crate) const HULLS: [(i32, i32, i32, i32); 7] = [
    (900, 1600, 2, 6),
    (900, 1000, 2, 5),
    (1200, 1500, 2, 7),
    (800, 1200, 2, 7),
    (800, 1000, 2, 5),
    (800, 1000, 2, 5),
    (900, 1000, 2, 5),
];
pub(crate) const HULL_BONUS: [i32; 7] = [1500, 1500, 1700, 1100, 1100, 1200, 1500];
pub(crate) const SHIELD_MAX: [i32; 7] = [6, 5, 7, 8, 5, 4, 5];
pub(crate) const DROID_LEVEL: [(i32, i32); 7] =
    [(2, 5), (1, 4), (2, 5), (2, 6), (2, 4), (2, 3), (1, 4)];
const WEAPONS: [[u8; 3]; 7] = [
    [52, 56, 59],
    [52, 55, 60],
    [52, 58, 56],
    [52, 54, 61],
    [51, 57, 55],
    [50, 54, 55],
    [52, 55, 60],
];
pub(crate) const MIN_RANGE: [u16; 7] = [450, 400, 470, 500, 300, 350, 400];

fn station_level(rules: &crate::balance::Balance, tech: i32, low: i32, high: i32) -> i32 {
    rd(remap(
        f64::from(tech),
        rules.deployment.level_min,
        rules.deployment.level_max,
        f64::from(low),
        f64::from(high),
    ))
}

/// Положение станций видов 6…13.
const STANDING: [u8; 7] = [2, 6, 2, 3, 3, 5, 8];
/// Вид новости «новый объект».
const NEWS_NEW_OBJECT: u8 = 41;

/// Вид станции 6…13 корабля (метка или вид из сейва); прочие — `None`.
pub fn station_type(s: &Ship) -> Option<u8> {
    if (6..=13).contains(&s.look.label) {
        Some(s.look.label)
    } else {
        u8::try_from(s.ship_type)
            .ok()
            .filter(|k| (6..=13).contains(k))
    }
}

/// Сторона станции допустима для хозяина звезды.
fn side_ok(kind: u8, control: u8) -> bool {
    match control {
        SIDE_COALITION => kind != 12,
        SIDE_PIRATES => matches!(kind, 7 | 11 | 12),
        _ => false,
    }
}

impl World {
    /// Общий пересчёт кораблей по видам: счёты звёзд, затем суммы созвездий и галактики.
    pub(crate) fn recount_ship_types(&mut self) {
        let ids: Vec<StarId> = self.stars.keys().copied().collect();
        let mut all = [0u32; 14];
        for id in ids {
            self.recount_star_types(id);
            for (n, x) in all.iter_mut().zip(self.stars[&id].ai.ship_counts) {
                *n += x;
            }
        }
        self.ai.galaxy_counts = Some(all);
        self.ai.sector_counts = (self.ai.constellations.iter())
            .map(|c| (c.id, self.sum_star_types(&c.stars)))
            .collect();
    }

    /// Счёт одной звезды (Г6а), он же — в конце её суток: корабли её списка в
    /// обычном космосе, станции — ещё и в гипере, её «Доминион» — в любом состоянии, пока он в её списке.
    /// Суммы созвездия и галактики ждут общего пересчёта.
    pub(crate) fn recount_star_types(&mut self, star: StarId) {
        let Some(dominion) = self.stars.get(&star).map(|st| st.ai.dominion) else {
            return;
        };
        let mut counts = [0; 14];
        for s in self.ships.in_star(star) {
            let Ok(kind @ 0..=13) = usize::try_from(s.ship_type) else {
                continue;
            };
            if crate::targets::in_space(s)
                || (kind >= 6 && s.hyper)
                || (kind == 12 && s.id == dominion)
            {
                counts[kind] += 1;
            }
        }
        if let Some(st) = self.stars.get_mut(&star) {
            st.ai.ship_counts = counts;
        }
    }

    fn sum_star_types(&self, stars: &[StarId]) -> [u32; 14] {
        let mut sum = [0; 14];
        for st in stars.iter().filter_map(|s| self.stars.get(s)) {
            for (n, x) in sum.iter_mut().zip(st.ai.ship_counts) {
                *n += x;
            }
        }
        sum
    }

    /// Сумма созвездия с последнего общего пересчёта.
    pub(crate) fn sector_types(&self, c: &crate::aidata::Constellation) -> [u32; 14] {
        (self.ai.sector_counts.get(&c.id).copied()).unwrap_or_else(|| self.sum_star_types(&c.stars))
    }

    /// Станции видов 6…12 созвездия по той же сумме.
    pub(crate) fn sector_stations(
        &self,
        c: &crate::aidata::Constellation,
        kind: Option<u8>,
    ) -> usize {
        let counts = self.sector_types(c);
        match kind {
            Some(k) => counts[usize::from(k)] as usize,
            None => counts[6..=12].iter().sum::<u32>() as usize,
        }
    }

    /// Рождение доминатора сразу прибавляет 1 к виду 0 его звезды, хотя он на планете;
    /// следующий пересчёт прибавку убирает.
    pub(crate) fn count_born_dominator(&mut self, star: StarId) {
        if let Some(st) = self.stars.get_mut(&star) {
            st.ai.ship_counts[0] += 1;
        }
    }

    /// Кораблей вида `kind` в галактике — сумма с последнего общего пересчёта (Г6а).
    pub(crate) fn ship_total(&self, kind: u8) -> usize {
        let k = usize::from(kind);
        self.ai.galaxy_counts.map_or_else(
            || {
                self.stars
                    .values()
                    .map(|st| st.ai.ship_counts[k] as usize)
                    .sum()
            },
            |all| all[k] as usize,
        )
    }

    /// Станции видов 6…12 звезды — по её последнему счёту.
    pub(crate) fn stations_in(&self, star: StarId, kind: Option<u8>) -> usize {
        let Some(st) = self.stars.get(&star) else {
            return 0;
        };
        let counts = &st.ai.ship_counts;
        match kind {
            Some(k) => counts[k as usize] as usize,
            None => counts[6..=12].iter().sum::<u32>() as usize,
        }
    }

    /// Шаг Г6: тяги генератора галактики и, если выпало, пополнение.
    pub fn ruins_day(&mut self) {
        let mut g = ShipRng(self.ai.rng);
        if g.unit() < self.rules.balance.construction.chance {
            self.ai.rng = g.0;
            return;
        }
        let mut pick = None;
        for kind in 6..=12u8 {
            let count = self
                .ai
                .constellations
                .iter()
                .filter(|c| c.visible && self.sector_stations(c, Some(kind)) > 0)
                .count();
            if count == 0 && g.unit() < self.rules.balance.construction.chance {
                pick = Some(kind);
                break;
            }
        }
        let kind = pick.unwrap_or(((self.day + self.rules.balance.deployment.salt) % 7 + 6) as u8);
        self.ai.rng = g.0;
        self.ruins_replenish(kind);
    }

    /// Пополнение видом `kind`: первое годное созвездие по порядку — тяга звезды `I[0, звёзд − 1]`, годная звезда
    /// — новая станция; негодная — следующее созвездие. Возвращает id новой станции.
    pub fn ruins_replenish(&mut self, kind: u8) -> Option<ShipId> {
        let players = self.player_stars();
        // Проверка сектора не расходует зерно. Порядок выбора и все
        // тяги рождения станции сохраняются, список созвездий не копируем.
        let fits =
            crate::parallel::ordered(&self.ai.constellations, 6, |c| self.sector_fits(c, kind));
        for (c, eligible) in self.ai.constellations.iter().zip(fits) {
            if !eligible {
                continue;
            }
            let mut g = ShipRng(self.ai.rng);
            let star = c.stars[g.int(0, c.stars.len() as i32 - 1) as usize];
            self.ai.rng = g.0;
            if self.star_fits(star, kind, &players) {
                let id = self.create_station(kind, star, &players);
                if self.ai.boss_turns.get(13).copied().unwrap_or(0) == 0 {
                    self.station_news(id, star, self.ai.seed);
                }
                self.script_log.push(format!(
                    "Г6: станция {} «{}» ({id}) в звезде {star}",
                    self.station_kind(id),
                    self.ships[&id].name
                ));
                return Some(id);
            }
        }
        None
    }

    /// Станция вида `kind` в звезде `star` без проверок места; `player` —
    /// звезда игрока (раса станции в его созвездии до суток 300 — первая из пары, без тяги).
    pub fn place_station(&mut self, kind: u8, star: StarId, player: StarId) -> ShipId {
        self.create_station(kind, star, &[player])
    }

    /// Проверки созвездия: станции и доминаторы — по вчерашней сумме, сторона и фракция звёзд — живые.
    fn sector_fits(&self, c: &crate::aidata::Constellation, kind: u8) -> bool {
        if c.id == HIDDEN_SECTOR || c.stars.is_empty() {
            return false;
        }
        let total = self.sector_stations(c, None);
        let own = self.sector_stations(c, Some(kind));
        let dominators = self.sector_types(c)[usize::from(LABEL_DOMINATOR)] > 0;
        let bad_star = c
            .stars
            .iter()
            .filter_map(|s| self.stars.get(s))
            .any(|s| s.ai.control[0] == SIDE_DOMINATORS || s.ai.faction);
        own == 0 && total < c.stars.len() && !dominators && !bad_star
    }

    /// Проверки звезды, включая резервы военной базы и доминиона.
    fn star_fits(&self, star: StarId, kind: u8, players: &[StarId]) -> bool {
        let Some(st) = self.stars.get(&star) else {
            return false;
        };
        let here = |k: u8| self.stations_in(star, Some(k)) > 0;
        !st.ai.battle
            && side_ok(kind, st.ai.control[0])
            && st.days_without_player >= self.rules.balance.construction.absent
            && !players.contains(&star)
            && self.stations_in(star, None) <= 1
            && !(kind == 7 && here(8))
            && !(kind == 8 && here(7))
            && match kind {
                // Проверки 7 и 8 идут после тяги звезды, даже когда всё созвездие зарезервировано.
                8 => !self.ships.values().any(|base| {
                    station_type(base) == Some(8)
                        && base.ai.station_fly_to.0 != 0
                        && self
                            .stars
                            .get(&base.ai.station_fly_to.0)
                            .is_some_and(|target| target.ai.constellation == st.ai.constellation)
                }),
                12 => !self.stars.values().any(|other| {
                    other.ai.constellation == st.ai.constellation && other.ai.dominion != 0
                }),
                _ => true,
            }
    }

    /// Новая станция вида `kind` в звезде `star`: зерно — генератор галактики, дальше — её генератор: раса
    /// пилота, место у случайной планеты, имя, корпус; рынок — начальный. Первым — предложение
    /// зонда: тип — первая тяга генератора станции, владелец и копия-генератор — по
    /// состоянию после неё, номер предмета — следующий.
    fn create_station(&mut self, kind: u8, star: StarId, players: &[StarId]) -> ShipId {
        self.build_station(kind, star, players, false, None)
    }

    /// Станция `BuildRuins` вида 6…13: те же шаги и тяги, но без новости 41 шага Г6. Вид 13 — по
    /// таблицам центра рейнджеров, как у [`World::custom_station`], без ключа и в положении центра (2).
    pub(crate) fn script_station(&mut self, kind: u8, star: StarId, player: StarId) -> ShipId {
        if kind == 13 {
            return self.custom_station(star, player, String::new(), 2);
        }
        self.build_station(kind, star, &[player], false, None)
    }

    /// Служебная военная база не входит в список звезды. Общие шаги
    /// конструирования работают с ней только до выдачи снаряжения.
    pub(crate) fn service_station(&mut self, star: StarId) -> Ship {
        let id = self.build_station(8, star, &[star], true, None);
        self.ships.remove(&id).expect("созданная служебная станция")
    }

    pub(crate) fn custom_station(
        &mut self,
        star: StarId,
        player: StarId,
        key: String,
        standing: u8,
    ) -> ShipId {
        self.build_station(6, star, &[player], false, Some((key, standing)))
    }

    fn build_station(
        &mut self,
        kind: u8,
        star: StarId,
        players: &[StarId],
        service: bool,
        custom: Option<(String, u8)>,
    ) -> ShipId {
        let seed = self.draw_seed();
        let id = self.take_ship_id();
        if !service {
            self.next_list_pos += 1;
        }
        let k = usize::from(kind - 6);
        let mut c = ShipRng(seed);
        let probe_type = self.probe_type(&mut c);
        let probe_seed = c.0;
        let probe_id = self.take_item_id();
        let sector = self.stars.get(&star).map_or(0, |s| s.ai.constellation);
        let near = players.iter().any(|p| {
            self.stars
                .get(p)
                .is_some_and(|s| s.ai.constellation == sector)
        });
        let (a, b) = RACES[k];
        let race = if (self.day < self.rules.balance.construction.early && near)
            || c.unit() < self.rules.balance.construction.first_race
        {
            a
        } else {
            b
        };
        let (x, y) = self.station_spot(star, 0, &mut c);
        let name = self.station_name(kind, &mut c);
        let relations = self
            .ai
            .ranger_ids
            .iter()
            .map(|id| {
                self.ships
                    .get(id)
                    .map_or(0, |r| self.rules.balance.relations.between(race, r.race))
            })
            .collect();
        let tech = crate::shopdata::tech_level(self);
        let (total, _, dom) = self.star_sides();
        let share = rd(100.0 * dom as f64 / total.max(1) as f64);
        let war = self.ai.war[0];
        let skill = rd(remap(
            f64::from(tech),
            self.rules.balance.construction.tech_base,
            8.0,
            0.0,
            self.rules.balance.construction.skill_growth,
        )) - self.rules.balance.construction.minority_penalty
            * i32::from(share < self.rules.balance.construction.share_min)
            + i32::from(share > self.rules.balance.construction.share_max)
            + i32::from(war > -self.rules.balance.construction.defeat)
            - self.rules.balance.construction.war_penalty
                * i32::from(war < self.rules.balance.construction.victory);
        let mut skills = [0; 6];
        for value in &mut skills[..2] {
            *value = c
                .int(
                    skill - self.rules.balance.construction.dispersion,
                    skill + self.rules.balance.construction.dispersion,
                )
                .clamp(0, self.rules.balance.construction.max_skill) as u8;
        }
        let s = Ship {
            id,
            name: name.clone(),
            ship_type: i32::from(kind),
            owner: race,
            race,
            star,
            x,
            y,
            angle: 0.0,
            speed: 0.0,
            graph: format!("Ruins.{}", KINDS[k]),
            order: Order::none(),
            planet: None,
            hyper: false,
            from_star: 0,
            seed,
            list_pos: self.next_list_pos,
            afterburner: false,
            collision_radius: self.rules.balance.birth_scale.radius,
            human: false,
            gear: Gear {
                health: vec![0.0; 24],
                ..Gear::default()
            }
            .into(),
            player: None,
            look: crate::look::ShipLook {
                label: kind,
                ..Default::default()
            },
            docked: None,
            ai: crate::aidata::AiShip {
                rng: c.0,
                standing: STANDING[k],
                relations,
                skills,
                birth_day: self.day,
                last_day: -1,
                ..Default::default()
            },
            market: None,
            shop: Vec::new(),
        };
        self.ships.insert(id, s);
        self.set_probe_offer(id, probe_type, probe_seed, probe_id);
        if !service {
            // Событие галактики `RuinsCreated`: вид, номер корабля, звезда; два текста — имя и ключ вида.
            self.ai.events.push(crate::aidata::GalaxyEvent {
                kind: "RuinsCreated".to_string(),
                day: self.day as i32,
                data: vec![
                    if custom.is_some() {
                        13
                    } else {
                        i32::from(kind)
                    },
                    id as i32,
                    star as i32,
                ],
                texts: vec![
                    name.clone(),
                    custom
                        .as_ref()
                        .map(|(key, _)| key.clone())
                        .unwrap_or_default(),
                ],
            });
        }
        if let Some(tact) = self.station_tact(id, &mut c) {
            self.ai.rng = tact.galaxy;
            self.ai.next_item_id = tact.next_id;
            self.ships.get_mut(&id).expect("новая станция").shop = tact.shop;
            for it in &tact.gone {
                self.destroyed_gear(it);
            }
        }
        let market = self.initial_station_market(kind);
        let owner = if self
            .stars
            .get(&star)
            .is_some_and(|st| st.ai.control[0] == SIDE_PIRATES)
        {
            crate::ai::view::OWNER_PIRATES
        } else {
            race
        };
        let mut hull = self.station_hull(k, race, tech, &mut c);
        hull.pirate_built = owner == crate::ai::view::OWNER_PIRATES;
        let owner = owner as u8;
        let mut equipment = vec![hull];
        for kind in [crate::speed::TANK, crate::speed::ENGINE] {
            equipment.push(self.station_gear(kind, 1, owner, &mut c));
        }
        let (dmin, dmax) = self.rules.balance.station_kit.droid[k];
        for (kind, lo, hi) in [
            (
                DEFENSE,
                self.rules.balance.station_kit.shield_min[k],
                self.rules.balance.station_kit.shield[k],
            ),
            (DROID, dmin, dmax),
        ] {
            let level = station_level(&self.rules.balance, tech, 1, c.int(lo, hi));
            equipment.push(self.station_gear(kind, level, owner, &mut c));
        }
        let [basic, medium, advanced] = WEAPONS[k];
        let weapon = [advanced, medium]
            .into_iter()
            .find(|&raw| {
                i32::from(self.rules.balance.economy.weapon_level[usize::from(raw - 50)]) <= tech
                    && c.unit() > self.rules.balance.construction.reroll
            })
            .unwrap_or(basic);
        let base = if weapon == basic || matches!(kind, 8 | 9) {
            self.rules.balance.construction.base
        } else {
            self.rules.balance.construction.secondary
        };
        let level = station_level(&self.rules.balance, tech, base, c.int(base + 1, 8));
        let mut gun = self.station_gear(weapon, level, owner, &mut c);
        gun.range = gun.range.max(self.rules.balance.station_kit.range[k]);
        equipment.push(gun);
        if kind == 12 {
            let level = station_level(
                &self.rules.balance,
                tech,
                self.rules.balance.deployment.start_level,
                c.int(self.rules.balance.deployment.bottom, 8),
            );
            let mut hook = self.station_gear(HOOK, level, owner, &mut c);
            hook.hook_range = hook
                .hook_range
                .max(self.rules.balance.construction.hook_min);
            equipment.push(hook);
        }
        let used = equipment[1..].iter().map(|item| item.size).sum::<i32>();
        // Перегруз поднимает только вес: прочность и цена — от веса при создании.
        let size = equipment[0].size;
        self.value_station_hull(&mut equipment[0], size);
        equipment[0].size = size.max(used);
        let station = self.ships.get_mut(&id).expect("новая станция");
        station.market = Some(market);
        station.gear.equipment = equipment;
        Self::sync_hull_look(station);
        station.ai.rng = c.0;
        if !service {
            // Рождение кончается полным пересчётом: приказ скрипта сразу после
            // постройки смотрит на эту скорость.
            let station = &self.ships[&id];
            let (speed, measures) = (self.formula_speed(station), self.measure_ship(station));
            let station = self.ships.get_mut(&id).expect("новая станция");
            (station.speed, station.ai.measures) = (speed, Some(measures));
        }
        let station = self.ships.get_mut(&id).expect("новая станция");
        if let Some((key, standing)) = custom {
            station.ship_type = 13;
            station.look.label = 13;
            station.ai.standing = standing;
            station.graph = format!("Ruins.{}", if key.is_empty() { "UB" } else { &key });
            station.ai.type_key = key;
            return id;
        }
        if service {
            return id;
        }
        if kind == 12
            && let Some(s) = self.stars.get_mut(&star)
        {
            s.ai.dominion = id;
        }
        id
    }

    /// Новость 41 о станции `id` звезды `star`.
    pub(crate) fn station_news(&mut self, id: ShipId, star: StarId, seed: i32) {
        let Some(name) = self.ships.get(&id).map(|s| s.name.clone()) else {
            return;
        };
        let key = format!("GalaxyNews.CreateNewObject.{}", self.station_kind(id));
        let off = seed.wrapping_mul(self.day as i32 / self.rules.balance.voyage.station);
        let subs = [
            ("Name", name),
            ("Star", self.star_name(star)),
            ("Sector", self.sector_name(star)),
        ];
        self.galaxy_news(NEWS_NEW_OBJECT, &key, off, &subs, true);
    }

    fn station_gear(&mut self, kind: u8, level: i32, owner: u8, c: &mut ShipRng) -> GearItem {
        let (offer, weapon, avg) = if kind >= OFFER_WEAPON {
            let index = kind - 49;
            (
                OFFER_WEAPON,
                index,
                self.rules
                    .shop
                    .item_avg_size
                    .get(&format!("Weapon.{index}"))
                    .copied()
                    .unwrap_or(30.0),
            )
        } else {
            (
                kind,
                0,
                self.rules
                    .shop
                    .item_avg_size
                    .get(GEAR_BLOCKS[usize::from(kind - 43)])
                    .copied()
                    .unwrap_or(40.0),
            )
        };
        let size = c.int(
            rd(avg * self.rules.balance.construction.mult_min),
            rd(avg * self.rules.balance.construction.mult_max),
        );
        let id = self.take_item_id();
        let mut item = crate::loot::equipment_with(
            (&self.rules.shop, &self.rules.balance.economy),
            offer,
            weapon,
            level,
            size,
            owner,
            id,
        );
        item.installed = true;
        item
    }

    /// Корпус по таблице вида станции и техническому уровню галактики.
    fn station_hull(&mut self, k: usize, race: i32, level: i32, c: &mut ShipRng) -> GearItem {
        let (lo, hi, lmin, lmax) = self.rules.balance.station_kit.hulls[k];
        let mass = c.int(lo, hi)
            + station_level(
                &self.rules.balance,
                level,
                0,
                self.rules.balance.station_kit.bonus[k],
            );
        let scale = self
            .rules
            .shop
            .item_avg_size
            .get("Hull")
            .copied()
            .unwrap_or(500.0)
            / self.rules.balance.voyage.hull_scale;
        let size = rd(f64::from(mass) * scale) / 10 * 10;
        let tech = station_level(&self.rules.balance, level, 1, c.int(lmin, lmax)) as u8;
        let id = self.take_item_id();
        GearItem {
            id,
            kind: HULL,
            size,
            hp: size,
            tech,
            owner: race as u8,
            installed: true,
            condition: 100.0,
            ..GearItem::default()
        }
    }

    fn value_station_hull(&self, h: &mut GearItem, size: i32) {
        let armor = (self.rules.shop.item_levels.get("Hull.mAlloy"))
            .and_then(|x| x.get(usize::from(h.tech).checked_sub(1)?))
            .map_or(0, |x| x.round_ties_even() as i32);
        let rates = &self.rules.balance.hull_price;
        h.hull_kind = 8;
        h.armor += armor;
        h.price = crate::birth::hull_price(rates, h.tech.into(), 1.0, size).max(0);
    }

    pub fn restore_station_hulls(&mut self) {
        let ids: Vec<ShipId> = (self.ships.values())
            .filter(|s| s.is_station())
            .map(|s| s.id)
            .collect();
        for id in ids {
            let hull = |s: &Ship| {
                (s.gear.equipment.iter()).position(|i| i.kind == HULL && i.price == 0 && i.tech > 0)
            };
            let Some(k) = self.ships.get(&id).and_then(hull) else {
                continue;
            };
            let mut h = self.ships[&id].gear.equipment[k].clone();
            let size = match self.ships[&id].ship_type {
                13 => h.size.min(3000),
                _ => h.size,
            };
            self.value_station_hull(&mut h, size);
            if let Some(s) = self.ships.get_mut(&id) {
                s.gear.equipment[k] = h;
                Self::sync_hull_look(s);
            }
        }
    }

    /// Место станции: случайная планета звезды, радиус — радиус планеты + орбита + 100 + `I[0, 50]`, угол
    /// `I[0, 359]`; всего до 1001 попытки, пока до других станций звезды не больше 700. Нет планет — (0, 400). Та же точка —
    /// у прихода телепорта станции.
    pub(crate) fn station_spot(&self, star: StarId, except: ShipId, c: &mut ShipRng) -> (f64, f64) {
        let planets: Vec<&Planet> = self
            .stars
            .get(&star)
            .map(|s| {
                s.planets
                    .iter()
                    .filter_map(|p| self.planets.get(p))
                    .collect()
            })
            .unwrap_or_default();
        if planets.is_empty() {
            return (0.0, self.rules.balance.construction.empty_radius);
        }
        let others: Vec<(f64, f64)> = self
            .ships
            .values()
            .filter(|s| s.star == star && s.id != except && station_type(s).is_some())
            .map(|s| (s.x, s.y))
            .collect();
        let mut at = (0.0, 0.0);
        // «Станции у звёзд»: ближняя половина орбит, `I[0, (n − 1) div 2]`.
        let hi = if self.rule_on(22) {
            (planets.len() as i32 - 1) / 2
        } else {
            planets.len() as i32 - 1
        };
        for _ in 0..self.rules.balance.deployment.locations {
            let p = planets[c.int(0, hi) as usize];
            let r = f64::from(p.size)
                + p.orbit_r
                + self.rules.balance.construction.planet_gap
                + f64::from(c.int(0, self.rules.balance.construction.jitter));
            // Курс от направления вверх по часовой стрелке. Как у первой точки дыры Келлера,
            // в f32 переводятся градусы в радианы и результат, но не сам синус или косинус.
            // Влияет и на число повторов рядом с другой станцией (в том числе при выборе места CB).
            let a = f64::from((c.int(0, 359) as f32).to_radians());
            at = (
                f64::from((r * a.sin()) as f32),
                f64::from((-r * a.cos()) as f32),
            );
            if others
                .iter()
                .all(|o| (o.0 - at.0).hypot(o.1 - at.1) > self.rules.balance.construction.gap)
            {
                break;
            }
        }
        at
    }

    pub(crate) fn station_name(&self, kind: u8, c: &mut ShipRng) -> String {
        let own = &self.rules.shop.mod_ruin_names;
        if let Some(names) = own.get(KINDS[usize::from(kind - 6)]) {
            let name = self.free_station_name(kind, &names.iter().collect::<Vec<_>>(), c);
            if !name.is_empty() {
                return name;
            }
        }
        let pre = format!("RuinName.{}", KINDS[usize::from(kind - 6)]);
        let names: Vec<&String> = self
            .ai
            .texts
            .iter()
            .filter(|(k, _)| k.starts_with(&pre))
            .map(|(_, v)| v)
            .collect();
        if names.is_empty() {
            return format!("{} {}", KINDS[usize::from(kind - 6)], self.next_ship_id);
        }
        self.free_station_name(kind, &names, c)
    }

    /// Имя из непустого списка: по тяге, занятое станцией того же вида — следующее по кругу.
    fn free_station_name(&self, kind: u8, names: &[&String], c: &mut ShipRng) -> String {
        let used = |n: &str| {
            self.ships
                .values()
                .any(|s| station_type(s) == Some(kind) && s.name == n)
        };
        let first = c.int(0, names.len() as i32 - 1) as usize;
        for i in 0..names.len() {
            let n = names[(first + i) % names.len()];
            if !used(n) {
                return n.clone();
            }
        }
        let last = names[(first + names.len() - 1) % names.len()];
        format!("{last} -{}-", c.int(10, 99))
    }
}
