//! Волна «Бертора» на слое Hex и анимация на корабле, который получил усиление.
use super::Game;
use super::stage::Pile;
use crate::gfx::{Draw, Gfx, Inst, Pipe};
use mv_film::Pose;

fn wave(age: u32, radius: f32) -> Option<(f32, f32)> {
    let r = age as f32 * (4. * radius / 500.).round_ties_even().max(1.);
    if age >= 340 || r > radius {
        return None;
    }
    let alpha = (255. - (r / radius).powi(2) * 255.).round_ties_even();
    Some((r, alpha))
}

/// Сколько тактов живёт волна палитры с радиусом `radius`.
pub(super) fn wave_life(radius: Option<f32>) -> u32 {
    let radius = radius.unwrap_or(500.);
    (0..340)
        .find(|&age| wave(age, radius).is_none())
        .unwrap_or(340)
}

fn segment_alpha(r: f32, radius: f32, alpha: f32, d: f32) -> f32 {
    let rho = r - 32.;
    let a = (0.7 * alpha).round_ties_even();
    let loss = if d > rho {
        ((d - rho) / 2.).floor().powi(2)
    } else {
        (rho - d) * (1. - rho.max(0.) / radius).max(0.1)
    };
    (a - loss).max(0.) / 255.
}

// В эталоне ось волны проходит через центр пикселя с заданным номером.
// В обоих рендерах точка выборки этого пикселя — (x + 0,5, y + 0,5).
fn wave_center((x, y): (f32, f32)) -> (f32, f32) {
    (x + 0.5, y + 0.5)
}

const PITCH_X: f32 = 60. * 0.866;
const PITCH_Y: f32 = 45.;

// В двух записях при переносе боя решётка осталась на месте в системе
// координат звезды. Двигается центр, от которого считаем затухание.
fn wave_grid(center: (f32, f32), bounds: [f32; 4]) -> impl Iterator<Item = (f32, f32)> {
    let (x, y) = (center.0.trunc(), center.1.trunc());
    let [xmin, xmax, ymin, ymax] = bounds;
    let rows = ((y + ymin) / PITCH_Y).floor() as i32..=((y + ymax) / PITCH_Y).ceil() as i32;
    rows.flat_map(move |row| {
        let shift = row.rem_euclid(2) as f32 * 0.5;
        let cols = ((x + xmin) / PITCH_X - shift).floor() as i32
            ..=((x + xmax) / PITCH_X - shift).ceil() as i32;
        cols.map(move |col| {
            (
                ((col as f32 + shift) * PITCH_X).round_ties_even() - x,
                row as f32 * PITCH_Y - y,
            )
        })
    })
}

impl Game {
    pub(super) fn draw_waves(&self, gfx: &Gfx, out: &mut Vec<Draw>) {
        if self.fx.waves.is_empty() {
            return;
        }
        let tick = self.fx_tick();
        let z = self.zoom;
        let (w, h) = gfx.size();
        for &(start, (x, y), palette) in &self.fx.waves {
            let Ok(age) = u32::try_from(tick as i32 - start) else {
                continue;
            };
            let Some(look) = self
                .fx_looks
                .get(&("RadialEffect".into(), u16::from(palette)))
            else {
                continue;
            };
            let radius = look.radius.unwrap_or(500.);
            let Some((r, alpha)) = wave(age, radius) else {
                continue;
            };
            if alpha == 0. || r == 0. {
                continue;
            }
            let (cx, cy) = wave_center(self.to_screen(gfx, x, y));
            let screen_r = r * z;
            if cx + screen_r < 0. || cy + screen_r < 0. || cx - screen_r > w || cy - screen_r > h {
                continue;
            }
            let [red, green, blue] = look.colors.first().copied().unwrap_or([1.; 3]);
            let hi = look.colors.get(1).copied().unwrap_or([1.; 3]);
            // Обход ограничен видимой частью волны. Три стороны на узел,
            // противоположные стороны рисуют соседи.
            let xmin = (-cx / z).max(-r) - 32.;
            let xmax = ((w - cx) / z).min(r) + 32.;
            let ymin = (-cy / z).max(-r) - 32.;
            let ymax = ((h - cy) / z).min(r) + 32.;
            for (x, y) in wave_grid((x, y), [xmin, xmax, ymin, ymax]) {
                if x * x + y * y > (r + 32.).powi(2) {
                    continue;
                }
                for (ox, oy, dx, dy) in [
                    (0., -30., 6.5_f32, 3.75_f32),
                    (26., -15., 0., 7.5),
                    (26., 15., -6.5, 3.75),
                ] {
                    let half = dx.hypot(dy) * z * 0.5;
                    let rot = dy.atan2(dx);
                    for j in 0..4 {
                        let t = j as f32 + 0.5;
                        let (mx, my) = (x + ox + t * dx, y + oy + t * dy);
                        let a = segment_alpha(r, radius, alpha, mx.hypot(my).round_ties_even());
                        if a <= 0. {
                            continue;
                        }
                        out.push(Draw {
                            tex: gfx.white,
                            pipe: Pipe::Dash,
                            inst: Inst {
                                center: [cx + mx * z, cy + my * z],
                                half: [half + 0.5, 1.],
                                rot,
                                color: [red, green, blue, a],
                                extra: [half + 0.5, 0., 0., 0.],
                                uv: [0., 0., 1., 1.],
                            },
                        });
                    }
                }
            }
            out.push(Draw {
                tex: gfx.white,
                pipe: Pipe::Wave,
                inst: Inst {
                    center: [cx, cy],
                    half: [screen_r; 2],
                    rot: 0.,
                    color: [red, green, blue, alpha / 255.],
                    extra: [r, hi[0], hi[1], hi[2]],
                    uv: [0., 0., 1., 1.],
                },
            });
        }
    }

    pub(super) fn draw_auras(&self, gfx: &Gfx, pile: &mut Pile, ships: &[Pose]) {
        if self.fx.auras.is_empty() {
            return;
        }
        let tick = self.fx_tick();
        for &(start, id, palette) in &self.fx.auras {
            let tick = self.fx_t(start.max(0) as u32, tick);
            let Some(age) = u32::try_from(tick as i32 - start).ok().filter(|a| *a < 78) else {
                continue;
            };
            let Some(s) = ships.iter().find(|s| s.id == id) else {
                continue;
            };
            let Some(path) = self
                .fx_looks
                .get(&("AuraEffect".into(), u16::from(palette)))
                .and_then(|l| l.gai.as_ref())
            else {
                continue;
            };
            let Some(art) = self.art_tex(&format!("fx:{path}")) else {
                continue;
            };
            if age / 2 < art.1.n {
                let at = self.to_screen(gfx, s.x, s.y);
                pile.part(i64::from(age));
                self.blit_at(gfx, &mut pile.draws, &art, age / 2, at, 1.);
            }
        }
    }
}
