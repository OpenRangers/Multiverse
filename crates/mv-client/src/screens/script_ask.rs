//! Модальные окна скриптов на клиенте: сервер присылает вопрос
//! [`mv_proto::ScriptAsk`], окно ждёт ответа игрока, ответ уходит командой [`mv_proto::Cmd::ScriptAnswer`]; ход стоит,
//! пока ответа нет.
//!
//! - `MessageBox`, `MessageBoxYesNo` — окно-сообщение (`screens::msgbox`): значок и кнопки — по битам, текст влево —
//!   бит 64, сдвиг `dx`, `dy`;
//! - `NumberBox` — окно числа `ML.Number`: полоса, `Add` / `Sub` с удержанием, `Max`, колесо, клавиши,
//!   варианты вместо чисел;
//! - `CountBox` — окно количества `ML.Count` с пределом, «доступно», ценой
//!   и «всего»: полоса от нуля, `Max` без подтягивания к `мин`, удержание по 1;
//! - заголовок `NumberBox` и `CountBox` — картинка значка `ItemImage`;
//! - `TextBox` — окно по стилю окна-сообщения 300×100 (с округлением рамки), без значка и «лампы»: заголовок
//!   текстом в 25,50, поле в 25,75 (250×21, синяя рамка), «да» / «отмена»; предел знаков, проверка начертаний,
//!   `Ctrl+C` / `Ctrl+V` / `Ctrl+Backspace`, «да» — только при непустом тексте.

use super::msgbox::{Answer as MsgAnswer, BUTTON, CORNERS, Icon, MARGIN, MsgBox, round_frame};
use super::textscroll;
use crate::forms::{Event, Form, Kind, NodeId, Rect, build, res::Res};
use mv_proto::{ScriptAnswer, ScriptAsk};

/// Открытое окно скрипта.
pub struct ScriptWin {
    pub id: u64,
    win: Win,
}

enum Win {
    Msg { m: MsgBox, yes_no: bool },
    Num(Box<NumWin>),
    Text(TextWin),
    List(ListWin),
}

/// Окно числа или количества.
struct NumWin {
    form: Form,
    /// Окно количества `ML.Count` (`CountBox`); иначе окно числа `ML.Number`.
    count: bool,
    min: i64,
    max: i64,
    limit: i64,
    price: i64,
    avail: i64,
    total: i64,
    value: i64,
    variants: Vec<String>,
    drag: bool,
    hold: Option<Hold>,
    now: u64,
    /// Число можно набрать цифрами: `Some(начат ли набор)`; у окон игры такого нет.
    typed: Option<bool>,
}

/// Удержание `Add` / `Sub`: шаг `d`, время следующего повтора, счётчик роста шага.
#[derive(Clone, Copy)]
struct Hold {
    d: i64,
    next: u64,
    k: u32,
}

/// Окно ввода строки.
struct TextWin {
    form: Form,
    edit: NodeId,
    text: String,
    pos: usize,
    /// Предел числа знаков; `≤ 0` — набрать ничего нельзя.
    len: i32,
    /// Знаки, у которых есть начертание в шрифте поля.
    glyphs: std::collections::BTreeSet<char>,
}

/// Ширина дорожки полосы `w = 130 + 2`.
const BAR_W: i64 = 132;

impl NumWin {
    /// Значение кнопки `Max`: у окна числа — `min(предел, макс)`, у окна количества — ещё не больше «доступно».
    fn max_target(&self) -> i64 {
        let t = self.limit.min(self.max);
        if self.count { t.min(self.avail) } else { t }
    }

    fn set(&mut self, v: i64) {
        self.value = v.clamp(self.min, self.max.max(self.min));
        self.show();
    }

    /// У обоих окон `Max` может дать число ниже минимума.
    fn set_max(&mut self) {
        self.value = self.max_target();
        self.show();
    }

    fn step(&mut self, d: i64) {
        self.set(self.value + d);
    }

    /// Точка бегунка `p = round((v − мин) / (макс − мин) · (w − 1))`; при `макс ≤ мин` — `w − 1`. У окна количества
    /// полоса считает от нуля: `round(v / макс · 131)`.
    fn bar(&self) -> i64 {
        if self.count {
            if self.max <= 0 {
                return BAR_W - 1;
            }
            return (self.value as f64 / self.max as f64 * (BAR_W - 1) as f64)
                .round_ties_even()
                .clamp(0.0, (BAR_W - 1) as f64) as i64;
        }
        if self.max <= self.min {
            return BAR_W - 1;
        }
        ((self.value - self.min) as f64 / (self.max - self.min) as f64 * (BAR_W - 1) as f64)
            .round_ties_even() as i64
    }

    /// Протяжка: `x` от левого края `BarRange`; у окна количества — `round(макс · доля)`, затем в `[мин, макс]`.
    fn drag_to(&mut self, x: i32) {
        let k = (f64::from(x - 1) / (BAR_W - 1) as f64).clamp(0.0, 1.0);
        let v = if self.count {
            (k * self.max.max(0) as f64).round_ties_even() as i64
        } else {
            (k * (self.max - self.min).max(0) as f64).round_ties_even() as i64 + self.min
        };
        self.set(v);
    }

    fn ok_enabled(&self) -> bool {
        self.value <= self.limit
    }

    /// Подпись значения: число или вариант номер `v − мин`; варианта для числа нет — пусто.
    fn caption(&self) -> String {
        if self.variants.is_empty() {
            return self.value.to_string();
        }
        (usize::try_from(self.value - self.min).ok())
            .and_then(|i| self.variants.get(i).cloned())
            .unwrap_or_default()
    }

    /// Подписи, кнопки и бегунок по значению.
    fn show(&mut self) {
        let red = [255, 0, 0];
        let black = [0, 0, 0];
        let text = self.caption();
        let f = &mut self.form;
        if self.count {
            let sum = self.value.saturating_mul(self.price);
            let over = if self.value > self.avail { red } else { black };
            for n in ["Count", "Count2"] {
                f.set_text(n, &text);
                f.set_text_color(n, over);
            }
            f.set_text("Sum", &sum.to_string());
            f.set_text_color("Sum", if sum > self.total { red } else { black });
        } else {
            let over = if self.value > self.limit { red } else { black };
            for n in ["Count", "Count2"] {
                f.set_text(n, &text);
                f.set_text_color(n, over);
            }
        }
        let ok = self.value <= self.limit;
        let (min, max, target) = (self.min, self.max, self.max_target());
        let v = self.value;
        let p = self.bar() as i32;
        let f = &mut self.form;
        f.set_disabled("Ok", !ok);
        f.set_disabled("Add", v >= max);
        f.set_disabled("Sub", v <= min);
        f.set_disabled("Max", v == target);
        if let Some(bar) = f.find("Bar") {
            let y = f.nodes[bar].pos.1;
            f.move_to("Bar", p - 131, y);
        }
        if let Some(a) = f.find("BarArrow") {
            let y = f.nodes[a].pos.1;
            f.move_to("BarArrow", p + 3, y);
        }
    }

    /// Повтор удержания: через 300 мс, затем каждые 50 мс шаг `round(e^(0,1·k))`, не больше `(макс − мин) div
    /// 10` (пока упирается, `k` не растёт) и не меньше 1.
    fn tick(&mut self, now: u64) {
        self.now = now;
        let Some(mut h) = self.hold else {
            return;
        };
        let cap = if self.count {
            1
        } else {
            ((self.max - self.min) / 10).max(1)
        };
        while now >= h.next {
            let raw = (0.1 * f64::from(h.k)).exp().round() as i64;
            let s = raw.clamp(1, cap);
            if raw < cap {
                h.k += 1;
            }
            self.step(h.d * s);
            h.next += 50;
        }
        self.hold = Some(h);
    }

    fn mouse_down(&mut self) {
        let (x, y) = self.form.mouse;
        let bar = self
            .form
            .find("BarRange")
            .map(|id| self.form.nodes[id].rect);
        if let Some(r) = bar.filter(|r| r.has(x, y)) {
            self.drag = true;
            self.drag_to(x - r.x);
        } else if let Some(h) = self.form.hover {
            let n = &self.form.nodes[h];
            let d = match n.name.as_str() {
                "Add" => 1,
                "Sub" => -1,
                _ => 0,
            };
            if d != 0 && !n.btn.disable {
                self.step(d);
                self.hold = Some(Hold {
                    d,
                    next: self.now + 300,
                    k: 0,
                });
            }
        }
        self.form.mouse_down();
    }

    fn mouse_up(&mut self) -> Option<ScriptAnswer> {
        self.drag = false;
        self.hold = None;
        self.form.mouse_up();
        let mut out = None;
        let mut clicks = Vec::new();
        self.form.events.retain(|e| match e {
            Event::Click(n) => {
                clicks.push(n.clone());
                false
            }
            Event::Sound(_) => true,
        });
        for c in clicks {
            match c.as_str() {
                "Max" => self.set_max(),
                "Ok" if self.ok_enabled() => out = Some(ScriptAnswer::Number(self.value as i32)),
                "Close" | "Cancel" => out = Some(ScriptAnswer::Cancel),
                _ => {}
            }
        }
        out
    }

    /// Набор числа: первая цифра начинает его заново, больше предела не набрать.
    fn digit(&mut self, k: &str, text: &str) -> bool {
        let Some(begun) = self.typed else {
            return false;
        };
        let v = match text.chars().next().and_then(|c| c.to_digit(10)) {
            Some(d) if begun => self.value.saturating_mul(10).saturating_add(i64::from(d)),
            Some(d) => i64::from(d),
            None if k == "Backspace" => self.value / 10,
            None => return false,
        };
        self.typed = Some(true);
        self.set(v.min(self.limit));
        true
    }

    fn key(&mut self, k: &str) -> Option<ScriptAnswer> {
        match k {
            "ArrowLeft" => self.step(-1),
            "ArrowRight" => self.step(1),
            "Home" => self.set(self.min),
            "End" => self.set(self.max),
            "Enter" if self.ok_enabled() => return Some(ScriptAnswer::Number(self.value as i32)),
            "Escape" => return Some(ScriptAnswer::Cancel),
            _ => {}
        }
        None
    }
}

/// Значок окна-сообщения по битам кнопок: 32 ошибка, 8 предупреждение, 16 вопрос, иначе сведения.
fn icon(buttons: u32) -> Icon {
    if buttons & 32 != 0 {
        Icon::Error
    } else if buttons & 8 != 0 {
        Icon::Warning
    } else if buttons & 16 != 0 {
        Icon::Question
    } else {
        Icon::Info
    }
}

/// Сдвиг задаёт сценарий. Рамка и кнопки должны остаться на экране.
fn window_pos(size: (i32, i32), (w, h): (i32, i32), d: (i32, i32)) -> Rect {
    let axis = |screen: i32, side: i32, delta: i32| {
        let max = (i64::from(screen) - i64::from(side)).max(0);
        (i64::from(screen / 2) - i64::from(side / 2) + i64::from(delta)).clamp(0, max) as i32
    };
    Rect::new(axis(size.0, w, d.0), axis(size.1, h, d.1), w, h)
}

/// Сдвиг окна-сообщения на `dx`, `dy` (все дети корня: окно и «лампа»).
fn shift(f: &mut Form, dx: i32, dy: i32) {
    if (dx, dy) == (0, 0) {
        return;
    }
    let Some(win) = f.find("MessageBox") else {
        return;
    };
    let n = &f.nodes[win];
    let at = window_pos(f.size, n.size, (dx, dy));
    let (dx, dy) = (at.x - n.pos.0, at.y - n.pos.1);
    for id in 1..f.nodes.len() {
        if f.nodes[id].parent == Some(0) {
            f.nodes[id].pos.0 += dx;
            f.nodes[id].pos.1 += dy;
        }
    }
    f.relayout();
}

/// Окно-сообщение по битам вида: 1 — «ОК», 2 — «Отмена», 8, 16, 32 — значок.
pub(super) fn msg(
    res: &mut Res,
    size: (i32, i32),
    text: &str,
    buttons: u32,
    d: (i32, i32),
    yes_no: bool,
) -> Option<MsgBox> {
    let (two, ok) = if yes_no {
        (true, true)
    } else {
        let (y, n) = (buttons & 1 != 0, buttons & 2 != 0);
        (y && n, y || !n)
    };
    let mut m = MsgBox::open_text(res, size, text, icon(buttons), two, ok)?;
    if buttons & 64 != 0
        && let Some(t) = m.form.find("Text")
    {
        m.form.nodes[t].p.insert("AlignX".into(), "Left".into());
    }
    shift(&mut m.form, d.0, d.1);
    Some(m)
}

/// Окно числа (`ML.Number`) или количества (`ML.Count`).
#[allow(clippy::too_many_arguments)]
fn num(
    res: &mut Res,
    size: (i32, i32),
    count: bool,
    title: &str,
    text: &str,
    kind_pic: &str,
    (min, max, limit, start): (i32, i32, i32, i32),
    (price, avail, total): (i32, i32, i32),
    variants: Vec<String>,
) -> Option<NumWin> {
    let mut form = build::build(&res.cfg, if count { "Count" } else { "Number" })?;
    for name in ["Count", "Count2", "Sum"] {
        if let Some(id) = form.find(name) {
            form.nodes[id].pos.1 += 1;
        }
    }
    form.layout(size.0, size.1, &|k| res.frame(k));
    form.set_text("Caption", text);
    // Заголовок — картинка значка `GI,<заголовок>`; пустой — пустой значок с видимой рамкой.
    form.set_image("ItemImage", &format!("GI,{title}"));
    form.set_active("ItemImage", true);
    // Пара подписи числа: своя подложка (`Kind0` + `Count`) или по умолчанию (`Kind1` + `Count2`); у окна количества —
    // по цене (`count_show`).
    let first = if count {
        price > 0
    } else {
        if !kind_pic.is_empty() {
            form.set_image("Kind0", kind_pic);
        }
        !kind_pic.is_empty()
    };
    for (n, on) in [
        ("Kind0", first),
        ("Count", first),
        ("Sum", count && first),
        ("Kind1", !first),
        ("Count2", !first),
    ] {
        form.set_active(n, on);
    }
    let mut w = NumWin {
        form,
        count,
        min: i64::from(min),
        max: i64::from(max),
        limit: i64::from(limit),
        price: i64::from(price),
        avail: i64::from(avail),
        total: i64::from(total),
        value: i64::from(start),
        variants,
        drag: false,
        hold: None,
        now: 0,
        typed: None,
    };
    w.set(i64::from(start));
    Some(w)
}

/// Окно ввода строки: рамка `Style.Window.2MessageBox` 300×100 с округлением, центр — центр экрана плюс
/// `(dx, dy)`; заголовок текстом в 25,50 (500×21, `Font.2NormalBold`, чёрный, перекраска меток как у окна-сообщения),
/// поле в 25,75 (250×21, рамка синим, `Font.2Normal`, чёрный), «да» правым краем в `ш div 2 − 5`, «отмена» левым в
/// `ш div 2 + 5`, низ — на `в − п₄`.
fn text_win(
    res: &mut Res,
    size: (i32, i32),
    title: &str,
    text: &str,
    len: i32,
    d: (i32, i32),
) -> Option<TextWin> {
    let font = res.font("Font.2Normal")?;
    let glyphs = (0u32..0x500)
        .filter_map(char::from_u32)
        .filter(|&c| font.glyph(c).is_some())
        .collect();
    let (w, h) = (round_frame(300, CORNERS.0), round_frame(100, CORNERS.1));
    let mut f = Form::blank("TextBox", size);
    let at = window_pos(size, (w, h), d);
    let win = f.add_child(0, Kind::Window, at, 0.0);
    f.nodes[win].name = "MessageBox".into();
    let style = build::style(&res.cfg, "Style.Window.2MessageBox");
    f.nodes[win].p.extend(style);
    let label = f.add_child(win, Kind::Label, Rect::new(25, 50, 500, 21), 1.0);
    let n = &mut f.nodes[label];
    n.name = "Text".into();
    n.text = vec![super::msgbox::recolor(title)];
    for (k, v) in [
        ("Font", "Font.2NormalBold"),
        ("TextColor", "0,0,0"),
        ("AlignX", "Left"),
        ("AlignY", "Center"),
        ("WordWrap", "False"),
    ] {
        n.p.insert(k.into(), v.into());
    }
    let edit = f.add_child(win, Kind::Label, Rect::new(25, 75, 250, 21), 1.0);
    let n = &mut f.nodes[edit];
    n.name = "Edit".into();
    n.text = vec![text.to_string()];
    for (k, v) in [
        ("Font", "Font.2Normal"),
        ("TextColor", "0,0,0"),
        ("AlignX", "Left"),
        ("AlignY", "CenterEx"),
        ("WordWrap", "False"),
        ("MvBorder", "0,0,255"),
    ] {
        n.p.insert(k.into(), v.into());
    }
    let by = h - MARGIN.3 - BUTTON.1;
    let mid = w / 2;
    let rect = |x| Rect::new(x, by, BUTTON.0, BUTTON.1);
    super::msgbox::button(&mut f, win, "Ok", "Ok", rect(mid - 5 - BUTTON.0));
    super::msgbox::button(&mut f, win, "Cancel", "Cancel", rect(mid + 5));
    f.relayout();
    let mut t = TextWin {
        form: f,
        edit,
        text: text.to_string(),
        pos: text.chars().count(),
        len,
        glyphs,
    };
    t.show();
    Some(t)
}

impl TextWin {
    fn show(&mut self) {
        self.form.nodes[self.edit].text = vec![self.text.clone()];
        crate::forms::edit::mark(&mut self.form, self.edit, Some(self.pos), true);
    }

    /// «Да» доступна: текст без пробелов по краям не пуст и у шрифта есть начертания всех знаков.
    fn check(&mut self) {
        let ok =
            !self.text.trim().is_empty() && self.text.chars().all(|c| self.glyphs.contains(&c));
        self.form.set_disabled("Ok", !ok);
    }

    fn ok(&self) -> Option<ScriptAnswer> {
        let on = self
            .form
            .find("Ok")
            .is_some_and(|i| !self.form.nodes[i].btn.disable);
        on.then(|| ScriptAnswer::Text(self.text.clone()))
    }

    /// Клавиша: поле — стрелки, `Home`, `End`, `Backspace` (с `Shift` — очистить), `Delete`; окно — `Ctrl+C`
    /// (текст в буфер), `Ctrl+V` (текст := буфер целиком, без предела и проверки), `Ctrl+Backspace` (очистить), `Enter`
    /// — «да», `Esc` — «отмена» (у мира — исходный текст). Знак — в место каретки, если есть начертание и знаков меньше предела.
    fn key(&mut self, code: &str, text: &str, ctrl: bool, shift: bool) -> Option<ScriptAnswer> {
        match code {
            "Enter" => return self.ok(),
            "Escape" => return Some(ScriptAnswer::Cancel),
            "c" | "с" if ctrl => {
                crate::clipboard::set_text(&self.text);
                return None;
            }
            "v" | "м" if ctrl => {
                if let Some(t) = crate::clipboard::get_text() {
                    self.text = t;
                    self.pos = self.text.chars().count();
                    self.show();
                }
                return None;
            }
            "Backspace" if ctrl => {
                self.text.clear();
                self.pos = 0;
                self.show();
                self.check();
                return None;
            }
            _ => {}
        }
        if ctrl {
            return None;
        }
        if crate::forms::edit::key(&mut self.text, &mut self.pos, code, shift) {
            self.show();
            if matches!(code, "Backspace" | "Delete") {
                self.check();
            }
            return None;
        }
        let max = usize::try_from(self.len).unwrap_or(0);
        let mut changed = false;
        for c in text.chars().filter(|c| !c.is_control()) {
            if self.glyphs.contains(&c) {
                changed |= crate::forms::edit::insert(&mut self.text, &mut self.pos, c, max);
            }
        }
        if changed {
            self.show();
            self.check();
        }
        None
    }

    fn mouse_up(&mut self) -> Option<ScriptAnswer> {
        self.form.mouse_up();
        let mut out = None;
        let mut clicks = Vec::new();
        self.form.events.retain(|e| match e {
            Event::Click(n) => {
                clicks.push(n.clone());
                false
            }
            Event::Sound(_) => true,
        });
        for c in clicks {
            match c.as_str() {
                "Ok" => out = self.ok().or(out),
                "Cancel" => out = Some(ScriptAnswer::Cancel),
                _ => {}
            }
        }
        out
    }
}

/// Окно выбора `ListBox`: строит код, своего описания нет.
struct ListWin {
    form: Form,
    list: NodeId,
    sb: textscroll::Sb,
    caps: std::collections::BTreeMap<String, (i32, i32, u32, u32)>,
    /// Строки окна сверху вниз, с запасом на частично видные.
    rows: Vec<NodeId>,
    items: Vec<String>,
    /// Высота списка (страница полосы) и его сдвиг, точек.
    page: i32,
    top: i32,
    sel: Option<usize>,
    /// Прошлый щелчок по строке: строка и час (двойной щелчок — «да»).
    last: Option<(usize, u64)>,
    now: u64,
    pending: Option<ScriptAnswer>,
}

/// Высота строки списка и предел двойного щелчка, мс.
const ROW_H: i32 = 15;
const DOUBLE_MS: u64 = 500;

/// Окно `ListBox`: рамка `Style.Window.2MessageBox` 250×400 по центру экрана со сдвигом `d`; заголовок — жирный
/// чёрный по центру на 30 от верха; список строк по 15 пикселей синим (выбранная — 150,150,0) в тонкой чёрной рамке от
/// заголовка (+10) до кнопок (−15), с отступом 10; внизу «да» и «отмена» по 5 от центра.
fn list_win(res: &Res, size: (i32, i32), title: &str, items: &[String], d: (i32, i32)) -> ListWin {
    // Заданный размер — до раскладки углов и целых звеньев рамки.
    let (w, h) = (round_frame(250, CORNERS.0), round_frame(400, CORNERS.1));
    let mut f = Form::blank("ListBox", size);
    let at = window_pos(size, (w, h), d);
    let win = f.add_child(0, Kind::Window, at, 0.0);
    f.nodes[win].name = "ListBox".into();
    let style = build::style(&res.cfg, "Style.Window.2MessageBox");
    f.nodes[win].p.extend(style);
    let label = |f: &mut Form, parent: NodeId, r: Rect, font: &str, color: &str, align: &str| {
        let id = f.add_child(parent, Kind::Label, r, 1.0);
        for (k, v) in [
            ("Font", font),
            ("TextColor", color),
            ("AlignX", align),
            ("AlignY", "Center"),
            ("WordWrap", "False"),
        ] {
            f.nodes[id].p.insert(k.into(), v.into());
        }
        id
    };
    let t = label(
        &mut f,
        win,
        Rect::new(0, 31, w, 21),
        "Font.2NormalBold",
        "0,0,0",
        "Center",
    );
    f.nodes[t].name = "Title".into();
    f.nodes[t].text = vec![super::msgbox::recolor(title)];
    let by = h - MARGIN.3 - BUTTON.1;
    // Рамка толщиной 1 снаружи списка, справа промежуток и полоса 17.
    let (lx, ly) = (MARGIN.0 + 10 - 1, 30 + 21 + 10 - 1);
    let (lw, lh) = (w - MARGIN.2 - 10 - 17 - 2 - lx, by - 15 - ly + 1);
    let list = f.add_child(win, Kind::Panel, Rect::new(lx, ly, lw, lh), 1.0);
    f.nodes[list].name = "List".into();
    f.nodes[list].p.insert("MvBorder".into(), "0,0,0".into());
    // Строки обрезает внутренность рамки: сдвиг списка — в точках.
    let page = lh - 2;
    let inner = f.add_child(list, Kind::Panel, Rect::new(1, 1, lw - 2, page), 1.0);
    let rows = (0..=(page + ROW_H - 1) / ROW_H)
        .map(|k| {
            label(
                &mut f,
                inner,
                Rect::new(0, k * ROW_H, lw - 4, ROW_H),
                "Font.2Normal",
                "0,0,200",
                "Left",
            )
        })
        .collect();
    let mid = w / 2;
    let rect = |x| Rect::new(x, by, BUTTON.0, BUTTON.1);
    super::msgbox::button(&mut f, win, "Ok", "Ok", rect(mid - 5 - BUTTON.0));
    super::msgbox::button(&mut f, win, "Cancel", "Cancel", rect(mid + 5));
    f.relayout();
    let style = build::style(&res.cfg, "Style.ScrollBar.2PQS2");
    let mut l = ListWin {
        form: f,
        list,
        sb: textscroll::Sb::default(),
        caps: ["TopN", "BottomN"]
            .iter()
            .filter_map(|k| {
                let image = style.get(&format!("Image{k}"))?.strip_prefix("GI,")?;
                res.frame(image).map(|r| (k.to_string(), r))
            })
            .collect(),
        rows,
        items: items.to_vec(),
        page,
        top: 0,
        sel: None,
        last: None,
        now: 0,
        pending: None,
    };
    l.show();
    textscroll::set_images(&mut l.form, "List", &style);
    l
}

impl ListWin {
    /// Полоса списка: высота списка, высота всех строк, сдвиг; способ счёта — как у
    /// панелей.
    fn range(&self) -> textscroll::ScrollRange {
        textscroll::ScrollRange::panel(self.page, self.items.len() as i32 * ROW_H, self.top)
    }

    /// Сдвиг `top` с зажимом: низ последней строки не выше низа списка.
    fn scroll_to(&mut self, top: i32) {
        let max = (self.items.len() as i32 * ROW_H - self.page).max(0);
        self.top = top.clamp(0, max);
        self.show();
    }

    fn tick(&mut self, now: u64) {
        self.now = now;
        let dims = self.range();
        if let Some(top) = self
            .sb
            .tick(&self.form, "List", now, dims, (ROW_H, self.page))
        {
            self.scroll_to(top);
        }
        textscroll::look(&mut self.form, "List", &self.sb);
    }

    fn show(&mut self) {
        let n = &self.form.nodes[self.list];
        let win = n.parent.unwrap();
        let x = n.pos.0 + n.size.0 + 2;
        let r = (x, n.pos.1 + 1, x + 17, n.pos.1 + n.size.1 - 1);
        let dims = self.range();
        textscroll::bar_styled(
            &mut self.form,
            win,
            r,
            dims,
            &|k| self.caps.get(k.strip_prefix("Bm.SB.2PQS2_")?).copied(),
            "List",
            "2PQS2",
        );
        for (k, &id) in self.rows.iter().enumerate() {
            let i = (self.top / ROW_H) as usize + k;
            let n = &mut self.form.nodes[id];
            n.pos.1 = k as i32 * ROW_H - self.top % ROW_H;
            n.text = self
                .items
                .get(i)
                .map(|s| vec![s.clone()])
                .unwrap_or_default();
            let c = if self.sel == Some(i) {
                "150,150,0"
            } else {
                "0,0,200"
            };
            n.p.insert("TextColor".into(), c.into());
            n.p.insert(
                "Help".into(),
                self.items.get(i).cloned().unwrap_or_default(),
            );
        }
        self.form.relayout();
    }

    /// Щелчок по строке — выбор; второй по той же строке быстро — «да».
    fn mouse_down(&mut self) {
        self.form.mouse_down();
        let (x, y) = self.form.mouse;
        if let Some(step) = (self.sb).down(&self.form, "List", self.top, (ROW_H, self.page)) {
            self.last = None;
            self.scroll_to(self.top + step);
            return;
        }
        let r = self.form.nodes[self.list].rect;
        if !r.has(x, y) || y <= r.y || y > r.y + self.page {
            return;
        }
        let i = ((y - r.y - 1 + self.top) / ROW_H) as usize;
        if i >= self.items.len() {
            return;
        }
        if self
            .last
            .is_some_and(|(j, t)| j == i && self.now.saturating_sub(t) < DOUBLE_MS)
        {
            self.pending = Some(ScriptAnswer::Number(i as i32));
        }
        self.sel = Some(i);
        self.last = Some((i, self.now));
        self.show();
    }

    fn mouse_up(&mut self) -> Option<ScriptAnswer> {
        self.form.mouse_up();
        self.sb.up();
        let mut out = self.pending.take();
        let mut clicks = Vec::new();
        self.form.events.retain(|e| match e {
            Event::Click(n) => {
                clicks.push(n.clone());
                false
            }
            Event::Sound(_) => true,
        });
        for c in clicks {
            match c.as_str() {
                "Ok" => out = self.sel.map(|i| ScriptAnswer::Number(i as i32)).or(out),
                "Cancel" => out = Some(ScriptAnswer::Cancel),
                _ => {}
            }
        }
        out
    }

    /// Колесо — на строку (15 пикселей).
    fn wheel(&mut self, lines: i32) {
        self.scroll_to(self.top - lines.signum() * ROW_H);
    }
}

impl ScriptWin {
    /// Окно вопроса `ask` по центру экрана `size`.
    pub fn open(res: &mut Res, size: (i32, i32), id: u64, ask: &ScriptAsk) -> Option<Self> {
        let win = match ask {
            // Функции экранов окна не открывают — отвечает `PlanetUi::script_ui_query`.
            // Своё окно мода — экран формы (`PlanetUi::own_ask`), не окно скрипта.
            ScriptAsk::Ui { .. } | ScriptAsk::Form { .. } => return None,
            ScriptAsk::List {
                title,
                items,
                dx,
                dy,
            } => {
                let list = list_win(res, size, title, items, (*dx, *dy));
                let win = list.form.find("ListBox")?;
                let (w, h) = list.form.nodes[win].size;
                if size.0 < w || size.1 < h {
                    return None;
                }
                Win::List(list)
            }
            ScriptAsk::Message {
                text,
                buttons,
                dx,
                dy,
            } => Win::Msg {
                m: msg(res, size, text, *buttons, (*dx, *dy), false)?,
                yes_no: false,
            },
            ScriptAsk::YesNo {
                text,
                buttons,
                dx,
                dy,
            } => Win::Msg {
                m: msg(res, size, text, *buttons, (*dx, *dy), true)?,
                yes_no: true,
            },
            ScriptAsk::Number {
                title,
                text,
                min,
                max,
                limit,
                title2,
                start,
                variants,
            } => Win::Num(Box::new(num(
                res,
                size,
                false,
                title,
                text,
                title2,
                (*min, *max, *limit, *start),
                (0, *max, i32::MAX),
                variants.clone(),
            )?)),
            ScriptAsk::Count {
                title,
                text,
                min,
                max,
                price,
                limit,
                avail,
                total,
                start,
            } => Win::Num(Box::new(num(
                res,
                size,
                true,
                title,
                text,
                "",
                (*min, *max, *limit, *start),
                (*price, *avail, *total),
                Vec::new(),
            )?)),
            ScriptAsk::Text {
                title,
                text,
                len,
                dx,
                dy,
            } => Win::Text(text_win(res, size, title, text, *len, (*dx, *dy))?),
        };
        Some(Self { id, win })
    }

    /// Число в этом окне можно набирать.
    pub fn typing(&mut self) {
        if let Win::Num(n) = &mut self.win {
            n.typed = Some(false);
        }
    }

    pub fn form_mut(&mut self) -> &mut Form {
        match &mut self.win {
            Win::Msg { m, .. } => &mut m.form,
            Win::Num(n) => &mut n.form,
            Win::Text(t) => &mut t.form,
            Win::List(l) => &mut l.form,
        }
    }

    pub fn form(&self) -> &Form {
        match &self.win {
            Win::Msg { m, .. } => &m.form,
            Win::Num(n) => &n.form,
            Win::Text(t) => &t.form,
            Win::List(l) => &l.form,
        }
    }

    /// Такт рисования: повтор удержания кнопок окна числа.
    pub fn tick(&mut self, now: u64) {
        match &mut self.win {
            Win::Num(n) => n.tick(now),
            Win::List(l) => l.tick(now),
            _ => {}
        }
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) {
        match &mut self.win {
            Win::Msg { m, .. } => m.mouse_move(x, y),
            Win::Num(n) => {
                n.form.mouse_move(x, y);
                if n.drag
                    && let Some(id) = n.form.find("BarRange")
                {
                    let r = n.form.nodes[id].rect;
                    n.drag_to(x - r.x);
                }
            }
            Win::Text(t) => t.form.mouse_move(x, y),
            Win::List(l) => l.form.mouse_move(x, y),
        }
    }

    pub fn mouse_down(&mut self) {
        match &mut self.win {
            Win::Msg { m, .. } => m.mouse_down(),
            Win::Num(n) => n.mouse_down(),
            Win::Text(t) => t.form.mouse_down(),
            Win::List(l) => l.mouse_down(),
        }
    }

    pub fn mouse_up(&mut self) -> Option<ScriptAnswer> {
        match &mut self.win {
            Win::Msg { m, yes_no } => m.mouse_up().map(|a| answer(a, *yes_no)),
            Win::Num(n) => n.mouse_up(),
            Win::Text(t) => t.mouse_up(),
            Win::List(l) => l.mouse_up(),
        }
    }

    /// Колесо окна числа: к себе — +1, от себя — −1.
    pub fn wheel(&mut self, lines: i32) {
        if let Win::Num(n) = &mut self.win
            && !n.drag
        {
            n.step(-i64::from(lines.signum()));
        }
        if let Win::Msg { m, .. } = &mut self.win {
            m.wheel(lines);
        }
        if let Win::List(l) = &mut self.win {
            l.wheel(lines);
        }
    }

    /// Клавиша окна; `ctrl`, `shift` — зажатые модификаторы.
    pub fn key(&mut self, code: &str, text: &str, ctrl: bool, shift: bool) -> Option<ScriptAnswer> {
        match &mut self.win {
            Win::Msg { m, yes_no } => m.key(code).map(|a| answer(a, *yes_no)),
            Win::Num(n) => {
                if n.digit(code, text) {
                    return None;
                }
                n.key(code)
            }
            Win::Text(t) => t.key(code, text, ctrl, shift),
            Win::List(_) => None,
        }
    }
}

/// Ответ окна-сообщения: у `MessageBox` итога нет — любая кнопка закрывает.
fn answer(a: MsgAnswer, yes_no: bool) -> ScriptAnswer {
    match (a, yes_no) {
        (MsgAnswer::Yes, _) | (_, false) => ScriptAnswer::Ok,
        (MsgAnswer::No, true) => ScriptAnswer::Cancel,
    }
}
