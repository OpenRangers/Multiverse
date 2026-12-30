//! «Деньги размера» галактики: мини, малые, средние, большие, огромные — одна формула
//! `x = Round(К · д · Ф[м])`, выше порога `П` — `Round((x − П) · 0,3) + П`; `К` — средний капитал рейнджеров, `м` —
//! масштаб (владелец 0…7). Тяг ГПСЧ нет.

use crate::model::World;
use crate::path::r24;

/// Размер суммы: доля `д` и порог `П`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Mini,
    Small,
    Average,
    Big,
    Huge,
}

/// Сумма размера `size` масштаба `owner` при среднем капитале `k`.
pub fn size_money(k: i64, size: Size, owner: u8) -> i64 {
    size_money_with(&Default::default(), k, size, owner)
}
fn size_money_with(rules: &crate::balance::Economy, k: i64, size: Size, owner: u8) -> i64 {
    let (d, limit) = rules.money[size as usize];
    let cap = limit as f64;
    capped_money(
        k as f64,
        d,
        rules.owner_price[usize::from(owner.min(7))],
        cap,
        rules.excess,
    )
}

/// `x = Round(f32(f32(К · д) · Ф))`, выше порога — `Round(f32((x − П) · 0,3)) + П`: итог каждого
/// действия — 24 бита, множитель владельца хранится в `f32`, прочие постоянные — без потери.
pub(crate) fn capped_money(k: f64, d: f64, owner: f64, cap: f64, excess: f64) -> i64 {
    let x = r24(r24(k * d) * r24(owner)).round_ties_even();
    if x > cap {
        r24((x - cap) * excess).round_ties_even() as i64 + cap as i64
    } else {
        x as i64
    }
}

impl World {
    /// «Деньги размера» галактики по текущему среднему капиталу.
    pub fn galaxy_money(&self, size: Size, owner: u8) -> i64 {
        size_money_with(
            &self.rules.balance.economy,
            i64::from(self.ai.avg_capital.max(0)),
            size,
            owner,
        )
    }
}
