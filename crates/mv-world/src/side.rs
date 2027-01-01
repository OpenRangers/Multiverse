//! Смена стороны звезды: захват доминаторами
//! и пиратами, освобождение коалицией, итоги войны, срок тюрьмы и награды за освобождение в конце
//! суток звезды. Решение, кто берёт звезду, — `battle.rs`.
//!
//! Пересчёт:
//! - проверка в конце суток и при переносе гибелей в мир (`World::death_recount`);
//! - для каждого участника приказ сесть на церемонию зависит от его автопилота;
//! - «убивал» — счётчик побед в текущей системе (`system_wins`) больше 0;
//! - серия доминаторов звезды (`control[2]`) при захвате не меняется (так и в игре, «Уточнения» п. 4): её пересчитывает
//!   шаг показателей звезды (`battle.rs`).

use crate::ai::rng::ShipRng;
use crate::ai::view::{
    LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT, OWNER_DOMINATORS, OWNER_PIRATES,
    SIDE_COALITION, SIDE_DOMINATORS, SIDE_PIRATES,
};
use crate::econ::OWNER_EMPTY;
use crate::model::*;

/// Место стороны в итогах войны.
fn war_index(side: u8) -> usize {
    match side {
        SIDE_DOMINATORS => 0,
        SIDE_PIRATES => 1,
        _ => 2,
    }
}

/// Итоги войны при смене стороны: победителю `+1`, если счёт был ≥ −1, иначе счёт делится
/// пополам к нулю; проигравшему `−1`, если счёт был ≤ 1, иначе пополам.
pub fn war_score(x: i32, win: bool) -> i32 {
    war_score_with(&Default::default(), x, win)
}
fn war_score_with(rules: &crate::balance::Balance, x: i32, win: bool) -> i32 {
    match win {
        true if x >= -1 => x + 1,
        false if x <= 1 => x - 1,
        _ => x / rules.success.war_div,
    }
}

/// «Обычный» корабль для наград: рейнджер (и игрок), транспорт, пират, военный.
fn ordinary(w: &World, s: &Ship) -> bool {
    w.is_player_ship(s)
        || matches!(
            s.look.label,
            LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE | LABEL_MILITARY
        )
}

impl World {
    /// Обитаемые планеты звезды по её списку (владелец не «необитаемая»).
    fn inhabited(&self, star: StarId) -> Vec<PlanetId> {
        self.stars.get(&star).map_or_else(Vec::new, |st| {
            st.planets
                .iter()
                .copied()
                .filter(|p| self.planets.get(p).is_some_and(|x| x.owner != OWNER_EMPTY))
                .collect()
        })
    }

    /// Звезду берёт сторона `to`: планеты меняют владельца, новость захвата доминаторами, итоги войны,
    /// прежняя сторона := нынешняя, сторона := `to`, бой 0; при пиратах и коалиции — награды ждут (если в звезде нет
    /// главной пиратской планеты) и тюрьма своих в звезде кончается. Обитаемых планет нет — ничего не меняется, возвращается `false`.
    pub(crate) fn change_side(&mut self, star: StarId, to: u8) -> bool {
        let planets = self.inhabited(star);
        let Some(from) = self.stars.get(&star).map(|st| st.ai.control[0]) else {
            return false;
        };
        if planets.is_empty() {
            return false;
        }
        let tech = crate::shopdata::tech_level(self);
        for pid in &planets {
            let Some(p) = self.planets.get_mut(pid) else {
                continue;
            };
            match to {
                SIDE_DOMINATORS => p.owner = OWNER_DOMINATORS,
                SIDE_PIRATES => {
                    p.owner = OWNER_PIRATES;
                    p.econ.government = 0;
                }
                _ => {
                    // Правительство бывшей пиратской планеты — `S(0, 4)` от состояния её генератора без сдвига.
                    if p.owner == OWNER_PIRATES {
                        p.econ.government = (p.ai.rng % 5) as u8;
                    }
                    p.owner = p.race;
                    let lv = (tech - self.rules.balance.success.tech_loss)
                        .clamp(0, i32::from(u8::MAX)) as u8;
                    p.econ.inventions[7] = p.econ.inventions[7].max(lv);
                }
            }
            if to == SIDE_PIRATES {
                self.garrison.remove(pid);
                // Список военных планеты очищен: уцелевшие в других звёздах остаются с прежней родной вне списка.
                self.military_order.remove(pid);
            }
        }
        if to == SIDE_PIRATES {
            for s in (self.ships.values()).filter(|s| s.look.label == LABEL_MILITARY) {
                if planets.contains(&s.ai.home) {
                    self.disowned.insert(s.id, s.ai.home);
                }
            }
        }
        // Игрок на захваченной доминаторами планете погибает: экран гибели с текстом `LossInPlanet`, `<Planet>` — эта планета.
        if to == SIDE_DOMINATORS {
            let landed: Vec<(ShipId, String, Vec<String>)> = self
                .players
                .values()
                .filter_map(|p| {
                    let s = self.ships.get(&p.ship)?;
                    let pid = s.planet.filter(|x| planets.contains(x))?;
                    let pl = self.planets.get(&pid)?;
                    let star = self
                        .stars
                        .get(&pl.star)
                        .map(|st| st.ai.faction_name.clone());
                    let factions = vec![pl.ai.faction_name.clone(), star.unwrap_or_default()];
                    Some((s.id, pl.name.clone(), factions))
                })
                .collect();
            for (id, name, factions) in landed {
                if let Some(s) = self.ships.get_mut(&id) {
                    s.ai.death_cause = crate::aidata::DEATH_PLANET;
                }
                self.player_death(id);
                for p in self.players.values_mut().filter(|p| p.ship == id) {
                    p.death_planet = name.clone();
                    p.death_factions = factions.clone();
                }
            }
        }
        if to == SIDE_DOMINATORS && !self.coalition_beaten() {
            let (kind, key) = if from == SIDE_PIRATES {
                (34, "GalaxyNews.Globals.KlingTakeSystemFromPirateClan")
            } else {
                (33, "GalaxyNews.Globals.KlingTakeSystemFromNormals")
            };
            let seed = self.stars.get(&star).map_or(0, |s| s.seed);
            let off = (self.day as i32 / 10).wrapping_mul(seed);
            let subs = [
                ("Star", self.star_name(star)),
                ("Sector", self.sector_name(star)),
            ];
            self.galaxy_news(kind, key, off, &subs, true);
        }
        for (side, win) in [(from, false), (to, true)] {
            let x = &mut self.ai.war[war_index(side)];
            *x = war_score_with(&self.rules.balance, *x, win);
        }
        let main = planets
            .iter()
            .any(|p| self.planets.get(p).is_some_and(|x| x.ai.main_pirate));
        if let Some(st) = self.stars.get_mut(&star) {
            st.ai.control[1] = from;
            st.ai.control[0] = to;
            st.ai.battle = false;
            // Награды относятся к последней смене стороны. Повторный захват доминаторами снимает ожидание.
            st.ai.rewards_pending = matches!(to, SIDE_COALITION | SIDE_PIRATES) && !main;
        }
        self.side_achievements(star, to);
        // Срок тюрьмы := 0: при пиратах — пиратам звезды, при коалиции — рейнджерам NPC; кроме кораблей под
        // управлением скрипта: привязка с «обычным ИИ» не мешает, замок без привязки — мешает.
        let free: Vec<ShipId> = self
            .ships
            .in_star(star)
            .filter(|s| s.ai.prison > 0)
            .filter(|s| !self.under_script(s))
            .filter(|s| match to {
                SIDE_PIRATES => s.look.label == LABEL_PIRATE,
                SIDE_COALITION => s.look.label == LABEL_RANGER && !self.is_player_ship(s),
                _ => false,
            })
            .map(|s| s.id)
            .collect();
        for id in free {
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.prison = 0;
            }
        }
        true
    }

    /// Скриптовый пересчёт стороны: `StarCustomFaction(звезда, "")`. Счёт по
    /// положениям кораблей «кто считается» без поправок; обнуление счётчиков побед в системе у рейнджеров, транспортов,
    /// пиратов и военных звезды; решение — первая подошедшая ветка; сторона и прежняя — одна; планеты и бой. Без
    /// новостей, итогов войны и наград. Без игрока — ничего. Ожидающая церемония и вклад снимаются вместе со счётчиками.
    pub(crate) fn script_side(&mut self, star: StarId) {
        if !self.ships.values().any(|s| self.is_player_ship(s)) {
            return;
        }
        let mut n = [0u32; 10];
        let mut weight = [0u32; 3];
        let mut reset = Vec::new();
        for s in self.ships.in_star(star) {
            if matches!(
                s.look.label,
                LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE | LABEL_MILITARY
            ) || self.is_player_ship(s)
            {
                reset.push(s.id);
            }
            if !self.counted(s) {
                continue;
            }
            let st = usize::from(s.ai.standing.min(9));
            n[st] += 1;
            // Доминатор под программой в силах серии звезды не считается.
            if st == 0
                && crate::dom_program::program_on(s).is_none()
                && let Some(c) = crate::combat::dom_series(s)
            {
                let mut w = 1;
                if s.look.dominator.is_some_and(|d| d.0 == 6) {
                    w += self.rules.balance.success.weight;
                }
                if self.ai.bosses.contains(&s.id) {
                    w += self.rules.balance.success.boss;
                }
                weight[usize::from(c.min(2))] += w;
            }
        }
        for id in reset {
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.system_wins = [0; 4];
                // Вместе с ожидающей церемонией и вкладом.
                s.ai.ceremony = (0, 0);
            }
        }
        let (d, k_big, k, nn, p, p_big) = (n[0], n[2] + n[3], n[4], n[5], n[6], n[7] + n[8]);
        let side = if d > k_big + p_big + k + p + nn {
            SIDE_DOMINATORS
        } else if self.coalition_beaten() {
            SIDE_PIRATES
        } else if self.pirates_won_3() {
            SIDE_COALITION
        } else if k_big != p_big {
            if k_big > p_big {
                SIDE_COALITION
            } else {
                SIDE_PIRATES
            }
        } else if k != p {
            if k > p { SIDE_COALITION } else { SIDE_PIRATES }
        } else {
            SIDE_COALITION
        };
        let battle = match side {
            SIDE_DOMINATORS => k_big + p_big + k + p + nn > 0,
            SIDE_COALITION => p_big + d > 0,
            _ => k_big + d > 0,
        };
        // Серия по весам: Блазер, если не меньше обоих; иначе Террон, если не меньше обоих; иначе Келлер.
        let series = if weight[0] >= weight[2].max(weight[1]) {
            0
        } else if weight[2] >= weight[0].max(weight[1]) {
            2
        } else {
            1
        };
        let planets = self.inhabited(star);
        for pid in &planets {
            if let Some(p) = self.planets.get_mut(pid) {
                p.owner = match side {
                    SIDE_DOMINATORS => OWNER_DOMINATORS,
                    SIDE_PIRATES => OWNER_PIRATES,
                    _ => p.race,
                };
            }
        }
        let was = self.stars.get(&star).map(|s| s.ai.control[0]);
        if let Some(st) = self.stars.get_mut(&star) {
            st.ai.control[0] = side;
            st.ai.control[1] = side;
            st.ai.battle = battle;
            if side == SIDE_DOMINATORS {
                st.ai.control[2] = series;
            }
        }
        if was != Some(side) {
            self.side_achievements(star, side);
        }
        let free: Vec<ShipId> = self
            .ships
            .in_star(star)
            .filter(|s| s.ai.prison > 0)
            .filter(|s| !self.under_script(s))
            .filter(|s| match side {
                SIDE_PIRATES => s.look.label == LABEL_PIRATE,
                SIDE_COALITION => s.look.label == LABEL_RANGER && !self.is_player_ship(s),
                _ => false,
            })
            .map(|s| s.id)
            .collect();
        for id in free {
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.prison = 0;
            }
        }
    }

    /// Достижения мира при переходе звезды `star` к стороне `to`: звезда Террона при создании
    /// галактики ([`crate::aidata::AiWorld::piece_star`]) — к пиратам или коалиции: `PIECECREATOR`; все звёзды под
    /// пиратами — `PIRATESYSTEMS`.
    fn side_achievements(&mut self, star: StarId, to: u8) {
        if star != 0 && star == self.ai.piece_star && matches!(to, SIDE_PIRATES | SIDE_COALITION) {
            self.ach_world("PIECECREATOR");
        }
        if to == SIDE_PIRATES && self.stars.values().all(|s| s.ai.control[0] == SIDE_PIRATES) {
            self.ach_world("PIRATESYSTEMS");
        }
    }

    /// Награды за освобождение: в конце суток звезды, после суток её планет, если они ждут. Корабли звезды —
    /// по списку; подошедшему — счётчики побед в системе 0, очки (коалиции +30 или пиратские +16), опыт `I[250, 500]`
    /// генератора галактики, отношения, абсолютная посадка на планету церемонии (первую обитаемую) у корабля в
    /// космосе при управлении ИИ или включённом автопилоте игрока. Затем новость 29/30 (коалиция) или 31/32 (пираты: была доминаторской / коалиционной), если
    /// коалиция не разгромлена.
    pub(crate) fn liberation_rewards(&mut self, star: StarId) {
        if !self.stars.get(&star).is_some_and(|s| s.ai.rewards_pending)
            || !self.ships.values().any(|s| self.is_player_ship(s))
        {
            return;
        }
        let st = self.stars.get_mut(&star).unwrap();
        st.ai.rewards_pending = false;
        st.ai.rewards_day = self.day as i32;
        let (side, prev) = (st.ai.control[0], st.ai.control[1]);
        let planets = self.inhabited(star);
        let ceremony = planets.first().copied();
        let coalition_planets: Vec<PlanetId> = planets
            .iter()
            .copied()
            .filter(|p| {
                self.planets
                    .get(p)
                    .is_some_and(|x| (0..=4).contains(&x.owner))
            })
            .collect();
        let main_pirate: Option<PlanetId> = self
            .planets
            .values()
            .find(|p| p.ai.main_pirate)
            .map(|p| p.id);
        let mut ids: Vec<(u32, ShipId)> = self
            .ships
            .in_star(star)
            .filter(|s| ordinary(self, s))
            .map(|s| (s.list_pos, s.id))
            .collect();
        ids.sort_unstable();
        let mut g = ShipRng(self.ai.rng);
        for (_, id) in ids {
            // Право на церемонию стирается у каждого корабля звезды перед проверкой, у подошедшего тут же ставится
            // новое; вклад не подошедшего не трогается.
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.ceremony.0 = 0;
            }
            let Some(s) = self.ships.get(&id) else {
                continue;
            };
            let wins = s.ai.system_wins;
            // Смотрится владелец корабля, а не вид: рейнджер и игрок клана — за пиратов, независимый пират — за коалицию.
            let pirate = s.owner == OWNER_PIRATES;
            let ok = if side == SIDE_COALITION {
                (wins[0] > 0 && prev == SIDE_DOMINATORS)
                    || (wins[1] > 0 && prev == SIDE_PIRATES && !pirate)
            } else {
                (wins[0] > 0 && prev == SIDE_DOMINATORS)
                    || (wins[2] > 0 && prev == SIDE_COALITION && pirate)
            };
            let player = self.is_player_ship(s);
            let total = s.ai.wins;
            let enemies = if side == SIDE_COALITION {
                total[1]
            } else {
                total[5]
            };
            let veteran = !player
                && s.ai.no_player_days > 1
                && i64::from(total[2]) + i64::from(enemies) > i64::from(total[3]);
            if !ok && !veteran {
                continue;
            }
            let in_space = s.planet.is_none() && s.docked.is_none() && !s.hyper;
            let autoland = !player
                || s.player
                    .and_then(|p| self.players.get(&p))
                    .is_some_and(|p| p.autopilot);
            let ranger = self
                .ai
                .ranger_ids
                .iter()
                .position(|r| *r == id)
                .filter(|_| s.look.label == LABEL_RANGER || player);
            let [lo, hi] = self.rules.balance.rank.liberation_exp;
            let exp = i64::from(g.int(lo, hi));
            // Вклад — убитые корабли прежней стороны; планета церемонии — первая обитаемая.
            let stake = i32::from(match prev {
                SIDE_DOMINATORS => wins[0],
                SIDE_PIRATES => wins[1],
                _ => wins[2],
            });
            let mut ready = false;
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.wins[3] = s.ai.wins[3].saturating_add(1);
                s.ai.ceremony = (ceremony.unwrap_or(0), stake);
                s.ai.system_wins = [0; 4];
                s.ai.exp += exp;
                s.ai.free_exp += exp;
                if side == SIDE_COALITION && s.owner != OWNER_PIRATES {
                    ready = self
                        .rules
                        .balance
                        .rank
                        .add_rank_points(s, self.rules.balance.rank.liberation_points);
                } else {
                    // Как всякая прибавка — не выше порога звания.
                    self.rules
                        .balance
                        .rank
                        .add_pirate_points(s, self.rules.balance.rank.liberation_pirate);
                }
            }
            if player && side == SIDE_COALITION {
                self.ai.events.push(crate::aidata::GalaxyEvent {
                    kind: "PlayerLiberatesSystem".into(),
                    day: self.day as i32,
                    data: vec![
                        star as i32,
                        i32::from(side),
                        i32::from(prev),
                        stake,
                        ceremony.unwrap_or(0) as i32,
                    ],
                    texts: Vec::new(),
                });
            }
            // «Системы для пиратов»: награда освобождения игроку при пиратах.
            if player && side == SIDE_PIRATES {
                self.ach_stat(id, crate::achievements::Stat::PirateSystems, 1);
                // Деньги пиратской лицензии `+Round(К / 1000)` при главной пиратской планете — при любой прежней
                // стороне.
                let capital = f64::from(self.ai.avg_capital);
                if main_pirate.is_some()
                    && let Some(s) = self.ships.get_mut(&id).filter(|s| s.pirate_licensed())
                {
                    let m = &mut s.ai.policies[crate::aidata::LICENSE_MONEY];
                    let add = i64::from(crate::combat::rd(
                        capital / self.rules.balance.success.capital,
                    ));
                    *m = (i64::from(*m) + add).min(100_000_000) as i32;
                }
            }
            if ready {
                self.rank_ready_message(id);
            }
            if ranger.is_some() {
                let (list, add) = if side == SIDE_COALITION {
                    (
                        coalition_planets.clone(),
                        self.rules.balance.success.coalition,
                    )
                } else {
                    (
                        main_pirate.into_iter().collect(),
                        self.rules.balance.success.pirates,
                    )
                };
                // Обычным правилом планеты.
                for pid in list {
                    self.player_relation_add(pid, id, add);
                }
            }
            if let (Some(p), true) = (ceremony, in_space && autoland) {
                let order = Order {
                    kind: OrderKind::Land,
                    obj: p,
                    ..Order::default()
                };
                if self.give_order(id, order)
                    && let Some(s) = self.ships.get_mut(&id)
                {
                    s.ai.absolute = true;
                }
            }
        }
        self.ai.rng = g.0;
        // Новость 29…32 и пузырь игроку:
        // при разгромленной коалиции новости нет, а пузырь пиратского захвата есть (у доминаторской звезды — `…Alt`).
        let beaten = self.coalition_beaten();
        let (kind, key) = match (side, prev) {
            (SIDE_COALITION, SIDE_DOMINATORS) => {
                (29, "GalaxyNews.Globals.NormalsTakeSystemFromKling")
            }
            (SIDE_COALITION, _) => (30, "GalaxyNews.Globals.NormalsTakeSystemFromPirateClan"),
            (_, SIDE_DOMINATORS) if beaten => {
                (31, "GalaxyNews.Globals.PirateClanTakeSystemFromKlingAlt")
            }
            (_, SIDE_DOMINATORS) => (31, "GalaxyNews.Globals.PirateClanTakeSystemFromKling"),
            _ => (32, "GalaxyNews.Globals.PirateClanTakeSystemFromNormals"),
        };
        if (!beaten || side != SIDE_COALITION) && self.lines_opt(key).is_some() {
            let off = self.first_player_seed().wrapping_mul(self.day as i32 / 10);
            let subs = [
                ("Star", self.star_name(star)),
                ("Sector", self.sector_name(star)),
                (
                    "Planet",
                    ceremony
                        .and_then(|p| self.planets.get(&p))
                        .map(|p| p.name.clone())
                        .unwrap_or_default(),
                ),
            ];
            let text = self.news_text(key, off, &subs);
            if text.trim().is_empty() {
                return;
            }
            if !beaten {
                self.ai.add_news(kind, self.day, text.clone());
            }
            // Пузырь: цель — планета церемонии, звук освобождения — тем, кто в этой звезде.
            self.news_message_at(&text, ceremony, Some(star));
        }
    }
}
