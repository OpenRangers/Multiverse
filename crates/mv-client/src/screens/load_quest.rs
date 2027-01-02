//! Текстовые квесты из главного меню `ML.LoadQuest`: вкладки, список со ступенью
//! доступа, строки, мышь и клавиши, карточка выбранного — картинка со срезанным углом и описание из
//! заголовка квеста. Запуск квеста без партии — отдельным шагом: пока «Старт» отдаёт имя квеста владельцу.
//! «Отмена» стала «МУЛЬТИПЛЕЕР» — комната квеста; закрытие — крестик и `Esc`.

use super::main_menu::{completed, profile_dir};
use crate::forms::SplitNl;
use crate::forms::{Form, Kind, NodeId, Rect, build, res::Res};
use crate::gfx::{Gfx, TexId};
use mv_data::cfg::BlockPar;
use mv_media::Rgba;

/// Строка списка: размер и шаг.
pub const ROW_W: i32 = 519;
pub const ROW_H: i32 = 37;
pub const ROW_STEP: i32 = 42;
/// Видимая высота списка — шаг `PgUp` / `PgDn`.
const LIST_H: i32 = 457;
const NAME_COLOR: &str = "165,183,143";
const GREY: &str = "112,112,112";
/// Цвет подстановок в описании.
const BLUE: &str = "0,71,234";
/// Картинка квеста: размер и срез правого верхнего угла.
pub const PIC: (u32, u32) = (196, 226);
pub const CUT: u32 = 23;

/// Запись `PlanetQuest.List`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Имя блока: номер квеста или имя (`Prison`).
    pub id: String,
    pub name: String,
    pub group: i32,
    pub access: i32,
    pub genre: String,
    pub length: i32,
    pub image: Option<String>,
}

/// Записи по порядку блоков `Lang.dat`.
pub fn entries(lang: &BlockPar) -> Vec<Entry> {
    let Some(b) = lang.block("PlanetQuest.List") else {
        return vec![];
    };
    b.blocks()
        .map(|(id, e)| {
            let s = |k: &str| e.get(k).map(|v| v.trim().to_string()).unwrap_or_default();
            let n = |k: &str, d: i32| e.get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(d);
            Entry {
                id: id.to_string(),
                name: s("Name"),
                group: n("Group", -1),
                access: n("Access", 0),
                genre: s("Genre"),
                length: n("Length", 0),
                image: Some(s("Image")).filter(|v| !v.is_empty()),
            }
        })
        .collect()
}

/// Номер квеста 0…9999 — имя блока-число.
pub fn number(id: &str) -> Option<usize> {
    id.parse::<usize>().ok().filter(|&n| n < 10_000)
}

fn is_done(e: &Entry, done: &[bool]) -> bool {
    number(&e.id).is_some_and(|n| done.get(n) == Some(&true))
}

/// Записи вкладки `k`: индексы в `list`; на вкладках 0 и 1 — по `Access` (при равном — порядок блоков).
pub fn tab(list: &[Entry], k: i32) -> Vec<usize> {
    let mut v: Vec<usize> = (0..list.len()).filter(|&i| list[i].group == k).collect();
    if k != 2 {
        v.sort_by_key(|&i| list[i].access);
    }
    v
}

/// `Access` записи на вкладке: на вкладке 2 — 0.
fn access(list: &[Entry], k: i32, i: usize) -> i32 {
    if k == 2 { 0 } else { list[i].access }
}

/// Ступень доступа вкладки: первая группа `Access > 0`, где непройденных больше одного; в конце 0 → 1.
pub fn level(list: &[Entry], rows: &[usize], k: i32, done: &[bool]) -> i32 {
    let mut a = 0;
    let mut i = 0;
    while i < rows.len() {
        let acc = access(list, k, rows[i]);
        let j = i + rows[i..]
            .iter()
            .take_while(|&&r| access(list, k, r) == acc)
            .count();
        a = acc;
        let passed = rows[i..j]
            .iter()
            .filter(|&&r| is_done(&list[r], done))
            .count();
        if acc > 0 && passed + 1 < j - i {
            break;
        }
        i = j;
    }
    if a == 0 { 1 } else { a }
}

/// Номер группы `Access` каждой строки.
fn group_index(list: &[Entry], rows: &[usize], k: i32) -> Vec<usize> {
    let mut out = Vec::with_capacity(rows.len());
    let mut g = 0;
    for (n, &r) in rows.iter().enumerate() {
        if n > 0 && access(list, k, r) != access(list, k, rows[n - 1]) {
            g += 1;
        }
        out.push(g);
    }
    out
}

/// Фон строки.
pub fn slot_key(available: bool, selected: bool, hover: bool, group: usize) -> &'static str {
    if !available {
        "Bm.FormLoadQuest.2SlotDisabled"
    } else if selected {
        "Bm.FormLoadQuest.2SlotActive"
    } else if hover {
        "Bm.FormLoadQuest.2SlotOnMouse"
    } else if group.is_multiple_of(2) {
        "Bm.FormLoadQuest.2SlotNormal"
    } else {
        "Bm.FormLoadQuest.2SlotNormal2"
    }
}

/// Описание квеста: подстановки синим, затем метки текста игры (как на экране квеста).
pub fn describe(text: &str, lang: &dyn Fn(&str) -> String, date: &str) -> String {
    let blue = |v: &str| format!("<color={BLUE}>{v}</color>");
    let mut s = text.to_string();
    for (tag, key) in [
        ("<Ranger>", "FormLoadQuest.PRanger"),
        ("<ToPlanet>", "FormLoadQuest.PToPlanet"),
        ("<ToStar>", "FormLoadQuest.PToStar"),
        ("<FromPlanet>", "FormLoadQuest.PFromPlanet"),
        ("<FromStar>", "FormLoadQuest.PFromStar"),
    ] {
        s = s.replace(tag, &blue(&lang(key)));
    }
    for (tag, v) in [
        ("<Parsec>", "10"),
        ("<Date>", date),
        ("<Day>", "30"),
        ("<Money>", "10000"),
    ] {
        s = s.replace(tag, &blue(v));
    }
    let s = s.replace("<clr>", &format!("<color={BLUE}>"));
    let t = super::pquest::text(&s.replace("\r\n", "\n"));
    let lines: Vec<&str> = t
        .split_nl()
        .map(|l| l.trim_matches(|c: char| c == ' ' || c == '\r'))
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n")
}

/// Веса прохода масштабирования: у каждой точки результата — исходные точки и их веса. Ядро
/// Ланцоша с окном 3, центр `i / s` без сдвига на полточки, за краем точки отражаются, веса не нормируются.
fn lanczos_weights(src: u32, dst: u32) -> Vec<Vec<(usize, f64)>> {
    let sinc = |t: f64| if t == 0.0 { 1.0 } else { t.sin() / t };
    let kernel = |x: f64| {
        let t = std::f64::consts::PI * x;
        if x.abs() < 3.0 {
            sinc(t) * sinc(t / 3.0)
        } else {
            0.0
        }
    };
    let s = f64::from(dst) / f64::from(src);
    // Уменьшение растягивает ядро по исходным точкам.
    let k = s.min(1.0);
    let w = i64::from(src);
    (0..dst)
        .map(|i| {
            let c = f64::from(i) / s;
            let (a, b) = ((c - 3.0 / k).ceil() as i64, (c + 3.0 / k).floor() as i64);
            (a..=b)
                .map(|n| {
                    let at = if n < 0 {
                        -n
                    } else if n >= w {
                        2 * w - n - 1
                    } else {
                        n
                    };
                    (at.clamp(0, w - 1) as usize, k * kernel((c - n as f64) * k))
                })
                .collect()
        })
        .collect()
}

pub(crate) fn scaled(src: &Rgba, w: u32, h: u32) -> Rgba {
    if (src.w, src.h) == (w, h) || src.w == 0 || src.h == 0 {
        return src.clone();
    }
    // Один проход: `lines` строк, точки строки через `step`, строки через `pitch` (в точках).
    let pass = |px: &[u8],
                weights: &[Vec<(usize, f64)>],
                at: &dyn Fn(usize, usize) -> usize,
                out: &mut [u8],
                to: &dyn Fn(usize, usize) -> usize,
                lines: usize| {
        for line in 0..lines {
            for (i, ws) in weights.iter().enumerate() {
                for ch in 0..4 {
                    let v: f64 = ws
                        .iter()
                        .map(|&(n, k)| f64::from(px[at(line, n) * 4 + ch]) * k)
                        .sum();
                    out[to(line, i) * 4 + ch] = v.clamp(0.0, 255.0) as u8;
                }
            }
        }
    };
    let (sw, sh) = (src.w as usize, src.h as usize);
    let (dw, dh) = (w as usize, h as usize);
    let mut mid = vec![0u8; dw * sh * 4];
    pass(
        &src.px,
        &lanczos_weights(src.w, w),
        &|y, x| y * sw + x,
        &mut mid,
        &|y, x| y * dw + x,
        sh,
    );
    let mut px = vec![0u8; dw * dh * 4];
    pass(
        &mid,
        &lanczos_weights(src.h, h),
        &|x, y| y * dw + x,
        &mut px,
        &|x, y| y * dw + x,
        dw,
    );
    Rgba { w, h, px }
}

/// Картинка квеста 196×226 со срезанным правым верхним углом.
pub fn card_picture(src: &Rgba) -> Option<Rgba> {
    if src.w == 0
        || src.h == 0
        || (src.w as usize)
            .checked_mul(src.h as usize)
            .and_then(|n| n.checked_mul(4))
            != Some(src.px.len())
    {
        return None;
    }
    let mut out = scaled(src, PIC.0, PIC.1);
    for y in 0..PIC.1 {
        for x in 0..PIC.0 {
            let i = ((y * PIC.0 + x) * 4 + 3) as usize;
            out.px[i] = if y < CUT && x > PIC.0 - CUT + y {
                0
            } else {
                255
            };
        }
    }
    Some(out)
}

/// Что сделать владельцу.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// В главное меню.
    Close,
    /// Запустить квест.
    Start(String),
    /// «МУЛЬТИПЛЕЕР» — комната квеста.
    Multiplayer,
}

/// Экран списка квестов поверх формы `ML.LoadQuest`.
pub struct LoadQuest {
    list: Vec<Entry>,
    done: Vec<bool>,
    pub tab: i32,
    rows: Vec<usize>,
    groups: Vec<usize>,
    level: i32,
    pub sel: Option<usize>,
    hover: Option<usize>,
    scroll: i32,
    row_nodes: Vec<(NodeId, NodeId)>,
    picture: Option<Rgba>,
    pic_dirty: bool,
    tex: Option<TexId>,
    last_click: Option<(usize, std::time::Instant)>,
    /// Второе нажатие по той же строке — «Старт» на отпускании.
    start_req: Option<usize>,
    /// Размеры концов бегунка полосы (`Bm.SB.2V1_*`).
    frame: std::collections::HashMap<String, (i32, i32, u32, u32)>,
    /// Нажатые части полос списка и описания.
    sb: super::textscroll::Sb,
    msg_sb: super::textscroll::Sb,
    /// Шрифт описания (высота текста для полосы).
    font: Option<std::sync::Arc<mv_media::aft::Font>>,
}

impl LoadQuest {
    /// Открытие: вкладка — прошлая; список заново, выбрана первая запись.
    pub fn open(form: &mut Form, res: &mut Res, tab: i32) -> Self {
        let done = profile_dir()
            .and_then(|p| std::fs::read(p.join("QuestComplate.dat")).ok())
            .map(|d| completed(&d))
            .unwrap_or_default();
        let mut q = Self {
            list: entries(&res.cfg.lang),
            done,
            tab,
            rows: vec![],
            groups: vec![],
            level: 1,
            sel: None,
            hover: None,
            scroll: 0,
            row_nodes: vec![],
            picture: None,
            pic_dirty: false,
            tex: None,
            last_click: None,
            start_req: None,
            sb: Default::default(),
            msg_sb: Default::default(),
            font: super::textscroll::font_key(form, &super::textscroll::MESSAGE)
                .and_then(|k| res.font(&k)),
            frame: ["Bm.SB.2V1_TopN", "Bm.SB.2V1_BottomN"]
                .iter()
                .filter_map(|k| res.frame(k).map(|r| (k.to_string(), r)))
                .collect(),
        };
        q.set_tab(form, res, tab);
        if let Some(id) = form.find("ButCancel") {
            form.nodes[id]
                .p
                .insert("CaptionText".into(), "МУЛЬТИПЛЕЕР".into());
        }
        q
    }

    /// Возврат из квеста: прохождения — заново, вкладка — та же, список — с начала.
    pub fn reload(&mut self, form: &mut Form, res: &Res) {
        self.done = profile_dir()
            .and_then(|p| std::fs::read(p.join("QuestComplate.dat")).ok())
            .map(|d| completed(&d))
            .unwrap_or_default();
        let k = self.tab;
        self.set_tab(form, res, k);
    }

    fn available(&self, row: usize) -> bool {
        access(&self.list, self.tab, self.rows[row]) <= self.level
    }

    /// Вкладка: список с начала, выбор — первая запись.
    pub fn set_tab(&mut self, form: &mut Form, res: &Res, k: i32) {
        self.last_click = None;
        self.start_req = None;
        self.tab = k;
        self.rows = tab(&self.list, k);
        self.groups = group_index(&self.list, &self.rows, k);
        self.level = level(&self.list, &self.rows, k, &self.done);
        self.scroll = 0;
        self.hover = None;
        for i in 0..3 {
            if let Some(id) = form.find(&format!("ButGroup{i}")) {
                form.nodes[id].btn.down = i == k;
            }
        }
        self.build_rows(form);
        let first = (!self.rows.is_empty() && self.available(0)).then_some(0);
        self.select(form, res, first);
    }

    fn build_rows(&mut self, form: &mut Form) {
        form.clear_added("PanelSlot");
        self.row_nodes.clear();
        let Some(slot) = form.find("PanelSlot") else {
            return;
        };
        for (n, &r) in self.rows.clone().iter().enumerate() {
            let e = self.list[r].clone();
            let avail = self.available(n);
            let row = form.add_child(
                slot,
                Kind::Panel,
                Rect::new(0, ROW_STEP * n as i32, ROW_W, ROW_H),
                1.0,
            );
            form.nodes[row].added = true;
            let bg = form.add_child(row, Kind::Image, Rect::new(0, 0, ROW_W, ROW_H), 10.0);
            set(form, bg, &[("KindX", "Left"), ("KindY", "Top")]);
            let color = if avail { NAME_COLOR } else { GREY };
            let num = number(&e.id);
            let name_w = if num.is_some() {
                262 - 33 - 1 - 14
            } else {
                262 - 14
            };
            let name = form.add_child(row, Kind::Label, Rect::new(14, 0, name_w, ROW_H), 7.0);
            set(
                form,
                name,
                &[
                    ("Font", "Font.2Normal"),
                    ("TextColor", color),
                    ("AlignX", "Left"),
                    ("AlignY", "CenterEx"),
                    ("WordWrap", "False"),
                ],
            );
            form.nodes[name].text = vec![e.name.clone()];
            if num.is_some() {
                let k = format!(
                    "GI,Bm.FormLoadQuest.2D{}{}",
                    e.length + 1,
                    if avail { "" } else { "D" }
                );
                let icon = form.add_child(
                    row,
                    Kind::Image,
                    Rect::new(262 - 33, (ROW_H - 28) / 2, 33, 28),
                    9.0,
                );
                set(
                    form,
                    icon,
                    &[("Image", &k), ("KindX", "Left"), ("KindY", "Top")],
                );
            }
            let passed = is_done(&e, &self.done);
            let genre_r = if passed { ROW_W - 10 - 43 } else { ROW_W };
            // Место — по снимку рядом с игрой (1280×720): с `y = 1` жанр стоял на точку ниже.
            let genre = form.add_child(row, Kind::Label, Rect::new(267, 0, genre_r - 267, 35), 7.0);
            set(
                form,
                genre,
                &[
                    ("Font", "Font.2Small"),
                    ("TextColor", color),
                    ("AlignX", "Left"),
                    ("AlignY", "Center"),
                    ("WordWrap", "True"),
                ],
            );
            form.nodes[genre].text = vec![e.genre.trim().to_string()];
            if passed {
                let mark = form.add_child(
                    row,
                    Kind::Image,
                    Rect::new(ROW_W - 10 - 43, (ROW_H - 43) / 2, 43, 43),
                    9.0,
                );
                set(
                    form,
                    mark,
                    &[
                        ("Image", "GI,Bm.FormRewards.2_33"),
                        ("KindX", "Left"),
                        ("KindY", "Top"),
                    ],
                );
            }
            self.row_nodes.push((row, bg));
        }
        self.restyle(form);
        form.relayout();
    }

    /// Фоны строк и место списка по прокрутке.
    fn restyle(&self, form: &mut Form) {
        for (n, &(row, bg)) in self.row_nodes.iter().enumerate() {
            let key = slot_key(
                self.available(n),
                self.sel == Some(n),
                self.hover == Some(n),
                self.groups[n],
            );
            form.nodes[bg].p.insert("Image".into(), format!("GI,{key}"));
            form.nodes[row].pos = (0, ROW_STEP * n as i32 - self.scroll);
        }
        // Полоса списка.
        if let Some(panel) = form.find("MainPanel") {
            let content = ROW_STEP * self.rows.len() as i32 - (ROW_STEP - ROW_H);
            let frame = self.frame.clone();
            super::textscroll::bar(
                form,
                panel,
                (574, 152, 591, 609),
                (LIST_H, content, self.scroll),
                &|k| frame.get(k).copied(),
                "List",
            );
        }
        form.relayout();
    }

    /// Выбор строки: «Старт», картинка, описание.
    fn select(&mut self, form: &mut Form, res: &Res, row: Option<usize>) {
        self.sel = row.filter(|&n| n < self.rows.len() && self.available(n));
        form.set_disabled("ButStart", self.sel.is_none());
        let e = self.sel.map(|n| self.list[self.rows[n]].clone());
        self.picture = e
            .as_ref()
            .and_then(|e| e.image.as_ref())
            .and_then(|k| res.rgba(k))
            .and_then(|im| card_picture(&im));
        self.pic_dirty = true;
        let text = e.map(|e| describe_quest(res, &e.id)).unwrap_or_default();
        self.card_text(form, &text);
        if let Some(n) = self.sel {
            // Выбранная строка — в видимую часть списка.
            let top = ROW_STEP * n as i32;
            if top < self.scroll {
                self.scroll = top;
            } else if top + ROW_H > self.scroll + LIST_H {
                self.scroll = top + ROW_H - LIST_H;
            }
        }
        self.restyle(form);
    }

    fn max_scroll(&self) -> i32 {
        (ROW_STEP * self.rows.len() as i32 - (ROW_STEP - ROW_H) - LIST_H).max(0)
    }

    /// Прокрутка списка на `dy` точек.
    pub fn scroll_by(&mut self, form: &mut Form, dy: i32) {
        self.scroll = (self.scroll + dy).clamp(0, self.max_scroll());
        let (x, y) = form.mouse;
        self.hover = self.row_at(form, x, y);
        self.restyle(form);
    }

    /// Нажатие мыши: полосы прокрутки; `true` — полоса взяла мышь.
    pub fn mouse_down(&mut self, form: &mut Form) -> bool {
        if let Some(dy) = self.sb.down(form, "List", self.scroll, (ROW_STEP, LIST_H)) {
            self.scroll_by(form, dy);
            super::textscroll::look(form, "List", &self.sb);
            return true;
        }
        let caps = &self.frame;
        super::textscroll::down_in(form, &super::textscroll::MESSAGE, &mut self.msg_sb, &|k| {
            caps.get(k).copied()
        })
    }

    /// Отпускание: `true` — была нажата полоса.
    pub fn sb_up(&mut self) -> bool {
        self.sb.up() | self.msg_sb.up()
    }

    /// Кадр: повтор нажатия, таскание бегунка, картинки полос по состоянию.
    pub fn sb_tick(&mut self, form: &mut Form, now: u64) {
        let content = (ROW_STEP * self.rows.len() as i32 - (ROW_STEP - ROW_H)).max(LIST_H);
        if let Some(t) = self.sb.tick(
            form,
            "List",
            now,
            (LIST_H, content, self.scroll),
            (ROW_STEP, LIST_H),
        ) {
            self.scroll = t;
            self.restyle(form);
        }
        super::textscroll::look(form, "List", &self.sb);
        let caps = &self.frame;
        super::textscroll::tick_in(
            form,
            &super::textscroll::MESSAGE,
            &mut self.msg_sb,
            now,
            &|k| caps.get(k).copied(),
        );
    }

    /// Колесо: над описанием — описание, иначе список.
    pub fn card_text(&self, form: &mut Form, text: &str) {
        form.set_text("MessageText", text);
        if let Some(font) = self.font.as_ref() {
            super::textscroll::reset_in(form, &super::textscroll::MESSAGE, font, &|k| {
                self.frame.get(k).copied()
            });
        }
    }

    pub fn card_wheel(&mut self, form: &mut Form, lines: i32) -> bool {
        let caps = &self.frame;
        super::textscroll::wheel_in(form, &super::textscroll::MESSAGE, lines, &|k| {
            caps.get(k).copied()
        })
    }

    pub fn wheel(&mut self, form: &mut Form, lines: i32) {
        let caps = &self.frame;
        if !super::textscroll::wheel_in(form, &super::textscroll::MESSAGE, lines, &|k| {
            caps.get(k).copied()
        }) {
            self.scroll_by(form, -lines * ROW_STEP);
        }
    }

    /// Строка под точкой экрана.
    fn row_at(&self, form: &Form, x: i32, y: i32) -> Option<usize> {
        let slot = &form.nodes[form.find("PanelSlot")?];
        if !slot.clip.has(x, y) {
            return None;
        }
        let ly = y - slot.rect.y + self.scroll;
        let n = (ly / ROW_STEP) as usize;
        (ly % ROW_STEP < ROW_H && n < self.rows.len()).then_some(n)
    }

    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        let h = self.row_at(form, x, y);
        if h != self.hover {
            self.hover = h;
            self.restyle(form);
        }
    }

    pub fn click_row(&mut self, form: &mut Form, res: &Res, x: i32, y: i32) {
        let Some(n) = self.row_at(form, x, y) else {
            return;
        };
        if !self.available(n) {
            self.last_click = None;
            self.start_req = None;
            self.select(form, res, None);
            return;
        }
        let now = std::time::Instant::now();
        let entry = self.rows[n];
        self.start_req = self
            .last_click
            .is_some_and(|(r, t)| r == entry && now.duration_since(t).as_millis() < 500)
            .then_some(entry);
        self.last_click = Some((entry, now));
        self.select(form, res, Some(n));
    }

    /// Отпускание после двойного нажатия по строке — «Старт».
    pub fn take_start(&mut self) -> Option<Out> {
        if self
            .start_req
            .take()
            .is_some_and(|i| self.sel.is_some_and(|n| self.rows[n] == i))
        {
            self.start()
        } else {
            None
        }
    }

    /// Вкладка нажата мышью: залипающая кнопка при нажатии только залипает, щелчка не
    /// даёт — другая залипшая вкладка и есть выбор.
    pub fn sync_tabs(&mut self, form: &mut Form, res: &Res) {
        let pressed = (0..3).find(|&k| {
            k != self.tab
                && form
                    .find(&format!("ButGroup{k}"))
                    .is_some_and(|id| form.nodes[id].btn.down)
        });
        if let Some(k) = pressed {
            self.set_tab(form, res, k);
        }
    }

    /// Кнопка формы: вкладки, «Отмена», крестик, «Старт».
    pub fn button(&mut self, form: &mut Form, res: &Res, name: &str) -> Option<Out> {
        match name {
            "ButClose" => Some(Out::Close),
            "ButCancel" => Some(Out::Multiplayer),
            "ButStart" => self.start(),
            _ => {
                let k = name.strip_prefix("ButGroup")?.parse::<i32>().ok()?;
                if k != self.tab {
                    self.set_tab(form, res, k);
                } else {
                    // Залипающая кнопка не отжимается повторным щелчком по своей вкладке.
                    if let Some(id) = form.find(name) {
                        form.nodes[id].btn.down = true;
                    }
                }
                None
            }
        }
    }

    fn start(&self) -> Option<Out> {
        self.sel
            .map(|n| Out::Start(self.list[self.rows[n]].id.clone()))
    }

    /// Клавиши.
    pub fn key(&mut self, form: &mut Form, res: &Res, code: &str) -> Option<Out> {
        let last_avail = (0..self.rows.len()).rev().find(|&n| self.available(n));
        match code {
            "Escape" | "KeyQ" => return Some(Out::Close),
            "Enter" | "NumpadEnter" => return self.start(),
            "ArrowUp" => {
                let n = match self.sel {
                    Some(s) => s.saturating_sub(1),
                    None => 0,
                };
                self.select(form, res, Some(n));
            }
            "ArrowDown" => {
                let n = match self.sel {
                    Some(s) if s + 1 < self.rows.len() && self.available(s + 1) => s + 1,
                    Some(s) => s,
                    None => 0,
                };
                self.select(form, res, Some(n));
            }
            "Home" => self.select(form, res, Some(0)),
            "End" => self.select(form, res, last_avail),
            "PageUp" => self.scroll_by(form, -LIST_H),
            "PageDown" => self.scroll_by(form, LIST_H),
            "Tab" => self.set_tab(form, res, (self.tab + 1) % 3),
            _ => {}
        }
        None
    }

    /// Картинка карточки — видеокарте (после смены выбора).
    pub fn upload(&mut self, form: &mut Form, gfx: &mut Gfx) {
        if !std::mem::take(&mut self.pic_dirty) {
            return;
        }
        let Some(id) = form.find("ImageMap") else {
            return;
        };
        match &self.picture {
            Some(p) => {
                let t = match self.tex {
                    Some(t) => gfx.update(t, p),
                    None => gfx.upload(p),
                };
                self.tex = Some(t);
                form.nodes[id].buf = Some((t, (p.w, p.h)));
            }
            None => form.nodes[id].buf = None,
        }
    }

    /// Выбранный квест (журнал шагов).
    pub fn selected(&self) -> Option<&str> {
        self.sel.map(|n| self.list[self.rows[n]].id.as_str())
    }

    /// Список (строки и его полоса) показан или скрыт (комната квеста: у списка своё место — строки игроков).
    pub fn show_list(&mut self, form: &mut Form, visible: bool) {
        form.set_active("PanelSlot", visible);
        for k in 0..3 {
            form.set_active(&format!("ButGroup{k}"), visible);
        }
        if visible {
            self.restyle(form);
        } else {
            self.sb_up();
            for n in &mut form.nodes {
                if n.name.starts_with("MvSbList") {
                    n.active = false;
                }
            }
        }
    }

    /// Выбрать запись `id`: вкладка — её, если запись там доступна (комната квеста — выбор создателя).
    pub fn select_id(&mut self, form: &mut Form, res: &Res, id: &str) {
        if self.selected() == Some(id) {
            return;
        }
        for k in 0..3 {
            let rows = tab(&self.list, k);
            if rows.iter().any(|&i| self.list[i].id == id) {
                if k != self.tab {
                    self.set_tab(form, res, k);
                }
                if let Some(n) = (0..self.rows.len()).find(|&n| self.list[self.rows[n]].id == id) {
                    self.select(form, res, Some(n));
                }
                return;
            }
        }
    }

    /// Карточка записи `id` (картинка и описание) без выбора в списке — у гостя комнаты квеста; `None` — пусто.
    pub fn show_card(&mut self, form: &mut Form, res: &Res, id: Option<&str>) {
        let e = id.and_then(|id| self.list.iter().find(|e| e.id == id).cloned());
        self.picture = e
            .as_ref()
            .and_then(|e| e.image.as_ref())
            .and_then(|k| res.rgba(k))
            .and_then(|im| card_picture(&im));
        self.pic_dirty = true;
        let text = e.map(|e| describe_quest(res, &e.id)).unwrap_or_default();
        form.set_text("MessageText", &text);
        if let Some(font) = self.font.clone() {
            let caps = &self.frame;
            super::textscroll::reset_in(form, &super::textscroll::MESSAGE, &font, &|k| {
                caps.get(k).copied()
            });
        }
    }

    /// Своя картинка карточки (лобби «ВОЙТИ»: портреты рейнджеров партии) размером [`PIC`]; `None` — без картинки.
    pub fn set_picture(&mut self, p: Option<Rgba>) {
        self.picture = p;
        self.pic_dirty = true;
    }

    /// Имя записи `id` (строка списка); нет — сам `id`.
    pub fn name_of(&self, id: &str) -> String {
        self.list
            .iter()
            .find(|e| e.id == id)
            .map_or_else(|| id.to_string(), |e| e.name.clone())
    }
}

fn set(form: &mut Form, id: NodeId, params: &[(&str, &str)]) {
    for (k, v) in params {
        form.nodes[id].p.insert((*k).into(), (*v).into());
    }
}

/// Описание квеста `id`: файл — по ключу `PlanetQuest.PlanetQuest.<id>`, текст «описание квеста» из заголовка.
fn describe_quest(res: &Res, id: &str) -> String {
    let Some(path) = build::lang(&res.cfg, &format!("PlanetQuest.PlanetQuest.{id}")) else {
        return String::new();
    };
    let Some(bytes) = res.read_path(path.trim()) else {
        return String::new();
    };
    let Ok(q) = mv_tq::Quest::parse(&bytes) else {
        return String::new();
    };
    let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
    describe(&q.description, &lang, &super::space_hud::date(res, 1000))
}
