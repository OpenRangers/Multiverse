//! Экран текстового квеста `ML.PlanetQuest`: текст события абзацами, картинка
//! `Bm.PQI.<имя>`, окно параметров, ответы строками со значком стиля, у каждого ответа — имена проголосовавших. Квест исполняет сервер; экран только показывает и шлёт голос (`Cmd::QuestVote`).
//!
//! Стиль — настройка `PQuestStyle`: цвета текста, выделения и серого,
//! подложка `2S<n>`, подсветка строки `2S<n>Line` и значки ответа `2S<n>Answer` / `…AnswerH` (у стиля 2 и 3 части
//! картинок нет — берётся стиля 1); окно параметров — всегда цветом стиля 1.
//!
//! Стиль меняется на открытом экране. Смешанные шрифты в тексте и окно параметров учитывают `<fix>`.
//! Полосы 2PQS: кнопки и дорожка с повтором при удержании, бегунок таскается. Колесо над ответами листает их,
//! в остальных местах — текст. При `PQuestAnim` абзацы после первой страницы двигаются раз в 20 мс.
//! Выход — меню игры поверх квеста.

mod style_code;

/// В первом кадре нужны сразу рамка, фон выбранного стиля и иллюстрация.
/// Не загружаем скрытые ветви формы.
pub(super) fn prepare(f: &Form, res: &mut crate::forms::res::Res) {
    let mut nodes = vec![0];
    while let Some(id) = nodes.pop() {
        let Some(n) = f.nodes.get(id) else { continue };
        if !n.active {
            continue;
        }
        for key in crate::forms::draw::image_keys(n) {
            res.load_sync(&crate::forms::draw::screen_key(f.size, &key));
        }
        nodes.extend(n.children.iter().copied());
    }
}

/// Голос отправлен, экрана с ним ещё нет: новых голосов не шлём. Второе нажатие уходило бы за ответ следующего экрана —
/// отказом «нет такого ответа» или вторым ходом, если номер там есть.
#[derive(Default)]
pub struct VoteGate(std::cell::Cell<Option<std::time::Instant>>);

impl VoteGate {
    /// Дольше экрана не ждём: голосовать можно снова.
    const WAIT: std::time::Duration = std::time::Duration::from_secs(15);

    /// Голосовать можно: `true` — голос уходит, следующий — после экрана.
    pub fn pass(&self) -> bool {
        self.pass_at(std::time::Instant::now())
    }

    fn pass_at(&self, now: std::time::Instant) -> bool {
        let free = (self.0.get()).is_none_or(|t| now.saturating_duration_since(t) >= Self::WAIT);
        if free {
            self.0.set(Some(now));
        }
        free
    }

    /// Пришёл экран или отказ.
    pub fn open(&self) {
        self.0.set(None);
    }
}

use crate::forms::SplitNl;
use crate::forms::{Form, Kind, Rect};
use mv_media::aft::Font;
use mv_proto::{PlayerId, QuestScreen};

/// Цвета стиля 1.
const TEXT: &str = "212,208,180";
const SEL: &str = "255,240,100";
const GRAY: &str = "120,120,120";

/// Номер стиля в настройках начинается с нуля.
fn style_from_cfg(text: &str) -> Option<i32> {
    text.lines().rev().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "PQuestStyle").then(|| value.trim().parse().unwrap_or(0))
    })
}

fn style_count(f: &Form) -> u8 {
    (1..=u8::MAX)
        .take_while(|i| f.find(&format!("Style{i}")).is_some())
        .last()
        .unwrap_or(0)
}

fn mark_style(f: &mut Form, style: u8) {
    for i in 1..=style_count(f) {
        f.set_disabled(&format!("Style{i}"), i == style);
    }
}

fn selected_style(f: &Form) -> u8 {
    if let Some(st) = f
        .find("BGStyle")
        .and_then(|i| f.nodes[i].p.get("QuestStyle"))
        .and_then(|s| s.parse().ok())
    {
        return st;
    }
    let saved = super::main_menu::profile_dir()
        .and_then(|d| std::fs::read(d.join("CFG.TXT")).ok())
        .and_then(|bytes| style_from_cfg(&String::from_utf8_lossy(&bytes)));
    match saved.unwrap_or_else(|| super::settings::live().pquest_style) {
        s if (0..i32::from(style_count(f))).contains(&s) => s as u8 + 1,
        _ => 1,
    }
}

/// Цвета стиля: текст, выделение, серый: стили 1 и 2 — светлые, 3 и 4 — чёрный текст и синее выделение.
fn palette(style: u8) -> (&'static str, &'static str, &'static str) {
    if style >= 3 {
        ("0,0,0", "0,4,173", GRAY)
    } else {
        (TEXT, SEL, GRAY)
    }
}

/// Мод может заменить любой из трёх цветов стиля независимо от остальных.
fn quest_colors(f: &Form, st: u8) -> [String; 3] {
    let (text, sel, grey) = palette(st);
    [("Text", text), ("Sel", sel), ("Grey", grey)].map(|(key, default)| {
        f.nodes
            .first()
            .and_then(|root| root.param(&format!("QTextColor.{key}{st}")))
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(default)
            .to_owned()
    })
}

/// Картинка стиля `Bm.FormPQuest2.2S<n><часть>`: у стиля 2 нет `Line`, `Answer`, `AnswerH`, у стиля 3 — `Answer`,
/// `AnswerH`; тогда — стиля 1.
fn style_pic(style: u8, part: &str) -> String {
    let own = match part {
        "Line" => style != 2,
        "Answer" | "AnswerH" => !matches!(style, 2 | 3),
        _ => true,
    };
    format!("GI,Bm.FormPQuest2.2S{}{part}", if own { style } else { 1 })
}

pub fn text(s: &str) -> String {
    text_in(s, SEL)
}

/// [`text`] с цветом выделения `sel`.
fn text_in(s: &str, sel: &str) -> String {
    let s = strip_fix(s)
        .replace("<br>", "\n")
        .replace("<clr>", &format!("<color={sel}>"))
        .replace("<clrEnd>", "</color>");
    s.split_nl()
        .map(|p| {
            if p.trim_start_matches([' ', '\t']).starts_with('-') || p.trim().is_empty() {
                p.to_string()
            } else {
                format!("     {}", p.trim_start())
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Ключ картинки события: квест называет её коротким именем (`Prison_00`) — ключ `Bm.PQI.<имя>`; полный ключ —
/// как есть.
pub fn pqi_key(img: &str) -> String {
    let img = img.trim();
    if img.starts_with("Bm.") {
        img.to_string()
    } else {
        format!("Bm.PQI.{img}")
    }
}

/// Метки `<fix>` и `</fix>` без учёта регистра — прочь.
fn strip_fix(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let low = tail.get(..6).unwrap_or(tail).to_lowercase();
        if low.starts_with("<fix>") {
            rest = &tail[5..];
        } else if low.starts_with("</fix>") {
            rest = &tail[6..];
        } else {
            out.push('<');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

fn answer_label_in(text: &str, voters: &[String], sel: &str) -> String {
    let t = text.trim_start_matches(['-', ' ', '\t']);
    let t = t
        .replace("<clr>", &format!("<color={sel}>"))
        .replace("<clrEnd>", "</color>");
    if voters.is_empty() {
        t
    } else {
        format!("{t} — {}", voters.join(", "))
    }
}

/// Оформление одного знака квеста; ширина берётся из того шрифта, которым он будет нарисован.
#[derive(Clone, Copy, PartialEq)]
struct QuestChar {
    ch: char,
    fixed: bool,
    color: Option<[u8; 3]>,
    width: i32,
}

/// Перенос по словам, с разрезом слишком длинного слова на отдельной строке.
fn mixed_lines(chars: &[QuestChar], width: i32) -> Vec<&[QuestChar]> {
    let mut rows = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let mut used = 0;
        let mut end = start;
        let mut word = None;
        while end < chars.len() {
            if end > start && chars[end - 1].ch == ' ' && chars[end].ch != ' ' && used > 0 {
                word = Some(end);
            }
            if end > start && used + chars[end].width > width {
                break;
            }
            used += chars[end].width;
            end += 1;
        }
        if end < chars.len()
            && let Some(at) = word
            && chars[start..at].iter().any(|g| g.ch != ' ')
        {
            end = at;
        }
        let mut trimmed = end;
        while trimmed > start && chars[trimmed - 1].ch == ' ' {
            trimmed -= 1;
        }
        rows.push(&chars[start..trimmed]);
        start = end;
        while start < chars.len() && chars[start].ch == ' ' {
            start += 1;
        }
    }
    if rows.is_empty() {
        rows.push(&[]);
    }
    rows
}

/// Строка может содержать оба шрифта. Две прозрачные надписи делят базовую линию;
/// <td> ставит каждый фрагмент на место, рассчитанное с учётом ширины другого шрифта.
fn mixed_row(
    f: &mut Form,
    panel: usize,
    row: &[QuestChar],
    bounds: Rect,
    justify: bool,
    fonts: [&Font; 2],
    color: &str,
) {
    use std::fmt::Write;
    let (width, height, top) = (bounds.w, bounds.h, bounds.y);
    let used: i32 = row.iter().map(|c| c.width).sum();
    let leading = row.iter().take_while(|g| g.ch == ' ').count();
    let gaps = row[leading..]
        .iter()
        .filter(|g| g.ch == ' ' && !g.fixed)
        .count();
    let extra = if justify && gaps > 0 {
        f64::from((width - 4 - used).max(0)) / gaps as f64
    } else {
        0.0
    };
    let mut layers = [String::new(), String::new()];
    let mut last: Option<(bool, Option<[u8; 3]>)> = None;
    let mut x = 0.0f64;
    for (i, g) in row.iter().enumerate() {
        let style = (g.fixed, g.color);
        if last != Some(style) {
            if let Some((prev, Some(_))) = last {
                layers[usize::from(prev)].push_str("</color>");
            }
            let layer = &mut layers[usize::from(g.fixed)];
            let _ = write!(layer, "<td={}>", x.round() as i32);
            if let Some([r, green, b]) = g.color {
                let _ = write!(layer, "<color={r},{green},{b}>");
            }
            last = Some(style);
        } else if justify && i > leading && row[i - 1].ch == ' ' {
            let layer = &mut layers[usize::from(g.fixed)];
            let _ = write!(layer, "<td={}>", x.round() as i32);
        }
        let layer = &mut layers[usize::from(g.fixed)];
        layer.push(g.ch);
        if g.ch == '<' {
            layer.push('<');
        }
        x += f64::from(g.width);
        if g.ch == ' ' && !g.fixed && i >= leading {
            x += extra;
        }
    }
    if let Some((fixed, Some(_))) = last {
        layers[usize::from(fixed)].push_str("</color>");
    }
    let base = row
        .iter()
        .map(|g| fonts[usize::from(g.fixed)].up)
        .max()
        .unwrap_or(fonts[0].up);
    for (index, text) in layers
        .into_iter()
        .enumerate()
        .filter(|(_, s)| !s.is_empty())
    {
        let y = top + base - fonts[index].up;
        // Низ надписи — на 4 точки ниже строк: от него считается ход полосы.
        let id = f.add_child(panel, Kind::Label, Rect::new(0, y, width, height + 4), -1.0);
        let n = &mut f.nodes[id];
        n.name = format!("PQTextRun{id}");
        n.text = vec![text];
        for (key, value) in [
            (
                "Font",
                if index == 1 {
                    "Font.2Fix"
                } else {
                    super::settings::quest_font()
                },
            ),
            ("TextColor", color),
            ("AlignX", "Left"),
            ("AlignY", "Top"),
            ("WordWrap", "False"),
        ] {
            n.p.insert(key.into(), value.into());
        }
    }
}

struct Paragraph {
    children: Vec<usize>,
    top: i32,
    height: i32,
    lines: usize,
}

/// Раскладка показанного текста — на форме: тот же текст на новом шаге листается снова без новой раскладки. У надписи — номер абзаца, у окна — «верх,высота,строк» по абзацам.
fn keep_paragraphs(f: &mut Form, panel: usize, paragraphs: &[Paragraph]) {
    let mut sizes = Vec::new();
    for (k, p) in paragraphs.iter().enumerate() {
        for &id in &p.children {
            f.nodes[id].p.insert("QuestParagraph".into(), k.to_string());
        }
        sizes.push(format!("{},{},{}", p.top, p.height, p.lines));
    }
    f.nodes[panel]
        .p
        .insert("QuestParagraphs".into(), sizes.join(";"));
}

fn kept_paragraphs(f: &Form, panel: usize) -> Vec<Paragraph> {
    let sizes = f.nodes[panel].param("QuestParagraphs").unwrap_or("");
    let mut out: Vec<Paragraph> = sizes
        .split(';')
        .map(crate::forms::build::ints)
        .filter(|v| v.len() == 3)
        .map(|v| Paragraph {
            children: Vec::new(),
            top: v[0],
            height: v[1],
            lines: v[2] as usize,
        })
        .collect();
    for &id in &f.nodes[panel].children {
        let k = f.nodes[id].param("QuestParagraph");
        if let Some(p) = k.and_then(|k| out.get_mut(k.parse::<usize>().ok()?)) {
            p.children.push(id);
        }
    }
    out
}

fn mixed_text(
    f: &mut Form,
    panel: usize,
    source: &str,
    fonts: [&Font; 2],
    color: &str,
    sel: &str,
) -> Vec<Paragraph> {
    use mv_media::aft::{Tok, tokens};
    let src = source
        .replace("<br>", "\n")
        .replace("<clr>", &format!("<color={sel}>"))
        .replace("<clrEnd>", "</color>")
        .replace("<format><fix>", "\n<fix>")
        .replace("</fix></format>", "</fix>\n\n");
    let width = f.nodes[panel].size.0;
    let mut paragraphs = vec![Vec::new()];
    let mut colors = Vec::new();
    let mut depth = 0usize;
    let mut skip = false;
    let toks = tokens(&src);
    // Поле `<format=вид,N>`: недостающие знаки — пробелами слева сразу, справа — у закрывающей метки.
    let mut tail = 0;
    let mut tagged = vec![false];
    for (i, token) in toks.iter().enumerate() {
        let space = QuestChar {
            ch: ' ',
            fixed: depth != 0,
            color: None,
            width: fonts[usize::from(depth != 0)]
                .glyph(' ')
                .map_or(0, |g| g.advance()),
        };
        match *token {
            Tok::Format(kind, n) => {
                skip = false;
                let k = toks[i + 1..]
                    .iter()
                    .take_while(|t| !matches!(t, Tok::FormatEnd | Tok::Char('\n')))
                    .filter(|t| matches!(t, Tok::Char(_)))
                    .count();
                let need = (n.max(0) as usize).saturating_sub(k);
                let left = [0, need, need / 2][usize::from(kind.min(2))];
                let row = paragraphs.last_mut().unwrap();
                // Абзац начинается с метки, а не с `-`: отступ у него есть.
                *tagged.last_mut().unwrap() |= row.is_empty();
                row.extend(vec![space; left]);
                tail = need - left;
            }
            Tok::FormatEnd => {
                let row = paragraphs.last_mut().unwrap();
                row.extend(vec![space; std::mem::take(&mut tail)]);
            }
            Tok::Fix => {
                depth += 1;
                skip = true;
            }
            Tok::FixEnd => {
                depth = depth.saturating_sub(1);
                skip = true;
            }
            Tok::Color(c) => colors.push(c),
            Tok::ColorEnd => {
                colors.pop();
            }
            Tok::Char(c) if skip && matches!(c, ' ' | '\t' | '\r') => {}
            Tok::Char('\n') if skip => {
                skip = false;
            }
            Tok::Char('\r') => {}
            Tok::Char('\n') => {
                tail = 0;
                tagged.push(false);
                paragraphs.push(Vec::new());
            }
            Tok::Char(ch) => {
                skip = false;
                let fixed = depth != 0;
                let width = fonts[usize::from(fixed)]
                    .glyph(ch)
                    .map_or(0, |g| g.advance());
                paragraphs.last_mut().unwrap().push(QuestChar {
                    ch,
                    fixed,
                    color: colors.last().copied(),
                    width,
                });
            }
            _ => {}
        }
    }
    let mut y = 0;
    let mut laid_out = Vec::new();
    for (mut paragraph, tagged) in paragraphs.into_iter().zip(tagged) {
        if let Some(first) = paragraph.iter().find(|g| !g.ch.is_whitespace())
            && !first.fixed
            && (first.ch != '-' || tagged)
        {
            let indent = QuestChar {
                ch: ' ',
                fixed: false,
                color: None,
                width: fonts[0].glyph(' ').map_or(0, |g| g.advance()),
            };
            let start = if tagged {
                0
            } else {
                paragraph
                    .iter()
                    .take_while(|g| g.ch.is_whitespace())
                    .count()
            };
            paragraph.splice(..start, [indent; 5]);
        }
        let rows = mixed_lines(&paragraph, (width - 4).max(1));
        let (top, first) = (y, f.nodes[panel].children.len());
        for (k, row) in rows.iter().enumerate() {
            let h = row
                .iter()
                .map(|g| fonts[usize::from(g.fixed)].line_height())
                .max()
                .unwrap_or(fonts[0].line_height());
            mixed_row(
                f,
                panel,
                row,
                Rect::new(0, y, width, h),
                k + 1 < rows.len(),
                fonts,
                color,
            );
            y += h;
        }
        laid_out.push(Paragraph {
            children: f.nodes[panel].children[first..].to_vec(),
            top,
            height: y - top,
            lines: rows.len(),
        });
        y += 2;
    }
    laid_out
}

fn split_paragraphs(f: &mut Form, panel: usize, message: usize, font: &Font) -> Vec<Paragraph> {
    let n = &f.nodes[message];
    let (x, width, depth) = (n.pos.0, n.size.0, n.depth);
    let params = n.p.clone();
    let lines = std::mem::take(&mut f.nodes[message].text);
    let mut top = 0;
    lines
        .into_iter()
        .map(|text| {
            let lines = mv_media::aft::wrap(font, &text, (width - 4).max(1))
                .len()
                .max(1);
            let height = lines as i32 * font.line_height();
            let id = f.add_child(
                panel,
                Kind::Label,
                Rect::new(x, top, width, height + 4),
                depth,
            );
            f.nodes[id].name = format!("PQTextRun{id}");
            f.nodes[id].p = params.clone();
            f.nodes[id].text.push(text);
            let paragraph = Paragraph {
                children: vec![id],
                top,
                height,
                lines,
            };
            top += height + 2;
            paragraph
        })
        .collect()
}

/// Заполнить экран: текст, картинка, параметры, ответы. `name` — имя игрока по номеру (подписи голосов).
/// `font` — шрифт окна параметров (`Font.2Normal`), `qfont` — шрифт текста и ответов по `FontQuest`.
pub fn fill(
    f: &mut Form,
    q: &QuestScreen,
    name: &dyn Fn(PlayerId) -> String,
    font: Option<&Font>,
    qfont: Option<&Font>,
    fixed_font: Option<&Font>,
) {
    let st = selected_style(f);
    let colors = quest_colors(f, st);
    let [color, sel, _] = colors.each_ref().map(String::as_str);
    if f.find("BGStyle")
        .is_some_and(|id| f.nodes[id].param("QuestStyle").is_none())
    {
        style_code::apply(f, st);
        mark_style(f, st);
    }
    // Подложка текста стиля.
    if let Some(id) = f.find("BGStyle") {
        f.nodes[id].p.insert("Image".into(), style_pic(st, ""));
        f.nodes[id].p.insert("QuestStyle".into(), st.to_string());
    }
    let message = f.find("MessageWindow");
    let redraw =
        message.is_none_or(|panel| f.nodes[panel].param("QuestText") != Some(q.text.as_str()));
    // Новый шаг квеста — и с прежним текстом: листание идёт после каждого ответа. Тот же
    // экран с чужим голосом — страница прежняя.
    let step = format!("{}:{}", q.run, q.page);
    let turn =
        redraw || message.is_some_and(|panel| f.nodes[panel].param("QuestPage") != Some(&step));
    let mut paragraphs = Vec::new();
    if redraw {
        let message_text = f.find("MessageText");
        if let Some(id) = message_text {
            let n = &mut f.nodes[id];
            n.pos.1 = 0;
            n.text = text_in(&q.text, sel)
                .split_nl()
                .map(str::to_string)
                .collect();
            if let Some(font) = qfont {
                n.size.1 = super::textscroll::text_height(font, &n.text, n.size.0);
            }
            for (k, v) in [
                ("Font", super::settings::quest_font()),
                ("TextColor", color),
                ("TextBorder", "0"),
                ("WordWrap", "True"),
                ("AlignX", "Auto"),
                ("AlignY", "Top"),
            ] {
                n.p.insert(k.into(), v.into());
            }
        }
        if let Some(panel) = message {
            f.clear_added_of(panel);
            f.nodes[panel].p.insert("QuestText".into(), q.text.clone());
            f.nodes[panel].p.remove("QuestAnimationMs");
            if q.text.to_ascii_lowercase().contains("<fix>")
                && let Some(normal) = qfont
                && let Some(fixed) = fixed_font
            {
                f.set_text("MessageText", "");
                paragraphs = mixed_text(f, panel, &q.text, [normal, fixed], color, sel);
            } else if let (Some(font), Some(id)) = (qfont, message_text)
                && f.nodes[id].text.len() > 1
            {
                paragraphs = split_paragraphs(f, panel, id, font);
            }
            keep_paragraphs(f, panel, &paragraphs);
        }
    } else if turn && let Some(panel) = message {
        paragraphs = kept_paragraphs(f, panel);
    }
    if let Some(panel) = message {
        f.nodes[panel].p.insert("QuestPage".into(), step);
    }
    if let Some(id) = f.find("PQI") {
        let n = &mut f.nodes[id];
        n.kind = Kind::Image;
        n.active = q.image.is_some();
        if let Some(img) = &q.image {
            n.p.insert("Image".into(), format!("GI,{}", pqi_key(img)));
        }
    }
    f.set_active("ImageFrame", q.image.is_some());
    let fixed_params = q
        .params
        .iter()
        .any(|t| t.to_ascii_lowercase().contains("<fix>"));
    let param_font = if fixed_params {
        fixed_font.or(font)
    } else {
        font
    };
    params(f, &q.params, param_font, fixed_params);
    // Тот же экран с новыми голосами: список ответов остаётся, где его прокрутил игрок.
    let sig: String = (q.answers.iter())
        .map(|a| format!("{}|{}|{}\n", a.id, a.gray, a.text))
        .collect();
    let mut answers_top = 0;
    if let Some(id) = f.find("ActionListWindow") {
        let p = &mut f.nodes[id].p;
        if !turn && p.get("QuestSig") == Some(&sig) {
            answers_top = (p.get("QuestTop"))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
        p.insert("QuestSig".into(), sig);
    }
    answers(f, q, name, qfont);
    let animate = super::settings::live().pquest_anim;
    animation_buttons(f, animate);
    if redraw {
        init_scroll(f, "MessageWindow", qfont, 0);
    }
    if turn
        && animate
        && let Some(panel) = message
    {
        start_page_animation(f, panel, paragraphs);
    }
    init_scroll(f, "ActionListWindow", qfont, answers_top);
    let show = !page_animating(f);
    show_answers(f, show);
    f.set_text("LabelHelp", "");
    f.relayout();
    if answers_top != 0 {
        // Список сдвинут — под неподвижной мышью другая строка, чем до сдвига.
        hover(f);
    }
}

/// Высоты надписей и размер окна параметров: надпись — закрашенные точки строки + 6, у пустой ещё +10;
/// окно — `ширина + 55 × высота + 67`, не меньше 320×176, до целых повторов рамки 314×170 по 6.
fn params_size(font: Option<&Font>, lines: &[String], fixed: bool) -> (Vec<i32>, (i32, i32)) {
    let gap = if fixed { 2 } else { 0 };
    let mut wide = 0;
    let rows: Vec<i32> = lines
        .iter()
        .map(|s| {
            let (pen, ink) = font.map_or((s.chars().count() as i32 * 7, 11), |ft| {
                let ln = mv_media::aft::layout(ft, s);
                (ln.pen, (ln.rect.3 - ln.rect.1).max(0))
            });
            wide = wide.max(pen + 4);
            ink + if ink < 4 { 16 } else { 6 }
        })
        .collect();
    let tall = rows.iter().sum::<i32>() + gap * (rows.len() as i32 - 1).max(0);
    let up = |v: i32, corners: i32| corners + (v - corners + 5).div_euclid(6) * 6;
    let size = (up((wide + 55).max(320), 314), up((tall + 67).max(176), 170));
    (rows, size)
}

/// Окно параметров: строки цветом стиля 1, блок по середине рабочей области, место — 899,457, поднять до низа
/// ≤ высота − 30 и сдвинуть влево до правого края ≤ ширина − 10. Окно видно всегда: без строк — пустое 320×176.
fn params(f: &mut Form, lines: &[String], font: Option<&Font>, fixed: bool) {
    let (Some(win), Some(panel)) = (f.find("ParamsShowWindowParent"), f.find("ParamsShowWindow"))
    else {
        return;
    };
    f.clear_added_of(panel);
    f.nodes[win].active = true;
    let mut lines: Vec<String> = lines
        .iter()
        .flat_map(|l| l.split('\n'))
        .map(|l| strip_fix(l.trim_end_matches('\r')))
        .collect();
    // Текст обрезается по краям; пустые строки между непустыми место занимают.
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    let blank = lines.iter().take_while(|l| l.trim().is_empty()).count();
    lines.drain(..blank);
    let (rows, (ww, wh)) = params_size(font, &lines, fixed);
    let gap = if fixed { 2 } else { 0 };
    let tall = rows.iter().sum::<i32>() + gap * (rows.len() as i32 - 1).max(0);
    let mut y = 27 + (wh - 67 - tall) / 2;
    for (l, h) in lines.iter().zip(rows) {
        let id = f.add_child(panel, Kind::Label, Rect::new(25, y, ww - 55, h), 1.0);
        y += h + gap;
        let n = &mut f.nodes[id];
        n.text = vec![
            l.replace("<clr>", &format!("<color={SEL}>"))
                .replace("<clrEnd>", "</color>"),
        ];
        for (k, v) in [
            ("Font", if fixed { "Font.2Fix" } else { "Font.2Normal" }),
            ("TextColor", TEXT),
            ("AlignX", "Left"),
            ("AlignY", "CenterEx"),
            ("WordWrap", "False"),
        ] {
            n.p.insert(k.into(), v.into());
        }
    }
    f.nodes[panel].size = (ww, wh);
    let (sw, sh) = f.size;
    let (mut x, mut y) = (899 + (sw - 1280), 457);
    y = y.min(sh - 30 - wh);
    x = x.min(sw - 10 - ww);
    let pa = f.nodes[win].parent.map_or((0, 0), |p| f.nodes[p].abs);
    f.nodes[win].pos = (x - pa.0, y - pa.1);
    f.nodes[win].size = (ww, wh);
}

/// Ответы: с `y = 10`, значок `Bm.FormPQuest2.2S<n>Answer` (серый — `…AnswerH`) под встроенным объектом 20×14,
/// подсветка строки `2S<n>Line` под мышью, серый — цветом серого и без подсветки.
fn answers(f: &mut Form, q: &QuestScreen, name: &dyn Fn(PlayerId) -> String, font: Option<&Font>) {
    let Some(pa) = f.find("ActionListWindow") else {
        return;
    };
    let st = selected_style(f);
    let colors = quest_colors(f, st);
    let [color, sel, gray] = colors.each_ref().map(String::as_str);
    f.clear_added_of(pa);
    let w = f.nodes[pa].size.0;
    let vote = f.nodes[pa].param("MvVote").map(str::to_owned);
    let winner = vote.as_ref().and_then(|s| s.parse::<i32>().ok());
    let mut y = 10;
    for (i, a) in q.answers.iter().enumerate() {
        let dx = if vote.is_some() {
            32 * a.voters.len().min(3) as i32
        } else {
            0
        };
        let lw = w - 20 - dx;
        let voters: Vec<String> = a.voters.iter().map(|p| name(*p)).collect();
        let label = format!(
            "{}{}",
            super::station::ICON_OBJ,
            answer_label_in(&a.text, &voters, sel)
        );
        let label = if a.gray {
            super::station::answer_text(&label, true)
        } else {
            label
        };
        // Строка, надпись и значок — как у ответов станции: чернила со значком + 10. Значок
        // квеста 12×12, а не 14×14, и стоит на точку выше и левее.
        let (h, ly, iy, lh) = font.map_or((24, 3, 5, 18), |ft| {
            super::station::row_geometry(ft, &label, lw)
        });
        let h = h.max(if dx > 0 { 36 } else { 0 });
        // Серый ответ: высота строки — по переносу на `окно − 20`, а сама надпись — во всю ширину окна (заходит за
        // правый край на 10); строк стало меньше — лишнее место поровну сверху и снизу.
        let (lw, ly, iy, lh) = match font.filter(|_| a.gray) {
            Some(ft) => {
                let (h1, ly, iy, lh) = super::station::row_geometry(ft, &label, w);
                let up = (h - h1) / 2;
                (w, ly + up, iy + up, lh)
            }
            None => (lw, ly, iy, lh),
        };
        let line = f.add_child(pa, Kind::Image, Rect::new(0, y, w, h), 2.0);
        let n = &mut f.nodes[line];
        n.name = format!("PQLine{i}");
        n.active = false;
        n.p.insert("Image".into(), style_pic(st, "Line"));
        n.p.insert("MvStretch".into(), "True".into());
        let icon_key = if a.gray { "AnswerH" } else { "Answer" };
        let icon = f.add_child(pa, Kind::Image, Rect::new(11 + dx, y + iy - 1, 14, 14), 1.0);
        f.nodes[icon].name = format!("PQIcon{i}");
        f.nodes[icon]
            .p
            .insert("Image".into(), style_pic(st, icon_key));
        let lab = f.add_child(pa, Kind::Label, Rect::new(10 + dx, y + ly, lw, lh), 1.0);
        let n = &mut f.nodes[lab];
        n.name = format!("PQAns{i}");
        n.text = vec![label];
        for (k, v) in [
            ("Font", super::settings::quest_font()),
            (
                "TextColor",
                if Some(a.id) == winner {
                    "32,211,91"
                } else if a.gray {
                    gray
                } else {
                    color
                },
            ),
            ("WordWrap", "True"),
            ("AlignX", "Left"),
            ("AlignY", "Top"),
        ] {
            n.p.insert(k.into(), v.into());
        }
        n.p.insert("QuestId".into(), a.id.to_string());
        n.p.insert("QuestGray".into(), a.gray.to_string());
        y += h;
    }
    f.relayout();
    hover(f);
}

const QUEST_WINDOWS: [&str; 2] = ["MessageWindow", "ActionListWindow"];

fn page_animating(f: &Form) -> bool {
    f.find("MessageWindow")
        .and_then(|id| f.nodes[id].param("QuestAnimationMs"))
        .is_some_and(|last| !last.is_empty())
}

fn show_answers(f: &mut Form, show: bool) {
    f.set_active("ActionListWindow", show);
    if !show {
        for part in ["Up", "Down", "Top", "Center", "Bottom"] {
            f.set_active(&format!("MvSbActionListWindow{part}"), false);
        }
    }
}

fn start_page_animation(f: &mut Form, panel: usize, paragraphs: Vec<Paragraph>) {
    let view = f.nodes[panel].size.1;
    let mut lines = 0;
    let mut first_page = true;
    let mut moving = false;
    for paragraph in paragraphs.into_iter().take_while(|p| p.top < view) {
        if !first_page {
            let distance = 2 * paragraph.top + paragraph.height;
            for id in paragraph.children {
                f.nodes[id]
                    .p
                    .insert("QuestAnimationLeft".into(), distance.to_string());
                moving = true;
            }
        }
        lines += paragraph.lines;
        if lines > 5 {
            lines = 0;
            first_page = false;
        }
    }
    if moving {
        f.nodes[panel]
            .p
            .insert("QuestAnimationMs".into(), String::new());
    }
}

fn tick_page_animation(f: &mut Form, now_ms: u64) -> bool {
    let Some(panel) = f.find("MessageWindow") else {
        return false;
    };
    let Some(last) = f.nodes[panel].param("QuestAnimationMs") else {
        return false;
    };
    let Ok(last) = last.parse::<u64>() else {
        // Показ начнётся только на экране, который вызывает кадровый такт.
        f.nodes[panel]
            .p
            .insert("QuestAnimationMs".into(), now_ms.to_string());
        show_answers(f, false);
        scroll(f, "MessageWindow", 0);
        return true;
    };
    let ticks = now_ms.saturating_sub(last) / 20;
    if ticks == 0 {
        return true;
    }
    for _ in 0..ticks {
        let mut moved = false;
        for n in f.nodes.iter_mut().filter(|n| n.parent == Some(panel)) {
            let Some(left) = n
                .param("QuestAnimationLeft")
                .and_then(|s| s.parse::<i32>().ok())
            else {
                continue;
            };
            let step = ((f64::from(left.min(100)) * 0.3).round_ties_even() as i32).clamp(1, left);
            n.pos.1 += step;
            if left == step {
                n.p.remove("QuestAnimationLeft");
            } else {
                n.p.insert("QuestAnimationLeft".into(), (left - step).to_string());
            }
            moved = true;
        }
        if !moved {
            f.nodes[panel].p.remove("QuestAnimationMs");
            show_answers(f, true);
            scroll(f, "ActionListWindow", 0);
            scroll(f, "MessageWindow", 0);
            hover(f);
            return true;
        }
    }
    f.nodes[panel]
        .p
        .insert("QuestAnimationMs".into(), (last + ticks * 20).to_string());
    f.relayout();
    true
}

/// Высота содержимого окна и шаг прокрутки; `top` — сдвиг (зажимается по новой высоте).
fn init_scroll(f: &mut Form, window: &str, font: Option<&Font>, top: i32) {
    let Some(id) = f.find(window) else { return };
    let mut content = 0;
    for node in &mut f.nodes {
        if node.parent == Some(id) {
            node.p.insert("QuestY".into(), node.pos.1.to_string());
            if node.name != "MessageText" || node.text.iter().any(|s| !s.is_empty()) {
                content = content.max(node.pos.1 + node.size.1);
            }
        }
    }
    // После последнего ответа — ещё 10 пустых точек.
    if window == "ActionListWindow" && content > 0 {
        content += 10;
    }
    let line = font.map_or(16, Font::line_height);
    for (key, value) in [
        ("QuestTop", top),
        ("QuestContent", content),
        ("QuestStep", line),
    ] {
        f.nodes[id].p.insert(key.into(), value.to_string());
    }
    scroll(f, window, 0);
}

/// Портрет добавляют после init_scroll, иногда уже на прокрученной странице.
pub(super) fn voter_slot(f: &mut Form, parent: usize, line: usize, index: usize) -> usize {
    let y = f.nodes[line].pos.1;
    let slot = f.add_child(
        parent,
        crate::forms::Kind::Panel,
        crate::forms::Rect::new(index as i32 * 32, y, 40, 36),
        2.0,
    );
    if let Some(origin) = f.nodes[line].p.get("QuestY").cloned() {
        f.nodes[slot].p.insert("QuestY".into(), origin);
    }
    slot
}

fn scroll(f: &mut Form, window: &str, delta: i32) {
    let Some(id) = f.find(window) else { return };
    let n = &f.nodes[id];
    let Some(panel) = n.parent else { return };
    let num = |key| {
        n.param(key)
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(0)
    };
    let (view, content) = (n.size.1, num("QuestContent"));
    let last = (content - view).max(0);
    let wanted = num("QuestTop").saturating_add(delta);
    let moving = n
        .param("QuestAnimationMs")
        .is_some_and(|last| !last.is_empty());
    let top = if moving {
        wanted
    } else {
        wanted.clamp(0, last)
    };
    f.nodes[id].p.insert("QuestTop".into(), top.to_string());
    for child in &mut f.nodes {
        if child.parent == Some(id)
            && let Some(y) = child.param("QuestY").and_then(|v| v.parse::<i32>().ok())
        {
            let left = if moving {
                child
                    .param("QuestAnimationLeft")
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(0)
            } else {
                0
            };
            child.pos.1 = y.saturating_sub(top).saturating_sub(left);
        }
    }
    let dw = f.size.0 - 1024;
    let h2 = (f.size.1 - 768) / 2;
    let (y, end) = if window == "MessageWindow" {
        (50, 414)
    } else {
        (487 + h2, 702 + h2)
    };
    let style = selected_style(f);
    super::textscroll::bar_styled(
        f,
        panel,
        (594 + dw, y, 611 + dw, end + h2),
        (view, content, top.clamp(0, last)),
        &|_| None,
        window,
        &format!("2PQS{style}"),
    );
    for part in ["Up", "Down", "Top", "Center", "Bottom"] {
        if let Some(idx) = f.find(&format!("MvSb{window}{part}")) {
            let node = &mut f.nodes[idx];
            node.active = last > 0;
            for (key, state) in [("Image", "N"), ("MvImageA", "A"), ("MvImageD", "D")] {
                node.p.insert(
                    key.into(),
                    format!("GI,Bm.FormPQuest2.2S{style}B{part}{state}"),
                );
            }
        }
    }
}

/// Нажатые части полос текста и ответов (порядок [`QUEST_WINDOWS`]).
#[derive(Default, Debug)]
pub struct Bars([super::textscroll::Sb; 2]);

/// Высота окна, содержимого и сдвиг; шаг строки и страницы.
type Metrics = ((i32, i32, i32), (i32, i32));

/// Окно `window`: высота, высота содержимого, сдвиг; шаг строки и страницы.
fn window_metrics(f: &Form, window: &str) -> Option<Metrics> {
    let n = &f.nodes[f.find(window)?];
    let num = |key: &str, def: i32| {
        n.param(key)
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(def)
    };
    let view = n.size.1;
    Some((
        (view, num("QuestContent", 0), num("QuestTop", 0)),
        (num("QuestStep", 16), view),
    ))
}

/// Левая кнопка вниз над полосой: кнопки и дорожка сдвигают сразу (строка, страница), дальше — повтор при удержании;
/// бегунок берётся для таскания. `true` — нажатие ушло полосе.
pub fn bars_down(f: &mut Form, bars: &mut Bars) -> bool {
    if page_animating(f) {
        return false;
    }
    for (i, window) in QUEST_WINDOWS.iter().enumerate() {
        let Some(((_, _, top), steps)) = window_metrics(f, window) else {
            continue;
        };
        if let Some(d) = bars.0[i].down(f, window, top, steps) {
            scroll(f, window, d);
            hover(f);
            return true;
        }
    }
    false
}

/// Отпускание: `true` — была нажата часть полосы (ответ не выбирается).
pub fn bars_up(bars: &mut Bars) -> bool {
    let mut any = false;
    for sb in &mut bars.0 {
        any |= sb.up();
    }
    any
}

/// Кадр: повтор нажатой кнопки или дорожки, таскание бегунка.
pub fn bars_tick(f: &mut Form, bars: &mut Bars, now_ms: u64) {
    if tick_page_animation(f, now_ms) {
        return;
    }
    for (i, window) in QUEST_WINDOWS.iter().enumerate() {
        let Some((m, steps)) = window_metrics(f, window) else {
            continue;
        };
        if let Some(t) = bars.0[i].tick(f, window, now_ms, m, steps) {
            scroll(f, window, t - m.2);
            hover(f);
        }
    }
}

/// Колесо листает ответы только внутри их окна. Даже над внешней полосой листается текст.
pub fn wheel(f: &mut Form, lines: i32) -> bool {
    let (x, y) = f.mouse;
    let answers = "ActionListWindow";
    let over = f
        .find(answers)
        .is_some_and(|i| f.nodes[i].active && f.nodes[i].clip.has(x, y));
    let window = if over { answers } else { "MessageWindow" };
    let Some((_, (line, _))) = window_metrics(f, window) else {
        return false;
    };
    scroll(f, window, lines.saturating_mul(-line));
    hover(f);
    true
}

/// Номер строки ответа под мышью (`PQLine<n>` в `ActionListWindow`).
fn row_at(f: &Form) -> Option<usize> {
    let (x, y) = f.mouse;
    let pa = f.find("ActionListWindow")?;
    let (clip, top) = (f.nodes[pa].clip, f.nodes[pa].abs.1);
    if !f.nodes[pa].active || !clip.has(x, y) {
        return None;
    }
    f.nodes
        .iter()
        .find(|n| {
            n.added
                && n.parent == Some(pa)
                && n.name.starts_with("PQLine")
                && top + n.pos.1 <= y
                && y < top + n.pos.1 + n.size.1
        })
        .and_then(|n| n.name["PQLine".len()..].parse().ok())
}

/// Ответ строки `i`: номер для голоса и серый ли.
fn answer_of(f: &Form, i: usize) -> Option<(i32, bool)> {
    let pa = f.find("ActionListWindow")?;
    let n = f
        .nodes
        .iter()
        .find(|n| n.added && n.parent == Some(pa) && n.name == format!("PQAns{i}"))?;
    let id = n.p.get("QuestId")?.parse().ok()?;
    Some((id, n.p.get("QuestGray").map(String::as_str) == Some("true")))
}

/// Подсветка строки под мышью; у серого — нет.
pub fn hover(f: &mut Form) {
    let Some(pa) = f.find("ActionListWindow") else {
        return;
    };
    let row = row_at(f).filter(|&i| answer_of(f, i).is_some_and(|(_, gray)| !gray));
    for n in f.nodes.iter_mut() {
        if n.added && n.parent == Some(pa) && n.name.starts_with("PQLine") {
            n.active = row.is_some_and(|i| n.name == format!("PQLine{i}"));
        }
    }
    f.relayout();
}

/// Выбор стиля действует сразу, не меняя текста параметров.
fn switch_style(f: &mut Form, new: u8) {
    style_code::apply(f, new);
    mark_style(f, new);
    let old = selected_style(f);
    let colors = quest_colors(f, new);
    let [color, sel, gray] = colors.each_ref().map(String::as_str);
    let from = format!("<color={}>", quest_colors(f, old)[1]);
    let to = format!("<color={sel}>");
    if let Some(bg) = f.find("BGStyle") {
        f.nodes[bg].p.insert("QuestStyle".into(), new.to_string());
        f.nodes[bg].p.insert("Image".into(), style_pic(new, ""));
    }
    for n in &mut f.nodes {
        if n.name == "MessageText" || n.name.starts_with("PQAns") || n.name.starts_with("PQTextRun")
        {
            let disabled = n.param("QuestGray") == Some("true");
            n.p.insert(
                "TextColor".into(),
                (if disabled { gray } else { color }).into(),
            );
            for line in &mut n.text {
                *line = line.replace(&from, &to);
            }
        } else if n.name.starts_with("PQLine") {
            n.p.insert("Image".into(), style_pic(new, "Line"));
        } else if n.name.starts_with("PQIcon") {
            let part = if n
                .param("Image")
                .is_some_and(|image| image.ends_with("AnswerH"))
            {
                "AnswerH"
            } else {
                "Answer"
            };
            n.p.insert("Image".into(), style_pic(new, part));
        }
    }
    for window in QUEST_WINDOWS {
        scroll(f, window, 0);
    }
}

pub(super) fn button_help(f: &mut Form, cfg: &mv_data::cfg::Cfg) {
    let text = f.hover.and_then(|_| f.help_text(cfg)).unwrap_or_default();
    f.set_text("LabelHelp", &text);
}

fn animation_buttons(f: &mut Form, enabled: bool) {
    f.set_active("AnimTextOn", enabled);
    f.set_active("AnimTextOff", !enabled);
}

fn save_setting(key: &str, value: &str) -> std::io::Result<()> {
    let Some(dir) = super::main_menu::profile_dir() else {
        return Err(std::io::Error::other("нет папки профиля"));
    };
    let path = dir.join("CFG.TXT");
    let bytes = crate::safe_file::read(&path)?.unwrap_or_default();
    let cfg: String = bytes
        .into_iter()
        .map(super::new_game::encoding_cp1251)
        .collect();
    let updated = super::settings::put(&cfg, &[(key, value.to_owned())]);
    let bytes: Vec<_> = updated
        .chars()
        .flat_map(super::new_game::cp1251_byte)
        .collect();
    crate::safe_file::write(&path, &bytes)
}

fn style_at(f: &Form, x: i32, y: i32) -> Option<u8> {
    (1..=style_count(f)).find(|st| {
        f.find(&format!("Style{st}"))
            .is_some_and(|i| f.shown(i) && !f.nodes[i].btn.disable && f.nodes[i].clip.has(x, y))
    })
}

/// Кнопка оформления `Style<n>` слушает «вниз»: стиль меняется при нажатии.
pub fn style_down(f: &mut Form) {
    let (x, y) = f.mouse;
    if let Some(name) = ["AnimTextOn", "AnimTextOff"].into_iter().find(|name| {
        f.find(name)
            .is_some_and(|i| f.nodes[i].active && f.nodes[i].clip.has(x, y))
    }) {
        let enabled = name == "AnimTextOff";
        animation_buttons(f, enabled);
        if !enabled
            && let Some(id) = f.find("MessageWindow")
            && f.nodes[id].p.remove("QuestAnimationMs").is_some()
        {
            for n in f.nodes.iter_mut().filter(|n| n.parent == Some(id)) {
                n.p.remove("QuestAnimationLeft");
            }
            show_answers(f, true);
            for window in QUEST_WINDOWS {
                scroll(f, window, 0);
            }
        }
        f.mouse_move(x, y);
        super::settings::set_quest_animation(enabled);
        if let Err(e) = save_setting("PQuestAnim", if enabled { "True" } else { "False" }) {
            eprintln!("PQuestAnim: {e}");
        }
        return;
    }
    if let Some(st) = style_at(f, x, y) {
        switch_style(f, st);
        if let Err(e) = save_setting("PQuestStyle", &(st - 1).to_string()) {
            eprintln!("PQuestStyle: {e}");
        }
    }
}

/// Номер доступного ответа под мышью; над полосами прокрутки и кнопками оформления — нет.
pub fn answer_at(f: &mut Form) -> Option<i32> {
    let (x, y) = f.mouse;
    if QUEST_WINDOWS
        .iter()
        .any(|w| super::textscroll::part_at(f, w, (x, y)).is_some())
    {
        return None;
    }
    if (1..=style_count(f)).any(|st| {
        f.find(&format!("Style{st}"))
            .is_some_and(|i| f.nodes[i].active && f.nodes[i].clip.has(x, y))
    }) {
        return None;
    }
    let i = row_at(f)?;
    let (id, gray) = answer_of(f, i)?;
    (!gray).then_some(id)
}

/// Голос по клавише `1`…`9`.
pub fn answer_by_key(q: &QuestScreen, digit: usize) -> Option<i32> {
    let a = q.answers.get(digit.checked_sub(1)?)?;
    (!a.gray).then_some(a.id)
}
