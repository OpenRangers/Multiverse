use crate::ai::buy;
use crate::ai::rng::ShipRng;
use crate::ai::shop::OFFER_WEAPON;
use crate::ai::view::{LABEL_DOMINATOR, OWNER_DOMINATORS, RADAR, View};
use crate::aidata::GalaxyEvent;
use crate::birth::{SCANNER, SERIES, gear, hull_item, service_planet};
use crate::econ::{rd, remap};
use crate::look::HullLook;
use crate::model::*;
use crate::speed::{ENGINE, HULL, TANK};

/// Дроид, захват, защита (виды 47…49).
const DROID: u8 = 47;
const HOOK: u8 = 48;
const DEFENSE: u8 = 49;

/// Тип корпуса доминатора (Клиг) и рейнджера.
const HULL_KLING: u8 = 6;
pub(crate) const HULL_RANGER: u8 = 0;

/// Метка корабля игрока (как у вошедшего в партию, `cmd.rs`).
const LABEL_PLAYER: u8 = 255;

/// Базовый запас узлов вида «босс».
pub(crate) const BOSS_NODES: f32 = 500.0;

/// Ранжир станции «центр рейнджеров» (вид 6).
const RANGER_CENTER: i32 = 6;

/// Игрок новой игры до этапа 2б: зерно корабля, карьеры, раса,
/// портрет, имя.
#[derive(Clone, Debug, Default)]
pub struct NewPlayer {
    pub seed: u32,
    pub careers: [i32; 3],
    pub race: u8,
    pub face: i32,
    pub name: String,
}

/// Выбор экрана новой игры для этапа 8: характер, два навыка (0…5), два предмета (1…12), «железная воля»,
/// зерно галактики.
#[derive(Clone, Copy, Debug, Default)]
pub struct StartChoice {
    pub character: u8,
    /// Номер предыстории, 0 — обычный выбор.
    pub background: u8,
    pub skills: [u8; 2],
    pub items: [u8; 2],
    pub iron: bool,
    pub seed: i32,
}

#[derive(Clone, Copy)]
enum Rel {
    Max(i32, u8),
    Min(i32, u8),
    Add(i32, u8),
    MaxRnd(i32, i32, u8),
}

type RowGear = (u8, i32, i32, Option<(i32, i32)>);

struct Row {
    money: (f64, f64),
    rel: &'static [Rel],
    hull: (i32, i32, i32, Option<(i32, i32)>),
    gear: &'static [RowGear],
    goods: Option<(u8, i32, i32)>,
}

const M: u8 = 1;
const P: u8 = 2;
const L: u8 = 4;
const F: u8 = 8;
const G: u8 = 16;
const ALL: u8 = 31;

const C: Option<(i32, i32)> = Some((20, 80));
const C2: Option<(i32, i32)> = Some((10, 50));
const W: u8 = 49;

/// Товары: роскошь, минералы, алкоголь, наркотики.
const LUXURY: u8 = 3;
const MINERALS: u8 = 4;
const ALCOHOL: u8 = 5;
const DRUGS: u8 = 7;

#[rustfmt::skip]
const ROWS: [Row; 25] = [
    Row { money: (0.2, 0.3), rel: &[Rel::Max(20, F | G)], hull: (250, 270, 2, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 60, 1, None), (RADAR, 45, 1, None), (HOOK, 60, 1, None), (W + 1, 60, 3, None), (W + 2, 60, 2, None)], goods: None },
    Row { money: (0.5, 0.9), rel: &[Rel::Max(1, F | G), Rel::Add(40, P | L)], hull: (240, 270, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 60, 1, None), (RADAR, 45, 1, None), (HOOK, 80, 1, None), (W + 2, 60, 3, None), (W + 3, 75, 2, None)], goods: None },
    Row { money: (1.2, 1.4), rel: &[Rel::Min(70, ALL)], hull: (290, 320, 1, None),
        gear: &[(TANK, 20, 1, C), (ENGINE, 60, 1, C), (RADAR, 60, 1, C), (HOOK, 80, 2, C), (W + 1, 45, 1, C)], goods: None },
    Row { money: (0.9, 1.1), rel: &[Rel::Max(5, F | G)], hull: (230, 250, 2, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 60, 1, None), (RADAR, 45, 1, None), (HOOK, 60, 2, None), (W + 2, 60, 2, None), (W + 3, 50, 2, None)], goods: None },
    Row { money: (1.9, 2.1), rel: &[Rel::Max(5, P | F)], hull: (210, 230, 1, None),
        gear: &[(TANK, 28, 1, None), (ENGINE, 80, 3, None), (RADAR, 45, 1, None), (HOOK, 60, 1, None), (W + 1, 30, 1, None)], goods: None },
    Row { money: (2.3, 2.5), rel: &[Rel::Max(25, M | F)], hull: (210, 230, 1, None),
        gear: &[(TANK, 28, 1, None), (ENGINE, 80, 3, None), (RADAR, 45, 1, None), (HOOK, 60, 1, None), (W + 1, 30, 1, None)], goods: None },
    Row { money: (1.4, 2.0), rel: &[Rel::Max(30, M | L | F | G), Rel::Max(60, P)], hull: (230, 260, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 80, 2, None), (RADAR, 45, 2, None), (HOOK, 60, 1, None), (W + 1, 45, 2, None), (W + 1, 45, 2, None), (W + 2, 40, 1, None)], goods: None },
    Row { money: (0.9, 1.1), rel: &[Rel::Min(50, P | L | F | G)], hull: (280, 320, 1, None),
        gear: &[(TANK, 20, 1, C), (ENGINE, 60, 1, C), (RADAR, 45, 2, C), (HOOK, 80, 2, C), (W + 2, 60, 3, C)], goods: None },
    Row { money: (1.9, 2.0), rel: &[Rel::Max(30, L | F)], hull: (250, 270, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 80, 2, None), (RADAR, 45, 1, None), (HOOK, 60, 1, None), (W + 1, 45, 2, None)], goods: Some((LUXURY, 7, 17)) },
    Row { money: (0.9, 1.1), rel: &[Rel::MaxRnd(10, 35, L), Rel::MaxRnd(10, 35, F), Rel::MaxRnd(10, 35, G)], hull: (250, 270, 1, None),
        gear: &[(TANK, 20, 1, C), (ENGINE, 60, 1, C), (RADAR, 45, 2, C), (HOOK, 80, 2, C), (W + 4, 20, 1, Some((60, 90)))], goods: Some((DRUGS, 4, 10)) },
    Row { money: (0.3, 0.5), rel: &[Rel::Max(15, P)], hull: (210, 230, 2, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 40, 1, None), (RADAR, 45, 1, None), (HOOK, 60, 1, None), (DEFENSE, 60, 3, None), (W + 1, 30, 2, None), (W + 2, 60, 2, None)], goods: None },
    Row { money: (1.5, 2.0), rel: &[Rel::Min(90, M | P)], hull: (250, 270, 2, None),
        gear: &[(TANK, 20, 1, C), (ENGINE, 60, 1, C), (RADAR, 60, 1, C), (HOOK, 60, 1, C), (W + 1, 30, 1, C)], goods: Some((MINERALS, 100, 200)) },
    Row { money: (1.3, 1.5), rel: &[Rel::Max(25, M), Rel::Add(30, P | F | G)], hull: (280, 310, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 60, 1, None), (RADAR, 45, 1, None), (SCANNER, 30, 1, None), (HOOK, 40, 1, None), (W + 1, 30, 1, None)], goods: None },
    Row { money: (1.1, 1.3), rel: &[Rel::Max(5, P | G)], hull: (240, 260, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 40, 1, None), (RADAR, 30, 3, None), (SCANNER, 30, 1, None), (HOOK, 40, 1, None), (W + 1, 30, 2, None), (W + 2, 28, 2, None)], goods: None },
    Row { money: (0.2, 0.3), rel: &[Rel::MaxRnd(10, 35, M), Rel::MaxRnd(10, 35, F), Rel::MaxRnd(10, 35, G)], hull: (250, 270, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 60, 2, None), (RADAR, 30, 1, None), (HOOK, 40, 1, None), (W + 1, 21, 2, None), (W + 1, 30, 3, None)], goods: None },
    Row { money: (0.2, 0.3), rel: &[Rel::Min(70, ALL)], hull: (250, 270, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 60, 1, None), (RADAR, 30, 1, None), (HOOK, 40, 1, None), (W + 1, 30, 3, None), (W + 2, 40, 2, None), (W + 3, 50, 2, None)], goods: None },
    Row { money: (0.2, 0.3), rel: &[Rel::Max(70, M | P)], hull: (230, 250, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 40, 2, None), (RADAR, 30, 1, None), (HOOK, 40, 1, None), (W + 4, 20, 2, None)], goods: None },
    Row { money: (0.8, 1.3), rel: &[Rel::Min(70, P | L | F | G), Rel::Max(25, M)], hull: (290, 320, 1, Some((50, 150))),
        gear: &[(TANK, 20, 1, C2), (ENGINE, 60, 1, C2), (RADAR, 60, 1, C2), (HOOK, 60, 1, C2), (W + 1, 21, 1, C2)], goods: None },
    Row { money: (0.2, 0.3), rel: &[Rel::Max(15, G)], hull: (270, 290, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 60, 2, None), (RADAR, 45, 1, None), (HOOK, 80, 2, None), (W + 2, 60, 3, None), (W + 3, 50, 2, None)], goods: None },
    Row { money: (0.2, 0.3), rel: &[Rel::Max(5, M | L | G), Rel::Max(90, P), Rel::Max(60, F)], hull: (230, 250, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 40, 1, None), (RADAR, 45, 1, None), (HOOK, 60, 1, None), (W + 1, 45, 1, None)], goods: Some((DRUGS, 14, 20)) },
    Row { money: (0.2, 0.3), rel: &[Rel::Min(70, ALL)], hull: (230, 250, 2, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 60, 1, None), (RADAR, 45, 1, None), (HOOK, 40, 2, None), (W + 1, 30, 3, None), (W + 2, 40, 2, None)], goods: None },
    Row { money: (1.2, 1.3), rel: &[Rel::Min(60, ALL)], hull: (220, 230, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 40, 1, None), (RADAR, 30, 1, None), (SCANNER, 21, 1, None), (HOOK, 40, 1, None), (W + 1, 30, 1, None)], goods: None },
    Row { money: (0.8, 1.2), rel: &[Rel::Max(5, M)], hull: (280, 310, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 60, 1, None), (RADAR, 45, 1, None), (SCANNER, 45, 1, None), (HOOK, 40, 1, None), (W + 1, 45, 1, None)], goods: Some((LUXURY, 15, 30)) },
    Row { money: (0.9, 1.2), rel: &[Rel::Max(35, M | P | L | F)], hull: (250, 260, 1, None),
        gear: &[(TANK, 20, 1, None), (ENGINE, 80, 1, None), (RADAR, 45, 1, None), (SCANNER, 45, 1, None), (HOOK, 40, 2, None), (DROID, 40, 2, None), (W + 1, 30, 1, None)], goods: Some((ALCOHOL, 10, 20)) },
    Row { money: (0.9, 1.2), rel: &[Rel::Max(15, M | P | F)], hull: (280, 300, 1, None),
        gear: &[(TANK, 40, 1, C2), (ENGINE, 80, 2, C2), (RADAR, 45, 1, C2), (HOOK, 60, 1, C2), (W + 1, 45, 1, C2)], goods: None },
];

pub(crate) fn start_row(i: usize) -> crate::balance::StartRow {
    let row = &ROWS[i];
    crate::balance::StartRow {
        money: row.money,
        hull: (row.hull.0, row.hull.1),
        level: row.hull.2,
        condition: row.hull.3,
        goods: row.goods.map(|(_, a, b)| (a, b)),
        relations: std::array::from_fn(|j| {
            row.rel.get(j).map(|r| match *r {
                Rel::Max(x, _) | Rel::Min(x, _) | Rel::Add(x, _) => (x, None),
                Rel::MaxRnd(a, b, _) => (a, Some(b)),
            })
        }),
        gear: std::array::from_fn(|j| {
            row.gear
                .get(j)
                .map(|&(_, size, level, condition)| crate::balance::StartGear {
                    size,
                    level,
                    condition,
                })
        }),
    }
}

/// Стартовый предмет экрана новой игры `c` → вид, номер орудия, размер, уровень.
pub(crate) fn start_item(c: u8) -> (u8, u8, i32, i32) {
    match c {
        1 => (TANK, 0, 28, 2),
        2 => (ENGINE, 0, 40, 2),
        3 => (RADAR, 0, 30, 2),
        4 => (SCANNER, 0, 21, 2),
        5 => (DROID, 0, 40, 2),
        6 => (HOOK, 0, 40, 2),
        7 => (DEFENSE, 0, 40, 2),
        8 => (OFFER_WEAPON, 1, 21, 3),
        9 => (OFFER_WEAPON, 2, 40, 2),
        10 => (OFFER_WEAPON, 3, 75, 2),
        11 => (OFFER_WEAPON, 4, 20, 1),
        12 => (OFFER_WEAPON, 5, 21, 1),
        _ => (RADAR, 0, 21, 2),
    }
}

/// Множитель «награды боя» `к_арк` по уровню «баланс» `L7`: 1,3 / 1 / 0,6 / 0,3, дальше
/// `0,3 · 0,5^(у − 3)` (общая таблица `crate::levels`).
pub fn arcade_k(l: u8) -> f32 {
    crate::levels::k_arc(l) as f32
}

/// `RoundTens(x) = Round(x) div 10 · 10`.
fn round_tens(x: f64) -> i64 {
    (x.round_ties_even() as i64).div_euclid(10) * 10
}

/// `RF(a, b)` по зерну галактики без тяги.
fn rf(seed: i32, a: f64, b: f64) -> f64 {
    let lo = (1000.0 * a + 1.0).floor() as i64;
    let hi = (1000.0 * b + 1.0).floor() as i64;
    let m = i64::from(seed).rem_euclid(hi - lo + 1) + lo;
    m as f64 / 1000.0
}

/// Ступень эффективного уровня `Э`: 0 при `Э < 6`, затем +1 на каждые 8, не больше 9.
pub fn boss_stage(e: i32) -> i32 {
    crate::balance::Opening::default().stage(e)
}

/// Множитель корпусов боссов `М` по `Э`: 0,8 / 1 / 1,2 / 1,5 при 0 / 8 / 16 / 24, линейно, дальше тем же шагом.
pub fn boss_hull_mult(e: i32) -> f64 {
    crate::balance::Opening::default().hull_factor(e)
}
impl crate::balance::Opening {
    fn stage(&self, e: i32) -> i32 {
        if e < self.first_stage {
            0
        } else {
            ((e - self.first_stage) / self.stage_step + 1).min(9)
        }
    }
    fn hull_factor(&self, e: i32) -> f64 {
        let e = f64::from(e.max(0));
        if e <= self.growth_end {
            self.start + self.growth * e
        } else {
            self.late_start + (e - self.growth_end) * self.late_growth / self.late_step
        }
    }
}

pub const RULES_OFF: [u8; 44] = [
    0, 0, 0, 0, 0, 0, 8, 8, 0, 16, 8, 8, 8, 1, 1, 1, 0, 8, 8, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

impl World {
    /// Эффективный уровень `Э`: при своих правилах (байт 0 не 0) — байт 1 как есть, иначе сумма восьми
    /// уровней сложности.
    pub fn effective_level(&self) -> i32 {
        match self.ai.rules.as_slice() {
            [on, dom, ..] if *on != 0 => i32::from(*dom),
            _ => self.ai.difficulty.iter().map(|&x| i32::from(x)).sum(),
        }
    }

    /// Байт `byte` правил партии, если свои правила включены (байт 0 не 0); иначе `None` —
    /// игра берёт своё умолчание.
    pub fn rule(&self, byte: usize) -> Option<u8> {
        match self.ai.rules.as_slice() {
            [on, ..] if *on != 0 => self.ai.rules.get(byte).copied(),
            _ => None,
        }
    }

    /// Множитель правила-«процента» `0,5 + b/16`; выключены — 1.
    pub fn rule_mult(&self, byte: usize) -> f64 {
        self.rule(byte).map_or(1.0, |b| 0.5 + f64::from(b) / 16.0)
    }

    /// Агрессия доминаторов: вторжения и миссия Келлера; выключены — `Э`.
    pub fn dom_aggro(&self) -> i32 {
        self.rule(2)
            .map_or_else(|| self.effective_level(), i32::from)
    }

    /// Появление доминаторов: задержка появления на планете; выключены — `Э`.
    pub fn dom_spawn(&self) -> i32 {
        self.rule(3)
            .map_or_else(|| self.effective_level(), i32::from)
    }

    /// Уровень пиратов `Ур`: рейды клановых пиратов и налёт на базу; выключены — `8 · L0`.
    pub fn pirate_level(&self) -> i32 {
        self.rule(4)
            .map_or_else(|| 8 * i32::from(self.ai.difficulty[0]), i32::from)
    }

    /// Порог пробы особого модуля в магазинах, %: проба `I[1, 100]` больше порога — модуля нет;
    /// выключены — 30.
    pub fn akrin(&self) -> i32 {
        self.rule(9).map_or(30, i32::from)
    }

    /// Порог терпимости ИИ к хламу `T`: расчистка предметов; выключены — 7.
    pub fn junk_t(&self) -> f64 {
        self.rule(19).map_or(7.0, f64::from)
    }

    /// Признак-правило `byte` включено (байт не 0 при своих правилах).
    pub fn rule_on(&self, byte: usize) -> bool {
        self.rule(byte).is_some_and(|b| b != 0)
    }

    /// Деньги по уровню `L1`: 4 000, 1 300, 800, 400, выше — `400·0,5^(L1−3)`.
    pub(crate) fn start_money(&self) -> f64 {
        let cfg = &self.rules.balance.starting_kit;
        match self.ai.difficulty[1] {
            l @ 0..=2 => cfg.cash[l as usize],
            l => (cfg.cash[3] * cfg.cash_decay.powi(i32::from(l) - 3)).round_ties_even(),
        }
    }

    /// Игрок этапа 2б: рейнджер на домашней планете `home` с зерном и карьерами из
    /// генератора; корпус рейнджера (серия — тяги генератора галактики), снаряжение новичка и четыре вызова покупки по
    /// наборам домашней планеты; деньги по `L1`; навыки 0. Корабль — человека (`human`, стоит на планете и решений не
    /// принимает), локальный и свободный для первого вошедшего; рейнджер галактики (отношения по таблице рас), дом к
    /// нему `+100`. Затем пересчёт капитала и силы рейнджеров.
    pub fn new_player(&mut self, home: PlanetId, p: &NewPlayer) -> ShipId {
        let Some(planet) = self.planets.get(&home).cloned() else {
            return 0;
        };
        let id = self.take_ship_id();
        let mut s = self.newborn(&planet, id, p.seed);
        let race = usize::from(p.race.min(4));
        s.ai.money = self.start_money() as u32;
        // Покупает ещё обычный рейнджер. Карьера и навыки участвуют в оценке предложений,
        // а выбор временного имени сдвигает генератор перед выдачей двигателя.
        let mut rng = ShipRng(s.ai.rng);
        self.init_ranger(&mut s, race as i32, &mut rng);
        s.race = race as i32;
        let owner = race as u8;
        self.give_hull(
            &mut s,
            (HULL_RANGER, 1, self.rules.balance.opening.hull),
            owner,
        );
        // Временное снаряжение до предпрогона: размеры и уровни тянет сам корабль.
        let cfg = &self.rules.balance;
        let kit = &cfg.opening;
        let level = rng.int(1, cfg.new_ship.engine_level);
        let factor = if rng.int(1, cfg.birth_scale.engine_roll) == 1 {
            2.0
        } else {
            1.5
        };
        let mut bits = vec![
            (TANK, 0, 1, kit.tank),
            (ENGINE, 0, level, rd(f64::from(kit.engine) * factor)),
        ];
        if self.has_slot(&s, 3) {
            bits.push((HOOK, 0, rng.int(1, cfg.new_ship.hook_level), kit.hook));
        }
        bits.push((OFFER_WEAPON, 1, 1, kit.weapon));
        if self.has_slot(&s, 0) {
            let factor = [1.5, 1.0, 0.7][(rng.int(2, 4) - 2) as usize];
            bits.push((RADAR, 0, 1, rd(f64::from(kit.radar) * factor)));
        }
        s.ai.rng = rng.0;
        self.add_gear(&mut s, owner, &bits);
        // Как при рождении NPC, обе оценки скорости — от исходного двигателя.
        let start = rd(self.formula_speed(&s));
        (s.ai.smooth_speed, s.ai.enemy_speed) = (start, start);
        let mut prng = ShipRng(planet.ai.rng);
        self.newborn_purchases(&mut s, &planet, &mut prng, 4);
        if let Some(q) = self.planets.get_mut(&home) {
            q.ai.rng = prng.0;
        }
        // Сила для рейтинга запоминается при последней покупке, ещё с навыками NPC.
        s.speed = self.formula_speed(&s);
        self.add_to_star(s);
        self.register_ranger(id);
        // Выбор экрана новой игры заменяет временные данные после всех четырёх покупок.
        let s = self.ships.get_mut(&id).expect("только что добавлен");
        s.name.clone_from(&p.name);
        s.ai.face = p.face;
        let [trade, pirate, warrior] = p.careers;
        s.ai.preference = if warrior > trade.max(pirate) {
            2
        } else if pirate > trade {
            1
        } else {
            0
        };
        s.ai.advance = [0; 3];
        s.ai.skills = [0; 6];
        s.ai.career = p.careers.map(|c| c.clamp(0, 100) as u8);
        // Стартовые узлы игрока — `RoundTens(200 · к_арк(L7))`.
        s.ai.base_nodes = round_tens(f64::from(
            self.rules.balance.opening.nodes
                * self.rules.balance.difficulty.arcade(self.ai.difficulty[7]) as f32,
        )) as i32;
        s.look.label = LABEL_PLAYER;
        s.human = true;
        // Нет поля только у старого сохранения. Новый пилот начинает без смен подданства.
        s.ai.nation_days = Some(Vec::new());
        // «Дней без игрока» — 100, как у всякого нового корабля, иммунитет — 50.
        s.ai.no_player_days = self.rules.balance.birth_scale.unseen;
        s.ai.health.immunity = self.rules.balance.founding.immunity;
        self.change_home_relation(id, home, self.rules.balance.opening.home);
        self.local_ship = Some(id);
        self.player_ships_free = vec![id];
        self.recount_capital();
        self.recount_strength();
        id
    }

    /// Одни сутки предпрогона. Номер 0 — только сутки галактики: звезда игрока не
    /// идёт, прочие — без своих суток кораблей и планет; номер 1 — так же урезана звезда игрока; дальше — обычные сутки без
    /// подготовки его звезды. Игрок стоит на домашней планете и проходит свои сутки в номерах 2…300.
    pub fn prerun_day(&mut self, brain: &mut dyn crate::sim::Brain) {
        self.ai.prerun = true;
        self.next_day_with(brain);
        self.ai.prerun = false;
    }

    /// Отношение планеты `home` к рейнджеру `id` `+x` с потолком 100.
    fn change_home_relation(&mut self, id: ShipId, home: PlanetId, x: i32) {
        let Some(i) = self.ai.ranger_ids.iter().position(|&r| r == id) else {
            return;
        };
        if let Some(r) = self
            .planets
            .get_mut(&home)
            .and_then(|p| p.ai.relations.get_mut(i))
        {
            *r = (i32::from(*r) + x).clamp(0, 100) as u8;
        }
    }

    /// Боссы этапа 2б: Террон, Блазер, Келлер — `places` (звезда и зерно) в этом порядке, номера кораблей подряд;
    /// `ai.bosses` = [Блазер, Келлер, Террон]. Возвращает номера в порядке `places`.
    pub fn new_bosses(&mut self, places: [(StarId, u32); 3]) -> [ShipId; 3] {
        let e = self.effective_level();
        // Террон — серия 2, Блазер — 0, Келлер — 1.
        let series = [2u8, 0, 1];
        let mut out = [0; 3];
        for (k, &(star, seed)) in places.iter().enumerate() {
            out[k] = self.new_boss(star, seed, series[k], e);
        }
        self.ai.bosses = [out[1], out[2], out[0]];
        // Звезда Террона — цель «сборщика».
        self.ai.piece_star = places[0].0;
        out
    }

    /// Один босс серии `series` (0 Блазер, 1 Келлер, 2 Террон) в звезде `star` с зерном `seed` при эффективном уровне
    /// `e`.
    fn new_boss(&mut self, star: StarId, seed: u32, series: u8, e: i32) -> ShipId {
        let id = self.take_ship_id();
        let p = service_planet(star);
        let mut s = self.newborn(&p, id, seed);
        let mut srng = ShipRng(seed);
        let (name, _, _, _) = SERIES[usize::from(series)];
        Self::set_kind(
            &mut s,
            LABEL_DOMINATOR,
            OWNER_DOMINATORS,
            format!("Ruins.{name}"),
        );
        s.race = 0;
        s.planet = None;
        s.ai.home = 0;
        s.ai.relations.clear();
        s.ai.money = i32::MAX as u32;
        s.look.dominator = Some((0, series));
        s.gear.boss = true;
        s.gear.tech_knowledge = 8;
        // Навыки без тяг: меткость, маневренность и лидерство 6, прочие 0; свободного опыта нет.
        s.ai.skills = [6, 6, 0, 0, 0, 6];
        s.collision_radius = self.rules.balance.opening.radius;
        s.name = self
            .lines_opt(&format!("ShipType.Dominator.{name}.0"))
            .unwrap_or_else(|| name.to_string());
        // Первая тяга генератора босса — узлы `Round(f32(f32(F[0,8; 1,2] · 500) · м))`, `м` — множитель выпадения
        // узлов (только Блазер при своих правилах: `0,5 + 0,0625 · байт 10`); вторая — корпус
        // `(Round(f32(f32(f32(вместимость · база) · М) · F[0,9; 1,1])) div 100) · 100`; всё в `f32`.
        let f = srng.real(
            self.rules.balance.opening.node_min,
            self.rules.balance.opening.node_max,
        ) as f32;
        let mult = match self.ai.rules.as_slice() {
            [on, ..] if series == 0 && *on != 0 => {
                0.5 + 0.0625 * f32::from(self.ai.rules.get(10).copied().unwrap_or(8))
            }
            _ => 1.0,
        };
        let nodes = (f * self.rules.balance.opening.boss_nodes * mult).round_ties_even();
        s.ai.nodes = nodes.clamp(0.0, f32::from(u16::MAX)) as u16;
        let base = [
            self.rules.balance.opening.blazer,
            self.rules.balance.opening.keller,
            self.rules.balance.opening.terron,
        ][usize::from(series)];
        let f = srng.real(
            self.rules.balance.opening.hull_min,
            self.rules.balance.opening.hull_max,
        ) as f32;
        let capacity = self.rules.hull_average_size as f32 / 500.0;
        let size = ((capacity * base) * self.rules.balance.opening.hull_factor(e) as f32 * f)
            .round_ties_even() as i32
            / 100
            * 100;
        // При малых параметрах округление до сотен не должно дать нулевой корпус.
        let size = size.max(100);
        let stage = self.rules.balance.opening.stage(e);
        let weapons: &[u8] = match series {
            2 if stage > 1 => &[13, 4, 4, 9, 15],
            2 => &[13, 4, 4, 9],
            0 if stage > 0 => &[15, 15, 13, 11, 12],
            0 => &[15, 15, 13, 11],
            _ if stage > 0 => &[15, 14, 13, 9, 10],
            _ => &[15, 14, 13, 9],
        };
        let droid = rd(remap(
            f64::from(e),
            0.0,
            self.rules.balance.opening.droid_end,
            self.rules.balance.opening.droid_min,
            self.rules.balance.opening.droid_max,
        ));
        let owner = OWNER_DOMINATORS as u8;
        let mut bits = vec![
            (TANK, 0, 8, self.rules.balance.opening.boss_tank),
            (ENGINE, 0, 8, self.rules.balance.opening.boss_engine),
        ];
        for &w in weapons {
            let b = self
                .rules
                .shop
                .item_avg_size
                .get(&format!("Weapon.{w}"))
                .copied()
                .unwrap_or(30.0);
            bits.push((
                OFFER_WEAPON,
                w,
                8,
                rd(b * self.rules.balance.opening.boss_weapon),
            ));
        }
        bits.extend([
            (DEFENSE, 0, 8, self.rules.balance.opening.boss_defense),
            (DROID, 0, droid, self.rules.balance.opening.boss_droid),
        ]);
        let hull_id = self.take_item_id();
        {
            let v = View::new(self);
            s.gear.equipment = vec![hull_item(&v, HULL_KLING, 8, size, owner, -1, hull_id)];
        }
        self.add_gear(&mut s, owner, &bits);
        let grade = match stage {
            0 => None,
            1 => Some(0),
            2 => Some(1),
            _ => Some(2),
        };
        // Защита Блазера «стандартна», пока её целый процент такой же, как при создании: у уровня 8 — 69,
        // то есть при `Э = 1`.
        let percent = |it: &GearItem| it.defense.map(|k| rd(k * 100.0));
        let mut plain_shield = false;
        {
            let v = View::new(self);
            for it in &mut s.gear.equipment {
                match (series, it.kind) {
                    (2, HULL) | (0, HULL) => {
                        it.armor = rd(f64::from(e) / self.rules.balance.opening.armor_divisor)
                            + self.rules.balance.opening.armor_base
                    }
                    (0, DEFENSE) => {
                        let made = percent(it);
                        it.defense = Some(
                            (self.rules.balance.opening.shield
                                - self.rules.balance.opening.shield_step * f64::from(e))
                            .max(self.rules.balance.opening.shield_floor),
                        );
                        plain_shield = percent(it) == made;
                    }
                    (1, DROID) => it.droid = (i32::from(it.droid) + e).clamp(0, 255) as u8,
                    (2, 62) | (2, 58) => {
                        it.range = (i32::from(it.range) + self.rules.balance.opening.range * e)
                            .clamp(0, 65535) as u16;
                        // Наименьший урон не меняется.
                        it.dmg_max += e / self.rules.balance.opening.damage_step;
                    }
                    _ => {}
                }
                if series != 0
                    && it.kind == DEFENSE
                    && let Some(g) = grade
                {
                    buy::improve(&v, it, 0, g);
                }
            }
            // Общее улучшение стандартного снаряжения — последним: нестандартные предметы (их показатели
            // уже правлены выше) без тяги; у прочих `U < 0,25` — улучшение, вид по ступени `Э`, «любое» —
            // `Si(0, 2, день · номер предмета)`.
            let any = |id: u32| v.day().wrapping_mul(id) % 3;
            for it in &mut s.gear.equipment {
                let custom = match (series, it.kind) {
                    (0 | 2, HULL) => true,
                    (0, DEFENSE) => !plain_shield,
                    (_, DEFENSE) => grade.is_some(),
                    (2, 62 | 58) | (1, DROID) => e > 0,
                    _ => false,
                };
                if custom || srng.unit() >= self.rules.balance.opening.improve {
                    continue;
                }
                let g = match stage {
                    0 if srng.unit() < self.rules.balance.opening.level_zero => 0,
                    1 if srng.unit() < self.rules.balance.opening.level_next => 0,
                    2 if srng.unit() < self.rules.balance.opening.level_next => 1,
                    3 if srng.unit() < self.rules.balance.opening.level_next => 2,
                    0..=3 => any(it.id),
                    _ => 2,
                };
                let weapon = if (50..=67).contains(&it.kind) {
                    it.kind - 49
                } else {
                    0
                };
                buy::improve(&v, it, weapon, g);
            }
        }
        s.look.hull = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == HULL)
            .map(|h| HullLook {
                weight: h.size,
                kind: h.hull_kind,
                owner: h.owner,
                flagship: h.flagship,
            });
        (s.x, s.y) = if series == 2 {
            (self.rules.balance.opening.terron_x, 0.0)
        } else {
            (0.0, 0.0)
        };
        s.ai.rng = srng.0;
        s.speed = self.formula_speed(&s);
        s.ai.smooth_speed = rd(s.speed);
        if let Some(st) = self.stars.get_mut(&star) {
            st.ai.control[2] = series;
        }
        self.count_newborn_dominator(star);
        self.add_to_star(s);
        id
    }

    /// Этап 8 для локального корабля: к первому центру рейнджеров звезды (иначе на планету), «железная
    /// воля», два навыка `+1`, два стартовых предмета на склад, корабль по характеру, дом `+100`.
    pub fn player_start(&mut self, c: &StartChoice) {
        self.start_with_background(c, false);
    }

    fn start_with_background(&mut self, c: &StartChoice, joining: bool) {
        let Some(id) = self.local_ship else {
            return;
        };
        let Some(s) = self.ships.get(&id) else {
            return;
        };
        let star = s.star;
        let home = s.ai.home;
        let rc = self
            .ships
            .values()
            .filter(|x| x.star == star && !x.hyper && x.ship_type == RANGER_CENTER)
            .min_by_key(|x| (x.list_pos, x.id))
            .map(|x| (x.id, x.x, x.y));
        let place = match rc {
            Some((st, x, y)) => {
                let s = self.ships.get_mut(&id).expect("корабль игрока");
                s.docked = Some(st);
                s.planet = None;
                (s.x, s.y) = (x, y);
                (1, st)
            }
            None => {
                let dom = self
                    .stars
                    .get(&star)
                    .is_some_and(|z| z.ai.control[0] == crate::ai::view::SIDE_DOMINATORS);
                let planets: Vec<&Planet> = self.stars[&star]
                    .planets
                    .iter()
                    .filter_map(|p| self.planets.get(p))
                    .collect();
                let pick = planets
                    .iter()
                    .find(|p| !dom && p.owner <= 4)
                    .or_else(|| planets.iter().find(|p| p.owner == 6))
                    // «Иначе планета 0» — правило новой игры; вошедшего ставить некуда — на планету дома.
                    .map_or(if joining { home } else { 0 }, |p| p.id);
                let s = self.ships.get_mut(&id).expect("корабль игрока");
                s.planet = Some(pick);
                s.docked = None;
                (0, pick)
            }
        };
        self.ai.iron_will = c.iron;
        let s = self.ships.get_mut(&id).expect("корабль игрока");
        for k in c.skills {
            let k = usize::from(k.min(5));
            s.ai.skills[k] = (s.ai.skills[k] + 1).min(6);
        }
        // Стартовые предметы: улучшение по `L7` — 0 крупное, 1 среднее, 2 малое.
        let grade = match self.ai.difficulty[7] {
            0 => Some(2),
            1 => Some(1),
            2 => Some(0),
            _ => None,
        };
        let owner = s.owner.clamp(0, 7) as u8;
        for it in c.items {
            let (kind, weapon, size, level) = start_item(it);
            let (size, level) = self
                .rules
                .balance
                .starting_kit
                .items
                .get(usize::from(it).wrapping_sub(1))
                .copied()
                .unwrap_or((size, level));
            let iid = self.take_item_id();
            let v = View::new(self);
            let mut item = gear(&v, kind, weapon, level, size, owner, iid);
            if let Some(g) = grade {
                buy::improve(&v, &mut item, weapon, g);
            }
            item.installed = false;
            self.stored_items.push(StoredItem {
                order: self.next_storage_order(),
                ship: id,
                place_kind: place.0,
                place: place.1,
                cell: 0,
                item,
            });
        }
        self.ship_by_character(id, c, place);
        if home != 0 {
            self.change_home_relation(id, home, 100);
        }
        let health = &mut self.ships.get_mut(&id).expect("корабль игрока").ai.health;
        health.sources = vec![String::new(); 24];
        // П. 6: склад сортируется, страницы `sys_storage<N>`.
        self.rebuild_storage(id);
        // П. 7: глобальные скрипты для звезды игрока, «вход» 0.
        let background = mv_core::background::story(c.background);
        if let Some((name, base)) = background
            && base == c.character
            && self.ai.scripts_on
            && self.script_code.contains_key("Script.Mod_EvoNewBeginnings")
        {
            self.launch_background(id, star, name, joining);
        } else {
            self.global_launch(star, 0);
        }
    }

    /// Новый игрок партии, вошедший новым именем: рейнджер с выбором
    /// экрана создания — раса, портрет, имя (`p`), характер, навыки, предметы — рождается в звезде `star` (звезда хоста):
    /// дом — первая обитаемая планета звезды, какой бы расы она ни была (иначе первая планета), дальше этап 8 как у новой игры (центр рейнджеров звезды или планета). Корабль — первый в очереди свободных кораблей
    /// игроков: его берёт следующий [`World::join`] (вызывать сразу после); локальный корабль и «железная воля» партии не меняются. `None` — в звезде
    /// нет планет.
    pub fn new_joiner(&mut self, star: StarId, p: &NewPlayer, c: &StartChoice) -> Option<ShipId> {
        let star = self.joiner_star(star);
        let home = {
            let planets: Vec<&Planet> = self
                .stars
                .get(&star)?
                .planets
                .iter()
                .filter_map(|id| self.planets.get(id))
                .collect();
            planets
                .iter()
                .find(|q| q.owner <= 4)
                .or(planets.first())?
                .id
        };
        let (local, free, iron) = (
            self.local_ship,
            std::mem::take(&mut self.player_ships_free),
            self.ai.iron_will,
        );
        let id = self.new_player(home, p);
        self.local_ship = Some(id);
        self.start_with_background(
            &StartChoice {
                seed: self.ai.seed,
                ..*c
            },
            true,
        );
        self.local_ship = local;
        self.ai.iron_will = iron;
        self.player_ships_free = free;
        self.player_ships_free.insert(0, id);
        Some(id)
    }

    /// Планета или центр рейнджеров звезды `star`, где может появиться рейнджер (правило [`Self::player_start`]): вид
    /// места (0 — планета, 1 — станция), номер и положение.
    pub(crate) fn start_berth(&self, star: StarId) -> Option<(u8, u32, (f64, f64))> {
        let rc = (self.ships.values())
            .filter(|x| x.star == star && !x.hyper && x.ship_type == RANGER_CENTER)
            .min_by_key(|x| (x.list_pos, x.id));
        if let Some(x) = rc {
            return Some((1, x.id, (x.x, x.y)));
        }
        let st = self.stars.get(&star)?;
        let dom = st.ai.control[0] == crate::ai::view::SIDE_DOMINATORS;
        let planet = |ok: &dyn Fn(&Planet) -> bool| {
            (st.planets.iter())
                .filter_map(|p| self.planets.get(p))
                .find(|p| ok(p))
        };
        planet(&|p| !dom && p.owner <= 4)
            .or_else(|| planet(&|p| p.owner == 6))
            .map(|p| (0, p.id, p.pos_at(0.0)))
    }

    /// Звезда, где появится вошедший: звезда хоста, а если встать там негде, — ближайшая к ней с таким местом, сперва под коалицией.
    pub(crate) fn joiner_star(&self, star: StarId) -> StarId {
        if self.start_berth(star).is_some() {
            return star;
        }
        let near = View::light(self).stars_by_dist(star);
        let fits = |z: &StarId| self.start_berth(*z).is_some();
        let ours = |z: &StarId| {
            fits(z)
                && (self.stars.get(z))
                    .is_some_and(|s| s.ai.control[0] == crate::ai::view::SIDE_COALITION)
        };
        (near.iter().copied().find(|z| ours(z)))
            .or_else(|| near.iter().copied().find(|z| fits(z)))
            .unwrap_or(star)
    }

    pub(crate) fn storage_sort_order(&self) -> Vec<crate::shipcmd::store_cell::Rec> {
        let star = |kind: u8, place: u32| {
            if kind == 0 {
                self.planets.get(&place).map_or(0, |p| p.star)
            } else {
                self.ships.get(&place).map_or(0, |s| s.star)
            }
        };
        // Микромодуль: ступень по приоритету шаблона, затем номер модуля.
        let mm = |it: &GearItem| -> (std::cmp::Reverse<u8>, i32) {
            match it.mm.filter(|_| it.kind == crate::item_look::MODULE) {
                Some(r) => {
                    let tier = usize::try_from(r.index - 1)
                        .ok()
                        .and_then(|i| self.rules.shop.modules.get(i))
                        .map_or(3, |m| crate::item_look::module_tier(m.priority));
                    (std::cmp::Reverse(tier), r.index)
                }
                None => (std::cmp::Reverse(0), 0),
            }
        };
        use crate::shipcmd::store_cell::Rec;
        let items = self.stored_items.iter().enumerate().map(|(i, x)| {
            let key = (
                star(x.place_kind, x.place),
                x.place_kind,
                x.place,
                x.item.kind,
                mm(&x.item),
                x.item.size,
                // Записи товаров — без знака, предметы — со знаком: порядок общий.
                i64::from(x.item.price),
            );
            (x.order, key, Rec::Item(i))
        });
        let goods = self.storage.iter().enumerate().map(|(i, g)| {
            let key = (
                star(g.place_kind, g.place),
                g.place_kind,
                g.place,
                g.kind,
                (std::cmp::Reverse(0), 0),
                g.count,
                i64::from(g.price),
            );
            (g.order, key, Rec::Goods(i))
        });
        let mut records: Vec<_> = items.chain(goods).collect();
        records.sort_by_key(|r| r.0);
        exchange_sort_by_key(&mut records, |r| r.1);
        records.into_iter().map(|(_, _, rec)| rec).collect()
    }

    pub(crate) fn sort_storage(&mut self) {
        let records = self.storage_sort_order();
        self.apply_storage_order(&records);
    }

    pub(crate) fn apply_storage_order(&mut self, records: &[crate::shipcmd::store_cell::Rec]) {
        use crate::shipcmd::store_cell::Rec;
        for (order, &record) in records.iter().enumerate() {
            match record {
                Rec::Item(i) => self.stored_items[i].order = order as u64,
                Rec::Goods(i) => self.storage[i].order = order as u64,
            }
        }
        self.stored_items.sort_by_key(|x| x.order);
        self.storage.sort_by_key(|g| g.order);
    }
}

pub(crate) fn exchange_sort_by_key<T, K: Ord>(v: &mut [T], key: impl Fn(&T) -> K) {
    let mut keys: Vec<K> = v.iter().map(&key).collect();
    for i in 0..v.len() {
        for j in i + 1..v.len() {
            if keys[i] > keys[j] {
                v.swap(i, j);
                keys.swap(i, j);
            }
        }
    }
}

impl World {
    /// Вес корпуса нового рейнджера от размера `size`, с которым он создан: поправка на сложность и запас
    /// места сверх снаряжения весом `used`. Цена корпуса остаётся от прежнего размера.
    pub(crate) fn newbie_hull(&self, size: i32, used: i32) -> i32 {
        let l7 = self.ai.difficulty[7];
        let kit = &self.rules.balance.starting_kit;
        let k_task = self.rules.balance.difficulty.term(l7);
        let k_event = self.rules.balance.difficulty.event(l7);
        let mut w =
            round_tens(f64::from(size) * self.rules.hull_average_size / 500.0 / k_task) as i32;
        while f64::from(w - used) < kit.reserve / k_event {
            w += self.rules.balance.voyage.increase;
        }
        w + kit.extra.get(usize::from(l7)).copied().unwrap_or(0)
    }

    /// Корабль по характеру: снаряжение заново по строке `раса · 5 + характер`, деньги по зерну галактики,
    /// отношения коалиционных планет с событием `GlobalChangeToPlayerReputation`, корпус и его вес, товар на склад.
    fn ship_by_character(&mut self, id: ShipId, c: &StartChoice, place: (u8, u32)) {
        let Some(s) = self.ships.get(&id) else {
            return;
        };
        let race = s.race.clamp(0, 4) as usize;
        let index = race * 5 + usize::from(c.character.clamp(1, 5)) - 1;
        // Предпочитаемая карьера игрока — по характеру: 1 и 2 — воин, 3 — торговец, 4 и 5 —
        // пират.
        let preference = match c.character.clamp(1, 5) {
            1 | 2 => 2,
            3 => 0,
            _ => 1,
        };
        let row = &ROWS[index];
        let cfg = self.rules.balance.starting_kit.rows[index];
        let owner = s.owner.clamp(0, 7) as u8;
        let mut prng = ShipRng(s.ai.rng);
        let money = round_tens(rf(c.seed, cfg.money.0, cfg.money.1) * self.start_money());
        let idx = self.ai.ranger_ids.iter().position(|&r| r == id);
        // Прибавка за обаяние к «+x»: эффективное обаяние `О` корабля, с которого уже снято снаряжение.
        let charm = {
            let mut bare = s.clone();
            bare.gear.equipment.clear();
            bare.gear.artifacts.clear();
            crate::ai::buy::skill_of(self, &bare, 4)
        };
        for (j, r) in row.rel.iter().enumerate() {
            let (x, high) = cfg.relations[j].expect("поправка отношения стартового набора");
            let (mode, x, mask) = match *r {
                Rel::Max(_, m) => (0, x, m),
                Rel::Min(_, m) => (1, x, m),
                Rel::Add(_, m) => (2, x, m),
                Rel::MaxRnd(_, _, m) => (0, prng.int(x, high.unwrap_or(x)), m),
            };
            let add = if charm > 0 {
                x + rd(f64::from(charm) * f64::from(x) * self.rules.balance.starting_kit.charm)
            } else {
                x
            };
            if let Some(i) = idx {
                for p in self.planets.values_mut() {
                    if !(0..=4).contains(&p.owner) || mask & (1 << p.owner) == 0 {
                        continue;
                    }
                    if let Some(v) = p.ai.relations.get_mut(i) {
                        let old = i32::from(*v);
                        *v = match mode {
                            0 => old.min(x),
                            1 => old.max(x),
                            _ => old + add,
                        }
                        .clamp(0, 100) as u8;
                    }
                }
            }
            self.ai.events.push(GalaxyEvent {
                texts: Vec::new(),
                kind: "GlobalChangeToPlayerReputation".into(),
                day: self.day as i32,
                data: vec![mode, x, i32::from(mask)],
            });
        }
        let size = prng.int(cfg.hull.0, cfg.hull.1);
        if let Some((a, b)) = cfg.condition {
            prng.int(a, b);
        }
        let hull_id = self.take_item_id();
        let mut eq = {
            let v = View::new(self);
            vec![hull_item(
                &v,
                HULL_RANGER,
                cfg.level,
                size,
                owner,
                -1,
                hull_id,
            )]
        };
        for (j, &(kind, ..)) in row.gear.iter().enumerate() {
            let crate::balance::StartGear {
                size,
                level,
                condition: cond,
            } = cfg.gear[j].expect("предмет стартового набора");
            let (k, w) = if kind > W {
                (OFFER_WEAPON, kind - W)
            } else {
                (kind, 0)
            };
            let iid = self.take_item_id();
            let v = View::new(self);
            let mut it = gear(&v, k, w, level, size, owner, iid);
            if let Some((a, b)) = cond {
                it.condition = f64::from(prng.int(a, b));
            }
            eq.push(it);
        }
        if let (Some((kind, ..)), Some((a, b))) = (row.goods, cfg.goods) {
            let count = prng.int(a, b);
            let prices = &self.rules.balance.starting_kit;
            let divisor = if race == 1 && c.character == 4 {
                prices.special_divisor
            } else {
                prices.cargo_divisor
            };
            let unit_price = self.price_bounds()[usize::from(kind)].mid / divisor;
            let cell = self.free_cell_at(id, place.0, place.1);
            self.storage.push(StoredGoods {
                order: self.next_storage_order(),
                ship: id,
                place_kind: place.0,
                place: place.1,
                cell,
                kind,
                count,
                price: (i64::from(count) * i64::from(unit_price)).clamp(0, i64::from(u32::MAX))
                    as u32,
                id: 0,
            });
            // Такой же товар другого новичка на общем складе — одна запись.
            self.merge_stored_goods();
        }
        let used: i32 = eq.iter().filter(|i| i.kind != HULL).map(|i| i.size).sum();
        let w = self.newbie_hull(size, used);
        if let Some(h) = eq.first_mut() {
            h.size = w;
            h.hp = w;
        }
        let s = self.ships.get_mut(&id).expect("корабль игрока");
        s.gear.artifacts.clear();
        s.gear.equipment = eq;
        s.ai.preference = preference;
        s.ai.money = money.clamp(0, i64::from(u32::MAX)) as u32;
        s.ai.rng = prng.0;
        Self::sync_hull_look(s);
        let speed = self.formula_speed(&self.ships[&id]);
        let s = self.ships.get_mut(&id).expect("корабль игрока");
        s.speed = speed;
        s.ai.smooth_speed = rd(speed);
        // Место, запомненное со снаряжением предпрогона, больше не верно: до ближайшего пересчёта — свежее.
        if let Some(m) = &mut s.ai.measures {
            m.free = None;
        }
        self.normalize_places(id);
    }
}
