//! Пролог, корень галактики, звёзды и планеты, скрипты, прочие записи — все поля по
//! порядку файла. Имена полей — наши; поля, смысл которых не разобран, названы по месту (`unk_*`) или по наблюдению
//! (`zero_*` — всегда 0 в данных).

use super::{Blob, Bytes, Field, Io, L16, L32, Module, OptStr, RawItem, RawShip, Target, record};
use crate::sav::Result;

record! {
    /// Состояние: пролог интерфейса и галактика.
    pub struct RawState {
        return_screen: i32,
        camera_x: i32,
        camera_y: i32,
        /// 0 — панель оружия выдвинута, 2 — камера следует за игроком, 7 — день звезды игрока подготовлен.
        ui_flags: [u8; 8],
        tips: u32,
        zero_after_tips: i32,
        messages: L32<Message>,
        /// «В руке»: вид, номер товара, id предмета.
        hand: L16<(u8, u8, u32)>,
        galaxy: RawGalaxy,
    }
}

record! {
    /// Сообщение игрока.
    pub struct Message {
        key: String,
        kind: u8,
        sound: i32,
        day: i32,
        text: String,
        zero: u8,
        ships: [u32; 3],
        planets: [u32; 3],
        read: bool,
        sound_played: bool,
        pic: String,
    }
}

record! {
    /// Корень галактики, поля по порядку.
    pub struct RawGalaxy {
        mods: String,
        seed: i32,
        rng: u32,
        avg_capital: i32,
        max_capital: i32,
        avg_strength: f32,
        max_strength: f32,
        protect_flags: [bool; 2],
        zero_10: i32,
        cheat_points: i32,
        saves: i32,
        loads: i32,
        custom_weapons: CustomWeapons,
        constellations: L16<Constellation>,
        stars: L16<Star>,
        black_holes: L16<BlackHole>,
        /// Отложенные предметы: имя и предмет.
        vault: L16<(String, RawItem)>,
        gates: L16<Gate>,
        planet_ids: L16<u32>,
        ranger_ids: L16<u32>,
        ranger_quotas: [i32; 5],
        keller_star: u32,
        keller_state: i32,
        /// Временный магазин открытого экрана оборудования.
        temp_shop: L16<ShopSlot>,
        globals: L32<Var>,
        templates: L16<ScriptTemplate>,
        scripts: L16<Script>,
        groups: L16<Group>,
        zero_30a: u8,
        zero_30b: u32,
        pirate_counts: [u16; 3],
        day: u32,
        difficulty: [u8; 8],
        player_ship: u32,
        player_follow: u32,
        bosses: [u32; 3],
        player_star: u32,
        piece_star: u32,
        outstanding: [u32; 3],
        done_quests: L16<DoneQuest>,
        news: L16<News>,
        /// Счётчики сообщений и служебное значение (поле 45).
        msg_counters: (u32, u32, f32),
        research: [(f32, u32); 3],
        /// Служебное (поле 47).
        unk_47: f32,
        war: [i32; 3],
        protection: Blob,
        background: L32<SpaceImage>,
        hangar: [u32; 9],
        protect_values: [i32; 4],
        in_transit: L16<u32>,
        /// Ходы боссов и итогов: 5 × `i32`, 2 × `u32`, 7 × `i32` (поле 54).
        boss_turns: [i32; 14],
        dom_graphics: u8,
        jump_effect: u8,
        iron_will: bool,
        cheat_modes: [u8; 6],
        next_news_id: u32,
        next_special_day: i32,
        events: L16<GalaxyEvent>,
        ui_states: L16<UiState>,
        ui_texts: L16<[String; 4]>,
        ui_images: L16<[String; 4]>,
        ui_positions: L16<UiPosition>,
        ui_sizes: L16<UiSize>,
        next_ship_id: u32,
        next_item_id: u32,
        machine_hash: u32,
        fine_tune: bool,
        service_name: String,
        /// Свои правила партии: 1 + 19 + 15 + 1 + 3 + 5 байт.
        rules: Bytes<44>,
    }
}

/// Таблица своих орудий модов; после чтения или записи — в [`super::Ctx::custom`]: по ней предметы вида 68
/// знают, есть ли у орудия боезапас.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomWeapons(pub L16<CustomWeapon>);

impl Field for CustomWeapons {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.0.io(io)?;
        io.ctx().custom = self
            .0
            .iter()
            .map(|w| (w.name.clone(), w.shot_kind))
            .collect();
        Ok(())
    }
}

record! {
    /// Своё орудие мода.
    pub struct CustomWeapon {
        name: String,
        tech: u8,
        invention: u8,
        k_cost: f32,
        /// Урон мин., макс., средний размер, средняя дальность, скорость выстрела, дальность ракеты, скорости ракеты.
        ints: [i32; 8],
        missile_hit: u8,
        flags: u32,
        shot_kind: u8,
        shots: u8,
        attacks: u8,
        radius2: f32,
        drop: f32,
        levels: [f32; 8],
        graphics: [OptStr; 3],
        palette: i32,
        availability: u8,
        planet_kind: u8,
    }
}

record! {
    /// Многоугольник созвездия: точки, размах и границы.
    pub struct Polygon {
        points: L16<[f32; 2]>,
        extent: [f32; 6],
    }
}

record! {
    /// Созвездие.
    pub struct Constellation {
        id: u32,
        visible: bool,
        unk: u16,
        center: [f32; 2],
        star_ids: L16<u32>,
        neighbor_ids: L16<u32>,
        edges: L16<[f32; 4]>,
        hidden_edges: L16<[f32; 4]>,
        bounds: [i32; 6],
        links: L16<[f32; 4]>,
        polygons: L16<Polygon>,
        hidden_polygons: L16<Polygon>,
    }
}

record! {
    /// Чёрная дыра.
    pub struct BlackHole {
        id: u32,
        star1: u32,
        x1: f32,
        y1: f32,
        star2: u32,
        x2: f32,
        y2: f32,
        day: i32,
        kind: i32,
        graph: String,
        map: String,
    }
}

record! {
    /// Ворота.
    pub struct Gate {
        x: f32,
        y: f32,
        angle: u8,
        size: u16,
        text: String,
    }
}

/// Слот временного магазина: x, y, «есть предмет» и предмет, только если байт не 0.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShopSlot {
    pub x: u8,
    pub y: u8,
    pub has: u8,
    pub item: Option<RawItem>,
}

impl Field for ShopSlot {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.x.io(io)?;
        self.y.io(io)?;
        if !io.reading() && self.item.is_some() != (self.has != 0) {
            return Err(io.fail("слот магазина: признак и предмет расходятся".into()));
        }
        self.has.io(io)?;
        if self.has != 0 {
            self.item.get_or_insert_with(RawItem::default).io(io)?;
        } else {
            self.item = None;
        }
        Ok(())
    }
}

/// Значение переменной скрипта. Вид — байт файла: у видов без данных (0, 5, 6, 7, 8, 10) он и есть значение.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum VarValue {
    #[default]
    None,
    /// Вид 6 у локальной переменной верхнего уровня: имя библиотеки.
    Lib(String),
    Int(i32),
    Dword(u32),
    Float(f64),
    Str(String),
    Array(Vec<Var>),
}

/// Переменная скрипта: имя, вид, значение. `local` — локальная переменная верхнего уровня скрипта (у вида 6
/// за ней идёт строка); элементы массивов — по обычному правилу.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Var {
    pub name: String,
    pub kind: u8,
    pub value: VarValue,
}

impl Var {
    fn io_local<I: Io>(&mut self, io: &mut I, local: bool) -> Result<()> {
        self.name.io(io)?;
        self.kind.io(io)?;
        if io.reading() {
            self.value = match self.kind {
                0 | 5 | 7 | 8 | 10 => VarValue::None,
                6 if local => VarValue::Lib(String::new()),
                6 => VarValue::None,
                1 => VarValue::Int(0),
                2 => VarValue::Dword(0),
                3 => VarValue::Float(0.0),
                4 => VarValue::Str(String::new()),
                9 => VarValue::Array(Vec::new()),
                k => return Err(io.fail(format!("переменная скрипта: вид {k} больше 10"))),
            };
        }
        let ok = match (&mut self.value, self.kind) {
            (VarValue::None, 0 | 5 | 7 | 8 | 10) => true,
            (VarValue::None, 6) => !local,
            (VarValue::Lib(s), 6) if local => {
                s.io(io)?;
                true
            }
            (VarValue::Int(v), 1) => {
                v.io(io)?;
                true
            }
            (VarValue::Dword(v), 2) => {
                v.io(io)?;
                true
            }
            (VarValue::Float(v), 3) => {
                v.io(io)?;
                true
            }
            (VarValue::Str(s), 4) => {
                s.io(io)?;
                true
            }
            (VarValue::Array(a), 9) => {
                let mut n = a.len();
                io.count(&mut n, super::Count::N32)?;
                if io.reading() {
                    a.resize_with(n, Var::default);
                }
                for v in a.iter_mut() {
                    v.io_local(io, false)?;
                }
                true
            }
            _ => false,
        };
        if !ok {
            return Err(io.fail(format!(
                "переменная «{}»: вид {} и значение расходятся",
                self.name, self.kind
            )));
        }
        Ok(())
    }
}

impl Field for Var {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.io_local(io, false)
    }
}

/// Локальная переменная верхнего уровня скрипта.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalVar(pub Var);

impl Field for LocalVar {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.0.io_local(io, true)
    }
}

record! {
    /// Шаблон скрипта.
    pub struct ScriptTemplate {
        name: String,
        runs: u16,
        last_day: i32,
        active: i32,
    }
}

record! {
    /// Звезда скрипта: имя, звезда, планеты скрипта, хвост.
    pub struct ScriptStar {
        name: String,
        star: u32,
        planets: L32<(String, u32)>,
        tail: i32,
    }
}

record! {
    /// Предмет скрипта.
    pub struct ScriptItem {
        name: String,
        sellable: bool,
        nums: [i32; 3],
        strs: [String; 3],
        use_text: String,
        action_text: String,
        id: u32,
    }
}

record! {
    /// Корабль скрипта.
    pub struct ScriptShip {
        group: i32,
        ship: u32,
        data: [u32; 4],
        state: i32,
        text: String,
        hit: bool,
        hit_player: bool,
    }
}

record! {
    /// Скрипт.
    pub struct Script {
        file: String,
        ether: L32<(String, i32)>,
        init_vars: L16<LocalVar>,
        turn_vars: L16<LocalVar>,
        stars: L32<ScriptStar>,
        items: L32<ScriptItem>,
        ships: L16<ScriptShip>,
        ether_names: L16<String>,
    }
}

record! {
    /// Точка маршрута группы.
    pub struct RoutePoint {
        kind: u8,
        obj: u32,
        x: f32,
        y: f32,
        wait_mode: u8,
        wait_day: i32,
    }
}

record! {
    /// Группа — военная операция.
    pub struct Group {
        day: u16,
        seed: u32,
        rng: u32,
        zero: u8,
        ships: L16<u32>,
        route: L16<RoutePoint>,
    }
}

record! {
    /// Выполненное задание (корень, поле 40).
    pub struct DoneQuest {
        planet: u32,
        kind: u8,
        number: u16,
        text: String,
        success: bool,
        rejected: bool,
    }
}

record! {
    /// Новость: id, день, вид, текст.
    pub struct News {
        id: u32,
        day: u32,
        kind: u8,
        text: String,
    }
}

record! {
    /// Фоновый объект.
    pub struct SpaceImage {
        template: i32,
        center: [f32; 3],
        point: [f32; 3],
        zeros: [f32; 3],
        step: f32,
        frame: i32,
    }
}

record! {
    /// Событие галактики.
    pub struct GalaxyEvent {
        kind: String,
        day: i32,
        data: L32<i32>,
        texts: L32<String>,
    }
}

record! {
    /// Переопределение состояния элемента интерфейса.
    pub struct UiState {
        form: String,
        path: String,
        state: u8,
        orig: u8,
    }
}

record! {
    /// Переопределение положения.
    pub struct UiPosition {
        form: String,
        path: String,
        x: i32,
        y: i32,
        depth: f64,
        orig_x: i32,
        orig_y: i32,
        orig_depth: f64,
    }
}

record! {
    /// Переопределение размера.
    pub struct UiSize {
        form: String,
        path: String,
        size: [i32; 4],
    }
}

record! {
    /// Звезда.
    pub struct Star {
        id: u32,
        seed: i32,
        rng: u32,
        name: String,
        x: f32,
        y: f32,
        system_radius: u16,
        bg: u8,
        planets: L16<Planet>,
        asteroids: L16<Asteroid>,
        ships: L16<RawShip>,
        items: L16<RawItem>,
        flying: L16<FlyingItem>,
        missiles: L16<Projectile>,
        constellation: u32,
        process: String,
        battle: bool,
        levels: (u8, u8),
        control: [u8; 3],
        faction_name: String,
        safe_radius: f32,
        damage_radius: f32,
        radius: u16,
        graph: String,
        player_battle: bool,
        unk_byte: u8,
        counters: [i32; 6],
        no_dominators: bool,
        dominion: u32,
        map_label: String,
        infos: L16<(String, String, String, String, i32)>,
    }
}

record! {
    /// Астероид.
    pub struct Asteroid {
        id: u32,
        graph: String,
        x: f32,
        y: f32,
        vx: f32,
        vy: f32,
        mass: f32,
        minerals: i32,
    }
}

record! {
    /// Летящий предмет: точка, корабль-источник, признак, предмет.
    pub struct FlyingItem {
        x: f32,
        y: f32,
        source: u32,
        flag: bool,
        item: RawItem,
    }
}

/// Снаряд: внешний вид орудия (у своего орудия мода — ещё имя), затем поля записи.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Projectile {
    pub look: u8,
    /// Имя своего орудия мода — только при виде 68.
    pub look_name: String,
    pub body: ProjectileBody,
}

impl Field for Projectile {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.look.io(io)?;
        if self.look == crate::sav::shot::CUSTOM_WEAPON {
            self.look_name.io(io)?;
        } else if io.reading() {
            self.look_name.clear();
        }
        self.body.io(io)
    }
}

record! {
    /// Поля снаряда после внешнего вида.
    pub struct ProjectileBody {
        id: u32,
        weapon: u32,
        kind: u8,
        tech: u8,
        damage: (i32, i32),
        mm: Module,
        special: Module,
        x: f32,
        y: f32,
        heading: f32,
        turn: f32,
        star: u32,
        owner: u32,
        target: Target,
        shot: u8,
        ticks: i32,
        src_heading: f32,
        speed: f32,
        max_speed: f32,
        prev_target: Target,
        last: (f32, f32, f32),
    }
}

record! {
    /// Ячейка рынка планеты.
    pub struct PlanetMarket {
        count: i32,
        price_state: f32,
        buy: i32,
        sale: i32,
        scarcity_days: u8,
        surplus_days: u8,
    }
}

record! {
    /// Спутник планеты: id, графика, состояние, угол.
    pub struct PlanetSatellite {
        id: u32,
        graph: String,
        state: Blob,
        angle: f32,
    }
}

record! {
    /// Клад планеты: клетка, местность, номер клетки, недоступен, предмет.
    pub struct PlanetFind {
        col: u8,
        row: u8,
        terrain: u8,
        cell: i32,
        blocked: bool,
        item: RawItem,
    }
}

record! {
    /// Планета.
    pub struct Planet {
        id: u32,
        seed: i32,
        rng: u32,
        name: String,
        orbit_angle: f32,
        orbit_radius: f32,
        orbit_speed: f32,
        zero_after_orbit: i32,
        size: i32,
        surface: [i32; 6],
        orbits: u8,
        landed: bool,
        inventions: [u8; 20],
        invention_current: u8,
        invention_points: f32,
        research_ceiling: u8,
        research_step: u8,
        population: u32,
        economy: u8,
        money: u32,
        owner: u8,
        race: u8,
        government: u8,
        market: [PlanetMarket; 8],
        relations: L16<u8>,
        shop: L16<RawItem>,
        garrison: L16<RawShip>,
        home_counters: [u16; 5],
        graph_radius: u16,
        graph: String,
        spin_ms: u16,
        spin_step: i32,
        ring: u8,
        text_quest: i32,
        satellites: L16<PlanetSatellite>,
        finds: L16<PlanetFind>,
        no_landing: bool,
        flags: u8,
        main_pirate: bool,
        faction_name: String,
    }
}
