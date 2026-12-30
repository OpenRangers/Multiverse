//! Снаряд — ракета или торпеда: объект звезды, который живёт между
//! сутками. Здесь — сама запись и счёт без мира: параметры вида, курсы залпа, поворот, движение за шаг, задевание
//! круга отрезком пути. Пуск, полёт по шагам боя, попадание и перехват — [`crate::missiles`].
//!
//! Числа хранятся в `f32`, как в сейве; считается в `f64` с записью обратно в `f32`.

use crate::model::ShipId;
use serde::{Deserialize, Serialize};

/// Ракеты (3 в залпе), торпеда, ракеты (5 в залпе) — виды орудий.
pub const ROCKET3: u8 = 53;
pub const TORPEDO: u8 = 64;
pub const ROCKET5: u8 = 67;

/// Тиков полёта в первой фазе — за курсом пустившего.
pub const FOLLOW_TICKS: i32 = 200;
/// Наибольший поворот за тик во второй фазе, градусы.
pub const TURN_PER_TICK: f64 = 3.0;
/// Шаг скорости к наибольшей — за шаг суток.
pub const SPEED_STEP: f32 = 10.0;
/// Круги столкновений: снаряд и предмет, астероид — 10; корабль — 20.
pub const SMALL: f64 = 10.0;
pub const SHIP: f64 = 20.0;
/// Срок: после 1000 тиков.
pub const LIFE_TICKS: i32 = 1000;
/// Торпеда ищет новую цель в 700; побочный урон торпеды — всем в 100.
pub const TORPEDO_SEEK: f64 = 700.0;
pub const TORPEDO_SPLASH: f64 = 100.0;

/// Снаряд звезды: все поля записи, с микромодулем и спецмодулем орудия.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Missile {
    pub id: u32,
    /// Номер предмета-орудия, которым выпущен (возврат торпеды — ему).
    #[serde(default)]
    pub weapon: u32,
    pub kind: u8,
    /// Имя описания, если пущен своим орудием модов; у обычных пусто.
    #[serde(default, alias = "custom", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub tech: u8,
    /// Урон мин., макс. пустившего на момент пуска.
    #[serde(default)]
    pub damage: (i32, i32),
    /// Микромодуль и спецмодуль орудия на момент пуска; `EqModule` / `EqSpecial` скриптов работают и
    /// для ракеты в полёте.
    #[serde(default)]
    pub mm: Option<crate::model::ModRef>,
    #[serde(default)]
    pub special: Option<crate::model::ModRef>,
    pub x: f32,
    pub y: f32,
    /// Курс, градусы: 0 — «вверх» (−y), по часовой стрелке.
    pub heading: f32,
    /// «Поворот» — знак ±1, в полёте не используется.
    #[serde(default)]
    pub turn: f32,
    /// Пустивший (0 — нет).
    #[serde(default)]
    pub owner: ShipId,
    /// Цель и прежняя цель: вид и номер.
    #[serde(default)]
    pub target: (u8, u32),
    #[serde(default)]
    pub prev_target: (u8, u32),
    /// Номер выстрела в залпе.
    #[serde(default)]
    pub shot: u8,
    /// Тиков полёта.
    #[serde(default)]
    pub ticks: i32,
    /// Курс источника, скорость, наибольшая скорость.
    #[serde(default)]
    pub src_heading: f32,
    #[serde(default)]
    pub speed: f32,
    #[serde(default)]
    pub max_speed: f32,
    /// Последняя точка цели и квадрат расстояния до неё; при пуске — `(0, 0, 1e20)`
    /// ([`LAST_START`]).
    #[serde(default)]
    pub last: (f32, f32, f32),
}

impl Missile {
    /// Старт снаряда без пустившего: скорость — наибольшая, курс источника
    /// 0, тиков 1.
    pub(crate) fn start_free(&mut self) {
        self.speed = self.max_speed;
        self.src_heading = 0.0;
        self.turn = 0.0;
        self.ticks = 1;
    }

    /// Корабля `id` больше нет: ссылки на него — пусто.
    pub(crate) fn forget_ship(&mut self, id: ShipId) {
        if self.owner == id {
            self.owner = 0;
        }
        for t in [&mut self.target, &mut self.prev_target] {
            if *t == (crate::targets::TARGET_SHIP, id) {
                *t = (0, 0);
            }
        }
    }
}

pub const LAST_START: (f32, f32, f32) = (0.0, 0.0, 1e20);

/// Снарядов в одном выстреле вида: 3, 5, у торпеды 1.
pub fn per_shot(kind: u8) -> usize {
    let shots = match kind {
        ROCKET3 => 3,
        ROCKET5 => 5,
        _ => 1,
    };
    per_shot_with(&Default::default(), shots)
}
/// То же по числу выстрелов `n` обычного орудия (`Rocket3`, `Rocket5`) — с правилами мира.
pub(crate) fn per_shot_with(rules: &crate::balance::Projectiles, n: u8) -> usize {
    match n {
        3 => rules.triple,
        5 => rules.five,
        _ => n.into(),
    }
}

/// Курс снаряда с номером выстрела `s` в залпе вида с `c` снарядами: при `s > 0`
/// `h − 60/(c + 3) · ⌊(s + 1)/2⌋ · (+1 при нечётном s, −1 при чётном)`.
pub fn salvo_heading(h: f64, s: usize, c: usize) -> f64 {
    salvo_heading_with(&Default::default(), h, s, c)
}
pub(crate) fn salvo_heading_with(
    rules: &crate::balance::Projectiles,
    h: f64,
    s: usize,
    c: usize,
) -> f64 {
    if s == 0 {
        return h;
    }
    let step = rules.arc / (c as f64 + rules.shift) * s.div_ceil(2) as f64;
    let sign = if s % 2 == 1 { 1.0 } else { -1.0 };
    wrap(h - step * sign)
}

/// Курс в пределах `[0, 360)`.
pub fn wrap(h: f64) -> f64 {
    h.rem_euclid(360.0)
}

/// Курс на точку `to` из `from`: 0 — вверх (−y), по часовой стрелке.
pub fn bearing(from: (f64, f64), to: (f64, f64)) -> f64 {
    wrap((to.0 - from.0).atan2(-(to.1 - from.1)).to_degrees())
}

/// Поворот курса `h` к нужному `want` не больше чем на `max` градусов: разница в пределах `max` —
/// сразу на нужный, иначе на `max` в её сторону (по кратчайшей).
pub fn turn_to(h: f64, want: f64, max: f64) -> f64 {
    let d = (want - h + 540.0).rem_euclid(360.0) - 180.0;
    if d.abs() <= max {
        wrap(want)
    } else {
        wrap(h + max * d.signum())
    }
}

/// Сдвиг за шаг: `x += sin(курс) · v/200 · m`, `y −= cos(курс) · v/200 · m`.
pub fn advance(p: (f64, f64), h: f64, v: f64, m: f64) -> (f64, f64) {
    let r = h.to_radians();
    let d = v / 200.0 * m;
    (p.0 + r.sin() * d, p.1 - r.cos() * d)
}

/// Отрезок `a → b` задевает круг `(c, r)`: начало строго внутри или отрезок пересекает окружность; касание не
/// считается.
pub fn crosses(a: (f64, f64), b: (f64, f64), c: (f64, f64), r: f64) -> bool {
    let (fx, fy) = (a.0 - c.0, a.1 - c.1);
    let rr = r * r;
    let c0 = fx * fx + fy * fy - rr;
    if c0 < 0.0 {
        return true;
    }
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let qa = dx * dx + dy * dy;
    if qa == 0.0 {
        return false;
    }
    let qb = 2.0 * (fx * dx + fy * dy);
    let disc = qb * qb - 4.0 * qa * c0;
    if disc <= 0.0 {
        return false;
    }
    let sq = disc.sqrt();
    let (t1, t2) = ((-qb - sq) / (2.0 * qa), (-qb + sq) / (2.0 * qa));
    (0.0..=1.0).contains(&t1) || (0.0..=1.0).contains(&t2)
}

/// Фаза 1 с пустившим: `Δ = курс пустившего − курс источника` уменьшается по модулю на `(0,1·s + 0,1)·m` (может
/// перейти через ноль), затем ограничивается `±0,5·m`. Возвращает новый курс снаряда.
pub fn follow(h: f64, launcher: f64, src: f64, shot: u8, m: f64) -> f64 {
    follow_with(&Default::default(), h, launcher, src, shot, m)
}
pub(crate) fn follow_with(
    rules: &crate::balance::Projectiles,
    h: f64,
    launcher: f64,
    src: f64,
    shot: u8,
    m: f64,
) -> f64 {
    let mut d = launcher - src;
    let cut = (rules.cut * f64::from(shot) + rules.initial) * m;
    // К нулю, только если `Δ ≠ 0`: курс пустившего не менялся — поправки нет.
    if d > 0.0 {
        d -= cut;
    } else if d < 0.0 {
        d += cut;
    }
    let lim = rules.limit * m;
    wrap(h + d.clamp(-lim, lim))
}

/// Скорость к наибольшей: ближе 10 — сразу наибольшая, иначе ±10 за шаг.
pub fn speed_to(v: f32, max: f32) -> f32 {
    speed_to_with(&Default::default(), v, max)
}
pub(crate) fn speed_to_with(rules: &crate::balance::Projectiles, v: f32, max: f32) -> f32 {
    if (v - max).abs() <= rules.speed as f32 {
        max
    } else if v < max {
        v + rules.speed as f32
    } else {
        v - rules.speed as f32
    }
}

pub fn overshoot_steps(v: f32) -> i32 {
    overshoot_steps_with(&Default::default(), v)
}
pub(crate) fn overshoot_steps_with(rules: &crate::balance::Projectiles, v: f32) -> i32 {
    let lo = (f64::from(v) / rules.short).round_ties_even() as i32;
    let hi = (f64::from(v) / rules.long).round_ties_even() as i32;
    (lo + hi) / 2
}
