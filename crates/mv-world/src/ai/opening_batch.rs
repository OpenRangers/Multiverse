//! Срез начала решений остальных звёзд.
//! Здесь нет изменяемого мира. Запись состоит из сглаженных скоростей,
//! комплекта, расхода генератора корабля и остальных полей Opening.
//! Торговля, чужие отношения, события и запросы скриптов, общие номера,
//! генератор галактики, новости и заявки боя видят предшествующие записи
//! сразу: они остаются после проверки, строго в порядке звёзд.
use super::{LABEL_TRANSPORT, Opening, View, opening, smooth_enemy, takes_turn};
use crate::model::*;
use std::collections::BTreeMap;

#[derive(Default, Debug, Copy, Clone)]
pub struct StarStats {
    pub accepted: usize,
    pub replayed: usize,
    pub serial: usize,
    pub used: usize,
    pub ship_changed: usize,
    pub external_changed: usize,
    pub roster_changed: usize,
}

// Всё, что opening читает вне корабля. Правила на время расчёта неизменны.
// Для врага важна только итоговая сглаженная скорость.
// У дрона есть ещё зависимость от хозяина, его оставляем на обычном пути.
#[derive(PartialEq)]
struct Reads {
    day: u32,
    released: bool,
    pirate_held: bool,
    medical: bool,
    owner: Option<i32>,
    enemy: i32,
    jump: Option<u64>,
    trade: Option<(usize, usize, u64)>,
}

impl Reads {
    fn of(v: &View, s: &Ship, enemy: i32) -> Self {
        Self {
            day: v.w.day,
            pirate_held: s.look.label == super::LABEL_PIRATE && super::stay::under_script(v, s),
            released: v.w.released_today.get(&s.id) == Some(&v.w.day),
            medical: s.docked.is_some_and(|id| v.w.station_kind(id) == "MC"),
            owner: s
                .planet
                .and_then(|id| v.w.planets.get(&id))
                .map(|p| p.owner),
            enemy,
            jump: (s.order.kind == OrderKind::Jump)
                .then(|| v.w.star_dist(s.star, s.order.obj))
                .flatten()
                .map(f64::to_bits),
            trade: (s.look.label == LABEL_TRANSPORT && v.in_space(s)).then_some((
                v.coalition_stars,
                v.pirate_stars,
                v.avg_strength.to_bits(),
            )),
        }
    }
}

// Вызов скрипта может снять защиту предмета даже без записи в корабль.
// Один упорядоченный срез привязок на все планы. При расхождении
// пересчитываем раскладку на новом состоянии. Безымянная привязка предмет
// не защищает, но у перегруженного делает его годным.
fn protected(w: &World) -> impl Iterator<Item = (u32, bool)> + '_ {
    w.ai.scripts
        .scripts
        .iter()
        .flat_map(|s| s.items.iter())
        .filter(|item| item.id != 0)
        .map(|item| (item.id, !item.name.is_empty()))
}

pub(super) struct Plan {
    links: std::sync::Arc<Vec<(u32, bool)>>,
    weapons: std::sync::Arc<[crate::custom_weapons::CustomWeapon]>,
    links_changed: Option<bool>,
    entries: Vec<(ShipId, Reads, Box<Opening>)>,
    conflict: bool,
}

impl Plan {
    pub(super) fn take(&mut self, v: &View, s: &Ship, totals: &mut StarStats) -> Option<Opening> {
        if s.ai.drone.is_some() {
            return None;
        }
        // Нормальный обход идёт с конца. При рождении или смене цели
        // затронут только конкретный корабль, прочие результаты ещё годятся.
        let Some(i) = self.entries.iter().rposition(|e| e.0 == s.id) else {
            totals.roster_changed += 1;
            self.conflict = true;
            return None;
        };
        let (_, reads, start) = self.entries.swap_remove(i);
        if &start.original != s {
            totals.ship_changed += 1;
        } else if reads != Reads::of(v, s, smooth_enemy(v, s))
            || crate::artefacts::learned_tech(v, s) != start.patch.tech_knowledge
            || *self.links_changed.get_or_insert_with(|| {
                self.weapons.as_ref() != v.w.ai.custom_weapons.as_slice()
                    || !protected(v.w).eq(self.links.iter().copied())
            })
        {
            totals.external_changed += 1;
        } else {
            totals.used += 1;
            return Some(*start);
        }
        self.conflict = true;
        None
    }

    /// Код скрипта между отрезками прохода мог поменять привязки предметов или орудия.
    pub(super) fn recheck(&mut self) {
        self.links_changed = None;
    }

    pub(super) fn finish(self, totals: &mut StarStats) {
        totals.roster_changed += self.entries.len();
        if self.conflict || !self.entries.is_empty() {
            totals.replayed += 1;
        } else {
            totals.accepted += 1;
        }
    }
}

pub(super) fn prepare(
    w: &World,
    stars: &[StarId],
    totals: &mut StarStats,
) -> BTreeMap<StarId, Plan> {
    if stars.len() < 2
        || cfg!(feature = "rngtrace")
        || rayon::current_num_threads() <= 1
        || w.ai.decide_only.is_some()
    {
        totals.serial = stars.len();
        return BTreeMap::new();
    }
    let links = std::sync::Arc::new(protected(w).collect::<Vec<_>>());
    let weapons = std::sync::Arc::<[_]>::from(w.ai.custom_weapons.as_slice());
    let v = View::new(w);
    let plans = crate::parallel::ordered(stars, 1, |&sid| {
        let ids = v.ships_in(sid);
        let mut entries = Vec::with_capacity(ids.len());
        for &id in ids {
            let s = &w.ships[&id];
            if s.ai.drone.is_none() && takes_turn(&v, s) {
                let start = Box::new(opening(&v, s.clone()));
                let reads = Reads::of(&v, s, start.smoothed.ai.enemy_speed);
                entries.push((id, reads, start));
            }
        }
        (!entries.is_empty()).then_some((
            sid,
            Plan {
                links: links.clone(),
                weapons: weapons.clone(),
                links_changed: None,
                entries,
                conflict: false,
            },
        ))
    });
    let plans: BTreeMap<_, _> = plans.into_iter().flatten().collect();
    totals.serial = stars.len() - plans.len();
    plans
}
