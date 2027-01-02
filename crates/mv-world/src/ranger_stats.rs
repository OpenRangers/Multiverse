//! Показатели рейнджеров галактики: средний и наибольший капитал, средняя и наибольшая
//! сила. От них зависят бюджеты рождённых кораблей, деньги заданий, выкупы, «догнать по богатству и силе».
//!
//! Пересчёт — в конце суток галактики (после станций): сначала капитал, затем сила. У новой галактики стартовые
//! значения 3 000, 3 000, 1, 1; на этапе 4 после каждого рождённого рейнджера — только сила.
//!
//! После разгрома коалиции к рейнджерам добавляются независимые пираты: в средний капитал и во все числа силы,
//! но не в наибольший капитал.
//!
use crate::ai::power::{strength_loaded, strength_of};
use crate::ai::view::{LABEL_PIRATE, OWNER_PIRATES, View};
use crate::aidata::ShipMeasures;
use crate::model::*;
use crate::path::r24;

impl ShipMeasures {
    /// Доли богатства и силы: каждое частное — `f32` от точных чисел.
    fn share(&mut self, capital: i32, avg: f64, max: f64) {
        let part = |x: f64, whole: f64| (x / whole) as f32;
        self.wealth_share = part(f64::from(self.wealth), f64::from(capital.max(1)));
        self.strength_share = part(f64::from(self.strength), max.max(1e-9));
        self.average_share = part(f64::from(self.strength), avg.max(1e-9));
    }
}

impl World {
    /// Снимок показателей корабля с текущими знаменателями галактики.
    pub(crate) fn measure_ship(&self, s: &Ship) -> ShipMeasures {
        self.measure_against(s, self.ai.avg_strength, self.ai.max_strength)
    }

    /// То же с данными средней и наибольшей силой: в слое решений звезды они свои ([`View::avg_strength`]).
    pub(crate) fn measure_against(&self, s: &Ship, avg: f64, max: f64) -> ShipMeasures {
        self.measured(s, strength_of(self, s) as f32, avg, max)
    }

    fn measured(&self, s: &Ship, strength: f32, avg: f64, max: f64) -> ShipMeasures {
        let mut m = ShipMeasures {
            wealth: self.wealth(s) as i32,
            strength,
            wealth_share: 0.0,
            strength_share: 0.0,
            average_share: 0.0,
            free: Some(crate::ai::items::free_space(s)),
            defense: Some(crate::ai::power::defense_k_of(self, s) as f32),
        };
        m.share(self.ai.max_capital, avg, max);
        m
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

    /// Показатели задетых в бою — в порядке попаданий и с прочностью сразу после попадания: средняя сила после удара по игроку знает всех, кого задели
    /// раньше. Удар астероида и лечение стрелка не пересчитывают.
    pub(crate) fn refresh_combat_measures(&mut self, battle: &crate::combat::CombatDay) {
        let hits = &battle.struck;
        let player: Vec<bool> = (hits.iter())
            .map(|h| (self.ships.get(&h.0)).is_some_and(|s| self.is_player_ship(s)))
            .collect();
        for (i, &(id, hp)) in hits.iter().enumerate() {
            // До ближайшего попадания по игроку средняя сила прежняя — корабля, задетого и позже, хватит один раз.
            let mut later = i + 1..hits.len();
            let again = if player[i] {
                later.next().is_some_and(|j| hits[j].0 == id)
            } else {
                later
                    .find(|&j| player[j] || hits[j].0 == id)
                    .is_some_and(|j| hits[j].0 == id)
            };
            if again {
                continue;
            }
            let now = self.swap_hull_hp(id, hp);
            self.refresh_ship_measures(id);
            if let Some(now) = now {
                self.swap_hull_hp(id, now);
            }
        }
    }

    /// Ставит корпусу корабля `id` прочность `hp`, итог — прежняя.
    fn swap_hull_hp(&mut self, id: ShipId, hp: i32) -> Option<i32> {
        let gear = &mut self.ships.get_mut(&id)?.gear;
        let hull = (gear.equipment.iter_mut()).find(|i| i.kind == crate::speed::HULL)?;
        Some(std::mem::replace(&mut hull.hp, hp))
    }

    pub(crate) fn restore_ship_measures(&mut self) {
        let kept = (self.ai.avg_strength, self.ai.max_strength);
        self.refresh_all_measures(strength_of);
        (self.ai.avg_strength, self.ai.max_strength) = kept;
    }

    fn refresh_all_measures(&mut self, strength: fn(&World, &Ship) -> f64) {
        let ships = self
            .ships
            .values()
            .chain(self.garrison.values().flatten())
            .collect::<Vec<_>>();
        let (avg, max) = (self.ai.avg_strength, self.ai.max_strength);
        let measures = crate::parallel::ordered(&ships, 32, |ship| {
            self.measured(ship, strength(self, ship) as f32, avg, max)
        });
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
                s.look.label == LABEL_PIRATE && s.look.pirate_kind == 0 && s.owner == OWNER_PIRATES
            })
            .collect()
    }

    /// Средний и наибольший капитал: наибольший — строго больший заменяет, средний — `Round(сумма / число)`
    /// с частным в `f32`; независимые пираты — только в средний. Пустой список — значения прежние.
    pub fn recount_capital(&mut self) {
        self.recount_capital_for(None, false);
    }

    pub fn recount_loaded_capital(&mut self) {
        self.recount_capital_for(self.local_ship, true);
        self.refresh_all_measures(strength_loaded);
        let (wealth, avg, max) = (
            self.ai.max_capital,
            self.ai.avg_strength,
            self.ai.max_strength,
        );
        let all = (self.ships.values_mut()).chain(self.garrison.values_mut().flatten());
        for m in all.filter_map(|s| s.ai.measures.as_mut()) {
            m.share(wealth, avg, max);
        }
    }

    fn recount_capital_for(&mut self, local: Option<ShipId>, loaded: bool) {
        let list = self.rated();
        let free = self.free_pirates();
        if list.is_empty() && free.is_empty() {
            return;
        }
        let (mut sum, mut max, mut richest) = (0i64, 0i64, 0);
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
        for (i, &(id, value)) in remembered.iter().enumerate() {
            sum += value;
            if i < list.len() && value > max {
                (max, richest) = (value, id);
            }
        }
        let avg = sum as f64 / n as f64;
        // При чтении файла частное до `f32` не округляется.
        let avg = if loaded { avg } else { r24(avg) }.round_ties_even();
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
            self.ai.richest = richest;
        }
    }

    /// Средняя и наибольшая сила: сумма в `f32` по одному прибавлению, частное в `f32`; наибольшая — строго
    /// большая заменяет. Пустой список — значения прежние.
    pub fn recount_strength(&mut self) {
        let Some((avg, max, hull_level, strongest)) = self.strength_by(|id| self.ships.get(&id))
        else {
            return;
        };
        self.ai.avg_strength = avg;
        self.ai.max_strength = max;
        self.ai.strongest_hull_level = Some(hull_level);
        self.ai.strongest = strongest;
    }

    /// Рейнджер `id` ушёл из списка посреди суток: был богатейшим или сильнейшим — капитал или сила считаются заново
    /// сразу.
    pub(crate) fn recount_without(&mut self, id: ShipId) {
        if self.ai.richest == id {
            self.recount_capital();
        }
        if self.ai.strongest == id {
            self.recount_strength();
        }
    }

    /// Средняя сила, наибольшая сила, уровень корпуса сильнейшего рейнджера и он сам по кораблям `ship` (мир или слой
    /// решений звезды); `None` — считать не по кому.
    pub(crate) fn strength_by<'a>(
        &self,
        ship: impl Fn(ShipId) -> Option<&'a Ship>,
    ) -> Option<(f64, f64, i32, ShipId)> {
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
        let strongest = best_ranger.map_or(0, |(_, s)| s.id);
        Some((f64::from(sum / n), f64::from(max), hull_level, strongest))
    }
}
