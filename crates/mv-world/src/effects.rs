//! Боевые состояния кораблей: у корабля — список «вид, сила, источник», не больше одной
//! записи на вид. Здесь — запись, прибавка и уменьшение, спад и сброс в сутках корабля, чтения (магнит в бонусах —
//! `speed.rs`, кислота в броне — `ai/power.rs`).
//!
//! ИИ читает блок дроида до спада, затем дерево решений видит новое состояние. Состояния кораблей без дерева
//! обновляет общий ход звезды. Карточки эффектов — `infoship.rs`, функция `ShipStatusEffect` — `scripts/api17.rs`.

use crate::model::*;
use crate::speed::HULL;
use serde::{Deserialize, Serialize};

/// Шок: урон раз в сутки звезды.
pub const SHOCK: u8 = 0;
/// Кислота: броня меньше на силу.
pub const ACID: u8 = 1;
/// Магнит: меньше сканер, защита, дальность оружия и радара.
pub const MAGNET: u8 = 2;
/// Блок орудия: выстрел может не состояться.
pub const BLOCK_WEAPON: u8 = 3;
/// Блок дроида: ремонт может не состояться.
pub const BLOCK_DROID: u8 = 4;
/// Усиление: урон по кораблю меньше, его урон больше.
pub const BOOST: u8 = 5;
/// Запрет починки: дороже починка у военной поддержки и флагмана.
pub const NO_REPAIR: u8 = 6;

/// Доля корпуса в прибавке силы по видам 0…6.
pub(crate) const HULL_SHARE: [f64; 7] = [1.0, 1.0, 1.0, 0.3, 0.3, 0.0, 0.0];
/// Замедление накопления по видам 0…6.
pub(crate) const SLOW: [f64; 7] = [0.0, 0.0, 0.1, 0.0, 0.0, 0.025, 0.0];

/// Запись состояния.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: u8,
    pub power: f32,
    /// Корабль-источник (0 — нет).
    #[serde(default)]
    pub source: u32,
}

/// Сила состояния `kind` (0 — записи нет).
pub fn effect(s: &Ship, kind: u8) -> f32 {
    s.ai.effects
        .iter()
        .find(|e| e.kind == kind)
        .map_or(0.0, |e| e.power)
}

/// `Round(сила)` состояния `kind`.
pub fn effect_round(s: &Ship, kind: u8) -> i32 {
    crate::combat::rd(f64::from(effect(s, kind)))
}

/// Прибавка силы `x` состоянию `kind`: `k = 1 + (П / (С · 2) − 1) · h · 0,5` (`П` — вес корпуса,
/// `С` — средний размер корпуса); записи нет — новая с `x / k`, есть — сила `+= (x / k) / (1 + a · сила)`; источник
/// := `source` и у прежней записи.
pub fn add_effect(s: &mut Ship, kind: u8, x: f64, source: u32, avg_hull: f64) {
    add_effect_with(&Default::default(), s, kind, x, source, avg_hull)
}
pub(crate) fn add_effect_with(
    cfg: &crate::balance::Decay,
    s: &mut Ship,
    kind: u8,
    x: f64,
    source: u32,
    avg_hull: f64,
) {
    let i = usize::from(kind.min(6));
    let top = s
        .gear
        .equipment
        .iter()
        .find(|it| it.kind == HULL)
        .map_or(0.0, |h| f64::from(h.size));
    let avg = if avg_hull > 0.0 { avg_hull } else { 500.0 };
    let k = 1.0 + (top / (avg * cfg.reference) - 1.0) * cfg.hull[i] * cfg.weight;
    let add = x / k;
    match s.ai.effects.iter_mut().find(|e| e.kind == kind) {
        Some(e) => {
            let p = f64::from(e.power);
            e.power = (p + add / (1.0 + cfg.slow[i] * p)) as f32;
            e.source = source;
        }
        None => s.ai.effects.push(Effect {
            kind,
            power: add as f32,
            source,
        }),
    }
}

/// Уменьшение силы на `x`: ниже 0 — запись удаляется, ровно 0 остаётся.
pub fn reduce_effect(s: &mut Ship, kind: u8, x: f64) {
    if let Some(i) = s.ai.effects.iter().position(|e| e.kind == kind) {
        let p = f64::from(s.ai.effects[i].power) - x;
        if p < 0.0 {
            s.ai.effects.remove(i);
        } else {
            s.ai.effects[i].power = p as f32;
        }
    }
}

/// Спад за сутки: по списку с конца сила `−=` спад вида; ниже 0 — удаление. Шок — `· 1,5` на каждый
/// годный артефакт корпуса (`hull_arts`), кислота — на каждый артефакт дроида (`droid_arts`) и спад `0,4` при годном
/// дроиде; доминатор вида 0 — шок, кислота, магнит `· 2`.
pub fn decay(s: &mut Ship, droid_ok: bool, hull_arts: usize, droid_arts: usize) {
    let factor = |kind, item| 1.5 + 0.5 * f64::from(u8::from(World::amplified_by(s, kind, item)));
    let (hull, droid) = (factor(10, crate::speed::HULL), factor(16, 47));
    decay_with_artifacts(
        &Default::default(),
        s,
        droid_ok,
        (hull_arts, hull),
        (droid_arts, droid),
    );
}

fn decay_with_artifacts(
    cfg: &crate::balance::Decay,
    s: &mut Ship,
    droid_ok: bool,
    hull: (usize, f64),
    droid: (usize, f64),
) {
    let dom0 = s.look.dominator.is_some_and(|d| d.0 == 0);
    for i in (0..s.ai.effects.len()).rev() {
        let e = s.ai.effects[i];
        let p = f64::from(e.power);
        let mut d = match e.kind {
            SHOCK | MAGNET => cfg.shock * p + cfg.shock_base,
            ACID if droid_ok => cfg.acid_droid,
            ACID => cfg.acid,
            BLOCK_WEAPON | BLOCK_DROID => p + 1.0,
            BOOST => cfg.boost * p + cfg.boost_base,
            _ => cfg.block * p + cfg.block_base,
        };
        let (arts, factor) = match e.kind {
            SHOCK => hull,
            ACID => droid,
            _ => (0, 1.0),
        };
        for _ in 0..arts {
            d *= factor;
        }
        if dom0 && e.kind <= MAGNET {
            d *= cfg.dominator;
        }
        if p - d < 0.0 {
            s.ai.effects.remove(i);
        } else {
            s.ai.effects[i].power = (p - d) as f32;
        }
    }
}

impl World {
    /// Состояния после общей части суток одного корабля.
    pub(crate) fn decay_ship_effects(&self, s: &mut Ship) {
        if !crate::ship_talk::in_open_space(s) {
            s.ai.effects.clear();
            return;
        }
        let good = |it: &GearItem| it.installed && !it.broken && self.usable_by_tech(s, it);
        let droid_ok = s.gear.equipment.iter().any(|it| it.kind == 47 && good(it));
        let arts = |k: u8| {
            s.gear
                .artifacts
                .iter()
                .filter(|it| self.art_acts(it, k) && good(it))
                .count()
        };
        // Ключи `kArtefactHullShockDissipation…` и `kArtefactDroidAcidClean…` из `Lang.dat` игра не читает.
        let cfg = &self.rules.balance.decay;
        let factor = |k: u8| {
            cfg.artifact
                + if self.art_amplified(s, k) {
                    cfg.amplified
                } else {
                    0.0
                }
        };
        let (hull, droid) = ((arts(10), factor(10)), (arts(16), factor(16)));
        decay_with_artifacts(cfg, s, droid_ok, hull, droid);
    }

    /// Спад у кораблей звезды, не прошедших решений; у игроков он в их сутках ([`World::player_day`]).
    pub(crate) fn other_ship_effects(
        &mut self,
        star: StarId,
        handled: &std::collections::BTreeSet<ShipId>,
    ) {
        let pending: Vec<_> = self
            .ships
            .in_star(star)
            .filter(|s| !s.ai.effects.is_empty() && !handled.contains(&s.id))
            .filter(|s| !self.has_player_day(s.id))
            .map(|s| {
                let mut ship = s.clone();
                self.decay_ship_effects(&mut ship);
                (s.id, ship.ai.effects)
            })
            .collect();
        for (id, effects) in pending {
            self.ships.get_mut(&id).expect("корабль звезды").ai.effects = effects;
        }
    }
}
