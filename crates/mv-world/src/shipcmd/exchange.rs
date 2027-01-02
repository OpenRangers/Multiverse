//! Обмен предметами, товаром и деньгами между игроками партии.
//!
//! - **Начало** — разговор с кораблём другого игрока (`ship_talk.rs`): те же условия, что у разговора по щелчку
//!   (космос одной звезды, дальность радара). Ни правил ИИ, ни кода модов в нём нет: ответы — «обмен» и «выход».
//!   «Обмен» — запрос второму игроку в таком же окне; занятому другим делом запрос не уходит.
//! - **Обмен**: у каждого до [`LOTS`] строк — не надетые предметы трюма (стопку — частью) и товар — и деньги, если казна
//!   у игроков личная. Любая перемена снимает оба согласия и меняет номер состояния: согласие принимается только с тем
//!   номером, который игрок видел. Согласились оба — всё переходит сразу и целиком.
//! - **Отказ**: у кого после обмена трюм окажется перегружен сильнее прежнего, тот мешает обоим согласиться.
//! - **Сутки** ждут обмена, как всякого разговора; таймер хода обмен прерывает. Прерывает его и выход игрока из сети.
//!   В запись партии обмен не попадает.

use super::Spot;
use crate::cmd::Reject;
use crate::countables::is_stack;
use crate::model::*;
use crate::ship_talk::{ShipAct, ShipLine, ShipTalk, in_open_space};
use crate::speed::{ENGINE, HULL, TANK};
use crate::talk::yellow;

/// Строк в предложении одного игрока: столько видно в окне сразу.
pub const LOTS: usize = 6;
/// Столько запросов подряд можно послать одному игроку без его согласия.
const REFUSALS: u8 = 3;
/// …и столько суток после этого ждать до нового.
const REFUSED_DAYS: u32 = 5;
/// Ровное отношение между рейнджерами: не хуже него оно после примирения.
const NEUTRAL: u8 = 50;

/// Что предлагают: предмет с номером или товар вида 0…7.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Lot {
    Item(u32),
    Goods(u8),
}

/// Предложение одного игрока: строки по порядку, деньги, согласие.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    pub lots: Vec<(Lot, u32)>,
    pub money: u32,
    pub ok: bool,
}

/// Запрос (`open` — нет) или идущий обмен двух игроков; первый — кто предложил.
#[derive(Clone, Debug, PartialEq)]
pub struct Exchange {
    /// Условия последней редакции, включая свойства предметов под теми же номерами.
    shown: [Vec<LotView>; 2],
    pub who: [PlayerId; 2],
    pub offers: [Offer; 2],
    pub open: bool,
    /// Номер состояния: растёт с каждой переменой предложений.
    pub rev: u32,
}

/// Строка предложения для окна: предмет (стопка — с предложенным числом) или товар, вес и цена.
#[derive(Clone, Debug, PartialEq)]
pub struct LotView {
    pub lot: Lot,
    pub item: Option<GearItem>,
    pub count: u32,
    pub size: i32,
    pub price: u32,
}

/// Сторона обмена для окна: предложение и сколько места ей не хватит, чтобы взять чужое.
#[derive(Clone, Debug)]
pub struct SideView {
    pub lots: Vec<LotView>,
    pub money: u32,
    pub ok: bool,
    pub short: i32,
}

/// Идущий обмен глазами игрока.
#[derive(Clone, Debug)]
pub struct ExchangeView {
    pub rev: u32,
    pub mine: SideView,
    pub theirs: SideView,
    /// Сколько денег игрок может предложить; `None` — казна общая.
    pub money: Option<u32>,
}

/// Состоявшийся обмен: кто и что отдал — для строки чата обоим.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exchanged {
    pub who: [PlayerId; 2],
    pub gave: [String; 2],
}

/// Доля `n` из `have` от суммы `sum`.
fn part(sum: i64, n: u32, have: u32) -> i64 {
    (sum as f64 * f64::from(n) / f64::from(have.max(1))).round_ties_even() as i64
}

impl World {
    /// Игроки, у которых окно разговора или обмена сменилось не их командой; список забирает сервер.
    pub fn take_exchange_news(&mut self) -> Vec<PlayerId> {
        std::mem::take(&mut self.exchange_news)
            .into_iter()
            .collect()
    }

    /// Кто ждёт от игрока ответа на запрос обмена: имя.
    pub fn exchange_asker(&self, player: PlayerId) -> Option<&str> {
        let e = (self.exchanges.iter()).find(|e| !e.open && e.who[1] == player)?;
        self.players.get(&e.who[0]).map(|p| p.name.as_str())
    }

    /// Идёт ли в партии обмен или ждёт ответа запрос.
    pub fn exchange_running(&self) -> bool {
        !self.exchanges.is_empty()
    }

    /// Состоявшиеся обмены; забирает сервер.
    pub fn take_exchanged(&mut self) -> Vec<Exchanged> {
        std::mem::take(&mut self.exchanged)
    }

    /// Игрок, чей это корабль.
    pub(crate) fn player_of(&self, ship: ShipId) -> Option<PlayerId> {
        self.players.values().find(|p| p.ship == ship).map(|p| p.id)
    }

    fn player_name(&self, player: PlayerId) -> String {
        yellow(self.players.get(&player).map_or("", |p| p.name.as_str()))
    }

    /// Разговор с кораблём другого игрока: `text` и ответы «обмен» (`trade`) и «выход».
    fn peer_menu(&self, player: PlayerId, k: ShipId, text: String, trade: bool) -> ShipTalk {
        let me = self
            .players
            .get(&player)
            .and_then(|p| self.ships.get(&p.ship));
        let exit = match (me, self.ships.get(&k)) {
            (Some(me), Some(k)) => self.player_says(me, k, "Talk.Exit"),
            _ => String::new(),
        };
        let mut answers = Vec::new();
        if let Some(me) = me
            && (self.holds_grudge(me.id, k) || self.holds_grudge(k, me.id))
        {
            answers.push(ShipLine {
                text: "Помириться".into(),
                act: ShipAct::Peace,
            });
        }
        if trade {
            answers.push(ShipLine {
                text: "Обмен".into(),
                act: ShipAct::Exchange,
            });
        }
        answers.push(ShipLine {
            text: exit,
            act: ShipAct::Exit,
        });
        ShipTalk {
            ship: k,
            text,
            answers,
            peer: true,
            ..ShipTalk::default()
        }
    }

    /// Держит ли корабль `a` зло на корабль `b`: тот стрелял по нему последним или личное отношение — «враждебно».
    fn holds_grudge(&self, a: ShipId, b: ShipId) -> bool {
        let Some(s) = self.ships.get(&a) else {
            return false;
        };
        let k = self.ai.ranger_ids.iter().position(|&r| r == b);
        let relation = k.and_then(|k| s.ai.relations.get(k)).copied();
        s.ai.enemy == b || relation.is_some_and(|r| i32::from(r) < self.rules.balance.hits.hostile)
    }

    /// Корабль `a` (и его транклюкаторы) больше не считает `b` врагом: отношение — не хуже, чем между их расами сначала.
    fn forgive(&mut self, a: ShipId, b: ShipId) {
        let races = (self.ships.get(&a)).zip(self.ships.get(&b));
        let Some(start) = races.map(|(a, b)| {
            self.rules
                .balance
                .relations
                .between(a.race, b.race)
                .max(NEUTRAL)
        }) else {
            return;
        };
        let k = self.ai.ranger_ids.iter().position(|&r| r == b);
        for s in self.ships.values_mut() {
            let drone = s.ai.drone.as_ref().is_some_and(|d| d.master == a);
            if (s.id == a || drone) && s.ai.enemy == b {
                s.ai.enemy = 0;
            }
            if s.id == a
                && let Some(r) = k.and_then(|k| s.ai.relations.get_mut(k))
            {
                *r = (*r).max(start);
            }
        }
    }

    /// Строки чата о примирении; забирает сервер.
    pub fn take_peace_told(&mut self) -> Vec<(PlayerId, String)> {
        std::mem::take(&mut self.peace_told)
    }

    fn peace_tell(&mut self, from: PlayerId, to: PlayerId) {
        let name = self.players.get(&from).map_or("", |p| p.name.as_str());
        let text = format!("Мир: {name} больше не считает вас врагом.");
        self.peace_told.push((to, text));
    }

    /// «Помириться»: своё зло игрок `player` снимает сразу, а если зло держит и второй,
    /// решает он сам. Просить можно столько же раз, сколько и об обмене.
    fn peace(&mut self, player: PlayerId, me: ShipId, k: ShipId, other: PlayerId) -> ShipTalk {
        self.forgive(me, k);
        let name = self.player_name(other);
        let trade = !self.exchange_refused(player, other);
        if !self.holds_grudge(k, me) {
            let text = format!("Мир. {name} вам больше не враг.");
            self.peace_tell(player, other);
            return self.peer_menu(player, k, text, trade);
        }
        if !trade || !self.can_exchange(other, me) {
            let text = format!(
                "С вашей стороны вражды нет. {name} пока не может ответить — предложите мир позже."
            );
            return self.peer_menu(player, k, text, trade);
        }
        let day = self.day;
        let r = (self.exchange_refused.entry((player, other))).or_default();
        *r = (r.0.saturating_add(1), day);
        let ask = ShipTalk {
            ship: me,
            text: format!("{} предлагает помириться.", self.player_name(player)),
            answers: vec![
                ShipLine {
                    text: "Согласиться".into(),
                    act: ShipAct::PeaceYes,
                },
                ShipLine {
                    text: "Отказаться".into(),
                    act: ShipAct::Exit,
                },
            ],
            peer: true,
            ..ShipTalk::default()
        };
        self.peer_talk_set(other, ask);
        let text = format!("С вашей стороны вражды нет. {name} решает, мириться ли.");
        self.peer_menu(player, k, text, trade)
    }

    /// Щелчок «разговор» по кораблю `k` игрока `other`; условия разговора уже проверены.
    pub(crate) fn peer_talk_open(&mut self, player: PlayerId, k: ShipId, other: PlayerId) {
        let name = self.player_name(other);
        let here = self.online.contains(&other)
            && self.players.get(&other).is_some_and(|p| p.dead.is_none());
        let text = if here {
            format!("{name} на связи.")
        } else {
            format!("{name} не отвечает.")
        };
        let trade = here && !self.exchange_refused(player, other);
        let talk = self.peer_menu(player, k, text, trade);
        self.peer_talk_set(player, talk);
    }

    fn peer_talk_set(&mut self, player: PlayerId, talk: ShipTalk) {
        if let Some(sid) = self.players.get(&player).map(|p| p.ship) {
            self.pick_face(talk.ship, sid);
        }
        if let Some(p) = self.players.get_mut(&player) {
            p.ship_talk = Some(talk);
        }
        self.exchange_news.insert(player);
    }

    /// Может ли игрок сейчас ответить на запрос обмена корабля `me`: в сети, жив, в космосе и ничем не занят. Окно
    /// разговора с самим `me` не занятость: оба могли заговорить разом.
    fn can_exchange(&self, player: PlayerId, me: ShipId) -> bool {
        let Some(p) = self.players.get(&player) else {
            return false;
        };
        let talk = p.ship_talk.as_ref();
        let free =
            talk.is_none_or(|t| t.peer && t.ship == me) && self.exchange_of(player).is_none();
        self.online.contains(&player)
            && p.dead.is_none()
            && self.ships.get(&p.ship).is_some_and(in_open_space)
            && free
            && !self.hail_waiting(player)
            && !self.tq_holds(player)
            && !self.in_prison_quest(player)
            && !self.arcade_calls.iter().any(|c| c.owner == p.ship)
            && !self.busy.contains(&player)
    }

    /// Просить обмена у `to` игроку `from` пока нельзя: [`REFUSALS`] запроса подряд остались без согласия, и с последнего
    /// не прошло [`REFUSED_DAYS`] суток. Без этого окно запроса выскакивало бы у второго без конца. Второй
    /// предложить обмен может всегда.
    fn exchange_refused(&self, from: PlayerId, to: PlayerId) -> bool {
        (self.exchange_refused.get(&(from, to)))
            .is_some_and(|&(n, day)| n >= REFUSALS && self.day < day + REFUSED_DAYS)
    }

    /// Игрок закрыл окно запроса: отказал или снял свой. Занятость, выход из сети и таймер отказом не считаются.
    pub(crate) fn exchange_refuse(&mut self, player: PlayerId) {
        let Some(e) = self.exchange_of(player).map(|(i, _)| &self.exchanges[i]) else {
            return;
        };
        if !e.open {
            let (key, day) = ((e.who[0], e.who[1]), self.day);
            let r = self.exchange_refused.entry(key).or_default();
            *r = (r.0.saturating_add(1), day);
        }
    }

    /// Кто из игроков занят активностью (бой, квест, карта перелёта): их разговор с игроком закрывается, запрос и обмен
    /// прерваны — окно отнимало бы мышь и клавиши посреди боя.
    pub fn set_busy(&mut self, ids: &[PlayerId]) {
        self.busy = ids.to_vec();
        self.exchanges_leave(ids);
    }

    /// Таймер хода вышел: запросы и обмены прерваны. Кому об этом сказать.
    pub fn exchanges_timeout(&mut self) -> Vec<PlayerId> {
        let who: Vec<PlayerId> = std::mem::take(&mut self.exchanges)
            .into_iter()
            .flat_map(|e| e.who)
            .collect();
        self.peer_talks_close(&who);
        who
    }

    fn exchanges_leave(&mut self, ids: &[PlayerId]) {
        for &p in ids {
            self.exchange_drop(p);
        }
        self.peer_talks_close(ids);
    }

    fn peer_talks_close(&mut self, ids: &[PlayerId]) {
        for id in ids {
            let talk = self.players.get_mut(id).map(|p| &mut p.ship_talk);
            if talk.is_some_and(|t| t.take_if(|t| t.peer).is_some()) {
                self.exchange_news.insert(*id);
            }
        }
    }

    fn exchange_of(&self, player: PlayerId) -> Option<(usize, usize)> {
        self.exchanges.iter().enumerate().find_map(|(i, e)| {
            let side = e.who.iter().position(|p| *p == player)?;
            Some((i, side))
        })
    }

    /// Ответ в разговоре с игроком. `None` — окно закрыть.
    pub(crate) fn peer_answer(
        &mut self,
        player: PlayerId,
        me: ShipId,
        k: ShipId,
        act: &ShipAct,
    ) -> Option<ShipTalk> {
        let other = self.player_of(k)?;
        match act {
            ShipAct::Peace => Some(self.peace(player, me, k, other)),
            ShipAct::PeaceYes => {
                self.forgive(me, k);
                self.exchange_refused.remove(&(other, player));
                self.peace_tell(player, other);
                // Окно просившего, если оно ещё открыто, — уже с ответом.
                let waits = self.players.get(&other).and_then(|p| p.ship_talk.as_ref());
                if waits.is_some_and(|t| t.peer && t.ship == me) {
                    let text = format!("Мир. {} вам больше не враг.", self.player_name(player));
                    let trade = !self.exchange_refused(other, player);
                    let talk = self.peer_menu(other, me, text, trade);
                    self.peer_talk_set(other, talk);
                }
                None
            }
            ShipAct::Exchange => {
                let name = self.player_name(other);
                if !self.can_exchange(other, me) {
                    let text = format!("{name} сейчас не может ответить.");
                    return Some(self.peer_menu(player, k, text, true));
                }
                if self.exchange_refused(player, other) {
                    let text = format!("{name} не хочет обмена. Спросить снова можно позже.");
                    return Some(self.peer_menu(player, k, text, false));
                }
                self.exchanges.push(Exchange {
                    shown: Default::default(),
                    who: [player, other],
                    offers: Default::default(),
                    open: false,
                    rev: 1,
                });
                let ask = ShipTalk {
                    ship: me,
                    text: format!(
                        "{} предлагает обмен предметами и деньгами.",
                        self.player_name(player)
                    ),
                    answers: vec![
                        ShipLine {
                            text: "Согласиться".into(),
                            act: ShipAct::ExchangeYes,
                        },
                        ShipLine {
                            text: "Отказаться".into(),
                            act: ShipAct::ExchangeNo,
                        },
                    ],
                    peer: true,
                    ..ShipTalk::default()
                };
                self.peer_talk_set(other, ask);
                Some(ShipTalk {
                    ship: k,
                    text: format!("Ждём ответа. {name} решает, начинать ли обмен."),
                    answers: vec![ShipLine {
                        text: "Отменить запрос".into(),
                        act: ShipAct::ExchangeNo,
                    }],
                    peer: true,
                    ..ShipTalk::default()
                })
            }
            ShipAct::ExchangeYes => {
                let (i, _) = self.exchange_of(player)?;
                self.exchanges[i].open = true;
                self.exchange_refused.remove(&(other, player));
                let talk = |ship| ShipTalk {
                    ship,
                    peer: true,
                    ..ShipTalk::default()
                };
                self.peer_talk_set(other, talk(me));
                Some(talk(k))
            }
            _ => None,
        }
    }

    /// Окно разговора с игроком закрыто: его запрос или обмен прерван, второй об этом узнаёт.
    pub(crate) fn exchange_drop(&mut self, player: PlayerId) {
        let Some((i, side)) = self.exchange_of(player) else {
            return;
        };
        let e = self.exchanges.remove(i);
        let other = e.who[1 - side];
        self.exchange_news.insert(other);
        // Запрос снят тем, кто просил: окна у второго больше нет.
        let quiet = (!e.open && side == 0) || !self.online.contains(&other);
        let me = (self.players.get(&player))
            .filter(|_| !quiet)
            .map(|p| p.ship);
        let Some(me) = me else {
            if let Some(p) = self.players.get_mut(&other) {
                p.ship_talk = None;
            }
            return;
        };
        let name = self.player_name(player);
        let text = if e.open {
            format!("{name} прерывает обмен.")
        } else {
            format!("{name} отказывается от обмена.")
        };
        let talk = self.peer_menu(other, me, text, !self.exchange_refused(other, player));
        self.peer_talk_set(other, talk);
    }

    /// Обмены тех, кто вышел из сети, прерваны.
    pub(crate) fn exchanges_offline(&mut self) {
        let gone = (self.exchanges.iter().flat_map(|e| e.who)).filter(|p| !self.online.contains(p));
        for p in gone.collect::<Vec<_>>() {
            self.exchange_drop(p);
            if let Some(p) = self.players.get_mut(&p) {
                p.ship_talk = None;
            }
        }
    }

    /// Сколько единиц строки `lot` есть у корабля `sid` и можно отдать.
    fn lot_have(&self, sid: ShipId, lot: Lot) -> Result<u32, Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        match lot {
            Lot::Goods(kind) => (s.ai.cargo.get(usize::from(kind)))
                .map(|c| c.count)
                .filter(|n| *n > 0)
                .ok_or(Reject::NoGoods),
            Lot::Item(id) => {
                let it = (s.gear.equipment.iter().chain(&s.gear.artifacts))
                    .find(|i| i.id == id && !i.installed)
                    .ok_or(Reject::NoItem)?;
                if it.kind == HULL {
                    return Err(Reject::Hull);
                }
                if it.no_drop || it.destroy > 0 {
                    return Err(Reject::NoDrop);
                }
                let worn = |i: &GearItem| i.kind == it.kind && i.installed;
                if matches!(it.kind, TANK | ENGINE) && !s.gear.equipment.iter().any(worn) {
                    return Err(if it.kind == ENGINE {
                        Reject::LastEngine
                    } else {
                        Reject::LastTank
                    });
                }
                Ok(if is_stack(it.kind) {
                    it.stack_n().max(0) as u32
                } else {
                    1
                })
            }
        }
    }

    /// Предложить `count` единиц `lot`; 0 — убрать строку.
    pub(crate) fn exchange_put(
        &mut self,
        player: PlayerId,
        lot: Lot,
        count: u32,
    ) -> Result<(), Reject> {
        let (i, side) = self.exchange_open(player)?;
        let sid = self.players[&player].ship;
        if count > 0 && self.lot_have(sid, lot)? < count {
            return Err(Reject::NoGoods);
        }
        let lots = &mut self.exchanges[i].offers[side].lots;
        let at = lots.iter().position(|l| l.0 == lot);
        match at {
            Some(k) if lots[k].1 == count => return Ok(()),
            Some(k) if count == 0 => {
                lots.remove(k);
            }
            Some(k) => lots[k].1 = count,
            None if count == 0 => return Ok(()),
            None if lots.len() >= LOTS => return Err(Reject::NoSlot),
            None => lots.push((lot, count)),
        }
        self.exchange_changed(i);
        Ok(())
    }

    /// Предложить деньги.
    pub(crate) fn exchange_money(&mut self, player: PlayerId, money: u32) -> Result<(), Reject> {
        let (i, side) = self.exchange_open(player)?;
        let sid = self.players[&player].ship;
        if !self.private_treasury || self.ships.get(&sid).is_none_or(|s| s.ai.money < money) {
            return Err(Reject::NoMoney);
        }
        if std::mem::replace(&mut self.exchanges[i].offers[side].money, money) != money {
            self.exchange_changed(i);
        }
        Ok(())
    }

    /// Согласие игрока с состоянием `rev` или его снятие. Состояние уже другое — согласия нет, окно придёт новым.
    pub(crate) fn exchange_ok(
        &mut self,
        player: PlayerId,
        rev: u32,
        ok: bool,
    ) -> Result<(), Reject> {
        let (i, side) = self.exchange_open(player)?;
        self.exchange_check(i);
        self.exchange_told(i);
        if ok && self.exchanges[i].rev != rev {
            return Ok(());
        }
        if ok && self.exchange_short(i).iter().any(|n| *n > 0) {
            return Err(Reject::NoSpace);
        }
        let e = &mut self.exchanges[i];
        e.offers[side].ok = ok;
        if e.offers.iter().all(|o| o.ok) {
            let e = self.exchanges.remove(i);
            self.exchange_do(e);
        }
        Ok(())
    }

    fn exchange_open(&self, player: PlayerId) -> Result<(usize, usize), Reject> {
        self.exchange_of(player)
            .filter(|(i, _)| self.exchanges[*i].open)
            .ok_or(Reject::NoTalk)
    }

    fn exchange_changed(&mut self, i: usize) {
        let shown = [self.offer_lots(i, 0), self.offer_lots(i, 1)];
        let e = &mut self.exchanges[i];
        e.shown = shown;
        e.rev = e.rev.wrapping_add(1);
        e.offers.iter_mut().for_each(|o| o.ok = false);
        self.exchange_told(i);
    }

    fn exchange_told(&mut self, i: usize) {
        self.exchange_news.extend(self.exchanges[i].who);
    }

    /// Убрать из предложений то, чего у игроков уже нет.
    fn exchange_check(&mut self, i: usize) {
        let mut e = self.exchanges[i].clone();
        for (who, o) in e.who.iter().zip(&mut e.offers) {
            let Some(sid) = self.players.get(who).map(|p| p.ship) else {
                continue;
            };
            o.lots.retain_mut(|(lot, n)| {
                *n = self.lot_have(sid, *lot).map_or(0, |have| have.min(*n));
                *n > 0
            });
            let purse = self.ships.get(&sid).map_or(0, |s| s.ai.money);
            o.money = o.money.min(if self.private_treasury { purse } else { 0 });
        }
        if e.offers != self.exchanges[i].offers
            || e.shown != [self.offer_lots(i, 0), self.offer_lots(i, 1)]
        {
            self.exchanges[i] = e;
            self.exchange_changed(i);
        }
    }

    /// Строка предложения корабля `sid`: предмет или товар, вес и цена.
    fn lot_view(&self, sid: ShipId, lot: Lot, count: u32) -> Option<LotView> {
        let s = self.ships.get(&sid)?;
        Some(match lot {
            Lot::Goods(kind) => {
                let mid = self.price_bounds()[usize::from(kind.min(7))].mid;
                LotView {
                    lot,
                    item: None,
                    count,
                    size: count as i32,
                    price: (mid.max(0) as u32).saturating_mul(count),
                }
            }
            Lot::Item(id) => {
                let mut it = (s.gear.equipment.iter().chain(&s.gear.artifacts))
                    .find(|i| i.id == id)?
                    .clone();
                // Вся стопка переходит той же записью, со своим именем ([`World::exchange_take`]).
                if is_stack(it.kind) && i64::from(count) < i64::from(it.stack_n()) {
                    let unit = self.unit_size(&it);
                    it = crate::countables::split(&mut it, count as i32, unit, id);
                }
                LotView {
                    lot,
                    count,
                    size: it.size,
                    price: it.price.max(0) as u32,
                    item: Some(it),
                }
            }
        })
    }

    fn offer_lots(&self, i: usize, side: usize) -> Vec<LotView> {
        let e = &self.exchanges[i];
        let sid = self.players.get(&e.who[side]).map_or(0, |p| p.ship);
        (e.offers[side].lots.iter())
            .filter_map(|(lot, n)| self.lot_view(sid, *lot, *n))
            .collect()
    }

    /// Сколько места не хватит каждой стороне: обмен не вправе перегрузить трюм или перегрузить его сильнее.
    fn exchange_short(&self, i: usize) -> [i32; 2] {
        let weight = [0, 1].map(|k| self.offer_lots(i, k).iter().map(|l| l.size).sum::<i32>());
        [0, 1].map(|k| {
            let ship = self.players.get(&self.exchanges[i].who[k]).map(|p| p.ship);
            let free = ship
                .and_then(|s| self.ships.get(&s))
                .map_or(0, crate::ai::items::free_space);
            let gain = weight[1 - k] - weight[k];
            if gain > 0 { (gain - free).max(0) } else { 0 }
        })
    }

    /// Идущий обмен для окна игрока.
    pub fn exchange_view(&self, player: PlayerId) -> Option<ExchangeView> {
        let (i, side) = self.exchange_open(player).ok()?;
        let e = &self.exchanges[i];
        let short = self.exchange_short(i);
        let view = |k: usize| SideView {
            lots: self.offer_lots(i, k),
            money: e.offers[k].money,
            ok: e.offers[k].ok,
            short: short[k],
        };
        let purse = (self.players.get(&player)).and_then(|p| self.ships.get(&p.ship));
        Some(ExchangeView {
            rev: e.rev,
            mine: view(side),
            theirs: view(1 - side),
            money: purse.filter(|_| self.private_treasury).map(|s| s.ai.money),
        })
    }

    /// Обмен `e`: сперва всё снимается с обоих кораблей, затем раздаётся.
    fn exchange_do(&mut self, e: Exchange) {
        let ships = e.who.map(|p| self.players.get(&p).map_or(0, |p| p.ship));
        let mut gave = [String::new(), String::new()];
        let mut items: [Vec<GearItem>; 2] = Default::default();
        // Учёт покупок («куплено» и сумма) остаётся у купившего, как при сдаче на склад: по нему считается торговый опыт.
        let mut goods: [Vec<(usize, u32, i32)>; 2] = Default::default();
        for k in 0..2 {
            let mut words = Vec::new();
            for (lot, n) in &e.offers[k].lots {
                match lot {
                    Lot::Goods(kind) => {
                        let g = usize::from(*kind);
                        let Some(s) = self.ships.get_mut(&ships[k]) else {
                            continue;
                        };
                        let c = &mut s.ai.cargo[g];
                        let n = (*n).min(c.count);
                        let cost = part(c.cost.into(), n, c.count) as i32;
                        c.count -= n;
                        c.cost = c.cost.wrapping_sub(cost);
                        s.gear.cargo = s.gear.cargo.saturating_sub(n);
                        goods[k].push((g, n, cost));
                        let name = self.lines_opt(&format!("Items.Goods.Name.{}", g + 1));
                        words.push(format!("{} — {n} ед.", name.unwrap_or_default()));
                    }
                    Lot::Item(id) => {
                        if let Some(it) = self.exchange_take(ships[k], *id, *n) {
                            let name = self.item_name(&it);
                            words.push(match is_stack(it.kind) {
                                true => format!("{name} — {} шт.", it.stack_n()),
                                false => name,
                            });
                            items[k].push(it);
                        }
                    }
                }
            }
            if e.offers[k].money > 0 {
                words.push(format!("{} кр.", e.offers[k].money));
            }
            gave[k] = words.join(", ");
        }
        for k in 0..2 {
            let to = ships[1 - k];
            for it in std::mem::take(&mut items[k]) {
                if it.kind == crate::loot::TRANCLUCATOR {
                    self.packed_master(&it, to);
                }
                self.stored_to_hold(to, it);
            }
            let (out, back) = (e.offers[k].money, e.offers[1 - k].money);
            if let Some(s) = self.ships.get_mut(&ships[k]) {
                s.ai.money = s.ai.money.saturating_sub(out).saturating_add(back);
            }
            if let Some(s) = self.ships.get_mut(&to) {
                for (g, n, cost) in &goods[k] {
                    let c = &mut s.ai.cargo[*g];
                    c.count = c.count.saturating_add(*n);
                    c.cost = c.cost.wrapping_add(*cost);
                    s.gear.cargo = s.gear.cargo.saturating_add(*n);
                }
            }
        }
        for (p, s) in e.who.iter().zip(ships) {
            self.refresh(s);
            if let Some(p) = self.players.get_mut(p) {
                p.ship_talk = None;
            }
        }
        self.exchange_news.extend(e.who);
        self.exchanged.push(Exchanged { who: e.who, gave });
    }

    /// Снять с корабля предмет `id`; от стопки — `n` единиц.
    fn exchange_take(&mut self, sid: ShipId, id: u32, n: u32) -> Option<GearItem> {
        let spot = self.find(sid, id, None)?;
        let it = self.item_at(sid, spot);
        let n = i32::try_from(n).unwrap_or(i32::MAX);
        if is_stack(it.kind) && n < it.stack_n() {
            let mut rest = it.clone();
            let new = self.split_stack(&mut rest, n);
            if let (Some(s), Spot::Gear(i)) = (self.ships.get_mut(&sid), spot) {
                s.gear.equipment[i] = rest;
            }
            return Some(new);
        }
        Some(self.take(sid, spot))
    }
}
