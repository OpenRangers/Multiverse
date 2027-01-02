//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.
//!
//! Виджет игрока в левом верхнем углу главного меню: портрет и имя, под которыми игрок виден в
//! мультиплеере планетарных боёв, текстовых квестов и аркадных боёв из главного меню ([`crate::profile`]). Образец —
//! значок игрока лаунчера MatrixNet v1.1.2 (`LauncherPlayer.cs`: портрет — щелчком по нему, имя — прямо в поле),
//! вид — в духе окна разговора в космосе (рамка, портрет слева, имя справа), задвигание — как у табло партии в игре
//! ([`super::party_board`]): вертикальный бирюзовый язычок снаружи правого края панели, задвигание влево за 180 мс,
//! задвинутым виден язычок. Панель прилегает к левому верхнему углу экрана.
//!
//! - Портрет: щелчок — окно выбора поверх меню: плитки портретов рейнджера игры по расам (Малоки, Пеленги, Люди, Фэяне,
//!   Гаальцы — порядок «Новой игры», число портретов — [`super::new_game::face_counts`]); щелчок по плитке — выбор и
//!   закрыть, крестик, `Esc` или щелчок мимо окна — закрыть.
//! - Крестик окна выбора — в правом нижнем углу, как у больших окон игры: картинка игры `Bm.FormSave2.2Close{N,A,D}`
//!   (крестик экрана планетарных боёв); её нет — бирюзовая кнопка атласа (`Button`) со значком. Язычок (`Tab`) — со
//!   стрелкой, куда поедет виджет; карандаш — значок на плите имени, без кнопки.
//! - Имя — крупно, по середине места между портретом и карандашом, без своей рамки (под мышью и при вводе — подсветка).
//!   Щелчок по имени или карандашу — ввод (каретка, `←` `→` `Home` `End` Backspace Delete); `Enter` или щелчок мимо —
//!   принять по правилам MatrixNet ([`crate::profile::clean_name`]; пустое — прежнее), `Esc` — отказ.
//! - Состояние (имя, портрет, задвинут ли) — `profile.txt` папки пользователя.
//!
//! Вид — данными, как у атласа лаунчера: раскладка `CFG\MvProfile.txt` и `DATA\Multiverse\ProfileAtlas.png` из пакетов
//! установки и модов, нет — встроенные `data/profile`; для сравнения вариантов — папка `MV_PROFILE_ATLAS` (оба файла). Портреты — картинки игры `Bm.Captain.2<раса><n>i`. Текст — Tahoma Windows,
//! как у табло. Всё рисуется спрайтами поверх меню, текстуры собираются один раз (имя — при смене).

use super::mp_atlas::{Atlas, State, carve_corner, nine, nine_sides, to_rgba};
use crate::forms::{build, edit, res::Res};
use crate::gfx::{Draw, Gfx, Inst, Pipe, TexId};
use crate::profile::{self, Profile};
use image::{RgbaImage, imageops};
use mv_media::Rgba;
use std::collections::BTreeMap;
use std::time::Instant;

/// Встроенные раскладка и атлас.
pub const DEFAULT_CFG: &str = include_str!("../../data/profile/MvProfile.txt");
pub const DEFAULT_ATLAS: &[u8] = include_bytes!("../../data/profile/ProfileAtlas.png");
/// Путь раскладки в пакетах (атлас — ключ `Atlas` раскладки).
pub const CFG_PATH: &str = "CFG\\MvProfile.txt";

/// Место виджета: левый верхний угол окна.
const X0: i32 = 0;
const Y0: i32 = 0;
/// Ширина панели (без язычка): как нарисована, в этих пределах.
const PANEL_W: (i32, i32) = (300, 440);
/// Язычок заходит на правый край панели.
const TAB_IN: i32 = 2;
/// Промежутки: портрет — имя, имя — карандаш, карандаш — край плиты имени (нет плиты — язычок).
const NAME_GAP: i32 = 6;
const PEN_GAP: i32 = 4;
const TAB_GAP: i32 = 8;
const SLIDE_MS: f32 = 180.0;
/// Шрифты: имя 21 полужирный (длинное, пока не правится, — мельче, до 14), заголовки окна 18 и 14 полужирный.
const NAME_PX: f32 = 21.0;
const NAME_MIN_PX: f32 = 14.0;
const TITLE_PX: f32 = 18.0;
const HEAD_PX: f32 = 14.0;
const C_NAME: [f32; 3] = [0.886, 0.941, 0.980];
const C_HEAD: [f32; 3] = [0.392, 0.784, 0.925];
/// Значок на бирюзовой кнопке — тёмно-бирюзовый, как выдавленные значки кнопок игры.
const C_ICON: [f32; 4] = [0.035, 0.25, 0.31, 1.0];
/// Значок на кнопке — доля высоты кнопки.
const ICON_K: f32 = 0.56;
const TITLE: &str = "Портреты";

/// Окно выбора: столбцов плиток не больше (33 человека — две строки), промежутки, поле от края тёмной середины окна
/// до заголовков групп и плиток.
const COLS_MAX: usize = 17;
const GAP: i32 = 4;
const HEAD_GAP: i32 = 5;
const SECTION_GAP: i32 = 6;
const INSET: i32 = 8;
/// Поля тёмной середины окна (слева, сверху, справа, снизу), если раскладка атласа их не даёт (`WindowInner`).
const INNER: [i32; 4] = [22, 64, 22, 22];
/// Крестик окна выбора: картинка игры, крупнее в `CLOSE_K` раз, — сам правый нижний угол рамки (рамка правее и ниже
/// его силуэта подрезана).
const CLOSE_IMG: &str = "Bm.FormSave2.2Close";
const CLOSE_K: f32 = 1.5;

/// Что под мышью.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    None,
    Portrait,
    /// Имя или карандаш.
    Field,
    Tab,
    /// Окно выбора: плитка (раса, номер), крестик, само окно, мимо окна.
    Tile(usize, usize),
    Close,
    Window,
    Outside,
}

/// Раскладка окна выбора на экране.
#[derive(Clone, Debug, PartialEq)]
pub struct PickLayout {
    pub win: (i32, i32, i32, i32),
    pub close: (i32, i32, i32, i32),
    /// Заголовок расы: раса, x, y, ширина.
    pub heads: Vec<(usize, i32, i32, i32)>,
    /// Плитка: раса, номер, x, y (размер — `tile`).
    pub tiles: Vec<(usize, usize, i32, i32)>,
    pub tile: (i32, i32),
}

/// Раскладка окна выбора: плитки по расам строками до `COLS_MAX` (меньше, если окно не влезает по ширине), окно — по
/// середине экрана; не влезает по высоте — плитки и крестик мельче (до половины). `inner` — поля тёмной середины окна (слева,
/// сверху, справа, снизу): заголовки групп и плитки — внутри неё. Крестик — правый нижний угол окна; в тёмную середину
/// он заходит в конце последней строки плиток, если там есть место (низ окна подрастает настолько, чтобы крестик не
/// поднимался выше этой строки), иначе — под плитками.
pub fn pick_layout(
    screen: (i32, i32),
    faces: [usize; 5],
    tile: (i32, i32),
    head_h: i32,
    close: (i32, i32),
    inner: [i32; 4],
) -> PickLayout {
    let [il, it, ir, ib] = inner;
    let side = il + ir + 2 * INSET;
    let mut k = 1.0f32;
    loop {
        let (tw, th) = (
            (tile.0 as f32 * k).round() as i32,
            (tile.1 as f32 * k).round() as i32,
        );
        let (cw, ch) = (
            (close.0 as f32 * k).round() as i32,
            (close.1 as f32 * k).round() as i32,
        );
        let room = (screen.0 - side - 8 + GAP) / (tw + GAP);
        let cols = (room.max(4) as usize).min(COLS_MAX);
        let rows: Vec<usize> = faces.iter().map(|&n| n.div_ceil(cols)).collect();
        let used: Vec<usize> = faces
            .iter()
            .filter(|&&n| n > 0)
            .map(|&n| n.min(cols))
            .collect();
        let wide = used.iter().copied().max().unwrap_or(1).max(8) as i32;
        let content_w = wide * tw + (wide - 1) * GAP;
        let ww = side + content_w;
        let sections = faces.iter().filter(|&&n| n > 0).count() as i32;
        let tile_rows: i32 = rows.iter().map(|&r| r as i32).sum();
        // Последняя строка: сколько в ней плиток; влезает ли справа от них то, чем крестик заходит в тёмную середину.
        let last = faces.iter().rev().find(|&&n| n > 0).copied().unwrap_or(0);
        let in_last = if last == 0 {
            0
        } else {
            (last - (last.div_ceil(cols) - 1) * cols) as i32
        };
        let last_end = (in_last * (tw + GAP) - GAP).max(0);
        let (in_x, in_y) = (cw - ir, ch - ib);
        let close_x = content_w + INSET - in_x;
        let pad_bottom = if in_x <= INSET || in_y <= INSET || close_x >= last_end + GAP {
            INSET.max(in_y - th)
        } else {
            INSET.max(in_y + GAP)
        };
        let wh = it + INSET + sections * (head_h + HEAD_GAP) + tile_rows * (th + GAP) - GAP
            + (sections - 1).max(0) * SECTION_GAP
            + pad_bottom
            + ib;
        if wh > screen.1 - 8 && k > 0.5 {
            k -= 0.05;
            continue;
        }
        let (wx, wy) = ((screen.0 - ww) / 2, ((screen.1 - wh) / 2).max(0));
        let mut out = PickLayout {
            win: (wx, wy, ww, wh),
            close: (wx + ww - cw, wy + wh - ch, cw, ch),
            heads: Vec::new(),
            tiles: Vec::new(),
            tile: (tw, th),
        };
        let x0 = wx + il + INSET;
        let mut y = wy + it + INSET;
        for (race, &n) in faces.iter().enumerate() {
            if n == 0 {
                continue;
            }
            out.heads.push((race, x0, y, content_w));
            y += head_h + HEAD_GAP;
            for f in 0..n {
                let (c, r) = ((f % cols) as i32, (f / cols) as i32);
                out.tiles
                    .push((race, f, x0 + c * (tw + GAP), y + r * (th + GAP)));
            }
            y += rows[race] as i32 * (th + GAP) + SECTION_GAP;
        }
        return out;
    }
}

fn inside(r: (i32, i32, i32, i32), x: i32, y: i32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

/// Портрет `im` в окно `w × h`: вся ширина, сверху (лицо — в верхней части портрета); узкий — по середине.
pub fn fit_face(im: &Rgba, w: u32, h: u32) -> Option<RgbaImage> {
    let src = RgbaImage::from_raw(im.w, im.h, im.px.clone())?;
    if w == 0 || h == 0 || im.w == 0 || im.h == 0 {
        return None;
    }
    let need_h = (u64::from(im.w) * u64::from(h) / u64::from(w)) as u32;
    let (cx, cy, cw, ch) = if need_h <= im.h {
        (0, 0, im.w, need_h.max(1))
    } else {
        let cw = (u64::from(im.h) * u64::from(w) / u64::from(h)) as u32;
        ((im.w - cw) / 2, 0, cw.max(1), im.h)
    };
    let part = imageops::crop_imm(&src, cx, cy, cw, ch).to_image();
    Some(imageops::resize(
        &part,
        w,
        h,
        imageops::FilterType::Triangle,
    ))
}

/// Шрифты Windows: обычный и полужирный (как у табло).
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

    /// Строка белыми буквами с тенью (тень — чёрная со сдвигом 1, 1) и ходы знаков.
    fn render(&self, s: &str, px: f32, bold: bool) -> (Rgba, Vec<i32>) {
        let font = if bold { &self.bold } else { &self.reg };
        let lm = font.horizontal_line_metrics(px);
        let (asc, desc) = lm.map_or((px * 0.8, -px * 0.2), |m| (m.ascent, m.descent));
        let h = (asc - desc).ceil().max(1.0) as u32 + 3;
        let glyphs: Vec<_> = s.chars().map(|c| font.rasterize(c, px)).collect();
        let adv: Vec<i32> = glyphs
            .iter()
            .map(|(m, _)| m.advance_width.round() as i32)
            .collect();
        let w = adv.iter().sum::<i32>().max(1) as u32 + 3;
        let mut im = RgbaImage::new(w, h);
        for pass in 0..2 {
            let (off, rgb) = if pass == 0 {
                (1, [0u8, 0, 0])
            } else {
                (0, [255u8, 255, 255])
            };
            let mut x = 1i32;
            for ((m, bmp), a) in glyphs.iter().zip(&adv) {
                let gx = x + m.xmin + off;
                let gy = (1.0 + asc - m.height as f32 - m.ymin as f32).round() as i32 + off;
                for yy in 0..m.height {
                    for xx in 0..m.width {
                        let al = bmp[yy * m.width + xx];
                        let (px_, py) = (gx + xx as i32, gy + yy as i32);
                        if al == 0 || px_ < 0 || py < 0 || px_ >= w as i32 || py >= h as i32 {
                            continue;
                        }
                        let p = im.get_pixel_mut(px_ as u32, py as u32);
                        let a = f32::from(al) / 255.0 * if pass == 0 { 0.8 } else { 1.0 };
                        let da = f32::from(p[3]) / 255.0;
                        let oa = a + da * (1.0 - a);
                        for k in 0..3 {
                            p[k] = ((f32::from(rgb[k]) * a + f32::from(p[k]) * da * (1.0 - a))
                                / oa.max(1e-6))
                            .round() as u8;
                        }
                        p[3] = (oa * 255.0).round() as u8;
                    }
                }
                x += a;
            }
        }
        (to_rgba(im), adv)
    }
}

/// Поле имени в работе: текст и каретка (номер знака).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Edit {
    text: String,
    caret: usize,
}

/// Текстура с размером.
type Tex = (TexId, (u32, u32));

/// Виджет игрока.
pub struct Badge {
    atlas: Atlas,
    prof: Profile,
    faces: [usize; 5],
    races: [String; 5],
    fonts: Option<Fonts>,
    edit: Option<Edit>,
    hover: Hit,
    down: Hit,
    off: i32,
    off_from: i32,
    slide_at: Option<Instant>,
    picker: Option<PickLayout>,
    /// Размер картинки игры для крестика окна выбора (нет картинки — кнопка атласа).
    close_img: Option<(u32, u32)>,
    screen: (i32, i32),
    tex: BTreeMap<String, Tex>,
    /// Ходы знаков показанного имени (каретка).
    name_adv: Vec<i32>,
    name_shown: Option<(String, bool)>,
    /// Кегль показанного имени.
    name_px: f32,
    born: Instant,
}

/// Спрайт текстуры `t` в прямоугольнике экрана (полностью или участком `uv`).
fn sprite(t: TexId, x: f32, y: f32, w: f32, h: f32, color: [f32; 4], uv: [f32; 4]) -> Draw {
    Draw {
        tex: t,
        pipe: Pipe::Sprite,
        inst: Inst {
            center: [x + w / 2.0, y + h / 2.0],
            half: [w / 2.0, h / 2.0],
            rot: 0.0,
            color,
            extra: [0.0; 4],
            uv,
        },
    }
}

const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const WHITE: [f32; 4] = [1.0; 4];

impl Badge {
    pub fn open(res: &Res) -> Self {
        let atlas = match std::env::var_os("MV_PROFILE_ATLAS").map(std::path::PathBuf::from) {
            Some(dir) => {
                let cfg = std::fs::read_to_string(dir.join("MvProfile.txt")).unwrap_or_default();
                let img = std::fs::read(dir.join("ProfileAtlas.png")).unwrap_or_default();
                Atlas::load_from(&|_| None, CFG_PATH, &cfg, &img)
            }
            None => Atlas::load_from(&|p| res.read_path(p), CFG_PATH, DEFAULT_CFG, DEFAULT_ATLAS),
        };
        let races = super::new_game::RACES.map(|r| {
            build::lang(&res.cfg, &format!("FormGameSet2.Common.{r}"))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| r.to_string())
        });
        let mut b = Self::with(atlas, super::new_game::face_counts(res), races);
        b.close_img = res.rgba(&format!("{CLOSE_IMG}N")).map(|im| (im.w, im.h));
        b
    }

    fn with(atlas: Atlas, faces: [usize; 5], races: [String; 5]) -> Self {
        let mut prof = profile::get();
        // Портрет, которого нет в этих данных (другой мод), — первый своей расы или первый вообще.
        if prof.face >= faces[prof.race.min(4)] {
            prof.face = 0;
            if faces[prof.race.min(4)] == 0 {
                prof.race = faces.iter().position(|&n| n > 0).unwrap_or(2);
            }
        }
        let mut b = Self {
            atlas,
            prof,
            faces,
            races,
            fonts: Some(Fonts::load()),
            edit: None,
            hover: Hit::None,
            down: Hit::None,
            off: 0,
            off_from: 0,
            slide_at: None,
            picker: None,
            close_img: None,
            screen: (1280, 720),
            tex: BTreeMap::new(),
            name_adv: Vec::new(),
            name_shown: None,
            name_px: NAME_PX,
            born: Instant::now(),
        };
        if b.prof.folded {
            b.off = b.folded_off();
            b.off_from = b.off;
        }
        b
    }

    /// Сдвиг задвинутого: панель за краем, виден язычок.
    fn folded_off(&self) -> i32 {
        X0 + self.panel_w() - TAB_IN
    }

    /// Ширина панели без язычка: как в атласе, в пределах [`PANEL_W`].
    fn panel_w(&self) -> i32 {
        self.atlas
            .size("Panel")
            .map_or(PANEL_W.0, |s| s.0 as i32)
            .clamp(PANEL_W.0, PANEL_W.1)
    }

    /// Плита имени на экране: левый и правый край (поля `PanelPlate` от краёв панели); нет в раскладке — от портрета до
    /// язычка.
    fn plate(&self) -> (i32, i32) {
        let x = X0 - self.off;
        let [l, r, ..] = self.atlas.lay.four("PanelPlate");
        if l == 0 && r == 0 {
            let fr = self.frame_rect();
            return (fr.0 + fr.2, x + self.panel_w() - 8);
        }
        (x + l as i32, x + self.panel_w() - r as i32)
    }

    fn panel_h(&self) -> i32 {
        self.atlas.size("Panel").map_or(84, |s| s.1 as i32)
    }

    /// Язычок: размер по атласу (`Tab`), не выше панели без полей.
    fn tab_size(&self) -> (i32, i32) {
        let (w, h) = self.atlas.size("Tab").unwrap_or((26, 64));
        let (w, h) = (w as i32, h as i32);
        let max_h = (self.panel_h() - 12).max(16);
        if h <= max_h {
            (w, h)
        } else {
            ((w as f32 * max_h as f32 / h as f32).round() as i32, max_h)
        }
    }

    /// Рамка портрета: по середине гнезда панели (`PanelSocket`; нет — равные поля слева и сверху), по высоте —
    /// посередине панели.
    fn frame_rect(&self) -> (i32, i32, i32, i32) {
        let (w, h) = self.atlas.size("Portrait").unwrap_or((64, 70));
        let (w, h) = (w as i32, h as i32);
        let m = ((self.panel_h() - h) / 2).max(0);
        let [s0, s1, ..] = self.atlas.lay.four("PanelSocket");
        let x = if s1 > s0 {
            X0 + (s0 + s1) as i32 / 2 - w / 2
        } else {
            X0 + m
        };
        (x.max(X0) - self.off, Y0 + m, w, h)
    }

    /// Карандаш: значок у правого края плиты имени.
    fn pen_rect(&self) -> (i32, i32, i32, i32) {
        let (w, h) = self.atlas.size("IconEdit").unwrap_or((24, 24));
        let x = self.plate().1 - TAB_GAP - w as i32;
        (x, Y0 + (self.panel_h() - h as i32) / 2, w as i32, h as i32)
    }

    /// Место имени: между портретом и карандашом, высотой с подсветку, посередине панели.
    fn name_rect(&self) -> (i32, i32, i32, i32) {
        let fr = self.frame_rect();
        let pen = self.pen_rect();
        let h = self
            .atlas
            .size("NameHover")
            .map_or(40, |s| s.1 as i32)
            .min(self.panel_h());
        let x = (fr.0 + fr.2 + NAME_GAP).max(self.plate().0 + NAME_GAP);
        (
            x,
            Y0 + (self.panel_h() - h) / 2,
            (pen.0 - PEN_GAP - x).max(8),
            h,
        )
    }

    /// Что щёлкается для ввода имени: имя и карандаш.
    fn field_rect(&self) -> (i32, i32, i32, i32) {
        let n = self.name_rect();
        let pen = self.pen_rect();
        (n.0, n.1, pen.0 + pen.2 - n.0, n.3)
    }

    /// Язычок снаружи правого края панели, посередине по высоте.
    fn tab_rect(&self) -> (i32, i32, i32, i32) {
        let (w, h) = self.tab_size();
        (
            X0 + self.panel_w() - TAB_IN - self.off,
            Y0 + (self.panel_h() - h) / 2,
            w,
            h,
        )
    }

    fn panel_rect(&self) -> (i32, i32, i32, i32) {
        (X0 - self.off, Y0, self.panel_w(), self.panel_h())
    }

    /// Окно выбора: поля тёмной середины окна (`WindowInner`; нет — `INNER`).
    fn window_inner(&self) -> [i32; 4] {
        let f = self.atlas.lay.four("WindowInner");
        if f == [0; 4] {
            INNER
        } else {
            f.map(|v| v as i32)
        }
    }

    /// Окно выбора: середина полосы заголовка (`WindowTitle`; нет — две трети верхнего поля девяти частей).
    fn title_mid(&self) -> i32 {
        let title = self.atlas.lay.four("WindowTitle")[0] as i32;
        if title > 0 {
            title
        } else {
            self.atlas.lay.four("WindowNine")[1] as i32 * 2 / 3
        }
    }

    /// Окно выбора открыто или идёт ввод имени: клавиатура и мышь — виджету.
    pub fn modal(&self) -> bool {
        self.picker.is_some() || self.edit.is_some()
    }

    /// Состояние для проверок без рук.
    pub fn state(&self) -> String {
        format!(
            "имя {}, портрет {}{}{}{}",
            self.prof.name,
            self.prof.code(),
            if self.prof.folded {
                ", задвинут"
            } else {
                ""
            },
            if self.picker.is_some() {
                ", выбор портрета"
            } else {
                ""
            },
            self.edit
                .as_ref()
                .map(|e| format!(", ввод «{}»", e.text))
                .unwrap_or_default()
        )
    }

    /// Центр части для шагов без рук: `portrait`, `name`, `tab`, `close`, `tile:<код>`.
    pub fn point(&self, what: &str) -> Option<(i32, i32)> {
        let c = |r: (i32, i32, i32, i32)| (r.0 + r.2 / 2, r.1 + r.3 / 2);
        match what {
            "portrait" => Some(c(self.frame_rect())),
            "name" => Some(c(self.field_rect())),
            "tab" => Some(c(self.tab_rect())),
            "close" => self.picker.as_ref().map(|p| c(p.close)),
            _ => {
                let (race, face) = profile::parse_face(what.strip_prefix("tile:")?)?;
                let p = self.picker.as_ref()?;
                p.tiles
                    .iter()
                    .find(|t| t.0 == race && t.1 == face)
                    .map(|t| (t.2 + p.tile.0 / 2, t.3 + p.tile.1 / 2))
            }
        }
    }

    fn hit(&self, x: i32, y: i32) -> Hit {
        if let Some(p) = &self.picker {
            if inside(p.close, x, y) {
                return Hit::Close;
            }
            if let Some(t) = p
                .tiles
                .iter()
                .find(|t| inside((t.2, t.3, p.tile.0, p.tile.1), x, y))
            {
                return Hit::Tile(t.0, t.1);
            }
            return if inside(p.win, x, y) {
                Hit::Window
            } else {
                Hit::Outside
            };
        }
        if inside(self.tab_rect(), x, y) {
            Hit::Tab
        } else if self.off == 0 && inside(self.frame_rect(), x, y) {
            Hit::Portrait
        } else if self.off == 0 && inside(self.field_rect(), x, y) {
            Hit::Field
        } else {
            Hit::None
        }
    }

    /// Курсор: `true` — над виджетом или окно выбора открыто (меню под ним мышь не видит).
    pub fn mouse_move(&mut self, x: i32, y: i32) -> bool {
        self.hover = self.hit(x, y);
        self.picker.is_some()
            || self.hover != Hit::None
            || inside(self.panel_rect(), x, y) && self.off == 0
    }

    /// Нажатие: `true` — съедено. Нажатие мимо поля в работе принимает имя.
    pub fn mouse_down(&mut self, x: i32, y: i32) -> bool {
        let h = self.hit(x, y);
        if self.edit.is_some() && h != Hit::Field {
            self.commit();
        }
        self.down = h;
        self.picker.is_some() || h != Hit::None || inside(self.panel_rect(), x, y) && self.off == 0
    }

    /// Отпускание: действие, если отпущено на том же, на чём нажато. `true` — съедено.
    pub fn mouse_up(&mut self, x: i32, y: i32, now: Instant) -> bool {
        let was = std::mem::replace(&mut self.down, Hit::None);
        let h = self.hit(x, y);
        let eaten = self.picker.is_some() || was != Hit::None;
        if was != h {
            return eaten;
        }
        match h {
            Hit::Tab => self.toggle(now),
            Hit::Portrait => self.open_picker(),
            Hit::Field if self.edit.is_none() => {
                let caret = self.prof.name.chars().count();
                self.edit = Some(Edit {
                    text: self.prof.name.clone(),
                    caret,
                });
                self.born = Instant::now();
            }
            Hit::Tile(race, face) => {
                self.prof.race = race;
                self.prof.face = face;
                profile::update(|p| (p.race, p.face) = (race, face));
                self.drop_tex("portrait");
                self.picker = None;
            }
            Hit::Close | Hit::Outside => self.picker = None,
            _ => {}
        }
        eaten
    }

    fn open_picker(&mut self) {
        let tile = self.atlas.size("Tile").unwrap_or((62, 64));
        let head = self.atlas.size("Header").map_or(22, |s| s.1 as i32);
        let close = match self.close_img {
            Some((w, h)) => (
                (w as f32 * CLOSE_K).round() as i32,
                (h as f32 * CLOSE_K).round() as i32,
            ),
            None => self
                .atlas
                .size("Button")
                .map_or((36, 30), |(w, h)| (w as i32, h as i32)),
        };
        self.picker = Some(pick_layout(
            self.screen,
            self.faces,
            (tile.0 as i32, tile.1 as i32),
            head,
            close,
            self.window_inner(),
        ));
        self.hover = Hit::Window;
    }

    fn toggle(&mut self, now: Instant) {
        self.off_from = self.off;
        self.slide_at = Some(now);
        self.prof.folded = !self.prof.folded;
        self.edit = None;
        profile::update(|p| p.folded = self.prof.folded);
    }

    /// Принять имя из поля (пустое — прежнее).
    fn commit(&mut self) {
        let Some(e) = self.edit.take() else {
            return;
        };
        let n = profile::clean_name(&e.text);
        if !n.is_empty() && n != self.prof.name {
            self.prof.name = n;
            profile::update(|p| p.name.clone_from(&self.prof.name));
        }
    }

    /// Клавиша: `true` — съедена (ввод имени или окно выбора).
    pub fn key(&mut self, code: &str, text: &str, shift: bool) -> bool {
        if self.picker.is_some() {
            if code == "Escape" {
                self.picker = None;
            }
            return true;
        }
        let Some(e) = self.edit.as_mut() else {
            return false;
        };
        match code {
            "Enter" | "NumpadEnter" => self.commit(),
            "Escape" => self.edit = None,
            _ => {
                if !edit::key(&mut e.text, &mut e.caret, code, shift) {
                    for c in text.chars().filter_map(profile::name_char) {
                        edit::insert(&mut e.text, &mut e.caret, c, profile::NAME_MAX);
                    }
                }
                self.born = Instant::now();
            }
        }
        true
    }

    fn drop_tex(&mut self, key: &str) {
        self.tex.remove(key);
    }

    /// Текстура по ключу: нет — собрать `make` (нет картинки — `None`).
    fn tex_of(
        tex: &mut BTreeMap<String, Tex>,
        gfx: &mut Gfx,
        key: &str,
        make: impl FnOnce() -> Option<Rgba>,
    ) -> Option<Tex> {
        if let Some(&t) = tex.get(key) {
            return Some(t);
        }
        let im = make()?;
        let t = (gfx.upload(&im), (im.w, im.h));
        tex.insert(key.to_string(), t);
        Some(t)
    }

    fn part_tex(&mut self, gfx: &mut Gfx, base: &str, st: State, mirror: bool) -> Option<Tex> {
        let key = format!("{base}:{st:?}:{mirror}");
        let atlas = &self.atlas;
        Self::tex_of(&mut self.tex, gfx, &key, || {
            let mut im = atlas.piece(base, st)?;
            if mirror {
                im = imageops::flip_horizontal(&im);
            }
            Some(to_rgba(im))
        })
    }

    fn nine_tex(&mut self, gfx: &mut Gfx, base: &str, st: State, w: u32, h: u32) -> Option<Tex> {
        let key = format!("{base}:{st:?}:{w}x{h}");
        let atlas = &self.atlas;
        Self::tex_of(&mut self.tex, gfx, &key, || {
            let im = atlas.piece(base, st)?;
            Some(to_rgba(nine(
                &im,
                atlas.lay.four(&format!("{base}Nine")),
                w,
                h,
            )))
        })
    }

    /// Окно выбора: девять частей, узоры боковых краёв как нарисованы (тянутся только гладкие отрезки краёв
    /// `WindowStretch`, ширина краёв — `WindowInner`); с крестиком игры размера `close` угол подрезан по нему.
    fn window_tex(
        &mut self,
        gfx: &mut Gfx,
        res: &Res,
        w: u32,
        h: u32,
        close: (u32, u32),
    ) -> Option<Tex> {
        let carve = self.close_img.is_some();
        let key = format!("Window:{w}x{h}:{carve}:{}x{}", close.0, close.1);
        let atlas = &self.atlas;
        Self::tex_of(&mut self.tex, gfx, &key, || {
            let im = atlas.piece("Window", State::Normal)?;
            let z = atlas.lay.four("WindowStretch");
            let side = atlas.lay.four("WindowInner");
            let mut out = nine_sides(
                &im,
                atlas.lay.four("WindowNine"),
                w,
                h,
                [side[0], side[2]],
                &[(z[0], z[1]), (z[2], z[3])],
            );
            if carve
                && let Some(c) = res.rgba(&format!("{CLOSE_IMG}N"))
                && let Some(c) = RgbaImage::from_raw(c.w, c.h, c.px)
            {
                let m = imageops::resize(&c, close.0, close.1, imageops::FilterType::Triangle);
                carve_corner(&mut out, &m);
            }
            Some(to_rgba(out))
        })
    }

    fn text_tex(&mut self, gfx: &mut Gfx, key: &str, s: &str, px: f32, bold: bool) -> Option<Tex> {
        let fonts = self.fonts.as_ref()?;
        Self::tex_of(&mut self.tex, gfx, key, || {
            Some(fonts.render(s, px, bold).0)
        })
    }

    fn face_tex(
        &mut self,
        gfx: &mut Gfx,
        res: &Res,
        race: usize,
        face: usize,
        hole: &str,
        base: &str,
    ) -> Option<Tex> {
        let (fw, fh) = self.atlas.size(base)?;
        let [l, t, r, b] = self.atlas.lay.four(hole);
        let (w, h) = (fw.saturating_sub(l + r), fh.saturating_sub(t + b));
        let key = format!("face:{race}:{face}:{w}x{h}");
        Self::tex_of(&mut self.tex, gfx, &key, || {
            let im = res.rgba(&profile::face_key(race, face))?;
            fit_face(&im, w, h).map(to_rgba)
        })
    }

    fn state_of(&self, hit: Hit) -> State {
        if self.down == hit && self.hover == hit {
            State::Down
        } else if self.hover == hit {
            State::Hover
        } else {
            State::Normal
        }
    }

    /// Сдвиг на этом кадре: задвигание 180 мс, плавно (как у табло).
    fn slide(&mut self, now: Instant) {
        let to = if self.prof.folded {
            self.folded_off()
        } else {
            0
        };
        let dt = self
            .slide_at
            .map_or(SLIDE_MS, |t| now.duration_since(t).as_secs_f32() * 1000.0);
        self.off = if dt >= SLIDE_MS {
            self.slide_at = None;
            to
        } else {
            let t = dt / SLIDE_MS;
            let t = t * t * (3.0 - 2.0 * t);
            self.off_from + ((to - self.off_from) as f32 * t) as i32
        };
    }

    pub(super) fn moving(&self) -> bool {
        self.slide_at.is_some() || self.edit.is_some() || self.picker.is_some()
    }

    /// Кадр: виджет и, если открыто, окно выбора.
    pub fn draw(&mut self, res: &Res, gfx: &mut Gfx, now: Instant, out: &mut Vec<Draw>) {
        let (sw, sh) = gfx.size();
        let screen = (sw as i32, sh as i32);
        if screen != self.screen {
            self.screen = screen;
            if self.picker.is_some() {
                self.open_picker();
            }
        }
        self.slide(now);
        self.draw_badge(res, gfx, out);
        if self.picker.is_some() {
            self.draw_picker(res, gfx, out);
        }
    }

    /// Бирюзовая кнопка в прямоугольнике `r` (состояние — по `hit`) со значком `icon` посередине.
    fn draw_button(
        &mut self,
        gfx: &mut Gfx,
        r: (i32, i32, i32, i32),
        hit: Hit,
        icon: &str,
        out: &mut Vec<Draw>,
    ) {
        let st = self.state_of(hit);
        let base = match st {
            State::Hover => "ButtonHover",
            State::Down => "ButtonDown",
            _ => "Button",
        };
        if let Some((tx, _)) = self.part_tex(gfx, base, State::Normal, false) {
            out.push(sprite(
                tx, r.0 as f32, r.1 as f32, r.2 as f32, r.3 as f32, WHITE, WHOLE,
            ));
        }
        if let Some((tx, (w, h))) = self.part_tex(gfx, icon, State::Normal, false) {
            let k = (r.3 as f32 * ICON_K / h as f32).min(r.2 as f32 * ICON_K / w as f32);
            let (dw, dh) = (w as f32 * k, h as f32 * k);
            let push = if st == State::Down { 1.0 } else { 0.0 };
            out.push(sprite(
                tx,
                r.0 as f32 + (r.2 as f32 - dw) / 2.0 + push,
                r.1 as f32 + (r.3 as f32 - dh) / 2.0 + push,
                dw,
                dh,
                C_ICON,
                WHOLE,
            ));
        }
    }

    fn draw_badge(&mut self, res: &Res, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let off = self.off as f32;
        let ph = self.panel_h() as u32;
        let pw = self.panel_w() as u32;
        if let Some((t, (w, h))) = self.nine_tex(gfx, "Panel", State::Normal, pw, ph) {
            out.push(sprite(
                t,
                X0 as f32 - off,
                Y0 as f32,
                w as f32,
                h as f32,
                WHITE,
                WHOLE,
            ));
        }
        // Язычок, стрелка — куда поедет виджет.
        let tr = self.tab_rect();
        let st = self.state_of(Hit::Tab);
        let base = match st {
            State::Hover => "TabHover",
            State::Down => "TabDown",
            _ => "Tab",
        };
        if let Some((tx, _)) = self.part_tex(gfx, base, State::Normal, false) {
            out.push(sprite(
                tx,
                tr.0 as f32,
                tr.1 as f32,
                tr.2 as f32,
                tr.3 as f32,
                WHITE,
                WHOLE,
            ));
        }
        let icon = if self.prof.folded {
            "IconRight"
        } else {
            "IconLeft"
        };
        if let Some((tx, (w, h))) = self.part_tex(gfx, icon, State::Normal, false) {
            let k = (tr.2 as f32 * 0.6 / w as f32).min(tr.3 as f32 * 0.4 / h as f32);
            let (dw, dh) = (w as f32 * k, h as f32 * k);
            let push = if st == State::Down { 1.0 } else { 0.0 };
            out.push(sprite(
                tx,
                tr.0 as f32 + (tr.2 as f32 - dw) / 2.0 + push,
                tr.1 as f32 + (tr.3 as f32 - dh) / 2.0 + push,
                dw,
                dh,
                C_ICON,
                WHOLE,
            ));
        }
        // Портрет под рамкой, в её прозрачной середине.
        let fr = self.frame_rect();
        let [l, t, ..] = self.atlas.lay.four("PortraitHole");
        let (race, face) = (self.prof.race, self.prof.face);
        if let Some((tx, (w, h))) = self.face_tex(gfx, res, race, face, "PortraitHole", "Portrait")
        {
            out.push(sprite(
                tx,
                (fr.0 + l as i32) as f32,
                (fr.1 + t as i32) as f32,
                w as f32,
                h as f32,
                WHITE,
                WHOLE,
            ));
        }
        let st = self.state_of(Hit::Portrait);
        if let Some((tx, (w, h))) = self.part_tex(gfx, "Portrait", st, false) {
            out.push(sprite(
                tx,
                fr.0 as f32,
                fr.1 as f32,
                w as f32,
                h as f32,
                WHITE,
                WHOLE,
            ));
        }
        // Имя: подсветка под мышью и при вводе, своей рамки нет.
        let nr = self.name_rect();
        let glow = if self.edit.is_some() {
            Some(State::Down)
        } else if self.hover == Hit::Field {
            Some(State::Hover)
        } else {
            None
        };
        if let Some(st) = glow
            && let Some((tx, (w, h))) = self.nine_tex(gfx, "Name", st, nr.2 as u32, nr.3 as u32)
        {
            out.push(sprite(
                tx,
                nr.0 as f32,
                nr.1 as f32,
                w as f32,
                h as f32,
                WHITE,
                WHOLE,
            ));
        }
        // Карандаш — значок на плите имени: под мышью и при вводе ярче.
        let pr = self.pen_rect();
        if let Some((tx, (w, h))) = self.part_tex(gfx, "IconEdit", State::Normal, false) {
            let a = if self.edit.is_some() || self.hover == Hit::Field {
                1.0
            } else {
                0.7
            };
            out.push(sprite(
                tx,
                pr.0 as f32,
                pr.1 as f32,
                w as f32,
                h as f32,
                [C_HEAD[0], C_HEAD[1], C_HEAD[2], a],
                WHOLE,
            ));
        }
        let (text, caret) = match &self.edit {
            Some(e) => (e.text.clone(), Some(e.caret)),
            None => (self.prof.name.clone(), None),
        };
        if caret.is_some() {
            out.push(sprite(
                gfx.white,
                nr.0 as f32,
                nr.1 as f32,
                nr.2 as f32,
                nr.3 as f32,
                [0.01, 0.08, 0.13, 0.78],
                WHOLE,
            ));
        }
        let inner = nr.2 - 8;
        // При вводе и без него размер букв разный: конец ввода подбирает его заново.
        let shown = (text.clone(), caret.is_some());
        if self.name_shown.as_ref() != Some(&shown) {
            self.drop_tex("name");
            self.name_shown = Some(shown);
            // Длинное имя, пока не правится, — мельче, чтобы влезло целиком.
            let mut px = NAME_PX;
            if caret.is_none()
                && let Some(f) = self.fonts.as_ref()
            {
                while px > NAME_MIN_PX && f.render(&text, px, true).0.w as i32 > inner {
                    px -= 1.0;
                }
            }
            self.name_px = px;
            self.name_adv = self
                .fonts
                .as_ref()
                .map(|f| f.render(&text, px, true).1)
                .unwrap_or_default();
        }
        let px = self.name_px;
        if let Some((tx, (w, h))) = self.text_tex(gfx, "name", &text, px, true) {
            // Влезает — по середине; длинное — видна часть до каретки (ввод) или начало.
            let caret_x: i32 = caret.map_or(0, |k| self.name_adv.iter().take(k).sum());
            let skip = if w as i32 > inner && caret.is_some() {
                (caret_x + 4 - inner).clamp(0, w as i32 - inner)
            } else {
                0
            };
            let vis = (w as i32).min(inner).max(1);
            let (u0, u1) = (skip as f32 / w as f32, (skip + vis) as f32 / w as f32);
            let (x, y) = (nr.0 + (nr.2 - vis) / 2, nr.1 + (nr.3 - h as i32) / 2);
            let c = [C_NAME[0], C_NAME[1], C_NAME[2], 1.0];
            out.push(sprite(
                tx,
                x as f32,
                y as f32,
                vis as f32,
                h as f32,
                c,
                [u0, 0.0, u1, 1.0],
            ));
            if caret.is_some() && edit::blink_on(self.born.elapsed().as_millis() as u64) {
                let cx = x + 1 + caret_x - skip;
                out.push(sprite(
                    gfx.white,
                    cx as f32,
                    (y + 3) as f32,
                    1.0,
                    (h as i32 - 5).max(4) as f32,
                    [C_NAME[0], C_NAME[1], C_NAME[2], 1.0],
                    WHOLE,
                ));
            }
        }
    }

    fn draw_picker(&mut self, res: &Res, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let Some(p) = self.picker.clone() else {
            return;
        };
        let (sw, sh) = (self.screen.0 as f32, self.screen.1 as f32);
        out.push(sprite(
            gfx.white,
            0.0,
            0.0,
            sw,
            sh,
            [0.0, 0.0, 0.0, 0.55],
            WHOLE,
        ));
        let (wx, wy, ww, wh) = p.win;
        let close = (p.close.2 as u32, p.close.3 as u32);
        if let Some((t, _)) = self.window_tex(gfx, res, ww as u32, wh as u32, close) {
            out.push(sprite(
                t, wx as f32, wy as f32, ww as f32, wh as f32, WHITE, WHOLE,
            ));
        }
        if let Some((t, (w, h))) = self.text_tex(gfx, "title", TITLE, TITLE_PX, true) {
            let x = wx + (ww - w as i32) / 2;
            let c = [C_NAME[0], C_NAME[1], C_NAME[2], 1.0];
            let y = wy + self.title_mid() - h as i32 / 2;
            out.push(sprite(t, x as f32, y as f32, w as f32, h as f32, c, WHOLE));
        }
        if self.close_img.is_some() {
            let suffix = match self.state_of(Hit::Close) {
                State::Hover => "A",
                State::Down => "D",
                _ => "N",
            };
            let key = format!("{CLOSE_IMG}{suffix}");
            let (cw, ch) = close;
            let tex = Self::tex_of(&mut self.tex, gfx, &format!("game:{key}:{cw}x{ch}"), || {
                let c = res
                    .rgba(&key)
                    .or_else(|| res.rgba(&format!("{CLOSE_IMG}N")))?;
                let im = RgbaImage::from_raw(c.w, c.h, c.px)?;
                Some(to_rgba(imageops::resize(
                    &im,
                    cw,
                    ch,
                    imageops::FilterType::Triangle,
                )))
            });
            if let Some((t, _)) = tex {
                let r = p.close;
                out.push(sprite(
                    t, r.0 as f32, r.1 as f32, r.2 as f32, r.3 as f32, WHITE, WHOLE,
                ));
            }
        } else {
            self.draw_button(gfx, p.close, Hit::Close, "IconClose", out);
        }
        let head_h = self.atlas.size("Header").map_or(22, |s| s.1);
        for &(race, x, y, w) in &p.heads {
            if let Some((t, _)) = self.nine_tex(gfx, "Header", State::Normal, w as u32, head_h) {
                out.push(sprite(
                    t,
                    x as f32,
                    y as f32,
                    w as f32,
                    head_h as f32,
                    WHITE,
                    WHOLE,
                ));
            }
            let label = self.races[race].clone();
            // Название — сразу за левым концом полосы (там огонёк), не на нём.
            let lx = match self.atlas.lay.four("HeaderNine")[0] as i32 {
                0 => 30,
                cap => cap + 3,
            };
            if let Some((t, (tw, th))) =
                self.text_tex(gfx, &format!("race:{race}"), &label, HEAD_PX, true)
            {
                let c = [C_HEAD[0], C_HEAD[1], C_HEAD[2], 1.0];
                let ty = y + (head_h as i32 - th as i32) / 2;
                out.push(sprite(
                    t,
                    (x + lx) as f32,
                    ty as f32,
                    tw as f32,
                    th as f32,
                    c,
                    WHOLE,
                ));
            }
        }
        let [l, t, r, b] = self.atlas.lay.four("TileHole");
        let (tw, th) = p.tile;
        let base = self.atlas.size("Tile").unwrap_or((62, 64));
        let k = tw as f32 / base.0 as f32;
        for &(race, face, x, y) in &p.tiles {
            if let Some((tx, _)) = self.face_tex(gfx, res, race, face, "TileHole", "Tile") {
                let (fx, fy) = (x as f32 + l as f32 * k, y as f32 + t as f32 * k);
                let (fw, fh) = (
                    tw as f32 - (l + r) as f32 * k,
                    th as f32 - (t + b) as f32 * k,
                );
                out.push(sprite(tx, fx, fy, fw, fh, WHITE, WHOLE));
            }
            let mine = race == self.prof.race && face == self.prof.face;
            let st = if mine {
                State::Down
            } else if self.hover == Hit::Tile(race, face) {
                State::Hover
            } else {
                State::Normal
            };
            if let Some((tx, _)) = self.part_tex(gfx, "Tile", st, false) {
                out.push(sprite(
                    tx, x as f32, y as f32, tw as f32, th as f32, WHITE, WHOLE,
                ));
            }
        }
    }
}

/// Место портрета в строке лобби аркады и квеста (строка 37 высотой): размер и отступ слева, где начинается текст.
pub const ROW_FACE: (i32, i32) = (30, 33);
pub const ROW_FACE_X: i32 = 8;
pub const ROW_FACE_TEXT_X: i32 = 46;

/// Портреты игроков в строках лобби аркады и квеста: узлы картинок с кодом портрета, текстура — одна на код
/// (картинка игры `Bm.Captain.2<раса><n>i`, верх портрета, уменьшенный до места).
#[derive(Default)]
pub struct RowFaces {
    tex: BTreeMap<String, Option<Tex>>,
    nodes: Vec<(crate::forms::NodeId, String)>,
}

impl RowFaces {
    /// Строки собираются заново — прежние узлы забыть.
    pub fn clear(&mut self) {
        self.nodes.clear();
    }

    /// Портрет `code` слева в строке `row` высотой `row_h`; чужой код — без картинки.
    pub fn add(
        &mut self,
        form: &mut crate::forms::Form,
        row: crate::forms::NodeId,
        row_h: i32,
        code: &str,
    ) {
        if profile::parse_face(code).is_none() {
            return;
        }
        let (w, h) = ROW_FACE;
        let id = form.add_child(
            row,
            crate::forms::Kind::GraphBuf,
            crate::forms::Rect::new(ROW_FACE_X, (row_h - h) / 2, w, h),
            8.0,
        );
        self.nodes.push((id, code.to_string()));
    }

    /// Текстуры узлам (каждый кадр: новые коды — с диска один раз).
    pub fn upload(&mut self, form: &mut crate::forms::Form, res: &Res, gfx: &mut Gfx) {
        let (w, h) = ROW_FACE;
        for (id, code) in &self.nodes {
            let t = *self.tex.entry(code.clone()).or_insert_with(|| {
                let im = res.rgba(&profile::face_key_of(code)?)?;
                let small = to_rgba(fit_face(&im, w as u32, h as u32)?);
                Some((gfx.upload(&small), (small.w, small.h)))
            });
            if let Some(n) = form.nodes.get_mut(*id) {
                n.buf = t;
            }
        }
    }
}
