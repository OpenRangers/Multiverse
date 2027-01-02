use crate::{Error, Result, Rgba};

fn u32_at(d: &[u8], off: usize) -> Option<u32> {
    d.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn i32_at(d: &[u8], off: usize) -> Option<i32> {
    u32_at(d, off).map(|v| v as i32)
}

fn bad(s: impl Into<String>) -> Error {
    Error::Bad(s.into())
}

/// Вид GI по заголовку: `(вид, число плоскостей)`.
pub fn kind(d: &[u8]) -> Option<(u32, u32)> {
    if d.len() < 64 || &d[..4] != b"gi\0\0" {
        return None;
    }
    Some((u32_at(d, 40)?, u32_at(d, 44)?))
}

/// Рамка картинки из заголовка: левый верхний угол на экране 1024×768 и размер `(l, t, w, h)`.
pub fn frame(d: &[u8]) -> Option<(i32, i32, u32, u32)> {
    head(d).ok().map(|h| (h.l, h.t, h.w, h.h))
}

pub fn rgb565(v: u16) -> [u8; 3] {
    [
        ((v >> 8) & 0xF8) as u8,
        ((v >> 3) & 0xFC) as u8,
        ((v << 3) & 0xF8) as u8,
    ]
}

/// Вид 0 на экране: текстуру 565 раскрывает видеокарта — старшие биты канала повторяются в
/// младших, белый — (255, 255, 255). Точки — уже раскрытые [`rgb565`]; альфа не меняется.
pub fn repeat_bits(im: &mut Rgba) {
    for p in im.px.as_chunks_mut::<4>().0 {
        p[0] |= p[0] >> 5;
        p[1] |= p[1] >> 6;
        p[2] |= p[2] >> 5;
    }
}

/// Доли `f(k)` упаковки полупрозрачных точек: `k` сложений `1/63` подряд — с их же ошибкой.
fn pack_steps() -> [f64; 64] {
    let mut sum = 0.0;
    std::array::from_fn(|k| {
        if k > 0 {
            sum += 1.0 / 63.0;
        }
        sum
    })
}

/// Перестроенная под экран картинка с прозрачностью пакуется заново в вид 2: канал — до 5 (6) бит, затем на `k = A div 4`; `A ≥ 252` — точка
/// непрозрачна, `A < 4` — её нет. Точки `im` — с прямой альфой; картинку без прозрачности не меняет.
pub fn repack(im: &mut Rgba) {
    let points = im.px.as_chunks_mut::<4>().0;
    if points.iter().all(|p| p[3] == 255) {
        return;
    }
    let f = pack_steps();
    for p in points {
        let a = p[3];
        if a < 4 {
            *p = [0; 4];
            continue;
        }
        let k = a / 4;
        for (c, drop) in p.iter_mut().zip([3u8, 2, 3]) {
            *c = if k == 63 {
                *c >> drop << drop
            } else {
                let v = (f64::from(*c >> drop) * f[usize::from(k)]) as u8;
                unpremul(v << drop, 4 * k)
            };
        }
        p[3] = if k == 63 { 255 } else { 4 * k };
    }
}

/// Картинка вида 0 без альфы: точки 565 подряд — на экране с повтором старших бит.
pub fn plain565(d: &[u8]) -> bool {
    kind(d).is_some_and(|k| k.0 == 0) && u32_at(d, 36) == Some(0)
}

/// Картинка для прямого показа: вид 0 без альфы — с повтором старших бит, прочие — как в буфере ([`decode`]).
pub fn decode_shown(d: &[u8]) -> Result<Rgba> {
    let mut im = decode(d)?;
    if plain565(d) {
        repeat_bits(&mut im);
    }
    Ok(im)
}

pub fn alpha6(a: u8) -> u8 {
    (252i32 - 4 * i32::from(a.min(63))) as u8
}

/// Снять предумножение канала.
fn unpremul(c: u8, a: u8) -> u8 {
    if a == 0 {
        c
    } else {
        ((u32::from(c) * 255 / u32::from(a)) & 0xFF) as u8
    }
}

struct Plane<'a> {
    data: &'a [u8],
    /// Положение плоскости в картинке.
    dx: i64,
    dy: i64,
}

struct Head {
    l: i32,
    t: i32,
    w: u32,
    h: u32,
    amask: u32,
}

/// Размер картинки по рамке `l, t, r, b`; больше разумного — `None`.
pub(crate) fn canvas([l, t, r, b]: [i32; 4]) -> Option<(u32, u32)> {
    let side = |a: i32, b: i32| (i64::from(b) - i64::from(a)).max(0);
    let (w, h) = (side(l, r), side(t, b));
    (w <= 16384 && h <= 16384 && w * h <= 1 << 26).then_some((w as u32, h as u32))
}

fn head(d: &[u8]) -> Result<Head> {
    if d.len() < 64 || &d[..4] != b"gi\0\0" {
        return Err(Error::NotGi("нет метки gi".into()));
    }
    let l = i32_at(d, 8).unwrap_or(0);
    let t = i32_at(d, 12).unwrap_or(0);
    let r = i32_at(d, 16).unwrap_or(0);
    let b = i32_at(d, 20).unwrap_or(0);
    let (w, h) = canvas([l, t, r, b]).ok_or_else(|| bad(format!("рамка {l},{t},{r},{b}")))?;
    Ok(Head {
        l,
        t,
        w,
        h,
        amask: u32_at(d, 36).unwrap_or(0),
    })
}

fn plane<'a>(d: &'a [u8], hd: &Head, i: usize) -> Result<Option<Plane<'a>>> {
    let base = 64 + i * 32;
    let off = u32_at(d, base).ok_or_else(|| bad("таблица плоскостей за концом"))? as usize;
    let size = u32_at(d, base + 4).unwrap_or(0) as usize;
    if off == 0 {
        return Ok(None);
    }
    let data = d
        .get(off..off + size)
        .ok_or_else(|| bad(format!("плоскость {i} за концом файла")))?;
    let pl = i32_at(d, base + 8).unwrap_or(0);
    let pt = i32_at(d, base + 12).unwrap_or(0);
    Ok(Some(Plane {
        data,
        dx: i64::from(pl) - i64::from(hd.l),
        dy: i64::from(pt) - i64::from(hd.t),
    }))
}

/// Серии строк: на каждый литерал — `f(x, y, байты точки)`; точки за краем строки пропускаются.
fn rows(s: &[u8], w: u32, h: u32, bpp: usize, mut f: impl FnMut(u32, u32, &[u8])) -> Result<()> {
    let mut p = 0usize;
    for y in 0..h {
        if p >= s.len() {
            break;
        }
        if s[p] == 0x80 {
            p += 1;
            continue;
        }
        let mut x = 0u32;
        while let Some(&c) = s.get(p) {
            p += 1;
            if c == 0 {
                break;
            }
            let k = u32::from(c & 0x7F);
            if c & 0x80 != 0 {
                let need = k as usize * bpp;
                let lit = s
                    .get(p..p + need)
                    .ok_or_else(|| bad(format!("серия строки {y} за концом")))?;
                for i in 0..k.min(w - x) {
                    let px = &lit[i as usize * bpp..(i as usize + 1) * bpp];
                    f(x + i, y, px);
                }
                p += need;
            }
            x += k;
            if x >= w {
                // Хвост строки записан полностью; признак конца строки, если есть, — съесть.
                if s.get(p) == Some(&0) {
                    p += 1;
                }
                break;
            }
        }
    }
    Ok(())
}

/// Префикс плоскости серий: `(n, w, h, k)`.
fn prefix(pl: &Plane) -> Result<(usize, u32, u32, u32)> {
    let d = pl.data;
    Ok((
        u32_at(d, 0).ok_or_else(|| bad("префикс плоскости"))? as usize,
        u32_at(d, 4).unwrap_or(0),
        u32_at(d, 8).unwrap_or(0),
        u32_at(d, 12).unwrap_or(0),
    ))
}

/// Наложить картинку `d` на буфер `buf`: левый верхний угол её рамки — в точке `(x0, y0)` буфера. Виды
/// 0…4 — непрозрачные точки картинки заменяют точки буфера; виды 5 и 6 — поправки к уже стоящим точкам.
pub fn overlay(d: &[u8], buf: &mut Rgba, x0: i64, y0: i64) -> Result<()> {
    let hd = head(d)?;
    match kind(d).map(|k| k.0) {
        Some(5) => {
            return match plane(d, &hd, 0)? {
                Some(pl) => delta5(pl.data, buf, x0 + pl.dx, y0 + pl.dy),
                None => Ok(()),
            };
        }
        Some(6) => {
            return match plane(d, &hd, 0)? {
                Some(pl) => delta6(pl.data, buf, x0 + pl.dx, y0 + pl.dy),
                None => Ok(()),
            };
        }
        _ => {}
    }
    let im = decode(d)?;
    for yy in 0..im.h {
        for xx in 0..im.w {
            let c = im.get(xx, yy);
            if c[3] != 0 {
                buf.put(x0 + i64::from(xx), y0 + i64::from(yy), c);
            }
        }
    }
    Ok(())
}

/// Разностный кадр вида 5 поверх буфера; `(x0, y0)` — левый верхний угол рамки плоскости в буфере.
/// Префикс 16 байт (`n`, `w`, `h`, сдвиги каналов в байтах 12, 13), таблица `h` смещений строк от начала плоскости,
/// затем по строкам каналы B, G, R, A: `1…0x3E` — пропуск, `0x3F` + слово — длинный пропуск, `0x80 + (m << 4 | k − 1)`
/// — `k` поправок шириной `1 << (m & 3)` бит (поля от младших бит байта), `m < 4` — прибавить, иначе вычесть; поправка
/// = поле + 1, сдвинутая на `8 − полубайт` канала; `0` — конец канала, `0x40` — конец плоскости.
fn delta5(s: &[u8], buf: &mut Rgba, x0: i64, y0: i64) -> Result<()> {
    let h = u32_at(s, 8).ok_or_else(|| bad("вид 5: префикс"))? as usize;
    let (b12, b13) = (
        *s.get(12).ok_or_else(|| bad("вид 5: префикс"))?,
        *s.get(13).ok_or_else(|| bad("вид 5: префикс"))?,
    );
    // Каналы потока B, G, R, A → место в RGBA буфера и сдвиг поправки.
    let nib = [b12 & 15, b12 >> 4, b13 & 15, b13 >> 4];
    const SLOT: [usize; 4] = [2, 1, 0, 3];
    let (bw, bh) = (i64::from(buf.w), i64::from(buf.h));
    for y in 0..h {
        let mut p = u32_at(s, 16 + y * 4).ok_or_else(|| bad("вид 5: таблица строк"))? as usize;
        let yy = y0 + y as i64;
        for c in 0..4 {
            let shift = 8u32.saturating_sub(u32::from(nib[c]));
            let mut x = 0i64;
            loop {
                let code = *s
                    .get(p)
                    .ok_or_else(|| bad(format!("вид 5: строка {y} за концом")))?;
                p += 1;
                match code {
                    0 => break,
                    0x40 => return Ok(()),
                    1..=0x3E => x += i64::from(code),
                    0x3F => {
                        let n = s
                            .get(p..p + 2)
                            .ok_or_else(|| bad("вид 5: длинный пропуск за концом"))?;
                        x += i64::from(u16::from_le_bytes([n[0], n[1]]));
                        p += 2;
                    }
                    0x80.. => {
                        let v = code - 0x80;
                        let sub = v >> 4 >= 4;
                        let k = usize::from(v & 15) + 1;
                        let bits = 1usize << ((v >> 4) & 3);
                        let mask = ((1u16 << bits) - 1) as u8;
                        let nb = (k * bits).div_ceil(8);
                        let fields = s
                            .get(p..p + nb)
                            .ok_or_else(|| bad("вид 5: поправки за концом"))?;
                        p += nb;
                        for i in 0..k {
                            let bit = i * bits;
                            let field = (fields[bit / 8] >> (bit % 8)) & mask;
                            let delta = ((u32::from(field) + 1) << shift) as u8;
                            let xx = x0 + x + i as i64;
                            if xx >= 0 && yy >= 0 && xx < bw && yy < bh {
                                let at = (yy as usize * buf.w as usize + xx as usize) * 4 + SLOT[c];
                                buf.px[at] = if sub {
                                    buf.px[at].wrapping_sub(delta)
                                } else {
                                    buf.px[at].wrapping_add(delta)
                                };
                            }
                        }
                        x += k as i64;
                    }
                    _ => return Err(bad(format!("вид 5: код {code:#04x} в строке {y}"))),
                }
            }
        }
    }
    Ok(())
}

/// Битовый поток вида 6: биты байта — от младших к старшим, позиция сквозная; поле, которое не
/// умещается в остаток байта, берёт из остатка **старшие** биты, из следующего байта — младшие.
struct Bits<'a> {
    d: &'a [u8],
    byte: usize,
    pos: u32,
}

impl Bits<'_> {
    fn take(&mut self, mut k: u32) -> Result<u32> {
        let mut v = 0u32;
        loop {
            let b = u32::from(
                *self
                    .d
                    .get(self.byte)
                    .ok_or_else(|| bad("вид 6: поток за концом"))?,
            );
            let r = 8 - self.pos;
            if k > r {
                v |= ((b >> self.pos) & ((1 << r) - 1)) << (k - r);
                k -= r;
                self.byte += 1;
                self.pos = 0;
            } else {
                v |= (b >> self.pos) & ((1 << k) - 1);
                self.pos += k;
                if self.pos == 8 {
                    self.byte += 1;
                    self.pos = 0;
                }
                return Ok(v);
            }
        }
    }
}

/// Разностный кадр вида 6 поверх буфера; `(x0, y0)` — левый верхний угол рамки плоскости.
/// Байты 0, 1 — сдвиги каналов B, G, R, A (полубайты, сдвиг `8 − полубайт`), слово 2 — число записей, с байта 4 —
/// битовый поток ([`Bits`]). Запись: `x`, `y` по 10 бит, затем команды `a` (3 бита), `c` (2 бита): `0,0` — следующая
/// строка, `0,1` — конец записи, `0,2…3` — проход обнуления, `a > 0` — бит знака и проход поправки канала `c` полем `a`
/// бит. Проход — от `x` записи: бит 1 — точка (обнулить все 4 байта или `±((v + 1) << сдвиг)` по модулю 256) и вправо,
/// бит 0 — 3 бита `s`: 0 — конец прохода, иначе пропустить `s` точек.
fn delta6(s: &[u8], buf: &mut Rgba, x0: i64, y0: i64) -> Result<()> {
    let (b0, b1) = match s {
        [a, b, ..] => (*a, *b),
        _ => return Err(bad("вид 6: заголовок плоскости")),
    };
    let n = s
        .get(2..4)
        .map(|w| u16::from_le_bytes([w[0], w[1]]))
        .ok_or_else(|| bad("вид 6: заголовок плоскости"))?;
    let nib = [b0 & 15, b0 >> 4, b1 & 15, b1 >> 4];
    // Каналы потока B, G, R, A → место в RGBA буфера.
    const SLOT: [usize; 4] = [2, 1, 0, 3];
    let (bw, bh) = (i64::from(buf.w), i64::from(buf.h));
    let mut r = Bits {
        d: s,
        byte: 4,
        pos: 0,
    };
    for _ in 0..n {
        let x = i64::from(r.take(10)?);
        let mut y = i64::from(r.take(10)?);
        loop {
            let (a, c) = (r.take(3)?, r.take(2)? as usize);
            // Что делать с точкой прохода: `None` — обнулить, иначе ширина поля, канал, вычитать ли.
            let op = match (a, c) {
                (0, 0) => {
                    y += 1;
                    continue;
                }
                (0, 1) => break,
                (0, _) => None,
                _ => Some((a, c, r.take(1)? == 1)),
            };
            let mut px = x;
            loop {
                if r.take(1)? == 1 {
                    let (xx, yy) = (x0 + px, y0 + y);
                    let at = (xx >= 0 && yy >= 0 && xx < bw && yy < bh)
                        .then(|| (yy as usize * buf.w as usize + xx as usize) * 4);
                    match op {
                        None => {
                            if let Some(at) = at {
                                buf.px[at..at + 4].fill(0);
                            }
                        }
                        Some((a, c, sub)) => {
                            let v = r.take(a)?;
                            let shift = 8u32.saturating_sub(u32::from(nib[c]));
                            let delta = ((v + 1) << shift) as u8;
                            if let Some(at) = at {
                                let p = &mut buf.px[at + SLOT[c]];
                                *p = if sub {
                                    p.wrapping_sub(delta)
                                } else {
                                    p.wrapping_add(delta)
                                };
                            }
                        }
                    }
                    px += 1;
                } else {
                    let skip = r.take(3)?;
                    if skip == 0 {
                        break;
                    }
                    px += i64::from(skip);
                }
            }
        }
    }
    Ok(())
}

pub fn decode(d: &[u8]) -> Result<Rgba> {
    let hd = head(d)?;
    let (kind, _) = kind(d).ok_or_else(|| Error::NotGi("нет метки gi".into()))?;
    let mut im = Rgba::new(hd.w, hd.h);
    match kind {
        0 => {
            let Some(p) = plane(d, &hd, 0)? else {
                return Ok(im);
            };
            let argb = hd.amask != 0;
            let bpp = if argb { 4 } else { 2 };
            let n = (hd.w * hd.h) as usize;
            if p.data.len() < n * bpp {
                return Err(bad("вид 0: мало данных"));
            }
            for i in 0..n {
                let (x, y) = ((i as u32 % hd.w) as i64, (i as u32 / hd.w) as i64);
                let px = &p.data[i * bpp..(i + 1) * bpp];
                let c = if argb {
                    [px[2], px[1], px[0], px[3]]
                } else {
                    let [r, g, b] = rgb565(u16::from_le_bytes([px[0], px[1]]));
                    [r, g, b, 255]
                };
                im.put(x, y, c);
            }
        }
        1 => {
            let Some(p) = plane(d, &hd, 0)? else {
                return Ok(im);
            };
            let (n, w, h, _) = prefix(&p)?;
            let s = p.data.get(16..16 + n).ok_or_else(|| bad("вид 1: серии"))?;
            rows(s, w, h, 2, |x, y, px| {
                let [r, g, b] = rgb565(u16::from_le_bytes([px[0], px[1]]));
                im.put(p.dx + i64::from(x), p.dy + i64::from(y), [r, g, b, 255]);
            })?;
        }
        2 => {
            if let (Some(p1), Some(p2)) = (plane(d, &hd, 1)?, plane(d, &hd, 2)?) {
                let (n1, w1, h1, _) = prefix(&p1)?;
                let (n2, w2, h2, _) = prefix(&p2)?;
                let s2 = p2
                    .data
                    .get(16..16 + n2)
                    .ok_or_else(|| bad("вид 2: серии прозрачности"))?;
                if w2 > 16384 || h2 > 16384 || w2 * h2 > 1 << 26 {
                    return Err(bad(format!("вид 2: прозрачность {w2}x{h2}")));
                }
                // На строку уходит хотя бы байт серий.
                let h2 = h2.min(n2 as u32);
                let mut tr = vec![63u8; (w2 as usize) * (h2 as usize)];
                rows(s2, w2, h2, 1, |x, y, px| {
                    tr[(y * w2 + x) as usize] = px[0];
                })?;
                let s1 = p1
                    .data
                    .get(16..16 + n1)
                    .ok_or_else(|| bad("вид 2: серии каймы"))?;
                rows(s1, w1, h1, 2, |x, y, px| {
                    let a = if x < w2 && y < h2 {
                        alpha6(tr[(y * w2 + x) as usize])
                    } else {
                        0
                    };
                    let [r, g, b] = rgb565(u16::from_le_bytes([px[0], px[1]]));
                    im.put(
                        p1.dx + i64::from(x),
                        p1.dy + i64::from(y),
                        [unpremul(r, a), unpremul(g, a), unpremul(b, a), a],
                    );
                })?;
            }
            if let Some(p0) = plane(d, &hd, 0)? {
                let (n, w, h, _) = prefix(&p0)?;
                let s = p0.data.get(16..16 + n).ok_or_else(|| bad("вид 2: серии"))?;
                rows(s, w, h, 2, |x, y, px| {
                    let [r, g, b] = rgb565(u16::from_le_bytes([px[0], px[1]]));
                    im.put(p0.dx + i64::from(x), p0.dy + i64::from(y), [r, g, b, 255]);
                })?;
            }
        }
        3 => {
            // Плоскость 0 — непрозрачные (палитра 565), затем плоскость 1 — полупрозрачные поверх (замена).
            for pi in 0..2 {
                let Some(p) = plane(d, &hd, pi)? else {
                    continue;
                };
                let (n, w, h, k) = prefix(&p)?;
                let count = match k & 0xFF {
                    0 => 256,
                    c => c as usize,
                };
                let esz = if pi == 0 { 2 } else { 4 };
                let pal = p
                    .data
                    .get(16..16 + count * esz)
                    .ok_or_else(|| bad("вид 3: палитра"))?;
                let s0 = 16 + count * esz;
                let s = p.data.get(s0..s0 + n).ok_or_else(|| bad("вид 3: серии"))?;
                rows(s, w, h, 1, |x, y, px| {
                    let i = px[0] as usize;
                    if i >= count {
                        return;
                    }
                    let e = &pal[i * esz..(i + 1) * esz];
                    let [r, g, b] = rgb565(u16::from_le_bytes([e[0], e[1]]));
                    let c = if pi == 0 {
                        [r, g, b, 255]
                    } else {
                        let a = alpha6(e[2]);
                        [unpremul(r, a), unpremul(g, a), unpremul(b, a), a]
                    };
                    im.put(p.dx + i64::from(x), p.dy + i64::from(y), c);
                })?;
            }
        }
        4 => {
            let (Some(p0), Some(p1)) = (plane(d, &hd, 0)?, plane(d, &hd, 1)?) else {
                return Ok(im);
            };
            let n = (hd.w * hd.h) as usize;
            if p0.data.len() < n {
                return Err(bad("вид 4: мало индексов"));
            }
            let pal = p1.data;
            for i in 0..n {
                let idx = p0.data[i] as usize;
                // Порядок палитры — R, G, B, A; точка с альфой 0 сохраняет цвет записи.
                let c = pal
                    .get(idx * 4..idx * 4 + 4)
                    .map_or([0, 0, 0, 0], |e| [e[0], e[1], e[2], e[3]]);
                im.put((i as u32 % hd.w) as i64, (i as u32 / hd.w) as i64, c);
            }
        }
        k => return Err(Error::GiKind(k, u32_at(d, 44).unwrap_or(0))),
    }
    Ok(im)
}
