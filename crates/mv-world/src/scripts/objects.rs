//! Корабль и предмет космоса.
use super::{Host, REF_ITEM, REF_SHIP, REF_STAR, script_player};
use crate::model::*;
use crate::speed::ENGINE;
use crate::targets::TARGET_ITEM;
use mv_script::Value;

impl Host<'_> {
    pub(super) fn objects(&mut self, name: &str, a: &[Value]) -> Option<Result<Value, String>> {
        let arg = a.first();
        let ship = arg.and_then(|v| Self::obj(v, REF_SHIP));
        let bad = || format!("Error.Script {name}: неверные аргументы");
        Some(match name {
            "EnginePower" => {
                let [v, ..] = a else { return Some(Err(bad())) };
                let e = if let Some(id) = ship {
                    self.w.ships.get_mut(&id).and_then(|s| {
                        s.gear
                            .equipment
                            .iter_mut()
                            .find(|i| i.installed && i.kind == ENGINE)
                    })
                } else {
                    self.item_ref(Some(v))
                        .and_then(|id| self.item_mut(id))
                        .filter(|i| i.kind == ENGINE)
                };
                let Some(e) = e else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = e.out;
                if let Some(x) = a.get(1) {
                    e.out = x.as_i64() as u8;
                }
                Ok(Value::Int(old.into()))
            }
            "ShipDroidRepair" => {
                if a.len() != 1 {
                    return Some(Err(bad()));
                }
                let points = ship
                    .and_then(|id| self.w.ships.get(&id))
                    .map_or(0, |s| self.w.ship_droid_repair(s));
                Ok(Value::Int(points))
            }
            "IsChameleon" => {
                let id = if arg.is_some_and(|x| x.as_i64() == 0) {
                    script_player(self.w)
                } else {
                    ship
                };
                Ok(Value::Int(i32::from(
                    id.and_then(|id| self.w.ships.get(&id))
                        .is_some_and(|s| s.look.script_chameleon),
                )))
            }
            "GetItemFromStar" => {
                let [star, what] = a else {
                    return Some(Err(bad()));
                };
                let id = Self::obj(star, REF_STAR)
                    .filter(|z| *z != 0)
                    .and_then(|star| {
                        let st = self.w.stars.get(&star)?;
                        let id = if what.as_i64() > 65536 {
                            // Запись предмета скрипта в списке звезды не находится.
                            Self::obj(what, REF_ITEM)?
                        } else {
                            st.items.get(usize::try_from(what.as_i64()).ok()?)?.id
                        };
                        self.w.take_star_item(star, id).then_some(REF_ITEM | id)
                    });
                Ok(Value::Dword(id.unwrap_or(0)))
            }
            "ShipConnect" => self
                .w
                .connect_ship(ship.unwrap_or(0))
                .map(|()| Value::Empty),
            _ => return None,
        })
    }
}

impl World {
    fn take_star_item(&mut self, star: StarId, id: u32) -> bool {
        let Some(st) = self.stars.get(&star) else {
            return false;
        };
        let Some(i) = st.items.iter().position(|x| x.id == id) else {
            return false;
        };
        if self.item_gone_in_battle(star, id) {
            return false;
        }
        let Some(item) = self.space_item_gear(star, id) else {
            return false;
        };
        let st = self.stars.get_mut(&star).unwrap();
        let it = st.items.remove(i);
        st.ai.items.retain(|x| x.id != id);
        st.ai.flying.retain(|x| x.id != id);
        if let Some(v) = self.ai.script_landing.get_mut(&star) {
            v.retain(|x| x.id != id);
        }
        let target = (TARGET_ITEM, id);
        for m in &mut st.missiles {
            if m.target == target {
                m.target = (0, 0);
            }
            if m.prev_target == target {
                m.prev_target = (0, 0);
            }
        }
        for s in self.ships.values_mut() {
            s.ai.pickups.retain(|v| *v != id);
            for it in &mut s.gear.equipment {
                if it.target == target {
                    it.target = (0, 0);
                }
            }
        }
        self.ai.space_gear.remove(&id);
        self.ai.script_items.insert(id, item);
        self.detach_battle_item(star, id);
        if let Some((z, frame)) = self.film_step
            && z == star
        {
            self.script_takes.push((
                star,
                mv_film::Event {
                    frame,
                    kind: mv_film::EventKind::ItemTaken {
                        item: id,
                        ship: 0,
                        at: (it.x as f32, it.y as f32),
                    },
                },
            ));
        }
        true
    }
}
