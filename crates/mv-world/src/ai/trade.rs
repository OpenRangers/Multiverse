//! Торговля товарами NPC на планете: транспорты
//! (торговец, лайнер, дипломат) покупают дешёвое и продают выгодное, пираты продают весь груз.
//!
//! Сделка меняет трюм и деньги корабля и количество товара планеты; цены планеты в эти сутки не меняются — их
//! пересчитает суточный шаг рынка по новому количеству. Рейнджеры здесь не торгуют.

use super::items::free_space;
use super::queue::Entry;
use super::rng::ShipRng;
use super::view::*;
use crate::econ::{GOODS, rd};
use crate::model::*;

/// Итог сделок корабля за посадку: новый трюм и деньги корабля, сдвиг количества товаров планеты.
#[derive(Clone, Debug, PartialEq)]
pub struct Trade {
    pub planet: PlanetId,
    /// Сделка со станцией: `stock` — сдвиг рынка этой станции,
    /// а не планеты `planet`.
    pub station: Option<ShipId>,
    /// Трюм по товарам: количество, сумма стоимости, куплено, сумма покупки.
    pub cargo: [crate::model::CargoSlot; GOODS],
    pub money: u32,
    /// Вес товаров в трюме (сумма количеств).
    pub weight: u32,
    /// Изменение количества товара планеты (продано кораблём − куплено им).
    pub stock: [i32; GOODS],
    /// Сделки с местом: покупок и продаж (по товарам) — торговая активность NPC-рейнджера.
    pub deals: [u8; 2],
    /// Незаконные сделки с товаром: суммы `цена · количество` по порядку — продажи
    /// груза, затем покупки. Последствия (отношение планеты, тяга пиратской активности) — у рейнджера, в `stay`.
    pub illegal: Vec<i64>,
    /// Сделки по порядку — для событий 47 и 48.
    pub log: Vec<GoodsDeal>,
}

/// Одна сделка корабля ИИ: товар, продажа (иначе покупка), количество и сумма.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GoodsDeal {
    pub kind: u8,
    pub sold: bool,
    pub n: u32,
    pub sum: i64,
}

/// Доля навыка торговли уровней 0…6, %.
pub(crate) const TRADE_PERCENT: [f64; 7] = [0.0, 8.0, 16.0, 25.0, 33.0, 41.0, 50.0];

/// Навык торговли с поправками здоровья и снаряжения.
pub(crate) fn trade_level(v: &View, s: &Ship) -> usize {
    v.w.trade_skill(s) as usize
}

/// Цена продажи кораблём: `max(1, rd(навык% · (цена_покупки − базовая_продажа)/100 + базовая_продажа))`.
pub fn sale_price(slot: &MarketSlot, level: usize) -> i64 {
    sale_price_with(&Default::default(), slot, level)
}
pub(crate) fn sale_price_with(
    cfg: &crate::balance::Factors,
    slot: &MarketSlot,
    level: usize,
) -> i64 {
    let buy = f64::from(slot.buy.max(1));
    let base = f64::from(slot.sale);
    i64::from(rd(cfg.trade[level.min(6)] * (buy - base) / 100.0 + base).max(1))
}

/// Планета, на которой торгуют: жилая коалиционная (раса 0…4) или пиратская.
pub fn trade_planet(p: &Planet) -> bool {
    coalition(p.owner) || p.owner == OWNER_PIRATES
}

/// Сделки корабля по ходу обхода товаров.
struct Deal {
    trade: Trade,
    money: i64,
    free: i64,
    level: usize,
    /// Законность товаров на этой планете для этого корабля.
    legal: [bool; GOODS],
}

impl Deal {
    fn new(v: &View, s: &Ship, p: &Planet) -> Deal {
        Deal {
            trade: Trade {
                planet: p.id,
                station: None,
                cargo: s.ai.cargo,
                money: s.ai.money,
                weight: s.gear.cargo,
                stock: [0; GOODS],
                deals: [0; 2],
                illegal: Vec::new(),
                log: Vec::new(),
            },
            money: i64::from(s.ai.money),
            free: i64::from(free_space(s)),
            level: trade_level(v, s),
            legal: std::array::from_fn(|k| crate::planetcmd::legal_for(p, k, s)),
        }
    }

    /// Купить `n` единиц товара `k` по цене `price`.
    fn buy(&mut self, k: usize, n: i64, price: i64) {
        if n <= 0 {
            return;
        }
        self.trade.deals[0] = self.trade.deals[0].saturating_add(1);
        if !self.legal[k] {
            self.trade.illegal.push(n * price);
        }
        self.trade.log.push(GoodsDeal {
            kind: k as u8,
            sold: false,
            n: n as u32,
            sum: n * price,
        });
        let c = &mut self.trade.cargo[k];
        c.count += n as u32;
        c.cost = c.cost.wrapping_add((n * price) as i32);
        self.money -= n * price;
        self.free -= n;
        self.trade.weight += n as u32;
        self.trade.stock[k] -= n as i32;
    }

    /// Продать весь груз товара `k` по цене `price`.
    fn sell_all(&mut self, k: usize, price: i64) {
        let n = i64::from(self.trade.cargo[k].count);
        if n <= 0 {
            return;
        }
        self.trade.deals[1] = self.trade.deals[1].saturating_add(1);
        if !self.legal[k] {
            self.trade.illegal.push(n * price);
        }
        self.trade.log.push(GoodsDeal {
            kind: k as u8,
            sold: true,
            n: n as u32,
            sum: n * price,
        });
        self.trade.cargo[k].count = 0;
        self.trade.cargo[k].cost = 0;
        self.money += n * price;
        self.free += n;
        self.trade.weight = self.trade.weight.saturating_sub(n as u32);
        self.trade.stock[k] += n as i32;
    }

    /// Богатство корабля `s` после уже сделанных сделок.
    fn wealth(&self, s: &Ship) -> f64 {
        let cost =
            |c: &[crate::model::CargoSlot; GOODS]| c.iter().map(|c| i64::from(c.cost)).sum::<i64>();
        let things =
            super::items::current_wealth(s) - f64::from(s.ai.money) - cost(&s.ai.cargo) as f64;
        things + (self.money + cost(&self.trade.cargo)) as f64
    }

    fn finish(mut self) -> Option<Trade> {
        if self.trade.stock == [0; GOODS] {
            return None;
        }
        self.trade.money = self.money.clamp(0, i64::from(u32::MAX)) as u32;
        Some(self.trade)
    }
}

/// Сделки посадки идут шагами — продажа перегруза ([`sell_overload`]), потом торговля: итог `next` поверх прежнего `prev`.
/// Сдвиги остатков и записи сделок складываются, трюм и деньги — последние.
pub(super) fn after(prev: Option<Trade>, next: Option<Trade>) -> Option<Trade> {
    let (mut t, n) = match (prev, next) {
        (Some(t), Some(n)) => (t, n),
        (prev, next) => return next.or(prev),
    };
    (t.planet, t.station) = (n.planet, n.station);
    (t.cargo, t.money, t.weight) = (n.cargo, n.money, n.weight);
    for (a, b) in t.stock.iter_mut().zip(n.stock) {
        *a += b;
    }
    for (a, b) in t.deals.iter_mut().zip(n.deals) {
        *a = a.saturating_add(b);
    }
    t.illegal.extend(&n.illegal);
    t.log.extend(&n.log);
    Some(t)
}

/// Товар `k` допустим транспорту подвида `sub`: торговец — все, лайнер — 0, 1, 2, 3, 5, 7,
/// дипломат — 2, 3, 5, 6, 7.
fn allowed(sub: u8, k: usize) -> bool {
    match sub {
        1 => matches!(k, 0 | 1 | 2 | 3 | 5 | 7),
        2 => matches!(k, 2 | 3 | 5 | 6 | 7),
        _ => true,
    }
}

/// Торговля транспорта на планете: по товарам 0…7 — купить
/// `min(⌊деньги/цена⌋, свободное место, количество)`, если товар допустим, на планете есть, цена покупки ниже средней цены
/// галактики и в трюме есть место; иначе продать весь груз товара, если цена продажи выше средней стоимости груза или
/// `U < 0,2` (тяга генератора корабля, только когда продажа не выгодна).
pub fn transport(v: &View, s: &Ship, p: &Planet, rng: &mut ShipRng) -> Option<Trade> {
    let avg = v.w.price_bounds();
    let mut d = Deal::new(v, s, p);
    for (k, (slot, bound)) in p.econ.market.iter().zip(&avg).enumerate() {
        let count = i64::from(v.stock(p, k));
        let price = i64::from(slot.buy.max(1));
        if allowed(s.ai.sub_kind, k) && count > 0 && price < i64::from(bound.mid) && d.free > 0 {
            let n = (d.money / price).min(d.free).min(count);
            d.buy(k, n, price);
        } else if d.trade.cargo[k].count > 0 {
            let c = d.trade.cargo[k];
            let sale = sale_price_with(&v.w.rules.balance.factors, slot, d.level);
            let mean = f64::from(c.cost) / f64::from(c.count);
            if sale as f64 > mean || rng.unit() < v.w.rules.balance.goods_trade.sell {
                d.sell_all(k, sale);
            }
        }
    }
    d.finish()
}

/// Пират продаёт весь груз на планете, без тяг.
pub fn pirate(v: &View, s: &Ship, p: &Planet) -> Option<Trade> {
    let mut d = Deal::new(v, s, p);
    for k in 0..GOODS {
        if d.trade.cargo[k].count > 0 {
            let sale = sale_price_with(&v.w.rules.balance.factors, &p.econ.market[k], d.level);
            d.sell_all(k, sale);
        }
    }
    d.finish()
}

pub fn sell_overload(
    v: &View,
    s: &Ship,
    at: Option<super::shop::Seller>,
    prev: Option<&Trade>,
) -> Option<Trade> {
    let mut free = i64::from(free_space(s));
    if free >= 0 {
        return None;
    }
    let level = trade_level(v, s);
    let (p, st) = match at {
        Some(super::shop::Seller::Planet(p)) => (Some(p), None),
        Some(super::shop::Seller::Station(st)) => (None, st.market.as_ref().map(|m| (st.id, m))),
        None => (None, None),
    };
    let market = p.map(|p| &p.econ.market).or(st.map(|(_, m)| m));
    let mut t = Trade {
        planet: p.map_or_else(|| prev.map_or(0, |t| t.planet), |p| p.id),
        station: st.map(|(id, _)| id),
        cargo: s.ai.cargo,
        money: s.ai.money,
        weight: s.gear.cargo,
        stock: prev.map_or([0; GOODS], |t| t.stock),
        deals: prev.map_or([0; 2], |t| t.deals),
        illegal: prev.map_or_else(Vec::new, |t| t.illegal.clone()),
        log: prev.map_or_else(Vec::new, |t| t.log.clone()),
    };
    let mut money = i64::from(s.ai.money);
    let mut any = false;
    for k in 0..GOODS {
        if free >= 0 {
            break;
        }
        let have = t.cargo[k].count;
        if have == 0 {
            continue;
        }
        let n = (-free).min(i64::from(have)) as u32;
        let keep = f64::from(have - n) / f64::from(have);
        let sum = match market {
            Some(m) => {
                t.stock[k] += n as i32;
                t.deals[1] = t.deals[1].saturating_add(1);
                sale_price_with(&v.w.rules.balance.factors, &m[k], level) * i64::from(n)
            }
            None => i64::from(rd(
                f64::from(t.cargo[k].cost) / f64::from(have) * f64::from(n)
            )),
        };
        money += sum;
        if p.is_some_and(|p| !crate::planetcmd::legal_for(p, k, s)) {
            t.illegal.push(sum);
        }
        t.log.push(GoodsDeal {
            kind: k as u8,
            sold: true,
            n,
            sum,
        });
        t.cargo[k].cost = (f64::from(t.cargo[k].cost) * keep).round_ties_even() as i32;
        t.cargo[k].paid = (f64::from(t.cargo[k].paid) * keep).round_ties_even() as u32;
        t.cargo[k].count -= n;
        t.weight = t.weight.saturating_sub(n);
        free += i64::from(n);
        any = true;
    }
    t.money = money.clamp(0, i64::from(u32::MAX)) as u32;
    any.then_some(t)
}

/// Цена заправки рейнджера до полного бака: `Round(недолив · remap(день; 1000 → 1,
/// 15000 → 10) · Ф(владелец планеты) · k(сложность))`, в одинарной точности. Тот же расчёт — у заправки игрока
/// (`crate::planetcmd`).
pub(crate) fn fuel_cost(w: &World, s: &Ship, p: &Planet) -> i64 {
    fuel_cost_owner(w, s, p.owner)
}

/// Цена заправки при владельце места `owner`.
pub(crate) fn fuel_cost_owner(w: &World, s: &Ship, owner: i32) -> i64 {
    let Some(t) = s
        .gear
        .equipment
        .iter()
        .find(|i| i.kind == crate::speed::TANK && i.installed)
    else {
        return 0;
    };
    fuel_price(w, u32::from(t.cap).saturating_sub(t.fuel), owner)
}

/// Корабль после первой заправки рейнджера на планете: бак полный, если `0 < цена ≤ деньги`;
/// иначе `None` (бак полон, бака нет или денег не хватает — частичной заправки нет). Очередь Б строится после неё (п. 6):
/// дальность прыжка — с полным баком.
pub(crate) fn refueled(w: &World, s: &Ship, p: &Planet) -> Option<Ship> {
    let cost = fuel_cost(w, s, p);
    if cost <= 0 || cost > i64::from(s.ai.money) {
        return None;
    }
    let mut t = s.clone();
    let tank = t
        .gear
        .equipment
        .iter_mut()
        .find(|i| i.kind == crate::speed::TANK && i.installed)?;
    tank.fuel = u32::from(tank.cap);
    Some(t)
}

/// Множители цены топлива в одинарной точности: день, владелец места `Ф`,
/// сложность.
fn fuel_factors(w: &World, owner: i32) -> (f32, f32, f32) {
    let cfg = &w.rules.balance.goods_trade;
    let by_day =
        crate::speed::lerp_clamped(f64::from(w.day), cfg.start, 1.0, cfg.finish, cfg.factor) as f32;
    let by_owner: f32 = match owner {
        0 => cfg.owner0 as f32,
        1 => cfg.owner1 as f32,
        3 => cfg.owner3 as f32,
        4 => cfg.owner4 as f32,
        7 => cfg.owner7 as f32,
        _ => 1.0,
    };
    let by_level = w.rules.balance.difficulty.event(w.ai.difficulty[7]) as f32;
    (by_day, by_owner, by_level)
}

/// Цена `n` единиц топлива при владельце места `owner`:
/// `Round(n · remap(день; 1000 → 1, 15000 → 10) · Ф · k(сложность))`, в одинарной точности.
pub(crate) fn fuel_price(w: &World, n: u32, owner: i32) -> i64 {
    let (by_day, by_owner, by_level) = fuel_factors(w, owner);
    crate::speed::round_even(f64::from(n as f32 * by_day * by_owner * by_level)) as i64
}

/// Цена одной единицы топлива без округления.
pub(crate) fn fuel_unit(w: &World, owner: i32) -> f64 {
    let (by_day, by_owner, by_level) = fuel_factors(w, owner);
    f64::from(by_day * by_owner * by_level)
}

/// Оценка сбыта товара `k` при цене единицы `unit`, 0…100: по очереди Б со второй записи —
/// `remap(цена продажи там / unit; 1 → 0, 1,4 → 100)` в своей звезде и `1 → 0, 2 → 100` в чужой; наибольшая,
/// округлённая.
fn outlet(v: &View, s: &Ship, queue: &[Entry], k: usize, unit: f64, level: usize) -> i64 {
    let cfg = &v.w.rules.balance.goods_trade;
    let mut best = 0i64;
    for e in queue.iter().skip(1) {
        let Some(p) = v.w.planets.get(&e.planet) else {
            continue;
        };
        let x = sale_price_with(&v.w.rules.balance.factors, &p.econ.market[k], level) as f64 / unit;
        let top = if e.star == s.star {
            cfg.local
        } else {
            cfg.remote
        };
        let val = crate::speed::lerp_clamped(x, 1.0, 0.0, top, 100.0);
        if (best as f64) < val {
            best = crate::speed::round_even(val) as i64;
        }
    }
    best
}

/// Сбыт груза рейнджера на планете и вторая заправка: груз товара уходит целиком, если
/// цена продажи выше средней закупочной, или оценка сбыта по очереди ниже 80, или рейнджер не «догоняет по богатству»
/// (`need` от богатства); затем заправка на вырученное (цена не больше денег — бак полный, иначе не заправляется). Нужда
/// проверяется для каждого товара заново, по богатству после прежних продаж. Тяг нет. Возвращает
/// сделки и «бак заправлен».
///
/// Первая заправка (п. 3), починка и оптимизация трюма — раньше, в `stay`; незаконные сделки — в `Trade::illegal`, их
/// последствия — `stay::illegal_deals`; покупка товара (п. 12) — [`ranger_goods`].
pub fn ranger(
    v: &View,
    s: &Ship,
    p: &Planet,
    queue: &[Entry],
    need: &dyn Fn(f64) -> bool,
) -> (Option<Trade>, bool) {
    let mut d = Deal::new(v, s, p);
    for k in 0..GOODS {
        let crate::CargoSlot { count, cost, .. } = d.trade.cargo[k];
        if count == 0 {
            continue;
        }
        let mean = f64::from((f64::from(cost) / f64::from(count)) as f32);
        let sale = sale_price_with(&v.w.rules.balance.factors, &p.econ.market[k], d.level);
        if sale as f64 > mean
            || outlet(v, s, queue, k, mean, d.level) < v.w.rules.balance.goods_trade.outlet
            || !need(d.wealth(s))
        {
            d.sell_all(k, sale);
        }
    }
    let fuel = fuel_cost(v.w, s, p);
    let fueled = fuel <= d.money;
    if fueled {
        d.money -= fuel;
    }
    let paid = d.money != i64::from(s.ai.money);
    if d.trade.stock == [0; GOODS] && paid {
        d.trade.money = d.money.clamp(0, i64::from(u32::MAX)) as u32;
        return (Some(d.trade), fueled);
    }
    (d.finish(), fueled)
}

/// Итог без сделок у станции `st`: только деньги корабля `s` (после оплаты заправки), трюм прежний.
pub fn money_only(s: &Ship, st: ShipId) -> Trade {
    Trade {
        planet: 0,
        station: Some(st),
        cargo: s.ai.cargo,
        money: s.ai.money,
        weight: s.gear.cargo,
        stock: [0; GOODS],
        deals: [0; 2],
        illegal: Vec::new(),
        log: Vec::new(),
    }
}

pub fn station_sale(
    v: &View,
    s: &Ship,
    st: ShipId,
    market: &[MarketSlot; GOODS],
    queue: &[Entry],
    need: &dyn Fn(f64) -> bool,
    rule: bool,
) -> Option<Trade> {
    let mut d = Deal {
        trade: Trade {
            planet: 0,
            station: Some(st),
            cargo: s.ai.cargo,
            money: s.ai.money,
            weight: s.gear.cargo,
            stock: [0; GOODS],
            deals: [0; 2],
            illegal: Vec::new(),
            log: Vec::new(),
        },
        money: i64::from(s.ai.money),
        free: i64::from(free_space(s)),
        level: trade_level(v, s),
        legal: [true; GOODS],
    };
    for (k, slot) in market.iter().enumerate() {
        let crate::CargoSlot { count, cost, .. } = d.trade.cargo[k];
        if count == 0 {
            continue;
        }
        let sale = sale_price_with(&v.w.rules.balance.factors, slot, d.level);
        let sell = !rule || {
            let mean = f64::from((f64::from(cost) / f64::from(count)) as f32);
            sale as f64 > mean
                || outlet(v, s, queue, k, mean, d.level) < v.w.rules.balance.goods_trade.outlet
                || !need(d.wealth(s))
        };
        if sell {
            d.sell_all(k, sale);
        }
    }
    d.finish()
}

/// Покупка товара рейнджером: пока деньги есть — товар с наибольшим отношением
/// `средняя / цена_покупки` при `средняя·1,1 > цена`, оценке сбыта > 50 и сумме `min(место, остаток)·цена` больше
/// `min(0,2·деньги, 0,05·богатство)`.
fn buy_goods(v: &View, s: &Ship, p: &Planet, queue: &[Entry], d: &mut Deal) {
    let cfg = &v.w.rules.balance.goods_trade;
    let avg = v.w.price_bounds();
    // Богатство — деньги, цены всех вещей и стоимость груза; покупка товара его не меняет.
    let wealth = d.wealth(s);
    while d.money > 0 {
        let mut best: Option<(usize, f64, i64, i64)> = None;
        for (k, slot) in p.econ.market.iter().enumerate() {
            let left = i64::from(v.stock(p, k)) + i64::from(d.trade.stock[k]);
            let price = i64::from(slot.buy.max(1));
            let mid = f64::from(avg[k].mid);
            let ratio = mid / price as f64;
            if left > 0
                && ratio > best.map_or(0.0, |b| b.1)
                && mid * cfg.price > price as f64
                && outlet(v, s, queue, k, price as f64, d.level) > cfg.need
                && (d.free.min(left) * price) as f64
                    > (cfg.cash * d.money as f64).min(cfg.wealth * wealth)
            {
                best = Some((k, ratio, price, left));
            }
        }
        let Some((k, _, price, left)) = best else {
            break;
        };
        let n = (d.money / price).min(d.free);
        if n <= 0 {
            break;
        }
        d.buy(k, n.min(left), price);
    }
}

/// Покупка товара рейнджером после покупки снаряжения: `cur` — корабль после продажи груза и покупки
/// снаряжения (деньги, трюм, снаряжение), `prev` — сделки до покупки снаряжения (продажа и заправка); итог — общие
/// сделки только при новой покупке. Иначе прежние сделки остаются в Patch, а их баланс уже устарел.
pub fn ranger_goods(
    v: &View,
    cur: &Ship,
    p: &Planet,
    queue: &[Entry],
    need: bool,
    prev: Option<&Trade>,
) -> Option<Trade> {
    if !need {
        return None;
    }
    let mut d = Deal::new(v, cur, p);
    if let Some(t) = prev {
        d.trade.stock = t.stock;
        d.trade.deals = t.deals;
        d.trade.illegal = t.illegal.clone();
        d.trade.log = t.log.clone();
    }
    let before = d.trade.stock;
    buy_goods(v, cur, p, queue, &mut d);
    if d.trade.stock == before {
        return None;
    }
    d.trade.money = d.money.clamp(0, i64::from(u32::MAX)) as u32;
    Some(d.trade)
}
