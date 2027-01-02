use super::{Host, REF_ITEM, REF_PLANET, REF_SHIP, script_player};
use crate::countables::PROTOPLASM;
use crate::econ::rd;
use mv_script::Value;

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

impl Host<'_> {
    pub(super) fn api_count(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "CreateCustomCountableItem" => {
                let Some(v) = a.first() else {
                    return Some(Err(few(name)));
                };
                let block = match v {
                    Value::Str(s) => s.clone(),
                    v => v.as_i64().to_string(),
                };
                let key = format!("Items.CustomCountables.{block}");
                let prefix = format!("{key}.");
                if self.w.cfg_lang.block(&key).is_none()
                    && self
                        .w
                        .ai
                        .texts
                        .range(prefix.clone()..)
                        .next()
                        .is_none_or(|(k, _)| !k.starts_with(&prefix))
                {
                    return Some(Err(format!("Error.Script {name}: нет блока {key}")));
                }
                let n = a
                    .get(1)
                    .map_or(1, |v| v.as_i64().clamp(0, i64::from(i32::MAX)) as i32);
                let scatter = a.get(2).is_some_and(|v| v.as_i64() != 0);
                let it = self.w.new_countable(&block, n, scatter);
                let id = it.id;
                self.w.ai.script_items.insert(id, it);
                Ok(Value::Dword(REF_ITEM | id))
            }
            "CreateNodes" => {
                let Some(v) = a.first() else {
                    return Some(Err(few(name)));
                };
                let n = v.as_i64().clamp(0, i64::from(i32::MAX)) as i32;
                let series = a.get(1).map_or(0, |v| v.as_i64().clamp(0, 255) as u8);
                let scatter = a.get(2).is_some_and(|v| v.as_i64() != 0);
                let it = self.w.new_nodes(n, series, scatter);
                let id = it.id;
                self.w.ai.script_items.insert(id, it);
                Ok(Value::Dword(REF_ITEM | id))
            }
            "GetNodesFromStorage" => Ok(self.nodes_from_storage(a)),
            "ItemCount" => {
                if a.len() != 2 {
                    return Some(Err(format!("Error.Script {name}: нужно ровно 2 аргумента")));
                }
                let kind = a[1].as_i64();
                let n = Self::obj(&a[0], REF_SHIP)
                    .and_then(|id| self.w.ships.get(&id))
                    .map_or(0, |s| {
                        s.gear
                            .equipment
                            .iter()
                            .chain(&s.gear.artifacts)
                            .filter(|i| i64::from(i.kind) == kind)
                            .count()
                    });
                Ok(Value::Int(n as i32))
            }
            _ => return None,
        })
    }

    /// `GetNodesFromStorage([место[, взять[, серия]]])`.
    fn nodes_from_storage(&mut self, a: &[Value]) -> Value {
        let place = match a.first() {
            Some(Value::Dword(x)) => match x & 0xF000_0000 {
                REF_PLANET => Some((0u8, x & 0x0FFF_FFFF)),
                REF_SHIP => Some((1u8, x & 0x0FFF_FFFF)),
                _ => None,
            },
            _ => None,
        };
        let take = a.get(1).map_or(0, Value::as_i64).max(0);
        let series = a.get(2).map_or(-1, Value::as_i64);
        let Some(sid) = script_player(self.w) else {
            return Value::Int(0);
        };
        let mates = self.w.store_mates(sid);
        let fits = |r: &crate::model::StoredItem| {
            mates.contains(&r.ship)
                && r.item.kind == PROTOPLASM
                && place.is_none_or(|(k, id)| (r.place_kind.min(1), r.place) == (k, id))
                && (series < 0 || i64::from(r.item.dom_series) == series)
        };
        let sum: i64 = self
            .w
            .stored_items
            .iter()
            .filter(|r| fits(r))
            .map(|r| i64::from(r.item.size))
            .sum();
        let mut rest = take;
        let mut gone = Vec::new();
        let mut i = 0;
        while rest > 0 && i < self.w.stored_items.len() {
            let r = &mut self.w.stored_items[i];
            if !fits(r) {
                i += 1;
                continue;
            }
            let w = i64::from(r.item.size);
            if w <= rest {
                rest -= w;
                gone.push(self.w.stored_items.remove(i).item);
                continue;
            }
            let left = w - rest;
            r.item.price = rd(f64::from(r.item.price) / w as f64 * left as f64);
            r.item.size = left as i32;
            rest = 0;
        }
        for it in &gone {
            self.w.destroyed_gear(it);
        }
        Value::Int(sum.clamp(0, i64::from(i32::MAX)) as i32)
    }
}
