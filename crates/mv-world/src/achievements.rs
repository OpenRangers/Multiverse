use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use mv_core::achievements::{Op, goal};

/// Поле «статистики достижений» игрока.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stat {
    /// Астероиды, разбитые игроком — `ASTEROID`.
    Asteroids,
    /// Враги, сгоревшие у звезды — `FRY`.
    Fried,
    /// Защищённые системы — `DEFENDER`.
    Defended,
    /// Системы, взятые для пиратов — `PIRATE`.
    PirateSystems,
    /// Завершённые программы исследований (`u8`) — `SCIENCE` при 3.
    Science,
    /// Удачные запуски программ доминатора — `HACKER`.
    Hacker,
    /// Выкупленные заключённые — `PRISONBAIL`.
    PrisonBail,
    /// Высосанный корпус — `DRAIN`.
    Drain,
    /// Топливо от звезды в один бак — `SUNFUEL` при 40.
    SunFuel,
    /// Id бака, в который шло топливо от звезды.
    SunTank,
    /// Первые посадки на необитаемые планеты — `EXPLORER`.
    Explorer,
}

impl Stat {
    /// Ключ «партия ↑», который поднимается до этого поля.
    fn key(self) -> Option<&'static str> {
        Some(match self {
            Stat::Asteroids => "ASTEROID",
            Stat::Fried => "FRY",
            Stat::Defended => "DEFENDER",
            Stat::PirateSystems => "PIRATE",
            Stat::Hacker => "HACKER",
            Stat::PrisonBail => "PRISONBAIL",
            Stat::Drain => "DRAIN",
            _ => return None,
        })
    }
}

/// Достижения одного игрока в партии.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Achievements {
    /// Список полученных в партии (последнее поле записи игрока сейва): ключ → сутки.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub got: BTreeMap<String, u32>,
    /// «Статистика достижений» — поля по [`Stat`].
    #[serde(default)]
    pub stats: ([u32; 4], u8, [u32; 6]),
    /// «Разведано клеток» (счётчики записи игрока) — растёт вместе с `ARCHEOLOGY`.
    #[serde(default)]
    pub cells: i32,
    /// «Смен стороны» — `SIDECHANGER`.
    #[serde(default)]
    pub sides: u16,
    /// События профиля, отложенные, пока игрок не в сети (по порядку).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<(String, Op)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exp_seen: Option<i64>,
}

impl Achievements {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Засчитано ли `key` в этой партии.
    pub fn has(&self, key: &str) -> bool {
        self.got.contains_key(key)
    }

    /// Значение поля статистики.
    pub fn stat(&self, f: Stat) -> u32 {
        let (a, b, c) = &self.stats;
        match f {
            Stat::Asteroids => a[0],
            Stat::Fried => a[1],
            Stat::Defended => a[2],
            Stat::PirateSystems => a[3],
            Stat::Science => u32::from(*b),
            Stat::Hacker => c[0],
            Stat::PrisonBail => c[1],
            Stat::Drain => c[2],
            Stat::SunFuel => c[3],
            Stat::SunTank => c[4],
            Stat::Explorer => c[5],
        }
    }

    /// Записать поле статистики (у `u8`-поля — до 255).
    pub fn set_stat(&mut self, f: Stat, v: u32) {
        let (a, b, c) = &mut self.stats;
        let slot = match f {
            Stat::Asteroids => &mut a[0],
            Stat::Fried => &mut a[1],
            Stat::Defended => &mut a[2],
            Stat::PirateSystems => &mut a[3],
            Stat::Science => {
                *b = v.min(255) as u8;
                return;
            }
            Stat::Hacker => &mut c[0],
            Stat::PrisonBail => &mut c[1],
            Stat::Drain => &mut c[2],
            Stat::SunFuel => &mut c[3],
            Stat::SunTank => &mut c[4],
            Stat::Explorer => &mut c[5],
        };
        *slot = v;
    }
}

impl World {
    /// Разрешение партии: нет признаков защиты, очков читов, кода ошибки целостности и применённого текстового дампа.
    pub fn ach_allowed(&self) -> bool {
        let p = &self.ai.protection;
        !p.flags[0] && !p.flags[1] && p.cheat_points == 0 && p.values[2] == 0 && !p.fine_tune
    }

    /// Корабль игрока (в мире без игроков — корабль человека: одиночные инструменты).
    fn ach_player(&self, sid: ShipId) -> bool {
        self.ships
            .get(&sid)
            .is_some_and(|s| s.player.is_some() || (self.players.is_empty() && s.human))
    }

    /// Можно ли слать событие ключа `key` игроку `sid`: разрешение, игрок, ключ не в списке.
    fn ach_open(&self, sid: ShipId, key: &str) -> bool {
        self.ach_allowed() && self.ach_player(sid) && !self.ships[&sid].ai.achievements.has(key)
    }

    pub fn ach_brezhnev(&mut self, sid: ShipId) {
        if !self.ach_open(sid, "BREZHNEV") {
            return;
        }
        let count: u8 = self
            .ai
            .texts
            .get("Reward.Count")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        let all = count > 0
            && self
                .ships
                .get(&sid)
                .is_some_and(|s| (0..count).all(|n| s.ai.rewards.contains(&n)));
        if all {
            self.ach_once(sid, "BREZHNEV");
        }
    }

    /// Засчитать разовое `key` игроку `sid`: в список и событие профилю. Итог — засчитано сейчас.
    pub fn ach_once(&mut self, sid: ShipId, key: &str) -> bool {
        if !self.ach_open(sid, key) {
            return false;
        }
        let day = self.day;
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.achievements.got.insert(key.to_string(), day);
        }
        self.achieved.push((sid, key.to_string(), Op::Once));
        true
    }

    /// `BEST` — при пересчёте показателей корабля игрока: все восемь мест снаряжения (корпус и виды 43…49)
    /// заняты предметами не «как новые», и орудия на местах 1…5 есть и тоже не как новые. У корпуса
    /// меньше пяти мест орудий — ключ недостижим.
    pub(crate) fn ach_best(&mut self, sid: ShipId) {
        if !self.ach_open(sid, "BEST") {
            return;
        }
        let s = &self.ships[&sid];
        let improved = |it: &GearItem| !self.as_new(it);
        let gear = (crate::speed::HULL..=crate::speed::HULL + 7).all(|k| {
            s.gear
                .equipment
                .iter()
                .find(|i| i.kind == k && (i.installed || k == crate::speed::HULL))
                .is_some_and(improved)
        });
        let weapons = gear
            && (0..5u8).all(|place| {
                s.gear
                    .equipment
                    .iter()
                    .find(|i| {
                        crate::shipcmd::is_weapon(i.kind) && self.item_place(s, i) == Some(place)
                    })
                    .is_some_and(improved)
            });
        if weapons {
            self.ach_once(sid, "BEST");
        }
    }

    /// Отложить событие профиля игроку `sid`, который не в сети: оно уйдёт его клиенту при входе.
    pub fn ach_hold(&mut self, sid: ShipId, key: String, op: Op) {
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.achievements.held.push((key, op));
        }
    }

    /// Отложенные события профиля игрока `sid` — забрать (при его входе).
    pub fn ach_release(&mut self, sid: ShipId) -> Vec<(String, Op)> {
        self.ships
            .get_mut(&sid)
            .map(|s| std::mem::take(&mut s.ai.achievements.held))
            .unwrap_or_default()
    }

    /// Список полученных игрока `sid` приводится к его профилю: `got` — ключи, полученные в профиле. Полученного нет в
    /// списке — добавляется, не полученное из списка уходит, и его снова можно получить; неизвестный профилю ключ — без
    /// изменений. Разрешение партии не проверяется, событий нет. Разовый ключ, событие которого ещё ждёт отправки этому
    /// клиенту, остаётся.
    pub fn ach_sync(&mut self, sid: ShipId, got: &[String]) {
        if !self.ach_player(sid) {
            return;
        }
        let waiting = |held: &[(String, Op)], key: &str| {
            held.iter()
                .any(|(k, op)| k == key && matches!(op, Op::Once))
        };
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        let a = &mut s.ai.achievements;
        for key in mv_core::achievements::KEYS {
            if got.iter().any(|g| g == key) {
                a.got.entry(key.to_string()).or_insert(0);
            } else if !waiting(&a.held, key) {
                a.got.remove(key);
            }
        }
    }

    /// Прибавить `n` к «профиль +» `key` игрока `sid`.
    pub fn ach_add(&mut self, sid: ShipId, key: &str, n: u32) {
        if n > 0 && self.ach_open(sid, key) {
            self.achieved.push((sid, key.to_string(), Op::Add(n)));
        }
    }

    /// Поднять «партия ↑» `key` игрока `sid` до `v`.
    pub fn ach_max(&mut self, sid: ShipId, key: &str, v: u32) {
        if v > 0 && self.ach_open(sid, key) {
            self.achieved.push((sid, key.to_string(), Op::Max(v)));
        }
    }

    /// Корабли игроков партии (без игроков — корабль человека).
    pub(crate) fn ach_ships(&self) -> Vec<ShipId> {
        if self.players.is_empty() {
            self.ships
                .values()
                .filter(|s| s.human)
                .map(|s| s.id)
                .collect()
        } else {
            self.players.values().map(|p| p.ship).collect()
        }
    }

    /// Очки партии игрока `sid`: поражение — 0; победа — `round(опыт · П / 100 / max(7, (ход −
    /// 300) / 365)^1,3)`, П — процент сложности; не все три доминатора решены или исход пиратов 4 — `floor(·0,75)` при
    /// пиратском звании ≥ 7, исходе пиратов 3 или всех решённых, иначе `div 2`. Так же считает «Рекорды» клиента.
    pub fn score_points(&self, sid: ShipId, win: bool, day: i32) -> u64 {
        let Some(s) = self.ships.get(&sid).filter(|_| win) else {
            return 0;
        };
        let pct: u32 = self
            .ai
            .difficulty
            .iter()
            .map(|&l| {
                self.rules.balance.success.step * u32::from(l) + self.rules.balance.success.base
            })
            .sum::<u32>()
            / 8;
        let years = ((f64::from(day) - 300.0) / 365.0).max(self.rules.balance.success.sprint);
        let v = s.ai.exp.max(0) as f64 * f64::from(pct)
            / 100.0
            / years.powf(self.rules.balance.success.exponent);
        let mut v = v.round_ties_even() as u64;
        let ends = [
            self.boss_outcome(0),
            self.boss_outcome(1),
            self.boss_outcome(2),
        ];
        let pirates = self.ai.boss_turns.get(12).copied().unwrap_or(0) as i32;
        let all3 = ends.iter().all(|&e| e != 0);
        if !all3 || pirates == 4 {
            v = if s.ai.pirate_rank >= self.rules.balance.success.baron || pirates == 3 || all3 {
                (v as f64 * self.rules.balance.success.pirate).floor() as u64
            } else {
                v / self.rules.balance.success.incomplete
            };
        }
        v
    }

    /// «Успех» конца игры для игрока на корабле `sid`: игрок жив, причина не
    /// 2 и последний из своих концов — не `CustomLose`. Причина 4 и конец от ответа станции (причина 0) — успех, хотя
    /// экран выглядит поражением.
    pub fn end_success(&self, sid: ShipId) -> bool {
        let Some(g) = self.ai.game_end.as_ref() else {
            return false;
        };
        let lost = g.reason == 0
            && match g.custom.as_ref() {
                Some(c) => !c.win,
                None => (self.ai.events.iter().rev())
                    .find(|e| matches!(e.kind.as_str(), "CustomWin" | "CustomLose"))
                    .is_some_and(|e| e.kind == "CustomLose"),
            };
        let alive = self.ships.contains_key(&sid)
            && !(self.players.values()).any(|p| p.ship == sid && p.dead.is_some());
        g.reason != 2 && !lost && alive
    }

    /// Ключи «победы» при успешном конце игры ([`World::end_success`]) — каждому игроку: `BUMMER` (ни одного успешного задания в старом
    /// списке), `CHAMPION` (очки ≥ 50 000), `DOLGOZHID` (очки ≥ 20 000 и день конца ≥ 36 800), `PEACELOVER` (ни одного
    /// убитого корабля), `KIBERMAN` (партия ни разу не загружалась), `SPRINTER` (`(день − 300) / 365 < 7`).
    pub(crate) fn ach_victory(&mut self) {
        let Some(g) = self.ai.game_end.as_ref() else {
            return;
        };
        let end_day = g.day;
        for sid in self.ach_ships() {
            if !self.end_success(sid) {
                continue;
            }
            let pts = self.score_points(sid, true, end_day);
            let Some(s) = self.ships.get(&sid) else {
                continue;
            };
            let bummer = !s.ai.old_quests.iter().any(|q| q.success);
            let peace = s.ai.wins[0] == 0;
            let keys = [
                ("BUMMER", bummer),
                ("CHAMPION", pts >= self.rules.balance.success.champion),
                (
                    "DOLGOZHID",
                    pts >= self.rules.balance.success.long_score
                        && end_day >= self.rules.balance.success.long_day,
                ),
                ("PEACELOVER", peace),
                ("KIBERMAN", self.ai.loads == 0),
                (
                    "SPRINTER",
                    (f64::from(self.day) - 300.0) / 365.0 < self.rules.balance.success.sprint,
                ),
            ];
            for (k, on) in keys {
                if on {
                    self.ach_once(sid, k);
                }
            }
        }
    }

    /// Событие мира (М): разовое `key` каждому игроку партии.
    pub fn ach_world(&mut self, key: &str) {
        for sid in self.ach_ships() {
            self.ach_once(sid, key);
        }
    }

    /// Поле статистики `f` каждого игрока партии `+n` (событие мира).
    pub fn ach_stat_world(&mut self, f: Stat, n: u32) {
        for sid in self.ach_ships() {
            self.ach_stat(sid, f, n);
        }
    }

    /// Сдано задание правительства вида `kind`: `AGENT` +1; квест на доставку — `DELIVERY` +1, защита системы —
    /// `GUARD` +1. Засчитывается сдавшему.
    pub fn ach_quest_handed(&mut self, sid: ShipId, kind: u8) {
        self.ach_add(sid, "AGENT", 1);
        match kind {
            crate::gov::DELIVERY => self.ach_add(sid, "DELIVERY", 1),
            crate::gov_kinds::DEF_SYSTEM => self.ach_add(sid, "GUARD", 1),
            _ => {}
        }
    }

    /// `NODES`: «базовые узлы» игрока не меньше 25 000 — при сдаче узлов и обмене микромодуля на узлы.
    pub fn ach_nodes(&mut self, sid: ShipId) {
        if self
            .ships
            .get(&sid)
            .is_some_and(|s| s.ai.base_nodes >= self.rules.balance.success.nodes)
        {
            self.ach_once(sid, "NODES");
        }
    }

    /// `ILL` (болезни, записи здоровья 1…12) или `NARKOMAN` (стимуляторы, 13…24) — каждая запись была хотя бы раз.
    pub fn ach_health(&mut self, sid: ShipId, stims: bool) {
        let (key, range) = if stims {
            ("NARKOMAN", 12..24)
        } else {
            ("ILL", 0..12)
        };
        let all = self.ships.get(&sid).is_some_and(|s| {
            range
                .clone()
                .all(|k| s.ai.health.days.get(k).is_some_and(|d| d[2] > 0))
        });
        if all {
            self.ach_once(sid, key);
        }
    }

    /// `MASTER`: у игрока `sid` не меньше 6 напарников — при принятии напарничества и постройке пирата.
    pub fn ach_master(&mut self, sid: ShipId) {
        let n = self
            .ships
            .values()
            .filter(|s| s.id != sid && s.ai.partner == sid)
            .count();
        if n >= self.rules.balance.success.followers {
            self.ach_once(sid, "MASTER");
        }
    }

    /// Поле статистики игрока `sid` растёт на `n`; ключ «партия ↑» поднимается до нового значения, `SCIENCE` —
    /// разовое при 3. Не игрок — ничего. Итог — новое значение.
    pub fn ach_stat(&mut self, sid: ShipId, f: Stat, n: u32) -> u32 {
        if !self.ach_player(sid) {
            return 0;
        }
        let Some(s) = self.ships.get_mut(&sid) else {
            return 0;
        };
        let a = &mut s.ai.achievements;
        let v = a.stat(f).saturating_add(n);
        a.set_stat(f, v);
        let v = a.stat(f);
        if let Some(key) = f.key() {
            self.ach_max(sid, key, v);
        } else if f == Stat::Science && v >= self.rules.balance.success.science {
            self.ach_once(sid, "SCIENCE");
        }
        v
    }

    /// Топливо `fuel` от звезды в бак `tank` игрока `sid`: другой бак — счёт заново; ≥ 40 — `SUNFUEL`.
    pub fn ach_sun_fuel(&mut self, sid: ShipId, tank: u32, fuel: u32) {
        if fuel == 0 || !self.ach_player(sid) {
            return;
        }
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        let a = &mut s.ai.achievements;
        if a.stat(Stat::SunTank) != tank {
            a.set_stat(Stat::SunTank, tank);
            a.set_stat(Stat::SunFuel, 0);
        }
        let v = a.stat(Stat::SunFuel).saturating_add(fuel);
        a.set_stat(Stat::SunFuel, v);
        if v >= self.rules.balance.success.sun {
            self.ach_once(sid, "SUNFUEL");
        }
    }

    pub(crate) fn first_landing(&mut self, sid: ShipId, p: PlanetId) {
        let Some(pl) = self.planets.get(&p) else {
            return;
        };
        let (old, empty) = (pl.ai.landed, pl.owner == crate::econ::OWNER_EMPTY);
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        if old || !s.ai.landed.insert(p) {
            return;
        }
        if empty {
            self.ach_explorer(sid);
        }
    }

    /// Первая посадка игрока `sid` на необитаемую планету: профиль поднимается до поля 11, затем +1; поле +1.
    pub fn ach_explorer(&mut self, sid: ShipId) {
        if !self.ach_player(sid) {
            return;
        }
        let v = self.ships[&sid].ai.achievements.stat(Stat::Explorer);
        self.ach_max(sid, "EXPLORER", v);
        self.ach_add(sid, "EXPLORER", 1);
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.achievements
                .set_stat(Stat::Explorer, v.saturating_add(1));
        }
    }

    /// Счётчики партии для передней полосы экрана достижений: 9 ключей «партия ↑» с целью.
    pub fn ach_party(&self, sid: ShipId) -> Vec<(String, u32)> {
        let Some(s) = self.ships.get(&sid) else {
            return Vec::new();
        };
        let a = &s.ai.achievements;
        let mut v: Vec<(String, u32)> = [
            Stat::Asteroids,
            Stat::Fried,
            Stat::Defended,
            Stat::PirateSystems,
            Stat::Hacker,
            Stat::PrisonBail,
            Stat::Drain,
        ]
        .into_iter()
        .filter_map(|f| Some((f.key()?.to_string(), a.stat(f))))
        .collect();
        v.push(("BERTORSLAYER".to_string(), s.ai.dom_wins[6].max(0) as u32));
        v.push(("SIDECHANGER".to_string(), u32::from(a.sides)));
        v
    }

    /// `HATER`: в звёздах коалиции есть обитаемые планеты, и все они к игроку `sid`
    /// «враждебно» (видимое отношение < 10).
    pub fn ach_hater(&mut self, sid: ShipId) {
        if !self.ach_open(sid, "HATER") {
            return;
        }
        let v = crate::ai::view::View::new(self);
        let me = &self.ships[&sid];
        let mut any = false;
        for p in self.planets.values() {
            let coalition = self
                .stars
                .get(&p.star)
                .is_some_and(|st| st.ai.control[0] == crate::ai::view::SIDE_COALITION);
            if !coalition || p.owner == crate::econ::OWNER_EMPTY {
                continue;
            }
            if crate::ai::ranger::planet_relation(&v, p, me) >= self.rules.balance.success.hate {
                return;
            }
            any = true;
        }
        if any {
            self.ach_once(sid, "HATER");
        }
    }

    pub fn ach_sweep(&mut self) {
        for sid in self.ach_ships() {
            let Some(s) = self.ships.get_mut(&sid) else {
                continue;
            };
            let exp = s.ai.exp;
            if let Some(old) = s.ai.achievements.exp_seen.replace(exp)
                && exp > old
            {
                self.ach_add(sid, "OLDFAG", (exp - old).min(i64::from(u32::MAX)) as u32);
            }
        }
        if !self.ach_allowed() {
            return;
        }
        for sid in self.ach_ships() {
            let Some(s) = self.ships.get(&sid) else {
                continue;
            };
            let keys = [
                (s.ai.money >= self.rules.balance.success.money, "MONEY"),
                (
                    s.ai.pirate_rank >= self.rules.balance.success.baron,
                    "BARON",
                ),
                (s.speed >= self.rules.balance.success.speed, "SPEED"),
            ];
            for (on, key) in keys {
                if on {
                    self.ach_once(sid, key);
                }
            }
        }
    }

    /// Проверки раз в сутки: `RATING` — игрок первый в рейтинге с суток 300; `TRANCLUCATORS` — не меньше 10 живых
    /// своих дронов в обычном космосе звезды игрока; `HATER`.
    pub fn ach_sweep_day(&mut self) {
        if !self.ach_allowed() {
            return;
        }
        for sid in self.ach_ships() {
            if self.day >= self.rules.balance.success.rating && self.rating_place(sid).0 == 1 {
                self.ach_once(sid, "RATING");
            }
            let Some(me) = self.ships.get(&sid) else {
                continue;
            };
            let drones = self
                .ships_in_star(me.star)
                .filter(|d| d.id != sid && d.ai.drone.as_ref().is_some_and(|x| x.master == sid))
                .count();
            if drones >= self.rules.balance.success.drones {
                self.ach_once(sid, "TRANCLUCATORS");
            }
            self.ach_hater(sid);
        }
    }

    /// Забрать события профилей с прошлого раза: (корабль игрока, ключ, действие).
    pub fn take_achieved(&mut self) -> Vec<(ShipId, String, Op)> {
        std::mem::take(&mut self.achieved)
    }
}
