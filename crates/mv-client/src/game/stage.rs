//! Кто над кем в одном слое экрана системы и где стоит планета-шар.
use crate::gfx::Draw;
use mv_film::Pose;
use std::cmp::Reverse;
use std::collections::HashMap;

/// Очередь появления на сцене: кто встал раньше, тот сверху; ушедший и вернувшийся — снова последний.
#[derive(Default)]
pub(super) struct Order(Vec<u32>);

impl Order {
    /// Кадр: `now` — кто на сцене, по порядку списка звезды.
    pub(super) fn step(&mut self, now: &[u32]) {
        if self.0 == now {
            return;
        }
        self.0.retain(|id| now.contains(id));
        for id in now {
            if !self.0.contains(id) {
                self.0.push(*id);
            }
        }
    }

    /// Поставить по очереди появления; кого на сцене нет — в конец.
    pub(super) fn sort<T>(&self, list: &mut [T], id: impl Fn(&T) -> u32) {
        list.sort_by_cached_key(|t| {
            let id = id(t);
            self.0.iter().position(|x| *x == id).unwrap_or(usize::MAX)
        });
    }
}

/// Очереди появления кораблей (со станциями) и предметов; открытие экрана ставит всех заново.
#[derive(Default)]
pub(super) struct Stage {
    pub ships: Order,
    pub items: Order,
}

impl Stage {
    /// Корабли `ships` и погибшие прошлых суток `dying`, чей взрыв ещё идёт, снизу вверх: место на сцене те сохраняют.
    pub(super) fn back_to_front<'a, T>(
        &self,
        ships: &'a [Pose],
        dying: impl Iterator<Item = (&'a Pose, Option<T>)>,
    ) -> Vec<(&'a Pose, Option<T>)> {
        let mut all: Vec<_> = ships.iter().map(|s| (s, None)).chain(dying).collect();
        self.ships.sort(&mut all, |s| s.0.id);
        all.reverse();
        all
    }
}

/// Слой `Weapon` кадра: у каждого рисунка — сколько тактов назад поставлен его эффект; сверху — поставленный раньше, из
/// поставленных вместе — первый.
#[derive(Default)]
pub(super) struct Pile {
    pub draws: Vec<Draw>,
    parts: Vec<(i64, usize)>,
}

impl Pile {
    /// Дальше в [`Pile::draws`] — рисунок эффекта возраста `age`.
    pub(super) fn part(&mut self, age: i64) {
        self.parts.push((age, self.draws.len()));
    }

    pub(super) fn lay(self, out: &mut Vec<Draw>) {
        let ends = (self.parts.iter().skip(1).map(|p| p.1)).chain([self.draws.len()]);
        let mut parts: Vec<_> = (self.parts.iter().zip(ends))
            .enumerate()
            .map(|(k, (&(age, from), to))| ((age, Reverse(k)), from..to))
            .collect();
        parts.sort_by_key(|p| p.0);
        for (_, r) in parts {
            out.extend_from_slice(&self.draws[r]);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Spot {
    /// Место: дробное, после первой смены — целое. Вокруг него — орбиты спутников.
    pub center: (f32, f32),
    cut: (f32, f32),
}

impl Spot {
    fn new((x, y): (f32, f32)) -> Self {
        Self {
            center: (x, y),
            cut: (x.trunc(), y.trunc()),
        }
    }

    /// Точка шара: `Round`, половина — к чётному (у целой — она сама).
    pub(super) fn ball(&self) -> (f32, f32) {
        (
            self.center.0.round_ties_even(),
            self.center.1.round_ties_even(),
        )
    }
}

#[derive(Default)]
pub(super) struct Spots(HashMap<u32, Spot>);

impl Spots {
    /// Планета в кадре; `restart` — экран открыт или плёнка началась.
    pub(super) fn place(&mut self, p: &Pose, restart: bool) -> Spot {
        let at = (p.x, p.y);
        let s = self.0.entry(p.id).or_insert_with(|| Spot::new(at));
        if restart {
            *s = Spot::new(at);
        }
        let cut = (at.0.trunc(), at.1.trunc());
        if s.cut != cut {
            (s.center, s.cut) = (cut, cut);
        }
        *s
    }
}
