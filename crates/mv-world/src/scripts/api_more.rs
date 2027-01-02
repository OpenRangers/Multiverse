use super::tutorial::REF_PLACE;
use super::{Host, REF_SHIP, REF_STAR};
use crate::model::*;
use mv_script::Value;

/// Вид ссылки «дыра».
pub const REF_HOLE: u32 = 0x9000_0000;

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

impl Host<'_> {
    /// Функции третьей партии; `None` — не отсюда.
    pub(super) fn api_more(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "TruceBetweenShips" => self.truce_between(a),
            "OrderMove" | "OrderJump" | "OrderTeleport" | "OrderTakeOff" | "OrderFollowShip" => {
                self.script_order(name, a)
            }
            "NoComeKlingToStar" => {
                let Some(v) = a.first() else {
                    return Some(Err(few(name)));
                };
                let Some(st) = Self::obj(v, REF_STAR).and_then(|s| self.w.stars.get_mut(&s)) else {
                    return Some(Ok(Value::Empty));
                };
                let old = st.ai.no_dominators;
                if let Some(f) = a.get(1) {
                    st.ai.no_dominators = f.truthy();
                }
                Ok(Value::Int(i32::from(old)))
            }
            "StarHoles" => self.star_holes(a),
            "HoleX1" | "HoleY1" | "HoleX2" | "HoleY2" | "HoleStar2" | "HoleTurnCreate"
            | "HoleMap" => self.hole_field(name, a),
            _ => return None,
        })
    }

    /// `TruceBetweenShips(к1, к2)`: обе ссылки не 0, иначе ничего. Напарники `н1`, `н2`: оба есть и враги —
    /// перемирие `н1` с `н2`; `н1` и `к2` враги — `н1` с `к2`; `н2` и `к1` враги — `к1` с `н2`; затем `к1` с `к2`.
    fn truce_between(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err(few("TruceBetweenShips"));
        }
        let ship = |v: &Value| Self::obj(v, REF_SHIP).filter(|id| self.w.ships.contains_key(id));
        let (Some(k1), Some(k2)) = (ship(&a[0]), ship(&a[1])) else {
            return Ok(Value::Empty);
        };
        let partner = |k: ShipId| {
            let p = self.w.ships[&k].ai.partner;
            (p != 0 && self.w.ships.contains_key(&p)).then_some(p)
        };
        let (n1, n2) = (partner(k1), partner(k2));
        let foes =
            |x: ShipId, y: ShipId| self.w.ships[&x].ai.enemy == y || self.w.ships[&y].ai.enemy == x;
        let mut pairs = Vec::new();
        if let (Some(n1), Some(n2)) = (n1, n2)
            && foes(n1, n2)
        {
            pairs.push((n1, n2));
        }
        if let Some(n1) = n1
            && foes(n1, k2)
        {
            pairs.push((n1, k2));
        }
        if let Some(n2) = n2
            && foes(n2, k1)
        {
            pairs.push((k1, n2));
        }
        pairs.push((k1, k2));
        for (x, y) in pairs {
            self.w.truce_pair(x, y);
        }
        self.w.flush_reruns();
        Ok(Value::Empty)
    }

    /// Приказы скрипта: `OrderMove(к, x, y[, абс])`, `OrderJump(к, звезда[, абс])`, `OrderTakeOff(к)`,
    /// `OrderFollowShip(к, цель[, режим[, абс]])`. Ссылка 0 — ничего.
    fn script_order(&mut self, name: &str, a: &[Value]) -> Res {
        let need = if name == "OrderTakeOff" { 1 } else { 2 };
        if a.len() < need {
            return Err(few(name));
        }
        let Some(sid) = Self::obj(&a[0], REF_SHIP).filter(|id| self.w.ships.contains_key(id))
        else {
            return Ok(Value::Empty);
        };
        let (order, abs) = match name {
            "OrderMove" if a.len() >= 3 => (
                Order::fly(a[1].as_i64() as f64, a[2].as_i64() as f64),
                a.get(3).is_some_and(Value::truthy),
            ),
            "OrderMove" => {
                let bad_place =
                    || "Error.Script OrderMove: второй аргумент — не место скрипта".to_string();
                let place = Self::obj(&a[1], REF_PLACE).ok_or_else(bad_place)? as usize;
                let (_, x, y) = self.place_pos(place).ok_or_else(bad_place)?;
                let def = self.w.place_def(self.script, place).ok_or_else(bad_place)?;
                let (x, y) = self.w.place_point(
                    &self.w.ships[&sid],
                    x,
                    y,
                    f64::from(def.radius),
                    matches!(def.kind, 4 | 5),
                );
                (Order::fly(x, y), false)
            }
            "OrderTeleport" => {
                if a.len() < 4 {
                    return Err(few(name));
                }
                let Some(obj) =
                    Self::obj(&a[1], REF_STAR).filter(|id| self.w.stars.contains_key(id))
                else {
                    return Ok(Value::Empty);
                };
                (
                    Order {
                        kind: OrderKind::Teleport,
                        obj,
                        // Целые, как у `OrderMove`.
                        x: a[2].as_i64() as f64,
                        y: a[3].as_i64() as f64,
                        state: a.get(5).map_or(10, |v| v.as_i64() as u32),
                    },
                    a.get(4).is_some_and(Value::truthy),
                )
            }
            "OrderJump" => {
                let Some(star) =
                    Self::obj(&a[1], REF_STAR).filter(|s| self.w.stars.contains_key(s))
                else {
                    return Ok(Value::Empty);
                };
                // К своей звезде — приказ прежний, снимается только отложенная цель.
                if self.w.ships[&sid].star == star {
                    self.w.follow_targets.remove(&sid);
                    return Ok(Value::Empty);
                }
                (
                    Order {
                        kind: OrderKind::Jump,
                        obj: star,
                        ..Order::none()
                    },
                    a.get(2).is_some_and(Value::truthy),
                )
            }
            "OrderTakeOff" => (
                Order {
                    kind: OrderKind::TakeOff,
                    ..Order::none()
                },
                false,
            ),
            _ => {
                let Some(t) = Self::obj(&a[1], REF_SHIP).filter(|id| self.w.ships.contains_key(id))
                else {
                    return Ok(Value::Empty);
                };
                (
                    Order {
                        kind: OrderKind::Follow,
                        obj: t,
                        state: a.get(2).map_or(0, |v| v.as_i64().clamp(0, 255) as u32),
                        ..Order::none()
                    },
                    a.get(3).is_some_and(Value::truthy),
                )
            }
        };
        // «Движение» и «прыжок» скрипта снимают отложенную цель игрока.
        if matches!(name, "OrderMove" | "OrderJump" | "OrderTeleport") {
            self.w.follow_targets.remove(&sid);
        }
        if self.w.give_order_unlocked(sid, order)
            && let Some(s) = self.w.ships.get_mut(&sid)
        {
            s.ai.absolute = abs;
        }
        Ok(Value::Empty)
    }

    /// `StarHoles(звезда[, номер])`: дыры, у которых звезда — один из концов (по порядку списка дыр): без номера
    /// — число, с номером — `i`-я (с 0) или 0.
    fn star_holes(&mut self, a: &[Value]) -> Res {
        let Some(v) = a.first() else {
            return Err(few("StarHoles"));
        };
        let star = Self::obj(v, REF_STAR).unwrap_or(0);
        let list: Vec<u32> = self
            .w
            .holes
            .values()
            .filter(|h| star != 0 && (h.star1 == star || h.star2 == star))
            .map(|h| h.id)
            .collect();
        Ok(match a.get(1) {
            None => Value::Int(list.len() as i32),
            Some(i) => usize::try_from(i.as_i64())
                .ok()
                .and_then(|i| list.get(i))
                .map_or(Value::Dword(0), |&h| Value::Dword(REF_HOLE | h)),
        })
    }

    /// Поля дыры: концы `HoleX1` … `HoleY2` (целые, к ближайшему), `HoleStar2`, `HoleTurnCreate` (день
    /// создания), `HoleMap` (имя карты аркады); второй аргумент — запись; итог — прежнее значение. Не дыра — пусто.
    fn hole_field(&mut self, name: &str, a: &[Value]) -> Res {
        let Some(v) = a.first() else {
            return Err(few(name));
        };
        let Some(h) = Self::obj(v, REF_HOLE).and_then(|id| self.w.holes.get_mut(&id)) else {
            return Ok(Value::Empty);
        };
        let new = a.get(1);
        Ok(match name {
            "HoleMap" => {
                let old = Value::Str(h.map.clone());
                if let Some(Value::Str(m)) = new {
                    h.map = m.clone();
                }
                old
            }
            "HoleStar2" => {
                let old = Value::Dword(REF_STAR | h.star2);
                if let Some(s) = new.and_then(|v| Self::obj(v, REF_STAR)) {
                    h.star2 = s;
                }
                old
            }
            "HoleTurnCreate" => {
                let old = Value::Int(h.day);
                if let Some(d) = new {
                    h.day = d.as_i64() as i32;
                }
                old
            }
            _ => {
                let f = match name {
                    "HoleX1" => &mut h.x1,
                    "HoleY1" => &mut h.y1,
                    "HoleX2" => &mut h.x2,
                    _ => &mut h.y2,
                };
                let old = Value::Int(f.round_ties_even() as i32);
                if let Some(x) = new
                    && let Some(n) = super::finite_number(x)
                {
                    *f = n;
                }
                old
            }
        })
    }
}
