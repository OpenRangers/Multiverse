//! Исполнение квеста: старт, вход в локацию, отбор и показ переходов, проход, события, изменения,
//! критичные параметры, показ параметров, раскрытие текста. Наружу — действия экрану как данные.

use crate::expr::{Prepared, eval, eval_int, prepare_full, r24, to_int};
use crate::qmm::{Change, ChangeKind, Crit, Event, LocKind, Quest, trim};
use crate::rng::TqRng;
use std::sync::Arc;

/// Пределы раскрытия строк показа `[dN]` в одном тексте: вложенность и всего. У квестов игры и модов SRU и близко нет.
const NESTING: u8 = 16;
const EXPANSIONS: u32 = 1000;

/// Действие экрану.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Action {
    Text(String),
    Image(String),
    Music(String),
    Sound(String),
    Params(String),
    /// «Далее» после критичного параметра: потом показ исхода ([`Game::outcome`]).
    NextOutcome,
    Win,
    Death,
    Fail,
    /// Переход: надпись (раскрыта с цветом) и id.
    Choice {
        label: String,
        id: i32,
    },
    /// Серый (недоступный) переход.
    Gray {
        label: String,
    },
    /// «Далее» к проходу перехода и к входу в локацию.
    NextTransition(i32),
    NextLocation(i32),
    /// Прошло дней.
    Days(i32),
}

/// Следующий вызов цепочки: вход в локацию или проход перехода.
#[derive(Clone, Copy, Debug)]
enum Step {
    Enter(i32),
    Pass(i32),
}

/// Продолжение вызова, остановленного на «прошло дней» ([`Game::pause_days`]): остаток входа в локацию (номер в
/// списке) или прохода перехода (номер в списке).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Resume {
    Enter(usize),
    Pass(usize),
}

/// Прохождение квеста.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Game {
    /// Сам файл квеста остаётся в установке. После чтения состояния вызвать reattach.
    #[serde(skip)]
    pub q: Arc<Quest>,
    /// Значения параметров `1…P+1` (номер `N` — `values[N − 1]`).
    pub values: Vec<i32>,
    hidden: Vec<bool>,
    /// «Своё событие» критичности параметра.
    own: Vec<Event>,
    pub visits: Vec<u32>,
    pub passes: Vec<u32>,
    /// Номер «следующего события» локации, от 1.
    next_event: Vec<usize>,
    /// Текст на экране не подтверждён.
    te: bool,
    /// Исход после «далее».
    pending: Option<(Crit, usize)>,
    /// Останавливаться на «прошло дней»: вызов прерывается сразу после изменений локации или перехода, остаток — [`Game::resume`].
    pub pause_days: bool,
    paused: Option<Resume>,
    pub out: Vec<Action>,
    /// Тупик: итог отбора переходов пуст.
    pub stuck: bool,
    /// Вызовов «вход в локацию» и «проход перехода» и их предел (от зацикливания автопереходов).
    pub calls: u32,
    pub limit: u32,
    pub trace: Option<Vec<(String, u64, u64)>>,
    /// Значения параметров (номер в списке, значение), которые ставятся после изменений начальной локации, до её
    /// показа ([`Game::start_forced`]); после входа пусто.
    #[serde(default)]
    force: Vec<(usize, i32)>,
}

impl Game {
    /// Вернуть исходный квест без повторного входа в локацию и расхода случайных чисел.
    pub fn reattach(&mut self, q: Arc<Quest>) -> bool {
        let n = q.params.len();
        if self.values.len() != n
            || self.hidden.len() != n
            || self.own.len() != n
            || self.visits.len() != q.locations.len()
            || self.next_event.len() != q.locations.len()
            || self.passes.len() != q.transitions.len()
            || self.pending.is_some_and(|(_, i)| i >= n)
            || self.paused.is_some_and(|r| match r {
                Resume::Enter(i) => i >= q.locations.len(),
                Resume::Pass(i) => i >= q.transitions.len(),
            })
        {
            return false;
        }
        self.q = q;
        true
    }
    /// Старт с деньгами `money` (< 0 — не задавать); `None` — нет начальной локации.
    pub fn start(q: Arc<Quest>, money: i64, limit: u32, rng: &mut dyn TqRng) -> Option<Game> {
        Self::start_with(q, money, limit, rng, &|_| None)
    }

    pub fn start_with(
        q: Arc<Quest>,
        money: i64,
        limit: u32,
        rng: &mut dyn TqRng,
        preset: &dyn Fn(&crate::qmm::Param) -> Option<i32>,
    ) -> Option<Game> {
        Self::start_inner(q, money, limit, rng, preset, false, false, &[])
    }

    /// Старт с подменой параметров `force` (номер в списке, значение) сразу после изменений начальной локации, до показа
    /// её текста и параметров: тюремный квест после гибели — заново с тем же сроком. Значение зажимается в
    /// пределы параметра.
    pub fn start_forced(
        q: Arc<Quest>,
        money: i64,
        limit: u32,
        rng: &mut dyn TqRng,
        force: &[(usize, i32)],
    ) -> Option<Game> {
        Self::start_inner(q, money, limit, rng, &|_| None, false, false, force)
    }

    /// То же с остановками на «прошло дней» ([`Game::pause_days`]): старт тоже может остановиться в начальной локации.
    pub fn start_paused(
        q: Arc<Quest>,
        money: i64,
        limit: u32,
        rng: &mut dyn TqRng,
        preset: &dyn Fn(&crate::qmm::Param) -> Option<i32>,
    ) -> Option<Game> {
        Self::start_inner(q, money, limit, rng, preset, false, true, &[])
    }

    /// Старт со следом вызовов ([`Game::trace`]) с самого входа в начальную локацию.
    pub fn start_traced(
        q: Arc<Quest>,
        money: i64,
        limit: u32,
        rng: &mut dyn TqRng,
    ) -> Option<Game> {
        Self::start_inner(q, money, limit, rng, &|_| None, true, false, &[])
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_inner(
        q: Arc<Quest>,
        money: i64,
        limit: u32,
        rng: &mut dyn TqRng,
        preset: &dyn Fn(&crate::qmm::Param) -> Option<i32>,
        trace: bool,
        pause_days: bool,
        force: &[(usize, i32)],
    ) -> Option<Game> {
        let start = q.locations.iter().find(|l| l.kind == LocKind::Start)?.id;
        let n = q.params.len();
        let mut g = Game {
            q: Arc::clone(&q),
            values: vec![0; n],
            hidden: vec![false; n],
            own: vec![Event::default(); n],
            visits: vec![0; q.locations.len()],
            passes: vec![0; q.transitions.len()],
            next_event: vec![1; q.locations.len()],
            te: false,
            pending: None,
            pause_days,
            paused: None,
            out: Vec::new(),
            stuck: false,
            calls: 0,
            limit,
            trace: trace.then(Vec::new),
            force: force.to_vec(),
        };
        for (i, p) in q.params.iter().enumerate() {
            if !p.enabled {
                continue;
            }
            if let Some(v) = preset(p) {
                g.values[i] = v;
            }
            g.hidden[i] = false;
            g.own[i] = Event::default();
            if p.money && money >= 0 {
                g.values[i] = money.min(i64::from(i32::MAX)) as i32;
            } else if !p.start.is_empty() {
                g.values[i] = p.start.random(rng).clamp(-2_000_000_000, 2_000_000_000) as i32;
            }
        }
        g.enter(start, rng);
        Some(g)
    }

    /// Забрать накопленные действия.
    pub fn take(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.out)
    }

    fn over(&mut self) -> bool {
        self.calls += 1;
        self.calls > self.limit
    }

    /// Вход в локацию `id` — с автопереходами и входами следом (циклом, без вложенных вызовов).
    pub fn enter(&mut self, id: i32, rng: &mut dyn TqRng) {
        self.drive(Step::Enter(id), rng);
    }

    /// Проход перехода `id` — со входом в локацию «в» и дальнейшими автопереходами.
    pub fn pass(&mut self, id: i32, rng: &mut dyn TqRng) {
        self.drive(Step::Pass(id), rng);
    }

    /// Вызов стоит на «прошло дней» ([`Game::pause_days`]): мир отрабатывает сутки, затем [`Game::resume`].
    pub fn is_paused(&self) -> bool {
        self.paused.is_some()
    }

    /// Продолжить вызов, остановленный на «прошло дней»: остаток входа или прохода и цепочка следом.
    pub fn resume(&mut self, rng: &mut dyn TqRng) {
        let next = match self.paused.take() {
            Some(Resume::Enter(li)) => self.enter_rest(li, rng),
            Some(Resume::Pass(ti)) => self.pass_rest(ti, rng),
            None => None,
        };
        if let Some(step) = next {
            self.drive(step, rng);
        }
    }

    fn drive(&mut self, first: Step, rng: &mut dyn TqRng) {
        let mut next = Some(first);
        while let Some(step) = next {
            let before = rng.draws();
            next = match step {
                Step::Enter(id) => self.enter_once(id, rng),
                Step::Pass(id) => self.pass_once(id, rng),
            };
            if self.calls <= self.limit
                && let Some(t) = self.trace.as_mut()
            {
                let call = match step {
                    Step::Enter(id) => format!("L{id}"),
                    Step::Pass(id) => format!("T{id}"),
                };
                t.push((call, before, rng.draws()));
            }
        }
    }

    /// Один вход в локацию; следующий шаг — автопереход.
    fn enter_once(&mut self, id: i32, rng: &mut dyn TqRng) -> Option<Step> {
        if self.over() {
            return None;
        }
        let q = Arc::clone(&self.q);
        let Some(li) = q.location(id) else {
            self.stuck = true;
            return None;
        };
        let l = &q.locations[li];
        if self.te && l.kind != LocKind::Empty {
            self.te = false;
            self.out.push(Action::NextLocation(id));
            return None;
        }
        self.apply_changes(&l.changes, rng);
        // Подмена параметров старта ([`Game::start_forced`]) — после изменений начальной локации, до показа.
        for (i, v) in std::mem::take(&mut self.force) {
            if let (Some(p), Some(x)) = (q.params.get(i), self.values.get_mut(i)) {
                // У модов минимум бывает больше максимума.
                *x = v.max(p.min).min(p.max);
            }
        }
        if l.days > 0 {
            self.out.push(Action::Days(l.days));
            if self.pause_days {
                self.paused = Some(Resume::Enter(li));
                return None;
            }
        }
        self.enter_rest(li, rng)
    }

    /// Остаток входа в локацию (номер в списке) после изменений и дней: посещение, показ, исход или выбор.
    fn enter_rest(&mut self, li: usize, rng: &mut dyn TqRng) -> Option<Step> {
        let q = Arc::clone(&self.q);
        let l = &q.locations[li];
        self.visits[li] += 1;
        self.show_params(rng);
        let crit = self.critical();
        if let Some(e) = self.select_event(li, rng)
            && (!self.te || l.kind != LocKind::Empty)
        {
            self.show_event(&e, rng);
        }
        if let Some(c) = crit {
            self.crit_end(c, rng);
            return None;
        }
        match l.kind {
            LocKind::Win => self.out.push(Action::Win),
            LocKind::Death => self.out.push(Action::Death),
            LocKind::Fail => self.out.push(Action::Fail),
            _ => return self.choose(li, rng),
        }
        None
    }

    /// Один проход перехода; следующий шаг — вход в локацию «в».
    fn pass_once(&mut self, id: i32, rng: &mut dyn TqRng) -> Option<Step> {
        if self.over() {
            return None;
        }
        let q = Arc::clone(&self.q);
        let Some(ti) = q.transitions.iter().position(|t| t.id == id) else {
            self.stuck = true;
            return None;
        };
        let t = &q.transitions[ti];
        if self.te && !t.event.text.is_empty() {
            self.te = false;
            self.out.push(Action::NextTransition(id));
            return None;
        }
        self.apply_changes(&t.changes, rng);
        if t.days > 0 {
            self.out.push(Action::Days(t.days));
            if self.pause_days {
                self.paused = Some(Resume::Pass(ti));
                return None;
            }
        }
        self.pass_rest(ti, rng)
    }

    /// Остаток прохода перехода (номер в списке) после изменений и дней: счёт, показ, событие, исход или вход «в».
    fn pass_rest(&mut self, ti: usize, rng: &mut dyn TqRng) -> Option<Step> {
        let q = Arc::clone(&self.q);
        let t = &q.transitions[ti];
        self.passes[ti] += 1;
        self.show_params(rng);
        let crit = self.critical();
        self.show_event(&t.event, rng);
        match crit {
            Some(c) => {
                self.crit_end(c, rng);
                None
            }
            None => Some(Step::Enter(t.to)),
        }
    }

    /// Критично: текст на экране — «далее», потом исход; иначе исход сразу.
    fn crit_end(&mut self, c: (Crit, usize), rng: &mut dyn TqRng) {
        if self.te {
            self.pending = Some(c);
            self.out.push(Action::NextOutcome);
        } else {
            self.show_outcome(c, rng);
        }
    }

    /// «Далее» после критичного параметра — показ исхода.
    pub fn outcome(&mut self, rng: &mut dyn TqRng) {
        if let Some(c) = self.pending.take() {
            self.show_outcome(c, rng);
        }
    }

    /// Показ исхода: событие критичности параметра, непустые поля своего события поверх; кнопка по виду.
    fn show_outcome(&mut self, (crit, pi): (Crit, usize), rng: &mut dyn TqRng) {
        let q = Arc::clone(&self.q);
        let mut e = q.params[pi].crit_event.clone();
        let own = &self.own[pi];
        for (dst, src) in [
            (&mut e.text, &own.text),
            (&mut e.image, &own.image),
            (&mut e.sound, &own.sound),
            (&mut e.music, &own.music),
        ] {
            if !src.is_empty() {
                *dst = src.clone();
            }
        }
        self.show_event(&e, rng);
        self.out.push(match crit {
            Crit::Win => Action::Win,
            Crit::Death => Action::Death,
            _ => Action::Fail,
        });
    }

    /// Критичный параметр: первый по каждому виду, старшинство смерть → провал → победа.
    fn critical(&self) -> Option<(Crit, usize)> {
        let q = Arc::clone(&self.q);
        let mut first = [None; 3];
        for (i, p) in q.params.iter().enumerate() {
            if !p.enabled || p.crit == Crit::None {
                continue;
            }
            let v = self.values[i];
            let hit = if p.crit_on_min {
                v <= p.min
            } else {
                v >= p.max
            };
            let k = match p.crit {
                Crit::Death => 0,
                Crit::Fail => 1,
                _ => 2,
            };
            if hit && first[k].is_none() {
                first[k] = Some((p.crit, i));
            }
        }
        first.into_iter().flatten().next()
    }

    /// Присвоение с зажимом.
    fn assign(&mut self, i: usize, x: i64) {
        let q = Arc::clone(&self.q);
        let p = &q.params[i];
        self.values[i] = if p.money {
            x.clamp(0, i64::from(i32::MAX)) as i32
        } else {
            x.max(i64::from(p.min)).min(i64::from(p.max)) as i32
        };
    }

    /// Изменения: сначала все выражения, потом все присвоения по порядку. Выражение выключенного параметра не
    /// вычисляется и тяг не делает.
    fn apply_changes(&mut self, changes: &[Change], rng: &mut dyn TqRng) {
        let q = Arc::clone(&self.q);
        let snapshot = self.values.clone();
        let computed: Vec<Option<i32>> = changes
            .iter()
            .map(|c| {
                if c.kind == ChangeKind::Expr && q.params[c.param - 1].enabled {
                    eval_int(&c.prepared, &snapshot, rng).and_then(Result::ok)
                } else {
                    None
                }
            })
            .collect();
        for (c, v) in changes.iter().zip(computed) {
            let i = c.param - 1;
            let p = &q.params[i];
            if !p.enabled {
                continue;
            }
            let cur = i64::from(self.values[i]);
            let x = match c.kind {
                ChangeKind::Expr => v.map_or(cur, i64::from),
                ChangeKind::Set => i64::from(c.value),
                ChangeKind::Percent => {
                    let part = r24(r24(cur as f64 * 0.01) * f64::from(c.value));
                    part.round_ties_even() as i64 + cur
                }
                ChangeKind::Add => cur + i64::from(c.value),
            };
            let crit = p.crit != Crit::None;
            self.assign(i, x);
            if crit {
                self.own[i] = if c.event.text.is_empty() {
                    Event::default()
                } else {
                    c.event.clone()
                };
            }
            match c.show {
                1 => self.hidden[i] = false,
                2 => self.hidden[i] = true,
                _ => {}
            }
        }
    }

    /// Строка показа параметра `i` для значения `v`, `<>` → значение.
    fn show_line(&self, i: usize, v: i32) -> String {
        let q = Arc::clone(&self.q);
        let lines = &q.params[i].lines;
        let line = lines.iter().find(|l| l.from <= v && v <= l.to).or_else(|| {
            let last = lines.last()?;
            if v > last.to {
                Some(last)
            } else {
                lines.first()
            }
        });
        line.map_or_else(String::new, |l| l.text.replace("<>", &v.to_string()))
    }

    /// Показ параметров.
    fn show_params(&mut self, rng: &mut dyn TqRng) {
        let q = Arc::clone(&self.q);
        let mut rows = Vec::new();
        for (i, p) in q.params.iter().enumerate() {
            let v = self.values[i];
            if p.enabled && !self.hidden[i] && (v != 0 || p.show_zero) {
                rows.push(self.show_line(i, v));
            }
        }
        let text = self.expand(&rows.join("\r\n"), true, rng);
        self.out.push(Action::Params(text));
    }

    /// Показ события: непустой текст — раскрыть с цветом, поднять «текст на экране»; затем картинка, музыка,
    /// звук.
    fn show_event(&mut self, e: &Event, rng: &mut dyn TqRng) {
        if !e.text.is_empty() {
            let t = self.expand(&e.text, true, rng);
            self.out.push(Action::Text(t));
            self.te = true;
        }
        if !e.image.is_empty() {
            self.out.push(Action::Image(e.image.clone()));
        }
        if !e.music.is_empty() {
            self.out.push(Action::Music(e.music.clone()));
        }
        if !e.sound.is_empty() {
            self.out.push(Action::Sound(e.sound.clone()));
        }
    }

    /// Выбор события локации.
    fn select_event(&mut self, li: usize, rng: &mut dyn TqRng) -> Option<Event> {
        let q = Arc::clone(&self.q);
        let l = &q.locations[li];
        let ev = &l.events;
        let n = ev.len();
        if !l.by_expr {
            let start = self.next_event[li].clamp(1, n) - 1;
            let chosen = (0..n)
                .map(|k| (start + k) % n)
                .find(|&i| !ev[i].text.is_empty())
                .unwrap_or(start);
            self.next_event[li] = (chosen + 1) % n + 1;
            return Some(ev[chosen].clone());
        }
        match eval_int(&l.prepared, &self.values, rng) {
            Some(Ok(k)) if (1..=n as i32).contains(&k) => return Some(ev[k as usize - 1].clone()),
            Some(Ok(_)) => return None,
            _ => {}
        }
        // `max(20, 2E) + 2` попыток: при E = 1 — 22.
        let tries = (2 * n).max(20) + 2;
        let mut last = 0;
        for _ in 0..tries {
            last = rng.below(n as u32) as usize;
            if !ev[last].text.is_empty() {
                return Some(ev[last].clone());
            }
        }
        // Непустое по кругу начиная с `i + 2`; непустых нет — само `i + 2`: картинка и звук у события без текста есть.
        let round = |k: usize| (last + 2 + k) % n;
        let i = (0..n).map(round).find(|&i| !ev[i].text.is_empty());
        Some(ev[i.unwrap_or(round(0))].clone())
    }

    /// Переход доступен: условие (итог 0 без ошибки — нет) и ограничения.
    fn available(&self, ti: usize, rng: &mut dyn TqRng) -> bool {
        let q = Arc::clone(&self.q);
        let t = &q.transitions[ti];
        if let Some(Ok(0)) = eval_int(&t.prepared, &self.values, rng) {
            return false;
        }
        t.changes.iter().all(|c| {
            let p = &q.params[c.param - 1];
            if !p.enabled {
                return true;
            }
            let v = self.values[c.param - 1];
            let (lo, hi) = p.safe_bounds();
            !((hi > i64::from(c.max) && v > c.max) || (lo < i64::from(c.min) && v < c.min))
                && c.values.passes(v, false)
                && c.multiples.passes(v, true)
        })
    }

    /// Отбор, группы, перемешивание и показ переходов локации.
    fn choose(&mut self, li: usize, rng: &mut dyn TqRng) -> Option<Step> {
        let q = Arc::clone(&self.q);
        let here = q.locations[li].id;
        let mut cands: Vec<(usize, bool)> = Vec::new();
        for (ti, t) in q.transitions.iter().enumerate() {
            if t.from != here || (t.limit > 0 && self.passes[ti] >= t.limit as u32) {
                continue;
            }
            let Some(to) = q.location(t.to) else {
                continue;
            };
            let lim = q.locations[to].limit;
            if lim > 0 && self.visits[to] >= lim as u32 {
                continue;
            }
            let av = self.available(ti, rng);
            if av || (t.always_show && !t.label.is_empty()) {
                cands.push((ti, av));
            }
        }
        let mut result: Vec<(usize, bool)> = Vec::new();
        while !cands.is_empty() {
            let first = cands.remove(0);
            let key = self.expand(&q.transitions[first.0].label, false, rng);
            let mut group = vec![first];
            let mut j = cands.len();
            while j > 0 {
                j -= 1;
                let c = cands[j];
                if self.expand(&q.transitions[c.0].label, false, rng) != key {
                    continue;
                }
                cands.remove(j);
                if c.1 || group.is_empty() {
                    group.push(c);
                    if group.len() > 1 && !group[0].1 {
                        group.remove(0);
                    }
                }
            }
            let pri = |c: &(usize, bool)| q.transitions[c.0].priority;
            if group.len() == 1 {
                if rng.unit() <= pri(&group[0]) {
                    result.push(group[0]);
                }
                continue;
            }
            let top = group.iter().map(pri).fold(f64::MIN, f64::max);
            let kept: Vec<(usize, bool)> = group
                .iter()
                .copied()
                .filter(|c| pri(c) > r24(0.01 * top))
                .collect();
            let pool = if kept.is_empty() { &group } else { &kept };
            // Сумма и доли — по 24 бита на действие.
            let sum = pool.iter().map(pri).fold(0.0, |s, p| r24(s + p));
            let mut r = r24(rng.unit() * sum);
            let mut pick = *pool.last().unwrap();
            for c in pool {
                if pri(c) > r {
                    pick = *c;
                    break;
                }
                r = r24(r - pri(c));
            }
            result.push(pick);
        }
        if result.is_empty() {
            self.stuck = true;
            return None;
        }
        if result.len() == 1 && q.transitions[result[0].0].label.is_empty() {
            return Some(Step::Pass(q.transitions[result[0].0].id));
        }
        let n = result.len() as u32;
        for _ in 0..2 * n {
            let a = rng.below(n) as usize;
            let b = rng.below(n) as usize;
            result.swap(a, b);
        }
        // Пузырёк по «порядку показа», устойчиво.
        for i in 0..result.len() {
            for j in 0..result.len().saturating_sub(1 + i) {
                if q.transitions[result[j].0].order > q.transitions[result[j + 1].0].order {
                    result.swap(j, j + 1);
                }
            }
        }
        for (ti, av) in result {
            let t = &q.transitions[ti];
            if t.label.is_empty() {
                continue;
            }
            let label = self.expand(&t.label, true, rng);
            self.out.push(if av {
                Action::Choice { label, id: t.id }
            } else {
                Action::Gray { label }
            });
        }
        self.te = false;
        None
    }

    /// Раскрытие текста; `color` — подстановки в `<clr>…<clrEnd>`.
    pub fn expand(&self, text: &str, color: bool, rng: &mut dyn TqRng) -> String {
        let mut left = EXPANSIONS;
        self.expand_in(text, color, rng, 0, &mut left)
    }

    /// Раскрытие на глубине `nest`; `left` — сколько строк показа ещё можно раскрыть. Строка параметра, которая ссылается
    /// сама на себя, иначе раскрывалась бы без конца; за пределом `[dN]` остаётся как есть.
    fn expand_in(
        &self,
        text: &str,
        color: bool,
        rng: &mut dyn TqRng,
        nest: u8,
        left: &mut u32,
    ) -> String {
        let q = Arc::clone(&self.q);
        let wrap = |s: String| {
            if color {
                format!("<clr>{s}<clrEnd>")
            } else {
                s
            }
        };
        // 1. `{выражение}`.
        let mut s = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(o) = rest.find('{') {
            s.push_str(&rest[..o]);
            let tail = &rest[o + 1..];
            let Some(c) = tail.find('}') else {
                s.push_str(&rest[o..]);
                rest = "";
                break;
            };
            let inner = &tail[..c];
            rest = &tail[c + 1..];
            if inner.is_empty() {
                continue;
            }
            match eval_int(&prepare_full(inner, 0), &self.values, rng) {
                Some(Ok(v)) => s.push_str(&wrap(v.to_string())),
                _ => {
                    s.push('{');
                    s.push_str(inner);
                }
            }
        }
        s.push_str(rest);
        // 2. Имена параметров.
        for (i, p) in q.params.iter().enumerate() {
            let name = trim(&p.name);
            if name.is_empty() {
                continue;
            }
            s = s
                .replace(&format!("[{name}]"), &format!("[p{}]", i + 1))
                .replace(&format!("[{name}:"), &format!("[d{}:", i + 1));
        }
        // 3. `[dN:выражение]`.
        let s = self.expand_d(&s, color, rng, nest, left);
        // 4. `[pN]` и `[dN]`.
        self.expand_refs(&s, color, rng, nest, left)
    }

    /// `[dN:выражение]` → строка показа параметра `N` для значения выражения (раскрыта снова); ошибка — `err`.
    fn expand_d(
        &self,
        s: &str,
        color: bool,
        rng: &mut dyn TqRng,
        nest: u8,
        left: &mut u32,
    ) -> String {
        let q = Arc::clone(&self.q);
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(o) = rest.find("[d") {
            out.push_str(&rest[..o]);
            let tail = &rest[o + 2..];
            let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.is_empty()
                || !tail[digits.len()..].starts_with(':')
                || nest >= NESTING
                || *left == 0
            {
                out.push_str("[d");
                rest = tail;
                continue;
            }
            let body = &tail[digits.len() + 1..];
            // Конец — парная `]` с учётом вложенных `[ ]`.
            let mut depth = 0i32;
            let mut end = None;
            for (k, ch) in body.char_indices() {
                match ch {
                    '[' => depth += 1,
                    ']' if depth == 0 => {
                        end = Some(k);
                        break;
                    }
                    ']' => depth -= 1,
                    _ => {}
                }
            }
            let Some(end) = end else {
                out.push_str(&rest[o..]);
                rest = "";
                break;
            };
            let expr = &body[..end];
            rest = &body[end + 1..];
            let n: usize = digits.parse().unwrap_or(0);
            let v = if (1..=q.params.len()).contains(&n) {
                eval_int(&prepare_full(expr, 1), &self.values, rng)
            } else {
                None
            };
            match v {
                Some(Ok(v)) => {
                    let line = self.show_line(n - 1, v);
                    *left = left.saturating_sub(1);
                    out.push_str(&self.expand_in(&line, color, rng, nest + 1, left));
                }
                _ => out.push_str("err"),
            }
        }
        out.push_str(rest);
        out
    }

    /// `[pN]` → значение, `[dN]` → строка показа текущего значения (раскрыта).
    fn expand_refs(
        &self,
        s: &str,
        color: bool,
        rng: &mut dyn TqRng,
        nest: u8,
        left: &mut u32,
    ) -> String {
        let q = Arc::clone(&self.q);
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(o) = rest.find('[') {
            out.push_str(&rest[..o]);
            let tail = &rest[o + 1..];
            let kind = tail.chars().next();
            let digits: String = tail
                .chars()
                .skip(1)
                .take_while(|c| c.is_ascii_digit())
                .collect();
            let n: usize = digits.parse().unwrap_or(0);
            let closed = tail
                .get(1 + digits.len()..)
                .is_some_and(|x| x.starts_with(']'));
            if !matches!(kind, Some('p' | 'd')) || n == 0 || n > q.params.len() || !closed {
                out.push('[');
                rest = tail;
                continue;
            }
            if kind == Some('d') && (nest >= NESTING || *left == 0) {
                out.push('[');
                rest = tail;
                continue;
            }
            rest = &tail[2 + digits.len()..];
            let v = self.values[n - 1];
            if kind == Some('p') {
                if color {
                    out.push_str(&format!("<clr>{v}<clrEnd>"));
                } else {
                    out.push_str(&v.to_string());
                }
            } else {
                let line = self.show_line(n - 1, v);
                *left = left.saturating_sub(1);
                out.push_str(&self.expand_in(&line, color, rng, nest + 1, left));
            }
        }
        out.push_str(rest);
        out
    }
}

/// Вычислить выражение текста (для проверок): полная подготовка с параметром по умолчанию 0.
pub fn eval_text(text: &str, values: &[i32], rng: &mut dyn TqRng) -> Option<i32> {
    match prepare_full(text, 0) {
        Prepared::Ok(p) => eval(&p, values, rng).ok().map(|v| to_int(&v, rng)),
        _ => None,
    }
}
