//! Силы сторон звезды и местный баланс сил. Читают база `CB` в походе (дисбаланс `|C − 2,5·D| / max(0,001; P)` и баланс у базы), в
//! переезде и в оценке точки переставления при бое. Тяг ГПСЧ нет.
//!
//! Силы считаются раз в сутки при первом запросе ([`star_forces_day`], кеш `World::forces_day`) — общий для отступления
//! пирата и базы `CB`; [`star_forces`] — расчёт без кеша.

use super::power::{strength, weapon_usable};
use super::relation::{
    ST_ACTIVE_COALITION, ST_ACTIVE_PIRATE, ST_DOMINATOR, ST_MIL_COALITION, ST_MIL_PIRATE,
    ST_SPECIAL,
};
use super::view::{LABEL_MILITARY, LABEL_PIRATE, LABEL_TRANSPORT, View, kind_of};
use crate::model::*;

/// Коэффициент вклада доминатора по виду 0…7.
pub(crate) const DOM_K: [f64; 8] = [10.0, 5.0, 3.5, 2.0, 1.0, 1.0, 7.5, 0.0];

/// Годных орудий корабля.
fn guns(v: &View, s: &Ship) -> f64 {
    s.gear
        .equipment
        .iter()
        .filter(|i| weapon_usable(v.w, s, i))
        .count() as f64
}

/// Доля корпуса `прочность / вес`; без корпуса — 1.
fn hull_share(v: &View, s: &Ship) -> f64 {
    v.hull(s)
        .map_or(1.0, |h| f64::from(h.hp) / f64::from(h.size.max(1)))
}

/// Силы сторон звезды `star`: коалиция `C`, доминаторы и особая сторона `D`, пираты `P`. Вклад корабля —
/// `min(10, max(0,1, сила / средняя сила рейнджера)) · вес` (вес 1, −0,25 в гипере к звезде, −0,5 с прыжком в
/// космосе, −0,5 при корпусе < 25 %), у доминатора ×коэффициент вида; не считается пристыкованный без приказа к станции
/// любого вида, которая летит в другую звезду. Добавки за победы в системе — у рейнджеров, торговцев, пиратов и военных.
/// Силы сторон звезды за сутки: первый запрос суток считает по состоянию на этот момент, все
/// следующие в те же сутки получают те же числа.
pub fn star_forces_day(v: &View, star: StarId) -> (f64, f64, f64) {
    let day = v.w.day;
    if let Some(&(d, f)) = v.w.forces_day.lock().get(&star)
        && d == day
    {
        return f;
    }
    let f = star_forces(v, star);
    v.w.forces_day.lock().insert(star, (day, f));
    f
}

pub fn star_forces(v: &View, star: StarId) -> (f64, f64, f64) {
    let ruleset = &v.w.rules.balance.forces;
    let avg = v.avg_strength.max(1.0);
    let (mut c, mut d, mut p) = (0.0, 0.0, 0.0);
    for s in v.w.ships.in_star(star) {
        let away = s.docked.and_then(|b| v.w.ships.get(&b)).is_some_and(|b| {
            (6..=13).contains(&kind_of(b))
                && s.order.kind == OrderKind::None
                && b.ai.station_fly_to.0 != 0
                && b.ai.station_fly_to.0 != b.star
        });
        if away {
            continue;
        }
        let mut wt = 1.0;
        if s.hyper {
            wt -= ruleset.hyper;
        }
        if v.in_space(s) && s.order.kind == OrderKind::Jump {
            wt -= ruleset.jump;
        }
        if hull_share(v, s) < ruleset.low_hp {
            wt -= ruleset.damage;
        }
        let mut k = (strength(v, s) / avg).clamp(ruleset.strength_min, ruleset.strength_max) * wt;
        if let Some((dk, _)) = s.look.dominator {
            k *= v.w.rules.balance.factors.force[usize::from(dk.min(7))];
        }
        let side = s.ai.standing;
        match side {
            ST_MIL_COALITION | ST_ACTIVE_COALITION => c += k,
            ST_ACTIVE_PIRATE | ST_MIL_PIRATE => p += k,
            ST_DOMINATOR | ST_SPECIAL => d += k,
            _ => {}
        }
        if crate::death::is_ranger(s)
            || matches!(
                s.look.label,
                LABEL_TRANSPORT | LABEL_PIRATE | LABEL_MILITARY
            )
        {
            let w = s.ai.system_wins;
            let sq = |n: u16| f64::from(n) * f64::from(n) * k * ruleset.wins;
            c += sq(w[1]);
            p += sq(w[2]);
            match side {
                ST_MIL_COALITION | ST_ACTIVE_COALITION => c += sq(w[0]),
                ST_ACTIVE_PIRATE | ST_MIL_PIRATE => p += sq(w[0]),
                _ => {}
            }
        }
    }
    (c, d, p)
}

/// Дисбаланс сил звезды `|C − 2,5·D| / max(0,001; P)`.
pub fn imbalance(f: (f64, f64, f64)) -> f64 {
    imbalance_with(&Default::default(), f)
}
pub(crate) fn imbalance_with(cfg: &crate::balance::Forces, (c, d, p): (f64, f64, f64)) -> f64 {
    (c - cfg.dom_side * d).abs() / p.max(0.001)
}

/// Отношение станции `st` к кораблю `x`: 0 — враг; к
/// рейнджеру — запись отношения станции, не ниже 50 (игроку при её запрете стыковки — без границы); к
/// дрону-транклюкатору — как к его хозяину (без хозяина — 50); к прочим — 100.
pub fn station_relation(v: &View, st: &Ship, x: &Ship) -> i32 {
    let ruleset = &v.w.rules.balance.forces;
    if x.id == st.id {
        return 100;
    }
    let (sa, sb) = (st.ai.standing, x.ai.standing);
    if x.id == st.ai.enemy
        || st.id == x.ai.enemy
        || (sa == ST_DOMINATOR) != (sb == ST_DOMINATOR)
        || (sa == ST_SPECIAL) != (sb == ST_SPECIAL)
    {
        return 0;
    }
    if sa == ST_SPECIAL {
        return super::relation::special_pair(v, st, x);
    }
    let truce = st.ai.truce_with(x.id) || x.ai.truce_with(st.id);
    if !truce
        && ((sa == ST_MIL_COALITION && matches!(sb, ST_ACTIVE_PIRATE | ST_MIL_PIRATE))
            || (sa == ST_MIL_PIRATE && matches!(sb, ST_MIL_COALITION | ST_ACTIVE_COALITION)))
    {
        return 0;
    }
    if crate::death::is_ranger(x) {
        let r = v
            .ranger_index(x.id)
            .and_then(|i| st.ai.relations.get(i))
            .map_or(ruleset.neutral, |r| i32::from(*r));
        // Игроку при запрете стыковки на эту станцию — без нижней границы.
        let player = x.human || x.player.is_some();
        return if player && st.ai.no_landing {
            r
        } else {
            r.max(ruleset.floor)
        };
    }
    if let Some(d) = &x.ai.drone {
        return v
            .ship(d.master)
            .filter(|m| m.id != x.id && m.ai.drone.is_none())
            .map_or(ruleset.neutral, |m| station_relation(v, st, m));
    }
    100
}

/// Местный баланс сил базы: слагаемые по кораблям звезды считаются один раз, в точке — только расстояние.
pub struct Balance {
    distance: f64,
    /// Место, скорость и `сила / (орудий + 7) / опора · м` корабля.
    terms: Vec<(f64, f64, f64, f64)>,
}

impl Balance {
    /// Опора `max(1; сила базы / (орудий + 7) + средняя сила рейнджеров · 0,1 · ДК)`; по кораблям звезды: пристыкованный
    /// к базе, когда у неё нет звезды перелёта или она в ней, — `м = 0,75`; не в обычном космосе — пропуск; иначе 1;
    /// отношение базы: враг — `−м`, отлично — `м`, хорошо — `0,5·м`, прочее — пропуск; `м > 0` — ×ДК.
    pub fn new(v: &View, base: &Ship) -> Balance {
        let ruleset = &v.w.rules.balance.forces;
        let dk = hull_share(v, base).max(0.01);
        let opora = (strength(v, base) / (guns(v, base) + ruleset.guns)
            + v.avg_strength * ruleset.average * dk)
            .max(1.0);
        let z = base.ai.station_fly_to.0;
        let parked = z == 0 || z == base.star;
        let mut terms = Vec::new();
        for s in v.w.ships.values().filter(|s| s.star == base.star) {
            let mut m = if s.docked == Some(base.id) && parked {
                ruleset.docked
            } else if s.hyper || s.planet.is_some() || s.docked.is_some() {
                continue;
            } else {
                1.0
            };
            match station_relation(v, base, s) {
                ..=9 => m = -m,
                80.. => {}
                60..=79 => m *= ruleset.friend,
                _ => continue,
            }
            if m > 0.0 {
                m *= dk;
            }
            let (x, y) = if s.docked == Some(base.id) {
                (base.x, base.y)
            } else {
                (s.x, s.y)
            };
            terms.push((
                x,
                y,
                s.speed,
                strength(v, s) / (guns(v, s) + ruleset.guns) / opora * m,
            ));
        }
        Balance {
            terms,
            distance: ruleset.distance,
        }
    }

    /// Баланс в точке `p`: сумма `слагаемое · min(1; скорость / max(100; расстояние))`.
    pub fn at(&self, p: (f64, f64)) -> f64 {
        self.terms
            .iter()
            .map(|&(x, y, sp, k)| k * (sp / (x - p.0).hypot(y - p.1).max(self.distance)).min(1.0))
            .sum()
    }
}
