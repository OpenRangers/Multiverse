//! Проверка разборщиков порчей: из правильного образца делаются тысячи испорченных, и на каждом
//! разборщик обязан вернуть итог или ошибку, но не упасть. Файлы модов приходят и с чужого сервера. Нужна только тестам
//! крейтов движка.

use std::panic::{AssertUnwindSafe, catch_unwind};

/// Числа, на которых ошибаются счётчики, размеры и смещения.
const WORDS: [u32; 9] = [
    0xFFFF_FFFF,
    0x7FFF_FFFF,
    0x8000_0000,
    0xFFFF_FFF0,
    0x0001_0000,
    0x0100_0000,
    99_999,
    1,
    0,
];

/// Порча номер `n`: каждая повторяется, генератор свой.
fn spoiled(sample: &[u8], n: u32) -> Vec<u8> {
    let mut x = n.wrapping_mul(0x9E37_79B9) | 1;
    let mut next = |below: usize| {
        for (a, left) in [(13, true), (17, false), (5, true)] {
            x ^= if left { x << a } else { x >> a };
        }
        x as usize % below.max(1)
    };
    let mut d = sample.to_vec();
    match n % 5 {
        0 => d.truncate(next(d.len())),
        1 => {
            for _ in 0..=next(3) {
                let at = next(d.len());
                if let Some(b) = d.get_mut(at) {
                    *b = next(256) as u8;
                }
            }
        }
        // Слова чаще всего стоят в начале файла: счётчики и смещения — в заголовке.
        2 | 3 => {
            let span = if n.is_multiple_of(2) { 256 } else { d.len() };
            let at = next(span.min(d.len())) & !3;
            let word = WORDS[next(WORDS.len())].to_le_bytes();
            if let Some(b) = d.get_mut(at..at + 4) {
                b.copy_from_slice(&word);
            }
        }
        _ => {
            let n = d.len();
            let (a, b) = (next(n), next(n).min(n.saturating_sub(16)));
            d.copy_within(a..(a + 16).min(n), b);
        }
    }
    d
}

/// Разборщик `parse` не падает ни на образце `sample`, ни на `tries` его порчах; упал — имя и номер порчи в ошибке.
pub fn check(name: &str, sample: &[u8], tries: u32, parse: impl Fn(&[u8])) {
    parse(sample);
    for n in 0..tries {
        let d = spoiled(sample, n);
        if catch_unwind(AssertUnwindSafe(|| parse(&d))).is_err() {
            panic!("{name}: разбор упал на порче {n}, {} байт", d.len());
        }
    }
}
