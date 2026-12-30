//! Что клиенту знать о кораблях звезды для щелчков на экране системы: кого
//! нельзя сканировать, звать на разговор и целить, на кого уже идут перехватчики, свои транклюкаторы, Террон «у
//! звезды». Щелчок решает по этому, что показать и какой приказ отдать; сами команды мир проверяет заново.

use crate::model::*;

/// Номера кораблей звезды игрока по возрастанию.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClickRules {
    /// «Без скана» (`NoScanToShip(корабль, 1)`); и свой корабль — запрет действует на щелчок по себе.
    pub no_scan: Vec<ShipId>,
    /// «Без разговора» (`NoTalkToShip(корабль, 1)`).
    pub no_talk: Vec<ShipId>,
    /// Нельзя целить.
    pub no_aim: Vec<ShipId>,
    /// На корабль уже идут перехватчики; и на свой — курсор смотрит любой корабль.
    pub swarmed: Vec<ShipId>,
    /// Свои транклюкаторы.
    pub drones: Vec<ShipId>,
}

impl World {
    /// Правила щелчков по кораблям звезды игрока `me`; в гипере — пусто.
    pub fn click_rules(&self, me: ShipId) -> ClickRules {
        let mut r = ClickRules::default();
        let Some(i) = self.ships.get(&me).filter(|s| !s.in_hyper()) else {
            return r;
        };
        for k in self.ships_in_star(i.star) {
            let put = |on: bool, v: &mut Vec<ShipId>| {
                if on {
                    v.push(k.id);
                }
            };
            put(k.ai.no_scan, &mut r.no_scan);
            put(crate::flagship::under_swarm(k), &mut r.swarmed);
            if k.id == me {
                continue;
            }
            put(k.ai.no_talk, &mut r.no_talk);
            put(self.ship_aimable(i, k.id).is_err(), &mut r.no_aim);
            put(self.own_drone(me, k.id), &mut r.drones);
        }
        r
    }

    /// Террон в состоянии «у звезды» `star`: дошёл и ушёл в гипер на месте.
    pub fn star_terron(&self, star: StarId) -> Option<ShipId> {
        self.terron_id().filter(|id| {
            self.terron_phase() == 2
                && self
                    .ships
                    .get(id)
                    .is_some_and(|t| t.hyper && t.star == star)
        })
    }
}
