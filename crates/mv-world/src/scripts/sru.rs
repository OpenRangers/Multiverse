use super::events::{REF_ASTEROID, REF_MISSILE};
use super::{Host, REF_ITEM, REF_MASK, REF_SHIP, REF_STAR, script_player, ship_ref};
use crate::model::ModRef;
use mv_script::Value::{self, Dword, Empty, Int, Str};

impl Host<'_> {
    pub(super) fn sru_api(&mut self, name: &str, a: &[Value]) -> Option<Result<Value, String>> {
        let min = match name {
            "BuildCustomRuins"
            | "RuinsChangeType"
            | "StopMovingItem"
            | "ShipPicksItem"
            | "StarDeleteCustomStarInfo" => 2,
            "StarAddCustomStarInfo" | "DealDamageToShip" => 3,
            "SpawnMissile" => 9,
            "ShipAverageDamage" => 1,
            _ => return None,
        };
        if a.len() < min {
            let prefix = if name == "ShipPicksItem" { "SF_" } else { "" };
            return Some(Err(format!("Error.Script {prefix}{name}")));
        }
        Some(self.sru_call(name, a))
    }

    fn sru_call(&mut self, name: &str, a: &[Value]) -> Result<Value, String> {
        let sid = Self::obj(&a[0], REF_SHIP);
        let star = Self::obj(&a[0], REF_STAR).filter(|&z| z != 0 && self.w.stars.contains_key(&z));
        let item = || {
            a.get(1)
                .and_then(|v| Self::obj(v, REF_ITEM))
                .or_else(|| self.script_item_id(a.get(1)).map(|x| x.1))
        };
        let text = |i: usize| match a.get(i) {
            Some(Str(s)) => s.clone(),
            Some(x) => x.as_i64().to_string(),
            None => String::new(),
        };
        Ok(match name {
            "BuildCustomRuins" => {
                let Some(z) = star else { return Ok(Empty) };
                let loc = script_player(self.w)
                    .and_then(|p| self.w.ships.get(&p))
                    .map_or(z, |s| s.star);
                let standing = a.get(2).map_or(1, |v| v.as_i64() as u8);
                ship_ref(self.w.custom_station(z, loc, text(1), standing))
            }
            "RuinsChangeType" => {
                let k = match &a[1] {
                    Str(s) => super::tutorial::STATION_CODES
                        .iter()
                        .position(|&key| key == s)
                        .map_or_else(|| mv_script::run::to_int(&a[1]) as u8, |i| i as u8 + 6),
                    v => v.as_i64() as u8,
                };
                if (6..=13).contains(&k)
                    && let Some(s) = sid.and_then(|id| self.w.ships.get_mut(&id))
                    && crate::ruins::station_type(s).is_some()
                {
                    s.ship_type = i32::from(k);
                    s.look.label = k;
                }
                Empty
            }
            "ShipPicksItem" => {
                let Some(id) = item().filter(|&x| x != 0) else {
                    return Ok(Int(0));
                };
                let Some(s) = sid.and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Ok(Int(0));
                };
                let pick = &mut s.ai.pickups;
                let dropped = &mut s.ai.dropped;
                let Some(mode) = a.get(2).map(Value::as_i64) else {
                    return Ok(Int(if pick.contains(&id) {
                        1
                    } else if dropped.contains(&id) {
                        -1
                    } else {
                        0
                    }));
                };
                if mode >= 0 && dropped.contains(&id) {
                    return Ok(Int(0));
                }
                if mode > 0 {
                    if !pick.contains(&id) {
                        pick.push(id)
                    }
                } else {
                    pick.retain(|&v| v != id);
                    if mode < 0 && !dropped.contains(&id) {
                        dropped.push(id)
                    }
                }
                Empty
            }
            "StarAddCustomStarInfo" | "StarDeleteCustomStarInfo" => {
                let Some(z) = star else { return Ok(Empty) };
                let list = &mut self.w.stars.get_mut(&z).unwrap().ai.custom_infos;
                if name == "StarAddCustomStarInfo" {
                    list.push(crate::aidata::StarInfo {
                        name: text(2),
                        icon: text(4),
                        text: text(5),
                        key: text(1),
                        place: Self::arg_i(a, 3) as i32,
                    });
                } else {
                    let at = match &a[1] {
                        Str(s) => list.iter().position(|x| x.key == *s),
                        v => usize::try_from(v.as_i64()).ok(),
                    };
                    if let Some(i) = at.filter(|&i| i < list.len()) {
                        list.remove(i);
                    }
                }
                Empty
            }
            "StopMovingItem" => {
                let (Some(z), Some(id)) = (star, item()) else {
                    return Ok(Int(0));
                };
                Int(i32::from(self.w.stop_moving_item(z, id)))
            }
            "SpawnMissile" => {
                let Some(z) = star else { return Ok(Empty) };
                let kind = match &a[8] {
                    Str(key) => {
                        self.w
                            .ai
                            .custom_weapons
                            .iter()
                            .find(|c| &c.name == key)
                            .ok_or_else(|| format!("Error.Script {name}: {key}"))?
                            .kind
                    }
                    v => v.as_i64() as u8,
                };
                let module = |i: usize| {
                    let n = usize::try_from(a.get(i)?.as_i64()).ok()?;
                    let m = self.w.rules.shop.modules.get(n)?;
                    Some(ModRef {
                        index: n as i32 + 1,
                        hash: m.hash,
                    })
                };
                let raw = a[1].as_i64() as u32;
                let tag = [0, REF_SHIP, REF_ITEM, REF_ASTEROID, REF_MISSILE]
                    .iter()
                    .position(|&k| k == raw & REF_MASK)
                    .unwrap_or(0);
                let id = self.w.ai.next_missile;
                self.w.ai.next_missile = id.wrapping_add(1);
                let mut missile = crate::missile::Missile {
                    id,
                    kind,
                    name: match &a[8] {
                        Str(key) => key.clone(),
                        _ => String::new(),
                    },
                    tech: 1,
                    target: if tag == 0 {
                        (0, 0)
                    } else {
                        (tag as u8, raw & !REF_MASK)
                    },
                    // Все числа — целые, дробное отбрасывается к нулю.
                    x: a[2].as_i64() as f32,
                    y: a[3].as_i64() as f32,
                    heading: a[4].as_i64() as f32,
                    damage: (a[5].as_i64() as i32, a[6].as_i64() as i32),
                    max_speed: a[7].as_i64() as f32,
                    mm: module(9),
                    special: module(10),
                    last: crate::missile::LAST_START,
                    ..Default::default()
                };
                if (self.w.film_step)
                    .is_some_and(|(s, frame)| s == z && frame < mv_film::TAIL_START)
                {
                    missile.start_free();
                }
                self.w.stars.get_mut(&z).unwrap().missiles.push(missile);
                Dword(REF_MISSILE | id)
            }
            "DealDamageToShip" => {
                let Some(t) = sid else { return Ok(Int(0)) };
                let source = (
                    Self::obj(&a[1], REF_SHIP),
                    Self::obj(&a[1], REF_MISSILE),
                    Self::obj(&a[1], REF_ITEM),
                );
                let bits = a.get(3).map_or(1, |v| mv_script::run::to_int(v) as u32);
                Int(self.w.script_damage(
                    t,
                    source,
                    a[2].as_i64() as i32,
                    bits,
                    a.get(4).is_none_or(|x| x.as_i64() == -1),
                ))
            }
            "ShipAverageDamage" => {
                use crate::ai::buy::{Shot, weapon_of};
                let Some(s) = sid.and_then(|id| self.w.ships.get(&id)) else {
                    return Ok(Int(0));
                };
                let (mut lo, mut hi) = (0i64, 0i64);
                for g in s
                    .gear
                    .equipment
                    .iter()
                    .filter(|g| crate::ai::power::weapon_usable(self.w, s, g))
                {
                    let shots = match weapon_of(self.w, g) {
                        Some((Shot::Rocket(_) | Shot::Missile(_), _, _)) => {
                            crate::missiles::salvo_size(self.w, g) as i64
                        }
                        _ => 1,
                    };
                    let count = shots * crate::combat::weapon_attacks(self.w, g);
                    let (min, max) = crate::combat::damage_bounds(self.w, s, g);
                    lo += count * i64::from(min);
                    hi += count * i64::from(max);
                }
                Int(match a.get(1).map(Value::as_i64) {
                    Some(0) => lo,
                    Some(1) => hi,
                    _ => ((lo + hi) as f64 * 0.5).round_ties_even() as i64,
                } as i32)
            }
            _ => unreachable!(),
        })
    }
}

impl crate::World {
    fn stop_moving_item(&mut self, star: u32, id: u32) -> bool {
        let Some(st) = self.stars.get_mut(&star) else {
            return false;
        };
        let Some(i) = st.ai.flying.iter().position(|x| x.id == id) else {
            return false;
        };
        let mut ai = st.ai.flying.remove(i);
        let pending = self
            .ai
            .script_landing
            .get_mut(&star)
            .and_then(|v| v.iter().position(|x| x.id == id).map(|i| v.remove(i)));
        if st.items.iter().any(|x| x.id == id) {
            return true;
        }
        let look = pending.unwrap_or_else(|| crate::look::SpaceItem {
            id,
            kind: ai.kind,
            x: ai.x,
            y: ai.y,
            size: ai.size,
            count: ai.count,
            ..Default::default()
        });
        (ai.x, ai.y) = (look.x, look.y);
        st.ai.items.push(ai);
        st.items.push(look);
        true
    }
}
