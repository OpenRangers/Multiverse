//! Пиратская база: «Я слышал, у вас есть камуфляжное устройство» — покупка зарядов маскировки трёх серий доминаторов.
//!
//! Цена: база `max(1000, «большие деньги» владельца станции)`; серии 0 / 1 / 2 (Blazer, Keller,
//! Terron) — `с = база × 1,2 / 1,1 / 1,3`; цена серии `Round(с + заряды серии · с · 0,1)`. Текст `PBAsk` со списком
//! `<List>` — по строке `PlayerOk` на серию (`<Series>` — `ShipType.Dominator.<серия>.0`, `<Cost>`); ответы `PlayerOk`
//! на серию — серые при нехватке денег — и `PlayerNo` → `PBAfterNo` (коалиция разгромлена — `PBAfterNoAlt`). Согласие:
//! заряды серии +1, деньги := `max(0, деньги − цена)`, `PBAfterOk`.
//!
//! Включение и выключение — [`World::set_chameleon`]: серия — заряд −1,
//! серия и облик (вид доминатора, ближайший по размеру корпуса, [`chameleon_kind`]), включено; выключение — снято.
//! Облик пишется только при выборе серии и при смене корпуса под маскировкой ([`World::chameleon_relook`]); при
//! загрузке — из записи.
//!
//! Звук покупки `Sound.Sell` — клиенту с ответом ([`crate::Player::talk_sound`], протокол 115).
//!
//! Строки списка «между чертами» — по строке с `- ` (как ответы). Действие маскировки в бою — `cloak.rs`. Размер корпуса нового доминатора — та же таблица вилок, `I[мин, макс] · к` (`dom_kit.rs`).

use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::cmd::Reject;
use crate::model::*;
use crate::money::Size;
use crate::speed::round_even;

/// Серии маскировки 0…2 (`ShipType.Dominator.<серия>`).
pub(crate) const SERIES: [&str; 3] = ["Blazer", "Keller", "Terron"];

/// Середины вилок размера корпуса доминаторов видов 1…7 — `(мин + макс) div 2` постоянной таблицы игры: 900…1400, 700…900, 500…700, 350…500, 250…350, 1250…2000, 150…250. Вид 0 (босс) не участвует.
const KIND_MID: [i64; 7] = [1150, 800, 600, 425, 300, 1625, 200];

/// Облик маскировки: `р = Round(размер корпуса / к)`, `к = Items.Hull.AverageSize /
/// 500`; перебор видов 1…7 — вид с наименьшим `|середина − р|`, при равенстве
/// остаётся меньший номер.
pub fn chameleon_kind(s: &Ship, hull_avg: f64) -> u8 {
    let size = s
        .gear
        .equipment
        .iter()
        .find(|i| i.kind == crate::speed::HULL)
        .map_or(0.0, |h| f64::from(h.size));
    let k = if hull_avg > 0.0 {
        hull_avg / 500.0
    } else {
        1.0
    };
    let r = round_even(size / k) as i64;
    let mut best = (1u8, i64::MAX);
    for (i, mid) in KIND_MID.iter().enumerate() {
        let d = (mid - r).abs();
        if d < best.1 {
            best = (i as u8 + 1, d);
        }
    }
    best.0
}

impl World {
    /// Маскировка игрока корабля `sid`: `None` — выключить, `Some(с)` — серия `с` (заряд −1,
    /// облик по корпусу, включено). Условия окна: не в гипере, маскировка не от скрипта; серия — с зарядами,
    /// выключение — при включённой.
    pub(crate) fn set_chameleon(&mut self, sid: ShipId, series: Option<u8>) -> Result<(), Reject> {
        if self.station_screen(sid).is_some() {
            return Err(Reject::NoSlot);
        }
        if self.module_waits(sid, sid) {
            return Err(Reject::InHyper);
        }
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        if s.hyper {
            return Err(Reject::InHyper);
        }
        if s.look.script_chameleon {
            return Err(Reject::NotNeeded);
        }
        match series {
            None if s.look.chameleon => {
                s.look.chameleon = false;
                s.look.drawn_mask = None;
                let star = s.star;
                self.assign_targets_where(star, true, |w, x| {
                    matches!(
                        x.look.label,
                        crate::ai::view::LABEL_RANGER
                            | crate::ai::view::LABEL_TRANSPORT
                            | crate::ai::view::LABEL_MILITARY
                    ) && !w.under_script(x)
                });
            }
            None => return Err(Reject::NotNeeded),
            Some(c) => {
                let c = usize::from(c);
                if c >= SERIES.len() || s.ai.chameleon_charges[c] <= 0 {
                    return Err(Reject::NotNeeded);
                }
                s.ai.chameleon_charges[c] -= 1;
                s.look.chameleon = true;
                s.look.chameleon_series = c as u8;
                s.look.chameleon_kind = chameleon_kind(s, self.rules.hull_average_size);
                s.look.drawn_mask = None;
            }
        }
        Ok(())
    }

    /// Смена корпуса под маскировкой — облик заново.
    pub(crate) fn chameleon_relook(&mut self, sid: ShipId) {
        let avg = self.rules.hull_average_size;
        if let Some(s) = self.ships.get_mut(&sid) {
            s.look.drawn_mask = None;
            if s.look.chameleon {
                s.look.chameleon_kind = chameleon_kind(s, avg);
            }
        }
    }

    /// Цены заряда серий 0…2 у станции `st` для игрока `sid`: база по владельцу станции (нет станции — пираты).
    /// Итог каждого действия — `f32`.
    pub fn chameleon_prices(&self, sid: ShipId, st: ShipId) -> [i64; 3] {
        let owner = self
            .ships
            .get(&st)
            .map_or(7, |s| u8::try_from(s.owner).unwrap_or(7));
        let base = self
            .galaxy_money(Size::Big, owner)
            .max(self.rules.balance.station_service.min_price) as f64;
        let charges = self
            .ships
            .get(&sid)
            .map_or([0; 3], |s| s.ai.chameleon_charges);
        std::array::from_fn(|i| {
            let r = |x: f64| f64::from(x as f32);
            let c = r(base
                * [
                    self.rules.balance.station_service.blazer,
                    self.rules.balance.station_service.keller,
                    self.rules.balance.station_service.terron,
                ][i]);
            let extra = self.rules.balance.station_service.extra;
            round_even(r(c + r(r(f64::from(charges[i]) * c) * extra))) as i64
        })
    }

    /// Шаги раздела `Chameleon`: цены, покупка заряда серии, «нет».
    pub(super) fn chameleon_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let pre = "FormRuins.PB.Chameleon.";
        let prices = self.chameleon_prices(sid, st);
        let money = i64::from(self.ships.get(&sid)?.ai.money);
        let cont = self.lines("FormRuins.I_Continue");
        let ok_line = |w: &World, i: usize| {
            w.lines(&format!("{pre}PlayerOk"))
                .replace(
                    "<Series>",
                    &super::yellow(&w.lines(&format!("ShipType.Dominator.{}.0", SERIES[i]))),
                )
                .replace("<Cost>", &super::number(prices[i]))
        };
        let (text, answers): (String, Vec<TalkLine>) = match sec {
            Sec::Cham => {
                // Три строки между чертами из 23 дефисов, без «- ».
                let bar = "-".repeat(23);
                let rows: String = (0..3).map(|i| ok_line(self, i) + "\r\n").collect();
                let t = self
                    .lines(&format!("{pre}PBAsk"))
                    .replace("<List>", &format!("{bar}\r\n{rows}{bar}"));
                let mut answers: Vec<TalkLine> = (0..3)
                    .map(|i| {
                        let act = (prices[i] <= money).then_some(Sec::ChamBuy(i));
                        self.section_line(i as u32, &ok_line(self, i), act)
                    })
                    .collect();
                let no = self.lines(&format!("{pre}PlayerNo"));
                answers.push(self.section_line(3, &no, Some(Sec::ChamNo)));
                (t, answers)
            }
            Sec::ChamBuy(i) => {
                let i = (*i).min(2);
                if prices[i] > money {
                    return None;
                }
                let s = self.ships.get_mut(&sid)?;
                s.ai.chameleon_charges[i] = s.ai.chameleon_charges[i].saturating_add(1);
                s.ai.money = (money - prices[i]).clamp(0, i64::from(u32::MAX)) as u32;
                self.station_sound(sid, "Sound.Sell");
                (
                    self.lines(&format!("{pre}PBAfterOk")),
                    vec![self.section_line(0, &cont, Some(Sec::Menu))],
                )
            }
            Sec::ChamNo => {
                let lost = self.ai.boss_turns.get(13).copied().unwrap_or(0) != 0;
                let key = if lost { "PBAfterNoAlt" } else { "PBAfterNo" };
                (
                    self.lines(&format!("{pre}{key}")),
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
