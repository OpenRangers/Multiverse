use crate::geom::{P, idist, seg_near};
use crate::layout::{Const, Layout, STARS};
use crate::systems::Systems;
use mv_world::ai::rng::ShipRng;
use mv_world::econ::rd;

/// Созвездие с id 20 — последнее.
const HIDDEN: usize = 19;
/// Звезда, вокруг которой ищутся пиратские звёзды; она и следующая — пиратские всегда.
const PIRATE_STAR: usize = 70;
/// Сторона звезды (`control[0]`): коалиция, доминаторы, пираты.
pub const SIDE_COALITION: u8 = 0;
pub const SIDE_DOMINATORS: u8 = 1;
pub const SIDE_PIRATES: u8 = 2;

/// Зерно корабля — `I[100 000, 2³¹ − 1]` (Г).
fn ship_seed(g: &mut ShipRng) -> i32 {
    g.int(100_000, i32::MAX)
}

/// Таблица расстояний звезды `from`: все звёзды с целым расстоянием `Round(√(dx² + dy²))` в `f32`, порядок —
/// обменами (`i = 0 … n−2`, `j = i … n−1`, обмен при `d[j] < d[i]`); элемент 0 — сама звезда.
pub fn distances(stars: &[P], from: usize) -> Vec<(usize, i32)> {
    let mut t: Vec<(usize, i32)> = (0..stars.len())
        .map(|j| (j, idist(stars[from], stars[j])))
        .collect();
    for i in 0..t.len().saturating_sub(1) {
        for j in i..t.len() {
            if t[j].1 < t[i].1 {
                t.swap(i, j);
            }
        }
    }
    t
}

/// Параметры партии для этапов 2б–3.
#[derive(Clone, Debug, Default)]
pub struct Party {
    /// Раса игрока 0…4.
    pub race: u8,
    /// Характер 1…5.
    pub character: u8,
    pub difficulty: [u8; 8],
    /// Свои правила партии, 44 байта; пусто — без тонкой настройки.
    pub rules: Vec<u8>,
}

impl Party {
    /// Эффективный уровень `Э`: при своих правилах — байт 1 («сила доминаторов»), иначе сумма уровней.
    pub fn effective(&self) -> i32 {
        if self.rules.first().is_some_and(|&b| b != 0) {
            i32::from(self.rules.get(1).copied().unwrap_or(0))
        } else {
            self.difficulty.iter().map(|&x| i32::from(x)).sum()
        }
    }
}

/// Карьеры по характеру: `[торговец, пират, воин]`, тяги Г.
pub fn careers(g: &mut ShipRng, character: u8) -> [i32; 3] {
    careers_with(&Default::default(), g, character)
}
pub fn careers_with(
    cfg: &mv_world::balance::Generation,
    g: &mut ShipRng,
    character: u8,
) -> [i32; 3] {
    match character {
        1 | 2 => {
            let (lo, hi, d) = if character == 1 {
                (
                    cfg.career_middle,
                    cfg.career_high,
                    (cfg.second_min, cfg.second_max),
                )
            } else {
                (
                    cfg.career_low,
                    cfg.career_middle,
                    (cfg.third_min, cfg.third_max),
                )
            };
            let warrior = g.int(lo, hi);
            let pirate = (100 - warrior) / g.int(d.0, d.1);
            [100 - warrior - pirate, pirate, warrior]
        }
        3 => {
            let trader = g.int(cfg.career_middle, cfg.career_high);
            let pirate = (100 - trader) / g.int(cfg.second_min, cfg.second_max);
            [trader, pirate, 100 - trader - pirate]
        }
        _ => {
            let pirate = if character == 4 {
                g.int(cfg.career_low, cfg.career_middle)
            } else {
                g.int(cfg.career_middle, cfg.career_high)
            };
            let trader = (100 - pirate) / g.int(cfg.second_min, cfg.second_max);
            [trader, pirate, 100 - pirate - trader]
        }
    }
}

/// Игрок до заведения в мире: зерно корабля, карьеры (тянутся дважды, остаются вторые),
/// зерно источника появления доминаторов. Тяги заведения — в мире, здесь пропущены.
#[derive(Clone, Copy, Debug, Default)]
pub struct Player {
    pub seed: i32,
    pub careers: [i32; 3],
    pub source_seed: i32,
    /// Состояние Г перед заведением рейнджера-игрока: после зерна и первых карьер.
    pub creation_rng: u32,
}

/// Игрок: зерно, карьеры, заведение, карьеры ещё раз, затем зерно источника доминаторов. `created` —
/// состояние Г после заведения, если его уже посчитал мир; `None` — заведение без тяг (первый проход).
pub fn player(g: &mut ShipRng, character: u8, created: Option<u32>) -> Player {
    player_with(&Default::default(), g, character, created)
}
pub(crate) fn player_with(
    cfg: &mv_world::balance::Generation,
    g: &mut ShipRng,
    character: u8,
    created: Option<u32>,
) -> Player {
    let seed = ship_seed(g);
    careers_with(cfg, g, character);
    let creation_rng = g.0;
    if let Some(s) = created {
        g.0 = s;
    }
    let careers = careers_with(cfg, g, character);
    let source_seed = ship_seed(g);
    Player {
        seed,
        careers,
        source_seed,
        creation_rng,
    }
}

/// Итог этапов 2б–3 с зерна Террона.
#[derive(Clone, Debug)]
pub struct Start {
    /// Звезда игрока и домашняя планета (после «старта в центре»).
    pub player_star: usize,
    pub home_planet: usize,
    /// Звезда источника появления доминаторов — последняя в таблице звезды игрока.
    pub source_star: usize,
    /// 1-я, 2-я, 3-я ближайшие к звезде игрока (элементы 1…3 её таблицы расстояний) — места станций этапа 5.
    pub nearest: [usize; 3],
    /// Террон, Блазер, Келлер: звезда и зерно корабля.
    pub bosses: [(usize, i32); 3],
    /// Владелец и раса каждой планеты общего списка после Террона: обитаемые и пиратские планеты его звезды —
    /// малокские.
    pub owners: Vec<(u8, u8)>,
    /// Сторона каждой звезды.
    pub side: Vec<u8>,
    /// Номер текстового квеста у каждой планеты общего списка (`-1` — нет).
    pub quests: Vec<i32>,
    /// Ярус удалённости и видимость каждого созвездия.
    pub tiers: Vec<u8>,
    pub visible: Vec<bool>,
    /// Генератор галактики после квестов.
    pub galaxy: ShipRng,
}

/// Квест из `PlanetQuest.PlanetQuest` в порядке параметров блока (по строке имени): номер, маска рас заказчика, маска
/// владельцев цели.
#[derive(Clone, Copy, Debug)]
pub struct QuestHead {
    pub number: i32,
    pub races: u8,
    pub targets: u8,
}

/// Общее ребро контуров двух созвездий (после скрытия).
fn share_edge(a: &Const, b: &Const) -> bool {
    a.contour
        .iter()
        .any(|e| b.contour.iter().any(|f| seg_near(e, f)))
}

/// Этапы 2б (с зерна Террона) и 3: боссы, стороны звёзд, квесты, ярусы и видимость.
///
/// `g` — генератор галактики прямо перед зерном Террона; `consts` — созвездия после скрытия; `quest_ok` — разрешает ли
/// шаблон планеты квест (по номеру шаблона).
pub fn bosses_sides_quests(
    g: &mut ShipRng,
    lay: &Layout,
    consts: &[Const],
    sys: &Systems,
    party: &Party,
    quests: &[QuestHead],
    quest_ok: &dyn Fn(usize) -> bool,
) -> Option<Start> {
    let pts: Vec<P> = lay.stars.iter().map(|z| [z.x, z.y]).collect();
    let player_star = sys.home_star?;
    let home_planet = sys.home_planet?;
    let terron_star = sys.terron_star?;
    let mine = distances(&pts, player_star);
    let source_star = mine.last()?.0;
    let nearest = mine.get(1).map(|x| x.0);
    let constellation = |z: usize| lay.stars[z].constellation;

    // Боссы: места по таблице звезды Террона с элемента 0, мимо звезды игрока; зёрна подряд.
    let places: Vec<usize> = distances(&pts, terron_star)
        .iter()
        .map(|x| x.0)
        .filter(|&z| z != player_star)
        .take(3)
        .collect();
    let mut bosses = [(0usize, 0i32); 3];
    for (k, b) in bosses.iter_mut().enumerate() {
        *b = (*places.get(k)?, ship_seed(g));
    }
    let boss_here = |z: usize| bosses.iter().any(|b| b.0 == z);
    let owners: Vec<(u8, u8)> = sys
        .planets
        .iter()
        .map(|p| {
            if p.star == bosses[0].0 && (p.owner <= 4 || p.owner == 7) {
                (0, 0)
            } else {
                (p.owner, p.race)
            }
        })
        .collect();

    // Стороны звёзд.
    let mut side = vec![SIDE_COALITION; STARS];
    let fit = |z: usize| {
        constellation(z) != constellation(player_star)
            && Some(z) != nearest
            && constellation(z) != HIDDEN
    };
    let percent = sys.generation.dominator_base
        + rd(sys.generation.dominator_step * f64::from(party.effective()));
    let n = rd(f64::from(percent as f32 * (73.0f32 / 100.0))).min(72);
    let blazer = distances(&pts, bosses[1].0);
    for i in 0..=n as usize {
        let Some(&(z, _)) = blazer.get(i) else {
            break;
        };
        if !fit(z) {
            continue;
        }
        if boss_here(z) {
            side[z] = SIDE_DOMINATORS;
        }
        if (constellation(z) >= 5 || g.unit() >= sys.generation.first_keep)
            && ((n / 2) as usize > i || g.unit() < sys.generation.later_take)
        {
            side[z] = SIDE_DOMINATORS;
        }
    }
    let l0 = i32::from(party.difficulty[0]);
    let p = sys.generation.pirate_base + sys.generation.pirate_step * l0;
    let n2 = rd(f64::from((73.0f32 / 100.0) * p as f32));
    let around = distances(&pts, PIRATE_STAR);
    for i in 0..=n2.max(0) as usize {
        let Some(&(z, _)) = around.get(i) else {
            break;
        };
        if !fit(z) {
            continue;
        }
        if (constellation(z) >= 5 || g.unit() >= sys.generation.first_keep)
            && ((n2 / 2) as usize > i || g.unit() < sys.generation.later_take)
        {
            side[z] = SIDE_PIRATES;
        }
    }
    side[PIRATE_STAR] = SIDE_PIRATES;
    side[PIRATE_STAR + 1] = SIDE_PIRATES;

    // Текстовые квесты: доминаторских планет ещё нет (их делает этап 4).
    let total = sys.planets.len();
    let mut quest = vec![-1i32; total];
    for q in quests {
        let x = g.int(0, total as i32 - 1) as usize;
        for j in 0..total {
            let k = (x + 1 + j) % total;
            let pl = &sys.planets[k];
            if quest[k] >= 0
                || constellation(pl.star) == HIDDEN
                || !pl.template.is_some_and(quest_ok)
            {
                continue;
            }
            let cells: i32 = pl.surface.iter().sum();
            let land = pl.surface[1] as f32;
            let share = if (j as f32) >= sys.generation.quest_late * total as f32 {
                sys.generation.quest_small
            } else {
                sys.generation.quest_large
            };
            if cells <= 0 || land < share * cells as f32 {
                continue;
            }
            let (owner, race) = owners[k];
            let owner_ok = if owner == 6 {
                q.targets & (1 << 6) != 0
            } else {
                q.targets & (1 << race.min(7)) != 0
                    || (q.targets == 0 && q.races & (1 << race.min(7)) != 0)
            };
            if owner_ok {
                quest[k] = q.number;
                break;
            }
        }
    }

    // Ярусы удалённости и видимость (п. 3).
    let pc = constellation(player_star);
    let nc = consts.len();
    let mut tiers: Vec<u8> = (0..nc)
        .map(|c| u8::from(!(c == pc || share_edge(&consts[c], &consts[pc]))) * 3)
        .collect();
    let visible: Vec<bool> = tiers.iter().map(|&t| t == 0).collect();
    for t in 0..2u8 {
        for c in 0..nc {
            if tiers[c] == 3 && (0..nc).any(|d| tiers[d] == t && share_edge(&consts[c], &consts[d]))
            {
                tiers[c] = t + 1;
            }
        }
    }
    for b in &bosses {
        tiers[constellation(b.0)] = 3;
    }
    let nearest = [mine.get(1)?.0, mine.get(2)?.0, mine.get(3)?.0];
    Some(Start {
        player_star,
        home_planet,
        source_star,
        nearest,
        bosses,
        owners,
        side,
        quests: quest,
        tiers,
        visible,
        galaxy: *g,
    })
}
