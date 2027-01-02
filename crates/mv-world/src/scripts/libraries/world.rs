use super::super::{REF_ITEM, api_more::REF_HOLE, api_more2::REF_CON, script_player};
use super::{Host, REF_MASK, REF_PLANET, REF_SHIP, REF_STAR, Value, World, pure};
use crate::model::Ship;
use crate::newgame_start::RULES_OFF;
use Value::{Dword as D, Empty, Int as I, Str as S};

const RULES: [&str; 39] = [
    "enabled",
    "kling_strength",
    "kling_aggro",
    "kling_spawn",
    "pirate_aggro",
    "coal_aggro",
    "asteroid_mod",
    "sun_damage_mod",
    "extra_inventions",
    "akrin_mod",
    "node_drop_mod",
    "AB_drop_value_mod",
    "drop_value_mod",
    "ag_planets",
    "mi_planets",
    "in_planets",
    "extra_rangers",
    "AB_hitpoints_mod",
    "AB_damage_mod",
    "AI_tolerate_junk",
    "rnd_chaotic",
    "eq_knowledge_restricted",
    "ruins_near_stars",
    "ruins_targetting_full",
    "special_ships_in_game",
    "zero_start_exp",
    "AB_battle_royale",
    "kling_racial_weapons",
    "start_center",
    "max_range_missiles",
    "old_hyper",
    "pirate_nodes",
    "AI_use_shops",
    "ruins_use_shops",
    "duplicate_arts",
    "hull_growth",
    "AB_equip_change",
    "linear_speed_formula",
    "missiles_bonus_not_split",
];

fn adjust(w: &mut World, n: i32, v: i32) -> Result<Value, String> {
    let ai = &mut w.ai;
    if n == -1 {
        let old = ai.iron_will;
        if v != -1 {
            ai.iron_will = v != 0;
        }
        return Ok(I(old.into()));
    }
    if n == -2 {
        let old = w.ai.cheat_modes[5];
        // Запрет — только на остановку: снять поставленную, пока игрок был один, автобот должен.
        if v != -1 && (v == 0 || !w.own_time_stop()) {
            w.ai.stopped_by_autobot = (v != 0).then(|| w.autobot_context());
            w.ai.cheat_modes[5] = u8::from(v != 0);
        }
        return Ok(I(old.into()));
    }
    let Some(key) = RULES.get(n as usize) else {
        return Ok(I(-1));
    };
    let pct = matches!(n,1..=7|10..=12|17|18);
    let old = i32::from(
        ai.rules
            .get(n as usize)
            .copied()
            .unwrap_or(RULES_OFF[n as usize]),
    );
    if v != -1 {
        let max = match n {
            1..=4 => 500,
            8 => 255,
            9 => 100,
            13..=15 => 10,
            16 | 19 => 50,
            35 => 2,
            _ if pct => 200,
            _ => 1,
        };
        if n != 0 && !(if pct { 50 } else { 0 }..=max).contains(&v) {
            return Err(format!(
                "AdvancedAdjustmentSet function error. Wrong value for AA_{key} was received."
            ));
        }
        let b = if pct {
            (0.16 * f64::from(v)).round_ties_even() as u8 - 8
        } else if n == 0 {
            u8::from(v != 0)
        } else {
            v as u8
        };
        if let Some(rest) = RULES_OFF.get(ai.rules.len()..) {
            ai.rules.extend_from_slice(rest);
        }
        ai.rules[n as usize] = b;
        w.recount_ship_types();
        if n == 20 {
            w.script_log.push(format!(
                "AdvancedAdjustmentSet AA_{key}={b}: хранится без действия"
            ));
        }
    }
    Ok(I(if pct {
        (6.25 * f64::from(old)).round_ties_even() as i32 + 50
    } else {
        old
    }))
}

/// `SetRangersCapital(v, режим)`: `v ≥ 0` пишется при любом режиме и становится закрепляемым числом;
/// режим 1 без числа закрепляет последнее переданное, а не было — 0.
fn capital(w: &mut World, v: i32, mode: i32) -> Value {
    let ai = &mut w.ai;
    let old = ai.avg_capital;
    if v >= 0 {
        ai.avg_capital = v;
        ai.pinned_capital = v;
        ai.fixed_capital = ai.fixed_capital.map(|_| v);
    }
    match mode {
        1 => ai.fixed_capital = Some(ai.pinned_capital),
        -1 => ai.fixed_capital = None,
        _ => {}
    }
    if let Some(fixed) = ai.fixed_capital {
        ai.avg_capital = fixed;
    }
    I(if mode == -2 {
        ai.fixed_capital.is_some().into()
    } else {
        old
    })
}

fn player(s: &Ship) -> bool {
    s.human || s.player.is_some()
}
fn in_list(list: &str, s: &str) -> bool {
    list.is_empty() || list.split(',').any(|t| t == s)
}

impl Host<'_> {
    pub(super) fn world_function(&mut self, f: &str, a: &[Value]) -> Result<Value, String> {
        let i = |n: usize| a[n].as_i64() as i32;
        let s = |n: usize| match &a[n] {
            S(t) => t.as_str(),
            _ => "",
        };
        let bad = || format!("{f} Error! Wrong type of object was received!");
        let ship = |n: usize| {
            Self::obj(&a[n], REF_SHIP)
                .filter(|id| self.w.ships.contains_key(id))
                .ok_or_else(bad)
        };
        Ok(match f {
            "AdvancedAdjustmentSet" => adjust(self.w, i(0), i(1))?,
            "SetRangersCapital" => capital(self.w, i(0), i(1)),
            "GetObjectGenerationSeed" => {
                let obj = i(0) as u32;
                let id = obj & !REF_MASK;
                I(match obj & REF_MASK {
                    REF_SHIP => self.w.ships.get(&id).ok_or_else(bad)?.seed as i32,
                    REF_STAR => self.w.stars.get(&id).ok_or_else(bad)?.seed,
                    REF_PLANET => self.w.planets.get(&id).ok_or_else(bad)?.seed,
                    _ if obj == 0 => self.w.ai.seed,
                    _ => return Err(bad()),
                })
            }
            "GetSectorAdjacentToDicea" => D(self
                .w
                .ai
                .constellations
                .iter()
                .find(|c| c.id != 20 && !c.hidden_edges.is_empty())
                .map_or(0, |c| REF_CON | c.id)),
            "IdToHole" => {
                if i(0) < 1 {
                    return Err("IdToHole: id < 1".into());
                }
                D(self
                    .w
                    .holes
                    .get(&(i(0) as u32))
                    .map_or(0, |h| REF_HOLE | h.id))
            }
            "HoleStatus" => {
                let id = Self::obj(&a[0], REF_HOLE).ok_or_else(bad)?;
                let h = self.w.holes.get_mut(&id).ok_or_else(bad)?;
                if i(1) == -1 {
                    I(h.kind)
                } else {
                    h.kind = i(1);
                    I(i(0))
                }
            }
            "ShipPrevStar" => {
                let id = self.w.ships[&ship(0)?].from_star;
                D(if id == 0 { 0 } else { REF_STAR | id })
            }
            "ShipSubrace" => {
                let id = ship(0)?;
                let k = self.w.ships.get_mut(&id).unwrap();
                if k.ship_type != 0 {
                    I(-1)
                } else {
                    let old = k.look.dominator.unwrap_or_default();
                    if i(1) >= 0 {
                        k.look.dominator = Some((old.0, i(1) as u8));
                    }
                    I(old.1.into())
                }
            }
            "SetShipExpByType" => {
                let id = ship(0)?;
                let k = self.w.ships.get_mut(&id).unwrap();
                if player(k) && (1..=4).contains(&i(2)) {
                    k.ai.exp_src[i(2) as usize - 1] = i(1).into();
                } else {
                    k.ai.exp = i(1).into();
                }
                Empty
            }
            "ShipNearbyShips" => self.nearby(ship(0)?, i(1), i(2) != 0, i(3), s(4), s(5))?,
            "GetScriptNoKlingMarksFromStar" => {
                if i(0) == 0 {
                    return Err("Argument is a null".into());
                }
                let id = Self::obj(&a[0], REF_STAR)
                    .filter(|id| self.w.stars.contains_key(id))
                    .ok_or_else(bad)?;
                let mut out = Vec::new();
                for r in &self.w.ai.scripts.scripts {
                    let Some(c) = self.w.script_code.get(&r.file) else {
                        continue;
                    };
                    for binding in r.stars.iter().filter(|b| b.star == id) {
                        if let Some(st) = c.file.stars.iter().find(|st| st.name == binding.name) {
                            let flag = u8::from(st.no_enemies) + 2 * u8::from(st.protect);
                            if flag != 0 {
                                out.push(format!(
                                    "{}.{flag}",
                                    r.file.trim_start_matches("Script.")
                                ));
                            }
                        }
                    }
                }
                S(out.join(","))
            }
            "GetShipScriptName" => S(self.binding_name(ship(0)?, i(1))),
            "ShipJoinToScript" => {
                self.bind_ship(ship(0)?, s(1));
                Empty
            }
            "ShipExchangeToShip" => {
                exchange(self.w, ship(0)?, ship(1)?, i(2));
                Empty
            }
            "HullExtraSettings" => self.hull_extra(&a[0], i(1), i(2))?,
            "GetPlanetOrbitProbe" | "SetPlanetOrbitProbe" | "PlanetItemsHiddency" => {
                let id = Self::obj(&a[0], REF_PLANET)
                    .filter(|id| self.w.planets.contains_key(id))
                    .ok_or_else(bad)?;
                if f == "PlanetItemsHiddency" {
                    find(self.w, id, i(1), s(2), i(3))?
                } else {
                    probe(self.w, id, i(1), i(2) as u32, f == "SetPlanetOrbitProbe")?
                }
            }
            "AdjustRuinsGoodsPricesToStorage" => {
                prices(self.w, a)?;
                Empty
            }
            "GetShipPath" | "SetShipPath" | "ShipVisibility" => {
                self.ship_display(ship(0)?, f, a)?
            }
            _ => pure::pure(f, a)?,
        })
    }

    fn nearby(
        &mut self,
        id: u32,
        n: i32,
        reuse: bool,
        mask: i32,
        types: &str,
        factions: &str,
    ) -> Result<Value, String> {
        let me = &self.w.ships[&id];
        if n < -1 || me.hyper {
            return Ok(D(0));
        }
        if !reuse {
            // Сперва сам корабль, затем прошедшие — в порядке списка звезды; сортируется весь список.
            let mut found = vec![(0, id)];
            let mut here: Vec<&Ship> = self.w.ships.in_star(me.star).collect();
            here.sort_by_key(|k| (k.list_pos, k.id));
            for k in here {
                if k.id == id || k.planet.is_some() || k.docked.is_some() || k.hyper {
                    continue;
                }
                let pass = match mask {
                    -2 => (6..=13).contains(&k.ship_type),
                    -1 => (0..=5).contains(&k.ship_type),
                    0 => true,
                    _ => 1_i32
                        .checked_shl(k.ship_type as u32)
                        .is_some_and(|b| mask & b != 0),
                };
                if !pass {
                    continue;
                }
                if !types.is_empty() {
                    let ty = if k.ai.type_key.is_empty()
                        && k.ship_type == 4
                        && (k.ai.sub_kind == 1 || k.look.hull.is_some_and(|h| h.flagship > 0))
                    {
                        "WarriorBig".to_owned()
                    } else {
                        self.ship_type_now(k.id, self.ship_kind_word(k.id))
                    };
                    if !in_list(types, &ty) {
                        continue;
                    }
                }
                if !factions.is_empty() {
                    let faction = self
                        .w
                        .ai
                        .scripts
                        .scripts
                        .iter()
                        .flat_map(|r| &r.ships)
                        .find(|s| s.ship == k.id)
                        .map(|s| s.text.as_str())
                        .filter(|s| !s.is_empty() && *s != "SubFactionFixedStanding")
                        .unwrap_or("!");
                    if !in_list(factions, faction) {
                        continue;
                    }
                }
                let dist = pure::pure(
                    "DistCoords",
                    &[I(me.x as i32), I(me.y as i32), I(k.x as i32), I(k.y as i32)],
                )?;
                found.push((dist.as_i64(), k.id));
            }
            sort_near(&mut found);
            self.w.ai.nearby_ships = found.into_iter().map(|(_, id)| id).collect();
        }
        let list = &self.w.ai.nearby_ships;
        Ok(D(if n == -1 {
            list.len().saturating_sub(1) as u32
        } else {
            list.get(n as usize).map_or(0, |id| REF_SHIP | id)
        }))
    }

    fn binding_name(&self, id: u32, what: i32) -> String {
        if player(&self.w.ships[&id]) {
            return String::new();
        }
        for r in &self.w.ai.scripts.scripts {
            if let Some(b) = r.ships.iter().find(|s| s.ship == id) {
                let file = r.file.trim_start_matches("Script.");
                let code = self.w.script_code.get(&r.file);
                let group = code
                    .and_then(|c| c.file.groups.get(b.group as usize))
                    .map_or("", |g| g.name.as_str());
                let state = code
                    .and_then(|c| c.file.states.get(b.state as usize))
                    .map_or("", |s| s.name.as_str());
                return match what {
                    1 => group.into(),
                    2 => state.into(),
                    3 => format!("{file}.{group}"),
                    4 => format!("{file}.{group}.{state}"),
                    _ => file.into(),
                };
            }
        }
        String::new()
    }

    fn bind_ship(&mut self, id: u32, name: &str) {
        if player(&self.w.ships[&id]) {
            return;
        }
        let mut parts = name.splitn(3, '.');
        let file = format!("Script.{}", parts.next().unwrap_or_default());
        let group = parts.next().unwrap_or_default();
        let recs = &self.w.ai.scripts.scripts;
        let Some((idx, code)) = recs
            .iter()
            .position(|r| r.file == file)
            .zip(self.w.script_code.get(&file))
        else {
            self.log(format!("ShipJoinToScript: нет скрипта {file}"));
            return;
        };
        let Some(g) = code.file.groups.iter().position(|b| b.name == group) else {
            self.log(format!("ShipJoinToScript: нет группы {name}"));
            return;
        };
        let initial = code.file.groups[g].state;
        let state = if let Some(st) = parts.next() {
            if let Some(s) = code.file.states.iter().position(|b| b.name == st) {
                s as i32
            } else {
                self.w
                    .script_log
                    .push(format!("ShipJoinToScript: нет состояния {name}"));
                initial
            }
        } else {
            initial
        };
        let group = g as i32;
        if recs[idx]
            .ships
            .iter()
            .any(|b| b.ship == id && b.group == group && b.state == state)
        {
            self.log(format!("ShipJoinToScript: корабль {id} уже в {name}"));
            return;
        }
        // Привязка та же самая: числа, своя фракция и признаки уходят только со сменой группы, место в списке — со сменой
        // скрипта. Из другого скрипта «та же группа» — по номеру.
        let mut old = None;
        for (i, rec) in self.w.ai.scripts.scripts.iter_mut().enumerate() {
            while let Some(k) = rec.ships.iter().position(|s| s.ship == id) {
                let was = rec.ships.remove(k);
                old.get_or_insert((i, k, was));
            }
        }
        let (place, was) = match old {
            Some((i, k, was)) => ((i == idx).then_some(k), was),
            None => (None, Default::default()),
        };
        let mut bind = mv_script::state::ScriptShipRec {
            ship: id,
            group,
            ..Default::default()
        };
        if was.ship == id && was.group == group {
            bind = was;
        }
        bind.state = state;
        let ships = &mut self.w.ai.scripts.scripts[idx].ships;
        ships.insert(place.unwrap_or(ships.len()), bind);
        let list = &mut self.w.ai.script_ships;
        let at = list.iter().position(|s| s.ship == id);
        let same = at.is_some_and(|i| list[i].script == file);
        list.retain(|s| s.ship != id);
        let at = at.filter(|_| same).unwrap_or(list.len());
        list.insert(
            at,
            crate::aidata::ScriptShip {
                ship: id,
                script: file,
                group,
                state,
            },
        );
    }

    fn hull_extra(&mut self, v: &Value, n: i32, value: i32) -> Result<Value, String> {
        let err = || format!("HullExtraSettings: неверное значение {value} для {n}");
        if !Self::obj(v, REF_SHIP)
            .and_then(|id| self.w.ships.get(&id))
            .is_some_and(|s| (0..=5).contains(&s.ship_type))
            && Self::obj(v, REF_ITEM).is_none()
        {
            return Err("UtilityFunctions.dll HullExtraSettings Error! Nor 'Ship' or 'Item' object was received!".into());
        }
        let target = if n == 6 && value != 0 && value != -1 {
            Self::obj(&D(value as u32), REF_SHIP)
                .filter(|id| self.w.ships.contains_key(id))
                .ok_or_else(err)?
        } else {
            0
        };
        let hull = if let Some(id) = Self::obj(v, REF_SHIP) {
            self.w.ships.get_mut(&id).and_then(|s| {
                s.gear
                    .equipment
                    .iter_mut()
                    .find(|it| it.kind == crate::speed::HULL)
            })
        } else if let Some(id) = Self::obj(v, REF_ITEM) {
            self.item_mut(id).filter(|it| it.kind == crate::speed::HULL)
        } else {
            None
        };
        let Some(hull) = hull else {
            self.log("HullExtraSettings: нет корпуса".into());
            return Ok(D(0));
        };
        let mut c = hull.capital.unwrap_or_default();
        let old = match n {
            0 => c.energy as u32,
            1 => c.energy_max as u32,
            2 => c.shields.into(),
            3 => c.interceptors.into(),
            4 => c.strategy.into(),
            5 => c.passes.into(),
            6 => {
                if c.target == 0 {
                    0
                } else {
                    REF_SHIP | c.target
                }
            }
            _ => return Ok(D(n as u32)),
        };
        if value != -1 {
            match (n, value) {
                (0, v) => c.energy = v,
                (1, v) => c.energy_max = v,
                (2, 0..=1) => c.shields = value != 0,
                (3, 0..=1) => c.interceptors = value != 0,
                (4, 0..=6) => c.strategy = value as u8,
                (5, 0..=255) => c.passes = value as u8,
                (6, _) => c.target = target,
                _ => return Err(err()),
            }
            hull.capital = Some(c);
        }
        Ok(D(old))
    }

    fn ship_display(&mut self, id: u32, f: &str, a: &[Value]) -> Result<Value, String> {
        let ship = self.w.ships.get_mut(&id).unwrap();
        if f == "ShipVisibility" {
            let mode = a[1].as_i64();
            let value = a[2].as_f64() as f32;
            if !value.is_finite() {
                return Err("ShipVisibility: неверное число".into());
            }
            let (alpha, step) = ship.ai.script_visibility.unwrap_or((
                if ship.look.alpha == 0 {
                    1.
                } else {
                    f32::from(ship.look.alpha) / 255.
                },
                0.,
            ));
            match mode {
                -2 => ship.ai.script_visibility = Some((value, 1e-5)),
                -1 => ship.ai.script_visibility = Some((alpha, value)),
                1 => return Ok(Value::Float(step.into())),
                _ => return Ok(Value::Float(alpha.into())),
            }
            return Ok(Value::Float(0.));
        }
        let start = crate::path::Node {
            x: ship.x,
            y: ship.y,
            h: ship.angle,
        };
        let path = self
            .w
            .ai
            .script_paths
            .get_mut(&id)
            .map_or(&mut [][..], Vec::as_mut_slice);
        if f == "GetShipPath" {
            let p = path.last().unwrap_or(&start);
            return Ok(Value::Float(match &a[1] {
                S(t) if t == "EndCoordX" => p.x,
                S(t) if t == "EndCoordY" => p.y,
                _ => p.h,
            }));
        }
        if let Some((last, prefix)) = path.split_last_mut() {
            let (x, y) = (a[1].as_f64() as f32, a[2].as_f64() as f32);
            let (mut dx, mut dy) = (x - last.x as f32, y - last.y as f32);
            (last.x, last.y) = (x.into(), y.into());
            if !prefix.is_empty() {
                let n = prefix.len() as f32;
                let (sx, sy) = (dx / n, dy / n);
                let mut next = (x, y);
                for (j, node) in prefix.iter_mut().enumerate().rev() {
                    dx -= sx;
                    dy -= sy;
                    if j != 0 {
                        node.x = f64::from(node.x as f32 + dx);
                        node.y = f64::from(node.y as f32 + dy);
                    }
                    let pos = (node.x as f32, node.y as f32);
                    let (u, v) = (next.0 - pos.0, pos.1 - next.1);
                    node.h = if u == 0. {
                        if v < 0. { 180. } else { 0. }
                    } else {
                        f64::from(u.atan2(v).to_degrees())
                    };
                    next = pos;
                }
                last.h = prefix[prefix.len() - 1].h;
            }
        }
        Ok(Empty)
    }
}

/// Сортировка DLL: быстрая с левым опорным; равные расстояния порядка не
/// сохраняют, и корабль на нулевом расстоянии может вытеснить самого с нулевого места.
fn sort_near(list: &mut [(i64, u32)]) {
    let mut rest = list;
    while rest.len() > 1 {
        let hi = rest.len() - 1;
        let p = rest[0].0;
        let (mut i, mut j) = (0, hi + 1);
        loop {
            i += 1;
            while rest[i].0 < p && i != hi {
                i += 1;
            }
            j -= 1;
            while rest[j].0 > p && j != 0 {
                j -= 1;
            }
            if i >= j {
                break;
            }
            rest.swap(i, j);
        }
        rest.swap(0, j);
        let (left, right) = std::mem::take(&mut rest).split_at_mut(j);
        sort_near(left);
        rest = &mut right[1..];
    }
}

/// `ShipExchangeToShip`: обмен в обе стороны, ничего не копируется. Режим 0 — трюм, снаряжение и
/// артефакты, затем как 1; 1 — бонусы, затем как 2; 2 — графика и признак «скриптовый хамелеон».
fn exchange(w: &mut World, left: u32, right: u32, mode: i32) {
    use std::mem::swap;
    if left == right || !(0..=2).contains(&mode) {
        return;
    }
    let mut b = w.ships.remove(&right).unwrap();
    let a = w.ships.get_mut(&left).unwrap();
    if mode == 0 {
        swap(&mut a.gear.equipment, &mut b.gear.equipment);
        swap(&mut a.gear.artifacts, &mut b.gear.artifacts);
        swap(&mut a.look.hull, &mut b.look.hull);
    }
    if mode <= 1 {
        swap(&mut a.gear.bonuses, &mut b.gear.bonuses);
    }
    // Своя графика, спрятанная под подменой, — пара имени графики и признака.
    swap(&mut a.graph, &mut b.graph);
    swap(&mut a.ai.before_script_graph, &mut b.ai.before_script_graph);
    swap(&mut a.look.script_chameleon, &mut b.look.script_chameleon);
    w.ships.insert(right, b);
}

fn find(w: &mut World, id: u32, k: i32, key: &str, v: i32) -> Result<Value, String> {
    let p = w.planets.get_mut(&id).unwrap();
    if p.finds.is_empty() {
        return Ok(I(0));
    }
    let hidden =
        |it: &crate::model::PlanetFind| it.cell > p.surface[2 * usize::from(it.terrain.min(2)) + 1];
    if k < 0 {
        return Ok(I(p.finds.iter().filter(|x| hidden(x)).count() as i32));
    }
    let it = p
        .finds
        .get_mut(k as usize)
        .ok_or("PlanetItemsHiddency: индекс вне списка")?;
    // Любое отрицательное — только прочитать; сетка находок 14×7.
    let set = |old: i32, max: i32| if v < 0 { old } else { v.min(max.max(0)) };
    Ok(I(match key {
        "IsHidden" => hidden(it).into(),
        "TerrainType" => {
            let old = it.terrain.into();
            it.terrain = set(old, 2) as u8;
            old
        }
        "TerrainNeeded" => {
            let old = it.cell;
            it.cell = set(old, p.surface[2 * usize::from(it.terrain.min(2))]);
            old
        }
        "GridPosX" => {
            let old = it.col.into();
            it.col = set(old, 13) as u8;
            old
        }
        "GridPosY" => {
            let old = it.row.into();
            it.row = set(old, 6) as u8;
            old
        }
        _ => return Err(format!("PlanetItemsHiddency: неизвестный ключ {key}")),
    }))
}

fn probe(w: &mut World, pid: u32, orbit: i32, v: u32, set: bool) -> Result<Value, String> {
    let count = w.planets[&pid].orbits;
    if orbit < 0 && !set {
        return Ok(D(count.into()));
    }
    if !(0..i32::from(count)).contains(&orbit) {
        return Ok(if set { Empty } else { D(0) });
    }
    let me = script_player(w).ok_or("нет игрока")?;
    let s = w.ships.get_mut(&me).ok_or("нет корабля игрока")?;
    let index = s.ai.satellites.iter().position(|it| {
        it.satellite
            .as_ref()
            .is_some_and(|t| t.planet == pid && t.place == orbit)
    });
    if let Some(j) = index {
        if set {
            return Err("SetPlanetOrbitProbe: орбита занята".into());
        }
        let id = s.ai.satellites[j].id;
        if v != 0 {
            let mut z = s.ai.satellites.remove(j);
            z.satellite.as_mut().unwrap().planet = 0;
            w.ai.script_items.insert(id, z);
        }
        return Ok(D(REF_ITEM | id));
    }
    if !set {
        return Ok(D(0));
    }
    let id = Host::obj(&D(v), REF_ITEM).ok_or("SetPlanetOrbitProbe: не предмет")?;
    let mut z = if w
        .ai
        .script_items
        .get(&id)
        .is_some_and(|it| it.satellite.is_some())
    {
        w.ai.script_items.remove(&id).unwrap()
    } else if let Some(j) = s
        .gear
        .equipment
        .iter()
        .position(|it| it.id == id && it.satellite.is_some())
    {
        s.gear.equipment.remove(j)
    } else if let Some(j) =
        s.ai.satellites
            .iter()
            .position(|it| it.id == id && it.satellite.is_some())
    {
        s.ai.satellites.remove(j)
    } else {
        return Err("SetPlanetOrbitProbe: нет зонда".into());
    };
    z.installed = false;
    let t = z.satellite.as_mut().unwrap();
    t.planet = pid;
    t.place = orbit;
    s.ai.satellites.push(z);
    Ok(Empty)
}

fn prices(w: &mut World, a: &[Value]) -> Result<(), String> {
    let Some(me) = script_player(w) else {
        return Ok(());
    };
    for g in &w.storage {
        if g.ship != me || g.place_kind == 0 || g.count <= 0 || g.kind >= 8 {
            continue;
        }
        let Some(market) = w
            .ships
            .get_mut(&g.place)
            .filter(|s| s.is_station())
            .and_then(|s| s.market.as_mut())
        else {
            continue;
        };
        let m = pure::pure(
            "PortionInDiapason",
            &[
                I(g.count),
                a[0].clone(),
                a[1].clone(),
                a[2].clone(),
                a[3].clone(),
            ],
        )?
        .as_f64();
        let unit = (f64::from(g.price) / f64::from(g.count)).round_ties_even();
        let price = &mut market[g.kind as usize].sale;
        *price = (*price).min((unit * m) as i32);
    }
    Ok(())
}
