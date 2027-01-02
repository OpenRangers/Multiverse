//! Экраны планеты поверх слоя форм: торговля и магазин снаряжения с
//! данными сервера, окно количества, нижняя панель и кнопки планеты; правительство (`gov.rs`), ангар (`hangar.rs`),
//! инфоцентр с новостями и поиском (`info.rs`, `info_search.rs`), сама планета и окно «о планете» (`planet_info.rs`) —
//! с данными сервера; разговор станции (`station.rs`).

use super::gov;
use super::hangar::{self, HangarView};
use super::msgbox::{Answer, Icon, MsgBox};
use super::ship::{self, ShipCmd, ShipGrid, ShipView};
use super::shop;
use super::shop_form::{Click, ShopGrid, ShopView};
use super::trade::{Count, Good, ROW_GOODS, help_text};
use super::trade_form::{self, TradeView};
use crate::forms::input::CodeEvent;
use crate::forms::{Event, Form, Rect, build, res::Res};
use crate::gfx::{Draw, Gfx};
use mv_proto::{MeView, PlanetInfo, RejectCode};

mod own_form;

/// Данные кадра карты галактики от игры: звёзды, своя звезда, звёзды в дальности прыжка, режим «прыжок» (открыта с
/// вида системы), деньги, место и день для нижней панели.
#[derive(Clone, Copy)]
pub struct GalaxyInfo<'a> {
    pub stars: &'a [mv_proto::StarInfo],
    pub me: Option<mv_proto::StarId>,
    pub targets: &'a [mv_proto::StarId],
    pub jump: bool,
    /// Запрет прыжка скриптом: кнопка выключена в любом режиме карты.
    pub no_jump: bool,
    /// Скорость корабля положительна.
    pub moving: bool,
    pub jump_order: Option<mv_proto::StarId>,
    /// Дальности прыжка (протокол 18): с топливом и двигателя.
    pub jump_fuel: f32,
    pub jump_engine: f32,
    /// Круг радара (протокол 58): радиус в единицах галактики, 0 — нет.
    pub radar_map: f32,
    /// Созвездия (протокол 18).
    pub consts: &'a [mv_proto::ConstellationInfo],
    pub money: u32,
    pub debt: u64,
    pub free: i32,
    pub day: u32,
    /// Шары планет для окна звезды по графике (`Planet.<n>`): текстура и размер — какие уже собраны.
    pub planet_pics: &'a std::collections::HashMap<String, (crate::gfx::TexId, (u32, u32))>,
}

/// Состояние карты галактики до съёмки превью сохранения ([`PlanetUi::galaxy_preview`]).
struct GalBefore {
    open: bool,
    sel: Option<mv_proto::StarId>,
    start: Option<(u32, Option<mv_proto::StarId>, Option<mv_proto::StarId>)>,
    route: Vec<mv_proto::StarId>,
    info: Option<mv_proto::StarId>,
    sign: super::galaxy::JumpSign,
    mode: Option<u8>,
    hide: Option<u64>,
}

#[derive(Clone, Copy)]
enum BeforeShutters {
    Load,
    GameLoad,
    Jump,
}

impl BeforeShutters {
    fn opens(self, next: &str, video: bool) -> bool {
        match self {
            Self::Load => match next {
                "GameLoad" | "LoadQuest" => false,
                "MainForm" => !video,
                _ => true,
            },
            Self::GameLoad => next != "Load",
            Self::Jump => matches!(next, "StarMap" | "RuinsTalk"),
        }
    }
}

/// Что показано на карте галактики: звёзды, своя, выбранная, в дальности прыжка, режим «прыжок».
type GalShown = (
    Vec<mv_proto::StarId>,
    Option<mv_proto::StarId>,
    Option<mv_proto::StarId>,
    Vec<mv_proto::StarId>,
    bool,
    Vec<mv_proto::StarId>,
);

/// Экран поверх партии из меню игры.
enum SubWin {
    Settings(Box<super::settings::Settings>),
    Ach(super::achievements::Achievements),
}

/// Что экран просит у клиента.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiCmd {
    /// «Прыжок» карты галактики в режиме 0 «телепорт» и в режиме 3 «дыра».
    MapTeleport(mv_proto::StarId),
    MapHole,
    /// Камера на напарника с панели под радаром.
    Partner(u32),
    Ready,
    Map,
    /// Рейтинг рейнджеров — открыть.
    Rating,
    /// Меню игры — открыть.
    GameMenu,
    /// Экран корабля в космосе (`PM_Ship` на панели вида системы) — открыть; крестик экрана — закрыть.
    ShipSpace,
    /// Кнопка режима разговора `PS_Talk` на панели вида системы.
    TalkMode,
    /// Кнопка режима сканера `PS_Scaner` на панели вида системы.
    ScanMode,
    /// Повтор плёнки: открыть (`PS_Film`, `H`), пуск, пауза, выход, «к кораблю», запись дня.
    Film,
    FilmPlay,
    FilmPause,
    FilmExit,
    FilmCenter,
    FilmTurn {
        idx: usize,
    },
    /// Панель оружия: кнопка орудия `PS_W<k>`, «все» `PS_WA`, показ и скрытие `PS_Show` / `PS_Hide`.
    WeaponButton {
        k: u8,
    },
    WeaponsAll,
    WeaponsPanel,
    /// Выход с экрана товаров «космос» в разговор.
    ShipTradeClose,
    /// Заметка игрока — сообщение вида 7 с текстом: «в журнал» разговора, «запомнить» инфоцентра (протокол 92).
    UserNote {
        text: String,
        /// Ключ `GOODS <n>` «запомнить» поиска; 0 — без ключа.
        goods: u32,
    },
    /// Форсаж вкл/выкл — кнопка `ForsageBut` схемы корабля и `F` на экране корабля; как `F`
    /// карты системы.
    Afterburner,
    Bridge,
    BridgeClose,
    /// Поиск инфоцентра — запрос серверу.
    Search(mv_proto::SearchQuery),
    /// «Записать цены» места `obj` (планета; станция — с битом корабля) — кнопка торговли `UserMsgAdd`.
    RememberPrices {
        obj: u32,
    },
    ClearGoodsMessages,
    CloseShip,
    /// Экран сканера закрыт крестиком или `I`.
    CloseScan,
    /// Карта галактики: прыжок к звезде; закрыть карту.
    Jump {
        star: mv_proto::StarId,
        close: bool,
    },
    CloseMap,
    /// Разговор с правительством: открыть экран (сдача), «Есть ли задание?», согласие с
    /// уровнем торга −1…+1, «Мне надо подумать».
    GovOpen,
    /// Начать текстовый квест задания вида 2 (`QuestInfo_Run`, протокол 27).
    QuestRun,
    /// Итог экрана выбора лица при смене подданства: выбор или отказ.
    ChangeNation(Option<mv_proto::NationPick>),
    QuestAsk,
    QuestAccept {
        haggle: i8,
    },
    QuestDecline,
    /// Планетарный бой правительства: «Я берусь» с видом поддержки, отказ от
    /// этого боя, отказ от всех, ответ после сдачи.
    RobotTake {
        support: u8,
    },
    RobotClose,
    RobotRejectAll,
    /// Отказ от планетного квеста навсегда.
    QuestClose,
    /// Тюрьма: ответ «в тюрьму» (`freed` = false) или «продолжить» после победы.
    Prison {
        freed: bool,
    },
    RobotSurrender {
        prison: bool,
    },
    /// Удалить сообщение игрока номер `index` списка.
    DeleteMessage {
        index: usize,
        key: String,
        /// Отпечаток сообщения (протокол 104, `mv_proto::message_ident`).
        ident: u32,
    },
    /// Сообщение номер `index` прочитано наведением (протокол 42).
    ReadMessage {
        index: usize,
        key: String,
        ident: u32,
    },
    /// Щелчок по значку сообщения номер `index` на карте системы — камера на его цель.
    MessageGo {
        index: usize,
    },
    /// «Поднять навык».
    RaiseSkill {
        skill: u8,
    },
    Buy {
        kind: u8,
        count: u32,
    },
    Sell {
        kind: u8,
        count: u32,
    },
    /// Купить предмет магазина снаряжения.
    /// `swap` — у корпуса: о чём спрашивали, замена с зачётом своего или покупка на склад; `price` — цена из вопроса.
    BuyItem {
        id: u32,
        swap: Option<bool>,
        price: Option<u32>,
    },
    /// Сетка магазина снаряжения построена с начала (открыт экран, сутки, новые предметы): сервер раскладывает магазин
    /// места порядком ячеек.
    ShopOpen,
    /// Экран общего правила открыт или закрыт — событие скриптов 24 / 25.
    Form {
        form: u8,
        open: bool,
    },
    /// Экран корабля открыт или закрыт (`Cmd::ShipForm`): `ship` — станция,
    /// `None` — свой корабль.
    ShipForm {
        ship: Option<u32>,
        mode: u8,
    },
    /// Порядок полосы трюма своего корабля (`Cmd::HoldOrder`).
    HoldOrder(Vec<(u8, u8, u32)>),
    /// Экран сканера корабля закрыт (`Cmd::ScanClose`).
    ScanClose {
        ship: u32,
    },
    /// Своя цель на карте: объект под курсором, щелчок.
    CustomTarget {
        obj: u32,
        click: bool,
    },
    /// Карточка под курсором — новый объект.
    Card {
        kind: u8,
        id: u32,
        ship: u32,
        place: u32,
    },
    /// Экран корабля: предмет из руки на предмет (`Cmd::ItemOnItem`, события 19, 20).
    ItemOnItem {
        hand: u32,
        target: u32,
    },
    /// Правая кнопка по складу.
    PlaceStored {
        id: u32,
        slot: u8,
    },
    StoreShift {
        cell: i32,
    },
    /// Транклюкатор лёг из руки в ячейку трюма (`hold`) или склада — хозяин дрона внутри.
    HandPut {
        id: u32,
        hold: bool,
    },

    /// То же после «Отмены» вопроса о переливе или вживлении.
    HoldPut {
        hand: u32,
        target: u32,
    },
    /// Предмет корабля прошёл через руку и вернулся.
    HandBack {
        id: u32,
        slot: Option<u8>,
    },
    /// «Всё со склада в трюм», «всё из трюма на склад».
    AllFromStorage {
        hand: mv_core::ml::ShipHand,
    },
    AllToStorage {
        hand: mv_core::ml::ShipHand,
    },
    /// Продать товар из руки.
    SellHandGoods {
        kind: u8,
        count: u32,
        store: bool,
    },
    /// Экран корабля: товар из руки на предмет (`Cmd::GoodsOnItem`, событие 21); `store` — товар со склада.
    GoodsOnItem {
        kind: u8,
        count: u32,
        target: u32,
        store: bool,
    },
    /// Экран корабля `ship` (`None` — свой): в руке предмет `hand` или товар — подсветка целей (`Cmd::Usability`,
    /// события 58…60).
    Usability {
        ship: Option<u32>,
        hand: u32,
        goods: u8,
        count: u32,
    },
    /// Экран корабля: надеть или снять, поставить в место, выбросить, склад места, замена корпуса,
    /// продать, починить предмет, полный ремонт.
    Install {
        id: u32,
        on: bool,
    },
    Place {
        id: u32,
        slot: u8,
    },
    Drop {
        id: u32,
    },
    /// Часть стопки: выбросить, продать или взять со склада `count` единиц стопки `id`.
    StackPart {
        id: u32,
        count: u32,
        op: mv_proto::StackOp,
    },
    /// Товар в шлюз.
    DropGoods {
        kind: u8,
        count: u32,
    },
    /// Товар из трюма на склад и со склада в трюм.
    GoodsToStorage {
        kind: u8,
        count: u32,
    },
    GoodsFromStorage {
        kind: u8,
        count: u32,
    },
    /// Продать товар прямо со склада места.
    SellStoredGoods {
        kind: u8,
        count: u32,
    },
    /// Выбросить товар прямо со склада места.
    DropStoredGoods {
        kind: u8,
        count: u32,
    },
    /// Взятка правительству — оплата.
    GovBribe,
    /// Купить карту — «да».
    GovBuyMap {
        place: u32,
        price: i64,
    },
    /// Поручиться за заключённого.
    GovBail {
        ship: u32,
        price: i64,
    },
    /// Клиент показал главное меню правительства сам — собрать его заново.
    GovMenu,
    /// Скан корабля ангара правой кнопкой: `Cmd::Scan`.
    ScanShip {
        id: u32,
    },
    /// Вживить микромодуль: `Cmd::Implant`.
    Implant {
        module: u32,
        item: u32,
    },
    /// Применить артефакт: `kind` — вид, для окна-ответа.
    UseItem {
        id: u32,
        kind: u8,
    },
    ToStorage {
        id: u32,
    },
    /// Склад по ячейкам: предмет, товар из трюма, запись товара склада — в ячейку.
    StoreAt {
        id: u32,
        cell: i32,
    },
    GoodsStoreAt {
        kind: u8,
        count: u32,
        cell: i32,
    },
    StoredGoodsAt {
        kind: u8,
        cell: i32,
    },
    SortStorage(mv_core::ml::StorageSort),
    FromStorage {
        id: u32,
    },
    SwapHull {
        id: u32,
    },
    /// Полный ремонт; `nodes` — ответ на вопрос об орудиях «за узлы» (`None` — вопроса не было).
    RepairAll {
        nodes: Option<bool>,
        /// Предмет в руке: не чинится, после починки сам встаёт на место.
        hand: Option<u32>,
    },
    /// Один предмет из общей продажи трюма или склада.
    SellAllItem {
        id: u32,
    },
    SellItem {
        id: u32,
    },
    SellHoldItem {
        ship: u32,
        id: u32,
    },
    HangarDrone {
        ship: u32,
        pack: bool,
    },
    RepairItem {
        id: u32,
        /// «Да» на вопрос об узлах (`FormShip.RepairMsgEnoughNode`).
        nodes: bool,
    },
    /// Новое имя своего транклюкатора.
    RenameDrone(String),
    /// Выбрать комплектацию `k`; `hand` — предмет в руке.
    ComplPick {
        k: u8,
        install: bool,
        hand: Option<u32>,
    },
    /// Запомнить надетое в комплектацию `k`.
    ComplSave {
        k: u8,
        hand: Option<u32>,
    },
    /// Ангар: починка корпуса, заправка, взлёт.
    RepairHull,
    Refuel,
    TakeOff,
    /// Слот 3 и «зарядить все» экрана корабля.
    Refill {
        id: u32,
        n: u32,
    },
    LoadAll {
        hold: bool,
        except: Option<u32>,
    },
    /// Окно маскировки «хамелеон»: `None` — выключить, `Some(с)` — серия.
    Chameleon {
        series: Option<u8>,
    },
    /// Необитаемая планета: зонды и находки (протокол 63).
    Wild(super::planet_no::WildCmd),
    /// Разговор на станции: ответ по номеру; войти в разговор заново (возврат к
    /// услугам станции из раздела).
    TalkAnswer {
        id: u32,
    },
    TalkOpen,
    /// Экран наград (протокол 39): поменять награды местами, число видимых.
    RewardsSwap {
        i: u32,
        j: u32,
    },
    RewardsVisible {
        n: u32,
    },
}

/// Открытое окно количества: покупка или продажа товара `kind`.
struct CountUi {
    form: Form,
    buy: bool,
    /// Выброс товара в шлюз: «Ok» — `DropGoods`, а не продажа; `throw_store` — товар со склада
    /// (`DropStoredGoods`).
    throw: bool,
    throw_store: bool,
    /// Перенос товара: `Some(true)` — на склад, `Some(false)` — со склада в трюм.
    store: Option<bool>,
    kind: usize,
    c: Count,
    drag: bool,
    /// Зарядка или заправка предмета: «Ok» — `Refill` этого номера.
    refill: Option<u32>,
    /// Перенос на склад — в эту ячейку.
    cell: Option<i32>,
    /// Продажа товара из руки: `Some(со склада ли)` — «Ok» шлёт `SellHandGoods`.
    hand_sale: Option<bool>,
    /// Товар со склада отпущен на предмет трюма с этим номером: «Ok» — событие 21 (`GoodsOnItem` со склада, протокол
    /// 152), а не перенос в трюм.
    onto: Option<u32>,
    /// Часть стопки протоплазмы или счётного предмета: что сделать и номер стопки — «Ok» шлёт
    /// `StackPart` (протокол 121).
    stack: Option<(mv_proto::StackOp, u32)>,
}

/// Отпускание на экране квеста: голос за ответ или крестик.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestUp {
    Vote(i32),
    Exit,
}

/// Предел выдачи, который клиент шлёт серверу: настройка `MaxSearchResult` («результатов поиска в ЦР», 1…100, по
/// умолчанию 100); сервер берёт его только в центре рейнджеров.
fn search_limit_rc() -> u32 {
    super::settings::live().max_search
}
/// Предел выдачи вне центра рейнджеров: строка «Результаты поиска ближайших `<Count>`…» — с ним.
const SEARCH_LIMIT: u32 = 30;
/// Номер окна ввода имени транклюкатора: не вопрос скрипта, ответ — команда.
const RENAME_ID: u64 = u64::MAX;
/// Номер окна чит-кода (выбор карты `HOLE`, строка `SUDO`): тоже не вопрос скрипта ([`PlanetUi::take_cheat`]).
const CHEAT_ID: u64 = u64::MAX - 1;

/// Закрытые перед взлётом шторки ждут панели взлёта не дольше 3 с (сервер мог взлёт не принять) — потом сняты.
const SHUT_HOLD_MS: u64 = 3000;

/// Въезд окна разговора в космосе — 20 шагов по 30 мс, затем текст (+10 мс) и ответы (+10 мс); до того мышь окна не
/// работает.
const TALK_IN_MS: u64 = super::talk::ANSWERS_MS;
/// Как часто проверяется прежний объект своей цели, мс.
const CUSTOM_AGAIN: u64 = 500;
/// Сколько окно разговора после экрана товаров ждёт реплику сервера, мс.
const TALK_BACK_WAIT_MS: u64 = 2000;

/// Картинка записи выдачи: корабль — портрет `Data.SE.<графика>.2ImageP`, станция — `ImageI` её графики,
/// предмет — значок магазина `<значок>i`, звезда — её статичная картинка; шар планеты собирает экран.
fn search_pic(main: &dyn Fn(&str) -> Option<String>, e: &mv_proto::SearchEntry) -> Option<String> {
    let after = |v: String| v.rsplit(',').next().unwrap_or(&v).trim().to_string();
    match e.kind {
        mv_proto::SEARCH_SHIP => main(&format!("Data.SE.{}.2ImageP", e.graph)).map(after),
        mv_proto::SEARCH_STATION => main(&format!("Data.SE.{}.ImageI", e.graph)).map(after),
        // Звезда — её статичная картинка, часть после запятой.
        mv_proto::SEARCH_STAR => main(&format!("Data.SE.{}.ImageI", e.graph))
            .or_else(|| main(&format!("Data.SE.{}.Image", e.graph)))
            .map(after),
        mv_proto::SEARCH_ITEM | mv_proto::SEARCH_HULL => {
            let mut fields = e.graph.split(',');
            let kind = fields.next()?.parse().ok()?;
            let tech = fields.next()?.parse().ok()?;
            let maker = fields.next()?.parse().ok()?;
            let hull = fields.next()?.parse().ok()?;
            // Обычная запись из четырёх чисел остаётся рабочей. Для значка
            // со строковым KindGraph мир передаёт также ключ без окончания.
            let icon = fields
                .next()
                .filter(|k| k.starts_with("Bm."))
                .map(str::to_owned);
            let it = mv_proto::ItemInfo {
                kind,
                tech,
                maker,
                hull_type: (kind == 42).then_some(hull),
                icon,
                ..Default::default()
            };
            super::shop::icon_key(&it).map(|k| format!("{k}i"))
        }
        _ => None,
    }
}

pub(crate) fn green_ready(res: &mut Res, f: &mut Form, button: &str, on: bool) {
    let Some(id) = f.find(button) else { return };
    let key = format!("Mv.Ready.{button}");
    let green = format!("GI,{key}");
    let n = &f.nodes[id];
    let now = n.param("ImageDisable").map(str::to_string);
    if !on {
        if now.as_deref() == Some(green.as_str()) {
            let n = &mut f.nodes[id];
            for key in ["ImageNormal", "ImageNormalA"] {
                if let Some(v) = n.p.remove(&format!("MvReady{key}")) {
                    n.p.insert(key.into(), v);
                }
            }
            match n.p.remove("MvImageDisable0") {
                Some(v) if !v.is_empty() => n.p.insert("ImageDisable".into(), v),
                _ => n.p.remove("ImageDisable"),
            };
        }
        return;
    }
    if now.as_deref() == Some(green.as_str()) {
        return;
    }
    if !res.has_made(&key) {
        let (Some(a), Some(nn)) = (n.param("ImageNormalA"), n.param("ImageNormal")) else {
            return;
        };
        let (ka, kn) = (
            crate::forms::layout::key_of(a).to_string(),
            crate::forms::layout::key_of(nn).to_string(),
        );
        let (Some(mut a), Some(nn)) = (res.rgba(&ka), res.rgba(&kn)) else {
            return;
        };
        if (a.w, a.h) != (nn.w, nn.h) {
            return;
        }
        for (p, q) in
            a.px.as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(nn.px.as_chunks::<4>().0)
        {
            let d: i32 = (0..3)
                .map(|i| (i32::from(p[i]) - i32::from(q[i])).abs())
                .sum();
            if p[3] > 0 && d > 24 {
                let (r, g, b) = hue_turn(p[0], p[1], p[2], -65.0 / 360.0);
                p[0] = r;
                p[1] = g;
                p[2] = b;
            }
        }
        res.insert_rgba(&key, a);
    }
    let n = &mut f.nodes[id];
    n.p.insert("MvImageDisable0".into(), now.unwrap_or_default());
    // Кнопка остаётся доступна для отмены готовности, потому подсветка нужна и в обычном состоянии.
    for key in ["ImageNormal", "ImageNormalA"] {
        if let Some(v) = n.p.insert(key.into(), green.clone()) {
            n.p.insert(format!("MvReady{key}"), v);
        }
    }
    n.p.insert("ImageDisable".into(), green);
}

/// Поворот тона цвета на `dh` (доля круга) в HSV, как `colorsys` Питона.
fn hue_turn(r: u8, g: u8, b: u8, dh: f32) -> (u8, u8, u8) {
    let (r, g, b) = (
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    );
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let v = mx;
    if mx <= mn {
        let c = (v * 255.0 + 0.5) as u8;
        return (c, c, c);
    }
    let s = (mx - mn) / mx;
    let (rc, gc, bc) = (
        (mx - r) / (mx - mn),
        (mx - g) / (mx - mn),
        (mx - b) / (mx - mn),
    );
    let h = if r == mx {
        bc - gc
    } else if g == mx {
        2.0 + rc - bc
    } else {
        4.0 + gc - rc
    };
    let h = ((h / 6.0).rem_euclid(1.0) + dh).rem_euclid(1.0);
    let i = (h * 6.0).floor();
    let fr = h * 6.0 - i;
    let (p, q, t) = (
        v * (1.0 - s),
        v * (1.0 - s * fr),
        v * (1.0 - s * (1.0 - fr)),
    );
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let c = |x: f32| (x * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    (c(r), c(g), c(b))
}

/// Как купится корпус `id`: `true` — замена с зачётом своего, `false` — за полную цену на склад; не
/// корпус — `None`.
fn hull_swap(v: &ShopView, id: u32) -> Option<bool> {
    let it = (v.items.iter()).find(|i| i.id == id && i.kind == shop::HULL)?;
    Some(v.money < u64::from(shop::full_price(it)))
}

pub(crate) fn msg_ident(m: &mv_proto::MessageInfo) -> u32 {
    mv_proto::message_ident(m.kind, m.day, &m.text)
}

/// Щелчок в окне разговора в космосе: ответ, «закрыть», камера на собеседника или на себя.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HailClick {
    /// Окно обмена с другим игроком.
    Exchange(super::exchange::Act),
    Answer(u32),
    Close,
    CenterShip,
    CenterPlayer,
    /// Ссылка-значок за именем в тексте.
    Link(super::talk::LinkTarget),
    /// «В журнал» `UserMsgAdd`: текст — [`PlanetUi::hail_note`].
    Note,
}

enum QuickAction {
    Notice,
    /// Окно чит-кода с этим номером: после него экран корабля перестраивается; без номера — ошибка
    /// строки `SUDO`.
    Cheat(Option<u8>),
    Load(std::path::PathBuf, String),
    RobotCrash,
}

/// Ответ на предложение блокирует двойной щелчок до новой реплики. При оплате текст успеха
/// собираем по условиям из вопроса, но показываем только после подтверждения сервера.
enum GovWait {
    Choice,
    Payment(Box<gov::Talk>),
}

/// Событие 21 не несёт номера цели. Связываем его с принятым приказом в порядке ответов сервера.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GoodsAction {
    visit: u32,
    ship: u32,
    serial: u64,
}

pub struct PlanetUi {
    res: Res,
    /// Меню игры `ML.GameMenu` поверх экрана.
    game_menu: Option<super::game_menu::GameMenu>,
    /// Бортовой журнал `F1` и страница, открытая в прошлый раз.
    journal: Option<super::journal::Journal>,
    journal_pending: super::journal::Pending,
    journal_page: super::journal::Page,
    /// Рейтинг рейнджеров.
    rating: Option<super::rating::Rating>,
    /// Окно сохранения `ML.SaveManager` в режиме «сохранить» и размер экрана меню.
    save_win: Option<(Form, super::save_load::SaveLoad)>,
    /// Вопрос «удалить сейв» поверх окна сохранения; с `load_ask` — вопрос о модах,
    /// которых не хватает этому сохранению.
    save_ask: Option<MsgBox>,
    load_ask: Option<(std::path::PathBuf, String)>,
    /// Быстрая загрузка: вопрос или «нет файла» и что загрузить на «да».
    quick: Option<(MsgBox, QuickAction)>,
    robot_answer: Option<bool>,
    /// Модальные окна скриптов (протокол 124, `screens::script_ask`): открытое, очередь вопросов, ответы серверу.
    script_win: Option<super::script_ask::ScriptWin>,
    /// Всплывающие уведомления о достижениях — поверх всех экранов.
    ach_toasts: super::ach_toast::AchToasts,
    /// Зажатые `Ctrl`, `Shift` у клавиши окна скрипта.
    script_mods: (bool, bool),
    script_queue: std::collections::VecDeque<(u64, mv_proto::ScriptAsk)>,
    script_answers: Vec<(u64, mv_proto::ScriptAnswer)>,
    /// Чит-код ждёт выбора игрока в окне [`CHEAT_ID`] (у `HOLE` — ключи карт по строкам списка) и готовый код серверу.
    cheat_ask: Option<(mv_core::cheat::Call, Vec<String>)>,
    cheat_out: Option<mv_core::cheat::Call>,
    /// Окно чит-кода закрыло экран корабля или сканера — игре ([`Self::take_cheat_shut`]).
    cheat_shut: bool,
    /// Экран, открытый `RunChildForm` / `OpenCustomForm`: последний открытый запросом
    /// (забирает игра) и ожидающие закрытия — вопрос сервера и имя экрана; ответ уходит, когда экран не верхний. Код
    /// ждущего экрана может открыть следующий: верхний — последний, прежние ждут под ним.
    child_open: Option<ChildForm>,
    ship_closed: Option<Form>,
    /// Штатные экраны, о которых код мода спросил неоткрытых: раскладка из данных и то, что
    /// код в них записал.
    closed_forms: std::collections::BTreeMap<String, Form>,
    child_wait: Vec<(u64, ChildForm)>,
    /// Своё окно мода с кодом на сервере (протокол 139, [`own_form`]) и клавиши `OnKey` штатных экранов к отправке.
    own: Option<own_form::OwnWin>,
    ui_keys: Vec<own_form::UiCodeOut>,
    /// Коды кнопки, чей обработчик открыл окно: ждут ответа ([`Self::hold_code`]); `true` — ответ их не снимет.
    held_code: Vec<(CodeEvent, bool)>,
    /// У формы `ML.StarMap` есть `OnKey` (считается один раз).
    starmap_key: Option<bool>,
    /// Настройки и достижения из меню игры — те же экраны, что из главного меню; сообщение настроек.
    sub_win: Option<(Form, SubWin)>,
    sub_msg: Option<MsgBox>,
    /// Вступление новой игры поверх партии; признак «закрыто» — один раз.
    intro: Option<(Form, super::introduction::Introduction)>,
    intro_closed: bool,
    /// Экран гибели `ML.GameEnd` и выбор игрока.
    game_end: Option<(Form, super::game_end::GameEnd)>,
    end_out: Option<super::game_end::Out>,
    /// Перелёт `ML.Jump`: панель загрузки, пока игрок в гиперпространстве.
    jump: Option<(Form, super::jump::Jump)>,
    /// Он же, пока поверх открыт текстовый квест ([`PlanetUi::jump_yield`]).
    jump_aside: Option<(Form, super::jump::Jump)>,
    /// Ролик заявки скрипта — на весь экран поверх всего, и смена его музыки.
    script_video: Option<super::script_video::ScriptVideo>,
    script_video_cue: Option<Option<String>>,
    /// Загрузка сейва `ML.GameLoad`: та же панель, пока свой сервер поднимает партию.
    game_load: Option<(Form, super::jump::Jump)>,
    /// Взлёт: панель `ML.Load` — картинки космоса.
    space_load: Option<(Form, super::jump::Jump)>,
    /// Шторки мода поверх экрана: открываются после загрузки или закрываются ангаром и станцией
    /// перед взлётом; закрытые ждут панели `ML.Load` (не дольше [`SHUT_HOLD_MS`]).
    shutters: Option<(Form, super::jump::Jump)>,
    shutter_arrival: Option<(BeforeShutters, u32, u32)>,
    /// Закрытые перед взлётом шторки: с какого часа стоят; взлёт можно слать (снимается один раз).
    shut_closed: Option<u64>,
    shut_takeoff: bool,
    /// Папка установки и язык (настройкам — список языков и `CFG.TXT`).
    game_dir: Option<(std::path::PathBuf, String)>,
    menu_size: (i32, i32),
    /// Просьба окна сохранения: имя и заменяемое своё сохранение.
    save_request: Option<(String, Option<String>)>,
    /// Просьба окна загрузки: файл и пилот.
    load_request: Option<(std::path::PathBuf, String)>,
    screen: String,
    form: Option<Form>,
    count: Option<CountUi>,
    /// Продажа стопки товара с экрана корабля: окно количества откроется после разбора щелчка.
    /// Товар из руки: вид, число, со склада ли.
    count_goods: Option<(u8, u32, bool)>,
    /// Ждёт окна количества выброс стопки товара: вид и число в трюме.
    count_throw: Option<(u8, u32, bool)>,
    /// Перенос стопки товара между трюмом и складом ждёт окна количества: на склад ли, вид, количество.
    count_store: Option<StoreCount>,
    /// Зарядка или заправка с `Ctrl` ждёт окна количества: номер предмета и начальное `k`.
    count_refill: Option<(u32, u32)>,
    /// Ждёт окно количества части стопки: что сделать и номер стопки.
    count_stack: Option<(mv_proto::StackOp, u32)>,
    /// Выбор лица при смене подданства — поверх разговора станции.
    face: Option<(Form, super::select_face::SelectFace)>,
    face_background: Option<crate::gfx::TexId>,
    /// Окно маскировки «хамелеон» и данные маскировки игрока (протокол 69).
    cham: Option<super::chameleon_win::ChameleonWin>,
    /// Окно обмена с другим игроком: пока оно есть, вся мышь окна разговора — его.
    exchange: Option<super::exchange::ExchangeWin>,
    chameleon: Option<mv_proto::ChameleonInfo>,
    view: TradeView,
    /// Необитаемая планета: вид, панель исследования, рука.
    pub wild: super::planet_no::Wild,
    /// Текст, стоящий сейчас в строке подсказки `PM_Help`.
    help: Option<String>,
    /// Картинки разделов планеты заказаны заранее — ангар и прочие открываются сразу (замечание пользователя).
    prefetched: bool,
    /// День мира — дата `PM_Date` нижней панели экранов планеты.
    day: u32,
    tape: DateTape,
    /// Нижняя панель экрана системы ([`super::space_hud`]).
    pub(crate) fps: super::space_hud::Fps,
    hud: Option<Form>,
    /// Магазин снаряжения: данные и сетка на форме.
    shop_view: ShopView,
    shop: ShopGrid,
    /// Окно-сообщение поверх экрана и предмет, который купить по «да».
    msg: Option<(MsgBox, Vec<UiCmd>)>,
    /// Команды по «отмене» открытого окна `msg`.
    msg_no: Vec<UiCmd>,
    /// Текст открытого вопроса о покупке: условия стали другими — окно закрывается ([`Self::recount`]).
    buy_text: Option<String>,
    /// Уведомления о доставке корпуса ждут завершения текущего диалога.
    pending_hulls: usize,
    /// Команды, рождённые клавишей Esc (она отвечает `bool`): забирает `take_esc_out`.
    esc_out: Vec<UiCmd>,
    /// Мигание предупреждений нижней панели.
    flash: Option<Flash>,
    /// Шрифт строк карточки предмета — для размера окна под текст.
    small: Option<std::sync::Arc<mv_media::aft::Font>>,
    /// Источник показанной карточки `RankWnd` экрана корабля.
    rank_card: Option<super::pilot::CardSrc>,
    /// Ангар: корпус, бак, двигатель, цены.
    hangar_view: HangarView,
    /// Экран корабля и экран, с которого на него пришли (крестик возвращает туда).
    ship_view: ShipView,
    ship: ShipGrid,
    /// Место схемы или ячейка трюма уже ответили на это нажатие: отпускание — не второй щелчок.
    ship_grabbed: bool,
    /// Удержание кнопки шага — стрелок трюма, `Add` и `Sub` окна количества: имя и время следующего
    /// повтора.
    step_hold: Option<(String, u64)>,
    /// Приказ «взлёт» не принят: кнопки ангара недоступны до конца хода, возврата с экрана
    /// корабля или нового открытия.
    hangar_locked: bool,
    ship_back: String,
    /// Экран наград `ML.Rewards` поверх экрана корабля.
    rewards_win: Option<super::rewards::RewardsWin>,
    /// Чей список показан в окне наград, в том числе поверх сканера.
    rewards_owner: u32,
    /// Бегунок дня пульта плёнки взят: последняя запись, команда на которую ушла.
    film_drag: Option<usize>,
    /// Пилот игрока (протокол 14): капитан, звание, навыки — экраны корабля, ангара, торговли.
    pilot: mv_proto::PilotInfo,
    /// Тексты сообщений-заданий полосы `PM_PanelMsg`, сколько значков стоит на панели космоса, шрифт окна сообщения.
    msgs: Vec<super::messages::Msg>,
    /// Сообщения игрока из сейва (протокол 17).
    messages: Vec<mv_proto::MessageInfo>,
    /// У игрока что-то лежит на складе где угодно (протокол 17) — склад выдвинут при открытии экрана корабля.
    storage_any: bool,
    hud_msgs: Option<usize>,
    /// Полоса сообщений космоса перестроена: «показанная» цель щелчков забывается.
    msgs_rebuilt: bool,
    /// Прочитанные наведением сообщения — до ответа сервера на `Cmd::ReadMessage`.
    msg_read: std::collections::BTreeSet<(String, String, u8)>,
    /// Звуки новых сообщений и удаления; первый список (из сейва) — без звука.
    msg_sounds: Vec<&'static str>,
    msgs_seen: bool,
    /// Идущее удаление сообщения: на панели космоса или нет; очередь следующих (панель, ключ, текст).
    msg_del: Option<(bool, super::messages::Deleting)>,
    /// Отпечаток удаляемого сообщения — снят при щелчке: за время анимации список мог смениться (сутки партии идут).
    msg_del_ident: u32,
    /// Картинки экрана станции уже заказаны ([`PlanetUi::preload_station`]).
    station_preloaded: bool,
    /// Фоны городов звезды для посадки и размер экрана, под который они уже заказаны ([`PlanetUi::preload_cities`]).
    cities: (Vec<String>, Option<(i32, i32)>),
    msg_del_queue: Vec<(String, String)>,
    /// Время последнего кадра полосы сообщений (экран планеты или панель космоса).
    msg_now: u64,
    /// Время последнего шага уезда полосы сообщений в магазине снаряжения.
    msg_slide_t: u64,
    /// То же у полосы сообщений панели космоса.
    hud_slide_t: u64,
    /// Повтор плёнки `ML.Film`: форма и что на пульте.
    film: Option<(Form, super::film::State)>,
    /// Сутки и кадр записи, на которых радар повтора собран в последний раз.
    film_radar_at: Option<(u32, u32)>,
    film_radar_geom: Option<super::radar::At>,
    /// Панель оружия: доля выезда, время последнего шага, что показано (кнопки, доля, открыта).
    weapon_p: f32,
    weapon_t: u64,
    weapon_shown: Option<(Vec<super::space_hud::WeaponSlot>, f32, bool)>,
    /// Панель действий `PanelSpace`: доля выезда, время шага, показанная доля, время прошлого кадра
    /// панели (перерыв больше 200 мс — вход на экран: доля ставится сразу).
    panel_p: f32,
    panel_t: u64,
    panel_shown: Option<f32>,
    /// Кнопка конца хода зажата (`HudInfo::turn_held`) — как показано.
    turn_shown: Option<bool>,
    /// Код мода нажал «конец хода» экрана места ([`PlanetUi::take_script_turn`]).
    script_turn: bool,
    /// То же для нижней панели экранов планеты ([`PlanetUi::set_turn_held`]).
    turn_held: bool,
    /// «Взлёт» нажат и ждёт суток.
    takeoff_held: bool,
    panel_last: u64,
    /// Прямоугольник радара на экране, его точка и масштаб — щелчок по радару.
    radar_geom: Option<super::radar::At>,
    radar_shown: Option<(super::radar::RadarView, (i32, i32))>,
    /// Места радара из формы `ML.StarMap` и буфер `Data.MiniMapBufSize` — один раз.
    radar_g: Option<super::radar::Geom>,
    /// Фон экрана корабля: прежний экран и время его последнего кадра — рисуется застывшим, ×0,5.
    under: Option<(Form, u64)>,
    /// Время последнего кадра экранов планеты.
    now: u64,
    /// Экран корабля открыт в космосе (не на планете): под ним вид системы ×0,5 рисует игра, крестик закрывает экран.
    space: bool,
    /// Экран открыт кодом мода (`RunChildForm`, `FormChange`, `OpenCustomForm`) поверх вида системы: экран
    /// космоса под ним рисует игра, закрытие — назад в космос.
    space_script: bool,
    /// Код мода вызвал `FormChange('StarMap')` на экране системы или из окна поверх него: экран системы закрывается и
    /// открывается заново — 25, затем 24. Забирает игра.
    pub system_reenter: bool,
    /// Игрок на виде системы (не на планете и не у станции): ставит игра перед клиентской функцией скрипта.
    pub space_view: bool,
    /// Карта галактики: форма, выбранная звезда и что на ней показано (перезаполнение по смене).
    galaxy: Option<Form>,
    /// Переопределения окон скриптов партии (`InterfaceState`, `InterfacePos`, протокол 137): накладываются на экран
    /// и карту каждый кадр ([`Form::apply_ui`]).
    pub ui_over: mv_proto::UiOverrides,
    /// Сервер сам пришлёт сохранённый ответ при входе.
    pub resume_gov: bool,
    gal_sel: Option<mv_proto::StarId>,
    gal_start: Option<(u32, Option<mv_proto::StarId>, Option<mv_proto::StarId>)>,
    /// Маршрут карты: точки после цели — только рисунок клиента; режим маршрута кнопкой `ButCreate`.
    gal_route: Vec<mv_proto::StarId>,
    gal_route_mode: bool,
    /// Табло «Прыжок в…»: двери, подпись, огоньки.
    gal_sign: super::galaxy::JumpSign,
    /// Текстура круга дальности карты.
    gal_tex: Option<crate::gfx::TexId>,
    /// Картинка тумана карты и текстура тумана с вырезанными видимыми созвездиями.
    gal_fog: Option<mv_media::Rgba>,
    gal_fog_tex: Option<crate::gfx::TexId>,
    /// Слои «бегущих» связей звёзд по фазам и для каких созвездий и звёзд они собраны.
    gal_links: Vec<crate::gfx::TexId>,
    /// Высоты значков звёзд карты ([`super::galaxy::icon_heights`]).
    gal_icon_h: Vec<i32>,
    gal_links_key: Option<(Vec<u32>, usize)>,
    gal_shown: Option<GalShown>,
    gal_hud: Option<(DateTape, u32, u64, i32)>,
    /// Масштаб поля карты, которым она нарисована: им же — выбор звезды мышью.
    gal_scale: Option<super::galaxy::Scale>,
    /// Карточка звезды или планеты при наведении в космосе и формы её окон (`ML.StarMap`, видно одно окно).
    space_card: Option<SpaceCard>,
    /// Экран текстового квеста `ML.PlanetQuest` (протокол 27) и что в нём сейчас.
    quest_form: Option<Form>,
    quest_shown: Option<mv_proto::QuestScreen>,
    /// Последняя точка мыши над экраном квеста (крестик — на отпускание).
    quest_mouse: (i32, i32),
    /// Нажатые части полос квеста (повтор, таскание бегунка).
    quest_bars: super::pquest::Bars,
    /// Планета посадки — окно «планетный квест».
    landed_on: Option<mv_proto::PlanetId>,
    /// Станция, к которой пристыкован корабль (её цены — «записать цены» торговли).
    docked_at: Option<mv_proto::ShipId>,
    debt_no_access: bool,
    star_card_form: Option<Form>,
    planet_card_form: Option<Form>,
    std_card_form: Option<Form>,
    /// Форма карточки предмета в космосе `InfoItem`.
    item_card_form: Option<Form>,
    /// Карточка предмета по ссылке в чате — своё окно `InfoItem` вида системы.
    chat_card_form: Option<Form>,
    /// Экран товаров в режиме «космос» — торговля с кораблём-собеседником (протокол 31): имя собеседника и пределы
    /// сделок по товарам (купить, продать).
    ship_trade: Option<(String, mv_proto::ShipTradeInfo)>,
    /// Портреты собеседника этого экрана.
    trade_partner: trade_form::Partner,
    pub trade_refusals: Option<[String; 2]>,
    /// Экран сканера: корабль цели от сервера (протокол 45).
    scan: Option<Box<mv_proto::ScanView>>,
    /// Ролик «телевизора» инфоцентра и генератор интерфейса клиента (мир не трогает).
    tv: super::info::Television,
    info_top: i32,
    info_find: bool,
    /// Режим поиска инфоцентра: страницы, поля, выдача.
    search: super::info_search::Search,
    info_line: i32,
    info_content: i32,
    search_content: i32,
    info_sb: super::textscroll::Sb,
    /// Полосы текста и ответов разговора правительства и станции: нажатие с повтором,
    /// дорожка, бегунок.
    talk_sb: super::textscroll::Sb,
    /// Полоса панели доп. сведений экрана корабля и сканера.
    add_info_sb: super::textscroll::Sb,
    ans_sb: super::textscroll::Sb,
    /// Последняя посланная заметка (`UserNote`): кнопка недоступна сразу, не дожидаясь списка сообщений от сервера.
    noted: Option<String>,
    ui_rng: u64,
    /// Звуки экрана: текущего экрана планеты и панели космоса `StarMap`; раздел
    /// экрана (раса планеты + 1, у главной пиратской 0 — ставит игра); ключи, ждущие [`PlanetUi::take_sounds`]; видны ли
    /// карта галактики и меню игры (их `Open` / `Close`).
    snd: super::form_sound::FormSound,
    hud_snd: Option<super::form_sound::FormSound>,
    snd_section: i32,
    snd_out: Vec<String>,
    snd_overlay: (bool, bool),
    /// «Звуки перехода» экрана корабля включены: слышны его `Open` и `Close`.
    ship_trans: bool,
    /// Их выключила команда, на которую сервер ещё не ответил: отказ вернёт.
    ship_trans_was: bool,
    /// Были ли они включены до применения предмета: код применения закрыл экран по-настоящему (`ShipClose`) — вместо
    /// перестройки, и `Close` слышен. Помнится до следующей команды или следующего применения.
    ship_trans_use: bool,
    /// Номер посещения экрана корабля: ответ на команду прошлого посещения признака не меняет.
    ship_visit: u32,
    goods_accepted: std::collections::VecDeque<GoodsAction>,
    /// Экран корабля открыт поверх боя аркады или карты перелёта.
    over_arcade: bool,
    /// Окно оклика ИИ `ML.Talk` поверх вида системы (протокол 25) и что в нём сейчас.
    talk_form: Option<Form>,
    /// Малый радар окна разговора: левый верх на экране и масштаб (как у радара панели космоса).
    talk_radar: Option<super::radar::At>,
    talk_shown: Option<super::talk::SpaceTalkView>,
    /// Игрок ответил на реплику; следующая реплика сервера ставится заново, даже если совпала с ней.
    talk_answered: bool,
    /// Ответ станции или разговора скрипта ушёл, новой реплики ещё нет: второй щелчок выбрал бы строку следующего меню,
    /// которого игрок не видел.
    talk_gate: super::pquest::VoteGate,
    /// Своя сделка на рынке планеты ушла: вид товара — до нового вида рынка.
    deal: Option<usize>,
    /// Окно разговора открыто (мс экрана) и время последнего кадра: пока окно въезжает и выводится текст
    /// ([`TALK_IN_MS`]), мышь окна не работает.
    talk_open_ms: u64,
    talk_anim_ms: Option<u64>,
    /// Окно разговора открывается после экрана товаров ([`Self::hail_return`]): с какого времени ждёт реплику.
    talk_back: Option<Option<u64>>,
    talk_origin: (i32, i32),
    talk_wait_move: bool,
    talk_hover: Option<((u8, u32, u32, u32), u64)>,
    /// Объект карты, чья подсказка показана под окном разговора: сменился — окно «открыто заново».
    talk_card: Option<(u8, u32, u32, u32)>,
    talk_now_ms: u64,
    /// Окно звезды `InfoStar`: звезда, пока зажата кнопка на ней; что в окне сейчас — звезда, число готовых
    /// шаров планет, день (строки меняются по суткам).
    gal_info: Option<mv_proto::StarId>,
    gal_info_shown: Option<(Option<mv_proto::StarId>, usize, u32)>,
    gal_view: (
        Vec<mv_proto::StarInfo>,
        Option<mv_proto::StarId>,
        Vec<mv_proto::StarId>,
        bool,
    ),
    /// Текстуры буферов радара: орбиты (под значками) и дальность с рамкой (поверх).
    radar_tex: [Option<crate::gfx::TexId>; 2],
    /// Звезда игрока — имя для приветствия правительства (`<CurStar>`).
    cur_star: u32,
    /// Задания игрока (протокол 14) — журнал по кнопке `PM_Quest`.
    quests: Vec<mv_proto::QuestInfo>,
    /// Новости галактики и корабли ангара (протокол 15).
    news: Vec<mv_proto::NewsInfo>,
    hangar_ships: Vec<mv_proto::HangarShip>,
    hangar_request: Option<u32>,
    /// Карточка своего корабля на месте 0 ангара (протокол 107).
    hangar_me: Option<mv_proto::ShipCard>,
    /// Места ангара по кораблям списка, память мест и порядок посадки новых.
    hangar_order: [usize; 8],
    hangar_slots: [Option<mv_proto::ShipId>; 8],
    hangar_priority: [usize; 8],
    /// Проявление кораблей ангара: у мест 0…8 — показанная картинка и прозрачность 0…255; время шага.
    hangar_fade: [(Option<String>, i32); 9],
    hangar_fade_t: u64,
    /// Возврат в ангар с экрана корабля: свой корабль (место 0) проявляется заново с этого времени — корпус мог
    /// смениться.
    hangar_me_fade: Option<i32>,
    /// Бот торгового центра и его круг ([`trade_form::TradeBot`]); вне торговли — `None` (возврат с экрана корабля —
    /// тот же бот).
    trade_bot: Option<trade_form::TradeBot>,
    /// Затемнение под окном сохранения ([`Self::shade_under`]): последним выбором меню игры было «Сохранить» или «Загрузить»; доля
    /// чёрного слоя открытого окна.
    menu_saved: bool,
    save_shade: f32,
    /// Картинка планеты посадки (текстура и размер) — окно «о планете», торговля.
    planet_pic: Option<(crate::gfx::TexId, (u32, u32))>,
    /// Разговор с правительством и имена для его подстановок: игрок, звёзды (от игры, с ответом сервера).
    talk: gov::Talk,
    /// Портреты правительства и станции: круги «покоя» и «речи».
    gov_portrait: gov::Portrait,
    station_portrait: super::station::Portrait,
    /// Ворота и «жизнь» ангара с последнего входа в ангар.
    hangar_anim: Option<hangar::HangarAnim>,
    /// Разговор правительства под разговором скрипта: вернётся по выходу `exit`.
    gov_main: Option<gov::Talk>,
    /// Ждём разговор правительства, начатый заново на открытом экране («конец хода», `restart`): хранимый текст и меню —
    /// с начала.
    gov_again: bool,
    /// Надпись окна правительства — последний непустой текст, поставленный с открытия экрана: пустой её не меняет.
    gov_shown: String,
    /// Правила скриптов строкам меню и вопросов правительства (`AddDialogBlock`): подстрока, режим; до следующей сборки
    /// меню или нового входа.
    gov_rules: Vec<(String, i32)>,
    /// Скрытые элементы закрытых экранов, в которых осталась мышь ([`Form::hover_kept`]).
    hover_kept: std::collections::BTreeMap<String, Vec<(std::sync::Arc<str>, u32)>>,
    /// Ответы «взятка» и «купить карту» последнего ответа правительства (протоколы 71, 72).
    bribe: Option<mv_proto::BribeInfo>,
    map: Option<mv_proto::MapInfo>,
    gov_wait: Option<GovWait>,
    /// Когда последний раз смотрели, готов ли модуль планетарного боя ([`Self::gov_module`]).
    module_seen: u64,
    /// Заключённые под залог (протокол 73).
    jail: Vec<mv_proto::PrisonerInfo>,
    /// Нет ответа «задание» (протокол 74).
    no_quest: bool,
    /// «Разговор после хода» ≥ 2: игрок заперт в правительстве.
    gov_lock: bool,
    /// «Война»: видимое отношение планеты `< 10` — на экране правительства тот же
    /// замок; держится на отношении, а не на приветствии тюрьмы. На главной пиратской «войны» нет ([`Self::at_war`]).
    war_lock: bool,
    /// Зажаты Shift или Alt.
    pub shift_alt: bool,
    pub alt: bool,
    /// Набранная буква, как её дала раскладка: заглавная — заглавной ([`Self::key`] получает строчную).
    pub typed: Option<String>,
    /// Зажат Ctrl.
    pub ctrl: bool,
    /// Разговор на станции (протокол 19): последняя реплика сервера — экран `RuinsTalk`.
    station: super::station::TalkView,
    /// Номера ответов `snap` нынешнего списка станции или правительства.
    talk_snaps: Vec<u32>,
    /// Номер неба звезды игрока (`DATA/BGObj/bgNN.gai`) — фон за военной базой; ставит игра по текущей звезде.
    pub star_bg: Option<i32>,
    pub film_on: bool,
    /// Игрок у станции: экраны разделов с кнопками `PR_*`, крестик раздела — к услугам станции.
    at_station: bool,
    /// Имя станции, у которой игрок.
    station_name: String,
    /// Открыт экран корабля станции: пилот станции для панели пилота — без
    /// свободного опыта и подъёма звания, значок звания 6.
    station_pilot: Option<mv_proto::PilotInfo>,
    /// Станция, чей экран корабля показан у станции (`MeView::station_ship`).
    station_ship: Option<u32>,
    /// Разговор станции открывает экран её корабля, а сам корабль ещё в пути (`MeView::station_ship`).
    station_ship_wait: bool,
    /// Пороги правил партии (`MeView::limits`).
    limits: mv_proto::RuleLimits,
    /// Экран корабля открыл скрипт поверх экрана места (`FormChange('Ship')`): прежний экран под ним не открывается
    /// заново, разговор станции и правительства — тоже.
    ship_by_script: bool,
    /// Крупная подсказка вида системы: текст и время первого кадра.
    large: Option<(String, Option<u64>)>,
    /// Карточка корабля под мышью: данные, центр и размер объекта на экране; форма окна.
    card: Option<super::infoship::Shown>,
    card_form: Option<Form>,
    /// Объект последней карточки для события скриптов: вид, номер, корабль, место.
    card_key: Option<(u8, u32, u32, u32)>,
    /// Карточка экрана корабля и сканера: последний предмет или строка сведений.
    ship_card_key: Option<(u8, u32, u32, u32)>,
    /// Звук карточки: последний показанный предмет или товар и товар, который сейчас пишет окно.
    ship_card_shown: Option<(u32, i32, u32)>,
    ship_card_goods: Option<(u32, i32, u32)>,
    /// Команды с перестройкой, на которые мир ещё не ответил: предмет под мышью ищется заново после ответа.
    ship_pending: u32,
    /// Экран корабля открыт только что и данных игрока ещё не получал: склад выдвигается по ним.
    ship_fresh: bool,
    /// Окно отказа починки «технология» или «лицензия»: закрыто — экран перестраивается.
    ship_refit: bool,
    /// Когда открыт сканер: пока его правая панель едет, щелчок мимо окна не закрывает.
    scan_at: u64,
    /// Что в руке на экране корабля — последний запрос подсветки целей ([`ship::ShipGrid::usability`]).
    usability_sent: Option<(u32, u8, u32)>,
    /// Порядок полосы трюма, который знает сервер.
    hold_sent: Vec<(u8, u8, u32)>,
    /// Свой корабль (`MeView::ship`) — корабль событий своего экрана корабля.
    my_ship: u32,
    hangar_me_no_scan: bool,
    /// Достижения игрока в партии (экран достижений из меню игры, передняя полоса).
    party_ach: mv_proto::AchView,
    /// Последняя показанная подсказка своей цели на карте (`MeView::custom_target`).
    custom_hint: Option<String>,
    /// Режим своей цели включён и объект под курсором (ссылка скрипта) — последний проверенный.
    custom_on: bool,
    custom_obj: Option<u32>,
    /// О чём и когда спросили сервер последний раз ([`Self::custom_frame`]).
    custom_asked: Option<(u32, u64)>,
    /// Карта галактики показана.
    gal_open: bool,
    /// Режим карты галактики не от кнопки панели: 0 телепорт, 1 смотреть, 2 прыжок, 3 дыра.
    gal_mode: Option<u8>,
    /// Скрипт просит открыть карту с этим режимом ([`Self::take_galaxy_ask`]).
    gal_ask: Option<u8>,
    /// Окно звезды прячется в это время, мс; 0 — отпускание ещё не видел кадр.
    gal_info_hide: Option<u64>,
    /// Карта рисуется для превью сохранения ([`Self::galaxy_preview`]): что вернуть после снимка.
    gal_preview: Option<Box<GalBefore>>,
    player: String,
    stars: Vec<(u32, String)>,
    /// Команды серверу, которые экран отдаёт сам, без щелчка (открытие правительства) — забирает игра.
    out: Vec<UiCmd>,
    /// События скриптов экранов — отдельная очередь: игра
    /// отправляет их в каждом кадре после команд этого кадра ([`PlanetUi::take_script`]).
    script_out: Vec<UiCmd>,
}

/// Мигание предупреждений денег и места: 6 шагов по 100 мс, на чётном остатке шагов (6, 4, 2) предупреждение
/// видно — три вспышки за 0,6 с.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Flash {
    /// Начало — по первому кадру после отказа.
    start: Option<u64>,
    money: bool,
    space: bool,
    /// Что показано сейчас — чтобы не трогать форму каждый кадр.
    shown: Option<bool>,
}

impl Flash {
    /// Шаг мигания в `now`: видно ли предупреждение и кончилось ли мигание; первый вызов — начало.
    fn phase(&mut self, now: u64) -> (bool, bool) {
        let start = *self.start.get_or_insert(now);
        let step = now.saturating_sub(start) / 100;
        (step < 6 && step.is_multiple_of(2), step >= 6)
    }
}

pub(super) fn money_label(f: &mut Form, money: u64, debt: u64) {
    if debt == 0 {
        f.set_text("PM_Money", &money.to_string());
        f.set_text_color("PM_Money", PANEL_COLOR);
        f.set_own_help("PM_Money", None);
        return;
    }
    // Долг бывает только при пустом счёте: заработанное сперва гасит его.
    f.set_text("PM_Money", &format!("-{debt}"));
    f.set_text_color("PM_Money", DEBT_COLOR);
    let hint = format!("Долг {debt} кр.: всё заработанное сперва гасит его");
    f.set_own_help("PM_Money", Some(&hint));
}

/// Предупреждения нижней панели космоса и карты: место меньше 0 — постоянно, остальное — при мигании.
fn panel_warnings(f: &mut Form, free: i32, debt: u64, blink: Option<Flash>) {
    let (money, space) = blink.map_or((false, false), |b| (b.money, b.space));
    for (label, mark, warn) in [
        ("PM_FreeSpace", "PM_WarningSpace", free < 0 || space),
        ("PM_Money", "PM_WarningMoney", money),
    ] {
        if f.find(mark).is_some_and(|id| f.nodes[id].active != warn) {
            f.set_active(mark, warn);
            let calm = if label == "PM_Money" {
                money_color(debt)
            } else {
                PANEL_COLOR
            };
            f.set_text_color(label, if warn { WARN_COLOR } else { calm });
        }
    }
}

/// Цвета подписей нижней панели: обычный и при предупреждении.
const PANEL_COLOR: [u8; 3] = [200, 240, 255];
const WARN_COLOR: [u8; 3] = [255, 128, 61];
/// Долг — чистым красным: предупреждения панели оранжевые.
const DEBT_COLOR: [u8; 3] = [255, 40, 40];

/// Цвет денег в покое.
fn money_color(debt: u64) -> [u8; 3] {
    if debt > 0 { DEBT_COLOR } else { PANEL_COLOR }
}

/// Цвет даты нижней панели в движении.
const DATE_MOVING: [u8; 3] = [6, 166, 198];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DateTape {
    pub shown: u32,
    pub target: u32,
    pub p: f32,
    /// Время последнего тика таймера прокрутки, мс; таймер стоит — `None`.
    last_ms: Option<u64>,
}

impl DateTape {
    pub fn new() -> Self {
        Self {
            shown: 0,
            target: 0,
            p: 1.0,
            last_ms: None,
        }
    }

    /// Покой на дне `day` (открытие экрана, п. 4).
    pub fn reset(&mut self, day: u32) {
        *self = Self {
            shown: day,
            target: day,
            ..Self::new()
        };
    }

    fn idle(&self) -> bool {
        self.shown >= self.target || (self.shown + 1 == self.target && self.p >= 1.0)
    }

    pub fn update(&mut self, now_ms: u64, day: u32, film: Option<(u32, u32)>) {
        if let Some((d, step)) = film {
            self.shown = d;
            self.target = d + 1;
            self.p = (step as f32 / 200.0).min(1.0);
            self.last_ms = None;
            return;
        }
        if self.target == 0 || day < self.shown {
            self.reset(day);
            return;
        }
        // Конец плёнки: новая дата на месте — то же, что покой на ней.
        if self.shown + 1 == self.target && self.p >= 1.0 {
            self.shown = self.target;
        }
        if day != self.target {
            self.target = day;
            if self.shown < self.target && self.p >= 1.0 {
                self.p = 0.0;
            }
        }
        if self.idle() {
            self.last_ms = None;
            return;
        }
        let last = *self.last_ms.get_or_insert(now_ms);
        let ticks = (now_ms.saturating_sub(last) / 10).min(1000);
        self.last_ms = Some(last + ticks * 10);
        for _ in 0..ticks {
            let k = (self.target - self.shown) as f32;
            self.p += 0.01 * k * k;
            if self.p >= 1.0 - 1e-4 {
                self.shown += 1;
                if self.target - self.shown > 300 {
                    self.shown = self.target - 10;
                }
                if self.shown >= self.target {
                    self.p = 1.0;
                    self.last_ms = None;
                    return;
                }
                self.p = 0.0;
            }
        }
    }

    pub fn apply(&self, f: &mut Form, res: &Res) {
        let x = -(137.0 * self.p.clamp(0.0, 1.0)).round() as i32;
        let new = if self.shown < self.target {
            self.shown + 1
        } else {
            self.shown
        };
        let c = if self.idle() {
            PANEL_COLOR
        } else {
            DATE_MOVING
        };
        let mut moved = false;
        for (name, at) in [
            ("PM_Date", (x, 0)),
            ("PM_DateNextImage", (x + 130, 5)),
            ("PM_DateNew", (x + 137, 0)),
        ] {
            if let Some(id) = f.find(name) {
                let n = &mut f.nodes[id];
                if n.pos != at || !n.active {
                    n.pos = at;
                    n.active = true;
                    moved = true;
                }
            }
        }
        if moved {
            f.relayout();
        }
        f.set_text("PM_Date", &super::space_hud::date(res, self.shown));
        f.set_text("PM_DateNew", &super::space_hud::date(res, new));
        let cs = format!("{},{},{}", c[0], c[1], c[2]);
        for name in ["PM_Date", "PM_DateNew"] {
            if let Some(id) = f.find(name)
                && f.nodes[id].p.get("TextColor") != Some(&cs)
            {
                f.set_text_color(name, c);
            }
        }
    }
}

impl Default for DateTape {
    fn default() -> Self {
        Self::new()
    }
}

/// Что показывает нижняя панель экрана системы.
pub struct HudInfo<'a> {
    pub money: u32,
    pub debt: u64,
    pub free: i32,
    pub day: u32,
    pub film: Option<(u32, u32)>,
    /// Задания игрока, имя игрока и звёзды — полоса сообщений-заданий.
    pub quests: &'a [mv_proto::QuestInfo],
    pub my_ship: u32,
    pub messages: &'a [mv_proto::MessageInfo],
    pub player: &'a str,
    pub stars: &'a [mv_proto::StarInfo],
    /// На плёнке дня — звезда игрока, какой она была в начале суток: карточки планет и окно звезды.
    pub film_star: Option<&'a mv_proto::StarInfo>,
    /// Радар; нет — радар не рисуется.
    pub radar: Option<&'a super::radar::RadarView>,
    /// Шары планет звезды игрока по графике — окно звезды и карточка планеты при наведении (протокол 26).
    pub planet_pics: &'a std::collections::HashMap<String, (crate::gfx::TexId, (u32, u32))>,
    /// Кнопки орудий и открыта ли панель оружия.
    pub weapons: &'a [super::space_hud::WeaponSlot],
    pub weapons_open: bool,
    /// Ждут приказов (не плёнка, конец хода не нажат) — панель действий выдвинута.
    pub panel_open: bool,
    /// Панель — фон другого экрана (карта галактики, экран корабля в космосе): без фоновых звуков.
    pub under: bool,
    /// Конец хода нажат, сутки ещё не пошли (ждём партнёров, сервер считает): кнопка `PM_EndTurn` зажата — картинка
    /// «недоступна» `2TurnD`, она же «нажата».
    pub turn_held: bool,
    /// Открыта карта галактики: в строке подсказки — её кнопки, а не панели под ней.
    pub galaxy: bool,
    pub mods: &'a [String],
    /// Доступны кнопки `PS_Scaner` и `PS_Talk`.
    pub scan_ok: bool,
    pub talk_ok: bool,
}

/// Номера ответов `snap` разговора.
fn snaps(v: &mv_proto::TalkView) -> Vec<u32> {
    v.answers.iter().filter(|a| a.snap).map(|a| a.id).collect()
}

/// Карточка при наведении в космосе на звезду или планету: что, центр на экране, размер
/// объекта для места карточки по третям экрана.
#[derive(Clone, Debug, PartialEq)]
pub enum SpaceCard {
    Star {
        star: mv_proto::StarId,
        at: (i32, i32),
        /// Идёт плёнка дня: отбор строк окна звезды другой.
        film: bool,
    },
    /// Планета: `std` — карточка `InfoStd` (необитаемая, доминаторская, главная пиратская), иначе `InfoPlanet`.
    Planet {
        star: mv_proto::StarId,
        planet: u32,
        at: (i32, i32),
        size: (i32, i32),
        std: bool,
    },
    /// Общая карточка InfoStd: астероид, предмет или корабль вне радара.
    /// Для портрета кадр нулевой, для астероида номер кадра равен его ID.
    Std {
        star: mv_proto::StarId,
        at: (i32, i32),
        size: (i32, i32),
        name: String,
        text: String,
        pic: Option<(String, u32)>,
    },
    /// Предмет в космосе: карточка `InfoItem` по записи предмета от сервера; дальше радара (`far`)
    /// — `InfoStd` ([`far_item_std`]).
    Item {
        star: mv_proto::StarId,
        at: (i32, i32),
        size: (i32, i32),
        info: Box<mv_proto::ItemInfo>,
        far: bool,
        /// Идёт плёнка дня: полоса корпуса целая.
        film: bool,
    },
}

/// Объект карточки экрана системы для события скриптов: корабль — 50 ему, предмет в космосе
/// (и дальше радара) — 49 (объект 1 — звезда), звезда — 51 игроку; планета и астероид — без события.
pub fn space_card_key(ship: Option<u32>, space: Option<&SpaceCard>) -> Option<(u8, u32, u32, u32)> {
    use mv_proto::form::{CARD_ITEM, CARD_SHIP, CARD_STAR};
    if let Some(id) = ship {
        return Some((CARD_SHIP, id, id, 0));
    }
    match space? {
        SpaceCard::Item { star, info, .. } => {
            Some((CARD_ITEM, info.id, 0, mv_proto::script_ref::STAR | star))
        }
        SpaceCard::Star { star, .. } => Some((CARD_STAR, *star, 0, 0)),
        _ => None,
    }
}

/// Карточка `InfoStd` предмета дальше радара: у товара — его имя, описание
/// `Items.Goods.Text.<вид + 1>` и значок вида; у прочих — `FormInfo.ContainerName`, `FormInfo.ObjOutOfRange` и значок
/// `<значок предмета>s`. Итог — имя, текст, ключ картинки.
fn far_item_std(
    it: &mv_proto::ItemInfo,
    lang: &dyn Fn(&str) -> Option<String>,
) -> (String, String, Option<String>) {
    if it.kind <= 7 {
        let pic = GOODS_ICON
            .get(usize::from(it.kind))
            .map(|g| format!("Bm.Items.2{g}"));
        let text = lang(&format!("Items.Goods.Text.{}", it.kind + 1)).unwrap_or_default();
        return (super::shop::name(it, lang), text, pic);
    }
    (
        lang("FormInfo.ContainerName").unwrap_or_default(),
        lang("FormInfo.ObjOutOfRange").unwrap_or_default(),
        super::shop::icon_key(it).map(|k| format!("{k}s")),
    )
}

/// Имя звезды `id` из списка `(номер, имя)`; нет — пусто.
fn star_of(stars: &[(u32, String)], id: u32) -> String {
    stars
        .iter()
        .find(|s| s.0 == id)
        .map(|s| s.1.clone())
        .unwrap_or_default()
}

/// Корабль ангара под мышью: номер в списке, центр и размер места.
type HangarHover = (usize, (i32, i32), (i32, i32));

/// Окно «планетный квест» на экране планеты: заголовок `PlanetQuest.StartText.QuestCaption`, текст
/// `PlanetQuest.StartText.<номер>` (нет — `QuestExtern`), кнопка `QuestInfo_Run` — `QuestBegin`. Нет задания вида 2 с
/// целью — эта планета — окна нет. Кнопка — по центру, на 10 выше нижнего края (без этого стояла в левом верхнем
/// углу окна). Подстановки: `<CurPlanet>` / `<CurStar>` — цель задания (эта планета) и её звезда, `<FromPlanet>` /
/// `<FromStar>` — планета, давшая задание, и её звезда. Размер окна подбирается только по тексту, место под кнопку —
/// потом.
fn quest_info(
    f: &mut Form,
    q: Option<&mv_proto::QuestInfo>,
    font: Option<&mv_media::aft::Font>,
    lang: &dyn Fn(&str) -> Option<String>,
    star: &dyn Fn(u32) -> String,
) {
    f.set_active("QuestInfo", q.is_some());
    let Some(q) = q else {
        return;
    };
    let text = lang(&format!("PlanetQuest.StartText.{}", q.number))
        .or_else(|| lang("PlanetQuest.StartText.QuestExtern"))
        .unwrap_or_default()
        .replace("<CurPlanet>", &q.target_name)
        .replace("<CurStar>", &star(q.target_star))
        .replace("<FromPlanet>", &q.planet_name)
        .replace("<FromStar>", &star(q.planet_star));
    f.set_text(
        "QuestInfo_Name",
        &lang("PlanetQuest.StartText.QuestCaption").unwrap_or_default(),
    );
    f.set_text("QuestInfo_Text", &text);
    if let Some(id) = f.find("QuestInfo_Run") {
        let cap = lang("PlanetQuest.StartText.QuestBegin").unwrap_or_default();
        f.nodes[id].p.insert("Caption".into(), cap);
    }
    // Место — `(W − 10 − ширина, H − 90 − высота)`; кнопка — по центру, на 10 выше нижнего края окна.
    if let Some(win) = f.find("QuestInfo") {
        if let Some(font) = font {
            let button_h = f.find("QuestInfo_Run").map_or(0, |b| f.nodes[b].size.1);
            let (w, h) = super::planet_info::fit_window(|inner| {
                let rows = mv_media::aft::wrap(font, &text, inner - 4).len() as i32;
                (0, rows * font.line_height())
            });
            if let Some(id) = f.find("QuestInfo_Text") {
                f.nodes[id].size = (w - 28, h - 80);
                f.nodes[id].text = mv_media::aft::wrap(font, &text, w - 32);
            }
            // Кнопка с полем 5 добавляется к высоте, и та снова — до целых плиток рамки.
            f.nodes[win].size = (w, super::planet_info::tile_height(h + button_h + 5));
            if let Some(id) = f.find("QuestInfo_Name") {
                f.nodes[id].size.0 = w - 60 - 12;
            }
        }
        let (w, h) = f.nodes[win].size;
        if let Some(b) = f.find("QuestInfo_Run") {
            let (bw, bh) = f.nodes[b].size;
            f.nodes[b].pos = (
                (w - bw) / 2 + f.nodes[b].sme.0,
                h - 10 - bh + f.nodes[b].sme.1,
            );
        }
        let (sw, sh) = f.size;
        let pa = f.nodes[win].parent.map_or((0, 0), |p| f.nodes[p].abs);
        f.nodes[win].pos = (sw - 10 - w - pa.0, sh - 90 - h - pa.1);
    }
}

/// Раса населения планеты → имя в ключе фона `Bm.City.<раса>`.
fn race_name(r: i32) -> &'static str {
    ["Maloc", "Peleng", "People", "Fei", "Gaal"]
        .get(r.max(0) as usize)
        .copied()
        .unwrap_or("People")
}

/// Владелец планеты → внутреннее имя; прочие — пусто.
fn owner_key(owner: i32) -> String {
    match owner {
        0..=4 => race_name(owner).to_string(),
        7 => "PirateClan".to_string(),
        _ => String::new(),
    }
}

/// Ключ фона города: раса населения, у пиратской — `…Pirate`.
fn city_key(v: &TradeView) -> String {
    if v.pirate {
        format!("Bm.City.{}Pirate", v.race)
    } else {
        format!("Bm.City.{}", v.race)
    }
}

/// Фон города на случай, когда корабль открыли на планете без сохранённой формы предыдущего экрана.
fn back_city(f: &mut Form, key: &str) {
    if let Some(id) = f.find("MvCityBG") {
        f.nodes[id].p.insert("Image".into(), format!("GI,{key}"));
        return;
    }
    let (w, h) = f.size;
    let root = f.nodes[0].name.clone();
    if let Some(id) = f.add_image(&root, key, Rect::new(0, 0, w, h), 1.0e9) {
        let n = &mut f.nodes[id];
        n.name = "MvCityBG".into();
        n.added = false;
        n.p.insert("Cover".into(), "True".into());
    }
}

/// Данные магазина снаряжения из вида игрока (`MeView.planet.shop`); зачёт корпуса — по цене продажи своего
/// надетого корпуса.
pub fn shop_view(me: &MeView, planet: Option<&PlanetInfo>) -> Option<ShopView> {
    let desk = me.planet.as_ref()?;
    Some(ShopView {
        items: desk.shop.clone(),
        money: u64::from(me.money),
        free: i64::from(me.free_space),
        noted: i64::from(me.noted_space.unwrap_or(me.free_space)),
        hull_sell: me
            .gear
            .iter()
            .find(|g| g.kind == shop::HULL && g.installed)
            .and_then(|g| g.sell),
        hull_left: (me.gear.iter())
            .find(|g| g.kind == shop::HULL && g.installed)
            .and_then(|g| {
                g.sell.or_else(|| {
                    let percent = me.pilot.skill_prices.as_ref()?.residual;
                    Some(shop::residual(g.price, g.repair.unwrap_or(0), percent))
                })
            }),
        race: planet.map_or(2, |p| p.race),
        pirate: planet.is_some_and(|p| p.owner == 7),
    })
}

/// Отметка [`PlanetUi::noted`] «цены записаны, ответа мира ещё нет»: текстом заметки быть не может.
const PRICES_NOTED: &str = "GOODS";

/// Данные экрана торговли из вида игрока (протокол 6, `MeView.planet`).
pub fn trade_view(me: &MeView, planet: Option<&PlanetInfo>) -> Option<TradeView> {
    let desk = me.planet.as_ref()?;
    let mut v = TradeView {
        money: u64::from(me.money),
        debt: me.debt,
        free: i64::from(me.free_space),
        planet: planet.map(|p| p.name.clone()).unwrap_or_default(),
        race: race_name(planet.map_or(2, |p| p.race)).to_string(),
        pirate: planet.is_some_and(|p| p.owner == 7),
        owner: planet.map_or_else(String::new, |p| owner_key(p.owner)),
        economy: desk.economy,
        government: desk.government,
        relation: Some(desk.relation),
        population: Some(desk.population),
        emblem: desk.emblem.clone(),
        prices_noted: desk.prices_noted,
        ..TradeView::default()
    };
    for (k, g) in desk.goods.iter().enumerate().take(8) {
        let cargo = me.cargo.get(k);
        let hold = cargo.map_or(0, |c| c.count);
        v.goods[k] = Good {
            stock: g.count.max(0) as u32,
            hold,
            buy: g.buy,
            sell: g.sell,
            base_stock: g.stock.max(0) as u32,
            min_price: g.min.max(0) as u32,
            max_price: g.max.max(0) as u32,
            avg_cost: cargo.map_or(0, |c| c.cost.checked_div(c.count).unwrap_or(0)),
            illegal: !g.legal,
        };
    }
    Some(v)
}

impl PlanetUi {
    pub fn new(res: Res) -> Self {
        Self {
            res,
            game_menu: None,
            journal: None,
            journal_pending: Default::default(),
            journal_page: super::journal::Page::Journal,
            rating: None,
            save_win: None,
            save_ask: None,
            load_ask: None,
            quick: None,
            robot_answer: None,
            script_win: None,
            ach_toasts: Default::default(),
            script_mods: (false, false),
            script_queue: Default::default(),
            script_answers: Vec::new(),
            cheat_ask: None,
            cheat_out: None,
            cheat_shut: false,
            child_open: None,
            ship_closed: None,
            closed_forms: Default::default(),
            child_wait: Vec::new(),
            own: None,
            ui_keys: Vec::new(),
            held_code: Vec::new(),
            starmap_key: None,
            sub_win: None,
            sub_msg: None,
            intro: None,
            intro_closed: false,
            game_end: None,
            end_out: None,
            jump: None,
            jump_aside: None,
            script_video: None,
            script_video_cue: None,
            game_load: None,
            space_load: None,
            shutters: None,
            shutter_arrival: None,
            shut_closed: None,
            shut_takeoff: false,
            game_dir: None,
            menu_size: (1280, 720),
            save_request: None,
            load_request: None,
            screen: String::new(),
            form: None,
            count: None,
            count_goods: None,
            count_throw: None,
            count_store: None,
            count_refill: None,
            count_stack: None,
            cham: None,
            chameleon: None,
            exchange: None,
            face: None,
            face_background: None,
            view: TradeView::default(),
            wild: Default::default(),
            help: None,
            prefetched: false,
            day: 0,
            tape: DateTape::new(),
            fps: Default::default(),
            hud: None,
            shop_view: ShopView::default(),
            shop: ShopGrid::default(),
            msg: None,
            msg_no: vec![],
            buy_text: None,
            pending_hulls: 0,
            esc_out: vec![],
            flash: None,
            small: None,
            rank_card: None,
            hangar_view: HangarView::default(),
            ship_view: ShipView::default(),
            ship: ShipGrid::default(),
            ship_grabbed: false,
            step_hold: None,
            hangar_locked: false,
            ship_back: String::new(),
            rewards_win: None,
            rewards_owner: 0,
            film_drag: None,
            pilot: mv_proto::PilotInfo::default(),
            quests: vec![],
            cur_star: 0,
            news: vec![],
            hangar_ships: vec![],
            hangar_request: None,
            hangar_me: None,
            hangar_order: [0; 8],
            hangar_slots: [None; 8],
            hangar_priority: [1, 2, 3, 4, 5, 6, 7, 8],
            hangar_fade: Default::default(),
            hangar_fade_t: 0,
            hangar_me_fade: None,
            trade_bot: None,
            menu_saved: false,
            save_shade: 0.5,
            planet_pic: None,
            talk: gov::Talk::default(),
            gov_portrait: Default::default(),
            station_portrait: Default::default(),
            hangar_anim: None,
            gov_main: None,
            gov_again: false,
            gov_shown: String::new(),
            gov_rules: Vec::new(),
            hover_kept: Default::default(),
            bribe: None,
            map: None,
            jail: Vec::new(),
            gov_wait: None,
            module_seen: 0,
            no_quest: false,
            gov_lock: false,
            war_lock: false,
            shift_alt: false,
            alt: false,
            typed: None,
            ctrl: false,
            station: super::station::TalkView::default(),
            talk_snaps: Vec::new(),
            star_bg: None,
            film_on: false,
            at_station: false,
            station_name: String::new(),
            station_pilot: None,
            station_ship: None,
            station_ship_wait: false,
            limits: Default::default(),
            ship_by_script: false,
            large: None,
            card: None,
            card_key: None,
            ship_card_key: None,
            ship_card_shown: None,
            ship_card_goods: None,
            ship_pending: 0,
            ship_fresh: false,
            ship_refit: false,
            scan_at: 0,
            usability_sent: None,
            hold_sent: Vec::new(),
            my_ship: 0,
            hangar_me_no_scan: false,
            party_ach: mv_proto::AchView::default(),
            custom_hint: None,
            custom_on: false,
            custom_obj: None,
            custom_asked: None,
            gal_open: false,
            gal_mode: None,
            gal_ask: None,
            gal_info_hide: None,
            gal_preview: None,
            card_form: None,
            player: String::new(),
            stars: vec![],
            out: vec![],
            script_out: vec![],
            msgs: vec![],
            messages: vec![],
            storage_any: false,
            hud_msgs: None,
            msgs_rebuilt: false,
            msg_read: std::collections::BTreeSet::new(),
            msg_sounds: vec![],
            msgs_seen: false,
            msg_del: None,
            msg_del_ident: 0,
            station_preloaded: false,
            cities: Default::default(),
            msg_del_queue: vec![],
            msg_now: 0,
            msg_slide_t: 0,
            hud_slide_t: 0,
            film: None,
            weapon_p: 0.0,
            weapon_t: 0,
            weapon_shown: None,
            panel_p: 1.0,
            panel_t: 0,
            panel_shown: None,
            turn_shown: None,
            script_turn: false,
            turn_held: false,
            takeoff_held: false,
            panel_last: 0,
            radar_geom: None,
            radar_shown: None,
            radar_g: None,
            under: None,
            now: 0,
            space: false,
            space_script: false,
            system_reenter: false,
            space_view: false,
            galaxy: None,
            ui_over: Default::default(),
            resume_gov: false,
            gal_sel: None,
            gal_start: None,
            gal_route: Vec::new(),
            gal_route_mode: false,
            gal_sign: Default::default(),
            gal_tex: None,
            gal_fog: None,
            gal_fog_tex: None,
            gal_links: Vec::new(),
            gal_icon_h: Vec::new(),
            gal_links_key: None,
            gal_shown: None,
            gal_hud: None,
            gal_scale: None,
            talk_form: None,
            talk_radar: None,
            talk_shown: None,
            talk_answered: false,
            talk_gate: Default::default(),
            deal: None,
            talk_open_ms: 0,
            talk_anim_ms: None,
            talk_back: None,
            talk_origin: (0, 0),
            talk_wait_move: false,
            talk_hover: None,
            talk_card: None,
            talk_now_ms: 0,
            space_card: None,
            quest_form: None,
            quest_shown: None,
            quest_mouse: (-1, -1),
            quest_bars: Default::default(),
            landed_on: None,
            docked_at: None,
            debt_no_access: false,
            star_card_form: None,
            planet_card_form: None,
            std_card_form: None,
            item_card_form: None,
            chat_card_form: None,
            ship_trade: None,
            trade_partner: Default::default(),
            trade_refusals: None,
            scan: None,
            tv: super::info::Television::default(),
            info_top: 0,
            info_find: false,
            search: super::info_search::Search::default(),
            info_line: 15,
            info_content: 0,
            search_content: 0,
            info_sb: super::textscroll::Sb::default(),
            talk_sb: super::textscroll::Sb::default(),
            add_info_sb: super::textscroll::Sb::default(),
            ans_sb: super::textscroll::Sb::default(),
            noted: None,
            ui_rng: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64)
                | 1,
            snd: Default::default(),
            hud_snd: None,
            snd_section: 0,
            snd_out: Vec::new(),
            snd_overlay: (false, false),
            ship_trans: false,
            ship_trans_was: false,
            ship_trans_use: false,
            ship_visit: 0,
            goods_accepted: Default::default(),
            over_arcade: false,
            gal_info: None,
            gal_info_shown: None,
            gal_view: (vec![], None, vec![], false),
            radar_tex: [None, None],
            film_radar_at: None,
            film_radar_geom: None,
        }
    }

    /// Тексты сообщений-заданий: по одному на задание игрока.
    fn rebuild_quest_texts(&mut self) {
        let names = &self.stars;
        let star = |id: u32| {
            names
                .iter()
                .find(|s| s.0 == id)
                .map(|s| s.1.clone())
                .unwrap_or_default()
        };
        let res = &self.res;
        let date = |d: i32| super::space_hud::date(res, d.max(0) as u32);
        let lang = |k: &str| build::lang(&res.cfg, k);
        let c = gov::Ctx {
            player: &self.player,
            rank: self.pilot.rank,
            day: self.day as i32,
            star: &star,
            date: &date,
            lang: &lang,
        };
        // Сообщения — как прислал сервер: у сообщения задания (`ZP_<планета>_<номер>`) мир сам обновляет текст каждые
        // сутки, с жёлтыми подстановками и цветной строкой состояния. Задания без сообщения — своим
        // сообщением вида 3 в конце, текстом журнала с жёлтым вместо синего.
        let quest = |q: &mv_proto::QuestInfo| {
            gov::journal(std::slice::from_ref(q), &c)
                .replace("<color=0,50,200>", "<color=255,240,100>")
        };
        let key = |q: &mv_proto::QuestInfo| format!("ZP_{}_{}", q.planet, q.number);
        let read = &self.msg_read;
        let mut out: Vec<super::messages::Msg> = self
            .messages
            .iter()
            .map(|m| super::messages::Msg {
                key: m.key.clone(),
                kind: super::messages::ether_to_player(m, self.my_ship),
                read: m.read || read.contains(&(m.key.clone(), m.text.clone(), m.kind)),
                text: m.text.clone(),
                pic: m.pic.clone(),
            })
            .collect();
        for q in &self.quests {
            if !out.iter().any(|m| m.key == key(q)) {
                out.push(super::messages::Msg {
                    key: key(q),
                    kind: 3,
                    text: quest(q),
                    read: true,
                    pic: String::new(),
                });
            }
        }
        self.msgs = out;
    }

    /// Правая кнопка над значком сообщения — удалить, кроме видов 3 и 9: анимация, команда
    /// серверу — в её конце; пока идёт другое удаление — в очередь. `hud` — панель космоса.
    fn message_right(&mut self, hud: bool) -> Option<Vec<UiCmd>> {
        let f = if hud {
            self.hud.as_ref()
        } else {
            self.form.as_ref()
        }?;
        let (idx, _) = super::messages::under(f)?;
        let m = self.msgs.get(idx)?;
        let (kind, key, text) = (m.kind, m.key.clone(), m.text.clone());
        if super::messages::deletable(kind) {
            if self.msg_del.is_none() {
                self.msg_del_start(hud, idx);
            } else if !self
                .msg_del_queue
                .iter()
                .any(|(k, t)| *k == key && *t == text)
            {
                self.msg_del_queue.push((key, text));
            }
        }
        Some(vec![])
    }

    /// Начать удаление сообщения `idx`: звук `Sound.DelMsg`, анимация на полосе.
    fn msg_del_start(&mut self, hud: bool, idx: usize) {
        let f = if hud {
            self.hud.as_mut()
        } else {
            self.form.as_mut()
        };
        let Some(f) = f else { return };
        if let Some(d) = super::messages::start_delete(f, &self.msgs, idx, self.msg_now) {
            self.msg_del_ident = self
                .messages
                .get(idx)
                .filter(|m| m.key == d.key)
                .map_or(0, msg_ident);
            self.msg_del = Some((hud, d));
            self.msg_sounds.push("Sound.DelMsg");
        }
    }

    /// Кадр удаления: кадр `MsgDel` и сдвиг соседей; в конце цикла — команда серверу, сообщение убрано из
    /// списка, полоса построена заново, следующее из очереди. Экран, на котором удаление начато, закрылся — конец сразу,
    /// очередь идёт на нынешнем.
    fn msg_del_tick(&mut self, hud: bool, now: u64) {
        self.msg_now = now;
        let Some((h, d)) = self.msg_del.as_ref() else {
            return;
        };
        if *h != hud {
            // Экран корабля в космосе: под ним рисуется и нижняя панель системы.
            let shown = if *h { self.space } else { self.form.is_some() };
            if shown {
                return;
            }
            self.hud_msgs = None;
        } else {
            let f = if hud {
                self.hud.as_mut()
            } else {
                self.form.as_mut()
            };
            if f.is_some_and(|f| !super::messages::step_delete(f, d, now)) {
                return;
            }
        }
        let Some((_, d)) = self.msg_del.take() else {
            return;
        };
        let ident = self.msg_del_ident;
        // Место — по отпечатку в нынешнем списке (он мог смениться за время анимации), иначе прежнее.
        let idx = self
            .messages
            .iter()
            .position(|m| ident != 0 && m.key == d.key && msg_ident(m) == ident)
            .unwrap_or(d.idx);
        self.out.push(UiCmd::DeleteMessage {
            index: idx,
            key: d.key.clone(),
            ident,
        });
        self.msgs_rebuilt = true;
        // Сообщения полосы идут в порядке сейва, задания без сообщения — в конце.
        if self.messages.get(idx).is_some_and(|m| m.key == d.key) {
            self.messages.remove(idx);
        }
        self.rebuild_quest_texts();
        let f = if hud {
            self.hud.as_mut()
        } else {
            self.form.as_mut()
        };
        if let Some(f) = f {
            super::messages::fill(f, &self.msgs);
        }
        if hud {
            self.hud_msgs = Some(self.msgs.len());
        }
        while self.msg_del.is_none() && !self.msg_del_queue.is_empty() {
            let (key, text) = self.msg_del_queue.remove(0);
            if let Some(idx) = self
                .msgs
                .iter()
                .position(|m| m.key == key && m.text == text)
            {
                self.msg_del_start(hud, idx);
            }
        }
    }

    /// Правая кнопка на панели космоса: коды элементов, удаление сообщения.
    pub fn hud_right_click(&mut self) -> Vec<UiCmd> {
        self.ui_code_right(true);
        self.message_right(true).unwrap_or_default()
    }

    /// Правая кнопка открыла разговор с кораблём карты: раздача оборвана, а вся панель космоса ближе
    /// карты — её коды после первых `from` снимаются.
    pub fn hud_right_cut(&mut self, from: usize) {
        if let Some(f) = self.hud.as_mut() {
            f.cut_right(from, 0);
        }
    }

    /// Сколько событий кода уже ждёт у панели космоса.
    pub fn hud_coded(&self) -> usize {
        self.hud.as_ref().map_or(0, |f| f.code_ev.len())
    }

    /// Правая кнопка на значке напарника: коды элементов; открылся разговор (`talk`) — значок обрывает раздачу.
    pub fn hud_right_partner(&mut self, id: u32, talk: bool) {
        if let Some(f) = self.hud.as_mut() {
            let icon = format!("MvPartner{id}");
            let stop = f.nodes.iter().rposition(|n| talk && n.name == icon);
            f.code_right(stop);
        }
    }

    /// Кадр нижней панели экрана системы поверх сцены.
    pub fn hud_draw(&mut self, gfx: &mut Gfx, now_ms: u64, info: &HudInfo) -> Vec<Draw> {
        self.res.take_loaded(gfx);
        let (w, h) = gfx.size();
        let size = ((w as i32).max(1024), (h as i32).max(600));
        if self.hud.as_ref().is_none_or(|f| f.size != size) {
            self.radar_shown = None;
            self.hud = super::space_hud::build_hud(&self.res, size);
            self.preload_galaxy(size);
            self.preload_station(size);
            self.hud_msgs = None;
            self.weapon_shown = None;
            self.panel_shown = None;
            self.turn_shown = None;
        }
        self.order_cities(size);
        if let Some(f) = self.hud.as_mut() {
            self.fps.show(f, super::settings::live().show_fps);
        }
        // Фоновые звуки экрана системы: группа `Sound.FormSpace0…6` формы `ML.StarMap`.
        if self.hud_snd.is_none() {
            self.hud_snd = Some(super::form_sound::FormSound::load(
                &self.res.cfg.main,
                "StarMap",
            ));
        }
        if let Some(h) = self.hud_snd.as_mut().filter(|_| !info.under) {
            let keys = h.tick(now_ms, 0, &mut self.ui_rng);
            self.snd_out.extend(keys);
        }
        // Полоса сообщений: тексты — при смене сообщений, заданий или дня, значки — при смене набора.
        if info.my_ship != self.my_ship
            || info.quests != self.quests.as_slice()
            || info.messages != self.messages.as_slice()
            || info.day != self.day
        {
            // Новый набор или сутки — перестройка полосы; «прочитано» от наведения — нет.
            self.msgs_rebuilt |= info.day != self.day
                || info.quests != self.quests.as_slice()
                || !same_messages(info.messages, &self.messages);
            self.quests = info.quests.to_vec();
            self.my_ship = info.my_ship;
            self.set_messages(info.messages);
            self.hud_msgs = None;
            self.day = info.day;
            self.player = info.player.to_string();
            self.stars = info.stars.iter().map(|s| (s.id, s.name.clone())).collect();
            self.rebuild_quest_texts();
        }
        let n = self.msgs.len();
        if self.hud_msgs != Some(n) && self.hud.is_some() {
            let texts = &self.msgs;
            if let Some(f) = self.hud.as_mut() {
                super::messages::fill(f, texts);
                // Полоса построена заново (пришёл новый список — хоть «прочитано» от наведения) — окно подсказки над
                // значком под мышью сразу обратно, не ждать движения мыши.
                super::messages::hover(f, texts, &mut self.res);
            }
            self.hud_msgs = Some(n);
        }
        if let Some(f) = self.hud.as_mut() {
            super::messages::blink(f, &self.msgs, now_ms);
        }
        self.msg_del_tick(true, now_ms);
        if self.turn_shown != Some(info.turn_held)
            && let Some(f) = self.hud.as_mut()
        {
            // Зажатая (зелёная) кнопка не выключается: повторное нажатие снимает готовность; щелчок по
            // ней не уходит в космос под ней.
            green_ready(&mut self.res, f, "PM_EndTurn", info.turn_held);
            self.turn_shown = Some(info.turn_held);
        }
        // Панель действий: вход на экран — доля сразу; дальше — выезд и отъезд шагами по 30 мс.
        if now_ms.saturating_sub(self.panel_last) > 200 {
            // Экран системы открыт заново — полоса сообщений тоже.
            self.msgs_rebuilt = true;
            self.panel_t = 0;
            self.panel_p = if info.panel_open { 1.0 } else { 0.0 };
            // Панель оружия при открытии экрана системы — сразу в своём положении, без анимации.
            self.weapon_t = 0;
            self.weapon_p = if info.weapons_open { 1.0 } else { 0.0 };
        }
        self.panel_last = now_ms;
        self.panel_p =
            super::space_hud::slide_step(self.panel_p, info.panel_open, &mut self.panel_t, now_ms);
        if self.panel_shown != Some(self.panel_p)
            && let Some(f) = self.hud.as_mut()
        {
            super::space_hud::panel_slide(f, self.panel_p);
            self.panel_shown = Some(self.panel_p);
        }
        // Панель оружия: выезд шагами по 30 мс, кнопки орудий по состоянию.
        self.weapon_p = super::space_hud::slide_step(
            self.weapon_p,
            info.weapons_open,
            &mut self.weapon_t,
            now_ms,
        );
        let want = (info.weapons.to_vec(), self.weapon_p, info.weapons_open);
        if self.weapon_shown.as_ref() != Some(&want)
            && let Some(f) = self.hud.as_mut()
        {
            super::space_hud::weapons(f, &want.0);
            super::space_hud::weapon_slide(f, want.1, want.2);
            self.weapon_shown = Some(want);
        }
        if info.radar.is_some() && self.radar_g.is_none() {
            self.radar_g = Some(super::radar::geom(&self.res));
        }
        if let (Some(r), Some(f), Some(g)) = (info.radar, self.hud.as_mut(), self.radar_g.as_ref())
        {
            // Рамка и значки уже стоят в форме. Наведение на кнопку
            // проверяем каждый раз, даже при той же картине радара.
            if !self
                .radar_shown
                .as_ref()
                .is_some_and(|(prev, size)| prev == r && *size == f.size)
            {
                if self
                    .radar_shown
                    .as_ref()
                    .is_none_or(|(prev, size)| prev.partners != r.partners || *size != f.size)
                {
                    let edge = (g.partner.0 + f.size.0 - 1024, g.partner.1);
                    super::radar::fill_partners(f, edge, &r.partners, |key| {
                        // Картинка грузится в фоне, а размер нужен сразу: панель заполняется один раз.
                        self.res.frame(key).map(|f| (f.2 as i32, f.3 as i32))
                    });
                }
                self.radar_shown = Some((r.clone(), f.size));
                self.radar_geom = Some(super::radar::fill(f, r, g));
                let (under, over) = super::radar::layers(r, g);
                for (slot, (name, im)) in [("MvRadarUnder", under), ("MvRadarOver", over)]
                    .into_iter()
                    .enumerate()
                {
                    let t = match self.radar_tex[slot] {
                        Some(t) => gfx.update(t, &im),
                        None => gfx.upload(&im),
                    };
                    self.radar_tex[slot] = Some(t);
                    f.set_buf(name, t, (im.w, im.h));
                }
            }
            super::radar::center_hover(f);
        }
        self.tape.update(now_ms, info.day, info.film);
        // Форма карты собирается заранее — смотреть, открыта ли карта, а не есть ли форма: иначе
        // строка подсказки панели космоса всегда пуста.
        let gal_hint = info.galaxy.then(|| self.galaxy_hint());
        let blink = self.panel_blink(now_ms);
        let Some(f) = self.hud.as_mut() else {
            return vec![];
        };
        if blink.is_none_or(|b| !b.money) {
            money_label(f, u64::from(info.money), info.debt);
        }
        f.set_text("PM_FreeSpace", &info.free.to_string());
        self.tape.apply(f, &self.res);
        panel_warnings(f, info.free, info.debt, blink);
        for (n, ok) in [("PS_Scaner", info.scan_ok), ("PS_Talk", info.talk_ok)] {
            if f.find(n).is_some_and(|id| f.nodes[id].btn.disable == ok) {
                f.set_disabled(n, !ok);
            }
        }
        let mods = if info.galaxy {
            String::new()
        } else {
            super::space_hud::mods_text(info.mods, &|k| build::lang(&self.res.cfg, k))
        };
        f.set_text("Mods", &mods);
        if f.find("Mods")
            .is_some_and(|id| f.nodes[id].active == mods.is_empty())
        {
            f.set_active("Mods", !mods.is_empty());
        }
        // Подсказка элемента под мышью; без неё — строка состояния клиента (ожидание игроков, отказы сервера).
        // Кнопка орудия `k`: «имя орудия (k)» — `Help.ButW<k>` с именем вместо общего слова.
        let hint = f.help_key().and_then(|k| {
            let k = k.trim().to_string();
            let named = k
                .strip_prefix("Help.ButW")
                .and_then(|d| d.parse::<usize>().ok())
                .and_then(|d| Some((d, info.weapons.get(d)?.name.clone()?)));
            match named {
                Some((d, name)) => Some(format!("{name} (<color=255,245,80>{}</color>)", d + 1)),
                None => f.help_text(&self.res.cfg),
            }
        });
        // Карта открыта — подсказка её кнопок (или ничего), а не элемента панели под ней.
        let hint = gal_hint.unwrap_or(hint);
        let help = hint.clone().unwrap_or_default();
        f.set_text("PM_Help", &help);
        f.set_active("PM_Help", !help.is_empty());
        // Подсказка — полоса сообщений уезжает вниз.
        super::messages::slide(f, hint.is_some(), &mut self.hud_slide_t, now_ms);
        // Крупная подсказка: 2 с от первого кадра.
        let large = match &mut self.large {
            Some((t, start)) => {
                let s0 = *start.get_or_insert(now_ms);
                super::space_hud::large_level(now_ms.saturating_sub(s0)).map(|l| (t.clone(), l))
            }
            None => None,
        };
        if large.is_none() {
            self.large = None;
        }
        super::space_hud::put_large(f, large.as_ref().map(|(t, l)| (t.as_str(), *l)));
        f.apply_ui_with(&self.ui_over, &mut self.res);
        let mut out = f.draw(&mut self.res, gfx, now_ms);
        out.extend(self.card_draw(gfx, now_ms, size));
        if self.card.is_none() {
            out.extend(self.space_card_draw(gfx, now_ms, size, info));
        }
        out
    }

    /// Название предмета (`shop::name`) — для ссылки в чате.
    pub fn item_name(&self, it: &mv_proto::ItemInfo) -> String {
        let res = &self.res;
        super::shop::name(it, &|k: &str| build::lang(&res.cfg, k))
    }

    /// Карточка предмета по ссылке в чате: окно `InfoItem` вида системы
    /// у слова-ссылки `obj` (x, y, ширина, высота) — на любом экране.
    pub fn chat_card_draw(
        &mut self,
        gfx: &mut Gfx,
        now_ms: u64,
        size: (i32, i32),
        it: &mv_proto::ItemInfo,
        obj: (i32, i32, i32, i32),
    ) -> Vec<Draw> {
        if self.chat_card_form.as_ref().is_none_or(|f| f.size != size) {
            self.chat_card_form = super::infoship::build_form_for(&self.res, size, "InfoItem");
        }
        let small = self.res.font("Font.2Small");
        let res = &self.res;
        let lang = |k: &str| build::lang(&res.cfg, k);
        let Some(f) = self.chat_card_form.as_mut() else {
            return vec![];
        };
        let measure = |t: &str, w: i32| match &small {
            Some(font) => (crate::forms::label::rows(font, t, w), font.line_height()),
            None => (0, 0),
        };
        let (window, w, h) =
            super::shop_form::fill_space_card(f, it, false, &lang, &|k| res.frame(k), &measure);
        let at = (obj.0 + obj.2 / 2, obj.1);
        let (x, y) = super::infoship::place(size, at, (obj.2, obj.3), (w, h));
        let pa = f
            .find(window)
            .and_then(|id| f.nodes[id].parent)
            .map_or((0, 0), |p| f.nodes[p].abs);
        f.move_to(window, x - pa.0, y - pa.1);
        f.set_active(window, true);
        f.relayout();
        match self.chat_card_form.as_ref() {
            Some(f) => f.draw(&mut self.res, gfx, now_ms),
            None => vec![],
        }
    }

    /// Ссылка в чат по Shift + левой — только по видимой карточке текущего экрана.
    pub fn shown_card(&self) -> Option<&mv_proto::ItemInfo> {
        if let Some(f) = &self.form {
            return ["PII", "InfoHull"]
                .iter()
                .any(|name| f.find(name).is_some_and(|id| f.shown(id)))
                .then_some(f.shown_card.as_deref())
                .flatten();
        }
        if let Some(SpaceCard::Item {
            far: false, info, ..
        }) = &self.space_card
            && let Some(it) = self.item_card_form.as_ref()?.shown_card.as_deref()
            && it.id == info.id
        {
            return Some(it);
        }
        None
    }

    pub fn hide_item_card(&mut self) {
        self.set_space_card(None);
        if let Some(f) = self.form.as_mut() {
            match self.screen.as_str() {
                "EquipmentShop" => self.shop.reset_hover(f),
                "Ship" | "Scaner" => self.ship.clear_card(f),
                "PlanetNO" => self.wild.hide_card(f),
                _ => {}
            }
        }
    }

    /// Карточка звезды или планеты под мышью в космосе; `None` — спрятать.
    pub fn set_space_card(&mut self, c: Option<SpaceCard>) {
        if !matches!(c, Some(SpaceCard::Item { far: false, .. }))
            && let Some(f) = self.item_card_form.as_mut()
        {
            f.shown_card = None;
        }
        self.space_card = c;
    }

    /// Окно звезды или карточка планеты (`InfoPlanet`) по третям экрана.
    fn space_card_draw(
        &mut self,
        gfx: &mut Gfx,
        now_ms: u64,
        size: (i32, i32),
        info: &HudInfo,
    ) -> Vec<Draw> {
        let Some(mut card) = self.space_card.clone() else {
            return vec![];
        };
        if let SpaceCard::Item {
            star,
            at,
            size: obj,
            info: it,
            far: true,
            ..
        } = &card
        {
            let (name, text, pic) = far_item_std(it, &|k| build::lang(&self.res.cfg, k));
            card = SpaceCard::Std {
                star: *star,
                at: *at,
                size: *obj,
                name,
                text,
                pic: pic.map(|k| (k, 0)),
            };
        }
        let (star_id, window) = match &card {
            SpaceCard::Star { star, .. } => (*star, "InfoStar"),
            SpaceCard::Planet {
                star, std: true, ..
            } => (*star, "InfoStd"),
            SpaceCard::Std { star, .. } => (*star, "InfoStd"),
            SpaceCard::Item { star, .. } => (*star, "InfoItem"),
            SpaceCard::Planet { star, .. } => (*star, "InfoPlanet"),
        };
        let morning = info.film_star.filter(|s| s.id == star_id);
        let Some(star) = morning.or_else(|| info.stars.iter().find(|s| s.id == star_id)) else {
            return vec![];
        };
        let slot = match window {
            "InfoStar" => &mut self.star_card_form,
            "InfoStd" => &mut self.std_card_form,
            "InfoItem" => &mut self.item_card_form,
            _ => &mut self.planet_card_form,
        };
        if slot.as_ref().is_none_or(|f| f.size != size) {
            *slot = super::infoship::build_form_for(&self.res, size, window);
        }
        let normal = self.res.font("Font.2Normal");
        let mini = self.res.font("Font.2Mini");
        let small = self.res.font("Font.2Small");
        let width = |font: &Option<std::sync::Arc<mv_media::aft::Font>>, s: &str| {
            font.as_ref().map_or(s.chars().count() as i32 * 6, |f| {
                mv_media::aft::layout(f, s).pen
            })
        };
        let res = &self.res;
        let lang = |k: &str| build::lang(&res.cfg, k);
        let form = match &card {
            SpaceCard::Star { at, film, .. } => {
                let Some(f) = self.star_card_form.as_mut() else {
                    return vec![];
                };
                let c = super::galaxy::InfoStarCtx {
                    lang: &lang,
                    normal_w: &|s| width(&normal, s),
                    mini_w: &|s| width(&mini, s),
                    planet_pic: &|g| info.planet_pics.get(g).copied(),
                    main: &|k| res.cfg.main.get(k).map(str::to_string),
                    place: &|c, wh| super::infoship::place(size, c, (300, 300), wh),
                    film: *film,
                };
                super::galaxy::info_star(f, Some((star, *at)), &c);
                &*f
            }
            SpaceCard::Planet {
                planet,
                at,
                size: obj,
                std: true,
                ..
            } => {
                let Some(f) = self.std_card_form.as_mut() else {
                    return vec![];
                };
                let Some(o) = star.objects.iter().find(|o| o.id == *planet) else {
                    return vec![];
                };
                let pic = info.planet_pics.get(&o.graph).copied();
                // Строки по переносу `Font.2Small` (без цветовых меток), как у карточки предмета.
                let measure = |t: &str, w: i32| match &small {
                    Some(font) => (crate::forms::label::rows(font, t, w), font.line_height()),
                    None => (0, 0),
                };
                let faction = star.faction_name.clone();
                super::infoship::fill_std_planet(
                    f,
                    o,
                    (&star.name, &faction),
                    pic,
                    &lang,
                    &measure,
                    &|wh| super::infoship::place(size, *at, *obj, wh),
                );
                &*f
            }
            SpaceCard::Std {
                at,
                size: obj,
                name,
                text,
                pic,
                ..
            } => {
                let Some(f) = self.std_card_form.as_mut() else {
                    return vec![];
                };
                let measure = |t: &str, w: i32| match &small {
                    Some(font) => (crate::forms::label::rows(font, t, w), font.line_height()),
                    None => (0, 0),
                };
                super::infoship::fill_std(f, name, text, None, &measure, &|wh| {
                    super::infoship::place(size, *at, *obj, wh)
                });
                if let (Some((key, k)), Some(id)) = (pic, f.find("InfoStdImage")) {
                    let p = &mut f.nodes[id].p;
                    p.insert("Image".into(), format!("GI,{key}"));
                    p.insert("MvFrame".into(), k.to_string());
                    p.insert("Stop".into(), "True".into());
                    p.insert("MvFit".into(), "43".into());
                    f.set_active("InfoStdImage", true);
                }
                &*f
            }
            SpaceCard::Item {
                at,
                size: obj,
                info,
                film,
                ..
            } => {
                let Some(f) = self.item_card_form.as_mut() else {
                    return vec![];
                };
                let measure = |t: &str, w: i32| match &small {
                    Some(font) => (crate::forms::label::rows(font, t, w), font.line_height()),
                    None => (0, 0),
                };
                let (window, w, h) = super::shop_form::fill_space_card(
                    f,
                    info,
                    *film,
                    &lang,
                    &|k| res.frame(k),
                    &measure,
                );
                let (x, y) = super::infoship::place(size, *at, *obj, (w, h));
                let pa = f
                    .find(window)
                    .and_then(|id| f.nodes[id].parent)
                    .map_or((0, 0), |p| f.nodes[p].abs);
                f.move_to(window, x - pa.0, y - pa.1);
                f.set_active(window, true);
                f.relayout();
                &*f
            }
            SpaceCard::Planet {
                planet,
                at,
                size: obj,
                ..
            } => {
                let Some(f) = self.planet_card_form.as_mut() else {
                    return vec![];
                };
                let Some(o) = star.objects.iter().find(|o| o.id == *planet) else {
                    return vec![];
                };
                let pic = info.planet_pics.get(&o.graph).copied();
                let small_w = |s: &str| width(&small, s);
                let normal_w = |s: &str| width(&normal, s);
                super::infoship::fill_planet(f, o, pic, &lang, (&small_w, &normal_w), &|wh| {
                    super::infoship::place(size, *at, *obj, wh)
                });
                &*f
            }
        };
        form.draw(&mut self.res, gfx, now_ms)
    }

    /// Карточка корабля поверх панели вида системы.
    fn card_draw(&mut self, gfx: &mut Gfx, now_ms: u64, size: (i32, i32)) -> Vec<Draw> {
        let Some((c, at, obj)) = self.card.clone() else {
            return vec![];
        };
        if self.card_form.as_ref().is_none_or(|f| f.size != size) {
            self.card_form = super::infoship::build_form(&self.res, size);
        }
        let (Some(small), Some(normal)) =
            (self.res.font("Font.2Small"), self.res.font("Font.2Normal"))
        else {
            return vec![];
        };
        let Some(f) = self.card_form.as_mut() else {
            return vec![];
        };
        let res = &self.res;
        let lang = |k: &str| build::lang(&res.cfg, k);
        let hangar = self.screen == "Hangar";
        super::infoship::fill(f, &c, &lang, (&small, &normal), &|s| {
            if hangar && !super::settings::live().dynamic_tips_pos {
                (10, 10)
            } else if hangar {
                hangar_card_place(size, at, obj, s)
            } else {
                super::infoship::place(size, at, obj, s)
            }
        });
        f.draw(&mut self.res, gfx, now_ms)
    }

    /// Мышь над панелью экрана системы; `true` — под мышью её кнопка (щелчок уйдёт панели, не в космос).
    pub fn hud_mouse_move(&mut self, x: i32, y: i32) -> bool {
        // Повтор плёнки: вместо нижней панели — пульт `ML.Film`.
        if let Some((f, s)) = self.film.as_mut() {
            f.mouse_move(x, y);
            // Бегунок дня тащат: запись под мышью — команда, если сменилась.
            if let Some(last) = self.film_drag
                && let Some(idx) = super::film::drag_idx(f, &self.res, x, s)
                && idx != last
            {
                self.film_drag = Some(idx);
                self.out.push(UiCmd::FilmTurn { idx });
            }
            return f.hover.is_some() || self.film_drag.is_some();
        }
        let texts = &self.msgs;
        let over = self.hud.as_mut().is_some_and(|f| {
            f.mouse_move(x, y);
            super::messages::hover(f, texts, &mut self.res);
            f.hover.is_some()
        });
        self.mark_read(true, (x, y));
        over
    }

    /// Заранее заказать фоны городов `Bm.City.<раса>[Pirate]` обитаемых планет звезды `(раса, владелец)`: при посадке
    /// экран планеты без секунды чёрного кадра. Владелец 7 — пиратская. Сам заказ — на кадре экрана
    /// системы ([`PlanetUi::order_cities`]): фон строится под размер экрана.
    pub fn preload_cities(&mut self, planets: &[(i32, i32)]) {
        let key = |&(race, owner): &(i32, i32)| match owner {
            7 => Some(format!("Bm.City.{}Pirate", race_name(race))),
            0..=4 => Some(format!("Bm.City.{}", race_name(race))),
            _ => None,
        };
        self.cities = (planets.iter().filter_map(key).collect(), None);
    }

    /// Заказать фоны городов под экран `size`; размер сменился — заново.
    fn order_cities(&mut self, size: (i32, i32)) {
        if self.cities.1.replace(size) != Some(size) {
            for key in &self.cities.0 {
                self.res.preload_key(size, key);
            }
        }
    }

    /// Заранее заказать картинки экрана станции (форма `RuinsTalk` и фоны всех видов станций): разговор после
    /// стыковки открывается без чёрного кадра.
    pub fn preload_station(&mut self, size: (i32, i32)) {
        if self.station_preloaded {
            return;
        }
        self.station_preloaded = true;
        let res = &self.res;
        if let Some(mut f) = build::build(&res.cfg, "RuinsTalk") {
            f.layout(size.0, size.1, &|k| res.frame(k));
            self.res.preload(&f);
        }
        for k in super::station::backdrop_keys() {
            self.res.preload_key(size, &k);
        }
    }

    /// Заранее собрать форму карты галактики и заказать её картинки.
    pub fn preload_galaxy(&mut self, size: (i32, i32)) {
        if self.galaxy.is_some() {
            return;
        }
        let res = &self.res;
        let f = build::build(&res.cfg, "Galaxy").map(|mut f| {
            f.layout(size.0, size.1, &|k| res.frame(k));
            f
        });
        if let Some(f) = &f {
            self.res.preload(f);
        }
        self.galaxy = f;
        self.gal_shown = None;
    }

    fn galaxy_start(
        &mut self,
        day: u32,
        me: Option<mv_proto::StarId>,
        order: Option<mv_proto::StarId>,
    ) {
        let start = (day, me, order);
        if self.gal_start != Some(start) {
            self.gal_start = Some(start);
            self.gal_sel = order.or(me);
            self.gal_route.clear();
            self.gal_shown = None;
        }
    }

    /// Кадр карты галактики: форма под размер окна; звёзды, своя звезда, дальность и режим — от игры.
    pub(crate) fn galaxy_stars_changed(&mut self) {
        self.gal_shown = None;
        self.gal_links_key = None;
    }

    pub fn galaxy_draw(&mut self, gfx: &mut Gfx, now_ms: u64, g: &GalaxyInfo) -> Vec<Draw> {
        let GalaxyInfo {
            stars,
            me,
            targets,
            jump,
            no_jump,
            jump_order,
            moving,
            jump_fuel,
            jump_engine,
            radar_map,
            consts,
            money,
            debt,
            free,
            day,
            planet_pics,
        } = *g;
        // Режимы 0 и 3: границы дальности нет — круг 1000, число расстояния белое, цель любая.
        let all: Vec<_> = match self.gal_mode {
            Some(0 | 3) => stars.iter().map(|s| s.id).collect(),
            _ => vec![],
        };
        let (targets, jump, jump_fuel, jump_engine) = match self.gal_mode {
            Some(0 | 3) => (&all[..], !no_jump, 1000.0, f32::INFINITY),
            Some(1) => (targets, false, jump_fuel, jump_engine),
            _ => (targets, jump && !no_jump, jump_fuel, jump_engine),
        };
        // Отпускание над полем прячет окно звезды через 50 мс.
        self.gal_info_hide = match self.gal_info_hide {
            Some(0) => Some(now_ms + 50),
            Some(t) if now_ms >= t => {
                self.gal_info = None;
                None
            }
            t => t,
        };
        self.res.take_loaded(gfx);
        let (w, h) = gfx.size();
        let size = ((w as i32).max(1024), (h as i32).max(600));
        if self.galaxy.as_ref().is_none_or(|f| f.size != size) {
            let res = &self.res;
            self.galaxy = build::build(&res.cfg, "Galaxy").map(|mut f| {
                f.layout(size.0, size.1, &|k| res.frame(k));
                f
            });
            self.gal_shown = None;
        }
        // Вернуть основу перед заполнением и наложить тексты мода после нижней панели.
        if let Some(f) = self.galaxy.as_mut() {
            f.lift_ui();
        }
        let preview = self.gal_preview.is_some();
        self.galaxy_start(
            day,
            me,
            jump_order.filter(|id| (jump || preview) && stars.iter().any(|s| s.id == *id)),
        );
        // Карта для превью открыта невидимо: событий входа и выхода у скриптов нет.
        if !self.gal_open && !preview {
            self.gal_open = true;
            self.script_out.push(UiCmd::Form {
                form: mv_proto::form::GALAXY_MAP,
                open: true,
            });
        }
        let same =
            self.gal_shown
                .as_ref()
                .is_some_and(|(ids, here, sel, reach, enabled, route)| {
                    *here == me
                        && *sel == self.gal_sel
                        && reach == targets
                        && *enabled == jump
                        && route == &self.gal_route
                        && ids.iter().copied().eq(stars.iter().map(|s| s.id))
                });
        // Полный снимок карты приходит при входе и при новой плёнке. Между
        // такими сообщениями не копируем имена и планеты всех звёзд каждый кадр.
        if self.gal_shown.is_none() {
            self.gal_view.0 = stars.to_vec();
        }
        self.gal_view.1 = me;
        if self.gal_view.2 != targets {
            self.gal_view.2 = targets.to_vec();
        }
        self.gal_view.3 = jump;
        // Середина анимации «я здесь» — для превью.
        let here_mid = preview
            .then(|| self.res.pic("Bm.PI.GNPo")?.sheet.as_ref().map(|s| s.n / 2))
            .flatten();
        if !same && let Some(f) = self.galaxy.as_mut() {
            let v = super::galaxy::View {
                stars,
                me,
                sel: self.gal_sel,
                targets,
                jump,
                jump_fuel,
                jump_engine,
                radar: radar_map,
                consts,
                route: &self.gal_route,
            };
            let res = &self.res;
            if self.gal_icon_h.is_empty() {
                self.gal_icon_h = super::galaxy::icon_heights(res);
            }
            super::galaxy::fill(f, &v, &self.gal_icon_h, &|k| build::lang(&res.cfg, k));
            if preview {
                super::galaxy::preview_fill(f, here_mid);
            }
            let sc = super::galaxy::Scale::of_map(consts, stars);
            self.gal_scale = Some(sc);
            // Туман: картинка один раз, вырезка — при смене видимости; пока картинки нет — без тумана.
            if self.gal_fog.is_none() {
                self.gal_fog = Some(res.rgba("Bm.FormGalaxy2.2img").unwrap_or(mv_media::Rgba {
                    w: 0,
                    h: 0,
                    px: vec![],
                }));
            }
            if let Some(fog) = self.gal_fog.as_ref()
                && !consts.is_empty()
            {
                let im = super::galaxy::fog_layer(fog, &v, &sc);
                let t = match self.gal_fog_tex {
                    Some(t) => gfx.update(t, &im),
                    None => gfx.upload(&im),
                };
                self.gal_fog_tex = Some(t);
                f.set_buf("HideBuf", t, (im.w, im.h));
            }
            // Связи звёзд: 12 слоёв фаз — заново только при смене видимых созвездий или звёзд.
            let links_key = (
                consts
                    .iter()
                    .filter(|c| c.visible)
                    .map(|c| c.id)
                    .collect::<Vec<_>>(),
                stars.len(),
            );
            if self.gal_links_key.as_ref() != Some(&links_key) {
                for k in 0..super::galaxy::LINK_PHASES {
                    let im = super::galaxy::links_layer(&v, &sc, k);
                    match self.gal_links.get(k) {
                        Some(&t) => self.gal_links[k] = gfx.update(t, &im),
                        None => self.gal_links.push(gfx.upload(&im)),
                    }
                }
                self.gal_links_key = Some(links_key);
            }
            let im = if preview {
                super::galaxy::radar_layer(&v, &sc)
            } else {
                super::galaxy::jump_layer(&v, &sc)
            };
            let t = match self.gal_tex {
                Some(t) => gfx.update(t, &im),
                None => gfx.upload(&im),
            };
            self.gal_tex = Some(t);
            f.set_buf("MvJumpBuf", t, (im.w, im.h));
            self.gal_shown = Some((
                stars.iter().map(|s| s.id).collect(),
                me,
                self.gal_sel,
                targets.to_vec(),
                jump,
                self.gal_route.clone(),
            ));
            self.gal_hud = None;
            self.gal_info_shown = None;
        }
        // Окно звезды: строки — при смене звезды, суток и готовых шаров планет.
        let info_key = (self.gal_info, planet_pics.len(), day);
        if self.gal_info_shown != Some(info_key)
            && let Some(f) = self.galaxy.as_mut()
        {
            let res = &mut self.res;
            let normal = res.font("Font.2Normal");
            let mini = res.font("Font.2Mini");
            let width = |font: &Option<std::sync::Arc<mv_media::aft::Font>>, s: &str| {
                font.as_ref().map_or(s.chars().count() as i32 * 6, |f| {
                    mv_media::aft::layout(f, s).pen
                })
            };
            let res = &self.res;
            let sc = self
                .gal_scale
                .unwrap_or_else(|| super::galaxy::Scale::of_map(consts, stars));
            let shown = self.gal_info.and_then(|id| {
                let s = stars.iter().find(|s| s.id == id)?;
                Some((s, super::galaxy::star_on_screen(f, stars, &sc, id)?))
            });
            let c = super::galaxy::InfoStarCtx {
                lang: &|k| build::lang(&res.cfg, k),
                normal_w: &|s| width(&normal, s),
                mini_w: &|s| width(&mini, s),
                planet_pic: &|g| planet_pics.get(g).copied(),
                main: &|k| res.cfg.main.get(k).map(str::to_string),
                place: &|c, wh| super::galaxy::info_star_place(c, wh, size),
                film: false,
            };
            super::galaxy::info_star(f, shown, &c);
            self.gal_info_shown = Some(info_key);
        }
        // Нижняя панель: деньги, место, дата; предупреждение места — при месте меньше 0.
        self.tape.update(now_ms, day, None);
        let blink = self.panel_blink(now_ms);
        let Some(f) = self.galaxy.as_mut() else {
            return vec![];
        };
        // «Бег» связей: слой фазы `Ф = 30 · (время / 100 мс)`.
        if let Some(&t) = self.gal_links.get(super::galaxy::link_phase(now_ms)) {
            f.set_buf("MvLinksBuf", t, super::galaxy::FIELD_SIZE);
        }
        let hud = (self.tape, money, debt, free);
        if self.gal_hud != Some(hud) || !f.ui_orig.is_empty() {
            money_label(f, u64::from(money), debt);
            f.set_text("PM_FreeSpace", &free.to_string());
            self.tape.apply(f, &self.res);
            self.gal_hud = Some(hud);
        }
        panel_warnings(f, free, debt, blink);
        // Табло «Прыжок в…» — таймер карты.
        // Кнопка доступна и для отказа по дальности. Табло учитывает дальность и скорость,
        // но скриптовый запрет выключает только кнопку и огоньки.
        let reachable =
            moving && self.gal_sel != me && self.gal_sel.is_some_and(|s| targets.contains(&s));
        let can = jump && reachable;
        let sign = match self.gal_mode {
            Some(0 | 1) => false,
            Some(3) => true,
            _ => g.jump && reachable,
        };
        super::galaxy::jump_sign(f, now_ms, &mut self.gal_sign, can, sign, || {
            let name = stars
                .iter()
                .find(|s| Some(s.id) == self.gal_sel)
                .map_or("", |s| s.name.as_str());
            build::lang(&self.res.cfg, "FormGalaxy.JumpTo")
                .unwrap_or_default()
                .replace("<br>", "\n")
                .replace("<Name>", name)
        });
        f.apply_ui_with(&self.ui_over, &mut self.res);
        f.draw(&mut self.res, gfx, now_ms)
    }

    /// Режим карты галактики, открываемой не кнопкой панели; закрытие карты его снимает.
    pub fn set_galaxy_mode(&mut self, mode: u8) {
        self.gal_mode = Some(mode);
        self.gal_shown = None;
    }

    /// Скрипт открыл карту галактики (`RunChildForm('Galaxy'[, вид])`, `FormChange('Galaxy')`): вид карты, один раз.
    pub fn take_galaxy_ask(&mut self) -> Option<u8> {
        self.gal_ask.take()
    }

    /// Карта галактики закрыта (выбор цели забывается).
    pub fn galaxy_close(&mut self) {
        self.gal_start = None;
        self.gal_sel = None;
        self.gal_mode = None;
        self.gal_ask = None;
        self.gal_info_hide = None;
        if std::mem::take(&mut self.gal_open) {
            self.script_out.push(UiCmd::Form {
                form: mv_proto::form::GALAXY_MAP,
                open: false,
            });
        }
        // Маршрут и его режим — тоже.
        self.gal_route.clear();
        self.gal_route_mode = false;
        if let Some(f) = self.galaxy.as_mut()
            && let Some(id) = f.find("ButCreate")
        {
            f.nodes[id].btn.down = false;
        }
        // При открытии карты табло — «закрыто».
        self.gal_sign = Default::default();
        self.gal_shown = None;
        self.gal_info = None;
    }

    /// Окно оклика ИИ поверх вида системы; `None` — окна нет.
    pub fn hail_draw(
        &mut self,
        gfx: &mut Gfx,
        now_ms: u64,
        v: Option<&super::talk::SpaceTalkView>,
        radar: Option<&super::radar::RadarView>,
    ) -> Vec<Draw> {
        let Some(v) = v else {
            self.talk_shown = None;
            self.talk_radar = None;
            self.talk_card = None;
            return vec![];
        };
        if self.talk_shown.is_none() {
            self.talk_open_ms = now_ms;
            self.hail_recenter(now_ms);
        }
        if let Some(since) = self.talk_back {
            if since.is_none() {
                self.talk_anim_ms = Some(now_ms);
            }
            let since = since.unwrap_or(now_ms);
            // Ответ сервера пришёл (или не придёт вовсе) — счёт 10 + 10 мс от этого кадра.
            let come = self.talk_answered || now_ms.saturating_sub(since) > TALK_BACK_WAIT_MS;
            self.talk_back = (!come).then_some(Some(since));
            self.talk_open_ms = now_ms.saturating_sub(super::talk::ENTRY_MS);
        }
        self.talk_now_ms = now_ms;
        self.res.take_loaded(gfx);
        let (w, h) = gfx.size();
        let size = ((w as i32).max(1024), (h as i32).max(600));
        if self.talk_form.as_ref().is_none_or(|f| f.size != size) {
            let res = &self.res;
            self.talk_form = build::build(&res.cfg, "Talk").map(|mut f| {
                f.layout(size.0, size.1, &|k| res.frame(k));
                if let Some(i) = f.find("PanelTalk") {
                    self.talk_origin = f.nodes[i].pos;
                }
                f
            });
            self.talk_shown = None;
        }
        // Изменения модов — поверх того, что
        // поставил код экрана: сняты до него и наложены перед рисованием.
        if let Some(f) = self.talk_form.as_mut() {
            f.lift_ui();
        }
        if self.hail_new(v) {
            self.hail_fill(v);
        }
        // Малый радар: буфер и масштаб — радара экрана системы, слои — те же
        // текстуры; прямоугольник — свой `MapPanel` окна (буфер по его центру, лишнее обрезается). Не в обычном
        // космосе — `MapPanel` и кнопки центра скрыты.
        if radar.is_some() && self.radar_g.is_none() {
            self.radar_g = Some(super::radar::geom(&self.res));
        }
        let mut geom = None;
        if let Some(f) = self.talk_form.as_mut() {
            if let Some(i) = f.find("PanelTalk") {
                let (x, y) = self.talk_origin;
                let dx = super::talk::entry_offset(
                    f.nodes[i].size.0,
                    now_ms.saturating_sub(self.talk_open_ms),
                );
                if f.nodes[i].pos != (x + dx, y) {
                    f.move_to("PanelTalk", x + dx, y);
                }
            }
            for n in ["MapPanel", "CenterShip", "CenterPlayer"] {
                f.set_active(n, radar.is_some());
            }
            if let (Some(r), Some(mp), Some(g)) = (radar, f.find("MapPanel"), self.radar_g.as_ref())
            {
                let m = super::radar::fill_panel(f, mp, r, g);
                let n = &f.nodes[mp];
                geom = Some((n.rect, n.abs, m));
                let side = g.buf as u32;
                for (slot, name) in [(0, "MvRadarUnder"), (1, "MvRadarOver")] {
                    if let Some(t) = self.radar_tex[slot] {
                        f.set_buf(name, t, (side, side));
                    }
                }
            }
        }
        self.talk_radar = geom;
        let Some(f) = self.talk_form.as_mut() else {
            return vec![];
        };
        super::talk::reveal(f, now_ms.saturating_sub(self.talk_open_ms));
        if let Some(start) = self.talk_anim_ms.take()
            && let Some(id) = f.find("CaptainA")
        {
            f.nodes[id].p.insert("MvStart".into(), start.to_string());
        }
        f.apply_ui_with(&self.ui_over, &mut self.res);
        f.draw(&mut self.res, gfx, now_ms)
    }

    /// Крестик окна разговора выключен — сервером или модом: `Esc` не действует тоже.
    pub fn hail_close_off(&self) -> bool {
        (self.talk_form.as_ref())
            .and_then(|f| Some(f.nodes[f.find("Close")?].btn.disable))
            .unwrap_or(false)
    }

    /// Реплика сервера ещё не поставлена: другая или пришла после ответа.
    fn hail_new(&self, v: &super::talk::SpaceTalkView) -> bool {
        self.talk_answered || self.talk_shown.as_ref() != Some(v)
    }

    /// Новая реплика в окне разговора: текст с начала, ответы сверху или на прежнем месте ([`super::talk::fill_dialog`]).
    fn hail_fill(&mut self, v: &super::talk::SpaceTalkView) {
        let font = self.res.font(super::settings::dialog_font());
        let title = v
            .portrait
            .starts_with("Bm.Captain.2Tranclucator")
            .then(|| self.res.font("Font.2Ranger"))
            .flatten();
        if let Some(f) = self.talk_form.as_mut() {
            let portrait =
                super::pilot::resolve_portrait(&v.portrait, |key| self.res.path(key).is_some());
            super::talk::fill_dialog(f, v, font.as_deref(), portrait);
            if let Some(title) = title.as_deref() {
                super::talk::drone_title(f, &v.ship, title);
            }
            f.relayout();
            // Прокрутка текста и ответов — тем же механизмом, что у станции.
            let res = &self.res;
            if let Some(font) = &font {
                super::textscroll::reset(f, font, &|k| res.frame(k));
                // Ссылки-значки — по раскладке после высоты текста.
                super::talk::links(f, font);
                f.relayout();
            }
            super::station::answers_bar(f, &|k| res.frame(k));
        }
        self.talk_answered = false;
        self.talk_shown = Some(v.clone());
    }

    /// Пришла следующая реплика разговора: ставится заново, даже если она слово в слово прежняя.
    /// Состояние обмена с другим игроком; `None` — обмена нет, окно закрыто.
    pub fn exchange_set(&mut self, d: Option<super::exchange::Data>) {
        match d {
            Some(d) => {
                self.talk_shown = None;
                self.talk_radar = None;
                self.exchange.get_or_insert_default().set(d);
            }
            None => self.exchange = None,
        }
    }

    pub fn exchange_open(&self) -> bool {
        self.exchange.is_some()
    }

    /// Окно обмена поверх затемнённого вида системы; у предмета под мышью — его карточка.
    pub fn exchange_draw(&mut self, gfx: &mut Gfx, now_ms: u64) -> Vec<Draw> {
        self.res.take_loaded(gfx);
        let cfg = self.res.cfg.clone();
        let Some(w) = self.exchange.as_mut() else {
            return vec![];
        };
        let mut out = w.draw(&mut self.res, gfx, now_ms, &|k| {
            cfg.main.get(k).map(str::to_string)
        });
        if let Some((it, at)) = w.card() {
            let (w, h) = gfx.size();
            let size = ((w as i32).max(1024), (h as i32).max(600));
            out.extend(self.chat_card_draw(gfx, now_ms, size, &it, at));
        }
        out
    }

    /// Клавиша окну обмена.
    pub fn exchange_key(&mut self, code: &str, text: &str) -> Option<HailClick> {
        let w = self.exchange.as_mut()?;
        w.key(code, text).map(HailClick::Exchange)
    }

    /// Экран товаров закрыт — снова разговор: окно сразу на месте, портрет с
    /// первого кадра, а текст и ответы выводятся заново — когда придёт реплика сервера.
    pub fn hail_return(&mut self) {
        self.talk_answered = false;
        self.talk_back = Some(None);
    }

    pub fn hail_next(&mut self) {
        self.talk_answered = true;
    }

    /// Разговор с кораблём кончился: сохранённая прокрутка ответов — только для его следующей реплики, другому разговору не достаётся.
    pub fn hail_end(&mut self) {
        self.talk_answered = false;
        self.talk_back = None;
        if let Some(f) = self.talk_form.as_mut() {
            super::station::snap_done(f);
        }
    }

    /// Повторное открытие над сдвинутой картой. Прокрутка и текст не меняются.
    pub fn hail_recenter(&mut self, now: u64) {
        self.talk_anim_ms = Some(now);
        self.talk_hover = None;
        self.talk_card = None;
        // При открытии подсказка гаснет. Смена камеры под неподвижной мышью
        // не считается наведением.
        self.talk_wait_move = true;
    }

    /// Последнее кольцо карты под окном доиграло: игра сама повторяет движение мыши.
    pub fn hail_rings_over(&mut self) {
        self.talk_wait_move = false;
    }

    /// Мышь над окном оклика: подсветка ответа; `false` — окна нет.
    pub fn hail_mouse_move(&mut self, x: i32, y: i32) -> bool {
        if let Some(w) = self.exchange.as_mut() {
            w.mouse_move(x, y);
            return true;
        }
        if self.talk_shown.is_none() {
            return false;
        }
        if !self.hail_busy() {
            self.talk_wait_move = false;
        }
        let Some(f) = self.talk_form.as_mut() else {
            return false;
        };
        f.mouse_move(x, y);
        super::station::hover(f);
        true
    }

    /// Нажатие при открытом окне оклика: `true` — окно открыто, событие его (в космос не уходит).
    pub fn hail_mouse_down(&mut self) -> bool {
        if let Some(w) = self.exchange.as_mut() {
            w.mouse_down();
            return true;
        }
        if self.talk_shown.is_none() {
            return false;
        }
        if let Some(f) = self.talk_form.as_mut() {
            f.mouse_down();
        }
        true
    }

    /// Точка над кнопкой камеры окна разговора (`CenterShip`, `CenterPlayer`): «к себе» лежит поверх угла малого радара
    /// и выигрывает у него.
    pub fn hail_button(&self, x: i32, y: i32) -> bool {
        self.talk_shown.is_some()
            && self.talk_form.as_ref().is_some_and(|f| {
                ["CenterShip", "CenterPlayer"].iter().any(|n| {
                    f.find(n)
                        .is_some_and(|id| f.nodes[id].active && f.nodes[id].rect.has(x, y))
                })
            })
    }

    /// Точка над окном разговора (панель, малый радар с рамкой, «к себе»): мышь — окну, а не карте под ним. Рамка —
    /// следующий за `MapPanel` брат.
    pub fn hail_hit(&self, x: i32, y: i32) -> bool {
        self.exchange.is_some()
            || self.talk_shown.is_some()
                && self.talk_form.as_ref().is_some_and(|f| {
                    let frame = f.find("MapPanel").and_then(|m| f.next_sibling(m));
                    f.nodes.iter().enumerate().any(|(id, n)| {
                        n.active
                            && (matches!(
                                n.name.as_str(),
                                "PanelTalk" | "MapPanel" | "CenterPlayer"
                            ) || Some(id) == frame)
                            && n.rect.has(x, y)
                    })
                })
    }

    pub fn hail_blocks_hover(&self, x: i32, y: i32) -> bool {
        self.talk_shown.is_none()
            || self.hail_busy()
            || self.talk_wait_move
            || self.talk_form.as_ref().is_some_and(|f| {
                f.nodes.iter().any(|n| {
                    n.active
                        && matches!(
                            n.name.as_str(),
                            "ImageBG" | "ImageBGB" | "CaptainI" | "CaptainA"
                        )
                        && n.rect.has(x, y)
                })
            })
    }

    pub fn hail_hint_ready(&mut self, key: Option<(u8, u32, u32, u32)>, now: u64) -> bool {
        let ready = self.hint_waited(key, now);
        if (ready || key.is_none()) && self.talk_card != key {
            self.talk_card = key;
            self.talk_anim_ms = Some(now);
            self.script_out.push(UiCmd::Form {
                form: mv_proto::form::TALK,
                open: true,
            });
        }
        ready
    }

    /// Карта под окном сдвигается: пара событий будет своя, погасшая подсказка второй не даёт.
    pub fn hail_card_drop(&mut self) {
        self.talk_card = None;
    }

    /// «В журнал» окна разговора: текст заметки; звук, кнопка недоступна до следующего текста.
    pub fn hail_note(&mut self) -> Option<String> {
        let t = super::talk::note_text(&self.talk_shown.as_ref()?.text)?;
        let f = self.talk_form.as_mut()?;
        f.set_disabled("UserMsgAdd", true);
        f.events.push(Event::Sound("Sound.UserMsgAdd".into()));
        Some(t)
    }

    fn hint_waited(&mut self, key: Option<(u8, u32, u32, u32)>, now: u64) -> bool {
        let Some(key) = key else {
            self.talk_hover = None;
            return false;
        };
        if let Some((old, start)) = self.talk_hover
            && key == old
        {
            return now.saturating_sub(start) >= 100;
        }
        self.talk_hover = Some((key, now));
        false
    }

    /// Мышь на малом радаре окна разговора — точка мира под ней.
    pub fn talk_radar_point(&self, x: i32, y: i32) -> Option<(f32, f32)> {
        self.talk_shown.as_ref()?;
        super::radar::world_at(self.talk_radar?, x, y)
    }

    pub fn hail_scroll(&mut self, down: bool, page: bool) {
        if let Some(f) = self.talk_form.as_mut() {
            super::station::answers_key(f, down, page, &|k| self.res.frame(k));
        }
    }

    /// Колесо над окном разговора: ответы, иначе текст по 3 строки — как у станции.
    pub fn hail_wheel(&mut self, lines: f32) -> bool {
        if let Some(w) = self.exchange.as_mut() {
            w.wheel(lines);
            return true;
        }
        if self.talk_shown.is_none() {
            return false;
        }
        let Some(f) = self.talk_form.as_mut() else {
            return false;
        };
        let res = &self.res;
        if super::station::answers_wheel(f, lines, &|k| res.frame(k)) {
            super::station::hover(f);
            return true;
        }
        let (line, _) = super::textscroll::steps(f);
        super::textscroll::by(f, (-lines * 3.0 * line as f32).round() as i32, &|k| {
            res.frame(k)
        });
        true
    }

    /// Окно оклика въезжает и выводит текст: мышь окна, клавиши `C` и `Esc` не
    /// действуют; прокрутка — действует.
    pub fn hail_busy(&self) -> bool {
        self.talk_shown.is_some() && self.talk_now_ms < self.talk_open_ms + TALK_IN_MS
    }

    /// Отпускание при открытом окне оклика: ответ под мышью, «закрыть», кнопки камеры `CenterShip` / `CenterPlayer`, иначе ничего; стрелки прокрутки текста и ответов — здесь же.
    pub fn hail_mouse_up(&mut self) -> Option<HailClick> {
        if let Some(w) = self.exchange.as_mut() {
            return w.mouse_up(&mut self.res).map(HailClick::Exchange);
        }
        self.talk_shown.as_ref()?;
        let busy = self.hail_busy();
        let f = self.talk_form.as_mut()?;
        let answer = super::station::answer_at(f);
        f.mouse_up();
        // Окно въезжает и выводит текст — кнопки, ссылки и ответы не действуют.
        if busy {
            f.events.retain(|e| matches!(e, Event::Sound(_)));
            return None;
        }
        let (mut close, mut center) = (false, None);
        f.events.retain(|e| match e {
            Event::Click(n) => {
                close |= n == "Close";
                match n.as_str() {
                    "CenterShip" => center = Some(HailClick::CenterShip),
                    "CenterPlayer" => center = Some(HailClick::CenterPlayer),
                    "UserMsgAdd" => center = Some(HailClick::Note),
                    _ => {
                        if let Some(t) = n
                            .strip_prefix(super::talk::LINK)
                            .and_then(|s| s.parse().ok())
                            .and_then(super::talk::link_target)
                        {
                            center = Some(HailClick::Link(t));
                        }
                    }
                }
                false
            }
            Event::Sound(_) => true,
        });
        let res = &self.res;
        if super::textscroll::click(f, &|k| res.frame(k)) {
            return None;
        }
        if super::station::answers_click(f, &|k| res.frame(k)) {
            super::station::hover(f);
            return None;
        }
        if let Some(id) = answer {
            let snap = (self.talk_shown.as_ref()).is_some_and(|v| v.snaps.contains(&id));
            super::station::answer_chosen(f, snap);
            return Some(HailClick::Answer(id));
        }
        if close {
            return Some(HailClick::Close);
        }
        center
    }

    /// Экран текстового квеста поверх всего; `None` — экрана нет.
    pub fn quest_draw(
        &mut self,
        gfx: &mut Gfx,
        now_ms: u64,
        q: Option<&mv_proto::QuestScreen>,
        name: &dyn Fn(mv_proto::PlayerId) -> String,
    ) -> Vec<Draw> {
        let Some(q) = q else {
            self.quest_shown = None;
            return vec![];
        };
        self.res.take_loaded(gfx);
        let (w, h) = gfx.size();
        let size = ((w as i32).max(1024), (h as i32).max(600));
        if self.quest_form.as_ref().is_none_or(|f| f.size != size) {
            let res = &self.res;
            self.quest_form = build::build(&res.cfg, "PlanetQuest").map(|mut f| {
                f.layout(size.0, size.1, &|k| res.frame(k));
                f
            });
            self.quest_shown = None;
        }
        if self.quest_shown.as_ref() != Some(q) {
            let font = self.res.font("Font.2Normal");
            let qfont = self.res.font(super::settings::quest_font());
            if let Some(f) = self.quest_form.as_mut() {
                super::pquest::fill(
                    f,
                    q,
                    name,
                    font.as_deref(),
                    qfont.as_deref(),
                    self.res.font("Font.2Fix").as_deref(),
                );
                super::pquest::prepare(f, &mut self.res);
                self.res.take_loaded(gfx);
            }
            self.quest_shown = Some(q.clone());
        }
        let Some(f) = self.quest_form.as_mut() else {
            return vec![];
        };
        super::pquest::bars_tick(f, &mut self.quest_bars, now_ms);
        super::pquest::button_help(f, &self.res.cfg);
        f.draw(&mut self.res, gfx, now_ms)
    }

    pub fn search_result(&mut self, outcome: u8, entries: Vec<mv_proto::SearchEntry>) {
        let sound = match outcome {
            mv_proto::SEARCH_FOUND => Some("Sound.Sell"),
            mv_proto::SEARCH_NOTHING => Some("Sound.NoMoney"),
            _ => None,
        };
        if !self.search.set_result(outcome, entries) || self.screen != "Info" || !self.info_find {
            return;
        }
        if let (Some(s), Some(f)) = (sound, self.form.as_mut()) {
            f.events.push(Event::Sound(s.into()));
        }
        if outcome == mv_proto::SEARCH_NO_MONEY {
            self.flash = Some(Flash {
                start: None,
                money: true,
                space: false,
                shown: None,
            });
        }
        if self.screen == "Info" && self.info_find {
            self.refill();
        }
    }

    /// Мышь над экраном квеста: подсветка ответа.
    pub fn quest_mouse_move(&mut self, x: i32, y: i32) {
        self.quest_mouse = (x, y);
        if let Some(f) = self.quest_form.as_mut() {
            f.mouse_move(x, y);
            super::pquest::hover(f);
        }
    }

    /// Нажатие на экране квеста: полосы текста и ответов (сдвиг сразу, повтор, бегунок) и кнопки оформления; прочее — на
    /// отпускание.
    pub fn quest_mouse_down(&mut self) {
        if let Some(f) = self.quest_form.as_mut()
            && !super::pquest::bars_down(f, &mut self.quest_bars)
        {
            super::pquest::style_down(f);
        }
    }

    /// Колесо на экране квеста; `lines` > 0 — вверх.
    pub fn quest_wheel(&mut self, lines: i32) {
        if let Some(f) = self.quest_form.as_mut() {
            super::pquest::wheel(f, lines);
        }
    }

    /// Отпускание на экране квеста: голос за ответ под мышью (серый — нет) или крестик `ButtonExit`;
    /// после нажатия полосы — ничего.
    pub fn quest_mouse_up(&mut self) -> Option<QuestUp> {
        let (mx, my) = self.quest_mouse;
        let bar = super::pquest::bars_up(&mut self.quest_bars);
        let f = self.quest_form.as_mut()?;
        if bar {
            f.mouse_up();
            f.events.clear();
            return None;
        }
        let exit = f.find("ButtonExit").is_some_and(|id| {
            let n = &f.nodes[id];
            n.active && n.rect.has(mx, my)
        });
        let id = super::pquest::answer_at(f);
        f.mouse_up();
        f.events.clear();
        if exit {
            return Some(QuestUp::Exit);
        }
        id.map(QuestUp::Vote)
    }

    /// Звезда окна `InfoStar` (для заказа шаров её планет).
    pub fn galaxy_info_star(&self) -> Option<mv_proto::StarId> {
        self.gal_info
    }

    /// Показать окно звезды без мыши (снимки без рук, `--map-star`).
    pub fn set_galaxy_info(&mut self, star: Option<mv_proto::StarId>) {
        self.gal_info = star;
    }

    fn galaxy_size_y(&self) -> f32 {
        build::lang(&self.res.cfg, "Constellations.GalaxySizeY")
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(100.)
    }

    /// Правая кнопка на карте: нажата на звезде — окно звезды, мимо звёзд — окно прячется сразу; отпущена над
    /// полем — прячется через 50 мс, за полем — остаётся.
    pub fn galaxy_right(&mut self, down: bool) {
        if !down {
            self.galaxy_release();
            return;
        }
        let Some(f) = self.galaxy.as_mut() else {
            return;
        };
        if self.gal_open {
            f.code_right(None);
        }
        let (x, y) = f.mouse;
        if let Some((px, py)) = super::galaxy::field_point(f, x, y) {
            let (stars, ..) = &self.gal_view;
            let sc = self
                .gal_scale
                .unwrap_or_else(|| super::galaxy::Scale::of(stars));
            self.galaxy_star_card(super::galaxy::hit(stars, &sc, px, py, self.galaxy_size_y()));
        }
    }

    /// Окно звезды при нажатии любой кнопки мыши — событие 51 игроку.
    fn galaxy_star_card(&mut self, star: Option<mv_proto::StarId>) {
        self.gal_info = star;
        self.gal_info_hide = None;
        if let Some(id) = star {
            self.script_out.push(UiCmd::Card {
                kind: mv_proto::form::CARD_STAR,
                id,
                ship: 0,
                place: 0,
            });
        }
    }

    /// Отпускание кнопки мыши над полем карты прячет окно звезды через 50 мс; захвата мыши нет — за полем оно
    /// остаётся.
    fn galaxy_release(&mut self) {
        let over = self
            .galaxy
            .as_ref()
            .is_some_and(|f| super::galaxy::field_point(f, f.mouse.0, f.mouse.1).is_some());
        if over && self.gal_info.is_some() {
            self.gal_info_hide = Some(0);
        }
    }

    pub fn galaxy_mouse_move(&mut self, x: i32, y: i32) {
        if let Some(f) = self.galaxy.as_mut() {
            f.mouse_move(x, y);
        }
        // Подсказки кнопок маршрута — в строке нижней панели (на планете — формы экрана, в космосе — панели системы).
        if !self.space {
            self.show_help();
        }
    }

    fn galaxy_hint(&self) -> Option<String> {
        let f = self.galaxy.as_ref()?;
        let id = f.hover?;
        let n = &f.nodes[id];
        if n.btn.disable {
            return None;
        }
        let key = match n.name.as_str() {
            "ButCreate" => "FormGalaxy.HelpButCreate",
            "ButUndo" => "FormGalaxy.HelpButUndo",
            "ButDel" => "FormGalaxy.HelpButDel",
            _ => return None,
        };
        build::lang(&self.res.cfg, key)
    }

    /// Точка звезды на открытой карте, пиксели окна (шаги без рук: щелчок по звезде).
    pub fn galaxy_star_point(&self, id: mv_proto::StarId) -> Option<(f32, f32)> {
        let f = self.galaxy.as_ref()?;
        let stars = &self.gal_view.0;
        let sc = self
            .gal_scale
            .unwrap_or_else(|| super::galaxy::Scale::of(stars));
        super::galaxy::star_on_screen(f, stars, &sc, id).map(|(x, y)| (x as f32, y as f32))
    }

    /// Нажатие на карте: на кнопке — кнопке; на поле — выбрать ближайшую звезду или сбросить на свою; с `Ctrl`,
    /// `Shift`, `Alt` (`route_key`) или в режиме маршрута при выбранной чужой цели — точка маршрута.
    pub fn galaxy_mouse_down(&mut self, route_key: bool, alt: bool) -> Option<mv_proto::StarId> {
        let f = self.galaxy.as_mut()?;
        if f.hover.is_some() {
            f.mouse_down();
            return None;
        }
        let (x, y) = f.mouse;
        if let Some((px, py)) = super::galaxy::field_point(f, x, y) {
            let (stars, me, ..) = &self.gal_view;
            let sc = self
                .gal_scale
                .unwrap_or_else(|| super::galaxy::Scale::of(stars));
            let star = super::galaxy::hit(stars, &sc, px, py, self.galaxy_size_y());
            // Окно звезды на время удержания. Точки маршрута не участвуют в двойном щелчке.
            let picked = star.or(*me);
            let route = (route_key || self.gal_route_mode)
                && super::galaxy::route_click(&mut self.gal_route, self.gal_sel, *me, star);
            self.galaxy_star_card(if route && alt { None } else { star });
            if route {
                return None;
            }
            self.gal_sel = picked;
            self.gal_route.clear();
            if !route_key && !self.gal_route_mode {
                return star;
            }
        }
        None
    }

    /// Отпускание на карте: «прыжок» — к выбранной звезде, «закрыть» — карта закрывается.
    pub fn galaxy_mouse_up(&mut self) -> Vec<UiCmd> {
        self.galaxy_release();
        let Some(f) = self.galaxy.as_mut() else {
            return vec![];
        };
        let coded = f.code_ev.len();
        f.mouse_up();
        // Щелчки — здесь, звуки остаются форме: их забирает [`PlanetUi::take_sounds`].
        let mut clicks = Vec::new();
        f.events.retain(|e| match e {
            Event::Click(n) => {
                clicks.push(n.clone());
                false
            }
            Event::Sound(_) => true,
        });
        // Отпускание вне окна карты: не на непрозрачной точке `ImagePanel` и не в
        // рамках `HideBuf`, `ButExit`, `ButJump`, `PM_PanelMsg` — карта закрывается (при настройке `ClickAutoCloseForm`).
        let outside = clicks.is_empty() && super::settings::live().click_close && {
            let (x, y) = f.mouse;
            let on_panel = f.find("ImagePanel").is_some_and(|id| f.opaque_at(id, x, y));
            let in_part = ["HideBuf", "ButExit", "ButJump", "PM_PanelMsg"]
                .iter()
                .any(|p| {
                    f.find(p)
                        .is_some_and(|id| f.nodes[id].active && f.nodes[id].clip.has(x, y))
                });
            !on_panel && !in_part
        };
        if outside {
            return vec![UiCmd::CloseMap];
        }
        let out = self.galaxy_clicks(clicks);
        // Отказ «не хватает дальности» обрывает раздачу: кода `ButJump` нет.
        if out
            .iter()
            .any(|c| matches!(c, UiCmd::Jump { close: false, .. }))
            && let Some(f) = self.galaxy.as_mut()
        {
            f.cut_press(coded);
        }
        out
    }

    /// Дела кнопок карты галактики: щелчок мыши и `ButtonClick` кода мода.
    fn galaxy_clicks(&mut self, clicks: Vec<String>) -> Vec<UiCmd> {
        let mut out = Vec::new();
        for n in clicks {
            match n.as_str() {
                "ButJump" => out.extend(self.galaxy_jump()),
                "ButExit" => out.push(UiCmd::CloseMap),
                // Маршрут: режим, последняя точка, очистить.
                "ButCreate" => self.gal_route_mode = !self.gal_route_mode,
                "ButUndo" => {
                    self.gal_route.pop();
                }
                "ButDel" => self.gal_route.clear(),
                _ => {}
            }
        }
        // В режиме маршрута `ButCreate` стоит нажатой [не проверено].
        if let Some(f) = self.galaxy.as_mut()
            && let Some(id) = f.find("ButCreate")
        {
            f.nodes[id].btn.down = self.gal_route_mode;
        }
        out
    }

    /// Прыжок к выбранной звезде (`ButJump`, `Enter`, `J`): только в режиме 2 и в дальности.
    /// Звезда, выбранная на карте галактики (дыра флагмана: любая, без проверки прыжка).
    pub fn galaxy_selected(&self) -> Option<mv_proto::StarId> {
        self.gal_sel
    }

    pub fn galaxy_jump(&mut self) -> Vec<UiCmd> {
        let (stars, me, targets, jump) = &self.gal_view;
        let v = super::galaxy::View {
            stars,
            me: *me,
            sel: self.gal_sel,
            targets,
            jump: *jump,
            jump_fuel: 0.0,
            jump_engine: 0.0,
            consts: &[],
            route: &[],
            radar: 0.0,
        };
        if let Some(star) = super::galaxy::can_jump(&v) {
            return vec![match self.gal_mode {
                Some(0) => UiCmd::MapTeleport(star),
                Some(3) => UiCmd::MapHole,
                _ => UiCmd::Jump { star, close: true },
            }];
        }
        // Цель вне дальности прыжка: окно-ошибка `FormGalaxy.NeedFuelOrEngine` с именем звезды и кнопкой «отмена», карта
        // остаётся.
        let Some(sel) = self.gal_sel.filter(|_| super::galaxy::jump_enabled(&v)) else {
            return vec![];
        };
        if let Some(t) = build::lang(&self.res.cfg, "FormGalaxy.NeedFuelOrEngine") {
            let name = stars
                .iter()
                .find(|s| s.id == sel)
                .map_or(String::new(), |s| s.name.clone());
            let text = t.replace("<Star>", &format!("<color=255,240,100>{name}</color>"));
            let size = self.galaxy.as_ref().map_or(self.menu_size, |f| f.size);
            self.quick = MsgBox::open(&mut self.res, size, &text, Icon::Error, false, false)
                .map(|m| (m, QuickAction::Notice));
        }
        // Приказ должен дойти до мира даже при отказе по дальности.
        vec![UiCmd::Jump {
            star: sel,
            close: false,
        }]
    }

    pub fn hud_mouse_down(&mut self) -> bool {
        // Повтор плёнки: кнопки пульта; ползунок дня — запись под мышью (команда — через `take_out`).
        if let Some((f, s)) = self.film.as_mut() {
            if f.hover.is_some() {
                f.mouse_down();
                // «К своему кораблю» слушает «вниз».
                if f.press_clicks().iter().any(|n| n == "CenterShip") {
                    self.out.push(UiCmd::FilmCenter);
                }
                return true;
            }
            if let Some(idx) = super::film::bar_click(f, &self.res, f.mouse, s) {
                self.out.push(UiCmd::FilmTurn { idx });
                // С дорожки бегунок тащится до отпускания.
                self.film_drag = super::film::on_track(f, &self.res, f.mouse).then_some(idx);
                return true;
            }
            return f
                .find("PanelFilm")
                .is_some_and(|id| f.nodes[id].rect.has(f.mouse.0, f.mouse.1));
        }
        let res = &mut self.res;
        self.hud.as_mut().is_some_and(|f| {
            // Ответ скрипта может открыть поверх кнопки другую, пока курсор стоит
            // на месте. Выбираем верхнюю по текущему дереву.
            crate::forms::input::quiet(|| f.mouse_move(f.mouse.0, f.mouse.1));
            let on = f.hover.is_some();
            if on {
                f.mouse_down();
            }
            // Рамка радара не перехватывает щелчок по карте, кнопки сохраняют приоритет.
            on || (self
                .radar_geom
                .and_then(|at| super::radar::world_at(at, f.mouse.0, f.mouse.1))
                .is_none()
                && f.covers(res, f.mouse.0, f.mouse.1))
        })
    }

    /// Мышь на панели экрана системы или на пульте повтора: карта под ней правой кнопкой не трогается.
    pub fn hud_covers(&mut self) -> bool {
        if let Some((f, _)) = self.film.as_ref() {
            return f.hover.is_some()
                || f.find("PanelFilm")
                    .is_some_and(|id| f.nodes[id].rect.has(f.mouse.0, f.mouse.1));
        }
        let res = &mut self.res;
        self.hud
            .as_ref()
            .is_some_and(|f| f.hover.is_some() || f.covers(res, f.mouse.0, f.mouse.1))
    }

    /// Отпускание над панелью экрана системы: конец хода, карта; звуки кнопок — в [`PlanetUi::take_sounds`].
    pub fn hud_mouse_up(&mut self) -> Vec<UiCmd> {
        self.film_drag = None;
        if let Some((f, _)) = self.film.as_mut() {
            f.mouse_up();
            let mut out = Vec::new();
            f.events.retain(|e| match e {
                Event::Click(n) => {
                    match n.as_str() {
                        "PF_Play" => out.push(UiCmd::FilmPlay),
                        "PF_Stop" => out.push(UiCmd::FilmPause),
                        "PF_Exit" => out.push(UiCmd::FilmExit),
                        "CenterShip" => out.push(UiCmd::FilmCenter),
                        _ => {}
                    }
                    false
                }
                Event::Sound(_) => true,
            });
            return out;
        }
        let Some(f) = self.hud.as_mut() else {
            return vec![];
        };
        f.mouse_up();
        let mut out = Vec::new();
        f.events.retain(|e| match e {
            Event::Click(n) => {
                match n.as_str() {
                    "PM_EndTurn" => out.push(UiCmd::Ready),
                    "PM_Gal" => out.push(UiCmd::Map),
                    "PM_Quest" => out.push(UiCmd::Rating),
                    "PM_Logo" => out.push(UiCmd::GameMenu),
                    "PM_Ship" => out.push(UiCmd::ShipSpace),
                    "PS_Talk" => out.push(UiCmd::TalkMode),
                    "PS_Scaner" => out.push(UiCmd::ScanMode),
                    "PS_Film" => out.push(UiCmd::Film),
                    m if m.starts_with("MvPartner") => {
                        if let Ok(id) = m["MvPartner".len()..].parse() {
                            out.push(UiCmd::Partner(id));
                        }
                    }
                    "PS_WA" => out.push(UiCmd::WeaponsAll),
                    "PS_Show" | "PS_Hide" => out.push(UiCmd::WeaponsPanel),
                    // Значок сообщения: номера полосы до конца списка — те же, что в списке.
                    m if m.starts_with("MvMsg") => {
                        if let Ok(index) = m[5..].parse::<usize>()
                            && index < self.messages.len()
                        {
                            out.push(UiCmd::MessageGo { index });
                        }
                    }
                    w if w.starts_with("PS_W") && w.len() == 5 => {
                        if let Ok(k) = w[4..].parse::<u8>() {
                            out.push(UiCmd::WeaponButton { k });
                        }
                    }
                    _ => {}
                }
                false
            }
            Event::Sound(_) => true,
        });
        out
    }

    pub fn is_open(&self) -> bool {
        self.form.is_some()
    }

    pub fn set_space_news(&mut self, news: Vec<mv_proto::NewsInfo>) {
        self.news = news;
        if self.screen == "Info" {
            self.refill();
        }
    }

    /// Экран, открытый кодом мода поверх вида системы (под ним рисуется космос).
    pub fn space_script(&self) -> bool {
        self.space_script && self.form.is_some()
    }

    /// Повтор плёнки: форма `Film`; размер — по окну при первом кадре.
    pub fn film_open(&mut self) {
        self.film_radar_at = None;
        self.film_radar_geom = None;
        let size = self.hud.as_ref().map_or((1280, 720), |f| f.size);
        self.film = super::film::open(&self.res, size).map(|f| {
            let s = super::film::State {
                idx: 0,
                count: 0,
                date: String::new(),
                playing: false,
            };
            (f, s)
        });
    }

    pub fn film_close(&mut self) {
        self.film = None;
    }

    pub fn film_shown(&self) -> bool {
        self.film.is_some()
    }

    /// Пульт повтора: номер и число записей, день записи, идёт ли воспроизведение.
    pub fn film_set(&mut self, idx: usize, count: usize, day: u32, playing: bool) {
        let date = super::space_hud::date(&self.res, day);
        if let Some((f, s)) = self.film.as_mut() {
            let new = super::film::State {
                idx,
                count,
                date,
                playing,
            };
            if *s != new {
                super::film::set(f, &self.res, &new);
                if s.idx != new.idx {
                    self.film_radar_at = None;
                }
                *s = new;
            }
        }
    }

    /// Кадр пульта повтора поверх сцены; окно сменило размер — форма заново с тем же пультом. Радар — по точкам
    /// записи, той же сборкой, что у панели космоса.
    /// `step` — сутки и кадр записи: радар повтора собирается заново раз в 16 кадров, при смене
    /// суток, перемотке назад и после смены размера окна.
    pub fn film_draw(
        &mut self,
        gfx: &mut Gfx,
        now_ms: u64,
        radar: Option<&super::radar::RadarView>,
        step: Option<(u32, u32)>,
    ) -> Vec<Draw> {
        self.res.take_loaded(gfx);
        let (w, h) = gfx.size();
        let size = ((w as i32).max(1024), (h as i32).max(600));
        if self.film.as_ref().is_some_and(|(f, _)| f.size != size)
            && let Some((_, s)) = self.film.take()
            && let Some(mut f) = super::film::open(&self.res, size)
        {
            super::film::set(&mut f, &self.res, &s);
            self.film = Some((f, s));
            self.film_radar_at = None;
        }
        if radar.is_some() && self.radar_g.is_none() {
            self.radar_g = Some(super::radar::geom(&self.res));
        }
        let redraw = film_radar_due(self.film_radar_at, step);
        if redraw
            && let (Some(r), Some((f, _)), Some(g)) =
                (radar, self.film.as_mut(), self.radar_g.as_ref())
        {
            self.film_radar_at = step;
            // Форма плёнки переиспользует обе текстуры радара.
            self.radar_shown = None;
            // Рамка и «к кораблю» сборки радара ложатся поверх таких же картинок формы (панель радара закрыла бы
            // их); щелчок принимает кнопка `CenterShip` формы. Места — по `ML.StarMap`.
            self.film_radar_geom = Some(super::radar::fill(f, r, g));
            let (under, over) = super::radar::layers(r, g);
            for (slot, (name, im)) in [("MvRadarUnder", under), ("MvRadarOver", over)]
                .into_iter()
                .enumerate()
            {
                let t = match self.radar_tex[slot] {
                    Some(t) => gfx.update(t, &im),
                    None => gfx.upload(&im),
                };
                self.radar_tex[slot] = Some(t);
                f.set_buf(name, t, (im.w, im.h));
            }
        }
        match self.film.as_mut() {
            Some((f, _)) => {
                self.fps.show(f, super::settings::live().show_fps);
                f.draw(&mut self.res, gfx, now_ms)
            }
            None => vec![],
        }
    }

    /// Меню игры поверх экрана `size`.
    pub fn game_menu_open(&mut self, size: (i32, i32)) {
        self.menu_size = size;
        self.game_menu = super::game_menu::GameMenu::open(&mut self.res, size);
    }

    /// Меню игры или окно сохранения открыто (ввод — им).
    /// Открыть бортовой журнал на странице прошлого раза; `reception` — приём «телевизора».
    pub fn journal_open(&mut self, size: (i32, i32), reception: bool) {
        let seed = u64::from(self.ui_rand(u32::MAX));
        self.journal =
            super::journal::Journal::open(&mut self.res, size, self.journal_page, reception, seed);
        let notes = self.messages.iter().map(|m| m.text.clone()).collect();
        if let Some(j) = self.journal.as_mut() {
            j.set_notes(notes);
            j.pending = std::mem::take(&mut self.journal_pending);
            j.retry(&mut self.res);
            j.set_day(self.day);
        }
    }

    pub fn journal_shown(&self) -> bool {
        self.journal.is_some()
    }

    pub fn journal_set(&mut self, v: mv_proto::JournalView) {
        if let Some(j) = self.journal.as_mut() {
            j.set_view(&mut self.res, v);
        }
    }

    pub fn journal_rejected(&mut self, adding: bool) {
        if let Some(j) = self.journal.as_mut() {
            j.pending.rejected(adding);
            j.retry(&mut self.res);
        } else {
            self.journal_pending.rejected(adding);
        }
    }

    /// Ответ на правку журнала прежнего мира. Непринятая запись возвращается в поле; принятая ушла вместе с миром, а её
    /// `JournalPart` мог не дойти.
    pub fn journal_old(&mut self, adding: bool, ok: bool) {
        if ok {
            let pending = match self.journal.as_mut() {
                Some(j) => &mut j.pending,
                None => &mut self.journal_pending,
            };
            pending.confirm(adding, !adding);
        } else {
            self.journal_rejected(adding);
        }
    }

    /// Правка журнала от сервера; `false` — записей вышло не столько, сколько у него.
    pub fn journal_part(
        &mut self,
        add: Option<(i32, String)>,
        delete: Option<u32>,
        len: usize,
    ) -> bool {
        let Some(j) = self.journal.as_mut() else {
            self.journal_pending
                .confirm(add.is_some(), delete.is_some());
            return true;
        };
        j.change(&mut self.res, add, delete);
        j.records() == len
    }

    /// Окно журнала поверх экрана и пути его звуков.
    pub fn journal_draw(&mut self, gfx: &mut Gfx, now: u64) -> (Vec<Draw>, Vec<String>) {
        self.res.take_loaded(gfx);
        let Some(j) = self.journal.as_mut() else {
            return (vec![], vec![]);
        };
        j.form.apply_ui_with(&self.ui_over, &mut self.res);
        let out = j.draw(&mut self.res, gfx, now);
        let keys = j.take_sounds();
        let sounds = keys.iter().filter_map(|k| self.res.path(k)).collect();
        (out, sounds)
    }

    /// Итог окна журнала: «закрыть» — окно снято, страница запомнена; прочее — игре.
    fn journal_out(&mut self, out: Vec<super::journal::Out>) -> Vec<super::journal::Out> {
        if out.contains(&super::journal::Out::Close)
            && let Some(j) = self.journal.take()
        {
            self.journal_page = j.page();
            self.journal_pending = j.pending;
        }
        out
    }

    pub fn journal_mouse_move(&mut self, x: i32, y: i32) {
        if let Some(j) = self.journal.as_mut() {
            j.mouse_move(x, y);
        }
    }

    pub fn journal_mouse_down(&mut self) {
        if let Some(j) = self.journal.as_mut() {
            j.mouse_down();
        }
    }

    pub fn journal_mouse_up(&mut self) -> Vec<super::journal::Out> {
        let out = match self.journal.as_mut() {
            Some(j) => j.mouse_up(&mut self.res),
            None => vec![],
        };
        self.journal_out(out)
    }

    pub fn journal_wheel(&mut self, lines: i32) {
        if let Some(j) = self.journal.as_mut() {
            j.wheel(lines);
        }
    }

    pub fn journal_key(&mut self, code: &str, text: &str, ctrl: bool) -> Vec<super::journal::Out> {
        let out = match self.journal.as_mut() {
            Some(j) => j.key(&mut self.res, code, text, ctrl),
            None => vec![],
        };
        self.journal_out(out)
    }

    /// Открыть рейтинг рейнджеров; `me` — свой корабль; таблицу строит ответ сервера.
    pub fn rating_open(&mut self, size: (i32, i32), me: mv_proto::ShipId) {
        self.rating = super::rating::Rating::open(&mut self.res, size, me);
        if let Some(r) = self.rating.as_mut() {
            r.set_day(self.day);
        }
    }

    pub fn rating_shown(&self) -> bool {
        self.rating.is_some()
    }

    /// Корабль, чей портрет раскрытой строки рейтинга надо показать серверу ([`super::rating::Rating::face_wanted`]).
    pub fn rating_face_wanted(&mut self) -> Option<mv_proto::ShipId> {
        self.rating.as_mut()?.face_wanted()
    }

    /// Рейтинг от сервера (протокол 47).
    pub fn rating_set(&mut self, v: mv_proto::RatingView) {
        if let Some(r) = self.rating.as_mut() {
            r.set_view(&mut self.res, v);
        }
    }

    /// Окно рейтинга поверх экрана и пути его звуков.
    pub fn rating_draw(&mut self, gfx: &mut Gfx, now: u64) -> (Vec<Draw>, Vec<String>) {
        self.res.take_loaded(gfx);
        let Some(r) = self.rating.as_mut() else {
            return (vec![], vec![]);
        };
        r.start_faces(&mut self.res, now, &mut self.ui_rng);
        r.form.apply_ui_with(&self.ui_over, &mut self.res);
        let out = r.draw(&mut self.res, gfx, now);
        let keys = r.take_sounds();
        let sounds = keys.iter().filter_map(|k| self.res.path(k)).collect();
        (out, sounds)
    }

    /// Итог окна рейтинга: «закрыть» — окно снято.
    fn rating_out(&mut self, out: Vec<super::rating::Out>) -> bool {
        let closed = out.contains(&super::rating::Out::Close);
        if closed {
            self.rating = None;
        }
        closed
    }

    pub fn rating_mouse_move(&mut self, x: i32, y: i32) {
        if let Some(r) = self.rating.as_mut() {
            r.mouse_move(&mut self.res, x, y);
        }
    }

    pub fn rating_mouse_down(&mut self) {
        if let Some(r) = self.rating.as_mut() {
            r.mouse_down(&mut self.res);
        }
    }

    /// Отпускание; `true` — окно закрылось.
    pub fn rating_mouse_up(&mut self) -> bool {
        let out = match self.rating.as_mut() {
            Some(r) => r.mouse_up(&mut self.res),
            None => vec![],
        };
        self.rating_out(out)
    }

    pub fn rating_wheel(&mut self, lines: i32) {
        if let Some(r) = self.rating.as_mut() {
            r.wheel(&mut self.res, lines);
        }
    }

    /// Клавиша; `true` — окно закрылось.
    pub fn rating_key(&mut self, code: &str) -> bool {
        let out = match self.rating.as_mut() {
            Some(r) => r.key(&mut self.res, code),
            None => vec![],
        };
        self.rating_out(out)
    }

    pub fn game_menu_shown(&self) -> bool {
        self.script_win.is_some()
            || self.script_video.is_some()
            || self.game_menu.is_some()
            || self.save_win.is_some()
            || self.save_ask.is_some()
            || self.quick.is_some()
            || self.sub_win.is_some()
            || self.intro.is_some()
            || self.game_end.is_some()
            || self.jump_takes_input()
            || self.game_load.is_some()
            || self.space_load.is_some()
    }

    pub fn shade_under(&self) -> Option<f32> {
        if self.save_win.is_some() {
            Some(self.save_shade)
        } else if self.game_menu.is_some() {
            Some(0.5)
        } else {
            None
        }
    }

    /// Окно сохранения поверх игры на экране `size`; `new` — строка «новое
    /// сохранение». Размер — свой у каждого открытия: F2 открывает окно без меню игры.
    pub fn save_open(&mut self, size: (i32, i32), new: super::save_load::NewRow) {
        self.menu_size = size;
        let Some(mut f) = build::build(&self.res.cfg, "SaveManager") else {
            return;
        };
        let r = &self.res;
        f.layout(self.menu_size.0, self.menu_size.1, &|k| r.frame(k));
        super::save_load::center(&mut f);
        f.set_active("PanelLoad", false);
        f.set_active("BGBuf", false);
        let s = super::save_load::SaveLoad::open_save(&mut f, &self.res, new);
        self.save_win = Some((f, s));
        self.shade_opened();
    }

    /// Затемнение под открытым окном сохранения или загрузки ([`Self::shade_under`]): из меню игры — ¼, иначе ½.
    fn shade_opened(&mut self) {
        self.save_shade = if std::mem::take(&mut self.menu_saved) {
            0.75
        } else {
            0.5
        };
    }

    /// Снимок экрана партии — превью строки «новое сохранение» открытого окна сохранения.
    pub fn save_new_preview(&mut self, im: mv_media::Rgba) {
        if let Some((f, s)) = self.save_win.as_mut() {
            s.set_new_preview(f, im);
        }
    }

    /// Кусок карты галактики — нижняя ячейка строки «новое сохранение» открытого окна сохранения.
    pub fn save_new_map(&mut self, im: mv_media::Rgba) {
        if let Some((_, s)) = self.save_win.as_mut() {
            s.set_new_map(im);
        }
    }

    pub fn hide_bottom_panel(&mut self) {
        if let Some(f) = self.form.as_mut()
            && let Some(id) = f.find("PanelMain")
        {
            f.nodes[id].active = false;
        }
    }

    pub fn bottom_panel_draw(&mut self, gfx: &mut Gfx, now_ms: u64, space: bool) -> Vec<Draw> {
        let Some(f) = (if space {
            self.hud.as_ref()
        } else {
            self.form.as_ref()
        }) else {
            return vec![];
        };
        f.draw_named("PanelMain", &mut self.res, gfx, now_ms)
    }

    /// Съёмка превью сохранения: `true` — следующие [`Self::galaxy_draw`] рисуют карту, открытую
    /// невидимо: рамки, пути, значка цели, окна звезды и круга дальности нет, цель — звезда приказа «прыжок», число
    /// расстояния — белым, круг радара — по обычному условию, «я здесь» — на середине анимации; `false` — всё как было
    /// до съёмки. Событий карты скриптам нет.
    pub fn galaxy_preview(&mut self, on: bool) {
        if on == self.gal_preview.is_some() {
            return;
        }
        if on {
            self.gal_preview = Some(Box::new(GalBefore {
                open: self.gal_open,
                sel: self.gal_sel.take(),
                start: self.gal_start.take(),
                route: std::mem::take(&mut self.gal_route),
                info: self.gal_info.take(),
                sign: std::mem::take(&mut self.gal_sign),
                mode: self.gal_mode.take(),
                hide: self.gal_info_hide.take(),
            }));
        } else if let Some(b) = self.gal_preview.take() {
            self.gal_open = b.open;
            self.gal_sel = b.sel;
            self.gal_start = b.start;
            self.gal_route = b.route;
            self.gal_info = b.info;
            self.gal_sign = b.sign;
            self.gal_mode = b.mode;
            self.gal_info_hide = b.hide;
        }
        self.gal_shown = None;
        self.gal_info_shown = None;
        if let Some(f) = self.galaxy.as_mut().filter(|_| !on) {
            f.set_active("ImagePanel", true);
            if let Some(id) = f.find("PathCurPos") {
                f.nodes[id].p.remove("MvFrame");
            }
            f.relayout();
        }
    }

    /// Вырезка превью карты: `w × h` в масштабе 1:1 с центром на своей звезде, сдвинутая внутрь
    /// поля карты `Map`; по последней отрисовке карты ([`Self::galaxy_draw`]). `None` — карты или своей звезды нет.
    pub fn galaxy_piece_rect(&self, w: i32, h: i32) -> Option<(i32, i32)> {
        let f = self.galaxy.as_ref()?;
        let sc = self.gal_scale?;
        let (stars, me, _, _) = &self.gal_view;
        let (cx, cy) = super::galaxy::star_on_screen(f, stars, &sc, (*me)?)?;
        let r = f.nodes[f.find("Map")?].rect;
        Some(piece_origin((cx, cy), (r.x, r.y, r.w, r.h), (w, h)))
    }

    /// Быстрая загрузка: слот 1 — `QuickSave` (`F8`), 2 и 3 — `QuickSave2`, `QuickSave3` (`F7`,
    /// `F6`). Файл есть — вопрос, «да» — загрузка; нет — сообщение или ничего ([`quick_text`]).
    pub fn quick_load(&mut self, size: (i32, i32), slot: u8) {
        let stem = if slot <= 1 {
            "QuickSave".to_string()
        } else {
            format!("QuickSave{slot}")
        };
        let path = super::save_load::save_dir()
            .map(|d| d.join(format!("{stem}.{}", mv_server::savegame::EXT)))
            .filter(|p| p.exists());
        self.quick_slot(size, slot, path);
    }

    fn quick_slot(&mut self, size: (i32, i32), slot: u8, path: Option<std::path::PathBuf>) {
        let extra = super::settings::live().quick_slots;
        let Some(key) = quick_text(path.is_some(), slot, extra) else {
            return;
        };
        let t = build::lang_as_is(&self.res.cfg, &format!("FormSaveManager.{key}"))
            .replace("<Num>", &format!("<color=255,240,100>{slot}</color>"));
        let (icon, target) = match path {
            Some(p) => {
                let pilot = mv_server::savegame::peek(&p)
                    .map(|h| h.pilot)
                    .unwrap_or_default();
                (Icon::Question, QuickAction::Load(p, pilot))
            }
            // Нет файла — значок «информация» и синяя «лампа», не ошибка.
            None => (Icon::Info, QuickAction::Notice),
        };
        self.menu_size = size;
        let two = matches!(target, QuickAction::Load(..));
        self.quick = MsgBox::open(&mut self.res, size, &t, icon, two, !two).map(|m| (m, target));
    }

    /// Торговля с кораблём в космосе на экране: нижней панели нет — и кнопке чата лежать не на
    /// чем.
    pub fn space_trade_shown(&self) -> bool {
        self.ship_trade.is_some() && self.screen == "GoodsShop" && self.form.is_some()
    }

    /// Клиентская функция скрипта: итог строкой; ошибка —
    /// [`mv_proto::SCRIPT_UI_ERROR`] и текст исключения. Имена экранов — имена описаний `ML` клиента (`Galaxy`,
    /// `RuinsTalk`, …), вид системы без экрана — пустая строка. Путь элемента — имена через точку от корня экрана.
    ///
    /// `RunChildForm` и `OpenCustomForm` ждут закрытия экрана: открытый экран забирает игра ([`Self::take_child_open`])
    /// и ставит ожидание ([`Self::child_wait`]); ответ — когда экран перестал быть верхним.
    ///
    /// Код закрытия: обычный выход экрана (`Esc` — возврат на экран под ним) — 1; закрылся экран под ним
    /// (взлёт, уход с планеты) — у `RunChildForm` 0, у `OpenCustomForm` 255. Код описаний форм модов (`OnPressCode`,
    /// `OnKey`, `CodeBeforeRun`, `CodeAfterRun`) исполняет сервер (протокол 139, `own_form.rs`); здесь — только путь
    /// клиентских функций без сервера. `FormChange()` — смена исполняется сразу, запрошенного экрана нет, пустая строка.
    /// Запросы элемента: `IsFocused` — у поля с кареткой экрана; `CursorPos` — место
    /// каретки поля (0…длина, с записью); `CurFrame` — позиция в последовательности анимации `.gai` (запись ставит её,
    /// анимация идёт дальше); `Rescale(v[, 'GI'])` — картинка `v` в графический буфер, по размеру элемента с пропорциями.
    pub fn script_ui_query(&mut self, size: (i32, i32), func: &str, args: &[String]) -> String {
        let err = |t: String| format!("{}{t}", mv_proto::SCRIPT_UI_ERROR);
        let arg = |i: usize| args.get(i).map_or("", |s| s.as_str());
        let top = self.top_screen();
        match func {
            // На экране системы без окон — `'StarMap'`, не пусто.
            "CurrentForm" => self.query_screen(),
            "FormCurShip" => self.cur_ship().unwrap_or(0).to_string(),
            "FormChange" | "RunChildForm" | "OpenCustomForm" => {
                let name = arg(0);
                if name.is_empty() {
                    return String::new();
                }
                // `StarMap` — сам экран космоса: в космосе это возврат к виду системы (экран поверх него закрыть),
                // формы планеты для него нет (код ExpInfoCenter: `RunChildForm('Info'); FormChange('StarMap');`).
                if name == "StarMap" {
                    if self.space && top == "Ship" {
                        // Экран корабля в космосе закрывается к карте системы.
                        self.close();
                        self.out.push(UiCmd::CloseShip);
                    } else if self.space_script {
                        self.close();
                        self.system_reenter = true;
                    } else {
                        self.reenter_system();
                    }
                    return if func == "FormChange" {
                        String::new()
                    } else {
                        "0".into()
                    };
                }
                // Экран корабля над экраном места: тот не закрывается, код ждёт закрытия экрана корабля; чужой
                // корабль `x` сервер уже прислал (`MeView::station_ship`).
                if func == "FormChange" && name == "Ship" && !self.space && !self.space_view {
                    if self.screen != "Ship" {
                        self.open_ship(size);
                    }
                    if self.screen == "Ship" {
                        self.ship_by_script = true;
                        self.child_open = Some(ChildForm {
                            name: "Ship".into(),
                            parent: String::new(),
                            custom: false,
                            silent: true,
                        });
                    }
                    return String::new();
                }
                // Карта галактики: вид — вторым аргументом `RunChildForm`, без него 0 «телепорт».
                if name == "Galaxy" && func != "OpenCustomForm" {
                    let mode = match func {
                        "RunChildForm" => arg(1).trim().parse().unwrap_or(0),
                        _ => 0,
                    };
                    if top == "Galaxy" {
                        self.galaxy_close();
                    }
                    self.set_galaxy_mode(mode);
                    self.gal_ask = Some(mode);
                    self.gal_open = true;
                    self.script_out.push(UiCmd::Form {
                        form: mv_proto::form::GALAXY_MAP,
                        open: true,
                    });
                    if func == "FormChange" {
                        return String::new();
                    }
                    self.child_open = Some(ChildForm {
                        name: name.to_string(),
                        parent: top,
                        custom: false,
                        silent: false,
                    });
                    return "0".into();
                }
                // Вид системы под экраном: формы нет и карта не открыта (на планете форма есть всегда).
                let over_space = top.is_empty() && self.form.is_none() && self.space_view;
                if build::build(&self.res.cfg, name).is_none() {
                    return if func == "OpenCustomForm" {
                        "0".into()
                    } else {
                        err(format!("Error.Script {func} - ML not found"))
                    };
                }
                // Флаги — до открытия: заполнение экрана (фон инфоцентра) уже знает, что под ним космос.
                if over_space {
                    self.space = true;
                    self.space_script = true;
                }
                self.open_over(name, size, func == "OpenCustomForm");
                if over_space && self.form.is_none() {
                    self.space = false;
                    self.space_script = false;
                }
                if func == "FormChange" {
                    String::new()
                } else {
                    self.child_open = Some(ChildForm {
                        name: name.to_string(),
                        parent: top,
                        custom: func == "OpenCustomForm",
                        silent: false,
                    });
                    "0".into()
                }
            }
            "ButtonClick"
                if self.space_view
                    && (arg(0) == "StarMap" || arg(0).is_empty() && top.is_empty()) =>
            {
                self.closed_form("StarMap", size);
                let Some(node) = self
                    .closed_forms
                    .get("StarMap")
                    .and_then(|f| dotted(f, arg(1)).map(|id| &f.nodes[id]))
                else {
                    return err("Error.Script ButtonClick - Object not found".into());
                };
                if node.kind != crate::forms::Kind::Button {
                    return err("Error.Script ButtonClick - Object not a button".into());
                }
                let cmd = match node.name.as_str() {
                    "PM_EndTurn" => (self.turn_shown != Some(true)).then_some(UiCmd::Ready),
                    "CenterShip" => Some(UiCmd::FilmCenter),
                    "PM_Gal" => Some(UiCmd::Map),
                    "PM_Quest" => Some(UiCmd::Rating),
                    "PM_Logo" => Some(UiCmd::GameMenu),
                    "PM_Ship" => Some(UiCmd::ShipSpace),
                    "PS_Talk" => Some(UiCmd::TalkMode),
                    "PS_Scaner" => Some(UiCmd::ScanMode),
                    "PS_Film" => Some(UiCmd::Film),
                    "PS_WA" => Some(UiCmd::WeaponsAll),
                    "PS_Show" | "PS_Hide" => Some(UiCmd::WeaponsPanel),
                    w @ ("PS_W0" | "PS_W1" | "PS_W2" | "PS_W3" | "PS_W4") => {
                        let k = w.as_bytes()[4] - b'0';
                        Some(UiCmd::WeaponButton { k })
                    }
                    // Прочие кнопки экрана дела здесь не имеют, но код дальше идёт.
                    _ => None,
                };
                self.out.extend(cmd);
                String::new()
            }
            "ButtonClick" | "UICheckElement" => {
                let form_name = if !arg(0).is_empty() {
                    arg(0).to_string()
                } else if top.is_empty() && self.space_view {
                    "StarMap".to_string()
                } else {
                    top.clone()
                };
                let map = form_name == "Galaxy" && self.galaxy.is_some();
                let open = form_name == self.screen && self.form.is_some();
                let closed_ship =
                    form_name == "Ship" && func == "UICheckElement" && self.ship_closed.is_some();
                // Экран не обязан быть открыт: годится любой штатный. Экран под верхним и
                // панель экрана системы отвечают сами, раскладка из данных — у остальных.
                let closed = !(map || open || closed_ship);
                let under =
                    closed && (self.under.as_ref()).is_some_and(|(f, _)| f.screen == form_name);
                let hud = closed
                    && !under
                    && form_name == "StarMap"
                    && (self.space_view || self.space)
                    && (self.hud.as_ref()).is_some_and(|f| dotted(f, arg(1)).is_some());
                if closed && !under && !hud {
                    self.closed_form(&form_name, size);
                }
                let form = if map {
                    self.galaxy.as_mut()
                } else if open {
                    self.form.as_mut()
                } else if closed_ship {
                    self.ship_closed.as_mut()
                } else if under {
                    self.under.as_mut().map(|(f, _)| f)
                } else if hud {
                    self.hud.as_mut()
                } else {
                    self.closed_forms.get_mut(&form_name)
                };
                let Some(f) = form else {
                    return err(format!("Error.Script {func} - ML not found"));
                };
                let path = arg(1);
                let Some(id) = dotted(f, path) else {
                    return if func == "ButtonClick" {
                        err("Error.Script ButtonClick - Object not found".into())
                    } else {
                        err(format!(
                            "Error.Script UICheckElement - cant find {path} ({form_name})"
                        ))
                    };
                };
                let is_button = f.nodes[id].kind == crate::forms::Kind::Button;
                if func == "ButtonClick" {
                    if !is_button {
                        return err("Error.Script ButtonClick - Object not a button".into());
                    }
                    let n = f.nodes[id].name.clone();
                    if closed {
                        self.closed_click(&form_name, &n);
                        return String::new();
                    }
                    let inert = f.nodes[id].p.contains_key("MvInert");
                    // Нажатие из кода исполняется сразу: события формы разбирает отпускание мыши, и экран корабля
                    // оставался открытым до следующего щелчка.
                    if form_name == "Ship" && (inert || matches!(n.as_str(), "Exit" | "ExitRH")) {
                        let out = if inert {
                            self.ship_panel_exit()
                        } else {
                            self.screen_events(vec![Event::Click(n)])
                        };
                        self.out.extend(out);
                        // Кнопка закрывает экран корабля — остаток кода не исполняется.
                        return mv_proto::SCRIPT_UI_STOP.into();
                    }
                    if map {
                        let out = self.galaxy_clicks(vec![n]);
                        self.out.extend(out);
                    } else {
                        self.script_click(n);
                    }
                    return String::new();
                }
                let q = arg(2);
                let v = args.get(3);
                let b = |x: bool| i32::from(x).to_string();
                let screen = f.screen.clone();
                let node = &mut f.nodes[id];
                let not_a = |what: &str| {
                    err(format!(
                        "Error.Script UICheckElement - {path} is not a {what}"
                    ))
                };
                match q {
                    "IsActive" => b(node.active),
                    "PosX" => node.pos.0.to_string(),
                    "PosY" => node.pos.1.to_string(),
                    "SizeX" => node.size.0.to_string(),
                    "SizeY" => node.size.1.to_string(),
                    "IsDisable" | "IsDown" if !is_button => not_a("button"),
                    "IsDisable" => b(node.btn.disable),
                    "IsDown" => {
                        let old = b(node.btn.down);
                        if let Some(v) = v {
                            node.btn.down = v.trim() != "0";
                        }
                        old
                    }
                    "Text" => {
                        let edit = matches!(&node.kind, crate::forms::Kind::Other(k) if k == "Edit")
                            || node.p.contains_key("MvEdit");
                        if !edit && node.kind != crate::forms::Kind::Label {
                            return not_a("label or edit");
                        }
                        let old = node.text.join("\r\n");
                        if let Some(v) = v.filter(|_| edit) {
                            node.text = vec![v.clone()];
                        }
                        old
                    }
                    "Help" => {
                        let old = node.p.get("Help").cloned().unwrap_or_default();
                        if let Some(v) = v {
                            node.p.insert("Help".into(), v.clone());
                            // Готовый текст, а не ключ.
                            node.p.insert("MvHelpText".into(), String::new());
                        }
                        old
                    }
                    "Image" => node.p.get("Image").cloned().unwrap_or_default(),
                    "IsFocused" => b(node.p.contains_key("MvCaret")),
                    "CursorPos"
                        if !matches!(&node.kind, crate::forms::Kind::Other(k) if k == "Edit")
                            && !node.p.contains_key("MvEdit") =>
                    {
                        not_a("edit")
                    }
                    "CursorPos" => {
                        let len = node
                            .text
                            .join(
                                "
",
                            )
                            .chars()
                            .count();
                        let cur = node
                            .param("MvCaret")
                            .or(node.param("MvCursor"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(len)
                            .min(len);
                        if let Some(v) = v {
                            let k = v
                                .trim()
                                .parse::<i64>()
                                .unwrap_or(0)
                                .clamp(0, len as i64)
                                .to_string();
                            if node.p.contains_key("MvCaret") {
                                node.p.insert("MvCaret".into(), k.clone());
                            }
                            node.p.insert("MvCursor".into(), k);
                        }
                        cur.to_string()
                    }
                    "CurFrame" if node.kind != crate::forms::Kind::Gai => not_a("gai"),
                    "CurFrame" => {
                        // Кадр, который ставит сам экран (`MvFrame`: полосы сервиса `SC_Slot<n>_Anim` экрана корабля —
                        // 0 закрыта … 9 открыта; `ExpTraitors` читает «> 0» как «полоса выезжает»), и остановленная
                        // анимация (`Stop`) — без хода по часам.
                        let now = self.now;
                        let write = v.map(|v| v.trim().parse::<i32>().unwrap_or(0));
                        crate::forms::draw::gai_query(&screen, node, &mut self.res, now, write)
                            .to_string()
                    }
                    "Rescale" if node.kind != crate::forms::Kind::GraphBuf => not_a("graph buffer"),
                    "Rescale" => {
                        let Some(v) = v.filter(|v| !v.trim().is_empty()) else {
                            return err(
                                "Error.Script UICheckElement - Rescale option can not be used without image path"
                                    .into(),
                            );
                        };
                        let gi = args
                            .get(4)
                            .is_some_and(|x| x.trim().eq_ignore_ascii_case("GI"));
                        node.buf = None;
                        node.p.insert(
                            "MvRescale".into(),
                            if gi { format!("{v}|GI") } else { v.clone() },
                        );
                        String::new()
                    }
                    q => err(format!(
                        "Error.Script UICheckElement - query not recognized - {q}"
                    )),
                }
            }
            _ => String::new(),
        }
    }

    /// Раскладка неоткрытого штатного экрана `name` для кода мода — один раз. Своё окно мода (описание
    /// добавлено модом) и `Quest`, у которого экрана нет, — не штатные.
    fn closed_form(&mut self, name: &str, size: (i32, i32)) {
        let own = (self.res.cfg.main.find(&format!("ML.{name}"))).is_none_or(|it| it.is_added());
        if own || name == "Quest" || self.closed_forms.contains_key(name) {
            return;
        }
        if let Some(mut f) = build::build(&self.res.cfg, name) {
            let res = &self.res;
            f.layout(size.0, size.1, &|k| res.frame(k));
            self.closed_forms.insert(name.to_string(), f);
        }
    }

    /// `ButtonClick` на неоткрытом экране: кнопки нижней панели экранов этого места делают то же, что на открытом;
    /// прочих дел у закрытого экрана нет — код мода идёт дальше.
    fn closed_click(&mut self, form: &str, name: &str) {
        let wild = self.wild.view.is_some();
        let here = match form {
            "RuinsTalk" => self.at_station,
            "PlanetNO" => !self.at_station && wild,
            "Planet" | "Gov" => !self.at_station && !wild,
            "Hangar" | "EquipmentShop" | "GoodsShop" | "Info" => true,
            _ => false,
        };
        if here
            && !self.over_other()
            && matches!(name, "PM_EndTurn" | "PM_Gal" | "PM_Quest" | "PM_Logo")
        {
            self.script_click(name.to_string());
        }
    }

    /// Экрана места наверху нет: космос или поверх него открыто другое — корабль, сканер, окно мода.
    fn over_other(&self) -> bool {
        self.form.is_none()
            || self.space
            || self.under.is_some()
            || self.own_shown()
            || (self.child_wait.last()).is_some_and(|(_, c)| c.name == self.top_screen())
    }

    /// `ButtonClick` на открытом экране: действие кнопки — сразу, не со следующим щелчком мыши.
    /// Кнопки своего окна мода исполняет сервер.
    fn script_click(&mut self, name: String) {
        // «Вверх» у стрелок — остановка повтора, шага нет.
        let step = matches!(name.as_str(), "S_Left" | "S_Right" | "UpRH" | "DownRH");
        if self.own_shown() || step {
            return;
        }
        if name == "PM_EndTurn" {
            // Отказы действия: заперт в разговоре, мостик, экран поверх другого.
            if !self.gov_locked() && !self.on_bridge() && !self.over_other() {
                self.leave_search();
                self.script_turn = true;
            }
            return;
        }
        let ev = Event::Click(name);
        let mut out = Vec::new();
        if matches!(self.screen.as_str(), "Ship" | "Scaner")
            && let Some(b) = ship_button(&ev)
        {
            out.extend(self.ship_act(Some(b)));
            // Окно количества — тоже сразу, как после щелчка мыши.
            self.ship_count();
        }
        out.extend(self.screen_events(vec![ev]));
        self.out.extend(out);
    }

    /// Окно-сообщение «информация» с одной кнопкой поверх экрана (сохранение у гостя и т.п.).
    /// Вопрос окна скрипта `id` (протокол 124): в очередь; окна нет — открыть.
    pub fn script_ask(&mut self, size: (i32, i32), id: u64, ask: mv_proto::ScriptAsk) {
        self.menu_size = size;
        self.script_queue.retain(|(q, _)| *q != id);
        self.script_queue.push_back((id, ask));
        self.script_next();
    }

    /// Окно `id` больше не ждёт (таймер хода): закрыть, открыть следующее.
    pub fn script_ask_done(&mut self, id: u64) {
        self.own_done(id);
        self.script_queue.retain(|(q, _)| *q != id);
        self.child_wait.retain(|w| w.0 != id);
        if self.script_win.as_ref().is_some_and(|w| w.id == id) {
            self.script_win = None;
            self.script_next();
        }
    }

    /// Ответы на окна скриптов — серверу. Экран `RunChildForm` / `OpenCustomForm` закрыт (не верхний) — его ответ:
    /// [`ChildForm::code`].
    pub fn take_script_answers(&mut self) -> Vec<(u64, mv_proto::ScriptAnswer)> {
        let top = self.top_screen();
        while self.child_wait.last().is_some_and(|(_, c)| c.name != top) {
            self.child_done(&top, None);
        }
        std::mem::take(&mut self.script_answers)
    }

    /// Последний ждущий экран закрыт, верхний теперь `top` — ответ на его вопрос.
    fn child_done(&mut self, top: &str, code: Option<u8>) {
        if let Some((id, c)) = self.child_wait.pop() {
            self.script_answers
                .push((id, mv_proto::ScriptAnswer::Text(c.code(top, code).into())));
        }
    }

    /// Закрытие самого дочернего экрана. Даже у двух
    /// одноимённых экранов закрыт только верхний. FormChange идёт своим путём.
    fn return_child(&mut self, code: u8) -> bool {
        let Some((_, child)) = self.child_wait.last() else {
            return false;
        };
        if child.silent || self.top_screen() != child.name {
            return false;
        }
        let parent = child.parent.clone();
        self.child_done(&parent, Some(code));
        if parent.is_empty() || parent == "Galaxy" {
            self.close();
        } else {
            let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
            self.open(&parent, size);
        }
        true
    }

    /// Держит ли клиент вопрос сервера `id`: окно открыто или в очереди, экран ждёт закрытия, ответ готов. Иначе на него
    /// уже никто не ответит, а партия стоит.
    pub fn script_holds(&self, id: u64) -> bool {
        self.script_queue.iter().any(|(q, _)| *q == id)
            || self.script_win.as_ref().is_some_and(|w| w.id == id)
            || self.child_wait.iter().any(|(w, _)| *w == id)
            || self.script_answers.iter().any(|(a, _)| *a == id)
            || self.own_waits(id)
    }

    /// Открыта страница поиска инфоцентра, и поверх неё ничего нет.
    pub fn finding(&self) -> bool {
        self.info_find && self.top_screen() == "Info"
    }

    /// Имя верхнего экрана для клиентских функций скриптов: карта — `Galaxy`, иначе экран формы, вид системы — пусто.
    pub fn top_screen(&self) -> String {
        // preload_galaxy собирает форму ещё на экране системы. Это не открытие карты.
        if self.gal_open {
            "Galaxy".to_string()
        } else if self.form.is_some() {
            self.screen.clone()
        } else {
            String::new()
        }
    }

    /// Вспышка панели космоса или карты сейчас; мигание экрана поверх ведёт [`Self::flash_step`].
    fn panel_blink(&mut self, now: u64) -> Option<Flash> {
        let mut fl = self.flash.filter(|_| self.form.is_none())?;
        let (on, done) = fl.phase(now);
        self.flash = (!done).then_some(fl);
        (on && !done).then_some(fl)
    }

    /// `BlinkingWarning(вид)`: мигнуть деньгами или местом — на открытом экране или панели
    /// космоса, без звука, заново. Место на экране корабля не мигает.
    pub fn blinking_warning(&mut self, money: bool) {
        if !money && self.top_screen() == "Ship" {
            return;
        }
        self.flash = Some(Flash {
            start: None,
            money,
            space: !money,
            shown: None,
        });
    }

    /// Открыт сам экран системы (без окон поверх) — закрыть и открыть его заново; на прочих экранах — ничего.
    pub fn reenter_system(&mut self) {
        if self.top_screen().is_empty() && self.space_view {
            self.system_reenter = true;
        }
    }

    /// Экран, только что открытый запросом `RunChildForm` / `OpenCustomForm` (забрать один раз).
    pub fn take_child_open(&mut self) -> Option<ChildForm> {
        self.child_open.take()
    }

    /// Ждёт ли код мода закрытия экрана `RunChildForm` / `OpenCustomForm`.
    pub fn child_waiting(&self) -> bool {
        !self.child_wait.is_empty()
    }

    /// Открыто или ждёт в очереди окно скрипта (или экран, закрытия которого ждёт код мода).
    pub fn script_busy(&self) -> bool {
        self.child_waiting() || self.script_win.is_some() || !self.script_queue.is_empty()
    }

    /// Скрипт видит внутреннее окно. Ожидание RunChildForm по-прежнему следит за самим экраном.
    fn query_screen(&self) -> String {
        if let Some(w) = &self.script_win {
            return w.form().screen.clone();
        }
        if self.message_shown() {
            return "MessageBox".into();
        }
        let window = self
            .intro
            .as_ref()
            .map(|w| &w.0)
            .or_else(|| self.sub_win.as_ref().map(|w| &w.0))
            .or_else(|| self.save_win.as_ref().map(|w| &w.0))
            .or_else(|| self.game_end.as_ref().map(|w| &w.0))
            .or_else(|| self.game_menu.as_ref().map(|w| &w.form))
            .or_else(|| self.journal.as_ref().map(|w| &w.form))
            .or_else(|| self.rating.as_ref().map(|w| &w.form))
            .or_else(|| self.count.as_ref().map(|w| &w.form))
            .or_else(|| self.cham.as_ref().map(|w| &w.form))
            .or_else(|| self.rewards_win.as_ref().map(|w| &w.form))
            .or_else(|| self.face.as_ref().map(|w| &w.0));
        if let Some(f) = window {
            return f.screen.clone();
        }
        let top = self.top_screen();
        if top.is_empty() && self.space_view {
            "StarMap".into()
        } else {
            top
        }
    }

    /// Осматриваемый корабль: экран корабля, сканер, ангар — выбранный под мышью.
    pub fn cur_ship(&self) -> Option<u32> {
        if self.own_shown() {
            return None;
        }
        match self.query_screen().as_str() {
            "Ship" => Some(self.station_ship.unwrap_or(self.my_ship)),
            "Scaner" => self.scan.as_ref().map(|s| s.ship),
            "Hangar" if self.hangar_hover_me().is_some() => Some(self.my_ship),
            "Hangar" => (self.hangar_hover()).map(|(i, _, _)| self.hangar_ships[i].id),
            _ => None,
        }
        .filter(|&id| id != 0)
    }

    /// Открыто окно скрипта (или своё того же вида).
    pub fn script_open(&self) -> bool {
        self.script_win.is_some()
    }

    /// Открыто окно сообщения или вопроса: чит-коды не набираются.
    pub fn message_shown(&self) -> bool {
        self.script_win.is_some()
            || self.quick.is_some()
            || self.save_ask.is_some()
            || self.sub_msg.is_some()
            || self.msg.is_some()
            || self.game_menu_asking()
            || self.journal.as_ref().is_some_and(|j| j.asking())
    }

    /// Открыто окно чит-кода: выбор карты, строка `SUDO` или сообщение.
    pub fn cheat_shown(&self) -> bool {
        self.script_win.as_ref().is_some_and(|w| w.id == CHEAT_ID)
            || matches!(self.quick, Some((_, QuickAction::Cheat(_))))
    }

    /// `HOLE`: выбор карты; ответ — код с ключом карты, отказ — ничего.
    pub fn cheat_hole(&mut self, size: (i32, i32), call: mv_core::cheat::Call) {
        let keys = crate::cheat::maps(&self.res.cfg);
        let ask = mv_proto::ScriptAsk::List {
            title: crate::cheat::maps_title(&self.res.cfg),
            items: keys.clone(),
            dx: 0,
            dy: 0,
        };
        self.cheat_open(size, &ask, (call, keys));
    }

    /// `SUDO`: ввод строки скрипта; пустая или отказ — ничего.
    pub fn cheat_sudo(&mut self, size: (i32, i32), call: mv_core::cheat::Call) {
        let ask = mv_proto::ScriptAsk::Text {
            title: crate::cheat::SUDO_TITLE.into(),
            text: String::new(),
            len: crate::cheat::SUDO_LEN,
            dx: 0,
            dy: 0,
        };
        self.cheat_open(size, &ask, (call, Vec::new()));
    }

    fn cheat_open(
        &mut self,
        size: (i32, i32),
        ask: &mv_proto::ScriptAsk,
        wait: (mv_core::cheat::Call, Vec<String>),
    ) {
        if self.script_win.is_some() {
            return;
        }
        self.script_win = super::script_ask::ScriptWin::open(&mut self.res, size, CHEAT_ID, ask);
        self.cheat_ask = self.script_win.is_some().then_some(wait);
    }

    /// Ответ окна чит-кода: выбранная карта или непустая строка — код серверу, прочее — ничего. После окна `HOLE`, и после
    /// отмены тоже, экран системы открывается заново.
    fn cheat_answer(&mut self, a: mv_proto::ScriptAnswer) {
        let Some((mut call, keys)) = self.cheat_ask.take() else {
            return;
        };
        if mv_core::cheat::find("HOLE") == Some(call.code) {
            self.reenter_system();
        }
        call.text = match a {
            mv_proto::ScriptAnswer::Number(n) => (usize::try_from(n).ok())
                .and_then(|n| keys.get(n).cloned())
                .unwrap_or_default(),
            mv_proto::ScriptAnswer::Text(t) => t.trim().to_string(),
            _ => String::new(),
        };
        if !call.text.is_empty() {
            self.cheat_out = Some(call);
        }
    }

    /// Чит-код с выбором игрока — серверу, один раз.
    pub fn take_cheat(&mut self) -> Option<mv_core::cheat::Call> {
        self.cheat_out.take()
    }

    /// Окно сработавшего чит-кода: `total` — всего очков партии.
    pub fn cheat_notice(&mut self, size: (i32, i32), code: u8, total: i32) {
        let lang = |k: &str| build::lang(&self.res.cfg, k).unwrap_or_default();
        let Some(text) =
            crate::cheat::window_text(&lang("Cheat.Info"), &lang("Cheat.Ok"), code, total)
        else {
            return;
        };
        self.menu_size = size;
        // Пустых строк `Cheat.Ok` в окне нет, на кнопке — крестик.
        self.quick = MsgBox::cheat_notice(&mut self.res, size, &text)
            .map(|m| (m, QuickAction::Cheat(Some(code))));
    }

    /// Ошибка строки `SUDO`: окно-сообщение с одной кнопкой, текст — сообщение ошибки.
    pub fn cheat_error(&mut self, size: (i32, i32), text: &str) {
        self.menu_size = size;
        self.quick = MsgBox::open(&mut self.res, size, text, Icon::Info, false, false)
            .map(|m| (m, QuickAction::Cheat(None)));
    }

    /// Окно чит-кода закрыто: экран корабля перестраивается — без звука и выезда, предмет
    /// остаётся в руке; открытый из аркады — закрывается насовсем. `SKILL` закрывает экран сканера.
    fn cheat_closed(&mut self, code: u8) {
        let skill = mv_core::cheat::find("SKILL") == Some(code);
        match self.screen.as_str() {
            "Ship" if !self.over_arcade => {
                self.ship_rebuilt();
                self.ship.ring_again(true);
                self.ship_again();
            }
            "Ship" => {
                self.snd.close = None;
                self.close();
                self.cheat_shut = true;
            }
            "Scaner" if skill => {
                self.close();
                self.cheat_shut = true;
            }
            _ => {}
        }
    }

    /// Закрыло ли окно чит-кода экран корабля или сканера — один раз.
    pub fn take_cheat_shut(&mut self) -> bool {
        std::mem::take(&mut self.cheat_shut)
    }

    /// Окно чит-кода поверх боя аркады и карты перелёта: прочих окон игры над ними нет.
    pub fn cheat_draw(&mut self, gfx: &mut Gfx, now: u64) -> Vec<Draw> {
        self.res.take_loaded(gfx);
        let mut out = Vec::new();
        if let Some((m, QuickAction::Cheat(_))) = self.quick.as_ref() {
            out.extend(m.form.draw(&mut self.res, gfx, now));
        }
        if let Some(w) = self.script_win.as_mut().filter(|w| w.id == CHEAT_ID) {
            w.tick(now);
            out.extend(w.form().draw(&mut self.res, gfx, now));
        }
        out
    }

    /// Ждать закрытия экрана `c` для вопроса `id`; ответ — в [`Self::take_script_answers`].
    pub fn child_wait(&mut self, id: u64, c: ChildForm) {
        // Экран открыт не с прежнего ждущего — тот уже закрыт, ответить на него больше некому.
        while !c.silent
            && self
                .child_wait
                .last()
                .is_some_and(|(_, l)| l.name != c.parent)
        {
            self.child_done(&c.parent, None);
        }
        self.child_wait.push((id, c));
    }

    /// Следующее окно из очереди, если открытого нет.
    fn script_next(&mut self) {
        while self.script_win.is_none() {
            let Some((id, ask)) = self.script_queue.pop_front() else {
                return;
            };
            self.script_win =
                super::script_ask::ScriptWin::open(&mut self.res, self.menu_size, id, &ask);
            // Окно не собралось (нет данных игры) — ответ по умолчанию, чтобы ход не стоял.
            if self.script_win.is_none() {
                self.script_answers
                    .push((id, mv_proto::ScriptAnswer::Cancel));
            }
        }
    }

    /// Клавиша окна скрипта с модификаторами (`Ctrl`, `Shift`); `false` — окна нет.
    pub fn script_key(&mut self, code: &str, text: &str, ctrl: bool, shift: bool) -> bool {
        let Some(w) = self.script_win.as_mut() else {
            return false;
        };
        let a = w.key(code, text, ctrl, shift);
        self.script_answer(a);
        true
    }

    /// Модификаторы для следующей клавиши окна скрипта (ставит игра перед [`Self::game_menu_key`]).
    pub fn set_script_mods(&mut self, ctrl: bool, shift: bool) {
        self.script_mods = (ctrl, shift);
    }

    /// Ответ открытого окна скрипта: серверу, окно закрыть, открыть следующее.
    fn script_answer(&mut self, a: Option<mv_proto::ScriptAnswer>) {
        // Одиночный выбор строки и набор текста ещё не ответ.
        if let Some(a) = a
            && let Some(w) = self.script_win.take()
        {
            if w.id == CHEAT_ID {
                self.cheat_answer(a);
            } else if w.id != RENAME_ID {
                self.script_answers.push((w.id, a));
            } else if let mv_proto::ScriptAnswer::Text(name) = a {
                self.out.push(UiCmd::RenameDrone(name));
            }
            self.script_next();
        }
    }

    /// Нажатие на имя своего транклюкатора — окно ввода; `false` —
    /// нажали не на него.
    fn rename_drone(&mut self) -> bool {
        let Some(f) = self.form.as_ref() else {
            return false;
        };
        let over = |id: usize| f.shown(id) && f.nodes[id].rect.has(f.mouse.0, f.mouse.1);
        if self.screen != "Ship"
            || !self.ship.drone
            || self.script_win.is_some()
            || f.over_press_code()
            || !f.find("ShipName").is_some_and(over)
        {
            return false;
        }
        let Some(p) = self.station_pilot.as_ref() else {
            return false;
        };
        let ask = mv_proto::ScriptAsk::Text {
            title: build::lang(&self.res.cfg, "FormShip.EnterShipName").unwrap_or_default(),
            text: p.char_name.clone(),
            len: 30,
            dx: 0,
            dy: 0,
        };
        let size = f.size;
        self.script_win = super::script_ask::ScriptWin::open(&mut self.res, size, RENAME_ID, &ask);
        self.script_win.is_some()
    }

    pub fn notice(&mut self, size: (i32, i32), text: &str) {
        self.menu_size = size;
        self.quick = MsgBox::open(&mut self.res, size, text, Icon::Info, false, true)
            .map(|m| (m, QuickAction::Notice));
    }

    /// Окно-ошибка со строкой игры `key` и кнопкой «отмена».
    pub fn error_notice(&mut self, size: (i32, i32), key: &str) {
        if let Some(t) = build::lang(&self.res.cfg, key) {
            self.menu_size = size;
            self.quick = MsgBox::open(&mut self.res, size, &t, Icon::Error, false, false)
                .map(|m| (m, QuickAction::Notice));
        }
    }

    /// Уведомление о полученном достижении: `Achievements.AchievementReceived`,
    /// `<Achievement>` — название цветом 0, 71, 234; всплывающее окно с картинкой `Bm.FormAchievements.Img.<ключ>` в
    /// стопке у правого нижнего края ([`super::ach_toast`]), без звука.
    pub fn achievement_notice(&mut self, size: (i32, i32), key: &str) {
        let name = build::lang(&self.res.cfg, &format!("Achievements.{key}.Name"))
            .unwrap_or_else(|| key.to_string());
        let text = build::lang(&self.res.cfg, "Achievements.AchievementReceived")
            .unwrap_or_else(|| "<Achievement>".to_string())
            .replace("<Achievement>", &format!("<color=0,71,234>{name}</color>"));
        self.ach_toasts.push(&self.res, size, key, &text);
    }

    /// Папка установки и язык партии (для настроек).
    pub fn set_game_dir(&mut self, dir: Option<std::path::PathBuf>, lang: &str) {
        self.game_dir = dir.map(|d| (d, lang.to_string()));
    }

    /// Файл справки: `FormGameMenu.HelpFile` в папке установки и сама папка. Имя
    /// приходит и из `Lang.dat` модов сервера, а файл запускается: годится только простое имя программы, лежащей в корне
    /// установки, — не путь, не сетевая папка.
    pub fn help_file(&self) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        let (dir, _) = self.game_dir.as_ref()?;
        let name = build::lang(&self.res.cfg, "FormGameMenu.HelpFile")?;
        let name = name.trim();
        let plain = !name.contains(['/', '\\', ':', '~']) && !name.chars().any(char::is_control);
        let exe = name.to_ascii_lowercase().ends_with(".exe");
        let path = dir.join(name);
        (plain && exe && path.is_file()).then(|| (path, dir.clone()))
    }

    /// Вступление новой игры поверх партии; `player` — имя игрока.
    pub fn intro_open(&mut self, size: (i32, i32), player: &str) {
        self.intro = super::introduction::open(&mut self.res, size, player);
    }

    /// Экран конца: имя и планета гибели, раса (`Maloc`…), день; `end` — конец игры (нет —
    /// гибель). Офсет варианта текста — `R(0, 99 999)` генератора интерфейса.
    #[allow(clippy::too_many_arguments)]
    pub fn end_open(
        &mut self,
        size: (i32, i32),
        player: &str,
        planet: &str,
        race: &str,
        day: u32,
        end: Option<&mv_proto::GameEndInfo>,
        death: (u8, bool),
        factions: &[String],
    ) {
        let date = super::space_hud::date(&self.res, day);
        let offset = self.ui_rand(100_000);
        self.game_end = super::game_end::open(
            &mut self.res,
            size,
            (player, planet),
            race,
            &date,
            end,
            death,
            factions,
            (day, offset),
        );
        self.end_out = None;
    }

    pub fn prepare_jump(&mut self, size: (i32, i32)) {
        super::jump::prepare_bar(&mut self.res, size);
    }

    /// Перелёт: открыть панель с видом фона по группе перехода.
    pub fn jump_open(&mut self, size: (i32, i32), seed: u32, group: u32) {
        super::jump::note_style(group, seed);
        self.jump = super::jump::open(&mut self.res, size, group, seed);
    }

    pub fn jump_shown(&self) -> bool {
        self.jump.is_some()
    }

    /// В бою и на карте гипера панель перелёта остаётся под аркадой.
    /// Открытый поверх неё корабль получает клавиши и мышь сам.
    fn jump_takes_input(&self) -> bool {
        self.jump_shown() && !self.over_arcade
    }

    /// Экран перелёта, и никакого окна над ним; ролик перелёта — не в счёт: он закрывает всё.
    pub fn jump_only(&self) -> bool {
        self.jump_takes_input()
            && !self.jump_film_playing()
            && self.script_win.is_none()
            && self.script_video.is_none()
            && self.game_menu.is_none()
            && self.save_win.is_none()
            && self.quick.is_none()
            && self.sub_win.is_none()
            && self.intro.is_none()
            && self.game_end.is_none()
            && self.game_load.is_none()
            && self.space_load.is_none()
    }

    /// Экран перелёта открыт — виден или ждёт конца квеста ([`PlanetUi::jump_yield`]).
    pub fn jump_held(&self) -> bool {
        self.jump.is_some() || self.jump_aside.is_some()
    }

    /// Экран квеста — поверх перелёта: пока он открыт (`quest`),
    /// панель убрана, потом возвращается. Иначе она закрывала квест и сама ждала картинок системы, которой под квестом не
    /// рисуют: «Загрузка 50 %», голос не отдать, партия стоит. Ролик перелёта сперва доигрывает. `true` —
    /// панели на экране нет, и открывать её рано.
    pub fn jump_yield(&mut self, quest: bool) -> bool {
        if !quest {
            if self.jump.is_none() {
                self.jump = self.jump_aside.take();
            }
            return false;
        }
        if self.jump.as_ref().is_some_and(|(_, j)| !j.film_playing()) {
            self.jump_aside = self.jump.take();
        }
        self.jump.is_none()
    }

    /// Открыто меню игры или его окно — сохранение, загрузка, настройки: в космосе они закрывают экран системы; окна-сообщения и окна скриптов — нет.
    pub fn menu_closes_system(&self) -> bool {
        self.game_menu.is_some()
            || self.save_win.is_some()
            || self.save_ask.is_some()
            || self.sub_win.is_some()
    }

    /// Поверх всего ролик, вступление, экран гибели, перелёт или загрузка: экрана системы ещё или уже нет.
    pub fn replaces_system(&self) -> bool {
        self.script_video.is_some()
            || self.intro.is_some()
            || self.game_end.is_some()
            || self.jump_held()
            || self.game_load.is_some()
            || self.space_load.is_some()
    }

    /// Карта галактики открыта поверх экрана через `RunChildForm`: экран под ней не закрыт.
    pub fn child_galaxy(&self) -> bool {
        self.gal_open && matches!(self.child_wait.last(), Some((_, c)) if c.name == "Galaxy")
    }

    /// Перелёт со станцией: ролик по ключу `Lang.dat` `key` (`FormRuins.WB.HyperJumpVideo`, у `CB`
    /// — `FormRuins.CB.HyperJumpVideo`) перед ходом перелёта; видео выключено в настройках, ключа нет или ролик не
    /// открылся — сразу ход перелёта.
    pub fn jump_open_film(&mut self, size: (i32, i32), seed: u32, key: &str) {
        let video = super::settings::live().video;
        let (group, seed) = super::jump::film_style(video, seed);
        self.jump = super::jump::open(&mut self.res, size, group, seed);
        if !video {
            return;
        }
        if let Some((_, j)) = self.jump.as_mut() {
            j.ride = true;
        }
        let film = build::lang(&self.res.cfg, key)
            .zip(super::settings::game_dir())
            .and_then(|(v, dir)| super::jump::Film::open(&v, &dir));
        if let (Some((f, j)), Some((film, cat))) = (self.jump.as_mut(), film) {
            j.with_film(f, film, cat);
        }
    }

    /// Ролик заявки скрипта: файл от
    /// папки установки (`data/outro.vdo`), музыка — категория `Music.<музыка>`. Видео выключено в настройках или ролик
    /// не открылся — `false` (итог «не показан»).
    pub fn script_video_open(&mut self, file: &str, music: &str) -> bool {
        super::settings::live().video && self.open_film(file, music, false)
    }

    fn open_film(&mut self, file: &str, music: &str, ship: bool) -> bool {
        let Some(mut v) = super::settings::game_dir()
            .and_then(|dir| super::script_video::ScriptVideo::open(file, &dir))
        else {
            return false;
        };
        v.ship = ship;
        self.script_video = Some(v);
        let music = music.trim();
        self.script_video_cue = Some((!music.is_empty()).then(|| music.to_string()));
        true
    }

    pub fn ship_film_open(&mut self, file: &str, music: &str) {
        if self.screen == "Ship" {
            self.open_film(file, music, true);
        }
    }

    pub fn ship_film_playing(&self) -> bool {
        self.script_video.as_ref().is_some_and(|v| v.ship)
    }

    pub fn script_video_playing(&self) -> bool {
        self.script_video.is_some()
    }

    /// Ролик заявки дошёл до конца (`now` — часы клиента) или прерван (`skip`): снят, музыка обрывается; `true` —
    /// снят сейчас.
    pub fn script_video_tick(&mut self, now: u64, skip: bool) -> bool {
        if self
            .script_video
            .as_ref()
            .is_some_and(|f| skip || f.over(now) || (f.ship && self.screen != "Ship"))
        {
            self.script_video = None;
            self.script_video_cue = Some(None);
            return true;
        }
        false
    }

    /// Смена музыки ролика заявки: `Some(Some(путь))` — дорожка категории, `Some(None)` — оборвать.
    pub fn script_video_take_cue(&mut self) -> Option<Option<String>> {
        let cue = self.script_video_cue.take()?;
        Some(cue.and_then(|cat| self.music_of(&cat).into_iter().next().map(|m| m.1)))
    }

    /// Идёт ролик перелёта со станцией: ход перелёта ещё не начался.
    pub fn jump_film_playing(&self) -> bool {
        self.jump.as_ref().is_some_and(|(_, j)| j.film_playing())
    }

    /// На экране перелёта ролик (идёт или его последний кадр): курсор скрыт.
    pub fn jump_film_shown(&self) -> bool {
        self.jump.as_ref().is_some_and(|(_, j)| j.film.is_some())
    }

    /// Смена музыки экрана перелёта (ролик со станцией): `Some(Some(путь))` — дорожка категории, `Some(None)` — оборвать.
    pub fn jump_take_cue(&mut self) -> Option<Option<String>> {
        let cue = self.jump.as_mut()?.1.take_cue()?;
        Some(cue.and_then(|cat| self.music_of(&cat).into_iter().next().map(|m| m.1)))
    }

    /// Загрузка сейва: открыть с видом фона `(группа, зерно)` ([`super::jump::last_style`]).
    pub fn game_load_open(&mut self, size: (i32, i32), (group, seed): (u32, u32)) {
        self.game_load = super::jump::open_screen(
            &mut self.res,
            size,
            group,
            seed,
            "GameLoad",
            super::jump::STEP_LOAD,
        );
    }

    /// Взлёт: панель `ML.Load`, вид фона — группа 0 по `seed`. Закрытые перед
    /// взлётом шторки снимаются: дальше их держит эта панель.
    pub fn space_load_open(&mut self, size: (i32, i32), seed: u32) {
        super::jump::note_style(0, seed);
        self.space_load =
            super::jump::open_screen(&mut self.res, size, 0, seed, "Load", super::jump::STEP_PICS);
        if self.shut_closed.take().is_some() {
            self.shutters = None;
        }
    }

    /// Загрузка закончилась. Следующая форма сама открывает свою панель с выбранным видом фона.
    fn after_load(&mut self, from: BeforeShutters, j: &super::jump::Jump) {
        self.shutter_arrival = Some((from, j.group, j.seed));
    }

    fn open_arrival_shutters(&mut self, next: &str, size: (i32, i32), now: u64) {
        let Some((from, group, seed)) = self.shutter_arrival.take() else {
            return;
        };
        if !from.opens(next, super::settings::live().video)
            || !super::settings::live().anim_change_form
        {
            return;
        }
        if let Some((mut f, mut j)) =
            super::jump::open_screen(&mut self.res, size, group, seed, next, 0.0)
            && j.shut
        {
            j.finish(&mut f, &mut self.res);
            j.shutters_start(&mut f, now, true);
            self.shutters = Some((f, j));
            self.shut_closed = None;
        }
    }

    /// Закрыть шторки при взлёте из ангара: `false` —
    /// шторок нет (панель сразу). Когда закроются, [`Self::take_shut_takeoff`] скажет «можно открывать панель».
    pub fn shutters_close(&mut self, size: (i32, i32), seed: u32, now: u64) -> bool {
        // Уже закрываются или закрыты; открываются (загрузка кончилась только что) — поедут обратно с того же места.
        let open = match self.shutters.as_ref().map(|(_, j)| j) {
            Some(j) if j.shutters_dir() == Some(false) => return true,
            Some(_) if self.shut_closed.is_some() => {
                self.shut_takeoff = true;
                return true;
            }
            Some(j) => j.shutters_open(now).unwrap_or(1.0),
            None => 1.0,
        };
        self.shutters = None;
        self.shut_takeoff = false;
        let Some((mut f, mut j)) =
            super::jump::open_screen(&mut self.res, size, 0, seed, "Load", super::jump::STEP_PICS)
        else {
            return false;
        };
        if !j.shut {
            return false;
        }
        super::jump::note_style(0, seed);
        j.shutters_close_from(&mut f, now, open);
        self.shutters = Some((f, j));
        true
    }

    /// Шторки при взлёте закрылись — открывать панель взлёта (один раз). Шторок уже нет — ждать нечего, тоже пора.
    pub fn take_shut_takeoff(&mut self) -> bool {
        std::mem::take(&mut self.shut_takeoff) || self.shutters.is_none()
    }

    /// Кадр шторок поверх экрана: открытие доехало — сняты; закрытие доехало — стоят закрытыми до панели взлёта
    /// (не дольше [`SHUT_HOLD_MS`]: сервер мог взлёт не принять).
    pub fn shutters_draw(&mut self, gfx: &mut Gfx, now: u64, system: bool) -> Vec<Draw> {
        if self.shutter_arrival.is_some() {
            let next = if self.space_load_shown() {
                Some("Load")
            } else if self.game_load.is_some() {
                Some("GameLoad")
            } else if self.jump_shown() {
                Some("Jump")
            } else if self.game_menu.is_some() {
                Some("MainForm")
            } else if self.form.is_some() {
                Some(self.screen.as_str())
            } else if system {
                Some("StarMap")
            } else {
                None
            };
            if let Some(next) = next.map(str::to_owned) {
                let (w, h) = gfx.size();
                self.open_arrival_shutters(&next, (w as i32, h as i32), now);
            }
        }
        self.shutters_tick(now);
        let Some((f, _)) = self.shutters.as_mut() else {
            return vec![];
        };
        self.res.take_loaded(gfx);
        f.draw_named("PanelLoad", &mut self.res, gfx, now)
    }

    /// Шаг шторок поверх экрана (без рисования).
    fn shutters_tick(&mut self, now: u64) {
        let Some((f, j)) = self.shutters.as_mut() else {
            return;
        };
        let dir = j.shutters_dir();
        match (dir, j.shutters_tick(f, now)) {
            (Some(true), true) => self.shutters = None,
            (Some(false), true) => {
                self.shut_closed = Some(now);
                self.shut_takeoff = true;
            }
            _ => {}
        }
        if self
            .shut_closed
            .is_some_and(|t| now.saturating_sub(t) > SHUT_HOLD_MS)
        {
            self.shutters = None;
            self.shut_closed = None;
        }
    }

    /// Панель взлёта на экране.
    pub fn space_load_shown(&self) -> bool {
        self.space_load.is_some()
    }

    /// Картинок для вида системы грузить не пришлось — панель взлёта снята сразу,
    /// полоса полная: с ней следующий экран открывает шторки.
    pub fn space_load_skip(&mut self) {
        if let Some((_, j)) = self.space_load.take() {
            self.after_load(BeforeShutters::Load, &j);
        }
    }

    /// Кадр панели взлёта (`left` — сколько картинок вида системы ещё грузится, [`super::jump::Jump::tick_pics`]);
    /// `true` — полоса дошла до конца, панель снята.
    pub fn space_load_tick(&mut self, now: u64, left: usize) -> bool {
        let Some((f, j)) = self.space_load.as_mut() else {
            return false;
        };
        j.tick_pics(f, &mut self.res, now, left);
        if j.done
            && let Some((_, j)) = self.space_load.take()
        {
            self.after_load(BeforeShutters::Load, &j);
            return true;
        }
        false
    }

    /// Кадр загрузки сейва (`ready` — мир партии пришёл); `true` — полоса дошла до конца, экран снят.
    pub fn game_load_tick(&mut self, now: u64, ready: bool, sent: Option<u32>) -> bool {
        let Some((f, j)) = self.game_load.as_mut() else {
            return false;
        };
        j.tick(f, &mut self.res, now, !ready);
        j.sending(f, now, sent);
        // При чтении на планете город может стоять в очереди дольше общего
        // удержания кадра. Оставляем панель до готовности именно этого фона.
        // Отсутствующая у мода картинка не должна запирать загрузку.
        if j.done && self.screen == "Planet" {
            let size = self.form.as_ref().map_or(f.size, |f| f.size);
            let key = city_key(&self.view);
            let key = crate::forms::draw::cover_key(size, &key).unwrap_or(key);
            if self.res.pic(&key).is_none() && !self.res.missing.contains(&key) {
                return false;
            }
        }
        if j.done
            && let Some((_, j)) = self.game_load.take()
        {
            self.after_load(BeforeShutters::GameLoad, &j);
            return true;
        }
        false
    }

    pub fn game_load_presented(&mut self, now: u64) {
        if let Some((_, j)) = self.game_load.as_mut() {
            j.save_presented(now);
        }
    }

    /// Кадр перелёта; `true` — полоса дошла до конца после прилёта, экран снят.
    pub fn jump_tick(
        &mut self,
        now: u64,
        flying: bool,
        space_load: Option<(usize, usize)>,
    ) -> bool {
        let Some((f, j)) = self.jump.as_mut() else {
            return false;
        };
        j.tick_loaded(f, &mut self.res, now, flying, space_load);
        if j.done
            && let Some((_, j)) = self.jump.take()
        {
            if !j.ride {
                self.after_load(BeforeShutters::Jump, &j);
            }
            return true;
        }
        false
    }

    pub fn end_shown(&self) -> bool {
        self.game_end.is_some()
    }

    pub fn end_close(&mut self) {
        self.game_end = None;
    }

    /// Открыто окно сохранений или загрузки.
    pub fn save_win_shown(&self) -> bool {
        self.save_win.is_some()
    }

    /// Строки штрафа и капсулы на экране гибели.
    pub fn end_status(&mut self, lines: Vec<String>, hold: bool) {
        if let Some((f, e)) = self.game_end.as_mut() {
            e.set_status(f, lines, hold);
        }
    }

    /// На экране гибели гостя «Загрузить» нет: партию загружает хозяин.
    pub fn end_no_load(&mut self) {
        if let Some((f, e)) = self.game_end.as_mut() {
            e.forbid_load(f, &mut self.res);
        }
    }

    /// Выбор на экране гибели — один раз.
    pub fn take_end_out(&mut self) -> Option<super::game_end::Out> {
        self.end_out.take()
    }

    /// Окно поверх экрана партии для музыки: `Some("")` — выбора музыки сейчас нет (загрузка,
    /// вступление, конец игры, ролик, окно-сообщение), имя — другой экран, `None` — виден экран партии.
    pub fn music_cover(&self) -> Option<&'static str> {
        if self.jump.is_some()
            || self.game_load.is_some()
            || self.space_load.is_some()
            || self.intro.is_some()
            || self.game_end.is_some()
            || self.script_video.is_some()
            || self.script_win.is_some()
            || self.quick.is_some()
        {
            Some("")
        } else if self.save_win.is_some() {
            Some("SaveManager")
        } else if let Some((_, w)) = &self.sub_win {
            Some(match w {
                SubWin::Settings(_) => "CfgSettings",
                SubWin::Ach(_) => "Achievements",
            })
        } else if self.game_menu.is_some() {
            Some("GameMenu")
        } else if self.journal.is_some() {
            Some("Journal")
        } else {
            self.rating.is_some().then_some("Rating")
        }
    }

    /// Музыка категории `Music.<cat>`.
    pub fn music_of(&self, cat: &str) -> Vec<(u32, String)> {
        super::main_menu::music_of(&self.res.cfg.main, cat)
    }

    /// Категория музыки у станции: в разговоре со станцией (`RuinsTalk`) — по особому имени станции,
    /// если такой блок `Music.<имя>` есть, иначе по виду (`RC`, `PB`, `WB`, `SB`, `BK`, `MC`, `CB`; у `UB` блока нет —
    /// `None`, музыка не меняется); на прочих экранах при стыковке — `Nation.<раса пилота>`, у пиратской базы и
    /// «Доминиона» — `Nation.<раса>Pirate`.
    pub fn station_music(&self) -> Option<String> {
        const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
        if self.screen == "RuinsTalk" {
            let special = self
                .station
                .special
                .clone()
                .filter(|n| !self.music_of(n).is_empty());
            return special.or_else(|| {
                let k = self.station.kind.clone();
                (!self.music_of(&k).is_empty()).then_some(k)
            });
        }
        let race = RACES
            .get(usize::from(self.station.owner))
            .copied()
            .unwrap_or("People");
        Some(if matches!(self.station.kind.as_str(), "PB" | "CB") {
            format!("Nation.{race}Pirate")
        } else {
            format!("Nation.{race}")
        })
    }

    /// Заперт ли игрок на экране разговора — правительства или станции; правительство
    /// запирает и «война».
    pub fn gov_locked(&self) -> bool {
        match self.screen.as_str() {
            "Gov" => self.gov_lock || self.at_war(),
            "RuinsTalk" => self.gov_lock,
            _ => false,
        }
    }

    /// Нажал ли код мода «конец хода» экрана места (забрать один раз): сутки ведёт игра.
    pub fn take_script_turn(&mut self) -> bool {
        std::mem::take(&mut self.script_turn)
    }

    /// «Война» для стоящего на планете игрока: у главной пиратской её не бывает — ни тюрьмы, ни
    /// запертых кнопок.
    fn at_war(&self) -> bool {
        self.war_lock && !self.view.main_pirate
    }

    /// Открытый экран (`Planet`, `RuinsTalk`, `Hangar`…).
    pub fn screen_name(&self) -> &str {
        &self.screen
    }

    /// Панель непрерывных ходов шириной `w` на экране планеты и станции: правый верхний угол кадра шириной
    /// `sw` — он свободен у всех экранов, кроме двух главных экранов планеты. Там в нём сведения о планете: задевает
    /// их — стоит под ними.
    pub fn flow_bar_at(&self, sw: i32, w: i32) -> (i32, i32) {
        let (x, y) = (sw - w - 2, 2);
        let info = (self.form.as_ref())
            .filter(|_| matches!(self.screen.as_str(), "Planet" | "PlanetNO"))
            .and_then(|f| f.find("PanelInfo").map(|p| &f.nodes[p]))
            .filter(|n| n.active && n.rect.x + n.rect.w > x);
        (x, info.map_or(y, |n| n.rect.y + n.rect.h + 2))
    }

    /// Та же панель при открытом окне разговора в космосе: место под радаром занято его текстом и прокруткой, поэтому она
    /// встаёт слева от окна, у верхнего края. Окно въезжает — берётся место, где оно остановится.
    pub fn talk_bar_at(&self, w: i32) -> Option<(i32, i32)> {
        self.talk_shown.as_ref()?;
        let f = self.talk_form.as_ref()?;
        let n = &f.nodes[f.find("PanelTalk")?];
        let rest = n.rect.x - (n.pos.0 - self.talk_origin.0);
        Some(((rest - w - 4).max(0), 2))
    }

    /// У исследования планеты карточка зонда или находки занимает тот же угол, что табло партии.
    pub fn survey_card_shown(&self) -> bool {
        self.screen == "PlanetNO"
            && self.wild.open
            && self.form.as_ref().is_some_and(|f| {
                ["PII", "InfoHull"]
                    .iter()
                    .any(|name| f.find(name).is_some_and(|i| f.nodes[i].active))
            })
    }

    /// Петля сигнала зондов: на экране необитаемой планеты при открытой панели — число своих
    /// зондов на орбитах; иначе 0.
    pub fn probe_signal(&self) -> usize {
        if self.is_open() && self.screen == "PlanetNO" {
            self.wild.signal()
        } else {
            0
        }
    }

    /// Вступление идёт.
    pub fn intro_shown(&self) -> bool {
        self.intro.is_some()
    }

    /// Кадр вступления: `ready` — партия пришла; `stage` — этап генерации своего сервера (нет — по времени).
    pub fn intro_tick(&mut self, now: u64, ready: bool, stage: Option<u8>) {
        if let Some((f, i)) = self.intro.as_mut() {
            i.tick(f, now, ready, stage);
        }
    }

    /// Этапов вступления зажжено (`None` — вступления нет).
    pub fn intro_lit(&self) -> Option<u8> {
        self.intro.as_ref().map(|(_, i)| i.lit())
    }

    /// Вступление закрылось (один раз).
    pub fn take_intro_closed(&mut self) -> bool {
        std::mem::take(&mut self.intro_closed)
    }

    fn intro_close(&mut self) {
        self.intro = None;
        self.intro_closed = true;
    }

    /// Музыка главного меню (`Music.Base`) — вступлению.
    pub fn base_music(&self) -> Vec<(u32, String)> {
        super::main_menu::music(&self.res.cfg.main)
    }

    /// Достижения партии для экрана достижений: из вида игрока. В космосе [`Self::update`] не
    /// идёт, поэтому меню игры передаёт их перед открытием.
    pub fn set_party_ach(&mut self, a: &mv_proto::AchView) {
        self.party_ach = a.clone();
    }

    /// Экран настроек или достижений поверх партии: форма под размер меню, без шторки и снимка фона.
    pub fn sub_open(&mut self, settings: bool) {
        let screen = if settings {
            "CfgSettings"
        } else {
            "Achievements"
        };
        let Some(mut f) = build::build(&self.res.cfg, screen) else {
            return;
        };
        let r = &self.res;
        f.layout(self.menu_size.0, self.menu_size.1, &|k| r.frame(k));
        f.set_active("PanelLoad", false);
        f.set_active("BGBuf", false);
        let w = if settings {
            let game = self
                .game_dir
                .as_ref()
                .map(|(d, l)| (d.as_path(), l.as_str()));
            SubWin::Settings(Box::new(super::settings::Settings::open(
                &mut f,
                &mut self.res,
                game,
            )))
        } else {
            SubWin::Ach(super::achievements::Achievements::open(
                &mut f,
                &mut self.res,
                Some(&self.party_ach),
            ))
        };
        self.sub_win = Some((f, w));
    }

    /// Ответ настроек: закрыть или сообщение.
    fn settings_out(&mut self, out: Option<super::settings::Out>) {
        match out {
            Some(super::settings::Out::Close) => self.sub_win = None,
            // Решение движка: в партии сессия не перезапускается — «Звуки» и «Музыка» вкл/выкл действуют сразу.
            Some(super::settings::Out::Restart) => {
                super::settings::live_restart();
                self.sub_win = None;
            }
            Some(super::settings::Out::Notice(t)) => {
                self.sub_msg =
                    MsgBox::open(&mut self.res, self.menu_size, &t, Icon::Info, false, true);
            }
            Some(super::settings::Out::Failed(t)) => {
                self.sub_msg =
                    MsgBox::open(&mut self.res, self.menu_size, &t, Icon::Error, false, true);
            }
            // Строки обновления в игре нет (только в главном меню).
            Some(super::settings::Out::UpdateCheck) | None => {}
        }
    }

    /// Локальный бой закрылся без файла итога. То же окно
    /// поверх игры работает и в правительстве, и в космосе у Террона.
    pub fn ask_robot_crash(&mut self, size: (i32, i32)) -> bool {
        let Some(text) = build::lang(&self.res.cfg, "FormGov.BattlePlanetQuestCrashed") else {
            return false;
        };
        let Some(m) = MsgBox::open(&mut self.res, size, &text, Icon::Question, true, false) else {
            return false;
        };
        self.menu_size = size;
        self.quick = Some((m, QuickAction::RobotCrash));
        self.robot_answer = None;
        true
    }

    pub fn take_robot_answer(&mut self) -> Option<bool> {
        self.robot_answer.take()
    }

    fn quick_answer(&mut self, a: Answer) {
        match self.quick.take().map(|(_, target)| target) {
            Some(QuickAction::RobotCrash) => self.robot_answer = Some(a == Answer::Yes),
            Some(QuickAction::Load(p, pilot)) if a == Answer::Yes => self.check_load(p, pilot),
            Some(QuickAction::Cheat(Some(code))) => self.cheat_closed(code),
            _ => {}
        }
    }

    /// Окно загрузки поверх игры на экране `size`.
    pub fn load_open(&mut self, size: (i32, i32)) {
        self.menu_size = size;
        let Some(mut f) = build::build(&self.res.cfg, "SaveManager") else {
            return;
        };
        let r = &self.res;
        f.layout(self.menu_size.0, self.menu_size.1, &|k| r.frame(k));
        super::save_load::center(&mut f);
        f.set_active("PanelLoad", false);
        f.set_active("BGBuf", false);
        let s = super::save_load::SaveLoad::open(&mut f, &self.res);
        self.save_win = Some((f, s));
        self.shade_opened();
    }

    /// Просьба окна загрузки — один раз.
    pub fn take_load(&mut self) -> Option<(std::path::PathBuf, String)> {
        self.load_request.take()
    }

    /// Просьба окна сохранения — один раз.
    pub fn take_save(&mut self) -> Option<(String, Option<String>)> {
        self.save_request.take()
    }

    /// И у быстрой загрузки, и у списка один и тот же вопрос о модах.
    fn check_load(&mut self, path: std::path::PathBuf, pilot: String) {
        let lacks = super::mods::save_lacks(&path);
        if lacks.is_empty() {
            self.load_request = Some((path, pilot));
            self.save_win = None;
            return;
        }
        let t = super::mods::lacks_text(&lacks);
        if let Some(m) = MsgBox::open(
            &mut self.res,
            self.menu_size,
            &t,
            Icon::Question,
            true,
            false,
        ) {
            self.save_ask = Some(m);
            self.load_ask = Some((path, pilot));
        }
    }

    /// Ответ на вопрос «удалить сейв»: «да» — файл удаляется, список заново; на вопрос о модах — загрузка.
    fn save_ask_answer(&mut self, a: Answer) {
        self.save_ask = None;
        if let Some(request) = self.load_ask.take() {
            if a == Answer::Yes {
                self.load_request = Some(request);
                self.save_win = None;
            }
            return;
        }
        if a == Answer::Yes
            && let Some((f, s)) = self.save_win.as_mut()
            && let Err(e) = s.delete(f, &self.res)
        {
            self.save_ask =
                MsgBox::open(&mut self.res, self.menu_size, &e, Icon::Error, false, false);
        }
    }

    /// Ответ окна сохранения: закрыть, сохранить или загрузить (окно закрывается), вопрос «удалить».
    fn save_win_out(&mut self, out: Option<super::save_load::Out>) {
        match out {
            Some(super::save_load::Out::AskDelete) => {
                let Some((_, s)) = self.save_win.as_ref() else {
                    return;
                };
                let t = s.delete_text(&self.res);
                self.save_ask = MsgBox::open(
                    &mut self.res,
                    self.menu_size,
                    &t,
                    Icon::Question,
                    true,
                    false,
                );
            }
            Some(super::save_load::Out::Close) => self.save_win = None,
            Some(super::save_load::Out::Save { name, replace }) => {
                self.save_request = Some((name, replace));
                self.save_win = None;
            }
            Some(super::save_load::Out::Load(path)) => {
                let pilot = self
                    .save_win
                    .as_ref()
                    .and_then(|(_, s)| s.selected_pilot())
                    .unwrap_or_default();
                self.check_load(path, pilot);
            }
            _ => {}
        }
    }

    /// Поверх меню игры — вопрос или сообщение.
    pub fn game_menu_asking(&self) -> bool {
        self.game_menu
            .as_ref()
            .is_some_and(super::game_menu::GameMenu::asking)
    }

    /// Кадр меню игры и пути звуков его кнопок.
    /// Уведомления о достижениях — слой −1000, поверх всех экранов, на любом экране.
    pub fn ach_toasts_draw(&mut self, gfx: &mut Gfx, now: u64) -> Vec<Draw> {
        self.res.take_loaded(gfx);
        let (sw, sh) = gfx.size();
        let size = (sw as i32, sh as i32);
        self.ach_toasts.draw(&mut self.res, gfx, size, now)
    }

    pub fn game_menu_draw(&mut self, gfx: &mut Gfx, now: u64) -> (Vec<Draw>, Vec<String>) {
        self.res.take_loaded(gfx);
        let mut out = Vec::new();
        let mut keys = Vec::new();
        if let Some((f, j)) = self.jump.as_mut() {
            if j.film.is_some() {
                out.extend(j.draw_film(gfx, f.size, now));
            } else {
                out.extend(f.draw(&mut self.res, gfx, now));
            }
        }
        if let Some((f, _)) = self.game_load.as_mut() {
            out.extend(f.draw(&mut self.res, gfx, now));
        }
        if let Some((f, _)) = self.space_load.as_mut() {
            out.extend(f.draw(&mut self.res, gfx, now));
        }
        // Ролик заявки скрипта — на весь экран над всем прочим (кадр непрозрачный, под ним ничего не видно).
        if let Some(v) = self.script_video.as_mut() {
            let size = gfx.size();
            let screen = crate::forms::Rect::new(0, 0, size.0 as i32, size.1 as i32);
            let area = if v.ship {
                self.form
                    .as_ref()
                    .and_then(|f| f.find("Film").map(|id| f.nodes[id].rect))
                    .filter(|r| r.w > 0 && r.h > 0)
                    .unwrap_or(screen)
            } else {
                screen
            };
            out.extend(v.draw(gfx, area, now));
            return (out, keys);
        }
        if let Some((f, e)) = self.game_end.as_mut() {
            e.tick(f, &self.res, now);
            out.extend(f.draw(&mut self.res, gfx, now));
            f.events.retain(|e| match e {
                Event::Sound(k) => {
                    keys.push(k.clone());
                    false
                }
                Event::Click(_) => true,
            });
        }
        if let Some((f, _)) = self.intro.as_mut() {
            out.extend(f.draw(&mut self.res, gfx, now));
            f.events.retain(|e| match e {
                Event::Sound(k) => {
                    keys.push(k.clone());
                    false
                }
                Event::Click(_) => true,
            });
        }
        if let Some(m) = self.game_menu.as_mut() {
            // Изменения элементов скриптами модов.
            m.form.apply_ui_with(&self.ui_over, &mut self.res);
            out.extend(m.draw(&mut self.res, gfx, now));
            keys.extend(m.take_sounds());
        }
        if let Some((f, s)) = self.save_win.as_mut() {
            let dir = super::save_load::save_dir();
            s.leave_tick(f, &self.res, crate::leaving::coming(), dir);
            s.sb_tick(f, now);
            s.upload(f, gfx);
            out.extend(f.draw(&mut self.res, gfx, now));
            f.events.retain(|e| match e {
                Event::Sound(k) => {
                    keys.push(k.clone());
                    false
                }
                Event::Click(_) => true,
            });
        }
        if let Some(m) = self.save_ask.as_ref() {
            out.extend(m.form.draw(&mut self.res, gfx, now));
        }
        if let Some((f, w)) = self.sub_win.as_mut() {
            if let SubWin::Settings(s) = w {
                s.help(f);
                s.sb_tick(f, now);
            }
            out.extend(f.draw(&mut self.res, gfx, now));
            f.events.retain(|e| match e {
                Event::Sound(k) => {
                    keys.push(k.clone());
                    false
                }
                Event::Click(_) => true,
            });
        }
        if let Some(m) = self.sub_msg.as_ref() {
            out.extend(m.form.draw(&mut self.res, gfx, now));
        }
        if let Some((m, _)) = self.quick.as_ref() {
            out.extend(m.form.draw(&mut self.res, gfx, now));
        }
        if let Some(w) = self.script_win.as_mut() {
            w.tick(now);
            out.extend(w.form().draw(&mut self.res, gfx, now));
        }
        let sounds = keys.iter().filter_map(|k| self.res.path(k)).collect();
        (out, sounds)
    }

    pub fn game_menu_mouse_move(&mut self, x: i32, y: i32) {
        if let Some(w) = self.script_win.as_mut() {
            w.mouse_move(x, y);
        } else if let Some((f, _)) = self.intro.as_mut() {
            f.mouse_move(x, y);
        } else if let Some((m, _)) = self.quick.as_mut() {
            m.mouse_move(x, y);
        } else if let Some(m) = self.sub_msg.as_mut() {
            m.mouse_move(x, y);
        } else if let Some((f, w)) = self.sub_win.as_mut() {
            f.mouse_move(x, y);
            if let SubWin::Settings(s) = w {
                s.mouse_move(f, x, y);
            }
        } else if let Some(m) = self.save_ask.as_mut() {
            m.mouse_move(x, y);
        } else if let Some((f, s)) = self.save_win.as_mut() {
            f.mouse_move(x, y);
            s.mouse_move(f, x, y);
        } else if let Some((f, _)) = self.game_end.as_mut() {
            f.mouse_move(x, y);
        } else if let Some(m) = self.game_menu.as_mut() {
            m.mouse_move(x, y);
        }
    }

    /// Окно сохранения открыто и превью не показано — петля помех.
    pub fn save_loop(&self) -> bool {
        self.save_win.as_ref().is_some_and(|(_, s)| s.looping())
    }

    pub fn game_menu_mouse_down(&mut self) {
        if let Some(w) = self.script_win.as_mut() {
            w.mouse_down();
        } else if let Some((f, _)) = self.intro.as_mut() {
            f.mouse_down();
        } else if let Some((m, _)) = self.quick.as_mut() {
            m.mouse_down();
        } else if let Some(m) = self.sub_msg.as_mut() {
            m.mouse_down();
        } else if let Some((f, w)) = self.sub_win.as_mut() {
            f.mouse_down();
            if let SubWin::Settings(s) = w {
                s.mouse_down(f);
            }
        } else if let Some(m) = self.save_ask.as_mut() {
            m.mouse_down();
        } else if let Some((f, s)) = self.save_win.as_mut() {
            f.mouse_down();
            // Полоса прокрутки взяла мышь — строкам нажатия нет, как в главном меню.
            if !s.mouse_down(f) && f.hover.is_none() {
                s.row_down(f);
            }
        } else if let Some((f, _)) = self.game_end.as_mut() {
            f.mouse_down();
        } else if let Some(m) = self.game_menu.as_mut() {
            m.mouse_down();
        }
    }

    /// Окно программы потеряло фокус: отпускания кнопки мыши здесь уже не услышат. Ползунки, полосы и взятое отпущены,
    /// повтор шага кончен, нажатая кнопка не щёлкает.
    pub fn release_mouse(&mut self) {
        super::pquest::bars_up(&mut self.quest_bars);
        if let Some(f) = self.quest_form.as_mut() {
            f.release_mouse();
        }
        if let Some((f, s)) = self.save_win.as_mut() {
            s.release_mouse(f);
        }
        if let Some(m) = self.save_ask.as_mut() {
            m.form.release_mouse();
        }
        if let Some((_, SubWin::Settings(s))) = self.sub_win.as_mut() {
            s.release();
        }
        self.step_hold = None;
        self.ship_grabbed = false;
        if let Some(c) = self.count.as_mut() {
            c.drag = false;
            c.form.release_mouse();
        }
        if let Some(f) = self.form.as_mut() {
            self.shop.right(f, false);
            f.release_mouse();
        }
        for sb in [
            &mut self.talk_sb,
            &mut self.ans_sb,
            &mut self.info_sb,
            &mut self.add_info_sb,
        ] {
            sb.up();
        }
    }

    /// Отпускание над меню игры: «Продолжить», «Выход» и «Сохранить» закрывают меню; над окном сохранения — его кнопки
    /// и строки.
    pub fn game_menu_mouse_up(&mut self) -> Option<super::game_menu::Out> {
        if let Some(w) = self.script_win.as_mut() {
            let a = w.mouse_up();
            self.script_answer(a);
            return None;
        }
        if let Some((f, i)) = self.intro.as_mut() {
            f.mouse_up();
            let mut clicks = Vec::new();
            f.events.retain(|e| match e {
                Event::Click(n) => {
                    clicks.push(n.clone());
                    false
                }
                Event::Sound(_) => true,
            });
            if i.click(&clicks) {
                self.intro_close();
            }
            return None;
        }
        if let Some((m, _)) = self.quick.as_mut() {
            if let Some(a) = m.mouse_up() {
                self.quick_answer(a);
            }
            return None;
        }
        if let Some(m) = self.sub_msg.as_mut() {
            if m.mouse_up().is_some() {
                self.sub_msg = None;
            }
            return None;
        }
        if let Some((f, w)) = self.sub_win.as_mut() {
            f.mouse_up();
            let mut clicks = Vec::new();
            f.events.retain(|e| match e {
                Event::Click(n) => {
                    clicks.push(n.clone());
                    false
                }
                Event::Sound(_) => true,
            });
            match w {
                SubWin::Settings(s) => {
                    let out = s.mouse_up(f, &clicks);
                    self.settings_out(out);
                }
                SubWin::Ach(_) => {
                    if clicks.iter().any(|n| {
                        matches!(
                            n.as_str(),
                            "Close" | "ButClose" | "ButExit" | "Exit" | "Cancel" | "ButCancel"
                        )
                    }) {
                        self.sub_win = None;
                    }
                }
            }
            return None;
        }
        if let Some(m) = self.save_ask.as_mut() {
            if let Some(a) = m.mouse_up() {
                self.save_ask_answer(a);
            }
            return None;
        }
        if let Some((f, s)) = self.save_win.as_mut() {
            f.mouse_up();
            let mut clicks = Vec::new();
            f.events.retain(|e| match e {
                Event::Click(n) => {
                    clicks.push(n.clone());
                    false
                }
                Event::Sound(_) => true,
            });
            // Была нажата полоса прокрутки — отпускание только ей.
            if s.sb_up() {
                return None;
            }
            let out = s.mouse_up(f, &clicks);
            self.save_win_out(out);
            return None;
        }
        if let Some((f, e)) = self.game_end.as_mut() {
            f.mouse_up();
            let mut clicks = Vec::new();
            f.events.retain(|e| match e {
                Event::Click(n) => {
                    clicks.push(n.clone());
                    false
                }
                Event::Sound(_) => true,
            });
            self.end_out = e.click(&clicks).or(self.end_out);
            return None;
        }
        let out = self.game_menu.as_mut()?.mouse_up(&mut self.res);
        if out.is_some() {
            self.menu_code();
            self.game_menu = None;
            self.menu_closed(out);
        }
        out
    }

    /// Меню игры закрыто с выбором `out`: для затемнения под окном сохранения и загрузки ([`Self::shade_under`]).
    fn menu_closed(&mut self, out: Option<super::game_menu::Out>) {
        use super::game_menu::Out;
        self.menu_saved = matches!(out, Some(Out::Save | Out::Load));
    }

    /// Колесо над окном сохранения.
    pub fn game_menu_wheel(&mut self, lines: i32) {
        if let Some(w) = self.script_win.as_mut() {
            w.wheel(lines);
        } else if let Some((f, w)) = self.sub_win.as_mut() {
            match w {
                SubWin::Settings(s) => s.wheel(f, lines),
                SubWin::Ach(a) => a.wheel(f, lines),
            }
        } else if self.save_ask.is_none()
            && let Some((f, s)) = self.save_win.as_mut()
        {
            s.wheel(f, lines);
        }
    }

    /// Клавиша меню игры (`Escape`, `Enter`, `F2`, `F3`, буква в нижнем регистре); у окна сохранения — ещё
    /// `Backspace`, стрелки и текст `text` для поля имени.
    pub fn game_menu_key(&mut self, code: &str, text: &str) -> Option<super::game_menu::Out> {
        if self.script_win.is_some() {
            let m = self.script_mods;
            self.script_key(code, text, m.0, m.1);
            return None;
        }
        if let Some((_, i)) = self.intro.as_ref() {
            if i.key(code) {
                self.intro_close();
            }
            return None;
        }
        if let Some((m, _)) = self.quick.as_ref() {
            if let Some(a) = m.key(code) {
                self.quick_answer(a);
            }
            return None;
        }
        if let Some(m) = self.sub_msg.as_ref() {
            if m.key(code).is_some() {
                self.sub_msg = None;
            }
            return None;
        }
        if let Some((f, w)) = self.sub_win.as_mut() {
            match w {
                // Поле строки в работе (пароль партии, адрес сервера) забирает клавиши, как в главном меню.
                SubWin::Settings(s) => {
                    if !s.edit_key(f, code, text, self.script_mods.0) {
                        let out = s.key(code);
                        self.settings_out(out);
                    }
                }
                SubWin::Ach(a) => {
                    if a.key(f, code) {
                        self.sub_win = None;
                    }
                }
            }
            return None;
        }
        if let Some(m) = self.save_ask.as_ref() {
            if let Some(a) = m.key(code) {
                self.save_ask_answer(a);
            }
            return None;
        }
        if let Some((f, s)) = self.save_win.as_mut() {
            let out = s.key_text(f, code, text);
            self.save_win_out(out);
            return None;
        }
        if let Some((_, e)) = self.game_end.as_ref() {
            self.end_out = e.key(code).or(self.end_out);
            return None;
        }
        // У загрузки клавиш нет. В перелёте клавиши могут идти меню поверх него.
        if self.game_load.is_some() || self.space_load.is_some() {
            return None;
        }
        let out = self.game_menu.as_mut()?.key(&mut self.res, code);
        if out.is_some() {
            self.menu_code();
            self.game_menu = None;
            self.menu_closed(out);
        }
        out
    }

    pub fn close(&mut self) {
        self.set_space_card(None);
        self.drop_held();
        if !self.screen.is_empty() {
            self.screen_sound("");
            let old = std::mem::take(&mut self.screen);
            self.form_events(&old, false);
            if old == "Ship" {
                self.ship_closed = self.form.take();
            }
        }
        self.form = None;
        self.count = None;
        self.msg = None;
        self.ship_refit = false;
        // «Нет» вопроса уходит вместе с ним: иначе его отправило бы следующее окно.
        self.msg_no.clear();
        self.station_ship_wait = false;
        self.face = None;
        self.cham = None;
        self.pending_hulls = 0;
        self.space = false;
        self.over_arcade = false;
        self.space_script = false;
        self.under = None;
        self.at_station = false;
        self.ship_trade = None;
        self.trade_refusals = None;
        self.rewards_win = None;
        self.scan = None;
        self.screen.clear();
    }

    /// Мир заменён целиком: экран прежнего закрыт, его события и предмет из руки новому миру не шлются.
    pub fn drop_world(&mut self) {
        self.goods_accepted.clear();
        self.wild.forget();
        self.search.forget();
        if self.is_open() {
            self.close();
        }
        self.script_out.clear();
        self.out.clear();
        self.msg_del = None;
        self.msg_del_ident = 0;
        self.msg_del_queue.clear();
        self.msg_sounds.clear();
        self.msgs_seen = false;
        self.hud_msgs = None;
        self.messages.clear();
        self.msgs.clear();
        self.quests.clear();
        self.esc_out.clear();
        self.ui_keys.clear();
    }

    /// Вход в экран `screen` или уход с него (`open`) — команды событий скриптов 24 / 25: экраны
    /// планеты и станции по виду, экран корабля — свой корабль, сканер — 25 сканируемому (вход в сканер — команда
    /// скана).
    fn form_events(&mut self, screen: &str, open: bool) {
        use mv_proto::form as f;
        if !open {
            self.close_hover_code(screen);
        }
        // Торговля с кораблём в космосе — окно разговора, не рынок: 25 и 24 шлёт мир ([`Self::market_again`]).
        if self.ship_trade.is_some() {
            return;
        }
        let form = match screen {
            "Planet" => f::PLANET,
            "PlanetNO" => {
                // Уход с экрана: зонд из руки — на место.
                if !open {
                    let back = self.wild.give_back();
                    self.script_out.extend(back.map(UiCmd::Wild));
                }
                f::DEAD_PLANET
            }
            "EquipmentShop" => f::SHOP,
            "GoodsShop" => f::MARKET,
            "Hangar" => f::HANGAR,
            "Info" => f::INFO_CENTER,
            "Gov" => f::GOV,
            "RuinsTalk" => f::RUINS_TALK,
            "Ship" => {
                let mode = if open { f::SHIP_OPEN } else { f::SHIP_CLOSE };
                let ship = self.station_ship;
                // Уход с экрана любым путём: взятое в руку возвращается.
                if !open {
                    let back = self.ship.give_back();
                    self.script_out.extend(back.into_iter().map(ui_cmd));
                }
                self.script_out.push(UiCmd::ShipForm { ship, mode });
                return;
            }
            "Scaner" => {
                if let (false, Some(v)) = (open, self.scan.as_ref()) {
                    self.script_out.push(UiCmd::ScanClose { ship: v.ship });
                }
                return;
            }
            _ => return,
        };
        self.script_out.push(UiCmd::Form { form, open });
    }

    /// Число `0…n−1` генератора интерфейса клиента (xorshift; мир не трогает).
    fn ui_rand(&mut self, n: u32) -> u32 {
        super::form_sound::rand_below(&mut self.ui_rng, n)
    }

    /// Раздел звуков экрана: раса планеты + 1 (1…5), у главной пиратской и без планеты — 0.
    pub fn set_sound_section(&mut self, section: i32) {
        self.snd_section = section;
    }

    /// Игрок на главной пиратской планете (признак — из описания звёзд).
    pub fn set_main_pirate(&mut self, main: bool) {
        if self.view.main_pirate != main {
            self.view.main_pirate = main;
            self.refill();
        }
    }

    /// Смена экрана: `Close` прежнего, `Open` нового, группы нового — с начала; часы панели
    /// космоса — тоже с начала (её группы молчат, пока открыт экран планеты, и пропущенное не догоняют).
    ///
    /// Экран корабля звучит, только пока включены «звуки перехода»: их включает каждое открытие,
    /// кроме открытия из аркады, а первая перестройка экрана выключает.
    fn screen_sound(&mut self, screen: &str) {
        let close = self.snd.close.take();
        if let Some(k) = close.filter(|_| self.screen != "Ship" || self.ship_trans) {
            self.snd_out.push(k);
        }
        if screen == "Ship" {
            self.ship_trans |= !self.over_arcade;
            (self.ship_trans_was, self.ship_trans_use) = (false, false);
            self.ship_visit += 1;
            self.ship_pending = 0;
        }
        self.snd = if screen.is_empty() {
            Default::default()
        } else {
            super::form_sound::FormSound::load(&self.res.cfg.main, screen)
        };
        if let Some(k) = self.snd.open.clone()
            && (screen != "Ship" || self.ship_trans)
        {
            self.snd_out.push(k);
        }
        if let Some(h) = self.hud_snd.as_mut() {
            h.reset();
        }
    }

    /// Команда экрана корабля уходит серверу: перестройка выключает звуки перехода. Итог — номер
    /// посещения для [`Self::ship_result`]; `None` — команда экран не перестраивает.
    pub fn ship_sent(&mut self, c: &UiCmd) -> Option<u32> {
        // В гипере и перед аркадным боем места схемы и трюм только перерисовываются.
        let own = !self.over_arcade
            || matches!(
                c,
                UiCmd::Drop { .. } | UiCmd::DropGoods { .. } | UiCmd::Chameleon { .. }
            );
        // «Полному ремонту» платить не за что — перестройки нет.
        let idle = matches!(*c, UiCmd::RepairAll { nodes, .. } if !self.full_repair_pays(nodes));
        if self.screen != "Ship" || !own || idle || !ship_rebuilds(c, &self.ship_view) {
            return None;
        }
        self.ship_trans_was |= std::mem::take(&mut self.ship_trans);
        self.ship_trans_use = false;
        self.ship_pending += 1;
        Some(self.ship_visit)
    }

    /// Ответ сервера на команду с перестройкой, где бы игрок ни был: отказ — экран не
    /// перестраивался, признак возвращается; удача выключает его окончательно.
    pub fn ship_result(&mut self, visit: u32, ok: bool) {
        if visit != self.ship_visit {
            return;
        }
        self.ship_pending = self.ship_pending.saturating_sub(1);
        if ok {
            self.ship_rebuilt();
            self.ship.card_again = true;
        } else {
            self.ship_trans |= std::mem::take(&mut self.ship_trans_was);
        }
    }

    /// Экран корабля перестроен: звуков перехода нет до следующего открытия.
    fn ship_rebuilt(&mut self) {
        self.ship_trans = false;
        self.ship_trans_was = false;
        self.ship_trans_use = false;
    }

    /// Экран товаров «космос» с кораблём-собеседником: левая колонка — его трюм и цены от
    /// сервера, правая — трюм игрока; нижней панели нет, имя и портреты — собеседника.
    pub fn open_ship_trade(
        &mut self,
        size: (i32, i32),
        name: &str,
        partner: trade_form::Partner,
        t: &mv_proto::ShipTradeInfo,
        me: &MeView,
    ) {
        self.close();
        self.space = true;
        self.trade_partner = partner;
        self.ship_trade = Some((name.to_string(), t.clone()));
        self.set_ship_trade(t, me);
        self.open("GoodsShop", size);
    }

    /// Другой мир (вход, загрузка, откат): полоса трюма начнётся с порядка сервера.
    pub fn hold_reset(&mut self) {
        self.ship.hold_reset();
        self.noted = None;
        self.msg_read.clear();
        self.hide_item_card();
    }

    /// Порядок полосы трюма экрана корабля, если он поменялся, — серверу.
    fn hold_sync(&mut self) {
        if let Some(cells) = self.ship.hold_cells().filter(|c| *c != self.hold_sent) {
            self.hold_sent.clone_from(&cells);
            self.script_out.push(UiCmd::HoldOrder(cells));
        }
    }

    /// Зонд уложен щелчком в ячейку полосы панели исследования: зонды полосы трюма экрана
    /// корабля — в том же порядке, ячейки те же.
    fn probes_laid(&mut self) -> Option<UiCmd> {
        if !std::mem::take(&mut self.wild.laid) {
            return None;
        }
        let cells = self.wild.lay(&self.hold_sent);
        if cells == self.hold_sent {
            return None;
        }
        self.wild.set_order(&cells, false);
        // Экран корабля начнёт полосу с этого порядка.
        self.ship.hold_reset();
        self.ship_view.order.clone_from(&cells);
        self.hold_sent.clone_from(&cells);
        Some(UiCmd::HoldOrder(cells))
    }

    /// Новые цены и трюмы после сделки (сервер шлёт окно заново).
    pub fn set_ship_trade(&mut self, t: &mv_proto::ShipTradeInfo, me: &MeView) {
        self.view.money = u64::from(me.money);
        self.view.debt = me.debt;
        self.view.free = i64::from(me.free_space);
        for k in 0..8 {
            let g = t.goods.get(k).copied().unwrap_or_default();
            let cargo = me.cargo.get(k);
            self.view.goods[k] = Good {
                stock: g.count,
                hold: cargo.map_or(0, |c| c.count),
                buy: g.buy,
                sell: g.sell,
                base_stock: g.count,
                min_price: 0,
                max_price: 0,
                avg_cost: cargo.map_or(0, |c| c.cost.checked_div(c.count).unwrap_or(0)),
                illegal: false,
            };
        }
        if let Some((_, l)) = self.ship_trade.as_mut() {
            l.clone_from(t);
        }
        self.count = None;
        self.refill();
    }

    /// Открыт экран товаров «космос».
    pub fn is_ship_trade(&self) -> bool {
        self.ship_trade.is_some()
    }

    /// Экран корабля в космосе (`PM_Ship`, клавиша `S`): склад по `storage_any`, без города и прежнего экрана под ним —
    /// вид системы ×0,5 рисует игра.
    pub fn open_space_ship(&mut self, size: (i32, i32), over_arcade: bool) {
        self.close();
        self.over_arcade = over_arcade;
        self.space = true;
        self.ship_back.clear();
        self.open("Ship", size);
    }

    /// Экран сканера `ML.Scaner` в космосе: корабль цели только для просмотра; под ним, как у
    /// экрана корабля в космосе, — вид системы (рисует игра).
    pub fn open_scan(&mut self, size: (i32, i32), v: mv_proto::ScanView) {
        self.close();
        self.space = true;
        self.scan = Some(Box::new(v));
        self.open("Scaner", size);
    }

    /// Экран сканера из ангара: ангар закрыт, под сканером его застывший кадр; выход открывает ангар
    /// заново, как при входе. Ангар уже закрыт — `false`.
    pub fn open_scan_over(&mut self, v: mv_proto::ScanView) -> bool {
        if self.screen != "Hangar" {
            return false;
        }
        let Some(size) = self.form.as_ref().map(|f| f.size) else {
            return false;
        };
        self.scan = Some(Box::new(v));
        self.ship_back = self.screen.clone();
        self.open("Scaner", size);
        self.is_scan()
    }

    /// Выход с экрана сканера: на вид системы, а открытый из ангара — в ангар. `true` — вид системы.
    fn close_scan(&mut self) -> bool {
        if self.return_child(1) {
            return self.form.is_none();
        }
        if self.space {
            self.close();
            return true;
        }
        let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
        self.open_ship_back(size);
        self.scan = None;
        false
    }

    /// Открыт экран сканера.
    pub fn is_scan(&self) -> bool {
        self.screen == "Scaner"
    }

    pub fn settled(&self) -> bool {
        self.res.settled()
    }

    /// Сохраняем часы до открытия экрана. Лист портрета может прийти позже.
    pub(crate) fn begin_frame(&mut self, now_ms: u64) {
        self.now = now_ms;
        self.fps.tick(now_ms);
    }

    /// Бизнес-центр закрыл раздел из-за просрочек.
    fn debt_denies(&self, screen: &str) -> bool {
        self.at_station
            && self.debt_no_access
            && self.ship_trade.is_none()
            && matches!(screen, "GoodsShop" | "EquipmentShop" | "Info")
    }

    /// Закрыть экран корабля: назад туда, откуда открыли; закрытый за это время раздел станции — к её разговору.
    fn open_ship_back(&mut self, size: (i32, i32)) {
        let back = std::mem::take(&mut self.ship_back);
        let to = match back.as_str() {
            "" => "Planet",
            s if self.debt_denies(s) => "RuinsTalk",
            s => s,
        };
        self.open(to, size);
    }

    /// Открыть экран планеты по имени (`GoodsShop`, `Planet`, …) под размер окна.
    pub fn open(&mut self, screen: &str, size: (i32, i32)) {
        // Только вход: открытый раздел перестраивается под новый размер окна и после второй просрочки.
        if screen != self.screen && self.debt_denies(screen) {
            if let Some(text) = build::lang(&self.res.cfg, "FormRuins.BK.DebtNoAccess") {
                self.msg = MsgBox::open(&mut self.res, size, &text, Icon::Warning, false, false)
                    .map(|m| (m, vec![]));
            }
            return;
        }
        // «Война» и главная пиратская: экран планеты при открытии сразу уводит к правительству ([`Self::open_past_planet`]).
        if screen == "Planet"
            && !matches!(self.screen.as_str(), "" | "Planet" | "Ship")
            && !self.space
            && !self.at_station
            && (self.war_lock || self.view.main_pirate)
        {
            let old = std::mem::take(&mut self.screen);
            self.form_events(&old, false);
            self.open_past_planet(size);
            return;
        }
        self.open_over(screen, size, false);
    }

    /// Правительство сразу после экрана планеты, который при открытии уводит дальше: события 24 у него нет, 25 есть.
    pub fn open_past_planet(&mut self, size: (i32, i32)) {
        self.form_events("Planet", false);
        self.open_over("Gov", size, false);
    }

    fn layout_screen(&self, f: &mut Form, screen: &str, size: (i32, i32)) {
        let res = &self.res;
        f.layout(size.0, size.1, &|k| res.frame(k));
        // У станции внизу кнопки разделов `PR_*` вместо `PP_*`.
        if self.at_station {
            f.set_active("PanelPlanet", false);
            f.set_active("PanelRuins", true);
        }
        // Шторки перехода код экрана открывает после загрузки.
        f.set_active("PanelLoad", false);
        if screen == "Ship" {
            for n in &mut f.nodes {
                if n.kind == crate::forms::Kind::Button
                    && ["PM_", "PP_", "PR_"].iter().any(|p| n.name.starts_with(p))
                {
                    n.p.insert("MvInert".into(), "True".into());
                }
            }
        }
    }

    /// Перестраиваем привязки без повторного входа в раздел и без отмены операции.
    fn resize_screen(&mut self, size: (i32, i32)) {
        let Some(mut f) = build::build(&self.res.cfg, &self.screen) else {
            return;
        };
        self.layout_screen(&mut f, &self.screen, size);
        if let Some(old) = self.form.as_mut() {
            f.mouse = old.mouse;
            f.events.append(&mut old.events);
        }
        self.form = Some(f);
        self.refill();
        self.shop_rehover();
        if let Some(c) = self.count.as_mut() {
            c.form.layout(size.0, size.1, &|k| self.res.frame(k));
            count_show(c);
            let buy = c.buy;
            self.goods_destination(Some(buy));
        }
        if let Some((msg, _)) = self.msg.as_mut() {
            msg.fit_screen(&mut self.res, size);
        }
    }

    fn open_over(&mut self, screen: &str, size: (i32, i32), custom: bool) {
        let Some(mut f) = build::build(&self.res.cfg, screen) else {
            return;
        };
        if matches!(screen, "Ship" | "Scaner") {
            self.ship.reset_ring();
            // Кольцо в центре схемы при каждом открытии — с первого кадра.
            for k in ["CenterNormalAnim", "CenterDamageAnim"] {
                self.res.anim_restart(screen, k);
            }
        }
        self.hangar_locked = false;
        self.card_key = None;
        if screen != self.screen {
            self.deal = None;
            self.talk_gate.open();
        }
        // Звуки прежней формы — щелчок кнопки, которая и сменила экран (крестик корабля, кнопки разделов): форма
        // сейчас заменится, и без этого `ButtonClick` пропадал.
        let mut keys = Vec::new();
        if let Some(old) = self.form.as_mut() {
            old.events.retain(|e| match e {
                Event::Sound(k) => {
                    keys.push(k.clone());
                    false
                }
                _ => true,
            });
        }
        self.snd_out.extend(keys);
        // Возврат с экрана корабля на планете с враждебным отношением («война», видимое `< 10`) — не на прежний экран,
        // а к правительству.
        if self.screen == "Ship"
            && !self.space
            && !self.at_station
            && !matches!(screen, "Ship" | "Gov")
            && self.at_war()
        {
            return self.open("Gov", size);
        }
        // Экран корабля закрыл код, который его и открыл, — разговор под ним стоит посреди ответа.
        let quiet =
            self.screen == "Ship" && screen != "Ship" && std::mem::take(&mut self.ship_by_script);
        self.resume_gov |= quiet && screen == "Gov";
        let from_ship = self.screen == "Ship" && !self.space && screen != "Ship";
        // Портрет правительства и станции: открытие экрана — сразу «речь»; возврат с экрана
        // корабля к тому же разговору — отметка, она ждёт конца текущего круга (под кораблём он стоял — `under`).
        let away = (self.under.as_ref()).map_or(0, |(_, at)| self.now.saturating_sub(*at));
        match screen {
            "Gov" if self.screen != screen => {
                if from_ship && self.gov_portrait.is_open() {
                    self.gov_portrait.resume(away);
                } else {
                    self.gov_portrait = gov::Portrait::speak(self.now);
                }
            }
            "RuinsTalk" if self.screen != screen => {
                if from_ship && self.station_portrait.is_open() {
                    self.station_portrait.resume(away);
                } else {
                    self.station_portrait = super::station::Portrait::opened(
                        self.now,
                        super::settings::live().anim_gov,
                    );
                }
            }
            "Gov" | "RuinsTalk" | "Ship" => {}
            _ if custom => {}
            _ => {
                self.gov_portrait = Default::default();
                self.station_portrait = Default::default();
            }
        }
        // Вход в ангар, и возврат из сканера: ворота с начала; при «анимации ангара» — звук
        // `Sound.HangarOpen`.
        if screen == "Hangar" && from_ship {
            self.hangar_me_fade = Some(0);
            self.hangar_fade_t = self.now.max(1);
        } else if screen == "Hangar" && self.screen != "Hangar" {
            self.hangar_me_fade = super::settings::live().anim_hangar.then_some(0);
            self.hangar_anim = Some(hangar::HangarAnim::new(self.now));
            let mut rng = self.ui_rng;
            self.hangar_priority =
                super::pilot::hangar_order(&mut |n| super::form_sound::rand_below(&mut rng, n));
            self.ui_rng = rng;
            // При выключенной анимации показываем занятые места сразу.
            self.hangar_fade = Default::default();
            self.hangar_fade_t = self.hangar_me_fade.map_or(0, |_| self.now.max(1));
            if super::settings::live().anim_hangar {
                self.snd_out.push("Sound.HangarOpen".into());
            }
        }
        if matches!(screen, "Planet" | "RuinsTalk") {
            self.prefetch(size);
        }
        // Вход к правительству (не перестройка под новый размер окна): разговор с начала, сервер сдаёт готовое задание
        // и отвечает.
        // Уход с экрана корабля станции не в разговор — сервер его закрывает так же, разговором заново: иначе
        // команды других экранов (продажа в магазине) шли бы станции.
        if self.screen == "Ship"
            && screen != "Ship"
            && self.station_pilot.take().is_some()
            && !quiet
            && screen != "RuinsTalk"
            && !self
                .hangar_ships
                .iter()
                .any(|s| s.drone && Some(s.id) == self.station_ship)
        {
            self.out.push(UiCmd::TalkOpen);
        }
        if screen == "Ship" && self.screen != "Ship" {
            // Новый вход на экран корабля — рука пуста: предмет, оставшийся в руке при уходе, вернулся на место.
            self.ship.enter(self.station_ship);
            self.usability_sent = None;
            // В космосе и на мостике склада нет — задвинут (его ячейки ловят мышь и выключенными).
            let shelf = self.storage_any && !self.space && self.wild.view.is_none();
            self.ship.open_storage(shelf && !self.on_bridge());
            self.ship_fresh = true;
        }
        if screen == "Scaner" && self.screen != "Scaner" {
            self.scan_at = self.now;
            self.ship.card_again = true;
        }
        // Под кораблём и своим окном мода остаётся прежний экран.
        if matches!(screen, "Info" | "EquipmentShop")
            && self.on_bridge()
            && self.screen == "RuinsTalk"
        {
            // Кабина строится по ML.RuinsTalk с наложениями мода. Под
            // Инфоцентром и магазином остаётся только фон, без текста и кнопок разговора.
            self.under = self.form.take().map(|mut f| {
                f.set_active("PanelTalk", false);
                f.set_active("PanelMain", false);
                (f, self.now)
            });
        } else if (matches!(screen, "Ship" | "Scaner") || custom) && self.screen != screen {
            self.under = self.form.take().map(|f| (f, self.now));
        } else if !matches!(screen, "Ship" | "Scaner")
            && !custom
            && !(matches!(screen, "Info" | "EquipmentShop") && self.on_bridge())
        {
            self.under = None;
        }
        if screen == "Gov" && self.screen != "Gov" && !std::mem::take(&mut self.resume_gov) {
            self.gov_blank();
            self.out.push(UiCmd::GovOpen);
        }
        // Вход в магазин снаряжения: сервер раскладывает магазин места порядком ячеек. Возврат с экрана
        // корабля — не вход: ячейки прежние, пустая после покупки остаётся пустой.
        if screen == "EquipmentShop" && self.screen != "EquipmentShop" && !from_ship {
            self.shop.restart();
            self.out.push(UiCmd::ShopOpen);
        }
        // Станция: возврат к услугам из раздела — разговор заново (первый вход просит игра
        // по стыковке).
        if screen == "RuinsTalk" {
            if self.screen != "RuinsTalk" && !self.screen.is_empty() && !quiet && !self.on_bridge()
            {
                self.out.push(UiCmd::TalkOpen);
            }
            self.at_station = true;
        }
        self.layout_screen(&mut f, screen, size);
        if screen == "Info" && self.screen != "Ship" {
            self.tv.select(true, &mut self.ui_rng);
            self.info_top = 0;
            self.info_find = false;
        }
        if screen != self.screen {
            self.screen_sound(screen);
            let old = std::mem::take(&mut self.screen);
            self.form_events(&old, false);
            if old == "Ship" {
                self.hold_sync();
                // Номера мест зондов панели исследования — заново по полосе трюма.
                if screen == "PlanetNO" {
                    self.wild.set_order(&self.hold_sent, true);
                }
                self.station_ship = None;
                self.ship_closed = self.form.take();
            }
            if screen == "Ship" {
                self.ship_closed = None;
            }
            self.form_events(screen, true);
        }
        self.screen = screen.to_string();
        self.form = Some(f);
        if let Some(kept) = self.hover_kept.remove(screen)
            && let Some(f) = self.form.as_mut()
        {
            f.hover_restore(&kept);
        }
        self.count = None;
        self.refill();
    }

    /// События 58–60 зависят и от скриптов, чьё состояние не входит в снимок.
    pub fn refresh_hand(&mut self, reply: bool) {
        if !reply {
            self.usability_sent = None;
        }
    }

    /// Новые данные игрока: экран торговли перезаполняется; у магазина купленное
    /// оставляет пустую ячейку, сетка строится заново, только если набор поменялся иначе.
    pub fn update(&mut self, me: &MeView, planet: Option<&PlanetInfo>) {
        if let Some((_, face)) = &mut self.face {
            face.set_money(i64::from(me.money));
        }
        let old_money = self.view.money;
        self.gov_lock = me.goto_gov >= 2;
        self.limits = me.limits;
        self.war_lock = (me.planet.as_ref()).is_some_and(|d| d.relation < me.limits.arrest);
        let mut dealt = false;
        match trade_view(me, planet) {
            Some(v) => {
                let main = self.view.main_pirate;
                if self.deal.is_some_and(|k| self.view.goods[k] != v.goods[k]) {
                    self.deal = None;
                    dealt = true;
                }
                self.view = v;
                self.view.main_pirate = main;
            }
            // В космосе — только экран корабля, у станции — разговор: деньги и место — из вида игрока.
            None if self.space || self.at_station || me.wild.is_some() => {
                self.view.money = u64::from(me.money);
                self.view.debt = me.debt;
                self.view.free = i64::from(me.free_space);
            }
            None => return,
        }
        self.shop_view = shop_view(me, planet).unwrap_or_default();
        self.hangar_view = hangar::view(me).unwrap_or_default();
        // Экран корабля станции: корабль экрана — станция, деньги и склад — игрока.
        let drone = me.station_ship.as_ref().is_some_and(|v| {
            me.planet
                .as_ref()
                .is_some_and(|d| d.hangar.iter().any(|h| h.drone && h.id == v.ship))
        });
        let station = me
            .station_ship
            .as_ref()
            .filter(|_| self.at_station || drone || !self.space);
        let mut next_ship_view = match station {
            Some(s) => ship::station_view(me, s),
            None => ship::view(me),
        };
        // На мостике флагмана услуг места нет: правая кнопка — как в космосе.
        next_ship_view.service &= !self.on_bridge();
        // Ответ на сам запрос подсветки не должен вызвать следующий запрос по кругу.
        self.ship_view.usable.clone_from(&next_ship_view.usable);
        if self.ship_view != next_ship_view || self.station_ship != station.map(|s| s.ship) {
            self.usability_sent = None;
        }
        // Экран корабля перестраивает сообщение, в котором о корабле и пилоте ничего нового, — прокрутка сведений стоит.
        if self.ship_view == next_ship_view
            && self.pilot == me.pilot
            && let Some(f) = self.form.as_mut()
        {
            super::pilot::keep_add_info(f);
        }
        self.ship_view = next_ship_view;
        self.hold_sent.clone_from(&me.hold);
        // С места станции не снять двигатель и бак, у базы `CB` — и захват.
        self.ship.locked = match station {
            Some(_) if !drone && self.station.kind == "CB" => {
                vec![shop::TANK, shop::ENGINE, shop::HOOK]
            }
            Some(_) => vec![shop::TANK, shop::ENGINE],
            None => Vec::new(),
        };
        self.station_ship = station.map(|s| s.ship);
        self.ship.drone = drone;
        self.ship.script_ship = station.is_some_and(|s| {
            !drone
                && me.docked != Some(s.ship)
                && s.identity.as_ref().is_some_and(|i| i.fixed_rank.is_none())
        });
        self.my_ship = me.ship;
        self.hangar_me_no_scan = me.clicks.no_scan.contains(&me.ship);
        self.party_ach = me.achievements.clone();
        // Пилот станции: свободный опыт — игрока, звание 6.
        self.station_pilot = station.map(|s| mv_proto::PilotInfo {
            free_exp: me.pilot.free_exp,
            rank: if drone { 3 } else { 6 },
            char_name: if drone {
                s.name.clone()
            } else {
                s.pilot.char_name.clone()
            },
            rank_add: false,
            add_info: Vec::new(),
            ..s.pilot.clone()
        });
        if let Some(w) = self.rewards_win.as_mut()
            && self.screen == "Ship"
            && self.rewards_owner == self.station_ship.unwrap_or(self.my_ship)
        {
            let v = &self.ship_view;
            w.update(&mut self.res, &v.rewards, v.rewards_visible);
        }
        // Открылся силуэт анализатора при открытой панели исследования — `Sound.ProbeExplore`.
        if self.wild.update(me, planet) && self.screen == "PlanetNO" {
            self.snd_out.push("Sound.ProbeExplore".into());
        }
        // Снятый с орбиты зонд лёг в свою ячейку.
        if let Some(c) = self.probes_laid() {
            self.out.push(c);
        }
        self.pilot = me.pilot.clone();
        let messages_changed = self.screen == "EquipmentShop"
            && (self.quests != me.quests || !same_messages(&self.messages, &me.messages));
        self.quests = me.quests.clone();
        self.chameleon = me.chameleon;
        self.landed_on = me.landed_on;
        self.docked_at = me.docked;
        self.debt_no_access = me
            .planet
            .as_ref()
            .is_some_and(|d| d.debt_no_access && me.docked == Some(d.planet));
        self.set_messages(&me.messages);
        // Экран корабля открыт раньше, чем пришли данные игрока (вход сразу на экран корабля), — склад выдвигается по
        // ним. Дальше склад двигают только ручки и `Alt` + правая.
        if self.screen == "Ship"
            && std::mem::take(&mut self.ship_fresh)
            && me.storage_any
            && !self.storage_any
            && !self.space
            && !self.on_bridge()
            && me.wild.is_none()
        {
            self.ship.storage_out();
        }
        self.storage_any = me.storage_any;
        self.cur_star = me.star;
        self.rebuild_quest_texts();
        if let Some(d) = me.planet.as_ref() {
            self.news = d.news.clone();
        } else if !self.space_script && !self.on_bridge() {
            self.news.clear();
        }
        self.hangar_ships = me
            .planet
            .as_ref()
            .map(|d| d.hangar.clone())
            .unwrap_or_default();
        self.hangar_me = me.planet.as_ref().and_then(|d| d.hangar_me.clone());
        // Открываем только по ответу мира. При отказе остаёмся в ангаре.
        if drone && self.screen == "Hangar" && self.hangar_request == self.station_ship {
            self.hangar_request = None;
            let size = self.form.as_ref().map_or((1280, 720), |f| f.size);
            self.open_ship(size);
            return;
        }
        // Корабль станции пришёл — его экран поверх разговора: скриптам называется он, а не свой.
        if self.station_ship.is_some() && std::mem::take(&mut self.station_ship_wait) {
            let size = self.form.as_ref().map_or((1280, 720), |f| f.size);
            self.ship_back = "RuinsTalk".into();
            self.open("Ship", size);
            return;
        }
        if self.screen == "Gov" && old_money != self.view.money {
            self.gov_refresh_question();
        }
        let kept = self.screen == "EquipmentShop"
            && self
                .form
                .as_mut()
                .is_some_and(|f| self.shop.sync(f, &self.shop_view));
        if kept {
            self.panel_numbers();
            if messages_changed && let Some(f) = self.form.as_mut() {
                super::messages::fill(f, &self.msgs);
                super::messages::hover(f, &self.msgs, &mut self.res);
            }
        } else {
            self.refill();
            if self.screen == "EquipmentShop" {
                self.out.push(UiCmd::ShopOpen);
            }
        }
        self.recount();
        self.shop_rehover();
        // Своя сделка сделала планету враждебной — торговля закрывается, открывается правительство.
        if dealt && self.screen == "GoodsShop" && self.turn_to_gov() {
            self.msg = None;
        }
    }

    /// Конец хода или своя сделка на враждебной планете: вместо них — экран правительства.
    /// `true` — открыт он.
    pub fn turn_to_gov(&mut self) -> bool {
        if !self.at_war()
            || self.space
            || self.at_station
            || self.ship_trade.is_some()
            || self.wild.view.is_some()
            || matches!(self.screen.as_str(), "" | "Gov" | "PlanetNO" | "Scaner")
        {
            return false;
        }
        let size = self.form.as_ref().map_or((1280, 720), |f| f.size);
        self.open("Gov", size);
        true
    }

    fn shop_rehover(&mut self) {
        if self.screen != "EquipmentShop" {
            return;
        }
        let place = self
            .docked_at
            .map(|id| mv_proto::script_ref::SHIP | id)
            .or_else(|| self.landed_on.map(|id| mv_proto::script_ref::PLANET | id));
        let item = self.form.as_ref().and_then(|f| self.shop.item_under(f));
        self.card_seen(
            item.zip(place)
                .map(|(id, place)| (mv_proto::form::CARD_ITEM, id, 0, place)),
        );
        self.small = self.res.font("Font.2Small");
        let Some(f) = self.form.as_mut() else {
            return;
        };
        let res = &self.res;
        let small = self.small.clone();
        let measure = |t: &str, w: i32| match &small {
            Some(font) => (crate::forms::label::rows(font, t, w), font.line_height()),
            None => (0, 0),
        };
        self.shop.hover(
            f,
            &|k| build::lang(&res.cfg, k),
            &|k| res.frame(k),
            &measure,
        );
    }

    /// Витрина сменилась, пока открыто окно покупки: напарник купил раньше, казна или цены стали другими.
    /// Число в окне уменьшается до того, что есть; нет товара или денег — окно закрывается. То же у вопроса магазина о
    /// предмете, которого на витрине уже нет. Торговля с кораблём в космосе — по своим пределам, её это не касается.
    fn recount(&mut self) {
        if let Some((_, cmds)) = &self.msg
            && let [UiCmd::BuyItem { id, .. }] = cmds[..]
            && self.screen == "EquipmentShop"
        {
            let v = &self.shop_view;
            let sold = !v.items.iter().any(|i| i.id == id);
            // Корпус теперь обменяли бы, а не купили (или наоборот), цена другая, денег не хватает.
            let other = self.buy_text.as_ref().is_some_and(|was| {
                let cost = (v.items.iter().find(|i| i.id == id))
                    .map_or(0, |it| shop::price(it, v.money, v.hull_sell));
                let now = self.shop.question(id, &|k| build::lang(&self.res.cfg, k));
                u64::from(cost) > v.money || now.as_ref() != Some(was)
            });
            if sold || other {
                self.msg = None;
            }
        }
        if self.screen != "GoodsShop" || self.ship_trade.is_some() {
            return;
        }
        let Some(c) = self.count.as_mut() else {
            return;
        };
        let g = self.view.goods[c.kind];
        let now = if c.buy {
            Count::buy(&g, self.view.money, self.view.free)
        } else {
            Count::sell(&g)
        };
        if now.max == 0 || now.limit == 0 {
            self.count = None;
            self.goods_destination(None);
            return;
        }
        c.c.follow(now);
        count_show(c);
    }

    /// День мира: дата в нижней панели экранов планеты.
    pub fn set_day(&mut self, day: u32) {
        if day != self.day {
            self.day = day;
            self.hangar_locked = false;
            // Сутки — новая сетка магазина, без пустых ячеек на месте купленного.
            self.shop.fresh = true;
            // Конец хода прячет карточку панели исследования.
            if self.screen == "PlanetNO"
                && let Some(f) = self.form.as_mut()
            {
                self.wild.hide_card(f);
            }
            self.rebuild_quest_texts();
            self.refill();
        }
    }

    pub fn talk_again(&mut self) -> bool {
        // Текст ставится заново — ответы сверху, даже если список прежний.
        if let Some(f) = self.form.as_mut() {
            super::station::answer_chosen(f, false);
        }
        match self.screen.as_str() {
            "RuinsTalk" => {
                self.station_portrait.queued = true;
                self.out.push(UiCmd::TalkOpen);
            }
            "Gov" => {
                self.gov_portrait = gov::Portrait::speak(self.now);
                self.gov_again = true;
                self.out.push(UiCmd::GovOpen);
            }
            "Info" => {
                self.info_top = 0;
                self.refill();
            }
            "EquipmentShop" => {
                self.shop.restart();
                self.refill();
                self.shop_rehover();
            }
            _ => return false,
        }
        true
    }

    /// «Разговор после хода» (`GotoGov` > 0) при открытом разговоре станции или правительстве: экран закрывается и сразу
    /// открывается снова целиком — события 25 и 24, «речь» сразу, разговор заново.
    /// `false` — открыт другой экран.
    pub fn talk_reopen(&mut self) -> bool {
        let screen = self.screen.clone();
        if !matches!(screen.as_str(), "Gov" | "RuinsTalk") {
            return false;
        }
        self.form_events(&screen, false);
        self.form_events(&screen, true);
        self.talk_again();
        if screen == "Gov" {
            self.gov_blank();
        }
        if screen == "RuinsTalk" {
            self.station_portrait =
                super::station::Portrait::opened(self.now, super::settings::live().anim_gov);
        }
        true
    }

    /// Экран правительства открывается: окно пустое до ответа сервера.
    fn gov_blank(&mut self) {
        self.gov_reset();
        self.talk = gov::Talk::main(String::new());
        self.gov_rules.clear();
        self.gov_main = None;
        self.gov_again = false;
        self.gov_shown.clear();
    }

    /// «Конец хода» из поиска инфоцентра: сперва страница новостей.
    pub fn leave_search(&mut self) {
        if self.screen == "Info" && self.info_find {
            self.info_page(false);
        }
    }

    fn refill(&mut self) {
        let held = self.screen == "PlanetNO" && self.wild.card_held();
        // Картинка станции в окне торговли — вместо картинки планеты.
        let station_pic = if self.at_station {
            self.portrait_key(&format!("Ruins.{}", self.station.kind))
        } else {
            None
        };
        // Картинка корабля станции на экране корабля: `ImageI` её графики, часть пути
        // после первой запятой.
        let station_img = self.station_pilot.as_ref().and_then(|p| {
            let v = self
                .res
                .cfg
                .main
                .get(&format!("Data.SE.{}.ImageI", p.graph))?;
            Some(v.rsplit(',').next().unwrap_or(v).trim().to_string())
        });
        let small = if matches!(
            self.screen.as_str(),
            "Planet" | "PlanetNO" | "Ship" | "Scaner"
        ) {
            self.res.font("Font.2Small")
        } else {
            None
        };
        let normal = if self.screen == "Info" {
            self.res.font(super::settings::dialog_font())
        } else {
            None
        };
        let extent = |t: &str, w: i32| -> i32 {
            normal.as_ref().map_or(15, |f| super::info::extent(f, t, w))
        };
        // Шрифты «Как искать?».
        let help_fonts: Vec<(&str, Option<std::sync::Arc<mv_media::aft::Font>>)> =
            if self.screen == "Info" && self.info_find && self.search.help_shown() {
                [
                    "Font.2NormalBold",
                    "Font.2SmallBold",
                    "Font.2Small",
                    "Font.2Normal",
                ]
                .into_iter()
                .map(|k| (k, self.res.font(k)))
                .collect()
            } else {
                Vec::new()
            };
        let extent_font = |t: &str, w: i32, key: &str| -> i32 {
            help_fonts
                .iter()
                .find(|(k, _)| *k == key)
                .and_then(|(_, f)| f.as_ref())
                .map_or_else(|| extent(t, w), |f| super::info::extent(f, t, w))
        };
        let lh = normal.as_ref().map_or(15, |f| f.line_height());
        // Текст разговора правительства и станции — с прокруткой.
        let talk_font = if matches!(self.screen.as_str(), "Gov" | "RuinsTalk") {
            self.res.font(super::settings::dialog_font())
        } else {
            None
        };
        let measure = |s: &str| {
            small
                .as_ref()
                .map_or((s.chars().count() as i32 * 7, 15), |f| {
                    (mv_media::aft::layout(f, s).pen, f.line_height())
                })
        };
        // Пустой текст правительства в окно не ставится — надпись прежняя.
        if self.screen == "Gov" && !self.talk.text.trim().is_empty() {
            self.gov_shown.clone_from(&self.talk.text);
        }
        let res = &self.res;
        if let Some(f) = self.form.as_mut() {
            match self.screen.as_str() {
                "GoodsShop" => {
                    trade_form::fill(f, &self.view, &|k| res.frame(k));
                    if let Some(c) = &self.count {
                        trade_form::destination(f, Some(c.buy));
                    }
                    // Экономика и правление — у планеты; у станции строки нет.
                    let face = if self.at_station {
                        String::new()
                    } else {
                        trade_form::char_face(&self.view, &|k| build::lang(&res.cfg, k))
                    };
                    f.set_text("CharFace", &face);
                    // Имя места с переводом строки между частями: «Планета» и имя; у станции —
                    // вид («Центр рейнджеров», `ShipType.TypeName.<вид>`) и имя, фон — станции.
                    if self.at_station {
                        let kind = build::lang(
                            &res.cfg,
                            &format!("ShipType.TypeName.{}", self.station.kind),
                        )
                        .unwrap_or_default();
                        f.set_text("NameFace", &format!("{kind}\n{}", self.station_name));
                        super::station::section_mode(f, &self.station, &|k| res.path(k).is_some());
                        super::station::star_backdrop(f, "BGCity2", &self.station, self.star_bg);
                    } else if let Some(w) = build::lang(&res.cfg, "Planet.Name") {
                        f.set_text("NameFace", &format!("{w}\n{}", self.view.planet));
                    }
                    face_caption(f, &face, self.at_station);
                    super::pilot::fill_captain(f, &self.pilot, &|k| build::lang(&res.cfg, k));
                    super::pilot::fill_goods_ship(f, &self.pilot, &|k| {
                        res.cfg.main.get(k).map(str::to_string)
                    });
                    if self.at_station {
                        trade_form::place_ship(f, station_pic.as_deref());
                    }
                }
                "Ship" => {
                    back_city(f, &city_key(&self.view));
                    f.set_active("MvCityBG", self.under.is_none() && !self.space);
                    // В космосе, на необитаемой планете и на мостике нет сервисного центра и склада.
                    let bridge = self.at_station && self.station.kind == "Bridge";
                    f.set_active(
                        "SC_Panel",
                        !self.space && self.wild.view.is_none() && !bridge,
                    );
                    self.ship.scan = false;
                    self.ship
                        .build(f, &self.ship_view, &|k| build::lang(&res.cfg, k));
                    let pilot = self.station_pilot.as_ref().unwrap_or(&self.pilot);
                    super::pilot::fill_ship(
                        f,
                        pilot,
                        small.as_deref(),
                        &|k| build::lang(&res.cfg, k),
                        &|k| res.cfg.main.get(k).map(str::to_string),
                    );
                    if self.ship.drone {
                        let key = super::pilot::captain_key(pilot);
                        let first =
                            super::pilot::resolve_portrait(&key, |key| res.path(key).is_some());
                        f.set_image("CaptainI", first);
                        super::pilot::captain_anim(f, "CaptainA", first);
                    }
                    // Подпись опыта у станции и транклюкатора — своим цветом.
                    let color = if self.station_pilot.is_some() {
                        [180, 60, 60]
                    } else {
                        [45, 105, 124]
                    };
                    f.set_text_color("TextPoints", color);
                    // Станция тратит опыт игрока: подписи `PlayerPoints`, `LNewExp1b` / `2b`; торговли, обаяния
                    // и лидерства у станции не поднять.
                    if self.station_pilot.is_some() {
                        for (n, k) in [
                            ("TextPoints", "FormShip.PlayerPoints"),
                            ("LNewExp1", "FormShip.LNewExp1b"),
                            ("LNewExp2", "FormShip.LNewExp2b"),
                        ] {
                            if let Some(t) = build::lang(&res.cfg, k) {
                                f.set_text(n, &t);
                            }
                        }
                        for i in 3..6 {
                            f.set_active(&format!("Skill{i}Add"), false);
                        }
                        // Характер по карьере `CharName` — только у рейнджера.
                        f.set_text("CharName", "");
                    }
                    // У станции `Ship3D` скрыт, вместо него — `Ship3DBuf` (124,194; 210×210) с неподвижной картинкой
                    // станции: больше рамки — уменьшается с сохранением сторон, по центру.
                    match (&station_img, f.find("Ship3DBuf")) {
                        (Some(k), Some(id)) => {
                            f.set_active("Ship3D", false);
                            let n = &mut f.nodes[id];
                            let side = n.size.0.min(n.size.1).max(1);
                            n.kind = crate::forms::Kind::Image;
                            n.p.insert("Image".into(), format!("GI,{k}"));
                            n.p.insert("MvFit".into(), side.to_string());
                            f.set_active("Ship3DBuf", true);
                        }
                        (None, Some(_)) => f.set_active("Ship3DBuf", false),
                        _ => {}
                    }
                    // Данные пилота сменились — карточка `RankWnd` строится заново при следующем движении мыши.
                    f.set_active("RankWnd", false);
                    self.rank_card = None;
                }
                // Сканер: сетка экрана корабля только для просмотра и правая панель цели.
                "Scaner" => {
                    if let Some(s) = self.scan.as_deref() {
                        let lang = |k: &str| build::lang(&res.cfg, k);
                        self.ship.scan = true;
                        self.ship.build(f, &ship::scan_view(s), &lang);
                        self.rank_card = None;
                        f.set_active("RankWnd", false);
                        super::pilot::fill_scan(f, s, small.as_deref(), &lang, &|k| {
                            res.cfg.main.get(k).map(str::to_string)
                        });
                    }
                }
                "Info" => {
                    if self.at_station && self.station.kind == "Bridge" {
                        for name in ["PanelRuins", "PanelPlanet", "BGCity", "BGCity2"] {
                            f.set_active(name, false);
                        }
                    } else if self.at_station {
                        super::station::section_mode(f, &self.station, &|k| res.path(k).is_some());
                        super::station::star_backdrop(f, "BGCity2", &self.station, self.star_bg);
                    } else if self.space_script {
                        // В космосе (ExpInfoCenter) планеты нет: под окном — вид системы.
                        f.set_active("BGCity", false);
                        f.set_active("BGCity2", false);
                    } else {
                        f.set_image("BGCity", &city_key(&self.view));
                        f.set_active("BGCity", true);
                        f.set_active("BGCity2", false);
                    }
                    (self.info_top, self.info_content) = super::info::fill(
                        f,
                        &self.news,
                        &|d| super::space_hud::date(res, d),
                        &extent,
                        self.info_top,
                        &|k| res.frame(k),
                    );
                    self.info_line = lh.max(1);
                    let find = self.info_find;
                    let prepared = f
                        .find("PanelSearch")
                        .is_some_and(|id| f.nodes[id].p.contains_key("MvPrepared"));
                    if prepared {
                        self.search.sync(f);
                    } else {
                        self.search.prepare(f);
                        if let Some(id) = f.find("PanelSearch") {
                            f.nodes[id].p.insert("MvPrepared".into(), "1".into());
                        }
                    }
                    if find {
                        self.search.show(f);
                        for n in f
                            .nodes
                            .iter_mut()
                            .filter(|n| n.name.starts_with("MvSbInfo"))
                        {
                            n.active = false;
                        }
                        if self.search.ribbon {
                            let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
                            let main = |k: &str| res.cfg.main.get(k).map(str::to_string);
                            let pic = |e: &mv_proto::SearchEntry| search_pic(&main, e);
                            let limit = if self.at_station && self.station.kind == "RC" {
                                search_limit_rc()
                            } else {
                                SEARCH_LIMIT
                            };
                            let (t, c) = super::info_search::fill_results(
                                f,
                                &self.search,
                                &lang,
                                &extent,
                                &extent_font,
                                &pic,
                                &|k| res.frame(k),
                                &|| super::info_search::hull_scheme(&res.cfg),
                                limit,
                            );
                            self.search.top = t;
                            self.search_content = c;
                        }
                    } else {
                        for c in 0..=15u8 {
                            let n = if c == 0 {
                                "PanelSearch".to_string()
                            } else {
                                format!("PanelM{c:02}")
                            };
                            f.set_active(&n, false);
                        }
                        f.set_active("PanelInfo", true);
                        for b in ["ButPrev", "ButNext"] {
                            f.set_active(b, false);
                        }
                    }
                    f.set_disabled("ButNews", !find);
                    f.set_disabled("ButSearch", find);
                    self.tv.apply(f);
                }
                "Hangar" => {
                    if self.at_station {
                        super::station::section_mode(f, &self.station, &|k| res.path(k).is_some());
                        super::station::star_backdrop(f, "BGCity2", &self.station, self.star_bg);
                    } else {
                        super::shop_form::planet_mode(f, &self.shop_view);
                    }
                    hangar::fill(f, &self.hangar_view, &|k| build::lang(&res.cfg, k));
                    if self.hangar_locked {
                        for b in ["ButRepair", "ButRefuel", "ButTakeOff"] {
                            f.set_disabled(b, true);
                        }
                    }
                    super::pilot::fill_captain(f, &self.pilot, &|k| build::lang(&res.cfg, k));
                    super::pilot::fill_hangar_ship(f, &self.pilot, &|k| {
                        res.cfg.main.get(k).map(str::to_string)
                    });
                    self.hangar_order = super::pilot::hangar_places(
                        &self.hangar_ships,
                        &self.hangar_priority,
                        &mut self.hangar_slots,
                        &self.hangar_fade,
                    );
                    super::pilot::fill_hangar_others(
                        f,
                        &self.hangar_ships,
                        &self.hangar_order,
                        &|k| res.cfg.main.get(k).map(str::to_string),
                    );
                }
                "EquipmentShop" => {
                    if self.at_station && self.station.kind == "Bridge" {
                        // Под магазином терминала уже нарисована кабина мостика.
                        for layer in ["PanelRuins", "PanelPlanet", "BGCity", "BGCity2"] {
                            f.set_active(layer, false);
                        }
                    } else if self.at_station {
                        super::station::section_mode(f, &self.station, &|k| res.path(k).is_some());
                        super::station::star_backdrop(f, "BGCity2", &self.station, self.star_bg);
                    } else {
                        super::shop_form::planet_mode(f, &self.shop_view);
                    }
                    self.shop
                        .build(f, &self.shop_view, &|k| res.frame(k).is_some());
                }
                // Экран планеты: фон города расы, у пиратской — `…Pirate`; окно «о планете»; окно планетного квеста — у задания вида 2 с целью — эта планета.
                "Planet" => {
                    f.set_image("BGCity", &city_key(&self.view));
                    f.set_active("BGCity", true);
                    let quest = self.quests.iter().find(|q| quest_here(q, self.landed_on));
                    quest_info(
                        f,
                        quest,
                        small.as_deref(),
                        &|k| build::lang(&res.cfg, k),
                        &|id| star_of(&self.stars, id),
                    );
                    super::planet_info::fill(
                        f,
                        &self.view,
                        &|k| build::lang(&res.cfg, k),
                        &measure,
                    );
                }
                // Необитаемая планета.
                "PlanetNO" => {
                    self.wild.ensure_paths(f, &|k| res.rgba(k));
                    super::planet_no::fill(
                        f,
                        &mut self.wild,
                        self.now,
                        &mut self.ui_rng,
                        &|k| build::lang(&res.cfg, k),
                        &|k| res.path(k).is_some(),
                        &|k| res.frame(k),
                        &|t, w| match &small {
                            Some(font) => {
                                (crate::forms::label::rows(font, t, w), font.line_height())
                            }
                            None => (0, 0),
                        },
                    );
                    // Окно планетного квеста — как на экране планеты: задание вида 2 на эту
                    // планету; место `(W − 10 − ширина, H − 90 − высота)`.
                    let quest = self.quests.iter().find(|q| quest_here(q, self.landed_on));
                    quest_info(
                        f,
                        quest,
                        small.as_deref(),
                        &|k| build::lang(&res.cfg, k),
                        &|id| star_of(&self.stars, id),
                    );
                }
                "Gov" => gov::fill(
                    f,
                    &gov::GovView {
                        race: &self.view.race,
                        pirate: self.view.pirate,
                        main_pirate: self.view.main_pirate,
                    },
                    &gov::Talk {
                        text: self.gov_shown.clone(),
                        rules: self.gov_rules.clone(),
                        ..self.talk.clone()
                    },
                    &|k| build::lang(&res.cfg, k),
                    talk_font.as_deref(),
                ),
                "RuinsTalk" => {
                    super::station::fill(
                        f,
                        &self.station,
                        &|k| res.path(k).is_some(),
                        talk_font.as_deref(),
                    );
                    super::station::star_backdrop(f, "ImageBG2", &self.station, self.star_bg);
                }
                _ => {}
            }
            if let Some(font) = &talk_font {
                super::textscroll::reset(f, font, &|k| res.frame(k));
            }
            // Полоса прокрутки ответов станции и правительства.
            if matches!(self.screen.as_str(), "Gov" | "RuinsTalk") {
                super::station::answers_bar(f, &|k| res.frame(k));
            }
            super::messages::fill(f, &self.msgs);
            // Полоса построена заново — окно подсказки над значком под мышью сразу обратно, как на панели космоса.
            super::messages::hover(f, &self.msgs, &mut self.res);
            // Режим «космос»: нижней панели и фона города нет, имя — собеседника.
            if let Some((name, t)) = &self.ship_trade
                && self.screen == "GoodsShop"
            {
                for n in [
                    "PanelMain",
                    "PanelPlanet",
                    "PanelRuins",
                    "BGCity",
                    "BGCity2",
                    "BGImageRace",
                ] {
                    f.set_active(n, false);
                }
                // Свой слой затемнения — только когда снимок не затенён настройкой.
                f.set_active("BGShrLight", !super::settings::live().bg_shade);
                f.set_text("NameFace", name);
                // У рейнджера — его характер по карьере.
                let face = t.ranger.as_ref().map_or_else(String::new, |p| {
                    super::pilot::character(p, &|k| build::lang(&self.res.cfg, k))
                });
                face_caption(f, &face, t.ranger.is_none());
                let res = &self.res;
                trade_form::fill_partner(f, &self.trade_partner, &|k| res.path(k).is_some());
            }
        }
        self.note_buttons();
        self.panel_numbers();
        // Карточка `RankWnd` под неподвижной мышью строится заново сразу. На сканере — так же.
        if matches!(self.screen.as_str(), "Ship" | "Scaner")
            && let Some(at) = self
                .form
                .as_ref()
                .filter(|f| super::pilot::card_src_at(f).is_some())
                .map(|f| f.mouse)
        {
            self.mouse_move(at.0, at.1);
        }
        // Карточка находки или зонда под неподвижной мышью — снова: данные игрока приходят и посреди суток, в том числе
        // ответом на её же событие. Новые сутки её прячут ([`Self::set_day`]).
        if held && let Some((x, y)) = self.form.as_ref().map(|f| f.mouse) {
            self.mouse_move(x, y);
        }
    }

    /// Текст заметки разговора: текущий текст правительства или станции, синее обратно в
    /// жёлтое, без пробелов по краям; пусто — `None`.
    fn talk_note(&self) -> Option<String> {
        let text = match self.screen.as_str() {
            "Gov" => self.gov_shown.clone(),
            "RuinsTalk" => self.station.text.replace("<br>", "\n"),
            _ => return None,
        };
        let t = text
            .replace("<color=0,50,200>", "<color=255,240,100>")
            .trim()
            .to_string();
        (!t.is_empty()).then(|| format!("    {}", t.replace('\n', "\n    ")))
    }

    /// Заметку с текстом `t` можно добавить: у игрока нет сообщения с тем же текстом и она не послана только что.
    fn note_free(&self, t: &str) -> bool {
        // Сравнение без краевых пробелов: заметки до отступа абзацев записаны без него.
        self.noted.as_deref() != Some(t) && !self.messages.iter().any(|m| m.text.trim() == t.trim())
    }

    fn search_note(&self, k: usize) -> Option<String> {
        let (_, e) = self.search.result.as_ref()?;
        e.get(k).map(super::info_search::note_text)
    }

    /// Ссылка `GOODS` записи `k` выдачи (0 — нет).
    fn search_goods(&self, k: usize) -> Option<u32> {
        let (_, e) = self.search.result.as_ref()?;
        e.get(k).map(|e| e.goods)
    }

    fn search_insert(&mut self) -> Vec<UiCmd> {
        if !(self.at_station && self.station.kind == "RC") {
            return vec![];
        }
        let visible = self.form.as_ref().is_some_and(|f| {
            let top = f.find("PanelInfo").map_or(i32::MIN, |p| f.nodes[p].rect.y);
            f.nodes
                .iter()
                .any(|n| n.name == "MvSMem0" && n.active && n.rect.y >= top)
        });
        let (Some(t), Some(goods)) = (self.search_note(0), self.search_goods(0)) else {
            return vec![];
        };
        if !visible {
            return vec![];
        }
        // Сравнение, как у доступности кнопки, — без крайних пробелов ([`Self::note_free`]).
        if let Some(i) = (self.messages.iter()).position(|m| m.text.trim() == t.trim()) {
            let m = &self.messages[i];
            let cmd = UiCmd::DeleteMessage {
                index: i,
                key: m.key.clone(),
                ident: msg_ident(m),
            };
            self.messages.remove(i);
            self.rebuild_quest_texts();
            self.msgs_rebuilt = true;
            self.hud_msgs = None;
            if let Some(f) = self.form.as_mut() {
                super::messages::fill(f, &self.msgs);
            }
            if self.noted.as_deref() == Some(t.as_str()) {
                self.noted = None;
            }
            // Окно текста сообщения скрыто: удалённое под мышью не висит.
            if let Some(f) = self.form.as_mut() {
                f.events.push(Event::Sound("Sound.DelMsg".into()));
                f.set_active("PM_WinMsg", false);
            }
            self.note_buttons();
            return vec![cmd];
        }
        self.add_note_keyed(t, goods)
    }

    fn info_note(&self, k: usize) -> Option<String> {
        let n = self.news.get(k)?;
        let date = super::space_hud::date(&self.res, n.day);
        Some(super::info::note_text(&date, &n.text))
    }

    fn note_buttons(&mut self) {
        let talk = self.talk_note().map(|t| self.note_free(&t));
        let mems: Vec<(usize, bool)> = self.form.as_ref().map_or_else(Vec::new, |f| {
            f.nodes
                .iter()
                .enumerate()
                .filter_map(|(id, n)| {
                    let (k, search) = match n.name.strip_prefix("MvSMem") {
                        Some(k) => (k, true),
                        None => (n.name.strip_prefix("MvMem")?, false),
                    };
                    let k = k.parse::<usize>().ok()?;
                    let note = if search {
                        self.search_note(k)
                    } else {
                        self.info_note(k)
                    };
                    let free = note.is_some_and(|t| self.note_free(&t));
                    Some((id, free))
                })
                .collect()
        });
        let prices = self.prices_note().is_some();
        let Some(f) = self.form.as_mut() else { return };
        if matches!(self.screen.as_str(), "Gov" | "RuinsTalk") {
            f.set_disabled("UserMsgAdd", talk != Some(true));
        }
        if self.screen == "GoodsShop" {
            f.set_disabled("UserMsgAdd", !prices);
        }
        let (x, y) = f.mouse;
        for (id, free) in mems {
            let s = if !free {
                "H"
            } else if f.nodes[id].rect.has(x, y) {
                "A"
            } else {
                "N"
            };
            let img = format!("GI,Bm.FormInfo2.2Mem{s}");
            if f.nodes[id].p.get("Image") != Some(&img) {
                f.nodes[id].p.insert("Image".into(), img);
            }
        }
    }

    /// «Записать цены» торговли: место (планета посадки; станция — с битом корабля); `None` —
    /// кнопка недоступна: в космосе, места нет или у игрока уже есть сообщение с точно таким же текстом. Только что нажатая — до новых данных
    /// ([`PRICES_NOTED`]).
    fn prices_note(&self) -> Option<u32> {
        if self.space
            || self.ship_trade.is_some()
            || self.view.prices_noted
            || self.noted.as_deref() == Some(PRICES_NOTED)
        {
            return None;
        }
        match (self.at_station, self.docked_at, self.landed_on) {
            (true, Some(st), _) => Some(st | 0x8000_0000),
            (false, _, Some(p)) => Some(p),
            _ => None,
        }
    }

    /// Послать заметку `t` (если её ещё нет): звук `Sound.UserMsgAdd`, кнопка сразу недоступна.
    fn add_note(&mut self, t: String) -> Vec<UiCmd> {
        self.add_note_keyed(t, 0)
    }

    /// Заметка с ключом `GOODS <goods>` (0 — без ключа): «запомнить» выдачи поиска.
    fn add_note_keyed(&mut self, t: String, goods: u32) -> Vec<UiCmd> {
        if !self.note_free(&t) {
            return vec![];
        }
        if let Some(f) = self.form.as_mut() {
            f.events.push(Event::Sound("Sound.UserMsgAdd".into()));
        }
        self.noted = Some(t.clone());
        self.note_buttons();
        vec![UiCmd::UserNote { text: t, goods }]
    }

    /// Свободное место нижней панели: на экране своего корабля — без предмета в руке.
    fn panel_free(&self) -> i64 {
        (self.screen == "Ship")
            .then(|| self.ship.free_in_hand())
            .flatten()
            .map_or(self.view.free, i64::from)
    }

    /// Деньги, место и дата нижней панели; строку подсказки — поставить заново.
    fn panel_numbers(&mut self) {
        if self.tape.target == 0 {
            self.tape.reset(self.day);
        }
        let free = self.panel_free();
        if let Some(f) = self.form.as_mut() {
            if self.screen != "GoodsShop" {
                money_label(f, self.view.money, self.view.debt);
                f.set_text("PM_FreeSpace", &free.to_string());
                // Предупреждения: денег — только при мигании, места — постоянно, пока место меньше 0.
                let warn = free < 0;
                f.set_active("PM_WarningMoney", false);
                f.set_active("PM_WarningSpace", warn);
                f.set_text_color("PM_FreeSpace", if warn { WARN_COLOR } else { PANEL_COLOR });
            }
            self.tape.apply(f, &self.res);
        }
        self.help = None;
        self.put_planet_pic();
    }

    /// Конец хода нажат, сутки не пошли — кнопка `PM_EndTurn` экранов планеты зажата; `takeoff` — то же у «Взлёта».
    /// Больше не ждёт — «Взлёт» снова нажимается, если корабль может лететь.
    pub fn set_turn_held(&mut self, held: bool, takeoff: bool) {
        self.turn_held = held;
        if std::mem::replace(&mut self.takeoff_held, takeoff) && !takeoff {
            if let Some(f) = self.form.as_mut() {
                f.set_disabled("ButTakeoff", false);
            }
            self.refill();
        }
    }

    /// Кадр: экран и окно количества поверх; подсказка под мышью — в `PM_Help`.
    pub fn draw(&mut self, gfx: &mut Gfx, now_ms: u64) -> Vec<Draw> {
        self.show_hull_notice();
        if self.waits_module() && now_ms.saturating_sub(self.module_seen) >= 1000 {
            self.module_seen = now_ms;
            self.gov_module(super::robot_battle::unavailable());
        }
        self.res.take_loaded(gfx);
        let (w, h) = gfx.size();
        let size = ((w as i32).max(1024), (h as i32).max(600));
        if self.form.as_ref().is_some_and(|f| f.size != size) {
            if self.own_shown() {
                self.own_resize(size);
            } else {
                self.resize_screen(size);
            }
        }
        self.show_help();
        self.flash_step(now_ms);
        if self.screen == "Info"
            && let Some(f) = self.form.as_mut()
        {
            self.tv.tick(f, &mut self.res, now_ms, &mut self.ui_rng);
        }
        if let Some(f) = self.form.as_mut() {
            f.apply_ui_with(&self.ui_over, &mut self.res);
        }
        self.tape.update(now_ms, self.day, None);
        if let Some(f) = self.form.as_mut() {
            self.tape.apply(f, &self.res);
            // Конец хода нажат, сутки не пошли — кнопка зажата и светится зелёным (как на панели в космосе,
            // [`HudInfo::turn_held`]); «Взлёт» ангара и необитаемой планеты, если нажат он, — тоже.
            // Зажатая кнопка конца хода не выключается: повторное нажатие снимает готовность.
            green_ready(&mut self.res, f, "PM_EndTurn", self.turn_held);
            for b in ["ButTakeOff", "ButTakeoff"] {
                if f.find(b).is_some() {
                    green_ready(&mut self.res, f, b, self.takeoff_held);
                    if self.takeoff_held {
                        f.set_disabled(b, true);
                    }
                }
            }
        }
        // Зонды на орбитах и рука необитаемой планеты.
        if self.screen == "PlanetNO"
            && let Some(f) = self.form.as_mut()
        {
            self.wild.animate(f, now_ms);
        }
        // Ворота и «жизнь» ангара: ворота один раз при входе, потом круги через 2…4 с.
        // Торговец торгового центра: три бота по жребию, зеркалом.
        // В космосе вместо торговца — капитан собеседника со случайного кадра.
        if self.is_ship_trade() {
            if let (true, Some(f)) = (self.screen == "GoodsShop", self.form.as_mut()) {
                trade_form::start_partner(f, &mut self.res, now_ms, &mut self.ui_rng);
            }
            self.trade_bot = None;
        } else if self.screen == "GoodsShop" && self.form.is_some() {
            let mut bot = match self.trade_bot {
                Some(b) => b,
                None => {
                    let first = self.ui_rand(51);
                    trade_form::TradeBot::new(now_ms, first)
                }
            };
            let mut rng = self.ui_rng;
            if let Some(f) = self.form.as_mut() {
                bot.tick(f, now_ms, &mut || {
                    1 + super::form_sound::rand_below(&mut rng, 5)
                });
            }
            self.ui_rng = rng;
            self.trade_bot = Some(bot);
        } else if self.screen != "Ship" {
            self.trade_bot = None;
        }
        if self.screen == "Hangar"
            && let Some(f) = self.form.as_mut()
        {
            let a = self
                .hangar_anim
                .get_or_insert_with(|| hangar::HangarAnim::new(now_ms));
            let res = &mut self.res;
            let mut sheet = |k: &str| res.pic(k).and_then(|p| p.sheet.clone());
            a.tick(f, now_ms, super::settings::live().anim_hangar, &mut sheet);
            // Проявление кораблей на местах.
            let steps = super::pilot::hangar_fade(
                f,
                &mut self.hangar_fade,
                &mut self.hangar_fade_t,
                now_ms,
            );
            // При полной смене мест прилетевший ждёт, пока исчезнет предыдущий корабль.
            if steps > 0
                && self
                    .hangar_order
                    .iter()
                    .zip(&self.hangar_ships)
                    .any(|(&k, _)| k == 0)
                && self
                    .hangar_slots
                    .iter()
                    .enumerate()
                    .any(|(i, id)| id.is_none() && self.hangar_fade[i + 1].0.is_none())
            {
                self.hangar_order = super::pilot::hangar_places(
                    &self.hangar_ships,
                    &self.hangar_priority,
                    &mut self.hangar_slots,
                    &self.hangar_fade,
                );
                super::pilot::fill_hangar_others(f, &self.hangar_ships, &self.hangar_order, &|k| {
                    res.cfg.main.get(k).map(str::to_string)
                });
            }
            // Свой корабль после экрана корабля — с прозрачности 0, +10 за 20 мс.
            if let Some(alpha) = self.hangar_me_fade.as_mut() {
                *alpha = (*alpha + steps * 10).min(255);
                let a = *alpha;
                if let Some(id) = f.nodes.iter().rposition(|n| n.name == "MvShip0") {
                    f.nodes[id]
                        .p
                        .insert("MvAlpha".into(), format!("{:.3}", a as f32 / 255.0));
                }
                if a >= 255 {
                    self.hangar_me_fade = None;
                }
            }
        }
        // Экран наград: повтор нажатия полосы прокрутки и таскание бегунка.
        if let Some(w) = self.rewards_win.as_mut() {
            w.tick(&mut self.res, now_ms);
        }
        // Анимации значков магазина снаряжения и их «показ».
        if self.screen == "EquipmentShop"
            && let Some(f) = self.form.as_mut()
        {
            let res = &mut self.res;
            // Ход кадров — из заголовка `.gai`; пока сама анимация не пришла в видеокарту, виден значок.
            let mut sheet = |k: &str| {
                if res.pic(k).is_some() {
                    res.anim_sheet(k)
                } else {
                    None
                }
            };
            let moving = self.shop.scrolling();
            self.shop
                .tick(f, now_ms, super::settings::live().anim_item, &mut sheet);
            if moving && !self.shop.scrolling() {
                self.shop_rehover();
            }
        }
        if self.info_news() {
            self.note_buttons();
        }
        // Полоса панели доп. сведений экрана корабля и сканера.
        if matches!(self.screen.as_str(), "Ship" | "Scaner")
            && let Some(f) = self.form.as_mut()
        {
            let res = &mut self.res;
            self.ship.item_tick(f, now_ms, |k| {
                res.pic(k)?;
                res.anim_sheet(k)
            });
            super::pilot::add_info_tick(f, &mut self.add_info_sb, now_ms, &|k| res.frame(k));
        }
        // Полосы разговора правительства и станции: повтор нажатия, таскание бегунка, картинки частей.
        if matches!(self.screen.as_str(), "Gov" | "RuinsTalk")
            && let Some(f) = self.form.as_mut()
        {
            let res = &self.res;
            let frame = |k: &str| res.frame(k);
            super::textscroll::tick_in(
                f,
                &super::textscroll::TALK,
                &mut self.talk_sb,
                now_ms,
                &frame,
            );
            if super::station::answers_tick(f, &mut self.ans_sb, now_ms, &frame)
                && self.screen == "Gov"
            {
                gov::hover(f);
            }
        }
        let (top, content) = (self.ribbon_top(), self.ribbon_content());
        if self.info_news()
            && let Some(f) = self.form.as_mut()
        {
            let page = f.find("PanelInfo").map_or(416, |p| f.nodes[p].size.1);
            let t = self.info_sb.tick(
                f,
                "Info",
                now_ms,
                (page, content.max(page), top),
                (self.info_line, page),
            );
            super::textscroll::look(f, "Info", &self.info_sb);
            if let Some(t) = t {
                self.set_ribbon_top(t);
                self.refill();
            }
        }
        // Выезд полос сервиса экрана корабля.
        self.ship.set_now(now_ms);
        self.ship_fresh = false;
        if self.screen == "Ship"
            && let Some(f) = self.form.as_mut()
        {
            self.ship.slot_tick(f, &mut self.res, now_ms);
        }
        self.step_tick(now_ms);
        // Мышь ушла с предмета 100 мс назад: движение мыши на месте прячет карточку и панель «использовать». Экран
        // перестроен — предмет под неподвижной мышью ищется заново.
        let again = self.screen == "Ship"
            && self.ship.card_again
            && self.ship_pending == 0
            && !self.ship.sliding()
            && !self.over_screen()
            && self.rewards_win.is_none()
            && self.cham.is_none();
        if (self.ship.take_leave_due() || again)
            && let Some((x, y)) = self.form.as_ref().map(|f| f.mouse)
        {
            self.mouse_move(x, y);
        }
        self.now = now_ms;
        if matches!(self.screen.as_str(), "Gov" | "RuinsTalk")
            && let Some(f) = self.form.as_mut()
        {
            let res = &mut self.res;
            let mut sheet = |k: &str| res.anim_sheet(k);
            if self.screen == "RuinsTalk" {
                self.station_portrait.draw(f, now_ms, &mut sheet);
            } else {
                self.gov_portrait.draw(f, &mut sheet, now_ms);
            }
        }
        // Фоновые звуки экрана.
        let keys = self.snd.tick(now_ms, self.snd_section, &mut self.ui_rng);
        self.snd_out.extend(keys);
        if let Some(f) = self.form.as_mut() {
            super::messages::blink(f, &self.msgs, now_ms);
        }
        self.msg_del_tick(false, now_ms);
        // Пока видна подсказка (в магазине снаряжения — и пока мышь над предметом), полоса сообщений уезжает вниз.
        let down = self.help.as_deref().is_some_and(|t| !t.is_empty())
            || self.screen == "EquipmentShop" && self.shop.hovered().is_some();
        if let Some(f) = self.form.as_mut() {
            super::messages::slide(f, down, &mut self.msg_slide_t, now_ms);
        }
        let mut out = Vec::new();
        // Под кораблём и своим окном — прежний экран, застывший и затемнённый вдвое: каждый спрайт ×0,5 —
        // при обычном смешивании это то же, что весь кадр ×0,5.
        if let Some((f, at)) = &self.under {
            out = f.draw(&mut self.res, gfx, *at);
            if !(matches!(self.screen.as_str(), "Info" | "EquipmentShop") && self.on_bridge()) {
                for d in &mut out {
                    for c in &mut d.inst.color[..3] {
                        *c *= 0.5;
                    }
                }
            }
        }
        if let Some(f) = &self.form {
            out.extend(f.draw(&mut self.res, gfx, now_ms));
        }
        if self.screen == "Ship" {
            self.hold_sync();
            let k = self.ship.usability();
            if k != self.usability_sent {
                self.usability_sent = k;
                if let Some((hand, goods, count)) = k {
                    self.script_out.push(UiCmd::Usability {
                        ship: self.station_ship,
                        hand,
                        goods,
                        count,
                    });
                }
            }
        }
        if self.screen == "Hangar" {
            self.hangar_card();
            out.extend(self.card_draw(gfx, now_ms, size));
        }
        if let Some(w) = &self.rewards_win {
            out.extend(w.form.draw(&mut self.res, gfx, now_ms));
        }
        if let Some(c) = &self.count {
            out.extend(c.form.draw(&mut self.res, gfx, now_ms));
        }
        if let Some((f, _)) = &mut self.face {
            // Новая форма создаётся при каждом открытии. Текстуру прежнего снимка используем повторно. Снимок — с
            // эффектами настроек «Затенять задний план» и «в оттенках серого», как у меню.
            let live = super::settings::live();
            if let Some(id) = f.find("BGBuf")
                && f.nodes[id].buf.is_none()
                && let Some((t, size)) = gfx.shaded_snapshot(
                    &out,
                    &mut self.face_background,
                    live.bg_shade,
                    live.bg_gray,
                )
            {
                f.set_buf("BGBuf", t, size);
            }
            out.extend(f.draw(&mut self.res, gfx, now_ms));
        }
        if let Some(w) = &self.cham {
            out.extend(w.form.draw(&mut self.res, gfx, now_ms));
        }
        if let Some((m, _)) = &self.msg {
            out.extend(m.form.draw(&mut self.res, gfx, now_ms));
        }
        out
    }

    /// Шаг мигания; по концу — обычное состояние: место меньше 0 — предупреждение места горит постоянно.
    fn flash_step(&mut self, now: u64) {
        let Some(mut fl) = self.flash else {
            return;
        };
        // Торговля в космосе и экран корабля мигают своими надписями `ADD_*`, вне вспышки выключенными; место на экране
        // корабля не мигает.
        let own = match self.screen.as_str() {
            "Ship" => Some(false),
            "GoodsShop" if self.is_ship_trade() => Some(true),
            _ => None,
        };
        // Без экрана поверх мигает панель космоса ([`Self::hud_draw`]).
        let free = self.panel_free();
        let Some(f) = self.form.as_mut() else {
            return;
        };
        let (on, done) = fl.phase(now);
        if let Some(space) = own {
            // Каждый кадр: пополнение экрана посреди вспышки эти надписи выключает.
            let v = &self.view;
            for (label, mark, blinks, value) in [
                (
                    "ADD_Money",
                    "ADD_WarningMoney",
                    fl.money,
                    v.money.to_string(),
                ),
                (
                    "ADD_Space",
                    "ADD_WarningSpace",
                    fl.space && space,
                    v.free.to_string(),
                ),
            ] {
                let lit = blinks && on && !done;
                if lit {
                    f.set_text(label, &value);
                    f.set_text_color(label, WARN_COLOR);
                }
                f.set_active(label, lit);
                f.set_active(mark, lit);
            }
        } else if fl.shown != Some(on) || done {
            let space_warn = free < 0;
            let money = fl.money && on && !done;
            let space = (fl.space && on && !done) || space_warn;
            f.set_active("PM_WarningMoney", money);
            f.set_active("PM_WarningSpace", space);
            let calm = money_color(self.view.debt);
            f.set_text_color("PM_Money", if money { WARN_COLOR } else { calm });
            f.set_text_color("PM_FreeSpace", if space { WARN_COLOR } else { PANEL_COLOR });
            fl.shown = Some(on);
        }
        self.flash = (!done).then_some(fl);
    }

    /// Строка подсказки `PM_Help`: кнопка с `Help` — её текст; иначе строка товара под мышью или выбранная.
    /// Предмета в руке на экране корабля здесь нет.
    fn show_help(&mut self) {
        let Some(f) = self.form.as_ref() else { return };
        let lang = |k: &str| build::lang(&self.res.cfg, k);
        // Карта заранее загружена и остаётся в памяти после закрытия.
        let text = if self.gal_open {
            self.galaxy_hint()
        } else {
            f.help_key()
                .and_then(|k| {
                    let base = f.help_text(&self.res.cfg)?;
                    Some(if self.screen == "Hangar" {
                        hangar::help(&k, base, &self.hangar_view, &lang)
                    } else {
                        base
                    })
                })
                .or_else(|| self.goods_help())
        }
        .or_else(|| {
            (self.screen == "EquipmentShop")
                .then(|| self.shop.help(&|k| build::lang(&self.res.cfg, k)))
                .flatten()
        })
        .unwrap_or_default();
        if self.help.as_deref() == Some(text.as_str()) {
            return;
        }
        // Подсказка есть — строка видна, нет — скрыта.
        if let Some(f) = self.form.as_mut() {
            f.set_text("PM_Help", &text);
            f.set_active("PM_Help", !text.is_empty());
        }
        self.help = Some(text);
    }

    fn prefetch(&mut self, size: (i32, i32)) {
        if std::mem::replace(&mut self.prefetched, true) {
            return;
        }
        for s in [
            "Hangar",
            "GoodsShop",
            "EquipmentShop",
            "Gov",
            "Info",
            "Ship",
        ] {
            let Some(f) = build::build(&self.res.cfg, s) else {
                continue;
            };
            for n in &f.nodes {
                for k in crate::forms::draw::image_keys(n) {
                    self.res.preload_key(size, &k);
                }
            }
        }
    }

    /// Название товара в винительном падеже `Items.Goods.NameBuy.<k + 1>`; ряда в данных нет —
    /// обычное.
    fn goods_name_buy(&self, kind: usize) -> String {
        ["NameBuy", "Name"]
            .iter()
            .find_map(|row| build::lang(&self.res.cfg, &format!("Items.Goods.{row}.{}", kind + 1)))
            .unwrap_or_default()
    }

    /// Подсказка строки товара: выбранный товар (открыто окно количества) или строка `Tov<i>` под мышью.
    fn goods_help(&self) -> Option<String> {
        if self.screen != "GoodsShop" {
            return None;
        }
        let (hold, kind) = match &self.count {
            Some(c) => (!c.buy, c.kind),
            None => {
                let row = tov_under(self.form.as_ref()?)?;
                (row >= 10, *ROW_GOODS.get(row % 10)?)
            }
        };
        let g = &self.view.goods[kind];
        let have = if hold { g.hold } else { g.stock } > 0;
        let key = match (hold, have) {
            (false, true) => "FormGS.BuyHelp",
            (true, true) => "FormGS.SaleHelp",
            (false, false) => "FormGS.NotGoodsForBuyHelp",
            (true, false) => "FormGS.NotGoodsForSaleHelp",
        };
        let tpl = build::lang(&self.res.cfg, key)?;
        // Есть товар — винительный падеж, нет — обычный ряд.
        let name = if have {
            self.goods_name_buy(kind)
        } else {
            build::lang(&self.res.cfg, &format!("Items.Goods.Name.{}", kind + 1))
                .unwrap_or_default()
        };
        Some(help_text(&tpl, &name, g, hold))
    }

    /// Курсор экранов планеты: `None` — обычный `Main`; иначе имя курсора или ключ значка в руке
    /// (`Bm.…`). Рынок — `Take` над строкой с товаром; магазин — над ячейкой с
    /// предметом; экран корабля — [`ShipGrid::cursor`]. Поверх окон — обычный.
    pub fn cursor(&self) -> Option<String> {
        if self.msg.is_some()
            || self.count.is_some()
            || self.face.is_some()
            || self.cham.is_some()
            || self.game_menu_shown()
        {
            return None;
        }
        if let Some(w) = &self.rewards_win {
            return w.cursor();
        }
        let f = self.form.as_ref()?;
        match self.screen.as_str() {
            "GoodsShop" => {
                let row = tov_under(f)?;
                let g = self.view.goods.get(*ROW_GOODS.get(row % 10)?)?;
                let have = if row >= 10 { g.hold } else { g.stock } > 0;
                have.then(|| "Take".to_string())
            }
            "EquipmentShop" if self.shop.dragging() => Some("Scroll".to_string()),
            "EquipmentShop" => self.shop.hovered().map(|_| "Take".to_string()),
            "Ship" => self.ship.cursor(f),
            "PlanetNO" if self.wild.can_take(f) => Some("Take".to_string()),
            _ => None,
        }
    }

    pub fn shop_right(&mut self, down: bool) -> bool {
        if self.screen != "EquipmentShop" || (down && self.msg.is_some()) {
            return false;
        }
        self.form.as_ref().is_some_and(|f| self.shop.right(f, down))
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) {
        if let Some((m, _)) = self.msg.as_mut() {
            m.mouse_move(x, y);
            return;
        }
        if let Some((f, _)) = self.face.as_mut() {
            f.mouse_move(x, y);
            return;
        }
        if let Some(w) = self.cham.as_mut() {
            w.mouse_move(x, y);
            return;
        }
        if let Some(w) = self.rewards_win.as_mut() {
            w.mouse_move(&mut self.res, x, y);
            return;
        }
        if let Some(c) = self.count.as_mut() {
            c.form.mouse_move(x, y);
            if c.drag {
                bar_drag(c, x);
            }
            return;
        }
        self.mark_read(false, (x, y));
        if let Some(f) = self.form.as_mut() {
            f.mouse_move(x, y);
            if self.screen == "EquipmentShop" {
                self.shop.drag_to(f, x);
            }
            super::messages::hover(f, &self.msgs, &mut self.res);
            if self.screen == "Gov" {
                gov::hover(f);
            }
            if self.screen == "RuinsTalk" {
                super::station::hover(f);
            }
            // Картинки категорий поиска под мышью.
            if self.screen == "Info" && self.info_find {
                super::info_search::hover(f);
                self.search.label_hover(f);
            }
            if matches!(
                self.screen.as_str(),
                "Ship" | "Scaner" | "EquipmentShop" | "PlanetNO"
            ) {
                self.small = self.res.font("Font.2Small");
                let res = &self.res;
                let small = self.small.clone();
                let measure = |t: &str, w: i32| match &small {
                    Some(font) => (crate::forms::label::rows(font, t, w), font.line_height()),
                    None => (0, 0),
                };
                if self.screen == "PlanetNO" {
                    // Панель исследования: подсветка орбиты, карточка находки или зонда.
                    self.wild.hover(
                        f,
                        self.now,
                        &|k| build::lang(&res.cfg, k),
                        &|k| res.frame(k),
                        &measure,
                    );
                    // Событие 49: предмету под мышью, объект — эта планета.
                    if let (Some(id), Some(v)) = (self.wild.take_shown(), &self.wild.view) {
                        self.script_out.push(UiCmd::Card {
                            kind: mv_proto::form::CARD_ITEM,
                            id,
                            ship: 0,
                            place: mv_proto::script_ref::PLANET | v.planet,
                        });
                    }
                } else if self.screen != "EquipmentShop" {
                    self.ship.hover(
                        f,
                        &|k| build::lang(&res.cfg, k),
                        &|k| res.frame(k),
                        &measure,
                    );
                    // Фиксированное звание без подсказки и на сканере, и на экране станции или дрона.
                    let scan = self.scan.as_deref().filter(|_| self.screen == "Scaner");
                    let pilot = scan
                        .map(|s| &s.pilot)
                        .or(self.station_pilot.as_ref())
                        .unwrap_or(&self.pilot);
                    let fixed_rank = match scan {
                        Some(s) => super::pilot::scan_fixed_rank(s).is_some(),
                        None => self.station_pilot.is_some() && !self.ship.script_ship,
                    };
                    let src = (self.screen == "Ship" || scan.is_some())
                        .then(|| super::pilot::card_src_at(f))
                        .flatten()
                        .filter(|(src, _)| {
                            !fixed_rank || !matches!(src, super::pilot::CardSrc::Rank)
                        });
                    // Событие 49: карточка предмета — когда под мышью новый предмет; строка
                    // особых сведений скриптов — при каждом наведении. Корабль события — корабль экрана (у сканера —
                    // сканируемый).
                    let ship = match self.screen.as_str() {
                        "Ship" => Some(self.station_ship.unwrap_or(self.my_ship)),
                        _ => self.scan.as_ref().map(|v| v.ship),
                    };
                    let info = src.and_then(|s| super::pilot::info_ref(pilot, s.0));
                    let key = ship.and_then(|ship| match info {
                        Some(i) => Some((mv_proto::form::CARD_INFO, i, ship, 0)),
                        None => self
                            .ship
                            .card_item()
                            .map(|id| (mv_proto::form::CARD_ITEM, id, ship, 0)),
                    });
                    // Экран открыт или перестроен (перестройку с командой подтверждает ответ мира): память о показанном
                    // стёрта, тот же предмет — снова новый. Пока правая панель едет, предмет под мышью не ищется.
                    let busy = self.screen == "Ship" && self.ship.sliding();
                    if !busy
                        && (self.screen != "Ship" || self.ship_pending == 0)
                        && std::mem::take(&mut self.ship.card_again)
                    {
                        self.ship_card_key = self
                            .ship_card_key
                            .filter(|k| k.0 != mv_proto::form::CARD_ITEM);
                        self.ship_card_shown = None;
                    }
                    if self.screen == "Ship" && !busy {
                        // Звук карточки: у сканера его нет; у товара трюма — только если окно показывало другое.
                        let goods = self.ship.card_goods();
                        let now =
                            (self.ship.card_item().map(|id| (id, 0, 0))).or(goods.map(|g| g.0));
                        if now != self.ship_card_shown {
                            self.ship_card_shown = now;
                            let same = goods.is_some_and(|(g, stored)| {
                                !stored && self.ship_card_goods == Some(g)
                            });
                            if now.is_some() && !same {
                                f.events.push(Event::Sound("Sound.ShipItemInfo".into()));
                            }
                            if now.is_some() {
                                self.ship_card_goods = goods.map(|g| g.0);
                            }
                        }
                    }
                    if key != self.ship_card_key && !busy {
                        self.ship_card_key = key;
                        if let Some((kind, id, ship, place)) = key {
                            self.script_out.push(UiCmd::Card {
                                kind,
                                id,
                                ship,
                                place,
                            });
                        }
                    }
                    if src.map(|s| s.0) != self.rank_card {
                        self.rank_card = src.map(|s| s.0);
                        super::pilot::fill_card(
                            f,
                            src,
                            pilot,
                            scan.is_some(),
                            &|k| build::lang(&res.cfg, k),
                            &|k| res.frame(k),
                            &measure,
                        );
                    }
                } else {
                    self.shop_rehover();
                }
            }
        }
    }

    pub fn mouse_down(&mut self) {
        self.ship_grabbed = false;
        if let Some((m, _)) = self.msg.as_mut() {
            m.mouse_down();
            return;
        }
        self.own_mouse_down();
        // Щелчок по полю фильтра поиска — фокус ему.
        if self.screen == "Info"
            && self.info_find
            && let Some(f) = self.form.as_ref()
        {
            let (x, y) = f.mouse;
            if self.search.focus_at(f, x, y) {
                self.refill();
            }
        }
        if let Some((f, _)) = self.face.as_mut() {
            // Кнопки рас — залипающие: форма шлёт щелчок только при отжатии, а экран слушает и
            // «вниз» — щелчок по ещё не нажатой расе.
            let race = f
                .hover
                .filter(|&b| f.nodes[b].name.starts_with("Race") && !f.nodes[b].btn.down)
                .map(|b| f.nodes[b].name.clone());
            f.mouse_down();
            // Раса и стрелки портрета действуют на нажатие.
            let mut names = f.press_clicks();
            names.extend(race);
            for n in names {
                let out = self.face_press(&n);
                self.out.extend(out);
            }
            return;
        }
        if let Some(w) = self.cham.as_mut() {
            w.mouse_down();
            return;
        }
        if let Some(w) = self.rewards_win.as_mut() {
            let o = w.mouse_down(&mut self.res);
            let out = self.rewards_out(o);
            self.out.extend(out);
            return;
        }
        if let Some(c) = self.count.as_mut() {
            let (x, y) = c.form.mouse;
            let bar = c.form.find("BarRange").map(|id| c.form.nodes[id].rect);
            if bar.is_some_and(|r| r.has(x, y)) {
                c.drag = true;
                bar_drag(c, x);
            }
            c.form.mouse_down();
            // `Add`, `Sub` — шаг сразу, повтор через 300 мс.
            self.step_hold = (c.form.pressed)
                .map(|b| c.form.nodes[b].name.clone())
                .filter(|n| count_step(c, n))
                .map(|n| (n, self.now + 300));
            return;
        }
        // Полоса панели доп. сведений экрана корабля и сканера: мышь — полосе.
        if matches!(self.screen.as_str(), "Ship" | "Scaner")
            && let Some(f) = self.form.as_mut()
        {
            let res = &self.res;
            if super::pilot::add_info_down(f, &mut self.add_info_sb, &|k| res.frame(k)) {
                return;
            }
        }
        // Полосы разговора правительства и станции: кнопка — строка сразу и с повтором
        // (500, затем 50 мс), дорожка — окно, бегунок тащится.
        if matches!(self.screen.as_str(), "Gov" | "RuinsTalk")
            && let Some(f) = self.form.as_mut()
        {
            let res = &self.res;
            let frame = |k: &str| res.frame(k);
            if super::textscroll::down_in(f, &super::textscroll::TALK, &mut self.talk_sb, &frame) {
                return;
            }
            if super::station::answers_down(f, &mut self.ans_sb, &frame) {
                if self.screen == "Gov" {
                    gov::hover(f);
                }
                return;
            }
        }
        let top = self.ribbon_top();
        if self.info_news()
            && let Some(f) = self.form.as_mut()
        {
            let page = f.find("PanelInfo").map_or(416, |p| f.nodes[p].size.1);
            if let Some(dy) = self.info_sb.down(f, "Info", top, (self.info_line, page)) {
                super::textscroll::look(f, "Info", &self.info_sb);
                if dy != 0 {
                    self.info_scroll(dy);
                }
                return;
            }
        }
        // Стрелки поля магазина снаряжения листают по нажатию, а не по отпусканию.
        if self.screen == "EquipmentShop"
            && let Some(f) = self.form.as_mut()
            && let Some(b) = f.hover.filter(|&b| !f.nodes[b].btn.disable)
            && let Some(dir) = match f.nodes[b].name.as_str() {
                "Left" => Some(-1),
                "Right" => Some(1),
                _ => None,
            }
        {
            self.shop.page(f, dir);
        }
        if self.rename_drone() {
            self.ship_grabbed = true;
            return;
        }
        // Полоса наград экрана корабля — на нажатие: вещь из руки
        // возвращается, открывается экран наград. Отпускание после этого пропускается.
        if self.screen == "Ship"
            && let Some(f) = self.form.as_mut()
            && !f.over_press_code()
            && self.ship.over_strip(f)
        {
            self.ship_grabbed = true;
            self.open_rewards();
            return;
        }
        if let Some(f) = self.form.as_mut() {
            // Обе стороны переключения FixDisable выбирают комплект уже на нажатии.
            let compl = f
                .hover
                .filter(|&b| {
                    self.screen == "Ship"
                        && f.nodes[b].name.starts_with("Compl")
                        && !f.nodes[b].btn.disable
                })
                .map(|b| (b, f.nodes[b].btn.down));
            f.mouse_down();
            if let Some((b, was)) = compl.filter(|(b, was)| f.nodes[*b].btn.down != *was) {
                let name = f.nodes[b].name.clone();
                if was {
                    f.events
                        .retain(|e| !matches!(e, Event::Click(n) if n == &name));
                }
                self.ship_grabbed = true;
                let cmds = self.ship_act(Some(name));
                self.out.extend(cmds);
            } else if self.screen == "Ship"
                && let Some(arrow) = ship_arrow(f)
                    .or_else(|| (!f.over_press_code() && self.ship.press_zone(f)).then_some(None))
            {
                // Места снаряжения и артефактов, ячейки трюма и стрелки его листания слушают нажатие.
                self.ship_grabbed = true;
                // Стрелка — и повтор через 500 мс.
                self.step_hold = arrow.clone().map(|n| (n, self.now + 500));
                let cmds = self.ship_act(arrow);
                self.out.extend(cmds);
                self.ship_count();
            }
        }
    }

    /// Повтор шага, пока кнопка нажата: каждые 50 мс. Мышь отпущена или ушла, кнопка на краю погасла — конец.
    fn step_tick(&mut self, now: u64) {
        let Some((name, next)) = self.step_hold.take() else {
            return;
        };
        let form = match &self.count {
            Some(c) => Some(&c.form),
            None => self.form.as_ref().filter(|_| self.screen == "Ship"),
        };
        let held = form.is_some_and(|f| {
            f.pressed
                .is_some_and(|b| f.nodes[b].name == name && !f.nodes[b].btn.disable)
        });
        if !held {
            return;
        }
        if now < next {
            self.step_hold = Some((name, next));
            return;
        }
        if let Some(c) = self.count.as_mut() {
            count_step(c, &name);
        } else if let Some(f) = self.form.as_mut() {
            let cfg = &self.res.cfg;
            self.ship.click(f, Some(&name), &|k| build::lang(cfg, k));
        }
        self.step_hold = Some((name, now + 50));
    }

    /// Отпускание: события форм → команды клиенту.
    pub fn mouse_up(&mut self) -> Vec<UiCmd> {
        self.step_hold = None;
        let grabbed = std::mem::take(&mut self.ship_grabbed);
        if let Some((m, _)) = self.msg.as_mut() {
            return match m.mouse_up() {
                Some(a) => self.answer(a),
                None => vec![],
            };
        }
        if let Some((f, _)) = self.face.as_mut() {
            f.mouse_up();
            let mut clicks = Vec::new();
            f.events.retain(|e| match e {
                Event::Click(n) => {
                    clicks.push(n.clone());
                    false
                }
                Event::Sound(_) => true,
            });
            let mut out = Vec::new();
            for c in clicks {
                out.extend(self.face_press(&c));
            }
            return out;
        }
        if let Some(w) = self.cham.as_mut() {
            return match w.mouse_up() {
                Some(p) => self.cham_close(p),
                None => vec![],
            };
        }
        if let Some(c) = self.count.as_mut() {
            c.drag = false;
            c.form.mouse_up();
            let ev = std::mem::take(&mut c.form.events);
            return self.count_events(ev);
        }
        if let Some(w) = self.rewards_win.as_mut() {
            // Нажатие, которое открыло экран наград, самому экрану не щелчок.
            if grabbed {
                return std::mem::take(&mut self.out);
            }
            let o = w.mouse_up(&mut self.res);
            return self.rewards_out(o);
        }
        if grabbed && self.screen == "Ship" {
            if let Some(f) = self.form.as_mut() {
                f.mouse_up();
                f.events.retain(|e| matches!(e, Event::Sound(_)));
            }
            return std::mem::take(&mut self.out);
        }
        // Экран корабля: щелчок по кнопке нижней панели или разделов — выход, как `Esc` (взятое в руку
        // сперва возвращается), а действия кнопки нет.
        if self.panel_under_ship() {
            return self.ship_panel_exit();
        }
        // Щелчок вне окна экрана корабля: отпускание не на
        // непрозрачных точках его панелей и не в рамках его частей — экран закрывается сразу; предмет из руки сперва
        // возвращается.
        if self.screen == "Ship"
            && super::settings::live().click_close
            && self
                .form
                .as_ref()
                .is_some_and(|f| f.hover.is_none() && !self.ship.over_zone(f) && ship_outside(f))
        {
            let space = self.space;
            if let Some(f) = self.form.as_mut() {
                f.mouse_up();
                f.events.retain(|e| matches!(e, Event::Sound(_)));
            }
            if self.ship.hand().is_some() {
                self.escape();
            }
            self.escape();
            let mut out = std::mem::take(&mut self.esc_out);
            out.extend(space.then_some(UiCmd::CloseShip));
            return out;
        }
        // Сканер закрывает любое отпускание мимо окна, настройка не спрашивается; пока панель едет — нет.
        if self.screen == "Scaner"
            && !grabbed
            && self.now.saturating_sub(self.scan_at) >= SCAN_SLIDE_MS
            && self
                .form
                .as_ref()
                .is_some_and(|f| f.hover.is_none() && !self.ship.over_strip(f) && scan_outside(f))
        {
            if let Some(f) = self.form.as_mut() {
                f.mouse_up();
                f.events.retain(|e| matches!(e, Event::Sound(_)));
            }
            return if self.close_scan() {
                vec![UiCmd::CloseScan]
            } else {
                std::mem::take(&mut self.out)
            };
        }
        // Щелчок по полосе наград сканера — экран наград; у экрана корабля — на нажатие.
        if self.screen == "Scaner"
            && let Some(f) = self.form.as_mut()
            && self.ship.over_strip(f)
        {
            f.mouse_up();
            f.events.retain(|e| matches!(e, Event::Sound(_)));
            self.open_rewards();
            return vec![];
        }
        // Панель исследования необитаемой планеты: находки, полоса зондов, орбиты — по точке щелчка.
        if self.screen == "PlanetNO"
            && let Some(f) = self.form.as_mut()
        {
            let (x, y) = f.mouse;
            if let Some(mut cmds) = self.wild.click(f, x, y) {
                f.mouse_up();
                f.events.retain(|e| matches!(e, Event::Sound(_)));
                // Места в трюме меньше веса находки — мигает предупреждение трюма, находка остаётся.
                if cmds
                    .first()
                    .is_some_and(|cmd| self.wild.too_heavy(cmd, self.view.free))
                {
                    cmds.clear();
                    self.flash = Some(Flash {
                        start: None,
                        money: false,
                        space: true,
                        shown: None,
                    });
                }
                let laid = self.probes_laid();
                self.refill();
                return cmds.into_iter().map(UiCmd::Wild).chain(laid).collect();
            }
        }
        let mut out = Vec::new();
        let mut regov = false;
        self.info_sb.up();
        self.talk_sb.up();
        self.ans_sb.up();
        if self.add_info_sb.up() {
            return out;
        }
        if self.info_news()
            && let Some(f) = self.form.as_ref()
        {
            let (x, y) = f.mouse;
            let k = f.nodes.iter().find_map(|n| {
                n.name
                    .strip_prefix("MvMem")
                    .filter(|_| n.rect.has(x, y) && n.clip.has(x, y))?
                    .parse::<usize>()
                    .ok()
            });
            if let Some(t) = k.and_then(|k| self.info_note(k)) {
                if let Some(f) = self.form.as_mut() {
                    f.swallow_up();
                }
                return self.add_note(t);
            }
        }
        if self.screen == "Info"
            && self.info_find
            && let Some(f) = self.form.as_mut()
            && self.search.label_release(f)
        {
            return vec![];
        }
        // «Запомнить» записи выдачи поиска: заметка «заголовок, текст».
        if self.screen == "Info"
            && self.info_find
            && let Some(f) = self.form.as_ref()
        {
            let (x, y) = f.mouse;
            let k = f.nodes.iter().find_map(|n| {
                n.name
                    .strip_prefix("MvSMem")
                    .filter(|_| n.active && n.rect.has(x, y) && n.clip.has(x, y))?
                    .parse::<usize>()
                    .ok()
            });
            if let Some((t, goods)) = k.and_then(|k| self.search_note(k).zip(self.search_goods(k)))
            {
                if let Some(f) = self.form.as_mut() {
                    f.swallow_up();
                }
                return self.add_note_keyed(t, goods);
            }
        }
        let mut ship_click = false;
        // Коды, поставленные этим отпусканием, — после `coded`: обработчик, оборвавший раздачу, их снимает.
        let coded = self.form.as_ref().map_or(0, |f| f.code_ev.len());
        let told = self.script_out.len();
        let half = self.goods_half();
        let ev = match self.form.as_mut() {
            Some(f) => {
                f.mouse_up();
                if half {
                    f.cut_press(coded);
                }
                if self.screen == "EquipmentShop" {
                    // Покупка — отпускание над ячейкой: отказ — звук `Sound.NoMoney` / `NoSize`
                    // (у корпуса — ещё окно «Не хватает N cr»), иначе — окно-вопрос; «да» — `answer`.
                    let lang = |k: &str| build::lang(&self.res.cfg, k);
                    let (text, icon, buy) = match self.shop.click(f) {
                        Click::Ask(id) => (self.shop.question(id, &lang), Icon::Question, Some(id)),
                        Click::Refuse {
                            sound,
                            short,
                            money,
                            space,
                        } => {
                            f.events.push(Event::Sound(sound.into()));
                            self.flash = Some(Flash {
                                start: None,
                                money,
                                space,
                                shown: None,
                            });
                            let t = short.and_then(|n| {
                                lang("FormShop.NoMoney")
                                    .map(|t| t.replace("<Money>", &n.to_string()))
                            });
                            (t, Icon::Error, None)
                        }
                        Click::None => (None, Icon::Info, None),
                    };
                    let size = f.size;
                    if let Some(t) = text {
                        self.msg = if let Some(id) = buy {
                            let swap = hull_swap(&self.shop_view, id);
                            let price = self.shop_view.items.iter().find(|i| i.id == id);
                            let price = price.map(shop::full_price);
                            let m = MsgBox::shop_question(&mut self.res, size, &t)
                                .map(|m| (m, vec![UiCmd::BuyItem { id, swap, price }]));
                            self.buy_text = Some(t);
                            m
                        } else {
                            MsgBox::open(&mut self.res, size, &t, icon, false, false)
                                .map(|m| (m, vec![]))
                        };
                    }
                    self.help = None;
                }
                if matches!(self.screen.as_str(), "Ship" | "Scaner") {
                    ship_click = true;
                }
                // Экран правительства: «Пока» — назад на планету, как `ButFormClose`; вопрос, согласие и
                // «подумать» — серверу; торг — здесь же.
                // Полосы текста и ответов разговора — на нажатии (`PlanetUi::mouse_down`), не здесь.
                // Станция: ответ по номеру — серверу, заблокированный — без действия.
                if self.screen == "RuinsTalk"
                    && let Some(id) = super::station::answer_at(f)
                {
                    self.station_portrait.queued = true;
                    // Ответ обрывает раздачу: кнопке, лежащей над строкой, отпускания нет.
                    f.events.retain(|e| matches!(e, Event::Sound(_)));
                    f.cut_press(coded);
                    if self.talk_gate.pass() {
                        super::station::answer_chosen(f, self.talk_snaps.contains(&id));
                        if self.station.kind == "Bridge" {
                            // При выборе ответа на мостике старые строки исчезают до
                            // открытия окна мода. Сама реплика остаётся за ним.
                            self.station.answers.clear();
                            regov = true;
                        }
                        self.out.push(UiCmd::TalkAnswer { id });
                    }
                }
                let mut act = (self.screen == "Gov").then(|| gov::act_at(f)).flatten();
                if act.is_some() && self.gov_wait.is_some()
                    || matches!(act, Some(gov::Act::Script(_))) && !self.talk_gate.pass()
                {
                    act = None;
                    f.events.retain(|e| matches!(e, Event::Sound(_)));
                    f.cut_press(coded);
                }
                // Выбранный ответ — «речь» со следующего круга.
                self.gov_portrait.queued |= act.is_some();
                if let Some(a) = act {
                    f.events.retain(|e| matches!(e, Event::Sound(_)));
                    f.cut_press(coded);
                    let keep = matches!(a, gov::Act::Script(id) if self.talk_snaps.contains(&id));
                    super::station::answer_chosen(f, keep);
                }
                if matches!(
                    act,
                    Some(
                        gov::Act::Ask
                            | gov::Act::Accept
                            | gov::Act::Think
                            | gov::Act::QuestClose
                            | gov::Act::RobotClose
                            | gov::Act::RejectYes
                    )
                ) {
                    self.gov_wait = Some(GovWait::Choice);
                }
                match act {
                    Some(gov::Act::Exit) => f.events.push(Event::Click("ButFormClose".into())),
                    Some(gov::Act::Script(id)) => self.out.push(UiCmd::TalkAnswer { id }),
                    Some(gov::Act::Ask) => self.out.push(UiCmd::QuestAsk),
                    Some(gov::Act::Accept) => self.out.push(UiCmd::QuestAccept {
                        haggle: self.talk.haggle,
                    }),
                    Some(gov::Act::Think) => self.out.push(UiCmd::QuestDecline),
                    Some(gov::Act::QuestClose) => self.out.push(UiCmd::QuestClose),
                    Some(gov::Act::RobotClose) => self.out.push(UiCmd::RobotClose),
                    Some(gov::Act::RejectYes) => self.out.push(UiCmd::RobotRejectAll),
                    Some(gov::Act::Support(support)) => self.out.push(UiCmd::RobotTake { support }),
                    Some(gov::Act::SurrenderNormal) => {
                        self.out.push(UiCmd::RobotSurrender { prison: false })
                    }
                    Some(gov::Act::SurrenderPrison) => {
                        self.out.push(UiCmd::RobotSurrender { prison: true })
                    }
                    Some(gov::Act::GoToPrison) => self.out.push(UiCmd::Prison { freed: false }),
                    Some(gov::Act::PrisonContinue) => self.out.push(UiCmd::Prison { freed: true }),
                    Some(
                        a @ (gov::Act::Easy
                        | gov::Act::Hard
                        | gov::Act::RobotTake
                        | gov::Act::RobotRejectAll
                        | gov::Act::RejectNo
                        | gov::Act::Bribe
                        | gov::Act::BribeYes
                        | gov::Act::BribeNo
                        | gov::Act::Map
                        | gov::Act::MapYes
                        | gov::Act::MapNo
                        | gov::Act::Bail
                        | gov::Act::BailShip(_)
                        | gov::Act::BailNo),
                    ) => {
                        let stars = &self.stars;
                        let star = |id: u32| {
                            stars
                                .iter()
                                .find(|s| s.0 == id)
                                .map(|s| s.1.clone())
                                .unwrap_or_default()
                        };
                        let res = &self.res;
                        let date = |d: i32| super::space_hud::date(res, d.max(0) as u32);
                        let lang = |k: &str| build::lang(&res.cfg, k);
                        let c = gov::Ctx {
                            player: &self.player,
                            rank: self.pilot.rank,
                            day: self.day as i32,
                            star: &star,
                            date: &date,
                            lang: &lang,
                        };
                        let next = match a {
                            gov::Act::RobotTake => gov::robot_support(&self.talk, &c),
                            gov::Act::RobotRejectAll | gov::Act::RejectNo => {
                                gov::robot_reject(&self.talk, a, &c)
                            }
                            gov::Act::Bribe | gov::Act::BribeYes | gov::Act::BribeNo => {
                                gov::bribe_act(
                                    &self.talk,
                                    a,
                                    self.bribe.as_ref(),
                                    &c,
                                    self.view.money,
                                    &self.view.planet,
                                )
                            }
                            gov::Act::Map | gov::Act::MapYes | gov::Act::MapNo => {
                                gov::map_act(&self.talk, a, self.map.as_ref(), &c, self.view.money)
                            }
                            gov::Act::Bail | gov::Act::BailShip(_) | gov::Act::BailNo => {
                                gov::bail_act(&self.talk, a, &self.jail, &c, self.view.money)
                            }
                            _ => gov::haggle(&self.talk, a, &c),
                        };
                        let payment = match a {
                            gov::Act::BailShip(ship) => self
                                .jail
                                .iter()
                                .find(|p| p.ship == ship)
                                .map(|p| UiCmd::GovBail {
                                    ship,
                                    price: p.price,
                                }),
                            gov::Act::BribeYes => Some(UiCmd::GovBribe),
                            gov::Act::MapYes => self.map.as_ref().map(|m| UiCmd::GovBuyMap {
                                place: m.place,
                                price: m.price,
                            }),
                            _ => None,
                        };
                        if let Some(cmd) = payment {
                            self.gov_wait = Some(GovWait::Payment(Box::new(next)));
                            self.out.push(cmd);
                        } else {
                            // Снова главное меню: сдача задания и строки скриптов — от сервера.
                            if next.is_main() {
                                self.out.push(UiCmd::GovMenu);
                            }
                            self.talk = next;
                            gov::main_extras(
                                &mut self.talk,
                                self.bribe.as_ref(),
                                self.map.as_ref(),
                                &self.jail,
                                self.no_quest,
                                &c,
                            );
                            regov = true;
                        }
                    }
                    None => {}
                }
                let (sounds, rest): (Vec<Event>, Vec<Event>) = std::mem::take(&mut f.events)
                    .into_iter()
                    .partition(|e| matches!(e, Event::Sound(_)));
                f.events = sounds;
                rest
            }
            None => vec![],
        };
        if ship_click {
            let button = ev.iter().find_map(ship_button);
            // Нажали в другом месте, отпустили над местом схемы или ячейкой трюма — они слушают только нажатие.
            let skip =
                button.is_none() && (self.form.as_ref()).is_some_and(|f| self.ship.press_spot(f));
            if !skip {
                out.extend(self.ship_act(button));
            }
        }
        // Своё окно мода: его кнопки — только код на сервере (протокол 139), не обработчики штатных экранов.
        if !self.own_shown() {
            out.extend(self.screen_events(ev));
        }
        // Действие, после которого экран корабля закрывается или строится заново, обрывает раздачу; крестик торговли,
        // открытой из разговора, — тоже.
        if (self.ship_broke(told, &out) || out.iter().any(|c| matches!(c, UiCmd::ShipTradeClose)))
            && let Some(f) = self.form.as_mut()
        {
            f.cut_press(coded);
        }
        if regov {
            self.refill();
        }
        self.ship_count();
        // Окно открыто — код кнопки ждёт ответа.
        self.hold_code(coded, 0);
        out.append(&mut self.out);
        out
    }

    /// Мышь над непрозрачной точкой половин «рынок» и «трюм» торговли (картинки `DownLeft`, `DownRight`, включены они или
    /// нет): любое отпускание там забирает сам экран, кнопки модов его не получают.
    fn goods_half(&mut self) -> bool {
        if self.screen != "GoodsShop" || self.own_shown() {
            return false;
        }
        let Some(f) = self.form.as_ref() else {
            return false;
        };
        let (x, y) = f.mouse;
        ["DownLeft", "DownRight"].into_iter().any(|name| {
            let Some(n) = f.find(name).map(|id| &f.nodes[id]) else {
                return false;
            };
            let key = n.param("Image").map(crate::forms::layout::key_of);
            n.rect.has(x, y)
                && key
                    .and_then(|k| self.res.pic(k))
                    .and_then(|p| p.mask.as_ref().map(|m| (p.size, m.clone())))
                    .is_some_and(|((w, h), m)| {
                        let r = crate::forms::Rect::new(n.rect.x, n.rect.y, w as i32, h as i32);
                        m.hit_in(r, x, y)
                    })
        })
    }

    /// Щелчок левой на экране корабля и сканера: места схемы и ячейки трюма — на нажатие, остальное — на отпускание; `button` — кнопка формы. Окно количества откроет `ship_count`.
    fn ship_act(&mut self, button: Option<String>) -> Vec<UiCmd> {
        let mut out = Vec::new();
        // У станции отношение не проверяется.
        self.ship.no_sale = !self.at_station && self.relation_bad();
        let Some(f) = self.form.as_mut() else {
            return out;
        };
        let lang = |k: &str| build::lang(&self.res.cfg, k);
        if matches!(button.as_deref(), Some("DestrInto" | "CustomBridgeInto")) {
            // Обрабатывается один раз вместе с клавишей B в ship_bridge.
        } else if button.is_none() && f.over_press_code() {
            // Кнопка мода поверх ячейки (ExtraArtSlots). Вызов уже в очереди
            // формы. Предмет под кнопкой не трогаем, рука нужна серверу.
        } else if button.is_none()
            && let Some((key, hand, target)) = self.ship.pour_at(f)
        {
            let text = lang(key).unwrap_or_else(|| key.to_string());
            self.ship.ask_here(f);
            self.msg = MsgBox::open(&mut self.res, f.size, &text, Icon::Question, true, false)
                .map(|m| (m, vec![UiCmd::ItemOnItem { hand, target }]));
        } else if let Some(b @ ("SellAllFromStorage" | "SellAllFromHold")) = button.as_deref() {
            // «Продать всё со склада (из трюма)»: оценка 0 — ничего; плохое отношение планеты —
            // окно-отказ без продажи; иначе вопрос «… за <Cost> cr?», «да» — шаги по порядку с вопросами
            // о транклюкаторе и незаконном товаре (`sell_next`).
            let (sum, steps) = if self.at_station && self.station.kind == "Bridge" {
                (0, Vec::new())
            } else if b == "SellAllFromHold" {
                self.ship.sell_all_hold()
            } else {
                self.ship.sell_all_storage()
            };
            let size = f.size;
            // У станции отношение не проверяется.
            if sum > 0 && self.ship.no_sale {
                self.msg = bad_relation_msg(&self.view, &self.pilot.char_name, &mut self.res, size);
            } else if let (Some(t), true) = (lang(&format!("FormShip.{b}")), sum > 0) {
                let t = t.replace("<Cost>", &sum.to_string());
                self.msg = MsgBox::open(&mut self.res, size, &t, Icon::Question, true, false).map(
                    |mut m| {
                        m.sell = Some(Box::new(SellRun {
                            hold_ship: self.station_ship.filter(|_| b == "SellAllFromHold"),
                            steps: steps.into(),
                            wait: SellWait::Total,
                            illegal: None,
                            sold: false,
                        }));
                        (m, vec![])
                    },
                );
            }
        } else if let Some(b @ ("LoadRocketsInSlots" | "LoadRocketsInHold")) = button.as_deref() {
            let hold = b == "LoadRocketsInHold";
            let size = f.size;
            self.msg = load_all_msg(&self.ship, &mut self.res, self.ship_view.money, hold, size);
        } else {
            let was = self.ship.hand().cloned();
            let mut cmds = self.ship.click(f, button.as_deref(), &lang);
            // Взял с места или из трюма, вернул щелчком в свою ячейку склада — перестройка без команды; в гипере
            // и перед аркадным боем — простая перерисовка.
            if cmds.is_empty() && !self.over_arcade && self.ship.moved_by_hand(was.as_ref()) {
                (self.ship_trans, self.ship_trans_was) = (false, false);
            }
            let had_action = !cmds.is_empty();
            // Вживление микромодуля — сначала вопрос, «да» — команда.
            if let Some(k) = cmds
                .iter()
                .position(|c| matches!(c, ShipCmd::Implant { .. }))
                && let ShipCmd::Implant { module, item, text } = cmds.remove(k)
            {
                let size = f.size;
                self.msg = MsgBox::open(&mut self.res, size, &text, Icon::Question, true, false)
                    .map(|m| (m, vec![UiCmd::Implant { module, item }]));
            }
            let ask = illegal_sale(&mut cmds, &self.ship, &mut self.res, f.size)
                .or_else(|| drone_sale(&mut cmds, &self.ship, &mut self.res, f.size));
            let asked = ask.is_some();
            if asked {
                self.msg = ask;
            }
            let cmds = split_throw(cmds, &mut self.count_throw);
            let cmds = split_stack(cmds, &self.ship, true, &mut self.count_stack);
            let cmds = split_store(cmds, &mut self.count_store);
            let cmds = split_refill(cmds, &mut self.count_refill, f);
            let immediate = split_sell(cmds, &mut self.count_goods);
            let lang = |k: &str| build::lang(&self.res.cfg, k);
            let waits = asked
                || self.count_throw.is_some()
                || self.count_stack.is_some()
                || self.count_store.is_some()
                || self.count_refill.is_some()
                || self.count_goods.is_some();
            // Взял с корабля, положил в свою ячейку или на своё место — тоже перестройка, хотя команды может не
            // быть.
            let moved = std::mem::take(&mut self.ship.moved) && !waits;
            if waits {
                // До ответа в окне взятое остаётся в руке.
                self.ship.hold_hand(f, was, &lang);
            } else {
                self.ship.commit(f, &lang);
            }
            if !had_action || !immediate.is_empty() {
                let acted = !world_rebuilds(&immediate, &self.ship)
                    && (moved || ship_acted(&immediate, &self.ship));
                self.script_out
                    .extend(ship_rebuilt(&mut self.ship, self.station_ship, acted));
            }
            let redraw = self.ship.redraw_only();
            if !self.ship.still() && ring_acts(&immediate, redraw)
                || restacks(&immediate, &self.ship_view, redraw)
            {
                self.ship.ring_again(true);
            }
            out.extend(immediate);
        }
        // Слот 3 без денег и на единицу: звук и мигание денег, как отказ «нет денег».
        if std::mem::take(&mut self.ship.no_money) {
            f.events.push(Event::Sound("Sound.NoMoney".into()));
            self.flash = Some(Flash {
                start: None,
                money: true,
                space: false,
                shown: None,
            });
        }
        if let Some(m) = ship_refusal(&mut self.ship, &mut self.res, f, &self.pilot.char_name) {
            self.msg = Some((m, vec![]));
        }
        if std::mem::take(&mut self.ship.refusal_sale) {
            self.msg = bad_relation_msg(&self.view, &self.pilot.char_name, &mut self.res, f.size);
        }
        self.help = None;
        out
    }

    /// Окно количества для продажи стопки товара с экрана корабля: та же
    /// продажа, что в торговле, строка продажи этого товара.
    fn ship_count(&mut self) {
        let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
        if let Some((id, k)) = self.count_refill.take() {
            self.open_refill(id, k, size);
            return;
        }
        if let Some((op, id)) = self.count_stack.take() {
            self.open_stack(op, id, size);
            return;
        }
        if let Some((to, kind, count, cell, onto)) = self.count_store.take() {
            self.open_store(to, kind, count, cell, onto, size);
            return;
        }
        if let Some((kind, count, stored)) = self.count_throw.take() {
            self.open_throw(kind, count, stored, size);
            return;
        }
        let Some((kind, count, store)) = self.count_goods.take() else {
            return;
        };
        let k = usize::from(kind);
        if let Some(i) = ROW_GOODS.iter().position(|&r| r == k) {
            // Продаётся рука, а не весь трюм игрока: товар мог быть взят со склада.
            let hold = std::mem::replace(&mut self.view.goods[k].hold, count);
            self.open_count(10 + i, size);
            self.view.goods[k].hold = hold;
            if let Some(c) = self.count.as_mut() {
                c.hand_sale = Some(store);
                let name = build::lang(&self.res.cfg, &format!("Items.Goods.Name.{}", kind + 1))
                    .unwrap_or_default()
                    .to_lowercase();
                if let Some(t) = build::lang(&self.res.cfg, "FormShip.SellItem") {
                    let name = format!("<color=0,50,200>{name}</color>");
                    c.form.set_text("Caption", &t.replace("<Name>", &name));
                }
            }
        }
    }

    pub fn press_named(&mut self, name: &str) -> Vec<UiCmd> {
        // `hover:<имя>` — только навести мышь (карточки, подсказки).
        let (name, only_hover) = match name.strip_prefix("hover:") {
            Some(n) => (n, true),
            None => (name, false),
        };
        // Открыто окно вопроса, окно количества или выбор лица — их кнопки (`Ok`, `Sub`, `Max`) первыми, как в тестах
        // экрана.
        let Some(r) = [
            self.msg.as_ref().map(|(m, _)| &m.form),
            self.count.as_ref().map(|c| &c.form),
            self.face.as_ref().map(|(f, _)| f),
            self.form.as_ref(),
        ]
        .into_iter()
        .flatten()
        .find_map(|f| node_rect(f, name)) else {
            return vec![];
        };
        self.mouse_move(r.x + r.w / 2, r.y + r.h / 2);
        if only_hover {
            return vec![];
        }
        self.mouse_down();
        self.mouse_up()
    }

    /// Цифра `d` 1…9 на экране своего корабля: `Ctrl` — запомнить надетое в комплектацию `d − 1`
    /// (звук `Sound.UserMsgAdd`, окно `FormShip.SetHotEqu`), иначе — выбрать её и надеть (не выбранная). `None` —
    /// клавиша не этого экрана.
    pub fn compl_key(&mut self, d: u8, ctrl: bool) -> Option<Vec<UiCmd>> {
        if self.screen != "Ship"
            || self.ship.scan
            || self.alt
            || self.msg.is_some()
            || self.count.is_some()
            || self.cham.is_some()
            || self.rewards_win.is_some()
            || !(1..=9).contains(&d)
        {
            return None;
        }
        let k = d - 1;
        // Предмет в руке остаётся в ней и в наборах не участвует.
        let hand = self.ship.held_item();
        let sel = self.ship_view.configs.as_ref().map(|(s, _)| *s)?;
        if !ctrl {
            return Some(if sel == k {
                vec![]
            } else {
                vec![UiCmd::ComplPick {
                    k,
                    install: true,
                    hand,
                }]
            });
        }
        let t = build::lang(&self.res.cfg, "FormShip.SetHotEqu")
            .map(|t| t.replace("<Key>", &format!("\"{d}\"")));
        if let Some(f) = self.form.as_mut() {
            f.events.push(Event::Sound("Sound.UserMsgAdd".into()));
            if let Some(t) = t {
                let size = f.size;
                self.msg = MsgBox::open(&mut self.res, size, &t, Icon::Info, false, false)
                    .map(|m| (m, vec![]));
            }
        }
        Some(vec![UiCmd::ComplSave { k, hand }])
    }

    /// Центр элемента `name` на карте галактики (`ButJump`) или нижней панели космоса (`MvMsg<i>`, `PM_*`), если его
    /// нет на экране планеты и в окне количества: шаги без рук щёлкают туда мышью игры — эти формы мышь получают через
    /// [`crate::game::Game`].
    pub fn outer_node_center(&self, name: &str) -> Option<(f32, f32)> {
        let inner = [
            self.msg.as_ref().map(|(m, _)| &m.form),
            self.count.as_ref().map(|c| &c.form),
            self.face.as_ref().map(|(f, _)| f),
            self.form.as_ref(),
        ]
        .into_iter()
        .flatten()
        .any(|f| node_rect(f, name).is_some());
        if inner {
            return None;
        }
        [self.galaxy.as_ref(), self.hud.as_ref()]
            .into_iter()
            .flatten()
            .find_map(|f| node_rect(f, name))
            .map(|r| ((r.x + r.w / 2) as f32, (r.y + r.h / 2) as f32))
    }

    /// Картинка планеты посадки пришла или сменилась: в буферы экрана.
    /// Планеты выдачи поиска на экране (графика и размер) — заказать их шары.
    pub fn search_planet_graphs(&self) -> Vec<(String, i32)> {
        if self.screen != "Info" || !self.info_find || !self.search.ribbon {
            return Vec::new();
        }
        self.search
            .result
            .as_ref()
            .map(|(_, e)| {
                e.iter()
                    .filter(|e| e.kind == mv_proto::SEARCH_PLANET)
                    .map(|e| (e.graph.clone(), e.size))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_search_pics(
        &mut self,
        pics: &std::collections::HashMap<String, (crate::gfx::TexId, (u32, u32))>,
    ) {
        if pics.is_empty() {
            return;
        }
        let Some(f) = self.form.as_mut() else {
            return;
        };
        for n in f.nodes.iter_mut() {
            if let Some(g) = n.p.get("MvPlanetGraph")
                && let Some(&pic) = pics.get(g)
            {
                n.buf = Some(pic);
            }
        }
    }

    pub fn set_planet_pic(&mut self, pic: Option<(crate::gfx::TexId, (u32, u32))>) {
        if pic != self.planet_pic {
            self.planet_pic = pic;
            self.put_planet_pic();
        }
    }

    /// Картинка планеты в буферах.
    fn put_planet_pic(&mut self) {
        let (Some((t, size)), Some(f)) = (self.planet_pic, self.form.as_mut()) else {
            return;
        };
        if let Some(id) = f.find("PanelInfo_Image") {
            f.set_buf("PanelInfo_Image", t, size);
            f.nodes[id].p.insert("MvFit".into(), "43".into());
        }
        if let Some(id) = f.find("GraphBufFace")
            && f.nodes[id].kind == crate::forms::Kind::GraphBuf
        {
            f.set_buf("GraphBufFace", t, size);
            f.nodes[id].p.insert("MvStretch".into(), "True".into());
        }
    }

    /// Имена для подстановок текстов заданий: игрок и звёзды (от игры).
    pub fn set_names(&mut self, player: &str, stars: Vec<(u32, String)>) {
        self.player = player.to_string();
        self.stars = stars;
    }

    /// Рамка радара на экране (её место из данных, `x + ΔW`): под ней — панель непрерывных ходов.
    pub fn radar_frame(&self) -> Option<crate::forms::Rect> {
        let g = self.radar_g.as_ref()?;
        let dw = self.hud.as_ref()?.size.0 - 1024;
        let r = g.frame.as_ref().map_or(g.panel, |(r, _)| *r);
        Some(crate::forms::Rect::new(r.x + dw, r.y, r.w, r.h))
    }

    pub fn radar_partner(&self, x: i32, y: i32) -> Option<(u32, crate::forms::Rect)> {
        super::radar::partner_at(self.hud.as_ref()?, x, y)
    }

    /// Мышь на прямоугольнике, над которым карта её движение пропускает, а карточка остаётся: радар, панель напарников, полоса сообщений. Кнопка «к своему кораблю» — не он.
    pub fn hover_passes(&self, x: i32, y: i32) -> bool {
        let on = |f: &crate::forms::Form, n: &str| {
            f.find(n)
                .is_some_and(|id| f.nodes[id].active && f.nodes[id].rect.has(x, y))
        };
        if self.radar_point(x, y).is_some() {
            return !self.radar_center_hit(x, y);
        }
        let f = self.film.as_ref().map(|f| &f.0).or(self.hud.as_ref());
        f.is_some_and(|f| on(f, "MvPartners") || on(f, "PM_PanelMsg"))
    }

    /// Мировая точка под мышью, если мышь на радаре (щелчок — центр камеры).
    pub fn radar_point(&self, x: i32, y: i32) -> Option<(f32, f32)> {
        let at = if self.film.is_some() {
            self.film_radar_geom
        } else {
            self.radar_geom
        };
        super::radar::world_at(at?, x, y)
    }

    /// Мышь на кнопке «к своему кораблю» радара экрана системы.
    pub fn radar_center_hit(&self, x: i32, y: i32) -> bool {
        self.hud
            .as_ref()
            .is_some_and(|f| super::radar::on_center(f, x, y))
    }

    /// Команды, которые экран отдал сам (открытие правительства), — игре.
    pub fn take_out(&mut self) -> Vec<UiCmd> {
        std::mem::take(&mut self.out)
    }

    /// События скриптов экранов — игре; отправляются после команд того же кадра.
    pub fn take_script(&mut self) -> Vec<UiCmd> {
        std::mem::take(&mut self.script_out)
    }

    /// Мышь над кнопкой нижней панели или разделов под экраном корабля: своей, глухой (`MvInert`, см.
    /// `open`), или — где у экрана корабля нет своей кнопки — кнопкой разделов `PP_*` / `PR_*` прежнего экрана, видной
    /// с фона. Кнопка и все её родители включены.
    fn panel_under_ship(&self) -> bool {
        if self.screen != "Ship" {
            return false;
        }
        let Some(f) = self.form.as_ref() else {
            return false;
        };
        let (x, y) = f.mouse;
        let hit = |f: &Form, pick: &dyn Fn(&crate::forms::Node) -> bool| {
            let shown = |mut id: usize| loop {
                if !f.nodes[id].active {
                    break false;
                }
                match f.nodes[id].parent {
                    Some(p) => id = p,
                    None => break true,
                }
            };
            (0..f.nodes.len()).any(|id| {
                let n = &f.nodes[id];
                pick(n) && n.clip.has(x, y) && shown(id)
            })
        };
        if hit(f, &|n| build::yes(n.param("MvInert"))) {
            return true;
        }
        f.hover.is_none()
            && self.under.as_ref().is_some_and(|(u, _)| {
                hit(u, &|n| {
                    n.kind == crate::forms::Kind::Button
                        && (n.name.starts_with("PP_") || n.name.starts_with("PR_"))
                })
            })
    }

    /// Выбор ролика при смене страницы обязателен и для поиска.
    fn info_page(&mut self, find: bool) {
        self.info_find = find;
        self.tv.select(!find, &mut self.ui_rng);
        if find {
            self.search.enter();
        }
        self.refill();
    }

    /// После загрузки ангара первый разговор начнётся только при выборе услуг.
    pub fn station_visible(&self, restoring: bool, talking: bool) -> bool {
        restoring || talking || (self.at_station && self.is_open())
    }

    /// При входе без реплики имя и вид станции уже есть в списке кораблей.
    pub fn station_from_ship(&mut self, name: &str, graph: &str) {
        self.station_name(name);
        self.station.kind = graph.strip_prefix("Ruins.").unwrap_or_default().to_owned();
    }

    /// При загрузке прямо в ангар не заходим по пути в разговор станции.
    pub fn restore_hangar(&mut self, size: (i32, i32), docked: bool) {
        self.at_station = docked;
        self.open("Hangar", size);
    }

    /// Инфоцентр в режиме новостей.
    fn info_news(&self) -> bool {
        self.screen == "Info"
            && self
                .form
                .as_ref()
                .is_some_and(|f| f.find("PanelInfo").is_some_and(|p| f.nodes[p].active))
    }

    fn info_scroll(&mut self, dy: i32) {
        let t = self.ribbon_top().saturating_add(dy).max(0);
        self.set_ribbon_top(t);
        self.refill();
    }

    fn ribbon_search(&self) -> bool {
        self.info_find && self.search.ribbon
    }

    fn ribbon_top(&self) -> i32 {
        if self.ribbon_search() {
            self.search.top
        } else {
            self.info_top
        }
    }

    fn set_ribbon_top(&mut self, t: i32) {
        if self.ribbon_search() {
            self.search.top = t;
        } else {
            self.info_top = t;
        }
    }

    fn ribbon_content(&self) -> i32 {
        if self.ribbon_search() {
            self.search_content
        } else {
            self.info_content
        }
    }

    /// Колесо мыши: в разговоре — прокрутка текста по 3 строки на щелчок колеса, на станции над
    /// ответами — ответов; `false` — колесо не экрану.
    pub fn wheel(&mut self, lines: f32) -> bool {
        if let Some((msg, _)) = self.msg.as_mut() {
            msg.wheel(lines.round() as i32);
            return true;
        }
        // Окно количества: к себе +1, от себя −1.
        if let Some(c) = self.count.as_mut() {
            if lines != 0.0 {
                c.c.step(-(lines.signum() as i32));
            }
            count_show(c);
            return true;
        }
        if let Some(w) = self.rewards_win.as_mut() {
            w.wheel(&mut self.res, lines);
            return true;
        }
        // Экран корабля и сканера: шаг без звука; под окном — ничего.
        if matches!(self.screen.as_str(), "Ship" | "Scaner") {
            if self.cham.is_some() {
                return true;
            }
            let store = self.screen == "Ship" && !self.space && self.wild.view.is_none();
            if let Some(f) = self.form.as_mut() {
                let res = &self.res;
                let down = lines < 0.0;
                if !(self.ship).wheel(f, down, store, &|k| build::lang(&res.cfg, k)) {
                    super::pilot::add_info_wheel(f, down, &|k| res.frame(k));
                }
            }
            return true;
        }
        // Магазин снаряжения: колесо вверх — `Left`, вниз — `Right`, если стрелка доступна.
        if self.screen == "EquipmentShop"
            && let Some(f) = self.form.as_mut()
        {
            self.shop.page_soon(f, if lines > 0.0 { -1 } else { 1 });
            return true;
        }
        if self.info_news() {
            self.info_scroll((-lines * 5.0 * self.info_line as f32).round() as i32);
            return true;
        }
        if !matches!(self.screen.as_str(), "Gov" | "RuinsTalk") {
            return false;
        }
        let Some(f) = self.form.as_mut() else {
            return false;
        };
        if matches!(self.screen.as_str(), "Gov" | "RuinsTalk") {
            let res = &self.res;
            if super::station::answers_wheel(f, lines, &|k| res.frame(k)) {
                if self.screen == "Gov" {
                    gov::hover(f);
                }
                return true;
            }
        }
        let (line, _) = super::textscroll::steps(f);
        let res = &self.res;
        super::textscroll::by(f, (-lines * 3.0 * line as f32).round() as i32, &|k| {
            res.frame(k)
        });
        true
    }

    /// Экран наград: своего корабля с экрана корабля — правка, при видимых 0 — видимых := длина
    /// (команда серверу); цели сканера — только смотреть, закрытие — назад на сканер.
    fn open_rewards(&mut self) {
        let Some(size) = self.form.as_ref().map(|f| f.size) else {
            return;
        };
        let scan = self.screen == "Scaner";
        if !scan {
            if self.station_ship.is_some()
                || self.ship_view.hyper
                || self.ship.arcade
                || self.over_arcade
            {
                return;
            }
            if self.ship.hand().is_some()
                && let Some(f) = self.form.as_mut()
            {
                let back = self.ship.cancel(f, &|k| build::lang(&self.res.cfg, k));
                self.out.extend(back.into_iter().map(ui_cmd));
            }
        }
        let (owner, list, visible) = if scan {
            let Some(s) = self.scan.as_deref() else {
                return;
            };
            (s.ship, &s.rewards, s.rewards_visible)
        } else {
            (
                self.my_ship,
                &self.ship_view.rewards,
                self.ship_view.rewards_visible,
            )
        };
        if let Some((w, first)) =
            super::rewards::RewardsWin::open(&mut self.res, size, list, visible, !scan)
        {
            self.rewards_owner = owner;
            self.rewards_win = Some(w);
            // После полосы наград экран корабля строится заново — без звуков перехода.
            self.ship_rebuilt();
            if !scan {
                let cmds = self.rewards_out(first);
                self.out.extend(cmds);
            }
        }
    }

    /// Ответ экрана наград → команды; «закрыть» — назад на экран корабля, полоса строится заново.
    fn rewards_out(&mut self, o: Option<super::rewards::Out>) -> Vec<UiCmd> {
        use super::rewards::Out;
        match o {
            Some(Out::Swap(i, j)) => vec![UiCmd::RewardsSwap { i, j }],
            Some(Out::Visible(n)) => vec![UiCmd::RewardsVisible { n }],
            Some(Out::Close) => {
                self.rewards_win = None;
                // Возврат на экран своего корабля — перестройка.
                self.ship.ring_again(false);
                self.ship_again();
                self.refill();
                vec![]
            }
            None => vec![],
        }
    }

    /// Строка `Lang.dat` по ключу (отказы в космосе — строкой статуса).
    pub fn lang(&self, key: &str) -> Option<String> {
        build::lang(&self.res.cfg, key)
    }

    /// Карточка корабля под мышью в виде системы: данные, центр и размер объекта на экране; `None` —
    /// спрятать.
    pub fn ship_card(&mut self, c: Option<super::infoship::Shown>) {
        self.card = c;
    }

    /// Ключ картинки портрета корабля по графике.
    /// У станции (графика `Ruins.<вид>`) — `Data.SE.Ruins.<вид>.ImageI`.
    pub fn portrait_key(&self, graph: &str) -> Option<String> {
        let main = &self.res.cfg.main;
        let v = main
            .get(&format!("Data.SE.{graph}.2ImageP"))
            .or_else(|| main.get(&format!("Data.SE.{graph}.ImageI")))?
            .to_string();
        Some(v.rsplit(',').next().unwrap_or(&v).trim().to_string())
    }

    /// Карточка под курсором: событие скриптов — только когда под курсором новый объект;
    /// объект без события (`None`) сбрасывает прежний.
    pub fn card_seen(&mut self, key: Option<(u8, u32, u32, u32)>) {
        if key == self.card_key {
            return;
        }
        self.card_key = key;
        if let Some((kind, id, ship, place)) = key {
            self.script_out.push(UiCmd::Card {
                kind,
                id,
                ship,
                place,
            });
        }
    }

    /// Карточка без события (плёнка дня): объект запоминается, «новым» он уже не будет.
    pub fn card_shown(&mut self, key: Option<(u8, u32, u32, u32)>) {
        self.card_key = key;
    }

    /// Объект последней карточки экрана системы забыт — тот же объект снова «новый». В ангаре клавиши
    /// этого не делают: там событие — одно на наведение.
    pub fn card_forget(&mut self) {
        if !matches!(self.screen.as_str(), "Hangar" | "EquipmentShop") {
            self.card_key = None;
        }
    }

    /// Подсказка своей цели на карте от сервера: новая — крупной подсказкой вида системы.
    pub fn custom_hint(&mut self, hint: Option<&str>) {
        if hint == self.custom_hint.as_deref() {
            return;
        }
        self.custom_hint = hint.map(str::to_string);
        if let Some(t) = hint {
            self.large = Some((t.to_string(), None));
        }
    }

    /// Режим своей цели был включён на прошлом кадре.
    pub fn custom_is_on(&self) -> bool {
        self.custom_on
    }

    /// Событие 54 проверяет текущий допуск при каждом обновлении курсора, даже над тем же объектом или пустой точкой. До
    /// ответа держим одну проверку; новый объект — сразу, прежний — раз в [`CUSTOM_AGAIN`]: каждая проверка стоит серверу
    /// копии мира.
    pub fn custom_frame(&mut self, on: bool, obj: Option<u32>, checking: bool) {
        self.custom_on = on;
        self.custom_obj = obj.filter(|_| on);
        let now = self.now;
        if !on {
            self.custom_asked = None;
        }
        if let Some(obj) = self.custom_obj
            && !checking
            && self
                .custom_asked
                .is_none_or(|(o, at)| o != obj || now.abs_diff(at) >= CUSTOM_AGAIN)
            && !self
                .script_out
                .iter()
                .any(|c| matches!(c, UiCmd::CustomTarget { click: false, .. }))
        {
            self.custom_asked = Some((obj, now));
            self.script_out
                .push(UiCmd::CustomTarget { obj, click: false });
        }
    }

    /// Объект под курсором в режиме своей цели (0 — пустое место); `None` — мышь не на карте или режима нет.
    pub fn custom_under(&self) -> Option<u32> {
        self.custom_obj.filter(|_| self.custom_on)
    }

    /// Щелчок в режиме своей цели: по объекту — событие 53, щелчок уходит режиму (`true`). Пустое место и дыра — `false`:
    /// обычный щелчок карты, режим гасит он (`Game::custom_end`).
    pub fn custom_click(&mut self, obj: u32) -> bool {
        use mv_proto::script_ref::{HOLE, MASK};
        if !self.custom_on || obj == 0 || obj & MASK == HOLE {
            return false;
        }
        self.custom_obj = None;
        self.custom_asked = None;
        self.custom_on = false;
        self.script_out
            .push(UiCmd::CustomTarget { obj, click: true });
        true
    }

    /// В момент отправки ещё известны цена и средства до расчёта.
    pub fn hull_to_storage(&self, id: u32) -> bool {
        hull_swap(&self.shop_view, id) == Some(false)
    }

    /// Только по подтверждению сервера, без зачёта своего корпуса.
    pub fn after_buy_hull(&mut self) {
        if self.form.is_some() {
            self.pending_hulls += 1;
            self.show_hull_notice();
        }
    }

    fn show_hull_notice(&mut self) {
        if self.pending_hulls == 0
            || self.msg.is_some()
            || self.count.is_some()
            || self.cham.is_some()
        {
            return;
        }
        self.pending_hulls -= 1;
        if let Some(f) = self.form.as_ref()
            && let Some(text) = self.lang("FormShop.AfterBuyHull")
            && let Some(m) = MsgBox::open(&mut self.res, f.size, &text, Icon::Info, false, true)
        {
            // Закрыто окно — серверу любая команда магазина: событие покупки корпуса ждёт её.
            self.msg = Some((m, vec![UiCmd::ShopOpen]));
            self.msg_no = vec![UiCmd::ShopOpen];
        }
    }

    pub fn move_break_help(&mut self) {
        self.large_help("Help.MoveBreak");
    }

    /// Текст крупной подсказки, если она сейчас задана.
    pub fn large_text(&self) -> Option<String> {
        self.large.as_ref().map(|(t, _)| t.clone())
    }

    /// Крупная подсказка по ключу `Help.*`: новая сразу заменяет прежнюю, 2 с с первого кадра.
    pub fn large_help(&mut self, key: &str) {
        if let Some(t) = build::lang(&self.res.cfg, key) {
            self.large = Some((t, None));
        }
    }

    /// Спрятать крупную подсказку раньше срока: нажатие на карте, уход на другой экран.
    pub fn large_hide(&mut self) {
        self.large = None;
    }

    pub fn large_message(&mut self, text: String) {
        self.large = Some((text, None));
    }

    pub fn ship_hand(&self) -> mv_core::ml::ShipHand {
        if self.screen == "Ship"
            && !self.ship.scan
            && self.station_ship.is_none()
            && !self.own_shown()
        {
            self.ship.script_hand()
        } else {
            Default::default()
        }
    }

    /// Ответ сервера на команду с предметом руки `id`: при отказе он остаётся в руке, а с
    /// закрытым экраном — возвращается на своё место.
    pub fn hand_result(&mut self, id: u32, ok: bool) {
        let open = self.screen == "Ship" && !self.ship.scan;
        let back = self.ship.hand_result(id, ok, open);
        self.script_out.extend(back.into_iter().map(ui_cmd));
        if open && !ok {
            self.refill();
        }
    }

    /// Экран корабля после кода события; рука `replace` = `before` — предмет остался в ней.
    pub fn script_ship_update(&mut self, change: Option<mv_core::ml::HandChange>) {
        let open = self.screen == "Ship" && !self.ship.scan;
        let stays = change.and_then(|c| match c.before {
            mv_core::ml::ShipHand::Item(id) if c.replace == Some(id) => Some(id),
            _ => None,
        });
        if let Some(id) = stays {
            let back = self.ship.hand_stays(id, open);
            self.script_out.extend(back.into_iter().map(ui_cmd));
        }
        if open {
            if let Some(change) = change.filter(|_| stays.is_none()) {
                self.ship.script_change(change);
            }
            self.usability_sent = None;
            self.refill();
        }
    }

    pub fn goods_action(&self) -> GoodsAction {
        GoodsAction {
            visit: self.ship_visit,
            ship: self.station_ship.unwrap_or(self.my_ship),
            serial: self.ship.goods_serial,
        }
    }

    /// За успешным CommandResult приходит GoodsUsed или, при закрытии экраном скрипта, ShipClose.
    pub fn goods_accepted(&mut self, action: GoodsAction) {
        self.goods_accepted.push_back(action);
    }

    /// Итог события 21 «товар на предмет»: остаток руки, звук обычной укладки и перестройка — её
    /// сообщил скриптам мир (`again`); у сокращения `Alt` + правая она в конце есть при любом итоге.
    pub fn goods_used(&mut self, hand: mv_core::ml::ShipHand, left: u32, laid: bool, again: bool) {
        let Some(action) = self.goods_accepted.pop_front() else {
            return;
        };
        if action != self.goods_action() || self.screen != "Ship" || self.ship.scan {
            return;
        }
        if laid && let Some(f) = self.form.as_mut() {
            f.events.push(Event::Sound("Sound.SlotPut".into()));
        }
        let short = self.ship.goods_used(hand, left, laid);
        // В гипере и перед аркадным боем вместо перестройки — перерисовка.
        if (again || short) && !self.ship.redraw_only() {
            self.ship_rebuilt();
            self.ship.card_again = true;
            self.ship.ring_again(false);
            if !again {
                self.ship_again();
            }
        }
        self.usability_sent = None;
        self.refill();
    }

    /// Разговор станции кончился переходом: `hangar` — ангар станции; `true` — экран открыт.
    /// Открыть экран `name` в размере текущего.
    pub fn open_here(&mut self, name: &str) {
        let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
        self.open(name, size);
    }

    pub fn station_exit(&mut self, exit: &str) -> bool {
        if !self.at_station {
            return false;
        }
        let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
        // Разделы станции: ангар, рынок товаров, магазин снаряжения — как кнопки `PR_*`.
        let to = match exit {
            "hangar" => "Hangar",
            "goods" => "GoodsShop",
            "shop" => "EquipmentShop",
            // Экран корабля станции: выход — снова разговор станции (главное меню). Сам корабль приходит вслед
            // за ответом — экран откроет [`Self::update`].
            "ship" if self.station_ship.is_none() => {
                self.station_ship_wait = true;
                return true;
            }
            "ship" => {
                self.ship_back = "RuinsTalk".into();
                "Ship"
            }
            _ => return false,
        };
        self.open(to, size);
        true
    }

    /// «Разговор после хода»: после конца хода с другого экрана станции открыть экран
    /// разговора — он сам просит разговор заново. `false` — экран не открыт или это уже разговор: просит игра.
    pub fn station_after_turn(&mut self) -> bool {
        if !self.at_station || !self.is_open() || self.screen == "RuinsTalk" {
            return false;
        }
        let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
        self.open("RuinsTalk", size);
        true
    }

    /// Экран выбора лица поверх разговора станции: раса,
    /// портрет и имя — пилота игрока, цены по расам — с сервера, деньги — игрока. `false` — форма не собралась.
    pub fn face_open(&mut self, prices: &[i64], money: i64) -> bool {
        let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
        let Some(mut form) = build::build(&self.res.cfg, "SelectFace") else {
            return false;
        };
        // Портрет — с первого кадра.
        self.res.anim_restart("SelectFace", "CaptainA");
        let res = &self.res;
        form.layout(size.0, size.1, &|k| res.frame(k));
        let s = super::select_face::SelectFace::open(
            &mut form,
            &self.res,
            self.pilot.race.clamp(0, 4) as usize,
            self.pilot.face.max(0) as usize,
            &self.pilot.char_name,
            prices,
            money,
        );
        self.face = Some((form, s));
        true
    }

    pub fn face_shown(&self) -> bool {
        self.face.is_some()
    }

    /// Разговор пошёл дальше (сервер принял итог экрана) — экран выбора лица закрыть.
    pub fn face_close(&mut self) {
        self.face = None;
    }

    pub fn face_key(&mut self, code: &str, text: &str, mods: bool, shift: bool) -> Vec<UiCmd> {
        if let Some((m, _)) = self.msg.as_ref() {
            return match m.key(code) {
                Some(a) => self.answer(a),
                None => vec![],
            };
        }
        let Some((f, s)) = self.face.as_mut() else {
            return vec![];
        };
        let o = s.key(f, &self.res, code, text, mods, shift);
        self.face_out(o)
    }

    fn face_press(&mut self, name: &str) -> Vec<UiCmd> {
        let Some((f, s)) = self.face.as_mut() else {
            return vec![];
        };
        let o = s.press(f, &self.res, name);
        self.face_out(o)
    }

    /// Итог экрана выбора лица: отказ — закрыть и сказать серверу; `Ok` — окно вопроса (на «ОК» — выбор серверу, экран
    /// закроет следующая реплика разговора) или предупреждение «нет денег».
    fn face_out(&mut self, o: Option<super::select_face::Out>) -> Vec<UiCmd> {
        use super::select_face::Out;
        let size = self.face.as_ref().map_or((1024, 768), |(f, _)| f.size);
        match o {
            None => vec![],
            Some(Out::Cancel) => {
                self.face = None;
                vec![UiCmd::ChangeNation(None)]
            }
            Some(Out::Ask { text, pick }) => {
                self.msg = MsgBox::open(&mut self.res, size, &text, Icon::Question, true, false)
                    .map(|m| (m, vec![UiCmd::ChangeNation(Some(pick))]));
                vec![]
            }
            Some(Out::NoMoney(text)) => {
                self.msg = MsgBox::open(&mut self.res, size, &text, Icon::Error, false, false)
                    .map(|m| (m, vec![]));
                vec![]
            }
        }
    }

    /// Имя станции, у которой игрок (от игры — из кораблей звезды).
    pub fn station_name(&mut self, name: &str) {
        self.station_name = name.to_string();
    }

    /// Реплика станции (протокол 19): экран разговора перезаполняется; открывает его игра по стыковке.
    pub fn station_talk(&mut self, v: &mv_proto::TalkView) {
        self.talk_gate.open();
        self.talk_snaps = snaps(v);
        self.station = super::station::TalkView {
            kind: v.kind.clone(),
            owner: v.owner,
            special: v.special.clone(),
            text: v.text.clone(),
            answers: v
                .answers
                .iter()
                .map(|a| (a.id, a.text.clone(), a.blocked))
                .collect(),
            background: v.background.clone(),
            table2: v.table2,
        };
        if self.screen == "RuinsTalk" {
            self.refill();
        }
        self.snap_done();
    }

    /// Пришёл ответ на выбранную строку разговора — реплика, переход или отказ: отвечать снова можно. Своё окно мода,
    /// которое ждало сервера, ему больше не нужно: разговор ушёл дальше.
    pub fn talk_came(&mut self) {
        self.talk_gate.open();
        self.own_stale();
    }

    pub fn talk_refused(&mut self) {
        self.talk_gate.open();
    }

    /// Признак ответа `snap` действует на одну реплику ([`super::station::snap_done`]).
    fn snap_done(&mut self) {
        if let Some(f) = self.form.as_mut() {
            super::station::snap_done(f);
        }
    }

    /// Разговор скрипта в правительстве: реплика встаёт поверх разговора
    /// правительства, ответы — `TalkAnswer`. Конец переходом: `exit` — снова правительство, `planet` — экран планеты,
    /// `goods` — товары, `shop` — магазин, `hangar` — ангар. `false` — переход клиенту не знаком (экран планеты).
    pub fn gov_script(&mut self, v: &mv_proto::TalkView) -> bool {
        self.talk_gate.open();
        let known = self.gov_script_show(v);
        self.snap_done();
        known
    }

    fn gov_script_show(&mut self, v: &mv_proto::TalkView) -> bool {
        let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
        let lines: Vec<(u32, String, bool)> = v
            .answers
            .iter()
            .map(|a| (a.id, a.text.clone(), a.blocked))
            .collect();
        if v.exit.is_none() || v.gov_inject.is_some() {
            self.talk_snaps = snaps(v);
        }
        if let Some(g) = &v.gov_inject {
            self.gov_rules.clone_from(&g.rules);
        }
        // Вставки третьего блока поверх правительства (протокол 57): строки — над меню, тексты — к тексту окна.
        if let (Some(g), None) = (&v.gov_inject, v.exit.as_deref()) {
            if let Some(t) = self.gov_main.take() {
                self.talk = t;
            }
            // Игрок уже открыл вопрос меню: строки придут снова с возвратом из него.
            if self.talk.asks() {
                return true;
            }
            if let Some(r) = &g.replace {
                self.talk.text = r.clone();
            }
            if !v.text.is_empty() {
                self.talk.text = format!("{}\r\n{}", self.talk.text, v.text);
            }
            self.talk.injects = lines;
            if self.screen == "Gov" {
                self.refill();
            }
            return true;
        }
        let Some(exit) = v.exit.as_deref() else {
            if self.gov_main.is_none() {
                self.gov_main = Some(self.talk.clone());
            }
            // Своего текста нет («Далее» перед репликой) — под прежним: приветствие, сдача задания.
            let text = if v.text.is_empty() {
                std::mem::take(&mut self.talk.text)
            } else {
                v.text.clone()
            };
            self.talk = gov::Talk {
                text,
                script: Some(
                    v.answers
                        .iter()
                        .map(|a| (a.id, a.text.clone(), a.blocked))
                        .collect(),
                ),
                ..gov::Talk::default()
            };
            if self.screen == "Gov" {
                self.refill();
            }
            return true;
        };
        // Разговор заново — вход в правительство с самого начала, со всеми его проверками; хранимый текст очищается, в
        // окне до нового остаётся реплика скрипта.
        if exit == "restart" {
            self.gov_main = None;
            self.talk.text.clear();
            self.gov_again = true;
            self.out.push(UiCmd::GovOpen);
            return true;
        }
        if let Some(t) = self.gov_main.take() {
            self.talk = t;
        }
        // Возврат к правительству — строки вставок заново.
        if v.gov_inject.is_some() {
            self.talk.injects = lines;
        }
        let to = match exit {
            "exit" | "fastexit" => "Gov",
            "planet" => "Planet",
            "goods" => "GoodsShop",
            "shop" => "EquipmentShop",
            "hangar" => "Hangar",
            _ => {
                self.open("Planet", size);
                return false;
            }
        };
        if to != "Gov" {
            self.open(to, size);
        } else if self.screen == "Gov" {
            self.refill();
        }
        true
    }

    /// Ответ правительства (протокол 14): разговор по ответу, имена для подстановок — игрок и звёзды.
    /// Итог планетарного боя владельцу (протокол 35): реплика правительства на экране правительства.
    pub fn gov_robot_end(&mut self, e: &mv_proto::RobotEnd, player: &str) {
        self.player = player.to_string();
        let names = &self.stars;
        let star = |id: u32| {
            names
                .iter()
                .find(|s| s.0 == id)
                .map(|s| s.1.clone())
                .unwrap_or_default()
        };
        let res = &self.res;
        let date = |d: i32| super::space_hud::date(res, d.max(0) as u32);
        let lang = |k: &str| build::lang(&res.cfg, k);
        let c = gov::Ctx {
            player: &self.player,
            rank: self.pilot.rank,
            day: self.day as i32,
            star: &star,
            date: &date,
            lang: &lang,
        };
        let star_here = star(self.cur_star);
        if let Some(t) = gov::on_robot_end(e, &c, (&self.view.planet, &star_here)) {
            self.talk = t;
            if self.screen == "Gov" {
                if self.talk.is_main() {
                    self.out.push(UiCmd::GovMenu);
                }
                self.refill();
            }
        }
    }

    /// Ресурсы форм (тексты `Lang.dat` для задания планетарного боя).
    pub fn res(&self) -> &Res {
        &self.res
    }

    pub(crate) fn transit_resources(&mut self) -> &mut Res {
        &mut self.res
    }

    /// Окно-сообщение игры на ресурсах форм — поверх всех экранов, ведёт его игра.
    pub fn msg_open(
        &mut self,
        size: (i32, i32),
        text: &str,
        icon: Icon,
        ok: bool,
    ) -> Option<MsgBox> {
        MsgBox::open(&mut self.res, size, text, icon, false, ok)
    }

    /// Кадр окна-сообщения и пути звуков его кнопок.
    pub fn msg_draw(
        &mut self,
        m: &mut MsgBox,
        gfx: &mut Gfx,
        now: u64,
    ) -> (Vec<Draw>, Vec<String>) {
        self.res.take_loaded(gfx);
        let out = m.form.draw(&mut self.res, gfx, now);
        let mut keys = Vec::new();
        m.form.events.retain(|e| match e {
            Event::Sound(k) => {
                keys.push(k.clone());
                false
            }
            Event::Click(_) => true,
        });
        let sounds = keys.iter().filter_map(|k| self.res.path(k)).collect();
        (out, sounds)
    }

    /// Шаг разговора с правительством вне щелчка: новая реплика из `turn` и ответы главного меню.
    fn gov_turn(&mut self, turn: impl FnOnce(&gov::Talk, &gov::Ctx, u64) -> gov::Talk) {
        let (names, res) = (&self.stars, &self.res);
        let star = |id: u32| {
            (names.iter().find(|s| s.0 == id))
                .map(|s| s.1.clone())
                .unwrap_or_default()
        };
        let date = |d: i32| super::space_hud::date(res, d.max(0) as u32);
        let lang = |k: &str| build::lang(&res.cfg, k);
        let c = gov::Ctx {
            player: &self.player,
            rank: self.pilot.rank,
            day: self.day as i32,
            star: &star,
            date: &date,
            lang: &lang,
        };
        let was = self.talk.asks();
        let mut talk = turn(&self.talk, &c, self.view.money);
        if was && talk.is_main() {
            self.out.push(UiCmd::GovMenu);
        }
        gov::main_extras(
            &mut talk,
            self.bribe.as_ref(),
            self.map.as_ref(),
            &self.jail,
            self.no_quest,
            &c,
        );
        self.talk = talk;
        if self.screen == "Gov" {
            self.refill();
        }
    }

    /// На экране предложение боя, а комплект MatrixNet ещё готовится.
    fn waits_module(&self) -> bool {
        self.screen == "Gov"
            && self.talk.no_module.is_some()
            && self.talk.menu.contains(&gov::Act::RobotTake)
    }

    /// Комплект приготовился (или не вышло) — предложение на экране обновляется само.
    fn gov_module(&mut self, why: Option<String>) {
        if self.waits_module() && self.talk.no_module != why {
            self.gov_turn(|t, _, _| gov::robot_module(t, why));
        }
    }

    /// Отказ в выборе либо смена мира: прежнего ответа уже не будет.
    pub fn gov_reset(&mut self) {
        self.gov_wait = None;
    }

    pub fn gov_payment_result(&mut self, ok: bool) {
        if let Some(GovWait::Payment(next)) = self.gov_wait.take()
            && ok
        {
            self.gov_turn(|_, _, _| *next);
        }
    }

    /// Предложение карты сменилось (сектор открыл напарник, отказ в покупке): вопрос о прежней — заново о новой, а нет
    /// новой — «нет» за игрока.
    pub fn gov_map(&mut self, map: Option<mv_proto::MapInfo>) {
        if self.map == map {
            return;
        }
        let old = std::mem::replace(&mut self.map, map);
        self.gov_map_turn(old.as_ref());
    }

    fn gov_map_turn(&mut self, old: Option<&mv_proto::MapInfo>) {
        let asking = self.talk.menu.contains(&gov::Act::MapNo);
        let new = self.map.clone();
        self.gov_turn(|t, c, money| match (asking, &new) {
            (true, Some(m)) => gov::map_act(t, gov::Act::Map, Some(m), c, money),
            (true, None) => gov::map_act(t, gov::Act::MapNo, old, c, money),
            _ => t.clone(),
        });
    }

    /// Пока вопрос открыт, срок мог истечь, напарник — внести залог или потратить общие деньги.
    fn gov_refresh_question(&mut self) {
        if self.talk.menu.contains(&gov::Act::MapNo) {
            self.gov_map_turn(None);
        } else if self.talk.menu.contains(&gov::Act::BailNo) {
            let jail = self.jail.clone();
            self.gov_turn(|t, c, money| {
                let a = if jail.is_empty() {
                    gov::Act::BailNo
                } else {
                    gov::Act::Bail
                };
                gov::bail_act(t, a, &jail, c, money)
            });
        } else if self.talk.menu.contains(&gov::Act::BribeNo) {
            let (offer, planet) = (self.bribe.clone(), self.view.planet.clone());
            self.gov_turn(|t, c, money| match offer {
                Some(b) => gov::bribe_act(t, gov::Act::Bribe, Some(&b), c, money, &planet),
                None => gov::Talk::main(String::new()),
            });
        }
    }

    pub fn gov_reply(&mut self, r: &mv_proto::GovView, player: &str, stars: Vec<(u32, String)>) {
        // Сообщение могло остаться под экраном тюремного квеста до внесения залога.
        if r.prison.as_ref().is_some_and(|p| p.freed)
            && self.msg.as_ref().is_some_and(|(m, _)| m.prison_refusal)
        {
            self.msg = None;
        }
        self.player = player.to_string();
        self.stars = stars;
        if r.reply.is_some() || r.handed.is_some() || r.prison.is_some() {
            self.gov_reset();
        }
        self.bribe = r.bribe.clone();
        let old_map = std::mem::replace(&mut self.map, r.map.clone());
        self.jail = r.prisoners.clone();
        self.no_quest = r.no_quest;
        let names = &self.stars;
        let star = |id: u32| {
            names
                .iter()
                .find(|s| s.0 == id)
                .map(|s| s.1.clone())
                .unwrap_or_default()
        };
        let res = &self.res;
        let date = |d: i32| super::space_hud::date(res, d.max(0) as u32);
        let lang = |k: &str| build::lang(&res.cfg, k);
        let c = gov::Ctx {
            player: &self.player,
            rank: self.pilot.rank,
            day: self.day as i32,
            star: &star,
            date: &date,
            lang: &lang,
        };
        let star_here = star(self.cur_star);
        // Разговор начат заново на открытом экране: главное меню и пустой хранимый текст; ответ без текста надпись окна не
        // меняет (`gov_shown`).
        if std::mem::take(&mut self.gov_again) {
            self.gov_main = None;
            self.gov_rules.clear();
            self.talk = gov::Talk::main(String::new());
        }
        self.talk = gov::on_reply(&self.talk, r, &c, (&self.view.planet, &star_here));
        // Задание сдано посреди разговора скрипта: дальше меню — под текстом сдачи.
        if r.handed.is_some() {
            self.gov_main = None;
        }
        gov::main_extras(
            &mut self.talk,
            self.bribe.as_ref(),
            self.map.as_ref(),
            &self.jail,
            self.no_quest,
            &c,
        );
        // При смене суток приходит весь GovView. Вопрос должен показывать ту же карту и цену, что уйдут с «да».
        if self.talk.menu.contains(&gov::Act::MapNo) {
            self.gov_map_turn(old_map.as_ref());
        } else if self.talk.menu.contains(&gov::Act::BribeNo)
            || self.talk.menu.contains(&gov::Act::BailNo)
        {
            self.gov_refresh_question();
        } else if self.screen == "Gov" {
            self.refill();
        }
    }

    fn info_key_dy(&self, key: &str) -> Option<i32> {
        let page = self
            .form
            .as_ref()
            .and_then(|f| f.find("PanelInfo").map(|p| f.nodes[p].size.1))
            .unwrap_or(416);
        super::info::key_dy(key, self.info_line, page)
    }

    /// Эти экраны не принимают команды с Ctrl, Shift или Alt. Окна поверх них имеют свои клавиши.
    pub fn plain_keys(&self) -> bool {
        !self.over_screen()
            && self.cham.is_none()
            && self.rewards_win.is_none()
            && matches!(
                self.screen.as_str(),
                "Hangar" | "Planet" | "PlanetNO" | "EquipmentShop" | "Ship"
            )
    }

    /// Клавиша экрана планеты: окно-сообщение, в ангаре — `A` починка, `B` заправка, `F` взлёт. `None` — клавиша не экрану.
    pub fn key(&mut self, k: &str) -> Option<Vec<UiCmd>> {
        if let Some((m, _)) = &self.msg {
            return match m.key(k) {
                Some(a) => Some(self.answer(a)),
                // Буквы и цифры окно дальше не пускает: `1`…`5` под ним выбирали орудия в космосе.
                None => (k.chars().count() == 1).then(Vec::new),
            };
        }
        // Окно количества: `Enter` — `Ok`, `Esc` — отказ, ←/→ — ±1, `Home`/`End` — к 0 / к
        // наибольшему; прочие клавиши окно не пускают дальше.
        if self.count.is_some() {
            let click = |n: &str| vec![Event::Click(n.to_string())];
            return Some(match k {
                "Enter" => self.count_events(click("Ok")),
                "Escape" => self.count_events(click("Close")),
                "ArrowLeft" | "ArrowRight" | "Home" | "End" => {
                    if let Some(c) = self.count.as_mut() {
                        match k {
                            "ArrowLeft" => c.c.step(-1),
                            "ArrowRight" => c.c.step(1),
                            "Home" => c.c.value = 0,
                            _ => c.c.value = c.c.max,
                        }
                        count_show(c);
                    }
                    vec![]
                }
                _ => vec![],
            });
        }
        // Окно маскировки: свои клавиши, прочие не уходят.
        if let Some(w) = self.cham.as_mut() {
            return Some(match w.key(k) {
                Some(p) => self.cham_close(p),
                None => vec![],
            });
        }
        // Цифры комплектаций уже приняты в compl_key. У корабля остаются Ctrl+I и Ctrl+O.
        let storage = self.screen == "Ship"
            && self.ctrl
            && !self.shift_alt
            && matches!(k, "i" | "ш" | "o" | "щ");
        if (self.ctrl || self.shift_alt) && self.plain_keys() && !storage {
            return Some(vec![]);
        }
        // Магазин снаряжения: `←`/`↑` — `Left`, `→`/`↓` — `Right`, если стрелка доступна.
        if self.screen == "EquipmentShop"
            && let Some(dir) = match k {
                "ArrowLeft" | "ArrowUp" => Some(-1),
                "ArrowRight" | "ArrowDown" => Some(1),
                _ => None,
            }
            && let Some(f) = self.form.as_mut()
        {
            self.shop.page_soon(f, dir);
            return Some(vec![]);
        }
        // `↑` / `↓` на экране корабля — склад на строку.
        if self.screen == "Ship"
            && self.rewards_win.is_none()
            && !self.ctrl
            && !self.shift_alt
            && matches!(k, "ArrowUp" | "ArrowDown")
            && let Some(f) = self.form.as_mut()
        {
            let res = &self.res;
            self.ship
                .store_scroll(f, k == "ArrowDown", &|k| build::lang(&res.cfg, k));
            return Some(vec![]);
        }
        // `←` / `→` — полоса трюма на ячейку, и в космосе.
        if self.screen == "Ship"
            && self.rewards_win.is_none()
            && !self.ctrl
            && !self.shift_alt
            && let Some(b) = match k {
                "ArrowLeft" => Some("S_Left"),
                "ArrowRight" => Some("S_Right"),
                _ => None,
            }
            && let Some(f) = self.form.as_mut()
        {
            let res = &self.res;
            self.ship.click(f, Some(b), &|k| build::lang(&res.cfg, k));
            return Some(vec![]);
        }
        // `Ctrl+I` / `Ctrl+O` — всё не надетое из трюма на склад и обратно, если склад на экране есть.
        if self.screen == "Ship"
            && self.rewards_win.is_none()
            && self.ctrl
            && !self.shift_alt
            && let Some(b) = match k {
                "i" | "ш" => Some("ShipToStorage"),
                "o" | "щ" => Some("StorageToShip"),
                _ => None,
            }
        {
            let on = (self.form.as_ref())
                .is_some_and(|f| f.find("SC_Panel").is_some_and(|id| f.shown(id)));
            return Some(if on {
                self.ship_act(Some(b.into()))
            } else {
                vec![]
            });
        }
        // `K` на экране корабля — окно маскировки, и в космосе тоже.
        if matches!(k, "k" | "л") && self.screen == "Ship" && self.rewards_win.is_none() {
            return Some(self.cham_open());
        }
        // Режим новостей инфоцентра: `Ctrl+C`, `Ctrl+V`, `Ctrl+Backspace` — у поля поиска `TextSearch`.
        if self.screen == "Info"
            && !self.info_find
            && self.ctrl
            && let Some(f) = self.form.as_mut()
            && self.search.ctrl_key_on(f, k, "TextSearch")
        {
            return Some(vec![]);
        }
        let field_key = self.typed.is_some()
            || matches!(
                k,
                " " | "Backspace" | "Delete" | "Home" | "End" | "ArrowLeft" | "ArrowRight"
            );
        if self.screen == "Info"
            && self.info_find
            && k != "Escape"
            && (!self.shift_alt || (field_key && !self.alt))
        {
            let shift = self.shift_alt;
            if self.search.ribbon
                && !shift
                && let Some(dy) = self.info_key_dy(k)
            {
                self.search.top = if dy == i32::MIN {
                    0
                } else {
                    self.search.top + dy
                };
                self.refill();
                return Some(vec![]);
            }
            if k == "Insert" {
                return Some(self.search_insert());
            }
            if self.ctrl
                && let Some(f) = self.form.as_mut()
                && self.search.ctrl_key(f, k)
            {
                return Some(vec![]);
            }
            if let Some(f) = self.form.as_mut() {
                let k = self.typed.as_deref().unwrap_or(k);
                match self.search.key(f, k, shift, search_limit_rc()) {
                    Some(Some(q)) => {
                        self.refill();
                        return Some(vec![UiCmd::Search(q)]);
                    }
                    Some(None) => {
                        self.refill();
                        return Some(vec![]);
                    }
                    None => {}
                }
            }
        }
        if self.info_news() && !self.shift_alt {
            if !self.ctrl && !self.info_find && matches!(k, "f" | "а" | "i" | "ш") {
                self.info_page(true);
                return Some(vec![]);
            }
            if let Some(dy) = self.info_key_dy(k) {
                self.info_scroll(dy);
                return Some(vec![]);
            }
        }
        // Разговор: `Insert` — «в журнал», если кнопка доступна.
        if k == "Insert" && matches!(self.screen.as_str(), "Gov" | "RuinsTalk") {
            let on = self.form.as_ref().is_some_and(|f| {
                f.find("UserMsgAdd")
                    .is_some_and(|id| f.nodes[id].active && !f.nodes[id].btn.disable)
            });
            return Some(match self.talk_note() {
                Some(t) if on => self.add_note(t),
                _ => vec![],
            });
        }
        // Разговор: ↑ / ↓ — текст на строку, PgUp / PgDn — на страницу.
        if matches!(self.screen.as_str(), "Gov" | "RuinsTalk")
            && let Some(f) = self.form.as_mut()
        {
            let (line, page) = super::textscroll::steps(f);
            let dy = match k {
                "ArrowUp" => Some(-line),
                "ArrowDown" => Some(line),
                "PageUp" => Some(-page),
                "PageDown" => Some(page),
                _ => None,
            };
            if let Some(dy) = dy {
                let res = &self.res;
                super::textscroll::by(f, dy, &|k| res.frame(k));
                return Some(vec![]);
            }
        }
        // Экран наград: свои клавиши; `R` на экране корабля — открыть.
        if let Some(w) = self.rewards_win.as_mut() {
            let o = w.key(&mut self.res, k);
            return Some(self.rewards_out(o));
        }
        if k == "F11" && self.screen == "Ship" {
            return Some(vec![UiCmd::ClearGoodsMessages]);
        }
        if matches!(k, "r" | "к") && self.screen == "Ship" {
            self.open_rewards();
            return Some(self.take_out());
        }
        // Экран сканера: `I` — выход, как крестик.
        if matches!(k, "i" | "ш") && self.screen == "Scaner" {
            return Some(if self.close_scan() {
                vec![UiCmd::CloseScan]
            } else {
                vec![]
            });
        }
        // `U` / `Y` — «зарядить все» в слотах / в трюме, если кнопка видна.
        if self.screen == "Ship" && !self.space && matches!(k, "u" | "г" | "y" | "н") {
            let hold = matches!(k, "y" | "н");
            let name = if hold {
                "LoadRocketsInHold"
            } else {
                "LoadRocketsInSlots"
            };
            // Кнопка видна: она и все её родители включены.
            let shown = self.form.as_ref().is_some_and(|f| {
                let mut cur = f.find(name);
                let found = cur.is_some();
                while let Some(id) = cur {
                    if !f.nodes[id].active {
                        return false;
                    }
                    cur = f.nodes[id].parent;
                }
                found
            });
            if shown {
                let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
                self.msg =
                    load_all_msg(&self.ship, &mut self.res, self.ship_view.money, hold, size);
            }
            return Some(vec![]);
        }
        // Enter на экране корабля — как Esc.
        if k == "Enter" && self.screen == "Ship" {
            self.escape();
            return Some(self.take_esc_out());
        }
        if matches!(k, "b" | "и") && self.screen == "Ship" {
            return Some(self.ship_bridge());
        }
        // `F` на экране корабля — форсаж: выключить — всегда, включить — как кнопкой `ForsageBut`.
        if matches!(k, "f" | "а") && self.screen == "Ship" {
            let on = self.station_ship.is_none() && self.ship_view.burn_key();
            return Some(if on { vec![UiCmd::Afterburner] } else { vec![] });
        }
        // `S` на экране корабля закрывает его, как крестик: предмет из руки — на место, нажатие одно. С `Ctrl`, `Shift` и `Alt` клавиша не действует.
        if matches!(k, "s" | "ы") && self.screen == "Ship" {
            if self.ctrl || self.shift_alt {
                return Some(vec![]);
            }
            // S оборвала раздачу на верхней панели. Её OnKey уже прошёл,
            // дочерние обработчики клавиш не вызываются.
            if let Some(e) = self.ui_keys.last_mut()
                && e.form == "Ship"
                && e.kind == mv_core::ml::KEY
            {
                e.node = 1;
            }
            if self.ship.hand().is_some() {
                self.escape();
            }
            self.escape();
            return Some(self.take_esc_out());
        }
        // Экран корабля в космосе: клавиши планеты не действуют, буквы не уходят и приказам космоса.
        if self.space {
            return Some(vec![]);
        }
        if matches!(self.screen.as_str(), "Ship" | "Scaner")
            && matches!(
                k,
                "g" | "п" | "t" | "е" | "e" | "у" | "i" | "ш" | "h" | "р" | "p" | "з"
            )
        {
            return Some(vec![]);
        }
        // Под сканером ангара и клавиша корабля молчит.
        if self.screen == "Scaner" && matches!(k, "s" | "ы") {
            return Some(vec![]);
        }
        if matches!(k, "q" | "й")
            && matches!(self.screen.as_str(), "Planet" | "PlanetNO")
            && self
                .form
                .as_ref()
                .is_some_and(|f| f.find("QuestInfo").is_some_and(|i| f.nodes[i].active))
        {
            return Some(self.screen_events(vec![Event::Click("QuestInfo_Run".into())]));
        }
        if self.takeoff_held
            && matches!(self.screen.as_str(), "PlanetNO" | "Hangar")
            && matches!(k, "f" | "а")
        {
            return Some(vec![]);
        }
        // Необитаемая планета: E — панель исследования, F — взлёт, ← / → — полоса зондов, Esc —
        // зонд из руки на место, затем закрыть панель; клавиши разделов планеты не действуют.
        if self.screen == "PlanetNO" {
            let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
            match k {
                "e" | "у" => {
                    let on = !self.wild.open;
                    let back = self.wild.toggle(on);
                    self.refill();
                    return Some(back.into_iter().map(UiCmd::Wild).collect());
                }
                "f" | "а" => return Some(self.wild_takeoff(size)),
                "ArrowLeft" | "ArrowRight" if self.wild.open => {
                    self.wild.scroll(if k == "ArrowLeft" { -1 } else { 1 });
                    self.refill();
                    return Some(vec![]);
                }
                "Escape" if self.wild.hand.is_some() => {
                    return Some(self.probe_home().into_iter().collect());
                }
                "Escape" if self.wild.open => {
                    self.wild.toggle(false);
                    self.refill();
                    return Some(vec![]);
                }
                "g" | "п" | "t" | "е" | "i" | "ш" | "h" | "р" | "p" | "з" => {
                    return Some(vec![]);
                }
                _ => {}
            }
        }
        // Кнопки планеты клавишами: G — правительство, T — торговля, E — магазин, I — инфо,
        // H — ангар (и русские П, Е, У, Ш, Р); P (З) — экран планеты.
        let button = match k {
            "g" | "п" => Some("PP_Gov"),
            "t" | "е" => Some("PP_Goods"),
            "e" | "у" => Some("PP_Shop"),
            "i" | "ш" => Some("PP_Info"),
            "h" | "р" => Some("PP_Hangar"),
            _ => None,
        };
        if let Some(b) = button {
            // У станции — её разделы `PR_*`.
            let b = if self.at_station {
                b.replacen("PP_", "PR_", 1)
            } else {
                b.to_string()
            };
            return Some(self.screen_events(vec![Event::Click(b)]));
        }
        if matches!(k, "p" | "з") && (self.at_station || self.gov_locked()) {
            return Some(vec![]);
        }
        if matches!(k, "p" | "з") && self.screen != "Planet" {
            let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
            self.open("Planet", size);
            return Some(vec![]);
        }
        if matches!(k, "s" | "ы") && self.screen != "Ship" {
            let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
            self.open_ship(size);
            return Some(vec![]);
        }
        if self.screen != "Hangar" {
            return None;
        }
        let v = &self.hangar_view;
        let (name, on) = match k {
            "a" | "ф" => ("ButRepair", v.hull < v.hull_max),
            "b" | "и" => ("ButRefuel", v.refuel.unwrap_or(0) > 0),
            "f" | "а" => ("ButTakeOff", hangar::total(v).1),
            _ => return None,
        };
        Some(if on && !self.hangar_locked {
            self.hangar_action(name)
        } else {
            vec![]
        })
    }

    /// Торговля, магазин и инфо при отношении «плохо» и хуже (`RuleLimits::trade`) не открываются — окно-отказ
    /// `FormShip.SellOrBuyIn[Pirate]PlanetAndBadRelations` с `<Planet>`; ангар и правительство
    /// открыты всегда; у главной пиратской планеты отказа нет. `true` — отказ.
    fn bad_relation(&mut self, size: (i32, i32)) -> bool {
        if !self.relation_bad() {
            return false;
        }
        self.msg = bad_relation_msg(&self.view, &self.pilot.char_name, &mut self.res, size);
        true
    }

    /// Отношение планеты (не главной пиратской) к игроку «плохо» и хуже.
    fn relation_bad(&self) -> bool {
        !self.view.main_pirate && self.view.relation.is_some_and(|r| r < self.limits.trade)
    }

    /// Команды, рождённые последним Esc (продолжение «продать всё» после «Отмены» вопроса).
    pub fn take_esc_out(&mut self) -> Vec<UiCmd> {
        std::mem::take(&mut self.esc_out)
    }

    /// Следующие шаги «продать всё» после ответа `yes` на открытый вопрос: продажи по порядку до вопроса о
    /// транклюкаторе (`FormShip.SellItemQuestion`, «Отмена» — пропуск) или о первом незаконном товаре
    /// (`FormGS.NotPermitGoods`: «Ok» — все незаконные, «Отмена» — ни одного); в конце — `Sound.Sell`, если продано.
    fn sell_next(&mut self, mut run: SellRun, yes: bool) -> Vec<UiCmd> {
        let mut out = Vec::new();
        let sale = |cmd| match (run.hold_ship, cmd) {
            (Some(ship), ShipCmd::SellItem { id }) => UiCmd::SellHoldItem { ship, id },
            (None, ShipCmd::SellItem { id }) => UiCmd::SellAllItem { id },
            (_, cmd) => ui_cmd(cmd),
        };
        match std::mem::replace(&mut run.wait, SellWait::Total) {
            SellWait::Total if !yes => return out,
            SellWait::Item(c) if yes => out.push(sale(c)),
            SellWait::Illegal(c) => {
                run.illegal = Some(yes);
                if yes {
                    out.push(ui_cmd(c));
                }
            }
            _ => {}
        }
        let size = self.form.as_ref().map_or((1280, 720), |f| f.size);
        while let Some(step) = run.steps.pop_front() {
            let lang = |k: &str| build::lang(&self.res.cfg, k);
            let (text, wait) = match step {
                ship::SellStep::Sell(c) => {
                    out.push(sale(c));
                    continue;
                }
                ship::SellStep::Illegal(c) => match run.illegal {
                    Some(true) => {
                        out.push(ui_cmd(c));
                        continue;
                    }
                    Some(false) => continue,
                    None => (lang("FormGS.NotPermitGoods"), SellWait::Illegal(c)),
                },
                ship::SellStep::Ask(c, it) => {
                    let name = shop::name(&it, &lang);
                    let t = lang("FormShip.SellItemQuestion").map(|t| t.replace("<Item>", &name));
                    (t, SellWait::Item(c))
                }
            };
            // Нет текста или окна — как «Отмена» этого вопроса.
            let Some(mut m) = text
                .and_then(|t| MsgBox::open(&mut self.res, size, &t, Icon::Question, true, false))
            else {
                continue;
            };
            run.sold |= !out.is_empty();
            run.wait = wait;
            m.sell = Some(Box::new(run));
            self.msg = Some((m, vec![]));
            return out;
        }
        if run.sold || !out.is_empty() {
            self.ship.ring_again(true);
            if let Some(f) = self.form.as_mut() {
                f.events.push(Event::Sound("Sound.Sell".into()));
            }
            self.ship_again();
        }
        out
    }

    /// Зонд из руки панели исследования — на место: правая кнопка, `Esc`, конец хода, взлёт, другой экран.
    pub fn probe_home(&mut self) -> Option<UiCmd> {
        let back = self.wild.give_back()?;
        self.refill();
        Some(UiCmd::Wild(back))
    }

    /// Почему корабль не взлетит с необитаемой планеты: `None` — взлетит, иначе ключ окна (пусто — причина без
    /// окна). Зонд, взятый из трюма в руку, у мира ещё в трюме, поэтому «для него нет места» — то же «свободно < 0».
    fn wild_grounded(&self) -> Option<&'static str> {
        let v = &self.ship_view;
        let worn = |kind: u8| v.gear.iter().any(|i| i.installed && i.kind == kind);
        if v.free < 0 {
            Some("FormRuins.ShipOvercharging")
        } else if v.speed > 0.0 {
            None
        } else if !worn(shop::ENGINE) {
            Some("FormRuins.NotEngine")
        } else if !worn(shop::TANK) {
            Some("FormRuins.NotFuelTank")
        } else {
            Some("")
        }
    }

    /// Взлёт с необитаемой планеты: корабль не полетит — окно по причине или ничего; на орбитах остались свои
    /// зонды (снятый в руку не в счёт) — вопрос `FormPlanetNO.SatelliteInPlanet` («да» — взлёт). Перед взлётом зонд из
    /// руки — на место.
    fn wild_takeoff(&mut self, size: (i32, i32)) -> Vec<UiCmd> {
        if let Some(key) = self.wild_grounded() {
            if !key.is_empty() {
                let t = build::lang(&self.res.cfg, key).unwrap_or_default();
                self.msg = MsgBox::open(&mut self.res, size, &t, Icon::Error, false, false)
                    .map(|m| (m, vec![]));
            }
            return vec![];
        }
        let hand = self.wild.hand;
        if !self.wild.view.as_ref().is_some_and(|v| {
            use super::planet_no::Hand;
            v.probes.iter().any(|p| {
                p.owner.is_empty()
                    && hand != Some(Hand::Orbit(p.orbit, p.item.id))
                    && hand != Some(Hand::Hold(p.item.id))
            })
        }) {
            return self
                .probe_home()
                .into_iter()
                .chain([UiCmd::TakeOff])
                .collect();
        }
        let name = self
            .wild
            .planet
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let t = build::lang(&self.res.cfg, "FormPlanetNO.SatelliteInPlanet")
            .unwrap_or_default()
            .replace("<Name>", &name);
        self.msg = MsgBox::open(&mut self.res, size, &t, Icon::Question, true, false)
            .map(|m| (m, vec![UiCmd::TakeOff]));
        vec![]
    }

    /// Открыть экран корабля (`PM_Ship`, клавиша `S`), запомнив, куда вернуться.
    fn open_ship(&mut self, size: (i32, i32)) {
        self.ship_back = self.screen.clone();
        self.open("Ship", size);
    }

    /// Приказ «взлёт» не принят: без сообщения, кнопки ангара остаются недоступными.
    pub fn takeoff_refused(&mut self) {
        if self.screen == "Hangar" {
            self.hangar_locked = true;
            self.refill();
        }
    }

    /// Действие ангара: починка — без вопроса, при нуле денег — окно-отказ (частичную починку на
    /// все деньги делает сервер); заправка — только полная, денег меньше цены — окно-отказ; оба отказа мигают
    /// предупреждением денег. Взлёт — команда.
    fn hangar_action(&mut self, name: &str) -> Vec<UiCmd> {
        let v = self.hangar_view.clone();
        let (cmd, sound, refuse) = match name {
            "ButRepair" if v.money == 0 => (
                None,
                None,
                Some(("FormHangar.HullStatus.NotMoney", v.repair)),
            ),
            "ButRepair" => (Some(UiCmd::RepairHull), Some("Sound.Repair"), None),
            "ButRefuel" if u64::from(v.refuel.unwrap_or(0)) > v.money => (
                None,
                None,
                Some(("FormHangar.FuelTankStatus.NotMoney", v.refuel)),
            ),
            "ButRefuel" => (Some(UiCmd::Refuel), Some("Sound.Sell"), None),
            "ButTakeOff" => (Some(UiCmd::TakeOff), None, None),
            _ => return vec![],
        };
        if let (Some(s), Some(f)) = (sound, self.form.as_mut()) {
            f.events.push(Event::Sound(s.into()));
        }
        if let Some(a) = self.hangar_anim.as_mut() {
            match cmd {
                Some(UiCmd::Refuel) => a.service("AnimFuel", self.now),
                Some(UiCmd::RepairHull) => a.service("AnimRepair", self.now),
                _ => {}
            }
        }
        if let Some((key, price)) = refuse {
            let t = build::lang(&self.res.cfg, key)
                .unwrap_or_default()
                .replace("<Money>", &price.unwrap_or(0).to_string());
            let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
            self.msg = MsgBox::open(&mut self.res, size, &t, Icon::Error, false, false)
                .map(|m| (m, vec![]));
            self.flash = Some(Flash {
                start: None,
                money: true,
                space: false,
                shown: None,
            });
        }
        cmd.into_iter().collect()
    }

    /// Корабль ангара под мышью: непрозрачная точка картинки места `MvShip1…8` (маска —
    /// с последнего кадра рисования); пока маски нет — квадрат наибольшего размера места с центром в точке места.
    /// Итог — номер в списке, центр и размер картинки.
    /// В ангаре событие 50 и карточка относятся к одному кораблю, включая место 0.
    fn hangar_card(&mut self) {
        let hovered = self
            .hangar_hover_me()
            .map(|(at, obj)| (None, at, obj))
            .or_else(|| self.hangar_hover().map(|(i, at, obj)| (Some(i), at, obj)));
        self.card_seen(hovered.map(|(slot, _, _)| {
            let id = slot.map_or(self.my_ship, |i| self.hangar_ships[i].id);
            (mv_proto::form::CARD_SHIP, id, id, 0)
        }));
        self.card = hovered.and_then(|(slot, at, obj)| {
            let c = if let Some(i) = slot {
                let s = &self.hangar_ships[i];
                let mut c = super::infoship::from_proto(s.card.as_ref()?);
                c.portrait = self.portrait_key(&s.graph);
                c.prison = s.prison;
                c
            } else {
                let mut c = super::infoship::from_proto(self.hangar_me.as_ref()?);
                c.portrait = self.portrait_key(&self.pilot.graph);
                c
            };
            Some((c, at, obj))
        });
    }

    /// Мышь над непрозрачной точкой своего корабля на месте 0 ангара: центр и размер картинки.
    fn hangar_hover_me(&self) -> Option<((i32, i32), (i32, i32))> {
        if self.screen != "Hangar" {
            return None;
        }
        let f = self.form.as_ref()?;
        let (x, y) = f.mouse;
        let id = f
            .nodes
            .iter()
            .rposition(|n| n.name == "MvShip0" && n.active)?;
        let hits = f.hits.borrow();
        let (r, m) = hits.get(&id).and_then(|v| v.first())?;
        m.hit_in(*r, x, y)
            .then_some(((r.x + r.w / 2, r.y + r.h / 2), (r.w, r.h)))
    }

    fn hangar_hover(&self) -> Option<HangarHover> {
        if self.screen != "Hangar" {
            return None;
        }
        let f = self.form.as_ref()?;
        let (x, y) = f.mouse;
        (0..self.hangar_ships.len().min(8)).find_map(|i| {
            let k = self.hangar_order[i];
            if k == 0 {
                return None;
            }
            let name = format!("MvShip{k}");
            let id = f.nodes.iter().rposition(|n| n.name == name && n.active)?;
            let n = &f.nodes[id];
            if let Some((r, m)) = f.hits.borrow().get(&id).and_then(|v| v.first()) {
                return m.hit_in(*r, x, y).then_some((
                    i,
                    (r.x + r.w / 2, r.y + r.h / 2),
                    (r.w, r.h),
                ));
            }
            let side = super::pilot::hangar_side(k);
            let (cx, cy) = (n.clip.x + n.clip.w / 2, n.clip.y + n.clip.h / 2);
            let inside = (x - cx).abs() <= side / 2 && (y - cy).abs() <= side / 2;
            inside.then_some((i, (cx, cy), (side, side)))
        })
    }

    pub fn right_click(&mut self, m: ship::Mods) -> Vec<UiCmd> {
        // Окно наград модальное: под ним ничего не нажимается.
        if self.rewards_win.is_some() || self.over_screen() || self.cham.is_some() {
            return vec![];
        }
        // Кого раздача правой кнопки прошла до места экрана корабля: действие обрывает её на нём.
        let coded = self.form.as_ref().map_or((0, 0), |f| {
            let place = self.ship.place_node(f).filter(|_| self.screen == "Ship");
            (f.code_ev.len(), f.right_hits(place).len())
        });
        self.ui_code_right(false);
        if let Some(cmds) = self.message_right(false) {
            return cmds;
        }
        // Ангар: свой корабль на месте 0 открывается, как с нижней панели.
        if self.hangar_hover_me().is_some()
            && let Some(f) = &self.form
        {
            if !self.hangar_me_no_scan {
                self.open_ship(f.size);
            }
            return vec![];
        }
        // Ангар: запрет скана относится и к своему транклюкатору.
        if let Some((i, _, _)) = self.hangar_hover() {
            let s = &self.hangar_ships[i];
            return if !s.scan || s.dominator.is_some() {
                vec![]
            } else if s.drone {
                self.hangar_request = (!m.ctrl).then_some(s.id);
                vec![UiCmd::HangarDrone {
                    ship: s.id,
                    pack: m.ctrl,
                }]
            } else {
                vec![UiCmd::ScanShip { id: s.id }]
            };
        }
        // Необитаемая планета: зонд из руки — на место.
        if self.screen == "PlanetNO" {
            return self.probe_home().into_iter().collect();
        }
        if self.screen != "Ship" {
            return vec![];
        }
        let on_hull = self.form.as_ref().is_some_and(|f| {
            let (x, y) = f.mouse;
            f.find("S_Hull_0z")
                .is_some_and(|id| f.nodes[id].clip.has(x, y))
        });
        if on_hull && !m.shift && self.ship.hand().is_none() && !self.ship.scan {
            self.cham_open();
            self.hold_code(coded.0, coded.1);
            return vec![];
        }
        self.ship.no_sale = !self.at_station && self.relation_bad();
        let Some(f) = self.form.as_mut() else {
            return vec![];
        };
        let res = &self.res;
        let returning = self.ship.hand().is_some().then_some(f.mouse);
        let cmds = self.ship.right(f, m, &|k| build::lang(&res.cfg, k));
        // `Shift` + правая — в шлюз вся стопка без окна количества, и только в космосе, на необитаемой планете и на
        // мостике флагмана; на обитаемой планете и у станции — ничего.
        let bridge = self.at_station && self.station.kind == "Bridge";
        let gate_ok = self.space || self.ship_back == "PlanetNO" || bridge;
        let cmds: Vec<ShipCmd> = cmds
            .into_iter()
            .filter(|c| {
                gate_ok
                    || !m.shift
                    || !matches!(c, ShipCmd::Drop { .. } | ShipCmd::DropGoods { .. })
            })
            .collect();
        let mut cmds = cmds;
        let ask = illegal_sale(&mut cmds, &self.ship, &mut self.res, f.size)
            .or_else(|| drone_sale(&mut cmds, &self.ship, &mut self.res, f.size));
        if ask.is_some() {
            self.msg = ask;
        }
        let cmds = split_stack(cmds, &self.ship, false, &mut self.count_stack);
        let cmds = split_store(cmds, &mut self.count_store);
        let cmds = split_sell(cmds, &mut self.count_goods);
        self.help = None;
        // Надетый с запретом выброса ушёл в руку, а предмет склада — на его место: команда уже идёт, перестройка — после
        // окна.
        let kept = self.ship.refusal_ban.is_some() && !cmds.is_empty();
        let refused = ship_refusal(&mut self.ship, &mut self.res, f, &self.pilot.char_name);
        // Отказ, после которого экран не строится заново.
        let refusal = refused.is_some() && !kept;
        if let Some(m) = refused {
            self.msg = Some((m, vec![]));
            self.ship.short |= kept;
        }
        if std::mem::take(&mut self.ship.refusal_sale) {
            self.msg = bad_relation_msg(&self.view, &self.pilot.char_name, &mut self.res, f.size);
        }
        self.ship_count();
        // Окна в данных нет: отказ — перестройка сразу; продажа ушла без вопроса, и рука пуста.
        if self.msg.is_none() && self.count.is_none() {
            self.ship.shelf_out();
        }
        if self.msg.is_none() && self.count.is_none() && self.ship.short {
            if cmds.is_empty() {
                self.short_kept();
            } else if let Some(f) = self.form.as_mut() {
                self.ship.short = false;
                self.ship.hand_gone();
                self.ship.commit(f, &|k| build::lang(&self.res.cfg, k));
            }
        }
        let moved = std::mem::take(&mut self.ship.moved);
        let asks = self.count.is_some() || self.msg.is_some();
        // Сокращение что-то взяло — в конце экран строится заново или закрывается, и после окна тоже: это
        // обрывает раздачу. Возврат из руки — простая перерисовка, раздача идёт дальше; так же отказ взять неснимаемое: окно есть, а рука пуста.
        if returning.is_none()
            && (asks && !refusal
                || self.ship.hand().is_some()
                || moved
                || ship_acted(&cmds, &self.ship)
                || cmds.iter().any(|c| matches!(c, UiCmd::GoodsOnItem { .. })))
            && let Some(f) = self.form.as_mut()
        {
            f.cut_right(coded.0, coded.1);
        }
        self.hold_code(coded.0, coded.1);
        if !asks {
            // Возврат из руки — без перестройки; взятое и возвращённое сокращением — одна в конце, и она же
            // вместо «взял со склада».
            // Товар на предмет (событие 21): перестройка — по итогу ([`Self::goods_used`]).
            let used = cmds.iter().any(|c| matches!(c, UiCmd::GoodsOnItem { .. }));
            let acted = returning.is_none() && !used && (moved || ship_acted(&cmds, &self.ship));
            // Взятое и возвращённое обходится без команды с ответом: звуки перехода выключаются здесь, а не ответом мира.
            if returning.is_none()
                && moved
                && !self.over_arcade
                && !cmds.iter().any(|c| ship_rebuilds(c, &self.ship_view))
            {
                (self.ship_trans, self.ship_trans_was) = (false, false);
            }
            self.ship.storage_take &= !acted;
            self.script_out
                .extend(ship_rebuilt(&mut self.ship, self.station_ship, acted));
            // Взято сокращением и возвращено — тоже перестройка; возврат из руки — нет.
            let redraw = self.ship.redraw_only();
            if ring_acts(&cmds, redraw)
                || returning.is_none() && !redraw && !used && (moved || !cmds.is_empty())
            {
                self.ship.ring_again(true);
            }
            // После возврата предмета под неподвижной мышью снова есть ячейка
            // и её карточка.
            if let Some((x, y)) = returning {
                crate::forms::input::quiet(|| self.mouse_move(x, y));
            }
        }
        cmds
    }

    /// Предмет применён: экран корабля остаётся, поверх — окно-ответ
    /// `note`, если оно есть.
    pub fn item_used(&mut self, note: Option<&str>, star: &str) {
        if self.screen != "Ship" {
            return;
        }
        let Some(size) = self.form.as_ref().map(|f| f.size) else {
            return;
        };
        // Перестройка — и без окна (карта сокровищ, код мода); закроет ли код экран по-настоящему, скажет `ShipClose`.
        let was = self.ship_trans || self.ship_trans_was;
        self.ship_rebuilt();
        self.ship_trans_use = was;
        if let Some(k) = note {
            let text = build::lang(&self.res.cfg, k)
                .unwrap_or_default()
                .replace("<Star>", &format!("<color=255,240,100>{star}</color>"));
            if self.msg.is_none() && !text.is_empty() {
                self.msg = MsgBox::open(&mut self.res, size, &text, Icon::Info, false, false)
                    .map(|m| (m, vec![]));
            }
        }
    }

    /// Код применения закрыл экран корабля по-настоящему: в космосе — совсем
    /// (`true`), на планете — на прежний экран.
    pub fn ship_closed(&mut self) -> bool {
        if let Some(action) = self.goods_accepted.pop_front()
            && (action.visit != self.ship_visit || action.ship != self.goods_action().ship)
        {
            return false;
        }
        if self.screen != "Ship" {
            return false;
        }
        let Some(size) = self.form.as_ref().map(|f| f.size) else {
            return false;
        };
        // Закрытие вместо перестройки: звук — если до применения перестроек не было.
        self.ship_trans |= std::mem::take(&mut self.ship_trans_use);
        if self.space {
            self.close();
            return true;
        }
        self.open_ship_back(size);
        false
    }

    /// Игрок мог вернуть предмет или взять другой, пока мир считал узлы.
    /// Тогда новое нажатие нужно уже после показа пересчитанной цены.
    fn repair_changed(&mut self, hand: Option<u32>) -> bool {
        if self.screen != "Ship" {
            return true;
        }
        if hand == self.ship.held_item() {
            return false;
        }
        if let Some(f) = self.form.as_mut() {
            self.ship.full_repair(f, &|k| build::lang(&self.res.cfg, k));
        }
        true
    }

    pub fn repair_reply(&mut self, reason: &str, code: Option<RejectCode>, hand: Option<u32>) {
        if matches!(
            code,
            Some(RejectCode::AskAllNodes | RejectCode::AllNeedNodes)
        ) && self.repair_changed(hand)
        {
            return;
        }
        self.refused(reason, code);
    }

    /// Отказ сервера на команду с экрана планеты (протокол 12): по коду — строка игры; нет денег — звук `Sound.NoMoney` и мигание денег
    /// без окна; прочее — окно с текстом причины сервера. Открытое окно не заменяется.
    pub fn refused(&mut self, reason: &str, code: Option<RejectCode>) {
        if self.nodes_question(reason, code) {
            return;
        }
        self.ship.refused();
        if code == Some(RejectCode::NoMoney) {
            if let Some(f) = self.form.as_mut() {
                f.events.push(Event::Sound("Sound.NoMoney".into()));
            }
            self.flash = Some(Flash {
                start: None,
                money: true,
                space: false,
                shown: None,
            });
            return;
        }
        if code == Some(RejectCode::NoDrop) && self.msg.is_none() {
            if let Some(size) = self.form.as_ref().map(|f| f.size) {
                self.msg = no_drop_box(&mut self.res, size, 1).map(|m| (m, vec![]));
            }
            return;
        }
        let key = code.and_then(|c| match c {
            RejectCode::LastEngine => Some("FormShip.ThrowEngineError"),
            RejectCode::Speed0 => Some("Help.Speed0"),
            RejectCode::RuinInHyperSpace => Some("FormHangar.TotalStatus.RuinInHyperSpace"),
            RejectCode::LastTank => Some("FormShip.ThrowFuelTanksError"),
            RejectCode::BadRelation if self.view.pirate => {
                Some("FormShip.SellOrBuyInPiratePlanetAndBadRelations")
            }
            RejectCode::BadRelation => Some("FormShip.SellOrBuyInPlanetAndBadRelations"),
            RejectCode::TooAdvanced => Some("FormShip.TooAdvancedForRepair"),
            RejectCode::NoNodes => Some("FormShip.RepairMsgNeedNode"),
            RejectCode::InHyper => Some("FormShip.NoEquipChangeInHyper"),
            RejectCode::OnlyInSpace => Some("FormShip.UseOnlyInSpace"),
            // Транклюкатор в ангар — мест нет.
            RejectCode::NoHangarPlace => Some("FormShip.NotUseTranclucator"),
            // Запрет экрана корабля станции или своего транклюкатора:
            // `<Item>` — имя предмета из причины сервера, звук `Sound.NoMoney`.
            RejectCode::RuinItem if self.ship.drone => Some("FormShip.TrancMoveItemInvalid"),
            RejectCode::RuinItem => Some("FormShip.RuinMoveItemInvalid"),
            // Маяк разряжен: `<Count>` — суток до заряда, из причины сервера.
            RejectCode::TransmitterLow => Some("FormShip.NotUseTransmitter"),
            // Скан из ангара: те же слова, что крупной подсказкой в космосе.
            RejectCode::ScanImpossible => Some("Help.ScanImpossible"),
            RejectCode::ScanOutRange => Some("Help.ScanOutRange"),
            RejectCode::ScanPowerLow => Some("Help.ScanPowerLow"),
            _ => None,
        });
        if matches!(
            code,
            Some(
                RejectCode::RuinItem
                    // Смена снаряжения в гипере и перед боем аркады — звук и окно.
                    | RejectCode::InHyper
                    | RejectCode::TransmitterLow
                    // Недостача узлов у слота 1 — звук «нет денег» и окно.
                    | RejectCode::NoNodes
                    | RejectCode::OnlyInSpace
                    | RejectCode::NoHangarPlace
            )
        ) && let Some(f) = self.form.as_mut()
        {
            f.events.push(Event::Sound("Sound.NoMoney".into()));
        }
        // Нет лицензии на починку: ключ с внутренним именем владельца планеты
        // (`Maloc` … `Gaal`, `PirateClan`; у прочих владельцев ключа нет), иначе общий.
        let license = if code == Some(RejectCode::NoLicense) {
            let owner = self.view.owner.as_str();
            (!owner.is_empty())
                .then(|| {
                    build::lang(
                        &self.res.cfg,
                        &format!("FormShip.NotLicenseForRepair{owner}"),
                    )
                })
                .flatten()
                .or_else(|| build::lang(&self.res.cfg, "FormShip.NotLicenseForRepair"))
        } else {
            None
        };
        let text = license
            .or_else(|| key.and_then(|k| build::lang(&self.res.cfg, k)))
            .map(|t| {
                t.replace("<Planet>", &self.view.planet)
                    .replace("<Item>", reason)
                    .replace("<Count>", &format!("<color=255,240,100>{reason}</color>"))
                    .replace("<NeedNode>", reason)
                    .replace("<Player>", &self.pilot.char_name)
            })
            .unwrap_or_else(|| reason.to_string());
        if self.msg.is_some() || text.is_empty() {
            return;
        }
        let Some(size) = self.form.as_ref().map(|f| f.size) else {
            return;
        };
        self.msg =
            MsgBox::open(&mut self.res, size, &text, Icon::Error, false, false).map(|mut m| {
                m.prison_refusal = code == Some(RejectCode::PrisonLock);
                (m, vec![])
            });
        if self.screen == "Ship"
            && matches!(code, Some(RejectCode::TooAdvanced | RejectCode::NoLicense))
        {
            self.ship_refit = self.msg.is_some();
            if !self.ship_refit {
                self.repair_refused();
            }
        }
    }

    /// Орудия «за узлы»: вопрос перед починкой (`FormShip.RepairMsgEnoughNode`, причина
    /// — «узлы номер»), вопрос полного ремонта и
    /// окно «узлов не хватает»
    /// (`RepairMsgAllNeedNode`, «ремонт нестандартного оружия не будет произведён»). «Да» повторяет команду с ответом;
    /// у полного ремонта «нет» и закрытие окна — без этих орудий. `true` — код из этих.
    fn nodes_question(&mut self, reason: &str, code: Option<RejectCode>) -> bool {
        let hand = self.ship.held_item();
        let all = |n| UiCmd::RepairAll {
            nodes: Some(n),
            hand,
        };
        let (key, count, yes, no, two) = match code {
            Some(RejectCode::AskNodes) => {
                let mut it = reason.split_whitespace();
                let count = it.next().unwrap_or_default().to_string();
                let Some(id) = it.next().and_then(|s| s.parse::<u32>().ok()) else {
                    return true;
                };
                let yes = vec![UiCmd::RepairItem { id, nodes: true }];
                ("FormShip.RepairMsgEnoughNode", count, yes, vec![], true)
            }
            Some(RejectCode::AskAllNodes) => (
                "FormShip.RepairMsgEnoughNode",
                reason.to_string(),
                vec![all(true)],
                vec![all(false)],
                true,
            ),
            Some(RejectCode::AllNeedNodes) => (
                "FormShip.RepairMsgAllNeedNode",
                reason.to_string(),
                vec![all(false)],
                vec![all(false)],
                false,
            ),
            _ => return false,
        };
        let Some(size) = self.form.as_ref().map(|f| f.size) else {
            return true;
        };
        if self.msg.is_some() {
            return true;
        }
        let text = build::lang(&self.res.cfg, key)
            .unwrap_or_default()
            .replace("<NeedNode>", &count);
        let icon = if two { Icon::Question } else { Icon::Info };
        self.msg = MsgBox::open(&mut self.res, size, &text, icon, two, true).map(|m| (m, yes));
        if self.msg.is_some() {
            self.msg_no = no;
        }
        true
    }

    /// Ответ окна-сообщения: «да» на вопрос — отложенные команды.
    fn answer(&mut self, a: Answer) -> Vec<UiCmd> {
        let out = self.answer_held(|s| s.answer_cmds(a));
        self.show_hull_notice();
        out
    }

    fn answer_cmds(&mut self, a: Answer) -> Vec<UiCmd> {
        let Some((m, mut then)) = self.msg.take() else {
            return vec![];
        };
        // «Да» на вопрос о зондах на орбитах: перед взлётом зонд из руки — на место.
        if self.screen == "PlanetNO"
            && matches!(a, Answer::Yes)
            && then.contains(&UiCmd::TakeOff)
            && let Some(back) = self.probe_home()
        {
            then.insert(0, back);
        }
        let no = std::mem::take(&mut self.msg_no);
        // Звуки кнопок окна — экрану, чтобы их забрал `take_sounds`.
        if let Some(f) = self.form.as_mut() {
            f.events.extend(m.form.events);
        }
        if let Some(run) = m.sell {
            return self.sell_next(*run, matches!(a, Answer::Yes));
        }
        // Окно отказа собеседника при продаже — других окон у торговли с кораблём нет.
        self.market_again();
        self.ship.shelf_out();
        if std::mem::take(&mut self.ship_refit) {
            self.repair_refused();
        }
        if then.is_empty() || !matches!(a, Answer::Yes) {
            self.short_kept();
        }
        if let [UiCmd::ItemOnItem { .. } | UiCmd::Implant { .. }] = then.as_slice()
            && !matches!(a, Answer::Yes)
        {
            // Перелив и вживление: отказ над местом — предмет в руке, над ячейкой трюма — обычная укладка.
            let Some(f) = self.form.as_mut() else {
                return vec![];
            };
            let put = self.ship.put_asked(f, &|k| build::lang(&self.res.cfg, k));
            let put: Vec<UiCmd> = put.into_iter().map(ui_cmd).collect();
            if !put.is_empty() {
                // О перестройке скриптам сообщит мир: она зависит от итога событий.
                if ring_acts(&put, self.ship.redraw_only()) {
                    self.ship.ring_again(true);
                }
            } else if let [UiCmd::ItemOnItem { target: to, .. } | UiCmd::Implant { item: to, .. }] =
                then.as_slice()
                && self.ship.on_place(*to)
                && !self.ship.redraw_only()
            {
                // Над местом схемы ничего не изменилось, а экран всё равно перестраивается.
                self.ship_rebuilt();
                self.ship.ring_again(false);
                self.ship_again();
            }
            return put;
        }
        // Перелив и вживление перестраивают экран, только если цель на месте схемы.
        if let [UiCmd::ItemOnItem { target: to, .. } | UiCmd::Implant { item: to, .. }] =
            then.as_slice()
            && self.ship.placed(*to)
            && !self.ship.redraw_only()
        {
            self.ship.ring_again(true);
        }
        if let [UiCmd::ItemOnItem { target, .. }] = then.as_slice() {
            // Перелив: в бак на схеме — перестройка, в трюме — нет.
            if self.ship.on_place(*target) {
                self.ship_again();
            }
            return then;
        }
        // Незаконный товар из руки: отказ — товар в руке; больше штуки — ещё окно количества.
        if let [UiCmd::SellHandGoods { kind, count, store }] = then.as_slice() {
            if !matches!(a, Answer::Yes) {
                self.ship.rollback();
                return vec![];
            }
            if *count > 1 {
                self.count_goods = Some((*kind, *count, *store));
                self.ship_count();
                return vec![];
            }
            self.ship.short = false;
            self.ship.hand_gone();
            self.ship.ring_again(true);
            if let Some(f) = self.form.as_mut() {
                f.events.push(Event::Sound("Sound.Sell".into()));
                self.ship.commit(f, &|k| build::lang(&self.res.cfg, k));
            }
            self.script_out
                .extend(ship_rebuilt(&mut self.ship, self.station_ship, true));
            return then;
        }
        // Транклюкатор: отказ — он в руке.
        if let [UiCmd::SellItem { id }] = then.as_slice() {
            if !matches!(a, Answer::Yes) {
                self.ship.rollback();
                return vec![];
            }
            self.ship.short = false;
            let paid = (self.ship.drone_item(*id)).is_some_and(|i| i.sell.is_some_and(|p| p > 0));
            self.ship.hand_gone();
            self.ship.ring_again(true);
            if let Some(f) = self.form.as_mut() {
                if paid {
                    f.events.push(Event::Sound("Sound.Sell".into()));
                }
                self.ship.commit(f, &|k| build::lang(&self.res.cfg, k));
            }
            self.ship_again();
            return then;
        }
        // Починка после вопроса об узлах: «да» — орудия «за узлы» и прочее, «нет» у полного ремонта — прочее, если
        // есть что; звук, искры и предмет руки — на место. Перестройка и кольцо — после ответа мира
        // ([`Self::repaired`]).
        let fix = if matches!(a, Answer::Yes) { &then } else { &no };
        if let [UiCmd::RepairAll { hand, .. }] = fix.as_slice()
            && self.repair_changed(*hand)
        {
            return vec![];
        }
        match (fix.as_slice(), self.form.as_mut()) {
            ([UiCmd::RepairAll { nodes, .. }], Some(f)) => {
                self.ship.full_repair_sent(f, *nodes != Some(false));
                return fix.clone();
            }
            ([UiCmd::RepairItem { .. }], Some(f)) => {
                f.events.push(Event::Sound("Sound.Repair".into()));
                return fix.clone();
            }
            _ => {}
        }
        if !matches!(a, Answer::Yes) || then.is_empty() {
            return no;
        }
        if matches!(then.as_slice(), [UiCmd::QuestRun | UiCmd::ShopOpen])
            || then.contains(&UiCmd::TakeOff)
        {
            return then;
        }
        // Вживление микромодуля своего звука не имеет, только звуки окна.
        if then.iter().all(|c| matches!(c, UiCmd::Implant { .. })) {
            if ship_acted(&then, &self.ship) {
                self.ship_again();
            }
            return then;
        }
        self.shop.bought.extend(then.iter().filter_map(|c| match c {
            UiCmd::BuyItem { id, .. } => Some(*id),
            _ => None,
        }));
        if then.iter().any(|c| matches!(c, UiCmd::LoadAll { .. })) {
            self.ship.ring_again(true);
            self.ship.load_all_sent();
            self.ship_again();
        }
        // Сделка с незаконным товаром.
        if let [UiCmd::Buy { kind, .. } | UiCmd::Sell { kind, .. }] = then.as_slice() {
            self.deal = Some(usize::from(*kind));
        }
        let sound = if then.iter().any(|c| {
            matches!(
                c,
                UiCmd::Buy { .. } | UiCmd::BuyItem { .. } | UiCmd::LoadAll { .. }
            )
        }) {
            "Sound.Buy"
        } else {
            "Sound.Sell"
        };
        if let Some(f) = self.form.as_mut() {
            f.events.push(Event::Sound(sound.into()));
        }
        then
    }

    /// Звук по ключу события формы — путь в пакетах.
    fn sound(&self, key: &str) -> Option<String> {
        self.res.path(key)
    }

    /// Новый список сообщений игрока: звуки новых.
    fn set_messages(&mut self, new: &[mv_proto::MessageInfo]) {
        if self.msgs_seen {
            let s = super::messages::sounds(self.my_ship, &self.messages, new);
            self.msg_sounds.extend(s);
        }
        self.msgs_seen = true;
        // Местные отметки нужны лишь до ответа сервера. Удалённую заметку можно записать заново.
        self.noted = None;
        self.msg_read.retain(|(key, text, kind)| {
            new.iter()
                .any(|m| !m.read && &m.key == key && &m.text == text && &m.kind == kind)
        });
        self.messages = new.to_vec();
        if let Some(j) = self.journal.as_mut() {
            j.set_notes(new.iter().map(|m| m.text.clone()).collect());
        }
    }

    /// Перестроена ли полоса сообщений космоса с прошлого вопроса.
    pub fn take_msgs_rebuilt(&mut self) -> bool {
        std::mem::take(&mut self.msgs_rebuilt)
    }

    /// Мышь над значком сообщения — прочитано: мигание снимается.
    fn mark_read(&mut self, hud: bool, at: (i32, i32)) {
        let f = if hud {
            self.hud.as_ref()
        } else {
            self.form.as_ref()
        };
        let Some((idx, _)) = f.and_then(|f| super::messages::under_at(f, at)) else {
            return;
        };
        let ident = self.messages.get(idx).map_or(0, msg_ident);
        if let Some(m) = self.msgs.get_mut(idx).filter(|m| !m.read) {
            m.read = true;
            let kind = self.messages.get(idx).map_or(m.kind, |info| info.kind);
            self.msg_read.insert((m.key.clone(), m.text.clone(), kind));
            // Серверу (протокол 42): номера полосы до конца списка сообщений — те же, дальше — задания без сообщения.
            if idx < self.messages.len() {
                self.out.push(UiCmd::ReadMessage {
                    index: idx,
                    key: m.key.clone(),
                    ident,
                });
            }
        }
    }

    /// Пути звуков, накопленных формами, звуки полосы сообщений и звуки экранов.
    pub fn take_sounds(&mut self) -> Vec<String> {
        let overlay = (self.gal_shown.is_some(), self.game_menu.is_some());
        let shown = [
            (self.snd_overlay.0, overlay.0, "Galaxy"),
            (self.snd_overlay.1, overlay.1, "GameMenu"),
        ];
        for (was, now, screen) in shown {
            if was != now {
                let s = super::form_sound::FormSound::load(&self.res.cfg.main, screen);
                self.snd_out.extend(if now { s.open } else { s.close });
            }
        }
        self.snd_overlay = overlay;
        let mut keys: Vec<String> = self.msg_sounds.drain(..).map(String::from).collect();
        keys.append(&mut self.snd_out);
        keys.extend(self.exchange.iter_mut().flat_map(|w| w.sounds()));
        let forms = self
            .form
            .iter_mut()
            .chain(self.hud.iter_mut())
            .chain(self.galaxy.iter_mut())
            .chain(self.talk_form.iter_mut())
            .chain(self.film.iter_mut().map(|(f, _)| f));
        let modal = self
            .count
            .iter_mut()
            .map(|c| &mut c.form)
            .chain(self.msg.iter_mut().map(|m| &mut m.0.form))
            .chain(self.rewards_win.iter_mut().map(|w| &mut w.form))
            .chain(self.face.iter_mut().map(|(f, _)| f))
            .chain(self.cham.iter_mut().map(|w| &mut w.form));
        for f in forms.chain(modal) {
            f.events.retain(|e| match e {
                Event::Sound(k) => {
                    keys.push(k.clone());
                    false
                }
                Event::Click(_) => true,
            });
        }
        keys.iter().filter_map(|k| self.sound(k)).collect()
    }

    /// Щелчки на экране планеты.
    fn on_bridge(&self) -> bool {
        self.at_station && self.station.kind == "Bridge"
    }

    fn ship_bridge(&mut self) -> Vec<UiCmd> {
        if !self
            .ship_view
            .capital
            .as_ref()
            .is_some_and(|c| c.flagship > 0 && c.bridge_available)
        {
            return vec![];
        }
        let mut out: Vec<UiCmd> = Vec::new();
        if let Some(f) = self.form.as_mut() {
            let back = self.ship.cancel(f, &|k| build::lang(&self.res.cfg, k));
            out.extend(back.into_iter().map(ui_cmd));
        }
        self.help = None;
        out.push(UiCmd::Bridge);
        out
    }

    /// Нижняя панель и разделы под экраном корабля: экран закрывается, действия кнопки нет.
    fn ship_panel_exit(&mut self) -> Vec<UiCmd> {
        let space = self.space;
        // Взятое возвращается, и экран закрывается сразу.
        if self.ship.hand().is_some() {
            self.escape();
        }
        self.escape();
        // В космосе экран закрыт — игре, как крестик.
        let mut out = std::mem::take(&mut self.esc_out);
        out.extend(space.then_some(UiCmd::CloseShip));
        out
    }

    fn screen_events(&mut self, ev: Vec<Event>) -> Vec<UiCmd> {
        let mut out = Vec::new();
        let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
        for e in ev {
            let Event::Click(name) = e else { continue };
            if self.screen == "Info"
                && self.info_find
                && let Some(f) = self.form.as_mut()
                && let Some(query) = self.search.click(f, &name, search_limit_rc())
            {
                if let Some(q) = query {
                    out.push(UiCmd::Search(q));
                }
                self.refill();
                continue;
            }
            match name.as_str() {
                // Заперт в разговоре: кнопки других экранов планеты, выход и конец хода не
                // работают; на экране разговора станции — все пять кнопок `PR_*`.
                // «Война» — так же: кнопка корабля, карта, журнал, рейтинг и меню
                // работают.
                n if self.gov_locked()
                    && (matches!(n, "PM_EndTurn" | "ButFormClose")
                        || n.starts_with("PP_")
                        || n.starts_with("PR_")) => {}
                "Exit" | "ExitRH" if self.screen == "Ship" && self.return_child(1) => {}
                "Cancel" if self.screen == "SelectFace" && self.return_child(2) => {}
                "ButFormClose" if self.screen == "Journal" && self.return_child(2) => {}
                "ButFormClose" if self.screen == "Info" && self.return_child(1) => {}
                // «Записать цены» торговли: записка с таблицей цен этого места — мир.
                "UserMsgAdd" if self.screen == "GoodsShop" => {
                    if let Some(obj) = self.prices_note() {
                        if let Some(f) = self.form.as_mut() {
                            f.events.push(Event::Sound("Sound.UserMsgAdd".into()));
                        }
                        self.noted = Some(PRICES_NOTED.to_string());
                        self.note_buttons();
                        out.push(UiCmd::RememberPrices { obj });
                    }
                }
                // «В журнал» разговора: текущий текст — заметкой.
                "UserMsgAdd" if matches!(self.screen.as_str(), "Gov" | "RuinsTalk") => {
                    if let Some(t) = self.talk_note() {
                        out.extend(self.add_note(t));
                    }
                }
                // Окно кода мода поверх космоса: сутки не идут, меню не открывается.
                "PM_EndTurn" | "PM_Logo" if self.space_script => {}
                "PM_EndTurn" => {
                    self.leave_search();
                    out.push(UiCmd::Ready);
                }
                "PM_Gal" => out.push(UiCmd::Map),
                "PM_Quest" => out.push(UiCmd::Rating),
                "PM_Logo" => out.push(UiCmd::GameMenu),
                "DestrInto" | "CustomBridgeInto" if self.screen == "Ship" => {
                    out.extend(self.ship_bridge())
                }
                // Кнопка: при включении — ещё окно `FormShip.ForsageActivate`; клавиша `F` — без него.
                "ForsageBut" if self.screen == "Ship" => {
                    out.push(UiCmd::Afterburner);
                    if !self.ship_view.burning
                        && let Some(t) = self.lang("FormShip.ForsageActivate")
                    {
                        self.msg = MsgBox::open(&mut self.res, size, &t, Icon::Info, false, false)
                            .map(|m| (m, vec![]));
                    }
                }
                n if self.screen == "Ship" && n.starts_with("Skill") && n.ends_with("Add") => {
                    if let Ok(skill) = n["Skill".len()..n.len() - "Add".len()].parse::<u8>() {
                        out.push(UiCmd::RaiseSkill { skill });
                    }
                }
                // В космосе экранов планеты нет.
                // Торговля с кораблём: крестик — назад в разговор.
                "ButFormClose" if self.ship_trade.is_some() => out.push(UiCmd::ShipTradeClose),
                // Экран мода поверх космоса (инфоцентр ExpInfoCenter): крестик — назад в космос, код закрытия 1.
                "ButFormClose" if self.space_script => self.close(),
                n if self.space && (n.starts_with("PP_") || n == "ButFormClose") => {}
                "PP_Goods" if !self.bad_relation(size) => self.open("GoodsShop", size),
                "PP_Gov" => self.open("Gov", size),
                "PP_Shop" if !self.bad_relation(size) => self.open("EquipmentShop", size),
                "PP_Info" if !self.bad_relation(size) => self.open("Info", size),
                "PP_Hangar" => self.open("Hangar", size),
                "QuestInfo_Run" => {
                    let Some(q) = self.quests.iter().find(|q| quest_here(q, self.landed_on)) else {
                        continue;
                    };
                    if q.warn_certificate
                        && let Some(t) =
                            self.lang("FormGov.QuestCertificate.NotCertificateAttention")
                        && let Some(m) =
                            MsgBox::open(&mut self.res, size, &t, Icon::Question, true, false)
                    {
                        self.msg = Some((m, vec![UiCmd::QuestRun]));
                    } else {
                        out.push(UiCmd::QuestRun);
                    }
                }
                // Необитаемая планета: панель исследования, полоса зондов, взлёт.
                "ButResearch" if self.screen == "PlanetNO" => {
                    let on = !self.wild.open;
                    let back = self.wild.toggle(on);
                    out.extend(back.map(UiCmd::Wild));
                    self.refill();
                }
                "ButClose" if self.screen == "PlanetNO" => {
                    let back = self.wild.toggle(false);
                    out.extend(back.map(UiCmd::Wild));
                    self.refill();
                }
                "ButLeft" if self.screen == "PlanetNO" => {
                    self.wild.scroll(-1);
                    self.refill();
                }
                "ButRight" if self.screen == "PlanetNO" => {
                    self.wild.scroll(1);
                    self.refill();
                }
                "ButTakeoff" if self.screen == "PlanetNO" => out.extend(self.wild_takeoff(size)),
                "PM_Ship" if self.screen != "Ship" => self.open_ship(size),
                "Exit" if self.screen == "Scaner" => {
                    if self.close_scan() {
                        out.push(UiCmd::CloseScan);
                    }
                }
                "Exit" | "ExitRH" if self.screen == "Ship" && self.space => {
                    self.close();
                    out.push(UiCmd::CloseShip);
                }
                "Exit" | "ExitRH" if self.screen == "Ship" => {
                    self.open_ship_back(size);
                }
                "ButRepair" | "ButRefuel" | "ButTakeOff" => out.extend(self.hangar_action(&name)),
                // Станция: разговор и ангар; крестик раздела — к услугам станции.
                n if self.on_bridge() && n.starts_with("PR_") => {}
                "ButFormClose" if self.on_bridge() && self.screen == "RuinsTalk" => {
                    out.push(UiCmd::BridgeClose)
                }
                "PR_Gov" if self.at_station => self.open("RuinsTalk", size),
                "PR_Goods" if self.at_station => self.open("GoodsShop", size),
                "PR_Shop" if self.at_station => self.open("EquipmentShop", size),
                "PR_Info" if self.at_station => self.open("Info", size),
                "PR_Hangar" if self.at_station => self.open("Hangar", size),
                "ButFormClose" if self.at_station => self.open("RuinsTalk", size),
                b @ ("ButSearch" | "ButNews") if self.screen == "Info" => {
                    self.info_page(b == "ButSearch");
                }
                // Крестик ангара — экран планеты или услуги станции.
                "ButClose" if self.screen == "Hangar" && self.at_station => {
                    self.open("RuinsTalk", size)
                }
                "ButClose" if self.screen == "Hangar" => self.open("Planet", size),
                "ButFormClose" => self.open("Planet", size),
                n => {
                    if let Some(row) = n.strip_prefix("Tov").and_then(|r| r.parse::<usize>().ok()) {
                        self.open_count(row, size);
                    }
                }
            }
        }
        out
    }

    /// Щелчок по строке товара: окно количества. Покупать не на что — окна нет.
    fn refuse_trade(&mut self, size: (i32, i32), space: bool) {
        let Some((name, _)) = &self.ship_trade else {
            return;
        };
        let text = self
            .trade_refusals
            .as_ref()
            .map(|lines| lines[usize::from(!space)].clone())
            .or_else(|| {
                // Сервер не прислал реплики собеседника.
                let key = if space {
                    "Talk.Trade.NoSpace"
                } else {
                    "Talk.Trade.NoMoney"
                };
                build::lang(&self.res.cfg, key).map(|s| {
                    s.replace("<Ship>", name)
                        .replace("<FullShip>", name)
                        .replace("<clr>", "<color=255,240,100>")
                        .replace("<clrEnd>", "</color>")
                })
            });
        if let Some(t) = text {
            self.msg = MsgBox::open(&mut self.res, size, &t, Icon::Error, false, !space)
                .map(|m| (m, vec![]));
        }
        // Экран откроется заново после ответа на окно ([`Self::answer`]); окна нет — сразу.
        if self.msg.is_none() {
            self.market_again();
        }
    }

    fn open_count(&mut self, row: usize, size: (i32, i32)) {
        let (buy, i) = if row >= 10 {
            (false, row - 10)
        } else {
            (true, row)
        };
        let Some(&kind) = ROW_GOODS.get(i) else {
            return;
        };
        let g = self.view.goods[kind];
        let mut c = if buy {
            Count::buy(&g, self.view.money, self.view.free)
        } else {
            Count::sell(&g)
        };
        if let Some((_, t)) = &self.ship_trade {
            let Some(lim) = t.goods.get(kind) else { return };
            if buy {
                c.limit = c.limit.min(lim.max_buy);
                c.max = c.limit;
                c.value = c.value.min(c.limit);
                if g.stock > 0 && c.limit == 0 {
                    self.flash = Some(Flash {
                        start: None,
                        money: u64::from(g.buy) > self.view.money,
                        space: self.view.free <= 0,
                        shown: None,
                    });
                }
            } else if g.hold > 0 && lim.max_sell == 0 {
                self.refuse_trade(size, t.space <= 0);
                return;
            } else {
                c.space = Some(i64::from(t.space));
                c.money = Some(u64::from(t.money));
                c.value = c.value.min(lim.max_sell);
            }
        }
        if c.max == 0 || (buy && c.limit == 0) {
            // На планете и станции товар есть, а денег нет и на штуку; у торговли с кораблём
            // мигание уже поставлено.
            if buy && g.stock > 0 && c.limit == 0 && self.ship_trade.is_none() {
                self.flash = Some(Flash {
                    start: None,
                    money: true,
                    space: self.view.free <= 0,
                    shown: None,
                });
            }
            return;
        }
        let Some(mut form) = build::build(&self.res.cfg, "Count") else {
            return;
        };
        let res = &self.res;
        form.layout(size.0, size.1, &|k| res.frame(k));
        let name = self.goods_name_buy(kind).to_lowercase();
        let cap = build::lang(
            &self.res.cfg,
            if buy { "FormGS.Buy" } else { "FormGS.Sell" },
        )
        .unwrap_or_default()
        .replace("<Name>", &format!("<color=0,50,200>{name}</color>"));
        // Цвет 0,50,200 — только у названия, остальное чёрное.
        form.set_text("Caption", &cap);
        // Значок товара над рамкой `2IconBG`.
        if let Some(icon) = GOODS_ICON.get(kind) {
            form.set_image("ItemImage", &format!("Bm.Items.2{icon}"));
            form.set_active("ItemImage", true);
        }
        let mut ui = CountUi {
            form,
            buy,
            throw: false,
            throw_store: false,
            store: None,
            kind,
            c,
            drag: false,
            stack: None,
            refill: None,
            cell: None,
            onto: None,
            hand_sale: None,
        };
        count_show(&mut ui);
        self.count = Some(ui);
        self.goods_destination(Some(buy));
    }

    fn goods_destination(&mut self, buy: Option<bool>) {
        if self.screen == "GoodsShop"
            && let Some(f) = &mut self.form
        {
            trade_form::destination(f, buy);
        }
    }

    /// Окно количества зарядки или заправки: заголовок `FormShip.FuelAct` /
    /// `FormShip.MissileAct` и с новой строки имя предмета цветом 0,50,200 (у цистерны — `Items.Cistern.Name2`), малый
    /// значок; наибольшее — недостача, предел — `k`, цена за штуку — цена единицы, «есть место» — недостача, «есть
    /// деньги» — деньги игрока, начальное — `k`.
    fn open_refill(&mut self, id: u32, k: u32, size: (i32, i32)) {
        let Some(it) = self.ship.refill_item(id).cloned() else {
            return;
        };
        let Some(r) = it.refill else {
            return;
        };
        let Some(mut form) = build::build(&self.res.cfg, "Count") else {
            return;
        };
        let res = &self.res;
        form.layout(size.0, size.1, &|k| res.frame(k));
        let lang = |k: &str| build::lang(&self.res.cfg, k);
        let act = lang(if r.fuel {
            "FormShip.FuelAct"
        } else {
            "FormShip.MissileAct"
        })
        .unwrap_or_default();
        let name = if it.kind == 72 {
            lang("Items.Cistern.Name2").unwrap_or_else(|| shop::name(&it, &lang))
        } else {
            shop::name(&it, &lang)
        };
        form.set_text("Caption", &format!("{act}\n<color=0,50,200>{name}</color>"));
        if let Some(key) = shop::icon_key(&it) {
            form.set_image("ItemImage", &format!("{key}s"));
            form.set_active("ItemImage", true);
        }
        let c = Count {
            price: r.unit,
            max: r.lack,
            limit: k,
            space: Some(i64::from(r.lack)),
            money: Some(self.ship_view.money),
            value: k,
        };
        let mut ui = CountUi {
            form,
            buy: true,
            throw: false,
            throw_store: false,
            store: None,
            kind: 0,
            c,
            drag: false,
            stack: None,
            refill: Some(id),
            cell: None,
            onto: None,
            hand_sale: None,
        };
        count_show(&mut ui);
        self.count = Some(ui);
    }

    /// Окно маскировки: своё, есть заряд или маскировка включена (маскировка от скрипта — данных
    /// нет); иначе ничего, без звука. Предмет из руки сперва возвращается — его команда в ответе.
    fn cham_open(&mut self) -> Vec<UiCmd> {
        let Some(c) = self.chameleon else {
            return vec![];
        };
        let info = super::chameleon_win::Info {
            on: c.on,
            series: c.series,
            kind: c.kind,
            charges: c.charges,
        };
        if self.ship.scan
            || self.ship_view.hyper
            || self.station_ship.is_some()
            || self.ship.drone
            || self.ship.arcade
            || self.over_arcade
            || !info.can_open()
        {
            return vec![];
        }
        let mut out = vec![];
        if self.ship.hand().is_some() {
            self.escape();
            out = self.take_esc_out();
        }
        let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
        self.cham = super::chameleon_win::ChameleonWin::open(&mut self.res, size, &info);
        out
    }

    /// Итог окна маскировки: «да» — команда серверу (экран корабля пересоберётся по новым данным), «отмена» — ничего.
    fn cham_close(&mut self, p: super::chameleon_win::Pick) -> Vec<UiCmd> {
        self.answer_held(|s| s.cham_cmds(p))
    }

    fn cham_cmds(&mut self, p: super::chameleon_win::Pick) -> Vec<UiCmd> {
        if let Some(w) = self.cham.take()
            && let Some(f) = self.form.as_mut()
        {
            f.events.extend(w.form.events);
        }
        match p {
            Some(series) => {
                self.ship.ring_again(true);
                self.ship_again();
                vec![UiCmd::Chameleon { series }]
            }
            None => vec![],
        }
    }

    /// Мир принял починку: перестройка — последний её шаг, кольцо — заново.
    pub fn repaired(&mut self) {
        self.ship.ring_again(true);
        self.ship_again();
    }

    /// Окно отказа починки «технология не позволяет» или «нет лицензии» закрыто: экран строится заново, как после удачи,
    /// предмет — в руке.
    fn repair_refused(&mut self) {
        if self.screen != "Ship" {
            return;
        }
        self.ship_rebuilt();
        self.ship.squeeze();
        self.ship.ring_again(false);
        self.ship_again();
        if let Some(f) = self.form.as_mut() {
            self.ship.commit(f, &|k| build::lang(&self.res.cfg, k));
        }
    }

    /// Есть ли «Полному ремонту» за что платить: без узлов орудия «за узлы» не в счёт.
    pub fn full_repair_pays(&self, nodes: Option<bool>) -> bool {
        !self.ship.full_places(nodes != Some(false)).is_empty()
    }

    /// Экран корабля после удачного действия перестроился — событие 26 (и 29).
    fn ship_again(&mut self) {
        if self.screen == "Ship" {
            self.script_out
                .extend(ship_rebuilt(&mut self.ship, self.station_ship, true));
        }
    }

    /// Окно сокращения правой кнопки закрыто без продажи: взятое осталось в руке, а перестройка сокращения идёт, одна.
    fn short_kept(&mut self) {
        if !std::mem::take(&mut self.ship.short) || self.screen != "Ship" {
            return;
        }
        if !self.over_arcade {
            (self.ship_trans, self.ship_trans_was) = (false, false);
        }
        if !self.ship.redraw_only() {
            self.ship.ring_again(false);
        }
        self.ship_again();
    }

    /// Окно маскировки открыто.
    pub fn cham_shown(&self) -> bool {
        self.cham.is_some()
    }

    /// Экран корабля открыт из аркады.
    pub fn set_arcade(&mut self, on: bool) {
        self.ship.arcade = on;
    }

    /// `Ctrl` при щелчке.
    pub fn set_ctrl(&mut self, on: bool) {
        self.ship.ctrl = on;
    }

    /// Окно количества выброса стопки товара `kind` из `count` штук: заголовок
    /// `FormShip.ThrowItem`, без цены, по умолчанию — вся стопка; `stored` — стопка со склада.
    fn open_throw(&mut self, kind: u8, count: u32, stored: bool, size: (i32, i32)) {
        let Some(mut form) = build::build(&self.res.cfg, "Count") else {
            return;
        };
        let res = &self.res;
        form.layout(size.0, size.1, &|k| res.frame(k));
        let name = build::lang(&self.res.cfg, &format!("Items.Goods.Name.{}", kind + 1))
            .unwrap_or_default()
            .to_lowercase();
        let cap = build::lang(&self.res.cfg, "FormShip.ThrowItem")
            .unwrap_or_default()
            .replace("<Name>", &format!("<color=0,50,200>{name}</color>"));
        // Цвет 0,50,200 — только у названия, остальное чёрное.
        form.set_text("Caption", &cap);
        if let Some(icon) = GOODS_ICON.get(usize::from(kind)) {
            form.set_image("ItemImage", &format!("Bm.Items.2{icon}"));
            form.set_active("ItemImage", true);
        }
        let c = Count {
            price: 0.0,
            max: count,
            limit: count,
            space: None,
            money: None,
            value: count,
        };
        let mut ui = CountUi {
            form,
            buy: false,
            throw: true,
            throw_store: stored,
            store: None,
            kind: usize::from(kind),
            c,
            drag: false,
            stack: None,
            refill: None,
            cell: None,
            onto: None,
            hand_sale: None,
        };
        count_show(&mut ui);
        self.count = Some(ui);
    }

    /// Окно количества части стопки протоплазмы или счётного предмета: выбросить — `FormShip.ThrowItem`, сначала вся стопка; продать — `FormShip.SellItem`, цена за единицу
    /// `Round(остаточная цена / число)`, сначала вся стопка; со склада — `FormShip.FromStorageItem`, «есть место» —
    /// свободное место трюма, сначала `min(число, место)`. `<Name>` — имя предмета строчными цветом 0,50,200; значок —
    /// малый значок предмета.
    fn open_stack(&mut self, op: mv_proto::StackOp, id: u32, size: (i32, i32)) {
        use mv_proto::StackOp;
        let Some(it) = self.ship.stack_item(id).cloned() else {
            return;
        };
        let n = it.stack.unwrap_or(0);
        if n == 0 {
            return;
        }
        let Some(mut form) = build::build(&self.res.cfg, "Count") else {
            return;
        };
        let res = &self.res;
        form.layout(size.0, size.1, &|k| res.frame(k));
        let lang = |k: &str| build::lang(&self.res.cfg, k);
        let name = shop::name(&it, &lang).to_lowercase();
        let key = match op {
            StackOp::Drop => "FormShip.ThrowItem",
            StackOp::Sell => "FormShip.SellItem",
            StackOp::FromStorage | StackOp::FromStorageOnto(_) => "FormShip.FromStorageItem",
            StackOp::ToStorageAt(_) => "FormShip.StorageItem",
        };
        let from_store = matches!(op, StackOp::FromStorage | StackOp::FromStorageOnto(_));
        let cap = lang(key)
            .unwrap_or_default()
            .replace("<Name>", &format!("<color=0,50,200>{name}</color>"));
        form.set_text("Caption", &cap);
        if let Some(key) = shop::icon_key(&it) {
            form.set_image("ItemImage", &format!("{key}s"));
            form.set_active("ItemImage", true);
        }
        let free = i64::from(self.ship_view.free.max(0));
        let c = Count {
            price: match op {
                StackOp::Sell => (f64::from(it.sell.unwrap_or(0)) / f64::from(n)).round_ties_even(),
                _ => 0.0,
            },
            max: n,
            limit: n,
            space: from_store.then_some(free),
            money: None,
            value: if from_store {
                i64::from(n).min(free) as u32
            } else {
                n
            },
        };
        let mut ui = CountUi {
            form,
            buy: false,
            throw: op == StackOp::Drop,
            throw_store: false,
            store: None,
            kind: 0,
            c,
            drag: false,
            stack: Some((op, id)),
            refill: None,
            cell: None,
            onto: None,
            hand_sale: None,
        };
        count_show(&mut ui);
        self.count = Some(ui);
    }

    /// Окно количества переноса стопки товара между трюмом и складом: на
    /// склад — `FormShip.StorageItem`, по умолчанию всё; со склада — `FormShip.FromStorageItem`, «есть место» —
    /// свободное место трюма, по умолчанию `min(количество, место)`; `<Name>` — имя вида строчными. Цены нет; место
    /// не ограничивает `Ok` (перегруз возможен).
    fn open_store(
        &mut self,
        to: bool,
        kind: u8,
        count: u32,
        cell: Option<i32>,
        onto: Option<u32>,
        size: (i32, i32),
    ) {
        let Some(mut form) = build::build(&self.res.cfg, "Count") else {
            return;
        };
        let res = &self.res;
        form.layout(size.0, size.1, &|k| res.frame(k));
        let name = build::lang(&self.res.cfg, &format!("Items.Goods.Name.{}", kind + 1))
            .unwrap_or_default()
            .to_lowercase();
        let key = if to {
            "FormShip.StorageItem"
        } else {
            "FormShip.FromStorageItem"
        };
        let cap = build::lang(&self.res.cfg, key)
            .unwrap_or_default()
            .replace("<Name>", &format!("<color=0,50,200>{name}</color>"));
        // Цвет 0,50,200 — только у названия, остальное чёрное.
        form.set_text("Caption", &cap);
        if let Some(icon) = GOODS_ICON.get(usize::from(kind)) {
            form.set_image("ItemImage", &format!("Bm.Items.2{icon}"));
            form.set_active("ItemImage", true);
        }
        let free = i64::from(self.ship_view.free.max(0));
        let c = Count {
            price: 0.0,
            max: count,
            limit: count,
            space: (!to).then_some(free),
            money: None,
            value: if to {
                count
            } else {
                i64::from(count).min(free) as u32
            },
        };
        let mut ui = CountUi {
            form,
            buy: false,
            throw: false,
            throw_store: false,
            store: Some(to),
            kind: usize::from(kind),
            c,
            drag: false,
            stack: None,
            refill: None,
            cell,
            onto,
            hand_sale: None,
        };
        count_show(&mut ui);
        self.count = Some(ui);
    }

    /// Торговля в космосе: отмена окна количества и отказ при продаже закрывают рынок и открывают снова — события
    /// скриптов 25 и 24; после сделки их шлёт сам сервер.
    fn market_again(&mut self) {
        if self.ship_trade.is_some() {
            self.script_out.push(UiCmd::Form {
                form: mv_proto::form::TALK,
                open: true,
            });
        }
    }

    /// Щелчки окна количества.
    fn count_events(&mut self, ev: Vec<Event>) -> Vec<UiCmd> {
        self.answer_held(|s| s.count_cmds(ev))
    }

    fn count_cmds(&mut self, ev: Vec<Event>) -> Vec<UiCmd> {
        let mut out = Vec::new();
        let Some(c) = self.count.as_mut() else {
            return out;
        };
        let mut close = false;
        // Сделка: покупка — `Sound.Buy`, продажа — `Sound.Sell`.
        let mut deal: Option<&str> = None;
        for e in ev {
            let Event::Click(name) = e else { continue };
            match name.as_str() {
                "Max" => c.c.press_max(),
                "Close" => close = true,
                "Ok" if c.c.ok_enabled() => {
                    if !c.buy
                        && let Some((_, t)) = &self.ship_trade
                        && let Some(g) = t.goods.get(c.kind)
                        && c.c.value > g.max_sell
                    {
                        let size = c.form.size;
                        let space = i64::from(c.c.value) > i64::from(t.space);
                        self.count = None;
                        self.goods_destination(None);
                        self.refuse_trade(size, space);
                        return out;
                    }
                    // Незаконный товар на рынке планеты: сперва вопрос, сделка ждёт «да».
                    let market = c.stack.is_none()
                        && c.refill.is_none()
                        && c.hand_sale.is_none()
                        && c.store.is_none()
                        && !c.throw
                        && self.ship_trade.is_none()
                        && c.c.value > 0;
                    if market && self.view.goods[c.kind].illegal {
                        let (size, kind, count) = (c.form.size, c.kind as u8, c.c.value);
                        let cmd = if c.buy {
                            UiCmd::Buy { kind, count }
                        } else {
                            UiCmd::Sell { kind, count }
                        };
                        let ask =
                            build::lang(&self.res.cfg, "FormGS.NotPermitGoods").and_then(|t| {
                                MsgBox::open(&mut self.res, size, &t, Icon::Question, true, false)
                            });
                        if let Some(m) = ask {
                            self.count = None;
                            self.goods_destination(None);
                            self.msg = Some((m, vec![cmd]));
                            return out;
                        }
                    }
                    if market {
                        self.deal = Some(c.kind);
                    }
                    // Ячейки трюма зависят от того, весь ли товар взят со склада.
                    self.ship.part = c.store == Some(false) && c.c.value < c.c.max;
                    if let (Some((op, id)), true) = (c.stack, c.c.value > 0) {
                        out.push(UiCmd::StackPart {
                            id,
                            count: c.c.value,
                            op,
                        });
                        deal = match op {
                            mv_proto::StackOp::Drop => Some("Sound.Drop"),
                            mv_proto::StackOp::Sell => Some("Sound.Sell"),
                            // В годную стопку вливается молча.
                            mv_proto::StackOp::FromStorageOnto(onto)
                                if ship::merges(&self.ship_view, id, onto) =>
                            {
                                None
                            }
                            mv_proto::StackOp::FromStorage
                            | mv_proto::StackOp::FromStorageOnto(_)
                            | mv_proto::StackOp::ToStorageAt(_) => Some("Sound.SlotPut"),
                        };
                    } else if let (Some(id), true) = (c.refill, c.c.value > 0) {
                        out.push(UiCmd::Refill { id, n: c.c.value });
                        deal = Some("Sound.Buy");
                    } else if c.c.value > 0 {
                        let (kind, count) = (c.kind as u8, c.c.value);
                        out.push(if let Some(store) = c.hand_sale {
                            UiCmd::SellHandGoods { kind, count, store }
                        } else if let Some(to) = c.store {
                            if let (true, Some(cell)) = (to, c.cell) {
                                UiCmd::GoodsStoreAt { kind, count, cell }
                            } else if to {
                                UiCmd::GoodsToStorage { kind, count }
                            } else if let Some(target) = c.onto {
                                UiCmd::GoodsOnItem {
                                    kind,
                                    count,
                                    target,
                                    store: true,
                                }
                            } else {
                                UiCmd::GoodsFromStorage { kind, count }
                            }
                        } else if c.throw && c.throw_store {
                            UiCmd::DropStoredGoods { kind, count }
                        } else if c.throw {
                            UiCmd::DropGoods { kind, count }
                        } else if c.buy {
                            UiCmd::Buy { kind, count }
                        } else {
                            UiCmd::Sell { kind, count }
                        });
                        // Шлюз — `Sound.Drop`.
                        // Склад — `Sound.SlotPut`; товар на предмет трюма — по итогу события ([`Self::goods_used`]).
                        deal = Some(if c.store == Some(false) && c.onto.is_some() {
                            ""
                        } else if c.store.is_some() {
                            "Sound.SlotPut"
                        } else if c.throw {
                            "Sound.Drop"
                        } else if c.buy {
                            "Sound.Buy"
                        } else {
                            "Sound.Sell"
                        });
                    }
                    close = true;
                }
                _ => {}
            }
        }
        count_show(c);
        // Остаток в руке: стопки — после продажи и выброса, товара — после выброса; прочее уходит целиком,
        // заправка и зарядка руку не трогают.
        let stays = c.refill.is_some()
            || (c.c.value < c.c.max
                && (c.throw
                    || matches!(
                        c.stack,
                        Some((mv_proto::StackOp::Drop | mv_proto::StackOp::Sell, _))
                    )));
        if close {
            self.count = None;
            self.goods_destination(None);
            if out.is_empty() {
                self.market_again();
            }
        }
        if close
            && self.screen == "Ship"
            && let Some(f) = self.form.as_mut()
        {
            if out.is_empty() {
                self.ship.rollback();
            } else {
                if !stays {
                    self.ship.hand_gone();
                }
                self.ship.commit(f, &|k| build::lang(&self.res.cfg, k));
            }
        }
        if let (Some(k), Some(f)) = (deal.filter(|k| !k.is_empty()), self.form.as_mut()) {
            f.events.push(Event::Sound(k.into()));
        }
        if close && self.screen == "Ship" {
            if out.is_empty() {
                self.ship.storage_take = false;
                self.short_kept();
            } else {
                self.ship.short = false;
                let redraw = self.ship.redraw_only();
                if ring_acts(&out, redraw) || restacks(&out, &self.ship_view, redraw) {
                    self.ship.ring_again(true);
                }
                if ship_acted(&out, &self.ship) {
                    self.ship_again();
                }
            }
        }
        out
    }

    /// Поверх экрана — окно количества или сообщение: `Esc` относится к нему.
    pub fn over_screen(&self) -> bool {
        self.msg.is_some() || self.count.is_some()
    }

    /// Esc: снять окно количества.
    /// `Esc` на экране: `true` — что-то закрылось (окно, предмет в руке, экран корабля); `false` — закрывать нечего.
    pub fn escape(&mut self) -> bool {
        if self.msg.is_some() {
            // Esc — «Отмена» вопроса; посреди «продать всё» продажа идёт дальше — её команды забирает
            // `take_esc_out`.
            let cmds = self.answer(Answer::No);
            self.esc_out.extend(cmds);
            return true;
        }
        if self.cham.is_some() {
            self.cham_close(None);
            return true;
        }
        if self.rewards_win.is_some() {
            self.rewards_out(Some(super::rewards::Out::Close));
            return true;
        }
        if self.screen == "Ship"
            && self.count.is_none()
            && self.ship.hand().is_some()
            && let Some(f) = self.form.as_mut()
        {
            let res = &self.res;
            let back = self.ship.cancel(f, &|k| build::lang(&res.cfg, k));
            self.esc_out.extend(back.into_iter().map(ui_cmd));
            self.help = None;
            return true;
        }
        if self.screen == "PlanetNO"
            && self.count.is_none()
            && (self.wild.hand.is_some() || self.wild.open)
        {
            if let Some(back) = self.probe_home() {
                self.esc_out.push(back);
            } else {
                self.wild.toggle(false);
                self.refill();
            }
            return true;
        }
        let code = if self.screen == "SelectFace" { 2 } else { 1 };
        if self.count.is_none() && self.return_child(code) {
            return true;
        }
        // Экран сканера: Esc — назад на экран системы или в ангар.
        if self.screen == "Scaner" && self.count.is_none() {
            self.close_scan();
            return true;
        }
        // Экран корабля без предмета в руке: Esc (и Enter) — выход, как крестик: в космосе — закрыть,
        // на планете — на экран, откуда открыли.
        if self.screen == "Ship" && self.count.is_none() {
            if self.space {
                self.close();
            } else {
                let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
                self.open_ship_back(size);
            }
            return true;
        }
        let closed_count = self.count.take().is_some();
        if closed_count {
            self.goods_destination(None);
            self.ship.storage_take = false;
            self.ship.rollback();
            self.short_kept();
            self.market_again();
        }
        closed_count
    }
}

/// Те же ли сообщения, не считая «прочитано».
fn same_messages(a: &[mv_proto::MessageInfo], b: &[mv_proto::MessageInfo]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x == y
                || mv_proto::MessageInfo {
                    read: y.read,
                    ..x.clone()
                } == *y
        })
}

/// Подпись `CharFace` под портретом торговли. У станции и собеседника-не-рейнджера (`alone`) имя
/// `NameFace` занимает высоту обеих строк, 96×62, и включена черта `CloseLine`; у планеты, в том числе главной пиратской
/// с пустой подписью, и у рейнджера — 96×38 без черты.
fn face_caption(f: &mut Form, face: &str, alone: bool) {
    f.set_text("CharFace", face);
    f.set_active("CloseLine", alone);
    f.resize("NameFace", 96, if alone { 62 } else { 38 });
}

/// Экран, открытый `RunChildForm` / `OpenCustomForm`: имя, экран под ним, своё ли окно мода.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildForm {
    pub name: String,
    parent: String,
    custom: bool,
    /// Ждёт `FormChange('Ship')`: у него итога нет.
    silent: bool,
}

impl ChildForm {
    /// Код закрытия при верхнем экране `top`: под ним был экран, а теперь экранов нет — закрылся вслед за
    /// ним (`RunChildForm` — 0, `OpenCustomForm` — 255); иначе обычный выход — 1.
    fn code(&self, top: &str, code: Option<u8>) -> &'static str {
        if self.silent {
            return "";
        }
        if let Some(code) = code {
            return if code == 1 { "1" } else { "0" };
        }
        match (!self.parent.is_empty() && top.is_empty(), self.custom) {
            (false, _) => "1",
            (true, false) => "0",
            (true, true) => "255",
        }
    }
}

/// Кнопка экрана корабля, которую разбирает [`ShipGrid::click`].
fn ship_button(e: &Event) -> Option<String> {
    const BUTTONS: [&str; 18] = [
        "SC_RepareFull_But",
        // Ручки склада: выдвинуть и задвинуть.
        "SC_Down",
        "SC_Up",
        "S_Left",
        "S_Right",
        "ShipToStorage",
        "SellAllFromStorage",
        "ToRH",
        "FromRH",
        "UpRH",
        "DownRH",
        "SortTypeRH",
        "SortSizeRH",
        "SortMoneyRH",
        "SellAllFromHold",
        "LoadRocketsInSlots",
        "LoadRocketsInHold",
        "DestrInto",
    ];
    let Event::Click(n) = e else {
        return None;
    };
    (["SC_Slot", "Storage", "SortStorageBy", "Compl"]
        .iter()
        .any(|p| n.starts_with(p))
        || BUTTONS.contains(&n.as_str())
        || n == "CustomBridgeInto")
        .then(|| n.clone())
}

/// Стрелка листания трюма под мышью: действует на нажатие.
fn ship_arrow(f: &Form) -> Option<Option<String>> {
    let n = &f.nodes[f.hover?];
    (!n.btn.disable && matches!(n.name.as_str(), "S_Left" | "S_Right" | "UpRH" | "DownRH"))
        .then(|| Some(n.name.clone()))
}

/// Окно быстрой загрузки слота `n` при `extra` дополнительных слотах: ключ `FormSaveManager.*`.
/// Файл есть — вопрос, с номером, если слот не один; нет — сообщение, а у слота вне настройки — ничего.
fn quick_text(exists: bool, n: u8, extra: u8) -> Option<&'static str> {
    match (exists, extra > 0) {
        (true, many) if many || n > 1 => Some("QueryQuickN"),
        (true, _) => Some("QueryQuick"),
        (false, _) if n > extra.saturating_add(1) => None,
        (false, true) => Some("QuickNotExistN"),
        (false, false) => Some("QuickNotExist"),
    }
}

/// Команда перестраивает экран корабля. Простая перерисовка: возврат из руки, выбор комплектации,
/// подъём навыка, порядок склада, вживление и перелив в предмет трюма и вживление в корпус. «Использовать» и «товар на предмет» решает
/// ответ сервера ([`PlanetUi::item_used`], [`PlanetUi::goods_used`]).
fn ship_rebuilds(c: &UiCmd, ship: &ShipView) -> bool {
    let gear = |id: u32| {
        ship.gear
            .iter()
            .chain(&ship.artifacts)
            .chain(&ship.storage)
            .find(|i| i.id == id)
    };
    match *c {
        // Вливание в годную стопку — без перестройки.
        UiCmd::StackPart {
            id,
            op: mv_proto::StackOp::FromStorageOnto(onto),
            ..
        } => !ship::merges(ship, id, onto),
        UiCmd::Install { .. }
        | UiCmd::Place { .. }
        | UiCmd::Drop { .. }
        | UiCmd::DropGoods { .. }
        | UiCmd::DropStoredGoods { .. }
        | UiCmd::StackPart { .. }
        | UiCmd::ToStorage { .. }
        | UiCmd::StoreAt { .. }
        | UiCmd::GoodsToStorage { .. }
        | UiCmd::GoodsStoreAt { .. }
        | UiCmd::StoredGoodsAt { .. }
        | UiCmd::FromStorage { .. }
        | UiCmd::GoodsFromStorage { .. }
        | UiCmd::AllFromStorage { .. }
        | UiCmd::AllToStorage { .. }
        | UiCmd::HoldPut { .. }
        | UiCmd::SwapHull { .. }
        | UiCmd::Sell { .. }
        | UiCmd::SellItem { .. }
        | UiCmd::SellAllItem { .. }
        | UiCmd::SellHoldItem { .. }
        | UiCmd::SellHandGoods { .. }
        | UiCmd::SellStoredGoods { .. }
        | UiCmd::RepairItem { .. }
        | UiCmd::RepairAll { .. }
        | UiCmd::Refill { .. }
        | UiCmd::LoadAll { .. }
        | UiCmd::Chameleon { .. }
        | UiCmd::HandPut { .. } => true,
        UiCmd::Implant { item, .. } => {
            gear(item).is_some_and(|i| i.installed && i.kind != shop::HULL)
        }
        UiCmd::ItemOnItem { hand, target } => {
            let tank = |id| gear(id).is_some_and(|i| i.tank.is_some());
            gear(target).is_some_and(|i| i.installed)
                || !(tank(hand) && tank(target) || ship::merges(ship, hand, target))
        }
        _ => false,
    }
}

/// Среди команд есть действие экрана корабля, после которого он строится заново:
/// не в счёт возврат из руки, выбор комплектации, вживление в предмет трюма и в корпус. Починка перестраивает экран, когда
/// её принял мир ([`PlanetUi::repaired`]), товар на предмет — по его ответу ([`PlanetUi::goods_used`]); «предмет на предмет» над трюмом и корпусом и стопка склада на предмет трюма —
/// [`world_rebuilds`].
fn ship_acted(cmds: &[UiCmd], grid: &ShipGrid) -> bool {
    cmds.iter().any(|c| match *c {
        UiCmd::HandBack { .. }
        | UiCmd::ComplPick { .. }
        | UiCmd::HoldPut { .. }
        | UiCmd::GoodsOnItem { .. }
        | UiCmd::RepairItem { .. }
        | UiCmd::RepairAll { .. }
        | UiCmd::SortStorage(_) => false,
        UiCmd::Implant { item, .. } => grid.on_place(item),
        UiCmd::ItemOnItem { target, .. } => grid.on_place(target),
        UiCmd::StackPart {
            op: mv_proto::StackOp::FromStorageOnto(_),
            ..
        } => false,
        _ => true,
    })
}

/// «Предмет на предмет» над трюмом и корпусом и стопка склада на предмет трюма: перестройка — только если событий не хватило и идёт обычное действие, а у стопки ещё и нет слияния; итог знает
/// мир, он и сообщает о ней скриптам.
fn world_rebuilds(cmds: &[UiCmd], grid: &ShipGrid) -> bool {
    cmds.iter().any(|c| match *c {
        UiCmd::ItemOnItem { target, .. } => !grid.on_place(target),
        UiCmd::StackPart { op, .. } => matches!(op, mv_proto::StackOp::FromStorageOnto(_)),
        _ => false,
    })
}

/// Команды перестраивают экран корабля, и кольцо в центре схемы выбирается заново: не выбор
/// комплектации, не возврат из руки (укладку левой кнопкой обратно видит сам экран), не порядок склада, не вливание стопки
/// в стопку (иначе — [`restacks`]); в гипере и на экране из аркады (`redraw`) — только шлюз и «использовать». Починка — по
/// ответу мира ([`PlanetUi::repaired`]): отказ и вопрос об узлах кольца не трогают.
fn ring_acts(cmds: &[UiCmd], redraw: bool) -> bool {
    use mv_proto::StackOp;
    cmds.iter().any(|c| match c {
        UiCmd::HandBack { .. }
        | UiCmd::ComplPick { .. }
        | UiCmd::RepairItem { .. }
        | UiCmd::RepairAll { .. }
        | UiCmd::GoodsOnItem { .. }
        | UiCmd::SortStorage(_)
        | UiCmd::StackPart {
            op: StackOp::FromStorageOnto(_),
            ..
        } => false,
        UiCmd::Drop { .. }
        | UiCmd::DropGoods { .. }
        | UiCmd::UseItem { .. }
        | UiCmd::StackPart {
            op: StackOp::Drop, ..
        } => true,
        _ => !redraw,
    })
}

/// Стопка склада легла на негодный ей предмет трюма: обычная укладка с перестройкой.
fn restacks(cmds: &[UiCmd], ship: &ShipView, redraw: bool) -> bool {
    !redraw
        && cmds.iter().any(|c| {
            matches!(*c, UiCmd::StackPart { id, op: mv_proto::StackOp::FromStorageOnto(onto), .. }
                if !ship::merges(ship, id, onto))
        })
}

/// Транклюкатор продаётся из руки и по `Ctrl` + правая после вопроса `FormShip.SellItemQuestion`,
/// команда ждёт «да».
fn drone_sale(
    cmds: &mut Vec<ShipCmd>,
    ship: &ShipGrid,
    res: &mut Res,
    size: (i32, i32),
) -> Option<(MsgBox, Vec<UiCmd>)> {
    let (k, it) = (cmds.iter().enumerate()).find_map(|(k, c)| match c {
        ShipCmd::SellItem { id } => Some((k, ship.drone_item(*id)?)),
        _ => None,
    })?;
    let lang = |k: &str| build::lang(&res.cfg, k);
    let text = lang("FormShip.SellItemQuestion")?.replace("<Item>", &shop::name(it, &lang));
    let m = MsgBox::open(res, size, &text, Icon::Question, true, false)?;
    Some((m, vec![ui_cmd(cmds.remove(k))]))
}

/// Планетный квест, который можно начать здесь: задание вида 2 на эту планету, и номер квеста у неё ещё есть.
fn quest_here(q: &mv_proto::QuestInfo, landed_on: Option<u32>) -> bool {
    q.kind == 2 && !q.done && !q.played && Some(q.target) == landed_on
}

/// Товар из руки здесь незаконен: сперва вопрос `FormGS.NotPermitGoods`, команда ждёт «да».
fn illegal_sale(
    cmds: &mut Vec<ShipCmd>,
    ship: &ShipGrid,
    res: &mut Res,
    size: (i32, i32),
) -> Option<(MsgBox, Vec<UiCmd>)> {
    let k = cmds.iter().position(
        |c| matches!(c, ShipCmd::SellHandGoods { kind, .. } if ship.illegal_goods(*kind)),
    )?;
    let text = build::lang(&res.cfg, "FormGS.NotPermitGoods")?;
    let m = MsgBox::open(res, size, &text, Icon::Question, true, false)?;
    Some((m, vec![ui_cmd(cmds.remove(k))]))
}

/// Команды экрана корабля → команды экрана планеты; продажа стопки товара больше одной штуки — не сразу, а окном
/// количества: вид товара ложится в `pending`.
/// Выброс стопки товара больше одной штуки рукой в шлюз — сначала окно количества, откуда бы стопка ни была взята: команда ждёт в `pending` (вид, число, со склада ли).
fn split_throw(cmds: Vec<ShipCmd>, pending: &mut Option<(u8, u32, bool)>) -> Vec<ShipCmd> {
    let mut out = Vec::new();
    for c in cmds {
        match c {
            ShipCmd::DropGoods { kind, count } if count > 1 => {
                *pending = Some((kind, count, false))
            }
            ShipCmd::DropStoredGoods { kind, count } if count > 1 => {
                *pending = Some((kind, count, true))
            }
            c => out.push(c),
        }
    }
    out
}

/// Перенос стопки через окно количества: на склад ли, вид, количество, клетка склада, предмет экрана корабля.
type StoreCount = (bool, u8, u32, Option<i32>, Option<u32>);

/// Перенос стопки товара больше одной штуки между трюмом и складом из руки — сначала окно количества: команда ждёт в `pending`; перенос «всё» (`ask` нет) — сразу.
fn split_store(cmds: Vec<ShipCmd>, pending: &mut Option<StoreCount>) -> Vec<ShipCmd> {
    let mut out = Vec::new();
    for c in cmds {
        match c {
            ShipCmd::GoodsToStorage {
                kind,
                count,
                ask: true,
                cell,
            } if count > 1 => *pending = Some((true, kind, count, cell, None)),
            ShipCmd::GoodsFromStorage {
                kind,
                count,
                ask: true,
                onto,
            } if count > 1 => *pending = Some((false, kind, count, None, onto)),
            c => out.push(c),
        }
    }
    out
}

/// «Зарядить все»: сумма `S` по неполным ракетным орудиям (кроме предмета в руке); `S = 0` —
/// окно `FormShip.ReloadAll.<Slot|Hold>.NoItem`; денег `money` меньше — `….NoMoney`; иначе вопрос `….Confirm`, «да» —
/// `LoadAll`. `<Money>` — `S`.
fn load_all_msg(
    ship: &ShipGrid,
    res: &mut Res,
    money: u64,
    hold: bool,
    size: (i32, i32),
) -> Option<(MsgBox, Vec<UiCmd>)> {
    let (sum, except) = ship.load_all_sum(hold);
    let part = if hold { "Hold" } else { "Slot" };
    let (key, icon, then) = if sum == 0 {
        ("NoItem", Icon::Warning, Vec::new())
    } else if sum > money {
        ("NoMoney", Icon::Error, Vec::new())
    } else {
        (
            "Confirm",
            Icon::Question,
            vec![UiCmd::LoadAll { hold, except }],
        )
    };
    let t = build::lang(&res.cfg, &format!("FormShip.ReloadAll.{part}.{key}"))?
        .replace("<Money>", &sum.to_string());
    let two = !then.is_empty();
    MsgBox::open(res, size, &t, icon, two, false).map(|m| (m, then))
}

/// Слот 3: с `Ctrl` — сначала окно количества (команда ждёт в `pending`); без — покупка сразу,
/// звук `Sound.Buy`.
fn split_refill(
    cmds: Vec<ShipCmd>,
    pending: &mut Option<(u32, u32)>,
    f: &mut Form,
) -> Vec<ShipCmd> {
    let mut out = Vec::new();
    for c in cmds {
        match c {
            ShipCmd::Refill { id, n, ask: true } => *pending = Some((id, n)),
            ShipCmd::Refill { .. } => {
                f.events.push(Event::Sound("Sound.Buy".into()));
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

/// Стопка протоплазмы или счётного предмета больше одной единицы: выброс (`drop` — только из
/// щелчка; `Shift` + правая выбрасывает всю стопку без окна), продажа и перенос со склада в трюм ждут окна количества.
fn split_stack(
    cmds: Vec<ShipCmd>,
    ship: &ShipGrid,
    drop: bool,
    pending: &mut Option<(mv_proto::StackOp, u32)>,
) -> Vec<ShipCmd> {
    use mv_proto::StackOp;
    let mut out = Vec::new();
    for c in cmds {
        let op = match c {
            ShipCmd::Drop { id } if drop => Some((StackOp::Drop, id)),
            ShipCmd::SellItem { id } => Some((StackOp::Sell, id)),
            ShipCmd::FromStorage { id, ask: true } => Some((StackOp::FromStorage, id)),
            ShipCmd::FromStorageOnto { id, onto } => Some((StackOp::FromStorageOnto(onto), id)),
            // Из трюма в ячейку склада — окно `StorageItem`; со склада в ячейку — перекладка, правая
            // кнопка с `Alt` — всей стопкой без окна.
            ShipCmd::ToStorage { id, cell: Some(c) } if drop && !ship.stored(id) => {
                Some((StackOp::ToStorageAt(c), id))
            }
            _ => None,
        };
        match op {
            Some((op, id)) if ship.stack_item(id).is_some() => *pending = Some((op, id)),
            _ => out.push(c),
        }
    }
    out
}

fn split_sell(cmds: Vec<ShipCmd>, pending: &mut Option<(u8, u32, bool)>) -> Vec<UiCmd> {
    let mut out = Vec::new();
    for c in cmds {
        match c {
            ShipCmd::SellHandGoods { kind, count, store } if count > 1 => {
                *pending = Some((kind, count, store))
            }
            c => out.push(ui_cmd(c)),
        }
    }
    out
}

/// Команда экрана корабля → команда экрана планеты.
/// Идущая «продать всё»: оставшиеся шаги, чего ждёт открытый вопрос, ответ о незаконном товаре (один на всю
/// продажу), продано ли что-то до вопроса (звук `Sound.Sell` в конце).
pub(super) struct SellRun {
    hold_ship: Option<u32>,
    steps: std::collections::VecDeque<ship::SellStep>,
    wait: SellWait,
    illegal: Option<bool>,
    sold: bool,
}

/// Чего ждёт вопрос «продать всё»: сумму, предмет (транклюкатор) или первый незаконный товар.
enum SellWait {
    Total,
    Item(ShipCmd),
    Illegal(ShipCmd),
}

/// Окно-отказ `FormShip.SellOrBuyIn[Pirate]PlanetAndBadRelations` с `<Player>` и `<Planet>`.
fn bad_relation_msg(
    v: &TradeView,
    player: &str,
    res: &mut Res,
    size: (i32, i32),
) -> Option<(MsgBox, Vec<UiCmd>)> {
    let key = if v.pirate {
        "FormShip.SellOrBuyInPiratePlanetAndBadRelations"
    } else {
        "FormShip.SellOrBuyInPlanetAndBadRelations"
    };
    let t = build::lang(&res.cfg, key)
        .unwrap_or_default()
        .replace("<Player>", player)
        .replace("<Planet>", &v.planet);
    MsgBox::open(res, size, &t, Icon::Error, false, false).map(|m| (m, vec![]))
}

/// Экран корабля после щелчка: взято со склада в руку — 26 кораблю экрана (без 29); было
/// действие — экран «строится заново» — 26 кораблю экрана и 29 игроку
/// (`station` — станция, `None` — свой корабль). В окне количества или вживления событие идёт при подтверждении.
fn ship_rebuilt(grid: &mut ship::ShipGrid, station: Option<u32>, acted: bool) -> Option<UiCmd> {
    if grid.scan {
        return None;
    }
    let mode = if std::mem::take(&mut grid.storage_take) {
        mv_proto::form::SHIP_HAND
    } else if acted {
        grid.card_again = true;
        mv_proto::form::SHIP_AGAIN
    } else {
        return None;
    };
    Some(UiCmd::ShipForm {
        ship: station,
        mode,
    })
}

fn ui_cmd(c: ShipCmd) -> UiCmd {
    match c {
        ShipCmd::Install { id, on } => UiCmd::Install { id, on },
        ShipCmd::Place { id, slot } => UiCmd::Place { id, slot },
        ShipCmd::Drop { id } => UiCmd::Drop { id },
        ShipCmd::DropGoods { kind, count } => UiCmd::DropGoods { kind, count },
        ShipCmd::GoodsToStorage {
            kind,
            count,
            cell: Some(cell),
            ..
        } => UiCmd::GoodsStoreAt { kind, count, cell },
        ShipCmd::GoodsToStorage { kind, count, .. } => UiCmd::GoodsToStorage { kind, count },
        ShipCmd::StoredGoodsAt { kind, cell } => UiCmd::StoredGoodsAt { kind, cell },
        ShipCmd::SortStorage(key) => UiCmd::SortStorage(key),
        ShipCmd::GoodsFromStorage {
            kind,
            count,
            onto: Some(target),
            ..
        } => UiCmd::GoodsOnItem {
            kind,
            count,
            target,
            store: true,
        },
        ShipCmd::GoodsFromStorage { kind, count, .. } => UiCmd::GoodsFromStorage { kind, count },
        ShipCmd::Use { id, kind } => UiCmd::UseItem { id, kind },
        ShipCmd::Implant { module, item, .. } => UiCmd::Implant { module, item },
        ShipCmd::ItemOnItem { hand, target } => UiCmd::ItemOnItem { hand, target },
        ShipCmd::HandPut { id, hold } => UiCmd::HandPut { id, hold },
        ShipCmd::PlaceStored { id, slot } => UiCmd::PlaceStored { id, slot },
        ShipCmd::StoreShift { cell } => UiCmd::StoreShift { cell },
        ShipCmd::GoodsOnItem {
            kind,
            count,
            target,
            store,
        } => UiCmd::GoodsOnItem {
            kind,
            count,
            target,
            store,
        },
        ShipCmd::ToStorage {
            id,
            cell: Some(cell),
        } => UiCmd::StoreAt { id, cell },
        ShipCmd::ToStorage { id, .. } => UiCmd::ToStorage { id },
        ShipCmd::FromStorage { id, .. } => UiCmd::FromStorage { id },
        // Одна штука — без окна, вся стопка (`count` больше числа).
        ShipCmd::FromStorageOnto { id, onto } => UiCmd::StackPart {
            id,
            count: u32::MAX,
            op: mv_proto::StackOp::FromStorageOnto(onto),
        },
        ShipCmd::SwapHull { id } => UiCmd::SwapHull { id },
        ShipCmd::RepairAll { hand } => UiCmd::RepairAll { nodes: None, hand },
        ShipCmd::SellItem { id } => UiCmd::SellItem { id },
        ShipCmd::SellGoods { kind, count } => UiCmd::Sell { kind, count },
        ShipCmd::SellStoredGoods { kind, count } => UiCmd::SellStoredGoods { kind, count },
        ShipCmd::DropStoredGoods { kind, count } => UiCmd::DropStoredGoods { kind, count },
        ShipCmd::RepairItem { id } => UiCmd::RepairItem { id, nodes: false },
        ShipCmd::ComplPick { k, install, hand } => UiCmd::ComplPick { k, install, hand },
        ShipCmd::HandBack { id, slot } => UiCmd::HandBack { id, slot },
        ShipCmd::HoldPut { hand, target } => UiCmd::HoldPut { hand, target },
        ShipCmd::AllFromStorage { hand } => UiCmd::AllFromStorage { hand },
        ShipCmd::AllToStorage { hand } => UiCmd::AllToStorage { hand },
        ShipCmd::SellHandGoods { kind, count, store } => {
            UiCmd::SellHandGoods { kind, count, store }
        }
        ShipCmd::Refill { id, n, .. } => UiCmd::Refill { id, n },
    }
}

/// Номер строки товара `Tov<i>` под мышью; недоступная строка тоже считается — у пустой строки своя подсказка
/// «товара нет».
fn tov_under(f: &Form) -> Option<usize> {
    let (x, y) = f.mouse;
    f.nodes
        .iter()
        .filter(|n| n.active && n.clip.has(x, y))
        .find_map(|n| n.name.strip_prefix("Tov")?.parse().ok())
}

/// Шаг кнопки `name` окна количества; `false` — кнопка не шаговая.
fn count_step(c: &mut CountUi, name: &str) -> bool {
    let d = match name {
        "Add" => 1,
        "Sub" => -1,
        _ => return false,
    };
    c.c.step(d);
    count_show(c);
    true
}

/// Ползунок: точка мыши от левого края дорожки `BarRange`.
fn bar_drag(c: &mut CountUi, x: i32) {
    if let Some(id) = c.form.find("BarRange") {
        let r = c.form.nodes[id].rect;
        c.c.drag(x - r.x);
        count_show(c);
    }
}

/// Окно запрета выброса с числом `n`: 1 — `FormShip.NoDrop`, больше — `FormShip.NoDrop<n>`; до «|» в
/// тексте — вид окна битами, без «|» — одна «ОК».
fn no_drop_box(res: &mut Res, size: (i32, i32), n: u8) -> Option<MsgBox> {
    let key = if n > 1 {
        format!("FormShip.NoDrop{n}")
    } else {
        "FormShip.NoDrop".into()
    };
    let t = build::lang(&res.cfg, &key)?;
    let (bits, text) = t.split_once('|').unwrap_or(("1", &t));
    let bits = bits.trim().parse().unwrap_or(1);
    super::script_ask::msg(res, size, text, bits, (0, 0), false)
}

/// Окно отказа, который экран корабля знает сам.
fn ship_refusal(
    ship: &mut ship::ShipGrid,
    res: &mut Res,
    f: &mut Form,
    player: &str,
) -> Option<MsgBox> {
    if let Some(n) = ship.refusal_ban.take() {
        return no_drop_box(res, f.size, n);
    }
    let item = ship.refusal_item.take();
    let sound = std::mem::take(&mut ship.refusal_sound);
    let key = ship.refusal.take()?;
    let mut t = build::lang(&res.cfg, key)?;
    if sound {
        f.events.push(Event::Sound("Sound.NoMoney".into()));
    }
    let icon = if key == "FormShip.TrancMissileWarning" {
        Icon::Warning
    } else if let Some(it) = item {
        let name = super::infoship::plain(&shop::name(&it, &|k| build::lang(&res.cfg, k)));
        t = t
            .replace("<Item>", &format!("<color=255,240,100>{name}</color>"))
            .replace("<Player>", player);
        Icon::Warning
    } else {
        Icon::Error
    };
    MsgBox::open(res, f.size, &t, icon, false, false)
}

/// Подписи и бегунок окна количества.
fn count_show(c: &mut CountUi) {
    let f = &mut c.form;
    let (space, money) = c.c.over();
    let red = [255, 0, 0];
    f.set_text("Count", &c.c.value.to_string());
    f.set_text_color("Count", if space { red } else { [0, 0, 0] });
    f.set_text("Count2", &c.c.value.to_string());
    f.set_text("Sum", &c.c.sum().to_string());
    f.set_text_color("Sum", if money { red } else { [0, 0, 0] });
    let priced = c.c.price > 0.0;
    for (n, on) in [
        ("Kind0", priced),
        ("Count", priced),
        ("Sum", priced),
        ("Kind1", !priced),
        ("Count2", !priced),
    ] {
        f.set_active(n, on);
    }
    f.set_disabled("Ok", !c.c.ok_enabled());
    f.set_disabled("Sub", c.c.value == 0);
    f.set_disabled("Add", c.c.value >= c.c.max);
    // `Max` недоступна, когда значение уже то, что она поставит.
    f.set_disabled("Max", c.c.value == c.c.max_target());
    // Полоса: картинка `2Bar` 261×9 сдвигается — `x = p − 131`, граница заливки идёт за значением; стрелка
    // `BarArrow` — в `x = p + 3`.
    let p = c.c.bar();
    if let Some(bar) = f.find("Bar") {
        let y = f.nodes[bar].pos.1;
        f.move_to("Bar", p - 131, y);
    }
    if let Some(a) = f.find("BarArrow") {
        let y = f.nodes[a].pos.1;
        f.move_to("BarArrow", p + 3, y);
    }
}

/// Значок товара вида `kind`: `Bm.Items.2<имя>`.
/// Пора ли собрать радар повтора заново: впервые, на других сутках, при перемотке назад или
/// через 16 кадров записи; без номера кадра — каждый раз.
fn film_radar_due(last: Option<(u32, u32)>, step: Option<(u32, u32)>) -> bool {
    match (last, step) {
        (Some((d0, f0)), Some((d, f))) => d != d0 || f < f0 || f - f0 >= 16,
        _ => true,
    }
}

pub fn goods_icon_key(kind: u8) -> Option<String> {
    GOODS_ICON
        .get(usize::from(kind))
        .map(|n| format!("Bm.Items.2{n}"))
}

/// Значки товаров по номеру вида 0…7: `GI,Bm.Items.2<имя>`. Не путать
/// с порядком строк торговли (`ROW_GOODS`): раньше таблица шла по строкам, и у техники был значок алкоголя.
pub(crate) const GOODS_ICON: [&str; 8] = [
    "Food",
    "Medicine",
    "Technics",
    "Luxury",
    "Minerals",
    "Alcohol",
    "Arms",
    "Narcotics",
];

/// Прямоугольник последнего активного элемента формы с этим именем.
fn node_rect(f: &Form, name: &str) -> Option<Rect> {
    f.nodes
        .iter()
        .enumerate()
        .rfind(|(id, n)| n.name == name && f.shown(*id))
        .map(|(_, n)| n.rect)
}

/// Левый верхний угол вырезки `w × h` с центром `c`, сдвинутой внутрь прямоугольника `field` (x, y, ширина, высота); поле меньше вырезки — по его левому верхнему углу.
pub fn piece_origin(c: (i32, i32), field: (i32, i32, i32, i32), (w, h): (i32, i32)) -> (i32, i32) {
    let (fx, fy, fw, fh) = field;
    let x = (c.0 - w / 2).min(fx + fw - w).max(fx);
    let y = (c.1 - h / 2).min(fy + fh - h).max(fy);
    (x, y)
}

/// Точка мыши экрана корабля вне окна: не на непрозрачных точках картинок
/// `2LeftShort`, `2Right` / `2RHBg`, `2Use` и не в рамках частей экрана (флагман, зарядка ракет, стрелки трюма, шлюз,
/// «использовать», центр схемы, сервис и склад, форсаж, полоса сообщений, полоса трюма, навыки).
fn ship_outside(f: &Form) -> bool {
    const PICS: [&str; 4] = ["2LeftShort", "2Right", "2RHBg", "2Use"];
    const PARTS: [&str; 13] = [
        "PanelDestr",
        "LoadRocketsInSlots",
        "S_Left",
        "S_Right",
        "GateZone",
        "UseZone",
        "CenterNormalImage",
        "CenterDamageImage",
        "SC_Panel",
        "Forsage",
        "PM_PanelMsg",
        "PanelLH",
        "PanelDS",
    ];
    let (x, y) = f.mouse;
    // У задвинутой панели UsePanel дети UseImage и UseZone остаются активными.
    // Они не должны перехватывать отпускание на фоне слева от корабля.
    let on_pic = f.nodes.iter().enumerate().any(|(id, n)| {
        n.param("Image")
            .is_some_and(|v| PICS.iter().any(|p| v.trim_end().ends_with(p)))
            && f.shown(id)
            && f.opaque_at(id, x, y)
    });
    let in_part = PARTS.iter().any(|p| {
        f.find(p)
            .is_some_and(|id| f.shown(id) && f.nodes[id].clip.has(x, y))
    });
    !on_pic && !in_part
}

/// Элемент формы по пути имён через точку.
fn dotted(f: &Form, path: &str) -> Option<crate::forms::NodeId> {
    if path.is_empty() {
        return None;
    }
    (path.split('.').filter(|s| !s.is_empty())).try_fold(0, |c, seg| f.find_under(c, seg))
}

/// Сколько едет правая панель при открытии экрана корабля и сканера: 16 шагов по 20 мс.
const SCAN_SLIDE_MS: u64 = 320;

/// Точка мыши вне окна сканера: мимо непрозрачных точек схемы и правой панели, стрелок
/// трюма, зоны шлюза и центра корабля.
fn scan_outside(f: &Form) -> bool {
    let (x, y) = f.mouse;
    let on = |name: &str, opaque: bool| {
        f.find(name).is_some_and(|id| {
            f.shown(id) && f.nodes[id].clip.has(x, y) && (!opaque || f.opaque_at(id, x, y))
        })
    };
    !["PanelLeft", "RightOpen"].iter().any(|n| on(n, true))
        && ![
            "S_Left",
            "S_Right",
            "GateZone",
            "CenterNormalImage",
            "CenterDamageImage",
        ]
        .iter()
        .any(|n| on(n, false))
}

/// Место карточки ангара: по центру картинки корабля по горизонтали, сразу под ней — и у своего
/// корабля внизу ангара; не дальше краёв.
fn hangar_card_place(
    screen: (i32, i32),
    at: (i32, i32),
    obj: (i32, i32),
    card: (i32, i32),
) -> (i32, i32) {
    let (px, py) = (at.0 - card.0 / 2, at.1 + obj.1 / 2);
    (
        px.clamp(0, (screen.0 - card.0).max(0)),
        py.clamp(0, (screen.1 - card.1).max(0)),
    )
}
