//! Скрытие созвездия 20: его поглощает сосед с наименьшей оценкой «уродливости» стыка,
//! общие вершины подправляются, контуры склеиваются. Генераторов случайных чисел нет — только геометрия в `f32`.

use crate::geom::{P, Seg, end, near, seg_near, start};
use crate::layout::Const;

/// Созвездие 20 — последнее.
const HIDDEN: usize = 19;

/// `X(A, B, P) = (Bx − Ax)(By − Py) − (By − Ay)(Bx − Px)`.
fn x(a: P, b: P, p: P) -> f32 {
    (b[0] - a[0]) * (b[1] - p[1]) - (b[1] - a[1]) * (b[0] - p[0])
}

/// Точка строго внутри треугольника `abc`.
fn strictly_inside(a: P, b: P, c: P, p: P) -> bool {
    let (d1, d2, d3) = (x(a, b, p), x(b, c, p), x(c, a, p));
    (d1 > 0.0 && d2 > 0.0 && d3 > 0.0) || (d1 < 0.0 && d2 < 0.0 && d3 < 0.0)
}

/// Точка внутри треугольника или на его границе.
fn inside_or_on(a: P, b: P, c: P, p: P) -> bool {
    let (d1, d2, d3) = (x(a, b, p), x(b, c, p), x(c, a, p));
    (d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0) || (d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0)
}

fn has(edges: &[Seg], e: &Seg) -> bool {
    edges.iter().any(|f| seg_near(e, f))
}

/// Обход объединения созвездия 20 и соседа `c`: цепочка точек по рёбрам, точное сравнение концов.
fn traverse(h: &[Seg], c: &[Seg]) -> Vec<P> {
    let mine: Vec<Seg> = h.iter().filter(|e| !has(c, e)).copied().collect();
    let theirs: Vec<Seg> = c.iter().filter(|e| !has(h, e)).copied().collect();
    let Some(first) = mine.first() else {
        return vec![];
    };
    let mut pts = vec![start(first), end(first)];
    'outer: loop {
        let before = pts.len();
        for e in mine.iter().chain(&theirs) {
            let last = pts[pts.len() - 1];
            let prev = pts[pts.len() - 2];
            if start(e) == last && end(e) != prev {
                pts.push(end(e));
            } else if end(e) == last && start(e) != prev {
                pts.push(start(e));
            } else {
                continue;
            }
            if pts[pts.len() - 1] == pts[0] {
                pts.pop();
                break 'outer;
            }
        }
        if pts.len() == before {
            break;
        }
    }
    pts
}

/// Ухо `i`: `(A = i, C = i + 1, B = i + 2)` по кругу.
fn ear(p: &[P], i: usize) -> (P, P, P) {
    let n = p.len();
    (p[i % n], p[(i + 1) % n], p[(i + 2) % n])
}

fn no_points_inside(p: &[P], i: usize) -> bool {
    let n = p.len();
    let (a, c, b) = ear(p, i);
    (0..n)
        .filter(|&j| j != i % n && j != (i + 1) % n && j != (i + 2) % n)
        .all(|j| !strictly_inside(a, c, b, p[j]))
}

/// «Полная» площадь разрезанием на уши.
fn area_full(mut p: Vec<P>, mid: P) -> f32 {
    let mut total = 0.0f32;
    while p.len() > 2 {
        let n = p.len();
        let found = (0..n).find(|&i| {
            let (a, c, b) = ear(&p, i);
            no_points_inside(&p, i) && (x(a, b, c) * x(a, b, mid) <= 0.0 || n == 3)
        });
        let Some(i) = found else {
            break;
        };
        let (a, c, b) = ear(&p, i);
        total += x(a, b, c).abs() / 2.0;
        p.remove((i + 1) % n);
    }
    total
}

/// Площадь с первым ухом, снятым без площади: «без ограничений» и «со звёздами».
fn area_first_cut(p: &[P], mid: P, stars: Option<&[P]>) -> f32 {
    let n = p.len();
    let first = (0..n).find(|&i| {
        let (a, c, b) = ear(p, i);
        x(a, b, c) * x(a, b, mid) >= 0.0
            && !strictly_inside(a, c, b, mid)
            && stars.is_none_or(|s| s.iter().all(|&z| !strictly_inside(a, c, b, z)))
    });
    let mut q = p.to_vec();
    if let Some(i) = first {
        q.remove((i + 1) % n);
    }
    area_full(q, mid)
}

/// Середина рамки общих рёбер.
fn mid_of(edges: &[Seg]) -> P {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for e in edges {
        for p in [start(e), end(e)] {
            x0 = x0.min(p[0]);
            y0 = y0.min(p[1]);
            x1 = x1.max(p[0]);
            y1 = y1.max(p[1]);
        }
    }
    [(x0 + x1) / 2.0, (y0 + y1) / 2.0]
}

fn is_vertex(edges: &[Seg], p: P) -> bool {
    edges.iter().any(|e| near(start(e), p) || near(end(e), p))
}

/// Заменить вершину `c` на `n` (точное сравнение) в контуре и треугольниках.
fn replace(k: &mut Const, c: P, n: P) {
    for e in k.contour.iter_mut() {
        if start(e) == c {
            e[0] = n[0];
            e[1] = n[1];
        }
        if end(e) == c {
            e[2] = n[0];
            e[3] = n[1];
        }
    }
    for t in k.triangles.iter_mut() {
        for v in t.iter_mut() {
            if *v == c {
                *v = n;
            }
        }
    }
}

/// Скрытые копии и поглотитель после скрытия.
#[derive(Clone, Debug, Default)]
pub struct Hidden {
    /// Поглотитель.
    pub absorber: Option<usize>,
    /// Скрытые контур и треугольники созвездия 20 и поглотителя.
    pub hidden: Vec<(usize, Vec<Seg>, Vec<Vec<P>>)>,
}

/// Скрыть созвездие 20 в `cs`; `stars` — все звёзды галактики.
pub fn hide(cs: &mut [Const], stars: &[P]) -> Hidden {
    let h = cs[HIDDEN].contour.clone();
    let neighbors: Vec<usize> = (0..cs.len())
        .filter(|&c| c != HIDDEN && cs[c].contour.iter().any(|e| has(&h, e)))
        .collect();
    let mut best: Option<(f32, usize, Vec<P>)> = None;
    for &c in &neighbors {
        let common: Vec<Seg> = h
            .iter()
            .filter(|e| has(&cs[c].contour, e))
            .copied()
            .collect();
        let mid = mid_of(&common);
        let pts = traverse(&h, &cs[c].contour);
        if pts.len() < 3 {
            continue;
        }
        let full = area_full(pts.clone(), mid);
        let free = area_first_cut(&pts, mid, None);
        let with_stars = area_first_cut(&pts, mid, Some(stars));
        let score = if full != 0.0 {
            ((free - with_stars) * 0.5 + (with_stars - full)) / full
        } else {
            f32::MAX
        };
        if best.as_ref().is_none_or(|(s, _, _)| score < *s) {
            best = Some((score, c, pts));
        }
    }
    let Some((_, t, mut b)) = best else {
        return Hidden::default();
    };
    // Сдвиг вершин.
    let n = b.len();
    for i in 0..n {
        let (a, mut c, bb) = ear(&b, i);
        if x(a, bb, c) == 0.0 {
            continue;
        }
        for k in 0..cs.len() {
            if k == t || k == HIDDEN {
                continue;
            }
            let ce = &cs[k].contour;
            if !(is_vertex(ce, a) && is_vertex(ce, bb) && is_vertex(ce, c)) {
                continue;
            }
            if stars.iter().any(|&z| inside_or_on(a, bb, c, z)) {
                continue;
            }
            let mut np = [a[0] - (bb[1] - c[1]), a[1] + (bb[0] - c[0])];
            for e in &cs[HIDDEN].contour {
                if start(e) == a || end(e) == a || start(e) == bb || end(e) == bb {
                    continue;
                }
                if start(e) == c {
                    np = end(e);
                } else if end(e) == c {
                    np = start(e);
                }
            }
            // Пересечение прямой AB с прямой CN: точка `A + (B − A)·t` в двойной точности, затем округление в `f32`; почти параллельны (квадрат определителя ≤ 0,01) — середина AB.
            let f = f64::from;
            let (d1, d2) = (
                [f(bb[0] - a[0]), f(bb[1] - a[1])],
                [f(np[0] - c[0]), f(np[1] - c[1])],
            );
            let det = d1[0] * d2[1] - d1[1] * d2[0];
            let nn = if det * det > 0.01 {
                let t = (f(c[0] - a[0]) * d2[1] - f(c[1] - a[1]) * d2[0]) / det;
                [(f(a[0]) + d1[0] * t) as f32, (f(a[1]) + d1[1] * t) as f32]
            } else {
                [(a[0] + bb[0]) / 2.0, (a[1] + bb[1]) / 2.0]
            };
            for j in [k, t, HIDDEN] {
                replace(&mut cs[j], c, nn);
            }
            c = nn;
            b[(i + 1) % n] = nn;
        }
    }
    // Перестройка.
    let mut out = Hidden {
        absorber: Some(t),
        hidden: Vec::new(),
    };
    for j in [HIDDEN, t] {
        let rc: Vec<Seg> = cs[j].contour.iter().rev().copied().collect();
        out.hidden.push((j, rc, cs[j].triangles.clone()));
    }
    let hc = cs[HIDDEN].contour.clone();
    let tc = cs[t].contour.clone();
    let h_rest: Vec<Seg> = hc.iter().filter(|e| !has(&tc, e)).copied().collect();
    let t_rest: Vec<Seg> = tc.iter().filter(|e| !has(&hc, e)).copied().collect();
    let mut pool: Vec<Seg> = t_rest
        .into_iter()
        .chain(h_rest)
        .filter(|e| start(e) != end(e))
        .collect();
    let mut chain: Vec<Seg> = Vec::new();
    if !pool.is_empty() {
        chain.push(pool.remove(0));
    }
    while !pool.is_empty() {
        let before = pool.len();
        let mut i = pool.len();
        while i > 0 {
            i -= 1;
            let e = pool[i];
            let last = chain[chain.len() - 1];
            let first = chain[0];
            let touches = |a: &Seg, b: &Seg| {
                start(a) == start(b) || start(a) == end(b) || end(a) == start(b) || end(a) == end(b)
            };
            if touches(&e, &last) {
                chain.push(pool.remove(i));
            } else if touches(&e, &first) {
                chain.insert(0, pool.remove(i));
            }
        }
        if pool.len() == before {
            chain.append(&mut pool);
        }
    }
    cs[t].contour = chain;
    let extra = std::mem::take(&mut cs[HIDDEN].triangles);
    cs[t].triangles.extend(extra);
    cs[HIDDEN].contour.clear();
    out
}
