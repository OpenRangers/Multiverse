use crate::ai::fear;
use crate::ai::items::{current_wealth, free_space};
use crate::ai::power::{accepts_ransom, chance, hull_percent, strength};
use crate::ai::relation::relation;
use crate::ai::rng::ShipRng;
use crate::ai::view::*;
use crate::cmd::Reject;
use crate::econ::rd;
use crate::hail::{Hail, HailKind};
use crate::model::*;
use crate::money::Size;
use crate::ship_talk::{ShipAct, ShipLine, ShipTalk, follows, in_open_space, level, ordinary};
use crate::speed::lerp_clamped;
use crate::talk::yellow;

/// Причины ухода напарника (поле `money` оклика): срок, срок при малом лидерстве, разрыв, бунт.
pub const LEAVE_END: u32 = 0;
pub const LEAVE_END_LOW: u32 = 1;
pub const LEAVE_BREAK: u32 = 2;
pub const LEAVE_RIOT: u32 = 3;
/// Уход пирата по «рейтингу»: пиратов-напарников у лидера больше допустимого.
pub const LEAVE_RATING: u32 = 4;

/// Товар экрана торговли с кораблём: у собеседника, цена покупки игроком, цена продажи с навыком игрока,
/// пределы покупки и продажи.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShipGoods {
    pub count: u32,
    pub buy: u32,
    pub sell: u32,
    pub max_buy: u32,
    pub max_sell: u32,
}

/// Экран товаров «космос» для клиента: восемь товаров, место и деньги собеседника.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShipTradeView {
    pub goods: [ShipGoods; 8],
    pub space: i32,
    pub money: u32,
}

/// Приказ напарнику, который можно отдать «всем».
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MateOrder {
    FlyToMe,
    Land,
    Jump,
    /// Пирату-напарнику: совместная атака корабля.
    Attack(ShipId),
}

/// Цена продажи с навыком `level` между ценой покупки `buy` и базовой `base`.
fn skill_price(cfg: &crate::balance::Factors, buy: i64, base: i64, level: i32) -> i64 {
    let p = cfg.trade[level.clamp(0, 6) as usize];
    i64::from(rd(p * (buy - base) as f64 * 0.01 + base as f64)).max(1)
}

/// Корабли галактики, у которых напарник — `leader` (ведомые), по номеру.
pub(crate) fn followers(w: &World, leader: ShipId) -> Vec<ShipId> {
    w.ships
        .values()
        .filter(|s| s.ai.partner == leader && s.id != leader)
        .map(|s| s.id)
        .collect()
}

/// Блок ключей разговора с напарником: пират — `Pirate`, иначе `Partner`.
pub(crate) fn mate_block(k: &Ship) -> &'static str {
    if k.look.label == LABEL_PIRATE {
        "Pirate"
    } else {
        "Partner"
    }
}

/// Пираты-напарники лидера `leader` — записи его списка, и уволенные тоже: пират, с которым игрок расстался
/// сам, из списка не уходит, пока не уйдёт от лидера по своей проверке или не погибнет. Ведомый-пират без
/// записи — в конце.
pub(crate) fn pirate_mate_list(w: &World, leader: ShipId) -> Vec<ShipId> {
    let Some(l) = w.ships.get(&leader) else {
        return Vec::new();
    };
    let mut out: Vec<ShipId> = (l.ai.pirate_partners.iter().copied())
        .filter(|id| w.ships.contains_key(id))
        .collect();
    let more = followers(w, leader)
        .into_iter()
        .filter(|id| w.ships[id].look.label == LABEL_PIRATE && !out.contains(id))
        .collect::<Vec<_>>();
    out.extend(more);
    out
}

pub(crate) fn pirate_mates(w: &World, leader: ShipId) -> usize {
    pirate_mate_list(w, leader).len()
}

/// Предел пиратов-напарников игрока `i`: +1 при пиратской карьере > 60, +1 при > 75, +1 — выдающийся пират,
/// +1 — пиратская лицензия; для проверки ухода по «рейтингу» (`rating`) — ещё +1 при карьере > 50.
pub(crate) fn pirate_cap(w: &World, i: &Ship, rating: bool) -> usize {
    let terms = &w.rules.balance.contract;
    let c = i.ai.career[crate::rank::PIRATE];
    usize::from(rating && c > terms.rating)
        + usize::from(c > terms.mate)
        + usize::from(c > terms.second_mate)
        + usize::from(w.ai.outstanding[crate::rank::PIRATE] == i.id)
        + usize::from(i.pirate_licensed())
}

/// Месяцы найма `м(С)`: сумма `sum`, богатство нанимаемого `w`, его отношение к нанимателю `rel`; сумма
/// меньше `w / 45` — 0.
pub(crate) fn hire_months(world: &World, sum: f64, w: f64, rel: f64) -> u32 {
    let terms = &world.rules.balance.contract;
    if sum < w / terms.cheap {
        return 0;
    }
    let m = lerp_clamped(
        sum,
        w / terms.cheap,
        terms.months_min,
        w / terms.full,
        terms.months_max,
    ) * lerp_clamped(rel, terms.neutral, terms.short, 100.0, terms.long);
    rd(m).max(0) as u32
}

/// Цель приказа `К` — та же, что у игрока: вид приказа `К` и звезда, где он
/// стоит, не важны.
fn same_goal(me: &Ship, k: &Ship) -> bool {
    use crate::ai::ranger::order_object;
    order_object(&me.order) == order_object(&k.order)
}

impl World {
    // ---------------------------------------------------------------- меню

    /// Полное имя со ссылкой при защите и выборе общей цели.
    pub(crate) fn full_ship_link(&self, me: &Ship, target: &Ship) -> String {
        format!(
            "{}{}",
            self.card_name(target),
            crate::talk::ship_link(me, target)
        )
    }

    /// Общий порог «союзник по силе».
    fn ally_by_strength(&self, v: &View, i: &Ship, s: &Ship) -> bool {
        let (pi, pk) = (strength(v, i), strength(v, s));
        let score = f64::from(relation(v, s, i))
            + lerp_clamped(
                pi,
                self.rules.balance.contract.weak * pk,
                0.0,
                self.rules.balance.contract.strong * pk,
                100.0,
            );
        let bar = match s.look.label {
            LABEL_TRANSPORT => self.rules.balance.contract.transport,
            LABEL_RANGER => self.rules.balance.contract.ranger,
            LABEL_PIRATE => self.rules.balance.contract.pirate,
            LABEL_MILITARY => self.rules.balance.contract.military,
            _ => f64::INFINITY,
        };
        score > bar
    }

    fn targets_pickup(it: &GearItem, pickups: &[u32]) -> bool {
        it.installed
            && (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&it.kind)
            && it.target.0 == crate::targets::TARGET_ITEM
            && pickups.contains(&it.target.1)
    }

    fn preserve_items(&mut self, me: ShipId, k: ShipId) -> ShipTalk {
        let i = &self.ships[&me];
        let s = &self.ships[&k];
        let v = View::new(self);
        let attitude = relation(&v, s, i);
        let kind = crate::hail::sender_kind(s);
        if level(attitude) == 0 && !fear::of(&v, s) {
            return self.say_menu(me, k, "Talk.PreserveItems.ComputerNotFearAndWar");
        }
        let ok = attitude >= 60 || self.ally_by_strength(&v, i, s);
        if ok {
            let pickups = i.ai.pickups.clone();
            if let Some(ship) = self.ships.get_mut(&k) {
                for it in &mut ship.gear.equipment {
                    if Self::targets_pickup(it, &pickups) {
                        it.target = (0, 0);
                    }
                }
            }
        }
        let suffix = if ok { "Ok" } else { "No" };
        self.say_menu(me, k, &format!("Talk.PreserveItems.{kind}{suffix}"))
    }

    pub(crate) fn deal_lines(&self, me: &Ship, k: &Ship, out: &mut Vec<ShipLine>) {
        if !ordinary(k) {
            return;
        }
        let v = View::new(self);
        let line = |key: &str, act: ShipAct| ShipLine {
            text: self.player_says(me, k, key).replace("<Ranger>", &k.name),
            act,
        };
        let partner = k.ai.partner == me.id;
        // «Защити <цель>».
        if !crate::cloak::on_ordinary(self, me, k)
            && let Some(c) = self.protect_target(&v, me, k)
        {
            out.push(ShipLine {
                text: self
                    .player_says(me, k, "Talk.Protect.PlayerSend")
                    .replace("<Target>", &self.full_ship_link(me, &self.ships[&c])),
                act: ShipAct::Protect(c),
            });
        }
        let pirate = k.look.label == LABEL_PIRATE;
        if !(pirate && partner || crate::cloak::on_ordinary(self, me, k))
            && k.gear
                .equipment
                .iter()
                .any(|it| Self::targets_pickup(it, &me.ai.pickups))
        {
            out.push(line(
                "Talk.PreserveItems.PlayerSend",
                ShipAct::PreserveItems,
            ));
        }
        let b = mate_block(k);
        if k.look.label == LABEL_RANGER || pirate {
            if partner {
                if !follows(k, me.id) {
                    out.push(line(
                        &format!("Talk.{b}.FlyToMe"),
                        ShipAct::Mate(MateOrder::FlyToMe),
                    ));
                }
                if pirate {
                    out.push(line("Talk.Pirate.Attack", ShipAct::MateTargets));
                }
                if let Some(name) = self.land_object(me, k) {
                    out.push(ShipLine {
                        text: self
                            .player_says(me, k, &format!("Talk.{b}.LandingToObject"))
                            .replace("<ObjectName>", &yellow(&name)),
                        act: ShipAct::Mate(MateOrder::Land),
                    });
                }
                if me.order.kind == OrderKind::Jump && !same_goal(me, k) {
                    out.push(ShipLine {
                        text: self
                            .player_says(me, k, &format!("Talk.{b}.FlyToStar"))
                            .replace("<Star>", &yellow(&self.star_name(me.order.obj))),
                        act: ShipAct::Mate(MateOrder::Jump),
                    });
                }
                // Свой корпус и без отметки «надет» — не груз; именной предмет скрипта — тоже, а
                // безымянная привязка и запрет выброса не мешают.
                let hull = crate::shipcmd::own_hull(&k.gear.equipment);
                let free = |i: &GearItem| {
                    !i.installed && Some(i.id) != hull && !crate::aim::named_script_item(self, i.id)
                };
                let loose = k.ai.cargo.iter().any(|c| c.count > 0)
                    || (k.gear.equipment.iter().chain(&k.gear.artifacts)).any(free);
                if (loose || !self.scan_pierces(me, k)) && !pirate {
                    out.push(line("Talk.Partner.PlayerSendDropCargo", ShipAct::DropCargo));
                }
                out.push(line(&format!("Talk.{b}.FinancesCheck"), ShipAct::Finances));
                out.push(line(
                    &format!("Talk.{b}.PlayerDismissSend"),
                    ShipAct::Dismiss,
                ));
            } else if pirate {
                // Пиратское напарничество: независимый пират или пират клана вида 0; узнавание и деньги не
                // проверяются.
                if k.owner != OWNER_PIRATES || k.look.pirate_kind == 0 {
                    out.push(line("Talk.Pirate.PlayerSend", ShipAct::Partner));
                }
            } else if me.ai.money > 0
                && followers(self, me.id).len() < self.rules.balance.contract.followers
            {
                out.push(line("Talk.Partner.PlayerSend", ShipAct::Partner));
            }
        }
        // Торговля: рейнджер, транспорт, пират.
        if k.look.label == LABEL_TRANSPORT
            || (!partner && matches!(k.look.label, LABEL_RANGER | LABEL_PIRATE))
        {
            out.push(line("Talk.Trade.PlayerSend", ShipAct::Trade));
        }
    }

    pub(crate) fn deal_answer(
        &mut self,
        me: ShipId,
        k: ShipId,
        act: &ShipAct,
        talk: &ShipTalk,
    ) -> Option<ShipTalk> {
        let terms = &self.rules.balance.contract;
        Some(match *act {
            ShipAct::Trade => self.trade_open(me, k),
            ShipAct::TradeGo => {
                self.trade_form_events(me, k, true);
                ShipTalk {
                    trade: true,
                    ..talk.clone()
                }
            }
            ShipAct::TradeBreak => self.say_menu(me, k, "Talk.Trade.AfterBreak"),
            ShipAct::Protect(c) => self.protect(me, k, c),
            ShipAct::PreserveItems => self.preserve_items(me, k),
            ShipAct::Partner => self.partner_open(me, k),
            ShipAct::PartnerOk => self.partner_agree(me, k, talk.money),
            ShipAct::PartnerLess => self.partner_bargain(me, k, talk.money / terms.step),
            ShipAct::PartnerMore => {
                let cap = self.ships[&me].ai.money;
                self.partner_bargain(me, k, talk.money.saturating_mul(terms.step).min(cap))
            }
            ShipAct::Mate(o) => self.mate_order(me, k, o),
            ShipAct::MateTargets => self.mate_targets(me, k),
            // «Всем» и «только ты» закрывают разговор. Приказ в строке — тот, о котором спросили; раздаётся
            // текущий приказ собеседника.
            ShipAct::ForAll(_) => {
                self.order_for_all(me, k);
                return None;
            }
            ShipAct::ForYou => return None,
            ShipAct::DropCargo => self.drop_cargo_ask(me, k),
            ShipAct::Finances => self.finances(me, k),
            ShipAct::GiftOffer => {
                let w = current_wealth(&self.ships[&k]);
                let start = f64::from(self.ships[&me].ai.money).min((w / terms.gift_div).floor());
                self.gift_bargain(me, k, start as u32)
            }
            ShipAct::GiftLess => self.gift_bargain(me, k, talk.money / terms.step),
            ShipAct::GiftMore => {
                let cap = self.ships[&me].ai.money;
                let sum = talk.money.saturating_mul(terms.step).min(cap);
                self.gift_bargain(me, k, sum)
            }
            ShipAct::GiftSend => self.gift_send(me, k, talk.money),
            ShipAct::Dismiss => self.dismiss_ask(me, k),
            // После любого из трёх ответов — только «выход».
            ShipAct::DismissNo => {
                let t = self.ship_says(
                    &self.ships[&me],
                    &self.ships[&k],
                    &self.mate_key(k, "ComputerDismissNo"),
                );
                self.say_exit(me, k, t)
            }
            ShipAct::DismissGood => {
                self.part(k, me);
                let t = self.ship_says(
                    &self.ships[&me],
                    &self.ships[&k],
                    &self.mate_key(k, "ComputerDismissGood"),
                );
                self.say_exit(me, k, t)
            }
            ShipAct::DismissBad => {
                self.part_badly(k, me);
                let t = self.ship_says(
                    &self.ships[&me],
                    &self.ships[&k],
                    &self.mate_key(k, "ComputerDismissBad"),
                );
                self.say_exit(me, k, t)
            }
            _ => return None,
        })
    }

    // ---------------------------------------------------------------- торговля

    /// Имя предмета, который подбирает `К`: первый из его списка подбора в звезде; товар —
    /// `Items.Goods.Name.<n>`, прочее — общее имя предмета.
    fn picked_item_name(&self, k: &Ship) -> String {
        let Some(it) = k.ai.pickups.iter().find_map(|id| {
            (self.ai.space_gear.get(id).cloned()).or_else(|| self.space_item_gear(k.star, *id))
        }) else {
            return String::new();
        };
        if it.kind <= 7 {
            self.lines_opt(&format!("Items.Goods.Name.{}", it.kind + 1))
                .unwrap_or_default()
        } else {
            self.item_name(&it)
        }
    }

    /// «Место `К`» — свободное место трюма минус желаемое свободное место.
    fn trade_space(&self, k: &Ship) -> i32 {
        let v = View::new(self);
        let free = free_space(k);
        let want = match k.look.label {
            LABEL_TRANSPORT => {
                let hull = v.hull_points(k).map_or(0, |h| h.0);
                crate::ai::buy::desired_free_with(&self.rules.balance.factors, k.ai.sub_kind, hull)
                    as i32
            }
            LABEL_PIRATE => crate::ai::items::desired_free(&v, k, k.look.pirate_kind != 0),
            LABEL_RANGER => crate::ai::ranger::desired_free(&v, k),
            _ => 0,
        };
        free - want
    }

    /// Цена покупки игроком у `К` и базовая цена продажи товара `g` — по трюму `К` сейчас.
    fn trade_prices(&self, k: &Ship, g: usize) -> (i64, i64) {
        let terms = &self.rules.balance.contract;
        let b = self.price_bounds()[g];
        let (mid, min) = (f64::from(b.mid), b.min);
        let c = k.ai.cargo[g];
        if c.count > 0 {
            let avg = f64::from(c.cost) / f64::from(c.count);
            (
                i64::from(rd((mid * terms.ask).max(avg * terms.ask_floor))),
                i64::from(rd(f64::from(min).max(avg * terms.bid))),
            )
        } else {
            (i64::from(rd(mid * terms.ask)), i64::from(min))
        }
    }

    /// Экран торговли игрока `me` с кораблём `k`: цены, пределы, место и деньги `К`.
    pub fn ship_trade_view(&self, me: ShipId, k: ShipId) -> Option<ShipTradeView> {
        let (i, s) = (self.ships.get(&me)?, self.ships.get(&k)?);
        let space = self.trade_space(s);
        let (my_skill, k_skill) = (self.trade_skill(i), self.trade_skill(s));
        let goods = std::array::from_fn(|g| {
            let (buy, base) = self.trade_prices(s, g);
            let buy = buy.max(1);
            let sell = skill_price(&self.rules.balance.factors, buy, base, my_skill);
            let k_sell = skill_price(&self.rules.balance.factors, buy, base, k_skill);
            let have = s.ai.cargo[g].count;
            let max_buy = i64::from(have)
                .min(i64::from(free_space(i).max(0)))
                .min(i64::from(i.ai.money) / buy);
            let max_sell = i64::from(i.ai.cargo[g].count)
                .min(i64::from(space.max(0)))
                .min(i64::from(s.ai.money) / k_sell);
            ShipGoods {
                count: have,
                buy: buy as u32,
                sell: sell as u32,
                max_buy: max_buy.max(0) as u32,
                max_sell: max_sell.max(0) as u32,
            }
        });
        Some(ShipTradeView {
            goods,
            space,
            money: s.ai.money,
        })
    }

    /// «Торговля»: отказы по порядку — текст, «прервать» и «выход»; иначе «могу купить» / «места нет» и
    /// «к товарам».
    fn trade_open(&mut self, me: ShipId, k: ShipId) -> ShipTalk {
        let terms = &self.rules.balance.contract;
        let v = View::new(self);
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let partner = s.ai.partner == me;
        let at_war = s.ai.enemy != 0
            && self.ships.get(&s.ai.enemy).is_some_and(|e| {
                e.ai.enemy == s.id
                    || follows(s, e.id)
                    || e.gear
                        .equipment
                        .iter()
                        .any(|it| it.target == (crate::targets::TARGET_SHIP, s.id))
                    || s.gear
                        .equipment
                        .iter()
                        .any(|it| it.target == (crate::targets::TARGET_SHIP, e.id))
            });
        let picking = !s.ai.pickups.is_empty() && s.order.kind == OrderKind::Fly;
        let food = self.price_bounds()[0].mid;
        let space = self.trade_space(s);
        let no_goods = s.ai.cargo.iter().all(|c| c.count == 0);
        let d2 = (i.x - s.x).powi(2) + (i.y - s.y).powi(2);
        let refusal = if level(relation(&v, s, i)) < terms.min_level {
            Some("Talk.Trade.AnswerBadRelations")
        } else if at_war && !partner {
            Some("Talk.Trade.AnswerWar")
        } else if picking && !partner {
            Some("Talk.Trade.AnswerAlreadyTakeItem")
        } else if no_goods && (space <= 0 || i64::from(s.ai.money) < i64::from(food)) {
            Some("Talk.Trade.AnswerNoNeedGoods")
        } else if d2 > terms.trade_distance2 {
            Some("Talk.Trade.AnswerBigDist")
        } else {
            None
        };
        let line = |key: &str, act: ShipAct| ShipLine {
            text: self.player_says(i, s, key),
            act,
        };
        let mut answers = Vec::new();
        let text = match refusal {
            Some(key) => self
                .ship_says(i, s, key)
                .replace("<Item>", &yellow(&self.picked_item_name(s))),
            None => {
                answers.push(line("Talk.Trade.TradeGo", ShipAct::TradeGo));
                let key = if space > 0 {
                    "Talk.Trade.TradeOkMayBuyOk"
                } else {
                    "Talk.Trade.TradeOkMayBuyNo"
                };
                self.ship_says(i, s, key)
                    .replace("<Cnt>", &space.max(0).to_string())
            }
        };
        answers.push(line("Talk.Trade.TradeBreak", ShipAct::TradeBreak));
        answers.push(line("Talk.Exit", ShipAct::Exit));
        ShipTalk {
            ship: k,
            text,
            answers,
            ..ShipTalk::default()
        }
    }

    /// Открытый экран торговли игрока: (корабль игрока, собеседник).
    fn trade_pair(&self, player: PlayerId) -> Result<(ShipId, ShipId), Reject> {
        let p = self.players.get(&player).ok_or(Reject::NoPlayer)?;
        let t = p
            .ship_talk
            .as_ref()
            .filter(|t| t.trade)
            .ok_or(Reject::NoTalk)?;
        if !self.ships.contains_key(&t.ship) {
            return Err(Reject::NoTalk);
        }
        Ok((p.ship, t.ship))
    }

    /// Купить у собеседника `count` единиц товара `kind`: не больше его товара, места и денег игрока.
    pub(crate) fn ship_trade_buy(
        &mut self,
        player: PlayerId,
        kind: u8,
        count: u32,
    ) -> Result<(), Reject> {
        let (me, k) = self.trade_pair(player)?;
        let g = usize::from(kind);
        if g >= 8 || count == 0 {
            return Err(Reject::NoGoods);
        }
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let price = self.trade_prices(s, g).0.max(1);
        let n = i64::from(count);
        if s.ai.cargo[g].count < count {
            return Err(Reject::NoGoods);
        }
        if i64::from(free_space(i)) < n {
            return Err(Reject::NoSpace);
        }
        let cost = n * price;
        if cost > i64::from(i.ai.money) {
            return Err(Reject::NoMoney);
        }
        let c32 = cost.min(i64::from(u32::MAX)) as u32;
        if let Some(s) = self.ships.get_mut(&k) {
            s.ai.money = s.ai.money.saturating_add(c32);
            let c = &mut s.ai.cargo[g];
            c.count -= count;
            c.cost = c.cost.wrapping_sub(c32 as i32);
            s.gear.cargo = s.gear.cargo.saturating_sub(count);
        }
        if let Some(i) = self.ships.get_mut(&me) {
            i.ai.money -= c32;
            let c = &mut i.ai.cargo[g];
            c.count = c.count.saturating_add(count);
            c.cost = c.cost.wrapping_add(c32 as i32);
            c.bought = c.bought.saturating_add(count);
            c.paid = c.paid.saturating_add(c32);
            i.gear.cargo = i.gear.cargo.saturating_add(count);
        }
        self.goods_deal_event(me, kind, (count, cost), None, false);
        self.market_reopened(me);
        Ok(())
    }

    /// Продать собеседнику `count` единиц товара `kind`: не больше груза игрока, места `К` и денег `К` (по
    /// цене с навыком `К`); сделка — по цене с навыком игрока.
    pub(crate) fn ship_trade_sell(
        &mut self,
        player: PlayerId,
        kind: u8,
        count: u32,
    ) -> Result<(), Reject> {
        let (me, k) = self.trade_pair(player)?;
        let g = usize::from(kind);
        if g >= 8 || count == 0 {
            return Err(Reject::NoGoods);
        }
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let have = i.ai.cargo[g].count;
        if have < count {
            return Err(Reject::NoGoods);
        }
        let n = i64::from(count);
        if i64::from(self.trade_space(s)) < n {
            return Err(Reject::NoSpace);
        }
        let (buy, base) = self.trade_prices(s, g);
        let buy = buy.max(1);
        let k_price = skill_price(&self.rules.balance.factors, buy, base, self.trade_skill(s));
        if n * k_price > i64::from(s.ai.money) {
            return Err(Reject::NoMoney);
        }
        let price = skill_price(&self.rules.balance.factors, buy, base, self.trade_skill(i));
        // Предел — по навыку собеседника, а сделка идёт целиком: чего ему не хватило, берётся ниоткуда.
        let gain = (n * price).min(i64::from(i32::MAX)) as u32;
        let part = crate::planetcmd::bought_part(&i.ai.cargo[g], count);
        if let Some(s) = self.ships.get_mut(&k) {
            s.ai.money = s.ai.money.saturating_sub(gain);
            let c = &mut s.ai.cargo[g];
            c.count = c.count.saturating_add(count);
            c.cost = c.cost.wrapping_add(gain as i32);
            s.gear.cargo = s.gear.cargo.saturating_add(count);
        }
        let k_trade = self.rules.balance.difficulty.event(self.ai.difficulty[1]);
        if let Some(i) = self.ships.get_mut(&me) {
            i.ai.money = i.ai.money.saturating_add(gain);
            crate::death::take_cargo(&mut i.ai.cargo[g], count);
            i.gear.cargo = i.gear.cargo.saturating_sub(count);
        }
        // Продажа кораблю — тоже `DEALER`.
        self.ach_add(me, "DEALER", gain);
        let illegal = self.goods_deal_event(me, kind, (count, i64::from(gain)), Some(part), false);
        if let Some(i) = self.ships.get_mut(&me) {
            let smuggle = illegal && i.owner == crate::ai::view::OWNER_PIRATES;
            crate::career::sell_exp_with(i, g, count, price, smuggle, k_trade, &self.rules.balance);
        }
        if illegal {
            self.smuggling_penalty(
                me,
                self.ships.get(&me).and_then(|s| s.planet),
                i64::from(gain),
                Some(count),
            );
        }
        self.market_reopened(me);
        Ok(())
    }

    pub(crate) fn ship_trade_close(&mut self, player: PlayerId) -> Result<(), Reject> {
        let (me, k) = self.trade_pair(player)?;
        // Рынок закрыт (25), окно разговора снова показано (24), затем текст и меню заново, с третьим блоком.
        if let Some(t) = (self.players.get_mut(&player)).and_then(|p| p.ship_talk.as_mut()) {
            t.trade = false;
        }
        self.trade_form_events(me, k, false);
        if !self.ships.contains_key(&k) {
            self.ship_talk_end(player);
            return Ok(());
        }
        let text = self.ship_says(&self.ships[&me], &self.ships[&k], "Talk.Trade.AfterTrade");
        self.script_flow.leave_talk = false;
        let t = self.ship_menu3(me, k, text, true);
        self.set_ship_talk(player, t);
        Ok(())
    }

    /// Уход в торговлю с кораблём `k` (`open`) и возврат: окно разговора закрыто — 25 игроку и
    /// собеседнику, рынок открыт — 24 игроку; обратно — 25 рынка, затем 24 разговора.
    pub(crate) fn trade_form_events(&mut self, me: ShipId, k: ShipId, open: bool) {
        if open {
            self.talk_form_events(me, k, false);
            self.market_form_event(me, true);
        } else {
            self.market_form_event(me, false);
            self.talk_form_events(me, k, true);
        }
    }

    /// Рынок торговли в космосе открыт или закрыт: 24 / 25 игроку, верхний экран — рынок.
    fn market_form_event(&mut self, me: ShipId, open: bool) {
        let old = self.form_now.replace("GoodsShop");
        self.form_event(me, open);
        self.form_now = old;
    }

    /// Сделка, отмена окна количества или отказ при продаже в космосе: рынок переоткрывается — 25, затем 24.
    pub(crate) fn market_reopened(&mut self, me: ShipId) {
        self.market_form_event(me, false);
        self.market_form_event(me, true);
    }

    // ---------------------------------------------------------------- «защити»

    /// Цель пункта «защити»: приказ `К` — корабль `Ц` (не станция, не игрок), `Ц` к игроку выше «войны», `Ц` не
    /// следует за `К`, `К` к `Ц` — «война», игрок не напарник `К`.
    fn protect_target(&self, v: &View, me: &Ship, k: &Ship) -> Option<ShipId> {
        if k.ai.partner == me.id || k.order.kind != OrderKind::Follow {
            return None;
        }
        let c = self.ships.get(&k.order.obj)?;
        (c.id != me.id
            && !c.is_station()
            && level(relation(v, c, me)) > 0
            && !follows(c, k.id)
            && level(relation(v, k, c)) == 0)
            .then_some(c.id)
    }

    /// Ответ на «защити `c`» и при согласии — его исполнение; после любого ответа — только «выход».
    fn protect(&mut self, me: ShipId, k: ShipId, c: ShipId) -> ShipTalk {
        let Some(target) = self.ships.get(&c).filter(|x| x.star == self.ships[&k].star) else {
            return self.greet_menu(me, k);
        };
        // Жёлтая подстановка только в реплике собеседника.
        let target_name = yellow(&self.full_ship_link(&self.ships[&me], target));
        let kind = crate::hail::sender_kind(&self.ships[&k]);
        // Третье — исполняется ли перед «выходом» третий блок скриптов: у отказов пп. 1 и 2.
        let (agree, key, blocks) = {
            let v = View::new(self);
            let (i, s) = (&self.ships[&me], &self.ships[&k]);
            let war = level(relation(&v, s, i)) == 0;
            if !fear::of(&v, s) && war {
                (
                    false,
                    "Talk.Protect.ComputerNotFearAndWar".to_string(),
                    true,
                )
            } else if self.truce_refusal(target, s).is_some() {
                let key = if war {
                    "Talk.Protect.ComputerNotFearAndWar".to_string()
                } else {
                    format!("Talk.Protect.{kind}No")
                };
                (false, key, true)
            } else if self.ally_by_strength(&v, i, s) {
                (true, format!("Talk.Protect.{kind}Ok"), false)
            } else {
                (false, format!("Talk.Protect.{kind}No"), false)
            }
        };
        if !agree {
            let t = self
                .ship_says(&self.ships[&me], &self.ships[&k], &key)
                .replace("<Target>", &target_name);
            // Строки вставок стираются, но замена приветствия вытесняет текст отказа.
            let t = if blocks {
                self.answer_menu(me, k, t).text
            } else {
                t
            };
            return self.say_exit(me, k, t);
        }
        // 1. Заранее: может ли цель оторваться, боится ли она `К`, награда.
        let (hide, afraid, reward) = {
            let v = View::new(self);
            let (s, t) = (&self.ships[&k], &self.ships[&c]);
            let owner = t.owner.clamp(0, 7) as u8;
            let small = self.galaxy_money(Size::Small, owner) as f64
                / self.rules.balance.contract.cover_div;
            let mini =
                self.galaxy_money(Size::Mini, owner) as f64 / self.rules.balance.contract.cover_div;
            let ch = chance(&v, t, s);
            (
                crate::ai::extort::can_hide(&v, &self.with_shown_path(t), s)
                    && hull_percent(&v, t) > self.rules.balance.contract.hide_hp,
                accepts_ransom(&v, t, s),
                i64::from(rd(lerp_clamped(
                    ch,
                    self.rules.balance.contract.cover,
                    small,
                    1.0,
                    mini,
                )))
                .max(0),
            )
        };
        // 2–3. Вражда снята, отношения +15, перемирие `К` := `Ц`.
        let (k_ranger, c_ranger) = (
            self.ships[&k].look.label == LABEL_RANGER,
            self.ships[&c].look.label == LABEL_RANGER,
        );
        for (a, b) in [(k, c), (c, k)] {
            if let Some(s) = self.ships.get_mut(&a)
                && s.ai.enemy == b
            {
                s.ai.enemy = 0;
            }
        }
        if k_ranger {
            self.bump_relation(c, k, 15);
        }
        if c_ranger {
            self.bump_relation(k, c, 15);
        }
        if let Some(s) = self.ships.get_mut(&k) {
            s.ai.truce = c;
        }
        // 4. Сутки `К` заново.
        self.repeat_ship_day(k);
        // 5–7. Приказ на цель снят, цели друг на друга сняты, перемирие по общему правилу.
        self.protect_redirect(k, c);
        self.make_truce(k, c);
        // 8. Отношение цели к игроку +50; активности игрока.
        self.bump_relation(c, me, 50);
        let (k_pirate, c_pirate) = (
            self.ships[&k].look.label == LABEL_PIRATE,
            self.ships[&c].look.label == LABEL_PIRATE,
        );
        if let Some(i) = self.ships.get_mut(&me) {
            if k_pirate {
                crate::rank::add_activity(
                    i,
                    crate::rank::WARRIOR,
                    self.rules.balance.contract.warrior,
                );
            }
            if c_pirate {
                crate::rank::add_activity(
                    i,
                    crate::rank::PIRATE,
                    self.rules.balance.contract.extort,
                );
            }
        }
        // 9. Текст `К`; 10. ответ цели.
        let text = self
            .ship_says(&self.ships[&me], &self.ships[&k], &key)
            .replace("<Target>", &target_name);
        // Запрет разговора у любого из двух — реплики в эфире нет.
        let silent = self.ships[&c].ai.no_talk || self.ships[&me].ai.no_talk;
        if let Some(reply) = (self.protect_reply(me, c, hide, afraid, reward)).filter(|_| !silent) {
            self.upsert_message(
                me,
                "",
                1,
                self.day as i32,
                // Реплика одного корабля игроку: полное имя, строка из пробела, текст.
                format!("{}\r\n \r\n{reply}", yellow(&self.full_ship_name(c))),
            );
        }
        // 11. `К` — пират: `NEGOCIANT`.
        if k_pirate {
            self.ach_add(me, "NEGOCIANT", 1);
        }
        self.say_exit(me, k, text)
    }

    /// Ответ цели `c` игроку после «защити»: первое подходящее; товар — в космос на сумму около `н`,
    /// деньги — игроку.
    fn protect_reply(
        &mut self,
        me: ShipId,
        c: ShipId,
        hide: bool,
        afraid: bool,
        n: i64,
    ) -> Option<String> {
        let t = self.ships.get(&c)?;
        if !matches!(t.look.label, LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE)
            || crate::cloak::on_ordinary(self, &self.ships[&me], t)
        {
            return None;
        }
        let key = if !afraid {
            "Talk.Protect.TargetNotFearShip"
        } else if hide {
            "Talk.Protect.TargetMayRunAway"
        } else if t.ai.cargo.iter().any(|g| g.count > 0) {
            if !t.ai.no_drop {
                self.throw_goods_worth(c, n);
            }
            "Talk.Protect.TargetGiveGoods"
        } else if i64::from(t.ai.money) >= n {
            let n = n as u32;
            if let Some(t) = self.ships.get_mut(&c) {
                t.ai.money -= n;
            }
            if let Some(i) = self.ships.get_mut(&me) {
                i.ai.money = i.ai.money.saturating_add(n);
            }
            "Talk.Protect.TargetGiveMoney"
        } else {
            "Talk.Protect.TargetThanks"
        };
        Some(
            self.ship_says(&self.ships[&me], &self.ships[&c], key)
                .replace("<Money>", &n.to_string()),
        )
    }

    /// Сброс товара на сумму около `n`: до трёх проходов по товарам 0…7, от каждого
    /// `max(1, Round(число / д))`, `д = remap(число · средняя; н/3 → 1, 3·н → 7)`; стоп, когда сброшено дороже `н` или
    /// после третьего сброса.
    fn throw_goods_worth(&mut self, c: ShipId, n: i64) {
        let mids: Vec<f64> = self
            .price_bounds()
            .iter()
            .map(|b| f64::from(b.mid))
            .collect();
        let n = n as f64;
        let (mut worth, mut drops) = (0.0, 0);
        'pass: for _ in 0..self.rules.balance.contract.passes {
            for (g, &mid) in mids.iter().enumerate() {
                let have = self.ships.get(&c).map_or(0, |s| s.ai.cargo[g].count);
                if have == 0 {
                    continue;
                }
                let d = lerp_clamped(
                    f64::from(have) * mid,
                    n / self.rules.balance.contract.cheap_cargo,
                    1.0,
                    self.rules.balance.contract.rich_cargo * n,
                    self.rules.balance.contract.units,
                );
                let q = (rd(f64::from(have) / d.max(1.0)).max(1) as u32).min(have);
                self.throw_goods(c, g, q);
                worth += f64::from(q) * mid;
                drops += 1;
                if worth > n || drops >= self.rules.balance.contract.drops {
                    break 'pass;
                }
            }
        }
    }

    /// Выбросить из трюма корабля `c` `q` единиц товара `g` в космос рядом с ним (предмет звезды).
    pub(crate) fn throw_goods(&mut self, c: ShipId, g: usize, q: u32) {
        let Some(s) = self.ships.get_mut(&c) else {
            return;
        };
        let cg = &mut s.ai.cargo[g];
        let q = q.min(cg.count);
        if q == 0 {
            return;
        }
        let price = crate::death::drop_price(cg, q);
        crate::death::take_cargo(cg, q);
        s.gear.cargo = s.gear.cargo.saturating_sub(q);
        let (star, x, y) = (s.star, s.x, s.y);
        let item = crate::look::SpaceItem {
            id: 0,
            kind: g as u8,
            size: q as i32,
            count: q as i32,
            ..Default::default()
        };
        self.put_in_space(star, (x, y), item, price, None);
    }

    /// Предмет в космос звезды `star` у точки `at` (в 100 от неё, угол по номеру): новый номер предмета.
    pub(crate) fn put_in_space(
        &mut self,
        star: StarId,
        at: (f64, f64),
        mut item: crate::look::SpaceItem,
        price: i32,
        gear: Option<GearItem>,
    ) {
        if item.id == 0 {
            item.id = self.ai.next_item_id;
        }
        if let Some(g) = gear {
            self.packed_master(&g, 0);
            self.ai.space_gear.insert(item.id, g);
        }
        self.ai.next_item_id = self.ai.next_item_id.max(item.id.wrapping_add(1));
        let a = f64::from(item.id.wrapping_mul(37) % 360).to_radians();
        let (x, y) = (at.0 + a.sin() * 100.0, at.1 - a.cos() * 100.0);
        let Some(st) = self.stars.get_mut(&star) else {
            return;
        };
        item.x = x;
        item.y = y;
        st.ai.items.push(crate::aidata::AiItem {
            id: item.id,
            kind: item.kind,
            x,
            y,
            size: item.size,
            price,
            count: item.count.max(1),
        });
        st.items.push(item);
    }

    /// После повтора снять преследование защищаемого. Для другой гражданской
    /// цели использовать уже построенную очередь последнего решения.
    fn protect_redirect(&mut self, k: ShipId, protected: ShipId) {
        use crate::ai::queue::*;
        let Some(s) = self
            .ships
            .get(&k)
            .filter(|s| s.order.kind == OrderKind::Follow)
        else {
            return;
        };
        let choose = s.order.obj != protected
            && self.ships.get(&s.order.obj).is_some_and(|t| {
                matches!(t.look.label, LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE)
            });
        let mut built = None;
        let next = if choose {
            let v = View::new(self);
            let queue = s.ai.planet_queue.as_ref().unwrap_or_else(|| {
                built.insert(match s.look.label {
                    LABEL_TRANSPORT => trader_queue(&v, s),
                    LABEL_RANGER => ranger_queue(&v, s, fear::ranger(&v, s)),
                    LABEL_PIRATE if s.look.pirate_kind == 0 => pirate_queue(&v, s),
                    LABEL_PIRATE => local_queue(&v, s, |p| p.owner == s.owner),
                    _ => Vec::new(),
                })
            });
            nearest_in_queue(&v, s, queue).map(|e| e.goal(s.star).order())
        } else {
            None
        };
        let s = self.ships.get_mut(&k).expect("корабль проверен");
        if built.is_some() {
            s.ai.planet_queue = built;
        }
        // Под замком приказов скрипта прежний приказ остаётся.
        if s.ai.script_absolute != 0 {
            return;
        }
        s.ai.absolute = false;
        s.order = Order::none();
        if let Some(order) = next {
            self.give_order(k, order);
        }
    }

    /// Сутки заново у кораблей очереди перемирия — между сутками и
    /// из скрипта. Очередь обрабатывается до конца.
    pub(crate) fn flush_reruns(&mut self) {
        loop {
            let again = std::mem::take(&mut self.ai.rerun);
            if again.is_empty() {
                break;
            }
            for k in again {
                self.repeat_ship_day(k);
            }
        }
    }

    /// Сутки корабля `k` заново вне прохода звезды — после перемирия и
    /// согласия «защити»: под управлением скрипта вместо дерева — сутки скрипта.
    pub(crate) fn repeat_ship_day(&mut self, k: ShipId) {
        // Повтор, заказанный кодом состояния, исполняет код состояния: круг таких вызовов обрывается.
        let scripts = self.ai.scripts_on && self.script_running.len() < 8;
        self.ship_day_again(k, scripts);
    }

    /// Сутки ИИ корабля `k` по `ShipFreeFlight`: только решения вида. Корабль игрока на это время —
    /// обычный рейнджер — так летает мод
    /// AutoBot. Общая часть его суток (износ, дроид) — в [`Self::player_day`]: здесь она всегда уже «прошла».
    ///
    /// «Дни без игрока» у корабля игрока растут, но не читаются: на время решений их нет, иначе
    /// стоящий на планете получал бы «невидимый прогресс» — даровые деньги, опыт, звание и вещи.
    ///
    /// На планете расы или пиратов первым делом, до тюрьмы, сдаётся одно готовое задание игрока — без экрана и текста
    /// ответа.
    pub(crate) fn rerun_ship_day(&mut self, k: ShipId) {
        if self.autobot_waits(k) {
            return;
        }
        let host = (self.ships.get(&k))
            .filter(|s| self.is_player_ship(s) && !s.hyper)
            .and_then(|s| self.planets.get(&s.planet?))
            .filter(|p| matches!(p.owner, 0..=4 | OWNER_PIRATES));
        if let Some(planet) = host.map(|p| p.id) {
            // Распорядок ниже показатели пересчитает: «не пересчитывать» — только для команды в правительстве.
            let keep = self.keep_measures;
            self.hand_ready(k, planet);
            self.keep_measures = keep;
        }
        let today = i32::try_from(self.day).unwrap_or(i32::MAX);
        let hero = (self.ships.get_mut(&k)).filter(|s| s.player.is_some() || s.human);
        let own = hero.map(|s| {
            let day = std::mem::replace(&mut s.ai.last_day, today);
            let unseen = std::mem::take(&mut s.ai.no_player_days);
            let human = std::mem::take(&mut s.human);
            // Метка вида у корабля игрока своя (255): дерево рейнджера её не признаёт.
            let label = std::mem::replace(&mut s.look.label, LABEL_RANGER);
            (s.player.take(), human, day, label, unseen)
        });
        self.ship_day_again(k, false);
        if let (Some((player, human, day, label, unseen)), Some(s)) = (own, self.ships.get_mut(&k))
        {
            (s.player, s.human, s.ai.last_day, s.look.label) = (player, human, day, label);
            s.ai.no_player_days = unseen;
        }
    }

    fn ship_day_again(&mut self, k: ShipId, scripts: bool) {
        use crate::sim::Brain;
        let Some(star) = self.ships.get(&k).map(|s| s.star) else {
            return;
        };
        let mut brain = crate::ai::AiBrain::new();
        brain.begin_day(self);
        let orders = brain.repeat_days(self, star, &[k], scripts);
        for (id, o) in orders {
            self.give_order(id, o);
        }
    }

    // ---------------------------------------------------------------- напарничество

    /// Отказ рейнджера `k` стать напарником игрока `me`: ключ и подстановки.
    fn partner_refusal(&self, me: ShipId, k: ShipId) -> Option<String> {
        let terms = &self.rules.balance.contract;
        let v = View::new(self);
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let mine = followers(self, me).len() as i32;
        let lead = crate::ai::buy::skill_of(self, i, 5);
        let key = if s.look.label == LABEL_PIRATE {
            // Пират: отношение, чужой напарник; предел пиратов, лидерство, пиратское звание клана.
            let clan_higher = s.owner == OWNER_PIRATES && s.ai.pirate_rank > i.ai.pirate_rank;
            if relation(&v, s, i) < terms.join {
                "Talk.Pirate.Suspect"
            } else if s.ai.partner != 0 && s.ai.partner != me {
                "Talk.Pirate.AlreadyHavePartner"
            } else if pirate_mates(self, me) >= pirate_cap(self, i, false)
                || lead <= mine
                || clan_higher
            {
                "Talk.Pirate.NeedPirate"
            } else {
                return None;
            }
        } else if relation(&v, s, i) < terms.join {
            "Talk.Partner.Suspect"
        } else if s.ai.partner != 0 && s.ai.partner != me {
            "Talk.Partner.AlreadyHavePartner"
        } else if !followers(self, k).is_empty() {
            "Talk.Partner.ILeader"
        } else if lead <= mine {
            "Talk.Partner.NeedLeadership"
        } else if s.ai.rank > i.ai.rank {
            "Talk.Partner.YouNeedInMoreRank"
        } else {
            return None;
        };
        let partner = self
            .ships
            .get(&s.ai.partner)
            .map(|p| yellow(&p.name))
            .unwrap_or_default();
        Some(
            self.ship_says(i, s, key)
                .replace("<Ranger>", &yellow(&i.name))
                .replace("<Partner>", &partner),
        )
    }

    /// Месяцы контракта за сумму `sum`: ×2, пока у игрока действует стимулятор 20.
    fn partner_months(&self, me: ShipId, k: ShipId, sum: u32) -> u32 {
        let v = View::new(self);
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let m = hire_months(
            self,
            f64::from(sum),
            current_wealth(s),
            f64::from(relation(&v, s, i)),
        );
        if self.is_player_ship(i) && crate::health::full(i, 20) {
            self.rules.balance.contract.double * m
        } else {
            m
        }
    }

    /// «Напарничество»: отказ — текст и меню; иначе торг с суммой `min(деньги, W div 8)`.
    fn partner_open(&mut self, me: ShipId, k: ShipId) -> ShipTalk {
        if let Some(t) = self.partner_refusal(me, k) {
            return self.answer_menu(me, k, t);
        }
        let w = current_wealth(&self.ships[&k]);
        let start =
            f64::from(self.ships[&me].ai.money).min((w / self.rules.balance.contract.full).floor());
        self.partner_bargain(me, k, start as u32)
    }

    /// Торг напарничества: «согласен на `<Month>`» или «мало», ответы по деньгам игрока.
    fn partner_bargain(&self, me: ShipId, k: ShipId, sum: u32) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let m = self.partner_months(me, k, sum);
        let fill = |t: String| {
            t.replace("<Money>", &sum.to_string())
                .replace("<Month>", &m.to_string())
                .replace("<Ranger>", &yellow(&s.name))
        };
        let line = |key: &str, act: ShipAct| ShipLine {
            text: fill(self.player_says(i, s, key)),
            act,
        };
        let mut answers = Vec::new();
        let b = mate_block(s);
        if m > 0 {
            answers.push(line(&format!("Talk.{b}.PlayerOk"), ShipAct::PartnerOk));
        }
        if sum / self.rules.balance.contract.step > 0 {
            answers.push(line(&format!("Talk.{b}.PlayerLess"), ShipAct::PartnerLess));
        }
        if i.ai.money > sum {
            answers.push(line(&format!("Talk.{b}.PlayerMore"), ShipAct::PartnerMore));
        }
        answers.push(line("Talk.Cancel", ShipAct::Cancel));
        // Текст согласия у пирата — общий с рейнджером.
        let key = if m > 0 {
            "Talk.Partner.ComputerSayOk".to_string()
        } else {
            format!("Talk.{b}.ComputerSayNo")
        };
        ShipTalk {
            ship: k,
            text: fill(self.ship_says(i, s, &key)),
            answers,
            money: sum,
            ..ShipTalk::default()
        }
    }

    /// Согласие: проверки ещё раз; дни `30·м`, напарник, приказ не абсолютный, деньги вперёд.
    fn partner_agree(&mut self, me: ShipId, k: ShipId, sum: u32) -> ShipTalk {
        if let Some(t) = self.partner_refusal(me, k) {
            return self.answer_menu(me, k, t);
        }
        let sum = sum.min(self.ships[&me].ai.money);
        let m = self.partner_months(me, k, sum);
        if m == 0 {
            return self.partner_bargain(me, k, sum);
        }
        if let Some(i) = self.ships.get_mut(&me) {
            i.ai.money -= sum;
        }
        if let Some(s) = self.ships.get_mut(&k) {
            s.ai.money = s.ai.money.saturating_add(sum);
            s.ai.partner = me;
            s.ai.partner_days = self.rules.balance.contract.month * m;
            s.ai.absolute = false;
        }
        // Пират — в список пиратов-напарников игрока; повторный найм — вторая запись.
        if self.ships[&k].look.label == LABEL_PIRATE
            && let Some(i) = self.ships.get_mut(&me)
        {
            i.ai.pirate_partners.push(k);
        }
        let t = self
            .ship_says(&self.ships[&me], &self.ships[&k], &self.mate_key(k, "Ok"))
            .replace("<Month>", &m.to_string())
            .replace("<Ranger>", &yellow(&self.ships[&me].name));
        self.set_talk_sound(me, "Sound.Sell");
        self.ach_master(me);
        self.answer_menu(me, k, t)
    }

    /// Напарник `k` уходит от лидера `leader`: снимает следование за ним и напарника. Из списка пиратов-напарников
    /// игрока он уходит только по своей проверке.
    fn part(&mut self, k: ShipId, leader: ShipId) {
        if let Some(s) = self.ships.get_mut(&k) {
            Self::end_partner_order(s, leader);
        }
    }

    /// Плохое расставание: напарник снят, отношение к игроку +10, враг — игрок, и тут же
    /// погоня за ним по обычному правилу вида с просьбой о помощи: прежний приказ, и абсолютный,
    /// заменён; согласился помощник — следование абсолютное, орудия обоих — на игрока. Под замком приказов
    /// скрипта остаётся только сам приказ: враг, просьба с её тягами и орудия — как обычно.
    fn part_badly(&mut self, k: ShipId, me: ShipId) {
        if let Some(s) = self.ships.get_mut(&k) {
            s.ai.partner = 0;
            s.ai.partner_days = 0;
        }
        self.bump_relation(k, me, 10);
        let Some(s) = self.ships.get_mut(&k) else {
            return;
        };
        s.ai.enemy = me;
        let helpers = self.free_flight_combat(k, false);
        if !helpers.is_empty() {
            self.aim_at(k, me, false);
        }
        for x in helpers {
            self.aim_at(x, me, false);
        }
    }

    /// Снять напарника у ведомого `leader` и следование за ним; под замком приказов скрипта приказ остаётся.
    pub(crate) fn end_partner_order(s: &mut Ship, leader: ShipId) {
        if s.ai.partner == leader {
            s.ai.partner = 0;
            s.ai.partner_days = 0;
        }
        crate::ship_talk::stop_following(s, leader);
    }

    /// Имя цели посадки игрока для «садись на …»: приказ игрока — посадка, а цель приказа `К` — не это же место.
    fn land_object(&self, me: &Ship, k: &Ship) -> Option<String> {
        (me.order.kind == OrderKind::Land && !same_goal(me, k))
            .then(|| self.land_place(me.order.obj))?
    }

    /// `<ObjectName>` цели посадки `obj`: планета — имя; станция — краткий вид
    /// (`ShipType.TypeName.<ключ>Small`, у особого ключа — его) и имя: «ЦР Сапфир».
    pub(crate) fn land_place(&self, obj: u32) -> Option<String> {
        if obj & OBJ_SHIP_BIT == 0 {
            return self.planets.get(&obj).map(|p| p.name.clone());
        }
        let s = self.ships.get(&(obj & !OBJ_SHIP_BIT))?;
        let key = match s.ai.type_key.as_str() {
            "" => self.type_name_key(s).unwrap_or_default(),
            own => own,
        };
        Some(
            match self.card_text(&format!("ShipType.TypeName.{key}Small")) {
                Some(kind) => format!("{kind} {}", s.name),
                None => s.name.clone(),
            },
        )
    }

    /// Имена цели приказа `o` в ответе напарника: `<ObjectName>` посадки и `<Star>` прыжка — по приказу игрока.
    fn mate_place(&self, me: ShipId, o: MateOrder, text: String) -> String {
        let obj = self.ships[&me].order.obj;
        match o {
            MateOrder::Land => text.replace(
                "<ObjectName>",
                &yellow(&self.land_place(obj).unwrap_or_default()),
            ),
            MateOrder::Jump => text.replace("<Star>", &yellow(&self.star_name(obj))),
            _ => text,
        }
    }

    /// Другие напарники игрока в его звезде в обычном космосе (кроме `k`).
    fn mates_here(&self, me: ShipId, k: ShipId) -> Vec<ShipId> {
        let star = self.ships[&me].star;
        followers(self, me)
            .into_iter()
            .filter(|x| *x != k)
            .filter(|x| {
                self.ships
                    .get(x)
                    .is_some_and(|s| s.star == star && in_open_space(s))
            })
            .collect()
    }

    /// «Приказ всем»: другим напарникам игрока в его звезде — текущий приказ собеседника `k`: на игрока —
    /// следовать за игроком, следование — атака той же цели, посадка и прыжок — к цели приказа игрока; прочее — ничего.
    /// Своих отказов у них нет.
    fn order_for_all(&mut self, me: ShipId, k: ShipId) {
        let (order, mine) = (self.ships[&k].order, self.ships[&me].order.kind);
        let o = match order.kind {
            OrderKind::Follow if order.obj == me => MateOrder::FlyToMe,
            OrderKind::Follow if self.ships.contains_key(&order.obj) => {
                MateOrder::Attack(order.obj)
            }
            OrderKind::Land if mine == OrderKind::Land => MateOrder::Land,
            OrderKind::Jump if mine == OrderKind::Jump => MateOrder::Jump,
            _ => return,
        };
        for x in self.mates_here(me, k) {
            self.mate_apply(me, x, o);
        }
    }

    /// Приказ напарнику `x`: абсолютное следование за игроком, посадка или прыжок туда же, куда игрок.
    fn mate_apply(&mut self, me: ShipId, x: ShipId, o: MateOrder) {
        let order = match o {
            MateOrder::FlyToMe => crate::ai::queue::Goal::Follow(me, 0).order(),
            MateOrder::Land | MateOrder::Jump => self.ships[&me].order,
            MateOrder::Attack(t) => {
                self.mate_attack(x, t);
                return;
            }
        };
        // Под замком приказов скрипта приказ не ставится.
        if self
            .ships
            .get(&x)
            .is_some_and(|s| s.ai.script_absolute == 0)
            && self.give_order(x, order)
            && let Some(s) = self.ships.get_mut(&x)
        {
            s.ai.absolute = true;
        }
    }

    /// «Ко мне», «садись», «прыгай»: приказ, согласие; при других напарниках рядом — «приказ всем?».
    fn mate_order(&mut self, me: ShipId, k: ShipId, o: MateOrder) -> ShipTalk {
        if let Some(key) = self.mate_refusal(me, k, o) {
            let text = self.ship_says(&self.ships[&me], &self.ships[&k], key);
            let text = self.mate_place(me, o, text);
            // Отказ прыгать — с «назад»; отказ садиться — вопрос «всем» по прежнему приказу, как после согласия.
            return if o == MateOrder::Jump {
                self.back_only(me, k, text)
            } else {
                self.mate_question(me, k, o, text)
            };
        }
        self.mate_apply(me, k, o);
        let key = match o {
            MateOrder::FlyToMe => "ComputerAgreeFlyToMe",
            MateOrder::Land => "ComputerAgreeLandingToObject",
            MateOrder::Jump => "ComputerAgreeFlyToStar",
            MateOrder::Attack(_) => "AttackShipOk",
        };
        let name = match o {
            MateOrder::Attack(t) => self.ships.get(&t).map(|x| yellow(&self.card_name(x))),
            _ => None,
        };
        let text = self
            .ship_says(&self.ships[&me], &self.ships[&k], &self.mate_key(k, key))
            .replace("<ShipName>", &name.unwrap_or_default());
        let text = self.mate_place(me, o, text);
        self.mate_question(me, k, o, text)
    }

    /// После приказа `o` напарнику `k`: при других напарниках рядом — «приказ всем?» с двумя
    /// ответами, иначе только «выход».
    pub(crate) fn mate_question(
        &self,
        me: ShipId,
        k: ShipId,
        o: MateOrder,
        text: String,
    ) -> ShipTalk {
        if self.mates_here(me, k).is_empty() {
            return self.say_exit(me, k, text);
        }
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let text = format!(
            "{text}\n{}",
            self.ship_says(i, s, "Talk.Partner.IsOrderForAll")
        );
        ShipTalk {
            ship: k,
            text,
            answers: vec![
                ShipLine {
                    text: self.player_says(i, s, &self.mate_key(k, "OrderForAll")),
                    act: ShipAct::ForAll(o),
                },
                ShipLine {
                    text: self.player_says(i, s, &self.mate_key(k, "OrderForYou")),
                    act: ShipAct::ForYou,
                },
            ],
            ..ShipTalk::default()
        }
    }

    /// «Сбрось груз»: отношение `−Round(I[5,15] / К_пирата расы К)` (тяга генератора `К`), стало «войной» —
    /// ещё +10; сканер игрока не пробивает `К` — отказ `…ComputerDropCargoNo` и только «выход»; иначе всё
    /// неустановленное и товар — в космос, обычное меню.
    fn drop_cargo_ask(&mut self, me: ShipId, k: ShipId) -> ShipTalk {
        let terms = &self.rules.balance.contract;
        let Some(s) = self.ships.get_mut(&k) else {
            return ShipTalk::default();
        };
        let mut rng = ShipRng(s.ai.rng);
        let d = f64::from(rng.int(terms.loss_min, terms.loss_max))
            / crate::ai::relation::race_k(&self.rules.balance.relations.pirate, s.race);
        s.ai.rng = rng.0;
        self.bump_relation(k, me, -rd(d));
        let war = {
            let v = View::new(self);
            level(relation(&v, &self.ships[&k], &self.ships[&me])) == 0
        };
        if war {
            self.bump_relation(k, me, 10);
        }
        if !self.scan_pierces(&self.ships[&me], &self.ships[&k]) {
            let t = self.ship_says(
                &self.ships[&me],
                &self.ships[&k],
                "Talk.Partner.ComputerDropCargoNo",
            );
            return self.say_exit(me, k, t);
        }
        self.dump_loose_cargo(k);
        self.say_menu(me, k, "Talk.Partner.ComputerDropCargoOk")
    }

    /// Сбросить в космос весь свободный груз корабля `k`: не надетые предметы трюма с последнего к первому, товары 0…7 — каждый одним предметом, не надетые
    /// артефакты с последнего к первому. Остаются корпус, именные предметы скриптов и предметы с запретом сброса; при
    /// запрете сброса у корабля — все предметы и артефакты, товар уходит. На каждый выброшенный — тяги точки падения из
    /// генератора `k`.
    pub(crate) fn dump_loose_cargo(&mut self, k: ShipId) {
        let named = |id: u32| {
            id != 0
                && self.ai.scripts.scripts.iter().any(|script| {
                    script
                        .items
                        .iter()
                        .any(|item| item.id == id && !item.name.is_empty())
                })
        };
        let s = &self.ships[&k];
        // Свой корпус и без отметки «надет» — не груз.
        let hull = crate::shipcmd::own_hull(&s.gear.equipment);
        let loose = |list: &[GearItem]| -> Vec<u32> {
            list.iter()
                .rev()
                .filter(|i| !(s.ai.no_drop || i.installed || i.no_drop || named(i.id)))
                .filter(|i| Some(i.id) != hull)
                .map(|i| i.id)
                .collect()
        };
        let (items, arts) = (loose(&s.gear.equipment), loose(&s.gear.artifacts));
        self.dump_cargo(k, items, arts);
    }

    /// Выбросить предметы `items`, весь товар (каждый вид одним предметом) и артефакты `arts` корабля `k` — в этом
    /// порядке, с тягами точек падения из генератора `k`.
    pub(crate) fn dump_cargo(&mut self, k: ShipId, items: Vec<u32>, arts: Vec<u32>) {
        for id in items {
            self.throw_gear(k, id);
        }
        for g in 0..8u8 {
            let Some(s) = self.ships.get_mut(&k) else {
                return;
            };
            let c = std::mem::take(&mut s.ai.cargo[usize::from(g)]);
            if c.count == 0 {
                s.ai.cargo[usize::from(g)] = c;
                continue;
            }
            s.gear.cargo = s.gear.cargo.saturating_sub(c.count);
            let item = crate::aidata::AiItem {
                id: self.take_item_id(),
                kind: g,
                x: 0.0,
                y: 0.0,
                size: c.count as i32,
                price: c.cost.max(0),
                count: c.count as i32,
            };
            self.throw_flying(k, item, None);
        }
        for id in arts {
            self.throw_gear(k, id);
        }
        if let Some(s) = self.ships.get_mut(&k) {
            s.ai.speed_recalc = true;
        }
    }

    /// Выбросить предмет или артефакт `id` корабля `k` в летящие звезды.
    pub(crate) fn throw_gear(&mut self, k: ShipId, id: u32) {
        let Some(s) = self.ships.get_mut(&k) else {
            return;
        };
        let gear = &mut *s.gear;
        let it = [&mut gear.equipment, &mut gear.artifacts]
            .into_iter()
            .find_map(|list| {
                let i = list.iter().position(|i| i.id == id)?;
                Some(list.remove(i))
            });
        let Some(mut it) = it else {
            return;
        };
        it.target = (0, 0);
        self.throw_flying(k, crate::ai::overload::gear_item(&it), Some(it));
    }

    /// Выброшенное кораблём `k` между сутками: точка падения — тяги его
    /// генератора; предмет — в «летящие» звезды и в «недавно выброшенные» корабля, за следующие сутки долетает от
    /// корабля до точки. Перед полётом — 45, если предмет был надет, и 33.
    pub(crate) fn throw_flying(
        &mut self,
        k: ShipId,
        mut item: crate::aidata::AiItem,
        mut gear: Option<GearItem>,
    ) {
        (item.x, item.y) = self.drop_draw(k);
        if let Some(g) = &mut gear
            && std::mem::take(&mut g.installed)
        {
            self.equip_event(g, false);
        }
        self.launch_flying(k, item, gear);
    }

    /// Точка падения выброса корабля `k`: пары тяг его генератора.
    pub(crate) fn drop_draw(&mut self, k: ShipId) -> (f64, f64) {
        let s = &self.ships[&k];
        let mut rng = ShipRng(s.ai.rng);
        let to = crate::ai::extort::drop_point(&View::light(self), s, &mut rng);
        if let Some(s) = self.ships.get_mut(&k) {
            s.ai.rng = rng.0;
        }
        to
    }

    /// Предмет `item` (точка падения — в нём) полетел от корабля `k`: событие 33, затем — в «летящие» звезды.
    pub(crate) fn launch_flying(
        &mut self,
        k: ShipId,
        mut item: crate::aidata::AiItem,
        mut gear: Option<GearItem>,
    ) {
        if self.flying_cancelled(k, &mut item, gear.as_mut()) {
            return;
        }
        let Some((star, from)) = self.ships.get(&k).map(|s| (s.star, (s.x, s.y))) else {
            return;
        };
        let look = crate::look::SpaceItem {
            id: item.id,
            kind: item.kind,
            x: from.0,
            y: from.1,
            size: item.size,
            count: item.count.max(1),
            owner: gear.as_ref().map_or(0, |g| g.owner),
            flag: gear.as_ref().is_some_and(|g| g.space_flag()),
            dom_series: gear.as_ref().map_or(0, |g| g.dom_series),
            config_name: gear.as_ref().map(|g| g.name.clone()).unwrap_or_default(),
            ..Default::default()
        };
        if let Some(g) = gear {
            self.packed_master(&g, 0);
            self.ai.space_gear.insert(item.id, g);
        }
        // Свой выброс помнит не игрок и не доминатор с узлами; отменённый событием — никто.
        if let Some(s) = self.ships.get_mut(&k)
            && crate::ai::remembers_drops(s)
        {
            s.ai.dropped.push(item.id);
        }
        self.fly_as(star, item, look);
    }

    /// «Финансы»: деньги `К`; «подарок», если у игрока есть деньги; «понятно» — назад.
    fn finances(&self, me: ShipId, k: ShipId) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let text = self
            .ship_says(i, s, &self.mate_key(k, "FinancesReport"))
            .replace("<Money>", &s.ai.money.to_string());
        let line = |key: &str, act: ShipAct| ShipLine {
            text: self.player_says(i, s, key),
            act,
        };
        let mut answers = Vec::new();
        if i.ai.money > 0 {
            answers.push(line(
                &self.mate_key(k, "FinancesOfferGift"),
                ShipAct::GiftOffer,
            ));
        }
        answers.push(line(
            &self.mate_key(k, "FinancesConfirmed"),
            ShipAct::Cancel,
        ));
        ShipTalk {
            ship: k,
            text,
            answers,
            ..ShipTalk::default()
        }
    }

    /// Торг подарка: «сколько ты готов мне подкинуть?» при каждом показе, «дарю `<Money>`», «меньше», «больше»,
    /// «отмена» (подписи «меньше» и «больше» — как в торге напарничества).
    fn gift_bargain(&self, me: ShipId, k: ShipId, sum: u32) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let line = |key: &str, act: ShipAct| ShipLine {
            text: self
                .player_says(i, s, key)
                .replace("<Money>", &sum.to_string()),
            act,
        };
        let mut answers = vec![line(
            &self.mate_key(k, "FinancesSendGift"),
            ShipAct::GiftSend,
        )];
        if sum / self.rules.balance.contract.step > 0 {
            answers.push(line(&self.mate_key(k, "PlayerLess"), ShipAct::GiftLess));
        }
        if i.ai.money > sum {
            answers.push(line(&self.mate_key(k, "PlayerMore"), ShipAct::GiftMore));
        }
        answers.push(line("Talk.Cancel", ShipAct::Cancel));
        ShipTalk {
            ship: k,
            text: self.ship_says(i, s, &self.mate_key(k, "FinancesWaitForGift")),
            answers,
            money: sum,
            ..ShipTalk::default()
        }
    }

    /// Подарок `п`: отношение `+clamp(Round(150 · п / max(1, W + богатство игрока) · К_дружбы расы К), 0,
    /// 100)`, деньги `К`.
    fn gift_send(&mut self, me: ShipId, k: ShipId, sum: u32) -> ShipTalk {
        let sum = sum.min(self.ships[&me].ai.money);
        let both = current_wealth(&self.ships[&k]) + self.ship_wealth(&self.ships[&me]);
        let friend =
            crate::ai::relation::race_k(&self.rules.balance.relations.friend, self.ships[&k].race);
        let up = rd(self.rules.balance.contract.gift * f64::from(sum) / both.max(1.0) * friend)
            .clamp(0, 100);
        self.bump_relation(k, me, up);
        if let Some(i) = self.ships.get_mut(&me) {
            i.ai.money -= sum;
        }
        if let Some(s) = self.ships.get_mut(&k) {
            s.ai.money = s.ai.money.saturating_add(sum);
        }
        let s = &self.ships[&k];
        let t = self
            .ship_says(&self.ships[&me], s, &self.mate_key(k, "FinancesGotGift"))
            .replace("<Money>", &s.ai.money.to_string());
        self.set_talk_sound(me, "Sound.Sell");
        self.answer_menu(me, k, t)
    }

    /// «Расстаёмся»: вопрос, три ответа и «выход».
    fn dismiss_ask(&self, me: ShipId, k: ShipId) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let line = |key: &str, act: ShipAct| ShipLine {
            text: self.player_says(i, s, key),
            act,
        };
        ShipTalk {
            ship: k,
            text: self.ship_says(i, s, &self.mate_key(k, "ComputerDismissQuestion")),
            answers: vec![
                line(&self.mate_key(k, "PlayerDismissNo"), ShipAct::DismissNo),
                line(&self.mate_key(k, "PlayerDismissGood"), ShipAct::DismissGood),
                line(&self.mate_key(k, "PlayerDismissBad"), ShipAct::DismissBad),
                line("Talk.Exit", ShipAct::Exit),
            ],
            ..ShipTalk::default()
        }
    }

    // ---------------------------------------------------------------- пиратское напарничество

    /// Ключ `Talk.<блок>.<key>` по собеседнику `k`: пират — `Pirate`, иначе `Partner`.
    fn mate_key(&self, k: ShipId, key: &str) -> String {
        let b = self.ships.get(&k).map_or("Partner", mate_block);
        format!("Talk.{b}.{key}")
    }

    /// Отказ пирата-напарника: садиться туда, где отношение места к нему < 10 («упекут в тюрягу»); прыгать в
    /// звезду с планетой доминаторов, если он не клана или коалиция не разгромлена. Рейнджер не отказывает.
    fn mate_refusal(&self, me: ShipId, k: ShipId, o: MateOrder) -> Option<&'static str> {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        if s.look.label != LABEL_PIRATE {
            return None;
        }
        match o {
            MateOrder::Land => {
                let v = View::new(self);
                let obj = i.order.obj;
                let rel = if obj & OBJ_SHIP_BIT != 0 {
                    self.ships
                        .get(&(obj & !OBJ_SHIP_BIT))
                        .map(|st| relation(&v, st, s))
                } else {
                    self.planets
                        .get(&obj)
                        .map(|p| crate::ai::ranger::planet_relation(&v, p, s))
                };
                rel.is_some_and(|r| r < self.rules.balance.contract.refuse)
                    .then_some("Talk.Pirate.ComputerDisagreeLandingToObject")
            }
            MateOrder::Jump => {
                let dest = i.order.obj;
                let doms = self
                    .planets
                    .values()
                    .any(|p| p.star == dest && p.owner == OWNER_DOMINATORS);
                let defeated = self.ai.boss_turns.get(13).is_some_and(|d| *d != 0);
                (doms && (s.owner != OWNER_PIRATES || !defeated))
                    .then_some("Talk.Pirate.ComputerDisagreeFlyToStar")
            }
            _ => None,
        }
    }

    /// Текст и одна строка «назад» (к приветствию и меню).
    fn back_only(&self, me: ShipId, k: ShipId, text: String) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        ShipTalk {
            ship: k,
            text,
            answers: vec![ShipLine {
                text: self.player_says(i, s, "Talk.Pirate.Back"),
                act: ShipAct::Cancel,
            }],
            ..ShipTalk::default()
        }
    }

    /// «Атакуй» пирату-напарнику: корабли звезды игрока в обычном космосе в дальности его радара — не игрок, не
    /// `К`, не напарники игрока, не станции, не тот, кого `К` уже преследует (следование в режиме, отличном от 0);
    /// доминаторы — только если `К` клана и коалиция разгромлена; строка — полное имя со ссылкой; внизу «назад».
    fn mate_targets(&self, me: ShipId, k: ShipId) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let v = View::new(self);
        let r2 = v.radar_range(i).powi(2);
        let defeated = self.ai.boss_turns.get(13).is_some_and(|d| *d != 0);
        let doms = s.owner == OWNER_PIRATES && defeated;
        let mut answers: Vec<ShipLine> = self
            .ships
            .in_star(i.star)
            .filter(|x| in_open_space(x) && !x.is_station())
            .filter(|x| x.id != me && x.id != k && x.ai.partner != me)
            .filter(|x| !(follows(s, x.id) && s.order.state != 0))
            .filter(|x| x.look.label != LABEL_DOMINATOR || doms)
            .filter(|x| (x.x - i.x).powi(2) + (x.y - i.y).powi(2) <= r2)
            .map(|x| ShipLine {
                text: self
                    .player_says(i, s, "Talk.Pirate.AttackShip")
                    .replace("<ShipName>", &self.full_ship_link(i, x)),
                act: ShipAct::Mate(MateOrder::Attack(x.id)),
            })
            .collect();
        answers.push(ShipLine {
            text: self.player_says(i, s, "Talk.Pirate.Back"),
            act: ShipAct::Cancel,
        });
        ShipTalk {
            ship: k,
            text: self.ship_says(i, s, "Talk.Pirate.AttackList"),
            answers,
            ..ShipTalk::default()
        }
    }

    // ---------------------------------------------------------------- сутки напарников

    /// То же после решений звезды: `in_turn` — уход свободных рейнджеров решил их собственный ход.
    pub(crate) fn partners_day_after(&mut self, star: StarId, in_turn: bool) {
        let mates: Vec<ShipId> = self
            .ships
            .in_star(star)
            .filter(|s| s.ai.partner != 0 && s.ai.partner != s.id)
            // Напарничество рейнджера и пирата у игрока; ведомые доминаторов (дни 0) — не напарники.
            .filter(|s| {
                s.look.label == LABEL_RANGER
                    || (s.look.label == LABEL_PIRATE
                        && self
                            .ships
                            .get(&s.ai.partner)
                            .is_some_and(|l| l.player.is_some()))
            })
            .map(|s| s.id)
            .collect();
        if mates.is_empty() {
            return;
        }
        let day = self.day;
        let fresh = |w: &World, id: &ShipId| w.partner_fresh.get(id) == Some(&day);
        for id in &mates {
            if fresh(self, id) {
                continue;
            }
            if let Some(s) = self.ships.get_mut(id) {
                s.ai.partner_days = s.ai.partner_days.saturating_sub(1);
            }
        }
        {
            let mut leaders: Vec<ShipId> = mates
                .iter()
                .filter(|id| !fresh(self, id) && self.ships[id].ai.partner_days > 0)
                .map(|id| self.ships[id].ai.partner)
                .collect();
            leaders.sort_unstable();
            leaders.dedup();
            for l in leaders {
                let Some(ls) = self.ships.get(&l) else {
                    continue;
                };
                let lead = crate::ai::buy::skill_of(self, ls, 5);
                let here: Vec<ShipId> = mates
                    .iter()
                    .copied()
                    .filter(|id| {
                        let s = &self.ships[id];
                        s.ai.partner == l && s.ai.partner_days > 0 && !fresh(self, id)
                    })
                    .collect();
                // Ведомые этого лидера во всех звёздах.
                let all = self
                    .ships
                    .values()
                    .filter(|s| {
                        s.id != l
                            && s.ai.partner == l
                            && s.ai.partner_days > 0
                            && !fresh(self, &s.id)
                    })
                    .count();
                let excess = all as i32 - lead;
                if excess > 0 {
                    let cut = ((excess + 1) / 2) as u32;
                    for id in here {
                        if let Some(s) = self.ships.get_mut(&id) {
                            s.ai.partner_days = s.ai.partner_days.saturating_sub(cut).max(1);
                        }
                    }
                }
            }
        }
        // Свободный рейнджер проверил это в свой ход ([`World::partner_leaves_in_turn`]).
        let own_turn = if in_turn {
            let v = View::new(self);
            let free = |id: &ShipId| crate::ai::free_ranger(&v, &self.ships[id]);
            mates.iter().copied().filter(free).collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        for id in mates.into_iter().filter(|id| !own_turn.contains(id)) {
            self.partner_leave_check(id);
        }
    }

    /// Уход напарника `k`: оба в одной звезде в обычном космосе, лидер в радиусе связи напарника; срок вышел,
    /// отношение к лидеру < 30, враг — другой ведомый того же лидера.
    pub(crate) fn partner_leave_check(&mut self, k: ShipId) {
        let Some(s) = self.ships.get(&k) else { return };
        let l = s.ai.partner;
        if let Some(reason) = Self::partner_leave_reason(&View::new(self), s) {
            self.finish_partner_leave(k, l, reason);
        }
    }

    /// Уход ведомого `s` в его собственный ход — лидер и причина. Дни контракта — уже с сегодняшним вычетом: сам вычет
    /// записывают сутки напарников ([`World::partners_day`]).
    pub(crate) fn partner_leaves_in_turn(v: &View, s: &Ship) -> Option<(ShipId, u32)> {
        if s.ai.partner == 0 || s.ai.partner == s.id {
            return None;
        }
        let mut c = s.clone();
        if v.w.partner_fresh.get(&s.id) != Some(&v.day()) {
            c.ai.partner_days = c.ai.partner_days.saturating_sub(1);
        }
        Self::partner_leave_reason(v, &c).map(|why| (s.ai.partner, why))
    }

    pub(crate) fn partner_leave_reason(v: &View, s: &Ship) -> Option<u32> {
        let l = s.ai.partner;
        let ls = v.ship(l)?;
        if s.star != ls.star || !in_open_space(s) || !in_open_space(ls) {
            return None;
        }
        // «Может связаться»: свой радар, не меньше 500.
        // Запрет разговора у любого из двух держит пару и с вышедшим сроком.
        let far = (s.x - ls.x).powi(2) + (s.y - ls.y).powi(2);
        if far > v.radar_range(s).powi(2) || s.ai.no_talk || ls.ai.no_talk {
            return None;
        }
        let rel = relation(v, s, ls);
        let riot = s.ai.enemy != 0
            && v.ship(s.ai.enemy)
                .is_some_and(|e| e.ai.partner == l && e.id != s.id);
        // У пирата — ещё «рейтинг»: пиратов-напарников у лидера больше допустимого.
        let over = s.look.label == LABEL_PIRATE && pirate_mates(v.w, l) > pirate_cap(v.w, ls, true);
        let reason = if s.ai.partner_days < 1 {
            // Лидерства не хватает на оставшихся ведомых — уходящий уже не в счёт.
            let left = followers(v.w, l).into_iter().filter(|x| *x != s.id).count();
            let low = crate::ai::buy::skill_of(v.w, ls, 5) <= left as i32;
            if low { LEAVE_END_LOW } else { LEAVE_END }
        } else if rel < v.w.rules.balance.contract.leave {
            LEAVE_BREAK
        } else if riot {
            LEAVE_RIOT
        } else if over {
            LEAVE_RATING
        } else {
            return None;
        };
        Some(reason)
    }

    /// Уход пирата `k` по своей проверке убирает одну, первую его запись из списка пиратов-напарников игрока — от какого
    /// бы лидера он ни ушёл; в партии — у каждого игрока, у кого запись есть.
    fn forget_pirate_mate(&mut self, k: ShipId, leader: ShipId) {
        let mut owners: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        if !owners.contains(&leader) {
            owners.push(leader);
        }
        for id in owners {
            if let Some(s) = self.ships.get_mut(&id)
                && let Some(i) = s.ai.pirate_partners.iter().position(|p| *p == k)
            {
                s.ai.pirate_partners.remove(i);
            }
        }
    }

    /// Корабль `id` — игрока на автопилоте.
    pub(crate) fn on_autopilot(&self, id: ShipId) -> bool {
        self.players.values().any(|p| p.ship == id && p.autopilot)
    }

    pub(crate) fn finish_partner_leave(&mut self, k: ShipId, l: ShipId, reason: u32) {
        // Игрок на автопилоте слышит уход в эфире, как о чужом.
        let player_leader =
            self.ships.get(&l).is_some_and(|s| s.player.is_some()) && !self.on_autopilot(l);
        self.part(k, l);
        self.forget_pirate_mate(k, l);
        self.mate_leave_ether(k, l, reason);
        if player_leader {
            self.ai.hails.push(Hail {
                kind: HailKind::Partner,
                from: k,
                to: l,
                target: 0,
                money: reason,
                day: self.day,
                answer: None,
            });
        }
    }
}
