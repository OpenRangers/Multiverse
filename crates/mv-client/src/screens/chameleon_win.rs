//! Окно маскировки «хамелеон»: клавиша `K` или правая кнопка по корпусу на
//! экране корабля игрока. Блока в `ML` нет — окно строит код: рамка окна-сообщения `Style.Window.2MessageBox`
//! 280×200 (с округлением рамки) по центру экрана, заголовок «Камуфляж - <облик>», четыре строки выбора
//! («Отключить камуфляж» и три серии) с переключателями `Bm.FormOptions2.2Switch<N|A|D|H>`, «да» и «отмена».
//!
//! Строка «Отключить» доступна при включённой маскировке, серия — при зарядах > 0. Выбор при открытии: включена —
//! «Отключить», иначе первая серия с зарядами. Щелчок по картинке или надписи доступной строки — выбор
//! (`Sound.ButtonClick`); `↑` / `↓` — к соседней доступной строке по кругу; `Enter` / `Y` — «да», `Esc` / `N` — «отмена».

use crate::forms::{Event, Form, Kind, NodeId, Rect, build, res::Res};

/// Серии маскировки 0…2 и их цвета.
const SERIES: [&str; 3] = ["Blazer", "Keller", "Terron"];
const COLORS: [&str; 3] = ["255,0,0", "0,128,255", "45,105,45"];
/// Размер окна до округления рамки, углы рамки, шаг сторон и поля `WorkSubRect` — как у окна-сообщения.
const SIZE: (i32, i32) = (280, 200);
const CORNERS: (i32, i32) = (140 + 137, 93 + 87);
const SIDE: i32 = 6;
const MARGIN_BOTTOM: i32 = 31;
const BUTTON: (i32, i32) = (48, 21);
const ROW_X: i32 = 20;
const ROW_STEP: i32 = 20;
const LABEL_W: i32 = 300;

/// Данные маскировки игрока: включена ли, серия, облик (вид доминатора 1…7), заряды серий.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub on: bool,
    pub series: u8,
    pub kind: u8,
    pub charges: [i32; 3],
}

impl Info {
    /// Окно открывается: есть заряд хотя бы одной серии или маскировка включена.
    pub fn can_open(&self) -> bool {
        self.on || self.charges.iter().any(|&c| c > 0)
    }
}

/// Итог окна: `Some(None)` — «Отключить», `Some(Some(с))` — серия `с`; `None` — «отмена».
pub type Pick = Option<Option<u8>>;

pub struct ChameleonWin {
    pub form: Form,
    /// Доступные строки 0…3 и выбранная.
    enabled: [bool; 4],
    sel: Option<usize>,
    /// Строки: переключатель и надпись (номера узлов), прямоугольник щелчка в координатах экрана.
    rows: [(NodeId, NodeId, Rect); 4],
    under: Option<usize>,
}

fn round_frame(v: i32, corners: i32) -> i32 {
    corners + ((v - corners).max(0) + SIDE - 1) / SIDE * SIDE
}

impl ChameleonWin {
    pub fn open(res: &mut Res, size: (i32, i32), info: &Info) -> Option<Self> {
        let font = res.font("Font.2Normal")?;
        let cfg = res.cfg.clone();
        let lang = |k: &str| build::lang(&cfg, k);
        let (w, h) = (
            round_frame(SIZE.0, CORNERS.0),
            round_frame(SIZE.1, CORNERS.1),
        );
        let mut f = Form::blank("Chameleon", size);
        let at = Rect::new((size.0 - w) / 2, (size.1 - h) / 2, w, h);
        let win = f.add_child(0, Kind::Window, at, 0.0);
        f.nodes[win].name = "Chameleon".into();
        f.nodes[win]
            .p
            .extend(build::style(&res.cfg, "Style.Window.2MessageBox"));
        // Заголовок: «Камуфляж - <облик>», облик цветом 0,50,200 (имена видов у трёх серий одинаковы — берётся Blazer).
        let form_name =
            lang(&format!("ShipType.Dominator.Blazer.{}", info.kind)).unwrap_or_default();
        let title = format!(
            "{} - <color=0,50,200>{form_name}</color>",
            lang("ShipInfo.AddInfo.Chameleon.Name").unwrap_or_default()
        );
        let th = font.line_height() * mv_media::aft::wrap(&font, &title, w - 4).len().max(1) as i32;
        let t = f.add_child(win, Kind::Label, Rect::new(0, MARGIN_BOTTOM, w, th), 1.0);
        label(&mut f, t, "Caption", &title, "Center");
        // Строки выбора.
        let mut texts = vec![lang("ShipInfo.AddInfo.Chameleon.Disable").unwrap_or_default()];
        let series_key = lang("ShipInfo.AddInfo.Chameleon.Series").unwrap_or_default();
        let count_key = lang("ShipInfo.AddInfo.Chameleon.Count").unwrap_or_default();
        let enabled = [
            info.on,
            info.charges[0] > 0,
            info.charges[1] > 0,
            info.charges[2] > 0,
        ];
        for (i, s) in SERIES.iter().enumerate() {
            let name = lang(&format!("ShipType.Dominator.{s}.0")).unwrap_or_default();
            let name = if enabled[i + 1] {
                format!("<color={}>{name}</color>", COLORS[i])
            } else {
                name
            };
            let count = count_key.replace("<Count>", &info.charges[i].to_string());
            texts.push(format!("{series_key} {name} ({count})"));
        }
        let (sw, sh) = res
            .frame("Bm.FormOptions2.2SwitchN")
            .map_or((16, 16), |(_, _, w, h)| (w as i32, h as i32));
        let lh = font.line_height();
        let mut rows = [(0, 0, Rect::new(0, 0, 0, 0)); 4];
        for (i, text) in texts.iter().enumerate() {
            let y = th + 40 + ROW_STEP * i as i32;
            // Верх переключателя и надписи — ровно `y`.
            let sw_id = f.add_child(win, Kind::Image, Rect::new(ROW_X, y, sw, sh), 1.0);
            let lb = f.add_child(win, Kind::Label, Rect::new(ROW_X + sw, y, LABEL_W, lh), 1.0);
            label(&mut f, lb, &format!("Row{i}"), text, "Left");
            rows[i] = (
                sw_id,
                lb,
                Rect::new(at.x + ROW_X, at.y + y, sw + LABEL_W, sh.max(lh)),
            );
        }
        // Кнопки: «да» правым краем в `середина − 5`, «отмена» левым в `середина + 5`; низ — на `200 − п₄`.
        let by = SIZE.1 - MARGIN_BOTTOM - BUTTON.1;
        let mid = w / 2;
        button(
            &mut f,
            win,
            "Ok",
            Rect::new(mid - 5 - BUTTON.0, by, BUTTON.0, BUTTON.1),
        );
        button(
            &mut f,
            win,
            "Cancel",
            Rect::new(mid + 5, by, BUTTON.0, BUTTON.1),
        );
        let sel = if info.on {
            Some(0)
        } else {
            (1..4).find(|&i| enabled[i])
        };
        f.relayout();
        let mut out = Self {
            form: f,
            enabled,
            sel,
            rows,
            under: None,
        };
        out.show();
        Some(out)
    }

    /// Переключатели и цвет надписей по состоянию строк; «да» недоступна без выбора.
    fn show(&mut self) {
        for i in 0..4 {
            let (sw, lb, _) = self.rows[i];
            let s = if !self.enabled[i] {
                "H"
            } else if self.sel == Some(i) {
                "D"
            } else if self.under == Some(i) {
                "A"
            } else {
                "N"
            };
            self.form.nodes[sw]
                .p
                .insert("Image".into(), format!("GI,Bm.FormOptions2.2Switch{s}"));
            let color = if self.enabled[i] {
                "0,0,0"
            } else {
                "127,127,127"
            };
            self.form.nodes[lb]
                .p
                .insert("TextColor".into(), color.into());
        }
        if let Some(ok) = self.form.find("Ok") {
            self.form.nodes[ok].btn.disable = self.sel.is_none();
        }
    }

    fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        (0..4).find(|&i| self.enabled[i] && self.rows[i].2.has(x, y))
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) {
        self.form.mouse_move(x, y);
        let u = self.row_at(x, y);
        if u != self.under {
            self.under = u;
            self.show();
        }
    }

    pub fn mouse_down(&mut self) {
        let (x, y) = self.form.mouse;
        if let Some(i) = self.row_at(x, y) {
            self.sel = Some(i);
            self.form
                .events
                .push(Event::Sound("Sound.ButtonClick".into()));
            self.show();
        }
        self.form.mouse_down();
    }

    /// Отпускание: «да» — выбор, «отмена» — `Some(None)` не бывает: итог `Some(pick)` — окно закрыть.
    pub fn mouse_up(&mut self) -> Option<Pick> {
        self.form.mouse_up();
        let pick = self.pick();
        let mut out = None;
        self.form.events.retain(|e| match e {
            Event::Click(n) => {
                match n.as_str() {
                    "Ok" => out = Some(pick),
                    "Cancel" => out = Some(None),
                    _ => {}
                }
                false
            }
            Event::Sound(_) => true,
        });
        out
    }

    fn pick(&self) -> Pick {
        match self.sel? {
            0 => Some(None),
            i => Some(Some((i - 1) as u8)),
        }
    }

    /// Клавиши: `↑` / `↓` — соседняя доступная строка по кругу со звуком щелчка; `Enter` / `Y` — «да»; `Esc` / `N` — «отмена».
    /// Итог `Some(..)` — окно закрыть.
    pub fn key(&mut self, k: &str) -> Option<Pick> {
        match k {
            "ArrowUp" | "ArrowDown" => {
                let d = if k == "ArrowUp" { 3 } else { 1 };
                let start = self.sel.unwrap_or(0);
                let next = (1..=4)
                    .map(|j| (start + d * j) % 4)
                    .find(|&i| self.enabled[i]);
                if next.is_some() {
                    self.sel = next;
                    self.show();
                    let click = Event::Sound("Sound.ButtonClick".into());
                    self.form.events.push(click);
                }
                None
            }
            "Enter" | "y" | "н" if self.sel.is_some() => Some(self.pick()),
            "Escape" | "n" | "т" => Some(None),
            _ => None,
        }
    }
}

fn label(f: &mut Form, id: NodeId, name: &str, text: &str, align: &str) {
    let n = &mut f.nodes[id];
    n.name = name.into();
    n.text = vec![text.to_string()];
    for (k, v) in [
        ("Font", "Font.2Normal"),
        ("TextColor", "0,0,0"),
        ("AlignX", align),
        ("AlignY", "Top"),
    ] {
        n.p.insert(k.into(), v.into());
    }
}

/// Кнопка окна-сообщения: `Bm.FormMessageBox.2<имя>N` / `A` / `D`, звуки кнопок.
fn button(f: &mut Form, parent: NodeId, name: &str, r: Rect) {
    let id = f.add_child(parent, Kind::Button, r, 1.0);
    let n = &mut f.nodes[id];
    n.name = name.into();
    for (k, s) in [
        ("ImageNormal", "N"),
        ("ImageNormalA", "A"),
        ("ImageDown", "D"),
        ("ImageDownA", "D"),
        ("ImageDisable", "D"),
    ] {
        n.p.insert(k.into(), format!("GI,Bm.FormMessageBox.2{name}{s}"));
    }
    for (k, s) in [
        ("SoundEnter", "Sound.ButtonEnter"),
        ("SoundLeave", "Sound.ButtonLeave"),
        ("SoundClick", "Sound.ButtonClick"),
    ] {
        n.p.insert(k.into(), s.into());
    }
}
