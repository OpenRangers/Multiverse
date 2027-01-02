//! Буфер обмена Windows для полей ввода: текст `CF_UNICODETEXT`. Вне Windows — пусто.

/// Формат «текст UTF-16» буфера обмена.
#[cfg(windows)]
const CF_UNICODETEXT: u32 = 13;

/// Буфер обмена держит другая программа (менеджер буфера, удалённый рабочий стол): что в нём, неизвестно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Busy;

/// Текст из буфера обмена (нет текста или буфер занят — `None`).
pub fn get_text() -> Option<String> {
    read().ok().flatten()
}

/// Текст из буфера обмена: `Ok(None)` — текста в нём нет, `Err` — буфер занят.
pub fn read() -> Result<Option<String>, Busy> {
    system_get()
}

/// Положить текст в буфер обмена; `false` — не вышло (буфер занят).
pub fn set_text(s: &str) -> bool {
    system_set(s)
}

#[cfg(windows)]
fn system_get() -> Result<Option<String>, Busy> {
    use windows::Win32::Foundation::{HGLOBAL, HWND};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    // SAFETY: буфер открыт на время чтения и закрывается на всех путях; указатель блока читается до нуля в пределах
    // блока, который держит система, пока буфер открыт.
    unsafe {
        OpenClipboard(HWND::default()).map_err(|_| Busy)?;
        if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
            let _ = CloseClipboard();
            return Ok(None);
        }
        let text = (|| {
            let h = GetClipboardData(CF_UNICODETEXT).ok()?;
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() {
                return None;
            }
            let mut n = 0usize;
            while *p.add(n) != 0 {
                n += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            let _ = GlobalUnlock(g);
            Some(s)
        })();
        let _ = CloseClipboard();
        // Текст обещан, а владелец буфера его не отдал — это не пустой буфер.
        text.map(Some).ok_or(Busy)
    }
}

#[cfg(windows)]
fn system_set(s: &str) -> bool {
    use windows::Win32::Foundation::{HANDLE, HWND};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: блок выделен под `wide` целиком; после `SetClipboardData` им владеет система.
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return false;
        }
        let ok = (|| {
            EmptyClipboard().ok()?;
            let g = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).ok()?;
            let p = GlobalLock(g) as *mut u16;
            if p.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
            let _ = GlobalUnlock(g);
            SetClipboardData(CF_UNICODETEXT, HANDLE(g.0)).ok()?;
            Some(())
        })()
        .is_some();
        let _ = CloseClipboard();
        ok
    }
}

#[cfg(not(windows))]
fn system_get() -> Result<Option<String>, Busy> {
    Ok(None)
}

#[cfg(not(windows))]
fn system_set(_s: &str) -> bool {
    false
}

/// Первая строка текста без управляющих знаков (вставка в однострочное поле).
pub fn one_line(s: &str) -> String {
    s.lines()
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}
