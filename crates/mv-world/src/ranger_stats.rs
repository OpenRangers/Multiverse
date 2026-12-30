//! Показатели рейнджеров галактики: средний и наибольший капитал, средняя и наибольшая
//! сила. От них зависят бюджеты рождённых кораблей, деньги заданий, выкупы, «догнать по богатству и силе».
//!
//! Пересчёт — в конце суток галактики (после станций): сначала капитал, затем сила. У новой галактики стартовые
//! значения 3 000, 3 000, 1, 1; на этапе 4 после каждого рождённого рейнджера — только сила.
//!
//! После разгрома коалиции к рейнджерам добавляются независимые пираты: в средний капитал и во все числа силы,
//! но не в наибольший капитал.
//!
use crate::ai::power::strength_of;
use crate::ai::view::{LABEL_PIRATE, OWNER_PIRATES, View};
use crate::aidata::ShipMeasures;
use crate::model::*;

impl World {
    /// Снимок показателей корабля с текущими знаменателями галактики.
    pub(crate) fn measure_ship(&self, s: &Ship) -> ShipMeasures {
        self.measure_against(s, self.ai.avg_strength, self.ai.max_strength)
    }

    /// То же с данными средней и наибольшей силой: в слое решений звезды они свои ([`View::avg_strength`]).
    pub(crate) fn measure_against(&self, s: &Ship, avg: f64, max: f64) -> ShipMeasures {
        let wealth = self.wealth(s) as i32;
        let strength = strength_of(self, s) as f32;
        ShipMeasures {
            wealth,
            strength,
            wealth_share: wealth as f32 / self.ai.max_capital.max(1) as f32,
            strength_share: strength / max.max(1e-9) as f32,
            average_share: strength / avg.max(1e-9) as f32,
            free: Some(crate::ai::items::free_space(s)),
        }
    }

    /// У старых слепков движка запомненных показателей ещё нет.
    pub(crate) fn ship_measures(&self, s: &Ship) -> ShipMeasures {
        s.ai.measures.unwrap_or_else(|| self.measure_ship(s))
    }

    /// Полный пересчёт показателей корабля после изменения его состояния; начинается со снаряжения и списка подбора
    /// ([`World::recount_gear`]).
    pub(crate) fn refresh_ship_measures(&mut self, id: ShipId) {
        self.recount_gear(id);
        if let Some(ship) = self.ships.get(&id) {
            let player = self.is_player_ship(ship);
            let measures = self.measure_ship(ship);
            self.ships.get_mut(&id).expect("корабль есть").ai.measures = Some(measures);
            if player {
                self.recount_strength();
            }
        }
    }

    pub(crate) fn refresh_combat_measures(&mut self, battle: &crate::combat::CombatDay) {
        use mv_film::{EventKind, TO_SHIP};
        let targets: std::collections::BTreeSet<_> = battle
            .shots
            .iter()
            .filter(|hit| hit.to_kind == TO_SHIP && hit.damage != 0)
            .map(|hit| hit.to)
            .chain(battle.events.iter().filter_map(|(_, event)| match *event {
                EventKind::AsteroidHit { target, damage, .. }
                | EventKind::StarHeat {
                    ship: target,
                    damage,
                    ..
                }
                | EventKind::MissileHit {
                    target,
                    damage,
                    to_kind: TO_SHIP,
                    ..
                } if damage > 0 => Some(target),
                _ => None,
            }))
            .collect();
        for id in targets {
            self.refresh_ship_measures(id);
        }
    }

    pub(crate) fn restore_ship_measures(&mut self) {
        let kept = (self.ai.avg_strength, self.ai.max_strength);
        self.refresh_loaded_measures();
        (self.ai.avg_strength, self.ai.max_strength) = kept;
    }

    fn refresh_loaded_measures(&mut self) {
        let ships = self
            .ships
            .values()
            .chain(self.garrison.values().flatten())
            .collect::<Vec<_>>();
        let measures = crate::parallel::ordered(&ships, 32, |ship| self.measure_ship(ship));
        for (ship, measures) in self
            .ships
            .values_mut()
            .chain(self.garrison.values_mut().flatten())
            .zip(measures)
        {
            ship.ai.measures = Some(measures);
        }
        self.recount_strength();
    }

    /// Богатство корабля: деньги, цены предметов (с корпусом) и артефактов, суммы стоимости трюма; у игрока —
    /// ещё весь его склад и накопленный вклад. Общий склад партии виден каждому игроку.
    pub fn wealth(&self, s: &Ship) -> i64 {
        self.wealth_with_assets(s, self.is_player_ship(s))
    }

    fn wealth_with_assets(&self, s: &Ship, player: bool) -> i64 {
        let items: i64 = s
            .gear
            .equipment
            .iter()
            .chain(&s.gear.artifacts)
            .map(|i| i64::from(i.price))
            .sum();
        let cargo: i64 = s.ai.cargo.iter().map(|c| i64::from(c.cost)).sum();
        let player_assets = if player {
            let owners = self.store_mates(s.id);
            let at_storage = self
                .stored_items
                .iter()
                .filter(|record| owners.contains(&record.ship))
                .map(|record| i64::from(record.item.price))
                .chain(self.storage.iter().filter_map(|record| {
                    (record.count > 0 && owners.contains(&record.ship))
                        .then_some(i64::from(record.price))
                }))
                .sum::<i64>();
            at_storage + crate::talk::deposit_accrued(&s.ai.bank).max(0)
        } else {
            0
        };
        (i64::from(s.ai.money) + items + cargo + player_assets).min(i64::from(i32::MAX))
    }

    /// Рейнджеры рейтинга: список рейнджеров по порядку, живые, без «вне рейтинга».
    fn rated(&self) -> Vec<&Ship> {
        self.rated_by(|id| self.ships.get(&id))
    }

    fn rated_by<'a>(&self, ship: impl Fn(ShipId) -> Option<&'a Ship>) -> Vec<&'a Ship> {
        self.ai
            .ranger_ids
            .iter()
            .filter_map(|&id| ship(id))
            .filter(|s| !s.ai.unrated)
            .collect()
    }

    /// Независимые пираты: только при разгромленной коалиции — пираты подвида 0 с владельцем «пираты» из
    /// списков кораблей всех звёзд, звёзды и корабли по порядку.
    fn free_pirates(&self) -> Vec<&Ship> {
        self.free_pirates_by(|id| self.ships.get(&id))
    }

    fn free_pirates_by<'a>(&self, ship: impl Fn(ShipId) -> Option<&'a Ship>) -> Vec<&'a Ship> {
        if !self.coalition_beaten() {
            return Vec::new();
        }
        let v = View::new(self);
        self.stars
            .keys()
            .flat_map(|&st| v.ships_in(st).iter())
            .filter_map(|&id| ship(id))
            .filter(|s| {
                s.look.label == LABEL_PIRATE && s.ai.sub_kind == 0 && s.owner == OWNER_PIRATES
            })
            .collect()
    }

    /// Средний и наибольший капитал: наибольший — строго больший заменяет, средний — `Round(сумма / число)`
    /// с частным в `f32`; независимые пираты — только в средний. Пустой список — значения прежние.
    pub fn recount_capital(&mut self) {
        self.recount_capital_for(None);
    }

    pub fn recount_loaded_capital(&mut self) {
        self.recount_capital_for(self.local_ship);
        self.refresh_loaded_measures();
    }

    fn recount_capital_for(&mut self, local: Option<ShipId>) {
        let list = self.rated();
        let free = self.free_pirates();
        if list.is_empty() && free.is_empty() {
            return;
        }
        let (mut sum, mut max) = (0i64, 0i64);
        let n = list.len() + free.len();
        let mut all = list.iter().copied().map(|s| (s, true)).collect::<Vec<_>>();
        all.extend(free.into_iter().map(|s| (s, false)));
        let remembered = crate::parallel::ordered(&all, 64, |&(s, rated)| {
            let player = if rated {
                local.map_or_else(|| self.is_player_ship(s), |id| id == s.id)
            } else {
                self.is_player_ship(s)
            };
            (s.id, self.wealth_with_assets(s, player))
        });
        for (i, &(_, value)) in remembered.iter().enumerate() {
            sum += value;
            if i < list.len() && value > max {
                max = value;
            }
        }
        let avg = f64::from((sum as f64 / n as f64) as f32).round_ties_even();
        let rated = !list.is_empty();
        // Пересчёт капитала обновляет W, но не запомненные доли.
        for (id, wealth) in remembered {
            if let Some(m) = self.ships.get_mut(&id).and_then(|s| s.ai.measures.as_mut()) {
                m.wealth = wealth as i32;
            }
        }
        self.ai.avg_capital = self
            .ai
            .fixed_capital
            .unwrap_or(avg.min(f64::from(i32::MAX)) as i32);
        if rated {
            self.ai.max_capital = max as i32;
        }
    }

    /// Средняя и наибольшая сила: сумма в `f32` по одному прибавлению, частное в `f32`; наибольшая — строго
    /// большая заменяет. Пустой список — значения прежние.
    pub fn recount_strength(&mut self) {
        let Some((avg, max, hull_level)) = self.strength_by(|id| self.ships.get(&id)) else {
            return;
        };
        self.ai.avg_strength = avg;
        self.ai.max_strength = max;
        self.ai.strongest_hull_level = Some(hull_level);
    }

    /// Средняя сила, наибольшая сила и уровень корпуса сильнейшего рейнджера по кораблям `ship` (мир или слой решений
    /// звезды); `None` — считать не по кому.
    pub(crate) fn strength_by<'a>(
        &self,
        ship: impl Fn(ShipId) -> Option<&'a Ship>,
    ) -> Option<(f64, f64, i32)> {
        let mut list = self.rated_by(&ship);
        let rated = list.len();
        list.extend(self.free_pirates_by(&ship));
        if list.is_empty() {
            return None;
        }
        let (mut sum, mut max) = (0f32, 0f32);
        let mut best_ranger = None;
        // Складываем строго по списку. Даже дерево попарных сумм в f32
        // способно поменять рейтинг и следующий ход.
        let values = crate::parallel::ordered(&list, 96, |s| {
            s.ai.measures
                .map_or_else(|| strength_of(self, s) as f32, |m| m.strength)
        });
        for (index, (s, x)) in list.iter().zip(values).enumerate() {
            sum += x;
            if x > max {
                max = x;
            }
            if index < rated && best_ranger.is_none_or(|(best, _)| x > best) {
                best_ranger = Some((x, *s));
            }
        }
        let n = list.len() as f32;
        let hull_level = best_ranger
            .and_then(|(_, s)| {
                s.gear
                    .equipment
                    .iter()
                    .find(|i| i.kind == crate::speed::HULL)
            })
            .map_or(4, |h| i32::from(h.tech));
        Some((f64::from(sum / n), f64::from(max), hull_level))
    }
}
