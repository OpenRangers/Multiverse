use crate::ai::ranger::planet_relation_any;
use crate::ai::view::{
    FORBIDDEN_CONSTELLATION, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT, OWNER_PIRATES, View,
};
use crate::econ::remap;
use crate::gov::{FailNews, Offer, OldQuest, Quest, QuestRec};
use crate::model::*;
use crate::speed::HULL;

/// Виды заданий.
pub const KILL: u8 = 1;
pub const DEF_SYSTEM: u8 = 3;
pub const DEF_SHIP: u8 = 4;
const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
/// Доли правления `Д` по правлению 0…4 и виду 0…4.
pub(crate) const SHARES: [[f64; 5]; 5] = [
    [0.2, 0.6, 0.8, 0.1, 0.3],
    [0.2, 0.7, 0.8, 0.2, 0.5],
    [0.2, 0.5, 0.8, 0.5, 0.8],
    [0.2, 0.3, 0.8, 0.7, 0.9],
    [0.2, 0.3, 0.8, 0.7, 0.9],
];

fn si(a: i32, b: i32, z: u32) -> i32 {
    if b < a {
        return a;
    }
    (z % (b - a + 1) as u32) as i32 + a
}

fn rnd(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// Блок номеров, сдвиг доли `h` и шаг номера вида.
fn kind_cfg(kind: u8) -> (&'static str, i32, i32) {
    match kind {
        KILL => ("KillShip", 222, 47),
        crate::planet_quest::PLANET_QUEST => ("PlanetQuest", 333, 0),
        DEF_SYSTEM => ("DefSystem", 444, 57),
        _ => ("DefShip", 555, 67),
    }
}

/// Ключ блока номеров вида: `Quest.<блок>`.
pub fn quest_block(kind: u8) -> &'static str {
    match kind {
        0 => "SendLetter",
        k => kind_cfg(k).0,
    }
}

/// Вид корабля для поля `ShipType`: рейнджер, пират, транспорт по подвиду.
fn ship_type_word(k: &Ship) -> &'static str {
    match k.look.label {
        LABEL_RANGER => "Ranger",
        LABEL_PIRATE => "Pirate",
        _ => ["Transport", "Liner", "Diplomat"][usize::from(k.ai.sub_kind.min(2))],
    }
}

/// Поле `ShipType` годится кораблю: ровно `Any` — любому, иначе содержит его вид.
fn ship_type_fits(rec: &QuestRec, k: &Ship) -> bool {
    let t = rec.ship_type.trim();
    t == "Any" || t.contains(ship_type_word(k))
}

/// Поле `ShipRace`: имя владельца цели, у независимого пирата — ещё раса пилота; `Any` — никогда.
fn ship_race_fits(rec: &QuestRec, k: &Ship) -> bool {
    let owner = match k.owner {
        0..=4 => RACES[k.owner as usize],
        6 => "Kling",
        7 => "PirateClan",
        _ => "None",
    };
    let pilot = usize::try_from(k.race).ok().and_then(|r| RACES.get(r));
    let free_pirate =
        k.look.label == LABEL_PIRATE && k.look.pirate_kind == 0 && k.owner == OWNER_PIRATES;
    rec.ship_race.contains(owner)
        || (free_pirate && pilot.is_some_and(|r| rec.ship_race.contains(r)))
}

pub(crate) fn share_frac(seed: i32, den: i32) -> f32 {
    let q = (f64::from(seed) / f64::from(den.max(1))) as f32;
    q.fract()
}

/// Запасённый счёт кораблей звезды в обычном космосе: пересчёт — в конце суток звезды и
/// галактики и при загрузке; рождение доминатора сразу прибавляет 1 к виду 0 ([`World::count_newborn_dominator`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QuestCounts {
    pub pirates: usize,
    pub dominators: usize,
    /// Виды 1…5: рейнджеры с игроками, транспорты, пираты, военные, транклюкаторы.
    #[serde(default)]
    pub regular: usize,
}

impl QuestCounts {
    fn count(&mut self, s: &Ship) {
        if crate::targets::in_space(s) {
            match s.look.label {
                LABEL_PIRATE => self.pirates += 1,
                crate::ai::view::LABEL_DOMINATOR => self.dominators += 1,
                _ => {}
            }
            self.regular += usize::from((1..=5).contains(&s.ship_type));
        }
    }
}

impl World {
    /// Рождён доминатор в звезде `star` — счёт вида 0 сразу +1, где бы новорождённый ни стоял.
    pub(crate) fn count_newborn_dominator(&mut self, star: StarId) {
        if let Some(st) = self.stars.get_mut(&star) {
            st.ai.quest_counts.dominators += 1;
        }
    }

    /// Общий пересчёт после Г6, при загрузке и при постройке станции инвестором.
    pub(crate) fn recount_quest_ships(&mut self) {
        for st in self.stars.values_mut() {
            st.ai.quest_counts = QuestCounts::default();
        }
        for s in self.ships.values() {
            if let Some(st) = self.stars.get_mut(&s.star) {
                st.ai.quest_counts.count(s);
            }
        }
    }

    pub(crate) fn recount_quest_star(&mut self, star: StarId) {
        if let Some(st) = self.stars.get_mut(&star) {
            let mut counts = QuestCounts::default();
            for s in self.ships.values().filter(|s| s.star == star) {
                counts.count(s);
            }
            st.ai.quest_counts = counts;
        }
    }

    fn qn(&self) -> i32 {
        self.day as i32
    }

    /// Доля правления вида: `Frac(f32(зерно / ((N + h) div 10))) < Д`, дробь со знаком (отрицательное зерно —
    /// проходит всегда).
    pub(crate) fn kind_share(&self, p: &Planet, kind: u8) -> bool {
        let (_, h, _) = kind_cfg(kind);
        let gov = usize::from(p.econ.government.min(4));
        share_frac(p.seed, (self.qn() + h) / 10)
            < self.rules.balance.factors.share[gov][usize::from(kind.min(4))] as f32
    }

    /// Предложение одного вида `kind` (1, 3, 4) корабля `sid` у планеты `planet` — доля правления и поиск,
    /// без доставки впереди. `None` — вида нет.
    pub fn gov_kind_offer(&self, sid: ShipId, planet: PlanetId, kind: u8) -> Option<Offer> {
        let s = self.ships.get(&sid)?;
        let p = self.planets.get(&planet)?;
        if s.ai.quests.iter().any(|q| q.kind == kind) || !self.kind_share(p, kind) {
            return None;
        }
        let v = View::new(self);
        match kind {
            KILL => self.kill_offer(&v, s, p),
            DEF_SYSTEM => self.def_system_offer(&v, s, p),
            DEF_SHIP => self.def_ship_offer(&v, s, p),
            crate::planet_quest::PLANET_QUEST => self.tq_offer(&v, s, p),
            _ => None,
        }
    }

    /// Номер задания вида: `Q₀`, ещё раз `Q₀`, затем `Si[0, C − 1](z + шаг·k)`; общие условия и `extra`.
    fn kind_number(
        &self,
        kind: u8,
        s: &Ship,
        from: &Planet,
        extra: &dyn Fn(&QuestRec) -> bool,
    ) -> Option<u16> {
        let recs = match kind {
            KILL => &self.rules.quests.kill,
            DEF_SYSTEM => &self.rules.quests.def_system,
            _ => &self.rules.quests.def_ship,
        };
        let c = recs.len() as i32;
        if c == 0 {
            return None;
        }
        let (_, _, step) = kind_cfg(kind);
        let z = from.seed.wrapping_add(self.qn()) / 10;
        let at = |z: i32| si(0, c - 1, z as u32) as u16;
        let q0 = at(z);
        let race = usize::try_from(s.race).ok().and_then(|r| RACES.get(r));
        let fits = |q: u16| {
            let Some(r) = recs.get(usize::from(q)) else {
                return false;
            };
            let status = r.status.trim();
            crate::gov::race_fits(&r.planet_race, from)
                && r.player_race
                    .as_deref()
                    .is_none_or(|pr| race.is_some_and(|x| pr.contains(x)))
                && !s
                    .ai
                    .old_quests
                    .iter()
                    .any(|o| o.kind == kind && o.number == q)
                && (status.is_empty()
                    || status == "Any"
                    || status.contains(crate::gov::main_career(s)))
                && extra(r)
        };
        [q0, q0]
            .into_iter()
            .chain((1..=c - 2).map(|k| at(z.wrapping_add(step * k))))
            .find(|&q| fits(q))
    }

    fn guard_deadline(&self, s: &Ship, from: &Planet) -> i64 {
        let mut t = f64::from(
            self.rules.balance.quests.guard_base
                + si(
                    -self.rules.balance.quests.guard_spread,
                    self.rules.balance.quests.guard_spread,
                    from.seed as u32,
                ),
        );
        if s.gear.full_effect(24) {
            t = rnd(t / self.rules.balance.quests.health_term) as f64;
        }
        i64::from(self.qn()) + rnd(t * self.rules.balance.difficulty.term(self.ai.difficulty[5]))
    }

    /// Предложение вида с заданием `q` и шагами торга.
    pub(crate) fn kind_offer(
        &self,
        s: &Ship,
        from: &Planet,
        q: Quest,
        m: f64,
        star: StarId,
        dist: i64,
    ) -> Offer {
        let reward = self.quest_reward(s, from, q.kind, m);
        let n = i64::from(self.qn());
        let quest = Quest {
            reward: reward as i32,
            ..q
        };
        Offer {
            step_reward: rnd(reward as f64 * self.rules.balance.quests.bargain_money) as i32,
            step_days: rnd(
                (i64::from(quest.deadline) - n) as f64 * self.rules.balance.quests.bargain_days
            ) as i32,
            quest,
            star,
            dist,
        }
    }

    /// Вид 3 «защитить систему»: звезда заказчика без доминаторов, пиратов ≥ 3 или ровно 2 и один из них целит в
    /// транспорт; номер.
    pub(crate) fn def_system_offer(&self, _v: &View, s: &Ship, from: &Planet) -> Option<Offer> {
        let star = from.star;
        let counts = self.stars.get(&star)?.ai.quest_counts;
        if counts.dominators > 0 {
            return None;
        }
        let pirates = counts.pirates;
        let hunting = self.ships.values().any(|x| {
            x.star == star
                && x.look.label == LABEL_PIRATE
                && matches!(crate::ai::ranger::order_object(&x.order),
                    Some((0, id)) if self.ships.get(&id).is_some_and(|t| t.look.label == LABEL_TRANSPORT))
        });
        if !(pirates >= self.rules.balance.authority.pirates
            || (pirates == self.rules.balance.authority.hunting && hunting))
        {
            return None;
        }
        let number = self.kind_number(DEF_SYSTEM, s, from, &|_| true)?;
        let q = Quest {
            kind: DEF_SYSTEM,
            number,
            deadline: self.guard_deadline(s, from) as i32,
            planet: from.id,
            target: star,
            ..Quest::default()
        };
        Some(self.kind_offer(s, from, q, 1.0, star, 0))
    }

    /// Вид 4 «защитить корабль»: звёзды по расстоянию от звезды игрока `I = 0 … min(20, n − 1)`, корабли по
    /// списку; первый годный корабль с номером.
    pub(crate) fn def_ship_offer(&self, v: &View, s: &Ship, from: &Planet) -> Option<Offer> {
        let list = v.stars_by_dist(s.star);
        let last = list
            .len()
            .saturating_sub(1)
            .min(self.rules.balance.authority.candidates);
        for (i, &star) in list.iter().enumerate().take(last + 1) {
            if !self.guard_star_ok(s.id, star) {
                continue;
            }
            let pirates = self.stars[&star].ai.quest_counts.pirates;
            if pirates == 0 {
                continue;
            }
            let mut ships: Vec<&Ship> = self.ships.values().filter(|x| x.star == star).collect();
            ships.sort_by_key(|x| x.list_pos);
            for k in ships {
                if !self.guarded_fits(v, k, from, i, pirates) {
                    continue;
                }
                let here = if i == 0 { "Yes" } else { "No" };
                let extra = |r: &QuestRec| {
                    r.in_this_system.as_deref().is_none_or(|x| x.trim() == here)
                        && ship_type_fits(r, k)
                };
                if let Some(number) = self.kind_number(DEF_SHIP, s, from, &extra) {
                    let q = Quest {
                        kind: DEF_SHIP,
                        number,
                        deadline: self.guard_deadline(s, from) as i32,
                        planet: from.id,
                        target: k.id,
                        ..Quest::default()
                    };
                    return Some(self.kind_offer(
                        s,
                        from,
                        q,
                        1.0,
                        star,
                        v.dist_round(s.star, star),
                    ));
                }
            }
        }
        None
    }

    /// Звезда годна для вида 4: без доминаторов, не созвездие 20, созвездие открыто.
    fn guard_star_ok(&self, sid: ShipId, star: StarId) -> bool {
        (self.stars.get(&star)).is_some_and(|st| st.ai.quest_counts.dominators == 0)
            && self.quest_star_open(sid, star)
    }

    /// Не созвездие 20, созвездие открыто. У вида 1 доминаторы в звезде не мешают.
    fn quest_star_open(&self, sid: ShipId, star: StarId) -> bool {
        let Some(st) = self.stars.get(&star) else {
            return false;
        };
        let c = st.ai.constellation;
        c != FORBIDDEN_CONSTELLATION
            && self
                .ai
                .constellations
                .iter()
                .find(|x| x.id == c)
                .is_none_or(|x| self.constellation_open_for(Some(sid), x))
    }

    fn quest_player(&self, k: &Ship) -> bool {
        k.human || k.player.is_some()
    }

    /// Корабль годен для охраны.
    pub(crate) fn guarded_fits(
        &self,
        v: &View,
        k: &Ship,
        from: &Planet,
        i: usize,
        pirates: usize,
    ) -> bool {
        let kind_ok = matches!(k.look.label, LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE);
        let script = self.ai.script_ships.iter().any(|x| x.ship == k.id);
        // «Под угрозой» (п. 2): его враг — пират, и цель приказа этого пирата — он сам.
        let enemy_hunts = self.ships.get(&k.ai.enemy).is_some_and(|e| {
            e.look.label == LABEL_PIRATE
                && crate::ai::ranger::order_object(&e.order) == Some((0, k.id))
        });
        let threatened = (k.look.label != LABEL_PIRATE && pirates >= 2) || enemy_hunts;
        let jump_ok = match k.order.kind {
            OrderKind::Jump => {
                let d = (k.order.x - k.x).hypot(k.order.y - k.y);
                rnd(d / (k.speed + 1.0)) + 1 >= self.rules.balance.authority.jump
            }
            _ => true,
        };
        let hull_ok = k
            .gear
            .equipment
            .iter()
            .find(|h| h.kind == HULL)
            .is_some_and(|h| {
                f64::from(h.hp) >= self.rules.balance.authority.hull * f64::from(h.size)
            });
        kind_ok
            && !crate::dom_program::doomed(k)
            && !self.quest_player(k)
            && !script
            && threatened
            && (i == 0 || k.ai.home == from.id)
            && k.owner == from.owner
            && planet_relation_any(v, from, k) >= self.rules.balance.authority.guard
            && jump_ok
            && hull_ok
    }

    /// Вид 1 «уничтожить корабль»: с 666-го дня; звёзды по расстоянию от `I = min(20, n − 1)` вниз до 1, корабли
    /// по списку; первый годный корабль с номером.
    pub(crate) fn kill_offer(&self, v: &View, s: &Ship, from: &Planet) -> Option<Offer> {
        if self.qn() <= self.rules.balance.authority.first {
            return None;
        }
        let list = v.stars_by_dist(s.star);
        let last = list
            .len()
            .saturating_sub(1)
            .min(self.rules.balance.authority.candidates);
        for i in (1..=last).rev() {
            let star = list[i];
            let ok = self.stars.get(&star).is_some_and(|st| {
                st.ai.control[0] != crate::ai::view::SIDE_DOMINATORS && !st.ai.faction
            }) && self.quest_star_open(s.id, star);
            if !ok {
                continue;
            }
            let mut ships: Vec<&Ship> = self.ships.values().filter(|x| x.star == star).collect();
            ships.sort_by_key(|x| x.list_pos);
            for k in ships.into_iter().filter(|k| self.victim_fits(v, k, from)) {
                let extra = |r: &QuestRec| ship_race_fits(r, k) && ship_type_fits(r, k);
                if let Some(number) = self.kind_number(KILL, s, from, &extra) {
                    return Some(self.kill_quest(v, s, from, k, number));
                }
            }
        }
        None
    }

    /// Показанное задание вида 1, 3 или 4 ещё выполнимо ([`World::offer_held`]).
    pub(crate) fn kind_offer_alive(&self, v: &View, sid: ShipId, from: &Planet, q: &Quest) -> bool {
        if q.kind == DEF_SYSTEM {
            let counts = self.stars.get(&q.target).map(|s| s.ai.quest_counts);
            return counts.is_some_and(|c| c.dominators == 0 && c.pirates > 0);
        }
        let Some(k) = self.ships.get(&q.target) else {
            return false;
        };
        if q.kind == DEF_SHIP {
            return !crate::dom_program::doomed(k) && self.guard_star_ok(sid, k.star);
        }
        self.victim_fits(v, k, from)
            && self.quest_star_open(sid, k.star)
            && self.stars.get(&k.star).is_some_and(|st| {
                st.ai.control[0] != crate::ai::view::SIDE_DOMINATORS && !st.ai.faction
            })
    }

    /// Корабль годен целью уничтожения.
    fn victim_fits(&self, v: &View, k: &Ship, from: &Planet) -> bool {
        let script = self.ai.script_ships.iter().any(|x| x.ship == k.id);
        let hull_ok = k
            .gear
            .equipment
            .iter()
            .find(|h| h.kind == HULL)
            .is_some_and(|h| {
                f64::from(h.hp) >= f64::from(h.size) / self.rules.balance.authority.healthy
            });
        if !matches!(k.look.label, LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE)
            || self.quest_player(k)
            || crate::dom_program::doomed(k)
            || script
            || !hull_ok
        {
            return false;
        }
        // Видимое отношение к кораблю любого вида: у транспорта и пирата места в списке рейнджеров
        // нет (Ч-38).
        let rel = planet_relation_any(v, from, k);
        let lucky = self.lucky_victim(k.seed);
        match k.look.label {
            // В тюрьме — не цель: у игрока флаг, у NPC срок.
            LABEL_RANGER => rel < self.rules.balance.authority.ranger && !k.ai.jailed(),
            LABEL_TRANSPORT => rel < self.rules.balance.authority.other || lucky,
            _ => (rel < self.rules.balance.authority.other || lucky) && !k.ai.jailed(),
        }
    }

    /// Исключение по зерну корабля: `Frac(f32(зерно / (N + 10))) ≥ 0,99` — частное округлено до 24 бит, как у
    /// доли правления.
    pub(crate) fn lucky_victim(&self, seed: u32) -> bool {
        let part = f64::from(seed as i32)
            / f64::from(self.qn() + self.rules.balance.authority.salt_period);
        f64::from(part as f32).fract() >= self.rules.balance.authority.lucky
    }

    fn kill_quest(&self, v: &View, s: &Ship, from: &Planet, k: &Ship, number: u16) -> Offer {
        let w = self.quest_wealth(s);
        let wt = self.quest_wealth(k);
        let half = (w as i64 / self.rules.balance.authority.light) as f64;
        let dist = self.star_dist(s.star, k.star).unwrap_or(0.0);
        let mut t = (self.rules.balance.quests.kill_base
            + rnd(remap(
                wt,
                half,
                self.rules.balance.authority.heavy * w,
                0.0,
                self.rules.balance.quests.kill_extra,
            ) + dist)) as f64;
        if s.gear.full_effect(24) {
            t = rnd(t * self.rules.balance.quests.health_term) as f64;
        }
        let deadline = i64::from(self.qn())
            + rnd(t / self.rules.balance.difficulty.term(self.ai.difficulty[5]));
        let m = remap(
            wt,
            half,
            self.rules.balance.authority.heavy * w,
            self.rules.balance.quests.kill_low,
            self.rules.balance.quests.kill_high,
        );
        let q = Quest {
            kind: KILL,
            number,
            deadline: deadline as i32,
            planet: from.id,
            target: k.id,
            ..Quest::default()
        };
        self.kind_offer(s, from, q, m, k.star, v.dist_round(s.star, k.star))
    }

    /// Гибель корабля `id`: у каждого игрока — вид 1 успех, если это его цель; вид 4 — провал или (после успеха)
    /// цель := нет; вид 3 — провал, если это транспорт в обычном космосе охраняемой звезды.
    pub fn quest_ship_died(&mut self, id: ShipId) {
        let Some(dead) = self.ships.get(&id) else {
            return;
        };
        // Охрана звезды: транспорт в обычном космосе; поставленный «в очередь на гибель» (скрипт,
        // самоликвидация, долгая стоянка) и пристыкованный задания не проваливают.
        let transport_here = dead.look.label == LABEL_TRANSPORT
            && !dead.hyper
            && dead.planet.is_none()
            && dead.docked.is_none()
            && !crate::dom_program::doomed(dead);
        let star = dead.star;
        let full = self.full_ship_name(id);
        let owners: Vec<ShipId> = self
            .ships
            .values()
            .filter(|s| self.quest_player(s) && !s.ai.quests.is_empty())
            .map(|s| s.id)
            .collect();
        let main = self
            .planets
            .values()
            .find(|p| p.ai.main_pirate)
            .map(|p| p.id);
        for sid in owners {
            // Имена цели — пока корабль ещё есть: особый текст охраны и текст сдачи задания из старого сохранения,
            // где его не собирали.
            let own = self.ships.get(&sid).map_or(&[][..], |s| &s.ai.quests);
            let (mut special, mut end) = (Vec::new(), Vec::new());
            for q in own.iter().filter(|q| q.target == id) {
                match q.kind {
                    DEF_SHIP if q.done => special.push((q.number, self.quest_special_text(sid, q))),
                    KILL if !q.done && q.end.is_empty() => {
                        end.push((q.number, self.quest_end_text(sid, q, 0)));
                    }
                    _ => {}
                }
            }
            let mut failed = Vec::new();
            let mut done = Vec::new();
            let mut cleared = false;
            if let Some(s) = self.ships.get_mut(&sid) {
                for i in (0..s.ai.quests.len()).rev() {
                    let q = &mut s.ai.quests[i];
                    match q.kind {
                        KILL if q.target == id && !q.done => {
                            q.done = true;
                            q.target = 0;
                            if let Some((_, t)) = end.iter().find(|(n, _)| *n == q.number) {
                                q.end.clone_from(t);
                            }
                            done.push(q.clone());
                        }
                        DEF_SHIP if q.target == id && q.done => {
                            q.target = 0;
                            if let Some((_, t)) = special.iter().find(|(n, _)| *n == q.number) {
                                q.special.clone_from(t);
                            }
                            cleared = true;
                        }
                        DEF_SHIP if q.target == id => failed.push(s.ai.quests.remove(i)),
                        DEF_SYSTEM if transport_here && q.target == star && !q.done => {
                            failed.push(s.ai.quests.remove(i));
                        }
                        _ => {}
                    }
                }
            }
            // Успех вида 1: новость `Successful.KillShip`, сообщение вида 3; цели ИИ пересчитываются.
            for q in &done {
                let planet = self
                    .planets
                    .get(&q.planet)
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                self.quest_news(
                    sid,
                    "GalaxyNews.Quest.Successful.KillShip",
                    &[("Planet", planet), ("Ship", full.clone())],
                );
                self.quest_message(sid, q, 3);
            }
            for q in failed {
                let key = if q.kind == DEF_SHIP {
                    "GalaxyNews.Quest.Failure.DeadDefShip"
                } else {
                    "GalaxyNews.Quest.Failure.DeadShipInDefSystem"
                };
                self.fail_quest_news(sid, &q, main, FailNews::Dead(key, full.clone(), star));
            }
            if !done.is_empty() || cleared {
                self.refresh_aims(sid);
            }
        }
    }

    /// Сдача видов 1, 3, 4 у заказчика: первое выполненное задание этой планеты. Деньги, опыт с базой вида,
    /// отношения и старый список — как у доставки; текст `Quest.<блок>.<Q>.End` (у вида 4 без цели — `Special`).
    pub(crate) fn hand_in_kind(
        &mut self,
        sid: ShipId,
        planet: PlanetId,
    ) -> Option<crate::gov::Handed> {
        let s = self.ships.get(&sid)?;
        let qi =
            s.ai.quests
                .iter()
                .position(|q| q.kind != 0 && q.done && q.planet == planet)?;
        let p = self.planets.get(&planet)?;
        let (seed, pirate) = (p.seed, p.owner == OWNER_PIRATES);
        let quest = s.ai.quests[qi].clone();
        let recs = match quest.kind {
            KILL => &self.rules.quests.kill,
            DEF_SYSTEM => &self.rules.quests.def_system,
            _ => &self.rules.quests.def_ship,
        };
        let race = recs
            .get(usize::from(quest.number))
            .map(|r| r.planet_race.clone())
            .unwrap_or_default();
        let base = self
            .rules
            .quests
            .points
            .get(usize::from(quest.kind))
            .copied()
            .unwrap_or(300);
        let base = if quest.kind == crate::planet_quest::PLANET_QUEST {
            self.rules.balance.authority.points
        } else {
            base
        };
        let points = self.quest_points(seed, base);
        let block = quest_block(quest.kind);
        let (key, text) = if race.contains("OnlyNonPirate") && pirate {
            ("Quest.GenericCongratPirate".to_string(), String::new())
        } else if race.contains("OnlyPirate") && !pirate {
            ("Quest.GenericCongratCoal".to_string(), String::new())
        } else if quest.kind == DEF_SHIP && quest.target == 0 {
            let key = format!("Quest.{block}.{}.Special", quest.number);
            (key, quest.special.clone())
        } else {
            let key = format!("Quest.{block}.{}.End", quest.number);
            (key, quest.end.clone())
        };
        let s = self.ships.get_mut(&sid)?;
        s.ai.quests.remove(qi);
        s.ai.money =
            (i64::from(s.ai.money) + i64::from(quest.reward)).clamp(0, i64::from(u32::MAX)) as u32;
        s.ai.exp += points;
        s.ai.free_exp += points;
        s.ai.old_quests.push(OldQuest {
            text: quest.text.clone(),
            planet: quest.planet,
            kind: quest.kind,
            number: quest.number,
            success: true,
            rejected: false,
        });
        self.quest_event(sid, &quest, points);
        self.reward_relations(sid, planet, pirate);
        self.quest_message(sid, &quest, 4);
        let text = if quest.kind == crate::planet_quest::PLANET_QUEST && text.is_empty() {
            self.tq_success_text(quest.number)
        } else {
            text
        };
        let award = self.quest_award(sid, planet, &quest);
        Some(crate::gov::Handed {
            quest,
            key,
            points,
            text,
            award,
        })
    }
}
