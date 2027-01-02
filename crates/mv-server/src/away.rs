//! Отошедший от игры игрок: его окно открыто, но мышь и клавиши он давно не трогал. Партия его не ждёт —
//! ни в ходе, ни в голосовании квеста, ни в окне скрипта, ни на карте перелёта, — а его корабль, если сам ничего не
//! делает, ждёт у причала, как корабль вышедшего (`World::hold_away`). Вернулся — всё снова как было. Отошли все —
//! ждать некому: сутки стоят, а комната хаба через [`AwayRules::close`] сохраняется и закрывается.
//!
//! Включённый автобот (мод AutoBot) ведёт корабль и без хозяина — вышедшего и отошедшего: к причалу такой корабль не
//! идёт, а чтения экрана, которые нужны автоботу для взлёта, клиент отошедшего отвечает сам ([`Party::ask_lost`]).
//!
//! Когда игрок последний раз что-то делал, говорит его клиент ([`mv_proto::ClientMsg::Ping`], `idle`): команды
//! серверу — плохой признак, их шлёт и сама игра, а читающий текст игрок не шлёт ничего. Клиент, который этого не
//! сообщает (боты), никогда не «отошёл».

use super::{Duration, Instant, Party, PlayerId, ServerMsg, info};
use std::collections::BTreeSet;

/// Через сколько бездействия партия не ждёт игрока и через сколько закрывается, когда бездействуют все; `None` — никогда.
#[derive(Clone, Copy, Debug)]
pub struct AwayRules {
    pub after: Option<Duration>,
    pub close: Option<Duration>,
}

impl Default for AwayRules {
    fn default() -> Self {
        let minutes = |n: u64| Some(Duration::from_secs(n * 60));
        Self {
            after: minutes(5),
            close: minutes(15),
        }
    }
}

/// За сколько до закрытия предупредить.
const WARN: Duration = Duration::from_secs(120);
/// Сколько ждать, пока игроки закрытой партии заберут свои сохранения и отключатся.
const GRACE: Duration = Duration::from_secs(60);
/// Сколько ждать от клиента отошедшего ответа на чтение экрана: он отвечает сам, без игрока.
const ASK: Duration = Duration::from_secs(5);

/// Когда игрок подключения последний раз что-то делал.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seen {
    pub opened: Instant,
    pub acted: Option<Instant>,
}

impl Seen {
    pub fn new() -> Self {
        Self {
            opened: Instant::now(),
            acted: None,
        }
    }

    /// Клиент сообщил, что ввода не было `ms`. Бездействие растёт не быстрее часов: сказавший «только что» не станет
    /// отошедшим раньше срока, как бы часто он ни менял ответ.
    pub fn report(&mut self, ms: u32) {
        let now = Instant::now();
        let at = now
            .checked_sub(Duration::from_millis(u64::from(ms)))
            .unwrap_or(self.opened);
        self.acted = Some(self.acted.map_or(at, |a| a.max(at)));
    }

    /// Сколько бездействует; пинги пропали — время идёт дальше.
    fn idle(&self, now: Instant) -> Duration {
        self.acted
            .map_or(Duration::ZERO, |a| now.saturating_duration_since(a))
    }
}

impl Party {
    fn idle_for(&self, p: PlayerId, now: Instant) -> Duration {
        let own = self.conns.values().filter(|c| c.player == Some(p));
        own.map(|c| c.seen.idle(now)).min().unwrap_or_default()
    }

    /// Игроки в сети, которых партия ждёт: без отошедших.
    pub(super) fn here(&self) -> Vec<PlayerId> {
        let mut v = self.online();
        v.retain(|p| !self.away.contains(p));
        v
    }

    /// Кораблём игрока `p` управляет автобот, а самого игрока нет: не в сети или отошёл.
    pub(super) fn unattended(&self, p: PlayerId) -> bool {
        (!self.online().contains(&p) || self.away.contains(&p)) && self.world.autobot_flies(p)
    }

    /// Вопрос скрипта `w` остаётся без ответа: игрока нет в сети или он отошёл. Чтения экрана клиент отвечает сам — у
    /// отошедшего их спрашиваем, пока он на связи и не молчит дольше [`ASK`].
    pub(super) fn ask_lost(&self, w: &mv_world::modal::Wait) -> bool {
        let Some(p) = self.player_of(w.ship) else {
            return true;
        };
        let quiet = (self.conns.values())
            .filter(|c| c.player == Some(p))
            .map(|c| c.ping_at.map_or(Duration::ZERO, |t| t.elapsed()))
            .min();
        let Some(quiet) = quiet else {
            return true;
        };
        let late = (self.modal_sent.get(&w.id)).is_some_and(|a| a.at.elapsed() >= ASK);
        self.away.contains(&p) && (w.ask.waits_player() || quiet >= ASK || late)
    }

    /// Сколько секунд игрок бездействует, если он отошёл; иначе 0. Для табло.
    pub(super) fn away_secs(&self, p: PlayerId) -> u32 {
        if self.away_told.contains(&p) {
            self.idle_for(p, Instant::now()).as_secs() as u32
        } else {
            0
        }
    }

    /// Кто-то на экране «Войти», и открыл он его недавно — ход его ждёт.
    pub(super) fn joining_here(&self) -> bool {
        self.joining_within(self.away_rules.after)
    }

    fn joining_within(&self, limit: Option<Duration>) -> bool {
        self.conns
            .values()
            .any(|c| c.joining.is_some() && limit.is_none_or(|d| c.seen.opened.elapsed() < d))
    }

    /// Отошедшие, чьи корабли сами ничего не делают: не нажали «конец хода» и никуда не летят. В непрерывных ходах никто
    /// никого не ждёт — корабль остаётся с приказами игрока.
    pub(super) fn away_idle(&self) -> Vec<PlayerId> {
        if self.flow.on {
            return Vec::new();
        }
        let ready = |p: &PlayerId| {
            let pl = self.world.players.get(p);
            pl.is_none_or(|pl| self.world.player_ready(pl))
        };
        self.away.iter().copied().filter(|p| !ready(p)).collect()
    }

    /// Кто отошёл и кто вернулся: зовётся с каждым пингом. Сменилось — партия решает заново всё, где ждала игрока.
    pub(super) fn away_check(&mut self) {
        let now = Instant::now();
        let online = self.online();
        let idle: Vec<(PlayerId, Duration)> =
            online.iter().map(|&p| (p, self.idle_for(p, now))).collect();
        self.close_check(idle.iter().map(|x| x.1).min(), now);
        let gone: BTreeSet<PlayerId> = idle
            .iter()
            .filter(|(_, t)| self.away_rules.after.is_some_and(|d| *t >= d))
            .map(|(p, _)| *p)
            .collect();
        let changed = self.away_told != gone;
        self.away_tell(&gone, online.len());
        // Отошли все — ждать некому, но и ходить некому: всё как без правила.
        let away = if gone.len() == online.len() {
            BTreeSet::new()
        } else {
            gone
        };
        let joining = self.joining_here();
        if !changed && away == self.away && joining == self.joining_held {
            return;
        }
        let new: Vec<PlayerId> = away.difference(&self.away).copied().collect();
        self.away = away;
        self.joining_held = joining;
        // Бой аркады ждал экрана корабля или вопроса о выходе отошедшего.
        for p in new {
            if let Some(l) = self.arcade.as_ref().filter(|l| l.ship_open.contains(&p)) {
                self.send_player(
                    p,
                    &ServerMsg::ArcadeShipClosed {
                        battle: l.start.battle,
                    },
                );
            }
            self.arcade_ship_close(p);
            if let Some(l) = self.arcade.as_mut() {
                l.asking.remove(&p);
            }
        }
        if let Some(l) = self.arcade.as_mut() {
            l.away.clone_from(&self.away);
        }
        self.send_script_asks();
        if self.world.tq_active() {
            self.quest_step();
        }
        self.broadcast_waiting();
        self.check_ready();
    }

    /// Строки чата «отошёл» и «вернулся» — если есть кому читать. В журнал чата и в сохранение они не идут: переписка
    /// игроков там дороже.
    fn away_tell(&mut self, gone: &BTreeSet<PlayerId>, online: usize) {
        let name = |s: &Self, p: PlayerId| s.world.players.get(&p).map(|x| x.name.clone());
        let new: Vec<_> = gone.difference(&self.away_told).copied().collect();
        let back: Vec<_> = self.away_told.difference(gone).copied().collect();
        for p in new {
            let Some(n) = name(self, p) else { continue };
            info!("игрок {p} отошёл от игры");
            if online > 1 {
                let tail = if self.flow.on {
                    ""
                } else {
                    ": ход его не ждёт"
                };
                self.say_now(format!("{n} отошёл{tail}."));
            }
        }
        for p in back {
            let Some(n) = name(self, p).filter(|_| self.online().contains(&p)) else {
                continue;
            };
            info!("игрок {p} снова в игре");
            if online > 1 {
                self.say_now(format!("{n} снова в игре."));
            }
        }
        self.away_told.clone_from(gone);
    }

    /// Комната хаба, где никто ничего не делает: предупреждение, потом «партия закрыта» всем. Клиенты по нему сами
    /// забирают сохранение и выходят, как по кнопке «Выход», а комната закрывается пустой ([`Party::hub_tick`]).
    fn close_check(&mut self, idle: Option<Duration>, now: Instant) {
        let room = self.hub.as_ref().is_some_and(|h| h.idle_close.is_some());
        let Some((limit, idle)) = self.away_rules.close.filter(|_| room).zip(idle) else {
            return;
        };
        let warn = limit.saturating_sub(WARN).max(limit / 2);
        if idle < warn {
            // Вернулся один, а предупреждение висит у всех, кто не трогал мышь.
            if std::mem::take(&mut self.close_warned) {
                self.send_in_game(&ServerMsg::CloseSoon { minutes: 0 });
            }
            self.closing = None;
            return;
        }
        if idle < limit {
            if !std::mem::replace(&mut self.close_warned, true) {
                let left = (limit - idle).as_secs().div_ceil(60);
                self.system_line(format!(
                    "Никто не играет: через {left} мин партия сохранится и закроется. Двиньте мышью, чтобы остаться."
                ));
                // Чат бывает выключен, а в партии одного его и нет.
                self.send_in_game(&ServerMsg::CloseSoon {
                    minutes: left as u32,
                });
            }
            return;
        }
        if self.closing.is_none() {
            let minutes = (limit.as_secs() / 60) as u32;
            info!("комната хаба: {minutes} мин никто не играет — закрытие");
            self.closing = Some(now);
            self.send_in_game(&ServerMsg::PartyClosed { minutes });
        }
    }

    /// Когда закрыть комнату, из которой вышли все: после «партия закрыта» — сразу, как отданы сохранения.
    pub(super) fn close_at(&self, empty: Instant, idle_close: Duration) -> Instant {
        empty
            + if self.closing.is_some() {
                idle_close.min(GRACE / 2)
            } else {
                idle_close
            }
    }

    /// Закрытая партия, из которой кто-то не вышел (окно не отвечает), ждёт его не дольше этого срока.
    pub(super) fn close_forced(&self) -> Option<Instant> {
        self.closing.map(|at| at + GRACE)
    }

    /// В комнате есть кто-то на экране «Войти», и он там не забыт, или вернувшийся, чей вход ждёт конца боя.
    pub(super) fn joining_alive(&self) -> bool {
        self.joining_within(self.away_rules.close)
            || self.conns.values().any(|c| c.after_arcade.is_some())
    }
}
