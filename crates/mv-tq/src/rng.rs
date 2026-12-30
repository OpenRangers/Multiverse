/// Генератор квеста: `Random(n)` и `Random()` Delphi, каждый вызов — одна тяга.
pub trait TqRng {
    /// Целое в `[0, n)`; при `n == 0` — 0.
    fn below(&mut self, n: u32) -> u32;
    /// Дробь в `[0, 1)`.
    fn unit(&mut self) -> f64;
    /// Тяг с начала.
    fn draws(&self) -> u64;
}

/// Генератор прохождения: вид `Random` Delphi (`mv_core::Rng`), зерно — из четырёх чисел.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct QuestRng {
    rng: mv_core::Rng,
    draws: u64,
}

impl QuestRng {
    pub fn new(seed: u32) -> Self {
        Self {
            rng: mv_core::Rng::new(seed),
            draws: 0,
        }
    }

    /// Зерно прохождения: зерно партии, номер игрока, номер квеста, день взятия задания —
    /// перемешаны последовательными производными потоками `mv_core::Rng::derive`.
    pub fn for_quest(party_seed: u32, player: u32, quest: u32, day: u32) -> Self {
        let r = mv_core::Rng::new(party_seed)
            .derive(player.wrapping_add(1))
            .derive(quest.wrapping_add(0x51_7E57))
            .derive(day.wrapping_add(0xDA7));
        Self { rng: r, draws: 0 }
    }
}

impl TqRng for QuestRng {
    fn below(&mut self, n: u32) -> u32 {
        self.draws += 1;
        self.rng.below(n)
    }

    fn unit(&mut self) -> f64 {
        self.draws += 1;
        self.rng.unit()
    }

    fn draws(&self) -> u64 {
        self.draws
    }
}

#[derive(Clone, Debug, Default)]
pub struct ZeroRng {
    pub draws: u64,
}

impl TqRng for ZeroRng {
    fn below(&mut self, _n: u32) -> u32 {
        self.draws += 1;
        0
    }

    fn unit(&mut self) -> f64 {
        self.draws += 1;
        0.0
    }

    fn draws(&self) -> u64 {
        self.draws
    }
}
