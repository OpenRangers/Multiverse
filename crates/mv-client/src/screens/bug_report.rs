use super::chat::{blit, crop, nine, over, rgb3};
use image::RgbaImage;
use mv_media::Rgba;
use mv_proto::{BUG_TEXT_MAX, BugFile, ClientMsg, HUB_CHUNK, ServerMsg, read_msg, write_msg};
use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Встроенные раскладка и атлас.
pub const DEFAULT_CFG: &str = include_str!("../../data/bug/MvBug.txt");
pub const DEFAULT_ATLAS: &[u8] = include_bytes!("../../data/bug/BugAtlas.png");
/// Путь раскладки в пакетах (атлас — ключ `Atlas` раскладки).
pub const CFG_PATH: &str = "CFG\\MvBug.txt";
/// Сколько «Отправить» ждёт сохранения от сервера; не
/// пришло или игрок не стал ждать (`Esc`) — отчёт уходит без него, и уведомление это скажет.
pub const SAVE_WAIT: Duration = Duration::from_secs(60);
/// Почему сохранения нет в отчёте из главного меню: партии нет.
const NO_PARTY: &str = "партии нет";
/// Уведомление «отправлен» и «не отправлен» на экране.
const TOAST_OK: Duration = Duration::from_secs(4);
const TOAST_FAIL: Duration = Duration::from_secs(8);
/// Высота подписи над полем.
const LABEL_H: i32 = 20;
/// Высота строки под флажками — что лежит в журнале.
const HINT_H: i32 = 15;
const HINT: &str =
    "В журнале есть чат партии и пути к файлам. Имя пользователя Windows и адреса игроков скрыты.";
/// Связь с хабом.
const CONNECT: Duration = Duration::from_secs(8);
const REPLY: Duration = Duration::from_secs(60);
/// Сколько от запуска одного отчёта до запуска следующего: хаб берёт их не чаще `GAP`, считая от прихода запроса, а до
/// прихода — ещё подключение.
const NEXT: Duration = mv_server::bugs::GAP.saturating_add(CONNECT);
/// Ожидание причины отказа, когда запись уже оборвалась.
const LATE: Duration = Duration::from_secs(2);

type Img = RgbaImage;
type Part = (u32, u32, u32, u32);
pub type Rect = (i32, i32, i32, i32);

fn nums(v: &str) -> Vec<u32> {
    v.split(',').filter_map(|s| s.trim().parse().ok()).collect()
}

/// Раскладка (`MvBug.txt`).
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub atlas: String,
    pub tab: [Part; 3],
    pub tab_pos: (i32, i32),
    pub window: Part,
    pub window_nine: [u32; 4],
    pub window_size: (i32, i32),
    pub title_socket: (i32, i32, i32),
    pub pad_side: i32,
    pub pad_top: i32,
    pub field: [Part; 2],
    pub field_nine: [u32; 4],
    pub field_h: i32,
    pub field_text: i32,
    pub boxes: [Part; 3],
    pub button: [Part; 3],
    pub button_nine: [u32; 4],
    pub button_size: (i32, i32),
    pub toast: Part,
    pub toast_nine: [u32; 4],
    pub toast_socket: (i32, i32, i32),
    pub toast_size: (i32, i32),
    pub toast_bottom: i32,
    /// Жук, фотоаппарат, дискета, лист, галочка, крестик.
    pub glyphs: [Part; 6],
    pub c_title: u32,
    pub c_label: u32,
    pub c_text: u32,
    pub c_meta: u32,
    pub c_button: u32,
    pub c_glyph: u32,
    pub c_ok: u32,
    pub c_fail: u32,
    pub font_px: f32,
    pub title_px: f32,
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
            let part = |old: Part| {
                if n.len() == 4 {
                    (n[0], n[1], n[2], n[3])
                } else {
                    old
                }
            };
            let four = |old: [u32; 4]| {
                if n.len() == 4 {
                    [n[0], n[1], n[2], n[3]]
                } else {
                    old
                }
            };
            let pair = |old: (i32, i32)| {
                if n.len() == 2 {
                    (n[0] as i32, n[1] as i32)
                } else {
                    old
                }
            };
            let three = |old: (i32, i32, i32)| {
                if n.len() == 3 {
                    (n[0] as i32, n[1] as i32, n[2] as i32)
                } else {
                    old
                }
            };
            // Отступы могут быть и отрицательными.
            let int = |old: i32| v.parse::<i32>().unwrap_or(old);
            let rgb = |old: u32| u32::from_str_radix(v.trim_start_matches('#'), 16).unwrap_or(old);
            match k {
                "Atlas" => l.atlas = v.to_string(),
                "Tab" => l.tab[0] = part(l.tab[0]),
                "TabHover" => l.tab[1] = part(l.tab[1]),
                "TabDown" => l.tab[2] = part(l.tab[2]),
                "TabPos" => {
                    let p: Vec<i32> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                    if p.len() == 2 {
                        l.tab_pos = (p[0], p[1]);
                    }
                }
                "Window" => l.window = part(l.window),
                "WindowNine" => l.window_nine = four(l.window_nine),
                "WindowSize" => {
                    let (w, h) = pair(l.window_size);
                    l.window_size = (w.max(200), h.max(200));
                }
                "TitleSocket" => l.title_socket = three(l.title_socket),
                "PadSide" => l.pad_side = int(l.pad_side),
                "PadTop" => l.pad_top = int(l.pad_top),
                "Field" => l.field[0] = part(l.field[0]),
                "FieldFocus" => l.field[1] = part(l.field[1]),
                "FieldNine" => l.field_nine = four(l.field_nine),
                "FieldH" => l.field_h = int(l.field_h).max(40),
                "FieldText" => l.field_text = int(l.field_text).max(0),
                "Box" => l.boxes[0] = part(l.boxes[0]),
                "BoxHover" => l.boxes[1] = part(l.boxes[1]),
                "BoxOn" => l.boxes[2] = part(l.boxes[2]),
                "Button" => l.button[0] = part(l.button[0]),
                "ButtonHover" => l.button[1] = part(l.button[1]),
                "ButtonDown" => l.button[2] = part(l.button[2]),
                "ButtonNine" => l.button_nine = four(l.button_nine),
                "ButtonSize" => l.button_size = pair(l.button_size),
                "Toast" => l.toast = part(l.toast),
                "ToastNine" => l.toast_nine = four(l.toast_nine),
                "ToastSocket" => l.toast_socket = three(l.toast_socket),
                "ToastSize" => l.toast_size = pair(l.toast_size),
                "ToastBottom" => l.toast_bottom = int(l.toast_bottom),
                "GlyphBug" => l.glyphs[0] = part(l.glyphs[0]),
                "GlyphShot" => l.glyphs[1] = part(l.glyphs[1]),
                "GlyphSave" => l.glyphs[2] = part(l.glyphs[2]),
                "GlyphLog" => l.glyphs[3] = part(l.glyphs[3]),
                "GlyphOk" => l.glyphs[4] = part(l.glyphs[4]),
                "GlyphFail" => l.glyphs[5] = part(l.glyphs[5]),
                "ColorTitle" => l.c_title = rgb(l.c_title),
                "ColorLabel" => l.c_label = rgb(l.c_label),
                "ColorText" => l.c_text = rgb(l.c_text),
                "ColorMeta" => l.c_meta = rgb(l.c_meta),
                "ColorButton" => l.c_button = rgb(l.c_button),
                "ColorGlyph" => l.c_glyph = rgb(l.c_glyph),
                "ColorOk" => l.c_ok = rgb(l.c_ok),
                "ColorFail" => l.c_fail = rgb(l.c_fail),
                "FontSize" => {
                    l.font_px = v.parse::<f32>().map_or(l.font_px, |f| f.clamp(8.0, 32.0))
                }
                "TitleSize" => {
                    l.title_px = v.parse::<f32>().map_or(l.title_px, |f| f.clamp(8.0, 40.0))
                }
                _ => {}
            }
        }
        l
    }

    /// Запас на случай, если и встроенная раскладка без ключа.
    fn bare() -> Self {
        let z = (0, 0, 1, 1);
        Self {
            atlas: "DATA\\Multiverse\\BugAtlas.png".into(),
            tab: [z; 3],
            tab_pos: (0, 70),
            window: z,
            window_nine: [0; 4],
            window_size: (600, 380),
            title_socket: (60, 40, 12),
            pad_side: 48,
            pad_top: 84,
            field: [z; 2],
            field_nine: [0; 4],
            field_h: 124,
            field_text: 10,
            boxes: [z; 3],
            button: [z; 3],
            button_nine: [0; 4],
            button_size: (184, 42),
            toast: z,
            toast_nine: [0; 4],
            toast_socket: (30, 30, 14),
            toast_size: (470, 64),
            toast_bottom: 150,
            glyphs: [z; 6],
            c_title: 0xE1F0FF,
            c_label: 0x96CDEB,
            c_text: 0xD2E8F5,
            c_meta: 0x7896AF,
            c_button: 0x08343F,
            c_glyph: 0x96D7F0,
            c_ok: 0x78F0BE,
            c_fail: 0xFF8C78,
            font_px: 13.0,
            title_px: 18.0,
        }
    }

    /// Места частей на экране `sw × sh`.
    pub fn geom(&self, sw: i32, sh: i32) -> Geom {
        let t = self.tab[0];
        let tab = (
            sw - self.tab_pos.0 - t.2 as i32,
            sh / 2 + self.tab_pos.1 - t.3 as i32 / 2,
            t.2 as i32,
            t.3 as i32,
        );
        let (ww, wh) = self.window_size;
        let (wx, wy) = ((sw - ww) / 2, ((sh - wh) / 2 - 20).max(0));
        let (l, r) = (wx + self.pad_side, wx + ww - self.pad_side);
        let field = (l, wy + self.pad_top + LABEL_H, r - l, self.field_h);
        let cy = field.1 + field.3 + 12;
        let bh = self.boxes[0].3 as i32;
        let col = (r - l) / 3;
        let checks = [0, 1, 2].map(|i| (l + i * col, cy, col - 8, bh));
        let meta_y = cy + bh + 10 + HINT_H;
        let (bw, bth) = self.button_size;
        let by = meta_y + 32;
        let send = (wx + ww / 2 - bw - 12, by, bw, bth);
        let cancel = (wx + ww / 2 + 12, by, bw, bth);
        let (tw, th) = self.toast_size;
        let toast = ((sw - tw) / 2, sh - self.toast_bottom - th, tw, th);
        Geom {
            tab,
            window: (wx, wy, ww, wh),
            field,
            checks,
            meta_y,
            send,
            cancel,
            toast,
        }
    }
}

/// Места частей на экране.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geom {
    pub tab: Rect,
    pub window: Rect,
    pub field: Rect,
    /// Флажок с подписью: снимок, сохранение, журнал.
    pub checks: [Rect; 3],
    pub meta_y: i32,
    pub send: Rect,
    pub cancel: Rect,
    pub toast: Rect,
}

fn inside(r: Rect, x: i32, y: i32) -> bool {
    x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3
}

/// Что под мышью.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Tab,
    Field,
    Check(usize),
    Send,
    Cancel,
}

/// Состояние окна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Окна нет; язычок — на экране.
    Closed,
    /// Язычок нажат: следующий кадр снимается без язычка ([`Act::Grab`]), потом окно.
    Grab,
    /// Окно открыто.
    Open,
    /// «Отправить» нажато, ждём сохранения от сервера (до [`SAVE_WAIT`]).
    Waiting,
}

/// Сохранение от сервера партии.
#[derive(Clone, Debug, PartialEq)]
enum Save {
    None,
    Asked(Instant),
    Got(Vec<u8>),
    Failed(String),
}

#[derive(Debug)]
pub enum Act {
    Grab,
    AskSave,
    Closed,
    Send(Outgoing),
}

/// Отчёт, готовый к отправке.
#[derive(Debug, Default)]
pub struct Outgoing {
    pub text: String,
    pub shot: Option<Vec<u8>>,
    pub save: Option<Vec<u8>>,
    /// Почему нет сохранения, хотя его просили.
    pub save_note: Option<String>,
    pub log: bool,
}

/// Собранный отчёт: ждёт отправки, пока идёт прошлый.
struct Job {
    addr: String,
    msg: ClientMsg,
    data: Vec<Vec<u8>>,
    text: String,
    /// Просили приложить сохранение, а отчёт идёт без него — почему.
    lost_save: Option<String>,
}

/// Уведомление: текст, удачно ли, до какого мига (`None` — пока идёт отправка).
struct Toast {
    text: String,
    ok: Option<bool>,
    until: Option<Instant>,
}

/// Отчёт об ошибке.
pub struct BugReport {
    pub lay: Layout,
    atlas: Option<Img>,
    loaded: bool,
    font: Option<fontdue::Font>,
    bold: Option<fontdue::Font>,
    /// Язычок включён (настройка `MvBugButton`).
    pub on: bool,
    pub phase: Phase,
    text: String,
    /// Каретка — номер знака.
    pos: usize,
    /// Первая видимая строка поля.
    first: usize,
    pub checks: [bool; 3],
    hover: Option<Hit>,
    down: Option<Hit>,
    shot: Option<Vec<u8>>,
    save: Save,
    // На каждое открытие сервер отвечает по порядку, даже если окно уже закрыто.
    unanswered: usize,
    waiting_since: Option<Instant>,
    /// Просили приложить сохранение, а отчёт ушёл без него — почему.
    lost_save: Option<String>,
    toast: Option<Toast>,
    rx: Option<mpsc::Receiver<Result<u32, String>>>,
    /// Текст отчёта, который сейчас уходит; не дошёл — вернётся в поле.
    sent: String,
    /// Текст отчёта, который не дошёл, пока в поле набран другой: встанет в поле, когда оно опустеет.
    returned: VecDeque<String>,
    queue: VecDeque<Job>,
    /// Раньше этого мига следующий отчёт не уходит ([`NEXT`]).
    next_at: Option<Instant>,
    /// Служебная строка в окне (игра ставит при открытии).
    pub meta: String,
    /// Журнал клиента есть (игра ставит при открытии): нет — «Журнал (нет)».
    pub log_ok: bool,
    caret_at: Instant,
    rev: u64,
    built: [Option<(u64, i32, i32)>; 3],
    imgs: [Img; 3],
}

impl Default for BugReport {
    fn default() -> Self {
        Self::new()
    }
}

fn fit_text(f: &fontdue::Font, px: f32, s: &str, w: i32) -> f32 {
    let width = text_w(f, px, s).max(1);
    px * (w.max(1) as f32 / width as f32).min(1.)
}

/// Перенос между полями, чтобы разрешение экрана всегда было видно.
fn meta_lines<'a>(f: &fontdue::Font, px: f32, s: &'a str, w: i32) -> [&'a str; 2] {
    if text_w(f, px, s) <= w {
        return [s, ""];
    }
    s.match_indices(" · ")
        .map(|(i, sep)| [&s[..i], &s[i + sep.len()..]])
        .min_by_key(|[a, b]| text_w(f, px, a).max(text_w(f, px, b)))
        .unwrap_or([s, ""])
}

fn text_w(f: &fontdue::Font, px: f32, s: &str) -> i32 {
    s.chars()
        .map(|c| f.metrics(c, px).advance_width)
        .sum::<f32>()
        .ceil() as i32
}

/// Строка текста в картинку от левого верхнего угла `(x, y)`, с тенью; ширина.
fn draw_text(
    im: &mut Img,
    f: &fontdue::Font,
    px: f32,
    (x, y): (i32, i32),
    s: &str,
    rgb: u32,
    shadow: bool,
) -> i32 {
    let ascent = f.horizontal_line_metrics(px).map_or(px * 0.8, |m| m.ascent);
    let col = rgb3(rgb);
    let glyphs: Vec<_> = s.chars().map(|c| f.rasterize(c, px)).collect();
    let mut w = 0.0f32;
    for pass in 0..2 {
        if pass == 0 && !shadow {
            continue;
        }
        let mut gx = x as f32;
        for (m, bmp) in &glyphs {
            let ox = (gx + m.xmin as f32).round() as i32;
            let oy = (y as f32 + ascent - m.height as f32 - m.ymin as f32).round() as i32;
            for yy in 0..m.height {
                for xx in 0..m.width {
                    let a = f32::from(bmp[yy * m.width + xx]) / 255.0;
                    if pass == 0 {
                        over(
                            im,
                            ox + xx as i32 + 1,
                            oy + yy as i32 + 1,
                            [0, 0, 0],
                            a * 0.85,
                        );
                    } else {
                        over(im, ox + xx as i32, oy + yy as i32, col, a);
                    }
                }
            }
            gx += m.advance_width;
        }
        w = gx - x as f32;
    }
    w.ceil() as i32
}

/// Белый значок атласа цветом `rgb`.
fn tinted(src: &Img, rgb: u32) -> Img {
    let c = rgb3(rgb);
    let mut out = src.clone();
    for p in out.pixels_mut() {
        p[0] = c[0];
        p[1] = c[1];
        p[2] = c[2];
    }
    out
}

impl BugReport {
    pub fn new() -> Self {
        Self {
            lay: Layout::parse(DEFAULT_CFG),
            atlas: None,
            loaded: false,
            font: None,
            bold: None,
            on: true,
            phase: Phase::Closed,
            text: String::new(),
            pos: 0,
            first: 0,
            checks: [true; 3],
            hover: None,
            down: None,
            shot: None,
            save: Save::None,
            unanswered: 0,
            waiting_since: None,
            lost_save: None,
            toast: None,
            rx: None,
            sent: String::new(),
            returned: VecDeque::new(),
            queue: VecDeque::new(),
            next_at: None,
            meta: String::new(),
            log_ok: true,
            caret_at: Instant::now(),
            rev: 0,
            built: [None; 3],
            imgs: [Img::new(1, 1), Img::new(1, 1), Img::new(1, 1)],
        }
    }

    /// Раскладка и атлас из пакетов (`read` — файл по пути пакета), нет — встроенные. Один раз; `true` — готово.
    pub fn load(&mut self, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> bool {
        if !self.loaded {
            self.loaded = true;
            if let Some(t) = read(CFG_PATH) {
                self.lay = Layout::parse(&String::from_utf8_lossy(&t));
            }
            let png = read(&self.lay.atlas).unwrap_or_else(|| DEFAULT_ATLAS.to_vec());
            self.atlas = image::load_from_memory(&png)
                .or_else(|_| image::load_from_memory(DEFAULT_ATLAS))
                .ok()
                .map(|i| i.to_rgba8());
            self.font = Some(crate::text::regular());
            self.bold = Some(crate::text::bold());
        }
        self.atlas.is_some() && self.font.is_some()
    }

    fn touch(&mut self) {
        self.rev += 1;
    }

    /// Окно забирает клавиатуру и мышь.
    pub fn modal(&self) -> bool {
        matches!(self.phase, Phase::Open | Phase::Waiting)
    }

    /// Щелчок по язычку (или открытие без рук): снять кадр и открыть окно.
    pub fn start(&mut self) -> Option<Act> {
        if self.phase != Phase::Closed {
            return None;
        }
        self.phase = Phase::Grab;
        self.touch();
        Some(Act::Grab)
    }

    /// Кадр без язычка (`None` — снять не вышло): снимок отчёта и окно; просим сохранение.
    pub fn set_shot(&mut self, im: Option<&Rgba>, now: Instant) -> Option<Act> {
        if self.phase != Phase::Grab {
            return None;
        }
        self.shot = im.and_then(|im| crate::screenshot::jpeg(im, 85).ok());
        self.phase = Phase::Open;
        self.save = Save::Asked(now);
        self.unanswered += 1;
        self.caret_at = now;
        self.touch();
        // Поле могли стереть руками, пока недошедший отчёт ждал места.
        self.give_back();
        Some(Act::AskSave)
    }

    /// Ответ сервера на `ClientMsg::BugSave`.
    pub fn set_save(&mut self, gz: Vec<u8>, error: Option<String>) {
        if self.unanswered == 0 {
            return;
        }
        self.unanswered -= 1;
        if self.unanswered != 0 {
            return;
        }
        if !matches!(self.save, Save::Asked(_)) {
            return;
        }
        self.save = match error {
            Some(e) => Save::Failed(e),
            None if gz.is_empty() => Save::Failed("сервер не прислал сохранение".into()),
            None => Save::Got(gz),
        };
        self.touch();
    }

    fn close(&mut self) -> Option<Act> {
        self.phase = Phase::Closed;
        self.hover = None;
        self.down = None;
        self.shot = None;
        self.save = Save::None;
        self.waiting_since = None;
        self.touch();
        Some(Act::Closed)
    }

    /// «Отправить»: ждать сохранения, если оно ещё в пути.
    fn send(&mut self, now: Instant) -> Option<Act> {
        if self.phase != Phase::Open {
            return None;
        }
        self.phase = Phase::Waiting;
        self.waiting_since = Some(now);
        self.touch();
        self.tick(now)
    }

    /// Каждый кадр: сохранение пришло или срок вышел — отчёт к отправке; итог отправки — уведомление.
    pub fn tick(&mut self, now: Instant) -> Option<Act> {
        let got = self.rx.as_ref().and_then(|rx| match rx.try_recv() {
            Ok(r) => Some(r),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("отправка прервалась".into())),
        });
        if let Some(r) = got {
            self.rx = None;
            match &r {
                Ok(id) => eprintln!("отчёт об ошибке: принят, № {id}"),
                Err(e) => eprintln!("отчёт об ошибке: не отправлен: {e}"),
            }
            let sent = std::mem::take(&mut self.sent);
            let lost = self.lost_save.take();
            self.toast = Some(match r {
                Ok(id) => match lost {
                    Some(why) => Toast {
                        text: format!("Отчёт № {id} отправлен без сохранения: {why}"),
                        ok: Some(true),
                        until: Some(now + TOAST_FAIL),
                    },
                    None => Toast {
                        text: format!("Отчёт № {id} отправлен. Спасибо!"),
                        ok: Some(true),
                        until: Some(now + TOAST_OK),
                    },
                },
                Err(e) => {
                    self.returned.push_back(sent);
                    self.give_back();
                    Toast {
                        text: format!("Отчёт не отправлен: {e}"),
                        ok: Some(false),
                        until: Some(now + TOAST_FAIL),
                    }
                }
            });
            self.touch();
        }
        if self
            .toast
            .as_ref()
            .and_then(|t| t.until)
            .is_some_and(|u| now >= u)
        {
            self.toast = None;
            self.touch();
        }
        // Итог прошлого отчёта показан — очередь следующего; раньше срока хаб его не примет, ждём.
        if self.rx.is_none()
            && !self.queue.is_empty()
            && self.toast.as_ref().is_none_or(|t| t.ok.is_none())
        {
            if self.early(now) {
                if self.toast.is_none() {
                    self.sending(None);
                }
            } else if let Some(j) = self.queue.pop_front() {
                self.launch(j);
            }
        }
        if self.phase != Phase::Waiting {
            return None;
        }
        let since = self.waiting_since.unwrap_or(now);
        let want_save = self.checks[1];
        let ready = !want_save
            || !matches!(self.save, Save::Asked(_))
            || now.duration_since(since) >= SAVE_WAIT;
        if !ready {
            return None;
        }
        let mut o = Outgoing {
            text: self.text.trim_end().to_string(),
            shot: self.shot.take().filter(|_| self.checks[0]),
            log: self.checks[2],
            ..Outgoing::default()
        };
        if want_save {
            match std::mem::replace(&mut self.save, Save::None) {
                Save::Got(gz) => o.save = Some(gz),
                Save::Failed(e) => o.save_note = Some(e),
                Save::Asked(_) => o.save_note = Some("сервер не прислал сохранение вовремя".into()),
                Save::None => {}
            }
        }
        self.close();
        self.text.clear();
        (self.pos, self.first) = (0, 0);
        self.give_back();
        // Прошлый отчёт ещё идёт — этот подождёт его итога ([`Self::dispatch`]).
        if self.free() {
            self.sending(lost_save(&o));
        }
        Some(Act::Send(o))
    }

    /// Прошлый отчёт ушёл, в очереди никого.
    fn free(&self) -> bool {
        self.rx.is_none() && self.queue.is_empty()
    }

    /// С прошлого отчёта прошло слишком мало: хаб откажет.
    fn early(&self, now: Instant) -> bool {
        self.next_at.is_some_and(|t| now < t)
    }

    fn sending(&mut self, lost_save: Option<String>) {
        self.lost_save = lost_save;
        self.toast = Some(Toast {
            text: "Отправка отчёта...".into(),
            ok: None,
            until: None,
        });
        self.touch();
    }

    /// Не дошедший отчёт — в пустое поле. Пока ждётся сохранение, в поле — текст отчёта, который вот-вот уйдёт.
    fn give_back(&mut self) {
        if self.phase != Phase::Waiting
            && self.text.trim().is_empty()
            && let Some(t) = self.returned.pop_front()
        {
            self.pos = t.chars().count();
            self.text = t;
            self.follow_caret();
            self.touch();
        }
    }

    /// Отправить отчёт хабу `addr` в фоне; итог — уведомлением ([`Self::tick`]). Прошлый ещё идёт — встать в очередь:
    /// иначе его итога никто не увидел бы; ушёл только что — тоже ([`NEXT`]).
    pub fn dispatch(
        &mut self,
        addr: String,
        build: String,
        meta: String,
        o: Outgoing,
        log: Option<Vec<u8>>,
    ) {
        let (text, lost_save) = (o.text.clone(), lost_save(&o));
        let mut files = Vec::new();
        let mut data = Vec::new();
        for (name, d) in [
            ("shot.jpg", o.shot),
            ("save.mvsave.gz", o.save),
            ("client.log", log.filter(|_| o.log)),
        ] {
            if let Some(d) = d.filter(|d| !d.is_empty()) {
                files.push(BugFile {
                    name: name.into(),
                    size: d.len() as u64,
                });
                data.push(d);
            }
        }
        let meta = match o.save_note {
            Some(n) => format!("{meta} · сохранения нет: {n}"),
            None => meta,
        };
        let msg = ClientMsg::BugReport {
            build,
            text: o.text.chars().take(BUG_TEXT_MAX).collect(),
            meta,
            files,
        };
        let job = Job {
            addr,
            msg,
            data,
            text,
            lost_save,
        };
        if self.free() && !self.early(Instant::now()) {
            self.launch(job);
        } else {
            self.queue.push_back(job);
        }
    }

    fn launch(&mut self, j: Job) {
        self.sending(j.lost_save);
        self.sent = j.text;
        self.next_at = Some(Instant::now() + NEXT);
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let r = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())
                .and_then(|rt| rt.block_on(upload(&j.addr, &j.msg, &j.data)));
            let _ = tx.send(r);
        });
    }

    fn hit(&self, g: &Geom, x: i32, y: i32) -> Option<Hit> {
        if self.modal() {
            if inside(g.field, x, y) {
                return Some(Hit::Field);
            }
            if let Some(i) = (0..3).find(|&i| inside(g.checks[i], x, y)) {
                return Some(Hit::Check(i));
            }
            if inside(g.send, x, y) {
                return Some(Hit::Send);
            }
            if inside(g.cancel, x, y) {
                return Some(Hit::Cancel);
            }
            return None;
        }
        (self.phase == Phase::Closed && self.on && inside(g.tab, x, y)).then_some(Hit::Tab)
    }

    /// Мышь двинулась. `true` — под мышью часть окна или язычка (курсор игры — обычный).
    pub fn hover(&mut self, g: &Geom, x: i32, y: i32, tab_shown: bool) -> bool {
        let h = self.hit(g, x, y).filter(|h| *h != Hit::Tab || tab_shown);
        if h != self.hover {
            self.hover = h;
            self.touch();
        }
        h.is_some()
    }

    /// Левая кнопка нажата: `true` — щелчок окну или язычку (игре не идёт). Открытое окно забирает любой щелчок.
    pub fn mouse_down(&mut self, g: &Geom, x: i32, y: i32, tab_shown: bool) -> bool {
        let h = self.hit(g, x, y).filter(|h| *h != Hit::Tab || tab_shown);
        if h == Some(Hit::Field) {
            self.place_caret(g, x, y);
        }
        if h.is_some() || self.modal() {
            self.down = h;
            self.touch();
            return true;
        }
        false
    }

    /// Левая кнопка отпущена: щелчок по той же части, что и нажатие.
    pub fn mouse_up(&mut self, g: &Geom, x: i32, y: i32, now: Instant) -> (bool, Option<Act>) {
        let Some(d) = self.down.take() else {
            return (self.modal(), None);
        };
        self.touch();
        if self.hit(g, x, y) != Some(d) {
            return (true, None);
        }
        let act = match d {
            Hit::Tab => self.start(),
            Hit::Check(i) => {
                self.checks[i] = !self.checks[i];
                None
            }
            Hit::Send => self.send(now),
            Hit::Cancel => self.close(),
            Hit::Field => None,
        };
        (true, act)
    }

    /// Колесо над окном листает поле.
    pub fn wheel(&mut self, lines: f32) -> bool {
        if !self.modal() {
            return false;
        }
        let n = self.lines(self.inner_w()).len();
        let vis = self.visible_lines();
        if lines > 0.0 {
            self.first = self.first.saturating_sub(lines.round() as usize);
        } else {
            self.first = (self.first + (-lines).round() as usize).min(n.saturating_sub(vis));
        }
        self.touch();
        true
    }

    fn line_h(&self) -> i32 {
        (self.lay.font_px * 1.45).round() as i32
    }

    fn inner_w(&self) -> i32 {
        let l = &self.lay;
        l.window_size.0
            - 2 * l.pad_side
            - (l.field_nine[0] + l.field_nine[2]) as i32
            - 2 * l.field_text
    }

    fn visible_lines(&self) -> usize {
        ((self.lay.field_h - 16) / self.line_h()).max(1) as usize
    }

    /// Строки поля с переносом по словам: начало и конец каждой (номера знаков, конец без перевода строки).
    pub fn lines(&self, maxw: i32) -> Vec<(usize, usize)> {
        let chars: Vec<char> = self.text.chars().collect();
        let Some(f) = &self.font else {
            return vec![(0, chars.len())];
        };
        let px = self.lay.font_px;
        let mut out = Vec::new();
        let mut start = 0;
        while start <= chars.len() {
            let mut w = 0.0f32;
            let mut end = start;
            let mut last_space = None;
            while end < chars.len() && chars[end] != '\n' {
                let cw = f.metrics(chars[end], px).advance_width;
                if w + cw > maxw as f32 && end > start {
                    break;
                }
                if chars[end] == ' ' {
                    last_space = Some(end);
                }
                w += cw;
                end += 1;
            }
            if end < chars.len() && chars[end] == '\n' {
                out.push((start, end));
                start = end + 1;
                continue;
            }
            if end >= chars.len() {
                out.push((start, chars.len()));
                break;
            }
            // Перенос по слову: строка кончается пробелом, следующая — со слова.
            match last_space {
                Some(sp) if sp > start => {
                    out.push((start, sp));
                    start = sp + 1;
                }
                _ => {
                    out.push((start, end));
                    start = end;
                }
            }
        }
        out
    }

    /// Строка каретки.
    fn caret_line(&self, lines: &[(usize, usize)]) -> usize {
        lines.iter().rposition(|&(s, _)| s <= self.pos).unwrap_or(0)
    }

    /// Первая видимая строка — чтобы каретка была видна.
    fn follow_caret(&mut self) {
        let lines = self.lines(self.inner_w());
        let cl = self.caret_line(&lines);
        let vis = self.visible_lines();
        if cl < self.first {
            self.first = cl;
        } else if cl >= self.first + vis {
            self.first = cl + 1 - vis;
        }
    }

    fn place_caret(&mut self, g: &Geom, x: i32, y: i32) {
        let lines = self.lines(self.inner_w());
        let row = ((y - g.field.1 - 8) / self.line_h()).max(0) as usize + self.first;
        let Some(&(s, e)) = lines.get(row.min(lines.len().saturating_sub(1))) else {
            return;
        };
        let chars: Vec<char> = self.text.chars().collect();
        let x0 = g.field.0 + self.lay.field_nine[0] as i32 + self.lay.field_text;
        let mut pos = s;
        if let Some(f) = &self.font {
            let mut w = 0.0f32;
            while pos < e {
                let cw = f.metrics(chars[pos], self.lay.font_px).advance_width;
                if x0 as f32 + w + cw / 2.0 > x as f32 {
                    break;
                }
                w += cw;
                pos += 1;
            }
        }
        self.pos = pos;
        self.caret_at = Instant::now();
    }

    fn insert(&mut self, t: &str) {
        let typed: Vec<char> = t
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect();
        let mut chars: Vec<char> = self.text.chars().collect();
        for c in typed {
            if chars.len() >= BUG_TEXT_MAX {
                break;
            }
            chars.insert(self.pos.min(chars.len()), c);
            self.pos += 1;
        }
        self.text = chars.into_iter().collect();
    }

    /// Клавиша окну: `None` — окно не модально; `Some(act)` — съедена.
    pub fn key(
        &mut self,
        k: &winit::keyboard::Key,
        ctrl: bool,
        now: Instant,
    ) -> Option<Option<Act>> {
        use winit::keyboard::{Key, NamedKey};
        if !self.modal() {
            return None;
        }
        if self.phase == Phase::Waiting {
            if matches!(k, Key::Named(NamedKey::Escape)) && matches!(self.save, Save::Asked(_)) {
                self.save = Save::Failed("отправлено, не дожидаясь его".into());
                return Some(self.tick(now));
            }
            return Some(None);
        }
        self.caret_at = now;
        let n = self.text.chars().count();
        let act = match k {
            Key::Named(NamedKey::Escape) => self.close(),
            Key::Named(NamedKey::Enter) if ctrl => self.send(now),
            Key::Named(NamedKey::Enter) => {
                self.insert("\n");
                None
            }
            Key::Named(NamedKey::Backspace) => {
                if self.pos > 0 {
                    let mut chars: Vec<char> = self.text.chars().collect();
                    chars.remove(self.pos - 1);
                    self.pos -= 1;
                    self.text = chars.into_iter().collect();
                }
                None
            }
            Key::Named(NamedKey::Delete) => {
                if self.pos < n {
                    let mut chars: Vec<char> = self.text.chars().collect();
                    chars.remove(self.pos);
                    self.text = chars.into_iter().collect();
                }
                None
            }
            Key::Named(NamedKey::ArrowLeft) => {
                self.pos = self.pos.saturating_sub(1);
                None
            }
            Key::Named(NamedKey::ArrowRight) => {
                self.pos = (self.pos + 1).min(n);
                None
            }
            Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown) => {
                let lines = self.lines(self.inner_w());
                let cl = self.caret_line(&lines);
                let col = self.pos - lines[cl].0;
                let to = if matches!(k, Key::Named(NamedKey::ArrowUp)) {
                    cl.checked_sub(1)
                } else {
                    (cl + 1 < lines.len()).then_some(cl + 1)
                };
                if let Some(t) = to {
                    self.pos = (lines[t].0 + col).min(lines[t].1);
                }
                None
            }
            Key::Named(NamedKey::Home) => {
                let lines = self.lines(self.inner_w());
                self.pos = lines[self.caret_line(&lines)].0;
                None
            }
            Key::Named(NamedKey::End) => {
                let lines = self.lines(self.inner_w());
                self.pos = lines[self.caret_line(&lines)].1;
                None
            }
            Key::Named(NamedKey::Space) if !ctrl => {
                self.insert(" ");
                None
            }
            Key::Character(t) if ctrl => {
                if matches!(t.to_lowercase().as_str(), "v" | "м")
                    && let Some(s) = crate::clipboard::get_text()
                {
                    self.insert(&s.replace("\r\n", "\n").replace('\r', "\n"));
                }
                None
            }
            Key::Character(t) => {
                self.insert(t);
                None
            }
            _ => None,
        };
        self.follow_caret();
        self.touch();
        Some(act)
    }

    /// Набор без клавиатуры (шаги без рук).
    pub fn type_text(&mut self, t: &str) {
        if self.phase == Phase::Open {
            self.insert(t);
            self.follow_caret();
            self.touch();
        }
    }

    fn caret_on(&self, now: Instant) -> bool {
        (now.duration_since(self.caret_at).as_millis() / 500).is_multiple_of(2)
    }

    /// Спрайты для экрана `sw × sh`: язычок (`tab_shown`), окно, уведомление. Каждый —
    /// номер (0, 1, 2), картинка, левый верхний угол, новая ли картинка.
    pub fn sprites(
        &mut self,
        sw: i32,
        sh: i32,
        now: Instant,
        tab_shown: bool,
    ) -> Vec<(usize, Rgba, i32, i32, bool)> {
        if self.atlas.is_none() || self.font.is_none() {
            return vec![];
        }
        let g = self.lay.geom(sw, sh);
        let mut out = Vec::new();
        let caret = self.phase == Phase::Open && self.caret_on(now);
        let key = (self.rev * 2 + u64::from(caret), sw, sh);
        let shown = [
            tab_shown && self.on && self.phase == Phase::Closed,
            self.modal(),
            self.toast.is_some(),
        ];
        for (i, rect) in [g.tab, g.window, g.toast].into_iter().enumerate() {
            if !shown[i] {
                continue;
            }
            let changed = self.built[i] != Some(key);
            if changed {
                self.imgs[i] = match i {
                    0 => self.render_tab(),
                    1 => self.render_window(&g, caret),
                    _ => self.render_toast(),
                };
                self.built[i] = Some(key);
            }
            let im = &self.imgs[i];
            out.push((
                i,
                Rgba {
                    w: im.width(),
                    h: im.height(),
                    px: im.as_raw().clone(),
                },
                rect.0,
                rect.1,
                changed,
            ));
        }
        out
    }

    fn part(&self, p: Part) -> Img {
        self.atlas
            .as_ref()
            .map_or_else(|| Img::new(1, 1), |a| crop(a, p))
    }

    fn render_tab(&self) -> Img {
        let st = match (self.down, self.hover) {
            (Some(Hit::Tab), _) => 2,
            (_, Some(Hit::Tab)) => 1,
            _ => 0,
        };
        self.part(self.lay.tab[st])
    }

    fn render_window(&self, g: &Geom, caret: bool) -> Img {
        let lay = &self.lay;
        let (Some(font), Some(bold)) = (&self.font, &self.bold) else {
            return Img::new(1, 1);
        };
        let (wx, wy, ww, wh) = g.window;
        let mut im = nine(
            &self.part(lay.window),
            lay.window_nine,
            ww as u32,
            wh as u32,
        );
        let rel = |r: Rect| (r.0 - wx, r.1 - wy, r.2, r.3);
        // Заголовок: жук в гнезде и надпись.
        let (sx, sy, sr) = lay.title_socket;
        let bug = tinted(&self.part(lay.glyphs[0]), lay.c_glyph);
        let k = (sr as f32 * 1.4 / bug.height().max(1) as f32).min(1.0);
        let bug = image::imageops::resize(
            &bug,
            ((bug.width() as f32 * k).round() as u32).max(1),
            ((bug.height() as f32 * k).round() as u32).max(1),
            image::imageops::FilterType::Triangle,
        );
        blit(
            &mut im,
            &bug,
            sx - bug.width() as i32 / 2,
            sy - bug.height() as i32 / 2,
            1.0,
        );
        let title = "СООБЩИТЬ ОБ ОШИБКЕ";
        let tw = text_w(bold, lay.title_px, title);
        let tx = (sx + sr + ww - tw) / 2;
        draw_text(
            &mut im,
            bold,
            lay.title_px,
            (tx, sy - (lay.title_px * 0.6) as i32),
            title,
            lay.c_title,
            true,
        );
        // Поле.
        let f = rel(g.field);
        draw_text(
            &mut im,
            font,
            lay.font_px,
            (f.0, f.1 - LABEL_H + 2),
            "Что случилось?",
            lay.c_label,
            true,
        );
        let fimg = nine(
            &self.part(lay.field[1]),
            lay.field_nine,
            f.2 as u32,
            f.3 as u32,
        );
        blit(&mut im, &fimg, f.0, f.1, 1.0);
        let x0 = f.0 + lay.field_nine[0] as i32 + lay.field_text;
        let y0 = f.1 + 8;
        let lh = self.line_h();
        let lines = self.lines(self.inner_w());
        let chars: Vec<char> = self.text.chars().collect();
        if chars.is_empty() {
            draw_text(
                &mut im,
                font,
                lay.font_px,
                (x0, y0),
                "Опишите, что произошло и что вы делали перед этим.",
                lay.c_meta,
                false,
            );
        }
        let cl = self.caret_line(&lines);
        for (row, &(s, e)) in lines
            .iter()
            .enumerate()
            .skip(self.first)
            .take(self.visible_lines())
        {
            let y = y0 + (row - self.first) as i32 * lh;
            let line: String = chars[s..e].iter().collect();
            draw_text(&mut im, font, lay.font_px, (x0, y), &line, lay.c_text, true);
            if caret && row == cl {
                let before: String = chars[s..self.pos.clamp(s, e)].iter().collect();
                let cx = x0 + text_w(font, lay.font_px, &before);
                for yy in y..y + lay.font_px as i32 + 2 {
                    over(&mut im, cx, yy, rgb3(lay.c_text), 1.0);
                }
            }
        }
        // Флажки.
        let names = [
            ("Снимок экрана", self.shot.is_some()),
            ("Сохранение", !matches!(self.save, Save::Failed(_))),
            ("Журнал", self.log_ok),
        ];
        for (i, &(name, have)) in names.iter().enumerate() {
            let r = rel(g.checks[i]);
            let st = if self.checks[i] {
                2
            } else if self.hover == Some(Hit::Check(i)) {
                1
            } else {
                0
            };
            let b = self.part(lay.boxes[st]);
            blit(&mut im, &b, r.0, r.1, 1.0);
            let gl = tinted(&self.part(lay.glyphs[i + 1]), lay.c_glyph);
            // У трёх состояний рамки разная ширина. При нажатии подпись
            // и значок не должны сдвигаться вслед за рамкой.
            let gx = r.0
                + lay
                    .boxes
                    .iter()
                    .map(|x| x.2 as i32)
                    .max()
                    .unwrap_or_default()
                + 11;
            blit(&mut im, &gl, gx, r.1 + (r.3 - gl.height() as i32) / 2, 1.0);
            let label = if have {
                name.to_string()
            } else {
                format!("{name} (нет)")
            };
            let col = if have { lay.c_title } else { lay.c_meta };
            let x = gx + gl.width() as i32 + 7;
            let px = fit_text(font, lay.font_px, &label, r.0 + r.2 - x);
            let ty = r.1 + (r.3 - px as i32) / 2 - 1;
            draw_text(&mut im, font, px, (x, ty), &label, col, true);
        }
        let px = (lay.font_px - 2.).clamp(8., 12.);
        if self.log_ok {
            draw_text(
                &mut im,
                font,
                fit_text(font, px, HINT, f.2),
                (f.0, g.meta_y - wy - HINT_H + 2),
                HINT,
                lay.c_meta,
                false,
            );
        }
        let lines = meta_lines(font, px, &self.meta, f.2);
        let y = g.meta_y - wy + if lines[1].is_empty() { 6 } else { 0 };
        for (i, s) in lines.into_iter().enumerate() {
            draw_text(
                &mut im,
                font,
                fit_text(font, px, s, f.2),
                (f.0, y + i as i32 * 14),
                s,
                lay.c_meta,
                false,
            );
        }
        // Кнопки.
        for (hit, r, label) in [
            (Hit::Send, g.send, "ОТПРАВИТЬ"),
            (Hit::Cancel, g.cancel, "ОТМЕНА"),
        ] {
            let st = if self.down == Some(hit) && self.hover == Some(hit) {
                2
            } else if self.hover == Some(hit) {
                1
            } else {
                0
            };
            let r = rel(r);
            let b = nine(
                &self.part(lay.button[st]),
                lay.button_nine,
                r.2 as u32,
                r.3 as u32,
            );
            blit(&mut im, &b, r.0, r.1, 1.0);
            let px = lay.font_px + 2.0;
            let lw = text_w(bold, px, label);
            draw_text(
                &mut im,
                bold,
                px,
                (r.0 + (r.2 - lw) / 2, r.1 + (r.3 - px as i32) / 2 - 1),
                label,
                lay.c_button,
                false,
            );
        }
        if self.phase == Phase::Waiting {
            let s = "Ждём сохранение от сервера... Esc - отправить без него";
            let w = text_w(font, lay.font_px, s);
            draw_text(
                &mut im,
                font,
                lay.font_px,
                ((ww - w) / 2, g.send.1 - wy - lh),
                s,
                lay.c_label,
                true,
            );
        }
        im
    }

    fn render_toast(&self) -> Img {
        let lay = &self.lay;
        let (Some(t), Some(bold)) = (&self.toast, &self.bold) else {
            return Img::new(1, 1);
        };
        let (tw, th) = lay.toast_size;
        let mut im = nine(&self.part(lay.toast), lay.toast_nine, tw as u32, th as u32);
        let (sx, sy, _) = lay.toast_socket;
        let k = th as f32 / lay.toast.3.max(1) as f32;
        let (sx, sy) = ((sx as f32 * k) as i32, (sy as f32 * k) as i32);
        let (gi, col) = match t.ok {
            Some(true) => (4, lay.c_ok),
            Some(false) => (5, lay.c_fail),
            None => (0, lay.c_glyph),
        };
        let gl = tinted(&self.part(lay.glyphs[gi]), col);
        blit(
            &mut im,
            &gl,
            sx - gl.width() as i32 / 2,
            sy - gl.height() as i32 / 2,
            1.0,
        );
        let x = lay.toast_nine[0] as i32;
        let px = lay.font_px;
        let mut s = t.text.clone();
        while !s.is_empty() && text_w(bold, px, &s) > tw - x - 24 {
            s.pop();
        }
        draw_text(
            &mut im,
            bold,
            px,
            (x, (th - px as i32) / 2 - 1),
            &s,
            lay.c_title,
            true,
        );
        im
    }
}

/// Просили приложить сохранение, а отчёт идёт без него — почему. Партии нет — сохранения никто и не ждал.
fn lost_save(o: &Outgoing) -> Option<String> {
    o.save_note.clone().filter(|w| w != NO_PARTY)
}

/// Отчёт хабу: опись, вложения кусками, ответ — номер отчёта. Ответ читается и пока вложения идут: отказ сервер шлёт
/// сразу, и после него запись обрывается.
async fn upload(addr: &str, msg: &ClientMsg, data: &[Vec<u8>]) -> Result<u32, String> {
    let s = match tokio::time::timeout(CONNECT, tokio::net::TcpStream::connect(addr)).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return Err(format!("нет связи с сервером {addr}: {e}")),
        Err(_) => return Err(format!("сервер {addr} не отвечает")),
    };
    let _ = s.set_nodelay(true);
    transfer(s, addr, msg, data, REPLY).await
}

async fn transfer(
    stream: impl tokio::io::AsyncRead + tokio::io::AsyncWrite,
    addr: &str,
    msg: &ClientMsg,
    data: &[Vec<u8>],
    write_limit: Duration,
) -> Result<u32, String> {
    let io = |e: mv_proto::NetError| format!("связь с сервером {addr}: {e}");
    let (mut r, mut w) = tokio::io::split(stream);
    let read = read_msg::<_, ServerMsg>(&mut r);
    tokio::pin!(read);
    let write = async {
        let stalled = |_| std::io::Error::from(std::io::ErrorKind::TimedOut);
        tokio::time::timeout(write_limit, write_msg(&mut w, msg))
            .await
            .map_err(stalled)??;
        for c in data.iter().flat_map(|d| d.chunks(HUB_CHUNK)) {
            tokio::time::timeout(
                write_limit,
                write_msg(&mut w, &ClientMsg::BugChunk(c.to_vec())),
            )
            .await
            .map_err(stalled)??;
        }
        Ok::<(), mv_proto::NetError>(())
    };
    let answer = tokio::select! {
        biased;
        m = &mut read => Ok(m),
        sent = write => match sent {
            Ok(()) => tokio::time::timeout(REPLY, read).await,
            // Связь рвётся и после отказа: причина могла уже прийти.
            Err(e) => match tokio::time::timeout(LATE, read).await {
                Ok(Ok(m)) => Ok(Ok(m)),
                _ => return Err(io(e)),
            },
        },
    };
    match answer {
        Ok(Ok(ServerMsg::BugAccepted { id })) => Ok(id),
        Ok(Ok(ServerMsg::Error(e))) => Err(e),
        Ok(Ok(_)) => Err(format!("{addr} ответил не приёмом отчёта")),
        Ok(Err(_)) => Err(format!(
            "сервер {addr} закрыл связь, не приняв отчёт (обрыв или старая версия)"
        )),
        Err(_) => Err(format!("сервер {addr} не ответил")),
    }
}

/// Отчёт об ошибке поверх экранов клиента: язычок, окно и уведомление с их картинками. Хозяин (игра, главное меню, бой
/// аркады из меню) каждый кадр зовёт [`Layer::step`], исполняет действия через [`Layer::act`] и рисует [`Layer::draw`].
#[derive(Default)]
pub struct Layer {
    bug: BugReport,
    tex: [Option<crate::gfx::TexId>; 3],
    grab_at: Option<Instant>,
}

impl std::ops::Deref for Layer {
    type Target = BugReport;
    fn deref(&self) -> &BugReport {
        &self.bug
    }
}

impl std::ops::DerefMut for Layer {
    fn deref_mut(&mut self) -> &mut BugReport {
        &mut self.bug
    }
}

impl Layer {
    /// Экран сменился, и его картинки освобождены: свои — загрузить заново. Ждущий итог
    /// отправки остаётся.
    pub fn screen_changed(&mut self) {
        self.tex = Default::default();
    }

    /// Начало кадра: вид (`read` — файл пакета), снимок без язычка, сроки. Что просит окно — хозяину для [`Self::act`].
    pub fn step(
        &mut self,
        gfx: &mut crate::gfx::Gfx,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Vec<Act> {
        self.bug.on = super::settings::live().bug_button;
        self.bug.load(read);
        let now = Instant::now();
        let mut acts = Vec::new();
        // Язычок нажат: этот кадр (без язычка) снимается; снят — окно; не вышло за секунду — окно без снимка.
        if self.bug.phase == Phase::Grab {
            match (gfx.grabbed.take(), self.grab_at) {
                (Some(im), _) => acts.extend(self.bug.set_shot(Some(&im), now)),
                (None, None) => {
                    gfx.grab_pending = true;
                    self.grab_at = Some(now);
                }
                (None, Some(t)) if now.duration_since(t) > Duration::from_secs(1) => {
                    acts.extend(self.bug.set_shot(None, now));
                }
                _ => {}
            }
        }
        acts.extend(self.bug.tick(now));
        acts
    }

    /// Действие окна; ответ — строка журнала. `meta` — служебная строка отчёта; `save` — попросить сервер партии о
    /// сохранении (`None` — партии нет, отчёт уходит без него).
    pub fn act(
        &mut self,
        a: Act,
        meta: impl FnOnce() -> String,
        save: Option<&dyn Fn()>,
    ) -> String {
        match a {
            Act::Grab => {
                self.grab_at = None;
                "отчёт об ошибке: язычок".into()
            }
            Act::AskSave => {
                self.grab_at = None;
                self.bug.meta = meta();
                self.bug.log_ok = has_log();
                match save {
                    Some(ask) => {
                        ask();
                        "отчёт об ошибке: окно открыто, сохранение запрошено".into()
                    }
                    None => {
                        self.bug.set_save(Vec::new(), Some(NO_PARTY.into()));
                        "отчёт об ошибке: окно открыто, партии нет".into()
                    }
                }
            }
            Act::Closed => "отчёт об ошибке: окно закрыто".into(),
            Act::Send(o) => {
                let addr = std::env::var("MV_BUG_SERVER")
                    .ok()
                    .and_then(|v| super::settings::server_addr(&v))
                    .or_else(super::settings::server)
                    .unwrap_or_else(|| super::settings::DEFAULT_SERVER.to_string());
                let build = crate::selfupdate::local_build()
                    .unwrap_or_else(|| "не из комплекта".to_string());
                let log = o.log.then(|| log_tail(8 << 20)).flatten().map(|d| {
                    let home = std::env::var("USERPROFILE").ok();
                    let ours = [addr.as_str(), super::settings::DEFAULT_SERVER];
                    let ours = ours.map(|a| a.rsplit_once(':').map_or(a, |x| x.0));
                    let ours: Vec<IpAddr> = ours.iter().filter_map(|h| h.parse().ok()).collect();
                    clean_log(&String::from_utf8_lossy(&d), home.as_deref(), &ours).into_bytes()
                });
                let said = format!(
                    "отчёт об ошибке: отправка на {addr}, текст {} знаков, снимок {}, сохранение {}, журнал {}",
                    o.text.chars().count(),
                    o.shot.as_ref().map_or(0, Vec::len),
                    o.save.as_ref().map_or(0, Vec::len),
                    log.as_ref().map_or(0, Vec::len)
                );
                let meta = self.bug.meta.clone();
                self.bug.dispatch(addr, build, meta, o, log);
                said
            }
        }
    }

    /// Язычок (`tab` — показать), окно и уведомление — поверх кадра `out`.
    pub fn draw(&mut self, gfx: &mut crate::gfx::Gfx, out: &mut Vec<crate::gfx::Draw>, tab: bool) {
        use crate::gfx::{Draw, Inst, Pipe};
        let (w, h) = gfx.size();
        for (i, im, x, y, changed) in self.bug.sprites(w as i32, h as i32, Instant::now(), tab) {
            if changed || self.tex[i].is_none() {
                self.tex[i] = Some(match self.tex[i] {
                    Some(t) => gfx.update(t, &im),
                    None => gfx.upload(&im),
                });
            }
            let Some(t) = self.tex[i] else { continue };
            let (w, h) = gfx.tex_size(t);
            out.push(Draw {
                tex: t,
                pipe: Pipe::Sprite,
                inst: Inst {
                    center: [x as f32 + w / 2.0, y as f32 + h / 2.0],
                    half: [w / 2.0, h / 2.0],
                    rot: 0.0,
                    color: [1.0; 4],
                    extra: [0.0; 4],
                    uv: [0.0, 0.0, 1.0, 1.0],
                },
            });
        }
    }

    /// Окно, снимок, отправка или уведомление: кадры нужны без остановки.
    pub fn busy(&self) -> bool {
        self.bug.phase != Phase::Closed || self.bug.toast.is_some() || !self.bug.free()
    }
}

/// Служебная строка отчёта: кто и где (`place`), сборка, протокол, моды, размер экрана.
pub fn meta(place: &str, (w, h): (f32, f32)) -> String {
    let build = crate::selfupdate::local_build().unwrap_or_else(|| "не из комплекта".to_string());
    let mods = super::settings::game_dir().map_or(0, |d| mv_data::install::chosen_mods(&d).len());
    format!(
        "{place} · сборка {build} · протокол {} · моды: {mods} · экран {w}x{h}",
        mv_proto::PROTOCOL
    )
}

/// Журнал клиента: `Документы\Multiverse\mv-client.log` (его пишет клиент, запущенный двойным щелчком).
pub fn log_path() -> Option<std::path::PathBuf> {
    super::main_menu::profile_dir().map(|p| p.join("mv-client.log"))
}

/// Журнал этого запуска. Второй запуск игры переименовывает прежний журнал и заводит свой, и по имени в отчёт попадал
/// чужой — поэтому свой открыт с начала работы.
static OWN_LOG: std::sync::Mutex<Option<std::fs::File>> = std::sync::Mutex::new(None);

/// Запомнить журнал этого запуска.
pub fn own_log(path: &std::path::Path) {
    if let (Ok(f), Ok(mut own)) = (std::fs::File::open(path), OWN_LOG.lock()) {
        *own = Some(f);
    }
}

/// Журнал есть — его можно приложить.
fn has_log() -> bool {
    OWN_LOG.lock().is_ok_and(|f| f.is_some()) || log_path().is_some_and(|p| fresh_log(&p))
}

/// Журнал без личного: папка пользователя `home` — `%USERPROFILE%`, адреса, кроме своего
/// компьютера и серверов `ours`, — «адрес N» (один и тот же — под одним номером).
fn clean_log(text: &str, home: Option<&str>, ours: &[IpAddr]) -> String {
    // Старый клиент печатал всю команду MatrixGame, включая жетон места и имя игрока.
    let mut text = text
        .split_inclusive('\n')
        .filter(|line| !line.to_ascii_lowercase().contains("-seattoken"))
        .filter(|line| {
            !line.contains("поиск инфоцентра: «") && !line.contains("→ поиск: категория ")
        })
        .collect::<String>();
    if let Some(home) = home
        .map(|h| h.trim_end_matches(['\\', '/']))
        .filter(|h| h.len() > 3)
    {
        // Путь пишут и через `/`, и с удвоенной чертой (`{:?}`).
        for h in [
            home.to_string(),
            home.replace('\\', "/"),
            home.replace('\\', "\\\\"),
        ] {
            text = replace_path(&text, &h, "%USERPROFILE%");
        }
    }
    let part = |c: char| c.is_ascii_hexdigit() || matches!(c, '.' | ':');
    let mut seen: Vec<IpAddr> = Vec::new();
    let mut out = String::with_capacity(text.len());
    let mut before = ' ';
    let mut rest = text.as_str();
    while let Some(c) = rest.chars().next() {
        if !part(c) || c == '.' || before.is_alphanumeric() || matches!(before, '.' | '_') {
            out.push(c);
            before = c;
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let run = &rest[..rest.find(|c| !part(c)).unwrap_or(rest.len())];
        // Адрес целиком или с портом; точка и двоеточие после него — уже текст.
        let whole = run.trim_end_matches(['.', ':']);
        let host = whole.rsplit_once(':').map_or("", |x| x.0);
        let found = [whole, host].into_iter().find_map(|a| {
            let ip: IpAddr = a.parse().ok()?;
            Some((a.len(), ip.to_canonical()))
        });
        match found {
            Some((len, ip)) if !ip.is_loopback() && !ip.is_unspecified() && !ours.contains(&ip) => {
                let n = seen.iter().position(|x| *x == ip).unwrap_or_else(|| {
                    seen.push(ip);
                    seen.len() - 1
                });
                out.push_str(&format!("<адрес {}>", n + 1));
                out.push_str(&run[len..]);
            }
            _ => out.push_str(run),
        }
        before = run.chars().last().unwrap_or(' ');
        rest = &rest[run.len()..];
    }
    out
}

/// Все вхождения пути `path` (без различия регистра, до конца имени папки) — на `to`.
fn replace_path(text: &str, path: &str, to: &str) -> String {
    let want: Vec<char> = path.to_lowercase().chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let mut it = rest.chars();
        let same = (want.iter()).all(|w| it.next().is_some_and(|c| c.to_lowercase().eq([*w])));
        let end = it.as_str();
        if same && !end.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '-')) {
            out.push_str(to);
            rest = end;
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// Начало работы программы: до него журнал на диске — прошлого запуска.
static STARTED: std::sync::OnceLock<std::time::SystemTime> = std::sync::OnceLock::new();

/// Запомнить начало работы; зовёт `main` первым делом.
pub fn started() {
    STARTED.get_or_init(std::time::SystemTime::now);
}

/// Файл журнала — этого запуска. Клиент, запущенный из консоли, пишет в неё, а на диске остаётся журнал прошлого раза:
/// к восьми отчётам подряд приложился один и тот же.
fn fresh_log(path: &std::path::Path) -> bool {
    written_since(path, STARTED.get().copied())
}

fn written_since(path: &std::path::Path, start: Option<std::time::SystemTime>) -> bool {
    let written = std::fs::metadata(path).and_then(|m| m.modified());
    written.is_ok_and(|t| start.is_none_or(|s| t >= s))
}

/// Хвост журнала клиента — до `max` байт, с начала строки; нет файла — `None`.
pub fn log_tail(max: usize) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let d = match OWN_LOG.lock().ok()?.as_mut() {
        Some(f) => {
            let mut d = Vec::new();
            f.seek(SeekFrom::Start(0)).ok()?;
            f.read_to_end(&mut d).ok()?;
            d
        }
        None => std::fs::read(log_path().filter(|p| fresh_log(p))?).ok()?,
    };
    let cut = d.len().saturating_sub(max);
    // Обрезанная строка — без начала: в ней остался бы обрывок пути с именем пользователя.
    let line = match cut {
        0 => 0,
        _ => d[cut..]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(0, |k| k + 1),
    };
    Some(d[cut + line..].to_vec())
}
