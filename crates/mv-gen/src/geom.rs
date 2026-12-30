/// Точка `(x, y)`.
pub type P = [f32; 2];
/// Отрезок: начало `(x1, y1)`, конец `(x2, y2)` — как в сейве.
pub type Seg = [f32; 4];

pub fn seg(a: P, b: P) -> Seg {
    [a[0], a[1], b[0], b[1]]
}

pub fn start(s: &Seg) -> P {
    [s[0], s[1]]
}

pub fn end(s: &Seg) -> P {
    [s[2], s[3]]
}

/// Отрезок в обратную сторону.
pub fn rev(s: &Seg) -> Seg {
    [s[2], s[3], s[0], s[1]]
}

/// `Round` Delphi: к ближайшему, половина — к чётному.
pub fn round(x: f32) -> i32 {
    x.round_ties_even() as i32
}

/// `x · k` с константой двойной точности `k`, результат — в `f32`.
pub fn mul(x: f32, k: f64) -> f32 {
    (f64::from(x) * k) as f32
}

/// Почти равны: обе координаты ближе 0,1.
pub fn near(p: P, q: P) -> bool {
    f64::from((p[0] - q[0]).abs()) < 0.1 && f64::from((p[1] - q[1]).abs()) < 0.1
}

/// Отрезки почти равны: концы почти равны в том же или в обратном порядке.
pub fn seg_near(a: &Seg, b: &Seg) -> bool {
    (near(start(a), start(b)) && near(end(a), end(b)))
        || (near(start(a), end(b)) && near(end(a), start(b)))
}

/// Расстояние `√(dx² + dy²)` в `f32`.
pub fn dist(p: P, q: P) -> f32 {
    let dx = p[0] - q[0];
    let dy = p[1] - q[1];
    (dx * dx + dy * dy).sqrt()
}

/// Целое расстояние — `Round` расстояния.
pub fn idist(p: P, q: P) -> i32 {
    round(dist(p, q))
}

/// Сторона точки `p` относительно прямой из `o` с направлением `d`: `s = (p − o) · (−dy, dx)`.
fn side(o: P, d: P, p: P) -> f32 {
    (p[0] - o[0]) * (-d[1]) + (p[1] - o[1]) * d[0]
}

/// «Слева» — `s > 0`.
fn left(o: P, d: P, p: P) -> bool {
    side(o, d, p) > 0.0
}

/// Уравнение прямой через `p`, `q`: `A·x + B·y + C = 0`.
fn line(p: P, q: P) -> (f32, f32, f32) {
    let (a, b) = if (p[0] - q[0]).abs() < (p[1] - q[1]).abs() {
        (1.0, (p[0] - q[0]) / (q[1] - p[1]))
    } else {
        ((p[1] - q[1]) / (q[0] - p[0]), 1.0)
    };
    (a, b, -a * p[0] - b * p[1])
}

/// Пересечение прямых (1) и (2); нулевой знаменатель даёт 10²⁰.
fn cross_lines(l1: (f32, f32, f32), l2: (f32, f32, f32)) -> P {
    let (a1, b1, c1) = l1;
    let (a2, b2, c2) = l2;
    let dx = a2 * b1 - a1 * b2;
    let dy = a1 * b2 - a2 * b1;
    let x = if dx == 0.0 {
        1e20
    } else {
        (b2 * c1 - b1 * c2) / dx
    };
    let y = if dy == 0.0 {
        1e20
    } else {
        (a2 * c1 - a1 * c2) / dy
    };
    [x, y]
}

/// Отрезок `ab` пересекает отрезок `cd`: `a`, `b` по разные стороны прямой `c→d` («слева» у одного и не «слева» у
/// другого) и `c`, `d` — по разные стороны прямой `a→b`.
pub fn seg_cross(a: P, b: P, c: P, d: P) -> bool {
    let dcd = [d[0] - c[0], d[1] - c[1]];
    let dab = [b[0] - a[0], b[1] - a[1]];
    left(c, dcd, a) != left(c, dcd, b) && left(a, dab, c) != left(a, dab, d)
}

/// Точка пересечения отрезков `ab` и `cd` — пересечение прямых `cd` и `ab`, в этом порядке.
pub fn seg_point(a: P, b: P, c: P, d: P) -> P {
    cross_lines(line(c, d), line(a, b))
}

/// Рёбра многоугольника: вершина `k` → `k+1`, последняя → первая.
pub fn edges(poly: &[P]) -> Vec<Seg> {
    let n = poly.len();
    (0..n).map(|k| seg(poly[k], poly[(k + 1) % n])).collect()
}

/// Многоугольник содержит точку: точка в замкнутой рамке вершин и ни для одного ребра не «справа». Пустой многоугольник
/// («головной» сетки) содержит только `(0, 0)`.
pub fn contains(poly: &[P], p: P) -> bool {
    if poly.is_empty() {
        return p == [0.0, 0.0];
    }
    let (mut x0, mut y0, mut x1, mut y1) = (poly[0][0], poly[0][1], poly[0][0], poly[0][1]);
    for v in poly {
        x0 = x0.min(v[0]);
        y0 = y0.min(v[1]);
        x1 = x1.max(v[0]);
        y1 = y1.max(v[1]);
    }
    if p[0] < x0 || p[0] > x1 || p[1] < y0 || p[1] > y1 {
        return false;
    }
    let n = poly.len();
    (0..n).all(|k| {
        let o = poly[k];
        let q = poly[(k + 1) % n];
        side(o, [q[0] - o[0], q[1] - o[1]], p) >= 0.0
    })
}

/// Расстояние от точки `p` до отрезка `ab`: если `a`, `b` по разные стороны прямой `p → p + n` (`n` — нормаль
/// отрезка), — до пересечения прямых `ab` и `p(p + n)`, иначе меньшее из `|pa|`, `|pb|`.
pub fn dist_seg(p: P, a: P, b: P) -> f32 {
    let n = [-(b[1] - a[1]), b[0] - a[0]];
    if left(p, n, a) != left(p, n, b) {
        let q = [p[0] + n[0], p[1] + n[1]];
        dist(p, cross_lines(line(a, b), line(p, q)))
    } else {
        dist(p, a).min(dist(p, b))
    }
}

/// Площадь многоугольника веером от первой вершины.
pub fn area(poly: &[P]) -> f32 {
    let mut total = 0.0f32;
    for k in 1..poly.len().saturating_sub(1) {
        let (p0, m, l) = (poly[0], poly[k], poly[k + 1]);
        let mut a = dist(p0, m);
        let b = dist(p0, l);
        let c = dist(m, l);
        if a == 0.0 {
            a = 1.0;
        }
        let mut s = a * a + b * b - c * c;
        if s < 0.0 {
            s = 0.01;
        }
        s = b * b - s * s / (4.0 * a * a);
        if s < 0.0 {
            s = 0.01;
        }
        total += 0.5 * s.sqrt() * a;
    }
    total
}

/// Граница набора многоугольников: по порядку `Г := [рёбра Г, которых нет в Р] ++ [рёбра Р, которых нет в Г]`;
/// «нет» — нет почти равного отрезка. Направление рёбер сохраняется, порядок важен.
pub fn boundary<'a>(polys: impl IntoIterator<Item = &'a [P]>) -> Vec<Seg> {
    let mut g: Vec<Seg> = Vec::new();
    for poly in polys {
        let r = edges(poly);
        let mut next: Vec<Seg> = g
            .iter()
            .filter(|e| !r.iter().any(|f| seg_near(e, f)))
            .copied()
            .collect();
        next.extend(r.iter().filter(|f| !g.iter().any(|e| seg_near(e, f))));
        g = next;
    }
    g
}

/// Упорядочить цепочку рёбер: за ребром `i` встаёт первое `j > i`, начало которого почти равно концу `i`, или
/// конец — тогда ребро `j` переворачивается.
pub fn chain(e: &mut [Seg]) {
    let n = e.len();
    for i in 0..n.saturating_sub(1) {
        let tail = end(&e[i]);
        let mut found = None;
        for (j, s) in e.iter_mut().enumerate().skip(i + 1) {
            if near(start(s), tail) {
                found = Some(j);
                break;
            }
            if near(end(s), tail) {
                *s = rev(s);
                found = Some(j);
                break;
            }
        }
        if let Some(j) = found {
            e.swap(i + 1, j);
        }
    }
}
