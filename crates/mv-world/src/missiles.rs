//! Ракеты и торпеды в бою звезды: пуск, полёт по шагам и столкновения, попадание, перехват. Снаряды — объекты
//! звезды и живут между сутками; здесь они идут копиями внутри `Fight`.
//!
//! Тяги: пуск — `U` стрелка на каждую атаку и артефакт ускоренного пуска; урон по кораблю — `I` и прочие тяги цели
//! (раздел 4); перехват — `I[1, 100]` стрелка на каждый проверенный снаряд.
//!
//! Скорость снаряда при пуске складывается из скорости по технике, бонуса корабля и бонусов модулей этого орудия. Модули записываются в снаряд.
//!
//! Аура «Бертора» учитывается при пуске. Игрок сохраняет боезапас в режиме «патроны».
//! Прочность предмета берётся из полной записи в мире. Проскок цели — свой детерминированный выбор без тяг; точка
//! «зеркальная по своей `y`» — `(tx, 2·py − ty)`. Исключение маскировки
//! игрока перед доминаторами в выборе цели торпеды — есть (`cloaked_pair`).

use crate::ai::buy::Shot;
use crate::ai::relation::relation;
use crate::ai::rng::ShipRng;

use crate::combat::{Arms, Ev, Fight, Gun, gun_param, series_of};
use crate::combat_events::{aref, iref, mref, sref, star_ref, weapon_marks};
use crate::look::SpaceItem;
use crate::missile::*;
use crate::model::*;
use crate::scripts::events::{
    Fire, ON_GETTING_MISSILE_HIT, ON_ITEM_HIT, ON_MISSILE_HITTING_OBJECT, ON_MISSILE_SHOT,
    ON_MISSILE_SHOT2, ON_WEAPON_SHOT,
};
use crate::targets::{TARGET_ITEM, TARGET_ROCK, TARGET_SHIP};
use mv_film::{EventKind, FRAMES, Key, MissileTrack};

/// Цель «снаряд».
pub const TARGET_MISSILE: u8 = 4;
/// Артефакт ускоренного пуска и порог его тяги.
const FAST_RACKS: u8 = 41;
const FAST_RACKS_CHANCE: f64 = 0.15;

/// Бонус 33 в начале залпа. Дополнительные модули орудия в него не входят.
pub(crate) fn missile_speed_bonus(w: &World, ship: &Ship, gun: &GearItem) -> i32 {
    let regular = gun.mm.as_ref().and_then(|m| w.template(m));
    let special = gun.special.as_ref().and_then(|m| w.template(m));
    let value =
        |m: Option<&MicroTpl>, key: &str| m.and_then(|m| m.bon.get(key)).copied().unwrap_or(0);
    let base = value(special, "bonMissileSpeed");
    let factor = value(
        regular,
        if base < 0 {
            "bonExtraAkrinPenalty"
        } else {
            "bonExtraAkrinEff"
        },
    );
    let correction = (f64::from(base) * f64::from(factor) * 0.0001).round_ties_even() as i32;
    w.ship_bonus(ship, "bonMissileSpeed") + value(regular, "bonMissileSpeed") + base + correction
}

pub(crate) const MIN_SPEED: [f64; 18] = vanilla(600.0, 600.0, 800.0);
pub(crate) const MAX_SPEED: [f64; 18] = vanilla(1200.0, 1000.0, 1600.0);
pub(crate) const LIFE_RADIUS: [f64; 18] = vanilla(1000.0, 1200.0, 600.0);
pub(crate) const HIT_CHANCE: [f64; 18] = vanilla(50.0, 33.0, 80.0);

/// Таблица по видам 50…67 с числами у 53, 64, 67.
const fn vanilla(r3: f64, torpedo: f64, r5: f64) -> [f64; 18] {
    let mut t = [0.0; 18];
    t[3] = r3;
    t[14] = torpedo;
    t[17] = r5;
    t
}

/// Кадр плёнки после `n` шагов суток из `steps`.
fn frame(n: usize, steps: usize) -> u16 {
    ((n as f64) * f64::from(FRAMES - 1) / steps.max(1) as f64).round() as u16
}

/// Снаряд в бою: запись, счётчик проскока, ключи плёнки, уничтожен ли.
#[derive(Clone, Debug)]
pub(crate) struct Flight {
    pub(crate) m: Missile,
    skip: i32,
    keys: Vec<Key>,
    pub(crate) gone: bool,
    /// Уничтожен столкновением со снарядом, звездой, сроком или вернулся к пустившему в этом проходе: до его конца —
    /// препятствие для других снарядов.
    wreck: bool,
}

/// Снарядов, созданных кодом посреди прохода, которые летят в этом же проходе, — не больше.
const SPAWNED_MAX: usize = 256;

impl Flight {
    pub(crate) fn new(m: Missile, at: u16) -> Flight {
        let key = Key {
            frame: at,
            x: m.x,
            y: m.y,
            angle: m.heading,
        };
        Flight {
            m,
            skip: -1,
            keys: vec![key],
            gone: false,
            wreck: false,
        }
    }

    fn pos(&self) -> (f64, f64) {
        (f64::from(self.m.x), f64::from(self.m.y))
    }

    fn put(&mut self, at: u16) {
        let key = Key {
            frame: at,
            x: self.m.x,
            y: self.m.y,
            angle: self.m.heading,
        };
        match self.keys.last_mut() {
            Some(last) if last.frame == at => *last = key,
            _ => self.keys.push(key),
        }
    }
}

/// Вид снаряда для плёнки и палитра его удара: `ShotVisual` особого модуля
/// **снаряда** (номер модуля снаряд копирует при пуске), иначе палитра описания своего орудия, иначе 0. Орудие стрелка
/// в момент удара не смотрится.
pub(crate) fn look(w: &World, m: &Missile) -> (u8, u16) {
    let palette = w.weapon_palette(m.kind, &m.name, m.special.as_ref());
    (w.missile_look(m), palette)
}

/// Торпеда: ищет цель, возвращается к пустившему, предметы задевает только свои.
fn is_torpedo(w: &World, m: &Missile) -> bool {
    shot_kind(w, m) == Some(Shot::Torpedo)
}

/// Вид выстрела орудия, которым пущен снаряд: обычного или своего.
fn shot_kind(w: &World, m: &Missile) -> Option<Shot> {
    match w.custom_named(m.kind, &m.name) {
        Some(c) => Some(c.info().0),
        None => w.rules.shop.guns.shot(m.kind),
    }
}

/// Снарядов в одном выстреле орудия: число вида и `bonShots` всех его модулей, не меньше 1; у торпеды
/// — один. То же число обещает карточка ([`crate::card::gun_shots`]).
pub(crate) fn salvo_size(w: &World, it: &GearItem) -> usize {
    let own = w.custom_named(it.kind, &it.name).map(|c| c.info().0);
    let n = match own.or_else(|| w.rules.shop.guns.shot(it.kind)) {
        Some(Shot::Rocket(n) | Shot::Missile(n)) if own.is_some() => n.into(),
        Some(Shot::Rocket(n) | Shot::Missile(n)) => per_shot_with(&w.rules.balance.projectiles, n),
        _ => return 1,
    };
    // Модули приходят и из присланного файла: предел — как у числа атак.
    (n as i64 + w.modules_sum(it, "bonShots")).clamp(1, 255) as usize
}

/// Радиус урона соседям поражённого: второй радиус орудия — только у торпеды и снаряда-ракеты
/// (виды выстрела 5 и 6), у ракет его нет при любом радиусе.
fn splash(w: &World, m: &Missile) -> f64 {
    match shot_kind(w, m) {
        Some(Shot::Torpedo) if m.kind == TORPEDO => w.rules.balance.projectiles.splash,
        Some(Shot::Torpedo | Shot::Missile(_)) => {
            gun_param(w, m.kind, &m.name, "SecondaryDamageRadius")
        }
        _ => 0.0,
    }
}

impl World {
    /// Графику и подпись выбираем по особому модулю самого снаряда,
    /// затем по имени собственного орудия.
    pub fn missile_track(&self, m: &Missile) -> MissileTrack {
        let block = m.special.as_ref().and_then(|r| self.special_graph_block(r));
        let param = |key: &str| {
            block
                .and_then(|b| b.get(key))
                .map(str::trim)
                .filter(|v| !v.is_empty())
        };
        let (kind, palette) = look(self, m);
        MissileTrack {
            id: m.id,
            kind,
            owner: m.owner,
            palette,
            graph: param("MissileGraph").unwrap_or(&m.name).into(),
            special_name: param("Name").unwrap_or_default().into(),
            target: m.target,
            readout: Some({
                let k = if m.owner != 0 && self.ai.bosses.contains(&m.owner) {
                    crate::combat::boss_attack_multiplier(self)
                } else {
                    1.0
                };
                let damage = |d: i32| (f64::from(d) * k).round_ties_even() as i32;
                (
                    m.speed.round_ties_even() as i32,
                    damage(m.damage.0),
                    damage(m.damage.1),
                )
            }),
            ..Default::default()
        }
    }
}

/// Снаряды после суток звезды: живые (запись) и пути для плёнки (с пустившим и палитрой удара).
pub(crate) fn finish(
    flights: Vec<Flight>,
    dead: &[ShipId],
    track: impl Fn(&Missile) -> MissileTrack,
) -> (Vec<Missile>, Vec<MissileTrack>) {
    let mut alive = Vec::new();
    let mut tracks = Vec::new();
    for f in flights {
        tracks.push(MissileTrack {
            keys: f.keys,
            ..track(&f.m)
        });
        if !f.gone {
            let mut m = f.m;
            // Ссылки на погибших за сутки снимаются — и цель, повторно выбранная за сутки, и прежняя.
            for id in dead {
                m.forget_ship(*id);
            }
            alive.push(m);
        }
    }
    (alive, tracks)
}

impl Fight<'_> {
    /// Курс корабля на шаге `k` — из плана (узел пути), без плана — его курс.
    pub(crate) fn heading(&self, id: ShipId, k: usize) -> Option<f64> {
        let s = self.work.get(&id).or_else(|| self.w.ships.get(&id))?;
        let Some(p) = self.plans.get(&id) else {
            return Some(self.ways.get(&id).map_or(s.angle, |w| w.heading));
        };
        let n = k.min(p.stop.min(p.nodes.len()));
        Some(if n == 0 { p.start.h } else { p.nodes[n - 1].h })
    }

    /// Пути кораблей с идущего шага — коду события, который пускает снаряд.
    pub(crate) fn ways_now(&self) -> std::collections::BTreeMap<ShipId, crate::combat::Way> {
        if self.plans.is_empty() {
            return self.ways.clone();
        }
        let k = self.step.get();
        (self.work.keys())
            .filter_map(|&id| {
                let p = self.plans.get(&id)?;
                let way = crate::combat::Way {
                    heading: self.heading(id, k)?,
                    last: self.way_end(p, k),
                    rest: if k + 1 < self.steps {
                        self.rest_path(id, k + 1)
                    } else {
                        0.0
                    },
                    away: (self.place(id, self.dead.get(&id).copied().unwrap_or(k), false))
                        .is_none(),
                };
                Some((id, way))
            })
            .collect()
    }

    /// Последний узел пути, если к шагу `k` узлы ещё остались.
    fn way_end(&self, p: &crate::plan::Plan, k: usize) -> Option<(f64, f64)> {
        (p.nodes.len() > k).then(|| p.nodes[p.nodes.len() - 1].pt())
    }

    /// Остаток пути корабля на сутки от шага `k` — сумма отрезков плана.
    fn rest_path(&self, id: ShipId, k: usize) -> f64 {
        let Some(p) = self.plans.get(&id) else {
            return 0.0;
        };
        let stop = p.stop.min(p.nodes.len());
        let pt = |n: usize| {
            if n == 0 {
                (p.start.x, p.start.y)
            } else {
                (p.nodes[n - 1].x, p.nodes[n - 1].y)
            }
        };
        (k.min(stop)..stop)
            .map(|n| {
                let (a, b) = (pt(n), pt(n + 1));
                (a.0 - b.0).hypot(a.1 - b.1)
            })
            .sum()
    }

    /// Точка цели снаряда или орудия на шаге `k`: корабль этой звезды в космосе, предмет,
    /// астероид, снаряд; иначе нет.
    pub(crate) fn point_of(&self, (kind, id): (u8, u32), k: usize) -> Option<(f64, f64)> {
        match kind {
            TARGET_SHIP => self.at(id, k),
            TARGET_ITEM => self
                .space
                .iter()
                .find(|x| x.id == id && !self.gone.contains(&id))
                .map(|x| (x.x, x.y)),
            TARGET_ROCK => self.rocks.index(id).map(|i| self.rocks.pos(i)),
            // Уничтоженный в этом проходе — ещё цель.
            TARGET_MISSILE => (self.flights.iter())
                .find(|f| f.m.id == id && (!f.gone || f.wreck))
                .map(Flight::pos),
            _ => None,
        }
    }

    /// Живой снаряд с номером `id`.
    pub(crate) fn missile(&self, id: u32) -> Option<usize> {
        self.flights.iter().position(|f| f.m.id == id && !f.gone)
    }

    /// Пустивший снаряда `i` — где бы он ни был: ссылку снимает только его гибель. Посадка, стыковка,
    /// гипер и другая звезда — нет.
    fn launcher(&self, i: usize) -> Option<ShipId> {
        let o = self.flights[i].m.owner;
        (o != 0 && !self.dead.contains_key(&o) && self.w.ships.contains_key(&o)).then_some(o)
    }

    /// Турель ПРО: каждый действующий артефакт вида 40 корабля в космосе сбивает по снаряду за проход,
    /// без броска и тяг; проходов — `kPDTurretCountShots`, на шагах `С`, кратных `⌊шагов / (проходов + 2)⌋`.
    pub(crate) fn turret_step(&mut self, c: usize, k: usize) {
        const TURRET: u8 = 40;
        if self.flights.iter().all(|f| f.gone) {
            return;
        }
        let shots = self
            .w
            .artifact_number(("kPDTurretCountShots", 5.0))
            .max(0.0) as usize;
        let part = self.steps / (shots + 2);
        if part == 0 || !c.is_multiple_of(part) || !(1..=shots).contains(&(c / part)) {
            return;
        }
        let near = self.w.artifact_number(("kPDTurretRange", 150.0));
        let more = self.w.artifact_number(("kPDTurretRangeEx", 150.0));
        // Чит «стазис»: стреляет только игрок.
        let stasis = self.w.ai.cheat_modes[5] == 1;
        for id in self.order.clone() {
            let (Some(at), Some(s)) = (self.at(id, k), self.work.get(&id)) else {
                continue;
            };
            let arts = self.w.active_artifacts(s, TURRET);
            if arts == 0 || self.hp(id) <= 0 || stasis && !self.w.is_player_ship(s) {
                continue;
            }
            let far = near
                + if self.w.art_amplified(s, TURRET) {
                    more
                } else {
                    0.0
                };
            for _ in 0..arts {
                let Some(i) = self.turret_target(id, at, (near + more) * far) else {
                    break;
                };
                // Отдельный выстрел и отдельное разрушение в точке ракеты
                // на том же шаге. Броска попадания и износа у ПРО нет.
                self.out.shots.push(crate::combat::Hit {
                    step: k,
                    from: id,
                    to: self.flights[i].m.id,
                    to_kind: mv_film::TO_MISSILE,
                    effect: mv_film::ShotEffect::PdTurret,
                    palette: 0,
                    damage: 0,
                    killed: false,
                    sound: true,
                });
                self.down(i, id, k);
            }
        }
    }

    /// Снаряд для турели корабля `id`: цель — он сам (3), друг (2), пущен врагом (1); важнейший, ближний, при равных —
    /// последний по списку. Свои не берутся, у дрона — ещё пущенные хозяином и другими его дронами.
    fn turret_target(&self, id: ShipId, at: (f64, f64), r2: f64) -> Option<usize> {
        let view = self.view();
        let foe = self.w.rules.balance.projectiles.hostile;
        let me = self.now(id)?;
        let master = |s: &Ship| s.ai.drone.as_ref().map_or(0, |d| d.master);
        let mut best: Option<(u8, f64, usize)> = None;
        for (i, f) in self.flights.iter().enumerate().filter(|(_, f)| !f.gone) {
            let from = f.m.owner;
            let owner = self.launcher(i).and_then(|o| self.now(o));
            let mine = master(me);
            if from == id || mine != 0 && owner.is_some_and(|o| o.id == mine || master(o) == mine) {
                continue;
            }
            let p = f.pos();
            let d2 = ((p.0 - at.0).powi(2) + (p.1 - at.1).powi(2)).round_ties_even();
            if d2 > r2 {
                continue;
            }
            let ship = |(kind, t): (u8, u32)| (kind == TARGET_SHIP).then_some(t);
            let rank = match ship(f.m.target) {
                Some(t) if t == id => 3,
                Some(t)
                    if t != from
                        && self.now(t).is_some_and(|t| {
                            relation(&view, me, t) >= foe && relation(&view, t, me) >= foe
                        }) =>
                {
                    2
                }
                _ if owner.is_some_and(|o| {
                    relation(&view, me, o) < foe || relation(&view, o, me) < foe
                }) =>
                {
                    1
                }
                _ => continue,
            };
            if best.is_none_or(|(r, d, _)| rank > r || rank == r && d2 <= d) {
                best = Some((rank, d2, i));
            }
        }
        best.map(|b| b.2)
    }

    /// Пуск по событию `e` на шаге `k`.
    pub(crate) fn launch(&mut self, e: &Ev, k: usize) {
        let Some(s) = self.work.get(&e.ship) else {
            return;
        };
        let Some(mut it) = s.gear.equipment.get(e.slot).cloned() else {
            return;
        };
        it.target = self.gun_target(e.ship, &it);
        let (Some(at), Some(tp), Some((ammo, _))) = (
            self.firing_position(e.ship, k),
            if it.target.0 == TARGET_SHIP {
                self.firing_position(it.target.1, k)
            } else {
                self.point_of(it.target, k)
            },
            it.ammo,
        ) else {
            return;
        };
        let range = self.w.weapon_range(s, &it);
        let d2 = (at.0 - tp.0).powi(2) + (at.1 - tp.1).powi(2);
        if ammo == 0 || (range + self.w.rules.balance.projectiles.extra).powi(2) <= d2 {
            return;
        }
        let keep_ammo = crate::combat::dominator(s) || self.w.cheat_ammo(s.id);
        let arts = self.w.active_artifacts(s, FAST_RACKS);
        let mut rng = ShipRng(s.ai.rng);
        let mut attacks = crate::combat::weapon_attacks(self.w, &it).clamp(1, 1 << 16) as u32;
        if arts > 0 {
            let draws =
                attacks as usize * arts * (1 + usize::from(self.w.amplifies(&it, FAST_RACKS)));
            let threshold = self
                .w
                .artifact_number(("kArtFastRacksChance", FAST_RACKS_CHANCE));
            for _ in 0..draws {
                if rng.unit() <= threshold && it.target.0 == TARGET_SHIP {
                    attacks += 1;
                }
            }
        }
        if ammo < attacks {
            attacks = ammo.max(1);
        }
        if it.target.0 == TARGET_SHIP {
            self.camera_event(k, it.target.1, tp, at);
        }
        let salvo = self.salvo(e.ship, &it, k);
        // Один эффект на пуск, даже если в залпе несколько ракет.
        if self.near_aura(&self.work[&e.ship], k) == Some(0) {
            self.out.aura(e.ship, 0, k);
        }
        if let Some(s) = self.work.get_mut(&e.ship) {
            s.ai.rng = rng.0;
            if let Some(w) = s.gear.equipment.get_mut(e.slot)
                && let Some(a) = w.ammo.as_mut()
                && !keep_ammo
            {
                a.0 = a.0.saturating_sub(attacks);
            }
        }
        let c = salvo_size(self.w, &it);
        let q = attacks as usize * c;
        for i in 0..q {
            let shot = i + usize::from(q.is_multiple_of(2));
            self.spawn(&salvo, at, (shot, c), k);
            // Событие 2 пустившему за каждый снаряд залпа, после его создания; итог отбрасывается. Снаряд ещё не пущен: тиков 0, скорость 0, курс источника 0. Старт — сразу после события и только
            // если код не поставил тики сам.
            if let Some(mid) = self.flights.last().map(|f| f.m.id) {
                self.event(
                    e.ship,
                    Fire::new(ON_MISSILE_SHOT, mref(mid), iref(it.id), 0),
                );
                if let Some(i) = self.missile(mid) {
                    self.start(i, k, k + 1);
                }
            }
        }
    }

    /// Общее у снарядов залпа: запись-образец (вид, техника, урон, курс, наибольшая скорость, цель); тиков, скорости и
    /// курса источника до старта ([`Self::start`]) нет.
    fn salvo(&self, ship: ShipId, it: &GearItem, k: usize) -> Missile {
        self.salvo_with(ship, it, k, true)
    }

    /// То же; `aura` — усиливать ли урон аурой «Бертора».
    fn salvo_with(&self, ship: ShipId, it: &GearItem, k: usize, aura: bool) -> Missile {
        let w = &*self.w;
        let Some(s) = self.work.get(&ship) else {
            return Missile::default();
        };
        // Окно орудия у этого стрелка, с меткой NoDelta тоже.
        let (min, max) = crate::combat::damage_bounds(w, s, it);
        let damage = if aura && self.near_aura(s, k) == Some(0) {
            let boost =
                |x| (f64::from(x) * w.rules.balance.combat.blazer_aura).round_ties_even() as i32;
            (boost(min), boost(max))
        } else {
            (min, max)
        };
        let min = gun_param(w, it.kind, &it.name, "MissileMinSpeed");
        let top = gun_param(w, it.kind, &it.name, "MissileMaxSpeed");
        let tech = f64::from(it.tech);
        let by_tech = min + (top - min) * (tech - 1.0) / 7.0;
        let bonus = f64::from(missile_speed_bonus(w, s, it));
        let vm = (min / self.w.rules.balance.projectiles.div)
            .floor()
            .max(by_tech + bonus);
        let h = self.heading(ship, k).unwrap_or(s.angle);
        Missile {
            weapon: it.id,
            kind: it.kind,
            // Имя обычного орудия ракета не помнит.
            name: w.custom_of(it).map_or(String::new(), |c| c.name.clone()),
            tech: it.tech,
            damage,
            mm: it.mm,
            special: it.special,
            heading: h as f32,
            owner: ship,
            target: it.target,
            max_speed: vm as f32,
            last: crate::missile::LAST_START,
            ..Missile::default()
        }
    }

    /// Старт снаряда `i` на шаге `k`: только при тиках 0. Без пустившего скорость — наибольшая, курс
    /// источника и знак 0; с ним — его курс и остаток пути. `n` — номер шага в формуле остатка: у пуска на шаге
    /// `k + 1`, у подготовки шагов звезды 0.
    pub(crate) fn start(&mut self, i: usize, k: usize, n: usize) {
        if self.flights[i].m.ticks != 0 {
            return;
        }
        let Some(ship) = self.launcher(i) else {
            self.flights[i].m.start_free();
            return;
        };
        let h = self.heading(ship, k).unwrap_or(0.0);
        // Знак из записи снаряда, ход полёта от него не зависит: от точки стрелка на последний узел
        // пути суток против его курса — если узлы ещё остались (к шагу `k` пройдено `k`); не осталось — `+1`.
        let way = self.ways.get(&ship).copied();
        let last = match self.plans.get(&ship) {
            Some(p) => self.way_end(p, k),
            None => way.and_then(|w| w.last),
        };
        let turn = match last {
            Some(last) => {
                let q = crate::path::dir24(self.last_pos(ship, k), last);
                if crate::path::delta_game(h, q) < 0.0 {
                    -1.0
                } else {
                    1.0
                }
            }
            _ => 1.0,
        };
        // Остаток — между оставшимися узлами, без текущего отрезка; при `n = шагов` он 0.
        let left = 1.0 - n as f64 / self.steps as f64;
        let rest = if left > 0.0 {
            let rest = if self.plans.contains_key(&ship) {
                self.rest_path(ship, n)
            } else {
                way.map_or(0.0, |w| w.rest)
            };
            rest / left
        } else {
            0.0
        };
        let speed = (self.w.rules.balance.projectiles.start + rest)
            .max(self.w.rules.balance.projectiles.minimum);
        let m = &mut self.flights[i].m;
        m.turn = turn;
        m.src_heading = h as f32;
        m.speed = speed as f32;
        m.ticks = 1;
    }

    /// Один снаряд скрипта от корабля `ship`: без проверок и расхода боезапаса;
    /// событие 2 — до старта. Старт — при `now` сразу, иначе — при подготовке шагов звезды ([`Self::start_waiting`]).
    pub(crate) fn script_launch(
        &mut self,
        ship: ShipId,
        target: (u8, u32),
        gun: &GearItem,
        shot: usize,
        k: usize,
        now: bool,
    ) -> u32 {
        let it = GearItem {
            target,
            ..gun.clone()
        };
        let salvo = self.salvo_with(ship, &it, k, false);
        let at = (self.firing_position(ship, k))
            .or_else(|| self.work.get(&ship).map(|s| (s.x, s.y)))
            .unwrap_or_default();
        let c = salvo_size(self.w, &it);
        self.spawn(&salvo, at, (shot, c), k);
        let Some(mid) = self.flights.last().map(|f| f.m.id) else {
            return 0;
        };
        self.event(ship, Fire::new(ON_MISSILE_SHOT, mref(mid), iref(it.id), 0));
        if now && let Some(i) = self.missile(mid) {
            self.start(i, k, k + 1);
        }
        mid
    }

    /// Подготовка шагов звезды: старт снарядов сценария, ещё не пущенных.
    pub(crate) fn start_waiting(&mut self) {
        for i in 0..self.flights.len() {
            self.start(i, 0, 0);
        }
    }

    /// Снаряд залпа с номером выстрела `shot` в веере из `c`: номер из счётчика, курс веера, при `shot > 0` —
    /// на 8 назад по своему курсу.
    fn spawn(&mut self, salvo: &Missile, at: (f64, f64), (shot, c): (usize, usize), k: usize) {
        let h = salvo_heading_with(
            &self.w.rules.balance.projectiles,
            f64::from(salvo.heading),
            shot,
            c,
        );
        let mut p = at;
        if shot > 0 {
            let r = h.to_radians();
            p = (
                p.0 - self.w.rules.balance.projectiles.offset * r.sin(),
                p.1 + self.w.rules.balance.projectiles.offset * r.cos(),
            );
        }
        let m = Missile {
            id: self.next_missile,
            x: p.0 as f32,
            y: p.1 as f32,
            heading: h as f32,
            shot: shot.min(255) as u8,
            ..salvo.clone()
        };
        self.next_missile = self.next_missile.wrapping_add(1);
        self.flights.push(Flight::new(m, frame(k, self.steps)));
    }

    pub(crate) fn missiles_step_with(&mut self, k: usize, positions: &mut StepPositions) {
        let m = 200.0 / self.steps as f64;
        positions.clear();
        // Число снарядов живое: созданный кодом в этом же проходе летит уже на этом шаге. Предел — от кода, который на каждое попадание пускает новый снаряд в ту же цель.
        let limit = self.flights.len() + SPAWNED_MAX;
        let mut next = 0;
        while next < self.flights.len().min(limit) {
            let i = next;
            next += 1;
            if self.flights[i].gone {
                continue;
            }
            let old = self.flights[i].pos();
            self.fly_missile(i, k, m);
            let new = self.flights[i].pos();
            self.collide(i, old, new, k, positions);
            let at = frame(k + 1, self.steps);
            self.flights[i].put(at);
        }
        for f in &mut self.flights {
            f.wreck = false;
        }
    }

    /// Курс, скорость и точка снаряда `i` за шаг: фаза 1 — за курсом пустившего, фаза 2 — наведение.
    fn fly_missile(&mut self, i: usize, k: usize, m: f64) {
        self.flights[i].m.ticks += m as i32;
        let launcher = self.launcher(i);
        if self.flights[i].m.ticks < self.w.rules.balance.projectiles.follow {
            let lh = launcher.and_then(|o| self.heading(o, k));
            let f = &mut self.flights[i];
            if let Some(lh) = lh {
                // Курс хранится в одинарной точности.
                // Иначе даже при неизменном курсе разница с src_heading
                // может включить поправку первого участка на каждом шаге.
                let lh = lh as f32;
                let h = follow_with(
                    &self.w.rules.balance.projectiles,
                    f64::from(f.m.heading),
                    f64::from(lh),
                    f64::from(f.m.src_heading),
                    f.m.shot,
                    m,
                );
                f.m.heading = h as f32;
                f.m.src_heading = lh;
            }
        } else {
            self.aim(i, launcher, k, m);
            let f = &mut self.flights[i].m;
            f.speed = speed_to_with(&self.w.rules.balance.projectiles, f.speed, f.max_speed);
        }
        let f = &mut self.flights[i];
        let p = advance(f.pos(), f64::from(f.m.heading), f64::from(f.m.speed), m);
        f.m.x = p.0 as f32;
        f.m.y = p.1 as f32;
    }

    /// Фаза 2, пп. 1–3: новая цель торпеды, точка цели, проскок, поворот не больше `3·m`°.
    fn aim(&mut self, i: usize, launcher: Option<ShipId>, k: usize, m: f64) {
        let f = &self.flights[i].m;
        let torpedo = is_torpedo(self.w, f);
        if torpedo
            && let Some(o) = launcher
            && (f.target.0 == 0 || f.target == (TARGET_SHIP, o))
        {
            let t = self.torpedo_target(i, o, k);
            self.flights[i].m.target = t;
        }
        let target = self.flights[i].m.target;
        let point = if torpedo && target.0 == TARGET_SHIP {
            self.torpedo_point(target.1, k)
        } else {
            self.point_of(target, k)
        };
        let Some(tp) = point else {
            let f = &mut self.flights[i].m;
            if target.0 != 0 {
                f.prev_target = target;
                f.target = (0, 0);
            }
            return;
        };
        let fl = &mut self.flights[i];
        let pos = fl.pos();
        let same = (tp.0 as f32, tp.1 as f32) == (fl.m.last.0, fl.m.last.1);
        let mut aim = tp;
        // Проскок: счётчик ставится только из −1, поэтому выбор 0 выключает проскок до конца
        // суток; пока счётчик > 0 — точка, зеркальная по своей `y`, `(tx, 2·py − ty)`, и счётчик −1 — только в ветке
        // «цель стоит».
        if fl.m.ticks > 1 && same {
            let d2 = (pos.0 - tp.0).powi(2) + (pos.1 - tp.1).powi(2);
            if f64::from(fl.m.last.2) < d2 && fl.skip < 0 {
                fl.skip = overshoot_steps_with(&self.w.rules.balance.projectiles, fl.m.speed);
            }
            fl.m.last.2 = d2 as f32;
            if fl.skip > 0 {
                aim = (tp.0, 2.0 * pos.1 - tp.1);
                fl.skip -= 1;
            }
        }
        fl.m.last.0 = tp.0 as f32;
        fl.m.last.1 = tp.1 as f32;
        let h = turn_to(
            f64::from(fl.m.heading),
            bearing(pos, aim),
            self.w.rules.balance.projectiles.turn * m,
        );
        fl.m.heading = h as f32;
    }

    // Для наведения важна принадлежность пространству звезды.
    // Погибший остаётся там до конца суток в точке гибели.
    // Проверка столкновения отдельно берёт только живых через at().
    fn torpedo_point(&self, id: ShipId, k: usize) -> Option<(f64, f64)> {
        match self.dead.get(&id) {
            Some(&step) => self.last_pos_opt(id, step),
            None => self.at(id, k),
        }
    }

    /// Новая цель торпеды: ближайший корабль в 700, не прежняя цель, чьё отношение к пустившему
    /// < 10, кроме пары «доминатор — игрок» под действующей маскировкой; нет — сам пустивший
    /// (торпеда возвращается).
    fn torpedo_target(&mut self, i: usize, owner: ShipId, k: usize) -> (u8, u32) {
        let f = &self.flights[i].m;
        let pos = (f64::from(f.x), f64::from(f.y));
        let prev = f.prev_target;
        let Some(o) = self.now(owner) else {
            return (0, 0);
        };
        let cands: Vec<(f64, ShipId)> = self
            .order
            .iter()
            .copied()
            .filter(|&id| id != owner && (TARGET_SHIP, id) != prev)
            .filter_map(|id| {
                let q = self.torpedo_point(id, k)?;
                let d2 = (q.0 - pos.0).powi(2) + (q.1 - pos.1).powi(2);
                let s = self.now(id)?;
                (d2 <= self.w.rules.balance.projectiles.search
                    * self.w.rules.balance.projectiles.search
                    && relation(&self.view(), s, o) < self.w.rules.balance.projectiles.hostile)
                    .then_some((d2, id))
            })
            .collect();
        let mut best: Option<(f64, ShipId)> = None;
        for (d2, id) in cands {
            if self.cloaked_pair(owner, id) {
                continue;
            }
            if best.is_none_or(|b| d2 < b.0) {
                best = Some((d2, id));
            }
        }
        // Возврат — только к пустившему в космосе этой звезды, иначе цели нет.
        match best {
            Some((_, id)) => (TARGET_SHIP, id),
            None if self.at(owner, k).is_some() => (TARGET_SHIP, owner),
            None => (0, 0),
        }
    }
}

/// Пока летят снаряды одного шага, корабли не двигаются. Любое попадание,
/// способное вызвать скрипт, сбрасывает список даже при отмене урона.
pub(crate) type StepPositions = Vec<(ShipId, (f64, f64))>;

impl Fight<'_> {
    /// Столкновения на отрезке пути снаряда `i` за шаг.
    fn collide(
        &mut self,
        i: usize,
        a: (f64, f64),
        b: (f64, f64),
        k: usize,
        positions: &mut StepPositions,
    ) {
        if self.hit_missile(i, a, b, k)
            || self.hit_item(i, a, b, k, positions)
            || self.hit_ships(i, a, b, k, positions)
        {
            return;
        }
        if self.hit_rock(i, a, b, k, positions) {
            return;
        }
        let f = &self.flights[i].m;
        let core = self.w.rules.balance.projectiles.core * self.rocks.env.sys_radius;
        let expired = f.ticks > self.w.rules.balance.projectiles.life
            && (f.target.0 == 0
                || f64::from(f.ticks) * 0.005 * f64::from(f.max_speed)
                    >= gun_param(self.w, f.kind, &f.name, "MissileRadius"));
        if crosses(a, b, (0.0, 0.0), core) || expired {
            self.down(i, 0, k);
            self.flights[i].wreck = true;
        }
    }

    /// Снаряд уничтожен или сбит (`by` — стрелок, 0 — звезда, срок).
    fn down(&mut self, i: usize, by: ShipId, k: usize) {
        self.flights[i].gone = true;
        let missile = self.flights[i].m.id;
        self.out
            .events
            .push((k, EventKind::MissileDown { missile, by }));
    }

    /// Попадание снаряда `i` в объект — в плёнку; снаряд убирается.
    fn struck(&mut self, i: usize, target: u32, to_kind: u8, hit: (i32, bool), k: usize) {
        self.flights[i].gone = true;
        let missile = self.flights[i].m.id;
        self.out.events.push((
            k,
            EventKind::MissileHit {
                missile,
                target,
                to_kind,
                damage: hit.0,
                killed: hit.1,
            },
        ));
    }

    /// Проверка 1: другой снаряд, если один из двух целится в другой, круг 10 — оба уничтожены. Погибший столкновением в
    /// этом же проходе (и вернувшаяся торпеда) ещё стоит на пути: об него гибнет и второй.
    fn hit_missile(&mut self, i: usize, a: (f64, f64), b: (f64, f64), k: usize) -> bool {
        let me = (TARGET_MISSILE, self.flights[i].m.id);
        let mine = self.flights[i].m.target;
        let other = (0..self.flights.len()).find(|&j| {
            let f = &self.flights[j];
            j != i
                && (!f.gone || f.wreck)
                && (mine == (TARGET_MISSILE, f.m.id) || f.m.target == me)
                && crosses(a, b, f.pos(), self.w.rules.balance.projectiles.small)
        });
        let Some(j) = other else {
            return false;
        };
        let id = self.flights[j].m.id;
        self.flights[j].gone = true;
        self.flights[j].wreck = true;
        self.struck(i, id, mv_film::TO_MISSILE, (0, true), k);
        self.flights[i].wreck = true;
        true
    }

    /// Проверка 2: предмет звезды, кроме ещё летящих; торпеда — только своя цель, ракеты — любой; круг 10.
    fn hit_item(
        &mut self,
        i: usize,
        a: (f64, f64),
        b: (f64, f64),
        k: usize,
        positions: &mut StepPositions,
    ) -> bool {
        let f = &self.flights[i].m;
        let torpedo = is_torpedo(self.w, f);
        let target = f.target;
        let flying = self.w.ai.script_landing.get(&self.star);
        let found: Option<SpaceItem> = self
            .space
            .iter()
            .filter(|x| !self.gone.contains(&x.id))
            .filter(|x| !flying.is_some_and(|v| v.iter().any(|f| f.id == x.id)))
            .filter(|x| !torpedo || target == (TARGET_ITEM, x.id))
            .find(|x| crosses(a, b, (x.x, x.y), self.w.rules.balance.projectiles.small))
            .cloned();
        let Some(it) = found else {
            return false;
        };
        positions.clear();
        let (owner, mid) = (f.owner, f.id);
        let mining = self.w.mining_factor(f.kind, &f.name);
        // События 23 пустившему и 22 у предмета: 23 шлют все предметы, итог 0 — попадания нет,
        // снаряд летит дальше; 22 нет только у природных минералов под ракетой игрока.
        let launcher = self.launcher(i);
        let minerals = it.kind == 4
            && it.flag
            && launcher
                .and_then(|o| self.w.ships.get(&o))
                .is_some_and(|s| self.w.is_player_ship(s));
        if let Some(o) = launcher
            && self.event(
                o,
                Fire::new(ON_MISSILE_HITTING_OBJECT, iref(it.id), mref(mid), 1),
            ) == 0
        {
            return false;
        }
        let d = if minerals {
            0
        } else {
            // Признак уничтожения 0 → 1 — между событиями 23 и 22.
            self.mark_struck(it.id);
            self.item_event(
                (it.kind, &it.config_name, it.id),
                launcher.unwrap_or(0),
                Fire::new(ON_ITEM_HIT, mref(mid), star_ref(self.star), 0),
                false,
            )
        };
        // «Прочный» предмет, который не цель снаряда, тратит одну стойкость, а снаряд летит дальше.
        if !minerals && target != (TARGET_ITEM, it.id) && self.use_durability(it.id) {
            return false;
        }
        let blow = crate::rocks::Blow {
            d,
            boom: d != 0,
            missile: mid,
            aimed: target == (TARGET_ITEM, it.id)
                && (self.w.ai.space_gear.get(&it.id)).is_some_and(|g| g.destroy < 0),
        };
        self.strike_item(owner, mining, &it, k, blow);
        if self.gone.contains(&it.id) {
            // Урон цистерны остаётся, но дополнительная картинка только у бомбы.
            self.item_impact(k, &it, None, if it.kind == 24 { 1 } else { 7 });
        }
        self.struck(
            i,
            it.id,
            mv_film::TO_ITEM,
            (0, self.gone.contains(&it.id)),
            k,
        );
        true
    }

    /// Проверка 4: любой астероид, круг 10 — как выстрел по астероиду с коэффициентом вида снаряда.
    fn hit_rock(
        &mut self,
        i: usize,
        a: (f64, f64),
        b: (f64, f64),
        k: usize,
        positions: &mut StepPositions,
    ) -> bool {
        let found = (0..self.rocks.list.len()).find(|&r| {
            crosses(
                a,
                b,
                self.rocks.pos(r),
                self.w.rules.balance.projectiles.small,
            )
        });
        let Some(r) = found else {
            return false;
        };
        positions.clear();
        let id = self.rocks.list[r].id;
        let m = &self.flights[i].m;
        let (owner, mid) = (m.owner, m.id);
        let mining = self.w.mining_factor(m.kind, &m.name);
        // Событие 23 пустившему: итог 0 — попадания нет, снаряд летит дальше.
        if let Some(o) = self.launcher(i)
            && self.event(
                o,
                Fire::new(ON_MISSILE_HITTING_OBJECT, aref(id), mref(mid), 1),
            ) == 0
        {
            return false;
        }
        self.strike_rock(owner, mining, r, k);
        self.struck(i, id, mv_film::TO_ASTEROID, (0, true), k);
        true
    }
}

impl Fight<'_> {
    /// Проверка 3: корабли звезды по порядку списка, живые и в космосе, круг 20 — возврат торпеды пустившему или
    /// попадание.
    fn hit_ships(
        &mut self,
        i: usize,
        a: (f64, f64),
        b: (f64, f64),
        k: usize,
        positions: &mut StepPositions,
    ) -> bool {
        let launcher = self.launcher(i);
        let f = &self.flights[i].m;
        let (target, owner, torpedo) = (f.target, f.owner, is_torpedo(self.w, f));
        if positions.is_empty() {
            positions.extend(
                self.order
                    .iter()
                    .filter_map(|&id| self.at(id, k).map(|q| (id, q))),
            );
        }
        for &(id, q) in positions.iter() {
            if !crosses(a, b, q, self.w.rules.balance.projectiles.ship) {
                continue;
            }
            if torpedo && target == (TARGET_SHIP, owner) && id == owner {
                self.torpedo_back(i);
                return true;
            }
            // Отношение — на этом шаге: ракета бьёт и того, кто стал врагом хозяина уже сегодня.
            let hostile = || {
                let (Some(o), Some(s)) = (self.now(owner), self.now(id)) else {
                    return false;
                };
                relation(&self.view(), o, s) < self.w.rules.balance.projectiles.hostile
            };
            if id != owner && (target == (TARGET_SHIP, id) || launcher.is_none() || hostile()) {
                positions.clear();
                self.missile_hits(i, id, launcher, k);
                return true;
            }
        }
        false
    }

    /// Возврат торпеды: орудию пустившего с номером этого снаряда боезапас +1, не выше вместимости.
    fn torpedo_back(&mut self, i: usize) {
        let (owner, weapon) = (self.flights[i].m.owner, self.flights[i].m.weapon);
        self.flights[i].gone = true;
        self.flights[i].wreck = true;
        if let Some(a) = self
            .work
            .get_mut(&owner)
            .and_then(|s| s.gear.equipment.iter_mut().find(|x| x.id == weapon))
            .and_then(|x| x.ammo.as_mut())
        {
            a.0 = (a.0 + 1).min(a.1);
        }
    }

    /// Попадание в корабль `t`: прямое — урон по разделу 4 окном снаряда; у торпеды и снаряда-ракеты — ещё каждому
    /// другому живому кораблю в космосе ближе [`splash`] от поражённого. Прямое попадание — по цели снаряда, задета она
    /// первой или как сосед.
    fn missile_hits(&mut self, i: usize, t: ShipId, launcher: Option<ShipId>, k: usize) {
        let target = self.flights[i].m.target;
        // «Бой с игроком» — только тому, с кем снаряд столкнулся; соседям взрыва его нет.
        if !self.dead.contains_key(&t) {
            self.flag_fight(0, t);
        }
        let first = self.missile_damage(i, t, launcher, target == (TARGET_SHIP, t), k);
        let (id, splash) = (self.flights[i].m.id, splash(self.w, &self.flights[i].m));
        self.struck(i, t, mv_film::TO_SHIP, first, k);
        if splash <= 0.0 {
            return;
        }
        let Some(c) = self.last_pos_opt(t, k) else {
            return;
        };
        let near: Vec<ShipId> = self
            .order
            .iter()
            .copied()
            .filter(|&x| x != t)
            .filter(|&x| {
                self.at(x, k)
                    .is_some_and(|q| (q.0 - c.0).powi(2) + (q.1 - c.1).powi(2) < splash * splash)
            })
            .collect();
        for x in near {
            let hit = self.missile_damage(i, x, launcher, target == (TARGET_SHIP, x), k);
            self.out.events.push((
                k,
                EventKind::MissileHit {
                    missile: id,
                    target: x,
                    to_kind: mv_film::TO_SHIP,
                    damage: hit.0,
                    killed: hit.1,
                },
            ));
        }
    }

    /// Точка корабля на шаге `k`, живого или погибшего на этом шаге.
    fn last_pos_opt(&self, id: ShipId, k: usize) -> Option<(f64, f64)> {
        self.work.contains_key(&id).then(|| self.last_pos(id, k))
    }

    /// Урон снаряда `i` кораблю `t`: окно — `мин, макс` снаряда, `d` от пустившего (без него — 0 −
    /// манёвренность), тяги — генератора цели; класс хрупкости — «ракеты». Возвращает снятый урон и гибель. Пустивший
    /// вне этого боя (сел, в гипере, в другой звезде) получает последствия наравне с прочими: на время попадания его
    /// запись мира — среди копий боя.
    fn missile_damage(
        &mut self,
        i: usize,
        t: ShipId,
        launcher: Option<ShipId>,
        direct: bool,
        k: usize,
    ) -> (i32, bool) {
        let away = launcher.filter(|o| !self.work.contains_key(o));
        if let Some(o) = away
            && let Some(s) = self.w.ships.get(&o)
        {
            self.work.insert(o, s.clone());
        }
        let r = self.missile_damage_by(i, t, launcher, direct, k);
        if let Some(o) = away
            && let (Some(c), Some(s)) = (self.work.remove(&o), self.w.ships.get_mut(&o))
        {
            *s = c;
        }
        r
    }

    fn missile_damage_by(
        &mut self,
        i: usize,
        t: ShipId,
        launcher: Option<ShipId>,
        direct: bool,
        k: usize,
    ) -> (i32, bool) {
        if self.dead.contains_key(&t) {
            return (0, false);
        }
        // Модули снаряда — модули орудия при пуске: метки особого и обычного действуют, как у выстрела;
        // дополнительных снаряд не несёт.
        let mods = |me: &Self, f: &Missile| {
            let modules = f.special.iter().chain(&f.mm);
            me.w.weapon_mods(f.kind, &f.name, modules)
        };
        let a = launcher.and_then(|o| self.work.get(&o).cloned());
        let Some(b) = self.work.get(&t).cloned() else {
            return (0, false);
        };
        if let Some(a) = &a {
            // Реакция на атаку — раньше ранних выходов.
            if direct {
                self.react(a, &b);
            }
            // Выходы — после тяги значения урона цели.
            if self.harmless(a, &b, direct) {
                if let Some(f) = self.flights.get(i).map(|f| f.m.clone()) {
                    let arms = Arms {
                        kind: f.kind,
                        min: f.damage.0.min(f.damage.1),
                        max: f.damage.1,
                        mods: &mods(self, &f),
                    };
                    self.void_roll(Some(a), &arms, &b, false);
                }
                return (0, false);
            }
            // Попадание игрока по доминатору раскрывает серию, как у выстрела.
            self.hit_reveal(a, &b);
            // Признаки боя для скриптов: побочное — только у враждебной к пустившему цели.
            let hostile =
                direct || relation(&self.view(), &b, a) < self.w.rules.balance.projectiles.hostile;
            if hostile {
                self.script_marks(a, &b, true);
            }
        }
        // События 11 пустившему и 13 цели в начале попадания: метки вида снаряда и его модуля;
        // итог — метки попадания.
        let (mid, mkind) = (self.flights[i].m.id, self.flights[i].m.kind);
        let bits = weapon_marks(
            &self.w.rules.shop.guns,
            mkind,
            &mods(self, &self.flights[i].m),
        );
        let from = launcher.filter(|_| a.is_some()).unwrap_or(0);
        let bits = self.event(
            from,
            Fire::new(ON_MISSILE_SHOT2, sref(t), mref(mid), bits as i32),
        ) as u32;
        let bits = self.event(
            t,
            Fire::new(ON_GETTING_MISSILE_HIT, sref(from), mref(mid), bits as i32),
        ) as u32;
        // Обработчик попадания (в частности ExpPhysGun) может взорвать предмет под целью. Попадание не прерывается:
        // разбитая цель гибнет от него ещё раз.
        let Some(f) = self.flights.get(i).map(|f| f.m.clone()) else {
            return (0, false);
        };
        let arms = Arms {
            kind: f.kind,
            min: f.damage.0.min(f.damage.1),
            max: f.damage.1,
            mods: &mods(self, &f),
        };
        let here = a.as_ref().filter(|a| a.star == self.star && !a.hyper);
        let dist = here.map_or(f64::INFINITY, |a| {
            let (p, q) = (self.last_pos(a.id, k), self.last_pos(t, k));
            (p.0 - q.0).hypot(p.1 - q.1)
        });
        let mut rng = ShipRng(self.work.get(&t).map_or(b.ai.rng, |b| b.ai.rng));
        let dmg = self.value_of(a.as_ref(), &arms, &b, (1.0, dist, direct), &mut rng, None);
        let raw = self.raw.get();
        // Без пустившего сканерных меток нет.
        let scan = direct && a.as_ref().is_some_and(|a| self.scan_hit(a, &b, dist));
        let engine = self.engine_ok(t);
        let r = self.take(
            launcher.unwrap_or(0),
            t,
            dmg,
            crate::combat::Marks::of_bits(bits, scan, engine, raw, mid),
            k,
            &mut rng,
        );
        if r.1 {
            // Причина — самая ранняя за день.
            if let Some(b) = self.work.get_mut(&t)
                && b.ai.death_cause == 0
            {
                b.ai.death_cause = crate::aidata::DEATH_MISSILE;
            }
            self.weapon_kill(launcher.unwrap_or(0), "ROCKET");
        }
        r
    }
}

impl Fight<'_> {
    /// Выстрел неракетного орудия по снаряду `id`: при `расстояние² < 1,3 · дальность²` — сбит по тяге стрелка;
    /// площадное энергетическое (59 — вокруг цели во втором радиусе орудия, 63 — вокруг стрелка) проверяет и соседние
    /// снаряды.
    pub(crate) fn fire_missile(&mut self, from: ShipId, gun: &Gun, id: u32, k: usize) {
        let (Some(j), Some(a)) = (self.missile(id), self.firing_position(from, k)) else {
            return;
        };
        let p = self.flights[j].pos();
        let r2 = self.w.rules.balance.combat.range_squared * gun.range * gun.range;
        if self.script_gun.is_none() && (a.0 - p.0).powi(2) + (a.1 - p.1).powi(2) >= r2 {
            return;
        }
        let downed = self.main_downed(from, gun.item, j);
        self.shot_camera(k, from, Some(gun.shot), a, p);
        self.shot_at(from, gun, id, mv_film::TO_MISSILE, k);
        // Снаряды своей серии щадит только круг вокруг стрелка (63).
        let near = gun.radius2 * gun.radius2;
        match gun.shot {
            Shot::Splash if gun.energy => self.area_down(from, gun.item, j, (p, near, false), k),
            Shot::Area if gun.energy => self.area_down(from, gun.item, j, (a, r2, true), k),
            _ => {}
        }
        if downed {
            self.down(j, from, k);
        }
    }

    /// Сбит ли снаряд `j` — основная цель выстрела или `WeaponHit`: тяга и событие 1 стрелку; параметр — исход тяги, итог
    /// ≠ 0 — сбит.
    fn main_downed(&mut self, from: ShipId, weapon: u32, j: usize) -> bool {
        let downed = self.down_roll(from, j);
        let id = self.flights[j].m.id;
        self.event(
            from,
            Fire::new(ON_WEAPON_SHOT, mref(id), iref(weapon), i32::from(downed)),
        ) != 0
    }

    /// Попадание скрипта по снаряду `id`: только сам снаряд, сбитый убирается сразу.
    pub(crate) fn hit_down(&mut self, from: ShipId, weapon: u32, id: u32, k: usize) -> bool {
        let Some(j) = self.missile(id) else {
            return false;
        };
        let downed = self.main_downed(from, weapon, j);
        if downed {
            self.down(j, from, k);
        }
        downed
    }

    fn area_down(
        &mut self,
        from: ShipId,
        weapon: u32,
        main: usize,
        (c, rr, spare): ((f64, f64), f64, bool),
        k: usize,
    ) {
        let series = (self.work.get(&from).and_then(series_of)).filter(|_| spare);
        let mut skip_next = false;
        for j in 0..self.flights.len() {
            if self.flights[j].gone {
                continue;
            }
            // Основная цель ещё жива в списке и поглощает пропуск после удаления.
            if std::mem::take(&mut skip_next) || j == main {
                continue;
            }
            let p = self.flights[j].pos();
            if (p.0 - c.0).powi(2) + (p.1 - c.1).powi(2) > rr {
                continue;
            }
            let kin = series.is_some()
                && self
                    .launcher(j)
                    .and_then(|id| self.now(id))
                    .and_then(series_of)
                    == series;
            if kin {
                continue;
            }
            let roll = i32::from(self.down_roll(from, j));
            let mid = self.flights[j].m.id;
            if self.event(
                from,
                Fire::new(ON_WEAPON_SHOT, mref(mid), iref(weapon), roll),
            ) != 0
            {
                self.down(j, from, k);
                skip_next = true;
            }
        }
    }

    /// Сбит ли снаряд `j` выстрелом `from`: доминатор вида 0 — всегда, без тяги; иначе
    /// `I[1, 100]` стрелка `≤ MissileChanceToBeHit`.
    fn down_roll(&mut self, from: ShipId, j: usize) -> bool {
        let m = &self.flights[j].m;
        let chance = gun_param(self.w, m.kind, &m.name, "MissileChanceToBeHit");
        let Some(s) = self.work.get_mut(&from) else {
            return false;
        };
        if s.look.dominator.is_some_and(|d| d.0 == 0) {
            return true;
        }
        let mut rng = ShipRng(s.ai.rng);
        let roll = rng.int(1, 100);
        s.ai.rng = rng.0;
        f64::from(roll) <= chance
    }
}
