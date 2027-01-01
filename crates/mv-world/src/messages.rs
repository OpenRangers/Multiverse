//! Сообщения игрока, которые заводит мир: «завести или обновить»,
//! удаление по ключу, сообщения заданий `ZP_<планета>_<номер>` (вид 3 → 4 или 5) с суточным обновлением, чистка.
//!
//! Источники сообщений и срок хранения:
//! - описание задания в сообщении — текст задания: из сейва или собранный при согласии; новость о провале по сроку — `gov.rs` (`fail_quest_news`);
//! - склад `sys_storage<N>` — `storage_page.rs`;
//! - чистка — не в расчёте суток, а на «конце хода» и взлёте ([`World::turn_end_messages`]), при
//!   первом открытии места, перед последними сутками гипера и при побеге из тюрьмы.

use crate::aidata::Message;
use crate::gov::Quest;
use crate::model::*;

const YELLOW: &str = "<color=255,240,100>";

fn y(s: &str) -> String {
    format!("{YELLOW}{s}</color>")
}

/// Срок жизни сообщения по виду.
fn lifetime(kind: u8) -> i64 {
    match kind {
        0 => 10,
        1 | 10 => 0,
        2 | 8 => 5,
        6 => 182,
        _ => 1_000_000,
    }
}

impl World {
    /// Завести или обновить сообщение: ключ есть — на месте (смена вида снимает «прочитано», текст — если не
    /// пустой); нет, но такой же текст есть — ничего; иначе — в конец списка. Итог — номер этого сообщения (вызвавший
    /// может вписать цели, [`World::message_targets`]).
    pub(crate) fn upsert_message(
        &mut self,
        sid: ShipId,
        key: &str,
        kind: u8,
        day: i32,
        text: String,
    ) -> Option<usize> {
        let s = self.ships.get_mut(&sid)?;
        // `<Player>` в личном сообщении — имя его игрока.
        let text = if text.contains("<Player>") {
            text.replace("<Player>", &crate::talk::yellow(&s.name))
        } else {
            text
        };
        let list = &mut s.ai.messages;
        if !key.is_empty()
            && let Some(i) = list.iter().position(|m| m.key == key)
        {
            let m = &mut list[i];
            if m.kind != kind {
                m.read = false;
                m.silent = false;
            }
            m.kind = kind;
            m.day = day;
            if !text.is_empty() {
                m.text = text;
            }
            return Some(i);
        }
        if let Some(i) = list.iter().position(|m| m.text == text) {
            return Some(i);
        }
        list.push(Message {
            key: key.to_string(),
            kind,
            day,
            text,
            ..Message::default()
        });
        Some(list.len() - 1)
    }

    /// Цели и «вид звука» сообщения номер `i` у корабля `sid`.
    pub(crate) fn message_targets(
        &mut self,
        sid: ShipId,
        i: usize,
        ships: [u32; 3],
        planets: [u32; 3],
        sound: u32,
    ) {
        if let Some(m) = self
            .ships
            .get_mut(&sid)
            .and_then(|s| s.ai.messages.get_mut(i))
        {
            m.ships = ships;
            m.planets = planets;
            m.sound = sound;
        }
    }

    pub(crate) fn give_tip(&mut self, sid: ShipId, n: u32) -> bool {
        let bit = 1u32 << (n % 32);
        let name = self.ships.get(&sid).map(|s| s.name.clone());
        let Some(name) = name.filter(|_| self.ships[&sid].ai.tips & bit == 0) else {
            return false;
        };
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.tips |= bit;
        }
        let key = format!("Tips.{n:02}");
        let mut parts: Vec<String> = (0..)
            .map_while(|k| self.ai.texts.get(&format!("{key}:{k}")).cloned())
            .collect();
        if parts.is_empty()
            && let Some(t) = self.ai.texts.get(&key)
        {
            parts.push(t.clone());
        }
        let text = parts
            .join("\r\n")
            .replace("<br>", "\r\n")
            .replace("<ll>", "\r\n \r\n")
            .replace("<Player>", &y(&name))
            .replace("<clr>", YELLOW)
            .replace("<clrEnd>", "</color>");
        let day = self.day as i32;
        self.upsert_message(sid, "", 6, day, text);
        true
    }

    /// Текст сообщения задания: состояние, дни (у идущего), заказчик, пустая строка, пробел, описание.
    pub fn quest_text(&self, q: &Quest, kind: u8) -> Option<String> {
        self.quest_text_on(q, kind, i64::from(self.day))
    }

    /// То же; `today` — сутки, от которых считаются оставшиеся дни.
    fn quest_text_on(&self, q: &Quest, kind: u8, today: i64) -> Option<String> {
        let info = &self.rules.quests.info;
        let get = |k: &str| info.get(k).cloned().unwrap_or_default();
        let p = self.planets.get(&q.planet)?;
        let star = self.stars.get(&p.star).map_or("", |s| &s.name[..]);
        let mut lines = Vec::new();
        match kind {
            4 => lines.push(format!(
                "<color=0,255,0>{}</color>",
                get("OldQuests.Accepted")
            )),
            5 => lines.push(format!(
                "<color=255,0,0>{}</color>",
                get("OldQuests.NotAccepted")
            )),
            _ if q.done => lines.push(y(&get("CurQuests.Accepted"))),
            _ => {
                lines.push(y(&get("CurQuests.NotAccepted")));
                let days = i64::from(q.deadline) - today;
                lines.push(get("CountDay").replace("<Day>", &y(&days.to_string())));
            }
        }
        lines.push(
            get("FromPlanet")
                .replace("<Planet>", &y(&p.name))
                .replace("<System>", &y(star)),
        );
        lines.push(String::new());
        lines.push(" ".into());
        lines.push(q.text.clone());
        Some(lines.join("\r\n"))
    }

    /// Сообщение задания `ZP_<заказчик>_<номер>` видом `kind` с днём «сегодня» (без заказчика — нет сообщения).
    pub(crate) fn quest_message(&mut self, sid: ShipId, q: &Quest, kind: u8) {
        self.quest_message_on(sid, q, kind, i64::from(self.day));
    }

    fn quest_message_on(&mut self, sid: ShipId, q: &Quest, kind: u8, today: i64) {
        if let Some(text) = self.quest_text_on(q, kind, today) {
            let key = format!("ZP_{}_{}", q.planet, q.number);
            let i = self.upsert_message(sid, &key, kind, self.day as i32, text);
            // Цель задания — при заведении (вид 3): корабль, планета, у защиты звезды — заказчик. Вид 4 или 5
            // цели не трогает.
            if kind == 3
                && let Some(i) = i
            {
                use crate::gov_kinds::{DEF_SHIP, DEF_SYSTEM, KILL};
                let (ships, planets) = match q.kind {
                    KILL | DEF_SHIP => ([q.target, 0, 0], [0; 3]),
                    DEF_SYSTEM => ([0; 3], [q.planet, 0, 0]),
                    _ => ([0; 3], [q.target, 0, 0]),
                };
                self.message_targets(sid, i, ships, planets, 0);
            }
        }
    }

    /// Чистка у корабля `sid`: вид 6 прочитано и возраст ≥ 7; возраст ≥ срок вида; прочитанные 0, 1, 2, 4, 5, 8;
    /// вид 1 вне обычного космоса.
    pub(crate) fn clean_messages(&mut self, sid: ShipId) {
        let day = i64::from(self.day);
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        let space = s.in_space() && s.docked.is_none();
        s.ai.messages.retain(|m| {
            let age = day - i64::from(m.day);
            let gone = (m.kind == 6 && m.read && age >= 7)
                || age >= lifetime(m.kind)
                || (m.read && matches!(m.kind, 0 | 1 | 2 | 4 | 5 | 8))
                || (m.kind == 1 && !space);
            !gone
        });
    }

    /// Корабли игроков и людей слепка — чьи списки сообщений ведёт мир.
    pub(crate) fn message_ships(&self) -> Vec<ShipId> {
        self.ships
            .values()
            .filter(|s| s.human || s.player.is_some())
            .map(|s| s.id)
            .collect()
    }

    /// Суточное обновление сообщений заданий игроков.
    pub(crate) fn daily_messages(&mut self) {
        for sid in self.message_ships() {
            self.quest_messages(sid, self.quest_day(sid));
        }
    }

    /// Чистка на «конце хода» — перед сутками: у каждого игрока, кто сам кончил ход или взлетает, и у идущего
    /// текстовый квест. Продолженный перелёт следующие сутки начинает без «конца хода», гипер и полёт с базой чистят
    /// только перед последними сутками ([`World::player_travel_runs`]).
    pub(crate) fn turn_end_messages(&mut self) {
        for sid in self.message_ships() {
            // Сутки после боя с Терроном — не конец хода.
            if self.after_terron.contains(&sid) {
                continue;
            }
            let flying = (self.players.values()).any(|p| {
                p.ship == sid && p.auto && !p.ready && !self.continuous_turn.contains(&p.id)
            });
            if !flying && !self.ships[&sid].hyper && !self.wb_riding(sid) {
                self.clean_messages(sid);
            }
        }
    }

    /// Пузырь вида 8 о своём корабле: поломка, утечка топлива, прыжок не вышел; цель — корабль игрока.
    pub(crate) fn trouble_message(&mut self, sid: ShipId, text: String) {
        if let Some(i) = self.upsert_message(sid, "", 8, self.day as i32, text) {
            self.message_targets(sid, i, [sid, 0, 0], [0; 3], 0);
        }
    }

    /// Простаивающие зонды по приходе игрока `sid` в звезду: свои зонды у планет этой звезды, которым делать
    /// нечего или которые сломаны, — одним сообщением вида 0; цели — первые три разные планеты.
    pub(crate) fn idle_probes_message(&mut self, sid: ShipId) {
        let Some(line) = self.lines_opt("Items.Satellite.IdleInfo") else {
            return;
        };
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        let (mut text, mut planets) = (String::new(), Vec::new());
        for it in &s.ai.satellites {
            let Some(t) = it.satellite else {
                continue;
            };
            let Some(p) = self.planets.get(&t.planet).filter(|p| p.star == s.star) else {
                continue;
            };
            let days = crate::planet_finds::probe_days(self.terrain_days(sid, p.id), t.speed);
            if !it.broken && days != 0 {
                continue;
            }
            text.push_str("\r\n");
            text.push_str(
                &line
                    .replace("<Name>", &y(&self.item_name(it)))
                    .replace("<Size>", &y(&it.size.to_string()))
                    .replace("<Planet>", &y(&p.name)),
            );
            if !planets.contains(&p.id) {
                planets.push(p.id);
            }
        }
        if text.is_empty() {
            return;
        }
        if let Some(i) = self.upsert_message(sid, "", 0, self.day as i32, text) {
            planets.resize(3, 0);
            self.message_targets(sid, i, [0; 3], [planets[0], planets[1], planets[2]], 0);
        }
    }

    /// Сообщения заданий игрока `sid` заново, с последнего задания к первому: вид 3, день сегодня.
    pub(crate) fn quest_messages(&mut self, sid: ShipId, today: i64) {
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        let quests: Vec<Quest> = s.ai.quests.iter().rev().cloned().collect();
        for q in quests {
            self.quest_message_on(sid, &q, 3, today);
        }
    }
}
