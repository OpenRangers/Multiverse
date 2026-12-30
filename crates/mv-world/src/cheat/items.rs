//! Коды корабля игрока и магазинов: предметы, корпус, навыки, болезни, награды, деньги. Новые
//! предметы — [`make`], правка своих — [`edit`].
//!
//! Условие проверяется до первой правки мира; код без условия выполнен всегда, даже если менять было нечего.
//!
//! `SKILL`, `MEDAL` и `NEXTRANK` с экрана корабля берут только цену — это развилка общей части, до действия.

mod edit;
mod fitness;
mod make;

use super::{Ctx, Did};
use crate::model::*;
use mv_core::cheat::Place;

/// `RANGERPOINTS` (п. 7): прибавка опыта; у кого свободного столько или больше, тому код молчит.
const RANGER_EXP: i64 = 1000;
/// `MONEY` (п. 13) и шаг `HUGEMONEY` (п. 21).
const MONEY: u32 = 10_000;
const MILLION: u64 = 1_000_000;
/// `EXPA` (п. 51).
const EXPA: i64 = 1_000_000;
/// `SKILL` (п. 32).
const TOP_SKILL: u8 = 6;
/// `PROGRAM` (п. 33).
const PROGRAMS: i32 = 100;
/// `ILLNESS`, `STIMULANT` (пп. 34, 35): прогресс и суток.
const HEALTH: (f64, i32) = (100.0, 365);
/// Записей каждого рода: болезни 1…12, стимуляторы 13…24.
const ILLS: usize = 12;
/// Владелец «пираты клана».
const OWNER_CLAN: i32 = 7;

impl World {
    /// `None` — код не из этой группы.
    pub(super) fn cheat_item(&mut self, word: &str, c: Ctx) -> Option<Did> {
        // Очки партия получает после действия, а достижений код не приносит: пока он идёт, партия уже «с читами».
        let points = self.ai.protection.cheat_points;
        if points == 0 {
            self.ai.protection.cheat_points = 1;
        }
        let did = self.item_code(word, c);
        self.ai.protection.cheat_points = points;
        did
    }

    fn item_code(&mut self, word: &str, c: Ctx) -> Option<Did> {
        let sid = c.sid;
        if !self.ships.contains_key(&sid) {
            return None;
        }
        let done = match word {
            "REPAIR" => self.cheat_repair(c),
            "RANGERPOINTS" => self.cheat_ranger_points(c),
            "NEXTRANK" => self.cheat_next_rank(sid),
            "COOLWEAPON" => self.cheat_cool_weapon(c),
            "LOWCOSTWEAPON" => self.cheat_low_cost_weapon(c),
            "BOMB" => self.cheat_bombs(c),
            "ARTEFACT" => self.cheat_artefact(c),
            "MONEY" => self.cheat_money(c, |m| m.saturating_add(MONEY)),
            "HUGEMONEY" => self.cheat_money(c, next_million),
            "PACKING" => self.cheat_packing(c),
            "SUPERHULL" => self.cheat_super_hull(c),
            "KLISSANITEM" => self.cheat_dominator_gun(c),
            "PELENGSURPRISE" => self.cheat_peleng_surprise(c),
            "GUN" => self.cheat_all_guns(sid),
            "VERTIX" => self.cheat_vertix(sid),
            "DEVICE" => self.cheat_devices(sid),
            "ARTS" => self.cheat_arts(sid),
            "MODULE" => self.cheat_modules(sid),
            "SKILL" => self.cheat_skills(c),
            "PROGRAM" => self.cheat_programs(sid),
            "ILLNESS" => self.cheat_health(sid, 0),
            "STIMULANT" => self.cheat_health(sid, ILLS),
            "IDEAL" => self.cheat_ideal_hull(sid),
            "MEDAL" => self.cheat_medals(sid),
            "HWEAPON" => self.cheat_heavy_guns(sid),
            "TENTM" => self.cheat_transmitters(sid),
            "ENCHARGE" => self.cheat_encharge(sid),
            "EXPA" => self.cheat_expa(sid),
            "MADEINCHINA" => self.cheat_no_maker(sid),
            "EXTRAONE" => self.cheat_extra_one(sid),
            "ROBOTFORCE" => self.cheat_robots(c),
            _ => return None,
        };
        Some(done.into())
    }

    /// «Космос» для корабля: и не у станции — пристыкованный тоже «в обычном космосе».
    fn cheat_flies(&self, c: Ctx) -> bool {
        self.cheat_space(c) && self.ships.get(&c.sid).is_some_and(|s| s.docked.is_none())
    }

    /// Игрок у станции вида `kind` ([`World::station_kind`]).
    fn cheat_at_station(&self, c: Ctx, kind: &str) -> bool {
        c.arcade.is_none()
            && (self.ships.get(&c.sid).and_then(|s| s.docked)).is_some_and(|d| {
                self.ships.get(&d).is_some_and(Ship::is_station) && self.station_kind(d) == kind
            })
    }

    /// Обитаемая планета, на которой стоит игрок.
    fn cheat_planet(&self, c: Ctx) -> Option<&Planet> {
        self.ships
            .get(&c.sid)
            .filter(|s| c.arcade.is_none() && !s.in_hyper())
            .and_then(|s| self.planets.get(&s.planet?))
            .filter(|p| p.has_market())
    }

    /// П. 7: в центре рейнджеров, не на экране корабля.
    fn cheat_ranger_points(&mut self, c: Ctx) -> bool {
        if c.call.place == Place::Ship || !self.cheat_at_station(c, "RC") {
            return false;
        }
        let Some(s) = (self.ships.get_mut(&c.sid)).filter(|s| s.ai.free_exp < RANGER_EXP) else {
            return false;
        };
        // Без деления на прежний опыт и мимо счётчиков рода, как опыт скрипта.
        // Места рейтинга прежние: их обновит приветствие центра, сутки или загрузка.
        crate::death::give_exp(0.0, s, RANGER_EXP, 0, true);
        true
    }

    /// П. 8: очки — ровно до порога; у звания 7 порога нет. Порог коалиции набран — «пора на военную базу», как после боя, клану тоже; о пиратском ранге сообщения нет.
    fn cheat_next_rank(&mut self, sid: ShipId) -> bool {
        let rank = &self.rules.balance.rank;
        let Some(s) = self.ships.get_mut(&sid) else {
            return true;
        };
        let clan = s.owner == OWNER_CLAN;
        let need = rank.need_points(s) > 0;
        rank.add_leader_points(s, u32::MAX);
        if clan {
            rank.add_pirate_points(s, u32::MAX);
        }
        if need {
            self.rank_ready_message(sid);
        }
        true
    }

    /// Пп. 13, 21: космос, планета — и необитаемая, — магазин товаров или снаряжения.
    fn cheat_money(&mut self, c: Ctx, to: impl Fn(u32) -> u32) -> bool {
        let here = (self.ships.get(&c.sid)).is_some_and(|s| match c.call.place {
            _ if c.arcade.is_some() => false,
            Place::System => self.cheat_flies(c),
            Place::Planet | Place::DeadPlanet => s.planet.is_some(),
            Place::Shop | Place::Market => s.planet.is_some() || s.docked.is_some(),
            _ => false,
        });
        let Some(s) = self.ships.get_mut(&c.sid).filter(|_| here) else {
            return false;
        };
        s.ai.money = to(s.ai.money);
        // Богатство — сразу.
        self.refresh_without_slots(c.sid);
        true
    }

    /// П. 32: осматриваемый корабль, нет его — игрок. Корабль другого игрока партии — не его дело.
    fn cheat_skills(&mut self, c: Ctx) -> bool {
        let seen = (c.call.ship).filter(|id| self.ships.contains_key(id));
        let id = seen.unwrap_or(c.sid);
        if id != c.sid && (self.ships.get(&id)).is_some_and(|s| self.is_player_ship(s)) {
            return false;
        }
        let Some(s) = self.ships.get_mut(&id) else {
            return false;
        };
        s.ai.skills = [TOP_SKILL; 6];
        self.refresh_without_slots(id);
        true
    }

    /// П. 33: ровно столько каждой — больший запас уменьшится.
    fn cheat_programs(&mut self, sid: ShipId) -> bool {
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.programs.fill(PROGRAMS);
        }
        true
    }

    /// Пп. 34, 35: двенадцать записей с `first` — прогресс и дни; «применений» не прибавляется.
    fn cheat_health(&mut self, sid: ShipId, first: usize) -> bool {
        let day = self.day as i32;
        if let Some(s) = self.ships.get_mut(&sid) {
            let n = s.gear.health.len().max(2 * ILLS);
            s.gear.health.resize(n, 0.0);
            s.gear.health[first..first + ILLS].fill(HEALTH.0);
            s.ai.health.fill();
            for d in &mut s.ai.health.days[first..first + ILLS] {
                (d[0], d[1]) = (day, day.saturating_add(HEALTH.1));
            }
        }
        self.refresh_without_slots(sid);
        true
    }

    /// П. 38: наград всего — `Reward.Count`.
    fn cheat_medals(&mut self, sid: ShipId) -> bool {
        let count = (self.lines_opt("Reward.Count"))
            .and_then(|v| v.trim().parse::<u8>().ok())
            .unwrap_or(0);
        if let Some(s) = self.ships.get_mut(&sid) {
            for n in 0..count {
                if !s.ai.rewards.contains(&n) {
                    crate::rewards::push_reward(s, n);
                }
            }
        }
        true
    }

    /// П. 51: только свободный опыт, «всего» прежний.
    fn cheat_expa(&mut self, sid: ShipId) -> bool {
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.free_exp = s.ai.free_exp.saturating_add(EXPA);
        }
        true
    }
}

/// `HUGEMONEY`: до следующего круглого миллиона; дальше `u32` денег не бывает.
fn next_million(money: u32) -> u32 {
    let up = (u64::from(money) / MILLION + 1) * MILLION;
    u32::try_from(up).unwrap_or(u32::MAX)
}
