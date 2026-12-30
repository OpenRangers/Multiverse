use super::rng::ShipRng;
use super::shop::Seller;
use super::trade::{self, Trade};
use super::view::*;
use crate::aidata::AiItem;
use crate::countables::{COUNTABLE, PROTOPLASM};
use crate::drone_gear::Drop;
use crate::econ::rd;
use crate::model::*;

/// Итог сброса: корабль после него и выброшенное (точка назначения — в `AiItem`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overload {
    pub equipment: Vec<GearItem>,
    pub artifacts: Vec<GearItem>,
    pub cargo: [crate::model::CargoSlot; 8],
    pub weight: u32,
    pub dropped: Vec<u32>,
    pub star: StarId,
    /// Следующий номер предмета галактики после сброса.
    pub next_id: u32,
    /// Выброшенное: предмет звезды (в точке назначения) и запись снаряжения (у товара — нет).
    pub thrown: Vec<(AiItem, Option<GearItem>)>,
    /// Номера выброшенных, которые к своему выбросу были надеты: событие 45 перед 33.
    pub taken_off: Vec<u32>,
    /// Исходный и новый номера разделённых стопок для привязки к скрипту до события 33.
    pub splits: Vec<(u32, u32)>,
    /// Снимок снят после дроида: износ за сутки в нём уже есть, при записи итога его не вычитать ещё раз.
    pub worn: bool,
}

/// Сброс при перегрузе корабля `s` в обычном космосе; `next_id` — следующий номер предмета галактики. `None` —
/// перегруза нет или сбросить нечего (тяг тоже нет).
pub fn shed(v: &View, s: &Ship, rng: &mut ShipRng, next_id: u32) -> Option<Overload> {
    if s.ai.drone.is_some() || s.player.is_some() {
        return None;
    }
    shed_any(v, s, rng, next_id)
}

/// Рынок места посадки, включая рынок станции без окна торговли.
fn landed_market<'a>(v: &'a View, s: &Ship) -> Option<Seller<'a>> {
    if let Some(id) = s.planet {
        return v.w.planets.get(&id).map(Seller::Planet);
    }
    let station = v.ship(s.docked?)?;
    ((6..=13).contains(&station.ship_type) && station.market.is_some())
        .then_some(Seller::Station(station))
}

/// Продажа оставшегося перегруза товаров после оптимизации трюма.
pub(crate) fn sell_remaining_goods(v: &View, s: &Ship, prev: Option<&Trade>) -> Option<Trade> {
    trade::sell_overload(v, s, Some(landed_market(v, s)?), prev)
}

/// Общий сброс на посадке: тот же выбор, что в космосе, с продажей на месте.
/// Запись торговли нужна только если продан товар. Деньги и трюм уже записаны в корабль.
pub(crate) fn sell_landed(v: &View, s: &mut Ship, prev: Option<&Trade>) -> Option<Trade> {
    let seller = landed_market(v, s)?;
    sell_at(v, s, seller, prev)
}

/// Явное место продажи для гарнизона, чья планета в это время считается на копии.
pub(super) fn sell_at(
    v: &View,
    s: &mut Ship,
    seller: Seller,
    prev: Option<&Trade>,
) -> Option<Trade> {
    let (planet, station, market) = match seller {
        Seller::Planet(p) => (p.id, None, &p.econ.market),
        Seller::Station(st) => (0, Some(st.id), st.market.as_ref()?),
    };
    let mut stock = prev.map_or([0; crate::econ::GOODS], |trade| trade.stock);
    let mut deals = prev.map_or([0; 2], |trade| trade.deals);
    let mut log = prev.map_or_else(Vec::new, |trade| trade.log.clone());
    let mut sold_goods = false;
    loop {
        let lack = -super::items::free_space(s);
        if lack <= 0 {
            break;
        }
        let Some(drop) = landed_pick(v, s, lack) else {
            s.ai.to_destroy |=
                crate::death::stalled_at_dock(v.w.rules.balance.aftermath.idle_days, s);
            break;
        };
        let skill = super::buy::skill(v, s, 3);
        let revenue = match drop {
            Drop::Goods(g, n) => {
                let price = trade::sale_price_with(
                    &v.w.rules.balance.factors,
                    &market[g],
                    trade::trade_level(v, s),
                );
                let c = &mut s.ai.cargo[g];
                let keep = f64::from(c.count - n) / f64::from(c.count);
                c.count -= n;
                c.cost = (f64::from(c.cost) * keep).round_ties_even() as i32;
                c.paid = (f64::from(c.paid) * keep).round_ties_even() as u32;
                s.gear.cargo = s.gear.cargo.saturating_sub(n);
                stock[g] = stock[g].saturating_add(n as i32);
                deals[1] = deals[1].saturating_add(1);
                sold_goods = true;
                let sum = price * i64::from(n);
                log.push(trade::GoodsDeal {
                    kind: g as u8,
                    sold: true,
                    n,
                    sum,
                });
                sum
            }
            Drop::Art(i) => super::buy::residual_with(
                &v.w.rules.balance.factors,
                &s.gear.artifacts.remove(i),
                skill,
            ),
            Drop::Item(i) => {
                if s.gear.equipment[i].kind == PROTOPLASM && surrender_instead_of_sell(v, s) {
                    super::buy::surrender_nodes(v, s);
                    continue;
                }
                super::buy::residual_with(
                    &v.w.rules.balance.factors,
                    &s.gear.equipment.remove(i),
                    skill,
                )
            }
        };
        s.ai.money = (i64::from(s.ai.money) + revenue).min(i64::from(u32::MAX)) as u32;
        s.ai.speed_recalc = true;
    }
    sold_goods.then(|| Trade {
        planet,
        station,
        cargo: s.ai.cargo,
        money: s.ai.money,
        weight: s.gear.cargo,
        stock,
        deals,
        illegal: prev.map_or_else(Vec::new, |trade| trade.illegal.clone()),
        log,
    })
}

fn surrender_instead_of_sell(v: &View, s: &Ship) -> bool {
    s.ai.no_player_days > v.w.rules.balance.on_ground.alone
        || (s.look.label == LABEL_MILITARY && s.ai.sub_kind == 1)
        || (s.look.label == LABEL_RANGER
            && s.planet.is_none()
            && s.docked.is_some_and(|id| v.w.station_kind(id) == "RC"))
}

pub(crate) fn landed_pick(v: &View, s: &Ship, lack: i32) -> Option<Drop> {
    if !s.ai.no_drop {
        return v.w.overload_pick(s, lack);
    }
    // Запрет выброса на посадке оставляет продажу товара и запасную проверку тяжёлого орудия или захвата.
    let prices = v.w.price_bounds();
    if let Some(g) = (0..crate::econ::GOODS)
        .filter(|&g| s.ai.cargo[g].count > 0)
        .min_by_key(|&g| prices[g].mid)
    {
        return Some(Drop::Goods(g, (lack as u32).min(s.ai.cargo[g].count)));
    }
    let hull_weight = v.hull_points(s).map_or(0, |(w, _)| w);
    s.gear
        .equipment
        .iter()
        .enumerate()
        .skip(1)
        .find_map(|(i, item)| {
            let heavy =
                f64::from(item.size) > v.w.rules.balance.conduct.heavy * f64::from(hull_weight);
            let weapon =
                (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&item.kind);
            (!item.no_drop && heavy && (weapon || item.kind == HOOK)).then_some(Drop::Item(i))
        })
}

/// Сброс лишнего у любого корабля, игрока тоже: только в обычном космосе, не
/// станция, без «запрета выброса».
pub fn shed_any(v: &View, s: &Ship, rng: &mut ShipRng, next_id: u32) -> Option<Overload> {
    if !v.in_space(s) || s.is_station() || s.ai.no_drop {
        return None;
    }
    let mut c = s.clone();
    let mut next = next_id;
    let mut thrown: Vec<(AiItem, Option<GearItem>)> = Vec::new();
    let mut taken_off = Vec::new();
    let mut splits = Vec::new();
    let nodes_dom = c.look.label == LABEL_DOMINATOR && c.ai.nodes > 0;
    for _ in 0..64 {
        let lack = -super::items::free_space(&c);
        if lack <= 0 {
            break;
        }
        let Some(d) = v.w.overload_pick(&c, lack) else {
            break;
        };
        let (mut item, gear) = match d {
            Drop::Goods(g, n) => {
                let cg = &mut c.ai.cargo[g];
                let have = cg.count.max(1);
                let price = rd(f64::from(cg.cost) / f64::from(have) * f64::from(n));
                if n >= cg.count {
                    cg.count = 0;
                    cg.cost = 0;
                } else {
                    cg.cost = cg.cost.wrapping_sub(price);
                    cg.count -= n;
                }
                c.gear.cargo = c.gear.cargo.saturating_sub(n);
                let id = next;
                next = next.wrapping_add(1);
                let item = AiItem {
                    id,
                    kind: g as u8,
                    x: 0.0,
                    y: 0.0,
                    size: n as i32,
                    price: price.max(0),
                    count: n as i32,
                };
                (item, None)
            }
            Drop::Art(i) => {
                let mut it = c.gear.artifacts.remove(i);
                if std::mem::replace(&mut it.installed, false) {
                    taken_off.push(it.id);
                }
                (gear_item(&it), Some(it))
            }
            Drop::Item(i) => {
                let free = -lack;
                let it = &mut c.gear.equipment[i];
                let stack = matches!(it.kind, PROTOPLASM | COUNTABLE) && it.size + free > 0;
                let mut out = if stack {
                    let unit = v.w.unit_size(it);
                    let part = crate::countables::split(it, lack, unit, next);
                    splits.push((it.id, part.id));
                    next = next.wrapping_add(1);
                    part
                } else {
                    c.gear.equipment.remove(i)
                };
                if std::mem::replace(&mut out.installed, false) && !stack {
                    taken_off.push(out.id);
                }
                out.target = (0, 0);
                (gear_item(&out), Some(out))
            }
        };
        let (x, y) = super::extort::drop_point(v, &c, rng);
        (item.x, item.y) = (x, y);
        if !nodes_dom {
            c.ai.dropped.push(item.id);
        }
        thrown.push((item, gear));
    }
    if thrown.is_empty() {
        return None;
    }
    let gear = c.gear.into_owned();
    Some(Overload {
        equipment: gear.equipment,
        artifacts: gear.artifacts,
        cargo: c.ai.cargo,
        weight: gear.cargo,
        dropped: c.ai.dropped,
        star: c.star,
        next_id: next,
        thrown,
        taken_off,
        splits,
        worn: false,
    })
}

/// Сброс груза в страхе: товар к сумме `goal` по правилу сброса, каждая стопка — новый номер и точка разлёта из генератора корабля, как
/// при перегрузе. `None` — сбрасывать нечего.
pub fn dump_cargo(
    v: &View,
    s: &Ship,
    rng: &mut ShipRng,
    next_id: u32,
    goal: f64,
) -> Option<Overload> {
    if !v.in_space(s) || s.ai.no_drop {
        return None;
    }
    let mut c = s.clone();
    let mut next = next_id;
    let mut thrown: Vec<(AiItem, Option<GearItem>)> = Vec::new();
    for (g, n) in
        crate::death::cargo_dump_with(&v.w.rules.balance, &v.w.goods_mid(), &c.ai.cargo, goal)
    {
        let cg = &mut c.ai.cargo[usize::from(g)];
        let have = cg.count.max(1);
        let price = rd(f64::from(cg.cost) / f64::from(have) * f64::from(n));
        if n >= cg.count {
            cg.count = 0;
            cg.cost = 0;
        } else {
            cg.cost = cg.cost.wrapping_sub(price);
            cg.count -= n;
        }
        c.gear.cargo = c.gear.cargo.saturating_sub(n);
        let id = next;
        next = next.wrapping_add(1);
        let (x, y) = super::extort::drop_point(v, &c, rng);
        c.ai.dropped.push(id);
        thrown.push((
            AiItem {
                id,
                kind: g,
                x,
                y,
                size: n as i32,
                price: price.max(0),
                count: n as i32,
            },
            None,
        ));
    }
    if thrown.is_empty() {
        return None;
    }
    let gear = c.gear.into_owned();
    Some(Overload {
        equipment: gear.equipment,
        artifacts: gear.artifacts,
        cargo: c.ai.cargo,
        weight: gear.cargo,
        dropped: c.ai.dropped,
        star: c.star,
        next_id: next,
        thrown,
        taken_off: Vec::new(),
        splits: Vec::new(),
        worn: true,
    })
}

/// Предмет звезды для снаряжения или артефакта.
pub(crate) fn gear_item(it: &GearItem) -> AiItem {
    AiItem {
        id: it.id,
        kind: it.kind,
        x: 0.0,
        y: 0.0,
        size: it.size,
        price: it.price,
        count: if crate::countables::is_stack(it.kind) {
            it.stack_n()
        } else {
            // Сейв хранит число только у стопок.
            0
        },
    }
}

impl Overload {
    /// Выброшенное раньше (`before`) в те же сутки — впереди своего.
    pub(crate) fn after(&mut self, mut before: Overload) {
        before.thrown.append(&mut self.thrown);
        self.thrown = before.thrown;
        before.taken_off.append(&mut self.taken_off);
        self.taken_off = before.taken_off;
        before.splits.append(&mut self.splits);
        self.splits = before.splits;
    }

    /// Записать в корабль.
    pub fn apply(&self, s: &mut Ship) {
        s.gear.equipment = self.equipment.clone();
        s.gear.artifacts = self.artifacts.clone();
        s.ai.cargo = self.cargo;
        s.gear.cargo = self.weight;
        s.ai.dropped = self.dropped.clone();
        s.ai.speed_recalc = true;
    }
}
