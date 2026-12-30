//! Буква нажатой клавиши. Под Wine таблица раскладки у winit бывает неполной: клавиша есть, набранная буква
//! пришла, а `logical_key` — «неизвестно», и не работают ни набор, ни сочетания.

use std::sync::Mutex;
use winit::{
    event::KeyEvent,
    keyboard::{Key, KeyCode, ModifiersState, PhysicalKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
};

/// Клавиша события для экранов: `logical_key`, а нет в нём буквы — набранный текст, буква без модификаторов, затем
/// латинская буква по месту клавиши. О запасном пути — строка в журнал, раз на клавишу.
pub fn of(e: &KeyEvent, mods: ModifiersState) -> Key {
    let bare = e.key_without_modifiers();
    let (key, from) = pick(
        &e.logical_key,
        e.text.as_deref(),
        &bare,
        e.physical_key,
        mods,
    );
    if e.state.is_pressed()
        && let Some(from) = from
    {
        note(e, from);
    }
    key
}

/// Сама буква в журнал не пишется: набирают и пароли.
fn note(e: &KeyEvent, from: &str) {
    static SEEN: Mutex<Vec<PhysicalKey>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|p| p.into_inner());
    if seen.contains(&e.physical_key) {
        return;
    }
    seen.push(e.physical_key);
    eprintln!(
        "клавиша {:?}: в раскладке {:?}, взято — {from}; раскладка {:#x}",
        e.physical_key,
        e.logical_key,
        layout()
    );
}

#[cfg(windows)]
fn layout() -> usize {
    // SAFETY: функция только читает раскладку своего потока.
    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout(0) }.0 as usize
}

#[cfg(not(windows))]
fn layout() -> usize {
    0
}

/// Выбор [`of`] и откуда буква (`None` — как у winit).
fn pick(
    logical: &Key,
    text: Option<&str>,
    bare: &Key,
    code: PhysicalKey,
    mods: ModifiersState,
) -> (Key, Option<&'static str>) {
    let latin = match code {
        PhysicalKey::Code(c) => latin(c),
        PhysicalKey::Unidentified(_) => None,
    };
    let lost = match logical {
        Key::Unidentified(_) => true,
        // Буквенная клавиша под чужим именем: код Windows у неё занят другой клавишей.
        Key::Named(_) => latin.is_some(),
        Key::Character(_) | Key::Dead(_) => false,
    };
    if !lost {
        return (logical.clone(), None);
    }
    if let Some(t) = text.filter(|t| !t.is_empty() && !t.chars().any(char::is_control)) {
        return (Key::Character(t.into()), Some("набранный текст"));
    }
    // `Ctrl+Alt` (`AltGr`) без своего знака молчит и в Windows; имя клавиши без текста — её собственное.
    if (mods.control_key() && mods.alt_key()) || matches!(logical, Key::Named(_)) {
        return (logical.clone(), None);
    }
    let case = |s: &str| {
        if mods.shift_key() {
            s.to_uppercase()
        } else {
            s.to_string()
        }
    };
    if let Key::Character(c) = bare {
        return (
            Key::Character(case(c).into()),
            Some("буква без модификаторов"),
        );
    }
    match latin {
        Some(c) => (
            Key::Character(case(&c.to_string()).into()),
            Some("место клавиши"),
        ),
        None => (logical.clone(), None),
    }
}

/// Знак клавиши основного блока в латинской раскладке.
fn latin(c: KeyCode) -> Option<char> {
    let name = format!("{c:?}");
    if let Some(s) = name.strip_prefix("Key").or(name.strip_prefix("Digit")) {
        return s.chars().next().map(|c| c.to_ascii_lowercase());
    }
    Some(match c {
        KeyCode::Comma => ',',
        KeyCode::Period => '.',
        KeyCode::Semicolon => ';',
        KeyCode::Quote => '\'',
        KeyCode::BracketLeft => '[',
        KeyCode::BracketRight => ']',
        KeyCode::Backquote => '`',
        KeyCode::Minus => '-',
        KeyCode::Equal => '=',
        KeyCode::Slash => '/',
        KeyCode::Backslash => '\\',
        _ => return None,
    })
}
