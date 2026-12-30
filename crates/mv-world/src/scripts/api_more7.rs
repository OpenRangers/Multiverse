use super::{Host, REF_ITEM, REF_PLANET, REF_SHIP, script_player};
use crate::ai::rng::ShipRng;
use crate::ai::view::View;
use crate::model::*;
use mv_script::Value;

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

/// Место склада или магазина: планета (вид 0) или станция (вид 1).
fn place_of(v: &Value) -> Option<(u8, u32)> {
    if let Value::Dword(x) = v {
        let id = x & 0x0FFF_FFFF;
        match x & 0xF000_0000 {
            REF_PLANET => return Some((0, id)),
            REF_SHIP => return Some((1, id)),
            _ => {}
        }
    }
    None
}

impl Host<'_> {
    pub(super) fn api_more7(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "CreateHull" => self.create_hull(a),
            "CapitalShipStats" => self.capital_ship_stats(a),
            "CreateGoods" => {
                if a.len() < 2 {
                    return Some(Err(few(name)));
                }
                let kind = a[0].as_i64();
                if !(0..=7).contains(&kind) {
                    self.log(format!("CreateGoods: вид {kind} не товар — 0"));
                    return Some(Ok(Value::Dword(0)));
                }
                let id = self.w.take_item_id();
                let n = a[1].as_i64().clamp(0, i64::from(i32::MAX)) as i32;
                // Вес = количество, цена = текущая средняя цена товара галактики × количество.
                let price = f64::from(self.w.price_bounds()[kind as usize].mid) * f64::from(n);
                let it = GearItem {
                    id,
                    kind: kind as u8,
                    size: n,
                    count: n,
                    price: price.clamp(0.0, f64::from(i32::MAX)) as i32,
                    owner: 6,
                    condition: 100.0,
                    // Третий аргумент — признак «естественный».
                    scatter: a.get(2).is_some_and(|v| v.as_i64() != 0),
                    ..GearItem::default()
                };
                self.w.ai.script_items.insert(id, it);
                Ok(Value::Dword(REF_ITEM | id))
            }
            "CreateZond" => {
                if a.len() < 2 {
                    return Some(Err(few(name)));
                }
                let t = a[0].as_i64().clamp(0, 5) as i32;
                let mut g = ShipRng(self.w.ai.rng);
                let seed = g.int(1, 10_000) as u32;
                self.w.ai.rng = g.0;
                let id = self.w.take_item_id();
                let mut it = self.w.make_probe(id, t, seed);
                it.owner = (a[1].as_i64() & 0xFF) as u8;
                if let (Some(sat), [_, _, x, y, z, ..]) = (it.satellite.as_mut(), a) {
                    sat.speed = [x, y, z].map(|v| v.as_i64().clamp(0, 255) as u8);
                }
                self.w.ai.script_items.insert(id, it);
                Ok(Value::Dword(REF_ITEM | id))
            }
            "CreateQuestItem" => {
                let Some(Value::Str(block)) = a.first() else {
                    return Some(Err(few(name)));
                };
                // Как посылка квеста на доставку: размер и цена от номера
                // предмета, владелец блока; затем владелец — второй аргумент (−1 — не менять).
                let id = self.w.take_item_id();
                let mut it = self.w.parcel_item(block, id);
                match a.get(1).map(Value::as_i64) {
                    Some(o) if o >= 0 => it.owner = o.min(7) as u8,
                    Some(_) => {}
                    None => it.owner = 6,
                }
                self.w.ai.script_items.insert(id, it);
                Ok(Value::Dword(REF_ITEM | id))
            }
            "AddItemToStorage" => self.add_to_storage(a),
            // Находка на поверхности: обе не 0 — 1, иначе 0.
            "AddItemToPlanet" => {
                if a.len() < 2 {
                    return Some(Err(few(name)));
                }
                let (Some(pid), Some(id)) =
                    (Self::obj(&a[0], REF_PLANET), Self::obj(&a[1], REF_ITEM))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let Some(mut it) = self.w.ai.script_items.remove(&id) else {
                    self.log(format!("AddItemToPlanet: предмета {id} нет вне кораблей"));
                    return Some(Ok(Value::Int(0)));
                };
                it.installed = false;
                it.target = (0, 0);
                if self.w.put_find(pid, it.clone()) {
                    Ok(Value::Int(1))
                } else {
                    self.w.ai.script_items.insert(id, it);
                    Ok(Value::Int(0))
                }
            }
            // Субкрэк игрока скриптов.
            "PlayerMayTakeSubCrack" => Ok(Value::Int(i32::from(
                script_player(self.w).is_some_and(|id| self.w.subcrack_open(id)),
            ))),
            "SubCrackCost" => Ok(Value::Int(self.w.subcrack_price() as i32)),
            "AddItemToShop" => {
                if a.len() < 2 {
                    return Some(Err(few(name)));
                }
                let (Some(place), Some(id)) = (place_of(&a[0]), Self::obj(&a[1], REF_ITEM)) else {
                    return Some(Ok(Value::Int(0)));
                };
                if !self.shop_exists(place) || !self.w.ai.script_items.contains_key(&id) {
                    return Some(Ok(Value::Int(0)));
                }
                let mut it = self.w.ai.script_items.remove(&id).expect("проверено");
                it.installed = false;
                it.target = (0, 0);
                self.shop_mut(place).expect("проверено").push(it);
                self.w.shop_regrid(place);
                Ok(Value::Int(1))
            }
            "ShopItems" => {
                let Some(place) = a.first().and_then(place_of) else {
                    return Some(Err(few(name)));
                };
                let Some(shop) = self.shop_mut(place) else {
                    return Some(Ok(Value::Int(0)));
                };
                Ok(match a.get(1) {
                    None => Value::Int(shop.len() as i32),
                    Some(i) => usize::try_from(i.as_i64())
                        .ok()
                        .and_then(|i| shop.get(i))
                        .map_or(Value::Dword(0), |x| Value::Dword(REF_ITEM | x.id)),
                })
            }
            _ => return None,
        })
    }

    fn shop_exists(&self, (kind, id): (u8, u32)) -> bool {
        match kind {
            0 => self.w.planets.contains_key(&id),
            _ => {
                self.w.bridge_station_active(id)
                    || self.w.ships.get(&id).is_some_and(|s| s.is_station())
            }
        }
    }

    fn shop_mut(&mut self, (kind, id): (u8, u32)) -> Option<&mut Vec<GearItem>> {
        match kind {
            0 => self.w.planets.get_mut(&id).map(|p| &mut p.shop),
            _ if self.shop_exists((kind, id)) => self.w.shop_station_mut(id).map(|s| &mut s.shop),
            _ => None,
        }
    }

    /// `CreateHull(вид, вместимость, техуровень, владелец[, серия[, построен пиратами]])`: меньше четырёх
    /// аргументов — ошибка; вес = прочность = вместимость, броня и цена — как у выдуманного корпуса с поправкой серии
    /// (по умолчанию −1); починен, без модуля, флагмана, щитов, перехватчиков и энергии. Вне корабля.
    fn create_hull(&mut self, a: &[Value]) -> Res {
        if a.len() < 4 {
            return Err("Error.Script CreateHull".into());
        }
        let kind = (a[0].as_i64() & 0xFF) as u8;
        let size = a[1].as_i64().clamp(1, i64::from(i32::MAX)) as i32;
        let level = a[2].as_i64().clamp(1, 8) as i32;
        let owner = (a[3].as_i64() & 0xFF) as u8;
        let series = a.get(4).map_or(-1, |v| v.as_i64() as i32);
        let pirate = a.get(5).is_some_and(Value::truthy);
        let id = self.w.take_item_id();
        let mut it = {
            let v = View::new(self.w);
            crate::birth::hull_item(&v, kind, level, size, owner, series, id)
        };
        it.id = id;
        it.installed = false;
        it.pirate_built = pirate;
        it.flagship = 0;
        self.w.ai.script_items.insert(id, it);
        Ok(Value::Dword(REF_ITEM | id))
    }

    /// `CapitalShipStats(объект[, вид[, наибольшая энергия]])`: корпус корабля или корпус-предмет (вне
    /// корабля, на корабле, на складе); иное — итог 0. Итог — признак флагмана до изменения; с `вид` — признак :=
    /// младший байт, у корпуса на корабле подпись вида корабля — по новому признаку. Без аргументов — ошибка.
    fn capital_ship_stats(&mut self, a: &[Value]) -> Res {
        let v = a
            .first()
            .ok_or_else(|| "Error.Script SF_CapitalShipStats".to_string())?;
        let new = a.get(1).map(|k| (k.as_i64() & 0xFF) as u8);
        let default_energy = self.w.rules.balance.script_events.capital_energy;
        let Some(h) = self.hull_of(v) else {
            return Ok(Value::Int(0));
        };
        let (old, id) = (h.flagship, h.id);
        let Some(f) = new else {
            return Ok(Value::Int(i32::from(old)));
        };
        h.flagship = f;
        let c = h.capital.get_or_insert_with(Default::default);
        if f == 1 {
            c.interceptors = true;
            c.energy_max = a.get(2).map_or(default_energy, |m| m.as_i64() as i32);
            c.energy = c.energy.min(c.energy_max);
        } else {
            c.interceptors = false;
            c.energy = 0;
            c.energy_max = 0;
        }
        if let Some(s) = self
            .w
            .ships
            .values_mut()
            .find(|s| s.gear.equipment.iter().any(|i| i.id == id))
        {
            World::sync_hull_look(s);
        }
        Ok(Value::Int(i32::from(old)))
    }

    /// `AddItemToStorage(место, предмет)`: склад игрока скриптов у планеты или станции — новая запись склада.
    fn add_to_storage(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err(few("AddItemToStorage"));
        }
        let (Some((kind, place)), Some(id)) = (place_of(&a[0]), Self::obj(&a[1], REF_ITEM)) else {
            return Ok(Value::Empty);
        };
        let Some(sid) = script_player(self.w) else {
            return Ok(Value::Empty);
        };
        if !self.shop_exists((kind, place)) {
            return Ok(Value::Empty);
        }
        let Some(mut item) = self.w.ai.script_items.remove(&id) else {
            self.log(format!("AddItemToStorage: предмета {id} нет вне кораблей"));
            return Ok(Value::Empty);
        };
        if item.kind <= 7 {
            self.w
                .put_stored_goods(sid, (kind, place), item.kind, item.size, item.price);
            self.w.rebuild_storage(sid);
            return Ok(Value::Empty);
        }
        item.target = (0, 0);
        self.w
            .store(sid, crate::shipcmd::Place { kind, id: place }, item);
        self.w.rebuild_storage(sid);
        Ok(Value::Empty)
    }
}
