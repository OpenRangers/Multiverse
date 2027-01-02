mod arcade;
mod galaxy;
mod items;

use crate::cmd::Reject;
use crate::model::*;
use mv_core::cheat::{CODES, Call, Place};

/// Режимы партии в [`crate::aidata::AiWorld::cheat_modes`].
const LEVEL: usize = 0;
const TECHNIC: usize = 1;
const AMMO: usize = 2;
const GOD: usize = 3;
const ULTRASCAN: usize = 4;
const STASIS: usize = 5;

/// Бой аркады игрока, в котором набран код: знает сервер.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InArcade {
    Fight,
    /// Бой с Келлером.
    Keller,
}

/// Что сделал код — сервер забирает после команды ([`World::cheat_out`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Out {
    pub code: u8,
    /// Корабль того, кто ввёл код: строка `SUDO` может доработать, когда на её окно ответил сервер.
    pub ship: ShipId,
    /// Окно `Cheat.Info` и `Cheat.Ok`.
    pub window: bool,
    /// `BOOM` в аркаде: урон врагам — в бою.
    pub arcade_boom: bool,
    /// Строки `EVENTS`, `INFOS` (журнал клиента), `FITNESS` (файл) и ошибка `SUDO` (окно).
    pub lines: Vec<String>,
}

/// Чем кончилось действие кода.
pub(crate) enum Did {
    /// Условие не выполнено.
    Miss,
    Done,
}

impl From<bool> for Did {
    fn from(ok: bool) -> Self {
        if ok { Did::Done } else { Did::Miss }
    }
}

/// Кто и где набрал код.
#[derive(Clone, Copy)]
pub(crate) struct Ctx<'a> {
    /// Корабль игрока.
    pub sid: ShipId,
    pub call: &'a Call,
    pub arcade: Option<InArcade>,
}

impl World {
    /// `BV.CheatsDisabled` в `Main.dat` с модами: коды не набираются. Пробелы по краям значения отбрасываются.
    pub fn cheats_disabled(&self) -> bool {
        matches!(
            self.cfg_main.get("BV.CheatsDisabled").map(str::trim),
            Some("Yes" | "yes" | "True" | "true" | "TRUE" | "1")
        )
    }

    /// «Космос»: экран системы в режиме приказов, корабль в обычном космосе.
    pub(crate) fn cheat_space(&self, c: Ctx) -> bool {
        c.arcade.is_none()
            && c.call.place == Place::System
            && c.call.orders
            && (self.ships.get(&c.sid)).is_some_and(crate::targets::in_space)
    }

    /// Вне гипера, на экране системы — только в режиме приказов (`PACKING`, `SUPERHULL`, `ROBOTFORCE`).
    pub(crate) fn cheat_out_of_hyper(&self, c: Ctx) -> bool {
        c.arcade.is_none()
            && (c.call.place != Place::System || c.call.orders)
            && self.ships.get(&c.sid).is_some_and(|s| !s.in_hyper())
    }

    /// Неуязвим в бою: чит лонгплея или режим партии «бог» = 1 у корабля игрока.
    pub(crate) fn god(&self, id: ShipId) -> bool {
        self.ai.cheat_god.contains(&id)
            || self.ai.cheat_modes[GOD] == 1
                && self.ships.get(&id).is_some_and(|s| self.is_player_ship(s))
    }

    /// Режимы партии для боя аркады: «бог» и «патроны».
    pub fn arcade_modes(&self) -> (bool, bool) {
        let m = &self.ai.cheat_modes;
        (m[GOD] == 1, m[AMMO] == 1)
    }

    /// Ввести код. `Err(CheatMiss)` — условие не выполнено или коды выключены: мир прежний.
    pub(crate) fn cheat(
        &mut self,
        sid: ShipId,
        call: &Call,
        arcade: Option<InArcade>,
    ) -> Result<(), Reject> {
        self.cheat_out = None;
        let Some(code) = CODES.get(usize::from(call.code)).copied() else {
            return Err(Reject::CheatMiss);
        };
        if self.cheats_disabled() {
            return Err(Reject::CheatMiss);
        }
        // Коды 58…62 — без очков, события и окна; у `FITNESS` цена 0, но окно есть.
        let shows = !matches!(code.word, "MAKEDUMP" | "SEED" | "SUDO" | "EVENTS" | "INFOS");
        let c = Ctx { sid, call, arcade };
        let mut out = Out {
            code: call.code,
            ship: sid,
            window: shows && !matches!(code.word, "HOLE" | "WIN"),
            ..Out::default()
        };
        let did = match code.word {
            "HORROR" => self.cheat_level(1),
            "NIGHTMARE" => self.cheat_level(2),
            "HELL" => self.cheat_level(3),
            "TECHNIC" => self.cheat_mode(TECHNIC),
            "AMMO" => self.cheat_mode(AMMO),
            "GOD" if self.ai.cheat_modes[GOD] > 1 => Did::Miss,
            "GOD" => self.cheat_mode(GOD),
            "ULTRASCAN" => self.cheat_mode(ULTRASCAN),
            "ZAWARUDO" => self.cheat_mode(STASIS),
            "WIN" => self.cheat_win(arcade),
            "BOOM" if arcade.is_some() => {
                out.arcade_boom = arcade == Some(InArcade::Fight);
                Did::Done
            }
            // Экран корабля после окна перестраивается и обрывает код: цена взята, действия нет.
            "SKILL" | "MEDAL" | "NEXTRANK" if c.call.place == Place::Ship => Did::Done,
            "SUDO" => self.cheat_sudo(sid, &call.text, &mut out.lines),
            "EVENTS" => self.cheat_events(&mut out.lines),
            "INFOS" => self.cheat_infos(&mut out.lines),
            "FITNESS" => self.cheat_fitness(sid, &mut out.lines),
            // Дамп не перенесён, зерно — у экрана новой игры.
            "MAKEDUMP" | "SEED" => Did::Miss,
            word => match self.cheat_item(word, c) {
                Some(d) => d,
                None => self.cheat_galaxy(word, c),
            },
        };
        if matches!(did, Did::Miss) {
            return Err(Reject::CheatMiss);
        }
        let p = &mut self.ai.protection;
        p.cheat_points = p.cheat_points.saturating_add(code.price);
        // Событие: у `HOLE` оно есть и без окна, у `WIN` нет.
        if shows && code.word != "WIN" {
            let text = if code.word == "HOLE" {
                "Hole"
            } else {
                code.word
            };
            self.galaxy_event("PlayerEntersCheatCode", vec![code.price], vec![text.into()]);
        }
        self.cheat_out = Some(Box::new(out));
        Ok(())
    }

    /// Уровень доминаторов: повтор того же кода выключает.
    fn cheat_level(&mut self, level: u8) -> Did {
        let m = &mut self.ai.cheat_modes[LEVEL];
        *m = if *m == level { 0 } else { level };
        Did::Done
    }

    /// Режим-переключатель.
    fn cheat_mode(&mut self, i: usize) -> Did {
        let m = &mut self.ai.cheat_modes[i];
        *m = u8::from(*m == 0);
        if i == STASIS {
            self.ai.stopped_by_autobot = (*m != 0).then_some(false);
        }
        Did::Done
    }

    /// `WIN`: партия записана как победа, без события `CustomWin` и без достижений.
    fn cheat_win(&mut self, arcade: Option<InArcade>) -> Did {
        if arcade.is_some() || self.ai.game_end.is_some() {
            return Did::Miss;
        }
        self.ai.game_end = Some(crate::aidata::GameEnd {
            reason: crate::aidata::CHEAT_WIN,
            day: self.day as i32,
            custom: None,
        });
        Did::Done
    }

    /// `SUDO`: строка скрипта от имени игрока; `'имя скрипта' код` — с переменными этого скрипта партии. Ошибка — в
    /// окно, итог строки никуда не выводится. Пустая строка, нет второго апострофа или кода после него — ничего.
    fn cheat_sudo(&mut self, sid: ShipId, text: &str, out: &mut Vec<String>) -> Did {
        let (name, code) = match text.trim().strip_prefix('\'') {
            Some(rest) => match rest.split_once('\'') {
                Some((name, code)) => (Some(name), code),
                None => return Did::Miss,
            },
            None => (None, text),
        };
        if code.trim().is_empty() {
            return Did::Miss;
        }
        let saved = self.script_speaker.replace(sid);
        let r = match name {
            Some(name) => self.sudo_in_script(name, code),
            None => self.run_ui_code(code, None),
        };
        self.script_speaker = saved;
        if !self.script_dialogs.is_empty() {
            self.open_script_dialogs();
        }
        if let Err(e) = r {
            // В окне — только сообщение ошибки, начало кода — в журнале.
            let text = e.split(crate::scripts::uicode::CODE_HEAD).next();
            out.push(text.unwrap_or_default().to_owned());
            self.script_log.push(format!("SUDO: {e}"));
        }
        Did::Done
    }

    /// `EVENTS`: события галактики от новых к старым, как в журнале игры: вид, дата и сутки, тексты и числа.
    fn cheat_events(&self, out: &mut Vec<String>) -> Did {
        let bar = "-".repeat(40);
        out.extend([bar.clone(), "Events:".into(), bar.clone()]);
        for e in self.ai.events.iter().rev() {
            out.push(e.kind.clone());
            out.push(format!("{} ({})", self.date_text(i64::from(e.day)), e.day));
            if !e.texts.is_empty() {
                out.push("  Text data:".into());
                out.extend(e.texts.iter().map(|t| format!("  {t}")));
            }
            if !e.data.is_empty() {
                out.push("  Data:".into());
                out.extend(e.data.iter().map(|n| format!("  {n}")));
                out.push(String::new());
            }
        }
        out.push(bar);
        Did::Done
    }

    /// `INFOS`: дополнительные сведения кораблей всех звёзд; помеченных к удалению нет.
    fn cheat_infos(&self, out: &mut Vec<String>) -> Did {
        let bar = "-".repeat(40);
        out.extend([bar.clone(), "ShipInfos:".into()]);
        for &star in &self.ai.star_order {
            let mut ships: Vec<&Ship> = self.ships.in_star(star).collect();
            ships.sort_unstable_by_key(|s| s.list_pos);
            for s in ships {
                let mut infos = s.ai.infos.iter().filter(|i| !i.deleted).peekable();
                if infos.peek().is_none() {
                    continue;
                }
                out.extend([bar.clone(), self.card_name(s)]);
                out.extend(infos.map(|i| {
                    let ([a, b, c], [x, y, z]) = (i.data, &i.texts);
                    format!("{} {a},{b},{c},\"{x}\",\"{y}\",\"{z}\"", i.kind)
                }));
            }
        }
        out.push(bar);
        Did::Done
    }
}
