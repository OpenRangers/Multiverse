use crate::ai::buy;
use crate::ai::rng::ShipRng;
use crate::ai::shop::OFFER_WEAPON;
use crate::ai::view::{DEFENSE, DROID, HOOK, SIDE_DOMINATORS, View};
use crate::birth::{gear, hull_item};
use crate::econ::{rd, remap};
use crate::model::*;
use crate::speed::{ENGINE, HULL, TANK};

const RADAR: u8 = 45;
const SCANNER: u8 = 46;
const OWNER_DOMINATORS: u8 = 5;

/// Таблица настроек по ступени 1…7: `Kmax`, затем пары столбцов 2–3 … 18–19 (корпус, дроид, защита,
/// орудие, двигатель — уровни; число орудий; шансы дроида, защиты, улучшения серии).
pub(crate) const STAGE: [(i32, [(i32, i32); 9]); 7] = [
    (
        65,
        [
            (1, 3),
            (1, 3),
            (1, 3),
            (1, 3),
            (1, 5),
            (1, 2),
            (5, 25),
            (5, 20),
            (0, 10),
        ],
    ),
    (
        75,
        [
            (1, 5),
            (1, 5),
            (1, 5),
            (1, 5),
            (2, 6),
            (1, 3),
            (15, 50),
            (10, 40),
            (0, 20),
        ],
    ),
    (
        85,
        [
            (2, 7),
            (2, 7),
            (2, 7),
            (2, 7),
            (3, 7),
            (2, 4),
            (30, 75),
            (20, 60),
            (15, 40),
        ],
    ),
    (
        95,
        [
            (3, 8),
            (3, 8),
            (3, 8),
            (3, 8),
            (4, 8),
            (2, 5),
            (45, 95),
            (30, 80),
            (30, 80),
        ],
    ),
    (
        95,
        [
            (4, 8),
            (4, 8),
            (4, 8),
            (4, 8),
            (6, 8),
            (3, 5),
            (50, 95),
            (50, 95),
            (40, 95),
        ],
    ),
    (
        95,
        [
            (6, 8),
            (6, 8),
            (6, 8),
            (6, 8),
            (7, 8),
            (4, 5),
            (75, 95),
            (75, 95),
            (70, 95),
        ],
    ),
    (
        95,
        [
            (8, 8),
            (8, 8),
            (8, 8),
            (8, 8),
            (8, 8),
            (5, 5),
            (95, 95),
            (95, 95),
            (95, 95),
        ],
    ),
];
/// Столбцы таблицы настроек (номер пары в `STAGE`).
const COL_HULL: usize = 0;
const COL_DROID: usize = 1;
const COL_DEFENSE: usize = 2;
const COL_WEAPON: usize = 3;
const COL_ENGINE: usize = 4;
const COL_GUNS: usize = 5;
const COL_DROID_CHANCE: usize = 6;
const COL_DEFENSE_CHANCE: usize = 7;
const COL_SERIES: usize = 8;

/// Размер корпуса по виду доминатора 1…7.
pub(crate) const HULL_SIZE: [(i32, i32); 7] = [
    (900, 1400),
    (700, 900),
    (500, 700),
    (350, 500),
    (250, 350),
    (1250, 2000),
    (150, 250),
];
/// Множители размера `F₁…F₅` и пара `(i₀, i₁)` по виду доминатора.
pub(crate) const F: [f64; 5] = [2.0, 1.5, 1.0, 0.7, 0.5];
const SIZE_PAIR: [(usize, usize); 7] = [(1, 3), (2, 4), (3, 4), (3, 5), (4, 5), (1, 1), (4, 5)];

/// Веса орудий (вид предмета, вес) по виду доминатора 1…7 и набору 1…4 (ступени 1–2, 3–4, 5–6, 7).
type Weights = &'static [(u8, i32)];
const W_EQ: Weights = &[(59, 30), (60, 5), (61, 30), (62, 5), (63, 25), (64, 5)];
const W_EQ4: Weights = &[(59, 10), (61, 30), (62, 15), (63, 35), (64, 10)];
const W_UR: Weights = &[(53, 30), (58, 25), (59, 5), (60, 5), (62, 30), (64, 5)];
const W_UR4: Weights = &[(53, 10), (58, 25), (59, 10), (61, 10), (62, 30), (64, 15)];
const W_SM: Weights = &[(54, 10), (56, 20), (57, 30), (64, 40)];
const W_SM3: Weights = &[(54, 5), (56, 5), (57, 20), (59, 10), (60, 10), (64, 50)];
const W_ME: Weights = &[(51, 20), (53, 20), (55, 30), (56, 30)];
const W_ME3: Weights = &[(51, 5), (53, 5), (55, 30), (56, 20), (58, 15), (61, 25)];
const W_SH: Weights = &[(50, 25), (52, 50), (54, 25)];
const W_SH2: Weights = &[(50, 5), (52, 30), (54, 10), (59, 5), (60, 50)];
const W_BE: Weights = &[(62, 25), (63, 25), (64, 50)];
const W_KL: Weights = &[(50, 15), (52, 50), (54, 25), (57, 10)];
const W_KL2: Weights = &[(52, 10), (54, 40), (56, 15), (57, 30), (58, 5)];
pub(crate) const SETS: [Weights; 13] = [
    W_EQ, W_EQ4, W_UR, W_UR4, W_SM, W_SM3, W_ME, W_ME3, W_SH, W_SH2, W_BE, W_KL, W_KL2,
];
const WEAPON_WEIGHTS: [[usize; 4]; 7] = [
    [0, 0, 0, 1],
    [2, 2, 2, 3],
    [4, 4, 5, 5],
    [6, 6, 7, 7],
    [8, 9, 9, 9],
    [10, 10, 10, 10],
    [11, 12, 12, 12],
];

/// Пары и число по ступени: `Kmin = 1`, `Kmax`, `Kсер` и доля звёзд доминаторов `CP`.
struct Stage {
    cols: [(i32, i32); 9],
    kmax: f64,
    kmid: f64,
    cp: f64,
}

impl Stage {
    /// Тяга по паре `Н(a, b)`: чем больше доля доминаторов, тем ниже границы.
    fn draw(&self, col: usize, rng: &mut ShipRng) -> i32 {
        let (a, b) = self.cols[col];
        let (a, b) = (f64::from(a), f64::from(b));
        let lo = rd(remap(self.cp, 1.0, self.kmid, b, a));
        let hi = rd(remap(self.cp, self.kmid, self.kmax, b, a));
        rng.int(lo.min(hi), hi)
    }

    /// Число по паре `Ч(a, b)` — без тяги.
    fn number(&self, col: usize) -> i32 {
        let (a, b) = self.cols[col];
        rd(remap(self.cp, 1.0, self.kmax, f64::from(b), f64::from(a)))
    }
}

/// `сл` навыков: линейно по эффективному уровню по отрезкам 0…8…16…24, выше 24 — продолжение последнего.
fn skill_cap(level: f64, r: &crate::balance::DominatorGrowth) -> f64 {
    let step = r.skill_step;
    if level <= step {
        r.skill_base + level / step
    } else if level <= 2.0 * step {
        (r.skill_base + 1.0) + (level - step) / step
    } else {
        (r.skill_base + 2.0) + (level - 2.0 * step) * r.skill_slope / step
    }
}

impl World {
    /// Навыки, ступень и снаряжение нового доминатора вида `kind` (1…7) серии `series`, тяги — генератор
    /// корабля `srng` после запаса узлов и имени.
    pub(crate) fn dominator_kit(&mut self, s: &mut Ship, srng: &mut ShipRng, kind: u8, series: u8) {
        let k = usize::from(kind.clamp(1, 7) - 1);
        let growth = &self.rules.balance.dominator_growth;
        let kit = &self.rules.balance.dominator_kit;
        let level = f64::from(crate::ai::galaxy::effective_level(self));
        let day = f64::from(self.day);
        let (all, _, dom) = self.star_sides();
        let cp = f64::from(rd(dom as f64 * 100.0 / all.max(1) as f64));
        // Навыки «меткость» и «маневренность».
        let dl = self.dom_level();
        let (mx, mn, limit) = match dl {
            1..=3 => (6.0, f64::from(2 * dl - 1), 100),
            _ => (
                f64::from(rd(skill_cap(level, growth)).min(6)),
                0.0,
                rd(growth.skill_factor * level) + growth.skill_limit,
            ),
        };
        let mid = f64::from(limit / 2);
        let limit = f64::from(limit);
        let hi = rd(remap(cp, mid, limit, mx, mn));
        let lo = rd(remap(cp, 1.0, mid, mx, mn)).min(hi);
        let a = srng.int(lo, hi);
        let b = srng.int(lo, hi);
        s.ai.skills = [a as u8, b as u8, 6, 0, 0, 0];
        s.ai.free_exp = i64::from(self.day);
        s.gear.tech_knowledge = 8;
        // Ступень.
        let mut rate = rd(growth.level_weight * level
            + remap(day, growth.day_start, growth.day_end, 0.0, growth.day_bonus));
        let v = -growth.war_weight * self.ai.war[0];
        let place = View::new(self)
            .stars_by_dist(s.star)
            .iter()
            .position(|t| {
                self.stars
                    .get(t)
                    .is_some_and(|x| x.ai.control[0] != SIDE_DOMINATORS || x.ai.faction)
            })
            .unwrap_or(0) as i32;
        let r = growth.rear_weight * place;
        if v > 0 {
            rate += v + r / growth.reduction;
        } else if v + r < 0 {
            rate += v + r;
        } else {
            rate += (v + r) / growth.reduction;
        }
        let rate = rate.max(0);
        let mut stage = rate / growth.stage_cost + 1;
        if srng.int(0, growth.stage_cost) < rate % growth.stage_cost {
            stage += 1;
        }
        match kind {
            6 => stage += 1,
            7 => stage -= 1,
            _ => {}
        }
        let mut stage = stage.clamp(1, 7);
        if dl > 0 {
            stage = stage.max(4 + i32::from(dl));
        }
        let stage = stage as usize;
        let (kmax, cols) = kit.stages[stage - 1];
        let kmax = f64::from(kmax);
        let kmid = f64::from(rd(remap(
            day,
            growth.day_start,
            growth.mid_end,
            f64::from(kmax as i32 / 4),
            f64::from(3 * kmax as i32 / 4),
        )));
        let st = Stage {
            cols,
            kmax,
            kmid,
            cp,
        };
        let tech = crate::shopdata::tech_level(self).max(1);
        let sizes = self.rules.shop.item_avg_size.clone();
        let avg = |key: &str, base: f64| sizes.get(key).copied().unwrap_or(base);
        let (i0, i1) = SIZE_PAIR[k];
        let factors = kit.sizes;
        let min_size = growth.size_min;
        let size_of = |base: f64, rng: &mut ShipRng| {
            rng.int(
                rd(base * factors[i1 - 1] * min_size),
                rd(base * factors[i0 - 1]),
            )
        };
        let mut items: Vec<GearItem> = Vec::new();
        // 1. Корпус.
        let lv = st.draw(COL_HULL, srng);
        let (hmin, hmax) = kit.hulls[k];
        // `I[мин, макс] · к`, `к = Items.Hull.AverageSize / 500`.
        let hk = if self.rules.hull_average_size > 0.0 {
            self.rules.hull_average_size / 500.0
        } else {
            1.0
        };
        let size = crate::econ::rd(f64::from(srng.int(hmin, hmax)) * hk);
        let id = self.take_item_id();
        items.push(hull_item(
            &View::new(self),
            6,
            lv,
            size,
            OWNER_DOMINATORS,
            -1,
            id,
        ));
        let mut add = |w: &mut World, kind: u8, weapon: u8, lv: i32, size: i32| {
            let id = w.take_item_id();
            let it = gear(&View::new(w), kind, weapon, lv, size, OWNER_DOMINATORS, id);
            items.push(it);
        };
        // 2. Двигатель.
        let lv = st.draw(COL_ENGINE, srng);
        let size = size_of(avg("Engine", 40.0), srng);
        add(self, ENGINE, 0, lv, size);
        // 3, 4. Дроид и генератор защиты — по шансу.
        if srng.int(1, 100) <= st.number(COL_DROID_CHANCE) {
            let lv = st.draw(COL_DROID, srng);
            let size = size_of(avg("RepairRobot", 40.0), srng);
            add(self, DROID, 0, lv, size);
        }
        if srng.int(1, 100) <= st.number(COL_DEFENSE_CHANCE) {
            let lv = st.draw(COL_DEFENSE, srng);
            let size = size_of(avg("DefGenerator", 40.0), srng);
            add(self, DEFENSE, 0, lv, size);
        }
        // 5…7. Бак, радар, сканер: уровень по технологии галактики, потом размер.
        for (kind, key, base) in [
            (TANK, "FuelTanks", 40.0),
            (RADAR, "Radar", 30.0),
            (SCANNER, "Scaner", 30.0),
        ] {
            let lv = srng.int(1, tech);
            let size = size_of(avg(key, base), srng);
            add(self, kind, 0, lv, size);
        }
        // 8. Захват: сначала размер.
        let size = size_of(avg("CargoHook", 40.0), srng);
        let lv = srng.int(1, tech.min(self.rules.balance.dominator_growth.hook_cap));
        add(self, HOOK, 0, lv, size);
        // 9. Орудия.
        let set = match stage {
            1 | 2 => 0,
            3 | 4 => 1,
            5 | 6 => 2,
            _ => 3,
        };
        let list = WEAPON_WEIGHTS[k][set];
        let kinds = SETS[list];
        let weights = self.rules.balance.dominator_kit.weights[list];
        let total = weights[..kinds.len()].iter().sum::<i32>().max(1);
        let guns = st.draw(COL_GUNS, srng);
        // «Расовое оружие доминаторов»: чужие расовые орудия серии не берутся —
        // выбор повторяется (до 1000 раз) до тяг размера и уровня.
        let racial = self.rule_on(27);
        let foreign: &[u8] = match series {
            0 => &[62, 63],
            1 => &[62, 64],
            _ => &[63, 64],
        };
        for _ in 0..guns.max(0) {
            let mut wkind = 50;
            for _ in 0..1000 {
                // При штатных весах сумма равна 100. Порядок и число тяг прежние.
                let roll = srng.int(1, total);
                let mut acc = 0;
                let index = weights[..kinds.len()]
                    .iter()
                    .position(|w| {
                        acc += w;
                        acc >= roll
                    })
                    .unwrap_or(kinds.len() - 1);
                wkind = kinds[index].0;
                if !racial || !foreign.contains(&wkind) {
                    break;
                }
            }
            let lv = st.draw(COL_WEAPON, srng);
            let wi = wkind - 49;
            let base = avg(&format!("Weapon.{wi}"), 30.0);
            let (p0, p1) = if matches!(wkind, 62 | 63) {
                (2, 1)
            } else {
                (i0, i1)
            };
            let size = srng.int(
                rd(base * factors[p0 - 1] * min_size),
                rd(base * factors[p1 - 1]),
            );
            add(self, OFFER_WEAPON, wi, lv, size);
        }
        // 10. Перегруз — корпус растёт на недостачу, двигатель — одно «любое» улучшение (без тяг), прочность := вес.
        let v = View::new(self);
        let load: i32 = items.iter().skip(1).map(|i| i.size).sum();
        if items.first().is_some_and(|h| h.size < load) {
            if let Some(e) = items.iter_mut().find(|i| i.kind == ENGINE) {
                buy::improve_any(&v, e, 0);
            }
            if let Some(h) = items.first_mut() {
                h.size = load;
                h.hp = load;
            }
        }
        // 11. Улучшения сканера, радара, захвата и бака: тяга больше доли доминаторов. Бак растёт, топливо — прежнее
        // (`r007tape_A` 341…345: доминаторы 1342, 1344, 1348, 1353 — топливо 20 / 32 / 45 / 24 при баке 23 / 35 / 49 / 27;
        // без улучшения — полный, 1346: 20 из 20).
        for kind in [SCANNER, RADAR, HOOK, TANK] {
            let roll = f64::from(srng.int(1, 100));
            if roll > cp
                && let Some(it) = items.iter_mut().find(|i| i.kind == kind)
            {
                let fuel = it.fuel;
                buy::improve_any(&v, it, 0);
                if kind == TANK {
                    it.fuel = fuel;
                }
            }
        }
        // 12. Улучшение по серии: Блазер — орудия, Келлер — генератор защиты, Террон — дроид.
        let chance = st.draw(COL_SERIES, srng);
        if chance > 0 {
            for it in items.iter_mut() {
                let hit = match series {
                    0 => (50..=67).contains(&it.kind),
                    1 => it.kind == DEFENSE,
                    _ => it.kind == DROID,
                };
                if hit && srng.int(1, 100) <= chance {
                    let wi = if (50..=67).contains(&it.kind) {
                        it.kind - 49
                    } else {
                        0
                    };
                    buy::improve_any(&v, it, wi);
                }
            }
        }
        // 13. Состояние предметов, кроме корпуса.
        for it in items.iter_mut().skip(1) {
            it.condition =
                f64::from(srng.int(self.rules.balance.dominator_growth.condition_min, 100));
        }
        // Предметы комплекта несут серию доминаторов (`r007tape_A` 343: Келлер 1346 — серия 1 у всех семи предметов).
        for it in &mut items {
            it.installed = true;
            it.dom_series = series;
            if it.kind == HULL {
                it.hp = it.size;
            }
        }
        s.gear.equipment = items;
    }
}
