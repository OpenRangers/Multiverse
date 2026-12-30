use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::model::*;
use crate::speed::HULL;

impl World {
    /// Взнос модернизации: цены надетого снаряжения станции без корпуса и её надетых артефактов.
    pub fn modern_price(&self, st: ShipId) -> i64 {
        self.ships.get(&st).map_or(0, |s| {
            s.gear
                .equipment
                .iter()
                .filter(|i| i.installed && i.kind != HULL)
                .chain(s.gear.artifacts.iter().filter(|i| i.installed))
                .map(|i| i64::from(i.price))
                .sum()
        })
    }

    /// Экран корабля станции: разговор кончается выходом `ship`; занят другим игроком — меню станции.
    fn station_screen_talk(&mut self, sid: ShipId, st: ShipId) -> StationTalk {
        match self.open_station_screen(sid, st) {
            Ok(()) => StationTalk {
                station: st,
                exit: Some("ship".into()),
                ..StationTalk::default()
            },
            Err(_) => {
                self.script_log.push(format!(
                    "модернизация {st}: экран станции открыт у другого игрока"
                ));
                // Почему экран не открылся, игроку иначе не узнать.
                let who = (self.screen_holder(sid, st))
                    .map_or_else(|| "другой игрок".into(), |p| p.name.clone());
                let text = format!(
                    "Сейчас нашим оборудованием занимается {}. Подождите, пока экран станции освободится.",
                    super::yellow(&who)
                );
                self.station_build(sid, st, Some(text))
            }
        }
    }

    /// Шаги раздела `Modern`.
    pub(super) fn modern_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let kind = self.station_kind(st);
        let own = if matches!(kind, "PB" | "WB" | "CB") {
            kind
        } else {
            "GN"
        };
        // Текст по виду станции, нет такого ключа — общий `GN`.
        let text_of = |w: &World, k: &str| {
            let t = w.lines(&format!("FormRuins.{own}.Modern.{k}"));
            if t.is_empty() {
                w.lines(&format!("FormRuins.GN.Modern.{k}"))
            } else {
                t
            }
        };
        let price = self.modern_price(st);
        let money = i64::from(self.ships.get(&sid)?.ai.money);
        let sponsored = self.ships.get(&st).is_some_and(|s| s.ai.sponsored);
        let (text, answers): (String, Vec<TalkLine>) = match sec {
            Sec::Modern | Sec::ModernYes if sponsored => {
                return Some(self.station_screen_talk(sid, st));
            }
            Sec::Modern => {
                let ok = self.lines("FormRuins.GN.Modern.PlayerOk");
                let no = self.lines("FormRuins.GN.Modern.PlayerNo");
                let t = text_of(self, "Answer")
                    .replace("<Money>", &crate::talk::yellow(&price.to_string()));
                let answers = vec![
                    self.section_line(0, &ok, (price <= money).then_some(Sec::ModernYes)),
                    self.section_line(1, &no, Some(Sec::ModernNo)),
                ];
                (t, answers)
            }
            Sec::ModernYes => {
                if price > money {
                    return None;
                }
                if let Some(s) = self.ships.get_mut(&sid) {
                    s.ai.money = (money - price).max(0) as u32;
                }
                self.station_sound(sid, "Sound.Sell");
                if let Some(s) = self.ships.get_mut(&st) {
                    s.ai.sponsored = true;
                }
                return Some(self.station_screen_talk(sid, st));
            }
            Sec::ModernNo => {
                let cont = self.lines("FormRuins.I_Continue");
                (
                    text_of(self, "AfterNo"),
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
