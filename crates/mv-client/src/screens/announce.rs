use super::flow_bar::{Fonts, cover, over, rr_dist, text, triangle};
use crate::gfx::{Draw, Gfx, Inst, Pipe, TexId};
use image::RgbaImage;
use mv_media::Rgba;
use mv_proto::ServerMsg;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Столько новое объявление развёрнуто само.
const OPEN: Duration = Duration::from_secs(20);
/// Последние секунды срока — красным.
const LAST: u64 = 60;
/// Поле под свечение вокруг плашки.
const PAD: i32 = 10;
/// Срез углов.
const CUT: f32 = 12.0;
const LINE: i32 = 19;
const STRIP_H: i32 = 32;

type Rgb = [u8; 3];
const WHITE: Rgb = [236, 246, 250];
const GREY: Rgb = [150, 184, 198];

/// Цвета: край, текст, низ полосы слева.
struct Accent(Rgb, Rgb, Rgb);
const AMBER: Accent = Accent([214, 150, 40], [255, 206, 96], [120, 72, 8]);
const RED: Accent = Accent([226, 66, 48], [255, 128, 108], [120, 20, 14]);

#[derive(Clone, Debug, PartialEq)]
struct Notice {
    id: u64,
    text: String,
    end: Option<Instant>,
}

impl Notice {
    fn left(&self, now: Instant) -> Option<u64> {
        let left = self.end?.saturating_duration_since(now);
        Some(left.as_secs_f64().ceil() as u64)
    }
}

/// Объявления живых подключений: лобби держит чат и вход в партию сразу.
static HEARD: Mutex<Vec<(u64, Notice)>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);
static FOLD: Mutex<Option<Fold>> = Mutex::new(None);

/// Подключение к серверу; закрыто — его объявление забыто.
pub struct Link(u64);

impl Link {
    pub fn new() -> Self {
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    /// Объявление ли это: тогда оно взято, экрану его не передавать.
    pub fn heard(&self, m: &ServerMsg) -> bool {
        let ServerMsg::Announce { id, text, left } = m else {
            return false;
        };
        if let Ok(mut all) = HEARD.lock() {
            all.retain(|(link, _)| *link != self.0);
            if !text.is_empty() {
                let end =
                    left.and_then(|s| Instant::now().checked_add(Duration::from_secs(s.into())));
                let text = text.replace(['<', '>', '{', '}'], "");
                all.push((self.0, Notice { id: *id, text, end }));
            }
        }
        true
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Ok(mut all) = HEARD.lock() {
            all.retain(|(link, _)| *link != self.0);
        }
    }
}

fn current() -> Option<Notice> {
    HEARD.lock().ok()?.last().map(|(_, n)| n.clone())
}

/// Строка для чата экрана, если об этом объявлении он ещё не писал (`told` — номер последнего).
pub fn chat_line(told: &mut u64) -> Option<String> {
    let n = current().filter(|n| n.id != *told)?;
    *told = n.id;
    Some(format!("Объявление сервера: {}", n.text))
}

/// Развёрнуто ли объявление.
#[derive(Clone, Debug, PartialEq)]
struct Fold {
    id: u64,
    open: bool,
    since: Instant,
    last: bool,
}

impl Fold {
    fn step(cur: &mut Option<Self>, n: &Notice, now: Instant) -> bool {
        let last = n.left(now).is_some_and(|s| s <= LAST);
        let f = cur.get_or_insert_with(|| Self::new(n.id, now));
        if f.id != n.id {
            *f = Self::new(n.id, now);
        }
        if last && !f.last {
            f.open = true;
        }
        f.last = last;
        if f.open && !last && now.saturating_duration_since(f.since) > OPEN {
            f.open = false;
        }
        f.open
    }

    fn new(id: u64, since: Instant) -> Self {
        Self {
            id,
            open: true,
            since,
            last: false,
        }
    }

    fn set(cur: &mut Option<Self>, open: bool, now: Instant) {
        if let Some(f) = cur {
            (f.open, f.since) = (open, now);
        }
    }
}

/// Где плашка: в партии — между табло и радаром, в разделах меню — над списком, мимо портрета.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    Party,
    Menu,
}

impl Place {
    /// Левый край, верх и ширина развёрнутой плашки на экране шириной `sw`.
    fn at(self, sw: i32) -> (i32, i32, i32) {
        match self {
            Self::Party => {
                // Табло с язычком — 322 точки слева, радар — 182 справа.
                let w = (sw - 326 - 186).clamp(360, 620);
                let x = ((sw - w) / 2).min(sw - 186 - w).max(326.min(sw - w)).max(0);
                (x, 14, w)
            }
            Self::Menu => ((sw / 2 - 338).max(0), 9, 478.min(sw)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Look {
    open: bool,
    last: bool,
    hover: bool,
    clock: Option<String>,
    text: String,
    w: i32,
}

/// Плашка одного экрана: картинка и мышь.
#[derive(Default)]
pub struct Layer {
    fonts: Option<Fonts>,
    shown: Option<Look>,
    tex: Option<TexId>,
    /// Место на экране: x, y, ширина, высота.
    at: Option<(i32, i32, i32, i32)>,
    hover: bool,
    down: bool,
}

/// «9:42», от часа — «1:05:00».
fn clock(left: u64) -> String {
    let (h, m, s) = (left / 3600, left / 60 % 60, left % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// Слово свёрнутой полоски.
fn strip_text(n: &Notice, now: Instant) -> &'static str {
    match n.left(now) {
        None => "Объявление сервера",
        Some(0) => "Сервер обновляется",
        Some(_) => "Обновление сервера через",
    }
}

impl Layer {
    /// Картинки прежнего экрана освобождены. Выбор свёртки живёт отдельно в FOLD.
    pub fn screen_changed(&mut self) {
        *self = Self::default();
    }

    pub fn draw(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>, place: Place) {
        self.at = None;
        let now = Instant::now();
        let Some(n) = current() else { return };
        let Ok(mut fold) = FOLD.lock() else { return };
        let open = Fold::step(&mut fold, &n, now);
        drop(fold);
        let left = n.left(now);
        let fonts = self.fonts.get_or_insert_with(Fonts::load);
        let (sw, _) = gfx.size();
        let (mut x, mut y, mut w) = place.at(sw as i32);
        let time = left.map(clock);
        if !open {
            let mid = x + w / 2;
            let clock = time.as_deref().filter(|_| left != Some(0));
            w = 40
                + width(&fonts.reg, 14.0, strip_text(&n, now))
                + 34
                + clock.map_or(0, |c| width(&fonts.bold, 15.0, c) + 12);
            (x, y) = (mid - w / 2, 8);
        }
        let look = Look {
            open,
            last: left.is_some_and(|s| s <= LAST),
            hover: self.hover,
            clock: time.filter(|_| open || left != Some(0)),
            text: if open {
                n.text.clone()
            } else {
                strip_text(&n, now).to_string()
            },
            w,
        };
        if self.shown.as_ref() != Some(&look) || self.tex.is_none() {
            let im = render(fonts, &look);
            let im = Rgba {
                w: im.width(),
                h: im.height(),
                px: im.into_raw(),
            };
            self.tex = Some(match self.tex {
                Some(t) => gfx.update(t, &im),
                None => gfx.upload(&im),
            });
            self.shown = Some(look);
        }
        let Some(t) = self.tex else { return };
        let (tw, th) = gfx.tex_size(t);
        self.at = Some((x, y, w, th as i32 - 2 * PAD));
        out.push(Draw {
            tex: t,
            pipe: Pipe::Sprite,
            inst: Inst {
                center: [(x - PAD) as f32 + tw / 2.0, (y - PAD) as f32 + th / 2.0],
                half: [tw / 2.0, th / 2.0],
                rot: 0.0,
                color: [1.0; 4],
                extra: [0.0; 4],
                uv: [0.0, 0.0, 1.0, 1.0],
            },
        });
    }

    fn over(&self, mx: i32, my: i32) -> bool {
        self.at
            .is_some_and(|(x, y, w, h)| mx >= x && my >= y && mx < x + w && my < y + h)
    }

    /// Над кнопкой: у плашки — крестик, полоска — вся.
    fn button(&self, mx: i32, my: i32) -> bool {
        let open = self.shown.as_ref().is_some_and(|l| l.open);
        self.over(mx, my)
            && (!open
                || self
                    .at
                    .is_some_and(|(x, y, w, _)| mx >= x + w - 32 && my < y + 30))
    }

    /// Мышь над плашкой: экрану под ней её не передавать.
    pub fn hover(&mut self, mx: i32, my: i32) -> bool {
        self.hover = self.button(mx, my);
        self.over(mx, my)
    }

    pub fn mouse_down(&mut self, mx: i32, my: i32) -> bool {
        self.down = self.over(mx, my);
        self.down
    }

    /// Отпускание: взято ли оно плашкой.
    pub fn mouse_up(&mut self, mx: i32, my: i32) -> bool {
        if !std::mem::take(&mut self.down) {
            return false;
        }
        if self.button(mx, my)
            && let Some(open) = self.shown.as_ref().map(|l| l.open)
            && let Ok(mut f) = FOLD.lock()
        {
            Fold::set(&mut f, !open, Instant::now());
        }
        true
    }
}

fn width(f: &fontdue::Font, px: f32, s: &str) -> i32 {
    let w: f32 = s.chars().map(|c| f.metrics(c, px).advance_width).sum();
    w.ceil() as i32
}

/// Строки текста не шире `w`; слово длиннее строки режется.
fn wrap(f: &fontdue::Font, px: f32, s: &str, w: i32) -> Vec<String> {
    let mut out = vec![String::new()];
    for word in s.split_whitespace() {
        let line = out.last().map_or("", String::as_str);
        let joined = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if width(f, px, &joined) <= w {
            *out.last_mut().expect("строка есть") = joined;
            continue;
        }
        if !line.is_empty() {
            out.push(String::new());
        }
        for c in word.chars() {
            let line = out.last_mut().expect("строка есть");
            line.push(c);
            if line.chars().count() > 1 && width(f, px, line) > w {
                line.pop();
                out.push(c.to_string());
            }
        }
    }
    out
}

/// Расстояние со знаком до плашки `w`×`h` со срезанными правым верхним и левым нижним углами.
fn plate(x: f32, y: f32, w: f32, h: f32) -> f32 {
    let side = (-x).max(x - w).max(-y).max(y - h);
    let tr = (x - (w - CUT) - y) * std::f32::consts::FRAC_1_SQRT_2;
    let bl = (y - (h - CUT) - x) * std::f32::consts::FRAC_1_SQRT_2;
    side.max(tr).max(bl)
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|k| (f32::from(a[k]) * (1.0 - t) + f32::from(b[k]) * t) as u8)
}

fn render(f: &Fonts, l: &Look) -> RgbaImage {
    let accent = if l.last { &RED } else { &AMBER };
    let clock_w = if l.open && l.clock.is_some() { 146 } else { 0 };
    let lines = if l.open {
        wrap(
            &f.reg,
            15.0,
            &l.text,
            l.w - 66 - clock_w - if clock_w > 0 { 12 } else { 16 },
        )
    } else {
        vec![]
    };
    let h = if l.open {
        (52 + LINE * lines.len() as i32).max(90)
    } else {
        STRIP_H
    };
    let mut im = RgbaImage::new((l.w + 2 * PAD) as u32, (h + 2 * PAD) as u32);
    let (w, hf) = (l.w as f32, h as f32);
    for py in 0..im.height() as i32 {
        for px in 0..im.width() as i32 {
            let (x, y) = ((px - PAD) as f32 + 0.5, (py - PAD) as f32 + 0.5);
            let d = plate(x, y, w, hf);
            if l.open && d > 0.0 {
                let k = (1.0 - d / PAD as f32).max(0.0);
                over(&mut im, px, py, accent.0, 0.4 * k * k);
            }
            over(&mut im, px, py, [8, 96, 132], cover(d));
            over(&mut im, px, py, [4, 15, 24], cover(d + 2.0));
            over(&mut im, px, py, [14, 58, 80], cover((d + 4.0).abs() - 0.5));
            // Полоса слева, как у карточек табло.
            if (5.0..12.0).contains(&x) {
                let c = mix(accent.0, accent.2, (y / hf).clamp(0.0, 1.0));
                over(&mut im, px, py, c, cover(d + 5.0));
            }
        }
    }
    let (ox, oy) = (PAD, PAD);
    if l.open {
        horn(
            &mut im,
            (ox + 20) as f32,
            (oy + h / 2 - 17) as f32,
            34.0,
            accent.1,
        );
        let title = "ОБЪЯВЛЕНИЕ СЕРВЕРА";
        text(&mut im, f, true, 12.0, ox + 66, oy + 9, title, accent.1, 0);
        for (i, s) in lines.iter().enumerate() {
            let y = oy + 30 + LINE * i as i32;
            text(&mut im, f, false, 15.0, ox + 66, y, s, WHITE, 0);
        }
        if let Some(c) = &l.clock {
            for y in 14..h - 14 {
                over(&mut im, ox + l.w - clock_w, oy + y, [24, 84, 110], 1.0);
            }
            let mid = ox + l.w - 91;
            let px = if c.len() > 5 { 22.0 } else { 28.0 };
            let (cw, y) = (width(&f.bold, px, c), oy + h / 2 - 9 - (px * 0.6) as i32);
            text(&mut im, f, true, px, mid - cw / 2, y, c, accent.1, 0);
            let s = "до обновления";
            let sw = width(&f.reg, 12.0, s);
            text(
                &mut im,
                f,
                false,
                12.0,
                mid - sw / 2,
                oy + h / 2 + 13,
                s,
                GREY,
                0,
            );
        }
        button(&mut im, ox + l.w - 28, oy + 8, 18, true, l.hover);
    } else {
        horn(&mut im, (ox + 16) as f32, (oy + 7) as f32, 18.0, accent.1);
        text(&mut im, f, false, 14.0, ox + 40, oy + 7, &l.text, WHITE, 0);
        if let Some(c) = &l.clock {
            let cw = width(&f.bold, 15.0, c);
            text(
                &mut im,
                f,
                true,
                15.0,
                ox + l.w - 34 - cw,
                oy + 6,
                c,
                accent.1,
                0,
            );
        }
        button(&mut im, ox + l.w - 26, oy + 8, 16, false, l.hover);
    }
    im
}

/// Выпуклый четырёхугольник, вершины по часовой стрелке.
fn quad(im: &mut RgbaImage, q: [(f32, f32); 4], c: Rgb) {
    let edge = |a: (f32, f32), b: (f32, f32), x: f32, y: f32| {
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        ((x - a.0) * ey - (y - a.1) * ex) / ex.hypot(ey)
    };
    let span = |v: [f32; 4]| {
        let lo = v.into_iter().fold(f32::MAX, f32::min);
        let hi = v.into_iter().fold(f32::MIN, f32::max);
        lo as i32 - 1..=hi as i32 + 1
    };
    for py in span(q.map(|p| p.1)) {
        for px in span(q.map(|p| p.0)) {
            let (x, y) = (px as f32 + 0.5, py as f32 + 0.5);
            let d = (0..4).map(|k| edge(q[k], q[(k + 1) % 4], x, y));
            over(im, px, py, c, cover(d.fold(f32::MIN, f32::max)));
        }
    }
}

/// Рупор в квадрате `n` точек.
fn horn(im: &mut RgbaImage, x: f32, y: f32, n: f32, c: Rgb) {
    let k = n / 32.0;
    let p = |a: f32, b: f32| (x + a * k, y + b * k);
    for q in [
        [p(3.0, 12.0), p(10.5, 12.0), p(10.5, 20.0), p(3.0, 20.0)],
        [p(10.0, 12.0), p(22.0, 5.0), p(22.0, 27.0), p(10.0, 20.0)],
        [p(6.0, 19.5), p(11.0, 19.5), p(13.0, 28.0), p(8.0, 28.0)],
    ] {
        quad(im, q, c);
    }
    let (cx, cy) = p(22.0, 16.0);
    let r = 9.0 * k + 2.0;
    for py in (cy - r) as i32..=(cy + r) as i32 {
        for px in cx as i32..=(cx + r) as i32 {
            let (dx, dy) = (px as f32 + 0.5 - cx, py as f32 + 0.5 - cy);
            if dx <= 0.0 || dy.abs() > dx * 1.11 {
                continue;
            }
            for ring in [5.0, 9.0] {
                over(
                    im,
                    px,
                    py,
                    c,
                    cover((dx.hypot(dy) - ring * k).abs() - 1.1 * k),
                );
            }
        }
    }
}

/// Кнопка `n`×`n`: крестик или стрелка вниз.
fn button(im: &mut RgbaImage, x: i32, y: i32, n: i32, cross: bool, hover: bool) {
    let (top, low) = if hover {
        ([70, 205, 230], [24, 130, 156])
    } else {
        ([30, 160, 186], [10, 90, 110])
    };
    let dark = [2, 30, 40];
    let (a, b) = (n as f32 * 0.3, n as f32 * 0.7);
    for py in 0..n {
        for px in 0..n {
            let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
            let d = rr_dist(fx, fy, 0.0, 0.0, n as f32, n as f32, 4.0);
            over(im, x + px, y + py, mix(top, low, fy / n as f32), cover(d));
            if cross && fx > a - 1.0 && fx < b + 1.0 && fy > a - 1.0 && fy < b + 1.0 {
                let to = (fx - fy).abs().min((fx + fy - n as f32).abs());
                let d = to * std::f32::consts::FRAC_1_SQRT_2 - 1.2;
                over(im, x + px, y + py, dark, cover(d));
            }
        }
    }
    if !cross {
        let (fx, fy, n) = (x as f32, y as f32, n as f32);
        triangle(
            im,
            (fx + a, fy + n * 0.38),
            (fx + b, fy + n * 0.38),
            (fx + n / 2.0, fy + n * 0.7),
            dark,
        );
    }
}
