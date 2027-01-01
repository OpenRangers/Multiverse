use crate::battle::{Battle, Effect, Input, SHIP_BLAST_TICKS};
use crate::fmath::DetMath;
use crate::sphere::{Pos, norm};

/// Точка сферы под заданной экранной точкой. Обратное преобразование к Camera::project.
fn on_sphere(cam: &crate::view::Camera, x: f64, y: f64) -> Option<(f64, f64)> {
    use crate::sphere::{from_xyz, rad, to_xyz};
    let focal = cam.width / rad(crate::view::HALF_FOV).dtan();
    let (sin, cos) = rad(cam.at.course).dsin_cos();
    let dx = (cos * x - sin * y) / focal;
    let dy = (sin * x + cos * y) / focal;
    let radial = to_xyz(cam.at.lon, cam.at.polar, 1.0);
    let right = to_xyz(cam.at.lon + 90.0, 90.0, 1.0);
    let vertical = to_xyz(cam.at.lon, cam.at.polar + 90.0, 1.0);
    let c = cam.dist * cam.dist - cam.radius * cam.radius;
    let disc = cam.dist * cam.dist - (1.0 + dx * dx + dy * dy) * c;
    if disc < 0.0 {
        return None;
    }
    let depth = c / (cam.dist + disc.sqrt());
    Some(from_xyz(std::array::from_fn(|i| {
        radial[i] * (cam.dist - depth) + depth * (dx * right[i] + dy * vertical[i])
    })))
}

/// Направления частей на экране.
pub const PART_DIRS: [f64; 4] = [0.0, 240.0, 120.0, 270.0];
/// Скорость части в начале, она же предел; шаг камеры вида 4 за такт, «дошла».
const PART_SPEED: f64 = 10.0;
const CAM_STEP: f64 = 28.0;
pub const CAM_NEAR: f64 = 5.0;
/// Точка экрана от левого верхнего угла окна, куда камера вида 4 ставит Келлера.
const TALK_POINT: (f64, f64) = (250.0, 300.0);
/// Окно, по которому расчёт боя считает эту камеру: у всех копий одно. Свою камеру клиент ведёт по своему окну и по
/// своим часам: дорога до цели у неё другая, а такты сервера на время разговора стоят.
const TALK_WINDOW: (f64, f64) = (1280.0, 720.0);
/// Камера не сошлась за столько тактов — разговор всё равно открывается (бой не должен встать).
pub const CAM_TICKS: u32 = 500;

/// Такт камеры вида 4: берутся точки шара под центром экрана и под [`TALK_POINT`], цель — точка Келлера,
/// перенесённая на дугу между ними; точка наблюдения `obs` сдвигается к цели до 28, поворот кадра := 0. `dist` —
/// расстояние камеры, `size` — окно. Итог — сколько оставалось до цели перед сдвигом.
pub fn keller_camera(obs: &mut Pos, keller: Pos, dist: f64, radius: f64, size: (f64, f64)) -> f64 {
    let cam = crate::view::Camera {
        at: *obs,
        dist,
        radius,
        width: size.0,
    };
    let centre = on_sphere(&cam, 0.0, 0.0);
    let left = on_sphere(
        &cam,
        TALK_POINT.0 - size.0 / 2.0,
        TALK_POINT.1 - size.1 / 2.0,
    );
    // Точка окна мимо шара — Келлер в центре.
    let goal = match (centre, left) {
        (Some(c), Some((lon, polar))) => {
            let from = Pos {
                lon,
                polar,
                course: 0.0,
            };
            let (arc, az) = from.toward(c.0, c.1, radius);
            Pos {
                course: norm(az),
                ..keller
            }
            .moved(arc, radius)
        }
        _ => keller,
    };
    let (d, a) = obs.toward(goal.lon, goal.polar, radius);
    if d > 0.0 {
        let m = Pos {
            course: norm(obs.course + a),
            ..*obs
        }
        .moved(d.min(CAM_STEP), radius);
        (obs.lon, obs.polar) = (m.lon, m.polar);
    }
    obs.course = 0.0;
    d
}

/// Фаза Келлера.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Бьётся.
    #[default]
    Fight,
    /// Анимация распада (с `from`).
    Anim,
    /// Части разлетелись (счётчик распада).
    Parts,
    /// Анимация ухода (с `from`).
    Out,
    /// Удалён.
    Gone,
}

/// Состояние Келлера в бою.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KellerFight {
    /// Объект Келлера.
    pub id: u32,
    /// Кадров анимаций Келлера, части и ухода (из данных — одинаково у сервера и клиентов).
    pub frames: u32,
    pub part_frames: u32,
    pub out_frames: u32,
    /// «Уходит»: день ухода ≠ 0 (`KellerLeave`).
    pub leaving: bool,
    pub phase: Phase,
    /// Начало анимации распада или ухода (часы боя).
    pub from: u32,
    /// Счётчик распада.
    pub decay: u32,
    /// Точка распада и части: точка и курс от точки распада.
    pub center: Pos,
    pub parts: Vec<(Pos, f64)>,
    /// Скорость частей (у всех одна) и путь от точки распада.
    pub part_speed: f64,
    pub part_path: f64,
    pub max_dist: f64,
    /// «Добить» — из разговора.
    pub kill: bool,
    /// Келлер добит.
    pub killed: bool,
    /// Камера дошла — ждём итога разговора; разговор в этом распаде был.
    pub talk_wait: bool,
    pub talked: bool,
    /// Тактов едет камера вида 4.
    pub cam_ticks: u32,
}

/// Скорость части после шага движения с трением, тяга 0.
fn part_slows(speed: f64) -> f64 {
    let s = speed.min(PART_SPEED);
    (s - crate::sphere::remap(s, 0.0, PART_SPEED, 0.007, 0.18)).max(0.0)
}

/// Направление движения отдельно от поля курса картинки (части не поворачивают).
fn part_direction(
    cam: &crate::view::Camera,
    screen: Option<(f64, f64)>,
    dir: f64,
    random: f64,
) -> (f64, f64) {
    let fallback = (dir, random);
    let Some((x, y)) = screen else {
        return fallback;
    };
    let Some((lon, polar)) = on_sphere(cam, x, y) else {
        return fallback;
    };
    let (sin, cos) = crate::sphere::rad(dir).dsin_cos();
    let Some((tx, ty)) = on_sphere(
        cam,
        x + (100. * sin).round_ties_even(),
        y - (100. * cos).round_ties_even(),
    ) else {
        return fallback;
    };
    let course = norm(
        Pos {
            lon,
            polar,
            course: 0.,
        }
        .toward(tx, ty, cam.radius)
        .1,
    );
    (course, crate::sphere::rad(course))
}

impl KellerFight {
    pub fn new(id: u32, frames: [u32; 3], leaving: bool) -> Self {
        Self {
            id,
            frames: frames[0].max(1),
            part_frames: frames[1].max(1),
            out_frames: frames[2].max(1),
            leaving,
            ..Self::default()
        }
    }

    /// Кадр части при счётчике `decay`.
    pub fn part_frame(&self) -> u32 {
        let half = f64::from(self.part_frames / 2);
        let f = (half * f64::from(self.decay) / 150.0).round_ties_even() as u32;
        f.min(self.part_frames - 1)
    }

    /// Кадр анимации распада или ухода на часах `clock`.
    pub fn anim_frame(&self, clock: u32) -> u32 {
        let t = clock.saturating_sub(self.from);
        match self.phase {
            Phase::Out => (t * 2 / 5).min(self.out_frames - 1),
            _ => t % self.frames,
        }
    }

    /// Келлер скрыт с экрана (его рисует анимация или части).
    pub fn hidden(&self) -> bool {
        self.phase != Phase::Fight
    }
}

impl Battle {
    fn player_alive(&self) -> bool {
        self.obj(self.player).is_some_and(|o| o.hp > 0)
            || self
                .pilots
                .iter()
                .any(|p| self.obj(p.ship).is_some_and(|o| o.hp > 0))
    }

    /// Урон по объекту `i` не проходит: это Келлер, и он уходит, распадается или игрок мёртв.
    pub(crate) fn keller_immune(&self, i: usize) -> bool {
        self.keller.as_ref().is_some_and(|k| {
            k.id == self.objs[i].id
                && (k.leaving || k.phase != Phase::Fight || !self.player_alive())
        })
    }

    pub(crate) fn keller_decay_start(&mut self, i: usize) -> bool {
        let id = self.objs[i].id;
        if !self.player_alive()
            || !self
                .keller
                .as_ref()
                .is_some_and(|k| k.id == id && k.phase == Phase::Fight)
        {
            return false;
        }
        let (clock, tick) = (self.clock, self.tick);
        let o = &mut self.objs[i];
        o.thrust = 0.0;
        o.turn_in = 0.0;
        o.vel = [0.0, 0.0];
        if let Some(s) = o.ship_mut() {
            s.died = Some(tick);
            s.ai_on = false;
        }
        let k = self.keller.as_mut().expect("проверено");
        k.phase = Phase::Anim;
        k.from = clock;
        true
    }

    /// Вид 4: камера едет к Келлеру, затем ждёт итога разговора. `true` — такт ушёл на это.
    pub(crate) fn keller_hold(&mut self, input: &Input) -> bool {
        if self.view != 4 {
            return false;
        }
        let Some(k) = self.keller.as_ref() else {
            self.view = 0;
            return false;
        };
        if k.talk_wait {
            if let Some((kill, leave)) = input.keller {
                let t = self.tick;
                let k = self.keller.as_mut().expect("есть");
                k.kill = kill;
                k.leaving |= leave;
                k.talk_wait = false;
                k.talked = true;
                self.view = 0;
                self.last_input = t;
            }
            return true;
        }
        let left = keller_camera(&mut self.obs, k.center, self.cam, self.r, TALK_WINDOW);
        let k = self.keller.as_mut().expect("есть");
        k.cam_ticks += 1;
        k.talk_wait = left < CAM_NEAR || k.cam_ticks >= CAM_TICKS;
        true
    }

    /// Такт Келлера (вид 0, не пауза): анимация, части, счётчик, итог распада, уход.
    pub(crate) fn keller_step(&mut self) {
        let Some(mut k) = self.keller.clone() else {
            return;
        };
        let alive = self.player_alive();
        let clock = self.clock;
        let r = self.r;
        let at = self.obj(k.id).map(|o| o.pos);
        match k.phase {
            Phase::Anim if clock >= k.from + 2 * k.frames => {
                let Some(c) = at else {
                    return;
                };
                k.center = c;
                // Первый шаг — сразу при появлении.
                k.part_speed = part_slows(PART_SPEED);
                k.part_path = k.part_speed;
                let camera = self.camera();
                let screen = camera.project(self.xyz(c));
                k.parts = PART_DIRS
                    .iter()
                    .map(|&dir| {
                        let random = f64::from(self.sys.int(0, 359));
                        let (heading, course) = part_direction(
                            &camera,
                            screen.as_ref().map(|p| (p.x, p.y)),
                            dir,
                            random,
                        );
                        let mut at = Pos {
                            course: heading,
                            ..c
                        }
                        .moved(k.part_path, r);
                        at.course = course;
                        (at, heading)
                    })
                    .collect();
                k.decay = 0;
                k.kill = false;
                // Разговор — при каждом распаде: он кончился без «добить» и «уходит» — будет снова.
                k.talked = false;
                k.talk_wait = false;
                k.cam_ticks = 0;
                k.max_dist = 0.0;
                k.phase = Phase::Parts;
            }
            Phase::Parts => {
                k.decay += 1;
                let c = k.center;
                if k.decay < 150 {
                    // Часть летит по своему курсу от точки распада и тормозит.
                    k.part_speed = part_slows(k.part_speed);
                    k.part_path += k.part_speed;
                    let d = k.part_path;
                    for p in &mut k.parts {
                        let at = Pos { course: p.1, ..c }.moved(d, r);
                        p.0 = Pos {
                            course: p.0.course,
                            ..at
                        };
                    }
                    let far = k
                        .parts
                        .iter()
                        .map(|p| self.dist(c, p.0))
                        .fold(0.0, f64::max);
                    k.max_dist = k.max_dist.max(far);
                }
                if k.decay == 51 && alive && !k.talked {
                    self.view = 4;
                    // В бою нескольких игроков камера у каждого своя: считаем дорогу от корабля владельца.
                    if self.multi.is_some()
                        && let Some(p) = self.obj(self.player).map(|o| o.pos)
                    {
                        (self.obs.lon, self.obs.polar) = (p.lon, p.polar);
                    }
                }
                if k.decay > 150 {
                    if k.kill && alive {
                        // Части взрываются, как корабли: только перед горизонтом.
                        for p in &k.parts {
                            if !self.seen(p.0) {
                                continue;
                            }
                            self.effects.push(Effect {
                                pos: p.0,
                                image: "Bm.Weapon.Expl0".into(),
                                start: clock,
                                ticks: SHIP_BLAST_TICKS[0],
                                shift: (0.0, 0.0),
                                ship: 0,
                            });
                        }
                        k.parts.clear();
                        k.killed = true;
                        k.phase = Phase::Gone;
                        if let Some(i) = self.index_of(k.id) {
                            self.objs[i].removed = true;
                        }
                    } else if k.decay >= 300 {
                        k.parts.clear();
                        if let Some(i) = self.index_of(k.id) {
                            let o = &mut self.objs[i];
                            o.hp = o.hp_max;
                            if let Some(s) = o.ship_mut() {
                                s.died = None;
                                s.ai_on = !k.leaving;
                            }
                            if k.leaving {
                                o.solid = false;
                                o.walls = false;
                                o.gravity = false;
                            }
                        }
                        if k.leaving {
                            k.phase = Phase::Out;
                            k.from = clock;
                        } else {
                            k.phase = Phase::Fight;
                        }
                    } else {
                        // Обратно: расстояние от точки распада — доля наибольшего, по своему курсу.
                        let back = 1.0 - f64::from(k.decay - 150) / 150.0;
                        for p in &mut k.parts {
                            p.0 = Pos { course: p.1, ..c }.moved(back * k.max_dist, r);
                        }
                    }
                }
            }
            Phase::Out
                if clock.saturating_sub(k.from)
                    >= crate::shots::ticks(k.out_frames.saturating_mul(50)) =>
            {
                k.phase = Phase::Gone;
                if let Some(i) = self.index_of(k.id) {
                    self.objs[i].removed = true;
                }
            }
            Phase::Out => {
                if let Some(i) = self.index_of(k.id) {
                    let o = &mut self.objs[i];
                    o.thrust = 0.0;
                    o.turn_in = 0.0;
                    o.vel = [0.0, 0.0];
                }
            }
            _ => {}
        }
        self.keller = Some(k);
    }
}
