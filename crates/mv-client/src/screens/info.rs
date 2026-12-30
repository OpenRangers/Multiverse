use crate::forms::SplitNl;
use crate::forms::{Form, Kind, Rect};
use mv_media::aft::{self, Font};
use mv_proto::NewsInfo;

pub const FIELD: i32 = 4;

/// `Р` — высота рамки нарисованных знаков текста с переносом в надписи шириной `w`: объединение рамок знаков всех строк; одни пробелы — 0.
pub fn extent(f: &Font, text: &str, w: i32) -> i32 {
    let lh = f.line_height();
    let mut tb: Option<(i32, i32)> = None;
    let mut n = 0;
    for para in text.split_nl() {
        for s in aft::wrap(f, para, w - 4) {
            let ln = aft::layout(f, &s);
            if ln.rect.3 > ln.rect.1 {
                let (t, b) = (n * lh + ln.rect.1, n * lh + ln.rect.3);
                tb = Some(tb.map_or((t, b), |(t0, b0)| (t0.min(t), b0.max(b))));
            }
            n += 1;
        }
    }
    tb.map_or(0, |(t, b)| b - t)
}

pub fn label_h(p: i32, field: i32) -> i32 {
    p + 2 + field
}

/// Отбивка « .»: точка высотой 2 — `2 + 2 + поле`.
pub fn sep_h(field: i32) -> i32 {
    label_h(2, field)
}

/// Дата на плашке: надпись от `x` плашки + 20 до её правого края, по центру, по вертикали `CenterEx`.
pub fn date_label(f: &mut Form, panel: usize, cx: i32, y: i32, text: &str) {
    let id = label(
        f,
        panel,
        Rect::new(cx + 20, y, CAPTION.0 - 20, CAPTION.1),
        text,
        "Center",
        false,
    );
    f.nodes[id].p.insert("AlignY".into(), "CenterEx".into());
}

/// Ширина плашки даты `Bm.FormInfo2.2Caption` и её высота.
pub const CAPTION: (i32, i32) = (298, 22);
/// Кнопка «запомнить» `2Mem*`.
pub const MEM: (i32, i32) = (28, 23);

/// Ролики «телевизора» и их веса; к каждому весу прибавляется 1 — сумма [`REEL_SUM`].
const REELS: [(char, u32); 20] = [
    ('a', 9),
    ('b', 5),
    ('c', 9),
    ('d', 9),
    ('e', 7),
    ('f', 5),
    ('g', 7),
    ('h', 1),
    ('k', 3),
    ('l', 1),
    ('m', 0),
    ('n', 3),
    ('o', 3),
    ('p', 2),
    ('q', 3),
    ('r', 2),
    ('s', 3),
    ('t', 4),
    ('u', 5),
    ('v', 3),
];

/// Сумма весов роликов с прибавкой: тяга — `x = I[0, REEL_SUM − 1]`.
pub const REEL_SUM: u32 = 104;

/// Ролик по числу `x`: по роликам с первого `x −= вес + 1`, первый с `x < 0`; дошли до конца — последний.
pub fn reel(x: u32) -> char {
    let mut x = i64::from(x);
    for (c, w) in REELS {
        x -= i64::from(w) + 1;
        if x < 0 {
            return c;
        }
    }
    REELS[REELS.len() - 1].0
}

/// «Телевизор» инфоцентра и журнала.
/// При поиске и в журнале выбор тоже расходует число интерфейса.
#[derive(Default)]
pub(super) struct Television {
    reel: Option<char>,
    cycle: Option<(u64, u64)>,
}

impl Television {
    pub fn select(&mut self, news: bool, rng: &mut u64) {
        let x = super::form_sound::rand_below(rng, REEL_SUM);
        self.reel = news.then(|| reel(x));
        self.cycle = None;
    }

    fn keys(&self) -> (String, String) {
        match self.reel {
            Some(r) => (format!("Bm.News.2{r}a"), format!("Bm.News.2{r}i")),
            None => ("Bm.News.2FindA".into(), "Bm.News.2FindI".into()),
        }
    }

    pub fn apply(&self, f: &mut Form) {
        if let Some(id) = f.find("TV") {
            let (image, first) = self.keys();
            let p = &mut f.nodes[id].p;
            p.insert("Image".into(), image);
            p.insert("ImageFirst".into(), format!("GI,{first}"));
            if let Some((start, _)) = self.cycle {
                p.insert("MvStart".into(), start.to_string());
            }
        }
    }

    pub fn tick(
        &mut self,
        f: &mut Form,
        res: &mut crate::forms::res::Res,
        now: u64,
        rng: &mut u64,
    ) {
        if !f.find("TV").is_some_and(|i| f.nodes[i].active) {
            return;
        }
        if let Some((start, period)) = self.cycle {
            if now.saturating_sub(start) < period {
                return;
            }
            self.select(self.reel.is_some(), rng);
        }
        let (image, first) = self.keys();
        let key = format!("pbuf:{image}|{first}");
        let period = res.pbuf_sheet(&key).map_or(1000, |s| s.period(50));
        self.cycle = Some((now, period));
        self.apply(f);
    }
}

pub fn recolor(text: &str) -> String {
    mv_core::dialog::dialog_colors(text, "<color=0,50,200>")
        .replace("<color=255,240,100>", "<color=0,50,200>")
}

pub fn label(f: &mut Form, panel: usize, r: Rect, text: &str, align_x: &str, wrap: bool) -> usize {
    let id = f.add_child(panel, Kind::Label, r, 0.0);
    let n = &mut f.nodes[id];
    n.text = text.split_nl().map(str::to_string).collect();
    for (k, v) in [
        ("Font", super::settings::dialog_font()),
        ("TextColor", "0,0,0"),
        ("AlignX", align_x),
        ("AlignY", "Top"),
        ("WordWrap", if wrap { "True" } else { "False" }),
    ] {
        n.p.insert(k.into(), v.into());
    }
    id
}

pub fn image(f: &mut Form, panel: usize, r: Rect, key: &str, depth: f64) -> usize {
    let id = f.add_child(panel, Kind::Image, r, depth);
    let n = &mut f.nodes[id];
    n.p.insert("Image".into(), format!("GI,{key}"));
    n.p.insert("KindX".into(), "Left".into());
    n.p.insert("KindY".into(), "Top".into());
    id
}

pub fn note_text(date: &str, text: &str) -> String {
    format!("<color=255,240,100>{date}</color>\r\n \r\n{text}")
}

const BAR: (i32, i32, i32, i32) = (458, 125, 475, 525);
/// Размер картинки по ключу (концы бегунка полосы).
pub type Frame<'a> = &'a dyn Fn(&str) -> Option<(i32, i32, u32, u32)>;

pub fn content_height(news: &[NewsInfo], w: i32, extent: &dyn Fn(&str, i32) -> i32) -> i32 {
    let sep = sep_h(FIELD);
    10 + news
        .iter()
        .map(|n| CAPTION.1 + sep + label_h(extent(&recolor(&n.text), w), FIELD) + sep + 10)
        .sum::<i32>()
}

pub fn fill(
    f: &mut Form,
    news: &[NewsInfo],
    date: &dyn Fn(u32) -> String,
    extent: &dyn Fn(&str, i32) -> i32,
    top: i32,
    frame: Frame<'_>,
) -> (i32, i32) {
    let Some(panel) = f.find("PanelInfo") else {
        return (0, 0);
    };
    f.clear_added_of(panel);
    let (w, h) = f.nodes[panel].size;
    let content = content_height(news, w, extent);
    let top = top.clamp(0, (content - h).max(0));
    let sep = sep_h(FIELD);
    let mut y = 10 - top;
    for (k, n) in news.iter().enumerate().rev() {
        if y > h {
            break;
        }
        let text = recolor(&n.text);
        let th = label_h(extent(&text, w), FIELD);
        let block = CAPTION.1 + sep + th + sep + 10;
        if y + block < 0 {
            y += block;
            continue;
        }
        let cx = w - CAPTION.0;
        image(
            f,
            panel,
            Rect::new(cx, y, CAPTION.0, CAPTION.1),
            "Bm.FormInfo2.2Caption",
            1.0,
        );
        date_label(f, panel, cx, y, &date(n.day));
        let mem = image(
            f,
            panel,
            Rect::new(cx + CAPTION.0 - 10 - MEM.0, y - 5, MEM.0, MEM.1),
            "Bm.FormInfo2.2MemN",
            0.5,
        );
        f.nodes[mem].name = format!("MvMem{k}");
        y += CAPTION.1 + sep;
        label(f, panel, Rect::new(0, y, w, th), &text, "Auto", true);
        y += th + sep + 10;
    }
    if let Some(win) = f.nodes[panel].parent {
        // Полоса растёт с лентой на добавку высоты окна.
        let e = crate::forms::hd::info_grow(f.size.1);
        let bar = (BAR.0, BAR.1, BAR.2, BAR.3 + e);
        super::textscroll::bar(f, win, bar, (h, content, top), frame, "Info");
    }
    f.relayout();
    (top, content)
}

pub fn key_dy(k: &str, line: i32, page: i32) -> Option<i32> {
    match k {
        "ArrowUp" => Some(-line),
        "ArrowDown" => Some(line),
        "PageUp" => Some(-page),
        "PageDown" => Some(page),
        "Home" => Some(i32::MIN / 2),
        _ => None,
    }
}
