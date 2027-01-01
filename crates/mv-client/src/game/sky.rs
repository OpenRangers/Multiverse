//! Слои системы.
//! Декорации используют отдельное зерно, как фон. Фокус ветра не зависит от часов мира.
use super::{Draw, Game, Gfx, HashMap, Rng, StarView, remap_r};
use crate::screens::settings::Live;
use mv_media::planet::{Spin, Turn};

#[derive(Default)]
pub(super) struct Sky {
    pub(super) terron: Option<super::terron::Terron>,
    clocks: HashMap<u32, u64>,
    pub(super) frame: u64,
    pub(super) moons: HashMap<(u32, usize), super::moons::MoonClock>,
    visible: Option<(u32, u64)>,
    previous: Option<(u32, u64)>,
    /// Анимации планет с графикой станции: идут, только пока сцена показана.
    planet_stations: HashMap<u32, Shown>,
    wind: Vec<Particle>,
    focus: [Focus; 2],
    reference: Option<(f32, f32)>,
    colors: [[f32; 4]; 32],
    screen: (f32, f32),
    /// Такты сцены в этом кадре ([`Pace`]).
    pub(super) pace: Pace,
    /// Вращение планет ([`mv_media::planet::Turn`]): держится и без показа, до смены галактики.
    turns: HashMap<u32, Turn>,
    /// То же у живой карты на время повтора плёнки: вне звезды показанной записи при выходе возвращается.
    live_turns: Option<HashMap<u32, Turn>>,
    /// Звезда, которую последней показал экран системы или повтора.
    turn_star: Option<u32>,
    flashes: Vec<(u64, f32, f32)>,
    wind_time: [Shown; 2],
    comets: Vec<Comet>,
    source: Option<(u32, i32, i32)>,
    bgo: bgo::Decoration,
    /// Открытый экран системы: звезда и запись повтора ([`clusters`]).
    shown: Option<(u32, Option<usize>)>,
    /// Поверх открытого экрана системы окно, под которым он не работает: торговля, журнал, рейтинг ([`clusters`]).
    held: bool,
    /// Фоновые образы состояния игры: звезда, для которой созданы, и список; на экране — слой
    /// `Game::space_imgs`, построенный из него при открытии.
    list: Option<(u32, Vec<mv_proto::SpaceImageInfo>)>,
    /// Прежняя настройка «образы космоса».
    quality: Option<usize>,
    /// Последний нарисованный кадр: номер и мс.
    drawn: Option<(u64, u64)>,
    delta: u64,
    pub(super) image_ms: u64,
}
mod bgo;
mod clusters;

/// Часы сцены системы: такт — 18 мс между сутками, на плёнке
/// суток — её шаг. По тактам крутятся планеты и летят кометы, «ангелы» и мерцающие звёзды.
#[derive(Default)]
pub(super) struct Pace {
    /// Звезда и сутки повтора.
    scene: Option<(u32, Option<usize>)>,
    /// Плёнка каких суток на экране.
    day: Option<u32>,
    frame: u64,
    last: u64,
    /// Мс сверх целых тактов и длина такта.
    rest: f64,
    step: f64,
    /// Экран системы открыт (или повтор перешёл к другим суткам) на этом кадре.
    pub(super) opened: bool,
    /// Счётчики планет заводятся заново: открытие и начало плёнки суток.
    pub(super) restart: bool,
    /// Мс и целых тактов с прошлого кадра.
    ms: u64,
    ticks: u64,
}
/// За один проход засчитывается не больше.
const PASS_MS: u64 = 200;
impl Pace {
    /// Кадр `frame` клиента, часы `now`: `step` — длина такта сейчас. Второе рисование того же кадра время не двигает.
    fn advance(
        &mut self,
        scene: (u32, Option<usize>),
        day: Option<u32>,
        (frame, now): (u64, u64),
        step: f64,
    ) {
        let same = self.scene.replace(scene) == Some(scene);
        if same && self.frame == frame {
            (self.opened, self.restart, self.ms, self.ticks) = (false, false, 0, 0);
            return;
        }
        self.opened = !same || self.frame.wrapping_add(1) != frame;
        self.restart = self.opened || self.day != day;
        self.ms = if self.opened {
            0
        } else {
            now.saturating_sub(self.last).min(PASS_MS)
        };
        if self.opened {
            self.rest = 0.0;
        }
        self.step = step.max(1.0);
        self.rest += self.ms as f64;
        self.ticks = (self.rest / self.step) as u64;
        self.rest -= self.ticks as f64 * self.step;
        (self.day, self.frame, self.last) = (day, frame, now);
    }
    /// Экран системы закрыт, а сцена рисуется фоном под другим экраном: такты стоят, следующий показ — открытие.
    fn hold(&mut self) {
        self.scene = None;
        (self.opened, self.restart, self.ms, self.ticks) = (false, false, 0, 0);
    }
    /// Поверх открытого экрана системы окно: такты стоят, а возврат — не открытие, и время окна не догоняется.
    fn pause(&mut self, frame: u64, now: u64) {
        (self.frame, self.last) = (frame, now);
        (self.opened, self.restart, self.ms, self.ticks) = (false, false, 0, 0);
    }
    /// Мс от такта `k` (с 0) этого кадра до самого кадра.
    fn ago(&self, k: u64) -> u64 {
        (self.rest + self.ticks.saturating_sub(k + 1) as f64 * self.step) as u64
    }
}
const EXPLODE: &str = "DATA/BGObj/HS_1/des.gai";
#[derive(Clone, Copy)]
struct View {
    center: (f32, f32),
    half: (f32, f32),
}
impl View {
    fn visible(self, x: f32, y: f32) -> bool {
        (x - self.center.0).abs() <= self.half.0 && (y - self.center.1).abs() <= self.half.1
    }
    fn outside(self, r: &mut Rng, edge: bool) -> (f32, f32) {
        for _ in 0..32 {
            let (mut x, mut y) = ((unit(r) * 2. - 1.) * 4096., (unit(r) * 2. - 1.) * 4096.);
            if edge {
                match r.below(4) {
                    0 => x = 4096.,
                    1 => x = -4096.,
                    2 => y = 4096.,
                    _ => y = -4096.,
                }
            }
            if !self.visible(x, y) {
                return (x, y);
            }
        }
        // Даже если весь квадрат на экране, поиск места должен завершаться.
        (
            if self.center.0 >= 0. { -4096. } else { 4096. },
            if self.center.1 >= 0. { -4096. } else { 4096. },
        )
    }
}
struct Comet {
    key: String,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    sun: f32,
    planet: f32,
    phase: u32,
    shown: Shown,
}
impl Comet {
    fn new(key: String, r: &mut Rng, view: View) -> Self {
        let (x, y) = view.outside(r, false);
        let speed = (1.5 + unit(r)) * if r.below(2) == 0 { 1. } else { -1. };
        let (s, c) = (r.below(361) as f32).to_radians().sin_cos();
        Self {
            key,
            x,
            y,
            vx: s * speed,
            vy: -c * speed,
            sun: 1125. + 500. * unit(r),
            planet: 225. + 25. * unit(r),
            phase: r.below(65536),
            shown: Shown::default(),
        }
    }
    fn tick(&mut self, r: &mut Rng, view: View, planets: &[(f32, f32, f32)]) -> Option<(f32, f32)> {
        let mut hit = false;
        for (x, y, radius, k) in std::iter::once((0., 0., 200., self.sun))
            .chain(planets.iter().map(|&(x, y, rad)| (x, y, rad, self.planet)))
        {
            let (dx, dy) = (self.x - x, self.y - y);
            let d2 = dx * dx + dy * dy;
            if dx.abs() + dy.abs() >= 64. {
                // Почти вертикальный вектор обрабатывается отдельно и
                // при отрицательном dx тоже получает положительную единицу.
                let (s, c) = dy.atan2(if dx.abs() < 1. { 1. } else { dx }).sin_cos();
                self.vx -= k / d2 * c;
                self.vy -= k / d2 * s;
            }
            let limit = self.vx.abs().max(self.vy.abs());
            if limit > 7. {
                self.vx *= 7. / limit;
                self.vy *= 7. / limit;
            }
            if d2 < radius * radius {
                hit = true;
                break;
            }
        }
        let explosion = if hit {
            let at = (self.x, self.y);
            (self.x, self.y) = view.outside(r, true);
            self.vx *= 0.5;
            self.vy *= 0.5;
            Some(at)
        } else {
            None
        };
        self.x += self.vx;
        self.y += self.vy;
        if (self.x.abs() > 4096. || self.y.abs() > 4096.) && !view.visible(self.x, self.y) {
            if self.x.abs() > 4096. {
                self.x = -4096. * self.x.signum();
            }
            if self.y.abs() > 4096. {
                self.y = -4096. * self.y.signum();
            }
            if view.visible(self.x, self.y) {
                (self.x, self.y) = view.outside(r, false);
            }
        }
        explosion
    }
}
fn comet_count(r: f32, level: i32, counts: [u32; 2], stars: &[mv_proto::StarInfo]) -> usize {
    if level <= 0 {
        return 0;
    }
    let scale = 0.5 + 1.5 * clusters::fraction(r, stars);
    (counts[usize::from(level >= 2)] as f32 * scale).round_ties_even() as usize
}

fn comet_styles(paths: &[Vec<String>], seed: u32, n: usize) -> Vec<&str> {
    let mut types = Rng::new(seed);
    // Одна пара на систему. Вариант выбирается заново для каждой кометы.
    let group = &paths[types.below(paths.len() as u32) as usize];
    (0..n)
        .map(|_| group[types.below(group.len() as u32) as usize].as_str())
        .collect()
}
fn angel_group(rng: &mut Rng, counts: &str, pos: &str) -> Vec<(f32, f32)> {
    let (Some((lo, hi)), Some((a, b))) = (bgo::pair(counts), bgo::pair(pos)) else {
        return vec![];
    };
    if lo > hi || a > b {
        return vec![];
    }
    let lo = lo.clamp(0., 256.) as u32;
    let hi = hi.clamp(0., 256.) as u32;
    let count = lo + rng.below(hi - lo + 1);
    let mut coord = || a + (b - a) * unit(rng);
    (0..count).map(|_| (coord(), coord())).collect()
}

pub(super) fn info_key(p: &mv_proto::PlanetInfo) -> String {
    format!(
        "info:{}:{}:{}:{}:{}",
        p.id, p.graph_r, p.size, p.ring, p.graph
    )
}

pub(super) fn planet_key(p: &mv_proto::PlanetInfo, live: &Live) -> String {
    format!(
        "hd:{}:{}:{}",
        live.planet_clouds,
        live.planet_atm,
        info_key(p)
    )
}

impl Sky {
    /// Вход в партию: список образов — от сервера.
    pub(super) fn enter_galaxy(&mut self, star: u32, list: Vec<mv_proto::SpaceImageInfo>) {
        self.shown = None;
        self.list = Some((star, list));
        self.pace.scene = None;
        self.turns.clear();
        self.live_turns = None;
        self.turn_star = None;
        self.image_ms = 0;
        self.planet_stations.clear();
    }
    /// Мс анимации планеты `id` с графикой станции.
    pub(super) fn planet_station_ms(&mut self, id: u32, now: u64) -> u64 {
        let s = self.planet_stations.entry(id).or_default();
        s.step(self.frame, now, 1);
        s.elapsed
    }
    /// Экран системы открыт, и окна поверх него нет: сцена идёт.
    pub(super) fn is_shown(&self) -> bool {
        self.shown.is_some() && !self.held
    }
    /// Начало кадра `now` мс: какой экран системы открыт и стоит ли он под окном. Итог — закрылся ли прежний и открылся ли
    /// новый.
    fn watch(&mut self, shown: Option<(u32, Option<usize>)>, held: bool, now: u64) -> (bool, bool) {
        let old = std::mem::replace(&mut self.shown, shown);
        self.held = held && shown.is_some();
        if self.held {
            self.pace.pause(self.frame, now);
        }
        let changed = old != shown;
        (changed && old.is_some(), changed && shown.is_some())
    }
    /// Кадр сцены системы: такты с прошлого кадра ([`Pace`]). Повтор плёнки
    /// берёт фазы планет у живой карты той же звезды и при выходе переносит их обратно; у записи другой звезды планеты
    /// новые, а живые фазы остаются прежними. Звезда и запись — открытого экрана ([`Self::watch`]).
    fn beat(&mut self, day: Option<u32>, now: u64, step: f64) {
        let Some(scene) = self.shown else {
            return;
        };
        let same = self.turn_star.replace(scene.0) == Some(scene.0);
        match (scene.1, self.live_turns.is_some()) {
            (Some(_), false) => self.live_turns = Some(self.turns.clone()),
            (None, true) => {
                let shown = std::mem::take(&mut self.turns);
                self.turns = self.live_turns.take().unwrap_or_default();
                if same {
                    self.turns.extend(shown);
                }
            }
            _ => {}
        }
        if scene.1.is_some() && !same {
            self.turns.clear();
        }
        self.pace.advance(scene, day, (self.frame, now), step);
    }
    /// Смещения карт поверхности и облаков планеты `id` на этом кадре; `spins` — слои по порядку.
    pub(super) fn turn(&mut self, id: u32, spins: &[Spin]) -> Vec<i32> {
        let t = self.turns.entry(id).or_default();
        if self.pace.restart {
            t.restart();
        }
        t.advance(spins, self.pace.ticks);
        t.offsets().collect()
    }
    pub(super) fn next_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        self.previous = self.visible.take();
    }
    pub(super) fn star_frame(&mut self, id: u32, now: u64, n: u32) -> u32 {
        (self.star_tick(id, now) % u64::from(n.max(1))) as u32
    }

    pub(super) fn set_star_tick(&mut self, id: u32, tick: u64) {
        let ms = self.clocks.entry(id).or_default();
        *ms = tick * 65 + *ms % 65;
    }

    pub(super) fn star_tick(&mut self, id: u32, now: u64) -> u64 {
        let ms = self.clocks.entry(id).or_default();
        if let Some((other, t)) = self.previous
            && other == id
        {
            *ms += now.saturating_sub(t);
        }
        self.visible = Some((id, now));
        *ms / 65
    }
}
#[derive(Default)]
struct Focus {
    bearing: f32,
    target: f32,
    distance: f32,
    hold: u8,
    goal: f32,
}
impl Focus {
    fn steer(&mut self, bearing: f32, small: bool, image: bool) {
        self.target = bearing;
        if self.distance == 0. {
            self.distance = self.goal;
        }
        self.hold = 5;
        self.goal = match (small, image) {
            (false, false) => 1800.,
            (true, false) => 1230.,
            (false, true) => 3000.,
            (true, true) => 2050.,
        };
    }
    fn tick(&mut self, image: bool) {
        if self.hold == 0 {
            self.goal = 0.;
        } else {
            self.hold -= 1;
        }
        let turn = (self.target - self.bearing + 180.).rem_euclid(360.) - 180.;
        self.bearing += turn.clamp(-15., 15.);
        let (down, up) = if image { (150., 100.) } else { (90., 60.) };
        self.distance += (self.goal - self.distance).clamp(-down, up);
    }
    fn point(&self, w: f32, h: f32) -> (f32, f32) {
        let (s, c) = self.bearing.to_radians().sin_cos();
        (w * 0.5 + self.distance * s, h * 0.5 - self.distance * c)
    }
}
/// Обновляется только в кадрах с показанным слоем. Пропуск между
/// показами не должен превращаться в большой рывок при возвращении.
#[derive(Default)]
struct Shown {
    prev: Option<(u64, u64)>,
    elapsed: u64,
}

impl Shown {
    fn step(&mut self, frame: u64, now: u64, period: u64) -> u64 {
        let before = self.elapsed / period;
        if let Some((f, t)) = self.prev.replace((frame, now))
            && f.wrapping_add(1) == frame
        {
            self.elapsed = self.elapsed.saturating_add(now.saturating_sub(t));
        }
        self.elapsed / period - before
    }
}

struct Particle {
    x: f32,
    y: f32,
    speed: f32,
    accel: f32,
    phase: f32,
    rate: f32,
    limit: f32,
    kind: u32,
}
fn unit(r: &mut Rng) -> f32 {
    r.unit() as f32
}
impl Particle {
    fn spawn(r: &mut Rng, (w, h): (f32, f32), (fx, fy): (f32, f32), image: bool) -> Self {
        let (mut x, mut y) = (unit(r) * (w - 1.), unit(r) * (h - 1.));
        if image && r.below(2) == 0 {
            x = x * 0.5 + w * 0.25;
            y = y * 0.5 + h * 0.25;
        }
        let outside = fx < 0. || fy < 0. || fx >= w || fy >= h;
        if image && outside {
            let edge = |p: f32, q: f32, size: f32| {
                if q < 0. {
                    p / (p - q)
                } else if q >= size {
                    (size - 1. - p) / (q - p)
                } else {
                    1.
                }
            };
            let t = edge(x, fx, w).min(edge(y, fy, h)) * (0.5 + 0.5 * unit(r));
            x += t * (fx - x);
            y += t * (fy - y);
        }
        let f = unit(r);
        let mut p = Self {
            x,
            y,
            speed: 0.5 * f + 0.1,
            accel: 0.3 * f + 0.1,
            phase: 0.,
            rate: 4. * f + 2.,
            limit: 31.,
            kind: 0,
        };
        if image {
            p.speed *= if outside { 2. } else { 0.5 };
            if !outside {
                p.accel *= 0.5;
            }
            p.limit = 0.5 * f + 0.2;
            p.rate = (1. + f) / 100. * if outside { 4. } else { 1. };
            p.kind = 1 + r.below(6);
        }
        p
    }
    fn tick(&mut self, r: &mut Rng, size: (f32, f32), focus: (f32, f32)) {
        let (x, y) = (self.x - focus.0, self.y - focus.1);
        let d = x.hypot(y);
        self.speed += self.accel;
        if d > 0. {
            self.x += x / d * self.speed;
            self.y += y / d * self.speed;
        }
        let image = self.kind != 0;
        let b = if image { 30. } else { 0. };
        let outside = |x: f32, n: f32| x.round_ties_even() < -b || x.round_ties_even() >= n + b;
        if outside(self.x, size.0) || outside(self.y, size.1) {
            *self = Self::spawn(r, size, focus, image);
        } else {
            self.phase = (self.phase + self.rate).min(if image { 1. } else { 31. });
        }
    }
}
impl Sky {
    fn move_focus(&mut self, point: (f32, f32), small: bool) {
        let last = *self.reference.get_or_insert(point);
        let (dx, dy) = (point.0 - last.0, point.1 - last.1);
        if dx.hypot(dy) >= 5. {
            self.reference = Some(point);
            for (i, f) in self.focus.iter_mut().enumerate() {
                f.steer(dx.atan2(-dy).to_degrees(), small, i == 1);
            }
        }
    }
    fn wind_step(&mut self, w: f32, h: f32, seed: u32, active: [bool; 2]) {
        let mut r = Rng::new(seed ^ 0xaff006);
        for (i, f) in self.focus.iter_mut().enumerate() {
            if active[i] {
                f.tick(i == 1);
            }
        }
        for p in &mut self.wind {
            if !active[usize::from(p.kind != 0)] {
                continue;
            }
            p.tick(
                &mut r,
                (w, h),
                self.focus[usize::from(p.kind != 0)].point(w, h),
            );
        }
    }
}
fn palette(r: &mut Rng) -> [[f32; 4]; 32] {
    std::array::from_fn(|_| {
        let mut c = |max: f32, scale: f32| ((0.5 + 0.5 * unit(r)) * max).trunc() * scale / 255.;
        [c(31., 8.), c(63., 4.), c(31., 8.), 1.]
    })
}
fn wind_count(h: f32, level: i32) -> (usize, usize) {
    let (dots, pics) = if h < 768. { (31, 12) } else { (50, 20) };
    (
        if level >= 1 { dots } else { 0 },
        if level >= 2 { pics } else { 0 },
    )
}
impl Sky {
    fn advance_wind(&mut self, (w, h): (f32, f32), mode: i32, now: u64, camera: (f32, f32)) {
        if mode < 1 {
            return;
        }
        let (dots, pics) = wind_count(h, 2);
        let t = now / 50;
        if self.screen != (w, h) {
            let mut r = Rng::new(t as u32 ^ 0x52371);
            self.wind_time = Default::default();
            self.screen = (w, h);
            self.colors = palette(&mut r);
            self.reference = None;
            self.focus = Default::default();
            self.wind = (0..dots + pics)
                .map(|i| {
                    let mut p = Particle::spawn(&mut r, (w, h), (w * 0.5, h * 0.5), i >= dots);
                    if i >= dots {
                        for _ in 0..201 {
                            p.tick(&mut r, (w, h), (w * 0.5, h * 0.5));
                        }
                    }
                    p
                })
                .collect();
        }
        self.move_focus(camera, h < 768.);
        let steps = [
            self.wind_time[0].step(self.frame, now, 50),
            if mode >= 2 {
                self.wind_time[1].step(self.frame, now, 50)
            } else {
                0
            },
        ];
        for i in (0..steps[0].max(steps[1]).min(201)).rev() {
            self.wind_step(w, h, t.wrapping_sub(i) as u32, steps.map(|n| i < n));
        }
    }
}
impl Game {
    pub(super) fn draw_wind(&mut self, gfx: &Gfx, out: &mut Vec<Draw>, mode: i32, images: bool) {
        let (w, h) = gfx.size();
        if mode < 1 {
            return;
        }
        if images {
            // Фоном под другим экраном звёзды стоят.
            if self.sky.is_shown() {
                self.sky.advance_wind(
                    (w, h),
                    mode,
                    self.now_ms,
                    (self.camera.x * self.zoom, self.camera.y * self.zoom),
                );
            }
            if mode < 2 {
                return;
            }
            for k in 1..=6 {
                let key = format!("wind:{k}");
                if !self.tex.contains_key(&key) {
                    self.want(&key, vec![format!("DATA/Garbage/sf{k}.gai")]);
                }
            }
        }
        for p in &self.sky.wind {
            if images != (p.kind != 0) {
                continue;
            }
            let (x, y) = (p.x.round_ties_even(), p.y.round_ties_even());
            if images {
                if let Some(a) = self.art_tex(&format!("wind:{}", p.kind)) {
                    let last = (a.1.n.saturating_sub(1) as f32 * p.limit).round_ties_even();
                    let (cw, ch) = a.1.canvas;
                    self.blit_at(
                        gfx,
                        out,
                        &a,
                        (last * p.phase).round_ties_even() as u32,
                        (x + cw as f32, y + ch as f32),
                        1.,
                    );
                }
            } else {
                Self::rect(
                    gfx,
                    out,
                    x,
                    y,
                    1.,
                    1.,
                    self.sky.colors[p.phase.round_ties_even() as usize],
                );
            }
        }
    }
    pub(super) fn draw_comets(
        &mut self,
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        star: &StarView,
        r: f32,
        mode: i32,
        poses: &[mv_film::Pose],
    ) {
        let source = (star.id, star.bg, mode);
        let (w, h) = gfx.size();
        let view = View {
            center: (self.camera.x, self.camera.y),
            half: (w * 0.5 / self.zoom, h * 0.5 / self.zoom),
        };
        let mut rng = Rng::new((self.now_ms / 20) as u32 ^ star.id ^ 0x6d90bf);
        if self.sky.pace.opened || self.sky.source != Some(source) {
            self.sky.source = Some(source);
            self.sky.comets.clear();
            self.sky.flashes.clear();
            if mode < 1 {
                return;
            }
            let Some((paths, counts)) = self.db.as_ref().and_then(|d| d.comets(star.bg)) else {
                return;
            };
            self.want(EXPLODE, vec![EXPLODE.into()]);
            for path in paths.iter().flatten() {
                self.want(path, vec![path.clone()]);
            }
            let system = self.stars.iter().find(|s| s.id == star.id);
            let seed = system.map_or(star.id, |s| s.seed as u32);
            // Своя половина диаметра — пересчитанная, наименьшая и наибольшая — запомненные.
            let n = comet_count(r, mode, counts, &self.stars);
            for key in comet_styles(&paths, seed, n) {
                self.sky
                    .comets
                    .push(Comet::new(key.to_owned(), &mut rng, view));
            }
        }
        if mode < 1 {
            return;
        }
        // `Time = 20` — шаг за такт сцены.
        let steps = self.sky.pace.ticks;
        if steps > 0 {
            // К планете с графикой станции кометы не тянутся и о неё не взрываются.
            let planets: Vec<_> = star
                .planets
                .iter()
                .filter(|p| !self.scene.planet_stations.contains_key(&p.id))
                .filter_map(|p| {
                    poses
                        .iter()
                        .find(|a| a.id == p.id)
                        .map(|a| (a.x, a.y, p.size as f32))
                })
                .collect();
            for k in 0..steps {
                let at = self.now_ms.saturating_sub(self.sky.pace.ago(k));
                let mut pop = None;
                for c in &mut self.sky.comets {
                    if let Some((x, y)) = c.tick(&mut rng, view, &planets) {
                        self.sky.flashes.push((at, x, y));
                        if view.visible(x, y) {
                            pop = Some(3 + rng.below(2));
                        }
                    }
                }
                if let Some(k) = pop {
                    self.play_key(&format!("Sound.expl{k}"));
                }
            }
        }
        for i in 0..self.sky.comets.len() {
            let p = &self.sky.comets[i];
            let Some(a) = self.art_tex(&p.key) else {
                continue;
            };
            let (x, y) = (p.x.trunc(), p.y.trunc());
            let (cw, ch) = a.1.canvas;
            if (x - view.center.0).abs() > view.half.0 + cw as f32 * 0.5
                || (y - view.center.1).abs() > view.half.1 + ch as f32 * 0.5
            {
                continue;
            }
            let p = &mut self.sky.comets[i];
            p.shown.step(self.sky.frame, self.now_ms, 1);
            let f = a.1.frame_at(p.phase % a.1.n.max(1), p.shown.elapsed, 50);
            self.blit_at(gfx, out, &a, f, self.to_screen(gfx, x, y), 1.);
        }
        self.sky
            .flashes
            .retain(|&(t, _, _)| self.now_ms.saturating_sub(t) < 52 * 30);
        if let Some(a) = self.art_tex(EXPLODE) {
            for &(t, x, y) in &self.sky.flashes {
                self.blit_at(
                    gfx,
                    out,
                    &a,
                    (self.now_ms.saturating_sub(t) / 30) as u32,
                    self.to_screen(gfx, x, y),
                    1.,
                );
            }
        }
    }
}
