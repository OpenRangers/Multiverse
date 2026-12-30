use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rng {
    seed: u32,
}

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self { seed }
    }

    /// Поток, производный от этого: для звезды, системы и т. п. Не сдвигает этот поток.
    pub fn derive(&self, salt: u32) -> Self {
        let mut s = self.seed ^ salt.wrapping_mul(0x9E37_79B9);
        s = s.rotate_left(13).wrapping_mul(0x85EB_CA6B) ^ salt;
        Self { seed: s }
    }

    pub fn seed(&self) -> u32 {
        self.seed
    }

    fn step(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(0x0808_8405).wrapping_add(1);
        self.seed
    }

    /// Целое в `[0, n)`; при `n == 0` — 0.
    pub fn below(&mut self, n: u32) -> u32 {
        let s = self.step();
        ((u64::from(s) * u64::from(n)) >> 32) as u32
    }

    /// Целое в `[lo, hi]` включительно.
    pub fn range(&mut self, lo: i32, hi: i32) -> i32 {
        if hi <= lo {
            return lo;
        }
        let span = (i64::from(hi) - i64::from(lo) + 1) as u32;
        lo + self.below(span) as i32
    }

    /// Дробное `f32(s / 2³²)`: игра считает с точностью x87 24 бита, поэтому у самого края
    /// возможна 1,0.
    pub fn unit(&mut self) -> f64 {
        f64::from((f64::from(self.step()) / 4_294_967_296.0) as f32)
    }

    /// Истина с вероятностью `p` (0..1).
    pub fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }
}
