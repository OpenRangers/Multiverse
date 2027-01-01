//! Общие блоки решений: очереди доступных планет, «ближайшая цель», случайные точки.

use super::rng::ShipRng;
use super::view::*;
use crate::model::*;
use crate::path::{Pt, polar};

/// Куда ИИ посылает корабль.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    Land(PlanetId),
    Jump(StarId),
    Fly(Pt),
    /// Следовать за кораблём в режиме слежения.
    Follow(ShipId, u32),
    /// Причалить к станции или кораблю.
    Dock(ShipId),
    /// Взлёт с планеты или станции.
    TakeOff,
    /// В чёрную дыру (приказ 4): полёт к точке дыры своей звезды и вход; точка дыры хранится в полях приказа.
    Hole(u32, Pt),
}

impl Goal {
    pub fn order(self) -> Order {
        match self {
            Goal::Land(p) => Order::land(p),
            Goal::Dock(t) => Order::land(t | OBJ_SHIP_BIT),
            Goal::Jump(s) => Order {
                kind: OrderKind::Jump,
                obj: s,
                ..Order::default()
            },
            // Точка хранится как `f32`.
            Goal::Fly((x, y)) => Order::fly(f64::from(x as f32), f64::from(y as f32)),
            Goal::TakeOff => Order {
                kind: OrderKind::TakeOff,
                ..Order::default()
            },
            Goal::Hole(h, (x, y)) => Order {
                kind: OrderKind::Hole,
                obj: h,
                x,
                y,
                ..Order::default()
            },
            Goal::Follow(s, mode) => Order {
                kind: OrderKind::Follow,
                state: mode,
                obj: s,
                ..Order::default()
            },
        }
    }
}

/// Запись очереди: планета и её звезда.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub planet: PlanetId,
    pub star: StarId,
}

impl Entry {
    /// Цель приказа: посадка в своей звезде, иначе прыжок.
    pub fn goal(self, here: StarId) -> Goal {
        if self.star == here {
            Goal::Land(self.planet)
        } else {
            Goal::Jump(self.star)
        }
    }
}

fn star_entries(v: &View, star: StarId, mut ok: impl FnMut(&Planet) -> bool, out: &mut Vec<Entry>) {
    for p in v.planets_of(star) {
        if ok(p) {
            out.push(Entry { planet: p.id, star });
        }
    }
}

/// Только планеты текущей звезды по условию (очереди клана, военного, доминатора); без положительной скорости и в звезде
/// своей фракции — пусто.
pub fn local_queue(v: &View, s: &Ship, ok: impl FnMut(&Planet) -> bool) -> Vec<Entry> {
    let mut out = Vec::new();
    if s.speed <= 0.0 || v.w.stars.get(&s.star).is_some_and(|st| st.ai.faction) {
        return out;
    }
    star_entries(v, s.star, ok, &mut out);
    out
}

/// Очередь торговца, лайнера, дипломата.
pub fn trader_queue(v: &View, s: &Ship) -> Vec<Entry> {
    let w = v.w;
    let radius = v.jump_radius(s);
    let here = s.star;
    let home = s.ai.home;
    let last = s.ai.last_planet;
    // Родная планета: **точное** расстояние до её звезды против дальности прыжка —
    // при 17,03 и дальности 17 она не в радиусе (округлённое давало «в радиусе» и слало торговца домой).
    if home != 0
        && home != last
        && let Some(hp) = w.planets.get(&home)
        && w.star_dist(here, hp.star)
            .is_some_and(|d| d <= radius as f64)
        && v.hull_points(s)
            .is_none_or(|(wt, cur)| cur * v.w.rules.balance.conduct.hull > wt)
        && coalition(hp.owner)
    {
        return vec![Entry {
            planet: home,
            star: hp.star,
        }];
    }
    let last_star = w.planets.get(&last).map(|p| p.star);
    let cur_dominated = v.dominated(here) || w.stars.get(&here).is_some_and(|st| st.ai.faction);
    let mut queue = Vec::new();
    let mut min_ships: Option<usize> = None;
    for st in v.stars_by_dist(here) {
        if st != here && v.dist_round(here, st) > radius {
            break;
        }
        let Some(star) = w.stars.get(&st) else {
            continue;
        };
        // Число кораблей — по списку звезды вместе с идущими в гипер.
        let count = v.listed_in(st);
        let ok_count = count <= v.w.rules.balance.conduct.ships
            || min_ships.is_none_or(|m| count <= m)
            || queue.is_empty();
        if !ok_count
            || v.dominated(st)
            || star.ai.constellation == FORBIDDEN_CONSTELLATION
            || star.ai.faction
        {
            continue;
        }
        let allow = last_star == Some(here) || st == here || cur_dominated;
        let before = queue.len();
        star_entries(
            v,
            st,
            |p| (coalition(p.owner) || p.owner == OWNER_PIRATES) && p.id != last && allow,
            &mut queue,
        );
        if queue.len() > before {
            min_ships = Some(min_ships.map_or(count, |m| m.min(count)));
        }
    }
    queue
}

/// Очередь рейнджера: звёзды в радиусе прыжка; планета не доминаторская, не последняя
/// посадка, и корабль в страхе или отношение планеты к нему не враждебное (`ranger::planet_relation`). `fear` — итог
/// первого пересчёта страха за сутки.
pub fn ranger_queue(v: &View, s: &Ship, fear: bool) -> Vec<Entry> {
    let w = v.w;
    let radius = v.jump_radius(s);
    let mut queue = Vec::new();
    if s.speed <= 0.0 {
        return queue;
    }
    for st in v.stars_by_dist(s.star) {
        if st != s.star && v.dist_round(s.star, st) > radius {
            break;
        }
        let Some(star) = w.stars.get(&st) else {
            continue;
        };
        // Созвездие 20 исключено в очередях с обходом звёзд: звезда пропускается, обход идёт дальше. Смотрится
        // раньше своей фракции: та обход прекращает.
        if star.ai.constellation == FORBIDDEN_CONSTELLATION {
            continue;
        }
        if star.ai.faction {
            break;
        }
        star_entries(
            v,
            st,
            |p| {
                p.owner != OWNER_DOMINATORS
                    && p.owner != 6
                    && p.id != s.ai.last_planet
                    && (fear
                        || super::ranger::planet_relation(v, p, s)
                            >= v.w.rules.balance.conduct.landing)
            },
            &mut queue,
        );
    }
    queue
}

/// Очередь независимого пирата.
pub fn pirate_queue(v: &View, s: &Ship) -> Vec<Entry> {
    let w = v.w;
    let radius = v.jump_radius(s);
    let mut queue = Vec::new();
    if s.speed <= 0.0 {
        return queue;
    }
    for st in v.stars_by_dist(s.star) {
        if st != s.star && v.dist_round(s.star, st) > radius {
            break;
        }
        let Some(star) = w.stars.get(&st) else {
            continue;
        };
        // Порядок проверок — как у рейнджера.
        if star.ai.constellation == FORBIDDEN_CONSTELLATION {
            continue;
        }
        if star.ai.faction {
            break;
        }
        star_entries(
            v,
            st,
            |p| (coalition(p.owner) || p.owner == OWNER_PIRATES) && p.owner != OWNER_DOMINATORS,
            &mut queue,
        );
    }
    queue
}

/// Ближайшая к кораблю запись среди подряд идущих записей текущей звезды в начале очереди; иначе первая запись.
pub fn nearest_in_queue(v: &View, s: &Ship, q: &[Entry]) -> Option<Entry> {
    let first = *q.first()?;
    if first.star != s.star {
        return Some(first);
    }
    let mut best = first;
    let mut best_d = f64::MAX;
    for e in q.iter().take_while(|e| e.star == s.star) {
        if let Some(p) = v.w.planets.get(&e.planet) {
            let (x, y) = v.planet_pos(p);
            let d = (s.x - x).powi(2) + (s.y - y).powi(2);
            if d < best_d {
                best_d = d;
                best = *e;
            }
        }
    }
    Some(best)
}

/// Круглая оценка «ходов в пути»: `round(расстояние / (скорость + 1)) + 1`.
pub fn turns(distance: f64, speed: f64) -> i64 {
    (distance / (speed + 1.0)).round_ties_even() as i64 + 1
}

/// Точка «вокруг первой планеты»: радиус орбиты первой планеты, угол `I[0, 359]`.
pub fn orbit_point(v: &View, star: StarId, rng: &mut ShipRng) -> Pt {
    let angle = rng.int(0, 359);
    let r = v.planets_of(star).first().map_or(0.0, |p| p.orbit_r);
    polar(f64::from(angle), r)
}

pub fn box_point_with(cfg: &crate::balance::Conduct, rng: &mut ShipRng) -> Pt {
    let x = rng.int(-cfg.area, cfg.area);
    let y = rng.int(-cfg.area, cfg.area);
    (f64::from(x), f64::from(y))
}

/// Точка свободного полёта: радиус `I[R+300, D]`, угол `U·360°`.
pub fn free_flight_point(v: &View, star: StarId, rng: &mut ShipRng) -> Pt {
    let Some(st) = v.w.stars.get(&star) else {
        return (0.0, 0.0);
    };
    let d = v.w.map_diameter(st);
    let lo = st.sys_radius + v.w.rules.balance.conduct.outer;
    let r = rng.int(lo as i32, d as i32);
    let a = rng.unit() * 360.0;
    polar(a, f64::from(r))
}
