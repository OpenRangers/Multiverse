//! Мир из JSON-слепка.
//!
//! Схема 7 добавила поля экономики: у старых схем рынок, население и технология планет — нули, рынка станций и
//! складов нет.
//!
//! Схема 2 — надмножество схемы 1, схема 3 — схемы 2, схема 4 — схемы 3 (поля решений ИИ): загрузка прежней схемы
//! даёт те же звёзды, планеты и корабли;
//! новые поля (астероиды с движением, предметы, корпуса и хамелеоны, камера, фоновые образы; приказы с состоянием,
//! зёрна, снаряжение, дыры, таблица микромодулей) берут значения по умолчанию. Корабль без снаряжения в слепке летит
//! со скоростью слепка.

use crate::aidata::{
    AiItem, AiPlanet, AiShip, AiStar, AiWorld, Constellation, Group, RoutePoint, ScriptShip,
};
use crate::asteroid::{Asteroid, SCALE};
use crate::look::{HullLook, ShipLook, SpaceItem};
use crate::model::*;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("слепок мира: {0}")]
    Json(#[from] serde_json::Error),
    #[error("слепок мира: схема «{0}», ждали mv-p0-world-1 … -7")]
    Schema(String),
    #[error("слепок мира: {0}")]
    Bad(String),
}

#[derive(Deserialize)]
struct JWorld {
    schema: String,
    day: u32,
    stars: Vec<JStar>,
    players: Vec<u32>,
    /// Схема 2: корабль локального игрока сейва и его камера.
    #[serde(default)]
    local_ship: u32,
    #[serde(default)]
    msg_counters: Option<(u32, u32)>,
    /// Ожидающая цель «следовать» игрока сейва.
    #[serde(default)]
    player_follow: u32,
    /// Сообщения игрока сейва — кораблю игрока сейва.
    #[serde(default)]
    messages: Vec<crate::aidata::Message>,
    #[serde(default)]
    camera: Option<JCamera>,
    #[serde(default)]
    space_images: Vec<JSpaceImage>,
    #[serde(default)]
    gates: Vec<JGate>,
    /// Схема 3.
    #[serde(default)]
    black_holes: Vec<JHole>,
    #[serde(default)]
    rules: Option<JRules>,
    #[serde(default)]
    micromodules: Vec<MicroTpl>,
    /// Схема 4.
    #[serde(default)]
    galaxy: Option<JGalaxy>,
    /// Схема 6: день звезды игрока подготовлен.
    #[serde(default)]
    day_prepared: bool,
    #[serde(default)]
    tips: u32,
    /// Порядок ячеек полосы трюма.
    #[serde(default)]
    hold: Vec<crate::hold_order::HoldCell>,
    #[serde(default)]
    iron_will: bool,
}

#[derive(Deserialize)]
struct JConstellation {
    id: u32,
    #[serde(default)]
    visible: bool,
    #[serde(default)]
    stars: Vec<u32>,
    #[serde(default)]
    neighbors: Vec<u32>,
    #[serde(default)]
    edges: Vec<[f32; 4]>,
    #[serde(default)]
    hidden_edges: Vec<[f32; 4]>,
    #[serde(default)]
    links: Vec<[f32; 4]>,
    #[serde(default)]
    polygons: Vec<Vec<[f32; 2]>>,
    #[serde(default)]
    hidden_polygons: Vec<Vec<[f32; 2]>>,
    #[serde(default)]
    center: Option<[f32; 2]>,
}

#[derive(Deserialize)]
struct JRoute {
    #[serde(default)]
    kind: u8,
    #[serde(default)]
    obj: u32,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default)]
    wait_mode: u8,
    #[serde(default)]
    wait_day: i32,
}

#[derive(Deserialize)]
struct JGroup {
    #[serde(default)]
    day: u32,
    #[serde(default)]
    seed: u32,
    #[serde(default)]
    rng: u32,
    #[serde(default)]
    ships: Vec<u32>,
    #[serde(default)]
    route: Vec<JRoute>,
}

/// Переопределения окон из сейва: форма, путь, значение; положение — сдвиг.
#[derive(Deserialize, Default)]
#[serde(default)]
struct JUi {
    original: Option<crate::uiform::OriginalUi>,
    state: Vec<(String, String, i32)>,
    text: Vec<(String, String, String)>,
    image: Vec<(String, String, String)>,
    pos: Vec<(String, String, [i32; 3])>,
    size: Vec<(String, String, [i32; 2])>,
}

#[derive(Deserialize, Default)]
struct JGalaxy {
    #[serde(default)]
    ui: JUi,
    /// Старый список заданий (поле 43 корня) — у корабля игрока сейва.
    #[serde(default)]
    old_quests: Vec<crate::gov::OldQuest>,
    /// Состояние скриптов.
    #[serde(default)]
    scripts_state: mv_script::state::ScriptsState,
    #[serde(default)]
    seed: i32,
    #[serde(default)]
    rng: u32,
    #[serde(default)]
    bosses: [u32; 3],
    #[serde(default)]
    keller_star: u32,
    #[serde(default)]
    piece_star: u32,
    #[serde(default)]
    difficulty: [u8; 8],
    #[serde(default)]
    war: [i32; 3],
    #[serde(default)]
    protection: crate::aidata::Protection,
    /// Число загрузок партии.
    #[serde(default)]
    loads: i32,
    #[serde(default)]
    game_rules: Vec<u8>,
    #[serde(default)]
    constellations: Vec<JConstellation>,
    #[serde(default)]
    groups: Vec<JGroup>,
    /// Схема 5.
    #[serde(default)]
    keller_state: i32,
    #[serde(default)]
    ranger_quotas: [i32; 5],
    #[serde(default)]
    research: [(f64, u32); 3],
    #[serde(default)]
    boss_turns: Vec<i64>,
    /// Звёзды под защитой скриптов.
    #[serde(default)]
    script_protected: Vec<u32>,
    #[serde(default)]
    next_special_day: i32,
    /// Выдающиеся рейнджеры: торговец, пират, воин.
    #[serde(default)]
    outstanding: [u32; 3],
    #[serde(default)]
    events: Vec<JEvent>,
    /// Отложенные предметы галактики.
    #[serde(default)]
    vault: Vec<JVault>,
    /// Схема 7 (необязательно): виды новостей.
    #[serde(default)]
    news: Vec<u8>,
    /// Схема 6.
    #[serde(default)]
    ranger_ids: Vec<u32>,
    #[serde(default)]
    avg_strength: f64,
    #[serde(default)]
    max_strength: f64,
    #[serde(default)]
    avg_capital: i32,
    #[serde(default)]
    max_capital: i32,
    /// Схема 7 (необязательно): дни записей новостей, пиратов из рас, пиратов клана, транспортов.
    #[serde(default)]
    news_days: Vec<u32>,
    /// Номера и тексты новостей, счётчик номеров.
    #[serde(default)]
    news_ids: Vec<u32>,
    #[serde(default)]
    news_texts: Vec<String>,
    #[serde(default)]
    next_news_id: u32,
    #[serde(default)]
    pirate_counts: [u32; 3],
    /// Схема 7 (необязательно): корабли скриптов, вид эффекта прыжка игрока,
    /// счётчики номеров кораблей и предметов (поля 61, 62), порядок общего списка планет (поле 20).
    #[serde(default)]
    script_ships: Vec<ScriptShip>,
    #[serde(default)]
    jump_effect: u8,
    /// Режимы-читы партии.
    #[serde(default)]
    cheat_modes: [u8; 6],
    #[serde(default)]
    next_ship_id: u32,
    #[serde(default)]
    next_item_id: u32,
    #[serde(default)]
    planet_order: Vec<u32>,
    #[serde(default)]
    custom_weapons: Vec<crate::custom_weapons::CustomWeapon>,
}

#[derive(Deserialize)]
struct JEvent {
    #[serde(default)]
    texts: Vec<String>,
    kind: String,
    #[serde(default)]
    day: i32,
    #[serde(default)]
    data: Vec<i32>,
}

#[derive(Deserialize, Default)]
struct JShipAi {
    #[serde(default)]
    rng: u32,
    /// Победы в текущей системе.
    #[serde(default)]
    system_wins: [u16; 4],
    /// Счётчики побед.
    #[serde(default)]
    wins: [i32; 7],
    #[serde(default)]
    home: u32,
    #[serde(default)]
    last_planet: u32,
    #[serde(default)]
    tribute_day: i32,
    #[serde(default)]
    last_station: u32,
    #[serde(default)]
    base_nodes: i32,
    #[serde(default)]
    programs: [i32; 12],
    /// Награды и число видимых, церемония (планета, вклад).
    #[serde(default)]
    rewards: Vec<u8>,
    #[serde(default)]
    rewards_visible: i32,
    #[serde(default)]
    ceremony: (u32, i32),
    #[serde(default)]
    bank: Option<crate::aidata::Bank>,
    #[serde(default)]
    policies: Option<[i32; 4]>,
    #[serde(default)]
    route_star: u32,
    /// Дни услуг станций, источники эффектов здоровья, иммунитет, счётчики болезней и стимуляторов (у игрока).
    #[serde(default)]
    service_days: Option<[i32; 12]>,
    #[serde(default)]
    health_sources: Option<Vec<String>>,
    #[serde(default)]
    immunity: Option<u8>,
    #[serde(default)]
    health_counts: Option<[u16; 2]>,
    /// Смен гражданства игрока.
    #[serde(default)]
    nation_changes: u32,
    /// Флаг «в тюрьме» и счётчик отсидок игрока.
    #[serde(default)]
    player_prison: Option<(bool, u16)>,
    #[serde(default)]
    scan_closed: bool,
    #[serde(default)]
    talk_closed: bool,
    /// Достижения игрока: полученные ключи и «статистика достижений».
    #[serde(default)]
    achievements: Option<crate::achievements::Achievements>,
    #[serde(default)]
    enemy: u32,
    #[serde(default)]
    truce: u32,
    #[serde(default)]
    partner: u32,
    #[serde(default)]
    partner_days: u32,
    #[serde(default)]
    script_absolute: u8,
    #[serde(default)]
    kidnapped: bool,
    #[serde(default)]
    days_docked: i32,
    #[serde(default)]
    no_player_days: u16,
    #[serde(default)]
    group_step: u16,
    #[serde(default)]
    last_day: i32,
    #[serde(default)]
    money: u32,
    #[serde(default)]
    wealth: i32,
    #[serde(default)]
    smooth: [f64; 4],
    #[serde(default)]
    enemy_speed: i32,
    #[serde(default)]
    cargo: Vec<crate::model::CargoSlot>,
    #[serde(default)]
    prison: u32,
    #[serde(default)]
    unrated: bool,
    #[serde(default)]
    pressure: f64,
    #[serde(default)]
    career: [u8; 3],
    #[serde(default)]
    advance: [u8; 3],
    #[serde(default)]
    activity: [u8; 3],
    #[serde(default)]
    trade: [i32; 3],
    #[serde(default)]
    preference: u8,
    #[serde(default)]
    aggression: u8,
    #[serde(default)]
    pickups: Vec<u32>,
    #[serde(default)]
    dropped: Vec<u32>,
    #[serde(default)]
    nodes: u16,
    #[serde(default)]
    dom_program: (i32, u8),
    #[serde(default)]
    station: Option<JStationAi>,
    /// Особые победы игрока: в гипере и дырой (у не-игрока — `null`).
    #[serde(default)]
    special_wins: Option<[i32; 2]>,
    /// Победы игрока над доминаторами по видам и пираты-партнёры (у не-игрока — `null`).
    #[serde(default)]
    dom_wins: Option<[i32; 8]>,
    /// Программы-награды военной базы: запас, день выдачи, масса (у не-игрока — `null`).
    #[serde(default)]
    prog_rewards: Option<([i32; 12], i32, i32)>,
    /// Хамелеон по сериям 0…2: заряды и раскрыта ли серия.
    #[serde(default)]
    chameleon_charges: [i32; 3],
    #[serde(default)]
    chameleon_revealed: [bool; 3],
    /// Логика хамелеона игрока по сериям.
    #[serde(default)]
    chameleon_logic: Option<[u8; 3]>,
    /// Опыт игрока по источникам (у не-игрока — `null`).
    #[serde(default)]
    exp_src: Option<[i32; 4]>,
    /// Комплектации игрока и выбранная (у не-игрока — `null`).
    #[serde(default)]
    configs: Option<Vec<(Vec<u32>, Vec<u32>)>>,
    #[serde(default)]
    config_sel: Option<u8>,
    #[serde(default)]
    pirate_partners: Option<Vec<u32>>,
    /// Прыжки игроку запрещены скриптом.
    #[serde(default)]
    no_jump: bool,
    /// Игрок — «настоящий» пират клана.
    #[serde(default)]
    true_clan: bool,
    /// Планетарные бои игрока (у не-игрока — `null`).
    #[serde(default)]
    robots: Option<JRobots>,
    /// Зонды игрока на орбитах (у не-игрока — `null`).
    #[serde(default)]
    satellites: Option<Vec<JGear>>,
    #[serde(default)]
    journal: Option<Vec<(i32, String)>>,
    #[serde(default)]
    own_news: Option<Vec<crate::journal::OwnNews>>,
}

#[derive(Deserialize)]
struct JStationAi {
    #[serde(default)]
    age: i32,
    /// Постоянный магазин станции, схема 7.
    #[serde(default)]
    shop: Vec<JGear>,
    #[serde(default)]
    fly_to: (u32, i32),
    /// Схема 7.
    #[serde(default)]
    market: Vec<JMarket>,
    /// Предложение зонда.
    #[serde(default)]
    probe: Option<JGear>,
    /// Флаг «спецуслуга».
    #[serde(default)]
    special: bool,
    /// Флаг «спонсирована».
    #[serde(default)]
    sponsored: bool,
    #[serde(default)]
    no_landing: bool,
    /// Режим обновления магазина.
    #[serde(default)]
    shop_mode: u8,
}

/// Запись рынка (схема 7).
#[derive(Deserialize)]
struct JMarket {
    #[serde(default)]
    count: i32,
    #[serde(default)]
    price_state: f64,
    #[serde(default)]
    buy: i32,
    #[serde(default)]
    sale: i32,
    #[serde(default)]
    scarcity_days: u8,
    #[serde(default)]
    surplus_days: u8,
}

/// Рынок из слепка: 8 записей (недостающие — нули, лишние отбрасываются).
fn market_from_json(m: &[JMarket]) -> [MarketSlot; 8] {
    let mut out = [MarketSlot::default(); 8];
    for (slot, j) in out.iter_mut().zip(m) {
        *slot = MarketSlot {
            count: j.count,
            price_state: j.price_state as f32,
            buy: j.buy,
            sale: j.sale,
            scarcity_days: j.scarcity_days,
            surplus_days: j.surplus_days,
        };
    }
    out
}

/// Предмет склада игрока (схема 7, `storage_items`).
#[derive(Deserialize)]
struct JStoredItem {
    #[serde(default)]
    order: u64,
    #[serde(default)]
    place_kind: u8,
    #[serde(default)]
    place: u32,
    #[serde(default)]
    cell: i32,
    item: JGear,
}

/// Товар склада игрока (схема 7).
#[derive(Deserialize)]
struct JStored {
    #[serde(default)]
    id: u32,
    #[serde(default)]
    order: u64,
    #[serde(default)]
    place_kind: u8,
    #[serde(default)]
    place: u32,
    #[serde(default)]
    cell: i32,
    kind: u8,
    #[serde(default)]
    count: i32,
    #[serde(default)]
    price: u32,
}

#[derive(Deserialize)]
struct JHole {
    id: u32,
    star1: u32,
    x1: f64,
    y1: f64,
    star2: u32,
    x2: f64,
    y2: f64,
    #[serde(default)]
    day: i32,
    #[serde(default)]
    kind: i32,
    #[serde(default)]
    graph: String,
    #[serde(default)]
    map: String,
}

#[derive(Deserialize)]
struct JRules {
    hull_average_size: f64,
    forsage_coef: f64,
    /// Схема 7 (необязательно): возраст галактики в ценах и запасе.
    #[serde(default)]
    goods: Option<JGoods>,
    /// Схема 7 (необязательно): таблицы магазина из `Lang.dat`.
    #[serde(default)]
    hull_series: Vec<crate::shopdata::HullSeries>,
    #[serde(default)]
    planet_modules: Vec<crate::shopdata::PlanetModule>,
    #[serde(default)]
    modules: Vec<crate::shopdata::MicroModule>,
    #[serde(default)]
    item_levels: BTreeMap<String, Vec<f64>>,
    #[serde(default)]
    item_avg_size: BTreeMap<String, f64>,
    #[serde(default)]
    guns: crate::stock_guns::StockGuns,
    #[serde(default)]
    ship_names: BTreeMap<String, Vec<String>>,
    /// Таблицы заданий правительств (необязательно).
    #[serde(default)]
    quests: crate::gov::QuestRules,
    /// Цены уровней навыков `Skills.<имя>.Points` (необязательно).
    #[serde(default)]
    skill_points: Vec<Vec<i32>>,
    /// Правила приветствия правительства (необязательно).
    #[serde(default)]
    greetings: Vec<crate::greet::GreetingRule>,
    /// Карты планетарных боёв `RobotsMap` (необязательно): имя блока и поля.
    #[serde(default)]
    robots: Vec<JRobotMap>,
    /// Портреты рас `Data.StyleFace<раса>` (необязательно): номер лица и буквы ролей.
    #[serde(default)]
    faces: Vec<Vec<(i32, String)>>,
}

#[derive(Deserialize)]
struct JRobotMap {
    id: String,
    #[serde(default)]
    fields: BTreeMap<String, String>,
}

/// История планетарных боёв игрока из сейва.
#[derive(Deserialize)]
struct JRobots {
    #[serde(default)]
    recs: Vec<[i32; 10]>,
    #[serde(default)]
    wins: i32,
    #[serde(default)]
    last_day: i32,
    #[serde(default)]
    reject_all: bool,
}

#[derive(Deserialize)]
struct JGoods {
    inflation: (f64, f64),
    stock: (f64, f64),
    turns: (f64, f64),
}

#[derive(Deserialize)]
struct JOrder {
    #[serde(rename = "type", default)]
    kind: u64,
    #[serde(default)]
    obj: u32,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default)]
    state: u32,
}

#[derive(Deserialize)]
struct JMod {
    index: i32,
    hash: u32,
}

#[derive(Deserialize)]
struct JExtra {
    index: i32,
    hash: u32,
    count: i32,
}

/// Облучение игрока в слепке: прогресс, день начала, день конца, применений.
#[derive(Deserialize)]
struct JRadiation {
    progress: f64,
    days: [i32; 3],
}

#[derive(Deserialize)]
struct JBonus {
    kind: u8,
    value: i32,
}

/// Предмет корабля в слепке схемы 3.
#[derive(Deserialize)]
struct JGear {
    /// Транклюкатор (вид 25): запись дрона — в `World::drone_records`.
    #[serde(default)]
    drone: Option<Box<JShip>>,
    kind: u8,
    #[serde(default)]
    size: i32,
    #[serde(default)]
    price: u32,
    #[serde(default)]
    owner: u8,
    #[serde(default)]
    tech: u8,
    #[serde(default)]
    installed: bool,
    #[serde(default)]
    cell: u8,
    #[serde(default)]
    broken: bool,
    #[serde(default)]
    condition: f64,
    #[serde(default)]
    mm: Option<JMod>,
    #[serde(default)]
    special: Option<JMod>,
    #[serde(default)]
    extra: Vec<JExtra>,
    #[serde(default)]
    speed: i32,
    #[serde(default)]
    jump: u8,
    #[serde(default)]
    out: u8,
    #[serde(default)]
    fuel: u32,
    #[serde(default)]
    cap: u8,
    #[serde(default)]
    range: u16,
    #[serde(default)]
    dmg_min: i32,
    #[serde(default)]
    dmg_max: i32,
    #[serde(default)]
    hook_range: u16,
    #[serde(default)]
    hp: i32,
    #[serde(default)]
    armor: i32,
    #[serde(default)]
    hook_power: u16,
    #[serde(default)]
    power: i32,
    #[serde(default)]
    hook_min: f64,
    #[serde(default)]
    hook_max: f64,
    #[serde(default)]
    radar: u16,
    #[serde(default)]
    droid: u8,
    #[serde(default)]
    defense: Option<f64>,
    #[serde(default)]
    hull_kind: u8,
    #[serde(default)]
    pirate_built: bool,
    /// Схема 7 (необязательно): номер, сканер, серия корпуса, флагман, боезапас.
    #[serde(default)]
    id: u32,
    #[serde(default)]
    destroy: i32,
    #[serde(default)]
    no_drop: bool,
    #[serde(default)]
    no_drop_n: u8,
    /// «Своё имя» предмета.
    #[serde(default)]
    custom_name: String,
    #[serde(default)]
    treasure: Option<Box<crate::treasure::Treasure>>,
    #[serde(default)]
    scanner: u8,
    #[serde(default)]
    series: Option<i32>,
    #[serde(default)]
    series_crc: u32,
    /// Серия доминаторов и своя фракция предмета.
    #[serde(default)]
    dom_series: u8,
    #[serde(default)]
    faction: String,
    #[serde(default)]
    flagship: u8,
    /// Корпус флагмана: щиты, перехватчики, энергия.
    #[serde(default)]
    capital: Option<JCapital>,
    #[serde(default)]
    ammo: Option<(u32, u32)>,
    /// Цель орудия: вид и id (нет в слепке — нет цели).
    #[serde(default)]
    target: (u8, u32),
    /// Имя блока бесполезного предмета (вид 70) и счётного (вид 75).
    #[serde(default)]
    name: String,
    /// Стопка: число и «россыпь».
    #[serde(default)]
    count: i32,
    #[serde(default)]
    flag: bool,
    /// Бесполезный предмет (вид 70): свой текст и три числа.
    #[serde(default)]
    text: String,
    #[serde(default)]
    data: [i32; 3],
    /// Свой артефакт мода (виды 8, 9): три строки; его числа — в `data`.
    #[serde(default)]
    art_text: [String; 3],
    /// Зонд (вид 73).
    #[serde(default)]
    satellite: Option<Satellite>,
}

/// Отложенный предмет галактики: имя и предмет.
#[derive(Deserialize)]
struct JVault {
    name: String,
    item: JGear,
}

impl JGear {
    fn into_item(self) -> GearItem {
        let m = |j: JMod| ModRef {
            index: j.index,
            hash: j.hash,
        };
        GearItem {
            kind: self.kind,
            size: self.size,
            price: self.price as i32,
            owner: self.owner,
            tech: self.tech,
            installed: self.installed,
            cell: self.cell,
            broken: self.broken,
            condition: self.condition,
            mm: self.mm.map(m),
            special: self.special.map(m),
            extra: self
                .extra
                .into_iter()
                .map(|e| {
                    (
                        ModRef {
                            index: e.index,
                            hash: e.hash,
                        },
                        e.count,
                    )
                })
                .collect(),
            speed: self.speed,
            jump: self.jump,
            out: self.out,
            fuel: self.fuel,
            cap: self.cap,
            range: self.range,
            dmg_min: self.dmg_min,
            dmg_max: self.dmg_max,
            hook_range: self.hook_range,
            hp: self.hp,
            armor: self.armor,
            hook_power: self.hook_power,
            hook_min: self.hook_min,
            hook_max: self.hook_max,
            radar: self.radar,
            droid: self.droid,
            defense: self.defense,
            hull_kind: self.hull_kind,
            pirate_built: self.pirate_built,
            id: self.id,
            destroy: self.destroy,
            no_drop: self.no_drop,
            no_drop_n: self.no_drop_n,
            custom_name: self.custom_name.clone(),
            scanner: self.scanner,
            series: self
                .series
                .filter(|n| *n != -1)
                .map(|n| (n, self.series_crc)),
            flagship: self.flagship,
            capital: self.capital.map(|c| crate::flagship::Capital {
                shields: c.shields,
                interceptors: c.interceptors,
                energy: c.energy,
                energy_max: c.energy_max,
                target: c.target,
                strategy: c.strategy,
                passes: c.passes,
            }),
            ammo: self.ammo,
            target: self.target,
            dom_series: self.dom_series,
            faction: self.faction,
            name: self.name,
            count: if self.kind == crate::countables::COUNTABLE {
                self.count
            } else {
                0
            },
            scatter: (crate::countables::is_stack(self.kind) || self.kind <= 7) && self.flag,
            power: self.power,
            satellite: self.satellite,
            // Страницы карты из записи предмета.
            treasure: self.treasure,
            text: self.text,
            data: self.data,
            art_text: self.art_text,
        }
    }
}

#[derive(Deserialize)]
struct JGate {
    x: f32,
    y: f32,
    angle: u8,
    side: u16,
    text: String,
}

#[derive(Deserialize)]
struct JCamera {
    x: i32,
    y: i32,
    #[serde(default)]
    follow: bool,
    #[serde(default)]
    panel: bool,
}

#[derive(Deserialize)]
struct JSpaceImage {
    template: i32,
    center: [f64; 3],
    point: [f64; 3],
    step: f64,
    frame: i32,
}

#[derive(Deserialize)]
struct JStar {
    id: u32,
    name: String,
    x: f64,
    y: f64,
    graph: String,
    bg: i32,
    planets: Vec<JPlanet>,
    ships: Vec<JShip>,
    #[serde(default)]
    asteroids: Vec<JAsteroid>,
    #[serde(default)]
    items: Vec<JItem>,
    /// Снаряды: ключи слепка совпадают с полями записи мира.
    #[serde(default)]
    missiles: Vec<crate::missile::Missile>,
    /// Схема 3.
    #[serde(default)]
    seed: i32,
    /// Состояние генератора звезды (с версии слепка, где он есть; иначе 0).
    #[serde(default)]
    rng: u32,
    #[serde(default)]
    safe_radius: Option<f64>,
    #[serde(default)]
    sys_radius: Option<f64>,
    #[serde(default)]
    damage_radius: f64,
    /// Схема 4.
    #[serde(default)]
    constellation: u32,
    #[serde(default)]
    battle: bool,
    #[serde(default)]
    control: [u8; 3],
    #[serde(default)]
    faction: bool,
    /// Имя своей фракции звезды.
    #[serde(default)]
    faction_name: String,
    #[serde(default)]
    custom_infos: Vec<crate::aidata::StarInfo>,
    #[serde(default)]
    map_label: String,
    #[serde(default)]
    dominion: u32,
    #[serde(default)]
    no_dominators: bool,
    #[serde(default)]
    flying: Vec<JItem>,
    /// Счётчики звезды (схема 4; в мир идут первые два — дни без игрока и дни без порождения).
    #[serde(default)]
    counters: Vec<i32>,
}

#[derive(Deserialize)]
struct JPlanet {
    #[serde(default)]
    home_rangers: u16,
    id: u32,
    name: String,
    orbit_r: f64,
    orbit_angle: f64,
    orbit_speed: f64,
    size: i32,
    #[serde(default)]
    config_size: Option<i32>,
    graph: String,
    race: i32,
    owner: i32,
    /// Вращение картинки: период шага, мс (`graphSpeedRotate`), шаг (`graphStepRotate`), вид колец (`graphRing`).
    #[serde(default)]
    spin_ms: i32,
    #[serde(default)]
    spin_step: i32,
    #[serde(default)]
    ring: i32,
    /// Схема 3: зерно, радиус графики, посадка запрещена.
    #[serde(default)]
    seed: i32,
    #[serde(default)]
    graph_radius: i32,
    #[serde(default)]
    no_landing: bool,
    /// Схема 4.
    #[serde(default)]
    flags: u8,
    #[serde(default)]
    main_pirate: bool,
    /// Номер текстового квеста планеты, −1 — нет.
    #[serde(default = "no_text_quest")]
    text_quest: i32,
    /// Клетки поверхности: воды, разведано воды, суши, разведано суши, гор, разведано гор.
    #[serde(default)]
    surface: [i32; 6],
    /// Число орбит зонда и находки.
    #[serde(default)]
    orbits: u8,
    /// Число спутников.
    #[serde(default)]
    sats: u8,
    #[serde(default)]
    moons: Vec<(String, Vec<u8>, f32)>,
    /// «Игрок садился».
    #[serde(default)]
    landed: bool,
    #[serde(default)]
    finds: Vec<JFind>,
    #[serde(default)]
    faction: bool,
    /// Имя своей фракции планеты.
    #[serde(default)]
    faction_name: String,
    /// Схема 6.
    #[serde(default)]
    rng: u32,
    #[serde(default)]
    relations: Vec<u8>,
    /// Схема 5: гарнизон — корабли, которых нет в списке кораблей звезды.
    #[serde(default)]
    garrison: Vec<JShip>,
    /// Схема 7: экономика.
    #[serde(default)]
    economy: u8,
    #[serde(default)]
    government: u8,
    #[serde(default)]
    population: u32,
    #[serde(default)]
    money: u32,
    #[serde(default)]
    market: Vec<JMarket>,
    #[serde(default)]
    inventions: Vec<u8>,
    #[serde(default)]
    invention_current: u8,
    #[serde(default)]
    invention_points: f64,
    #[serde(default)]
    research_ceiling: u8,
    #[serde(default)]
    research_step: u8,
    /// Схема 7 (необязательно): магазин планеты.
    #[serde(default)]
    shop: Vec<JGear>,
}

fn alpha_default() -> u8 {
    255
}

/// Хвост корпуса флагмана в слепке.
#[derive(Deserialize)]
struct JCapital {
    #[serde(default)]
    shields: bool,
    #[serde(default)]
    interceptors: bool,
    #[serde(default)]
    energy: i32,
    #[serde(default)]
    energy_max: i32,
    #[serde(default)]
    target: u32,
    #[serde(default)]
    strategy: u8,
    #[serde(default)]
    passes: u8,
}

#[derive(Deserialize)]
struct JHull {
    weight: i32,
    kind: u8,
    owner: u8,
    #[serde(default)]
    flagship: u8,
}

#[derive(Deserialize)]
struct JDominator {
    kind: u8,
    series: u8,
}

type JBridge = (JShip, u8, Option<(u32, u32)>, String);

#[derive(Deserialize)]
struct JShip {
    id: u32,
    #[serde(default)]
    bridge: Option<Box<JBridge>>,
    name: String,
    ship_type: i32,
    owner: i32,
    race: i32,
    /// Ключ своего названия типа.
    #[serde(default)]
    type_key: String,
    x: f64,
    y: f64,
    angle: f64,
    speed: f64,
    graph: String,
    planet: u32,
    is_player: bool,
    hyper: bool,
    /// Схема 2: метка в списке звезды (255 — игрок); в схеме 1 выводится из `ship_type`.
    #[serde(default)]
    label: Option<u8>,
    #[serde(default = "alpha_default")]
    alpha: u8,
    #[serde(default)]
    chameleon: bool,
    #[serde(default)]
    chameleon_series: u8,
    #[serde(default)]
    chameleon_kind: u8,
    #[serde(default)]
    script_chameleon: bool,
    #[serde(default)]
    dominator: Option<JDominator>,
    /// Часть транклюкатора: дрон в космосе и запись в предмете.
    #[serde(default)]
    trancluc: Option<JTranc>,
    #[serde(default)]
    pirate_kind: u8,
    #[serde(default)]
    hull: Option<JHull>,
    /// Пристыкован к кораблю или станции с этим ID (0 — нет); `x`, `y` у такого — мусор.
    #[serde(default)]
    docked: u32,
    /// Схема 3: приказ с состоянием, зёрна, снаряжение.
    #[serde(default)]
    order: Option<JOrder>,
    #[serde(default)]
    seed: u32,
    #[serde(default)]
    list_pos: Option<u32>,
    #[serde(default)]
    afterburner: bool,
    #[serde(default)]
    collision_radius: Option<f64>,
    #[serde(default)]
    from_star: u32,
    #[serde(default)]
    tech_knowledge: u8,
    /// Попаданий «царапиной».
    #[serde(default)]
    scratches: u16,
    /// Поле 62: перехватчики на корабле — заходов и источник.
    #[serde(default)]
    swarm: Option<(i32, u32)>,
    #[serde(default)]
    bonuses: Vec<JBonus>,
    #[serde(default)]
    effects: Vec<crate::effects::Effect>,
    /// Свои справки: ссылки раздаются при загрузке.
    #[serde(default)]
    infos: Vec<crate::scripts::infos::CustomInfo>,
    #[serde(default)]
    health: Vec<f64>,
    #[serde(default)]
    health_days: Vec<[i32; 3]>,
    #[serde(default)]
    birth_day: u32,
    #[serde(default)]
    radiation: Option<JRadiation>,
    #[serde(default)]
    cargo: u32,
    #[serde(default)]
    to_destroy: bool,
    #[serde(default)]
    boss: bool,
    #[serde(default)]
    equipment: Vec<JGear>,
    #[serde(default)]
    artifacts: Vec<JGear>,
    /// Отдельный список предметов при гибели, вне трюма.
    #[serde(default)]
    sure_drop: Vec<JGear>,
    /// Схема 4.
    #[serde(default)]
    ai: Option<JShipAi>,
    #[serde(default)]
    order_absolute: bool,
    #[serde(default)]
    sub_kind: u8,
    /// Схема 6.
    #[serde(default)]
    relations: Vec<u8>,
    #[serde(default)]
    standing: u8,
    #[serde(default)]
    face: i32,
    #[serde(default)]
    target_limit: u8,
    #[serde(default)]
    no_drop: bool,
    #[serde(default)]
    cargo_pact: bool,
    #[serde(default)]
    no_talk: bool,
    #[serde(default)]
    no_scan: bool,
    #[serde(default)]
    skills: [u8; 6],
    /// Опыт, свободный опыт, звание, пиратское звание.
    #[serde(default)]
    exp: u32,
    #[serde(default)]
    free_exp: u32,
    #[serde(default)]
    rank: u8,
    #[serde(default)]
    rank_points: u32,
    #[serde(default)]
    pirate_rank: u8,
    #[serde(default)]
    pirate_points: u32,
    /// Схема 7: товары склада игрока.
    #[serde(default)]
    storage: Option<Vec<JStored>>,
    /// Схема 7: предметы склада игрока (не товары).
    #[serde(default)]
    storage_items: Option<Vec<JStoredItem>>,
    /// Задания рейнджера.
    #[serde(default)]
    quests: Vec<crate::gov::Quest>,
}

#[derive(Deserialize)]
struct JAsteroid {
    id: u32,
    graph: String,
    /// Точка в системе; в схеме 1 это единственное положение (скорости нет — астероид стоит).
    x: f64,
    y: f64,
    #[serde(default)]
    px: Option<f64>,
    #[serde(default)]
    py: Option<f64>,
    #[serde(default)]
    vx: f64,
    #[serde(default)]
    vy: f64,
    #[serde(default)]
    mass: f64,
    #[serde(default)]
    minerals: i32,
}

/// Находка планеты в слепке: место, клетка и предмет; у товара — количество.
#[derive(Deserialize)]
struct JFind {
    col: u8,
    row: u8,
    terrain: u8,
    cell: i32,
    #[serde(default)]
    blocked: bool,
    item: JGear,
    #[serde(default)]
    count: Option<i32>,
}

impl JFind {
    fn into_find(self) -> PlanetFind {
        let count = self.count;
        let mut item = self.item.into_item();
        if item.kind <= 7 {
            item.size = count.unwrap_or(item.size);
        }
        PlanetFind {
            col: self.col,
            row: self.row,
            terrain: self.terrain,
            cell: self.cell,
            blocked: self.blocked,
            item,
        }
    }
}

#[derive(Deserialize)]
struct JItem {
    /// Снаряжение и артефакт в космосе: запись целиком — в `space_gear`.
    #[serde(default)]
    gear: Option<JGear>,
    id: u32,
    kind: u8,
    x: f64,
    y: f64,
    size: i32,
    #[serde(default)]
    owner: u8,
    #[serde(default)]
    count: i32,
    #[serde(default)]
    flag: bool,
    #[serde(default)]
    faction: String,
    #[serde(default)]
    config_name: String,
    #[serde(default)]
    dom_series: u8,
    #[serde(default)]
    price: u32,
    /// Точка выброса летящего предмета, ещё не вставшего в звезду.
    #[serde(default)]
    from: Option<(f64, f64)>,
}

/// Станция: метки 6–13 (`ship_type` — метка у всех, кроме игрока).
fn is_station_type(t: i32) -> bool {
    (6..=13).contains(&t)
}

fn ship_look(sh: &JShip) -> ShipLook {
    ShipLook {
        label: sh.label.unwrap_or(if sh.is_player {
            255
        } else {
            sh.ship_type.clamp(0, 254) as u8
        }),
        alpha: sh.alpha,
        chameleon: sh.chameleon,
        chameleon_series: sh.chameleon_series,
        chameleon_kind: sh.chameleon_kind,
        drawn_mask: None,
        script_chameleon: sh.script_chameleon,
        dominator: sh.dominator.as_ref().map(|d| (d.kind, d.series)),
        pirate_kind: sh.pirate_kind,
        hull: sh.hull.as_ref().map(|h| HullLook {
            weight: h.weight,
            kind: h.kind,
            owner: h.owner,
            flagship: h.flagship,
        }),
    }
}

/// Пристыкованные корабли стоят там, где записаны: в сутки стыковки — в последнем узле пути, на место хозяина они встают в
/// следующие. Место не записано — точка того, к чему пристыкован: её видят камера и экран. Цепочка «к кораблю, пристыкованному к станции» идёт до конца (не больше 8 звеньев);
/// пристыкованный к тому, чего нет в слепке, остаётся как есть и считается свободным.
fn place_docked(ships: &mut BTreeMap<ShipId, Ship>) {
    let ids: Vec<ShipId> = ships
        .values()
        .filter(|s| s.docked.is_some())
        .map(|s| s.id)
        .collect();
    for id in ids {
        let mut at = ships[&id].docked;
        let mut spot = None;
        for _ in 0..8 {
            let Some(t) = at.and_then(|t| ships.get(&t)).filter(|t| t.id != id) else {
                break;
            };
            spot = Some((t.x, t.y));
            at = t.docked;
        }
        let s = ships.get_mut(&id).expect("корабль");
        match spot {
            Some(at) if (s.x, s.y) == (0.0, 0.0) => (s.x, s.y) = at,
            Some(_) => {}
            None => s.docked = None,
        }
    }
}

/// Корабль из слепка в списке звезды `star` (или в гарнизоне планеты звезды `star`).
/// Часть транклюкатора в слепке.
#[derive(Deserialize)]
struct JTranc {
    master: u32,
    follow: bool,
    seek: bool,
    arrange: bool,
    art_size: i32,
    #[serde(default)]
    art_name: String,
    collect: [bool; 7],
    land: [bool; 2],
    store: bool,
}

/// Сведения дрона из части транклюкатора: хозяин, приказы и права; предмет-артефакт для упаковки — размер и системное
/// имя из записи, номер даёт упаковка (0 — новый номер, `drone.rs`).
fn drone_info(t: JTranc) -> crate::drone::DroneInfo {
    crate::drone::DroneInfo {
        master: t.master,
        follow: t.follow,
        seek: t.seek,
        collect: t.collect,
        land: t.land,
        arrange: t.arrange,
        store: t.store,
        item: Some(Box::new(GearItem {
            kind: crate::drone::ART_TRANCLUCATOR,
            size: t.art_size,
            name: t.art_name,
            condition: 100.0,
            ..GearItem::default()
        })),
    }
}

/// Записи дронов из предметов-транклюкаторов — номер предмета и запись.
fn take_drone(g: &mut JGear, out: &mut Vec<(u32, JShip)>) {
    if let Some(mut d) = g.drone.take() {
        // У упакованного дрона могут быть собственные транклюкаторы.
        take_ship_drones(&mut d, out);
        out.push((g.id, *d));
    }
}

fn take_ship_drones(sh: &mut JShip, out: &mut Vec<(u32, JShip)>) {
    for g in sh
        .equipment
        .iter_mut()
        .chain(&mut sh.artifacts)
        .chain(&mut sh.sure_drop)
    {
        take_drone(g, out);
    }
    if let Some(st) = sh.ai.as_mut().and_then(|a| a.station.as_mut()) {
        for g in &mut st.shop {
            take_drone(g, out);
        }
    }
    if let Some(list) = sh.storage_items.as_mut() {
        for x in list {
            take_drone(&mut x.item, out);
        }
    }
}

fn ship_from_json(mut sh: JShip, star: StarId, local_ship: u32) -> Ship {
    let tranc = sh.trancluc.take();
    let station = is_station_type(sh.ship_type);
    // Схема 1 и 2 без приказов: корабль в гипере прибывает завтра, остальные стоят.
    let order = sh.order.as_ref().map_or_else(Order::none, |o| Order {
        kind: OrderKind::from_code(o.kind),
        state: o.state,
        obj: o.obj,
        x: o.x,
        y: o.y,
    });
    let look = ship_look(&sh);
    let mut ja = sh.ai.unwrap_or_default();
    let market = ja
        .station
        .as_ref()
        .filter(|s| station && !s.market.is_empty())
        .map(|s| market_from_json(&s.market));
    let shop: Vec<GearItem> = match ja.station.as_mut() {
        Some(s) if station => std::mem::take(&mut s.shop)
            .into_iter()
            .map(JGear::into_item)
            .collect(),
        _ => Vec::new(),
    };
    let mut cargo = [crate::model::CargoSlot::default(); 8];
    for (slot, c) in cargo.iter_mut().zip(&ja.cargo) {
        *slot = *c;
    }
    let ai = AiShip {
        measures: None,
        wear_log: Default::default(),
        landed: Default::default(),
        type_key: sh.type_key.clone(),
        wb_ride: (0, 0),
        speed_recalc: false,
        rng: ja.rng,
        home: ja.home,
        last_planet: ja.last_planet,
        tribute_day: ja.tribute_day,
        last_station: ja.last_station,
        base_nodes: ja.base_nodes,
        programs: ja.programs,
        rewards: ja.rewards.clone(),
        rewards_visible: ja.rewards_visible,
        ceremony: ja.ceremony,
        sponsored: ja.station.as_ref().is_some_and(|s| s.sponsored),
        shop_mode: ja.station.as_ref().map_or(0, |s| s.shop_mode),
        no_landing: ja.station.as_ref().is_some_and(|st| st.no_landing),
        nation_changes: ja.nation_changes,
        achievements: ja.achievements.clone().unwrap_or_default(),
        bank: ja.bank.unwrap_or_default(),
        policies: ja.policies.unwrap_or_default(),
        route_star: ja.route_star,
        war_op_day: ja.service_days.map_or(0, |d| d[11].max(0) as u32),
        enemy: ja.enemy,
        truce: ja.truce,
        player_truces: Vec::new(),
        cargo_pact: if sh.cargo_pact { local_ship } else { 0 },
        partner: ja.partner,
        partner_days: ja.partner_days,
        absolute: sh.order_absolute,
        script_absolute: ja.script_absolute,
        rep: (0.0, 0.0),
        kidnapped: ja.kidnapped,
        days_docked: ja.days_docked,
        no_player_days: ja.no_player_days,
        group_step: ja.group_step,
        last_day: ja.last_day,
        money: crate::load_fix::load_money(ja.money),
        wealth: ja.wealth,
        smooth: ja.smooth,
        enemy_speed: ja.enemy_speed,
        smooth_speed: sh.speed.round_ties_even() as i32,
        cargo,
        prison: ja.prison,
        unrated: ja.unrated,
        pressure: ja.pressure,
        in_fear: false,
        sub_kind: sh.sub_kind,
        script_visibility: None,
        career: ja.career,
        advance: ja.advance,
        activity: ja.activity,
        trade: ja.trade,
        preference: ja.preference,
        aggression: ja.aggression,
        pickups: ja.pickups,
        dropped: ja.dropped,
        planet_queue: None,
        nodes: ja.nodes,
        dom_program: ja.dom_program,
        to_destroy: sh.to_destroy,
        system_wins: ja.system_wins,
        wins: ja.wins,
        station_age: ja.station.as_ref().map_or(0, |s| s.age),
        station_fly_to: ja.station.as_ref().map_or((0, 0), |s| s.fly_to),
        teleport_day: 0,
        special_service: ja.station.as_ref().is_some_and(|s| s.special),
        relations: sh.relations,
        standing: sh.standing,
        face: sh.face,
        target_limit: sh.target_limit,
        no_talk: sh.no_talk,
        scratches: sh.scratches,
        swarm: sh.swarm.unwrap_or_default(),
        swarm_paid: false,
        no_drop: sh.no_drop,
        no_scan: sh.no_scan,
        scan_closed: ja.scan_closed,
        talk_closed: ja.talk_closed,
        death_cause: 0,
        tips: 0,
        skills: sh.skills,
        quests: sh.quests,
        old_quests: Vec::new(),
        aims: Default::default(),
        invest_days: ja.service_days.unwrap_or_default(),
        birth_day: sh.birth_day,
        health: crate::health::Health {
            days: sh.health_days.clone(),
            radiation: sh
                .radiation
                .as_ref()
                .map_or((0.0, [0; 3]), |r| (r.progress, r.days)),
            immunity: ja.immunity.unwrap_or(0),
            sources: ja.health_sources.clone().unwrap_or_default(),
            ills: ja.health_counts.map_or(0, |c| c[0]),
            stims: ja.health_counts.map_or(0, |c| c[1]),
        },
        exp: i64::from(sh.exp),
        free_exp: i64::from(sh.free_exp),
        rank: sh.rank,
        rank_points: sh.rank_points,
        pirate_rank: sh.pirate_rank,
        pirate_points: sh.pirate_points,
        messages: Vec::new(),
        special_wins: ja.special_wins.unwrap_or_default(),
        dom_wins: ja.dom_wins.unwrap_or_default(),
        prog_rewards: ja.prog_rewards.map(|p| p.0).unwrap_or_default(),
        prog_day: ja.prog_rewards.map_or(0, |p| p.1),
        dom_mass: ja.prog_rewards.map_or(0, |p| p.2),
        before_script_graph: None,
        chameleon_charges: ja.chameleon_charges,
        chameleon_revealed: ja.chameleon_revealed,
        chameleon_logic: ja.chameleon_logic.unwrap_or_default().map(i32::from),
        in_prison: ja.player_prison.is_some_and(|p| p.0),
        prison_stays: ja.player_prison.map_or(0, |p| p.1),
        exp_src: ja.exp_src.map(|e| e.map(i64::from)).unwrap_or_default(),
        configs: ja.configs.clone().unwrap_or_default(),
        // Неверный номер не должен превращать один из сохранённых наборов в текущий.
        config_sel: match ja.config_sel {
            Some(k) if usize::from(k) >= crate::keys::CONFIGS => u8::MAX,
            k => k.unwrap_or_default(),
        },
        pirate_partners: ja.pirate_partners.clone().unwrap_or_default(),
        no_jump: ja.no_jump,
        goto_gov: 0,
        true_clan: ja.true_clan,
        side_changes: Vec::new(),
        nation_days: None,
        sure_drop: sh.sure_drop.into_iter().map(JGear::into_item).collect(),
        drone: tranc.map(drone_info),
        robots: ja
            .robots
            .take()
            .map_or_else(Default::default, |r| crate::robots::RobotHistory {
                recs: r
                    .recs
                    .into_iter()
                    .map(crate::robots::RobotRec::from_raw)
                    .collect(),
                wins: r.wins,
                last_day: r.last_day,
                reject_all: r.reject_all,
            }),
        probe_offer: match ja.station.as_mut() {
            Some(s) if station => s.probe.take().map(JGear::into_item),
            _ => None,
        },
        satellites: ja
            .satellites
            .take()
            .unwrap_or_default()
            .into_iter()
            .map(JGear::into_item)
            .collect(),
        journal: ja.journal.take().unwrap_or_default(),
        own_news: ja.own_news.take().unwrap_or_default(),
        hold: Vec::new(),
        pilot_settings: Default::default(),
        effects: sh.effects.clone(),
        infos: sh.infos.clone(),
    };
    let gear = Gear {
        equipment: sh.equipment.into_iter().map(JGear::into_item).collect(),
        artifacts: sh.artifacts.into_iter().map(JGear::into_item).collect(),
        cargo: sh.cargo,
        tech_knowledge: sh.tech_knowledge,
        bonuses: sh.bonuses.iter().map(|b| (b.kind, b.value)).collect(),
        health: if sh.health.is_empty() {
            vec![0.0; 24]
        } else {
            sh.health
        },
        boss: sh.boss,
    };
    Ship {
        id: sh.id,
        name: sh.name,
        ship_type: sh.ship_type,
        owner: sh.owner,
        race: sh.race,
        star,
        x: sh.x,
        y: sh.y,
        angle: sh.angle,
        speed: if sh.speed > 0.0 { sh.speed } else { 350.0 },
        graph: sh.graph,
        order,
        planet: (sh.planet != 0).then_some(sh.planet),
        hyper: sh.hyper,
        from_star: sh.from_star,
        seed: sh.seed,
        list_pos: sh.list_pos.unwrap_or(sh.id),
        afterburner: sh.afterburner,
        collision_radius: sh.collision_radius.unwrap_or(32.0),
        human: sh.is_player,
        gear: gear.into(),
        player: None,
        look,
        docked: (sh.docked != 0).then_some(sh.docked),
        ai,
        market,
        shop,
    }
}

/// Товары склада корабля игрока из слепка.
fn storage_from_json(ship: ShipId, list: &[JStored], out: &mut Vec<StoredGoods>) {
    out.extend(
        list.iter()
            .filter(|x| x.kind <= 7 && x.count > 0)
            .map(|x| StoredGoods {
                order: x.order,
                ship,
                place_kind: x.place_kind,
                place: x.place,
                cell: x.cell,
                kind: x.kind,
                count: x.count,
                price: x.price,
                id: x.id,
            }),
    );
}

impl World {
    /// Мир из слепка; `seed` — зерно ГПСЧ партии.
    pub fn from_p0_json(text: &str, seed: u32) -> Result<World, LoadError> {
        let mut j: JWorld = serde_json::from_str(text)?;
        if ![
            "mv-p0-world-1",
            "mv-p0-world-2",
            "mv-p0-world-3",
            "mv-p0-world-4",
            "mv-p0-world-5",
            "mv-p0-world-6",
            "mv-p0-world-7",
        ]
        .contains(&j.schema.as_str())
        {
            return Err(LoadError::Schema(j.schema));
        }
        let mut stars = BTreeMap::new();
        let mut planets = BTreeMap::new();
        let mut ships = BTreeMap::new();
        let mut max_ship = 0;
        let mut bridges = BTreeMap::new();
        let mut garrison: BTreeMap<PlanetId, Vec<Ship>> = BTreeMap::new();
        let mut storage = Vec::new();
        let mut stored_items = Vec::new();
        let mut drones: Vec<(u32, JShip)> = Vec::new();
        let mut space_gear: BTreeMap<u32, GearItem> = BTreeMap::new();
        let mut script_landing: BTreeMap<u32, Vec<SpaceItem>> = BTreeMap::new();
        let star_order = j.stars.iter().map(|s| s.id).collect();
        for mut s in j.stars {
            let mut ids = Vec::new();
            for it in s.items.iter_mut().chain(s.flying.iter_mut()) {
                if let Some(mut g) = it.gear.take() {
                    take_drone(&mut g, &mut drones);
                    space_gear.insert(it.id, g.into_item());
                }
            }
            for mut p in s.planets {
                for g in &mut p.shop {
                    take_drone(g, &mut drones);
                }
                // До подбора зондом транклюкатор с записью дрона лежит в находках планеты.
                for f in &mut p.finds {
                    take_drone(&mut f.item, &mut drones);
                }
                ids.push(p.id);
                let gar = p.garrison;
                if !gar.is_empty() {
                    let list: Vec<Ship> = gar
                        .into_iter()
                        .enumerate()
                        .map(|(i, mut g)| {
                            take_ship_drones(&mut g, &mut drones);
                            max_ship = max_ship.max(g.id);
                            let mut sh = ship_from_json(g, s.id, j.local_ship);
                            sh.planet = Some(p.id);
                            sh.docked = None;
                            sh.list_pos = i as u32;
                            sh
                        })
                        .collect();
                    garrison.insert(p.id, list);
                }
                let mut inventions = [0u8; 20];
                for (v, x) in inventions.iter_mut().zip(&p.inventions) {
                    *v = *x;
                }
                let econ = PlanetEcon {
                    economy: p.economy,
                    government: p.government,
                    population: p.population,
                    money: p.money,
                    market: market_from_json(&p.market),
                    inventions,
                    invention_current: p.invention_current,
                    invention_points: p.invention_points as f32,
                    research_ceiling: p.research_ceiling,
                    research_step: p.research_step,
                };
                planets.insert(
                    p.id,
                    Planet {
                        id: p.id,
                        star: s.id,
                        name: p.name,
                        orbit_r: p.orbit_r,
                        orbit_angle: p.orbit_angle,
                        orbit_speed: p.orbit_speed,
                        size: p.config_size.unwrap_or(p.size),
                        graph: p.graph,
                        race: p.race,
                        owner: p.owner,
                        spin_ms: p.spin_ms,
                        spin_step: p.spin_step,
                        ring: p.ring,
                        seed: p.seed,
                        graph_radius: if p.graph_radius > 0 {
                            p.graph_radius
                        } else {
                            p.size
                        },
                        no_landing: p.no_landing,
                        surface: p.surface,
                        orbits: p.orbits,
                        sats: p.sats,
                        moons: p.moons.clone(),
                        finds: p.finds.into_iter().map(JFind::into_find).collect(),
                        ai: AiPlanet {
                            home_rangers: p.home_rangers,
                            flags: p.flags,
                            main_pirate: p.main_pirate,
                            text_quest: u32::try_from(p.text_quest).ok(),
                            faction: p.faction,
                            faction_name: p.faction_name,
                            rng: p.rng,
                            relations: p.relations,
                            landed: p.landed,
                        },
                        econ,
                        shop: p.shop.into_iter().map(JGear::into_item).collect(),
                    },
                );
            }
            for mut sh in s.ships {
                if let Some(record) = sh.bridge.take() {
                    let (mut station, mode, place, text) = *record;
                    take_ship_drones(&mut station, &mut drones);
                    max_ship = max_ship.max(station.id);
                    // Мир хранит фактическое место корабля. Стыковка с двойником виртуальная.
                    if let Some((docked, planet)) = place {
                        sh.planet = planet;
                        sh.docked = docked;
                    }
                    bridges.insert(
                        sh.id,
                        crate::flagship::bridge::BridgeState {
                            station: ship_from_json(station, s.id, j.local_ship),
                            mode: i32::from(mode),
                            text,
                            image: String::new(),
                            pending: false,
                            publish: false,
                            shop_requested: false,
                            shop_open: false,
                        },
                    );
                }
                max_ship = max_ship.max(sh.id);
                take_ship_drones(&mut sh, &mut drones);
                if let Some(list) = sh.storage.take() {
                    storage_from_json(sh.id, &list, &mut storage);
                }
                for x in sh.storage_items.take().unwrap_or_default() {
                    stored_items.push(StoredItem {
                        order: x.order,
                        ship: sh.id,
                        place_kind: x.place_kind,
                        place: x.place,
                        cell: x.cell,
                        item: x.item.into_item(),
                    });
                }
                let ship = ship_from_json(sh, s.id, j.local_ship);
                ships.insert(ship.id, ship);
            }
            ids.sort_unstable();
            let ai_item = |i: &JItem| AiItem {
                id: i.id,
                kind: i.kind,
                x: i.x,
                y: i.y,
                size: i.size,
                price: i.price as i32,
                count: i.count,
            };
            let flying: Vec<AiItem> = s.flying.iter().map(ai_item).collect();
            let ai_items: Vec<AiItem> = s.items.iter().map(ai_item).collect();
            let mut asteroids: Vec<Asteroid> = s
                .asteroids
                .into_iter()
                .map(|a| Asteroid {
                    id: a.id,
                    graph: a.graph,
                    px: a.px.unwrap_or(a.x / SCALE) as f32,
                    py: a.py.unwrap_or(a.y / SCALE) as f32,
                    vx: a.vx as f32,
                    vy: a.vy as f32,
                    mass: a.mass as f32,
                    minerals: a.minerals,
                    world: None,
                })
                .collect();
            asteroids.sort_by_key(|a| a.id);
            // При расчистке орудия занимают цели по порядку списка звезды. Как и в ai.items, сохраняем порядок сейва.
            let look = |i: JItem| SpaceItem {
                id: i.id,
                kind: i.kind,
                x: i.x,
                y: i.y,
                size: i.size,
                owner: i.owner,
                count: i.count,
                flag: i.flag,
                faction: i.faction,
                config_name: i.config_name,
                dom_series: i.dom_series,
            };
            let items: Vec<SpaceItem> = s.items.into_iter().map(look).collect();
            let thrown: Vec<SpaceItem> = (s.flying.into_iter())
                .filter_map(|mut i| {
                    (i.x, i.y) = i.from?;
                    Some(look(i))
                })
                .collect();
            if !thrown.is_empty() {
                script_landing.insert(s.id, thrown);
            }
            stars.insert(
                s.id,
                Star {
                    id: s.id,
                    name: s.name,
                    x: s.x,
                    y: s.y,
                    graph: s.graph,
                    bg: s.bg,
                    seed: s.seed,
                    rng: s.rng,
                    safe_radius: s.safe_radius.unwrap_or(250.0),
                    sys_radius: s.sys_radius.unwrap_or(200.0),
                    damage_radius: s.damage_radius,
                    planets: ids,
                    asteroids,
                    items,
                    missiles: s.missiles,
                    ai: AiStar {
                        quest_counts: Default::default(),
                        ship_counts: Default::default(),
                        constellation: s.constellation,
                        battle: s.battle,
                        control: s.control,
                        faction: s.faction,
                        faction_name: s.faction_name,
                        custom_infos: s.custom_infos,
                        map_label: s.map_label,
                        dominion: s.dominion,
                        no_dominators: s.no_dominators,
                        seen_days: [
                            s.counters.get(2).copied().unwrap_or(0),
                            s.counters.get(3).copied().unwrap_or(0),
                        ],
                        rewards_day: s.counters.get(4).copied().unwrap_or(0),
                        rewards_pending: false,
                        items: ai_items,
                        flying,
                    },
                    days_without_player: s.counters.first().copied().unwrap_or(0),
                    days_without_birth: s.counters.get(1).copied().unwrap_or(0),
                    presence: s.counters.get(5).copied().unwrap_or(0),
                    map_kept: None,
                },
            );
        }
        place_docked(&mut ships);
        // Севший на планету, которой нет в его звезде, — в пространство у звезды.
        for sh in ships.values_mut() {
            if let Some(planet) = sh.planet
                && planets.get(&planet).map(|p| p.star) != Some(sh.star)
            {
                sh.planet = None;
            }
        }
        // Скорость корабля со снаряжением — по формуле (пересчитается и в начале каждого дня).
        let holes = j
            .black_holes
            .into_iter()
            .map(|h| {
                (
                    h.id,
                    Hole {
                        id: h.id,
                        star1: h.star1,
                        x1: h.x1,
                        y1: h.y1,
                        star2: h.star2,
                        x2: h.x2,
                        y2: h.y2,
                        day: h.day,
                        kind: h.kind,
                        graph: h.graph,
                        map: h.map,
                    },
                )
            })
            .collect();
        let mut rules = j.rules.map_or_else(Rules::default, |r| Rules {
            balance: Default::default(),
            hull_average_size: r.hull_average_size,
            forsage_coef: r.forsage_coef,
            goods: r.goods.map_or_else(GoodsRules::default, |g| GoodsRules {
                inflation: g.inflation,
                stock: g.stock,
                turns: g.turns,
            }),
            shop: crate::shopdata::ShopTables {
                hull_series: r.hull_series,
                planet_modules: r.planet_modules,
                modules: r.modules,
                item_levels: r.item_levels,
                item_avg_size: r.item_avg_size,
                ship_names: r.ship_names,
                mod_ship_names: BTreeMap::new(),
                mod_ruin_names: BTreeMap::new(),
                guns: r.guns,
            },
            quests: r.quests,
            skill_points: r.skill_points,
            greetings: r.greetings,
            robots: r
                .robots
                .iter()
                .map(|m| crate::robots::RobotMap::from_fields(&m.id, &m.fields))
                .collect(),
            faces: r.faces,
        });
        rules.balance.read_item_tables(&rules.shop);
        let start_star = j
            .players
            .first()
            .and_then(|id| ships.get(id))
            .map(|s| s.star)
            .or_else(|| stars.keys().next().copied())
            .ok_or_else(|| LoadError::Bad("нет звёзд".into()))?;
        let saved_camera = j.camera.map(|c| SavedCamera {
            ship: j.local_ship,
            day: j.day,
            x: c.x,
            y: c.y,
            follow: c.follow,
            panel: c.panel,
        });
        // Ворота лежат в звезде игрока сейва.
        let gates_star = ships.get(&j.local_ship).map_or(start_star, |s| s.star);
        let saved_gates = j
            .gates
            .into_iter()
            .map(|g| SavedGate {
                star: gates_star,
                day: j.day,
                x: g.x,
                y: g.y,
                angle: g.angle,
                side: g.side,
                text: g.text,
            })
            .collect();
        let space_images = j
            .space_images
            .into_iter()
            .map(|i| SpaceImage {
                template: i.template,
                center: i.center,
                point: i.point,
                step: i.step,
                frame: i.frame,
            })
            .collect();
        // Дроны в предметах-транклюкаторах: запись — в `drone_records` по номеру предмета.
        if let Some(g) = &mut j.galaxy {
            for v in &mut g.vault {
                take_drone(&mut v.item, &mut drones);
            }
        }
        let drone_records: BTreeMap<u32, Ship> = drones
            .into_iter()
            .map(|(item, sh)| {
                max_ship = max_ship.max(sh.id);
                (item, ship_from_json(sh, 0, j.local_ship))
            })
            .collect();
        // Верхние четыре бита ссылки заняты видом объекта. Счётчик нужен уже при входе нового игрока.
        let counter = j.galaxy.as_ref().map_or(0, |g| g.next_ship_id);
        let next_ship_id = max_ship
            .checked_add(1)
            .map(|next| next.max(counter))
            .filter(|next| next & crate::scripts::REF_MASK == 0)
            .ok_or_else(|| {
                LoadError::Bad(format!(
                    "номер корабля {max_ship} или счётчик {counter} вне диапазона"
                ))
            })?;
        let day_prepared = j.day_prepared;
        let messages = j.messages;
        let old_quests = j
            .galaxy
            .as_ref()
            .map(|g| g.old_quests.clone())
            .unwrap_or_default();
        let mut w = World {
            day: j.day,
            seed,
            stars,
            planets,
            ships: ships.into(),
            players: BTreeMap::new(),
            player_ships_free: j.players,
            start_star,
            next_ship_id,
            local_ship: (j.local_ship != 0).then_some(j.local_ship),
            saved_hail: j.msg_counters.filter(|_| j.local_ship != 0),
            talk_pacts: Vec::new(),
            follow_targets: if j.local_ship != 0 && j.player_follow != 0 {
                BTreeMap::from([(j.local_ship, j.player_follow)])
            } else {
                BTreeMap::new()
            },
            next_list_pos: u32::MAX / 2,
            holes,
            rules,
            micro: j.micromodules.into(),
            space_images,
            skies: BTreeMap::new(),
            saved_gates,
            saved_camera,
            garrison,
            price_bounds_day: j.day,
            price_bounds_loaded: true,
            storage,
            stored_items,
            private_treasury: false,
            private_storage: false,
            private_maps: false,
            private_clan_side: false,
            private_clan_story: false,
            clan_leader: 0,
            sector_buyers: BTreeMap::new(),
            private_survey: false,
            private_probes: false,
            finds_ready: false,
            surveys: BTreeMap::new(),
            treasury: None,
            death_rule: Default::default(),
            dead_pending: BTreeMap::new(),
            online: Vec::new(),
            script_code: BTreeMap::new(),
            achieved: Vec::new(),
            script_log: Default::default(),
            bad_scripts: Vec::new(),
            script_dialogs: Vec::new(),
            held_dialogs: Vec::new(),
            script_dialogs_busy: false,
            script_flow: Default::default(),
            dialog_overrides: Vec::new(),
            dialog_injects: Vec::new(),
            talk_views: BTreeMap::new(),
            talk_step: None,
            talk_stale: Default::default(),
            talk_dirty: Default::default(),
            talk_aged: Default::default(),
            exchanges: Vec::new(),
            exchange_news: Default::default(),
            exchanged: Vec::new(),
            peace_told: Vec::new(),
            exchange_refused: BTreeMap::new(),
            busy: Vec::new(),
            own_vars: BTreeMap::new(),
            own_now: BTreeMap::new(),
            own_host: 0,
            dialog_blocks: Vec::new(),
            talk_nest: 0,
            hail_talk: None,
            hail_forms: Default::default(),
            last_dialog: BTreeMap::new(),
            garrisoned_today: BTreeMap::new(),
            partner_fresh: BTreeMap::new(),
            released_today: BTreeMap::new(),
            military_order: BTreeMap::new(),
            disowned: BTreeMap::new(),
            dom_look: Default::default(),
            mods_line: String::new(),
            sru_shop: false,
            cfg_main: Default::default(),
            cfg_lang: Default::default(),
            graph_sizes: Default::default(),
            resource_keys: Default::default(),
            script_boxes: Vec::new(),
            continuous_turn: Vec::new(),
            script_ui: Vec::new(),
            ui_forms: Vec::new(),
            film_step: None,
            fire_frame: None,
            fire_depth: 0,
            preparing: None,
            two_artefactors: false,
            script_film_flags: Default::default(),
            fought: Default::default(),
            film_fx: Vec::new(),
            film_items: Vec::new(),
            connections: Default::default(),
            script_takes: Vec::new(),
            day_sounds: Vec::new(),
            game_options: BTreeMap::new(),
            forces_day: Default::default(),
            distances: None,
            modal: Default::default(),
            script_aimed: Default::default(),
            station_ended: Default::default(),
            script_requests: Vec::new(),
            requests_wait: Default::default(),
            orders_late: Default::default(),
            requests_wake: false,
            last_request: None,
            video_wait: None,
            video_count: 0,
            item_user: None,
            item_in_use: None,
            act_stack: Vec::new(),
            act_runs: 0,
            chameleon_said: BTreeMap::new(),
            act_cache: BTreeMap::new(),
            act_blocks: Default::default(),
            dev_damage: 0,
            talk_partner: 0,
            script_speaker: None,
            start_background: None,
            ui_film: false,
            ui_hand: None,
            ui_owner: None,
            ui_click_depth: 0,
            arcade_equip: Default::default(),
            arcade_out: Vec::new(),
            chat: String::new(),
            galaxy_tech: 1,
            tech_add: 0,
            drone_records,
            bridges,
            script_out: Vec::new(),
            script_names: Vec::new(),
            current_script: None,
            form_now: None,
            form_ship: None,
            keep_measures: false,
            cheat_out: None,
            counted: None,
            ui_locals: Default::default(),
            script_running: Vec::new(),
            status_deferred: Vec::new(),
            arcade_calls: Vec::new(),
            robot_calls: Vec::new(),
            robot_held: Vec::new(),
            after_terron: Default::default(),
            removed_scripts: Vec::new(),
            order_mark: 0,
            tq: Default::default(),
            tq_named: Default::default(),
            tq_run: None,
            tq_parked: Vec::new(),
            prison_runs: BTreeMap::new(),
            tq_count: 0,
            prison_death_fine: false,
            ai: j.galaxy.map_or_else(AiWorld::default, |g| AiWorld {
                quests_done: Vec::new(),
                stored_goods_items: BTreeMap::new(),
                storage_gifts: Vec::new(),
                flag_repairs: Vec::new(),
                cheat_god: Default::default(),
                hails: Vec::new(),
                script_landing,
                health_done: Default::default(),
                last_talk_type: 0,
                ab: Default::default(),
                game_end: None,
                outstanding: g.outstanding,
                seed: g.seed,
                rng: g.rng,
                bosses: g.bosses,
                keller_star: g.keller_star,
                piece_star: g.piece_star,
                keller_state: g.keller_state,
                ranger_quotas: g.ranger_quotas,
                research: g.research,
                boss_turns: g.boss_turns,
                next_special_day: g.next_special_day,
                events: g
                    .events
                    .into_iter()
                    .map(|e| crate::aidata::GalaxyEvent {
                        texts: e.texts,
                        kind: e.kind,
                        day: e.day,
                        data: e.data,
                    })
                    .collect(),
                space_gear: Default::default(),
                // Что поставили скрипты модов до сохранения.
                interface_state: g.ui.state,
                original_ui: g.ui.original,
                player_ui: Default::default(),
                interface_pos: g.ui.pos,
                interface_text: g.ui.text,
                interface_image: g.ui.image,
                interface_size: g.ui.size,
                // Шаблоны скриптов читаются из файлов заново — записанных точек после загрузки нет.
                place_overrides: Vec::new(),
                sys_rng: 0,
                custom_weapons: g
                    .custom_weapons
                    .into_iter()
                    .map(|mut c| {
                        c.hash = crate::custom_weapons::name_hash(&c.name);
                        c
                    })
                    .collect(),
                vault: g
                    .vault
                    .into_iter()
                    .map(|v| (v.name, v.item.into_item()))
                    .collect(),
                // Дни новостей: без них в слепке — день слепка (запись не удаляется ближайшие 30 суток).
                news_days: (0..g.news.len())
                    .map(|i| g.news_days.get(i).copied().unwrap_or(j.day))
                    .collect(),
                news_ids: (0..g.news.len())
                    .map(|i| g.news_ids.get(i).copied().unwrap_or(0))
                    .collect(),
                news_texts: (0..g.news.len())
                    .map(|i| g.news_texts.get(i).cloned().unwrap_or_default())
                    .collect(),
                next_news_id: g.next_news_id,
                process_rng: 0,
                keller_kill: false,
                scripts: g.scripts_state,
                scripts_on: false,
                free_flight: Vec::new(),
                decide_only: None,
                no_prepare: false,
                prerun: false,
                aimed: Default::default(),
                rerun: Vec::new(),
                script_items: Default::default(),
                texts: Default::default(),
                news: g.news,
                pirate_counts: g.pirate_counts,
                difficulty: g.difficulty,
                war: g.war,
                protection: g.protection,
                // Чтение галактики из сейва — загрузка: значение файла + 1.
                loads: (g.loads.max(0) as u32).saturating_add(1),
                rules: g.game_rules,
                constellations: g
                    .constellations
                    .into_iter()
                    .map(|c| Constellation {
                        id: c.id,
                        visible: c.visible,
                        stars: c.stars,
                        neighbors: c.neighbors,
                        edges: c.edges,
                        hidden_edges: c.hidden_edges,
                        links: c.links,
                        polygons: c.polygons,
                        hidden_polygons: c.hidden_polygons,
                        center: c.center,
                    })
                    .collect(),
                groups: g
                    .groups
                    .into_iter()
                    .map(|gr| Group {
                        day: gr.day,
                        seed: gr.seed,
                        rng: gr.rng,
                        ships: gr.ships,
                        route: gr
                            .route
                            .into_iter()
                            .map(|r| RoutePoint {
                                kind: r.kind,
                                obj: r.obj,
                                x: r.x,
                                y: r.y,
                                wait_mode: r.wait_mode,
                                wait_day: r.wait_day,
                            })
                            .collect(),
                    })
                    .collect(),
                ranger_ids: g.ranger_ids,
                rating_order: Vec::new(),
                avg_strength: g.avg_strength,
                max_strength: g.max_strength,
                strongest_hull_level: None,
                richest: 0,
                strongest: 0,
                next_planet_id: 0,
                avg_capital: g.avg_capital,
                fixed_capital: None,
                pinned_capital: 0,
                nearby_ships: Vec::new(),
                auto_search: Default::default(),
                script_paths: Default::default(),
                max_capital: g.max_capital,
                script_ships: g.script_ships,
                jump_effect: g.jump_effect,
                cheat_modes: g.cheat_modes,
                stopped_by_autobot: None,
                iron_will: false,
                global_runs: Vec::new(),
                player_jumped: false,
                next_ship_id: g.next_ship_id,
                next_item_id: g.next_item_id,
                planet_order: g.planet_order,
                star_order: Vec::new(),
                next_missile: 0,
                script_protected: g.script_protected,
                sector_counts: Default::default(),
                sector_tiers: Default::default(),
                galaxy_counts: None,
                first_rng: None,
                next_hole: 0,
                last_info: 0,
            }),
            prepared: Vec::new(),
            hole_mid_star: None,
            filming: None,
            holes_mid: Vec::new(),
            holes_film: Vec::new(),
            film_stars: Vec::new(),
            autosave: Default::default(),
            econ_after: Vec::new(),
        };
        // Системный ГПСЧ игры в сейв не пишется. Поток отдельный,
        // повторяется по зерну галактики и дню слепка, основной генератор не сдвигает.
        w.ai.sys_rng = mv_core::Rng::new(w.ai.seed as u32).derive(w.day).seed();
        w.restore_galaxy_tech();
        w.ai.space_gear = space_gear;
        w.restore_templates();
        // Старый слепок может не иметь счётчика. Помимо снаряжения (включая
        // дронов внутри предметов) номера занимают и все грузы вне трюмов.
        let mut max_item = w
            .stars
            .values()
            .flat_map(|s| s.items.iter().map(|it| it.id))
            .chain(w.storage.iter().map(|g| g.id))
            .chain(w.drone_records.keys().copied())
            .max()
            .unwrap_or_default();
        w.each_item(&mut |it| max_item = max_item.max(it.id));
        let counter = w.ai.next_item_id;
        w.ai.next_item_id = max_item
            .checked_add(1)
            .map(|next| next.max(counter))
            .filter(|next| next & crate::scripts::REF_MASK == 0)
            .ok_or_else(|| {
                LoadError::Bad(format!(
                    "номер предмета {max_item} или счётчик {counter} вне диапазона"
                ))
            })?;
        // Счётчик номеров снарядов: наибольший номер снаряда в слепке + 1.
        w.ai.next_hole = w.holes.keys().next_back().map_or(1, |x| x + 1);
        w.ai.next_missile = w
            .stars
            .values()
            .flat_map(|s| s.missiles.iter().map(|m| m.id))
            .max()
            .map_or(1, |m| m.wrapping_add(1));
        // Ссылки на особые сведения кораблей: в сейве их нет — раздаются по порядку кораблей.
        let ids: Vec<ShipId> = w.ships.keys().copied().collect();
        for id in ids {
            let n = w.ships[&id].ai.infos.len();
            for k in 0..n {
                let r = w.new_info_ref();
                w.ships.get_mut(&id).expect("корабль есть").ai.infos[k].id = r;
            }
        }
        w.ai.iron_will = j.iron_will;
        w.restore_nation_days();
        if let Some(s) = w.local_ship.and_then(|id| w.ships.get_mut(&id)) {
            s.ai.old_quests = old_quests;
            s.ai.messages = messages;
            s.ai.tips = j.tips;
            s.ai.hold = j.hold;
        }
        w.sort_storage();
        w.drop_coop_storage_pages();
        w.ai.star_order = star_order;
        crate::ai::galaxy::rebuild_military_order(&mut w);
        if day_prepared {
            // Решения ИИ кораблей звезды (звёзд) игрока на этот день уже приняты.
            w.prepared = w.player_stars();
        }
        let speeds: Vec<(ShipId, f64)> = w
            .ships
            .values()
            .filter(|s| !s.gear.is_empty())
            .map(|s| (s.id, w.formula_speed(s)))
            .collect();
        for (id, v) in speeds {
            if let Some(s) = w.ships.get_mut(&id) {
                s.speed = v;
            }
        }
        // Воины гарнизонов — так же: по скорости их берут группы скриптов.
        let mut garrison = std::mem::take(&mut w.garrison);
        for s in garrison.values_mut().flatten() {
            if !s.gear.is_empty() {
                s.speed = w.formula_speed(s);
            }
        }
        w.garrison = garrison;
        // Дроны внутри предметов — так же: скорости в сейве нет, сглаженная у них 0.
        let packed: Vec<(u32, f64)> = (w.drone_records.iter())
            .filter(|(_, d)| !d.gear.is_empty())
            .map(|(&item, d)| (item, w.formula_speed(d)))
            .collect();
        for (item, v) in packed {
            if let Some(d) = w.drone_records.get_mut(&item) {
                d.speed = v;
            }
        }
        // Цели игроков для ИИ пересчитываются при загрузке сейва.
        w.refresh_all_aims();
        w.restore_ship_measures();
        w.restore_terron_star();
        w.recount_sector_tiers();
        Ok(w)
    }
}

fn no_text_quest() -> i32 {
    -1
}
