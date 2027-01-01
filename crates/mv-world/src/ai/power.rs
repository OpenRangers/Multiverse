//! «Шанс» одного корабля против другого и сила корабля.
//!
//! Бонусы модулей и артефактов входят в урон орудий (класс урона), броню корпуса и коэффициент защиты. Множители
//! хрупкости модулей корпуса и кислотный эффект боя не учтены; множитель серии корпуса учтён.

use super::view::*;
use crate::model::*;
use crate::path::r24;
use crate::speed::{HULL, WEAPON_FIRST, WEAPON_LAST};

/// Коэффициент вида корпуса `hull_kind` 0…10.
pub(crate) const HULL_KIND: [f64; 11] = [1.0, 0.9, 1.1, 1.2, 1.1, 1.0, 1.0, 1.0, 0.9, 1.0, 0.9];
/// Коэффициент уровня 1…8: энергия, ракеты, осколки.
pub(crate) const LEVEL: [[f64; 8]; 3] = [
    [1.00, 1.00, 1.00, 1.05, 1.10, 1.00, 0.95, 0.85],
    [1.05, 1.10, 1.00, 0.95, 0.90, 1.00, 1.05, 1.10],
    [0.95, 0.90, 1.00, 1.00, 1.00, 1.00, 1.00, 1.05],
];
/// Коэффициент владельца предмета-корпуса 0…7: энергия, ракеты, осколки.
pub(crate) const OWNER: [[f64; 8]; 3] = [
    [1.05, 1.05, 1.10, 0.90, 0.95, 1.00, 1.00, 0.95],
    [0.90, 1.05, 0.95, 1.05, 1.10, 1.00, 1.00, 0.95],
    [1.05, 0.90, 0.95, 1.05, 0.95, 1.00, 1.00, 1.10],
];

/// Орудие годно: надето, не сломано, и (орудие доминаторов у не-доминатора) знание техники не меньше уровня − 4 — или
/// правило «знание техники без ограничений» (байт 21, [`World::usable_by_tech`]).
pub(crate) fn weapon_usable(w: &World, s: &Ship, it: &GearItem) -> bool {
    (WEAPON_FIRST..=WEAPON_LAST).contains(&it.kind)
        && it.installed
        && !it.broken
        && w.usable_by_tech(s, it)
}

/// Хрупкость корпуса для класса урона `c` (0 энергия, 1 ракеты, 2 осколки), без усреднения:
/// вид корпуса · уровень · владелец (· владелец 7 у корпуса пиратской постройки).
pub fn class_fragility(h: &GearItem, c: usize) -> f64 {
    class_fragility_with(&Default::default(), h, c, r24)
}
fn class_fragility_with(
    cfg: &crate::balance::Factors,
    h: &GearItem,
    c: usize,
    r24: Precision,
) -> f64 {
    let kind = cfg.hull_kind[usize::from(h.hull_kind).min(cfg.hull_kind.len() - 1)];
    let lvl = usize::from(h.tech.clamp(1, 8)) - 1;
    let own = usize::from(h.owner).min(7);
    let c = c.min(2);
    // Табличные коэффициенты в точности Single. При 0,90 × 0,95
    // в письме поиска получается 85 %, а не 86 (mn726, корпус 343433).
    let coefficient = |x: f64| f64::from(x as f32);
    // Каждое действие — 24 бита.
    let k = r24(coefficient(kind) * coefficient(cfg.level[c][lvl]));
    let k = r24(k * coefficient(cfg.owner[c][own]));
    if h.pirate_built {
        r24(k * coefficient(cfg.owner[c][7]))
    } else {
        k
    }
}

/// Хрупкость корпуса: среднее по трём классам урона.
pub(crate) fn fragility(w: &World, h: &GearItem) -> f64 {
    let sum: f64 = (0..3).map(|c| hull_susceptibility(w, h, c)).sum();
    (sum / 3.0).max(0.01)
}

/// Коэффициент защиты надетого целого генератора корабля с бонусом «защита» модулей и артефактов (`0,01…1`), иначе
/// 1.
fn defense_k(v: &View, s: &Ship) -> f64 {
    defense_k_of(v.w, s)
}

/// То же по миру.
pub(crate) fn defense_k_of(w: &World, s: &Ship) -> f64 {
    defense_k_in(w, s, r24)
}

fn defense_k_in(w: &World, s: &Ship, r24: Precision) -> f64 {
    let Some((it, k)) = s
        .gear
        .equipment
        .iter()
        .find(|i| i.kind == DEFENSE && i.installed && !i.broken)
        .and_then(|i| Some((i, i.defense?)))
    else {
        return 1.0;
    };
    let bonus = f64::from(w.ship_bonus(s, "bonDef"));
    let k = if bonus == 0.0 {
        k
    } else {
        r24(k - r24(1.0 - r24(1.0 - r24(bonus * 0.01))))
    };
    let k = if s.gear.artifacts.is_empty() {
        k
    } else {
        defense_with_artifacts(w, s, it, k, r24)
    };
    k.clamp(0.01, 1.0)
}

/// Артефакты и генератор защиты `it`: «защита» (19) помогает, «защита в энергию» (26) и
/// «защита в орудие» (36) ослабляют. Усилитель — сам генератор.
fn defense_with_artifacts(w: &World, s: &Ship, it: &GearItem, mut k: f64, r24: Precision) -> f64 {
    let n = |kind| w.active_artifacts(s, kind);
    let up = |kind| w.amplifies(it, kind);
    let shield = r24(w.art_value(up(19), ("kArtefactDef", 0.05), ("kArtefactDefEx", 0.05)));
    k = r24(k - r24(n(19) as f64 * shield));
    let energy = w.art_value(
        up(26),
        ("kArtDefToEnergyPenalty", 0.5),
        ("kArtDefToEnergyPenaltyEx", -0.25),
    );
    for _ in 0..n(26) {
        k = r24(k + r24(r24(1.0 - k) * energy)).min(1.0);
    }
    if !up(36) {
        let arms = w.artifact_number(("kArtDefToArms1Penalty", 0.1));
        for _ in 0..n(36) {
            k = r24(k + r24(r24(1.0 - k) * arms)).min(1.0);
        }
    }
    k
}

/// Броня корпуса с бонусом «корпус» модулей и артефактами брони (10), не ниже 0; кислота не учтена.
pub(crate) fn hull_armor(w: &World, s: &Ship) -> i32 {
    hull_of(s).map_or(0, |h| {
        let art = w.artifact_bonus(s, 10, ("kArtefactHull", 5.0), ("kArtefactHullEx", 5.0));
        (h.armor + w.ship_bonus(s, "bonHull") + art.round_ties_even() as i32).max(0)
    })
}

/// Броня корпуса с бонусом «корпус» модулей и надетых артефактов, не меньше 0.
fn armor(v: &View, s: &Ship) -> f64 {
    armor_of(v.w, s)
}

/// То же по миру — за вычетом кислоты.
pub(crate) fn armor_of(w: &World, s: &Ship) -> f64 {
    // Кислота: броня `−= Round(сила)`, не ниже 0.
    let acid = crate::effects::effect_round(s, crate::effects::ACID);
    f64::from((hull_armor(w, s) - acid).max(0))
}

/// Урон корабля `a` по кораблю `b` за выстрел всеми годными орудиями: наибольший урон орудия с бонусом класса,
/// умноженный на коэффициент защиты `b`, минус броня `b`.
fn damage(v: &View, a: &Ship, b: &Ship) -> f64 {
    let armor = armor(v, b);
    let k = defense_k(v, b);
    a.gear
        .equipment
        .iter()
        .filter(|i| weapon_usable(v.w, a, i))
        .map(|i| (super::buy::worn_top_damage(v.w, a, i) * k - armor).max(0.0))
        .sum()
}

/// Множитель хрупкости серии корпуса (`Fragility` блока `HullType`, %; пусто — 1): входит в «Шанс» и в
/// оценку дроида при покупке — без него она у корпусов серии с `Fragility` ≠ 100 расходится с `Э` сейва N+1 ровно
/// в это число раз.
fn series_k_of(w: &World, hull: &GearItem, r24: Precision) -> f64 {
    hull.series
        .and_then(|(n, _)| usize::try_from(n).ok())
        .and_then(|n| w.rules.shop.hull_series.get(n))
        .map_or(1.0, |s| {
            if s.fragility > 0 {
                r24(f64::from(s.fragility) / 100.0)
            } else {
                1.0
            }
        })
}

/// Данные для карточки и запросов скрипта.
/// Общее правило для боя, карточки и оценок ИИ.
pub(crate) fn hull_susceptibility(w: &World, h: &GearItem, class: usize) -> f64 {
    susceptibility_in(w, h, class, r24)
}

fn susceptibility_in(w: &World, h: &GearItem, class: usize, r24: Precision) -> f64 {
    let k = w.with_module_fragility(
        h,
        Some(class),
        class_fragility_with(&w.rules.balance.factors, h, class, r24),
        r24,
    );
    r24(k * series_k_of(w, h, r24))
}

/// Текущая прочность корпуса и его запись.
fn hull_of(s: &Ship) -> Option<&GearItem> {
    s.gear.equipment.iter().find(|i| i.kind == HULL)
}

/// «Шанс в процентах»: при Шансе ≥ 1 — `round(линейно(Шанс; 1 → 50, 4 → 100))`, иначе
/// `round(линейно(Шанс; 0 → 0, 1 → 50))`.
pub fn chance_percent(c: f64) -> f64 {
    chance_percent_with(&Default::default(), c)
}
pub(crate) fn chance_percent_with(cfg: &crate::balance::Strength, c: f64) -> f64 {
    if c >= 1.0 {
        crate::speed::round_even(crate::speed::lerp_clamped(
            c,
            1.0,
            cfg.even,
            cfg.victory,
            100.0,
        ))
    } else {
        crate::speed::round_even(crate::speed::lerp_clamped(c, 0.0, 0.0, 1.0, cfg.even))
    }
}

/// Шанс `a → b`: 0 — сам разбит (п. 0, решение движка вместо обрыва расчёта) или не может нанести
/// урон, 100 — противник цел и безоружен или уже мёртв.
pub fn chance(v: &View, a: &Ship, b: &Ship) -> f64 {
    let (Some(ha), Some(hb)) = (hull_of(a), hull_of(b)) else {
        return 100.0;
    };
    if ha.hp < 1 {
        return 0.0;
    }
    if hb.hp < 1 {
        return 100.0;
    }
    let da = damage(v, a, b);
    if da <= 0.0 {
        return 0.0;
    }
    let db = damage(v, b, a);
    if db <= 0.0 {
        return 100.0;
    }
    let num = f64::from(ha.hp.max(0)) * da / fragility(v.w, ha);
    let den = f64::from(hb.hp) * db / fragility(v.w, hb);
    num / den.max(1e-12)
}

pub fn chance_parts(v: &View, a: &Ship, b: &Ship) -> Option<[f64; 6]> {
    let (ha, hb) = (hull_of(a)?, hull_of(b)?);
    Some([
        f64::from(ha.hp),
        damage(v, a, b),
        fragility(v.w, ha),
        f64::from(hb.hp),
        damage(v, b, a),
        fragility(v.w, hb),
    ])
}

/// Прочность корпуса в процентах (`HP / вес`).
pub fn hull_percent(_v: &View, s: &Ship) -> f64 {
    hull_percent_of(s)
}

fn hull_percent_of(s: &Ship) -> f64 {
    hull_of(s).map_or(100.0, |h| {
        f64::from(h.hp) * 100.0 / f64::from(h.size.max(1))
    })
}

/// «Порог страха» владельца 0…7.
pub fn fear_threshold(owner: i32) -> f64 {
    fear_threshold_with(&Default::default(), owner)
}
pub(crate) fn fear_threshold_with(cfg: &crate::balance::Factors, owner: i32) -> f64 {
    cfg.fear[owner.clamp(0, 7) as usize]
}

/// Принимает ли `target` выкуп у `extorter`: здоровые корабли — не принимают. У игрока
/// с пиратской лицензией множитель `L`: торговцу 1,2, рейнджеру 1,15. Военный «принимает» только
/// для ответа на просьбу о помощи и для открытия торга «плати»: денег и груза он не отдаёт.
pub fn accepts_ransom(v: &View, target: &Ship, extorter: &Ship) -> bool {
    let ruleset = &v.w.rules.balance.strength;
    let Some((weight, hp)) = v.hull_points(target) else {
        return false;
    };
    let (weight, hp) = (f64::from(weight), f64::from(hp));
    match kind_of(target) {
        2 => {
            let k = fear_threshold_with(&v.w.rules.balance.factors, target.owner);
            let kid = if target.ai.kidnapped {
                ruleset.kidnap
            } else {
                1.0
            };
            let l = if extorter.pirate_licensed() {
                ruleset.license
            } else {
                1.0
            };
            weight * (ruleset.transport_hp * l * k + ruleset.transport_base) > hp
                && l * k > chance(v, target, extorter) * kid
        }
        3 => {
            let k = fear_threshold_with(&v.w.rules.balance.factors, target.owner);
            weight * ruleset.pirate_hp * k > hp
                && k / ruleset.pressure_div
                    > chance(v, target, extorter) * (1.0 + target.ai.pressure)
        }
        1 => {
            let pct = hull_percent(v, target);
            let c = chance(v, target, extorter);
            let l = if extorter.pirate_licensed() {
                ruleset.ranger_license
            } else {
                1.0
            };
            (ruleset.ranger_hp * l > pct
                && l > c + f64::from(target.ai.aggression) * ruleset.aggression)
                || ruleset.ranger_chance * l > c
        }
        4 => {
            let k = fear_threshold_with(&v.w.rules.balance.factors, target.owner);
            weight * ruleset.military_hp * k > hp
                && chance(v, target, extorter) < k / ruleset.pressure_div
        }
        _ => false,
    }
}

/// Атака и защита корабля — множители силы; защиты нет без корпуса.
pub fn attack_defense(v: &View, s: &Ship) -> (f64, Option<f64>) {
    attack_defense_in(v.w, s, r24)
}

/// Округление каждого действия счёта. В сутках — до мантиссы `f32` ([`r24`]): поток расчёта считает в x87 с точностью 24
/// бита. При чтении файла сейва — без него.
type Precision = fn(f64) -> f64;
const FULL: Precision = |x| x;

fn attack_defense_in(w: &World, s: &Ship, f: Precision) -> (f64, Option<f64>) {
    let attack = attack_of(w, s, f);
    let defense = hull_of(s).map(|h| defense_of(w, s, h, f));
    (attack, defense)
}

/// Защита: `прочность / max(0,01, Х) · (броня + 5) / К`, у «Клига» ×3. `Х` —
/// среднее хрупкости трёх классов с модулями и серией (класс и сумма — `f32`, затем `/ 3`), броня — полная, `К` — коэффициент защиты годного генератора.
fn defense_of(w: &World, s: &Ship, h: &GearItem, f: Precision) -> f64 {
    let ruleset = &w.rules.balance.strength;
    let mut sum = 0f32;
    for c in 0..3 {
        sum += susceptibility_in(w, h, c, f) as f32;
    }
    let x = f(f64::from(sum) / 3.0).max(0.01);
    let mut d = f(f64::from(h.hp.max(0)) / x);
    d = f(d * f(armor_of(w, s) + ruleset.armor_base));
    d = f(d / defense_k_in(w, s, f));
    if s.look.dominator.is_some_and(|d| d.0 == 7) {
        d = f(d * ruleset.klig_defense);
    }
    d
}

/// Атака: по годным надетым орудиям `линейно(т; 0 → (макс + мин) div 2, 6 → макс) ·
/// число_атак` — урон орудия у этого корабля, действующая меткость `т`, атаки с
/// модулями орудия; `сумма = 10⁻⁷ + Σ`, доминатор — к сумме; затем `· (n + 7) · max(0, 1 + Б)`, `Б` — собственный
/// бонус атак корабля.
fn attack_of(world: &World, s: &Ship, f: Precision) -> f64 {
    let ruleset = &world.rules.balance.strength;
    let acc = f64::from(super::buy::skill_of(world, s, 0));
    let t = f(acc / 6.0);
    let mut sum = f(1e-7);
    let mut n = 0;
    for w in s
        .gear
        .equipment
        .iter()
        .filter(|i| weapon_usable(world, s, i))
    {
        let (min, max) = crate::combat::damage_bounds(world, s, w);
        let mid = f64::from((min + max) / 2);
        let v = f(f(t * f(f64::from(max) - mid)) + mid);
        let attacks = crate::combat::weapon_attacks(world, w).max(1);
        sum = f(sum + f(v * attacks as f64));
        n += 1;
    }
    if let Some((k, _)) = s.look.dominator.map(|d| (d.0, d.1)) {
        match k {
            0 => sum = f(sum * ruleset.leader),
            7 => sum = f(sum * ruleset.small),
            6 => sum = f(sum + ruleset.bertor),
            _ => {}
        }
    }
    let own = s
        .gear
        .bonuses
        .iter()
        .filter(|b| b.0 == OWN_ATTACKS_BONUS)
        .map(|b| f64::from(b.1))
        .sum::<f64>();
    let attack = f(sum * f64::from(n + ruleset.guns));
    f(attack * (1.0 + own).max(0.0)).max(f(1e-7))
}

/// Собственный бонус корабля «атаки».
const OWN_ATTACKS_BONUS: u8 = 39;

/// Сила корабля `Атака · Защита · Ремонт`.
pub fn strength(v: &View, s: &Ship) -> f64 {
    strength_of(v.w, s)
}

pub(crate) fn strength_of(w: &World, s: &Ship) -> f64 {
    strength_in(w, s, r24)
}

/// Сила при чтении файла сейва — в полной точности ([`Precision`]).
pub(crate) fn strength_loaded(w: &World, s: &Ship) -> f64 {
    strength_in(w, s, FULL)
}

fn strength_in(w: &World, s: &Ship, f: Precision) -> f64 {
    let (attack, defense) = attack_defense_in(w, s, f);
    let Some(defense) = defense else {
        return attack;
    };
    f(f(attack * defense) * repair_factor_of(w, s, f))
}

pub(crate) fn repair_factor(v: &View, s: &Ship) -> f64 {
    repair_factor_of(v.w, s, r24)
}

fn repair_factor_of(w: &World, s: &Ship, f: Precision) -> f64 {
    let droid = s
        .gear
        .equipment
        .iter()
        .find(|i| i.kind == DROID && i.installed && !i.broken && w.usable_by_tech(s, i));
    // Порог — `Round(прочность / вес · 100) > 50`, округление банкирское.
    let pct = hull_of(s).map_or(100.0, |h| {
        f(f(f64::from(h.hp) / f64::from(h.size.max(1))) * 100.0).round_ties_even()
    });
    match droid {
        Some(d) if pct > w.rules.balance.strength.droid_hp => {
            f64::from(d.tech) + w.rules.balance.strength.droid_base
        }
        _ => w.rules.balance.strength.droid_base,
    }
}
