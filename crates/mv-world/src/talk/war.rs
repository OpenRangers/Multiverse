//! Военная база: ход войны.
//!
//! Допущения: «все серии доминаторов разбиты» — у всех трёх серий есть день завершения, «итог
//! пиратов» — вид победы пиратов.

use crate::ai::view::{SIDE_COALITION, SIDE_DOMINATORS, SIDE_PIRATES};
use crate::model::*;

/// Созвездие, где ход войны не ищет вражескую звезду.
const HIDDEN_SECTOR: u32 = 20;

impl World {
    /// Доли звёзд коалиции, доминаторов и пиратов: `Round(звёзд стороны / всех звёзд · 100)`.
    pub fn war_shares(&self) -> [i64; 3] {
        let all = self.stars.len().max(1) as f64;
        [SIDE_COALITION, SIDE_DOMINATORS, SIDE_PIRATES].map(|side| {
            let n = self
                .stars
                .values()
                .filter(|s| s.ai.control[0] == side)
                .count();
            (n as f64 / all * 100.0).round_ties_even() as i64
        })
    }

    /// Ближайшая к звезде `from` звезда под доминаторами или пиратами, не в созвездии 20; при равенстве — с
    /// меньшим id.
    fn nearest_enemy_star(&self, from: StarId) -> Option<StarId> {
        let o = self.stars.get(&from)?;
        self.stars
            .values()
            .filter(|s| {
                matches!(s.ai.control[0], SIDE_DOMINATORS | SIDE_PIRATES)
                    && s.ai.constellation != HIDDEN_SECTOR
            })
            .map(|s| (s.id, (s.x - o.x).hypot(s.y - o.y)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    /// Текст «о ходе военных действий» военной базы для корабля `sid`: подблок по долям доминаторов и пиратов,
    /// строка по доле коалиции; без вражеской звезды — «100 %» по итогам войны. `<WB>` и `<Player>` подставляет
    /// разговор станции.
    pub(super) fn war_report(&self, sid: ShipId) -> String {
        let [pk, pd, pp] = self.war_shares();
        let from = self.ships.get(&sid).map_or(0, |s| s.star);
        let enemy = self.nearest_enemy_star(from);
        let turn = |i: usize| self.ai.boss_turns.get(i).copied().unwrap_or(0);
        let (block, line) = match enemy {
            None => {
                let series_done = (8..=10).all(|i| turn(i) != 0);
                let pirates3 = turn(12) == 3;
                let block = match (series_done, pirates3) {
                    (true, false) => "PiratesOnly",
                    (false, true) => "KlingOnly",
                    _ => "KlingAndPirates",
                };
                (block, "WBAnswerWeControl100Percent")
            }
            Some(_) => {
                let block = if pd > self.rules.balance.desk.ratio * pp {
                    "KlingOnly"
                } else if self.rules.balance.desk.ratio * pd < pp {
                    "PiratesOnly"
                } else {
                    "KlingAndPirates"
                };
                let line = match pk {
                    ..=9 => "WBAnswerWeControlMore00Percent",
                    10..=22 => "WBAnswerWeControlMore10Percent",
                    23..=35 => "WBAnswerWeControlMore30Percent",
                    36..=59 => "WBAnswerWeControlMore50Percent",
                    60..=89 => "WBAnswerWeControlMore70Percent",
                    90..=99 => "WBAnswerWeControlMore90Percent",
                    _ => "WBAnswerWeControl100Percent",
                };
                (block, line)
            }
        };
        let (star, sector) = enemy
            .and_then(|id| self.stars.get(&id))
            .map(|s| {
                let sector = self.lines(&format!("Constellations.Name.{}", s.ai.constellation));
                (s.name.clone(), sector)
            })
            .unwrap_or_default();
        self.lines(&format!(
            "FormRuins.WB.WarWithKlingAndPirates.{block}.{line}"
        ))
        .replace("<Percent>", &crate::talk::yellow(&pk.to_string()))
        .replace("<DominatorsPercent>", &super::number(pd))
        .replace("<PiratesPercent>", &super::number(pp))
        .replace("<Star>", &super::yellow(&star))
        .replace("<Sector>", &super::yellow(&sector))
    }
}
