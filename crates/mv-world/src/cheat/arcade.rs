//! `ARTEFACT` в бою аркады: случайная находка в трюм.

use super::Ctx;
use crate::loot::POOL_ANY;
use crate::model::*;

impl World {
    /// Находка — любая добыча, владелец — раса родной планеты игрока (нет планеты — его раса);
    /// место в трюме не проверяется. Добычи в данных нет — код молчит.
    pub(super) fn cheat_artefact(&mut self, c: Ctx) -> bool {
        if c.arcade.is_none() {
            return false;
        }
        let rng = self.ai.sys_rng;
        let z = self.sys_ri(1, 1_000_000_000) as u32;
        let home = (self.ships.get(&c.sid)).and_then(|s| self.planets.get(&s.ai.home));
        let maker = match home.map(|p| p.race) {
            Some(race @ 0..=4) => race as u8,
            _ => self.cheat_maker(c.sid),
        };
        let Some(it) = self.loot(POOL_ANY, maker, z, Some(c.sid)) else {
            self.ai.sys_rng = rng;
            return false;
        };
        self.cheat_hold(c.sid, vec![it]);
        true
    }
}
