//! Новогодний микромодуль: 31 декабря один из центров рейнджеров дарит каждому игроку модуль —
//! на его склад у этого центра. Тяг генератора нет, всё считается от зёрен.
//!
//! В партии: центр у всех один, место в рейтинге, звание и раса владельца — свои.

use crate::econ::{rd, remap};
use crate::model::*;
use crate::shipcmd::Place;

/// Станция вида 6 — центр рейнджеров.
const RANGER_CENTER: i32 = 6;

/// Число дня, месяц и год суток `day`: сутки 301 — 1 января 3300.
pub(crate) fn date_of(day: i64) -> (i64, i64, i64) {
    let z = day - 301 + crate::talk::bank::days_from_civil(3300, 1, 1);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (d, m, yoe + era * 400 + i64::from(m <= 2))
}

/// Нижняя граница приоритета подарка: каждое слагаемое округляется отдельно; `place` — место из `rangers`.
pub(crate) fn gift_floor(
    year: i64,
    (place, rangers): (usize, usize),
    rank: u8,
    tech: i32,
    seed: u32,
) -> i32 {
    let noise = (seed % 21) as i32 - 10;
    let floor = 70
        - rd(remap(year as f64, 3301.0, 3311.0, 0.0, 10.0))
        - rd(remap(place as f64, 1.0, rangers as f64, 10.0, 0.0))
        - rd(remap(f64::from(rank), 0.0, 7.0, 0.0, 10.0))
        - rd(remap(f64::from(tech), 2.0, 7.0, 0.0, 20.0))
        + noise;
    floor.clamp(1, 100)
}

impl World {
    /// Шаг суток Б2: подарок, если сегодня 31 декабря.
    pub(crate) fn new_year_day(&mut self) {
        let (d, m, year) = date_of(i64::from(self.day));
        if self.day <= 300 || (d, m) != (31, 12) {
            return;
        }
        let galaxy = self.ai.seed as u32;
        // Число центров — по счёту на начало суток, а выбор — среди живых: центр погиб за сутки — подарка нет.
        let count = self.ship_total(RANGER_CENTER as u8) as u32;
        if count == 0 {
            return;
        }
        let stars: Vec<_> = if self.ai.star_order.is_empty() {
            self.stars.keys().copied().collect()
        } else {
            self.ai.star_order.clone()
        };
        let k = galaxy.wrapping_add(self.day) % count;
        let Some((star, st)) = stars
            .into_iter()
            .flat_map(|id| self.ships.listed(id))
            .filter(|s| s.is_station() && s.ship_type == RANGER_CENTER)
            .nth(k as usize)
            .map(|s| (s.star, s.id))
        else {
            return;
        };
        let station = self.ships[&st].seed;
        let tech = crate::shopdata::tech_level(self);
        let players: Vec<ShipId> = (self.ships.values())
            .filter(|s| self.is_player_ship(s))
            .map(|s| s.id)
            .collect();
        for id in players {
            let (name, rank, race) = {
                let s = &self.ships[&id];
                (s.name.clone(), s.ai.rank, s.race.clamp(0, 4) as u8)
            };
            let floor = gift_floor(
                year,
                self.last_rating(id),
                rank,
                tech,
                galaxy.wrapping_add(station),
            );
            let Some(pos) = crate::shopdata::pick_module_by_with(
                &self.rules.balance.stock,
                &self.rules.shop.modules,
                galaxy.wrapping_add(station).wrapping_add(self.day),
                floor,
                100,
                |m| self.station_module_ok(st, m),
            ) else {
                continue;
            };
            let it = self.module_item(pos, race);
            let subs = [
                ("Player", name),
                ("RCName", self.full_ship_name(st)),
                ("Star", self.star_name(star)),
                ("Year", (year + 1).to_string()),
                ("Item", self.item_name(&it)),
            ];
            self.galaxy_event(
                "PlayerReceivesMMOnNewYear",
                vec![it.id as i32, pos as i32],
                Vec::new(),
            );
            self.store(id, Place { kind: 1, id: st }, it);
            let text = self.news_text_z(
                "GalaxyNews.RC.NewYear",
                galaxy.wrapping_mul(self.day / 10),
                &subs,
            );
            self.upsert_message(id, "", 0, self.day as i32, text);
        }
        self.sort_storage();
    }
}
