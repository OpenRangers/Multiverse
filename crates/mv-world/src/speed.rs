use crate::model::*;

/// Вид предмета: корпус, бак, двигатель.
pub const HULL: u8 = 42;
pub const TANK: u8 = 43;
pub const ENGINE: u8 = 44;
/// Орудия: виды 50–68.
pub const WEAPON_FIRST: u8 = 50;
pub const WEAPON_LAST: u8 = 68;

/// Номера болезни и стимулятора, которые меняют скорость.
const DISEASE_MASS_MALOC: usize = 9;
/// Артефакт «антиграв» (вид 22, `t_ArtefactAntigrav`) и его множитель массы `kArtefactAntigrav`.
const ART_ANTIGRAV: u8 = 22;
const STIMULANT_SPEED: usize = 17;

/// Линейное отображение `x` из `[x0, x1]` в `[y0, y1]` с отсечением.
pub fn lerp_clamped(x: f64, x0: f64, y0: f64, x1: f64, y1: f64) -> f64 {
    if x <= x0 {
        y0
    } else if x >= x1 {
        y1
    } else {
        y0 + (y1 - y0) * (x - x0) / (x1 - x0)
    }
}

/// Множитель скорости поворота: 1 при скорости до 200, 5 при скорости от 1000.
pub fn turn_k(speed: f64) -> f64 {
    turn_k_with(&Default::default(), speed)
}
pub(crate) fn turn_k_with(cfg: &crate::balance::Propulsion, speed: f64) -> f64 {
    lerp_clamped(speed, cfg.turn_min, 1.0, cfg.turn_max, cfg.turn_factor)
}

/// Номер вида бонуса по ключу шаблона.
pub fn bonus_number(key: &str) -> Option<u8> {
    Some(match key {
        "bonHull" => 0,
        "bonFuel" => 1,
        "bonSpeed" => 2,
        "bonJump" => 3,
        "bonRadar" => 4,
        "bonScan" => 5,
        "bonDroid" => 6,
        "bonHook" => 7,
        "bonDef" => 8,
        "bonWEnergy" => 9,
        "bonWSplinter" => 10,
        "bonWMissile" => 11,
        "bonWRadius" => 12,
        "bonSlotRadar" => 13,
        "bonSlotScaner" => 14,
        "bonSlotDroid" => 15,
        "bonSlotHook" => 16,
        "bonSlotDef" => 17,
        "bonSlotWeapon" => 18,
        "bonSlotArt" => 19,
        "bonSlotForsage" => 20,
        "bonHookRadius" => 21,
        "bonSkill1" => 22,
        "bonSkill2" => 23,
        "bonSkill3" => 24,
        "bonSkill4" => 25,
        "bonSkill5" => 26,
        "bonSkill6" => 27,
        "bonMass" => 28,
        "bonExtraAkrinEff" => 29,
        "bonExtraAkrinPenalty" => 30,
        "bonAmmo" => 31,
        "bonShots" => 32,
        "bonMissileSpeed" => 33,
        "bonShotSpeed" => 34,
        "bonHookMaxSpeed" => 35,
        "bonHookMinSpeed" => 36,
        "bonStimCapacity" => 37,
        "bonZonds" => 38,
        "bonAttacks" => 39,
        "bonResistAsteroid" => 40,
        "bonAIValue" => 41,
        _ => return None,
    })
}

/// Округление до целого, при .5 — к чётному.
pub fn round_even(v: f64) -> f64 {
    v.round_ties_even()
}

impl World {
    /// Шаблон микромодуля: по хэшу имени, иначе по номеру.
    pub(crate) fn template(&self, m: &ModRef) -> Option<&MicroTpl> {
        self.micro.lookup(m)
    }

    /// Предмет доминаторов у не-доминатора годен, только если знание техники корабля достаточно.
    pub fn usable_by_tech(&self, s: &Ship, it: &GearItem) -> bool {
        // «Знание техники без ограничений» — годно всё.
        if it.owner != 5 || s.ship_type == 0 || self.rule_on(21) {
            return true;
        }
        let source =
            s.ai.drone
                .as_ref()
                .and_then(|drone| self.ships.get(&drone.master))
                .unwrap_or(s);
        // У орудия смотрится уровень его вида, а не предмета.
        let level = match it.kind {
            50..=67 => self.rules.balance.economy.weapon_level[usize::from(it.kind - 50)],
            _ => self.custom_of(it).map_or(it.tech, |c| c.tech),
        };
        i32::from(level) - self.rules.balance.propulsion.tech_gap
            <= i32::from(source.gear.tech_knowledge)
    }

    /// Бонус вида `key` (`bonSpeed`, …) от особого и дополнительных модулей предмета.
    pub(crate) fn item_bonus(&self, it: &GearItem, key: &str) -> i32 {
        if it.special.is_none() && it.extra.is_empty() {
            return 0;
        }
        self.item_bonus_for(it, key, bonus_number(key))
    }

    /// [`World::item_bonus`] для корабля `s`: корабль не под расовым ограничением особого модуля или не владеет техникой
    /// предмета — 0.
    pub(crate) fn worn_bonus(&self, s: &Ship, it: &GearItem, key: &str) -> i32 {
        if self.usable_by_tech(s, it) && self.module_suits(s, it) {
            self.item_bonus(it, key)
        } else {
            0
        }
    }

    /// Бонус `key` добавочных модулей предмета с их числом, без поправки обычного модуля.
    pub(crate) fn extra_module_bonus(&self, it: &GearItem, key: &str) -> i32 {
        let number = bonus_number(key);
        (it.extra.iter())
            .map(|(m, n)| self.micro.bonus(m, key, number) * n)
            .sum()
    }

    /// Сумма бонуса `key` всех модулей предмета — особого, обычного и дополнительных с их числом; значения шаблонов как
    /// есть, без поправки акрина.
    pub(crate) fn modules_sum(&self, it: &GearItem, key: &str) -> i64 {
        let number = bonus_number(key);
        let get = |m: &ModRef| i64::from(self.micro.bonus(m, key, number));
        let one: i64 = it.special.iter().chain(&it.mm).map(get).sum();
        let extra: i64 = it.extra.iter().map(|(m, n)| get(m) * i64::from(*n)).sum();
        one + extra
    }

    fn item_bonus_for(&self, it: &GearItem, key: &str, number: Option<u8>) -> i32 {
        let get = |m: &ModRef| self.micro.bonus(m, key, number);
        let mut b = it.special.as_ref().map_or(0, get);
        for (m, n) in &it.extra {
            b += get(m) * n;
        }
        self.akrin_scaled(it, key, b)
    }

    /// Бонус `b` вида `key` с поправкой бонусов акрина обычного модуля предмета: ухудшение — на `Penalty` %, иначе — на
    /// `Eff` %. Сами бонусы акрина не пересчитываются.
    pub(crate) fn akrin_scaled(&self, it: &GearItem, key: &str, b: i32) -> i32 {
        if b != 0
            && !key.starts_with("bonExtraAkrin")
            && let Some(t) = it.mm.as_ref().and_then(|m| self.template(m))
        {
            let bad = if key == "bonMass" { b > 0 } else { b < 0 };
            let f = t
                .bon
                .get(if bad {
                    "bonExtraAkrinPenalty"
                } else {
                    "bonExtraAkrinEff"
                })
                .copied()
                .unwrap_or(0);
            return b + round_even(f64::from(f) * f64::from(b) * 0.0001) as i32;
        }
        b
    }

    /// Вклад надетого предмета снаряжения `it` (не корпуса) в сумму `key` корабля ([`World::ship_bonus`]).
    pub(crate) fn gear_share(&self, s: &Ship, it: &GearItem, key: &str) -> i32 {
        self.worn_share(s, it, key, bonus_number(key))
    }

    fn worn_share(&self, s: &Ship, it: &GearItem, key: &str, number: Option<u8>) -> i32 {
        // Обычный модуль лишь масштабирует уже имеющийся бонус предмета, а сам даёт кораблю только навыки и вместимость
        // стимуляторов; массу модуля корпуса прибавляет [`World::ship_mass`].
        // Урон, дальность и скорость ракет орудия в сумму корабля не идут: они уже в самом орудии.
        let counts = it.installed
            && !(it.broken && (TANK..=WEAPON_LAST).contains(&it.kind))
            && !(matches!(number, Some(9..=12 | 33))
                && (WEAPON_FIRST..=WEAPON_LAST).contains(&it.kind))
            && self.usable_by_tech(s, it);
        if counts {
            self.any_share(s, it, key, number)
        } else {
            0
        }
    }

    /// Бонус `key` предмета, который в сумму корабля входит: особый и добавочные модули, у навыков и вместимости
    /// стимуляторов — и обычный.
    fn any_share(&self, s: &Ship, it: &GearItem, key: &str, number: Option<u8>) -> i32 {
        let own = matches!(number, Some(22..=27 | 37));
        let mm = it.mm.as_ref().filter(|_| own);
        if it.special.is_none() && it.extra.is_empty() && mm.is_none() || !self.module_suits(s, it)
        {
            return 0;
        }
        self.item_bonus_for(it, key, number) + mm.map_or(0, |m| self.micro.bonus(m, key, number))
    }

    /// Суммарный бонус вида `key` корабля: собственный бонус (первая запись вида), корпус (первый в списке, без отметки
    /// «надет»), надетые предметы — все годные по технике — и надетые целые артефакты, у которых техника не смотрится; предмет, под расовое ограничение особого модуля которого корабль не
    /// подходит, бонусов не даёт ([`World::module_suits`]).
    pub fn ship_bonus(&self, s: &Ship, key: &str) -> i32 {
        let cfg = &self.rules.balance.propulsion;
        let number = bonus_number(key);
        let mut sum = number
            .and_then(|k| s.gear.bonuses.iter().find(|b| b.0 == k))
            .map_or(0, |b| b.1);
        // Модулей у большинства вещей нет: отсеиваем их до проверок техники.
        let own = matches!(number, Some(22..=27 | 37));
        let has_module =
            |it: &&GearItem| it.special.is_some() || !it.extra.is_empty() || own && it.mm.is_some();
        let gear = &s.gear.equipment;
        if let Some(h) = gear.iter().find(|i| i.kind == HULL).filter(has_module)
            && self.usable_by_tech(s, h)
        {
            sum += self.any_share(s, h, key, number);
        }
        for it in gear.iter().filter(|i| i.kind != HULL).filter(has_module) {
            sum += self.worn_share(s, it, key, number);
        }
        for it in s.gear.artifacts.iter().filter(has_module) {
            if it.installed && !it.broken {
                sum += self.any_share(s, it, key, number);
            }
        }
        // Магнит: при `Round(сила) ≥ 1` — сканер и защита `−м`, дальность оружия `−10м`, радар `−100м`.
        let m = crate::effects::effect_round(s, crate::effects::MAGNET);
        if m >= 1 {
            sum -= match key {
                "bonScan" | "bonDef" => m,
                "bonWRadius" => cfg.magnet_range * m,
                "bonRadar" => cfg.magnet_radar * m,
                _ => 0,
            };
        }
        sum
    }

    /// Установленный двигатель.
    fn engine_of<'a>(&self, s: &'a Ship) -> Option<&'a GearItem> {
        s.gear
            .equipment
            .iter()
            .find(|i| i.kind == ENGINE && i.installed)
    }

    /// Дальность прыжка двигателя с бонусами: `max(0, прыжок + сумма бонуса 3)`; прыжок
    /// делится пополам, если двигатель не годен по технологии; у сломанного двигателя результат умножается на 0,6
    /// и округляется. Нет двигателя — `None`.
    pub fn engine_jump_range(&self, s: &Ship) -> Option<i64> {
        let e = self.engine_of(s)?;
        let mut jump = f64::from(e.jump_range());
        if !self.usable_by_tech(s, e) {
            jump = (jump / self.rules.balance.propulsion.jump_penalty).trunc();
        }
        let arts = self.active_artifacts(s, 34);
        if arts != 0 {
            let unit = self.speed_artifact_amount(
                self.art_amplified(s, 34),
                ("kArtGiperJump", 40.0),
                ("kArtGiperJumpEx", 20.0),
            );
            jump = jump.max(round_even((arts as f64).sqrt() * unit));
        }
        let mut r = (jump + f64::from(self.ship_bonus(s, "bonJump"))).max(0.0);
        if e.broken {
            r = round_even(r * self.rules.balance.movement.jump);
        }
        Some(r as i64)
    }

    /// Сколько можно пролететь на топливе: топливо в баке + собственный бонус
    /// корабля вида 1. Нет бака — `None`.
    pub fn fuel_reach(&self, s: &Ship) -> Option<i64> {
        let t = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == TANK && i.installed)?;
        let own = s
            .gear
            .bonuses
            .iter()
            .find(|b| b.0 == 1)
            .map_or(0, |b| i64::from(b.1));
        Some(i64::from(t.fuel) + own)
    }

    /// Хватит ли топлива на прыжок за `d`. Без
    /// бака — хватит (корабль без снаряжения, как у `jump_range`).
    pub fn fuel_enough(&self, s: &Ship, d: f64) -> bool {
        self.fuel_reach(s)
            .is_none_or(|f| d.round_ties_even() as i64 <= f)
    }

    /// Дальность прыжка корабля в единицах карты галактики.
    pub fn jump_range(&self, s: &Ship) -> f64 {
        match self.engine_of(s) {
            Some(_) => self.engine_jump_range(s).map_or(0.0, |r| r as f64),
            None => JUMP_RANGE,
        }
    }

    /// Достаёт ли двигатель корабля `s` до звезды на расстоянии `d`: сравнивается округлённое расстояние. Топливо — отдельно.
    pub fn jump_reaches(&self, s: &Ship, d: f64) -> bool {
        d.round_ties_even() <= self.jump_range(s)
    }

    pub fn ship_mass(&self, s: &Ship) -> f64 {
        let g = &s.gear;
        let carried: f64 = g
            .equipment
            .iter()
            .filter(|i| i.kind != HULL)
            .chain(g.artifacts.iter())
            .map(|i| f64::from(i.size))
            .sum();
        let hull_mass = g
            .equipment
            .iter()
            .find(|i| i.kind == HULL)
            .map_or(0.0, |hull| {
                let level = f64::from(hull.tech.clamp(1, 8));
                round_even(
                    f64::from(hull.size)
                        * (self.rules.balance.movement.hull_base
                            + self.rules.balance.movement.hull_growth * (level - 1.0) / 7.0),
                )
            });
        let mut mass = carried + f64::from(g.cargo) + hull_mass;
        // `kArtefactAntigrav` (`Artefacts.NumericValues`): действующий — надет и не сломан; множители перемножаются.
        let arts = self.active_artifacts(s, ART_ANTIGRAV);
        if arts > 0 {
            let factor = self.artifact_factor(
                s,
                ART_ANTIGRAV,
                ("kArtefactAntigrav", 0.75),
                ("kArtefactAntigravEx", -0.25),
            );
            for _ in 0..arts {
                mass *= factor;
            }
        }
        if s.race == 0 && g.full_effect(DISEASE_MASS_MALOC) {
            mass *= self.rules.balance.propulsion.disease;
        }
        // `Б` — бонусы корабля и отдельно обычный микромодуль корпуса.
        let hull_module = (g.equipment.iter().find(|i| i.kind == HULL))
            .and_then(|h| h.mm.as_ref())
            .map_or(0, |m| {
                self.micro.bonus(m, "bonMass", bonus_number("bonMass"))
            });
        mass *= 1.0 + f64::from(self.ship_bonus(s, "bonMass") + hull_module) / 100.0;
        round_even(mass)
    }

    /// Суточное восстановление двигателя с артефактом мощности.
    pub(crate) fn engine_artifact_bonus(&self, s: &Ship) -> i32 {
        let n = self.active_artifacts(s, 13);
        if n == 0 {
            return 0;
        }
        let one = self.art_value(
            Self::amplified_by(s, 13, ENGINE),
            ("kArtefactPower", 20.0),
            ("kArtefactPowerEx", 20.0),
        );
        (n as f64 * one).round_ties_even() as i32
    }

    /// Прибавка выхода надетым двигателям корабля `id` в общей части его суток.
    pub(crate) fn engine_recovers(&mut self, id: ShipId) {
        let Some(bonus) = self.ships.get(&id).map(|s| self.engine_artifact_bonus(s)) else {
            return;
        };
        let cfg = &self.rules.balance.propulsion;
        if let Some(s) = self.ships.get_mut(&id) {
            let worn = s.gear.equipment.iter_mut();
            for e in worn.filter(|i| i.kind == ENGINE && i.installed) {
                e.out = Self::recovered_engine_output(cfg, e.out, bonus);
            }
        }
    }

    pub(crate) fn recovered_engine_output(
        cfg: &crate::balance::Propulsion,
        out: u8,
        artifact_bonus: i32,
    ) -> u8 {
        i32::from(out)
            .saturating_add(cfg.recovery)
            .min(100)
            .saturating_add(artifact_bonus)
            .clamp(0, 100) as u8
    }

    fn speed_artifact_amount(&self, amplified: bool, base: (&str, f64), extra: (&str, f64)) -> f64 {
        self.artifact_number(base)
            + if amplified {
                self.artifact_number(extra)
            } else {
                0.0
            }
    }

    pub fn formula_speed(&self, s: &Ship) -> f64 {
        self.formula_speed_at(s, s.ai.speed_recalc)
    }

    /// Скорость по формуле; `recovered` — с выходом двигателя уже после суточной прибавки. У игрока прибавка уже
    /// в самом выходе: его сутки ([`World::player_day`]) идут до движения.
    fn formula_speed_at(&self, s: &Ship, recovered: bool) -> f64 {
        let recovered = recovered && s.player.is_none();
        let cfg = &self.rules.balance.propulsion;
        let g = &s.gear;
        let Some(engine) = self.engine_of(s) else {
            return 0.0;
        };
        let Some(tank) = g.equipment.iter().find(|i| i.kind == TANK && i.installed) else {
            return 0.0;
        };
        if self.is_player_ship(s)
            && (!self.usable_by_tech(s, engine) || !self.usable_by_tech(s, tank))
        {
            return 0.0;
        }
        let Some(hull) = g.equipment.iter().find(|i| i.kind == HULL) else {
            return 0.0;
        };
        let carried: f64 = g
            .equipment
            .iter()
            .filter(|i| i.kind != HULL)
            .chain(g.artifacts.iter())
            .map(|i| f64::from(i.size))
            .sum();
        if f64::from(hull.size) - carried - f64::from(g.cargo) < 0.0 {
            return 0.0;
        }

        let mass = self.ship_mass(s);

        let avg = self.rules.hull_average_size;
        let m = lerp_clamped(mass, avg, 1.0, cfg.heavy * avg, cfg.heavy_speed);

        // Штрафы.
        let mut pen = m.ln().powi(2);
        // Скорость, пересчитанная вызовом включения форсажа, считается после суточной прибавки выхода двигателя на
        // 10.
        let out = if recovered {
            Self::recovered_engine_output(
                &self.rules.balance.propulsion,
                engine.out,
                self.engine_artifact_bonus(s),
            )
        } else {
            engine.out
        };
        let power = lerp_clamped(f64::from(out), 0.0, cfg.power_floor, 100.0, 1.0);
        let speed_arts = self.active_artifacts(s, 12);
        let weapon_arts = self.active_artifacts(s, 33);
        let art_speed = if speed_arts == 0 {
            1.0
        } else {
            self.speed_artifact_amount(
                self.art_amplified(s, 12),
                ("kArtefactSpeed", 1.2),
                ("kArtefactSpeedEx", 0.2),
            )
        };
        let art_weapon = if weapon_arts == 0 {
            0.0
        } else {
            self.speed_artifact_amount(
                Self::amplified_by(s, 33, ENGINE),
                ("kArtWeaponToSpeed", 100.0),
                ("kArtWeaponToSpeedEx", 100.0),
            ) * weapon_arts as f64
        };
        // «Старый расчёт скорости»: множители перемножаются, без штрафов в логарифмах
        // и «пружин»; пол 167, бонус «скорость» — в конце.
        if self.rule_on(37) {
            let mut v = f64::from(engine.speed) * m * if out >= 100 { 1.0 } else { power };
            if s.afterburner && !engine.broken && crate::shopdata::forsage_slot(self, s) {
                v *= self.rules.forsage_coef;
            }
            if engine.broken {
                v *= cfg.classic_broken;
            }
            if crate::dom_program::program_on(s) == Some(8) {
                v *= cfg.classic_program;
            } else {
                if g.full_effect(STIMULANT_SPEED) {
                    v *= cfg.stim;
                }
                v = v * art_speed.powi(speed_arts as i32) + art_weapon;
            }
            let speed =
                round_even((v + f64::from(self.ship_bonus(s, "bonSpeed"))).max(cfg.classic_floor));
            // Низ у боссов — тот же.
            return if g.boss {
                speed.max(cfg.boss_floor)
            } else {
                speed
            };
        }
        pen += power.ln().powi(2);
        if engine.broken {
            pen += cfg.broken.ln().powi(2);
        }
        if !self.usable_by_tech(s, engine) {
            pen += cfg.ignorance.ln().powi(2);
        }
        // Программа «Гатрикс матрица» на доминаторе — слагаемое `(ln 0,5)²`.
        if crate::dom_program::program_on(s) == Some(8) {
            pen += cfg.program.ln().powi(2);
        }
        let mut general = (-pen.sqrt()).exp();
        if s.afterburner && !engine.broken {
            general *= self.rules.forsage_coef;
        }
        if g.full_effect(STIMULANT_SPEED) {
            general *= cfg.stim;
        }

        // Скорость двигателя.
        let base = f64::from(engine.speed);
        let mut v0 = cfg
            .floor
            .min(base)
            .max(base + art_weapon + f64::from(self.ship_bonus(s, "bonSpeed")));
        for _ in 0..speed_arts {
            v0 = round_even(v0 * art_speed);
        }
        let mut v = v0.max(0.0) * general;
        let floor = cfg.floor.min(base);
        if v < floor {
            v = floor + (v - floor) * cfg.below;
        }
        v = if v > cfg.third {
            cfg.third_base + cfg.third_slope * v
        } else if v > cfg.second {
            cfg.second_base + cfg.second_slope * v
        } else if v > cfg.first {
            cfg.first_base + cfg.first_slope * v
        } else {
            v
        };
        let mut speed = round_even(v);
        if g.boss && speed < cfg.boss_floor {
            speed = cfg.boss_floor;
        }
        speed
    }

    /// Скорость корабля на день: по формуле, а у корабля без снаряжения в слепке — значение слепка.
    pub fn day_speed(&self, s: &Ship) -> f64 {
        if s.gear.is_empty() {
            return s.speed;
        }
        // Общая часть суток корабля с артефактами пересчитывает скорость ещё раз, уже после прибавки.
        let arts = !s.gear.artifacts.is_empty() && !s.human && s.player.is_none();
        self.formula_speed_at(s, s.ai.speed_recalc || arts)
    }
}
