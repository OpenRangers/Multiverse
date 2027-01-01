use crate::{ServeOpts, serve_opts};
use anyhow::Context;
use mv_gen::newgame::PlanetItems;
use mv_gen::stage2b::{Party, QuestHead};
use mv_proto::Settings;
use mv_world::model::GoodsRules;
use mv_world::newgame_start::{NewPlayer, StartChoice};
use mv_world::shopdata::ShopTables;
use mv_world::{AiBrain, World};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use tracing::{info, warn};

/// Стек потока, где считается партия: вложенные вызовы скриптов модов идут на глубину до 64, а переполнение стека
/// закрывает весь процесс — у хаба со всеми комнатами.
pub const PARTY_STACK: usize = 16 << 20;

use mv_data::scr::WORLD_TEXT_BLOCKS as TEXT_BLOCKS;

pub fn world_from_sav(sav: &Path, game: &Path, lang: &str, seed: u32) -> anyhow::Result<World> {
    Ok(world_and_screen_from_sav(sav, game, lang, seed)?.0)
}

fn world_and_screen_from_sav(
    sav: &Path,
    game: &Path,
    lang: &str,
    seed: u32,
) -> anyhow::Result<(World, i32)> {
    let inst = mv_data::Install::open(game, lang)?;
    let shots = mv_data::sav::ShotTypes::from_install(&inst)
        .with_context(|| format!("Lang.dat установки {}", game.display()))?;
    let save =
        mv_data::sav::Save::read(sav, &shots).with_context(|| format!("{}", sav.display()))?;
    let cfg = mv_data::sav::MotionCfg::from_install(&inst)
        .with_context(|| format!("Lang.dat установки {}", game.display()))?;
    let name = sav
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let v = mv_data::sav::to_p0_json_cfg(&save, &name, &cfg);
    let mut world = World::from_p0_json(&v.to_string(), seed)?;
    world.rules.balance = balance_with_shop(game, &world.rules.shop)?;
    // Загрузка в игру вызывает пересчёт. Простой импорт снимка
    // для проверки непрерывных суток по-прежнему хранит капитал из файла.
    world.recount_loaded_capital();
    Ok((world, save.galaxy.return_screen))
}

/// Разбор правил до первых расчётов мира. Неизвестный ключ не мешает более старому серверу.
pub fn balance(game: &Path) -> anyhow::Result<Box<mv_world::balance::Balance>> {
    let mods = mv_data::install::chosen_mods(game);
    rules_from_layers(mv_data::cfg::rule_layers(game, &mods)?)
}

pub(crate) fn rules_from_layers(
    layers: Vec<(std::path::PathBuf, mv_data::cfg::BlockPar)>,
) -> anyhow::Result<Box<mv_world::balance::Balance>> {
    rules_with_shop(layers, &ShopTables::default())
}

/// Сначала таблицы данной партии, затем явные изменения правил из установки и модов.
pub fn balance_with_shop(
    game: &Path,
    shop: &ShopTables,
) -> anyhow::Result<Box<mv_world::balance::Balance>> {
    let mods = mv_data::install::chosen_mods(game);
    rules_with_shop(mv_data::cfg::rule_layers(game, &mods)?, shop)
}

pub(crate) fn rules_with_shop(
    layers: Vec<(std::path::PathBuf, mv_data::cfg::BlockPar)>,
    shop: &ShopTables,
) -> anyhow::Result<Box<mv_world::balance::Balance>> {
    let mut rules = Box::<mv_world::balance::Balance>::default();
    rules.read_item_tables(shop);
    for (path, layer) in layers {
        let values = mv_data::cfg::flatten(&layer, "").into_iter().collect();
        let (next, unknown) = rules
            .overlay(values)
            .map_err(|e| anyhow::anyhow!("{} — {e}", path.display()))?;
        for key in unknown {
            warn!("{} — неизвестный ключ {key}", path.display());
        }
        *rules = next;
    }
    Ok(rules)
}

pub fn hosted_sav(sav: &Path, game: &Path, lang: &str) -> anyhow::Result<(World, i32)> {
    let (mut world, screen) = world_and_screen_from_sav(sav, game, lang, 1)?;
    attach_install(&mut world, game, lang);
    attach_imported_scripts(&mut world, game, lang);
    world.after_load();
    world.scripts_on_load();
    Ok((world, screen))
}

/// Выбор экрана новой игры.
#[derive(Clone, Debug)]
pub struct NewParams {
    /// Зерно галактики.
    pub seed: i32,
    /// Раса игрока 0…4, характер 1…5.
    pub race: u8,
    pub character: u8,
    /// Номер предыстории из формы GameSettings или 0 без мода.
    pub background: u8,
    /// Восемь уровней сложности.
    pub difficulty: [u8; 8],
    /// Свои правила партии; пусто — без тонкой настройки.
    pub rules: Vec<u8>,
    /// Суток предпрогона.
    pub prerun: u32,
    /// Имя и портрет игрока; два навыка (0…5), два стартовых предмета (1…12), «железная воля».
    pub name: String,
    pub face: i32,
    pub skills: [u8; 2],
    pub items: [u8; 2],
    pub iron: bool,
}

impl Default for NewParams {
    fn default() -> Self {
        Self {
            seed: 1,
            race: 2,
            character: 3,
            background: 0,
            difficulty: [0; 8],
            rules: Vec::new(),
            prerun: 301,
            name: "Рейнджер".into(),
            face: 0,
            skills: [0, 3],
            items: [1, 2],
            iron: false,
        }
    }
}

/// Данные установки для функций скриптов: строка модов, деревья `Main.dat` и
/// `Lang.dat`. Конфиг не прочитан — деревья пусты.
pub fn attach_install(w: &mut World, game: &Path, lang: &str) {
    w.mods_line = mv_data::install::mod_line(game);
    w.sru_shop = mv_data::install::is_universe(game);
    w.resource_keys = Default::default();
    let inst = match mv_data::Install::open(game, lang) {
        Ok(i) => i,
        Err(e) => {
            warn!("данные установки: {} — нет ({e})", game.display());
            return;
        }
    };
    if let Ok(main) = mv_data::cfg::load_layers(&inst, "Main.dat") {
        w.cfg_main = std::sync::Arc::new(cfg_tree(&main));
        w.load_graph_sizes();
    }
    (w.rules.shop.mod_ship_names, w.rules.shop.mod_ruin_names) = mv_data::cfg::mod_names(&inst);
    let mut cache = mv_data::cfg::load_cache_layers(&inst);
    if let Some(l) = inst.lang.as_deref()
        && let Ok(t) = mv_data::cfg::load_layers(&inst, &format!("{l}\\Lang.dat"))
    {
        w.cfg_lang = std::sync::Arc::new(cfg_tree(&t));
        let tables = mv_data::sav::balance_tables(&t);
        if tables
            .iter()
            .any(|(k, v)| w.rules.shop.item_levels.get(k) != Some(v))
        {
            // В старых mvsave нет чисел маяка, а в слепке таблицы могут быть
            // неполными. Сохраняем приоритет явных настроек поверх языка игры.
            w.rules.shop.item_levels.extend(tables);
            match balance_with_shop(game, &w.rules.shop) {
                Ok(balance) => w.rules.balance = balance,
                Err(e) => tracing::warn!("не удалось обновить таблицы баланса при загрузке: {e}"),
            }
        }
        // Старые mvsave несут бонусы акрина без множителя 100.
        for (hash, key, x) in mv_data::sav::akrin_bonuses(&t) {
            if let Some(i) = (w.micro.iter())
                .position(|m| m.hash == hash && m.bon.get(&key).is_some_and(|old| *old != x))
            {
                w.micro[i].bon.insert(key, x);
            }
        }
        if !w.rules.shop.hull_series.is_empty()
            && w.rules.shop.hull_series.iter().all(|s| s.key.is_empty())
            && let Some(list) = mv_data::sav::extended_hull_series(&t)
            && let Ok(series) = serde_json::from_value(list)
        {
            w.restore_named_series(series);
        }
        if let Ok(cache) = &mut cache {
            cache.add_planet_quest(&t);
        }
    }
    match cache {
        Ok(cache) => {
            w.resource_keys =
                std::sync::Arc::new(cache.files().into_iter().map(|(k, _)| k).collect());
        }
        Err(e) => warn!("скрипты: нет каталога ресурсов ({e})"),
    }
    w.restore_libraries();
}

/// Дерево конфига для мира.
fn cfg_tree(b: &mv_data::cfg::BlockPar) -> mv_world::cfgtree::CfgTree {
    use mv_data::cfg::Value;
    use mv_world::cfgtree::{CfgNode, CfgTree};
    // Порядок добавления, если он другой, — последней записью ([`CfgNode::Added`]).
    let added = Some(b.added()).filter(|v| !v.is_empty());
    CfgTree {
        items: b
            .items
            .iter()
            .map(|it| {
                let v = match &it.value {
                    Value::Param(s) => CfgNode::Param(s.clone()),
                    Value::Block(sub) => CfgNode::Block(cfg_tree(sub)),
                };
                (it.name.clone(), v)
            })
            .chain(added.map(|v| (String::new(), CfgNode::Added(v))))
            .collect(),
    }
}

/// Мир новой игры: генератор (`mv-gen`, этапы 1–3 и смена владельцев этапа 4) → модель сейва → мир, звезда старта —
/// звезда игрока; скрипты и первая загрузка шаблонов; этап 2б в мире — игрок на домашней планете, пересчёт показателей
/// рейнджеров, боссы; этапы 4 и 5; этап 6 — `OnStart` и предпрогон, обычные сутки мира; этап 8 — игрок у центра рейнджеров, корабль по характеру. Номер суток после предпрогона —
/// `prerun`. Корабль игрока — свободный корабль игрока для первого вошедшего.
pub fn world_new(p: &NewParams, game: &Path, lang: &str) -> anyhow::Result<World> {
    world_new_staged(p, game, lang, &|_| {})
}

/// Слепок генератора — начало партии, загрузки сохранения ещё не было (KIBERMAN).
fn generated_world(text: &str, seed: u32) -> anyhow::Result<World> {
    let mut world = World::from_p0_json(text, seed)?;
    world.ai.loads = 0;
    world.price_bounds_loaded = false;
    world.ai.next_planet_id = world.planets.keys().max().map_or(0, |id| id + 2);
    Ok(world)
}

/// Этап 2а. Магазины и клады получают номера предметов по порядку
/// планет, дроны в кладах занимают первые номера кораблей. От номера
/// игрока зависят его покупки и тяги Г, поэтому клады нужны и в пробном мире. Число дронов берём
/// по фактической добыче — мод может изменить пул артефактов из Lang.dat.
fn lay_items(world: &mut World, planets: &[(u32, PlanetItems)]) -> (usize, usize) {
    world.ai.next_ship_id = 1;
    world.next_ship_id = 1;
    let mut other = 0;
    let mut checked = 0;
    for (id, items) in planets {
        match items {
            PlanetItems::Finds(at) => {
                checked += 1;
                other += usize::from(world.newgame_finds(*id, at.start) != at.end);
            }
            PlanetItems::Shop(shop) => {
                let view = mv_world::ai::view::View::new(world);
                let stock = shop
                    .iter()
                    .zip(world.ai.next_item_id..)
                    .map(|(item, id)| item.make(&view, id))
                    .collect();
                world.ai.next_item_id += shop.len() as u32;
                world.planets.get_mut(id).expect("планета генератора").shop = stock;
            }
        }
    }
    world.finds_ready = true;
    (other, checked)
}

/// Как [`world_new`], с отметкой этапов генерации `stage` 1…6 и 8 —
/// вступление новой игры зажигает их по ходу.
pub fn world_new_staged(
    p: &NewParams,
    game: &Path,
    lang: &str,
    stage: &dyn Fn(u8),
) -> anyhow::Result<World> {
    stage(1);
    let inst = mv_data::Install::open(game, lang)?;
    let cfg = mv_data::cfg::Cfg::load(&inst)?;
    let motion = mv_data::sav::MotionCfg::from_install(&inst)
        .with_context(|| format!("Lang.dat установки {}", game.display()))?;
    let mut data = mv_gen::data::Data::from_cfg(&cfg.main, &cfg.lang);
    // Таблицы магазина и товаров — из того же блока правил, что у мира из сейва.
    let rules =
        mv_data::sav::to_p0_json_cfg(&mv_gen::save::empty_save(), "", &motion)["rules"].clone();
    let shop: ShopTables = serde_json::from_value(rules.clone()).unwrap_or_default();
    let goods: GoodsRules =
        serde_json::from_value(rules["goods"].clone()).context("правила товаров")?;
    let balance = balance_with_shop(game, &shop)?;
    data.generation = balance.generation.clone();
    data.economy = balance.economy.clone();
    let bounds = mv_world::econ::bounds_with(
        &balance.economy,
        0,
        i32::from(p.difficulty[1]),
        &goods,
        false,
    );
    let texts = mv_data::scr::lang_texts(&inst, &["PlanetQuest"])?;
    let vfs = mv_data::Vfs::open_install(&inst)?;
    let heads: Vec<QuestHead> = mv_tq::load::planet_quests(&vfs, &texts)
        .iter()
        .map(|(n, _, q, _)| QuestHead {
            number: *n as i32,
            races: q.races,
            targets: q.target_owners,
        })
        .collect();
    let party = Party {
        race: p.race.min(4),
        character: p.character.clamp(1, 5),
        difficulty: p.difficulty,
        rules: p.rules.clone(),
    };
    let new_player = |ng: &mv_gen::newgame::NewGame| NewPlayer {
        seed: ng.player.seed as u32,
        careers: ng.player.careers,
        race: party.race,
        face: p.face,
        name: p.name.clone(),
    };
    let home = |ng: &mv_gen::newgame::NewGame| ng.start.home_planet as u32 + 1;
    let first = mv_gen::newgame::new_game(p.seed, &party, &data, &shop, &bounds, &heads)
        .context("генератор: дом игрока не найден")?;
    stage(2);
    let created = {
        let v = mv_data::sav::to_p0_json_cfg(&first.save, "new", &motion);
        let mut w = generated_world(&v.to_string(), p.seed as u32)?;
        w.rules.balance = balance.clone();
        w.cfg_lang = std::sync::Arc::new(cfg_tree(&cfg.lang));
        lay_items(&mut w, &first.items);
        w.ai.rng = first.player.creation_rng;
        w.new_player(home(&first), &new_player(&first));
        w.ai.rng
    };
    let ng = mv_gen::newgame::new_game_created(
        p.seed,
        &party,
        &data,
        &shop,
        &bounds,
        &heads,
        Some(created),
    )
    .context("генератор: дом игрока не найден")?;
    stage(3);
    let v = mv_data::sav::to_p0_json_cfg(&ng.save, "new", &motion);
    let mut world = generated_world(&v.to_string(), p.seed as u32)?;
    let player = ng.start.player_star as u32 + 1;
    world.rules.balance = balance;
    world.start_star = player;
    // Уже пролог и OnStart мода читают CurrentMods, Main и Lang.
    // В частности, CreatePlanet выбирает шаблон Data.SE.Planet.
    attach_install(&mut world, game, lang);
    attach_scripts(&mut world, Some(game), lang);
    refuse_bad_scripts(&world)?;
    if world.ai.scripts_on {
        world.first_load_templates();
    }
    let (other, checked) = lay_items(&mut world, &ng.items);
    if other > 0 || world.next_ship_id != 1 + ng.tranclucators {
        let text = format!(
            "новая игра: клады {other} планет из {checked} не те, что у генератора; спутников {} вместо {}",
            world.next_ship_id - 1,
            ng.tranclucators
        );
        info!("{text}");
        world.script_log.push(text);
    }
    // Этап 2б: игрок на домашней планете (номер планеты — место в общем списке + 1) на состоянии Г
    // перед заведением, пересчёт показателей рейнджеров; затем Г — после этапа 3; боссы с зёрнами генератора.
    world.ai.rng = ng.player.creation_rng;
    let me = world.new_player(home(&ng), &new_player(&ng));

    if world.ai.rng != created {
        warn!(
            "новая игра: заведение игрока во втором проходе дало Г {} вместо {created}",
            world.ai.rng
        );
    }
    world.ai.rng = ng.start.galaxy.0;
    let bosses = world.new_bosses(ng.start.bosses.map(|(z, s)| (z as u32 + 1, s as u32)));
    info!("новая игра: игрок {me}, боссы {bosses:?} (Террон, Блазер, Келлер)");
    // Этапы 4 и 5: первые корабли и станции — порождениями мира.
    stage(4);
    let ships = world.first_ships();
    stage(5);
    let stations = world
        .first_stations(player, ng.start.nearest.map(|z| z as u32 + 1))
        .len();
    // Этап 5: «невидимый прогресс» рейнджеров, кроме игрока.
    world.newgame_progress();
    info!("новая игра: этап 4 — кораблей {ships}, этап 5 — станций {stations}");
    // Этап 6: `OnStart` — до предпрогона.
    stage(6);
    world.scripts_on_start();
    info!(
        "новая игра: OnStart — скриптов {}",
        world.ai.scripts.scripts.len()
    );
    let t = std::time::Instant::now();
    let mut brain = AiBrain::new();
    for _ in 0..p.prerun {
        world.prerun_day(&mut brain);
    }
    info!(
        "новая игра: зерно {}, предпрогон {} суток за {:.1} с — {}",
        p.seed,
        p.prerun,
        t.elapsed().as_secs_f64(),
        world_line(&world)
    );
    // Этап 8.
    stage(8);
    world.player_start(&StartChoice {
        character: party.character,
        background: p.background,
        skills: p.skills,
        items: p.items,
        iron: p.iron,
        seed: p.seed,
    });
    Ok(world)
}

/// Скрипты мира: исходники `.scr` установки → `attach_scripts`, `scripts_on`; тексты разговоров и планетные квесты;
/// без установки — без скриптов.
pub fn attach_scripts(world: &mut World, game: Option<&Path>, lang: &str) {
    attach_code(world, game, lang, false);
}

/// Импорт .sav. Свою партию с уже привязанными переменными загружаем обычным путём.
pub fn attach_imported_scripts(world: &mut World, game: &Path, lang: &str) {
    attach_code(world, Some(game), lang, true);
}

fn attach_code(world: &mut World, game: Option<&Path>, lang: &str, imported: bool) {
    world.bad_scripts.clear();
    let Some(dir) = game else {
        info!("скрипты: нет папки игры (--game / MV_GAME_DIR) — без скриптов");
        return;
    };
    let inst = match mv_data::Install::open(dir, lang) {
        Ok(i) => i,
        Err(e) => {
            warn!("скрипты: {} — без скриптов ({e})", dir.display());
            return;
        }
    };
    // Запасной язык установки.
    if let Some(n) = &inst.lang_note {
        warn!("{n}");
    }
    // Новые формы модов обращаются к собственным разделам Lang.dat через CT.
    // Их имён нет в списке штатных экранов.
    let prefixes: &[&str] = if inst.mods.is_empty()
        && !inst
            .lang
            .as_deref()
            .is_some_and(|l| inst.cfg_layers(&format!("{l}/Lang.dat")).len() > 1)
    {
        &TEXT_BLOCKS
    } else {
        &[""]
    };
    match mv_data::scr::lang_texts(&inst, prefixes) {
        Ok(t) => {
            info!("тексты разговоров: {}", t.len());
            // Планетные квесты — по `PlanetQuest.PlanetQuest` из пакетов установки.
            match mv_data::Vfs::open_install(&inst) {
                Ok(vfs) => {
                    let list = mv_tq::load::planet_quests(&vfs, &t);
                    info!("текстовые квесты: {}", list.len());
                    world.attach_tq(list);
                    // Квесты скриптов: ключи-имена того же блока.
                    let named = mv_tq::load::script_quests(&vfs, &t);
                    info!("квесты скриптов: {}", named.len());
                    world.attach_tq_named(named);
                }
                Err(e) => warn!("текстовые квесты: нет ({e})"),
            }
            world.attach_texts(t);
            // Общая страница склада партии строится с текстами (без них загрузчик её не трогал).
            world.drop_coop_storage_pages();
            // Коды действий из данных и сведения кораблей, чей вид из `Lang.dat` пропал.
            match mv_data::scr::act_blocks(&inst) {
                Ok(b) => {
                    info!("коды действий из данных: {}", b.len());
                    world.attach_act_blocks(b);
                }
                Err(e) => warn!("коды действий из данных: нет ({e})"),
            }
            world.drop_unknown_infos();
        }
        Err(e) => warn!("тексты разговоров: нет ({e})"),
    }
    match mv_data::scr::script_sources(&inst) {
        Ok(src) => {
            for b in &src.bad {
                warn!("скрипт {} не прочитан: {} ({})", b.key, b.path, b.why);
                if b.listed {
                    let any = src.files.keys().any(|k| k.eq_ignore_ascii_case(&b.key));
                    let spare = any.then(|| src.from_game(&b.key));
                    world.bad_scripts.push(bad_script_line(b, spare));
                }
            }
            let mv_data::scr::ScriptSources {
                files: f,
                extra,
                replaced,
                ..
            } = src;
            info!(
                "скрипты: {} файлов из {}, исполнение включено",
                f.len(),
                dir.display()
            );
            world.attach_scripts_with_mods(f, &extra);
            if imported && !replaced.is_empty() {
                world.rebind_imported_scripts(&replaced);
            }
            if !inst.mods.is_empty() && !world.ai.scripts.templates.is_empty() {
                // И заменённые модом шаблоны (`MS_Terron` у ShuDomiks): их новые общие переменные.
                let mut files = extra.clone();
                files.extend(replaced.iter().cloned());
                world.add_script_templates(&files);
            }
            world.ai.scripts_on = true;
        }
        Err(e) => {
            warn!("скрипты: {} — без скриптов ({e})", dir.display());
            world.bad_scripts.push(no_scripts_line(&e));
        }
    }
}

/// Новую игру без сюжета или правил мода потом не исправить: с негодным скриптом она не начинается.
/// Загруженная партия идёт с предупреждением.
fn refuse_bad_scripts(world: &World) -> anyhow::Result<()> {
    if world.bad_scripts.is_empty() {
        return Ok(());
    }
    anyhow::bail!("Новая игра не начата. {}", world.bad_scripts.join(" "))
}

/// Строка игрокам о том, что скриптов в партии нет вовсе. Полный путь к файлу на сервере и текст ошибки им ни к чему:
/// они в журнале.
fn no_scripts_line(e: &mv_data::Error) -> String {
    let why = match e {
        mv_data::Error::ScriptTwice { name, path } => format!(
            "скрипт «{name}» записан дважды в файле {path}. {}",
            what_to_do(path)
        ),
        _ => "файлы игры или модов не читаются. Проверьте файлы игры или выключите моды, \
              поставленные последними."
            .into(),
    };
    format!("Скрипты не подключены, партия идёт без сюжета и заданий: {why}")
}

/// Совет к негодному файлу `path` (от папки игры).
fn what_to_do(path: &str) -> &'static str {
    if path.to_ascii_lowercase().starts_with("mods/") {
        "Переустановите или выключите мод."
    } else {
        "Проверьте файлы игры."
    }
}

/// Строка игрокам о негодном файле скрипта; `spare` — вместо него работает скрипт игры (`true`) или другого файла
/// модов, `None` — ничего.
fn bad_script_line(b: &mv_data::scr::BadScript, spare: Option<bool>) -> String {
    let path = b.path.replace('\\', "/");
    format!(
        "Скрипт «{}» не прочитан: файл {path} испорчен или его нет. {} {}",
        b.key.trim_start_matches("Script."),
        match spare {
            Some(true) => "Вместо него работает скрипт игры.",
            Some(false) => "Вместо него работает скрипт из другого файла.",
            None => "Его заданий и событий в партии не будет.",
        },
        what_to_do(&path)
    )
}

/// Строка о мире для журнала.
pub fn world_line(w: &World) -> String {
    format!(
        "день {}, звёзд {}, планет {}, кораблей {}",
        w.day,
        w.stars.len(),
        w.planets.len(),
        w.ships.len()
    )
}

/// Правило гибели по настройке: номер варианта 1…5 и капсула; 6 — «спасательная капсула», без штрафа.
pub fn death_rule((penalty, capsule): (u8, bool)) -> mv_world::death_rule::DeathRule {
    mv_world::death_rule::DeathRule {
        penalty: mv_world::death_rule::Penalty::from_number(penalty),
        capsule_days: 0,
        capsule: capsule || penalty == 6,
    }
}

/// Сетевая партия из главного меню: свой сервер слушает сеть
/// (`0.0.0.0`) на порту `port`, ход ждёт отстающих не дольше `timer_ms` после первого готового.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostNet {
    pub private_treasury: bool,
    /// Склад партии — настройка «Мультиплеер» хоста, при создании и загрузке.
    pub private_storage: bool,
    /// Звёздные карты партии — настройка «Мультиплеер» хоста, при создании и загрузке.
    pub private_maps: bool,
    /// Прогресс исследования планет и зонды с находками — настройки «Мультиплеер» хоста, при создании и
    /// загрузке.
    pub private_survey: bool,
    pub private_probes: bool,
    /// Штраф за гибель 1…5 и капсула — настройка «Мультиплеер» хоста, при создании и загрузке.
    pub death: (u8, bool),
    pub capsule_days: u16,
    pub port: u16,
    pub timer_ms: Option<u64>,
    /// Чат партии — настройка «Мультиплеер» хоста.
    pub chat: bool,
    /// Режим ходов — настройка «Мультиплеер» хоста: непрерывно с этой скоростью (партия на паузе);
    /// `None` — «по готовности». Меняется и посреди партии (`Host::flow`).
    pub continuous: Option<mv_proto::DaySpeed>,
    /// Бои партии — настройка «Мультиплеер» хоста; меняется и посреди партии (`Host::battle`).
    pub battle_pvp: mv_proto::ActivityRules,
    /// Игроков в сети не больше — настройка «Мультиплеер» хоста, при создании и загрузке.
    pub max_players: u32,
    /// Пароль партии; пусто — вход свободный.
    pub password: String,
}

/// Сервер партии в своём потоке. Порт занят сразу (клиент может подключаться, пока мир грузится: подключение ждёт в
/// очереди сокета); при удалении `Host` сервер останавливается, подключения закрываются.
pub struct Host {
    pub port: u16,
    /// В этой же папке уже сохраняет свою партию другой местный сервер.
    pub shared_saves: bool,
    pub status: mpsc::Receiver<Result<(String, Option<i32>), String>>,
    /// Таймер хода партии, мс (0 — нет): хост меняет его в настройках посреди партии (`ServeOpts::timer`).
    pub timer: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Чат партии: хост включает и выключает его в настройках посреди партии (`ServeOpts::chat`).
    pub chat: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Режим ходов партии: хост меняет его в настройках посреди партии
    /// (`ServeOpts::flow_knob`).
    pub flow: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Бои партии: хост меняет их в настройках посреди партии
    /// (`ServeOpts::battle`).
    pub battle: std::sync::Arc<std::sync::atomic::AtomicU32>,
    /// Этап генерации новой игры 1…6, 8: вступление
    /// клиента-хоста зажигает этапы по нему.
    pub stage: std::sync::Arc<std::sync::atomic::AtomicU8>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    /// Поток сервера: остановка ждёт его конца, чтобы порт освободился до запуска следующей партии.
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Все экземпляры держат общую блокировку до остановки своего потока.
/// Предупреждение сообщает о совпадении имён автосейвов, играть можно.
fn watch_saves(dir: &Path) -> std::io::Result<(std::fs::File, bool)> {
    std::fs::create_dir_all(dir)?;
    let f = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(".mv-host.lock"))?;
    let shared = match f.try_lock() {
        Ok(()) => {
            f.unlock()?;
            false
        }
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(std::fs::TryLockError::Error(e)) => return Err(e),
    };
    f.lock_shared()?;
    Ok((f, shared))
}

impl Host {
    pub fn start_sav(
        sav: PathBuf,
        game: PathBuf,
        lang: String,
        save_dir: Option<PathBuf>,
        turn_save: u32,
        net: Option<HostNet>,
    ) -> anyhow::Result<Self> {
        let what = sav.display().to_string();
        Self::start_with(
            what,
            (game.clone(), lang.clone()),
            save_dir,
            turn_save,
            net,
            move |_| {
                let (w, screen) = hosted_sav(&sav, &game, &lang)?;
                Ok((w, Default::default(), Some(screen)))
            },
        )
    }

    /// Партия из своего сохранения `path` (`savegame`) с данными установки `game`.
    pub fn start_saved(
        path: PathBuf,
        game: PathBuf,
        lang: String,
        save_dir: Option<PathBuf>,
        turn_save: u32,
        net: Option<HostNet>,
    ) -> anyhow::Result<Self> {
        let what = path.display().to_string();
        Self::start_with(
            what,
            (game.clone(), lang.clone()),
            save_dir,
            turn_save,
            net,
            move |_| {
                let (w, history) = crate::savegame::load_all(&path, &game, &lang)?;
                Ok((w, history, None))
            },
        )
    }

    /// Новая игра по выбору экрана новой игры `p` с данными установки `game` (генератор, скрипты, предпрогон).
    pub fn start_new(
        p: NewParams,
        game: PathBuf,
        lang: String,
        save_dir: Option<PathBuf>,
        turn_save: u32,
        net: Option<HostNet>,
    ) -> anyhow::Result<Self> {
        Self::start_with(
            format!("новая игра, зерно {}", p.seed),
            (game.clone(), lang.clone()),
            save_dir,
            turn_save,
            net,
            move |stage| {
                let w = world_new_staged(&p, &game, &lang, &|k| {
                    stage.store(k, std::sync::atomic::Ordering::Relaxed);
                })?;
                Ok((w, Default::default(), None))
            },
        )
    }

    /// Сервер в своём потоке: мир строит `make` в том же потоке, итог загрузки уходит в `status`.
    fn start_with(
        what: String,
        install: (PathBuf, String),
        save_dir: Option<PathBuf>,
        turn_save: u32,
        net: Option<HostNet>,
        make: impl FnOnce(
            &std::sync::atomic::AtomicU8,
        ) -> anyhow::Result<(World, crate::savegame::FilmHistory, Option<i32>)>
        + Send
        + 'static,
    ) -> anyhow::Result<Self> {
        let std_l = match &net {
            Some(n) if n.port != 0 => std::net::TcpListener::bind(("0.0.0.0", n.port))
                .with_context(|| format!("сетевая игра: порт {} занят", n.port))?,
            // Если порт занят, сохраняем настройки хоста у локальной партии.
            _ => std::net::TcpListener::bind(("127.0.0.1", 0)).context("свой сервер: порт")?,
        };
        std_l.set_nonblocking(true)?;
        let port = std_l.local_addr()?.port();
        let (st_tx, st_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
        let timer = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(
            net.as_ref().and_then(|n| n.timer_ms).unwrap_or(0),
        ));
        let knob = net.as_ref().map(|_| timer.clone());
        let chat = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
            net.as_ref().is_none_or(|n| n.chat),
        ));
        let chat_knob = net.as_ref().map(|_| chat.clone());
        let continuous = net.as_ref().and_then(|n| n.continuous);
        let flow = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(
            crate::flow::knob_encode(continuous),
        ));
        let flow_knob = net.as_ref().map(|_| flow.clone());
        let battle = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(
            net.as_ref().map_or(0, |n| n.battle_pvp.bits()),
        ));
        let battle_knob = net.as_ref().map(|_| battle.clone());
        let max_players = net.as_ref().map_or(0, |n| n.max_players);
        let password = net.as_ref().map(|n| n.password.clone()).unwrap_or_default();
        let stage = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
        let stage_w = stage.clone();
        let saves = save_dir.as_deref().and_then(|dir| {
            watch_saves(dir)
                .inspect_err(|e| warn!("не удалось проверить общую папку сохранений: {e}"))
                .ok()
        });
        let shared_saves = saves.as_ref().is_some_and(|(_, shared)| *shared);
        let thread = std::thread::Builder::new()
            .name("mv-host".into())
            .stack_size(PARTY_STACK)
            .spawn(move || {
                let _saves = saves;
                let (mut world, history, screen) = match make(&stage_w) {
                    Ok(w) => w,
                    Err(e) => {
                        let _ = st_tx.send(Err(format!("{e:#}")));
                        return;
                    }
                };
                if let Some(n) = &net {
                    world.set_private_treasury(n.private_treasury);
                    world.set_private_storage(n.private_storage);
                    world.set_private_maps(n.private_maps);
                    world.set_private_survey(n.private_survey);
                    world.set_private_probes(n.private_probes);
                    world.set_death_rule(death_rule(n.death));
                    world.death_rule.capsule_days = n.capsule_days;
                }
                let line = world_line(&world);
                info!("свой сервер: {what} — {line}, порт {port}");
                let _ = st_tx.send(Ok((line, screen)));
                drop(st_tx);
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(r) => r,
                    Err(e) => {
                        warn!("свой сервер: {e}");
                        return;
                    }
                };
                rt.block_on(async move {
                    let listener = match tokio::net::TcpListener::from_std(std_l) {
                        Ok(l) => l,
                        Err(e) => {
                            warn!("свой сервер: {e}");
                            return;
                        }
                    };
                    let settings = Settings {
                        turn_timer_ms: net.as_ref().and_then(|n| n.timer_ms),
                        film_ms: 2500,
                    };
                    tokio::select! {
                        r = serve_opts(listener, world, settings, ServeOpts {
                            game: Some(install.0),
                            lang:install.1,
                            save_dir,
                            turn_save,
                            // Отладочный множитель урона партии у своего сервера клиента — переменной
                            // окружения `MV_DEV_DAMAGE`.
                            dev_damage: std::env::var("MV_DEV_DAMAGE")
                                .ok()
                                .and_then(|v| v.trim().parse().ok())
                                .unwrap_or(0),
                            timer: knob,
                            chat: chat_knob,
                            history,
                            continuous,
                            flow_knob,
                            battle: battle_knob,
                            max_players,
                            password,
                            ..ServeOpts::default()
                        }) => {
                            if let Err(e) = r {
                                warn!("свой сервер: {e:#}");
                            }
                        }
                        _ = stop_rx => info!("свой сервер остановлен"),
                    }
                });
            })
            .context("свой сервер: поток")?;
        Ok(Self {
            port,
            shared_saves,
            status: st_rx,
            timer,
            chat,
            flow,
            battle,
            stage,
            stop: Some(stop_tx),
            thread: Some(thread),
        })
    }
}

/// Свои серверы, которые остановлены, но ещё держат порт: мир строился дольше, чем ждёт [`Host`] (`Drop`).
static CLOSING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Закрывается ли ещё прежний свой сервер: порт занят им, а не чужой программой.
pub fn closing() -> bool {
    CLOSING.load(std::sync::atomic::Ordering::Relaxed) > 0
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
        // Порт освобождается, когда поток сервера кончился (слушатель и соединения — его). Мир ещё строится — ждать
        // не дольше 5 с: следующий запуск сам подождёт порт (`bind_wait` клиента).
        if let Some(t) = self.thread.take() {
            let t0 = std::time::Instant::now();
            while !t.is_finished() && t0.elapsed() < std::time::Duration::from_secs(5) {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if t.is_finished() {
                let _ = t.join();
            } else {
                use std::sync::atomic::Ordering::Relaxed;
                CLOSING.fetch_add(1, Relaxed);
                std::thread::spawn(move || {
                    let _ = t.join();
                    CLOSING.fetch_sub(1, Relaxed);
                });
            }
        }
    }
}
