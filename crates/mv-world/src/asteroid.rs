use crate::ai::rng::ShipRng;
use mv_film::{AsteroidTrack, FRAMES, PointKey};
use serde::{Deserialize, Serialize};

/// Множитель «физическая единица → единица системы».
pub const SCALE: f64 = 6e-9;
/// Гравитационная постоянная игры.
const G: f64 = 6.672_041_391_597_716e-11;
/// Масса звезды: `2·10³⁰` минус потеря младших разрядов `f32` в игре.
const M_STAR: f64 = 2e30 - 137_438_953_472.0;
/// Секунд игрового времени в одном шаге при `TimeScale = 1`.
const STEP_SECONDS: f64 = 19_968.0;
/// Ближе этого (квадрат расстояния до звезды, единицы системы) сила не растёт.
const MIN_D2: f64 = 10_000.0;
/// Масса возрождённого астероида.
const SPAWN_MASS: f32 = 1e6;
/// Ключевая точка пути — раз в столько кадров (при самом близком пролёте изгиб пути за 10 кадров ≈ 1 единица).
const KEY_EVERY: u32 = 10;
/// Удары проверяются на шагах `k`, кратных этому числу.
pub const CHECK_EVERY: usize = 4;
/// Доля радиуса звезды, внутри которой астероид гибнет в звезде.
const STAR_CORE: f64 = 0.7;
#[allow(clippy::approx_constant)]
const RAD: f64 = 3.141_592_6 / 180.0;
/// Первое слагаемое отступа точки возрождения от края карты.
const RIM_FIRST: f64 = 800.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asteroid {
    pub id: u32,
    /// Картинка (`Asteroid.Blue12`).
    pub graph: String,
    pub px: f32,
    pub py: f32,
    pub vx: f32,
    pub vy: f32,
    pub mass: f32,
    pub minerals: i32,
    /// Мировая точка возрождённого астероида до его первого шага притяжения: игра
    /// держит её как есть, а не как `физическая · 6·10⁻⁹`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<(f64, f64)>,
}

/// Округление до `f32` (запись в переменную `Single`) с возвратом в `f64`.
fn s(x: f64) -> f64 {
    f64::from(x as f32)
}

/// Мировая точка по физической координате: `f32(p · 6·10⁻⁹)`.
fn world(p: f32) -> f64 {
    s(f64::from(p) * SCALE)
}

impl Asteroid {
    /// Точка в системе (звезда в `(0, 0)`).
    pub fn pos(&self) -> (f64, f64) {
        self.world.unwrap_or((world(self.px), world(self.py)))
    }

    /// Один шаг притяжения звезды; `time_scale` = `200 / число_шагов_дня`.
    ///
    /// Масса астероида в ускорении сокращается (`a = G·m·M / r² / m`), но не в округлениях, поэтому берётся настоящая
    /// (нулевая масса записи — как `1·10⁶`, чтобы не делить на ноль).
    pub fn step(&mut self, time_scale: f32) {
        let m = if self.mass > 0.0 {
            f64::from(self.mass)
        } else {
            f64::from(SPAWN_MASS)
        };
        let (wx, wy) = self.pos();
        let d2 = s(s(wx * wx) + s(wy * wy));
        // Обратное расстояние считается до поправки d²; в самой звезде направления нет.
        let u = if d2 > 0.0 { s(1.0 / s(d2.sqrt())) } else { 0.0 };
        let den = s(d2.max(MIN_D2) * (1.0 / (SCALE * SCALE)));
        let force = s(s(s(G * m) * M_STAR) / den);
        let mu = s(1.0 / m);
        let t = f64::from(time_scale);
        let speed = |v: f32, w: f64| {
            let a = s(s(s(-w * u) * force) * mu);
            s(s(s(a * t) * STEP_SECONDS) + f64::from(v))
        };
        let (vx, vy) = (speed(self.vx, wx), speed(self.vy, wy));
        self.vx = vx as f32;
        self.vy = vy as f32;
        self.px = s(s(s(vx * t) * STEP_SECONDS) + f64::from(self.px)) as f32;
        self.py = s(s(s(vy * t) * STEP_SECONDS) + f64::from(self.py)) as f32;
        self.world = None;
    }

    /// Возрождение: тяги генератора звезды — угол,
    /// радиус [, поправка радиуса], скорость, разброс угла, знак, минералы.
    pub fn respawn(&mut self, rng: &mut ShipRng, diameter: f64) {
        self.respawn_with(&Default::default(), rng, diameter)
    }
    pub(crate) fn respawn_with(
        &mut self,
        cfg: &crate::balance::Debris,
        rng: &mut ShipRng,
        diameter: f64,
    ) {
        // Перевод игры градусов в радианы: при `h > 180` — `r24(h − 360)`, затем `r24(K₂·h)`,
        // `K₂ = 3,1415926/180`.
        let rad = |deg: i32| {
            let h = f64::from(deg);
            let h = if h > 180.0 { s(h - 360.0) } else { h };
            s(RAD * h)
        };
        let phi = rad(rng.int(0, 360));
        // `R = r24(r24(r24(D/2) + 800) + 2000)`, затем `r24(I[0, 1000] + R)`; за диаметром (строго) — `D − 50 − I[0, 100]`.
        let base = s(s(s(diameter / 2.0) + RIM_FIRST) + (cfg.offset - RIM_FIRST));
        let mut radius = s(f64::from(rng.int(0, cfg.spread)) + base);
        if radius > diameter {
            radius = diameter - cfg.edge - f64::from(rng.int(0, cfg.edge_spread));
        }
        let speed = cfg.speed + f64::from(rng.int(0, cfg.random));
        let (x, y) = (s(phi.sin() * radius), s(-phi.cos() * radius));
        // Направление на звезду — в соглашении курса игры; разброс `±рад(25 + δ)`.
        let psi = s((-x).atan2(y));
        let turn = rad(cfg.angle + rng.int(-cfg.turn, cfg.turn));
        let sign = if rng.int(0, 1) == 1 { 1.0 } else { -1.0 };
        let theta = s(s(sign * turn) + psi);
        let minerals = rng.int(cfg.mineral_min, cfg.mineral_max);
        self.px = s(x / SCALE) as f32;
        self.py = s(y / SCALE) as f32;
        self.vx = s(theta.sin() * speed) as f32;
        self.vy = s(-theta.cos() * speed) as f32;
        self.world = Some((x, y));
        self.mass = cfg.spawn_mass;
        self.minerals = minerals;
    }
}

/// Круг планеты на орбите: положение в доле дня `t` — `(r·sin a, −r·cos a)`, `a = angle0 + speed·t` градусов.
#[derive(Clone, Copy, Debug)]
pub struct PlanetCircle {
    pub id: u32,
    pub orbit_r: f64,
    pub angle0: f64,
    pub speed: f64,
    /// Радиус графики.
    pub radius: f64,
}

impl PlanetCircle {
    pub fn at(&self, t: f64) -> (f64, f64) {
        let a = (self.angle0 + self.speed * t).to_radians();
        (self.orbit_r * a.sin(), -self.orbit_r * a.cos())
    }
}

/// Условия дня одной звезды для астероидов.
#[derive(Clone, Debug)]
pub struct DayEnv {
    /// Число шагов дня (200 или 50).
    pub steps: usize,
    /// Запомненный диаметр карты системы.
    pub diameter: f64,
    /// Радиус звезды: внутри `0,7` его астероид гибнет в звезде.
    pub sys_radius: f64,
    /// Планеты по порядку списка звезды.
    pub planets: Vec<PlanetCircle>,
}

/// Во что ударился астероид на шаге проверки; удар о корабль ищет бой.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Impact {
    Star,
    /// Номер планеты в [`DayEnv::planets`] и её точка на шаге.
    Planet(usize, (f64, f64)),
}

/// Запись пути одного астероида: ключевые точки через [`KEY_EVERY`] кадров и скачки возрождения.
struct Recorder {
    keys: Vec<PointKey>,
    every: usize,
    frames_per_step: f64,
}

impl Recorder {
    fn new(steps: usize) -> Recorder {
        let fps = f64::from(FRAMES - 1) / steps as f64;
        Recorder {
            keys: Vec::new(),
            every: ((f64::from(KEY_EVERY) / fps).ceil() as usize).max(1),
            frames_per_step: fps,
        }
    }

    fn frame(&self, i: usize) -> u16 {
        (i as f64 * self.frames_per_step).round() as u16
    }

    fn put(&mut self, frame: u16, p: (f64, f64)) {
        let k = PointKey {
            frame,
            x: p.0 as f32,
            y: p.1 as f32,
        };
        match self.keys.last_mut() {
            Some(last) if last.frame == frame => *last = k,
            _ => self.keys.push(k),
        }
    }

    /// Обычная точка после `i` шагов — по расписанию (или последняя).
    fn sample(&mut self, i: usize, last: usize, p: (f64, f64)) {
        if i.is_multiple_of(self.every) || i == last {
            self.put(self.frame(i), p);
        }
    }

    fn jump(&mut self, i: usize, old: (f64, f64), new: (f64, f64)) {
        let f = self.frame(i);
        if f == 0 {
            self.keys.clear();
        } else if self.keys.last().is_some_and(|k| k.frame + 1 < f) {
            self.put(f - 1, old);
        }
        self.put(f, new);
    }
}

/// День астероидов одной звезды по шагам: бой ведёт его внутри своих шагов —
/// проверка ударов (п. 2 шага), выстрелы (п. 3), сдвиг по орбите (п. 4). Генератор — генератор звезды.
pub struct RockDay {
    forecast: Vec<Orbit>,
    pub(crate) params: crate::balance::Debris,
    pub(crate) star_core: f64,
    pub list: Vec<Asteroid>,
    rec: Vec<Recorder>,
    pub rng: ShipRng,
    pub env: DayEnv,
}

/// На свободном участке траектории нет тяг генератора и обращений к миру.
/// Сохраняем ровно четыре значения Single после каждого шага. Плёнка,
/// столкновения и возрождения обрабатываются по порядку боевых событий.
pub(crate) struct Orbit {
    start: Asteroid,
    path: Vec<[f32; 4]>,
}

impl Orbit {
    pub(crate) fn predict(a: &Asteroid, steps: usize) -> Self {
        let mut copy = a.clone();
        let scale = 200.0 / steps as f32;
        let path = (0..steps)
            .map(|_| {
                copy.step(scale);
                [copy.px, copy.py, copy.vx, copy.vy]
            })
            .collect();
        Self {
            start: a.clone(),
            path,
        }
    }

    fn accepts(&self, a: &Asteroid, steps: usize) -> bool {
        let b = &self.start;
        self.path.len() == steps
            && a.id == b.id
            && [a.px, a.py, a.vx, a.vy, a.mass].map(f32::to_bits)
                == [b.px, b.py, b.vx, b.vy, b.mass].map(f32::to_bits)
            && a.world.map(|(x, y)| (x.to_bits(), y.to_bits()))
                == b.world.map(|(x, y)| (x.to_bits(), y.to_bits()))
    }
}

impl RockDay {
    pub(crate) fn accept(&mut self, mut paths: Vec<Orbit>) {
        // К моменту хода могли измениться состав, начальные точки или число
        // шагов. Несовпавший путь пересчитываем обычным шагом.
        for (a, track) in self.list.iter().zip(&mut paths) {
            if !track.accepts(a, self.env.steps) {
                track.path.clear();
            }
        }
        self.forecast = paths;
    }

    pub fn new(list: Vec<Asteroid>, rng: ShipRng, env: DayEnv) -> RockDay {
        let rec = list.iter().map(|_| Recorder::new(env.steps)).collect();
        RockDay {
            forecast: Vec::new(),
            params: Default::default(),
            star_core: STAR_CORE,
            list,
            rec,
            rng,
            env,
        }
    }

    /// Номер астероида в списке по его id.
    pub fn index(&self, id: u32) -> Option<usize> {
        self.list.iter().position(|a| a.id == id)
    }

    pub fn pos(&self, i: usize) -> (f64, f64) {
        self.list.get(i).map_or((0.0, 0.0), Asteroid::pos)
    }

    /// Начало суток звезды: вылетевшие за диаметр системы возрождаются (в звезде без игрока; в звезде игрока
    /// — в конце, [`RockDay::finish`]); первые точки плёнки. Возвращает возрождённые: id и прежняя точка.
    pub fn begin(&mut self) -> Vec<(u32, (f64, f64))> {
        self.begin_star(self.env.steps == 200)
    }

    pub(crate) fn begin_star(&mut self, prepared: bool) -> Vec<(u32, (f64, f64))> {
        let mut out = Vec::new();
        for i in 0..self.list.len() {
            let p = self.pos(i);
            if !prepared && outside(p, self.env.diameter) {
                out.push((self.list[i].id, p));
                self.list[i].respawn_with(&self.params, &mut self.rng, self.env.diameter);
            }
            let q = self.pos(i);
            self.rec[i].put(0, q);
        }
        out
    }

    /// Удар о звезду или планету на шаге `k`: у звезды — `x² + y² < (0,7 · R)²`; иначе первая по списку
    /// планета, у которой `радиус графики² ≥ расстояние²` (её точка на шаге `k`).
    pub fn impact(&self, i: usize, k: usize) -> Option<Impact> {
        let (x, y) = self.pos(i);
        let core = self.star_core * self.env.sys_radius;
        if x * x + y * y < core * core {
            return Some(Impact::Star);
        }
        let t = k as f64 / self.env.steps as f64;
        self.env.planets.iter().enumerate().find_map(|(n, c)| {
            let p = c.at(t);
            let d2 = (x - p.0).powi(2) + (y - p.1).powi(2);
            (c.radius * c.radius >= d2).then_some(Impact::Planet(n, p))
        })
    }

    /// Возродить астероид `i` на шаге `k`; в плёнке — скачок. Возвращает прежнюю
    /// точку.
    pub fn respawn(&mut self, i: usize, k: usize) -> (f64, f64) {
        let old = self.pos(i);
        if let Some(o) = self.forecast.get_mut(i) {
            o.path.clear();
        }
        if let Some(a) = self.list.get_mut(i) {
            a.respawn_with(&self.params, &mut self.rng, self.env.diameter);
        }
        let new = self.pos(i);
        if let Some(r) = self.rec.get_mut(i) {
            r.jump(k, old, new);
        }
        old
    }

    /// Скрипт уже разыграл возрождение и обновил генератор. Здесь
    /// отмечаем скачок для плёнки и отменяем предсказание прежней орбиты.
    pub(crate) fn script_jumps(&mut self, k: usize, before: &[(f64, f64)]) {
        for (i, (&old, a)) in before.iter().zip(&self.list).enumerate() {
            if let Some(new) = a.world
                && new != old
            {
                if let Some(o) = self.forecast.get_mut(i) {
                    o.path.clear();
                }
                self.rec[i].jump(k, old, new);
            }
        }
    }

    /// Пункт 4 шага `k`: все астероиды сдвигаются по орбите.
    pub fn advance(&mut self, k: usize) {
        let time_scale = 200.0 / self.env.steps as f32;
        let last = self.env.steps;
        for (i, (a, r)) in self.list.iter_mut().zip(self.rec.iter_mut()).enumerate() {
            if let Some([x, y, vx, vy]) = self.forecast.get(i).and_then(|o| o.path.get(k)).copied()
            {
                a.px = x;
                a.py = y;
                a.vx = vx;
                a.vy = vy;
                a.world = None;
            } else {
                a.step(time_scale);
            }
            r.sample(k + 1, last, a.pos());
        }
    }

    /// Конец суток: в звезде игрока (200 шагов) — проверка вылета за диаметр после последнего шага. Возвращает
    /// возрождённые (id и прежняя точка), астероиды, пути для плёнки и генератор.
    #[allow(clippy::type_complexity)]
    pub fn finish(
        self,
    ) -> (
        Vec<(u32, (f64, f64))>,
        Vec<Asteroid>,
        Vec<AsteroidTrack>,
        ShipRng,
    ) {
        self.finish_star(true)
    }

    /// В полном ходе подготовка следующих суток проходит отдельно, после экономики.
    #[allow(clippy::type_complexity)]
    pub(crate) fn finish_star(
        mut self,
        prepare: bool,
    ) -> (
        Vec<(u32, (f64, f64))>,
        Vec<Asteroid>,
        Vec<AsteroidTrack>,
        ShipRng,
    ) {
        let mut out = Vec::new();
        if prepare && self.env.steps == 200 {
            for i in 0..self.list.len() {
                let p = self.pos(i);
                if outside(p, self.env.diameter) {
                    out.push((self.list[i].id, p));
                    self.respawn(i, self.env.steps);
                }
            }
        }
        let tracks = self
            .list
            .iter()
            .zip(self.rec)
            .map(|(a, r)| AsteroidTrack {
                id: a.id,
                keys: r.keys,
            })
            .collect();
        (out, self.list, tracks, self.rng)
    }
}

/// Вылет за диаметр карты: `r24(r24(x²) + r24(y²)) > D²` строго.
pub(crate) fn outside(p: (f64, f64), diameter: f64) -> bool {
    s(s(p.0 * p.0) + s(p.1 * p.1)) > diameter * diameter
}

/// День звезды без кораблей: начало суток, на шагах, кратных четырём, — удары о звезду и планету с возрождением,
/// сдвиг по орбите, конец суток. Возвращает пути для плёнки (тесты орбиты и возрождения).
pub fn advance_day(
    list: &mut Vec<Asteroid>,
    rng: &mut ShipRng,
    env: &DayEnv,
) -> Vec<AsteroidTrack> {
    let mut day = RockDay::new(std::mem::take(list), *rng, env.clone());
    day.begin();
    for k in 0..env.steps {
        if k.is_multiple_of(CHECK_EVERY) {
            for i in 0..day.list.len() {
                if day.impact(i, k).is_some() {
                    day.respawn(i, k);
                }
            }
        }
        day.advance(k);
    }
    let (_, rocks, tracks, r) = day.finish();
    *list = rocks;
    *rng = r;
    tracks
}
