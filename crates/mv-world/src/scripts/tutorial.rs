use super::*;
use crate::ai::rng::ShipRng;
use crate::ai::view::{LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT};

/// Снаряжение дрона-транклюкатора: корпус (вес, уровень), предметы `(вид, орудие, уровень, вес)`, навыки.
pub(crate) type DroneKit = ((i32, i32), Vec<(u8, u8, i32, i32)>, Option<[u8; 3]>);

/// Ссылка на точку скрипта и на предмет скрипта (номер записи в списке скрипта).
pub const REF_PLACE: u32 = 0x5000_0000;
pub const REF_SITEM: u32 = 0x6000_0000;
/// Вид «бесполезного» предмета.
const USELESS: u8 = 70;
/// Новость планеты без вида.
const PLANET_NEWS: u8 = 0;
/// Короткие имена видов станций 6…13.
pub(super) const STATION_CODES: [&str; 8] = ["RC", "PB", "WB", "SB", "BK", "MC", "CB", "UB"];

/// Координата целым: `f32`, к ближайшему, половина — к чётному.
fn round_coord(v: f64) -> i32 {
    (v as f32).round_ties_even() as i32
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::Str(s)) => s.clone(),
        Some(v) => v.as_i64().to_string(),
        None => String::new(),
    }
}

impl Host<'_> {
    fn ship_arg(a: &[Value], i: usize) -> Option<u32> {
        a.get(i).and_then(|v| Self::obj(v, REF_SHIP))
    }

    /// Положение точки скрипта номер `i`: звезда и `(x, y)`.
    pub(super) fn place_pos(&self, i: usize) -> Option<(StarId, f64, f64)> {
        self.w.script_place(self.script, i)
    }

    /// ItemExist и ItemIn принимают предмет или запись скрипта, пустая запись даёт 0.
    pub(super) fn item_or_record(&self, v: Option<&Value>) -> Option<u32> {
        Self::obj(v?, REF_ITEM)
            .or_else(|| self.script_item_id(v).map(|(_, id)| id))
            .filter(|&id| id != 0)
    }

    /// Предмет скрипта номер `i`: номер созданного предмета (0 — не создан).
    pub(super) fn script_item_id(&self, v: Option<&Value>) -> Option<(usize, u32)> {
        let i = usize::try_from(v.and_then(|v| Self::obj(v, REF_SITEM))?).ok()?;
        let id = self.rec()?.items.get(i)?.id;
        Some((i, id))
    }

    /// `CoordX` / `CoordY`: координата `axis` (0 — x, 1 — y) объекта целым; `set` — записать целое,
    /// итог — старое значение. Точка скрипта — без случайного сдвига; планета — запись меняет орбиту (полярные
    /// координаты точки, обе округлены); звезда — переносятся концы связей созвездия, совпадавшие с её положением.
    fn coord(&mut self, v: &Value, axis: usize, set: Option<i32>) -> Option<i32> {
        let Value::Dword(x) = v else {
            return None;
        };
        let (kind, id) = (x & REF_MASK, x & !REF_MASK);
        let pick = |p: (f64, f64)| round_coord(if axis == 0 { p.0 } else { p.1 });
        let put = |p: &mut (f64, f64), n: i32| {
            if axis == 0 {
                p.0 = f64::from(n);
            } else {
                p.1 = f64::from(n);
            }
        };
        match kind {
            REF_PLACE => {
                let (_, px, py) = self.place_pos(id as usize)?;
                if let Some(n) = set {
                    // Вторая координата — текущая положения точки; обе — целые.
                    let mut p = (f64::from(round_coord(px)), f64::from(round_coord(py)));
                    put(&mut p, n);
                    let script = self.script;
                    self.w
                        .set_place_coords(script, id as usize, p.0 as i32, p.1 as i32);
                }
                Some(pick((px, py)))
            }
            REF_SHIP => {
                let old = self.position(v).map(|p| pick((p.1, p.2)))?;
                if let Some(n) = set {
                    let s = self.w.ships.get_mut(&id)?;
                    let mut p = (s.x, s.y);
                    put(&mut p, n);
                    (s.x, s.y) = p;
                }
                Some(old)
            }
            REF_ITEM | REF_SITEM => {
                let item = if kind == REF_SITEM {
                    self.script_item_id(Some(v))?.1
                } else {
                    id
                };
                let star = self
                    .w
                    .stars
                    .values_mut()
                    .find(|z| z.items.iter().any(|i| i.id == item && item != 0))?;
                let it = star.items.iter_mut().find(|i| i.id == item)?;
                let old = pick((it.x, it.y));
                if let Some(n) = set {
                    let mut p = (it.x, it.y);
                    put(&mut p, n);
                    (it.x, it.y) = p;
                    if let Some(ai) = star.ai.items.iter_mut().find(|i| i.id == item) {
                        (ai.x, ai.y) = p;
                    }
                }
                Some(old)
            }
            REF_PLANET => {
                let p = self.w.planets.get(&id)?;
                let pos = p.pos_at(0.0);
                let old = pick(pos);
                if let Some(n) = set {
                    let mut q = (f64::from(round_coord(pos.0)), f64::from(round_coord(pos.1)));
                    put(&mut q, n);
                    self.w.set_planet_pos(id, q.0, q.1);
                }
                Some(old)
            }
            REF_STAR => {
                let z = self.w.stars.get(&id)?;
                let (ox, oy) = (z.x, z.y);
                let old = pick((ox, oy));
                if let Some(n) = set {
                    let mut q = (ox, oy);
                    put(&mut q, n);
                    self.w.move_star(id, q.0, q.1);
                }
                Some(old)
            }
            _ => None,
        }
    }

    /// Функции обучения; `None` — не они.
    pub(super) fn tutorial_api(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        Some(match name {
            "UpsurgeGoods" | "DecayGoods" => {
                let p = a.first().and_then(|v| Self::obj(v, REF_PLANET))?;
                let k = usize::try_from(Self::arg_i(a, 1)).ok().filter(|k| *k < 8)?;
                let b = self.w.price_bounds()[k];
                let days = self.w.event_days();
                let m = &mut self.w.planets.get_mut(&p)?.econ.market[k];
                if name == "UpsurgeGoods" {
                    crate::econ::surplus_with(
                        &self.w.rules.balance.economy.market,
                        m,
                        &b,
                        Some(days),
                    );
                } else {
                    crate::econ::scarcity_with(
                        &self.w.rules.balance.economy.market,
                        m,
                        &b,
                        Some(days),
                    );
                }
                Value::Empty
            }
            "PlanetSetGoods" => {
                let p = a.first().and_then(|v| Self::obj(v, REF_PLANET))?;
                let k = usize::try_from(Self::arg_i(a, 1)).ok().filter(|k| *k < 8)?;
                let n = Self::arg_i(a, 2) as i32;
                let count = &mut self.w.planets.get_mut(&p)?.econ.market[k].count;
                if n < 0 && n < *count {
                    self.w.script_flow.oversold |= 1 << k;
                }
                *count = n;
                Value::Empty
            }
            "GoodsRuinsForBuy" => {
                let st = Self::ship_arg(a, 0)?;
                let k = usize::try_from(Self::arg_i(a, 1)).ok().filter(|k| *k < 8)?;
                let b = self.w.price_bounds()[k];
                let s = self.w.ships.get_mut(&st)?;
                let mut rng = ShipRng(s.ai.rng);
                let m = &mut s.market.as_mut()?[k];
                m.price_state = (f64::from(b.min)
                    * rng.real(
                        self.w.rules.balance.scenarios.goods_min,
                        self.w.rules.balance.scenarios.goods_max,
                    )) as f32;
                let tenth = b.stock.div_euclid(self.w.rules.balance.scenarios.stock) + 1;
                m.count = (m.count + rng.int(1, tenth)).max(tenth);
                // Цены покупки и продажи ставятся сразу.
                let state = f64::from(m.price_state);
                m.buy = crate::econ::rd(state);
                m.sale = 1.max(crate::econ::rd(
                    state * self.w.rules.balance.scenarios.sale - 1.0,
                ));
                s.ai.rng = rng.0;
                Value::Empty
            }
            "GoodsCount" => {
                let s = Self::ship_arg(a, 0).and_then(|id| self.w.ships.get(&id));
                let k = usize::try_from(Self::arg_i(a, 1)).ok().filter(|k| *k < 8);
                let n = match (s, k) {
                    (Some(s), Some(k)) => s.ai.cargo[k].count,
                    _ => 0,
                };
                Value::Int(n.min(i32::MAX as u32) as i32)
            }
            "AddPlanetNews" => {
                let t = text(a.first());
                let kind = a.get(1).map_or(PLANET_NEWS, |v| (v.as_i64() & 0xFF) as u8);
                if t.is_empty() {
                    self.log("AddPlanetNews: пустой текст".to_string());
                }
                self.w.add_script_news(t, kind);
                Value::Empty
            }
            "GalaxyEvents" => Value::Int(self.w.ai.events.len() as i32),
            "GalaxyEventDate" | "GalaxyEventType" | "GalaxyEventData" => {
                let e = usize::try_from(Self::arg_i(a, 0))
                    .ok()
                    .and_then(|i| self.w.ai.events.get(i));
                match (name, e) {
                    ("GalaxyEventDate", Some(e)) => Value::Int(e.day),
                    ("GalaxyEventType", Some(e))
                        if !self.w.own_sees_event(&e.kind, e.day, &e.data) =>
                    {
                        Value::Str(String::new())
                    }
                    ("GalaxyEventType", Some(e)) => Value::Str(e.kind.clone()),
                    ("GalaxyEventData", Some(e)) => match a.get(1) {
                        None => Value::Int(e.data.len() as i32),
                        Some(k) => Value::Int(
                            usize::try_from(k.as_i64())
                                .ok()
                                .and_then(|k| e.data.get(k))
                                .copied()
                                .unwrap_or(0),
                        ),
                    },
                    ("GalaxyEventType", None) => Value::Str(String::new()),
                    _ => Value::Int(0),
                }
            }
            "BuyTranclucator" => {
                let p = a.first().and_then(|v| Self::obj(v, REF_PLANET))?;
                let id = self
                    .w
                    .buy_tranclucator(p, a.get(1).is_none_or(|v| v.as_i64() != 0));
                self.log(format!("BuyTranclucator({p}) → {id}"));
                if id == 0 {
                    Value::Dword(0)
                } else {
                    ship_ref(id)
                }
            }
            "OrderLock" => {
                let s = self.w.ships.get_mut(&Self::ship_arg(a, 0)?)?;
                let old = s.ai.script_absolute;
                if let Some(v) = a.get(1) {
                    s.ai.script_absolute = v.as_i64().clamp(0, 255) as u8;
                }
                Value::Int(i32::from(old))
            }
            // Без корабля — общий запрет игрока.
            "NoScanToShip" | "NoTalkToShip" if Self::ship_arg(a, 0).is_none() => {
                let id = script_player(self.w)?;
                let ai = &mut self.w.ships.get_mut(&id)?.ai;
                let flag = if name == "NoScanToShip" {
                    &mut ai.scan_closed
                } else {
                    &mut ai.talk_closed
                };
                let old = *flag;
                if let Some(v) = a.first() {
                    *flag = v.as_i64() != 0;
                }
                Value::Int(i32::from(old))
            }
            "NoDropToShip" | "NoTalkToShip" | "NoScanToShip" => {
                let s = self.w.ships.get_mut(&Self::ship_arg(a, 0)?)?;
                let f = match name {
                    "NoDropToShip" => &mut s.ai.no_drop,
                    "NoTalkToShip" => &mut s.ai.no_talk,
                    _ => &mut s.ai.no_scan,
                };
                let old = *f;
                if let Some(v) = a.get(1) {
                    *f = v.as_i64() != 0;
                }
                Value::Int(i32::from(old))
            }
            "NoTargetToShip" => {
                if a.first().is_some_and(|v| v.as_i64() == 0) {
                    return Some(Value::Int(0));
                }
                let s = self.w.ships.get_mut(&Self::ship_arg(a, 0)?)?;
                let old = s.ai.target_limit;
                if let Some(v) = a.get(1) {
                    s.ai.target_limit = v.as_i64().clamp(0, 255) as u8;
                }
                Value::Int(i32::from(old))
            }
            "ShipSetCoords" => {
                let s = self.w.ships.get_mut(&Self::ship_arg(a, 0)?)?;
                s.x = a.get(1).and_then(super::finite_number).unwrap_or(s.x);
                s.y = a.get(2).and_then(super::finite_number).unwrap_or(s.y);
                Value::Empty
            }
            "CoordX" | "CoordY" => {
                let axis = usize::from(name == "CoordY");
                let set = a
                    .get(1)
                    .map(|v| v.as_i64().clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32);
                let old = match a.first() {
                    Some(v) if v.as_i64() != 0 => self.coord(v, axis, set),
                    _ => Some(0),
                };
                if old.is_none() {
                    self.log(format!("{name}: объект не поддерживается"));
                }
                Value::Int(old.unwrap_or(0))
            }
            "ShipInStar" => {
                let Some(s) = Self::ship_arg(a, 0).and_then(|id| self.w.ships.get(&id)) else {
                    return Some(Value::Int(0));
                };
                let z = a.get(1).and_then(|v| Self::obj(v, REF_STAR)).unwrap_or(0);
                // У корабля в гипере звезда — уже звезда назначения.
                Value::Int(i32::from(z != 0 && s.star == z))
            }
            "HullDamage" => {
                let s = self.w.ships.get(&Self::ship_arg(a, 0)?)?;
                let h = s
                    .gear
                    .equipment
                    .iter()
                    .find(|i| i.kind == crate::speed::HULL)?;
                let share = f64::from(h.hp) / f64::from(h.size.max(1));
                Value::Int(100 - crate::econ::rd(share * 100.0))
            }
            "OrderLanding" => {
                let id = Self::ship_arg(a, 0)?;
                // Снимает отложенную цель игрока.
                self.w.follow_targets.remove(&id);
                let obj = match a.get(1)? {
                    v if Self::obj(v, REF_PLANET).is_some() => Self::obj(v, REF_PLANET)?,
                    v => Self::obj(v, REF_SHIP)? | 0x8000_0000,
                };
                let absolute = a.get(2).is_some_and(|v| v.as_i64() != 0);
                let ok = self.w.give_order_unlocked(
                    id,
                    Order {
                        kind: OrderKind::Land,
                        obj,
                        ..Order::default()
                    },
                );
                if ok && let Some(s) = self.w.ships.get_mut(&id) {
                    s.ai.absolute = absolute;
                }
                Value::Int(i32::from(ok))
            }
            "OrderNone" => {
                let id = Self::ship_arg(a, 0)?;
                self.w.follow_targets.remove(&id);
                if let Some(s) = self.w.ships.get_mut(&id) {
                    // Состояние приказа остаётся от прежнего.
                    s.order = Order {
                        state: s.order.state,
                        ..Order::none()
                    };
                    s.ai.absolute = false;
                }
                Value::Empty
            }
            "ShipFuelLow" => {
                let s = self.w.ships.get(&Self::ship_arg(a, 0)?)?;
                let tank = s
                    .gear
                    .equipment
                    .iter()
                    .find(|i| i.kind == crate::speed::TANK && i.installed);
                Value::Int(i32::from(tank.is_none_or(|t| t.fuel < u32::from(t.cap))))
            }
            "CountIn" => {
                let g = Self::arg_i(a, 0) as i32;
                // Место: ссылкой любого вида, созвездие — и номером; 0 — никого. В звезде и созвездии
                // корабли в гипере не в счёт, в звезде — и пристыкованные к кораблю в гипере.
                let place = a.get(1).map(|v| match v {
                    Value::Int(c) if *c != 0 => Value::Dword(super::api_more2::REF_CON | *c as u32),
                    v => v.clone(),
                });
                let kind = place.as_ref().map_or(0, |v| match v {
                    Value::Dword(x) => x & REF_MASK,
                    _ => 0,
                });
                let inside = place.as_ref().map(|v| self.inside(v));
                let away = |s: &Ship| {
                    let host = s.docked.and_then(|d| self.w.ships.get(&d));
                    match kind {
                        REF_STAR => s.hyper || host.is_some_and(|h| h.hyper),
                        super::api_more2::REF_CON => s.hyper,
                        _ => false,
                    }
                };
                let rec = self.rec()?;
                let n = rec
                    .ships
                    .iter()
                    .filter(|s| s.group == g)
                    .filter_map(|s| self.w.ships.get(&s.ship))
                    .filter(|s| match &inside {
                        None => true,
                        Some(f) => f.as_ref().is_some_and(|f| f(s)) && !away(s),
                    })
                    .count();
                Value::Int(n as i32)
            }
            "ShipSetPartner" => {
                let id = Self::ship_arg(a, 0).filter(|&id| id != 0);
                let whom = Self::ship_arg(a, 1).unwrap_or(0);
                let days = Self::arg_i(a, 2).clamp(0, i64::from(u32::MAX)) as u32;
                let Some(s) = id.and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Some(Value::Empty);
                };
                let id = s.id;
                let old = std::mem::replace(&mut s.ai.partner, whom);
                s.ai.partner_days = days;
                let pirate = s.look.label == crate::ai::view::LABEL_PIRATE;
                // Пират сменил напарника — список пиратов-напарников игрока: от прежнего
                // лидера-игрока убрать, новому — в конец.
                if pirate && old != whom {
                    let ships = &mut self.w.ships;
                    if let Some(l) = ships.get_mut(&old).filter(|l| l.player.is_some())
                        && let Some(i) = l.ai.pirate_partners.iter().position(|p| *p == id)
                    {
                        l.ai.pirate_partners.remove(i);
                    }
                    if let Some(l) = ships.get_mut(&whom).filter(|l| l.player.is_some()) {
                        l.ai.pirate_partners.push(id);
                    }
                }
                Value::Empty
            }
            "ShipDestroy" => {
                // scr_dialog, ShipDestroy: до очереди гибели ссылка остаётся действующей.
                let ship = Self::ship_arg(a, 0).and_then(|id| self.w.ships.get_mut(&id));
                let old = ship.is_some_and(|s| {
                    let old = s.ai.to_destroy;
                    let flag = a.get(1).map_or(1, Value::as_i64);
                    if flag >= 0 {
                        s.ai.to_destroy = flag != 0;
                    }
                    old
                });
                Value::Int(i32::from(old))
            }
            "ItemExist" => {
                let id = self.item_or_record(a.first()).unwrap_or_default();
                let w = &*self.w;
                // Предмет жив, где бы ни лежал: в космосе, у корабля, находкой, на складе, в магазине.
                let yes = id != 0
                    && (w.stars.values().any(|s| s.items.iter().any(|i| i.id == id))
                        || self.item_mut(id).is_some());
                Value::Int(i32::from(yes))
            }
            "StarRuins" => {
                if a.first().is_some_and(|v| v.as_i64() == 0) {
                    return Some(Value::Dword(0));
                }
                let z = a.first().and_then(|v| Self::obj(v, REF_STAR))?;
                let mut list: Vec<&Ship> = self
                    .w
                    .ships
                    .values()
                    .filter(|s| s.star == z && (6..=13).contains(&s.ship_type))
                    .collect();
                list.sort_by_key(|s| (s.list_pos, s.id));
                match a.get(1) {
                    None => Value::Int(list.len() as i32),
                    Some(Value::Str(code)) => list
                        .iter()
                        .find(|s| {
                            let key = if s.ai.type_key.is_empty() {
                                STATION_CODES[(s.ship_type - 6) as usize]
                            } else {
                                &s.ai.type_key
                            };
                            key == code
                        })
                        .map_or(Value::Dword(0), |s| ship_ref(s.id)),
                    Some(v) => usize::try_from(v.as_i64())
                        .ok()
                        .and_then(|n| list.get(n))
                        .map_or(Value::Dword(0), |s| ship_ref(s.id)),
                }
            }
            // Подсказки новичка: маска игрока скриптов; `Tips` — бит и сообщение вида 6 один
            // раз, итога нет; `TipsState` — бит.
            "Tips" | "TipsState" => {
                let n = (Self::arg_i(a, 0) as u32) % 32;
                let Some(sid) = script_player(self.w) else {
                    return Some(Value::Int(0));
                };
                if name == "Tips" {
                    self.w.give_tip(sid, n);
                    Value::Empty
                } else {
                    let mask = self.w.ships.get(&sid).map_or(0, |s| s.ai.tips);
                    Value::Int(i32::from(mask & (1 << n) != 0))
                }
            }
            "EtherIdAdd" | "EtherIdDelete" => {
                let key = text(a.first());
                if let Some(rec) = self.w.ai.scripts.scripts.get_mut(self.script) {
                    if name == "EtherIdAdd" {
                        // В отличие от Ether явное добавление допускает повторы.
                        rec.ether.push((key, 0));
                    } else {
                        rec.ether.retain(|(k, _)| *k != key);
                    }
                }
                Value::Empty
            }
            _ => return None,
        })
    }
}

impl World {
    pub(crate) fn add_script_news(&mut self, text: String, kind: u8) -> bool {
        let day = self.day;
        self.ai.add_news(kind, day, text)
    }

    pub(crate) fn set_planet_pos(&mut self, id: PlanetId, x: f64, y: f64) {
        self.keep_diameter_of(id);
        if let Some(p) = self.planets.get_mut(&id) {
            p.orbit_r = x.hypot(y);
            p.orbit_angle = x.atan2(y);
        }
    }

    /// Звезда `id` в точку `(x, y)`: концы связей созвездий, совпадавшие с прежним положением, переносятся.
    pub(crate) fn move_star(&mut self, id: StarId, x: f64, y: f64) {
        let Some(z) = self.stars.get(&id) else {
            return;
        };
        let (fx, fy) = (z.x as f32, z.y as f32);
        // Скрипт может передвинуть звезду ещё до первого расчёта суток.
        self.prepare_distances();
        let (nx, ny) = (x as f32, y as f32);
        for c in &mut self.ai.constellations {
            for l in &mut c.links {
                if l[0] == fx && l[1] == fy {
                    (l[0], l[1]) = (nx, ny);
                }
                if l[2] == fx && l[3] == fy {
                    (l[2], l[3]) = (nx, ny);
                }
            }
        }
        if let Some(z) = self.stars.get_mut(&id) {
            (z.x, z.y) = (x, y);
        }
    }

    /// Положение точки номер `i` скрипта номер `script`: звезда-начало и `(x, y)`, считается
    /// при каждом обращении. `r = D/2 · масштаб` (`D` — диаметр карты звезды-начала), направление угла `α` —
    /// `(sin α, −cos α)`:
    /// - 0 — `r` под углом записи от центра; 1 — планета; 2 — `(0, 0)` («в точке» — на этой планете);
    /// - 3 — как 0, `α` = азимут от звезды-начала к звезде цели + угол;
    /// - 4 — созданный предмет скрипта в космосе (нет — `(0, 0)`);
    /// - 5 — центр `Ц` кораблей группы (нет — `(0, 0)`), `α` = азимут от `Ц` к центру звезды + угол, точка `Ц + r·dir α`;
    /// - 6 — `(X, Y)` из переменных скрипта с именами записи.
    ///
    /// У видов 4 и 5 точка отодвигается от центра: ближе 0,01 — `(0, 1,5 · R_без)`, иначе, пока `x² + y² < 2 · R_без²`,
    /// обе координаты · 1,05.
    pub(crate) fn script_place(&self, script: usize, i: usize) -> Option<(StarId, f64, f64)> {
        let rec = self.ai.scripts.scripts.get(script)?;
        let code = self.script_code.get(&rec.file)?;
        let p = &self.place_def(script, i)?;
        let star = rec
            .stars
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(&p.star))
            .map(|s| s.star)
            .or_else(|| rec.stars.first().map(|s| s.star))?;
        let st = self.stars.get(&star);
        let r = st.map_or(0.0, |s| self.kept_diameter(s)) / 2.0 * f64::from(p.scale);
        let dir = |deg: f64| {
            let a = deg.to_radians();
            (a.sin(), -a.cos())
        };
        let azimuth = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0).atan2(-(b.1 - a.1)).to_degrees();
        let angle = f64::from(p.angle);
        let (x, y) = match p.kind {
            0 => {
                let d = dir(angle);
                (r * d.0, r * d.1)
            }
            1 => self
                .script_place_planet(script, i)
                .and_then(|q| self.planets.get(&q))
                .map_or((0.0, 0.0), |q| q.pos_at(0.0)),
            3 => {
                let to = rec
                    .stars
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(&p.target))
                    .and_then(|s| self.stars.get(&s.star));
                let from = st.map_or((0.0, 0.0), |s| (s.x, s.y));
                let az = to.map_or(0.0, |t| azimuth(from, (t.x, t.y)));
                let d = dir(az + angle);
                (r * d.0, r * d.1)
            }
            4 => {
                let id = self.script_place_item(script, i);
                let at = self
                    .stars
                    .values()
                    .flat_map(|s| s.items.iter())
                    .find(|it| Some(it.id) == id)
                    .map_or((0.0, 0.0), |it| (it.x, it.y));
                self.push_from_center(st, at)
            }
            5 => {
                let g = code
                    .file
                    .groups
                    .iter()
                    .position(|g| g.name.eq_ignore_ascii_case(&p.target));
                let pts: Vec<(f64, f64)> = rec
                    .ships
                    .iter()
                    .filter(|x| g.is_some_and(|g| x.group == g as i32))
                    .filter_map(|x| self.ships.get(&x.ship))
                    .map(|s| (s.x, s.y))
                    .collect();
                let c = if pts.is_empty() {
                    (0.0, 0.0)
                } else {
                    let n = pts.len() as f64;
                    (
                        pts.iter().map(|q| q.0).sum::<f64>() / n,
                        pts.iter().map(|q| q.1).sum::<f64>() / n,
                    )
                };
                let d = dir(azimuth(c, (0.0, 0.0)) + angle);
                self.push_from_center(st, (c.0 + r * d.0, c.1 + r * d.1))
            }
            6 => {
                let var = |n: &str| {
                    rec.init_vars
                        .iter()
                        .chain(&rec.turn_vars)
                        .chain(&self.ai.scripts.globals)
                        .find(|v| v.name.eq_ignore_ascii_case(n))
                        .map_or(0.0, |v| v.value.as_f64())
                };
                (var(&p.target), var(&p.var_y))
            }
            _ => (0.0, 0.0),
        };
        Some((star, x, y))
    }

    /// Запись точки `i` скрипта `script` с радиусом и углом, записанными `CoordX` / `CoordY` (`World::place_overrides`
    /// в [`crate::aidata::AiData`]).
    pub(crate) fn place_def(&self, script: usize, i: usize) -> Option<mv_script::file::ScrPlace> {
        let rec = self.ai.scripts.scripts.get(script)?;
        let mut p = self
            .script_code
            .get(&rec.file)?
            .file
            .place_defs
            .get(i)?
            .clone();
        if let Some((_, _, r, a)) = self
            .ai
            .place_overrides
            .iter()
            .find(|(f, k, _, _)| *f == rec.file && *k == i)
        {
            p.radius = *r;
            p.angle = *a;
        }
        Some(p)
    }

    /// Запись точки из `CoordX` / `CoordY`: новое `(x, y)` (целые) — в полярные от
    /// `(0, 0)` звезды: радиус места := `Round(√(x² + y²))` (сумма квадратов в знаковом 32-битном), угол записи :=
    /// `atan2(x, y)` в радианах; масштаб не меняется.
    pub(crate) fn set_place_coords(&mut self, script: usize, i: usize, x: i32, y: i32) {
        let Some(file) = self.ai.scripts.scripts.get(script).map(|r| r.file.clone()) else {
            return;
        };
        if self.place_def(script, i).is_none() {
            return;
        }
        let sq = x.wrapping_mul(x).wrapping_add(y.wrapping_mul(y));
        let r = f64::from(sq).sqrt().round_ties_even() as i32;
        let a = f64::from(x).atan2(f64::from(y)) as f32;
        let list = &mut self.ai.place_overrides;
        match list.iter_mut().find(|(f, k, _, _)| *f == file && *k == i) {
            Some(o) => (o.2, o.3) = (r, a),
            None => list.push((file, i, r, a)),
        }
    }

    /// Планета точки вида 1 или 2: планета скрипта с именем цели записи.
    pub(crate) fn script_place_planet(&self, script: usize, i: usize) -> Option<PlanetId> {
        let rec = self.ai.scripts.scripts.get(script)?;
        let p = self.place_def(script, i)?;
        if !matches!(p.kind, 1 | 2) {
            return None;
        }
        rec.stars
            .iter()
            .flat_map(|s| &s.planets)
            .find(|(n, _)| n.eq_ignore_ascii_case(&p.target))
            .map(|(_, id)| *id)
            .filter(|id| *id != 0)
    }

    /// Созданный предмет скрипта — цель точки `i` вида 4; не создан или отвязан — `None`.
    pub(crate) fn script_place_item(&self, script: usize, i: usize) -> Option<u32> {
        let rec = self.ai.scripts.scripts.get(script)?;
        let p = self.place_def(script, i).filter(|p| p.kind == 4)?;
        let items = &self.script_code.get(&rec.file)?.file.items;
        let k = items
            .iter()
            .position(|it| it.eq_ignore_ascii_case(&p.target))?;
        rec.items.get(k).map(|it| it.id).filter(|id| *id != 0)
    }

    /// «Корабль в точке»: в обычном космосе не дальше радиуса от центра точки — звезда не проверяется, годится и
    /// другая система; у вида 2 — корабль стоит на её планете.
    pub(crate) fn ship_in_place(&self, script: usize, i: usize, s: &Ship) -> bool {
        let Some(p) = self.place_def(script, i) else {
            return false;
        };
        if p.kind == 2 {
            return self
                .script_place_planet(script, i)
                .is_some_and(|q| s.planet == Some(q));
        }
        let Some((_, x, y)) = self.script_place(script, i) else {
            return false;
        };
        let r = f64::from(p.radius);
        !s.hyper
            && s.planet.is_none()
            && s.docked.is_none()
            && (s.x - x).powi(2) + (s.y - y).powi(2) <= r * r
    }

    /// Отодвинуть точку видов 4 и 5 от центра звезды.
    fn push_from_center(
        &self,
        st: Option<&crate::model::Star>,
        (mut x, mut y): (f64, f64),
    ) -> (f64, f64) {
        let safe = st.map_or(0.0, |s| s.safe_radius);
        if x.hypot(y) < 0.01 {
            return (0.0, 1.5 * safe);
        }
        while x * x + y * y < 2.0 * safe * safe {
            x *= 1.05;
            y *= 1.05;
        }
        (x, y)
    }

    /// Уничтожить корабль `id` (не человека): прочность корпуса 0 и обычная гибель в звезде.
    /// `false` — корабля нет или он человека.
    pub fn destroy_ship(&mut self, id: ShipId) -> bool {
        let Some(s) = self.ships.get_mut(&id) else {
            return false;
        };
        if s.human || s.player.is_some() {
            return false;
        }
        let star = s.star;
        if let Some(h) = s
            .gear
            .equipment
            .iter_mut()
            .find(|i| i.kind == crate::speed::HULL)
        {
            h.hp = 0;
        }
        // Гибель в очереди (победа в планетарном бою, `ShipDestroy`): день высадки Террона остаётся — исход 3.
        let landing = self.ai.boss_turns.get(2).copied();
        self.star_deaths(star, &[(id, 0)]);
        if let (Some(d), Some(t)) = (landing, self.ai.boss_turns.get_mut(2)) {
            *t = d;
        }
        true
    }

    /// Транклюкатор с планеты `pid`: новый номер, зерно — `Iг`, вид 5 без хозяина, сторона —
    /// владелец планеты, имя пустое, на планете в `(0, 0)`, в конце списка кораблей звезды, знание техники 8.
    /// Снаряжение тянет ГПСЧ самого корабля: `base` — корпус вида 7 без серии `Round(I[200, 300]·к)` ур. 1, бак 10
    /// ур. 1, двигатель `I[0,7·Д, Д]` ур. 2, орудие `50 + I[0, 2]` размером `I[0,7·С, С]` ур. 1; иначе — «полное», как
    /// у дрона из артефакта (корпус и уровни по технике галактики, защита, дроид, захват, три навыка). Свободное место
    /// трюма меньше нуля — вес корпуса растёт на нехватку. Номер корабля 0 — планеты нет.
    pub(crate) fn buy_tranclucator(&mut self, pid: PlanetId, base: bool) -> ShipId {
        use crate::speed::HULL;
        let Some(p) = self.planets.get(&pid).cloned() else {
            return 0;
        };
        let id = self.take_ship_id();
        let seed = self.draw_seed();
        let mut s = self.newborn(&p, id, seed);
        Self::set_kind(&mut s, 5, p.owner, "Ship.Tranclucator".to_string());
        let owner = p.owner.clamp(0, 7) as u8;
        let mut r = ShipRng(s.ai.rng);
        let (hull, bits, skills) = self.drone_kit(&mut r, base);
        if let Some(sk) = skills {
            s.ai.skills[..3].copy_from_slice(&sk);
        }
        s.ai.rng = r.0;
        let hid = self.take_item_id();
        let v = crate::ai::view::View::new(self);
        let h = crate::birth::hull_item(&v, 7, hull.1, hull.0, owner, -1, hid);
        s.gear.equipment = vec![h];
        self.add_gear(&mut s, owner, &bits);
        s.gear.tech_knowledge = 8;
        let free = crate::ai::items::free_space(&s);
        if free < 0
            && let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL)
        {
            h.size -= free;
        }
        Self::sync_hull_look(&mut s);
        s.speed = self.formula_speed(&s);
        // Дрон без хозяина: «без стороны», сглаженная скорость растёт с нуля в его сутках.
        s.ai.standing = 1;
        s.ai.smooth_speed = 0;
        s.ai.drone = Some(crate::drone::DroneInfo::default());
        self.add_to_star(s);
        id
    }

    /// Снаряжение дрона-транклюкатора по ГПСЧ дрона `r`: корпус (вес, уровень),
    /// предметы `(вид, орудие, уровень, вес)` для функции А и три навыка (у базового — нет).
    pub(crate) fn drone_kit(&self, r: &mut ShipRng, base: bool) -> DroneKit {
        use crate::ai::shop::OFFER_WEAPON;
        use crate::ai::view::{DROID, HOOK};
        use crate::econ::{rd, remap};
        use crate::speed::{ENGINE, TANK};
        const DEFENDER: u8 = 49;
        let avg = |w: &World, key: &str, dflt: f64| {
            w.rules.shop.item_avg_size.get(key).copied().unwrap_or(dflt)
        };
        let cfg = &self.rules.balance.script_events;
        let k_hull = self.rules.hull_average_size / 500.0;
        let engine_avg = avg(self, "Engine", 40.0);
        let size = |r: &mut ShipRng, b: f64| r.int(rd(b * cfg.drone_size), rd(b));
        let weapon = |w: &World, r: &mut ShipRng| {
            let k = r.int(0, 2) as u8 + 1;
            let c = avg(
                w,
                &format!("Weapon.{k}"),
                [30.0, 40.0, 50.0][usize::from(k - 1)],
            );
            (OFFER_WEAPON, k, 1, size(r, c))
        };
        if base {
            let hull = (
                rd(f64::from(r.int(cfg.drone_min, cfg.drone_max)) * k_hull),
                1,
            );
            let tank = (TANK, 0, 1, cfg.drone_tank);
            let engine = (ENGINE, 0, cfg.drone_base_engine, size(r, engine_avg));
            (hull, vec![tank, engine, weapon(self, r)], None)
        } else {
            let tu = f64::from(crate::shopdata::tech_level(self));
            let hs = r.int(
                rd(f64::from(cfg.drone_min) * k_hull),
                rd(remap(
                    tu,
                    cfg.drone_low_tech,
                    cfg.drone_high_tech,
                    f64::from(cfg.drone_max),
                    f64::from(cfg.drone_high),
                ) * k_hull),
            );
            let hull = (
                hs,
                r.int(
                    1,
                    rd(remap(tu, cfg.drone_low_tech, cfg.drone_high_tech, 1.0, 8.0)),
                ),
            );
            let top = rd(remap(
                tu,
                cfg.drone_low_tech,
                cfg.drone_high_tech,
                1.0,
                cfg.drone_equipment,
            ));
            // Порядок тяг: у корпуса размер, затем уровень; у двигателя, защиты, дроида
            // и захвата — уровень, затем размер.
            let mut bits = Vec::new();
            let level = r.int(1, top);
            bits.push((ENGINE, 0, level, size(r, engine_avg)));
            bits.push((TANK, 0, 1, cfg.drone_tank));
            for (kind, block) in [
                (DEFENDER, "DefGenerator"),
                (DROID, "RepairRobot"),
                (HOOK, "CargoHook"),
            ] {
                let level = r.int(1, top);
                bits.push((kind, 0, level, size(r, avg(self, block, 40.0))));
            }
            bits.push(weapon(self, r));
            let skill_top = rd(remap(
                tu,
                cfg.drone_low_tech,
                cfg.drone_high_tech,
                0.0,
                cfg.drone_skill,
            ));
            let mut sk = [0u8; 3];
            for x in &mut sk {
                *x = r.int(0, skill_top).clamp(0, 255) as u8;
            }
            (hull, bits, Some(sk))
        }
    }
}

impl Host<'_> {
    /// Функции, у которых неверный вызов — исключение скрипта, а не пропуск;
    /// `None` — вызов не отсюда.
    pub(super) fn strict_api(&mut self, name: &str, a: &[Value]) -> Option<Result<Value, String>> {
        if name == "UselessItemCreate" {
            return Some(self.create_useless_item(a));
        }
        let few = match name {
            "ShipJoin" | "TransferShip" | "BuildRuins" => a.len() < 2,
            // Остальное — в таблице ниже ([`Self::tutorial_api`]).
            "ShipSetPartner" if a.len() == 3 => return None,
            "ShipSetPartner" => true,
            "ShipCanJump" => false,
            _ => return None,
        };
        if few {
            return Some(Err(format!("Error.Script {name}")));
        }
        Some(match name {
            "ShipJoin" => self.ship_join(a).map(|()| Value::Empty),
            "TransferShip" => self.transfer_call(a),
            "ShipCanJump" => self.can_jump(a).map(|r| Value::Int(i32::from(r))),
            _ => Ok(self.build_ruins(a)),
        })
    }

    fn create_useless_item(&mut self, a: &[Value]) -> Result<Value, String> {
        let bad = || "Error.Script UselessItemCreate: неверный предмет или место".to_owned();
        let cfg = text(a.first());
        let i = a
            .get(1)
            .and_then(|v| Self::obj(v, REF_SITEM))
            .ok_or_else(bad)? as usize;
        if self.rec().is_none_or(|rec| i >= rec.items.len()) {
            return Err(bad());
        }
        if let Some(k) = a.get(2).and_then(|v| Self::obj(v, REF_PLACE))
            && self
                .w
                .place_def(self.script, k as usize)
                .is_some_and(|p| matches!(p.kind, 2 | 4))
        {
            return Err(bad());
        }
        let place = a.get(2).and_then(|v| match v {
            Value::Dword(x) if x & REF_MASK == REF_PLACE => {
                let k = (x & !REF_MASK) as usize;
                let r = self.w.place_def(self.script, k).map_or(0, |p| p.radius);
                self.place_pos(k).map(|p| (p, r))
            }
            v => self.position(v).map(|p| ((p.0, p.1, p.2), 0)),
        });
        let ((star, x, y), radius) = place.ok_or_else(bad)?;
        if !self.w.stars.contains_key(&star) {
            return Err(bad());
        }
        let id = self.w.ai.next_item_id;
        self.w.ai.next_item_id = id.checked_add(1).ok_or_else(bad)?;
        let seed = self.w.stars.get(&star).map_or(0, |s| s.seed) as u32;
        let deg = f64::from(id.wrapping_mul(seed) % 360);
        let (x, y) = (
            x + deg.to_radians().sin() * f64::from(radius),
            y - deg.to_radians().cos() * f64::from(radius),
        );
        let it = crate::look::SpaceItem {
            id,
            kind: USELESS,
            x,
            y,
            size: 1,
            owner: 6,
            count: 1,
            config_name: cfg.clone(),
            ..crate::look::SpaceItem::default()
        };
        if let Some(st) = self.w.stars.get_mut(&star) {
            st.items.push(it);
        }
        if let Some(rec) = self.w.ai.scripts.scripts.get_mut(self.script)
            && let Some(r) = rec.items.get_mut(i)
        {
            r.id = id;
            r.name = cfg;
        }
        Ok(Value::Empty)
    }

    /// `TransferShip(корабль, куда)`: корабль 0 или `куда` 0 — ничего; не звезда, не планета и не корабль — исключение.
    fn transfer_call(&mut self, a: &[Value]) -> Result<Value, String> {
        let ship = Self::ship_arg(a, 0).filter(|&id| id != 0);
        if let Some(id) = ship.filter(|_| a[1].as_i64() != 0) {
            if ![REF_STAR, REF_PLANET, REF_SHIP]
                .iter()
                .any(|&k| Self::obj(&a[1], k).is_some())
            {
                return Err("Error.Script TransferShip - invalid destination".into());
            }
            self.w.transfer_ship(id, &a[1]);
        }
        Ok(Value::Empty)
    }

    /// `BuildRuins(звезда, вид)`: вид — младший байт целого, вне 6…13 — 0; звезда 0 — итог пуст.
    fn build_ruins(&mut self, a: &[Value]) -> Value {
        let Some(z) = Self::obj(&a[0], REF_STAR).filter(|z| self.w.stars.contains_key(z)) else {
            return Value::Empty;
        };
        let kind = mv_script::run::to_int(&a[1]) as u8;
        if !(6..=13).contains(&kind) {
            return Value::Dword(0);
        }
        let player = super::script_player(self.w)
            .and_then(|p| self.w.ships.get(&p))
            .map_or(z, |s| s.star);
        ship_ref(self.w.script_station(kind, z, player))
    }
}

impl World {
    /// `TransferShip`: из гарнизона в список звезды, даже если цель —
    /// своя планета. В конец списка и при той же звезде. Координаты меняет `ShipSetCoords`.
    pub(crate) fn transfer_ship(&mut self, id: ShipId, to: &Value) {
        let (star, planet, dock) = match to {
            Value::Dword(v) if v & REF_MASK == REF_STAR => {
                let star = v & !REF_MASK;
                if !self.stars.contains_key(&star) {
                    return;
                }
                (star, None, None)
            }
            Value::Dword(v) if v & REF_MASK == REF_PLANET => {
                let Some(p) = self.planets.get(&(v & !REF_MASK)) else {
                    return;
                };
                (p.star, Some(p.id), None)
            }
            Value::Dword(v) if v & REF_MASK == REF_SHIP => {
                let Some(st) = self.ships.get(&(v & !REF_MASK)) else {
                    return;
                };
                (st.star, None, Some(st.id))
            }
            _ => return,
        };
        if !self.ships.contains_key(&id) {
            let Some(pid) = self
                .garrison
                .iter()
                .find_map(|(&pid, g)| g.iter().any(|s| s.id == id).then_some(pid))
            else {
                return;
            };
            let Some(s) = crate::ai::galaxy::take_from_garrison(self, pid, id) else {
                return;
            };
            self.ships.insert(id, s);
        }
        let s = self.ships.get_mut(&id).expect("корабль в списке");
        s.list_pos = self.next_list_pos;
        self.next_list_pos += 1;
        // Прежнее место: планета — у рейнджера, пирата, военного и
        // транспорта; без планеты станция — у рейнджера.
        let label = s.look.label;
        if let Some(p) = s.planet {
            if [LABEL_RANGER, LABEL_PIRATE, LABEL_MILITARY, LABEL_TRANSPORT].contains(&label) {
                s.ai.last_planet = p;
            }
        } else if let Some(st) = s.docked.filter(|_| label == LABEL_RANGER) {
            s.ai.last_station = st;
        }
        s.star = star;
        s.hyper = false;
        s.planet = planet;
        s.docked = dock;
        // Приказ снимается целиком и под замком скрипта, сам замок остаётся.
        s.order = Order::none();
        s.ai.absolute = false;
        // Игрок оказался на планете или у станции — сетка магазина нового места строится сразу, и
        // первое открытие его экрана запуска со входом 0 не повторяет.
        if (planet.is_some() || dock.is_some()) && self.is_player_ship(&self.ships[&id]) {
            self.mark_visit(id);
            let _ = self.shop_open(id);
        }
    }
}
