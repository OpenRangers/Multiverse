//! Что разбор сейва сохраняет: поля, нужные импорту мира, и несколько соседних.
//!
//! Остальное разбор проходит с точными типами и размерами, но не хранит. Чтобы сохранить ещё поле, достаточно
//! добавить его сюда и заменить `skip` на чтение в `walk.rs` / `ship.rs`.

use std::collections::BTreeMap;
use std::ops::Range;

/// Восемь строк заголовка.
#[derive(Clone, Debug, Default)]
pub struct Header {
    /// `RSG`.
    pub signature: String,
    /// Строка версии как есть (`v167`).
    pub version_text: String,
    /// Версия — все цифры строки версии одним числом.
    pub version: u32,
    /// Описание сейва (`TurnSave`).
    pub description: String,
    /// Номер дня из заголовка.
    pub day: i64,
    /// Деньги игрока из заголовка.
    pub money: i64,
    pub player_name: String,
    /// Раса игрока (`Fei`, `PirateClanPeleng`).
    pub race: String,
    /// `EZ`.
    pub end: String,
}

/// Блок превью: где лежит в файле.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    /// Смещение `u32` длины.
    pub len_offset: usize,
    /// Длина блока (0 — превью нет).
    pub len: usize,
}

impl Span {
    /// Байты блока в файле.
    pub fn block(&self) -> Range<usize> {
        let start = self.len_offset + 4;
        start..start + self.len
    }
}

/// Размеры и смещения оболочки файла.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub file_len: usize,
    pub previews: [Span; 2],
    /// Смещение конверта состояния (поле C).
    pub envelope_offset: usize,
    /// CRC-32 расшифрованного, как заявлено в конверте.
    pub crc: u32,
    /// Зерно гаммы.
    pub seed: i32,
    /// Длина шифротекста (= длина расшифрованного блока ZL01).
    pub cipher_len: usize,
    /// Размер состояния, заявленный в заголовке ZL01 (нет ZL01 — `None`).
    pub state_declared: Option<usize>,
    /// Размер состояния.
    pub state_len: usize,
    /// Смещение блока фильма (конец шифротекста).
    pub film_offset: usize,
    /// Длина блока фильма в файле.
    pub film_len: usize,
}

/// Запись фильма: день и длина тела.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilmRecord {
    pub day: i32,
    pub body_len: usize,
}

/// Блок фильма: тело записей не разбирается.
#[derive(Clone, Debug, Default)]
pub struct Film {
    /// Блок начинался с `ZL01`.
    pub zl01: bool,
    /// Размер после распаковки (или как есть).
    pub unpacked_len: usize,
    pub records: Vec<FilmRecord>,
}

/// Смещения разделов в состоянии: начало числа списка или первого поля.
#[derive(Clone, Debug, Default)]
pub struct Sections {
    pub hand: usize,
    pub galaxy: usize,
    pub custom_weapons: usize,
    pub constellations: usize,
    pub stars: usize,
    pub black_holes: usize,
    pub deferred_items: usize,
    pub gates: usize,
    pub planet_ids: usize,
    pub ranger_ids: usize,
    pub temp_shop: usize,
    pub global_vars: usize,
    pub script_templates: usize,
    pub scripts: usize,
    pub groups: usize,
    /// Поле 30 корня.
    pub field30: usize,
    /// Номер дня (поле 35).
    pub day: usize,
    pub done_quests: usize,
    pub news: usize,
    pub protection: usize,
    pub background: usize,
    pub galaxy_events: usize,
    pub ui_overrides: usize,
    pub next_ship_id: usize,
    pub rules: usize,
    pub end: usize,
}

/// Счётчики, которые разбор набирает по ходу.
#[derive(Clone, Debug, Default)]
pub struct Counters {
    pub hull_series: BTreeMap<(i32, u32), usize>,
    pub constellations: usize,
    pub stars: usize,
    pub planets: usize,
    pub asteroids: usize,
    /// Корабли в списках звёзд.
    pub ships_in_stars: usize,
    /// Они же по меткам.
    pub ships_by_label: BTreeMap<u8, usize>,
    /// Корабли в гарнизонах планет.
    pub ships_in_garrisons: usize,
    /// Записи кораблей без метки (служебные станции игроков, дроны в предметах-транклюкаторах).
    pub ships_unlabeled: usize,
    pub rangers: usize,
    /// Предметы в космосе (списки звёзд).
    pub items_in_space: usize,
    pub items_flying: usize,
    pub projectiles: usize,
    /// Все записи предметов в состоянии.
    pub items_total: usize,
    /// Из них с внешним байтом вида.
    pub items_with_kind: usize,
    /// Спутники без байта вида.
    pub satellites_nokind: usize,
    /// Предметы временного магазина — возвращены в магазин места игрока.
    pub temp_shop_items: usize,
    pub black_holes: usize,
    /// Общие переменные верхнего уровня.
    pub global_vars: usize,
    pub script_templates: usize,
    pub scripts: usize,
    pub groups: usize,
    pub news: usize,
    pub galaxy_events: usize,
    pub ui_overrides: usize,
    pub custom_weapons: usize,
    pub protection_len: usize,
    pub background_objects: usize,
}

/// Созвездие (минимум).
#[derive(Clone, Debug, Default)]
pub struct Constellation {
    pub id: u32,
    /// Созвездие видно игроку: от этого зависят новости и события рынка.
    pub visible: bool,
    pub star_ids: Vec<u32>,
    pub neighbor_ids: Vec<u32>,
    /// Центр на карте; контур отрезками и запасной («скрытый») контур; связи звёзд; контур многоугольниками и
    /// запасной. Координаты — единицы галактики.
    pub center: [f32; 2],
    pub edges: Vec<[f32; 4]>,
    pub hidden_edges: Vec<[f32; 4]>,
    pub links: Vec<[f32; 4]>,
    pub polygons: Vec<Vec<[f32; 2]>>,
    pub hidden_polygons: Vec<Vec<[f32; 2]>>,
}

/// Предмет: общая часть и главные подвиды.
#[derive(Clone, Debug, Default)]
pub struct Item {
    /// Мощность передатчика.
    pub transmitter_power: i32,
    /// Вид.
    pub kind: u8,
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub size: i32,
    pub owner: u8,
    pub price: u32,
    /// Своё имя (пусто — нет).
    pub custom_name: String,
    /// Признак уничтожения.
    pub destroy: i32,
    /// Запрет выброса.
    pub no_drop: bool,
    /// Само число запрета 0…255.
    pub no_drop_n: u8,
    /// Количество: у товаров (виды 0–7) и у протоплазмы / счётных предметов (69, 75); у прочих 0.
    pub count: i32,
    /// У товаров — «естественный»; у протоплазмы и счётных предметов (69, 75) — флаг после количества.
    pub flag: bool,
    /// Снаряжение (все виды, кроме товаров 0–7).
    pub equip: Option<Equip>,
    /// Захват (вид 48): сила и дальность.
    pub hook: Option<(u16, u16)>,
    /// Захват (вид 48): наименьшая и наибольшая скорость втягивания.
    pub hook_speed: Option<(f32, f32)>,
    /// Радар (вид 45): дальность.
    pub radar: Option<u16>,
    /// Ремонтный дроид (вид 47): очки ремонта.
    pub droid: Option<u8>,
    /// Сканер (вид 46): мощность.
    pub scanner: Option<u8>,
    /// Генератор защиты (вид 49): коэффициент урона.
    pub defense: Option<f32>,
    pub hull: Option<Hull>,
    pub weapon: Option<Weapon>,
    pub engine: Option<Engine>,
    pub tank: Option<Tank>,
    /// Техника (уровень) у видов 42–68; у прочих 0.
    pub tech: u8,
    /// Имя орудия мода (вид 68).
    pub custom_weapon: Option<String>,
    pub treasure: Option<(u32, String, [String; 2])>,
    /// Зонд (вид 73).
    pub satellite: Option<Satellite>,
    /// Бесполезный предмет: свой текст (пусто — нет) и три числа `Data1…3`; числа — и у своего артефакта
    /// мода (виды 8, 9: `CustomArtData`).
    pub useless_text: String,
    pub useless_data: [i32; 3],
    /// Три строки своего артефакта мода (виды 8, 9; `CustomArtTextData`), пусто — нет.
    pub art_text: [String; 3],
    /// Транклюкатор: запись дрона без метки.
    pub drone: Option<Box<Ship>>,
}

/// Часть транклюкатора: хозяин, приказы и права дрона, размер и системное имя артефакта.
#[derive(Clone, Debug, Default)]
pub struct Trancluc {
    pub master: u32,
    pub follow: bool,
    pub seek: bool,
    pub arrange: bool,
    pub art_size: i32,
    pub art_name: String,
    /// Права сбора: прочее, артефакты, микромодули, оборудование, хлам, товары, счётные.
    pub collect: [bool; 7],
    /// Права хранения.
    pub land: [bool; 2],
    /// Складывать при посадке.
    pub store: bool,
}

/// Ссылка на микромодуль: номер шаблона с 1 и хэш имени шаблона.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Module {
    pub index: i32,
    pub hash: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Equip {
    /// Своя фракция (пусто — нет).
    pub faction: String,
    /// Имя блока конфига (пусто — нет).
    pub config_name: String,
    /// Серия доминаторов (0 Блазер, 1 Келлер, 2 Террон; для не-доминаторского оборудования значение не важно).
    pub dom_series: u8,
    pub installed: bool,
    /// Состояние, % (100 — новый).
    pub condition: f32,
    pub broken: bool,
    pub slot: u8,
    /// Обычный микромодуль, спецмодуль и дополнительные модули с числом.
    pub mm: Option<Module>,
    pub special: Option<Module>,
    pub extra: Vec<(Module, i32)>,
}

/// Двигатель.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Engine {
    pub speed: i32,
    pub jump: u8,
    /// Выход мощности, %.
    pub out: u8,
}

/// Зонд: тип, место, планета, скорости разведки (вода, суша, горы), износ за сутки.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Satellite {
    pub kind: u8,
    pub place: i32,
    pub planet: u32,
    pub speed: [u8; 3],
    pub wear: f32,
}

/// Топливный бак.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tank {
    pub fuel: u16,
    pub cap: u8,
}

/// Корпус.
#[derive(Clone, Debug, Default)]
pub struct Hull {
    pub durability: i32,
    pub tech: u8,
    pub armor: i8,
    pub hull_kind: u8,
    /// Серия (−1 — нет) и контрольная сумма имени серии (CRC-32 имени блока `HullType` в UTF-16LE; при серии −1 — 0).
    pub series: i32,
    pub series_crc: u32,
    /// Построен пиратами.
    pub pirate_built: bool,
    /// Флагман (0 — нет).
    pub flagship: u8,
    /// Импульсные щиты, перехватчики, энергия и наибольшая.
    pub shields: bool,
    pub interceptors: bool,
    pub energy: i32,
    pub energy_max: i32,
    /// Ручная цель, стратегия, число проходов перехватчиков (только при перехватчиках; иначе 0).
    pub icpt: (u32, u8, u8),
}

/// Орудие.
#[derive(Clone, Debug, Default)]
pub struct Weapon {
    pub tech: u8,
    pub range: u16,
    pub dmg_min: i32,
    pub dmg_max: i32,
    /// Боезапас и наибольший боезапас, если у орудия они есть.
    pub ammo: Option<(u32, u32)>,
    /// Цель орудия: вид (0 нет, 1 корабль, 2 предмет, 3 астероид, 4 снаряд) и id.
    pub target: (u8, u32),
}

/// Приказ корабля.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Order {
    pub kind: u8,
    pub state: u32,
    pub obj: u32,
    pub x: f32,
    pub y: f32,
}

/// Задание рейнджера.
#[derive(Clone, Debug, Default)]
pub struct Quest {
    pub kind: u8,
    pub number: u16,
    pub deadline: i32,
    pub reward: i32,
    pub planet: u32,
    pub target: u32,
    pub done: bool,
    pub text: String,
    /// Текст сдачи и особый.
    pub end: String,
    pub special: String,
}

/// Сообщение игрока: ключ, вид, день, текст, «прочитано» (корабли, планеты, звук и своя
/// картинка не читаются).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub key: String,
    pub kind: u8,
    pub day: i32,
    pub text: String,
    pub read: bool,
    /// «Вид звука»: 0 — `Sound.NewMsg`, 1 — `Sound.LiberationSystem`.
    pub sound: u32,
    /// Цели: корабли 1–3 и планеты 1–3, id (0 — нет).
    pub ships: [u32; 3],
    pub planets: [u32; 3],
    /// Своя картинка значка.
    pub pic: String,
}

/// Запись старого списка заданий: планета-заказчик, вид, номер, успех, отказ
/// навсегда и описание при согласии.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OldQuest {
    pub text: String,
    pub planet: u32,
    pub kind: u8,
    pub number: u16,
    pub success: bool,
    pub rejected: bool,
}

/// Товар в трюме: количество, сумма стоимости, куплено, сумма покупки.
pub type CargoSlot = (u32, i32, u32, u32);

/// Запись склада игрока.
#[derive(Clone, Debug)]
pub struct StorageItem {
    /// 0 — планета, иначе станция или корабль.
    pub place_kind: u8,
    pub place: u32,
    pub cell: i32,
    pub item: Item,
}

/// Банк игрока: долг, срок долга (сутки), просрочки, вклад, день вклада, дней вклада, ставка (% годовых).
#[derive(Clone, Copy, Debug, Default)]
pub struct Bank {
    pub debt: i32,
    pub debt_day: i32,
    pub overdue: i32,
    pub deposit: i32,
    pub deposit_day: i32,
    pub deposit_days: i32,
    pub rate: f32,
}

/// Часть корабля-игрока.
#[derive(Clone, Debug, Default)]
pub struct Player {
    /// Особые победы: в гиперпространстве `HK` и чёрной дырой `BK`.
    pub wins: [i32; 2],
    /// Победы над доминаторами по видам 0…7.
    pub dom_wins: [i32; 8],
    /// Пираты-партнёры игрока — id кораблей.
    pub pirate_partners: Vec<u32>,
    /// Опыт по источникам: доминаторы, пираты, прочие, торговля.
    pub exp_src: [i32; 4],
    /// Планетарные бои: записи «карта, 6 показателей, итог, режим, день», побед в боях,
    /// день последнего боя, «отказ от всех боёв».
    pub robots: Vec<[i32; 10]>,
    pub robot_wins: i32,
    pub robot_day: i32,
    pub robot_reject: bool,
    /// Прыжки запрещены скриптом.
    pub no_jump: bool,
    /// Настоящий член клана, независимо от текущего подданства.
    pub true_clan: bool,
    pub storage: Vec<StorageItem>,
    pub bank: Bank,
    /// Полисы: медполис, пиратская лицензия — тики, деньги, ожидание.
    pub policies: [i32; 4],
    /// Звезда перелёта «по очереди», купленного на базе `CB`.
    pub route_star: u32,
    /// Дни услуг станций: сутки последнего заказа проектов бизнес-центра 0…10 и военной операции.
    pub service_days: [i32; 12],
    /// Источники эффектов здоровья 1…24 (имя планеты, станции или звезды), иммунитет 0…100, счётчики болезней и
    /// стимуляторов.
    pub sources: Vec<String>,
    pub immunity: u8,
    /// Программы-награды военной базы: запас по номерам программ 0…11, день последней
    /// выдачи, масса убитых доминаторов.
    pub prog_rewards: [i32; 12],
    pub prog_day: i32,
    pub dom_mass: i32,
    pub ill_count: u16,
    pub stim_count: u16,
    /// Запреты: в тюрьме, разговор закрыт, скан
    /// закрыт.
    pub in_prison: bool,
    pub talk_closed: bool,
    pub scan_closed: bool,
    /// Логика хамелеона по сериям 0…2.
    pub chameleon_logic: [u8; 3],
    /// Счётчик отсидок (третий `u16` «счётчиков», статистика достижений).
    pub prison_stays: u16,
    /// Остаток «счётчиков»: разведано клеток, смен гражданства, смен стороны.
    pub cells: i32,
    pub nation_changes: u16,
    pub side_changes: u16,
    /// Зонды игрока на орбитах.
    pub satellites: Vec<Item>,
    pub station_mode: u8,
    pub station_place: Option<(u32, u32)>,
    pub station_text: String,
    /// Журнал: день и текст.
    pub journal: Vec<(i32, String)>,
    pub news: Vec<(u32, u8, u32, String)>,
    /// Полученные достижения — ключи.
    pub achievements: Vec<String>,
    pub ach_stats: ([u32; 4], u8, [u32; 6]),
    /// Выбранная конфигурация снаряжения.
    pub config_selected: u8,
    /// Конфигурации: оборудование и артефакты по id предметов.
    pub configs: Vec<(Vec<u32>, Vec<u32>)>,
    /// Служебная станция игрока (запись без метки).
    pub service_station: Option<Box<Ship>>,
}

/// Запись рынка планеты или станции. У станции остатков событий нет (нули).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MarketSlot {
    pub count: i32,
    /// Состояние цены («истинная» цена с дробной частью).
    pub price_state: f32,
    /// Цена покупки кораблём у планеты.
    pub buy: i32,
    /// Базовая цена продажи кораблём планете (до бонуса навыка торговли).
    pub sale: i32,
    /// Остаток дней дефицита и избытка.
    pub scarcity_days: u8,
    pub surplus_days: u8,
}

/// Станция.
#[derive(Clone, Debug, Default)]
pub struct Station {
    pub shop: Vec<Item>,
    /// Рынок: 8 товаров в порядке видов 0–7.
    pub market: [MarketSlot; 8],
    /// Возраст переезда.
    pub age: i32,
    /// «Лететь к звезде»: звезда и день вылета.
    pub fly_to: (u32, i32),
    /// Предложение зонда станции.
    pub probe: Option<Item>,
    /// Флаг «спецуслуга» — действует особая услуга станции.
    pub special: bool,
    /// Флаг «спонсирована» — модернизация оплачена.
    pub sponsored: bool,
    /// Запрет стыковки скриптом.
    pub no_landing: bool,
    /// Режим обновления магазина: 0 обычный, 1 выключен, 2 только снаряжение, 3 только товары.
    pub shop_mode: u8,
}

/// Корабль. Все виды — одна структура; часть полей зависит от метки.
#[derive(Clone, Debug, Default)]
pub struct Ship {
    /// Метка в списке; `None` — запись без метки (служебная станция игрока, дрон в предмете).
    pub label: Option<u8>,
    pub id: u32,
    pub name: String,
    /// Вид внутри общей части.
    pub kind: u8,
    pub owner: u8,
    pub x: f32,
    pub y: f32,
    pub from_star: u32,
    /// Планета, на которой стоит (0 — в космосе).
    pub planet: u32,
    pub docked_to: u32,
    pub home_planet: u32,
    pub cargo: [CargoSlot; 8],
    pub money: u32,
    pub birth_day: u32,
    /// Лицо пилота; −1 — нет.
    pub face: i32,
    pub pilot_race: u8,
    /// Ключ своего названия типа, обычно пусто.
    pub type_key: String,
    pub equipment: Vec<Item>,
    pub artifacts: Vec<Item>,
    pub drop: Vec<Item>,
    /// Зерно корабля.
    pub seed: u32,
    /// Бонусы корабля: вид, значение.
    pub bonuses: Vec<(u8, i32)>,
    /// Боевые состояния: вид, сила, id источника.
    pub effects: Vec<(u8, f32, u32)>,
    /// Свои справки: вид, описание, три числа, три строки.
    pub infos: Vec<(String, String, [i32; 3], [String; 3])>,
    /// Форсаж включён.
    pub afterburner: bool,
    /// Приказ абсолютный.
    pub order_absolute: bool,
    /// Радиус столкновения.
    pub collision_radius: f32,
    /// К уничтожению.
    pub to_destroy: bool,
    /// Прогресс болезней (1–12) и стимуляторов (13–24).
    pub health: [f32; 24],
    /// День начала, день конца и применений тех же записей; облучение — прогресс и те же три числа.
    pub health_days: [[i32; 3]; 24],
    pub radiation: (f32, [i32; 3]),
    /// Знание техники.
    pub tech_knowledge: u8,
    pub enemy: u32,
    pub course: f32,
    pub order: Order,
    pub graph: String,
    /// Прозрачность.
    pub alpha: u8,
    pub hyper: bool,
    /// Хамелеон игрока включён, его серия и вид.
    pub chameleon: bool,
    pub chameleon_series: u8,
    pub chameleon_kind: u8,
    /// Хамелеон по сериям 0…2: раскрыта, заряды.
    pub chameleon_revealed: [bool; 3],
    pub chameleon_charges: [i32; 3],
    /// Скриптовый хамелеон.
    pub script_chameleon: bool,
    /// Доминатор (метка 0): вид 0–7 и серия.
    pub dominator: Option<(u8, u8)>,
    /// Вид пирата.
    pub pirate_kind: u8,
    /// Вид транспорта / военного.
    pub sub_kind: u8,
    pub skills: [u8; 6],
    /// Состояние ГПСЧ корабля.
    pub rng: u32,
    /// Перемирие с, напарник и дни напарничества.
    pub truce: u32,
    pub partner: u32,
    pub partner_days: u32,
    /// Что подобрать, недавно выброшенные.
    pub pickups: Vec<u32>,
    pub dropped: Vec<u32>,
    /// Запас узлов.
    pub nodes: u16,
    /// Опыт и свободный («новый») опыт.
    pub exp: u32,
    pub free_exp: u32,
    /// Звание 0…7 и его очки, пиратское звание и пиратские очки «обычного» корабля.
    pub rank: u8,
    pub rank_points: u16,
    pub pirate_rank: u8,
    pub pirate_points: u32,
    /// Последний день требования к игроку.
    pub tribute_day: i32,
    /// Похищен кланом, дней в доке подряд, абсолютный приказ скрипта.
    pub kidnapped: bool,
    pub days_docked: i32,
    pub script_absolute: u8,
    /// Дней без игрока, номер точки маршрута группы, последний обработанный день.
    pub no_player_days: u16,
    pub group_step: u16,
    pub last_day: i32,
    /// Последняя планета посадки.
    pub last_planet: u32,
    /// Счётчики побед: всего, пиратов, доминаторов, освобождённых систем, мирных, военных, рейнджеров.
    pub wins: [i32; 7],
    /// Победы в текущей системе: над доминаторами, пиратами, «обычными», своими.
    pub system_wins: [u16; 4],
    /// Награды (поле 44, номера 0…47 по порядку получения) и число видимых.
    pub rewards: Vec<u8>,
    pub rewards_visible: i32,
    /// «Торговля»: баланс потерь, торговый опыт, доход с контрабанды.
    pub trade: [i32; 3],
    /// Церемония освобождения: планета (0 — нет) и вклад.
    pub ceremony_planet: u32,
    pub ceremony_stake: i32,
    /// Срок тюрьмы рейнджера или пирата.
    pub prison: u32,
    /// Последняя станция рейнджера.
    pub last_station: u32,
    /// Базовые узлы рейнджера — нод-счёт в центрах рейнджеров.
    pub base_nodes: i32,
    /// Запас программ 0…11: 5 интерком, 6 аварийный сигнал, 7 W-кодер, 8 Гатрикс, 9 шоккер, 10 абсолютное оружие,
    /// 11 системное отключение.
    pub programs: [i32; 12],
    /// Рейнджер «вне рейтинга»: в число подходящих рейнджеров проверки появления не входит.
    pub unrated: bool,
    /// Карьеры рейнджера: статус и продвижение по трём, предпочтение, агрессия.
    pub career: [u8; 3],
    pub advance: [u8; 3],
    /// Ожидающая активность карьер.
    pub activity: [u8; 3],
    pub preference: u8,
    pub aggression: u8,
    /// Давление набега пирата.
    pub pressure: f32,
    /// День и номер программы доминатора.
    pub dom_program: (i32, u8),
    pub smooth_speed: i32,
    pub enemy_speed: i32,
    /// Отношения к рейнджерам: по месту рейнджера в списке `Galaxy::ranger_ids`.
    pub relations: Vec<u8>,
    /// Положение: 0 доминатор … 9 особый.
    pub standing: u8,
    /// Запрет выброса имущества и действующий договор с игроком.
    pub no_drop: bool,
    pub cargo_pact: bool,
    /// Ограничение цели и «без разговора» (третий).
    pub target_limit: u8,
    pub no_talk: bool,
    /// Запрет сканировать этот корабль (четвёртый байт флагов).
    pub no_scan: bool,
    /// Попаданий «царапиной»: попадания игрока уроном ровно 1 по этому кораблю.
    pub scratches: u16,
    /// Поле 62: перехватчики на этом корабле — заходов осталось и источник.
    pub swarm: (i32, u32),
    /// Сглаженная оценка богатства.
    pub wealth: i32,
    pub smooth_eff: f32,
    pub money_share: f32,
    pub free_share: f32,
    pub price_sens: f32,
    /// Задания рейнджера (метки 1, 255).
    pub quests: Vec<Quest>,
    pub station: Option<Station>,
    pub player: Option<Player>,
    /// Транклюкатор.
    pub trancluc: Option<Trancluc>,
}

impl Ship {
    pub fn is_player(&self) -> bool {
        self.label == Some(255)
    }
}

/// Планета.
#[derive(Clone, Debug, Default)]
pub struct Planet {
    pub id: u32,
    pub seed: i32,
    pub rng: u32,
    pub name: String,
    pub orbit_angle: f32,
    pub orbit_radius: f32,
    pub orbit_speed: f32,
    pub size: i32,
    /// Клеток: вода, разведано воды, суша, разведано суши, горы, разведано гор.
    pub surface: [i32; 6],
    /// Уровни 20 изобретений, текущее изобретение, его очки, потолок исследования и его шаг.
    pub inventions: [u8; 20],
    pub invention_current: u8,
    pub invention_points: f32,
    pub research_ceiling: u8,
    pub research_step: u8,
    pub population: u32,
    pub economy: u8,
    pub money: u32,
    pub owner: u8,
    pub race: u8,
    pub government: u8,
    /// Рынок: 8 товаров в порядке видов 0–7.
    pub market: [MarketSlot; 8],
    pub relations: usize,
    /// Отношения планеты к рейнджерам (по месту в `Galaxy::ranger_ids`).
    pub relation_list: Vec<u8>,
    pub shop: Vec<Item>,
    pub garrison: Vec<Ship>,
    pub home_counters: [u16; 5],
    /// Радиус графики (`size` импорта).
    pub graph_radius: u16,
    pub graph: String,
    pub spin_ms: u16,
    pub spin_step: i32,
    pub ring: u8,
    pub text_quest: i32,
    pub satellites: Vec<PlanetSatellite>,
    pub hoards: usize,
    /// Число орбит зонда 1…5.
    pub orbits: u8,
    /// «Игрок садился».
    pub landed: bool,
    /// Находки на поверхности.
    pub finds: Vec<PlanetFind>,
    /// Посадка запрещена.
    pub no_landing: bool,
    /// Флаги: биты 0–1 режим обновления магазина, бит 2 не порождать корабли, бит 3 без случайных событий.
    pub flags: u8,
    /// «Главная пиратская».
    pub main_pirate: bool,
    /// Своя (скриптовая) фракция планеты непуста.
    pub faction: bool,
    /// Имя своей фракции планеты (пусто — нет).
    pub faction_name: String,
}

/// Находка на поверхности планеты: столбец 0…13, строка 0…6, вид клетки 0…2 (вода, суша,
/// горы), номер клетки вида (с 1), «недоступна», предмет.
#[derive(Clone, Debug, Default)]
pub struct PlanetFind {
    pub col: u8,
    pub row: u8,
    pub terrain: u8,
    pub cell: i32,
    pub blocked: bool,
    pub item: Item,
}

/// Луна планеты.
#[derive(Clone, Debug, Default)]
pub struct PlanetSatellite {
    pub id: u32,
    pub graph: String,
    pub state: Vec<u8>,
    pub state_len: usize,
    pub angle: f32,
}

/// Астероид. Координаты — «физические» (точка в системе = физическая × 6·10⁻⁹).
#[derive(Clone, Debug, Default)]
pub struct Asteroid {
    pub id: u32,
    pub graph: String,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub mass: f32,
    pub minerals: i32,
}

/// Летящий предмет звезды: выброшенный, ещё не лёгший.
#[derive(Clone, Debug, Default)]
pub struct FlyingItem {
    /// Точка назначения.
    pub x: f32,
    pub y: f32,
    /// Корабль-источник.
    pub source: u32,
    pub flag: bool,
    pub item: Item,
}

/// Снаряд звезды — ракета или торпеда.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Projectile {
    pub id: u32,
    /// Номер предмета-орудия, которым выпущен.
    pub weapon: u32,
    /// Вид орудия (53, 64, 67; 68 — своё орудие мода) и его уровень техники.
    pub kind: u8,
    pub tech: u8,
    /// Имя описания своего орудия (вид 68), у прочих пусто.
    pub name: String,
    /// Урон мин., макс., запомненный при пуске.
    pub damage: (i32, i32),
    /// Микромодуль и спецмодуль снаряда (`EqModule` / `EqSpecial` работают и для ракеты в полёте).
    pub mm: Option<Module>,
    pub special: Option<Module>,
    pub x: f32,
    pub y: f32,
    /// Курс (градусы) и «поворот» (знак ±1).
    pub heading: f32,
    pub turn: f32,
    /// Пустивший корабль (0 — нет).
    pub owner: u32,
    /// Цель и прежняя цель — ссылки с видом.
    pub target: (u8, u32),
    pub prev_target: (u8, u32),
    /// Номер выстрела в залпе.
    pub shot: u8,
    /// Тиков полёта.
    pub ticks: i32,
    /// Курс источника, скорость, наибольшая скорость.
    pub src_heading: f32,
    pub speed: f32,
    pub max_speed: f32,
    /// Последняя точка цели и квадрат расстояния до неё.
    pub last: (f32, f32, f32),
}

/// Звезда.
#[derive(Clone, Debug, Default)]
pub struct Star {
    pub id: u32,
    pub seed: i32,
    pub rng: u32,
    pub name: String,
    pub x: f32,
    pub y: f32,
    /// «Радиус системы 1».
    pub system_radius: u16,
    pub bg: u8,
    pub planets: Vec<Planet>,
    pub asteroids: Vec<Asteroid>,
    pub ships: Vec<Ship>,
    pub items: Vec<Item>,
    /// Летящие предметы.
    pub flying: Vec<FlyingItem>,
    /// Снаряды.
    pub missiles: Vec<Projectile>,
    pub constellation: u32,
    pub process: String,
    pub levels: (u8, u8),
    /// Текущая сторона, прежняя сторона, серия доминаторов.
    pub control: [u8; 3],
    pub safe_radius: f32,
    pub damage_radius: f32,
    /// «Радиус звезды 2» — `radius` импорта.
    pub radius: u16,
    pub graph: String,
    pub counters: [i32; 6],
    pub dominion: u32,
    /// В звезде идёт бой.
    pub battle: bool,
    /// Своя (скриптовая) фракция звезды непуста.
    pub faction: bool,
    /// Имя своей фракции звезды (пусто — нет).
    pub faction_name: String,
    /// Справки звезды: имя, значок, текст, ключ, место.
    pub custom_infos: Vec<(String, String, String, String, i32)>,
    /// Подпись на карте галактики.
    pub map_label: String,
    /// Доминаторы не приходят.
    pub no_dominators: bool,
}

/// Камера экрана системы из пролога состояния.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Camera {
    pub x: i32,
    pub y: i32,
    /// Байт 2 флагов: камера следует за кораблём во время плёнки дня.
    pub follow: bool,
    /// Байт 0 флагов: панель оружия экрана системы выдвинута.
    pub panel: bool,
}

/// Сохранённый фоновой образ космоса.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpaceImage {
    /// Номер шаблона — порядок параметра в блоке `Data.SpaceImg` (`Main.dat`).
    pub template: i32,
    /// Центр орбиты (x, y, z).
    pub center: [f32; 3],
    /// Точка (x, y, глубина).
    pub point: [f32; 3],
    /// Шаг орбиты, градусов за 10 мс реального времени.
    pub step: f32,
    /// Кадр (берётся по модулю числа кадров последовательности 0).
    pub frame: i32,
}

/// Ворота гиперперехода: точка, байт угла (без сдвига картинки), сторона, надпись.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gate {
    pub x: f32,
    pub y: f32,
    pub angle: u8,
    pub side: u16,
    pub text: String,
}

/// Чёрная дыра: две точки в двух звёздах.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlackHole {
    pub id: u32,
    pub star1: u32,
    pub x1: f32,
    pub y1: f32,
    pub star2: u32,
    pub x2: f32,
    pub y2: f32,
    /// День появления; закрывается через 200 дней.
    pub day: i32,
    pub kind: i32,
    /// Графика и имя карты боя аркады.
    pub graph: String,
    pub map: String,
}

/// Точка маршрута группы.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RoutePoint {
    pub kind: u8,
    pub obj: u32,
    pub x: f32,
    pub y: f32,
    pub wait_mode: u8,
    pub wait_day: i32,
}

/// Группа военной операции.
#[derive(Clone, Debug, Default)]
pub struct Group {
    pub day: u16,
    pub seed: u32,
    pub rng: u32,
    pub ships: Vec<u32>,
    pub route: Vec<RoutePoint>,
}

/// Привязка корабля к скрипту: файл скрипта (`Script.MS_Begin`), группа, номер состояния
/// (−1 — нет).
#[derive(Clone, Debug, Default)]
pub struct ScriptShip {
    pub script: String,
    pub group: i32,
    pub ship: u32,
    pub state: i32,
}

/// Звезда скрипта: файл скрипта (`Script.MS_Begin`), имя звезды в скрипте, id звезды галактики.
#[derive(Clone, Debug, Default)]
pub struct ScriptStar {
    pub script: String,
    pub name: String,
    pub star: u32,
}

/// Событие галактики: вид, день, числовые и текстовые данные.
#[derive(Clone, Debug, Default)]
pub struct GalaxyEvent {
    pub kind: String,
    pub day: i32,
    pub data: Vec<i32>,
    pub texts: Vec<String>,
}

/// Корень галактики.
/// Описание орудия в корне сейва.
#[derive(Clone, Debug)]
pub struct CustomWeapon {
    pub name: String,
    pub tech: u8,
    pub invention: u8,
    pub k_cost: f32,
    pub dmg_min: i32,
    pub dmg_max: i32,
    pub avg_size: i32,
    pub avg_range: i32,
    pub shot_speed: i32,
    pub missile_range: i32,
    pub missile_vmax: i32,
    pub missile_vmin: i32,
    pub missile_hit: u8,
    pub flags: u32,
    pub shot_kind: u8,
    pub shots: u8,
    pub attacks: u8,
    pub radius2: f32,
    pub drop: f32,
    pub levels: [f32; 8],
    pub graphics: [String; 3],
    pub palette: i32,
    pub availability: u8,
    pub planet_kind: u8,
}

/// Исходные значения формы из импортированной записи.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OriginalUi {
    pub state: Vec<(String, String, u8)>,
    pub text: Vec<(String, String, String)>,
    pub image: Vec<(String, String, String)>,
    pub pos: Vec<(String, String, (i32, i32, f64))>,
    pub size: Vec<(String, String, [i32; 2])>,
}

/// Переопределения элементов интерфейса. Положение хранится как сдвиг.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiLists {
    pub original: OriginalUi,
    pub state: Vec<(String, String, i32)>,
    pub text: Vec<(String, String, String)>,
    pub image: Vec<(String, String, String)>,
    /// Сдвиг от исходных точки и глубины: в сейве — итог и исходное.
    pub pos: Vec<(String, String, [i32; 3])>,
    pub size: Vec<(String, String, [i32; 2])>,
}

#[derive(Clone, Debug, Default)]
pub struct Galaxy {
    /// Переопределения окон, поставленные скриптами модов.
    pub ui: UiLists,
    /// Сутки без требования и без сообщения корабля.
    pub msg_counters: (u32, u32),
    pub custom_weapons: Vec<CustomWeapon>,
    /// Включённые моды через «, ».
    pub mods: String,
    pub seed: i32,
    pub rng: u32,
    pub avg_capital: i32,
    pub max_capital: i32,
    pub saves: i32,
    pub loads: i32,
    pub constellations: Vec<Constellation>,
    pub stars: Vec<Star>,
    /// Чёрные дыры (поле 17).
    pub black_holes: Vec<BlackHole>,
    /// Корабли в переходе (поле 53).
    pub in_transit: Vec<u32>,
    /// Корабли военных операций (группы, поле 29): id кораблей каждой группы.
    pub groups: Vec<Vec<u32>>,
    /// Те же группы с зерном, ГПСЧ и маршрутом.
    pub group_list: Vec<Group>,
    /// Корабли скриптов по порядку скриптов и их списков.
    pub script_ships: Vec<ScriptShip>,
    /// Звёзды скриптов: файл скрипта, имя звезды в скрипте, id звезды галактики.
    pub script_stars: Vec<ScriptStar>,
    /// Состояние скриптов целиком: общие переменные, шаблоны, запущенные скрипты.
    pub scripts: mv_script::state::ScriptsState,
    /// Уровни сложности (поле 36) и итоги войны (поле 48).
    pub difficulty: [u8; 8],
    pub war: [i32; 3],
    /// Свои правила партии, 44 байта.
    pub rules: Vec<u8>,
    /// Порядок планет галактики.
    pub planet_ids: Vec<u32>,
    /// Рейнджеры-NPC и игроки.
    pub ranger_ids: Vec<u32>,
    pub keller_star: u32,
    /// Состояние миссии Келлера (поле 24).
    pub keller_state: i32,
    /// Квоты появления рейнджеров по расам (поле 22).
    pub ranger_quotas: [i32; 5],
    /// Исследования доминаторов по сериям: прогресс и материал (поле 46).
    pub research: [(f32, u32); 3],
    /// Ходы боссов и итогов (поле 54): 5 × i32, 2 × u32, 7 × i32.
    pub boss_turns: [i64; 14],
    /// День следующего спецкорабля (поле 58).
    pub next_special_day: i32,
    /// Вид эффекта прыжка игрока.
    pub jump_effect: u8,
    /// «Железная воля».
    pub iron_will: bool,
    /// Маска показанных подсказок игрока.
    pub tips: u32,
    /// Порядок ячеек полосы трюма: вид (0 пусто, 1 товар, 2 снаряжение, 3 артефакт), номер товара,
    /// номер предмета.
    pub hold: Vec<(u8, u8, u32)>,
    /// Режимы-читы партии (поле 56, 6 байт по порядку): уровень доминаторов 0…3, бессмертная техника, патроны, бог,
    /// сверхсканер, стазис.
    pub cheat_modes: [u8; 6],
    /// События галактики (поле 59).
    pub events: Vec<GalaxyEvent>,
    /// Отложенные предметы (поле 18): имя и предмет.
    pub vault: Vec<(String, Item)>,
    /// Виды новостей галактики (поле 44) по порядку списка.
    pub news: Vec<u8>,
    /// Дни тех же записей новостей.
    pub news_days: Vec<u32>,
    /// Номера и тексты тех же записей и счётчик номеров (поле 57).
    pub news_ids: Vec<u32>,
    pub news_texts: Vec<String>,
    pub next_news_id: u32,
    /// Номер дня.
    pub day: u32,
    /// Корабль локального игрока.
    pub player_ship: u32,
    /// Ожидающая цель «следовать» игрока; 0 — нет.
    pub player_follow: u32,
    /// Камера экрана системы и флаг «следовать» из пролога.
    pub camera: Camera,
    /// Какой экран открыть после загрузки игры.
    pub return_screen: i32,
    /// Сообщения игрока из пролога: ключ, вид, день, текст, «прочитано».
    pub messages: Vec<Message>,
    /// Сохранённые фоновые образы космоса — один список на галактику.
    pub space_images: Vec<SpaceImage>,
    /// Ворота гиперперехода звезды игрока.
    pub gates: Vec<Gate>,
    /// Корабли Блазера, Келлера, Террона.
    pub bosses: [u32; 3],
    pub player_star: u32,
    /// Звезда цели «сборщика» (поле 41): куда при создании галактики поставлен Террон (`PIECECREATOR`).
    pub piece_star: u32,
    /// Выдающиеся рейнджеры по трём карьерам.
    pub outstanding: [u32; 3],
    /// Старый список заданий (поле 43 корня): выполненные, проваленные и отвергнутые навсегда.
    pub old_quests: Vec<OldQuest>,
    /// Пиратов из рас, пиратов клана, транспортов (поля 32–34).
    pub pirate_counts: (u16, u16, u16),
    pub next_ship_id: u32,
    pub next_item_id: u32,
    pub machine_hash: u32,
    /// Поля защиты корня: два признака, очки читов,
    /// четыре значения защиты (третье — код ошибки целостности), «тонкая настройка применена».
    pub protect_flags: [bool; 2],
    pub cheat_points: i32,
    pub protect_values: [i32; 4],
    pub fine_tune: bool,
    /// Имя из дампа правок (поле 65), как в сейве — закодированное: настоящее — 1-й, 3-й, 5-й… знаки.
    pub dump_name: String,
    /// «День звезды игрока подготовлен» (пролог, байт 7 флагов): решения ИИ кораблей звезды игрока на этот день уже в
    /// сейве.
    pub day_prepared: bool,
    /// Средняя и наибольшая сила рейнджеров (поля 6, 7 корня).
    pub avg_strength: f32,
    pub max_strength: f32,
}
