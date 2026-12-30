//! Плёнка суток в непрерывных ходах: растяжка на срок суток и дробный кадр движения.
//!
//! Плёнка суток своей скоростью короче срока суток ползунка —
//! её часы замедляются в [`stretch`] раз, чтобы корабли, снаряды и ракеты шли равномерно весь срок, без остановки на
//! границе суток. Кадр плёнки при этом держится дольше (при сутках 30 с — около 150 мс), поэтому движение берётся
//! между соседними кадрами по доле тика ([`sample`], [`track_at`]). Собственные анимации эффектов идут с обычной
//! скоростью от своего растянутого момента — их возраст пересчитывает [`anim_tick`].

use mv_film::{FRAMES, Film, MissileTrack, Pose, ShipTrack};

/// Скачок за кадр дальше этого — перенос (возрождённый астероид, выход из гипера): между кадрами не тянуть.
const JUMP: f32 = 200.0;

/// На старом хабе в DayResult ещё нет общего времени плёнки. На быстрых
/// режимах оцениваем его по интервалам прихода суток, а не по интервалам
/// показа (те уже зависят от растяжки). При паузе и смене темпа выборка
/// начинается заново. Долгое ожидание скрипта не считается длиной плёнки.
#[derive(Default)]
pub(super) struct Cadence {
    previous: Option<i64>,
    samples: std::collections::VecDeque<u64>,
}

impl Cadence {
    pub(super) fn observe(&mut self, now: i64, longest: u64) -> u64 {
        if let Some(prev) = self.previous.replace(now) {
            let ms = (now - prev).max(0) as u64;
            if (500..=longest + 200).contains(&ms) {
                if self.samples.len() == 5 {
                    self.samples.pop_front();
                }
                self.samples.push_back(ms);
            }
        }
        let mut samples = self.samples.iter().copied().collect::<Vec<_>>();
        samples.sort_unstable();
        samples
            .get(samples.len() / 2)
            .map_or(0, |ms| ((ms + 50) / 100 * 100).min(longest))
    }
}

/// Устранить накопленное опоздание после длинной передачи. Вычитаем из
/// растяжки только лишнее ожидание в очереди сверх запаса сервера. Плёнка
/// сохраняет все кадры и не идёт быстрее естественного темпа.
pub(super) fn period(speed: mv_proto::DaySpeed, shared: u64, held_ms: u64) -> u64 {
    let requested = if speed.max { 0 } else { speed.ms };
    requested
        .max(shared)
        .saturating_sub(held_ms.saturating_sub(100))
}

/// Во сколько раз растянуть плёнку длиной `natural_ms` (своей скоростью), чтобы она шла срок суток `period_ms`. Срок
/// короче плёнки — без растяжки (как «Макс»).
pub fn stretch(period_ms: u64, natural_ms: f64) -> f64 {
    if natural_ms <= 0.0 {
        return 1.0;
    }
    (period_ms as f64 / natural_ms).max(1.0)
}

/// Тик с долей: `el` — мс своей плёнки, `n` — целый тик на `el`, `tick_at(k)` — мс начала тика `k`.
pub fn tick_frac(el: f64, n: u32, tick_at: impl Fn(u32) -> f64) -> f64 {
    let (t0, t1) = (tick_at(n), tick_at(n + 1));
    let f = if t1 > t0 {
        ((el - t0) / (t1 - t0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    f64::from(n) + f
}

/// Тик собственной анимации эффекта, начатого на тике `start`, при тике плёнки `tick_f` (с долей) и растяжке `k`: от
/// растянутого момента начала — с обычной скоростью. До начала и без растяжки — тик плёнки `t`.
pub fn anim_tick(start: u32, t: u32, tick_f: f64, k: f64) -> u32 {
    if k <= 1.0 || t < start {
        return t;
    }
    start + ((tick_f - f64::from(start)).max(0.0) * k) as u32
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let d = (b - a + 540.0).rem_euclid(360.0) - 180.0;
    a + d * t
}

/// Между положениями `a` (кадр `n`) и `b` (кадр `n + 1`) на доле `t`; скачок — `a`.
fn lerp(a: Pose, b: Pose, t: f32) -> Pose {
    if (b.x - a.x).hypot(b.y - a.y) > JUMP {
        return a;
    }
    Pose {
        id: a.id,
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
        angle: lerp_angle(a.angle, b.angle, t),
    }
}

/// Положения кадра `n` с долей `t` к кадру `n + 1` — по номеру объекта; нет в `b` — как в `a`.
fn lerp_all(a: Vec<Pose>, b: &[Pose], t: f32) -> Vec<Pose> {
    a.into_iter()
        .map(|p| match b.iter().find(|q| q.id == p.id) {
            Some(&q) => lerp(p, q, t),
            None => p,
        })
        .collect()
}

/// Целый кадр и доля дробного кадра `f` (не дальше последнего).
fn split(f: f32) -> (u16, f32) {
    let f = f.clamp(0.0, f32::from(FRAMES - 1));
    let n = f.floor();
    (n as u16, f - n)
}

/// Планеты и видимые корабли в дробном кадре `f`.
pub fn sample(film: &Film, f: f32) -> (Vec<Pose>, Vec<Pose>) {
    let (n, t) = split(f);
    let (pa, sa) = film.sample(n);
    if t == 0.0 || n + 1 >= FRAMES {
        return (pa, sa);
    }
    let (pb, sb) = film.sample(n + 1);
    (lerp_all(pa, &pb, t), lerp_all(sa, &sb, t))
}

/// Астероиды в дробном кадре `f`.
pub fn asteroids(film: &Film, f: f32) -> Vec<Pose> {
    let (n, t) = split(f);
    let a = film.sample_asteroids(n);
    if t == 0.0 || n + 1 >= FRAMES {
        return a;
    }
    lerp_all(a, &film.sample_asteroids(n + 1), t)
}

/// Корабль плёнки в дробном кадре `f` (в пределах его видимости).
pub fn track_at(track: &ShipTrack, f: f32) -> Option<Pose> {
    let (n, t) = split(f);
    let n = n.clamp(track.from, track.to);
    let a = track.at(n)?;
    match track.at(n + 1).filter(|_| t > 0.0 && n < track.to) {
        Some(b) => Some(lerp(a, b, t)),
        None => Some(a),
    }
}

/// Ракета в дробном кадре `f`; `None` — её нет в кадре.
pub fn missile_at(m: &MissileTrack, f: f32) -> Option<Pose> {
    let (n, t) = split(f);
    let a = m.at(n)?;
    match m.at(n + 1).filter(|_| t > 0.0) {
        Some(b) => Some(lerp(a, b, t)),
        None => Some(a),
    }
}
