//! Путь дня корабля: узлы `(x, y, курс)`, по одному на шаг дня.
//!
//! Путь строится целиком в начале дня от положения и курса корабля к целевой точке: разворот с ограниченным
//! радиусом, прямая, привязка к цели, обход безопасного круга звезды. Положение корабля в конце дня — узел с номером
//! «число шагов» (или последний). Чистая геометрия: ни мира, ни случайности.

/// Точка системы; звезда в `(0, 0)`, ось y вниз.
pub type Pt = (f64, f64);

/// Узел пути: положение и курс, градусы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub x: f64,
    pub y: f64,
    pub h: f64,
}

impl Node {
    pub fn pt(&self) -> Pt {
        (self.x, self.y)
    }
}

/// Привести угол в `[0, 360)`.
pub fn norm360(a: f64) -> f64 {
    let r = a.rem_euclid(360.0);
    if r >= 360.0 { 0.0 } else { r }
}

/// Приближённое π, которым игра переводит углы: нарочно не точное — от него зависит сторона
/// поворота при цели ровно позади.
#[allow(clippy::approx_constant)]
pub const PI_GAME: f64 = 3.1415926;

pub fn deg(rad: f64) -> f64 {
    let d = rad * 180.0 / PI_GAME;
    if d < 0.0 { d + 360.0 } else { d }
}

pub fn rad(deg: f64) -> f64 {
    let d = if deg > 180.0 { deg - 360.0 } else { deg };
    d * PI_GAME / 180.0
}

/// Направление из `a` в `b`: `atan2(dx, −dy)`, градусы в `[0, 360)`; 0 — «вверх» (к −y), по часовой стрелке.
pub fn dir(a: Pt, b: Pt) -> f64 {
    norm360(deg((b.0 - a.0).atan2(-(b.1 - a.1))))
}

/// Округление до мантиссы 24 бита (`f32`) — точность потока суток игры.
pub(crate) fn r24(x: f64) -> f64 {
    f64::from(x as f32)
}

/// Расширенная константа игры `180 / 3,1415926` для перевода радиан в градусы.
const K1: f64 = 57.295_780_490_442_965;

/// Направление из `p` в `d` в 24 битах:
/// `atan2(−r24(Px − Dx), r24(Py − Dy))`, `r24(a · K₁)`, меньше 0 — `r24(360 + t)`.
pub(crate) fn dir24(p: Pt, d: Pt) -> f64 {
    let a = (-r24(p.0 - d.0)).atan2(r24(p.1 - d.1));
    let t = r24(a * K1);
    if t < 0.0 { r24(360.0 + t) } else { t }
}

/// Градусы в `[0, 360)` в 24 битах: `h` — сумма курса и целой поправки.
pub(crate) fn norm24(h: f64) -> f64 {
    let h = r24(h);
    if h < 0.0 {
        r24(h + 360.0)
    } else if h >= 360.0 {
        r24(h - 360.0)
    } else {
        h
    }
}

/// Градусы в радианы в 24 битах: больше 180 — `r24(h − 360)`, затем `r24(h · 3,1415926 / 180)`.
fn rad24(h: f64) -> f64 {
    let h = r24(h);
    let h = if h > 180.0 { r24(h - 360.0) } else { h };
    r24(h * 0.017_453_292_222_222_222)
}

/// Точка взлёта и выхода из чёрной дыры: `r` от `p` по целому углу `a` —
/// с точным π и без вычитания 360, координаты отброшены до целого; всё в 24 битах.
pub(crate) fn launch_point(p: Pt, a: i32, r: f64) -> Pt {
    let t = r24(r24(f64::from(a) * std::f64::consts::PI) / 180.0);
    (
        r24(r24(p.0) + r24(r * t.sin())).trunc(),
        r24(r24(p.1) + r24(-r * t.cos())).trunc(),
    )
}

/// Точка прихода из гипера: на `d` от центра по углу `a`, в 24 битах.
pub(crate) fn arrival_point(a: f64, d: f64) -> Pt {
    let a = rad24(a);
    (r24(a.sin() * d), r24(-(a.cos() * d)))
}

/// Знаковая кратчайшая разность курсов `b − a` в `(−180, 180]`; положительная — по часовой стрелке.
pub fn delta(a: f64, b: f64) -> f64 {
    let d = (b - a).rem_euclid(360.0);
    if d > 180.0 { d - 360.0 } else { d }
}

pub fn delta_game(a: f64, b: f64) -> f64 {
    let d = f64::from((f64::from(b as f32) - f64::from(a as f32)) as f32);
    if a < 180.0 && d > 180.0 {
        d - 360.0
    } else if a >= 180.0 && d < -180.0 {
        d + 360.0
    } else {
        d
    }
}

pub(crate) fn turn_in_place(p: Pt, h: f64, d: Pt) -> bool {
    let hr = rad24(h);
    let (px, py) = (r24(p.0), r24(p.1));
    let (dx, dy) = (r24(d.0), r24(d.1));
    let q = (
        r24(px + r24(100.0 * hr.sin())),
        r24(py - r24(100.0 * hr.cos())),
    );
    // Поворот точки `b` на четверть оборота вокруг `a`.
    let rot = |b: Pt, a: Pt| (r24(a.0 - r24(b.1 - a.1)), r24(r24(b.0 - a.0) + a.1));
    let m = (r24(r24(px + dx) / 2.0), r24(r24(py + dy) / 2.0));
    let rq = rot(q, (px, py));
    let rp = rot((px, py), m);
    let a = (r24(rq.0 - px), r24(rq.1 - py));
    let b = (r24(rp.0 - m.0), r24(rp.1 - m.1));
    r24(r24(a.1 * b.0) - r24(b.1 * a.0)) == 0.0
}

/// Точка на расстоянии `r` от начала по курсу `h`: `(sin h · r, −cos h · r)`.
pub fn polar(h: f64, r: f64) -> Pt {
    let a = rad(h);
    (a.sin() * r, -a.cos() * r)
}

pub fn dist2(a: Pt, b: Pt) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)
}

pub fn dist(a: Pt, b: Pt) -> f64 {
    dist2(a, b).sqrt()
}

/// Целая случайная в `[lo, hi]` из зерна `z`: `z mod (hi − lo + 1) + lo`.
pub fn rnd(z: u32, lo: i32, hi: i32) -> i32 {
    (z % (hi - lo + 1) as u32) as i32 + lo
}

/// Знаковая 32-битная сумма зёрен, по модулю от знакового значения.
pub fn abs_signed(sum: u32) -> u32 {
    (sum as i32).unsigned_abs()
}

/// Параметры движения корабля в этот день.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    /// Длина одного узла: скорость / число шагов.
    pub s: f64,
    /// Поворот за узел, градусы: `k · 200 / число шагов`.
    pub t: f64,
    /// Число шагов дня.
    pub steps: usize,
    /// Вдвое меньший шаг и поворот (взлёт, выход из чёрной дыры); прямая фаза — шаг `min(2, s/2)`.
    pub half: bool,
    /// Предел числа узлов (число шагов; у выхода из дыры — 1000).
    pub max_nodes: usize,
}

impl Motion {
    pub fn new(speed: f64, steps: usize) -> Motion {
        Self::with_turn(&Default::default(), speed, steps)
    }
    pub(crate) fn with_turn(cfg: &crate::balance::Propulsion, speed: f64, steps: usize) -> Motion {
        let k = crate::speed::turn_k_with(cfg, speed);
        Motion {
            s: speed / steps as f64,
            t: k * 200.0 / steps as f64,
            steps,
            half: false,
            max_nodes: steps,
        }
    }

    pub fn halved(mut self) -> Motion {
        self.half = true;
        self
    }

    fn turn_s(&self) -> f64 {
        if self.half { self.s / 2.0 } else { self.s }
    }

    fn turn_t(&self) -> f64 {
        if self.half { self.t / 2.0 } else { self.t }
    }

    /// Шаг прямой фазы: `s₀ = r24(скорость / число шагов)`; у взлёта и выхода из дыры
    /// `h = r24(s₀/2)`, `h` при `h ≤ 2`, иначе 2.
    fn straight_s(&self) -> f64 {
        let s0 = r24(self.s);
        if !self.half {
            return s0;
        }
        let h = r24(s0 / 2.0);
        if h <= 2.0 { h } else { 2.0 }
    }
}

/// Касательные из точки `q` вне круга радиуса `rc` с центром в начале: `(левая, правая)`.
pub fn tangents(q: Pt, rc: f64) -> (Pt, Pt) {
    // Точно: `|Q|` и `q = Rс/|Q|` в 24 битах, арккосинус игры —
    // `atan2(√((1 + q)(1 − q)), q)` в 24 битах, точка — произведение синуса (косинуса) на `Rс` одним округлением.
    let (qx, qy) = (r24(q.0), r24(q.1));
    let len = r24(r24(r24(qx * qx) + r24(qy * qy)).sqrt());
    let k = r24(rc / len);
    let root = r24(r24(r24(1.0 + k) * r24(1.0 - k)).max(0.0).sqrt());
    let beta = r24(root.atan2(k));
    let alpha = r24(qx.atan2(-qy));
    let at = |a: f64| {
        let a = r24(a);
        (r24(a.sin() * rc), r24(-a.cos() * rc))
    };
    (at(alpha + beta), at(alpha - beta))
}

/// Отрезок `s → d` пересекает безопасный круг.
pub fn crosses(s: Pt, d: Pt, rc: f64) -> bool {
    let ls = s.0.hypot(s.1);
    if ls < rc || d.0.hypot(d.1) < rc {
        return false;
    }
    let seg = dist(s, d);
    if seg < ls || seg == 0.0 {
        return false;
    }
    let p = -(s.0 * (d.0 - s.0) + s.1 * (d.1 - s.1)) / seg;
    p >= 0.0 && ls * ls - p * p < rc * rc
}

/// «`P = D`» в фазах пути. Игра хранит положение и точку приказа в одинарной
/// точности, а движок считает точку заново в двойной: одна и та же точка расходится на единицы младшего разряда.
/// Точки ближе тысячной считаются одной — корабль, чья цель — его же место, не строит путь и сохраняет курс
/// (доминатор 829, сутки 342 `r007tape_A`: точка патруля совпала с местом корабля).
pub(crate) fn same_point(p: Pt, d: Pt) -> bool {
    (p.0 - d.0).abs() < 1e-3 && (p.1 - d.1).abs() < 1e-3
}

/// Узлов в растянутом пути звезды игрока.
pub const STRETCH_NODES: usize = 200;

// Все пути используют одну сетку. Степени не зависят ни от корабля,
// ни от длины пути. Две таблицы по 199 × 200 чисел вместо возведения
// в степень на каждом узле каждого пути. Сохраняем сложение шага
// (не умножение на номер), powi и порядок умножений исходной формулы.
struct Powers {
    t: [f64; STRETCH_NODES],
    rest: [f64; STRETCH_NODES],
}

fn stretch_powers() -> &'static [Powers] {
    static TABLE: std::sync::OnceLock<Vec<Powers>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let step = 1.0 / (STRETCH_NODES - 1) as f64;
        let mut t = 0.0f64;
        (0..STRETCH_NODES - 1)
            .map(|_| {
                let p = Powers {
                    t: std::array::from_fn(|i| t.powi(i as i32)),
                    rest: std::array::from_fn(|i| (1.0 - t).powi(i as i32)),
                };
                t += step;
                p
            })
            .collect()
    })
}

/// Кривая Безье по узлам `N₀…N_{K−1}`: курсы развёрнуты (`h'ᵢ = h'ᵢ₋₁ + Δ`), 200 узлов при
/// `t` от 0 с шагом `1/199` (сумма в двойной точности), положение и курс — суммы Бернштейна; последний узел — `N_{K−1}`
/// в точности. `None`, если узлов меньше двух или уже не меньше 200.
pub fn stretched(nodes: &[Node]) -> Option<Vec<Node>> {
    let k = nodes.len();
    if !(2..STRETCH_NODES).contains(&k) {
        return None;
    }
    let mut h = Vec::with_capacity(k);
    h.push(nodes[0].h);
    for i in 1..k {
        h.push(h[i - 1] + delta(nodes[i - 1].h, nodes[i].h));
    }
    let n = k - 1;
    let mut c = vec![1.0f64; k];
    for i in 1..k {
        c[i] = c[i - 1] * (n + 1 - i) as f64 / i as f64;
    }
    let mut out = Vec::with_capacity(STRETCH_NODES);
    for row in stretch_powers() {
        let (mut x, mut y, mut a) = (0.0, 0.0, 0.0);
        for i in 0..k {
            let b = c[i] * row.t[i] * row.rest[n - i];
            x += b * nodes[i].x;
            y += b * nodes[i].y;
            a += b * h[i];
        }
        out.push(Node {
            x,
            y,
            h: norm360(a),
        });
    }
    out.push(nodes[n]);
    Some(out)
}

/// Путь, который строится: узлы с общего начала `(p0, h0)`.
#[derive(Clone, Debug)]
pub struct Path {
    pub nodes: Vec<Node>,
    p0: Pt,
    h0: f64,
    mv: Motion,
    /// Внутренний «обычный путь» обхода растягивается сам — в звезде игрока.
    inner_stretch: bool,
}

impl Path {
    pub fn new(p0: Pt, h0: f64, mv: Motion) -> Path {
        Path {
            nodes: Vec::new(),
            p0,
            h0,
            mv,
            inner_stretch: false,
        }
    }

    /// Хвост пути: последний узел, а у пустого пути — начало.
    pub fn tail(&self) -> (Pt, f64) {
        self.nodes
            .last()
            .map_or((self.p0, self.h0), |n| (n.pt(), n.h))
    }

    pub fn full(&self) -> bool {
        self.nodes.len() >= self.mv.max_nodes
    }

    pub fn push(&mut self, p: Pt, h: f64) {
        self.nodes.push(Node { x: p.0, y: p.1, h });
    }

    /// «Обычный» путь к точке: разворот, прямая, привязка.
    pub fn ordinary(&mut self, d: Pt) {
        self.turn(d, false);
        self.straight(d);
        self.attach(d);
    }

    /// Растяжение кривой: путь короче [`STRETCH_NODES`] узлов становится кривой Безье на
    /// ровно столько узлов; конец и его курс — прежние. Условия (звезда игрока, игрок в космосе или взлетает) — у
    /// вызывающего.
    pub fn stretch(&mut self) {
        if let Some(nodes) = stretched(&self.nodes) {
            self.nodes = nodes;
        }
    }

    /// Привязка конца: последний узел становится целью (курс остаётся), если
    /// `r24(r24(eₓ²) + r24(e_y²)) < r24(s₀²)` строго; `e` — 24-битные разности `f32`-координат узла и цели,
    /// `s₀ = r24(скорость / число шагов)`.
    pub fn attach(&mut self, d: Pt) {
        let s0 = r24(self.mv.s);
        let limit = r24(s0 * s0);
        if let Some(n) = self.nodes.last_mut() {
            let ex = r24(r24(n.x) - r24(d.0));
            let ey = r24(r24(n.y) - r24(d.1));
            if r24(r24(ex * ex) + r24(ey * ey)) < limit {
                n.x = d.0;
                n.y = d.1;
            }
        }
    }

    /// Прямая фаза: все операции в 24 битах. Главная ось — `y`, если `|dx| < |dy|` строго;
    /// узел — главная координата `P_m + T·c`, вторая — по наклону `k` от уже записанной главной; `T` копится
    /// `r24(T + s)`, пока `T < L` (`L` — длина в 24 битах). При `L`, почти кратном шагу, узлов может выйти на один
    /// меньше, и последний встанет ровно в шаге от точки — привязка решает, придёт ли корабль (доминатор 251,
    /// `regress_menu_A` 307: 40 узлов, не 41). Курс узлов — направление на точку в 24 битах ([`dir24`]).
    pub fn straight(&mut self, d: Pt) {
        let (p, _) = self.tail();
        if same_point(p, d) {
            return;
        }
        let (px, py) = (r24(p.0), r24(p.1));
        let (qx, qy) = (r24(d.0), r24(d.1));
        if px == qx && py == qy {
            return;
        }
        let h = dir24((px, py), (qx, qy));
        let s = self.mv.straight_s();
        let (ex, ey) = (r24(px - qx), r24(py - qy));
        let len = r24(r24(r24(ex * ex) + r24(ey * ey)).sqrt());
        let mut t = s;
        if t >= len {
            self.push(d, h);
            return;
        }
        // Главная и вторая координаты: (P_m, P_n, D_m, D_n).
        let y_main = ex.abs() < ey.abs();
        let (pm, pn, dm, dn) = if y_main {
            (py, px, qy, qx)
        } else {
            (px, py, qx, qy)
        };
        let k = r24(r24(dn - pn) / r24(dm - pm));
        let mut c = r24(1.0 / r24(r24(r24(k * k) + 1.0).sqrt()));
        if r24(dm - pm) < 0.0 {
            c = -c;
        }
        while !self.full() && t < len {
            let m = r24(r24(t * c) + pm);
            let n = r24(r24(r24(m - pm) * k) + pn);
            self.push(if y_main { (n, m) } else { (m, n) }, h);
            t = r24(t + s);
        }
    }

    /// Фаза разворота; с `avoid` — в режиме обхода звезды.
    pub fn turn(&mut self, d: Pt, avoid: bool) {
        let (mut p, mut h) = self.tail();
        if same_point(p, d) {
            return;
        }
        let mut s = self.mv.turn_s();
        let t = self.mv.turn_t();
        let d2 = dist2(p, d);
        if d2 < s {
            self.push(p, h);
            return;
        }
        // Направление и разность — в 24 битах, знак — в соглашении игры: у цели ровно позади
        // сторону решает он.
        let b = dir24((r24(p.0), r24(p.1)), (r24(d.0), r24(d.1)));
        let first = delta_game(h, b);
        if first.abs() < t {
            return;
        }
        let cw = if avoid {
            avoid_clockwise(p, h, d)
        } else {
            first > 0.0
        };
        // Ограничение шага радиусом окружности через `p` и `d`, касающейся курса.
        let tr = rad(t);
        let hr = rad(h);
        let (dx, dy) = (d.0 - p.0, d.1 - p.1);
        let dn = (dx * hr.cos() + dy * hr.sin()).abs();
        let chord = if dn == 0.0 || turn_in_place(p, h, d) {
            0.0
        } else {
            d2 / (2.0 * dn) * tr.sin()
        };
        if chord < s {
            s = chord;
        }
        let side = polar(if cw { h + 90.0 } else { h - 90.0 }, 1.0);
        for _ in 0..400 {
            let r = s / tr;
            let c = (p.0 + side.0 * r, p.1 + side.1 * r);
            if 0.95 * dist2(c, d) < dist2(c, p) {
                s *= 0.9;
            } else {
                break;
            }
        }
        let mut rad: Vec<f64> = vec![p.0.hypot(p.1)];
        while dist2(p, d) > 1e-18 {
            let b = dir(p, d);
            if delta(h, b).abs() <= t {
                break;
            }
            h = norm360(h + if cw { t } else { -t });
            let o = polar(h, s);
            p = (p.0 + o.0, p.1 + o.1);
            if dist2(p, d) <= s * s {
                p = d;
            }
            self.push(p, h);
            if self.full() {
                break;
            }
            if avoid {
                rad.push(p.0.hypot(p.1));
                let n = rad.len();
                if n >= 3 && rad[n - 3] < rad[n - 2] && rad[n - 2] > rad[n - 1] {
                    break;
                }
            }
        }
    }

    /// Хвост для проверок обхода: близкая к границе круга точка отодвигается наружу.
    fn shifted_tail(&self, rc: f64) -> Pt {
        let (s, _) = self.tail();
        let r = s.0.hypot(s.1);
        if (r - rc).abs() <= 2.0 && r > 0.0 {
            let k = (rc + 2.0) / r;
            (s.0 * k, s.1 * k)
        } else {
            s
        }
    }

    /// Путь к `d` с обходом безопасного круга звезды радиуса `rc`, с привязкой конца к `d`.
    pub fn around(&mut self, d: Pt, rc: f64) {
        self.around_with(d, rc, true);
    }

    /// Путь приказа к `d` в звезде игрока: последняя прямая — без
    /// привязки, затем растяжение до 200 узлов и только потом привязка последнего узла к `d`. Иначе предпоследний узел —
    /// место посадки и стыковки — смещён на 0,4…0,8.
    pub fn around_stretched(&mut self, d: Pt, rc: f64) {
        self.inner_stretch = true;
        self.around_with(d, rc, false);
        self.stretch();
        self.attach(d);
    }

    pub fn around_follow(&mut self, d: Pt, rc: f64, stretch: bool) {
        self.inner_stretch = stretch;
        self.around_with(d, rc, false);
    }

    /// Прямой «обычный путь» обхода: в звезде игрока — с растяжением перед привязкой.
    fn ordinary_inner(&mut self, d: Pt) {
        self.turn(d, false);
        self.straight(d);
        if self.inner_stretch {
            self.stretch();
        }
        self.attach(d);
    }

    fn around_with(&mut self, d: Pt, rc: f64, attach_end: bool) {
        let mut s = self.shifted_tail(rc);
        if s.0.hypot(s.1) < 1e-9 || !crosses(s, d, rc) {
            self.ordinary_inner(d);
            return;
        }
        let (mut t1, mut t2) = pick_tangents(s, d, rc);
        if s.0 * s.0 + s.1 * s.1 < (2.0 * rc) * (2.0 * rc) {
            self.turn(t1, true);
            if self.full() {
                return;
            }
            s = self.shifted_tail(rc);
            // Сюда же — разворот, который завёл корабль внутрь круга (п. 4): своего растяжения здесь нет.
            if !crosses(s, d, rc) {
                self.ordinary(d);
                return;
            }
            let (sl, sr) = tangents(s, rc);
            let (dl, dr) = tangents(d, rc);
            let n1 = if dist2(sl, t1) <= dist2(sr, t1) {
                sl
            } else {
                sr
            };
            let n2 = if dist2(dl, n1) <= dist2(dr, n1) {
                dl
            } else {
                dr
            };
            t1 = n1;
            t2 = n2;
        }
        self.ordinary(t1);
        if self.full() {
            return;
        }
        self.arc(t2, rc);
        if self.full() {
            return;
        }
        self.straight(d);
        if attach_end {
            self.attach(d);
        }
    }

    /// Дуга по безопасному кругу к конечной касательной.
    fn arc(&mut self, t2: Pt, rc: f64) {
        let (cur, _) = self.tail();
        let mut f = dir((0.0, 0.0), cur);
        let g = dir((0.0, 0.0), t2);
        let gap = delta(f, g);
        if gap.abs() <= 5.0 {
            self.ordinary(t2);
            return;
        }
        let step = self.mv.s * 180.0 / (PI_GAME * rc);
        let dlt = if gap >= 0.0 { step } else { -step };
        while f != g && !self.full() {
            f = norm360(f + dlt);
            if delta(f, g).abs() < dlt.abs() {
                f = g;
            }
            let p = polar(f, rc);
            self.push(p, norm360(f + if dlt > 0.0 { 90.0 } else { -90.0 }));
        }
    }
}

/// Пара касательных: начальная и конечная.
fn pick_tangents(s: Pt, d: Pt, rc: f64) -> (Pt, Pt) {
    let (sl, sr) = tangents(s, rc);
    let (dl, dr) = tangents(d, rc);
    if dist2(sl, dr) < dist2(sr, dl) {
        (sl, dr)
    } else {
        (sr, dl)
    }
}

/// Сторона поворота в режиме обхода: чтобы корабль не пошёл на звезду.
fn avoid_clockwise(p: Pt, h: f64, d: Pt) -> bool {
    let a1 = dir(p, (0.0, 0.0));
    let a2 = dir(p, d);
    let r1 = dir((0.0, 0.0), p);
    let r2 = dir((0.0, 0.0), d);
    let opposite = |a: f64, b: f64| (a < 0.0 && b > 0.0) || (a > 0.0 && b < 0.0);
    let inside = !opposite(delta_game(a1, h), delta_game(a1, a2))
        && !opposite(delta_game(a2, h), delta_game(a2, a1));
    if delta_game(r1, r2) <= 0.0 {
        inside
    } else {
        !inside
    }
}

/// Узлы гиперперехода: `число шагов` равных узлов по курсу `h`. Уход — узлы короче, приход — длиннее. Счёт — в 24
/// битах, каждый узел — от предыдущего.
pub fn hyper_nodes(p0: Pt, h: f64, steps: usize, departure: bool) -> Vec<Node> {
    hyper_nodes_after(p0, h, steps, departure, 0)
}

/// Те же узлы после разворота из `turned` узлов в звезде игрока: их `число шагов − I`,
/// `I = min(100, turned mod 200)`, — разворот и уход укладываются в одни сутки.
pub fn hyper_nodes_after(
    p0: Pt,
    h: f64,
    steps: usize,
    departure: bool,
    turned: usize,
) -> Vec<Node> {
    let count = steps - (turned % 200).min(100).min(steps - 1);
    let n = count as f64;
    let m = r24(1.0 / r24(200.0 * r24(1.0 / steps as f64)));
    let big = r24(300.0 / n);
    let q = r24(r24(big - m) / n);
    let len = if departure { r24(m + q) } else { r24(big - q) };
    let a = rad24(h);
    let (sn, cs) = (r24(a.sin()), r24(a.cos()));
    let (dx, dy) = (r24(sn * len), r24(cs * len));
    let (mut x, mut y) = (r24(p0.0), r24(p0.1));
    (0..count)
        .map(|_| {
            x = r24(dx + x);
            y = r24(y - dy);
            Node { x, y, h }
        })
        .collect()
}

/// Круг на месте перед входом в дыру: `n` узлов
/// `P + r·(cos h − cos hₖ, sin h − sin hₖ)`, `hₖ = h + 360·k/n`, курс узла — `hₖ`; последний — снова `P`.
pub fn circle_nodes(p: Pt, h: f64, r: f64, n: usize) -> Vec<Node> {
    let (s0, c0) = rad(norm360(h)).sin_cos();
    (1..=n)
        .map(|k| {
            let a = norm360(h + 360.0 * k as f64 / n as f64);
            if k == n {
                return Node {
                    x: p.0,
                    y: p.1,
                    h: a,
                };
            }
            let (s, c) = rad(a).sin_cos();
            Node {
                x: p.0 + r * (c0 - c),
                y: p.1 + r * (s0 - s),
                h: a,
            }
        })
        .collect()
}
