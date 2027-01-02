//! Вызовы модов SRU.
use super::events::{REF_ASTEROID, REF_MISSILE};
use super::{Host, REF_ITEM, REF_MASK, REF_PLANET, REF_SHIP, REF_STAR, script_player};
use crate::ai::view::View;
use mv_script::Value::{self, Dword, Empty, Float, Int, Str};

fn byte(x: &mut u8, v: Option<&Value>) -> Value {
    let old = *x;
    if let Some(v) = v {
        *x = v.as_i64() as u8;
    }
    Int(old.into())
}

impl Host<'_> {
    pub(super) fn mod_api(&mut self, name: &str, a: &[Value]) -> Option<Result<Value, String>> {
        let (min, max) = match name {
            "FilmFlags" => (1, 3),
            "ShowEffect" => (3, 11),
            "CustomArtTextData" => (2, 3),
            "DropItem" => (2, 4),
            "ResourceExist"
            | "ItemFragility"
            | "SeriesNumInCfg"
            | "StarHostileFaction"
            | "ShipArmor"
            | "ShipHookPower"
            | "ShipHookRange"
            | "ShipScanerPower"
            | "RangerPlaceInRating" => (1, 1),
            "PlanetCustomFaction"
            | "ShipCustomFaction"
            | "RangerExcludedFromRating"
            | "ShipTechLevelKnowledge"
            | "PlanetGov"
            | "PlanetExtraFlags"
            | "PlanetCurInventionPoints"
            | "StarMissiles"
            | "MissileTarget"
            | "MissileOwner"
            | "CountReward"
            | "PlayerDominatorStatistic" => (1, 2),
            "CountRewardByNom" | "StarAngle" | "GoodsCost" | "BonusValue" | "FilmSound" => (2, 2),
            _ => return None,
        };
        if !(min..=max).contains(&a.len()) {
            let prefix = if matches!(name, "DropItem" | "CountReward") {
                "SF_"
            } else {
                ""
            };
            return Some(Err(format!("Error.Script {prefix}{name}")));
        }
        Some(self.mod_call(name, a))
    }

    fn effect_point(&self, v: &Value) -> Option<(u32, f32, f32)> {
        let Dword(raw) = v else { return None };
        let id = raw & !REF_MASK;
        if let Some((_, x, y, _)) = self.position(v) {
            return Some((id, x as f32, y as f32));
        }
        match raw & REF_MASK {
            super::api_more::REF_HOLE => {
                let h = self.w.holes.get(&id)?;
                let second = script_player(self.w)
                    .and_then(|p| self.w.ships.get(&p))
                    .is_some_and(|s| s.star == h.star2);
                let (x, y) = if second { (h.x2, h.y2) } else { (h.x1, h.y1) };
                Some((id, x as f32, y as f32))
            }
            REF_ASTEROID => self
                .w
                .stars
                .values()
                .flat_map(|s| &s.asteroids)
                .find(|r| r.id == id)
                .map(|r| (id, r.px, r.py)),
            REF_MISSILE => self
                .w
                .stars
                .values()
                .flat_map(|s| &s.missiles)
                .find(|r| r.id == id)
                .map(|r| (id, r.x, r.y)),
            REF_ITEM | super::tutorial::REF_SITEM => {
                let id =
                    Self::obj(v, REF_ITEM).or_else(|| self.script_item_id(Some(v)).map(|x| x.1))?;
                self.w
                    .stars
                    .values()
                    .flat_map(|s| &s.items)
                    .find(|r| r.id == id)
                    .map(|r| (id, r.x as f32, r.y as f32))
            }
            _ => None,
        }
    }

    /// Рейнджер (с игроком партии) — как у `RangerStatus`.
    fn ranger(&self, id: u32) -> bool {
        self.w.ships.get(&id).is_some_and(|s| {
            s.look.label == crate::ai::view::LABEL_RANGER || self.w.is_player_ship(s)
        })
    }

    /// Звезда игрока сейчас пишет плёнку суток: она и кадр. Код дня идёт после неё — `None`; после
    /// последнего шага — следующий кадр.
    pub(super) fn player_film(&self) -> Option<(u32, u16)> {
        let (star, frame) = self.w.film_step?;
        if frame == mv_film::TAIL_START || self.w.filming == Some((star, false)) {
            return None;
        }
        let frame = if frame == mv_film::FRAMES - 1 {
            mv_film::FRAMES
        } else {
            frame
        };
        self.w
            .ships
            .get(&script_player(self.w)?)
            .filter(|s| s.star == star)
            .map(|_| (star, frame))
    }

    /// Объект звука плёнки — номер и точка: только стоящий на сцене звезды `star`. У ноля, севшего или ушедшего корабля и
    /// предмета не в космосе объекта плёнки нет — звук молчит.
    fn staged(&self, v: &Value, star: u32) -> Option<(u32, f32, f32)> {
        let Dword(raw) = v else { return None };
        let at = self.effect_point(v)?;
        let st = self.w.stars.get(&star)?;
        let here = match raw & REF_MASK {
            REF_SHIP => {
                (self.w.ships.get(&at.0))
                    .is_some_and(|s| s.star == star && crate::targets::in_space(s))
                    && !self.w.off_stage(star, at.0)
            }
            REF_PLANET => st.planets.contains(&at.0),
            REF_STAR => at.0 == star,
            REF_ASTEROID => st.asteroids.iter().any(|x| x.id == at.0),
            REF_MISSILE => st.missiles.iter().any(|x| x.id == at.0),
            REF_ITEM | super::tutorial::REF_SITEM => st.items.iter().any(|x| x.id == at.0),
            _ => true,
        };
        here.then_some(at)
    }

    fn mod_call(&mut self, name: &str, a: &[Value]) -> Result<Value, String> {
        let first = &a[0];
        let next = a.get(1);
        let bad = || format!("Error.Script {name}");
        let ship = Self::obj(first, REF_SHIP);
        let star = Self::obj(first, REF_STAR).and_then(|id| self.w.stars.get(&id));
        Ok(match name {
            // Корпус — среднее трёх классов урона, прочее — величина износа, у товара и без предмета — 1.
            "ItemFragility" => {
                let item = self.item_of3(Some(first)).and_then(|id| self.item_mut(id));
                Float(match item.map(|it| it.clone()) {
                    Some(it) if it.kind == crate::speed::HULL => {
                        let class = |c| crate::ai::power::hull_susceptibility(self.w, &it, c);
                        (class(0) + class(1) + class(2)) / 3.0
                    }
                    Some(it) if it.kind > 7 => self.w.item_fragility(&it),
                    _ => 1.0,
                })
            }
            "SeriesNumInCfg" => match first.as_i64() {
                -1 => Str(String::new()),
                n => Str((usize::try_from(n).ok())
                    .and_then(|n| self.w.rules.shop.hull_series.get(n))
                    .map(|s| s.lang_key())
                    .ok_or("Error.Script SeriesNumInCfg - number out of range")?),
            },
            "StarHostileFaction" => {
                let id = Self::route_star(first).ok_or_else(bad)?;
                Str(self
                    .w
                    .stars
                    .get(&id)
                    .ok_or_else(bad)?
                    .ai
                    .faction_name
                    .clone())
            }
            "ResourceExist" => {
                let Str(key) = first else { return Err(bad()) };
                Int(self
                    .w
                    .resource_keys
                    .contains(&key.replace(['/', '\\'], "."))
                    .into())
            }
            "PlanetCustomFaction" => {
                let Some(p) =
                    Self::obj(first, REF_PLANET).and_then(|id| self.w.planets.get_mut(&id))
                else {
                    return Ok(Str(String::new()));
                };
                let old = p.ai.faction_name.clone();
                if let Some(Str(name)) = next {
                    p.ai.faction = !name.is_empty();
                    p.ai.faction_name.clone_from(name);
                }
                Str(old)
            }
            "ShipCustomFaction" => {
                let player = (ship.and_then(|id| self.w.ships.get(&id)))
                    .is_some_and(|s| self.w.is_player_ship(s));
                if player {
                    return match next {
                        None => Ok(Str(String::new())),
                        Some(_) => Err(format!("{} Player", bad())),
                    };
                }
                let entry = self
                    .w
                    .ai
                    .scripts
                    .scripts
                    .iter_mut()
                    .flat_map(|s| &mut s.ships)
                    .find(|s| Some(s.ship) == ship);
                let Some(entry) = entry else {
                    return match next {
                        None => Ok(Str(String::new())),
                        Some(_) => Err(format!("{} non-script ship", bad())),
                    };
                };
                let old = entry.text.clone();
                if let Some(value) = next {
                    entry.text = super::uicode::txt(Some(value));
                    if let Some(id) = ship
                        && let Some(v) = self.w.ships.get(&id).and_then(|s| self.w.standing_of(s))
                        && let Some(s) = self.w.ships.get_mut(&id)
                    {
                        s.ai.standing = v;
                    }
                }
                Str(old)
            }
            "ShipTechLevelKnowledge" => {
                let Some(s) = ship.and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Ok(Int(0));
                };
                byte(&mut s.gear.tech_knowledge, next)
            }
            // Флаг «вне рейтинга»: поставленный снимает рейнджера с мест выдающихся; места и
            // средние меняются со следующего пересчёта.
            "RangerExcludedFromRating" => {
                let id = ship
                    .filter(|&id| self.ranger(id))
                    .ok_or_else(|| format!("{} 2", bad()))?;
                let s = self
                    .w
                    .ships
                    .get_mut(&id)
                    .ok_or_else(|| format!("{} 2", bad()))?;
                let old = s.ai.unrated;
                if let Some(v) = next {
                    s.ai.unrated = mv_script::run::to_int(v) != 0;
                    if s.ai.unrated {
                        for place in self.w.ai.outstanding.iter_mut().filter(|p| **p == id) {
                            *place = 0;
                        }
                    }
                }
                Int(old.into())
            }
            // Место (с 1) среди всех рейнджеров, с исключёнными, — из последнего пересчёта.
            "RangerPlaceInRating" => {
                let id = ship
                    .filter(|&id| self.ranger(id))
                    .ok_or_else(|| format!("{} 2", bad()))?;
                Int(self.w.last_rating(id).0 as i32)
            }
            // Особые запреты планеты: 1 — «не порождать корабли», 2 — «без случайных событий»; в байте флагов сейва
            // это биты 2 и 3, режим магазина (биты 0–1) не трогается.
            "PlanetExtraFlags" => {
                let p = Self::obj(first, REF_PLANET)
                    .and_then(|id| self.w.planets.get_mut(&id))
                    .ok_or_else(bad)?;
                let old = p.ai.flags >> 2 & 3;
                if let Some(v) = next {
                    p.ai.flags = p.ai.flags & !0b1100 | (mv_script::run::to_int(v) as u8 & 3) << 2;
                }
                Int(old.into())
            }
            "PlanetGov" | "PlanetCurInventionPoints" => {
                let Some(p) =
                    Self::obj(first, REF_PLANET).and_then(|id| self.w.planets.get_mut(&id))
                else {
                    return Ok(Int(0));
                };
                match name {
                    "PlanetGov" => byte(&mut p.econ.government, next),
                    _ => {
                        let old = p.econ.invention_points;
                        if let Some(v) = next
                            && let Some(n) = super::finite_single(v)
                        {
                            p.econ.invention_points = n;
                        }
                        Float(old.into())
                    }
                }
            }
            "ShipArmor" | "ShipHookPower" | "ShipHookRange" | "ShipScanerPower" | "GoodsCost"
            | "CountReward" | "CountRewardByNom" => {
                let Some(s) = ship.and_then(|id| self.w.ships.get(&id)) else {
                    return Ok(Int(0));
                };
                Int(match name {
                    "CountReward" => {
                        let Some(kind) = next else {
                            return Ok(Str(s
                                .ai
                                .rewards
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join(",")));
                        };
                        let mut count = 0;
                        for n in &s.ai.rewards {
                            let key = self
                                .w
                                .lines_opt(&format!("Reward.{n}.Type"))
                                .unwrap_or_default();
                            let ty = super::api387_ship::REWARD_KINDS
                                .iter()
                                .position(|&x| x == key)
                                .ok_or("Error in SysToReward")?;
                            count += i32::from(ty as i64 == kind.as_i64());
                        }
                        count
                    }
                    "ShipArmor" => crate::ai::power::armor_of(self.w, s) as i32,
                    "ShipHookRange" => View::new(self.w).hook_range(s).unwrap_or_default(),
                    "ShipHookPower" => crate::ai::items::hook_power(&View::new(self.w), s),
                    "ShipScanerPower" => self.w.scan_power(s).unwrap_or_default() as i32,
                    "GoodsCost" => s.ai.cargo.get(a[1].as_i64() as usize).ok_or_else(bad)?.cost,
                    _ => {
                        s.ai.rewards
                            .iter()
                            .filter(|&&r| next.is_none_or(|n| n.as_i64() == i64::from(r)))
                            .count() as i32
                    }
                })
            }
            "PlayerDominatorStatistic" => {
                let Some(s) = script_player(self.w).and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Ok(Int(0));
                };
                let x =
                    s.ai.dom_wins
                        .get_mut(first.as_i64() as usize)
                        .ok_or_else(bad)?;
                let old = *x;
                if let Some(v) = next {
                    *x = v.as_i64() as i32;
                }
                Int(old)
            }
            "BonusValue" => {
                // Номер шаблона — с 0, в таблице бонусов — с 1.
                let n = first.as_i64();
                if usize::try_from(n).map_or(true, |n| n >= self.w.rules.shop.modules.len()) {
                    return Err(format!("{} - number out of range", bad()));
                }
                let id = n as i32 + 1;
                let key = match &a[1] {
                    Str(k) => k.as_str(),
                    v => *super::api_more3::BONUS_KEYS
                        .get(v.as_i64() as usize)
                        .ok_or_else(bad)?,
                };
                Int(self
                    .w
                    .micro
                    .iter()
                    .find(|m| m.index == id)
                    .and_then(|m| m.bon.get(key))
                    .copied()
                    .unwrap_or(0))
            }
            "StarAngle" => {
                let p = star.ok_or_else(bad)?;
                let q = Self::obj(&a[1], REF_STAR)
                    .and_then(|id| self.w.stars.get(&id))
                    .ok_or_else(bad)?;
                Float(crate::missile::bearing((p.x, p.y), (q.x, q.y)))
            }
            "StarMissiles" => {
                let list = &star.ok_or_else(bad)?.missiles;
                match next {
                    None => Int(list.len() as i32),
                    Some(n) => Dword(
                        list.get(n.as_i64() as usize)
                            .map_or(0, |m| REF_MISSILE | m.id),
                    ),
                }
            }
            "MissileOwner" | "MissileTarget" => {
                let id = Self::obj(first, REF_MISSILE).ok_or_else(bad)?;
                let Some(m) = self
                    .w
                    .stars
                    .values_mut()
                    .flat_map(|st| &mut st.missiles)
                    .find(|m| m.id == id)
                else {
                    return Ok(Dword(0));
                };
                if name == "MissileOwner" {
                    let old = m.owner;
                    if let Some(v) = next {
                        m.owner = Self::obj(v, REF_SHIP).unwrap_or(0);
                    }
                    Dword(if old == 0 { 0 } else { REF_SHIP | old })
                } else {
                    let (kind, old) = if m.target.1 == 0 {
                        m.prev_target
                    } else {
                        m.target
                    };
                    let tags = [0, REF_SHIP, REF_ITEM, REF_ASTEROID, REF_MISSILE];
                    if let Some(v) = next {
                        let raw = v.as_i64() as u32;
                        let k = tags
                            .iter()
                            .position(|&tag| tag == raw & REF_MASK)
                            .ok_or_else(bad)?;
                        m.target = if k == 0 {
                            (0, 0)
                        } else {
                            (k as u8, raw & !REF_MASK)
                        };
                    }
                    Dword(
                        tags.get(kind as usize)
                            .filter(|&&tag| tag != 0 && old != 0)
                            .map_or(0, |&tag| tag | old),
                    )
                }
            }
            "FilmFlags" => {
                let (star, k, write) =
                    if first.as_i64() <= 3 && !matches!(first,Dword(d) if d&REF_MASK==REF_STAR) {
                        (
                            script_player(self.w)
                                .and_then(|id| self.w.ships.get(&id))
                                .map(|s| s.star),
                            first,
                            next,
                        )
                    } else {
                        (Self::obj(first, REF_STAR), next.ok_or_else(bad)?, a.get(2))
                    };
                let z = star
                    .filter(|z| self.w.stars.contains_key(z))
                    .ok_or_else(bad)?;
                match k.as_i64() {
                    // Сутки звезды игрока без записи (стоянка, гипер) — 0.
                    0 => Int(i32::from(
                        self.w.film_step.is_some_and(|(id, _)| id == z)
                            && self.w.filming != Some((z, false)),
                    )),
                    i @ 1..=3 => {
                        let k = i as usize - 1;
                        let prev = (self.w.script_film_flags.get(&z)).is_some_and(|f| f[k]);
                        if let Some(v) = write {
                            // «Бой с игроком» — всем игрокам этой звезды.
                            if k == 0 {
                                self.w.mark_fought(z, v.truthy());
                            } else {
                                self.w.script_film_flags.entry(z).or_default()[k] = v.truthy();
                            }
                        }
                        Int(prev.into())
                    }
                    _ => return Err(bad()),
                }
            }
            "ShowEffect" => {
                let Str(key) = first else { return Err(bad()) };
                let target = self.effect_point(&a[2]);
                let from = a
                    .get(3)
                    .and_then(|v| self.effect_point(v))
                    .map(|(_, x, y)| (x, y));
                let Some((x, y)) = target.map(|(_, x, y)| (x, y)).or(from) else {
                    return Ok(Empty);
                };
                let shot = mv_film::ScriptShot {
                    kind: a[1].as_i64() as i32,
                    target: Self::obj(&a[2], REF_SHIP),
                    from,
                    damage: Self::arg_i(a, 4) as i32,
                    death: Self::arg_i(a, 5) as i32,
                    sound: a.get(6).is_none_or(Value::truthy),
                    rgb: (a.len() >= 10).then(|| [7, 8, 9].map(|i| a[i].as_i64() as u8)),
                    variant: a.get(10).map_or(-1, |v| v.as_i64() as i32),
                };
                let mut fx = mv_film::ScriptFx {
                    name: key.clone(),
                    x,
                    y,
                    scale: 100,
                    shot: Some(shot),
                    ..Default::default()
                };
                if let Some((star, frame)) = self.player_film() {
                    fx.frame = frame;
                    self.w.film_fx.push((star, fx))
                } else if target.is_some() {
                    self.ui_event(crate::modal::ScriptUi::Shot(fx))
                }
                Empty
            }
            "CustomArtTextData" => {
                // Номер проверяется только у артефакта мода: у прочих предметов — пустая строка при любом.
                let Some(it) = Self::obj(first, REF_ITEM)
                    .and_then(|id| self.item_mut(id))
                    .filter(|it| matches!(it.kind, 8 | 9))
                else {
                    return Ok(Str(String::new()));
                };
                let i = usize::try_from(a[1].as_i64())
                    .ok()
                    .filter(|n| (1..=3).contains(n))
                    .ok_or_else(bad)?
                    - 1;
                let old = it.art_text[i].clone();
                if let Some(Str(v)) = a.get(2) {
                    it.art_text[i].clone_from(v);
                }
                Str(old)
            }
            "DropItem" => {
                let err = || "Error.Script SF_DropItem - item not found".to_owned();
                let sid = ship.ok_or_else(err)?;
                let s = self.w.ships.get(&sid).ok_or_else(err)?;
                let by_id = Self::obj(&a[1], REF_ITEM);
                let find = |it: &&crate::model::GearItem| match by_id {
                    Some(id) => it.id == id,
                    None => {
                        it.kind == a[1].as_i64() as u8
                            && i64::from(it.installed) == Self::arg_i(a, 2)
                    }
                };
                let own = s.gear.equipment.iter().chain(&s.gear.artifacts).find(find);
                let own = own.map(|it| it.id);
                let (player, held) = (self.w.is_player_ship(s) || s.human, s.ai.no_drop);
                // Предмета по ссылке у корабля нет: корабль игрока выкладывает и его.
                let id = own.or(by_id).filter(|i| *i != 0).ok_or_else(err)?;
                let hull = match self.item_mut(id) {
                    Some(it) => it.kind == crate::speed::HULL,
                    None => return Err(err()),
                };
                // Привязка — до выброса и при любом его исходе: прежний предмет записи и прежняя запись предмета
                // отвязываются.
                let binding = self.script_item_id(a.get(if by_id.is_some() { 2 } else { 3 }));
                if let Some((k, old)) = binding {
                    if old != 0 {
                        self.unlink_any(old)
                    }
                    self.unlink_any(id);
                    let recs = &mut self.w.ai.scripts.scripts;
                    if let Some(r) = recs.get_mut(self.script).and_then(|r| r.items.get_mut(k)) {
                        r.id = id;
                    }
                }
                if own.is_some() {
                    self.w.script_drop(sid, id);
                } else if player {
                    let item = self.take_anywhere(id).ok_or_else(err)?;
                    self.w.script_drop_foreign(sid, item);
                } else {
                    // Запрет выброса предмета к этому времени уже снят.
                    if let Some(it) = self.item_mut(id) {
                        it.no_drop = false;
                    }
                    if !(held || hull) {
                        return Err(err());
                    }
                }
                Empty
            }
            "FilmSound" => {
                let Str(key) = first else { return Err(bad()) };
                // До шагов суток (`OnStep` 0) объектов в плёнке ещё нет — звука тоже.
                let film = (self.player_film()).filter(|f| f.1 > 0 || self.w.fire_frame.is_some());
                if let Some((star, frame)) = film
                    && let Some((id, x, y)) = self.staged(&a[1], star)
                {
                    self.w.film_fx.push((
                        star,
                        mv_film::ScriptFx {
                            frame,
                            name: key.clone(),
                            sound: Some(id),
                            x,
                            y,
                            ..Default::default()
                        },
                    ));
                }
                Empty
            }
            _ => unreachable!(),
        })
    }
}
