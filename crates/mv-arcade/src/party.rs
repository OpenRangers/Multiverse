use crate::fmath::DetMath;
use crate::rng::ScreenRng;
use serde::{Deserialize, Serialize};

/// Шаг узлов карты `r` (точки HD), расстояние между узлами — `5r`.
const R: f64 = 60.0;
/// Аркадные виды орудий противников дыры и заказа скрипта.
const HOLE_WEAPONS: (i32, i32) = (0, 6);

/// `remap(x; a, b → c, d)` с обрезкой.
pub fn remap(x: f64, a: f64, b: f64, c: f64, d: f64) -> f64 {
    if (b - a).abs() < f64::EPSILON {
        return c;
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    c + (d - c) * t
}

fn round(x: f64) -> i32 {
    x.round_ties_even() as i32
}

/// Зерно генератора экрана в партии: `зерно_отправления · зерно_текущей · (день div 77 + 1783)` (32 бита), без
/// звезды отправления — `зерно_текущей · (день div 77 + 1783)`.
pub fn screen_seed(from: Option<u32>, current: u32, day: u32) -> u32 {
    let k = (day / 77).wrapping_add(1783);
    match from {
        Some(f) => f.wrapping_mul(current).wrapping_mul(k),
        None => current.wrapping_mul(k),
    }
}

/// Откуда бой.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Entry {
    /// Прыжок в чёрную дыру: угол от звезды отправления к текущей (градусы), имя карты дыры, встреча с Келлером.
    Hole {
        angle: f64,
        map: String,
        keller: bool,
    },
    /// Обычный прыжок при «старом гипере»: расстояние между звёздами и угол прыжка.
    OldHyper { dist: f64, angle: f64 },
    /// Заказ скрипта: карта, фон (пусто — свой), корабли заказа.
    Order {
        map: String,
        bg: String,
        ships: Vec<OrderShip>,
    },
}

/// Корабль заказа скрипта.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OrderShip {
    pub image: String,
    /// Команда: 1 — «отслеживаемый» союзник, иначе — враг игрока.
    pub team: i32,
    /// `%прочности`, `%урона`.
    pub hp_pct: i32,
    pub dmg_pct: i32,
    pub label: String,
    /// Из корабля игры: его прочность, предел, размер и аркадные виды орудий.
    pub from_game: Option<GameShip>,
    /// Множители `ABShipModifiers` ×100.
    pub mods: [i32; 7],
}

/// Корабль игры для заказа (`ConvertToABShip`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GameShip {
    pub hp: i32,
    pub max_hp: i32,
    pub size: i32,
    pub weapons: Vec<u8>,
    /// Вторая группа огня — биты гнёзд.
    #[serde(default)]
    pub second: u8,
    /// Гнёзда корпуса 0…4 этих орудий; нет — подряд.
    #[serde(default)]
    pub places: Vec<u8>,
}

/// Входы мира для сборки боя.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartyInput {
    /// Побед игрока в гипере и в дырах.
    pub hk: i32,
    pub bk: i32,
    /// «Время и опыт заданий» строки сложности `L6` и номер уровня `L6`.
    pub q: f64,
    pub l6: i32,
    /// Технологический уровень галактики.
    pub tech: f64,
    /// Богатство игрока, средний капитал, наибольшее богатство; доли силы и богатства среди лучших.
    pub wealth: f64,
    pub avg_capital: f64,
    pub max_wealth: f64,
    pub stb: f64,
    pub wb: f64,
    /// Вес корпуса игрока.
    pub hull_weight: i32,
    /// Сила захвата уровня 8 и уровня `Тех`; средняя цена минералов.
    pub hook_max: i32,
    pub hook_tech: i32,
    /// Сила захвата уровня `Тех`, пересчитанного по планетам, — для минералов дыры.
    pub hook_fresh: i32,
    pub mineral_price: f64,
    /// Свои правила: «прочность в боях», «урон в боях» (множители `0,5 + байт·0,0625`).
    pub durability: f64,
    pub damage: f64,
    pub battle_royale: bool,
    /// Арены `Data.ABMap`: путь, `Portal` (числа выходов), `Priority`.
    pub arenas: Vec<(String, Vec<i32>, i32)>,
    /// Келлер: вес и прочность корпуса, аркадные виды орудий.
    pub keller: Option<GameShip>,
}

/// Противник узла.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Foe {
    /// Зерно объекта при создании в узле.
    pub object_seed: Option<u32>,
    pub image: String,
    pub hp: i32,
    pub max_hp: i32,
    pub size: i32,
    pub speed: f64,
    pub turn: f64,
    pub weapons: Vec<u8>,
    /// Вторая группа огня — биты гнёзд.
    pub second: u8,
    /// Гнёзда корпуса 0…4 орудий; пусто — подряд.
    pub places: Vec<u8>,
    /// Корабль игрока из прошлого боя того же перелёта; `None` — аркада только открыта.
    pub carry: Option<crate::battle::Carry>,
    /// Множитель урона орудий.
    pub damage: f64,
    /// Команда (заказ скрипта): 1 — союзник; иначе враг игрока.
    pub team: i32,
    pub label: String,
    /// Келлер или его часть свиты.
    pub keller: bool,
    /// Множители `ABShipModifiers` ×100 по порядку `damage`, `recharge`, `speed`, `gravity`, `regen`, `fragility`,
    /// `luck`; `None` — по умолчанию (все 1, `regen` 0).
    pub mods: Option<[i32; 7]>,
    /// Действующие артефакты-дроиды (вид 16) — только у кораблей игроков.
    pub droids: i32,
}

/// Узел карты перелёта.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    /// Место в сетке: строка `i` (−1 — вход, `G` — выход), столбец `j`.
    pub i: i32,
    pub j: i32,
    /// Точка на карте (после поворота).
    pub x: f64,
    pub y: f64,
    /// Выходы — номера узлов, по порядку связей; номер выхода связи — [`Node::exit_no`].
    pub out: Vec<usize>,
    pub exit_no: Vec<u8>,
    pub danger: i32,
    pub approach: i32,
    /// Вид 0…5 (цвет узла, цвета блоков арены).
    pub kind: u8,
    pub arena: String,
    pub foes: Vec<Foe>,
    /// Кучи минералов: веса.
    pub minerals: Vec<i32>,
    pub keller: bool,
}

/// Карта перелёта.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransitMap {
    pub grid: i32,
    pub player_seed: u32,
    pub nodes: Vec<Node>,
    /// Номера узлов входа, старта, конца и выхода.
    pub entry: usize,
    pub start: usize,
    pub end: usize,
    pub exit: usize,
    pub bg: String,
    /// Генератор экрана после сборки (дальше — зёрна объектов боя).
    pub rng: u32,
}

impl TransitMap {
    fn find(&self, i: i32, j: i32) -> Option<usize> {
        self.nodes.iter().position(|n| n.i == i && n.j == j)
    }

    fn ins(&self, k: usize) -> usize {
        self.nodes.iter().filter(|n| n.out.contains(&k)).count()
    }
}

/// Шаг сетки `G`: дыра и заказ — 1, старый гипер — `Round(remap(расстояние; 10, 50 → 3, 8))`.
pub fn grid_of(e: &Entry) -> i32 {
    match e {
        Entry::OldHyper { dist, .. } => round(remap(*dist, 10.0, 50.0, 3.0, 8.0)),
        _ => 1,
    }
}

/// Один случайный шаг сетки. Пятая тяга расходуется даже при удачном выборе,
/// но до добавления связи дело уже не доходит.
fn next_node(
    nodes: &[Node],
    g: i32,
    cur: usize,
    prev: Option<usize>,
    rng: &mut ScreenRng,
) -> Option<usize> {
    let (ci, cj) = (nodes[cur].i, nodes[cur].j);
    let at = |i: i32, j: i32| (i * g + j) as usize;
    for attempt in 1..=5 {
        let (ni, nj) = (ci + 1, cj + rng.int(-1, 1));
        if attempt == 5 {
            return None;
        }
        if !(0..g).contains(&ni) || !(0..g).contains(&nj) {
            continue;
        }
        let n = at(ni, nj);
        if Some(n) == prev || n == cur {
            continue;
        }
        if nj != cj {
            let (a, b) = (at(ci, nj), at(ni, cj));
            if nodes[a].out.contains(&b) || nodes[b].out.contains(&a) {
                continue;
            }
        }
        let ins = nodes.iter().filter(|x| x.out.contains(&n)).count();
        if ins < 3 && ins + nodes[n].out.len() < 4 {
            return Some(n);
        }
    }
    None
}

/// Узлы и связи: сетка `G × G`, `W` проходов от старта к концу, чистка узлов без входов или выходов;
/// у конца нет входа — заново.
fn graph(g: i32, rng: &mut ScreenRng) -> Vec<Node> {
    loop {
        let mut nodes = Vec::new();
        for i in 0..g {
            for j in 0..g {
                let x = 5.0 * R * f64::from(j) + f64::from(rng.int(-60, 60));
                let y = 5.0 * R * f64::from(i) + f64::from(rng.int(-60, 60));
                nodes.push(Node {
                    i,
                    j,
                    x,
                    y,
                    ..Node::default()
                });
            }
        }
        let at = |i: i32, j: i32| (i * g + j) as usize;
        let start = at(0, g / 2);
        let end = at(g - 1, g / 2);
        let w = 10.min(round(0.8 * f64::from(g)));
        if w <= 1 {
            return nodes;
        }
        let mut prev = None;
        for _ in 0..w {
            let mut cur = start;
            loop {
                let (ci, cj) = (nodes[cur].i, nodes[cur].j);
                // От края нет шага, даже если пришли не в конец.
                if ci == g - 1 {
                    break;
                }
                if ci == g - 2 && (cj - g / 2).abs() <= 1 {
                    if !nodes[cur].out.contains(&end) {
                        nodes[cur].out.push(end);
                    }
                    prev = Some(cur);
                    break;
                }
                let Some(n) = next_node(&nodes, g, cur, prev, rng) else {
                    break;
                };
                if !nodes[cur].out.contains(&n) {
                    if cur == start && nodes[cur].out.len() >= 3 {
                        break;
                    }
                    nodes[cur].out.push(n);
                }
                prev = Some(cur);
                cur = n;
            }
            // Для следующего прохода сохраняем начало последнего шага.
        }
        // Чистка: узлы (кроме старта и конца) без входов или без выходов.
        let mut alive: Vec<bool> = vec![true; nodes.len()];
        loop {
            let mut changed = false;
            for k in 0..nodes.len() {
                if !alive[k] || k == start || k == end {
                    continue;
                }
                let ins = (0..nodes.len()).any(|x| alive[x] && nodes[x].out.contains(&k));
                let outs = nodes[k].out.iter().any(|&x| alive[x]);
                if !ins || !outs {
                    alive[k] = false;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        if !(0..nodes.len()).any(|x| alive[x] && nodes[x].out.contains(&end)) {
            continue;
        }
        // Перенумерация живых.
        let map: Vec<Option<usize>> = {
            let mut k = 0;
            alive
                .iter()
                .map(|&a| {
                    a.then(|| {
                        k += 1;
                        k - 1
                    })
                })
                .collect()
        };
        let mut out = Vec::new();
        for (k, mut n) in nodes.into_iter().enumerate() {
            if !alive[k] {
                continue;
            }
            n.out = n.out.iter().filter_map(|&x| map[x]).collect();
            out.push(n);
        }
        return out;
    }
}

/// Карта перелёта по входу `e` и входам мира `inp`; `seed` — зерно генератора экрана.
pub fn transit(e: &Entry, inp: &PartyInput, seed: u32) -> TransitMap {
    let mut rng = ScreenRng(seed);
    let player_seed = rng.seed();
    let angle = match e {
        Entry::Order { .. } => f64::from(rng.int(0, 355)),
        Entry::OldHyper { angle, .. } | Entry::Hole { angle, .. } => *angle,
    };
    let g = grid_of(e);
    let mut nodes = graph(g, &mut rng);
    let find = |nodes: &[Node], i: i32, j: i32| nodes.iter().position(|n| n.i == i && n.j == j);
    let start = find(&nodes, 0, g / 2).unwrap_or(0);
    let end = find(&nodes, g - 1, g / 2).unwrap_or(start);
    // П. 3: граничные узлы без разброса.
    let edge = |i: i32| Node {
        i,
        j: g / 2,
        x: 5.0 * R * f64::from(g / 2),
        y: 5.0 * R * f64::from(i),
        ..Node::default()
    };
    nodes.push(edge(-1));
    let entry = nodes.len() - 1;
    nodes.push(edge(g));
    let exit = nodes.len() - 1;
    nodes[entry].out.push(start);
    nodes[end].out.push(exit);
    // Сетка идёт по +Y, а на экране 0° смотрит вверх.
    let (sin, cos) = angle.to_radians().dsin_cos();
    for n in &mut nodes {
        (n.x, n.y) = (n.x * cos + n.y * sin, n.x * sin - n.y * cos);
    }
    let mut m = TransitMap {
        grid: g,
        player_seed,
        nodes,
        entry,
        start,
        end,
        exit,
        ..TransitMap::default()
    };
    // П. 4: опасность и безопасный путь.
    for k in 0..m.nodes.len() {
        if k != entry && k != exit {
            m.nodes[k].danger = rng.int(10, 100);
        }
    }
    let mut cur = entry;
    let mut guard = 0;
    while cur != exit && guard < 1000 {
        m.nodes[cur].danger = 0;
        let outs = m.nodes[cur].out.len() as i32;
        if outs == 0 {
            break;
        }
        cur = m.nodes[cur].out[rng.int(0, outs - 1) as usize];
        guard += 1;
    }
    // П. 5: Келлер — у конца опасность 100.
    let keller = matches!(e, Entry::Hole { keller: true, .. });
    if keller {
        m.nodes[end].danger = 100;
        m.nodes[end].keller = true;
    }
    // П. 6: опасность подхода и вид узла.
    let mut approach = approach(&m);
    if matches!(e, Entry::OldHyper { .. }) {
        thin_approach(&m.nodes, &mut approach);
    }
    for (n, a) in m.nodes.iter_mut().zip(approach) {
        n.approach = a;
        n.kind = if n.danger == 0 {
            rng.int(0, 1) as u8
        } else if n.danger + n.approach < 70 {
            2 + rng.int(0, 1) as u8
        } else {
            4 + rng.int(0, 1) as u8
        };
    }
    // П. 7: наполнение.
    for k in 0..m.nodes.len() {
        if k == entry || k == exit {
            continue;
        }
        let (danger, appr) = (m.nodes[k].danger, m.nodes[k].approach);
        let (foes, minerals) = if m.nodes[k].keller {
            (keller_foes(inp, &mut rng), Vec::new())
        } else {
            let (mut foes, minerals) = fill(e, inp, danger, appr, &mut rng);
            if inp.battle_royale {
                split_foes(&mut foes);
            }
            (foes, minerals)
        };
        m.nodes[k].foes = foes;
        m.nodes[k].minerals = minerals;
    }
    // П. 8: фон.
    m.bg = match e {
        _ if keller => "Bm.FormAB2.2bg3".to_string(),
        Entry::Order { bg, .. } if !bg.is_empty() => bg.clone(),
        _ => format!("Bm.FormAB2.2bg{}", rng.int(1, 3)),
    };
    // П. 9: арены.
    for k in 0..m.nodes.len() {
        if k == entry || k == exit {
            continue;
        }
        let outs = m.nodes[k].out.len() as i32;
        m.nodes[k].arena = if m.nodes[k].keller {
            "ABMap.map_boss".to_string()
        } else if let Entry::Order { map, .. } = e {
            map.clone()
        } else {
            pick_arena(&inp.arenas, outs, &mut rng)
        };
    }
    number_exits(&mut m.nodes, matches!(e, Entry::OldHyper { .. }), &mut rng);
    m.rng = rng.0;
    m
}

fn number_exits(nodes: &mut [Node], mut hyper: bool, rng: &mut ScreenRng) {
    for n in nodes {
        n.exit_no = vec![0; n.out.len()];
        let mut odd = false;
        for _ in 0..5 {
            odd ^= rng.int(0, 1) != rng.int(0, 1);
        }
        if hyper && odd {
            if let Some(first) = n.exit_no.first_mut() {
                *first = u8::MAX;
            }
            hyper = false;
        }
    }
}

/// Шаг корабля по карте перелёта: место, курс (радианы, `0` — вправо, `π/2` — вниз).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Course {
    pub x: f64,
    pub y: f64,
    pub heading: f64,
}

impl Course {
    /// У узла `from`, курсом на узел `to`.
    pub fn toward(from: (f64, f64), to: (f64, f64)) -> Self {
        Self {
            x: from.0,
            y: from.1,
            heading: (to.1 - from.1).datan2(to.0 - from.0),
        }
    }

    /// Один такт к точке `to`: курс отличается на 4° и больше — дуга по 4° и 4 точки за шаг (короче, если по такой дуге на
    /// узел не выйти), потом прямая. `true` — дошёл.
    pub fn advance(&mut self, to: (f64, f64)) -> bool {
        const STEP: f64 = 4.0;
        let turn = STEP.to_radians();
        let (dx, dy) = (to.0 - self.x, to.1 - self.y);
        let d = dx.dhypot(dy);
        if d <= STEP {
            (self.x, self.y) = to;
            return true;
        }
        let bearing = dy.datan2(dx);
        let tau = std::f64::consts::TAU;
        let diff = (bearing - self.heading + tau * 1.5).rem_euclid(tau) - tau / 2.0;
        if diff.abs() < turn {
            self.heading = bearing;
            self.x += dx * STEP / d;
            self.y += dy * STEP / d;
            return false;
        }
        // Окружность по касательной к курсу через точку узла: `R = d / (2·sin разницы)`.
        let across: f64 = 2.0 * diff.abs().dsin();
        let step = STEP.min(d / across.max(1e-9) * turn);
        self.heading += turn.copysign(diff);
        self.x += self.heading.dcos() * step;
        self.y += self.heading.dsin() * step;
        false
    }
}

impl TransitMap {
    /// Вид узла за первым подходящим выходом для блоков цвета.
    pub fn exit_kind(&self, at: usize, number: u8) -> Option<u8> {
        let node = self.nodes.get(at)?;
        if node.exit_no.first() == Some(&u8::MAX) {
            return None;
        }
        let index = node.exit_no.iter().position(|&n| n == number)?;
        Some(self.nodes.get(*node.out.get(index)?)?.kind)
    }
}

/// Прореживание старого гипера. Обнуляем только подход, сама вероятность
/// боя и уже выбранный безопасный путь не меняются. Порядок узлов может быть любым.
fn thin_approach(nodes: &[Node], cost: &mut [i32]) {
    let mut incoming = vec![false; nodes.len()];
    loop {
        incoming.fill(false);
        for (a, n) in nodes.iter().enumerate() {
            if cost[a] > 0 {
                for &b in &n.out {
                    incoming[b] = true;
                }
            }
        }
        let mut changed = false;
        for (k, n) in nodes.iter().enumerate() {
            if cost[k] > 0 && !incoming[k] && n.out.iter().any(|&b| cost[b] > 0) {
                cost[k] = 0;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

/// Опасность подхода: у узла с опасностью > 0 — наименьшая сумма опасностей узлов на входящем пути назад до
/// узла с опасностью 0 (без самого узла).
fn approach(m: &TransitMap) -> Vec<i32> {
    let n = m.nodes.len();
    // Беллман — Форд по связям: путь начинается узлом с опасностью 0 (вклад 0).
    let mut cost = vec![i32::MAX; n];
    for _ in 0..n {
        let mut changed = false;
        for (a, x) in m.nodes.iter().enumerate() {
            // Сумма до `a` включительно: 0 у безопасного, иначе cost[a] + опасность a.
            let through = if x.danger == 0 {
                0
            } else if cost[a] == i32::MAX {
                continue;
            } else {
                cost[a] + x.danger
            };
            for &b in &x.out {
                if through < cost[b] {
                    cost[b] = through;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    (0..n)
        .map(|k| {
            if m.nodes[k].danger == 0 || cost[k] == i32::MAX {
                0
            } else {
                cost[k]
            }
        })
        .collect()
}

/// Арена узла: блоки, у которых `Portal` содержит число выходов; вес — `Priority`, тяга
/// `R(0, сумма всех Priority − 1)`, проход по кругу. Подходящих нет — первый блок.
fn pick_arena(arenas: &[(String, Vec<i32>, i32)], outs: i32, rng: &mut ScreenRng) -> String {
    let total: i32 = arenas.iter().map(|a| a.2.max(0)).sum();
    if total <= 0 {
        return arenas.first().map(|a| a.0.clone()).unwrap_or_default();
    }
    let mut v = rng.int(0, total - 1);
    if !arenas.iter().any(|a| a.1.contains(&outs)) {
        return arenas[0].0.clone();
    }
    let mut k = 0;
    loop {
        let a = &arenas[k % arenas.len()];
        if a.1.contains(&outs) {
            v -= a.2.max(0);
            if v < 0 {
                return a.0.clone();
            }
        }
        k += 1;
    }
}

/// Масштаб старого гипера по `HK`.
pub fn hyper_scale(hk: i32) -> f64 {
    let h = f64::from(hk);
    match hk {
        i32::MIN..=0 => 0.2,
        1..=4 => remap(h, 1.0, 4.0, 0.3, 0.5),
        5..=12 => remap(h, 5.0, 12.0, 0.5, 0.8),
        13..=30 => remap(h, 13.0, 30.0, 0.8, 1.0),
        31..=80 => remap(h, 31.0, 80.0, 1.0, 1.3),
        _ => remap(h, 81.0, 100.0, 1.3, 1.6),
    }
}

/// Масштаб дыры по `BK`.
pub fn hole_scale(bk: i32) -> f64 {
    let b = f64::from(bk);
    match bk {
        i32::MIN..=0 => 0.1,
        1..=5 => remap(b, 1.0, 5.0, 0.5, 0.6),
        6..=12 => remap(b, 6.0, 12.0, 0.6, 0.8),
        13..=23 => remap(b, 13.0, 23.0, 0.8, 1.0),
        24..=40 => remap(b, 24.0, 40.0, 1.0, 1.3),
        _ => remap(b, 41.0, 100.0, 1.3, 1.6),
    }
}

/// Противники и минералы узла.
fn fill(
    e: &Entry,
    inp: &PartyInput,
    danger: i32,
    appr: i32,
    rng: &mut ScreenRng,
) -> (Vec<Foe>, Vec<i32>) {
    let q = if inp.q > 0.0 { inp.q } else { 1.0 };
    let wealth = remap(inp.wealth, inp.avg_capital / 2.0, inp.max_wealth, 0.8, 1.1);
    // Виды орудий от техуровня зависят только в старом гипере; у дыры и заказа скрипта — всегда 0…6.
    let (wmin, wmax) = if matches!(e, Entry::OldHyper { .. }) {
        (
            round(remap(inp.tech, 3.0, 8.0, 0.0, 6.0)),
            round(remap(inp.tech, 3.0, 8.0, 5.0, 11.0)),
        )
    } else {
        HOLE_WEAPONS
    };
    let mut foes = Vec::new();
    match e {
        Entry::OldHyper { .. } => {
            let (cond, lo, hi) = match danger {
                0 => (90, 1, 2),
                1..=20 => (80, 2, 3),
                21..=30 => (50, 2, 3),
                31..=60 => (10, 2, 4),
                61..=90 => (5, 2, 5),
                _ => (-1, 4, 5),
            };
            let mut n = if cond < 0 || rng.int(0, 100) > cond {
                rng.int(lo, hi)
            } else {
                0
            };
            if n > 0
                && f64::from(rng.int(0, 100)) < remap(f64::from(inp.hk), 20.0, 300.0, 0.0, 90.0)
            {
                n = 0;
            }
            let hk = f64::from(inp.hk);
            if hk < 4.0 / q {
                n = n.min(2);
            } else if hk < 10.0 / q {
                n = n.min(3);
            }
            // Новичку — ровно один, даже если условие числа не выполнено.
            if inp.hk == 0 {
                n = 1;
            }
            let base = hyper_scale(inp.hk)
                * remap(f64::from(danger), 0.0, 100.0, 0.8, 1.2)
                * wealth
                * remap(inp.stb, 0.2, 1.0, 0.5, 1.2)
                * q;
            // Первый корабль берёт следующий по кругу номер после вытянутого.
            let mut k = rng.int(1, 5);
            for idx in 0..n {
                k = k % 5 + 1;
                let object_seed = Some(rng.seed());
                let f = match idx {
                    0 => rng.real(1.0, 1.3),
                    1 => rng.real(0.7, 1.1),
                    _ => rng.real(0.2, 0.6),
                };
                let s = base * f;
                let hp = round(150f64.max((1.2 * f64::from(inp.hull_weight)).min(525.0 * s)));
                let size = round(remap(f64::from(hp), 150.0, 900.0, 50.0, 80.0));
                let hp = round(f64::from(hp) * inp.durability.max(0.0));
                let d = f64::from(size);
                let first = rng.int(wmin, wmax);
                let mut extra = 0;
                if idx == 0 {
                    extra += 1 + i32::from(inp.stb > 0.9 || inp.wb > 0.9);
                }
                extra += i32::from(inp.stb > 0.7 || inp.wb > 0.7);
                extra += i32::from(rng.int(0, danger.max(0)) < danger);
                foes.push(Foe {
                    image: format!("Ship.HS.{k}"),
                    hp,
                    max_hp: hp,
                    size,
                    speed: remap(d, 50.0, 80.0, 7.0, 5.0) * q,
                    turn: remap(d, 50.0, 80.0, 3.0, 2.0) * q,
                    object_seed,
                    weapons: weapon_series(wmin, wmax, 1 + extra, first),
                    damage: inp.damage,
                    ..Foe::default()
                });
            }
            let budget = hyper_budget(budget(inp), danger + appr, foes.len());
            let minerals = minerals(inp.hook_tech, budget, rng);
            (foes, minerals)
        }
        Entry::Hole { .. } => {
            let mut n = 6.min(rng.int(2, 4) + round(remap(inp.tech, 4.0, 8.0, 0.0, 2.0)));
            if inp.bk == 0 {
                n = 1;
            } else if f64::from(inp.bk) < 5.0 / q {
                n = n.min(2);
            }
            let base = hole_base(inp, wealth, q);
            let mut k = rng.int(0, 2);
            for idx in 0..n {
                k = (k + 1) % 3;
                let object_seed = Some(rng.seed());
                let f = match idx {
                    0 => rng.real(1.0, 1.5),
                    1 => rng.real(0.7, 1.1),
                    _ => rng.real(0.2, 0.6),
                };
                let (hp, size) = hole_hp(inp, base * f);
                foes.push(Foe {
                    image: format!("Ship.X.{k}"),
                    hp,
                    max_hp: hp,
                    size,
                    object_seed,
                    weapons: hole_weapons(inp, idx as usize, danger, wmin, wmax, rng),
                    damage: inp.damage,
                    ..hole_motion(inp, size, q)
                });
            }
            let budget = round(budget(inp) * remap(f64::from(n), 2.0, 4.0, 0.8, 1.2));
            // Уровень галактики к этому месту уже пересчитан: число противников — по прежнему, минералы — по новому.
            let minerals = minerals(inp.hook_fresh, budget, rng);
            (foes, minerals)
        }
        Entry::Order { ships, .. } => {
            let base = hole_base(inp, wealth, q);
            let mut seeds = ScreenRng(rng.0);
            for (idx, o) in ships.iter().enumerate() {
                let f = match idx {
                    0 => rng.real(1.0, 1.5),
                    1 => rng.real(0.7, 1.1),
                    _ => rng.real(0.2, 0.6),
                };
                let pct = |x: i32, p: i32| round(f64::from(x) * f64::from(p) / 100.0);
                let second = o.from_game.as_ref().map_or(0, |g| g.second);
                let (hp, max_hp, size, w) = match &o.from_game {
                    Some(g) => (
                        pct(g.hp, o.hp_pct),
                        pct(g.max_hp, o.hp_pct),
                        g.size,
                        g.weapons.clone(),
                    ),
                    None => {
                        let (hp, size) =
                            order_dimensions(inp.hull_weight, base * f, o.hp_pct, &o.image);
                        let w = hole_weapons(inp, idx, danger, wmin, wmax, rng);
                        (hp, hp, size, w)
                    }
                };
                foes.push(Foe {
                    image: o.image.clone(),
                    hp,
                    max_hp,
                    size,
                    weapons: w,
                    second,
                    // Правила «прочность» и «урон в боях» — не для заказа скрипта.
                    damage: f64::from(o.dmg_pct) / 100.0,
                    team: o.team,
                    label: o.label.clone(),
                    mods: Some(o.mods),
                    object_seed: Some(seeds.seed()),
                    ..hole_motion(inp, size, q)
                });
            }
            (foes, Vec::new())
        }
    }
}

fn split_foes(foes: &mut [Foe]) {
    let mut teams = std::collections::BTreeMap::new();
    for f in foes.iter_mut().filter(|f| f.team != 1) {
        let next = teams.len() as i32 + 2;
        f.team = *teams.entry((f.team, &f.image)).or_insert(next);
    }
}

fn hole_base(inp: &PartyInput, wealth: f64, q: f64) -> f64 {
    hole_scale(inp.bk) * q * wealth * remap(inp.stb, 0.2, 1.0, 0.5, 1.1)
}

/// Скриптовый заказ без исходного корабля мира.
fn order_dimensions(weight: i32, scale: f64, pct: i32, key: &str) -> (i32, i32) {
    let base = round(150f64.max((1.2 * f64::from(weight)).min(525. * scale)));
    let hp = (i64::from(base) * i64::from(pct) / 100) as i32;
    let size = if key.starts_with('R') {
        128
    } else {
        round(remap(f64::from(hp), 150., 900., 50., 80.))
    };
    (hp, size)
}

/// Прочность и диаметр противника дыры: при `BK = 0` — 150, иначе как у старого гипера; затем × «прочность в боях».
fn hole_hp(inp: &PartyInput, s: f64) -> (i32, i32) {
    let hp = if inp.bk == 0 {
        150
    } else {
        round(150f64.max((1.2 * f64::from(inp.hull_weight)).min(525.0 * s)))
    };
    let size = round(remap(f64::from(hp), 150.0, 900.0, 50.0, 80.0));
    (round(f64::from(hp) * inp.durability.max(0.0)), size)
}

/// Скорость и поворот противника дыры: `remap(диаметр → 7, 5)` и `→ 4, 3`, обе × `remap(BK; 0, 30 → 0,6, 1)` × `Q`.
fn hole_motion(inp: &PartyInput, size: i32, q: f64) -> Foe {
    let d = f64::from(size);
    let k = remap(f64::from(inp.bk), 0.0, 30.0, 0.6, 1.0) * q;
    Foe {
        speed: remap(d, 50.0, 80.0, 7.0, 5.0) * k,
        turn: remap(d, 50.0, 80.0, 4.0, 3.0) * k,
        ..Foe::default()
    }
}

/// Орудия противника дыры: всегда два, первому ещё 1 и ещё 1 при (`BK > 0` и `StB > 0,9`) или `WB > 0,9`; при `BK > 0`
/// — ещё по правилу старого гипера (`> 0,7`, опасность).
fn hole_weapons(
    inp: &PartyInput,
    idx: usize,
    danger: i32,
    wmin: i32,
    wmax: i32,
    rng: &mut ScreenRng,
) -> Vec<u8> {
    let first = rng.int(wmin, wmax);
    let mut n = 2;
    if idx == 0 {
        n += 1 + i32::from((inp.bk > 0 && inp.stb > 0.9) || inp.wb > 0.9);
    }
    if inp.bk > 0 {
        n += i32::from(inp.stb > 0.7 || inp.wb > 0.7);
        n += i32::from(rng.int(0, danger.max(0)) < danger);
    }
    weapon_series(wmin, wmax, n, first)
}

/// `n` аркадных видов орудий: первый `R(Min, Max)`, следующие — по кругу в `Min…Max`.
fn weapons(wmin: i32, wmax: i32, n: i32, rng: &mut ScreenRng) -> Vec<u8> {
    weapon_series(wmin, wmax, n, rng.int(wmin, wmax))
}

fn weapon_series(wmin: i32, wmax: i32, n: i32, mut k: i32) -> Vec<u8> {
    let (lo, hi) = (wmin.min(wmax), wmin.max(wmax));
    (0..n.max(0))
        .map(|_| {
            let v = k;
            k = if k >= hi { lo } else { k + 1 };
            v.clamp(0, 17) as u8
        })
        .collect()
}

/// Бюджет минералов: `min(сила захвата уровня 8, богатство div 40 div средняя цена минералов)`.
fn budget(inp: &PartyInput) -> f64 {
    let by_wealth = if inp.mineral_price > 0.0 {
        ((inp.wealth as i64 / 40) as f64 / inp.mineral_price).floor()
    } else {
        0.0
    };
    f64::from(inp.hook_max).min(by_wealth)
}

fn hyper_budget(base: f64, danger: i32, foes: usize) -> i32 {
    let scaled = round(base * remap(f64::from(danger), 0.0, 250.0, 0.2, 1.2));
    round(f64::from(scaled) * remap(foes as f64, 0.0, 4.0, 0.8, 1.2))
}

fn minerals(hook: i32, b: i32, rng: &mut ScreenRng) -> Vec<i32> {
    let b = b.max(0);
    let mut out = Vec::new();
    let mut sum = 0;
    while out.len() < 8 && sum <= b {
        let pile = round(rng.real(0.6, 1.3) * f64::from(hook)).min(rng.int(b / 8, b / 2)) + 1;
        rng.int(1, i32::MAX);
        sum += pile;
        out.push(pile);
    }
    out
}

/// «Сотни»: `Round(x) div 100 · 100`.
fn hundreds(x: f64) -> i32 {
    round(x).div_euclid(100) * 100
}

/// Келлер и свита: предел и прочность Келлера по `HK + BK`, свита `L6 + 1`.
fn keller_foes(inp: &PartyInput, rng: &mut ScreenRng) -> Vec<Foe> {
    let q = if inp.q > 0.0 { inp.q } else { 1.0 };
    let k = inp.keller.clone().unwrap_or_default();
    let wins = inp.hk + inp.bk;
    let (dmax, dhp) = match wins {
        i32::MIN..=10 => (2.0, 2.0),
        11..=20 => (1.6, 1.5),
        21..=52 => (1.3, 1.3),
        _ => (1.0, 1.0),
    };
    let max_hp = 2000.max(hundreds(f64::from(k.max_hp) / dmax));
    let hp = 1000.max(hundreds(f64::from(k.hp) / dhp));
    let hp = round(f64::from(hp) * q).min(max_hp);
    let mut out = vec![Foe {
        image: "Ruins.Keller".to_string(),
        object_seed: Some(rng.seed()),
        hp,
        max_hp,
        size: 128,
        speed: 6.0 * q,
        turn: 3.0 * q,
        weapons: k.weapons.clone(),
        // Правила «прочность» и «урон в боях» — не для Келлера и свиты.
        damage: 1.0,
        keller: true,
        ..Foe::default()
    }];
    for idx in 0..=inp.l6.max(0) {
        let object_seed = Some(rng.seed());
        let (image, size, hp, w) = if idx == 0 {
            let w = weapons(8, 13, 2, rng);
            ("Ship.Keller.K1".to_string(), 100, hp / 2, w)
        } else {
            let v = rng.int(3, 5);
            let size = 90 - 10 * v + rng.int(0, 10);
            let w = weapons(5, 10, 2, rng);
            (
                format!("Ship.Keller.K{v}"),
                size,
                round(100.0 * f64::from(8 - v) * q),
                w,
            )
        };
        out.push(Foe {
            object_seed,
            image,
            hp,
            max_hp: hp,
            size,
            speed: 7.0 * q,
            turn: 4.0 * q,
            weapons: w,
            damage: 1.0,
            keller: true,
            ..Foe::default()
        });
    }
    out
}

impl TransitMap {
    /// Число входящих связей узла `k`.
    pub fn inputs(&self, k: usize) -> usize {
        self.ins(k)
    }

    /// Узел по месту в сетке.
    pub fn node_at(&self, i: i32, j: i32) -> Option<usize> {
        self.find(i, j)
    }

    /// Наименее опасный путь от узла `from` к выходу: стоимость узла — опасность + 0,001; список узлов после
    /// `from` до выхода включительно.
    pub fn safest_path(&self, from: usize) -> Vec<usize> {
        self.path_to(from, self.exit)
    }

    /// Маршрут к выбранному узлу по направлению связей.
    pub fn path_to(&self, from: usize, target: usize) -> Vec<usize> {
        let n = self.nodes.len();
        if from >= n || target >= n {
            return Vec::new();
        }
        let mut cost = vec![f64::INFINITY; n];
        let mut next = vec![usize::MAX; n];
        cost[target] = 0.0;
        for _ in 0..n {
            let mut changed = false;
            for a in 0..n {
                for &b in &self.nodes[a].out {
                    let c = cost[b] + f64::from(self.nodes[b].danger) + 0.001;
                    if c < cost[a] {
                        cost[a] = c;
                        next[a] = b;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let mut path = Vec::new();
        let mut cur = from;
        while cur != target && next[cur] != usize::MAX && path.len() <= n {
            cur = next[cur];
            path.push(cur);
        }
        path
    }
}
