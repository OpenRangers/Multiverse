//! Часы эффектов экрана системы.
//!
//! Плёнка суток даёт сцене и эффектам по такту на шаг. После последнего шага, между сутками, такты даёт таймер карты —
//! 18 мс при любой скорости плёнки, и эффект получает по два: как запись хвоста и в обходе сцены. Кадры вспышек идут
//! своими мс, поэтому такт эффекта переводится в мс его начала.

use mv_film::{FRAMES, act_tick_at, act_tick_ms, act_tick_of};
use std::borrow::Cow;
use std::sync::Arc;

/// Таймер карты между сутками, мс.
const REST_MS: f64 = 18.0;
/// Последний шаг плёнки суток.
const LAST: u32 = FRAMES as u32 - 1;

/// Часы одних суток: длина тика плёнки и что идёт после неё.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayClock {
    pub act: [u8; 2],
    pub speed: u8,
    /// Масштаб времени плёнки (`film_ms` сервера / 2500).
    pub scale: f64,
    /// Режим приказов между сутками; нет — после плёнки такты идут её темпом (непрерывные ходы, повтор, своя гибель).
    pub rest: bool,
}

impl DayClock {
    fn at(&self, n: u32) -> f64 {
        act_tick_at(self.act[0], self.act[1], self.speed, n)
    }

    /// Последняя длина тика плёнки, мс показа.
    pub fn last_tick(&self) -> f64 {
        act_tick_ms(self.act[1], self.speed).round().max(1.0) * self.scale
    }

    /// Такт сцены через `el` мс плёнки (без масштаба): до 200 — шаг плёнки, дальше — такты карты.
    pub fn tick(&self, el: f64) -> u32 {
        if self.rest {
            let end = self.at(LAST);
            if el >= end {
                let more = ((el - end) * self.scale / REST_MS).clamp(0.0, f64::from(u32::MAX / 4));
                return LAST + more as u32;
            }
        }
        act_tick_of(self.act[0], self.act[1], self.speed, el)
    }

    /// Такт эффектов при такте сцены `tick`: между сутками — два за один.
    pub fn fx_tick(&self, tick: u32) -> u32 {
        if self.rest && tick > LAST {
            LAST + 2 * (tick - LAST)
        } else {
            tick
        }
    }

    /// Мс показа от начала суток до начала такта эффектов `t`.
    pub fn ms(&self, t: u32) -> f64 {
        if t <= LAST {
            return self.at(t) * self.scale;
        }
        let step = if self.rest {
            REST_MS / 2.0
        } else {
            self.last_tick()
        };
        self.at(LAST) * self.scale + f64::from(t - LAST) * step
    }
}

/// Такты, прожитые эффектом, пока часы суток стояли: пауза повтора посреди записи, у эффекта
/// скрипта вне плёнки — пауза партии.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lead {
    /// Такт эффекта, на котором встали часы (первая из пауз).
    at: u32,
    n: u32,
    /// Из них прошло после последнего разбора звуков.
    fresh: u32,
}

impl Lead {
    /// Часы стоят, эффект на такте `at` прожил ещё `n` тактов.
    pub fn add(&mut self, at: u32, n: u32) {
        if self.n == 0 {
            self.at = at;
        }
        self.n += n;
        self.fresh += n;
    }

    pub fn n(&self) -> u32 {
        self.n
    }

    pub fn fresh(&self) -> bool {
        self.fresh > 0
    }

    /// Звуки до этого мига разобраны.
    pub fn heard(&mut self) {
        self.fresh = 0;
    }

    /// Пришёлся ли такт эффекта `start` на ещё не разобранные: часы суток прошли `from..=t` (`from = t + 1` — стоят).
    pub fn rings(&self, start: u32, from: u32, t: u32) -> bool {
        (from + self.n - self.fresh..=t + self.n).contains(&start)
    }
}

/// Запись вспышки: задержка в тактах, жизнь после неё — в тактах (`LifeTime` или кадры × `AnimTakt`) и мс картинки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlashEntry {
    pub skip: u32,
    pub life: u32,
    pub ms: f64,
}

/// Набор вспышки: за сколько тактов до конца снаряда начинается и записи, которые живут дольше всех.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlashLife {
    pub left: u32,
    pub entries: Vec<FlashEntry>,
}

pub fn default_flash() -> Vec<FlashLife> {
    let set = |left, list: &[(u32, u32)]| FlashLife {
        left,
        entries: list
            .iter()
            .map(|&(skip, frames)| FlashEntry {
                skip,
                life: frames * 5,
                ms: f64::from(frames) * 50.0,
            })
            .collect(),
    };
    vec![
        set(30, &[(0, 22), (20, 14)]),
        set(50, &[(40, 25)]),
        set(50, &[(0, 25)]),
        set(50, &[(30, 41)]),
        set(50, &[(30, 31)]),
    ]
}

/// Прожитое эффектом до нынешних суток: мс начала каждого его такта; пусто — эффект нынешних суток.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Past(Vec<f64>);

impl Past {
    pub fn elapsed(&self) -> u32 {
        self.0.len().saturating_sub(1) as u32
    }

    /// Сутки кончились на такте `t` часов `day`.
    pub fn add(&mut self, day: &DayClock, t: u32) {
        let base = self.0.last().copied().unwrap_or(0.0);
        let from = u32::from(!self.0.is_empty());
        self.0.extend((from..=t).map(|k| base + day.ms(k)));
    }
}

/// Часы эффекта: прожитое, нынешние сутки и наборы вспышек.
#[derive(Clone, Debug, PartialEq)]
pub struct FxClock {
    past: Past,
    day: DayClock,
    flash: Arc<Vec<FlashLife>>,
    lead: Lead,
}

impl FxClock {
    pub fn new(past: Past, day: DayClock, flash: Arc<Vec<FlashLife>>) -> Self {
        Self {
            past,
            day,
            flash,
            lead: Lead::default(),
        }
    }

    pub fn with(&self, lead: Lead) -> Cow<'_, Self> {
        if lead == self.lead {
            Cow::Borrowed(self)
        } else {
            Cow::Owned(Self {
                lead,
                ..self.clone()
            })
        }
    }

    /// Мс показа до начала такта `t`.
    pub fn ms(&self, t: u32) -> f64 {
        let idle = t.saturating_sub(self.lead.at).min(self.lead.n);
        let t = t - idle;
        f64::from(idle) * REST_MS + self.day_ms(t)
    }

    fn day_ms(&self, t: u32) -> f64 {
        match self.past.0.get(t as usize) {
            Some(&ms) => ms,
            None => {
                self.past.0.last().copied().unwrap_or(0.0)
                    + self.day.ms(t - self.past.elapsed().min(t))
            }
        }
    }

    pub fn left(&self, set: u8) -> Option<u32> {
        Some(self.flash.get(usize::from(set).checked_sub(1)?)?.left)
    }

    /// Такт, на котором снята последняя запись набора `set`, начатого на такте `from`.
    pub fn flash_end(&self, set: u8, from: u32) -> Option<u32> {
        let set = self.flash.get(usize::from(set).checked_sub(1)?)?;
        set.entries
            .iter()
            .map(|e| {
                let start = from + e.skip;
                let stop = self.ms(start) + e.ms;
                let (mut lo, mut hi) = (0, e.life);
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    if self.ms(start + mid) >= stop {
                        hi = mid;
                    } else {
                        lo = mid + 1;
                    }
                }
                start + lo
            })
            .max()
    }
}
