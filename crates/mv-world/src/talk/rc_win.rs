//! Итоги серий в центре рейнджеров.
use super::{Sec, StationTalk, yellow};
use crate::boss_series::WIN_KEYS;
use crate::model::{ShipId, World};

impl World {
    /// Показ и выдача ордена относятся к конкретному пилоту. Вид сообщения
    /// меняется при показе, даже если игрок не нажал «Далее».
    pub(super) fn series_greeting(&mut self, sid: ShipId, st: ShipId) -> Option<StationTalk> {
        let messages = &self.ships.get(&sid)?.ai.messages;
        let (series, pos) = WIN_KEYS.iter().enumerate().find_map(|(series, key)| {
            let pos = messages.iter().position(|m| m.kind == 3 && m.key == *key)?;
            (self.boss_outcome(series as i64) != 0).then_some((series, pos))
        })?;
        let boss = self.ships.get(&self.ai.bosses[series]);
        let turn = |i: usize| self.ai.boss_turns.get(i).copied().unwrap_or(0);
        let day = turn([10, 9, 8][series]);
        let key = match series {
            0 if boss.is_none() && turn(7) != 0 => "Blazer1",
            0 if turn(6) != 0 => "Blazer2",
            0 => "Blazer3",
            1 if boss.is_none() => "Keller1",
            1 => "Keller2",
            // Блокировка остаётся причиной победы и после исчезновения
            // Террона.
            _ if turn(3) != 0 => "Terron1",
            _ if turn(0) != 0 => "Terron2",
            _ if turn(1) != 0 => "Terron3",
            _ if turn(2) != 0 => "Terron4",
            _ if boss.is_some() => "Terron1",
            _ => "Terron5",
        };
        let mut text = self
            .lines_opt(&format!("FormRuinsRC.Win.{key}"))?
            .replace("<Date>", &yellow(&self.date_text(day)))
            .replace("<clr>", "<color=255,240,100>")
            .replace("<clrEnd>", "</color>");
        if key == "Terron1"
            && let Some(star) = boss.and_then(|b| self.stars.get(&b.star))
        {
            text = text.replace("<Star>", &yellow(&star.name));
        }
        if key == "Blazer2"
            && let Some(planet) = boss
                .and_then(|b| b.planet)
                .and_then(|id| self.planets.get(&id))
        {
            text = text.replace("<Planet>", &yellow(&planet.name));
        }
        self.ships.get_mut(&sid)?.ai.messages[pos].set_kind_silent(4);
        let race = match self.ships.get(&st).map(|s| s.race) {
            Some(r @ 0..=4) => r as u8,
            _ => 2,
        };
        if let Some(n) =
            self.choose_reward(sid, race, &["ForLiberationSystem", "ForAccomplishment"])
        {
            self.add_reward(sid, n);
            let name = self.lines(&format!("Reward.{n}.Name"));
            text.push_str("\n\n");
            text.push_str(
                &self
                    .lines("FormRuinsRC.Win.Reward")
                    .replace("<Reward>", &yellow(&name)),
            );
        }
        Some(StationTalk {
            station: st,
            text: self.fill(sid, st, &text),
            answers: vec![self.section_line(
                0,
                &self.text("FormRuinsRC.Continue"),
                Some(Sec::Menu),
            )],
            ..Default::default()
        })
    }
}
