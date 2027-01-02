//! Окно-сообщение игры: модальное окно с рамкой из девяти частей, значком, «лампой», чёрным
//! текстом и кнопками «да» / «отмена». Блока в `ML` у него нет — его строит код по стилю `Style.Window.2MessageBox`
//! и картинкам `Bm.FormMessageBox.*`. Им пользуются вопрос о покупке, «Не хватает … cr», «Отлично!».

use crate::forms::SplitNl;
use crate::forms::{Event, Form, Kind, NodeId, Rect, build, res::Res};

/// Значок окна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Question,
    Error,
    /// Предупреждение — для экранов, которым понадобится (красная «лампа», как у ошибки).
    #[allow(dead_code)]
    Warning,
    Info,
}

/// Ответ игрока.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
}

/// Целевое отношение ширины окна к высоте.
const RATIO: f64 = 1.617_801_1;
/// Углы рамки по ширине и высоте, шаг сторон.
pub(crate) const CORNERS: (i32, i32) = (140 + 137, 93 + 87);
const SIDE: i32 = 6;
/// Поля `WorkSubRect`: слева, сверху, справа, снизу.
pub(crate) const MARGIN: (i32, i32, i32, i32) = (11, 42, 15, 31);
/// Значок 33×33 и промежуток до текста.
const ICON: i32 = 33;
const GAP: i32 = 10;
/// Кнопки 48×21.
pub(crate) const BUTTON: (i32, i32) = (48, 21);

fn text_h(lines: i32, line_h: i32) -> i32 {
    lines * line_h + 4
}

/// Размер до целого числа повторов сторон рамки.
pub(crate) fn round_frame(v: i32, corners: i32) -> i32 {
    corners + ((v - corners).max(0) + SIDE - 1) / SIDE * SIDE
}

/// Перекраска цветовых меток текста: значения `255,240,100` — синим `0,50,200`, зелёное — жёлтым.
pub(crate) fn recolor(s: &str) -> String {
    s.replace("<color=255,240,100>", "<color=0,50,200>")
        .replace("<color=0,255,0>", "<color=255,255,0>")
}

/// Подбор размера окна под текст: ширина-кандидат растёт на 10, пока окно
/// уже цели на 0,1, высота — пока шире; не больше 100 попыток. `lines(w)` — число строк текста при ширине `w`.
/// Итог — окно `(ширина, высота)` и ширина текста.
fn fit(lines: &dyn Fn(i32) -> i32, line_h: i32, available: i32) -> ((i32, i32), i32) {
    let (mut cw, mut ch) = CORNERS;
    let mut out = (CORNERS, 0);
    for _ in 0..100 {
        let tw = cw - MARGIN.0 - MARGIN.2 - ICON - GAP;
        let th = text_h(lines(tw), line_h);
        let w = round_frame(tw + MARGIN.0 + MARGIN.2 + ICON + GAP, CORNERS.0);
        let h = round_frame((th + MARGIN.1 + MARGIN.3 + 35).max(ch), CORNERS.1);
        out = ((w, h), tw);
        let r = f64::from(w) / f64::from(h);
        if r < RATIO - 0.1 {
            if round_frame(cw + 10, CORNERS.0) > available {
                break;
            }
            cw += 10;
        } else if r > RATIO + 0.1 {
            ch += 10;
        } else {
            break;
        }
    }
    out
}

/// Текст ошибки для окна-сообщения: первая буква прописная; символов, которых нет в шрифте окна, нет: кавычки — прямые, многоточие — тремя точками, длинное
/// тире — дефисом. Хвост статуса связи ` — переподключение…` / ` — хост не отвечает` (его дописывает клиент) — своей
/// строкой. `hint` — строка ниже пустой.
pub fn error_text(text: &str, hint: Option<&str>) -> String {
    let cap = |s: &str| {
        let s = s.trim();
        let mut c = s.chars();
        match c.next() {
            Some(f) => f.to_uppercase().chain(c).collect::<String>(),
            None => String::new(),
        }
    };
    let mut out = match text.rsplit_once(" — ") {
        Some((why, st))
            if st.starts_with("переподключение") || st.starts_with("хост не отвечает") =>
        {
            format!("{}\n{}", cap(why), cap(st))
        }
        _ => cap(text),
    };
    if let Some(h) = hint {
        out.push_str("\n\n");
        out.push_str(h);
    }
    out.replace('…', "...")
        .replace('—', "-")
        .replace(['«', '»'], "\"")
}

/// Открытое окно-сообщение.
pub struct MsgBox {
    pub(crate) prison_refusal: bool,
    /// Шаг «продать всё» принадлежит только этому вопросу, даже если экран принудительно закроют.
    pub(super) sell: Option<Box<super::planet_ui::SellRun>>,
    pub form: Form,
    /// Ссылки в тексте ([`MsgBox::links`]): строки надписи «с … до» и адрес; нажатая.
    links: Vec<(i32, i32, &'static str)>,
    line_h: i32,
    pressed: Option<&'static str>,
    /// Рамка и лампа — едут вместе.
    frame: [NodeId; 2],
    /// Для повторного переноса и восстановления ссылок при сужении экрана.
    source: (String, Icon, bool, bool),
}

/// Картинка-ребёнок по ключу CacheData.
fn image(f: &mut Form, parent: NodeId, key: &str, r: Rect, depth: f64) -> NodeId {
    let id = f.add_child(parent, Kind::Image, r, depth);
    f.nodes[id].p.insert("Image".into(), format!("GI,{key}"));
    id
}

/// Кнопка окна: картинки `2<имя>N` / `A` / `D`, звуки кнопок.
pub(crate) fn button(f: &mut Form, parent: NodeId, name: &str, kind: &str, r: Rect) {
    let id = f.add_child(parent, Kind::Button, r, 1.0);
    let n = &mut f.nodes[id];
    n.name = name.into();
    for (k, s) in [
        ("ImageNormal", "N"),
        ("ImageNormalA", "A"),
        ("ImageDown", "D"),
        ("ImageDownA", "D"),
    ] {
        n.p.insert(k.into(), format!("GI,Bm.FormMessageBox.2{kind}{s}"));
    }
    for (k, s) in [
        ("SoundEnter", "Sound.ButtonEnter"),
        ("SoundLeave", "Sound.ButtonLeave"),
        ("SoundClick", "Sound.ButtonClick"),
    ] {
        n.p.insert(k.into(), s.into());
    }
}

impl MsgBox {
    /// [`MsgBox::open_text`] со своим текстом или строкой `Lang.dat`: пустая строка между абзацами в нём — отбивка
    /// ([`crate::forms::gaps`]), метки переноса раскрыты ([`crate::forms::breaks`]).
    pub fn open(
        res: &mut Res,
        size: (i32, i32),
        text: &str,
        icon: Icon,
        two: bool,
        ok: bool,
    ) -> Option<Self> {
        let text = crate::forms::breaks(&crate::forms::gaps(text));
        Self::open_text(res, size, &text, icon, two, ok)
    }

    /// Окно по центру экрана `size` с текстом `text`; `two` — «да» и «отмена», иначе одна
    /// кнопка: «да» (`ok`) или «отмена».
    pub fn open_text(
        res: &mut Res,
        size: (i32, i32),
        text: &str,
        icon: Icon,
        two: bool,
        ok: bool,
    ) -> Option<Self> {
        let font = res.font("Font.2Normal")?;
        let text = recolor(text);
        let lines = |tw: i32| -> i32 { crate::forms::label::rows(&font, &text, tw) };
        let lh = font.line_height();
        let ((w, h), tw) = fit(&lines, lh, size.0);
        let th = text_h(lines(tw), lh);
        let mut f = Form::blank("MessageBox", size);
        let y = if h > size.1 { 0 } else { size.1 / 2 - h / 2 };
        let at = Rect::new(size.0 / 2 - w / 2, y, w, h);
        let win = f.add_child(0, Kind::Window, at, 0.0);
        f.nodes[win].name = "MessageBox".into();
        let style = build::style(&res.cfg, "Style.Window.2MessageBox");
        f.nodes[win].p.extend(style);
        let area_h = h - MARGIN.1 - MARGIN.3 - 35;
        let ty = MARGIN.1 + ((area_h - th).max(0) as f64 * 0.4).round_ties_even() as i32;
        let key = match icon {
            Icon::Question => "2Question",
            Icon::Error => "2Error",
            Icon::Warning => "2Warning",
            Icon::Info => "2Info",
        };
        let icon_id = image(
            &mut f,
            win,
            &format!("Bm.FormMessageBox.{key}"),
            // На трёх строках (вопрос о платном поиске) начало совпадает
            // с верхом текста. Короткую надпись центрируют по значку.
            Rect::new(MARGIN.0, ty + (th - ICON).min(0) / 2, ICON, ICON),
            1.0,
        );
        f.nodes[icon_id].name = "Icon".into();
        let lamp = if matches!(icon, Icon::Error | Icon::Warning) {
            "2LightRed"
        } else {
            "2LightBlue"
        };
        // «Лампа» 161×38 по центру верхнего края — верхом по краю окна (по снимку: светлая нижняя часть картинки ложится
        // на поле окна); поверх рамки, поэтому ребёнок корня, а не окна.
        let lamp_at = Rect::new(at.x + (w - 161) / 2, at.y, 161, 38);
        let lamp_id = image(
            &mut f,
            0,
            &format!("Bm.FormMessageBox.{lamp}"),
            lamp_at,
            -1.0,
        );
        let label = f.add_child(
            win,
            Kind::Label,
            Rect::new(MARGIN.0 + ICON + GAP, ty, tw, th),
            1.0,
        );
        let n = &mut f.nodes[label];
        n.name = "Text".into();
        n.text = text.split_nl().map(str::to_string).collect();
        for (k, v) in [
            ("Font", "Font.2Normal"),
            ("TextColor", "0,0,0"),
            ("WordWrap", "True"),
            ("AlignX", "Center"),
            ("AlignY", "Top"),
        ] {
            n.p.insert(k.into(), v.into());
        }
        // Кнопки по нижнему полю: две — «да» правым краем в `середина − 5`, «отмена» левым в `середина + 5`; одна — по
        // центру.
        let by = h - MARGIN.3 - BUTTON.1;
        let mid = w / 2;
        let rect = |x| Rect::new(x, by, BUTTON.0, BUTTON.1);
        if two {
            button(&mut f, win, "Ok", "Ok", rect(mid - 5 - BUTTON.0));
            button(&mut f, win, "Cancel", "Cancel", rect(mid + 5));
        } else if ok {
            button(&mut f, win, "Ok", "Ok", rect(mid - BUTTON.0 / 2));
        } else {
            button(&mut f, win, "Cancel", "Cancel", rect(mid - BUTTON.0 / 2));
        }
        f.relayout();
        Some(Self {
            form: f,
            prison_refusal: false,
            sell: None,
            links: vec![],
            line_h: lh,
            pressed: None,
            frame: [win, lamp_id],
            source: (text, icon, two, ok),
        })
    }

    /// Экран стал другого размера: окно — снова по его центру, с той же поправкой, что при открытии.
    pub fn fit_screen(&mut self, res: &mut Res, size: (i32, i32)) {
        if self.form.nodes[self.frame[0]].size.0 > size.0 {
            let (text, icon, two, ok) = &self.source;
            if let Some(mut resized) = Self::open_text(res, size, text, *icon, *two, *ok) {
                let urls: Vec<_> = self.links.iter().map(|&(_, _, url)| url).collect();
                if let Some(id) = self.form.find("Text")
                    && let Some(align) = self.form.nodes[id].param("AlignX")
                    && let Some(target) = resized.form.find("Text")
                {
                    resized.form.nodes[target]
                        .p
                        .insert("AlignX".into(), align.to_owned());
                }
                resized.links(res, &urls);
                resized.sell = self.sell.take();
                resized.prison_refusal = self.prison_refusal;
                *self = resized;
                return;
            }
        }
        let f = &mut self.form;
        let ((w, h), old) = (f.nodes[self.frame[0]].size, f.nodes[self.frame[0]].pos);
        let y = if h > size.1 { 0 } else { size.1 / 2 - h / 2 };
        let (dx, dy) = (size.0 / 2 - w / 2 - old.0, y - old.1);
        for id in self.frame {
            let p = &mut f.nodes[id].pos;
            *p = (p.0 + dx, p.1 + dy);
        }
        f.size = size;
        f.nodes[0].size = size;
        f.relayout();
    }

    fn shift_content(mut self, lines: i32, dy: i32) -> Option<Self> {
        let f = &mut self.form;
        let text = f.find("Text")?;
        if f.nodes[text].size.1 == text_h(lines, self.line_h) {
            for id in [text, f.find("Icon")?] {
                f.nodes[id].pos.1 += dy;
            }
            f.relayout();
        }
        Some(self)
    }

    /// В двухстрочном подтверждении магазина значок и текст на точку
    /// выше, чем у вопроса скрипта тех же размеров. Рамка и кнопки общие.
    pub fn shop_question(res: &mut Res, size: (i32, i32), text: &str) -> Option<Self> {
        Self::open(res, size, text, Icon::Question, true, false)?.shift_content(2, -1)
    }

    /// MONEY на t348p в 1280×720: у пяти строк верх текста и значка в 44 точках от верха рамки.
    pub fn cheat_notice(res: &mut Res, size: (i32, i32), text: &str) -> Option<Self> {
        Self::open_text(res, size, text, Icon::Info, false, false)?.shift_content(5, 1)
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) {
        self.form.mouse_move(x, y);
    }

    pub fn mouse_down(&mut self) {
        self.form.mouse_down();
        self.pressed = self.link_at();
    }

    /// Строки текста, целиком равные одному из адресов `urls`, — ссылки: свой цвет, щелчок открывает браузер. Адреса —
    /// только свои, из кода: ссылка из описания мода сама не откроется.
    pub fn links(&mut self, res: &mut Res, urls: &[&'static str]) {
        let (Some(font), Some(id)) = (res.font("Font.2Normal"), self.form.find("Text")) else {
            return;
        };
        let n = &mut self.form.nodes[id];
        let mut row = 0;
        for t in &mut n.text {
            let end = row + crate::forms::label::rows(&font, t, n.size.0);
            if let Some(u) = urls.iter().find(|u| **u == t.trim()) {
                self.links.push((row, end, u));
                *t = format!("<color=0,50,200>{u}</color>");
            }
            row = end;
        }
    }

    /// Колесо: окно выше экрана едет вверх и вниз до своих краёв.
    pub fn wheel(&mut self, lines: i32) {
        let f = &mut self.form;
        let (y, h) = (f.nodes[self.frame[0]].pos.1, f.nodes[self.frame[0]].size.1);
        let to = (y + lines * 3 * self.line_h).clamp((f.size.1 - h).min(0), y.max(0));
        if h > f.size.1 && to != y {
            for id in self.frame {
                f.nodes[id].pos.1 += to - y;
            }
            f.relayout();
        }
    }

    fn link_at(&self) -> Option<&'static str> {
        let r = self.form.nodes[self.form.find("Text")?].rect;
        let (x, y) = self.form.mouse;
        if !r.has(x, y) {
            return None;
        }
        let row = (y - r.y) / self.line_h.max(1);
        let hit = self.links.iter().find(|l| (l.0..l.1).contains(&row));
        hit.map(|l| l.2)
    }

    /// Отпускание: «да» или «отмена» (засчитывается, только если нажатие было на этой же кнопке — слой форм).
    pub fn mouse_up(&mut self) -> Option<Answer> {
        self.form.mouse_up();
        if let Some(u) = self.pressed.take()
            && self.link_at() == Some(u)
        {
            crate::mod_util::open_web(u);
        }
        let mut out = None;
        self.form.events.retain(|e| match e {
            Event::Click(n) => {
                out = match n.as_str() {
                    "Ok" => Some(Answer::Yes),
                    "Cancel" => Some(Answer::No),
                    _ => out,
                };
                false
            }
            Event::Sound(_) => true,
        });
        out
    }

    /// Клавиша: `Enter` или `Y` — «да»; `Esc` или `N` — «отмена»; `Enter` при одной кнопке «отмена» — «отмена».
    pub fn key(&self, k: &str) -> Option<Answer> {
        let has_ok = self.form.find("Ok").is_some();
        match k {
            "Enter" if has_ok => Some(Answer::Yes),
            "Enter" => Some(Answer::No),
            "y" | "н" if has_ok => Some(Answer::Yes),
            "Escape" | "n" | "т" => Some(Answer::No),
            _ => None,
        }
    }
}
