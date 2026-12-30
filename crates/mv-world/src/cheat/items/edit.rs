//! Правка предметов корабля и магазина.

use super::super::Ctx;
use crate::ai::buy::{special_gun_edit, weapon_of};
use crate::ai::shop::OFFER_WEAPON;
use crate::loot::{OWNER_NOBODY, TRANSMITTER, custom_weapon_item};
use crate::model::*;
use crate::shipcmd::{is_weapon, own_hull};
use crate::speed::HULL;

/// `SUPERHULL` (п. 23): множитель веса корпуса и предел.
const SUPER_HULL: (f64, i32) = (1.3, 2000);
/// `PELENGSURPRISE` (п. 22): множитель дальности и на сколько падает отношение планет прочих рас.
const PELENG: i32 = 1;
const PELENG_RANGE: u16 = 2;
const PELENG_RELATION: i32 = 50;
/// `IDEAL` (п. 36): блок `HullType` серии.
const IDEAL_SERIES: u32 = 99;
/// `HWEAPON` (п. 47).
const TOP_LEVEL: i32 = 8;
/// `ENCHARGE` (п. 50): передатчики не мощнее предела, прибавка.
const ENCHARGE: (i32, i32) = (1000, 100);

impl World {
    /// П. 1: корпус — полный; надетое и надетые артефакты с состоянием ниже 90 % — как новые.
    pub(super) fn cheat_repair(&mut self, c: Ctx) -> bool {
        if !self.cheat_flies(c) {
            return false;
        }
        let below = self.rules.balance.stores.repair;
        if let Some(s) = self.ships.get_mut(&c.sid) {
            let own = own_hull(&s.gear.equipment);
            for it in s.gear.items_mut() {
                let hull = Some(it.id) == own && it.kind == HULL;
                if hull {
                    it.hp = it.hp.max(it.size);
                }
                if (it.installed || hull) && it.condition < below {
                    it.condition = 100.0;
                    it.broken = false;
                }
            }
        }
        self.refresh(c.sid);
        true
    }

    /// П. 15: всё, кроме корпусов. Узлы игра считает по весу — их станет вдвое меньше; у прочих
    /// стопок число прежнее.
    pub(super) fn cheat_packing(&mut self, c: Ctx) -> bool {
        if !self.cheat_out_of_hyper(c) {
            return false;
        }
        if let Some(s) = self.ships.get_mut(&c.sid) {
            for it in s.gear.items_mut() {
                if it.kind != HULL {
                    it.size = (it.size / 2).max(1);
                }
            }
        }
        self.refresh(c.sid);
        true
    }

    /// П. 23. Корпуса нет — менять нечего, код молчит.
    pub(super) fn cheat_super_hull(&mut self, c: Ctx) -> bool {
        if !self.cheat_out_of_hyper(c) {
            return false;
        }
        self.cheat_hull(c.sid, |h| {
            let size = crate::speed::round_even(f64::from(h.size) * SUPER_HULL.0);
            h.size = size.min(f64::from(SUPER_HULL.1)) as i32;
            h.hp = h.size;
        })
    }

    /// П. 36: только серия — вес и цена прежние. Блока серии в данных нет — код молчит.
    pub(super) fn cheat_ideal_hull(&mut self, sid: ShipId) -> bool {
        let list = &self.rules.shop.hull_series;
        let Some(n) = list.iter().position(|h| h.number == IDEAL_SERIES) else {
            return false;
        };
        let series = (n as i32, list[n].crc);
        self.cheat_hull(sid, |h| h.series = Some(series))
    }

    /// Правка своего корпуса с пересчётом корабля; корпуса нет — `false`.
    fn cheat_hull(&mut self, sid: ShipId, edit: impl FnOnce(&mut GearItem)) -> bool {
        let Some(s) = self.ships.get_mut(&sid) else {
            return false;
        };
        let Some(hull) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL) else {
            return false;
        };
        edit(hull);
        World::sync_hull_look(s);
        self.refresh(sid);
        true
    }

    /// П. 22: «пеленгская» — по владельцу; прочие — массовым изменением отношений с его событием.
    pub(super) fn cheat_peleng_surprise(&mut self, c: Ctx) -> bool {
        let here = self.cheat_planet(c).filter(|p| p.owner == PELENG);
        let Some(id) = here.map(|p| p.id) else {
            return false;
        };
        if let Some(p) = self.planets.get_mut(&id) {
            for it in p.shop.iter_mut().filter(|i| is_weapon(i.kind)) {
                it.range = it.range.saturating_mul(PELENG_RANGE);
            }
        }
        let others: Vec<PlanetId> = (self.planets.values())
            .filter(|p| (0..=4).contains(&p.owner) && p.owner != PELENG)
            .map(|p| p.id)
            .collect();
        for p in others {
            self.player_relation_add(p, c.sid, -PELENG_RELATION);
        }
        let races = 0b1_1111 & !(1 << PELENG);
        self.reputation_event(3, PELENG_RELATION, races);
        true
    }

    /// П. 47.
    pub(super) fn cheat_heavy_guns(&mut self, sid: ShipId) -> bool {
        let worn: Vec<GearItem> = (self.ships.get(&sid).into_iter())
            .flat_map(|s| &s.gear.equipment)
            .filter(|i| i.installed && is_weapon(i.kind))
            .filter_map(|i| self.cheat_gun_at(i, TOP_LEVEL))
            .collect();
        if let Some(s) = self.ships.get_mut(&sid) {
            for gun in worn {
                if let Some(it) = s.gear.equipment.iter_mut().find(|i| i.id == gun.id) {
                    *it = gun;
                }
            }
        }
        self.refresh(sid);
        true
    }

    /// Орудие `it` на уровне `level`: урон, дальность, цена и вместимость боезапаса — как у нового того же веса, урон,
    /// дальность и вместимость — с прибавками стоящих модулей (они остаются на орудии), сам запас прежний; улучшения и
    /// множитель цены модуля пропадают. Описания нет — `None`.
    fn cheat_gun_at(&self, it: &GearItem, level: i32) -> Option<GearItem> {
        let mut new = if it.kind == crate::custom_weapons::KIND {
            let economy = &self.rules.balance.economy;
            let gun = self.custom_of(it)?;
            custom_weapon_item(economy, gun, level as u8, it.size, it.owner, it.id)
        } else {
            self.new_gear(OFFER_WEAPON, it.kind - 49, level, it.size, it.owner, it.id)
        };
        let gun = weapon_of(self, &new);
        for m in it.special.iter().chain(&it.mm) {
            special_gun_edit(&mut new, gun, self.template(m), 1);
        }
        let left = |(new, top): (u32, u32)| (it.ammo.map_or(new, |(n, _)| n).min(top), top);
        Some(GearItem {
            tech: new.tech,
            dmg_min: new.dmg_min,
            dmg_max: new.dmg_max,
            range: new.range,
            ammo: new.ammo.map(left),
            price: new.price,
            ..it.clone()
        })
    }

    /// П. 50: все передатчики корабля.
    pub(super) fn cheat_encharge(&mut self, sid: ShipId) -> bool {
        if let Some(s) = self.ships.get_mut(&sid) {
            for it in &mut s.gear.artifacts {
                if it.kind == TRANSMITTER && it.power <= ENCHARGE.0 {
                    it.power += ENCHARGE.1;
                }
            }
        }
        true
    }

    /// П. 52: владелец надетого снаряжения — «никто»; артефакты прежние.
    pub(super) fn cheat_no_maker(&mut self, sid: ShipId) -> bool {
        if let Some(s) = self.ships.get_mut(&sid) {
            for it in &mut s.gear.equipment {
                if it.installed && it.kind != HULL {
                    it.owner = OWNER_NOBODY;
                }
            }
        }
        self.refresh(sid);
        true
    }
}
