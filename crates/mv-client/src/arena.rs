//! Арена аркады на экране: заливка — треугольники групп ячейки точки наблюдения с цветами вершин из блоков анимированных цветов; стены-дуги — отрезки в
//! 1 пиксель с переходом цвета, обе точки перед горизонтом; фон — картинка `2bg1…3` по центру поля.
//! Точки на экране — `центр поля + Round(проекция)`.
//!
//! Без `.opt` остаётся приближение: треугольники лицом к камере со всеми вершинами в поле зрения.
//! Фон собирается из прямоугольников одного изображения. У образца без окна номер фона 1.

use crate::gfx::{self, Vert};
use mv_arcade::colors::{Colors, rgba};
use mv_arcade::map::Map;
use mv_arcade::opt::Opt;
use mv_arcade::sphere::to_xyz;
use mv_arcade::view::Camera;

/// Точка карты `i` в пространстве шара.
fn map_point(map: &Map, i: i32) -> Option<[f64; 3]> {
    let p = map.points.get(usize::try_from(i).ok()?)?;
    Some(to_xyz(f64::from(p.lon), f64::from(p.polar), f64::from(p.r)))
}

/// Точка шара на экране и её глубина.
fn on_screen(cam: &Camera, centre: (f32, f32), xyz: [f64; 3]) -> Option<([f32; 2], f64)> {
    let s = cam.project(xyz)?;
    let at = [
        centre.0 + s.x.round_ties_even() as f32,
        centre.1 + s.y.round_ties_even() as f32,
    ];
    Some((at, s.depth))
}

/// Заливка кадра арены — треугольники. Центр поля — середина экрана `size`. Стены-дуги — [`walls`]: между ними лежат
/// полосы прочности.
pub fn mesh(
    map: &Map,
    colors: &Colors,
    opt: Option<&Opt>,
    cam: &Camera,
    size: (f32, f32),
) -> Vec<Vert> {
    let centre = (size.0 / 2.0, size.1 / 2.0);
    let point = |i| map_point(map, i);
    let screen = |xyz| on_screen(cam, centre, xyz);
    let mut out = Vec::new();
    let tri = |t: &mv_arcade::map::Tri, out: &mut Vec<Vert>| {
        let mut v = [Vert::default(); 3];
        for (k, &(pi, c)) in t.v.iter().enumerate() {
            let Some((pos, _)) = point(pi).and_then(screen) else {
                return;
            };
            v[k] = Vert {
                pos,
                color: rgba(colors.get(c)),
            };
        }
        out.extend(v);
    };
    match opt.and_then(|o| o.cell(cam.at.lon, cam.at.polar).map(|c| (o, c))) {
        Some((o, cell)) => {
            for &g in &cell.groups {
                for &t in o.groups.get(usize::from(g)).map_or(&[][..], |g| &g.tris) {
                    if let Some(t) = map.tris.get(usize::from(t)) {
                        tri(t, &mut out);
                    }
                }
            }
        }
        None => {
            let eye = to_xyz(cam.at.lon, cam.at.polar, cam.dist);
            let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
            let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            for t in &map.tris {
                let ps: Option<Vec<[f64; 3]>> = t.v.iter().map(|&(pi, _)| point(pi)).collect();
                let Some(ps) = ps else { continue };
                let seen = ps.iter().all(|&p| dot(sub(p, eye), p) < 0.0);
                let (ab, ac) = (sub(ps[1], ps[0]), sub(ps[2], ps[0]));
                let n = [
                    ab[1] * ac[2] - ab[2] * ac[1],
                    ab[2] * ac[0] - ab[0] * ac[2],
                    ab[0] * ac[1] - ab[1] * ac[0],
                ];
                if seen && dot(n, sub(eye, ps[0])) < 0.0 {
                    tri(t, &mut out);
                }
            }
        }
    }
    out
}

/// Стены-дуги: обе точки перед горизонтом; отрезок шириной 1 пиксель — два треугольника.
pub fn walls(map: &Map, colors: &Colors, cam: &Camera, centre: (f32, f32), out: &mut Vec<Vert>) {
    let horizon = cam.depth_of(cam.horizon_z(0.0));
    for w in &map.walls {
        let Some((c0, c1)) = w.colors else { continue };
        let ends = [w.a, w.b].map(|i| map_point(map, i).and_then(|p| on_screen(cam, centre, p)));
        let [Some((a, da)), Some((b, db))] = ends else {
            continue;
        };
        if da >= horizon || db >= horizon {
            continue;
        }
        wall_line(out, a, b, rgba(colors.get(c0)), rgba(colors.get(c1)));
    }
}

fn wall_line(out: &mut Vec<Vert>, a: [f32; 2], b: [f32; 2], ca: [f32; 4], cb: [f32; 4]) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
    let (nx, ny) = (-dy / len * 0.5, dx / len * 0.5);
    let q = |p: [f32; 2], s: f32, c| Vert {
        pos: [p[0] + nx * s, p[1] + ny * s],
        color: c,
    };
    out.extend([
        q(a, 1.0, ca),
        q(a, -1.0, ca),
        q(b, 1.0, cb),
        q(b, 1.0, cb),
        q(a, -1.0, ca),
        q(b, -1.0, cb),
    ]);
}

pub fn barrier_lines(
    walls: &[mv_arcade::battle::SolidWall],
    cam: &Camera,
    centre: (f32, f32),
    out: &mut Vec<Vert>,
) {
    let horizon = cam.horizon_z(0.0);
    for wall in walls.iter().filter(|w| w.barrier && w.solid) {
        for (height, argb) in [(0., 0x30ffac00), (20., 0x40ffdb00), (40., 0x20ffac00)] {
            let ends = [wall.a, wall.b].map(|point| {
                let scale = 1. + height / cam.radius;
                let p = cam.project(point.map(|v| v * scale))?;
                (p.z < horizon).then_some([
                    centre.0 + p.x.round_ties_even() as f32,
                    centre.1 + p.y.round_ties_even() as f32,
                ])
            });
            if let [Some(a), Some(b)] = ends {
                let c = rgba(argb);
                wall_line(out, a, b, c, c);
            }
        }
    }
}

/// Фон арены `Bm.FormAB2.2bg<n>` по файлу `path` из `CacheData`. Один кадр — перестроен под экран `size`, как большие фоны; несколько — все кадры на одном холсте.
pub(crate) fn background(
    vfs: &mv_data::Vfs,
    path: &str,
    size: (i32, i32),
) -> Option<mv_media::Rgba> {
    let d = vfs.read(path).ok()?;
    let g = mv_media::gai::Gai::parse(&d).ok()?;
    if g.frames() == 1 {
        let to = (size.0.max(1) as u32, size.1.max(1) as u32);
        let im = g.canvas_frame(0).ok()?;
        if let Some(out) = mv_media::cover::cover(&im, to, false) {
            return Some(out);
        }
    }
    let mut out = mv_media::Rgba::new(g.w, g.h);
    for i in 0..g.frames() {
        let f = g.shown_frame(i).ok()?;
        for y in 0..f.h {
            for x in 0..f.w {
                let c = f.get(x, y);
                if c[3] != 0 {
                    out.put(i64::from(x), i64::from(y), c);
                }
            }
        }
    }
    Some(out)
}

/// Показ боя без окна (`--arcade-preview <файл карты или ключ арены>`): первый такт вида боя (цвета — кадр 1) с
/// экраном `ML.AB` на образце боя ([`crate::arcade_view::demo`]); снимок кадра в `shot`.
/// `MV_AB_OUTCOME=win|lose` — показать панель итога.
pub fn preview(
    dir: &std::path::Path,
    lang: &str,
    file: &str,
    shot: Option<&std::path::Path>,
    size: (u32, u32),
) -> anyhow::Result<()> {
    use crate::screens::arcade::Outcome;
    let mut v = crate::arcade_view::ArcadeView::open(
        dir,
        lang,
        file,
        (size.0 as i32, size.1 as i32),
        false,
        crate::audio::Audio::off(),
    )?;
    v.freeze = true;
    v.set_outcome(match std::env::var("MV_AB_OUTCOME").as_deref() {
        Ok("win") => Some(Outcome::Win),
        Ok("lose") => Some(Outcome::Lose),
        _ => None,
    });
    let mut g = gfx::Gfx::headless(size.0, size.1)?;
    crate::arcade_view::run_headless(&mut v, &mut g, shot)
}
