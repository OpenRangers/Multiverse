use super::{Draw, Game, Gfx, Inst, Pipe};
use mv_proto::PlanetInfo;

struct Orbit {
    x: f32,
    y: f32,
    z: f32,
    d: i32,
    order: i32,
    spin: i32,
    light: u8,
}

/// Отдельные таймеры. При новом показе остаются только полные тики прошлого
/// показа. Передний и задний планы используют одно время кадра.
#[derive(Default)]
pub(super) struct MoonClock {
    seen: Option<(u64, u64)>,
    elapsed: [u64; 2],
    phase: Option<(f32, f32, u64)>,
}

impl MoonClock {
    fn advance(&mut self, frame: u64, now: u64, state: &[u8]) -> [u64; 2] {
        if let Some((prev, t)) = self.seen.replace((frame, now)) {
            if frame == prev || frame == prev.wrapping_add(1) {
                for ms in &mut self.elapsed {
                    *ms = ms.saturating_add(now.saturating_sub(t));
                }
            } else if state.len() == 37 {
                for (ms, offset) in self.elapsed.iter_mut().zip([13, 29]) {
                    let period = u32::from_le_bytes(state[offset..offset + 4].try_into().unwrap());
                    *ms -= *ms % u64::from(period.max(1));
                }
            }
        }
        self.elapsed
    }

    // Угол хранится как Single и округляется после КАЖДОГО тика.
    // При прямом умножении через несколько оборотов видна другая фаза.
    fn angle(&mut self, start: f32, step: f32, ticks: u64) -> f32 {
        let (_, mut angle, prev) = self
            .phase
            .filter(|(base, _, old)| *base == start && *old <= ticks)
            .unwrap_or((start, start, 0));
        let n = ticks - prev;
        // Не прокручивать часы простоя при пробуждении системы.
        if n > 65536 {
            angle = (f64::from(angle) + n as f64 * f64::from(step)).rem_euclid(360.) as f32;
        } else {
            for _ in 0..n {
                angle = (angle + step).rem_euclid(360.);
            }
        }
        self.phase = Some((start, angle, ticks));
        angle
    }
}

fn sample(
    clock: &mut MoonClock,
    b: &[u8],
    angle: f32,
    center: (f32, f32),
    ms: [u64; 2],
    small: bool,
) -> Option<Orbit> {
    if b.len() != 37 {
        return None;
    }
    let bytes = |i: usize| -> [u8; 4] { b[i..i + 4].try_into().unwrap() };
    let float = |i| f32::from_le_bytes(bytes(i));
    let int = |i| i32::from_le_bytes(bytes(i));
    let ticks = |ms: u64, i| {
        ms.checked_div(u64::from(u32::from_le_bytes(bytes(i))))
            .unwrap_or_default()
    };
    let (s, c) = clock
        .angle(angle, float(9), ticks(ms[0], 13))
        .to_radians()
        .sin_cos();
    let (si, ci) = float(1).to_radians().sin_cos();
    let (sr, cr) = float(5).to_radians().sin_cos();
    let r = float(17);
    let (ox, oy) = (s * r, -c * r);
    // Центр орбиты дробный, усекается только готовая точка.
    let x = center.0 + ci * cr * ox - sr * oy;
    let y = center.1 + ci * sr * ox + cr * oy;
    let z = -si * ox;
    let limit = si.abs() * r;
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return None;
    }
    let t = if limit > 0. {
        0.5 + z / (2. * limit)
    } else {
        0.5
    };
    let min = int(21) as f32;
    let mut d = (min + t * (int(25) as f32 - min)).round_ties_even();
    if small {
        d = (d * 800. / 1024.).round_ties_even();
    }
    let spin = (ticks(ms[1], 29) as i32)
        .wrapping_mul(int(33))
        .rem_euclid(128);
    let light = mv_media::planet::light_angle((f64::from(x), f64::from(y)), (0., 0.));
    Some(Orbit {
        x,
        y,
        z,
        d: (d as i32).clamp(10, 60),
        order: i32::from(b[0]),
        spin,
        light,
    })
}

/// Середина шара диаметра `d` от точки спутника: левый верхний пиксель шара — в точке `+ 1 − Trunc(d/2)`.
fn disk_center(d: i32) -> f32 {
    (1 - d / 2) as f32 + d as f32 / 2.
}

impl Game {
    pub(super) fn draw_moons(
        &mut self,
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        planet: &PlanetInfo,
        center: (f32, f32),
        front: bool,
    ) {
        let mut list = planet
            .moons
            .iter()
            .enumerate()
            .filter_map(|(i, (graph, state, angle))| {
                let clock = self.sky.moons.entry((planet.id, i)).or_default();
                let ms = clock.advance(self.sky.frame, self.now_ms, state);
                let p = sample(clock, state, *angle, center, ms, gfx.size().1 < 768.)?;
                ((p.z >= 0.) == front).then_some((i, graph, p))
            })
            .collect::<Vec<_>>();
        list.sort_by_key(|(_, _, p)| if front { p.order } else { -p.order });
        for (i, graph, p) in list {
            let (x, y) = self.to_screen(gfx, p.x, p.y);
            let (w, h) = gfx.size();
            if x < -60. || y < -60. || x > w + 60. || y > h + 60. {
                continue;
            }
            let key = format!("moon:{}:{i}:{graph}:{}", planet.id, p.d);
            self.art_visits.touch(&key);
            if self.p_loaded.insert(key.clone()) {
                let surface = self.db.as_ref().and_then(|d| d.image_path(graph));
                self.planets_r.load(
                    &key,
                    crate::planets::PlanetSpec {
                        fallback_clouds: false,
                        graph: graph.clone(),
                        radius: p.d,
                        surface,
                        clouds: vec![],
                        atm: None,
                        ring: 0,
                    },
                );
            }
            let want = (p.spin, vec![], p.light);
            if self.p_last.get(&key).is_none_or(|a| a.0 != want) {
                self.planets_r.render(&key, p.spin, vec![], p.light);
                self.p_last
                    .insert(key.clone(), (want, std::time::Instant::now()));
            }
            if let Some(&(tex, _)) = self.p_tex.get(&key) {
                let shift = disk_center(p.d) * self.zoom;
                let first = mv_media::planet::DISK_SHIFT as f32 / (p.d + 1) as f32;
                out.push(Draw {
                    tex,
                    pipe: Pipe::Sprite,
                    inst: Inst {
                        center: [x + shift, y + shift],
                        half: [p.d as f32 * self.zoom / 2.; 2],
                        rot: 0.,
                        color: [1.; 4],
                        extra: [0.; 4],
                        uv: [first, first, 1., 1.],
                    },
                });
            }
        }
    }
}
