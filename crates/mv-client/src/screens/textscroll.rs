//! Прокрутка: окно с надписью, которая растёт по тексту, и полоса прокрутки.
//!
//! Окна текста ([`Win`]): разговор — панель `TextScroll` с надписью `TalkText` у правительства и на станции, полоса — стиль `Style.ScrollBar.2V1` в `RectBarY` панели (380,70…397,385
//! от `PanelTalk`); описание на экранах запуска боёв и квестов — `MessageWindow` (`PanelScrollBar`) с надписью
//! `MessageText`, полоса — по `RectBarY` и `StyleBarY` окна (от его родителя). Прокрутка — в начало, когда текст
//! сменился; шаг — строка, страница — высота окна. Полоса видна, если текст выше окна: кнопки «вверх» и «вниз» и
//! бегунок из трёх частей длиной «дорожка × окно / текст» (снимок `v7_20`: бегунок 211 из 271 при тексте ≈ 434).
//!
//! Полоса под мышью ([`Sb`]): картинки частей по состоянию (`N` — обычная, `A` — под мышью, `D` — нажата); нажатие на
//! кнопку — строка, на дорожку выше или ниже бегунка — страница, сразу и с повтором (первый через 500 мс, дальше каждые
//! 50 мс, пока кнопка мыши нажата и мышь над той же частью); бегунок тащится.

use crate::forms::{Form, Kind, Rect};
use mv_media::aft::{self, Font};

/// Прямоугольник полосы от `PanelTalk` (`RectBarY`: x1, y1, x2, y2) и высота кнопок «вверх» / «вниз».
const BAR: (i32, i32, i32, i32) = (380, 70, 397, 385);
const BTN_H: i32 = 22;
/// Размер картинки по ключу (`Res::frame`): концы бегунка.
type Frame<'a> = &'a dyn Fn(&str) -> Option<(i32, i32, u32, u32)>;
/// Наименьшая длина бегунка, если картинок концов нет.
const MIN_THUMB: i32 = 12;
/// Повтор нажатия: первый через 500 мс, дальше каждые 50 мс.
const REPEAT_FIRST_MS: u64 = 500;
const REPEAT_MS: u64 = 50;

/// Окно прокрутки текста: окно `win` (обрезает), надпись `text` в нём, метка узлов полосы `tag`.
#[derive(Clone, Copy, Debug)]
pub struct Win {
    pub win: &'static str,
    pub text: &'static str,
    pub tag: &'static str,
}

/// Разговор: окно `TextScroll`, полоса — в `PanelTalk` по [`BAR`].
pub const TALK: Win = Win {
    win: "TextScroll",
    text: "TalkText",
    tag: "",
};

/// Описание на экранах запуска боёв и квестов: `MessageWindow` с надписью `MessageText`.
pub const MESSAGE: Win = Win {
    win: "MessageWindow",
    text: "MessageText",
    tag: "Msg",
};

/// Где что лежит: окно, надпись, панель полосы, прямоугольник полосы от панели и стиль полосы.
struct Place {
    win: usize,
    text: usize,
    panel: usize,
    bar: (i32, i32, i32, i32),
    style: String,
}

fn place(f: &Form, w: &Win) -> Option<Place> {
    let win = f.find(w.win)?;
    let text = f.find(w.text)?;
    // У ML.Talk свой RectBarY прямо у TextScroll.
    if w.win == TALK.win && f.find("TalkShip").is_none() {
        // Окно текста выше данных (338) — полоса ниже на столько же.
        let grow = (f.nodes[win].size.1 - 338).max(0);
        return Some(Place {
            win,
            text,
            panel: f.find("PanelTalk")?,
            bar: (BAR.0, BAR.1, BAR.2, BAR.3 + grow),
            style: "2V1".into(),
        });
    }
    let n = &f.nodes[win];
    let (x, y, ww, h) = (n.pos.0, n.pos.1, n.size.0, n.size.1);
    let bar = n
        .param("RectBarY")
        .map(crate::forms::build::ints)
        .filter(|v| v.len() >= 4)
        .map_or((x + ww + 7, y + 3, x + ww + 24, y + h - 3), |v| {
            (v[0], v[1], v[2], v[3])
        });
    let style = n
        .param("StyleBarY")
        .map(|s| s.trim().trim_start_matches("Style.ScrollBar.").to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "2V1".into());
    Some(Place {
        win,
        text,
        panel: n.parent?,
        bar,
        style,
    })
}

fn num(f: &Form, id: usize, k: &str) -> i32 {
    f.nodes[id]
        .p
        .get(k)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// Высота текста при переносе по ширине надписи `w` (как у надписи: ширина переноса `w − 4`, высота += 4).
pub fn text_height(font: &Font, lines: &[String], w: i32) -> i32 {
    let n: usize = lines.iter().map(|l| aft::wrap(font, l, w - 4).len()).sum();
    n.max(1) as i32 * font.line_height() + 4
}

/// Ключ шрифта надписи окна `w` (`Font`).
pub fn font_key(f: &Form, w: &Win) -> Option<String> {
    let id = f.find(w.text)?;
    f.nodes[id].param("Font").map(|s| s.trim().to_string())
}

/// Текст разговора поставлен (`fill`): см. [`reset_in`].
pub fn reset(f: &mut Form, font: &Font, frame: Frame<'_>) {
    reset_in(f, &TALK, font, frame);
}

/// Текст поставлен: высота надписи — по тексту; новый текст — прокрутка в начало, тот же — где была. `frame` — размер
/// картинки по ключу (концы бегунка).
pub fn reset_in(f: &mut Form, w: &Win, font: &Font, frame: Frame<'_>) {
    let Some(p) = place(f, w) else {
        return;
    };
    let view = f.nodes[p.win].size.1;
    let tw = f.nodes[p.text].size.0;
    let content = text_height(font, &f.nodes[p.text].text, tw).max(view);
    let sig = f.nodes[p.text].text.join("\n");
    let same = f.nodes[p.text].p.get("MvTextSig") == Some(&sig);
    let n = &mut f.nodes[p.text];
    n.p.insert("MvTextSig".into(), sig);
    n.p.insert("MvContent".into(), content.to_string());
    n.p.insert("MvLine".into(), font.line_height().to_string());
    n.size.1 = content;
    let top = if same { num(f, p.text, "MvTop") } else { 0 };
    apply(f, w, top, frame);
}

/// Прокрутить разговор: см. [`by_in`].
pub fn by(f: &mut Form, dy: i32, frame: Frame<'_>) -> bool {
    by_in(f, &TALK, dy, frame)
}

/// Прокрутить на `dy` точек (вниз — больше 0); `false` — прокручивать нечего.
pub fn by_in(f: &mut Form, w: &Win, dy: i32, frame: Frame<'_>) -> bool {
    let Some(p) = place(f, w) else {
        return false;
    };
    if num(f, p.text, "MvContent") <= f.nodes[p.win].size.1 {
        return false;
    }
    let top = num(f, p.text, "MvTop") + dy;
    apply(f, w, top, frame);
    true
}

/// Шаг строки и страницы разговора.
pub fn steps(f: &Form) -> (i32, i32) {
    steps_in(f, &TALK)
}

/// Шаг строки (высота строки шрифта) и страницы (высота окна).
pub fn steps_in(f: &Form, w: &Win) -> (i32, i32) {
    match place(f, w) {
        Some(p) => (num(f, p.text, "MvLine").max(1), f.nodes[p.win].size.1),
        None => (15, 338),
    }
}

/// Щелчок по полосе разговора: кнопки — на строку, дорожка выше или ниже бегунка — на страницу; `true` — щелчок
/// полосе.
pub fn click(f: &mut Form, frame: Frame<'_>) -> bool {
    let w = TALK;
    let Some(part) = part_at(f, w.tag, f.mouse) else {
        return false;
    };
    let (line, page) = steps_in(f, &w);
    let dy = part.step(line, page);
    if dy != 0 {
        by_in(f, &w, dy, frame);
    }
    true
}

/// Колесо над окном `w`: `lines` строк по 3 шага (вверх — больше 0); `true` — мышь над окном и прокручивать есть что.
pub fn wheel_in(f: &mut Form, w: &Win, lines: i32, frame: Frame<'_>) -> bool {
    let Some(p) = place(f, w) else {
        return false;
    };
    let (x, y) = f.mouse;
    let over = f.nodes[p.win].clip.has(x, y) || part_at(f, w.tag, (x, y)).is_some();
    let (line, _) = steps_in(f, w);
    over && by_in(f, w, -lines * 3 * line, frame)
}

/// Нажатие кнопки мыши над полосой окна `w`: `true` — полоса взяла мышь.
pub fn down_in(f: &mut Form, w: &Win, sb: &mut Sb, frame: Frame<'_>) -> bool {
    let Some(p) = place(f, w) else {
        return false;
    };
    let top = num(f, p.text, "MvTop");
    let Some(dy) = sb.down(f, w.tag, top, steps_in(f, w)) else {
        return false;
    };
    if dy != 0 {
        by_in(f, w, dy, frame);
    }
    look(f, w.tag, sb);
    true
}

/// Кадр полосы окна `w`: повтор нажатия, таскание бегунка, картинки по состоянию.
pub fn tick_in(f: &mut Form, w: &Win, sb: &mut Sb, now: u64, frame: Frame<'_>) {
    let Some(p) = place(f, w) else {
        return;
    };
    let view = f.nodes[p.win].size.1;
    let content = num(f, p.text, "MvContent").max(view);
    let top = num(f, p.text, "MvTop");
    if let Some(t) = sb.tick(f, w.tag, now, (view, content, top), steps_in(f, w)) {
        apply(f, w, t, frame);
    }
    look(f, w.tag, sb);
}

/// Узел полосы по имени: найти или добавить картинку под `panel` (рисуется поверх серых стрелок данных); `style` —
/// вид картинок `Style.ScrollBar.<style>`, `key` — часть (`Up`, `Down`, `Top`, `Center`, `Bottom`; пусто — дорожка).
fn bar_node(
    f: &mut Form,
    panel: usize,
    name: &str,
    key: &str,
    r: Rect,
    stretch: bool,
    style: &str,
) {
    let id = match f.find(name) {
        Some(id) => id,
        None => {
            let id = f.add_child(panel, Kind::Image, r, -1.0);
            let n = &mut f.nodes[id];
            n.name = name.into();
            if !key.is_empty() {
                n.p.insert("Image".into(), format!("GI,Bm.SB.{style}_{key}N"));
                // Картинки «под мышью» и «нажата» — для предзагрузки (`Res::preload`) и [`look`].
                n.p.insert("MvImageA".into(), format!("GI,Bm.SB.{style}_{key}A"));
                n.p.insert("MvImageD".into(), format!("GI,Bm.SB.{style}_{key}D"));
                n.p.insert("MvSbPart".into(), key.into());
                n.p.insert("MvSbStyle".into(), style.into());
            }
            if stretch {
                n.p.insert("MvStretch".into(), "True".into());
            }
            id
        }
    };
    let n = &mut f.nodes[id];
    n.pos = (r.x, r.y);
    n.size = (r.w, r.h);
    n.active = true;
}

/// Что прокручивает полоса: высота окна, высота содержимого, сдвиг. Полосы форм — у `PanelScrollBar`, способ счёта 1: `Max` — последняя точка содержимого, страницу вычитают только при
/// ограничении. Список окна `ListBox` — такая же панель.
#[derive(Clone, Copy)]
pub struct ScrollRange {
    view: i32,
    content: i32,
    top: i32,
}

impl From<(i32, i32, i32)> for ScrollRange {
    fn from((view, content, top): (i32, i32, i32)) -> Self {
        Self { view, content, top }
    }
}

impl ScrollRange {
    pub fn panel(view: i32, content: i32, top: i32) -> Self {
        Self { view, content, top }
    }

    /// Сдвиг и длина бегунка на дорожке `track`, `least` — верх + низ бегунка.
    fn place(self, track: i32, least: i32) -> (i32, i32) {
        let part = |a: i32, n: i32| (i64::from(track) * i64::from(a) / i64::from(n.max(1))) as i32;
        let len = part(self.view, self.content).max(least).min(track);
        let top = self.top.clamp(0, (self.content - self.view).max(0));
        (part(top, self.content).min(track - len), len)
    }
}

/// Полоса прокрутки стиля `Style.ScrollBar.2V1` в прямоугольнике `r` (`RectBarY`: x1, y1, x2, y2 от `panel`): кнопки
/// «вверх» и «вниз» и бегунок из трёх частей длиной «дорожка × окно / содержимое»; `(view, content, top)` — высота окна,
/// высота содержимого и сдвиг. Не нужна (содержимое не выше окна) — скрыта. Узлы — `MvSb<tag>…`.
pub fn bar(
    f: &mut Form,
    panel: usize,
    r: (i32, i32, i32, i32),
    dims: impl Into<ScrollRange>,
    frame: Frame<'_>,
    tag: &str,
) {
    bar_styled(f, panel, r, dims, frame, tag, "2V1");
}

/// То же для полосы стиля `Style.ScrollBar.<style>`.
pub fn bar_styled(
    f: &mut Form,
    panel: usize,
    r: (i32, i32, i32, i32),
    dims: impl Into<ScrollRange>,
    frame: Frame<'_>,
    tag: &str,
    style: &str,
) {
    let dims = dims.into();
    let ScrollRange {
        view, content, top, ..
    } = dims;
    let names = ["Track", "Up", "Down", "Top", "Center", "Bottom"].map(|n| format!("MvSb{tag}{n}"));
    // В ListBox полоса остаётся с бегунком во всю длину даже у короткого списка.
    if content > view || style == "2PQS2" && view > 0 {
        let dims = ScrollRange {
            content: content.max(view),
            top,
            ..dims
        };
        let (x, w) = (r.0, r.2 - r.0);
        let (y0, y1) = (r.1 + BTN_H, r.3 - BTN_H);
        let track = y1 - y0;
        let cap = |k: &str| frame(&format!("Bm.SB.{style}_{k}")).map(|r| r.3 as i32);
        let caps = (cap("TopN"), cap("BottomN"));
        let least = caps.0.zip(caps.1).map_or(MIN_THUMB, |(t, b)| t + b);
        let (ht, hb) = (caps.0.unwrap_or(4), caps.1.unwrap_or(4));
        let (at, len) = dims.place(track, least);
        let at = y0 + at;
        let mid = (len - ht - hb).max(0);
        for (name, key, rect, stretch) in [
            (&names[0], "", Rect::new(x, y0, w, track), false),
            (&names[1], "Up", Rect::new(x, r.1, w, BTN_H), false),
            (&names[2], "Down", Rect::new(x, y1, w, BTN_H), false),
            (&names[3], "Top", Rect::new(x, at, w, ht), false),
            (&names[4], "Center", Rect::new(x, at + ht, w, mid), true),
            (
                &names[5],
                "Bottom",
                Rect::new(x, at + ht + mid, w, hb),
                false,
            ),
        ] {
            bar_node(f, panel, name, key, rect, stretch, style);
        }
    } else {
        for name in &names {
            if let Some(id) = f.find(name) {
                f.nodes[id].active = false;
            }
        }
    }
    f.relayout();
}

/// Сдвиг надписи на `top` (в пределах) и полоса.
fn apply(f: &mut Form, w: &Win, top: i32, frame: Frame<'_>) {
    let Some(p) = place(f, w) else {
        return;
    };
    let view = f.nodes[p.win].size.1;
    let content = num(f, p.text, "MvContent").max(view);
    let top = top.clamp(0, content - view);
    f.nodes[p.text].p.insert("MvTop".into(), top.to_string());
    f.nodes[p.text].pos.1 = -top;
    bar_styled(
        f,
        p.panel,
        p.bar,
        (view, content, top),
        frame,
        w.tag,
        &p.style,
    );
}

/// Часть полосы.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Up,
    Down,
    /// Дорожка выше бегунка.
    PageUp,
    /// Дорожка ниже бегунка.
    PageDown,
    Thumb,
}

impl Part {
    /// Сдвиг за одно нажатие: кнопки — строка, дорожка — страница, бегунок — 0.
    fn step(self, line: i32, page: i32) -> i32 {
        match self {
            Part::Up => -line,
            Part::Down => line,
            Part::PageUp => -page,
            Part::PageDown => page,
            Part::Thumb => 0,
        }
    }
}

fn sb_rect(f: &Form, tag: &str, part: &str) -> Option<Rect> {
    f.find(&format!("MvSb{tag}{part}"))
        .filter(|&id| f.nodes[id].active)
        .map(|id| f.nodes[id].rect)
}

/// Часть полосы `tag` в точке; полоса скрыта — `None`.
pub fn part_at(f: &Form, tag: &str, (x, y): (i32, i32)) -> Option<Part> {
    let track = sb_rect(f, tag, "Track")?;
    if sb_rect(f, tag, "Up").is_some_and(|r| r.has(x, y)) {
        return Some(Part::Up);
    }
    if sb_rect(f, tag, "Down").is_some_and(|r| r.has(x, y)) {
        return Some(Part::Down);
    }
    if !track.has(x, y) {
        return None;
    }
    let t0 = sb_rect(f, tag, "Top").map_or(track.y, |r| r.y);
    let t1 = sb_rect(f, tag, "Bottom").map_or(t0, |r| r.y + r.h);
    Some(if y < t0 {
        Part::PageUp
    } else if y >= t1 {
        Part::PageDown
    } else {
        Part::Thumb
    })
}

/// Нажатая часть полосы: повтор и таскание бегунка.
#[derive(Default, Debug)]
pub struct Sb {
    pressed: Option<Part>,
    /// Время следующего повтора (мс экрана); `None` — назначить на первом кадре после нажатия.
    next_ms: Option<u64>,
    /// Бегунок взят: y мыши и сдвиг в момент нажатия.
    grab: (i32, i32),
}

impl Sb {
    /// Нажатие кнопки мыши: часть полосы `tag` под мышью — нажата, `Some(сдвиг сразу)`; не над полосой — `None`.
    pub fn down(&mut self, f: &Form, tag: &str, top: i32, (line, page): (i32, i32)) -> Option<i32> {
        let part = part_at(f, tag, f.mouse)?;
        self.pressed = Some(part);
        self.next_ms = None;
        self.grab = (f.mouse.1, top);
        Some(part.step(line, page))
    }

    /// Отпускание: `true` — была нажата часть полосы.
    pub fn up(&mut self) -> bool {
        self.pressed.take().is_some()
    }

    /// Кадр: новый сдвиг от повтора нажатия или таскания бегунка (`None` — без изменений). `(view, content, top)` —
    /// высота окна, содержимого и сдвиг.
    pub fn tick(
        &mut self,
        f: &Form,
        tag: &str,
        now: u64,
        dims: impl Into<ScrollRange>,
        (line, page): (i32, i32),
    ) -> Option<i32> {
        let part = self.pressed?;
        let dims = dims.into();
        let ScrollRange { view, content, top } = dims;
        let max = (content - view).max(0);
        if part == Part::Thumb {
            let track = sb_rect(f, tag, "Track")?;
            // Таскание: точек содержимого на точек дорожки — `Max − Min` на всю дорожку.
            let (span, pixels) = (content - 1, track.h);
            if pixels <= 0 || span <= 0 {
                return None;
            }
            let at = |y: i32| i64::from(y - track.y) * i64::from(span) / i64::from(pixels);
            let t = (i64::from(self.grab.1) - at(self.grab.0) + at(f.mouse.1))
                .clamp(0, i64::from(max)) as i32;
            return (t != top).then_some(t);
        }
        let Some(next) = self.next_ms else {
            self.next_ms = Some(now + REPEAT_FIRST_MS);
            return None;
        };
        // Повтор — пока мышь над той же частью (дорожка: пока бегунок не дошёл до мыши).
        if now < next || part_at(f, tag, f.mouse) != Some(part) {
            return None;
        }
        self.next_ms = Some(now + REPEAT_MS);
        let t = (top + part.step(line, page)).clamp(0, max);
        (t != top).then_some(t)
    }
}

/// Берём имена из стиля, если они не выводятся из названия полосы (например, 2PQS2).
pub fn set_images(f: &mut Form, tag: &str, style: &std::collections::HashMap<String, String>) {
    for part in ["Up", "Down", "Top", "Center", "Bottom"] {
        let Some(id) = f.find(&format!("MvSb{tag}{part}")) else {
            continue;
        };
        let n = &mut f.nodes[id];
        for state in ["N", "A", "D"] {
            if let Some(value) = style.get(&format!("Image{part}{state}")) {
                n.p.insert(format!("MvImage{state}"), value.clone());
                if state == "N" {
                    n.p.insert("Image".into(), value.clone());
                }
            }
        }
    }
}

/// Картинки частей полосы `tag` по состоянию: нажатая — `D`, под мышью — `A`, иначе `N`.
pub fn look(f: &mut Form, tag: &str, sb: &Sb) {
    let hover = part_at(f, tag, f.mouse);
    for name in ["Up", "Down", "Top", "Center", "Bottom"] {
        let Some(id) = f.find(&format!("MvSb{tag}{name}")) else {
            continue;
        };
        let part = match name {
            "Up" => Part::Up,
            "Down" => Part::Down,
            _ => Part::Thumb,
        };
        let s = if sb.pressed == Some(part) {
            "D"
        } else if hover == Some(part) && sb.pressed.is_none() {
            "A"
        } else {
            "N"
        };
        let n = &mut f.nodes[id];
        let (Some(k), Some(st)) = (n.p.get("MvSbPart"), n.p.get("MvSbStyle")) else {
            continue;
        };
        let img =
            n.p.get(&format!("MvImage{s}"))
                .cloned()
                .unwrap_or_else(|| format!("GI,Bm.SB.{st}_{k}{s}"));
        if n.p.get("Image") != Some(&img) {
            n.p.insert("Image".into(), img);
        }
    }
}
