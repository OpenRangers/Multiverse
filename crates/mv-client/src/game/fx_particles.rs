//! Второй слой частиц выстрела: виды 50, 51, 52, 54, 56, 66 и 55,
//! 57, 59, 60, 61, 62, 65.
//!
//! Виды 51 и 56 идут по тактам плёнки с общим пулом для каждого вида.
//! В остальных эффектах кадр восстанавливается по возрасту и зерну выстрела.
//! Все случайности локальны для графики и не трогают генератор мира.

use super::fx_dots::{Ctx, Dot};
use mv_core::Rng;
use std::f32::consts::PI;

/// Круговой пул вида: 128 чисел `Random(100)`.
#[derive(Clone)]
struct Pool {
    v: [u8; 128],
    i: usize,
}

impl Pool {
    fn new(r: &mut Rng) -> Self {
        Self {
            v: std::array::from_fn(|_| r.below(100) as u8),
            i: 0,
        }
    }

    fn next(&mut self) -> f32 {
        self.i = (self.i + 1) % 128;
        f32::from(self.v[self.i])
    }
}

/// `Random(n)`: целое `0…n−1`.
fn rnd(r: &mut Rng, n: u32) -> f32 {
    r.below(n) as f32
}

/// Частица: место в рамке, скорость, прозрачность 0…255, цвет.
#[derive(Clone, Copy, Debug)]
struct P {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    a: f32,
    c: [f32; 3],
}

/// Точка частицы (двойная — ещё одна левее на пиксель).
fn put(out: &mut Vec<Dot>, p: &P, double: bool) {
    let a = (p.a / 255.0).min(1.0);
    if a <= 0.004 {
        return;
    }
    let c = [p.c[0], p.c[1], p.c[2], a];
    let first = Dot {
        x: p.x,
        y: p.y,
        c,
        s: 1.0,
        screen_dx: 0.0,
        screen_dy: 0.,
    };
    out.push(first);
    if double {
        out.push(Dot {
            screen_dx: -1.0,
            ..first
        });
    }
}

/// «Искра у цели» (50, 51): угол `Random(16)·π/8`, скорость `(50 + Random(50))/50`; растёт на `step`, пока `α ≤ 245`,
/// затем гаснет по 26.
#[derive(Clone, Copy, Debug)]
struct Spark {
    p: P,
    up: bool,
}

fn spark(r: &mut Rng, x: f32, y: f32, c: [f32; 3], a: f32) -> Spark {
    let ang = rnd(r, 16) * PI / 8.0;
    let sp = (50.0 + rnd(r, 50)) / 50.0;
    Spark {
        p: P {
            x,
            y,
            vx: ang.sin() * sp,
            vy: ang.cos() * sp,
            a,
            c,
        },
        up: true,
    }
}

/// Шаг искры; `false` — погасла.
fn spark_tick(s: &mut Spark, step: f32) -> bool {
    s.p.x += s.p.vx;
    s.p.y += s.p.vy;
    s.p.vx *= 0.95;
    s.p.vy *= 0.95;
    if s.up && s.p.a <= 245.0 {
        s.p.a = f32::from((s.p.a as u8).wrapping_add(step as u8));
        return true;
    }
    s.up = false;
    s.p.a -= 26.0;
    s.p.a >= 26.0
}

/// Прозрачность у источника у 51 и 56: `255·y >> 5` при `y < 32`, иначе 255.
fn ramp32(y: f32) -> f32 {
    if y < 32.0 {
        ((255.0 * y.max(0.0)) as i32 >> 5) as f32
    } else {
        255.0
    }
}

/// Скорость трасс 51 и 56: 4,1, а если так дольше 38 тиков — `D / 38`.
fn tracer_speed(d: f32) -> f32 {
    if d / 4.1 > 38.0 { d / 38.0 } else { 4.1 }
}

/// След 51 и 56 (частица и тик рождения): тик после рождения пропускает, затем `x += vx`, `y += vy`, `vy × 0,95`,
/// `α −= 9` (меньше 15 — гаснет); с пулом `< 14` рождает следующую.
fn trail_tick(trail: &mut Vec<(P, u32)>, pool: &mut Pool, r: &mut Rng, t: u32) {
    let mut born = Vec::new();
    trail.retain_mut(|(p, b)| {
        if *b + 1 >= t {
            return true;
        }
        p.x += p.vx;
        p.y += p.vy;
        p.vy *= 0.95;
        p.a -= 9.0;
        if p.a < 15.0 {
            return false;
        }
        if pool.next() < 14.0 {
            let dx = pool.next() / 400.0 - 0.125;
            let a = (p.a + rnd(r, 60) - 32.0).clamp(0.0, 255.0);
            born.push((
                P {
                    x: p.x + dx,
                    vx: dx + p.vx,
                    vy: 0.7 * p.vy,
                    a,
                    ..*p
                },
                t,
            ));
        }
        true
    });
    trail.extend(born);
}

/// Вид 50 — спираль: три нити `x = W·sin(10°·i + φ)` по точке на пиксель, бегут к цели по 10 за тик, `α` растёт по 4;
/// ушедшая за `D` даёт искру и переносится к стрелку с `α = 0`. Нити исчезают, когда осталось меньше `3T div 5` тиков.
pub fn spiral(cx: &Ctx, out: &mut Vec<Dot>) {
    const T: u32 = 40;
    const W: f32 = 2.0;
    let d = cx.l.floor().max(1.0);
    let mut r = Rng::new(cx.seed);
    let mut pts = Vec::with_capacity(3 * d as usize);
    for i in 0..d as u32 {
        let fi = i as f32;
        let c = cx.grad(0, 3, 2.0 * fi / d);
        for ph in [0.0f32, 90.0, 180.0] {
            pts.push(P {
                x: W * (10.0 * fi + ph).to_radians().sin(),
                y: fi,
                vx: 0.0,
                vy: 10.0,
                a: (4.0 * fi).min(255.0),
                c,
            });
        }
    }
    let mut sparks: Vec<Spark> = Vec::new();
    for t in 1..=cx.age {
        sparks.retain_mut(|s| spark_tick(s, 16.0));
        if T.saturating_sub(t - 1) < 3 * T / 5 {
            pts.clear();
        }
        for p in &mut pts {
            p.y += 10.0;
            p.a = (p.a + 4.0).min(255.0);
            if p.y > d {
                let a = (p.a / 2.0 - rnd(&mut r, 100)).max(0.0);
                sparks.push(spark(&mut r, p.x, p.y, p.c, a));
                p.y -= d;
                p.a = 0.0;
            }
        }
    }
    for p in &pts {
        put(out, p, false);
    }
    for s in &sparks {
        put(out, &s.p, false);
    }
}

/// Общий поток графики и два независимых циклических пула на весь срок работы клиента.
#[derive(Clone)]
pub(super) struct Traces {
    rng: Rng,
    pools: [Pool; 2],
    shots: Vec<Trace>,
    next: u32,
}

#[derive(Clone)]
struct Trace {
    index: usize,
    start: u32,
    /// Прожитое на паузе повтора ([`Traces::idle`]).
    lead: u32,
    arc: bool,
    distances: [f32; 60],
    colors: [[f32; 3]; 2],
    heads: Vec<(P, f32)>,
    trail: Vec<(P, u32)>,
    sparks: Vec<Spark>,
    end: u32,
}

impl Traces {
    pub fn new(seed: u32) -> Self {
        let mut rng = Rng::new(seed);
        let pools = std::array::from_fn(|_| Pool::new(&mut rng));
        Self {
            rng,
            pools,
            shots: vec![],
            next: 0,
        }
    }
    pub fn clear(&mut self) {
        self.shots.clear();
        self.next = 0;
    }
    pub fn add(&mut self, index: usize, start: u32, arc: bool, cx: &Ctx) -> &mut [f32; 60] {
        self.shots.push(Trace {
            index,
            start,
            lead: 0,
            arc,
            distances: [cx.l.max(1.); 60],
            colors: [cx.col(0), cx.col(1)],
            heads: vec![],
            trail: vec![],
            sparks: vec![],
            end: 60,
        });
        &mut self.shots.last_mut().expect("добавили выстрел").distances
    }
    /// Пропущенные такты проигрываются в порядке плёнки. Повторный кадр не расходует тяги.
    pub fn advance(&mut self, now: u32) {
        if self.shots.is_empty() {
            return;
        }
        if self.next > now.saturating_add(1) {
            self.next = 0;
        }
        let last = self.shots.iter().map(|s| s.start + 59).max().unwrap_or(0);
        for t in self.next..=now.min(last) {
            for s in &mut self.shots {
                let Some(age) = t.checked_sub(s.start).map(|a| a + s.lead) else {
                    continue;
                };
                if age == 0 {
                    s.init(&mut self.rng);
                } else if age < s.end.min(60) {
                    s.step(&mut self.pools[usize::from(s.arc)], &mut self.rng, age);
                }
            }
        }
        self.next = now.saturating_add(1);
    }

    /// Часы суток стоят на такте `t`, а начатым выстрелам идёт ещё `n` тактов; корабли при этом стоят.
    pub fn idle(&mut self, t: u32, n: u32) {
        self.advance(t);
        for _ in 0..n {
            for s in &mut self.shots {
                let Some(age) = t.checked_sub(s.start).map(|a| a + s.lead + 1) else {
                    continue;
                };
                s.lead += 1;
                if age < s.end.min(60) {
                    let k = age as usize;
                    s.distances.copy_within(k - 1..59, k);
                    s.step(&mut self.pools[usize::from(s.arc)], &mut self.rng, age);
                }
            }
        }
    }

    pub fn draw(&self, index: usize, age: u32, out: &mut Vec<Dot>) {
        let Ok(i) = self.shots.binary_search_by_key(&index, |s| s.index) else {
            return;
        };
        let s = &self.shots[i];
        if age >= s.end {
            return;
        }
        for (p, _) in &s.heads {
            put(out, p, true)
        }
        for (p, b) in &s.trail {
            if *b < age {
                put(out, p, true)
            }
        }
        for spark in &s.sparks {
            put(out, &spark.p, true)
        }
    }
}

impl Trace {
    fn init(&mut self, r: &mut Rng) {
        self.heads.clear();
        self.trail.clear();
        self.sparks.clear();
        self.end = 60;
        let v = tracer_speed(self.distances[0]);
        let mut point = |x, y, b| {
            self.heads.push((
                P {
                    x,
                    y,
                    vx: 0.,
                    vy: v,
                    a: ramp32(y),
                    c: self.colors[usize::from(self.arc)],
                },
                b,
            ))
        };
        if self.arc {
            for row in 0..2 {
                for k in 0..2 {
                    let b = ((2 * row - 1) * (k + 1)) as f32;
                    // Один сдвиг на тройку, только на кадре построения.
                    let x = rnd(r, 9) - 4. + k as f32;
                    for j in 0..3 {
                        point(x, (row + j) as f32, b);
                    }
                }
            }
        } else {
            let mut y = 0.;
            while y < self.distances[0].min(128.) {
                let x = if r.below(2) == 0 { -4. } else { 4. };
                for j in 0..3 {
                    point(x, y + j as f32, x);
                }
                y += 16.;
            }
        }
    }

    fn step(&mut self, pool: &mut Pool, r: &mut Rng, t: u32) {
        let d = self.distances[t as usize];
        let v = tracer_speed(d);
        self.sparks.retain_mut(|s| spark_tick(s, 10.));
        self.heads.retain_mut(|(p, b)| {
            p.y += v;
            if self.arc {
                p.x = b.signum() * 15. * ((p.y + v) * PI / d).sin() + *b;
            }
            p.a = ramp32(p.y);
            if p.y > d {
                if !self.arc {
                    for _ in 0..12 {
                        let mut s = spark(r, p.x, p.y, self.colors[1], 0.);
                        s.p.a = (p.a / 2. - pool.next()).max(0.);
                        self.sparks.push(s);
                    }
                }
                self.end = t + 20;
                return false;
            }
            if pool.next() < if self.arc { 17. } else { 5. } {
                let dx = pool.next() / 100. - 0.5;
                let a = (p.a - rnd(r, 128)).clamp(0., 255.);
                self.trail.push((
                    P {
                        x: p.x + dx,
                        y: if self.arc { p.y } else { p.y - 1. },
                        vx: if self.arc { dx / 2. } else { dx },
                        vy: 0.75 * v,
                        a,
                        c: self.colors[0],
                    },
                    t,
                ));
            }
            true
        });
        trail_tick(&mut self.trail, pool, r, t);
    }
}

// У ShowEffect нет номера в общей очереди выстрелов плёнки.
fn single(cx: &Ctx, out: &mut Vec<Dot>, arc: bool) {
    let mut batch = Traces::new(cx.seed);
    batch.add(0, 0, arc, cx);
    batch.advance(cx.age);
    batch.draw(0, cx.age, out);
}
pub fn tracers(cx: &Ctx, out: &mut Vec<Dot>) {
    single(cx, out, false)
}
pub fn arcs(cx: &Ctx, out: &mut Vec<Dot>) {
    single(cx, out, true)
}

/// Вид 52 — мерцающий луч: по точке на пиксель, `x = Random(6) − 3`, цвет — первый градиент (2/3) или второй (1/3) с
/// фазой `8y/D`; течёт к цели по 3, за `D + 16` переносится с новым `x`; «потолок» `m` ходит вверх-вниз шагом
/// `10 + Random(10)`, `α = m·y >> 6` у источника. Искр нет, точки двойные.
pub fn flicker(cx: &Ctx, out: &mut Vec<Dot>) {
    struct Q {
        p: P,
        m: f32,
        s: f32,
        up: bool,
    }
    let al = |m: f32, y: f32| {
        if y < 64.0 {
            ((m as i32 * y.max(0.0) as i32) >> 6) as f32
        } else {
            m
        }
    };
    let d = cx.l.floor().max(1.0);
    let mut r = Rng::new(cx.seed);
    let mut q: Vec<Q> = (0..d as u32)
        .map(|i| {
            let y = i as f32;
            let x = rnd(&mut r, 6) - 3.0;
            let c = if r.below(3) < 2 {
                cx.grad(0, 3, 8.0 * y / d)
            } else {
                cx.grad(3, 3, 8.0 * y / d)
            };
            let m = rnd(&mut r, 250);
            let s = 10.0 + rnd(&mut r, 10);
            let up = r.below(2) == 0;
            Q {
                p: P {
                    x,
                    y,
                    vx: 0.0,
                    vy: 3.0,
                    a: al(m, y),
                    c,
                },
                m,
                s,
                up,
            }
        })
        .collect();
    for _ in 1..=cx.age {
        for e in &mut q {
            e.p.y += 3.0;
            if e.p.y > d + 16.0 {
                e.p.y -= d;
                e.p.x = rnd(&mut r, 6) - 3.0;
            }
            if e.up {
                e.m = (e.m + e.s).min(255.0);
                e.up = e.m < 255.0;
            } else {
                e.m = (e.m - e.s).max(0.0);
                e.up = e.m <= 0.0;
            }
            e.p.a = al(e.m, e.p.y);
        }
    }
    for e in &q {
        put(out, &e.p, true);
    }
}

/// Вид 54 — растущий луч: через 12 пикселей поперечная черточка из 7 точек (`Color0`, потолок `255 − 212·|i| div 3`)
/// и осевая из 8 (`Color1`, `255 − Trunc(192·sin(j·π/8))`); точка появляется с задержкой `⌊y/D · S⌋` (`S = 20` при
/// `D > 300`, иначе `20D/300`), стоит до 22-го тика, затем ползёт к стрелку по 2 за тик (за 0 — к цели).
pub fn chevrons(cx: &Ctx, out: &mut Vec<Dot>) {
    let d = cx.l.max(1.0);
    let s = if d > 300.0 { 20.0 } else { 20.0 * d / 300.0 };
    let crawl = 2.0 * cx.age.saturating_sub(21) as f32;
    let mut put54 = |x: f32, y: f32, c: [f32; 3], m: i32| {
        if (cx.age as f32) < (y / d * s).floor() {
            return;
        }
        // До ползания точка стоит, где построена (и `y < 0` у первой черточки); ушедшая за 0 — к цели.
        let y = if crawl > 0.0 {
            (y - crawl).rem_euclid(d)
        } else {
            y
        };
        let a = if y < 64.0 {
            ((m * y.floor() as i32) >> 6) as f32
        } else {
            m as f32
        };
        let p = P {
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            a,
            c,
        };
        put(out, &p, false);
    };
    let mut y0 = 0.0;
    while y0 < d {
        for i in -3i32..=3 {
            put54(
                i as f32,
                y0 + 2.0 - i as f32,
                cx.col(0),
                255 - 212 * i.abs() / 3,
            );
        }
        for j in 0..8 {
            let m = 255 - (192.0 * (j as f32 * PI / 8.0).sin()) as i32;
            put54(0.0, y0 + j as f32, cx.col(1), m);
        }
        y0 += 12.0;
    }
}

/// Вид 66 — ломаный луч: одна цепочка точек, по 4 на пиксель, — «туда» `i = 0…4D` цветом `Color0`
/// и сразу «обратно» `i = 4D + 1…0` цветом `Color1`, `y = i div 4`. Неподвижны узлы `i = 0` и `i = D` (четверть пути)
/// обеих половин; прочие — после `⌈D/5⌉` обычных точек от любого узла, со скоростью −1, +1… по очереди; конец у цели не
/// закреплён. Точки между узлами движутся смесью их скоростей; последние 23 тика `α −= 10`.
pub fn broken(cx: &Ctx, out: &mut Vec<Dot>) {
    const T: u32 = 40;
    if cx.age >= T {
        return;
    }
    let d = cx.l.round().max(1.0) as usize;
    let chain: Vec<usize> = (0..=4 * d).chain((0..=4 * d + 1).rev()).collect();
    let gap = d.div_ceil(5);
    // Узлы: место в цепочке и скорость; у неподвижных она 0.
    let mut nodes: Vec<(usize, f32)> = Vec::new();
    let mut v = -1.0;
    for (at, &i) in chain.iter().enumerate() {
        let fixed = i == 0 || i == d;
        if fixed || nodes.last().is_some_and(|n| at - n.0 > gap) {
            nodes.push((at, if fixed { 0.0 } else { v }));
            if !fixed {
                v = -v;
            }
        }
    }
    let mut r = Rng::new(cx.seed);
    let mut xs = vec![0.0f32; chain.len()];
    for _ in 1..=cx.age {
        for (at, v) in &mut nodes {
            if *v != 0.0 && broken_turn(xs[*at], *v, d as f32, &mut |n| rnd(&mut r, n)) {
                *v = -*v;
            }
        }
        for w in nodes.windows(2) {
            let ((i0, v0), (i1, v1)) = (w[0], w[1]);
            for (i, x) in xs.iter_mut().enumerate().take(i1).skip(i0) {
                let t = (i - i0) as f32 / (i1 - i0) as f32;
                *x += (1.0 - t) * v0 + t * v1;
            }
        }
    }
    let a = 255.0 - 10.0 * cx.age.saturating_sub(T - 24) as f32;
    for (at, (&i, &x)) in chain.iter().zip(&xs).enumerate() {
        let p = P {
            x,
            y: (i / 4) as f32,
            vx: 0.0,
            vy: 0.0,
            a,
            c: cx.col(usize::from(at > 4 * d)),
        };
        put_round(out, &p, false);
    }
}

/// Разворот узла вида 66 на тике: `random(n)` — `Random(n)`. Идёт наружу (`x · v > 0`) дальше `0,1D` — сразу; ближе —
/// проба `Random(101) < (|x| / 0,05D − 1) · 100`; не развернулся — проба `Random(101) < 15`.
fn broken_turn(x: f32, v: f32, d: f32, random: &mut impl FnMut(u32) -> f32) -> bool {
    let outward = x * v > 0.0;
    if outward && x.abs() > 0.1 * d {
        return true;
    }
    if outward && random(101) < (x.abs() / (0.05 * d) - 1.0) * 100.0 {
        return true;
    }
    random(101) < 15.0
}

/// Точка с округлением к ближайшему (59, 61, 65); у прочих видов дробная часть отбрасывается при выводе на экран.
fn put_round(out: &mut Vec<Dot>, p: &P, double: bool) {
    let q = P {
        x: p.x.round(),
        y: p.y.round(),
        ..*p
    };
    put(out, &q, double);
}

/// Вид 55 — фазер: цепочка точек через пиксель от `y = 16` (голова, не видна) до цели (хвост), концы оранжевые, тело —
/// градиент `Color0…2` с фазой `15y/D`. Волна: за шаг каждая точка берёт прежний `x` предыдущей, голова — `2·sin φ` и
/// дрожание `−1…1`, `φ += ω`, `ω` = 0,126…0,158 заново раз в 16 шагов; `⌊0,3D⌋` шагов при построении, 6 за тик (и в тике
/// построения). Затухания нет.
pub fn phaser(cx: &Ctx, out: &mut Vec<Dot>) {
    const ORANGE: [f32; 3] = [1.0, 0.5, 0.33];
    let d = cx.l.floor().max(17.0);
    let mut r = Rng::new(cx.seed);
    let mut pts: Vec<P> = Vec::new();
    let mut y = 16.0;
    while y <= d {
        let (c, x) = if y == 16.0 || y >= d {
            (ORANGE, 0.0)
        } else {
            (cx.grad(0, 3, 15.0 * y / d), r.range(-1, 1) as f32)
        };
        let a = if y == 16.0 { 0.0 } else { ramp32(y) };
        pts.push(P {
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            a,
            c,
        });
        y += 1.0;
    }
    let (mut phi, mut omega, mut n) = (0.0f32, 0.0f32, 0u32);
    let mut wave = |pts: &mut Vec<P>, r: &mut Rng| {
        for i in (1..pts.len()).rev() {
            pts[i].x = pts[i - 1].x;
        }
        if n % 16 == 0 {
            omega = (126.0 + rnd(r, 33)) / 1000.0;
        }
        n += 1;
        phi = (phi + omega).rem_euclid(2.0 * PI);
        pts[0].x = 2.0 * phi.sin() + r.range(-1, 1) as f32;
    };
    for _ in 0..(0.3 * d) as u32 + 6 * (cx.age + 1) {
        wave(&mut pts, &mut r);
    }
    for p in &pts {
        put(out, p, false);
    }
}

/// Шаг серпа 57 и 62 (в тике построения тоже): `x += vx`, `y += vy`; дошедшая до цели гаснет; впереди стрелка `α += 24`
/// (с 231 — сразу 255).
fn crescent_run(pts: &mut Vec<P>, d: f32, steps: u32) {
    for _ in 0..steps {
        pts.retain_mut(|p| {
            p.x += p.vx;
            p.y += p.vy;
            if p.y >= d {
                return false;
            }
            if p.y > 0.0 {
                p.a = if p.a + 24.0 >= 231.0 {
                    255.0
                } else {
                    p.a + 24.0
                };
            }
            true
        });
    }
}

/// Вид 57 — серп: 2 слоя × 16 рядов × 13 точек, `x = (24j/D + 3)·k/6`, `y = √(144 − k²) + 8j − 128 + s`, цвет
/// `Color[(|k|·8) div 7]`, `vx = x/55`, `v = (D + 128)/55`; за стрелком не видны.
pub fn crescent57(cx: &Ctx, out: &mut Vec<Dot>) {
    let d = cx.l.max(1.0);
    let v = (d + 128.0) / 55.0;
    let mut pts = Vec::with_capacity(416);
    for s in 0..2 {
        for j in 0..16 {
            for k in -6i32..=6 {
                let x = (24.0 * j as f32 / d + 3.0) * k as f32 / 6.0;
                let y = ((144 - k * k) as f32).sqrt() + 8.0 * j as f32 - 128.0 + s as f32;
                let c = cx.col((k.unsigned_abs() as usize * 8) / 7);
                pts.push(P {
                    x,
                    y,
                    vx: x / 55.0,
                    vy: v,
                    a: 0.0,
                    c,
                });
            }
        }
    }
    crescent_run(&mut pts, d, cx.age + 1);
    for p in pts.iter().filter(|p| p.y > 0.0) {
        put(out, p, false);
    }
}

/// Вид 62 — широкий серп: как 57, но 2 слоя × 4 ряда × две позиции `k` = −10 и 0 (середина `Color0`, край `Color7`),
/// пятна 3×3 вокруг `((60j/D + 4)·k/10, √(256 − k²) + 10j − 40 + s + 1,5·sin(0,3πk))`, `vx = 1,5x/55`,
/// `v = (D + 40)/55`.
pub fn crescent62(cx: &Ctx, out: &mut Vec<Dot>) {
    let d = cx.l.max(1.0);
    let v = (d + 40.0) / 55.0;
    let mut pts = Vec::with_capacity(144);
    for s in 0..2 {
        for j in 0..4 {
            for k in [-10i32, 0] {
                let kf = k as f32;
                let ccx = (60.0 * j as f32 / d + 4.0) * kf / 10.0;
                let ccy = ((256 - k * k) as f32).sqrt() + 10.0 * j as f32 - 40.0
                    + s as f32
                    + 1.5 * (0.3 * PI * kf).sin();
                let c = cx.col(if k == 0 { 0 } else { 7 });
                for l in -1..=1 {
                    for m in -1..=1 {
                        let x = ccx + l as f32;
                        pts.push(P {
                            x,
                            y: ccy + m as f32,
                            vx: 1.5 * x / 55.0,
                            vy: v,
                            a: 0.0,
                            c,
                        });
                    }
                }
            }
        }
    }
    crescent_run(&mut pts, d, cx.age + 1);
    for p in pts.iter().filter(|p| p.y > 0.0) {
        put(out, p, false);
    }
}

/// Вид 59 — четыре слоя: слой `i` (`Color i`) — точки через `1,5 + i` с `x = ±i`, `vy = 7 − 2i`; разгон `11 − i` тиков по
/// `α += 20`, полёт (в последних 32 пикселях `α += 10`), ушедшая за `D` — к стрелку с `α = 0` и снова разгон; когда
/// осталось меньше `⌊8·sin(π·y₀/40) + 20⌋` тиков — гашение по 12. Шаг — и в тике построения.
pub fn layers(cx: &Ctx, out: &mut Vec<Dot>) {
    const T: u32 = 40;
    #[derive(Clone, Copy, PartialEq)]
    enum St {
        Ramp(u32),
        Fly,
        Fade,
    }
    let d = cx.l.max(1.0);
    let mut r = Rng::new(cx.seed);
    let mut pts: Vec<(P, St, u32, u32)> = Vec::new();
    for i in 0..4u32 {
        let mut y = 0.0;
        while y < d {
            let x = if r.below(2) == 0 {
                i as f32
            } else {
                -(i as f32)
            };
            let g = (8.0 * (PI * y / 40.0).sin() + 20.0).floor() as u32;
            let p = P {
                x,
                y,
                vx: 0.0,
                vy: (7 - 2 * i) as f32,
                a: 0.0,
                c: cx.col(i as usize),
            };
            pts.push((p, St::Ramp(0), 11 - i, g));
            y += 1.5 + i as f32;
        }
    }
    for t in 0..=cx.age {
        let left = T.saturating_sub(t);
        for (p, st, n, g) in &mut pts {
            if *st != St::Fade && left < *g {
                *st = St::Fade;
            }
            p.y += p.vy;
            let wrap = p.y > d;
            if wrap {
                p.y -= d;
                p.a = 0.0;
            }
            *st = match *st {
                St::Fade => {
                    p.a = (p.a - 12.0).max(0.0);
                    St::Fade
                }
                St::Ramp(_) | St::Fly if wrap => St::Ramp(0),
                St::Ramp(k) => {
                    p.a += 20.0;
                    if k + 1 >= *n {
                        St::Fly
                    } else {
                        St::Ramp(k + 1)
                    }
                }
                St::Fly => {
                    if p.y > d - 32.0 {
                        p.a = (p.a + 10.0).min(255.0);
                    }
                    St::Fly
                }
            };
        }
    }
    for (p, ..) in &pts {
        put_round(out, p, false);
    }
}

/// Вид 60 — дезинтегратор: две точки на пиксель (`x` = 0 и 1), потолок `⌊95·sin(2πy/32) + 160⌋` едет с точкой,
/// `α = ⌊m·y⌋ >> 6` у источника; 4 пикселя за тик; ушедшая за `D` даёт у цели искру (`Random(12)·30°`, скорость 1, `α`
/// — потолок, `−4` за тик до 96, живёт 18 тиков) и переносится к стрелку. Последние 17 тиков луча нет.
pub fn disintegrator(cx: &Ctx, out: &mut Vec<Dot>) {
    const T: u32 = 50;
    let d = cx.l.max(1.0);
    let al = |m: f32, y: f32| {
        if y < 64.0 {
            ((m * y.max(0.0)).floor() as i32 >> 6) as f32
        } else {
            m
        }
    };
    let mut r = Rng::new(cx.seed);
    let mut beam: Vec<(P, f32)> = Vec::new();
    let mut y = 0.0;
    while y < d {
        let m = (95.0 * (2.0 * PI * y / 32.0).sin() + 160.0).floor();
        for x in [0.0, 1.0] {
            let p = P {
                x,
                y,
                vx: 0.0,
                vy: 4.0,
                a: al(m, y),
                c: cx.col(0),
            };
            beam.push((p, m));
        }
        y += 1.0;
    }
    let mut sparks: Vec<(P, u32)> = Vec::new();
    for t in 1..=cx.age {
        sparks.retain_mut(|(p, born)| {
            if p.a > 96.0 {
                p.a -= 4.0;
            }
            p.x += p.vx;
            p.y += p.vy;
            t < *born + 18
        });
        for (p, m) in &mut beam {
            p.y += 4.0;
            if p.y > d {
                let a = (rnd(&mut r, 12) * 30.0).to_radians();
                let s = P {
                    x: 0.0,
                    y: 0.,
                    vx: a.sin(),
                    vy: a.cos(),
                    a: *m,
                    c: p.c,
                };
                sparks.push((s, t));
                p.y -= d;
            }
            p.a = al(*m, p.y);
        }
        if T.saturating_sub(t) < 18 {
            beam.clear();
        }
    }
    for (p, _) in &beam {
        put(out, p, false);
    }
    for (p, _) in &sparks {
        out.push(Dot {
            x: 0.,
            y: d,
            c: [p.c[0], p.c[1], p.c[2], p.a / 255.],
            s: 0.,
            screen_dx: p.x.floor(),
            screen_dy: p.y.floor(),
        });
    }
}

/// Вид 61 — турбогравир: два жгута в противофазе по неподвижной волне `w(p) = Trunc(3·sin(2πp/64))`, яркость
/// `b(p) = ⌊(cos(2πp/64) + 1,5)·100⌋`; отрезки 16 через 16 (по две точки на чётный `i`) ползут по 2 за тик. Градиенты
/// `Color0…2` и `Color3…5` с фазой `5i/D` (у точки — от места построения). Двойные точки.
pub fn turbo(cx: &Ctx, out: &mut Vec<Dot>) {
    let d = cx.l.floor().max(1.0) as i32;
    let ang = |p: i32| 2.0 * PI * p.rem_euclid(64) as f32 / 64.0;
    let w = |p: i32| (3.0 * ang(p).sin()).trunc();
    let b = |p: i32| ((ang(p).cos() + 1.5) * 100.0).floor() as i32;
    let mut i = 0;
    while i < d {
        if (i / 16) % 2 == 0 {
            let ph = 5.0 * i as f32 / d as f32;
            for (shift, lo) in [(0, 0usize), (32, 3)] {
                let c = cx.grad(lo, 3, ph);
                for y0 in [i, i + 1] {
                    let mut y = y0 + 2 * cx.age as i32;
                    while y > d {
                        y -= d;
                    }
                    // В кадре построения обе точки пары берут `x` и `α` по `i`, дальше — по своему `y`.
                    let key = if cx.age == 0 { i } else { y };
                    let bb = b(key + shift);
                    let a = if key < 64 { (key * bb) >> 6 } else { bb };
                    let p = P {
                        x: w(key + shift),
                        y: y as f32,
                        vx: 0.0,
                        vy: 2.0,
                        a: a as f32,
                        c,
                    };
                    put_round(out, &p, true);
                }
            }
        }
        i += 2;
    }
}

fn insert_spark<T>(list: &mut Vec<T>, free: &mut std::collections::BTreeSet<usize>, spark: T) {
    if let Some(i) = free.pop_first() {
        list[i] = spark;
    } else {
        list.push(spark);
    }
}

/// Сколько живёт выстрел вида 65, тиков.
const EZO: u32 = 160;

/// Состояние частицы вида 65.
#[derive(Clone, Copy, PartialEq)]
enum K {
    Head,
    Fly,
    Boom,
}

#[derive(Clone)]
pub(super) struct Ezodafer {
    ps: Vec<(P, K)>,
    free: std::collections::BTreeSet<usize>,
    rng: Rng,
    age: u32,
    /// Длина `D` построения: при рисовании `y` и `x` сжимаются к длине сейчас.
    d: f32,
}

impl Ezodafer {
    /// Частицы выстрела с длиной `cx.l` при построении.
    pub fn new(cx: &Ctx) -> Self {
        let l0 = cx.l.round_ties_even();
        Self {
            ps: ezodafer_start(cx, 6.0 * l0 / 160.0),
            free: Default::default(),
            rng: Rng::new(cx.seed),
            age: 0,
            d: l0.max(70.0),
        }
    }

    /// До возраста `cx.age`; время пошло назад (повтор плёнки) — заново.
    pub fn advance(&mut self, cx: &Ctx) {
        if self.age > cx.age {
            *self = Self::new(cx);
        }
        while self.age < cx.age.min(EZO) {
            self.age += 1;
            // Все погасли — рождать искры некому.
            if self.free.len() < self.ps.len() {
                self.step(cx, self.age);
            }
        }
        self.age = cx.age;
    }

    /// Точки выстрела при длине `l` сейчас.
    pub fn draw(&self, l: f32, out: &mut Vec<Dot>) {
        let k = l / self.d;
        for (i, (p, _)) in self.ps.iter().enumerate() {
            if self.free.contains(&i) {
                continue;
            }
            let q = P {
                x: p.x * k,
                y: p.y * k,
                ..*p
            };
            put_round(out, &q, false);
        }
    }
}

fn ezodafer_start(cx: &Ctx, s: f32) -> Vec<(P, K)> {
    let mut ps: Vec<(P, K)> = vec![(
        P {
            x: 0.0,
            y: 0.0,
            vx: 0.0,
            vy: s,
            a: 0.0,
            c: cx.col(1),
        },
        K::Head,
    )];
    for (rad, cy, kx) in [
        (2.0f32, -10.0f32, 0.0f32),
        (1.5, -20.0, 0.5),
        (1.0, -30.0, 1.0),
    ] {
        for n in 1..=16 {
            #[allow(clippy::approx_constant)]
            let a = n as f32 * 3.14 / 8.0;
            let x = rad * a.cos();
            let p = P {
                x,
                y: cy + rad * a.sin(),
                vx: kx * x,
                vy: s,
                a: 0.0,
                c: cx.col(1),
            };
            ps.push((p, K::Fly));
        }
    }
    ps
}

impl Ezodafer {
    /// Тик `t`, с первого.
    fn step(&mut self, cx: &Ctx, t: u32) {
        let Self {
            ps,
            free,
            rng: r,
            d,
            ..
        } = self;
        let d = *d;
        let dir = |r: &mut Rng, k: f32| {
            let a = rnd(r, 360).to_radians();
            (k * a.cos(), k * a.sin())
        };
        let left = EZO.saturating_sub(t - 1) as f32;
        let rr = left.max(1.0);
        let mut i = 0;
        while i < ps.len() {
            if free.contains(&i) {
                i += 1;
                continue;
            }
            let (mut p, k) = ps[i];
            let mut kind = k;
            // 1. Голова сеет искру полёта.
            if kind == K::Head {
                let c = cx.col(r.below(3) as usize);
                let (dx, dy) = dir(r, 0.06 * d / rr);
                let q = P {
                    vx: p.vx + dx,
                    vy: p.vy + dy,
                    c,
                    ..p
                };
                insert_spark(ps, free, (q, K::Fly));
            }
            // 2. Дробление.
            let chance = match kind {
                K::Fly => 3,
                K::Boom => 10,
                K::Head => 0,
            };
            if chance > 0 && r.below(101) < chance {
                if p.a > 100.0 {
                    p.a -= 70.0;
                    p.vx *= 0.9;
                    p.vy *= 0.9;
                    let (cnt, kk) = if kind == K::Fly {
                        (9, 0.04 * d / rr)
                    } else {
                        (13, 20.0 / rr)
                    };
                    for _ in 0..cnt {
                        let c = cx.col(r.below(3) as usize);
                        let (dx, dy) = dir(r, kk);
                        insert_spark(
                            ps,
                            free,
                            (
                                P {
                                    vx: p.vx + dx,
                                    vy: p.vy + dy,
                                    c,
                                    ..p
                                },
                                kind,
                            ),
                        );
                    }
                } else {
                    free.insert(i);
                    i += 1;
                    continue;
                }
            }
            // 3. Полёт тянется к голове.
            if kind == K::Fly && !free.contains(&0) && ps[0].1 == K::Head {
                let head = ps[0];
                if p.a >= 3.0 {
                    p.a -= 3.0;
                }
                p.vx = (p.vx - head.0.vx) * 0.8 + head.0.vx;
                p.vy = (p.vy - head.0.vy) * 0.8 + head.0.vy;
            }
            // 4–6. Прозрачность.
            if left > 150.0 && kind != K::Boom {
                p.a = (p.a + 30.0).min(255.0);
            }
            if left < 40.0 && kind != K::Head && p.a >= 5.0 {
                p.a -= 5.0;
            }
            if p.a < 100.0 && left < 150.0 {
                free.insert(i);
                i += 1;
                continue;
            }
            // 7. Движение.
            p.x += p.vx;
            p.y += p.vy;
            // 8. У цели — взрыв.
            if kind != K::Boom && p.y >= d {
                p.y = d + 0.3 * (p.y - d);
                let angle = dir(r, 40. / rr);
                let (vx, vy) = if kind == K::Head { (0.0, 0.0) } else { angle };
                p.vx = vx;
                p.vy = vy;
                kind = K::Boom;
            }
            ps[i] = (p, kind);
            i += 1;
        }
    }
}
