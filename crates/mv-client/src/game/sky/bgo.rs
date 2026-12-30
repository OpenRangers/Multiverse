use super::{Draw, Game, Gfx, Pace, Rng, View, angel_group, unit};
use mv_data::cfg::{BlockPar, Cfg, resolve_key, to_vfs_path};
use mv_data::sav::by_digits;
use mv_film::Pose;
use mv_media::planet::scene_ticks;
use std::f32::consts::{PI, TAU};

type Point = (f32, f32);

pub(super) fn between(r: &mut Rng, (lo, hi): Point) -> f32 {
    lo + (hi - lo) * unit(r)
}
pub(super) fn offset(r: &mut Rng, (x, y): Point) -> Point {
    (between(r, (-x, x)), between(r, (-y, y)))
}

struct Light {
    pos: Point,
    goal: Point,
    v: Point,
}
impl Light {
    fn new(r: &mut Rng, spread: Point) -> Self {
        let pos = offset(r, spread);
        let mut light = Self {
            pos,
            goal: pos,
            v: (0., 0.),
        };
        light.redirect(r, spread);
        light
    }
    fn redirect(&mut self, r: &mut Rng, spread: Point) {
        self.goal = offset(r, spread);
        self.v = (
            (self.goal.0 - self.pos.0) / 64.,
            (self.goal.1 - self.pos.1) / 64.,
        );
    }
    fn step(&mut self, r: &mut Rng, spread: Point) {
        self.pos.0 += self.v.0;
        self.pos.1 += self.v.1;
        if (self.goal.0 - self.pos.0).abs() < self.v.0.abs() + 0.2
            && (self.goal.1 - self.pos.1).abs() < self.v.1.abs() + 0.2
        {
            self.redirect(r, spread);
        }
    }
}

#[derive(Clone, Copy)]
enum Course {
    Wander(u32),
    Seek(Point),
    Detour(Point),
}

struct Flock {
    pos: Point,
    heading: f32,
    speed: f32,
    turn: i32,
    course: Course,
    lights: Vec<Light>,
}
impl Flock {
    fn drift(&mut self) {
        let side = self.turn.signum();
        self.heading -= side as f32 * 0.01;
        self.turn -= side;
    }
    fn step(&mut self, r: &mut Rng, ships: &[Pose], spread: Point) {
        match self.course {
            Course::Wander(left) => {
                if self.turn == 0 {
                    if r.below(10) == 0 {
                        self.turn = r.range(-128, 128);
                    }
                } else {
                    self.drift();
                }
                if left > 1 {
                    self.course = Course::Wander(left - 1);
                } else if !ships.is_empty() {
                    // Корабль мог уйти к следующему шагу. Сохраняем только точку.
                    let ship = &ships[r.below(ships.len() as u32) as usize];
                    self.course = Course::Seek((ship.x, ship.y));
                }
            }
            Course::Seek(target) => {
                let (x, y) = (target.0 - self.pos.0, target.1 - self.pos.1);
                let diff = (y.atan2(x) - self.heading + PI).rem_euclid(TAU) - PI;
                if diff.abs() >= 0.01 {
                    self.heading += diff.signum() * 0.02;
                }
                if x.abs() < 64. && y.abs() < 64. {
                    self.course = Course::Wander(500 + r.below(500));
                } else if r.below(100) == 0 {
                    self.turn = r.range(-128, 128);
                    self.course = Course::Detour(target);
                }
            }
            Course::Detour(target) => {
                self.drift();
                if self.turn == 0 {
                    self.course = Course::Seek(target);
                }
            }
        }
        let (dy, dx) = self.heading.sin_cos();
        self.pos.0 += dx * self.speed;
        self.pos.1 += dy * self.speed;
        for light in &mut self.lights {
            light.step(r, spread);
        }
    }
}

#[derive(Default)]
struct Angels {
    key: String,
    /// Раз в сколько тактов сцены стайки делают шаг (`Time`).
    period: u64,
    spread: Point,
    groups: Vec<Flock>,
}

pub(super) fn pair(s: &str) -> Option<Point> {
    // Дробные — по цифрам: `3.14159265453` — это 3,14159226.
    let (a, b) = s.split_once(',')?;
    Some((by_digits(a) as f32, by_digits(b) as f32))
}
impl Angels {
    fn load(cfg: &Cfg, r: &mut Rng) -> Option<Self> {
        let block = cfg.main.block("Data.SE.Anim.BGO_HS.Angel")?;
        let key = to_vfs_path(&resolve_key(&cfg.cache, block.get("Image0")?.trim())?);
        let positions = angel_group(
            r,
            cfg.main.get("Data.SE.Anim.BGO_HS.Objects.AngelCount")?,
            block.get("WorldPos")?,
        );
        let spread = pair(block.get("GroupSize")?)?;
        let period = u64::from(scene_ticks(block.get("Time")?.trim().parse().ok()?));
        let angle = pair(block.get("MoveAngle")?)?;
        let speed = pair(block.get("Speed")?)?;
        let (lo, hi) = pair(block.get("AngelCount")?)?;
        let groups = positions
            .into_iter()
            .map(|pos| {
                let count = r.range(lo.clamp(0., 256.) as i32, hi.clamp(0., 256.) as i32);
                Flock {
                    pos,
                    heading: between(r, angle),
                    speed: between(r, speed),
                    turn: 0,
                    course: Course::Wander(500),
                    lights: (0..count).map(|_| Light::new(r, spread)).collect(),
                }
            })
            .collect();
        Some(Self {
            key,
            period,
            spread,
            groups,
        })
    }
}

pub(super) fn choose<T>(r: &mut Rng, choices: &[(u32, T)]) -> Option<usize> {
    let total = choices
        .iter()
        .fold(0u32, |sum, (w, _)| sum.saturating_add(*w));
    let mut n = r.below(total);
    for (i, (weight, _)) in choices.iter().enumerate() {
        if n < *weight {
            return Some(i);
        }
        n -= *weight;
    }
    None
}
struct Flash {
    kind: usize,
    pos: Point,
    birth: u64,
    life: u64,
}

#[derive(Default)]
pub(super) struct Decoration {
    angels: Angels,
    types: Vec<(u32, String)>,
    stars: Vec<Flash>,
    /// Мс и тактов сцены с открытия экрана.
    elapsed: u64,
    ticks: u64,
    seed: u32,
}
fn types(table: &BlockPar, cfg: &Cfg) -> Vec<(u32, String)> {
    table
        .params()
        .filter_map(|(weight, name)| {
            let name = name.trim();
            let key = cfg.main.get(&format!("Data.SE.{name}.Image"))?;
            let path = to_vfs_path(&resolve_key(&cfg.cache, key.trim())?);
            Some((weight.parse().ok()?, path))
        })
        .collect()
}
impl Decoration {
    pub(super) fn new(cfg: &Cfg, seed: u32) -> Self {
        let mut r = Rng::new(seed);
        let angels = Angels::load(cfg, &mut r).unwrap_or_default();
        let types = cfg
            .main
            .block("Data.SE.BGO")
            .map(|b| types(b, cfg))
            .unwrap_or_default();
        Self {
            angels,
            types,
            seed: r.seed(),
            ..Default::default()
        }
    }
    pub(super) fn paths(&self) -> impl Iterator<Item = &str> {
        self.types
            .iter()
            .map(|(_, key)| key.as_str())
            .chain((!self.angels.groups.is_empty()).then_some(self.angels.key.as_str()))
    }
    /// Кадр сцены: `pace` — мс и такты с прошлого, `limits` — наибольшее число мерцающих звёзд и срок новой в тактах,
    /// `periods` — длина круга картинок, мс.
    fn advance(
        &mut self,
        pace: &Pace,
        ships: &[Pose],
        view: View,
        limits: (u32, u64),
        periods: &[u64],
    ) {
        let mut r = Rng::new(self.seed);
        let before = self.ticks;
        self.elapsed += pace.ms;
        self.ticks += pace.ticks;
        let period = self.angels.period.max(1);
        for _ in before / period..self.ticks / period {
            for group in &mut self.angels.groups {
                group.step(&mut r, ships, self.angels.spread);
            }
        }
        let (limit, every) = limits;
        let every = every.max(1);
        for tick in (before / every + 1)..=self.ticks / every {
            let birth = self
                .elapsed
                .saturating_sub(pace.ago(tick * every - before - 1));
            self.stars
                .retain(|s| birth.saturating_sub(s.birth) < s.life);
            let n = self.stars.len() as u32;
            if n >= limit || r.below(limit) < n.saturating_sub(1) {
                continue;
            }
            let Some(kind) = choose(&mut r, &self.types) else {
                continue;
            };
            let life = periods[kind];
            if life == 0 {
                continue;
            }
            let mut coord =
                |c: f32, h: f32| r.range((c - h).ceil() as i32, (c + h).ceil() as i32 - 1) as f32;
            let pos = (
                coord(view.center.0, view.half.0),
                coord(view.center.1, view.half.1),
            );
            self.stars.push(Flash {
                kind,
                pos,
                birth,
                life,
            });
        }
        self.stars.retain(|s| self.elapsed - s.birth < s.life);
        self.seed = r.seed();
    }
}

impl Game {
    pub(in crate::game) fn draw_bgo(
        &mut self,
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        ships: &[Pose],
        limits: (u32, u64),
    ) {
        let (w, h) = gfx.size();
        let view = View {
            center: (self.camera.x, self.camera.y),
            half: (w * 0.5 / self.zoom, h * 0.5 / self.zoom),
        };
        let deco = &self.sky.bgo;
        let mut periods = vec![];
        // Срок новой звезды `BGOTime` — в тактах сцены (300 мс — 17).
        let every = u64::from(scene_ticks(limits.1 as f64));
        let limits = (limits.0, every);
        if (deco.ticks + self.sky.pace.ticks) / every != deco.ticks / every {
            periods.extend(
                deco.types
                    .iter()
                    .map(|(_, path)| self.art_tex(path).map_or(0, |(_, sh)| sh.period(50))),
            );
        }
        let sky = &mut self.sky;
        sky.bgo.advance(&sky.pace, ships, view, limits, &periods);
        let deco = &self.sky.bgo;
        if !deco.angels.groups.is_empty()
            && let Some(art) = self.art_tex(&deco.angels.key)
        {
            let f = art.1.frame_at(0, deco.elapsed, 70);
            for group in &deco.angels.groups {
                let (sin, cos) = group.heading.sin_cos();
                for light in &group.lights {
                    let (x, y) = light.pos;
                    let p = self.to_screen(
                        gfx,
                        group.pos.0 + x * cos - y * sin,
                        group.pos.1 + x * sin + y * cos,
                    );
                    self.blit_at(gfx, out, &art, f, p, 1.);
                }
            }
        }
        for flash in &deco.stars {
            if let Some(art) = self.art_tex(&deco.types[flash.kind].1) {
                let f = art.1.frame_at(0, deco.elapsed - flash.birth, 50);
                self.blit(
                    gfx,
                    out,
                    &art,
                    f,
                    self.to_screen(gfx, flash.pos.0, flash.pos.1),
                    1.,
                );
            }
        }
    }
}
