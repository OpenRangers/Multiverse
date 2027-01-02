use image::{GrayImage, Luma, RgbaImage, imageops};
use mv_media::Rgba;
use std::collections::HashMap;
use std::time::Instant;

/// Ширина виджета и раскладка (`coop_overlay.c`, `BW` и `B_*`).
pub const BW: i32 = 300;
/// Сдвиг задвинутого табло: за краем экрана вся рамка, виден один язычок.
const HIDE: i32 = BW;
const TAB_Y: i32 = 7;
const P: i32 = 8;
const COL: i32 = 16;
const CARD_H: i32 = 56;
const GAP: i32 = 6;
const HEAD_H: i32 = 34;
const FL: i32 = 11;
const FT: i32 = 11;
const FR: i32 = 4;
const FB: i32 = 6;
const FR_T: i32 = 12;
const FR_B: i32 = 7;
const LINE_H: i32 = 19;
const TAIL_DY: i32 = 6;
const SLIDE_MS: f32 = 180.0;
pub const MAX_CARDS: usize = 4;
const MAX_FOOT: usize = 32;
/// Части (`mkmenu.py`): карточка, портрет, полоса, язычок.
const CARD: (u32, u32) = (269, 56);
const SHIP: u32 = 44;
const BAR_W: u32 = 18;
const TAB: (u32, u32) = (24, 48);
/// Кнопки предложения войти: высота, зазор.
const BTN_H: i32 = 22;
const BTN_GAP: i32 = 8;
const C_BTN: u32 = 0x0C3C50;
const C_BTN_EDGE: u32 = 0x3CAAC8;

pub const C_TXT: u32 = 0xE2F0FA;
const C_DIV1: u32 = 0x2878A0;
const C_DIV2: u32 = 0x1E5A78;
pub const GREY: u32 = 0xA0A8B4;
pub const GREEN: u32 = 0x74E07E;
pub const YELLOW: u32 = 0xF4D35E;
/// Цвет строки карточки: готов — зелёный, не готов — янтарный.
pub const CARD_READY: u32 = 0x6EE06E;
pub const CARD_WAIT: u32 = 0xFFBE46;

/// Карточка игрока.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub player: mv_proto::PlayerId,
    pub name: String,
    /// «пл. Узуни (Альтаир)», «в полёте (Солнце)», «вне игры».
    pub state: String,
    pub rgb: u32,
    pub ready: bool,
    /// Раса пилота 0…4 — портрет, если корпус незнакомый.
    pub race: i32,
    /// Ключ портрета корабля (`Bm.ShipP.2PeopleR`).
    pub portrait: Option<String>,
}

/// Содержимое виджета.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    /// «Ход 704».
    pub head: String,
    pub status: String,
    pub status_rgb: u32,
    pub cards: Vec<Card>,
    pub lines: Vec<(String, u32)>,
    /// Предложение войти в активность: текст строки над кнопками.
    /// Номер предложения и его строка: ответ уходит на показанное, даже если уже пришло следующее.
    pub offer: Option<(u32, String)>,
}

type Img = RgbaImage;

/// Части виджета из картинок игры.
pub struct Parts {
    frame: Img,
    tail: Img,
    card: Img,
    lamp: [Img; 2],
    /// Язычок: стрелка влево, вправо, они же под мышью.
    cap: [Img; 4],
    dot: Img,
    race: Vec<Option<Img>>,
    ships: HashMap<String, Option<Img>>,
}

const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];

fn to_img(r: &Rgba) -> Img {
    RgbaImage::from_raw(r.w, r.h, r.px.clone()).unwrap_or_else(|| RgbaImage::new(1, 1))
}

fn from_img(i: &Img) -> Rgba {
    Rgba {
        w: i.width(),
        h: i.height(),
        px: i.as_raw().clone(),
    }
}

/// Обрезать по точкам с альфой (`getbbox` PIL у RGBA).
fn crop_bbox(im: &Img) -> Img {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in im.enumerate_pixels() {
        if p[3] > 0 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
    }
    if x0 >= x1 || y0 >= y1 {
        return im.clone();
    }
    imageops::crop_imm(im, x0, y0, x1 - x0, y1 - y0).to_image()
}

fn crop(im: &Img, x0: u32, y0: u32, x1: u32, y1: u32) -> Img {
    let x1 = x1.min(im.width());
    let y1 = y1.min(im.height());
    let (x0, y0) = (x0.min(x1), y0.min(y1));
    imageops::crop_imm(im, x0, y0, (x1 - x0).max(1), (y1 - y0).max(1)).to_image()
}

/// Девять частей: углы как есть, края и середина растянуты (бикубически) — `_nine`.
fn nine(src: &Img, l: u32, t: u32, r: u32, b: u32, w: u32, h: u32) -> Img {
    let (sw, sh) = src.dimensions();
    let mut out = RgbaImage::new(w, h);
    let xs = [
        (0, l, 0, l),
        (l, sw - r, l, w - l - r),
        (sw - r, sw, w - r, r),
    ];
    let ys = [
        (0, t, 0, t),
        (t, sh - b, t, h - t - b),
        (sh - b, sh, h - b, b),
    ];
    for &(x0, x1, dx, dw) in &xs {
        for &(y0, y1, dy, dh) in &ys {
            if x1 > x0 && y1 > y0 && dw > 0 && dh > 0 {
                let piece = imageops::crop_imm(src, x0, y0, x1 - x0, y1 - y0).to_image();
                let piece = imageops::resize(&piece, dw, dh, imageops::FilterType::CatmullRom);
                imageops::overlay(&mut out, &piece, i64::from(dx), i64::from(dy));
            }
        }
    }
    out
}

fn rgb_to_hsv(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let v = mx;
    if mn == mx {
        return (0.0, 0.0, v);
    }
    let s = (mx - mn) / mx;
    let rc = (mx - r) / (mx - mn);
    let gc = (mx - g) / (mx - mn);
    let bc = (mx - b) / (mx - mn);
    let h = if r == mx {
        bc - gc
    } else if g == mx {
        2.0 + rc - bc
    } else {
        4.0 + gc - rc
    };
    ((h / 6.0).rem_euclid(1.0), s, v)
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    if s == 0.0 {
        return (v, v, v);
    }
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match (i as i64).rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

/// Сдвиг тона кнопки готовности хода (`mkmenu.py`, `TURN_HUE`): бирюза → зелень.
const TURN_HUE: f64 = -65.0 / 360.0;

fn green(im: &Img) -> Img {
    let mut out = im.clone();
    for p in out.pixels_mut() {
        if p[3] > 0 {
            let (h, s, v) = rgb_to_hsv(
                f64::from(p[0]) / 255.0,
                f64::from(p[1]) / 255.0,
                f64::from(p[2]) / 255.0,
            );
            let (r, g, b) = hsv_to_rgb((h + TURN_HUE).rem_euclid(1.0), s, v);
            *p = image::Rgba([
                (r * 255.0 + 0.5) as u8,
                (g * 255.0 + 0.5) as u8,
                (b * 255.0 + 0.5) as u8,
                p[3],
            ]);
        }
    }
    out
}

/// Цвет лампы игры: среднее ярких точек, насыщеннее (`_lamp_rgb`).
fn lamp_rgb(src: &Img) -> (u8, u8, u8) {
    let mut sum = [0u64; 3];
    let mut n = 0u64;
    for p in src.pixels() {
        if p[3] > 200 && u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]) > 300 {
            for k in 0..3 {
                sum[k] += u64::from(p[k]);
            }
            n += 1;
        }
    }
    let rgb = sum
        .iter()
        .map(|v| v.checked_div(n))
        .collect::<Option<Vec<_>>>()
        .unwrap_or_else(|| vec![90, 180, 235]);
    let (h, s, v) = rgb_to_hsv(
        rgb[0] as f64 / 255.0,
        rgb[1] as f64 / 255.0,
        rgb[2] as f64 / 255.0,
    );
    let (r, g, b) = hsv_to_rgb(h, (s * 1.6 + 0.1).min(1.0), v * 0.92);
    (
        (r * 255.0 + 0.5) as u8,
        (g * 255.0 + 0.5) as u8,
        (b * 255.0 + 0.5) as u8,
    )
}

/// Портрет корабля, вписанный в квадрат 44 с сохранением пропорций (`_board_ship`).
fn ship_icon(src: &Img) -> Img {
    let im = crop_bbox(src);
    let k = f64::from(SHIP) / f64::from(im.width().max(im.height()).max(1));
    let w = ((f64::from(im.width()) * k).round() as u32).max(1);
    let h = ((f64::from(im.height()) * k).round() as u32).max(1);
    let im = imageops::resize(&im, w, h, imageops::FilterType::Lanczos3);
    let mut out = RgbaImage::new(SHIP, SHIP);
    imageops::overlay(
        &mut out,
        &im,
        i64::from((SHIP - w) / 2),
        i64::from((SHIP - h) / 2),
    );
    out
}

/// Полоса готовности по форме правого края карточки внутри обводки (`_board_bar`): граница дробная, покрытие точки —
/// доля её площади до границы; заливка — градиент цвета лампы сверху вниз, блик у верхнего края.
fn bar(card: &Img, rgb: (u8, u8, u8)) -> Img {
    let (w_card, h) = card.dimensions();
    let w = BAR_W.min(w_card);
    let x0 = w_card - w;
    let t = 45.0f64;
    let lum = |x: u32, y: u32| {
        let p = card.get_pixel(x, y);
        (f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])) / 3.0 * f64::from(p[3]) / 255.0
    };
    let cross = |a: f64, b: f64| if b != a { (t - a) / (b - a) } else { 0.0 };
    let Some(mut top) = (0..h).find(|&y| lum(x0, y) >= t) else {
        return RgbaImage::new(w, h);
    };
    while top + 1 < h && lum(x0, top + 1) >= t {
        top += 1;
    }
    let Some(mut bot) = (0..h).rev().find(|&y| lum(x0, y) >= t) else {
        return RgbaImage::new(w, h);
    };
    while bot > top + 1 && lum(x0, bot - 1) >= t {
        bot -= 1;
    }
    let mut right = HashMap::new();
    for y in top + 1..bot {
        let mut xb = f64::from(w_card);
        for x in x0..w_card {
            let v = lum(x, y);
            if v >= t {
                xb = if x > x0 {
                    f64::from(x) - 1.0 + cross(lum(x - 1, y), v) + 0.5
                } else {
                    f64::from(x)
                };
                break;
            }
        }
        right.insert(y, xb);
    }
    let (mut upper, mut lower) = (HashMap::new(), HashMap::new());
    for x in x0..w_card {
        let mut yt = f64::from(top) + 0.5;
        for y in top + 1..bot {
            if lum(x, y) < t {
                yt = if lum(x, y - 1) >= t {
                    f64::from(y) - 1.0 + (1.0 - cross(lum(x, y), lum(x, y - 1))) + 0.5
                } else {
                    f64::from(y)
                };
                break;
            }
        }
        upper.insert(x, yt);
        let mut yb = f64::from(bot) + 0.5;
        for y in (top + 1..bot).rev() {
            if lum(x, y) < t {
                yb = if lum(x, y + 1) >= t {
                    f64::from(y) + 1.0 + cross(lum(x, y), lum(x, y + 1)) - 0.5
                } else {
                    f64::from(y) + 1.0
                };
                break;
            }
        }
        lower.insert(x, yb);
    }
    let c = [f64::from(rgb.0), f64::from(rgb.1), f64::from(rgb.2)];
    let hi = c.map(|v| (v * 1.3).min(255.0).trunc());
    let lo = c.map(|v| (v * 0.42).trunc());
    let mut out = RgbaImage::new(w, h);
    for y in top + 1..bot {
        let fy = f64::from(y - top) / f64::from((bot - top).max(1));
        let base: [f64; 3] = std::array::from_fn(|k| (hi[k] + (lo[k] - hi[k]) * fy).trunc());
        for x in x0..w_card {
            let mut cov = (right[&y] - f64::from(x)).clamp(0.0, 1.0);
            cov = cov
                .min((f64::from(y) + 1.0 - upper[&x]).clamp(0.0, 1.0))
                .min((lower[&x] - f64::from(y)).clamp(0.0, 1.0));
            if x == x0 {
                cov *= 0.55;
            }
            if cov <= 0.0 {
                continue;
            }
            let mut k = 1.0 - 0.18 * f64::from(x - x0) / f64::from(w);
            if y - top <= 4 {
                k += 0.35 * f64::from(5 - (y - top)) / 5.0;
            }
            let col = base.map(|v| (v * k).trunc().clamp(0.0, 255.0) as u8);
            out.put_pixel(
                x - x0,
                y,
                image::Rgba([col[0], col[1], col[2], (255.0 * cov + 0.5) as u8]),
            );
        }
    }
    out
}

/// Маска на сетке `w × h`.
struct Mask {
    w: i32,
    h: i32,
    v: Vec<bool>,
}

impl Mask {
    fn new(w: i32, h: i32, f: impl Fn(i32, i32) -> bool) -> Self {
        let v = (0..w * h).map(|i| f(i % w, i / w)).collect();
        Self { w, h, v }
    }
    fn at(&self, x: i32, y: i32) -> bool {
        self.v[(y.rem_euclid(self.h) * self.w + x.rem_euclid(self.w)) as usize]
    }
    fn get(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && x < self.w && y < self.h && self.v[(y * self.w + x) as usize]
    }
    /// Сжатие квадратом радиуса `r` (`MinFilter(2r + 1)`).
    fn erode(&self, r: i32) -> Self {
        Self::new(self.w, self.h, |x, y| {
            (-r..=r).all(|dy| (-r..=r).all(|dx| self.get(x + dx, y + dy)))
        })
    }
}

const TAB_OUT: [u8; 3] = [4, 24, 32];
const TAB_HI: [u8; 3] = [70, 205, 228];
const TAB_SHD: [u8; 3] = [0, 70, 90];
const TAB_GRAD: [(f64, [u8; 3]); 3] = [
    (0.0, [16, 168, 196]),
    (0.45, [0, 141, 164]),
    (1.0, [0, 98, 122]),
];
const TAB_GLY: [u8; 3] = [0, 52, 66];
const TAB_GLY_HI: [u8; 3] = [60, 196, 220];
const TAB_GLY_SH: [u8; 3] = [0, 28, 38];
const TAB_LIT: [u8; 3] = [120, 245, 255];
const TAB_GLOW: [u8; 3] = [90, 230, 250];

/// Язычок задвигания снаружи правого края (`_board_tab`): пластина с обводкой, градиентом и фаской, правые углы
/// скруглены; стрелка вдавлена, под мышью — светится. Рисуется вчетверо крупнее и ужимается.
fn tab(left: bool, lit: bool) -> Img {
    const SS: i32 = 4;
    let (w, h) = (TAB.0 as i32, TAB.1 as i32);
    let (ww, hh) = (w * SS, h * SS);
    let rad = (7 * SS) as f64;
    let m = Mask::new(ww, hh, |x, y| {
        let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        let (r0, r1) = (f64::from(ww - 1) - rad, rad);
        if px > r0 + 0.5 && py < r1 {
            (px - r0).hypot(py - r1) <= rad
        } else if px > r0 + 0.5 && py > f64::from(hh - 1) - rad {
            (px - r0).hypot(py - (f64::from(hh - 1) - rad)) <= rad
        } else {
            true
        }
    });
    let inner = m.erode(SS);
    let inner2 = inner.erode(SS);
    let ring = Mask::new(ww, hh, |x, y| inner.get(x, y) && !inner2.get(x, y));
    let mut out = RgbaImage::new(ww as u32, hh as u32);
    let set = |o: &mut Img, x: i32, y: i32, c: [u8; 3], a: u8| {
        o.put_pixel(x as u32, y as u32, image::Rgba([c[0], c[1], c[2], a]));
    };
    for y in 0..hh {
        let f = f64::from(y) / f64::from(hh - 1);
        let i = (0..TAB_GRAD.len() - 1)
            .find(|&i| TAB_GRAD[i].0 <= f && f <= TAB_GRAD[i + 1].0)
            .unwrap_or(0);
        let ((a, ca), (b, cb)) = (TAB_GRAD[i], TAB_GRAD[i + 1]);
        let t = (f - a) / (b - a);
        let body: [u8; 3] = std::array::from_fn(|k| {
            (f64::from(ca[k]) + (f64::from(cb[k]) - f64::from(ca[k])) * t) as u8
        });
        for x in 0..ww {
            if inner.get(x, y) {
                set(&mut out, x, y, body, 255);
            } else {
                set(&mut out, x, y, TAB_OUT, if m.get(x, y) { 255 } else { 0 });
            }
            let up = inner.get(x, y) && !inner.at(x - SS, y - SS);
            let dn = inner.get(x, y) && !inner.at(x + SS, y + SS);
            if ring.get(x, y) && up {
                set(&mut out, x, y, TAB_HI, 255);
            }
            if ring.get(x, y) && dn {
                set(&mut out, x, y, TAB_SHD, 255);
            }
        }
    }
    // Стрелка — треугольник по центру.
    let (cx, cy) = (
        (f64::from(w) / 2.0 - 0.5) * f64::from(SS),
        f64::from(h) / 2.0 * f64::from(SS),
    );
    let (gw, gh) = (f64::from(10 * SS), f64::from(16 * SS));
    let pts = if left {
        [
            (cx + gw / 2.0, cy - gh / 2.0),
            (cx - gw / 2.0, cy),
            (cx + gw / 2.0, cy + gh / 2.0),
        ]
    } else {
        [
            (cx - gw / 2.0, cy - gh / 2.0),
            (cx + gw / 2.0, cy),
            (cx - gw / 2.0, cy + gh / 2.0),
        ]
    };
    let inside = |x: f64, y: f64| {
        let s = |(ax, ay): (f64, f64), (bx, by): (f64, f64)| {
            (bx - ax) * (y - ay) - (by - ay) * (x - ax)
        };
        let (d1, d2, d3) = (s(pts[0], pts[1]), s(pts[1], pts[2]), s(pts[2], pts[0]));
        !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
    };
    let g = Mask::new(ww, hh, |x, y| {
        inside(f64::from(x) + 0.5, f64::from(y) + 0.5)
    });
    if lit {
        let gi = GrayImage::from_fn(ww as u32, hh as u32, |x, y| {
            Luma([if g.get(x as i32, y as i32) { 255 } else { 0 }])
        });
        let glow = imageops::blur(&gi, 2.2 * SS as f32);
        for y in 0..hh {
            for x in 0..ww {
                let a = if inner.get(x, y) {
                    f64::from(glow.get_pixel(x as u32, y as u32)[0]) * 0.7 / 255.0
                } else {
                    0.0
                };
                if a > 0.0 {
                    let p = *out.get_pixel(x as u32, y as u32);
                    let mix: [u8; 3] = std::array::from_fn(|k| {
                        (f64::from(TAB_GLOW[k]) * a + f64::from(p[k]) * (1.0 - a)) as u8
                    });
                    let al = (255.0 * a + f64::from(p[3]) * (1.0 - a)) as u8;
                    set(&mut out, x, y, mix, al);
                }
                if g.get(x, y) {
                    set(&mut out, x, y, TAB_LIT, 255);
                }
            }
        }
    } else {
        for y in 0..hh {
            for x in 0..ww {
                let back = g.get(x - SS, y - SS);
                if back && !g.get(x, y) {
                    set(&mut out, x, y, TAB_GLY_HI, 255);
                }
                if g.get(x, y) {
                    set(&mut out, x, y, if back { TAB_GLY } else { TAB_GLY_SH }, 255);
                }
            }
        }
    }
    imageops::resize(&out, TAB.0, TAB.1, imageops::FilterType::Lanczos3)
}

/// Точка состояния 8×8 (белая, со сглаженным краем).
fn dot() -> Img {
    const D: u32 = 8;
    const SS: u32 = 8;
    RgbaImage::from_fn(D, D, |x, y| {
        let mut n = 0u32;
        for j in 0..SS {
            for i in 0..SS {
                let px = f64::from(x * SS + i) + 0.5 - f64::from(D * SS) / 2.0;
                let py = f64::from(y * SS + j) + 0.5 - f64::from(D * SS) / 2.0;
                if px.hypot(py) <= f64::from(D * SS) / 2.0 {
                    n += 1;
                }
            }
        }
        image::Rgba([255, 255, 255, (n * 255 / (SS * SS)) as u8])
    })
}

impl Parts {
    /// Части из картинок игры (`get` — картинка по ключу); нет рамки или плашки — виджета нет.
    pub fn build(get: &dyn Fn(&str) -> Option<Rgba>) -> Option<Self> {
        let rf = crop_bbox(&to_img(&get("Bm.PanelSpace2.2RadarF")?));
        let pp = crop_bbox(&to_img(&get("Bm.PanelSpace2.2PartnerPanel")?));
        if rf.width() < 164 || rf.height() < 166 || pp.width() < 140 || pp.height() < 38 {
            return None;
        }
        let frame = imageops::flip_horizontal(&crop(&rf, 0, 0, 164, 166));
        let tail = imageops::flip_horizontal(&crop(&rf, 140, 160, 164, 204));
        let card = nine(&crop(&pp, 0, 0, 140, 38), 14, 12, 18, 12, CARD.0, CARD.1);
        let blue = get("Bm.FormMessageBox.2LightBlue")
            .map(|i| lamp_rgb(&crop_bbox(&to_img(&i))))
            .unwrap_or((90, 180, 235));
        let bar0 = bar(&card, blue);
        let race = RACES
            .iter()
            .map(|r| get(&format!("Bm.ShipP.2{r}R")).map(|i| ship_icon(&to_img(&i))))
            .collect();
        Some(Self {
            frame: nine(&frame, 13, 12, 6, 7, BW as u32, frame.height()),
            tail,
            card,
            lamp: [bar0.clone(), green(&bar0)],
            cap: [
                tab(true, false),
                tab(false, false),
                tab(true, true),
                tab(false, true),
            ],
            dot: dot(),
            race,
            ships: HashMap::new(),
        })
    }

    fn ship(&mut self, key: &str, get: &dyn Fn(&str) -> Option<Rgba>) -> Option<&Img> {
        self.ships
            .entry(key.to_string())
            .or_insert_with(|| get(key).map(|i| ship_icon(&to_img(&i))))
            .as_ref()
    }
}

/// Шрифты: обычный и полужирный.
struct Fonts {
    reg: fontdue::Font,
    bold: fontdue::Font,
}

impl Fonts {
    fn load() -> Self {
        Self {
            reg: crate::text::regular(),
            bold: crate::text::bold(),
        }
    }
}

/// Шрифты строк: шапка 17 полужирный, имя 15 полужирный, строки 13, состояние 12 (`t_font`).
const FONT: [(f32, bool); 4] = [(17.0, true), (15.0, true), (13.0, false), (12.0, false)];

/// Предумноженное наложение не нужно: картинка — прямая альфа, «поверх».
fn over(im: &mut Img, x: i32, y: i32, c: [u8; 3], a: f32) {
    if x < 0 || y < 0 || x >= im.width() as i32 || y >= im.height() as i32 || a <= 0.0 {
        return;
    }
    let p = im.get_pixel_mut(x as u32, y as u32);
    let da = f32::from(p[3]) / 255.0;
    let oa = a + da * (1.0 - a);
    if oa <= 0.0 {
        return;
    }
    for k in 0..3 {
        p[k] = ((f32::from(c[k]) * a + f32::from(p[k]) * da * (1.0 - a)) / oa).round() as u8;
    }
    p[3] = (oa * 255.0).round() as u8;
}

fn blit(dst: &mut Img, src: &Img, x: i32, y: i32) {
    for (sx, sy, p) in src.enumerate_pixels() {
        if p[3] > 0 {
            over(
                dst,
                x + sx as i32,
                y + sy as i32,
                [p[0], p[1], p[2]],
                f32::from(p[3]) / 255.0,
            );
        }
    }
}

fn rgb3(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

/// Что щёлкнуто.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Toggle,
    /// Карточка игрока с этим номером.
    Card(mv_proto::PlayerId),
    /// Кнопка предложения войти: номер предложения; `true` — «Присоединиться».
    Offer(u32, bool),
}

/// Виджет: части, картинка и состояние задвигания.
pub struct Board {
    parts: Option<Parts>,
    fonts: Option<Fonts>,
    tried: bool,
    built: Option<(Model, bool, bool)>,
    img: Img,
    /// Высота рамки и картинки, ширина картинки (до правого края язычка).
    img_h: i32,
    view_h: i32,
    img_w: i32,
    tab: (i32, i32, i32, i32),
    cards: (i32, i32, Vec<i32>),
    /// Задвинуто: виден один язычок.
    pub coll: bool,
    /// Было ли задвинуто до текстового квеста.
    before_quest: Option<bool>,
    off: i32,
    off_from: i32,
    slide_at: Option<Instant>,
    hov: bool,
    down_tab: bool,
    down_card: Option<mv_proto::PlayerId>,
    shown: bool,
    /// Строка отклика на щелчок по карточке и время показа.
    pub flash: Option<(String, Instant)>,
    /// Кнопки предложения войти: «Присоединиться» и «Отказаться» (x, y, ширина); нажатая.
    btns: Option<[(i32, i32, i32); 2]>,
    down_btn: Option<bool>,
    /// Предложение, которое было на картинке при нажатии кнопки.
    down_offer: Option<u32>,
}

impl Default for Board {
    fn default() -> Self {
        Self::new()
    }
}

impl Board {
    pub fn new() -> Self {
        Self {
            parts: None,
            fonts: None,
            tried: false,
            built: None,
            img: RgbaImage::new(1, 1),
            img_h: 0,
            view_h: 720,
            img_w: BW,
            tab: (0, 0, 0, 0),
            cards: (0, 0, Vec::new()),
            coll: false,
            before_quest: None,
            off: 0,
            off_from: 0,
            slide_at: None,
            hov: false,
            down_tab: false,
            down_card: None,
            shown: false,
            flash: None,
            btns: None,
            down_btn: None,
            down_offer: None,
        }
    }

    /// Части и шрифты — один раз; `false` — виджета нет (табло строками).
    pub fn ready(&mut self, get: &dyn Fn(&str) -> Option<Rgba>) -> bool {
        if !self.tried {
            self.tried = true;
            self.parts = Parts::build(get);
            self.fonts = Some(Fonts::load());
        }
        self.parts.is_some() && self.fonts.is_some()
    }

    fn text_w(&self, k: usize, s: &str) -> i32 {
        let Some(f) = &self.fonts else { return 0 };
        let (px, b) = FONT[k];
        let font = if b { &f.bold } else { &f.reg };
        s.chars()
            .map(|c| font.metrics(c, px).advance_width)
            .sum::<f32>()
            .ceil() as i32
    }

    /// Строка в картинку: тень (+1, +1) и цвет; `maxw > 0` — не шире, с «…». Возвращает ширину.
    fn text(&mut self, x: i32, y: i32, k: usize, s: &str, rgb: u32, maxw: i32) -> i32 {
        if s.is_empty() || self.fonts.is_none() {
            return 0;
        }
        let mut s = s.to_string();
        if maxw > 0 && self.text_w(k, &s) > maxw {
            let mut cs: Vec<char> = s.chars().collect();
            loop {
                cs.pop();
                while cs.last() == Some(&' ') {
                    cs.pop();
                }
                let t: String = cs.iter().collect::<String>() + "…";
                if cs.len() <= 1 || self.text_w(k, &t) <= maxw {
                    s = t;
                    break;
                }
            }
        }
        let (px, b) = FONT[k];
        let f = self.fonts.as_ref().unwrap();
        let font = if b { &f.bold } else { &f.reg };
        let ascent = font
            .horizontal_line_metrics(px)
            .map_or(px * 0.8, |m| m.ascent);
        let glyphs: Vec<_> = s.chars().map(|c| font.rasterize(c, px)).collect();
        let col = rgb3(rgb);
        let mut w = 0.0f32;
        for pass in 0..2 {
            let mut gx = x as f32;
            for (m, bmp) in &glyphs {
                let ox = (gx + m.xmin as f32).round() as i32;
                let oy = (y as f32 + ascent - m.height as f32 - m.ymin as f32).round() as i32;
                for yy in 0..m.height {
                    for xx in 0..m.width {
                        let a = f32::from(bmp[yy * m.width + xx]) / 255.0;
                        if a <= 0.0 {
                            continue;
                        }
                        if pass == 0 {
                            over(
                                &mut self.img,
                                ox + xx as i32 + 1,
                                oy + yy as i32 + 1,
                                [0, 0, 0],
                                a * 220.0 / 255.0,
                            );
                        } else {
                            over(&mut self.img, ox + xx as i32, oy + yy as i32, col, a);
                        }
                    }
                }
                gx += m.advance_width;
            }
            w = gx - x as f32;
        }
        w.ceil() as i32
    }

    /// Строки под карточками — с переносом по словам в ширину `maxw`.
    fn wrap(&self, lines: &[(String, u32)], maxw: i32) -> Vec<(String, u32)> {
        let mut out = Vec::new();
        for (s, c) in lines {
            let words: Vec<&str> = s.split(' ').collect();
            let mut cur = String::new();
            for w in words {
                let next = if cur.is_empty() {
                    w.to_string()
                } else {
                    format!("{cur} {w}")
                };
                if !cur.is_empty() && self.text_w(2, &next) > maxw {
                    out.push((std::mem::take(&mut cur), *c));
                    cur = w.to_string();
                } else {
                    cur = next;
                }
            }
            if !cur.is_empty() {
                out.push((cur, *c));
            }
        }
        out
    }

    pub fn set_height(&mut self, height: i32) {
        if height != self.view_h {
            self.view_h = height;
            self.built = None;
        }
    }

    /// У предложения с кнопками приоритет перед длинным списком входящих.
    fn footer(&self, m: &Model, maxw: i32, available: i32) -> Vec<(String, u32)> {
        let limit = ((available.max(0) / LINE_H) as usize).min(MAX_FOOT);
        let mut offer = Vec::new();
        if let Some((_, text)) = &m.offer {
            offer = self.wrap(&[(text.clone(), YELLOW)], maxw);
            offer.truncate(limit);
        }
        let mut foot = self.wrap(&m.lines, maxw);
        let room = limit - offer.len();
        if foot.len() > room {
            let omitted = foot.len() - room + 1;
            foot.truncate(room.saturating_sub(1));
            if room > 0 {
                foot.push((format!("Ещё строк: {omitted}"), GREY));
            }
        }
        foot.extend(offer);
        foot
    }

    /// Собрать картинку, если поменялось содержимое или вид; `true` — картинка новая.
    pub fn update(&mut self, m: &Model, get: &dyn Fn(&str) -> Option<Rgba>) -> bool {
        let key = (m.clone(), self.coll, self.hov);
        if self.built.as_ref() == Some(&key) {
            return false;
        }
        let Some(mut parts) = self.parts.take() else {
            return false;
        };
        for c in &m.cards {
            if let Some(k) = &c.portrait {
                parts.ship(k, get);
            }
        }
        self.render(m, &parts);
        self.parts = Some(parts);
        self.built = Some(key);
        true
    }

    fn render(&mut self, m: &Model, parts: &Parts) {
        let (x0, x1) = (FL + P, BW - FR - P);
        let tx = x0 + COL;
        let cw = x1 - x0;
        let ty = FT + (HEAD_H - 20) / 2;
        let rows = m.cards.len().min(MAX_CARDS) as i32;
        let btn_h = if m.offer.is_some() { BTN_H + 6 } else { 0 };
        let y_div1 = FT + HEAD_H;
        let mut y = y_div1 + P;
        let mut y_cards = 0;
        if rows > 0 {
            y_cards = y;
            y += rows * CARD_H + (rows - 1) * GAP + P;
        }
        let mut y_div2 = None;
        let tail_h = parts.tail.height() as i32;
        let start = if rows > 0 { y } else { y_div1 } + 6;
        let bottom = btn_h + P + FB + (tail_h - TAIL_DY).max(0);
        let foot = self.footer(m, x1 - tx, self.view_h - start - bottom);
        let nf = foot.len() as i32;
        let (y_foot, h) = if nf > 0 || m.offer.is_some() {
            if rows > 0 {
                y_div2 = Some(y);
                y += 6;
            } else {
                y = y_div1 + 6;
            }
            (y, y + nf * LINE_H + btn_h + P + FB)
        } else {
            (y, (if rows > 0 { y } else { y_div1 + P }) + FB)
        };
        self.img_h = (h - TAIL_DY + tail_h).max(h);
        // Задвинутым предложения войти не видно — о нём светится стрелка.
        let lit = self.hov || (self.coll && m.offer.is_some());
        let cap = &parts.cap[match (self.coll, lit) {
            (false, false) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (true, true) => 3,
        }];
        self.tab = (BW - 1, TAB_Y, cap.width() as i32, cap.height() as i32);
        self.img_w = BW - 1 + cap.width() as i32;
        self.img = RgbaImage::new(self.img_w as u32, self.img_h as u32);
        // Стекло: вертикальный градиент внутри рамки.
        let span = (h - FB - FT - 1).max(1);
        for yy in FT..(h - FB).min(self.img_h) {
            let t = ((yy - FT) * 255 / span) as u32;
            let r = (4 * (255 - t)) / 255;
            let g = (14 * (255 - t) + 4 * t) / 255;
            let b = (24 * (255 - t) + 10 * t) / 255;
            for xx in FL..BW - FR {
                over(
                    &mut self.img,
                    xx,
                    yy,
                    [r as u8, g as u8, b as u8],
                    210.0 / 255.0,
                );
            }
        }
        // Рамка по высоте: верх и низ как есть, середина растянута по строкам.
        let f = &parts.frame;
        let (fh, fw) = (f.height() as i32, f.width() as i32);
        let (smid, dmid) = (fh - FR_T - FR_B, h - FR_T - FR_B);
        for yy in 0..h.min(self.img_h) {
            let (r0, r1, fr) = if yy < FR_T || dmid < 1 {
                (yy.min(fh - 1), yy.min(fh - 1), 0.0)
            } else if yy >= h - FR_B {
                let r = fh - (h - yy);
                (r, r, 0.0)
            } else {
                let num = ((2 * (yy - FR_T) + 1) * smid - dmid).max(0);
                let den = 2 * dmid;
                let mut sy = num / den;
                let mut fr = (num % den) as f32 / den as f32;
                if sy >= smid - 1 {
                    sy = smid - 1;
                    fr = 0.0;
                }
                (FR_T + sy, (FR_T + sy + 1).min(fh - 1), fr)
            };
            for xx in 0..BW.min(fw) {
                let a = f.get_pixel(xx as u32, r0 as u32);
                let b = f.get_pixel(xx as u32, r1 as u32);
                let p: [f32; 4] =
                    std::array::from_fn(|k| f32::from(a[k]) * (1.0 - fr) + f32::from(b[k]) * fr);
                over(
                    &mut self.img,
                    xx,
                    yy,
                    [p[0] as u8, p[1] as u8, p[2] as u8],
                    p[3] / 255.0,
                );
            }
        }
        blit(&mut self.img, &parts.tail, 0, h - TAIL_DY);
        blit(&mut self.img, cap, self.tab.0, self.tab.1);
        // Шапка: ход, точка и состояние.
        let hw = self.text(tx, ty, 0, &m.head, C_TXT, x1 - tx);
        if !m.status.is_empty() {
            let dx = tx + if hw > 0 { hw + 20 } else { 0 };
            let c = rgb3(m.status_rgb);
            let d = parts.dot.clone();
            for (sx, sy, p) in d.enumerate_pixels() {
                over(
                    &mut self.img,
                    dx + sx as i32,
                    ty + 7 + sy as i32,
                    c,
                    f32::from(p[3]) / 255.0,
                );
            }
            self.text(dx + 14, ty + 2, 2, &m.status, m.status_rgb, x1 - (dx + 14));
        }
        for xx in x0..=x1 {
            over(&mut self.img, xx, y_div1, rgb3(C_DIV1), 1.0);
        }
        // Карточки: слева имя и место; справа портрет корабля и полоса готовности.
        let mut ys = Vec::new();
        for (i, cd) in m.cards.iter().take(MAX_CARDS).enumerate() {
            let cy = y_cards + i as i32 * (CARD_H + GAP);
            ys.push(cy);
            let lx = cw - parts.lamp[0].width() as i32;
            let iw = SHIP as i32;
            let ix = lx - 6 - iw;
            blit(&mut self.img, &parts.card, x0, cy);
            let room = ix - 8 - COL;
            self.text(x0 + COL, cy + 11, 1, &cd.name, C_TXT, room);
            self.text(x0 + COL, cy + 31, 3, &cd.state, cd.rgb, room);
            let ship = cd
                .portrait
                .as_ref()
                .and_then(|k| parts.ships.get(k).and_then(Option::as_ref))
                .or_else(|| {
                    usize::try_from(cd.race)
                        .ok()
                        .and_then(|r| parts.race.get(r))
                        .and_then(Option::as_ref)
                });
            if let Some(s) = ship {
                blit(
                    &mut self.img,
                    s,
                    x0 + ix + (iw - s.width() as i32) / 2,
                    cy + (CARD_H - s.height() as i32) / 2,
                );
            }
            let lamp = &parts.lamp[usize::from(cd.ready)];
            blit(
                &mut self.img,
                lamp,
                x0 + lx,
                cy + (CARD_H - lamp.height() as i32) / 2,
            );
        }
        self.cards = (x0, x0 + cw, ys);
        if let Some(yd) = y_div2 {
            for xx in x0..=x1 {
                over(&mut self.img, xx, yd, rgb3(C_DIV2), 1.0);
            }
        }
        for (i, (s, c)) in foot.iter().enumerate() {
            self.text(tx, y_foot + i as i32 * LINE_H, 2, s, *c, x1 - tx);
        }
        // Кнопки предложения войти.
        self.btns = None;
        if m.offer.is_some() {
            let by = y_foot + nf * LINE_H + 4;
            let bw = (x1 - tx - BTN_GAP) / 2;
            let row = [(tx, by, bw), (tx + bw + BTN_GAP, by, bw)];
            for (k, &(bx, by, bw)) in row.iter().enumerate() {
                for yy in by..by + BTN_H {
                    for xx in bx..bx + bw {
                        let edge =
                            yy == by || yy == by + BTN_H - 1 || xx == bx || xx == bx + bw - 1;
                        let c = if edge { C_BTN_EDGE } else { C_BTN };
                        over(&mut self.img, xx, yy, rgb3(c), if edge { 1.0 } else { 0.9 });
                    }
                }
                let t = if k == 0 {
                    "Присоединиться"
                } else {
                    "Отказаться"
                };
                let w = self.text_w(2, t);
                let c = if k == 0 { GREEN } else { C_TXT };
                self.text(bx + (bw - w).max(0) / 2, by + 3, 2, t, c, bw);
            }
            self.btns = Some(row);
        }
    }

    /// Кнопка предложения под точкой: `Some(true)` — «Присоединиться».
    fn btn_at(&self, x: i32, y: i32) -> Option<bool> {
        let x = x + self.off;
        self.btns?
            .iter()
            .position(|&(bx, by, bw)| x >= bx && x < bx + bw && y >= by && y < by + BTN_H)
            .map(|k| k == 0)
    }

    /// Картинка виджета (для текстуры).
    pub fn image(&self) -> Rgba {
        from_img(&self.img)
    }

    /// Текстовый квест: табло задвигается, чтобы не закрывать текст, после — как было.
    /// Сообщение приходит и при каждом голосе. Задвигаем только при входе,
    /// чтобы во время квеста по-прежнему работал язычок.
    pub fn quest(&mut self, open: bool) {
        match (open, self.before_quest) {
            (true, None) => {
                self.before_quest = Some(self.coll);
                self.coll = true;
            }
            (false, Some(was)) => {
                self.before_quest = None;
                self.coll = was;
            }
            _ => return,
        }
        self.slide_at = None;
        self.built = None;
        self.hov = false;
        self.down_tab = false;
        self.down_card = None;
    }

    /// Сдвиг влево на этом кадре: задвигание — 180 мс, плавно.
    pub fn offset(&mut self, now: Instant) -> i32 {
        let to = if self.coll { HIDE } else { 0 };
        let dt = self
            .slide_at
            .map_or(SLIDE_MS, |t| now.duration_since(t).as_secs_f32() * 1000.0);
        self.off = if dt >= SLIDE_MS {
            to
        } else {
            let t = dt / SLIDE_MS;
            let t = t * t * (3.0 - 2.0 * t);
            self.off_from + ((to - self.off_from) as f32 * t) as i32
        };
        self.off = self.off.clamp(0, HIDE);
        self.off
    }

    /// Виджет на этом кадре нарисован (иначе мышь его не видит).
    pub fn set_shown(&mut self, shown: bool) {
        self.shown = shown;
        if !shown {
            self.down_tab = false;
            self.down_card = None;
            self.down_btn = None;
            self.down_offer = None;
        }
    }

    fn on_tab(&self, x: i32, y: i32, pad: i32) -> bool {
        let (bx, by, bw, bh) = self.tab;
        x >= bx - self.off - pad
            && x < bx - self.off + bw + pad
            && y >= by - pad
            && y < by + bh + pad
    }

    /// Игрок карточки под точкой — той, что на картинке: список мог уже смениться.
    fn card_at(&self, x: i32, y: i32) -> Option<mv_proto::PlayerId> {
        let (cx0, cx1, ys) = &self.cards;
        if x < cx0 - self.off || x >= cx1 - self.off {
            return None;
        }
        let i = ys.iter().position(|&cy| y >= cy && y < cy + CARD_H)?;
        Some(self.built.as_ref()?.0.cards.get(i)?.player)
    }

    /// Курсор над виджетом (подсветка язычка); `true` — курсор над картинкой.
    pub fn hover(&mut self, x: i32, y: i32) -> bool {
        self.hov = self.shown && self.on_tab(x, y, 0);
        if self.off == HIDE {
            return self.hov;
        }
        self.shown && x >= 0 && x < self.img_w - self.off && y >= 0 && y < self.img_h
    }

    /// Нажатие: `true` — съедено (язычок или карточка).
    pub fn mouse_down(&mut self, x: i32, y: i32) -> bool {
        if !self.shown {
            return false;
        }
        self.down_tab = self.on_tab(x, y, 2);
        self.down_btn = if self.down_tab {
            None
        } else {
            self.btn_at(x, y)
        };
        let shown = self.built.as_ref().and_then(|(m, _, _)| m.offer.as_ref());
        self.down_offer = shown.map(|o| o.0);
        self.down_card = if self.down_tab || self.down_btn.is_some() {
            None
        } else {
            self.card_at(x, y)
        };
        self.down_tab || self.down_card.is_some() || self.down_btn.is_some()
    }

    /// Отпускание: `Some` — щелчок виджета; `consumed` — отпускание съедено (нажатие было на виджете).
    pub fn mouse_up(&mut self, x: i32, y: i32, now: Instant) -> (bool, Option<Click>) {
        if !self.shown {
            return (false, None);
        }
        if let Some(b) = self.down_btn.take() {
            self.down_tab = false;
            return (
                true,
                self.down_offer
                    .filter(|_| self.btn_at(x, y) == Some(b))
                    .map(|id| Click::Offer(id, b)),
            );
        }
        if let Some(c) = self.down_card.take() {
            self.down_tab = false;
            return (
                true,
                (self.card_at(x, y) == Some(c)).then_some(Click::Card(c)),
            );
        }
        let was = std::mem::take(&mut self.down_tab);
        if was && self.on_tab(x, y, 2) {
            self.off_from = self.off;
            self.slide_at = Some(now);
            self.coll = !self.coll;
            self.built = None;
            self.hov = false;
            return (true, Some(Click::Toggle));
        }
        (was, None)
    }
}

/// Место корабля для карточки: «пл. Узуни (Альтаир)», «ст. Мост (Солнце)», «в полёте (Солнце)»,
/// «в гипере».
pub fn place_text(p: &mv_proto::PlayerInfo, star: Option<&str>) -> String {
    if p.hyper_to.is_some() {
        return "в гипере".into();
    }
    let st = star.unwrap_or("");
    let what = match p.place_kind {
        1 if !p.place.is_empty() => format!("пл. {}", p.place),
        2 if !p.place.is_empty() => format!("ст. {}", p.place),
        _ => "в полёте".into(),
    };
    if st.is_empty() {
        what
    } else {
        format!("{what} ({st})")
    }
}
