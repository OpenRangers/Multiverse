//! Непрерывные ходы партии: сутки по сроку без готовности, общая пауза, скорость хозяина партии.
//!
//! Здесь — только расписание, без сети и мира: когда считать следующие сутки и кого ждать. Что держит сутки (бой, окно
//! скрипта, экран «Войти», текстовый квест), проверяет партия до [`FlowRun::check`].
//!
//! Расписание — по началу показа плёнки разосланных суток `start` (у клиентов) и сроку `period`: следующие сутки
//! считаются за время расчёта и 50 мс до конца срока, чтобы их итог пришёл до конца показа прошлых; расчёт длиннее
//! срока — сразу, как плёнка взята. Смена скорости оставляет прошедшую долю срока. Срок короче плёнки суток (самой длинной у игроков в сети) — как «Макс»: срок — сама
//! плёнка.
//!
//! Мир сервера стоит в конце разосланных суток, поэтому пауза не останавливает картинку посреди них: клиенты доигрывают
//! остаток плёнки своей скоростью и встают в конце суток — там же, где мир. После пуска доигранные сутки кончены, и
//! следующие начинаются сразу; пуск раньше конца оставляет недоигранную долю срока.
//!
//! Следующие сутки ждут «плёнка взята» ([`mv_proto::ClientMsg::FilmDone`]) от всех в сети, кому прошлые разосланы:
//! клиент шлёт его в начале показа (запас в одни сутки), бот — после своих команд. Не прислал за [`FILM_GRACE`] с того
//! момента, как сутки по сроку готовы и их ничего не держит, — сутки идут без него, пока он не догонит.

use mv_proto::{DaySpeed, Flow, PlayerId};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use tokio::time::Instant;

/// Сколько ждать «плёнка взята» сверх срока суток: дальше сутки идут без отстающего, пока он не догонит.
pub const FILM_GRACE: Duration = Duration::from_secs(10);

/// Запас расчёта сверх его времени: итог следующих суток приходит до конца показа прошлых.
const LEAD_MARGIN_MS: u64 = 50;

/// Разосланные сутки: номер, кому, начало показа по расписанию и длина плёнки игроков (самая длинная), мс.
#[derive(Clone, Debug)]
struct Sent {
    day: u32,
    to: BTreeSet<PlayerId>,
    start: Instant,
    film_ms: u64,
}

/// Состояние непрерывных ходов партии.
#[derive(Clone, Debug)]
pub struct FlowRun {
    /// Режим «непрерывно»; иначе — «по готовности», остальное не действует.
    pub on: bool,
    pub speed: DaySpeed,
    /// Пауза: кто поставил (пусто — начало партии или включение режима) и с какого момента.
    paused: Option<(String, Instant)>,
    /// Имя хозяина партии — первого вошедшего.
    owner_name: Option<String>,
    sent: Option<Sent>,
    /// Последние взятые в показ плёнки игроков.
    done: BTreeMap<PlayerId, u32>,
    /// Отстающие: не прислали «плёнка взята» в срок — сутки их не ждут, пока не догонят.
    lagging: BTreeSet<PlayerId>,
    /// С какого момента сутки по сроку готовы, но ждут «плёнка взята»: отсюда — [`FILM_GRACE`].
    gate_since: Option<Instant>,
    /// Время расчёта последних суток и запас, мс.
    lead_ms: u64,
    /// Сколько ждать «плёнка взята» сверх срока ([`FILM_GRACE`]).
    pub grace: Duration,
}

/// Код ручки режима хозяина (`ServeOpts::flow_knob`): 0 — «по готовности», 1 — «Макс», иначе — срок суток, мс.
pub fn knob_encode(mode: Option<DaySpeed>) -> u64 {
    match mode {
        None => 0,
        Some(s) if s.max => 1,
        Some(s) => s.clamped().ms,
    }
}

/// Обратное к [`knob_encode`].
pub fn knob_decode(v: u64) -> Option<DaySpeed> {
    match v {
        0 => None,
        1 => Some(DaySpeed {
            max: true,
            ..DaySpeed::default()
        }),
        ms => Some(DaySpeed { ms, max: false }.clamped()),
    }
}

/// Доля `done` от `all`, не больше целого; пустой срок пройден весь.
fn part(done: Duration, all: Duration) -> f64 {
    if all.is_zero() {
        1.0
    } else {
        (done.as_secs_f64() / all.as_secs_f64()).min(1.0)
    }
}

impl FlowRun {
    /// Режим при запуске партии: `Some` — непрерывно с этой скоростью, на паузе.
    pub fn new(mode: Option<DaySpeed>, now: Instant) -> Self {
        Self {
            on: mode.is_some(),
            speed: mode.unwrap_or_default().clamped(),
            paused: mode.map(|_| (String::new(), now)),
            owner_name: None,
            sent: None,
            done: BTreeMap::new(),
            lagging: BTreeSet::new(),
            gate_since: None,
            lead_ms: LEAD_MARGIN_MS,
            grace: FILM_GRACE,
        }
    }

    /// Срок суток при плёнке `film_ms`: «Макс» и срок короче плёнки — сама плёнка.
    fn period(&self, film_ms: u64) -> Duration {
        let ms = if self.speed.max {
            film_ms
        } else {
            self.speed.ms.max(film_ms)
        };
        Duration::from_millis(ms)
    }

    /// Когда считать следующие сутки (без паузы и держателей); `None` — сразу (разосланных ещё нет).
    fn due(&self) -> Option<Instant> {
        let s = self.sent.as_ref()?;
        let p = self.period(s.film_ms);
        // Опережение — не больше всего срока. Прежний предел в полсрока держал тяжёлую партию: при плёнке 1,8 с и расчёте
        // 2,4 с сутки шли по 3,7 с. Цена: приказ, отданный после начала расчёта, — на сутки позже.
        let lead = Duration::from_millis(self.lead_ms).min(p);
        Some(s.start + p - lead)
    }

    /// Общая пауза посреди показа разосланных суток: доля срока, прошедшая до неё, и с какого момента клиенты доигрывают
    /// остаток плёнки своей скоростью (итог, разосланный с опережением или уже на паузе, — с начала своего показа).
    fn run_out(&self) -> Option<(f64, Instant)> {
        let (_, at) = self.paused.as_ref()?;
        let s = self.sent.as_ref()?;
        let share = part(
            at.saturating_duration_since(s.start),
            self.period(s.film_ms),
        );
        Some((share, s.start.max(*at)))
    }

    /// Конец показа разосланных суток: по сроку, на паузе — когда доиграет остаток плёнки.
    fn film_end(&self) -> Option<Instant> {
        let s = self.sent.as_ref()?;
        Some(match self.run_out() {
            Some((share, from)) => from + Duration::from_millis(s.film_ms).mul_f64(1.0 - share),
            None => s.start + self.period(s.film_ms),
        })
    }

    /// Сейчас по часам партии: на паузе время стоит.
    fn clock(&self, now: Instant) -> Instant {
        self.paused.as_ref().map_or(now, |(_, at)| *at)
    }

    pub fn paused(&self) -> bool {
        self.paused.is_some()
    }

    /// Момент расчётных суток, в который поставлена пауза: клиенты до протокола доигрывания встают на нём. Итог,
    /// разосланный с опережением, ещё на первом кадре.
    pub fn paused_timing(&self) -> Option<mv_proto::FilmTiming> {
        let (_, at) = self.paused.as_ref()?;
        let sent = self.sent.as_ref()?;
        let elapsed = at
            .saturating_duration_since(sent.start)
            .min(self.period(sent.film_ms));
        Some(mv_proto::FilmTiming {
            day: sent.day,
            film_ms: sent.film_ms,
            paused_ms: Some(elapsed.as_millis() as u64),
        })
    }

    /// Пауза от игрока `by`; `true` — сменилась. Уже стоит — остаётся за прежним.
    pub fn pause(&mut self, by: &str, now: Instant) -> bool {
        if !self.on || self.paused.is_some() {
            return false;
        }
        self.paused = Some((by.to_string(), now));
        self.gate_since = None;
        true
    }

    /// Снять паузу; `true` — снята. Доигранная на паузе часть плёнки ([`Self::run_out`]) — прошедшая часть срока.
    pub fn resume(&mut self, now: Instant) -> bool {
        if !self.on {
            return false;
        }
        let run_out = self.run_out();
        if self.paused.take().is_none() {
            return false;
        }
        if let Some((share, from)) = run_out
            && let Some(film_ms) = self.sent.as_ref().map(|s| s.film_ms)
            && now >= from
        {
            let played = part(now - from, Duration::from_millis(film_ms));
            let gone = self.period(film_ms).mul_f64((share + played).min(1.0));
            if let Some(s) = self.sent.as_mut() {
                s.start = now.checked_sub(gone).unwrap_or(s.start);
            }
        }
        self.gate_since = None;
        true
    }

    /// Новая скорость; `true` — сменилась. Прошедшая доля срока идущих суток остаётся: остаток — в новом темпе.
    pub fn set_speed(&mut self, speed: DaySpeed, now: Instant) -> bool {
        let speed = speed.clamped();
        if speed == self.speed {
            return false;
        }
        let clock = self.clock(now);
        let old = self.sent.as_ref().map(|s| self.period(s.film_ms));
        self.speed = speed;
        // Показ, который ещё не начался (итог разослан с опережением или на паузе), смена скорости не двигает.
        if let (Some(old), Some(s)) = (old, self.sent.as_ref().filter(|s| s.start <= clock)) {
            let new = self.period(s.film_ms);
            let f = part(clock - s.start, old);
            let start = clock.checked_sub(new.mul_f64(f)).unwrap_or(s.start);
            if let Some(s) = self.sent.as_mut() {
                s.start = start;
            }
        }
        true
    }

    /// Режим от хозяина посреди партии (ручка `ServeOpts::flow_knob`): включён — на паузе с этой скоростью;
    /// `true` — сменился. Смена одной скорости по умолчанию идущий режим не трогает.
    pub fn set_mode(&mut self, mode: Option<DaySpeed>, now: Instant) -> bool {
        if mode.is_some() == self.on {
            return false;
        }
        self.on = mode.is_some();
        self.paused = None;
        self.sent = None;
        self.lagging.clear();
        self.gate_since = None;
        if let Some(s) = mode {
            self.speed = s.clamped();
            self.paused = Some((String::new(), now));
        }
        true
    }

    /// Вошёл игрок `name`: первый вошедший — хозяин партии.
    pub fn login(&mut self, name: &str) {
        if self.owner_name.is_none() {
            self.owner_name = Some(name.to_string());
        }
    }

    /// Имя хозяина партии.
    pub fn owner_name(&self) -> Option<&str> {
        self.owner_name.as_deref()
    }

    /// Хозяин партии среди игроков в сети `online` (номер, имя): хозяин в сети — он, иначе — меньший номер.
    pub fn owner(&self, online: &[(PlayerId, &str)]) -> Option<PlayerId> {
        online
            .iter()
            .find(|(_, n)| self.owner_name.as_deref() == Some(*n))
            .or_else(|| online.iter().min_by_key(|(p, _)| *p))
            .map(|(p, _)| *p)
    }

    /// Игрок `name` — сам хозяин партии, а не его заместитель ([`FlowRun::owner`]): чит-коды.
    pub fn is_owner(&self, name: &str) -> bool {
        self.owner_name.as_deref() == Some(name)
    }

    /// Мир откатан: сутки пойдут с меньшего номера — разосланное и взятое в показ прежнего мира забыто.
    pub fn reset(&mut self) {
        self.sent = None;
        self.done.clear();
        self.lagging.clear();
        self.gate_since = None;
    }

    /// Состояние для клиентов: `online` — игроки в сети (номер, имя).
    pub fn state(&self, online: &[(PlayerId, &str)]) -> Flow {
        let owner = self.owner(online);
        let same = |(p, n): &(PlayerId, &str)| Some(*p) == owner && self.is_owner(n);
        Flow {
            on: self.on,
            speed: self.speed,
            paused: self.paused.as_ref().map(|(n, _)| n.clone()),
            owner,
            deputy: owner.is_some() && !online.iter().any(same),
        }
    }

    /// Игрок `p` взял в показ плёнку суток `day`.
    pub fn film_done(&mut self, p: PlayerId, day: u32) {
        let d = self.done.entry(p).or_insert(day);
        *d = (*d).max(day);
        if self.sent.as_ref().is_some_and(|s| day >= s.day) {
            self.lagging.remove(&p);
        }
    }

    /// Сутки `day` разосланы игрокам `to` в момент `now`; расчёт занял `calc_ms`, плёнка игроков — `film_ms`.
    /// Начало показа — по расписанию (конец показа прошлых), если сутки посчитаны вовремя, иначе — сейчас; на паузе
    /// (сутки досчитаны после ответа на окно и т. п.) — так же. Дни текстового квеста считаются подряд, а не по сроку:
    /// показ не дальше одного срока вперёд, иначе после квеста партия стояла бы, пока «проходят» все его дни.
    pub fn sent_day(
        &mut self,
        day: u32,
        to: impl IntoIterator<Item = PlayerId>,
        now: Instant,
        film_ms: u64,
        calc_ms: u64,
    ) {
        let latest = now + self.period(film_ms);
        let start = (self.film_end()).map_or(now, |end| end.min(latest).max(now));
        // В стазисе номер суток тот же: взятая в показ плёнка прошлого хода — ещё не эта.
        self.done.retain(|_, d| *d < day);
        self.sent = Some(Sent {
            day,
            to: to.into_iter().collect(),
            start,
            film_ms,
        });
        self.lead_ms = calc_ms + LEAD_MARGIN_MS;
        self.gate_since = None;
    }

    /// Кого ждут следующие сутки: в сети, получили разосланные, не отстают и ещё не взяли их в показ.
    fn awaited(&self, online: &[PlayerId]) -> Vec<PlayerId> {
        let Some(s) = &self.sent else {
            return Vec::new();
        };
        online
            .iter()
            .copied()
            .filter(|p| s.to.contains(p) && !self.lagging.contains(p))
            .filter(|p| self.done.get(p).is_none_or(|d| *d < s.day))
            .collect()
    }

    /// Можно ли считать следующие сутки сейчас (держатели проверены партией): `Ok` — да; `Err(Some(t))` — проверить
    /// снова в `t`; `Err(None)` — ждать события (пауза, режим «по готовности»). Истёк срок ожидания «плёнка взята» —
    /// не приславшие становятся отстающими.
    pub fn check(&mut self, now: Instant, online: &[PlayerId]) -> Result<(), Option<Instant>> {
        if !self.on || self.paused.is_some() {
            return Err(None);
        }
        if let Some(due) = self.due()
            && now < due
        {
            return Err(Some(due));
        }
        let waiting = self.awaited(online);
        if waiting.is_empty() {
            self.gate_since = None;
            return Ok(());
        }
        let since = *self.gate_since.get_or_insert(now);
        if now >= since + self.grace {
            self.lagging.extend(waiting);
            self.gate_since = None;
            return Ok(());
        }
        Err(Some(since + self.grace))
    }

    /// Отстающие (для журнала).
    pub fn lagging(&self) -> &BTreeSet<PlayerId> {
        &self.lagging
    }
}
