use super::api_more::REF_HOLE;
use super::api_more2::REF_CON;
use super::{Host, REF_PLANET, REF_SHIP, REF_STAR, script_player};
use crate::model::*;
use mv_script::Value;

type Res = Result<Value, String>;

/// Ключи бонусов по номеру вида.
pub const BONUS_KEYS: [&str; 42] = [
    "bonHull",
    "bonFuel",
    "bonSpeed",
    "bonJump",
    "bonRadar",
    "bonScan",
    "bonDroid",
    "bonHook",
    "bonDef",
    "bonWEnergy",
    "bonWSplinter",
    "bonWMissile",
    "bonWRadius",
    "bonSlotRadar",
    "bonSlotScaner",
    "bonSlotDroid",
    "bonSlotHook",
    "bonSlotDef",
    "bonSlotWeapon",
    "bonSlotArt",
    "bonSlotForsage",
    "bonHookRadius",
    "bonSkill1",
    "bonSkill2",
    "bonSkill3",
    "bonSkill4",
    "bonSkill5",
    "bonSkill6",
    "bonMass",
    "bonExtraAkrinEff",
    "bonExtraAkrinPenalty",
    "bonAmmo",
    "bonShots",
    "bonMissileSpeed",
    "bonShotSpeed",
    "bonHookMaxSpeed",
    "bonHookMinSpeed",
    "bonStimCapacity",
    "bonZonds",
    "bonAttacks",
    "bonResistAsteroid",
    "bonAIValue",
];

/// Владелец «необитаемо».
const OWNER_NONE: i32 = 6;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

fn empty_ref(name: &str) -> String {
    format!("{name}: обращение к пустому")
}

/// «Обычный» корабль: рейнджер, транспорт, пират, военный, игрок.
use super::api17::ordinary;

impl Host<'_> {
    /// Функции пятой партии; `None` — не отсюда.
    pub(super) fn api_more3(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "ShipSpecialBonuses" => self.ship_special_bonuses(a),
            "ShipTypeN" | "ShipSetBad" | "ShipRank" | "ShipInPrison" => self.ship_misc3(name, a),
            "ShipOrder" | "ShipOrderObj" | "ShipOrderData1" | "ShipOrderData2" => {
                self.ship_order_fn(name, a)
            }
            "AutoBattle" => self.auto_battle(a),
            "ShipStatistic" => self.ship_statistic(a),
            "ShipKillFactionInCurSystem" => self.kill_faction_here(a),
            "GalaxySectors" => {
                let list = &self.w.ai.constellations;
                Ok(match a.first() {
                    None => Value::Int(list.len() as i32),
                    Some(i) => usize::try_from(i.as_i64())
                        .ok()
                        .and_then(|i| list.get(i))
                        .map_or(Value::Dword(0), |c| Value::Dword(REF_CON | c.id)),
                })
            }
            "DomiksDefeated" => Ok(Value::Int(self.domiks_defeated(a))),
            "PirateWin" => {
                let t = &mut self.w.ai.boss_turns;
                if t.len() < 14 {
                    t.resize(14, 0);
                }
                let old = t[12];
                if let Some(k) = a.first().map(Value::as_i64).filter(|k| (1..=5).contains(k)) {
                    t[11] = i64::from(self.w.day);
                    t[12] = k;
                }
                Ok(Value::Int(old as i32))
            }
            "NoLanding" => {
                let Some(v) = a.first() else {
                    return Some(Err(few(name)));
                };
                if let Some(s) = Self::obj(v, REF_SHIP)
                    .and_then(|id| self.w.ships.get_mut(&id))
                    .filter(|s| s.is_station())
                {
                    let old = s.ai.no_landing;
                    if let Some(f) = a.get(1) {
                        s.ai.no_landing = f.truthy();
                    }
                    return Some(Ok(Value::Int(i32::from(old))));
                }
                let Some(p) = Self::obj(v, REF_PLANET).and_then(|p| self.w.planets.get_mut(&p))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = p.no_landing;
                if let Some(f) = a.get(1) {
                    p.no_landing = f.truthy();
                }
                Ok(Value::Int(i32::from(old)))
            }
            "NearCivilPlanet" => self.near_civil_planet(a),
            "DistToNearestEnemySystem" => {
                let Some(star) = a.first().and_then(|v| Self::obj(v, REF_STAR)) else {
                    return Some(Err(few(name)));
                };
                let v = crate::ai::view::View::new(self.w);
                let d = v
                    .stars_by_dist(star)
                    .into_iter()
                    .find(|s| {
                        self.w.stars.get(s).is_some_and(|s| {
                            s.ai.control[0] == crate::ai::view::SIDE_DOMINATORS || s.ai.faction
                        })
                    })
                    .map_or(-1, |s| if s == star { 0 } else { v.dist_round(star, s) });
                Ok(Value::Int(d as i32))
            }
            "GoodsAdd" => self.goods_add(a),
            "StateIs" => self.state_is(a),
            "PlayerQuestInProgress" => {
                let planet = a.first().and_then(|v| Self::obj(v, REF_PLANET));
                let busy = script_player(self.w)
                    .and_then(|id| self.w.ships.get(&id))
                    .is_some_and(|s| {
                        s.ai.quests
                            .iter()
                            .any(|q| !q.done && planet.is_none_or(|p| q.planet == p))
                    });
                Ok(Value::Int(i32::from(busy)))
            }
            _ => return None,
        })
    }

    /// Корабль аргумента 0: ссылка 0 или не корабль — «обращение к пустому».
    fn ship3(&self, a: &[Value], name: &str) -> Result<ShipId, String> {
        let v = a.first().ok_or_else(|| few(name))?;
        Self::obj(v, REF_SHIP)
            .filter(|id| self.w.ships.contains_key(id))
            .ok_or_else(|| empty_ref(name))
    }

    /// `ShipSpecialBonuses(к, вид[, знач])`: собственный бонус вида (номер или ключ `bon…`), запись — его
    /// значение; третий аргумент `'Total'` — сумма бонуса со всех источников, только чтение.
    fn ship_special_bonuses(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err(few("ShipSpecialBonuses"));
        }
        let sid = self.ship3(a, "ShipSpecialBonuses")?;
        let k = match &a[1] {
            Value::Str(key) => crate::speed::bonus_number(key)
                .ok_or_else(|| format!("ShipSpecialBonuses: нет бонуса {key}"))?,
            v => u8::try_from(v.as_i64())
                .ok()
                .filter(|k| usize::from(*k) < BONUS_KEYS.len())
                .ok_or_else(|| format!("ShipSpecialBonuses: вид {} вне 0…41", v.as_i64()))?,
        };
        if matches!(a.get(2), Some(Value::Str(t)) if t.eq_ignore_ascii_case("Total")) {
            let s = &self.w.ships[&sid];
            return Ok(Value::Int(self.w.ship_bonus(s, BONUS_KEYS[usize::from(k)])));
        }
        let s = self.w.ships.get_mut(&sid).expect("проверено");
        let b = &mut s.gear.bonuses;
        let old = b.iter().find(|x| x.0 == k).map_or(0, |x| x.1);
        if let Some(v) = a.get(2) {
            let v = v.as_i64() as i32;
            // Нулевой бонус в сохранение не пишется — у нас строки с нулём тоже нет.
            match b.iter().position(|x| x.0 == k) {
                Some(i) if v == 0 => {
                    b.remove(i);
                }
                Some(i) => b[i].1 = v,
                None if v == 0 => {}
                None => b.push((k, v)),
            }
        }
        Ok(Value::Int(old))
    }

    /// `ShipTypeN(к)` — вид 0…13; `ShipSetBad(к, враг)` — ровно 2, «враг» := ссылка (0 — нет); `ShipRank(к)` — ровно
    /// 1, звание коалиции «обычного» корабля; `ShipInPrison(к[, сутки])` — срок рейнджера или пирата (запись).
    fn ship_misc3(&mut self, name: &str, a: &[Value]) -> Res {
        match name {
            "ShipSetBad" if a.len() != 2 => {
                return Err("Error.Script ShipSetBad: ровно 2 аргумента".into());
            }
            "ShipRank" if a.len() != 1 => {
                return Err("Error.Script ShipRank: ровно 1 аргумент".into());
            }
            "ShipSetBad" => {
                let Some(sid) =
                    Self::obj(&a[0], REF_SHIP).filter(|id| self.w.ships.contains_key(id))
                else {
                    return Ok(Value::Empty);
                };
                let e = Self::obj(&a[1], REF_SHIP).unwrap_or(0);
                self.w.ships.get_mut(&sid).expect("проверено").ai.enemy = e;
                return Ok(Value::Empty);
            }
            _ => {}
        }
        let sid = self.ship3(a, name)?;
        let s = &self.w.ships[&sid];
        Ok(Value::Int(match name {
            "ShipTypeN" => self.w.ship_type_n(s),
            "ShipRank" => {
                if !ordinary(s) {
                    return Err("ShipRank: не обычный корабль".into());
                }
                i32::from(s.ai.rank)
            }
            _ => {
                if s.landed_on().is_none() {
                    // Только на планете: вне её — 0, запись не действует.
                    0
                } else if s.human {
                    // Игрок: флаг; запись не действует.
                    i32::from(s.ai.in_prison)
                } else if !matches!(s.look.label, 1 | 3) {
                    0
                } else {
                    let old = s.ai.prison as i32;
                    if let Some(v) = a.get(1) {
                        self.w.ships.get_mut(&sid).expect("проверено").ai.prison =
                            v.as_i64().clamp(0, i64::from(u32::MAX)) as u32;
                    }
                    old
                }
            }
        }))
    }

    /// Приказ корабля: `ShipOrder(к[, вид])` — номер вида, `ShipOrder(к, 'X' / 'Y'[,
    /// знач])` — точка приказа; `ShipOrderObj(к[, ссылка])` — объект приказа ссылкой его вида; `ShipOrderData1(к[,
    /// n])` — младшие 16 бит состояния приказа (запись — только их).
    fn ship_order_fn(&mut self, name: &str, a: &[Value]) -> Res {
        let sid = self.ship3(a, name)?;
        // Отложенная цель игрока: `ShipOrder` — −1, `ShipOrderObj` — цель; запись `ShipOrderObj` — новая цель.
        if let Some(t) = self.w.follow_targets.get(&sid).copied() {
            match name {
                "ShipOrder" if a.len() == 1 => return Ok(Value::Int(-1)),
                "ShipOrderObj" => {
                    if let Some(v) = a.get(1) {
                        match Self::obj(v, REF_SHIP).filter(|&k| k != 0) {
                            Some(k) => {
                                self.w.follow_targets.insert(sid, k);
                            }
                            None => {
                                self.w.follow_targets.remove(&sid);
                            }
                        }
                    }
                    return Ok(Value::Dword(REF_SHIP | t));
                }
                _ => {}
            }
        }
        let o = &mut self.w.ships.get_mut(&sid).expect("проверено").order;
        match name {
            "ShipOrder" => {
                if let Some(Value::Str(axis)) = a.get(1) {
                    let f = if axis.eq_ignore_ascii_case("X") {
                        &mut o.x
                    } else if axis.eq_ignore_ascii_case("Y") {
                        &mut o.y
                    } else {
                        return Err(format!("ShipOrder: нет поля {axis}"));
                    };
                    let old = *f;
                    if let Some(v) = a.get(2)
                        && let Some(n) = super::finite_number(v)
                    {
                        *f = n;
                    }
                    return Ok(Value::Float(old));
                }
                let old = i32::from(o.kind.code());
                if let Some(v) = a.get(1) {
                    o.kind = OrderKind::from_code(v.as_i64().max(0) as u64);
                }
                Ok(Value::Int(old))
            }
            "ShipOrderData1" | "ShipOrderData2" => {
                let shift = if name == "ShipOrderData1" { 0 } else { 16 };
                let old = ((o.state >> shift) & 0xFFFF) as i32;
                if let Some(v) = a.get(1) {
                    o.state =
                        (o.state & !(0xFFFF << shift)) | ((v.as_i64() as u32 & 0xFFFF) << shift);
                }
                Ok(Value::Int(old))
            }
            _ => {
                let old = match o.kind {
                    _ if o.obj == 0 => 0,
                    OrderKind::Land if o.obj & OBJ_SHIP_BIT != 0 => {
                        REF_SHIP | (o.obj & !OBJ_SHIP_BIT)
                    }
                    OrderKind::Land => REF_PLANET | o.obj,
                    OrderKind::Jump | OrderKind::Teleport => REF_STAR | o.obj,
                    OrderKind::Hole => REF_HOLE | o.obj,
                    OrderKind::Follow => REF_SHIP | o.obj,
                    _ => o.obj,
                };
                if let Some(v) = a.get(1) {
                    let raw = match v {
                        Value::Dword(d) => *d,
                        v => v.as_i64() as u32,
                    };
                    let id = raw & 0x0FFF_FFFF;
                    let ship = raw & 0xF000_0000 == REF_SHIP;
                    o.obj = if o.kind == OrderKind::Land && ship && id != 0 {
                        id | OBJ_SHIP_BIT
                    } else {
                        id
                    };
                }
                Ok(Value::Dword(old))
            }
        }
    }

    /// `AutoBattle(к)`: игроку скриптов — отложенная цель «атака с преследованием» `к` без
    /// проверок; 0 или не корабль — снять. Ровно один аргумент. Итога нет.
    fn auto_battle(&mut self, a: &[Value]) -> Res {
        if a.len() != 1 {
            return Err("Error.Script AutoBattle: нужен ровно 1 аргумент".into());
        }
        let Some(me) = script_player(self.w) else {
            return Ok(Value::Empty);
        };
        match Self::obj(&a[0], REF_SHIP).filter(|&k| k != 0) {
            Some(k) => {
                self.w.follow_targets.insert(me, k);
            }
            None => {
                self.w.follow_targets.remove(&me);
            }
        }
        Ok(Value::Empty)
    }

    /// `ShipStatistic(к, вид[, знач])`: 0…6 — счётчики побед у «обычного» корабля; 10 — родная планета (ссылка), 11 —
    /// день создания — у любого. 7 и 8 — особые победы игрока, 9 и 13 — убыток и контрабанда, 12 — масса
    /// только для чтения. Итог — прежнее значение, запись — новое.
    fn ship_statistic(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err(few("ShipStatistic"));
        }
        let sid = self.ship3(a, "ShipStatistic")?;
        let kind = a[1].as_i64();
        let new = a.get(2);
        let s = &self.w.ships[&sid];
        if !(10..=11).contains(&kind) && !ordinary(s) {
            return Err("ShipStatistic: не обычный корабль".into());
        }
        if kind == 12 {
            return Ok(Value::Int(crate::econ::rd(self.w.ship_mass(s))));
        }
        let s = self.w.ships.get_mut(&sid).expect("проверено");
        let set = |count: &mut i32| {
            let old = *count;
            if let Some(v) = new {
                *count = v.as_i64() as i32;
            }
            Value::Int(old)
        };
        Ok(match kind {
            0..=6 => set(&mut s.ai.wins[kind as usize]),
            7..=8 if s.human || s.player.is_some() => {
                set(&mut s.ai.special_wins[(kind - 7) as usize])
            }
            7..=8 => Value::Empty,
            9 => set(&mut s.ai.trade[0]),
            10 => {
                let old = s.ai.home;
                if let Some(v) = new {
                    s.ai.home = Self::obj(v, REF_PLANET).unwrap_or(0);
                    if s.look.label == crate::ai::view::LABEL_MILITARY {
                        let home = s.ai.home;
                        for list in self.w.military_order.values_mut() {
                            list.retain(|&id| id != sid);
                        }
                        if home != 0 {
                            self.w.military_order.entry(home).or_default().push(sid);
                        }
                    }
                }
                Value::Dword(if old == 0 { 0 } else { REF_PLANET | old })
            }
            11 => {
                let old = s.ai.birth_day;
                if let Some(v) = new {
                    s.ai.birth_day = v.as_i64().max(0) as u32;
                }
                Value::Int(old as i32)
            }
            13 => set(&mut s.ai.trade[2]),
            _ => return Err(format!("ShipStatistic: вид {kind}")),
        })
    }

    /// `ShipKillFactionInCurSystem(к, вид[, знач])`: победы в текущей системе; вид 0 обычных, 1 доминаторов,
    /// 2 пиратов, 3 и −1 своих (в мире — порядок сейва: доминаторы, пираты, обычные, свои). Запись видов 0…3 —
    /// пересчёт положения корабля. Не «обычный» — 0; вид вне −1…3 — исключение.
    fn kill_faction_here(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err(few("ShipKillFactionInCurSystem"));
        }
        let sid = self.ship3(a, "ShipKillFactionInCurSystem")?;
        let kind = a[1].as_i64();
        let i = match kind {
            0 => 2,
            1 => 0,
            2 => 1,
            3 | -1 => 3,
            _ => return Err(format!("ShipKillFactionInCurSystem: вид {kind}")),
        };
        if !ordinary(&self.w.ships[&sid]) {
            return Ok(Value::Int(0));
        }
        let s = self.w.ships.get_mut(&sid).expect("проверено");
        let old = i32::from(s.ai.system_wins[i]);
        if let Some(v) = a.get(2) {
            s.ai.system_wins[i] = v.as_i64().clamp(0, i64::from(u16::MAX)) as u16;
            if kind >= 0
                && let Some(st) = self.w.standing_of(&self.w.ships[&sid])
            {
                self.w.ships.get_mut(&sid).expect("проверено").ai.standing = st;
            }
        }
        Ok(Value::Int(old))
    }

    /// `DomiksDefeated([серия])`: без аргумента — 1, если все три серии разбиты; с серией (0 Блазер, 1 Келлер,
    /// 2 Террон) — 0 не разбита, иначе 1…3 по исходу.
    fn domiks_defeated(&self, a: &[Value]) -> i32 {
        let t = |i: usize| self.w.ai.boss_turns.get(i).copied().unwrap_or(0);
        let Some(series) = a.first().map(Value::as_i64) else {
            return i32::from(t(8) != 0 && t(9) != 0 && t(10) != 0);
        };
        self.w.boss_outcome(series)
    }
}

impl World {
    /// Исход серии доминаторов `series` (0 Блазер, 1 Келлер, 2 Террон) — `DomiksDefeated(серия)`: 0 не разбита, иначе 1…3; он же исход сюжета в записи «Рекордов».
    pub fn boss_outcome(&self, series: i64) -> i32 {
        let t = |i: usize| self.ai.boss_turns.get(i).copied().unwrap_or(0);
        match series {
            0 if t(10) == 0 => 0,
            0 => {
                let blazer = self.ai.bosses[0];
                if t(6) != 0 && blazer != 0 && self.ships.contains_key(&blazer) {
                    3
                } else if t(7) != 0 {
                    2
                } else {
                    1
                }
            }
            1 if t(9) == 0 => 0,
            1 if t(4) != 0 => 2,
            1 if t(5) != 0 => 3,
            1 => 1,
            2 if t(8) == 0 => 0,
            2 if t(3) != 0 => 2,
            2 if t(2) != 0 => 3,
            2 => 1,
            _ => 0,
        }
    }
}

impl Host<'_> {
    /// `NearCivilPlanet(к)`: ровно 1; ближайшая по квадрату расстояния обитаемая планета звезды корабля
    /// (владелец ≠ 6); нет — 0. Ссылка 0 — ошибка.
    fn near_civil_planet(&mut self, a: &[Value]) -> Res {
        if a.len() != 1 {
            return Err("Error.Script NearCivilPlanet: ровно 1 аргумент".into());
        }
        let sid = self.ship3(a, "NearCivilPlanet")?;
        let s = &self.w.ships[&sid];
        let best = self
            .w
            .stars
            .get(&s.star)
            .map(|st| st.planets.clone())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| self.w.planets.get(&p))
            .filter(|p| p.owner != OWNER_NONE)
            .map(|p| {
                let (x, y) = p.pos_at(0.0);
                ((x - s.x).powi(2) + (y - s.y).powi(2), p.id)
            })
            .fold(None::<(f64, PlanetId)>, |b, c| match b {
                Some(b) if b.0 <= c.0 => Some(b),
                _ => Some(c),
            });
        Ok(Value::Dword(best.map_or(0, |(_, p)| REF_PLANET | p)))
    }

    /// `GoodsAdd(объект, вид, n)`: ровно 3; к числу товара вида в запасе планеты, рынке станции или трюме
    /// корабля +n; итог — новое число. Цена и сумма стоимости не меняются.
    fn goods_add(&mut self, a: &[Value]) -> Res {
        if a.len() != 3 {
            return Err("Error.Script GoodsAdd: ровно 3 аргумента".into());
        }
        let Some(k) = usize::try_from(a[1].as_i64()).ok().filter(|k| *k < 8) else {
            return Ok(Value::Empty);
        };
        let n = a[2].as_i64();
        if let Some(p) = Self::obj(&a[0], REF_PLANET).and_then(|p| self.w.planets.get_mut(&p)) {
            let c = &mut p.econ.market[k].count;
            let delta = n as i32;
            *c = c.wrapping_add(delta);
            if delta < 0 && *c < 0 {
                self.w.script_flow.oversold |= 1 << k;
            }
            return Ok(Value::Int(*c));
        }
        let Some(s) = Self::obj(&a[0], REF_SHIP).and_then(|id| self.w.ships.get_mut(&id)) else {
            return Ok(Value::Empty);
        };
        if let Some(m) = s.market.as_mut() {
            let c = &mut m[k].count;
            let delta = n as i32;
            *c = c.wrapping_add(delta);
            if delta < 0 && *c < 0 {
                self.w.script_flow.oversold |= 1 << k;
            }
            return Ok(Value::Int(*c));
        }
        let delta = super::cargo_delta(s, k, n);
        let c = &mut s.ai.cargo[k].count;
        *c = (i64::from(*c) + delta) as u32;
        s.gear.cargo = (i64::from(s.gear.cargo) + delta).max(0) as u32;
        Ok(Value::Int(i32::try_from(*c).unwrap_or(i32::MAX)))
    }

    /// `StateIs(к, имя1[, имя2…])`: 1, если состояние привязки корабля — одно из имён. Привязка — [`Host::binding`]:
    /// у игрока только к текущему скрипту, у прочих — любая.
    fn state_is(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err(few("StateIs"));
        }
        let Some((s, k)) = self.binding(Some(&a[0])) else {
            return Ok(Value::Int(0));
        };
        let rec = &self.w.ai.scripts.scripts[s];
        let Ok(state) = usize::try_from(rec.ships[k].state) else {
            return Ok(Value::Int(0));
        };
        let name = self
            .w
            .script_code
            .get(&rec.file)
            .and_then(|c| c.file.states.get(state))
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let hit = !name.is_empty()
            && a[1..]
                .iter()
                .any(|v| matches!(v, Value::Str(n) if n.eq_ignore_ascii_case(&name)));
        Ok(Value::Int(i32::from(hit)))
    }
}
