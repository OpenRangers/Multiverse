//! Новая игра целиком без мира: этапы 1, 2а, скрытие созвездия 20, 2б–3 и смена владельцев планет этапа 4 → модель сейва
//! (`save.rs`). Дальше — мир сервера: заведение игрока, боссы, первые корабли, станции, `OnStart` и 301 сутки
//! предпрогона.

use crate::data::Data;
use crate::hide::hide;
use crate::layout::stage1_with;
use crate::save::{NewGalaxy, new_save};
use crate::stage2b::{
    Party, Player, QuestHead, SIDE_DOMINATORS, SIDE_PIRATES, Start, bosses_sides_quests,
    player_with,
};
use crate::systems::{FindsAt, Input, Rules, ShopItem, stage2a};
use mv_data::sav::Save;
use mv_world::econ::Bound;
use mv_world::shopdata::ShopTables;

/// Владельцы планет.
const OWNER_DOMINATORS: u8 = 5;
const OWNER_NONE: u8 = 6;
const OWNER_PIRATES: u8 = 7;

/// Предметы этапа 2а. У обитаемой планеты есть магазин, у необитаемой — клады.
pub enum PlanetItems {
    Shop(Vec<ShopItem>),
    Finds(FindsAt),
}

/// Итог: модель сейва на сутки 0, игрок до заведения, итог этапов 2б–3.
pub struct NewGame {
    pub save: Save,
    pub player: Player,
    pub start: Start,
    /// Транклюкаторов в находках этапа 2а: номера кораблей 1…k.
    pub tranclucators: u32,
    /// У магазинов и кладов общий счётчик номеров предметов. Мир кладёт их в порядке создания планет.
    pub items: Vec<(u32, PlanetItems)>,
}

/// Новая галактика по зерну `seed` и выбору экрана новой игры `party`. `quests` — заголовки планетных квестов в порядке
/// `PlanetQuest.PlanetQuest`; `goods` — границы цен на сутки 0. `None` — дом игрока не нашёлся.
/// Заведение игрока — без тяг Г (первый проход, [`new_game_created`]).
pub fn new_game(
    seed: i32,
    party: &Party,
    data: &Data,
    shop: &ShopTables,
    goods: &[Bound; 8],
    quests: &[QuestHead],
) -> Option<NewGame> {
    new_game_created(seed, party, data, shop, goods, quests, None)
}

pub fn new_game_created(
    seed: i32,
    party: &Party,
    data: &Data,
    shop: &ShopTables,
    goods: &[Bound; 8],
    quests: &[QuestHead],
    created: Option<u32>,
) -> Option<NewGame> {
    let lay = stage1_with(seed, usize::from(party.race), &data.generation);
    let inp = Input {
        data,
        shop,
        race: party.race,
        rules: Rules {
            tech_difficulty: party.difficulty[4],
            ..Rules::from_party(&party.rules)
        },
        stock: goods.map(|b| b.stock),
    };
    let sys = stage2a(&inp, &lay);
    let mut consts = lay.consts.clone();
    let pts: Vec<[f32; 2]> = lay.stars.iter().map(|z| [z.x, z.y]).collect();
    let hidden = hide(&mut consts, &pts);
    let mut g = sys.galaxy;
    let pl = player_with(&data.generation, &mut g, party.character, created);
    let quest_ok = |t: usize| data.planet_templates.get(t).is_some_and(|x| x.quest);
    let start = bosses_sides_quests(&mut g, &lay, &consts, &sys, party, quests, &quest_ok)?;
    let mut save = new_save(&NewGalaxy {
        lay: &lay,
        consts: &consts,
        hidden: &hidden,
        sys: &sys,
        seed,
        difficulty: party.difficulty,
        rules: party.rules.clone(),
        goods: *goods,
    });
    let gx = &mut save.galaxy;
    gx.rng = start.galaxy.0;
    gx.player_star = start.player_star as u32 + 1;
    for (c, k) in gx.constellations.iter_mut().enumerate() {
        k.visible = start.visible.get(c).copied().unwrap_or(false);
    }
    let mut q = 0;
    for (i, z) in gx.stars.iter_mut().enumerate() {
        let side = start.side[i];
        z.control[0] = side;
        if i == start.bosses[0].0
            && let Some(n) = &data.terron_name
        {
            z.name = n.clone();
        }
        for p in &mut z.planets {
            p.text_quest = start.quests.get(q).copied().unwrap_or(-1);
            if let Some(&(owner, race)) = start.owners.get(q) {
                (p.owner, p.race) = (owner, race);
            }
            q += 1;
            // Этап 4, первая часть: смена владельцев по стороне звезды.
            if side == SIDE_DOMINATORS && (p.owner <= 4 || p.owner == OWNER_PIRATES) {
                p.owner = OWNER_DOMINATORS;
            } else if side == SIDE_PIRATES && p.owner != OWNER_NONE {
                p.owner = OWNER_PIRATES;
            }
        }
    }
    Some(NewGame {
        save,
        player: pl,
        start,
        tranclucators: sys.tranclucators,
        items: (sys.planets.into_iter().zip(1..))
            .map(|(p, id)| {
                let items = match p.finds {
                    Some(at) => PlanetItems::Finds(at),
                    None => PlanetItems::Shop(p.shop),
                };
                (id, items)
            })
            .collect(),
    })
}
