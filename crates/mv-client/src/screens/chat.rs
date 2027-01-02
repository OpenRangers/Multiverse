use image::{RgbaImage, imageops};
use mv_media::Rgba;
use std::collections::VecDeque;
use std::time::Instant;

/// Встроенные раскладка и атлас.
pub const DEFAULT_CFG: &str = include_str!("../../data/chat/MvChat.txt");
pub const DEFAULT_ATLAS: &[u8] = include_bytes!("../../data/chat/ChatAtlas.png");
/// Путь раскладки в пакетах (атлас — ключ `Atlas` раскладки).
pub const CFG_PATH: &str = "CFG\\MvChat.txt";
/// Сколько строк видно в обычном окне; кнопка над ними — маленькое окно раскладки.
const SHOWN: i32 = 20;
/// Предел строки ввода, знаков (сервер режет так же, `mv_proto::CHAT_MAX`).
pub const INPUT_MAX: usize = mv_proto::CHAT_MAX;

type Img = RgbaImage;
type Part = (u32, u32, u32, u32);

/// Раскладка окна (`MvChat.txt`).
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub atlas: String,
    pub panel: Part,
    pub panel_nine: [u32; 4],
    pub button: Part,
    /// Кнопка под мышью и нажатая; нет — та же картинка светлее и темнее.
    pub button_hover: Option<Part>,
    pub button_down: Option<Part>,
    /// Гнездо кнопки на нижней панели (рисуется под ней).
    pub socket: Option<Part>,
    /// Места кнопки и гнезда: x от левого края, y — от низа экрана до их верхнего края.
    pub button_at: (i32, i32),
    pub socket_at: (i32, i32),
    pub send: Part,
    /// Крестик закрытия окна, под мышью; место — от правого и
    /// нижнего края окна до левого верхнего угла крестика. Нет картинки — крестика нет.
    pub close: Option<Part>,
    pub close_hover: Option<Part>,
    pub close_at: (i32, i32),
    pub input: Part,
    pub input_nine: [u32; 4],
    pub left: i32,
    pub bottom: i32,
    pub width: i32,
    pub height: i32,
    /// Поля внутри окна: по бокам, сверху (до строк), снизу (до поля ввода).
    pub pad: i32,
    pub pad_top: i32,
    pub pad_bottom: i32,
    pub input_h: i32,
    /// Отступ текста в поле ввода от его левого торца.
    pub input_text: i32,
    /// Тень под буквами (на светлом стекле — без неё).
    pub shadow: bool,
    pub lines: usize,
    pub c_name: u32,
    pub c_mine: u32,
    pub c_text: u32,
    pub c_sys: u32,
    pub c_input: u32,
    pub c_link: u32,
    pub font_px: f32,
}

fn nums(v: &str) -> Vec<u32> {
    v.split(',')
        .filter_map(|s| s.trim().parse::<u32>().ok())
        .collect()
}

impl Layout {
    /// Разбор `Ключ=Значение` (`;` — примечание); неизвестное и битое — из встроенной раскладки.
    pub fn parse(text: &str) -> Self {
        let mut l = if std::ptr::eq(text, DEFAULT_CFG) {
            Self::bare()
        } else {
            Self::parse(DEFAULT_CFG)
        };
        for raw in text.lines() {
            let line = raw.split(';').next().unwrap_or("").trim();
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            let n = nums(v);
            let part = || (n.len() == 4).then(|| (n[0], n[1], n[2], n[3]));
            let four = || (n.len() == 4).then(|| [n[0], n[1], n[2], n[3]]);
            let int = || v.parse::<i32>().ok();
            let rgb = || u32::from_str_radix(v.trim_start_matches('#'), 16).ok();
            match k {
                "Atlas" => l.atlas = v.to_string(),
                "Panel" => l.panel = part().unwrap_or(l.panel),
                "PanelNine" => l.panel_nine = four().unwrap_or(l.panel_nine),
                "Button" => l.button = part().unwrap_or(l.button),
                "ButtonHover" => l.button_hover = part().or(l.button_hover),
                "ButtonDown" => l.button_down = part().or(l.button_down),
                "Socket" => l.socket = part().or(l.socket),
                "ButtonPos" if n.len() == 2 => l.button_at = (n[0] as i32, n[1] as i32),
                "SocketPos" if n.len() == 2 => l.socket_at = (n[0] as i32, n[1] as i32),
                "Send" => l.send = part().unwrap_or(l.send),
                "Close" => l.close = part().or(l.close),
                "CloseHover" => l.close_hover = part().or(l.close_hover),
                "ClosePos" if n.len() == 2 => l.close_at = (n[0] as i32, n[1] as i32),
                "Input" => l.input = part().unwrap_or(l.input),
                "InputNine" => l.input_nine = four().unwrap_or(l.input_nine),
                "Left" => l.left = int().unwrap_or(l.left),
                "Bottom" => l.bottom = int().unwrap_or(l.bottom),
                "Width" => l.width = int().unwrap_or(l.width).max(160),
                "Height" => l.height = int().unwrap_or(l.height).max(80),
                "Pad" | "PadSide" => l.pad = int().unwrap_or(l.pad),
                "PadTop" => l.pad_top = int().unwrap_or(l.pad_top),
                "PadBottom" => l.pad_bottom = int().unwrap_or(l.pad_bottom),
                "Shadow" => l.shadow = int().map_or(l.shadow, |v| v != 0),
                "InputH" => l.input_h = int().unwrap_or(l.input_h).max(12),
                "InputText" => l.input_text = int().unwrap_or(l.input_text).max(0),
                "Lines" => l.lines = int().map_or(l.lines, |n| n.clamp(1, 500) as usize),
                "ColorName" => l.c_name = rgb().unwrap_or(l.c_name),
                "ColorMine" => l.c_mine = rgb().unwrap_or(l.c_mine),
                "ColorText" => l.c_text = rgb().unwrap_or(l.c_text),
                "ColorSys" => l.c_sys = rgb().unwrap_or(l.c_sys),
                "ColorInput" => l.c_input = rgb().unwrap_or(l.c_input),
                "ColorLink" => l.c_link = rgb().unwrap_or(l.c_link),
                "FontSize" => {
                    l.font_px = v.parse::<f32>().map_or(l.font_px, |f| f.clamp(8.0, 32.0))
                }
                _ => {}
            }
        }
        l
    }

    /// Запас на случай, если и встроенная раскладка без ключа.
    fn bare() -> Self {
        Self {
            atlas: "DATA\\Multiverse\\ChatAtlas.png".into(),
            panel: (0, 0, 160, 96),
            panel_nine: [20; 4],
            button: (160, 0, 40, 40),
            button_hover: None,
            button_down: None,
            socket: None,
            button_at: (8, 124),
            socket_at: (0, 0),
            send: (200, 0, 28, 28),
            close: None,
            close_hover: None,
            close_at: (34, 32),
            input: (160, 44, 92, 26),
            input_nine: [14, 0, 14, 0],
            left: 8,
            bottom: 84,
            width: 440,
            height: 210,
            pad: 14,
            pad_top: 14,
            pad_bottom: 14,
            input_h: 26,
            input_text: 10,
            shadow: true,
            lines: 60,
            c_name: 0xF4D35E,
            c_mine: 0x7FE0FF,
            c_text: 0xD8E8F0,
            c_sys: 0x8FA3B5,
            c_input: 0xFFFFFF,
            c_link: 0x5FD7FF,
            font_px: 13.0,
        }
    }
}

/// Строка чата.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub name: String,
    pub text: String,
    /// Своя строка — имя другим цветом.
    pub mine: bool,
    /// Служебная (без имени, серым).
    pub sys: bool,
    /// Ссылки на предметы: имя (как в тексте между скобками) и запись предмета — по порядку в тексте.
    pub links: Vec<(String, mv_proto::ItemInfo)>,
}

/// Что сделал щелчок или клавиша.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Opened,
    Closed,
    /// Строка и ссылки на предметы в ней.
    Send(String, Vec<mv_proto::ItemInfo>),
}

/// Прямоугольник экрана: x, y, ширина, высота.
pub type Rect = (i32, i32, i32, i32);

fn inside(r: Rect, x: i32, y: i32) -> bool {
    x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3
}

/// Места частей на экране `sw × sh`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geom {
    pub button: Rect,
    pub socket: Option<Rect>,
    pub panel: Rect,
    pub input: Rect,
    pub send: Rect,
    /// Крестик закрытия (есть картинка — [`Layout::close`]).
    pub close: Option<Rect>,
    /// Поле строк (внутри окна).
    pub text: Rect,
}

impl Layout {
    fn line_h(&self) -> i32 {
        (self.font_px * 1.35).ceil() as i32
    }

    pub fn geom(&self, _sw: i32, sh: i32) -> Geom {
        let (bw, bh) = (self.button.2 as i32, self.button.3 as i32);
        let button = (self.button_at.0, sh - self.button_at.1, bw, bh);
        let socket = self.socket.map(|s| {
            (
                self.socket_at.0,
                sh - self.socket_at.1,
                s.2 as i32,
                s.3 as i32,
            )
        });
        let panel = (
            self.left,
            sh - self.bottom - self.height,
            self.width,
            self.height,
        );
        let (sdw, sdh) = (self.send.2 as i32, self.send.3 as i32);
        let iy = panel.1 + panel.3 - self.pad_bottom - self.input_h;
        let send = (
            panel.0 + panel.2 - self.pad - sdw,
            iy + (self.input_h - sdh) / 2,
            sdw,
            sdh,
        );
        let input = (
            panel.0 + self.pad,
            iy,
            send.0 - 6 - (panel.0 + self.pad),
            self.input_h,
        );
        let text = (
            panel.0 + self.pad,
            panel.1 + self.pad_top,
            panel.2 - 2 * self.pad,
            iy - 4 - (panel.1 + self.pad_top),
        );
        let close = self.close.map(|c| {
            (
                panel.0 + panel.2 - self.close_at.0,
                panel.1 + panel.3 - self.close_at.1,
                c.2 as i32,
                c.3 as i32,
            )
        });
        Geom {
            button,
            socket,
            panel,
            input,
            send,
            close,
            text,
        }
    }
}

pub(crate) fn crop(im: &Img, p: Part) -> Img {
    let x1 = (p.0 + p.2).min(im.width());
    let y1 = (p.1 + p.3).min(im.height());
    let (x0, y0) = (p.0.min(x1), p.1.min(y1));
    imageops::crop_imm(im, x0, y0, (x1 - x0).max(1), (y1 - y0).max(1)).to_image()
}

/// Девять частей: углы как есть, края и середина растянуты.
pub(crate) fn nine(src: &Img, n: [u32; 4], w: u32, h: u32) -> Img {
    let (sw, sh) = src.dimensions();
    let [l, t, r, b] = n;
    let (l, r) = (l.min(sw / 2), r.min(sw / 2));
    let (t, b) = (t.min(sh / 2), b.min(sh / 2));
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
                let piece = imageops::resize(&piece, dw, dh, imageops::FilterType::Triangle);
                imageops::overlay(&mut out, &piece, i64::from(dx), i64::from(dy));
            }
        }
    }
    out
}

/// Наложение «поверх», прямая альфа.
pub(crate) fn over(im: &mut Img, x: i32, y: i32, c: [u8; 3], a: f32) {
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

pub(crate) fn blit(dst: &mut Img, src: &Img, x: i32, y: i32, mul: f32) {
    for (sx, sy, p) in src.enumerate_pixels() {
        if p[3] > 0 {
            let c = [p[0], p[1], p[2]].map(|v| (f32::from(v) * mul).min(255.0) as u8);
            over(
                dst,
                x + sx as i32,
                y + sy as i32,
                c,
                f32::from(p[3]) / 255.0,
            );
        }
    }
}

pub(crate) fn rgb3(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

/// Отрезок строки для показа: текст, цвет и ссылка (строка окна, номер ссылки в ней).
type Span = (String, u32, Option<(usize, usize)>);

/// Разбить текст строки на слова: ссылки `[имя]` по порядку `links` — своим цветом.
fn words(
    text: &str,
    links: &[(String, mv_proto::ItemInfo)],
    tc: u32,
    lc: u32,
    line: usize,
) -> Vec<Span> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut k = 0;
    while !rest.is_empty() {
        let next = links.get(k).and_then(|(name, _)| {
            let tok = format!("[{name}]");
            rest.find(&tok).map(|at| (at, tok))
        });
        let (plain, link) = match next {
            Some((at, tok)) => (&rest[..at], Some((tok, at))),
            None => (rest, None),
        };
        out.extend(
            plain
                .split(' ')
                .filter(|w| !w.is_empty())
                .map(|w| (w.to_string(), tc, None)),
        );
        match link {
            Some((tok, at)) => {
                out.extend(
                    tok.split(' ')
                        .filter(|w| !w.is_empty())
                        .map(|w| (w.to_string(), lc, Some((line, k)))),
                );
                rest = &rest[at + tok.len()..];
                k += 1;
            }
            None => break,
        }
    }
    out
}

/// Окно чата.
pub struct Chat {
    pub lay: Layout,
    atlas: Option<Img>,
    /// Плашка кнопки: щелчок — по её непрозрачным точкам.
    mask: Option<Img>,
    font: Option<fontdue::Font>,
    loaded: bool,
    /// Хост разрешил чат.
    pub on: bool,
    /// Окно нарисовано на этом кадре (иначе мышь и клавиши его не видят).
    pub shown: bool,
    pub open: bool,
    /// Ввод: клавиатура — окну.
    pub focus: bool,
    pub input: String,
    /// Каретка — номер знака строки ввода; начало выделения (другой конец — каретка); первый показанный знак и место
    /// строки ввода на картинке (`x` начала текста) — для щелчка по полю.
    pos: usize,
    sel: Option<usize>,
    first: usize,
    input_x: i32,
    lines: VecDeque<Line>,
    pub unread: u32,
    /// Сдвиг листания, видимых строк вверх от последней.
    scroll: usize,
    scroll_limit: usize,
    wrap_width: i32,
    large: bool,
    in_quest: bool,
    /// Предметов вокруг нет (комната квеста из меню): подсказка поля — без ссылок.
    pub no_items: bool,
    clip: Option<Rect>,
    hov: Option<u8>,
    down: Option<u8>,
    /// Ссылки, вставленные в поле ввода: имя и запись предмета.
    pending: Vec<(std::ops::Range<usize>, mv_proto::ItemInfo)>,
    /// Слова-ссылки на последней картинке: рамка на экране, строка окна, номер ссылки.
    link_hits: Vec<(Rect, Option<usize>, usize)>,
    /// Ссылка под мышью: рамка слова на экране, строка окна, номер ссылки.
    hover_link: Option<(Rect, Option<usize>, usize)>,
    img: Img,
    built: Option<(u64, i32, i32)>,
    caret_at: Instant,
    rev: u64,
}

impl Default for Chat {
    fn default() -> Self {
        Self::new()
    }
}

/// Части под мышью: 0 — кнопка, 1 — отправка, 2 — поле ввода, 3 — окно, 4 — крестик.
const P_BUTTON: u8 = 0;
const P_SEND: u8 = 1;
const P_INPUT: u8 = 2;
const P_PANEL: u8 = 3;
const P_CLOSE: u8 = 4;
const P_SIZE: u8 = 5;
const P_SCROLL: u8 = 6;
fn resize_button(g: &Geom) -> Rect {
    (g.panel.0 + g.panel.2 / 2 - 52, g.panel.1 + 30, 104, 20)
}
fn scroll_track(g: &Geom) -> Rect {
    (g.text.0 + g.text.2 - 10, g.text.1, 10, g.text.3)
}

impl Chat {
    pub fn new() -> Self {
        Self {
            lay: Layout::parse(DEFAULT_CFG),
            atlas: None,
            mask: None,
            font: None,
            loaded: false,
            on: true,
            shown: true,
            open: false,
            focus: false,
            input: String::new(),
            pos: 0,
            sel: None,
            first: 0,
            input_x: 0,
            lines: VecDeque::new(),
            unread: 0,
            scroll: 0,
            scroll_limit: 0,
            wrap_width: 0,
            large: true,
            in_quest: false,
            no_items: false,
            clip: None,
            hov: None,
            down: None,
            pending: Vec::new(),
            link_hits: Vec::new(),
            hover_link: None,
            img: RgbaImage::new(1, 1),
            built: None,
            caret_at: Instant::now(),
            rev: 1,
        }
    }

    /// Раскладка и атлас — один раз: из пакетов (`read` по пути), нет — встроенные. `false` — окна нет (нет шрифта).
    pub fn load(&mut self, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> bool {
        if !self.loaded {
            self.loaded = true;
            if let Some(b) = read(CFG_PATH) {
                let text = mv_data::install::decode_text(&b);
                self.lay = Layout::parse(&text);
            }
            let from_pkg = read(&self.lay.atlas)
                .and_then(|b| image::load_from_memory(&b).ok())
                .map(|i| i.to_rgba8());
            self.atlas = from_pkg.or_else(|| {
                image::load_from_memory(DEFAULT_ATLAS)
                    .ok()
                    .map(|i| i.to_rgba8())
            });
            self.mask = self.atlas.as_ref().map(|a| crop(a, self.lay.button));
            self.font = Some(crate::text::regular());
        }
        self.atlas.is_some() && self.font.is_some()
    }

    fn touch(&mut self) {
        self.rev += 1;
    }

    /// Новая строка: закрытое окно считает непрочитанные; листание стоит на месте, если окно пролистано вверх.
    pub fn push(&mut self, line: Line) {
        if (!self.open || self.scroll > 0) && !line.mine {
            self.unread = self.unread.saturating_add(1);
        }
        self.lines.push_back(line);
        if self.scroll > 0 {
            self.scroll += self
                .wrap_from(self.wrap_width.max(1), self.lines.len() - 1)
                .len();
        }
        while self.lines.len() > self.lay.lines.max(1) {
            self.lines.pop_front();
        }
        self.touch();
    }

    /// Вышли из комнаты или вошли в другую: черновик и нажатия остаются в прежней.
    pub fn reset_room(&mut self) {
        self.open = false;
        self.focus = false;
        self.input.clear();
        (self.pos, self.sel, self.first) = (0, None, 0);
        self.pending.clear();
        self.hov = None;
        self.down = None;
        self.link_hits.clear();
        self.hover_link = None;
        self.scroll_limit = 0;
        self.set_log(true, vec![]);
    }

    /// Журнал от сервера (вход в партию): строки заменяются, непрочитанных нет.
    pub fn set_log(&mut self, on: bool, lines: Vec<Line>) {
        self.on = on;
        self.lines = lines.into_iter().collect();
        while self.lines.len() > self.lay.lines.max(1) {
            self.lines.pop_front();
        }
        self.scroll = 0;
        self.unread = 0;
        if !on {
            self.open = false;
            self.focus = false;
        }
        self.touch();
    }

    pub fn toggle(&mut self) -> Act {
        self.open = !self.open;
        self.focus = self.open;
        self.down = None;
        self.scroll = 0;
        self.caret_at = Instant::now();
        if self.open {
            self.unread = 0;
        }
        self.touch();
        if self.open { Act::Opened } else { Act::Closed }
    }

    /// Точка на плашке кнопки: в рамке и, если плашка известна, на её непрозрачной точке (`KindHit = Graph`).
    fn on_button(&self, g: &Geom, x: i32, y: i32) -> bool {
        inside(g.button, x, y)
            && self.mask.as_ref().is_none_or(|m| {
                let (mx, my) = ((x - g.button.0) as u32, (y - g.button.1) as u32);
                mx >= m.width() || my >= m.height() || m.get_pixel(mx, my)[3] > 64
            })
    }

    fn part_at(&self, g: &Geom, x: i32, y: i32) -> Option<u8> {
        if self.on_button(g, x, y) {
            return Some(P_BUTTON);
        }
        if !self.open {
            return None;
        }
        if inside(resize_button(g), x, y) {
            return Some(P_SIZE);
        }
        if self.scroll_limit > 0 && inside(scroll_track(g), x, y) {
            return Some(P_SCROLL);
        }
        if g.close.is_some_and(|c| inside(c, x, y)) {
            Some(P_CLOSE)
        } else if inside(g.send, x, y) {
            Some(P_SEND)
        } else if inside(g.input, x, y) {
            Some(P_INPUT)
        } else if inside(g.panel, x, y) {
            Some(P_PANEL)
        } else {
            None
        }
    }

    /// Курсор: `true` — над окном или кнопкой (игра мышь не видит).
    pub fn hover(&mut self, g: &Geom, x: i32, y: i32) -> bool {
        if !self.on || !self.shown {
            return false;
        }
        if self.down == Some(P_SCROLL) {
            self.seek(g, y);
            return true;
        }
        let h = self.part_at(g, x, y);
        let previous = self.hover_link;
        let selecting = self.down == Some(P_INPUT);
        if selecting {
            let pos = self.input_boundary(g, x);
            if pos != self.pos {
                self.caret_to(pos, true);
                self.caret_at = Instant::now();
                self.touch();
            }
        }
        self.hover_link = if self.open {
            self.link_hits
                .iter()
                .copied()
                .find(|(r, ..)| inside(*r, x, y))
        } else {
            None
        };
        let lit = h.filter(|&p| p == P_BUTTON || p == P_SEND || p == P_CLOSE);
        if lit != self.hov || previous != self.hover_link {
            self.hov = lit;
            self.touch();
        }
        h.is_some() || selecting
    }

    fn input_boundary(&self, g: &Geom, x: i32) -> usize {
        let first = self.first.min(self.input.chars().count());
        let dx = x - g.input.0 - self.input_x;
        if dx < 0 {
            return first.saturating_sub(1);
        }
        let Some(font) = &self.font else { return first };
        let mut best = (dx, first);
        let mut width = 0.0_f32;
        for (i, c) in self.input.chars().enumerate().skip(first) {
            width += font.metrics(c, self.lay.font_px).advance_width;
            let distance = (width.ceil() as i32 - dx).abs();
            if distance < best.0 {
                best = (distance, i + 1);
            }
        }
        best.1
    }

    /// Нажатие: `true` — съедено. По окну — ввод окну, мимо — клавиатура игре.
    pub fn mouse_down(&mut self, g: &Geom, x: i32, y: i32) -> bool {
        if !self.on || !self.shown {
            return false;
        }
        self.down = self.part_at(g, x, y);
        if self.down == Some(P_SCROLL) {
            self.seek(g, y);
            return true;
        }
        // Щелчок по полю ввода — каретка к ближайшей границе знаков, выделение снимается.
        if self.down == Some(P_INPUT) && self.open {
            self.pos = self.input_boundary(g, x);
            self.sel = None;
        }
        let focus = matches!(self.down, Some(P_INPUT | P_PANEL | P_SEND))
            || (self.focus && self.down == Some(P_BUTTON));
        if focus != self.focus || self.down.is_some() {
            self.focus = focus && self.open;
            self.caret_at = Instant::now();
            self.touch();
        }
        self.down.is_some()
    }

    /// Отпускание: `consumed` — нажатие было на окне; `Some` — действие.
    pub fn mouse_up(&mut self, g: &Geom, x: i32, y: i32) -> (bool, Option<Act>) {
        let Some(d) = self.down.take() else {
            return (false, None);
        };
        self.touch();
        if self.part_at(g, x, y) != Some(d) {
            return (true, None);
        }
        match d {
            P_SIZE => {
                self.large = !self.large;
                (true, None)
            }
            P_BUTTON => (true, Some(self.toggle())),
            P_CLOSE if self.open => (true, Some(self.toggle())),
            P_SEND => (true, self.take_input().map(|(t, i)| Act::Send(t, i))),
            _ => (true, None),
        }
    }

    /// Колесо над окном: `true` — съедено.
    fn seek(&mut self, g: &Geom, y: i32) {
        let (_, top, _, h) = scroll_track(g);
        self.scroll = self.scroll_limit * (top + h - y).clamp(0, h) as usize / h.max(1) as usize;
        if self.scroll == 0 {
            self.unread = 0;
        }
        self.touch();
    }

    pub fn wheel(&mut self, g: &Geom, x: i32, y: i32, lines: f32) -> bool {
        if !self.on || !self.shown || !self.open || !inside(g.panel, x, y) {
            return false;
        }
        let n = lines.round() as i64;
        let s = (self.scroll as i64 + n).clamp(0, self.scroll_limit as i64);
        if s as usize != self.scroll {
            self.scroll = s as usize;
            if self.scroll == 0 {
                self.unread = 0;
            }
            self.touch();
        }
        true
    }

    /// Строка ввода и ссылки в ней (по месту в тексте; стёртые — без записи), поле — пусто.
    fn take_input(&mut self) -> Option<(String, Vec<mv_proto::ItemInfo>)> {
        let t = self.input.trim().to_string();
        self.input.clear();
        (self.pos, self.sel, self.first) = (0, None, 0);
        let items: Vec<_> = std::mem::take(&mut self.pending)
            .into_iter()
            .map(|(_, item)| item)
            .take(mv_proto::CHAT_LINKS)
            .collect();
        self.caret_at = Instant::now();
        self.touch();
        (!t.is_empty()).then_some((t, items))
    }

    /// Ссылка на предмет в поле ввода (`Shift` + левая по предмету с карточкой): окно открывается, в поле — `[имя]`.
    /// `false` — ссылок уже предел или не влезает.
    pub fn add_link(&mut self, name: &str, item: mv_proto::ItemInfo) -> bool {
        let tok = format!("[{name}]");
        if !self.on
            || self.pending.len() >= mv_proto::CHAT_LINKS
            || self.input.chars().count() + tok.chars().count() + 1 > INPUT_MAX
        {
            return false;
        }
        if !self.open {
            self.toggle();
        }
        self.focus = true;
        if !self.input.is_empty() && !self.input.ends_with(' ') {
            self.input.push(' ');
        }
        let start = self.input.chars().count();
        self.input.push_str(&tok);
        self.pos = self.input.chars().count();
        self.sel = None;
        self.pending.push((start..self.pos, item));
        self.caret_at = Instant::now();
        self.touch();
        true
    }

    /// Карточка ссылки под мышью: предмет и рамка слова на экране.
    pub fn hover_card(&self) -> Option<(&mv_proto::ItemInfo, Rect)> {
        let (r, line, k) = self.hover_link?;
        match line {
            Some(line) => self.lines.get(line)?.links.get(k).map(|(_, it)| (it, r)),
            None => self.pending.get(k).map(|(_, it)| (it, r)),
        }
    }

    /// Выделенные знаки строки ввода: `[от, до)`, пустое — `None`.
    fn sel_range(&self) -> Option<(usize, usize)> {
        let a = self.sel?;
        (a != self.pos).then(|| (a.min(self.pos), a.max(self.pos)))
    }

    /// Строка выделенного.
    fn selected(&self) -> Option<String> {
        let (a, b) = self.sel_range()?;
        Some(self.input.chars().skip(a).take(b - a).collect())
    }

    // Сдвиг ссылок при правке в знаках. Правка внутри метки превращает её в обычный текст.
    fn edit_links(&mut self, start: usize, removed: usize, inserted: usize) {
        self.pending.retain_mut(|(r, _)| {
            if r.end <= start {
                return true;
            }
            if r.start < start + removed {
                return false;
            }
            r.start = r.start - removed + inserted;
            r.end = r.end - removed + inserted;
            true
        });
        self.hover_link = None;
    }

    /// Стереть выделенное, каретка — на его начало. `true` — было что стереть.
    fn cut_sel(&mut self) -> bool {
        let Some((a, b)) = self.sel_range() else {
            self.sel = None;
            return false;
        };
        self.edit_links(a, b - a, 0);
        self.input = self
            .input
            .chars()
            .enumerate()
            .filter(|(i, _)| *i < a || *i >= b)
            .map(|(_, c)| c)
            .collect();
        self.pos = a;
        self.sel = None;
        true
    }

    /// Каретка ушла клавишей: с `Shift` — выделение тянется от прежнего места, без — снимается.
    fn caret_to(&mut self, pos: usize, shift: bool) {
        if shift {
            self.sel.get_or_insert(self.pos);
        } else {
            self.sel = None;
        }
        self.pos = pos.min(self.input.chars().count());
    }

    /// Клавиша окну: `None` — не его (окно закрыто или без ввода), `Some(act)` — съедена. `ctrl`, `shift` — зажаты.
    pub fn key_mods(
        &mut self,
        k: &winit::keyboard::Key,
        ctrl: bool,
        shift: bool,
    ) -> Option<Option<Act>> {
        use winit::keyboard::{Key, NamedKey};
        if !self.on || !self.shown || !self.open {
            return None;
        }
        self.caret_at = Instant::now();
        if !self.focus {
            if matches!(k, Key::Named(NamedKey::Enter)) {
                self.focus = true;
                self.touch();
                return Some(None);
            }
            return None;
        }
        let act = match k {
            Key::Named(NamedKey::Enter) => {
                self.scroll = 0;
                self.take_input().map(|(t, i)| Act::Send(t, i))
            }
            Key::Named(NamedKey::Escape) => {
                self.input.clear();
                self.pending.clear();
                (self.pos, self.sel, self.first) = (0, None, 0);
                self.focus = false;
                None
            }
            Key::Named(NamedKey::Backspace) => {
                if !self.cut_sel() && self.pos > 0 {
                    self.edit_links(self.pos - 1, 1, 0);
                    crate::forms::edit::key(&mut self.input, &mut self.pos, "Backspace", false);
                }
                None
            }
            Key::Named(NamedKey::Delete) => {
                if !self.cut_sel() && self.pos < self.input.chars().count() {
                    self.edit_links(self.pos, 1, 0);
                    crate::forms::edit::key(&mut self.input, &mut self.pos, "Delete", false);
                }
                None
            }
            Key::Named(NamedKey::ArrowLeft) => {
                let to = match self.sel_range() {
                    Some((a, _)) if !shift => a,
                    _ => self.pos.saturating_sub(1),
                };
                self.caret_to(to, shift);
                None
            }
            Key::Named(NamedKey::ArrowRight) => {
                let to = match self.sel_range() {
                    Some((_, b)) if !shift => b,
                    _ => self.pos + 1,
                };
                self.caret_to(to, shift);
                None
            }
            Key::Named(NamedKey::Home) => {
                self.caret_to(0, shift);
                None
            }
            Key::Named(NamedKey::End) => {
                self.caret_to(usize::MAX, shift);
                None
            }
            Key::Named(NamedKey::Space) if !ctrl => {
                self.type_text(" ");
                None
            }
            // `Ctrl` и `Shift` вместе — набор чит-кода, не правка поля.
            Key::Character(_) if ctrl && shift => None,
            // `Ctrl` + буква — по латинской и по русской раскладке.
            Key::Character(t) if ctrl => {
                match t.to_lowercase().as_str() {
                    "a" | "ф" => {
                        self.sel = Some(0);
                        self.pos = self.input.chars().count();
                    }
                    "c" | "с" => {
                        if let Some(s) = self.selected() {
                            crate::clipboard::set_text(&s);
                        }
                    }
                    "x" | "ч" => {
                        // Буфер занят — вырезанное пропало бы.
                        if let Some(s) = self.selected()
                            && crate::clipboard::set_text(&s)
                        {
                            self.cut_sel();
                        }
                    }
                    "v" | "м" => {
                        if let Some(s) = crate::clipboard::get_text() {
                            self.type_text(&crate::clipboard::one_line(&s));
                        }
                    }
                    _ => {}
                }
                None
            }
            Key::Character(t) => {
                self.type_text(t);
                None
            }
            _ => None,
        };
        self.touch();
        Some(act)
    }

    /// Набор и вставка — на место каретки, выделенное заменяется; длина — до [`INPUT_MAX`].
    pub fn type_text(&mut self, t: &str) {
        let typed: Vec<char> = t.chars().filter(|c| !c.is_control()).collect();
        if !typed.is_empty() {
            self.cut_sel();
        }
        let start = self.pos;
        for c in typed {
            if !crate::forms::edit::insert(&mut self.input, &mut self.pos, c, INPUT_MAX) {
                break;
            }
        }
        if self.pos > start {
            self.edit_links(start, 0, self.pos - start);
        }
        self.touch();
    }

    fn text_w(&self, s: &str) -> i32 {
        let Some(f) = &self.font else { return 0 };
        s.chars()
            .map(|c| f.metrics(c, self.lay.font_px).advance_width)
            .sum::<f32>()
            .ceil() as i32
    }

    /// Строки окна с переносом по словам в ширину `maxw`: каждая видимая строка — отрезки разного цвета.
    pub fn wrap(&self, maxw: i32) -> Vec<Vec<Span>> {
        self.wrap_from(maxw, 0)
    }
    fn wrap_from(&self, maxw: i32, first: usize) -> Vec<Vec<Span>> {
        let mut out = Vec::new();
        for (li, l) in self.lines.iter().enumerate().skip(first) {
            let mut words: Vec<Span> = Vec::new();
            if !l.sys {
                let c = if l.mine {
                    self.lay.c_mine
                } else {
                    self.lay.c_name
                };
                words.push((format!("{}:", l.name), c, None));
            }
            let tc = if l.sys {
                self.lay.c_sys
            } else {
                self.lay.c_text
            };
            words.extend(super::chat::words(
                &l.text,
                &l.links,
                tc,
                self.lay.c_link,
                li,
            ));
            let mut row: Vec<Span> = Vec::new();
            let mut w = 0;
            let space = self.text_w(" ");
            for (word, c, link) in words {
                let mut word = word;
                let mut ww = self.text_w(&word);
                // слово шире строки — режется по знакам
                while ww > maxw {
                    let mut cut = String::new();
                    for ch in word.chars() {
                        if self.text_w(&format!("{cut}{ch}"))
                            > maxw - w - if row.is_empty() { 0 } else { space }
                        {
                            break;
                        }
                        cut.push(ch);
                    }
                    if cut.is_empty() {
                        if row.is_empty() {
                            cut = word.chars().next().map(String::from).unwrap_or_default();
                        } else {
                            out.push(std::mem::take(&mut row));
                            w = 0;
                            continue;
                        }
                    }
                    word = word[cut.len()..].to_string();
                    row.push((cut, c, link));
                    out.push(std::mem::take(&mut row));
                    w = 0;
                    ww = self.text_w(&word);
                }
                if word.is_empty() {
                    continue;
                }
                let need = if row.is_empty() { ww } else { w + space + ww };
                if need > maxw && !row.is_empty() {
                    out.push(std::mem::take(&mut row));
                    w = ww;
                } else {
                    w = need;
                }
                row.push((word, c, link));
            }
            if !row.is_empty() {
                out.push(row);
            }
        }
        out
    }

    fn draw_text(&mut self, x: i32, y: i32, s: &str, rgb: u32) -> i32 {
        let Some(f) = &self.font else { return 0 };
        let px = self.lay.font_px;
        let ascent = f.horizontal_line_metrics(px).map_or(px * 0.8, |m| m.ascent);
        let glyphs: Vec<_> = s.chars().map(|c| f.rasterize(c, px)).collect();
        let col = rgb3(rgb);
        let mut w = 0.0f32;
        for pass in 0..2 {
            let mut gx = x as f32;
            for (m, bmp) in &glyphs {
                let ox = (gx + m.xmin as f32).round() as i32;
                let oy = (y as f32 + ascent - m.height as f32 - m.ymin as f32).round() as i32;
                for yy in 0..m.height {
                    for xx in 0..m.width {
                        let offset = i32::from(pass == 0);
                        if self.clip.is_some_and(|r| {
                            !inside(r, ox + xx as i32 + offset, oy + yy as i32 + offset)
                        }) {
                            continue;
                        }
                        let a = f32::from(bmp[yy * m.width + xx]) / 255.0;
                        if pass == 0 && !self.lay.shadow {
                            continue;
                        }
                        if pass == 0 {
                            over(
                                &mut self.img,
                                ox + xx as i32 + 1,
                                oy + yy as i32 + 1,
                                [0, 0, 0],
                                a * 0.85,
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

    /// Мигание курсора ввода: полсекунды виден, полсекунды нет.
    fn caret_on(&self, now: Instant) -> bool {
        (now.duration_since(self.caret_at).as_millis() / 500).is_multiple_of(2)
    }

    /// Картинка окна и кнопки для экрана `sw × sh`; левый верхний угол картинки — `(x, y)` экрана. `changed` — картинка
    /// новая (перезалить текстуру). `None` — окна нет.
    pub fn quest(&mut self, on: bool) {
        if self.in_quest != on {
            self.in_quest = on;
            self.touch();
        }
    }

    pub fn geom(&self, sw: i32, sh: i32) -> Geom {
        let mut lay = self.lay.clone();
        if self.large {
            lay.width = (lay.width * 5 / 4)
                .min(sw - lay.left - 8)
                .max(self.lay.width);
            let frame = lay.pad_top + lay.pad_bottom + lay.input_h + 4;
            lay.height = (SHOWN * lay.line_h() + frame)
                .min(sh - lay.bottom - 8)
                .max(self.lay.height);
        }
        if self.in_quest {
            let offset = lay
                .socket
                .map_or(lay.button_at.1 - lay.button.3 as i32, |s| {
                    lay.socket_at.1 - s.3 as i32
                })
                - 4;
            lay.button_at.1 -= offset;
            lay.socket_at.1 -= offset;
            lay.bottom = 4;
        }
        lay.geom(sw, sh)
    }

    pub fn image(&mut self, sw: i32, sh: i32, now: Instant) -> Option<(Rgba, i32, i32, bool)> {
        if !self.on || self.atlas.is_none() || self.font.is_none() {
            return None;
        }
        let g = self.geom(sw, sh);
        // рамка картинки: кнопка, гнездо и открытое окно
        let mut rects = vec![g.button];
        rects.extend(g.socket);
        if self.open {
            rects.push(g.panel);
            rects.extend(g.close);
        }
        let x0 = rects.iter().map(|r| r.0).min().unwrap_or(0);
        let y0 = rects.iter().map(|r| r.1).min().unwrap_or(0) - 6;
        let x1 = rects.iter().map(|r| r.0 + r.2).max().unwrap_or(1);
        let y1 = rects.iter().map(|r| r.1 + r.3).max().unwrap_or(1);
        let caret = self.open && self.focus && self.caret_on(now);
        let key = (self.rev * 2 + u64::from(caret), sw, sh);
        let changed = self.built != Some(key);
        if changed {
            self.render(&g, (x0, y0, x1 - x0, y1 - y0), caret);
            self.built = Some(key);
        }
        let im = Rgba {
            w: self.img.width(),
            h: self.img.height(),
            px: self.img.as_raw().clone(),
        };
        Some((im, x0, y0, changed))
    }

    fn render(&mut self, g: &Geom, area: Rect, caret: bool) {
        let atlas = self.atlas.clone().unwrap_or_else(|| RgbaImage::new(1, 1));
        let lay = self.lay.clone();
        self.img = RgbaImage::new(area.2.max(1) as u32, area.3.max(1) as u32);
        let at = |r: Rect| (r.0 - area.0, r.1 - area.1);
        if self.open {
            let panel = nine(
                &crop(&atlas, lay.panel),
                lay.panel_nine,
                g.panel.2 as u32,
                g.panel.3 as u32,
            );
            let (px, py) = at(g.panel);
            blit(&mut self.img, &panel, px, py, 1.0);
            let input = nine(
                &crop(&atlas, lay.input),
                lay.input_nine,
                g.input.2 as u32,
                g.input.3 as u32,
            );
            let (ix, iy) = at(g.input);
            blit(&mut self.img, &input, ix, iy, 1.0);
            let send = crop(&atlas, lay.send);
            let (sx, sy) = at(g.send);
            let mul = self.mul(P_SEND);
            blit(&mut self.img, &send, sx, sy, mul);
            if let (Some(c), Some(r)) = (lay.close, g.close) {
                let lit = self.hov == Some(P_CLOSE);
                let part = match lay.close_hover {
                    Some(h) if lit => h,
                    _ => c,
                };
                let img = crop(&atlas, part);
                let (cx, cy) = at(r);
                let mul = if self.down == Some(P_CLOSE) {
                    0.8
                } else if lit && lay.close_hover.is_none() {
                    1.2
                } else {
                    1.0
                };
                blit(&mut self.img, &img, cx, cy, mul);
            }
            // строки: последние снизу вверх
            let line_h = lay.line_h();
            self.wrap_width = (g.text.2 - 14).max(1);
            let rows = self.wrap(self.wrap_width);
            let fit = (g.text.3 / line_h).max(1) as usize;
            let max_scroll = rows.len().saturating_sub(fit);
            self.scroll = self.scroll.min(max_scroll);
            self.scroll_limit = max_scroll;
            let (rx, ry) = at(resize_button(g));
            let caption = if self.large {
                "Уменьшить"
            } else {
                "Увеличить"
            };
            self.draw_text(
                rx + (104 - self.text_w(caption)) / 2,
                ry + 1,
                caption,
                0xafffff,
            );
            if max_scroll > 0 {
                let (sx, sy) = at(scroll_track(g));
                let h = g.text.3;
                let thumb = (h * fit as i32 / rows.len() as i32).clamp(8, h.max(8));
                let offset = (h - thumb) * (max_scroll - self.scroll) as i32 / max_scroll as i32;
                for dy in 0..h {
                    let lit = (offset..offset + thumb).contains(&dy);
                    for dx in 2..8 {
                        over(
                            &mut self.img,
                            sx + dx,
                            sy + dy,
                            [100, 220, 255],
                            if lit { 0.95 } else { 0.22 },
                        );
                    }
                }
            }
            let end = rows.len() - self.scroll;
            let start = end.saturating_sub(fit);
            let (tx, ty) = at(g.text);
            self.clip = Some((tx, ty, self.wrap_width, g.text.3));
            let base = ty + g.text.3 - (end - start) as i32 * line_h;
            let space = self.text_w(" ");
            self.link_hits.clear();
            for (i, row) in rows[start..end].iter().enumerate() {
                let mut x = tx;
                let y = base + i as i32 * line_h;
                for (k, (s, c, link)) in row.iter().enumerate() {
                    if k > 0 {
                        x += space;
                    }
                    let w = self.draw_text(x, y, s, *c);
                    if let Some((li, n)) = link {
                        let hover = self
                            .hover_link
                            .is_some_and(|(_, hl, hn)| (hl, hn) == (Some(*li), *n));
                        if hover {
                            for xx in x..x + w {
                                over(&mut self.img, xx, y + line_h - 2, rgb3(*c), 0.9);
                            }
                        }
                        self.link_hits
                            .push(((x + area.0, y + area.1, w, line_h), Some(*li), *n));
                    }
                    x += w;
                }
            }
            // ввод: часть строки, где видна каретка, выделение и каретка
            self.clip = None;
            let pad = lay.input_text;
            let room = g.input.2 - 2 * pad - 4;
            let chars: Vec<char> = self.input.chars().collect();
            let pos = self.pos.min(chars.len());
            let str_of = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
            let mut first = self.first.min(pos);
            while first < pos && self.text_w(&str_of(first, pos)) > room {
                first += 1;
            }
            let mut last = chars.len();
            while last > pos && self.text_w(&str_of(first, last)) > room {
                last -= 1;
            }
            while first > 0 && self.text_w(&str_of(first - 1, last)) <= room {
                first -= 1;
            }
            self.first = first;
            self.input_x = pad;
            let ty2 = iy + (g.input.3 - line_h) / 2 + 1;
            if chars.is_empty() {
                let hints = if self.no_items {
                    ["Enter - отправить", "Enter"]
                } else {
                    [
                        "Shift + ЛКМ по предмету - вставить ссылку",
                        "Ссылка: Shift + ЛКМ",
                    ]
                };
                for hint in hints {
                    if self.text_w(hint) + 6 <= room {
                        self.draw_text(ix + pad + 5, ty2, hint, 0x8cabb4);
                        break;
                    }
                }
            }
            if let Some((a, b)) = self.sel_range() {
                let (a, b) = (a.clamp(first, last), b.clamp(first, last));
                let x0 = ix + pad + self.text_w(&str_of(first, a));
                let x1 = ix + pad + self.text_w(&str_of(first, b));
                for xx in x0..x1 {
                    for yy in 0..line_h - 2 {
                        over(&mut self.img, xx, ty2 + yy, rgb3(lay.c_input), 0.35);
                    }
                }
            }
            let mut next = first;
            for k in 0..self.pending.len() {
                let range = self.pending[k].0.clone();
                let (a, b) = (range.start.max(first), range.end.min(last));
                if a >= b {
                    continue;
                }
                self.draw_text(
                    ix + pad + self.text_w(&str_of(first, next)),
                    ty2,
                    &str_of(next, a),
                    lay.c_input,
                );
                let x = ix + pad + self.text_w(&str_of(first, a));
                let w = self.draw_text(x, ty2, &str_of(a, b), lay.c_link);
                self.link_hits
                    .push(((x + area.0, ty2 + area.1, w, line_h), None, k));
                next = b;
            }
            self.draw_text(
                ix + pad + self.text_w(&str_of(first, next)),
                ty2,
                &str_of(next, last),
                lay.c_input,
            );
            if caret {
                let cx = ix + pad + self.text_w(&str_of(first, pos)) + 1;
                for yy in 0..line_h - 2 {
                    over(&mut self.img, cx, ty2 + yy, rgb3(lay.c_input), 0.9);
                }
            }
        }
        if let (Some(s), Some(r)) = (lay.socket, g.socket) {
            let (sx, sy) = at(r);
            blit(&mut self.img, &crop(&atlas, s), sx, sy, 1.0);
        }
        let (bx, by) = at(g.button);
        let state = if self.down == Some(P_BUTTON) {
            lay.button_down
        } else if self.hov == Some(P_BUTTON) {
            lay.button_hover
        } else {
            Some(lay.button)
        };
        match state {
            Some(p) => blit(&mut self.img, &crop(&atlas, p), bx, by, 1.0),
            None => {
                let mul = self.mul(P_BUTTON);
                blit(&mut self.img, &crop(&atlas, lay.button), bx, by, mul);
            }
        }
        if self.unread > 0 && (!self.open || self.scroll > 0) {
            let s = if self.unread > 99 {
                "99+".to_string()
            } else {
                self.unread.to_string()
            };
            let w = self.text_w(&s) + 8;
            let (cx, cy) = (bx + g.button.2 - w + 4, by - 4);
            for yy in 0..16 {
                for xx in 0..w {
                    over(&mut self.img, cx + xx, cy + yy, [200, 40, 40], 0.95);
                }
            }
            self.draw_text(cx + 4, cy + 1, &s, 0xFFFFFF);
        }
    }

    /// Яркость кнопки: под мышью — светлее, нажата — темнее.
    fn mul(&self, p: u8) -> f32 {
        if self.down == Some(p) {
            0.8
        } else if self.hov == Some(p) {
            1.2
        } else {
            1.0
        }
    }
}
