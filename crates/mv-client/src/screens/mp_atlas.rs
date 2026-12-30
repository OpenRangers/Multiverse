use image::{RgbaImage, imageops};
use mv_media::Rgba;
use std::collections::BTreeMap;

/// Встроенные раскладка и атлас.
pub const DEFAULT_CFG: &str = include_str!("../../data/launcher/MvLauncher.txt");
pub const DEFAULT_ATLAS: &[u8] = include_bytes!("../../data/launcher/LauncherAtlas.png");
/// Путь раскладки в пакетах (атлас — ключ `Atlas` раскладки).
pub const CFG_PATH: &str = "CFG\\MvLauncher.txt";
const ATLAS_PATH: &str = "DATA\\Multiverse\\LauncherAtlas.png";

/// Часть атласа: x, y, ширина, высота.
pub type Part = (u32, u32, u32, u32);

/// Состояние детали: обычное, под мышью, нажатое (выбранное), выключенное.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Normal,
    Hover,
    Down,
    Off,
}

impl State {
    fn suffix(self) -> &'static str {
        match self {
            State::Normal => "",
            State::Hover => "Hover",
            State::Down => "Down",
            State::Off => "Off",
        }
    }
}

/// Деталь атласа в строке списка.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Deco {
    /// Флажок: отмечен ли.
    Check(bool),
    /// Рамка образца цвета, под ней — цвет.
    Swatch([u8; 3]),
    /// Значок `Icon<имя>` (белый в атласе) цветом.
    Icon(&'static str, [u8; 3]),
    /// Метка вида мода: вид (`true`) или бой; ширина.
    Tag(bool, u32),
    /// Полоса хода: ширина, доля в процентах, готово (зелёная заливка).
    Bar(u32, u8, bool),
}

/// Раскладка атласа (`MvLauncher.txt`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Layout {
    pub atlas: String,
    pub parts: BTreeMap<String, Part>,
}

impl Layout {
    /// Разбор `Ключ=Значение` (`;` — примечание): `Atlas` — путь картинки, прочее с четырьмя числами — часть.
    pub fn parse(text: &str) -> Self {
        let mut l = Self {
            atlas: ATLAS_PATH.into(),
            parts: BTreeMap::new(),
        };
        for raw in text.lines() {
            let line = raw.split(';').next().unwrap_or("").trim();
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            if k.eq_ignore_ascii_case("Atlas") {
                if !v.is_empty() {
                    l.atlas = v.to_string();
                }
                continue;
            }
            let n: Vec<u32> = v
                .split(',')
                .filter_map(|s| s.trim().parse::<u32>().ok())
                .collect();
            if n.len() == 4 && v.split(',').count() == 4 {
                l.parts.insert(k.to_string(), (n[0], n[1], n[2], n[3]));
            }
        }
        l
    }

    pub fn part(&self, k: &str) -> Option<Part> {
        self.parts.get(k).copied()
    }

    /// Четыре поля (`*Nine`, `*Hole`, `FillInset`); нет — нули.
    pub fn four(&self, k: &str) -> [u32; 4] {
        self.part(k).map_or([0; 4], |p| [p.0, p.1, p.2, p.3])
    }

    /// Деталь состояния: нет своей картинки — обычная.
    pub fn state_part(&self, base: &str, st: State) -> Option<Part> {
        self.part(&format!("{base}{}", st.suffix()))
            .or_else(|| self.part(base))
    }
}

/// Атлас с раскладкой.
pub struct Atlas {
    pub lay: Layout,
    img: Option<RgbaImage>,
}

fn decode(b: &[u8]) -> Option<RgbaImage> {
    image::load_from_memory(b).ok().map(|i| i.to_rgba8())
}

pub fn to_rgba(im: RgbaImage) -> Rgba {
    Rgba {
        w: im.width(),
        h: im.height(),
        px: im.into_raw(),
    }
}

/// Девять частей: углы как есть, края и середина растянуты до `w × h`.
pub fn nine(src: &RgbaImage, n: [u32; 4], w: u32, h: u32) -> RgbaImage {
    let (sw, sh) = src.dimensions();
    let [l, t, r, b] = n;
    let (l, r) = (l.min(sw / 2).min(w / 2), r.min(sw / 2).min(w / 2));
    let (t, b) = (t.min(sh / 2).min(h / 2), b.min(sh / 2).min(h / 2));
    let mut out = RgbaImage::new(w, h);
    let xs = [
        (0, l, 0, l),
        (l, sw - r, l, w.saturating_sub(l + r)),
        (sw - r, sw, w.saturating_sub(r), r),
    ];
    let ys = [
        (0, t, 0, t),
        (t, sh - b, t, h.saturating_sub(t + b)),
        (sh - b, sh, h.saturating_sub(b), b),
    ];
    for &(x0, x1, dx, dw) in &xs {
        for &(y0, y1, dy, dh) in &ys {
            if x1 > x0 && y1 > y0 && dw > 0 && dh > 0 {
                let piece = imageops::crop_imm(src, x0, y0, x1 - x0, y1 - y0).to_image();
                let piece = if (piece.width(), piece.height()) == (dw, dh) {
                    piece
                } else {
                    imageops::resize(&piece, dw, dh, imageops::FilterType::Triangle)
                };
                imageops::replace(&mut out, &piece, i64::from(dx), i64::from(dy));
            }
        }
    }
    out
}

/// Девять частей, у которых боковые края рамки (`sides` — ширина левого и правого края) не тянут свои узоры: средняя
/// полоса края (между верхним и нижним полями) собирается из кусков — тянутся только гладкие отрезки `zones` (строки
/// детали `[y0, y1)`, лишняя высота делится между ними поровну), остальное — как нарисовано. Окно ниже детали или
/// отрезков нет — как [`nine`].
pub fn nine_sides(
    src: &RgbaImage,
    n: [u32; 4],
    w: u32,
    h: u32,
    sides: [u32; 2],
    zones: &[(u32, u32)],
) -> RgbaImage {
    let mut out = nine(src, n, w, h);
    let (sw, sh) = src.dimensions();
    let (t, b) = (n[1], n[3]);
    if t + b >= sh || t + b >= h {
        return out;
    }
    let (s_mid, d_mid) = (sh - t - b, h - t - b);
    let zones: Vec<(u32, u32)> = zones
        .iter()
        .copied()
        .filter(|&(a, z)| a >= t && z <= sh - b && a < z)
        .collect();
    let stretch: u32 = zones.iter().map(|&(a, z)| z - a).sum();
    if zones.is_empty() || d_mid < s_mid {
        return out;
    }
    let extra = d_mid - (s_mid - stretch);
    // Куски по высоте: (откуда, сколько строк, куда, сколько строк).
    let mut parts = Vec::new();
    let (mut y, mut dy, mut left) = (t, t, extra);
    for (i, &(a, z)) in zones.iter().enumerate() {
        if a > y {
            parts.push((y, a - y, dy, a - y));
            dy += a - y;
        }
        let share = if i + 1 == zones.len() {
            left
        } else {
            extra / zones.len() as u32
        };
        left -= share;
        parts.push((a, z - a, dy, share));
        dy += share;
        y = z;
    }
    if sh - b > y {
        parts.push((y, sh - b - y, dy, sh - b - y));
    }
    let [sl, sr] = [
        sides[0].min(sw / 2).min(w / 2),
        sides[1].min(sw / 2).min(w / 2),
    ];
    for (sx, dx, cw) in [(0, 0, sl), (sw - sr, w - sr, sr)] {
        if cw == 0 {
            continue;
        }
        for &(y0, n0, y1, n1) in &parts {
            if n0 == 0 || n1 == 0 {
                continue;
            }
            let piece = imageops::crop_imm(src, sx, y0, cw, n0).to_image();
            let piece = if n0 == n1 {
                piece
            } else {
                imageops::resize(&piece, cw, n1, imageops::FilterType::Triangle)
            };
            imageops::replace(&mut out, &piece, i64::from(dx), i64::from(y1));
        }
    }
    out
}

/// Угол-кнопка: `mask` кладётся в правый нижний угол `img`, и рамка правее и ниже её силуэта (точки с альфой больше
/// 100) в нижней правой части маски становится прозрачной — кнопка сама становится углом, из-под неё ничего не торчит.
pub fn carve_corner(img: &mut RgbaImage, mask: &RgbaImage) {
    let (w, h) = img.dimensions();
    let (mw, mh) = mask.dimensions();
    if mw > w || mh > h {
        return;
    }
    let (x0, y0) = (w - mw, h - mh);
    let solid = |x: u32, y: u32| mask.get_pixel(x, y)[3] > 100;
    for my in mh / 3..mh {
        if let Some(last) = (0..mw).rev().find(|&mx| solid(mx, my)) {
            for x in x0 + last + 1..w {
                img.get_pixel_mut(x, y0 + my)[3] = 0;
            }
        }
    }
    for mx in mw / 3..mw {
        if let Some(last) = (0..mh).rev().find(|&my| solid(mx, my)) {
            for y in y0 + last + 1..h {
                img.get_pixel_mut(x0 + mx, y)[3] = 0;
            }
        }
    }
}

impl Atlas {
    /// Из пакетов (`read` по пути): раскладка и атлас мода; нет — встроенные.
    pub fn load(read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Self {
        Self::load_from(read, CFG_PATH, DEFAULT_CFG, DEFAULT_ATLAS)
    }

    /// То же для другого атласа: раскладка `cfg_path` из пакетов и атлас по её ключу
    /// `Atlas`; нет — встроенные `default_cfg` и `default_atlas`.
    pub fn load_from(
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
        cfg_path: &str,
        default_cfg: &str,
        default_atlas: &[u8],
    ) -> Self {
        let lay = read(cfg_path).map_or_else(
            || Layout::parse(default_cfg),
            |b| Layout::parse(&mv_data::install::decode_text(&b)),
        );
        let img = read(&lay.atlas)
            .and_then(|b| decode(&b))
            .or_else(|| decode(default_atlas));
        Self { lay, img }
    }

    fn source(&self, (x, y, w, h): Part) -> Option<&RgbaImage> {
        let im = self.img.as_ref()?;
        (w > 0 && h > 0 && x.checked_add(w)? <= im.width() && y.checked_add(h)? <= im.height())
            .then_some(im)
    }

    fn crop(&self, p: Part) -> Option<RgbaImage> {
        let (x, y, w, h) = p;
        Some(imageops::crop_imm(self.source(p)?, x, y, w, h).to_image())
    }

    /// Деталь в состоянии `st` (нет своей картинки — обычная).
    pub fn piece(&self, base: &str, st: State) -> Option<RgbaImage> {
        self.crop(self.lay.state_part(base, st)?)
    }

    /// Размер детали на экране (обычное состояние).
    pub fn size(&self, base: &str) -> Option<(u32, u32)> {
        let p = self.lay.part(base)?;
        self.source(p).map(|_| (p.2, p.3))
    }

    /// Размер, который займёт деталь строки.
    pub fn deco_size(&self, d: &Deco) -> Option<(u32, u32)> {
        match d {
            Deco::Check(on) => self.size(if *on { "Checked" } else { "Check" }),
            Deco::Swatch(_) => self.size("Swatch"),
            Deco::Icon(name, _) => self.size(&format!("Icon{name}")),
            Deco::Tag(_, w) => self.size("TagBattle").map(|(_, h)| (*w, h)),
            Deco::Bar(w, ..) => self.size("Track").map(|(_, h)| (*w, h)),
        }
    }

    /// Картинка детали строки в состоянии `st`; нет детали в атласе — `None`.
    pub fn render(&self, d: &Deco, st: State) -> Option<Rgba> {
        match d {
            Deco::Check(on) => self
                .piece(if *on { "Checked" } else { "Check" }, st)
                .map(to_rgba),
            Deco::Swatch(rgb) => self.swatch(*rgb, st),
            Deco::Icon(name, tint) => {
                let mut im = self.piece(&format!("Icon{name}"), State::Normal)?;
                for p in im.pixels_mut() {
                    for (v, t) in p.0.iter_mut().zip(tint) {
                        *v = (u16::from(*v) * u16::from(*t) / 255) as u8;
                    }
                }
                Some(to_rgba(im))
            }
            Deco::Tag(look, w) => {
                let base = if st == State::Off {
                    "TagOff"
                } else if *look {
                    "TagLook"
                } else {
                    "TagBattle"
                };
                let im = self.piece(base, State::Normal)?;
                let h = im.height();
                Some(to_rgba(nine(&im, self.lay.four("TagNine"), *w, h)))
            }
            Deco::Bar(w, pct, done) => self.bar(*w, *pct, *done, st == State::Off),
        }
    }

    /// Рамка образца цвета: цвет — в прозрачной середине (`SwatchHole`), рамка поверх.
    fn swatch(&self, rgb: [u8; 3], st: State) -> Option<Rgba> {
        let frame = self.piece("Swatch", st)?;
        let (w, h) = frame.dimensions();
        let [l, t, r, b] = match self.lay.four("SwatchHole") {
            [0, 0, 0, 0] => [w / 4, h / 4, w / 4, h / 4],
            v => v,
        };
        let mut out = RgbaImage::new(w, h);
        for y in t..h.saturating_sub(b) {
            for x in l..w.saturating_sub(r) {
                out.put_pixel(x, y, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
            }
        }
        imageops::overlay(&mut out, &frame, 0, 0);
        Some(to_rgba(out))
    }

    /// Полоса хода ширины `w`: дорожка девятью частями, на ней заливка на `pct` процентов места (`FillInset`) —
    /// заливка растянута на всё место и открыта слева на долю, конец обрезан ровно.
    fn bar(&self, w: u32, pct: u8, done: bool, off: bool) -> Option<Rgba> {
        let n = self.lay.four("BarNine");
        let track = self.piece(if off { "TrackOff" } else { "Track" }, State::Normal)?;
        let h = track.height();
        let mut out = nine(&track, n, w, h);
        let [l, t, r, b] = self.lay.four("FillInset");
        let (fw, fh) = (w.saturating_sub(l + r), h.saturating_sub(t + b));
        let open = fw * u32::from(pct.min(100)) / 100;
        if open > 0
            && fh > 0
            && let Some(fill) = self.piece(if done { "FillDone" } else { "Fill" }, State::Normal)
        {
            let full = nine(&fill, n, fw, fh);
            let part = imageops::crop_imm(&full, 0, 0, open, fh).to_image();
            imageops::overlay(&mut out, &part, i64::from(l), i64::from(t));
        }
        Some(to_rgba(out))
    }

    /// Рамка миниатюры карты строки (`Thumb`, состояния) и прозрачная середина под картинку (`ThumbHole`); нет в
    /// атласе — `None` (берётся временная рамка из игры).
    pub fn thumb_frame(&self, st: State) -> Option<(Rgba, [u32; 4])> {
        let im = self.piece("Thumb", st)?;
        Some((to_rgba(im), self.lay.four("ThumbHole")))
    }
}
