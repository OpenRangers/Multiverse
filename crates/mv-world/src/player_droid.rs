//! Суточный ремонт корпуса дроидом.

use super::{
    buy,
    rng::ShipRng,
    view::{DROID, LABEL_DOMINATOR, View},
};
use crate::effects::{BLOCK_DROID, effect};
use crate::model::*;
use crate::scripts::events::ON_DROID_REPAIR;
use crate::speed::HULL;
use mv_script::Value;

pub(super) fn droid_repair(v: &View, s: &Ship) -> Option<i32> {
    let (w, hp) = v.hull_points(s)?;
    if hp >= w {
        return None;
    }
    let d = usable_droid(v, s)?;
    Some(hp + droid_repair_points(v.w, s, d).min(w - hp))
}

/// Проверка блокировки дроида не прошла: `U + 0,01 < сила`. Тяга — у вызывающего.
pub(super) fn blocks_droid(v: &View, s: &Ship, draw: f64) -> bool {
    draw + v.w.rules.balance.conduct.block < f64::from(effect(s, BLOCK_DROID))
}

/// Корпус после артефактов-дроидов при сработавшей блокировке: только их прибавка, без
/// второй `U` и без износа дроида; прибавки нет — `None`.
pub(super) fn artifact_heal(v: &View, s: &Ship) -> Option<i32> {
    let (w, hp) = v.hull_points(s)?;
    let add = artifact_repair(v.w, s).clamp(0, (w - hp).max(0));
    (add > 0).then_some(hp + add)
}

impl World {
    /// До ограничения недостающей прочностью и до событий.
    pub(crate) fn ship_droid_repair(&self, s: &Ship) -> i32 {
        usable_droid(&View::light(self), s).map_or(0, |d| droid_repair_points(self, s, d))
    }
}

fn droid_repair_points(w: &World, s: &Ship, d: &GearItem) -> i32 {
    (i32::from(d.droid) + w.ship_bonus(s, "bonDroid") + artifact_repair(w, s)).max(0)
}

fn artifact_repair(w: &World, s: &Ship) -> i32 {
    w.artifact_bonus(s, 16, ("kArtefactDroid", 10.0), ("kArtefactDroidEx", 10.0))
        .round_ties_even() as i32
}

fn usable_droid<'a>(v: &View, s: &'a Ship) -> Option<&'a GearItem> {
    s.gear
        .equipment
        .iter()
        .find(|i| i.kind == DROID && i.installed && !i.broken && v.w.usable_by_tech(s, i))
}

/// Потеря состояния дроида после успешной проверки ремонта.
pub(crate) fn droid_wear(v: &View, s: &Ship, draw: f64) -> Option<(u32, f64)> {
    if s.look.label == LABEL_DOMINATOR {
        return None;
    }
    let d = usable_droid(v, s)?;
    let skill = buy::skill_of(v.w, s, 2);
    let wear = droid_wear_raw(v.w, s, draw) * v.w.item_fragility(d)
        / (1.0 + v.w.rules.balance.swarm.skill_wear * f64::from(skill));
    Some((d.id, wear.max(0.0)))
}

fn droid_wear_raw(w: &World, s: &Ship, draw: f64) -> f64 {
    let scale = 1.0
        + w.artifact_bonus(
            s,
            16,
            ("kArtefactDroidWear", -0.5),
            ("kArtefactDroidWearEx", -0.17),
        );
    draw * w.rules.balance.swarm.wear * scale
}

pub(super) fn apply_droid_wear(s: &mut Ship, (id, amount): (u32, f64)) {
    if let Some(droid) = s
        .gear
        .equipment
        .iter_mut()
        .find(|i| i.kind == DROID && i.id == id)
    {
        droid.condition -= amount;
        if droid.condition < 0.0 {
            droid.broken = true;
        }
    }
}

impl World {
    /// Ремонт дроидом и утечка бака в сутках игрока ([`World::player_day`]), до износа и здоровья: отметка здоровья за
    /// тот же номер суток не даёт повтора.
    pub(crate) fn player_droid_ship_day(&mut self, id: ShipId) {
        if self.ai.health_done.get(&id) == Some(&self.day) {
            return;
        }
        self.repair_by_droid(id);
        self.charge_flagship(id);
        self.player_leak(id);
    }

    /// При выборе предложений уже нужен генератор после ремонта. События и износ
    /// применяются единожды при записи решений в мир, в тот же ход станции.
    pub(crate) fn station_after_repair(&self, s: &mut Ship) -> u32 {
        let mut rng = ShipRng(s.ai.rng);
        let v = View::light(self);
        if let Some(hp) = droid_repair(&v, s) {
            let repaired = if self.droid_blocked(s, &mut rng) {
                artifact_heal(&v, s)
            } else {
                rng.unit();
                Some(hp)
            };
            if let Some(hp) = repaired
                && let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL)
            {
                h.hp = hp;
            }
        }
        rng.0
    }

    fn droid_blocked(&self, s: &Ship, rng: &mut ShipRng) -> bool {
        rng.unit() + self.rules.balance.swarm.block < f64::from(effect(s, BLOCK_DROID))
    }

    /// Общий порядок дроида для игрока и станции. Вызов станции уже внутри её единственного хода. Игрока дроид чинит и в
    /// гипере; прочих там лечит свой проход ([`World::after_turns`]).
    pub(crate) fn repair_by_droid(&mut self, id: ShipId) {
        let own = |s: &&Ship| !s.hyper || self.is_player_ship(s);
        let Some(s) = self.ships.get(&id).filter(own) else {
            return;
        };
        let v = View::light(self);
        let Some(hull) = v.hull(s) else {
            return;
        };
        let free = hull.size - hull.hp;
        let Some(droid) = usable_droid(&v, s).filter(|_| free > 0) else {
            return;
        };
        let (hull_id, droid_id) = (hull.id, droid.id);
        let mut rng = ShipRng(s.ai.rng);
        let blocked = self.droid_blocked(s, &mut rng);
        let mut points = if blocked {
            artifact_repair(self, s).clamp(0, free)
        } else {
            droid_repair_points(self, s, droid).min(free)
        };
        self.ships.get_mut(&id).expect("корабль есть").ai.rng = rng.0;
        if !blocked {
            points = self.ship_event(
                id,
                ON_DROID_REPAIR,
                Value::Dword(0),
                Value::Dword(0),
                points,
            );
        }
        if let Some(s) = self.ships.get_mut(&id)
            && let Some(h) = s
                .gear
                .equipment
                .iter_mut()
                .find(|i| i.kind == HULL && i.id == hull_id)
            && h.hp < h.size
        {
            let repaired = points.clamp(0, h.size - h.hp);
            h.hp += repaired;
            if repaired != 0 && !s.is_fixed() {
                self.script_log
                    .push(format!("дроид игрока {id}: +{repaired}"));
            }
        }
        if blocked {
            return;
        }
        self.apply_daily_droid_wear(id, droid_id);
    }

    fn apply_daily_droid_wear(&mut self, id: ShipId, droid: u32) {
        let Some(s) = self.ships.get(&id) else {
            return;
        };
        let mut rng = ShipRng(s.ai.rng);
        let raw = droid_wear_raw(self, s, rng.unit());
        let wear = s
            .gear
            .equipment
            .iter()
            .position(|i| i.kind == DROID && i.id == droid)
            .and_then(|slot| self.battle_wear_x(s, false, slot, raw).map(|x| (slot, x)));
        self.ships.get_mut(&id).expect("корабль есть").ai.rng = rng.0;
        if let Some((slot, wear)) = wear {
            self.finish_item_use(id, crate::wear::Slot::Eq(slot), droid, wear);
        }
    }
}
