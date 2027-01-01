use crate::ai::rng::ShipRng;
use crate::ai::view::{LABEL_PIRATE, SIDE_COALITION};
use crate::econ::remap;
use crate::model::*;

/// Итог ветки «база дома» базы `CB` — применяется после тяг суток станции.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CbHome {
    /// Ничего не сработало или база не дома.
    Stay,
    /// Цикл похищений: телепорт на месте, `d` = 10.
    Cycle,
    /// Переставление в звезде: телепорт в точку, `d` = 0.
    Move(f64, f64),
    /// Переезд при бое в звезду созвездия: доминион сразу, вылет завтра.
    Relocate(StarId),
}

/// Дни перехода телепорта станции.
pub const STATION_TELEPORT_DAYS: u32 = 10;

impl World {
    /// Выдать станции `id` телепорт к звезде `to`: точка прихода — как место новой станции, из её ГПСЧ
    /// (`station_spot`, без неё самой), `days` суток перехода, «абсолютно».
    pub fn station_teleport(&mut self, id: ShipId, to: StarId, days: u32) {
        let Some(s) = self.ships.get(&id) else {
            return;
        };
        let (rng, order) = self.station_departure(s, to, days);
        if let Some(s) = self.ships.get_mut(&id) {
            s.ai.rng = rng;
            station_order(s, order, true);
        }
    }

    /// Генератор станции после тяг точки прихода и сам приказ «телепорт».
    fn station_departure(&self, s: &Ship, to: StarId, days: u32) -> (u32, Order) {
        let mut c = ShipRng(s.ai.rng);
        let (x, y) = self.station_spot(to, s.id, &mut c);
        let order = Order {
            kind: OrderKind::Teleport,
            state: days,
            obj: to,
            x,
            y,
        };
        (c.0, order)
    }

    /// Станция в обычном космосе: на планете и пристыкованная кончает свои сутки взлётом, в
    /// гипере их нет.
    fn station_flies(s: &Ship) -> bool {
        s.is_station() && !s.hyper && s.planet.is_none() && s.docked.is_none()
    }

    /// Растёт ли сегодня возраст переноса станции `s`: база `CB` не в гипере и не в сутки прихода.
    pub(crate) fn cb_ages(&self, s: &Ship) -> bool {
        Self::station_flies(s) && s.ai.teleport_day != self.day && self.station_kind(s.id) == "CB"
    }

    /// Возраст переноса базы `CB` +1 в её своих сутках: в `two108` у базы 733 все десять суток телепорта и в сутки прихода возраст 53.
    pub(crate) fn cb_age_day(&mut self, id: ShipId) {
        if self.ships.get(&id).is_some_and(|s| self.cb_ages(s))
            && let Some(s) = self.ships.get_mut(&id)
        {
            s.ai.station_age = s.ai.station_age.saturating_add(1);
        }
    }

    /// Дом базы `CB`: «из звезды», если база там доминион, иначе первая звезда, где
    /// она доминион.
    pub fn cb_home_star(&self, s: &Ship) -> Option<StarId> {
        if self
            .stars
            .get(&s.from_star)
            .is_some_and(|x| x.ai.dominion == s.id)
        {
            return Some(s.from_star);
        }
        self.stars
            .values()
            .find(|x| x.ai.dominion == s.id)
            .map(|x| x.id)
    }

    /// Поход базы `CB`, без тяг: дома со звездой
    /// перелёта при бое — поход отменён; в походе (база не доминион своей звезды) — в звезде перелёта она снимается и
    /// день := N + 30; (баланс < −150 или дисбаланс > 30) и `N < день < N + 25` — домой, день := N + 1; иначе день
    /// подтягивается (дисбаланс > 1,5 или баланс < −8 — на 15, > 1,37 или < −4 — на 7, > 1,25 или < −2 — на 3, > 1,12 или
    /// < −1 — на 1; не ближе N + 4); день < N + 3 — звезда := дом. Конец суток (уход в день, возврат) — `station_day_end`.
    fn cb_trip_day(&self, s: &mut Ship) {
        let trip = &self.rules.balance.base_trip;
        let n = self.day as i32;
        let id = s.id;
        if self.station_kind(id) != "CB" {
            return;
        }
        let star = s.star;
        let here = self.stars.get(&star);
        let home = here.is_some_and(|x| x.ai.dominion == id);
        let battle = here.is_some_and(|x| x.ai.battle);
        let (mut z, mut d) = s.ai.station_fly_to;
        let cancel = home && z != 0 && battle;
        if cancel {
            (z, d) = (0, 0);
        } else if !home {
            if z == star {
                (z, d) = (0, n + trip.delay);
            }
            let (imb, bal) = {
                let v = crate::ai::view::View::new(self);
                let f = crate::ai::forces::star_forces_day(&v, star);
                let b = crate::ai::forces::Balance::new(&v, s).at((s.x, s.y));
                (
                    crate::ai::forces::imbalance_with(&self.rules.balance.forces, f),
                    b,
                )
            };
            if (bal < -trip.deficit || imb > trip.critical) && n < d && d < n + trip.horizon {
                if let Some(h) = self.cb_home_star(s) {
                    z = h;
                }
                d = n + 1;
            } else {
                let pull = if imb > trip.severe || bal < -trip.high {
                    trip.rush
                } else if imb > trip.middle || bal < -trip.medium {
                    trip.hurry
                } else if imb > trip.small || bal < -trip.low {
                    trip.advance
                } else if imb > trip.slight || bal < -trip.minimal {
                    trip.pull
                } else {
                    0
                };
                if pull > 0 {
                    d = d.min((d - pull).max(n + trip.earliest));
                }
            }
            if d < n + trip.ready
                && let Some(h) = self.cb_home_star(s)
            {
                z = h;
            }
        }
        s.ai.station_fly_to = (z, d);
        if cancel {
            station_order(s, Order::none(), false);
        }
    }

    /// Ветки «база дома» с тягами генератора базы `rng`: при бое — переезд (`в ≥ 45`, местный баланс
    /// ≤ −10, звезда созвездия — `I[0, n − 1]`), цикл похищений — только без боя, переставление при бое — с местным
    /// балансом в оценке точки. База не `CB`, не дома, со звездой перелёта или приказом — `Stay` без тяг.
    pub(crate) fn cb_home_draws(&self, s: &Ship, rng: &mut ShipRng) -> CbHome {
        let trip = &self.rules.balance.base_trip;
        if self.station_kind(s.id) != "CB" {
            return CbHome::Stay;
        }
        let Some(star) = self.stars.get(&s.star) else {
            return CbHome::Stay;
        };
        if star.ai.dominion != s.id || s.ai.station_fly_to.0 != 0 || s.order.kind != OrderKind::None
        {
            return CbHome::Stay;
        }
        let battle = star.ai.battle;
        let age = s.ai.station_age;
        let bal =
            battle.then(|| crate::ai::forces::Balance::new(&crate::ai::view::View::new(self), s));
        if let Some(b) = &bal
            && age >= trip.age
            && b.at((s.x, s.y)) <= -trip.penalty
        {
            let c = star.ai.constellation;
            let cands: Vec<StarId> = self
                .stars
                .values()
                .filter(|x| {
                    x.ai.constellation == c
                        && x.id != s.star
                        && x.ai.control[0] == crate::ai::view::SIDE_PIRATES
                        && !x.ai.faction
                        && !x.ai.battle
                        && x.ai.dominion == 0
                        && !self.star_protected(x.id)
                })
                .map(|x| x.id)
                .collect();
            if !cands.is_empty() {
                let k = rng.int(0, cands.len() as i32 - 1) as usize;
                return CbHome::Relocate(cands[k]);
            }
        }
        let picks = !s.ai.pickups.is_empty();
        if !picks && !battle && age >= trip.lottery {
            let roll = rng.int(1, 100);
            let gate = remap(
                f64::from(age),
                f64::from(trip.lottery),
                trip.late,
                100.0,
                trip.gate,
            )
            .round_ties_even() as i32;
            if roll > gate && self.cb_cycle_ok(s) {
                return CbHome::Cycle;
            }
        }
        if picks
            || age < trip.move_age
            || self
                .ships
                .in_star(s.star)
                .any(|x| x.hyper && x.ai.kidnapped)
        {
            return CbHome::Stay;
        }
        let value =
            |p: (f64, f64)| self.cb_spot_value(s, p) + bal.as_ref().map_or(0.0, |b| b.at(p));
        let o0 = value((s.x, s.y));
        let mut best: Option<(f64, (f64, f64))> = None;
        for _ in 0..trip.trials {
            let p = self.station_spot(s.star, s.id, rng);
            let v = value(p);
            if self.far_from_stations(s, p) && best.is_none_or(|b| v >= b.0) {
                best = Some((v, p));
            }
        }
        let Some((mut bv, mut bp)) = best else {
            return CbHome::Stay;
        };
        if (o0 > 0.0 && bv < o0 + trip.gain) || bv < o0 + trip.gain_min {
            return CbHome::Stay;
        }
        let safe = star.safe_radius;
        let mut r = trip.radius;
        for _ in 0..trip.refinements {
            let x = bp.0 + f64::from(rng.int(-100, 100)) * 0.01 * r;
            let y = bp.1 + f64::from(rng.int(-100, 100)) * 0.01 * r;
            let v = value((x, y));
            if self.far_from_stations(s, (x, y))
                && x * x + y * y >= trip.safety * safe * safe
                && v >= bv
            {
                (bv, bp) = (v, (x, y));
                r *= trip.shrink;
            }
        }
        CbHome::Move(bp.0, bp.1)
    }

    /// Итог ветки «база дома»: приказ 7 и новый возраст переноса.
    pub(crate) fn cb_home_apply(&mut self, id: ShipId, home: CbHome) {
        let trip = &self.rules.balance.base_trip;
        if let CbHome::Relocate(z) = home {
            // Переезд при бое: доминион сразу, звезда перелёта, вылет завтра, `в := (в − 150) div 2`.
            let n = self.day as i32;
            let Some(s) = self.ships.get_mut(&id) else {
                return;
            };
            let from = s.star;
            s.ai.station_age = (s.ai.station_age - trip.departure).div_euclid(trip.age_div);
            s.ai.station_fly_to = (z, n + 1);
            if let Some(x) = self.stars.get_mut(&from) {
                x.ai.dominion = 0;
            }
            if let Some(x) = self.stars.get_mut(&z) {
                x.ai.dominion = id;
            }
            return;
        }
        let Some(s) = self.ships.get_mut(&id) else {
            return;
        };
        let (cut, at, days) = match home {
            CbHome::Stay | CbHome::Relocate(_) => return,
            CbHome::Cycle => (trip.cycle, (s.x, s.y), trip.travel),
            CbHome::Move(x, y) => (trip.shift, (x, y), 0),
        };
        s.ai.station_age = (s.ai.station_age - cut).div_euclid(trip.age_div);
        let order = Order {
            kind: OrderKind::Teleport,
            state: days,
            obj: s.star,
            x: at.0,
            y: at.1,
        };
        station_order(s, order, true);
    }

    /// Ближайшая другая станция видов 6…13 дальше 700 от точки `p`.
    fn far_from_stations(&self, s: &Ship, p: (f64, f64)) -> bool {
        self.ships
            .in_star(s.star)
            .filter(|x| x.id != s.id && x.is_station() && !x.hyper)
            .all(|x| (x.x - p.0).hypot(x.y - p.1) > self.rules.balance.base_trip.separation)
    }

    /// Оценка точки переставления: цена предметов звезды в радиусе захвата базы от `p`, которые захват
    /// берёт, `/ max(10, мини(2)) · remap(в; 30 → 0,3, 90 → 1)`; без годного захвата — 0.
    pub(crate) fn cb_spot_value(&self, s: &Ship, p: (f64, f64)) -> f64 {
        let trip = &self.rules.balance.base_trip;
        let Some(hook) = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == crate::ai::view::HOOK && i.installed && !i.broken)
        else {
            return 0.0;
        };
        let Some(star) = self.stars.get(&s.star) else {
            return 0.0;
        };
        if !self.usable_by_tech(s, hook) {
            return 0.0;
        }
        let r = self.hook_radius(s, hook);
        let power = self.hook_strength(s, hook);
        let sum: f64 =
            star.ai
                .items
                .iter()
                .filter(|i| {
                    i.size <= power
                        && matches!(i.kind, 0..=22 | 26..=34 | 36..=68 | 71)
                        && (i.x - p.0).powi(2) + (i.y - p.1).powi(2) <= r * r
                        && !crate::aim::named_script_item(self, i.id)
                        && self.ai.space_gear.get(&i.id).is_none_or(|g| g.destroy <= 0)
                        && !star.items.iter().any(|item| {
                            item.id == i.id && item.config_name.contains("ExampleAsteroid")
                        })
                })
                .map(|i| f64::from(i.price))
                .sum();
        let mini = self
            .galaxy_money(crate::money::Size::Mini, 2)
            .max(trip.money_min) as f64;
        sum / mini
            * remap(
                f64::from(s.ai.station_age),
                trip.age_min,
                trip.age_max,
                trip.young,
                1.0,
            )
    }

    /// Цикл похищений баз `CB`: корабль звезды `star`,
    /// который в эти сутки начинает уход в гипер (`End::Depart`) из коалиционной звезды в коалиционную, проверяют базы
    /// `CB` звёзд по списку расстояний (с элемента 1 до первой звезды дальше 40; игроку — только видимых созвездий).
    /// База — в своей звезде «в гипере» с приказом 7 в неё же и `d` > 1; тяги — ГПСЧ базы. Похищенный летит к базе:
    /// `d` базы + `I[1, 10]` суток, «похищен»; обход баз не обрывается, но похищенный дальше отсеивается.
    pub(crate) fn cb_abductions(
        &mut self,
        star: StarId,
        ids: &[ShipId],
        plans: &mut std::collections::BTreeMap<ShipId, crate::plan::Plan>,
    ) {
        let trip = &self.rules.balance.base_trip;
        let coalition = |w: &World, z: StarId| {
            w.stars
                .get(&z)
                .is_some_and(|st| st.ai.control[0] == SIDE_COALITION)
        };
        if !coalition(self, star) {
            return;
        }
        let leaving: Vec<ShipId> = ids
            .iter()
            .copied()
            .filter(|id| {
                plans.get(id).is_some_and(
                    |p| matches!(p.end, crate::plan::End::Depart { to, .. } if coalition(self, to)),
                )
            })
            .collect();
        if leaving.is_empty() {
            return;
        }
        let bases: Vec<(StarId, ShipId, u32)> = {
            let v = crate::ai::view::View::new(self);
            v.stars_by_dist(star)
                .into_iter()
                .filter(|&z| z != star)
                .take_while(|&z| v.dist_round(star, z) <= trip.reach)
                .filter_map(|z| {
                    let b = self.stars.get(&z)?.ai.dominion;
                    let s = self.ships.get(&b)?;
                    (s.star == z
                        && s.hyper
                        && s.order.kind == OrderKind::Teleport
                        && s.order.obj == z
                        && s.order.state as i32 > 1
                        && self.station_kind(b) == "CB")
                        .then_some((z, b, s.order.state))
                })
                .collect()
        };
        for id in leaving {
            for &(z, b, d) in &bases {
                let Some(s) = self.ships.get(&id) else {
                    break;
                };
                if s.ai.kidnapped {
                    break;
                }
                let player = self.is_player_ship(s);
                if player && !self.constellation_visible(id, z) {
                    continue;
                }
                let mut rng = ShipRng(self.ships[&b].ai.rng);
                let took = self.abduct_draws(s, player, &mut rng);
                let days = took.then(|| d + rng.int(1, trip.wait) as u32);
                if let Some(x) = self.ships.get_mut(&b) {
                    x.ai.rng = rng.0;
                }
                if let Some(days) = days {
                    if let Some(p) = plans.get_mut(&id) {
                        p.end = crate::plan::End::Depart { to: z, days };
                        p.order.obj = z;
                    }
                    if let Some(s) = self.ships.get_mut(&id) {
                        s.ai.kidnapped = true;
                        s.order.obj = z;
                    }
                    self.script_log
                        .push(format!("база {b}: похищен корабль {id} в звезду {z}"));
                }
            }
        }
    }

    /// Проверки корабля `s` у базы: обычный корабль не вида «пират» и не
    /// в пиратском положении (владелец не важен), без привязки к скрипту (у игрока его записи в группах скриптов — не
    /// привязка), без замка приказов скрипта, без артефакта гиперпрыжка; охраняемый игроком — пропуск при `I[1, 100] > 70`; игрок — с суток `300 + 200 / м` и при
    /// `I[0, 100] · м ≥ 40`, дальше как рейнджер; транспорт — всегда; рейнджер — по главной карьере: торговец
    /// `I[1, 100] > 30`, воин `> 70`, пират `> 50`.
    fn abduct_draws(&self, s: &Ship, player: bool, rng: &mut ShipRng) -> bool {
        let trip = &self.rules.balance.base_trip;
        if s.is_station()
            || s.look.label == LABEL_PIRATE
            || matches!(s.ai.standing, 6..=8)
            || s.ai.script_absolute != 0
            || self.script_bound(s)
            || s.gear
                .artifacts
                .iter()
                .any(|a| a.kind == 34 && a.installed && !a.broken)
        {
            return false;
        }
        let guarded = crate::ai::view::View::new(self).is_guarded(s.id);
        if guarded && rng.int(1, 100) > trip.guard {
            return false;
        }
        if player {
            let m = crate::econ::duration_mult(
                &self.rules.balance.economy.duration,
                crate::econ::level(self, 7),
            );
            if f64::from(self.day) < trip.grace + trip.extra / m
                || f64::from(rng.int(0, 100)) * m < trip.barrier
            {
                return false;
            }
        }
        if s.look.label == crate::ai::view::LABEL_TRANSPORT && !player {
            return true;
        }
        if s.look.label != crate::ai::view::LABEL_RANGER && !player {
            return false;
        }
        let limit = match crate::gov::main_career(s) {
            "Trader" => trip.trader,
            "Warrior" => trip.warrior,
            _ => trip.other,
        };
        rng.int(1, 100) > limit
    }

    /// Созвездие звезды `z` видно (`SectorVisible`) игроку `sid`.
    fn constellation_visible(&self, sid: ShipId, z: StarId) -> bool {
        let Some(c) = self.stars.get(&z).map(|s| s.ai.constellation) else {
            return false;
        };
        self.ai
            .constellations
            .iter()
            .find(|x| x.id == c)
            .is_none_or(|x| self.constellation_open_for(Some(sid), x))
    }

    pub(crate) fn cb_cycle_results(
        &mut self,
        star: StarId,
        plans: &std::collections::BTreeMap<ShipId, crate::plan::Plan>,
    ) {
        use crate::plan::End;
        let bases: Vec<ShipId> = (plans.iter())
            .filter(|(_, p)| matches!(p.end, End::TeleportIn))
            .map(|(&id, _)| id)
            .filter(|id| {
                // Звезда-источник (`End::TeleportOut`) — эта же: база похода, возврата или «переноса» пришла из другой.
                (self.ships.get(id)).is_some_and(|s| s.order.obj == star && s.from_star == star)
                    && self.station_kind(*id) == "CB"
            })
            .collect();
        if bases.is_empty() {
            return;
        }
        let taken = self.ships.in_star(star).any(|x| x.ai.kidnapped);
        let free = self.ships.in_star(star).any(|x| {
            x.look.label == LABEL_PIRATE
                && crate::targets::in_space(x)
                && !self.script_bound(x)
                && matches!(x.order.kind, OrderKind::None | OrderKind::Fly)
        });
        let key = match (taken, free) {
            (false, _) => "Talk.PirateClan.RuinTalkAfterAbduct.Failure",
            (true, false) => "Talk.PirateClan.RuinTalkAfterAbduct.SuccessNoPirate",
            _ => "Talk.PirateClan.RuinTalkAfterAbduct.Success",
        };
        let Some(text) = self.lines_opt(key) else {
            return;
        };
        let day = self.day as i32;
        let watching: Vec<ShipId> = (self.players.values())
            .filter_map(|p| self.ships.get(&p.ship))
            .filter(|s| s.star == star)
            .filter(|s| {
                crate::targets::in_space(s)
                    || plans.get(&s.id).is_some_and(|p| {
                        matches!(
                            p.end,
                            End::TakeOff | End::Depart { .. } | End::JumpArrive | End::HoleExit
                        )
                    })
            })
            .map(|s| s.id)
            .collect();
        for b in bases {
            let name = crate::talk::yellow(&self.full_ship_name(b));
            for &sid in &watching {
                let text = format!("{name}\n{text}");
                if let Some(i) = self.upsert_message(sid, "", 1, day, text) {
                    self.message_targets(sid, i, [b, 0, 0], [0; 3], 0);
                }
            }
        }
    }

    /// Условия цикла похищений после отсева: в звезде нет похищенного, ≥ 5 свободных пиратов, в звёздах
    /// ≤ 40 есть коалиционный корабль с прыжком в коалиционную звезду (путь ≥ 2 суток).
    fn cb_cycle_ok(&self, s: &Ship) -> bool {
        let trip = &self.rules.balance.base_trip;
        // Мешает любая привязка и замок приказов; записи игрока в группах скриптов — не привязка.
        let free_of_script = |x: &Ship| x.ai.script_absolute == 0 && !self.script_bound(x);
        let here = |x: &&Ship| x.star == s.star && !x.hyper;
        if self.ships.in_star(s.star).any(|x| x.ai.kidnapped) {
            return false;
        }
        let free = self
            .ships
            .values()
            .filter(here)
            .filter(|x| {
                x.look.label == LABEL_PIRATE
                    && x.planet.is_none()
                    && x.docked.is_none()
                    && free_of_script(x)
                    && matches!(x.order.kind, OrderKind::None | OrderKind::Fly)
            })
            .count();
        if free < trip.free {
            return false;
        }
        let coalition = |z: StarId| {
            self.stars
                .get(&z)
                .is_some_and(|st| st.ai.control[0] == SIDE_COALITION && !st.ai.faction)
        };
        self.ships.values().any(|x| {
            x.star != s.star
                && !x.hyper
                && x.planet.is_none()
                && x.order.kind == OrderKind::Jump
                && x.owner != 7
                && x.docked.is_none()
                && matches!(x.ship_type, 1 | 2) // рейнджер или транспорт
                && free_of_script(x)
                && coalition(x.star)
                && coalition(x.order.obj)
                && self.star_dist(s.star, x.star).is_some_and(|d| d.round_ties_even() <= trip.cycle_radius)
                && self.hyper_days(x.star, x.order.obj) >= trip.hyper
        })
    }

    /// Конец суток станций звезды, у которых он не прошёл в их собственных сутках ([`World::station_ended`]) и которые не
    /// под управлением скрипта.
    pub(crate) fn stations_day(&mut self, star: StarId) {
        let ended = std::mem::take(&mut self.station_ended);
        let ids: Vec<ShipId> = (self.ships.in_star(star))
            .filter(|s| s.is_station() && !ended.contains(&s.id) && !self.script_holds(s.id))
            .map(|s| s.id)
            .collect();
        for id in ids {
            self.cb_age_day(id);
            self.station_day_end(id);
        }
    }

    /// Конец своих суток станции `id`: поход базы `CB`, затем «лететь к звезде»: уже в ней — цель и день снимаются; иначе, если день вылета ≤ N, — телепорт к ней. Станции в гипере и с
    /// приказом 7 — нет.
    pub(crate) fn station_day_end(&mut self, id: ShipId) {
        let Some(s) = self.ships.get(&id) else {
            return;
        };
        if s.ai.station_fly_to.0 == 0 && self.station_kind(id) != "CB" {
            return;
        }
        let mut s = s.clone();
        self.station_end(&mut s);
        self.ships.insert(id, s);
    }

    /// Конец суток на копии станции `s` — и для вида следующих кораблей звезды ([`World::preview_station`]).
    pub(crate) fn station_end(&self, s: &mut Ship) {
        if !Self::station_flies(s) || s.order.kind == OrderKind::Teleport {
            return;
        }
        self.cb_trip_day(s);
        let n = i64::from(self.day);
        let (to, when) = s.ai.station_fly_to;
        if to == 0 {
            return;
        }
        if to == s.star {
            s.ai.station_fly_to = (0, 0);
        } else if i64::from(when) <= n && self.stars.contains_key(&to) {
            let (rng, order) = self.station_departure(s, to, self.rules.balance.base_trip.travel);
            s.ai.rng = rng;
            station_order(s, order, true);
        }
    }
}

/// Приказ своей логики станции с признаком «абсолютный»: под замком приказов скрипта не ставится и не снимается; тяги точки прихода и возраст переноса от замка не зависят.
fn station_order(s: &mut Ship, order: Order, absolute: bool) {
    if s.ai.script_absolute == 0 {
        s.order = order;
        s.ai.absolute = absolute;
    }
}
