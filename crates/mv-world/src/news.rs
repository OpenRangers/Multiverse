//! Тексты новостей галактики: текст по ключу `Lang.dat` с вариантами,
//! подстановки жёлтым, запись без повтора текста, «с сообщением» (после 300-го дня — сообщение вида 0 игрокам), новости
//! звезды (виды 18…23).
//!
//! Тексты `Lang.dat` (`GalaxyNews.*`, `Constellations.Name.*`) мир не читает сам — их подкладывает загрузчик
//! (`World::attach_texts`); без них текст новости — «String: K is unavailable».
//!
//! `<Player>` есть только у вида 42 — имя вкладчика; его подставляет
//! генератор вида через `subs`, общего «первого игрока» нет.
//!
//! Ветви 9…11 (вид 23): выдающийся рейнджер карьеры в гипере, его звезда —
//! эта.

use crate::ai::rng::ShipRng;
use crate::ai::view::{
    FORBIDDEN_CONSTELLATION, LABEL_DOMINATOR, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT,
    SIDE_DOMINATORS, SIDE_PIRATES,
};
use crate::model::*;
use crate::talk::yellow;

/// Лимит записей для генераторов (`GalaxyNews.MaxCntPlanetNews`, по умолчанию 9).
pub const NEWS_LIMIT: usize = 9;

/// Выбранная ветвь новости звезды: вид, ключ, подстановки, тянуть ли `<AttackCount>`.
type Pick<'a> = (u8, &'a str, Vec<(&'a str, String)>, bool);

/// `Si[a, b](z)`.
pub(crate) fn si(a: i32, b: i32, z: u32) -> i32 {
    if b < a {
        return a;
    }
    (z % (b - a + 1) as u32) as i32 + a
}

impl World {
    /// Текст новости по ключу `key`: варианты `K`, `K1`, `K2`… (номер — число уже найденных, не больше 10),
    /// выбор `Si[0, n − 1]((N + offset) div 10)`; разметка ключа; подстановки `subs` жёлтым (`<Player>` — только у вида
    /// 42, через `subs`). Нет ни одного варианта — «String: K is unavailable».
    pub fn news_text(&self, key: &str, offset: i32, subs: &[(&str, String)]) -> String {
        let z =
            ((self.day as i32).wrapping_add(offset) / self.rules.balance.bulletin.period) as u32;
        self.news_text_z(key, z, subs)
    }

    /// Как [`World::news_text`], но вариант — `Si[0, n − 1](z)` по готовому зерну `z`.
    pub(crate) fn news_text_z(&self, key: &str, z: u32, subs: &[(&str, String)]) -> String {
        let mut found: Vec<String> = Vec::new();
        for _ in 0..10 {
            let k = if found.is_empty() {
                key.to_string()
            } else {
                format!("{key}{}", found.len())
            };
            if self.lines_opt(&k).is_none() {
                break;
            }
            found.push(k);
        }
        if found.is_empty() {
            return format!("String: {} is unavailable", yellow(key));
        }
        let i = si(0, found.len() as i32 - 1, z) as usize;
        let mut t = self.lines(&found[i]);
        for (tag, v) in subs {
            debug_assert!(!tag.contains('<'), "имя метки — без скобок: {tag}");
            t = t.replace(&format!("<{tag}>"), &yellow(v));
        }
        t
    }

    /// Зерно корабля первого игрока партии.
    pub(crate) fn first_player_seed(&self) -> i32 {
        let ship = self
            .players
            .values()
            .next()
            .map(|p| p.ship)
            .or(self.local_ship);
        ship.and_then(|id| self.ships.get(&id))
            .map_or(0, |s| s.seed as i32)
    }

    /// Имя созвездия звезды: `Constellations.Name.<место в списке + 1>`.
    pub(crate) fn sector_name(&self, star: StarId) -> String {
        let Some(c) = self.stars.get(&star).map(|s| s.ai.constellation) else {
            return String::new();
        };
        self.ai
            .constellations
            .iter()
            .position(|x| x.id == c)
            .map(|i| self.lines(&format!("Constellations.Name.{}", i + 1)))
            .unwrap_or_default()
    }

    /// Имя звезды.
    pub(crate) fn star_name(&self, star: StarId) -> String {
        self.stars
            .get(&star)
            .map(|s| s.name.clone())
            .unwrap_or_default()
    }

    pub(crate) fn galaxy_news(
        &mut self,
        kind: u8,
        key: &str,
        offset: i32,
        subs: &[(&str, String)],
        message: bool,
    ) -> bool {
        let text = self.news_text(key, offset, subs);
        if message && self.day > self.rules.balance.bulletin.first {
            self.news_message(&text);
        }
        self.ai.add_news(kind, self.day, text)
    }

    /// Сообщение вида 0 с текстом новости всем игрокам партии: ключ пустой,
    /// повтор того же текста второго не заводит.
    pub(crate) fn news_message(&mut self, text: &str) {
        self.news_message_at(text, None, None);
    }

    /// То же с целью-планетой и «видом звука» 1 у тех, кто в
    /// звезде `loud` в обычном космосе.
    pub(crate) fn news_message_at(
        &mut self,
        text: &str,
        planet: Option<PlanetId>,
        loud: Option<StarId>,
    ) {
        let day = self.day as i32;
        let ships: Vec<(ShipId, bool)> = self
            .ships
            .values()
            .filter(|s| s.human || s.player.is_some())
            .map(|s| {
                let here = loud.is_some_and(|st| {
                    s.star == st && !s.hyper && s.planet.is_none() && s.docked.is_none()
                });
                (s.id, here)
            })
            .collect();
        for (sid, here) in ships {
            if let Some(i) = self.upsert_message(sid, "", 0, day, text.to_string())
                && (planet.is_some() || here)
            {
                let p = [planet.unwrap_or(0), 0, 0];
                self.message_targets(sid, i, [0; 3], p, u32::from(here));
            }
        }
    }

    /// Новость звезды в начале суток звезды `sid`, до её планет. Ветви 3…5 тянут `I[1, 2]` из ГПСЧ
    /// звезды (`<AttackCount>`).
    pub(crate) fn star_news(&mut self, sid: StarId) {
        let bulletin = &self.rules.balance.bulletin;
        let Some(st) = self.stars.get(&sid) else {
            return;
        };
        let visible = self
            .ai
            .constellations
            .iter()
            .find(|c| c.id == st.ai.constellation)
            .is_some_and(|c| c.visible);
        let beaten = self.ai.boss_turns.get(13).copied().unwrap_or(0) > 0;
        let len = self.ai.news.len();
        if !visible
            || len >= bulletin.limit
            || st.ai.control[0] == SIDE_DOMINATORS
            || st.ai.battle
            || st.ai.faction
            || beaten
            || st.ai.constellation == FORBIDDEN_CONSTELLATION
        {
            return;
        }
        let chance = crate::econ::remap(
            len as f64,
            0.0,
            bulletin.limit as f64,
            bulletin.start,
            bulletin.end,
        )
        .round_ties_even() as i32;
        let n = self.day as i32;
        let seed = st.seed;
        let probe =
            |a: i32, b: i32, salt: i32| si(a, b, n.wrapping_mul(seed).wrapping_mul(salt) as u32);
        let count = |kind: u8| st.ai.ship_counts[usize::from(kind)] as usize;
        let (transports, pirates, dominators) = (
            count(LABEL_TRANSPORT),
            count(LABEL_PIRATE),
            count(LABEL_DOMINATOR),
        );
        let is_ranger = |s: &Ship| s.look.label == LABEL_RANGER || s.human || s.player.is_some();
        let mut rangers = self.ships.listed(sid);
        rangers.retain(|s| is_ranger(s));
        let has = |k: u8| self.ai.news.contains(&k);
        let pirate_star = st.ai.control[0] == SIDE_PIRATES;
        let quiet = st.days_without_player > bulletin.quiet && dominators == 0 && !pirate_star;
        let offset = (n / bulletin.period).wrapping_mul(seed);
        let star_name = st.name.clone();
        // (вид, ключ, подстановки, тянуть `<AttackCount>`).
        let mut pick: Option<Pick> = None;
        if !has(18) && transports > bulletin.transports {
            if probe(0, 100, 2111) < chance {
                pick = Some((18, "GalaxyNews.Star.Transport.Many", vec![], false));
            } else if probe(0, 100, 2211) < chance {
                pick = Some((18, "GalaxyNews.Star.Transport.Many1", vec![], false));
            }
        }
        if pick.is_none() && quiet {
            let branches: [(u8, &str, bool, i32, i32); 3] = [
                (
                    19,
                    "GalaxyNews.Star.Pirates.Many",
                    pirates > bulletin.pirates,
                    0,
                    2311,
                ),
                (
                    20,
                    "GalaxyNews.Star.Pirates.Some",
                    pirates > bulletin.some_pirates,
                    0,
                    2411,
                ),
                (
                    21,
                    "GalaxyNews.Star.Pirates.None",
                    pirates == 0,
                    bulletin.no_pirates,
                    2511,
                ),
            ];
            for (kind, key, ok, lo, salt) in branches {
                if !has(kind) && ok && probe(lo, 100, salt) < chance {
                    pick = Some((kind, key, vec![], true));
                    break;
                }
            }
        }
        if pick.is_none() && !has(22) && count(LABEL_RANGER) >= bulletin.rangers {
            let branches: [(&str, &str, i32, bool); 3] = [
                ("Trader", "GalaxyNews.Star.Rangers.ManyTrader", 2611, true),
                ("Pirate", "GalaxyNews.Star.Rangers.ManyPirate", 2711, true),
                (
                    "Warrior",
                    "GalaxyNews.Star.Rangers.ManyWarrior",
                    2811,
                    dominators == 0,
                ),
            ];
            for (career, key, salt, ok) in branches {
                let of: Vec<&&Ship> = rangers
                    .iter()
                    .filter(|s| crate::gov::main_career(s) == career)
                    .collect();
                let rated = of.iter().filter(|s| !s.ai.unrated).count();
                if ok && rated > bulletin.rated && probe(0, 100, salt) < bulletin.chance {
                    let names: Vec<String> = of.iter().map(|s| s.name.clone()).collect();
                    pick = Some((22, key, vec![("Names", names.join(", "))], false));
                    break;
                }
            }
        }
        // Ветви 9…11 (вид 23): выдающийся торговец, пират, воин — в гипере, его звезда — эта.
        if pick.is_none() && !has(23) {
            let branches: [(usize, &str, i32); 3] = [
                (0, "GalaxyNews.Star.Rangers.BestTrader", 3011),
                (1, "GalaxyNews.Star.Rangers.BestPirate", 3111),
                (2, "GalaxyNews.Star.Rangers.BestWarrior", 3211),
            ];
            for (k, key, salt) in branches {
                let best = self.ai.outstanding[k];
                let Some(b) = self
                    .ships
                    .get(&best)
                    .filter(|b| best != 0 && b.hyper && b.star == sid)
                else {
                    continue;
                };
                if probe(0, bulletin.best, salt) < 100 {
                    pick = Some((23, key, vec![("Name", b.name.clone())], false));
                    break;
                }
            }
        }
        let Some((kind, key, mut subs, attack)) = pick else {
            return;
        };
        if attack {
            let mut r = ShipRng(self.stars[&sid].rng);
            let c = r.int(1, bulletin.more) + pirates as i32;
            if let Some(st) = self.stars.get_mut(&sid) {
                st.rng = r.0;
            }
            subs.push(("AttackCount", c.to_string()));
        }
        subs.push(("Star", star_name));
        self.galaxy_news(kind, key, offset, &subs, false);
    }
}
