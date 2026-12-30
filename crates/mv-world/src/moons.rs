//! Спутники планеты в новой игре и при CreatePlanet.
use crate::ai::rng::ShipRng;
use crate::econ::{rd, remap};

/// Спутник планеты.
#[derive(Clone, Debug, Default)]
pub struct Sat {
    pub state: Vec<u8>,
    pub angle: f32,
    pub kind: i32,
    pub orbit: i32,
    pub graph: String,
}

// Постоянная часть PlanetSatellite. Текущий угол хранится отдельно.
pub struct Orbit {
    pub tilt: f32,
    pub rot: f32,
    pub step: f32,
    pub timer: i32,
    pub radius: i32,
    pub size: (i32, i32),
    pub spin: i32,
}
impl Orbit {
    pub fn state(&self, j: i32) -> Vec<u8> {
        let mut state = Vec::with_capacity(37);
        state.push(j as u8);
        for bytes in [
            self.tilt.to_le_bytes(),
            self.rot.to_le_bytes(),
            self.step.to_le_bytes(),
            self.timer.to_le_bytes(),
            (self.radius as f32).to_le_bytes(),
            self.size.0.to_le_bytes(),
            self.size.1.to_le_bytes(),
            25i32.to_le_bytes(),
            self.spin.to_le_bytes(),
        ] {
            state.extend(bytes);
        }
        state
    }
}

/// Спутники обычной планеты.
pub fn satellites(
    p: &mut ShipRng,
    ring: i32,
    radius: i32,
    inhabited: bool,
    prev_sats: bool,
    graph: impl Fn(i32) -> String,
) -> Vec<Sat> {
    satellites_with(
        &Default::default(),
        p,
        ring,
        radius,
        inhabited,
        prev_sats,
        graph,
    )
}
pub fn satellites_with(
    cfg: &crate::balance::Generation,
    p: &mut ShipRng,
    ring: i32,
    radius: i32,
    inhabited: bool,
    prev_sats: bool,
    graph: impl Fn(i32) -> String,
) -> Vec<Sat> {
    let mut count = match ring {
        0 => p.int(1, cfg.moons),
        r if r < cfg.moon_ring => p.int(0, cfg.moons),
        _ => 0,
    };
    if prev_sats {
        if ring != 0 || !inhabited {
            count = 0;
        } else {
            count = count.min(1);
        }
    }
    let r = f64::from(radius);
    let min = if ring != 0 {
        rd(r * cfg.moon_ring_orbit)
    } else {
        rd(r * cfg.moon_orbit)
    };
    let max = cfg.moon_outer * radius;
    let mut out = Vec::new();
    let mut edge = i32::MIN;
    for j in 0..count {
        let orbit = if count == 1 {
            min
        } else {
            rd(remap(
                f64::from(j),
                0.0,
                f64::from((cfg.moons - 1).max(1)),
                f64::from(min),
                f64::from(max),
            ))
        };
        if j > 0 && orbit < edge {
            continue;
        }
        let kind = p.int(0, 21);
        let angle = p.int(0, 360) as f32;
        let step = 1. + p.unit() as f32;
        let timer = p.int(cfg.moon_timer_min, cfg.moon_timer_max);
        let tilt = p.int(cfg.moon_tilt_min, cfg.moon_tilt_max) as f32;
        let rot = p.int(cfg.moon_spin_min, cfg.moon_spin_max) as f32;
        let u1 = p.unit();
        let u2 = p.unit();
        let min_sz = rd(remap(
            u1 / f64::from(count),
            0.0,
            1.0,
            cfg.moon_size_min,
            cfg.moon_size_max,
        ));
        let max_sz = rd(remap(
            u2,
            0.0,
            1.0,
            cfg.moon_factor_small * f64::from(min_sz),
            cfg.moon_cap.min(cfg.moon_factor_large * f64::from(min_sz)),
        ));
        edge = orbit + max_sz / 2;
        let state = Orbit {
            tilt,
            rot,
            step,
            timer,
            radius: orbit,
            size: (min_sz, max_sz),
            spin: if j % 2 == 0 { -2 } else { 2 },
        }
        .state(j);
        out.push(Sat {
            state,
            angle,
            kind,
            orbit,
            graph: graph(kind),
        });
    }
    out
}
