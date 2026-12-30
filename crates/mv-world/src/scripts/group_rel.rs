//! Отношения групп скрипта: своего хранилища нет — уровень
//! сразу пишется числом в списки «отношения к рейнджерам» кораблей и планет (`AiShip::relations`,
//! `AiPlanet::relations`, место — номер рейнджера в `AiWorld::ranger_ids`), в те же байты, что меняют убийства, задания
//! и торговля. Читает записанное обычный расчёт отношений со всеми его правилами и подменами.

use crate::ai::view::LABEL_RANGER;
use crate::model::*;

pub(crate) fn level_value_with(cfg: &crate::balance::Balance, level: i64) -> u8 {
    match level {
        1 => cfg.scenarios.level_one,
        2 => cfg.scenarios.level_two,
        3 => cfg.scenarios.level_three,
        4 => cfg.scenarios.level_four,
        _ => cfg.scenarios.fallback,
    }
}

/// Рейнджер для списков отношений: вид 1 или человек (игрок тоже).
fn ranger(s: &Ship) -> bool {
    s.look.label == LABEL_RANGER || s.human || s.player.is_some()
}

impl World {
    /// Места рейнджеров группы `g` скрипта `script` в списке рейнджеров галактики (по порядку кораблей группы).
    fn group_ranger_slots(&self, script: usize, g: i32) -> Vec<usize> {
        let Some(rec) = self.ai.scripts.scripts.get(script) else {
            return Vec::new();
        };
        rec.ships
            .iter()
            .filter(|x| x.group == g)
            .filter(|x| self.ships.get(&x.ship).is_some_and(ranger))
            .filter_map(|x| self.ai.ranger_ids.iter().position(|r| *r == x.ship))
            .collect()
    }

    /// `SetRelationGroup(г1, г2, уровень)`: каждому кораблю группы `g1` в его списке — место каждого рейнджера группы
    /// `g2` := `v`. Корабль без списка (доминатор, военный) — пропуск; `g1 = g2` — ничего.
    pub(crate) fn set_relation_group(&mut self, script: usize, g1: i32, g2: i32, v: u8) {
        if g1 == g2 {
            return;
        }
        let slots = self.group_ranger_slots(script, g2);
        let Some(rec) = self.ai.scripts.scripts.get(script) else {
            return;
        };
        let ships: Vec<ShipId> = rec
            .ships
            .iter()
            .filter(|x| x.group == g1)
            .map(|x| x.ship)
            .collect();
        for k in ships {
            let Some(s) = self.ships.get_mut(&k) else {
                continue;
            };
            for &i in &slots {
                if let Some(r) = s.ai.relations.get_mut(i) {
                    *r = v;
                }
            }
        }
    }

    /// `SetRelationPlanet(планета, группа, уровень)`: в списке планеты место каждого рейнджера группы := `v`.
    pub(crate) fn set_relation_planet(&mut self, script: usize, planet: PlanetId, g: i32, v: u8) {
        let slots = self.group_ranger_slots(script, g);
        let Some(p) = self.planets.get_mut(&planet) else {
            return;
        };
        for i in slots {
            if let Some(r) = p.ai.relations.get_mut(i) {
                *r = v;
            }
        }
    }

    /// Отношения групп из файла при запуске скрипта: 0…4 — уровень, 5 — «не задавать»,
    /// прочее — «враждебно»; 1 → 2, затем 2 → 1.
    pub(crate) fn launch_relations(
        &mut self,
        script: usize,
        recs: &[mv_script::file::ScrRelation],
    ) {
        for r in recs {
            for (a, b, l) in [(r.g1, r.g2, r.rel12), (r.g2, r.g1, r.rel21)] {
                if l != 5 {
                    self.set_relation_group(
                        script,
                        a,
                        b,
                        level_value_with(&self.rules.balance, i64::from(l)),
                    );
                }
            }
        }
    }
}
