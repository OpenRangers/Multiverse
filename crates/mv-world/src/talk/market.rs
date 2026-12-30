//! Бизнес-центр: анализ рынка товаров `BK.Trade`. Цена услуги — без тяг;
//! заказ — до трёх маршрутов, по 100 попыток на каждый, каждая попытка — шаг ГПСЧ галактики (команда игрока между
//! сутками, как военная операция); итог — текст разговора и сообщение вида 7.
//!
//! Шаг ГПСЧ галактики — переход состояния, как у тяги `I`, зерно — новое состояние;
//! номер `j` планеты продажи — с 0 по списку планет галактики; звук `Sound.Sell` — с ответом (протокол 115).

use super::menu::Sec;
use super::{TalkLine, yellow};
use crate::ai::rng::ShipRng;
use crate::ai::trade::sale_price_with;
use crate::econ::{rd, remap};
use crate::model::*;
use crate::planetcmd::legal;

/// Маршрут анализа: планеты купли и продажи, товар, цены и запас на момент ответа.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub from: PlanetId,
    pub to: PlanetId,
    pub kind: usize,
    pub buy: i64,
    pub sell: i64,
    pub count: i32,
}

/// `Десятки(x)` — до десятков вниз.
fn tens(x: i64) -> i64 {
    x.div_euclid(10) * 10
}

impl World {
    /// Цены анализа: ближний, дальний и скидка торговца, %; границы — от «мини» масштаба 2.
    pub fn market_prices(&self, sid: ShipId) -> (i64, i64, i64) {
        let advice = &self.rules.balance.route_advice;
        let Some(s) = self.ships.get(&sid) else {
            return (0, 0, 0);
        };
        let m = self.galaxy_money(crate::money::Size::Mini, 2);
        let z = (self.ai.seed as u32).wrapping_add(self.day / advice.period);
        let si = |a: i64, b: i64, z: u32| i64::from(crate::news::si(a as i32, b as i32, z));
        let nb0 = tens(
            (i64::from(s.ai.money) / advice.money).min(si(
                m / advice.draw_div,
                advice.draw_mul * m,
                z,
            )) + advice.buy_add,
        );
        let nd0 = tens(
            si(
                nb0 / advice.sell_div_max,
                nb0 / advice.sell_div_min,
                z.wrapping_add(1_231_341),
            ) + advice.sell_add,
        );
        let c = i64::from(rd(f64::from(s.ai.career[0]) / advice.career)) + 1;
        let cut = |p: i64| i64::from(rd(p as f64 / 100.0 * c as f64));
        (
            (nb0 - cut(nb0)).max(advice.buy_min),
            (nd0 - cut(nd0)).max(advice.sell_min),
            c,
        )
    }

    /// Расстояние между звёздами (`f32`).
    fn market_dist(&self, a: StarId, b: StarId) -> f32 {
        match (self.stars.get(&a), self.stars.get(&b)) {
            (Some(a), Some(b)) => {
                let (dx, dy) = (a.x as f32 - b.x as f32, a.y as f32 - b.y as f32);
                (dx * dx + dy * dy).sqrt()
            }
            _ => f32::MAX,
        }
    }

    /// Лучший маршрут: зерно `seed`, разрешённые товары `allowed`; `near` — ближний.
    pub(crate) fn market_route(
        &self,
        sid: ShipId,
        near: bool,
        seed: u32,
        allowed: &[bool; 8],
    ) -> Option<Route> {
        let advice = &self.rules.balance.route_advice;
        let s = self.ships.get(&sid)?;
        let tu = f64::from(crate::shopdata::tech_level(self));
        let engine = s
            .gear
            .equipment
            .iter()
            .any(|i| i.kind == crate::speed::ENGINE && i.installed);
        let range = if engine {
            f64::from(rd(remap(
                tu,
                advice.tech_min,
                advice.tech_max,
                advice.start,
                advice.local,
            )))
            .max(self.jump_range(s))
        } else {
            f64::from(rd(remap(
                tu,
                advice.tech_min,
                advice.tech_max,
                advice.start,
                advice.distant,
            )))
        } as f32;
        let me = s.star;
        let level = self.trade_skill(s) as usize;
        let bounds = self.price_bounds();
        let visible = |star: StarId| {
            self.ai
                .constellations
                .iter()
                .any(|c| c.stars.contains(&star) && self.constellation_open_for(Some(sid), c))
        };
        let listed: std::collections::BTreeSet<_> = self.ai.planet_order.iter().copied().collect();
        let list: Vec<_> = self
            .planets
            .keys()
            .filter(|id| !listed.contains(id))
            .chain(&self.ai.planet_order)
            .filter_map(|id| self.planets.get(id))
            .enumerate()
            .filter(|(_, p)| (0..=4).contains(&p.owner) && visible(p.star))
            .collect();
        let rel_ok = |p: &Planet| {
            self.planet_relation_to(p.id, sid)
                .is_some_and(|r| r >= advice.relation)
        };
        let mut best: Option<(f32, Route)> = None;
        for &(_, a) in &list {
            let dpa = self.market_dist(me, a.star);
            for &(j, b) in &list {
                if a.id == b.id {
                    continue;
                }
                let dpb = self.market_dist(me, b.star);
                let dab = self.market_dist(a.star, b.star);
                if near {
                    if dpa > range.min(advice.first as f32)
                        || dpb > (advice.double as f32 * range).min(advice.second as f32)
                    {
                        continue;
                    }
                } else {
                    let l = dpa + dab;
                    let short = range.min(advice.short as f32);
                    if l < advice.length as f32
                        || dpa < advice.buy_range as f32
                        || dpb < advice.sell_range as f32
                        || (l < advice.both as f32 && dpa < short && dab < short)
                    {
                        continue;
                    }
                }
                if !(rel_ok(a) && rel_ok(b)) {
                    continue;
                }
                let (za, zb) = (a.seed as u32, b.seed as u32);
                for k in 0..8usize {
                    if !allowed[k] || !legal(a, k) || !legal(b, k) {
                        continue;
                    }
                    let ku = k as u32;
                    let drop = ku.wrapping_mul(seed).wrapping_mul(za).wrapping_add(zb);
                    if crate::health::su(drop) < advice.skip {
                        continue;
                    }
                    let (sa, sb) = (&a.econ.market[k], &b.econ.market[k]);
                    let ck = i64::from(sa.buy.max(1));
                    let cp = sale_price_with(&self.rules.balance.factors, sb, level);
                    let base = bounds[k].stock;
                    let o = cp as f32 / ck as f32;
                    if o < advice.profit as f32
                        || cp - advice.margin < ck
                        || sa.count < base / advice.supply
                    {
                        continue;
                    }
                    let mut v = o;
                    let f = |x: f64| x as f32;
                    v *= f(remap(
                        f64::from(sa.count),
                        f64::from(base / advice.supply),
                        f64::from(base) * advice.ample,
                        advice.poor,
                        advice.rich,
                    ));
                    v *= f(remap(
                        f64::from(dpa / range),
                        0.0,
                        advice.to_buy,
                        advice.bonus,
                        1.0,
                    ));
                    v *= f(remap(
                        f64::from(dab / range),
                        0.0,
                        advice.to_sell,
                        advice.bonus,
                        1.0,
                    ));
                    let mz = ku
                        .wrapping_mul(za)
                        .wrapping_mul(zb)
                        .wrapping_add(seed.wrapping_mul(j as u32));
                    v *= f(crate::gov::sf(mz, 1.0, advice.noise));
                    if v > best.as_ref().map_or(0.0, |b| b.0) {
                        best = Some((
                            v,
                            Route {
                                from: a.id,
                                to: b.id,
                                kind: k,
                                buy: ck,
                                sell: cp,
                                count: sa.count,
                            },
                        ));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Заказ: до трёх маршрутов, по 100 попыток, каждая — шаг ГПСЧ галактики.
    pub(crate) fn market_order(&mut self, sid: ShipId, near: bool) -> Vec<Route> {
        let advice = &self.rules.balance.route_advice;
        let mut allowed = [true; 8];
        let mut out = Vec::new();
        let mut g = ShipRng(self.ai.rng);
        // До трёх маршрутов; маршрут, не найденный за 100 попыток, заканчивает весь заказ — «найдено столько, сколько
        // уже есть».
        'order: for _ in 0..advice.passes {
            for _ in 0..advice.tries {
                g.int(0, 0);
                let seed = g.0.wrapping_add(u32::from(near));
                if let Some(r) = self.market_route(sid, near, seed, &allowed) {
                    allowed[r.kind] = false;
                    out.push(r);
                    continue 'order;
                }
            }
            break;
        }
        self.ai.rng = g.0;
        out
    }

    /// Строки маршрутов `BKFindTradePath`: цены и запас — жёлтым.
    fn market_lines(&self, routes: &[Route]) -> String {
        let planet = |id: PlanetId| self.planets.get(&id);
        let star = |id: PlanetId| {
            planet(id)
                .and_then(|p| self.stars.get(&p.star))
                .map(|s| s.name.clone())
                .unwrap_or_default()
        };
        let name = |id: PlanetId| planet(id).map(|p| p.name.clone()).unwrap_or_default();
        routes
            .iter()
            .enumerate()
            .map(|(i, r)| {
                self.lines("FormRuins.BK.Trade.BKFindTradePath")
                    .replace("<Num>", &(i + 1).to_string())
                    .replace(
                        "<Goods>",
                        &yellow(&self.lines(&format!("Items.Goods.Name.{}", r.kind + 1))),
                    )
                    .replace("<FromPlanet>", &yellow(&name(r.from)))
                    .replace("<FromStar>", &yellow(&star(r.from)))
                    .replace("<Buy>", &yellow(&r.buy.to_string()))
                    .replace("<Cnt>", &yellow(&r.count.to_string()))
                    .replace("<ToPlanet>", &yellow(&name(r.to)))
                    .replace("<ToStar>", &yellow(&star(r.to)))
                    .replace("<Sale>", &yellow(&r.sell.to_string()))
            })
            .collect::<Vec<_>>()
            .join("\r\n")
    }

    /// Шаги раздела анализа рынка; `None` — не отсюда.
    pub(super) fn market_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<crate::talk::StationTalk> {
        let pre = "FormRuins.BK.Trade.";
        let cont = self.lines("FormRuins.I_Continue");
        let menu = |w: &World| vec![w.section_line(0, &cont, Some(Sec::Menu))];
        let (nb, nd, c) = self.market_prices(sid);
        let money = self.ships.get(&sid).map_or(0, |s| i64::from(s.ai.money));
        let bk = self
            .ships
            .get(&st)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let (text, answers): (String, Vec<TalkLine>) = match sec {
            Sec::Trade => {
                let text = self
                    .lines(&format!("{pre}BK"))
                    .replace("<BK>", &yellow(&bk))
                    .replace("<NeaMoney>", &yellow(&nb.to_string()))
                    .replace("<FarMoney>", &yellow(&nd.to_string()))
                    .replace("<Percent>", &yellow(&c.to_string()));
                let nea = self
                    .lines(&format!("{pre}PlayerNea"))
                    .replace("<NeaMoney>", &super::number(nb));
                let far = self
                    .lines(&format!("{pre}PlayerFar"))
                    .replace("<FarMoney>", &super::number(nd));
                let no = self.lines(&format!("{pre}PlayerNo"));
                let answers = vec![
                    self.section_line(0, &nea, (money >= nb).then_some(Sec::TradeBuy(true, nb))),
                    self.section_line(1, &far, (money >= nd).then_some(Sec::TradeBuy(false, nd))),
                    self.section_line(2, &no, Some(Sec::TradeNo)),
                ];
                (text, answers)
            }
            Sec::TradeNo => {
                let player = self
                    .ships
                    .get(&sid)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                let text = self
                    .lines(&format!("{pre}BKAfterNo"))
                    .replace("<BK>", &yellow(&bk))
                    .replace("<Player>", &yellow(&player));
                (text, menu(self))
            }
            Sec::TradeGo(near) | Sec::TradeBuy(near, _) => {
                // Платят названную цену: она зависит от денег, а общая казна могла смениться, пока разговор открыт.
                let price = match *sec {
                    Sec::TradeBuy(_, price) => price,
                    _ if *near => nb,
                    _ => nd,
                };
                if money < price {
                    return None;
                }
                let head = self.lines(&format!(
                    "{pre}BKAfterOk{}",
                    if *near { "Nea" } else { "Far" }
                ));
                let routes = self.market_order(sid, *near);
                let text = if routes.is_empty() {
                    format!("{head}\r\n{}", self.lines(&format!("{pre}BKNotVariant")))
                } else {
                    let lines = self.market_lines(&routes);
                    if let Some(s) = self.ships.get_mut(&sid) {
                        s.ai.money = (money - price) as u32;
                    }
                    self.station_sound(sid, "Sound.Sell");
                    // Пузырь вида 7: дата и имя центра — зелёным.
                    let green = |t: &str| format!("<color=0,255,0>{t}</color>");
                    let panel = self
                        .lines(&format!(
                            "{pre}BKAfterOk{}Panel",
                            if *near { "Nea" } else { "Far" }
                        ))
                        .replace("<Date>", &green(&self.date_text(i64::from(self.day))))
                        .replace("<BK>", &green(&bk));
                    self.upsert_message(sid, "", 7, self.day as i32, format!("{panel}\r\n{lines}"));
                    let ok = self
                        .lines(&format!("{pre}BKAfterOk"))
                        .replace("<BKFindTradePath>", &lines)
                        .replace("<Count>", &yellow(&routes.len().to_string()));
                    format!("{head}\r\n{ok}")
                };
                (text.replace("<BK>", &yellow(&bk)), menu(self))
            }
            _ => return None,
        };
        Some(crate::talk::StationTalk {
            station: st,
            text: self.fill(sid, st, &text),
            answers,
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        })
    }
}
