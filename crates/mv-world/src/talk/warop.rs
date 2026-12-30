//! Военная база: заказ военной операции.
//!
//! Цена — «огромные деньги» масштаба 2 до сотен × `remap(суток с прошлого заказа; 0 → 7,7, 80 → 1)`, до сотен; плата за
//! неудачу `<DecMoney>` — «малые деньги» масштаба 2 до десятков. Согласие — попытка создать группу военной операции
//! (`ai::galaxy::order_operation`, тяги генератора галактики — команда игрока между сутками).
//!
//! День прошлого заказа — у корабля игрока (`ai.war_op_day`): из сейва — «дни услуг станций» `[11]` хвоста игрока, в
//! новой игре 150.

use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::model::*;

fn rnd(x: f64) -> i64 {
    x.round_ties_even() as i64
}

impl World {
    /// Цена военной операции для корабля `sid` и плата за неудачу.
    pub fn war_op_price(&self, sid: ShipId) -> (i64, i64) {
        let huge = self.galaxy_money(crate::money::Size::Huge, 2) / 100 * 100;
        let last = self.ships.get(&sid).map_or(0, |s| s.ai.war_op_day);
        let days = if last == 0 {
            self.rules.balance.station_service.operation
        } else {
            f64::from(self.day.saturating_sub(last))
        };
        let m = self.rules.balance.station_service.initial
            - self.rules.balance.station_service.decrease
                * (days / self.rules.balance.station_service.operation).clamp(0.0, 1.0);
        let price = rnd(huge as f64 * m) / 100 * 100;
        let dec = self.galaxy_money(crate::money::Size::Small, 2) / 10 * 10;
        (price, dec)
    }

    /// Шаги раздела `WarOperation`.
    pub(super) fn war_op_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let pre = "FormRuins.WB.WarOperation.";
        let cont = self.lines("FormRuins.I_Continue");
        let menu = |w: &World| vec![w.section_line(0, &cont, Some(Sec::Menu))];
        let (price, dec) = self.war_op_price(sid);
        let money = i64::from(self.ships.get(&sid)?.ai.money);
        let (text, answers): (String, Vec<TalkLine>) = match sec {
            Sec::WarOp => {
                let ok = self.lines(&format!("{pre}PlayerOk"));
                let no = self.lines(&format!("{pre}PlayerNo"));
                let answers = vec![
                    self.section_line(0, &ok, (price <= money).then_some(Sec::WarOpYes)),
                    self.section_line(1, &no, Some(Sec::WarOpNo)),
                ];
                (self.lines(&format!("{pre}WB")), answers)
            }
            Sec::WarOpYes if price > money => return None,
            Sec::WarOpYes => (self.war_op_try(sid, price, dec), menu(self)),
            Sec::WarOpNo => (self.lines(&format!("{pre}WBAfterNo")), menu(self)),
            _ => return None,
        };
        let fill = |t: &str| {
            self.fill(sid, st, t)
                .replace("<DecMoney>", &super::number(dec))
                .replace("<Money>", &crate::talk::yellow(&price.to_string()))
        };
        Some(StationTalk {
            station: st,
            text: fill(&text),
            answers: answers
                .into_iter()
                .map(|mut l| {
                    l.text = fill(&l.text);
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

    /// Согласие: попытка создать группу. Удалась — деньги − цена, день заказа, отношения планет коалиции к
    /// игроку (малоки +25, люди, фэяне, гаальцы +15, пеленги +5), `WBAfterOk` + `WBAfterOkGood` с составом, звёздами
    /// сбора и цели, днём выступления; нет — деньги − плата за неудачу, `WBAfterOk` + `WBAfterOkBad`.
    fn war_op_try(&mut self, sid: ShipId, price: i64, dec: i64) -> String {
        let pre = "FormRuins.WB.WarOperation.";
        let head = self.lines(&format!("{pre}WBAfterOk"));
        let day = self.day;
        if !crate::ai::galaxy::order_operation(self) {
            if let Some(s) = self.ships.get_mut(&sid) {
                s.ai.money = (i64::from(s.ai.money) - dec).max(0) as u32;
            }
            return format!("{head}\n{}", self.lines(&format!("{pre}WBAfterOkBad")));
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.money = (i64::from(s.ai.money) - price).max(0) as u32;
            s.ai.war_op_day = day;
        }
        // Прибавка — обычным правилом планеты.
        let adds: Vec<(PlanetId, i32)> = self
            .planets
            .values()
            .filter_map(|p| match p.owner {
                0 => Some((p.id, self.rules.balance.station_service.first_race)),
                2..=4 => Some((p.id, self.rules.balance.station_service.other)),
                1 => Some((p.id, self.rules.balance.station_service.second_race)),
                _ => None,
            })
            .collect();
        for (pid, add) in adds {
            self.player_relation_add(pid, sid, add);
        }
        // Три массовых изменения по маскам владельцев — три события.
        self.reputation_event(2, self.rules.balance.station_service.first_race, 1);
        self.reputation_event(2, self.rules.balance.station_service.other, 28);
        self.reputation_event(2, self.rules.balance.station_service.second_race, 2);
        let Some(g) = self.ai.groups.last().cloned() else {
            return head;
        };
        let names: Vec<String> = g
            .ships
            .iter()
            .rev()
            .filter(|id| self.ships.contains_key(id))
            .map(|id| self.full_ship_name(*id))
            .collect();
        let star = |id: StarId| {
            self.stars
                .get(&id)
                .map_or((String::new(), String::new()), |s| {
                    let sector = self.lines(&format!("Constellations.Name.{}", s.ai.constellation));
                    (super::yellow(&s.name), super::yellow(&sector))
                })
        };
        let gather = g.route.first().map_or(0, |p| p.obj);
        let target = g.route.last().map_or(0, |p| p.obj);
        let when = g
            .route
            .get(2)
            .map_or(i64::from(day), |p| i64::from(p.wait_day));
        let ((sn, secn), (se, sece)) = (star(gather), star(target));
        let good = self
            .lines(&format!("{pre}WBAfterOkGood"))
            .replace("<Names>", &names.join("\n"))
            .replace("<StarNormal>", &sn)
            .replace("<SectorNormal>", &secn)
            .replace("<StarEnemy>", &se)
            .replace("<SectorEnemy>", &sece)
            .replace("<Date>", &crate::talk::yellow(&self.date_text(when)));
        format!("{head}\n{good}")
    }
}
