use image::RgbaImage;
use mv_media::Rgba;
use mv_proto::{DAY_MS_MAX, DAY_MS_MIN, DaySpeed};

/// Размер панели.
pub const W: i32 = 164;
pub const H: i32 = 62;
/// Шкала: 10 мин — `X0`, 1 с — `X1`, «Макс» — `XMAX`; полоса — на высоте `TRACK_Y`.
const X0: f32 = 12.0;
const X1: f32 = 126.0;
const XMAX: f32 = 150.0;
const TRACK_Y: i32 = 39;
/// Кнопка паузы: центр и радиус.
const BTN: (i32, i32, i32) = (17, 17, 11);
/// Притяжение к делению, точек.
const SNAP: f32 = 3.0;

/// Деления шкалы, мс на сутки.
pub const MARKS: [u64; 8] = [
    600_000, 300_000, 60_000, 30_000, 20_000, 10_000, 5_000, 1_000,
];
/// Подписанные деления.
const LABELS: [(u64, &str); 4] = [
    (600_000, "10м"),
    (60_000, "1м"),
    (10_000, "10с"),
    (1_000, "1с"),
];

const CYAN: [u8; 3] = [79, 195, 232];
const WHITE: [u8; 3] = [230, 240, 250];
const YELLOW: [u8; 3] = [0xF4, 0xD3, 0x5E];
const GREEN: [u8; 3] = [0x6E, 0xE0, 0x6E];
const GREY: [u8; 3] = [140, 150, 160];

/// Доля шкалы 0…1 по сроку суток: 10 мин — 0, 1 с — 1, логарифмом.
pub fn frac_of(ms: u64) -> f32 {
    let (lo, hi) = ((DAY_MS_MIN as f64).ln(), (DAY_MS_MAX as f64).ln());
    let v = (ms.clamp(DAY_MS_MIN, DAY_MS_MAX) as f64).ln();
    ((hi - v) / (hi - lo)) as f32
}

/// Срок суток по доле шкалы, округлённый: до 10 с — до десятых секунды, до минуты — до секунды, дальше — до 5 с.
pub fn ms_of(f: f32) -> u64 {
    let (lo, hi) = ((DAY_MS_MIN as f64).ln(), (DAY_MS_MAX as f64).ln());
    let ms = (hi - f64::from(f.clamp(0.0, 1.0)) * (hi - lo)).exp();
    let step = match ms {
        m if m < 10_000.0 => 100.0,
        m if m < 60_000.0 => 1_000.0,
        _ => 5_000.0,
    };
    ((ms / step).round() * step).clamp(DAY_MS_MIN as f64, DAY_MS_MAX as f64) as u64
}

/// Место ручки на панели.
pub fn x_of(s: DaySpeed) -> f32 {
    if s.max {
        XMAX
    } else {
        X0 + frac_of(s.ms) * (X1 - X0)
    }
}

/// Скорость под точкой `x` шкалы: за серединой между «1 с» и «Макс» — «Макс»; рядом с делением — оно само.
pub fn speed_at(x: f32) -> DaySpeed {
    if x > (X1 + XMAX) / 2.0 {
        return DaySpeed {
            max: true,
            ..DaySpeed::default()
        };
    }
    let ms = MARKS
        .iter()
        .copied()
        .find(|&m| (x - x_of(DaySpeed { ms: m, max: false })).abs() <= SNAP)
        .unwrap_or_else(|| ms_of((x - X0) / (X1 - X0)));
    DaySpeed { ms, max: false }
}

/// Срок по-русски: «1,5 с», «30 с», «2 мин», «2 мин 30 с».
pub fn dur_text(ms: u64) -> String {
    if ms < 10_000 && !ms.is_multiple_of(1_000) {
        return format!("{},{} с", ms / 1_000, ms % 1_000 / 100);
    }
    let s = ms.div_ceil(1_000);
    match (s / 60, s % 60) {
        (0, s) => format!("{s} с"),
        (m, 0) => format!("{m} мин"),
        (m, s) => format!("{m} мин {s} с"),
    }
}

/// Подпись срока: «сутки / 30 с», «сутки / Макс».
pub fn period_text(s: DaySpeed) -> String {
    if s.max {
        "сутки / Макс".into()
    } else {
        format!("сутки / {}", dur_text(s.ms))
    }
}

/// Подпись паузы: имя поставившего; новая или загруженная партия (имени нет) — «Пауза».
pub fn pause_text(who: &str) -> String {
    if who.is_empty() {
        "Пауза".into()
    } else {
        format!("Пауза: {who}")
    }
}

/// Что показать.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub speed: DaySpeed,
    pub paused: Option<String>,
    /// Свой игрок — хозяин партии: ползунок его.
    pub owner: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Pause,
    Slider,
}

/// Действие игрока на панели.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// Поставить (`true`) или снять паузу.
    Pause(bool),
    Speed(DaySpeed),
}

pub(super) struct Fonts {
    pub(super) reg: fontdue::Font,
    pub(super) bold: fontdue::Font,
}

impl Fonts {
    pub(super) fn load() -> Self {
        Self {
            reg: crate::text::regular(),
            bold: crate::text::bold(),
        }
    }
}

/// Панель: картинка, наведение, нажатие и протаскивание ручки.
pub struct FlowBar {
    fonts: Option<Fonts>,
    tried: bool,
    img: RgbaImage,
    model: Option<Model>,
    shown: Option<(Model, Option<Part>, Option<i32>)>,
    hover: Option<Part>,
    press: Option<Part>,
    /// Нажатие пришлось на панель: отпускание тоже её.
    down: bool,
    drag: Option<f32>,
}

impl Default for FlowBar {
    fn default() -> Self {
        Self::new()
    }
}

impl FlowBar {
    pub fn new() -> Self {
        Self {
            fonts: None,
            tried: false,
            img: RgbaImage::new(W as u32, H as u32),
            model: None,
            shown: None,
            hover: None,
            press: None,
            down: false,
            drag: None,
        }
    }

    /// Шрифты загружены (с первого показа); нет — панели нет.
    pub fn ready(&mut self) -> bool {
        if !self.tried {
            self.tried = true;
            self.fonts = Some(Fonts::load());
        }
        self.fonts.is_some()
    }

    /// Новое содержимое; `true` — картинку надо обновить.
    pub fn update(&mut self, m: &Model) -> bool {
        self.model = Some(m.clone());
        let key = (m.clone(), self.hover, self.drag.map(|x| x.round() as i32));
        if self.shown.as_ref() == Some(&key) {
            return false;
        }
        self.shown = Some(key);
        self.render();
        true
    }

    pub fn image(&self) -> Rgba {
        Rgba {
            w: self.img.width(),
            h: self.img.height(),
            px: self.img.as_raw().clone(),
        }
    }

    /// Скорость, которую показывает ручка: при протаскивании — под мышью.
    fn speed_shown(&self, m: &Model) -> DaySpeed {
        self.drag.map_or(m.speed, speed_at)
    }

    fn part_at(&self, x: i32, y: i32) -> Option<Part> {
        let (cx, cy, r) = BTN;
        if (x - cx).pow(2) + (y - cy).pow(2) <= (r + 2).pow(2) {
            return Some(Part::Pause);
        }
        let owner = self.model.as_ref().is_some_and(|m| m.owner);
        (owner && (2..W - 2).contains(&x) && (TRACK_Y - 9..H - 2).contains(&y))
            .then_some(Part::Slider)
    }

    /// Мышь над панелью (местные координаты): `true` — над ней.
    pub fn hover(&mut self, x: i32, y: i32) -> bool {
        let inside = (0..W).contains(&x) && (0..H).contains(&y);
        self.hover = if inside { self.part_at(x, y) } else { None };
        if self.press == Some(Part::Slider) {
            self.drag = Some((x as f32).clamp(X0, XMAX));
        }
        inside
    }

    /// Нажатие: `true` — съедено панелью (и мимо кнопок — чтобы не ушёл приказ в космос под ней).
    pub fn mouse_down(&mut self, x: i32, y: i32) -> bool {
        if !((0..W).contains(&x) && (0..H).contains(&y)) {
            return false;
        }
        self.down = true;
        self.press = self.part_at(x, y);
        if self.press == Some(Part::Slider) {
            self.drag = Some((x as f32).clamp(X0, XMAX));
        }
        true
    }

    /// Панель скрылась или окно потеряло фокус. Отпускания в этом окне может не быть.
    pub fn cancel(&mut self) {
        self.hover = None;
        self.press = None;
        self.down = false;
        self.drag = None;
    }

    /// Отпускание: съедено ли и что сделать.
    pub fn mouse_up(&mut self, x: i32, y: i32) -> (bool, Option<Act>) {
        let press = self.press.take();
        let drag = self.drag.take();
        let down = std::mem::take(&mut self.down);
        let Some(m) = self.model.clone() else {
            return (down, None);
        };
        let act = match press {
            Some(Part::Pause) if self.part_at(x, y) == Some(Part::Pause) => {
                Some(Act::Pause(m.paused.is_none()))
            }
            Some(Part::Slider) => drag.map(speed_at).filter(|s| *s != m.speed).map(Act::Speed),
            _ => None,
        };
        (down, act)
    }

    fn render(&mut self) {
        let Some(m) = self.model.clone() else { return };
        let mut im = RgbaImage::new(W as u32, H as u32);
        // Подложка и рамка в цветах радара.
        round_rect(
            &mut im,
            0.5,
            0.5,
            W as f32 - 1.0,
            H as f32 - 1.0,
            6.0,
            [8, 20, 32],
            0.78,
        );
        round_border(
            &mut im,
            0.5,
            0.5,
            W as f32 - 1.0,
            H as f32 - 1.0,
            6.0,
            CYAN,
            0.85,
        );
        // Кнопка: идёт — «пауза» (две полосы), стоит — «пуск» (треугольник).
        let (cx, cy, r) = BTN;
        let lit = self.hover == Some(Part::Pause);
        disc(
            &mut im,
            cx as f32,
            cy as f32,
            r as f32,
            [16, 48, 70],
            if lit { 1.0 } else { 0.85 },
        );
        ring(&mut im, cx as f32, cy as f32, r as f32, CYAN, 1.0);
        let ic = if lit { [255, 255, 255] } else { WHITE };
        if m.paused.is_some() {
            triangle(
                &mut im,
                (cx as f32 - 3.5, cy as f32 - 6.0),
                (cx as f32 + 6.0, cy as f32),
                (cx as f32 - 3.5, cy as f32 + 6.0),
                ic,
            );
        } else {
            fill(&mut im, cx - 5, cy - 5, 3, 11, ic);
            fill(&mut im, cx + 2, cy - 5, 3, 11, ic);
        }
        let speed = self.speed_shown(&m);
        let fonts = self.fonts.take();
        if let Some(f) = &fonts {
            text(
                &mut im,
                f,
                true,
                12.0,
                33,
                4,
                &period_text(speed),
                WHITE,
                W - 37,
            );
            let (s, c) = match &m.paused {
                Some(who) => (pause_text(who), YELLOW),
                None => ("Ход идёт".to_string(), GREEN),
            };
            text(&mut im, f, false, 11.0, 33, 18, &s, c, W - 37);
            // Подписи делений и «Макс».
            let lab = if m.owner { WHITE } else { GREY };
            for (ms, s) in LABELS
                .iter()
                .map(|&(ms, s)| (DaySpeed { ms, max: false }, s))
                .chain([(
                    DaySpeed {
                        max: true,
                        ..DaySpeed::default()
                    },
                    "Макс",
                )])
            {
                let w = text_w(f, 10.0, s);
                let x = (x_of(ms).round() as i32 - w / 2).clamp(3, W - 3 - w);
                text(&mut im, f, false, 10.0, x, TRACK_Y + 7, s, lab, 0);
            }
        }
        self.fonts = fonts;
        // Шкала: полоса до «1 с», разрыв, защёлка «Макс»; деления; ручка.
        let track = if m.owner { CYAN } else { GREY };
        fill_a(
            &mut im,
            X0 as i32,
            TRACK_Y - 1,
            (X1 - X0) as i32 + 1,
            2,
            track,
            0.9,
        );
        fill_a(&mut im, XMAX as i32 - 4, TRACK_Y - 1, 9, 2, track, 0.9);
        for ms in MARKS {
            let x = x_of(DaySpeed { ms, max: false }).round() as i32;
            fill_a(&mut im, x, TRACK_Y - 4, 1, 8, track, 0.9);
        }
        fill_a(&mut im, XMAX as i32, TRACK_Y - 4, 1, 8, track, 0.9);
        let kx = x_of(speed);
        let (knob, edge) = if m.owner {
            (
                if self.drag.is_some() || self.hover == Some(Part::Slider) {
                    [255, 255, 255]
                } else {
                    WHITE
                },
                CYAN,
            )
        } else {
            (GREY, [90, 100, 110])
        };
        diamond(&mut im, kx, TRACK_Y as f32, 6.0, edge);
        diamond(&mut im, kx, TRACK_Y as f32, 4.5, knob);
        self.img = im;
    }
}

/// Наложение «поверх» с прямой альфой.
pub(super) fn over(im: &mut RgbaImage, x: i32, y: i32, c: [u8; 3], a: f32) {
    if x < 0 || y < 0 || x >= im.width() as i32 || y >= im.height() as i32 || a <= 0.0 {
        return;
    }
    let p = im.get_pixel_mut(x as u32, y as u32);
    let da = f32::from(p[3]) / 255.0;
    let oa = a + da * (1.0 - a);
    for k in 0..3 {
        p[k] = ((f32::from(c[k]) * a + f32::from(p[k]) * da * (1.0 - a)) / oa).round() as u8;
    }
    p[3] = (oa * 255.0).round() as u8;
}

fn fill(im: &mut RgbaImage, x: i32, y: i32, w: i32, h: i32, c: [u8; 3]) {
    fill_a(im, x, y, w, h, c, 1.0);
}

fn fill_a(im: &mut RgbaImage, x: i32, y: i32, w: i32, h: i32, c: [u8; 3], a: f32) {
    for yy in y..y + h {
        for xx in x..x + w {
            over(im, xx, yy, c, a);
        }
    }
}

/// Покрытие точки фигурой по расстоянию со знаком (отрицательное — внутри), сглаживание в одну точку.
pub(super) fn cover(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}

/// Расстояние со знаком до скруглённого прямоугольника.
pub(super) fn rr_dist(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let qx = (px - cx).abs() - (w / 2.0 - r);
    let qy = (py - cy).abs() - (h / 2.0 - r);
    (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - r
}

#[allow(clippy::too_many_arguments)]
fn round_rect(im: &mut RgbaImage, x: f32, y: f32, w: f32, h: f32, r: f32, c: [u8; 3], a: f32) {
    for py in 0..im.height() as i32 {
        for px in 0..im.width() as i32 {
            let d = rr_dist(px as f32 + 0.5, py as f32 + 0.5, x, y, w, h, r);
            over(im, px, py, c, a * cover(d));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn round_border(im: &mut RgbaImage, x: f32, y: f32, w: f32, h: f32, r: f32, c: [u8; 3], a: f32) {
    for py in 0..im.height() as i32 {
        for px in 0..im.width() as i32 {
            let d = rr_dist(px as f32 + 0.5, py as f32 + 0.5, x, y, w, h, r);
            over(im, px, py, c, a * cover(d.abs() - 0.5));
        }
    }
}

fn disc(im: &mut RgbaImage, cx: f32, cy: f32, r: f32, c: [u8; 3], a: f32) {
    let n = r.ceil() as i32 + 1;
    for py in cy as i32 - n..=cy as i32 + n {
        for px in cx as i32 - n..=cx as i32 + n {
            let d = (px as f32 + 0.5 - cx).hypot(py as f32 + 0.5 - cy) - r;
            over(im, px, py, c, a * cover(d));
        }
    }
}

fn ring(im: &mut RgbaImage, cx: f32, cy: f32, r: f32, c: [u8; 3], a: f32) {
    let n = r.ceil() as i32 + 2;
    for py in cy as i32 - n..=cy as i32 + n {
        for px in cx as i32 - n..=cx as i32 + n {
            let d = (px as f32 + 0.5 - cx).hypot(py as f32 + 0.5 - cy) - r;
            over(im, px, py, c, a * cover(d.abs() - 0.6));
        }
    }
}

/// Ромб ручки с полудиагональю `r`.
fn diamond(im: &mut RgbaImage, cx: f32, cy: f32, r: f32, c: [u8; 3]) {
    let n = r.ceil() as i32 + 1;
    for py in cy as i32 - n..=cy as i32 + n {
        for px in cx as i32 - n..=cx as i32 + n {
            let d = ((px as f32 + 0.5 - cx).abs() + (py as f32 + 0.5 - cy).abs() - r)
                / std::f32::consts::SQRT_2;
            over(im, px, py, c, cover(d));
        }
    }
}

/// Закрашенный треугольник (обход по часовой стрелке в координатах экрана).
pub(super) fn triangle(
    im: &mut RgbaImage,
    a: (f32, f32),
    b: (f32, f32),
    c: (f32, f32),
    col: [u8; 3],
) {
    let edge = |p: (f32, f32), q: (f32, f32), x: f32, y: f32| {
        let (ex, ey) = (q.0 - p.0, q.1 - p.1);
        ((x - p.0) * ey - (y - p.1) * ex) / ex.hypot(ey)
    };
    let (x0, x1) = (
        a.0.min(b.0).min(c.0) as i32 - 1,
        a.0.max(b.0).max(c.0) as i32 + 1,
    );
    let (y0, y1) = (
        a.1.min(b.1).min(c.1) as i32 - 1,
        a.1.max(b.1).max(c.1) as i32 + 1,
    );
    for py in y0..=y1 {
        for px in x0..=x1 {
            let (x, y) = (px as f32 + 0.5, py as f32 + 0.5);
            let d = edge(a, b, x, y).max(edge(b, c, x, y)).max(edge(c, a, x, y));
            over(im, px, py, col, cover(d));
        }
    }
}

fn text_w(f: &Fonts, px: f32, s: &str) -> i32 {
    s.chars()
        .map(|c| f.reg.metrics(c, px).advance_width)
        .sum::<f32>()
        .ceil() as i32
}

/// Строка с тенью (+1, +1); `maxw > 0` — не шире, хвост обрезается «…».
#[allow(clippy::too_many_arguments)]
pub(super) fn text(
    im: &mut RgbaImage,
    f: &Fonts,
    bold: bool,
    px: f32,
    x: i32,
    y: i32,
    s: &str,
    col: [u8; 3],
    maxw: i32,
) {
    let font = if bold { &f.bold } else { &f.reg };
    let width = |s: &str| {
        s.chars()
            .map(|c| font.metrics(c, px).advance_width)
            .sum::<f32>()
    };
    let mut s = s.to_string();
    if maxw > 0 && width(&s) > maxw as f32 {
        let mut cs: Vec<char> = s.chars().collect();
        while cs.len() > 1 && width(&(cs.iter().collect::<String>() + "…")) > maxw as f32 {
            cs.pop();
        }
        s = cs.iter().collect::<String>() + "…";
    }
    let ascent = font
        .horizontal_line_metrics(px)
        .map_or(px * 0.8, |m| m.ascent);
    let glyphs: Vec<_> = s.chars().map(|c| font.rasterize(c, px)).collect();
    for (dx, c, k) in [(1, [0, 0, 0], 0.86), (0, col, 1.0)] {
        let mut gx = x as f32;
        for (m, bmp) in &glyphs {
            let ox = (gx + m.xmin as f32).round() as i32 + dx;
            let oy = (y as f32 + ascent - m.height as f32 - m.ymin as f32).round() as i32 + dx;
            for yy in 0..m.height {
                for xx in 0..m.width {
                    let a = f32::from(bmp[yy * m.width + xx]) / 255.0;
                    over(im, ox + xx as i32, oy + yy as i32, c, a * k);
                }
            }
            gx += m.advance_width;
        }
    }
}
