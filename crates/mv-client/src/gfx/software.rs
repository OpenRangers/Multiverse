//! Программный вывод. Каждый слой смешивается с уже
//! округлённым значением в буфере 565. Поверхность окна получает готовый кадр.
use super::{Draw, Gfx, Pipe, Tex, Vert};

fn pack(c: [f32; 4]) -> u16 {
    let q = |i: usize, m: f32| (c[i].clamp(0., 1.) * m).trunc() as u16;
    (q(0, 31.) << 11) | (q(1, 63.) << 5) | q(2, 31.)
}
// В отличие от заданных числом цветов, у точек картинки в 565 остаются старшие
// разряды каждого канала. Повторная запись уже раскрытого 565 не должна затемнять его.
fn texture565(pixel: &[u8]) -> u16 {
    (u16::from(pixel[0] >> 3) << 11) | (u16::from(pixel[1] >> 2) << 5) | u16::from(pixel[2] >> 3)
}

fn over(dst: &mut u16, src: u16, alpha: f32) {
    if alpha <= 0. {
        return;
    }
    if alpha >= 1. {
        *dst = src;
        return;
    }
    let a = (alpha * 255.).round() as u32;
    let channel = |n: u32, mask: u32| {
        let v = (u32::from(src) >> n) & mask;
        let d = (u32::from(*dst) >> n) & mask;
        (((a * v + (255 - a) * d + 127) / 255) << n) as u16
    };
    *dst = channel(11, 31) | channel(5, 63) | channel(0, 31);
}
// При обоих направлениях масштабирования фон города фильтруется перед записью
// в RGB565. У сплошной заливки нет соседних точек.
fn resampled_axis(texels: u32, span: f32, pixels: f32) -> bool {
    texels > 1 && (span.abs() * texels as f32 - pixels).abs() > 0.5
}

// Координаты u,v отсчитываются от края, выборка — между центрами точек.
fn filtered_pixel(px: &[u8], width: u32, height: u32, u: f32, v: f32) -> [u8; 4] {
    let axis = |pos: f32, n: u32| {
        let x = (pos * n as f32 - 0.5).clamp(0., (n - 1) as f32);
        (x as u32, (x as u32 + 1).min(n - 1), x.fract())
    };
    let (x0, x1, fx) = axis(u, width);
    let (y0, y1, fy) = axis(v, height);
    std::array::from_fn(|c| {
        let at = |x, y| f32::from(px[((y * width + x) * 4u32) as usize + c]);
        let row = |y| at(x0, y) * (1. - fx) + at(x1, y) * fx;
        (row(y0) * (1. - fy) + row(y1) * fy).round() as u8
    })
}

struct Buffer<'a> {
    w: usize,
    pixels: &'a mut [u16],
}
impl Buffer<'_> {
    fn bounds(
        &self,
        min: [f32; 2],
        max: [f32; 2],
    ) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let dim = |i: usize, n: usize| (min[i].floor() as usize)..(max[i].ceil() as usize).min(n);
        (dim(0, self.w), dim(1, self.pixels.len() / self.w))
    }
    fn triangle(&mut self, [a, b, c]: [Vert; 3]) {
        let edge = |a: Vert, b: Vert, x: f32, y: f32| {
            (b.pos[0] - a.pos[0]) * (y - a.pos[1]) - (b.pos[1] - a.pos[1]) * (x - a.pos[0])
        };
        let area = edge(a, b, c.pos[0], c.pos[1]);
        if area == 0. {
            return;
        }
        let (xs, ys) = self.bounds(
            std::array::from_fn(|i| a.pos[i].min(b.pos[i]).min(c.pos[i])),
            std::array::from_fn(|i| a.pos[i].max(b.pos[i]).max(c.pos[i])),
        );
        for y in ys {
            for x in xs.clone() {
                let (u, v) = (x as f32 + 0.5, y as f32 + 0.5);
                let (p, q) = (edge(b, c, u, v) / area, edge(c, a, u, v) / area);
                let r = 1. - p - q;
                if p.min(q).min(r) < 0. {
                    continue;
                }
                let col = std::array::from_fn(|i| p * a.color[i] + q * b.color[i] + r * c.color[i]);
                over(&mut self.pixels[y * self.w + x], pack(col), col[3]);
            }
        }
    }
    fn sprite(&mut self, d: &Draw, t: &Tex) {
        let px = &t.pixels;
        let i = d.inst;
        let [cx, cy] = i.center;
        let [w, h] = i.half;
        if w == 0. || h == 0. || t.w == 0 || t.h == 0 {
            return;
        }
        let (sn, cs) = i.rot.sin_cos();
        let (rx, ry) = (
            w.abs() * cs.abs() + h.abs() * sn.abs(),
            w.abs() * sn.abs() + h.abs() * cs.abs(),
        );
        let (xs, ys) = self.bounds([cx - rx, cy - ry], [cx + rx, cy + ry]);
        let tint = pack(i.color);
        let filter = d.pipe == Pipe::Sprite
            && i.rot == 0.
            && w * 2. >= self.w as f32
            && h * 2. >= (self.pixels.len() / self.w) as f32
            && (resampled_axis(t.w, i.uv[2] - i.uv[0], w * 2.)
                || resampled_axis(t.h, i.uv[3] - i.uv[1], h * 2.));
        for y in ys {
            let dy = y as f32 + 0.5 - cy;
            for x in xs.clone() {
                let dx = x as f32 + 0.5 - cx;
                let (a, b) = ((cs * dx + sn * dy) / w, (cs * dy - sn * dx) / h);
                if !(-1.0..1.0).contains(&a) || !(-1.0..1.0).contains(&b) {
                    continue;
                }
                let target = &mut self.pixels[y * self.w + x];
                let mut alpha = i.color[3];
                let (u, v, light) = match d.pipe {
                    Pipe::Wave => {
                        let r = i.extra[0];
                        let dist = (a.hypot(b) * r).round_ties_even();
                        if dist > r || dist < r - 100. {
                            continue;
                        }
                        let t = dist - (r - 10.).max(0.);
                        let value = alpha * 255.
                            + if t > 0. {
                                -10. * t * t
                            } else if t > -10. {
                                10. * t
                            } else {
                                (t + 10.) * 3. - 100.
                            };
                        let p = (value / 255.).clamp(0., 1.);
                        let mut col = i.color;
                        for (c, end) in col.iter_mut().zip(&i.extra[1..]) {
                            *c += (end - *c) * p * p;
                        }
                        over(target, pack(col), p);
                        continue;
                    }
                    Pipe::Ring => {
                        let width = i.extra[0].max(0.0001);
                        let radius = a.hypot(b);
                        let opacity = if i.extra[1] > 0. {
                            u8::from(radius >= 1. - width) as f32
                        } else {
                            1. - (radius - (1. - width)).abs() / width
                        };
                        over(target, tint, opacity * alpha);
                        continue;
                    }
                    Pipe::Planet => {
                        let rr = a * a + b * b;
                        if rr > 1. {
                            continue;
                        }
                        let z = (1. - rr).sqrt();
                        let [ang, lx, ly, _] = i.extra;
                        let cos =
                            (a * lx + b * ly + 0.45 * z) / (lx * lx + ly * ly + 0.45 * 0.45).sqrt();
                        alpha *= ((1. - rr.sqrt()) * 40.).min(1.);
                        (
                            ((a.atan2(z) + ang) / std::f32::consts::TAU + 0.5).rem_euclid(1.),
                            b.asin() / std::f32::consts::PI + 0.5,
                            cos.max(0.) * 0.9 + 0.08,
                        )
                    }
                    _ => (
                        i.uv[0] + (a + 1.) * 0.5 * (i.uv[2] - i.uv[0]),
                        i.uv[1] + (b + 1.) * 0.5 * (i.uv[3] - i.uv[1]),
                        1.,
                    ),
                };
                let tx = ((u * t.w as f32) as u32).min(t.w - 1);
                let ty = ((v * t.h as f32) as u32).min(t.h - 1);
                let k = ((ty * t.w + tx) * 4) as usize;
                let filtered;
                let pixel = if filter {
                    filtered = filtered_pixel(px, t.w, t.h, u, v);
                    &filtered[..]
                } else {
                    &px[k..k + 4]
                };
                if d.pipe != Pipe::Planet {
                    alpha *= f32::from(pixel[3]) / 255.;
                }
                if alpha <= 0. {
                    continue;
                }
                let src = if t.w == 1 && t.h == 1 && px[..3] == [255, 255, 255] {
                    tint
                } else if light == 1. && i.color[..3] == [1.; 3] {
                    texture565(pixel)
                } else {
                    pack(std::array::from_fn(|j| {
                        f32::from(pixel[j]) / 255. * i.color[j] * light
                    }))
                };
                over(target, src, alpha);
            }
        }
    }
}
impl Gfx {
    pub(super) fn software(&mut self, draws: &[Draw], pixels: &mut Vec<u16>) {
        let (w, h) = (self.config.width as usize, self.config.height as usize);
        pixels.resize(w * h, 0);
        pixels.fill(0);
        self.mark(draws);
        for d in draws {
            if let Some(Some(t)) = self.texes.get_mut(d.tex) {
                t.wake();
            }
        }
        let mut buffer = Buffer { w, pixels };
        for d in draws {
            if d.pipe == Pipe::Mesh {
                let start = d.inst.extra[0] as usize;
                let count = d.inst.extra[1] as usize;
                if let Some(v) = self.mesh_cpu.get(start..start.saturating_add(count)) {
                    for tri in v.as_chunks::<3>().0 {
                        buffer.triangle(*tri);
                    }
                }
                continue;
            }
            let Some(tex) = self.texes.get(d.tex).and_then(Option::as_ref) else {
                continue;
            };
            buffer.sprite(d, tex);
        }
    }
}
