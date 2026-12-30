//! Новые предметы кодов: в трюм игрока и в магазин планеты, на которой он стоит. Веса, уровни и
//! владельцы, которых нет в описании, — по сейвам игры до и после кода.

use super::super::Ctx;
use crate::ai::buy::improve_any;
use crate::ai::shop::{GEAR_BLOCKS, OFFER_WEAPON};
use crate::ai::view::View;
use crate::countables::is_stack;
use crate::custom_weapons::FIRST as FIRST_CUSTOM;
use crate::loot::{OWNER_NOBODY, POOL_ANY, TRANCLUCATOR, TRANSMITTER};
use crate::model::*;
use crate::shipcmd::{ARTIFACTS, own_hull};

/// Обычных орудий.
const GUNS: u8 = 18;
/// Вес новых орудий и оборудования — средний вес вида (`AverageSize`) на эту долю.
const LIGHT: f64 = 0.5;
/// `VERTIX` (п. 28): орудие «Вертикс» (`Items.Weapon.Name.14`) и вес.
const VERTIX: (u8, i32) = (14, 20);
/// `COOLWEAPON` (п. 9): орудия видов 58…61, вес, уровень.
const COOL: [(i32, i32); 3] = [(58 - 49, 61 - 49), (50, 100), (4, 8)];
/// `LOWCOSTWEAPON` (п. 10): вес, уровень, цена; тяжелее предела — с улучшением.
const CHEAP: [(i32, i32); 3] = [(14, 200), (1, 8), (1, 10)];
const CHEAP_PLAIN: i32 = 100;
const DOMINATOR: [(i32, i32); 4] = [(1, 100_000), (1, 8), (77, 200), (0, 2)];
const OWNER_DOMINATORS: u8 = 5;
/// Бомба — артефакт вида 24; сколько их даёт `BOMB` (п. 11).
const BOMB: u8 = 24;
const BOMBS: usize = 2;
/// `DEVICE` (п. 29): бак … генератор защиты, уровень.
const DEVICES: std::ops::RangeInclusive<u8> = 43..=49;
const DEVICE_LEVEL: i32 = 8;
/// `TENTM` (п. 49): передатчиков и мощность.
const TENTM: (usize, i32) = (10, 100);
/// `ROBOTFORCE` (п. 56): владельцы транклюкаторов — все, кроме доминаторов.
const ROBOT_OWNERS: [u8; 7] = [0, 1, 2, 3, 4, 6, 7];
const EXTRA_ITEMS: usize = 4000;
const EXTRA_COUNT: u32 = 10_000_000;

impl World {
    /// Новое снаряжение или орудие `weapon` (1…18, дальше — свои орудия модов) с новым номером предмета.
    fn cheat_gear(&mut self, kind: u8, weapon: u8, level: i32, size: i32, owner: u8) -> GearItem {
        let id = self.take_item_id();
        self.new_gear(kind, weapon, level, size, owner, id)
    }

    /// Производитель новых вещей игрока — его раса.
    pub(in crate::cheat) fn cheat_maker(&self, sid: ShipId) -> u8 {
        let race = self.ships.get(&sid).map_or(0, |s| s.race);
        race.clamp(0, 4) as u8
    }

    /// Артефакт `kind`.
    fn cheat_art(&mut self, sid: ShipId, kind: u8) -> GearItem {
        let maker = self.cheat_maker(sid);
        self.artifact(kind, maker, Some(sid))
    }

    /// Предметы — в конец трюма не надетыми, артефакты — к артефактам; место не проверяется. Хозяина у дрона нового
    /// транклюкатора нет, пока его не выпустят. Корабль пересчитан.
    pub(in crate::cheat) fn cheat_hold(&mut self, sid: ShipId, items: Vec<GearItem>) {
        for it in items {
            if let Some(s) = self.ships.get_mut(&sid) {
                if ARTIFACTS.contains(&it.kind) {
                    s.gear.artifacts.push(it);
                } else {
                    s.gear.equipment.push(it);
                }
            }
        }
        self.refresh(sid);
    }

    /// Предмет — в магазин планеты, как у скрипта `AddItemToShop`.
    fn cheat_to_shop(&mut self, planet: PlanetId, it: GearItem) {
        if let Some(p) = self.planets.get_mut(&planet) {
            p.shop.push(it);
        }
        self.shop_regrid((0, planet));
    }

    /// Планета с магазином под игроком и её владелец.
    fn cheat_shop(&self, c: Ctx) -> Option<(PlanetId, u8)> {
        self.cheat_planet(c).map(|p| (p.id, p.owner as u8))
    }

    /// П. 9. Улучшение — «любое»; владелец — планета, как у товара её магазина.
    pub(super) fn cheat_cool_weapon(&mut self, c: Ctx) -> bool {
        let Some((planet, owner)) = self.cheat_shop(c) else {
            return false;
        };
        let [gun, size, level] = COOL.map(|(a, b)| self.sys_ri(a, b));
        let gun = gun as u8;
        let mut it = self.cheat_gear(OFFER_WEAPON, gun, level, size, owner);
        improve_any(&View::new(self), &mut it, gun);
        self.cheat_to_shop(planet, it);
        true
    }

    /// П. 10. Цена — после улучшения: она в пределах 1…10 у любого.
    pub(super) fn cheat_low_cost_weapon(&mut self, c: Ctx) -> bool {
        let Some((planet, owner)) = self.cheat_shop(c) else {
            return false;
        };
        let gun = self.sys_ri(1, i32::from(GUNS)) as u8;
        let [size, level, price] = CHEAP.map(|(a, b)| self.sys_ri(a, b));
        let mut it = self.cheat_gear(OFFER_WEAPON, gun, level, size, owner);
        if size > CHEAP_PLAIN {
            improve_any(&View::new(self), &mut it, gun);
        }
        it.price = price;
        self.cheat_to_shop(planet, it);
        true
    }

    /// П. 11.
    pub(super) fn cheat_bombs(&mut self, c: Ctx) -> bool {
        if !self.cheat_flies(c) {
            return false;
        }
        let bombs = (0..BOMBS).map(|_| self.cheat_art(c.sid, BOMB)).collect();
        self.cheat_hold(c.sid, bombs);
        true
    }

    /// П. 16.
    pub(super) fn cheat_dominator_gun(&mut self, c: Ctx) -> bool {
        if !self.cheat_at_station(c, "SB") {
            return false;
        }
        let [z, level, size, series] = DOMINATOR.map(|(a, b)| self.sys_ri(a, b));
        let guns = (self.weapon_pool()).candidates(crate::custom_weapons::NODES, 1, 8);
        let gun = guns[z as usize % guns.len()];
        let mut it = self.cheat_gear(OFFER_WEAPON, gun, level, size, OWNER_DOMINATORS);
        it.dom_series = series as u8;
        self.cheat_hold(c.sid, vec![it]);
        true
    }

    /// П. 27: обычные орудия и свои орудия модов.
    pub(super) fn cheat_all_guns(&mut self, sid: ShipId) -> bool {
        let (level, maker) = (crate::shopdata::tech_level(self), self.cheat_maker(sid));
        let own = (FIRST_CUSTOM..=u8::MAX).zip(&self.ai.custom_weapons);
        let guns: Vec<u8> = (1..=GUNS).chain(own.map(|(n, _)| n)).collect();
        let items = (guns.into_iter())
            .map(|n| {
                let size = light(self.weapon_avg_size(n));
                self.cheat_gear(OFFER_WEAPON, n, level, size, maker)
            })
            .collect();
        self.cheat_hold(sid, items);
        true
    }

    /// П. 28: уровень — как у `GUN`.
    pub(super) fn cheat_vertix(&mut self, sid: ShipId) -> bool {
        let level = crate::shopdata::tech_level(self);
        let items = (0..=4)
            .map(|race| self.cheat_gear(OFFER_WEAPON, VERTIX.0, level, VERTIX.1, race))
            .collect();
        self.cheat_hold(sid, items);
        true
    }

    /// П. 29.
    pub(super) fn cheat_devices(&mut self, sid: ShipId) -> bool {
        let maker = self.cheat_maker(sid);
        let items = DEVICES
            .map(|kind| {
                let block = GEAR_BLOCKS[usize::from(kind - 43)];
                let sizes = &self.rules.shop.item_avg_size;
                let size = light(sizes.get(block).copied().unwrap_or(40.0));
                self.cheat_gear(kind, 0, DEVICE_LEVEL, size, maker)
            })
            .collect();
        self.cheat_hold(sid, items);
        true
    }

    pub(super) fn cheat_arts(&mut self, sid: ShipId) -> bool {
        let maker = self.cheat_maker(sid);
        let items = (0..self.loot_len(POOL_ANY))
            .filter_map(|z| self.loot(POOL_ANY, maker, z, Some(sid)))
            .collect();
        self.cheat_hold(sid, items);
        true
    }

    /// П. 31: особые — с `Special`.
    pub(super) fn cheat_modules(&mut self, sid: ShipId) -> bool {
        let usual: Vec<usize> = (self.rules.shop.modules.iter().enumerate())
            .filter(|(_, m)| !m.special)
            .map(|(pos, _)| pos)
            .collect();
        let items = (usual.into_iter())
            .map(|pos| self.module_item(pos, OWNER_NOBODY))
            .collect();
        self.cheat_hold(sid, items);
        true
    }

    /// П. 49.
    pub(super) fn cheat_transmitters(&mut self, sid: ShipId) -> bool {
        let items = (0..TENTM.0)
            .map(|_| GearItem {
                power: TENTM.1,
                ..self.cheat_art(sid, TRANSMITTER)
            })
            .collect();
        self.cheat_hold(sid, items);
        true
    }

    /// П. 56: транклюкаторы — артефактами, со своими дронами.
    pub(super) fn cheat_robots(&mut self, c: Ctx) -> bool {
        if !self.cheat_out_of_hyper(c) {
            return false;
        }
        let items = ROBOT_OWNERS.map(|owner| self.artifact(TRANCLUCATOR, owner, Some(c.sid)));
        self.cheat_hold(c.sid, items.into());
        true
    }

    /// П. 55: копия каждого предмета трюма, кроме сценарных, карт клада и транклюкаторов; стопки и товары — вдвое, цена
    /// стопки и сумма закупки товара прежние.
    pub(super) fn cheat_extra_one(&mut self, sid: ShipId) -> bool {
        let Some(s) = self.ships.get(&sid) else {
            return true;
        };
        let own = own_hull(&s.gear.equipment);
        let all = s.gear.equipment.len() + s.gear.artifacts.len();
        let scripts = &self.ai.scripts.scripts;
        let scripted = |id: u32| scripts.iter().any(|r| r.items.iter().any(|i| i.id == id));
        let loose: Vec<GearItem> = (s.gear.equipment.iter().chain(&s.gear.artifacts))
            .filter(|i| !i.installed && Some(i.id) != own)
            .filter(|i| i.kind != crate::treasure::TREASURE_MAP && i.kind != TRANCLUCATOR)
            .filter(|i| !scripted(i.id))
            .cloned()
            .collect();
        let (stacks, single): (Vec<_>, Vec<_>) = loose.into_iter().partition(|i| is_stack(i.kind));
        for stack in stacks {
            let unit = self.unit_size(&stack);
            let twice = stack.stack_n().max(0) as u32 * 2;
            let ship = (self.ships.get_mut(&sid))
                .filter(|_| twice.saturating_mul(unit as u32) <= EXTRA_COUNT);
            if let Some(it) = ship.and_then(|s| s.gear.items_mut().find(|i| i.id == stack.id)) {
                it.set_stack_n(twice as i32, unit);
            }
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            for slot in &mut s.ai.cargo {
                if (1..=EXTRA_COUNT / 2).contains(&slot.count) {
                    s.gear.cargo = s.gear.cargo.saturating_add(slot.count);
                    slot.count *= 2;
                }
            }
        }
        let room = EXTRA_ITEMS.saturating_sub(all);
        let copies = (single.into_iter().take(room))
            .map(|it| GearItem {
                id: self.take_item_id(),
                target: (0, 0),
                ..it
            })
            .collect();
        self.cheat_hold(sid, copies);
        true
    }
}

/// Вес новой вещи по среднему весу вида.
fn light(average: f64) -> i32 {
    (average * LIGHT).round_ties_even().max(1.0) as i32
}
