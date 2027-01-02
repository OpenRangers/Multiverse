use super::api_more::REF_HOLE;
use super::{Host, REF_ITEM, REF_PLANET, REF_SHIP, REF_STAR};
use crate::ai::view::{LABEL_DOMINATOR, OWNER_DOMINATORS, SIDE_COALITION, SIDE_DOMINATORS, View};
use crate::econ::rd;
use crate::model::*;
use mv_script::Value;
use mv_script::value::Var;

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

/// Ссылка или номер объекта вида `kind` (`ref` из массива скрипта: ссылка или голое число).
fn ref_or_id(v: &Value, kind: u32) -> Option<u32> {
    match v {
        Value::Dword(x) if x & 0xF000_0000 == kind => Some(x & 0x0FFF_FFFF),
        Value::Dword(x) if x & 0xF000_0000 == 0 => Some(*x),
        Value::Int(x) => u32::try_from(*x).ok(),
        _ => None,
    }
}

/// Элементы массива-аргумента (не массив — пусто).
fn items(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Array(a)) => a.items().iter().map(|x| x.value.share()).collect(),
        _ => Vec::new(),
    }
}

/// Массив из значений; пусто — один пустой элемент.
fn array_of(list: Vec<Value>) -> Value {
    let list = if list.is_empty() {
        vec![Value::Empty]
    } else {
        list
    };
    Value::Array(
        list.into_iter()
            .map(|value| Var {
                name: String::new(),
                value,
            })
            .collect(),
    )
}

impl Host<'_> {
    pub(super) fn api_places(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "BuildListOfQuestPossibleLocations" => self.quest_locations(a),
            "StarListToTransitPlanetList" => self.transit_planets(a),
            "StarListToPlanetList" => self.race_planets(a),
            "ShipGoods" => self.ship_goods(a),
            "ShipJoinsClan" => self.joins_clan(a),
            "ShipDestroyType" => {
                if a.len() != 1 {
                    return Some(Err("Error.Script ShipDestroyType: ровно 1 аргумент".into()));
                }
                if a[0].as_i64() == 1 {
                    let bosses = self.w.ai.bosses;
                    let list: Vec<ShipId> = self
                        .w
                        .ships
                        .values()
                        .filter(|s| {
                            crate::combat::dom_series(s) == Some(0)
                                && !bosses.contains(&s.id)
                                && !self.w.own_script_faction(s.id)
                        })
                        .map(|s| s.id)
                        .collect();
                    // Признак «к уничтожению»: гибель в очереди на четверти ближайших суток звезды — без выпадения, наград и отношений.
                    for id in &list {
                        if let Some(s) = self.w.ships.get_mut(id) {
                            s.ai.to_destroy = true;
                        }
                    }
                    self.log(format!("ShipDestroyType(1): к уничтожению {}", list.len()));
                }
                Ok(Value::Empty)
            }
            "OrderJumpHole" => self.order_jump_hole(a),
            "ExtremalTakeOff" => {
                if let Some(owner) = super::script_player(self.w) {
                    self.w
                        .script_requests
                        .push(super::requests::Request::TakeOff(owner));
                }
                Ok(Value::Empty)
            }
            "ItemDestroy" => {
                let Some(v) = a.first() else {
                    return Some(Err(few(name)));
                };
                let id = match v {
                    Value::Dword(x) if x & super::REF_MASK == super::tutorial::REF_SITEM => {
                        self.script_item_id(Some(v)).map(|x| x.1)
                    }
                    _ => Self::obj(v, REF_ITEM),
                };
                let Some(it) = id.filter(|&i| i != 0).and_then(|id| self.item_mut(id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = it.destroy;
                if let Some(x) = a.get(1) {
                    it.destroy = x.as_i64() as i32;
                }
                Ok(Value::Int(old))
            }
            _ => return None,
        })
    }

    /// Массив-аргумент 0 должен быть пустым или массивом.
    fn array_arg(a: &[Value], name: &str) -> Result<(), String> {
        match a.first() {
            None => Err(few(name)),
            Some(Value::Empty | Value::Array(_)) => Ok(()),
            Some(_) => Err(format!("{name}: аргумент 1 — не массив")),
        }
    }

    /// `BuildListOfQuestPossibleLocations(массив, звезда, мин, макс[, исключить…])`: звёзды по возрастанию
    /// округлённого расстояния, пока не дальше `макс`; не ближе `мин`, коалиции без своей фракции, без боя, не цель
    /// Келлера, созвездие видимо, не в исключениях; затем убираются звёзды с доминаторами и цели доминаторов
    /// (приказ «к звезде» у доминаторов звёзд под доминаторами). Итог — число, массив — звёзды.
    fn quest_locations(&mut self, a: &[Value]) -> Res {
        let name = "BuildListOfQuestPossibleLocations";
        Self::array_arg(a, name)?;
        if a.len() < 4 {
            return Err(few(name));
        }
        let Some(from) = Self::obj(&a[1], REF_STAR).filter(|s| self.w.stars.contains_key(s)) else {
            self.w.script_out.push((0, array_of(Vec::new())));
            return Ok(Value::Int(0));
        };
        let (lo, hi) = (a[2].as_i64(), a[3].as_i64());
        let skip: Vec<u32> = a[4..]
            .iter()
            .filter_map(|v| ref_or_id(v, REF_STAR))
            .collect();
        let w = &*self.w;
        let v = View::new(w);
        // Созвездие открыто на карте игрока скрипта.
        let me = super::script_player(w);
        let visible = |c: u32| w.sector_open_for(me, c);
        let mut out = Vec::new();
        for s in v.stars_by_dist(from).into_iter().skip(1) {
            let d = v.dist_round(from, s);
            if d > hi {
                break;
            }
            let st = &w.stars[&s];
            if d >= lo
                && st.ai.control[0] == SIDE_COALITION
                && !st.ai.faction
                && !st.ai.battle
                && (w.ai.keller_star == 0 || s != w.ai.keller_star)
                && visible(st.ai.constellation)
                && !skip.contains(&s)
            {
                out.push(s);
            }
        }
        let doms = |s: &Ship| s.look.label == LABEL_DOMINATOR && s.owner == OWNER_DOMINATORS;
        let mut targets: Vec<StarId> = Vec::new();
        for s in w.ships.values().filter(|s| doms(s)) {
            out.retain(|x| *x != s.star);
            let under = w
                .stars
                .get(&s.star)
                .is_some_and(|st| st.ai.control[0] == SIDE_DOMINATORS);
            if under && s.order.kind == OrderKind::Jump {
                targets.push(s.order.obj);
            }
        }
        out.retain(|x| !targets.contains(x));
        let n = out.len() as i32;
        let list = out
            .into_iter()
            .map(|s| Value::Dword(REF_STAR | s))
            .collect();
        self.w.script_out.push((0, array_of(list)));
        Ok(Value::Int(n))
    }

    /// `StarListToTransitPlanetList(массив, откуда, куда, запас[, w0…w4[, исключённые, штраф%]])`: звёзды
    /// массива — в лучшие планеты «по пути»: крюк `|з − куда| + |з − откуда| − D + 10` (слагаемые округлены), оценка
    /// планеты с владельцем 0…4 `крюк · w / 100` (исключённые — ещё `· штраф / 100`), лучшая — наименьшая в `(0, 10 +
    /// запас]`; звёзды `откуда`, `куда` и без планеты удаляются; сортировка по возрастанию оценки.
    fn transit_planets(&mut self, a: &[Value]) -> Res {
        let name = "StarListToTransitPlanetList";
        Self::array_arg(a, name)?;
        if a.len() < 4 {
            return Err(few(name));
        }
        let star = |v: &Value| Self::obj(v, REF_STAR).filter(|s| self.w.stars.contains_key(s));
        let (Some(from), Some(to)) = (star(&a[1]), star(&a[2])) else {
            self.w.script_out.push((0, array_of(Vec::new())));
            return Ok(Value::Int(0));
        };
        let limit = self.w.rules.balance.scenarios.detour + a[3].as_f64();
        let wt: [f64; 5] = std::array::from_fn(|i| a.get(4 + i).map_or(100.0, Value::as_f64));
        let excluded: Vec<u32> = items(a.get(9))
            .iter()
            .filter_map(|v| ref_or_id(v, REF_PLANET))
            .collect();
        let fine = a.get(10).map_or(100.0, Value::as_f64);
        let w = &*self.w;
        let v = View::new(w);
        let dist = |x: StarId, y: StarId| if x == y { 0 } else { v.dist_round(x, y) };
        let direct = dist(from, to);
        let mut best: Vec<(f64, PlanetId)> = Vec::new();
        for s in items(a.first())
            .iter()
            .filter_map(|x| ref_or_id(x, REF_STAR))
        {
            if s == from || s == to || !w.stars.contains_key(&s) {
                continue;
            }
            let hook =
                (dist(s, to) + dist(s, from) - direct) as f64 + w.rules.balance.scenarios.detour;
            let mut pick: Option<(f64, PlanetId)> = None;
            for p in w.stars[&s]
                .planets
                .iter()
                .filter_map(|id| w.planets.get(id))
            {
                let Some(k) = usize::try_from(p.owner).ok().filter(|k| *k < 5) else {
                    continue;
                };
                let mut est = hook * wt[k] / 100.0;
                if excluded.contains(&p.id) {
                    est = est * fine / 100.0;
                }
                if est > 0.0 && est <= limit && pick.is_none_or(|b| est < b.0) {
                    pick = Some((est, p.id));
                }
            }
            if let Some(b) = pick {
                best.push(b);
            }
        }
        // Пузырёк по возрастанию (равные — прежний порядок): устойчивая сортировка.
        best.sort_by(|x, y| x.0.total_cmp(&y.0));
        let n = best.len() as i32;
        let list = best
            .into_iter()
            .map(|b| Value::Dword(REF_PLANET | b.1))
            .collect();
        self.w.script_out.push((0, array_of(list)));
        Ok(Value::Int(n))
    }

    /// `StarListToPlanetList(звёзды, в0, в1, в2, в3, в4[, посещённые[, штраф%]])`: у каждой звезды — планета с
    /// владельцем 0…4 (не раса жителей) и наибольшим весом (> 0, при равных — первая), нет — звезда удаляется; оценка —
    /// расстояние до ближней звезды доминаторов или своей фракции (нет — 1) · вес, за каждое совпадение в «посещённых» —
    /// `· штраф / 100` (без штрафа — 0); веса и штраф — целые; сортировка по убыванию оценки.
    fn race_planets(&mut self, a: &[Value]) -> Res {
        let name = "StarListToPlanetList";
        Self::array_arg(a, name)?;
        if a.len() < 6 {
            return Err(few(name));
        }
        let wt: [f64; 5] = std::array::from_fn(|i| a[1 + i].as_i64() as f64);
        let visited: Vec<u32> = items(a.get(6))
            .iter()
            .filter_map(|v| ref_or_id(v, REF_STAR))
            .collect();
        let fine = a.get(7).map_or(0, Value::as_i64) as f64;
        let w = &*self.w;
        let v = View::new(w);
        let enemy = |st: &crate::model::Star| st.ai.control[0] == SIDE_DOMINATORS || st.ai.faction;
        let mut best: Vec<(f64, PlanetId)> = Vec::new();
        for s in items(a.first())
            .iter()
            .filter_map(|x| ref_or_id(x, REF_STAR))
        {
            let Some(st) = w.stars.get(&s) else {
                continue;
            };
            let mut pick: Option<(f64, PlanetId)> = None;
            for p in st.planets.iter().filter_map(|id| w.planets.get(id)) {
                let Some(k) = usize::try_from(p.owner).ok().filter(|k| *k < 5) else {
                    continue;
                };
                if wt[k] <= 0.0 {
                    continue;
                }
                if pick.is_none_or(|b| wt[k] > b.0) {
                    pick = Some((wt[k], p.id));
                }
            }
            let Some((weight, pid)) = pick else {
                continue;
            };
            let d = v
                .stars_by_dist(s)
                .into_iter()
                .find(|x| w.stars.get(x).is_some_and(enemy))
                .map_or(1, |x| if x == s { 0 } else { v.dist_round(s, x) });
            let mut est = d as f64 * weight;
            for _ in visited.iter().filter(|x| **x == s) {
                est = est * fine / 100.0;
            }
            best.push((est, pid));
        }
        best.sort_by(|x, y| y.0.total_cmp(&x.0));
        let n = best.len() as i32;
        let list = best
            .into_iter()
            .map(|b| Value::Dword(REF_PLANET | b.1))
            .collect();
        self.w.script_out.push((0, array_of(list)));
        Ok(Value::Int(n))
    }

    /// `ShipGoods(к, товар, n[, цена])`: `n` не ниже `−количество`; цена — своя, при `n` > 0 — `n ·` текущая средняя
    /// цена галактики, иначе `Round(n · сумма / количество)` (пустой трюм — 0); количество += `n`, сумма += цена.
    fn ship_goods(&mut self, a: &[Value]) -> Res {
        if a.len() < 3 {
            return Err(few("ShipGoods"));
        }
        let Some(k) = usize::try_from(a[1].as_i64()).ok().filter(|k| *k < 8) else {
            return Ok(Value::Empty);
        };
        let mid = i64::from(self.w.price_bounds()[k].mid);
        let Some(s) = Self::obj(&a[0], REF_SHIP).and_then(|id| self.w.ships.get_mut(&id)) else {
            return Err("ShipGoods: обращение к пустому".into());
        };
        let requested = a[2].as_i64();
        let n = super::cargo_delta(s, k, requested);
        if n == 0 && requested != 0 {
            return Ok(Value::Empty);
        }
        let c = &mut s.ai.cargo[k];
        let count = i64::from(c.count);
        let price = match a.get(3) {
            Some(p) => p.as_i64(),
            // Произведение — 32 бита со знаком, с переполнением.
            None if n > 0 => i64::from((n as i32).wrapping_mul(mid as i32)),
            None if count == 0 => 0,
            None => i64::from(rd(n as f64 * f64::from(c.cost) / count as f64)),
        };
        c.count = (count + n).clamp(0, i64::from(u32::MAX)) as u32;
        c.cost = c.cost.wrapping_add(price as i32);
        s.gear.cargo = (i64::from(s.gear.cargo) + n).max(0) as u32;
        Ok(Value::Empty)
    }

    /// `ShipJoinsClan(к)`: владелец := 7; пират не из клана — «пиратов клана» +1, «пиратов из рас» −1; у
    /// игрока — признак «настоящий пират клана». Вместе с игроком
    /// вступает вся партия ([`World::party_joins_clan`]).
    fn joins_clan(&mut self, a: &[Value]) -> Res {
        let v = a.first().ok_or_else(|| few("ShipJoinsClan"))?;
        let s = Self::obj(v, REF_SHIP)
            .and_then(|id| self.w.ships.get_mut(&id))
            .ok_or_else(|| "ShipJoinsClan: обращение к пустому".to_string())?;
        let (was, id) = (s.owner, s.id);
        s.owner = crate::ai::view::OWNER_PIRATES;
        let human = s.human || s.player.is_some();
        if human {
            s.ai.true_clan = true;
        }
        let pirate = !s.human && s.look.label == crate::ai::view::LABEL_PIRATE;
        if pirate && was != crate::ai::view::OWNER_PIRATES {
            let c = &mut self.w.ai.pirate_counts;
            c[1] += 1;
            c[0] = c[0].saturating_sub(1);
        }
        if human {
            self.w.party_joins_clan(id);
        }
        Ok(Value::Empty)
    }

    /// `OrderJumpHole(к, дыра[, абс])`: обе не 0 — приказ «в дыру» к её концу в звезде корабля; абсолютный —
    /// по `абс`.
    fn order_jump_hole(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err(few("OrderJumpHole"));
        }
        let (Some(sid), Some(hid)) = (Self::obj(&a[0], REF_SHIP), Self::obj(&a[1], REF_HOLE))
        else {
            return Ok(Value::Empty);
        };
        let (Some(s), Some(h)) = (self.w.ships.get(&sid), self.w.holes.get(&hid)) else {
            return Ok(Value::Empty);
        };
        let (x, y) = if h.side_in(s.star) == 0 {
            (h.x1, h.y1)
        } else {
            (h.x2, h.y2)
        };
        let order = Order {
            kind: OrderKind::Hole,
            obj: hid,
            x,
            y,
            ..Order::none()
        };
        let abs = a.get(2).is_some_and(Value::truthy);
        // Снимает отложенную цель игрока.
        self.w.follow_targets.remove(&sid);
        if self.w.give_order_unlocked(sid, order)
            && let Some(s) = self.w.ships.get_mut(&sid)
        {
            s.ai.absolute = abs;
        }
        Ok(Value::Empty)
    }
}
