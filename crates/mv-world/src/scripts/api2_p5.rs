use super::api_more::REF_HOLE;
use super::{Host, REF_ITEM, REF_MASK, REF_PLANET, REF_SHIP, REF_STAR, script_player};
use crate::ai::view::View;
use crate::custom_weapons::{AVAILABILITY, CustomWeapon, from_vanilla, parse_flags, parse_shot};
use mv_script::Value;

type Res = Result<Value, String>;

/// Ссылка на описание своего орудия.
const REF_CWEAPON: u32 = 0xD000_0000;

/// Ссылка на описание — по имени: место описания в таблице меняется с каждым новым орудием.
pub(super) fn cw_ref(name: &str) -> Value {
    Value::Dword(REF_CWEAPON | (crate::custom_weapons::name_hash(name) & !REF_MASK))
}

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

/// Байт из аргумента; строка (`CT('…TechLevel')`) — её цифры.
fn byte(v: &Value) -> u8 {
    mv_script::run::to_int(v) as u8
}

/// Поле описания по ключу `GetCustomWeaponData`.
fn cw_field(cw: &CustomWeapon, key: &str) -> Option<Value> {
    Some(match key {
        "TechLevel" => Value::Int(i32::from(cw.tech)),
        "AverageSize" => Value::Int(cw.avg_size),
        "AverageRadius" => Value::Int(cw.avg_range),
        "MissileRadius" => Value::Int(cw.missile_range),
        "SecondaryDamageRadius" => Value::Float(cw.radius2),
        "MaxDamage" => Value::Int(cw.dmg_max),
        "MinDamage" => Value::Int(cw.dmg_min),
        "DamageType" => Value::Dword(cw.flags),
        "kCost" => Value::Float(cw.k_cost),
        "AttackCount" => Value::Int(i32::from(cw.attacks)),
        "ShotCount" => Value::Int(i32::from(cw.shots)),
        "ShotType" => Value::Str(if cw.shots > 1 {
            format!("{}{}", cw.shot, cw.shots)
        } else {
            cw.shot.clone()
        }),
        "Availability" => Value::Str(
            AVAILABILITY
                .get(usize::from(cw.availability))
                .copied()
                .unwrap_or("Free")
                .to_string(),
        ),
        _ => return None,
    })
}

impl Host<'_> {
    pub(super) fn api2_p5(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "InventNewCustomWeapon" => {
                let Some(n) = a.first() else {
                    return Some(Err(few(name)));
                };
                let n = text(Some(n));
                let kind = a.get(1).map_or(50, Value::as_i64);
                let base = u8::try_from(kind)
                    .ok()
                    .and_then(|k| from_vanilla(&self.w.rules.shop, &self.w.cfg_lang, k));
                let Some(mut cw) = base else {
                    return Some(Err(format!(
                        "Error.Script InventNewCustomWeapon - invalid type {kind}"
                    )));
                };
                cw.hash = crate::custom_weapons::name_hash(&n);
                cw.name = n.clone();
                crate::custom_weapons::put(&mut self.w.ai.custom_weapons, cw);
                Ok(cw_ref(&n))
            }
            "SetCustomWeaponPrimaryData"
            | "SetCustomWeaponSizeAndCost"
            | "SetCustomWeaponDamageData"
            | "SetCustomWeaponShotData"
            | "SetCustomMissileWeaponStats"
            | "SetCustomWeaponSE"
            | "SetCustomWeaponAvailability" => self.cw_set(name, a),
            "GetCustomWeaponInfo" => {
                let [v] = a else { return Some(Err(few(name))) };
                let key = text(Some(v));
                self.w
                    .ai
                    .custom_weapons
                    .iter()
                    .find(|cw| cw.name == key)
                    .map(|cw| cw_ref(&cw.name))
                    .ok_or_else(|| format!("Cant find custom weapon info = {key}"))
            }
            "GetCustomWeaponData" => {
                let [x, key] = a else {
                    return Some(Err(few(name)));
                };
                let key = text(Some(key));
                let cw = match x {
                    Value::Str(n) => match self.w.ai.custom_weapons.iter().find(|c| c.name == *n) {
                        Some(c) => c.clone(),
                        None => return Some(Err(format!("Cant find custom weapon info = {n}"))),
                    },
                    v => match u8::try_from(v.as_i64())
                        .ok()
                        .and_then(|k| from_vanilla(&self.w.rules.shop, &self.w.cfg_lang, k))
                    {
                        Some(c) => c,
                        None => {
                            return Some(Err(format!(
                                "Cant find custom weapon info = {}",
                                text(Some(v))
                            )));
                        }
                    },
                };
                cw_field(&cw, &key).ok_or_else(|| {
                    format!("Error.Script GetCustomWeaponStats - unknown stat {key}")
                })
            }
            "ItemExtraSpecials" => {
                let it = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_ITEM))
                    .and_then(|id| self.item_mut(id));
                let Some(it) = it.filter(|i| i.kind > 7) else {
                    return Some(Ok(Value::Int(if a.get(1).is_some() { -1 } else { 0 })));
                };
                Ok(match a.get(1) {
                    None => Value::Int(it.extra.len() as i32),
                    Some(k) => Value::Int(
                        usize::try_from(k.as_i64())
                            .ok()
                            .and_then(|k| it.extra.get(k))
                            .filter(|(m, _)| m.index > 0)
                            .map_or(-1, |(m, _)| m.index - 1),
                    ),
                })
            }
            "MayAddBonusToEq" => {
                let [m, i] = a else {
                    return Some(Err("Error.Script MayAddModuleToEq".into()));
                };
                let n = usize::try_from(m.as_i64()).ok();
                let i = self
                    .item_of3(Some(i))
                    .and_then(|id| self.item_mut(id))
                    .filter(|i| i.kind > 7)
                    .cloned();
                let yes = n.zip(i).is_some_and(|(n, i)| {
                    !self.w.special_blocks_module(&i) && self.w.module_suits_item(n, &i)
                });
                Ok(Value::Int(i32::from(yes)))
            }
            "ItemCanBeBroken" => {
                let k = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_ITEM))
                    .and_then(|id| self.item_mut(id))
                    .map(|i| i.kind);
                let yes =
                    k.is_some_and(|k| matches!(k, 8 | 10..=22 | 26..=34 | 39..=41 | 43..=68 | 73));
                Ok(Value::Dword(u32::from(yes)))
            }
            // Наборы снаряжения игрока скриптов: с набором 1…10 — есть ли предмет среди его снаряжения; без —
            // первый набор, где он среди снаряжения или артефактов.
            "ItemIsInSet" => {
                let id = self.item_of3(a.first());
                let sets = script_player(self.w)
                    .and_then(|p| self.w.ships.get(&p))
                    .map(|s| s.ai.configs.clone())
                    .unwrap_or_default();
                let Some(id) = id.filter(|&i| i != 0) else {
                    return Some(Ok(Value::Int(0)));
                };
                Ok(Value::Int(match a.get(1).map(Value::as_i64) {
                    Some(n) => usize::try_from(n - 1)
                        .ok()
                        .and_then(|k| sets.get(k))
                        .is_some_and(|(e, _)| e.contains(&id))
                        .into(),
                    None => sets
                        .iter()
                        .position(|(e, r)| e.contains(&id) || r.contains(&id))
                        .map_or(0, |k| k as i32 + 1),
                }))
            }
            "GetItemFromShop" => {
                let [place, x] = a else {
                    return Some(Err(few(name)));
                };
                let shop = match place {
                    Value::Dword(p) if p & REF_MASK == REF_PLANET => self
                        .w
                        .planets
                        .get_mut(&(p & !REF_MASK))
                        .map(|p| &mut p.shop),
                    v => Self::obj(v, REF_SHIP)
                        .and_then(|id| self.w.shop_station_mut(id))
                        .map(|s| &mut s.shop),
                };
                let Some(shop) = shop else {
                    return Some(Ok(Value::Dword(0)));
                };
                let pos = if x.as_i64() > 65_536 {
                    let id = Self::obj(x, REF_ITEM);
                    shop.iter().position(|i| Some(i.id) == id)
                } else {
                    usize::try_from(x.as_i64()).ok().filter(|&i| i < shop.len())
                };
                let Some(pos) = pos else {
                    return Some(Ok(Value::Dword(0)));
                };
                let it = shop.remove(pos);
                let id = it.id;
                self.w.ai.script_items.insert(id, it);
                Ok(Value::Dword(REF_ITEM | id))
            }
            "PlanetBoostInventions" => {
                let n = a.get(1).map_or(1, Value::as_i64).clamp(0, 10_000);
                let tech4 = i32::from(self.w.ai.difficulty.get(4).copied().unwrap_or(0));
                if let Some(p) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_PLANET))
                    .and_then(|id| self.w.planets.get_mut(&id))
                {
                    let mut rng = crate::ai::rng::ShipRng(p.ai.rng);
                    let size = f64::from(p.size);
                    let race = p.race.clamp(0, 4) as usize;
                    for _ in 0..n {
                        let r = crate::econ::tech_rate(
                            &self.w.rules.balance.economy,
                            size,
                            p.econ.economy,
                            race,
                            tech4,
                        );
                        crate::econ::tech_day_with(
                            &self.w.rules.balance.economy,
                            &mut p.econ,
                            r,
                            &mut rng,
                        );
                    }
                    p.ai.rng = rng.0;
                }
                Ok(Value::Empty)
            }
            "PlanetInventionLevel" => {
                let k = a.get(1).map_or(-1, Value::as_i64);
                let Some(k) = usize::try_from(k).ok().filter(|&k| k < 20) else {
                    return Some(Err(
                        "Error.Script PlanetInventionLevel - number out of range".into(),
                    ));
                };
                let Some(p) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_PLANET))
                    .and_then(|id| self.w.planets.get_mut(&id))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = p.econ.inventions[k];
                if let Some(v) = a.get(2) {
                    p.econ.inventions[k] = byte(v);
                }
                Ok(Value::Int(i32::from(old)))
            }
            "PlanetOrbitalVelocity" => {
                let Some(p) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_PLANET))
                    .and_then(|id| self.w.planets.get_mut(&id))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = (p.orbit_speed * 10.0).round_ties_even() as i32;
                if let Some(v) = a.get(1)
                    && let Some(n) = super::finite_number(v)
                {
                    p.orbit_speed = n / 10.0;
                }
                Ok(Value::Int(old))
            }
            "HoleStar1" => {
                let Some(h) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_HOLE))
                    .and_then(|id| self.w.holes.get_mut(&id))
                else {
                    return Some(Ok(Value::Empty));
                };
                let old = h.star1;
                if let Some(st) = a.get(1).and_then(|v| Self::obj(v, REF_STAR)) {
                    h.star1 = st;
                }
                Ok(Value::Dword(REF_STAR | old))
            }
            "RelationToShip" => {
                let [x, s] = a else {
                    return Some(Err(few(name)));
                };
                let Some(s) = Self::obj(s, REF_SHIP).and_then(|id| self.w.ships.get(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let v = View::new(self.w);
                let r = if let Some(p) =
                    Self::obj(x, REF_PLANET).and_then(|id| self.w.planets.get(&id))
                {
                    crate::ai::ranger::planet_relation_any(&v, p, s)
                } else if let Some(o) = Self::obj(x, REF_SHIP).and_then(|id| self.w.ships.get(&id))
                {
                    crate::ai::relation::relation(&v, o, s)
                } else {
                    0
                };
                Ok(Value::Int(r))
            }
            "GlobalRelationsPlanets" => self.global_relations_avg(a),
            "SetRelationGroup" => {
                if a.len() != 3 {
                    return Some(Err(format!("Error.Script {name}: ровно 3 аргумента")));
                }
                let g = |i: usize| a[i].as_i64() as i32;
                let v = super::group_rel::level_value_with(&self.w.rules.balance, a[2].as_i64());
                self.w.set_relation_group(self.script, g(0), g(1), v);
                Ok(Value::Empty)
            }
            "PlayerDebt" | "PlayerDebtCnt" => {
                let Some(s) = script_player(self.w).and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let f = if name == "PlayerDebt" {
                    &mut s.ai.bank.debt
                } else {
                    &mut s.ai.bank.overdue
                };
                let old = *f;
                if let Some(v) = a.first() {
                    *f = v.as_i64().clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                }
                Ok(Value::Int(old))
            }
            "QuestsStatusByNom" => {
                let kind = a.first().map_or(-1, Value::as_i64);
                let number = a.get(1).map_or(-1, Value::as_i64);
                let Some(s) = script_player(self.w).and_then(|id| self.w.ships.get(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let old =
                    s.ai.old_quests
                        .iter()
                        .find(|q| i64::from(q.kind) == kind && i64::from(q.number) == number)
                        .map(|q| if q.success { 3 } else { 4 });
                let cur = || {
                    s.ai.quests
                        .iter()
                        .find(|q| i64::from(q.kind) == kind && i64::from(q.number) == number)
                        .map(|q| if q.done { 2 } else { 1 })
                };
                Ok(Value::Int(old.or_else(cur).unwrap_or(0)))
            }
            "GalaxyDominatorResearchPercent" => {
                let r = &mut self.w.ai.research;
                let Some(n) = a.first() else {
                    return Some(Ok(Value::Float((r[0].0 + r[1].0 + r[2].0) / 3.0)));
                };
                let Some(x) = usize::try_from(n.as_i64()).ok().and_then(|i| r.get_mut(i)) else {
                    return Some(Ok(Value::Float(0.0)));
                };
                let old = x.0;
                if let Some(v) = a.get(1)
                    && let Some(n) = super::finite_number(v)
                {
                    x.0 = n;
                }
                Ok(Value::Float(old))
            }
            "GroupIs" => {
                let Some(sid) = a.first().and_then(|v| Self::obj(v, REF_SHIP)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let groups: Vec<i64> = a[1..].iter().map(Value::as_i64).collect();
                let yes = self.rec().is_some_and(|r| {
                    r.ships
                        .iter()
                        .any(|x| x.ship == sid && groups.contains(&i64::from(x.group)))
                });
                Ok(Value::Int(i32::from(yes)))
            }
            "GetVariableType" => Ok(Value::Int(i32::from(a.first().map_or(0, Value::kind)))),
            "free" => {
                let v = a.first().cloned().unwrap_or(Value::Empty);
                for (i, x) in a.iter().enumerate() {
                    if matches!(x, Value::Array(_)) {
                        self.w.script_out.push((i, Value::Empty));
                    }
                }
                Ok(v)
            }
            "MessageBoxYesNo" => {
                if a.is_empty() {
                    return Some(Err(few(name)));
                }
                let int = |i: usize, d: i32| a.get(i).map_or(d, |v| v.as_i64() as i32);
                // К кнопкам всегда «да» и «отмена»; по умолчанию ещё «вопрос».
                self.modal(crate::modal::Ask::YesNo {
                    text: text(a.first()),
                    buttons: int(1, 16) as u32 | 1 | 2,
                    dx: int(2, 0),
                    dy: int(3, 0),
                })
            }
            // Заявка «конец хода»: выдаётся последней, когда откроется домашний экран игрока.
            "ForceNextDay" => {
                if let Some(sid) = script_player(self.w) {
                    self.w.script_flow.force_day.insert(sid);
                }
                Ok(Value::Empty)
            }
            _ => return None,
        })
    }

    /// Описание своего орудия по ссылке.
    fn cw_of(&mut self, v: Option<&Value>) -> Option<&mut CustomWeapon> {
        let key = v?;
        let list = &mut self.w.ai.custom_weapons;
        list.iter_mut().find(|c| cw_ref(&c.name) == *key)
    }

    /// `SetCustomWeapon…`: пишут поля описания; итог — та же ссылка (нет описания — 0).
    fn cw_set(&mut self, name: &str, a: &[Value]) -> Res {
        let o = a.first().cloned().unwrap_or(Value::Dword(0));
        let Some(cw) = self.cw_of(a.first()) else {
            return Ok(Value::Dword(0));
        };
        let arg = |i: usize| a.get(i);
        // Моды SRU передают числа строками из `CT`: целое из строки — её цифры.
        let int = |i: usize| a.get(i).map(mv_script::run::to_int);
        match name {
            "SetCustomWeaponPrimaryData" => {
                if let Some(v) = arg(1) {
                    cw.tech = byte(v);
                }
                // Не номер изобретения, а вид обычного орудия, у которого он берётся.
                if let Some(k) = int(2).filter(|k| (50..=67).contains(k)) {
                    cw.invention = crate::ai::shop::weapon_invention(k as u8 - 49) as u8;
                }
                if let Some(v) = arg(3) {
                    cw.planet_kind = byte(v);
                }
            }
            "SetCustomWeaponSizeAndCost" => {
                if let Some(v) = arg(1)
                    && let Some(n) = super::finite_number(v)
                {
                    cw.k_cost = n;
                }
                if let Some(v) = int(2) {
                    cw.avg_size = v;
                }
            }
            "SetCustomWeaponDamageData" => {
                if let Some(v) = int(1) {
                    cw.dmg_min = v;
                }
                if let Some(v) = int(2) {
                    cw.dmg_max = v;
                }
                match arg(3) {
                    Some(Value::Str(s)) => cw.flags = parse_flags(s),
                    Some(v) => cw.flags = v.as_i64() as u32,
                    None => {}
                }
                if let Some(Value::Str(s)) = a.get(4) {
                    if !s.is_empty() {
                        for (level, part) in cw.levels.iter_mut().zip(s.split(',')) {
                            *level = crate::custom_weapons::by_digits(part);
                        }
                    }
                } else {
                    for (level, v) in cw.levels.iter_mut().zip(a.iter().skip(4)) {
                        if !matches!(v, Value::Int(0) | Value::Dword(0))
                            && let Some(n) = super::finite_number(v)
                        {
                            *level = n;
                        }
                    }
                }
            }
            "SetCustomWeaponShotData" => {
                if let Some(v) = arg(1) {
                    let (s, n) = parse_shot(&text(Some(v)));
                    cw.shot = s;
                    cw.shots = n;
                }
                if let Some(v) = int(2) {
                    cw.shot_speed = v;
                }
                if let Some(v) = int(3) {
                    cw.avg_range = v;
                }
                if let Some(v) = arg(4)
                    && let Some(n) = super::finite_number(v)
                {
                    cw.radius2 = n;
                }
                if let Some(v) = arg(5)
                    && let Some(n) = super::finite_number(v)
                {
                    cw.drop = n;
                }
                if let Some(v) = arg(6) {
                    cw.attacks = byte(v).max(1);
                }
            }
            "SetCustomMissileWeaponStats" => {
                if let Some(v) = int(1) {
                    cw.missile_range = v;
                }
                if let Some(v) = int(2) {
                    cw.missile_vmax = v;
                }
                if let Some(v) = int(3) {
                    cw.missile_vmin = v;
                }
                if let Some(v) = arg(4) {
                    cw.missile_hit = byte(v);
                }
            }
            "SetCustomWeaponSE" => {
                for i in 0..3 {
                    if let Some(v) = arg(i + 1) {
                        cw.graphics[i] = text(Some(v));
                    }
                }
                if let Some(v) = int(4) {
                    cw.palette = v;
                }
            }
            _ => {
                let s = text(arg(1));
                cw.availability = AVAILABILITY.iter().position(|x| *x == s).unwrap_or(0) as u8;
            }
        }
        Ok(o)
    }

    /// `GlobalRelationsPlanets(рейнджер, область, владельцы)`: среднее отношение к рейнджеру коалиционных
    /// планет области с владельцем из маски, нацело; нет таких — 50; не рейнджер — пусто.
    fn global_relations_avg(&mut self, a: &[Value]) -> Res {
        let [r, area, owners] = a else {
            return Err("Error.Script GlobalRelationsPlanets: ровно 3 аргумента".into());
        };
        let Some(r) = Self::obj(r, REF_SHIP).and_then(|id| self.w.ships.get(&id)) else {
            return Ok(Value::Empty);
        };
        if r.look.label != crate::ai::view::LABEL_RANGER && !r.human && r.player.is_none() {
            return Ok(Value::Empty);
        }
        let owners = owners.as_i64() as u32;
        let stars = self.area_stars(area);
        let v = View::new(self.w);
        let mut sum = 0i64;
        let mut n = 0i64;
        for st in &stars {
            let Some(st) = self.w.stars.get(st) else {
                continue;
            };
            for p in st.planets.iter().filter_map(|p| self.w.planets.get(p)) {
                if !(0..=4).contains(&p.owner) || owners & (1 << p.owner) == 0 {
                    continue;
                }
                sum += i64::from(crate::ai::ranger::planet_relation(&v, p, r));
                n += 1;
            }
        }
        Ok(Value::Int(if n == 0 { 50 } else { (sum / n) as i32 }))
    }
}
