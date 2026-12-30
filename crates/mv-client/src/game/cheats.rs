//! Чит-коды в партии: набор с клавиатуры, код серверу, окно и строки сработавшего кода,
//! звезда заново между сутками, конец игры кодом `WIN`. Условия кодов — у мира, «только хозяин» — у сервера.

use super::{Game, Screen};
use crate::cheat;
use mv_core::cheat::{CODES, Call, Place};
use mv_film::Film;
use mv_proto::{Cmd, StarView};

/// «Стоящая» плёнка: сколько мс назад она началась — заведомо больше любой длины.
const STILL_MS: i64 = 600_000;

impl Game {
    /// Нажатие клавиши (и автоповтор) по физическому коду — после того, как его получил экран.
    pub fn cheat_key(&mut self, code: &str) {
        let m = self.mods;
        if !cheat::armed(m.ctrl, m.shift, m.alt) || self.cheat_held() {
            return;
        }
        if let Some(c) = self.typing.press(cheat::vk(code)) {
            self.cheat_typed(c);
        }
    }

    /// Набор не идёт: открыто окно сообщения или вопроса, коды выключены модом, идёт расчёт суток. Набранное при
    /// этом остаётся.
    fn cheat_held(&self) -> bool {
        self.day_counting()
            || (self.db.as_ref()).is_some_and(|db| cheat::disabled(&db.cfg))
            || self.lost_box.is_some()
            || self.bug.modal()
            || self.arcade.as_ref().is_some_and(|v| v.asking())
            || self.transit.as_ref().is_some_and(|t| t.asking())
            || (self.planet_ui.as_ref()).is_some_and(|ui| ui.message_shown())
    }

    /// Идёт расчёт суток: конец хода отдан, итога ещё нет, и ждать некого. Расчёт стоит — разговор, бой, квест — или
    /// партия ждёт других игроков: набор идёт. В непрерывных ходах сервер считает сутки заранее, приказы
    /// и набор — всегда.
    fn day_counting(&self) -> bool {
        let me = self.me.as_ref().map(|m| m.player);
        let waits = self
            .players
            .iter()
            .any(|p| p.online && !p.ready && Some(p.id) != me);
        self.ready_sent
            && !self.flow.on
            && !self.playing()
            && !waits
            && self.joining.is_empty()
            && self.hail.is_none()
            && self.quest.is_none()
            && self.arcade.is_none()
            && self.transit.is_none()
            && !self.players.iter().any(|p| p.online && p.battle)
    }

    /// Экран, на котором набран код: верхний.
    fn cheat_place(&self) -> Place {
        let battle = (self.arcade.is_some() || self.transit.is_some()) && !self.arcade_ship;
        if battle
            || self.quest.is_some()
            || self.replay.is_some()
            || self.game_menu_shown()
            || self.journal_shown()
            || self.rating_shown()
        {
            return Place::Other;
        }
        if self.planet_active() {
            return (self.planet_ui.as_ref())
                .map_or(Place::Other, |ui| cheat::place(&ui.top_screen()));
        }
        let space = (self.me.as_ref()).is_some_and(|m| m.hyper_to.is_none());
        if self.screen == Screen::System && space && !self.hail_open() {
            Place::System
        } else {
            Place::Other
        }
    }

    /// Код `code` с нынешнего экрана: приказы — экран системы не на плёнке; корабль — осматриваемый.
    fn cheat_call(&self, code: u8) -> Call {
        let place = self.cheat_place();
        let seen = matches!(place, Place::Ship | Place::Scan | Place::Hangar);
        Call {
            code,
            place,
            orders: place == Place::System && self.orders_mode(),
            ship: (self.planet_ui.as_ref())
                .filter(|_| seen)
                .and_then(|ui| ui.cur_ship()),
            text: String::new(),
        }
    }

    /// Слово набрано целиком: код — серверу. `HOLE` и `SUDO` сперва спрашивают игрока; гостя и заместителя хозяина
    /// ([`mv_proto::Flow::deputy`]) не спрашивают — им ответит сервер. `SEED` — код экрана новой игры, в партии молчит.
    fn cheat_typed(&mut self, code: u8) {
        let Some(me) = self.me.as_ref().map(|m| m.player) else {
            return;
        };
        let call = self.cheat_call(code);
        let word = CODES[usize::from(code)].word;
        self.log_line(&format!(
            "чит-код {word}: экран {:?}, приказы {}, корабль {:?}",
            call.place, call.orders, call.ship
        ));
        let owner = self.flow.owner.is_none_or(|p| p == me) && !self.flow.deputy;
        let space_view = self.space_view();
        let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
        match (word, self.planet_ui.as_mut()) {
            ("SEED", _) => return,
            ("HOLE", Some(ui)) if owner => {
                if call.orders {
                    ui.space_view = space_view;
                    ui.cheat_hole(size, call);
                }
            }
            ("SUDO", Some(ui)) if owner => ui.cheat_sudo(size, call),
            _ => self.send(Cmd::Cheat(call)),
        }
        // Окно поверх боя забирает клавиши: отпускания бой не увидит.
        if self.cheat_over() {
            self.arcade_release_keys();
        }
    }

    /// Окно чит-кода открыто поверх боя аркады или карты перелёта: мышь и клавиши — ему.
    pub(super) fn cheat_over(&self) -> bool {
        (self.arcade.is_some() || self.transit.is_some())
            && self.planet_ui.as_ref().is_some_and(|ui| ui.cheat_shown())
    }

    /// Кадр: ответ окна выбора — серверу; экран корабля или сканера, закрытый окном кода, — снять; карта перелёта под окном кода
    /// стоит, как под вопросом; отложенная звезда.
    pub(super) fn cheat_tick(&mut self) {
        let (call, shut) = (self.planet_ui.as_mut())
            .map_or((None, false), |ui| (ui.take_cheat(), ui.take_cheat_shut()));
        if let Some(c) = call {
            self.send(Cmd::Cheat(c));
        }
        if shut {
            self.sync_space_ship();
        }
        // Чужую карту окно зрителя не держит.
        let me = self.me.as_ref().map(|m| m.player);
        let mine = (self.transit.as_ref()).is_some_and(|t| Some(t.map.owner) == me);
        let hold = mine && !self.arcade_ship && self.cheat_over();
        if hold != self.cheat_hold {
            self.cheat_hold = hold;
            if !self.arcade_ship {
                self.transit_hold(hold);
            }
        }
        self.star_now_tick();
        self.items_now_tick();
    }

    /// Код сработал ([`mv_proto::ServerMsg::Cheated`]): строки — в журнал клиента (`FITNESS` — в файл), окно — поверх
    /// нынешнего экрана.
    pub(super) fn cheated(&mut self, code: u8, total: i32, window: bool, lines: Vec<String>) {
        let Some(c) = CODES.get(usize::from(code)) else {
            return;
        };
        self.log_line(&format!(
            "← чит-код {}: очков {total}, окно {window}, строк {}",
            c.word,
            lines.len()
        ));
        if c.word == "FITNESS" {
            let done = crate::screens::main_menu::profile_dir()
                .map(|dir| cheat::write_fitness(&dir, &lines));
            let line = match done {
                Some(Ok(p)) => format!("чит-код FITNESS: {}", p.display()),
                Some(Err(e)) => format!("чит-код FITNESS: файл не записан: {e}"),
                None => "чит-код FITNESS: папки пользователя нет".into(),
            };
            eprintln!("{line}");
            self.log_line(&line);
        } else {
            for l in lines.iter().take(cheat::LOG_MAX) {
                eprintln!("{}: {l}", c.word);
                self.log_line(l);
            }
            // У `SUDO` строки — только ошибка: окно-сообщение.
            if c.word == "SUDO" && !lines.is_empty() {
                let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.cheat_error(size, &lines.join("\n"));
                }
            }
        }
        if window {
            let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.cheat_notice(size, code, total);
            }
        }
        if self.cheat_over() {
            self.arcade_release_keys();
        }
    }

    /// Звезда игрока сменилась между сутками ([`mv_proto::ServerMsg::StarNow`]): на экран сразу, а на плёнке — после
    /// неё. Новый итог суток и вход снимают отложенное: они новее.
    pub(super) fn star_now_msg(&mut self, star: Box<StarView>, film: Box<Film>) {
        if self
            .items_now
            .as_ref()
            .is_some_and(|(id, _)| *id == star.id)
        {
            self.items_now = None;
        }
        self.star_now = Some((star, film));
        self.star_now_tick();
    }

    /// Предметы звезды сменились между сутками (протокол 184: выброс из трюма, скрипт) — на экран сразу, а на плёнке —
    /// после неё: до конца суток выброшенного ещё нет.
    pub(super) fn items_now_tick(&mut self) {
        if self.items_now.is_none() || self.replay.is_none() && (self.playing() || self.dying()) {
            return;
        }
        let Some((star, items)) = self.items_now.take() else {
            return;
        };
        let live = match self.replay.as_mut() {
            Some(r) => r.live.1.as_mut(),
            None => self.star.as_mut(),
        };
        let Some(s) = live.filter(|s| s.id == star) else {
            return;
        };
        s.items = items;
        s.gone.clear();
        self.log_line(&format!("← предметы звезды {star}"));
        if self.replay.is_none() {
            self.build_scene();
        }
    }

    /// Дрон вышел, пока звезда ждёт конца плёнки: он нужен и ей.
    pub(super) fn star_now_drone(
        &mut self,
        star: u32,
        ship: &mv_proto::ShipInfo,
        track: &mv_film::ShipTrack,
    ) {
        if let Some((v, f)) = self.star_now.as_mut().filter(|(v, _)| v.id == star) {
            v.ships.retain(|s| s.id != ship.id);
            f.ships.retain(|t| t.id != track.id);
            v.ships.push(ship.clone());
            f.ships.push(track.clone());
        }
    }

    fn star_now_tick(&mut self) {
        // Повтор плёнки показывает запись: живая система под ним меняется сразу.
        if self.star_now.is_none() || self.replay.is_none() && (self.playing() || self.dying()) {
            return;
        }
        let Some((star, film)) = self.star_now.take() else {
            return;
        };
        let live = match self.replay.as_ref() {
            Some(r) => r.live.1.as_ref(),
            None => self.star.as_ref(),
        };
        if live.is_none_or(|s| s.id != star.id) {
            self.log_line(&format!("← звезда {} заново: на экране другая", star.id));
            return;
        }
        self.log_line(&format!(
            "← звезда {} заново: кораблей {}, предметов {}, дыр {}",
            star.id,
            star.ships.len(),
            star.items.len(),
            star.holes.len()
        ));
        // Новая дыра откроется, как созданная между сутками.
        self.holes_changed(star.id, star.holes.clone());
        let from = self.clock() - STILL_MS;
        if let Some(r) = self.replay.as_mut() {
            r.live = (Some(*film), Some(*star), from);
            return;
        }
        // Исчезнувших кораблей под мышью и среди последних мест больше нет; путь просится заново.
        let here = |id: u32| star.ships.iter().any(|s| s.id == id);
        if let Some((_, id)) = self.hover_seen.as_mut()
            && id.is_some_and(|i| !here(i))
        {
            *id = None;
        }
        self.known_pos.retain(|&id, _| here(id));
        self.path_day_start();
        self.star = Some(*star);
        self.film = Some(*film);
        self.play_from = from;
        self.film_len = 0.0;
        self.stretch = 1.0;
        self.preload(false);
        self.build_fx();
        self.gates_reopen();
    }

    /// `WIN`: партия записана в «Рекорды», экрана конца нет — сразу «Об авторах», за ними «Рекорды».
    pub(super) fn cheat_win(&mut self, end: &mv_proto::GameEndInfo) {
        if self.end_game_shown {
            return;
        }
        self.end_game_shown = true;
        if let Some((ui, s)) = self.planet_ui.as_ref().zip(end.score.as_ref()) {
            let line = super::score_line(ui, s);
            self.log_line(&line);
        }
        self.log_line("конец игры чит-кодом: «Об авторах», затем «Рекорды»");
        self.end_menu = Some(true);
        self.exit_to_menu = true;
    }

    /// Шаг без рук `cheat:<слово>`: каждая буква — тем же путём, что нажатие в окне: экрану, потом в набор.
    pub(super) fn cheat_step(&mut self, word: &str) {
        self.set_mods(false, true, true);
        for (code, text) in cheat::keys(word) {
            if self.in_arcade() {
                self.arcade_key(&code, &text, true);
                self.arcade_key(&code, &text, false);
            } else {
                self.set_phys_key(Some(code.clone()));
                self.key(&winit::keyboard::Key::Character(text.as_str().into()));
            }
            self.cheat_key(&code);
        }
        self.set_mods(false, false, false);
        self.log_line(&format!("шаг cheat: {word}"));
    }
}
