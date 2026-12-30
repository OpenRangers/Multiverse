//! Этап 1 генератора: зёрна звёзд, раскладка созвездий и звёзд, контуры, связи, фоны.
//!
//! Генераторы: галактики `Г` — зёрна звёзд, расстановка рас, фоны; системный `С`
//! (Delphi `Random`, [`Rng`]) — засевается зерном галактики в начале раскладки, дальше тянется без пересева (этап 2 его
//! продолжает). Звёзды и созвездия здесь нумеруются с нуля (номер = id − 1).

use crate::geom::{
    self, P, Seg, area, boundary, chain, contains, dist_seg, end, idist, mul, near, seg_cross,
    start,
};
use mv_core::Rng;
use mv_world::ai::rng::ShipRng;

/// Размер карты: ключей `Constellations.GalaxySizeX/Y` в `Lang.dat` нет — по умолчанию.
pub const W: f32 = 145.0;
pub const H: f32 = 100.0;
/// Звёзд и созвездий.
pub const STARS: usize = 73;
pub const CONSTS: usize = 20;
/// «Дальность дозаправки» `Д`.
pub const RANGE: i32 = 20;
/// Наименьшее расстояние между центрами созвездий `МинЦ`.
pub const MIN_CENTER: i32 = 17;
/// Пределы площади созвездия.
pub const MIN_AREA: f64 = 377.0;
pub const MAX_AREA: f64 = 1087.5;
/// Попыток раскладки созвездий и звёзд.
const CONST_TRIES: u32 = 1001;
const STAR_TRIES: u32 = 51;

/// Созвездие после этапа 1.
#[derive(Clone, Debug, Default)]
pub struct Const {
    pub center: P,
    /// Контур после упрощения — как в сейве.
    pub contour: Vec<Seg>,
    /// Треугольники `(Vk, Vk+1, центр)`.
    pub triangles: Vec<Vec<P>>,
    /// Соседи — номера созвездий, в порядке открытия (с роста областей, до упрощения).
    pub neighbors: Vec<usize>,
    /// Звёзды — номера, в порядке добавления.
    pub stars: Vec<usize>,
    /// Связи звёзд — пары номеров звёзд галактики, в порядке добавления.
    pub links: Vec<(usize, usize)>,
    /// Рамка контура: лево, верх, ширина, высота.
    pub rect: (i32, i32, i32, i32),
}

impl Const {
    /// Площадь — сумма треугольников.
    pub fn area(&self) -> f32 {
        self.triangles.iter().map(|t| area(t)).sum()
    }
}

/// Звезда после этапа 1.
#[derive(Clone, Debug, Default)]
pub struct Star {
    pub seed: i32,
    pub x: f32,
    pub y: f32,
    pub constellation: usize,
    pub bg: u8,
}

/// Итог этапа 1 и состояние генераторов для этапа 2.
#[derive(Clone, Debug)]
pub struct Layout {
    pub stars: Vec<Star>,
    pub consts: Vec<Const>,
    pub galaxy: ShipRng,
    pub system: Rng,
    /// Тяг галактики на раскладку, попыток созвездий и звёзд.
    pub layout_draws: u32,
    pub const_attempts: u32,
    pub star_attempts: u32,
}

/// Генератор галактики со счётом тяг.
struct Galaxy {
    rng: ShipRng,
    draws: u32,
}

impl Galaxy {
    fn int(&mut self, a: i32, b: i32) -> i32 {
        self.draws += 1;
        self.rng.int(a, b)
    }
}

/// `RI(a, b)` системного генератора.
fn ri(s: &mut Rng, a: i32, b: i32) -> i32 {
    a + s.below((b - a + 1) as u32) as i32
}

// ---------------------------------------------------------------- сетка клеток

/// Клеток 5×5 и номер в цепочке: 0 — «головной» многоугольник, 1…580 — клетки.
const CELLS: usize = 580;

/// Левый верх клетки по номеру в цепочке.
fn cell_lt(k: usize) -> (i32, i32) {
    let i = k - 1;
    if i < 560 {
        (140 - 5 * (i / 20) as i32, 5 * (i % 20) as i32)
    } else {
        (0, 95 - 5 * (i - 560) as i32)
    }
}

/// Номер клетки в цепочке по левому верху.
fn cell_index(l: i32, t: i32) -> usize {
    if l >= 5 {
        1 + ((140 - l) / 5) as usize * 20 + (t / 5) as usize
    } else {
        1 + 560 + ((95 - t) / 5) as usize
    }
}

/// Вершины клетки в порядке нарезки.
fn cell_poly(k: usize) -> Vec<P> {
    let (l, t) = cell_lt(k);
    let (l, t) = (l as f32, t as f32);
    if l == 0.0 {
        vec![[0.0, t], [5.0, t], [5.0, t + 5.0], [0.0, t + 5.0]]
    } else if t == 95.0 {
        vec![[l, 100.0], [l, 95.0], [l + 5.0, 95.0], [l + 5.0, 100.0]]
    } else {
        vec![[l + 5.0, t + 5.0], [l, t + 5.0], [l, t], [l + 5.0, t]]
    }
}

/// Столбцы (или строки) сетки, чья замкнутая полоса `[k, k + 5]` содержит `v`: на границе их две.
fn bands(v: f32, max: i32) -> impl Iterator<Item = i32> {
    let k = (v / 5.0).floor() as i32 * 5;
    let a = k.min(max);
    let b = (v == k as f32 && k >= 5 && k - 5 != a).then_some(k - 5);
    std::iter::once(a).chain(b)
}

/// «Клетка точки» — первая по цепочке, чья замкнутая рамка содержит точку (на границе — более ранняя).
fn cell_of(p: P) -> Option<usize> {
    if p == [0.0, 0.0] {
        return Some(0);
    }
    if !(p[0] >= 0.0 && p[0] <= W && p[1] >= 0.0 && p[1] <= H) {
        return None;
    }
    let mut best: Option<usize> = None;
    for l in bands(p[0], 140) {
        for t in bands(p[1], 95) {
            let k = cell_index(l, t);
            best = Some(best.map_or(k, |b| b.min(k)));
        }
    }
    best
}

/// Захват точки созвездием `c`: клетка ничья — становится своей; своя — успех; чужая или «головной» — неудача.
fn capture(own: &mut [i32], p: P, c: i32) -> bool {
    match cell_of(p) {
        Some(k) if k > 0 => match own[k] {
            -1 => {
                own[k] = c;
                true
            }
            x => x == c,
        },
        _ => false,
    }
}

// ---------------------------------------------------------------- раскладка созвездий

/// Расстановка рас: номера созвездий по восьми местам.
fn place_races(g: &mut Galaxy, race: usize) -> [usize; 8] {
    let mut r: [usize; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
    let turns = g.int(0, 3);
    for _ in 0..turns {
        for v in r.iter_mut() {
            *v = (*v + 6) % 8;
        }
    }
    let places: Vec<usize> = (0..8).filter(|&i| r[i] <= 4).collect();
    let human = (0..8).find(|&i| r[i] == 2).unwrap_or(0);
    let mut swaps = 0;
    loop {
        let (i, k) = loop {
            let i = places[g.int(0, 4) as usize];
            let k = places[g.int(0, 4) as usize];
            if i != k {
                break (i, k);
            }
        };
        r.swap(i, k);
        swaps += 1;
        if swaps >= 4 && r[human] == race {
            break;
        }
    }
    r
}

/// Центр места `j` без сдвига.
fn place_center(j: usize) -> (f64, f64) {
    let a = f64::from(mul(17.0, 0.6));
    let b = f64::from(mul(17.0, 0.4));
    let (w, h) = (f64::from(W), f64::from(H));
    match j {
        0 => (a, a),
        1 => (w / 2.0 - 1.0, a),
        2 => (w - a - 2.0, a),
        3 => (w - b - 2.0, h / 2.0 - 1.0),
        4 => (w - a - 2.0, h - a - 2.0),
        5 => (w / 2.0 - 1.0, h - a - 2.0),
        6 => (a, h - a - 2.0),
        _ => (a, h / 2.0 - 1.0),
    }
}

/// Вершина контуров `n` или более созвездий (начало или конец ребра).
fn vertex_of(contours: &[Vec<Seg>], p: P) -> usize {
    contours
        .iter()
        .filter(|c| c.iter().any(|e| near(start(e), p) || near(end(e), p)))
        .count()
}

/// Многоугольник `x` пересекает `y`: ребро `f = (a, b)` у `y` пересекает ребро `e` у `x`, и точка пересечения не
/// почти равна ни `a`, ни `b`.
fn poly_cross(x: &[P], y: &[P]) -> bool {
    let ex = geom::edges(x);
    let ey = geom::edges(y);
    ex.iter().any(|e| {
        ey.iter().any(|f| {
            let (a, b) = (start(f), end(f));
            let (c, d) = (start(e), end(e));
            if !seg_cross(a, b, c, d) {
                return false;
            }
            let p = geom::seg_point(a, b, c, d);
            !near(p, a) && !near(p, b)
        })
    })
}

/// Одна попытка раскладки созвездий; `true` — годна.
fn const_attempt(
    g: &mut Galaxy,
    s: &mut Rng,
    race: usize,
    cs: &mut [Const],
    rules: &mv_world::balance::Generation,
) -> bool {
    // Расстановка рас и центры восьми мест.
    let places = place_races(g, race);
    for (j, &c) in places.iter().enumerate() {
        let (ex, ey) = place_center(j);
        let x = (f64::from(ri(s, 0, 2)) + ex) as f32;
        let y = (f64::from(ri(s, 0, 2)) + ey) as f32;
        let n19 = std::mem::take(&mut cs[c].neighbors);
        cs[c] = Const {
            center: [x, y],
            ..Const::default()
        };
        drop(n19);
    }
    // Созвездие 19 — рядом с созвездием игрока.
    let ci = cs[race].center;
    let k = if f64::from(ci[0]) < f64::from(mul(W, 0.15)) {
        1.0f32
    } else {
        -1.0
    };
    let a = if f64::from(ci[1]) < f64::from(mul(H, 0.2)) {
        1.0f32
    } else {
        -1.0
    };
    let o = if a == 1.0 { places[1] } else { places[5] };
    let oc = cs[o].center;
    cs[19].center = [oc[0] + 6.0 * k, oc[1] - 4.0 * a];
    cs[o].center[0] = oc[0] - 4.0 * k;
    // Созвездия 8…18.
    let b = mul(17.0, 0.4);
    for i in 8..19 {
        let neighbors = std::mem::take(&mut cs[i].neighbors);
        drop(neighbors);
        cs[i] = Const::default();
        let mut c = [0.0f32; 2];
        for _ in 0..100 {
            c = [(ri(s, 0, 144) + 1) as f32, (ri(s, 0, 99) + 1) as f32];
            if c[0] < b || c[0] > W - b || c[1] < b || c[1] > H - b {
                continue;
            }
            let cell = cell_of(c);
            let others = (0..i).chain(std::iter::once(19));
            let mut nc = 145;
            let mut clash = false;
            for j in others {
                if cell_of(cs[j].center) == cell {
                    clash = true;
                }
                nc = nc.min(idist(c, cs[j].center));
            }
            if clash {
                continue;
            }
            if nc >= rules.center {
                break;
            }
        }
        cs[i].center = c;
    }
    // Рост областей.
    let mut own = vec![-1i32; CELLS + 1];
    struct Ray {
        p: P,
        d: P,
        alive: bool,
    }
    let h = std::f32::consts::TAU / 128.0;
    let mut rays: Vec<Vec<Ray>> = Vec::with_capacity(CONSTS);
    for (c, k) in cs.iter().enumerate() {
        capture(&mut own, k.center, c as i32);
        let mut phi = 0.0f32;
        let mut v = Vec::with_capacity(128);
        for _ in 0..128 {
            let (sn, cs_) = f64::from(phi).sin_cos();
            v.push(Ray {
                p: [
                    (cs_ + f64::from(k.center[0])) as f32,
                    (sn + f64::from(k.center[1])) as f32,
                ],
                d: [cs_ as f32, sn as f32],
                alive: true,
            });
            phi += h;
        }
        rays.push(v);
    }
    let steps = (f64::from(H) / 20f64.sqrt() / 3.0 * 0.5).trunc() as usize + 1 + 20;
    for _ in 0..steps {
        for (c, v) in rays.iter_mut().enumerate() {
            for r in v.iter_mut().filter(|r| r.alive) {
                let mut q = [3.0 * r.d[0] + r.p[0], 3.0 * r.d[1] + r.p[1]];
                if !(q[0] >= 0.0 && q[0] < W && q[1] >= 0.0 && q[1] < H) {
                    q = r.p;
                }
                r.p = q;
                if !capture(&mut own, q, c as i32) {
                    r.alive = false;
                }
            }
        }
    }
    // Контуры — граница своих клеток в порядке цепочки.
    let cells: Vec<Vec<P>> = (0..=CELLS)
        .map(|k| if k == 0 { vec![] } else { cell_poly(k) })
        .collect();
    for (c, k) in cs.iter_mut().enumerate() {
        k.contour = boundary(
            (1..=CELLS)
                .filter(|&i| own[i] == c as i32)
                .map(|i| cells[i].as_slice()),
        );
    }
    // Соседи: общий отрезок контура; у созвездия 19 список копится через попытки (у него нет сброса).
    for i in 0..CONSTS {
        for j in i + 1..CONSTS {
            let touch = cs[i]
                .contour
                .iter()
                .any(|e| cs[j].contour.iter().any(|f| geom::seg_near(e, f)));
            if touch {
                if !cs[i].neighbors.contains(&j) {
                    cs[i].neighbors.push(j);
                }
                if !cs[j].neighbors.contains(&i) {
                    cs[j].neighbors.push(i);
                }
            }
        }
    }
    // Упорядочение, узлы, упрощение.
    for k in cs.iter_mut() {
        chain(&mut k.contour);
    }
    let contours: Vec<Vec<Seg>> = cs.iter().map(|k| k.contour.clone()).collect();
    let mut outer: Vec<Seg> = Vec::new();
    for (c, k) in contours.iter().enumerate() {
        for e in k {
            let shared = contours
                .iter()
                .enumerate()
                .any(|(o, kk)| o != c && kk.iter().any(|f| geom::seg_near(e, f)));
            if !shared {
                outer.push(*e);
            }
        }
    }
    chain(&mut outer);
    let mut nodes: Vec<P> = Vec::new();
    let mut d = 0.0f32;
    for e in &outer {
        if vertex_of(&contours, start(e)) >= 2 || d > 0.0 {
            nodes.push(start(e));
            d = 0.0;
        }
        d += geom::dist(start(e), end(e));
    }
    let mut cur = contours;
    for c in 0..CONSTS {
        let center = cs[c].center;
        let verts: Vec<P> = cur[c]
            .iter()
            .map(start)
            .filter(|&p| nodes.iter().any(|&n| near(n, p)) || vertex_of(&cur, p) >= 3)
            .collect();
        let m = verts.len();
        let tris: Vec<Vec<P>> = (0..m)
            .map(|k| vec![verts[k], verts[(k + 1) % m], center])
            .collect();
        let contour = boundary(tris.iter().map(Vec::as_slice));
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for e in &contour {
            for p in [start(e), end(e)] {
                x0 = x0.min(p[0]);
                y0 = y0.min(p[1]);
                x1 = x1.max(p[0]);
                y1 = y1.max(p[1]);
            }
        }
        let (l, t) = (geom::round(x0), geom::round(y0));
        cs[c].rect = (l, t, geom::round(x1) - l, geom::round(y1) - t);
        cs[c].triangles = tris;
        cs[c].contour = contour.clone();
        cur[c] = contour;
    }
    // Годность.
    for c in 0..CONSTS {
        let a = f64::from(cs[c].area());
        if !(rules.area_min..=rules.area_max).contains(&a) {
            return false;
        }
        let t = &cs[c].triangles;
        for i in 0..t.len() {
            for j in 0..t.len() {
                if i != j && poly_cross(&t[i], &t[j]) {
                    return false;
                }
            }
        }
        for later in cs.iter().skip(c + 1) {
            for x in t {
                for y in &later.triangles {
                    if poly_cross(x, y) {
                        return false;
                    }
                }
            }
        }
    }
    true
}

// ---------------------------------------------------------------- звёзды

/// Созвездие звезды `i` до выбора по месту.
fn base_const(i: usize) -> usize {
    match i {
        70 | 71 => 19,
        0..=64 => i % 18,
        65..=68 => 18,
        _ => i % 19,
    }
}

/// Одна попытка расстановки звёзд; `true` — годна (связи построены).
fn star_attempt(
    rules: &mv_world::balance::Generation,
    s: &mut Rng,
    race: usize,
    cs: &mut [Const],
    stars: &mut [Star],
) -> bool {
    for k in cs.iter_mut() {
        k.stars.clear();
        k.links.clear();
    }
    let areas: Vec<f32> = cs.iter().map(Const::area).collect();
    for i in 0..STARS {
        let mut c = base_const(i);
        if i != 70 && i != 71 && i >= 51 && s.unit() < rules.extra_star {
            let from = if i >= 65 { 8 } else { 0 };
            let mut best = 0.0f32;
            for (j, &a) in areas.iter().enumerate().take(19).skip(from) {
                let n = cs[j].stars.len();
                let room = if n == 0 {
                    rules.empty_priority * a
                } else {
                    a / n as f32
                };
                if room > best {
                    best = room;
                    c = j;
                }
            }
        }
        cs[c].stars.push(i);
        let (l, t, w, h) = cs[c].rect;
        let mz = geom::round(mul((areas[c] / 3.0).sqrt(), 0.5));
        let mut tries = 0;
        let p = loop {
            let p = loop {
                let x = l + ri(s, 0, w - 1);
                let y = t + ri(s, 0, h - 1);
                let p = [x as f32, y as f32];
                if (8..=136).contains(&x)
                    && (5..=91).contains(&y)
                    && cs[c].triangles.iter().any(|tr| contains(tr, p))
                {
                    break p;
                }
            };
            tries += 1;
            if tries > 100 {
                break p;
            }
            let dc = cs[c]
                .contour
                .iter()
                .map(|e| dist_seg(p, start(e), end(e)))
                .fold(f32::MAX, f32::min);
            if f64::from(dc) <= rules.min_offset {
                continue;
            }
            let nz = stars[..i]
                .iter()
                .map(|z| idist(p, [z.x, z.y]))
                .min()
                .unwrap_or(i32::MAX);
            if nz >= rules.star_gap
                && (nz <= RANGE || c != race || i <= 20)
                && (nz >= mz || tries >= rules.relax_after)
            {
                break p;
            }
        };
        stars[i].x = p[0];
        stars[i].y = p[1];
        stars[i].constellation = c;
    }
    // Проверка пар: подписи не налезают, дальность дозаправки от звезды расы игрока.
    let mut reached = [false; STARS];
    reached[race] = true;
    let mut n = 0;
    for a in 0..STARS {
        for b in 0..STARS {
            let (pa, pb) = ([stars[a].x, stars[a].y], [stars[b].x, stars[b].y]);
            if a != b
                && (pa[0] - pb[0]).abs() < rules.label_width
                && (pa[1] - pb[1]).abs() < rules.label_height
            {
                return false;
            }
            if idist(pa, pb) <= RANGE && reached[a] != reached[b] {
                reached[a] = true;
                reached[b] = true;
                n += 1;
                if n > 2 {
                    break;
                }
            }
        }
    }
    if n < 3 {
        return false;
    }
    // Связи в каждом созвездии.
    // Каждое созвездие пишет только свои линии. При неудачной
    // попытке тоже пересчитываем все, поэтому без короткого замыкания.
    use rayon::prelude::*;
    cs.par_iter_mut()
        .with_min_len(3)
        .map(|k| links(k, stars))
        .reduce(|| true, |a, b| a && b)
}

/// Связи созвездия: пары по возрастанию целого расстояния, без циклов и без пересечения контура; `true` —
/// связаны все звёзды.
fn links(k: &mut Const, stars: &[Star]) -> bool {
    let list = k.stars.clone();
    let n = list.len();
    let pos = |i: usize| [stars[list[i]].x, stars[list[i]].y];
    let dist: Vec<Vec<i32>> = (0..n)
        .map(|i| {
            (0..n)
                .map(|j| if j > i { idist(pos(i), pos(j)) } else { 0 })
                .collect()
        })
        .collect();
    let mut root: Vec<usize> = (0..n).collect();
    fn find(r: &mut [usize], mut x: usize) -> usize {
        while r[x] != x {
            r[x] = r[r[x]];
            x = r[x];
        }
        x
    }
    let pairs: Vec<(usize, usize)> = (0..n)
        .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
        .collect();
    let mut d = 0;
    let mut prev: Option<usize> = None;
    loop {
        let from = prev.map_or(0, |p| p + 1);
        let next = (from..pairs.len()).find(|&q| dist[pairs[q].0][pairs[q].1] == d);
        let q = match next {
            Some(q) => q,
            None => {
                let mut best: Option<usize> = None;
                for (q, &(i, j)) in pairs.iter().enumerate() {
                    let v = dist[i][j];
                    if v > d && v <= 140 && best.is_none_or(|b| v < dist[pairs[b].0][pairs[b].1]) {
                        best = Some(q);
                    }
                }
                match best {
                    Some(q) => {
                        d = dist[pairs[q].0][pairs[q].1];
                        q
                    }
                    None => break,
                }
            }
        };
        prev = Some(q);
        let (i, j) = pairs[q];
        let (ri_, rj) = (find(&mut root, i), find(&mut root, j));
        if ri_ == rj {
            continue;
        }
        let (a, b) = (pos(i), pos(j));
        if k.contour.iter().any(|e| seg_cross(a, b, start(e), end(e))) {
            continue;
        }
        root[ri_] = rj;
        k.links.push((list[i], list[j]));
    }
    let r0 = if n > 0 { find(&mut root, 0) } else { 0 };
    (0..n).all(|i| find(&mut root, i) == r0)
}

// ---------------------------------------------------------------- этап 1 целиком

/// Этап 1 по зерну галактики `seed` для расы игрока `race` (0 — малоки … 4 — гаальцы).
pub fn stage1(seed: i32, race: usize) -> Layout {
    stage1_with(seed, race, &Default::default())
}

pub(crate) fn stage1_with(seed: i32, race: usize, rules: &mv_world::balance::Generation) -> Layout {
    let mut g = Galaxy {
        rng: ShipRng(seed as u32),
        draws: 0,
    };
    let mut stars: Vec<Star> = (0..STARS)
        .map(|_| Star {
            seed: g.int(100_000, i32::MAX),
            ..Star::default()
        })
        .collect();
    let draws0 = g.draws;
    let mut s = Rng::new(seed as u32);
    let mut cs: Vec<Const> = vec![Const::default(); CONSTS];
    let mut const_attempts = 0;
    while const_attempts < CONST_TRIES {
        const_attempts += 1;
        if const_attempt(&mut g, &mut s, race, &mut cs, rules) {
            break;
        }
    }
    let layout_draws = g.draws - draws0;
    let mut star_attempts = 0;
    while star_attempts < STAR_TRIES {
        star_attempts += 1;
        if star_attempt(rules, &mut s, race, &mut cs, &mut stars) {
            break;
        }
    }
    // Фоны: звёзды 0…4 и 70, 71 — свои; шесть фонов 50…55 — случайным свободным; остальные — I[0, 15].
    let mut bg: [Option<u8>; STARS] = [None; STARS];
    for (i, b) in [14u8, 5, 70, 11, 3].into_iter().enumerate() {
        bg[i] = Some(b);
    }
    bg[70] = Some(72);
    bg[71] = Some(72);
    for b in 50u8..=55 {
        loop {
            let i = g.int(0, 72) as usize;
            if bg[i].is_none() {
                bg[i] = Some(b);
                break;
            }
        }
    }
    for (i, z) in stars.iter_mut().enumerate() {
        z.bg = match bg[i] {
            Some(b) => b,
            None => g.int(0, 15) as u8,
        };
    }
    Layout {
        stars,
        consts: cs,
        galaxy: g.rng,
        system: s,
        layout_draws,
        const_attempts,
        star_attempts,
    }
}
