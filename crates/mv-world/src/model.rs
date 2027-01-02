//! Сущности мира П0.

use crate::aidata::{AiPlanet, AiShip, AiStar, AiWorld};
use crate::asteroid::Asteroid;
use crate::look::{ShipLook, SpaceItem};
use mv_core::Rng;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub type StarId = u32;
pub type PlanetId = u32;
pub type ShipId = u32;
pub type PlayerId = u32;
/// Где стоит корабль: планета, станция.
pub type StandPlace = (Option<PlanetId>, Option<ShipId>);

/// Дальность прыжка в единицах карты галактики у корабля без снаряжения (у остальных — двигатель и бонусы).
pub const JUMP_RANGE: f64 = 25.0;

fn default_safe_radius() -> f64 {
    250.0
}

fn default_sys_radius() -> f64 {
    200.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Star {
    pub id: StarId,
    pub name: String,
    /// Положение на карте галактики.
    pub x: f64,
    pub y: f64,
    /// Картинка звезды (`Star.03`).
    pub graph: String,
    /// Номер фона системы.
    pub bg: i32,
    /// Зерно звезды.
    #[serde(default)]
    pub seed: i32,
    /// Состояние генератора звезды: им возрождаются астероиды.
    #[serde(default)]
    pub rng: u32,
    /// Безопасный радиус вокруг звезды.
    #[serde(default = "default_safe_radius")]
    pub safe_radius: f64,
    /// Радиус системы (для размера карты, если планет нет).
    #[serde(default = "default_sys_radius")]
    pub sys_radius: f64,
    /// Радиус урона от жара звезды (в движении не участвует).
    #[serde(default)]
    pub damage_radius: f64,
    pub planets: Vec<PlanetId>,
    /// Астероиды системы по возрастанию ID.
    pub asteroids: Vec<Asteroid>,
    /// Предметы в космосе по возрастанию ID.
    pub items: Vec<SpaceItem>,
    /// Снаряды звезды в порядке её списка.
    #[serde(default)]
    pub missiles: Vec<crate::missile::Missile>,
    /// Поля решений ИИ (схема 4).
    #[serde(default)]
    pub ai: AiStar,
    /// Первый из шести счётчиков звезды: дни без игрока; 0 — игрок в звезде.
    #[serde(default)]
    pub days_without_player: i32,
    /// Второй счётчик звезды: дни без порождения корабля на её планетах: +1 в
    /// начале суток звезды, 0 — при любом порождении.
    #[serde(default)]
    pub days_without_birth: i32,
    /// Уровень присутствия игрока 0…90 — шестой счётчик звезды: +1 у звезды любого игрока партии,
    /// −1 у прочих; по нему отменяются набеги пиратов и вторжения доминаторов.
    #[serde(default)]
    pub presence: i32,
    #[serde(skip)]
    pub map_kept: Option<f64>,
}

/// Запись рынка планеты или станции. У станции остатков событий нет (нули).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MarketSlot {
    /// Сколько единиц лежит на планете.
    pub count: i32,
    /// Состояние цены — «истинная» цена с дробной частью (`f32`, как в сейве).
    pub price_state: f32,
    /// Цена, по которой корабль покупает у планеты.
    pub buy: i32,
    /// Базовая цена, по которой планета берёт товар у корабля (до бонуса навыка торговли).
    pub sale: i32,
    /// Остаток дней дефицита и избытка (0 — события нет).
    pub scarcity_days: u8,
    pub surplus_days: u8,
}

/// Экономика планеты. Зерно и состояние ГПСЧ
/// планеты — `Planet::seed` и `AiPlanet::rng`; флаги и «главная пиратская» — `AiPlanet`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanetEcon {
    /// Тип экономики: 0 аграрная, 1 смешанная, 2 промышленная.
    pub economy: u8,
    /// Правительство: 0 анархия, 1 диктатура, 2 монархия, 3 республика, 4 демократия.
    pub government: u8,
    pub population: u32,
    pub money: u32,
    /// Рынок: 8 товаров в порядке видов 0–7 (еда, медикаменты, техника, роскошь, минералы, алкоголь, оружие, наркотики).
    pub market: [MarketSlot; 8],
    /// Уровни 20 изобретений (1…8), текущее изобретение, его очки (0…100), потолок исследования и его шаг.
    pub inventions: [u8; 20],
    pub invention_current: u8,
    pub invention_points: f32,
    pub research_ceiling: u8,
    pub research_step: u8,
}

/// Предмет (не товар) на складе игрока: снаряжение, корпус, артефакт. Корпус, купленный
/// при достаточных деньгах, ложится сюда.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredItem {
    /// Позиция в общем списке товаров и предметов склада.
    #[serde(default)]
    pub order: u64,
    /// Корабль игрока, чей это склад.
    pub ship: ShipId,
    /// Где: 0 — планета, иначе станция или корабль.
    pub place_kind: u8,
    pub place: u32,
    pub cell: i32,
    pub item: GearItem,
}

/// Товар на складе игрока: нужен суточному шагу рынка.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredGoods {
    /// Позиция в общем списке товаров и предметов склада.
    #[serde(default)]
    pub order: u64,
    /// Корабль игрока, чей это склад.
    pub ship: ShipId,
    /// Где: 0 — планета, иначе станция или корабль.
    pub place_kind: u8,
    pub place: u32,
    pub cell: i32,
    /// Вид товара 0–7 и количество.
    pub kind: u8,
    pub count: i32,
    /// Цена записи — столбец «Стоимость» склада.
    #[serde(default)]
    pub price: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub id: u32,
}

fn is_zero_u32(x: &u32) -> bool {
    *x == 0
}

impl StoredGoods {
    /// Он же предметом, как у `CreateGoods`.
    pub(crate) fn item(&self) -> GearItem {
        GearItem {
            id: self.id,
            kind: self.kind,
            size: self.count,
            count: self.count,
            price: i32::try_from(self.price).unwrap_or(i32::MAX),
            owner: 6,
            condition: 100.0,
            ..GearItem::default()
        }
    }
}

/// Находка на поверхности планеты: столбец 0…13, строка 0…6, вид клетки 0…2 (вода, суша,
/// горы), номер клетки вида `k` (с 1), «недоступна», предмет (у товара количество — в «размере»). Открыта, если
/// исследовано клеток её вида ≥ `k` и она доступна.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanetFind {
    pub col: u8,
    pub row: u8,
    pub terrain: u8,
    pub cell: i32,
    #[serde(default)]
    pub blocked: bool,
    pub item: GearItem,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Planet {
    pub id: PlanetId,
    pub star: StarId,
    pub name: String,
    pub orbit_r: f64,
    /// Угол на орбите в начале текущего дня, градусы.
    pub orbit_angle: f64,
    /// Сдвиг угла за день, градусы.
    pub orbit_speed: f64,
    /// Радиус картинки (60..100).
    pub size: i32,
    pub graph: String,
    pub race: i32,
    pub owner: i32,
    /// Вращение картинки: период шага, мс, и шаг в столбцах карты; вид колец (0 — нет).
    pub spin_ms: i32,
    pub spin_step: i32,
    pub ring: i32,
    /// Зерно планеты.
    #[serde(default)]
    pub seed: i32,
    /// Радиус графики: от него зависят кольцо и диск посадки (`size` слепка, поле «радиус графики»).
    #[serde(default)]
    pub graph_radius: i32,
    /// Посадка запрещена.
    #[serde(default)]
    pub no_landing: bool,
    /// Клетки поверхности: воды, разведано воды, суши, разведано суши, гор, разведано гор.
    #[serde(default)]
    pub surface: [i32; 6],
    /// Число орбит зонда 1…5.
    #[serde(default)]
    pub orbits: u8,
    /// Число спутников: у новой планеты за этой спутников нет.
    #[serde(default)]
    pub sats: u8,
    /// Спутники для показа: графика, состояние орбиты, угол. Старые партии хранят только число.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moons: Vec<(String, Vec<u8>, f32)>,
    /// Находки на поверхности, по номеру клетки по возрастанию.
    #[serde(default)]
    pub finds: Vec<PlanetFind>,
    /// Поля решений ИИ (схема 4).
    #[serde(default)]
    pub ai: AiPlanet,
    /// Экономика (схема 7).
    #[serde(default)]
    pub econ: PlanetEcon,
    /// Магазин: предметы на продажу.
    #[serde(default)]
    pub shop: Vec<GearItem>,
}

impl Planet {
    pub fn has_market(&self) -> bool {
        matches!(self.owner, 0..=4 | 7)
    }

    pub fn pos_at(&self, t: f64) -> (f64, f64) {
        let a = (self.orbit_angle + self.orbit_speed * t).to_radians();
        (self.orbit_r * a.sin(), -self.orbit_r * a.cos())
    }
}

/// Вид приказа.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderKind {
    /// Нет приказа: корабль стоит.
    #[default]
    None,
    /// Лететь в точку.
    Fly,
    /// Сесть на планету (объект — id планеты) или причалить к станции (старший бит объекта + id).
    Land,
    /// Прыжок к звезде (объект — id звезды).
    Jump,
    /// Прыжок через чёрную дыру (объект — id дыры).
    Hole,
    /// Взлёт: точка приказа и курс уже вычислены.
    TakeOff,
    /// Следовать за кораблём (объект — id корабля).
    Follow,
    /// Телепорт к звезде.
    Teleport,
}

impl OrderKind {
    pub fn from_code(c: u64) -> OrderKind {
        match c {
            1 => OrderKind::Fly,
            2 => OrderKind::Land,
            3 => OrderKind::Jump,
            4 => OrderKind::Hole,
            5 => OrderKind::TakeOff,
            6 => OrderKind::Follow,
            7 => OrderKind::Teleport,
            _ => OrderKind::None,
        }
    }

    pub fn code(self) -> u8 {
        match self {
            OrderKind::None => 0,
            OrderKind::Fly => 1,
            OrderKind::Land => 2,
            OrderKind::Jump => 3,
            OrderKind::Hole => 4,
            OrderKind::TakeOff => 5,
            OrderKind::Follow => 6,
            OrderKind::Teleport => 7,
        }
    }
}

/// Старший бит объекта приказа «сесть»: цель — станция или корабль, а не планета.
pub const OBJ_SHIP_BIT: u32 = 0x8000_0000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Order {
    pub kind: OrderKind,
    pub state: u32,
    pub obj: u32,
    pub x: f64,
    pub y: f64,
}

impl Order {
    pub fn none() -> Order {
        Order::default()
    }

    /// Снять приказ: пустой приказ без объекта. «Точка приказа» остаётся, «состояние» тоже —
    /// у пустого приказа это не рабочее поле.
    pub fn clear(&mut self) {
        *self = Order {
            state: self.state,
            ..Order::none().keeping_point(self)
        };
    }

    /// «Точка приказа» после выдачи этого приказа поверх `prev`: снятие и «следовать» её не стирают — по ней ищут соперника за предмет. Своя точка у «следовать» есть только у дрона,
    /// который возвращается к хозяину.
    pub fn keeping_point(mut self, prev: &Order) -> Order {
        if matches!(self.kind, OrderKind::None | OrderKind::Follow)
            && (self.x, self.y) == (0.0, 0.0)
        {
            (self.x, self.y) = (prev.x, prev.y);
        }
        self
    }

    pub fn fly(x: f64, y: f64) -> Order {
        Order {
            kind: OrderKind::Fly,
            x,
            y,
            ..Order::default()
        }
    }

    pub fn land(planet: PlanetId) -> Order {
        Order {
            kind: OrderKind::Land,
            obj: planet,
            ..Order::default()
        }
    }
}

/// Ссылка на микромодуль: номер шаблона (с 1) и хэш имени шаблона.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModRef {
    pub index: i32,
    pub hash: u32,
}

impl ModRef {
    /// Шаблон по месту в таблице модулей (с 0), без хэша.
    pub(crate) fn at_place(place: i32) -> Self {
        Self {
            index: place + 1,
            hash: 0,
        }
    }
}

/// Зонд: тип 0…5, место (ячейка полосы зондов или орбита 0…5),
/// планета, скорости разведки (вода, суша, горы), износ за сутки.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Satellite {
    pub kind: u8,
    pub place: i32,
    pub planet: u32,
    pub speed: [u8; 3],
    pub wear: f32,
}

/// Строка товарного трюма. В сейвах это четвёрка чисел. При продаже другому
/// кораблю стоимость остатка может стать отрицательной.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "(u32, i64, u32, u32)", into = "(u32, i32, u32, u32)")]
pub struct CargoSlot {
    pub count: u32,
    pub cost: i32,
    pub bought: u32,
    pub paid: u32,
}

impl CargoSlot {
    pub fn new(count: u32, cost: i32, bought: u32, paid: u32) -> Self {
        Self {
            count,
            cost,
            bought,
            paid,
        }
    }
}

impl From<CargoSlot> for (u32, i32, u32, u32) {
    fn from(c: CargoSlot) -> Self {
        (c.count, c.cost, c.bought, c.paid)
    }
}

impl TryFrom<(u32, i64, u32, u32)> for CargoSlot {
    type Error = &'static str;

    fn try_from((count, cost, bought, paid): (u32, i64, u32, u32)) -> Result<Self, Self::Error> {
        // Прежний слепок мог хранить биты отрицательной стоимости как u32.
        if !(i64::from(i32::MIN)..=i64::from(u32::MAX)).contains(&cost) {
            return Err("стоимость груза не помещается в 32 бита");
        }
        Ok(Self::new(count, cost as i32, bought, paid))
    }
}

/// Цена, которую испортила запись до v2.0.7: тогда она хранилась без знака, и ушедшая в минус лежит в сохранении
/// миллиардами. Её лечит загрузка; минус, записанный со знаком, остаётся.
pub(crate) const BROKEN_PRICE: i32 = i32::MIN;

/// Цена предмета из записи.
pub(crate) fn price_bits<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    i64::deserialize(d).map(|x| i32::try_from(x).unwrap_or(BROKEN_PRICE))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GearItem {
    pub kind: u8,
    /// «Размер» предмета: вес (у корпуса — вместимость).
    pub size: i32,
    /// Цена предмета — со знаком: скрипт
    /// мода уводит её в минус.
    #[serde(default, deserialize_with = "price_bits")]
    pub price: i32,
    /// Производитель (5 — доминаторы).
    #[serde(default)]
    pub owner: u8,
    /// Уровень техники (корпус 1–8, двигатель, орудие).
    #[serde(default)]
    pub tech: u8,
    #[serde(default)]
    pub installed: bool,
    /// Байт «ячейка»: младшие 7 бит — номер места надетого предмета (у не
    /// надетого — ячейка трюма), старший — «вторичный огонь».
    #[serde(default)]
    pub cell: u8,
    #[serde(default)]
    pub broken: bool,
    #[serde(default)]
    pub condition: f64,
    #[serde(default)]
    pub mm: Option<ModRef>,
    #[serde(default)]
    pub special: Option<ModRef>,
    #[serde(default)]
    pub extra: Vec<(ModRef, i32)>,
    /// Двигатель: скорость, дальность прыжка, выход мощности в процентах.
    #[serde(default)]
    pub speed: i32,
    #[serde(default)]
    pub jump: u8,
    #[serde(default)]
    pub out: u8,
    /// Бак: топливо и ёмкость.
    #[serde(default)]
    pub fuel: u32,
    #[serde(default)]
    pub cap: u8,
    /// Орудие: дальность и наибольший урон; захват: дальность; корпус: очки и броня.
    #[serde(default)]
    pub range: u16,
    #[serde(default)]
    pub dmg_min: i32,
    #[serde(default)]
    pub dmg_max: i32,
    #[serde(default)]
    pub hook_range: u16,
    #[serde(default)]
    pub hp: i32,
    #[serde(default)]
    pub armor: i32,
    /// Захват: мощность и скорости втягивания.
    #[serde(default)]
    pub hook_power: u16,
    #[serde(default)]
    pub hook_min: f64,
    #[serde(default)]
    pub hook_max: f64,
    /// Радар: дальность; ремонтный дроид: очки ремонта; генератор защиты: коэффициент урона.
    #[serde(default)]
    pub radar: u16,
    #[serde(default)]
    pub droid: u8,
    #[serde(default)]
    pub defense: Option<f64>,
    /// Зонд (вид 73).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub satellite: Option<Satellite>,
    /// Корпус: вид, построен пиратами.
    #[serde(default)]
    pub hull_kind: u8,
    #[serde(default)]
    pub pirate_built: bool,
    /// Номер предмета.
    #[serde(default)]
    pub id: u32,
    /// Признак уничтожения: > 0 — не выпадает.
    #[serde(default)]
    pub destroy: i32,
    /// Запрет выброса.
    #[serde(default)]
    pub no_drop: bool,
    /// Число запрета, если оно больше 1 (`NoDropItem(предмет, 2…255)`): выбирает текст окна отказа; действует только при [`GearItem::no_drop`], читать — [`GearItem::drop_ban`].
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub no_drop_n: u8,
    /// «Своё имя»: ставит `SetName` скрипта; непустое заменяет имя предмета в списках и сообщениях.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub custom_name: String,
    /// Сканер: мощность.
    #[serde(default)]
    pub scanner: u8,
    /// Корпус: серия (номер в таблице `HullType` и контрольная сумма имени; нет — `None`), флагман (0 — нет).
    #[serde(default)]
    pub series: Option<(i32, u32)>,
    #[serde(default)]
    pub flagship: u8,
    /// Корпус: щиты, перехватчики, энергия флагмана.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capital: Option<crate::flagship::Capital>,
    /// Орудие с боезапасом: осталось и наибольший.
    #[serde(default)]
    pub ammo: Option<(u32, u32)>,
    /// Цель орудия: вид (0 нет, 1 корабль, 2 предмет, 3 астероид, 4 снаряд) и id.
    #[serde(default)]
    pub target: (u8, u32),
    /// Серия доминаторов предмета и своя фракция (не пусто — на
    /// научной базе не сдаётся).
    #[serde(default)]
    pub dom_series: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub faction: String,
    /// Имя блока конфига: у бесполезного предмета (вид 70) — `UselessItems.<имя>`, по нему сдаётся посылка; у счётного (вид 75) — `Items.CustomCountables.<имя>`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Число в стопке счётного предмета: вес = вес единицы · число. У протоплазмы (69) вес
    /// единицы 1 и число — сам вес ([`GearItem::stack_n`]), поле не ведётся.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub count: i32,
    /// «Россыпь» стопки: в космосе — свой контейнер по весу. У товара (0…7) — признак
    /// «естественный»: в космосе — свой вид.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scatter: bool,
    /// Передатчик (артефакт 23): мощность.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub power: i32,
    /// Карта сокровищ: планета клада, источник, страницы таблицы находок.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub treasure: Option<Box<crate::treasure::Treasure>>,
    /// Бесполезный предмет: свой текст карточки (пусто — `UselessItems.<блок>.Text`) и три
    /// числа `Data1…3` — метки `<Data1>…<Data3>` текста, `UselessItemData` скриптов.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "no_data")]
    pub data: [i32; 3],
    /// Три строковые метки скриптового артефакта, отдельно от чисел CustomArtData.
    #[serde(default, skip_serializing_if = "empty_art_text")]
    pub art_text: [String; 3],
}

fn is_zero(x: &i32) -> bool {
    *x == 0
}

fn is_zero_u8(x: &u8) -> bool {
    *x == 0
}

fn empty_art_text(x: &[String; 3]) -> bool {
    x.iter().all(String::is_empty)
}

fn no_data(d: &[i32; 3]) -> bool {
    *d == [0; 3]
}

/// Снимок корабля при решении ИИ и в бою часто только читает предметы.
/// Делим их с исходным кораблём до записи. Формат сейва — прежний Gear.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(from = "Gear")]
pub struct ShipGear(std::sync::Arc<Gear>);

impl ShipGear {
    pub(crate) fn into_owned(self) -> Gear {
        std::sync::Arc::unwrap_or_clone(self.0)
    }
}
impl From<Gear> for ShipGear {
    fn from(gear: Gear) -> Self {
        Self(std::sync::Arc::new(gear))
    }
}
impl std::ops::Deref for ShipGear {
    type Target = Gear;
    fn deref(&self) -> &Gear {
        &self.0
    }
}
impl std::ops::DerefMut for ShipGear {
    fn deref_mut(&mut self) -> &mut Gear {
        std::sync::Arc::make_mut(&mut self.0)
    }
}
impl Serialize for ShipGear {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_ref().serialize(serializer)
    }
}

/// Снаряжение и состояние корабля, от которых зависит скорость.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Gear {
    pub equipment: Vec<GearItem>,
    pub artifacts: Vec<GearItem>,
    /// Единиц товара в трюме.
    pub cargo: u32,
    /// Знание техники.
    pub tech_knowledge: u8,
    /// Бонусы корабля: вид, значение.
    pub bonuses: Vec<(u8, i32)>,
    /// Прогресс болезней (1–12) и стимуляторов (13–24).
    pub health: Vec<f64>,
    /// Босс-доминатор (скорость не ниже 350).
    pub boss: bool,
}

impl Gear {
    pub(crate) fn items_mut(&mut self) -> impl Iterator<Item = &mut GearItem> {
        self.equipment.iter_mut().chain(self.artifacts.iter_mut())
    }

    pub fn is_empty(&self) -> bool {
        self.equipment.is_empty()
    }

    /// Прогресс болезни или стимулятора с номером `n` (с 1) не меньше 100.
    pub fn full_effect(&self, n: usize) -> bool {
        self.health.get(n - 1).is_some_and(|p| *p >= 100.0)
    }
}

/// Чёрная дыра: две точки в двух звёздах.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hole {
    pub id: u32,
    pub star1: StarId,
    pub x1: f64,
    pub y1: f64,
    pub star2: StarId,
    pub x2: f64,
    pub y2: f64,
    pub day: i32,
    pub kind: i32,
    /// Графика и имя карты боя аркады.
    #[serde(default)]
    pub graph: String,
    #[serde(default)]
    pub map: String,
}

impl Hole {
    /// Сторона дыры в звезде `star` (0 — первая, 1 — вторая).
    pub fn side_in(&self, star: StarId) -> u32 {
        u32::from(star != self.star1)
    }

    pub fn point(&self, side: u32) -> (f64, f64) {
        if side == 0 {
            (self.x1, self.y1)
        } else {
            (self.x2, self.y2)
        }
    }

    pub fn star(&self, side: u32) -> StarId {
        if side == 0 { self.star1 } else { self.star2 }
    }

    /// Точки дыры в звезде `star` (для показа): точка 1 в первой звезде, точка 2 во второй, если звёзды разные; у
    /// тупиковой дыры (обе звезды одни, как у дыры миссии Келлера) — только точка 1.
    pub fn points_in(&self, star: StarId) -> Vec<(f64, f64)> {
        let mut v = Vec::new();
        if self.star1 == star {
            v.push((self.x1, self.y1));
        }
        if self.star2 == star && self.star1 != star {
            v.push((self.x2, self.y2));
        }
        v
    }
}

/// Шаблон микромодуля: бонусы вида `bonSpeed` и метки урона орудия `WeaponMods`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicroTpl {
    pub index: i32,
    pub hash: u32,
    pub bon: BTreeMap<String, i32>,
    #[serde(default)]
    pub mods: String,
}

/// Микромодули в порядке данных игры. Во время суток ссылка на шаблон
/// читается при каждом расчёте бонуса, хотя перечень обычно не меняется.
/// Ускоритель не сериализуется, при любом изменении перечня сбрасывается.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MicroTemplates {
    rows: Vec<MicroTpl>,
    #[serde(skip)]
    index: std::sync::OnceLock<std::sync::Arc<MicroIndex>>,
}

const INDEXED_BONUSES: usize = 42;

#[derive(Debug, Default)]
struct MicroIndex {
    by_hash: BTreeMap<u32, usize>,
    by_number: BTreeMap<i32, usize>,
    bonuses: Vec<[i32; INDEXED_BONUSES]>,
}

impl MicroIndex {
    fn find(&self, m: &ModRef) -> Option<usize> {
        self.by_hash
            .get(&m.hash)
            .or_else(|| self.by_number.get(&m.index))
            .copied()
    }
}

impl MicroTemplates {
    fn index(&self) -> &MicroIndex {
        self.index.get_or_init(|| {
            let mut index = MicroIndex::default();
            index.bonuses.reserve(self.rows.len());
            for (i, t) in self.rows.iter().enumerate() {
                // При совпадении хэшей или номеров работает первый в порядке данных.
                index.by_hash.entry(t.hash).or_insert(i);
                index.by_number.entry(t.index).or_insert(i);
                let mut bonuses = [0; INDEXED_BONUSES];
                for (key, &value) in &t.bon {
                    if let Some(k) = crate::speed::bonus_number(key)
                        && let Some(slot) = bonuses.get_mut(usize::from(k))
                    {
                        *slot = value;
                    }
                }
                index.bonuses.push(bonuses);
            }
            std::sync::Arc::new(index)
        })
    }

    pub(crate) fn lookup(&self, m: &ModRef) -> Option<&MicroTpl> {
        self.rows.get(self.index().find(m)?)
    }

    pub(crate) fn bonus(&self, m: &ModRef, key: &str, number: Option<u8>) -> i32 {
        let index = self.index();
        let Some(i) = index.find(m) else { return 0 };
        if let Some(k) = number
            && let Some(&value) = index.bonuses[i].get(usize::from(k))
        {
            return value;
        }
        self.rows[i].bon.get(key).copied().unwrap_or(0)
    }
}

impl From<Vec<MicroTpl>> for MicroTemplates {
    fn from(rows: Vec<MicroTpl>) -> Self {
        Self {
            rows,
            index: Default::default(),
        }
    }
}

impl FromIterator<MicroTpl> for MicroTemplates {
    fn from_iter<I: IntoIterator<Item = MicroTpl>>(iter: I) -> Self {
        Vec::from_iter(iter).into()
    }
}

impl std::ops::Deref for MicroTemplates {
    type Target = Vec<MicroTpl>;
    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

impl std::ops::DerefMut for MicroTemplates {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.index.take();
        &mut self.rows
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    #[serde(default, skip_serializing_if = "crate::balance::Balance::is_default")]
    pub balance: Box<crate::balance::Balance>,
    /// Средний размер корпуса (`Items.Hull.AverageSize`).
    pub hull_average_size: f64,
    /// Множитель форсажа.
    pub forsage_coef: f64,
    /// Возраст галактики в ценах и запасе товаров.
    #[serde(default)]
    pub goods: GoodsRules,
    /// Таблицы установки для магазина и покупок (`shopdata`).
    #[serde(default)]
    pub shop: crate::shopdata::ShopTables,
    /// Таблицы заданий правительств.
    #[serde(default)]
    pub quests: crate::gov::QuestRules,
    #[serde(default)]
    pub skill_points: Vec<Vec<i32>>,
    /// Правила приветствия правительства `GovGreetings` по порядку номеров.
    #[serde(default)]
    pub greetings: Vec<crate::greet::GreetingRule>,
    /// Карты планетарных боёв `RobotsMap` по порядку блоков; пусто — модуля боёв нет.
    #[serde(default)]
    pub robots: Vec<crate::robots::RobotMap>,
    /// Портреты рас `Data.StyleFace<раса>` по расам 0…4: номер лица и буквы ролей
    /// (`R` рейнджер, `W` военный, `P` пират, `T` транспорт, `L` лайнер, `D` дипломат); пусто — лицо станции не
    /// выбирается.
    #[serde(default)]
    pub faces: Vec<Vec<(i32, String)>>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            balance: Default::default(),
            hull_average_size: 500.0,
            forsage_coef: 2.0,
            goods: GoodsRules::default(),
            shop: crate::shopdata::ShopTables::default(),
            quests: crate::gov::QuestRules::default(),
            skill_points: Vec::new(),
            greetings: Vec::new(),
            robots: Vec::new(),
            faces: Vec::new(),
        }
    }
}

/// Множители возраста галактики:
/// `k = remap(T; turns.0, turns.1; пара.0 · база, пара.1 · база)`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GoodsRules {
    /// `kInflationMin`, `kInflationMax`.
    pub inflation: (f64, f64),
    /// `kStockMin`, `kStockMax`.
    pub stock: (f64, f64),
    /// Рубежи по номеру дня.
    pub turns: (f64, f64),
}

impl Default for GoodsRules {
    fn default() -> Self {
        Self {
            inflation: (1.0, 4.0),
            stock: (1.0, 3.0),
            turns: (1000.0, 10000.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ship {
    pub id: ShipId,
    pub name: String,
    pub ship_type: i32,
    pub owner: i32,
    pub race: i32,
    /// Звезда, в списке которой корабль; в гипере — звезда назначения (там он и числится, как в сейве).
    pub star: StarId,
    pub x: f64,
    pub y: f64,
    /// Куда смотрит нос (курс), градусы.
    pub angle: f64,
    pub speed: f64,
    /// Картинка (`Ship.Fei.Ranger`, `Ruins.SB`).
    pub graph: String,
    /// Приказ, который корабль исполняет (из сейва, от игрока или от ИИ).
    pub order: Order,
    /// Корабль на планете (`planet` сейва).
    #[serde(default)]
    pub planet: Option<PlanetId>,
    /// Корабль в гиперпространстве (идёт к `star`, вышел из `from_star`).
    #[serde(default)]
    pub hyper: bool,
    /// Звезда-источник перехода (0 — нет).
    #[serde(default)]
    pub from_star: StarId,
    /// Зерно корабля: из него берутся «случайные» выборы движения.
    #[serde(default)]
    pub seed: u32,
    /// Место в списке кораблей звезды; корабль,
    /// пришедший в звезду, встаёт в конец её списка.
    #[serde(default)]
    pub list_pos: u32,
    /// Форсаж включён.
    #[serde(default)]
    pub afterburner: bool,
    /// Радиус столкновения.
    #[serde(default = "default_collision_radius")]
    pub collision_radius: f64,
    /// Корабль игрока-человека (метка 255): правила посадки и число шагов дня другие.
    #[serde(default)]
    pub human: bool,
    /// Снаряжение для формулы скорости.
    #[serde(default)]
    pub gear: ShipGear,
    /// Игрок, который управляет кораблём.
    pub player: Option<PlayerId>,
    /// Поля для вида на экране системы: метка, корпус, хамелеон, прозрачность.
    pub look: ShipLook,
    /// К какому кораблю или станции пристыкован (`docked` сейва). Пока стоит, корабль находится в точке той станции; первый же приказ движения снимает стыковку.
    #[serde(default)]
    pub docked: Option<ShipId>,
    /// Поля решений ИИ (схема 4): генератор, связи, трюм, карьера.
    #[serde(default)]
    pub ai: AiShip,
    /// Рынок станции; у прочих кораблей — `None`.
    #[serde(default)]
    pub market: Option<[MarketSlot; 8]>,
    /// Постоянный магазин станции; недельный такт — `station_tact.rs`.
    #[serde(default)]
    pub shop: Vec<GearItem>,
}

fn default_collision_radius() -> f64 {
    32.0
}

impl Ship {
    /// Размер на экране, пиксели, без таблицы графики установки — [`World::screen_size`].
    pub fn screen_size(&self) -> i32 {
        crate::look::ship_size(
            &self.look,
            self.owner.clamp(0, 255) as u8,
            None,
            self.is_military_flagship(),
        )
    }

    /// Военный флагман: военный корабль подвида 1 (не путать с флагманским корпусом, `flagship.rs`).
    pub fn is_military_flagship(&self) -> bool {
        self.look.label == crate::ai::view::LABEL_MILITARY && self.ai.sub_kind == 1
    }

    /// Станция для логики мира (метка или вид 6–13): не двигается, ИИ её не решает. Боссы доминаторов с картинкой
    /// `Ruins.*` (метка и вид 0) — корабли, а не станции.
    pub fn is_station(&self) -> bool {
        self.look.is_station() || (6..=13).contains(&self.ship_type)
    }

    /// Рисуется в родном холсте без поворота: станция или картинка `Ruins.*` (в том числе боссы доминаторов).
    pub fn draws_upright(&self) -> bool {
        self.is_station() || self.graph.starts_with("Ruins.")
    }

    pub fn landed_on(&self) -> Option<PlanetId> {
        self.planet
    }

    pub fn in_hyper(&self) -> bool {
        self.hyper
    }

    /// Виден ли корабль в своей системе в начале дня.
    pub fn in_space(&self) -> bool {
        !self.hyper && self.planet.is_none()
    }

    /// Звезда, где корабль окажется (для гипера — звезда прибытия; он в её списке).
    pub fn bound_star(&self) -> StarId {
        self.star
    }

    /// Звезда назначения и дней до прихода у корабля в гиперпространстве.
    pub fn hyper_info(&self) -> Option<(StarId, u32)> {
        self.hyper.then_some((self.star, self.order.state))
    }

    /// Не двигается никогда: станция для логики мира (`is_station`).
    pub fn is_fixed(&self) -> bool {
        self.is_station()
    }

    /// Человек с действующей пиратской лицензией.
    pub fn pirate_licensed(&self) -> bool {
        self.human && self.ai.policies[crate::aidata::LICENSE_TICKS] > 0
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
    pub ship: ShipId,
    /// Готов к расчёту дня.
    pub ready: bool,
    /// Многодневный перелёт: мир решил после суток считать следующие без
    /// нажатий — «мягкая» готовность к расчёту дня (в партии твердеет о явный конец хода, [`World::day_ready`]).
    pub auto: bool,
    #[serde(default)]
    pub autopilot: bool,
    /// Конец хода без продолжения: после этих суток перелёт не продолжается.
    #[serde(default)]
    pub one_day: bool,
    /// Только Shift + конец хода: при снятии готовности убираем его запрет продолжать перелёт.
    #[serde(default)]
    pub one_day_ready: bool,
    /// Корабль погиб в сутки с этим номером и ждёт воскрешения: пока стоит, принимается только
    /// [`crate::Command::Respawn`], к расчёту дня игрок не готов.
    #[serde(default)]
    pub dead: Option<u32>,
    /// Причина последней гибели (`AiShip::death_cause`, 0 — не записана) и был ли медполис на момент гибели — текст
    /// и страховка экрана гибели.
    #[serde(default)]
    pub death: (u8, bool),
    /// Планета гибели при захвате доминаторами (`<Planet>` текста `LossInPlanet`); иначе пусто.
    #[serde(default)]
    pub death_planet: String,
    /// Особые фракции планеты и звезды гибели при захвате; иначе пусто.
    #[serde(default)]
    pub death_factions: Vec<String>,
    /// Деньги корабля на прошлом сведении казны партии (`party.rs`).
    #[serde(default)]
    pub money_seen: u32,
    /// Часть личного баланса вне диапазона кошелька корабля. В частности, долг при разделе казны.
    #[serde(default)]
    pub wallet_rest: i64,
    /// Общее ожидание просьбы и требования.
    #[serde(default = "crate::hail::default_hail_days")]
    pub hail_days: u32,
    /// Сутки без сообщения корабля. Вторая часть поля 45.
    #[serde(default)]
    pub silent_days: u32,
    /// Оклик за сутки уже был.
    #[serde(default)]
    pub hailed_today: bool,
    /// Место (планета, станция), экран которого уже открывали: глобальный запуск со входом 0 был,
    /// сетка магазина построена. Перенос `TransferShip` отмечает новое место без запуска.
    #[serde(default)]
    pub visited: Option<StandPlace>,
    /// Место, где игрок открыл магазин снаряжения, — его сетка построена, хотя экрана планеты,
    /// правительства или станции, а с ним и запуска со входом 0, могло ещё не быть: сейв, записанный в ангаре.
    #[serde(default)]
    pub shop_seen: Option<StandPlace>,
    /// Экран магазина снаряжения только что закрыт: был ли до того открыт экран места ([`Player::visited`]). Ждёт
    /// следующего экрана: экран корабля поверх магазина сетки не снимает.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shop_left: Option<bool>,
    /// Последняя реплика скрипта в правительстве: скрипт, реплика, её собственный текст (в окне при пустом остаётся
    /// прежний). По ней возврат в меню узнаёт перехват, который ставит ту же реплику снова.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gov_said: Option<(usize, i32, String)>,
    /// Сутки, в которые показано предложение разговора `talk` ([`World::offer_held`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) offer_day: Option<u32>,
    /// Корпус куплен на склад, окно `FormShop.AfterBuyHull` ещё открыто: предмет и ссылка на место события 43, которое
    /// ждёт закрытия окна.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hull_note: Option<(u32, u32)>,
    /// Итог последней команды разговора с правительством — для ответа сервера (`gov.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub talk: Option<crate::gov::GovTalk>,
    /// Разговор на станции.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station: Option<crate::talk::StationTalk>,
    /// Разговор с кораблём по щелчку (`ship_talk.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ship_talk: Option<crate::ship_talk::ShipTalk>,
    /// Звук последнего ответа в разговоре с кораблём; снимается
    /// в начале каждого ответа (в слепок не пишется).
    #[serde(skip)]
    pub talk_sound: Option<String>,
    /// Сборка меню правительства внутри ответа скрипта сдала задание: оно в [`Player::talk`],
    /// сервер шлёт его перед разговором. Снимается в начале каждого ответа (в слепок не пишется).
    #[serde(skip)]
    pub talk_handed: bool,
    /// Ремонт корпуса кораблём поддержки в последнем ответе — `р` для числа «+р» над кораблём игрока после разговора; снимается вместе со звуком (в слепок не пишется).
    #[serde(skip)]
    pub talk_repair: Option<i32>,
    /// Открыт экран корабля станции.
    #[serde(skip)]
    pub ship_screen: Option<ShipId>,
    /// Последний открытый экран корабля станции: возврат предмета из руки приходит и после закрытия
    /// ([`World::hand_ship`]; в слепок не пишется).
    #[serde(skip)]
    pub ship_screen_was: Option<ShipId>,
    /// Последнее приветствие «тюрьма» или «после тюрьмы» на экране правительства: его
    /// ответ ([`crate::Command::GoToPrison`], [`crate::Command::PrisonContinue`]) ждёт, любая другая команда
    /// правительства его снимает. Не [`Player::talk`]: последний экран правительства.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prison_offer: Option<crate::prison::PrisonTalk>,
    /// Посадка при «войне»: до тюрьмы ангар этой планеты недоступен.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) war_landing: Option<PlanetId>,
    /// После сдачи в планетарном бою ждём один ответ на этой же планете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) surrender_on: Option<PlanetId>,
    /// Исход побега из тюрьмы для клиента: [`crate::prison::EXIT_TAKEOFF`] — взлёт лёг,
    /// [`crate::prison::EXIT_HANGAR`] — экран ангара; сервер шлёт его в `Me` и снимает (в слепок не пишется).
    #[serde(skip)]
    pub prison_exit: Option<&'static str>,
    /// Номер суток, в которые побег из тюрьмы отдал приказ «взлёт»: до этого взлёта
    /// заявка скрипта «конец хода» ждёт карты системы, а «готов» не заперт (`scripts/requests.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escape_day: Option<u32>,
    /// Активность плёнки: конечная активность прошлой плёнки `Апр`
    /// 0…2 и пара «начальная, конечная» плёнки последних посчитанных суток — темп показа у клиента.
    #[serde(default)]
    pub film_act: u8,
    #[serde(default)]
    pub day_act: [u8; 2],
    /// Якорь камеры плёнки последних посчитанных суток: точка и «двигать
    /// обязательно». Нет корабля — `None`.
    #[serde(skip)]
    pub day_anchor: Option<((f64, f64), bool)>,
    /// За кем этот якорь едет на шагах плёнки: (0, планета) или (1, корабль) — цель посадки и
    /// следования; `None` — стоит.
    #[serde(skip)]
    pub day_anchor_to: Option<(u8, u32)>,
    /// Подсвеченные цели экрана корабля для предмета или товара в руке.
    #[serde(skip)]
    pub usable: Vec<u32>,
    /// Режим своей цели на карте; в сейв не пишется.
    #[serde(skip)]
    pub custom_target: Option<crate::act_screens::CustomTarget>,
    /// Крупная подсказка после щелчка своей целью.
    #[serde(skip)]
    pub custom_hint: Option<String>,
    /// Экраны, открытые у клиента (`act_screens.rs`); в сейв не пишется.
    #[serde(skip)]
    pub screens: crate::act_screens::Screens,
    /// Номер суток, в которые игрок сам отдал приказ «взлёт»: снятая готовность его отменяет ([`crate::Command::Ready`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takeoff_day: Option<u32>,
    /// Взлёт под замком приказов скрипта там, где принятый приказ не проверяется, — с необитаемой планеты и вынужденный с
    /// улетающей базы: сутки идут как при
    /// взлёте, а корабль остаётся на месте. До конца этих суток.
    #[serde(default)]
    pub locked_takeoff: bool,
    /// Прошлый щелчок под замком приказов был «лететь в точку»: щелчок по планете или станции в той же точке — двойной. В сейв не пишется.
    #[serde(skip)]
    pub locked_click: Option<(f64, f64)>,
}

/// Фоновой образ космоса, сохранённый в сейве: один список на галактику.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpaceImage {
    /// Порядок параметра в блоке `Data.SpaceImg` (`Main.dat`).
    pub template: i32,
    /// Центр орбиты (x, y, z).
    pub center: [f64; 3],
    /// Точка (x, y, глубина).
    pub point: [f64; 3],
    /// Шаг орбиты, градусов за 10 мс реального времени.
    pub step: f64,
    pub frame: i32,
}

/// Камера, оставленная сейвом. Годна, пока корабль не двигался: до первого посчитанного дня.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedCamera {
    /// Корабль локального игрока сейва.
    pub ship: ShipId,
    /// День, в который сейв снят.
    pub day: u32,
    pub x: i32,
    pub y: i32,
    pub follow: bool,
    /// Панель оружия экрана системы выдвинута.
    #[serde(default)]
    pub panel: bool,
}

/// Ворота гиперперехода сейва: точка звезды `star`, байт угла без сдвига картинки, сторона, надпись.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedGate {
    pub star: StarId,
    /// День, в который сейв снят.
    pub day: u32,
    pub x: f32,
    pub y: f32,
    pub angle: u8,
    pub side: u16,
    pub text: String,
}

/// Суточный кеш сил сторон: звезда → (сутки, силы `C`, `D`, `P`), `World::forces_day`.
pub type ForcesDay = BTreeMap<StarId, (u32, (f64, f64, f64))>;

/// Копия мира получает собственный кэш. Первый запрос силы по правилам
/// остаётся в упорядоченной части дня (значение зависит от хода звезды).
/// Блокировка позволяет в это время читать другие поля мира из пула.
#[derive(Debug, Default)]
pub struct ForceCache(std::sync::Mutex<ForcesDay>);

impl ForceCache {
    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, ForcesDay> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
impl Clone for ForceCache {
    fn clone(&self) -> Self {
        Self(std::sync::Mutex::new(self.lock().clone()))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct World {
    /// Чат партии строкой JSON: пишет и читает только сервер, мир его не смотрит. Лежит здесь, чтобы ехать с
    /// сохранением: комната хаба закрывается, а партию продолжают из него.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub chat: String,
    pub day: u32,
    pub seed: u32,
    pub stars: BTreeMap<StarId, Star>,
    pub planets: BTreeMap<PlanetId, Planet>,
    pub ships: crate::ShipMap,
    pub players: BTreeMap<PlayerId, Player>,
    /// Корабли из слепка, отданные под игроков, по порядку.
    pub player_ships_free: Vec<ShipId>,
    /// Звезда, где рождаются новые игроки.
    pub start_star: StarId,
    pub next_ship_id: ShipId,
    /// Корабль локального игрока сейва (его звезда считается в 200 шагов, пока в партию никто не вошёл).
    #[serde(default)]
    pub local_ship: Option<ShipId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_hail: Option<(u32, u32)>,
    /// Следующее место в списках кораблей звёзд.
    #[serde(default)]
    pub next_list_pos: u32,
    /// Чёрные дыры по возрастанию ID.
    #[serde(default)]
    pub holes: BTreeMap<u32, Hole>,
    /// Константы движения.
    #[serde(default)]
    pub rules: Rules,
    /// Шаблоны микромодулей с бонусами.
    #[serde(default)]
    pub micro: MicroTemplates,
    /// Фоновые образы космоса галактики.
    pub space_images: Vec<SpaceImage>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skies: BTreeMap<ShipId, (StarId, Vec<SpaceImage>)>,
    /// Ворота гиперперехода из сейва: годны, пока не посчитан ни один день.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved_gates: Vec<SavedGate>,
    /// Камера локального игрока сейва.
    pub saved_camera: Option<SavedCamera>,
    /// Гарнизоны планет: военные, которых нет в списке кораблей звезды (схема 5). Порядок — как в списке планеты.
    #[serde(default)]
    pub garrison: BTreeMap<PlanetId, Vec<Ship>>,
    /// Поля решений ИИ: созвездия, группы, боссы, сложность (схема 4).
    #[serde(default)]
    pub ai: AiWorld,
    /// Звёзды, решения ИИ кораблей которых на текущий день уже приняты:
    /// сохранённые приказы исполняются как есть.
    #[serde(default)]
    pub prepared: Vec<StarId>,
    /// Звезда сюжетного игрока, в которой дыры снимаются посреди её суток:
    /// ставится в начале суток; общие дела галактики (Б2) её дыры пропускают. В сейв не пишется.
    #[serde(skip)]
    pub hole_mid_star: Option<StarId>,
    /// Идущие сейчас сутки звезды игрока и пишется ли их плёнка ([`World::star_films`]): ставится в начале суток звезды. В
    /// сейв не пишется.
    #[serde(skip)]
    pub filming: Option<(StarId, bool)>,
    /// Дыры, снятые посреди суток звезды сюжетного игрока: событие закрытия уже в её плёнке.
    #[serde(skip)]
    pub holes_mid: Vec<u32>,
    /// Дыры, созданные кодом скрипта посреди плёнки: дыра, звезда плёнки и точка, где она видна всю эту плёнку.
    #[serde(skip)]
    pub holes_film: Vec<(u32, StarId, Option<crate::path::Pt>)>,
    /// Звёзды игроков, чья плёнка пишется в этих сутках: от их начала до конца суток этих звёзд; вне расчёта, в делах остальной галактики и в подготовке — пусто.
    #[serde(skip)]
    pub film_stars: Vec<StarId>,
    /// Копия мира перед действием игрока для автосейва (`crate::autosave`).
    #[serde(skip)]
    pub autosave: crate::autosave::Autosave,
    #[serde(default)]
    pub econ_after: Vec<StarId>,
    /// День последнего пересчёта границ цен галактики: при загрузке — день слепка.
    #[serde(default)]
    pub price_bounds_day: u32,
    /// Границы посчитаны чтением файла `.sav` — в полной точности; иначе, в сутках и в новой партии, — 24 бита.
    #[serde(default)]
    pub price_bounds_loaded: bool,
    /// Товары на складах игроков (схема 7), в порядке кораблей слепка и записей склада.
    #[serde(default)]
    pub storage: Vec<StoredGoods>,
    /// Предметы на складах игроков (схема 7, `storage_items`), в порядке кораблей слепка и записей склада.
    #[serde(default)]
    pub stored_items: Vec<StoredItem>,
    /// Личная казна. У старых сохранений казна общая.
    #[serde(default)]
    pub private_treasury: bool,
    /// Личный склад: корабль партии видит и берёт только свои записи склада. У старых сохранений склад
    /// общий.
    #[serde(default)]
    pub private_storage: bool,
    /// Личные звёздные карты: сектор, купленный у правительства, открывается только купившему. У старых
    /// сохранений карты общие.
    #[serde(default)]
    pub private_maps: bool,
    /// Сектора, открытые только покупкой карты при личных картах: id созвездия → корабли купивших.
    /// `visible` созвездия — «открыто хоть кем-то», по нему считает мир; открытые скриптом или с начала игры — всем.
    #[serde(default)]
    pub sector_buyers: BTreeMap<u32, std::collections::BTreeSet<ShipId>>,
    /// Прогресс исследования необитаемых планет индивидуальный. У старых сохранений —
    /// конкурирующий, как был.
    #[serde(default)]
    pub private_survey: bool,
    /// Исследовательские зонды и открытые ими находки приватные. У старых сохранений общие.
    #[serde(default)]
    pub private_probes: bool,
    /// Переход на сторону пиратов — каждый за себя, иначе вся партия сразу; прогресс сюжета клана — у каждого свой, иначе
    /// общий. У старых сохранений — вся партия и общий.
    #[serde(default)]
    pub private_clan_side: bool,
    #[serde(default)]
    pub private_clan_story: bool,
    /// Корабль игрока, который ведёт общий сюжет клана; 0 — пиратов нет или сюжет у каждого свой.
    #[serde(default)]
    pub(crate) clan_leader: ShipId,
    /// Клады на планетах есть: новая партия или уже проверенная при загрузке (`create_planet.rs::heal_finds`).
    #[serde(default)]
    pub finds_ready: bool,
    /// Исследование планет игроками: индивидуальный счёт, забранные доли, чей зонд открыл находку.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub surveys: BTreeMap<PlanetId, crate::survey::Survey>,
    /// Общая казна партии (`party.rs`): `None` — никто не входил или казна личная; меньше 0 — долг.
    #[serde(default)]
    pub treasury: Option<i64>,
    /// Штраф за гибель. У старых сохранений — вариант 2.
    #[serde(default)]
    pub death_rule: crate::death_rule::DeathRule,
    /// Погибшие игроки, ждущие воскрешения: штраф, капсула, обломки (`death_rule.rs`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dead_pending: BTreeMap<PlayerId, crate::death_rule::Pending>,
    /// Игроки в сети — задаёт сервер (`World::set_online`); в слепок не пишется.
    #[serde(skip)]
    pub online: Vec<PlayerId>,
    /// Ожидающая цель следования игрока по кораблю игрока.
    #[serde(default)]
    pub follow_targets: BTreeMap<ShipId, ShipId>,
    /// Договоры игроков с кораблями из разговора по щелчку — для «уже договорились».
    #[serde(default)]
    pub talk_pacts: Vec<crate::ship_talk::TalkPact>,
    /// Скомпилированные скрипты по файлу `Script.<имя>` (`scripts.rs`; кладёт загрузчик, в слепок не пишутся).
    #[serde(skip)]
    pub script_code: BTreeMap<String, std::sync::Arc<crate::scripts::Compiled>>,
    /// События профилей достижений игроков (`achievements.rs`; сервер забирает, в слепок не пишется).
    #[serde(skip)]
    pub achieved: Vec<(ShipId, String, crate::achievements::Op)>,
    /// Журнал скриптов: заглушки API и ошибки исполнения (в слепок не пишется).
    #[serde(skip)]
    pub script_log: crate::script_log::ScriptLog,
    /// Скрипты установки и модов, которые не прочитались: строки игрокам при входе в партию. Кладёт загрузчик, в слепок не
    /// пишутся.
    #[serde(skip)]
    pub bad_scripts: Vec<String>,
    /// Заявки `Dialog` в космосе: скрипт, номер диалога (нет — «текст или диалог» состояния
    /// корабля), корабль; разговор открывается после блока скрипта, который их сделал. Пока у игрока открыт один разговор,
    /// второй ждёт здесь — и в сохранении.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) script_dialogs: Vec<crate::scripts::ship_dialog::DialogCall>,
    /// Разговоры `Dialog` прошлых суток, уже показанные игроку (`scripts::ship_dialog`). Без них после загрузки тот же
    /// вызов открыл бы окно снова.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) held_dialogs: Vec<crate::scripts::ship_dialog::HeldDialog>,
    /// Идёт разбор заявок `Dialog`: блоки скриптов внутри него заявки не разбирают (без рекурсии).
    #[serde(skip)]
    pub(crate) script_dialogs_busy: bool,
    /// Признаки идущего исполнения скриптов (`scripts::flow`); в слепке — только ждущие заявки «конец хода».
    #[serde(
        default,
        skip_serializing_if = "crate::scripts::flow::ScriptFlow::nothing_waits"
    )]
    pub(crate) script_flow: crate::scripts::flow::ScriptFlow,
    /// Перехваты и вставки третьего блока скриптов — на одну сборку меню, в слепок не пишутся.
    #[serde(skip)]
    pub(crate) dialog_overrides: Vec<crate::talk::third::Override>,
    #[serde(skip)]
    pub(crate) dialog_injects: Vec<crate::talk::third::Inject>,
    /// Правила `AddDialogBlock`: скрипт, подстрока, режим — до следующей сборки главного меню
    /// разговора или нового входа в него; у нескольких игроков — свои у каждого (`talk/view.rs`).
    #[serde(skip)]
    pub(crate) dialog_blocks: crate::talk::third::BlockRules,
    /// Что третий блок записал для каждого игрока с разговором (`talk/view.rs`).
    #[serde(skip)]
    pub(crate) talk_views: BTreeMap<ShipId, crate::talk::view::TalkView>,
    /// Ответ игрока, который сейчас исполняется: что код записал для него самого (`talk/view.rs`).
    #[serde(skip)]
    pub(crate) talk_step: Option<crate::talk::view::TalkStep>,
    /// Игроки с открытым разговором станции, где другой игрок уже что-то взял ([`World::talk_changed`]).
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub(crate) talk_stale: std::collections::BTreeSet<PlayerId>,
    /// Общие переменные модов (скрипт, имя), которые другие игроки поменяли, пока у этого открыт разговор станции
    /// ([`World::talk_outdated`]).
    #[serde(skip)]
    pub(crate) talk_dirty: BTreeMap<PlayerId, std::collections::BTreeSet<(String, String)>>,
    /// То же, но поменяли сами сутки: при непрерывных ходах страница мода переживает их ([`World::pages_aged`]).
    #[serde(skip)]
    pub(crate) talk_aged: BTreeMap<PlayerId, std::collections::BTreeSet<(String, String)>>,
    /// Запросы и обмены между игроками, кому послать окно заново и что состоялось.
    #[serde(skip)]
    pub(crate) exchanges: Vec<crate::shipcmd::exchange::Exchange>,
    #[serde(skip)]
    pub(crate) exchange_news: std::collections::BTreeSet<PlayerId>,
    #[serde(skip)]
    pub(crate) exchanged: Vec<crate::shipcmd::exchange::Exchanged>,
    /// Кому и что сказать в чате о примирении.
    #[serde(skip)]
    pub(crate) peace_told: Vec<(PlayerId, String)>,
    /// Запросы обмена без согласия, подряд, «кто → кому»: сколько и день последнего.
    #[serde(skip)]
    pub(crate) exchange_refused: BTreeMap<(PlayerId, PlayerId), (u8, u32)>,
    /// Игроки в бою, квесте или на карте перелёта: на запрос обмена не ответят (их задаёт сервер).
    #[serde(skip)]
    pub(crate) busy: Vec<PlayerId>,
    /// Данные игрока в переменных модов (`scripts/own.rs`): корабль → скрипт (пусто — общие) → значения. Здесь — тех,
    /// чьих значений сейчас нет в переменных скриптов: обычно всех, кроме хозяина.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) own_vars: BTreeMap<ShipId, BTreeMap<String, Vec<(String, mv_script::Value)>>>,
    /// Чьи значения стоят в переменных скриптов вне кода: хозяин партии, каким он был при последнем коде (0 — ещё никто).
    #[serde(default)]
    pub(crate) own_host: ShipId,
    /// Чьи значения стоят в переменных скрипта сейчас, если не хозяина: только на время кода.
    #[serde(skip)]
    pub(crate) own_now: BTreeMap<String, ShipId>,
    /// Глубина сборки меню разговора: реплика скрипта с немедленным `exit` или `main` собирает меню внутри сборки; в слепок не пишется.
    #[serde(skip)]
    pub(crate) talk_nest: u8,
    /// Разговор игрока скриптов, открытый окликом ИИ: его корабль.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) hail_talk: Option<ShipId>,
    /// Показанные окна окликов: корабль игрока → окликнувший. Событие 24 послано, 25 — при закрытии.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) hail_forms: BTreeMap<ShipId, ShipId>,
    /// Последний вызванный диалог каждого скрипта: скрипт → номер диалога; в
    /// слепок не пишется.
    #[serde(skip)]
    pub(crate) last_dialog: BTreeMap<usize, usize>,
    /// Воины, севшие в гарнизон в конце суток звезды: корабль → номер суток; в слепок не пишется.
    #[serde(skip)]
    pub(crate) garrisoned_today: BTreeMap<ShipId, u32>,
    /// Ведомые, нанятые в эти сутки уже после своих суток: корабль → номер суток; в
    /// слепок не пишется.
    #[serde(skip)]
    pub(crate) partner_fresh: BTreeMap<ShipId, u32>,
    /// Воины, вышедшие из гарнизона в эти сутки: корабль → номер суток. Прибавку «дней без игрока» в начале суток они
    /// пропустили (были в гарнизоне) — она идёт, если их сутки пройдут сегодня же; в слепок не
    /// пишется.
    #[serde(skip)]
    pub(crate) released_today: BTreeMap<ShipId, u32>,
    /// Список «своих военных» каждой планеты: все военные с
    /// этой родной планетой, где бы они ни были. Строится при загрузке — гарнизон из сейва, затем военные из списков
    /// кораблей звёзд по порядку ([`crate::ai::galaxy::rebuild_military_order`]); новые — в конец; уход в гарнизон ставит
    /// воина по его месту в этом списке. В слепок не пишется. Для продолжения партии без смены порядка
    /// сервер хранит его отдельно в шапке .mvsave.
    #[serde(skip)]
    pub military_order: BTreeMap<PlanetId, Vec<ShipId>>,
    /// Военные, выпавшие из списка своей родной планеты: её звезда перешла к пиратам. Запись в силе, пока родная та же; загрузка собирает списки заново, поэтому в слепок не пишется.
    #[serde(skip)]
    pub(crate) disowned: BTreeMap<ShipId, PlanetId>,
    #[serde(default)]
    pub dom_look: std::collections::BTreeSet<ShipId>,
    #[serde(skip)]
    pub mods_line: String,
    /// Установка SRU меняет подсчёт орудий в недельном магазине даже при пустом наборе модов.
    /// Как и деревья данных, при загрузке берётся с сервера.
    #[serde(skip)]
    pub sru_shop: bool,
    /// Деревья `Main.dat` и `Lang.dat` установки для функций скриптов, читающих конфиг блоками; ставит сервер, без них конфиг пуст.
    #[serde(skip)]
    pub cfg_main: std::sync::Arc<crate::cfgtree::CfgTree>,
    #[serde(skip)]
    pub cfg_lang: std::sync::Arc<crate::cfgtree::CfgTree>,
    /// `SizeSmall` и `SizeLarge` графики кораблей из `Data.SE` — есть только у модов; ключ — имя
    /// графики строчными буквами.
    #[serde(skip)]
    pub graph_sizes: std::sync::Arc<std::collections::BTreeMap<String, (i32, i32)>>,
    /// Ключи файлов CacheData для ResourceExist. Сервер восстанавливает по установке при загрузке.
    #[serde(skip)]
    pub resource_keys: std::sync::Arc<std::collections::BTreeSet<String>>,
    /// Окна `MessageBox` скриптов: игрок и текст; сервер раздаёт их клиентам и очищает.
    #[serde(skip)]
    pub script_boxes: Vec<(ShipId, String)>,
    /// Участники непрерывного хода. Темп плёнки идёт по пути, а auto остаётся признаком настоящего перелёта.
    #[serde(skip)]
    pub continuous_turn: Vec<PlayerId>,
    /// Клиентские события скриптов без итога (`StarMapCenterView`, `ShowStaticEffect`): игрок и событие; сервер раздаёт
    /// и очищает.
    #[serde(skip)]
    pub script_ui: Vec<(ShipId, crate::modal::ScriptUi)>,
    /// Открытые свои окна модов единицы работы (`OpenCustomForm`, `crate::uiform`): верхнее — текущее. Живут, пока
    /// идёт код; в слепок не пишутся.
    #[serde(skip)]
    pub ui_forms: Vec<crate::uiform::OwnForm>,
    /// Корабли скриптов, чьи орудия получили цели в их собственных сутках ([`World::script_ship_day`]): общее назначение
    /// звезды их не трогает.
    #[serde(skip)]
    pub(crate) script_aimed: std::collections::BTreeSet<ShipId>,
    /// Станции, чьи сутки уже прошли на их месте среди кораблей звезды ([`World::apply_station_turn`]).
    #[serde(skip)]
    pub(crate) station_ended: std::collections::BTreeSet<ShipId>,
    /// Звезда и кадр плёнки, на котором сейчас исполняется код скрипта посреди её суток (бой и `OnStep`); `None` — вне
    /// плёнки. Эффект скрипта в звезде сюжетного игрока на это время идёт в плёнку ([`World::film_fx`]).
    #[serde(skip)]
    pub film_step: Option<(StarId, u16)>,
    /// Появление корабля и снятие предмета по команде сценария только в текущей плёнке.
    #[serde(skip)]
    pub(crate) connections: BTreeMap<(StarId, ShipId), u16>,
    #[serde(skip)]
    pub(crate) script_takes: Vec<(StarId, mv_film::Event)>,
    /// На время события боя. Скрипт может немедленно сделать ещё один выстрел.
    #[serde(skip)]
    pub(crate) fire_frame: Option<Box<crate::combat::FireFrame>>,
    #[serde(skip)]
    pub(crate) fire_depth: u8,
    /// Звезда игрока, чьи решения сейчас идут в подготовке следующих суток ([`World::decide_unseen`]); `None` — вне её.
    /// Посадка, выданная в подготовке, не меняет состояние приказа ([`World::give_order`]).
    #[serde(skip)]
    pub preparing: Option<StarId>,
    /// Идут сутки звезды или галактики, а не подготовка, экран или разговор: артефакты трюма действуют при двух
    /// артефакторах, а не при одном.
    #[serde(skip)]
    pub(crate) two_artefactors: bool,
    /// FilmFlags по звезде: бой, прерывание, продолжение перелёта.
    #[serde(skip)]
    pub script_film_flags: BTreeMap<StarId, [bool; 3]>,
    /// Корабли игроков с отметкой «бой с игроком» за эти сутки: у каждого игрока своя.
    #[serde(skip)]
    pub fought: std::collections::BTreeSet<ShipId>,
    /// Эффекты скриптов в плёнку суток звезды: забирает сутки звезды.
    #[serde(skip)]
    pub film_fx: Vec<(StarId, mv_film::ScriptFx)>,
    /// Выброшенные предметы, которые встали в звезду и пропали в одни и те же сутки: в её списке их не было ни до суток,
    /// ни после, а плёнка их показывает. Уходят в [`crate::sim::DayResult::fallen`].
    #[serde(skip)]
    pub(crate) film_items: Vec<(StarId, crate::look::SpaceItem, GearItem)>,
    #[serde(skip)]
    pub day_sounds: Vec<(ShipId, &'static str)>,
    /// Настройки клиентов для `GetGameOptions`: корабль игрока — размер экрана игры
    /// и ключи его `CFG.TXT`. Ставит сервер по команде клиента (не ход мира, в слепок не пишется); нет записи —
    /// 1280 × 720 (решение движка) и пустые строки.
    #[serde(skip)]
    pub game_options: BTreeMap<ShipId, GameOptions>,
    /// Суточный кеш сил сторон звёзд `C`, `D`, `P`: звезда → (сутки, силы).
    /// Первый запрос суток считает, остальные в те же сутки берут те же числа; в слепок не пишется — после загрузки
    /// первый запрос считает заново.
    #[serde(skip)]
    pub forces_day: ForceCache,
    #[serde(skip)]
    pub(crate) distances: Option<std::sync::Arc<crate::ai::view::Distances>>,
    /// Модальные окна скриптов с ожиданием ответа (`crate::modal`): в слепок не пишутся — сохранять под окном нельзя.
    #[serde(skip)]
    pub modal: crate::modal::ModalState,
    /// Заявки скриптов — ролики и прочее: разбираются в конце суток и после команды игрока.
    /// Запись суток идёт раньше выдачи — заявки сохраняются, иначе скрипт после загрузки ждал бы итога вечно.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) script_requests: Vec<crate::scripts::requests::Request>,
    /// Игроки (корабли), чьи заявки поставлены вне суток и ждут открытия домашнего экрана.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub(crate) requests_wait: std::collections::BTreeSet<ShipId>,
    /// Корабли игроков, которые после загрузки (отката) ещё не входили: заказ боя аркады ждёт входа своего игрока. Ставит
    /// сервер; в слепок не пишется.
    #[serde(skip)]
    pub orders_late: std::collections::BTreeSet<ShipId>,
    /// Идущая команда выдаёт заявки сразу (`ScriptActionsRun()`).
    #[serde(skip)]
    pub(crate) requests_wake: bool,
    /// Скрипт разобранной заявки до следующего открытия экрана.
    #[serde(skip)]
    pub(crate) last_request: Option<usize>,
    /// Ролик заявки, ждущий клиента игрока скриптов; сохраняется, как и очередь заявок.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) video_wait: Option<crate::scripts::requests::VideoWait>,
    /// Сколько роликов заявок уже было ([`crate::scripts::requests::VideoWait::n`]).
    #[serde(default)]
    pub(crate) video_count: u32,
    /// Игрок, чей предмет сейчас применяется: `StartVideo` без текущего скрипта
    /// ставит ролик ему. Только на время кода; в слепок не пишется.
    #[serde(skip)]
    pub(crate) item_user: Option<PlayerId>,
    /// Предмет, чей код применения сейчас исполняется; в слепок не
    /// пишется.
    #[serde(skip)]
    pub(crate) item_in_use: Option<u32>,
    /// События кодов действий, чьи цепочки сейчас исполняются (`scripts/events.rs`), вложенные — стопкой.
    #[serde(skip)]
    pub(crate) act_stack: Vec<crate::scripts::events::ActFrame>,
    /// Число исполненных кодов действий; в слепок не пишется.
    #[serde(skip)]
    pub(crate) act_runs: u64,
    /// Ответы события 17 `OnChameleonConfusion` по парам (игрок, корабль) — считаются в изменяемом мире до решений
    /// звезды и разговора, читаются проверкой маскировки ([`crate::cloak::on_ordinary`]); в слепок не пишутся.
    #[serde(skip)]
    pub(crate) chameleon_said: BTreeMap<(ShipId, ShipId), bool>,
    /// Скомпилированные коды действий по тексту; в слепок не пишутся.
    #[serde(skip)]
    pub(crate) act_cache: BTreeMap<String, std::sync::Arc<crate::scripts::events::ActCode>>,
    /// Коды действий из данных: путь блока `Lang.dat` → код и фильтр. Кладёт загрузчик
    /// ([`World::attach_act_blocks`]); в слепок не пишутся.
    #[serde(skip)]
    pub(crate) act_blocks: std::sync::Arc<BTreeMap<String, crate::scripts::events::DataAct>>,
    /// Отладочный множитель урона партии: урон корабля
    /// игрока кораблю не из партии ×K в обычном космосе (меньше 100 000, потолок 10⁶) и урон корабля игрока в аркаде
    /// ×K. 0 и 1 — выкл. Ставит сервер ключом; в слепок не пишется.
    #[serde(skip)]
    pub dev_damage: u32,
    /// Собеседник разговора с кораблём от начала сборки до закрытия окна.
    #[serde(skip)]
    pub(crate) talk_partner: ShipId,
    /// Игрок скриптов на время разговора скрипта в бою аркады (Келлер в дыре): владелец боя, а не первый игрок. Ставит `keller_arcade_talk`, снимает конец разговора; в слепок не пишется.
    #[serde(skip)]
    pub(crate) script_speaker: Option<ShipId>,
    /// Только на время старта этого рейнджера. После Init в сценарии
    /// уже есть его собственное значение, а в профиле сервера ничего не пишем.
    #[serde(skip)]
    pub(crate) start_background: Option<&'static str>,
    /// Код интерфейса исполняется по событию клиента, у которого идёт плёнка суток (`IsFilm`, W173); в слепок не пишется.
    #[serde(skip)]
    pub(crate) ui_film: bool,
    /// Только пока исполняется событие открытого корабля. Воспроизводится из команды.
    #[serde(skip)]
    pub(crate) ui_hand: Option<crate::shipcmd::hand::Held>,
    /// Только пока исполняется событие формы. Общие скрипты по-прежнему пишут в списки мира.
    #[serde(skip)]
    pub(crate) ui_owner: Option<PlayerId>,
    /// Вложенные вызовы OnPressCode через ButtonClick. Только на время исполнения.
    #[serde(skip)]
    pub(crate) ui_click_depth: usize,
    /// Экран корабля открыт у участника боя аркады — «нет» — или на карте перелёта — «да»; ставят и
    /// снимают [`World::arcade_ship_screen`], [`World::transit_ship_screen`]; в слепок не пишется.
    #[serde(skip)]
    pub(crate) arcade_equip: BTreeMap<ShipId, bool>,
    /// Выброшенное на этом экране во время боя: ляжет на арену, когда экран закроют ([`World::arcade_thrown`]).
    #[serde(skip)]
    pub(crate) arcade_out: Vec<(ShipId, crate::GearItem)>,
    /// Уровень галактики после загрузки или шага Г7.
    #[serde(skip)]
    pub(crate) galaxy_tech: i32,
    /// Временная прибавка к техническому уровню галактики ([`crate::shopdata::tech_level`]) на время повтора
    /// порождения группы скрипта. Ставит и
    /// снимает `scripts/launch.rs`; в слепок не пишется.
    #[serde(skip)]
    pub(crate) tech_add: i32,
    /// Записи дронов, упакованных в артефакт-транклюкатор: номер предмета → корабль.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub drone_records: BTreeMap<u32, Ship>,
    /// Служебные станции мостика по кораблю игрока, вне списка звезды.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bridges: BTreeMap<ShipId, crate::flagship::bridge::BridgeState>,
    /// Выходные аргументы последнего вызова функции скрипта: забирает
    /// исполнитель сразу после вызова.
    #[serde(skip)]
    pub(crate) script_out: Vec<(usize, mv_script::Value)>,
    /// Имена переменных-аргументов вызова `RunFunctionFromScript` ([`mv_script::host::ScriptHost::arg_names`]).
    #[serde(skip)]
    pub(crate) script_names: Vec<String>,
    /// Контекст API отдельно от владельца переменных кода действия.
    #[serde(skip)]
    pub(crate) current_script: Option<usize>,
    /// Экран события 24 `OnEnteringForm` / 25 `OnLeavingForm`, которое сейчас рассылается: внутри него
    /// `CurrentForm()` — этот экран, без вопроса клиенту.
    #[serde(skip)]
    pub(crate) form_now: Option<&'static str>,
    /// Корабль на экране этого события — ответ `FormCurShip()` (сканер).
    #[serde(skip)]
    pub(crate) form_ship: Option<ShipId>,
    /// Предметы корабля игрока сменило действие без пересчёта показателей: общий пересчёт после команды не идёт, скорость, сила и богатство прежние до ближайшего своего.
    #[serde(skip)]
    pub(crate) keep_measures: bool,
    /// Что сделал последний чит-код (`crate::cheat`): забирает сервер.
    #[serde(skip)]
    pub cheat_out: Option<Box<crate::cheat::Out>>,
    #[serde(skip)]
    pub(crate) counted: Option<Box<(ShipId, ShipGear, [CargoSlot; 8])>>,
    /// Кэш локальных переменных скомпилированных обработчиков интерфейса.
    #[serde(skip)]
    pub(crate) ui_locals: BTreeMap<(Option<PlayerId>, String), Vec<mv_script::Var>>,
    /// Скрипты, чей блок сейчас исполняется (их переменные вынуты), и отложенные до конца блока записи статуса.
    #[serde(skip)]
    pub(crate) script_running: Vec<usize>,
    #[serde(skip)]
    pub(crate) status_deferred: Vec<(usize, String, i32)>,
    /// Заявки на бой аркады после суток — их забирает сервер.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arcade_calls: Vec<crate::arcade::ArcadeCall>,
    /// Заявки на планетарный бой — их забирает сервер.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub robot_calls: Vec<crate::robots::RobotCall>,
    /// Планетарные бои скриптов, кончившиеся без исхода: ждут решения своего игрока — начать снова или сдаться.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub robot_held: Vec<crate::robots::RobotCall>,
    /// Корабли игроков, чей бой с Терроном только что кончился: их ближайшие сутки — не обычный взлёт.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) after_terron: BTreeSet<ShipId>,
    /// Номера удалённых скриптов по порядку удаления: заявку, которую уже забрал сервер, мир не видит, и её номер
    /// догоняет список здесь ([`World::live_script`]).
    #[serde(skip)]
    pub(crate) removed_scripts: Vec<usize>,
    /// То же число удалённых скриптов в миг, когда сервер забрал заказ боя аркады.
    #[serde(skip)]
    pub(crate) order_mark: usize,
    /// Текстовые квесты установки по номеру (`planet_quest.rs`; кладёт загрузчик, в слепок не пишутся).
    #[serde(skip)]
    pub tq: std::sync::Arc<BTreeMap<u32, crate::planet_quest::TqEntry>>,
    /// Квесты скриптов по ключу-имени блока `PlanetQuest.PlanetQuest`.
    #[serde(skip)]
    pub tq_named: std::sync::Arc<BTreeMap<String, crate::planet_quest::TqEntry>>,
    /// Идущее прохождение квеста. После подключения установки вызвать World::restore_quest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tq_run: Option<Box<crate::planet_quest::TqRun>>,
    /// Квесты игроков, ушедших из сети посреди прохождения: ждут их возвращения ([`World::tq_park`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tq_parked: Vec<Box<crate::planet_quest::TqRun>>,
    /// Тюремные квесты севших игроков: у каждого свой, отдельно от `tq_run`. После
    /// подключения установки вызвать [`World::restore_prison_runs`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prison_runs: BTreeMap<PlayerId, Box<crate::planet_quest::TqRun>>,
    /// Сколько прохождений квестов начато — номер последнего (`TqScreen::run`).
    #[serde(default)]
    pub tq_count: u32,
    /// Гибель в тюремном квесте — штраф размером с залог.
    #[serde(skip)]
    pub prison_death_fine: bool,
}

impl World {
    /// ГПСЧ звезды на текущий день.
    pub fn star_rng(&self, star: StarId) -> Rng {
        Rng::new(self.seed)
            .derive(self.day)
            .derive(star.wrapping_add(1))
    }

    pub fn star_dist(&self, a: StarId, b: StarId) -> Option<f64> {
        self.star_dist2(a, b).map(f64::sqrt)
    }

    /// Квадрат расстояния между звёздами.
    pub fn star_dist2(&self, a: StarId, b: StarId) -> Option<f64> {
        let (a, b) = (self.stars.get(&a)?, self.stars.get(&b)?);
        Some((a.x - b.x).powi(2) + (a.y - b.y).powi(2))
    }

    /// Звёзды в пределах прыжка от `star`, по возрастанию ID.
    pub fn jump_targets(&self, star: StarId) -> Vec<StarId> {
        self.stars
            .keys()
            .copied()
            .filter(|&s| s != star && self.star_dist(star, s).is_some_and(|d| d <= JUMP_RANGE))
            .collect()
    }

    /// Центр камеры экрана системы при входе игрока и флаг «следовать».
    ///
    /// Для корабля локального игрока сейва, пока не посчитан ни один день, — камера из сейва (она не обязана стоять на
    /// корабле). Иначе — `Trunc(позиция корабля)`; у севшего на планету — позиция планеты, у пристыкованного — станции
    /// (камера сейва у игрока в станции — остаток прежнего места, `(0, 0)`). Корабля нет — `None`.
    pub fn camera_for(&self, player: PlayerId) -> Option<(i32, i32, bool)> {
        let ship = self.ships.get(&self.players.get(&player)?.ship)?;
        if let Some(c) = self.saved_camera
            && c.ship == ship.id
            && c.day == self.day
            && ship.in_space()
            && ship.docked.is_none()
        {
            return Some((c.x, c.y, c.follow));
        }
        let (x, y) = match ship.landed_on().and_then(|p| self.planets.get(&p)) {
            Some(p) => p.pos_at(0.0),
            None => (ship.x, ship.y),
        };
        Some((x as i32, y as i32, true))
    }

    /// Фоновые образы экрана системы игрока: его список, если корабль ещё в той же звезде;
    /// не вёл — образы сейва, если он в звезде локального игрока сейва. Пусто — список создаёт клиент.
    pub fn sky_for(&self, ship: ShipId) -> &[SpaceImage] {
        let Some(star) = self.ships.get(&ship).map(|s| s.star) else {
            return &[];
        };
        if let Some((at, list)) = self.skies.get(&ship) {
            return if *at == star { list } else { &[] };
        }
        let saver = self.local_ship.and_then(|id| self.ships.get(&id));
        if self.local_ship == Some(ship) || saver.is_none_or(|s| s.star == star) {
            &self.space_images
        } else {
            &[]
        }
    }

    /// Панель оружия экрана системы при входе игрока: у корабля локального
    /// игрока сейва в космосе, пока не посчитан ни один день, — из сейва; иначе убрана (взлёт её убирает, новая игра
    /// начинается на планете).
    pub fn panel_for(&self, player: PlayerId) -> bool {
        let Some(ship) = self
            .players
            .get(&player)
            .and_then(|p| self.ships.get(&p.ship))
        else {
            return false;
        };
        self.saved_camera.is_some_and(|c| {
            c.panel
                && c.ship == ship.id
                && c.day == self.day
                && ship.in_space()
                && ship.docked.is_none()
        })
    }

    pub fn ships_in_star(&self, star: StarId) -> impl Iterator<Item = &Ship> {
        self.ships
            .values()
            .filter(move |s| s.star == star && !s.in_hyper())
    }

    /// Звёзды в пределах прыжка корабля `ship` (дальность двигателя и бонусы; у корабля без снаряжения — `JUMP_RANGE`),
    /// на которые хватит топлива.
    pub fn jump_targets_of(&self, ship: ShipId) -> Vec<StarId> {
        let Some(s) = self.ships.get(&ship) else {
            return Vec::new();
        };
        self.stars
            .keys()
            .copied()
            .filter(|&t| {
                t != s.star
                    && self
                        .star_dist(s.star, t)
                        .is_some_and(|d| self.jump_reaches(s, d) && self.fuel_enough(s, d))
            })
            .collect()
    }

    /// Свёртка состояния мира: одинаковая у двух серверов, считавших одно и то же.
    pub fn digest(&self) -> u64 {
        let json = serde_json::to_vec(self).unwrap_or_default();
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in json {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
        h
    }
}

/// Настройки клиента игрока для скриптов: размер экрана и пары «ключ — значение» `CFG.TXT`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameOptions {
    pub res: (i32, i32),
    pub opts: BTreeMap<String, String>,
}

/// Два параметра личной партии, действуют и без подключения игрока.
/// Остальные настройки клиента (в том числе разрешение экрана) в сохранение не попадают.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PilotSettings {
    pub forsage_off: u8,
    pub max_news: u8,
}

impl Default for PilotSettings {
    fn default() -> Self {
        Self {
            forsage_off: crate::balance::FORSAGE_OFF,
            max_news: crate::balance::PLAYER_NEWS,
        }
    }
}

impl PilotSettings {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn from_options(options: &GameOptions) -> Self {
        let read = |key: &str, default: u8| {
            options
                .opts
                .get(key)
                .and_then(|v| v.trim().parse::<i32>().ok())
                .map_or(default, |v| {
                    v.clamp(0, i32::from(crate::balance::PLAYER_OPTION_MAX)) as u8
                })
        };
        let d = Self::default();
        Self {
            forsage_off: read("ForsageDeactivatePercent", d.forsage_off),
            max_news: read("MaxPlayerNews", d.max_news),
        }
    }
}

impl World {
    /// Клиент передаёт полный набор при входе и после «Применить». Для скриптов
    /// оставляем исходные строки, для хода мира — проверенные числа у корабля.
    pub fn set_game_options(&mut self, ship: ShipId, options: GameOptions) {
        if let Some(s) = self.ships.get_mut(&ship) {
            s.ai.pilot_settings = PilotSettings::from_options(&options);
            self.game_options.insert(ship, options);
        }
    }
}
