/// Запись тяг: состояние до, после и вид тяги (`I`, `U`, `R`). Мир
/// ничего не читает из неё; запись идёт в своём потоке.
#[cfg(feature = "rngtrace")]
pub mod trace {
    use std::cell::RefCell;
    thread_local! {
        static T: RefCell<Vec<(u32, u32, char, &'static std::panic::Location<'static>)>> =
            const { RefCell::new(Vec::new()) };
        static CTX: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        static TC: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }
    #[track_caller]
    pub(super) fn push(s: u32, n: u32, k: char, at: &'static std::panic::Location<'static>) {
        T.with(|t| t.borrow_mut().push((s, n, k, at)));
        TC.with(|t| t.borrow_mut().push(CTX.with(|c| c.get())));
    }
    /// Метка места суток для следующих тяг (звезда и шаг, `sim.rs`).
    pub fn ctx(tag: u32) {
        CTX.with(|c| c.set(tag));
    }
    /// Текущая метка.
    pub fn ctx_now() -> u32 {
        CTX.with(|c| c.get())
    }
    /// Выбор серии корпуса: состояние до и после, владелец, тип, уровень, границы веса.
    pub type Pick = (u32, u32, u8, u8, i32, i32, i32);
    thread_local! {
        static PICKS: RefCell<Vec<Pick>> = const { RefCell::new(Vec::new()) };
    }
    /// Записать выбор серии.
    pub fn push_pick(p: Pick) {
        PICKS.with(|t| t.borrow_mut().push(p));
    }
    /// Забрать записанные выборы серии.
    pub fn take_picks() -> Vec<Pick> {
        PICKS.with(|t| std::mem::take(&mut *t.borrow_mut()))
    }
    /// Оценка предложения в вызове покупки: корабль, номер предложения, вид, уровень, размер,
    /// заменяемое место, `Э` старого и нового, итог (`NaN` — пропуск с причиной), причина пропуска (0 — оценено);
    /// скорость, прыжок, цена, состояние, номер предложения, серия корпуса (−1 — нет), урон и дальность.
    pub type Buy = (
        u32,
        usize,
        u8,
        u8,
        i32,
        Option<usize>,
        f64,
        f64,
        f64,
        u8,
        [i64; 9],
    );
    thread_local! {
        static BUYS: RefCell<Vec<Buy>> = const { RefCell::new(Vec::new()) };
    }
    /// Записать оценку предложения.
    pub fn push_buy(b: Buy) {
        BUYS.with(|t| t.borrow_mut().push(b));
    }
    /// Забрать записанные оценки покупки.
    pub fn take_buys() -> Vec<Buy> {
        BUYS.with(|t| std::mem::take(&mut *t.borrow_mut()))
    }
    /// Метки тяг последней записи — по одной на тягу, в порядке записи; забрать до [`take`].
    pub fn take_ctx() -> Vec<u32> {
        TC.with(|t| std::mem::take(&mut *t.borrow_mut()))
    }
    /// Забрать запись и начать новую: состояние до, после, вид тяги, место вызова.
    pub fn take() -> Vec<(u32, u32, char, &'static std::panic::Location<'static>)> {
        T.with(|t| std::mem::take(&mut *t.borrow_mut()))
    }
}

/// Состояние генератора одного корабля.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShipRng(pub u32);

impl ShipRng {
    /// Целая в `[a, b]` (границы в любом порядке): `s' = s·7981 + 567 + ⌊s / 7981⌋`, значение `a + s' mod (b−a+1)`.
    /// При `a = b` значение `a`, но состояние сдвигается.
    #[cfg_attr(feature = "rngtrace", track_caller)]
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
        #[cfg(feature = "rngtrace")]
        trace::push(s, n, 'I', std::panic::Location::caller());
        self.0 = n;
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let span = (i64::from(hi) - i64::from(lo) + 1) as u64;
        (i64::from(lo) + (u64::from(n) % span) as i64) as i32
    }

    /// Дробная в `[0, 1)`: `s' = s·7981 + 5671`, значение — дробная часть частного `s' / 10011001`, округлённого до
    /// `f32`: у `s' = 420 462 040` частное
    /// 41,9999998 становится 42, и U = 0, а не 0,9999998.
    #[cfg_attr(feature = "rngtrace", track_caller)]
    pub fn unit(&mut self) -> f64 {
        let s = self.0;
        let mut n = s.wrapping_mul(7981).wrapping_add(5671);
        if n == s {
            n = n.wrapping_mul(5331).wrapping_add(3417);
        }
        #[cfg(feature = "rngtrace")]
        trace::push(s, n, 'U', std::panic::Location::caller());
        self.0 = n;
        let v = f64::from((f64::from(n) / 10_011_001.0) as f32);
        v - v.floor()
    }

    #[cfg_attr(feature = "rngtrace", track_caller)]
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
        #[cfg(feature = "rngtrace")]
        trace::push(s, n, 'R', std::panic::Location::caller());
        self.0 = n;
        let edge = |v: f64| (((1000.0 * v) as f32) + 1.0).floor() as i64;
        let (x, y) = (edge(a), edge(b));
        let (lo, hi) = if x <= y { (x, y) } else { (y, x) };
        let span = (hi - lo + 1) as u64;
        f64::from(((lo + (u64::from(n) % span) as i64) as f64 / 1000.0) as f32)
    }
}
