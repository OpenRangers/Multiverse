use crate::ai::rng::ShipRng;
use crate::ai::view::View;
use crate::model::*;
use serde::{Deserialize, Serialize};

/// Оклик требует счётчик дней игрока не меньше этого.
pub const HAIL_GAP: u32 = 7;

pub(crate) fn default_hail_days() -> u32 {
    HAIL_GAP
}

/// У корабля один срок для денег, груза и выкупа.
/// Ноль означает новый корабль, в том числе в первые 30 суток партии.
pub(crate) fn tribute_ready(w: &World, ship: &Ship) -> bool {
    let last = ship.ai.tribute_day;
    last <= 0 || u64::from(w.day) >= last as u64 + u64::from(w.rules.balance.bargaining.pact_days)
}

/// Вид оклика.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HailKind {
    /// Просьба о помощи против `target`.
    Help,
    /// Вымогательство груза.
    Goods,
    /// Вымогательство денег `money`.
    Money,
    /// Выкуп за мир: транспорт предлагает игроку `money`.
    Truce,
    /// Уход напарника `from` от лидера-игрока: причина в `money` (`ship_deal::LEAVE_*`); ответ
    /// только закрывает окно.
    Partner,
}

/// Оклик, ждущий ответа игрока.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hail {
    pub kind: HailKind,
    /// Кто окликнул.
    pub from: ShipId,
    /// Корабль окликнутого игрока.
    pub to: ShipId,
    /// Цель просьбы о помощи или пират, за которого отвечает игрок при выкупе (иначе 0).
    pub target: ShipId,
    /// Сумма вымогательства денег.
    pub money: u32,
    /// Сутки, в которые оклик пришёл (номер дня подготовки).
    pub day: u32,
    /// Ответ: `Some(true)` — «да», `Some(false)` — «нет»; `None` — не ответил (к расчёту — `Esc`).
    pub answer: Option<bool>,
}

/// Ответ в окне оклика.
#[derive(Clone, Debug, PartialEq)]
pub struct HailAnswer {
    pub text: String,
    /// «Да» (ответ 1) или «нет» (0).
    pub yes: bool,
}

impl HailAnswer {
    /// Первый ответ «нет денег/товара» отличен от согласия даже при одинаковом тексте мода.
    pub fn id(&self, kind: HailKind, index: usize) -> u8 {
        if matches!(kind, HailKind::Money | HailKind::Goods) && index == 0 && !self.yes {
            2
        } else {
            index as u8
        }
    }
}

/// Окно оклика для клиента окликнутого.
#[derive(Clone, Debug, PartialEq)]
pub struct HailView {
    pub kind: HailKind,
    pub from: ShipId,
    pub name: String,
    /// Ключ портрета капитана без суффикса: `Bm.Captain.2<раса пилота><лицо>` (клиент дописывает `i` / `a`).
    pub captain: String,
    /// Вторая строка под именем — как `ShipCard::kind` (характер рейнджера, вид корабля).
    pub kind_line: Option<String>,
    /// Цель просьбы о помощи (иначе 0) — клиент красит её имя в тексте как ссылку.
    pub target: ShipId,
    pub text: String,
    pub answers: Vec<HailAnswer>,
}

impl View<'_> {
    /// Можно ли окликнуть корабль игрока `t`: счётчик дней ≥ 7 и в эти сутки оклика ещё не было (в мире,
    /// у кораблей, решивших раньше, и в решении этого корабля — `pending`). Выкуп за мир оклика за сутки не занимает.
    pub fn can_hail(&self, t: &Ship, pending: &[Hail]) -> bool {
        let Some(p) = t.player.and_then(|id| self.w.players.get(&id)) else {
            return false;
        };
        !self.w.busy.contains(&p.id)
            && p.hail_days >= self.w.rules.balance.voyage.hail
            && !p.hailed_today
            && !self.hailed.contains(&t.id)
            && !pending.iter().any(|h| h.to == t.id && h.resets_counter())
    }
}

/// Переговоры двух NPC, показанные игрокам рядом: `from` сказал `ask`, `to` ответил `reply` (ключи
/// `Talk.*`); цель просьбы о помощи, сумма и месяцы — для подстановок.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Chat {
    pub from: ShipId,
    pub to: ShipId,
    pub target: ShipId,
    pub ask: String,
    pub reply: String,
    pub money: u32,
    pub months: u32,
}

impl Hail {
    /// Вымогательство — деньги или груз.
    pub(crate) fn is_demand(&self) -> bool {
        matches!(self.kind, HailKind::Goods | HailKind::Money)
    }

    /// Просьба о помощи или вымогательство: обнуляют счётчик дней окликнутого сразу и бывают раз в сутки; выкуп за мир и
    /// уход напарника — нет.
    pub(crate) fn resets_counter(&self) -> bool {
        self.is_demand() || self.kind == HailKind::Help
    }

    /// Вид разговора, который начал корабль: 0 вымогательство денег, 1 груза, 2
    /// выкуп за мир, 3 зов на совместную атаку, 4 разрыв напарничества, 5 конец контракта напарника, 6 бунт напарника.
    pub fn talk_type(&self) -> i32 {
        match self.kind {
            HailKind::Money => 0,
            HailKind::Goods => 1,
            HailKind::Truce => 2,
            HailKind::Help => 3,
            HailKind::Partner => match self.money {
                crate::ship_deal::LEAVE_END | crate::ship_deal::LEAVE_END_LOW => 5,
                crate::ship_deal::LEAVE_RIOT => 6,
                _ => 4,
            },
        }
    }
}

impl World {
    /// Два счётчика поля 45 для копии выбранного игрока, в том числе до входа.
    pub fn message_counters(&self, ship: ShipId) -> (u32, u32) {
        self.players
            .values()
            .find(|p| p.ship == ship)
            .map(|p| (p.hail_days, p.silent_days))
            .or_else(|| self.saved_hail.filter(|_| self.local_ship == Some(ship)))
            .unwrap_or((HAIL_GAP, 0))
    }

    /// Итог вымогательства вне суток звезды. `truce` — прежнее «перемирие» вымогателя-NPC, чьё решение уже записано; ответ игрока и его требование ставят перемирие сами — `None`.
    pub(crate) fn apply_extortion_outside_day(
        &mut self,
        x: &crate::ai::extort::Extortion,
        truce: Option<ShipId>,
    ) {
        crate::ai::apply_extortion_now(self, x, truce);
    }

    /// Ответ за пирата: при ручном ответе ждём команду, автопилот продолжает до отказа или исчерпания денег.
    fn truce_offer(&mut self, mut h: Hail) {
        use crate::ai::{extort, fear, rng::ShipRng};
        loop {
            let Some(yes) = h.answer else {
                self.ai.hails.push(h);
                return;
            };
            if h.target != 0 {
                self.ransom_bubble(h.from, h.target, h.money, yes, true);
            }
            if self.resolve_truce(&h, yes) {
                self.hail_told(&h);
            }
            if !yes
                || h.target == 0
                || h.money == 0
                || self.ships.get(&h.from).is_none_or(|s| s.ai.money == 0)
            {
                return;
            }
            // Повтор — от нового пересчёта страха: он же может сменить врага.
            let Some(again) = self
                .ships
                .get(&h.from)
                .map(|r| fear::recount(&View::new(self), r))
            else {
                return;
            };
            if let Some(r) = self.ships.get_mut(&h.from) {
                again.apply(r);
            }
            let v = View::new(self);
            let Some(r) = v.ship(h.from) else {
                return;
            };
            if r.ai.enemy != h.target || !again.fear {
                return;
            }
            let mut rng = ShipRng(r.ai.rng);
            let mut activity = [0; 3];
            let next = extort::ransom(&v, r, &mut rng, &self.ai.hails, &mut activity);
            if let Some(s) = self.ships.get_mut(&h.from) {
                s.ai.rng = rng.0;
                if activity[crate::rank::TRADER] > 0 {
                    crate::rank::add_activity(
                        s,
                        crate::rank::TRADER,
                        activity[crate::rank::TRADER],
                    );
                }
            }
            let Some(extort::Ransom::Hail(next)) = next else {
                return;
            };
            h = next;
        }
    }

    /// Записать оклики решения корабля: в очередь ответов, счётчик игрока — 0, оклик за сутки был.
    pub(crate) fn add_hails(&mut self, hails: &[Hail]) {
        for h in hails {
            // Окно оклика показывает портрет: лицо — при первом показе.
            // Отвечено сразу (автопилот, маскировка) — окна нет.
            if h.answer.is_none() {
                self.pick_face(h.from, h.to);
            }
            // Выкуп проверяет счётчик, но не сбрасывает его и «оклик за сутки» не ставит.
            if h.kind == HailKind::Truce {
                self.truce_offer(h.clone());
                continue;
            }
            if let Some(p) = self.players.values_mut().find(|p| p.ship == h.to) {
                p.hail_days = 0;
                p.hailed_today = true;
            }
            if h.is_demand() {
                self.demand_reaction(h);
            }
            self.ai.hails.push(h.clone());
        }
    }

    /// Вымогательство дошло до вопроса игроку, до окна: на рейнджера —
    /// реакция, тяга `U` генератора игрока, при `U < 0,05` обида (как у рейнджера-NPC: отношения и ещё +2 пиратской
    /// активности); врага в этой звезде у игрока нет — им становится вымогатель. «Нет» этого не отменяет.
    fn demand_reaction(&mut self, h: &Hail) {
        let ranger = self
            .ships
            .get(&h.from)
            .is_some_and(|a| a.look.label == crate::ai::view::LABEL_RANGER);
        if ranger && let Some(t) = self.ships.get_mut(&h.to) {
            let mut r = ShipRng(t.ai.rng);
            let u = r.unit();
            t.ai.rng = r.0;
            if u < self.rules.balance.extortion_rates.pirate_offense {
                self.offend(h.from, h.to);
            }
        }
        let takes = {
            let v = View::new(self);
            v.ship(h.to)
                .is_some_and(|t| crate::ai::extort::takes_enemy(&v, t))
        };
        if takes && let Some(t) = self.ships.get_mut(&h.to) {
            t.ai.enemy = h.from;
        }
    }

    pub(crate) fn slight(&mut self, t: ShipId, a: ShipId) {
        self.bump_relation(t, a, -self.rules.balance.assistance.offense);
    }

    /// Событие 32 `OnShipTalkedWithPlayer` окликнутому игроку: объект 1 — окликнувший корабль. Уход напарника — когда окно закрыто, при любом ответе, игрок в той же звезде в обычном
    /// космосе; просьба, требование и выкуп — после исполнения «да», не
    /// исполнено (отдал деньги раньше, цель ушла) — события нет. На автопилоте — тоже. `GetTalkType` в событии — вид
    /// этого оклика, хотя после него игрок мог ответить на другой.
    pub(crate) fn hail_told(&mut self, h: &Hail) {
        use crate::scripts::{REF_SHIP, events::ON_SHIP_TALKED_WITH_PLAYER};
        let (Some(me), Some(k)) = (self.ships.get(&h.to), self.ships.get(&h.from)) else {
            return;
        };
        let near = me.star == k.star && crate::targets::in_space(me);
        if self.on_autopilot(h.to) || (h.kind == HailKind::Partner && !near) {
            return;
        }
        let none = mv_script::Value::Dword(0);
        let o1 = mv_script::Value::Dword(REF_SHIP | h.from);
        let last = std::mem::replace(&mut self.ai.last_talk_type, h.talk_type());
        self.ship_note(h.to, ON_SHIP_TALKED_WITH_PLAYER, o1, none, 0);
        self.ai.last_talk_type = last;
    }

    /// Конец суток галактики: счётчик дней +1, «оклик за сутки» снимается.
    pub(crate) fn hail_day_end(&mut self) {
        for p in self.players.values_mut() {
            p.hail_days = p.hail_days.saturating_add(1);
            p.silent_days = p.silent_days.saturating_add(1);
            p.hailed_today = false;
        }
    }

    /// Самый ранний ждущий ответа оклик корабля `k` игроку на корабле `me`, если разговор открыт окликом
    /// ([`World::hail_talk`]).
    pub(crate) fn hail_of_talk(&self, me: ShipId, k: ShipId) -> Option<&Hail> {
        if self.hail_talk != Some(me) {
            return None;
        }
        self.ai
            .hails
            .iter()
            .find(|h| h.to == me && h.answer.is_none())
            .filter(|h| h.from == k)
    }

    /// Текст окна при сборке «вход»: у оклика — текст оклика, иначе приветствие корабля.
    pub(crate) fn entry_text(&mut self, me: ShipId, k: ShipId) -> String {
        if let Some(v) = self.hail_of_talk(me, k).and_then(|h| self.hail_view(h)) {
            return v.text;
        }
        self.ship_greeting(me, k)
    }

    pub(crate) fn base_menu(
        &self,
        me: ShipId,
        k: ShipId,
        text: String,
    ) -> crate::ship_talk::ShipTalk {
        use crate::ship_talk::{ShipAct, ShipLine, ShipTalk};
        let Some(v) = self.hail_of_talk(me, k).and_then(|h| self.hail_view(h)) else {
            return self.talk_menu(me, k, text);
        };
        ShipTalk {
            ship: k,
            text,
            answers: v
                .answers
                .into_iter()
                .enumerate()
                .map(|(n, a)| ShipLine {
                    act: ShipAct::Hail(a.id(v.kind, n)),
                    text: a.text,
                })
                .collect(),
            ..ShipTalk::default()
        }
    }

    /// Собеседник открытого окна разговора игрока в космосе: разговор с кораблём или показанный оклик.
    pub(crate) fn talk_window(&self, player: PlayerId) -> Option<ShipId> {
        let p = self.players.get(&player)?;
        match &p.ship_talk {
            Some(t) => Some(t.ship),
            None => self.hail_forms.get(&p.ship).copied(),
        }
    }

    /// Окна окликов показаны: у каждого игрока без разговора — самый ранний ждущий ответа оклик; 24 игроку и окликнувшему,
    /// один раз на окно.
    fn hail_forms_open(&mut self) {
        if !self.act_ready() {
            return;
        }
        let shown: Vec<(ShipId, ShipId)> = (self.players.values())
            .filter(|p| p.ship_talk.is_none() && !self.hail_forms.contains_key(&p.ship))
            .filter_map(|p| {
                let mut wait = self.ai.hails.iter();
                let h = wait.find(|h| h.to == p.ship && h.answer.is_none())?;
                Some((h.to, h.from))
            })
            .collect();
        for (me, k) in shown {
            self.hail_forms.insert(me, k);
            self.talk_form_events(me, k, true);
        }
    }

    /// Окно оклика закрыто — 25 игроку и окликнувшему.
    pub(crate) fn hail_form_close(&mut self, me: ShipId, k: ShipId) {
        if self.hail_forms.remove(&me).is_some() {
            self.talk_form_events(me, k, false);
        }
    }

    /// Окно оклика у игрока скриптов — разговором: сборка «вход» с текстом оклика,
    /// третьим блоком и ответами оклика; `TalkByAI() = 1`, собеседник — окликнувший. Открывается, когда у игрока нет
    /// разговора, — после суток и после ответа на прежний оклик (окна по одному, раньше — раньше). Окно, в котором
    /// скрипты ничего не поменяли (текст и ответы — как у оклика), остаётся обычным окном оклика.
    pub(crate) fn hail_talks_open(&mut self) {
        use crate::{scripts::flow::TalkCode, ship_talk::ShipAct};
        self.hail_forms_open();
        if !self.ai.scripts_on || self.hail_talk.is_some() {
            return;
        }
        let Some(me) = crate::scripts::script_player(self) else {
            return;
        };
        let Some(pid) = self
            .players
            .iter()
            .find(|(_, p)| p.ship == me)
            .map(|(id, _)| *id)
        else {
            return;
        };
        if self.ship_talking(pid) {
            return;
        }
        let Some(h) = self
            .ai
            .hails
            .iter()
            .find(|h| h.to == me && h.answer.is_none())
            .cloned()
        else {
            return;
        };
        let Some(view) = self.hail_view(&h) else {
            return;
        };
        self.hail_talk = Some(me);
        self.script_flow.leave_talk = false;
        let talk = self.with_talk_code(TalkCode::Space, |w| w.talk_start(me, h.from, None));
        // Код попросил другой экран — оклик закрывается, как любой разговор в космосе.
        let plain = !self.script_flow.leave_talk
            && talk.text == view.text
            && talk.answers.len() == view.answers.len()
            && talk
                .answers
                .iter()
                .zip(&view.answers)
                .all(|(l, a)| matches!(l.act, ShipAct::Hail(_)) && l.text == a.text);
        if plain {
            self.hail_talk = None;
            self.talk_partner = 0;
            return;
        }
        self.set_ship_talk(pid, talk);
        if !self.ship_talking(pid) {
            self.hail_talks_open();
        }
    }

    /// Ответ `n` оклика в окне-разговоре: как ответ в окне оклика ([`World::hail_answer`] закрывает и его); оклика уже
    /// нет — окно просто закрывается.
    pub(crate) fn hail_talk_answer(
        &mut self,
        player: PlayerId,
        n: u8,
    ) -> Result<(), crate::Reject> {
        let r = self.hail_answer(player, n);
        if r.is_err() {
            self.ship_talk_end(player);
        }
        r
    }

    /// Окно-разговор оклика корабля `k` закрыто без ответа оклика — `Esc`. Возвращает оклик напарника: о нём
    /// событие 32 — после закрытия окна.
    pub(crate) fn hail_esc(&mut self, me: ShipId, k: ShipId) -> Option<Hail> {
        let script = crate::scripts::script_player(self) == Some(me);
        if let Some(h) = self
            .ai
            .hails
            .iter_mut()
            .find(|h| h.to == me && h.answer.is_none())
            .filter(|h| h.from == k)
        {
            h.answer = Some(false);
            let left = (h.kind == HailKind::Partner).then(|| h.clone());
            if script {
                self.ai.last_talk_type = h.talk_type();
            }
            return left;
        }
        None
    }

    /// Ждёт ли игрок ответа на оклик (не готов к расчёту дня). Оклик, которому нечего показать (корабля уже нет — старые
    /// сохранения), не ждёт.
    pub fn hail_waiting(&self, player: PlayerId) -> bool {
        let Some(p) = self.players.get(&player) else {
            return false;
        };
        self.ai
            .hails
            .iter()
            .any(|h| h.to == p.ship && h.answer.is_none() && self.hail_view(h).is_some())
    }

    /// Оклики игрока, ждущие ответа, — окна для клиента.
    pub fn hail_views(&self, player: PlayerId) -> Vec<HailView> {
        let Some(p) = self.players.get(&player) else {
            return Vec::new();
        };
        self.ai
            .hails
            .iter()
            .filter(|h| h.to == p.ship && h.answer.is_none())
            .filter_map(|h| self.hail_view(h))
            .collect()
    }

    /// Ответ игрока на самый ранний ждущий оклик: номер ответа окна.
    pub(crate) fn hail_answer(
        &mut self,
        player: PlayerId,
        answer: u8,
    ) -> Result<(), crate::Reject> {
        let ship = self
            .players
            .get(&player)
            .ok_or(crate::Reject::NoPlayer)?
            .ship;
        let i = self
            .ai
            .hails
            .iter()
            .position(|h| h.to == ship && h.answer.is_none() && self.hail_view(h).is_some())
            .ok_or(crate::Reject::NoTalk)?;
        let view = self
            .hail_view(&self.ai.hails[i])
            .ok_or(crate::Reject::NoTalk)?;
        // Отказ остаётся отказом и после пополнения общей казны или трюма.
        let yes = if answer == 2 && matches!(view.kind, HailKind::Money | HailKind::Goods) {
            false
        } else {
            view.answers
                .iter()
                .enumerate()
                .find(|(n, a)| a.id(view.kind, *n) == answer)
                .ok_or(crate::Reject::NoAnswer)?
                .1
                .yes
        };
        self.ai.hails[i].answer = Some(yes);
        if crate::scripts::script_player(self) == Some(ship) {
            self.ai.last_talk_type = self.ai.hails[i].talk_type();
        }
        // Ответ закрывает окно: собеседник сброшен, 25 — до события 32. Код события
        // мог тронуть очередь окликов — дальше по самому оклику.
        let h = self.ai.hails[i].clone();
        if self.hail_talk == Some(ship) {
            self.hail_talk = None;
            self.talk_partner = 0;
            if let Some(p) = self.players.get_mut(&player) {
                p.ship_talk = None;
            }
            self.intercom_spend(ship, h.from);
        }
        self.hail_form_close(ship, h.from);
        // Уход напарника исполнен до окна — событие 32 сразу за закрытием; у согласия — после исполнения.
        if h.kind == HailKind::Partner {
            self.hail_told(&h);
        }
        // Согласие (вымогательство деньгами или грузом, перемирие, совместная атака) прерывает продолженный перелёт: ответ приходит посреди расчёта суток — эти сутки идут сами, без нажатия, после них игра ждёт игрока (сейв следующих суток подготовлен,
        // `s28b`) — как конец хода без продолжения; дальше следование за целью — по нажатию. Если игра и так ждала игрока,
        // «да» перелёта не прерывает: после конца хода погоня за целью идёт сама.
        if yes && h.kind != HailKind::Partner {
            let flying = self.players.get(&player).is_some_and(|p| p.auto);
            if flying && let Some(p) = self.players.get_mut(&player) {
                p.auto = false;
                p.one_day = true;
                p.one_day_ready = false;
                p.ready = true;
            }
        }
        if h.kind == HailKind::Truce
            && h.target != 0
            && let Some(i) = self.ai.hails.iter().position(|x| *x == h)
        {
            let h = self.ai.hails.remove(i);
            self.truce_offer(h);
        }
        Ok(())
    }

    /// Строка оклика `key` по ветке говорящего `k` и вариант `Si[0, n−1]((день + зерно говорящего) div 10)`. Реплики игрока — по ветке собеседника.
    fn hail_line(&self, k: &Ship, key: &str) -> String {
        self.talk_line(k, key)
    }

    /// Окно оклика `h`: текст с подстановками и ответы по положению.
    pub(crate) fn hail_view(&self, h: &Hail) -> Option<HailView> {
        let a = self.ships.get(&h.from)?;
        let me = self.ships.get(&h.to)?;
        let v = View::new(self);
        let line = |k: &str| self.hail_line(a, k);
        // Ветка собеседника сохраняется, но вариант ответа выбирается зерном игрока.
        let ans = |k: &str, yes: bool| HailAnswer {
            text: self.player_says(me, a, k),
            yes,
        };
        let (text, answers) = match h.kind {
            HailKind::Help => {
                let t = self.ships.get(&h.target)?;
                let send = format!("Talk.Attack.{}Send", sender_kind(a));
                let to_me = crate::ai::relation::relation(&v, t, me);
                // Главная карьера игрока, а не положение; у цели-транклюкатора — свои подписи.
                let pirate = crate::gov::main_career(me) == "Pirate";
                let no = if to_me >= self.rules.balance.voyage.friend
                    || (to_me >= self.rules.balance.voyage.neutral && !pirate)
                {
                    match t.ai.drone.as_ref().map(|d| d.master) {
                        None => "Talk.Attack.PlayerWeFriends",
                        Some(m) if m == me.id => "Talk.Attack.PlayerItsMyTranc",
                        Some(m) if m == a.id => "Talk.Attack.PlayerItsYourTranc",
                        Some(_) => "Talk.Attack.PlayerWeFriendsTranc",
                    }
                } else if crate::ai::power::accepts_ransom(&v, me, t) {
                    "Talk.Attack.PlayerFear"
                } else {
                    "Talk.Attack.PlayerHaveBusiness"
                };
                (
                    line(&send).replace(
                        "<Target>",
                        &crate::talk::yellow(&format!(
                            "{}{}",
                            t.name,
                            crate::talk::ship_link(me, t)
                        )),
                    ),
                    vec![ans("Talk.Attack.PlayerOk", true), ans(no, false)],
                )
            }
            HailKind::Goods | HailKind::Money => {
                let block = if h.kind == HailKind::Goods {
                    "Goods"
                } else {
                    "Money"
                };
                let can = if h.kind == HailKind::Goods {
                    me.ai.cargo.iter().any(|c| c.count > 0)
                } else {
                    me.ai.money >= h.money
                };
                let first = if can {
                    ans(&format!("Talk.{block}.PlayerOk"), true)
                } else {
                    let not = if h.kind == HailKind::Goods {
                        "NotGoods"
                    } else {
                        "NotMoney"
                    };
                    ans(&format!("Talk.{block}.Player{not}"), false)
                };
                let second = if crate::ai::extort::can_hide(&v, me, a) {
                    ans(&format!("Talk.{block}.PlayerLongDistance"), false)
                } else {
                    ans(&format!("Talk.{block}.PlayerNo"), false)
                };
                (line(&format!("Talk.{block}.Send")), vec![first, second])
            }
            HailKind::Truce => (
                line(&format!("Talk.Truce.{}Send", sender_kind(a))),
                vec![
                    ans("Talk.Truce.PlayerOk", true),
                    ans("Talk.Truce.PlayerNo", false),
                ],
            ),
            HailKind::Partner => {
                let (say, reply) = mate_leave_keys(a, h.money);
                (
                    line(&say),
                    vec![ans(&reply, false), ans("Talk.Exit", false)],
                )
            }
        };
        // Открытый оклик — тот же экран разговора, включая имена и ссылки.
        let text = self.talk_fill(
            me,
            a,
            &me.name,
            &text.replace("<Money>", &crate::talk::yellow(&h.money.to_string())),
        );
        Some(HailView {
            kind: h.kind,
            from: h.from,
            // Полное имя (вид и имя) в две строки: снимок `v5_12_day3` — «ДАЛЬНОБОЙЩИК» / «ФЕНИКС» в `TalkShip`.
            name: self.talk_name(a),
            captain: self.captain_key(a),
            kind_line: self.talk_kind(a),
            target: h.target,
            text,
            answers,
        })
    }

    /// Начало суток: ответы на оклики прошлого дня — команды суток; без ответа — `Esc` («нет»).
    pub(crate) fn resolve_hails(&mut self) {
        // Окно без ответа закрывается с началом суток — 25.
        for (me, k) in std::mem::take(&mut self.hail_forms) {
            self.talk_form_events(me, k, false);
        }
        let hails = std::mem::take(&mut self.ai.hails);
        for h in hails {
            let yes = h.answer.unwrap_or(false);
            let done = match h.kind {
                HailKind::Help => self.resolve_help(&h, yes),
                HailKind::Goods | HailKind::Money => self.resolve_extortion(&h, yes),
                HailKind::Truce => {
                    if h.target != 0 {
                        self.ransom_bubble(h.from, h.target, h.money, yes, true);
                    }
                    self.resolve_truce(&h, yes)
                }
                // Окно не закрыто до суток — `Esc`.
                HailKind::Partner => h.answer.is_none(),
            };
            if done {
                self.hail_told(&h);
            }
        }
        // Ответы — в начале суток, до решений: сутки следовавших и так впереди, повтора нет.
        self.ai.rerun.clear();
    }

    /// Просьба о помощи: «да» — совместная атака обеим сторонам; «нет» — тяга `U` просившего.
    /// Возвращает, исполнено ли согласие.
    fn resolve_help(&mut self, h: &Hail, yes: bool) -> bool {
        if !yes {
            if let Some(a) = self.ships.get_mut(&h.from) {
                let mut r = ShipRng(a.ai.rng);
                r.unit();
                a.ai.rng = r.0;
            }
            return false;
        }
        let ok = |w: &World, id: ShipId| {
            w.ships
                .get(&id)
                .is_some_and(|s| !s.hyper && s.planet.is_none() && s.docked.is_none())
        };
        let same = self
            .ships
            .get(&h.target)
            .zip(self.ships.get(&h.from))
            .is_some_and(|(t, a)| t.star == a.star);
        if !(ok(self, h.from) && ok(self, h.target) && same) {
            self.script_log
                .push(format!("оклик {}: цель помощи {} ушла", h.from, h.target));
            return false;
        }
        // Совместная атака обеим сторонам.
        self.joint_attack(h.from, h.to, h.target);
        true
    }

    /// Вымогательство: «да» — игрок выбрасывает груз или платит, вымогатель заключает с ним перемирие, а за груз
    /// ещё летит к игроку «абсолютно»; любое «нет» — ещё одна тяга `U` вымогателя, он и
    /// так следует за игроком. Возвращает, отдал ли игрок требуемое.
    fn resolve_extortion(&mut self, h: &Hail, yes: bool) -> bool {
        let (Some(a), Some(t)) = (
            self.ships.get(&h.from).cloned(),
            self.ships.get(&h.to).cloned(),
        ) else {
            return false;
        };
        let x = {
            let v = View::new(self);
            crate::ai::extort::player_answer(&v, &a, &t, h, yes)
        };
        self.apply_extortion_outside_day(&x, None);
        let Some(s) = self.ships.get_mut(&h.from) else {
            return false;
        };
        if !x.paid {
            let mut r = ShipRng(s.ai.rng);
            r.unit();
            s.ai.rng = r.0;
            return false;
        }
        s.ai.money = s.ai.money.saturating_add(x.money);
        self.make_truce(h.from, h.to);
        if x.goods
            && let Some(s) = self.ships.get_mut(&h.from)
            && s.speed > 0.0
        {
            s.ai.absolute = true;
            self.give_order(h.from, crate::ai::queue::Goal::Fly(x.pos).order());
        }
        true
    }
}

impl World {
    /// Выкуп за мир: «да» — предлагающий платит игроку сумму (сколько есть), событие
    /// `PlayerAcceptsMoneyForTruce` (сумма, вид, звезда, id, владелец; имя и особый ключ вида), перемирие игрока с
    /// предлагающим, враг игрока снимается; «нет» — ничего. С пиратской лицензией — 90 % на руки, 10 % в счёт лицензии; игроку-пирату — пиратские очки. Возвращает, исполнено ли согласие.
    fn resolve_truce(&mut self, h: &Hail, yes: bool) -> bool {
        if !yes {
            return false;
        }
        let day = self.day as i32;
        let Some(r) = self.ships.get_mut(&h.from) else {
            return false;
        };
        let paid = h.money.min(r.ai.money);
        let event = crate::aidata::GalaxyEvent {
            kind: "PlayerAcceptsMoneyForTruce".into(),
            day,
            data: vec![
                paid.min(i32::MAX as u32) as i32,
                r.ship_type,
                r.star as i32,
                r.id as i32,
                r.owner,
            ],
            texts: vec![r.name.clone(), r.ai.type_key.clone()],
        };
        r.ai.money -= paid;
        if r.ai.enemy == h.to {
            r.ai.enemy = 0;
        }
        let label = r.look.label;
        let paid = self.ransom_income(h.to, h.from, paid, false);
        if let Some(me) = self.ships.get_mut(&h.to) {
            me.ai.money = me.ai.money.saturating_add(paid);
            me.ai.truce = h.from;
            if me.ai.enemy == h.from {
                me.ai.enemy = 0;
            }
            // Игроку-пирату — пиратские очки: от рейнджера +2, от транспорта +1, от пирата 0.
            if me.owner == 7 {
                let pts = match label {
                    crate::ai::view::LABEL_RANGER => 2,
                    crate::ai::view::LABEL_TRANSPORT => 1,
                    _ => 0,
                };
                self.rules.balance.rank.add_pirate_points(me, pts);
            }
        }
        self.ai.events.push(event);
        // Перемирие: ставит согласившийся —
        // игрок, взявший деньги, — с предлагающим; враги и цели друг на друга сняты, отношения поправлены.
        if h.target == 0 {
            self.make_truce(h.to, h.from);
        } else {
            // У напарника остаются враг и погоня.
            self.truce_pair(h.to, h.from);
        }
        true
    }

    /// Выкуп за мир врагу-NPC: пузырь «оклик — ответ» игрокам, кто видит;
    /// согласие — сделка «мира» врага с предлагающим ([`World::truce_deal`]: добавки вида, сумма врагу — у
    /// предлагающего она уже снята в его решении, перемирие врага с ним); у предлагающего враг снят. Сутки заново
    /// следовавших — в конце решений звезды (очередь `ai.rerun`).
    pub(crate) fn ransom_npc(&mut self, from: ShipId, to: ShipId, money: u32, yes: bool) {
        self.ransom_bubble(from, to, money, yes, false);
        if !yes {
            return;
        }
        // У NPC-предлагающего поле «перемирие» не ставится.
        if let Some(r) = self.ships.get_mut(&from)
            && r.ai.enemy == to
        {
            r.ai.enemy = 0;
        }
        self.truce_deal(from, to, money, false, false);
    }

    pub(crate) fn mate_leave_ether(&mut self, k: ShipId, l: ShipId, reason: u32) {
        let (Some(a), Some(b)) = (self.ships.get(&k), self.ships.get(&l)) else {
            return;
        };
        if a.ai.no_talk || b.ai.no_talk {
            return;
        }
        let v = View::new(self);
        let seen = |p: &Ship| {
            let r2 = v.radar_range(p).powi(2);
            let d2 = |s: &Ship| (s.x - p.x).powi(2) + (s.y - p.y).powi(2);
            p.star == a.star && v.in_space(p) && (d2(a) <= r2 || d2(b) <= r2)
        };
        let viewers: Vec<ShipId> = self
            .players
            .values()
            .filter_map(|p| self.ships.get(&p.ship))
            .filter(|p| (p.id != l || self.on_autopilot(l)) && seen(p))
            .map(|p| p.id)
            .collect();
        if viewers.is_empty() {
            return;
        }
        let reason = match reason {
            crate::ship_deal::LEAVE_END_LOW => crate::ship_deal::LEAVE_END,
            r => r,
        };
        let (say, reply) = mate_leave_keys(a, reason);
        let line = |key: &str| self.fill_greeting(b, a, &b.name, &self.hail_line(a, key), true);
        let text = format!(
            "{}\n- {}\n- {}",
            self.ether_title(k, l),
            line(&say),
            line(&reply)
        );
        let day = self.day as i32;
        for sid in viewers {
            self.upsert_message(sid, "", 1, day, text.clone());
        }
    }

    /// Эфир «бросаю груз»: корабль `k` сбросил товар, убегая от `e`. Игрокам в той же звезде в обычном
    /// космосе, если `k` или `e` в дальности их радара, — сообщение вида 1 с целями `k` и `e`: «полное имя:» и реплика.
    /// Маскировка `e`, которую `k` не раскусил, — молчит.
    pub(crate) fn fear_ether(&mut self, k: ShipId, e: ShipId) {
        let (Some(a), Some(b)) = (self.ships.get(&k), self.ships.get(&e)) else {
            return;
        };
        if a.ai.no_talk
            || b.ai.no_talk
            || (self.is_player_ship(b) && crate::cloak::on_ordinary(self, b, a))
        {
            return;
        }
        let v = View::new(self);
        let viewers: Vec<ShipId> = (self.players.values())
            .filter_map(|p| self.ships.get(&p.ship))
            .filter(|p| {
                let r2 = v.radar_range(p).powi(2);
                let d2 = |s: &Ship| (s.x - p.x).powi(2) + (s.y - p.y).powi(2);
                p.star == a.star && v.in_space(p) && (d2(a) <= r2 || d2(b) <= r2)
            })
            .map(|p| p.id)
            .collect();
        if viewers.is_empty() {
            return;
        }
        let y = crate::talk::yellow;
        let full = self.full_ship_name(k);
        let home = (self.planets.get(&a.ai.home)).map_or_else(String::new, |p| y(&p.name));
        let line = (self.hail_line(a, "Talk.DropGoodsInFear.Drop"))
            .replace("<FullShipBad>", &y(&self.full_ship_name(e)))
            .replace("<ShipBad>", &y(&b.name))
            .replace("<Star>", &y(&self.star_name(a.star)))
            .replace("<HomePlanet>", &home)
            .replace("<FullShip>", &y(&full))
            .replace("<Ship>", &y(&a.name));
        let text = format!("{}:\n- {line}", y(&full));
        let day = self.day as i32;
        for sid in viewers {
            if let Some(i) = self.upsert_message(sid, "", 1, day, text.clone()) {
                self.message_targets(sid, i, [k, e, 0], [0; 3], 0);
            }
        }
    }

    pub(crate) fn chat_ether(&mut self, c: &Chat) {
        let (Some(a), Some(b)) = (self.ships.get(&c.from), self.ships.get(&c.to)) else {
            return;
        };
        if a.ai.no_talk || b.ai.no_talk {
            return;
        }
        let v = View::new(self);
        let viewers: Vec<ShipId> = (self.players.values())
            .filter_map(|p| self.ships.get(&p.ship))
            .filter(|p| {
                let r2 = v.radar_range(p).powi(2);
                let d2 = |s: &Ship| (s.x - p.x).powi(2) + (s.y - p.y).powi(2);
                p.star == a.star && v.in_space(p) && (d2(a) <= r2 || d2(b) <= r2)
            })
            .map(|p| p.id)
            .collect();
        if viewers.is_empty() {
            return;
        }
        let y = crate::talk::yellow;
        let name = |id: ShipId| self.ships.get(&id).map_or("", |s| s.name.as_str());
        let fill = |text: String, target: &str| {
            text.replace("<Money>", &y(&c.money.to_string()))
                .replace("<Month>", &y(&c.months.to_string()))
                .replace("<Target>", &y(target))
        };
        let ask = fill(self.hail_line(a, &c.ask), &self.full_ship_name(c.target));
        let reply = fill(self.hail_line(b, &c.reply), name(c.target))
            .replace("<Ranger>", &y(&a.name))
            .replace("<Partner>", &y(name(b.ai.partner)));
        let text = format!(
            "{}\n- {}\n- {}",
            self.ether_title(c.from, c.to),
            self.fill_greeting(b, a, &b.name, &ask, true),
            self.fill_greeting(a, b, &a.name, &reply, true)
        );
        let day = self.day as i32;
        for sid in viewers {
            if let Some(i) = self.upsert_message(sid, "", 1, day, text.clone()) {
                self.message_targets(sid, i, [c.from, c.to, c.target], [0; 3], 0);
            }
        }
    }

    pub(crate) fn ether_title(&self, a: ShipId, b: ShipId) -> String {
        let y = |id: ShipId| crate::talk::yellow(&self.full_ship_name(id));
        format!("{}{}{}", y(a), self.lines("Talk.To"), y(b))
    }

    fn ransom_bubble(&mut self, from: ShipId, to: ShipId, money: u32, yes: bool, parent: bool) {
        let (Some(a), Some(b)) = (self.ships.get(&from), self.ships.get(&to)) else {
            return;
        };
        if a.ai.no_talk || b.ai.no_talk {
            return;
        }
        let v = View::new(self);
        let seen = |p: &Ship| {
            let r2 = v.radar_range(p).powi(2);
            let d2 = |s: &Ship| (s.x - p.x).powi(2) + (s.y - p.y).powi(2);
            p.star == a.star && v.in_space(p) && (d2(a) <= r2 || d2(b) <= r2)
        };
        let viewers: Vec<ShipId> = self
            .players
            .values()
            .filter_map(|p| self.ships.get(&p.ship))
            .filter(|p| p.id != to && seen(p))
            .map(|p| p.id)
            .collect();
        if viewers.is_empty() {
            return;
        }
        let y = crate::talk::yellow;
        let offer = self
            .hail_line(a, &format!("Talk.Truce.{}Send", sender_kind(a)))
            .replace("<Money>", &y(&money.to_string()));
        let answer = self.hail_line(
            b,
            if parent {
                "Talk.Pirate.TalkWithParent"
            } else if yes {
                "Talk.Truce.PlayerOk"
            } else {
                "Talk.Truce.PlayerNo"
            },
        );
        let offer = self.fill_greeting(b, a, &b.name, &offer, true);
        let answer = self.fill_greeting(a, b, &a.name, &answer, true);
        let text = format!("{}\n- {offer}\n- {answer}", self.ether_title(from, to));
        let day = self.day as i32;
        for sid in viewers {
            self.upsert_message(sid, "", 1, day, text.clone());
        }
    }
}

pub(crate) fn mate_leave_keys(a: &Ship, reason: u32) -> (String, String) {
    use crate::ship_deal::{LEAVE_BREAK, LEAVE_END_LOW, LEAVE_RATING, LEAVE_RIOT};
    let pirate = a.look.label == crate::ai::view::LABEL_PIRATE;
    let b = crate::ship_deal::mate_block(a);
    let (say, reply) = match reason {
        LEAVE_BREAK if pirate => ("MateBreakRelation", "AnswerLiderBreak"),
        LEAVE_RATING => ("MateBreakRating", "AnswerLiderBreak"),
        LEAVE_BREAK => ("MateBreak", "AnswerLiderBreak"),
        LEAVE_RIOT => ("MateRiot", "AnswerLiderRiot"),
        LEAVE_END_LOW => ("MateTheEndLowLeadership", "AnswerLiderTheEndLowLeadership"),
        _ => ("MateTheEnd", "AnswerLiderTheEnd"),
    };
    (format!("Talk.{b}.{say}"), format!("Talk.{b}.{reply}"))
}

/// Вид отправителя в ключе `Talk.<тема>.<вид>Send`.
pub(crate) fn sender_kind(s: &Ship) -> &'static str {
    use crate::ai::view::*;
    match s.look.label {
        LABEL_PIRATE => "Pirate",
        LABEL_RANGER => "Ranger",
        LABEL_MILITARY => "Warrior",
        LABEL_TRANSPORT => ["Transport", "Liner", "Diplomat"][usize::from(s.ai.sub_kind.min(2))],
        _ => "Ranger",
    }
}
