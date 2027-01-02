//! Астероиды и предметы в бою звезды: удар астероида о звезду, планету и корабль, выпадение и разлёт природных минералов, выстрел по астероиду и по предмету,
//! возрождение астероида, «игрок сбил астероид». Всё идёт внутри шагов боя: удары —
//! пункт 2 шага `k` при `k mod 4 = 0`, выстрелы — пункт 3, сдвиг по орбите — пункт 4.
//!
//! Тяги: доля урона удара — `U` генератора корабля, в который попал астероид; возрождение — 6–7 тяг `I` генератора
//! звезды; взрыв предмета — `I[1, 100]` генератора звезды на каждый предмет в радиусе. Разлёт минералов — без тяг, из
//! чисел (зерно звезды, номер астероида, номер суток, номер предмета).
//!
//! В сейве признак уничтожения есть у каждого предмета, а у цистерны записано топливо.
//! В старом слепке движка цистерна без полной записи участвует в цепи без прибавки за топливо.
//! Отметка «доминатор заметил стрелка» не ведётся. «Игрок сбил астероид» — пузырь `AsteroidKill` и счётчик
//! `ASTEROID`; деньги за астероид — `Sound.Sell` из расчёта суток
//! ([`World::day_sounds`], протокол 136).

use crate::asteroid::{CHECK_EVERY, Impact};
use crate::combat::{Fight, Gun, Hit};
use crate::combat_events::{aref, iref, mref, none, sref, star_ref};
use crate::look::SpaceItem;
use crate::model::*;
use crate::scripts::events::{Fire, ON_DEATH, ON_ITEM_HIT, ON_TAKING_DAMAGE, ON_WEAPON_SHOT};
use crate::speed::{HULL, WEAPON_FIRST, round_even};
use crate::targets::{TARGET_ITEM, TARGET_ROCK};
use mv_film::{EventKind, ShotEffect};

/// Коэффициент добычи `K` видов 50…67.
pub(crate) const MINING: [i32; 18] = [1, 5, 4, 6, 1, 6, 5, 2, 6, 6, 4, 2, 6, 6, 6, 5, 2, 6];

impl World {
    /// Коэффициент добычи `K` орудия или снаряда вида `kind` с именем `name`: у своего орудия модов — из
    /// описания, бывает дробным; не больше 0 — как 1.
    pub(crate) fn mining_factor(&self, kind: u8, name: &str) -> f64 {
        let k = match self.custom_named(kind, name) {
            Some(c) => c.drop,
            None => {
                let i = usize::from(kind.saturating_sub(WEAPON_FIRST)).min(17);
                self.rules.balance.factors.mining[i].into()
            }
        };
        if k > 0.0 { k } else { 1.0 }
    }
}

fn damage_range(w: &World, ship: &Ship) -> (f64, f64) {
    let shield = ship.gear.equipment.iter().any(|it| {
        it.kind == crate::ai::view::DEFENSE
            && it.installed
            && !it.broken
            && w.usable_by_tech(ship, it)
    });
    let (min, max) = if shield {
        (
            "Asteroid.kAsteroidMinDamagePercentDef",
            "Asteroid.kAsteroidMaxDamagePercentDef",
        )
    } else {
        (
            "Asteroid.kAsteroidMinDamagePercent",
            "Asteroid.kAsteroidMaxDamagePercent",
        )
    };
    let value = |key: &str, fallback: f64| {
        w.ai.texts
            .get(key)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|p| p.is_finite())
            .unwrap_or(fallback)
            * 0.01
    };
    (value(min, 10.0), value(max, 20.0))
}
/// Радиус взрыва предмета.
pub const BLAST_RADIUS: f64 = 250.0;

pub(crate) fn bomb_radius_squared(w: &World) -> f64 {
    w.artifact_number(("BombRadius", BLAST_RADIUS)).powi(2)
}

/// Разовая целая без сдвига: `Si[a, b](z) = a + z mod (b − a + 1)`.
fn si(a: i32, b: i32, z: u32) -> i32 {
    a + (z % (b - a + 1).max(1) as u32) as i32
}

/// `Su(z) = Si[1, 1000](z) / 1000` в `f32`.
fn su(z: u32) -> f32 {
    si(1, 1000, z) as f32 / 1000.0
}

/// Сдвиг зерна: `z · 7981 + 567` по модулю 2³².
fn next(z: u32) -> u32 {
    z.wrapping_mul(7981).wrapping_add(567)
}

/// «Пи» игры: `3,1415926` в `f32` — это `3,1415925`, не `f32::consts::PI`.
const GAME_PI: f32 = f32::from_bits(0x4049_0FDA);
/// `6,2831852` в `f32` — ровно `2 · GAME_PI`.
const GAME_TAU: f32 = f32::from_bits(0x40C9_0FDA);

fn rad(g: i32) -> f32 {
    let g = if g > 180 { g - 360 } else { g };
    g as f32 * (GAME_PI / 180.0)
}

/// Куски минералов: пока `Q > 0` — `q = Q` при `Q < 10` или трёх кусках, иначе
/// `Round((Su(z) · 0,2 + 0,55) · Q)`; зерно сдвигается после каждого куска, если `moves`.
fn chunks(cfg: &crate::balance::Fragments, total: i32, z: &mut u32, moves: bool) -> Vec<i32> {
    let mut left = total;
    let mut out = Vec::new();
    while left > 0 {
        let q = if left < cfg.whole || out.len() == cfg.pieces {
            left
        } else {
            round_even(f64::from(
                (su(*z) * cfg.spread as f32 + cfg.base as f32) * left as f32,
            )) as i32
        };
        if moves {
            *z = next(*z);
        }
        let q = q.clamp(1, left);
        out.push(q);
        left -= q;
    }
    out
}

/// Разлёт при выстреле: зерно `z`, точка астероида `at`; `fixed` — радиус 5 вместо случайного. Куски и
/// точки назначения по порядку кусков (считаются от последнего к первому).
pub fn scatter_shot(total: i32, z: u32, at: (f64, f64), fixed: bool) -> Vec<(i32, (f64, f64))> {
    scatter_shot_with(&Default::default(), total, z, at, fixed)
}
fn scatter_shot_with(
    cfg: &crate::balance::Fragments,
    total: i32,
    mut z: u32,
    at: (f64, f64),
    fixed: bool,
) -> Vec<(i32, (f64, f64))> {
    let mut alpha = rad(si(0, 360, z));
    z = next(z);
    let parts = chunks(cfg, total, &mut z, true);
    let n = parts.len();
    let delta = if n == 1 { GAME_PI } else { GAME_TAU / n as f32 };
    let mut pts = vec![at; n];
    for p in pts.iter_mut().rev() {
        let r = si(cfg.near, cfg.far, z);
        z = next(z);
        let j = su(z) * cfg.angle as f32 - cfg.shift as f32;
        z = next(z);
        let r = if fixed { cfg.fixed } else { f64::from(r) };
        let x = at.0 + f64::from(su(z) * (alpha + j)).sin() * r;
        z = next(z);
        let y = at.1 - f64::from(su(z) * (alpha + j)).cos() * r;
        z = next(z);
        alpha += delta;
        *p = (x, y);
    }
    parts.into_iter().zip(pts).collect()
}

/// Разлёт при ударе о корабль: `c = зерно звезды × N`, доля кусков одна — `Su(c · номер астероида)`; точка
/// куска — по зерну `w = c × номер предмета`, номера предметов идут с `first`.
pub fn scatter_ship(
    total: i32,
    c: u32,
    rock: u32,
    first: u32,
    at: (f64, f64),
    fixed: bool,
) -> Vec<(i32, (f64, f64))> {
    scatter_ship_with(&Default::default(), total, c, rock, first, at, fixed)
}
fn scatter_ship_with(
    cfg: &crate::balance::Fragments,
    total: i32,
    c: u32,
    rock: u32,
    first: u32,
    at: (f64, f64),
    fixed: bool,
) -> Vec<(i32, (f64, f64))> {
    let zc = c.wrapping_mul(rock);
    let mut z = zc;
    let parts = chunks(cfg, total, &mut z, false);
    let n = parts.len();
    let mut alpha = rad(si(0, 360, zc));
    let delta = if n == 1 { GAME_PI } else { GAME_TAU / n as f32 };
    let mut pts = vec![at; n];
    for (i, p) in pts.iter_mut().enumerate().rev() {
        let w = c.wrapping_mul(first.wrapping_add(i as u32));
        let r = if fixed {
            cfg.fixed
        } else {
            f64::from(si(cfg.near, cfg.far, w))
        };
        let j = su(w) * cfg.angle as f32 - cfg.shift as f32;
        let x = at.0 + f64::from(su(w) * (alpha + j) * 113.0).sin() * r;
        let y = at.1 - f64::from(su(w) * (alpha + j) * 517.0).cos() * r;
        alpha += delta;
        *p = (x, y);
    }
    parts.into_iter().zip(pts).collect()
}

/// Разлёт при ударе о планету: один кусок, зерно `w = зерно звезды × N × номер предмета`, направление — от
/// центра планеты `planet` к астероиду `at` ± 0,6.
pub fn scatter_planet(w: u32, at: (f64, f64), planet: (f64, f64), fixed: bool) -> (f64, f64) {
    scatter_planet_with(&Default::default(), w, at, planet, fixed)
}
fn scatter_planet_with(
    cfg: &crate::balance::Fragments,
    w: u32,
    at: (f64, f64),
    planet: (f64, f64),
    fixed: bool,
) -> (f64, f64) {
    let r = if fixed {
        cfg.fixed
    } else {
        f64::from(si(cfg.near, cfg.far, w))
    };
    let theta = f64::from(su(w) * cfg.arc as f32 - cfg.offset as f32)
        + (at.0 - planet.0).atan2(-(at.1 - planet.1));
    (at.0 + theta.sin() * r, at.1 - theta.cos() * r)
}

impl Fight<'_> {
    /// Радиус 5 вместо случайного: в звезде игрока на последних 20 шагах.
    fn fixed_radius(&self, k: usize) -> bool {
        self.steps == crate::sim::STEPS_PLAYER_STAR && k + 20 > self.steps
    }

    fn shot_fixed_radius(&self, k: usize) -> bool {
        self.between_player_days || self.fixed_radius(k + 1)
    }

    /// Предметов в звезде сейчас: в начале суток и выпавшие, без уничтоженных.
    pub(crate) fn item_count(&self) -> usize {
        self.items.len().saturating_sub(self.gone.len())
    }

    /// Пункт 2 шага `k`: астероиды по порядку списка — звезда, планета, корабль; не больше одного удара.
    pub(crate) fn rock_impacts(&mut self, k: usize, points: &mut crate::missiles::StepPositions) {
        if !k.is_multiple_of(CHECK_EVERY) {
            return;
        }
        if self.rocks.list.is_empty() {
            return;
        }
        // Между столкновениями все астероиды видят одни и те же корабли.
        // После удара события могут изменить и корабль, и его соседей.
        let mut dirty = true;
        for i in 0..self.rocks.list.len() {
            let id = self.rocks.list[i].id;
            match self.rocks.impact(i, k) {
                Some(Impact::Star) => {
                    self.rock_event(k, id, 0, 0, false);
                    self.rock_gone(i, k);
                    dirty = true;
                }
                Some(Impact::Planet(_, p)) => {
                    if self.item_count() < self.w.rules.balance.fragments.items {
                        self.planet_drop(i, p, k);
                    }
                    self.rock_event(k, id, 0, 0, false);
                    self.rock_gone(i, k);
                    dirty = true;
                }
                None => {
                    if dirty {
                        points.clear();
                        points.extend(
                            self.order
                                .iter()
                                .filter_map(|&s| self.at(s, k).map(|q| (s, q))),
                        );
                        dirty = false;
                    }
                    if let Some(t) = self.rock_ship(i, points) {
                        dirty = true;
                        self.rock_hits_ship(i, t, k);
                    }
                }
            }
        }
    }

    /// Событие плёнки «удар астероида».
    fn rock_event(&mut self, k: usize, asteroid: u32, target: ShipId, damage: i32, killed: bool) {
        self.out.events.push((
            k,
            EventKind::AsteroidHit {
                asteroid,
                target,
                damage,
                killed,
            },
        ));
    }

    /// Первый по списку живой корабль в космосе (и станции, доминаторы, боссы), центр которого ближе 50.
    fn rock_ship(&self, i: usize, points: &[(ShipId, (f64, f64))]) -> Option<ShipId> {
        let p = self.rocks.pos(i);
        points.iter().find_map(|&(id, q)| {
            ((q.0 - p.0).powi(2) + (q.1 - p.1).powi(2) <= self.w.rules.balance.fragments.contact
                && (!self.w.script_bound(&self.work[&id]) || self.w.script_text_set(id)))
            .then_some(id)
        })
    }

    /// Удар о корабль `t`: `урон = Round(линейно(U; 0 → вес · мин, 1 → вес · макс) · max(0, 1 − Б/100))`,
    /// `U` — генератора корабля, `Б` — бонус 40; событие 6 кораблю. Прочность ≤ 0 — событие 61 и гибель без выпадения и наград, у трёх боссов остаётся 1.
    /// Затем минералы `⌊минералы/4⌋`, снятие ссылок и возрождение.
    fn rock_hits_ship(&mut self, i: usize, t: ShipId, k: usize) {
        let boss = self.w.ai.bosses.contains(&t);
        let god = self.w.god(t);
        let resist = self
            .work
            .get(&t)
            .map_or(0, |s| self.w.ship_bonus(s, "bonResistAsteroid"));
        let keep = (1.0 - f64::from(resist) / 100.0).max(0.0);
        let rid = self.rocks.list[i].id;
        let (mut damage, mut killed) = (0, false);
        let base = self.work.get_mut(&t).and_then(|s| {
            let (min, max) = damage_range(self.w, s);
            let mut rng = crate::ai::rng::ShipRng(s.ai.rng);
            let u = rng.unit();
            s.ai.rng = rng.0;
            let h = s.gear.equipment.iter().find(|x| x.kind == HULL)?;
            let w = f64::from(h.size);
            Some(round_even((w * min + u * (w * max - w * min)) * keep) as i32)
        });
        if let Some(base) = base {
            // Режим бессмертия — урон 0.
            let base = if god { 0 } else { base };
            let dmg = self.event(t, Fire::new(ON_TAKING_DAMAGE, aref(rid), none(), base));
            let dmg = if god { dmg.min(0) } else { dmg };
            let hp = self.hp(t);
            let fatal = dmg >= hp && !boss;
            if fatal {
                self.event(t, Fire::new(ON_DEATH, none(), aref(rid), 0));
            }
            if let Some(s) = self.work.get_mut(&t)
                && let Some(h) = s.gear.equipment.iter_mut().find(|x| x.kind == HULL)
            {
                if fatal {
                    damage = hp;
                    h.hp = 0;
                    killed = true;
                    s.ai.death_cause = crate::aidata::DEATH_ASTEROID;
                } else {
                    let after = if dmg < 0 {
                        h.hp - dmg
                    } else {
                        (h.hp - dmg).max(1)
                    };
                    damage = h.hp - after;
                    h.hp = after;
                }
            }
        }
        let rock = &self.rocks.list[i];
        let (id, minerals, at) = (rock.id, rock.minerals, rock.pos());
        let c = self.seed.wrapping_mul(self.w.day);
        let parts = scatter_ship_with(
            &self.w.rules.balance.fragments,
            minerals / self.w.rules.balance.fragments.ship_div,
            c,
            id,
            self.out.next_item,
            at,
            self.fixed_radius(k),
        );
        self.drop_minerals(&parts, at, k);
        self.rock_event(k, id, t, damage, killed);
        if killed {
            self.perish(t, k);
        }
        self.rock_gone(i, k);
    }

    /// Минерал `⌊минералы / 5⌋` при ударе о планету.
    fn planet_drop(&mut self, i: usize, planet: (f64, f64), k: usize) {
        let rock = &self.rocks.list[i];
        let (q, at) = (
            rock.minerals / self.w.rules.balance.fragments.planet_div,
            rock.pos(),
        );
        if q <= 0 {
            return;
        }
        let w = self
            .seed
            .wrapping_mul(self.w.day)
            .wrapping_mul(self.out.next_item);
        let to = scatter_planet_with(
            &self.w.rules.balance.fragments,
            w,
            at,
            planet,
            self.fixed_radius(k),
        );
        self.drop_minerals(&[(q, to)], at, k);
    }

    /// Природные минералы (вид 4, цена `сред[4] · q`, признак «природный») летят из точки `at` в точки разлёта.
    fn drop_minerals(&mut self, parts: &[(i32, (f64, f64))], at: (f64, f64), k: usize) {
        let unit = i64::from(self.w.price_bounds()[4].mid);
        for &(q, to) in parts {
            let mut it = self.new_item(4, q, 0, q);
            it.flag = true;
            self.fly(it, (unit * i64::from(q)) as i32, at, to, k);
        }
    }

    /// Ссылки на астероид снимаются (цели орудий кораблей звезды, а с ними и неисполненные события), астероид
    /// возрождается; в плёнку — «астероид уничтожен» в прежней точке.
    fn rock_gone(&mut self, i: usize, k: usize) {
        let id = self.rocks.list[i].id;
        for s in self.work.values_mut() {
            for it in &mut s.gear.equipment {
                if it.target == (TARGET_ROCK, id) {
                    it.target = (0, 0);
                }
            }
        }
        self.unplan((TARGET_ROCK, id));
        let at = self.rocks.respawn(i, k);
        self.out.events.push((
            k,
            EventKind::AsteroidBroken {
                asteroid: id,
                at: (at.0 as f32, at.1 as f32),
            },
        ));
    }

    /// Гибель без выпадения и наград: корпус уже 0; ссылки звезды снимаются сразу, погибший уходит из мира в конце суток звезды.
    pub(crate) fn perish(&mut self, t: ShipId, k: usize) {
        if self.dead.contains_key(&t) {
            return;
        }
        self.bury(t, k);
        self.companion_lost(t);
        self.clear_refs(t);
    }

    pub(crate) fn fire_rock(&mut self, from: ShipId, gun: &Gun, id: u32, k: usize) {
        let (Some(i), Some(a)) = (self.rocks.index(id), self.firing_position(from, k)) else {
            return;
        };
        let p = self.rocks.pos(i);
        if self.script_gun.is_none()
            && (a.0 - p.0).powi(2) + (a.1 - p.1).powi(2)
                >= self.w.rules.balance.combat.range_squared * gun.range * gun.range
        {
            return;
        }
        // Событие 1 стрелку, итог отбрасывается.
        self.event(from, Fire::new(ON_WEAPON_SHOT, aref(id), iref(gun.item), 0));
        let Some(i) = self.rocks.index(id) else {
            return;
        };
        self.shot_camera(k, from, Some(gun.shot), a, p);
        self.shot_at(from, gun, id, mv_film::TO_ASTEROID, k);
        self.strike_rock(from, gun.mining, i, k);
    }

    pub(crate) fn strike_rock(&mut self, from: ShipId, mining: f64, i: usize, k: usize) {
        let (id, p) = (self.rocks.list[i].id, self.rocks.pos(i));
        let total = (f64::from(self.rocks.list[i].minerals) / mining).floor() as i32;
        let z = id.wrapping_mul(self.seed);
        let parts = scatter_shot_with(
            &self.w.rules.balance.fragments,
            total,
            z,
            p,
            self.shot_fixed_radius(k),
        );
        // Текущая средняя цена минералов галактики.
        let unit = i64::from(self.w.price_bounds()[4].mid);
        let price: i64 = parts.iter().map(|x| unit * i64::from(x.0)).sum();
        self.drop_minerals(&parts, p, k);
        if self
            .w
            .ships
            .get(&from)
            .is_some_and(|s| self.w.is_player_ship(s))
        {
            self.player_rock(from, p, price, id, k);
        }
        self.rock_gone(i, k);
    }

    /// Попадание по астероиду или предмету — в плёнку: от стрелка к цели, урона нет, цель уничтожена.
    pub(crate) fn shot_at(&mut self, from: ShipId, gun: &Gun, to: u32, to_kind: u8, k: usize) {
        self.out.shots.push(Hit {
            step: k,
            from,
            to,
            to_kind,
            effect: gun.looks[0],
            palette: gun.palette,
            damage: 0,
            // Сбитая ракета и астероид взрываются отдельным событием.
            killed: false,
            sound: true,
        });
    }

    /// Игрок сбил астероид: звезда коалиции, не своей фракции и не в бою; ближайшая планета — коалиции, не
    /// главная пиратская. `Si[1, 100]((зерно галактики + зерно планеты) × номер астероида)` ≤ 70 — деньги игрока
    /// += цена минералов, отношение планеты +5; иначе отношение −10.
    fn player_rock(&mut self, shooter: ShipId, at: (f64, f64), price: i64, rock: u32, k: usize) {
        // Счётчик достижения «астероиды» — всегда, даже если дальше ничего нет.
        self.out
            .ach_stats
            .push((shooter, crate::achievements::Stat::Asteroids, 1));
        let Some(st) = self.w.stars.get(&self.star) else {
            return;
        };
        if st.ai.control[0] != crate::ai::view::SIDE_COALITION || st.ai.faction || st.ai.battle {
            return;
        }
        let t = k as f64 / self.steps as f64;
        let near = self.rocks.env.planets.iter().min_by(|a, b| {
            let d = |c: &crate::asteroid::PlanetCircle| {
                let q = c.at(t);
                (q.0 - at.0).powi(2) + (q.1 - at.1).powi(2)
            };
            d(a).total_cmp(&d(b))
        });
        let Some(p) = near.and_then(|c| self.w.planets.get(&c.id)) else {
            return;
        };
        if !crate::ai::view::coalition(p.owner) || p.ai.main_pirate {
            return;
        }
        let z = (self.w.ai.seed as u32)
            .wrapping_add(p.seed as u32)
            .wrapping_mul(rock);
        let lucky = si(1, 100, z) <= self.w.rules.balance.fragments.lucky;
        if lucky {
            self.out.money.push((shooter, price));
        }
        // Пузырь: удача — `Kill.<Si[1, 3](зерно галактики + зерно планеты + N)>`, иначе — `Kill.<раса
        // владельца>`.
        let key = if lucky {
            let z = (self.w.ai.seed as u32)
                .wrapping_add(p.seed as u32)
                .wrapping_add(self.w.day);
            format!("GalaxyNews.Star.Asteroid.Kill.{}", si(1, 3, z))
        } else {
            let race = ["Maloc", "Peleng", "People", "Fei", "Gaal"][p.owner.clamp(0, 4) as usize];
            format!("GalaxyNews.Star.Asteroid.Kill.{race}")
        };
        self.out
            .rock_news
            .push((shooter, key, p.name.clone(), lucky.then_some(price)));
        // Отношение — обычным правилом с обаянием: `+5` растёт на `Round(обаяние · 5 · 0,2)`.
        let charm = self
            .w
            .ships
            .get(&shooter)
            .map_or(0, |s| crate::ai::buy::skill_of(self.w, s, 4));
        let plus = self.w.rules.balance.fragments.gain
            + if charm > 0 {
                round_even(
                    f64::from(charm)
                        * f64::from(self.w.rules.balance.fragments.gain)
                        * self.w.rules.balance.fragments.charm,
                ) as i32
            } else {
                0
            };
        if let Some(i) = self.w.ai.ranger_ids.iter().position(|r| *r == shooter) {
            self.out.planet_rel.push((
                p.id,
                i,
                if lucky {
                    plus
                } else {
                    -self.w.rules.balance.fragments.loss
                },
            ));
        }
    }

    pub(crate) fn fire_item(&mut self, from: ShipId, gun: &Gun, id: u32, k: usize) {
        let Some(it) = self
            .space
            .iter()
            .find(|x| x.id == id && !self.gone.contains(&id))
            .cloned()
        else {
            return;
        };
        let Some(a) = self.firing_position(from, k) else {
            return;
        };
        let p = (it.x, it.y);
        if self.script_gun.is_none()
            && (a.0 - p.0).powi(2) + (a.1 - p.1).powi(2)
                >= self.w.rules.balance.combat.range_squared * gun.range * gun.range
        {
            return;
        }
        let no_gun = self.script_gun.is_some() && gun.item == 0;
        let weapon = if no_gun {
            crate::combat_events::none()
        } else {
            iref(gun.item)
        };
        // События 1 стрелку и 22 у предмета одной цепочкой с 0, между ними признак уничтожения 0
        // становится 1. Код события 22 сменил цель орудия, целившегося в этот предмет, — выстрела нет и в плёнке, а сам
        // предмет с признаком уйдёт в уборке ([`Self::clear_marked_items`]); итог > 0 — взрыв, итог — слагаемое `д` урона
        // взрыва.
        let aimed = |f: &Self| {
            f.work.get(&from).is_some_and(|s| {
                s.gear
                    .equipment
                    .iter()
                    .any(|g| g.id == gun.item && g.target == (TARGET_ITEM, id))
            })
        };
        let d = self.event(from, Fire::new(ON_WEAPON_SHOT, iref(id), weapon.clone(), 0));
        self.mark_struck(id);
        let was = aimed(self);
        let d = self.item_event(
            (it.kind, &it.config_name, id),
            from,
            Fire::new(ON_ITEM_HIT, weapon, star_ref(self.star), d),
            false,
        );
        if was && !aimed(self) {
            return;
        }
        if !no_gun {
            self.shot_camera(k, from, Some(gun.shot), a, p);
        }
        let shot = self.out.shots.len();
        self.shot_at(from, gun, id, mv_film::TO_ITEM, k);
        if no_gun {
            let h = &mut self.out.shots[shot];
            h.from = 0;
            h.effect = ShotEffect::NoGraph;
            h.sound = false;
        }
        let source = Some(self.out.shots[shot].effect);
        let blow = Blow {
            d,
            boom: d > 0,
            ..Blow::default()
        };
        // Каким способом предмет гибнет на экране: признак сброшен кодом в 0 —
        // просто снят, даже взрывной; взрывается — бомба; иначе — разрушенный астероид.
        let method = match self.destroy_mark(id) {
            Some(0) => 6,
            _ if self.item_explodes(&it) || blow.boom => 1,
            _ => 3,
        };
        self.strike_item(from, gun.mining, &it, k, blow);
        self.out.shots[shot].killed = self.gone.contains(&id);
        if self.out.shots[shot].killed {
            self.item_impact(k, &it, source, method);
        }
    }

    /// Признак уничтожения предмета звезды; полной записи нет — `None`.
    fn destroy_mark(&self, id: u32) -> Option<i32> {
        self.w.ai.space_gear.get(&id).map(|g| g.destroy)
    }

    /// Полная запись предмета звезды `id`: у минералов без неё она заводится здесь.
    fn item_record(&mut self, id: u32) -> Option<&mut GearItem> {
        if !self.w.ai.space_gear.contains_key(&id)
            && let Some(g) = self.w.space_item_gear(self.star, id)
        {
            self.w.ai.space_gear.insert(id, g);
        }
        self.w.ai.space_gear.get_mut(&id)
    }

    /// Предмет под ударом: признак уничтожения 0 становится 1 до события 22 — код видит его и может
    /// записать своё значение.
    pub(crate) fn mark_struck(&mut self, id: u32) {
        // Цистерна старого слепка без записи считается полной ([`Self::explosive`]) — запись с пустым баком ей не заводим.
        let bare = !self.w.ai.space_gear.contains_key(&id);
        if bare && self.space.iter().any(|i| i.id == id && i.kind == 72) {
            return;
        }
        if let Some(g) = self.item_record(id)
            && g.destroy == 0
        {
            g.destroy = 1;
        }
    }

    pub(crate) fn item_impact(
        &mut self,
        k: usize,
        it: &SpaceItem,
        source: Option<ShotEffect>,
        method: u8,
    ) {
        self.out.events.push((
            k,
            EventKind::ItemImpact {
                item: it.id,
                at: (it.x as f32, it.y as f32),
                source,
                method,
            },
        ));
    }

    /// Предмет `it` сбит орудием или снарядом корабля `from` (0 — нет) с добычей `mining`: взрыв бомбы и цистерны (и предмета,
    /// которому событие велело взорваться, `blow`), минералы игроку и из «примера астероида», предмет уходит.
    pub(crate) fn strike_item(
        &mut self,
        from: ShipId,
        mining: f64,
        it: &SpaceItem,
        k: usize,
        blow: Blow,
    ) {
        let (id, p) = (it.id, (it.x, it.y));
        // Признак ≥ 2 взрывает от выстрела, но не от снаряда.
        let bursts = if blow.missile == 0 {
            self.item_explodes(it)
        } else {
            self.explosive(it)
        };
        if bursts || blow.boom {
            self.blast(id, from, k, blow);
            return;
        }
        let player = self.w.ships.get(&from).filter(|s| self.w.is_player_ship(s));
        let drop = if let Some(s) = player.filter(|_| {
            it.kind == 4 && it.flag && it.count >= self.w.rules.balance.fragments.minimum
        }) {
            let q = (f64::from(it.count) * self.w.rules.balance.fragments.yield_rate / mining)
                .floor() as i32;
            // Разлёт от выстрела — по зерну корабля, от снаряда — по зерну звезды.
            let seed = if blow.missile == 0 { s.seed } else { self.seed };
            Some((q, id.wrapping_mul(seed)))
        } else if it.config_name.contains("ExampleAsteroid") {
            let z = id.wrapping_mul(self.seed);
            Some((
                si(
                    self.w.rules.balance.fragments.drop_min,
                    self.w.rules.balance.fragments.drop_max,
                    z,
                ),
                z,
            ))
        } else {
            None
        };
        if !self.use_durability(id) {
            self.item_gone(id);
        }
        if let Some((q, z)) = drop.filter(|d| d.0 > 0) {
            let parts = scatter_shot_with(
                &self.w.rules.balance.fragments,
                q,
                z,
                p,
                self.shot_fixed_radius(k),
            );
            self.drop_minerals(&parts, p, k);
        }
    }

    /// Взрыв предмета: урон кораблям в радиусе 250 («Урон взрыва предмета»: стрелок `shooter`, у цепочки —
    /// нет); каждый другой предмет в радиусе 250, прошедший отбор `20 − 20 · расстояние² / 250² ≥ I[1, 100]` (генератор
    /// звезды), отмечается: «прочный» тратит одно попадание, остальные уходят на следующем шаге ([`Self::mark_items`]).
    fn blast(&mut self, id: u32, shooter: ShipId, k: usize, blow: Blow) {
        let radius2 = bomb_radius_squared(self.w);
        if !self.use_durability(id) {
            self.item_gone(id);
        }
        let Some(x) = self.space.iter().find(|x| x.id == id).cloned() else {
            return;
        };
        let c = (x.x, x.y);
        self.blast_ships(&x, shooter, k, blow, None);
        let near: Vec<(u32, f64)> = self
            .space
            .iter()
            .filter(|x| x.id != id && !self.gone.contains(&x.id))
            .map(|x| (x.id, (x.x - c.0).powi(2) + (x.y - c.1).powi(2)))
            .filter(|&(_, d2)| d2 <= radius2)
            .collect();
        for (id, d2) in near {
            let chance = if radius2 > 0.0 {
                self.w.rules.balance.fragments.blast
                    - self.w.rules.balance.fragments.blast * d2 / radius2
            } else {
                self.w.rules.balance.fragments.blast
            };
            if chance >= f64::from(self.rocks.rng.int(1, 100)) && !self.use_durability(id) {
                self.marked.push(id);
            }
        }
    }

    pub(crate) fn mark_items(&mut self) {
        for id in std::mem::take(&mut self.marked) {
            if self.gone.contains(&id) {
                continue;
            }
            if let Some(g) = self.item_record(id) {
                g.destroy = g.destroy.max(1);
            }
        }
    }

    /// Урон взрыва предмета `it` кораблям звезды: на `d² ≤ 250²` — `д` (итог события
    /// выстрела, `blow`) плюс у бомбы (вид 24) `Round(remap(d²; 0 → 800, 250² → 400))`; защита, броня и хрупкость не
    /// действуют. Урон ≠ 0 — событие 6 кораблю, итог ≤ 0 — урона нет. У бомбы со стрелком корабль
    /// реагирует на нападение; босс-доминатор не гибнет, если это Келлер или игрока нет в его звезде (корпус 1).
    /// Гибель — событие 61, награды стрелку (`kill_credit`), без стрелка — без наград;
    /// выпадения нет; причина гибели игрока — «взрыв».
    pub(crate) fn blast_ships(
        &mut self,
        it: &SpaceItem,
        shooter: ShipId,
        k: usize,
        blow: Blow,
        only: Option<ShipId>,
    ) -> i32 {
        let mut taken = 0;
        let gear = self.w.ai.space_gear.get(&it.id);
        let fuel = if it.kind == 72 {
            gear.map_or(0, |g| i32::try_from(g.fuel).unwrap_or(i32::MAX))
        } else {
            0
        };
        let charge = match gear.map_or(0, |g| g.destroy) {
            2 => crate::econ::rd(self.w.artifact_number(("BombPower", 600.0))),
            n if n > 2 => n,
            _ => 0,
        };
        let base = blow.d.saturating_add(fuel).saturating_add(charge);
        let r2 = bomb_radius_squared(self.w);
        let power_max = self.w.artifact_number(("BombPowerMax", 800.0));
        let power_min = self.w.artifact_number(("BombPowerMin", 400.0));
        // Расстрел предмета орудием ставит число, только если урон есть; ракета и цепочка — и ноль.
        let always = blow.missile != 0 || shooter == 0;
        let hits: Vec<(ShipId, i32)> = self
            .order
            .clone()
            .into_iter()
            .filter(|&t| only.is_none_or(|id| t == id))
            .filter_map(|t| {
                // Урон скрипта одному кораблю прочность цели не проверяет.
                let p = match only {
                    Some(_) => self.place(t, k, false)?,
                    None => self.at(t, k)?,
                };
                let d2 = (p.0 - it.x).powi(2) + (p.1 - it.y).powi(2);
                if d2 > r2 {
                    return None;
                }
                let dmg = base.saturating_add(match it.kind {
                    24 => crate::econ::rd(crate::econ::remap(d2, 0.0, r2, power_max, power_min)),
                    _ => 0,
                });
                (dmg != 0 || always).then_some((t, dmg))
            })
            .collect();
        let player = self.w.ships.values().any(|s| self.w.is_player_ship(s));
        for (t, dmg) in hits {
            // Обычный взрыв обходит бессмертного игрока до события 6.
            if only.is_none() && self.w.god(t) {
                continue;
            }
            // Погибшего пропускает только обход соседей.
            if self.dead.contains_key(&t) && only.is_none() || self.falling.contains(&t) {
                continue;
            }
            let o2 = if blow.missile != 0 {
                mref(blow.missile)
            } else {
                sref(shooter)
            };
            let dmg = if dmg == 0 {
                0
            } else {
                self.event(t, Fire::new(ON_TAKING_DAMAGE, iref(it.id), o2, dmg))
            };
            if dmg <= 0 {
                if always {
                    self.blast_mark(t, 0, false, k);
                }
                continue;
            }
            if it.kind == 24
                && shooter != 0
                && shooter != t
                && let (Some(a), Some(b)) = (self.now(shooter).cloned(), self.now(t).cloned())
            {
                self.react(&a, &b);
            }
            // Признаки боя для скриптов: у взрыва — только сам игрок, без напарника и дрона.
            if blow.marks()
                && shooter != 0
                && let (Some(a), Some(b)) = (self.now(shooter).cloned(), self.now(t).cloned())
            {
                self.script_marks(&a, &b, false);
            }
            let boss = self.w.ai.bosses.contains(&t)
                && (crate::ai::keller::keller_id(self.w) == Some(t) || !self.player_out());
            let god = self.w.god(t);
            let reveal = self.work.get(&t).and_then(|target| {
                let pilot = self.now(shooter)?;
                let series = crate::combat::series_of(target)?;
                (series < 3
                    && pilot.star == target.star
                    && self.w.is_player_ship(pilot)
                    && !self.w.own_script_faction(t))
                .then_some((shooter, series))
            });
            if it.kind != 24 && shooter != t {
                self.blast_anger(shooter, t, dmg);
            }
            let Some(b) = self.work.get_mut(&t) else {
                continue;
            };
            let Some(h) = b.gear.equipment.iter_mut().find(|i| i.kind == HULL) else {
                continue;
            };
            // Разбитый босс вместо новой гибели получает прочность 1.
            let up = boss && !god && h.hp < 1;
            if up {
                h.hp = 1;
            }
            let dmg = match (god, boss) {
                (true, _) => 0,
                (_, true) => dmg.min(h.hp - 1),
                _ => dmg,
            };
            if up {
                self.rise(t);
            }
            if dmg <= 0 {
                if always {
                    self.blast_mark(t, 0, false, k);
                }
                self.out.reveals.extend(reveal);
                continue;
            }
            taken = dmg;
            let Some(h) = (self.work.get_mut(&t))
                .and_then(|b| b.gear.equipment.iter_mut().find(|i| i.kind == HULL))
            else {
                continue;
            };
            if h.hp - dmg > 0 {
                h.hp -= dmg;
                self.out.struck.push((t, h.hp));
                self.blast_mark(t, dmg, false, k);
                self.out.reveals.extend(reveal);
                continue;
            }
            if player {
                self.event(t, Fire::new(ON_DEATH, sref(shooter), iref(it.id), 0));
            }
            let Some(b) = self.work.get_mut(&t) else {
                continue;
            };
            if let Some(h) = b.gear.equipment.iter_mut().find(|i| i.kind == HULL) {
                h.hp = 0;
            }
            // Самая ранняя за день.
            if b.ai.death_cause == 0 {
                b.ai.death_cause = crate::aidata::DEATH_EXPLOSION;
            }
            self.out.struck.push((t, 0));
            self.blast_mark(t, dmg, true, k);
            // Выпадения у убитых взрывом нет: награды и отношения стрелку, снятие ссылок, сообщение о гибели
            // спутника (без стрелка — в `perish`).
            if shooter != 0 && shooter != t {
                self.bury(t, k);
                // Убит бомбой игрока — счётчик суток для `BOMBER`.
                if it.kind == 24 && self.now(shooter).is_some_and(crate::death::human) {
                    *self.out.bomb_kills.entry(shooter).or_default() += 1;
                }
                self.kill_credit(shooter, t, true);
                self.companion_lost(t);
                self.clear_refs(t);
            } else {
                self.perish(t, k);
            }
            self.out.reveals.extend(reveal);
        }
        taken
    }

    /// Отношение корабля `t` к рейнджеру `by`, взорвавшему предмет (не бомбу) рядом с ним, — правилом корабля: от −1 до −80 по доле урона в прочности до взрыва; у военного — запись родной планеты; ниже
    /// 10 и врага в этой звезде нет — враг := `by`. Доминаторы и дроны — ничего; взорвал не рейнджер — тоже.
    fn blast_anger(&mut self, by: ShipId, t: ShipId, dmg: i32) {
        let Some(index) = self.w.ai.ranger_ids.iter().position(|id| *id == by) else {
            return;
        };
        let Some(b) = self.work.get(&t) else {
            return;
        };
        if b.owner == crate::ai::view::OWNER_DOMINATORS || b.ai.drone.is_some() {
            return;
        }
        let delta = crate::econ::rd(crate::econ::remap(
            f64::from(dmg),
            1.0,
            f64::from(
                (b.gear.equipment.iter())
                    .find(|i| i.kind == HULL)
                    .map_or(0, |h| h.hp),
            ),
            -1.0,
            -self.w.rules.balance.fragments.anger,
        ));
        if b.look.label == crate::ai::view::LABEL_RANGER && b.ai.partner == by {
            // Проверка ухода до назначения врага, с точками кораблей на шаге взрыва.
            self.with_world_updates(Some(t), |w| w.bump_relation(t, by, delta));
            return;
        }
        let (star, enemy) = (b.star, b.ai.enemy);
        let after = if b.look.label == crate::ai::view::LABEL_MILITARY {
            let home = b.ai.home;
            let Some(rel) = (self.w.planets.get(&home)).and_then(|p| p.ai.relations.get(index))
            else {
                return;
            };
            // За эти сутки планета могла уже испортить отношение другими записями боя.
            let before = self
                .out
                .planet_rel
                .iter()
                .filter(|(p, i, _)| (*p, *i) == (home, index))
                .fold(i32::from(*rel), |value, x| (value + x.2).clamp(0, 100));
            let after = (before + delta).clamp(0, 100);
            self.out.planet_rel.push((home, index, delta));
            after
        } else {
            let Some(rel) = (self.work.get_mut(&t)).and_then(|b| b.ai.relations.get_mut(index))
            else {
                return;
            };
            *rel = (i32::from(*rel) + delta).clamp(0, 100) as u8;
            i32::from(*rel)
        };
        let here = enemy != 0 && self.w.ships.get(&enemy).is_some_and(|e| e.star == star);
        if after < 10
            && !here
            && let Some(b) = self.work.get_mut(&t)
        {
            b.ai.enemy = by;
        }
    }

    /// Сам выстрел и соседний взрыв расходуют одно попадание прочного предмета.
    pub(crate) fn use_durability(&mut self, id: u32) -> bool {
        if let Some(item) = self.w.ai.space_gear.get_mut(&id)
            && item.destroy < 0
        {
            item.destroy += 1;
            return true;
        }
        false
    }

    pub(crate) fn clear_marked_items(&mut self, k: usize) {
        let marked: Vec<u32> = (self.space.iter())
            .map(|it| it.id)
            .filter(|id| self.w.ai.space_gear.get(id).is_some_and(|g| g.destroy > 0))
            .collect();
        for id in marked {
            if self.gone.contains(&id) {
                continue;
            }
            let Some(it) = self.space.iter().find(|x| x.id == id).cloned() else {
                continue;
            };
            let method = match self.destroy_mark(id) {
                Some(n) if n > 1 => 1,
                _ => 3,
            };
            if self.item_explodes(&it) {
                self.blast(id, 0, k, Blow::default());
            } else {
                self.item_gone(id);
            }
            self.item_impact(k, &it, Some(ShotEffect::NoGraph), method);
        }
    }

    /// Взрывной сам по себе: бомба и цистерна с топливом.
    fn explosive(&self, it: &SpaceItem) -> bool {
        let gear = self.w.ai.space_gear.get(&it.id);
        // Старый слепок без полной записи цистерны не сообщает запас топлива.
        it.kind == 24 || (it.kind == 72 && gear.is_none_or(|g| g.fuel > 0))
    }

    fn item_explodes(&self, it: &SpaceItem) -> bool {
        self.explosive(it) || self.destroy_mark(it.id).is_some_and(|n| n >= 2)
    }

    /// Полёт выброшенного до шагов суток: решения кораблей, разговоры, скрипты. Между шагами скрипт может
    /// остановить предмет.
    pub(crate) fn script_items_step(&mut self, k: usize) {
        if self.w.ai.script_landing.is_empty() {
            return;
        }
        let Some(pending) = self.w.ai.script_landing.get(&self.star) else {
            return;
        };
        let Some(st) = self.w.stars.get_mut(&self.star) else {
            return;
        };
        let (mut burnt, mut fresh) = (Vec::new(), Vec::new());
        for origin in pending {
            let id = origin.id;
            if self.gone.contains(&id) {
                continue;
            }
            let Some(target) = st.ai.flying.iter().find(|f| f.id == id) else {
                continue;
            };
            let to = (target.x, target.y);
            let at = if let Some(it) = st.items.iter_mut().find(|i| i.id == id) {
                let left = (self.steps - k) as f64;
                (it.x, it.y) = if left > 1.0 {
                    (it.x + (to.0 - it.x) / left, it.y + (to.1 - it.y) / left)
                } else {
                    to
                };
                if let Some(ai) = st.ai.items.iter_mut().find(|i| i.id == id) {
                    (ai.x, ai.y) = (it.x, it.y);
                }
                if let Some(space) = self.space.iter_mut().find(|i| i.id == id) {
                    (space.x, space.y) = (it.x, it.y);
                }
                (it.x, it.y)
            } else {
                let mut ai = target.clone();
                (ai.x, ai.y) = (origin.x, origin.y);
                st.ai.items.push(ai);
                st.items.push(origin.clone());
                self.space.push(origin.clone());
                fresh.push(origin.clone());
                // Теперь он в списке предметов звезды: в счёте предметов и в проверке близости точек.
                self.items.push(to);
                self.out.script_drops.push((
                    k,
                    EventKind::ItemDropped {
                        item: id,
                        kind: origin.kind,
                        from: (origin.x as f32, origin.y as f32),
                        to: (to.0 as f32, to.1 as f32),
                    },
                ));
                (origin.x, origin.y)
            };
            // Летящий лежит в списке звезды: крюк тянет и его.
            self.hooks.put_item(id, k, at);
            if at.0 * at.0 + at.1 * at.1 < self.radius * self.radius {
                burnt.push(origin.clone());
            }
        }
        // Вид и запись — пока они есть: пропавший за эти же сутки виден в плёнке ([`World::film_items`]).
        for it in fresh {
            if let Some(gear) = self.w.space_item_gear(self.star, it.id) {
                self.out.thrown.push((it, gear));
            }
        }
        for it in burnt {
            self.flash_out(k, &it);
        }
    }

    pub(crate) fn burn_items(&mut self) {
        let hot: Vec<SpaceItem> = (self.space.iter())
            .filter(|it| it.x * it.x + it.y * it.y < self.radius * self.radius)
            .cloned()
            .collect();
        for it in &hot {
            self.flash_out(1, it);
        }
    }

    /// Предмет `it` исчез у звезды: вспышка `Weapon.NoGraph` на шаге `step`, событие уничтожения (40).
    fn flash_out(&mut self, step: usize, it: &SpaceItem) {
        let id = it.id;
        self.out.shots.push(Hit {
            step,
            from: 0,
            to: id,
            to_kind: mv_film::TO_ITEM,
            effect: ShotEffect::NoGraph,
            palette: 0,
            damage: 0,
            killed: true,
            sound: false,
        });
        self.item_gone(id);
        if let Some(st) = self.w.stars.get_mut(&self.star) {
            st.ai.flying.retain(|i| i.id != id);
        }
        let gear = self.w.unstar_item(self.star, id);
        let name = gear.as_ref().map_or(it.config_name.as_str(), |g| &g.name);
        self.w.destroyed_event(it.kind, name, id);
    }

    /// Предмет удалён из звезды: снимаются цели орудий на него.
    fn item_gone(&mut self, id: u32) {
        if self.gone.contains(&id) {
            return;
        }
        self.gone.push(id);
        self.out.items_gone.push(id);
        for s in self.work.values_mut() {
            for it in &mut s.gear.equipment {
                if it.target == (TARGET_ITEM, id) {
                    it.target = (0, 0);
                }
            }
        }
        self.unplan((TARGET_ITEM, id));
    }
}

/// Что событие выстрела оставило взрыву предмета: слагаемое `д` урона взрыва, велено ли
/// взорваться, снаряд-источник (номер; 0 — выстрел орудия).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Blow {
    pub(crate) d: i32,
    pub(crate) boom: bool,
    pub(crate) missile: u32,
    /// Предмет — «прочный» и был целью этого снаряда: только тогда взрыв от снаряда ставит признаки скрипта.
    pub(crate) aimed: bool,
}

impl Blow {
    /// Ставит ли взрыв признаки боя для скриптов: от выстрела — всегда.
    fn marks(self) -> bool {
        self.missile == 0 || self.aimed
    }
}

impl World {
    /// Итог астероидов и предметов за сутки звезды: астероиды и генератор звезды, уничтоженные предметы (из списков
    /// звезды и подбора кораблей), деньги игрокам, бак от жара, события плёнки.
    pub(crate) fn apply_rocks(
        &mut self,
        star: StarId,
        day: &crate::combat::CombatDay,
        frame_of: &impl Fn(usize) -> u16,
        events: &mut Vec<mv_film::Event>,
    ) {
        // Уничтоженное выстрелом, ракетой, взрывом или уборкой — событие 40, пока запись ещё есть. Сгоревшего у звезды в списке уже нет: его событие было в миг вспышки.
        let lost: Vec<_> = (self.stars.get(&star).into_iter())
            .flat_map(|st| &st.items)
            .filter(|it| day.items_gone.contains(&it.id))
            .map(|it| {
                let gear = self.ai.space_gear.get(&it.id);
                let name = gear.map_or(&it.config_name, |g| &g.name);
                (it.kind, name.clone(), it.id)
            })
            .collect();
        for (kind, name, id) in lost {
            self.destroyed_event(kind, &name, id);
        }
        for id in &day.items_gone {
            self.ai.space_gear.remove(id);
            // Дрон, упакованный в артефакт, пропадает вместе с ним.
            self.drone_lost(*id);
        }
        if let Some(st) = self.stars.get_mut(&star) {
            if let Some((rocks, rng)) = &day.rocks {
                st.asteroids = rocks.clone();
                st.rng = *rng;
            }
            let gone = &day.items_gone;
            st.items.retain(|i| !gone.contains(&i.id));
            st.ai.items.retain(|i| !gone.contains(&i.id));
            st.ai.flying.retain(|i| !gone.contains(&i.id));
        }
        if !day.items_gone.is_empty() {
            for id in self.ships.ids_in(star).iter() {
                if !self.ships[id].ai.pickups.is_empty() {
                    self.ships
                        .get_mut(id)
                        .unwrap()
                        .ai
                        .pickups
                        .retain(|i| !day.items_gone.contains(i));
                }
            }
        }
        for &(id, add) in &day.money {
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.money = (i64::from(s.ai.money) + add).clamp(0, i64::from(u32::MAX)) as u32;
            }
        }
        let mut sun = Vec::new();
        for &(id, add) in &day.refuel {
            let tank = self.ships.get_mut(&id).and_then(|s| {
                s.gear
                    .equipment
                    .iter_mut()
                    .find(|i| i.kind == crate::speed::TANK && i.installed)
            });
            if let Some(t) = tank {
                t.fuel = (t.fuel + add).min(u32::from(t.cap).max(t.fuel));
                sun.push((id, t.id, add));
            }
        }
        // Топливо от жара звезды игроку.
        for (id, tank, add) in sun {
            self.ach_sun_fuel(id, tank, add);
        }
        for (k, e) in &day.events {
            events.push(mv_film::Event {
                frame: frame_of(*k),
                kind: *e,
            });
        }
    }
}
