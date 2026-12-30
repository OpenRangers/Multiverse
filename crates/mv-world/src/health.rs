use crate::ai::rng::ShipRng;
use crate::ai::view::LABEL_DOMINATOR;
use crate::econ::remap;
use crate::model::*;
use crate::path::r24;
use crate::talk::yellow;
use serde::{Deserialize, Serialize};

/// Дни и применения записей 1…24, облучение, иммунитет, источники, счётчики.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Health {
    /// День начала, день конца, применений — записи 1…24 (прогресс — [`Gear::health`]).
    #[serde(default)]
    pub days: Vec<[i32; 3]>,
    /// Облучение: прогресс и те же три числа.
    #[serde(default)]
    pub radiation: (f64, [i32; 3]),
    #[serde(default)]
    pub immunity: u8,
    /// Источник заражения записей 1…24 — имя планеты, станции или звезды.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Счётчики «болезней подхвачено» и «стимуляторов куплено».
    #[serde(default)]
    pub ills: u16,
    #[serde(default)]
    pub stims: u16,
}

impl Health {
    pub fn is_empty(&self) -> bool {
        *self == Health::default()
    }

    /// Записи до 24 (у старых слепков и новых кораблей — пусто).
    pub(crate) fn fill(&mut self) {
        if self.days.len() < 24 {
            self.days.resize(24, [0; 3]);
        }
        if self.sources.len() < 24 {
            self.sources.resize(24, String::new());
        }
    }

    /// День начала, день конца, применений записи `k` (с 1).
    pub fn day(&self, k: usize) -> [i32; 3] {
        self.days.get(k - 1).copied().unwrap_or_default()
    }

    /// Источник заражения записи `k` (с 1).
    pub fn source(&self, k: usize) -> &str {
        self.sources.get(k - 1).map_or("", |s| s.as_str())
    }
}

/// Болезнь 1…12: где (биты: 0 — планета, 1 — станция, 2 — космос, 3 — бой), «место» — владельцы
/// 0…4 (биты), расы игрока (биты), ступени рейтинга, звания, класс цены, рост, длительность, шанс.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct Ill {
    pub at: u8,
    pub place: u8,
    pub races: u8,
    pub steps: (u8, u8),
    pub ranks: (u8, u8),
    pub class: i32,
    pub growth: f64,
    pub len: i32,
    pub chance: f64,
}

const ALL: u8 = 0b1_1111;

#[allow(clippy::too_many_arguments)]
const fn ill(
    at: u8,
    place: u8,
    races: u8,
    steps: (u8, u8),
    ranks: (u8, u8),
    class: i32,
    growth: f64,
    len: i32,
) -> Ill {
    Ill {
        at,
        place,
        races,
        steps,
        ranks,
        class,
        growth,
        len,
        chance: 1.0,
    }
}

/// Таблица болезней 1…12.
pub(crate) const ILLS: [Ill; 12] = [
    ill(8, ALL, ALL, (2, 5), (2, 7), 2, 100.0, 150),
    ill(1, 0b0_0010, 0b1_1110, (1, 5), (3, 5), 4, 1.0, 555),
    ill(8, ALL, 0b0_0111, (3, 5), (3, 7), 3, 100.0, 200),
    ill(4, ALL, 0b1_1110, (1, 5), (1, 7), 5, 1.0, 1000),
    ill(3, 0b1_0000, ALL, (1, 5), (0, 7), 1, 10.0, 170),
    ill(0, ALL, ALL, (1, 5), (0, 7), 4, 100.0, 1000),
    ill(8, ALL, ALL, (1, 5), (1, 7), 2, 100.0, 130),
    ill(8, 0b1_1110, 0b1_1110, (1, 5), (1, 7), 1, 100.0, 100),
    ill(7, 0b0_0001, 0b0_0001, (2, 5), (2, 7), 2, 1.0, 180),
    ill(7, ALL, 0b0_0010, (1, 5), (1, 7), 2, 1.0, 122),
    ill(3, ALL, 0b0_1000, (1, 5), (0, 7), 4, 1.0, 164),
    Ill {
        chance: 0.5,
        ..ill(7, ALL, 0b1_0000, (2, 5), (2, 7), 2, 1.0, 88)
    },
];

/// Стимуляторы 13…24: длительность, сутки, и шанс попасть в предложение; класс цены у всех 2.
pub(crate) const STIMS: [(i32, f64); 12] = [
    (140, 0.9),
    (130, 0.9),
    (140, 0.8),
    (120, 0.4),
    (90, 0.9),
    (300, 0.8),
    (140, 0.9),
    (200, 0.9),
    (200, 0.9),
    (150, 0.25),
    (90, 0.15),
    (120, 0.2),
];

/// Вид артефакта «Био».
const BIO: u8 = 39;

/// `Su(z) = Si[1, 1000](z) / 1000`.
pub(crate) fn su(z: u32) -> f64 {
    f64::from(z % 1000 + 1) / 1000.0
}

/// Номер `i` (0…4) входит в набор битов.
fn bit(set: u8, i: i32) -> bool {
    (0..=4).contains(&i) && set & (1 << i) != 0
}

/// Действующих био-артефактов у корабля.
pub(crate) fn bio_artifacts(w: &World, s: &Ship) -> usize {
    w.active_artifacts(s, BIO)
}

/// Запись `k` (с 1) действует: прогресс 100.
pub(crate) fn full(s: &Ship, k: usize) -> bool {
    s.gear.health.get(k - 1).is_some_and(|p| *p >= 100.0)
}

/// Действующие записи здоровья с видом у клиента: бит `k − 1` — запись `k`.
pub fn view_bits(s: &Ship) -> u8 {
    (1..=3)
        .filter(|&k| full(s, k))
        .fold(0, |b, k| b | (1 << (k - 1)))
}

fn resistance_with(cfg: &crate::balance::Health, s: &Ship, bio: usize) -> f64 {
    let illness = if full(s, 4) { cfg.sick_resistance } else { 1.0 };
    let stimulant = if full(s, 18) {
        cfg.stim_resistance
    } else {
        1.0
    };
    illness * stimulant * (bio as f64 + 1.0)
}

/// Шаг здоровья NPC: раз в сутки в общей части суток корабля, до остальных тяг; «дней без игрока» уже
/// увеличены. Новая запись — у рейнджера, транспорта, пирата и военного, которых игрок не видел больше 100 суток и у кого
/// записей меньше `(зерно mod 3) + 1`: у медицинской базы — лечение и стимулятор, иначе раз в 100 суток при `U ≤ 0,1` любая
/// запись; потом — конец болезней по дню. Стимуляторы у NPC не кончаются. `None` — записи прежние.
pub(crate) fn npc_day(w: &World, s: &Ship, rng: &mut ShipRng) -> Option<(Vec<f64>, Health)> {
    use crate::ai::view::{LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT};
    if s.human || s.player.is_some() {
        return None;
    }
    let rules = &w.rules.balance.conduct;
    let taken = s.gear.health.iter().take(24).filter(|&&x| x > 0.0).count() as i32;
    let days = s.ai.no_player_days;
    let fresh = days > rules.grace
        && matches!(
            s.look.label,
            LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE | LABEL_MILITARY
        )
        && taken < (s.seed as i32) % rules.illness + 1;
    if !fresh && taken == 0 {
        return None;
    }
    let today = w.day as i32;
    let mut p = s.gear.health.clone();
    p.resize(p.len().max(24), 0.0);
    let mut h = s.ai.health.clone();
    h.fill();
    if fresh {
        let medical = s.docked.is_some_and(|id| w.station_kind(id) == "MC");
        if medical {
            for (x, d) in p[..12].iter_mut().zip(&mut h.days) {
                if *x != 0.0 {
                    (*x, d[1]) = (0.0, today);
                }
            }
        }
        let first = if medical { 13 } else { 1 };
        if medical || (days.is_multiple_of(rules.medical) && rng.unit() <= rules.sick) {
            let mut i = rng.int(first, 24) as usize;
            if p[i - 1] > 0.0 {
                i = rng.int(first, 24) as usize;
            }
            let table = &w.rules.balance.medicine;
            let fits = i > 12 || bit(table.illnesses[i - 1].races, s.race);
            if p[i - 1] <= 0.0 && fits {
                let len = match i {
                    1..=12 => table.illnesses[i - 1].len,
                    _ => table.stimulants[i - 13].0,
                };
                // Счёт — одинарной точности на каждом шаге.
                let (lo, hi) = table.duration;
                let z = (w.ai.seed as u32)
                    .wrapping_add(i as u32)
                    .wrapping_add(w.day);
                let k = r24(r24(r24(su(z)) * r24(hi - lo)) + lo);
                let d = &mut h.days[i - 1];
                *d = [
                    today,
                    today + r24(k * f64::from(len)).round_ties_even() as i32,
                    d[2] + 1,
                ];
                p[i - 1] = 100.0;
            }
        }
    }
    if p[..12].iter().any(|&x| x > 0.0) {
        for (x, d) in p[..12].iter_mut().zip(&h.days) {
            if d[1] <= today {
                *x = 0.0;
            }
        }
    }
    (p[..] != s.gear.health[..] || h.days != s.ai.health.days).then_some((p, h))
}

/// Где игрок для заражения: id места, его имя, проверка «места» болезни.
enum Spot {
    Planet {
        owner: i32,
        race: i32,
        inhabited: bool,
    },
    Station {
        race: i32,
        owner: i32,
    },
    Space,
}

impl Spot {
    fn fits(&self, set: u8) -> bool {
        match *self {
            Spot::Planet {
                owner,
                race,
                inhabited,
            } => bit(set, owner) || (inhabited && bit(set, race)),
            Spot::Station { race, owner } => bit(set, race) || bit(set, owner),
            Spot::Space => true,
        }
    }
}

impl World {
    /// Здоровье капитана корабля `s` полосками у портрета: нет действующего био-артефакта — `None`;
    /// 2 — болезнь (записи 1…12) действует, 1 — есть, но ещё не действует, 0 — болезней нет.
    pub fn captain_life(&self, s: &Ship) -> Option<u8> {
        let ill = |f: fn(&f64) -> bool| s.gear.health.iter().take(12).any(f);
        (bio_artifacts(self, s) > 0).then(|| {
            if ill(|p| *p >= 100.0) {
                2
            } else {
                u8::from(ill(|p| *p > 0.0))
            }
        })
    }

    /// Множитель длительности событий `м` по уровню «баланс».
    pub(crate) fn event_k(&self) -> f64 {
        self.rules.balance.difficulty.event(self.ai.difficulty[7])
    }

    /// Ступень рейтинга игрока 1…5: место по опыту среди рейнджеров рейтинга (с игроком),
    /// `r = Round(remap(рейнджеров − место; 0 → 0, рейнджеров − 1 → 100))`.
    pub(crate) fn rating_step(&self, sid: ShipId) -> u8 {
        let mut ids: Vec<ShipId> = self.ai.ranger_ids.clone();
        if !ids.contains(&sid) {
            ids.push(sid);
        }
        let exp = |id: &ShipId| self.ships.get(id).map_or(0, |s| s.ai.exp);
        let me = exp(&sid);
        let n = ids.len() as f64;
        let place = 1 + ids.iter().filter(|id| exp(id) > me).count();
        let r =
            remap(n - place as f64, 0.0, (n - 1.0).max(1.0), 0.0, 100.0).round_ties_even() as i32;
        let levels = &self.rules.balance.health;
        [levels.first, levels.second, levels.third, levels.fourth]
            .iter()
            .position(|&end| r <= end)
            .map_or(5, |i| i as u8 + 1)
    }

    /// Игрок годен для болезни `k` по расе, ступени рейтинга и званию.
    fn ill_fits(&self, s: &Ship, k: usize, step: u8) -> bool {
        let ill = self.rules.balance.medicine.illnesses[k - 1];
        bit(ill.races, s.race)
            && (ill.steps.0..=ill.steps.1).contains(&step)
            && (ill.ranks.0..=ill.ranks.1).contains(&s.ai.rank)
    }

    /// Пузырь вида 0 игроку `sid`: текст ключа, `<Date>` — сегодня, `<Name>` — имя игрока, прочие подстановки.
    pub(crate) fn health_bubble(&mut self, sid: ShipId, key: &str, extra: &[(&str, String)]) {
        let name = self
            .ships
            .get(&sid)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let text = match key {
            "GalaxyNews.IllNews.IllLuatan" | "GalaxyNews.IllNews.IllSeciyanka"
                if self.lines_opt(key).is_some() =>
            {
                let seed = self.ships.get(&sid).map_or(0, |s| s.seed);
                self.news_text_z(key, seed.wrapping_mul(self.day / 10), &[])
            }
            _ => self.lines(key),
        };
        let mut t = text
            .replace("<Date>", &yellow(&self.date_text(i64::from(self.day))))
            .replace("<Name>", &yellow(&name));
        for (k, v) in extra {
            t = t.replace(&format!("<{k}>"), &yellow(v));
        }
        if !t.is_empty() {
            self.upsert_message(sid, "", 0, self.day as i32, t);
        }
    }

    /// Место игрока для заражения: id, имя и вид места; в гипере — нет.
    fn health_spot(&self, s: &Ship) -> Option<(u32, String, Spot)> {
        if s.hyper {
            return None;
        }
        if let Some(p) = s.planet.and_then(|p| self.planets.get(&p)) {
            let spot = Spot::Planet {
                owner: p.owner,
                race: p.race,
                inhabited: p.has_market(),
            };
            let name = self
                .lines_opt("Planet.Name")
                .filter(|_| !p.ai.main_pirate)
                .map_or_else(|| p.name.clone(), |prefix| format!("{prefix} {}", p.name));
            return Some((p.id, name, spot));
        }
        if let Some(st) = s.docked.and_then(|d| self.ships.get(&d)) {
            let spot = Spot::Station {
                race: st.race,
                owner: st.owner,
            };
            return Some((st.id, st.name.clone(), spot));
        }
        Some((s.star, self.star_name(s.star), Spot::Space))
    }

    pub(crate) fn health_attacker(&self, s: &Ship) -> Option<&Ship> {
        let enemy = self.ships.get(&s.ai.enemy)?;
        if enemy.star != s.star || !crate::ship_talk::in_open_space(enemy) {
            return None;
        }
        let firing = enemy.gear.equipment.iter().any(|it| {
            it.installed
                && crate::shipcmd::is_weapon(it.kind)
                && it.target == (crate::targets::TARGET_SHIP, s.id)
        });
        let affected = s.ai.effects.iter().any(|e| {
            matches!(e.kind, crate::effects::SHOCK | crate::effects::ACID) && e.source == enemy.id
        });
        let swarm = crate::flagship::under_swarm(s) && s.ai.swarm.1 == enemy.id;
        (firing || affected || swarm).then_some(enemy)
    }

    /// Сутки здоровья игрока `sid` в его сутках ([`World::player_day`]): иммунитет, био-артефакты,
    /// заражение, развитие и конец болезней, конец стимуляторов и облучения, передоз, «Загадочная луатанция». Все шаги —
    /// с одним номером суток; обычно это подготовка, когда номер уже `N + 1`.
    pub(crate) fn health_ship_day(&mut self, sid: ShipId) {
        let health_rules = &self.rules.balance.health;
        // Один проход за номер суток.
        if self.ai.health_done.get(&sid) == Some(&self.day) {
            return;
        }
        self.ai.health_done.insert(sid, self.day);
        let Some(orig) = self.ships.get(&sid) else {
            return;
        };
        let mut s = orig.clone();
        let filmed = self.filming == Some((s.star, true));
        let n = self.day as i32;
        let nu = self.day;
        let zg = self.ai.seed as u32;
        let step = self.rating_step(sid);
        let m = self.event_k();
        let bio = bio_artifacts(self, &s);
        let stim_cap = self.ship_bonus(&s, "bonStimCapacity");
        let spot = self.health_spot(&s);
        let attacker = self
            .health_attacker(&s)
            .map(|x| x.look.label == LABEL_DOMINATOR);
        let hull = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == crate::speed::HULL)
            .map_or(100.0, |h| {
                (f64::from(h.hp) * 100.0 / f64::from(h.size.max(1))).round_ties_even()
            });
        let landed = s.planet.is_some() || s.docked.is_some();
        s.ai.health.fill();
        if s.gear.health.len() < 24 {
            s.gear.health.resize(24, 0.0);
        }
        let mut bubbles: Vec<(String, Vec<(&str, String)>)> = Vec::new();
        let mut rng = ShipRng(s.ai.rng);

        // 2. Иммунитет.
        let period = (zg.wrapping_add(nu) / 1000) % self.rules.balance.health.spread
            + self.rules.balance.health.decay_days;
        if nu.is_multiple_of(period) && s.ai.health.immunity > 0 {
            s.ai.health.immunity -= 1;
        }
        s.ai.health.immunity = s.ai.health.immunity.min(100);

        // 4. Не надетые двигатели корабля: +10, не выше 100; поломка не
        // важна, артефакт «мощность» не прибавляет, предметы складов не меняются.
        for e in s
            .gear
            .equipment
            .iter_mut()
            .filter(|i| i.kind == crate::speed::ENGINE && !i.installed)
        {
            e.out = Self::recovered_engine_output(&self.rules.balance.propulsion, e.out, 0);
        }

        // 5. Био-артефакты.
        for _ in 0..bio {
            let ills: Vec<usize> = (1..=12).filter(|&k| full(&s, k)).collect();
            if !ills.is_empty() && rng.int(1, 100) <= health_rules.lose_illness {
                let k = ills[(rng.int(1, ills.len() as i32) - 1) as usize];
                s.ai.health.days[k - 1][1] -= 1;
            }
            let stims: Vec<usize> = (13..=24).filter(|&k| full(&s, k)).collect();
            if !stims.is_empty() && rng.int(1, 100) <= health_rules.lose_stim {
                let k = stims[(rng.int(1, stims.len() as i32) - 1) as usize];
                s.ai.health.days[k - 1][1] += 1;
            }
        }

        // 6. Заражение.
        let active = (1..=12).filter(|&k| full(&s, k)).count();
        let caught_here = |s: &Ship, name: &str| {
            (1..=12).any(|k| s.gear.health[k - 1] > 0.0 && s.ai.health.sources[k - 1] == name)
        };
        if active < health_rules.max_active
            && let Some((pid, pname, spot)) = spot
            && (matches!(spot, Spot::Space) || !caught_here(&s, &pname))
        {
            let space = matches!(spot, Spot::Space);
            let mut k = rng.int(1, 12) as usize;
            for _ in 0..12 {
                k = k % 12 + 1;
                let ill = self.rules.balance.medicine.illnesses[k - 1];
                if n < self.rules.balance.medicine.first_day {
                    continue;
                }
                let at = match spot {
                    Spot::Planet { .. } => ill.at & 1 != 0,
                    Spot::Station { .. } => ill.at & 2 != 0,
                    Spot::Space => ill.at & 12 != 0,
                };
                if !at || !spot.fits(ill.place) || !self.ill_fits(&s, k, step) {
                    continue;
                }
                let battle = space && ill.at & 8 != 0;
                if battle
                    && !(attacker.is_some_and(|dom| k != 3 || dom)
                        && hull <= health_rules.battle_hull)
                {
                    continue;
                }
                if s.gear.health[k - 1] > 0.0
                    || s.ai.health.days[k - 1][1] + health_rules.immunity_days > n
                {
                    continue;
                }
                let resist = resistance_with(&self.rules.balance.health, &s, bio);
                let mut t = ShipRng(
                    zg.wrapping_add(k as u32)
                        .wrapping_add(pid)
                        .wrapping_add(nu / health_rules.infection_period),
                );
                let x = t.real(0.0, 1.0);
                let imm = remap(
                    f64::from(s.ai.health.immunity),
                    0.0,
                    100.0,
                    health_rules.immunity_base,
                    health_rules.immunity_max,
                );
                if x * imm * resist <= ill.chance * self.rules.balance.medicine.chance_factor * m {
                    s.gear.health[k - 1] = if battle {
                        health_rules.battle_start
                    } else {
                        health_rules.start
                    };
                    let z = su(zg.wrapping_add(k as u32).wrapping_add(nu));
                    let len = remap(
                        z,
                        0.0,
                        1.0,
                        self.rules.balance.medicine.duration.0,
                        self.rules.balance.medicine.duration.1,
                    ) * f64::from(ill.len);
                    s.ai.health.days[k - 1][0] = n;
                    s.ai.health.days[k - 1][1] = n + len.round_ties_even() as i32;
                    s.ai.health.sources[k - 1] = pname.clone();
                }
            }
        }

        // 7. Развитие и конец болезней.
        for k in 1..=12 {
            let p = s.gear.health[k - 1];
            if p == 0.0 {
                continue;
            }
            let ill = self.rules.balance.medicine.illnesses[k - 1];
            if p < 100.0 {
                let np = if k <= 3 {
                    if landed { 100.0 } else { p }
                } else {
                    p + su(zg.wrapping_sub(k as u32).wrapping_add(nu))
                        * ill.growth
                        * self.rules.balance.medicine.growth_factor
                        + self.rules.balance.medicine.growth_base
                };
                if np >= 100.0 {
                    s.gear.health[k - 1] = 100.0;
                    let z = su(zg.wrapping_add(k as u32).wrapping_add(nu));
                    let len = remap(
                        z,
                        0.0,
                        1.0,
                        self.rules.balance.medicine.active_duration.0,
                        self.rules.balance.medicine.active_duration.1,
                    ) * f64::from(ill.len);
                    let d = &mut s.ai.health.days[k - 1];
                    d[1] = n + len.round_ties_even() as i32;
                    d[2] += 1;
                    s.ai.health.ills = s.ai.health.ills.saturating_add(1);
                    bubbles.push((format!("Illness.Illness.{}.Start", k - 1), Vec::new()));
                } else {
                    s.gear.health[k - 1] = np;
                }
            } else if s.ai.health.days[k - 1][1] <= n && !(k <= 3 && filmed) {
                s.gear.health[k - 1] = 0.0;
                s.ai.health.sources[k - 1].clear();
                bubbles.push((format!("Illness.Illness.{}.End", k - 1), Vec::new()));
            }
        }

        // 8. Конец стимуляторов.
        for k in 13..=24 {
            if full(&s, k) && s.ai.health.days[k - 1][1] <= n {
                s.gear.health[k - 1] = 0.0;
                bubbles.push((format!("Illness.Stimulant.{}.End", k - 13), Vec::new()));
            }
        }

        // 9. Конец облучения.
        if s.ai.health.radiation.0 != 0.0 && s.ai.health.radiation.1[1] <= n {
            s.ai.health.radiation.0 = 0.0;
            bubbles.push(("Illness.ExtraIllness.1.End".into(), Vec::new()));
        }

        let extra = (13..=24).filter(|&k| full(&s, k)).count() as i32 - stim_cap;
        if extra >= health_rules.excess && s.gear.health[5] <= 0.0 {
            let y = ShipRng(zg.wrapping_add(nu)).real(0.0, 1000.0);
            let e = f64::from((extra - bio as i32).max(0));
            if e * e * health_rules.overdose > y && self.ill_fits(&s, 6, step) {
                s.gear.health[5] = 100.0;
                let z = su(zg.wrapping_add(6).wrapping_add(nu));
                let d = &mut s.ai.health.days[5];
                d[0] = n;
                d[1] = n
                    + (remap(
                        z,
                        0.0,
                        1.0,
                        self.rules.balance.medicine.duration.0,
                        self.rules.balance.medicine.duration.1,
                    ) * f64::from(self.rules.balance.medicine.illnesses[5].len))
                    .round_ties_even() as i32;
                d[2] += 1;
                s.ai.health.ills = s.ai.health.ills.saturating_add(1);
                bubbles.push(("Illness.Illness.5.Start".into(), Vec::new()));
            }
        }

        if full(&s, 5)
            && n > s.ai.health.days[4][0] + health_rules.reward_delay
            && n % health_rules.reward_period == 0
        {
            if su(zg.wrapping_add(1_736_605).wrapping_add(nu)) > health_rules.reward_roll {
                let lo = self.galaxy_money(crate::money::Size::Small, 2) as i32;
                let hi = self.galaxy_money(crate::money::Size::Average, 2) as i32;
                let add = rng.int(lo, hi);
                s.ai.money =
                    (i64::from(s.ai.money) + i64::from(add)).min(i64::from(u32::MAX)) as u32;
                bubbles.push((
                    "GalaxyNews.IllNews.IllLuatan".into(),
                    vec![("Money", add.to_string())],
                ));
                self.day_sounds.push((sid, "Sound.Sell"));
            } else {
                bubbles.push(("GalaxyNews.IllNews.IllLuatanNo".into(), Vec::new()));
            }
        }

        let in_space = s.planet.is_none() && s.docked.is_none() && !s.hyper;
        if full(&s, 11)
            && in_space
            && s.ai.cargo.iter().any(|c| c.count > 0)
            && su(zg.wrapping_add(135_432).wrapping_add(nu)) > health_rules.loss_roll
            && n % health_rules.loss_period == 0
        {
            let lo = self.galaxy_money(crate::money::Size::Mini, 2) as i32;
            let hi = self.galaxy_money(crate::money::Size::Big, 2) as i32;
            let goal = f64::from(rng.int(lo, hi));
            if !s.ai.no_drop {
                self.seciyanka_drop(&mut s, goal, &mut rng);
            }
            bubbles.push(("GalaxyNews.IllNews.IllSeciyanka".into(), Vec::new()));
            // Звук и пузырь — и при запрете сброса.
            self.day_sounds.push((sid, "Sound.Sell"));
        }

        s.ai.rng = rng.0;
        self.ships.insert(sid, s);
        // `ILL` проверяется в сутки, когда болезнь вошла в силу.
        if (bubbles.iter()).any(|(k, _)| k.starts_with("Illness.Illness.") && k.ends_with(".Start"))
        {
            self.ach_health(sid, false);
        }
        for (key, extra) in bubbles {
            self.health_bubble(sid, &key, &extra);
        }
    }
}

impl World {
    /// Стопки сброса «Ака Сециянки»: товары по [`crate::death::cargo_dump`] к цели `goal`, цена и трюм —
    /// [`crate::death::take_cargo`]; точка `a = I[0, 360]`, `r = I[100, 200]` генератора игрока, повтор пары при
    /// близости < 10 к предмету звезды, до 17 пар; путь через радиус урона звезды — сгорает.
    fn seciyanka_drop(&mut self, s: &mut Ship, goal: f64, rng: &mut ShipRng) {
        let health_rules = self.rules.balance.health.clone();
        let mid = self.goods_mid();
        for (t, q) in crate::death::cargo_dump_with(&self.rules.balance, &mid, &s.ai.cargo, goal) {
            let price = crate::death::take_cargo(&mut s.ai.cargo[usize::from(t)], q);
            s.gear.cargo = s.gear.cargo.saturating_sub(q);
            let from = (s.x, s.y);
            let mut to = from;
            for _ in 0..health_rules.toss_tries {
                let a = f64::from(rng.int(0, 360)).to_radians();
                let r = f64::from(rng.int(health_rules.toss_min, health_rules.toss_max));
                to = (from.0 + r * a.sin(), from.1 - r * a.cos());
                let close = self.stars.get(&s.star).is_some_and(|st| {
                    st.ai.items.iter().any(|p| {
                        (p.x - to.0).powi(2) + (p.y - to.1).powi(2) < health_rules.toss_gap
                    })
                });
                if !close {
                    break;
                }
            }
            let id = self.take_item_id();
            let Some(st) = self.stars.get_mut(&s.star) else {
                continue;
            };
            let r2 = st.damage_radius * st.damage_radius;
            let gone = (0..=20).any(|j| {
                let f = f64::from(j) / 20.0;
                let p = (from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
                p.0 * p.0 + p.1 * p.1 < r2
            });
            if gone {
                continue;
            }
            st.ai.items.push(crate::aidata::AiItem {
                id,
                kind: t,
                x: to.0,
                y: to.1,
                size: q as i32,
                price: price as i32,
                count: q as i32,
            });
            st.items.push(crate::look::SpaceItem {
                id,
                kind: t,
                x: to.0,
                y: to.1,
                size: q as i32,
                count: q as i32,
                ..Default::default()
            });
        }
    }
}
