//! Надпись и подпись кнопки: текст рисуется шрифтом `.aft` в картинку размером
//! с надпись, место строк — по `AlignX` и `AlignY`, тень и обводка — без цветовых меток.

use mv_media::Rgba;
use mv_media::aft::{self, Font, Line};

/// Как ставить текст в прямоугольник.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct Look {
    pub align_x: String,
    pub align_y: String,
    pub wrap: bool,
    pub color: [u8; 3],
    /// Смещение тени, её цвет; толщина обводки, её цвет.
    pub shadow: (i32, [u8; 3]),
    pub border: (i32, [u8; 3]),
    /// Растяжка по ширине идёт от левого края надписи на экране.
    /// У TalkText перо местное, начало на второй точке от края буфера.
    pub origin: Option<i32>,
    /// Своё место пера: начало и базовая линия в надписи — у поля ввода.
    pub pen: Option<(i32, i32)>,
}

/// Строки после переноса и их раскладки. `justify` — по ширине: каждая строка, кроме последней строки абзаца.
fn lines(
    f: &Font,
    text: &[String],
    w: i32,
    wrap: bool,
    justify: bool,
    origin: Option<i32>,
) -> Vec<Line> {
    lines_with(f, text, w, wrap, |s| {
        if !justify {
            aft::layout(f, s)
        } else if let Some(x) = origin {
            aft::layout_justified(f, s, w - 4, x + 2)
        } else {
            aft::layout_dialog_justified(f, s, w - 4)
        }
    })
}

fn lines_with(
    f: &Font,
    text: &[String],
    w: i32,
    wrap: bool,
    inner: impl Fn(&str) -> Line,
) -> Vec<Line> {
    // Стопка цветов — одна на надпись: цвет, открытый в строке, действует и в следующих строках —
    // после переноса и после перевода строки.
    let mut stack: Vec<String> = Vec::new();
    let mut carry = |s: &str| -> String {
        let line = format!("{}{s}", stack.concat());
        color_stack(s, &mut stack);
        line
    };
    if !wrap {
        // Перевод строки в самом конце текста строки не добавляет.
        let text = match text {
            [head @ .., last] if last.is_empty() && !head.is_empty() => head,
            _ => text,
        };
        return text.iter().map(|s| aft::layout(f, &carry(s))).collect();
    }
    let mut out = Vec::new();
    for t in text {
        let ws = aft::wrap(f, t, w - 4);
        let last = ws.len().saturating_sub(1);
        for (i, s) in ws.iter().enumerate() {
            let s = carry(s);
            out.push(if i < last {
                inner(&s)
            } else {
                aft::layout(f, &s)
            });
        }
    }
    out
}

/// Стопка цветовых меток после строки `s`: `<color=r,g,b>` кладёт метку, `</color>` снимает; `<<` —
/// знак, не метка.
fn color_stack(s: &str, stack: &mut Vec<String>) {
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        let after = &rest[i + 1..];
        if let Some(r) = after.strip_prefix('<') {
            rest = r;
            continue;
        }
        let Some(j) = after.find('>') else {
            break;
        };
        let tag = after[..j].to_ascii_lowercase();
        if tag == "/color" {
            stack.pop();
        } else if let Some(v) = tag.strip_prefix("color=")
            && v.split(',')
                .filter(|n| n.trim().parse::<i32>().is_ok())
                .count()
                >= 3
        {
            stack.push(format!("<{}>", &after[..j]));
        }
        rest = &after[j + 1..];
    }
}

fn text_box(f: &Font, ls: &[Line]) -> (i32, i32) {
    let lh = f.line_height();
    let l0 = ls.first().map_or(0, |ln| ln.rect.0);
    let (mut l, mut t, mut r, mut b) = (l0, 0, 0, 0);
    for (i, ln) in ls.iter().enumerate() {
        let base = i as i32 * lh;
        l = l.min(ln.rect.0);
        t = t.min(base + ln.rect.1);
        r = r.max(ln.rect.2).max(ln.pen);
        b = b.max(base + ln.rect.3);
    }
    (r - l, b - t)
}

/// Ширина строки — её рамка вместе с ходом пера.
fn line_w(ln: &Line) -> i32 {
    ln.rect.2.max(ln.pen) - ln.rect.0
}

/// `AlignX = Center` с меткой `<td=…>` в тексте рисуется от левого края, как `Left`.
fn output_look<'a>(look: &'a Look, text: &[String]) -> std::borrow::Cow<'a, Look> {
    if look.align_x == "Center" && text.iter().any(|s| s.contains("<td=")) {
        std::borrow::Cow::Owned(Look {
            align_x: "Left".into(),
            ..look.clone()
        })
    } else {
        std::borrow::Cow::Borrowed(look)
    }
}

/// Базовая линия первой строки и левый край блока строк в прямоугольнике `w × h`: обводка и тень места не меняют, `+ 2` к высоте — только с переносом.
fn place(f: &Font, ls: &[Line], look: &Look, w: i32, h: i32) -> (i32, i32) {
    if let Some(p) = look.pen {
        return p;
    }
    let (tw, th) = text_box(f, ls);
    let th = th + if look.wrap { 2 } else { 0 };
    let x = match look.align_x.as_str() {
        _ if look.wrap => 2,
        "Right" => w - tw - 2,
        "Center" => w / 2 - tw / 2,
        _ => 2,
    };
    let n = ls.len().max(1) as i32;
    let base = match look.align_y.as_str() {
        "CenterEx" if !look.wrap => h / 2 - (f.line_height() * (n - 1) + f.center) / 2 + f.center,
        "Top" | "Auto" => 2 + f.up - 2,
        "Bottom" => h - th - 2 + f.up - 2,
        _ => h / 2 - th / 2 + f.up - 2,
    };
    (x, base)
}

fn line_x(ln: &Line, look: &Look, w: i32, block_x: i32) -> i32 {
    if !look.wrap {
        return block_x;
    }
    match look.align_x.as_str() {
        "Right" => w - line_w(ln),
        "Center" => w / 2 - line_w(ln) / 2,
        _ => 2,
    }
}

/// Строк текста `text` в надписи шириной `w` с переносом; пустой текст — одна.
pub fn rows(f: &Font, text: &str, w: i32) -> i32 {
    aft::wrap(f, text, w - 4).len().max(1) as i32
}

/// Высота самой надписи с учётом переноса, рамок знаков, тени и обводки: высота рамки += 2 и
/// обводка + max(обводка, тень).
pub fn height(f: &Font, text: &[String], look: &Look, w: i32) -> i32 {
    let ls = lines(f, text, w, look.wrap, look.align_x == "Auto", look.origin);
    text_box(f, &ls).1 + 2 + look.border.0 + look.border.0.max(look.shadow.0)
}

/// Размер надписи с `AlignX`, `AlignY` = `Auto`: `tw + 4` и `th + 4`, у
/// каждой оси — своя; обводка и тень не входят.
pub fn auto_size(f: &Font, text: &[String], look: &Look, w: i32) -> (i32, i32) {
    let ls = lines(f, text, w, look.wrap, look.align_x == "Auto", look.origin);
    let (tw, th) = text_box(f, &ls);
    (tw + 4, th + if look.wrap { 2 } else { 0 } + 4)
}

/// Встроенные объекты надписи в точках прямоугольника `w × h`: левый верхний угол места, номер,
/// размер места — по той же раскладке, что [`render`].
pub fn objects(f: &Font, text: &[String], look: &Look, w: i32, h: i32) -> Vec<aft::Obj> {
    let look = &*output_look(look, text);
    let ls = lines(f, text, w, look.wrap, look.align_x == "Auto", look.origin);
    let (bx, base) = place(f, &ls, look, w, h);
    let mut out = Vec::new();
    for (i, ln) in ls.iter().enumerate() {
        let x = line_x(ln, look, w, bx);
        let y = base + i as i32 * f.line_height();
        out.extend(ln.objects.iter().map(|o| aft::Obj {
            x: x + o.x,
            y: y + o.y,
            ..*o
        }));
    }
    out
}

/// Цвет надписи на экране: игра хранит его в 565 с отбрасыванием дроби
/// (`trunc(r / 255 · 31)`, зелёный — `· 63`) и выводит сдвигом без младших бит: (205, 205, 205) → (192, 200, 192).
/// Цветовые метки текста идут точным цветом.
pub fn screen_color(c: [u8; 3]) -> [u8; 3] {
    let q = |v: u8, bits: u32| {
        let m = (1u32 << bits) - 1;
        ((u32::from(v) * m / 255) << (8 - bits)) as u8
    };
    [q(c[0], 5), q(c[1], 6), q(c[2], 5)]
}

/// В буфере вступления и конца игры перо отсчитывается от картинки,
/// цвета точные, четыре копии обводки лежат по диагоналям.
pub fn render_story(f: &Font, text: &[String], look: &Look, w: i32, h: i32) -> Rgba {
    let mut im = Rgba::new(w.max(1) as u32, h.max(1) as u32);
    let ls = lines_with(f, text, w, true, |s| {
        aft::layout_story_justified(f, s, w - 4)
    });
    for (i, ln) in ls.iter().enumerate() {
        let y = 1 + f.up + i as i32 * f.line_height();
        for dx in [-1, 1] {
            for dy in [-1, 1] {
                aft::draw_line(f, &mut im, ln, 2 + dx, y + dy, look.border.1, false);
            }
        }
        aft::draw_line(f, &mut im, ln, 2, y, look.color, true);
    }
    im
}

/// Картинка надписи размером `w × h`: тень, обводка, текст; цвета надписи, тени и обводки
/// — как на экране игры ([`screen_color`]).
pub fn render(f: &Font, text: &[String], look: &Look, w: i32, h: i32) -> Rgba {
    let mut im = Rgba::new(w.max(1) as u32, h.max(1) as u32);
    let look = &*output_look(look, text);
    let ls = lines(f, text, w, look.wrap, look.align_x == "Auto", look.origin);
    let (bx, base) = place(f, &ls, look, w, h);
    let mut draw = |dx: i32, dy: i32, color: [u8; 3], marks: bool| {
        for (i, ln) in ls.iter().enumerate() {
            let x = line_x(ln, look, w, bx) + dx;
            let y = base + i as i32 * f.line_height() + dy;
            aft::draw_line(f, &mut im, ln, x, y, screen_color(color), marks);
        }
    };
    // Весь текст надписи сразу: сперва тень всех строк, потом обводка — четыре копии по диагоналям, потом сам текст.
    let (s, b) = (look.shadow.0, look.border.0);
    if s > 0 {
        draw(s, s, look.shadow.1, false);
    }
    if b > 0 {
        for (dx, dy) in [(-b, -b), (b, -b), (-b, b), (b, b)] {
            draw(dx, dy, look.border.1, false);
        }
    }
    draw(0, 0, look.color, true);
    im
}
