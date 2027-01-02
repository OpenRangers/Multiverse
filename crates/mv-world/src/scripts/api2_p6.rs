use super::api_more2::REF_CON;
use super::{Host, REF_ITEM, REF_MASK, REF_SHIP, REF_STAR, script_player};
use crate::ai::view::View;
use crate::model::*;
use mv_script::Value;

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::Str(s)) => s.clone(),
        Some(Value::Int(x)) => x.to_string(),
        Some(Value::Dword(x)) => x.to_string(),
        Some(Value::Float(x)) => mv_script::value::float_text(*x),
        _ => String::new(),
    }
}

/// Свойства дрона `TranclucatorData` по номеру.
const DRONE_PROPS: [&str; 16] = [
    "Proprietor",
    "ArtSize",
    "ArtSysName",
    "Docking",
    "SeekItems",
    "AutoArrange",
    "LandStorage",
    "LandPermitPlanets",
    "LandPermitRuins",
    "SeekPermitNone",
    "SeekPermitArtefact",
    "SeekPermitMicromodule",
    "SeekPermitEquipment",
    "SeekPermitUseless",
    "SeekPermitGoods",
    "SeekPermitNode",
];

impl Host<'_> {
    pub(super) fn api2_p6(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        let ship = |a: &[Value], i: usize| a.get(i).and_then(|v| Self::obj(v, REF_SHIP));
        Some(match name {
            "ShipRadarRange" => {
                let [s] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 1 аргумент")));
                };
                let r = Self::obj(s, REF_SHIP)
                    .and_then(|id| self.w.ships.get(&id))
                    .map_or(0.0, |s| self.w.radar_dist(s));
                Ok(Value::Int(r.round_ties_even() as i32))
            }
            "ShipSlots" => {
                let kind = a.get(1).map_or(0, Value::as_i64);
                let Some(s) = ship(a, 0).and_then(|id| self.w.ships.get(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                // Места корабля, а не корпуса: с бонусами самого корабля и артефактами.
                let c = self.w.slot_counts(s);
                Ok(Value::Int(match kind {
                    1 => i32::from(c.weapons),
                    2 => i32::from(c.artifacts),
                    3..=7 => i32::from(c.gear[kind as usize - 1]),
                    8 => i32::from(crate::shopdata::forsage_slot(self.w, s)),
                    _ => 0,
                }))
            }
            "ShipStanding" => {
                let Some(s) = ship(a, 0).and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = s.ai.standing;
                if let Some(v) = a.get(1) {
                    s.ai.standing = v.as_i64() as u8;
                }
                Ok(Value::Int(i32::from(old)))
            }
            "ShipStrengthInAverageRanger" | "ShipStrengthInBestRanger" => {
                let [s] = a else {
                    return Some(Err("Error.Script ShipStrength".into()));
                };
                let Some(s) = Self::obj(s, REF_SHIP).and_then(|id| self.w.ships.get(&id)) else {
                    return Some(Ok(Value::Float(0.0)));
                };
                let v = View::new(self.w);
                let f = if name == "ShipStrengthInBestRanger" {
                    crate::ai::progress::strength_share(&v, s)
                } else {
                    crate::ai::power::strength(&v, s) / self.w.ai.avg_strength.max(1e-9)
                };
                Ok(Value::Float(f))
            }
            "ChanceToWin" => {
                let (Some(x), Some(t)) = (
                    ship(a, 0).and_then(|id| self.w.ships.get(&id)),
                    ship(a, 1).and_then(|id| self.w.ships.get(&id)),
                ) else {
                    return Some(Ok(Value::Int(0)));
                };
                let c = crate::ai::power::chance(&View::new(self.w), x, t);
                if a.get(2).is_some_and(|v| v.as_i64() != 0) {
                    return Some(Ok(Value::Float(c)));
                }
                let p = if c >= 1.0 {
                    crate::speed::lerp_clamped(c, 1.0, 50.0, 4.0, 100.0)
                } else {
                    crate::speed::lerp_clamped(c, 0.0, 0.0, 1.0, 50.0)
                };
                Ok(Value::Int(p.round_ties_even() as i32))
            }
            "ShipNextRankPoints" => {
                let Some(s) = ship(a, 0)
                    .and_then(|id| self.w.ships.get(&id))
                    .filter(|s| crate::death::ordinary(s) && !s.is_station())
                else {
                    return Some(Err("Error.Script ShipNextRankPoints".into()));
                };
                Ok(Value::Int(
                    self.w
                        .rules
                        .balance
                        .rank
                        .thresholds
                        .get(usize::from(s.ai.rank))
                        .map_or(0, |t| *t as i32),
                ))
            }
            "ShipCanRepairEq" => {
                // Снаряжение — любой предмет, кроме товара; запись предмета скрипта — её предмет.
                let it = self
                    .item_of3(a.get(1))
                    .and_then(|id| self.item_mut(id))
                    .filter(|i| i.kind > 7)
                    .cloned();
                // Только знание техники для починки: ни дроида, ни его исправности функция не смотрит.
                let yes = ship(a, 0)
                    .and_then(|id| self.w.ships.get(&id))
                    .zip(it)
                    .is_some_and(|(s, it)| {
                        s.look.label == crate::ai::view::LABEL_DOMINATOR
                            || self.w.repair_known(s, &it)
                    });
                Ok(Value::Int(i32::from(yes)))
            }
            "ShipInHole" => {
                let mut id = ship(a, 0);
                if a.get(1).is_some_and(|v| v.as_i64() != 0) {
                    for _ in 0..8 {
                        match id.and_then(|i| self.w.ships.get(&i)).and_then(|s| s.docked) {
                            Some(d) => id = Some(d),
                            None => break,
                        }
                    }
                }
                let yes = id
                    .and_then(|i| self.w.ships.get(&i))
                    .is_some_and(|s| s.hyper && s.order.kind == OrderKind::Hole);
                Ok(Value::Int(i32::from(yes)))
            }
            // `ShipDestination(x [, звезда [, день]])`: игрок — звезда перелёта «по очереди»
            // с базы `CB`; станция — «лететь к звезде» (звезда и день). Итог — прежняя звезда. `(станция, "Date" [,
            // день])` — день полёта, с `днём` — запись дня.
            "ShipDestination" => {
                let Some(sid) = ship(a, 0) else {
                    return Some(Ok(Value::Dword(0)));
                };
                let Some(s) = self.w.ships.get_mut(&sid) else {
                    return Some(Ok(Value::Dword(0)));
                };
                let star_of = |v: &Value| match v {
                    Value::Dword(x) if x & REF_MASK == REF_STAR => x & !REF_MASK,
                    v => u32::try_from(v.as_i64()).unwrap_or(0),
                };
                let as_ref = |z: u32| Value::Dword(if z == 0 { 0 } else { REF_STAR | z });
                if s.human || s.player.is_some() {
                    let old = s.ai.route_star;
                    if let Some(v) = a.get(1) {
                        s.ai.route_star = star_of(v);
                    }
                    Ok(as_ref(old))
                } else if s.is_station() {
                    if matches!(a.get(1), Some(Value::Str(x)) if x.eq_ignore_ascii_case("Date")) {
                        let old = s.ai.station_fly_to.1;
                        if let Some(d) = a.get(2) {
                            s.ai.station_fly_to.1 = d.as_i64() as i32;
                        }
                        return Some(Ok(Value::Int(old)));
                    }
                    let old = s.ai.station_fly_to.0;
                    if let Some(v) = a.get(1) {
                        s.ai.station_fly_to.0 = star_of(v);
                    }
                    if let Some(d) = a.get(2) {
                        s.ai.station_fly_to.1 = d.as_i64() as i32;
                    }
                    Ok(as_ref(old))
                } else {
                    Ok(Value::Dword(0))
                }
            }
            "DomikProgramm" => self.domik_program(a),
            "DomikProgrammDate" => {
                if !(1..=2).contains(&a.len()) {
                    return Some(Err("Error.Script DomikProgrammDate".into()));
                }
                let Some(s) = Self::obj(&a[0], REF_SHIP).and_then(|id| self.w.ships.get_mut(&id))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = s.ai.dom_program.0;
                if let Some(day) = a.get(1) {
                    s.ai.dom_program.0 = day.as_i64() as i32;
                }
                Ok(Value::Int(old))
            }
            "TranclucatorData" => self.drone_data(a),
            "ExistingZonds" => {
                let Some(n) = a.first() else {
                    return Some(Ok(Value::Int(self.probes_total())));
                };
                let sat = script_player(self.w)
                    .and_then(|id| self.w.ships.get(&id))
                    .and_then(|s| {
                        usize::try_from(n.as_i64())
                            .ok()
                            .and_then(|i| s.ai.satellites.get(i))
                    });
                Ok(match (sat, a.get(1).is_some_and(|v| v.as_i64() == 1)) {
                    (None, _) => Value::Dword(0),
                    (Some(it), true) => Value::Dword(
                        it.satellite
                            .as_ref()
                            .filter(|x| x.planet != 0)
                            .map_or(0, |x| super::REF_PLANET | x.planet),
                    ),
                    (Some(it), false) => Value::Dword(REF_ITEM | it.id),
                })
            }
            "WeaponAmmunition" | "WeaponMaxAmmunition" => {
                if a.is_empty() || a.len() > 2 {
                    return Some(Err("Error.Script WeaponAmmunition".into()));
                }
                let max = name == "WeaponMaxAmmunition";
                // Ссылка на предмет или на запись предмета скрипта.
                let Some(it) = self
                    .item_ref(a.first())
                    .and_then(|id| self.item_mut(id))
                    .filter(|i| crate::shipcmd::is_weapon(i.kind))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let (cur, cap) = it.ammo.unwrap_or((0, 0));
                let old = if max { cap } else { cur };
                if let Some(v) = a.get(1) {
                    let v = v.as_i64().clamp(0, i64::from(u32::MAX)) as u32;
                    it.ammo = Some(if max { (cur, v) } else { (v, cap) });
                }
                Ok(Value::Int(old.min(i32::MAX as u32) as i32))
            }
            "ContainerFuel" => {
                let Some(it) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_ITEM))
                    .and_then(|id| self.item_mut(id))
                    .filter(|i| matches!(i.kind, 43 | 72))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = it.fuel;
                if let Some(v) = a.get(1) {
                    it.fuel = v.as_i64().clamp(0, i64::from(u32::MAX)) as u32;
                }
                Ok(Value::Int(old.min(i32::MAX as u32) as i32))
            }
            "DeleteRewardByNom" => {
                let n = a.get(1).map_or(-1, Value::as_i64);
                let mut left = a.get(2).map_or(1, Value::as_i64).max(1);
                let Some(s) = ship(a, 0).and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let mut done = 0;
                let mut i = s.ai.rewards.len();
                while i > 0 && left > 0 {
                    i -= 1;
                    if n == -1 || i64::from(s.ai.rewards[i]) == n {
                        s.ai.rewards.remove(i);
                        left -= 1;
                        done += 1;
                    }
                }
                Ok(Value::Int(done))
            }
            "BonusCustomTag" => {
                let n = a.first().map_or(-1, Value::as_i64);
                let Ok(n) = usize::try_from(n) else {
                    return Some(Err(
                        "Error.Script BonusCustomTag - number out of range".into()
                    ));
                };
                // Номер — место в общем списке шаблонов: у модов в нём и блоки с именем без цифр.
                Ok(Value::Str(
                    self.w
                        .rules
                        .shop
                        .modules
                        .get(n)
                        .map_or_else(String::new, |m| m.custom_tag.clone()),
                ))
            }
            "StarFonImage" => {
                let Some(st) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_STAR))
                    .and_then(|id| self.w.stars.get_mut(&id))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = st.bg;
                if let Some(v) = a.get(1) {
                    st.bg = v.as_i64() as i32;
                }
                Ok(Value::Int(old))
            }
            "StarSeries" => {
                let Some(st) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_STAR))
                    .and_then(|id| self.w.stars.get_mut(&id))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = st.ai.control[2];
                if let Some(v) = a.get(1) {
                    st.ai.control[2] = v.as_i64() as u8;
                }
                Ok(Value::Int(i32::from(old)))
            }
            "StarSetGraph" => {
                let [s, g] = a else {
                    return Some(Err(few(name)));
                };
                if let Some(st) = Self::obj(s, REF_STAR).and_then(|id| self.w.stars.get_mut(&id)) {
                    st.graph = text(Some(g));
                }
                Ok(Value::Empty)
            }
            "ConName" => {
                let [x] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 1 аргумент")));
                };
                let cons = &self.w.ai.constellations;
                let i = match x {
                    Value::Dword(v) if v & REF_MASK == REF_CON => {
                        cons.iter().position(|c| c.id == v & !REF_MASK)
                    }
                    v => usize::try_from(v.as_i64()).ok().filter(|&i| i < cons.len()),
                };
                let key = i.map(|i| format!("Constellations.Name.{}", i + 1));
                let name = key
                    .and_then(|k| {
                        self.w
                            .cfg_lang
                            .get(&k)
                            .map(str::to_string)
                            .or_else(|| self.w.ai.texts.get(&k).cloned())
                    })
                    .unwrap_or_default();
                Ok(Value::Str(name))
            }
            "GalaxyDominatorResearchMaterial" => {
                let Some(r) = a
                    .first()
                    .and_then(|v| usize::try_from(v.as_i64()).ok())
                    .and_then(|i| self.w.ai.research.get_mut(i))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = r.1;
                if let Some(v) = a.get(1) {
                    r.1 = v.as_i64().clamp(0, i64::from(u32::MAX)) as u32;
                }
                Ok(Value::Int(old.min(i32::MAX as u32) as i32))
            }
            "CurrentForm" if a.is_empty() => self.current_form(),
            "CurrentForm" => self.ui_ask(name, a),
            "FormCurShip" if self.w.form_ship.is_some() => {
                Ok(super::ship_ref(self.w.form_ship.unwrap_or(0)))
            }
            // В коде применения уже известны и корабль, и предмет. Участник
            // может быть не первым игроком в партии.
            "FormCurShip" if self.w.item_in_use.is_some() => {
                // Корабль экрана: свой, станции, транклюкатора или показанный скриптом.
                let sid = script_player(self.w).unwrap_or(0);
                Ok(super::ship_ref(self.w.station_screen(sid).unwrap_or(sid)))
            }
            // Заряд маяка (вид 23), прямая ссылка на предмет; прочее — 0 без записи.
            "ItemCharge" => {
                let Some(v) = a.first() else {
                    return Some(Err(few(name)));
                };
                let Some(it) = Self::obj(v, REF_ITEM)
                    .and_then(|id| self.item_mut(id))
                    .filter(|it| it.kind == crate::shipcmd::use_item::ART_TRANSMITTER)
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = it.power;
                if let Some(v) = a.get(1) {
                    it.power = v.as_i64() as i32;
                }
                Ok(Value::Int(old))
            }
            "FormCurShip" => self.ui_ask(name, a).map(|v| {
                let id = text(Some(&v)).parse::<u32>().unwrap_or(0);
                // У партии на одного `script_speaker` в событиях пуст: спрашивает игрок скриптов.
                if self.w.form_ship_seen(script_player(self.w), id) {
                    super::ship_ref(id)
                } else {
                    Value::Dword(0)
                }
            }),
            "StarMapCurPosX" | "StarMapCurPosY" => self.ui_ask(name, a),
            "UICheckElement" => {
                if a.len() < 3 {
                    return Some(Err(few(name)));
                }
                self.ui_ask(name, a)
            }
            _ => return None,
        })
    }

    /// Все зонды мира, которые видит игра: на складах и на орбитах у игрока скриптов, в космосе звёзд, в вещах кораблей звёзд и в хранилище галактики. Корабли других
    /// игроков не в счёт: предел зондов у каждого свой.
    fn probes_total(&self) -> i32 {
        use crate::storage_page::SATELLITE;
        let w = &*self.w;
        let me = script_player(w);
        let gear = |s: &Ship| {
            (s.gear.equipment.iter().chain(&s.gear.artifacts))
                .filter(|i| i.kind == SATELLITE)
                .count()
        };
        let stored =
            (w.stored_items.iter()).filter(|x| Some(x.ship) == me && x.item.kind == SATELLITE);
        let space = (w.stars.values().flat_map(|s| &s.items)).filter(|i| i.kind == SATELLITE);
        let vault = w.ai.vault.iter().filter(|(_, i)| i.kind == SATELLITE);
        let launched = (me.and_then(|m| w.ships.get(&m))).map_or(0, |s| s.ai.satellites.len());
        let ships: usize = (w.ships.values())
            .filter(|s| s.player.is_none() || Some(s.id) == me)
            .map(gear)
            .sum();
        (launched + stored.count() + space.count() + vault.count() + ships) as i32
    }

    /// `DomikProgramm(доминатор[, программа[, n]])`: итог — записанный номер, действует программа или нет; с
    /// программой пишется только номер (день — `DomikProgrammDate`), разовое действие — сразу: 6 — сброс `n` предметов
    /// (по умолчанию `Si[1, 3]` от суток), 10 — гибель в очереди, 11 — приказ «нет» (кроме абсолютного приказа скрипта),
    /// цели орудий сняты.
    fn domik_program(&mut self, a: &[Value]) -> Res {
        let Some(sid) = a.first().and_then(|v| Self::obj(v, REF_SHIP)) else {
            return Ok(Value::Int(0));
        };
        let Some(s) = self.w.ships.get_mut(&sid) else {
            return Ok(Value::Int(0));
        };
        let old = i32::from(s.ai.dom_program.1);
        let Some(p) = a.get(1).map(|v| mv_script::run::to_int(v) as u8) else {
            return Ok(Value::Int(old));
        };
        s.ai.dom_program.1 = p;
        if p == 10 {
            s.ai.to_destroy = true;
        }
        if p == 11 {
            if s.ai.script_absolute == 0 {
                s.order = Order::none();
                s.ai.absolute = false;
            }
            for it in &mut s.gear.equipment {
                it.target = (0, 0);
            }
        }
        if p == 6 {
            let n = a.get(2).map(|v| v.as_i64() as i32);
            self.w.dom_drop_n(sid, n);
        }
        Ok(Value::Int(old))
    }

    /// `TranclucatorData(дрон, свойство[, v])`: свойство — строка или номер [`DRONE_PROPS`].
    fn drone_data(&mut self, a: &[Value]) -> Res {
        let prop = match a.get(1) {
            Some(Value::Str(s)) => DRONE_PROPS.iter().position(|p| p == s),
            Some(v) => usize::try_from(v.as_i64())
                .ok()
                .filter(|&i| i < DRONE_PROPS.len()),
            None => None,
        };
        let Some(prop) = prop else {
            return Err(format!(
                "Error.Script TranclucatorData - unknown property {}",
                text(a.get(1))
            ));
        };
        let id = a.first().and_then(|v| Self::obj(v, REF_SHIP));
        // У дрона в трюме «размер артефакта» и имя, пока их не записали, — самого артефакта.
        let art = id
            .filter(|_| matches!(prop, 1 | 2))
            .and_then(|id| self.w.drone_key(id))
            .and_then(|k| self.item_mut(k))
            .map(|i| (i.kind, i.size, i.name.clone()));
        let Some(s) = id
            .and_then(|id| self.w.ships.get_mut(&id))
            .filter(|s| s.ai.drone.is_some() || s.look.label == crate::drone::LABEL_TRANCLUCATOR)
        else {
            return Ok(Value::Int(0));
        };
        let d = s.ai.drone.get_or_insert_with(Default::default);
        if let (None, Some((kind, size, name))) = (&d.item, art) {
            d.item = Some(Box::new(GearItem {
                kind,
                size,
                name,
                condition: 100.0,
                ..GearItem::default()
            }));
        }
        let set = a.get(2);
        let flag = |b: &mut bool| {
            let old = *b;
            if let Some(v) = set {
                *b = v.as_i64() != 0;
            }
            Value::Int(i32::from(old))
        };
        Ok(match prop {
            0 => {
                let old = d.master;
                if let Some(m) = set.and_then(|v| Self::obj(v, REF_SHIP)) {
                    d.master = m;
                }
                Value::Dword(if old == 0 { 0 } else { REF_SHIP | old })
            }
            1 => {
                let it = d.item.as_mut();
                let old = it.as_ref().map_or(0, |i| i.size);
                if let (Some(i), Some(v)) = (it, set) {
                    i.size = v.as_i64() as i32;
                }
                Value::Int(old)
            }
            2 => {
                let it = d.item.as_mut();
                let old = it.as_ref().map(|i| i.name.clone()).unwrap_or_default();
                if let (Some(i), Some(Value::Str(v))) = (it, set) {
                    i.name.clone_from(v);
                }
                Value::Str(old)
            }
            3 => flag(&mut d.follow),
            4 => flag(&mut d.seek),
            5 => flag(&mut d.arrange),
            6 => flag(&mut d.store),
            7 => flag(&mut d.land[0]),
            8 => flag(&mut d.land[1]),
            k => flag(&mut d.collect[k - 9]),
        })
    }
}
