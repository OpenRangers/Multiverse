use crate::ai::buy::{Shot, weapon_of};
use crate::ai::power::weapon_usable;
use crate::ai::relation::relation;
use crate::ai::view::{
    LABEL_DOMINATOR, LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT, OWNER_DOMINATORS,
    SIDE_DOMINATORS, View,
};
use crate::cmd::Reject;
use crate::missiles::TARGET_MISSILE;
use crate::model::*;

/// Вид цели «корабль».
pub const TARGET_SHIP: u8 = 1;
/// Цель «предмет в космосе» и «астероид».
pub const TARGET_ITEM: u8 = 2;
pub const TARGET_ROCK: u8 = 3;

/// Обычные ракетные орудия: ракеты, торпеда, ракеты с магнитом. Вместе со
/// своими орудиями модов — [`World::missile_gun`].
pub fn is_missile(kind: u8) -> bool {
    matches!(kind, 53 | 64 | 67)
}

/// Корабль в космосе: не на планете, не пристыкован, не в гипере.
pub fn in_space(s: &Ship) -> bool {
    s.planet.is_none() && s.docked.is_none() && !s.hyper
}

/// Годное к бою орудие: надето, не сломано, годно по технологии; ракетному нужен боезапас.
pub fn battle_ready(w: &World, s: &Ship, it: &GearItem) -> bool {
    weapon_usable(w, s, it) && (!w.missile_gun(it) || it.ammo.is_none_or(|a| a.0 > 0))
}

/// Квадрат расстояния.
fn d2(a: &Ship, b: &Ship) -> f64 {
    (a.x - b.x).powi(2) + (a.y - b.y).powi(2)
}

/// Цель орудия: вид (`TARGET_*`) и номер.
pub(crate) type Target = (u8, u32);

/// Цели орудий одного корабля: место в списке снаряжения, номер предмета, цель; прочие орудия — без цели.
pub(crate) type Aims = Vec<(usize, u32, Target)>;

/// Поставить кораблю цели `aims`: у орудий вне списка цель снимается. Орудие — по месту и номеру, сменилось место — по
/// номеру.
pub(crate) fn set_aims(s: &mut Ship, aims: &Aims) {
    for it in s.gear.equipment.iter_mut().filter(|it| is_weapon(it)) {
        it.target = (0, 0);
    }
    point_guns(s, aims);
}

/// Навести орудия списка `aims`, прочие не трогая.
pub(crate) fn point_guns(s: &mut Ship, aims: &Aims) {
    for &(slot, id, t) in aims {
        let gear = &mut s.gear.equipment;
        let k = Some(slot)
            .filter(|&k| gear.get(k).is_some_and(|it| it.id == id))
            .or_else(|| gear.iter().position(|it| it.id == id));
        if let Some(it) = k.and_then(|k| gear.get_mut(k)).filter(|it| is_weapon(it)) {
            it.target = t;
        }
    }
}

/// Снять у корабля цели орудий на корабль `t`.
pub(crate) fn drop_aims_at(s: &mut Ship, t: ShipId) {
    for it in &mut s.gear.equipment {
        if it.target == (TARGET_SHIP, t) {
            it.target = (0, 0);
        }
    }
}

/// Нынешние цели орудий корабля.
pub(crate) fn aims_of(s: &Ship) -> Aims {
    (s.gear.equipment.iter().enumerate())
        .filter(|(_, it)| is_weapon(it) && it.target.0 != 0)
        .map(|(i, it)| (i, it.id, it.target))
        .collect()
}

/// Корабли звезды глазами назначающего цели: в обычном космосе и корабли игроков, по списку звезды.
struct Scene<'a> {
    here: Vec<&'a Ship>,
    players: Vec<&'a Ship>,
    /// Назначающий вышел из группы военной операции в этом же решении.
    left: bool,
}

impl<'a> Scene<'a> {
    fn new(v: &'a View, star: StarId, left: bool) -> Scene<'a> {
        // У лёгкого вида списков звёзд нет.
        let own;
        let mut ids = v.ships_in(star);
        if ids.is_empty() {
            own = View::local_ids(v.w, star);
            ids = &own;
        }
        let ships: Vec<&Ship> = ids.iter().filter_map(|id| v.ship(*id)).collect();
        Scene {
            here: ships.iter().copied().filter(|s| in_space(s)).collect(),
            players: (ships.into_iter())
                .filter(|s| v.w.is_player_ship(s))
                .collect(),
            left,
        }
    }
}

/// Новые цели орудий корабля: слот и цель (`None` — без цели) и генератор корабля после тяг назначения.
type Targets = Vec<(ShipId, Vec<(usize, Option<Target>)>, u32)>;

/// Назначение одного корабля: годные слоты с дальностью и видом выстрела, их цели, генератор корабля.
pub(crate) struct Pick {
    pub(crate) slots: Vec<(usize, f64, Shot)>,
    pub(crate) target: Vec<Option<Target>>,
    pub(crate) count: usize,
    /// Предел назначений включает и негодные надетые орудия.
    limit: usize,
    ///
    ///
    /// Проход по кораблям идёт до конца списка, когда цель уже у всех (доминаторы подвидов 0, 1, 2 и 6); снимается
    /// вместе с проходом.
    unlimited: bool,
    pub(crate) rng: crate::ai::rng::ShipRng,
}

impl Pick {
    fn new(w: &World, s: &Ship) -> Pick {
        // Дальность — общая функция орудия. Транклюкатор берёт годные орудия без проверки боезапаса.
        let drone = s.look.label == crate::drone::LABEL_TRANCLUCATOR;
        // Станция боезапас не проверяет, а сломанные и негодные надетые орудия считает.
        let station = s.is_station() || (6..=13).contains(&s.look.label);
        let slots: Vec<(usize, f64, Shot)> = s
            .gear
            .equipment
            .iter()
            .enumerate()
            .filter(|(_, it)| {
                if station {
                    is_weapon(it) && it.installed
                } else if drone {
                    weapon_usable(w, s, it)
                } else {
                    battle_ready(w, s, it)
                }
            })
            .map(|(i, it)| {
                let shot = weapon_of(w, it).map_or(Shot::Normal, |x| x.0);
                let range = if station && !weapon_usable(w, s, it) {
                    f64::NAN
                } else {
                    w.weapon_range(s, it)
                };
                (i, range, shot)
            })
            .collect();
        let target = vec![None; slots.len()];
        // Подвиды 0, 1, 2 и 6 — босс, «Эквентор», «Ургант», «Бертор» — не прекращают назначение по счётчику.
        let unlimited = w.ai.bosses.contains(&s.id)
            || (s.look.dominator).is_some_and(|d| matches!(d.0, 0 | 1 | 2 | 6));
        Pick {
            slots,
            target,
            count: 0,
            limit: s
                .gear
                .equipment
                .iter()
                .filter(|i| is_weapon(i) && i.installed)
                .count(),
            unlimited,
            rng: crate::ai::rng::ShipRng(s.ai.rng),
        }
    }

    fn aims(&self, s: &Ship) -> Aims {
        (self.slots.iter().zip(&self.target))
            .filter_map(|(x, t)| Some((x.0, s.gear.equipment[x.0].id, (*t)?)))
            .collect()
    }

    pub(crate) fn full(&self) -> bool {
        !self.unlimited && self.count >= self.limit
    }

    /// Свободным орудиям, у которых `t` в дальности, — цель `t`.
    fn free(&mut self, s: &Ship, t: &Ship) {
        let d = d2(s, t);
        for (k, &(_, range, _)) in self.slots.iter().enumerate() {
            if self.full() {
                return;
            }
            if self.target[k].is_none() && d <= range * range {
                self.target[k] = Some((TARGET_SHIP, t.id));
                self.count += 1;
            }
        }
    }

    /// Каждому годному орудию, у которого `t` в дальности, — цель `t`.
    fn every(&mut self, s: &Ship, t: &Ship) {
        let d = d2(s, t);
        for (k, &(_, range, _)) in self.slots.iter().enumerate() {
            if self.full() {
                return;
            }
            if d <= range * range {
                self.target[k] = Some((TARGET_SHIP, t.id));
                self.count += 1;
            }
        }
    }
}

impl World {
    /// Цели орудий станции в её сутки: вне звезды игрока — тяга `U`, стреляет ли
    /// сегодня; в звезде игрока — по `U` на каждое проверенное орудие в проходе астероидов. `rng` — на месте тяги.
    pub(crate) fn station_aims(
        &self,
        v: &View,
        s: &Ship,
        player: bool,
        rng: &mut crate::ai::rng::ShipRng,
    ) -> Aims {
        let roll = if player { 0.0 } else { rng.unit() };
        let mut p = Pick::new(self, s);
        if p.slots.is_empty() {
            return Aims::new();
        }
        let scene = Scene::new(v, s.star, false);
        // «Стреляет ли сегодня» — только о кораблях: снаряды, летящие в станцию, — каждые сутки в любой звезде.
        if player || self.station_fires(s, || roll) {
            self.pick_station(v, s, &scene.here, &mut p);
        }
        self.pick_missiles(s, &mut p);
        self.station_rocks(s, &scene.players, &mut p, rng);
        p.aims(s)
    }

    /// Цели орудий станции `id` вне хода её логики — приказы состояния скрипта,
    /// `ShipFreeFlight(s, 1)`: те же тяги, с тем же сдвигом её генератора.
    pub(crate) fn station_aims_now(&mut self, id: ShipId) {
        let Some(s) = self.ships.get(&id).filter(|s| in_space(s)) else {
            return;
        };
        let mut rng = crate::ai::rng::ShipRng(s.ai.rng);
        let aims = self.station_aims(&View::light(self), s, self.is_player_star(s.star), &mut rng);
        let s = self.ships.get_mut(&id).expect("есть");
        s.ai.rng = rng.0;
        set_aims(s, &aims);
    }

    /// Назначить цели орудиям кораблей звезды `star`, которые не сделали этого в своём решении.
    /// Обычный доминатор под «отключением» целей не назначает, под управлением скрипта — получает их от состояния.
    pub fn assign_targets(&mut self, star: StarId) {
        #[cfg(feature = "starstats")]
        crate::starstats::record(self, star, |c| c.aim_pass += 1);
        let done = std::mem::take(&mut self.ai.aimed);
        self.assign_targets_where(star, false, |w, s| {
            !w.aims_held(s) && !done.contains(&s.id) && !w.script_aimed.contains(&s.id)
        });
        self.script_aimed.clear();
    }

    /// Обычный доминатор, который сам целей не назначает: под «отключением» или под управлением скрипта.
    pub(crate) fn aims_held(&self, s: &Ship) -> bool {
        s.look.label == LABEL_DOMINATOR
            && s.player.is_none()
            && !self.ai.bosses.contains(&s.id)
            && (crate::dom_program::program_on(s) == Some(11)
                || self.ai.scripts_on
                    && (self.script_state_order(s.id))
                        .is_some_and(|o| o != crate::scripts::StateOrder::Ai))
    }

    pub(crate) fn aim_in_turn(
        &self,
        v: &View,
        s: &Ship,
        left: bool,
        rng: &mut crate::ai::rng::ShipRng,
        reveals: &mut Vec<crate::cloak::Reveal>,
    ) -> Option<Aims> {
        let scene = Scene::new(v, s.star, left);
        let p = self.pick_for(v, s, &scene, reveals, Some(rng.0))?;
        rng.0 = p.rng.0;
        Some(p.aims(s))
    }

    /// Цели орудий согласившегося на просьбу о помощи: `t` — каждому годному орудию
    /// корабля `x`, у которого он в дальности; прочие орудия — с прежними целями.
    pub(crate) fn help_aims(&self, x: &Ship, t: &Ship) -> Aims {
        if !in_space(x) || !in_space(t) || x.star != t.star {
            return Aims::new();
        }
        let d = d2(x, t);
        (x.gear.equipment.iter().enumerate())
            .filter(|(_, it)| battle_ready(self, x, it) && d <= self.weapon_range(x, it).powi(2))
            .map(|(i, it)| (i, it.id, (TARGET_SHIP, t.id)))
            .collect()
    }

    pub(crate) fn assign_targets_where(
        &mut self,
        star: StarId,
        forward: bool,
        only: impl Fn(&World, &Ship) -> bool,
    ) {
        let mut out: Targets = Vec::new();
        let mut reveals: Vec<crate::cloak::Reveal> = Vec::new();
        {
            let v = View::light(self);
            let ids: Vec<ShipId> = View::local_ids(self, star);
            let scene = Scene::new(&v, star, false);
            let order: Vec<ShipId> = if forward {
                ids.clone()
            } else {
                ids.iter().rev().copied().collect()
            };
            let mut active = Vec::new();
            for &id in &order {
                let Some(s) = self.ships.get(&id) else {
                    continue;
                };
                let manual = (s.human || s.player.is_some())
                    && !s
                        .player
                        .and_then(|id| self.players.get(&id))
                        .is_some_and(|p| p.autopilot);
                if manual || !in_space(s) || !only(self, s) {
                    continue;
                }
                active.push(s);
            }
            let target = |s: &Ship, reveals: &mut Vec<crate::cloak::Reveal>| {
                let id = s.id;
                let p = self.pick_for(&v, s, &scene, reveals, None)?;
                let after = p.rng.0;
                let all: Vec<usize> = s
                    .gear
                    .equipment
                    .iter()
                    .enumerate()
                    .filter(|(_, it)| {
                        (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&it.kind)
                    })
                    .map(|(i, _)| i)
                    .collect();
                let mut set: Vec<(usize, Option<Target>)> =
                    all.iter().map(|&i| (i, None)).collect();
                for (k, &(slot, _, _)) in p.slots.iter().enumerate() {
                    if let Some(e) = set.iter_mut().find(|e| e.0 == slot) {
                        e.1 = p.target[k];
                    }
                }
                Some((id, set, after))
            };
            // Только доминаторы читают и дополняют раскрытия предыдущих
            // кораблей. В их отсутствие все расчёты целей независимы.
            if active.iter().any(|s| s.look.label == LABEL_DOMINATOR) || active.len() < 48 {
                out.extend(active.iter().filter_map(|s| target(s, &mut reveals)));
            } else {
                out.extend(
                    crate::parallel::ordered(&active, 24, |s| target(s, &mut Vec::new()))
                        .into_iter()
                        .flatten(),
                );
            }
        }
        #[cfg(feature = "starstats")]
        crate::starstats::record(self, star, |c| {
            let n = out
                .iter()
                .flat_map(|(_, set, _)| set)
                .filter(|(_, t)| t.is_some())
                .count();
            c.aimed += n as u64;
            c.aim_sets += u64::from(n > 0);
        });
        for (id, set, rng) in out {
            let Some(s) = self.ships.get_mut(&id) else {
                continue;
            };
            s.ai.rng = rng;
            for (slot, t) in set {
                if let Some(it) = s.gear.equipment.get_mut(slot) {
                    it.target = t.unwrap_or((0, 0));
                }
            }
        }
        for (p, c) in reveals {
            self.reveal_series(p, c);
        }
    }

    fn pick_for(
        &self,
        v: &View,
        s: &Ship,
        scene: &Scene,
        reveals: &mut Vec<crate::cloak::Reveal>,
        rng: Option<u32>,
    ) -> Option<Pick> {
        let (here, players) = (scene.here.as_slice(), scene.players.as_slice());
        // Вышедший из группы в этом решении в проходе по враждебным — уже сам по себе.
        let grouped = !scene.left && v.group_of(s.id).is_some();
        // Отключается только назначение новых целей. Старые снимаются
        // на общих основаниях. Это касается и подготовки.
        if self.boss_holds_fire(s) {
            return None;
        }
        let mut p = Pick::new(self, s);
        if let Some(r) = rng {
            p.rng = crate::ai::rng::ShipRng(r);
        }
        if p.slots.is_empty() {
            return Some(p);
        }
        let label = if s.player.is_some() {
            LABEL_RANGER
        } else {
            s.look.label
        };
        match label {
            LABEL_DOMINATOR => {
                self.pick_dominator(v, s, here, &mut p, reveals);
                self.pick_missiles(s, &mut p);
                self.pick_items(v, s, here, players, &mut p);
                self.pick_rocks(v, s, players, &mut p);
            }
            LABEL_RANGER => {
                self.pick_regular(v, s, here, grouped, &mut p);
                self.pick_missiles(s, &mut p);
                self.pick_rocks(v, s, players, &mut p);
                self.pick_cloaked(s, players, &mut p);
            }
            LABEL_MILITARY if s.ai.sub_kind == 1 => {
                if !self.pick_flagship(v, s, here, grouped, &mut p) {
                    self.pick_missiles(s, &mut p);
                    self.pick_rocks(v, s, players, &mut p);
                    self.pick_items(v, s, here, players, &mut p);
                    self.pick_cloaked(s, players, &mut p);
                }
            }
            LABEL_PIRATE | LABEL_MILITARY | LABEL_TRANSPORT => {
                self.pick_regular(v, s, here, grouped, &mut p);
                self.pick_missiles(s, &mut p);
                self.pick_rocks(v, s, players, &mut p);
                self.pick_items(v, s, here, players, &mut p);
                if s.look.label != LABEL_PIRATE {
                    self.pick_cloaked(s, players, &mut p);
                }
            }
            crate::drone::LABEL_TRANCLUCATOR => {
                if self.pick_drone(v, s, here, &mut p) {
                    self.pick_rocks(v, s, players, &mut p);
                }
            }
            l if (6..=13).contains(&l) || s.is_station() => {
                let player = self.player_stars().contains(&s.star);
                if player || self.station_fires(s, || crate::econ::station_fire_roll(s)) {
                    self.pick_station(v, s, here, &mut p);
                }
                self.pick_missiles(s, &mut p);
                let mut rng = crate::ai::rng::ShipRng(s.ai.rng);
                crate::econ::station_prefix(s, &mut rng);
                self.station_rocks(s, players, &mut p, &mut rng);
            }
            _ => return None,
        }
        Some(p)
    }

    /// Транклюкатор, свободным орудиям по порядку: «враг» хозяина (не сам дрон, в этой звезде и в
    /// космосе); свой «враг»; при бое звезды с доминаторами — каждый доминатор в космосе; каждый корабль в космосе, кроме
    /// себя и хозяина, с `отношением < 10`, своим «врагом» или с «врагом» — дроном. `false` — хозяина нет, назначения
    /// нет (и астероидов тоже).
    fn pick_drone(&self, v: &View, s: &Ship, here: &[&Ship], p: &mut Pick) -> bool {
        let Some(m) = s.ai.drone.as_ref().map(|d| d.master).filter(|&m| m != 0) else {
            return false;
        };
        let enemy = v.ship(m).map_or(0, |x| x.ai.enemy);
        if let Some(e) = here.iter().find(|t| t.id == enemy && t.id != s.id) {
            p.free(s, e);
        }
        if let Some(e) = here.iter().find(|t| t.id == s.ai.enemy && t.id != s.id) {
            p.free(s, e);
        }
        if self.stars.get(&s.star).is_some_and(|st| st.ai.battle) {
            for t in here
                .iter()
                .filter(|t| t.owner == OWNER_DOMINATORS && t.id != s.id)
            {
                p.free(s, t);
            }
        }
        for t in here.iter().filter(|t| t.id != s.id && t.id != m) {
            if p.full() {
                break;
            }
            if relation(v, s, t) < self.rules.balance.projectiles.foe
                || s.ai.enemy == t.id
                || t.ai.enemy == s.id
            {
                p.free(s, t);
            }
        }
        true
    }

    /// Рейнджер, пират, военный, торговец.
    fn pick_regular(&self, v: &View, s: &Ship, here: &[&Ship], grouped: bool, p: &mut Pick) {
        let battle = self.stars.get(&s.star).is_some_and(|st| st.ai.battle);
        if battle {
            for t in here
                .iter()
                .filter(|t| t.owner == OWNER_DOMINATORS && t.id != s.id)
            {
                p.free(s, t);
            }
        }
        let military = s.look.label == LABEL_MILITARY;
        if let Some(e) = here.iter().find(|t| t.id == s.ai.enemy && t.id != s.id)
            && !(military && self.military_spares(v, s, e))
        {
            p.free(s, e);
        }
        if s.look.label == LABEL_TRANSPORT || (military && grouped) {
            return;
        }
        for t in here.iter().filter(|t| t.id != s.id) {
            if p.full() {
                return;
            }
            // Военный в проходе по враждебным своего «врага» пропускает.
            if military && t.id == s.ai.enemy {
                continue;
            }
            if s.ai.truce_with(t.id) {
                continue;
            }
            if s.look.label == LABEL_RANGER
                && (v.group_of(t.id).is_some()
                    || ((t.human || t.player.is_some()) && t.ai.truce_with(s.id)))
            {
                continue;
            }
            let hostile = relation(v, s, t) < self.rules.balance.projectiles.foe
                || s.ai.enemy == t.id
                || t.ai.enemy == s.id;
            if hostile {
                p.every(s, t);
            }
        }
    }

    /// Флагман военных: (1) свой «враг» в этой звезде и в космосе — свободным
    /// орудиям в дальности, кроме рейнджера, которого флагман не трогает ([`World::flagship_spares`]); (2) если флагман
    /// не в группе военной операции — каждый корабль звезды в космосе по порядку списка, не «враг», без перемирия, с
    /// `отношением < 10`: оценка `О = атака / защита · remap(расстояние; 0 → 1,5, дальность → 1)` по первому годному
    /// орудию, у которого `расстояние ≤ дальность`; каждое годное орудие в дальности берёт цель, если `О` больше его
    /// оценки (сначала 0) или цели у него нет. Счётчик растёт только при первой цели орудия. `true` — цель получили все
    /// орудия (ракеты, астероиды и предметы не нужны).
    fn pick_flagship(
        &self,
        v: &View,
        s: &Ship,
        here: &[&Ship],
        grouped: bool,
        p: &mut Pick,
    ) -> bool {
        let mut score = vec![0.0; p.slots.len()];
        // Оценка цели `О = атака / защита · remap(расстояние; 0 → 1,5, дальность → 1)` по первому орудию, у которого цель
        // в дальности; орудия в дальности берут цель, если `О` больше их оценки или цели ещё нет.
        let mut take = |t: &Ship, p: &mut Pick| {
            let d = d2(s, t).sqrt();
            let Some(&(_, range, _)) = p.slots.iter().find(|x| d <= x.1) else {
                return;
            };
            let (attack, defense) = crate::ai::power::attack_defense(v, t);
            let o = attack / defense.unwrap_or(1.0).max(1e-7)
                * crate::speed::lerp_clamped(
                    d,
                    0.0,
                    self.rules.balance.projectiles.flagship,
                    range,
                    1.0,
                );
            for (k, &(_, r, _)) in p.slots.iter().enumerate() {
                if d <= r && (o > score[k] || p.target[k].is_none()) {
                    if p.target[k].is_none() {
                        p.count += 1;
                    }
                    p.target[k] = Some((TARGET_SHIP, t.id));
                    score[k] = o;
                }
            }
        };
        // Свой «враг» — той же оценкой: враждебный с большей `О` может отнять у него орудие.
        if let Some(e) = here.iter().find(|t| t.id == s.ai.enemy && t.id != s.id)
            && !self.flagship_spares(v, s, e)
        {
            take(e, p);
        }
        if !grouped {
            for t in here.iter().filter(|t| t.id != s.id && t.id != s.ai.enemy) {
                if s.ai.truce_with(t.id) || relation(v, s, t) >= self.rules.balance.projectiles.foe
                {
                    continue;
                }
                take(t, p);
            }
        }
        // «Цель у всех» (п. 3): счётчик назначений против числа всех орудий, сломанных и без боезапаса тоже.
        let all = s
            .gear
            .equipment
            .iter()
            .filter(|it| {
                it.installed
                    && (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&it.kind)
            })
            .count();
        p.count >= all
    }

    /// Рейнджер-«враг» (игрок тоже), которого флагман не трогает: цель его
    /// приказа — планета (любой приказ с планетой), родная планета флагмана или планета с расой жителей родной, чьё
    /// видимое отношение к рейнджеру не лучше отношения флагмана; и сам флагмана не атакует орудиями, перехватчиками, шоком или кислотой.
    fn flagship_spares(&self, v: &View, s: &Ship, e: &Ship) -> bool {
        if e.look.label != LABEL_RANGER && e.ship_type != 1 && !self.is_player_ship(e) {
            return false;
        }
        if !matches!(e.order.kind, OrderKind::Land | OrderKind::TakeOff)
            || e.order.obj & OBJ_SHIP_BIT != 0
        {
            return false;
        }
        let Some(pl) = self.planets.get(&e.order.obj) else {
            return false;
        };
        let home_race = self.planets.get(&s.ai.home).map(|h| h.race);
        let to_planet = pl.id == s.ai.home
            || (home_race == Some(pl.race)
                && crate::ai::ranger::planet_relation(v, pl, e) <= relation(v, s, e));
        let shoots = e
            .gear
            .equipment
            .iter()
            .any(|it| it.target == (TARGET_SHIP, s.id));
        let affected = s.ai.effects.iter().any(|effect| {
            matches!(effect.kind, crate::effects::SHOCK | crate::effects::ACID)
                && effect.source == e.id
        });
        let swarm = crate::flagship::under_swarm(s) && s.ai.swarm.1 == e.id;
        to_planet && !(shoots || affected || swarm)
    }

    /// Обычный военный не трогает «врага»-рейнджера, летящего к его планете: то же условие, что у флагмана,
    /// и рейнджер не стреляет ни по нему, ни по кому-то, кроме пиратов, к кому военный не враждебен (`отношение ≥ 10`).
    fn military_spares(&self, v: &View, s: &Ship, e: &Ship) -> bool {
        if !self.flagship_spares(v, s, e) {
            return false;
        }
        !e.gear.equipment.iter().any(|it| {
            it.target.0 == TARGET_SHIP
                && v.ship(it.target.1).is_some_and(|t| {
                    t.id != e.id
                        && t.look.label != LABEL_PIRATE
                        && relation(v, s, t) >= self.rules.balance.projectiles.foe
                })
        })
    }

    fn pick_cloaked(&self, s: &Ship, players: &[&Ship], p: &mut Pick) {
        for t in players {
            if p.full() {
                return;
            }
            if t.star == s.star && in_space(t) && crate::cloak::on_ordinary(self, t, s) {
                p.free(s, t);
            }
        }
    }

    /// Босс, который целей орудиям больше не назначает: Террон после
    /// `TerronWeaponLock` и по пути к звезде, Блазер с планетой посадки. Прежние цели живут по обычным правилам.
    fn boss_holds_fire(&self, s: &Ship) -> bool {
        let boss = |i: usize| self.ai.bosses.get(i) == Some(&s.id) && s.id != 0;
        boss(2) && (self.boss_turn(0) != 0 || self.terron_phase() > 0)
            || boss(0) && self.boss_turn(6) != 0
    }

    /// Доминатор: «враг», затем корабли с отношением ≤ 50, кроме игрока под действующей маскировкой; орудие по площади меняет цель на корабль с большей прочностью корпуса. Счётчик
    /// растёт только с первой целью орудия; цель у всех — подвиды 3, 4, 5 и 7 проход кончают, а ракеты, предметы и
    /// астероиды не нужны никому.
    fn pick_dominator(
        &self,
        v: &View,
        s: &Ship,
        here: &[&Ship],
        p: &mut Pick,
        reveals: &mut Vec<crate::cloak::Reveal>,
    ) {
        if let Some(e) = here.iter().find(|t| t.id == s.ai.enemy && t.id != s.id) {
            p.free(s, e);
        }
        let hp = |id: ShipId| v.ship(id).and_then(hull_hp).unwrap_or(0);
        // «Гатрикс матрица»: цели — любые корабли звезды в обычном космосе, не только враги.
        let insane = crate::dom_program::program_on(s) == Some(8);
        for t in here.iter().filter(|t| t.id != s.id) {
            if p.full() {
                break;
            }
            if !insane && relation(v, s, t) > self.rules.balance.projectiles.dominator {
                continue;
            }
            if self.is_player_ship(t) {
                let (cloaked, rev) = crate::cloak::on_dominator(self, t, s, reveals);
                reveals.extend(rev);
                if cloaked {
                    continue;
                }
            }
            let d = d2(s, t);
            for k in 0..p.slots.len() {
                let (_, range, shot) = p.slots[k];
                if d > range * range {
                    continue;
                }
                match p.target[k] {
                    None => {
                        p.target[k] = Some((TARGET_SHIP, t.id));
                        p.count += 1;
                        if p.full() {
                            break;
                        }
                    }
                    Some((TARGET_SHIP, cur))
                        if shot == Shot::Area
                            && cur != t.id
                            && hull_hp(t).unwrap_or(0) > hp(cur) =>
                    {
                        p.target[k] = Some((TARGET_SHIP, t.id));
                    }
                    _ => {}
                }
            }
        }
        p.unlimited = false;
    }

    /// Стреляет ли сегодня станция звезды без игрока: `U > 0,7`, звезда доминаторская или своей фракции, правило
    /// «станции стреляют всегда». `roll` — её тяга `U`.
    fn station_fires(&self, s: &Ship, roll: impl FnOnce() -> f64) -> bool {
        self.stars
            .get(&s.star)
            .is_some_and(|x| x.ai.control[0] == SIDE_DOMINATORS || x.ai.faction)
            || roll() > self.rules.balance.projectiles.station
            // «Станции стреляют всегда»: после тяги `U`.
            || self.rule_on(23)
    }

    /// Станция: цели — доминаторы и корабли, чьё отношение к станции < 10; станция
    /// своей фракции скрипта не целит корабль с тем же текстом.
    fn pick_station(&self, v: &View, s: &Ship, here: &[&Ship], p: &mut Pick) {
        let own = self.own_faction_text(s.id);
        for t in here.iter().filter(|t| t.id != s.id) {
            if own.is_some() && self.own_faction_text(t.id) == own {
                continue;
            }
            if t.owner == OWNER_DOMINATORS || relation(v, t, s) < self.rules.balance.projectiles.foe
            {
                p.free(s, t);
            }
        }
    }

    pub fn clean_targets(&mut self, star: StarId) {
        let ids: Vec<ShipId> = self.ships.in_star(star).map(|s| s.id).collect();
        for id in ids {
            let Some(s) = self.ships.get(&id) else {
                continue;
            };
            let keep: Vec<bool> = s
                .gear
                .equipment
                .iter()
                .map(|it| {
                    // Одна дальность на все места: у ракетных — с дальностью ракеты и радаром.
                    let range = self.weapon_range(s, it);
                    let near =
                        |p: (f64, f64)| (s.x - p.0).powi(2) + (s.y - p.1).powi(2) <= range * range;
                    let point = match it.target {
                        (TARGET_SHIP, t) => (self.ships.get(&t))
                            .filter(|t| in_space(t))
                            .map(|t| (t.x, t.y)),
                        (TARGET_MISSILE, _) => self.target_point(star, it.target),
                        _ => None,
                    };
                    in_space(s)
                        && !(self.missile_gun(it) && it.ammo.is_some_and(|a| a.0 == 0))
                        && point.is_some_and(near)
                })
                .collect();
            if let Some(s) = self.ships.get_mut(&id) {
                for (it, k) in s.gear.equipment.iter_mut().zip(keep) {
                    if !k {
                        it.target = (0, 0);
                    }
                }
            }
        }
    }

    /// Точка объекта-цели в звезде `star`: корабль — в обычном космосе этой звезды, предмет, астероид, снаряд звезды;
    /// нет объекта — `None`.
    fn target_point(&self, star: StarId, (kind, id): Target) -> Option<(f64, f64)> {
        let st = self.stars.get(&star)?;
        match kind {
            TARGET_SHIP => self
                .ships
                .get(&id)
                .filter(|t| t.star == star && in_space(t))
                .map(|t| (t.x, t.y)),
            TARGET_ITEM => st.items.iter().find(|i| i.id == id).map(|i| (i.x, i.y)),
            TARGET_ROCK => st.asteroids.iter().find(|a| a.id == id).map(|a| a.pos()),
            TARGET_MISSILE => st
                .missiles
                .iter()
                .find(|m| m.id == id)
                .map(|m| (f64::from(m.x), f64::from(m.y))),
            _ => None,
        }
    }

    /// Корабль игрока `sid` для команды цели: не в гипере, в обычном космосе.
    fn aim_ship(&self, sid: ShipId) -> Result<&Ship, Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if s.hyper {
            return Err(Reject::InHyper);
        }
        if !in_space(s) {
            return Err(Reject::Landed);
        }
        Ok(s)
    }

    /// Можно ли кораблю `s` целить корабль `t`: не себя; в обычном космосе той же звезды; не
    /// корабль с ограничением цели 1, если ни он `s`, ни `s` ему не «враг».
    pub(crate) fn ship_aimable(&self, s: &Ship, t: ShipId) -> Result<(), Reject> {
        if t == s.id {
            return Err(Reject::OwnShip);
        }
        let x = self.ships.get(&t).ok_or(Reject::NoTarget)?;
        if x.star != s.star || !in_space(x) {
            return Err(Reject::TargetAway);
        }
        if (6..=13).contains(&x.ship_type) {
            let faction = |owner| match owner {
                0..=4 => Some(0),
                5 => Some(5),
                7 => Some(7),
                _ => None,
            };
            let side = faction(s.owner);
            let forbidden = matches!(
                (side, x.ai.standing),
                (Some(0), 2..=5) | (Some(5), 0) | (Some(7), 6..=8)
            );
            if forbidden
                && (side == faction(x.owner) || !self.ai.script_ships.iter().any(|r| r.ship == t))
            {
                return Err(Reject::TargetForbidden);
            }
        }
        let hidden_series = crate::combat::dom_series(x)
            .and_then(|c| s.ai.chameleon_logic.get(usize::from(c)))
            .is_some_and(|logic| *logic >= 2);
        if (x.ai.target_limit == 1 || hidden_series) && s.ai.enemy != t && x.ai.enemy != s.id {
            return Err(Reject::TargetForbidden);
        }
        Ok(())
    }

    /// Цель `target` орудию места `place` корабля игрока: орудие годно,
    /// объект есть в звезде (корабль — годный к прицелу), `расстояние ≤ дальность` на момент команды.
    pub(crate) fn aim_weapon(
        &mut self,
        sid: ShipId,
        place: u8,
        target: Target,
    ) -> Result<(), Reject> {
        let s = self.aim_ship(sid)?;
        let slot = weapon_at(s, place).ok_or(Reject::NoSlot)?;
        let it = &s.gear.equipment[slot];
        // Негодное — и доминаторское не по знанию техники.
        if !crate::ai::power::weapon_usable(self, s, it) {
            return Err(Reject::Broken);
        }
        if target.0 == TARGET_SHIP {
            self.ship_aimable(s, target.1)?;
        }
        let p = self.target_point(s.star, target).ok_or(Reject::NoTarget)?;
        let far = (s.x - p.0).hypot(s.y - p.1) > self.weapon_range(s, it);
        // Станция (и Террон с днём высадки): и удачное назначение, и «вне дальности» снимают «преследование», приказ
        // движения прежний.
        if target.0 == TARGET_SHIP && self.dockable(target.1) {
            self.follow_targets.remove(&sid);
        }
        if far {
            return Err(Reject::OutOfRange);
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            s.gear.equipment[slot].target = target;
        }
        Ok(())
    }

    /// Щелчок по кораблю `t` при «всех орудиях»: каждое годное орудие, у которого `t` в дальности
    /// (`расстояние ≤ дальность`), получает его целью, прочие — без цели. «Врага» не ставит.
    pub(crate) fn attack_all(&mut self, sid: ShipId, t: ShipId) -> Result<(), Reject> {
        let s = self.aim_ship(sid)?;
        self.ship_aimable(s, t)?;
        let x = &self.ships[&t];
        let d = (s.x - x.x).hypot(s.y - x.y);
        let set: Vec<Option<Target>> = s
            .gear
            .equipment
            .iter()
            .map(|it| {
                is_weapon(it).then(|| {
                    let ok = crate::ai::power::weapon_usable(self, s, it);
                    if ok && d <= self.weapon_range(s, it) {
                        (TARGET_SHIP, t)
                    } else {
                        (0, 0)
                    }
                })
            })
            .collect();
        if let Some(s) = self.ships.get_mut(&sid) {
            for (it, x) in s.gear.equipment.iter_mut().zip(set) {
                if let Some(x) = x {
                    it.target = x;
                }
            }
        }
        Ok(())
    }

    /// Снять цель орудия места `place`.
    pub(crate) fn clear_weapon_target(&mut self, sid: ShipId, place: u8) -> Result<(), Reject> {
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        let slot = weapon_at(s, place).ok_or(Reject::NoSlot)?;
        s.gear.equipment[slot].target = (0, 0);
        Ok(())
    }

    /// Снять цели всех орудий.
    pub(crate) fn clear_targets(&mut self, sid: ShipId) {
        if let Some(s) = self.ships.get_mut(&sid) {
            for it in s.gear.equipment.iter_mut().filter(|it| is_weapon(it)) {
                it.target = (0, 0);
            }
        }
    }

    /// «Атака с преследованием» корабля `t`: цель —
    /// годный к прицелу корабль своей звезды; приказ и цели орудий — в начале суток игрока.
    pub(crate) fn pursue(&mut self, sid: ShipId, t: ShipId) -> Result<(), Reject> {
        let s = self.aim_ship(sid)?;
        self.ship_aimable(s, t)?;
        self.follow_targets.insert(sid, t);
        Ok(())
    }

    /// Приказ по кораблю щелчком: цель — корабль своей звезды в обычном космосе, не сам игрок и не
    /// станция; игрок в обычном космосе. Вид 3 — по отношению цели к игроку: «война» (< 10) — атака, иначе «рядом»;
    /// вид 2 — «атака с преследованием» ([`World::pursue`]); атаку и «на дистанции» по кораблю, которого нельзя целить,
    /// заменяет «рядом». Вид 0 и 1 — приказ следовать (вид 0 / 1) сразу; ожидающая цель атаки снята.
    pub(crate) fn follow_cmd(&mut self, sid: ShipId, t: ShipId, mode: u8) -> Result<(), Reject> {
        let s = self.aim_ship(sid)?;
        if t == s.id {
            return Err(Reject::OwnShip);
        }
        let x = self.ships.get(&t).ok_or(Reject::NoTarget)?;
        if x.is_station() {
            return Err(Reject::NoTarget);
        }
        if x.star != s.star || !in_space(x) {
            return Err(Reject::TargetAway);
        }
        let war = relation(&View::light(self), x, s) < self.rules.balance.projectiles.foe;
        let aimable = self.ship_aimable(s, t).is_ok();
        let mode = match mode {
            3 if war => 2,
            3 => 0,
            m => m,
        };
        if mode == 2 && aimable {
            return self.pursue(sid, t);
        }
        let mode = u32::from(mode == 1 && aimable);
        let locked = s.ai.script_absolute != 0;
        self.follow_targets.remove(&sid);
        // Замок приказов скрипта: щелчок приказа не даёт.
        if locked {
            return Ok(());
        }
        if self.give_order(sid, crate::ai::queue::Goal::Follow(t, mode).order()) {
            Ok(())
        } else {
            Err(Reject::Landed)
        }
    }

    /// Снять «атаку с преследованием»: приказ следовать за её целью — пустой.
    pub(crate) fn pursue_stop(&mut self, sid: ShipId) {
        let Some(t) = self.follow_targets.remove(&sid) else {
            return;
        };
        if let Some(s) = self.ships.get_mut(&sid)
            && s.order.kind == OrderKind::Follow
            && s.order.obj == t
            && s.ai.script_absolute == 0
        {
            s.order = Order::none();
        }
    }
}

/// Орудие (виды 50…67).
fn is_weapon(it: &GearItem) -> bool {
    (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&it.kind)
}

/// Номер в списке снаряжения надетого орудия места `place`.
fn weapon_at(s: &Ship, place: u8) -> Option<usize> {
    s.gear
        .equipment
        .iter()
        .position(|it| it.installed && is_weapon(it) && it.cell & 0x7F == place)
}

/// Прочность корпуса.
pub fn hull_hp(s: &Ship) -> Option<i32> {
    s.gear
        .equipment
        .iter()
        .find(|i| i.kind == crate::speed::HULL)
        .map(|h| h.hp)
}
