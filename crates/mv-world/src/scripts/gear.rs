use super::{Host, REF_ITEM, REF_MASK, REF_SHIP};
use crate::ai::buy::special_gun_edit;
use crate::ai::rng::ShipRng;
use crate::ai::shop::OFFER_WEAPON;
use crate::ai::view::View;
use crate::model::*;
use crate::shopdata::{before_percent, module_weight, special_price};
use crate::speed::HULL;
use mv_script::Value;

/// Своя фракция особого модуля из его блока конфига.
fn module_faction(cfg: &crate::cfgtree::CfgTree, hash: u32) -> Option<&str> {
    cfg.block("MicroModuls")?
        .items
        .iter()
        .find_map(|(name, node)| {
            let crate::cfgtree::CfgNode::Block(block) = node else {
                return None;
            };
            (super::api_more6::module_block_hash(name) == hash)
                .then(|| block.get("CustomFaction"))
                .flatten()
                .filter(|s| !s.is_empty())
        })
}

impl Host<'_> {
    /// Снаряжение и порождение из кода скрипта; `None` — вызов не отсюда.
    pub(super) fn gear_api(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        Some(match name {
            "FindBonusByName" => {
                let n = match a.first() {
                    Some(Value::Str(s)) => s.as_str(),
                    _ => "",
                };
                let mods = &self.w.rules.shop.modules;
                // Номер шаблона с 0; в предмете — номер + 1.
                Value::Int(
                    mods.iter()
                        .position(|m| m.name == n)
                        .map_or(-1, |i| i as i32),
                )
            }
            "CreateEquipment" => self.create_equipment(a),
            "AddItemToShip" => {
                self.add_item_to_ship(a);
                Value::Empty
            }
            "GetItemFromShip" => self.get_item_from_ship(a),
            "FreeItem" => {
                if let Some(id) = self.item_ref(a.first()) {
                    // Привязка снята до события 40: её код предмета уже не видит.
                    let meta = self.w.item_meta(id);
                    let link = self.w.link_code_now(id);
                    self.unlink_any(id);
                    if let Some((kind, name)) = meta {
                        self.w.freed_event((kind, &name, id), link);
                    }
                    self.w.drone_lost(id);
                    self.w.ai.script_items.remove(&id);
                    for s in self.w.ships.values_mut() {
                        s.gear.equipment.retain(|i| i.id != id);
                        s.gear.artifacts.retain(|i| i.id != id);
                    }
                }
                Value::Empty
            }
            "ShipRefit" => self.ship_refit(a),
            "ShipImproveItems" => {
                self.improve_items(a);
                Value::Empty
            }
            "Chameleon" => {
                let id = a.first().and_then(|v| {
                    Self::obj(v, REF_SHIP).or_else(|| {
                        (v.as_i64() == 0)
                            .then(|| super::script_player(self.w))
                            .flatten()
                    })
                });
                // `'GraphName'` — вернуть имя графики корабля, ничего не меняя: так моды SRU (`Assistant`, `ExpPilotBridge`, `ExpTC`, `ShuDomiks`) берут картинку корабля.
                if matches!(a.get(1), Some(Value::Str(g)) if g == "GraphName") {
                    let g = id
                        .and_then(|id| self.w.ships.get(&id))
                        .map(|s| s.graph.clone());
                    return Some(Value::Str(g.unwrap_or_default()));
                }
                if let Some(id) = id {
                    self.script_chameleon(id, a.get(1));
                }
                // Флаг — экран системы, если открыт он, закрыть и открыть заново. Итога нет, поэтому это
                // событие, а не вопрос: что открыто, проверяет сам клиент, единица работы ответа не ждёт.
                if a.get(2).is_some_and(|v| v.as_i64() != 0)
                    && self.w.form_now.is_none_or(|f| f == "StarMap")
                {
                    self.ui_event(crate::modal::ScriptUi::SystemReenter);
                }
                Value::Empty
            }
            _ => return None,
        })
    }

    /// У товаров в космосе нет отдельной записи снаряжения. Чтение через
    /// StarItems не должно создавать её или менять содержимое звезды.
    pub(super) fn space_goods(&self, id: u32) -> Option<&crate::look::SpaceItem> {
        self.w
            .stars
            .values()
            .flat_map(|s| &s.items)
            .find(|i| i.id == id && i.kind <= 7)
    }

    pub(super) fn item_for_text(&mut self, id: u32) -> Option<GearItem> {
        self.item_mut(id).cloned().or_else(|| {
            let i = self.space_goods(id)?;
            Some(GearItem {
                id,
                kind: i.kind,
                size: i.size,
                count: i.count,
                ..Default::default()
            })
        })
    }

    /// `Chameleon(s, имя)`: непустое имя — графика корабля подменена, доминаторская
    /// маскировка выключена (заряды и «раскрыта» прежние); без имени или с пустым — графика своя, маскировка сама не
    /// возвращается. После непустого имени — полный пересчёт показателей.
    fn script_chameleon(&mut self, id: ShipId, name: Option<&Value>) {
        let Some(s) = self.w.ships.get_mut(&id) else {
            return;
        };
        match name {
            Some(Value::Str(g)) if !g.is_empty() => {
                if !s.look.script_chameleon {
                    s.ai.before_script_graph = Some(std::mem::take(&mut s.graph));
                }
                s.graph.clone_from(g);
                s.look.script_chameleon = true;
                s.look.chameleon = false;
                s.look.drawn_mask = None;
                self.w.refresh_without_slots(id);
            }
            _ => {
                s.look.script_chameleon = false;
                s.look.drawn_mask = None;
                if let Some(graph) = s.ai.before_script_graph.take() {
                    s.graph = graph;
                }
                // Картинка строится заново и без подмены: так мод показывает корпус, который сам выдал.
                self.w.own_hull_graph(id);
            }
        }
    }

    /// Предмет по id, где бы он ни лежал: вне корабля (`script_items`), на складе игрока, в списке, артефактах и «выпадет
    /// при гибели наверняка» любого корабля, в магазинах, находкой планеты, в космосе.
    pub(super) fn item_mut(&mut self, id: u32) -> Option<&mut GearItem> {
        if self.w.ai.script_items.contains_key(&id) {
            return self.w.ai.script_items.get_mut(&id);
        }
        if let Some(i) = self.w.stored_items.iter().position(|s| s.item.id == id) {
            return Some(&mut self.w.stored_items[i].item);
        }
        if let Some(i) = self.w.ai.vault.iter().position(|(_, it)| it.id == id) {
            return Some(&mut self.w.ai.vault[i].1);
        }
        // Товар склада — копией его записи, какой она стала сейчас.
        if id != 0
            && let Some(g) = self.w.storage.iter().find(|g| g.id == id)
        {
            let it = g.item();
            self.w.ai.stored_goods_items.insert(id, it);
            return self.w.ai.stored_goods_items.get_mut(&id);
        }
        if let Some(star) = self
            .w
            .stars
            .values()
            .find(|s| s.items.iter().any(|i| i.id == id && i.kind > 7))
            .map(|s| s.id)
        {
            // Полной записи у предмета космоса может не быть (`UselessItemCreate`): заводим ту, что легла бы в трюм.
            if !self.w.ai.space_gear.contains_key(&id)
                && let Some(g) = self.w.space_item_gear(star, id)
            {
                self.w.ai.space_gear.insert(id, g);
            }
            return self.w.ai.space_gear.get_mut(&id);
        }
        self.w
            .ships
            .values_mut()
            .chain(self.w.garrison.values_mut().flatten())
            // ShipItems у упакованного транклюкатора тоже возвращает
            // ссылку, которой пользуются после возврата копии дрона.
            .chain(self.w.drone_records.values_mut())
            .chain(
                self.w
                    .bridges
                    .values_mut()
                    .filter(|b| b.mode > 0)
                    .map(|b| &mut b.station),
            )
            .flat_map(|s| {
                let own = s.gear.items_mut().chain(s.ai.sure_drop.iter_mut());
                own.chain(s.shop.iter_mut())
            })
            .chain(self.w.planets.values_mut().flat_map(|p| {
                p.shop
                    .iter_mut()
                    .chain(p.finds.iter_mut().map(|f| &mut f.item))
            }))
            .find(|i| i.id == id)
    }

    /// `SpecialToEquipment(n, предмет)`: `n ≥ 0` — особый модуль номер `n` на предмет: вес и цена — как
    /// у особого модуля магазина, корпус — вид «особый» 9, прочность := вес; прежний модуль не
    /// вычитается, снимается только его номер. `n < 0` — снять: вес и цена обратным делением, прочность корпуса — не
    /// больше веса, вид остаётся 9, числа орудия и фракция модуля возвращаются.
    /// Предмет — любой, кроме товара, или запись предмета скрипта; иное — исключение. У артефакта и
    /// прочих меняются номер, вес, цена и фракция.
    pub(super) fn special_to_equipment(&mut self, a: &[Value]) -> Result<Value, String> {
        let first_is_item = matches!(a.first(), Some(Value::Dword(x)) if x & REF_MASK == REF_ITEM);
        if first_is_item || a.len() < 2 {
            return self.special_random(a);
        }
        let not_eq = || Err("Error.Script SpecialToEquipment - not eq".to_string());
        let n = Self::arg_i(a, 0) as i32;
        // Номер шаблона с 0, как итог `FindBonusByName`.
        let m = usize::try_from(n)
            .ok()
            .and_then(|i| self.w.rules.shop.modules.get(i))
            .cloned();
        let Some(id) = self.item_of3(a.get(1)) else {
            return not_eq();
        };
        if n >= 0 && m.is_none() {
            self.log(format!("ОШИБКА SpecialToEquipment: нет модуля {n}"));
            return Ok(Value::Empty);
        }
        let micro = self.w.micro.clone();
        let lang = self.w.cfg_lang.clone();
        let was = self.item_mut(id).map(|i| i.clone());
        let gun = was
            .as_ref()
            .and_then(|i| crate::ai::buy::weapon_of(self.w, i));
        // Проценты прежнего модуля — для снятия.
        let removed = was
            .and_then(|i| i.special)
            .and_then(|r| self.w.rules.shop.module_by(&r))
            .map(|m| (m.size, m.cost));
        let Some(it) = self.item_mut(id).filter(|i| i.kind > 7) else {
            return not_eq();
        };
        if let Some(m) = m {
            let link = ModRef {
                index: n + 1,
                hash: m.hash,
            };
            it.special = Some(link);
            if let Some(faction) = module_faction(&lang, m.hash) {
                it.faction = faction.to_string();
            }
            special_gun_edit(it, gun, micro.lookup(&link), 1);
            it.size = module_weight(it.size, m.size);
            it.price = special_price(it.price.into(), m.cost, 10.0) as i32;
            if it.kind == HULL {
                it.hull_kind = 9;
                it.hp = it.size;
            }
        } else {
            let Some(old) = it.special.take() else {
                return Ok(Value::Empty);
            };
            special_gun_edit(it, gun, micro.lookup(&old), -1);
            if module_faction(&lang, old.hash) == Some(it.faction.as_str()) {
                it.faction.clear();
            }
            if let Some((size, cost)) = removed {
                it.size = before_percent(it.size, size);
                it.price = before_percent(it.price, cost);
            }
            if it.kind == HULL {
                it.hp = it.hp.min(it.size);
                it.price = it.price.min(100_000_000);
            }
        }
        let ship = self
            .w
            .ships
            .values_mut()
            .find(|s| s.gear.equipment.iter().any(|i| i.id == id));
        if let Some(s) = ship {
            World::sync_hull_look(s);
        }
        Ok(Value::Empty)
    }

    /// Случайный `SpecialToEquipment(предмет [, уровень])`: кандидаты — модули «только особые», которые
    /// где-то предлагаются (`Ruins` не пуст или модуль планет), подходящие к предмету по `Equipments` и `Owner`, с
    /// приоритетом `≤ round(100 · уровень / 8)` (уровень по умолчанию — ТУ галактики); до 101 тяги `I[0, n − 1]`
    /// генератора галактики, пока приоритет не станет `≥ max(0, лучший − 40)`; модуль ставится, итог — его номер (с 0),
    /// нет кандидатов — −1.
    fn special_random(&mut self, a: &[Value]) -> Result<Value, String> {
        let Some(id) = a.first().and_then(|v| Self::obj(v, REF_ITEM)) else {
            return Ok(Value::Int(-1));
        };
        let tech = View::new(self.w).tech;
        let level = if a.len() > 1 {
            Self::arg_i(a, 1) as i32
        } else {
            tech
        };
        let Some(item) = self.item_mut(id).map(|i| i.clone()) else {
            return Ok(Value::Int(-1));
        };
        let tokens = self.w.module_tokens(&item);
        if tokens.is_empty() {
            return Ok(Value::Int(-1));
        }
        let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
        let cap = (100.0 * f64::from(level) / 8.0).round_ties_even() as i32;
        let tables = &self.w.rules.shop;
        let made = (&item).into();
        let fits = |m: &crate::shopdata::MicroModule| {
            let offered =
                !m.ruins.is_empty() || tables.planet_modules.iter().any(|p| p.hash == m.hash);
            offered && m.priority <= cap && m.fits_special_item(&tokens, &made)
        };
        let cands: Vec<usize> = tables
            .modules
            .iter()
            .enumerate()
            .filter(|(_, m)| fits(m))
            .map(|(i, _)| i)
            .collect();
        let Some(best) = cands.iter().map(|&i| tables.modules[i].priority).max() else {
            return Ok(Value::Int(-1));
        };
        let min = (best - self.w.rules.balance.scenarios.delta).max(0);
        let mut rng = ShipRng(self.w.ai.rng);
        let mut pick = cands[0];
        for _ in 0..self.w.rules.balance.scenarios.trials {
            pick = cands[rng.int(0, cands.len() as i32 - 1) as usize];
            if tables.modules[pick].priority >= min {
                break;
            }
        }
        self.w.ai.rng = rng.0;
        self.special_to_equipment(&[Value::Int(pick as i32), a[0].clone()])?;
        Ok(Value::Int(pick as i32))
    }

    /// `CreateEquipment(вид, вес, уровень, владелец)`: новый предмет снаряжения вне корабля, без тяг; id —
    /// счётчик галактики. Вид не снаряжение — 0.
    pub(super) fn create_equipment(&mut self, a: &[Value]) -> Value {
        let kind = Self::arg_i(a, 0);
        let size = Self::arg_i(a, 1).clamp(1, i64::from(i32::MAX)) as i32;
        let level = Self::arg_i(a, 2).clamp(1, 8) as i32;
        let owner = Self::arg_i(a, 3).clamp(0, 7) as u8;
        // Цистерна: ёмкость `вес mod 256` (она же масса), топливо
        // `min(ёмкость, уровень)`, цена `10 · ёмкость`.
        if kind == 72 {
            let cap = Self::arg_i(a, 1).rem_euclid(256) as i32;
            let id = self.w.take_item_id();
            let it = GearItem {
                id,
                kind: 72,
                size: cap,
                cap: cap as u8,
                fuel: cap.min(Self::arg_i(a, 2).clamp(0, 255) as i32) as u32,
                price: (self.w.rules.balance.scenarios.unit * cap),
                owner,
                condition: 100.0,
                ..GearItem::default()
            };
            self.w.ai.script_items.insert(id, it);
            return Value::Dword(REF_ITEM | id);
        }
        if !(42..=67).contains(&kind) {
            self.log(format!("ЗАГЛУШКА CreateEquipment вида {kind} — 0"));
            return Value::Dword(0);
        }
        let kind = kind as u8;
        let id = self.w.take_item_id();
        let mut it = {
            let v = View::new(self.w);
            match kind {
                HULL => crate::birth::hull_item(&v, 0, level, size, owner, -1, id),
                50..=67 => crate::birth::gear(&v, OFFER_WEAPON, kind - 49, level, size, owner, id),
                _ => crate::birth::gear(&v, kind, 0, level, size, owner, id),
            }
        };
        it.id = id;
        it.installed = false;
        self.w.ai.script_items.insert(id, it);
        Value::Dword(REF_ITEM | id)
    }

    /// `AddItemToShip(s, предмет)`: корпус кораблю без корпуса — в начало и надеть; артефакт — в артефакты;
    /// прочее снаряжение — в конец списка, не надевая.
    fn add_item_to_ship(&mut self, a: &[Value]) {
        let ship = a.first().and_then(|v| Self::obj(v, REF_SHIP));
        let item = a.get(1).and_then(|v| Self::obj(v, REF_ITEM));
        let (Some(ship), Some(item)) = (ship, item) else {
            return;
        };
        let Some(it) = self.w.ai.script_items.remove(&item) else {
            self.log(format!("AddItemToShip: предмета {item} нет вне кораблей"));
            return;
        };
        // Стопка: слить с первой годной стопкой трюма (слитая уничтожена — 40), нет — в конец.
        let mut it = match self.w.stack_to_hold(ship, it) {
            Ok(merged) => {
                if let Some(m) = merged {
                    self.w.destroyed_gear(&m);
                }
                return;
            }
            Err(it) => *it,
        };
        let Some(s) = self.w.ships.get_mut(&ship) else {
            self.w.ai.script_items.insert(item, it);
            return;
        };
        let has_hull = s.gear.equipment.iter().any(|i| i.kind == HULL);
        let hull_given = it.kind == HULL && !has_hull;
        match it.kind {
            HULL if !has_hull => {
                it.installed = true;
                s.gear.equipment.insert(0, it);
            }
            0..=7 => {
                let n = it.size.max(0) as u32;
                let c = &mut s.ai.cargo[usize::from(it.kind)];
                c.count = c.count.saturating_add(n);
                c.cost = c.cost.wrapping_add(it.price);
                s.gear.cargo = s.gear.cargo.saturating_add(n);
            }
            8..=41 => s.gear.artifacts.push(it),
            _ => {
                it.installed = false;
                s.gear.equipment.push(it);
            }
        }
        if let Some(s) = self.w.ships.get_mut(&ship) {
            World::sync_hull_look(s);
        }
        // Корпус кораблю без корпуса — пересчёт показателей и событие 52.
        if hull_given {
            self.w.refresh(ship);
            let none = Value::Dword(0);
            self.w.ship_note(
                ship,
                crate::scripts::events::ON_NON_STANDART_EQ_CHANGE,
                none.clone(),
                none,
                0,
            );
        }
    }

    /// `GetItemFromShip(s, i | предмет)`: вынуть предмет из списка корабля (номер — как у `ShipItems`, 0 —
    /// корпус); он снимается и ложится вне корабля. Событие 45 — у надетого и всегда у корпуса, пока предмет ещё в списке. Показатели корабля прежние. Итог — сам предмет; неверный номер
    /// — 0.
    fn get_item_from_ship(&mut self, a: &[Value]) -> Value {
        let Some(ship) = a.first().and_then(|v| Self::obj(v, REF_SHIP)) else {
            return Value::Dword(0);
        };
        let by_ref = a.get(1).and_then(|v| Self::obj(v, REF_ITEM));
        let index = Self::arg_i(a, 1);
        let Some(s) = self.w.ships.get_mut(&ship) else {
            return Value::Dword(0);
        };
        let order = super::ship_item_ids(s);
        let id = by_ref.or_else(|| {
            usize::try_from(index)
                .ok()
                .and_then(|i| order.get(i).copied())
        });
        let gear = &mut *s.gear;
        // Только снаряжение и трюм: артефакт вынимает `GetArtFromShip`.
        let Some(it) = id.and_then(|id| gear.equipment.iter_mut().find(|i| i.id == id)) else {
            return Value::Dword(0);
        };
        let was_on = std::mem::replace(&mut it.installed, false);
        let off = (was_on || it.kind == HULL).then(|| it.clone());
        let id = it.id;
        if let Some(off) = off {
            self.w.equip_event(&off, false);
        }
        self.take_out(ship, id);
        Value::Dword(REF_ITEM | id)
    }

    /// Предмет `id` из списков корабля `ship` — вне корабля; код события мог убрать его раньше.
    pub(super) fn take_out(&mut self, ship: ShipId, id: u32) {
        let Some(s) = self.w.ships.get_mut(&ship) else {
            return;
        };
        let gear = &mut *s.gear;
        let it = match gear.equipment.iter().position(|i| i.id == id) {
            Some(p) => Some(gear.equipment.remove(p)),
            None => {
                (gear.artifacts.iter().position(|i| i.id == id)).map(|p| gear.artifacts.remove(p))
            }
        };
        if let Some(it) = it {
            World::sync_hull_look(s);
            self.w.ai.script_items.insert(id, it);
        }
    }

    /// `ShipRefit(s [, вес [, деньги]])`: деньги — не меньше третьего аргумента; один проход покупки на планете
    /// (как у новорождённого: генератор планеты и галактики); вес корпуса — не меньше второго (прочность := вес);
    /// полный пересчёт показателей. Каждое «снять» и «надеть» раскладок прохода — событие 45 или 44, когда
    /// корабль уже в мире. Итог — 1.
    fn ship_refit(&mut self, a: &[Value]) -> Value {
        let Some(sid) = a.first().and_then(|v| Self::obj(v, REF_SHIP)) else {
            return Value::Int(1);
        };
        let (mut s, record) = match self.w.ships.get(&sid) {
            Some(s) => (s.clone(), None),
            None => {
                let Some((&key, drone)) = self.w.drone_records.iter().find(|(_, d)| d.id == sid)
                else {
                    return Value::Int(1);
                };
                (drone.clone(), Some(key))
            }
        };
        if let Some(m) = a.get(2) {
            s.ai.money =
                s.ai.money
                    .max(m.as_i64().clamp(0, i64::from(u32::MAX)) as u32);
        }
        let before = self.w.act_ready().then(|| s.clone());
        let mut log = crate::ai::buy::WearLog::new();
        let location = (s.star, s.planet, s.docked);
        if (record.is_some() || s.star == 0)
            && let Some(info) = &s.ai.drone
        {
            s.planet = None;
            s.docked = None;
            if let Some(master) = self.w.ships.get(&info.master) {
                (s.star, s.planet, s.docked) = (master.star, master.planet, master.docked);
            }
        }
        let station = s
            .docked
            .filter(|d| self.w.ships.get(d).is_some_and(Ship::is_station));
        match s.planet.and_then(|p| self.w.planets.get(&p)).cloned() {
            Some(p) => {
                let mut rng = ShipRng(p.ai.rng);
                log = self.w.newborn_purchases(&mut s, &p, &mut rng, 1);
                if let Some(pl) = self.w.planets.get_mut(&p.id) {
                    pl.ai.rng = rng.0;
                }
            }
            None => match station {
                Some(st) => log = self.w.station_purchases(&mut s, st, 1),
                None => self.log(format!(
                    "ShipRefit({sid}): не на планете и не у станции — прохода нет"
                )),
            },
        }
        (s.star, s.planet, s.docked) = location;
        if let Some(wt) = a.get(1).map(|v| v.as_i64() as i32)
            && let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL)
            && h.size < wt
        {
            h.size = wt;
            h.hp = wt;
        }
        World::sync_hull_look(&mut s);
        let now = before.is_some().then(|| s.clone());
        if let Some(key) = record {
            s.speed = self.w.formula_speed(&s);
            s.ai.measures = Some(self.w.measure_ship(&s));
            self.w.drone_records.insert(key, s);
        } else {
            self.w.ships.insert(sid, s);
            self.w.refresh_without_slots(sid);
        }
        if let (Some(b), Some(n)) = (before, now) {
            self.w.wear_events(&b, &n, &log);
        }
        Value::Int(1)
    }

    /// `ShipImproveItems(s [, n])`: `n` раз улучшить случайное снаряжение корабля, тяги — генератор корабля.
    /// Один раз: выбор самого дорогого из прошедших `U < 0,5` (годен, корпус…орудие, надет или корпус, производитель
    /// 0…4 или 7); улучшение (крупное или среднее); `U < 0,3` и без микромодуля — микромодуль на него же, иначе второй
    /// проход (`U < 0,3`, годен, надет, без микромодуля) и самому дорогому — микромодуль при `U < 0,9`. После всех `n` —
    /// полный пересчёт, поправка веса корпуса и снова полный пересчёт.
    fn improve_items(&mut self, a: &[Value]) {
        let Some(sid) = a.first().and_then(|v| Self::obj(v, REF_SHIP)) else {
            return;
        };
        let n = a.get(1).map_or(1, Value::as_i64).max(0);
        // Полный проход с пересчётом корабля дороже команды интерпретатора.
        if !mv_script::run::charge_native_steps((n as u64).saturating_mul(20_000)) {
            self.log("ошибка ShipImproveItems: превышен лимит работы скрипта".into());
            return;
        }
        let Some(mut s) = self.w.ships.get(&sid).cloned() else {
            return;
        };
        let mut rng = ShipRng(s.ai.rng);
        {
            let v = View::new(self.w);
            for _ in 0..n {
                crate::ai::progress::improve_pass(&v, &mut s, &mut rng);
            }
        }
        s.ai.rng = rng.0;
        World::sync_hull_look(&mut s);
        self.w.ships.insert(sid, s);
        self.w.refresh_without_slots(sid);
        let mut s = self.w.ships[&sid].clone();
        {
            let v = View::new(self.w);
            // После всех `n`: желаемого свободного места больше свободного — корпус тяжелеет на разницу; на
            // планете, у станции или вне звезды прочность корпуса := вес.
            let free = i64::from(crate::ai::items::free_space(&s));
            if let Some(want) = crate::ai::buy::want_free(&v, &s)
                && want > free
            {
                let still = s.planet.is_some() || s.docked.is_some() || s.hyper;
                if let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL) {
                    h.size = (i64::from(h.size) + want - free).min(i64::from(i32::MAX)) as i32;
                    if still {
                        h.hp = h.size;
                    }
                }
            }
        }
        World::sync_hull_look(&mut s);
        self.w.ships.insert(sid, s);
        self.w.refresh_without_slots(sid);
    }
}
