/// Генератор экрана: `I[a, b]` по формуле игры — `s' = s·7981 + 567 + ⌊s / 7981⌋`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRng(pub u32);

impl ScreenRng {
    /// Зерно нового объекта — все 32 бита состояния после шага `I`. Прежде приводилось к `1…2³¹ − 1`.
    pub fn seed(&mut self) -> u32 {
        self.int(0, 0);
        self.0
    }

    pub fn int(&mut self, a: i32, b: i32) -> i32 {
        let s = self.0;
        let mut n = s
            .wrapping_mul(7981)
            .wrapping_add(567)
            .wrapping_add(s / 7981);
        if n == s {
            n = n
                .wrapping_mul(7281)
                .wrapping_add(517)
                .wrapping_add(n / 7181);
        }
        self.0 = n;
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let span = (i64::from(hi) - i64::from(lo) + 1) as u64;
        (i64::from(lo) + (u64::from(n) % span) as i64) as i32
    }

    /// Дробная `F[a, b]` игры: `s' = s·7981 + 567 + ⌊s / 7931⌋`, значение `f32(m / 1000)`, `m` —
    /// целая в `[⌊f32(1000a) + 1⌋, ⌊f32(1000b) + 1⌋]`.
    pub fn real(&mut self, a: f64, b: f64) -> f64 {
        let s = self.0;
        let mut n = s
            .wrapping_mul(7981)
            .wrapping_add(567)
            .wrapping_add(s / 7931);
        if n == s {
            n = n
                .wrapping_mul(6281)
                .wrapping_add(317)
                .wrapping_add(n / 7311);
        }
        self.0 = n;
        let edge = |v: f64| (((1000.0 * v) as f32) + 1.0).floor() as i64;
        let (x, y) = (edge(a), edge(b));
        let (lo, hi) = if x <= y { (x, y) } else { (y, x) };
        let span = (hi - lo + 1) as u64;
        f64::from(((lo + (u64::from(n) % span) as i64) as f64 / 1000.0) as f32)
    }
}

/// Генератор объекта: `s := 16807·(s mod 127 773) − 2836·(s div 127 773)`, итог `|s − 1|`, затем
/// `a + итог mod (b − a + 1)`. Состояние — 32 бита, оба деления без знака, разность — низ 32 бит, модуль — со знаком.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjRng(pub u32);

impl ObjRng {
    pub fn int(&mut self, a: i32, b: i32) -> i32 {
        let s = i64::from(self.0);
        self.0 = (16807 * (s % 127_773) - 2836 * (s / 127_773)) as u32;
        let v = u64::from((self.0 as i32).wrapping_sub(1).unsigned_abs());
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let span = (i64::from(hi) - i64::from(lo) + 1) as u64;
        (i64::from(lo) + (v % span) as i64) as i32
    }
}

/// Системный генератор: `s := s·134 775 813 + 1` (`u32`), `Random(n) = s·n div 2³²`, дробь — `s / 2³²`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SysRng(pub u32);

impl SysRng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(134_775_813).wrapping_add(1);
        self.0
    }

    /// Целое `[0, n)`; `n ≤ 0` — 0.
    pub fn below(&mut self, n: i32) -> i32 {
        let s = self.next();
        if n <= 0 {
            return 0;
        }
        ((u64::from(s) * n as u64) >> 32) as i32
    }

    /// Целое `[a, b]`.
    pub fn int(&mut self, a: i32, b: i32) -> i32 {
        a + self.below(b - a + 1)
    }

    /// Дробь `[0, 1)`.
    pub fn unit(&mut self) -> f64 {
        f64::from(self.next()) / 4_294_967_296.0
    }
}
