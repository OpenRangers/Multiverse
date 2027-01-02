use crate::forms::{Form, Kind, Rect};
use mv_proto::{SEARCH_TEXT_MAX, SearchEntry, SearchQuery};
use std::collections::{BTreeMap, BTreeSet};

/// Состояние режима поиска. Поля и кнопки не сбрасываются между заходами в инфоцентр (до выхода из игры).
#[derive(Default)]
pub struct Search {
    /// Текущая категория (0 — общий поиск), прежняя, есть ли выдача.
    pub cat: u8,
    prev: u8,
    has: bool,
    pub ribbon: bool,
    /// Тексты полей по именам узлов (`TextSearch`, `M01Speed`…).
    fields: BTreeMap<String, String>,
    /// Поле с фокусом и место каретки.
    focus: Option<String>,
    pos: usize,
    /// Нажатые залипающие кнопки фильтров; `None` — ещё не снято с формы (значения по умолчанию из данных).
    pressed: Option<BTreeSet<String>>,
    /// Последняя выдача: исход и записи.
    pub result: Option<(u8, Vec<SearchEntry>)>,
    waiting: bool,
    /// Число запросов без ответа в этом соединении. Сервер отвечает по порядку.
    unanswered: usize,
    /// Пары «квадратик, надпись» текущей страницы.
    check_labels: Vec<(usize, usize)>,
    help: bool,
    pub top: i32,
}

/// Поле фильтра (узел `Edit`) — первое поле категории для фокуса.
const FIRST: [&str; 16] = [
    "TextSearch",
    "M01Speed",
    "M02Capacity",
    "M03Range",
    "M04Power",
    "M05Power",
    "M06ObjSize",
    "M07Block",
    "M08Range",
    "M09Const",
    "M10Const",
    "M11Size",
    "M12DamageMin",
    "M13Range",
    "",
    "M15Const",
];

fn is_edit(f: &Form, id: usize) -> bool {
    matches!(&f.nodes[id].kind, Kind::Other(k) if k == "Edit")
        || f.nodes[id].p.contains_key("MvSearchEdit")
}

/// Узлы-потомки `root`.
fn under(f: &Form, root: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut st = vec![root];
    while let Some(id) = st.pop() {
        for &c in &f.nodes[id].children {
            out.push(c);
            st.push(c);
        }
    }
    out
}

fn page_name(cat: u8) -> String {
    if cat == 0 {
        "PanelSearch".into()
    } else {
        format!("PanelM{cat:02}")
    }
}

impl Search {
    /// Форма инфоцентра построена заново: поля `Edit` — надписями (своего поля у слоя форм нет), тексты полей и
    /// нажатые кнопки — из состояния; у формы, которую видим впервые, нажатые по данным квадратики `2MCheck` и место
    /// под орудие `M11S03`.
    pub fn prepare(&mut self, f: &mut Form) {
        let roots: Vec<usize> = (0..=15u8).filter_map(|c| f.find(&page_name(c))).collect();
        for r in roots {
            for id in under(f, r) {
                if matches!(&f.nodes[id].kind, Kind::Other(k) if k == "Edit") {
                    let n = &mut f.nodes[id];
                    n.kind = Kind::Label;
                    n.p.insert("MvSearchEdit".into(), "1".into());
                    n.p.entry("AlignX".into()).or_insert_with(|| "Left".into());
                    n.p.entry("TextColor".into())
                        .or_insert_with(|| "0,0,0".into());
                }
            }
        }
        let fix = |f: &Form, id: usize| f.is_fix(id);
        match &self.pressed {
            Some(set) => {
                for id in 0..f.nodes.len() {
                    if fix(f, id) && f.nodes[id].name.starts_with('M') {
                        let on = set.contains(&f.nodes[id].name);
                        f.nodes[id].btn.down = on;
                    }
                }
            }
            None => {
                for id in 0..f.nodes.len() {
                    let n = &f.nodes[id];
                    let check =
                        n.p.get("ImageNormal")
                            .is_some_and(|v| v.contains("2MCheck"));
                    if fix(f, id) && (check || n.name == "M11S03") {
                        f.nodes[id].btn.down = true;
                    }
                }
                self.sync(f);
            }
        }
        // При каждом открытии инфоцентра нажимается `M11S03`.
        if let Some(id) = f.find("M11S03") {
            f.nodes[id].btn.down = true;
        }
        for (k, v) in &self.fields {
            f.set_text(k, v);
        }
    }

    /// Снять с формы нажатые залипающие кнопки фильтров.
    pub fn sync(&mut self, f: &Form) {
        let set: BTreeSet<String> = (0..f.nodes.len())
            .filter(|&id| f.is_fix(id) && f.nodes[id].btn.down && f.nodes[id].name.starts_with('M'))
            .map(|id| f.nodes[id].name.clone())
            .collect();
        self.pressed = Some(set);
    }

    pub fn enter(&mut self) {
        self.cat = 0;
        self.prev = 0;
        self.has = false;
        self.ribbon = false;
        self.help = false;
        self.result = None;
        self.waiting = false;
        self.top = 0;
        self.focus = Some("TextSearch".into());
        self.pos = self
            .fields
            .get("TextSearch")
            .map_or(0, |t| t.chars().count());
    }

    fn set_cat(&mut self, c: u8) {
        if !self.ribbon || self.cat == 14 {
            if c != 0 && c != self.prev {
                self.has = false;
                self.waiting = false;
                self.result = None;
            }
            self.cat = c;
        }
        if self.cat != 0 {
            self.prev = self.cat;
        }
        self.ribbon = false;
        self.help = false;
        let first = FIRST.get(usize::from(self.cat)).copied().unwrap_or("");
        self.focus = (!first.is_empty()).then(|| first.to_string());
        self.pos = self
            .focus
            .as_ref()
            .and_then(|k| self.fields.get(k))
            .map_or(0, |t| t.chars().count());
        if self.cat == 14 {
            self.ribbon = true;
            self.help = true;
        }
    }

    /// Запрос по текущей категории.
    fn query(&mut self, f: &Form, limit: u32) -> SearchQuery {
        self.sync(f);
        let pre = format!("M{:02}", self.cat);
        SearchQuery {
            cat: self.cat,
            text: self.fields.get("TextSearch").cloned().unwrap_or_default(),
            fields: self
                .fields
                .iter()
                .filter(|(k, _)| k.starts_with(&pre))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            pressed: self
                .pressed
                .iter()
                .flatten()
                .filter(|k| k.starts_with(&pre))
                .cloned()
                .collect(),
            limit,
        }
    }

    fn search(&mut self, f: &Form, limit: u32) -> SearchQuery {
        let q = self.query(f, limit);
        self.prev = self.cat;
        self.has = true;
        self.ribbon = true;
        self.help = false;
        self.focus = None;
        self.top = 0;
        self.result = None;
        self.waiting = true;
        self.unanswered += 1;
        q
    }

    /// Щелчок по кнопке режима поиска. Итог: `None` — не кнопка поиска; `Some(None)` — обработано; `Some(Some(q))` —
    /// запрос серверу.
    pub fn click(&mut self, f: &mut Form, name: &str, limit: u32) -> Option<Option<SearchQuery>> {
        if let Some(c) = name
            .strip_prefix("ButMM_")
            .and_then(|n| n.parse::<u8>().ok())
        {
            self.set_cat(c);
            return Some(None);
        }
        match name {
            "ButPrev" => {
                self.set_cat(0);
                if self.ribbon {
                    self.ribbon = false;
                }
                Some(None)
            }
            "ButNext" => {
                if !self.ribbon && self.cat == 0 && self.prev != 0 && self.prev != 14 {
                    let p = self.prev;
                    self.set_cat(p);
                } else if self.has {
                    self.ribbon = true;
                    self.top = 0;
                }
                Some(None)
            }
            "OkSearch" => {
                self.cat = 0;
                Some(Some(self.search(f, limit)))
            }
            "ButClear" => {
                self.set_field(f, "TextSearch", "");
                Some(None)
            }
            "M12ButClear" => {
                self.set_field(f, "M12Name", "");
                Some(None)
            }
            // «Копировать» / «вставить»: буфер обмена Windows.
            "ButCopy" | "M12ButCopy" | "M15ButCopy" => {
                self.copy(field_of_button(name));
                Some(None)
            }
            "ButPaste" | "M12ButPaste" | "M15ButPaste" => {
                self.paste(f, field_of_button(name));
                Some(None)
            }
            n if n.len() == 9 && n.starts_with('M') && n.ends_with("Search") => {
                Some(Some(self.search(f, limit)))
            }
            n if n.len() == 8 && n.starts_with('M') && n.ends_with("Clear") => {
                let pre = &n[..3];
                self.fields.retain(|k, _| !k.starts_with(pre));
                for id in 0..f.nodes.len() {
                    if f.nodes[id].name.starts_with(pre) && is_edit(f, id) {
                        f.nodes[id].text = vec![String::new()];
                    }
                }
                self.pos = 0;
                Some(None)
            }
            _ => None,
        }
    }

    /// Поле `Ctrl+C` / `Ctrl+V` / `Ctrl+Backspace`: `M12Name` при категории 12, `M15Name` при 15, иначе
    /// `TextSearch`.
    pub fn clip_field(&self) -> &'static str {
        match self.cat {
            12 => "M12Name",
            15 => "M15Name",
            _ => "TextSearch",
        }
    }

    /// Текст поля в буфер обмена.
    pub fn copy(&self, name: &str) {
        let t = self.fields.get(name).cloned().unwrap_or_default();
        crate::clipboard::set_text(&t);
    }

    /// Вставка из буфера обмена; буфер занят другой программой — поле как было.
    pub fn paste(&mut self, f: &mut Form, name: &str) {
        if let Ok(t) = crate::clipboard::read() {
            self.paste_text(f, name, t);
        }
    }

    /// Текст буфера `t` в поле: заменяет весь, без предела набора в 30 знаков, каретка — в начало; тот же текст —
    /// ничего; текста в буфере нет — поле очищается. Больше [`SEARCH_TEXT_MAX`] байт не берётся: запрос с таким полем
    /// сервер отвергает и закрывает связь.
    fn paste_text(&mut self, f: &mut Form, name: &str, t: Option<String>) {
        let mut t = t.unwrap_or_default().replace("\r\n", "\n");
        while t.len() > SEARCH_TEXT_MAX {
            let end = (0..=SEARCH_TEXT_MAX).rfind(|&i| t.is_char_boundary(i));
            t.truncate(end.unwrap_or(0));
        }
        if self.fields.get(name).map_or("", String::as_str) == t {
            return;
        }
        self.set_field(f, name, &t);
        if self.focus.as_deref() == Some(name) {
            self.pos = 0;
        }
    }

    /// Поставить текст поля (и на форме), каретка — в конец; фокус у поля — каретка там же.
    pub fn set_field(&mut self, f: &mut Form, name: &str, t: &str) {
        self.fields.insert(name.into(), t.into());
        if self.focus.as_deref() == Some(name) {
            self.pos = t.chars().count();
        }
        f.set_text(name, t);
    }

    /// `Ctrl+…` в режиме поиска: `C` — копировать, `V` — вставить, `Backspace` — стереть поле. Не своя клавиша —
    /// `false`.
    pub fn ctrl_key(&mut self, f: &mut Form, k: &str) -> bool {
        let name = self.clip_field();
        self.ctrl_key_on(f, k, name)
    }

    /// [`Self::ctrl_key`] для поля `name`: в режиме новостей — всегда `TextSearch`.
    pub fn ctrl_key_on(&mut self, f: &mut Form, k: &str, name: &str) -> bool {
        match k {
            "c" | "с" => self.copy(name),
            "v" | "м" => self.paste(f, name),
            "Backspace" => self.set_field(f, name, ""),
            _ => return false,
        }
        true
    }

    /// Щелчок мышью по экрану поиска: по включённому полю — фокус ему, каретка в конец; мимо полей — фокус первому полю категории, только если фокуса нет.
    pub fn focus_at(&mut self, f: &Form, x: i32, y: i32) -> bool {
        if self.ribbon {
            return false;
        }
        let Some(root) = f.find(&page_name(self.cat)) else {
            return false;
        };
        for id in under(f, root) {
            if is_edit(f, id) && f.nodes[id].active && f.nodes[id].rect.has(x, y) {
                let name = f.nodes[id].name.clone();
                if self.focus.as_deref() == Some(name.as_str()) {
                    return false;
                }
                self.pos = self.fields.get(&name).map_or(0, |t| t.chars().count());
                self.focus = Some(name);
                return true;
            }
        }
        if self.focus.is_some() {
            return false;
        }
        let first = FIRST.get(usize::from(self.cat)).copied().unwrap_or("");
        if first.is_empty() {
            return false;
        }
        self.pos = self.fields.get(first).map_or(0, |t| t.chars().count());
        self.focus = Some(first.to_string());
        true
    }

    /// Клавиша в режиме поиска: `Enter` — поиск; знак и правка — в поле с фокусом. Итог как у [`Search::click`].
    /// `shift` — `Shift+Backspace` стирает весь текст.
    pub fn key(
        &mut self,
        f: &mut Form,
        k: &str,
        shift: bool,
        limit: u32,
    ) -> Option<Option<SearchQuery>> {
        if k == "Enter" {
            if self.cat == 14 {
                return Some(None);
            }
            return Some(Some(self.search(f, limit)));
        }
        let name = self.focus.clone()?;
        let text = self.fields.entry(name.clone()).or_default();
        let changed = if k.chars().count() == 1 {
            let c = k.chars().next().unwrap_or(' ');
            if c.is_control() {
                return None;
            }
            if !crate::forms::edit::insert(text, &mut self.pos, c, 30) {
                // Поле заполнено, но знак адресован ему, а не горячей клавише раздела.
                return Some(None);
            }
            true
        } else {
            crate::forms::edit::key(text, &mut self.pos, k, shift)
        };
        if !changed
            && !matches!(
                k,
                "ArrowLeft" | "ArrowRight" | "Home" | "End" | "Backspace" | "Delete"
            )
        {
            return None;
        }
        let t = text.clone();
        f.set_text(&name, &t);
        Some(None)
    }

    /// Мир заменён: ответ на запрос прежнего придёт, но выдачи из него не будет.
    pub fn forget(&mut self) {
        self.waiting = false;
        self.result = None;
        self.has = false;
        self.ribbon = false;
    }

    /// Из ответов в пути нужен последний, и лишь пока не сменили режим поиска.
    /// При возврате к фильтрам запись доступна через «Вперед», не открываем её сами.
    pub fn set_result(&mut self, outcome: u8, entries: Vec<SearchEntry>) -> bool {
        if self.unanswered == 0 {
            return false;
        }
        self.unanswered -= 1;
        if self.unanswered != 0 || !self.waiting {
            return false;
        }
        self.result = Some((outcome, entries));
        self.waiting = false;
        self.ribbon && !self.help
    }

    fn label_check(&self, f: &Form) -> Option<usize> {
        let (x, y) = f.mouse;
        self.check_labels.iter().find_map(|&(button, label)| {
            (f.shown(label)
                && f.shown(button)
                && !f.nodes[button].btn.disable
                && f.nodes[label].clip.has(x, y))
            .then_some(button)
        })
    }

    pub fn label_hover(&self, f: &mut Form) {
        let hit = self.label_check(f);
        for &(button, _) in &self.check_labels {
            f.nodes[button].btn.hover = Some(button) == hit || f.hover == Some(button);
        }
    }

    pub fn label_release(&mut self, f: &mut Form) -> bool {
        let Some(button) = self.label_check(f) else {
            return false;
        };
        f.swallow_up();
        f.nodes[button].btn.down = !f.nodes[button].btn.down;
        self.sync(f);
        true
    }

    /// Видимость страниц и кнопок, каретка поля с фокусом.
    pub fn show(&mut self, f: &mut Form) {
        for c in 0..=15u8 {
            let on = !self.ribbon && c == self.cat;
            f.set_active(&page_name(c), on);
        }
        f.set_active("PanelInfo", self.ribbon);
        self.check_labels.clear();
        if !self.ribbon
            && self.cat != 0
            && let Some(root) = f.find(&page_name(self.cat))
        {
            // Скрытые до этого страницы ещё не имели экранных координат.
            f.relayout();
            let ids = under(f, root);
            for &button in &ids {
                let n = &f.nodes[button];
                if f.is_fix(button)
                    && n.param("ImageNormal")
                        .is_some_and(|v| v.contains("2MCheck"))
                {
                    let r = n.rect;
                    if let Some(&label) = ids.iter().find(|&&id| {
                        let l = &f.nodes[id];
                        l.kind == Kind::Label
                            && !is_edit(f, id)
                            && f.shown(id)
                            && l.rect.has(r.x + r.w + 20, r.y + r.h / 2)
                    }) {
                        self.check_labels.push((button, label));
                    }
                }
            }
        }
        for b in ["ButPrev", "ButNext"] {
            f.set_active(b, true);
        }
        f.set_disabled("ButPrev", !self.ribbon && self.cat == 0);
        let next = if self.ribbon {
            false
        } else if self.cat == 0 {
            self.prev != 0 || self.has
        } else {
            self.has
        };
        f.set_disabled("ButNext", !next);
        for n in ["ImgMM_C1", "ImgMM_C2"] {
            f.set_active(n, false);
        }
        for id in 0..f.nodes.len() {
            if is_edit(f, id) {
                let caret =
                    (self.focus.as_deref() == Some(f.nodes[id].name.as_str())).then_some(self.pos);
                crate::forms::edit::mark(f, id, caret, false);
            }
        }
    }

    pub fn help_shown(&self) -> bool {
        self.help
    }
}

/// Картинки категорий под мышью: на `ButMM_01…07` — `ImgMM_C1`, на `ButMM_08…10` — `ImgMM_C2`, иначе обе
/// скрыты.
pub fn hover(f: &mut Form) {
    let cat = f.hover.and_then(|id| {
        f.nodes[id]
            .name
            .strip_prefix("ButMM_")
            .and_then(|n| n.parse::<u8>().ok())
    });
    f.set_active("ImgMM_C1", cat.is_some_and(|c| (1..=7).contains(&c)));
    f.set_active("ImgMM_C2", cat.is_some_and(|c| (8..=10).contains(&c)));
}

/// Перекраска меток текста блока: имена `255,240,100` — синие; у предметов зелёное — тёмно-зелёным.
fn block_colors(s: &str, item: bool) -> String {
    let s = s.replace("<color=255,240,100>", "<color=0,50,200>");
    if item {
        s.replace("<color=0,255,0>", "<color=0,130,0>")
            .replace("<color=255,167,84>", "<color=240,100,30>")
    } else {
        s
    }
}

/// Перекраска заголовка плашки: жёлтое — чёрным, зелёное — жёлтым.
fn title_colors(s: &str) -> String {
    s.replace("<color=255,240,100>", "<color=0,0,0>")
        .replace("<color=0,255,0>", "<color=255,255,0>")
}

/// Текст заметки «запомнить» записи выдачи: заголовок, перевод строки, текст блока —
/// с исходными метками; все переводы строк — `CR LF`.
pub fn note_text(e: &SearchEntry) -> String {
    format!("{}\n{}", e.title, e.text)
        .replace("\r\n", "\n")
        .replace('\n', "\r\n")
}

/// Картинка записи: ключ `GI` или нет.
pub type Pic<'a> = &'a dyn Fn(&SearchEntry) -> Option<String>;

/// Схема мест корпуса: подложка `2HP_Bg` и значки `InfoHull_*` — имя (у подложки пусто),
/// ключ картинки и место в панели 80×90.
pub type Scheme = Vec<(String, String, Rect)>;

/// Схема мест — из окна `InfoHull` формы магазина `ML.EquipmentShop`: панель, в которой лежит `InfoHull_W1`.
pub fn hull_scheme(cfg: &mv_data::cfg::Cfg) -> Scheme {
    let Some(f) = crate::forms::build::build(cfg, "EquipmentShop") else {
        return Vec::new();
    };
    let Some(panel) = f.find("InfoHull_W1").and_then(|w1| f.nodes[w1].parent) else {
        return Vec::new();
    };
    f.nodes[panel]
        .children
        .iter()
        .filter_map(|&c| {
            let n = &f.nodes[c];
            let key = n.param("Image")?.strip_prefix("GI,")?.to_string();
            Some((
                n.name.clone(),
                key,
                Rect::new(n.pos.0, n.pos.1, n.size.0, n.size.1),
            ))
        })
        .collect()
}

/// Значок схемы виден: места нет — зачёркнуто (значок включён); форсаж — наоборот. Подложка (имя
/// пустое) — всегда.
pub fn scheme_on(name: &str, s: &mv_proto::SlotsInfo) -> bool {
    let n = |v: u8, k: u8| v < k;
    match name {
        "" => true,
        "InfoHull_W1" => n(s.weapons, 1),
        "InfoHull_W2" => n(s.weapons, 2),
        "InfoHull_W3" => n(s.weapons, 3),
        "InfoHull_W4" => n(s.weapons, 4),
        "InfoHull_W5" => n(s.weapons, 5),
        "InfoHull_A1" => n(s.artifacts, 1),
        "InfoHull_A2" => n(s.artifacts, 2),
        "InfoHull_A3" => n(s.artifacts, 3),
        "InfoHull_A4" => n(s.artifacts, 4),
        "InfoHull_Engine" => s.engine == 0,
        "InfoHull_FuelTanks" => s.tank == 0,
        "InfoHull_Scaner" => s.scanner == 0,
        "InfoHull_Radar" => s.radar == 0,
        "InfoHull_RepairRobot" => s.droid == 0,
        "InfoHull_CargoHook" => s.hook == 0,
        "InfoHull_DefGenerator" => s.defense == 0,
        "InfoHull_Forsage" => s.forsage,
        _ => false,
    }
}

/// Поле кнопки «копировать» / «вставить»: `M12…` — `M12Name`, `M15…` — `M15Name`, прочие — `TextSearch`.
fn field_of_button(name: &str) -> &'static str {
    if name.starts_with("M12") {
        "M12Name"
    } else if name.starts_with("M15") {
        "M15Name"
    } else {
        "TextSearch"
    }
}

const BLOCK_FONT: &str = "Font.2Normal";

/// Ширина текста записи: от 74 до правого края, у корпуса — ещё минус 70.
fn entry_text_w(e: &SearchEntry, w: i32) -> i32 {
    if e.kind == mv_proto::SEARCH_HULL {
        (w - 74 - 70).max(40)
    } else {
        w - 74
    }
}

/// Высота блока записи при высоте текста `th`: корпус — 90 + 5, предмет — 64 + 21, прочие — `max(64, th) + 5`.
fn entry_block_h(e: &SearchEntry, th: i32) -> i32 {
    match e.kind {
        mv_proto::SEARCH_HULL => 95,
        mv_proto::SEARCH_ITEM => 64 + 21,
        _ => th.max(64) + 5,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn fill_results(
    f: &mut Form,
    s: &Search,
    lang: &dyn Fn(&str) -> String,
    extent: &dyn Fn(&str, i32) -> i32,
    extent_font: &dyn Fn(&str, i32, &str) -> i32,
    pic: Pic<'_>,
    frame: super::info::Frame<'_>,
    scheme: &dyn Fn() -> Scheme,
    limit: u32,
) -> (i32, i32) {
    use super::info::{FIELD, image, label, label_h, sep_h};
    let Some(panel) = f.find("PanelInfo") else {
        return (0, 0);
    };
    f.clear_added_of(panel);
    let (w, h) = f.nodes[panel].size;
    let sep = sep_h(FIELD);
    // Плашка записи `2CaptionL` — 409×30; шаг записи — её высота + « .» + блок.
    let cap = frame("Bm.FormInfo2.2CaptionL")
        .map_or((w - 20, 22), |(_, _, cw, ch)| (cw as i32, ch as i32));
    // Сначала — список кусков (надпись или запись) и их высоты, потом раскладка с прокруткой.
    enum Piece {
        Text(String, &'static str),
        Line,
        Entry(usize),
        /// Надпись своим шрифтом.
        Styled(String, &'static str, &'static str),
        /// Пустой отступ.
        Gap,
        /// Линия `2Line` по центру, вплотную.
        Rule,
        /// Плашка цены `2FindPrice` у правого края (отступ 40) и подпись левее неё.
        Price(String),
    }
    let mut pieces: Vec<(Piece, i32)> = Vec::new();
    let text_h = |t: &str| label_h(extent(t, w), FIELD);
    let entries: &[SearchEntry] = s.result.as_ref().map_or(&[], |(_, e)| e.as_slice());
    if s.help_shown() {
        // «Как искать?»: отступы, линии, шрифты по пунктам; метки `<clr>` — синим, `<br>` — перевод строки.
        let t = |k: &str| {
            lang(k)
                .replace("<br>", "\n")
                .replace("<Count>", &format!("<color=0,50,200>{limit}</color>"))
                .replace("<clr>", "<color=0,50,200>")
                .replace("<clrEnd>", "</color>")
        };
        let styled =
            |pieces: &mut Vec<(Piece, i32)>, k: &str, align: &'static str, font: &'static str| {
                let s = t(k);
                let hh = label_h(extent_font(&s, w, font), FIELD);
                pieces.push((Piece::Styled(s, align, font), hh));
            };
        let rule = |pieces: &mut Vec<(Piece, i32)>, before: i32, after: i32| {
            pieces.push((Piece::Gap, before));
            pieces.push((Piece::Rule, 4));
            pieces.push((Piece::Gap, after));
        };
        pieces.push((Piece::Gap, 2));
        styled(
            &mut pieces,
            "FormInfo.SearchInfo1",
            "Center",
            "Font.2NormalBold",
        );
        rule(&mut pieces, 10, 5);
        styled(
            &mut pieces,
            "FormInfo.SearchInfo6",
            "Center",
            "Font.2SmallBold",
        );
        rule(&mut pieces, 10, 10);
        let ph = frame("Bm.FormInfo2.2FindPrice").map_or(22, |(_, _, _, h)| h as i32);
        pieces.push((Piece::Price(t("FormInfo.SearchInfo2")), ph));
        pieces.push((Piece::Gap, 5));
        styled(&mut pieces, "FormInfo.SearchInfo3", "Left", "Font.2Small");
        rule(&mut pieces, 10, 5);
        styled(
            &mut pieces,
            "FormInfo.SearchInfo7",
            "Left",
            "Font.2SmallBold",
        );
        pieces.push((Piece::Gap, 5));
        styled(&mut pieces, "FormInfo.SearchInfo8", "Left", "Font.2Small");
        rule(&mut pieces, 10, 10);
        styled(
            &mut pieces,
            "FormInfo.SearchInfo4",
            "Center",
            "Font.2Normal",
        );
        pieces.push((Piece::Gap, sep));
    } else {
        match s.result.as_ref().map(|r| r.0) {
            None if s.waiting => {}
            Some(mv_proto::SEARCH_NO_MONEY) => {
                let t = lang("FormInfo.NotMoney").replace("<Money>", "<color=0,50,200>3</color>");
                let hh = text_h(&t);
                pieces.push((Piece::Text(t, "Center"), hh));
            }
            Some(mv_proto::SEARCH_NOTHING) | None => {
                let t = lang("FormInfo.NotFound");
                let hh = text_h(&t);
                // Отступ 15, текст, 10 и « .».
                pieces.push((Piece::Gap, 15));
                pieces.push((Piece::Text(t, "Center"), hh));
                pieces.push((Piece::Gap, 10 + sep));
            }
            Some(o) => {
                pieces.push((Piece::Gap, 10));
                if s.cat != 13 {
                    let t = lang("FormInfo.ObjectFoundStart")
                        .replace("<Count>", &format!("<color=0,50,200>{limit}</color>"));
                    let hh = text_h(&t);
                    pieces.push((Piece::Text(t, "Center"), hh + sep));
                }
                for (i, e) in entries.iter().enumerate() {
                    let item = matches!(e.kind, mv_proto::SEARCH_ITEM | mv_proto::SEARCH_HULL);
                    let th = label_h(
                        extent_font(&block_colors(&e.text, item), entry_text_w(e, w), BLOCK_FONT),
                        FIELD,
                    );
                    pieces.push((Piece::Entry(i), cap.1.max(22) + sep + entry_block_h(e, th)));
                }
                if o == mv_proto::SEARCH_FOUND {
                    pieces.push((Piece::Line, 10 + 4 + sep));
                    let t = lang("FormInfo.ObjectFoundEnd").replace(
                        "<Count>",
                        &format!("<color=0,50,200>{}</color>", entries.len()),
                    );
                    let hh = text_h(&t);
                    pieces.push((Piece::Text(t, "Center"), hh));
                    pieces.push((Piece::Gap, 10 + sep));
                }
            }
        }
    }
    // Верхний отступ у каждого вида страницы свой: выдача 10, «не найдено» 15, «Как искать?» 2,
    // «нет денег» — 0 и ничего после текста.
    let content = pieces.iter().map(|p| p.1).sum::<i32>();
    let top = s.top.clamp(0, (content - h).max(0));
    let mut yy = -top;
    for (p, ph) in &pieces {
        if yy > h || yy + ph < 0 {
            yy += ph;
            continue;
        }
        match p {
            Piece::Text(t, align) => {
                label(f, panel, Rect::new(0, yy, w, *ph), t, align, true);
            }
            Piece::Styled(t, align, font) => {
                let id = label(f, panel, Rect::new(0, yy, w, *ph), t, align, true);
                f.nodes[id].p.insert("Font".into(), (*font).into());
            }
            Piece::Gap => {}
            Piece::Rule => {
                let lw = frame("Bm.FormInfo2.2Line").map_or(w - 40, |(_, _, lw, _)| lw as i32);
                image(
                    f,
                    panel,
                    Rect::new((w - lw) / 2, yy, lw, 4),
                    "Bm.FormInfo2.2Line",
                    1.0,
                );
            }
            Piece::Price(t) => {
                let pw = frame("Bm.FormInfo2.2FindPrice").map_or(60, |(_, _, pw, _)| pw as i32);
                let px = w - 40 - pw;
                image(
                    f,
                    panel,
                    Rect::new(px, yy, pw, *ph),
                    "Bm.FormInfo2.2FindPrice",
                    1.0,
                );
                let id = label(
                    f,
                    panel,
                    Rect::new(0, yy, (px - 10).max(0), *ph),
                    t,
                    "Right",
                    false,
                );
                f.nodes[id].p.insert("Font".into(), "Font.2Normal".into());
                f.nodes[id].p.insert("AlignY".into(), "CenterEx".into());
            }
            Piece::Line => {
                let lw = frame("Bm.FormInfo2.2Line").map_or(w - 40, |(_, _, lw, _)| lw as i32);
                image(
                    f,
                    panel,
                    Rect::new((w - lw) / 2, yy + 10, lw, 4),
                    "Bm.FormInfo2.2Line",
                    1.0,
                );
            }
            Piece::Entry(i) => {
                let e = &entries[*i];
                let cx = (w - cap.0) / 2;
                image(
                    f,
                    panel,
                    Rect::new(cx, yy, cap.0, cap.1),
                    "Bm.FormInfo2.2CaptionL",
                    1.0,
                );
                let id = label(
                    f,
                    panel,
                    Rect::new(cx, yy, cap.0, cap.1),
                    &title_colors(&e.title),
                    "Center",
                    false,
                );
                f.nodes[id].p.insert("AlignY".into(), "CenterEx".into());
                f.nodes[id].p.insert("Font".into(), "Font.2Normal".into());
                // «Запомнить»: в 10 от правого края плашки, на её высоте; вид кнопки — по заметкам
                // игрока (`PlanetUi::note_buttons`).
                let mem = super::info::MEM;
                let id = image(
                    f,
                    panel,
                    Rect::new(cx + cap.0 - 10 - mem.0, yy, mem.0, mem.1),
                    "Bm.FormInfo2.2MemN",
                    0.5,
                );
                f.nodes[id].name = format!("MvSMem{i}");
                let by = yy + cap.1.max(22) + sep;
                let item = matches!(e.kind, mv_proto::SEARCH_ITEM | mv_proto::SEARCH_HULL);
                if e.kind == mv_proto::SEARCH_PLANET {
                    // Планета, нарисованная своей графикой, вписана в 64×64.
                    let id = f.add_child(
                        panel,
                        crate::forms::Kind::GraphBuf,
                        Rect::new(0, by, 64, 64),
                        0.5,
                    );
                    f.nodes[id]
                        .p
                        .insert("MvPlanetGraph".into(), e.graph.clone());
                    f.nodes[id].p.insert("MvFitAny".into(), "64".into());
                } else if let Some(k) = pic(e) {
                    // Вписана в 64×64 с сохранением сторон: звезда — холст 430×430, значок предмета — 75×75;
                    // у корпуса — в ящике 64×90.
                    let bh = if e.kind == mv_proto::SEARCH_HULL {
                        90
                    } else {
                        64
                    };
                    let id = image(f, panel, Rect::new(0, by, 64, bh), &k, 0.5);
                    f.nodes[id].p.insert("MvFitAny".into(), "64".into());
                    f.nodes[id].p.insert("KindY".into(), "Center".into());
                }
                // Корпус: схема мест 80×90 у правого края.
                if let Some(sl) = e.slots.as_ref().filter(|_| e.kind == mv_proto::SEARCH_HULL) {
                    let (sx, sy) = (w - 80, by);
                    for (name, key, r) in scheme() {
                        if scheme_on(&name, sl) {
                            image(
                                f,
                                panel,
                                Rect::new(sx + r.x, sy + r.y, r.w, r.h),
                                &key,
                                if name.is_empty() { 0.45 } else { 0.4 },
                            );
                        }
                    }
                }
                // Эмблема — у правого края, в 10 от него, вверху блока: ящик 40×40, картинка прижата вправо
                // и вверх в родном размере (как `PanelInfo_Race` окна «о планете»).
                // У корпуса на её месте — схема мест, эмблемы нет.
                if let Some(key) =
                    search_emblem_key(&e.emblem).filter(|_| e.kind != mv_proto::SEARCH_HULL)
                {
                    let id = image(f, panel, Rect::new(w - 10 - 40, by, 40, 40), &key, 0.5);
                    f.nodes[id].p.insert("KindX".into(), "Right".into());
                }
                // Текст: у предмета — в рамке 84 по центру; у корпуса — по центру 90; у планеты и звезды — по
                // центру высоты блока; у станции и корабля — сверху.
                let t = block_colors(&e.text, item);
                let tw = entry_text_w(e, w);
                let th = label_h(extent_font(&t, tw, BLOCK_FONT), FIELD);
                let (rh, center) = match e.kind {
                    mv_proto::SEARCH_ITEM => (84, true),
                    mv_proto::SEARCH_HULL => (90, true),
                    mv_proto::SEARCH_PLANET | mv_proto::SEARCH_STAR => (th.max(64) + 5, true),
                    _ => (th.max(64), false),
                };
                let id = label(f, panel, Rect::new(74, by, tw, rh), &t, "Left", true);
                f.nodes[id].p.insert("Font".into(), BLOCK_FONT.into());
                if center {
                    f.nodes[id].p.insert("AlignY".into(), "Center".into());
                }
            }
        }
        yy += ph;
    }
    if let Some(win) = f.nodes[panel].parent {
        let e = crate::forms::hd::info_grow(f.size.1);
        let bar = (458, 125, 475, 525 + e);
        super::textscroll::bar(f, win, bar, (h, content, top), frame, "Info");
    }
    f.relayout();
    (top, content)
}

/// Старые записи носят имя расы, а мод может указать полный ключ картинки.
fn search_emblem_key(value: &str) -> Option<String> {
    if let Some(key) = value.strip_prefix("resource:") {
        return (!key.is_empty()).then(|| key.to_string());
    }
    (!value.is_empty()).then(|| format!("Bm.Race.Emblem.2{value}"))
}
