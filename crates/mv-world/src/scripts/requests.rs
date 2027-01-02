//! Заявки скриптов: ролик `StartVideo`, текстовый квест
//! `StartTextQuest`; и «разговор после хода» игрока `GotoGov`.
//!
//! Разбор заявки: заявка снимается с очереди, переменная статуса скрипта := итог, **сразу** исполняется код суток этого
//! скрипта; код статус не поменял — статус := 0.
//!
//! Выдача в партии:
//! - поставленная за сутки разбирается в их конце. Поставленная вне суток, командой игрока, ждёт ([`World::requests_wait`]),
//!   пока владелец не откроет экран системы, планеты или станции ([`Command::Form`]), конца суток или
//!   `ScriptActionsRun()`; ролик из разговора на станции — сразу (`StartVideo` сам открывает экран заново). Пока заявка
//!   ждёт, на планете и у станции «конец хода», ремонт, заправка и взлёт не принимаются. Решение движка: такое нажатие
//!   само будит заявку — заявка игрока, который домашнего экрана не открывает, не держит партию;
//! - ролик: заявка ждёт клиента игрока скриптов, если он — игрок партии (человек), жив и
//!   пристыкован к станции; итог даёт команда
//!   [`Command::VideoDone`] (2 — показан, 3 — нет), игрок ушёл из сети — 3 (это решает сервер). Иначе — итог 3 сразу.
//! - «конец хода» `ForceNextDay` — последним, голосом игрока за конец хода;
//! - порядок: текстовый квест скрипта, чья заявка только что разобрана, затем аркада, квест, ПБ, ролик, взлёт. Готовность к концу хода сервер проверяет последней. Внутри
//!   вида — по номеру игрока, затем в порядке поступления.

use super::{Host, script_player};
use crate::act_screens as form;
use crate::model::*;
use crate::{Command, Reject};
use mv_script::Value;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

type Res = Result<Value, String>;

/// Заявка скрипта: номер скрипта и его файл (номер мог сдвинуться до разбора).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Request {
    TakeOff(ShipId),
    /// Ролик `StartVideo(ролик, музыка)` — итог в `GVideoStatus`.
    Video {
        owner: Option<ShipId>,
        script: usize,
        file: String,
        video: String,
        music: String,
    },
    /// Текстовый квест `StartTextQuest(имя[, победа[, поражение]])` — итог в `GQuestStatus`.
    TextQuest {
        owner: Option<ShipId>,
        script: usize,
        file: String,
        name: String,
        win: String,
        loss: String,
    },
}

impl Request {
    pub(crate) fn owner(&self) -> Option<ShipId> {
        match self {
            Self::TakeOff(sid) => Some(*sid),
            Self::Video { owner, .. } | Self::TextQuest { owner, .. } => *owner,
        }
    }
}

impl Host<'_> {
    /// Функции заявок; `None` — не отсюда.
    pub(super) fn api_requests(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "StartVideo" => self.start_video(a),
            "StartTextQuest" => self.start_text_quest(a),
            "Dialog" => self.dialog_call(a),
            // «Разбудить» выдачу заявок сейчас: после кода они не ждут открытия экрана.
            "ScriptActionsRun" => self.script_actions_run(),
            // Собеседник и вид разговора: у игрока скриптов.
            "GetTalkShip" => Ok(Value::Dword(
                self.talk_ship().map_or(0, |k| super::REF_SHIP | k),
            )),
            "TalkByAI" => Ok(Value::Int(i32::from(
                self.hail_open().is_some()
                    || (self.own_talk())
                        .map_or(self.w.script_flow.planet_talk, |t| t.planet.is_some()),
            ))),
            "GetTalkType" => Ok(Value::Int(
                self.hail_open()
                    .map_or(self.w.ai.last_talk_type, |h| h.talk_type()),
            )),
            "GotoGov" => {
                let Some(s) = script_player(self.w).and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = s.ai.goto_gov;
                if let Some(v) = a.first() {
                    s.ai.goto_gov = v.as_i64().clamp(0, 255) as u8;
                }
                Ok(Value::Int(i32::from(old)))
            }
            _ => return None,
        })
    }

    /// Оклик ИИ, открытый у игрока скриптов (ждёт ответа). В событии 32 окно уже закрыто: следующий оклик очереди — ещё
    /// не разговор.
    fn hail_open(&self) -> Option<&crate::hail::Hail> {
        let told = super::events::ON_SHIP_TALKED_WITH_PLAYER;
        if self.w.act_stack.iter().any(|f| f.ev == told) {
            return None;
        }
        let me = script_player(self.w)?;
        self.w
            .ai
            .hails
            .iter()
            .find(|h| h.to == me && h.answer.is_none())
    }

    /// Открытый разговор самого игрока скриптов.
    fn own_talk(&self) -> Option<&crate::ship_talk::ShipTalk> {
        let me = script_player(self.w)?;
        (self.w.players.values().find(|p| p.ship == me))?
            .ship_talk
            .as_ref()
    }

    /// Собеседник игрока скриптов: его открытый разговор с кораблём, пока окно собирается или закрывается — общее поле
    /// мира, иначе окликнувший; нет — `None`. Общее поле помнит того, с кем заговорили последним, — разговор другого
    /// игрока не считается.
    fn talk_ship(&self) -> Option<ShipId> {
        script_player(self.w)?;
        if let Some(t) = self.own_talk() {
            return Some(t.ship).filter(|k| self.w.ships.contains_key(k));
        }
        let last = self.w.talk_partner;
        let foreign =
            (self.w.players.values()).any(|p| p.ship_talk.as_ref().is_some_and(|t| t.ship == last));
        [
            Some(last).filter(|&k| k != 0 && !foreign),
            self.hail_open().map(|h| h.from),
        ]
        .into_iter()
        .flatten()
        .find(|k| self.w.ships.contains_key(k))
    }

    /// `StartVideo([ролик, музыка])`: без аргументов — длина очереди роликов; с двумя — заявка,
    /// `GVideoStatus` := 1; один — исключение.
    fn start_video(&mut self, a: &[Value]) -> Res {
        match a.len() {
            0 => Ok(Value::Int(
                self.w
                    .script_requests
                    .iter()
                    .filter(|r| matches!(r, Request::Video { .. }))
                    .count() as i32,
            )),
            1 => Err("Error.Script StartVideo: нужно 0 или 2 аргумента".into()),
            _ => {
                let text = |v: &Value| match v {
                    Value::Str(s) => s.clone(),
                    v => v.as_i64().to_string(),
                };
                if let Some(p) = self.w.item_user.and_then(|p| self.w.players.get(&p)) {
                    self.w.script_ui.push((
                        p.ship,
                        crate::modal::ScriptUi::ShipFilm {
                            file: text(&a[0]),
                            music: text(&a[1]),
                        },
                    ));
                    return Ok(Value::Empty);
                }
                let file = self
                    .w
                    .ai
                    .scripts
                    .scripts
                    .get(self.script)
                    .map(|r| r.file.clone())
                    .unwrap_or_default();
                self.w.script_requests.push(Request::Video {
                    owner: script_player(self.w),
                    script: self.script,
                    file,
                    video: text(&a[0]),
                    music: text(&a[1]),
                });
                self.w.set_script_status(self.script, "GVideoStatus", 1);
                Ok(Value::Empty)
            }
        }
    }
}

impl Host<'_> {
    /// `StartTextQuest([имя[, текст победы[, текст поражения]]])`: без аргументов — длина очереди квестов;
    /// иначе — заявка, `GQuestStatus` := 1, итог 1.
    fn start_text_quest(&mut self, a: &[Value]) -> Res {
        let text = |i: usize| match a.get(i) {
            Some(Value::Str(s)) => s.clone(),
            Some(v) => v.as_i64().to_string(),
            None => String::new(),
        };
        if a.is_empty() {
            return Ok(Value::Int(
                self.w
                    .script_requests
                    .iter()
                    .filter(|r| matches!(r, Request::TextQuest { .. }))
                    .count() as i32,
            ));
        }
        let file = self
            .w
            .ai
            .scripts
            .scripts
            .get(self.script)
            .map(|r| r.file.clone())
            .unwrap_or_default();
        self.w.script_requests.push(Request::TextQuest {
            owner: script_player(self.w),
            script: self.script,
            file,
            name: text(0),
            win: text(1),
            loss: text(2),
        });
        self.w.set_script_status(self.script, "GQuestStatus", 1);
        Ok(Value::Int(1))
    }
}

/// Ролик, который ждёт клиента игрока: игрок, заявка — скрипт и его файл, ролик и музыка как в
/// `StartVideo`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoWait {
    /// Номер заявки ([`World::video_count`]): тот же ролик подряд — другая заявка.
    #[serde(default)]
    pub n: u32,
    pub player: PlayerId,
    pub(crate) script: usize,
    pub(crate) file: String,
    pub video: String,
    pub music: String,
}

/// Какой бой выдавать серверу. Саму заявку сервер снимает перед отправкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextBattle {
    Arcade,
    Order,
    Robot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Queue {
    Arcade,
    Order,
    Robot,
    Screen,
}

impl World {
    /// Индексы скриптов в заявках следуют за сжатием списка в конце хода.
    /// Если хозяин снят, экран открывается без обратного вызова.
    pub(super) fn request_script_removed(&mut self, i: usize) {
        let shift = |s: &mut usize| {
            if *s == i {
                *s = usize::MAX;
            } else if *s > i && *s != usize::MAX {
                *s -= 1;
            }
        };
        for r in &mut self.script_requests {
            if let Request::Video { script, .. } | Request::TextQuest { script, .. } = r {
                shift(script);
            }
        }
        self.removed_scripts.push(i);
        let now = self.removed_scripts.len();
        for r in self.robot_calls.iter_mut().chain(&mut self.robot_held) {
            if let crate::robots::RobotEntry::Script { script, mark, .. } = &mut r.entry {
                shift(script);
                *mark = now;
            }
        }
        for o in &mut self.ai.ab.orders {
            shift(&mut o.script);
        }
        if let Some((script, _)) = &mut self.ai.ab.building {
            shift(script);
        }
        // Идущий и отложенный квесты скриптов: параметры и итог — своему скрипту.
        for q in
            (self.tq_run.iter_mut().chain(&mut self.tq_parked)).filter_map(|r| r.script.as_mut())
        {
            shift(&mut q.script);
        }
        if let Some(v) = &mut self.video_wait {
            shift(&mut v.script);
        }
        // Ждущие `Dialog`: реплика удалённого скрипта не откроется, `Dialog(корабль)` от него не зависит.
        self.script_dialogs.retain_mut(|c| {
            shift(&mut c.script);
            c.script != usize::MAX || c.reply.is_none()
        });
        self.held_dialogs.retain_mut(|h| {
            shift(&mut h.call.script);
            h.call.script != usize::MAX
        });
        // Открытые разговоры: ответ скрипта, которого уже нет, ни к чему не ведёт, остальные номера сдвигаются.
        for p in self.players.values_mut() {
            use crate::{ship_talk::ShipAct, talk::Act, talk::third::Inject};
            if let Some((script, _, _)) = &mut p.gov_said {
                shift(script);
                if *script == usize::MAX {
                    p.gov_said = None;
                }
            }
            let inject = |i: &mut Inject| {
                shift(&mut i.script);
                if let Some((caller, _)) = &mut i.code {
                    shift(caller);
                }
            };
            for l in p.station.iter_mut().flat_map(|t| &mut t.answers) {
                match &mut l.act {
                    Act::Script { script, .. } | Act::Reply { script, .. } => shift(script),
                    Act::Inject(i) => inject(i),
                    _ => {}
                }
            }
            for l in p.ship_talk.iter_mut().flat_map(|t| &mut t.answers) {
                match &mut l.act {
                    ShipAct::Script { script, .. } => shift(script),
                    ShipAct::Inject(i) => inject(i),
                    _ => {}
                }
            }
        }
        // Последний вызванный диалог скрипта — по его номеру.
        self.last_dialog = std::mem::take(&mut self.last_dialog)
            .into_iter()
            .filter(|&(s, _)| s != i)
            .map(|(s, d)| (if s > i { s - 1 } else { s }, d))
            .collect();
        if let Some(prev) = &mut self.last_request {
            shift(prev);
            if *prev == usize::MAX {
                self.last_request = None;
            }
        }
    }

    /// Нынешний номер скрипта, который был `script`, когда удалено было `mark`; его уже нет — `usize::MAX`.
    pub(crate) fn live_script(&self, script: usize, mark: usize) -> usize {
        let gone = &self.removed_scripts;
        // Мир из файла счёта не помнит: записанные заявки с тех пор уже подвинуты.
        gone[mark.min(gone.len())..]
            .iter()
            .fold(script, |s, &i| match s {
                usize::MAX => s,
                _ if s == i => usize::MAX,
                _ if s > i => s - 1,
                _ => s,
            })
    }

    /// Квест скрипта ждёт, пока его игрок в тюремном квесте: у севшего свой квест. Остальные заявки
    /// партии он не держит.
    fn quest_waits_prison(&self, owner: Option<ShipId>) -> bool {
        !self.prison_runs.is_empty()
            && owner
                .filter(|sid| self.ships.contains_key(sid))
                .or_else(|| script_player(self))
                .and_then(|sid| self.players.iter().find(|(_, p)| p.ship == sid))
                .is_some_and(|(&p, _)| self.in_prison_quest(p))
    }

    fn next_request(&self) -> Option<(Queue, usize)> {
        let mut best = None;
        let mut add =
            |queue: Queue, i: usize, kind: u8, script: Option<usize>, owner: Option<ShipId>| {
                let player = owner
                    .and_then(|s| {
                        self.players
                            .iter()
                            .find(|(_, p)| p.ship == s)
                            .map(|(&id, _)| id)
                    })
                    .unwrap_or(PlayerId::MAX);
                // Заявка, поставленная вне суток, ждёт открытия экрана владельца; бой гипера и дыры — нет.
                if (script.is_some() || kind == 4)
                    && owner.is_some_and(|o| self.requests_wait.contains(&o))
                {
                    return;
                }
                // Вперёд проходит только текстовый квест скрипта разобранной заявки.
                let next = kind == 1
                    && script.is_some_and(|s| s != usize::MAX)
                    && script == self.last_request;
                let priority = if next { 0 } else { 1 + kind };
                let key = (priority, player);
                if best.is_none_or(|(current, _)| key < current) {
                    best = Some((key, (queue, i)));
                }
            };
        for (i, c) in self.arcade_calls.iter().enumerate() {
            add(Queue::Arcade, i, 0, c.script, Some(c.owner));
        }
        for (i, o) in self.ai.ab.orders.iter().enumerate() {
            if let Some(sid) = o.owner.or_else(|| script_player(self))
                && !self.orders_late.contains(&sid)
            {
                add(Queue::Order, i, 0, Some(o.script), Some(sid));
            }
        }
        for (i, c) in self.robot_calls.iter().enumerate() {
            let s = match &c.entry {
                crate::robots::RobotEntry::Script { script, .. } => Some(*script),
                _ => None,
            };
            add(Queue::Robot, i, 2, s, Some(c.owner));
        }
        for (i, r) in self.script_requests.iter().enumerate() {
            let (kind, script, owner) = match r {
                Request::Video { script, owner, .. } => (3, Some(*script), *owner),
                Request::TextQuest { owner, .. } if self.quest_waits_prison(*owner) => continue,
                Request::TextQuest { script, owner, .. } => (1, Some(*script), *owner),
                Request::TakeOff(sid) => (4, None, Some(*sid)),
            };
            add(
                Queue::Screen,
                i,
                kind,
                script.filter(|&s| s != usize::MAX),
                owner,
            );
        }
        best.map(|(_, v)| v)
    }
}

impl World {
    /// Владельцы заявок скриптов в очередях и сколько у каждого.
    pub(crate) fn request_owners(&self) -> BTreeMap<ShipId, usize> {
        let mut n = BTreeMap::new();
        let host = script_player(self);
        let orders = self.ai.ab.orders.iter().map(|o| o.owner);
        let robots = (self.robot_calls.iter())
            .filter(|c| matches!(c.entry, crate::robots::RobotEntry::Script { .. }))
            .map(|c| Some(c.owner));
        let rest = self.script_requests.iter().map(Request::owner);
        // «Конец хода» ждёт так же.
        let days = self.script_flow.force_day.iter().map(|&o| Some(o));
        for o in (orders.chain(robots).chain(rest).chain(days)).filter_map(|o| o.or(host)) {
            *n.entry(o).or_insert(0) += 1;
        }
        n
    }

    /// Ждёт ли у игрока корабля `sid` хоть одна заявка скрипта.
    pub(crate) fn script_waits(&self, sid: ShipId) -> bool {
        self.request_owners().contains_key(&sid)
    }

    /// Снять все ждущие заявки скриптов игрока корабля `sid` и собранные, но не заказанные корабли аркады.
    pub(crate) fn drop_script_requests(&mut self, sid: ShipId) {
        let host = script_player(self);
        let mine = |o: Option<ShipId>| o.or(host) == Some(sid);
        self.script_requests.retain(|r| !mine(r.owner()));
        self.ai.ab.orders.retain(|o| !mine(o.owner));
        if host == Some(sid) {
            self.ai.ab.building = None;
        }
        self.robot_calls.retain(|c| {
            c.owner != sid || !matches!(c.entry, crate::robots::RobotEntry::Script { .. })
        });
        self.script_flow.force_day.remove(&sid);
        self.requests_wait.remove(&sid);
    }

    /// Выдать заявки «конец хода» — последними, когда прочих нет: голос игрока за конец хода.
    /// Враждебная планета и планета, где игрока ждёт церемония освобождения, заявку не выдают — их экран сразу уходит в
    /// правительство, и она ждёт дальше; в режиме мостика и перед назначенным перелётом — теряется. Бежавший из
    /// тюрьмы экрана места уже не откроет: заявку выдаст карта системы после суток взлёта.
    /// Прочий приказ «взлёт» (`OrderTakeOff`) выдаче не мешает: корабль взлетает в сутки самой заявки.
    fn issue_force_days(&mut self) {
        let ceremony = |sid: &ShipId| {
            (self.ships.get(sid))
                .is_some_and(|s| s.ai.ceremony.0 != 0 && s.landed_on() == Some(s.ai.ceremony.0))
        };
        let ready: Vec<ShipId> = (self.script_flow.force_day.iter().copied())
            .filter(|sid| !self.requests_wait.contains(sid))
            .filter(|sid| !self.prison_locked(*sid) && !ceremony(sid) && !self.escaping(*sid))
            .collect();
        for sid in ready {
            self.script_flow.force_day.remove(&sid);
            if self.bridge_mode(sid) > 0 || self.waits_shuffle(sid) {
                continue;
            }
            if let Some(p) = self.players.values_mut().find(|p| p.ship == sid) {
                p.ready = true;
            }
        }
    }

    /// Игрок бежал из тюрьмы, а сутки взлёта ещё не прошли.
    fn escaping(&self, sid: ShipId) -> bool {
        (self.ships.get(&sid))
            .is_some_and(|s| s.planet.is_some() && s.order.kind == OrderKind::TakeOff)
            && (self.players.values()).any(|p| p.ship == sid && p.escape_day == Some(self.day))
    }

    /// Начало команды: заявки до неё ([`World::requests_after`]).
    pub(crate) fn requests_before(&mut self) -> BTreeMap<ShipId, usize> {
        self.requests_wake = false;
        self.request_owners()
    }

    /// Конец команды игрока `player`: поставленные ею заявки скриптов ждут открытия
    /// экрана их владельца; открыл он домашний экран — ждать нечего.
    pub(crate) fn requests_after(
        &mut self,
        player: PlayerId,
        cmd: &Command,
        before: &BTreeMap<ShipId, usize>,
    ) {
        let Some(sid) = self.players.get(&player).map(|p| p.ship) else {
            return;
        };
        let space =
            (self.ships.get(&sid)).is_some_and(|s| s.planet.is_none() && s.docked.is_none());
        let wake = std::mem::take(&mut self.requests_wake)
            || match *cmd {
                Command::Form { form, open: true } => matches!(
                    form,
                    form::FORM_SYSTEM
                        | form::FORM_PLANET
                        | form::FORM_DEAD_PLANET
                        | form::FORM_RUINS_TALK
                ),
                // Возврат к карте системы с экрана корабля, карты галактики, журнала.
                Command::Form { form, open: false } => space && form != form::FORM_SYSTEM,
                Command::ShipForm { mode, .. } => space && mode == form::SHIP_FORM_CLOSE,
                Command::TalkOpen => true,
                // После ролика и квеста заявки открывается экран возврата и выдаёт следующую. Из тюрьмы возврат — в
                // правительство, оно заявок не выдаёт.
                Command::VideoDone { .. } => true,
                Command::QuestVote { .. } => !self.in_prison_quest(player),
                _ => false,
            };
        if wake {
            self.requests_wait.remove(&sid);
            return;
        }
        // «Конец хода» не выдан из-за «войны» или церемонии: вход в правительство снимает церемонию, арест — «войну», но
        // заявок правительство не выдаёт — она ждёт возврата на экран планеты.
        if matches!(cmd, Command::GovOpen)
            && self.script_flow.force_day.contains(&sid)
            && (self.ships.get(&sid)).is_some_and(|s| s.landed_on().is_some())
        {
            self.requests_wait.insert(sid);
        }
        for (o, n) in self.request_owners() {
            if n <= before.get(&o).copied().unwrap_or(0) {
                continue;
            }
            // `StartVideo` закрывает и открывает заново текущий главный экран: в разговоре на станции — выдача сразу.
            let talking = (self.players.values())
                .any(|p| p.ship == o && p.station.as_ref().is_some_and(|t| t.planet.is_none()));
            let video = (self.script_requests.iter())
                .any(|r| matches!(r, Request::Video { owner, .. } if owner.is_none_or(|x| x == o)));
            if !(talking && video) {
                self.requests_wait.insert(o);
            }
        }
    }

    /// Пока заявка игрока ждёт, на планете и у станции «конец хода», ремонт, заправка и взлёт заперты. Нажатие будит заявку: после команды она выдаётся. Взлёт побегом из тюрьмы уже отдан — «готов» принимается: заявку выдаст конец суток взлёта.
    pub(crate) fn requests_lock(&mut self, sid: ShipId, cmd: &Command) -> bool {
        let shut = matches!(
            cmd,
            Command::Ready(true)
                | Command::ReadyNoFlight
                | Command::TakeOff
                | Command::Refuel
                | Command::Refill { .. }
                | Command::RepairAll { .. }
                | Command::RepairHull
                | Command::RepairItem { .. }
        );
        let leaves = matches!(cmd, Command::Ready(true) | Command::ReadyNoFlight);
        shut && !(leaves && self.escaping(sid))
            && self.requests_wait.contains(&sid)
            && self.script_waits(sid)
            && (self.ships.get(&sid)).is_some_and(|s| s.planet.is_some() || s.docked.is_some())
            && {
                self.requests_wake = true;
                true
            }
    }

    /// Ждут ли разбора заявки скриптов.
    pub fn requests_pending(&self) -> bool {
        !self.script_requests.is_empty()
    }

    /// Разбор заявок скриптов по очереди (и поставленных при разборе — с пределом от зацикливания). Пока идёт
    /// текстовый квест или ролик ждёт клиента, заявки ждут.
    pub(crate) fn script_requests(&mut self) {
        self.issue_requests(false);
    }

    /// Сервер забирает одну боевую заявку. При проверке из мира оставляем её на месте.
    pub fn next_battle_request(&mut self) -> Option<NextBattle> {
        self.issue_requests(true)
    }

    /// «Конец хода» севшего в тюрьму ждёт и после квеста: сутки партии идут без него, а выход из тюрьмы — на экран
    /// правительства, который заявок не выдаёт.
    fn jailed_days_wait(&mut self) {
        for p in self.prison_runs.keys() {
            if let Some(sid) = self.players.get(p).map(|x| x.ship)
                && self.script_flow.force_day.contains(&sid)
            {
                self.requests_wait.insert(sid);
            }
        }
    }

    fn issue_requests(&mut self, server: bool) -> Option<NextBattle> {
        self.jailed_days_wait();
        for _ in 0..64 {
            if self.tq_run.is_some() || self.video_wait.is_some() {
                return None;
            }
            let Some((q, i)) = self.next_request() else {
                self.last_request = None;
                self.issue_force_days();
                return None;
            };
            if q != Queue::Screen && !server {
                return None;
            }
            self.last_request = None;
            match q {
                Queue::Arcade => {
                    self.arcade_calls[..=i].rotate_right(1);
                    return Some(NextBattle::Arcade);
                }
                Queue::Order => {
                    self.ai.ab.orders[..=i].rotate_right(1);
                    return Some(NextBattle::Order);
                }
                Queue::Robot => {
                    self.robot_calls[..=i].rotate_right(1);
                    return Some(NextBattle::Robot);
                }
                Queue::Screen => {}
            }
            // Автосейв перед квестом скрипта — с заявкой в очереди: после загрузки квест начнётся.
            if let Request::TextQuest { owner, .. } = &self.script_requests[i] {
                let owner = owner.or_else(|| script_player(self));
                let saved = owner
                    .and_then(|s| self.player_of_ship(s))
                    .is_some_and(|p| self.autosave_before(p, false));
                if !saved {
                    self.scripts_on_save();
                }
                // Код `OnSave` мог убрать заявку вместе со своим скриптом.
                if i >= self.script_requests.len() {
                    continue;
                }
            }
            let req = self.script_requests.remove(i);
            let old = self.script_speaker;
            match req {
                Request::TakeOff(sid) => {
                    if self
                        .ships
                        .get(&sid)
                        .is_some_and(|s| s.planet.is_some() || s.docked.is_some())
                    {
                        let up = self.give_order(
                            sid,
                            Order {
                                kind: OrderKind::TakeOff,
                                ..Order::none()
                            },
                        );
                        // Удавшийся взлёт снимает и «конец хода».
                        if up {
                            self.script_flow.force_day.remove(&sid);
                        }
                    }
                }
                Request::Video {
                    script,
                    file,
                    video,
                    music,
                    owner,
                } => {
                    self.script_speaker = owner.or(old);
                    if let Some(player) = self.video_viewer() {
                        self.script_log
                            .push(format!("заявка: ролик {video} — ждёт игрока {player}"));
                        self.video_count = self.video_count.wrapping_add(1);
                        self.video_wait = Some(VideoWait {
                            n: self.video_count,
                            player,
                            script,
                            file,
                            video,
                            music,
                        });
                        self.script_speaker = old;
                        return None;
                    }
                    self.script_log
                        .push(format!("заявка: ролик {video} — не показан (итог 3)"));
                    self.settle_request(script, &file, "GVideoStatus", 3);
                }
                Request::TextQuest {
                    script,
                    file,
                    name,
                    win,
                    loss,
                    owner,
                } => {
                    self.script_speaker = owner.or(old);
                    let q = crate::planet_quest::ScriptQuest {
                        script,
                        file: file.clone(),
                        win,
                        loss,
                    };
                    if !self.tq_start_script(q, &name) {
                        self.settle_request(script, &file, "GQuestStatus", 3);
                    }
                }
            }
            self.script_speaker = old;
        }
        None
    }

    /// Кому показать ролик: игрок партии, чей корабль — корабль игрока скриптов, жив и пристыкован к
    /// станции; иначе `None` (итог 3 сразу).
    fn video_viewer(&self) -> Option<PlayerId> {
        let sid = script_player(self)?;
        let (&id, p) = self.players.iter().find(|(_, p)| p.ship == sid)?;
        let docked = self.ships.get(&sid).is_some_and(|s| s.docked.is_some());
        (p.dead.is_none() && docked).then_some(id)
    }

    /// Ролик, ждущий клиента игрока `player` (только его): ролик и музыка.
    pub fn video_for(&self, player: PlayerId) -> Option<&VideoWait> {
        self.video_wait.as_ref().filter(|v| v.player == player)
    }

    /// Игрок, чей ролик ждёт клиента (сервер снимает его итогом 3, если игрока нет в сети).
    pub fn video_player(&self) -> Option<PlayerId> {
        self.video_wait.as_ref().map(|v| v.player)
    }

    /// Итог ролика от игрока `player` (`Command::VideoDone`): `shown` — 2, иначе 3; дальше — как у разбора заявки
    /// (статус, сразу код суток), затем следующие заявки. Ролика у игрока нет — отказ.
    pub(crate) fn video_done(&mut self, player: PlayerId, shown: bool) -> Result<(), Reject> {
        let Some(v) = self.video_wait.take_if(|v| v.player == player) else {
            return Err(Reject::NoVideo);
        };
        let result = if shown { 2 } else { 3 };
        self.script_log.push(format!(
            "заявка: ролик {} — итог {result} от игрока {player}",
            v.video
        ));
        let previous = self.script_speaker;
        self.script_speaker = self.players.get(&player).map(|p| p.ship);
        self.settle_request(v.script, &v.file, "GVideoStatus", result);
        self.script_speaker = previous;
        Ok(())
    }

    /// Ролик ждал игрока, который ушёл из сети: итог 3 (решает сервер), затем следующие заявки.
    pub fn video_drop(&mut self) {
        if let Some(p) = self.video_player() {
            let _ = self.video_done(p, false);
            self.script_requests();
        }
    }

    /// Итог заявки скрипту: статус := `result`, сразу код суток; статус не поменялся — 0.
    pub(crate) fn settle_request(&mut self, script: usize, file: &str, var: &str, result: i32) {
        if self
            .ai
            .scripts
            .scripts
            .get(script)
            .is_none_or(|r| r.file != file)
        {
            return;
        }
        self.last_request = Some(script);
        self.set_script_status(script, var, result);
        self.run_script_turn(script);
        if self.script_status(script, var) == Some(result) {
            self.set_script_status(script, var, 0);
        }
    }

    /// Переменная статуса скрипта (`GVideoStatus` и др.).
    fn script_status(&self, script: usize, var: &str) -> Option<i32> {
        let rec = self.ai.scripts.scripts.get(script)?;
        rec.init_vars
            .iter()
            .chain(rec.turn_vars.iter())
            .find(|x| x.name == var)
            .map(|x| x.value.as_i64() as i32)
    }
}
