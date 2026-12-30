//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.

/// Заголовок разбирается из первых 8 КБ (буфер движка).
const HDR_MAX: usize = 8192;
/// Пропусков не больше 16 (`SFLVolatile skip[16]`).
const MAX_SKIP: usize = 16;

fn u32_at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn u16_at(d: &[u8], o: usize) -> usize {
    usize::from(u16::from_le_bytes([d[o], d[o + 1]]))
}

/// Пары (смещение, длина) пропускаемых байтов — 32-битной арифметикой движка, с его пределами: на краях три реализации отвечают одинаково.
fn volatile(d: &[u8]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let hlen = d.len().min(HDR_MAX);
    if hlen < 0x40 || d[0] != b'M' || d[1] != b'Z' {
        return out;
    }
    let pe32 = u32_at(d, 0x3C);
    if pe32 as usize > hlen || pe32.wrapping_add(0x18) as usize > hlen {
        return out;
    }
    let pe = pe32 as usize;
    if &d[pe..pe + 4] != b"PE\0\0" {
        return out;
    }
    let nsec = u16_at(d, pe + 6);
    let optsz = u16_at(d, pe + 20);
    let opt = pe + 24;
    if opt + optsz + nsec * 40 > hlen || nsec == 0 || nsec > 96 {
        return out;
    }
    if u16_at(d, opt) != 0x10B {
        return out;
    }
    let ddir = opt + 96;
    if ddir + 16 * 8 > opt + optsz {
        return out;
    }
    let sec = opt + optsz;
    // Разделы: адрес в памяти, размер на диске, смещение на диске.
    let sections: Vec<(u32, u32, u32)> = (0..nsec)
        .map(|i| {
            let b = sec + i * 40;
            (u32_at(d, b + 12), u32_at(d, b + 16), u32_at(d, b + 20))
        })
        .collect();
    let raw = |rva: u32| {
        sections.iter().find_map(|&(va, size, ptr)| {
            let span = if size != 0 { size } else { 1 };
            (va <= rva && rva < va.wrapping_add(span)).then(|| ptr.wrapping_add(rva - va))
        })
    };
    out.push((pe as u32 + 8, 4));
    // Экспорт и настройки загрузки: +4 — их время.
    for k in [0usize, 10] {
        if out.len() >= MAX_SKIP {
            break;
        }
        let rva = u32_at(d, ddir + k * 8);
        if rva != 0
            && let Some(at) = raw(rva)
        {
            out.push((at.wrapping_add(4), 4));
        }
    }
    let (drva, dsz) = (u32_at(d, ddir + 48), u32_at(d, ddir + 52));
    if drva != 0 && dsz != 0 && out.len() < MAX_SKIP {
        let doff = raw(drva).unwrap_or(0);
        // Таблица читается в буфер 512 байт: иначе считается весь файл.
        if doff == 0 || dsz > 512 || u64::from(doff) + u64::from(dsz) > d.len() as u64 {
            return Vec::new();
        }
        out.push((doff, dsz));
        let t = doff as usize;
        let mut e = 0usize;
        while e + 28 <= dsz as usize && out.len() < MAX_SKIP {
            let (szd, praw) = (u32_at(d, t + e + 16), u32_at(d, t + e + 24));
            if praw != 0 && szd != 0 {
                out.push((praw, szd));
            }
            e += 28;
        }
    }
    out
}

pub fn of_bytes(bytes: &[u8]) -> String {
    let mut d = bytes.to_vec();
    for (off, len) in volatile(bytes) {
        let end = u64::from(off) + u64::from(len);
        if len == 0 || end > 0xFFFF_FFFF {
            continue;
        }
        for p in u64::from(off)..end.min(d.len() as u64) {
            d[p as usize] = 0;
        }
    }
    let mut h: u32 = 2_166_136_261;
    for b in d {
        h = (h ^ u32::from(b)).wrapping_mul(16_777_619);
    }
    format!("{h:08X}")
}

/// Штамп файла; файла нет — пусто (`BuildStamp.Of`).
pub fn of_file(path: &std::path::Path) -> String {
    std::fs::read(path)
        .map(|d| of_bytes(&d))
        .unwrap_or_default()
}
