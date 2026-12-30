//! Поле ввода `Edit` в работе: каретка, клавиши, ввод знака,
//! место текста, мигание и прокрутка за кареткой.
//!
//! Слой форм рисует поле надписью: экран держит текст и позицию каретки (номер знака) и отмечает узел [`mark`];
//! рисование ([`super::draw`]) ставит текст по правилам поля и рисует каретку. Фокус — у экрана: каретку показывает
//! только поле, которому экран передал позицию.

use super::{Form, NodeId};

/// Клавиша у поля с фокусом: `←` / `→` — на знак, `Home` / `End` — в начало и конец, Backspace —
/// знак перед кареткой (с `clear_all` — Shift — весь текст), Delete — знак после. `true` — клавиша поля.
pub fn key(text: &mut String, pos: &mut usize, key: &str, clear_all: bool) -> bool {
    let n = text.chars().count();
    *pos = (*pos).min(n);
    match key {
        "ArrowLeft" => *pos = pos.saturating_sub(1),
        "ArrowRight" => *pos = (*pos + 1).min(n),
        "Home" => *pos = 0,
        "End" => *pos = n,
        "Backspace" if clear_all => {
            text.clear();
            *pos = 0;
        }
        "Backspace" => {
            if *pos > 0 {
                *pos -= 1;
                text.remove(byte_at(text, *pos));
            }
        }
        "Delete" => {
            if *pos < n {
                text.remove(byte_at(text, *pos));
            }
        }
        _ => return false,
    }
    true
}

/// Знак на место каретки, каретка — за него, если длина меньше `max`; шрифт и правило экрана
/// проверяет вызывающий. `true` — знак встал.
pub fn insert(text: &mut String, pos: &mut usize, c: char, max: usize) -> bool {
    let n = text.chars().count();
    if n >= max {
        return false;
    }
    *pos = (*pos).min(n);
    text.insert(byte_at(text, *pos), c);
    *pos += 1;
    true
}

fn byte_at(s: &str, k: usize) -> usize {
    s.char_indices().nth(k).map_or(s.len(), |(i, _)| i)
}

/// Узел `id` — поле ввода: текст — по месту поля, каретка перед знаком `caret` (`None` — у поля нет
/// фокуса), `scroll` — прокрутка за кареткой.
pub fn mark(form: &mut Form, id: NodeId, caret: Option<usize>, scroll: bool) {
    let p = &mut form.nodes[id].p;
    p.insert("MvEdit".into(), "True".into());
    match caret {
        Some(k) => p.insert("MvCaret".into(), k.to_string()),
        None => p.remove("MvCaret"),
    };
    if scroll {
        p.insert("MvEditScroll".into(), "True".into());
    } else {
        p.remove("MvEditScroll");
    }
}

/// Узел `id` снова надпись: место текста — по её правилам, каретки нет.
pub fn unmark(form: &mut Form, id: NodeId) {
    for k in ["MvEdit", "MvCaret", "MvEditScroll"] {
        form.nodes[id].p.remove(k);
    }
}

/// Фаза мигания: общая на окно, «видна» и «не видна» по 200 мс, первая — «видна».
pub fn blink_on(now_ms: u64) -> bool {
    (now_ms / 200).is_multiple_of(2)
}

/// Первый видимый знак при прокрутке: наименьший `F`, при котором сумма ходов знаков от `F` до
/// `min(позиция, длина − 1)` включительно меньше `w − 2`.
pub fn first_visible(adv: &[i32], pos: usize, w: i32) -> usize {
    let Some(last) = adv.len().checked_sub(1).map(|l| pos.min(l)) else {
        return 0;
    };
    let mut sum: i32 = adv[..=last].iter().sum();
    let mut f = 0;
    while f <= last && sum >= w - 2 {
        sum -= adv[f];
        f += 1;
    }
    f
}
