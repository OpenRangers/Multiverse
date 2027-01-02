use crate::fmath::DetMath;

#[allow(clippy::approx_constant)]
pub const PI: f64 = 3.141_592_6;

/// `рад(a)`: больше 180 — сперва минус 360.
pub fn rad(a: f64) -> f64 {
    let a = if a > 180.0 { a - 360.0 } else { a };
    a * PI / 180.0
}

/// `град(r)`: меньше 0 — плюс 360.
pub fn deg(r: f64) -> f64 {
    let d = r * 180.0 / PI;
    if d < 0.0 { d + 360.0 } else { d }
}

/// `норм(a)` — к `[0, 360)` прибавлением или вычитанием 360; аргумент и итог — `f32`.
pub fn norm(a: f64) -> f64 {
    if !a.is_finite() {
        return 0.0;
    }
    let mut a = if a.abs() > 1440.0 { a % 360.0 } else { a } as f32;
    while a < 0.0 {
        a += 360.0;
    }
    while a >= 360.0 {
        a -= 360.0;
    }
    f64::from(a)
}

/// `разн(от, к)` = `к − от`; при `от < 180` и разности больше 180 — минус 360, при `от ≥ 180` и разности меньше −180 —
/// плюс 360. Несимметрична.
pub fn diff(from: f64, to: f64) -> f64 {
    let d = to - from;
    if from < 180.0 && d > 180.0 {
        d - 360.0
    } else if from >= 180.0 && d < -180.0 {
        d + 360.0
    } else {
        d
    }
}

/// Азимут на плоскости: 0 — «вверх» (к `−y`), по часовой.
pub fn azimuth_2d(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    deg((bx - ax).datan2(-(by - ay)))
}

/// `ремап(v; a, b; c, d)`: `c` при `v ≤ a`, `d` при `v ≥ b`, между — линейно.
pub fn remap(v: f64, a: f64, b: f64, c: f64, d: f64) -> f64 {
    if v <= a {
        c
    } else if v >= b {
        d
    } else {
        c + (v - a) / (b - a) * (d - c)
    }
}

/// Точка шара `(λ, φ)` радиуса `r` в пространстве.
pub fn to_xyz(lon: f64, polar: f64, r: f64) -> [f64; 3] {
    let (l, p) = (rad(lon), rad(polar));
    [
        p.dsin() * r * l.dsin(),
        -p.dcos() * r,
        -p.dsin() * r * l.dcos(),
    ]
}

/// Обратно: `(λ, φ)` точки пространства (не в центре).
pub fn from_xyz(v: [f64; 3]) -> (f64, f64) {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let polar = deg((-v[1] / len).clamp(-1.0, 1.0).dacos());
    let lon = deg(PI - v[0].datan2(v[2]));
    (lon, polar)
}

/// Состояние объекта на шаре.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pos {
    pub lon: f64,
    pub polar: f64,
    pub course: f64,
}

impl Pos {
    /// Перенос по дуге большого круга на `s`: отрицательное `s` — назад, курс сохраняется.
    pub fn moved(self, s: f64, r: f64) -> Pos {
        if s < 0.0 {
            let back = Pos {
                course: norm(self.course + 180.0),
                ..self
            }
            .moved(-s, r);
            return Pos {
                course: norm(back.course + 180.0),
                ..back
            };
        }
        let alpha = s / r;
        let theta = rad(self.polar);
        let b = rad(self.course);
        let theta2 = (theta.dcos() * alpha.dcos() + theta.dsin() * alpha.dsin() * b.dcos())
            .clamp(-1.0, 1.0)
            .dacos();
        let k = if theta2 < 0.00001 {
            99_999_999.0
        } else {
            1.0 / theta2.dsin()
        };
        let dl = ((theta.dsin() * alpha.dcos() - theta.dcos() * alpha.dsin() * b.dcos()) * k)
            .clamp(-1.0, 1.0)
            .dacos();
        let bs = ((alpha.dsin() * theta.dcos() - alpha.dcos() * theta.dsin() * b.dcos()) * k)
            .clamp(-1.0, 1.0)
            .dacos();
        let (course, lon) = if self.course > 180.0 {
            (norm(deg(PI + bs)), norm(self.lon - deg(dl)))
        } else {
            (norm(deg(PI - bs)), norm(self.lon + deg(dl)))
        };
        Pos {
            lon,
            polar: deg(theta2),
            course,
        }
    }

    /// Перенос «вдоль направления» `dir` с сохранением поворота корпуса относительно направления.
    pub fn moved_along(self, dir: f64, s: f64, r: f64) -> Pos {
        let turn = diff(dir, self.course);
        let m = Pos {
            course: dir,
            ..self
        }
        .moved(s, r);
        Pos {
            course: norm(m.course + turn),
            ..m
        }
    }

    /// Расстояние по поверхности до точки `(lon, polar)` и азимут к ней относительно курса.
    pub fn toward(self, lon: f64, polar: f64, r: f64) -> (f64, f64) {
        let d = rad(norm(lon - self.lon));
        let (t1, t2) = (rad(self.polar), rad(polar));
        let c = (t2.dcos() * t1.dcos() + t2.dsin() * t1.dsin() * d.dcos()).clamp(-1.0, 1.0);
        let alpha = c.dacos();
        if alpha == 0.0 {
            return (0.0, diff(self.course, 0.0));
        }
        let mut a = ((t1.dsin() * t2.dcos() - t1.dcos() * t2.dsin() * d.dcos()) / alpha.dsin())
            .clamp(-1.0, 1.0)
            .dacos();
        if diff(self.lon, lon) < 0.0 {
            a = -a;
        }
        (alpha * r, diff(self.course, deg(a)))
    }
}
