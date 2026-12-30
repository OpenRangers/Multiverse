use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::dom_program::PROGRAM_KEYS;
use crate::econ::{rd, remap};
use crate::model::*;
use crate::news::si;

/// Интерком — программа 5.
const INTERCOM: usize = 5;

impl World {
    /// Запас программ-наград игрока не пуст.
    pub(crate) fn wb_prog_any(&self, sid: ShipId) -> bool {
        self.ships
            .get(&sid)
            .is_some_and(|s| s.ai.prog_rewards.iter().any(|&n| n > 0))
    }

    /// Игрок `sid` убил доминатора вида `kind` с корпусом размера `size`.
    pub(crate) fn dom_kill_programs(&mut self, sid: ShipId, kind: u8, size: i32) {
        let n = self.day;
        let level = self.ai.difficulty[7];
        let m = self.rules.balance.difficulty.event(level);
        let t = f64::from(crate::shopdata::tech_level(self));
        let limit = f64::from(rd(remap(
            t,
            self.rules.balance.station_service.tech_min,
            self.rules.balance.station_service.tech_max,
            self.rules.balance.station_service.size_min,
            self.rules.balance.station_service.size_max,
        ))) * m;
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        s.ai.dom_mass = s.ai.dom_mass.saturating_add(size);
        if !matches!(kind, 1 | 2 | 3 | 6)
            || f64::from(s.ai.dom_mass) <= limit
            || f64::from(n)
                <= self.rules.balance.station_service.delay * m + f64::from(s.ai.prog_day)
        {
            return;
        }
        s.ai.prog_day = n as i32;
        s.ai.dom_mass = 0;
        let (loaded, star, seed, name) = (s.ai.programs[INTERCOM], s.star, s.seed, s.name.clone());
        // Интерком: загруженных нет — без тяги; иначе одна тяга общего генератора `Random(8) + 3`.
        let p = if loaded == 0 || loaded < self.process_r(3, 10) {
            INTERCOM
        } else {
            let zs = self.stars.get(&star).map_or(0, |st| st.seed as u32);
            (1..=10_000u32)
                .map(|a| {
                    si(
                        0,
                        11,
                        zs.wrapping_mul(n / self.rules.balance.station_service.selection)
                            .wrapping_add(a),
                    ) as usize
                })
                .find(|p| (6..=11).contains(p))
                .unwrap_or(6)
        };
        let zg = (self.ai.seed as u32).wrapping_add(n / self.rules.balance.station_service.count);
        let count = if p == INTERCOM {
            rd(f64::from(si(
                self.rules.balance.station_service.radio_min,
                self.rules.balance.station_service.radio_max,
                zg,
            )) / self.rules.balance.difficulty.term(level))
        } else {
            rd(f64::from(si(1, self.rules.balance.station_service.programs, zg)) / m)
        }
        .max(1);
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.prog_rewards[p] = s.ai.prog_rewards[p].saturating_add(count);
        }
        if !self.coalition_beaten() {
            let prog = self.lines(&format!("Programms.{}.Name", PROGRAM_KEYS[p]));
            let subs = [
                ("Count", count.to_string()),
                ("Programm", prog),
                ("Player", name),
            ];
            let text = self.news_text_z(
                "GalaxyNews.WB.NewProgramm",
                seed.wrapping_mul(n / 10),
                &subs,
            );
            self.upsert_message(sid, "", 0, n as i32, text);
        }
    }

    /// Шаги раздела `Programms`: список запаса (`WBAnswer`, блоки `Info`) и единственный ответ «загрузить» —
    /// весь запас в программы игрока, запас := 0, день выдачи := `N`, масса := 0, `WBAfterOk`.
    pub(super) fn wb_prog_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let pre = "FormRuins.WB.Programms.";
        let (text, answers): (String, Vec<TalkLine>) = match sec {
            Sec::WbProg => {
                let stock = self.ships.get(&sid)?.ai.prog_rewards;
                let info = self.lines(&format!("{pre}Info"));
                let list: Vec<String> = stock
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| **n > 0)
                    .map(|(p, n)| {
                        let key = PROGRAM_KEYS[p];
                        let about = self
                            .lines(&format!("Programms.{key}.Text"))
                            .replace("<Count>", &super::number(n));
                        info.replace("<Name>", &self.lines(&format!("Programms.{key}.Name")))
                            .replace("<Text>", &about)
                            .replace("<Count>", &super::number(n))
                    })
                    .collect();
                let t = self
                    .lines(&format!("{pre}WBAnswer"))
                    .replace("<Programms>", &list.join("\n"));
                let ok = self.lines(&format!("{pre}PlayerOk"));
                (t, vec![self.section_line(0, &ok, Some(Sec::WbProgOk))])
            }
            Sec::WbProgOk => {
                let day = self.day as i32;
                let s = self.ships.get_mut(&sid)?;
                for (have, add) in s.ai.programs.iter_mut().zip(s.ai.prog_rewards.iter_mut()) {
                    *have = have.saturating_add(*add);
                    *add = 0;
                }
                s.ai.prog_day = day;
                s.ai.dom_mass = 0;
                let cont = self.lines("FormRuins.I_Continue");
                (
                    self.lines(&format!("{pre}WBAfterOk")),
                    vec![self.section_line(0, &cont, Some(Sec::Menu))],
                )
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
}
