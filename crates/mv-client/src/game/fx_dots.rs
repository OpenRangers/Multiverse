//! Рисунок выстрела точками: по каждому виду — своя небольшая функция.
//!
//! Рамка «вдоль выстрела»: `y` — от источника к цели (`0…L`), `x` — поперёк. Точка — один пиксель с прозрачностью
//! (у части видов шире). Палитра — цвета `Color0…N` блока `Data.SE.Weapon.<n>.Palettes.<p>`. Второй слой частиц
//! (точные скорости, затухание, искры) — `fx_particles`; здесь — разбор по видам, запасная
//! молния, блок `Nine` и анимации `.gai`.

use super::fx_particles;
use mv_core::Rng;

/// Точка рисунка в рамке выстрела.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    pub x: f32,
    pub y: f32,
    /// Цвет и прозрачность 0…1.
    pub c: [f32; 4],
    /// Сторона квадрата точки, пиксели.
    pub s: f32,
    /// Сдвиг по горизонтали экрана после поворота и масштаба.
    pub screen_dx: f32,
    pub screen_dy: f32,
}

/// Что видно у выстрела блока `n` в возрасте `age` тиков при длине `l`.
pub struct Ctx<'a> {
    pub age: u32,
    pub l: f32,
    pub pal: &'a [[f32; 3]],
    pub seed: u32,
}

impl Ctx<'_> {
    /// Цвет `i` палитры (по кругу); палитры нет — белый.
    pub(super) fn col(&self, i: usize) -> [f32; 3] {
        if self.pal.is_empty() {
            [1.0; 3]
        } else {
            self.pal[i % self.pal.len()]
        }
    }

    /// Градиент по цветам `lo…lo+n−1` с фазой `ph`: смесь соседних, за последним — снова первый.
    pub(super) fn grad(&self, lo: usize, n: usize, ph: f32) -> [f32; 3] {
        let n = n.max(1);
        let f = ph.rem_euclid(n as f32);
        let i = f.floor() as usize;
        let k = f - f.floor();
        let (a, b) = (self.col(lo + i % n), self.col(lo + (i + 1) % n));
        [
            a[0] + (b[0] - a[0]) * k,
            a[1] + (b[1] - a[1]) * k,
            a[2] + (b[2] - a[2]) * k,
        ]
    }
}

fn dot(out: &mut Vec<Dot>, x: f32, y: f32, c: [f32; 3], a: f32, s: f32) {
    if a > 0.004 {
        out.push(Dot {
            x,
            y,
            c: [c[0], c[1], c[2], a.min(1.0)],
            s,
            screen_dx: 0.0,
            screen_dy: 0.,
        });
    }
}

/// Частицы в рамке момента выстрела при движении цели.
pub(super) fn scale_particles(n: u8, ratio: f32, dots: &mut [Dot]) {
    for d in dots {
        d.y *= ratio;
        if matches!(n, 0 | 16) {
            d.x *= ratio;
        }
    }
}

/// Все точки выстрела блока `n`.
pub fn dots(n: u8, cx: &Ctx, direction: (f32, f32), out: &mut Vec<Dot>) {
    match n {
        // Второй слой частиц — `fx_particles`.
        0 => fx_particles::spiral(cx, out),
        1 => fx_particles::tracers(cx, out),
        2 => fx_particles::flicker(cx, out),
        4 => fx_particles::chevrons(cx, out),
        5 => fx_particles::phaser(cx, out),
        6 => fx_particles::arcs(cx, out),
        7 => fx_particles::crescent57(cx, out),
        9 => fx_particles::layers(cx, out),
        10 => fx_particles::disintegrator(cx, out),
        11 => fx_particles::turbo(cx, out),
        12 => fx_particles::crescent62(cx, out),

        16 => fx_particles::broken(cx, out),
        // 58, 63 — только анимация; прочие (53, 64, 67 и виды вне таблицы) — запасной эффект-молния.
        8 | 13 => {}
        _ => fallback(cx, direction, out),
    }
}

/// Запасной эффект — молния, 60 тиков, свои цвета (палитра вида не нужна). У цели все 60 тиков —
/// четыре неподвижных ромба светлых точек `|x| + |y| ≤ 8` с центрами `(−6, −6)`, `(6, 0)`, `(0, 6)`, `(−6, 1)`;
/// первые 20 тиков — ломаная от стрелка, каждый кадр заново: узлы через `s = D div 4` (1…32) со сдвигом `[−5, 5]`,
/// отрезки тёмные с прозрачностью `p · 191 div D + 64`, последний до цели — светлый, к каждому — светлый блик со
/// сдвигом вверх или влево. Узлы и ромбы строятся по осям изображения, затем переводятся в рамку выстрела.
fn fallback(cx: &Ctx, direction: (f32, f32), out: &mut Vec<Dot>) {
    const LIGHT: [f32; 3] = [0.9, 0.7, 1.0];
    const DARK: [f32; 3] = [0.25, 0.15, 0.6];
    if cx.age >= 60 {
        return;
    }
    let (dx, dy) = direction;
    let end = (dx * cx.l, dy * cx.l);
    let beam = |x: f32, y: f32| (-dy * x + dx * y, dx * x + dy * y);
    for (ox, oy) in [(-6i32, -6i32), (6, 0), (0, 6), (-6, 1)] {
        for x in -8i32..=8 {
            let w = 8 - x.abs();
            for y in -w..=w {
                let (across, along) = beam((ox + x) as f32, (oy + y) as f32);
                dot(out, across, cx.l + along, LIGHT, 1.0, 1.0);
            }
        }
    }
    if cx.age >= 20 {
        return;
    }
    let d = (end.0.abs().max(end.1.abs()).round() as i32).max(1);
    let offset = if dx.abs() > dy.abs() {
        (0.0, -1.0)
    } else {
        (-1.0, 0.0)
    };
    let step = (d / 4).clamp(1, 32);
    let mut rng = Rng::new(cx.seed ^ cx.age.wrapping_mul(0x9E37_79B9));
    let mut a = (0.0f32, 0.0f32);
    let mut p = step;
    loop {
        let last = p >= d;
        let (b, c, al) = if last {
            (end, LIGHT, 1.0)
        } else {
            let (jx, jy) = (rng.range(-5, 5) as f32, rng.range(-5, 5) as f32);
            let t = p as f32 / d as f32;
            (
                (end.0 * t + jx, end.1 * t + jy),
                DARK,
                (p * 191 / d + 64) as f32 / 255.0,
            )
        };
        let first = out.len();
        line(out, a, b, c, al);
        line(
            out,
            (a.0 + offset.0, a.1 + offset.1),
            (b.0 + offset.0, b.1 + offset.1),
            LIGHT,
            al,
        );
        for d in &mut out[first..] {
            (d.x, d.y) = beam(d.x, d.y);
        }
        if last {
            break;
        }
        a = b;
        p += step;
    }
}

fn line(out: &mut Vec<Dot>, a: (f32, f32), b: (f32, f32), c: [f32; 3], alpha: f32) {
    let steep = (b.1 - a.1).abs() > (b.0 - a.0).abs();
    let axes = |(x, y)| if steep { (y, x) } else { (x, y) };
    let (x0, y0) = axes(a);
    let (x1, y1) = axes(b);
    let steps = (x1.round() - x0.round()).abs() as u32;
    if steps == 0 {
        dot(out, a.0.round(), a.1.round(), c, alpha, 1.0);
        return;
    }
    let slope = (y1 - y0) / (x1 - x0);
    for i in 0..steps {
        let x = x0.round() + (x1 - x0).signum() * i as f32;
        let y = y0 + slope * (x - x0);
        let lo = y.floor();
        for (row, coverage) in [(lo, 1.0 - (y - lo)), (lo + 1.0, y - lo)] {
            let (sx, sy) = axes((x, row));
            dot(out, sx, sy, c, alpha * coverage, 1.0);
        }
    }
}

pub(super) const PD_LIFE: u32 = 25;

/// Турель ПРО. Из начальных позиций можно сразу получить
/// число тиков после выхода из-за стрелка. При движении сжимается только ось y.
pub(super) fn pd_turret(cx: &Ctx, scale: f32, out: &mut Vec<Dot>) {
    if cx.age >= PD_LIFE {
        return;
    }
    let v = (cx.l + 288.) / PD_LIFE as f32;
    let ticks = (cx.age + 1) as f32;
    for i in 0..8 {
        for k in 0..6 {
            let back = (288 - 36 * i - k) as f32;
            let y = ticks * v - back;
            if !(0. < y && y < cx.l) {
                continue;
            }
            let alpha = (ticks - (back / v).floor()) * 36. / 255.;
            for x in [-4., -3., 3., 4.] {
                dot(out, x, y * scale, [1., 0.6, 0.6], alpha, 1.);
            }
        }
    }
}

/// Тик, на котором у блока `Nine` появляются «звёздочки»; до него ничего не видно.
pub const NINE_BORN: u32 = 31;
/// Сколько живёт снаряд блока `Nine`, тиков.
pub const NINE_LIFE: u32 = 90;

/// Точка «звёздочки» `Nine`: положение в рамке, скорость за тик, непрозрачность 0…255, стадия и счётчик тиков в ней.
struct NinePt {
    x: f32,
    y: f32,
    v: (f32, f32),
    a: f32,
    wait: i32,
    stage: u8,
    ticks: u32,
}

/// Блок `Nine`: побочное попадание вида 58, ветка от цели основного выстрела (`y = 0`) к задетому
/// кораблю (`y = L`). На тике 31 — пять «звёздочек» по 24 точки (кресты по диагоналям длиной 3 и они же со сдвигом
/// `+1` по `x`) в случайных точках ±16 у начала ветки. С тика 32 каждую точку ведёт её стадия: ожидание (6 тиков,
/// при задержке меньше 5 непрозрачность +50 за тик), полёт (скорость `(−x₀/50, (L−24)/30)`, к оси и вдоль неё), за
/// `L − 12` — разлёт (скорость `[6, 24]/10` под случайным углом, ×0,99 за тик; после 6 тиков непрозрачность −10 за
/// тик, пока больше 11). Состояние на тике `age` считается заново от тика 31 — по зерну выстрела оно всегда то же.
/// Случайность интерфейсная, не мира.
pub fn nine(cx: &Ctx, out: &mut Vec<Dot>) {
    if cx.age < NINE_BORN || cx.age >= NINE_LIFE {
        return;
    }
    let mut rng = Rng::new(cx.seed);
    let mut pts: Vec<NinePt> = Vec::with_capacity(5 * 24);
    for _ in 0..5 {
        let (px, py) = (rng.range(-16, 16) as f32, rng.range(-16, 16) as f32);
        let wait = rng.range(5, 6);
        for shift in [0.0, 1.0] {
            for (sx, sy) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                for j in 0..3 {
                    let j = j as f32;
                    pts.push(NinePt {
                        x: px + sx * j + shift,
                        y: py + sy * j,
                        v: (0.0, 0.0),
                        a: 0.0,
                        wait,
                        stage: 0,
                        ticks: 0,
                    });
                }
            }
        }
    }
    let l = cx.l.max(1.0);
    for _ in NINE_BORN + 1..=cx.age {
        for p in &mut pts {
            match p.stage {
                0 => {
                    p.wait -= 1;
                    if p.wait < 5 {
                        p.a = (p.a + 50.0).min(255.0);
                    }
                    p.ticks += 1;
                    if p.ticks >= 6 {
                        p.stage = 1;
                        p.ticks = 0;
                        p.v = (-p.x / 50.0, (l - 24.0) / 30.0);
                    }
                }
                1 => {
                    p.x += p.v.0;
                    p.y += p.v.1;
                    if p.y > l - 12.0 {
                        let sp = rng.range(6, 24) as f32 / 10.0;
                        let ang = (rng.range(0, 360) as f32).to_radians();
                        p.v = (sp * ang.cos(), sp * ang.sin());
                        p.stage = 2;
                        p.ticks = 0;
                    }
                }
                _ => {
                    p.x += p.v.0;
                    p.y += p.v.1;
                    p.v = (p.v.0 * 0.99, p.v.1 * 0.99);
                    p.ticks += 1;
                    if p.ticks > 6 && p.a > 11.0 {
                        p.a -= 10.0;
                    }
                }
            }
        }
    }
    for p in &pts {
        dot(out, p.x.round(), p.y.round(), cx.col(0), p.a / 255.0, 1.0);
    }
}

/// Анимация выстрела `.gai`: где и какой кадр. `None` — у вида нет анимации или она кончилась.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AnimAt {
    /// На оси выстрела в точке `y` рамки; кадр — по задержкам `.gai` от начала эффекта.
    Along(f32),
    /// У цели, кадр по номеру.
    Target(u32),
    /// На стрелке, кадр по номеру.
    Source(u32),
}

/// 58: `W09…` летит от 24 пикселей за источником до цели за 30 тиков; 59: `W10…` у цели по кадру за 2 тика
/// (53 кадра); 63: `W14` на стрелке по кадру за тик (83); 66: `W17` у цели по кадру за 2 тика (28).
/// `frames` — сколько кадров в анимации палитры.
pub fn anim(n: u8, age: u32, l: f32, frames: u32) -> Option<AnimAt> {
    let last = |vanilla| if frames > 0 { frames } else { vanilla };
    match n {
        8 => Some(AnimAt::Along(
            -24.0 + (l + 24.0) * (age as f32 / 30.0).min(1.0),
        )),
        9 => (age / 2 < last(53)).then_some(AnimAt::Target(age / 2)),
        13 => (age < last(83)).then_some(AnimAt::Source(age)),
        16 => (age / 2 < last(28)).then_some(AnimAt::Target(age / 2)),
        _ => None,
    }
}
