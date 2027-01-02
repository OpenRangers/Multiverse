//! Совместная атака с игроком: «да» на просьбу о помощи — обеим сторонам
//! враг и цели орудий; у ИИ — абсолютное следование, у игрока — **ожидающая цель следования** (одна на игрока, в сейве
//! — корневое поле 38), из которой в сутках игрока выходит приказ «следовать».
//!
//! Обратный путь — потом: разговора по щелчку в мире нет.

use crate::ai::queue::Goal;
use crate::model::*;
use crate::targets::{TARGET_SHIP, battle_ready, in_space};

/// Корпус корабля ниже 25 %.
pub(crate) fn hull_low(s: &Ship, limit: f64) -> bool {
    s.gear
        .equipment
        .iter()
        .find(|i| i.kind == crate::speed::HULL)
        .is_some_and(|h| f64::from(h.hp) < limit * f64::from(h.size.max(1)))
}

impl World {
    /// Цели годным орудиям корабля `sid`, до которых `t` достаёт (дальность ≥ расстояния; ракетные — с зарядами):
    /// `t`; остальным орудиям — без цели, если `clear`, иначе как было.
    pub(crate) fn aim_at(&mut self, sid: ShipId, t: ShipId, clear: bool) {
        let (Some(s), Some(target)) = (self.ships.get(&sid), self.ships.get(&t)) else {
            return;
        };
        let d2 = (s.x - target.x).powi(2) + (s.y - target.y).powi(2);
        let set: Vec<Option<(u8, u32)>> = s
            .gear
            .equipment
            .iter()
            .map(|it| {
                let weapon =
                    (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&it.kind);
                if !weapon {
                    return None;
                }
                if battle_ready(self, s, it) && d2 <= self.weapon_range(s, it).powi(2) {
                    Some((TARGET_SHIP, t))
                } else {
                    clear.then_some((0, 0))
                }
            })
            .collect();
        if let Some(s) = self.ships.get_mut(&sid) {
            for (it, x) in s.gear.equipment.iter_mut().zip(set) {
                if let Some(x) = x {
                    it.target = x;
                }
            }
        }
    }

    /// Одна сторона атаки — корабль ИИ `ai`: враг, цели орудий, абсолютное следование за `t` в режиме 1.
    /// Так же атакуют по приказу напарники: игрока это не касается.
    pub(crate) fn mate_attack(&mut self, ai: ShipId, t: ShipId) {
        let order = self
            .ships
            .get_mut(&ai)
            .and_then(|a| crate::ai::help::accept(a, t));
        self.aim_at(ai, t, false);
        if let Some(o) = order {
            self.give_order(ai, o);
        }
    }

    /// Совместная атака корабля ИИ `ai` и корабля игрока `player` на `t`: обеим — враг и цели орудий; ИИ —
    /// «следовать за `t`», режим 1, абсолютно; игроку — приказ «нет» и ожидающая цель `t`; долгий перелёт игрока
    /// прерывается. Тяг ГПСЧ нет.
    pub(crate) fn joint_attack(&mut self, ai: ShipId, player: ShipId, t: ShipId) {
        self.mate_attack(ai, t);
        if let Some(s) = self.ships.get_mut(&player) {
            s.ai.enemy = t;
        }
        self.aim_at(player, t, false);
        if self.ships.get(&player).is_some_and(|s| s.speed > 0.0) {
            self.give_order(player, Order::none());
            self.follow_targets.insert(player, t);
        }
        if let Some(p) = self.players.values_mut().find(|p| p.ship == player) {
            p.auto = false;
        }
    }

    /// Сутки игроков до их решений: враг в другой звезде снимается; ожидающая цель в обычном космосе той же
    /// звезды при игроке в космосе — приказ «следовать», режим 1, не абсолютно, орудиям в дальности — цель, прочим —
    /// нет; иначе ожидающая цель снимается. Корпус ниже 25 % — многодневный перелёт останавливается.
    pub(crate) fn player_follow_day(&mut self) {
        let ships: std::collections::BTreeSet<ShipId> = self
            .players
            .values()
            .map(|p| p.ship)
            .chain(self.follow_targets.keys().copied())
            .collect();
        for sid in ships {
            let Some(s) = self.ships.get(&sid) else {
                continue;
            };
            let star = s.star;
            // Упакованный дрон — враг в другой звезде.
            let enemy_away = self.packed_drone(s.ai.enemy)
                || (self.ships.get(&s.ai.enemy))
                    .is_some_and(|e| s.ai.enemy != 0 && (e.star != star || e.hyper));
            let on_packed =
                in_space(s) && s.ai.script_absolute == 0 && self.order_on_packed(&s.order);
            let low_hull = hull_low(s, self.rules.balance.voyage.hull);
            if enemy_away && let Some(s) = self.ships.get_mut(&sid) {
                s.ai.enemy = 0;
            }
            if on_packed && let Some(s) = self.ships.get_mut(&sid) {
                s.order = Order::none().keeping_point(&s.order);
                s.ai.absolute = false;
            }
            if low_hull && let Some(p) = self.players.values_mut().find(|p| p.ship == sid) {
                p.auto = false;
            }
            let Some(t) = self.follow_targets.get(&sid).copied() else {
                continue;
            };
            let me_in_space = self.ships.get(&sid).is_some_and(in_space);
            let here = self
                .ships
                .get(&t)
                .is_some_and(|x| x.star == star && in_space(x));
            if here && me_in_space {
                if self.give_order(sid, Goal::Follow(t, 1).order())
                    && let Some(s) = self.ships.get_mut(&sid)
                {
                    s.ai.absolute = false;
                }
                self.aim_at(sid, t, true);
            } else {
                self.follow_targets.remove(&sid);
            }
        }
    }

    /// Конец суток звезды игрока `star`: цель ушла из звезды или из обычного космоса — ожидающая цель
    /// снимается, приказ игрока — «нет».
    pub(crate) fn player_follow_end(&mut self, star: StarId) {
        let gone: Vec<ShipId> = self
            .follow_targets
            .iter()
            .filter(|(sid, _)| self.ships.get(sid).is_some_and(|s| s.star == star))
            .filter(|(_, t)| {
                !self
                    .ships
                    .get(t)
                    .is_some_and(|x| x.star == star && in_space(x))
            })
            .map(|(sid, _)| *sid)
            .collect();
        for sid in gone {
            self.follow_targets.remove(&sid);
            if let Some(s) = self.ships.get_mut(&sid)
                && s.ai.script_absolute == 0
            {
                s.order = Order::none();
            }
        }
    }
}
