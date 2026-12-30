use crate::{Error, Result};

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// Как были упакованы данные карты.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Packing {
    /// PSD, сжатие 0 — плоскости как есть.
    Raw,
    /// PSD, сжатие 1 — PackBits по строкам.
    PackBits,
    /// PNG под видом PSD (переведён в индексы и палитру).
    Png,
}

/// Карта PSD: индексы, палитра и вторая байтовая карта.
#[derive(Clone, PartialEq, Eq)]
pub struct Psd {
    pub w: u32,
    pub h: u32,
    /// Число каналов в файле (у PNG — 1 или 2 по наличию альфы).
    pub channels: u16,
    pub packing: Packing,
    /// 256 записей `[R, G, B]`.
    pub palette: Vec<[u8; 3]>,
    /// Канал 0 — индексы цвета, `w·h` байт, строки сверху вниз.
    pub index: Vec<u8>,
    /// Канал 1, если он есть, `w·h` байт.
    pub ch1: Option<Vec<u8>>,
}

impl std::fmt::Debug for Psd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Psd({}x{}, каналов {}, {:?})",
            self.w, self.h, self.channels, self.packing
        )
    }
}

impl Psd {
    /// Палитра тройками `R, G, B` подряд (768 байт) — как в тестовых векторах спецификации.
    pub fn palette_rgb(&self) -> Vec<u8> {
        self.palette.iter().flatten().copied().collect()
    }

    /// Индекс цвета в точке `(x, y)`.
    pub fn at(&self, x: u32, y: u32) -> u8 {
        self.index[(y as usize) * (self.w as usize) + x as usize]
    }
}

fn bad(s: impl Into<String>) -> Error {
    Error::Bad(format!("PSD: {}", s.into()))
}

fn be16(d: &[u8], off: usize) -> Result<u16> {
    d.get(off..off + 2)
        .map(|b| u16::from_be_bytes([b[0], b[1]]))
        .ok_or_else(|| bad(format!("конец файла на смещении {off}")))
}

fn be32(d: &[u8], off: usize) -> Result<u32> {
    d.get(off..off + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| bad(format!("конец файла на смещении {off}")))
}

/// Это PNG (по первым байтам), а не PSD.
pub fn is_png(d: &[u8]) -> bool {
    d.starts_with(PNG_MAGIC)
}

/// Карта по содержимому: PSD (`8BPS`) или PNG под видом PSD.
pub fn decode(d: &[u8]) -> Result<Psd> {
    if is_png(d) {
        return from_png(d);
    }
    if d.len() < 26 || &d[..4] != b"8BPS" {
        return Err(Error::Unsupported("не PSD: нет подписи 8BPS".into()));
    }
    let version = be16(d, 4)?;
    let channels = be16(d, 12)?;
    let h = be32(d, 14)?;
    let w = be32(d, 18)?;
    let depth = be16(d, 22)?;
    let mode = be16(d, 24)?;
    if version != 1 {
        return Err(Error::Unsupported(format!("PSD версии {version}")));
    }
    if depth != 8 || mode != 2 {
        return Err(Error::Unsupported(format!(
            "PSD глубины {depth}, режима {mode} (нужны 8 и 2 — индексированные цвета)"
        )));
    }
    if channels == 0 || w == 0 || h == 0 || w > 1 << 15 || h > 1 << 15 {
        return Err(bad(format!("каналов {channels}, размер {w}x{h}")));
    }
    // Блок цветов — палитра.
    let mut p = 26usize;
    let cm_len = be32(d, p)? as usize;
    if cm_len != 768 {
        return Err(bad(format!("блок цветов {cm_len} байт, а не 768")));
    }
    let pal = d
        .get(p + 4..p + 4 + 768)
        .ok_or_else(|| bad("палитра за концом файла"))?;
    let palette = (0..256)
        .map(|i| [pal[i], pal[256 + i], pal[512 + i]])
        .collect();
    p += 4 + cm_len;
    // Блок ресурсов изображения и блок слоёв — пропустить по длине.
    for what in ["ресурсов", "слоёв"] {
        let len = be32(d, p)? as usize;
        p = p
            .checked_add(4 + len)
            .filter(|&e| e <= d.len())
            .ok_or_else(|| bad(format!("блок {what} за концом файла")))?;
    }
    let compression = be16(d, p)?;
    p += 2;
    let n = (w as usize) * (h as usize);
    // Нужны только каналы 0 и 1; остальные (если есть) не читаются.
    let keep = usize::from(channels.min(2));
    let mut planes: Vec<Vec<u8>> = Vec::with_capacity(keep);
    let packing = match compression {
        0 => {
            for c in 0..keep {
                let s = d
                    .get(p + c * n..p + (c + 1) * n)
                    .ok_or_else(|| bad(format!("канал {c} за концом файла")))?;
                planes.push(s.to_vec());
            }
            Packing::Raw
        }
        1 => {
            let rows = usize::from(channels) * (h as usize);
            let table = d
                .get(p..p + rows * 2)
                .ok_or_else(|| bad("таблица длин строк за концом файла"))?;
            let lens: Vec<usize> = table
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| usize::from(u16::from_be_bytes(*b)))
                .collect();
            let mut q = p + rows * 2;
            for c in 0..keep {
                // Байт серии даёт не больше 128 точек.
                let mut plane = Vec::with_capacity(n.min(d.len().saturating_mul(128)));
                for y in 0..h as usize {
                    let len = lens[c * (h as usize) + y];
                    let src = d
                        .get(q..q + len)
                        .ok_or_else(|| bad(format!("строка {y} канала {c} за концом файла")))?;
                    unpack_row(src, w as usize, &mut plane)
                        .map_err(|e| bad(format!("строка {y} канала {c}: {e}")))?;
                    q += len;
                }
                planes.push(plane);
            }
            Packing::PackBits
        }
        other => return Err(Error::Unsupported(format!("PSD со сжатием {other}"))),
    };
    let mut it = planes.into_iter();
    let index = it.next().unwrap_or_default();
    let ch1 = it.next();
    Ok(Psd {
        w,
        h,
        channels,
        packing,
        palette,
        index,
        ch1,
    })
}

/// Одна строка PackBits: дописывает ровно `w` байт в `out` (лишний хвост строки отбрасывается).
fn unpack_row(src: &[u8], w: usize, out: &mut Vec<u8>) -> std::result::Result<(), String> {
    let start = out.len();
    let mut i = 0usize;
    while i < src.len() && out.len() - start < w {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let k = n as usize + 1;
            let lit = src.get(i..i + k).ok_or("литерал за концом строки")?;
            out.extend_from_slice(lit);
            i += k;
        } else if n != -128 {
            let k = 1 + (-(n as i32)) as usize;
            let &v = src.get(i).ok_or("повтор за концом строки")?;
            out.extend(std::iter::repeat_n(v, k));
            i += 1;
        }
    }
    let got = out.len() - start;
    if got < w {
        return Err(format!("распаковано {got} байт из {w}"));
    }
    out.truncate(start + w);
    Ok(())
}

/// PNG под видом PSD: цвета картинки становятся палитрой (по порядку первого появления), альфа — каналом 1.
/// Больше 256 разных цветов — ошибка (такую карту вызывающий пропускает).
fn from_png(d: &[u8]) -> Result<Psd> {
    let im = image::load_from_memory(d)?.to_rgba8();
    let (w, h) = im.dimensions();
    let mut palette: Vec<[u8; 3]> = Vec::with_capacity(256);
    let mut lookup = std::collections::HashMap::<[u8; 3], u8>::new();
    let mut index = Vec::with_capacity((w as usize) * (h as usize));
    let mut alpha = Vec::with_capacity((w as usize) * (h as usize));
    for p in im.pixels() {
        let rgb = [p[0], p[1], p[2]];
        let i = match lookup.get(&rgb) {
            Some(&i) => i,
            None => {
                if palette.len() == 256 {
                    return Err(Error::Unsupported(
                        "PNG вместо PSD: больше 256 цветов".into(),
                    ));
                }
                let i = palette.len() as u8;
                palette.push(rgb);
                lookup.insert(rgb, i);
                i
            }
        };
        index.push(i);
        alpha.push(p[3]);
    }
    palette.resize(256, [0, 0, 0]);
    let ch1 = alpha.iter().any(|&a| a != 255).then_some(alpha);
    Ok(Psd {
        w,
        h,
        channels: if ch1.is_some() { 2 } else { 1 },
        packing: Packing::Png,
        palette,
        index,
        ch1,
    })
}
