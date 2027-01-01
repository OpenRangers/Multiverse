//! ИИ противника аркады: зона корабля, маршруты по графу зон, решение — боевой манёвр из
//! пяти по оценкам или следование маршруту, уход, вредная зона, стена вплотную, стрельба. Тот же ИИ ведёт игрока на
//! автопилоте.
//!
//! Бонусы: поиск «хорошего» бонуса с путём, движение к нему, попутный бонус; «отступление» — по запросу
//! сценария партии ([`AiState::retreat`]), в меню его нет.
//!
//! Попутный бонус — каждый такт при зоне маршрута, и при цели-бонусе: ближайший к центру зоны
//! маршрута «хороший» бонус по всей арене; азимут < 75° и путь свободен — прямо к нему.

use crate::battle::{Battle, Kind};
use crate::fmath::DetMath;
use crate::sphere::{Pos, deg, remap};

/// Манёвры: сближение, уход вблизи, обход сбоку, разворот к цели, следование задним ходом.
const CLOSE: u8 = 0;
const BACK_OFF: u8 = 1;
const FLANK: u8 = 2;
const TURN: u8 = 3;
const TAIL: u8 = 4;

/// Состояние ИИ корабля.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AiState {
    pub target: Option<u32>,
    pub maneuver: Option<u8>,
    pub hold_until: u32,
    /// Зона ухода и запомненная вредная зона.
    pub flee: Option<usize>,
    pub harm: Option<usize>,
    pub last_hit: Option<u32>,
    pub hits: u32,
    /// Своя зона (виды 0…4) и «курс внутрь» неё.
    pub zone: Option<usize>,
    pub inward: bool,
    /// Цель-бонус.
    pub bonus: Option<u32>,
    /// «Отступление» — по запросу сценария партии; в меню не бывает.
    pub retreat: bool,
}

/// Маршруты: для зон видов 0…4 — следующая зона пути к каждой цели видов 0…4.
#[derive(Clone, Debug, Default)]
pub struct Routes {
    /// Зоны видов 0…4.
    pub zones: Vec<usize>,
    /// `next[(источник, цель)]`.
    next: std::collections::BTreeMap<(usize, usize), usize>,
}

impl Routes {
    /// Расстояния до цели — кратчайшие пути по связям (любых видов, длина — расстояние по шару между центрами);
    /// следующая зона — сосед источника по связи с наименьшим расстоянием до цели.
    pub fn build(b: &Battle) -> Routes {
        let n = b.map.zones.len();
        let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
        for l in &b.map.links {
            let (Ok(x), Ok(y)) = (usize::try_from(l.a), usize::try_from(l.b)) else {
                continue;
            };
            if x >= n || y >= n || x == y {
                continue;
            }
            let (zx, zy) = (b.zone(x), b.zone(y));
            let d = Pos {
                lon: zx.lon,
                polar: zx.polar,
                course: 0.0,
            }
            .toward(zy.lon, zy.polar, b.r)
            .0;
            adj[x].push((y, d));
            adj[y].push((x, d));
        }
        let zones: Vec<usize> = (0..n)
            .filter(|&i| (0..=4).contains(&b.map.zones[i].kind))
            .collect();
        let mut next = std::collections::BTreeMap::new();
        if zones.len() > 1 {
            for &t in &zones {
                let dist = shortest(&adj, t);
                for &s in &zones {
                    if s == t || adj[s].is_empty() {
                        continue;
                    }
                    let best = adj[s]
                        .iter()
                        .filter(|(y, _)| dist[*y].is_finite())
                        .min_by(|a, c| dist[a.0].total_cmp(&dist[c.0]));
                    if let Some(&(y, _)) = best {
                        next.insert((s, t), y);
                    }
                }
            }
        }
        Routes { zones, next }
    }

    /// Следующая зона пути от `from` к `to`.
    pub fn next(&self, from: usize, to: usize) -> Option<usize> {
        self.next.get(&(from, to)).copied()
    }

    /// У зоны есть свои пути.
    fn has_paths(&self, z: usize) -> bool {
        self.next.range((z, 0)..(z + 1, 0)).next().is_some()
    }
}

/// Кратчайшие расстояния до `t`.
fn shortest(adj: &[Vec<(usize, f64)>], t: usize) -> Vec<f64> {
    let mut d = vec![f64::INFINITY; adj.len()];
    let mut done = vec![false; adj.len()];
    d[t] = 0.0;
    while let Some(u) = (0..adj.len())
        .filter(|&i| !done[i] && d[i].is_finite())
        .min_by(|&a, &b| d[a].total_cmp(&d[b]))
    {
        done[u] = true;
        for &(v, w) in &adj[u] {
            if d[u] + w < d[v] {
                d[v] = d[u] + w;
            }
        }
    }
    d
}

/// Зона корабля: первая из зон видов 0…4, в чьём круге он, иначе ближайшая по `d − R_зоны`; вне зоны — «курс
/// внутрь», если `|азимут к центру| < град(asin(R_зоны / d))`.
pub(crate) fn locate(b: &mut Battle, i: usize) {
    let pos = b.objs[i].pos;
    let (zone, inward) = zone_of(b, pos);
    if let Some(s) = b.objs[i].ship_mut() {
        s.ai.zone = zone;
        s.ai.inward = inward;
    }
}

fn zone_of(b: &Battle, pos: Pos) -> (Option<usize>, bool) {
    let mut best: Option<(f64, usize, f64, f64)> = None;
    for &zi in &b.routes.zones {
        let z = b.zone(zi);
        let (d, a) = pos.toward(z.lon, z.polar, b.r);
        if d < z.r {
            return (Some(zi), true);
        }
        if best.is_none_or(|x| d - z.r < x.0) {
            best = Some((d - z.r, zi, d, a));
        }
    }
    match best {
        Some((_, zi, d, a)) => {
            let z = b.zone(zi);
            let g = deg((z.r / d).clamp(-1.0, 1.0).dasin());
            (Some(zi), a.abs() < g)
        }
        None => (None, false),
    }
}

/// Азимут, расстояние и угловой радиус зоны `zi` от точки.
fn toward_zone(b: &Battle, pos: Pos, zi: usize) -> (f64, f64, f64) {
    let z = b.zone(zi);
    let (d, a) = pos.toward(z.lon, z.polar, b.r);
    let g = if d > z.r {
        deg((z.r / d).clamp(-1.0, 1.0).dasin())
    } else {
        180.0
    };
    (a, d, g)
}

/// Случайный путь в `k` шагов от зоны: до 5 попыток на шаг; все 5 ушли (в том числе удачная пятая) — `None`.
fn random_path(b: &mut Battle, from: usize, k: usize) -> Option<usize> {
    let n = b.routes.zones.len() as i32;
    let mut cur = from;
    for _ in 0..k {
        let mut found = None;
        let mut tries = 0;
        while tries < 5 {
            tries += 1;
            let t = b.routes.zones[usize::try_from(b.sys.below(n)).unwrap_or(0)];
            if let Some(c) = b.routes.next(cur, t)
                && b.routes.has_paths(c)
                && c != from
                && c != cur
            {
                found = Some(c);
                break;
            }
        }
        if tries >= 5 {
            return None;
        }
        cur = found?;
    }
    Some(cur)
}

/// Столкновение при расталкивании: у противника зона ухода — случайный путь в 2 шага, у игрока — сброс.
pub(crate) fn collided(b: &mut Battle, i: usize) {
    let Some(s) = b.objs[i].ship() else {
        return;
    };
    if !s.ai_on {
        return;
    }
    let (player, zone) = (s.player, s.ai.zone);
    let flee = if player {
        None
    } else {
        zone.and_then(|z| random_path(b, z, 2))
    };
    if let Some(s) = b.objs[i].ship_mut() {
        s.ai.flee = flee;
    }
}

/// Шаг ИИ после шага корабля: ИИ включён, здоровье > 0.
pub(crate) fn ai_step(b: &mut Battle, i: usize) {
    let t = b.tick;
    let Some(s) = b.objs[i].ship() else {
        return;
    };
    if !s.ai_on || b.objs[i].hp <= 0 || b.objs[i].removed {
        return;
    }
    let player = s.player;
    // 1. Раз в 32 такта: попадания 0; энергии у текущего мало — случайное гнездо с энергией.
    if t.is_multiple_of(32) {
        let o = &mut b.objs[i];
        let mut rng = o.rng;
        if let Kind::Ship(s) = &mut o.kind {
            s.ai.hits = 0;
            let n = s.slots.len();
            if n > 1
                && let Some(c) = s.cur[0]
                && s.slots[c].energy < s.slots[c].store / 4
            {
                for _ in 0..n - 1 {
                    let k = usize::try_from(rng.int(0, n as i32 - 1)).unwrap_or(0);
                    let x = &s.slots[k];
                    let share = if matches!(x.kind, 13 | 14) { 0.7 } else { 0.9 };
                    if f64::from(x.energy) > share * f64::from(x.store) {
                        s.cur[usize::from(player && x.group2)] = Some(k);
                        break;
                    }
                }
            }
        }
        b.objs[i].rng = rng;
    }
    // 2. Цель.
    let enemies = b.objs[i]
        .ship()
        .map(|s| s.enemies.clone())
        .unwrap_or_default();
    let pos = b.objs[i].pos;
    let mut target = b.objs[i].ship().and_then(|s| s.ai.target);
    // Сброс, если цели нет в врагах, она погибла или невидима; новая — ближайший видимый живой враг.
    let seen = |o: &crate::battle::Obj| o.alive() && !o.invisible();
    if target.is_some_and(|x| !enemies.contains(&x) || !b.obj(x).is_some_and(seen)) {
        target = None;
    }
    if target.is_none() {
        target = enemies
            .iter()
            .filter_map(|&e| b.obj(e))
            .filter(|o| seen(o))
            .map(|o| (b.dist(pos, o.pos), o.id))
            .min_by(|a, c| a.0.total_cmp(&c.0))
            .map(|x| x.1);
    }
    if let Some(s) = b.objs[i].ship_mut() {
        s.ai.target = target;
    }
    // 3–4. Азимуты, расстояние, свободен ли путь.
    let tgt = target.and_then(|x| b.obj(x)).map(|o| (o.pos, o.thrust));
    let (dist, a, a_back, free) = match tgt {
        Some((tp, _)) => {
            let (d, a) = pos.toward(tp.lon, tp.polar, b.r);
            let (_, ab) = tp.toward(pos.lon, pos.polar, b.r);
            (d, a, ab, !b.path_closed(pos, tp))
        }
        None => (f64::INFINITY, 0.0, 0.0, false),
    };
    let ranges: Vec<f64> = b.objs[i]
        .ship()
        .map(|s| s.slots.iter().map(|x| x.range).collect())
        .unwrap_or_default();
    let min_range = ranges.iter().copied().fold(f64::INFINITY, f64::min);
    let max_range = ranges.iter().copied().fold(0.0, f64::max);
    let hp_share = f64::from(b.objs[i].hp) / f64::from(b.objs[i].hp_max.max(1));
    let locked = b.objs[i].ship().is_some_and(|s| s.bonus[3] > 0);
    // 5.1 Угроза (только игрок): враг, кроме цели, смотрит на игрока точнее 5° и ближе 400.
    let threat = player
        && enemies.iter().filter(|&&e| Some(e) != target).any(|&e| {
            b.obj(e).is_some_and(|o| {
                o.alive() && {
                    let (d, a) = o.pos.toward(pos.lon, pos.polar, b.r);
                    a.abs() < 5.0 && d < 400.0
                }
            })
        });
    // 5.2 Маршрут: следующая зона пути от своей к зоне цели.
    let own = b.objs[i].ship().and_then(|s| s.ai.zone);
    let tzone = tgt.and_then(|(tp, _)| zone_of(b, tp).0);
    let mut route = match (own, tzone) {
        (Some(z), Some(tz)) => b.routes.next(z, tz),
        _ => None,
    };
    if tgt.is_some() && free {
        // 5.3 Боевой манёвр.
        let (cur, hold) = b.objs[i]
            .ship()
            .map_or((None, 0), |s| (s.ai.maneuver, s.ai.hold_until));
        let mut m = cur.filter(|_| t <= hold);
        if let Some(k) = m
            && score(
                b,
                i,
                k,
                dist,
                a,
                a_back,
                threat,
                hp_share,
                tgt.map_or(0.0, |x| x.1),
                max_range,
            ) < 0
        {
            m = None;
        }
        if m.is_none() {
            let mut best = 0;
            for k in [CLOSE, BACK_OFF, FLANK, TURN, TAIL] {
                let sc = score(
                    b,
                    i,
                    k,
                    dist,
                    a,
                    a_back,
                    threat,
                    hp_share,
                    tgt.map_or(0.0, |x| x.1),
                    max_range,
                );
                if sc > best {
                    best = sc;
                    m = Some(k);
                }
            }
            if let (Some(k), Some(s)) = (m, b.objs[i].ship_mut()) {
                s.ai.hold_until = t + if k == TAIL { 500 } else { 100 };
            }
        }
        if let Some(s) = b.objs[i].ship_mut() {
            s.ai.maneuver = m;
        }
        if let Some(k) = m {
            act(b, i, k, dist, a, a_back, min_range);
        }
    } else {
        // 5.4 Путь закрыт — следование маршруту.
        if let Some(s) = b.objs[i].ship_mut() {
            s.ai.maneuver = None;
        }
        follow(b, i, route);
    }
    // 5.5 Уход.
    let (flee, last_hit, hits) = b.objs[i]
        .ship()
        .map_or((None, None, 0), |s| (s.ai.flee, s.ai.last_hit, s.ai.hits));
    match flee {
        None => {
            // Без урона — как урон на такте 0: в первые 100 тактов перелёта верно всегда.
            let recent = t.saturating_sub(last_hit.unwrap_or(0)) < 100;
            if recent {
                let go = b.sys.int(0, 120) == 0
                    || (locked && b.sys.int(0, 20) == 0)
                    || (target.is_none() && b.sys.int(0, 20) == 0)
                    || (player && hp_share < 0.3 && b.sys.int(0, 20) == 0);
                if go && let Some(z) = own {
                    let f = random_path(b, z, 2);
                    if let Some(s) = b.objs[i].ship_mut() {
                        s.ai.flee = f;
                    }
                }
            }
        }
        Some(f) => {
            let drop = Some(f) == own || threat || b.sys.int(0, 100) == 0 || hits >= 3;
            let z = b.zone(f);
            let goal = Pos {
                lon: z.lon,
                polar: z.polar,
                course: 0.0,
            };
            if (drop || !move_to(b, i, goal, f, &mut route))
                && let Some(s) = b.objs[i].ship_mut()
            {
                s.ai.flee = None;
            }
        }
    }
    // 5.6 «Отступление»: зона ухода — случайный путь в 3–4 шага, не равный прежней. 5.7 Иначе — бонусы.
    let retreat = b.objs[i].ship().is_some_and(|s| s.ai.retreat);
    if retreat {
        if b.sys.int(0, 50) == 0
            && let Some(z) = own
        {
            let k = usize::try_from(b.sys.int(3, 4)).unwrap_or(3);
            let old = b.objs[i].ship().and_then(|s| s.ai.flee);
            let f = random_path(b, z, k);
            if f.is_some()
                && f != old
                && let Some(s) = b.objs[i].ship_mut()
            {
                s.ai.flee = f;
            }
        }
    } else {
        bonus_search(b, i, target.is_none(), locked, player, hp_share, own);
    }
    let bonus = b.objs[i].ship().and_then(|s| s.ai.bonus);
    if let Some(id) = bonus {
        let item = b
            .obj(id)
            .filter(|o| !o.removed)
            .and_then(|o| match &o.kind {
                Kind::Item(it) => approach(b, it.zone).map(|z| (o.pos, z)),
                _ => None,
            });
        let hits = b.objs[i].ship().map_or(0, |s| s.ai.hits);
        let keep = match item {
            Some((p, z)) => {
                !(hits >= 3 || (threat && b.sys.int(0, 50) == 0)) && move_to(b, i, p, z, &mut route)
            }
            None => false,
        };
        if !keep && let Some(s) = b.objs[i].ship_mut() {
            s.ai.bonus = None;
        }
    }
    if let Some(z) = route {
        // 5.8 Попутный бонус: ближайший к центру зоны маршрута «хороший»; азимут к нему < 75° и путь свободен — вход
        // := азимут, тяга `ремап(|а|; 0, 45; 2,5, 0)` при `|а| < 45`, иначе 0; путь закрыт — ввод прежний.
        let zc = b.zone(z);
        let centre = Pos {
            lon: zc.lon,
            polar: zc.polar,
            course: 0.0,
        };
        let near = items(b)
            .into_iter()
            .filter(|x| crate::bonus::good(x.2))
            .map(|x| (b.dist(centre, x.1), x.1))
            .min_by(|a, c| a.0.total_cmp(&c.0));
        if let Some((_, p)) = near {
            let (_, az) = pos.toward(p.lon, p.polar, b.r);
            if az.abs() < 75.0 {
                head_to(b, i, pos, p);
            }
        }
    }
    // 5.8а. Келлер распадается, врагов не больше одного — прямо к нему, под любым азимутом.
    if let Some(p) = decaying_keller(b)
        && foes_left(b, player, &enemies) <= 1
    {
        head_to(b, i, pos, p);
    }
    // 5.9 Вредная зона.
    if let Some(h) = b.objs[i].ship().and_then(|s| s.ai.harm) {
        let (az, d, _) = toward_zone(b, pos, h);
        let z = b.zone(h);
        let zr = b.objs[i].zone_radius;
        let o = &mut b.objs[i];
        o.thrust = if az.abs() < 90.0 { 0.0 } else { 2.5 };
        if d > (z.r + zr) * 1.4 {
            if let Some(s) = o.ship_mut() {
                s.ai.harm = None;
            }
        } else {
            o.turn_in = -az;
        }
    }
    // 5.10 Стена вплотную.
    let o = &mut b.objs[i];
    if let Some(s) = o.ship()
        && o.thrust > 0.0
    {
        let l = s.sensors;
        if l[0] == 3 || l[1] == 3 || l[7] == 3 {
            if l[1] < l[7] {
                o.turn_in = 100.0;
            } else if l[1] > l[7] {
                o.turn_in = -100.0;
            }
        }
    }
    // 5.11 Стрельба по каждому врагу.
    shoot(b, i, &enemies);
}

/// Прямое движение к точке `p`: путь свободен — вход поворота := азимут, тяга `ремап(|а|; 0, 45; 2,5, 0)` при
/// `|а| < 45`, иначе 0; закрыт — ввод прежний.
fn head_to(b: &mut Battle, i: usize, pos: Pos, p: Pos) {
    if b.path_closed(pos, p) {
        return;
    }
    let (_, az) = pos.toward(p.lon, p.polar, b.r);
    let o = &mut b.objs[i];
    o.turn_in = az;
    o.thrust = if az.abs() < 45.0 {
        remap(az.abs(), 0.0, 45.0, 2.5, 0.0)
    } else {
        0.0
    };
}

/// Точка Келлера, пока его прочность 0: от начала распада до возврата или удаления.
fn decaying_keller(b: &Battle) -> Option<Pos> {
    let k = b.keller.as_ref()?;
    b.obj(k.id)
        .filter(|o| !o.removed && o.hp <= 0)
        .map(|o| o.pos)
}

/// Сколько кораблей в списке врагов. У свиты игроки партии — за одного: в игре её единственный враг — игрок.
fn foes_left(b: &Battle, player: bool, enemies: &[u32]) -> usize {
    if player || b.multi.is_none() {
        return enemies.len();
    }
    let team = enemies.iter().filter(|&&e| b.pilot_of(e).is_some()).count();
    enemies.len() - team + team.min(1)
}

/// Бонусы на шаре по порядку списка: номер, точка, вид и зона появления.
fn items(b: &Battle) -> Vec<(u32, Pos, u8, usize)> {
    b.objs
        .iter()
        .filter(|o| !o.removed)
        .filter_map(|o| match &o.kind {
            Kind::Item(it) => Some((o.id, o.pos, it.kind, it.zone)),
            _ => None,
        })
        .collect()
}

fn approach(b: &Battle, start: usize) -> Option<usize> {
    let z = b.map.zones.get(start)?;
    if (0..=4).contains(&z.kind) {
        return Some(start);
    }
    let centre = |i| {
        let z = b.zone(i);
        Pos {
            lon: z.lon,
            polar: z.polar,
            course: 0.0,
        }
    };
    let from = centre(start);
    b.routes
        .zones
        .iter()
        .copied()
        .filter_map(|i| {
            let to = centre(i);
            (!b.path_closed(from, to)).then(|| (i, b.dist(from, to)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Бонус с путём: по порядку списка; расстояние — от центра своей зоны; ближе лучшего берётся, если есть
/// видимая зона подхода и (кроме «восстановления») `I(0, 2) = 0`.
fn best_item(b: &mut Battle, own: usize, regen: bool) -> Option<u32> {
    let z = b.zone(own);
    let centre = Pos {
        lon: z.lon,
        polar: z.polar,
        course: 0.0,
    };
    let mut best: Option<(f64, u32)> = None;
    for (id, p, k, zone) in items(b) {
        if (regen && k != 0) || (!regen && !crate::bonus::good(k)) {
            continue;
        }
        let d = b.dist(centre, p);
        if best.is_some_and(|x| d >= x.0) {
            continue;
        }
        if approach(b, zone).is_none() || (!regen && b.sys.int(0, 2) != 0) {
            continue;
        }
        best = Some((d, id));
    }
    best.map(|x| x.1)
}

/// Поиск бонуса, если цели-бонуса нет: без цели-корабля и `I(0, 20) = 0`, или блокировка и `I(0, 20) = 0`, или
/// не игрок и `I(0, 500) = 0`, или прочность < 40 % и `I(0, 80) = 0`. Игрок на автопилоте — сначала ближайшее
/// восстановление, нет — «хороший»; противник — «хороший», если его не выбрал другой корабль с ИИ.
#[allow(clippy::too_many_arguments)]
fn bonus_search(
    b: &mut Battle,
    i: usize,
    no_target: bool,
    locked: bool,
    player: bool,
    hp: f64,
    own: Option<usize>,
) {
    if b.objs[i].ship().is_none_or(|s| s.ai.bonus.is_some()) {
        return;
    }
    let go = (no_target && b.sys.int(0, 20) == 0)
        || (locked && b.sys.int(0, 20) == 0)
        || (!player && b.sys.int(0, 500) == 0)
        || (hp < 0.4 && b.sys.int(0, 80) == 0);
    let Some(z) = own.filter(|_| go) else {
        return;
    };
    let pick = if player {
        best_item(b, z, true).or_else(|| best_item(b, z, false))
    } else {
        best_item(b, z, false).filter(|&id| {
            !b.objs
                .iter()
                .enumerate()
                .any(|(k, o)| k != i && o.ship().is_some_and(|s| s.ai_on && s.ai.bonus == Some(id)))
        })
    };
    if let Some(s) = b.objs[i].ship_mut() {
        s.ai.bonus = pick;
    }
}

/// Оценка манёвра `k`; `R` тянется при каждом вызове.
#[allow(clippy::too_many_arguments)]
fn score(
    b: &mut Battle,
    i: usize,
    k: u8,
    dist: f64,
    a: f64,
    ab: f64,
    threat: bool,
    hp: f64,
    target_thrust: f64,
    max_range: f64,
) -> i32 {
    let player = b.objs[i].ship().is_some_and(|s| s.player);
    let sensors = b.objs[i].ship().map_or([0; 8], |s| s.sensors);
    let rng = &mut b.objs[i].rng;
    match k {
        CLOSE => 1 + rng.int(-1, 1),
        BACK_OFF => {
            if dist < 200.0 && a.abs() < 40.0 {
                2
            } else if a.abs() > 90.0 {
                -1
            } else {
                0
            }
        }
        FLANK => {
            let mut s = rng.int(0, 2);
            if ab.abs() < 30.0 && dist < 500.0 {
                s += 1;
                if a.abs() > ab.abs() {
                    s += 1;
                }
                if player && hp < 0.4 {
                    s += 1;
                }
                if threat {
                    s += 1;
                }
                s += rng.int(-1, 1);
            }
            if dist > 500.0 {
                s -= 1;
            }
            if hp > 0.7 {
                s -= 2;
            }
            s
        }
        TURN => {
            if a.abs() > 120.0 && (sensors[3] == 0 || sensors[4] == 0 || sensors[5] == 0) {
                let mut s = 3;
                if player && hp < 0.4 {
                    s += 1;
                }
                s + rng.int(-2, 2)
            } else {
                -1
            }
        }
        _ => {
            if a.abs() < 20.0 && ab.abs() < 30.0 && sensors[4] <= 1 && target_thrust < 0.0 {
                let mut s = 2;
                if max_range * 0.7 < dist {
                    s += 2;
                }
                s + rng.int(-1, 1)
            } else {
                -1
            }
        }
    }
}

/// Действие манёвра `k`.
fn act(b: &mut Battle, i: usize, k: u8, dist: f64, a: f64, ab: f64, min_range: f64) {
    let o = &mut b.objs[i];
    match k {
        CLOSE => {
            o.turn_in = a;
            o.thrust = if min_range * 0.8 < dist {
                remap(a.abs(), 0.0, 180.0, 2.5, 0.0) * remap(dist, 100.0, 1000.0, 0.5, 1.0)
            } else {
                -1.8
            };
        }
        BACK_OFF => {
            o.turn_in = if ab.abs() < 20.0 { -a } else { a };
            o.thrust = -1.8;
        }
        FLANK => {
            o.turn_in = if a > 0.0 { a - 65.0 } else { a + 65.0 };
            o.thrust = 2.5 * remap(dist, 100.0, 1000.0, 0.5, 1.0);
        }
        TURN => {
            o.turn_in = a;
            o.thrust = -1.8;
        }
        _ => o.thrust = -1.8,
    }
}

/// Следование маршруту к зоне `z`.
fn follow(b: &mut Battle, i: usize, z: Option<usize>) {
    let Some(z) = z else {
        return;
    };
    let pos = b.objs[i].pos;
    let (az, d, g) = toward_zone(b, pos, z);
    if d < b.zone(z).r {
        b.objs[i].thrust = 2.5;
        b.objs[i].turn_in = 0.0;
        return;
    }
    let inward = az.abs() < g;
    let turn = |a: f64, g: f64| {
        if a.abs() < g / 2.0 {
            0.0
        } else if a > 0.0 {
            100.0
        } else {
            -100.0
        }
    };
    let zc = b.zone(z);
    let centre = Pos {
        lon: zc.lon,
        polar: zc.polar,
        course: 0.0,
    };
    let own = b.objs[i].ship().and_then(|s| s.ai.zone);
    let in_own = own.is_some_and(|o| {
        let g = b.zone(o);
        pos.toward(g.lon, g.polar, b.r).0 < g.r
    });
    let closed = b.path_closed(pos, centre);
    let o = &mut b.objs[i];
    if inward {
        o.thrust = 2.5;
        o.turn_in = turn(az, g);
    } else if !closed {
        o.thrust = if az < 45.0 { 2.5 } else { 0.0 };
        o.turn_in = turn(az, g);
    } else if !in_own && let Some(own) = own {
        let inward_own = b.objs[i].ship().is_some_and(|s| s.ai.inward);
        let (ao, _, go) = toward_zone(b, pos, own);
        let o = &mut b.objs[i];
        if inward_own {
            o.thrust = 2.5;
            o.turn_in = turn(ao, go);
        } else {
            o.turn_in = if ao > 0.0 { 100.0 } else { -100.0 };
        }
    } else {
        o.turn_in = if az > 0.0 { 100.0 } else { -100.0 };
    }
}

/// Движение к точке: маршрут к зоне точки и следование ему; затем, если путь к точке открыт, — к ней. Итог —
/// «пройти можно».
fn move_to(b: &mut Battle, i: usize, goal: Pos, zone: usize, route: &mut Option<usize>) -> bool {
    let pos = b.objs[i].pos;
    *route = b.objs[i]
        .ship()
        .and_then(|s| s.ai.zone)
        .and_then(|own| b.routes.next(own, zone));
    follow(b, i, *route);
    if b.path_closed(pos, goal) {
        return route.is_some();
    }
    let (_, a) = pos.toward(goal.lon, goal.polar, b.r);
    let o = &mut b.objs[i];
    o.turn_in = a;
    o.thrust = if a.abs() < 45.0 {
        remap(a.abs(), 0.0, 45.0, 2.5, 0.0)
    } else {
        0.0
    };
    true
}

/// Стрельба: по каждому врагу, первой группой и второй. «Сразу», без условий, вид 17 стреляет только в
/// первой группе; во второй он — обычное орудие.
fn shoot(b: &mut Battle, i: usize, enemies: &[u32]) {
    let pos = b.objs[i].pos;
    for &e in enemies {
        let Some(ep) = b.obj(e).filter(|o| !o.removed).map(|o| o.pos) else {
            continue;
        };
        let (d, a) = pos.toward(ep.lon, ep.polar, b.r);
        for g in 0..2 {
            let o = &b.objs[i];
            let Some(s) = o.ship() else {
                return;
            };
            let Some(slot) = s.cur[g].and_then(|c| s.slots.get(c)) else {
                continue;
            };
            let k = slot.kind;
            let in_range = d <= slot.range;
            let fire = match k {
                13 => true,
                17 if g == 0 => true,
                12 | 14 => in_range,
                _ if a.abs() < 5.0 => {
                    in_range
                        && !(matches!(k, 1 | 2 | 6 | 8)
                            && o.thrust > 1.25
                            && o.turn_in.abs() < 0.01)
                }
                _ => false,
            };
            if fire {
                b.fire_group(i, g);
            }
        }
    }
}
