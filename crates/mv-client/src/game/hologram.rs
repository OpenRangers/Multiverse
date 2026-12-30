//! Голограмма планеты в конце «фактического» пути посадки: там, где планета будет,
//! когда корабль сядет, — её полупрозрачная бирюзовая копия со строчками развёртки, а отсюда туда — дорожка точек по
//! орбите. Показывается вместе с путём — своим и чужого корабля под мышью (`paths.rs`).
//!
//! Копия собирается из той же картинки, что у самой планеты ([`crate::planets`]), при каждом её обновлении — вращается с
//! планетой. Нет картинки (планета-станция, моды) — перекрашенная анимация станции или один обод.

use super::{Game, sky};
use crate::gfx::{Draw, Gfx, Inst, Pipe};
use mv_media::Rgba;
use mv_proto::{PathPlanet, PlanetInfo};

/// Цвет голограммы.
const COLOR: [f32; 3] = [0.36, 0.88, 1.0];
/// Строка развёртки — каждая четвёртая строка картинки.
const SCAN: i32 = 4;
/// Ближе этого, точек экрана, планета к посадке не сдвигается: копия легла бы на неё саму.
const NEAR: f32 = 6.0;
/// Между точками дорожки, точек экрана.
const GAP: f32 = 12.0;

/// Голограмма картинки планеты `im` с центром диска `center` и радиусом `r`: яркость картинки — в бирюзовый, полупрозрачно,
/// строчки развёртки (`phase` — сдвиг), светлый обод.
pub(super) fn hologram(im: &Rgba, center: (i32, i32), r: i32, phase: i32) -> Rgba {
    let mut out = im.clone();
    let w = im.w.max(1) as usize;
    for (i, p) in out.px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if p[3] == 0 {
            continue;
        }
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        // Корень — чтобы и теневая сторона планеты читалась.
        let light = 0.30 * f32::from(p[0]) + 0.59 * f32::from(p[1]) + 0.11 * f32::from(p[2]);
        let light = (light / 255.0).sqrt();
        let d = ((x - center.0) as f32).hypot((y - center.1) as f32);
        let rim = (1.0 - (r as f32 - 1.5 - d).abs() / 2.5).clamp(0.0, 1.0);
        let scan = if (y + phase).rem_euclid(SCAN) == 0 {
            0.35
        } else {
            1.0
        };
        let bright = (0.40 + 0.95 * light + 0.5 * rim).min(1.25);
        for (c, k) in p.iter_mut().zip(COLOR) {
            *c = (255.0 * k * bright).min(255.0) as u8;
        }
        let a = ((0.28 + 0.42 * light) * scan).max(0.75 * rim);
        p[3] = (f32::from(p[3]) * a) as u8;
    }
    out
}

/// Круглая точка дорожки со стороной `n` — как точки пути игры, бирюзовая.
fn dot(n: u32) -> Rgba {
    let c = (n as f32 - 1.0) / 2.0;
    let mut px = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let d = (x as f32 - c).hypot(y as f32 - c) / (n as f32 / 2.0);
            let shade = 1.15 - 0.45 * d;
            px.extend(COLOR.map(|k| (255.0 * k * shade).min(255.0) as u8));
            px.push((255.0 * ((1.0 - d) * 2.2).clamp(0.0, 0.85)) as u8);
        }
    }
    Rgba { w: n, h: n, px }
}

/// Место на дорожке через `at` шагов от её начала.
fn track_at(track: &[[f32; 2]], at: f32) -> Option<[f32; 2]> {
    let i = at.max(0.0) as usize;
    let (Some(a), Some(b)) = (track.get(i), track.get(i + 1)) else {
        return track.last().copied();
    };
    let t = at.max(0.0) - i as f32;
    Some([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
}

/// Точки дорожки: положение и крупная ли (конец суток). Кончается снаружи диска радиуса `r` в последнем положении и
/// начинается снаружи диска у места планеты сейчас — `now` шагов от начала дорожки; между точками — не меньше `gap`,
/// единицы мира. Отсчёт — от конца: пока планета идёт по дорожке, точки впереди стоят.
pub(super) fn track_marks(
    track: &[[f32; 2]],
    step: u32,
    now: f32,
    r: f32,
    gap: f32,
) -> Vec<([f32; 2], bool)> {
    let (Some(from), Some(&to)) = (track_at(track, now), track.last()) else {
        return Vec::new();
    };
    let d = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let clear = |p: [f32; 2]| d(p, from) > r && d(p, to) > r;
    let step = step.max(1) as usize;
    let mut out: Vec<([f32; 2], bool)> = Vec::new();
    let mut prev = to;
    for (i, w) in track.windows(2).enumerate().rev() {
        // Между соседними положениями — по прямой: за двадцатую долю суток дуга от неё не отличается.
        let n = (d(w[0], w[1]) / gap.max(0.01)).ceil().clamp(1.0, 64.0) as usize;
        for k in (0..n).rev() {
            let t = k as f32 / n as f32;
            if i as f32 + t <= now {
                break;
            }
            let p = [
                w[0][0] + (w[1][0] - w[0][0]) * t,
                w[0][1] + (w[1][1] - w[0][1]) * t,
            ];
            let day = k == 0 && i.is_multiple_of(step);
            if !clear(p) || !day && d(p, prev) < gap {
                continue;
            }
            // Крупная точка вытесняет слишком близкую мелкую.
            if day && out.last().is_some_and(|q| !q.1 && d(q.0, p) < gap) {
                out.pop();
            }
            out.push((p, day));
            prev = p;
        }
    }
    out.reverse();
    out
}

impl Game {
    /// Планета посадки «фактического» пути: дорожка по орбите от места планеты сейчас (`now` шагов от начала) и
    /// голограмма в её конце.
    pub(super) fn draw_path_planet(
        &mut self,
        gfx: &mut Gfx,
        out: &mut Vec<Draw>,
        g: &PathPlanet,
        now: f32,
        p: &PlanetInfo,
    ) {
        let (Some(from), Some(&to)) = (track_at(&g.track, now), g.track.last()) else {
            return;
        };
        let radius = p.draw_r();
        for (at, day) in track_marks(
            &g.track,
            g.step,
            now,
            radius as f32 + 6.0,
            GAP / self.zoom.max(0.01),
        ) {
            let (key, side) = if day {
                ("holo:day", 8)
            } else {
                ("holo:dot", 6)
            };
            let t = match self.tex.get(key) {
                Some(&Some(t)) => t,
                _ => {
                    let t = gfx.picture(None, dot(side), false);
                    self.tex.insert(key.into(), Some(t));
                    t
                }
            };
            let c = self.to_screen(gfx, at[0], at[1]);
            let half = side as f32 / 2.0;
            out.push(sprite(t, c, (half, half), 1.0));
        }
        if (to[0] - from[0]).hypot(to[1] - from[1]) * self.zoom < NEAR {
            return;
        }
        let at = self.to_screen(gfx, to[0], to[1]);
        // Едва заметное мерцание.
        let glow = 0.92 + 0.08 * (self.now_ms as f32 / 260.0).sin();
        let r = radius as f32 * self.zoom;
        let rim = [COLOR[0], COLOR[1], COLOR[2], 0.35 * glow];
        Self::ring(gfx, out, at.0, at.1, r + 5.0, 5.0, rim);
        let start = out.len();
        if self.draw_planet_station(gfx, out, p.id, at) {
            for d in &mut out[start..] {
                d.inst.color = [COLOR[0], COLOR[1], COLOR[2], 0.5 * glow];
            }
            return;
        }
        let key = sky::planet_key(p, &crate::screens::settings::live());
        if self.holo_want.insert(key.clone(), radius).is_none() {
            // Копия соберётся со следующей картинкой планеты: заказать её, даже если планета не вращается.
            self.p_last.remove(&key);
        }
        if let Some(&(t, (cx, cy))) = self.holo_tex.get(&key) {
            let (w, h) = gfx.tex_size(t);
            let c = (
                at.0 + (w / 2.0 - cx as f32) * self.zoom,
                at.1 + (h / 2.0 - cy as f32) * self.zoom,
            );
            out.push(sprite(
                t,
                c,
                (w / 2.0 * self.zoom, h / 2.0 * self.zoom),
                glow,
            ));
        }
    }

    /// Готова новая картинка планеты: обновить её голограмму, если та показана.
    pub(super) fn take_hologram(
        &mut self,
        gfx: &mut Gfx,
        key: &str,
        im: &Rgba,
        center: (i32, i32),
    ) {
        let Some(&r) = self.holo_want.get(key) else {
            return;
        };
        let phase = (self.now_ms / 90) as i32;
        let t = gfx.picture(
            self.holo_tex.get(key).map(|v| v.0),
            hologram(im, center, r, phase),
            false,
        );
        self.holo_tex.insert(key.into(), (t, center));
    }
}

fn sprite(tex: crate::gfx::TexId, c: (f32, f32), half: (f32, f32), alpha: f32) -> Draw {
    Draw {
        tex,
        pipe: Pipe::Sprite,
        inst: Inst {
            center: [c.0, c.1],
            half: [half.0, half.1],
            rot: 0.0,
            color: [1.0, 1.0, 1.0, alpha],
            extra: [0.0; 4],
            uv: [0.0, 0.0, 1.0, 1.0],
        },
    }
}
