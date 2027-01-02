//! Функции стока, одиннадцатая партия: доминатор с планеты
//! (`BuyDomikExtremal`), узлы из трюма (`GetNodesFromShip`), «спонсирована» у станции (`RuinsAllowModernization`),
//! вид корпуса (`HullType`), надет ли предмет (`ItemIsInUse`), предмет в космос звезды (`DropItemInSystem`), перенос
//! корабля в другую звезду (`ShipChangeStar`), улучшение предмета (`ItemImprovement`), обычный модуль на предмет
//! (`ModuleToEquipment`), предмет «выпадет при гибели наверняка» (`ShipAddDropItem`), корабль в событии игры.
//!
//! В партии:
//! - `BuyDomikExtremal` принимает планету из списков мира. Служебная планета боссов недоступна скрипту; Бертор исключается, если он уже есть в созвездии.
//! - `DropItemInSystem` с целью возвращает номер в списке летящих. Движение — в Fight::script_items_step;
//! - `ShipChangeStar`: отдельной сетки магазина нет, предложения лежат в общем списке места.
//!   Приказ, планета и стыковка сохраняются;
//! - `ShipInGameEvent`: у станции проверяется цель перелёта, у военного — членство в группе операции.

use super::{Host, REF_ITEM, REF_PLANET, REF_SHIP};
use crate::ai::buy::{install, weapon_of};
use crate::ai::rng::ShipRng;
use crate::ai::view::{DEFENSE, DROID, HOOK, RADAR, View};
use crate::birth::SCANNER;
use crate::econ::{rd, remap};
use crate::model::*;
use crate::speed::{ENGINE, HULL, TANK};
use mv_script::Value;

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

/// Изменения корпуса, скоростей захвата и боезапаса при снятии модуля скриптом.
fn undo_module_bonus(it: &mut GearItem, bonuses: &MicroTpl) {
    let b = |key: &str| -bonuses.bon.get(key).copied().unwrap_or(0);
    match it.kind {
        HULL => it.armor = (it.armor + b("bonHull")).max(0),
        HOOK => {
            it.hook_min = (it.hook_min + f64::from(b("bonHookMinSpeed"))).max(0.0);
            it.hook_max = (it.hook_max + f64::from(b("bonHookMaxSpeed"))).max(0.0);
        }
        _ => {
            if let Some((left, cap)) = &mut it.ammo {
                *cap = cap.saturating_add_signed(b("bonAmmo"));
                *left = (*left).min(*cap);
            }
        }
    }
}

fn remove_script_module(w: &World, it: &mut GearItem) {
    let Some(link) = it.mm.take() else {
        return;
    };
    if let Some(m) = link
        .index
        .checked_sub(1)
        .and_then(|n| usize::try_from(n).ok())
        .and_then(|n| w.rules.shop.modules.get(n))
    {
        let undo = |n: f64, p: i32| rd((n / f64::from(p) * 100.0).max(1.0));
        if m.size > 0 {
            it.size = undo(f64::from(it.size), m.size);
        }
        if m.cost > 0 {
            it.price = undo(f64::from(it.price), m.cost);
        }
    }
    if it.kind == HULL {
        it.hp = it.hp.min(it.size);
    }
    let Some(tpl) = w.template(&link) else {
        return;
    };
    let b = |key: &str| tpl.bon.get(key).copied().unwrap_or(0);
    let sub8 = |v: u8, key| (i32::from(v) - b(key)).clamp(0, i32::from(u8::MAX)) as u8;
    let sub16 = |v: u16, key| (i32::from(v) - b(key)).clamp(0, i32::from(u16::MAX)) as u16;
    match it.kind {
        TANK => {
            it.cap = sub8(it.cap, "bonFuel");
            it.fuel = it.fuel.min(u32::from(it.cap));
        }
        ENGINE => {
            it.speed -= b("bonSpeed");
            it.jump = (it.jump_range() - b("bonJump")) as u8;
        }
        RADAR => it.radar = sub16(it.radar, "bonRadar"),
        SCANNER => it.scanner = (it.scan_level() - b("bonScan")) as u8,
        DROID => it.droid = sub8(it.droid, "bonDroid"),
        HOOK => {
            it.hook_power = sub16(it.hook_power, "bonHook");
            it.hook_range = sub16(it.hook_range, "bonHookRadius");
        }
        DEFENSE => it.defense = it.defense.map(|k| k + f64::from(b("bonDef")) / 100.0),
        _ => {
            if let Some((_, class, _)) = weapon_of(w, it) {
                let key = ["bonWEnergy", "bonWSplinter", "bonWMissile"][usize::from(class - 9)];
                it.dmg_max = (it.dmg_max - b(key)).max(it.dmg_min);
                it.range = sub16(it.range, "bonWRadius");
            }
        }
    }
    undo_module_bonus(it, tpl);
}

impl Host<'_> {
    fn put_script_module(&mut self, id: u32, mut item: GearItem, pos: usize) {
        let v = View::new(self.w);
        let module = &v.w.rules.shop.modules[pos];
        // Прямая форма забывает номер старого модуля, оставляя его прибавки в предмете.
        item.mm = None;
        install(&v, &mut item, pos, module);
        *self.item_mut(id).expect("предмет найден") = item;
    }

    /// Случайный `ModuleToEquipment(предмет[, корабль[, уровень]])`: до 51 попытки;
    /// зерно попытки — одна тяга ГПСЧ галактики (новое состояние); общий выбор «под предмет» с окном
    /// `[б + 5k, min(б + 40 + 20k, 100)]`, `б = Round(remap(уровень; 3 → 70, 7 → 0))`, `k` — номер попытки div 10,
    /// уровень по умолчанию — техуровень галактики; опора — раса пилота `корабля` (расовый модуль — только своей
    /// расы, без корабля — никогда). Годен, если вживляется в предмет без модуля и не «только особый».
    /// Итог — номер модуля или −1.
    fn random_module_to(&mut self, a: &[Value]) -> Value {
        let Some(id) = Self::obj(&a[0], REF_ITEM) else {
            return Value::Int(-1);
        };
        let Some(item) = self.item_mut(id).map(|i| i.clone()) else {
            return Value::Int(-1);
        };
        let race = a
            .get(1)
            .and_then(|v| Self::obj(v, REF_SHIP))
            .and_then(|s| self.w.ships.get(&s))
            .map(|s| s.race);
        let level = a.get(2).map_or_else(
            || f64::from(crate::shopdata::tech_level(self.w)),
            |v| v.as_i64() as f64,
        );
        let b = rd(remap(
            level,
            self.w.rules.balance.scenarios.tech_min,
            self.w.rules.balance.scenarios.tech_max,
            self.w.rules.balance.scenarios.priority,
            0.0,
        ));
        let mut g = ShipRng(self.w.ai.rng);
        let mut found = None;
        {
            let mods = &self.w.rules.shop.modules;
            let names = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
            let opora = |m: &crate::shopdata::MicroModule| match race {
                Some(r) if m.racial => usize::try_from(r)
                    .ok()
                    .and_then(|r| names.get(r))
                    .is_some_and(|n| m.owners.iter().any(|o| o == n)),
                _ => !m.racial,
            };
            let fits = self.w.module_fitter(&item);
            for t in 0..self.w.rules.balance.scenarios.attempts {
                let k = t / self.w.rules.balance.scenarios.step;
                g.int(0, 0);
                let (lo, hi) = (
                    b + self.w.rules.balance.scenarios.low_step * k,
                    (b + self.w.rules.balance.scenarios.upper
                        + self.w.rules.balance.scenarios.upper_step * k)
                        .min(100),
                );
                found = crate::shopdata::pick_module_for_item(
                    &self.w.rules.balance.stock,
                    mods,
                    g.0,
                    (lo, hi),
                    opora,
                    &fits,
                )
                .filter(|&pos| fits(pos));
                if found.is_some() {
                    break;
                }
            }
        }
        self.w.ai.rng = g.0;
        let Some(pos) = found else {
            return Value::Int(-1);
        };
        self.put_script_module(id, item, pos);
        Value::Int(pos as i32)
    }

    pub(super) fn api_more8(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "BuyDomikExtremal" => self.buy_domik(name, a),
            // Без вида и серии, лишние аргументы не читаются.
            "BuyDomik" => self.buy_domik(name, a.get(..1).unwrap_or(a)),
            "GetNodesFromShip" => self.nodes_from_ship(a),
            "RuinsAllowModernization" => {
                let Some(v) = a.first() else {
                    return Some(Err(few(name)));
                };
                let Some(s) = Self::obj(v, REF_SHIP)
                    .and_then(|id| self.w.ships.get_mut(&id))
                    .filter(|s| s.is_station())
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = s.ai.sponsored;
                if let Some(f) = a.get(1) {
                    s.ai.sponsored = f.truthy();
                }
                Ok(Value::Int(i32::from(old)))
            }
            "HullType" => self.hull_type(a),
            "ShipInGameEvent" => {
                if a.len() != 1 {
                    return Some(Err(format!("Error.Script {name}: нужен ровно 1 аргумент")));
                }
                let in_event = Self::obj(&a[0], REF_SHIP)
                    .and_then(|id| self.w.ships.get(&id))
                    .is_some_and(|s| match s.look.label {
                        6..=13 => s.ai.station_fly_to.0 != 0,
                        crate::ai::view::LABEL_MILITARY => {
                            self.w.ai.groups.iter().any(|g| g.ships.contains(&s.id))
                        }
                        _ => false,
                    });
                Ok(Value::Int(i32::from(in_event)))
            }
            "ItemIsInUse" => self.item_in_use(a),
            "DropItemInSystem" => self.drop_in_system(a),
            "ItemImprovement" => self.item_improvement(a),
            "SpecialToEquipment" => self.special_to_equipment(a),
            // Предмет — любой, кроме товара; товар, 0 и не предмет — исключение.
            "ModuleToEquipment" => {
                let first_item =
                    matches!(a.first(), Some(Value::Dword(x)) if x & 0xF000_0000 == REF_ITEM);
                if first_item {
                    return Some(Ok(self.random_module_to(a)));
                }
                if a.len() < 2 {
                    return Some(Err(few(name)));
                }
                let n = a[0].as_i64();
                let found = self.item_of3(a.get(1)).and_then(|id| {
                    let it = self.item_mut(id).filter(|i| i.kind > 7)?;
                    Some((id, it.clone()))
                });
                let Some((id, mut it)) = found else {
                    return Some(Err(format!("Error.Script {name} - not eq")));
                };
                if n < 0 {
                    remove_script_module(self.w, &mut it);
                    *self.item_mut(id).expect("предмет найден") = it;
                } else if let Ok(pos) = usize::try_from(n)
                    && pos < self.w.rules.shop.modules.len()
                {
                    self.put_script_module(id, it, pos);
                    return Some(Ok(Value::Int(pos as i32)));
                }
                Ok(Value::Int(-1))
            }
            "ShipAddDropItem" => {
                if a.len() < 2 {
                    return Some(Err(few(name)));
                }
                let (Some(sid), Some(id)) =
                    (Self::obj(&a[0], REF_SHIP), Self::obj(&a[1], REF_ITEM))
                else {
                    return Some(Ok(Value::Empty));
                };
                if !self.w.ships.contains_key(&sid) || !self.w.ai.script_items.contains_key(&id) {
                    return Some(Ok(Value::Empty));
                }
                let it = self.w.ai.script_items.remove(&id).expect("проверено");
                let list = &mut self.w.ships.get_mut(&sid).expect("проверено").ai.sure_drop;
                list.push(it);
                Ok(Value::Int(list.len() as i32 - 1))
            }
            "ShipChangeStar" => {
                if a.len() < 2 {
                    return Some(Err(few(name)));
                }
                let (Some(sid), Some(star)) = (
                    Self::obj(&a[0], REF_SHIP).filter(|id| self.w.ships.contains_key(id)),
                    Self::obj(&a[1], super::REF_STAR).filter(|s| self.w.stars.contains_key(s)),
                ) else {
                    return Some(Ok(Value::Empty));
                };
                self.w.move_to_star(sid, star);
                Ok(Value::Empty)
            }
            _ => return None,
        })
    }

    /// `BuyDomikExtremal(планета[, вид[, серия]])`: новый доминатор с планеты (тяги генератора планеты); без вида
    /// — вид по весам (уровень по доле звёзд доминаторов, Бертор исключён, если он этой серии уже в созвездии); серия —
    /// аргумент или серия звезды; у звезды не доминаторов серия Террона (Террон дошёл до звезды) и Блазера
    /// (самоуничтожение) заменяется Келлером. Планета 0 — итог не ставится.
    fn buy_domik(&mut self, name: &str, a: &[Value]) -> Res {
        let v = a.first().ok_or_else(|| few(name))?;
        let Some(pid) = Self::obj(v, REF_PLANET) else {
            return Ok(Value::Empty);
        };
        let kind = a.get(1).map(|k| k.as_i64().clamp(1, 7) as u8);
        let series = a.get(2).map(|s| s.as_i64().clamp(0, 2) as u8);
        let Some((id, kind, series)) = self.w.buy_dominator(pid, kind, series) else {
            return Ok(Value::Empty);
        };
        self.log(format!("{name}({pid}) → {id}, вид {kind}, серия {series}"));
        Ok(Value::Dword(REF_SHIP | id))
    }

    /// `GetNodesFromShip(к[, взять[, серия]])`: узлы — протоплазма трюма (вид 69) с конца, серия ≥ 0 — только
    /// её; каждый предмет: остаток ≥ его числа — убирается, иначе число −= остаток, вес := число, цена := 10 · число.
    /// Итог: `взять` > 0 — сколько не хватило, иначе — сумма узлов.
    fn nodes_from_ship(&mut self, a: &[Value]) -> Res {
        let name = "GetNodesFromShip";
        let v = a.first().ok_or_else(|| few(name))?;
        let s = Self::obj(v, REF_SHIP)
            .and_then(|id| self.w.ships.get_mut(&id))
            .ok_or_else(|| format!("{name}: обращение к пустому"))?;
        let take = a.get(1).map_or(0, Value::as_i64);
        let series = a.get(2).map_or(-1, Value::as_i64);
        let mut rest = take;
        let mut sum = 0i64;
        let mut i = s.gear.equipment.len();
        while i > 0 {
            i -= 1;
            let it = &mut s.gear.equipment[i];
            if it.kind != 69 || (series >= 0 && i64::from(it.dom_series) != series) {
                continue;
            }
            let n = i64::from(it.size);
            sum += n.max(0);
            if rest >= n {
                rest -= n;
                s.gear.equipment.remove(i);
            } else {
                let left = n.saturating_sub(rest).min(i64::from(i32::MAX));
                it.size = left as i32;
                it.price = (self.w.rules.balance.station_service.value * left)
                    .clamp(0, i64::from(i32::MAX)) as i32;
                rest = 0;
            }
        }
        Ok(Value::Int(if take > 0 { rest as i32 } else { sum as i32 }))
    }

    fn drop_in_system(&mut self, a: &[Value]) -> Res {
        if a.len() < 4 {
            return Err(few("DropItemInSystem"));
        }
        let from = (a[2].as_i64() as f64, a[3].as_i64() as f64);
        let (x, y, fly) = match (a.get(4), a.get(5)) {
            (Some(tx), Some(ty)) => (tx.as_f64(), ty.as_f64(), true),
            _ => (from.0, from.1, false),
        };
        let star = Self::obj(&a[0], super::REF_STAR).filter(|z| self.w.stars.contains_key(z));
        let id = (self.item_ref(a.get(1))).filter(|i| self.w.ai.script_items.contains_key(i));
        let (Some(star), Some(id)) = (star, id) else {
            return Ok(if fly { Value::Int(0) } else { Value::Empty });
        };
        let mut item = self.w.ai.script_items.remove(&id).expect("проверено");
        item.installed = false;
        item.target = (0, 0);
        // Товар и стопки ложатся своим числом: подбор отдаёт в трюм это число.
        let count = match item.kind {
            0..=7 if item.count > 0 => item.count,
            0..=7 => item.size,
            crate::item_look::COUNTABLE | crate::item_look::PROTOPLASM => item.stack_n(),
            _ => 1,
        };
        let st = self.w.stars.get_mut(&star).expect("проверено");
        let ai = crate::aidata::AiItem {
            id: item.id,
            kind: item.kind,
            x,
            y,
            size: item.size,
            price: item.price,
            count,
        };
        let look = crate::look::SpaceItem {
            id: item.id,
            kind: item.kind,
            x,
            y,
            size: item.size,
            owner: item.owner,
            count,
            flag: item.space_flag(),
            dom_series: item.dom_series,
            config_name: item.name.clone(),
            ..Default::default()
        };
        let n = if fly {
            st.ai.flying.push(ai);
            let n = st.ai.flying.len() as i32 - 1;
            // До первого шага StopMovingItem видит точку старта. Цель хранится в ai.flying.
            self.w
                .ai
                .script_landing
                .entry(star)
                .or_default()
                .push(crate::look::SpaceItem {
                    x: from.0,
                    y: from.1,
                    ..look
                });
            n
        } else {
            st.ai.items.push(ai);
            st.items.push(look);
            st.items.len() as i32 - 1
        };
        self.w.packed_master(&item, 0);
        self.w.ai.space_gear.insert(item.id, item);
        Ok(Value::Int(n))
    }

    /// `ItemImprovement(предмет[, вид[, подвид[, id]]])`: снаряжение 42…68 — 1, если не «как новый», иначе 0. С видом — улучшить: 0 малое, 1 среднее, 2 крупное, прочее — `Si[0, 2](N · Id)`;
    /// подвид 0 — сам, 1…3 — `ai::buy::improve_as`, иной — растёт одна цена; `id` — номер предмета (зерно) на время
    /// улучшения. Запрет особого модуля не смотрится, корабль не пересчитывается — до обычного пересчёта или
    /// `ShipCalcParam`.
    fn item_improvement(&mut self, a: &[Value]) -> Res {
        let v = a.first().ok_or_else(|| few("ItemImprovement"))?;
        let Some(id) = Self::obj(v, REF_ITEM) else {
            return Ok(Value::Int(0));
        };
        let Some(it) = self
            .item_mut(id)
            .filter(|i| (42..=68).contains(&i.kind))
            .cloned()
        else {
            return Ok(Value::Int(0));
        };
        let old = i32::from(!self.w.as_new(&it));
        let Some(kind) = a.get(1).map(Value::as_i64) else {
            return Ok(Value::Int(old));
        };
        let seed_id = a.get(3).map_or(it.id, |x| x.as_i64() as u32);
        let grade = match kind {
            0..=2 => kind as u32,
            _ => crate::news::si(0, 2, self.w.day.wrapping_mul(seed_id)) as u32,
        };
        let sub = a.get(2).map(|x| x.as_i64() as u8).filter(|x| *x != 0);
        let weapon = if (50..=67).contains(&it.kind) {
            it.kind - 49
        } else {
            0
        };
        let mut item = it.clone();
        item.id = seed_id;
        {
            let view = crate::ai::view::View::new(self.w);
            crate::ai::buy::improve_as(&view, &mut item, weapon, grade, sub);
        }
        item.id = it.id;
        if let Some(slot) = self.item_mut(id) {
            *slot = item;
        }
        Ok(Value::Int(old))
    }

    /// Корпус объекта: корабль (его корпус) или корпус-предмет.
    pub(super) fn hull_of(&mut self, v: &Value) -> Option<&mut GearItem> {
        match (Self::obj(v, REF_SHIP), Self::obj(v, REF_ITEM)) {
            (Some(sid), _) => self
                .w
                .ships
                .get_mut(&sid)?
                .gear
                .equipment
                .iter_mut()
                .find(|i| i.kind == HULL),
            (_, Some(id)) => self.item_mut(id).filter(|i| i.kind == HULL),
            _ => None,
        }
    }

    /// `HullType(объект[, вид])`: вид корпуса 0…10 (0 рейнджер, 2 пират, 9 особый, 10 флагман), не серия — её
    /// даёт `HullSeries`; нет корпуса — 0. Запись — младший байт, без проверки и пересчётов.
    fn hull_type(&mut self, a: &[Value]) -> Res {
        let v = a.first().ok_or_else(|| few("HullType"))?;
        let Some(h) = self.hull_of(v) else {
            return Ok(Value::Int(0));
        };
        let old = h.hull_kind;
        if let Some(n) = a.get(1) {
            h.hull_kind = n.as_i64() as u8;
        }
        Ok(Value::Int(i32::from(old)))
    }

    /// `ItemIsInUse(предмет[, корабль, надеть[, место]])`: надет — байт
    /// ячейки + 1 (у орудия второй группы огня — от 129), нет — 0. С кораблём и флагом — надеть или снять; `место − 1`
    /// пишется в ячейку целиком, без него ячейку даёт нормализация мест. Затем пересчёт корабля и событие 52.
    fn item_in_use(&mut self, a: &[Value]) -> Res {
        let v = a.first().ok_or_else(|| few("ItemIsInUse"))?;
        let Some(id) = Self::obj(v, REF_ITEM) else {
            return Ok(Value::Int(0));
        };
        let Some(it) = self.item_mut(id) else {
            return Ok(Value::Int(0));
        };
        let gear = it.kind > 7;
        let ship = (a.get(1).and_then(|v| Self::obj(v, REF_SHIP))).filter(|_| gear);
        let old = if it.installed {
            i32::from(it.cell) + 1
        } else {
            0
        };
        if let (Some(sid), Some(on)) = (ship, a.get(2)) {
            // Место 0 пишет 255: старший бит — вторая группа огня.
            let cell = a.get(3).map(|p| (p.as_i64() as u8).wrapping_sub(1));
            let acts = self.wear_item(sid, id, on.truthy(), cell);
            for (it, on) in &acts {
                self.w.equip_event(it, *on);
            }
            // Лишнее снимает нормализация мест, без событий.
            self.w.normalize_places(sid);
            self.w.refresh(sid);
            let none = Value::Dword(0);
            self.w.ship_note(
                sid,
                crate::scripts::events::ON_NON_STANDART_EQ_CHANGE,
                none.clone(),
                none,
                0,
            );
        }
        Ok(Value::Int(old))
    }

    /// Действие `ItemIsInUse`: надеть (`on`) или снять предмет `id` корабля `sid`; `cell` — его ячейка. Итог — события 45 и 44
    /// по порядку; предмета у корабля нет — ничего.
    fn wear_item(
        &mut self,
        sid: ShipId,
        id: u32,
        on: bool,
        cell: Option<u8>,
    ) -> Vec<(GearItem, bool)> {
        use crate::shipcmd::is_weapon;
        let mut acts = Vec::new();
        let Some(s) = self.w.ships.get_mut(&sid) else {
            return acts;
        };
        let gear = &mut *s.gear;
        let art = gear.artifacts.iter().position(|i| i.id == id);
        let (list, k) = match (art, gear.equipment.iter().position(|i| i.id == id)) {
            (Some(k), _) => (&mut gear.artifacts, k),
            (_, Some(k)) => (&mut gear.equipment, k),
            _ => return acts,
        };
        let kind = list[k].kind;
        let slot = (HULL..=DEFENSE).contains(&kind);
        if on {
            // Своё место освобождается, даже если стоит в нём сам предмет; у орудия при пяти надетых — последнее по
            // списку снаряжения.
            let off: Vec<usize> = if slot {
                (0..list.len())
                    .filter(|&n| list[n].kind == kind && list[n].installed)
                    .collect()
            } else if is_weapon(kind) {
                let worn: Vec<usize> = (0..list.len())
                    .filter(|&n| list[n].installed && is_weapon(list[n].kind))
                    .collect();
                worn.last()
                    .filter(|_| worn.len() >= 5)
                    .into_iter()
                    .copied()
                    .collect()
            } else {
                Vec::new()
            };
            for n in off {
                list[n].installed = false;
                acts.push((list[n].clone(), false));
            }
            list[k].installed = true;
            if let Some(cell) = cell {
                list[k].cell = cell;
            }
            acts.push((list[k].clone(), true));
        } else if art.is_some() {
            list[k].installed = false;
            acts.push((list[k].clone(), false));
        } else if slot {
            // Снимается стоящее в месте этого вида, даже другой предмет.
            for it in list.iter_mut().filter(|i| i.kind == kind && i.installed) {
                it.installed = false;
                acts.push((it.clone(), false));
            }
        } else if is_weapon(kind) && list[k].installed {
            // Остальные орудия сдвигаются на его место.
            let gap = list[k].cell & 0x7F;
            for it in list.iter_mut() {
                if it.installed && is_weapon(it.kind) && it.cell & 0x7F > gap {
                    it.cell -= 1;
                }
            }
            list[k].installed = false;
            acts.push((list[k].clone(), false));
        }
        // Снять вещь без места (хлам, вещь задания, зонд) нельзя: признак остаётся.
        acts
    }
}
