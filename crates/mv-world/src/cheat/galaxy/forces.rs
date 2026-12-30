//! Порождение кораблей планетами и вызов кораблей в звезду игрока. Порождают планеты
//! своими генераторами, как в сутках (`birth.rs`); звёзды особой фракции пропускаются.

use super::Did;
use crate::ai::rng::ShipRng;
use crate::ai::view::{
    LABEL_DOMINATOR, LABEL_MILITARY, LABEL_PIRATE, OWNER_PIRATES, SIDE_COALITION, SIDE_DOMINATORS,
    SIDE_PIRATES, View, coalition,
};
use crate::birth::{Birth, CLAN_WARRIOR};
use crate::econ::{OWNER_EMPTY, remap};
use crate::model::*;

/// `KLISSANMAX`, `PIRATEMAX`: кораблей в звезде.
const FLEET: usize = 12;
/// `PIRATEMAX`, `WARRIORMAX`: созданных всего.
const BORN: usize = 500;
/// `WARRIORMAX`: гарнизон 2…6 при радиусе планеты 60…100.
const GARRISON: (f64, f64) = (2.0, 6.0);
const PLANET_SIZE: (f64, f64) = (60.0, 100.0);
/// `KLISSANCALL`, `PIRATECALL`: свободных остаётся в звезде; послано больше этого числа — стоп.
const STAY: usize = 2;
const SENT: usize = 20;
/// `PIRATES`: попыток найти обитаемую планету звезды.
const TRIES: usize = 6;

impl World {
    /// Звёзды стороны `side` по порядку, без звёзд особой фракции.
    fn side_stars(&self, side: u8) -> Vec<StarId> {
        (self.stars.values())
            .filter(|st| st.ai.control[0] == side && !st.ai.faction)
            .map(|st| st.id)
            .collect()
    }

    /// Обитаемые планеты звезды по порядку.
    fn peopled(&self, star: StarId) -> Vec<PlanetId> {
        (self.stars[&star].planets.iter().copied())
            .filter(|p| (self.planets.get(p)).is_some_and(|p| p.owner != OWNER_EMPTY))
            .collect()
    }

    /// Доминаторы звезды: в обычном космосе по последнему счёту и рождённые после него — второй
    /// код в те же сутки уже никого не добавит.
    fn dominators_in(&self, star: StarId) -> usize {
        let st = &self.stars[&star];
        st.ai.ship_counts[usize::from(LABEL_DOMINATOR)] as usize
    }

    /// Пираты клана в списке звезды, где бы они ни были, — в гипере корабль числится в звезде, куда летит; игрок тоже.
    /// Корабль своей фракции скрипта не в счёт.
    fn clan_in(&self, star: StarId) -> usize {
        (self.ships.in_star(star))
            .filter(|s| s.owner == OWNER_PIRATES)
            .filter(|s| s.look.label == LABEL_PIRATE || self.is_player_ship(s))
            .filter(|s| !self.own_script_faction(s.id))
            .count()
    }

    /// Порождение `b` планетой `pid` её генератором. Пират рождается без признака «главная пиратская», как у `BuyPirate`; воин клана — от пиратской планеты, чья бы она ни была.
    fn cheat_birth(&mut self, pid: PlanetId, b: Birth) {
        let Some(mut p) = self.planets.get(&pid).cloned() else {
            return;
        };
        let main = p.ai.main_pirate;
        let plain = matches!(b, Birth::Pirate { kind: 0, .. });
        if plain {
            p.ai.main_pirate = false;
            self.planets.get_mut(&pid).expect("есть").ai.main_pirate = false;
        } else if matches!(b, Birth::Pirate { .. }) {
            p.owner = OWNER_PIRATES;
        }
        let mut rng = ShipRng(p.ai.rng);
        self.birth(&p, &mut rng, b);
        if let Some(x) = self.planets.get_mut(&pid) {
            x.ai.rng = rng.0;
            x.ai.main_pirate = main;
        }
    }

    /// `KLISSANMAX`: в каждой звезде доминаторов обитаемые планеты по кругу рождают доминаторов до 12.
    pub(super) fn klissan_max(&mut self) -> Did {
        for star in self.side_stars(SIDE_DOMINATORS) {
            let planets = self.peopled(star);
            let have = self.dominators_in(star);
            for &pid in planets.iter().cycle().take(FLEET.saturating_sub(have)) {
                self.buy_dominator(pid, None, None);
            }
        }
        Did::Done
    }

    /// `PIRATEMAX`: в каждой звезде пиратов обитаемые планеты по кругу рождают воинов клана до 12 пиратов; с 500-го
    /// созданного (счёт общий) — не больше одного в каждой следующей звезде, и игроку пузырь `Sudden break`.
    pub(super) fn pirate_max(&mut self, sid: ShipId) -> Did {
        let warrior = Birth::Pirate {
            clan: true,
            kind: CLAN_WARRIOR,
            percent: 100,
        };
        let mut born = 0;
        for star in self.side_stars(SIDE_PIRATES) {
            let planets = self.peopled(star);
            let have = self.clan_in(star);
            for &pid in planets.iter().cycle().take(FLEET.saturating_sub(have)) {
                self.cheat_birth(pid, warrior);
                born += 1;
                if born >= BORN {
                    self.upsert_message(sid, "", 0, self.day as i32, "Sudden break".into());
                    break;
                }
            }
        }
        Did::Done
    }

    /// `WARRIORMAX`: военные обитаемым планетам звёзд коалиции до 2…6 (дробное — вверх), не больше 500 всего.
    pub(super) fn warrior_max(&mut self) -> Did {
        let mut left = BORN;
        for star in self.side_stars(SIDE_COALITION) {
            for pid in self.peopled(star) {
                let p = &self.planets[&pid];
                if !coalition(p.owner) {
                    continue;
                }
                let (a, z) = PLANET_SIZE;
                let want = remap(f64::from(p.size), a, z, GARRISON.0, GARRISON.1).ceil() as usize;
                let need = want.saturating_sub(self.home_ships(pid, LABEL_MILITARY));
                for _ in 0..need.min(left) {
                    self.cheat_birth(pid, Birth::Warrior { flagship: false });
                    left -= 1;
                }
            }
        }
        Did::Done
    }

    /// `PIRATES`: в каждой звезде коалиции и пиратов случайная планета (до 6 попыток найти обитаемую) рождает пирата.
    pub(super) fn pirates_everywhere(&mut self) -> bool {
        let sides = [SIDE_COALITION, SIDE_PIRATES];
        let stars: Vec<StarId> = (self.stars.values())
            .filter(|st| sides.contains(&st.ai.control[0]) && !st.ai.faction)
            .map(|st| st.id)
            .collect();
        for star in stars {
            let planets = self.stars[&star].planets.clone();
            if planets.is_empty() {
                continue;
            }
            let found = (0..TRIES).find_map(|_| {
                let pid = planets[self.sys_ri(0, planets.len() as i32 - 1) as usize];
                let owner = self.planets.get(&pid)?.owner;
                (owner != OWNER_EMPTY).then_some((pid, owner))
            });
            if let Some((pid, owner)) = found {
                let b = Birth::Pirate {
                    clan: owner == OWNER_PIRATES,
                    kind: 0,
                    percent: 100,
                };
                self.cheat_birth(pid, b);
            }
        }
        true
    }

    /// `KLISSANCALL`: лишние доминаторы — в звезду игрока; побеждены все три — никто, но код сработал.
    pub(super) fn klissan_call(&mut self, sid: ShipId) -> Did {
        if (0..3).any(|k| self.boss_outcome(k) == 0) {
            self.call_fleet(sid, SIDE_DOMINATORS, |s| s.look.label == LABEL_DOMINATOR);
        }
        Did::Done
    }

    /// `PIRATECALL`: то же для кораблей клана.
    pub(super) fn pirate_call(&mut self, sid: ShipId) -> Did {
        self.call_fleet(sid, SIDE_PIRATES, |s| {
            s.look.label == LABEL_PIRATE && s.owner == OWNER_PIRATES
        });
        Did::Done
    }

    /// Звёзды стороны `side` по удалению от звезды корабля `sid`, кроме неё самой и звёзд в бою: свободные (без приказа, в
    /// обычном космосе) корабли `mine` прыгают к ней, двое последних по списку остаются; после звезды, на которой
    /// послано больше 20, — стоп. Корабли своих фракций скриптов не в счёт, свободный босс — в счёт и летит. Кому приказ
    /// запретил скрипт, тот послан без приказа. Враг корабля остаётся (сейв игры).
    fn call_fleet(&mut self, sid: ShipId, side: u8, mine: fn(&Ship) -> bool) {
        let Some(to) = self.ships.get(&sid).map(|s| s.star) else {
            return;
        };
        let mut sent = 0;
        for star in View::new(self).stars_by_dist(to) {
            let st = &self.stars[&star];
            if star == to || st.ai.control[0] != side || st.ai.faction || st.ai.battle {
                continue;
            }
            let mut free: Vec<(u32, ShipId)> = (self.ships.in_star(star))
                .filter(|s| mine(s) && crate::targets::in_space(s))
                .filter(|s| s.order.kind == OrderKind::None && !self.own_script_faction(s.id))
                .map(|s| (s.list_pos, s.id))
                .collect();
            free.sort_unstable();
            for (_, id) in free.iter().take(free.len().saturating_sub(STAY)) {
                let jump = Order {
                    kind: OrderKind::Jump,
                    obj: to,
                    ..Order::none()
                };
                if self.give_order(*id, jump) {
                    self.ships.get_mut(id).expect("есть").ai.absolute = true;
                }
                sent += 1;
            }
            if sent > SENT {
                break;
            }
        }
    }
}
