//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.

use sha2::{Digest, Sha256};
use std::io::Read;

/// Сторон у карты не больше (`MapFile.SideMax`, `FL_SIDE_MAX` движка).
pub const SIDE_MAX: i32 = 8;
/// Карта больше — не наша забота (`MaxFile`).
const MAX_FILE: usize = 64 << 20;
/// Распакованного у одной карты не больше: блок нулей в 32 МБ файла разворачивается в десятки гигабайт.
const MAX_BODY: usize = 256 << 20;
/// Картинка карты внутри её пака (`PreviewName`).
pub const PREVIEW_NAME: &str = "ui/preview.png";
/// Список наборов моделей внутри пака (`SetList`) и их предел (`SetsMax`).
pub const SET_LIST: &str = "sets.txt";
pub const SETS_MAX: usize = 4;

fn i32_at(d: &[u8], o: usize) -> Option<i32> {
    d.get(o..o.checked_add(4)?)
        .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    i32_at(d, o).map(|v| v as u32)
}

/// Неотрицательное `i32` как `usize`.
fn len_at(d: &[u8], o: usize) -> Option<usize> {
    usize::try_from(i32_at(d, o)?).ok()
}

pub fn zl03(d: &[u8], max: usize) -> Option<Vec<u8>> {
    if d.len() < 8 || &d[..4] != b"ZL03" {
        return None;
    }
    let nblk = i32_at(d, 4)?;
    if !(0..=1 << 20).contains(&nblk) {
        return None;
    }
    let mut p = 8usize;
    let mut out = Vec::new();
    for _ in 0..nblk {
        let zs = len_at(d, p)?;
        p += 4;
        if zs < 2 || p + zs > d.len() {
            return None;
        }
        flate2::read::DeflateDecoder::new(&d[p + 2..p + zs])
            .take((max - out.len()) as u64 + 1)
            .read_to_end(&mut out)
            .ok()?;
        if out.len() > max {
            return None;
        }
        p += zs;
    }
    Some(out)
}

/// Строка UTF-16 до двух нулевых байтов (`WStr`): строка и позиция за нулями.
fn wstr(d: &[u8], pos: usize) -> (String, usize) {
    let mut end = pos;
    while end + 1 < d.len() && !(d[end] == 0 && d[end + 1] == 0) {
        end += 2;
    }
    let end = end.min(d.len());
    let units: Vec<u16> = d[pos.min(end)..end]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    (String::from_utf16_lossy(&units), end + 2)
}

/// Тело карты без упаковки: (тело, начало записей); `None` — не `STRG`.
fn body(d: &[u8]) -> Option<std::borrow::Cow<'_, [u8]>> {
    if d.len() < 16 || d.len() > MAX_FILE || &d[..4] != b"STRG" {
        return None;
    }
    if i32_at(d, 4)? == 1 {
        zl03(&d[8..], MAX_BODY).map(std::borrow::Cow::Owned)
    } else {
        Some(std::borrow::Cow::Borrowed(&d[8..]))
    }
}

/// Обход записей тела: на каждый элемент — (запись, элемент, тело без упаковки); `f` вернул `true` — хватит.
/// `None` — тело испорчено (длины за краем).
fn walk(
    d: &[u8],
    mut f: impl FnMut(&str, &str, &dyn Fn() -> Option<Vec<u8>>) -> bool,
) -> Option<()> {
    let reccnt = i32_at(d, 0)?;
    if !(0..=4096).contains(&reccnt) {
        return None;
    }
    // Предел распакованного — на всю карту: записей с одним и тем же именем может быть сколько угодно.
    let left = std::cell::Cell::new(MAX_BODY);
    let mut pos = 4usize;
    for _ in 0..reccnt {
        if pos >= d.len() {
            return None;
        }
        let (rname, p) = wstr(d, pos);
        let rname = rname.to_lowercase();
        pos = p;
        let icnt = i32_at(d, pos)?;
        pos += 4;
        if !(0..=4096).contains(&icnt) {
            return None;
        }
        for _ in 0..icnt {
            if pos + 8 > d.len() {
                return None;
            }
            let (iname, p) = wstr(d, pos);
            let iname = iname.to_lowercase();
            pos = p;
            let itype = u32_at(d, pos)?;
            let isize = len_at(d, pos + 4)?;
            pos += 8;
            if pos + isize > d.len() {
                return None;
            }
            let raw = &d[pos..pos + isize];
            let get = || {
                if itype & 0x8000_0000 != 0 {
                    let Some(b) = zl03(raw, left.get()) else {
                        left.set(0);
                        return None;
                    };
                    left.set(left.get() - b.len());
                    Some(b)
                } else {
                    Some(raw.to_vec())
                }
            };
            if f(&rname, &iname, &get) {
                return Some(());
            }
            pos += isize;
        }
    }
    Some(())
}

/// Таблица `CDataBuf`:.
fn databuf_head(b: &[u8]) -> Option<(usize, usize, usize)> {
    if b.len() < 12 {
        return None;
    }
    let atd = len_at(b, 0)?;
    let acnt = len_at(b, 4)?;
    let ets = len_at(b, 8)?;
    Some((atd, acnt, ets))
}

/// Массив `i` таблицы: (смещение, число элементов).
fn databuf_arr(b: &[u8], atd: usize, i: usize) -> Option<(usize, usize)> {
    let dsc = atd.checked_add(i.checked_mul(12)?)?;
    if dsc + 12 > b.len() {
        return None;
    }
    Some((len_at(b, dsc)?, len_at(b, dsc + 4)?))
}

/// Все числа таблицы подряд (`DataBuf`): элементы по 1, 2 (без знака) или 4 байта.
fn databuf(b: &[u8]) -> Vec<i32> {
    let mut res = Vec::new();
    let Some((atd, acnt, ets)) = databuf_head(b) else {
        return res;
    };
    if !matches!(ets, 1 | 2 | 4) || acnt > 4096 {
        return res;
    }
    for i in 0..acnt {
        let Some((disp, cnt)) = databuf_arr(b, atd, i) else {
            return Vec::new();
        };
        // Массивы могут ссылаться на один и тот же участок таблицы.
        if cnt > b.len() / ets - res.len() {
            return Vec::new();
        }
        for j in 0..cnt {
            let o = disp + j * ets;
            if o + ets > b.len() {
                return Vec::new();
            }
            res.push(match ets {
                1 => i32::from(b[o]),
                2 => i32::from(u16::from_le_bytes([b[o], b[o + 1]])),
                _ => i32_at(b, o).unwrap_or(0),
            });
        }
    }
    res
}

/// Массивы `wchar` таблицы строками (`Strings`).
fn strings(b: &[u8]) -> Vec<String> {
    let mut res = Vec::new();
    let Some((atd, acnt, ets)) = databuf_head(b) else {
        return res;
    };
    if ets != 2 || acnt > 4096 {
        return res;
    }
    let mut left = b.len() / ets;
    for i in 0..acnt {
        let Some((disp, cnt)) = databuf_arr(b, atd, i) else {
            return Vec::new();
        };
        if cnt > left || disp + cnt * 2 > b.len() {
            return Vec::new();
        }
        left -= cnt;
        let units: Vec<u16> = b[disp..disp + cnt * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        res.push(
            String::from_utf16_lossy(&units)
                .trim_end_matches('\0')
                .to_string(),
        );
    }
    res
}

/// Первый массив таблицы байтами (`FirstArray`).
fn first_array(b: &[u8]) -> Option<Vec<u8>> {
    let (atd, acnt, ets) = databuf_head(b)?;
    if acnt < 1 || atd + 12 > b.len() {
        return None;
    }
    let (disp, cnt) = databuf_arr(b, atd, 0)?;
    let n = cnt.checked_mul(ets)?;
    (disp + n <= b.len()).then(|| b[disp..disp + n].to_vec())
}

/// Массив `i` байтовой таблицы (`ArrayAt`).
fn array_at(b: &[u8], i: usize) -> Option<Vec<u8>> {
    let (atd, acnt, ets) = databuf_head(b)?;
    if ets != 1 || i >= acnt {
        return None;
    }
    let (disp, cnt) = databuf_arr(b, atd, i)?;
    (disp + cnt <= b.len()).then(|| b[disp..disp + cnt].to_vec())
}

fn add_side(sides: &mut Vec<i32>, s: i32) {
    if (1..=SIDE_MAX).contains(&s) && !sides.contains(&s) {
        sides.push(s);
    }
}

/// Стороны, которые карта называет сама (`DeclaredSeats`: `FLSeats` из `map.lua` набора мододела): только стороны,
/// которые есть у движка, 1…max(4, `FLSides`, стороны объектов); меньше двух — слово карты не в счёт.
fn declared_seats(names: &[String], vals: &[String], objects: &[i32]) -> Option<Vec<i32>> {
    let mut seats_word = None;
    let mut sides_word = None;
    for (n, v) in names.iter().zip(vals) {
        match n.as_str() {
            "FLSeats" => seats_word = Some(v.as_str()),
            "FLSides" => sides_word = Some(v.as_str()),
            _ => {}
        }
    }
    let seats_word = seats_word?;
    let mut top = 4;
    if let Some(n) = sides_word.and_then(|w| w.parse::<i32>().ok())
        && n > top
    {
        top = n;
    }
    for &s in objects {
        top = top.max(s);
    }
    let mut seats = Vec::new();
    for w in seats_word.split(',') {
        let t = w.trim();
        if !t.is_empty()
            && t.len() <= 2
            && t.bytes().all(|c| c.is_ascii_digit())
            && let Ok(n) = t.parse::<i32>()
            && n <= top
        {
            add_side(&mut seats, n);
        }
    }
    if seats.len() < 2 {
        return None;
    }
    seats.sort_unstable();
    Some(seats)
}

/// Стороны комнаты карты и есть ли у неё скрипт (`SidesFrom`): названные ею самой, иначе стороны с базой или роботом;
/// `None` — файл не читается.
pub fn sides_from(d: &[u8]) -> Option<(Vec<i32>, bool)> {
    let b = body(d)?;
    let (mut bside, mut bkind, mut rside) = (None, None, None);
    let (mut pnames, mut pvals): (Option<Vec<String>>, Option<Vec<String>>) = (None, None);
    let mut pack_seen = false;
    let mut lua = false;
    walk(&b, |r, i, get| {
        match (r, i) {
            ("properties", "name" | "value") => {
                let s = get().map(|x| strings(&x)).unwrap_or_default();
                if i == "name" {
                    pnames = Some(s);
                } else {
                    pvals = Some(s);
                }
            }
            ("flpack", "name") => {
                pack_seen = true;
                let s = get().map(|x| strings(&x)).unwrap_or_default();
                lua |= s.iter().any(|f| f.to_lowercase().ends_with(".lua"));
            }
            ("buildings", "side" | "kind") | ("robots", "side") => {
                let v = get().map(|x| databuf(&x)).unwrap_or_default();
                if r == "robots" {
                    rside = Some(v);
                } else if i == "side" {
                    bside = Some(v);
                } else {
                    bkind = Some(v);
                }
            }
            _ => {}
        }
        // Всё нужное — в первых записях, файлы пака карты могут стоять где угодно: дальше не идём.
        bside.is_some()
            && bkind.is_some()
            && rside.is_some()
            && pnames.is_some()
            && pvals.is_some()
            && pack_seen
    })?;
    let mut sides = Vec::new();
    if let Some(bs) = &bside {
        for (k, &s) in bs.iter().enumerate() {
            let kind = bkind.as_ref().and_then(|v| v.get(k)).copied().unwrap_or(-1);
            if kind == 0 {
                add_side(&mut sides, s);
            }
        }
    }
    for &s in rside.iter().flatten() {
        add_side(&mut sides, s);
    }
    sides.sort_unstable();
    let seats = match (&pnames, &pvals) {
        (Some(n), Some(v)) => declared_seats(n, v, &sides),
        _ => None,
    };
    Some((seats.unwrap_or(sides), lua))
}

/// Стороны карты из файла на диске (`Sides`).
pub fn sides_of(path: &std::path::Path) -> Option<(Vec<i32>, bool)> {
    let m = std::fs::metadata(path).ok()?;
    if m.len() < 16 || m.len() > MAX_FILE as u64 {
        return None;
    }
    sides_from(&std::fs::read(path).ok()?)
}

/// Картинка карты по цветам вершин рельефа (`ThumbRgb`): у случайной карты картинки рядом нет, свет запечён в цвета;
/// вода (`z < 0`) синеет с глубиной. `w × h` точек по три байта RGB.
pub fn thumb_rgb(d: &[u8], w: usize, h: usize) -> Option<Vec<u8>> {
    let b = body(d)?;
    let mut points = None;
    let (mut pnames, mut pvals): (Option<Vec<String>>, Option<Vec<String>>) = (None, None);
    walk(&b, |r, i, get| {
        match (r, i) {
            ("points", "data") => points = get().and_then(|x| first_array(&x)),
            ("properties", "name") => pnames = Some(get().map(|x| strings(&x)).unwrap_or_default()),
            ("properties", "value") => pvals = Some(get().map(|x| strings(&x)).unwrap_or_default()),
            _ => {}
        }
        points.is_some() && pnames.is_some() && pvals.is_some()
    })?;
    let (points, pnames, pvals) = (points?, pnames?, pvals?);
    let (mut gw, mut gh) = (0usize, 0usize);
    for (n, v) in pnames.iter().zip(&pvals) {
        match n.as_str() {
            "SizeInUnitsX" => gw = v.trim().parse().unwrap_or(0),
            "SizeInUnitsY" => gh = v.trim().parse().unwrap_or(0),
            _ => {}
        }
    }
    // Размер карта называет сама: без проверки переполнения `usize::MAX` проходил, и клиент падал.
    let need = (gw.checked_add(1))
        .zip(gh.checked_add(1))
        .and_then(|(a, b)| a.checked_mul(b)?.checked_mul(12));
    if gw == 0 || gh == 0 || need.is_none_or(|n| points.len() < n) {
        return None;
    }
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x * gw / w, y * gh / h);
            let o = (py * (gw + 1) + px) * 12;
            let z =
                f32::from_le_bytes([points[o + 4], points[o + 5], points[o + 6], points[o + 7]]);
            let (mut bb, mut g, mut rr) = (
                f32::from(points[o + 8]),
                f32::from(points[o + 9]),
                f32::from(points[o + 10]),
            );
            if z < 0.0 {
                let k = (-z / 20.0).min(1.0) * 0.7;
                rr = (rr * (1.0 - k)).trunc();
                g = (g * (1.0 - k) + 60.0 * k).trunc();
                bb = (bb * (1.0 - k) + 200.0 * k).trunc();
            }
            let at = (y * w + x) * 3;
            rgb[at] = rr.min(255.0) as u8;
            rgb[at + 1] = g.min(255.0) as u8;
            rgb[at + 2] = bb.min(255.0) as u8;
        }
    }
    Some(rgb)
}

/// Имена файлов пака карты и столбец их данных (`PackTable`).
fn pack_table(d: &[u8]) -> Option<(Vec<String>, Vec<u8>)> {
    let b = body(d)?;
    let (mut names, mut data) = (None, None);
    walk(&b, |r, i, get| {
        if r == "flpack" {
            match i {
                "name" => names = get(),
                "data" => data = get(),
                _ => {}
            }
        }
        names.is_some() && data.is_some()
    })?;
    Some((strings(&names?), data?))
}

/// Байты файла пака карты по имени (`PackFile`).
pub fn pack_file(d: &[u8], want: &str) -> Option<Vec<u8>> {
    let (list, data) = pack_table(d)?;
    let at = list.iter().position(|n| n == want)?;
    array_at(&data, at)
}

fn be(d: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &x in bytes {
        crc ^= u32::from(x);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xEDB8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
    }
    crc ^ 0xFFFF_FFFF
}

/// PNG, который пропустит заслон движка (`PreviewSane`, `FLAssetImage`): 8 бит, серый или RGBA, стороны — степени
/// двойки 4…1024, только IHDR, IDAT и IEND, все CRC целы, ничего после IEND.
pub fn preview_sane(p: &[u8]) -> bool {
    if p.len() < 8 + 25 + 12 + 12 || p[..8] != [0x89, b'P', b'N', b'G', 13, 10, 26, 10] {
        return false;
    }
    let pow2 = |v: u32| (4..=1024).contains(&v) && v & (v - 1) == 0;
    let (mut pos, mut chunks, mut idat) = (8usize, 0, 0);
    while p.len() - pos >= 12 {
        let n = be(p, pos) as usize;
        if n > p.len() - pos - 12 {
            return false;
        }
        let ty = &p[pos + 4..pos + 8];
        if crc32(&p[pos + 4..pos + 8 + n]) != be(p, pos + 8 + n) {
            return false;
        }
        if chunks == 0 {
            if ty != b"IHDR" || n != 13 {
                return false;
            }
            let (w, h) = (be(p, pos + 8), be(p, pos + 12));
            if !pow2(w) || !pow2(h) {
                return false;
            }
            if p[pos + 16] != 8
                || (p[pos + 17] != 0 && p[pos + 17] != 6)
                || p[pos + 18] != 0
                || p[pos + 19] != 0
                || p[pos + 20] != 0
            {
                return false;
            }
        } else if ty == b"IDAT" {
            idat += 1;
        } else if ty == b"IEND" {
            return n == 0 && idat > 0 && pos + 12 == p.len();
        } else {
            return false;
        }
        chunks += 1;
        pos += 12 + n;
    }
    false
}

/// Своя картинка карты для списков (`Preview`): `ui/preview.png` пака, если его пропустит движок.
pub fn preview(d: &[u8]) -> Option<Vec<u8>> {
    pack_file(d, PREVIEW_NAME).filter(|p| preview_sane(p))
}

/// Наборы моделей, которые называет карта (`Sets`, `sets.txt` пака): имена по порядку и причина, если список не по
/// правилам.
pub fn sets(d: &[u8]) -> (Vec<String>, Option<String>) {
    let mut res: Vec<String> = Vec::new();
    let Some(t) = pack_file(d, SET_LIST) else {
        return (res, None);
    };
    if t.len() > 4096 {
        return (res, Some("sets.txt больше 4 КБ".into()));
    }
    for raw in String::from_utf8_lossy(&t).split('\n') {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        if !set_name(line) {
            let cut: String = line.chars().take(60).collect();
            return (res, Some(format!("в sets.txt не имя набора: {cut}")));
        }
        if res.iter().any(|x| x == line) {
            return (res, Some(format!("набор дважды: {line}")));
        }
        res.push(line.to_string());
    }
    if res.len() > SETS_MAX {
        let why = format!("наборов {}, карта берёт до {SETS_MAX}", res.len());
        return (res, Some(why));
    }
    (res, None)
}

/// При установке обходим все записи, даже если стороны уже удалось прочитать.
/// Проверяем границы массивов, в том числе у столбца данных встроенных файлов.
fn complete(d: &[u8], set: bool) -> bool {
    let Some(body) = body(d) else {
        return false;
    };
    let mut valid = true;
    let mut names = None;
    let mut data = None;
    let result = walk(&body, |r, i, get| {
        valid = (|| {
            let b = get()?;
            let (atd, n, size) = databuf_head(&b)?;
            if size == 0 || atd.checked_add(n.checked_mul(12)?)? > b.len() {
                return None;
            }
            for k in 0..n {
                let (start, len) = databuf_arr(&b, atd, k)?;
                if start.checked_add(len.checked_mul(size)?)? > b.len()
                    || (set && r == "flpack" && i == "data" && len == 0)
                {
                    return None;
                }
            }
            match (r, i) {
                ("flpack", "name") if size == 2 => names = Some(n),
                ("flpack", "data") if size == 1 => data = Some(n),
                ("flpack", "name" | "data") => return None,
                _ => {}
            }
            Some(())
        })()
        .is_some();
        !valid
    });
    result.is_some() && valid && names == data
}

pub fn map_sane(d: &[u8]) -> bool {
    complete(d, false) && sides_from(d).is_some_and(|(s, _)| s.len() >= 2)
}

/// Файл набора моделей (`SetSane`): пак только из `models/*.vo`, `*.png`, `*.skel`.
pub fn set_sane(d: &[u8]) -> bool {
    if !complete(d, true) {
        return false;
    }
    let Some((list, _)) = pack_table(d) else {
        return false;
    };
    !list.is_empty()
        && list.iter().all(|n| {
            n.starts_with("models/")
                && (n.ends_with(".vo") || n.ends_with(".png") || n.ends_with(".skel"))
        })
}

// ------------------------------------------------------------------ имена

fn slug_ok(s: &str) -> bool {
    let mut c = s.chars();
    c.next()
        .is_some_and(|f| f.is_ascii_lowercase() || f.is_ascii_digit())
        && s.chars().count() <= 32
        && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '-')
}

fn hex_ok(s: &str, lens: &[usize]) -> bool {
    lens.contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Имя случайной карты (`GenMapName`): `gen_<метка>_<сид>.cmap`, метка — латинская буква и до 31 буквы или цифры, сид
/// — до 10 цифр, можно с минусом. Только под таким именем лаунчер кладёт присланный файл в `Matrix\Map`.
pub fn gen_map_name(s: &str) -> bool {
    let Some(core) = s.strip_prefix("gen_").and_then(|x| x.strip_suffix(".cmap")) else {
        return false;
    };
    let Some((tag, seed)) = core.split_once('_') else {
        return false;
    };
    let digits = seed.strip_prefix('-').unwrap_or(seed);
    let mut tc = tag.chars();
    tc.next().is_some_and(|f| f.is_ascii_lowercase())
        && tag.len() <= 32
        && tc.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit())
        && (1..=10).contains(&digits.len())
        && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Имя своей карты, которую раздаёт комната (`CustomMapName`): `cm_<имя>_<10 или 16 hex>.cmap`.
pub fn custom_map_name(s: &str) -> bool {
    let Some(core) = s.strip_prefix("cm_").and_then(|x| x.strip_suffix(".cmap")) else {
        return false;
    };
    core.rsplit_once('_')
        .is_some_and(|(n, h)| slug_ok(n) && hex_ok(h, &[10, 16]))
}

/// Имя набора моделей (`MapFile.SetName`): `ms_<имя>_<16 hex>.cmset`.
pub fn set_name(s: &str) -> bool {
    let Some(core) = s.strip_prefix("ms_").and_then(|x| x.strip_suffix(".cmset")) else {
        return false;
    };
    core.rsplit_once('_')
        .is_some_and(|(n, h)| slug_ok(n) && hex_ok(h, &[16]))
}

/// Имя, под которым лобби раздаёт файл (`HandedName`): случайная карта, своя карта, набор моделей.
pub fn handed_name(s: &str) -> bool {
    gen_map_name(s) || custom_map_name(s) || set_name(s)
}

/// Шестнадцатеричные знаки после последнего `_` до расширения (`CustomDigest`).
pub fn custom_digest(file: &str) -> &str {
    let u = file.rfind('_').map_or(0, |u| u + 1);
    let dot = file.rfind('.').unwrap_or(file.len()).max(u);
    &file[u..dot]
}

/// Имя раздачи своей карты (`CustomFileFor`): основа имени файла буквами имени (приставка `cm_` упакованной набором
/// карты отбрасывается), затем первые `hex` знаков sha256.
pub fn custom_file_for(file: &str, sha256: &str, hex: usize) -> String {
    let stem = std::path::Path::new(file)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let stem = stem.strip_prefix("cm_").unwrap_or(&stem);
    let mut sb = String::new();
    for ch in stem.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            sb.push(ch);
        } else if !sb.is_empty() && !sb.ends_with('-') {
            sb.push('-');
        }
    }
    let mut slug = sb.trim_matches('-').to_string();
    if slug.len() > 32 {
        slug.truncate(32);
        slug = slug.trim_end_matches('-').to_string();
    }
    if slug.is_empty() {
        slug = "map".into();
    }
    format!("cm_{slug}_{}.cmap", &sha256[..hex.min(sha256.len())])
}

/// Простое имя карты для списка своих (`SafeMapName`): 6…80 знаков, `.cmap`, без `..`, только буквы, цифры, `_ - .`.
pub fn safe_map_name(s: &str) -> bool {
    let n = s.chars().count();
    (6..=80).contains(&n)
        && s.ends_with(".cmap")
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Имя карты, которое можно назвать движку (`MapNameSafe`, движок — `FLMapNameSafe`): простое имя файла, одно или
/// после `Matrix\Map\`; без запрещённых знаков и имён устройств.
pub fn map_name_safe(s: &str) -> bool {
    let dir = (s.get(..11)).is_some_and(|d| d.eq_ignore_ascii_case(r"Matrix\Map\"));
    let s = if dir { &s[11..] } else { s };
    let n = s.chars().count();
    if !(6..=80).contains(&n) || !s.to_lowercase().ends_with(".cmap") {
        return false;
    }
    if s.starts_with([' ', '.']) || s.contains("..") {
        return false;
    }
    if s.chars().any(|c| c < ' ' || "\\/:*?\"<>|".contains(c)) {
        return false;
    }
    let stem = s[..s.find('.').unwrap_or(s.len())].to_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return false;
    }
    let b = stem.as_bytes();
    !(stem.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && (b'1'..=b'9').contains(&b[3]))
}

/// sha256 строкой из 64 шестнадцатеричных знаков.
pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 с дополнением `=` (`Convert.ToBase64String`) — куски файлов в строках лобби.
pub fn b64_encode(d: &[u8]) -> String {
    let mut s = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(c.get(1).copied().unwrap_or(0)) << 8)
            | u32::from(c.get(2).copied().unwrap_or(0));
        for k in 0..4 {
            if k <= c.len() {
                s.push(B64[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// Base64 обратно (`Convert.FromBase64String`); не base64 — `None`.
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.trim().as_bytes();
    if !b.len().is_multiple_of(4) {
        return None;
    }
    let val = |c: u8| B64.iter().position(|&x| x == c).map(|v| v as u32);
    let mut out = Vec::with_capacity(b.len() / 4 * 3);
    for (q, c) in b.chunks(4).enumerate() {
        let last = q + 1 == b.len() / 4;
        let pad = c.iter().rev().take_while(|&&x| x == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return None;
        }
        let mut n = 0u32;
        for &x in &c[..4 - pad] {
            n = (n << 6) | val(x)?;
        }
        n <<= 6 * pad as u32;
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..3 - pad]);
    }
    Some(out)
}
