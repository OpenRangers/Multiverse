//! Пиратская база: «Хочу приобрести программы» — программы против доминаторов за узлы (в трюме и
//! на базе), со скидкой по пиратской карьере; пиратская активность +3 за покупку.

use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::model::*;

/// Программы: номер в запасе, имя (`Programms.<имя>`), партия, цена в узлах без скидки.
pub(crate) const PROGRAMS: [(usize, &str, i32, i64); 7] = [
    (5, "Intercom", 5, 500),
    (6, "Shipwreck", 3, 1000),
    (7, "WeaponBlocking", 3, 800),
    (8, "Insanity", 3, 300),
    (9, "Shock", 3, 200),
    (10, "SelfDestruction", 1, 1200),
    (11, "Disconnection", 1, 900),
];

impl World {
    /// Цена программы `k` в узлах: `max(100, база − Round(база / 100 · Р))`.
    fn program_price(&self, s: &Ship, k: usize) -> i64 {
        let base = self.rules.balance.services.program_cost[k];
        let pct = self.pirate_discount(s);
        (base - (base as f64 / 100.0 * pct as f64).round_ties_even() as i64)
            .max(self.rules.balance.services.program_floor)
    }

    /// Шаги раздела `Program`.
    pub(super) fn program_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let pre = "FormRuins.PB.Program.";
        let cont = self.lines("FormRuins.I_Continue");
        let menu = |w: &World| vec![w.section_line(0, &cont, Some(Sec::Menu))];
        let s = self.ships.get(&sid)?.clone();
        let have = self.service_nodes(sid, (1, st)) + i64::from(s.ai.base_nodes.max(0));
        let name = |w: &World, k: usize| {
            crate::talk::yellow(&w.lines(&format!("Programms.{}.Name", PROGRAMS[k].1)))
        };
        let (text, answers): (String, Vec<TalkLine>) = match sec {
            Sec::Program => {
                // Узлы — трюма и склада у базы; программы — имя и описание через « - », под ними цена, между программами
                // пустая строка.
                let t = self
                    .lines(&format!("{pre}PBStart"))
                    .replace("<Percent>", &super::number(self.pirate_discount(&s)))
                    .replace(
                        "<NodTrum>",
                        &super::number(self.service_nodes(sid, (1, st))),
                    )
                    .replace("<NodAcc>", &super::number(s.ai.base_nodes));
                let mut list = Vec::new();
                let mut answers = Vec::new();
                for (k, (_, key, _, _)) in PROGRAMS.iter().enumerate() {
                    let price = self.program_price(&s, k);
                    let about = self.lines(&format!("Programms.{key}.Text")).replace(
                        "<Count>",
                        &self.rules.balance.services.program_count[k].to_string(),
                    );
                    let cost = self
                        .lines(&format!("{pre}NodCost"))
                        .replace("<Cost>", &crate::talk::yellow(&price.to_string()));
                    list.push(format!("{} - {about}\r\n{cost}", name(self, k)));
                    let label = self
                        .lines(&format!("{pre}PlayerOk"))
                        .replace("<Nod>", &super::number(price))
                        .replace("<Text>", &name(self, k));
                    let act = (price <= have).then_some(Sec::ProgramYes(k));
                    answers.push(self.section_line(answers.len() as u32, &label, act));
                }
                let no = self.lines(&format!("{pre}PlayerNo"));
                // «Нет» здесь — без приставки «- ».
                answers.push(TalkLine {
                    text: no,
                    ..self.section_line(answers.len() as u32, "", Some(Sec::ProgramNo))
                });
                (format!("{t}\r\n{}", list.join("\r\n\r\n")), answers)
            }
            Sec::ProgramYes(k) => {
                let price = self.program_price(&s, *k);
                if price > have {
                    return None;
                }
                self.take_nodes(sid, st, price);
                if let Some(x) = self.ships.get_mut(&sid) {
                    x.ai.programs[PROGRAMS[*k].0] += self.rules.balance.services.program_count[*k];
                    crate::rank::add_activity(
                        x,
                        crate::rank::PIRATE,
                        self.rules.balance.services.program_activity,
                    );
                }
                self.station_sound(sid, "Sound.Sell");
                let t = self
                    .lines(&format!("{pre}PBAfterOk"))
                    .replace("<Text>", &name(self, *k));
                (t, menu(self))
            }
            Sec::ProgramNo => {
                let lost = self.ai.boss_turns.get(13).copied().unwrap_or(0) != 0;
                let key = if lost { "PBAfterNoAlt" } else { "PBAfterNo" };
                (self.lines(&format!("{pre}{key}")), menu(self))
            }
            _ => return None,
        };
        Some(StationTalk {
            station: st,
            text: self.fill(sid, st, &text),
            answers,
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        })
    }

    /// Списать `n` узлов: сначала протоплазма трюма и склада у этой станции, остаток — с базы.
    fn take_nodes(&mut self, sid: ShipId, st: ShipId, n: i64) {
        let own = self.service_nodes(sid, (1, st)).min(n);
        self.spend_service_nodes(sid, (1, st), own);
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.base_nodes -= (n - own) as i32;
        }
        // Списание узлов трюма или склада пересчитывает игрока, одного счёта — нет.
        if own > 0 {
            self.refresh_without_slots(sid);
        }
    }
}
