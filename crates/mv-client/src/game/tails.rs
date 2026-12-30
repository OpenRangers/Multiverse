use super::{
    Game,
    scene::{byte_angle, ship_alpha},
};
use crate::{
    assets::ShipGfx,
    gfx::{Draw, Gfx},
};
use mv_film::Pose;
use std::time::Instant;

type Point = (f32, f32);

fn nozzle(g: &ShipGfx, size: f32, s: Pose, p: Point) -> Point {
    let x = (p.0 - g.sme.0) * size / g.size.0.max(1.);
    let y = (p.1 - g.sme.1) * size / g.size.1.max(1.);
    let (sin, cos) = byte_angle(s.angle).sin_cos();
    (s.x + x * cos - y * sin, s.y + x * sin + y * cos)
}

/// Возраст частиц и их рождение: раз в 20 мс (в аркаде рождение — раз в 10).
const TICK: u64 = 20;
/// Частица живёт 10 шагов — дальше догонять нечего.
const LIFE: u64 = 10 * TICK;
/// Скачок точки за кадр показа дальше этого — перенос: между кадрами не тянуть.
const JUMP: f32 = 200.;

/// Шлейф одного корабля. Опоздание таймеров догоняется: за редкий кадр показа они срабатывают
/// несколько раз, точка сопла для каждого берётся между прошлым кадром и нынешним.
#[derive(Default)]
struct Trail {
    // Фаза своя у каждого корабля. Скорость частиц нулевая, поэтому таймер
    // движения ничего не меняет и идёт синхронно с возрастом.
    clock: Option<Clock>,
    particles: Vec<Particle>,
}

struct Clock {
    /// Сроки следующих срабатываний «возраст» и «рождение».
    age: u64,
    birth: u64,
    /// Место корабля при прошлом рождении.
    prev: Point,
    /// Прошлый кадр показа: мс, место корабля и точки сопел.
    shown: (u64, Point, Vec<Point>),
}

fn between(a: Point, b: Point, t: f32) -> Point {
    if (b.0 - a.0).hypot(b.1 - a.1) > JUMP {
        return b;
    }
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

impl Trail {
    pub(crate) fn update(
        &mut self,
        now: u64,
        pos: Point,
        visible: bool,
        arcade: bool,
        points: impl Iterator<Item = Point>,
    ) {
        let points: Vec<Point> = points.collect();
        let step = if arcade { TICK / 2 } else { TICK };
        let Some(c) = self.clock.as_mut().filter(|c| now >= c.shown.0) else {
            self.particles.clear();
            self.clock = Some(Clock {
                age: now + TICK,
                birth: now + step,
                prev: pos,
                shown: (now, pos, points),
            });
            return;
        };
        // Кадров давно не было: всё прежнее отжило, фаза таймеров та же.
        if now.saturating_sub(c.age) > LIFE {
            let skip = (now - c.age - LIFE).div_ceil(TICK) * TICK;
            c.age += skip;
            c.birth += skip;
            self.particles.clear();
        }
        let (from, at, old) = std::mem::replace(&mut c.shown, (now, pos, points));
        let new = &c.shown.2;
        // Между показами дольше жизни частицы путь неизвестен — точка нынешняя.
        let whole = now - from <= LIFE && old.len() == new.len();
        loop {
            let t = c.age.min(c.birth);
            if t > now {
                break;
            }
            if c.age == t {
                c.age += TICK;
                self.particles.retain_mut(|(_, frame, _)| {
                    *frame += 1;
                    *frame < 10
                });
            }
            if c.birth != t {
                continue;
            }
            c.birth += step;
            let k = if whole && now > from {
                (t.saturating_sub(from)) as f32 / (now - from) as f32
            } else {
                1.
            };
            let here = between(at, pos, k);
            let moved = here != c.prev;
            c.prev = here;
            if !visible || !moved {
                continue;
            }
            for (i, &p) in new.iter().enumerate() {
                let p = if whole { between(old[i], p, k) } else { p };
                if let Some((_, _, q)) = self.particles.iter().rev().find(|(j, _, _)| *j == i)
                    && (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2) < 0.001
                {
                    continue;
                }
                self.particles.push((i, 0, p));
            }
        }
    }
}

type Particle = (usize, u32, Point);

fn emits(prev: f32, alpha: f32) -> bool {
    alpha == 1. || alpha == prev
}

#[derive(Default)]
pub(crate) struct Trails {
    start: Option<Instant>,
    ships: std::collections::HashMap<u32, Trail>,
}

impl Trails {
    pub(crate) fn remove(&mut self, id: u32) {
        self.ships.remove(&id);
    }

    pub(crate) fn sample(
        &mut self,
        id: u32,
        virtual_ms: Option<u64>,
        pos: Point,
        visible: bool,
        arcade: bool,
        points: impl Iterator<Item = Point>,
    ) -> Vec<Particle> {
        let now = virtual_ms.unwrap_or_else(|| {
            self.start
                .get_or_insert_with(Instant::now)
                .elapsed()
                .as_millis() as u64
        });
        let trail = self.ships.entry(id).or_default();
        trail.update(now, pos, visible, arcade, points);
        trail.particles.clone()
    }
}

impl Game {
    pub(super) fn draw_tails(&mut self, gfx: &Gfx, out: &mut Vec<Draw>, ships: &[Pose]) {
        let mode = crate::screens::settings::live().ship_tail;
        if mode == 0 {
            self.scene.trails = Trails::default();
            return;
        }
        let virtual_ms = self.virtual_ms;
        let (w, h) = gfx.size();
        let mut trails = std::mem::take(&mut self.scene.trails);
        for s in ships {
            let Some((info, art)) = self.scene.ships.get(&s.id) else {
                continue;
            };
            let g = &art.gfx;
            if info.station
                || info.docked
                || g.tails.is_empty()
                || (mode == 1 && info.player.is_none())
            {
                trails.remove(s.id);
                continue;
            }
            let (x, y) = self.to_screen(gfx, s.x, s.y);
            if !(-0.1 * w..=1.1 * w).contains(&x) || !(-0.1 * h..=1.1 * h).contains(&y) {
                trails.remove(s.id);
                continue;
            }
            let key = &g.tail_keys[usize::from(info.tail_boost)];
            let Some(sheet) = self.art_tex(key) else {
                continue;
            };
            // Постоянная прозрачность, включая сдвиг альфы при болезни,
            // не мешает испусканию.
            let frame = self.frame();
            let visible = emits(
                ship_alpha(info, frame.saturating_sub(1)),
                ship_alpha(info, frame),
            ) && self.ship_fade_now(s.id) == 1.;
            let particles = trails.sample(
                s.id,
                virtual_ms,
                (s.x, s.y),
                visible,
                false,
                g.tails
                    .iter()
                    .map(|&p| nozzle(g, info.size.max(1) as f32, *s, p)),
            );
            for (_, frame, (x, y)) in particles {
                let pt = self.to_screen(gfx, x.round_ties_even(), y.round_ties_even());
                self.blit_at(
                    gfx,
                    out,
                    &sheet,
                    frame.min(sheet.1.n.saturating_sub(1)),
                    pt,
                    1.,
                );
            }
        }
        self.scene.trails = trails;
    }
}
