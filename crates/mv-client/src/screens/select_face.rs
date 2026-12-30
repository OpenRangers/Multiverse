//! Выбор лица `ML.SelectFace`: смена подданства на пиратской базе — модальное окно поверх
//! разговора станции (выход разговора `face`, протокол 67). Раса — кнопки-переключатели, портрет — стрелки по кругу
//! (число портретов — как в «Новой игре», [`super::new_game::face_counts`]), имя — до 13 знаков без `< > { }`, договор
//! `Pact` с именем цветом, `Ok` выключена при негодном имени. `Ok` — вопрос «ОК / Отмена» (цена ≤ денег) или
//! предупреждение «нет денег»; `Cancel`, `Esc` — отказ. Итог — [`Out`], окно вопроса показывает экран планеты.
//!
//! В `BGBuf` хранится снимок разговора при открытии; анимация портрета — по ключу `CaptainA`
//! (при выключенной настройке `AnimCaptain` — первый кадр).

use super::new_game::{RACES, face_counts};
use crate::forms::{Form, Kind, build, res::Res};

/// Длина имени.
pub const NAME_MAX: usize = 13;
const NAME_COLOR: &str = "247,148,29";
const MONEY_COLOR: &str = "255,240,100";
const PRE: &str = "FormRuins.PB.ChangeNationality.";

/// Имя годно: после обрезки пробелов по краям непустое (запрещённые знаки при вводе не попадают).
pub fn name_ok(name: &str) -> bool {
    !name.trim().is_empty()
}

/// Что сделать экрану планеты.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// `Cancel`, `Esc` — закрыть без подтверждения.
    Cancel,
    /// Цена ≤ денег: вопрос «ОК / Отмена» с текстом; «ОК» — выбор серверу и закрыть.
    Ask {
        text: String,
        pick: mv_proto::NationPick,
    },
    /// Цена > денег: предупреждение «ОК», экран остаётся.
    NoMoney(String),
}

/// Экран выбора лица поверх формы `ML.SelectFace`.
pub struct SelectFace {
    pub race: usize,
    pub face: usize,
    faces: [usize; 5],
    pub name: String,
    caret: usize,
    font: Option<mv_media::aft::Font>,
    prices: [i64; 5],
    money: i64,
}

impl SelectFace {
    /// Открытие: нажата текущая раса, в поле — текущее имя, текущий портрет; цены по расам и деньги — с сервера.
    pub fn open(
        form: &mut Form,
        res: &Res,
        race: usize,
        face: usize,
        name: &str,
        prices: &[i64],
        money: i64,
    ) -> Self {
        let faces = face_counts(res);
        let race = race.min(4);
        let mut p = [0i64; 5];
        for (d, s) in p.iter_mut().zip(prices) {
            *d = *s;
        }
        let name: String = name
            .chars()
            .filter(|c| !"<>{}".contains(*c))
            .take(NAME_MAX)
            .collect();
        let font_key = form
            .find("PlayerName")
            .and_then(|id| form.nodes[id].p.get("Font"))
            .map_or("Font.2Normal", String::as_str);
        let font = res
            .bytes(font_key)
            .and_then(|(_, bytes)| mv_media::aft::Font::parse(&bytes).ok());
        let s = Self {
            race,
            face: face.min(faces[race].saturating_sub(1)),
            faces,
            caret: name.chars().count(),
            name,
            font,
            prices: p,
            money,
        };
        // Слой форм рисует поле имени и его каретку.
        if let Some(id) = form.find("PlayerName") {
            let n = &mut form.nodes[id];
            n.kind = Kind::Label;
            for (k, v) in [
                ("AlignX", "Center"),
                ("AlignY", "CenterEx"),
                ("WordWrap", "False"),
            ] {
                n.p.insert(k.into(), v.into());
            }
        }
        s.fill(form, res);
        s
    }

    fn valid_name(&self) -> bool {
        name_ok(&self.name)
            && self
                .font
                .as_ref()
                .is_some_and(|font| self.name.trim().chars().all(|c| font.glyph(c).is_some()))
    }

    /// При открытом окне напарник мог пополнить или потратить общую казну.
    pub fn set_money(&mut self, money: i64) {
        self.money = money;
    }

    /// Цена выбранной расы.
    pub fn price(&self) -> i64 {
        self.prices[self.race]
    }

    /// Всё на форме — по состоянию: раса, портрет (у расы без портретов скрыт), имя, договор, `Ok`.
    pub fn fill(&self, form: &mut Form, res: &Res) {
        let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
        let race = RACES[self.race];
        for (r, name) in RACES.iter().enumerate() {
            if let Some(id) = form.find(&format!("Race{name}")) {
                form.nodes[id].btn.down = r == self.race;
            }
        }
        let has_face = self.faces[self.race] > 0;
        form.set_active("CaptainI", has_face);
        form.set_active("CaptainA", has_face);
        if has_face {
            form.set_image("CaptainI", &format!("Bm.Captain.2{race}{}i", self.face));
            super::pilot::captain_anim(
                form,
                "CaptainA",
                &format!("Bm.Captain.2{race}{}i", self.face),
            );
        }
        form.set_text("PlayerName", &self.name);
        if let Some(id) = form.find("PlayerName") {
            crate::forms::edit::mark(form, id, Some(self.caret), false);
        }
        let pact = lang(&format!("{PRE}PactText")).replace(
            "<CurName>",
            &format!("<color={NAME_COLOR}>{}</color>", self.name.trim()),
        );
        form.set_text("Pact", &pact);
        form.set_disabled("Ok", !self.valid_name());
        form.relayout();
    }

    /// Нажатие кнопки `name`.
    pub fn press(&mut self, form: &mut Form, res: &Res, name: &str) -> Option<Out> {
        match name {
            "Ok" => return self.ok(res),
            "Cancel" => return Some(Out::Cancel),
            "FaceLeft" | "FaceRight" => {
                let n = self.faces[self.race].max(1);
                self.face = if name == "FaceLeft" {
                    (self.face + n - 1) % n
                } else {
                    (self.face + 1) % n
                };
            }
            n => {
                // Щелчок по расе: нажата только она, портрет 0, имя прежнее.
                if let Some(r) = n
                    .strip_prefix("Race")
                    .and_then(|r| RACES.iter().position(|x| *x == r))
                {
                    self.race = r;
                    self.face = 0;
                    self.caret = self.name.chars().count();
                }
            }
        }
        self.fill(form, res);
        None
    }

    /// `Ok`: цена выбранной расы ≤ денег — вопрос `Confirm`, иначе — предупреждение `NoMoney`; `<Money>` — цена
    /// цветом.
    fn ok(&self, res: &Res) -> Option<Out> {
        if !self.valid_name() {
            return None;
        }
        let price = self.price();
        let money = format!("<color={MONEY_COLOR}>{price}</color>");
        let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
        if price > self.money {
            return Some(Out::NoMoney(
                lang(&format!("{PRE}NoMoney")).replace("<Money>", &money),
            ));
        }
        Some(Out::Ask {
            text: lang(&format!("{PRE}Confirm")).replace("<Money>", &money),
            pick: mv_proto::NationPick {
                race: self.race as u8,
                face: self.face as i32,
                name: self.name.trim().to_string(),
            },
        })
    }

    /// Клавиши: `Enter` — как `Ok`, если она включена; `Esc` — как
    /// `Cancel`; ввод имени — до 13 знаков, `< > { }` не попадают; клавиши поля у каретки:
    /// стрелки, `Home`, `End`, `Delete`, Backspace, с `shift` — весь текст.
    pub fn key(
        &mut self,
        form: &mut Form,
        res: &Res,
        code: &str,
        text: &str,
        mods: bool,
        shift: bool,
    ) -> Option<Out> {
        match code {
            "Enter" | "NumpadEnter" if !mods => return self.ok(res),
            "Escape" if !mods => return Some(Out::Cancel),
            "Enter" | "NumpadEnter" | "Escape" => return None,
            k if crate::forms::edit::key(&mut self.name, &mut self.caret, k, shift) => {}
            _ => {
                let mut changed = false;
                for c in text.chars().filter(|c| {
                    !c.is_control()
                        && !"<>{}".contains(*c)
                        && self.font.as_ref().is_some_and(|f| f.glyph(*c).is_some())
                }) {
                    changed |=
                        crate::forms::edit::insert(&mut self.name, &mut self.caret, c, NAME_MAX);
                }
                if !changed {
                    return None;
                }
            }
        }
        self.fill(form, res);
        None
    }
}
