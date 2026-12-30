use crate::hide::Hidden;
use crate::layout::{Const, Layout};
use crate::systems::{GPlanet, Systems};
use mv_data::sav::{
    Asteroid, Constellation, Galaxy, MarketSlot, Planet, PlanetSatellite, Save, Star,
};
use mv_world::econ::{Bound, rd};

/// Вход сборки: итоги этапов и параметры партии.
pub struct NewGalaxy<'a> {
    pub lay: &'a Layout,
    /// Созвездия после скрытия созвездия 20.
    pub consts: &'a [Const],
    pub hidden: &'a Hidden,
    pub sys: &'a Systems,
    /// Зерно галактики.
    pub seed: i32,
    /// Восемь уровней сложности.
    pub difficulty: [u8; 8],
    /// Свои правила партии, 44 байта; пусто — без тонкой настройки.
    pub rules: Vec<u8>,
    /// Границы цен товаров в сутки 0.
    pub goods: [Bound; 8],
}

/// Рынок при создании: количество из генератора, состояние — середина, покупка `rd(сред)`, продажа
/// `rd(сред·0,98 − 1)`, остатки событий 0.
fn market(counts: &[i32; 8], goods: &[Bound; 8]) -> [MarketSlot; 8] {
    std::array::from_fn(|k| {
        let mid = f64::from(goods[k].mid);
        MarketSlot {
            count: counts[k],
            price_state: mid as f32,
            buy: rd(mid),
            sale: rd(mid * 0.98 - 1.0),
            scarcity_days: 0,
            surplus_days: 0,
        }
    })
}

fn planet(id: u32, p: &GPlanet, goods: &[Bound; 8], next_sat: &mut u32) -> Planet {
    let [water, land, mountains] = p.surface;
    Planet {
        id,
        seed: p.seed,
        rng: p.rng,
        name: p.name.clone(),
        orbit_angle: p.angle as f32,
        orbit_radius: p.orbit as f32,
        orbit_speed: p.speed,
        size: p.radius,
        surface: [water, 0, land, 0, mountains, 0],
        orbits: p.probe_orbits.clamp(0, 255) as u8,
        inventions: p.econ.inventions,
        invention_current: p.econ.invention_current,
        invention_points: p.econ.invention_points,
        research_ceiling: p.econ.research_ceiling,
        research_step: p.econ.research_step,
        population: p.population,
        economy: p.economy,
        money: p.money,
        owner: p.owner,
        race: p.race,
        government: p.government,
        market: market(&p.market, goods),
        graph_radius: p.radius.clamp(0, i32::from(u16::MAX)) as u16,
        graph: p.graph.clone(),
        spin_ms: p.spin.clamp(0, i32::from(u16::MAX)) as u16,
        spin_step: p.spin_step,
        ring: p.ring,
        text_quest: -1,
        satellites: p
            .sats
            .iter()
            .map(|s| {
                *next_sat += 1;
                PlanetSatellite {
                    id: *next_sat,
                    graph: s.graph.clone(),
                    state: s.state.clone(),
                    state_len: s.state.len(),
                    angle: s.angle,
                }
            })
            .collect(),
        main_pirate: p.main_pirate,
        ..Planet::default()
    }
}

/// Созвездия: контуры после скрытия, скрытые копии созвездия 20 и поглотителя, связи звёзд отрезками.
fn constellations(g: &NewGalaxy) -> Vec<Constellation> {
    let xy = |i: usize| (g.lay.stars[i].x, g.lay.stars[i].y);
    g.consts
        .iter()
        .enumerate()
        .map(|(c, k)| {
            let (hidden_edges, hidden_polygons) = g
                .hidden
                .hidden
                .iter()
                .find(|(j, _, _)| *j == c)
                .map(|(_, e, t)| (e.clone(), t.clone()))
                .unwrap_or_default();
            Constellation {
                id: c as u32 + 1,
                visible: false,
                star_ids: k.stars.iter().map(|&i| i as u32 + 1).collect(),
                neighbor_ids: k.neighbors.iter().map(|&i| i as u32 + 1).collect(),
                center: k.center,
                edges: k.contour.clone(),
                hidden_edges,
                links: k
                    .links
                    .iter()
                    .map(|&(a, b)| {
                        let ((xa, ya), (xb, yb)) = (xy(a), xy(b));
                        [xa, ya, xb, yb]
                    })
                    .collect(),
                polygons: k.triangles.clone(),
                hidden_polygons,
            }
        })
        .collect()
}

/// Пустая модель сейва: блок правил её слепка (`to_p0_json_cfg`) — таблицы магазина и товаров установки.
pub fn empty_save() -> Save {
    Save {
        header: Default::default(),
        layout: Default::default(),
        film: Default::default(),
        galaxy: Galaxy::default(),
        sections: Default::default(),
        counters: Default::default(),
    }
}

/// Модель сейва новой галактики на сутки 0.
pub fn new_save(g: &NewGalaxy) -> Save {
    use rayon::prelude::*;
    // Номера зависят от порядка звёзд и планет. Раздаём диапазоны до
    // копирования, чтобы потоки не делили счётчики спутников и астероидов.
    let mut next_sat = 0u32;
    let mut next_rock = 0u32;
    let mut planet_ids = Vec::new();
    let starts: Vec<_> = g
        .sys
        .stars
        .iter()
        .map(|z| {
            let start = (next_sat, next_rock);
            for &q in &z.planets {
                planet_ids.push(q as u32 + 1);
                next_sat += g.sys.planets[q].sats.len() as u32;
            }
            next_rock += z.asteroids.len() as u32;
            start
        })
        .collect();
    let stars = g
        .sys
        .stars
        .par_iter()
        .with_min_len(4)
        .enumerate()
        .map(|(i, z)| {
            let (mut next_sat, mut next_rock) = starts[i];
            let planets: Vec<Planet> = z
                .planets
                .iter()
                .map(|&q| {
                    let id = q as u32 + 1;
                    planet(id, &g.sys.planets[q], &g.goods, &mut next_sat)
                })
                .collect();
            let asteroids = z
                .asteroids
                .iter()
                .map(|a| {
                    next_rock += 1;
                    Asteroid {
                        id: next_rock,
                        graph: a.graph.clone(),
                        x: a.rock.px,
                        y: a.rock.py,
                        vx: a.rock.vx,
                        vy: a.rock.vy,
                        mass: a.rock.mass,
                        minerals: a.rock.minerals,
                    }
                })
                .collect();
            let radius = z.radius.clamp(0, i32::from(u16::MAX)) as u16;
            Star {
                id: i as u32 + 1,
                seed: g.lay.stars[i].seed,
                rng: z.rng,
                name: z.name.clone(),
                x: g.lay.stars[i].x,
                y: g.lay.stars[i].y,
                system_radius: radius,
                bg: z.bg,
                planets,
                asteroids,
                constellation: g.lay.stars[i].constellation as u32 + 1,
                control: [0, 0, z.dominator_series.clamp(0, 2) as u8],
                safe_radius: z.safe_radius as f32,
                damage_radius: z.damage_radius as f32,
                radius,
                graph: z.graph.clone(),
                // «Дней без игрока» и «дней с порождения NPC» новой звезды — по 100: иначе станции, дыры и
                // события рынка первые недели предпрогона ждали бы свой срок.
                counters: [100, 100, 0, 0, 0, 0],
                ..Star::default()
            }
        })
        .collect();
    let galaxy = Galaxy {
        seed: g.seed,
        rng: g.sys.galaxy.0,
        constellations: constellations(g),
        stars,
        difficulty: g.difficulty,
        rules: g.rules.clone(),
        planet_ids,
        player_star: g.sys.home_star.map_or(0, |i| i as u32 + 1),
        next_ship_id: 1,
        // Первый магазин или клад открывает свой счётчик, независимый от спутников и астероидов.
        next_item_id: 1,
        day: 0,
        // Показатели рейнджеров при создании галактики.
        avg_capital: 3000,
        max_capital: 3000,
        avg_strength: 1.0,
        max_strength: 1.0,
        // Исследования доминаторов: прогресс 0, материал каждой серии — по сложности «сканирование».
        research: [(0.0, g.sys.generation.research_start(g.difficulty[2])); 3],
        ..Galaxy::default()
    };
    Save {
        galaxy,
        ..empty_save()
    }
}
