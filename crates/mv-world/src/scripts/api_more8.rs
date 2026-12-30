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
    if let Some(m) = usize::try_from(link.index - 1)
        .ok()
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
            it.jump = sub8(it.jump, "bonJump");
        }
        RADAR => it.radar = sub16(it.radar, "bonRadar"),
        SCANNER => it.scanner = sub8(it.scanner, "bonScan"),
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
                let source = self.w.ships[&sid].star;
                let mut docked: Vec<(u32, ShipId)> = self
                    .w
                    .ships
                    .values()
                    .filter(|s| s.star == source && s.docked == Some(sid))
                    .map(|s| (s.list_pos, s.id))
                    .collect();
                docked.sort_unstable();
                let moving = std::iter::once(sid).chain(docked.into_iter().rev().map(|(_, id)| id));
                for id in moving {
                    let pos = self.w.next_list_pos;
                    if let Some(s) = self.w.ships.get_mut(&id) {
                        if s.star != star {
                            s.from_star = s.star;
                        }
                        s.star = star;
                        s.list_pos = pos;
                        self.w.next_list_pos += 1;
                    }
                }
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
        let take = a.get(1).map_or(0, Value::as_i64).max(0);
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
                let left = n - rest;
                it.size = left as i32;
                it.price = (self.w.rules.balance.station_service.value * left)
                    .clamp(0, i64::from(i32::MAX)) as i32;
                rest = 0;
            }
        }
        Ok(Value::Int(if take > 0 { rest as i32 } else { sum as i32 }))
    }

    /// `DropItemInSystem(звезда, предмет, x, y[, tx, ty])`: предмет вне корабля — в космос звезды в точку, итог —
    /// номер в списке предметов звезды; с целью — «летящий» к точке цели (ложится в конце суток звезды), итог — номер в
    /// списке летящих.
    fn drop_in_system(&mut self, a: &[Value]) -> Res {
        if a.len() < 4 {
            return Err(few("DropItemInSystem"));
        }
        let (Some(star), Some(id)) = (
            Self::obj(&a[0], super::REF_STAR),
            Self::obj(&a[1], REF_ITEM),
        ) else {
            return Ok(Value::Empty);
        };
        if !self.w.stars.contains_key(&star) || !self.w.ai.script_items.contains_key(&id) {
            return Ok(Value::Empty);
        }
        let (x, y, fly) = match (a.get(4), a.get(5)) {
            (Some(tx), Some(ty)) => (tx.as_f64(), ty.as_f64(), true),
            _ => (a[2].as_f64(), a[3].as_f64(), false),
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
                    x: a[2].as_f64(),
                    y: a[3].as_f64(),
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

    /// `ItemIsInUse(предмет[, корабль, надеть[, место]])`: надет — `место + 1`, нет — 0; с кораблём и флагом —
    /// надеть или снять (у артефакта — флаг, у снаряжения — флаг и место `место − 1`), затем пересчёт корабля.
    fn item_in_use(&mut self, a: &[Value]) -> Res {
        let v = a.first().ok_or_else(|| few("ItemIsInUse"))?;
        let Some(id) = Self::obj(v, REF_ITEM) else {
            return Ok(Value::Int(0));
        };
        let ship = a.get(1).and_then(|v| Self::obj(v, REF_SHIP));
        let Some(it) = self.item_mut(id) else {
            return Ok(Value::Int(0));
        };
        let kind = it.kind;
        let old = if it.installed {
            i32::from(it.cell & 0x7F) + 1
        } else {
            0
        };
        if let (Some(sid), Some(on)) = (ship, a.get(2)) {
            let place = a.get(3).map(|p| (p.as_i64() - 1).clamp(0, 0x7F) as u8);
            let mut off: Vec<crate::model::GearItem> = Vec::new();
            let in_ship = self.w.ships.get_mut(&sid).and_then(|s| {
                let both = &mut *s.gear;
                let gear = &mut both.equipment;
                if let Some(index) = gear.iter().position(|i| i.id == id) {
                    let weapon = crate::shipcmd::is_weapon(kind);
                    // Стоящее в слоте снимается (45) и у того же предмета.
                    if on.truthy() && gear[index].installed && (43..=49).contains(&kind) {
                        off.push(gear[index].clone());
                    }
                    if on.truthy() && !gear[index].installed {
                        if (43..=49).contains(&kind) {
                            for other in gear.iter_mut().filter(|i| i.kind == kind) {
                                if std::mem::replace(&mut other.installed, false) {
                                    off.push(other.clone());
                                }
                            }
                            gear[index].cell &= 0x80;
                        } else if weapon {
                            let mut mounted: Vec<_> = gear
                                .iter_mut()
                                .filter(|i| i.installed && crate::shipcmd::is_weapon(i.kind))
                                .collect();
                            mounted.sort_by_key(|i| i.cell & 0x7f);
                            let slot = mounted.last().map_or(0, |i| ((i.cell & 0x7f) + 1).min(4));
                            if let Some(last) = mounted.last_mut()
                                && last.cell & 0x7f == slot
                            {
                                last.installed = false;
                                off.push(last.clone());
                            }
                            gear[index].cell = (gear[index].cell & 0x80) | slot;
                        }
                    } else if !on.truthy() && gear[index].installed && weapon {
                        let slot = gear[index].cell & 0x7f;
                        for other in gear.iter_mut().filter(|i| {
                            i.installed && crate::shipcmd::is_weapon(i.kind) && i.cell & 0x7f > slot
                        }) {
                            other.cell -= 1;
                        }
                    }
                    Some(&mut gear[index])
                } else {
                    both.artifacts.iter_mut().find(|i| i.id == id)
                }
            });
            if let Some(it) = in_ship {
                let was = std::mem::replace(&mut it.installed, on.truthy());
                if let (Some(p), false) = (place, (8..=41).contains(&it.kind)) {
                    it.cell = (it.cell & 0x80) | p;
                }
                // Артефакт — событие всегда, снаряжение в слоте надевается заново.
                let again = (8..=41).contains(&it.kind) || !off.is_empty();
                let changed = (was != it.installed || again).then(|| it.clone());
                // Нормализация мест снимает лишнее.
                self.w.normalize_places(sid);
                self.w.refresh(sid);
                // Надел или снял (44, 45), затем 52 кораблю.
                for it in &off {
                    self.w.equip_event(it, false);
                }
                if let Some(it) = changed {
                    self.w.equip_event(&it, it.installed);
                }
                let none = Value::Dword(0);
                self.w.ship_note(
                    sid,
                    crate::scripts::events::ON_NON_STANDART_EQ_CHANGE,
                    none.clone(),
                    none,
                    0,
                );
            }
        }
        Ok(Value::Int(old))
    }
}
