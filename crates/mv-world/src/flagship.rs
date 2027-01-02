//! Флагман: корпус с
//! признаком флагмана — импульсные щиты, энергия, перехватчики.
//!
//! - **Корпус** — [`Capital`] в предмете-корпусе; ставит его скрипт `CapitalShipStats`.
//! - **Сутки корабля** ([`World::flagships_energy`], у игрока сразу после дроида): восстановление энергии.
//! - **Сутки звезды** ([`World::launch_and_wear`], первым делом): выпуск перехватчиков по ручной цели или стратегии.
//!   Цель получает «заходов» и источник.
//! - **Бой звезды** (`combat.rs`): удары на шагах `S div 5`, `2 · (S div 5)`, `3 · (S div 5)`, расход энергии источника на
//!   `4 · (S div 5)`; импульсные щиты — в защите и поглощении попадания.
//! - **Мостик** (клавиша `B`, разговор) — [`bridge`].
//!
//! Выпуск — до ударов тех же суток, приток — после них: за сутки 300 → 281 =
//! 300 − 30 − 3 + 14, у цели сняты 99 прочности и один заход.

use crate::econ::{rd, remap};
use crate::model::*;
use crate::speed::HULL;
use serde::{Deserialize, Serialize};

pub mod bridge;

/// Цена переключения щитов и дыры флагмана.
pub const SWITCH_COST: i32 = 10;
pub const HOLE_COST: i32 = 600;
/// Число проходов перехватчиков: наименьшее, наибольшее, без записи в корпусе.
pub const PASSES_MIN: u8 = 2;
pub const PASSES_MAX: u8 = 10;
pub const PASSES_DEFAULT: u8 = 5;
/// Дальность выбора цели перехватчиков.
pub const RANGE: f64 = 1000.0;
/// Расход энергии источника за проход.
pub const PASS_COST: i32 = 3;

/// Стратегии выбора цели (`BridgeInterceptorsTargetingStrategy<…>`): номер — место в списке.
pub const STRATEGY_KEYS: [&str; 7] = [
    "Manual", "HPMax", "HPMin", "StrMax", "DefMax", "DistMin", "DistMax",
];
pub const STRATEGY_MANUAL: u8 = 0;
pub const STRATEGY_HP_MAX: u8 = 1;

/// Хвост корпуса флагмана.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capital {
    pub shields: bool,
    pub interceptors: bool,
    pub energy: i32,
    pub energy_max: i32,
    /// Ручная цель перехватчиков (0 — нет).
    pub target: ShipId,
    /// Стратегия — номер в [`STRATEGY_KEYS`].
    pub strategy: u8,
    /// Число проходов (0 — не записано: [`PASSES_DEFAULT`]).
    pub passes: u8,
}

impl Capital {
    /// Число проходов (без записи — 5).
    pub fn passes(&self) -> u8 {
        self.passes_with(&Default::default())
    }
    fn passes_with(&self, cfg: &crate::balance::Swarm) -> u8 {
        if self.passes == 0 {
            cfg.normal
        } else {
            self.passes.clamp(cfg.pass_min, cfg.pass_max)
        }
    }

    /// Цена выпуска `5 · проходов + 5`.
    pub fn deploy_cost(&self) -> i32 {
        self.deploy_cost_with(&Default::default())
    }
    pub fn deploy_cost_with(&self, cfg: &crate::balance::Swarm) -> i32 {
        cfg.launch * i32::from(self.passes_with(cfg)) + cfg.base
    }
}

fn hull(s: &Ship) -> Option<&GearItem> {
    s.gear.equipment.iter().find(|i| i.kind == HULL)
}

/// Флагманская часть корпуса корабля.
pub fn capital(s: &Ship) -> Option<&Capital> {
    hull(s).and_then(|h| h.capital.as_ref())
}

pub(crate) fn capital_mut(s: &mut Ship) -> Option<&mut Capital> {
    s.gear
        .equipment
        .iter_mut()
        .find(|i| i.kind == HULL)
        .and_then(|h| h.capital.as_mut())
}

/// Признак флагмана корпуса (0 — нет).
pub fn flagship(s: &Ship) -> u8 {
    hull(s).map_or(0, |h| h.flagship)
}

/// Импульсные щиты включены.
pub fn shields_on(s: &Ship) -> bool {
    capital(s).is_some_and(|c| c.shields)
}

/// Перехватчики на корабле: заходов > 0.
pub fn under_swarm(s: &Ship) -> bool {
    s.ai.swarm.0 > 0
}

/// Перехватчики на корабле: `passes` заходов от корабля `source`; нет заходов или источника — `(0, 0)`.
pub(crate) fn set_swarm(t: &mut Ship, passes: i32, source: ShipId) {
    t.ai.swarm = (passes, source);
    t.ai.swarm_paid = false;
}

/// `remap(техника корпуса; 0, 6 → 1, 2)`.
fn tech_factor(w: &World, s: &Ship) -> f64 {
    let cfg = &w.rules.balance.swarm;
    let skill = crate::ai::buy::skill_of(w, s, 2);
    remap(f64::from(skill), 0.0, cfg.tech, 1.0, cfg.power)
}

/// Урон удара перехватчиков: `Round(remap(навык источника «Техника»; 0, 6 → 1, 2) · 25)`, источника нет — 25; по
/// доминатору вида 0 — `max(1, урон div 2)`.
pub fn strike_damage(w: &World, src: Option<&Ship>, target: &Ship) -> i32 {
    let cfg = &w.rules.balance.swarm;
    let base = src.map_or(
        cfg.damage,
        |s| rd(tech_factor(w, s) * f64::from(cfg.damage)),
    );
    if target.look.dominator.is_some_and(|d| d.0 == 0) {
        (base / cfg.divide).max(1)
    } else {
        base
    }
}

/// Приток на панели и в расчёте суток: множитель — тот же навык «Техника».
pub fn energy_gain(w: &World, s: &Ship) -> i32 {
    let Some(h) = hull(s) else {
        return 0;
    };
    let charge = w.rules.balance.swarm.charge;
    rd(
        tech_factor(w, s)
            * remap(f64::from(h.hp), 0.0, f64::from(h.size.max(1)), 0.0, 1.0)
            * charge,
    )
}

/// В обычном космосе: не в гипере, не на планете, не пристыкован.
fn open(s: &Ship) -> bool {
    !s.hyper && s.planet.is_none() && s.docked.is_none()
}

impl World {
    /// Флагманы звезды; в стазисе — только игроков.
    fn flagships(&self, star: StarId) -> Vec<ShipId> {
        let still = self.cheat_stasis();
        self.ships
            .in_star(star)
            .filter(|s| capital(s).is_some() && (!still || self.is_player_ship(s)))
            .map(|s| s.id)
            .collect()
    }

    /// Приток энергии флагмана. У игрока — сразу после ремонта,
    /// пока действуют стимуляторы начавшихся суток.
    pub(crate) fn charge_flagship(&mut self, id: ShipId) {
        let Some(s) = self.ships.get(&id).filter(|s| capital(s).is_some()) else {
            return;
        };
        let add = energy_gain(self, s);
        if let Some(c) = self.ships.get_mut(&id).and_then(capital_mut)
            && c.energy < c.energy_max
        {
            c.energy = c.energy_max.min(c.energy + add);
        }
    }

    /// Игроки получили заряд в собственных сутках, включая подготовку и стазис.
    pub(crate) fn flagships_energy(&mut self, star: StarId) {
        for id in self.flagships(star) {
            if !self.has_player_day(id) {
                self.charge_flagship(id);
            }
        }
    }

    /// После построения путей в порядке списка звезды: выпуск перехватчиков,
    /// затем износ двигателя и артефакта форсажа у того же корабля.
    pub(crate) fn launch_and_wear(&mut self, ids: &[ShipId]) {
        for &id in ids {
            if self.ships.get(&id).and_then(capital).is_some() {
                self.launch_interceptors(id);
                if let Some(c) = self.ships.get_mut(&id).and_then(capital_mut) {
                    c.target = 0;
                }
            }
            self.afterburner_wear(&[id]);
        }
    }

    /// Выпуск перехватчиков корабля `id`: цель — ручная (её проверил мостик, здесь — только что она есть), иначе по
    /// стратегии (у NPC — «больше прочности»). Энергии меньше цены — выпуска нет.
    fn launch_interceptors(&mut self, id: ShipId) {
        let Some(s) = self.ships.get(&id) else {
            return;
        };
        let Some(c) = capital(s).copied().filter(|c| c.interceptors) else {
            return;
        };
        if !open(s) || c.energy < c.deploy_cost_with(&self.rules.balance.swarm) {
            return;
        }
        let manual = self.ships.get(&c.target).map(|t| t.id);
        let strategy = if self.is_player_ship(s) {
            c.strategy
        } else {
            STRATEGY_HP_MAX
        };
        let target = manual.or_else(|| self.strategy_target(id, strategy));
        let Some(t) = target else {
            return;
        };
        let s = self.ships.get_mut(&id).expect("есть");
        if let Some(cm) = capital_mut(s) {
            cm.energy -= cm.deploy_cost_with(&self.rules.balance.swarm);
        }
        if let Some(t) = self.ships.get_mut(&t) {
            set_swarm(t, i32::from(c.passes_with(&self.rules.balance.swarm)), id);
        }
        self.script_log
            .push(format!("флагман {id}: перехватчики на {t}"));
    }

    /// Кандидат в цели перехватчиков корабля `s` по стратегии: годен для ручного выбора и вне
    /// круга урона звезды.
    pub(crate) fn interceptor_candidate(&self, s: &Ship, t: &Ship) -> bool {
        let damage_r = self.stars.get(&s.star).map_or(0.0, |st| st.damage_radius);
        self.interceptor_reach(s, t) && t.x.hypot(t.y) >= damage_r
    }

    /// Корабль для списка «цель вручную»: звезды корабля `s`, в обычном космосе, не он сам, не дальше 1000, не под
    /// перехватчиками. Круг урона звезды здесь не важен.
    pub(crate) fn interceptor_reach(&self, s: &Ship, t: &Ship) -> bool {
        t.id != s.id
            && t.star == s.star
            && open(t)
            && !under_swarm(t)
            && (t.x - s.x).hypot(t.y - s.y) <= self.rules.balance.swarm.range
    }

    /// Враждебная цель для стратегии: у NPC — его отношение к кораблю ≤ «враждебно»; у игрока — отношение
    /// корабля к игроку ≤ «враждебно», или его «враг», или отложенная атака с преследованием.
    fn interceptor_hostile(&self, s: &Ship, t: &Ship) -> bool {
        let v = crate::ai::view::View::new(self);
        if self.is_player_ship(s) {
            crate::ai::relation::relation(&v, t, s) <= self.rules.balance.swarm.foe
                || s.ai.enemy == t.id
                || self.follow_targets.get(&s.id) == Some(&t.id)
        } else {
            crate::ai::relation::relation(&v, s, t) <= self.rules.balance.swarm.foe
        }
    }

    /// Цель по стратегии `strategy` для корабля `id`: лучший кандидат, при равенстве — первый в списке звезды;
    /// «вручную» — никого.
    pub(crate) fn strategy_target(&self, id: ShipId, strategy: u8) -> Option<ShipId> {
        if strategy == STRATEGY_MANUAL || usize::from(strategy) >= STRATEGY_KEYS.len() {
            return None;
        }
        use crate::ai::power;
        let s = self.ships.get(&id)?;
        let v = crate::ai::view::View::new(self);
        // Сила и коэффициент защиты цели — запомненные при последнем пересчёте её показателей, броня — из записи корпуса:
        // без бонуса «корпус», артефактов брони и кислоты. Манёвр — действующий.
        let score = |t: &Ship| -> f64 {
            let hp = hull(t).map_or(0, |h| h.hp);
            let d = (t.x - s.x).hypot(t.y - s.y);
            match strategy {
                1 => f64::from(hp),
                2 => -f64::from(hp),
                3 => (t.ai.measures)
                    .map_or_else(|| power::strength(&v, t), |m| f64::from(m.strength)),
                4 => {
                    let k = (t.ai.measures.and_then(|m| m.defense))
                        .map_or_else(|| power::defense_k_of(self, t), f64::from);
                    let armor = hull(t).map_or(0, |h| h.armor);
                    let man = f64::from(crate::ai::buy::skill_of(self, t, 1));
                    -(remap(
                        man,
                        0.0,
                        self.rules.balance.swarm.skill,
                        self.rules.balance.swarm.high,
                        self.rules.balance.swarm.low,
                    ) * self.rules.balance.swarm.weight
                        * k
                        - f64::from(armor))
                }
                5 => -d,
                _ => d,
            }
        };
        let mut best: Option<(f64, ShipId)> = None;
        for t in self.ships.listed(s.star) {
            if !self.interceptor_candidate(s, t) || !self.interceptor_hostile(s, t) {
                continue;
            }
            let x = score(t);
            if best.is_none_or(|b| x > b.0) {
                best = Some((x, t.id));
            }
        }
        best.map(|b| b.1)
    }

    /// Сколько кораблей галактики сейчас атакуют перехватчики корабля `id` (`<Count>`).
    pub fn swarm_count(&self, id: ShipId) -> usize {
        self.ships
            .values()
            .filter(|t| under_swarm(t) && t.ai.swarm.1 == id)
            .count()
    }

    /// Отозвать перехватчики с корабля `t`: заходов 0, источник пуст.
    pub(crate) fn call_off(&mut self, t: ShipId) {
        if let Some(t) = self.ships.get_mut(&t) {
            set_swarm(t, 0, 0);
        }
    }

    pub(crate) fn swarm_forget(&mut self, id: ShipId) {
        let player = self.ships.get(&id).is_some_and(crate::death::human);
        for t in self.ships.values_mut() {
            if t.id == id {
                set_swarm(t, 0, 0);
            } else if t.ai.swarm.1 == id {
                let passes = t.ai.swarm.0;
                set_swarm(t, passes, 0);
                t.ai.swarm_paid = player && passes > 0;
            }
            if let Some(c) = capital_mut(t)
                && c.target == id
            {
                c.target = 0;
            }
        }
    }
}
