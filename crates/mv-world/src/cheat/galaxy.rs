//! Коды звёзд и галактики: порождение и вызов кораблей ([`forces`]), предметы и гибель в космосе
//! ([`space`]), станция, секторы, пиратская база.

mod forces;

mod space;

use super::{Ctx, Did};
use crate::ai::view::{LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT};
use crate::gov_map::HIDDEN_SECTOR;
use crate::model::*;

/// `RNDBASE`: станций в звезде меньше этого числа.
const STATIONS: usize = 3;
/// Виды станций для `RNDBASE`: 6 `RC` … 12 `CB`, база клана входит.
const STATION_KINDS: std::ops::RangeInclusive<u8> = 6..=12;
/// `WEAPONSTRENGTH`: прибавка к наибольшему урону орудия, его потолок, отношение за орудие и у прочих.
const DAMAGE_ADD: (i32, i32) = (10, 20);
const DAMAGE_TOP: i32 = 255;
const GUN_RELATION: i32 = 50;
const HATE: i32 = -60;
/// «Пиратская карьера» рейнджера здесь — склонность 1, а не главная карьера (сейв игры: рейнджер 300 с карьерами
/// 39, 32, 29 и склонностью 1 — пират).
const PIRATE_LIKING: u8 = 1;
/// Маска владельцев события об отношениях: все расы, кроме пеленгов.
const ALL_BUT_PELENGS: i32 = 29;
/// `HATERANGERS`.
const RANGER_HATE: i32 = -80;
/// Раса пеленгов (владелец планеты).
const PELENG: i32 = 1;

impl World {
    /// Неизвестный код — `Miss`.
    pub(super) fn cheat_galaxy(&mut self, word: &str, c: Ctx) -> Did {
        match word {
            "KLISSANMAX" => self.klissan_max(),
            "PIRATEMAX" => self.pirate_max(c.sid),
            "WARRIORMAX" => self.warrior_max(),
            "KLISSANCALL" => self.klissan_call(c.sid),
            "PIRATECALL" => self.pirate_call(c.sid),
            "PIRATES" => (self.at_pirate_base(c) && self.pirates_everywhere()).into(),
            "DROP" => self.drop_nearest(c),
            "TENBOMB" => self.ten_bombs(c),
            "RANGERSDREAM" => self.rangers_dream(c),
            "BOOM" => self.boom(c),
            "HOLE" => self.cheat_hole(c),
            "RNDBASE" => self.random_base(c.sid),
            "WEAPONSTRENGTH" => self.weapon_strength(c),
            "HATERANGERS" => self.hate_rangers(c),
            "MAPSECTOR" => self.map_sector(c),
            "SHOWMAP" => self.show_map(c.sid),
            _ => Did::Miss,
        }
    }

    /// Игрок на пиратской базе (`PB`).
    fn at_pirate_base(&self, c: Ctx) -> bool {
        let dock = self.ships.get(&c.sid).and_then(|s| s.docked);
        c.arcade.is_none() && dock.is_some_and(|st| self.station_kind(st) == "PB")
    }

    /// `RNDBASE`: новая станция случайного вида, которого в звезде игрока ещё нет.
    fn random_base(&mut self, sid: ShipId) -> Did {
        let Some(star) = self.ships.get(&sid).map(|s| s.star) else {
            return Did::Miss;
        };
        let here: Vec<u8> = (self.ships.in_star(star))
            .filter(|s| s.is_station())
            .filter_map(crate::ruins::station_type)
            .collect();
        let free: Vec<u8> = STATION_KINDS.filter(|k| !here.contains(k)).collect();
        if here.len() >= STATIONS || free.is_empty() {
            return Did::Miss;
        }
        // Предел — по числу станций звезды: станция своего вида или вторая того же вида отнимает старшие виды.
        let top = free.len().min(STATION_KINDS.count() - here.len());
        let kind = free[self.sys_ri(1, top as i32) as usize - 1];
        self.place_station(kind, star, star);
        Did::Done
    }

    /// `WEAPONSTRENGTH`: орудия и отношения игрока, пиратов и рейнджеров-пиратов; прочие обычные корабли и планеты рас,
    /// кроме пеленгов, — против. Отношение военного — запись его родной планеты: каждый военный в космосе звёзд
    /// отнимает у неё ещё раз, у пеленгов тоже. Корабли других игроков партии не меняются.
    fn weapon_strength(&mut self, c: Ctx) -> Did {
        if !self.at_pirate_base(c) {
            return Did::Miss;
        }
        let sid = c.sid;
        let mut mates = crate::ship_deal::followers(self, sid);
        mates.extend(crate::ship_deal::pirate_mate_list(self, sid));
        // Порядок — звёзды галактики и их списки: от него зависит, какой из военных планеты станет врагом.
        let mut all: Vec<&Ship> = self.ships.values().collect();
        all.sort_unstable_by_key(|s| (s.star, s.list_pos));
        let list: Vec<(ShipId, bool)> = (all.into_iter())
            .filter(|s| s.id == sid || !self.is_player_ship(s))
            .filter_map(|s| match s.look.label {
                _ if s.id == sid => Some((s.id, true)),
                LABEL_PIRATE => Some((s.id, true)),
                LABEL_RANGER => Some((s.id, s.ai.preference == PIRATE_LIKING)),
                LABEL_TRANSPORT | LABEL_MILITARY => Some((s.id, false)),
                _ => None,
            })
            .collect();
        for (id, pirate) in list {
            if !pirate {
                if !mates.contains(&id) {
                    self.bump_relation(id, sid, HATE);
                }
                continue;
            }
            let guns: Vec<usize> = (self.ships[&id].gear.equipment.iter().enumerate())
                .filter(|(_, i)| i.installed && crate::shipcmd::is_weapon(i.kind))
                .map(|(i, _)| i)
                .collect();
            if guns.is_empty() {
                continue;
            }
            for &i in &guns {
                let add = self.sys_ri(DAMAGE_ADD.0, DAMAGE_ADD.1);
                if let Some(s) = self.ships.get_mut(&id) {
                    let top = &mut s.gear.equipment[i].dmg_max;
                    *top = (*top + add).min(DAMAGE_TOP).max(*top);
                }
                if id != sid {
                    self.bump_relation(id, sid, GUN_RELATION);
                }
            }
            self.refresh_ship_measures(id);
        }
        let planets: Vec<PlanetId> = (self.planets.values())
            .filter(|p| crate::ai::view::coalition(p.owner) && p.owner != PELENG)
            .map(|p| p.id)
            .collect();
        for p in planets {
            self.player_relation_add(p, sid, HATE);
        }
        self.reputation_event(3, -HATE, ALL_BUT_PELENGS);
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.career[1] = 100;
        }
        Did::Done
    }

    /// `HATERANGERS`: пираты, торговцы, лайнеры и дипломаты галактики — ко всем рейнджерам, игроки партии тоже.
    fn hate_rangers(&mut self, c: Ctx) -> Did {
        if !self.cheat_space(c) {
            return Did::Miss;
        }
        let ships: Vec<ShipId> = (self.ships.values())
            .filter(|s| matches!(s.look.label, LABEL_PIRATE | LABEL_TRANSPORT))
            .map(|s| s.id)
            .collect();
        for r in self.ai.ranger_ids.clone() {
            for &id in &ships {
                self.bump_relation(id, r, RANGER_HATE);
            }
        }
        Did::Done
    }

    /// Места в списке созвездий, скрытых на карте корабля `sid`, кроме созвездия `except`.
    fn hidden_sectors(&self, sid: ShipId, except: Option<u32>) -> Vec<usize> {
        (self.ai.constellations.iter().enumerate())
            .filter(|(_, x)| Some(x.id) != except && !self.constellation_open_for(Some(sid), x))
            .map(|(i, _)| i)
            .collect()
    }

    /// `MAPSECTOR`: случайный скрытый сектор; скрытых нет — ничего.
    fn map_sector(&mut self, c: Ctx) -> Did {
        if !self.at_pirate_base(c) {
            return Did::Miss;
        }
        let list = self.hidden_sectors(c.sid, None);
        if list.is_empty() {
            return Did::Miss;
        }
        let k = self.sys_ri(0, list.len() as i32 - 1) as usize;
        self.open_sector(c.sid, list[k]);
        Did::Done
    }

    /// `SHOWMAP`: все секторы, кроме сектора главной пиратской планеты.
    fn show_map(&mut self, sid: ShipId) -> Did {
        let den = (self.main_pirate_planet())
            .and_then(|p| self.stars.get(&self.planets[&p].star))
            .map_or(HIDDEN_SECTOR, |st| st.ai.constellation);
        for i in self.hidden_sectors(sid, Some(den)) {
            self.open_sector(sid, i);
        }
        Did::Done
    }
}
