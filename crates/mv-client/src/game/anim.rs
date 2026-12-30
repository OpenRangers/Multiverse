use crate::assets::AnimState;
use mv_core::Rng;

/// Основная анимация — с наибольшим весом, при равенстве первая.
fn main_index(states: &[AnimState]) -> usize {
    let top = states.iter().map(|s| s.weight).max();
    (states.iter())
        .position(|s| Some(s.weight) == top)
        .unwrap_or(0)
}

/// Ход анимации одного корабля.
pub struct ShipAnim {
    state: usize,
    /// Какая анимация начнётся после круга текущей.
    then: usize,
    /// Когда начался круг текущей анимации, мс; корабль за краем экрана — отодвигается вместе со временем.
    start: u64,
    /// Когда следующий выбор, мс.
    pick: u64,
    /// Прошлый кадр, мс.
    seen: u64,
    rng: Rng,
}

impl ShipAnim {
    /// Корабль появился на сцене: первая анимация со случайного кадра, выбор — сразу.
    pub fn new(id: u32, states: &[AnimState], now: u64) -> Self {
        let mut rng = Rng::new(0xA417_0000 ^ id.wrapping_mul(2_654_435_761));
        let d = states.first().map_or(1, AnimState::duration).max(1);
        let off = u64::from(rng.below(d.min(u64::from(u32::MAX)) as u32));
        Self {
            state: 0,
            then: 0,
            start: now.saturating_sub(off),
            pick: now,
            seen: now,
            rng,
        }
    }

    /// Кадр файла в момент `now` (мс); состояния — того файла, из которого лист; `shown` — корабль на экране: за краем
    /// кадры стоят, а выборы идут.
    pub fn frame(&mut self, states: &[AnimState], state_time: u64, now: u64, shown: bool) -> u32 {
        if states.is_empty() {
            return 0;
        }
        let last = states.len() - 1;
        self.state = self.state.min(last);
        self.then = self.then.min(last);
        if !shown {
            self.start += now.saturating_sub(self.seen);
        }
        self.seen = now;
        loop {
            let end = self.start + states[self.state].duration().max(1);
            if shown && end <= now && end <= self.pick {
                let main = main_index(states);
                self.state = if self.state == last { main } else { self.then };
                self.then = main;
                self.start = end;
            } else if self.pick <= now {
                self.pick += state_time.max(1);
                if self.then != last {
                    self.then = self.choose(states);
                }
            } else {
                break;
            }
        }
        states[self.state].frame_at(now.saturating_sub(self.start))
    }

    /// Случайная анимация: вероятность пропорциональна весу, с нулевым не выпадает.
    fn choose(&mut self, states: &[AnimState]) -> usize {
        let total: u32 = states.iter().map(|s| s.weight).sum();
        if total == 0 {
            return 0;
        }
        let mut k = self.rng.below(total);
        for (i, s) in states.iter().enumerate() {
            if k < s.weight {
                return i;
            }
            k -= s.weight;
        }
        0
    }
}
