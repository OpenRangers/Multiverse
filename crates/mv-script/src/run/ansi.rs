//! Сырой строковый буфер toansi и tounicode.
#[cfg(windows)]
fn encode(s: &str) -> Vec<u8> {
    use windows_sys::Win32::Globalization::{CP_ACP, WideCharToMultiByte};
    let input: Vec<_> = s.encode_utf16().collect();
    let Ok(len) = i32::try_from(input.len()) else {
        return Vec::new();
    };
    if len == 0 {
        return Vec::new();
    }
    let convert = |out: &mut [u8]| {
        // SAFETY: передаём длины в единицах входа и байтах выхода. При нулевой
        // длине выхода Win32 только запрашивает размер. Буферы не пересекаются.
        unsafe {
            WideCharToMultiByte(
                CP_ACP,
                0,
                input.as_ptr(),
                len,
                out.as_mut_ptr(),
                out.len() as i32,
                std::ptr::null(),
                std::ptr::null_mut(),
            )
        }
    };
    let mut out = vec![0; convert(&mut []) as usize];
    let n = convert(&mut out);
    out.truncate(n as usize);
    out
}
#[cfg(windows)]
fn decode(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
    let Ok(len) = i32::try_from(bytes.len()) else {
        return String::new();
    };
    if len == 0 {
        return String::new();
    }
    let mut out = vec![0; bytes.len()];
    // SAFETY: для каждого входного байта выделено по одной единице UTF-16.
    // Обе длины равны len, память принадлежит разным буферам.
    let n = unsafe { MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len, out.as_mut_ptr(), len) };
    String::from_utf16_lossy(&out[..n as usize])
}

// Вне Windows нет системной ACP. Для русской установки берём Windows-1251.
#[cfg(not(windows))]
fn encode(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| {
            let mut buf = [0; 4];
            let (b, _, bad) = encoding_rs::WINDOWS_1251.encode(c.encode_utf8(&mut buf));
            if bad { b'?' } else { b[0] }
        })
        .collect()
}
#[cfg(not(windows))]
fn decode(bytes: &[u8]) -> String {
    encoding_rs::WINDOWS_1251.decode(bytes).0.into_owned()
}

// Пара байтов может оказаться одиночным суррогатом. Rust String его не
// допускает. Внутри скрипта храним такие слова в частной области Unicode.
const RAW: u32 = 0xf0000;
pub(super) fn words(s: &str) -> impl Iterator<Item = u16> + '_ {
    s.chars().flat_map(|c| {
        let n = c as u32;
        let mut pair = [0; 2];
        let len = if (RAW..RAW + 2048).contains(&n) {
            pair[0] = 0xd800 + (n - RAW) as u16;
            1
        } else {
            c.encode_utf16(&mut pair).len()
        };
        pair.into_iter().take(len)
    })
}
pub(super) fn from_words(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .map(|r| {
            r.unwrap_or_else(|e| {
                char::from_u32(RAW + u32::from(e.unpaired_surrogate() - 0xd800)).unwrap()
            })
        })
        .collect()
}
pub(super) fn pack(s: &str) -> String {
    let mut b = encode(s);
    if !b.len().is_multiple_of(2) {
        b.push(0);
    }
    from_words(
        &b.as_chunks::<2>()
            .0
            .iter()
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect::<Vec<_>>(),
    )
}
pub(super) fn unpack(s: &str) -> String {
    let b: Vec<_> = words(s)
        .flat_map(u16::to_le_bytes)
        .take_while(|&b| b != 0)
        .collect();
    decode(&b)
}
