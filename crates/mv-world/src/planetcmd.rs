//! Команды игрока на планете: торговля товарами, магазин снаряжения, надеть и снять,
//! починка корпуса и предмета, заправка. Команды исполняются
//! сразу при получении, если корабль стоит на планете с рынком (владелец 0…4 или 7); цены планеты в эти сутки не
//! меняются — их пересчитает суточный шаг рынка по новому количеству.
//!
//! Покупка товара не ограничена свободным местом: место уходит в минус, корабль перегружен и не
//! взлетает, пока груз не продан.
//!
//! Незаконная сделка — `World::illegal_deal`, опыт торговли — `career.rs`; товары и
//! снаряжение продаются и у станции (`GoodsAt::Station`).
//!
//! Замена снаряжения:
//! - замена корпуса: нормализация по видам и списку, картинка по корпусу;
//!   ячейку нового корпуса определяет общий склад.
//!
//! Временный магазин — список магазина места вместо сетки экрана: заход в экран
//! раскладывает его порядком ячеек ([`World::shop_open`]), так же — первое открытие экрана места и каждые сутки
//! стоянки; проданное на экране корабля встаёт в этот порядок сразу; предметы сетки из сейва возвращает загрузка. надеть — не больше одного предмета каждого из видов 43…49, видов 45…49 — только при месте в корпусе
//! ([`crate::shopdata::hull_slot`]), орудий — не больше орудийных мест ([`crate::shopdata::weapon_slots`]); без
//! корпуса у игрока корабля не бывает (корпус не снимается). Технология надеть не мешает: экран корабля ставит
//! предмет, если подходит вид, и лишь рисует его «не годен». Игрок платит за починку,
//! только если денег хватает, — кнопка экрана; у NPC чинится в любом случае.

use crate::ai::buy::{
    artifact_repair_price_with, hull_repair_price_with, repair_of, repair_price_with,
    residual_with, skill_of,
};
use crate::ai::items::noted_space;
use crate::ai::trade::{fuel_cost, sale_price_with};
use crate::cmd::{Command, Reject};
use crate::econ::{Bound, GOODS};
use crate::model::*;
use crate::speed::{HULL, TANK, WEAPON_FIRST, WEAPON_LAST};

/// Картинка корабля по корпусу: особый (вид 9) — `Ship.Akrin.<g>`, иначе `Ship.<раса владельца корпуса>.<вид>` для видов 0…5;
/// прочие виды — без картинки (`None`, остаётся прежняя). Облик под «хамелеоном» пишет `World::chameleon_relook` при
/// смене корпуса.
pub fn hull_graph(h: &GearItem, letter: &str) -> Option<String> {
    const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
    const KINDS: [&str; 6] = [
        "Ranger",
        "Warrior",
        "Pirate",
        "Transport",
        "Liner",
        "Diplomat",
    ];
    if h.hull_kind == 9 {
        let letter = if letter.is_empty() { "1" } else { letter };
        return Some(format!("Ship.Akrin.{letter}"));
    }
    let race = RACES.get(usize::from(h.owner))?;
    let kind = KINDS.get(usize::from(h.hull_kind))?;
    Some(format!("Ship.{race}.{kind}"))
}

/// Артефакты.
const ARTIFACTS: std::ops::RangeInclusive<u8> = 8..=41;

/// Цена покупки предмета игроком: `max(1, цена − ремонт)`; ремонт — по виду предмета ([`repair_of`]).
/// Навык торговли не участвует.
pub fn buy_price(it: &GearItem) -> i64 {
    buy_price_with(&Default::default(), it)
}
pub fn buy_price_with(cfg: &crate::balance::Factors, it: &GearItem) -> i64 {
    (i64::from(it.price) - repair_of(cfg, it)).max(1)
}

/// Предмет «требует ремонта» у игрока: корпус — прочность меньше веса; прочий предмет —
/// вид чинится (8, 10…22, 26…34, 39…41, 43…68, 73) и состояние меньше 90 %. Предмет 90…99,99 % ремонта не требует
/// (слота «починка» и места в «полном ремонте» у него нет), но его цена ремонта идёт в остаточную цену при продаже.
pub fn needs_repair(it: &GearItem) -> bool {
    needs_repair_with(&Default::default(), it)
}
pub fn needs_repair_with(cfg: &crate::balance::Stores, it: &GearItem) -> bool {
    if it.kind == HULL {
        return it.hp < it.size;
    }
    matches!(it.kind, 8 | 10..=22 | 26..=34 | 39..=41 | 43..=68 | 73) && it.condition < cfg.repair
}

/// Товар планеты для игрока.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Quote {
    /// Количество на планете.
    pub count: i32,
    /// Цена покупки игроком и цена продажи игроком (с эффективным навыком торговли).
    pub buy: i64,
    pub sell: i64,
    /// Торговля законна.
    pub legal: bool,
    /// Текущий базовый запас и границы цены галактики.
    pub stock: i32,
    pub min: i32,
    pub max: i32,
}

/// Что видит игрок на планете с рынком.
#[derive(Clone, Debug, PartialEq)]
pub struct Desk {
    pub planet: PlanetId,
    pub goods: [Quote; GOODS],
    /// Цена полной заправки и починки корпуса; `None` — не нужна.
    pub refuel: Option<i64>,
    pub repair_hull: Option<i64>,
    /// Вид экономики, правительство, отношение планеты к кораблю.
    pub economy: u8,
    pub government: u8,
    pub relation: i32,
}

/// Незаконные пары по товарам: товар, раса населения, правительства. Остальное законно.
const ILLEGAL: [(usize, i32, &[u8]); 11] = [
    (3, 0, &[1, 3, 4]),
    (5, 0, &[1, 2]),
    (5, 3, &[3, 4]),
    (5, 4, &[1, 2]),
    (6, 2, &[4]),
    (6, 3, &[2, 3, 4]),
    (6, 4, &[2, 3, 4]),
    (7, 0, &[1, 2, 3, 4]),
    (7, 2, &[1, 3, 4]),
    (7, 3, &[2, 3, 4]),
    (7, 4, &[1, 2, 3, 4]),
];

/// Закупочная часть продажи `n` штук: `min(n, куплено)` штук по средней цене покупки.
pub(crate) fn bought_part(c: &crate::model::CargoSlot, n: u32) -> (u32, i64) {
    let m = n.min(c.bought);
    let unit = (f64::from(c.paid) / f64::from(c.bought.max(1))).round_ties_even();
    (m, unit as i64 * i64::from(m))
}

/// Законна ли торговля товаром `k` на планете для корабля `s`: у больного еда и
/// медикаменты (0, 1) незаконны на любой планете, кроме пиратских; прочее — [`legal`].
pub fn legal_for(p: &Planet, k: usize, s: &Ship) -> bool {
    let pirate = p.owner == 7 || p.ai.main_pirate;
    pirate || !(k <= 1 && s.gear.full_effect(12)) && legal(p, k)
}

/// Законна ли торговля товаром `k` на планете: на пиратских и главной пиратской — всё законно.
/// Эффект здоровья игрока — [`legal_for`].
pub fn legal(p: &Planet, k: usize) -> bool {
    p.owner == 7 || p.ai.main_pirate || legal_by_table(p, k)
}

pub(crate) fn legal_by_table(p: &Planet, k: usize) -> bool {
    !ILLEGAL
        .iter()
        .any(|(g, r, govs)| *g == k && *r == p.race && govs.contains(&p.econ.government))
}

/// Товар рекламного щита у колец планеты: законный по таблице, с запасом не меньше половины нормы
/// галактики и самый дешёвый против середины нижней половины цен — `покупка − (мин + сред) div 2` меньше 0; при равенстве
/// — первый. `bounds` — нынешние границы галактики ([`World::price_bounds`]); щит бывает только у планет пяти рас.
pub fn advert_goods(p: &Planet, bounds: &[Bound; GOODS]) -> Option<u8> {
    if !(0..=4).contains(&p.owner) {
        return None;
    }
    let mut best: Option<(i32, u8)> = None;
    for (k, (m, b)) in p.econ.market.iter().zip(bounds).enumerate() {
        let d = m.buy - (b.min + b.mid) / 2;
        if m.count >= b.stock / 2 && d < best.map_or(0, |x| x.0) && legal_by_table(p, k) {
            best = Some((d, k as u8));
        }
    }
    best.map(|x| x.1)
}

fn is_weapon(kind: u8) -> bool {
    (WEAPON_FIRST..=WEAPON_LAST).contains(&kind)
}

/// Корпус корабля.
fn hull(s: &Ship) -> Option<&GearItem> {
    s.gear.equipment.iter().find(|i| i.kind == HULL)
}

/// Где рынок товаров и магазин предметов: планета или станция.
#[derive(Clone, Copy, Debug)]
enum GoodsAt {
    Planet(PlanetId),
    Station(ShipId),
}

impl GoodsAt {
    /// Вид места (0 планета, 1 станция) и номер.
    fn place(self) -> (u8, u32) {
        match self {
            GoodsAt::Planet(p) => (0, p),
            GoodsAt::Station(st) => (1, st),
        }
    }
}

/// Сложить деньги в `u32` без переполнения.
fn add_money(money: &mut u32, d: i64) {
    *money = (i64::from(*money) + d).clamp(0, i64::from(u32::MAX)) as u32;
}

/// Ключ ячейки магазина снаряжения: корпус, оборудование и орудия (виды 42…68) — `вид − 75`, то
/// есть −33…−7, прочие — сам вид; при равном ключе — по цене предмета (без вычета ремонта).
pub(crate) fn shop_cell_key(kind: u8) -> i32 {
    if (42..=68).contains(&kind) {
        i32::from(kind) - 75
    } else {
        i32::from(kind)
    }
}

impl World {
    /// Эффективный навык торговли корабля, 0…6.
    pub fn trade_skill(&self, s: &Ship) -> i32 {
        skill_of(self, s, 3)
    }

    /// Остаточная цена своего предмета при продаже планете.
    pub fn sell_price(&self, s: &Ship, it: &GearItem) -> i64 {
        residual_with(&self.rules.balance.factors, it, self.trade_skill(s))
    }

    /// Рынок, заправка, починка и отношение планеты, на которой стоит корабль `sid`; `None` — корабль не на планете
    /// с рынком.
    pub fn desk(&self, sid: ShipId) -> Option<Desk> {
        let s = self.ships.get(&sid)?;
        if let Some(st) = self.bridge_shop(sid) {
            return Some(self.station_desk(s, st.id));
        }
        if let Some(st) = self.docked_station(s) {
            return Some(self.station_desk(s, st));
        }
        let p = self.planets.get(&s.planet?).filter(|p| p.has_market())?;
        let level = self.trade_skill(s) as usize;
        let bounds = self.price_bounds();
        let goods = std::array::from_fn(|k| {
            let slot = &p.econ.market[k];
            Quote {
                count: slot.count,
                buy: i64::from(slot.buy.max(1)),
                sell: sale_price_with(&self.rules.balance.factors, slot, level),
                legal: legal_for(p, k, s),
                stock: bounds[k].stock,
                min: bounds[k].min,
                max: bounds[k].max,
            }
        });
        let v = crate::ai::view::View::new(self);
        Some(Desk {
            planet: p.id,
            goods,
            refuel: Some(fuel_cost(self, s, p)).filter(|c| *c > 0),
            repair_hull: hull(s)
                .filter(|h| h.hp < h.size)
                .map(|h| hull_repair_price_with(&self.rules.balance.factors, h)),
            economy: p.econ.economy,
            government: p.econ.government,
            relation: crate::ai::ranger::planet_relation(&v, p, s),
        })
    }

    /// Отказ бизнес-центра по долгу касается конкретного клиента.
    pub fn debt_no_access(&self, sid: ShipId) -> bool {
        self.ships.get(&sid).is_some_and(|s| {
            s.ai.bank.overdue >= 2
                && self
                    .docked_station(s)
                    .is_some_and(|id| self.station_kind(id) == "BK")
        })
    }

    /// Команда на планете; `None` — команда не отсюда.
    pub(crate) fn planet_command(
        &mut self,
        sid: ShipId,
        cmd: &Command,
    ) -> Option<Result<(), Reject>> {
        Some(match *cmd {
            Command::BuyGoods { .. } | Command::BuyItem { .. } | Command::ShopOpen
                if self.debt_no_access(sid) =>
            {
                Err(Reject::NoMarket)
            }
            Command::BuyGoods { kind, count } => self
                .trade_allowed(sid, crate::act_screens::FORM_MARKET)
                .and_then(|()| self.buy_goods(sid, kind, count)),
            Command::SellGoods { kind, count } => self
                .trade_allowed(sid, crate::act_screens::FORM_MARKET)
                .and_then(|()| self.sell_goods_from(sid, sid, kind, count)),
            Command::BuyItem { id } => self
                .trade_allowed(sid, crate::act_screens::FORM_SHOP)
                .and_then(|()| self.buy_item(sid, id)),
            // Магазин строит только сетку: «первым открытием» места с запуском скриптов он не бывает.
            Command::ShopOpen => self
                .trade_allowed(sid, crate::act_screens::FORM_SHOP)
                .and_then(|()| self.shop_open(sid))
                .map(|()| self.mark_shop(sid)),
            Command::Install { id, on } => self.install(sid, id, on),
            Command::RepairHull => self.repair_hull(sid),
            Command::RepairItem { id, nodes } => {
                self.with_stored(sid, sid, id, |w| w.repair_item(sid, id, nodes))
            }
            Command::Refuel => self.refuel(sid),
            _ => return None,
        })
    }

    /// Станция, к которой пристыкован корабль.
    fn docked_station(&self, s: &Ship) -> Option<ShipId> {
        s.docked
            .filter(|d| self.ships.get(d).is_some_and(Ship::is_station))
    }

    /// Ангар и рынок станции: цена ремонта корпуса —
    /// как везде, заправки — без множителя владельца (как у необитаемой планеты); товары — рынок станции (цена продажи —
    /// с навыком торговли, как на планете; законно всё — правил законности у станций нет). `planet` — id станции
    /// (корабля), отношение — станции к кораблю.
    fn station_desk(&self, s: &Ship, st: ShipId) -> Desk {
        let v = crate::ai::view::View::new(self);
        let relation = self
            .ships
            .get(&st)
            .map_or(50, |x| crate::ai::relation::relation(&v, x, s));
        let level = self.trade_skill(s) as usize;
        let bounds = self.price_bounds();
        let market = self.ships.get(&st).and_then(|x| x.market);
        let goods = std::array::from_fn(|k| match &market {
            Some(m) => Quote {
                count: m[k].count,
                buy: i64::from(m[k].buy.max(1)),
                sell: sale_price_with(&self.rules.balance.factors, &m[k], level),
                legal: true,
                stock: bounds[k].stock,
                min: bounds[k].min,
                max: bounds[k].max,
            },
            None => Quote::default(),
        });
        Desk {
            planet: st,
            goods,
            refuel: Some(crate::ai::trade::fuel_cost_owner(self, s, 6)).filter(|c| *c > 0),
            repair_hull: hull(s)
                .filter(|h| h.hp < h.size)
                .map(|h| hull_repair_price_with(&self.rules.balance.factors, h)),
            economy: 0,
            government: 0,
            relation,
        }
    }

    /// Место услуг ангара: пристыкован к станции — станция (планеты нет); иначе планета с рынком.
    fn hangar_of(&self, sid: ShipId) -> Result<(&Ship, Option<&Planet>), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if self.docked_station(s).is_some() {
            return Ok((s, None));
        }
        self.market_of(sid).map(|(s, p)| (s, Some(p)))
    }

    /// Планета с рынком, на которой стоит корабль.
    fn market_of(&self, sid: ShipId) -> Result<(&Ship, &Planet), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if s.hyper {
            return Err(Reject::InHyper);
        }
        let p = s
            .planet
            .and_then(|p| self.planets.get(&p))
            .ok_or(Reject::NotLanded)?;
        if !p.has_market() {
            return Err(Reject::NoMarket);
        }
        Ok((s, p))
    }

    /// Рынок товаров корабля `sid`: станции, к которой он пристыкован, или планеты с рынком, на
    /// которой стоит; копия восьми записей.
    fn goods_market(&self, sid: ShipId) -> Result<(GoodsAt, [MarketSlot; GOODS]), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if let Some(st) = self.docked_station(s) {
            let m = self
                .ships
                .get(&st)
                .and_then(|x| x.market)
                .ok_or(Reject::NoMarket)?;
            return Ok((GoodsAt::Station(st), m));
        }
        let (_, p) = self.market_of(sid)?;
        Ok((GoodsAt::Planet(p.id), p.econ.market))
    }

    /// Запись товара `k` рынка `at` для правки.
    fn goods_slot_mut(&mut self, at: GoodsAt, k: usize) -> Option<&mut MarketSlot> {
        match at {
            GoodsAt::Planet(p) => self.planets.get_mut(&p)?.econ.market.get_mut(k),
            GoodsAt::Station(st) => self.ships.get_mut(&st)?.market.as_mut()?.get_mut(k),
        }
    }

    fn ship_mut(&mut self, sid: ShipId) -> Result<&mut Ship, Reject> {
        self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)
    }

    /// Покупка `count` единиц товара: количество планеты `−n`, деньги `−n·цена_покупки`, трюм
    /// `+n`, сумма стоимости и «куплено» `+n·цена`. Место в трюме не ограничивает. Незаконная
    /// сделка — [`Self::illegal_deal`]; затем на планете — событие галактики `PlayerBuysGoodsFromPlanet`.
    fn buy_goods(&mut self, sid: ShipId, kind: u8, count: u32) -> Result<(), Reject> {
        let k = usize::from(kind);
        let (at, market) = self.goods_market(sid)?;
        let slot = market.get(k).ok_or(Reject::NoGoods)?;
        let n = i64::from(count);
        if n == 0 || i64::from(slot.count) < n {
            return Err(Reject::NoGoods);
        }
        let cost = n * i64::from(slot.buy.max(1));
        if cost > i64::from(self.ships[&sid].ai.money) {
            return Err(Reject::NoMoney);
        }
        if let Some(m) = self.goods_slot_mut(at, k) {
            m.count -= n as i32;
        }
        let s = self.ship_mut(sid)?;
        add_money(&mut s.ai.money, -cost);
        let c = &mut s.ai.cargo[k];
        c.count = c.count.saturating_add(count);
        c.cost = c.cost.wrapping_add(cost as i32);
        c.bought = c.bought.saturating_add(count);
        c.paid = c.paid.saturating_add(cost as u32);
        s.gear.cargo = s.gear.cargo.saturating_add(count);
        self.illegal_deal(sid, at, k, cost, (count, None));
        if let GoodsAt::Planet(pid) = at {
            self.ai.events.push(crate::aidata::GalaxyEvent {
                texts: Vec::new(),
                kind: "PlayerBuysGoodsFromPlanet".into(),
                day: self.day as i32,
                data: vec![
                    i32::from(kind),
                    count.min(i32::MAX as u32) as i32,
                    cost.clamp(0, i64::from(i32::MAX)) as i32,
                    pid as i32,
                ],
            });
        }
        Ok(())
    }

    /// Продажа `count` единиц товара: количество планеты `+n`, деньги `+n·цена_продажи`
    /// (с эффективным навыком торговли), трюм `−n`; средняя стоимость остатка сохраняется. Учёт покупок, торговый опыт,
    /// баланс потерь, контрабанда и торговая активность — `career::sell_exp`. Незаконная сделка —
    /// [`Self::illegal_deal`]. `source` — чей трюм: свой или корабля экрана; учёт покупок и опыт —
    /// всегда игрока `sid`.
    pub(crate) fn sell_goods_from(
        &mut self,
        sid: ShipId,
        source: ShipId,
        kind: u8,
        count: u32,
    ) -> Result<(), Reject> {
        let k = usize::from(kind);
        let (at, market) = self.goods_market(sid)?;
        let s = &self.ships[&sid];
        let have = self.ships[&source]
            .ai
            .cargo
            .get(k)
            .ok_or(Reject::NoGoods)?
            .count;
        if count == 0 || count > have {
            return Err(Reject::NoGoods);
        }
        let price = sale_price_with(
            &self.rules.balance.factors,
            &market[k],
            self.trade_skill(s) as usize,
        );
        let gain = i64::from(count) * price;
        let k_trade = self.rules.balance.difficulty.event(self.ai.difficulty[1]);
        self.goods_sold(sid, at, kind, count, gain)?;
        // «Куплено» и «сумма покупки» — всегда игрока: по ним
        // считается опыт, и сделка их уменьшает; закупочная история корабля экрана не читается и не меняется.
        let part = bought_part(&self.ships[&sid].ai.cargo[k], count);
        let s = self.ship_mut(source)?;
        let c = &mut s.ai.cargo[k];
        crate::death::take_cargo(c, count);
        s.gear.cargo = s.gear.cargo.saturating_sub(count);
        // Событие 48 уже видит проданный товар вычтенным из трюма.
        let illegal = self.illegal_deal(sid, at, k, gain, (count, Some(part)));
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        let smuggle = illegal && s.owner == crate::ai::view::OWNER_PIRATES;
        crate::career::sell_exp_with(s, k, count, price, smuggle, k_trade, &self.rules.balance);
        Ok(())
    }

    /// Продажа товара из руки: весь товар руки — запись склада места (`store`) или вид трюма
    /// корабля экрана `source` — прибавляется к трюму игрока, оттуда обычной сделкой продаётся `count` штук. Остаток — в
    /// трюме игрока, перегруз возможен; «куплено» и «сумма покупки» от прибавления не меняются.
    pub(crate) fn sell_hand_goods(
        &mut self,
        sid: ShipId,
        source: ShipId,
        kind: u8,
        count: u32,
        store: bool,
    ) -> Result<(), Reject> {
        self.bad_relation(sid)?;
        self.goods_market(sid)?;
        let k = usize::from(kind);
        let have = if store {
            self.stored_goods_have(sid, kind)?
        } else {
            (self.ships.get(&source))
                .and_then(|s| s.ai.cargo.get(k))
                .map_or(0, |c| c.count)
        };
        if count == 0 || count > have {
            return Err(Reject::NoGoods);
        }
        if store {
            self.goods_from_storage_to(sid, sid, kind, have)?;
        } else if source != sid {
            let s = self.ship_mut(source)?;
            let c = &mut s.ai.cargo[k];
            let cost = std::mem::take(&mut c.cost);
            c.count = 0;
            s.gear.cargo = s.gear.cargo.saturating_sub(have);
            let s = self.ship_mut(sid)?;
            let c = &mut s.ai.cargo[k];
            c.count = c.count.saturating_add(have);
            c.cost = c.cost.wrapping_add(cost);
            s.gear.cargo = s.gear.cargo.saturating_add(have);
        }
        self.sell_goods_from(sid, sid, kind, count)?;
        self.refresh(sid);
        Ok(())
    }

    /// Незаконная сделка игрока `sid` с планетой:
    /// товар `k` здесь незаконен (таблица и эффект здоровья, [`legal_for`]) — отношение планеты к игроку
    /// `−Round(remap(сумма; К div 30 → 20, К div 7 → 70))`,
    /// пиратская активность игрока +4 — у покупки и продажи одинаково.
    /// На станции товар всегда законен. Незаконная продажа игрока не меньше 50 штук за раз — `CONTRABAND` +1.
    ///
    /// Перед решением — событие 47 или 48: `deal` — число штук и закупочная часть продажи (у
    /// покупки нет); итог события решает, незаконна ли сделка.
    fn illegal_deal(
        &mut self,
        sid: ShipId,
        at: GoodsAt,
        k: usize,
        sum: i64,
        deal: (u32, Option<(u32, i64)>),
    ) -> bool {
        let table = match at {
            GoodsAt::Planet(pid) => self
                .planets
                .get(&pid)
                .zip(self.ships.get(&sid))
                .is_some_and(|(p, s)| !legal_for(p, k, s)),
            GoodsAt::Station(_) => false,
        };
        let illegal = self.goods_deal_event(sid, k as u8, (deal.0, sum), deal.1, table);
        if illegal && let GoodsAt::Planet(pid) = at {
            self.smuggling_penalty(sid, Some(pid), sum, deal.1.map(|_| deal.0));
        }
        illegal
    }

    /// В космосе нет планеты для штрафа отношений, продажу всё равно учитываем.
    pub(crate) fn smuggling_penalty(
        &mut self,
        sid: ShipId,
        planet: Option<PlanetId>,
        sum: i64,
        sold: Option<u32>,
    ) {
        if let Some(pid) = planet.filter(|id| self.planets.contains_key(id)) {
            let cap = self.ai.avg_capital;
            let d = crate::econ::rd(crate::econ::remap(
                sum as f64,
                f64::from(cap / self.rules.balance.on_ground.low_div),
                f64::from(cap / self.rules.balance.on_ground.high_div),
                self.rules.balance.on_ground.min_loss,
                self.rules.balance.on_ground.max_loss,
            ));
            self.player_relation_add(pid, sid, -d);
            if let Some(s) = self.ships.get_mut(&sid) {
                crate::rank::add_activity(
                    s,
                    crate::rank::PIRATE,
                    self.rules.balance.on_ground.gain,
                );
            }
        }
        if sold.is_some_and(|n| n >= self.rules.balance.voyage.smuggling) {
            self.ach_add(sid, "CONTRABAND", 1);
        }
    }

    /// Сделка игрока с рынком места `at`: количество товара `kind` у рынка `+count`, событие
    /// продажи планете, деньги `+gain`.
    fn goods_sold(
        &mut self,
        sid: ShipId,
        at: GoodsAt,
        kind: u8,
        count: u32,
        gain: i64,
    ) -> Result<(), Reject> {
        if let Some(m) = self.goods_slot_mut(at, usize::from(kind)) {
            m.count = m.count.saturating_add(count as i32);
        }
        // Игрок продал товар планете — событие галактики: товар, количество, сумма, планета.
        if let GoodsAt::Planet(pid) = at {
            self.ai.events.push(crate::aidata::GalaxyEvent {
                texts: Vec::new(),
                kind: "PlayerSellsGoodsToPlanet".into(),
                day: self.day as i32,
                data: vec![
                    i32::from(kind),
                    count.min(i32::MAX as u32) as i32,
                    gain.clamp(0, i64::from(i32::MAX)) as i32,
                    pid as i32,
                ],
            });
        }
        // Выручка игрока за товар, проданный планете и станции.
        self.ach_add(sid, "DEALER", gain.clamp(0, i64::from(u32::MAX)) as u32);
        let s = self.ship_mut(sid)?;
        add_money(&mut s.ai.money, gain);
        Ok(())
    }

    /// Продажа товара прямо со склада места: `count` штук вида
    /// `kind` из первой записи этого вида на складе игрока у места продаются рынку места по цене продажи с навыком
    /// торговли, со сделкой как из трюма ([`Self::goods_sold`]); количество и стоимость трюма не
    /// меняются, запись склада уменьшается, пустая удаляется. Опыт торговли и контрабанда — по записи
    /// трюма этого товара, как у продажи из трюма: «куплено» и «сумма покупки» трюма уменьшаются и не возвращаются;
    /// нет купленного в трюме — опыта нет. Незаконная сделка — [`Self::illegal_deal`]. Отказы: нет
    /// рынка или склада у места (космос, гипер, необитаемая планета), плохое отношение планеты (не главной пиратской),
    /// товара на складе нет.
    pub(crate) fn sell_stored_goods(
        &mut self,
        sid: ShipId,
        kind: u8,
        count: u32,
    ) -> Result<(), Reject> {
        let k = usize::from(kind);
        if k >= GOODS {
            return Err(Reject::NoGoods);
        }
        let (at, market) = self.goods_market(sid)?;
        self.bad_relation(sid)?;
        let (n, _) = self.take_stored_goods(sid, kind, count)?;
        let s = &self.ships[&sid];
        let price = sale_price_with(
            &self.rules.balance.factors,
            &market[k],
            self.trade_skill(s) as usize,
        );
        let k_trade = self.rules.balance.difficulty.event(self.ai.difficulty[1]);
        self.goods_sold(sid, at, kind, n, i64::from(n) * price)?;
        let part = bought_part(&self.ships[&sid].ai.cargo[k], n);
        let illegal = self.illegal_deal(sid, at, k, i64::from(n) * price, (n, Some(part)));
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        let smuggle = illegal && s.owner == crate::ai::view::OWNER_PIRATES;
        crate::career::sell_exp_with(s, k, n, price, smuggle, k_trade, &self.rules.balance);
        Ok(())
    }

    /// Магазин предметов корабля `sid`: станции, к которой он пристыкован, или планеты с рынком, на которой стоит.
    fn shop_place(&self, sid: ShipId) -> Result<GoodsAt, Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if let Some(st) = self.bridge_shop(sid) {
            return Ok(GoodsAt::Station(st.id));
        }
        if let Some(st) = self.docked_station(s) {
            return Ok(GoodsAt::Station(st));
        }
        self.market_of(sid).map(|(_, p)| GoodsAt::Planet(p.id))
    }

    /// Предметы магазина места `at`.
    fn shop_list(&self, at: GoodsAt) -> &[GearItem] {
        match at {
            GoodsAt::Planet(p) => self.planets.get(&p).map_or(&[][..], |p| &p.shop),
            GoodsAt::Station(st) => self
                .ships
                .get(&st)
                .or_else(|| {
                    self.bridges
                        .values()
                        .find(|b| b.shop_open && b.station.id == st)
                        .map(|b| &b.station)
                })
                .map_or(&[][..], |s| &s.shop),
        }
    }

    pub(crate) fn shop_open(&mut self, sid: ShipId) -> Result<(), Reject> {
        if self.bridges.get(&sid).is_some_and(|b| b.shop_requested) {
            // ShopOpen приходит до OnEnteringForm. Раскладка нужна после скрипта.
            return Ok(());
        }
        let at = self.shop_place(sid)?;
        self.shop_sort(at.place());
        Ok(())
    }

    /// Разложить список магазина места `(вид 0 планета / 1 станция, id)` порядком ячеек.
    fn shop_sort(&mut self, (kind, id): (u8, u32)) {
        let shop = match kind {
            0 => self.planets.get_mut(&id).map(|p| &mut p.shop),
            _ => self.shop_station_mut(id).map(|s| &mut s.shop),
        };
        if let Some(shop) = shop {
            crate::newgame_start::exchange_sort_by_key(shop, |it| {
                (shop_cell_key(it.kind), it.price)
            });
        }
    }

    /// Магазин места пополнен (продажа с экрана корабля, скрипт): сетка строится заново, если у места стоит игрок.
    pub(crate) fn shop_regrid(&mut self, (kind, id): (u8, u32)) {
        let here = |s: &Ship| match kind {
            0 => s.planet == Some(id),
            _ => s.docked == Some(id),
        };
        if self
            .ships
            .values()
            .any(|s| self.is_player_ship(s) && here(s))
        {
            self.shop_sort((kind, id));
        }
    }

    /// Игрок открыл магазин снаряжения места, где стоит: сетка построена ([`Player::shop_seen`](crate::Player)).
    fn mark_shop(&mut self, sid: ShipId) {
        let place = self.ships.get(&sid).map(|s| (s.planet, s.docked));
        if let Some(p) = self.players.values_mut().find(|p| p.ship == sid) {
            p.shop_seen = place;
            p.shop_left = None;
        }
    }

    /// Экран магазина снаряжения закрыт: предметы вернулись в список места, сетки
    /// больше нет — следующее открытие планеты, правительства или станции снова «первое».
    pub(crate) fn shop_closed(&mut self, sid: ShipId) {
        let place = self.ships.get(&sid).map(|s| (s.planet, s.docked));
        if let Some(p) = self.players.values_mut().find(|p| p.ship == sid) {
            p.shop_left = None;
            if p.shop_seen.take().is_some_and(|x| Some(x) == place) {
                p.shop_left = Some(p.visited == place);
                p.visited = None;
            }
        }
    }

    /// Следующий за магазином экран: экран корабля (`ship`) открыт поверх магазина — сетка на месте; любой другой — магазин закрыт.
    pub(crate) fn shop_left_for(&mut self, sid: ShipId, ship: bool) {
        let place = self.ships.get(&sid).map(|s| (s.planet, s.docked));
        if let Some(p) = self.players.values_mut().find(|p| p.ship == sid)
            && let Some(seen) = p.shop_left.take()
            && ship
        {
            p.shop_seen = place;
            if seen {
                p.visited = place;
            }
        }
    }

    /// Сейв, записанный с открытым магазином, несёт стопку сетки: первое после загрузки открытие экрана места глобального
    /// запуска не даёт.
    pub(crate) fn shop_stock_loaded(&mut self) {
        for id in self.players.keys().copied().collect::<Vec<_>>() {
            self.shop_kept(id);
        }
    }

    /// Экраны игрока открываются заново — партия загружена или он вернулся на связь: сетка открытого магазина стоит,
    /// экран магазина — нет.
    pub(crate) fn shop_kept(&mut self, player: PlayerId) {
        let Some(p) = self.players.get_mut(&player) else {
            return;
        };
        let place = self.ships.get(&p.ship).map(|s| (s.planet, s.docked));
        p.shop_left = None;
        if p.shop_seen.take().is_some_and(|x| Some(x) == place) {
            p.visited = place;
        }
    }

    /// Игроки, у которых построена сетка магазина места, где они стоят: открывали экран места (`Player::visited`) или
    /// сам магазин (`Player::shop_seen`), — корабль и место.
    pub(crate) fn open_places(&self) -> Vec<(ShipId, StandPlace)> {
        self.players
            .values()
            .filter_map(|p| Some((p, self.ships.get(&p.ship)?)))
            .filter_map(|(p, s)| {
                let place = (s.planet, s.docked);
                let built = p.visited == Some(place) || p.shop_seen == Some(place);
                (place != (None, None) && built).then_some((s.id, place))
            })
            .collect()
    }

    /// Конец суток: у каждого игрока, у которого сетка магазина места уже есть — экран места после
    /// посадки открывали (`Player::visited`) или заходили в магазин (`Player::shop_seen`), — она строится заново: перед
    /// «концом хода» её возвращают в список. Не
    /// открывали или магазин уже закрыт ([`World::shop_closed`]) — список прежний до первого открытия
    /// ([`World::first_visit_launch`]). При «разговоре после хода»
    /// (`GotoGov` > 0) экран закрывается, и следующее открытие правительства или разговора станции — снова «первое»: с
    /// глобальным запуском скриптов. Закрывается он только у того, кто с ним и кончал ход: `before` —
    /// [`World::open_places`] до суток; у севшего сегодня запуск уже прошёл, повтора нет.
    pub(crate) fn shop_grids(&mut self, before: &[(ShipId, StandPlace)]) {
        for (id, place) in self.open_places() {
            if self.ships[&id].ai.goto_gov > 0
                && before.contains(&(id, place))
                && let Some(p) = self.players.values_mut().find(|p| p.ship == id)
            {
                p.visited = None;
                p.shop_seen = None;
            }
            // Нет магазина у места (необитаемая планета) — нечего раскладывать.
            let _ = self.shop_open(id);
        }
    }

    /// Покупка предмета магазина планеты или станции: цена — [`buy_price`]. Проверки по порядку:
    /// денег меньше цены — «нет денег»; не корпус и места меньше веса — «нет места». Предмет — в трюм не надетым,
    /// артефакт — в список артефактов; корпус — [`World::buy_hull`].
    fn buy_item(&mut self, sid: ShipId, id: u32) -> Result<(), Reject> {
        let at = self.shop_place(sid)?;
        let shop = self.shop_list(at);
        let idx = shop.iter().position(|i| i.id == id).ok_or(Reject::NoItem)?;
        let it = &shop[idx];
        let price = buy_price_with(&self.rules.balance.factors, it);
        if it.kind == HULL {
            return self.buy_hull(sid, at, idx, price);
        }
        let s = &self.ships[&sid];
        if price > i64::from(s.ai.money) {
            return Err(Reject::NoMoney);
        }
        // Место — запомненное последним пересчётом, а не свежее.
        if noted_space(s) < it.size {
            return Err(Reject::NoSpace);
        }
        let it = self.take_from_shop(at, idx)?;
        let bought = it.id;
        self.trade_event(true, &it, price, Some(at.place()));
        let s = self.ship_mut(sid)?;
        add_money(&mut s.ai.money, -price);
        if ARTIFACTS.contains(&it.kind) {
            s.gear.artifacts.push(it);
        } else {
            s.gear.equipment.push(it);
        }
        // Событие видит прежние показатели, пересчёт — после него.
        self.bought_event(sid, bought, crate::scripts::REF_SHIP | sid);
        self.refresh_without_slots(sid);
        Ok(())
    }

    /// Как сейчас купился бы корпус `id` в магазине игрока: `true` — замена с зачётом своего, `false`
    /// — за полную цену на склад; `None` — такого корпуса здесь нет.
    pub fn hull_deal(&self, player: PlayerId, id: u32) -> Option<bool> {
        let sid = self.players.get(&player)?.ship;
        let shop = self.shop_list(self.shop_place(sid).ok()?);
        let it = shop.iter().find(|i| i.id == id && i.kind == HULL)?;
        let price = buy_price_with(&self.rules.balance.factors, it);
        Some(price > i64::from(self.ships.get(&sid)?.ai.money))
    }

    /// Цена предмета `id` в магазине игрока сейчас, без зачёта корпуса; нет предмета — `None`.
    pub fn shop_price(&self, player: PlayerId, id: u32) -> Option<i64> {
        let sid = self.players.get(&player)?.ship;
        let shop = self.shop_list(self.shop_place(sid).ok()?);
        let it = shop.iter().find(|i| i.id == id)?;
        Some(buy_price_with(&self.rules.balance.factors, it))
    }

    /// Окно о корпусе, купленном на склад, закрыто — любая следующая команда игрока (клиент шлёт её с ответом окна), самое
    /// позднее — конец хода: событие 43 и пересчёт.
    pub(crate) fn hull_window_closed(&mut self, player: PlayerId) {
        let Some((sid, (item, place))) =
            (self.players.get_mut(&player)).and_then(|p| Some((p.ship, p.hull_note.take()?)))
        else {
            return;
        };
        if self.ships.contains_key(&sid) {
            self.bought_event(sid, item, place);
            self.refresh_without_slots(sid);
        }
    }

    /// Событие 43 `OnPlayerBuyEq`: игроку, объект 1 — купленный предмет, параметр — ссылка на
    /// место, куда он лёг.
    fn bought_event(&mut self, sid: ShipId, item: u32, place: u32) {
        use mv_script::Value;
        self.ship_note(
            sid,
            crate::scripts::events::ON_PLAYER_BUY_EQ,
            Value::Dword(crate::scripts::REF_ITEM | item),
            Value::Dword(0),
            place as i32,
        );
    }

    /// Предмет `idx` магазина места `at` — покупателю: не надетый, без цели. Отметка «надет» корпуса прежняя: 1 — у
    /// снятого и проданного игроком.
    fn take_from_shop(&mut self, at: GoodsAt, idx: usize) -> Result<GearItem, Reject> {
        let shop = match at {
            GoodsAt::Planet(p) => &mut self.planets.get_mut(&p).ok_or(Reject::NoItem)?.shop,
            GoodsAt::Station(st) => &mut self.shop_station_mut(st).ok_or(Reject::NoItem)?.shop,
        };
        if idx >= shop.len() {
            return Err(Reject::NoItem);
        }
        let mut it = shop.remove(idx);
        it.installed &= it.kind == HULL;
        it.target = (0, 0);
        Ok(it)
    }

    /// Покупка корпуса: денег хватает на цену — корпус на склад игрока в этом месте
    /// (планета — вид места 0, станция — 1); не хватает — замена с зачётом остаточной цены своего корпуса (с навыком
    /// торговли), если у того нет запрета снятия: цена `max(1, цена − остаточная)`, старый корпус продан, новый —
    /// корпусом корабля.
    fn buy_hull(&mut self, sid: ShipId, at: GoodsAt, idx: usize, price: i64) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let money = i64::from(s.ai.money);
        if price <= money {
            let (place_kind, place) = at.place();
            let item = self.take_from_shop(at, idx)?;
            let bought = item.id;
            self.trade_event(true, &item, price, Some(at.place()));
            add_money(&mut self.ship_mut(sid)?.ai.money, -price);
            // Корпус без обмена — на склад: 35, а 43 с местом — после окна о покупке.
            self.store_hull(
                sid,
                crate::shipcmd::Place {
                    kind: place_kind,
                    id: place,
                },
                item,
            );
            self.rebuild_storage(sid);
            let place_ref = match place_kind {
                0 => crate::scripts::REF_PLANET | place,
                _ => crate::scripts::REF_SHIP | place,
            };
            match self.players.values_mut().find(|p| p.ship == sid) {
                Some(p) => p.hull_note = Some((bought, place_ref)),
                None => self.bought_event(sid, bought, place_ref),
            }
            return Ok(());
        }
        let old = hull(s)
            .filter(|h| !h.no_drop && !self.script_item(h.id))
            .ok_or(Reject::NoMoney)?;
        let (full, back) = (price, self.sell_price(s, old));
        let price = (price - back).max(1);
        if price > money {
            return Err(Reject::NoMoney);
        }
        // Обмен: оплата, 41 (К), старый корпус уничтожен (40), новый — первым, 41 (П нового),
        // места и пересчёт, 43 и второй пересчёт. До первого пересчёта код событий видит прежние показатели.
        let (new_id, old_item) = (self.shop_list(at)[idx].id, old.clone());
        add_money(&mut self.ship_mut(sid)?.ai.money, -price);
        let idx = if self.act_ready() {
            use mv_script::Value;
            let r = |i: u32| Value::Dword(crate::scripts::REF_ITEM | i);
            let ev = crate::scripts::events::ON_PLAYER_CHANGE_HULL;
            self.ship_note(sid, ev, r(new_id), r(old_item.id), 0);
            let Some(k) = self.shop_list(at).iter().position(|i| i.id == new_id) else {
                // Код события убрал корпус из магазина: сделки нет, деньги назад.
                add_money(&mut self.ship_mut(sid)?.ai.money, price);
                return Err(Reject::NoItem);
            };
            k
        } else {
            idx
        };
        // Отметка «надет» у товара магазина обычно 0 и такой остаётся; ячейка — 0.
        let mut new = self.take_from_shop(at, idx)?;
        new.cell = 0;
        self.trade_event(true, &new, full, Some(at.place()));
        self.trade_event(false, &old_item, back, Some(at.place()));
        (self.ship_mut(sid)?.gear.equipment).retain(|i| i.id != old_item.id);
        if self.act_ready() {
            self.destroyed_gear(&old_item);
        }
        self.ship_mut(sid)?.gear.equipment.insert(0, new);
        if self.act_ready() {
            use mv_script::Value;
            let ev = crate::scripts::events::ON_PLAYER_CHANGE_HULL;
            let f = crate::scripts::events::Fire::new(
                ev,
                Value::Dword(crate::scripts::REF_ITEM | new_id),
                Value::Dword(0),
                0,
            );
            self.link_event(new_id, sid, f);
        }
        self.fit_gear(sid);
        // Развод ячеек трюма: новый корпус занимает ячейку 0.
        crate::shipcmd::spread_hold_cells(&mut self.ship_mut(sid)?.gear.equipment);
        self.refresh_without_slots(sid);
        if self.act_ready() {
            self.bought_event(sid, new_id, crate::scripts::REF_SHIP | sid);
            self.refresh_without_slots(sid);
        }
        Ok(())
    }

    /// Ячейка склада игрока `sid` в месте вида `place_kind` (0 — планета, иначе станция) номер `place` для нового
    /// предмета без заданной ячейки: наименьший номер ≥ 0, не занятый на складе этого места
    /// (товарами и предметами).
    pub(crate) fn free_cell_at(&self, sid: ShipId, place_kind: u8, place: u32) -> i32 {
        let here = |ship: ShipId, kind: u8, p: u32| ship == sid && kind == place_kind && p == place;
        let goods = self
            .storage
            .iter()
            .filter(|x| here(x.ship, x.place_kind, x.place))
            .map(|x| x.cell);
        let items = self
            .stored_items
            .iter()
            .filter(|x| here(x.ship, x.place_kind, x.place))
            .map(|x| x.cell);
        let busy: std::collections::BTreeSet<i32> = goods.chain(items).collect();
        (0..).find(|c| !busy.contains(c)).unwrap_or(0)
    }

    pub(crate) fn second_free_cell_at(&self, sid: ShipId, place_kind: u8, place: u32) -> i32 {
        let first = self.free_cell_at(sid, place_kind, place);
        let here = |ship: ShipId, kind: u8, p: u32| ship == sid && kind == place_kind && p == place;
        let busy: std::collections::BTreeSet<i32> = self
            .storage
            .iter()
            .filter(|x| here(x.ship, x.place_kind, x.place))
            .map(|x| x.cell)
            .chain(
                self.stored_items
                    .iter()
                    .filter(|x| here(x.ship, x.place_kind, x.place))
                    .map(|x| x.cell),
            )
            .chain([first])
            .collect();
        (0..).find(|c| !busy.contains(c)).unwrap_or(first)
    }

    /// Картинка корабля по его корпусу: правило [`hull_graph`], у NPC — и п. 2 (пират клана, флагман,
    /// «старый» рейнджер — признак в прежнем имени) и рейнджер-женщина в корпусе `J`. Корпус без картинки, станция,
    /// доминатор, транклюкатор — прежняя. Под скриптовой подменой меняется своя, спрятанная.
    pub(crate) fn own_hull_graph(&mut self, sid: ShipId) {
        use crate::ai::view::{LABEL_DOMINATOR, LABEL_RANGER};
        use crate::drone::LABEL_TRANCLUCATOR;
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        if s.is_station()
            || s.look.dominator.is_some()
            || matches!(s.look.label, LABEL_DOMINATOR | LABEL_TRANCLUCATOR)
        {
            return;
        }
        let Some(h) = hull(s) else {
            return;
        };
        let letter = (h.special.as_ref()).map_or_else(String::new, |m| self.kind_graph(m));
        let Some(mut graph) = hull_graph(h, &letter) else {
            return;
        };
        let own = if s.look.script_chameleon {
            match &s.ai.before_script_graph {
                Some(g) => g,
                None => return,
            }
        } else {
            &s.graph
        };
        if s.player.is_none() {
            if h.hull_kind == 9 {
                if letter == "J"
                    && s.look.label == LABEL_RANGER
                    && s.race == 2
                    && (25..=32).contains(&s.ai.face)
                {
                    graph = "Ship.AkrinFemale.J".into();
                }
            } else if own.ends_with(".PirateClan") {
                if let Some((race, _)) = graph.rsplit_once('.') {
                    graph = format!("{race}.PirateClan");
                }
            } else if own.ends_with(".WarriorBig") || own.ends_with(".RangerOldFag") {
                return;
            }
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            if s.look.script_chameleon {
                s.ai.before_script_graph = Some(graph);
            } else {
                s.graph = graph;
            }
        }
    }

    pub fn restore_hull_graphs(&mut self) {
        for s in self.ships.values_mut().filter(|s| s.is_station()) {
            if hull(s).and_then(|h| hull_graph(h, "")).as_ref() != Some(&s.graph) {
                continue;
            }
            let own = (s.ai.before_script_graph.as_ref()).filter(|g| g.starts_with("Ruins."));
            let kind = usize::try_from(s.ship_type - 6)
                .ok()
                .and_then(|k| crate::ruins::KINDS.get(k));
            if let Some(g) = own.cloned().or(kind.map(|k| format!("Ruins.{k}"))) {
                s.graph = g;
            }
        }
        let ids: Vec<ShipId> = (self.players.values())
            .map(|p| p.ship)
            .filter(|id| (self.ships.get(id).and_then(hull)).is_some_and(|h| h.hull_kind == 9))
            .collect();
        for id in ids {
            self.own_hull_graph(id);
        }
    }

    /// Нормализация мест без перестановки трюма, затем картинка и скорость.
    pub(crate) fn fit_gear(&mut self, sid: ShipId) {
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        if hull(s).is_none() {
            return;
        }
        World::sync_hull_look(s);
        self.normalize_worn(sid);
        self.own_hull_graph(sid);
        let speed = self.formula_speed(&self.ships[&sid]);
        if let Some(s) = self.ships.get_mut(&sid) {
            s.speed = speed;
        }
        // Новый корпус под маскировкой — облик заново, как при замене на экране корабля.
        self.chameleon_relook(sid);
    }

    /// Надеть (`on`) или снять предмет. Надеть: не сломан; видов 43…49 — не больше одного каждого вида, видов 45…49 —
    /// только при месте в корпусе; орудий — не больше орудийных мест корпуса. Корпус не снимается.
    /// Где: на планете, у станции и в обычном космосе; в гипере и в бою аркады — артефакт, а снаряжение только с правилом
    /// партии «смена снаряжения в боях».
    pub(crate) fn install(&mut self, sid: ShipId, id: u32, on: bool) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if let Some(ai) = s.gear.artifacts.iter().position(|i| i.id == id) {
            if on {
                return Err(Reject::NoSlot);
            }
            if !s.gear.artifacts[ai].installed {
                return Err(Reject::NotNeeded);
            }
            // Прошедшее через руку — в конец списка.
            let list = &mut self.ship_mut(sid)?.gear.artifacts;
            let mut it = list.remove(ai);
            it.installed = false;
            it.target = (0, 0);
            let changed = it.clone();
            list.push(it);
            self.equip_event(&changed, false);
            self.normalize_places(sid);
            return Ok(());
        }
        let idx = s
            .gear
            .equipment
            .iter()
            .position(|i| i.id == id)
            .ok_or(Reject::NoItem)?;
        self.gear_slots_free(sid, sid)?;
        let it = &s.gear.equipment[idx];
        if it.kind == HULL || !(43..=WEAPON_LAST).contains(&it.kind) {
            return Err(Reject::NoSlot);
        }
        if it.installed == on {
            return Err(Reject::NotNeeded);
        }
        if on {
            // Сломанный поставить можно.
            let worn = |f: &dyn Fn(u8) -> bool| {
                s.gear
                    .equipment
                    .iter()
                    .filter(|i| i.installed && f(i.kind))
                    .count()
            };
            // Места — корпуса с поправками артефактов; корпуса нет — все.
            let slots = hull(s).map(|_| self.slot_counts(s));
            let busy = if is_weapon(it.kind) {
                worn(&is_weapon) >= slots.map_or(5, |c| usize::from(c.weapons))
            } else {
                let kind = it.kind;
                slots.is_some_and(|c| c.gear[usize::from(kind - 43)] == 0)
                    || worn(&|k| k == kind) > 0
            };
            if busy {
                return Err(Reject::NoSlot);
            }
        }
        // Прошедшее через руку — в конец списка, орудие теряет цель.
        let list = &mut self.ship_mut(sid)?.gear.equipment;
        let mut it = list.remove(idx);
        it.installed = on;
        it.target = (0, 0);
        let changed = it.clone();
        list.push(it);
        // Надел или снял — до нормализации и пересчёта.
        self.equip_event(&changed, on);
        // Новое орудие с занятым номером места — в первое свободное.
        self.normalize_places(sid);
        Ok(())
    }

    /// Починка корпуса в ангаре: денег нет — отказ «нет денег»; цена больше денег — частичная починка на все деньги,
    /// прочность `+= Round(деньги / цена · (вес − прочность))`; иначе прочность полная.
    fn repair_hull(&mut self, sid: ShipId) -> Result<(), Reject> {
        let (s, _) = self.hangar_of(sid)?;
        let h = hull(s).ok_or(Reject::NoItem)?;
        if h.hp >= h.size {
            return Err(Reject::NotNeeded);
        }
        let price = hull_repair_price_with(&self.rules.balance.factors, h);
        let money = i64::from(s.ai.money);
        if money <= 0 {
            return Err(Reject::NoMoney);
        }
        let (paid, hp) = if price > money {
            let add = (money as f64 / price as f64 * f64::from(h.size - h.hp)).round_ties_even();
            (money, (h.hp + add as i32).min(h.size))
        } else {
            (price, h.size)
        };
        let s = self.ship_mut(sid)?;
        add_money(&mut s.ai.money, -paid);
        if let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL) {
            h.hp = hp;
        }
        Ok(())
    }

    /// Починка предмета видов 43…68: состояние 100,
    /// «сломан» снимается; у орудий «за узлы» — лицензия места и узлы: протоплазма трюма и склада у планеты: узлов меньше нужного — [`Reject::NeedNodes`] с недостачей, хватает — сначала вопрос
    /// [`Reject::AskNodes`] (`nodes` — ответ «да»). Артефакт — [`World::repair_artifact`]. Починенный предмет сам встаёт
    /// на место ([`World::wear_from_hand`]).
    fn repair_item(&mut self, sid: ShipId, id: u32, nodes: bool) -> Result<(), Reject> {
        if self
            .ships
            .get(&sid)
            .is_some_and(|s| s.gear.artifacts.iter().any(|a| a.id == id))
        {
            return self.repair_artifact(sid, id);
        }
        // Место — планета с рынком или станция стыковки.
        if self.ships.get(&sid).ok_or(Reject::NoPlayer)?.hyper {
            return Err(Reject::InHyper);
        }
        let at = self.service_place(sid)?;
        let place = (at.kind, at.id);
        let s = &self.ships[&sid];
        let idx = s
            .gear
            .equipment
            .iter()
            .position(|i| i.id == id)
            .ok_or(Reject::NoItem)?;
        let it = &s.gear.equipment[idx];
        // Исследовательский зонд чинится, как прочее снаряжение.
        if !(43..=WEAPON_LAST).contains(&it.kind) && it.kind != crate::storage_page::SATELLITE {
            return Err(Reject::NotRepairable);
        }
        if !needs_repair_with(&self.rules.balance.stores, it) {
            return Err(Reject::NotNeeded);
        }
        // Отказы по порядку: отношение «плохо», технология, лицензия у орудий 13…15,
        // деньги, узлы у орудий «за узлы».
        self.bad_relation(sid)?;
        let s = &self.ships[&sid];
        let it = &s.gear.equipment[idx];
        if !self.repair_known(s, it) {
            return Err(Reject::TooAdvanced);
        }
        if self.node_weapon(it) && !self.repair_licensed(sid) {
            return Err(Reject::NoLicense);
        }
        let price = repair_price_with(&self.rules.balance.factors, it);
        if price > i64::from(s.ai.money) {
            return Err(Reject::NoMoney);
        }
        let need = self.repair_nodes(it);
        let have = self.service_nodes(sid, place);
        if need > have {
            // «Требуется ещё <NeedNode>» — недостача (`FormShip.RepairMsgNeedNode`).
            let short = need.saturating_sub(have);
            return Err(Reject::NeedNodes(short));
        }
        if need > 0 && !nodes {
            return Err(Reject::AskNodes(need, id));
        }
        let s = self.ship_mut(sid)?;
        add_money(&mut s.ai.money, -price);
        let it = &mut s.gear.equipment[idx];
        it.condition = 100.0;
        it.broken = false;
        self.spend_service_nodes(sid, place, need);
        self.wear_from_hand(sid, id);
        Ok(())
    }

    /// Починка артефакта: только там, где есть лицензия (главная пиратская планета, пиратская и
    /// научная база), отказы по порядку — отношение, технология, лицензия, деньги; цена — [`artifact_repair_price_with`].
    /// Починенный встаёт на место ([`World::wear_from_hand`]).
    fn repair_artifact(&mut self, sid: ShipId, id: u32) -> Result<(), Reject> {
        if self.ships.get(&sid).ok_or(Reject::NoPlayer)?.hyper {
            return Err(Reject::InHyper);
        }
        self.service_place(sid)?;
        let s = &self.ships[&sid];
        let idx = s
            .gear
            .artifacts
            .iter()
            .position(|i| i.id == id)
            .ok_or(Reject::NoItem)?;
        let it = &s.gear.artifacts[idx];
        if !ARTIFACTS.contains(&it.kind) {
            return Err(Reject::NotRepairable);
        }
        if !needs_repair_with(&self.rules.balance.stores, it) {
            return Err(Reject::NotNeeded);
        }
        self.bad_relation(sid)?;
        let s = &self.ships[&sid];
        let it = &s.gear.artifacts[idx];
        if !self.repair_known(s, it) {
            return Err(Reject::TooAdvanced);
        }
        if !self.repair_licensed(sid) {
            return Err(Reject::NoLicense);
        }
        let price = artifact_repair_price_with(&self.rules.balance.factors, it);
        if price > i64::from(s.ai.money) {
            return Err(Reject::NoMoney);
        }
        let s = self.ship_mut(sid)?;
        add_money(&mut s.ai.money, -price);
        let it = &mut s.gear.artifacts[idx];
        it.condition = 100.0;
        it.broken = false;
        self.wear_from_hand(sid, id);
        Ok(())
    }

    /// Заправка до полного бака: если `0 < цена ≤ деньги` — бак полный, частичной нет.
    fn refuel(&mut self, sid: ShipId) -> Result<(), Reject> {
        let (s, p) = self.hangar_of(sid)?;
        let price = match p {
            Some(p) => fuel_cost(self, s, p),
            None => crate::ai::trade::fuel_cost_owner(self, s, 6),
        };
        if price <= 0 {
            return Err(Reject::NotNeeded);
        }
        if price > i64::from(s.ai.money) {
            return Err(Reject::NoMoney);
        }
        let s = self.ship_mut(sid)?;
        add_money(&mut s.ai.money, -price);
        if let Some(t) = s
            .gear
            .equipment
            .iter_mut()
            .find(|i| i.kind == TANK && i.installed)
        {
            t.fuel = u32::from(t.cap);
        }
        Ok(())
    }
}
