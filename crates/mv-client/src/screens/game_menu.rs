//! Меню игры `ML.GameMenu`: окно поверх экрана игры — клавиша `Esc` или кнопка `PM_Logo`.
//!
//! «Продолжить» (`Esc`, крестик, щелчок вне окна) — назад на экран; «Выход» (`E`) — вопрос `FormGameMenu.QExit`, «да» —
//! партия кончается, клиент возвращается в главное меню. Мир под меню не
//! меняется: сутки идут только по «готов».
//!
//! «Сохранить» (`S`, `F2`) и «Загрузить» (`L`, `F3`) — окно `ML.SaveManager` поверх игры в своём режиме; партию
//! записывает сервер (протокол 32), загрузка — новый свой сервер на выбранном сохранении (клиент перезапускает партию).
//!
//! Фон меню игра снимает при открытии. После «Настроек» и «Достижений» (те же экраны, что из главного меню, поверх партии) —
//! назад в игру, а не в меню.
//!
//! «Справка» (`H`) — игра сворачивает окно и запускает файл справки установки `FormGameMenu.HelpFile`.

use super::msgbox::{Answer, Icon, MsgBox};
use crate::forms::{Event, Form, build, res::Res};
use crate::gfx::{Draw, Gfx};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    /// Закрыть меню, вернуться на экран.
    Resume,
    /// Выйти из партии в главное меню.
    Exit,
    /// Сохранить партию.
    Save,
    /// Загрузить партию.
    Load,
    /// Настройки `ML.CfgSettings` поверх партии.
    Settings,
    /// Достижения `ML.Achievements` поверх партии.
    Achievements,
    /// Справка: свернуть окно и открыть внешний файл справки.
    Help,
}

/// О чём окно поверх меню.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    /// «Хотите завершить игру?» — «да» выходит в главное меню.
    Exit,
}

/// Кнопка меню по клавише: `code` — `Escape`, `F2`, `F3` или буква в нижнем регистре
/// (русская раскладка — та же клавиша).
pub fn key_button(code: &str) -> Option<&'static str> {
    Some(match code {
        "Escape" => "Resume",
        "e" | "у" => "Exit",
        "s" | "ы" | "F2" => "Save",
        "l" | "д" | "F3" => "Load",
        "c" | "с" => "Settings",
        "h" | "р" => "Help",
        _ => return None,
    })
}

pub struct GameMenu {
    pub form: Form,
    msg: Option<(MsgBox, Ask)>,
}

impl GameMenu {
    /// Окно меню на экране `size`.
    pub fn open(res: &mut Res, size: (i32, i32)) -> Option<Self> {
        let mut form = build::build(&res.cfg, "GameMenu")?;
        form.layout(size.0, size.1, &|k| res.frame(k));
        form.set_active("BGBuf", false);
        Some(Self { form, msg: None })
    }

    pub fn draw(&mut self, res: &mut Res, gfx: &mut Gfx, now: u64) -> Vec<Draw> {
        let mut out = self.form.draw(res, gfx, now);
        if let Some((m, _)) = self.msg.as_mut() {
            out.extend(m.form.draw(res, gfx, now));
        }
        out
    }

    /// Ключи звуков кнопок окна и вопроса.
    pub fn take_sounds(&mut self) -> Vec<String> {
        let mut out = Vec::new();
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
            None => self.form.mouse_move(x, y),
        }
    }

    pub fn mouse_down(&mut self) {
        match self.msg.as_mut() {
            Some((m, _)) => m.mouse_down(),
            None => self.form.mouse_down(),
        }
    }

    /// Отпускание: кнопка под мышью — её действие; щелчок вне окна и кнопок — «Продолжить».
    pub fn mouse_up(&mut self, res: &mut Res) -> Option<Out> {
        if let Some((m, _)) = self.msg.as_mut() {
            let a = m.mouse_up()?;
            return self.answer(a);
        }
        let (x, y) = self.form.mouse;
        let on_button = self.form.hover.is_some();
        self.form.mouse_up();
        let mut clicks = Vec::new();
        self.form.events.retain(|e| match e {
            Event::Click(n) => {
                clicks.push(n.clone());
                false
            }
            Event::Sound(_) => true,
        });
        if clicks.is_empty() && !on_button && !self.window_has(res, x, y) {
            return Some(Out::Resume);
        }
        let mut out = None;
        for c in clicks {
            out = out.or(self.press(res, &c));
        }
        out
    }

    /// Клавиша: `code` — `Escape`, `Enter`, `F2`, `F3` или буква в нижнем регистре.
    pub fn key(&mut self, res: &mut Res, code: &str) -> Option<Out> {
        if let Some((m, _)) = &self.msg {
            let a = m.key(code)?;
            return self.answer(a);
        }
        let b = key_button(code)?;
        self.press(res, b)
    }

    /// Окно-вопрос или сообщение открыто.
    pub fn asking(&self) -> bool {
        self.msg.is_some()
    }

    fn press(&mut self, res: &mut Res, name: &str) -> Option<Out> {
        match name {
            "Resume" | "Close" => Some(Out::Resume),
            "Exit" => {
                let t = build::lang(&res.cfg, "FormGameMenu.QExit")
                    .unwrap_or_else(|| "Хотите завершить игру?".into());
                self.ask(res, &t, Ask::Exit);
                None
            }
            "Save" => Some(Out::Save),
            "Load" => Some(Out::Load),
            "Settings" => Some(Out::Settings),
            "Achievements" => Some(Out::Achievements),
            "Help" => Some(Out::Help),
            _ => None,
        }
    }

    fn ask(&mut self, res: &mut Res, text: &str, kind: Ask) {
        let two = kind == Ask::Exit;
        let icon = if two { Icon::Question } else { Icon::Info };
        if let Some(m) = MsgBox::open(res, self.form.size, text, icon, two, !two) {
            self.form.drop_hover();
            self.msg = Some((m, kind));
        }
    }

    /// Ответ окна: звуки его кнопок — окну меню; «да» на вопрос о выходе — выход.
    fn answer(&mut self, a: Answer) -> Option<Out> {
        let (m, kind) = self.msg.take()?;
        self.form.events.extend(
            m.form
                .events
                .into_iter()
                .filter(|e| matches!(e, Event::Sound(_))),
        );
        (kind == Ask::Exit && a == Answer::Yes).then_some(Out::Exit)
    }

    /// Точка над картинкой окна `ImageBG`.
    fn window_has(&self, res: &mut Res, x: i32, y: i32) -> bool {
        let Some(id) = self.form.find("ImageBG") else {
            return false;
        };
        let node = &self.form.nodes[id];
        if !node.clip.has(x, y) || !node.rect.has(x, y) {
            return false;
        }
        let Some(key) = node.param("Image").map(crate::forms::layout::key_of) else {
            return false;
        };
        if let Some(mask) = res.pic(key).and_then(|pic| pic.mask.as_ref()) {
            return mask.hit_in(node.rect, x, y);
        }
        // При первом щелчке загрузка текстуры в видеопамять может ещё идти.
        res.rgba(key).is_some_and(|im| {
            let px = i64::from(x - node.rect.x) * i64::from(im.w) / i64::from(node.rect.w);
            let py = i64::from(y - node.rect.y) * i64::from(im.h) / i64::from(node.rect.h);
            let index = (py as usize * im.w as usize + px as usize) * 4 + 3;
            im.px.get(index).is_some_and(|alpha| *alpha > 0)
        })
    }
}
