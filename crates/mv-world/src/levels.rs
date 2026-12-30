/// Величина по уровню: 0…3 — таблица, выше — линейно (в `f32`).
pub fn linear(level: u8, t: [f64; 4]) -> f64 {
    let t = t.map(|x| x as f32);
    f64::from(match level {
        0..=3 => t[usize::from(level)],
        l => t[3] + (t[3] - t[2]) * f32::from(l - 3),
    })
}

/// Величина по уровню: 0…3 — таблица, выше — геометрически (в `f32`, степень — умножениями).
pub fn geometric(level: u8, t: [f64; 4]) -> f64 {
    let t = t.map(|x| x as f32);
    f64::from(match level {
        0..=3 => t[usize::from(level)],
        l => {
            let q = t[3] / t[2];
            (0..l - 3).fold(t[3], |v, _| v * q)
        }
    })
}

/// Целое поле, линейно: `Round` (к чётному) от продолжения.
pub fn linear_int(level: u8, t: [i32; 4]) -> i32 {
    linear(level, t.map(f64::from)).round_ties_even() as i32
}

/// Длительность событий товаров и цены топлива: 0,7 / 1,0 / 1,2 / 1,5, дальше линейно.
pub fn k_event(level: u8) -> f64 {
    crate::balance::Difficulty::default().event(level)
}

/// Срок и опыт квестов: 0,85 / 1,0 / 1,15 / 1,3, дальше линейно.
pub fn k_term(level: u8) -> f64 {
    crate::balance::Difficulty::default().term(level)
}

/// `к_арк` (награды аркады и боёв, узлы старта): 1,3 / 1,0 / 0,6 / 0,3, дальше геометрически (×½).
pub fn k_arc(level: u8) -> f64 {
    crate::balance::Difficulty::default().arcade(level)
}

/// `к_деньги` квестов: 1,2 / 1,0 / 0,7 / 0,5, дальше геометрически (×5/7).
pub fn k_money(level: u8) -> f64 {
    crate::balance::Difficulty::default().money(level)
}

/// `Мx` расхода материала исследований: 2 / 4 / 5 / 6, дальше линейно, целое.
pub fn material_max(level: u8) -> i32 {
    crate::balance::Difficulty::default().materials(level)
}
