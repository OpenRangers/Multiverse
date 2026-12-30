//! Камера арены и проекция: камера — на прямой из центра шара через точку
//! наблюдения, смотрит в центр, «вверх» — точка `(λ, φ + 90)` (`r = u₀ × f`, `u = f × r`); поворот кадра на курс точки
//! наблюдения; перспектива `cos 44°·W / (sin 44°·z)`; экранная точка — от центра поля (`y` как есть, вниз);
//! глубина «перед / за горизонтом».

use crate::fmath::DetMath;
use crate::sphere::{Pos, rad, to_xyz};

/// Половина угла обзора, градусы (обзор 88°).
pub const HALF_FOV: f64 = 44.0;
/// Камера в бою — на `R + 1 300` от центра, на карте — `R + 20 000`.
pub const BATTLE_LIFT: f64 = 1300.0;
pub const MAP_LIFT: f64 = 20_000.0;

/// Точка на экране: `x`, `y` — пиксели от центра поля боя (`y` вниз), `z` — расстояние вдоль взгляда, `depth` — глубина.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Proj {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub depth: f64,
}

/// Камера: точка наблюдения, расстояние от центра, радиус шара, ширина экрана игры.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub at: Pos,
    pub dist: f64,
    pub radius: f64,
    pub width: f64,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: [f64; 3]) -> [f64; 3] {
    let l = dot(a, a).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}

impl Camera {
    /// Камера боя над точкой `at` шара радиуса `radius`.
    pub fn battle(at: Pos, radius: f64, width: f64) -> Camera {
        Camera {
            at,
            dist: radius + BATTLE_LIFT,
            radius,
            width,
        }
    }

    /// Положение камеры и оси кадра (вправо, вверх, вперёд) без поворота на курс.
    fn basis(&self) -> ([f64; 3], [f64; 3], [f64; 3], [f64; 3]) {
        let eye = to_xyz(self.at.lon, self.at.polar, self.dist);
        let fwd = unit([-eye[0], -eye[1], -eye[2]]);
        let up_ref = to_xyz(self.at.lon, self.at.polar + 90.0, 1.0);
        let right = unit(cross(up_ref, fwd));
        let up = cross(fwd, right);
        (eye, right, up, fwd)
    }

    /// Ближняя и дальняя плоскости: `D − R − 100`, `D + R + 100`.
    fn planes(&self) -> (f64, f64) {
        (
            self.dist - self.radius - 100.0,
            self.dist + self.radius + 100.0,
        )
    }

    /// Глубина точки на расстоянии `z` вдоль взгляда: `Q·(z − n) / (sin 44°·z)`, `Q = sin 44° / (1 − n/f)`.
    pub fn depth_of(&self, z: f64) -> f64 {
        let (n, f) = self.planes();
        let s = rad(HALF_FOV).dsin();
        let q = s / (1.0 - n / f);
        q * (z - n) / (s * z)
    }

    /// Проекция точки пространства; за камерой (`z ≤ 0`) — нет.
    pub fn project(&self, p: [f64; 3]) -> Option<Proj> {
        let (eye, right, up, fwd) = self.basis();
        let d = sub(p, eye);
        let (x, y, z) = (dot(d, right), dot(d, up), dot(d, fwd));
        if z <= 0.0 {
            return None;
        }
        let b = rad(self.at.course);
        let (xr, yr) = (x * b.dcos() + y * b.dsin(), -x * b.dsin() + y * b.dcos());
        let k = rad(HALF_FOV).dcos() * self.width / (rad(HALF_FOV).dsin() * z);
        Some(Proj {
            x: k * xr,
            y: k * yr,
            z,
            depth: self.depth_of(z),
        })
    }

    /// Радиус шара в проекции: точка `(R, 0, 0)` на глубине центра шара той же
    /// матрицей с поворотом на курс, `max(|x|, |y|)`.
    pub fn sphere_screen_radius(&self) -> f64 {
        let b = rad(self.at.course);
        let (xr, yr) = (self.radius * b.dcos(), -self.radius * b.dsin());
        let k = rad(HALF_FOV).dcos() * self.width / (rad(HALF_FOV).dsin() * self.dist);
        (k * xr).abs().max((k * yr).abs())
    }

    /// Кадр стены-барьера из `frames` кадров картинки: направление
    /// `d = Round(h / 360 · 32)` по `h = atan2(x, −y)` проекции точки, кольцо `k = Round((кадров / 32 − 1) · r / R_п)`;
    /// кадр `d + 32·k`. За камерой — 0.
    pub fn barrier_frame(&self, p: [f64; 3], frames: u32) -> u32 {
        let Some(q) = self.project(p) else {
            return 0;
        };
        let mut h = q.x.datan2(-q.y).to_degrees();
        if h < 0.0 {
            h += 360.0;
        }
        let d = ((h / 360.0 * 32.0).round() as u32) % 32;
        let rings = f64::from(frames / 32).max(1.0) - 1.0;
        let rp = self.sphere_screen_radius();
        let k = if rp > 0.0 {
            (rings * q.x.dhypot(q.y) / rp).round().clamp(0.0, rings) as u32
        } else {
            0
        };
        d + 32 * k
    }

    /// Расстояние вдоль взгляда до горизонта шара при угле `γ + shift` (`γ = asin(R / D)`, градусы): точки ближе —
    /// перед горизонтом. `shift` −15 и +15 — ближний и дальний горизонт.
    pub fn horizon_z(&self, shift: f64) -> f64 {
        let g = (self.radius / self.dist).dasin() + rad(shift);
        self.dist - g.dsin() * self.radius
    }
}
