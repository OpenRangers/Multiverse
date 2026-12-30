//! Предсказанный путь корабля и астероида для показа на карте звезды.
//!
//! Путь — не данные мира, а предсказание движения: копия мира проигрывает сутки за сутками план одного корабля: узлы шагов суток, конец суток — положение и приказ после них, планеты звезды
//! сдвигаются по орбите на сутки, номер суток растёт. Другие корабли и ИИ не ходят. Кончается приказ (прилёт, посадка,
//! уход в прыжок или в дыру) или [`PATH_DAYS`] суток.
//!
//! Преследование (свой — «атака с преследованием» до начала суток, `follow_targets`, значок `PathEndAutoBattle`; приказ
//! «следовать» — значок по режиму) — путь до точки
//! подхода: `r = Size / 2 + 20`
//! от цели (на планете — от планеты) со стороны преследователя; точка занята кораблём звезды ближе 30 (сам
//! преследователь и цель — тоже) — поворот вокруг цели по часовой на 90°, до 4 попыток, все заняты — последняя.
//!
//! «Фактические» траектории: посадка и прыжок проигрываются по суткам
//! теми же правилами, что ход, — корабль догоняет планету, путь кончается там, где она будет к посадке; с ним — её
//! дорожка по орбите.
//!
//! Астероид — шаги притяжения `asteroid.rs` с `TimeScale = 1` (200 шагов — сутки звезды игрока), без ударов и
//! возрождения.

use crate::asteroid::Asteroid;
use crate::model::*;
use crate::path::{Motion, Node, Path, dir, dist, dist2, polar};
use crate::plan::{Ctx, End};

/// Предел суток предсказания.
pub const PATH_DAYS: u32 = 30;

/// Предел суток пути посадки на планету: `S = шаги · k`, `k ≤ 50`.
pub const LAND_DAYS: usize = 50;

/// Значок конца пути: `PathEndMove`, `…Landing`, `…JumpHole`, `…FollowNear` / `…Min` /
/// `…Max` (режим преследования 0 / 1 / иначе), `…Kamikaze` (режим 3), `…AutoBattle` — своя отложенная «атака с
/// преследованием» до начала суток.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathEnd {
    #[default]
    Move,
    Landing,
    Hole,
    FollowNear,
    FollowMin,
    FollowMax,
    Kamikaze,
    AutoBattle,
}

/// Предсказанный путь: узлы шагов по порядку, число суток, значок конца.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PredictedPath {
    pub nodes: Vec<(f64, f64)>,
    pub days: u32,
    /// Конец каждых суток — число узлов пути к концу этих суток (граница суток — значок `Bm.PI.Path3`).
    pub day_ends: Vec<usize>,
    pub end: PathEnd,
    /// Планета посадки «фактического» пути: её положения отсюда до посадки, по [`TRACK_STEPS`] на сутки; последнее — где
    /// она будет, когда корабль сядет.
    pub planet: Option<(PlanetId, Vec<(f64, f64)>)>,
}

/// Положений планеты за сутки в дорожке «фактического» пути посадки.
pub const TRACK_STEPS: usize = 20;

/// Значок конца преследования по режиму.
fn follow_end(mode: u32) -> PathEnd {
    match mode {
        0 => PathEnd::FollowNear,
        1 => PathEnd::FollowMin,
        3 => PathEnd::Kamikaze,
        _ => PathEnd::FollowMax,
    }
}

impl World {
    /// Цель и режим преследования корабля `id`: приказ «следовать» — его цель и режим (младший байт состояния);
    /// ожидающая «атака с преследованием» — её цель, режим 1.
    fn pursuit(&self, s: &Ship) -> Option<(ShipId, u32)> {
        if s.order.kind == OrderKind::Follow {
            return Some((s.order.obj, s.order.state & 0xFF));
        }
        self.follow_targets.get(&s.id).map(|t| (*t, 1))
    }

    /// Точка подхода преследования: `r = Size / 2 + 20` без округления; центр —
    /// цель (на планете — планета); угол — от цели на преследователя, а если преследователь ближе 1 к цели —
    /// `Si[0, 259](зерно преследователя · зерно цели)`; попытки `a + k · 90°` (`k = 0…3`, по часовой): точка занята, если
    /// корабль звезды в обычном пространстве (и сам преследователь, и цель) ближе 30 (`d² < 900`); все заняты —
    /// последняя.
    fn approach_point(&self, s: &Ship, t: &Ship) -> (f64, f64) {
        let r = f64::from(self.screen_size(t)) / 2.0 + 20.0;
        let tp = t
            .planet
            .and_then(|p| self.planets.get(&p))
            .map_or((t.x, t.y), |p| p.pos_at(0.0));
        let a = if dist((s.x, s.y), (t.x, t.y)) < 1.0 {
            f64::from(s.seed.wrapping_mul(t.seed) % 260)
        } else {
            dir(tp, (s.x, s.y))
        };
        let taken = |p: (f64, f64)| {
            self.ships.values().any(|o| {
                o.star == s.star
                    && !o.hyper
                    && o.planet.is_none()
                    && o.docked.is_none()
                    && crate::path::dist2((o.x, o.y), p) < 900.0
            })
        };
        let at = |a: f64| {
            let o = polar(a, r);
            (tp.0 + o.0, tp.1 + o.1)
        };
        let mut p = at(a);
        for k in 0..4 {
            p = at(a + 90.0 * f64::from(k));
            if !taken(p) {
                break;
            }
        }
        p
    }

    /// Путь посадки на планету своей звезды для карты: прямой путь в обход
    /// звезды к месту планеты **сейчас** + точка приказа (значок `PathEndLanding` там же, границы суток — каждые
    /// `шаги` узлов); подпись — сутки другого, предсказанного пути: для `k = 1…50` путь достраивается от своего конца к
    /// месту планеты в конце суток `k` + точка приказа, пока в нём не станет `шаги · k` узлов; конец ближе одного шага —
    /// счёт окончен, сутки = `⌈узлов / шаги⌉`. Корабль на деле летит иначе — догоняет планету по суткам (`plan_land`).
    /// Не посадка на объект этой звезды — `None`.
    fn landing_preview(&self, s: &Ship) -> Option<PredictedPath> {
        if s.order.kind != OrderKind::Land {
            return None;
        }
        let (planet, current) = if s.order.obj & OBJ_SHIP_BIT != 0 {
            let target = self
                .ships
                .get(&(s.order.obj & !OBJ_SHIP_BIT))
                .filter(|t| t.star == s.star && !t.hyper)?;
            (None, (target.x, target.y))
        } else {
            let pl = self
                .planets
                .get(&s.order.obj)
                .filter(|p| p.star == s.star)?;
            (Some(pl), pl.pos_at(0.0))
        };
        let star = self.stars.get(&s.star)?;
        let steps = self.steps_of(s.star).max(1);
        let rc = star.safe_radius;
        let off = (s.order.x, s.order.y);
        let at = |t: f64| {
            let p = planet.map_or(current, |pl| pl.pos_at(t));
            (p.0 + off.0, p.1 + off.1)
        };
        let mut mv = Motion::with_turn(&self.rules.balance.propulsion, s.speed, steps);
        mv.max_nodes = steps * LAND_DAYS;
        let mut path = Path::new((s.x, s.y), s.angle, mv);
        path.around(at(0.0), rc);
        let nodes: Vec<(f64, f64)> = path.nodes.iter().map(Node::pt).collect();
        let mut day_ends: Vec<usize> = (1..)
            .map(|k| k * steps)
            .take_while(|&e| e < nodes.len())
            .collect();
        day_ends.push(nodes.len());
        // У станции и у чужого корабля подпись берётся с самого пунктира.
        if planet.is_none() || !s.human {
            if nodes.is_empty() {
                day_ends.clear();
            }
            return Some(PredictedPath {
                days: day_ends.len() as u32,
                day_ends,
                nodes,
                end: PathEnd::Landing,
                planet: None,
            });
        }
        // Подпись — сутки предсказанного пути.
        let mut pred: Vec<Node> = Vec::new();
        if s.speed >= 0.001 {
            for k in 1..=LAND_DAYS {
                let pk = at(k as f64);
                let cap = steps * k;
                if pred.len() < cap {
                    let (p0, h0) = pred.last().map_or(((s.x, s.y), s.angle), |n| (n.pt(), n.h));
                    let mut mv = Motion::with_turn(&self.rules.balance.propulsion, s.speed, steps);
                    mv.max_nodes = cap - pred.len();
                    let mut q = Path::new(p0, h0, mv);
                    q.around(pk, rc);
                    pred.extend(q.nodes);
                }
                let end = pred.last().map_or((s.x, s.y), Node::pt);
                // Порог — скорость на один шаг. Суточная скорость обрывала
                // прогноз на предпоследних сутках (Новые Фивы, Учкундин).
                if dist2(end, pk) < mv.s * mv.s {
                    break;
                }
            }
        }
        Some(PredictedPath {
            // Путь пуст (корабль уже в точке) — ни точек, ни значка, ни подписи.
            days: if nodes.is_empty() {
                0
            } else {
                pred.len().div_ceil(steps) as u32
            },
            day_ends: if nodes.is_empty() {
                Vec::new()
            } else {
                day_ends
            },
            nodes,
            end: PathEnd::Landing,
            planet: None,
        })
    }

    /// Предсказанный путь корабля `id`: в космосе, с приказом полёта, посадки или причаливания,
    /// прыжка, дыры или преследования; иначе `None`. Посадка — `World::landing_preview`. Сутки проигрываются на самом
    /// мире — приказ и место корабля, планеты его звезды, номер суток — и возвращаются на место: копия всего мира на
    /// каждый запрос держала партию.
    pub fn predict_path(&mut self, id: ShipId) -> Option<PredictedPath> {
        self.predict(id, false)
    }

    /// «Фактический» путь: полёт и преследование — как в [`World::predict_path`]; посадка и прыжок — по
    /// суткам, как пойдёт ход, посадка на планету — с её дорожкой ([`PredictedPath::planet`]).
    pub fn predict_actual_path(&mut self, id: ShipId) -> Option<PredictedPath> {
        self.predict(id, true)
    }

    fn predict(&mut self, id: ShipId, actual: bool) -> Option<PredictedPath> {
        let s = self.ships.get(&id)?;
        if s.hyper
            || s.planet.is_some()
            || s.docked.is_some()
            || (s.is_fixed() && s.order.kind == OrderKind::None)
        {
            return None;
        }
        if !actual
            && self.pursuit(s).is_none()
            && let Some(p) = self.landing_preview(s)
        {
            return Some(p);
        }
        let mut out = PredictedPath::default();
        let mut fly = None;
        if let Some((t, mode)) = self.pursuit(s) {
            let tg = self
                .ships
                .get(&t)
                .filter(|x| x.star == s.star && !x.hyper)?;
            let (x, y) = self.approach_point(s, tg);
            out.end = if s.order.kind == OrderKind::Follow {
                follow_end(mode)
            } else {
                PathEnd::AutoBattle
            };
            fly = Some(Order {
                kind: OrderKind::Fly,
                state: 0,
                obj: 0,
                x,
                y,
            });
        } else {
            out.end = match s.order.kind {
                OrderKind::Land => PathEnd::Landing,
                OrderKind::Hole => PathEnd::Hole,
                OrderKind::Fly | OrderKind::Jump => PathEnd::Move,
                _ => return None,
            };
        }
        // Прыжок: путь приказа по правилу первых суток, целиком и один раз. У края карты при годном курсе —
        // разворот и узлы ухода; внутри круга, дальше 5° и при негодном курсе — весь путь до точки приказа (отправления
        // или выравнивания), без проверок ухода в следующие сутки.
        let jump = !actual && self.pursuit(s).is_none() && s.order.kind == OrderKind::Jump;
        // Планета посадки и её положения; без посадки за отведённые сутки показывать её негде.
        let track = (actual && out.end == PathEnd::Landing && s.order.obj & OBJ_SHIP_BIT == 0)
            .then(|| (s.order.obj, Vec::new()));
        let (saved, day) = (s.clone(), self.day);
        let orbits: Vec<(PlanetId, f64)> = (self.stars.get(&s.star)?.planets.iter())
            .filter_map(|p| Some((*p, self.planets.get(p)?.orbit_angle)))
            .collect();
        if let (Some(o), Some(m)) = (fly, self.ships.get_mut(&id)) {
            m.order = o;
        }
        let done = self.predict_days(id, &mut out, jump, track);
        self.day = day;
        for (p, angle) in orbits {
            if let Some(p) = self.planets.get_mut(&p) {
                p.orbit_angle = angle;
            }
        }
        if let Some(m) = self.ships.get_mut(&id) {
            *m = saved;
        }
        done.map(|()| out)
    }

    /// Сутки предсказания на самом мире: место, курс и приказ корабля, планеты звезды и номер суток меняются.
    fn predict_days(
        &mut self,
        id: ShipId,
        out: &mut PredictedPath,
        mut jump: bool,
        mut track: Option<(PlanetId, Vec<(f64, f64)>)>,
    ) -> Option<()> {
        let w = self;
        let limit = if track.is_some() {
            LAND_DAYS as u32
        } else {
            PATH_DAYS
        };
        for _ in 0..limit {
            let star_id = w.ships.get(&id)?.star;
            let steps = w.steps_of(star_id);
            let plan_of = |w: &World| {
                let star = w.stars.get(&star_id)?;
                let ctx = Ctx {
                    star,
                    steps,
                    day: w.day,
                    has_player: steps == crate::sim::STEPS_PLAYER_STAR,
                };
                w.plan_ship(id, &ctx)
            };
            let mut plan = plan_of(w)?;
            if std::mem::take(&mut jump)
                && plan.order.kind == OrderKind::Jump
                && !matches!(plan.end, End::Depart { .. })
            {
                if let Some(m) = w.ships.get_mut(&id) {
                    m.order = Order {
                        kind: OrderKind::Fly,
                        state: 0,
                        obj: 0,
                        x: plan.order.x,
                        y: plan.order.y,
                    };
                }
                plan = plan_of(w)?;
            }
            let moving = matches!(plan.end, End::Move);
            let take = if moving { plan.stop } else { plan.nodes.len() };
            out.nodes.extend(
                plan.nodes[..take.min(plan.nodes.len())]
                    .iter()
                    .map(|n| n.pt()),
            );
            out.days += 1;
            out.day_ends.push(out.nodes.len());
            if let Some((pid, at)) = &mut track
                && let Some(p) = w.planets.get(pid)
            {
                let from = usize::from(!at.is_empty());
                let day = from..=TRACK_STEPS;
                at.extend(day.map(|k| p.pos_at(k as f64 / TRACK_STEPS as f64)));
            }
            if let End::Land(_) = plan.end {
                out.planet = track.take();
            }
            if !moving || plan.stop == 0 {
                break;
            }
            let f = plan.finish();
            if let Some(m) = w.ships.get_mut(&id) {
                (m.x, m.y, m.angle) = (f.x, f.y, f.h);
                m.order = plan.order;
            }
            let planets: Vec<PlanetId> = w.stars[&star_id].planets.clone();
            for pid in planets {
                if let Some(p) = w.planets.get_mut(&pid) {
                    p.orbit_angle = (p.orbit_angle + p.orbit_speed).rem_euclid(360.0);
                }
            }
            w.day += 1;
        }
        Some(())
    }

    /// Астероид `id` звезды `star`.
    fn asteroid(&self, star: StarId, id: u32) -> Option<&Asteroid> {
        self.stars.get(&star)?.asteroids.iter().find(|a| a.id == id)
    }

    /// `n` предсказанных положений астероида: шаги
    /// притяжения с `TimeScale = 1`, без ударов и возрождения.
    pub fn asteroid_path(&self, star: StarId, id: u32, n: usize) -> Option<Vec<(f64, f64)>> {
        let mut a = self.asteroid(star, id)?.clone();
        Some(
            (0..n)
                .map(|_| {
                    a.step(1.0);
                    a.pos()
                })
                .collect(),
        )
    }

    /// Карточка астероида в радаре: имя `Asteroid.Name` (`<Number>` — id), текст `Asteroid.Text`
    /// (`<Count>` — минералы, `<Speed>` — `Round(√(vx² + vy²) · 200 · 19968 · 6·10⁻⁹)`), подстановки жёлтым; скорость и
    /// число минералов.
    pub fn asteroid_card(&self, star: StarId, id: u32) -> Option<(String, String, i32, i32)> {
        let a = self.asteroid(star, id)?;
        let y = crate::talk::yellow;
        let speed = (f64::from(a.vx).hypot(f64::from(a.vy)) * 200.0 * 19_968.0 * 6e-9)
            .round_ties_even() as i32;
        let name = self
            .lines("Asteroid.Name")
            .replace("<Number>", &y(&id.to_string()));
        let text = self
            .lines("Asteroid.Text")
            .replace("<Count>", &y(&a.minerals.to_string()))
            .replace("<Speed>", &y(&speed.to_string()));
        Some((name, text, speed, a.minerals))
    }
}
