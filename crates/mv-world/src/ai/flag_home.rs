//! Перепривязка родной планеты флагмана: в патрульный день, сразу после взлёта из
//! гарнизона, флагман выбирает звезду и планету — где много военных, живёт его раса, рядом враг и нет другого флагмана.
//! Тяг нет. Сам он в эти сутки взлетает со старой планеты.

use super::power::strength_of;
use super::view::*;
use crate::econ::remap;
use crate::model::*;
use crate::path::r24;

/// Созвездие вне выбора.
const HIDDEN: u32 = 20;

fn is_flagship(s: &Ship) -> bool {
    s.is_military_flagship()
}

/// «Свои военные» планеты `planet` кроме `me`, где бы они ни были, — в порядке их списка.
fn own(w: &World, planet: PlanetId, me: ShipId) -> impl Iterator<Item = &Ship> {
    let guard = w.garrison.get(&planet);
    let ids = w.military_order.get(&planet).into_iter().flatten();
    ids.filter(move |id| **id != me)
        .filter_map(move |id| {
            let at_home = || guard?.iter().find(|s| s.id == *id);
            w.ships.get(id).or_else(at_home)
        })
        .filter(move |s| s.ai.home == planet)
}

/// Планета выбора: владелец-раса. Обходимая сейчас планета `p` вынута из мира.
fn settled<'a>(w: &'a World, p: &'a Planet, star: &'a Star) -> impl Iterator<Item = &'a Planet> {
    star.planets
        .iter()
        .filter_map(move |id| {
            if *id == p.id {
                Some(p)
            } else {
                w.planets.get(id)
            }
        })
        .filter(|x| (0..=4).contains(&x.owner))
}

/// Угроза звезде: ближайшие `⌊число звёзд / 5⌋` соседей под врагом, ближние весят больше.
fn threat(v: &View, star: StarId) -> f64 {
    let cfg = &v.w.rules.balance.garrison;
    let near = v.w.stars.len() / cfg.home_near;
    let mut sum = 0.0;
    for (j, id) in v.stars_by_dist(star).into_iter().enumerate().take(near + 1) {
        let Some(st) = v.w.stars.get(&id).filter(|_| j > 0) else {
            continue;
        };
        if st.ai.constellation == HIDDEN {
            continue;
        }
        let k = match st.ai.control[0] {
            _ if st.ai.faction => cfg.home_threat,
            SIDE_DOMINATORS => cfg.home_threat,
            SIDE_PIRATES => cfg.home_pirates,
            _ => continue,
        };
        sum = r24(sum + r24(k / (j as f64 + cfg.home_shift)));
    }
    sum
}

/// Оценка звезды; `None` — звезда не годится.
fn star_worth(v: &View, p: &Planet, s: &Ship, power: f64, id: StarId, st: &Star) -> Option<f64> {
    let w = v.w;
    let cfg = &w.rules.balance.garrison;
    if st.ai.control[0] != SIDE_COALITION || st.ai.faction || st.ai.constellation == HIDDEN {
        return None;
    }
    let (mut kin, mut guard, mut rivals) = (0, 0.0, 1.0);
    for x in settled(w, p, st) {
        kin += i32::from(x.race == s.race);
        for m in own(w, x.id, s.id) {
            let worth = remap(
                strength_of(w, m),
                r24(cfg.home_weak * power),
                cfg.home_weak_worth,
                r24(cfg.home_strong * power),
                cfg.home_strong_worth,
            );
            guard = r24(guard + worth);
            if is_flagship(m) {
                rivals = r24(rivals
                    * if m.race == s.race {
                        cfg.home_same_race
                    } else {
                        cfg.home_other_race
                    });
            }
        }
    }
    if kin == 0 || guard == 0.0 {
        return None;
    }
    let stations = w
        .ships
        .in_star(id)
        .filter(|x| x.is_station() && (2..=5).contains(&x.ai.standing))
        .count();
    let base = r24(r24(r24(f64::from(kin) * guard) * threat(v, id)) * rivals);
    Some(r24(base * (stations as f64 + cfg.home_stations)))
}

/// Новая родная планета флагмана `s`, стоящего на `p`. Наибольшая оценка, при равенстве — первая.
fn choose(v: &View, p: &Planet, s: &Ship) -> Option<PlanetId> {
    let w = v.w;
    let cfg = &w.rules.balance.garrison;
    let power = strength_of(w, s);
    let home = if s.ai.home == p.id {
        Some(p.star)
    } else {
        w.planets.get(&s.ai.home).map(|h| h.star)
    };
    let mut best: Option<(f64, &Star)> = None;
    for id in &v.star_ids {
        let st = &w.stars[id];
        let Some(mut worth) = star_worth(v, p, s, power, *id, st) else {
            continue;
        };
        if home == Some(*id) {
            worth = r24(worth * cfg.home_keep);
        }
        if best.is_none_or(|(b, _)| worth > b) {
            best = Some((worth, st));
        }
    }
    let mut to: Option<(f64, PlanetId)> = None;
    for x in settled(w, p, best?.1).filter(|x| x.race == s.race) {
        let mut worth = own(w, x.id, s.id).count() as f64;
        for _ in own(w, x.id, s.id).filter(|m| is_flagship(m)) {
            worth = r24(worth * cfg.home_flagship);
        }
        if x.id == s.ai.home {
            worth = r24(worth * cfg.home_keep);
        }
        if to.is_none_or(|(b, _)| worth > b) {
            to = Some((worth, x.id));
        }
    }
    to.map(|x| x.1)
}

/// Перепривязать флагмана `id`, только что взлетевшего с планеты `p`; прочим военным — ничего.
pub(crate) fn rebind(w: &mut World, p: &Planet, id: ShipId) {
    let Some(s) = w.ships.get(&id).filter(|s| is_flagship(s)) else {
        return;
    };
    let from = s.ai.home;
    let Some(to) = choose(&View::new(w), p, s).filter(|to| *to != from) else {
        return;
    };
    if let Some(list) = w.military_order.get_mut(&from) {
        list.retain(|x| *x != id);
    }
    w.military_order.entry(to).or_default().push(id);
    if let Some(s) = w.ships.get_mut(&id) {
        s.ai.home = to;
    }
}
