//! Зонды научной базы: окно предложения `FormRuins.SB.Satellite.SBInfo` с итогом
//! «готовы продать» или «отказ», инструктаж, «плачу» (рабочий при `зондов < предел` и деньгах), «в другой раз».
//!
//! Предложение создаёт конструктор станции, из сейва оно
//! читается. Запасной путь: у станции без предложения (старые слепки) оно создаётся при первом разговоре: тип 0,
//! зерно — состояние ГПСЧ станции, новый номер предмета.

use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::model::*;

const YELLOW: &str = "<color=255,240,100>";

fn y(s: &str) -> String {
    format!("{YELLOW}{s}</color>")
}

impl World {
    /// Шаг раздела зондов: предложение, инструктаж, покупка, отказ.
    pub(super) fn probe_step(&mut self, sid: ShipId, st: ShipId, sec: &Sec) -> Option<StationTalk> {
        let key = |k: &str| format!("FormRuins.SB.Satellite.{k}");
        if self.ships.get(&st)?.ai.probe_offer.is_none() {
            let seed = self.ships.get(&st)?.ai.rng;
            let id = self.take_item_id();
            self.set_probe_offer(st, 0, seed, id);
        }
        let menu = |w: &World| w.section_line(0, &w.lines("FormRuins.I_Continue"), Some(Sec::Menu));
        let (text, answers) = match sec {
            Sec::ProbeYes => match self.buy_probe(sid, st) {
                Some(p) => {
                    let t = self.lines(&key("SBAfterOk"));
                    (self.probe_fill(sid, &p, &t), vec![menu(self)])
                }
                None => self.probe_offer_text(sid, st),
            },
            Sec::ProbeNo => (self.lines(&key("SBAfterNo")), vec![menu(self)]),
            Sec::ProbeInfo => {
                let (_, answers) = self.probe_offer_text(sid, st);
                (self.lines(&key("SBInstruction")), answers)
            }
            _ => self.probe_offer_text(sid, st),
        };
        Some(StationTalk {
            station: st,
            text: self.fill(sid, st, &text),
            answers: answers
                .into_iter()
                .map(|mut l| {
                    l.text = self.fill(sid, st, &l.text);
                    l
                })
                .collect(),
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        })
    }

    /// Окно предложения: текст `SBInfo` и итог, ответы «инструктаж», «плачу» (неактивен без права или денег),
    /// «в другой раз».
    fn probe_offer_text(&self, sid: ShipId, st: ShipId) -> (String, Vec<TalkLine>) {
        let key = |k: &str| format!("FormRuins.SB.Satellite.{k}");
        let Some(p) = self.ships.get(&st).and_then(|s| s.ai.probe_offer.clone()) else {
            return (String::new(), Vec::new());
        };
        let money = self.ships.get(&sid).map_or(0, |s| s.ai.money);
        let room = self.probe_count(sid) < self.probe_limit(sid);
        let tail = if room { "SBInfoOk" } else { "SBInfoNo" };
        let text = format!("{}\n{}", self.lines(&key("SBInfo")), self.lines(&key(tail)));
        let text = self.probe_fill(sid, &p, &text);
        let can = room && i64::from(money) >= i64::from(p.price);
        let answers = vec![
            self.section_line(
                0,
                &self.lines(&key("PlayerInstruction")),
                Some(Sec::ProbeInfo),
            ),
            self.section_line(
                1,
                &self.probe_fill(sid, &p, &self.lines(&key("PlayerOk"))),
                can.then_some(Sec::ProbeYes),
            ),
            self.section_line(2, &self.lines(&key("PlayerNo")), Some(Sec::ProbeNo)),
        ];
        (text, answers)
    }

    /// Метки зонда: `<SatName>`, `<SatSize>`, `<SatMoney>`, `<SatCurCount>`, `<SatMayCount>` — жёлтым,
    /// `<SatText>` — строки характеристик типа с `<Water>`, `<Land>`, `<Hill>`; числа, в отличие от карточки, без цвета.
    fn probe_fill(&self, sid: ShipId, p: &GearItem, text: &str) -> String {
        let sat_text = self.probe_text(p, false).unwrap_or_default();
        text.replace("<SatName>", &y(&self.item_name(p)))
            .replace("<SatText>", &sat_text)
            .replace("<SatSize>", &y(&p.size.to_string()))
            .replace("<SatMoney>", &y(&p.price.to_string()))
            .replace("<SatCurCount>", &y(&self.probe_count(sid).to_string()))
            .replace("<SatMayCount>", &y(&self.probe_limit(sid).to_string()))
    }
}
