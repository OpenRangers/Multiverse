use super::info::{self, CAPTION, MEM};
use super::msgbox::{Answer, Icon, MsgBox};
use crate::forms::{Event, Form, Kind, Rect, build, res::Res};
use crate::gfx::{Draw, Gfx};
use mv_proto::JournalView;

/// Длина поля ввода при наборе; вставка из буфера длиннее.
const FIELD_MAX: usize = 500;
/// Наибольшая длина записи в мире (`mv_world::journal::RECORD_MAX`): больше из буфера не берётся.
const RECORD_MAX: usize = 4000;
/// Вместимость журнала в мире (mv_world/src/journal.rs).
const RECORDS: usize = 2000;
const BAR: (i32, i32, i32, i32) = (458, 110, 475, 445);
/// Метка полосы ([`super::textscroll::bar`]).
const SB: &str = "Journal";

/// Страница журнала: в первый раз за запуск — журнал, дальше — та, что была открыта.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Journal,
    News,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Close,
    /// Добавить запись (текст поля как есть; день ставит сервер).
    Add(String),
    /// Удалить запись по номеру в журнале (с 0, от первой).
    Delete(usize),
    Clear,
    NewsClear,
    /// «Запомнить» записи: заметка игрока «дата, пустая строка, текст» (протокол 92).
    Note(String),
}

/// О чём вопрос поверх окна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Delete(usize),
    Clear,
    NewsClear,
    /// Выгрузить страницу в файл (`Ctrl+Insert`); `Done` — окно «выгружено» с одной кнопкой.
    Extract(Page),
    Done,
}

/// Состояние команд до ответа сервера. Переживает закрытие окна.
#[derive(Default)]
pub(super) struct Pending {
    delete: bool,
    add: Option<String>,
    retries: std::collections::VecDeque<String>,
}

impl Pending {
    pub(super) fn rejected(&mut self, adding: bool) {
        if adding {
            if let Some(text) = self.add.take() {
                self.retries.push_back(text);
            }
        } else {
            self.delete = false;
        }
    }

    pub(super) fn confirm(&mut self, adding: bool, deleting: bool) {
        if adding {
            self.add = None;
        }
        if deleting {
            self.delete = false;
        }
    }
}

pub struct Journal {
    pub form: Form,
    page: Page,
    field: String,
    /// Каретка поля — номер знака.
    pos: usize,
    view: JournalView,
    pub(super) pending: Pending,
    /// Текущий день: дата в имени файла выгрузки.
    day: u32,
    top: i32,
    content: i32,
    line: i32,
    msg: Option<(MsgBox, Ask)>,
    /// Приём «телевизора»: у станции или на заселённой планете.
    reception: bool,
    rng: u64,
    tv: info::Television,
    sounds: Vec<String>,
    ambience: super::form_sound::FormSound,
    mems: Vec<(usize, String)>,
    notes: Vec<String>,
    /// Полоса прокрутки: нажатая часть и высоты концов бегунка.
    sb: super::textscroll::Sb,
    caps: std::collections::BTreeMap<String, (i32, i32, u32, u32)>,
}

impl Journal {
    /// Окно на экране `size` на странице `page`; `seed` — для роликов «телевизора».
    pub fn open(
        res: &mut Res,
        size: (i32, i32),
        page: Page,
        reception: bool,
        seed: u64,
    ) -> Option<Self> {
        let mut form = build::build(&res.cfg, "Journal")?;
        form.layout(size.0, size.1, &|k| res.frame(k));
        form.set_active("BGBuf", false);
        form.set_active("PanelMain", false);
        // Поле ввода — надпись с кареткой.
        if let Some(id) = form.find("TextRecord") {
            let n = &mut form.nodes[id];
            n.kind = Kind::Label;
            for (k, v) in [
                ("Font", "Font.2Normal"),
                ("TextColor", "0,0,0"),
                ("AlignX", "Left"),
                ("AlignY", "CenterEx"),
                ("WordWrap", "False"),
            ] {
                n.p.insert(k.into(), v.into());
            }
        }
        let mut j = Self {
            form,
            page,
            field: String::new(),
            pos: 0,
            view: JournalView::default(),
            pending: Pending::default(),
            day: 0,
            top: 0,
            content: 0,
            line: 15,
            msg: None,
            reception,
            rng: seed | 1,
            tv: info::Television::default(),
            sounds: Vec::new(),
            ambience: super::form_sound::FormSound::load(&res.cfg.main, "Journal"),
            mems: Vec::new(),
            notes: Vec::new(),
            sb: super::textscroll::Sb::default(),
            caps: ["Bm.SB.2V1_TopN", "Bm.SB.2V1_BottomN"]
                .iter()
                .filter_map(|k| res.frame(k).map(|r| (k.to_string(), r)))
                .collect(),
        };
        j.switch(res, page);
        Some(j)
    }

    pub fn page(&self) -> Page {
        self.page
    }

    /// Текущий день партии.
    pub fn set_day(&mut self, day: u32) {
        self.day = day;
    }

    /// Тексты сообщений игрока: «запомнить» у записи с таким текстом недоступна.
    pub fn set_notes(&mut self, notes: Vec<String>) {
        self.notes = notes;
        self.mem_look();
    }

    /// Картинки «запомнить» по состоянию: заметка есть — `H`, под мышью — `A`, иначе `N`.
    fn mem_look(&mut self) {
        let (x, y) = self.form.mouse;
        for (id, t) in &self.mems {
            let n = &self.form.nodes[*id];
            let s = if self.notes.contains(t) {
                "H"
            } else if n.active && n.clip.has(x, y) {
                "A"
            } else {
                "N"
            };
            let img = format!("GI,Bm.FormInfo2.2Mem{s}");
            if n.p.get("Image") != Some(&img) {
                self.form.nodes[*id].p.insert("Image".into(), img);
            }
        }
    }

    pub fn set_view(&mut self, res: &mut Res, v: JournalView) {
        if self.view.records != v.records {
            self.cancel_delete();
        }
        self.view = v;
        self.feed(res);
    }

    fn cancel_delete(&mut self) {
        if matches!(self.msg, Some((_, Ask::Delete(_)))) {
            self.msg = None;
        }
    }

    pub(super) fn retry(&mut self, res: &mut Res) {
        if self.field.is_empty()
            && let Some(text) = self.pending.retries.pop_front()
        {
            self.pos = text.chars().count();
            self.field = text;
            self.show_field(res);
        }
    }

    /// Одна запись добавлена в конец или удалена (протокол 191).
    pub fn change(&mut self, res: &mut Res, add: Option<(i32, String)>, delete: Option<u32>) {
        self.cancel_delete();
        if add.is_some() && self.pending.add.is_some() {
            self.sounds.push("Sound.UserMsgAdd".into());
        }
        self.pending.confirm(add.is_some(), delete.is_some());
        if let Some(i) = delete.map(|i| i as usize)
            && i < self.view.records.len()
        {
            self.view.records.remove(i);
        }
        self.view.records.extend(add);
        self.feed(res);
    }

    pub fn records(&self) -> usize {
        self.view.records.len()
    }

    fn switch(&mut self, res: &mut Res, page: Page) {
        self.page = page;
        let f = &mut self.form;
        f.set_disabled("ButJournal", page == Page::Journal);
        f.set_disabled("ButNews", page == Page::News);
        f.set_active("PanelJournal", page == Page::Journal);
        f.set_active("TV", self.reception);
        f.set_active("TVNone", !self.reception);
        self.tv.select(page == Page::News, &mut self.rng);
        self.tv.apply(f);
        self.top = 0;
        self.show_field(res);
        self.feed(res);
    }

    /// Поле ввода: весь текст, каретка — у страницы журнала, прокрутка за кареткой — у рисования формы.
    fn show_field(&mut self, _res: &mut Res) {
        let Some(id) = self.form.find("TextRecord") else {
            return;
        };
        self.pos = self.pos.min(self.field.chars().count());
        self.form.nodes[id].text = vec![self.field.clone()];
        let caret = (self.page == Page::Journal).then_some(self.pos);
        crate::forms::edit::mark(&mut self.form, id, caret, true);
    }

    fn feed(&mut self, res: &mut Res) {
        let Some(panel) = self.form.find("PanelInfo") else {
            return;
        };
        self.build_feed(res, panel);
        let h = self.form.nodes[panel].size.1;
        let top = self.top.clamp(0, (self.content - h).max(0));
        if top != self.top {
            self.top = top;
            self.build_feed(res, panel);
        }
        self.bar();
    }

    fn page_h(&self) -> i32 {
        self.form
            .find("PanelInfo")
            .map_or(336, |id| self.form.nodes[id].size.1)
    }

    fn bar(&mut self) {
        let Some(panel) = self.form.find("PanelInfo") else {
            return;
        };
        let h = self.form.nodes[panel].size.1;
        if let Some(win) = self.form.nodes[panel].parent {
            let caps = &self.caps;
            super::textscroll::bar(
                &mut self.form,
                win,
                BAR,
                (h, self.content.max(h), self.top),
                &|k| caps.get(k).copied(),
                SB,
            );
            super::textscroll::look(&mut self.form, SB, &self.sb);
        }
    }

    fn build_feed(&mut self, res: &mut Res, panel: usize) {
        let font = res.font(super::settings::dialog_font());
        let small = res.font("Font.2Small");
        let lh = font.as_ref().map_or(15, |f| f.line_height());
        self.line = lh;
        let bold = res.font("Font.2NormalBold");
        let ext = |font: &Option<std::sync::Arc<mv_media::aft::Font>>, t: &str, w: i32| -> i32 {
            font.as_ref().map_or(15, |f| info::extent(f, t, w))
        };
        let res = &*res;
        let lang = |k: &str| build::lang(&res.cfg, k);
        let sub = res
            .frame("Bm.FormCount2.2SubN")
            .map_or((21, 21), |(_, _, w, h)| (w as i32, h as i32));
        let f = &mut self.form;
        f.clear_added_of(panel);
        let w = f.nodes[panel].size.0;
        let mut y = 10;
        // Плашка записи: дата по центру, «запомнить» справа; итог — x «запомнить», её узел и дата.
        let mut mems = Vec::new();
        let caption = |f: &mut Form, y: i32, day: i32| {
            let cx = w - CAPTION.0;
            info::image(
                f,
                panel,
                Rect::new(cx, y, CAPTION.0, CAPTION.1),
                "Bm.FormInfo2.2Caption",
                1.0,
            );
            let date = super::space_hud::date(res, day.max(0) as u32);
            info::date_label(f, panel, cx, y, &date);
            let mx = cx + CAPTION.0 - 10 - MEM.0;
            let mem = info::image(
                f,
                panel,
                Rect::new(mx, y - 5, MEM.0, MEM.1),
                "Bm.FormInfo2.2MemN",
                0.5,
            );
            f.nodes[mem].name = "MvMem".into();
            (mx, mem, date)
        };
        match self.page {
            Page::Journal => {
                // Страница журнала: поле надписей 8 — отбивка 12, текст `Р + 10`.
                let sep = info::sep_h(8);
                if let Some(t) = lang("FormInfo.RecordTitle") {
                    let th = info::label_h(ext(&bold, &t, w), 8);
                    let id = info::label(
                        f,
                        panel,
                        Rect::new(0, y - self.top, w, th),
                        &t,
                        "Center",
                        false,
                    );
                    // Заголовок страницы — свой шрифт, не по `FontDialog`: полужирный обычный.
                    f.nodes[id]
                        .p
                        .insert("Font".into(), "Font.2NormalBold".into());
                    y += th;
                }
                y += 10;
                for (i, (day, text)) in self.view.records.iter().enumerate().rev() {
                    let (mx, mem, date) = caption(f, y - self.top, *day);
                    mems.push((mem, info::note_text(&date, text)));
                    // «Удалить»: `правый край плашки − 15 − ширина «запомнить» − своя ширина`, на 3 выше плашки;
                    // от «запомнить» (она в 10 от края) — 5 точек.
                    let r = Rect::new(mx - 5 - sub.0, y - self.top - 3, sub.0, sub.1);
                    let id = info::image(f, panel, r, "Bm.FormCount2.2SubN", 0.5);
                    f.nodes[id].name = format!("MvDel{i}");
                    y += CAPTION.1 + sep;
                    let text = info::recolor(text);
                    let th = info::label_h(ext(&font, &text, w), 8);
                    info::label(
                        f,
                        panel,
                        Rect::new(0, y - self.top, w, th),
                        &text,
                        "Auto",
                        true,
                    );
                    y += th + sep + 10;
                }
                if !self.view.records.is_empty()
                    && let Some(t) = lang("FormInfo.RecordCount")
                {
                    let n = self.view.records.len();
                    let t = t.replace("<Count>", &format!("<color=0,50,200>{n}</color>"));
                    let th = info::label_h(ext(&small, &t, w), 8);
                    let id = info::label(
                        f,
                        panel,
                        Rect::new(0, y - self.top, w, th),
                        &t,
                        "Center",
                        false,
                    );
                    f.nodes[id].p.insert("Font".into(), "Font.2Small".into());
                    y += th;
                }
                // Хвост — 12 отбивок, чтобы последнюю запись можно было прокрутить к верху.
                y += 12 * sep;
            }
            Page::News => {
                // Сервер уже отобрал последние MaxPlayerNews этого игрока.
                for n in self.view.news.iter().rev() {
                    let (_, mem, date) = caption(f, y - self.top, n.day as i32);
                    mems.push((mem, info::note_text(&date, &n.text)));
                    let sep = info::sep_h(info::FIELD);
                    y += CAPTION.1 + sep;
                    let text = info::recolor(&n.text);
                    let th = info::label_h(ext(&font, &text, w), info::FIELD);
                    info::label(
                        f,
                        panel,
                        Rect::new(0, y - self.top, w, th),
                        &text,
                        "Auto",
                        true,
                    );
                    y += th + sep + 10;
                }
            }
        }
        self.content = y;
        f.relayout();
        self.mems = mems;
        self.mem_look();
    }

    fn ambient_tick(&mut self, now: u64) {
        self.sounds
            .extend(self.ambience.tick(now, 0, &mut self.rng));
    }

    pub fn draw(&mut self, res: &mut Res, gfx: &mut Gfx, now: u64) -> Vec<Draw> {
        self.ambient_tick(now);
        self.tv.tick(&mut self.form, res, now, &mut self.rng);
        // Полоса: повтор нажатия и таскание бегунка.
        let h = self.page_h();
        let t = self.sb.tick(
            &self.form,
            SB,
            now,
            (h, self.content.max(h), self.top),
            (self.line, h),
        );
        if let Some(t) = t {
            self.scroll(t - self.top);
        }
        let mut out = self.form.draw(res, gfx, now);
        if let Some((m, _)) = self.msg.as_mut() {
            out.extend(m.form.draw(res, gfx, now));
        }
        out
    }

    /// Звуки кнопок окна и вопроса и свои (`Sound.UserMsgAdd`, `Sound.NoMoney`).
    pub fn take_sounds(&mut self) -> Vec<String> {
        let mut out = std::mem::take(&mut self.sounds);
        let forms =
            std::iter::once(&mut self.form).chain(self.msg.iter_mut().map(|m| &mut m.0.form));
        for f in forms {
            f.events.retain(|e| match e {
                Event::Sound(s) => {
                    out.push(s.clone());
                    false
                }
                Event::Click(_) => true,
            });
        }
        out
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) {
        match self.msg.as_mut() {
            Some((m, _)) => m.mouse_move(x, y),
            None => {
                self.form.mouse_move(x, y);
                self.mem_look();
                super::textscroll::look(&mut self.form, SB, &self.sb);
            }
        }
    }

    /// Нажатие: полоса прокрутки — сдвиг сразу (дальше повтор в [`Self::draw`]); иначе — форме.
    pub fn mouse_down(&mut self) {
        match self.msg.as_mut() {
            Some((m, _)) => m.mouse_down(),
            None => {
                let h = self.page_h();
                if let Some(dy) = self.sb.down(&self.form, SB, self.top, (self.line, h)) {
                    super::textscroll::look(&mut self.form, SB, &self.sb);
                    if dy != 0 {
                        self.scroll(dy);
                    }
                    return;
                }
                self.form.mouse_down();
            }
        }
    }

    /// Отпускание: кнопки окна; «удалить» у записи — вопрос.
    pub fn mouse_up(&mut self, res: &mut Res) -> Vec<Out> {
        if let Some((m, _)) = self.msg.as_mut() {
            return match m.mouse_up() {
                Some(a) => self.answer(res, a),
                None => vec![],
            };
        }
        if self.sb.up() {
            super::textscroll::look(&mut self.form, SB, &self.sb);
            return vec![];
        }
        let (x, y) = self.form.mouse;
        self.form.mouse_up();
        let mut clicks = Vec::new();
        self.form.events.retain(|e| match e {
            Event::Click(n) => {
                clicks.push(n.clone());
                false
            }
            Event::Sound(_) => true,
        });
        let mut out = Vec::new();
        for c in clicks {
            out.extend(self.press(res, &c));
        }
        // «Запомнить»: заметки ещё нет — серверу, звук `Sound.UserMsgAdd`, кнопка недоступна.
        if out.is_empty() {
            let note = self.mems.iter().find_map(|(id, t)| {
                let n = &self.form.nodes[*id];
                (n.active && n.clip.has(x, y) && !self.notes.contains(t)).then(|| t.clone())
            });
            if let Some(t) = note {
                self.sounds.push("Sound.UserMsgAdd".into());
                self.notes.push(t.clone());
                self.mem_look();
                return vec![Out::Note(t)];
            }
        }
        if out.is_empty() && self.page == Page::Journal {
            let del = self.form.nodes.iter().find_map(|n| {
                let i = n.name.strip_prefix("MvDel")?.parse::<usize>().ok()?;
                (n.active && n.parent.is_some() && n.clip.has(x, y)).then_some(i)
            });
            if let Some(i) = del
                && !self.pending.delete
            {
                self.ask(res, Ask::Delete(i), "FormInfo.DelRecord");
            }
        }
        out
    }

    /// Колесо — на строку.
    pub fn wheel(&mut self, lines: i32) {
        self.scroll(-lines * self.line);
    }

    fn scroll(&mut self, dy: i32) {
        let Some(panel) = self.form.find("PanelInfo") else {
            return;
        };
        let h = self.form.nodes[panel].size.1;
        let top = (self.top + dy).clamp(0, (self.content - h).max(0));
        let d = top - self.top;
        if d == 0 {
            return;
        }
        self.top = top;
        for c in self.form.nodes[panel].children.clone() {
            if self.form.nodes[c].added {
                self.form.nodes[c].pos.1 -= d;
            }
        }
        self.form.relayout();
        self.bar();
    }

    /// Клавиша: `code` — имя (`Escape`, `Enter`, `Backspace`, `Delete`, стрелки, `PageUp`…) или буква в
    /// нижнем регистре, `text` — набранный знак.
    pub fn key(&mut self, res: &mut Res, code: &str, text: &str, ctrl: bool) -> Vec<Out> {
        if let Some((m, _)) = &self.msg {
            return match m.key(code) {
                Some(a) => self.answer(res, a),
                None => vec![],
            };
        }
        let page_h = self
            .form
            .find("PanelInfo")
            .map_or(336, |id| self.form.nodes[id].size.1);
        match code {
            "Escape" | "F1" => return vec![Out::Close],
            "Enter" if self.page == Page::Journal => return self.add(res),
            "Backspace" if ctrl => {
                self.field.clear();
                self.pos = 0;
            }
            "c" | "с" if ctrl => {
                crate::clipboard::set_text(&self.field);
            }
            "v" | "м" if ctrl => self.paste(),
            "Delete" if ctrl => match self.page {
                Page::Journal if !self.view.records.is_empty() => {
                    self.ask(res, Ask::Clear, "FormInfo.ClearRecord")
                }
                Page::News if !self.view.news.is_empty() => {
                    self.ask(res, Ask::NewsClear, "FormInfo.ClearNews")
                }
                _ => {}
            },
            "Insert" if ctrl => match self.page {
                Page::Journal if !self.view.records.is_empty() => {
                    self.ask(res, Ask::Extract(Page::Journal), "FormInfo.ExtractRecord")
                }
                Page::News if !self.view.news.is_empty() => {
                    self.ask(res, Ask::Extract(Page::News), "FormInfo.ExtractNews")
                }
                _ => {}
            },
            "ArrowUp" => self.scroll(-self.line),
            "ArrowDown" => self.scroll(self.line),
            "PageUp" => self.scroll(-page_h),
            "PageDown" => self.scroll(page_h),
            "Home" if self.page == Page::News => self.scroll(-self.top),
            "Backspace" | "Delete" | "ArrowLeft" | "ArrowRight" | "Home" | "End"
                if self.page == Page::Journal =>
            {
                crate::forms::edit::key(&mut self.field, &mut self.pos, code, false);
            }
            _ if !ctrl
                && self.page == Page::Journal
                && !text.is_empty()
                && !text.chars().any(char::is_control) =>
            {
                if self.field.chars().count() + text.chars().count() <= FIELD_MAX {
                    for c in text.chars() {
                        crate::forms::edit::insert(&mut self.field, &mut self.pos, c, FIELD_MAX);
                    }
                }
            }
            _ => return vec![],
        }
        self.show_field(res);
        vec![]
    }

    fn press(&mut self, res: &mut Res, name: &str) -> Vec<Out> {
        match name {
            "ButFormClose" => return vec![Out::Close],
            "ButJournal" if self.page != Page::Journal => self.switch(res, Page::Journal),
            "ButNews" if self.page != Page::News => self.switch(res, Page::News),
            "ButClear" => {
                self.field.clear();
                self.pos = 0;
                self.show_field(res);
            }
            "ButCopy" => {
                crate::clipboard::set_text(&self.field);
            }
            "ButPaste" => {
                self.paste();
                self.show_field(res);
            }
            "AddRecord" => return self.add(res),
            _ => {}
        }
        vec![]
    }

    /// Вставка: весь текст буфера, с переводами строк, вместо текста поля, каретка — в
    /// начало; тот же текст — ничего; текста в буфере нет — поле очищается, а буфер занят другой программой — поле как
    /// было. Предел — только [`RECORD_MAX`]: длиннее мир не хранит.
    fn paste(&mut self) {
        let Ok(t) = crate::clipboard::read() else {
            return;
        };
        let t = t.unwrap_or_default();
        let t: String = t.replace("\r\n", "\n").chars().take(RECORD_MAX).collect();
        if t != self.field {
            self.field = t;
            self.pos = 0;
        }
    }

    /// Добавить запись: текст без пробелов по краям не пуст — серверу, звук `Sound.UserMsgAdd`, поле пусто;
    /// иначе — `Sound.NoMoney`.
    fn add(&mut self, res: &mut Res) -> Vec<Out> {
        if self.field.trim().is_empty() || self.records() >= RECORDS || self.pending.add.is_some() {
            self.sounds.push("Sound.NoMoney".into());
            return vec![];
        }
        let text = std::mem::take(&mut self.field);
        self.pending.add = Some(text.clone());
        self.pos = 0;
        self.show_field(res);
        self.retry(res);
        vec![Out::Add(text)]
    }

    fn ask(&mut self, res: &mut Res, a: Ask, key: &str) {
        let t = build::lang_as_is(&res.cfg, key);
        let size = self.form.size;
        self.msg = MsgBox::open(res, size, &t, Icon::Question, true, true).map(|m| (m, a));
    }

    fn answer(&mut self, res: &mut Res, a: Answer) -> Vec<Out> {
        let Some((_, ask)) = self.msg.take() else {
            return vec![];
        };
        if a != Answer::Yes {
            return vec![];
        }
        vec![match ask {
            Ask::Delete(i) => {
                if self.pending.delete || i >= self.records() {
                    return vec![];
                }
                self.pending.delete = true;
                Out::Delete(i)
            }
            Ask::Clear => Out::Clear,
            Ask::NewsClear => Out::NewsClear,
            Ask::Extract(p) => {
                self.extract(res, p);
                return vec![];
            }
            Ask::Done => return vec![],
        }]
    }

    /// Выгрузка страницы в файл: `<профиль>\Save\<Journal|News>_<гггг>_<мм>_<дд>.txt`, затем окно
    /// `FormInfo.ExtractRecordDone` / `ExtractNewsDone` с путём цветом 255,240,100. Не записалось — окна нет.
    fn extract(&mut self, res: &mut Res, page: Page) {
        let entries: Vec<(i32, &str)> = match page {
            Page::Journal => self
                .view
                .records
                .iter()
                .map(|(d, t)| (*d, t.as_str()))
                .collect(),
            Page::News => self
                .view
                .news
                .iter()
                .map(|n| (n.day as i32, n.text.as_str()))
                .collect(),
        };
        let bytes = export_text(&entries, &|d| super::space_hud::date(res, d.max(0) as u32));
        let name = export_name(page, self.day);
        let Some(dir) = super::main_menu::profile_dir()
            .filter(|_| !cfg!(test))
            .map(|p| p.join("Save"))
        else {
            return;
        };
        let path = dir.join(name);
        if std::fs::create_dir_all(&dir).is_err() || std::fs::write(&path, bytes).is_err() {
            return;
        }
        let key = match page {
            Page::Journal => "FormInfo.ExtractRecordDone",
            Page::News => "FormInfo.ExtractNewsDone",
        };
        let t = build::lang(&res.cfg, key)
            .unwrap_or_else(|| key.to_string())
            .replace(
                "<FileName>",
                &format!("<color=255,240,100>{}</color>", path.display()),
            );
        let size = self.form.size;
        self.msg = MsgBox::open(res, size, &t, Icon::Info, false, true).map(|m| (m, Ask::Done));
    }

    /// Вопрос поверх окна открыт.
    pub fn asking(&self) -> bool {
        self.msg.is_some()
    }
}

/// Имя файла выгрузки: `Journal_<гггг>_<мм>_<дд>.txt` или `News_…`, дата — игровая (день 301 — 1 января 3300,
/// тот же календарь, что у даты нижней панели, `space_hud::date`).
fn export_name(page: Page, day: u32) -> String {
    let (y, m, d) = game_ymd(day);
    let what = match page {
        Page::Journal => "Journal",
        Page::News => "News",
    };
    format!("{what}_{y:04}_{m:02}_{d:02}.txt")
}

/// Год, месяц, число дня партии: день 301 — 1 января 3300, до него — назад, дальше — обычный календарь.
fn game_ymd(day: u32) -> (i64, u32, u32) {
    let leap = |y: i64| (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let mut d = i64::from(day) - 301;
    let mut y = 3300i64;
    while d < 0 {
        y -= 1;
        d += if leap(y) { 366 } else { 365 };
    }
    while d >= if leap(y) { 366 } else { 365 } {
        d -= if leap(y) { 366 } else { 365 };
        y += 1;
    }
    let days = [
        31,
        if leap(y) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut m = 0;
    while m < 11 && d >= days[m] {
        d -= days[m];
        m += 1;
    }
    (y, m as u32 + 1, d as u32 + 1)
}

/// Текст выгрузки: по каждой записи с первой — дата, текст без меток, пустая строка; строки через `CR LF`,
/// однобайтовая кодировка (cp1251).
fn export_text(entries: &[(i32, &str)], date: &dyn Fn(i32) -> String) -> Vec<u8> {
    use crate::forms::SplitNl;
    let mut out = Vec::new();
    let mut line = |s: &str| {
        for c in s.chars() {
            out.extend(super::new_game::cp1251_byte(c));
        }
        out.extend_from_slice(b"\r\n");
    };
    for (day, text) in entries {
        line(&date(*day));
        for l in super::infoship::plain(text).split_nl() {
            line(l);
        }
        line("");
    }
    out
}
