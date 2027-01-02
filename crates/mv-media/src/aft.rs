//! Шрифт `.aft` и рисование строки.
//!
//! Файл: заголовок 32 байта, таблица знаков по 64 байта, данные плоскостей вплотную до конца файла. У знака две
//! плоскости — сплошная (точки цвета текста) и полупрозрачная (по байту непрозрачности на точку); ряды — серии как в
//! `.gi`. Рисование — путь «через текстуру»: сплошная точка — цвет текста с непрозрачностью 255, полупрозрачная —
//! цвет с непрозрачностью из файла, пишется поверх без смешения. 16-битный путь с 64 ступенями не повторяем
//! (решение движка: вывод всегда через текстуру).

use crate::{Error, Result, Rgba};
use std::collections::HashMap;

fn i32_at(d: &[u8], off: usize) -> Result<i32> {
    d.get(off..off + 4)
        .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| Error::Bad(format!("aft: чтение за концом файла, смещение {off}")))
}

fn bad(s: impl Into<String>) -> Error {
    Error::Bad(format!("aft: {}", s.into()))
}

/// Плоскость знака: прямоугольник относительно пера на базовой линии и точки `(столбец, ряд, непрозрачность)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub l: i32,
    pub t: i32,
    pub w: i32,
    pub h: i32,
    pub pts: Vec<(u16, u16, u8)>,
}

/// Знак: ход пера `A + B + C` и две плоскости.
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub code: u16,
    pub abc: (i32, i32, i32),
    pub solid: Option<Plane>,
    pub soft: Option<Plane>,
}

impl Glyph {
    pub fn advance(&self) -> i32 {
        self.abc.0 + self.abc.1 + self.abc.2
    }
}

/// Шрифт: знаки и метрики.
#[derive(Clone, Debug)]
pub struct Font {
    /// Высота центровки `Ц` (для `CenterEx`).
    pub center: i32,
    /// Высота строки из заголовка `Л₀`; строки идут через `Л₀ + 2`.
    pub line0: i32,
    /// Выше и ниже базовой (`В↑`, `В↓`), наибольший ход `Х`.
    pub up: i32,
    pub down: i32,
    pub max_adv: i32,
    pub glyphs: HashMap<u16, Glyph>,
}

/// Серии рядов плоскости: `0x80` — пустой ряд; `1…0x7F` — пропуск; `0x81…0xFF` — литерал; `0` —
/// конец ряда. У сплошной плоскости литерал без байтов, у полупрозрачной — байт на точку.
fn runs(s: &[u8], w: i32, h: i32, soft: bool) -> Result<Vec<(u16, u16, u8)>> {
    let mut out = Vec::new();
    let mut i = 0;
    for y in 0..h {
        let mut x = 0i32;
        loop {
            let c = *s
                .get(i)
                .ok_or_else(|| bad("серии кончились раньше рядов"))?;
            i += 1;
            match c {
                0 => break,
                0x80 if x == 0 => {
                    x = w;
                    break;
                }
                1..=0x7F => x += i32::from(c),
                _ => {
                    let n = i32::from(c & 0x7F);
                    for k in 0..n {
                        let a = if soft {
                            let a = *s.get(i).ok_or_else(|| bad("литерал за концом"))?;
                            i += 1;
                            a
                        } else {
                            255
                        };
                        out.push(((x + k) as u16, y as u16, a));
                    }
                    x += n;
                }
            }
        }
        if x != w {
            return Err(bad(format!("ряд {y}: {x} точек вместо {w}")));
        }
    }
    if i != s.len() {
        return Err(bad("серии не кончились на m"));
    }
    Ok(out)
}

/// Наибольшие место, размер и ход знака, которым можно верить: настоящие — десятки точек.
const METRIC: u32 = 1 << 15;

/// Плоскость по шести полям таблицы (`l, t, w, h, смещение, размер`); смещение 0 — плоскости нет. `end` — где
/// кончаются данные этой плоскости (для проверки «вплотную»).
fn plane(d: &[u8], rec: usize, soft: bool) -> Result<Option<(Plane, usize, usize)>> {
    let f = |k: usize| i32_at(d, rec + 4 * k);
    let (l, t, w, h, off, size) = (f(0)?, f(1)?, f(2)?, f(3)?, f(4)?, f(5)?);
    if off == 0 {
        return Ok(None);
    }
    let past = || bad("плоскость за концом файла");
    let off = usize::try_from(off).map_err(|_| past())?;
    let size = size.max(0) as usize;
    let data = d.get(off..off + size).ok_or_else(past)?;
    let m = i64::from(i32_at(data, 0)?);
    if m < 0 || i32_at(data, 4)? != w || i32_at(data, 8)? != h || m + 16 != size as i64 {
        return Err(bad("префикс плоскости не сходится с таблицей"));
    }
    if [l, t, w, h].iter().any(|v| v.unsigned_abs() > METRIC) {
        return Err(bad(format!("плоскость {l},{t}, {w}x{h}")));
    }
    let s = data
        .get(16..)
        .ok_or_else(|| bad("плоскость короче префикса"))?;
    let pts = runs(s, w, h, soft)?;
    Ok(Some((Plane { l, t, w, h, pts }, off, off + size)))
}

impl Font {
    pub fn parse(d: &[u8]) -> Result<Self> {
        if d.len() < 32 || &d[..3] != b"aft" {
            return Err(bad("нет признака aft"));
        }
        if i32_at(d, 4)? != 1 {
            return Err(bad("версия не 1"));
        }
        let n = i32_at(d, 8)?.max(0) as usize;
        let table_end = 32 + 64 * n;
        let mut glyphs = HashMap::new();
        let mut spans = Vec::new();
        for i in 0..n {
            let rec = 32 + 64 * i;
            let code = (i32_at(d, rec)? & 0xFFFF) as u16;
            let abc = (
                i32_at(d, rec + 4)?,
                i32_at(d, rec + 8)?,
                i32_at(d, rec + 12)?,
            );
            if [abc.0, abc.1, abc.2]
                .iter()
                .any(|v| v.unsigned_abs() > METRIC)
            {
                return Err(bad(format!("ход пера знака {code}: {abc:?}")));
            }
            let solid = plane(d, rec + 16, false)?;
            let soft = plane(d, rec + 40, true)?;
            for p in solid.iter().chain(soft.iter()) {
                spans.push((p.1, p.2));
            }
            let g = Glyph {
                code,
                abc,
                solid: solid.map(|p| p.0),
                soft: soft.map(|p| p.0),
            };
            glyphs.insert(code, g);
        }
        spans.sort_unstable();
        let mut at = table_end;
        for (a, b) in spans {
            if a != at {
                return Err(bad(format!(
                    "данные плоскостей не вплотную: {a} вместо {at}"
                )));
            }
            at = b;
        }
        if at != d.len() {
            return Err(bad("данные плоскостей кончаются не в конце файла"));
        }
        let (center, line0) = (i32_at(d, 12)?, i32_at(d, 20)?);
        if center.unsigned_abs().max(line0.unsigned_abs()) > METRIC {
            return Err(bad(format!("высота строки {line0}, центровка {center}")));
        }
        Ok(Self::with_metrics(center, line0, glyphs))
    }

    fn with_metrics(center: i32, line0: i32, glyphs: HashMap<u16, Glyph>) -> Self {
        let (mut up, mut down, mut max_adv) = (0, 0, 0);
        for g in glyphs.values() {
            max_adv = max_adv.max(g.advance());
            for p in g.solid.iter().chain(g.soft.iter()) {
                if p.t <= 0 {
                    up = up.max(1 - p.t);
                }
                if p.t + p.h > 0 {
                    down = down.max(p.t + p.h - 1);
                }
            }
        }
        Self {
            center,
            line0,
            up,
            down,
            max_adv,
            glyphs,
        }
    }

    /// Высота строки `Л = Л₀ + 2`.
    pub fn line_height(&self) -> i32 {
        self.line0 + 2
    }

    pub fn glyph(&self, c: char) -> Option<&Glyph> {
        u16::try_from(u32::from(c))
            .ok()
            .and_then(|k| self.glyphs.get(&k))
    }

    /// Ход знака; внутри `<fix>` — наибольший ход.
    fn adv(&self, c: char, fix: bool) -> i32 {
        match self.glyph(c) {
            Some(_) if fix => self.max_adv,
            Some(g) => g.advance(),
            None => 0,
        }
    }
}

/// Кусок размеченной строки.
#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Char(char),
    Color([u8; 3]),
    ColorEnd,
    Td(i32),
    AlignLeft,
    Align(bool),
    AlignEnd,
    Fix,
    FixEnd,
    /// `<format=вид,N>`: вид 0 — влево, 1 — вправо, 2 — по центру.
    Format(u8, i32),
    FormatEnd,
    /// Встроенный объект `<Object=номер,ширина,высота,выравнивание>`: место `w × h` на пере;
    /// картинку рисует окно по [`Line::objects`] (номер 0 — значок ответа, иначе — ссылка на объект).
    Object {
        id: i32,
        w: i32,
        h: i32,
    },
}

const OBJECT_MAX: i32 = 256;
const SIDE_MAX: i32 = 4096;
const PAD_MAX: i32 = 1000;

fn tag(s: &str) -> Option<Tok> {
    let low = s.trim().to_lowercase();
    let (name, val) = low.split_once('=').unwrap_or((low.as_str(), ""));
    let nums: Vec<i32> = val
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    Some(match name.trim() {
        "color" if nums.len() >= 3 => Tok::Color([nums[0] as u8, nums[1] as u8, nums[2] as u8]),
        "/color" => Tok::ColorEnd,
        "td" => Tok::Td((*nums.first()?).clamp(-SIDE_MAX, SIDE_MAX)),
        // Левая граница уже задана td. Компенсировать ширину нужно только для центра и правого края.
        "align" if val.trim() == "left" => Tok::AlignLeft,
        "align" => Tok::Align(val.trim() == "center"),
        "/align" => Tok::AlignEnd,
        "fix" => Tok::Fix,
        "/fix" => Tok::FixEnd,
        // Запись точная: пробел внутри или чужой вид — метка не действует.
        "format" => {
            let (kind, n) = val.split_once(',')?;
            let kind = match kind {
                "left" => 0,
                "right" => 1,
                "center" => 2,
                _ => return None,
            };
            if !n.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Tok::Format(kind, n.parse().map_or(PAD_MAX, |n: i32| n.min(PAD_MAX)))
        }
        "/format" => Tok::FormatEnd,
        "object" => Tok::Object {
            id: nums.first().copied().unwrap_or(0),
            w: nums.get(1).map_or(0, |w| (*w).clamp(0, OBJECT_MAX)),
            h: nums.get(2).map_or(0, |h| (*h).clamp(0, OBJECT_MAX)),
        },
        _ => return None,
    })
}

/// Разбор строки на знаки и метки: метка — от `<` до ближайшего `>`; `<<` — знак `<`; без `>` — текст;
/// неизвестная метка пропускается.
pub fn tokens(s: &str) -> Vec<Tok> {
    let cs: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c == '<' && cs.get(i + 1) == Some(&'<') {
            out.push(Tok::Char('<'));
            i += 2;
            continue;
        }
        if c == '<'
            && let Some(k) = cs[i + 1..].iter().position(|&x| x == '>')
        {
            let body: String = cs[i + 1..i + 1 + k].iter().collect();
            if let Some(t) = tag(&body) {
                out.push(t);
            }
            i += k + 2;
            continue;
        }
        // `\r` из перевода строки `\r\n` (тексты `Lang.dat` и сервера) — не знак: не рисуется и места не занимает.
        if c != '\r' {
            out.push(Tok::Char(c));
        }
        i += 1;
    }
    out
}

/// Знак строки на месте: перо `x` (от начала строки), код и цвет (`None` — цвет текста).
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub x: i32,
    pub c: char,
    pub color: Option<[u8; 3]>,
}

/// Встроенный объект строки на месте: левый край `x` (перо), верх `y` от базовой линии, номер и размер.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Obj {
    pub x: i32,
    pub y: i32,
    pub id: i32,
    pub w: i32,
    pub h: i32,
}

/// Раскладка одной строки: знаки на местах, встроенные объекты и обмер — конечное перо и рамка `(левый, верх, правый,
/// низ)` относительно начала пера на базовой линии. `<td>` и `<align>` сдвигают только знаки: в обмере
/// (`pen`, `rect`) их нет.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub glyphs: Vec<Placed>,
    pub pen: i32,
    pub rect: (i32, i32, i32, i32),
    pub objects: Vec<Obj>,
}

/// Ширина куска до `</align>` или конца строки: обычные ходы знаков и ширины объектов, без `<fix>`, `<td>` и
/// дополнения `<format>`.
fn align_width(f: &Font, toks: &[Tok]) -> i32 {
    toks.iter()
        .take_while(|t| **t != Tok::AlignEnd)
        .map(|t| match t {
            Tok::Char(c) => f.adv(*c, false),
            Tok::Object { w, .. } => *w,
            _ => 0,
        })
        .sum()
}

/// Дополнение поля `<format=вид,N>` в пробелах: слева и справа; `toks` — всё после метки, `k` считается до `</format>`
/// или конца строки.
fn padding(toks: &[Tok], kind: u8, n: i32) -> (i32, i32) {
    let k = toks
        .iter()
        .take_while(|t| **t != Tok::FormatEnd)
        .filter(|t| matches!(t, Tok::Char(_)))
        .count() as i32;
    let gap = (n - k).max(0);
    match kind {
        1 => (gap, 0),
        2 => (gap / 2, gap - gap / 2),
        _ => (0, gap),
    }
}

/// Ход пробела для дополнения `<format>`: внутри `<fix>` — `Х`.
fn space_adv(f: &Font, fix: u32) -> i32 {
    if fix > 0 {
        f.max_adv
    } else {
        f.adv(' ', false)
    }
}

pub fn layout_justified(f: &Font, s: &str, m: i32, origin: i32) -> Line {
    justified(f, s, m, origin, false)
}

/// Буфер GBText у вступления и конца игры. Начало пера местное,
/// округление после каждого шага до f32.
pub fn layout_story_justified(f: &Font, s: &str, m: i32) -> Line {
    justified(f, s, m, 1, true)
}

/// В TalkText перо тоже местное, но начинается с отступа надписи в 2 точки.
/// Учитываем отступ до накопления дробных пробелов.
pub fn layout_dialog_justified(f: &Font, s: &str, m: i32) -> Line {
    justified(f, s, m, 2, true)
}

fn justified(f: &Font, s: &str, m: i32, origin: i32, single: bool) -> Line {
    let advance = |pen: f64, step: f64| {
        if single {
            f64::from(pen as f32 + step as f32)
        } else {
            pen + step
        }
    };
    let toks = tokens(s);
    let (mut c, mut n, mut seen, mut fix) = (0i32, 0i32, false, 0u32);
    for t in &toks {
        match t {
            Tok::Char(' ') if seen && fix == 0 => n += 1,
            Tok::Char(ch) => {
                c += f.adv(*ch, fix > 0);
                seen |= *ch != ' ';
            }
            Tok::Object { w, .. } => {
                c += w;
                seen = true;
            }
            Tok::Fix => fix += 1,
            Tok::FixEnd => fix = fix.saturating_sub(1),
            _ => {}
        }
    }
    if n == 0 {
        return layout(f, s);
    }
    let sp = f64::from(m - c) / f64::from(n);
    if sp < 2.0 {
        return layout(f, s);
    }
    let mut line = Line::default();
    let mut colors: Vec<[u8; 3]> = Vec::new();
    let (mut pen, mut seen, mut fix) = (f64::from(origin), false, 0u32);
    let at = |pen: f64| pen.trunc() as i32 - origin;
    // Поле `<format>`: дополнение справа и «пробелы внутри идут по ходу пробела» (влево и по центру с дополнением).
    let (mut fmt_after, mut fmt_plain) = (0, false);
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Char(ch) => {
                if f.glyph(*ch).is_some() {
                    line.glyphs.push(Placed {
                        x: at(pen),
                        c: *ch,
                        color: colors.last().copied(),
                    });
                }
                if *ch == ' ' && seen && fix == 0 && !fmt_plain {
                    pen = advance(pen, sp);
                } else {
                    pen = advance(pen, f64::from(f.adv(*ch, fix > 0)));
                    seen |= *ch != ' ';
                }
            }
            Tok::Object { id, w, h } => {
                line.objects.push(Obj {
                    x: at(pen),
                    y: 0,
                    id: *id,
                    w: *w,
                    h: *h,
                });
                pen = advance(pen, f64::from(*w));
                seen = true;
            }
            Tok::Color(c) => colors.push(*c),
            Tok::ColorEnd => {
                colors.pop();
            }
            Tok::Fix => fix += 1,
            Tok::FixEnd => fix = fix.saturating_sub(1),
            Tok::Format(kind, n) => {
                let (before, after) = padding(&toks[i + 1..], *kind, *n);
                fmt_plain = *kind != 1 && before + after > 0;
                fmt_after = after * space_adv(f, fix);
                if before > 0 {
                    pen = advance(pen, f64::from(before * space_adv(f, fix)));
                }
            }
            Tok::FormatEnd => {
                fmt_plain = false;
                let after = std::mem::take(&mut fmt_after);
                if after > 0 {
                    pen = advance(pen, f64::from(after));
                }
            }
            Tok::Td(_) | Tok::AlignLeft | Tok::Align(_) | Tok::AlignEnd => {}
        }
    }
    line.pen = at(pen);
    line.rect = line_rect(f, line.glyphs.iter().map(|p| (p.x, p.c)), line.pen);
    place_objects(&mut line);
    line
}

pub fn layout(f: &Font, s: &str) -> Line {
    let toks = tokens(s);
    let mut line = Line::default();
    let (mut x, mut fix) = (0i32, 0u32);
    let mut colors: Vec<[u8; 3]> = Vec::new();
    let mut fmt_after = 0i32;
    // На сколько знаки сдвинуты метками `<td>` и `<align>`: обмер идёт без сдвига.
    let mut shift = 0i32;
    let mut flat: Vec<(i32, char)> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Char(c) => {
                if f.glyph(*c).is_some() {
                    line.glyphs.push(Placed {
                        x,
                        c: *c,
                        color: colors.last().copied(),
                    });
                    flat.push((x - shift, *c));
                }
                x += f.adv(*c, fix > 0);
            }
            Tok::Color(c) => colors.push(*c),
            Tok::ColorEnd => {
                colors.pop();
            }
            Tok::Td(n) => {
                let d = (*n - x).max(0);
                x += d;
                shift += d;
            }
            Tok::Align(center) => {
                let w = align_width(f, &toks[i + 1..]);
                let d = if *center { w / 2 } else { w };
                x -= d;
                shift -= d;
            }
            Tok::Fix => fix += 1,
            Tok::FixEnd => fix = fix.saturating_sub(1),
            Tok::Format(kind, n) => {
                let (before, after) = padding(&toks[i + 1..], *kind, *n);
                x += before * space_adv(f, fix);
                fmt_after = after * space_adv(f, fix);
            }
            Tok::FormatEnd => x += std::mem::take(&mut fmt_after),
            Tok::Object { id, w, h } => {
                line.objects.push(Obj {
                    x,
                    y: 0,
                    id: *id,
                    w: *w,
                    h: *h,
                });
                x += w;
            }
            Tok::AlignLeft | Tok::AlignEnd => {}
        }
    }
    line.pen = x - shift;
    line.rect = line_rect(f, flat.into_iter(), line.pen);
    place_objects(&mut line);
    line
}

/// Объекты строки по вертикали — середина рамки знаков строки; ссылка выше знаков расширяет рамку.
/// У ответа границы знаков нужны отдельно: клиент в `station::row_geometry` объединяет их со значком 0
/// при расчёте высоты и положения строки.
fn place_objects(line: &mut Line) {
    let (top, bottom) = (line.rect.1, line.rect.3);
    for o in &mut line.objects {
        o.y = (top + bottom).div_euclid(2) - o.h / 2;
        if o.id != 0 {
            line.rect.1 = line.rect.1.min(o.y);
            line.rect.3 = line.rect.3.max(o.y + o.h);
        }
    }
}

/// Рамка строки: объединение плоскостей знаков и правой границы пера `pen`. Начало пера в неё не входит: левый
/// край — самый левый край плоскостей и может быть больше 0 (у `Font.2Normal` отступ `A` первого знака — 1).
fn line_rect(
    f: &Font,
    glyphs: impl Iterator<Item = (i32, char)>,
    pen: i32,
) -> (i32, i32, i32, i32) {
    let (mut l, mut t, mut r, mut b) = (pen, 0, pen, 0);
    for (x, c) in glyphs {
        let Some(g) = f.glyph(c) else { continue };
        for pl in g.solid.iter().chain(g.soft.iter()) {
            l = l.min(x + pl.l);
            t = t.min(pl.t);
            r = r.max(x + pl.l + pl.w);
            b = b.max(pl.t + pl.h);
        }
    }
    (l, t, r, b)
}

/// Слова для переноса: знак и все следующие до ближайшего пробела (метки идут со своим словом).
fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut format = false;
    let mut rest = s;
    while !rest.is_empty() {
        if let Some(tail) = rest.strip_prefix("<<") {
            cur.push_str("<<");
            rest = tail;
            continue;
        }
        if rest.starts_with('<')
            && let Some(end) = rest.find('>')
        {
            cur.push_str(&rest[..=end]);
            match tag(&rest[1..end]) {
                Some(Tok::Format(..)) => format = true,
                Some(Tok::FormatEnd) if format => {
                    format = false;
                    out.push(std::mem::take(&mut cur));
                }
                _ => {}
            }
            rest = &rest[end + 1..];
            continue;
        }
        let c = rest.chars().next().unwrap();
        if c == ' ' && !format && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        cur.push(c);
        rest = &rest[c.len_utf8()..];
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn wrap(f: &Font, s: &str, m: i32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for para in s.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)) {
        let from = lines.len();
        let mut cur = String::new();
        for (i, w) in words(para).into_iter().enumerate() {
            let next = format!("{cur}{w}");
            if i == 0 || layout(f, &next).pen <= m {
                cur = next;
            } else {
                lines.push(std::mem::replace(&mut cur, w));
            }
            while i == 0 && layout(f, &cur).pen > m && cur.chars().count() > 1 {
                let (head, tail) = split_fit(f, &cur, m);
                lines.push(head);
                cur = tail;
            }
        }
        let blank = cur.chars().all(|c| c == ' ');
        if !para.is_empty() && (!blank || lines.len() == from) {
            lines.push(cur);
        }
        for l in lines.iter_mut().skip(from + 1) {
            l.drain(..l.len() - l.trim_start_matches(' ').len());
        }
    }
    lines
}

/// Самое длинное начало строки, которое влезает в `m` (хотя бы один знак), и остаток.
fn split_fit(f: &Font, s: &str, m: i32) -> (String, String) {
    let cs: Vec<char> = s.chars().collect();
    let mut k = 1;
    while k < cs.len() && layout(f, &cs[..=k].iter().collect::<String>()).pen <= m {
        k += 1;
    }
    (cs[..k].iter().collect(), cs[k..].iter().collect())
}

/// Нарисовать строку в картинку: перо на базовой линии в точке `(x, y)`, цвет текста `color`; `marks` — учитывать
/// ли цветовые метки. Точки вне картинки отбрасываются.
pub fn draw_line(
    f: &Font,
    im: &mut Rgba,
    line: &Line,
    x: i32,
    y: i32,
    color: [u8; 3],
    marks: bool,
) {
    for p in &line.glyphs {
        let Some(g) = f.glyph(p.c) else { continue };
        let c = if marks {
            p.color.unwrap_or(color)
        } else {
            color
        };
        for pl in g.solid.iter().chain(g.soft.iter()) {
            for &(cx, cy, a) in &pl.pts {
                let px = i64::from(x + p.x + pl.l + i32::from(cx));
                let py = i64::from(y + pl.t + i32::from(cy));
                im.put(px, py, [c[0], c[1], c[2], a]);
            }
        }
    }
}
