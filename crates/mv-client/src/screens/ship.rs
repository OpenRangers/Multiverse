use super::shop;
use super::shop_form::{Frame, Measure};
use crate::forms::{Event, Form, Rect};
use mv_proto::{CargoInfo, ItemInfo, MeView, ScanView, SlotsInfo};

/// Места оборудования схемы: вид → имя места.
const GEAR_SLOTS: [(u8, &str); 7] = [
    (43, "S_FuelTanks_0"),
    (44, "S_Engine_0"),
    (45, "S_Radar_0"),
    (46, "S_Scaner_0"),
    (47, "S_RepairRobot_0"),
    (48, "S_CargoHook_0"),
    (49, "S_DefGenerator_0"),
];
/// Ячеек полосы трюма (`S_0…S_5`) и склада (`Storage_0…20`, 3 × 7).
const HOLD_CELLS: usize = 6;
const STORAGE_CELLS: usize = 21;
const RH_COLS: usize = 5;
const RH_CELLS: usize = 55;
const RH_STEP: i32 = 42;
const RH_CELL: i32 = 40;

/// Что показывает экран корабля.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShipView {
    pub gear: Vec<ItemInfo>,
    pub artifacts: Vec<ItemInfo>,
    pub cargo: Vec<CargoInfo>,
    pub money: u64,
    /// Долг игрока.
    pub debt: u64,
    /// Склад игрока на этой планете (протокол 9).
    pub storage: Vec<ItemInfo>,
    /// Товар склада этого места (протокол 61): ячейки — после предметов склада.
    pub storage_goods: Vec<mv_proto::StorageGoods>,
    /// Число мест каждого вида по корпусу (протокол 11).
    pub slots: SlotsInfo,
    /// Цена продажи товара месту по видам 0…7 (рынок планеты; пусто — рынка нет).
    pub goods_sell: Vec<u32>,
    /// Товар вида 0…7 законен здесь (пусто — рынка нет): незаконный «продать всё» продаёт после вопроса.
    pub goods_legal: Vec<bool>,
    /// Свободное место (сервер) и скорость корабля — числа над схемой.
    pub free: i32,
    /// Масса корабля по миру (протокол 114); 0 — считать здесь ([`numbers`]).
    pub mass: i32,
    /// Защита и броня от мира (`MeView::defense`, у сканера и станции — из `ScanView`); нет — по предметам.
    pub defense: Option<(i32, i32)>,
    pub speed: f32,
    /// Корпус повреждён (прочность меньше полной) — кольцо повреждения в центре схемы.
    pub damaged: bool,
    /// Прочность корпуса меньше веса — корпус «требует ремонта».
    pub hull_short: bool,
    /// Награды корабля по порядку и число видимых (протокол 39) — полоса `RewardsImg` и экран наград.
    pub rewards: Vec<u8>,
    pub rewards_visible: i32,
    /// Комплектации: выбранная и непустые; `None` — чужой корабль (сканер).
    pub configs: Option<(u8, Vec<bool>)>,
    /// Форсаж: `Some(включён)` — у корпуса есть место форсажа; `None` — нет.
    pub afterburner: Option<bool>,
    pub capital: Option<mv_proto::CapitalInfo>,
    /// Форсаж включён, хоть места в корпусе уже и нет: `F` выключает его всегда.
    pub burning: bool,
    /// Свой корабль в обычном космосе (не на планете, не у станции, не в гипере): кнопка форсажа доступна.
    pub open_space: bool,
    /// Свой корабль в гипере: места схемы и ячейки трюма экран не перестраивают.
    pub hyper: bool,
    /// Обитаемая планета или станция: сокращения правой кнопки со складом и продажей, `Shift` не проверяется.
    pub service: bool,
    /// Подсвеченные цели для предмета или товара в руке — ответ сервера на [`ShipGrid::usability`].
    pub usable: Vec<u32>,
    /// Эмблема груза корабля экрана в карточке товара — ключ картинки.
    pub cargo_emblem: String,
    /// Усиленные артефакты (протокол 134): у годного рамка `…Ex` вместо `…n`.
    pub amplified: Vec<u32>,
    /// Порядок полосы трюма своего корабля от сервера (`MeView::hold`): с него полоса начинается после загрузки.
    pub order: Vec<(u8, u8, u32)>,
    /// Правило партии «одинаковые артефакты»: второй артефакт той же группы надевается.
    pub art_repeat: bool,
    /// Гипер или бой аркады без правила партии: щелчок по месту снаряжения — отказ раньше любого действия.
    pub gear_locked: bool,
}

/// Числа над схемой: масса, свободно, скорость, защита «P% + броня».
///
/// Масса — от мира; нет её — вес предметов, кроме корпуса (надетых и нет, с артефактами), плюс единицы товаров плюс масса корпуса
/// `Round(вес · (0,6 + 0,2·(уровень − 1)/7))`. Защита `P% + броня` — от мира (протокол 115: бонусы и кислота, как в
/// карточке корабля); нет её — `<Percent>` надетого генератора и `<HitProtect>` корпуса.
fn numbers(v: &ShipView, hand: Option<&Hand>) -> (i64, i32, i32, String) {
    let items: i64 = v
        .gear
        .iter()
        .filter(|g| g.kind != shop::HULL)
        .chain(v.artifacts.iter())
        .map(|g| i64::from(g.size))
        .sum();
    let goods: i64 = v.cargo.iter().map(|c| i64::from(c.count)).sum();
    let hull = v.gear.iter().find(|g| g.installed && g.kind == shop::HULL);
    let hull_mass = hull.map_or(0, |h| {
        let k = 0.6 + 0.2 * f64::from(h.tech.saturating_sub(1)) / 7.0;
        (f64::from(h.size) * k).round() as i64
    });
    let stat = |it: Option<&ItemInfo>, label: &str| {
        it.and_then(|i| i.stats.iter().find(|s| s.label == label))
            .map_or(0.0, |s| s.value)
    };
    let generator = v.gear.iter().find(|g| g.installed && g.kind == 49);
    let def = match v.defense {
        Some((p, a)) => format!("{p}% + {a}"),
        None => format!(
            "{}% + {}",
            stat(generator, "Percent").round() as i64,
            stat(hull, "HitProtect").round() as i64
        ),
    };
    // Взятое с корабля временно освобождает место. Склад в вес не входил.
    // Для изменённой бонусами массы оставляем расчёт мира: коэффициентов в виде нет.
    let held = match hand {
        Some(Hand::Item {
            it,
            from: Src::Hold | Src::Slot(_),
        }) if it.kind != shop::HULL => it.size,
        Some(Hand::Goods {
            count,
            store: false,
            ..
        }) => i32::try_from(*count).unwrap_or(i32::MAX),
        _ => 0,
    };
    let base = items + goods + hull_mass;
    let mass = if v.mass > 0 && i64::from(v.mass) != base {
        i64::from(v.mass)
    } else {
        base - i64::from(held)
    };
    (
        mass,
        v.free.saturating_add(held),
        v.speed.round() as i32,
        def,
    )
}

impl ShipView {
    /// Надет годный двигатель — без него форсаж не включить и огонёк не горит.
    fn engine_ok(&self) -> bool {
        (self.gear.iter()).any(|g| g.installed && !g.broken && !g.unfit && g.kind == shop::ENGINE)
    }

    /// Огонёк форсажа. У чужого корабля годность двигателя уже учёл сервер: [`ItemInfo::unfit`] там — по
    /// знаниям смотрящего.
    fn burn_light(&self) -> bool {
        self.afterburner == Some(true) && (self.configs.is_none() || self.engine_ok())
    }

    /// Форсаж можно включить: есть место форсажа, двигатель годен, корабль в обычном космосе.
    fn can_burn(&self) -> bool {
        self.afterburner.is_some() && self.open_space && self.engine_ok()
    }

    /// `F`: включить — [`Self::can_burn`]; выключить — всегда, и на экране корабля, и на карте системы.
    pub fn burn_key(&self) -> bool {
        self.can_burn() || self.burning
    }
}

/// Кольцо «повреждение» в центре схемы: прочность корпуса к его размеру не
/// больше 0,2, иначе обычное кольцо. Состояние фиксируется при открытии экрана и его перестройке.
pub fn ring_damage(hull: i32, hull_max: i32) -> bool {
    hull_max > 0 && f64::from(hull) / f64::from(hull_max) <= 0.2
}

/// Вид экрана корабля из вида игрока.
pub fn view(me: &MeView) -> ShipView {
    ShipView {
        gear: me.gear.clone(),
        artifacts: me.artifacts.clone(),
        cargo: me.cargo.clone(),
        money: u64::from(me.money),
        debt: me.debt,
        storage: me.storage.clone(),
        storage_goods: me.storage_goods.clone(),
        slots: me.slots,
        goods_sell: me
            .planet
            .as_ref()
            .map(|p| p.goods.iter().map(|g| g.sell).collect())
            .unwrap_or_default(),
        goods_legal: me
            .planet
            .as_ref()
            .map(|p| p.goods.iter().map(|g| g.legal).collect())
            .unwrap_or_default(),
        free: me.free_space,
        mass: me.mass,
        defense: me.defense,
        speed: me.speed,
        damaged: ring_damage(me.hull, me.hull_max),
        hull_short: me.hull < me.hull_max,
        rewards: me.rewards.clone(),
        rewards_visible: me.rewards_visible,
        configs: Some((me.config_sel, me.configs_set.clone())),
        capital: me.capital.clone().map(|mut c| {
            c.bridge_available &= me.hyper_to.is_none();
            c
        }),
        afterburner: me.forsage_slot.then_some(me.afterburner),
        burning: me.afterburner,
        hyper: me.hyper_to.is_some(),
        open_space: me.landed_on.is_none() && me.docked.is_none() && me.hyper_to.is_none(),
        service: me.docked.is_some() || me.landed_on.is_some() && me.wild.is_none(),
        usable: me.usable.clone(),
        cargo_emblem: me.cargo_emblem.clone(),
        amplified: me.amp_arts.clone(),
        order: me.hold.clone(),
        art_repeat: me.art_repeat,
        gear_locked: me.gear_locked,
    }
}

/// Вид экрана корабля станции: схема, места, артефакты, трюм, корпус и награды —
/// станции; деньги и склад — игрока (его склад у этой станции); комплектаций нет.
pub fn station_view(me: &MeView, s: &ScanView) -> ShipView {
    ShipView {
        gear: s.gear.clone(),
        artifacts: s.artifacts.clone(),
        cargo: s.cargo.clone(),
        slots: s.slots,
        free: s.free_space,
        mass: s.mass,
        defense: Some((s.defense, s.armor)),
        speed: s.speed,
        damaged: ring_damage(s.hull, s.hull_max),
        hull_short: s.hull < s.hull_max,
        rewards: s.rewards.clone(),
        rewards_visible: s.rewards_visible,
        configs: None,
        afterburner: s.slots.forsage.then_some(s.afterburner),
        burning: false,
        open_space: false,
        amplified: Vec::new(),
        cargo_emblem: s.cargo_emblem.clone(),
        capital: None,
        order: Vec::new(),
        ..view(me)
    }
}

/// Вид экрана сканера из ответа сервера: денег, склада и цен нет; центр схемы «повреждённый»
/// при прочности корпуса не больше 0,2 его веса.
pub fn scan_view(s: &ScanView) -> ShipView {
    ShipView {
        gear: s.gear.clone(),
        artifacts: s.artifacts.clone(),
        cargo: s.cargo.clone(),
        slots: s.slots,
        free: s.free_space,
        mass: s.mass,
        defense: Some((s.defense, s.armor)),
        speed: s.speed,
        damaged: ring_damage(s.hull, s.hull_max),
        hull_short: s.hull < s.hull_max,
        rewards: s.rewards.clone(),
        // Число видимых сканер не учитывает: полоса — по всему списку.
        rewards_visible: s.rewards.len() as i32,
        amplified: s.amplified.clone(),
        cargo_emblem: s.cargo_emblem.clone(),
        // Лампа `ForsageLight` — форсаж цели включён и двигатель годен; кнопка серая.
        afterburner: Some(s.afterburner),
        ..ShipView::default()
    }
}

/// Ячейка трюма: стопка товара, не надетый предмет или дыра.
#[derive(Clone, Debug, PartialEq)]
// Ячеек трюма — десятки: разница размеров вариантов не важна.
#[allow(clippy::large_enum_variant)]
pub enum Hold {
    Goods {
        kind: u8,
        count: u32,
    },
    Item(ItemInfo),
    /// Пустая ячейка: дыра полосы от взятого предмета или свободная клетка раскрытого трюма.
    Hole,
}

/// Запись трюма без содержимого: вид товара или номер предмета — по ней ячейка узнаёт своего жильца.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HoldKey {
    Goods(u8),
    Item(u32),
}

impl Hold {
    /// Чья ячейка; дыра — `None`.
    fn key(&self) -> Option<HoldKey> {
        match self {
            Hold::Goods { kind, .. } => Some(HoldKey::Goods(*kind)),
            Hold::Item(it) => Some(HoldKey::Item(it.id)),
            Hold::Hole => None,
        }
    }
}

/// Снаряжение `eq` — усилитель артефакта `art`: по виду, чьё действие у артефакта.
fn amp_for(eq: &ItemInfo, art: &ItemInfo) -> bool {
    art.art_kind
        .is_some_and(|k| k < 64 && eq.amp & (1 << k) != 0)
}

/// Запись карточки товара: вид, единицы — «вес», общая цена покупки — цена, эмблема груза корабля экрана;
/// `place` 0 — трюм, 1 — склад (своё число в номере, чтобы смена места меняла карточку).
fn goods_card(v: &ShipView, kind: u8, count: u32, cost: u32, place: u32) -> ItemInfo {
    ItemInfo {
        id: u32::MAX - u32::from(kind) - place * 16,
        kind,
        size: i32::try_from(count).unwrap_or(i32::MAX),
        price: cost,
        maker: 6,
        emblem: Some(v.cargo_emblem.clone()),
        ..ItemInfo::default()
    }
}

/// Транклюкатор (вид 25): «продать всё» продаёт его после вопроса `FormShip.SellItemQuestion`.
pub const TRANSCLUCATOR: u8 = 25;

/// Шаг «продать всё» после вопроса о сумме: продажа; продажа после вопроса о предмете (транклюкатор, `<Item>`
/// — его имя); незаконный здесь товар (вопрос `FormGS.NotPermitGoods` — один на всю продажу).
#[derive(Clone, Debug, PartialEq)]
pub enum SellStep {
    Sell(ShipCmd),
    Ask(ShipCmd, Box<ItemInfo>),
    Illegal(ShipCmd),
}

/// Предмет с ценой продажи — цена и шаг продажи; с запретом выброса «продать всё» пропускает и тот, у кого слот
/// «продажа» открыт флагом скрипта.
fn item_step(it: &ItemInfo) -> Option<(u32, SellStep)> {
    let p = it.sell.filter(|_| it.no_drop == 0)?;
    let cmd = ShipCmd::SellItem { id: it.id };
    Some((
        p,
        if it.kind == TRANSCLUCATOR {
            SellStep::Ask(cmd, Box::new(it.clone()))
        } else {
            SellStep::Sell(cmd)
        },
    ))
}

/// Клавиши при щелчке правой кнопкой.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
}

/// Откуда взят предмет в руке.
#[derive(Clone, Debug, PartialEq)]
pub enum Src {
    /// Место схемы (имя места).
    Slot(String),
    Hold,
    Storage,
}

/// Что в руке и откуда взято. Товар: `store` — взят со склада, иначе из трюма.
#[derive(Clone, Debug, PartialEq)]
// «Рука» одна на экран и живёт недолго: разница размеров вариантов не важна.
#[allow(clippy::large_enum_variant)]
pub enum Hand {
    Item { it: ItemInfo, from: Src },
    Goods { kind: u8, count: u32, store: bool },
}

impl Hand {
    fn own_hull(&self) -> bool {
        matches!(self, Hand::Item { it, from: Src::Slot(_) } if it.kind == shop::HULL)
    }

    fn key(&self) -> HoldKey {
        match self {
            Hand::Item { it, .. } => HoldKey::Item(it.id),
            Hand::Goods { kind, .. } => HoldKey::Goods(*kind),
        }
    }

    /// Запись трюма, которую держит рука: взятое с корабля (склад своих ячеек трюма не занимает).
    fn own_key(&self) -> Option<HoldKey> {
        if self.own_hull() {
            // Взятый корпус по-прежнему надет и не занимает ячейку трюма.
            return None;
        }
        match self {
            Hand::Item {
                from: Src::Storage, ..
            }
            | Hand::Goods { store: true, .. } => None,
            _ => Some(self.key()),
        }
    }
}

/// Куда встанет запись, когда придёт в трюм: ячейка полосы или клетка
/// раскрытого трюма.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    Strip(usize),
    Grid(usize),
}

/// Что сделать с ячейками трюма, когда щелчок состоялся (окно количества могло его отложить или отменить).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    /// Положить `key` в показанную ячейку `cell`; `swap` — жилец клетки раскрытого трюма переходит в руку.
    Put {
        key: HoldKey,
        cell: usize,
        swap: bool,
    },
    /// Убрать дыры полосы: слоты сервисного центра, «Полный ремонт», шлюз, укладка взятого с корабля на склад.
    Squeeze,
}

/// Предмет `id` на корабле (надетый, артефакт, в трюме) или на складе этого места.
fn item_in(v: &ShipView, id: u32) -> Option<&ItemInfo> {
    v.gear
        .iter()
        .chain(&v.artifacts)
        .chain(&v.storage)
        .find(|i| i.id == id)
}

/// Взятое в руку всё ещё есть там, откуда его можно положить: предмет — на корабле или складе, товар — в трюме или на
/// складе этого места.
fn hand_still(v: &ShipView, h: &Hand) -> bool {
    match h {
        Hand::Item { it, .. } if h.own_hull() => v
            .gear
            .iter()
            .any(|i| i.id == it.id && i.installed && i.no_drop == 0),
        Hand::Item { it, .. } => item_in(v, it.id).is_some(),
        Hand::Goods {
            kind, store: true, ..
        } => v
            .storage_goods
            .iter()
            .any(|g| g.kind == *kind && g.count > 0),
        Hand::Goods { kind, .. } => v.cargo.get(usize::from(*kind)).is_some_and(|c| c.count > 0),
    }
}

/// Что экран корабля просит у сервера.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShipCmd {
    Install {
        id: u32,
        on: bool,
    },
    /// Поставить в место `slot` с заменой.
    Place {
        id: u32,
        slot: u8,
    },
    Drop {
        id: u32,
    },
    /// Товар в шлюз — стопка целиком.
    DropGoods {
        kind: u8,
        count: u32,
    },
    /// На склад места: `cell` — в эту ячейку со вставкой (протокол 99), `None` — в наименьшую свободную.
    ToStorage {
        id: u32,
        cell: Option<i32>,
    },
    /// Со склада в трюм; `ask` — стопку больше одной единицы сперва окном количества: обмен в
    /// клетке раскрытого трюма и правая кнопка с `Alt` — всей стопкой, без окна.
    FromStorage {
        id: u32,
        ask: bool,
    },
    /// Стопка со склада на предмет трюма `onto`: окно `FromStorageItem`, часть сливается с целью,
    /// если годна (решает мир, протокол 133).
    FromStorageOnto {
        id: u32,
        onto: u32,
    },
    SwapHull {
        id: u32,
    },
    /// Запись товара склада (взятая в руку) — в ячейку `cell` (протокол 99).
    StoredGoodsAt {
        kind: u8,
        cell: i32,
    },
    SortStorage(mv_core::ml::StorageSort),
    SellItem {
        id: u32,
    },
    SellGoods {
        kind: u8,
        count: u32,
    },
    /// Продать товар прямо со склада места.
    SellStoredGoods {
        kind: u8,
        count: u32,
    },
    /// Выбросить товар прямо со склада места в шлюз.
    DropStoredGoods {
        kind: u8,
        count: u32,
    },
    /// Выбрать комплектацию `k`; `hand` — предмет в руке: в наборах не
    /// участвует.
    ComplPick {
        k: u8,
        install: bool,
        hand: Option<u32>,
    },
    RepairItem {
        id: u32,
    },
    /// «Полный ремонт»; `hand` — предмет в руке: не чинится, а после починки сам встаёт на место.
    RepairAll {
        hand: Option<u32>,
    },
    /// Слот 3 «зарядка / заправка»: `n` единиц предмету `id`; `ask` (`Ctrl`) — сначала окно
    /// количества с начальным `n`.
    Refill {
        id: u32,
        n: u32,
        ask: bool,
    },
    /// Товар из трюма на склад и со склада в трюм: `ask` — стопку больше одной штуки сначала
    /// окном количества; перенос «всё» — без окна. `cell` — на склад в эту ячейку (протокол 99).
    GoodsToStorage {
        kind: u8,
        count: u32,
        ask: bool,
        cell: Option<i32>,
    },
    GoodsFromStorage {
        kind: u8,
        count: u32,
        ask: bool,
        /// Отпущен на предмет трюма с этим номером — после окна количества событие 21.
        onto: Option<u32>,
    },
    /// Применить артефакт `id` вида `kind` — панель «использовать».
    Use {
        id: u32,
        kind: u8,
    },
    /// Вживить микромодуль `module` в предмет `item` — после вопроса `text` («да» — команда).
    Implant {
        module: u32,
        item: u32,
        text: String,
    },
    /// Предмет из руки на предмет `target` — события 19, 20; итог и обычное действие — у мира.
    ItemOnItem {
        hand: u32,
        target: u32,
    },
    /// Товар из руки на предмет `target` — событие 21; `store` — товар со склада.
    GoodsOnItem {
        kind: u8,
        count: u32,
        target: u32,
        store: bool,
    },
    /// Транклюкатор лёг из руки в ячейку трюма (`hold`) или склада: хозяином дрона внутри становится игрок или никто. Следом за переносом; кнопки «всё из трюма на склад» и «всё со склада в трюм» его не шлют.
    HandPut {
        id: u32,
        hold: bool,
    },
    /// Правая кнопка по предмету склада: на место `slot`, прежний предмет места — на склад, в ту же ячейку.
    PlaceStored {
        id: u32,
        slot: u8,
    },
    /// Последней после правой кнопки по складу: опустевшая ячейка `cell` закрывается сдвигом.
    StoreShift {
        cell: i32,
    },

    /// Предмет корабля прошёл через руку и вернулся: в конец списка, `slot` — место, с которого он снят.
    HandBack {
        id: u32,
        slot: Option<u8>,
    },
    /// Предмет из руки на предмет трюма после отказа в вопросе о переливе или вживлении.
    HoldPut {
        hand: u32,
        target: u32,
    },
    /// «Всё со склада в трюм» и «всё из трюма на склад»: порядок обхода — у мира, рука не участвует.
    AllFromStorage {
        hand: mv_core::ml::ShipHand,
    },
    AllToStorage {
        hand: mv_core::ml::ShipHand,
    },
    /// Продать товар из руки: `count` штук, остаток — в трюме игрока; `store` — взят со склада.
    SellHandGoods {
        kind: u8,
        count: u32,
        store: bool,
    },
}

/// Перенос `cmds` предмета `it` рукой в ячейку трюма (`hold`) или склада; у транклюкатора — с новым хозяином дрона.
fn hand_put(it: &ItemInfo, hold: bool, mut cmds: Vec<ShipCmd>) -> Vec<ShipCmd> {
    if it.kind == TRANCLUCATOR {
        cmds.push(ShipCmd::HandPut { id: it.id, hold });
    }
    cmds
}

/// Годная стопка: вид и блок те же; у протоплазмы серия — в имени.
fn same_stack(a: &ItemInfo, b: &ItemInfo) -> bool {
    a.stack.is_some() && b.stack.is_some() && (a.kind, &a.name) == (b.kind, &b.name)
}

/// Стопка `id` вольётся в стопку `onto`: ни звука, ни перестройки.
pub(super) fn merges(v: &ShipView, id: u32, onto: u32) -> bool {
    (item_in(v, id).zip(item_in(v, onto))).is_some_and(|(a, b)| same_stack(a, b))
}

/// Артефакт-транклюкатор.
const TRANCLUCATOR: u8 = 25;

/// Микромодуль.
const MODULE: u8 = 71;
/// Бесполезный предмет (сценарный груз).
const USELESS: u8 = 70;
/// Цистерна.
const CISTERN: u8 = 72;

/// Вопрос при переливе топлива: задаётся при любом щелчке левой, выдвинут ли склад — неважно.
fn pour_key(source: &ItemInfo, target: &ItemInfo, slot: bool) -> Option<&'static str> {
    if source.id == target.id || source.tank?.0 == 0 {
        return None;
    }
    let (fuel, cap) = target.tank?;
    if fuel >= cap {
        return None;
    }
    match (source.kind, target.kind) {
        (72, 43) => Some("Items.Cistern.ToFuelTanks"),
        (43, 72) if !slot => Some("Items.Cistern.FromFuelTanks"),
        (72, 72) | (43, 43) if !slot => Some("Items.Cistern.Merge"),
        _ => None,
    }
}

fn drop_on_item(hand: &Hand, slot: Option<&str>, target: Option<&ItemInfo>) -> Option<ShipCmd> {
    let t = target?;
    let art_slot = slot.is_some_and(|n| n.starts_with("Art"));
    match hand {
        Hand::Item { it, from } => {
            if it.id == t.id || (it.kind == MODULE && it.fits.contains(&t.id)) {
                return None;
            }
            let event = match slot {
                Some(n) => {
                    *from != Src::Slot(n.to_string())
                        && (n == "S_Hull_0"
                            || if art_slot {
                                !wearable_art(it.kind)
                            } else {
                                !fits(it, n)
                            })
                }
                None => it.kind != shop::HULL,
            };
            event.then_some(ShipCmd::ItemOnItem {
                hand: it.id,
                target: t.id,
            })
        }
        Hand::Goods { .. } if art_slot => None,
        Hand::Goods {
            kind,
            count,
            store: true,
        } if slot.is_none() => Some(ShipCmd::GoodsFromStorage {
            kind: *kind,
            count: *count,
            ask: true,
            onto: Some(t.id),
        }),
        Hand::Goods { kind, count, store } => Some(ShipCmd::GoodsOnItem {
            kind: *kind,
            count: *count,
            target: t.id,
            store: *store,
        }),
    }
}

/// Предметы с применением, которые сервер выполняет: транклюкатор (25, выпуск дрона в космосе),
/// противоракетный (31), «Чёрная дыра» (35) и бесполезный предмет с кодом. Передатчик, карта сокровищ и скриптовые тексты применения — дальше.
pub fn usable(it: &ItemInfo) -> bool {
    it.usable || matches!(it.kind, 23 | 25 | 31 | 35)
}

/// Орудие: обычные виды 50…67 и своё орудие мода 68.
fn is_weapon(kind: u8) -> bool {
    matches!(kind, 50..=68)
}

/// Места схемы с предметами: имя места → надетый предмет. Орудия и артефакты — по своему месту (`ItemInfo.place`).
pub fn slots(v: &ShipView) -> Vec<(String, Option<ItemInfo>)> {
    let worn = |k: u8| v.gear.iter().find(|g| g.installed && g.kind == k).cloned();
    let mut out: Vec<(String, Option<ItemInfo>)> = vec![("S_Hull_0".into(), worn(shop::HULL))];
    out.extend(GEAR_SLOTS.iter().map(|&(k, n)| (n.to_string(), worn(k))));
    let weapons = v.gear.iter().filter(|g| g.installed && is_weapon(g.kind));
    out.extend(
        by_place(weapons, 5)
            .into_iter()
            .enumerate()
            .map(|(i, it)| (format!("S_Weapon_{i}"), it)),
    );
    let arts = v.artifacts.iter().filter(|a| a.installed);
    out.extend(
        by_place(arts, usize::from(v.slots.artifacts.clamp(4, 32)))
            .into_iter()
            .enumerate()
            .map(|(i, it)| (format!("Art{i}"), it)),
    );
    out
}

/// Надетые по местам (`ItemInfo.place`); без номера или на занятом номере — в первые свободные места по порядку.
fn by_place<'a>(items: impl Iterator<Item = &'a ItemInfo>, n: usize) -> Vec<Option<ItemInfo>> {
    let mut out: Vec<Option<ItemInfo>> = vec![None; n];
    let mut rest = Vec::new();
    for it in items {
        match it.place.map(usize::from) {
            Some(p) if p < n && out[p].is_none() => out[p] = Some(it.clone()),
            _ => rest.push(it.clone()),
        }
    }
    let mut rest = rest.into_iter();
    for o in out.iter_mut().filter(|o| o.is_none()) {
        *o = rest.next();
    }
    out
}

/// Номер места внутри рода: `S_Weapon_3` → 3, `Art1` → 1, прочие места — 0.
fn place_no(slot: &str) -> u8 {
    slot.strip_prefix("S_Weapon_")
        .or_else(|| slot.strip_prefix("Art"))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// Есть ли место в корпусе; все нули — сервер мест не прислал, места есть все.
fn has_place(s: &SlotsInfo, slot: &str) -> bool {
    if *s == SlotsInfo::default() {
        return true;
    }
    let n = match slot {
        "S_Hull_0" => 1,
        "S_FuelTanks_0" => s.tank,
        "S_Engine_0" => s.engine,
        "S_Radar_0" => s.radar,
        "S_Scaner_0" => s.scanner,
        "S_RepairRobot_0" => s.droid,
        "S_CargoHook_0" => s.hook,
        "S_DefGenerator_0" => s.defense,
        _ if slot.starts_with("S_Weapon_") => s.weapons,
        _ => s.artifacts,
    };
    place_no(slot) < n
}

/// Артефакт надевается щелчком по месту: передатчик, бомба, транклюкатор и «Чёрная
/// дыра» — нет.
fn wearable_art(kind: u8) -> bool {
    matches!(kind, 8..=22 | 26..=34 | 36..=41)
}

/// Артефакты одной группы запрета «двойных».
fn same_group(a: &ItemInfo, b: &ItemInfo) -> bool {
    match (&a.art_group, &b.art_group) {
        (Some(a), Some(b)) => a == b,
        _ => a.kind == b.kind,
    }
}

/// Подходит ли предмет к месту: тот же вид, орудие — к любому месту орудий, надеваемый артефакт — к
/// месту артефакта; корпус — к месту корпуса (берётся только со склада).
fn fits(it: &ItemInfo, slot: &str) -> bool {
    if slot == "S_Hull_0" {
        return it.kind == shop::HULL;
    }
    if slot.starts_with("Art") {
        return wearable_art(it.kind);
    }
    if slot.starts_with("S_Weapon_") {
        return is_weapon(it.kind);
    }
    GEAR_SLOTS.iter().any(|&(k, n)| n == slot && k == it.kind)
}

/// Трюм по порядку: товары по стопке на вид, затем не надетые предметы (кроме корпуса) и артефакты.
pub fn hold(v: &ShipView) -> Vec<Hold> {
    let mut out: Vec<Hold> = v
        .cargo
        .iter()
        .enumerate()
        .filter(|(_, c)| c.count > 0)
        .map(|(k, c)| Hold::Goods {
            kind: k as u8,
            count: c.count,
        })
        .collect();
    out.extend(
        v.gear
            .iter()
            .filter(|g| !g.installed && g.kind != shop::HULL)
            .chain(v.artifacts.iter().filter(|a| !a.installed))
            .cloned()
            .map(Hold::Item),
    );
    out
}

/// Трюм без дыр в том порядке, в каком его разложил игрок.
pub fn hold_ordered(v: &ShipView) -> Vec<Hold> {
    compact(&strip_keep(&hold_saved(v), &hold(v), &[], &[]))
}

/// Дыры в конце списка ячеек убираются всегда.
fn trim_holes(list: &mut Vec<Hold>) {
    while matches!(list.last(), Some(Hold::Hole)) {
        list.pop();
    }
}

/// Без дыр, по порядку.
fn compact(list: &[Hold]) -> Vec<Hold> {
    list.iter().filter(|h| h.key().is_some()).cloned().collect()
}

/// Перестройка полосы трюма при обновлении экрана: ячейка, чей товар или
/// предмет ещё в трюме, остаётся на месте (у товара — новое число); товар без ячейки встаёт **в начало** (у собранного
/// заново списка виды идут с конца: медикаменты раньше продуктов), предмет или артефакт без ячейки — в конец. Дыры
/// остаются, кроме последних; ушедшее из руки (`left`) оставляет дыру, прочее пропавшее (товар с числом 0, проданный
/// предмет) — нет, следующие сдвигаются к началу. `skip` — записи, которым ячейка сейчас не нужна (в руке, в пути).
fn strip_keep(prev: &[Hold], fresh: &[Hold], left: &[HoldKey], skip: &[HoldKey]) -> Vec<Hold> {
    let mut out: Vec<Hold> = prev
        .iter()
        .filter_map(|h| {
            let Some(k) = h.key() else {
                return Some(Hold::Hole);
            };
            (fresh.iter().find(|f| f.key() == Some(k)).cloned())
                .or_else(|| left.contains(&k).then_some(Hold::Hole))
        })
        .collect();
    trim_holes(&mut out);
    for f in homeless(&out, fresh, skip) {
        match f {
            Hold::Goods { .. } => out.insert(0, f),
            _ => out.push(f),
        }
    }
    out
}

/// Полоса трюма в порядке сохранения (`ShipView::order`); чего в порядке нет — добавит [`strip_keep`].
fn hold_saved(v: &ShipView) -> Vec<Hold> {
    let all = hold(v);
    v.order
        .iter()
        .filter_map(|&(k, goods, id)| {
            all.iter()
                .find(|h| match h {
                    Hold::Goods { kind, .. } => k == 1 && *kind == goods,
                    Hold::Item(it) => k >= 2 && it.id == id,
                    Hold::Hole => false,
                })
                .cloned()
        })
        .collect()
}

/// Записи трюма без ячейки в `list`, кроме `skip`.
fn homeless(list: &[Hold], fresh: &[Hold], skip: &[HoldKey]) -> Vec<Hold> {
    fresh
        .iter()
        .filter(|f| {
            !list.iter().any(|h| h.key() == f.key()) && !f.key().is_some_and(|k| skip.contains(&k))
        })
        .cloned()
        .collect()
}

/// Клетки раскрытого трюма при обновлении: у каждой записи свой номер, ушедшая оставляет свою клетку
/// пустой. Новый предмет — в наименьшую свободную, товар нового вида — в клетку 0, а кто был в ней — в наименьшую
/// свободную.
fn grid_keep(prev: &[Hold], fresh: &[Hold], skip: &[HoldKey]) -> Vec<Hold> {
    let mut out: Vec<Hold> = prev
        .iter()
        .map(|h| {
            (fresh.iter())
                .find(|f| h.key().is_some() && f.key() == h.key())
                .cloned()
                .unwrap_or(Hold::Hole)
        })
        .collect();
    for f in homeless(&out, fresh, skip) {
        if matches!(f, Hold::Goods { .. }) && !out.is_empty() {
            let old = std::mem::replace(&mut out[0], f);
            grid_add(&mut out, old);
        } else {
            grid_add(&mut out, f);
        }
    }
    trim_holes(&mut out);
    out
}

/// В наименьшую свободную клетку.
fn grid_add(list: &mut Vec<Hold>, e: Hold) {
    if e.key().is_none() {
        return;
    }
    match list.iter().position(|h| h.key().is_none()) {
        Some(i) => list[i] = e,
        None => list.push(e),
    }
}

/// Освободить прежнюю ячейку записи `e` и дополнить список дырами до ячейки `c`.
fn make_room(list: &mut Vec<Hold>, e: &Hold, c: usize) {
    for h in list.iter_mut().filter(|h| h.key() == e.key()) {
        *h = Hold::Hole;
    }
    while list.len() <= c {
        list.push(Hold::Hole);
    }
}

/// Положить запись в ячейку `c` полосы: занята — вставка перед ней; дыра — в неё,
/// и следующая дыра убирается; правее конца — список дополняется дырами. Своя прежняя ячейка становится дырой.
fn strip_put(list: &mut Vec<Hold>, e: Hold, c: usize) {
    make_room(list, &e, c);
    if list[c].key().is_none() {
        list[c] = e;
        if list.get(c + 1).is_some_and(|h| h.key().is_none()) {
            list.remove(c + 1);
        }
    } else {
        list.insert(c, e);
    }
    trim_holes(list);
}

/// Часть товара `key` со склада щелчком по ячейке `c` полосы, а такой вид в ней уже есть: прежняя
/// ячейка правее — товар в щёлкнутой, прежняя удаляется; левее — в щёлкнутом месте ничего, на прежнем дыра, товар в начале.
fn strip_part(list: &mut Vec<Hold>, key: HoldKey, c: usize) {
    let Some(was) = list.iter().position(|h| h.key() == Some(key)) else {
        return;
    };
    if was < c {
        let e = std::mem::replace(&mut list[was], Hold::Hole);
        list.insert(0, e);
    } else if was > c {
        let e = list[was].clone();
        if list[c].key().is_some() {
            list.insert(c, e);
        } else {
            list[c] = e;
            if list.get(c + 1).is_some_and(|h| h.key().is_none()) {
                list.remove(c + 1);
            }
        }
        if let Some(was) = list.iter().rposition(|h| h.key() == Some(key)) {
            list.remove(was);
        }
    }
    trim_holes(list);
}

/// То же в раскрытом трюме: товар — в клетке 0, её жилец — в наименьшей свободной.
fn grid_part(list: &mut Vec<Hold>, key: HoldKey) {
    let Some(was) = list.iter().position(|h| h.key() == Some(key)) else {
        return;
    };
    let e = std::mem::replace(&mut list[was], Hold::Hole);
    let old = std::mem::replace(&mut list[0], e);
    grid_add(list, old);
    trim_holes(list);
}

/// Положить запись в клетку `c` раскрытого трюма; прежний жилец клетки — итог.
fn grid_put(list: &mut Vec<Hold>, e: Hold, c: usize) -> Option<Hold> {
    make_room(list, &e, c);
    let old = std::mem::replace(&mut list[c], e);
    trim_holes(list);
    old.key().is_some().then_some(old)
}

/// Трюм экрана сканера: товары 0…7, не надетые предметы (без корпуса), не надетые артефакты.
/// Надетые занимают в конце пустые ячейки: в число для листания игра считает и их.
pub fn hold_scan(v: &ShipView) -> Vec<Hold> {
    let mut out = hold(v);
    let worn = v.artifacts.iter().filter(|a| a.installed).count();
    out.extend(std::iter::repeat_n(Hold::Hole, worn));
    out
}

/// Значок товара в трюме — `Bm.Items.2<вид>`, тот же, что у товара на складе, не картинка строки
/// торговли.
fn goods_icon(kind: u8) -> Option<String> {
    super::planet_ui::goods_icon_key(kind)
}

/// Зона мыши экрана корабля.
#[derive(Clone, Debug, PartialEq)]
enum Zone {
    Slot(String),
    Hold(usize),
    Storage(usize),
    Gate,
    /// Зона `UseZone` выехавшей панели «использовать».
    Use,
}

/// Кадров полосы сервиса `SC_Slot<n>_Anim`: 10 кадров 145×42.
const SLOT_FRAMES: u8 = 10;
/// Шаг выезда и уезда полосы, мс.
const SLOT_STEP_MS: u64 = 20;

/// Шаг полосы сервиса: к открытию — кадр + 1 до 9, к закрытию — кадр − 1 до 0.
pub fn slot_step(frame: u8, open: bool) -> u8 {
    if open {
        (frame + 1).min(SLOT_FRAMES - 1)
    } else {
        frame.saturating_sub(1)
    }
}

/// Уход мыши останавливает часы, но оставляет последний кадр.
#[derive(Default)]
struct SlotAnim {
    elapsed: u64,
    last: Option<u64>,
    frame: u32,
    item: u32,
}
impl SlotAnim {
    fn tick(&mut self, over: bool, now: u64) {
        if let Some(t) = self.last.take()
            && over
        {
            self.elapsed += now.saturating_sub(t);
        }
        self.last = over.then_some(now);
    }
}

/// Рука, ушедшая серверу командой: при отказе и при итоге 2 события «предмет на предмет» предмет остаётся в ней.
struct Sent {
    hand: Hand,
    /// Что рука взяла тем же щелчком обменом: если предмет остался в руке, обмена не было.
    over: Option<HoldKey>,
    /// Ячейки трюма до укладки.
    hold: Vec<Hold>,
    grid: Vec<Hold>,
    /// Команда принята: отказ другой команды её уже не касается.
    done: bool,
    /// Чей экран: [`ShipGrid::ship`].
    ship: Option<u32>,
    /// До ответа было ещё действие: щелчка уже не отменить, предмет возвращается на место.
    moved: bool,
}

/// Товар, отпущенный на предмет трюма: до итога события 21 помнятся ячейки.
struct GoodsSent {
    /// Ячейки трюма до укладки.
    hold: Vec<Hold>,
    grid: Vec<Hold>,
    /// Предмет под товаром: в раскрытом трюме рука могла взять его обменом.
    target: u32,
    /// Сокращение `Alt` + правая: перестройка в конце — своя.
    short: bool,
}

/// Сколько ушедших рук помнится: принятые без события «предмет на предмет» ответа больше не ждут.
const SENT_MAX: usize = 16;

/// Экран корабля на форме: что где лежит и что в руке.
#[derive(Default)]
pub struct ShipGrid {
    /// Полосы сервиса 1…3: открыта ли (есть цена), кадр выезда 0…9 и время прошлого шага. Открытость ставит
    /// показ формы (`&self`), поэтому — `Cell`.
    slot_want: std::cell::Cell<[bool; 3]>,
    slot_frame: [u8; 3],
    slot_t: Option<u64>,
    view: ShipView,
    ring_on_open: Option<bool>,
    /// Начало анимации кольца: с открытия или перестройки она идёт с первого кадра (ставит первый тик).
    ring_t: Option<u64>,
    /// После действия кольцо выберется заново по первым новым данным корабля.
    ring_wait: bool,
    item_anim: std::collections::HashMap<String, SlotAnim>,
    slots: Vec<(String, Option<ItemInfo>)>,
    /// Ячейки полосы трюма и клетки раскрытого трюма: номера свои у каждого.
    hold: Vec<Hold>,
    /// Полоса — своего корабля; нет — своя начнётся с порядка сервера ([`ShipView::order`]).
    hold_own: bool,
    grid: Vec<Hold>,
    /// Чьи это ячейки: `None` — свой корабль, иначе станция или транклюкатор.
    ship: Option<u32>,
    /// Взятое из трюма в руку: уйдёт с корабля или на место — ячейка полосы станет дырой.
    left: Vec<HoldKey>,
    /// Записи в пути: сервер ещё не прислал их в трюме, а ячейка уже выбрана.
    arrive: Vec<(HoldKey, At)>,
    after: Option<After>,
    /// Ячейка трюма под открытым вопросом о переливе или вживлении: «Отмена» кладёт предмет в неё.
    asked: Option<usize>,
    /// Предмет руки отдан в починку или зарядку: сервер сам поставит его на место, если оно есть, тогда рука
    /// пуста. У «Полного ремонта» и «зарядить все» — ещё сколько всего просило починки и заряда ([`service_needs`]): стало
    /// меньше — это и есть ответ на команду, прочие снимки корабля её не касаются.
    wait: Option<(ItemInfo, Option<usize>)>,
    /// Предмет или товар положен в трюм или на своё место — звук и перестройка, даже если команды серверу нет.
    put_snd: bool,
    /// Щелчок рукой по месту схемы ничего не сделал — экран всё равно перестраивается.
    idle: bool,
    goods_sent: Option<GoodsSent>,
    /// Новый щелчок с рукой делает снимок и ответ прежнего щелчка недействительными.
    pub(super) goods_serial: u64,
    /// Щелчок без перестройки: стопка влита в стопку, не корпус на корпус.
    still: bool,
    /// Первая показанная ячейка трюма.
    hold_off: usize,
    /// Первая показанная ячейка склада.
    store_off: usize,
    /// Трюм раскрыт (`ToRH`) и первая показанная ячейка его сетки (листание по строке — по 5).
    rh: bool,
    rh_off: usize,
    hand: Option<Hand>,
    /// Ответ Replace может опередить снимок, в котором появился новый предмет.
    replacement: Option<u32>,
    /// Рука после команд щелчка: старый предмет занятого места при замене — остаётся в руке.
    keep: Option<Hand>,
    /// Предметы руки, ушедшие с командами, — по порядку команд, пока сервер не ответил.
    sent: Vec<Sent>,
    /// Предмет под мышью при пустой руке: сервисный центр показывает его цены, полный ремонт его не считает.
    under: Option<ItemInfo>,
    /// Товар под мышью (трюм или склад) — запись для карточки: вид, единицы, общая цена покупки.
    under_goods: Option<ItemInfo>,
    /// Склад выдвинут: при открытии — если у игрока что-то лежит на складе где угодно; ручки `SC_Down` / `SC_Up`.
    store_out: bool,
    /// Где сейчас панель склада (`y` от −366 — задвинут — до 0) и время последнего шага: выезд и уезд — по 21 точке за
    /// 20 мс.
    store_y: i32,
    store_t: Option<u64>,
    /// Мышь над доступной кнопкой «Полный ремонт»: подсветка того, что требует ремонта.
    repair_hover: bool,
    /// `x` правой панели (`PanelRight` или, при раскрытом трюме, `PanelRH`) в правом блоке и время выезда: при открытии
    /// экрана — из-под схемы с 100 до 410, по 20 точек каждые 20 мс.
    right_x: i32,
    right_t: Option<u64>,
    /// Панель «использовать»: нужна ли она сейчас (предмет с применением под мышью или в руке), насколько она
    /// выехала (0 — спрятана под схемой, `x = 139`; 139 — выехала, `x = 0`), раскрытие створок (0…20) и часы шагов: панель — 6 точек за 20 мс, створки —
    /// 2 точки за 20 мс. Места створок в данных запоминаются при первом шаге.
    use_want: std::cell::Cell<bool>,
    use_out: i32,
    use_t: Option<u64>,
    doors: i32,
    doors_t: Option<u64>,
    doors_base: Option<(i32, i32)>,
    /// Створки шлюза: раскрытие 0…20, часы шага и места створок в данных.
    gate: i32,
    gate_t: Option<u64>,
    gate_base: Option<(i32, i32)>,
    /// Экран открыт из аркады: слоты сервиса и панель «использовать» не выезжают.
    pub arcade: bool,
    /// Запрет выброса: число предмета, который нельзя продать, выбросить или положить на
    /// склад, — окно ставит экран планеты; предмет остаётся в руке.
    pub refusal_ban: Option<u8>,
    /// Отношение планеты плохое: продажи нет — ставит экран планеты перед щелчком; `refusal_sale` — отказ
    /// этого щелчка, окно ставит он же, предмет или товар остаётся в руке.
    pub no_sale: bool,
    pub refusal_sale: bool,
    /// Отказ, который экран знает сам, — ключ `Lang.dat` окна-отказа (забирает экран планеты).
    pub refusal: Option<&'static str>,
    /// Предмет отказа — `<Item>` окна (запрет экрана корабля станции).
    pub refusal_item: Option<ItemInfo>,
    /// Экран корабля станции: виды, которые с места не снять (двигатель и бак, у базы `CB` — и
    /// захват); щелчок пустой рукой — окно `FormShip.RuinMoveItemInvalid`.
    pub locked: Vec<u8>,
    pub drone: bool,
    /// Скрипт открыл обычный чужой корабль. Из его предметов панель выдвигает только карта.
    pub script_ship: bool,
    pub refusal_sound: bool,
    /// Награда под мышью на полосе `RewardsImg` (окно `RewardWnd`).
    reward_under: Option<u8>,
    /// Экран сканера `ML.Scaner`: корабль цели только для просмотра — трюм со всеми
    /// артефактами, рука не берёт, щелчки — только листание полосы трюма.
    pub scan: bool,
    /// `Ctrl` при щелчке по слоту 3 — сначала окно количества.
    pub ctrl: bool,
    /// Слот 3: денег не хватает и на единицу — звук `Sound.NoMoney` и мигание денег (забирает экран планеты).
    pub no_money: bool,
    /// «Полный ремонт»: искры `<место>Repair` на чинящихся местах — места и начало показа (ставит первый тик).
    repair_fx: Option<(Vec<String>, Option<u64>)>,
    /// Часы экрана (мс, ставит [`Self::set_now`]; 0 — часы ещё не шли, задержки нет).
    now: u64,
    /// Мышь ушла с предмета: с какого момента.
    leave_t: Option<u64>,
    /// Срок вышел ([`Self::take_leave_due`]): следующее движение мыши прячет без ожидания.
    leave_force: bool,
    /// Щелчок взял предмет или товар со склада в руку — событие 26 кораблю экрана.
    pub storage_take: bool,
    /// Щелчок взял предмет или товар с корабля в руку либо положил его: экран строится заново, даже
    /// если команды серверу нет.
    pub moved: bool,
    /// Экран открыт или перестроен, правая панель доехала: предмет под мышью снова «новый» — событие 49 и звук.
    pub card_again: bool,
    /// Перенесена часть товара со склада (в окне количества меньше, чем есть): ячейки — своим правилом.
    pub part: bool,
    /// `Alt` + правая увела вещь с корабля: задвинутый склад выезжает, когда закрыто окно отказа.
    shelf_due: bool,
    /// Сокращение правой кнопки оставило взятое в руке под окном: отказ (в том числе по надетому при обмене со
    /// складом), вопрос или число в продаже. Окно закрыто без команды — перестройка сокращения всё равно идёт, одна.
    pub short: bool,
}

/// Через сколько прячутся карточка и панель «использовать», когда под мышью ничего нет, мс.
const CARD_HIDE_MS: u64 = 100;

impl ShipGrid {
    fn remember_ring(&mut self, damaged: bool) {
        self.ring_on_open.get_or_insert(damaged);
    }

    /// Порядок полосы трюма своего корабля для сервера (`Cmd::HoldOrder`); `None` — на экране чужой корабль. Записи без
    /// ячейки (снятое заменой держит рука) — там же, куда их кладёт сервер (`mv_world::hold_order`): без них его порядок
    /// никогда не совпал бы со своим, и `HoldOrder` с `Usability` ходили бы по кругу.
    pub fn hold_cells(&self) -> Option<Vec<(u8, u8, u32)>> {
        let cell = |h: &Hold| match h {
            Hold::Goods { kind, .. } => Some((1, *kind, 0)),
            Hold::Item(it) => {
                let art = self.view.artifacts.iter().any(|a| a.id == it.id);
                Some((if art { 3 } else { 2 }, 0, it.id))
            }
            Hold::Hole => None,
        };
        self.hold_own.then(|| {
            let mut out: Vec<_> = self.hold.iter().filter_map(cell).collect();
            for h in homeless(&self.hold, &hold(&self.view), &[]) {
                match (cell(&h), &h) {
                    (Some(c), Hold::Goods { .. }) => out.insert(0, c),
                    (Some(c), _) => out.push(c),
                    (None, _) => {}
                }
            }
            out
        })
    }

    /// Ячейка трюма, чей предмет уже ушёл командой на место, на склад или с корабля, а ответа сервера ещё нет: щелчок по
    /// ней вернул бы в руку то, чего там уже нет.
    fn leaving(&self, z: &Zone) -> bool {
        let Zone::Hold(c) = z else {
            return false;
        };
        let Some(key) = self.cells().get(*c).and_then(Hold::key) else {
            return false;
        };
        self.hand.as_ref().map(Hand::key) != Some(key)
            && self.left.contains(&key)
            && self.sent.iter().any(|s| !s.done && s.hand.key() == key)
    }

    /// Другой мир (вход, загрузка, откат): полоса начнётся с порядка сервера.
    pub fn hold_reset(&mut self) {
        self.hold_own = false;
    }

    /// Смена самой формы, в отличие от обновления данных при ремонте.
    pub(super) fn reset_ring(&mut self) {
        self.item_anim.clear();
        self.ring_on_open = None;
        self.ring_t = None;
        self.ring_wait = false;
    }

    /// Перестройка экрана после действия: кольцо выбирается заново, анимация — с
    /// первого кадра. `sent` — действие ушло серверу: корпус мог измениться, новые данные кольцо ещё сменят.
    pub(super) fn ring_again(&mut self, sent: bool) {
        if self.scan {
            return;
        }
        self.ring_on_open = Some(self.view.damaged);
        self.ring_t = None;
        self.ring_wait |= sent;
    }

    /// Щелчок был без перестройки, хоть команда и ушла.
    pub(super) fn still(&self) -> bool {
        self.still
    }

    /// Предмет `id` стоит на месте схемы, не корпус: вживление и перелив в него перестраивают экран.
    pub(super) fn placed(&self, id: u32) -> bool {
        (self.slots.iter())
            .any(|(n, it)| n != "S_Hull_0" && it.as_ref().is_some_and(|i| i.id == id))
    }

    /// В гипере и перед аркадным боем места схемы и ячейки трюма только перерисовываются.
    pub(super) fn redraw_only(&self) -> bool {
        self.arcade || self.view.hyper
    }

    /// Показать выбранное кольцо.
    fn draw_ring(&self, f: &mut Form) {
        let hurt = self.ring_on_open.unwrap_or(self.view.damaged);
        f.set_active("CenterDamageImage", hurt);
        f.set_active("CenterDamageAnim", hurt);
        f.set_active("CenterNormalImage", !hurt);
        f.set_active("CenterNormalAnim", !hurt);
    }

    /// Начало анимации кольца — момент открытия или перестройки.
    fn ring_tick(&mut self, f: &mut Form, now: u64) {
        let fresh = self.ring_t.is_none();
        let t = self.ring_t.get_or_insert(now).to_string();
        for k in ["CenterDamageAnim", "CenterNormalAnim"] {
            if let Some(id) = f.find(k)
                && f.nodes[id].param("MvStart") != Some(t.as_str())
            {
                f.nodes[id].p.insert("MvStart".into(), t.clone());
            }
        }
        if fresh {
            self.draw_ring(f);
        }
    }
    pub fn build(&mut self, f: &mut Form, v: &ShipView, lang: &dyn Fn(&str) -> Option<String>) {
        let mut hand = self.hand.take().filter(|h| hand_still(v, h));
        if let Some(id) = self.replacement
            && let Some(it) = item_in(v, id)
        {
            hand = Some(Hand::Item {
                it: it.clone(),
                from: Src::Hold,
            });
            self.replacement = None;
        }
        // Взято из трюма или со склада до того, как пришёл вид, где этот предмет уже надет прежним щелчком: он на своём
        // месте, рука пуста.
        if let Some(Hand::Item {
            it,
            from: Src::Hold | Src::Storage,
        }) = &hand
            && !it.installed
            && item_in(v, it.id).is_some_and(|now| now.installed)
        {
            hand = None;
        }
        match &mut hand {
            Some(Hand::Item { it, .. }) => {
                if let Some(current) = item_in(v, it.id) {
                    *it = current.clone();
                }
            }
            // Часть товара продана или выброшена — в руке остаток.
            Some(Hand::Goods { kind, count, store }) => {
                let now = if *store {
                    (v.storage_goods.iter())
                        .find(|g| g.kind == *kind)
                        .map(|g| g.count)
                } else {
                    v.cargo.get(usize::from(*kind)).map(|c| c.count)
                };
                *count = now.unwrap_or(*count);
            }
            None => {}
        }
        // Починенный или заряженный предмет встал на место сам; места нет — остаётся в руке.
        if let Some((w, all)) = &self.wait
            && let Some(now) = item_in(v, w.id)
        {
            let lack = |i: &ItemInfo| i.refill.map_or(0, |r| r.lack);
            // Артефакт надевается без проверки места: нет места — уходит в трюм, в руке не остаётся.
            let art = all.is_some()
                && (8..=41).contains(&now.kind)
                && (v.art_repeat
                    || !(v.artifacts.iter())
                        .any(|a| a.installed && a.id != now.id && same_group(a, now)));
            let done = match all {
                Some(needs) => service_needs(v) < *needs,
                None => (w.repair.is_some() && now.repair.is_none()) || lack(now) < lack(w),
            };
            if done {
                if (now.installed || art)
                    && matches!(&hand, Some(Hand::Item { it, .. }) if it.id == w.id)
                {
                    hand = None;
                }
                self.wait = None;
            }
        }
        let old = self.under.take();
        let under = old.as_ref().and_then(|u| item_in(v, u.id).cloned());
        // Предмет под мышью изменился на месте (микромодуль, ремонт, заправка): карточка — заново в ближайшем кадре
        // ([`Self::take_leave_due`]), мышь для этого двигать не нужно.
        if under.is_some() && under != old {
            self.leave_t = Some(0);
        }
        // Данные игрока приходят и без его действий. Ничего не поменялось — в игре экран не перерисовывается, и значок,
        // с которого ушла мышь, стоит на своём кадре.
        let same = self.view == *v;
        // Подсветка целей (`usable`) — ответ на наведение, не на действие.
        let answered = self.ring_wait
            && !same
            && self.view
                != ShipView {
                    usable: self.view.usable.clone(),
                    ..v.clone()
                };
        // Игра ищет предмет под мышью каждый кадр: новые данные — и карточка нового предмета под неподвижной.
        if !same && !self.scan {
            self.leave_t = Some(0);
        }
        self.view = v.clone();
        if answered {
            self.ring_wait = false;
            if self.ring_on_open != Some(v.damaged) {
                self.ring_again(false);
            }
        }
        self.remember_ring(v.damaged);
        self.slots = slots(v);
        self.item_anim.retain(|name, a| {
            (self.scan || same)
                && a.frame != 0
                && self
                    .slots
                    .iter()
                    .any(|(n, it)| n == name && it.as_ref().is_some_and(|i| i.id == a.item))
        });
        self.hand = hand;
        let own = !self.scan && v.configs.is_some();
        if own && !self.hold_own {
            self.hold = hold_saved(v);
            self.grid.clear();
            self.left.clear();
        }
        self.hold_own = own;
        self.rebuild_hold();
        self.hold_off = self.hold_off.min(self.strip_last());
        self.store_off = self.store_off.min(self.store_last());
        self.rh_off = self.rh_off.min(self.rh_last());
        self.under = under;
        // Предмет мог уйти с места по правой кнопке без движения мыши.
        // Старое описание не должно остаться до следующего наведения.
        if let Some(it) = &self.under
            && let Some(z @ (Zone::Slot(_) | Zone::Hold(_))) = self.zone(f)
            && self.zone_item(&z).is_none_or(|next| next.id != it.id)
        {
            self.clear_card(f);
        }
        // Форсаж на схеме: панель — с местом форсажа в корпусе корабля экрана; лампа `ForsageLight` — включён и двигатель годен (в данных она видна всегда); кнопка `ForsageBut` (вид `Disable`) —
        // доступна с годным двигателем в обычном космосе, нажата — форсаж включён; щелчок — переключить (`planet_ui`).
        let on = v.afterburner == Some(true);
        f.set_active("Forsage", v.slots.forsage || v.afterburner.is_some());
        f.set_active("ForsageLight", v.burn_light());
        f.set_disabled("ForsageBut", !v.can_burn());
        if let Some(id) = f.find("ForsageBut") {
            f.nodes[id].btn.down = on;
        }
        // Панель пилота заполняют fill_ship и fill_scan после сборки. Листание ячеек её не меняет.
        for n in ["RankAdd", "RankAdd2", "PRankForm", "RankI2"] {
            f.set_active(n, false);
        }
        self.draw(f, lang);
    }

    /// Показанные ячейки трюма: клетки раскрытого или полоса.
    fn cells(&self) -> &[Hold] {
        if self.rh { &self.grid } else { &self.hold }
    }

    /// Ячейки полосы и раскрытого трюма по данным корабля.
    fn rebuild_hold(&mut self) {
        if self.scan {
            self.hold = hold_scan(&self.view);
            self.grid = self.hold.clone();
            return;
        }
        let fresh = hold(&self.view);
        let find = |k: HoldKey| fresh.iter().find(|f| f.key() == Some(k)).cloned();
        let (come, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut self.arrive)
            .into_iter()
            .partition(|(k, _)| find(*k).is_some());
        self.arrive = wait;
        // Предмет в руке ячейку держит, только если она у него уже есть.
        let mut skip: Vec<HoldKey> = come.iter().map(|(k, _)| *k).collect();
        skip.extend(self.hand.as_ref().and_then(Hand::own_key));
        self.hold = strip_keep(&self.hold, &fresh, &self.left, &skip);
        // Клеток ещё нет (первое открытие) — раздаются по порядку полосы.
        self.grid = if self.grid.is_empty() {
            compact(&self.hold)
        } else {
            grid_keep(&self.grid, &fresh, &skip)
        };
        self.left.retain(|k| find(*k).is_some());
        for (k, at) in come {
            if let Some(e) = find(k) {
                self.settle(e, at);
            }
        }
    }

    /// Запись, лежащая в трюме, — в свою ячейку. После укладки в раскрытый трюм порядок полосы — порядок клеток,
    /// без дыр.
    fn settle(&mut self, e: Hold, at: At) {
        self.left.retain(|k| Some(*k) != e.key());
        match at {
            At::Strip(c) => {
                strip_put(&mut self.hold, e.clone(), c);
                if !self.grid.iter().any(|h| h.key() == e.key()) {
                    grid_add(&mut self.grid, e);
                }
            }
            At::Grid(c) => {
                if let Some(old) = grid_put(&mut self.grid, e, c) {
                    grid_add(&mut self.grid, old);
                }
                self.hold = compact(&self.grid);
            }
        }
    }

    /// Записи `key` место `at`: уже в трюме — сразу, иначе — когда придёт.
    fn send_to(&mut self, key: HoldKey, at: At) {
        self.arrive.retain(|(k, _)| *k != key);
        match hold(&self.view).into_iter().find(|h| h.key() == Some(key)) {
            Some(e) => self.settle(e, at),
            None => self.arrive.push((key, at)),
        }
    }

    /// Убрать дыры полосы: обычное открытие экрана, слоты сервисного центра, «Полный ремонт», «зарядить все», шлюз,
    /// укладка взятого с корабля на склад.
    pub fn squeeze(&mut self) {
        if !self.scan {
            self.hold = compact(&self.hold);
            self.left.clear();
        }
    }

    /// Кнопки сортировки раскрытого трюма: порядок полосы — по ключу склада, но разряды свои
    /// (товар, снаряжение, артефакты); дыры убираются, клетки — по порядку полосы.
    fn hold_sort(
        &mut self,
        f: &mut Form,
        key: mv_core::ml::StorageSort,
        lang: &dyn Fn(&str) -> Option<String>,
    ) {
        use mv_core::ml::StorageSort;
        self.squeeze();
        let v = &self.view;
        // Уровень цвета модуля — в имени его значка; прочим он не нужен.
        let tier = |it: &ItemInfo| {
            let icon = it.icon.as_deref().and_then(|i| i.split_once("2MM"));
            icon.map_or(0, |(_, n)| n.bytes().next().unwrap_or(0))
        };
        self.hold.sort_by_cached_key(|h| {
            let (group, kind, tier, name, size, price) = match h {
                Hold::Goods { kind, count } => {
                    let cost = v.cargo.get(usize::from(*kind)).map_or(0, |c| c.cost);
                    let count = i64::from(*count);
                    (0, *kind, 0, String::new(), count, cost)
                }
                Hold::Item(it) => {
                    let art = v.artifacts.iter().any(|a| a.id == it.id);
                    let name = shop::name(it, lang);
                    let size = i64::from(it.size);
                    (1 + u8::from(art), it.kind, tier(it), name, size, it.price)
                }
                Hold::Hole => (3, 0, 0, String::new(), 0, 0),
            };
            (
                (key == StorageSort::Type).then_some((group, kind, tier, name)),
                (key != StorageSort::Money).then_some(size),
                price,
            )
        });
        self.grid = self.hold.clone();
        self.draw(f, lang);
    }

    /// Щелчок состоялся (окна количества не было или в нём «Ok»): предмет — в выбранную ячейку, дыры — по правилу.
    pub fn commit(&mut self, f: &mut Form, lang: &dyn Fn(&str) -> Option<String>) {
        self.commit_cells();
        self.draw(f, lang);
    }

    fn commit_cells(&mut self) {
        let part = std::mem::take(&mut self.part);
        match self.after.take() {
            Some(After::Squeeze) => self.squeeze(),
            // Часть товара со склада, а такой вид в трюме уже есть.
            Some(After::Put {
                key: key @ HoldKey::Goods(_),
                cell,
                ..
            }) if part && self.hold.iter().any(|h| h.key() == Some(key)) => {
                if self.rh {
                    grid_part(&mut self.grid, key);
                    self.hold = compact(&self.grid);
                } else {
                    strip_part(&mut self.hold, key, cell);
                }
            }
            Some(After::Put { key, cell, swap }) if self.rh => {
                // Обмен в раскрытом трюме: жилец клетки — в руку, своей ячейки у него больше нет.
                let old = (self.grid.get(cell))
                    .filter(|h| swap && h.key().is_some() && h.key() != Some(key))
                    .cloned();
                if let Some(old) = &old {
                    self.grid[cell] = Hold::Hole;
                    self.hold.retain(|h| h.key() != old.key());
                }
                self.send_to(key, At::Grid(cell));
                self.hand = match old {
                    Some(Hold::Item(it)) => Some(Hand::Item {
                        it,
                        from: Src::Hold,
                    }),
                    Some(Hold::Goods { kind, count }) => Some(Hand::Goods {
                        kind,
                        count,
                        store: false,
                    }),
                    _ => self.hand.take(),
                };
                let over = self.hand.as_ref().map(Hand::key);
                if let Some(s) = self.sent_now(key) {
                    s.over = over;
                }
            }
            Some(After::Put { key, cell, .. }) => self.send_to(key, At::Strip(cell)),
            None => {}
        }
    }

    /// Щелчок не состоялся: окно количества закрыто, сервер отказал.
    pub fn rollback(&mut self) {
        self.after = None;
        self.part = false;
        self.arrive.clear();
        self.wait = None;
    }

    /// Отказ сервера: пришедшего ждать нечего, предмет в руке там и остаётся (ушедший с командой возвращает
    /// [`Self::hand_result`]).
    pub fn refused(&mut self) {
        self.arrive.clear();
        self.wait = None;
    }

    /// Ещё одно действие с командой: ячейки, какими они были до прежних щелчков, уже не вернуть.
    fn acted(&mut self) {
        for s in &mut self.sent {
            s.moved = true;
        }
    }

    /// Рука ушла серверу с командой: что в ней было и где лежал трюм, помнится до ответа.
    fn send_hand(&mut self) {
        self.acted();
        let Some(hand) = self.hand.take() else {
            return;
        };
        // Товар на своё место не возвращают: до ответа помнятся только предметы.
        let HoldKey::Item(_) = hand.key() else {
            return;
        };
        self.sent.retain(|s| !s.done || s.hand.key() != hand.key());
        if self.sent.len() >= SENT_MAX {
            self.sent.remove(0);
        }
        self.sent.push(Sent {
            hand,
            over: None,
            hold: self.hold.clone(),
            grid: self.grid.clone(),
            done: false,
            ship: self.ship,
            moved: false,
        });
    }

    /// Рука `key`, ушедшая этим щелчком.
    fn sent_now(&mut self, key: HoldKey) -> Option<&mut Sent> {
        (self.sent.last_mut()).filter(|s| !s.moved && !s.done && s.hand.key() == key)
    }

    /// Рука после команд щелчка `out`: ушла с ними, если её не держит [`Self::keep`].
    fn after_click(&mut self, out: &[ShipCmd]) {
        let gone = (self.hand.as_ref())
            .filter(|_| !out.is_empty())
            .map(Hand::key);
        if !out.is_empty() {
            self.send_hand();
        }
        if let Some(h) = self.keep.take() {
            if let Some(gone) = gone
                && let Some(s) = self.sent_now(gone)
            {
                if gone == h.key() {
                    // Тот же предмет: команда руку не забирала.
                    self.sent.pop();
                } else {
                    s.over = Some(h.key());
                }
            }
            self.hand = Some(h);
        }
    }

    /// Ответ на команду с предметом руки `id`: принята или отказ — тогда предмет в руке и остаётся.
    pub fn hand_result(&mut self, id: u32, ok: bool, open: bool) -> Vec<ShipCmd> {
        let key = HoldKey::Item(id);
        let Some(i) = (self.sent.iter()).position(|s| !s.done && s.hand.key() == key) else {
            return vec![];
        };
        if !ok {
            let s = self.sent.remove(i);
            return self.hand_kept(id, s, open);
        }
        self.sent[i].done = true;
        vec![]
    }

    /// Ушедшая рука с предметом `id`, о которой говорит событие: принятая команда — последняя, ответа ещё нет — первая.
    fn take_sent(&mut self, id: u32) -> Option<Sent> {
        let own = |s: &Sent| s.hand.key() == HoldKey::Item(id);
        let i = (self.sent.iter().rposition(|s| s.done && own(s)))
            .or_else(|| self.sent.iter().position(own))?;
        Some(self.sent.remove(i))
    }

    /// Предмет `id`, ушедший с командой, остался в руке (итог 2 события «предмет на предмет»).
    pub(super) fn hand_stays(&mut self, id: u32, open: bool) -> Vec<ShipCmd> {
        match self.take_sent(id) {
            Some(s) => self.hand_kept(id, s, open),
            None => vec![],
        }
    }

    /// Предмет `id` ушедшей руки `s` остался в ней: ячейки трюма — как до щелчка. Экран закрыт (`open` — нет), открыт
    /// экран другого корабля, в руке уже другое или было ещё действие — возврат: взятое со схемы — на своё место,
    /// у мира оно может быть уже снято.
    fn hand_kept(&mut self, id: u32, s: Sent, open: bool) -> Vec<ShipCmd> {
        if open
            && s.ship == self.ship
            && !s.moved
            && self.hand.as_ref().is_none_or(|h| Some(h.key()) == s.over)
        {
            self.put_back(s.hold, s.grid);
            self.left.extend(s.hand.own_key());
            self.hand = Some(s.hand);
            return vec![];
        }
        // Ячейка, выбранная щелчком, его уже не ждёт.
        self.arrive.retain(|(k, _)| *k != HoldKey::Item(id));
        match s.hand {
            Hand::Item {
                from: Src::Slot(slot),
                ..
            } => vec![ShipCmd::HandBack {
                id,
                slot: Some(place_no(&slot)),
            }],
            Hand::Item {
                from: Src::Hold, ..
            } => vec![ShipCmd::HandBack { id, slot: None }],
            _ => vec![],
        }
    }

    /// Щелчка как не было: прежние ячейки трюма, ждать нечего.
    fn put_back(&mut self, hold: Vec<Hold>, grid: Vec<Hold>) {
        (self.hold, self.grid) = (hold, grid);
        self.after = None;
        self.arrive.clear();
        self.wait = None;
    }

    /// Вход на экран корабля `ship` (`None` — свой): рука пуста, полоса без дыр; у другого корабля ячейки с начала.
    pub fn enter(&mut self, ship: Option<u32>) {
        self.next_goods_action();
        self.drop_hand();
        self.acted();
        self.arrive.clear();
        if std::mem::replace(&mut self.ship, ship) != ship {
            self.hold.clear();
            self.grid.clear();
            // Своя полоса снова начнётся с порядка сервера, а не с порядка списков.
            self.hold_own = false;
        }
        self.squeeze();
        self.card_again = true;
        self.shelf_due = false;
    }

    /// Рука при окне количества и вопросе: до ответа взятое остаётся в ней.
    pub fn hold_hand(
        &mut self,
        f: &mut Form,
        hand: Option<Hand>,
        lang: &dyn Fn(&str) -> Option<String>,
    ) {
        // Команда этого щелчка ждёт ответа окна — рука с ней ещё не ушла.
        if let Some(h) = &hand
            && self.sent_now(h.key()).is_some()
        {
            self.sent.pop();
        }
        self.hand = hand;
        self.draw(f, lang);
    }

    /// Взятое ушло из руки: ячейки поправит [`Self::commit`].
    pub fn hand_gone(&mut self) {
        self.send_hand();
    }

    /// «Зарядить все» и «Полный ремонт»: предмет из руки сервер поставит на место, если оно есть.
    pub fn load_all_sent(&mut self) {
        self.squeeze();
        if let Some(Hand::Item { it, .. }) = &self.hand {
            self.wait = Some((it.clone(), Some(service_needs(&self.view))));
        }
    }

    pub(super) fn item_tick(
        &mut self,
        f: &mut Form,
        now: u64,
        mut sheet: impl FnMut(&str) -> Option<crate::assets::Sheet>,
    ) {
        if !super::settings::live().anim_item {
            return;
        }
        let focus = match self.zone(f) {
            Some(Zone::Slot(n)) if self.hand.is_none() => Some(n),
            _ => None,
        };
        let mut relayout = false;
        for (name, it) in &self.slots {
            let over = focus.as_ref() == Some(name);
            if !over && !self.item_anim.contains_key(name) {
                continue;
            }
            let Some(it) = it else {
                continue;
            };
            if matches!(&self.hand, Some(Hand::Item{it:h,..}) if h.id==it.id) {
                self.item_anim.remove(name);
                continue;
            }
            let (Some(icon), Some(anim)) =
                (f.find(&format!("{name}i")), f.find(&format!("{name}anim")))
            else {
                continue;
            };
            let Some(k) = shop::icon_key(it) else {
                continue;
            };
            let key = format!("{k}a");
            let Some(s) = sheet(&key) else {
                continue;
            };
            let state = self.item_anim.entry(name.clone()).or_default();
            if state.item != it.id {
                *state = SlotAnim {
                    item: it.id,
                    ..Default::default()
                };
            }
            state.tick(over, now);
            state.frame = s.frame_at(0, state.elapsed, 50);
            if f.nodes[icon].active || !f.nodes[anim].active {
                f.nodes[icon].active = false;
                f.nodes[anim].active = true;
                f.nodes[anim].p.insert("Image".into(), format!("GAI,{key}"));
                relayout = true;
            }
            f.nodes[anim]
                .p
                .insert("MvFrame".into(), state.frame.to_string());
        }
        if relayout {
            f.relayout();
        }
    }

    /// Свободное место нижней панели на экране своего корабля: взятое в руку его освобождает, как и число на панели
    /// корабля (снимок рядом с игрой). На чужом экране — `None`.
    pub fn free_in_hand(&self) -> Option<i32> {
        (!self.scan && !self.drone).then(|| numbers(&self.view, self.hand.as_ref()).1)
    }

    /// Мышь двинулась: предмет под ней — карточка, и с предметом в руке тоже; при пустой
    /// руке он же — в сервисный центр и полный ремонт.
    pub fn hover(
        &mut self,
        f: &mut Form,
        lang: &dyn Fn(&str) -> Option<String>,
        frame: &Frame<'_>,
        measure: &Measure<'_>,
    ) {
        let zone = self.zone(f);
        let under = {
            match zone.clone() {
                Some(Zone::Slot(n)) => self
                    .slots
                    .iter()
                    .find(|(s, _)| *s == n)
                    .and_then(|(_, it)| it.clone()),
                Some(Zone::Hold(i)) => match self.cells().get(i) {
                    Some(Hold::Item(it)) => Some(it.clone()),
                    _ => None,
                },
                Some(Zone::Storage(i)) => self.store_item(i).cloned(),
                _ => None,
            }
        };
        // Взятое в руку своё место и ячейку освободило: карточки там нет.
        let under =
            under.filter(|i| !matches!(&self.hand, Some(Hand::Item { it, .. }) if it.id == i.id));
        let held = |kind: u8, stored: bool| matches!(self.hand, Some(Hand::Goods { kind: k, store, .. }) if (k, store) == (kind, stored));
        // Товар под мышью — только для карточки: сервис и панель «использовать» его не видят.
        let goods = match zone.clone() {
            Some(Zone::Hold(i)) => match self.cells().get(i) {
                Some(Hold::Goods { kind, count }) if !held(*kind, false) => Some(goods_card(
                    &self.view,
                    *kind,
                    *count,
                    self.view
                        .cargo
                        .get(usize::from(*kind))
                        .map_or(0, |c| c.cost),
                    0,
                )),
                _ => None,
            },
            Some(Zone::Storage(i)) => self
                .store_goods(i)
                .filter(|g| !held(g.kind, true))
                .map(|g| goods_card(&self.view, g.kind, g.count, g.price, 1)),
            _ => None,
        };
        let changed_goods = goods.as_ref().map(|g| (g.id, g.size, g.price))
            != self.under_goods.as_ref().map(|g| (g.id, g.size, g.price));
        let item_changed = under.as_ref().map(|i| i.id) != self.under.as_ref().map(|i| i.id);
        if item_changed || changed_goods {
            let had = self.under.is_some() || self.under_goods.is_some();
            let empty = under.is_none() && goods.is_none();
            self.under = under;
            self.under_goods = goods;
            if item_changed {
                self.service(f, lang);
                self.full_repair(f, lang);
            }
            // Под мышью ничего — карточка и панель «использовать» прячутся через 100 мс, если мышь за это
            // время не нашла другой предмет; сервисный центр и «полный ремонт» — сразу.
            if empty && had && self.now > 0 {
                self.leave_t = Some(self.now);
            } else {
                self.leave_t = None;
                if item_changed {
                    self.use_panel(f);
                }
                self.card(f, zone.as_ref(), lang, frame, measure);
            }
        } else if self.leave_force {
            self.use_panel(f);
            self.card(f, zone.as_ref(), lang, frame, measure);
        }
        self.leave_force = false;
        if self.arcade && self.hand.is_some() {
            self.use_panel(f);
        }
        // «Полный ремонт» под мышью и доступен — подсветка мест, что требуют ремонта; уход мыши — гаснет.
        let fix = f.hover.is_some_and(|id| {
            let n = &f.nodes[id];
            n.name == "SC_RepareFull_But" && !n.btn.disable && n.active
        });
        if fix != self.repair_hover {
            self.repair_hover = fix;
            self.draw(f, lang);
        }
        // Полоса наград: окно `RewardWnd` над значком под мышью.
        let r = self.strip_under(f).filter(|_| self.hand.is_none());
        if r != self.reward_under {
            self.reward_under = r;
            super::rewards::fill_strip_window(f, r, lang, measure);
        }
    }

    /// Награда под мышью на полосе `RewardsImg` (полоса видна).
    fn strip_under(&self, f: &Form) -> Option<u8> {
        // Раскрытый трюм стоит вместо панели с наградами: полосы под ним нет.
        if self.rh {
            return None;
        }
        let (x, y) = f.mouse;
        let id = f.find("RewardsImg").filter(|&id| f.nodes[id].active)?;
        let r = f.nodes[id].rect;
        if !r.has(x, y) {
            return None;
        }
        let v = &self.view;
        let i = super::rewards::strip_hit(v.rewards.len(), v.rewards_visible, x - r.x)?;
        v.rewards.get(i).copied()
    }

    /// Мышь над полосой наград — щелчок открывает экран наград.
    pub fn over_strip(&self, f: &Form) -> bool {
        self.strip_under(f).is_some()
    }

    /// Карточка предмета под мышью: те же окна `PII` / `InfoHull`, что в магазине; цена — записанная цена
    /// предмета белым, у корпуса — остаточная `max(1, цена − ремонт)`. Место — по зоне: под местом схемы (не влезает
    /// вниз — над ним), над ячейкой полосы трюма, слева от раскрытого трюма, справа от склада; мышь ушла с предмета —
    /// прячется через 100 мс. Приписки к характеристикам приходят в `ship_add`, надетый корпус берёт портрет экрана. Товар:
    /// значок товара, рыночное имя, описание и «Куплено за» средней ценой, вес — единицы, цена — сумма покупки.
    fn card(
        &self,
        f: &mut Form,
        zone: Option<&Zone>,
        lang: &dyn Fn(&str) -> Option<String>,
        frame: &Frame<'_>,
        measure: &Measure<'_>,
    ) {
        f.set_active("PII", false);
        f.set_active("InfoHull", false);
        f.shown_card = None;
        // Пока правая панель выезжает, карточек нет.
        if self.sliding() {
            return;
        }
        let (Some(it), Some(z)) = (self.under.as_ref().or(self.under_goods.as_ref()), zone) else {
            return;
        };
        let cost = if it.kind == shop::HULL {
            it.price.saturating_sub(it.repair.unwrap_or(0)).max(1)
        } else {
            it.price
        };
        let portrait = match z {
            Zone::Slot(n) if n == "S_Hull_0" => f.find("Ship3D").and_then(|id| {
                let pic = &f.nodes[id];
                if !pic.active {
                    return None;
                }
                pic.param("Image")
                    .and_then(|v| v.strip_prefix("GI,"))
                    .map(str::to_owned)
            }),
            _ => None,
        };
        let at = super::shop_form::CardAt {
            portrait,
            tail: shop::boost_text(it, &self.view.gear, lang),
            scan: self.scan,
            ..Default::default()
        };
        let (window, w, h) =
            super::shop_form::fill_card(f, it, cost, false, &at, lang, frame, measure);
        let (sw, sh) = f.size;
        let rect = |n: &str| f.find(n).map(|id| f.nodes[id].rect);
        let middle = |ay: i32| (ay - h / 2).min(sh - 10 - h);
        let at = match z {
            Zone::Slot(n) => rect(&format!("{n}z")).map(|r| {
                let ay = r.y + r.h;
                let y = if ay + h + 10 > sh { ay - h } else { ay };
                (r.x + r.w / 2 - w / 2, y)
            }),
            Zone::Hold(i) if !self.rh => rect(&format!("S_{}z", i - self.hold_off)).map(|r| {
                let ay = r.y + r.h;
                let y = if ay + h + 10 > sh { ay - 39 - h } else { ay };
                (r.x + r.w / 2 - w / 2, y)
            }),
            Zone::Hold(i) => rect("PanelItemRH").map(|p| {
                let row = ((i - self.rh_off) / RH_COLS) as i32;
                let ay = p.y + row * RH_STEP + RH_CELL / 2;
                (670 + (sw - 1024) / 2 - w, middle(ay))
            }),
            Zone::Storage(i) => rect(&format!("Storage_{}i", i - self.store_off))
                .map(|r| (158, middle(r.y + r.h / 2))),
            Zone::Gate | Zone::Use => None,
        };
        let Some((x, y)) = at else {
            return;
        };
        let x = if x < 0 { x.abs() - w } else { x };
        let (x, y) =
            super::shop_form::tip_position(super::settings::live().dynamic_tips_pos, (x, y));
        f.move_to(window, x, y);
        f.set_active(window, true);
    }

    /// Открытие экрана: склад выдвинут, если у игрока непуст склад в любом месте.
    pub fn open_storage(&mut self, any: bool) {
        self.store_out = any;
        // При открытии склад задвинут и, если есть что показать, сразу выезжает.
        self.store_y = STORE_HIDDEN;
        self.store_t = None;
        // Правая панель выезжает из-под схемы.
        self.right_x = RIGHT_FROM;
        self.right_t = None;
        // Панель «использовать» при открытии спрятана, створки закрыты.
        self.use_out = 0;
        self.use_t = None;
        self.doors = 0;
        self.doors_t = None;
        self.gate = 0;
        self.gate_t = None;
        // При показе экрана все три полосы — на кадре 0.
        self.slot_frame = [0; 3];
        self.slot_t = None;
    }

    /// Склад выезжает обычным ходом, прочие части экрана на местах.
    pub fn storage_out(&mut self) {
        self.store_out = true;
    }

    /// Сокращение `Alt` + правая кончилось, окна отказа нет: задвинутый склад выезжает.
    pub fn shelf_out(&mut self) {
        self.store_out |= std::mem::take(&mut self.shelf_due);
    }

    /// Часы экрана (мс) — для задержки карточки ([`CARD_HIDE_MS`]).
    pub fn set_now(&mut self, now: u64) {
        self.now = now;
    }

    /// Мышь ушла с предмета больше 100 мс назад: `true` один раз — экран повторяет движение мыши на месте, и
    /// карточка с панелью «использовать» прячутся.
    pub fn take_leave_due(&mut self) -> bool {
        let due = self
            .leave_t
            .is_some_and(|t| self.now.saturating_sub(t) >= CARD_HIDE_MS);
        if due {
            self.leave_t = None;
            self.leave_force = true;
        }
        due
    }

    /// Шаги полос сервиса по часам: открытая выезжает до кадра 9, закрытая уезжает до 0. Кнопка
    /// и надпись цены видны на кадре 9, до того — кадр полосы.
    pub fn slot_tick(&mut self, f: &mut Form, res: &mut crate::forms::res::Res, now: u64) {
        self.store_tick(f, now);
        self.right_tick(f, now);
        self.use_tick(f, now);
        self.gate_tick(f, now);
        self.ring_tick(f, now);
        if let Some((places, t0)) = self.repair_fx.as_mut() {
            let t0 = *t0.get_or_insert(now);
            places.retain(|name| {
                let Some(id) = f.find(name) else { return false };
                let n = &mut f.nodes[id];
                let Some(key) = n.param("Image") else {
                    n.active = false;
                    return false;
                };
                let period = res
                    .anim_sheet(crate::forms::layout::key_of(key))
                    .map_or(50, |sheet| sheet.period(50));
                let active = now.saturating_sub(t0) < period;
                if active && n.param("MvStart").and_then(|s| s.parse::<u64>().ok()) != Some(t0) {
                    n.p.insert("MvStart".into(), t0.to_string());
                }
                n.active = active;
                active
            });
            if places.is_empty() {
                self.repair_fx = None;
            }
        }
        let t = *self.slot_t.get_or_insert(now);
        let steps = now.saturating_sub(t) / SLOT_STEP_MS;
        if steps == 0 {
            return;
        }
        self.slot_t = Some(t + steps * SLOT_STEP_MS);
        let want = self.slot_want.get();
        let old = self.slot_frame;
        for _ in 0..steps.min(u64::from(SLOT_FRAMES)) {
            for (k, &w) in self.slot_frame.iter_mut().zip(&want) {
                *k = slot_step(*k, w);
            }
        }
        if self.slot_frame != old {
            self.slot_show(f);
        }
    }

    /// Панель «использовать» и её створки по часам: панель едет к 0 (нужна) или к 139 (не нужна) по 6 точек за
    /// 20 мс; створки расходятся до 20 по 2 точки за 20 мс, пока в руке предмет и мышь в `UseZone` выехавшей панели,
    /// иначе сходятся.
    fn use_tick(&mut self, f: &mut Form, now: u64) {
        let want_x = if self.use_want.get() { USE_HIDDEN } else { 0 };
        let (mx, my) = f.mouse;
        let in_zone = self.use_out == USE_HIDDEN
            && f.find("UseZone")
                .is_some_and(|id| f.nodes[id].clip.has(mx, my))
            && matches!(self.hand, Some(Hand::Item { .. }));
        let want_doors = if in_zone { USE_DOORS } else { 0 };
        let mut moved = false;
        if self.use_out != want_x {
            let t = *self.use_t.get_or_insert(now);
            let steps = (now.saturating_sub(t) / USE_STEP_MS) as i32;
            if steps > 0 {
                self.use_out = toward(self.use_out, want_x, USE_STEP * steps);
                self.use_t = (self.use_out != want_x).then_some(t + steps as u64 * USE_STEP_MS);
                moved = true;
            }
        } else {
            self.use_t = None;
        }
        if self.doors != want_doors {
            let t = *self.doors_t.get_or_insert(now);
            let steps = (now.saturating_sub(t) / USE_STEP_MS) as i32;
            if steps > 0 {
                self.doors = toward(self.doors, want_doors, USE_DOORS_STEP * steps);
                self.doors_t = (self.doors != want_doors).then_some(t + steps as u64 * USE_STEP_MS);
                moved = true;
            }
        } else {
            self.doors_t = None;
        }
        if moved {
            self.place_use(f);
        }
    }

    /// Створки шлюза по часам: предмет (кроме корпуса) или товар в руке и мышь в `GateZone` — расходятся по 2 точки
    /// за 20 мс до 20, иначе сходятся. Запрет выброса их не держит. У сканера шлюз не работает.
    fn gate_tick(&mut self, f: &mut Form, now: u64) {
        let (mx, my) = f.mouse;
        let full = match &self.hand {
            Some(Hand::Item { it, .. }) => it.kind != shop::HULL,
            Some(Hand::Goods { .. }) => true,
            None => false,
        };
        let open = full
            && !self.scan
            && f.find("GateZone")
                .is_some_and(|id| f.nodes[id].clip.has(mx, my));
        let want = if open { USE_DOORS } else { 0 };
        if self.gate == want {
            self.gate_t = None;
            return;
        }
        let t = *self.gate_t.get_or_insert(now);
        let steps = (now.saturating_sub(t) / USE_STEP_MS) as i32;
        if steps == 0 {
            return;
        }
        self.gate = toward(self.gate, want, USE_DOORS_STEP * steps);
        self.gate_t = (self.gate != want).then_some(t + steps as u64 * USE_STEP_MS);
        self.place_gate(f);
        f.relayout();
    }

    /// Створки шлюза — от своих мест в данных на `gate` в стороны.
    fn place_gate(&mut self, f: &mut Form) {
        if let (Some(l), Some(r)) = (f.find("GateLeft"), f.find("GateRight")) {
            let base = *self
                .gate_base
                .get_or_insert((f.nodes[l].pos.0, f.nodes[r].pos.0));
            f.nodes[l].pos.0 = base.0 - self.gate;
            f.nodes[r].pos.0 = base.1 + self.gate;
        }
    }

    /// Панель «использовать» на месте `x = 139 − выезд` (видна, пока не спрятана целиком), створки — от своих мест в данных на
    /// `doors` в стороны.
    fn place_use(&mut self, f: &mut Form) {
        f.set_active("UsePanel", self.use_allowed() && self.use_out > 0);
        if let Some(id) = f.find("UsePanel") {
            f.nodes[id].pos.0 = USE_HIDDEN - self.use_out;
        }
        let (l, r) = (f.find("UseLeft"), f.find("UseRight"));
        if let (Some(l), Some(r)) = (l, r) {
            let base = *self
                .doors_base
                .get_or_insert((f.nodes[l].pos.0, f.nodes[r].pos.0));
            f.nodes[l].pos.0 = base.0 - self.doors;
            f.nodes[r].pos.0 = base.1 + self.doors;
        }
        f.relayout();
    }

    /// Выезд правой панели: первый шаг через 20 мс, дальше каждые 20 мс по 20 точек, на 410 — стоп.
    fn right_tick(&mut self, f: &mut Form, now: u64) {
        if self.right_x == 0 || self.right_x >= RIGHT_TO {
            self.right_t = None;
            return;
        }
        let t = *self.right_t.get_or_insert(now);
        let steps = (now.saturating_sub(t) / RIGHT_STEP_MS) as i32;
        if steps == 0 {
            return;
        }
        self.right_t = Some(t + steps as u64 * RIGHT_STEP_MS);
        self.right_x = right_step(self.right_x, steps);
        if self.right_x >= RIGHT_TO {
            // Поиск предмета под мышью начинается.
            self.card_again = true;
            self.leave_t = Some(0);
        }
        self.place_right(f);
        f.relayout();
    }

    /// Правая панель выезжает: предмет под мышью не ищется.
    pub fn sliding(&self) -> bool {
        self.right_x != 0 && self.right_x < RIGHT_TO
    }

    /// Правая панель и раскрытый трюм — в `x` выезда (в покое — 410, их место в данных).
    fn place_right(&self, f: &mut Form) {
        let x = if self.right_x == 0 {
            RIGHT_TO
        } else {
            self.right_x
        };
        for (name, offset) in [("PanelRight", 0), ("PanelRH", 0), ("PanelDestr", 304)] {
            if let Some(id) = f.find(name) {
                f.nodes[id].pos.0 = x + offset;
            }
        }
    }

    /// Шаги склада: каждые 20 мс на 21 точку к месту — 0 выдвинутый, −366 задвинутый.
    fn store_tick(&mut self, f: &mut Form, now: u64) {
        let want = if self.store_out { 0 } else { STORE_HIDDEN };
        if self.store_y == want {
            self.store_t = None;
            return;
        }
        let t = *self.store_t.get_or_insert(now);
        let steps = (now.saturating_sub(t) / STORE_STEP_MS) as i32;
        if steps == 0 {
            return;
        }
        self.store_y = store_step(self.store_y, want, steps);
        // Доехал — часы шага сброшены: следующее движение считает время с себя.
        self.store_t = (self.store_y != want).then_some(t + steps as u64 * STORE_STEP_MS);
        if let Some(id) = f.find("SC_Storage_Panel") {
            f.nodes[id].pos.1 = self.store_y;
            f.relayout();
        }
    }

    /// Вид полос по кадрам: на кадре 9 открытой — кнопка и цена, иначе — кадр `SC_Slot<n>_Anim`.
    fn slot_show(&self, f: &mut Form) {
        let want = self.slot_want.get();
        for (i, (&w, &k)) in want.iter().zip(&self.slot_frame).enumerate() {
            let slot = i + 1;
            let full = w && k + 1 >= SLOT_FRAMES;
            let anim = format!("SC_Slot{slot}_Anim");
            if let Some(id) = f.find(&anim) {
                f.nodes[id].p.insert("Stop".into(), "True".into());
                f.nodes[id].p.insert("MvFrame".into(), k.to_string());
            }
            f.set_active(&anim, !full);
            f.set_active(&format!("SC_Slot{slot}_But"), full);
            f.set_active(&format!("SC_Slot{slot}_Text"), full);
        }
    }

    /// Что в руке для подсветки целей: предмет `(id, 0, 0)` или товар
    /// `(0, вид, число)`; у сканера и с пустой рукой — `None`.
    pub fn usability(&self) -> Option<(u32, u8, u32)> {
        if self.scan {
            return None;
        }
        match self.hand.as_ref()? {
            Hand::Item { it, .. } => Some((it.id, 0, 0)),
            Hand::Goods { kind, count, .. } => Some((0, *kind, *count)),
        }
    }

    /// Предмет, чья карточка под мышью — для события 49.
    pub fn card_item(&self) -> Option<u32> {
        self.under.as_ref().map(|i| i.id)
    }

    /// Товар под мышью — для звука карточки: что пишет окно и на складе ли он.
    pub fn card_goods(&self) -> Option<((u32, i32, u32), bool)> {
        (self.under_goods.as_ref()).map(|g| ((g.id, g.size, g.price), g.id < u32::MAX - 15))
    }

    /// Предмет `id` стоит на схеме корабля экрана, и это не корпус.
    pub(super) fn on_place(&self, id: u32) -> bool {
        item_in(&self.view, id).is_some_and(|i| i.installed && i.kind != shop::HULL)
    }

    pub(super) fn script_hand(&self) -> mv_core::ml::ShipHand {
        use mv_core::ml::ShipHand;
        match self.hand.as_ref() {
            Some(Hand::Item { it, .. }) => ShipHand::Item(it.id),
            Some(&Hand::Goods { kind, count, store }) => ShipHand::Goods { kind, count, store },
            None => ShipHand::Empty,
        }
    }

    pub(super) fn script_change(&mut self, change: mv_core::ml::HandChange) {
        let sent = match change.before {
            mv_core::ml::ShipHand::Item(id) => self.take_sent(id),
            _ => None,
        };
        // Рука команды: взятое обменом тем же щелчком — обмена не было.
        let over =
            |s: &Sent| !s.moved && s.over.is_some() && s.over == self.hand.as_ref().map(Hand::key);
        if let Some(s) = sent.filter(over) {
            self.put_back(s.hold, s.grid);
            self.drop_hand();
            self.replacement = change.replace;
        }
        // Игрок уже взял другой предмет, пока шёл ответ.
        else if self.script_hand() == change.before || self.hand.is_none() {
            self.drop_hand();
            self.replacement = change.replace;
        }
    }

    pub fn hand(&self) -> Option<&Hand> {
        self.hand.as_ref()
    }

    fn can_take_slot(&self, it: &ItemInfo) -> bool {
        it.kind != shop::HULL || (!self.drone && self.locked.is_empty() && it.no_drop == 0)
    }

    /// Курсор экрана корабля: предмет в руке — его значок (`…s`), товар в руке — значок товара
    /// `Bm.Items.2<вид>`; рука пуста и под мышью то, что можно взять, — `Take`; иначе
    /// `None` (обычный).
    pub fn cursor(&self, f: &Form) -> Option<String> {
        if self.scan {
            return None;
        }
        match &self.hand {
            Some(Hand::Item { it, .. }) => return shop::icon_key(it).map(|k| format!("{k}s")),
            Some(Hand::Goods { kind, .. }) => return super::planet_ui::goods_icon_key(*kind),
            None => {}
        }
        let take = match self.zone(f)? {
            Zone::Slot(n) => self
                .slots
                .iter()
                .any(|(s, it)| *s == n && it.as_ref().is_some_and(|it| self.can_take_slot(it))),
            Zone::Hold(i) => self.cells().get(i).is_some_and(|h| h.key().is_some()),
            Zone::Storage(i) => self.store_goods(i).is_some() || self.store_item(i).is_some(),
            Zone::Gate | Zone::Use => false,
        };
        take.then(|| "Take".to_string())
    }

    /// Наибольшая первая ячейка полосы: вправо — на одну ячейку дальше последней, если ячеек не меньше шести.
    fn strip_last(&self) -> usize {
        (self.hold.len() + 1).saturating_sub(HOLD_CELLS)
    }

    /// Наибольшая первая клетка раскрытого трюма: `max(0, (наибольший номер div 5 + 1) · 5 − 50)` — при
    /// полных 11 строках видна ещё одна пустая.
    fn rh_last(&self) -> usize {
        (self.grid.len().div_ceil(RH_COLS) * RH_COLS).saturating_sub(RH_CELLS - RH_COLS)
    }

    /// Место артефакта `slot` принимает артефакт `it`: вид надеваемый, на месте нет
    /// артефакта с запретом выброса; надет артефакт той же группы и правила «одинаковые артефакты» нет — только его место.
    fn art_ok(&self, it: &ItemInfo, slot: &str) -> bool {
        if !wearable_art(it.kind) {
            return false;
        }
        let worn = |i: &&ItemInfo| i.id != it.id;
        let on = self.slot_item(slot).filter(worn);
        if on.is_some_and(|i| i.no_drop != 0) {
            return false;
        }
        let same = |i: &ItemInfo| same_group(i, it);
        self.view.art_repeat
            || on.is_some_and(same)
            || !(self.slots.iter())
                .filter(|(n, _)| n.starts_with("Art"))
                .filter_map(|(_, i)| i.as_ref())
                .filter(worn)
                .any(same)
    }

    /// Предмет на месте схемы.
    fn slot_item(&self, slot: &str) -> Option<&ItemInfo> {
        (self.slots.iter())
            .find(|(n, _)| n == slot)
            .and_then(|(_, it)| it.as_ref())
    }

    /// Рамка `a` «сюда можно» от предмета в руке: тот же вид; артефакт — по правилу [`Self::art_ok`];
    /// цистерна с топливом — у надетого неполного бака; предмет с запретом выброса на месте — нет.
    fn lit(&self, it: &ItemInfo, slot: &str) -> bool {
        let on = self.slot_item(slot).filter(|i| i.id != it.id);
        if on.is_some_and(|i| i.no_drop != 0) {
            return false;
        }
        if it.kind == CISTERN {
            return slot == "S_FuelTanks_0" && on.is_some_and(|t| pour_key(it, t, true).is_some());
        }
        if slot.starts_with("Art") {
            self.art_ok(it, slot)
        } else {
            fits(it, slot)
        }
    }

    /// Цена продажи стопки товара месту.
    fn goods_price(&self, kind: u8, count: u32) -> u32 {
        let price = self
            .view
            .goods_sell
            .get(usize::from(kind))
            .copied()
            .unwrap_or(0);
        price.saturating_mul(count)
    }

    /// Товар вида `kind` законен здесь (рынка нет — законен).
    fn legal(&self, kind: u8) -> bool {
        self.view
            .goods_legal
            .get(usize::from(kind))
            .copied()
            .unwrap_or(true)
    }

    pub fn sell_all_hold(&self) -> (u64, Vec<SellStep>) {
        let v = &self.view;
        let held = self.hand.as_ref().and_then(Hand::own_key);
        let mut sum = 0u64;
        let mut steps = Vec::new();
        let items = v
            .gear
            .iter()
            .rev()
            .filter(|g| !g.installed && g.kind != shop::HULL);
        let arts = v.artifacts.iter().rev().filter(|a| !a.installed);
        for (g, art) in items.map(|g| (g, false)).chain(arts.map(|g| (g, true))) {
            if held == Some(HoldKey::Item(g.id)) {
                continue;
            }
            let Some((p, s)) = item_step(g) else { continue };
            if art || !g.script {
                sum += u64::from(p);
            }
            steps.push(s);
        }
        for (k, c) in v.cargo.iter().enumerate().filter(|(_, c)| c.count > 0) {
            let kind = k as u8;
            if held == Some(HoldKey::Goods(kind)) {
                continue;
            }
            sum += u64::from(self.goods_price(kind, c.count));
            let cmd = ShipCmd::SellGoods {
                kind,
                count: c.count,
            };
            steps.push(if self.legal(kind) {
                SellStep::Sell(cmd)
            } else {
                SellStep::Illegal(cmd)
            });
        }
        (sum, steps)
    }

    /// Предел листания склада: первая ячейка последней полной строки, даже когда всё и так видно.
    fn store_last(&self) -> usize {
        (self.store_len() / 3 * 3).saturating_sub(3)
    }

    /// Склад на строку вверх или вниз: кнопкой, клавишей `↑` / `↓`, колесом. Вид кнопок клавиши и колесо не
    /// смотрят.
    pub fn store_scroll(
        &mut self,
        f: &mut Form,
        down: bool,
        lang: &dyn Fn(&str) -> Option<String>,
    ) {
        self.store_off = if down {
            (self.store_off + 3).min(self.store_last())
        } else {
            self.store_off.saturating_sub(3)
        };
        self.draw(f, lang);
    }

    /// Без номеров ячеек (сервер до протокола 99): предметы по списку, за ними товар.
    fn store_legacy(&self) -> bool {
        self.view.storage.iter().all(|it| it.cell.is_none())
            && self.view.storage_goods.iter().all(|g| g.cell == 0)
    }

    /// Ячейка предмета склада `i`.
    fn item_cell(&self, i: usize) -> usize {
        self.view
            .storage
            .get(i)
            .and_then(|it| it.cell)
            .map_or(i, |c| usize::try_from(c).unwrap_or(0))
    }

    /// Ячейка записи товара склада `g`.
    fn goods_cell(&self, g: usize) -> usize {
        if self.store_legacy() {
            self.view.storage.len() + g
        } else {
            self.view
                .storage_goods
                .get(g)
                .map_or(0, |x| usize::try_from(x.cell).unwrap_or(0))
        }
    }

    /// Ячеек склада: до последней занятой включительно.
    fn store_len(&self) -> usize {
        let items = (0..self.view.storage.len()).map(|i| self.item_cell(i) + 1);
        let goods = (0..self.view.storage_goods.len()).map(|g| self.goods_cell(g) + 1);
        items.chain(goods).max().unwrap_or(0)
    }

    /// Запись товара склада в ячейке `c`.
    fn store_goods(&self, c: usize) -> Option<mv_proto::StorageGoods> {
        (0..self.view.storage_goods.len())
            .find(|&g| self.goods_cell(g) == c)
            .map(|g| self.view.storage_goods[g])
    }

    /// Предмет склада в ячейке `c`.
    fn store_item(&self, c: usize) -> Option<&ItemInfo> {
        (0..self.view.storage.len())
            .find(|&i| self.item_cell(i) == c)
            .map(|i| &self.view.storage[i])
    }

    /// «Продать всё со склада»: по номерам ячеек склада этого места, от последней к первой,
    /// предметы и товар вперемешку. Товар: цена — `количество · цена продажи` здесь (незаконный тоже в оценке), шаг —
    /// команда мира «продать со склада», незаконный — с одним вопросом на всю продажу. Предмет — с ценой продажи
    /// (остаточной, с торговлей; транклюкатор — с вопросом). Взятого в руку на складе нет.
    pub fn sell_all_storage(&self) -> (u64, Vec<SellStep>) {
        let v = &self.view;
        let held = (self.hand.as_ref())
            .filter(|h| h.own_key().is_none())
            .map(Hand::key);
        let here = |k: HoldKey| Some(k) != held;
        let goods = (v.storage_goods.iter().enumerate())
            .filter(|(_, g)| g.count > 0 && here(HoldKey::Goods(g.kind)))
            .map(|(i, g)| {
                let cmd = ShipCmd::SellStoredGoods {
                    kind: g.kind,
                    count: g.count,
                };
                let step = if self.legal(g.kind) {
                    SellStep::Sell(cmd)
                } else {
                    SellStep::Illegal(cmd)
                };
                let price = self.goods_price(g.kind, g.count);
                (self.goods_cell(i), price, step)
            });
        let items = (v.storage.iter().enumerate())
            .filter(|(_, it)| here(HoldKey::Item(it.id)))
            .filter_map(|(i, it)| item_step(it).map(|(p, s)| (self.item_cell(i), p, s)));
        let mut rows: Vec<_> = items.chain(goods).collect();
        rows.sort_by_key(|(cell, ..)| std::cmp::Reverse(*cell));
        let sum = rows.iter().map(|(_, p, _)| u64::from(*p)).sum();
        (sum, rows.into_iter().map(|(.., s)| s).collect())
    }

    /// Панель «использовать»: видна (`x = 0`), если смотрим свой корабль (не скан) и в руке или под мышью
    /// артефакт с применением; иначе спрятана под схемой. Экран из аркады: только под мышью предмет с применением от
    /// скрипта, или в руке бесполезный предмет с кодом, а под мышью — другой. Выезд (6 точек за 20 мс) и створки — по
    /// часам экрана.
    fn use_allowed(&self) -> bool {
        !self.scan && !self.drone && (self.locked.is_empty() || self.script_ship)
    }

    fn use_panel(&self, f: &mut Form) {
        let held = match &self.hand {
            // Откуда взят предмет (трюм или склад), не проверяется.
            Some(Hand::Item { it, .. }) => usable(it),
            _ => false,
        };
        let under = self.hand.is_none() && self.under.as_ref().is_some_and(usable);
        let on = if self.arcade {
            let script = self.hand.is_none() && self.under.as_ref().is_some_and(|i| i.script_use);
            let over = match &self.hand {
                Some(Hand::Item { it, .. }) if it.kind == USELESS && it.usable => (self.zone(f))
                    .and_then(|z| self.zone_item(&z).map(|t| t.id != it.id))
                    .unwrap_or(false),
                _ => false,
            };
            script || over
        } else {
            held || under
        };
        let on = on
            && self.use_allowed()
            && (!self.script_ship
                || match &self.hand {
                    Some(Hand::Item { it, .. }) => it.kind == 74,
                    None => self.under.as_ref().is_some_and(|it| it.kind == 74),
                    _ => false,
                });
        // Выезд и уезд — по часам ([`Self::use_tick`]); здесь только цель и вид на месте.
        self.use_want.set(on);
        f.set_active("UsePanel", self.use_allowed() && self.use_out > 0);
        if let Some(id) = f.find("UsePanel") {
            f.nodes[id].pos.0 = USE_HIDDEN - self.use_out;
        }
        f.relayout();
    }

    /// Панель своего флагмана. Геометрия, шрифт и заголовок из ML.Ship.
    fn draw_capital(&self, f: &mut Form, lang: &dyn Fn(&str) -> Option<String>) {
        let cap = self.view.capital.as_ref().filter(|_| !self.scan);
        let regular = cap.is_some_and(|c| c.flagship == 1);
        let available = cap.is_some_and(|c| c.bridge_available);
        f.set_active("PanelDestr", regular);
        f.set_active("DestrInto", regular && available);
        f.set_active(
            "CustomBridgeInto",
            available && cap.is_some_and(|c| c.flagship > 1),
        );
        let Some(c) = cap.filter(|_| regular) else {
            return;
        };
        let label = |key: &str| {
            lang(&format!("FormShip.Destr{key}"))
                .unwrap_or_default()
                .replace("<br>", "\n")
        };
        let value = |v: i32| format!("<color=0,71,234>{v}</color>");
        f.set_text(
            "IDestrEnergy",
            &label("Energy")
                .replace("<Value1>", &value(c.energy))
                .replace("<Value2>", &value(c.energy_max)),
        );
        f.set_text(
            "IDestrShields",
            &label(if c.shields { "IShield" } else { "NShield" }),
        );
        f.set_text(
            "IDestrCount",
            &label("Count")
                .replace("<Count>", &value(c.count as i32))
                .replace("<Cost>", &value(c.deploy_cost)),
        );
        let day = label("PerDay");
        for (name, sign, n) in [
            ("IDestrEnergyOut", "-", c.energy_out),
            ("IDestrEnergyIn", "+", c.energy_in),
        ] {
            f.set_text(
                name,
                &format!("{sign}{}", day.replace("<Value>", &value(n))),
            );
        }
    }

    /// Рамка корпуса `HullA`: корпус в руке — если свой не с запретом выброса, прочая рука — по ответу
    /// сервера `usable`, «Полный ремонт» — при неполной прочности.
    fn hull_hint(&self) -> bool {
        let own = (self.view.gear.iter()).find(|g| g.installed && g.kind == shop::HULL);
        if matches!(&self.hand, Some(Hand::Item { it, .. }) if it.kind == shop::HULL) {
            // Корабль — не станция и не транклюкатор.
            return !self.drone && self.locked.is_empty() && own.is_none_or(|g| g.no_drop == 0);
        }
        (self.hand.is_some() && own.is_some_and(|g| self.view.usable.contains(&g.id)))
            || (self.repair_hover && self.view.hull_short)
    }

    /// Показать места, трюм и сервисный центр по текущей руке.
    fn draw(&self, f: &mut Form, lang: &dyn Fn(&str) -> Option<String>) {
        let in_hand = |it: &ItemInfo| match &self.hand {
            Some(Hand::Item { it: h, .. }) => h.id == it.id,
            _ => false,
        };
        for (name, it) in &self.slots {
            let off = !has_place(&self.view.slots, name);
            let shown = it.as_ref().filter(|i| !in_hand(i) && !off);
            let art = name.starts_with("Art");
            let key = shown
                .and_then(shop::icon_key)
                .map(|k| format!("{k}{}", if art { "s" } else { "i" }));
            if let Some(k) = &key {
                f.set_image(&format!("{name}i"), k);
            }
            f.set_active(&format!("{name}i"), key.is_some());
            let broken = shown.is_some_and(|i| i.broken);
            // Наведение на доступный «Полный ремонт»: места надетого, что требует ремонта, — той
            // же плашкой `…a`, что место под предмет в руке.
            let fix = self.repair_hover && shown.is_some_and(needs_repair);
            // Подсветка кодом действия — ответ сервера `usable`.
            let lit =
                self.hand.is_some() && shown.is_some_and(|i| self.view.usable.contains(&i.id));
            // Место с предметом, у которого запрет выброса, не подсвечивается.
            let hint = !off
                && shown.is_none_or(|i| i.no_drop == 0)
                && (fix
                    || lit
                    || matches!(&self.hand, Some(Hand::Item { it, .. }) if self.lit(it, name)));
            // Плашка `…N` — только под годным предметом; у пустого места виден силуэт подложки схемы `2LeftShort`.
            // Рамка `…Ex`. Артефакт: годный, не «сюда», усилен или в руке
            // снаряжение-усилитель его вида — вместо `…n`. Снаряжение: годное, в руке артефакт, которому оно усилитель, —
            // вместо `…n` / `…a` / `…b`.
            let hand_item = match &self.hand {
                Some(Hand::Item { it, .. }) => Some(it),
                _ => None,
            };
            let is_art = |i: &ItemInfo| (8..=41).contains(&i.kind);
            let ex = match shown {
                Some(i) if art => {
                    !broken
                        && !hint
                        && (self.view.amplified.contains(&i.id)
                            || hand_item.is_some_and(|h| !is_art(h) && amp_for(h, i)))
                }
                Some(i) => !broken && hand_item.is_some_and(|h| amp_for(i, h)),
                None => false,
            };
            f.set_active(
                &format!("{name}n"),
                shown.is_some() && !broken && !hint && !ex,
            );
            f.set_active(&format!("{name}b"), !off && broken && !hint && !ex);
            f.set_active(&format!("{name}a"), hint && !ex);
            f.set_active(&format!("{name}off"), off);
            for s in ["Ex", "Set", "anim", "Repair"] {
                f.set_active(&format!("{name}{s}"), s == "Ex" && ex);
            }
            // Вживлённый микромодуль: метка `<место>Set` картинкой модуля.
            if let Some(k) = shown.and_then(|i| i.mm_icon.as_deref()) {
                f.set_image(&format!("{name}Set"), k);
                f.set_active(&format!("{name}Set"), true);
            }
        }
        // Центр схемы: в покое — кольцо `CenterNormal*` и портрет корабля.
        // Подсказка корпуса — только с корпусом в руке; кольцо повреждения — [`ring_damage`]. Анимация шлюза идёт всегда,
        // за створками.
        let hand_item = match &self.hand {
            Some(Hand::Item { it, .. }) => Some(it),
            _ => None,
        };
        let worn = (self.view.gear.iter()).find(|g| g.installed && g.kind == shop::HULL);
        let hull_hint = self.hull_hint();
        f.set_active("HullA", hull_hint);
        // `HullEx` — корпус усилил бы артефакт в руке, и `HullA` не горит.
        let hull_ex = !hull_hint
            && !self.scan
            && worn.is_some_and(|w| hand_item.is_some_and(|h| amp_for(w, h)));
        f.set_active("HullEx", hull_ex);
        for n in ["HullSet", "HullRepair"] {
            f.set_active(n, false);
        }
        f.set_active("GateAnim", true);
        if let Some((places, _)) = &self.repair_fx {
            for n in places {
                f.set_active(n, true);
            }
        }
        let hull_mm = self
            .view
            .gear
            .iter()
            .find(|g| g.installed && g.kind == shop::HULL && !in_hand(g))
            .and_then(|g| g.mm_icon.as_deref());
        if let Some(k) = hull_mm {
            f.set_image("HullSet", k);
            f.set_active("HullSet", true);
        }
        // Комплектации: нажата — непустая; выбранная — недоступна; у чужого корабля — без отметок.
        for (k, n) in ["Compl0", "Compl1", "Compl2"].iter().enumerate() {
            if let Some(id) = f.find(n) {
                let (sel, set) = match &self.view.configs {
                    Some((s, v)) => (usize::from(*s) == k, v.get(k).copied().unwrap_or(false)),
                    None => (false, false),
                };
                f.nodes[id].btn.down = set;
                f.nodes[id].btn.disable = sel;
            }
        }
        self.draw_ring(f);
        // Кольцо крутится в буфере без стартовой картинки.
        for k in ["CenterDamageAnim", "CenterNormalAnim"] {
            if let Some(id) = f.find(k) {
                f.nodes[id].p.insert("MvCarry".into(), "True".into());
            }
        }
        self.use_panel(f);
        self.draw_capital(f, lang);
        // «Зарядить все в слотах»: на месте услуг есть неполное ракетное орудие на месте.
        let rockets = !self.scan
            && self
                .view
                .gear
                .iter()
                .any(|g| g.installed && g.refill.is_some_and(|r| !r.fuel));
        f.set_active("LoadRocketsInSlots", rockets);
        // Полоса наград (протокол 39).
        super::rewards::fill_strip(f, &self.view.rewards, self.view.rewards_visible);
        let cell_key = |list: &[Hold], i: usize| {
            let e = list.get(i).filter(|e| match e {
                Hold::Hole => false,
                Hold::Item(it) => !in_hand(it),
                Hold::Goods { kind, .. } => {
                    !matches!(self.hand, Some(Hand::Goods { kind: k, store: false, .. }) if k == *kind)
                }
            });
            e.and_then(|e| match e {
                Hold::Goods { kind, .. } => goods_icon(*kind),
                Hold::Item(it) => shop::icon_key(it).map(|k| format!("{k}s")),
                Hold::Hole => None,
            })
        };
        // Раскрытый трюм: вместо `PanelRight` — `PanelRH`, вместо полосы `PanelLH` — навыки `PanelDS`.
        f.set_active("PanelRH", self.rh);
        f.set_active("PanelRight", !self.rh);
        self.place_right(f);
        f.set_active("PanelDS", self.rh);
        f.set_active("PanelLH", !self.rh);
        f.clear_added("PanelItemRH");
        if self.rh {
            for c in 0..RH_CELLS {
                if let Some(k) = cell_key(&self.grid, self.rh_off + c) {
                    let (col, row) = ((c % RH_COLS) as i32, (c / RH_COLS) as i32);
                    let r = Rect::new(col * RH_STEP, row * RH_STEP, RH_CELL, RH_CELL);
                    if let Some(id) = f.add_image("PanelItemRH", &k, r, 0.0) {
                        f.nodes[id].name = format!("RHItem{c}");
                        // Маленькая картинка товара меньше ячейки расширенного трюма.
                        f.nodes[id].p.insert("MvFit".into(), RH_CELL.to_string());
                    }
                }
            }
            f.relayout();
        }
        f.set_disabled("UpRH", self.rh_off == 0);
        f.set_disabled("DownRH", self.rh_off >= self.rh_last());
        for c in 0..HOLD_CELLS {
            let key = cell_key(&self.hold, self.hold_off + c);
            if let Some(k) = &key {
                f.set_image(&format!("S_{c}i"), k);
            }
            f.set_active(&format!("S_{c}i"), key.is_some());
        }
        // Листание полосы: стрелки недоступны на краях.
        f.set_disabled("S_Left", self.hold_off == 0);
        f.set_disabled("S_Right", self.hold_off >= self.strip_last());
        for c in 0..STORAGE_CELLS {
            let i = self.store_off + c;
            let key = match self.store_goods(i) {
                // Товар склада — `Bm.Items.2<вид>`; взятый в руку оставляет ячейку пустой.
                Some(g) => (!matches!(self.hand, Some(Hand::Goods { kind, store: true, .. }) if kind == g.kind))
                    .then(|| super::planet_ui::goods_icon_key(g.kind))
                    .flatten(),
                None => self
                    .store_item(i)
                    .filter(|it| !in_hand(it))
                    .and_then(shop::icon_key)
                    .map(|k| format!("{k}s")),
            };
            if let Some(k) = &key {
                f.set_image(&format!("Storage_{c}i"), k);
            }
            f.set_active(&format!("Storage_{c}i"), key.is_some());
        }
        // Склад задвинут — его панель на 366 выше (видна ручка `SC_Down`), выдвинут — на месте, ручка `SC_Up`;
        // между ними панель едет (`store_tick`).
        if let Some(id) = f.find("SC_Storage_Panel") {
            f.nodes[id].pos.1 = self.store_y;
        }
        f.set_active("SC_Down", !self.store_out);
        f.set_active("SC_Up", self.store_out);
        f.set_disabled("Storage_Up", self.store_off == 0);
        f.set_disabled("Storage_Down", self.store_off + 18 > self.store_last());
        self.service(f, lang);
        self.full_repair(f, lang);
        // Числа над схемой: «свободно» меньше 0 и «скорость» не больше 0 — красным.
        let (mass, free, speed, def) = numbers(&self.view, self.hand.as_ref());
        f.set_text("IMass", &mass.to_string());
        f.set_text("IEmpty", &free.to_string());
        f.set_text_color("IEmpty", if free < 0 { [255, 0, 0] } else { [0, 0, 0] });
        f.set_text("ISpeed", &speed.to_string());
        f.set_text_color("ISpeed", if speed <= 0 { [255, 0, 0] } else { [0, 0, 0] });
        f.set_text("IDef", &def);
        super::planet_ui::money_label(f, self.view.money, self.view.debt);
        f.set_active("PM_Money", true);
        // Место там же — без предмета в руке; предупреждения и мигание ведёт экран.
        if let Some(free) = self.free_in_hand() {
            f.set_text("PM_FreeSpace", &free.to_string());
        }
        f.set_active("ADD_Money", false);
        f.set_active("ADD_WarningMoney", false);
    }

    /// Сервисный центр: «починка» — предмет в руке требует ремонта; «продажа» — предмет с ценой продажи или
    /// товар; «зарядка / заправка» — бак, цистерна или ракетное орудие с недостачей:
    /// подпись `FormShip.Fuel` или `FormShip.Missile` с ценой всей недостачи.
    fn service(&self, f: &mut Form, lang: &dyn Fn(&str) -> Option<String>) {
        // Цена надетого корпуса нужна для зачёта в магазине. На экране корабля корпус продаётся только со склада.
        let prices = |it: &ItemInfo, stored: bool| {
            let sell = if it.kind == shop::HULL && !stored {
                None
            } else {
                it.sell
            };
            (it.repair, sell, it.refill)
        };
        let (repair, sell, refill) = match &self.hand {
            Some(Hand::Item { it, from }) => prices(it, *from == Src::Storage),
            // Товар продаётся из руки, откуда бы он ни был взят.
            Some(Hand::Goods { kind, count, .. }) => {
                (None, Some(self.goods_price(*kind, *count)), None)
            }
            None => self
                .under
                .as_ref()
                .map_or((None, None, None), |it| prices(it, self.stored(it.id))),
        };
        let key3 = match refill {
            Some(r) if !r.fuel => "FormShip.Missile",
            _ => "FormShip.Fuel",
        };
        let mut want = self.slot_want.get();
        for (slot, key, price) in [
            (1, "FormShip.Repair", repair),
            (2, "FormShip.Sell", sell),
            (3, key3, refill.map(|r| r.full)),
        ] {
            // В покое — закрытая полоса: кадр 0 `SC_Slot<n>_Anim`; при цене полоса выезжает
            // (`slot_tick`), на кадре 9 — кнопка с ценой. На экране из аркады — не выезжает.
            want[slot - 1] = price.is_some() && !self.arcade;
            if let (Some(p), Some(t)) = (price, lang(key)) {
                let t = t.replace("<br>", "\n").replace("<Money>", &p.to_string());
                f.set_text(&format!("SC_Slot{slot}_Text"), &t);
            }
        }
        self.slot_want.set(want);
        self.slot_show(f);
    }

    /// Искры мест, что починит «Полный ремонт»: надетое и корпус, кроме предмета в руке; орудия «за узлы» —
    /// только с узлами `nodes`. Пусто — платить не за что.
    pub(super) fn full_places(&self, nodes: bool) -> Vec<String> {
        let hand = self.held_item();
        self.slots
            .iter()
            .filter(|(n, it)| {
                !n.starts_with("Art")
                    && it.as_ref().is_some_and(|i| {
                        i.repair.is_some()
                            && i.full_repair
                            && Some(i.id) != hand
                            && (nodes || i.repair_nodes == 0)
                    })
            })
            .map(|(n, _)| {
                if n == "S_Hull_0" {
                    "HullRepair".to_owned()
                } else {
                    format!("{n}Repair")
                }
            })
            .collect()
    }

    /// «Полный ремонт» ушёл серверу: искры и звук; платить не за что — ничего.
    pub(super) fn full_repair_sent(&mut self, f: &mut Form, nodes: bool) {
        let places = self.full_places(nodes);
        if places.is_empty() {
            return;
        }
        for n in &places {
            f.set_active(n, true);
        }
        self.repair_fx = Some((places, None));
        f.events.push(Event::Sound("Sound.Repair".into()));
        self.load_all_sent();
    }

    /// «Полный ремонт»: сумма ремонта надетого, что требует ремонта (`FormShip.RepairAll`, при нуле —
    /// `FormShip.FullRepareNo`); кнопка недоступна при нуле.
    pub(super) fn full_repair(&self, f: &mut Form, lang: &dyn Fn(&str) -> Option<String>) {
        let sum = self.repair_sum();
        let text = if sum > 0 {
            lang("FormShip.RepairAll").map_or_else(
                || sum.to_string(),
                |t| t.replace("<Money>", &sum.to_string()),
            )
        } else {
            lang("FormShip.FullRepareNo").unwrap_or_default()
        };
        f.set_text("FullRepareSum", &text);
        f.set_disabled("SC_RepareFull_But", sum == 0);
    }

    /// Сумма ремонта всего надетого, кроме предмета в руке.
    fn repair_sum(&self) -> u64 {
        let held = match &self.hand {
            Some(Hand::Item { it, .. }) => Some(it.id),
            Some(Hand::Goods { .. }) => None,
            None => self.under.as_ref().map(|i| i.id),
        };
        self.view
            .gear
            .iter()
            .filter(|g| g.installed && g.full_repair && Some(g.id) != held)
            .filter_map(|g| g.repair)
            .map(u64::from)
            .sum()
    }

    /// Мышь над местом схемы, ячейкой трюма, шлюзом или ячейкой склада (щелчок туда — не «вне окна»).
    pub fn over_zone(&self, f: &Form) -> bool {
        self.zone(f).is_some()
    }

    /// Зона мыши под точкой: место схемы (кроме мест, которых нет в корпусе), ячейка трюма, шлюз, ячейка склада.
    fn zone(&self, f: &Form) -> Option<Zone> {
        let (x, y) = f.mouse;
        let hit = |n: &str| f.find(n).is_some_and(|id| f.nodes[id].clip.has(x, y));
        if let Some((name, _)) = self
            .slots
            .iter()
            .find(|(n, _)| has_place(&self.view.slots, n) && hit(&format!("{n}z")))
        {
            return Some(Zone::Slot(name.clone()));
        }
        if self.rh {
            // Ячейки раскрытого трюма — по сетке от `PanelItemRH` (зон у них нет).
            let p = f.find("PanelItemRH").map(|id| f.nodes[id].rect)?;
            let (dx, dy) = (x - p.x, y - p.y);
            if dx >= 0 && dy >= 0 && dx % RH_STEP < RH_CELL && dy % RH_STEP < RH_CELL {
                let (col, row) = ((dx / RH_STEP) as usize, (dy / RH_STEP) as usize);
                if col < RH_COLS && row < RH_CELLS / RH_COLS {
                    return Some(Zone::Hold(self.rh_off + row * RH_COLS + col));
                }
            }
        } else if let Some(c) = (0..HOLD_CELLS).find(|c| hit(&format!("S_{c}z"))) {
            return Some(Zone::Hold(self.hold_off + c));
        }
        if hit("GateZone") {
            return Some(Zone::Gate);
        }
        // Пока панель едет, нажатие не действует.
        if f.find("UsePanel").is_some_and(|id| f.nodes[id].active)
            && self.use_out == USE_HIDDEN
            && hit("UseZone")
        {
            return Some(Zone::Use);
        }
        // У ячеек склада зон нет — ловит прямоугольник значка (он бывает выключен, поэтому не `clip`); у задвинутого
        // склада ячеек под мышью нет.
        if !self.store_out {
            return None;
        }
        (0..STORAGE_CELLS)
            .find(|c| {
                f.find(&format!("Storage_{c}i"))
                    .is_some_and(|id| f.nodes[id].rect.has(x, y))
            })
            .map(|c| Zone::Storage(self.store_off + c))
    }

    /// Элемент формы, на котором стоит место под мышью: зона места схемы или ячейки полосы, сетка раскрытого трюма,
    /// значок ячейки склада.
    pub fn place_node(&self, f: &Form) -> Option<crate::forms::NodeId> {
        match self.zone(f)? {
            Zone::Slot(n) => f.find(&format!("{n}z")),
            Zone::Hold(_) if self.rh => f.find("PanelItemRH"),
            Zone::Hold(c) => f.find(&format!("S_{}z", c - self.hold_off)),
            Zone::Storage(c) => f.find(&format!("Storage_{}i", c - self.store_off)),
            _ => None,
        }
    }

    pub(super) fn clear_card(&mut self, f: &mut Form) {
        self.under = None;
        self.under_goods = None;
        self.leave_t = None;
        f.set_active("PII", false);
        f.set_active("InfoHull", false);
        f.shown_card = None;
    }

    /// Мышь над местом, которое слушает нажатие левой, а не отпускание: места
    /// снаряжения и артефактов, ячейки трюма — и взять, и положить. Корпус, склад, шлюз, «использовать» и кнопки — на
    /// отпускание.
    pub fn press_zone(&self, f: &Form) -> bool {
        f.hover.is_none() && self.press_spot(f)
    }

    /// Точка мыши — место «на нажатие», что бы над ним ни лежало: отпускание там не действует, даже если нажали в другом
    /// месте.
    pub fn press_spot(&self, f: &Form) -> bool {
        !self.scan
            && match self.zone(f) {
                Some(Zone::Slot(n)) => n != "S_Hull_0",
                Some(Zone::Hold(_)) => true,
                _ => false,
            }
    }

    pub(super) fn moved_by_hand(&self, was: Option<&Hand>) -> bool {
        match (was, &self.hand) {
            (None, Some(h)) => h.own_key().is_some(),
            // Щелчок по дыре полосы.
            (None, None) => self.moved,
            (Some(_), None) => self.put_snd,
            (Some(_), Some(_)) => self.idle,
        }
    }

    /// Щелчок левой кнопкой: по месту, ячейке трюма или кнопке сервисного центра (`button`). Возвращает команды
    /// серверу; ячейки трюма меняет [`Self::commit`] — после окна количества, если оно нужно.
    pub fn click(
        &mut self,
        f: &mut Form,
        button: Option<&str>,
        lang: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<ShipCmd> {
        // Признаки прошлого щелчка этого не касаются — и там, где выход раньше («Полный ремонт», склад ↔ трюм).
        self.put_snd = false;
        self.still = false;
        self.idle = false;
        // Экран сканера — только просмотр: листание полосы трюма.
        if self.scan && !matches!(button, Some("S_Left" | "S_Right")) {
            return vec![];
        }
        if !matches!(button, Some("S_Left" | "S_Right")) {
            self.next_goods_action();
        }
        // Комплектация `k`: выбрать и надеть (не выбранная, свой корабль).
        if let Some(k) = button
            .and_then(|b| b.strip_prefix("Compl"))
            .and_then(|d| d.parse::<u8>().ok())
        {
            return match &self.view.configs {
                Some((sel, _)) if *sel != k => vec![ShipCmd::ComplPick {
                    k,
                    install: !self.ctrl,
                    hand: self.held_item(),
                }],
                _ => vec![],
            };
        }
        // «Полный ремонт»: не хватает денег — `Sound.NoMoney` и мигание (экран планеты); иначе звук
        // `Sound.Repair` и искры на местах, что чинятся.
        if button == Some("SC_RepareFull_But") {
            let sum = self.repair_sum();
            if sum == 0 {
                return vec![];
            }
            if sum > self.view.money {
                self.no_money = true;
                return vec![];
            }
            self.squeeze();
            let hand = self.held_item();
            // С орудиями «за узлы» сначала вопрос сервера об узлах: звук и искры — после ответа.
            if self.view.gear.iter().any(|g| {
                let held = Some(g.id) == hand;
                g.installed && !held && g.full_repair && g.repair_nodes > 0
            }) {
                return vec![ShipCmd::RepairAll { hand }];
            }
            self.full_repair_sent(f, true);
            return vec![ShipCmd::RepairAll { hand }];
        }
        match button {
            Some(b @ ("ToRH" | "FromRH")) => {
                self.rh = b == "ToRH";
                self.right_x = RIGHT_TO;
                self.rh_off = 0;
                self.draw(f, lang);
                return vec![];
            }
            Some(b @ ("UpRH" | "DownRH")) => {
                let d = if b == "UpRH" { -5 } else { 5 };
                self.rh_off = (self.rh_off as i64 + d).clamp(0, self.rh_last() as i64) as usize;
                self.draw(f, lang);
                return vec![];
            }
            Some(b @ ("SC_Down" | "SC_Up")) => {
                self.store_out = b == "SC_Down";
                self.draw(f, lang);
                return vec![];
            }
            Some(b @ ("Storage_Up" | "Storage_Down")) => {
                self.store_scroll(f, b == "Storage_Down", lang);
                return vec![];
            }
            Some("SortStorageByType") => {
                return vec![ShipCmd::SortStorage(mv_core::ml::StorageSort::Type)];
            }
            Some("SortStorageBySize") => {
                return vec![ShipCmd::SortStorage(mv_core::ml::StorageSort::Size)];
            }
            Some("SortStorageByMoney") => {
                return vec![ShipCmd::SortStorage(mv_core::ml::StorageSort::Money)];
            }
            Some("SortTypeRH") => self.hold_sort(f, mv_core::ml::StorageSort::Type, lang),
            Some("SortSizeRH") => self.hold_sort(f, mv_core::ml::StorageSort::Size, lang),
            Some("SortMoneyRH") => self.hold_sort(f, mv_core::ml::StorageSort::Money, lang),
            // Только корабль игрока и его транклюкатор; порядок обхода — у мира.
            Some(b @ ("StorageToShip" | "ShipToStorage")) => {
                let hand = self.script_hand();
                let station = !self.locked.is_empty() && !self.drone;
                let some = if b == "StorageToShip" {
                    !self.view.storage.is_empty() || !self.view.storage_goods.is_empty()
                } else {
                    self.hold.iter().any(|h| h.key().is_some())
                };
                return match (some && !station, b) {
                    (false, _) => vec![],
                    (true, "StorageToShip") => vec![ShipCmd::AllFromStorage { hand }],
                    (true, _) => vec![ShipCmd::AllToStorage { hand }],
                };
            }
            _ => {}
        }
        if let Some(d) = match button {
            Some("S_Left") => Some(-1),
            Some("S_Right") => Some(1),
            _ => None,
        } {
            self.hold_off = (self.hold_off as i64 + d).clamp(0, self.strip_last() as i64) as usize;
            self.draw(f, lang);
            return vec![];
        }
        if button.is_none() && self.zone(f).is_some_and(|z| self.leaving(&z)) {
            return vec![];
        }
        let empty = self.hand.is_none();
        let place = match self.zone(f) {
            Some(Zone::Slot(n)) if button.is_none() && n != "S_Hull_0" => Some(n),
            _ => None,
        };
        // Гипер и бой аркады: отказ места снаряжения — первым, рука та же; без окна — только пустая
        // рука над пустым местом. Места артефактов его не проверяют.
        if let Some(n) = &place
            && self.view.gear_locked
            && !n.starts_with("Art")
            && !(empty && self.slot_item(n).is_none())
        {
            self.refusal = Some("FormShip.NoEquipChangeInHyper");
            self.refusal_sound = true;
            return vec![];
        }
        let sold_price = match &self.hand {
            Some(Hand::Item { it, .. }) => it.sell.filter(|_| it.no_drop == 0),
            _ => None,
        };
        self.after = None;
        self.moved = false;
        self.short = false;
        let mut home = false;
        let mut hole = false;
        let out = match (button, self.hand.clone()) {
            // Починенный предмет сервер сам ставит на место; до ответа и при отказе он в руке.
            (Some("SC_Slot1_But"), Some(Hand::Item { it, .. })) => {
                self.keep = self.hand.clone();
                self.after = Some(After::Squeeze);
                let id = it.id;
                self.wait = Some((it, None));
                vec![ShipCmd::RepairItem { id }]
            }
            (Some("SC_Slot2_But"), Some(Hand::Item { it, .. })) => {
                self.after = Some(After::Squeeze);
                vec![ShipCmd::SellItem { id: it.id }]
            }
            // Слот 3: `k = min(недостача, ⌊деньги / цена единицы⌋)`; `k = 0` — нет денег, предмет в руке; иначе
            // покупка `k` (с `Ctrl` — окно количества). После заправки бак остаётся в руке, заряженное орудие сервер ставит
            // в первое свободное место, а без места оно тоже остаётся в руке.
            (Some("SC_Slot3_But"), Some(Hand::Item { it, .. })) => match it.refill {
                Some(r) => {
                    let afford = if r.unit > 0.0 {
                        (self.view.money as f64 / r.unit).floor()
                    } else {
                        f64::from(r.lack)
                    };
                    let k = afford.min(f64::from(r.lack)).max(0.0) as u32;
                    if k == 0 {
                        self.no_money = true;
                        vec![]
                    } else {
                        self.keep = self.hand.clone();
                        self.after = Some(After::Squeeze);
                        let id = it.id;
                        if !r.fuel {
                            self.wait = Some((it, None));
                        }
                        vec![ShipCmd::Refill {
                            id,
                            n: k,
                            ask: self.ctrl,
                        }]
                    }
                }
                None => vec![],
            },
            (Some("SC_Slot2_But"), Some(Hand::Goods { kind, count, store })) => {
                self.after = Some(After::Squeeze);
                vec![ShipCmd::SellHandGoods { kind, count, store }]
            }
            (Some(_), _) => return vec![],
            (None, None) => {
                if let Some(z) = self.zone(f) {
                    hole = matches!(z, Zone::Hold(c) if self.strip_hole(c));
                    self.take(z);
                    if let Some(h) = &self.hand {
                        self.moved = h.own_key().is_some();
                        self.clear_card(f);
                    }
                    // Дыра полосы — как взятие, хотя в руке ничего; в гипере — перерисовка.
                    self.moved |= hole && !self.redraw_only();
                }
                vec![]
            }
            (None, Some(hand)) => match self.zone(f) {
                Some(Zone::Slot(slot)) => self.on_slot(&slot, hand, lang),
                Some(Zone::Hold(c)) => self.on_hold(c, hand, lang),
                Some(Zone::Storage(c)) => self.on_storage(c, hand),
                Some(Zone::Gate) if hand.own_hull() => vec![],
                Some(Zone::Gate) => {
                    self.after = Some(After::Squeeze);
                    match hand {
                        Hand::Item { it, .. } => vec![ShipCmd::Drop { id: it.id }],
                        // Товар со склада — в шлюз прямо со склада; стопка больше одной — окном количества.
                        Hand::Goods {
                            kind,
                            count,
                            store: true,
                        } => vec![ShipCmd::DropStoredGoods { kind, count }],
                        Hand::Goods { kind, count, .. } => {
                            vec![ShipCmd::DropGoods { kind, count }]
                        }
                    }
                }
                // Панель «использовать»: предмет с применением возвращается, и сервер исполняет код; без
                // применения и товар остаются в руке.
                Some(Zone::Use) => match hand {
                    Hand::Item { it, .. }
                        if usable(&it)
                            && self.use_allowed()
                            && (!self.script_ship || it.kind == 74) =>
                    {
                        let mut out = self.give_back();
                        out.push(ShipCmd::Use {
                            id: it.id,
                            kind: it.kind,
                        });
                        out
                    }
                    _ => vec![],
                },
                // Мимо — вернуть.
                None => {
                    home = true;
                    self.give_back()
                }
            },
        };
        let nothing = out.is_empty() && !self.put_snd;
        let out = self.check_removal(out);
        let agreed = self.refusal.is_none() && self.refusal_ban.is_none();
        // Место артефакта на товар и на неподходящий предмет не отвечает вовсе.
        self.idle = place.is_some_and(|n| !n.starts_with("Art"))
            && !empty
            && nothing
            && agreed
            && !self.redraw_only();
        self.moved |= !home && self.put_snd && agreed || self.idle;
        self.after_click(&out);
        // Звуки руки: взять — `SlotGet`; поставить, в трюм, на склад — `SlotPut`; в шлюз —
        // `Drop`; замена корпуса, свой корпус обратно и возврат — без звука.
        // Стопка товара больше одной штуки уходит в окно количества — звук там, на «ОК».
        let sound = if empty && (self.hand.is_some() || hole) {
            Some("Sound.SlotGet")
        } else if !home
            && (self.put_snd
                || out.iter().any(|c| {
                    matches!(
                        c,
                        ShipCmd::Place { .. }
                            | ShipCmd::Install { on: false, .. }
                            | ShipCmd::ToStorage { .. }
                            | ShipCmd::StoredGoodsAt { .. }
                            | ShipCmd::FromStorage { ask: false, .. }
                            | ShipCmd::GoodsToStorage { count: 1, .. }
                            | ShipCmd::GoodsFromStorage {
                                count: 1,
                                onto: None,
                                ..
                            }
                            | ShipCmd::GoodsFromStorage {
                                ask: false,
                                onto: None,
                                ..
                            }
                    ) || matches!(c, ShipCmd::FromStorageOnto { id, onto }
                        if self.stack_item(*id).is_none() && !merges(&self.view, *id, *onto))
                }))
        {
            Some("Sound.SlotPut")
        } else if out.iter().any(|c| {
            matches!(
                c,
                ShipCmd::Drop { .. }
                    | ShipCmd::DropGoods { count: 1, .. }
                    | ShipCmd::DropStoredGoods { .. }
            )
        }) {
            Some("Sound.Drop")
        } else if out.iter().any(|c| match c {
            // Продажа: товар — всегда, предмет — если цена ≠ 0; стопка — в окне количества, звук на «ОК». Незаконный товар и транклюкатор ждут
            // ответа на вопрос.
            ShipCmd::SellHandGoods { count: 1, kind, .. } => !self.illegal_goods(*kind),
            ShipCmd::SellItem { id } => {
                self.stack_item(*id).is_none()
                    && self.drone_item(*id).is_none()
                    && sold_price.is_some_and(|p| p > 0)
            }
            _ => false,
        }) {
            Some("Sound.Sell")
        } else {
            None
        };
        if let Some(s) = sound {
            f.events.push(Event::Sound(s.into()));
        }
        // Взять с места или из трюма и положить обратно — тоже перестройка; взять со склада, взять свой корпус
        // и вернуть — нет.
        let took = empty
            && match &self.hand {
                Some(Hand::Item { it, from }) => *from != Src::Storage && it.kind != shop::HULL,
                Some(Hand::Goods { store, .. }) => !store,
                None => false,
            };
        if (took || hole || self.put_snd || self.idle) && !self.redraw_only() {
            self.ring_again(!out.is_empty());
        }
        self.draw(f, lang);
        out
    }

    /// Колесо над экраном корабля: склад на строку над `SC_Panel` (`store` — склад доступен), раскрытый трюм —
    /// над его сеткой, полоса трюма на ячейку — в прочих местах. Над доп. сведениями при свёрнутом трюме — `false`:
    /// их листает экран ([`super::pilot::add_info_wheel`]).
    pub fn wheel(
        &mut self,
        f: &mut Form,
        down: bool,
        store: bool,
        lang: &dyn Fn(&str) -> Option<String>,
    ) -> bool {
        let (x, y) = f.mouse;
        let over = |n: &str| {
            f.find(n)
                .is_some_and(|id| f.nodes[id].active && f.nodes[id].clip.has(x, y))
        };
        if store && over("SC_Panel") {
            self.store_scroll(f, down, lang);
        } else if self.rh && over("PanelItemRH") {
            self.click(f, Some(if down { "DownRH" } else { "UpRH" }), lang);
        } else if !self.rh && over("PanelAddInfo") {
            return false;
        } else {
            self.click(f, Some(if down { "S_Right" } else { "S_Left" }), lang);
        }
        true
    }

    pub(super) fn pour_at(&self, f: &Form) -> Option<(&'static str, u32, u32)> {
        if self.scan {
            return None;
        }
        let Hand::Item { it, .. } = self.hand.as_ref()? else {
            return None;
        };
        let z = self.zone(f)?;
        let slot = matches!(z, Zone::Slot(_));
        if !slot && !matches!(z, Zone::Hold(_)) {
            return None;
        }
        // В гипере и в бою аркады место схемы — отказ без вопроса ([`Self::click`]).
        if slot && (it.fit_locked || self.view.gear_locked) {
            return None;
        }
        let t = self.zone_item(&z)?;
        Some((pour_key(it, t, slot)?, it.id, t.id))
    }

    /// Открыт вопрос о переливе над ячейкой трюма под мышью: «Отмена» положит предмет в неё ([`Self::put_asked`]).
    pub(super) fn ask_here(&mut self, f: &Form) {
        self.asked = match self.zone(f) {
            Some(Zone::Hold(c)) => Some(c),
            _ => None,
        };
    }

    /// «Отмена» вопроса о переливе или вживлении: над местом схемы и корпусом предмет остаётся в руке; над
    /// ячейкой трюма — дальше то же, что без вопроса: события «предмет на предмет» и укладка в эту ячейку.
    pub(super) fn put_asked(
        &mut self,
        f: &mut Form,
        lang: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<ShipCmd> {
        let (Some(c), Some(Hand::Item { it, .. })) = (self.asked.take(), &self.hand) else {
            return vec![];
        };
        let hand = it.id;
        let Some(Hold::Item(t)) = self.cells().get(c) else {
            return vec![];
        };
        let (target, swap) = (t.id, t.no_drop == 0);
        self.send_hand();
        self.after = Some(After::Put {
            key: HoldKey::Item(hand),
            cell: c,
            swap,
        });
        f.events.push(Event::Sound("Sound.SlotPut".into()));
        self.commit(f, lang);
        vec![ShipCmd::HoldPut { hand, target }]
    }

    /// Вопрос о вживлении микромодуля `it` в `t` — `MicroModuls.AddToItem`; до ответа модуль в руке.
    fn implant(
        &mut self,
        it: &ItemInfo,
        t: &ItemInfo,
        lang: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<ShipCmd> {
        let hi = |s: &str| format!("<color=255,240,100>{}</color>", super::infoship::plain(s));
        let text = lang("MicroModuls.AddToItem")
            .unwrap_or_default()
            .replace("<ModuleName>", &hi(&shop::name(it, lang)))
            .replace("<ItemName>", &hi(&shop::name(t, lang)));
        self.keep = self.hand.clone();
        vec![ShipCmd::Implant {
            module: it.id,
            item: t.id,
            text,
        }]
    }

    /// Рука над местом схемы.
    fn on_slot(
        &mut self,
        slot: &str,
        hand: Hand,
        lang: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<ShipCmd> {
        let target = self.slot_item(slot).cloned();
        self.asked = None;
        // Корпус с запретом выброса не заменить: ни окна, ни событий, рука та же.
        if slot == "S_Hull_0"
            && matches!(&hand, Hand::Item { it, .. } if it.kind == shop::HULL)
            && (self.drone
                || !self.locked.is_empty()
                || target.as_ref().is_some_and(|t| t.no_drop != 0))
        {
            return vec![];
        }
        if let (Hand::Item { it, .. }, Some(t)) = (&hand, &target)
            && it.kind == MODULE
            && it.fits.contains(&t.id)
        {
            // В гипере и перед боем аркады место схемы — отказ без вопроса, модуль в руке; корпус — можно.
            if it.fit_locked && slot != "S_Hull_0" {
                self.refusal = Some("FormShip.NoEquipChangeInHyper");
                self.refusal_sound = true;
                return vec![];
            }
            return self.implant(it, t, lang);
        }
        // Перелив цистерны в надетый бак — тоже действие места схемы: тот же отказ, цистерна в руке.
        if let (Hand::Item { it, .. }, Some(t)) = (&hand, &target)
            && it.fit_locked
            && pour_key(it, t, true).is_some()
        {
            self.refusal = Some("FormShip.NoEquipChangeInHyper");
            self.refusal_sound = true;
            return vec![];
        }
        // Предмет или товар на предмет — событие, без него в местах — ничего: рука та же.
        // На корпусе за событием предмета идёт обычное действие, его делает мир.
        if let Some(ev) = drop_on_item(&hand, Some(slot), target.as_ref()) {
            if slot != "S_Hull_0" || matches!(hand, Hand::Goods { .. }) {
                self.keep = Some(hand);
            } else if let Hand::Item { it, .. } = &hand {
                self.still = it.kind != shop::HULL;
            }
            return vec![ev];
        }
        let Hand::Item { it, from } = hand else {
            return vec![];
        };
        if from == Src::Slot(slot.to_string()) {
            // Своё же место — обычное «поставить» со звуком; свой корпус — возврат, молча.
            self.put_snd = slot != "S_Hull_0";
            return self.give_back();
        }
        if !fits(&it, slot) || (slot.starts_with("Art") && !self.art_ok(&it, slot)) {
            return vec![];
        }
        self.put(slot, it, from)
    }

    /// Рука над ячейкой трюма `c`: полоса — вставка перед ячейкой или в дыру,
    /// раскрытый трюм — обмен с жильцом клетки.
    fn on_hold(
        &mut self,
        c: usize,
        hand: Hand,
        lang: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<ShipCmd> {
        let own = hand.own_key();
        let cell = (self.cells().get(c))
            .filter(|h| h.key().is_some() && h.key() != own)
            .cloned();
        let target = match &cell {
            Some(Hold::Item(t)) => Some(t.clone()),
            _ => None,
        };
        let put = After::Put {
            key: hand.key(),
            cell: c,
            // Лежащий с запретом выброса в руку обменом не берётся; с товаром в руке запрет не проверяется.
            swap: matches!(hand, Hand::Goods { .. })
                || target.as_ref().is_none_or(|t| t.no_drop == 0),
        };
        match hand {
            Hand::Item { it, from } => {
                if it.kind == shop::HULL {
                    // Корпус в трюм нельзя — окно `FormShip.HullInHoldError`, корпус возвращается.
                    self.refusal = Some("FormShip.HullInHoldError");
                    self.hand = None;
                    return vec![];
                }
                if let Some(t) = &target
                    && it.kind == MODULE
                    && it.fits.contains(&t.id)
                {
                    self.asked = Some(c);
                    return self.implant(&it, t, lang);
                }
                self.put_snd = true;
                self.after = Some(put);
                let same = target.as_ref().is_some_and(|t| same_stack(&it, t));
                // Стопка из трюма на годную — вся рука вливается в неё: обмена клеток нет, рука пуста.
                if same && from == Src::Hold {
                    self.still = true;
                    self.put_snd = false;
                    self.after = None;
                }
                // Стопка со склада в трюм: окно количества; на годную стопку —
                // слияние с ней. Клетка раскрытого трюма занята другим — обмен всей стопкой, без окна.
                if it.stack.is_some()
                    && from == Src::Storage
                    && (same || !self.rh || cell.is_none())
                {
                    self.put_snd = false;
                    // Одна единица — без окна, но без места в трюме остаётся в руке.
                    if it.stack == Some(1) && self.view.free <= 0 {
                        self.after = None;
                        return vec![];
                    }
                    if same {
                        self.after = None;
                    }
                    return match target {
                        Some(t) => vec![ShipCmd::FromStorageOnto {
                            id: it.id,
                            onto: t.id,
                        }],
                        None => vec![ShipCmd::FromStorage {
                            id: it.id,
                            ask: it.stack.is_some_and(|n| n > 1),
                        }],
                    };
                }
                let held = Hand::Item {
                    it: it.clone(),
                    from: from.clone(),
                };
                if let Some(ev) = drop_on_item(&held, None, target.as_ref()) {
                    return vec![ev];
                }
                let id = it.id;
                let cmd = match from {
                    Src::Slot(_) if it.installed => ShipCmd::Install { id, on: false },
                    Src::Storage => ShipCmd::FromStorage { id, ask: false },
                    // Снятый со схемы событием «предмет на предмет» у мира уже не надет.
                    Src::Hold | Src::Slot(_) => ShipCmd::HandBack { id, slot: None },
                };
                hand_put(&it, true, vec![cmd])
            }
            Hand::Goods {
                kind,
                count,
                store: false,
            } => {
                // Своя же стопка — только ячейка; на предмете — ещё событие 21: звук и перестройка —
                // по его итогу ([`Self::goods_used`]).
                self.put_snd = target.is_none();
                self.goods_onto(target.as_ref().map(|t| t.id), false);
                self.after = Some(put);
                self.hand = None;
                target.map_or_else(Vec::new, |t| {
                    vec![ShipCmd::GoodsOnItem {
                        kind,
                        count,
                        target: t.id,
                        store: false,
                    }]
                })
            }
            Hand::Goods { kind, count, .. } => {
                // Клетка раскрытого трюма с тем же товаром: складывается, и весь товар — в руку, уже из трюма.
                if self.rh
                    && let Some(Hold::Goods { kind: k, count: n }) = cell
                    && k == kind
                {
                    self.put_snd = true;
                    self.left.push(HoldKey::Goods(kind));
                    self.keep = Some(Hand::Goods {
                        kind,
                        count: count.saturating_add(n),
                        store: false,
                    });
                    return vec![ShipCmd::GoodsFromStorage {
                        kind,
                        count,
                        ask: false,
                        onto: None,
                    }];
                }
                // Со склада — окно количества; занятая клетка раскрытого трюма — обмен, весь товар сразу.
                self.goods_onto(target.as_ref().map(|t| t.id), false);
                self.after = Some(put);
                vec![ShipCmd::GoodsFromStorage {
                    kind,
                    count,
                    ask: !(self.rh && cell.is_some()),
                    onto: target.map(|t| t.id),
                }]
            }
        }
    }

    fn next_goods_action(&mut self) {
        self.goods_serial += 1;
        self.goods_sent = None;
    }

    /// Товар уходит на предмет трюма `target`: ячейки — до итога события.
    fn goods_onto(&mut self, target: Option<u32>, short: bool) {
        self.goods_sent = target.map(|target| GoodsSent {
            hold: self.hold.clone(),
            grid: self.grid.clone(),
            target,
            short,
        });
    }

    /// Итог события 21 «товар на предмет»: уложен (`laid`) — ячейки уже те; иначе товар в ячейку не лёг, в руке
    /// остаток `left`. Рука, занятая тем временем другим, не меняется. `true` — товар клало сокращение правой кнопки.
    pub(super) fn goods_used(
        &mut self,
        hand: mv_core::ml::ShipHand,
        left: u32,
        laid: bool,
    ) -> bool {
        let sent = self.goods_sent.take();
        let short = sent.as_ref().is_some_and(|s| s.short);
        let mv_core::ml::ShipHand::Goods { kind, store, .. } = hand else {
            return short;
        };
        let free = match &self.hand {
            None => true,
            Some(Hand::Goods {
                kind: k, store: st, ..
            }) => (*k, *st) == (kind, store),
            Some(Hand::Item { it, .. }) => sent.as_ref().is_some_and(|s| s.target == it.id),
        };
        if laid || !free {
            return short;
        }
        if let Some(s) = sent {
            self.put_back(s.hold, s.grid);
        }
        self.hand = (left > 0).then_some(Hand::Goods {
            kind,
            count: left,
            store,
        });
        if left > 0 && !store && !self.left.contains(&HoldKey::Goods(kind)) {
            self.left.push(HoldKey::Goods(kind));
        }
        short
    }

    /// Рука над ячейкой склада `c`: в эту ячейку со вставкой, и в свою же — «положить в ячейку» закрывает пустую
    /// `c + 1`, а счётная стопка и туда ложится новой записью. Взятое с корабля дыры в полосе не
    /// оставляет.
    fn on_storage(&mut self, c: usize, hand: Hand) -> Vec<ShipCmd> {
        if hand.own_hull() {
            let Some(id) = self
                .store_item(c)
                .filter(|i| i.kind == shop::HULL)
                .map(|i| i.id)
            else {
                return vec![];
            };
            self.hand = None;
            return vec![ShipCmd::SwapHull { id }];
        }
        if hand.own_key().is_some() {
            self.after = Some(After::Squeeze);
        }
        match hand {
            Hand::Item { it, .. } => vec![ShipCmd::ToStorage {
                id: it.id,
                cell: i32::try_from(c).ok(),
            }],
            Hand::Goods {
                kind,
                count,
                store: false,
            } => vec![ShipCmd::GoodsToStorage {
                kind,
                count,
                ask: true,
                cell: i32::try_from(c).ok(),
            }],
            Hand::Goods { kind, .. } => vec![ShipCmd::StoredGoodsAt {
                kind,
                cell: i32::try_from(c).unwrap_or(0),
            }],
        }
    }

    /// Вернуть руку туда, откуда взято: снятое с места — на место, взятое из трюма — в свою ячейку;
    /// предмет корабля при этом встаёт в конец списка (команда серверу).
    pub fn give_back(&mut self) -> Vec<ShipCmd> {
        let hand = self.hand.take();
        self.asked = None;
        self.wait = None;
        self.keep = None;
        self.after = None;
        let Some(hand) = hand else {
            return vec![];
        };
        if hand.own_hull() {
            return vec![];
        }
        self.left.retain(|k| *k != hand.key());
        self.rebuild_hold();
        // После возврата в раскрытый трюм порядок полосы — порядок клеток, без дыр.
        let from_hold = !matches!(
            hand,
            Hand::Item {
                from: Src::Slot(_),
                ..
            }
        );
        if self.rh && from_hold && hand.own_key().is_some() {
            self.hold = compact(&self.grid);
        }
        match hand {
            Hand::Item {
                it,
                from: Src::Slot(s),
            } => vec![ShipCmd::HandBack {
                id: it.id,
                slot: Some(place_no(&s)),
            }],
            Hand::Item {
                it,
                from: Src::Hold,
            } => vec![ShipCmd::HandBack {
                id: it.id,
                slot: None,
            }],
            _ => vec![],
        }
    }

    /// Предмет корабля или склада в руке — для комплектаций.
    pub fn held_item(&self) -> Option<u32> {
        match &self.hand {
            Some(Hand::Item { it, .. }) => Some(it.id),
            _ => None,
        }
    }

    /// Товар вида `kind` из руки продавать здесь незаконно — сначала вопрос `FormGS.NotPermitGoods`.
    pub fn illegal_goods(&self, kind: u8) -> bool {
        !self.legal(kind)
    }

    /// Взять в руку с места, из трюма или со склада; шлюз пустой рукой — ничего.
    /// Предмет под зоной: надетый в месте схемы или предмет ячейки трюма.
    fn zone_item(&self, z: &Zone) -> Option<&ItemInfo> {
        match z {
            Zone::Slot(slot) => self.slot_item(slot),
            Zone::Hold(c) => match self.cells().get(*c) {
                Some(Hold::Item(it)) => Some(it),
                _ => None,
            },
            _ => None,
        }
    }

    fn move_error(&self) -> &'static str {
        if self.drone {
            "FormShip.TrancMoveItemInvalid"
        } else {
            "FormShip.RuinMoveItemInvalid"
        }
    }

    fn fixed(&self, kind: u8) -> bool {
        if self.drone {
            matches!(kind, shop::TANK | shop::ENGINE)
        } else {
            self.locked.contains(&kind)
        }
    }

    /// Число запрета выброса у предмета, который команды продают, выбрасывают или кладут с корабля на склад.
    fn banned(&self, cmds: &[ShipCmd]) -> Option<u8> {
        let v = &self.view;
        let ship = || v.gear.iter().chain(&v.artifacts);
        cmds.iter().find_map(|c| {
            let it = match *c {
                ShipCmd::SellItem { id } | ShipCmd::Drop { id } => {
                    ship().chain(&v.storage).find(|i| i.id == id)
                }
                ShipCmd::ToStorage { id, .. } => ship().find(|i| i.id == id),
                _ => None,
            }?;
            (it.no_drop != 0).then_some(it.no_drop)
        })
    }

    fn check_removal(&mut self, cmds: Vec<ShipCmd>) -> Vec<ShipCmd> {
        if let Some(n) = self.banned(&cmds) {
            self.refusal_ban = Some(n);
            return vec![];
        }
        let sale =
            |c: &ShipCmd| matches!(c, ShipCmd::SellItem { .. } | ShipCmd::SellHandGoods { .. });
        if self.no_sale && cmds.iter().any(sale) {
            self.refusal_sale = true;
            self.after = None;
            return vec![];
        }
        if self.locked.is_empty() && !self.drone {
            return cmds;
        }
        for c in &cmds {
            let (id, away) = match *c {
                ShipCmd::SellItem { id } | ShipCmd::Drop { id } | ShipCmd::ToStorage { id, .. } => {
                    (id, true)
                }
                ShipCmd::Install { id, on: false } => (id, false),
                _ => continue,
            };
            let gear = &self.view.gear;
            let Some(it) = gear.iter().find(|it| it.id == id) else {
                continue;
            };
            let locked = it.installed && self.fixed(it.kind);
            let weapon = is_weapon(it.kind);
            let required = matches!(it.kind, shop::TANK | shop::ENGINE)
                || (!self.drone && (matches!(it.kind, 47 | 49) || weapon));
            if locked
                || (away
                    && required
                    && !gear.iter().any(|g| {
                        g.id != id && (g.kind == it.kind || (weapon && is_weapon(g.kind)))
                    }))
            {
                self.refusal = Some(self.move_error());
                self.refusal_item = Some(it.clone());
                self.refusal_sound = locked;
                self.keep = None;
                self.after = None;
                self.wait = None;
                return vec![];
            }
        }
        cmds
    }

    /// Предмет ячейки склада `c` на экране транклюкатора не взять: запрет выброса.
    fn kept_off(&self, c: usize) -> bool {
        self.drone && self.store_item(c).is_some_and(|it| it.no_drop != 0)
    }

    /// Дыра внутри полосы трюма: дальше есть занятые ячейки.
    fn strip_hole(&self, c: usize) -> bool {
        !self.rh
            && matches!(self.hold.get(c), Some(Hold::Hole))
            && self.hold[c..].iter().any(|h| h.key().is_some())
    }

    fn take(&mut self, z: Zone) {
        let from_storage = matches!(z, Zone::Storage(_));
        if matches!(z, Zone::Storage(c) if self.kept_off(c)) {
            return;
        }
        if let Zone::Slot(slot) = &z
            && let Some(it) = self
                .slots
                .iter()
                .find(|(n, _)| n == slot)
                .and_then(|(_, it)| it.as_ref())
            && self.fixed(it.kind)
        {
            self.refusal = Some(self.move_error());
            self.refusal_sound = true;
            self.refusal_item = Some(it.clone());
            self.hand = None;
            return;
        }
        self.hand = match z {
            Zone::Slot(slot) => self
                .slots
                .iter()
                .find(|(n, _)| *n == slot)
                .and_then(|(_, it)| it.clone())
                .filter(|it| self.can_take_slot(it))
                .map(|it| Hand::Item {
                    it,
                    from: Src::Slot(slot),
                }),
            Zone::Hold(c) => match self.cells().get(c) {
                Some(Hold::Goods { kind, count }) => Some(Hand::Goods {
                    kind: *kind,
                    count: *count,
                    store: false,
                }),
                Some(Hold::Item(it)) => Some(Hand::Item {
                    it: it.clone(),
                    from: Src::Hold,
                }),
                Some(Hold::Hole) | None => None,
            },
            Zone::Storage(c) => match self.store_goods(c) {
                Some(g) => Some(Hand::Goods {
                    kind: g.kind,
                    count: g.count,
                    store: true,
                }),
                None => self.store_item(c).map(|it| Hand::Item {
                    it: it.clone(),
                    from: Src::Storage,
                }),
            },
            Zone::Gate | Zone::Use => None,
        };
        self.storage_take |= from_storage && self.hand.is_some();
        // Взятое из трюма, уйдя с корабля или на место, оставит дыру.
        self.left.extend(self.hand.as_ref().and_then(Hand::own_key));
    }

    /// Положить предмет на место: вид подходит — поставить (`Place`, занятое место — замена: сервер кладёт
    /// бывший предмет в трюм, а рука держит его — «старый предмет остаётся в руке», возврат — в трюм); корпус со
    /// склада на место корпуса — замена корпуса.
    fn put(&mut self, slot: &str, it: ItemInfo, from: Src) -> Vec<ShipCmd> {
        if it.kind == shop::HULL {
            return vec![ShipCmd::SwapHull { id: it.id }];
        }
        if self.drone
            && it.weapon.as_ref().is_some_and(|w| w.missile)
            && !self
                .slots
                .iter()
                .any(|(name, it)| name == "S_Radar_0" && it.is_some())
        {
            self.refusal = Some("FormShip.TrancMissileWarning");
        }
        self.keep = self
            .slots
            .iter()
            .find(|(n, _)| n == slot)
            .and_then(|(_, old)| old.clone())
            .filter(|old| old.id != it.id)
            .map(|old| Hand::Item {
                it: old,
                from: Src::Hold,
            });
        let mut out = Vec::new();
        if matches!(from, Src::Slot(_)) && it.installed {
            // С места на место (орудие на другое место орудий): снять в трюм, потом поставить. Снятое событием «предмет на
            // предмет» у мира уже не надето.
            out.push(ShipCmd::Install {
                id: it.id,
                on: false,
            });
        }
        out.push(ShipCmd::Place {
            id: it.id,
            slot: place_no(slot),
        });
        out
    }

    /// Правая кнопка: с рукой — возврат; на месте схемы — снять в трюм (Alt — на склад, Ctrl — продать); на
    /// ячейке трюма — поставить в первое свободное подходящее место (Alt — на склад, Ctrl — продать); на ячейке склада —
    /// в первое свободное место (Alt — в трюм, Ctrl — продать); Shift на месте схемы или в трюме — в шлюз. Снятое встаёт
    /// в ячейку полосы «первая показанная + номер места», при обмене — в ячейку, откуда взято новое (трюма или склада).
    pub fn right(
        &mut self,
        f: &mut Form,
        m: Mods,
        lang: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<ShipCmd> {
        // В гипере и перед аркадным боем правая кнопка не действует, и правило партии её не включает.
        if self.scan || self.redraw_only() {
            return vec![];
        }
        self.next_goods_action();
        if self.hand.is_some() {
            return self.cancel(f, lang);
        }
        if !self.rh
            && let Some(b) = f.hover.filter(|&b| !f.nodes[b].btn.disable && f.shown(b))
        {
            let dir = match f.nodes[b].name.as_str() {
                "S_Left" => -1,
                "S_Right" => 1,
                _ => 0,
            };
            if dir != 0 {
                self.hold_off = self
                    .hold_off
                    .saturating_add_signed(dir * HOLD_CELLS as isize)
                    .min(self.strip_last());
                if let Some(sound) = f.nodes[b].param("SoundClick") {
                    f.events.push(Event::Sound(sound.trim().to_string()));
                }
                self.draw(f, lang);
                return vec![];
            }
        }
        if self.zone(f).is_some_and(|z| self.leaving(&z)) {
            return vec![];
        }
        let out = self.right_zone(self.zone(f), m);
        if self.hand.is_some() {
            f.events.push(Event::Sound("Sound.SlotGet".into()));
        }
        // `Ctrl` + правая — продажа: звук `Sound.Sell`, если цена ≠ 0; стопка — в окне количества, незаконный товар
        // и транклюкатор — после вопроса.
        let sold = out.iter().any(|c| match c {
            ShipCmd::SellHandGoods { count: 1, kind, .. } => !self.illegal_goods(*kind),
            ShipCmd::SellItem { id } => {
                self.stack_item(*id).is_none()
                    && self.drone_item(*id).is_none()
                    && self
                        .view
                        .gear
                        .iter()
                        .chain(&self.view.artifacts)
                        .chain(&self.view.storage)
                        .find(|g| g.id == *id)
                        .and_then(|g| g.sell.filter(|_| g.no_drop == 0))
                        .is_some_and(|p| p > 0)
            }
            _ => false,
        });
        if sold {
            f.events.push(Event::Sound("Sound.Sell".into()));
        }
        // При отказе — после его окна ([`Self::shelf_out`]).
        if self.refusal.is_none() && self.refusal_ban.is_none() {
            self.shelf_out();
        }
        self.draw(f, lang);
        out
    }

    /// Сокращение правой кнопки над зоной `zone` при пустой руке: команды и ячейки трюма.
    fn right_zone(&mut self, zone: Option<Zone>, m: Mods) -> Vec<ShipCmd> {
        let from_ship = matches!(zone, Some(Zone::Slot(_) | Zone::Hold(_)));
        // Предмет корабля с закрытым слотом «продажа» и `Ctrl`: с места — в трюм, как без клавиш; из трюма —
        // обратно, не надевается.
        let closed = (zone.as_ref())
            .and_then(|z| self.zone_item(z))
            .is_some_and(|it| it.sell.is_none());
        let slot = matches!(zone, Some(Zone::Slot(_)));
        // На обитаемой планете и у станции `Shift` не проверяется, в космосе и на необитаемой планете — `Alt` и `Ctrl`.
        let service = self.view.service;
        let m = Mods {
            shift: m.shift && !service,
            alt: m.alt && service,
            ctrl: m.ctrl && service && !(slot && closed && !m.alt),
        };
        // `Alt` кладёт на склад вставкой в видимую ячейку: у орудия и артефакта с места — по номеру места, прочее — в
        // первую.
        let numbered = |it: &ItemInfo| matches!(it.kind, 8..=41 | 50..=68);
        let shelf = |place: u8| i32::try_from(self.store_off + usize::from(place)).ok();
        let cell = match &zone {
            Some(Zone::Slot(n)) => {
                shelf((self.slot_item(n).filter(|it| numbered(it))).map_or(0, |_| place_no(n)))
            }
            _ => shelf(0),
        };
        let item_cmds = |it: &ItemInfo, plain: ShipCmd| {
            if m.shift {
                ShipCmd::Drop { id: it.id }
            } else if m.alt {
                ShipCmd::ToStorage { id: it.id, cell }
            } else if m.ctrl {
                ShipCmd::SellItem { id: it.id }
            } else {
                plain
            }
        };
        // Взятое из трюма и со склада и вернувшееся на место команды может не дать, а перестройка всё равно идёт.
        let moved = match &zone {
            Some(Zone::Hold(c)) => self.cells().get(*c).is_some_and(|h| h.key().is_some()),
            // С запретом выброса на экране транклюкатора не взять.
            Some(Zone::Storage(c)) => {
                !self.kept_off(*c)
                    && (self.store_goods(*c).is_some() || self.store_item(*c).is_some())
            }
            _ => false,
        };
        let unsold = closed && m.ctrl && !m.alt;
        let plain = !m.shift && !m.alt && (!m.ctrl || unsold);
        let mut send = None;
        let mut hole = None;
        let taken = zone.clone();
        // Опустевшая ячейка склада закрывается сдвигом; номер — ячейка экрана, без листания.
        let shift = match zone {
            Some(Zone::Storage(c)) => i32::try_from(c.saturating_sub(self.store_off)).ok(),
            _ => None,
        }
        .map(|cell| ShipCmd::StoreShift { cell });
        let out = match zone {
            // Со склада на экран транклюкатора предмет с запретом выброса не взять.
            Some(Zone::Storage(c)) if self.kept_off(c) => vec![],
            // На местах схемы `Shift` — ничего.
            Some(Zone::Slot(_)) if m.shift => vec![],
            Some(Zone::Slot(slot)) => self
                .slots
                .iter()
                .find(|(n, _)| *n == slot)
                .and_then(|(_, it)| it.clone())
                .filter(|it| it.kind != shop::HULL)
                .map(|it| {
                    let off = ShipCmd::Install {
                        id: it.id,
                        on: false,
                    };
                    if plain {
                        let cell = self.hold_off + usize::from(place_no(&slot));
                        send = Some((HoldKey::Item(it.id), At::Strip(cell)));
                        // Укладка в трюм — хозяин дрона внутри транклюкатора игрок.
                        return hand_put(&it, true, vec![off]);
                    }
                    vec![item_cmds(&it, off)]
                })
                .unwrap_or_default(),
            Some(Zone::Hold(c)) => match self.cells().get(c).cloned() {
                // Вид с одним местом меняется с надетым, орудие и артефакт — в первое свободное место, иначе обратно.
                Some(Hold::Item(it)) if plain => match self.right_place(&it).filter(|_| !unsold) {
                    Some(slot) => {
                        hole = Some(HoldKey::Item(it.id));
                        let at = if self.rh { At::Grid(c) } else { At::Strip(c) };
                        send = (GEAR_SLOTS.iter())
                            .find(|(k, _)| *k == it.kind)
                            .and_then(|(_, n)| self.slot_item(n))
                            .map(|old| (HoldKey::Item(old.id), at));
                        vec![ShipCmd::Place { id: it.id, slot }]
                    }
                    None => {
                        let back = ShipCmd::HandBack {
                            id: it.id,
                            slot: None,
                        };
                        hand_put(&it, true, vec![back])
                    }
                },
                Some(Hold::Item(it)) => {
                    vec![item_cmds(&it, ShipCmd::Drop { id: it.id })]
                }
                Some(Hold::Goods { kind, count }) if m.ctrl => {
                    vec![ShipCmd::SellHandGoods {
                        kind,
                        count,
                        store: false,
                    }]
                }
                Some(Hold::Goods { kind, count }) if m.shift => {
                    vec![ShipCmd::DropGoods { kind, count }]
                }
                Some(Hold::Goods { kind, count }) if m.alt => {
                    vec![ShipCmd::GoodsToStorage {
                        kind,
                        count,
                        ask: false,
                        cell,
                    }]
                }
                _ => vec![],
            },
            // Товар склада: с Alt — в трюм целиком, без окна количества; с Ctrl — продать; прочее — ничего.
            Some(Zone::Storage(c)) if self.store_goods(c).is_some() => match self.store_goods(c) {
                Some(g) if m.alt => {
                    send = Some((HoldKey::Goods(g.kind), At::Strip(self.hold_off)));
                    // В первой видимой ячейке полосы лежит предмет — событие «товар на предмет».
                    let onto = match self.hold.get(self.hold_off) {
                        Some(Hold::Item(t)) => Some(t.id),
                        _ => None,
                    };
                    let cmd = ShipCmd::GoodsFromStorage {
                        kind: g.kind,
                        count: g.count,
                        ask: false,
                        onto,
                    };
                    self.goods_onto(onto, true);
                    std::iter::once(cmd).chain(shift).collect()
                }
                Some(g) if m.ctrl => vec![ShipCmd::SellHandGoods {
                    kind: g.kind,
                    count: g.count,
                    store: true,
                }],
                _ => vec![],
            },
            Some(Zone::Storage(c)) => match self.store_item(c).cloned() {
                // Корпус в трюм нельзя, но окна у сокращения нет: он остаётся в руке.
                Some(it) if m.alt && it.kind == shop::HULL => {
                    self.take(Zone::Storage(c));
                    vec![]
                }
                Some(it) if m.alt => {
                    // В первую показанную ячейку полосы; стопка — вся и без окна.
                    send = Some((HoldKey::Item(it.id), At::Strip(self.hold_off)));
                    let cmd = ShipCmd::FromStorage {
                        id: it.id,
                        ask: false,
                    };
                    let mut out = hand_put(&it, true, vec![cmd]);
                    out.extend(shift);
                    out
                }
                // Непродаваемое — вернуть, как из трюма.
                Some(it) if m.ctrl && it.sell.is_none() => vec![],
                Some(it) if m.ctrl => vec![ShipCmd::SellItem { id: it.id }],
                Some(it) if !m.shift => match self.right_place(&it) {
                    Some(slot) => {
                        // Надетый уходит на склад, а с запретом выброса — окно, и он в руке.
                        let kept = (GEAR_SLOTS.iter())
                            .find(|(k, _)| *k == it.kind)
                            .and_then(|(_, n)| self.slot_item(n))
                            .filter(|old| old.no_drop != 0)
                            .cloned();
                        let id = it.id;
                        let cmd = match kept {
                            Some(old) => {
                                self.refusal_ban = Some(old.no_drop);
                                self.hand = Some(Hand::Item {
                                    it: old,
                                    from: Src::Hold,
                                });
                                ShipCmd::Place { id, slot }
                            }
                            None => ShipCmd::PlaceStored { id, slot },
                        };
                        std::iter::once(cmd).chain(shift).collect()
                    }
                    None => vec![],
                },
                _ => vec![],
            },
            _ => vec![],
        };
        let had = !out.is_empty();
        self.shelf_due = had && from_ship && m.alt;
        let out = self.check_removal(out);
        // Отказ (запрет выброса, нужное станции) — окно, а предмет, взятый сокращением, остаётся в руке.
        // Продажа с вопросом или окном количества — то же до ответа: «Отмена» оставляет взятое в руке.
        let waits = out.iter().any(|c| self.sale_waits(c));
        self.short = false;
        if had
            && (out.is_empty() || waits)
            && let Some(z) = taken
        {
            self.take(z);
            self.short = self.hand.is_some();
            // Перестройка — одна, в конце; отдельного «взял со склада» нет.
            self.storage_take = false;
            self.after = (waits && self.short).then_some(After::Squeeze);
        }
        self.moved = moved && self.refusal.is_none() && self.refusal_ban.is_none();
        if !out.is_empty() && !waits {
            self.acted();
            if from_ship && !plain {
                self.squeeze();
            }
            self.left.extend(hole);
            if let Some((key, at)) = send {
                self.send_to(key, at);
            }
        }
        out
    }

    /// Продажа ждёт ответа: вопрос о транклюкаторе или незаконном товаре, окно количества.
    fn sale_waits(&self, c: &ShipCmd) -> bool {
        match *c {
            ShipCmd::SellItem { id } => {
                self.stack_item(id).is_some() || self.drone_item(id).is_some()
            }
            ShipCmd::SellHandGoods { kind, count, .. } => count > 1 || self.illegal_goods(kind),
            _ => false,
        }
    }

    /// Место предмета по правой кнопке: у вида с одним местом — оно само, и занятое (обмен), прочим — первое
    /// свободное.
    fn right_place(&self, it: &ItemInfo) -> Option<u8> {
        if (43..=49).contains(&it.kind) {
            return (self.slots.iter())
                .find(|(n, _)| has_place(&self.view.slots, n) && fits(it, n))
                .map(|(n, _)| place_no(n));
        }
        self.free_place(it)
    }

    /// Первое свободное подходящее место предмета — номер внутри рода; корпус сюда не ставится, артефакт — только
    /// если такого же не надето ([`Self::art_ok`]).
    fn free_place(&self, it: &ItemInfo) -> Option<u8> {
        self.slots
            .iter()
            .find(|(n, o)| {
                o.is_none()
                    && n != "S_Hull_0"
                    && has_place(&self.view.slots, n)
                    && fits(it, n)
                    && (!n.starts_with("Art") || self.art_ok(it, n))
            })
            .map(|(n, _)| place_no(n))
    }

    /// Рука пуста без перерисовки (новый вход на экран).
    pub fn drop_hand(&mut self) {
        self.replacement = None;
        self.hand = None;
        self.keep = None;
        self.after = None;
        self.asked = None;
        self.wait = None;
        self.short = false;
    }

    /// Возврат руки; итог — команда серверу о предмете корабля.
    pub fn cancel(&mut self, f: &mut Form, lang: &dyn Fn(&str) -> Option<String>) -> Vec<ShipCmd> {
        let out = self.give_back();
        self.draw(f, lang);
        out
    }

    /// «Зарядить все»: сумма `Σ Round(недостача · Ц₁)` по неполным ракетным орудиям на местах (`hold` — в
    /// трюме), кроме предмета в руке, и номер предмета в руке.
    pub fn load_all_sum(&self, hold: bool) -> (u64, Option<u32>) {
        let except = match &self.hand {
            Some(Hand::Item { it, .. }) => Some(it.id),
            _ => None,
        };
        let sum = self
            .view
            .gear
            .iter()
            .filter(|g| g.installed != hold && Some(g.id) != except)
            .filter_map(|g| g.refill.filter(|r| !r.fuel))
            .map(|r| u64::from(r.full))
            .sum();
        (sum, except)
    }

    /// Предмет `id` лежит на складе места (не на корабле).
    pub fn stored(&self, id: u32) -> bool {
        self.view.storage.iter().any(|it| it.id == id)
    }

    /// Стопка протоплазмы или счётного предмета больше одной единицы по номеру — трюм, артефакты или склад места.
    pub fn stack_item(&self, id: u32) -> Option<&ItemInfo> {
        self.view
            .gear
            .iter()
            .chain(&self.view.artifacts)
            .chain(&self.view.storage)
            .find(|g| g.id == id && g.stack.is_some_and(|n| n > 1))
    }

    /// Транклюкатор корабля экрана или склада по номеру: продажа из руки — после вопроса.
    pub(super) fn drone_item(&self, id: u32) -> Option<&ItemInfo> {
        item_in(&self.view, id).filter(|i| i.kind == TRANCLUCATOR)
    }

    /// Пополняемый предмет корабля экрана или склада по номеру.
    pub fn refill_item(&self, id: u32) -> Option<&ItemInfo> {
        item_in(&self.view, id).filter(|i| i.refill.is_some())
    }
}

/// Склад задвинут: `y` панели `SC_Storage_Panel`.
const STORE_HIDDEN: i32 = -366;
/// Шаг выезда склада: 21 точка каждые 20 мс.
const STORE_STEP: i32 = 21;
const STORE_STEP_MS: u64 = 20;

/// Сколько предметов снаряжения корабля просят починки и заряда: «Полный ремонт» и «зарядить все» это число уменьшают.
fn service_needs(v: &ShipView) -> usize {
    (v.gear.iter())
        .map(|i| {
            usize::from(i.repair.is_some()) + usize::from(i.refill.is_some_and(|r| r.lack > 0))
        })
        .sum()
}

/// Предмет «требует ремонта»: виды 8, 10…22, 26…34, 39…41, 43…68, 73 при состоянии
/// ниже порога партии (в игре 90 %); артефакты — нет. Шире суммы ремонта: технологию и орудия «за узлы» не проверяет.
fn needs_repair(it: &ItemInfo) -> bool {
    matches!(it.kind, 8 | 10..=22 | 26..=34 | 39..=41 | 43..=68 | 73)
        && it.condition < super::shop::repair_limit()
}

/// Правая панель экрана корабля: `x` в правом блоке при открытии, на месте, шаг и такт.
const RIGHT_FROM: i32 = 100;
const RIGHT_TO: i32 = 410;
const RIGHT_STEP: i32 = 20;
const RIGHT_STEP_MS: u64 = 20;
/// Панель «использовать»: спрятана в `x = 139`, ход 6 точек; створки — до 20 по 2 точки; шаг — 20 мс.
const USE_HIDDEN: i32 = 139;
const USE_STEP: i32 = 6;
const USE_DOORS: i32 = 20;
const USE_DOORS_STEP: i32 = 2;
const USE_STEP_MS: u64 = 20;

/// Шаг к цели не дальше `step`.
fn toward(x: i32, want: i32, step: i32) -> i32 {
    if x < want {
        (x + step).min(want)
    } else {
        (x - step).max(want)
    }
}

/// `steps` шагов правой панели от `x`: +20 за шаг, на 410 и дальше — 410.
fn right_step(x: i32, steps: i32) -> i32 {
    (x + RIGHT_STEP * steps).min(RIGHT_TO)
}

/// `steps` шагов склада от `y` к `want`, без проскока.
fn store_step(y: i32, want: i32, steps: i32) -> i32 {
    let d = STORE_STEP * steps;
    if want > y {
        (y + d).min(want)
    } else {
        (y - d).max(want)
    }
}
