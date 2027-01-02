//! Снаряды и астероиды для обработчиков модов.
use super::events::{REF_ASTEROID, REF_MISSILE};
use super::{Host, REF_STAR, item_kind_name};
use crate::ai::rng::ShipRng;
use mv_script::Value::{self, Dword, Empty, Int, Str};

/// Предел вложенных выстрелов, попаданий и пусков из кода событий.
const NESTED_SHOTS: u8 = 4;

impl Host<'_> {
    pub(super) fn projectile_api(
        &mut self,
        name: &str,
        a: &[Value],
    ) -> Option<Result<Value, String>> {
        match name {
            "FireWeapon" => return Some(self.fire_weapon_call(a)),
            "WeaponHit" => return Some(self.weapon_hit_call(a)),
            "LaunchMissile" => return Some(self.launch_missile_call(a)),
            _ => {}
        }
        let max = match name {
            "MissileMinDamage" | "MissileMaxDamage" | "MissileLive" | "MissileAngle"
            | "MissileSpeed" | "AsteroidMinerals" | "AsteroidGraph" | "StarAsteroids" => 2,
            "MissileStar" | "MissileType" | "MissileWeaponID" | "CustomMissileType"
            | "AsteroidRespawn" => 1,
            _ => return None,
        };
        Some(if (1..=max).contains(&a.len()) {
            self.projectile_call(name, &a[0], a.get(1))
        } else {
            Err(format!("Error.Script {name}"))
        })
    }

    /// Вид и номер цели выстрела; `None` — 0 или не цель.
    fn shot_target(object: &Value) -> Option<(u8, u32)> {
        use super::{REF_ITEM, REF_SHIP};
        use crate::targets::{TARGET_ITEM, TARGET_ROCK, TARGET_SHIP};
        [
            (REF_MISSILE, crate::missiles::TARGET_MISSILE),
            (REF_SHIP, TARGET_SHIP),
            (REF_ITEM, TARGET_ITEM),
            (REF_ASTEROID, TARGET_ROCK),
        ]
        .into_iter()
        .find_map(|(class, kind)| {
            Self::obj(object, class)
                .filter(|&id| id != 0)
                .map(|id| (kind, id))
        })
    }

    /// Корабль и орудие вызова `WeaponHit` и `LaunchMissile`: нет корабля или предмет — не орудие — ошибка.
    fn shooter_and_gun(
        &mut self,
        name: &str,
        from: &Value,
        gun: &Value,
    ) -> Result<(u32, crate::GearItem), String> {
        let bad = || format!("Error.Script {name}");
        let ship = Self::obj(from, super::REF_SHIP)
            .filter(|id| self.w.ships.contains_key(id))
            .ok_or_else(bad)?;
        let id = Self::obj(gun, super::REF_ITEM).ok_or_else(bad)?;
        let gun = self.item_mut(id).ok_or_else(bad)?.clone();
        if crate::ai::buy::weapon_of(self.w, &gun).is_none() {
            return Err(bad());
        }
        Ok((ship, gun))
    }

    /// `WeaponHit(стрелок, цель, орудие[, дальность])`: одно попадание без выстрела. Без дальности или при −1 —
    /// прямое, иначе побочное.
    fn weapon_hit_call(&mut self, a: &[Value]) -> Result<Value, String> {
        if a.len() < 3 {
            return Err("Error.Script WeaponHit".into());
        }
        let (ship, gun) = self.shooter_and_gun("WeaponHit", &a[0], &a[2])?;
        let Some(target) = Self::shot_target(&a[1]) else {
            return Ok(Empty);
        };
        if self.w.fire_depth >= NESTED_SHOTS {
            self.log(format!(
                "WeaponHit: достигнут предел вложенных выстрелов {NESTED_SHOTS}"
            ));
            return Ok(Int(0));
        }
        let direct = a.get(3).is_none_or(|x| x.as_i64() == -1);
        self.w.fire_depth += 1;
        let r = self.w.weapon_hit(ship, target, gun, direct);
        self.w.fire_depth -= 1;
        Ok(r.map_or(Empty, Int))
    }

    /// `LaunchMissile(корабль, цель, орудие[, номер выстрела])`: один снаряд от корабля, без проверок и расхода
    /// боезапаса. Итог — снаряд.
    fn launch_missile_call(&mut self, a: &[Value]) -> Result<Value, String> {
        if a.len() < 3 {
            return Err("Error.Script LaunchMissile".into());
        }
        let (ship, gun) = self.shooter_and_gun("LaunchMissile", &a[0], &a[2])?;
        let target = Self::shot_target(&a[1]).unwrap_or_default();
        if self.w.fire_depth >= NESTED_SHOTS {
            self.log(format!(
                "LaunchMissile: достигнут предел вложенных выстрелов {NESTED_SHOTS}"
            ));
            return Ok(Dword(0));
        }
        let shot = a.get(3).map_or(0, |x| x.as_i64().clamp(0, 255) as usize);
        self.w.fire_depth += 1;
        let id = self.w.launch_missile(ship, target, &gun, shot);
        self.w.fire_depth -= 1;
        Ok(Dword(id.map_or(0, |id| REF_MISSILE | id)))
    }

    fn fire_weapon_call(&mut self, a: &[Value]) -> Result<Value, String> {
        use super::{REF_ITEM, REF_SHIP};
        use crate::targets::TARGET_ITEM;
        let bad = || "Error.Script FireWeapon".to_string();
        let [from, object, weapon] = a else {
            return Err(bad());
        };
        let ship = Self::obj(from, REF_SHIP)
            .filter(|&id| id != 0 && self.w.ships.contains_key(&id))
            .ok_or_else(bad)?;
        let Some(target) = Self::shot_target(object) else {
            return Ok(Empty);
        };
        let gun = if matches!(weapon, Empty | Int(0) | Dword(0)) {
            if target.0 != TARGET_ITEM {
                return Err(bad());
            }
            crate::GearItem::default()
        } else {
            let id = Self::obj(weapon, REF_ITEM).ok_or_else(bad)?;
            let gun = self.item_mut(id).ok_or_else(bad)?.clone();
            if crate::ai::buy::weapon_of(self.w, &gun).is_none() {
                return Err(bad());
            }
            gun
        };
        // Предмет — только лежащий в звезде стрелка, иначе ошибка кода и сам он цел.
        let star = self.w.ships[&ship].star;
        if target.0 == TARGET_ITEM
            && (self.w.item_gone_in_battle(star, target.1)
                || !(self.w.stars.get(&star))
                    .is_some_and(|z| z.items.iter().any(|i| i.id == target.1)))
        {
            return Err(bad());
        }
        if self.w.fire_depth >= NESTED_SHOTS {
            self.log(format!(
                "FireWeapon: достигнут предел вложенных выстрелов {NESTED_SHOTS}"
            ));
            return Ok(Empty);
        }
        self.w.fire_depth += 1;
        self.w.fire_weapon(ship, target, gun);
        self.w.fire_depth -= 1;
        Ok(Empty)
    }

    fn projectile_call(
        &mut self,
        name: &str,
        obj: &Value,
        set: Option<&Value>,
    ) -> Result<Value, String> {
        let bad = || format!("Error.Script {name}");
        let zero = matches!(obj, Dword(0) | Int(0) | Empty);
        if name == "StarAsteroids" {
            if zero {
                return Ok(Empty);
            }
            let sid = Self::obj(obj, REF_STAR).ok_or_else(bad)?;
            let list = &self.w.stars.get(&sid).ok_or_else(bad)?.asteroids;
            return Ok(match set {
                None => Int(list.len() as i32),
                Some(i) => Dword(
                    list.get(i.as_i64() as usize)
                        .map_or(0, |a| REF_ASTEROID | a.id),
                ),
            });
        }
        if name.starts_with("Asteroid") {
            if zero && name == "AsteroidRespawn" {
                return Ok(Empty);
            }
            let id = Self::obj(obj, REF_ASTEROID).ok_or_else(bad)?;
            let (&sid, i) = self
                .w
                .stars
                .iter()
                .find_map(|(s, st)| st.asteroids.iter().position(|a| a.id == id).map(|i| (s, i)))
                .ok_or_else(bad)?;
            if name == "AsteroidRespawn" {
                let d = self.w.kept_diameter(&self.w.stars[&sid]);
                let st = self.w.stars.get_mut(&sid).unwrap();
                let mut rng = ShipRng(st.rng);
                st.asteroids[i].respawn_with(&self.w.rules.balance.debris, &mut rng, d);
                st.rng = rng.0;
                return Ok(Empty);
            }
            let a = &mut self.w.stars.get_mut(&sid).unwrap().asteroids[i];
            if name == "AsteroidGraph" {
                // Графика в мире хранится полным ключом вместе с классом.
                return Ok(Str(match set {
                    Some(Str(key)) => std::mem::replace(&mut a.graph, key.clone()),
                    Some(_) => return Err(bad()),
                    None => a.graph.clone(),
                }));
            }
            return Ok(integer(&mut a.minerals, set));
        }
        let id = Self::obj(obj, REF_MISSILE).ok_or_else(bad)?;
        let (&sid, m) = self
            .w
            .stars
            .iter_mut()
            .find_map(|(s, st)| st.missiles.iter_mut().find(|m| m.id == id).map(|m| (s, m)))
            .ok_or_else(bad)?;
        Ok(match name {
            "MissileMinDamage" => integer(&mut m.damage.0, set),
            "MissileMaxDamage" => integer(&mut m.damage.1, set),
            "MissileLive" => integer(&mut m.ticks, set),
            "MissileAngle" | "MissileSpeed" => {
                let field = if name == "MissileAngle" {
                    &mut m.heading
                } else {
                    &mut m.speed
                };
                let old = field.round_ties_even() as i32;
                if let Some(v) = set {
                    *field = v.as_i64() as i32 as f32;
                }
                Int(old)
            }
            "MissileStar" => Dword(REF_STAR | sid),
            "MissileType" => Int(if m.name.is_empty() {
                m.kind
            } else {
                crate::custom_weapons::KIND
            }
            .into()),
            "MissileWeaponID" => Dword(m.weapon),
            "CustomMissileType" => Str(if m.name.is_empty() {
                item_kind_name(m.kind).unwrap_or_default()
            } else {
                m.name.clone()
            }),
            _ => unreachable!(),
        })
    }
}

fn integer(x: &mut i32, set: Option<&Value>) -> Value {
    let old = *x;
    if let Some(v) = set {
        *x = v.as_i64() as i32;
    }
    Int(old)
}
