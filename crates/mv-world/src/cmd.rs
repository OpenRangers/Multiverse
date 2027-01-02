//! Команды игроков и вход в партию.

use crate::look::{HullLook, ShipLook};
use crate::model::*;
use crate::speed::{ENGINE, HULL, TANK};
use serde::{Deserialize, Serialize};

/// Что сделать с отделённой частью стопки ([`Command::StackPart`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StackOp {
    Drop,
    Sell,
    FromStorage,
    /// Со склада на предмет трюма с этим номером: часть сливается с ним,
    /// если годна, иначе — как [`StackOp::FromStorage`].
    FromStorageOnto(u32),
    /// Из трюма в ячейку склада: часть — в ячейку со вставкой, остаток — в
    /// трюме.
    ToStorageAt(i32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Ответ на модальное окно скрипта `id`.
    ScriptAnswer {
        id: u64,
        answer: crate::modal::Answer,
    },
    /// Событие элемента штатного экрана с кодом интерфейса: форма `ML.<form>`, номер элемента в
    /// её описании (`mv_core::ml`), вид кода (`mv_core::ml::PRESS` … `KEY`), клавиша и её модификаторы у `KEY`.
    UiCode {
        form: String,
        node: u32,
        kind: u8,
        key: i32,
        keymod: i32,
        /// У клиента идёт плёнка суток — `IsFilm` кода (W173).
        #[serde(default)]
        film: bool,
        #[serde(default)]
        hand: mv_core::ml::ShipHand,
    },
    /// Лететь в точку своей системы — ровно в неё.
    MoveTo {
        x: f64,
        y: f64,
    },
    /// Щелчок по пустому месту: точка переносится, если последние сутки пути
    /// вышли бы короче 70 ([`World::click_point`]); путь пуст — приказ снимается.
    MoveClick {
        x: f64,
        y: f64,
    },
    /// Лететь к планете своей системы и сесть.
    Land {
        planet: PlanetId,
    },
    /// Лететь к станции своей системы и пристыковаться: `x`, `y` — точка стыковки, смещение от станции (место щелчка).
    /// Отстыковка — `TakeOff`.
    Dock {
        station: ShipId,
        x: f64,
        y: f64,
    },
    /// Взлететь с планеты.
    TakeOff,
    /// Прыгнуть в звезду в пределах прыжка.
    Jump {
        star: StarId,
    },
    /// Прыжок в дыру `hole` своей звезды: приказ «в дыру», точка — место щелчка; уже летим в
    /// неё — лететь в точку. Вход закрыт — отказ.
    Hole {
        hole: u32,
        x: f64,
        y: f64,
    },
    /// Готов (или уже нет) к расчёту дня.
    Ready(bool),
    /// Конец хода без продолжения перелёта: готов, но после этих
    /// суток следующие ждут явного конца хода.
    ReadyNoFlight,
    /// Ответ на самый ранний ждущий оклик: номер ответа окна; применяется в начале
    /// следующего дня.
    HailAnswer {
        answer: u32,
    },
    /// «Прервать»: многодневный перелёт останавливается после
    /// текущих суток — следующие ждут явного конца хода.
    BreakFlight,
    /// Воскрешение после гибели: корпус полный, признак «погиб» снимается.
    Respawn,
    /// Атака щелчком при «всех орудиях»: `pursue` — «атака с преследованием» (как [`Command::Pursue`]),
    /// иначе цель — каждому целому орудию, у которого корабль в дальности, прочим — без цели. «Врага» не ставит.
    Attack {
        target: ShipId,
        pursue: bool,
    },
    /// Снять цели всех орудий и «атаку с преследованием».
    CeaseFire,
    /// Мостик флагмана: разговор мостика.
    BridgeOpen,
    /// «Прыжок» карты галактики, открытой скриптом в режиме 0: приказ «телепорт» к звезде.
    MapTeleport {
        star: StarId,
    },
    /// Дыра флагмана в звезду `star` (выбор на карте после «к карте» мостика).
    BridgeHole {
        star: StarId,
    },
    /// Ручная цель перехватчиков.
    InterceptorTarget {
        target: ShipId,
    },
    /// Купить у собеседника по щелчку `count` единиц товара `kind` на экране товаров «космос».
    ShipTradeBuy {
        kind: u8,
        count: u32,
    },
    /// Продать собеседнику `count` единиц товара `kind`.
    ShipTradeSell {
        kind: u8,
        count: u32,
    },
    /// Выйти с экрана товаров в разговор.
    ShipTradeClose,
    /// Обмен с другим игроком: предложить `count` единиц предмета или товара, 0 — убрать строку.
    ExchangePut {
        lot: crate::shipcmd::exchange::Lot,
        count: u32,
    },
    /// Предложить деньги (при личной казне).
    ExchangeMoney {
        money: u32,
    },
    /// Согласие с обменом в состоянии `rev` или его снятие.
    ExchangeOk {
        rev: u32,
        ok: bool,
    },
    /// Цель орудию места `place`: объект вида `kind` (1 корабль, 2 предмет, 3 астероид, 4 снаряд) с номером
    /// `id`; дальность — на момент команды (`расстояние ≤ дальность`).
    AimWeapon {
        place: u8,
        kind: u8,
        id: u32,
    },
    /// Снять цель орудия места `place`.
    ClearWeaponTarget {
        place: u8,
    },
    /// Снять цели всех орудий («-» цифрового блока); преследование остаётся.
    ClearTargets,
    /// «Атака с преследованием» корабля `target` (поле галактики 38): в начале суток игрока — приказ следовать на
    /// дистанции выстрела и цели орудиям в дальности (`joint.rs`).
    Pursue {
        target: ShipId,
    },
    /// Снять «атаку с преследованием»; приказ следовать за её целью — пустой.
    PursueStop,
    /// Приказ по кораблю щелчком: вид 0 «рядом», 1 «на дистанции выстрела», 2 «атака с
    /// преследованием», 3 — по отношению цели к игроку.
    Follow {
        target: ShipId,
        mode: u8,
    },
    /// Купить или продать товар `kind` (0…7) на планете.
    BuyGoods {
        kind: u8,
        count: u32,
    },
    SellGoods {
        kind: u8,
        count: u32,
    },
    /// Купить предмет магазина планеты или продать свой предмет — с корабля или со склада места.
    BuyItem {
        id: u32,
    },
    /// Экран магазина снаряжения открыт или его сетка построена заново: магазин места
    /// раскладывается порядком ячеек.
    ShopOpen,
    /// Один предмет из общей продажи трюма или склада.
    SellAllItem {
        id: u32,
    },
    SellItem {
        id: u32,
    },
    /// Поставить предмет из трюма или со склада места в место `slot` (орудие — место орудий 0…4, артефакт — место
    /// артефактов 0…3; у видов 43…49 номер не важен); занятое место — замена.
    Place {
        id: u32,
        slot: u8,
    },
    /// Выбросить через шлюз.
    Drop {
        id: u32,
    },
    /// Часть стопки: отделить `count`
    /// единиц от стопки `id` (трюм или склад места) и выбросить, продать или взять со склада в трюм.
    StackPart {
        id: u32,
        count: u32,
        op: StackOp,
    },
    /// Выбросить через шлюз `count` единиц товара `kind`.
    DropGoods {
        kind: u8,
        count: u32,
    },
    /// Применить предмет — панель «использовать».
    UseItem {
        id: u32,
        #[serde(default)]
        hand: mv_core::ml::ShipHand,
    },
    /// Вживить микромодуль `module` из трюма в предмет `item`.
    Implant {
        module: u32,
        item: u32,
    },
    /// Склад места: положить с корабля, взять в трюм, заменить корпус корпусом со склада.
    ToStorage {
        id: u32,
    },
    FromStorage {
        id: u32,
    },
    SwapHull {
        id: u32,
    },
    /// Товар на склад места и со склада в трюм: `count` штук вида `kind`.
    GoodsToStorage {
        kind: u8,
        count: u32,
    },
    GoodsFromStorage {
        kind: u8,
        count: u32,
    },
    /// Продать `count` штук товара `kind` прямо со склада места:
    /// сделка с рынком места, как из трюма; трюм не меняется.
    SellStoredGoods {
        kind: u8,
        count: u32,
    },
    /// Выбросить `count` штук товара `kind` прямо со склада места: склад есть только на планете и у
    /// станции, там выброшенное уничтожается, денег нет.
    DropStoredGoods {
        kind: u8,
        count: u32,
    },
    /// Необитаемая планета: зонд трюма `item` на орбиту `orbit` (свой,
    /// стоявший там, — в трюм), свой зонд с орбиты в трюм, открытая находка клетки сетки `col`, `row` — игроку.
    ProbeToOrbit {
        item: u32,
        orbit: u8,
    },
    ProbeFromOrbit {
        orbit: u8,
    },
    /// Зонд с орбиты `from` на орбиту `to`, стоявший на `to` — в трюм; `from = to`
    /// — зонд вернулся из руки на свою орбиту (в конец списка зондов).
    ProbeSwap {
        from: u8,
        to: u8,
    },
    /// Зонд трюма `item` уложен в ячейку полосы зондов: в конец списка снаряжения, цель снята.
    ProbeLay {
        item: u32,
    },
    TakeFind {
        col: u8,
        row: u8,
    },
    /// Полный ремонт надетого и корпуса одной суммой. `nodes` — ответ на вопрос об орудиях «за
    /// узлы»: `None` — вопроса не было, `Some(false)` — без них. `hand` —
    /// предмет в руке: не чинится, а после починки сам встаёт на место.
    RepairAll {
        nodes: Option<bool>,
        hand: Option<u32>,
    },
    /// Надеть (`on`) или снять предмет.
    Install {
        id: u32,
        on: bool,
    },
    /// Починить корпус или предмет за деньги.
    RepairHull,
    RepairItem {
        id: u32,
        /// Ответ «да» на вопрос об узлах у орудия «за узлы» (`FormShip.RepairMsgEnoughNode`).
        nodes: bool,
    },
    /// Заправиться до полного бака.
    Refuel,
    /// Слот 3 «зарядка / заправка» экрана корабля: `n` единиц топлива баку или цистерне либо
    /// зарядов ракетному орудию `id`.
    Refill {
        id: u32,
        n: u32,
    },
    /// «Зарядить все»: ракетные орудия на местах (`hold` — в трюме), кроме `except` (предмет в руке).
    LoadAll {
        hold: bool,
        except: Option<u32>,
    },
    /// Окно маскировки «хамелеон»: `None` — выключить, `Some(с)` — включить серию `с` 0…2.
    Chameleon {
        series: Option<u8>,
    },
    /// Открыть экран правительства планеты: сдаётся готовое задание.
    GovOpen,
    /// «Есть ли для меня специальное задание?»: мир не меняется, ответ — отказ или предложение.
    QuestAsk,
    /// «Я берусь за это задание» с уровнем торга −1 («полегче»), 0, +1 («потруднее»).
    QuestAccept {
        haggle: i8,
    },
    /// «Мне надо подумать»: мир не меняется.
    QuestDecline,
    /// «Отказываюсь выполнять это задание»: только планетный квест — запись «отвергнуто
    /// навсегда», правительство его больше не предлагает.
    QuestClose,
    /// Планетарный бой правительства: «Я берусь» с видом поддержки 1 (без поддержки),
    /// 2 (подкрепление), 3 (бомбардировка) — заявка на бой.
    RobotTake {
        support: u8,
    },
    /// Отказ от этого боя.
    RobotClose,
    /// Отказ от всех боёв (подтверждённый).
    RobotRejectAll,
    /// Ответ после сдачи: «нормально» или «в тюрьму».
    RobotSurrender {
        prison: bool,
    },
    /// Взятка правительству планеты.
    GovBribe,
    /// Купить карту соседнего созвездия: место созвездия и цена из показанного вопроса.
    GovBuyMap {
        place: usize,
        price: i64,
    },
    /// Поручиться за заключённого `ship`.
    GovBail {
        ship: ShipId,
        price: i64,
    },
    /// Клиент сам вернулся в главное меню правительства: собрать его заново.
    GovMenu,
    /// Ответ «в тюрьму» на приветствии «тюрьма»: арест и тюремный квест.
    GoToPrison,
    /// «Далее» после выхода из тюрьмы: `GovAfterPrisonNext` и главное меню.
    PrisonContinue,
    /// Ролик заявки скрипта у игрока кончился: `shown` — показан до конца (итог
    /// 2), иначе — не показан (3).
    VideoDone {
        shown: bool,
    },
    /// «Поднять навык» `skill` (0 точность … 5 лидерство) за свободный опыт.
    RaiseSkill {
        skill: u8,
    },
    /// Удалить сообщение игрока с ключом `key`.
    DeleteMessage {
        key: String,
    },
    /// Удалить сообщение номер `index` списка игрока с ключом `key`.
    DeleteMessageAt {
        index: usize,
        key: String,
        /// Отпечаток сообщения ([`crate::party::message_ident`]), 0 — нет: список сменился, ключа нет — по нему.
        ident: u32,
    },
    /// Сообщение номер `index` с ключом `key` прочитано: у вида 6 день := текущий.
    ReadMessage {
        index: usize,
        key: String,
        ident: u32,
    },
    /// Экран наград: поменять местами награды `i`, `j` своего корабля.
    RewardsSwap {
        i: u32,
        j: u32,
    },
    /// Экран наград: число видимых := `n` (1…длина списка).
    RewardsVisible {
        n: u32,
    },
    /// Журнал открыт: новости по месту.
    JournalOpen,
    /// Запись в журнал с текущим днём.
    JournalAdd {
        text: String,
    },
    /// Удалить запись журнала номер `index`.
    JournalDelete {
        index: usize,
    },
    /// Очистить журнал (`Ctrl+Delete` на странице журнала).
    JournalClear,
    JournalNewsClear,
    /// Скан корабля `target`: только проверки, мир не меняется.
    Scan {
        target: ShipId,
    },
    /// Скан правой кнопкой: свой порядок проверок, себя и свой транклюкатор — всегда.
    ScanRight {
        target: ShipId,
    },
    /// Щелчок по диску звезды: лететь ровно в точку, «преследование» не снимается.
    MoveStar {
        x: f64,
        y: f64,
    },
    /// Щелчок по своему кораблю: приказа нет, «преследование» снято.
    Stop,
    /// Открыть разговор на станции, к которой пристыкован корабль.
    TalkOpen,
    /// Ответ `id` текущего разговора на станции.
    TalkAnswer {
        id: u32,
    },
    /// Закрыть разговор на станции (мир не меняется).
    TalkClose,
    /// Итог экрана выбора лица при смене подданства на пиратской базе: выбор
    /// (раса, портрет, имя) или отказ (`None`); разговор должен ждать экрана (выход `face`).
    ChangeNation {
        pick: Option<crate::talk::NationPick>,
    },
    /// Запустить текстовый квест задания вида 2 на планете-цели.
    QuestRun,
    /// Поговорить с кораблём `ship` по щелчку; ответы — [`Command::HailAnswer`].
    ShipTalk {
        ship: ShipId,
    },
    /// Закрыть разговор с кораблём («выход»).
    ShipTalkClose,
    /// Голос за ответ `id` окна квеста: номер перехода, «далее» (−1), исход (−2).
    QuestVote {
        id: i32,
    },
    /// Клавиши экрана системы: форсаж вкл/выкл (`F`).
    Afterburner {
        on: bool,
    },
    /// Подбор предметов: `all` — все, что захват может взять (`Num .`), иначе в зоне захвата (`Num 0`).
    PickupToggle {
        all: bool,
    },
    /// Щелчок по предмету в космосе: захват может его взять — поставить в список подбора или
    /// снять (повторный щелчок).
    PickupItem {
        item: u32,
    },
    /// Двойной щелчок по предмету: захват может его взять — первым в список подбора, даже если он
    /// уже отмечен.
    PickupFirst {
        item: u32,
    },
    /// Запомнить цены (`Insert`): видимых планет и станций, или одного места `obj` (правый щелчок; станция — с битом
    /// корабля).
    RememberPrices {
        obj: Option<u32>,
    },
    /// Убрать сообщения о ценах (`F11`), а если их нет — все удаляемые.
    ClearGoodsMessages,
    /// Заметка игрока: сообщение вида 7 с текстом.
    UserNote {
        text: String,
        /// Ссылка `GOODS <n>` «запомнить» поиска; 0 — без ключа.
        #[serde(default)]
        goods: u32,
    },
    /// Комплектация `k` 0…9: запомнить; выбрать (`install` — надеть). `hand` — предмет в руке: в
    /// наборах не участвует и остаётся в руке.
    ComplSave {
        k: u8,
        hand: Option<u32>,
    },
    ComplPick {
        k: u8,
        install: bool,
        hand: Option<u32>,
    },
    /// Склад места по ячейкам: предмет `id` — с корабля или с этого
    /// склада — в ячейку `cell` (занята — вставка со сдвигом).
    StoreAt {
        id: u32,
        cell: i32,
    },
    /// Товар из трюма — `count` штук вида `kind` — в ячейку `cell` склада (слитая запись переезжает в `cell`).
    GoodsStoreAt {
        kind: u8,
        count: u32,
        cell: i32,
    },
    /// Запись товара склада вида `kind` — в ячейку `cell`.
    StoredGoodsAt {
        kind: u8,
        cell: i32,
    },
    SortStorage(mv_core::ml::StorageSort),
    /// Предмет «из руки» `hand` (трюм, артефакты или склад места) отпущен на предмет корабля `target`.
    ItemOnItem {
        hand: u32,
        target: u32,
    },
    /// Товар вида `kind` из трюма — `count` штук — отпущен на предмет корабля `target`. `store` — товар со склада места (взят в руку со склада): см. `shipcmd/on_item.rs`.
    GoodsOnItem {
        kind: u8,
        count: u32,
        target: u32,
        store: bool,
    },
    /// Экран вида `form` (`act_screens::FORM_*`) открыт или закрыт: события 24 / 25 игроку.
    Form {
        form: u8,
        open: bool,
    },
    /// Экран корабля `ship`: `mode` — `act_screens::SHIP_FORM_*` (события 24…29).
    ShipForm {
        ship: u32,
        mode: u8,
    },
    /// Экран сканера корабля `ship` закрыт — 25 сканируемому.
    ScanClose {
        ship: u32,
    },
    /// Карточка под курсором: `kind` — `act_screens::CARD_*`, `id` — предмет, сведения,
    /// корабль или звезда, `ship` — корабль экрана, `place` — ссылка скрипта места (планета, станция, звезда) или 0.
    Card {
        kind: u8,
        id: u32,
        ship: u32,
        place: u32,
    },
    /// В руке предмет `hand` (0 — нет) или товар `goods` (`count` штук) на экране корабля `ship`: подсветка целей, ответ — `Player::usable`.
    Usability {
        ship: u32,
        hand: u32,
        goods: u8,
        count: u32,
    },
    /// Своя цель на карте: объект `obj` (ссылка скрипта) под курсором; `click` — щелчок.
    CustomTarget {
        obj: u32,
        click: bool,
    },
    /// Очередной предмет «Продать всё из трюма» на экране станции или дрона.
    SellHoldItem {
        ship: ShipId,
        id: u32,
    },
    /// Правая кнопка по своему транклюкатору в ангаре. С Ctrl — на склад.
    HangarDrone {
        ship: ShipId,
        pack: bool,
    },
    /// Новое имя своего транклюкатора, чей экран корабля открыт.
    RenameDrone {
        name: String,
    },
    /// Посадка по щелчку. Смещение от центра планеты в координатах мира.
    LandAt {
        planet: PlanetId,
        x: f64,
        y: f64,
    },
    /// Транклюкатор `id` лёг из руки в ячейку трюма экрана корабля (`hold`) или склада места — меняется хозяин дрона
    /// внутри; кнопки «всё из трюма на склад» и «всё со склада в трюм» его не шлют.
    HandPut {
        id: u32,
        hold: bool,
    },

    /// Предмет корабля `id` прошёл через руку и вернулся: в
    /// конец списка, орудие без цели. `slot` — место, с которого он снят: предмет уже не надет, а место свободно —
    /// встаёт туда.
    HandBack {
        id: u32,
        slot: Option<u8>,
    },
    /// Предмет из руки `hand` на предмет трюма `target` после отказа в вопросе о переливе или вживлении: события 19 и 20, затем в трюм — без перелива и вживления.
    HoldPut {
        hand: u32,
        target: u32,
    },
    /// «Всё со склада места в трюм» и «всё из трюма на склад»; `hand` —
    /// рука, она не участвует.
    AllFromStorage {
        hand: mv_core::ml::ShipHand,
    },
    AllToStorage {
        hand: mv_core::ml::ShipHand,
    },
    /// Продать `count` штук товара из руки; `store` — взят со склада места.
    SellHandGoods {
        kind: u8,
        count: u32,
        store: bool,
    },
    /// Правая кнопка по ячейке склада: предмет склада `id` — на место `slot`, прежний предмет места —
    /// на склад, в ячейку взятого.
    PlaceStored {
        id: u32,
        slot: u8,
    },
    /// Ячейка `cell` склада места опустела после правой кнопки: номера после неё — на −1.
    /// Занята — ничего.
    StoreShift {
        cell: i32,
    },
    Cheat {
        call: mv_core::cheat::Call,
        arcade: Option<crate::cheat::InArcade>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum Reject {
    #[error("нет такого игрока")]
    NoPlayer,
    #[error("нет такого окна скрипта")]
    NoScriptAsk,
    #[error("корабль на планете — сначала взлёт")]
    Landed,
    #[error("корабль не на планете")]
    NotLanded,
    #[error("корабль в гипере")]
    InHyper,
    #[error("нет такой планеты в этой системе")]
    NoPlanet,
    #[error("нет такой звезды")]
    NoStar,
    #[error("звезда дальше прыжка")]
    OutOfRange,
    #[error("не хватит топлива")]
    NoFuel,
    #[error("корабль уже уходит в прыжок")]
    Jumping,
    #[error("корабль погиб — сначала воскрешение")]
    Dead,
    #[error("корабль цел — воскрешать некого")]
    NotDead,
    /// Спасательная капсула ещё не доставлена, а спасти её есть кому.
    #[error("капсулу везёт товарищ — воскрешение после доставки")]
    WaitCapsule,
    #[error("нет такого корабля")]
    NoTarget,
    #[error("цель не в космосе этой звезды")]
    TargetAway,
    #[error("свой корабль атаковать нельзя")]
    OwnShip,
    #[error("на этой планете нет рынка")]
    NoMarket,
    #[error("не хватает денег")]
    NoMoney,
    #[error("не хватает места в трюме")]
    NoSpace,
    #[error("нет столько товара")]
    NoGoods,
    #[error("нет такого предмета")]
    NoItem,
    #[error("корпуса не покупаются и не продаются")]
    Hull,
    #[error("не нужно: всё и так полное и целое")]
    NotNeeded,
    #[error("этот предмет не чинится")]
    NotRepairable,
    #[error("сломанный предмет не надеть")]
    Broken,
    #[error("нет свободного места для этого предмета")]
    NoSlot,
    #[error("трюм перегружен — сначала продать груз")]
    Overloaded,
    #[error("этот предмет нельзя выбрасывать и продавать")]
    NoDrop,
    #[error("последний двигатель выбросить нельзя")]
    LastEngine,
    #[error("последний топливный бак выбросить нельзя")]
    LastTank,
    #[error("планета плохо относится к кораблю")]
    BadRelation,
    #[error("технология не позволяет чинить этот предмет")]
    TooAdvanced,
    #[error("не хватает узлов")]
    NoNodes,
    /// Не хватает узлов на починку орудия «за узлы» (`FormShip.RepairMsgNeedNode`): сколько ещё нужно.
    #[error("{0}")]
    NeedNodes(i64),
    /// Вопрос перед починкой орудия «за узлы» (`FormShip.RepairMsgEnoughNode`): узлы и номер предмета.
    #[error("{0} {1}")]
    AskNodes(i64, u32),
    /// Вопрос полного ремонта об орудиях «за узлы»: узлы на сумму их цен.
    #[error("{0}")]
    AskAllNodes(i64),
    /// Полный ремонт: узлов не хватает (`FormShip.RepairMsgAllNeedNode`) — сколько нужно всего.
    #[error("{0}")]
    AllNeedNodes(i64),
    #[error("здесь нет лицензии на починку этого предмета")]
    NoLicense,
    #[error("правительство не предлагает этого задания")]
    NoQuest,
    #[error("навык уже наибольший")]
    SkillMax,
    #[error("не хватает опыта")]
    NoExp,
    #[error("это сообщение удалить нельзя")]
    KeepMessage,
    #[error("корабль не пристыкован к станции")]
    NotDocked,
    #[error("это не станция")]
    NotStation,
    #[error("нет такой дыры в звезде")]
    NoHole,
    #[error("вход в дыру закрыт")]
    HoleClosed,
    #[error("прыжки запрещены (NoJump)")]
    NoJump,
    #[error("мостика нет: не флагман, гипер или мало энергии")]
    NoBridge,
    #[error("станция в гиперпространстве")]
    RuinInHyperSpace,
    #[error("скорость корабля нулевая (Help.Speed0)")]
    Speed0,
    #[error("стыковка запрещена (Help.LandingCancelScript)")]
    LandingCancelScript,
    #[error("пиратская станция не принимает (Help.LandingCancelPirate)")]
    LandingCancelPirate,
    #[error("станция враждебна (Help.LandingCancelWar)")]
    LandingCancelWar,
    #[error("разговора на станции нет")]
    NoTalk,
    #[error("ролик не ждёт этого игрока")]
    NoVideo,
    /// Заявка скрипта ждёт открытия экрана: «конец хода», ремонт, заправка и взлёт заперты.
    #[error("ждёт заявка скрипта")]
    ScriptWait,
    /// Взлёт не принят: корабль под замком приказов скрипта. Без сообщения. Им же отвечает
    /// «конец хода» у базы `CB` при назначенном перелёте.
    #[error("приказы корабля заперты скриптом")]
    OrderLock,
    #[error("«война» с планетой: правительство ведёт в тюрьму — взлёт и конец хода заперты")]
    PrisonLock,
    #[error("нет такого ответа")]
    NoAnswer,
    /// Голос не участника текстового квеста.
    #[error("вы не участвуете в этом квесте")]
    QuestNotMember,
    #[error("идёт другой текстовый квест, дождитесь его окончания")]
    QuestBusy,
    /// Команда севшего, кроме голоса в тюремном квесте.
    #[error("вы в тюрьме: сначала тюремный квест")]
    InPrison,
    #[error("сначала ответ на оклик")]
    HailFirst,
    #[error("со станцией так не говорят — к ней стыкуются")]
    TalkStation,
    #[error("корабль говорит с другим игроком")]
    TalkBusy,
    #[error("с этим кораблём не поговорить (Help.TalkImpossible)")]
    TalkImpossible,
    #[error("пустая запись журнала")]
    EmptyRecord,
    #[error("этот корабль сканировать нельзя (Help.ScanImpossible)")]
    ScanImpossible,
    #[error("корабль дальше радара (Help.ScanOutRange)")]
    ScanOutRange,
    #[error("сканер не пробивает защиту (Help.ScanPowerLow)")]
    ScanPowerLow,
    /// Правая кнопка: сканер пробивает, но читать корабль нельзя — подсказки нет.
    #[error("сканер этот корабль не читает")]
    ScanRefused,
    #[error("этот корабль целью не взять")]
    TargetForbidden,
    #[error("только в обычном космосе (FormShip.UseOnlyInSpace)")]
    OnlyInSpace,
    /// Выпуск транклюкатора: ангар его не принимает — место, мостик, ждущий бой аркады, нет свободного места, — или
    /// игрок в гипере.
    #[error("транклюкатор здесь не выпустить (FormShip.NotUseTranclucator)")]
    NoHangarPlace,
    #[error("у предмета нет применения")]
    NoUse,
    /// Запрет экрана корабля станции: имя предмета.
    #[error("{0}")]
    RuinItem(String),
    /// Маяк разряжен: сколько суток до заряда 100 — `<Count>`.
    #[error("{0}")]
    TransmitterLow(u32),
    #[error("посадка на эту планету запрещена")]
    PlanetClosed,
    #[error("условие чит-кода не выполнено")]
    CheatMiss,
    #[error("правительство предлагает уже другую карту или цену")]
    OfferChanged,
    /// Корпус: игрок согласился на покупку, а денег теперь хватает лишь на замену, или наоборот.
    #[error("Казна изменилась, и корпус продаётся уже на других условиях. Выберите его ещё раз.")]
    DealChanged,
}

pub(crate) const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];

/// Деньги рейнджера в мире без уровня сложности — только для тестов (`tiny`); вошедший получает деньги по уровню `L1`.
pub const STARTER_MONEY: u32 = 2000;

pub(crate) fn starter_gear(rules: &crate::balance::Balance, next_item: &mut u32) -> Gear {
    let mut item = |kind: u8, size: i32| {
        let id = *next_item;
        *next_item = next_item.wrapping_add(1);
        GearItem {
            kind,
            size,
            tech: 1,
            installed: true,
            condition: 100.0,
            id,
            ..GearItem::default()
        }
    };
    let mut hull = item(HULL, rules.founding.hull);
    hull.hp = hull.size;
    let mut engine = item(ENGINE, rules.founding.engine);
    engine.speed = rules.founding.speed;
    engine.jump = JUMP_RANGE as u8;
    engine.out = 100;
    let mut tank = item(TANK, rules.founding.tank);
    tank.fuel = u32::from(rules.founding.capacity);
    tank.cap = rules.founding.capacity;
    Gear {
        equipment: vec![hull, engine, tank],
        health: vec![0.0; 24],
        ..Gear::default()
    }
}

impl World {
    pub fn free_ship_named(&self, name: &str) -> Option<ShipId> {
        let find = |same: &dyn Fn(&str) -> bool| {
            self.player_ships_free
                .iter()
                .copied()
                .find(|sid| self.ships.get(sid).is_some_and(|s| same(&s.name)))
        };
        let low = name.to_lowercase();
        find(&|n| n == name).or_else(|| find(&|n| n.to_lowercase() == low))
    }

    /// Вход игрока. Тот же `name` — тот же игрок (переподключение). Первым игрокам отдаются корабли игроков слепка —
    /// сначала корабль с тем же именем, иначе первый свободный, — следующим — новые корабли рейнджеров у первой
    /// планеты стартовой звезды.
    pub fn join(&mut self, name: &str) -> PlayerId {
        if let Some(id) = (self.players.values().find(|p| p.name == name)).map(|p| p.id) {
            self.shop_kept(id);
            return id;
        }
        let id = self.players.keys().next_back().map_or(1, |k| k + 1);
        let ship = if let Some(sid) = self.free_ship_named(name).or_else(|| {
            self.player_ships_free
                .iter()
                .copied()
                .find(|sid| self.ships.contains_key(sid))
        }) {
            self.player_ships_free.retain(|&s| s != sid);
            sid
        } else {
            let sid = self.new_ranger(name, id);
            // Новый корабль — рейнджер галактики с отношениями по таблице рас.
            self.register_ranger(sid);
            sid
        };
        if let Some(s) = self.ships.get_mut(&ship) {
            s.player = Some(id);
            s.human = true;
        }
        let (hail_days, silent_days) = if self.local_ship == Some(ship) {
            self.saved_hail.take().unwrap_or_default()
        } else {
            (0, 0)
        };
        self.players.insert(
            id,
            Player {
                id,
                name: name.to_string(),
                ship,
                ready: false,
                auto: false,
                autopilot: false,
                dead: None,
                death: (0, false),
                death_planet: String::new(),
                death_factions: Vec::new(),
                money_seen: 0,
                wallet_rest: 0,
                hail_days,
                silent_days,
                hailed_today: false,
                visited: None,
                shop_seen: None,
                shop_left: None,
                gov_said: None,
                offer_day: None,
                hull_note: None,
                one_day: false,
                one_day_ready: false,
                talk: None,
                station: None,
                ship_talk: None,
                talk_sound: None,
                talk_handed: false,
                talk_repair: None,
                ship_screen: None,
                ship_screen_was: None,
                prison_offer: None,
                war_landing: None,
                surrender_on: None,
                prison_exit: None,
                escape_day: None,
                film_act: 0,
                day_act: [0, 0],
                day_anchor: None,
                day_anchor_to: None,
                usable: Vec::new(),
                custom_target: None,
                custom_hint: None,
                screens: Default::default(),
                takeoff_day: None,
                locked_takeoff: false,
                locked_click: None,
            },
        );
        self.party_join(id);
        self.note_prison_landing(ship);
        // Экран корабля показывает места по номерам: нормализация при входе.
        self.normalize_places(ship);
        self.own_bind();
        id
    }

    /// Новый корабль рейнджера игрока `id` у первой планеты стартовой звезды: снаряжение новичка, стартовые деньги.
    fn new_ranger(&mut self, name: &str, id: PlayerId) -> ShipId {
        let sid = self.take_ship_id();
        let gear = starter_gear(&self.rules.balance, &mut self.ai.next_item_id);
        let list_pos = self.next_list_pos;
        self.next_list_pos += 1;
        let star = self.start_star;
        let (x, y) = self.stars[&star]
            .planets
            .first()
            .and_then(|p| self.planets.get(p))
            .map(|p| p.pos_at(0.0))
            .unwrap_or((0.0, 0.0));
        let race = (id as usize + 2) % RACES.len();
        let off = self.rules.balance.founding.distance
            + self.rules.balance.founding.step * f64::from(id % self.rules.balance.founding.slots);
        self.ships.insert(
            sid,
            Ship {
                id: sid,
                name: name.to_string(),
                ship_type: 1,
                owner: 0,
                race: race as i32,
                star,
                x: x + off,
                y: y + off,
                angle: 0.0,
                speed: f64::from(self.rules.balance.founding.speed),
                graph: format!("Ship.{}.Ranger", RACES[race]),
                order: Order::none(),
                planet: None,
                hyper: false,
                from_star: 0,
                seed: sid.wrapping_mul(0x9E37_79B9) ^ 0x5352_3248,
                list_pos,
                afterburner: false,
                collision_radius: self.rules.balance.birth_scale.radius,
                human: true,
                gear: gear.into(),
                player: None,
                look: ShipLook {
                    label: 255,
                    hull: Some(HullLook {
                        weight: self.rules.balance.founding.hull,
                        kind: 0,
                        owner: race as u8,
                        flagship: 0,
                    }),
                    ..ShipLook::default()
                },
                docked: None,
                market: None,
                shop: Vec::new(),
                ai: crate::aidata::AiShip {
                    // Деньги по уровню `L1`: `Д` без дроби строки «раса·5+характер» —
                    // расы и характера вход не знает.
                    money: self.start_money() as u32,
                    nation_days: Some(Vec::new()),
                    invest_days: [self.rules.balance.founding.investment; 12],
                    war_op_day: self.rules.balance.founding.war,
                    policies: [self.day as i32, 0, 0, 0],
                    health: crate::health::Health {
                        immunity: self.rules.balance.founding.immunity,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            },
        );
        // Положение — сразу, а не с концом первых суток: иначе до них у нового игрока положение 0
        // («доминатор»), и все корабли и станции относятся к нему как к врагу (отношение 0).
        let standing = self.ships.get(&sid).and_then(|s| self.standing_of(s));
        if let (Some(v), Some(s)) = (standing, self.ships.get_mut(&sid)) {
            s.ai.standing = v;
        }
        sid
    }

    /// Исполнить команду игрока. Приказы движения ложатся задачей кораблю и исполняются расчётом дня; атака — целью
    /// орудий с начала суток звезды (`crate::targets`); команды на планете исполняются сразу (`crate::planetcmd`).
    pub fn apply(&mut self, player: PlayerId, cmd: &Command) -> Result<(), Reject> {
        if let Command::ScriptAnswer { id, answer } = cmd {
            let r = self.modal_answer(player, *id, answer);
            self.script_requests();
            self.settle_accounts();
            self.ach_sweep();
            return r;
        }
        // Окно скрипта без ответа откатывает команду и ставит её в ожидание (`crate::modal`).
        self.apply_modal(player, cmd)
    }

    /// Звезда перелёта с базы `CB` назначена, корабль стоит: конца хода на стоянке нет. Сам взлёт
    /// требует расчёта суток: до него корабль ещё у базы, а `plan_shuffle` уже ведёт в гипер.
    pub(crate) fn waits_shuffle(&self, sid: ShipId) -> bool {
        self.ships.get(&sid).is_some_and(|s| {
            s.ai.route_star != 0
                && !s.hyper
                && s.order.kind != OrderKind::TakeOff
                && (s.docked.is_some() || s.planet.is_some())
        })
    }

    /// Команда без окон (её повторяет и ответ на окно).
    pub(crate) fn apply_plain(&mut self, player: PlayerId, cmd: &Command) -> Result<(), Reject> {
        let queued = self.requests_before();
        self.keep_measures = false;
        self.counted = (self.players.get(&player))
            .and_then(|p| self.ships.get(&p.ship))
            .map(|s| Box::new((s.id, s.gear.clone(), s.ai.cargo)));
        self.hull_window_closed(player);
        let r = self.apply_cmd(player, cmd);
        let keep = std::mem::take(&mut self.keep_measures);
        let before = self.counted.take();
        if r.is_ok() {
            // Снаряжение или груз другие — скорость и показатели сразу, а не с новыми сутками; кроме действий, у которых
            // пересчёта нет.
            if let Some(b) = &before
                && !keep
                && self.uncounted(b)
            {
                self.refresh_without_slots(b.0);
            }
            self.drop_far_jump(player);
            self.recheck_takeoff(player);
        }
        // `PlayerBridge` из кода скрипта — экран мостика заново после кода.
        self.bridge_refresh();
        // Заявки скриптов из кода команды ждут открытия экрана, дождавшиеся — выдаются.
        self.requests_after(player, cmd, &queued);
        self.script_requests();
        // Трата или доход по команде — в казну партии, у всех игроков кошелёк по казне.
        self.settle_accounts();
        self.ach_sweep();
        r
    }

    pub(crate) fn uncounted(&self, b: &(ShipId, ShipGear, [CargoSlot; 8])) -> bool {
        (self.ships.get(&b.0)).is_some_and(|s| s.gear != b.1 || s.ai.cargo != b.2)
    }

    /// Приказ «прыжок», до звезды которого корабль больше не достаёт — сняли или заменили бак, двигатель, — снимается. Абсолютный приказ скрипта не трогается.
    pub(crate) fn drop_far_jump(&mut self, player: PlayerId) {
        let Some(s) = self
            .players
            .get(&player)
            .and_then(|p| self.ships.get(&p.ship))
            .filter(|s| s.order.kind == OrderKind::Jump && !s.hyper)
            .filter(|s| !s.ai.absolute && s.ai.script_absolute == 0)
        else {
            return;
        };
        let near = self
            .star_dist(s.star, s.order.obj)
            .is_some_and(|d| self.jump_reaches(s, d) && self.fuel_enough(s, d));
        let id = s.id;
        if !near && let Some(s) = self.ships.get_mut(&id) {
            s.order = Order::none();
        }
    }

    /// «Конец хода» на карте системы: у корабля в обычном космосе с расчётной скоростью ровно 0 снимается любой приказ, телепорт тоже; под
    /// замком приказов скрипта — остаётся. Сутки, которые идут без нажатия, этого не делают.
    fn drop_stuck_order(&mut self, sid: ShipId) {
        let stuck = (self.ships.get(&sid)).is_some_and(|s| {
            s.order.kind != OrderKind::None
                && crate::targets::in_space(s)
                && self.day_speed(s) == 0.0
        });
        if stuck && self.give_order(sid, Order::none()) {
            let s = self.ships.get_mut(&sid).expect("корабль игрока есть");
            s.ai.absolute = false;
        }
    }

    fn apply_cmd(&mut self, player: PlayerId, cmd: &Command) -> Result<(), Reject> {
        let p = self.players.get(&player).ok_or(Reject::NoPlayer)?;
        let sid = p.ship;
        // Координаты карты должны помещаться в знаковые целые. NaN и бесконечность
        // не должны попасть в приказ, расчёт пути и JSON сохранения.
        if let Command::MoveTo { x, y }
        | Command::MoveClick { x, y }
        | Command::MoveStar { x, y }
        | Command::LandAt { x, y, .. }
        | Command::Dock { x, y, .. }
        | Command::Hole { x, y, .. } = cmd
            && [*x, *y]
                .iter()
                .any(|v| !v.is_finite() || v.abs() > f64::from(i32::MAX))
        {
            return Err(Reject::OutOfRange);
        }
        // Итог ролика заявки — до всех замков: ролик уже на экране.
        if let Command::VideoDone { shown } = cmd {
            return self.video_done(player, *shown);
        }
        if let Command::UiCode {
            form,
            node,
            kind,
            key,
            keymod,
            film,
            hand,
        } = cmd
        {
            let run = |w: &mut Self| w.ui_code_cmd(sid, form, *node, *kind, (*key, *keymod), *film);
            return if form == "Ship" {
                self.with_hand(sid, *hand, run)
            } else {
                run(self)
            };
        }
        // Погибший принимает только воскрешение.
        match (p.dead.is_some(), cmd) {
            (true, Command::Respawn) => return self.respawn(player),
            (false, Command::Respawn) => return Err(Reject::NotDead),
            (true, _) => return Err(Reject::Dead),
            _ => {}
        }
        if !self.ships.contains_key(&sid) {
            return Err(Reject::NoPlayer);
        }
        // Чит-код набирается на любом экране: замки экранов его не касаются.
        if let Command::Cheat { call, arcade } = cmd {
            return self.cheat(sid, call, *arcade);
        }
        // Севший в своём тюремном квесте: только голос в нём и снятие «готов» — остальное заперто, пока
        // экран квеста у него (клиенту не верим). `Form` — не приказ, а событие 24 / 25 открывшегося или закрывшегося
        // экрана, самого квеста тоже.
        if self.in_prison_quest(player)
            && !matches!(
                cmd,
                Command::QuestVote { .. } | Command::Ready(false) | Command::Form { .. }
            )
        {
            return Err(Reject::InPrison);
        }
        if matches!(cmd, Command::TakeOff | Command::QuestRun) && self.tq_waiting(player) {
            return Err(Reject::QuestBusy);
        }
        // Заявка скрипта ждёт открытия экрана: кнопки места заперты.
        if self.requests_lock(sid, cmd) {
            return Err(Reject::ScriptWait);
        }
        // Разговор с кораблём по щелчку: открытие, закрытие и его ответы (`ship_talk.rs`).
        if let Some(r) = self.ship_talk_command(player, sid, cmd) {
            return r;
        }
        // Клавиши экрана системы (`keys.rs`).
        if let Some(r) = self.keys_command(sid, cmd) {
            return r;
        }
        // Замок тюрьмы: на планете при «войне» экран планеты сразу закрывается в
        // правительство — конец хода заперт (клиенту не верим). Взлёт из ангара «войну» не проверяет.
        if matches!(cmd, Command::Ready(true) | Command::ReadyNoFlight) && self.bridge_mode(sid) > 0
        {
            return Ok(());
        }
        if matches!(cmd, Command::Ready(true) | Command::ReadyNoFlight) && self.prison_locked(sid) {
            return Err(Reject::PrisonLock);
        }
        if matches!(cmd, Command::TakeOff)
            && self.players[&player]
                .war_landing
                .is_some_and(|p| self.ships[&sid].planet == Some(p))
            && self.prison_locked(sid)
        {
            return Err(Reject::PrisonLock);
        }
        let shuffle_wait = self.waits_shuffle(sid);
        // Запомненная скорость ≤ 0 — щелчок с приказом движения ничего не делает, окно `Help.Speed0`: сдал лишнее без пересчёта — открыть экран корабля или карту галактики.
        if matches!(
            cmd,
            Command::MoveTo { .. }
                | Command::MoveClick { .. }
                | Command::MoveStar { .. }
                | Command::Stop
                | Command::Land { .. }
                | Command::LandAt { .. }
                | Command::Dock { .. }
                | Command::Hole { .. }
                | Command::Follow { .. }
                | Command::Pursue { .. }
                | Command::Attack { pursue: true, .. }
        ) && (self.ships.get(&sid)).is_some_and(|s| {
            s.speed <= 0.0 && s.planet.is_none() && s.docked.is_none() && !s.in_hyper()
        }) {
            return Err(Reject::Speed0);
        }
        match cmd {
            // Звезда перелёта с базы `CB` назначена, корабль стоит: «конец хода» — пустой щелчок,
            // сутки начинает взлёт из ангара или разговора. Отказ — без слов: по нему клиент снимает свою готовность,
            // иначе кнопка горела бы зелёной, а «Взлёт» не нажимался.
            Command::Ready(true) | Command::ReadyNoFlight if shuffle_wait => {
                return Err(Reject::OrderLock);
            }
            Command::Ready(r) => {
                // «Конец хода» в ангаре военной базы в день вылета: с базой или взлёт.
                if *r {
                    self.drop_stuck_order(sid);
                    self.wb_depart_choice(sid);
                } else {
                    self.takeoff_undone(player, sid);
                }
                let p = self.players.get_mut(&player).ok_or(Reject::NoPlayer)?;
                p.ready = *r;
                if !*r && std::mem::take(&mut p.one_day_ready) {
                    p.one_day = false;
                }
                return Ok(());
            }
            Command::ReadyNoFlight => {
                self.drop_stuck_order(sid);
                let p = self.players.get_mut(&player).ok_or(Reject::NoPlayer)?;
                p.ready = true;
                if !p.one_day {
                    p.one_day_ready = true;
                    p.one_day = true;
                }
                return Ok(());
            }
            Command::HailAnswer { answer } => {
                // В обычном оклике короткий список. Разговор с кораблём выше
                // принимает полный номер строки, включая номера от 256 и далее.
                let answer = u8::try_from(*answer).map_err(|_| Reject::NoAnswer)?;
                let r = self.hail_answer(player, answer);
                // Следующий оклик игрока скриптов — разговором.
                if r.is_ok() {
                    self.hail_talks_open();
                }
                return r;
            }
            Command::QuestRun => return self.tq_start(player, sid),
            // Севший голосует в своём тюремном квесте.
            Command::QuestVote { id } => {
                return self
                    .with_prison(player, |w| w.tq_vote(player, *id))
                    .unwrap_or_else(|| self.tq_vote(player, *id));
            }
            Command::BreakFlight => {
                self.players.get_mut(&player).ok_or(Reject::NoPlayer)?.auto = false;
                return Ok(());
            }
            // Цели орудий игрока.
            Command::Attack { target, pursue } => {
                if *pursue {
                    self.new_order_unready(player);
                }
                return if *pursue {
                    self.pursue(sid, *target)
                } else {
                    self.attack_all(sid, *target)
                };
            }
            Command::CeaseFire => {
                self.clear_targets(sid);
                self.pursue_stop(sid);
                return Ok(());
            }
            Command::AimWeapon { place, kind, id } => {
                return self.aim_weapon(sid, *place, (*kind, *id));
            }
            Command::ClearWeaponTarget { place } => return self.clear_weapon_target(sid, *place),
            Command::ClearTargets => {
                self.clear_targets(sid);
                return Ok(());
            }
            Command::Pursue { target } => {
                // Новый приказ щелчком — многодневный перелёт и готовность сняты.
                self.new_order_unready(player);
                return self.pursue(sid, *target);
            }
            Command::PursueStop => {
                self.pursue_stop(sid);
                return Ok(());
            }
            Command::Follow { target, mode } => {
                // Новый приказ щелчком — многодневный перелёт и готовность сняты.
                self.new_order_unready(player);
                return self.follow_cmd(sid, *target, *mode);
            }
            // Экран корабля станции: «+» — навык станции за опыт игрока.
            Command::RaiseSkill { skill } => {
                let (screen, r) = match self.station_screen(sid) {
                    Some(st) => (
                        st,
                        self.station_ship_command(sid, st, cmd)
                            .unwrap_or(Err(Reject::NoSlot)),
                    ),
                    None => (sid, self.raise_skill(sid, *skill)),
                };
                // Навык поднят — событие 30 кораблю экрана.
                if r.is_ok() {
                    let none = mv_script::Value::Dword(0);
                    let ev = crate::scripts::events::ON_PLAYER_SKILL_INCREASE;
                    self.ship_note(screen, ev, none.clone(), none, 0);
                }
                return r;
            }
            Command::DeleteMessage { key } => return self.delete_message(sid, key),
            Command::DeleteMessageAt { index, key, ident } => {
                return self.delete_message_at(sid, *index, key, *ident);
            }
            Command::ReadMessage { index, key, ident } => {
                return self.read_message(sid, *index, key, *ident);
            }
            Command::RewardsSwap { i, j } => {
                let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
                let len = s.ai.rewards.len();
                let (i, j) = (*i as usize, *j as usize);
                if i >= len || j >= len {
                    return Err(Reject::NoItem);
                }
                s.ai.rewards.swap(i, j);
                return Ok(());
            }
            Command::RewardsVisible { n } => {
                let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
                let len = s.ai.rewards.len() as u32;
                if len == 0 || *n < 1 || *n > len {
                    return Err(Reject::NoItem);
                }
                s.ai.rewards_visible = *n as i32;
                return Ok(());
            }
            _ => {}
        }
        if let Some(r) = self.journal_command(sid, cmd) {
            return r;
        }
        if let Command::Scan { target } = cmd {
            return self.scan_open(sid, *target, false);
        }
        if let Command::ScanRight { target } = cmd {
            return self.scan_open(sid, *target, true);
        }
        if let Command::HangarDrone { ship, pack } = *cmd {
            return self.hangar_drone(sid, ship, pack);
        }
        if let Command::RenameDrone { name } = cmd {
            return self.rename_drone(sid, name);
        }
        if let Some(r) = self.screen_command(player, sid, cmd) {
            return r;
        }
        if let Some(r) = self.talk_command(player, sid, cmd) {
            return r;
        }
        if let Some(r) = self.bridge_command(player, sid, cmd) {
            return r;
        }
        // Экран корабля станции: команды экрана корабля — на станцию.
        if let Some(st) = self.station_screen(sid)
            && let Some(r) = self.station_ship_command(sid, st, cmd)
        {
            return r;
        }
        if let Some(r) = self.ship_command(sid, cmd) {
            return r;
        }
        if let Some(r) = self.gov_command(player, sid, cmd) {
            return r;
        }
        if let Some(r) = self.planet_command(sid, cmd) {
            return r;
        }
        let order = match self.move_order(sid, cmd) {
            Ok(o) => o,
            // До звезды не достать: прежний приказ снимается.
            Err(e @ (Reject::OutOfRange | Reject::NoFuel)) => {
                if matches!(cmd, Command::Jump { .. }) {
                    if let Some(s) = self.ships.get_mut(&sid)
                        && s.ai.script_absolute == 0
                    {
                        s.order = Order::none();
                    }
                    self.new_order_unready(player);
                }
                return Err(e);
            }
            // Станция не принимает — «лететь в точку щелчка» по правилам пустого места.
            Err(
                e @ (Reject::LandingCancelScript
                | Reject::LandingCancelPirate
                | Reject::LandingCancelWar),
            ) => {
                if let Command::Dock { station, x, y } = cmd
                    && let Some((sx, sy)) = self.ships.get(station).map(|s| (s.x, s.y))
                {
                    let (x, y) = (sx + x, sy + y);
                    let _ = self.apply_cmd(player, &Command::MoveClick { x, y });
                }
                return Err(e);
            }
            // Взлёт при нулевой скорости снимает и прежний приказ.
            Err(e @ (Reject::Overloaded | Reject::Speed0)) if matches!(cmd, Command::TakeOff) => {
                self.give_order(sid, Order::none());
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        // Замок приказов скрипта: полёт, прыжок к звезде, посадка, стыковка и «стоп» просто не
        // выдаются — без отказа и снятия перелёта; прыжок в чёрную дыру замка не держит. Взлёт: автосейв
        // уже записан, затем отказ без слов — экран остаётся ангаром, сутки не считаются; приказ «взлёт», который дал сам
        // скрипт, годен и под замком. С необитаемой планеты принятый приказ не проверяется: сутки идут, корабль остаётся.
        if let Some(o) = order.filter(|o| o.kind != OrderKind::Hole)
            && let Some(s) = self.ships.get(&sid).filter(|s| s.ai.script_absolute != 0)
        {
            if !matches!(cmd, Command::TakeOff) {
                self.locked_click(player, sid, cmd, &o);
                return Ok(());
            }
            let given = s.order.kind == OrderKind::TakeOff;
            let wild = (s.planet.and_then(|p| self.planets.get(&p)))
                .is_some_and(|p| p.owner == crate::econ::OWNER_EMPTY);
            self.autosave_before(player, true);
            if !given && !wild {
                return Err(Reject::OrderLock);
            }
            self.robot_takeoff(sid);
            if !given {
                self.new_order_unready(player);
                let day = self.day;
                let p = self.players.get_mut(&player).ok_or(Reject::NoPlayer)?;
                (p.locked_takeoff, p.takeoff_day) = (true, Some(day));
            }
            return Ok(());
        }
        // Новый приказ на карте снимает ожидающую цель следования и многодневный перелёт. Щелчок по звезде цель не снимает: наутро игрок
        // снова идёт за ней.
        if order.is_some() {
            // Автосейв перед взлётом кнопкой ангара и с необитаемой планеты.
            if matches!(cmd, Command::TakeOff) {
                self.autosave_before(player, true);
            }
            if !matches!(cmd, Command::MoveStar { .. }) {
                self.follow_targets.remove(&sid);
            }
            self.new_order_unready(player);
        }
        let Some(order) = order else {
            return Ok(());
        };
        if self.give_order(sid, order) {
            if matches!(cmd, Command::TakeOff) {
                self.robot_takeoff(sid);
                let day = self.day;
                self.players
                    .get_mut(&player)
                    .ok_or(Reject::NoPlayer)?
                    .takeoff_day = Some(day);
            }
            Ok(())
        } else if order.kind == OrderKind::Hole {
            // Под замком и без скорости прыжок в дыру не выдаётся, прежний приказ остаётся.
            Ok(())
        } else {
            Err(Reject::NotLanded)
        }
    }

    /// Щелчок игрока под замком приказов: приказ `o` не
    /// выдаётся, но «преследование» снимается, как обычно, а щелчок по планете или станции, давший бы посадку или
    /// стыковку, пишет своё смещение от неё в точку прежнего приказа. По цели уже запертой посадки — только двойной: перед
    /// ним клиент шлёт «лететь» в то же место. У «следовать» точку тут же ставит показ пути — там она не меняется.
    fn locked_click(&mut self, player: PlayerId, sid: ShipId, cmd: &Command, o: &Order) {
        let fly = match *cmd {
            Command::MoveTo { x, y } => Some((x, y)),
            _ => None,
        };
        let before = (self.players.get_mut(&player))
            .and_then(|p| std::mem::replace(&mut p.locked_click, fly));
        if !matches!(cmd, Command::MoveStar { .. }) {
            self.follow_targets.remove(&sid);
        }
        let (Command::LandAt { x, y, .. } | Command::Dock { x, y, .. }) = *cmd else {
            return;
        };
        let again = |s: &Ship| {
            s.order.kind == OrderKind::Land
                && o.kind == OrderKind::Fly
                && before.is_some_and(|(bx, by)| (bx - o.x).hypot(by - o.y) < 1.0)
        };
        if let Some(s) = self.ships.get_mut(&sid)
            && (o.kind == OrderKind::Land || again(s))
            && s.order.kind != OrderKind::Follow
        {
            (s.order.x, s.order.y) = (x, y);
        }
    }

    /// Приказ стыковки: повторная стыковка к станции, к которой уже летим, — полёт в точку щелчка
    /// (стыковка снимается); отказы по порядку — запрет стыковки скриптом или станция в гипере (`LandingCancelScript`),
    /// пиратская станция (положение 7…8) не пирату (не 6…8) — `LandingCancelPirate`,
    /// станция — враг игрока или её отношение к нему < 10 — `LandingCancelWar`.
    fn dock_order(
        &self,
        ship: &Ship,
        station: ShipId,
        x: f64,
        y: f64,
    ) -> Result<Option<Order>, Reject> {
        let st = self.ships.get(&station).ok_or(Reject::NoTarget)?;
        // Террон — стыковка к нему даёт планетарный бой.
        // Стыковка к Террону — только с днём высадки ≠ 0 (`boss_turns[2]`, ставит `TerronLandingLock`).
        let terron = self.terron_landable(station);
        if !st.is_station() && !terron {
            return Err(Reject::NotStation);
        }
        if st.star != ship.star {
            return Err(Reject::TargetAway);
        }
        let obj = station | OBJ_SHIP_BIT;
        // Обычная станция сначала проверяет допуск даже при повторном щелчке.
        if !terron {
            if st.ai.no_landing || st.in_hyper() {
                return Err(Reject::LandingCancelScript);
            }
            if (7..=8).contains(&st.ai.standing) && !(6..=8).contains(&ship.ai.standing) {
                return Err(Reject::LandingCancelPirate);
            }
            let v = crate::ai::view::View::new(self);
            if ship.ai.enemy == station
                || crate::ai::relation::relation(&v, st, ship) < self.rules.balance.founding.dock
            {
                return Err(Reject::LandingCancelWar);
            }
        }
        if ship.order.kind == OrderKind::Land && ship.order.obj == obj {
            return Ok(Some(Order::fly(st.x + x, st.y + y)));
        }
        Ok(Some(Order {
            kind: OrderKind::Land,
            obj,
            x,
            y,
            ..Order::none()
        }))
    }

    /// Приказ движения по команде; `None` — команда не о движении. Перегруженный корабль (свободное место < 0) не
    /// взлетает: он стоит, пока груз не продан.
    fn move_order(&self, sid: ShipId, cmd: &Command) -> Result<Option<Order>, Reject> {
        let ship = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let star = ship.star;
        if ship.in_hyper() {
            return Err(Reject::InHyper);
        }
        // Со станции, как и с планеты, — только взлёт: щелчок по карте, пока идёт плёнка стыковки, снимал её. Карта галактики на станции — только посмотреть.
        let landed = ship.landed_on().is_some() || ship.docked.is_some();
        Ok(Some(match cmd {
            Command::MoveTo { .. }
            | Command::MoveClick { .. }
            | Command::MoveStar { .. }
            | Command::Stop
            | Command::Land { .. }
            | Command::LandAt { .. }
            | Command::Dock { .. }
            | Command::Jump { .. }
            | Command::Hole { .. }
                if landed =>
            {
                return Err(Reject::Landed);
            }
            Command::Dock { station, x, y } => return self.dock_order(ship, *station, *x, *y),
            Command::MoveTo { x, y } => Order::fly(*x, *y),
            Command::MoveClick { x, y } => match self.click_point(ship, (*x, *y)) {
                Some((x, y)) => Order::fly(x, y),
                None => Order::none(),
            },
            Command::MoveStar { x, y } => Order::fly(*x, *y),
            Command::Stop => Order::none(),
            Command::Hole { hole, x, y } => {
                let h = self.holes.get(hole).ok_or(Reject::NoHole)?;
                if h.star1 != star && h.star2 != star {
                    return Err(Reject::NoHole);
                }
                if h.map == "NoEntry" {
                    return Err(Reject::HoleClosed);
                }
                // Запрет прыжков: дыру курсор не берёт; уже отданный приказ не снимается.
                if ship.ai.no_jump
                    && !(ship.order.kind == OrderKind::Hole && ship.order.obj == *hole)
                {
                    return Err(Reject::NoJump);
                }
                if ship.order.kind == OrderKind::Hole && ship.order.obj == *hole {
                    Order::fly(*x, *y)
                } else {
                    Order {
                        kind: OrderKind::Hole,
                        obj: *hole,
                        x: *x,
                        y: *y,
                        ..Order::none()
                    }
                }
            }
            Command::Land { planet } | Command::LandAt { planet, .. } => {
                let target = self
                    .planets
                    .get(planet)
                    .filter(|p| p.star == star)
                    .ok_or(Reject::NoPlanet)?;
                // Запрет скрипта `NoLanding`: щелчок игрока — как по пустому месту.
                let closed = target.no_landing
                    || target.owner == crate::ai::view::OWNER_DOMINATORS
                    || (target.owner != 6 && self.stars.get(&star).is_some_and(|s| s.ai.faction));
                if let Command::LandAt { x, y, .. } = cmd {
                    if target.no_landing {
                        // Планета «без посадки» — пустое место, с переносом точки.
                        let (px, py) = target.pos_at(0.0);
                        match self.click_point(ship, (px + x, py + y)) {
                            Some((x, y)) => Order::fly(x, y),
                            None => Order::none(),
                        }
                    } else if closed
                        || (ship.order.kind == OrderKind::Land && ship.order.obj == *planet)
                    {
                        let (px, py) = target.pos_at(0.0);
                        Order::fly(px + x, py + y)
                    } else {
                        Order {
                            x: *x,
                            y: *y,
                            state: ship.order.state,
                            ..Order::land(*planet)
                        }
                    }
                } else if closed {
                    return Err(Reject::PlanetClosed);
                } else {
                    Order::land(*planet)
                }
            }
            Command::TakeOff => {
                if !landed && ship.docked.is_none() {
                    return Err(Reject::NotLanded);
                }
                // Приказ не принят: скорость ≤ 0 (перегруз, нет двигателя или бака, они не по
                // технологии). Замок приказов скрипта проверен выше.
                self.can_takeoff(ship)?;
                Order {
                    kind: OrderKind::TakeOff,
                    ..Order::none()
                }
            }
            // Режим 0: скорость, топливо и дальность не проверяются, точка прихода — нынешние
            // координаты, 10 дней. Карта в этом режиме открыта скриптом — иначе у команды нет права.
            Command::MapTeleport { star: to } => {
                if !self.map_teleport_open(sid) {
                    return Err(Reject::NoJump);
                }
                if *to == star || !self.stars.contains_key(to) {
                    return Ok(None);
                }
                if ship.ai.no_jump {
                    return Err(Reject::NoJump);
                }
                Order {
                    kind: OrderKind::Teleport,
                    obj: *to,
                    x: ship.x,
                    y: ship.y,
                    state: 10,
                }
            }
            Command::Jump { star: to } => {
                // Цель меняется и при уже отданном прыжке; своя звезда — ничего.
                if *to == star {
                    return Ok(None);
                }
                // Запрет прыжков: кнопка прыжка карты галактики выключена.
                if ship.ai.no_jump {
                    return Err(Reject::NoJump);
                }
                // Скорость ≤ 0 (нет двигателя или бака, перегруз) — окно `Help.Speed0`, приказа нет. Без этой проверки прыжок принимался, а расчёт суток снимал приказ стоящего корабля.
                // Число то же, что у расчёта суток.
                if ship.speed <= 0.0 {
                    return Err(Reject::Speed0);
                }
                let d = self.star_dist(star, *to).ok_or(Reject::NoStar)?;
                if !self.jump_reaches(ship, d) {
                    return Err(Reject::OutOfRange);
                }
                // Топливо.
                if !self.fuel_enough(ship, d) {
                    return Err(Reject::NoFuel);
                }
                Order {
                    kind: OrderKind::Jump,
                    obj: *to,
                    ..Order::none()
                }
            }
            _ => return Ok(None),
        }))
    }

    /// Все ли игроки готовы к расчёту дня ([`World::day_ready`] по всем игрокам партии).
    pub fn all_ready(&self) -> bool {
        let ids: Vec<PlayerId> = self.players.keys().copied().collect();
        self.day_ready(&ids)
    }

    /// Перелёт игрока `player` снят (новый приказ, согласие на оклик).
    pub(crate) fn flight_stop(&mut self, player: PlayerId) {
        if let Some(p) = self.players.get_mut(&player) {
            p.auto = false;
        }
    }

    /// Новый приказ кораблю после конца хода: перелёт снят и готовность тоже — игрок ещё приказывает, табло партии
    /// показывает его не готовым, сутки ждут нового конца хода.
    pub(crate) fn new_order_unready(&mut self, player: PlayerId) {
        if let Some(p) = self.players.get_mut(&player) {
            p.auto = false;
            p.ready = false;
            p.one_day = false;
            p.one_day_ready = false;
        }
    }

    pub(crate) fn can_takeoff(&self, s: &Ship) -> Result<(), Reject> {
        if s.docked
            .and_then(|st| self.ships.get(&st))
            .is_some_and(Ship::in_hyper)
        {
            return Err(Reject::RuinInHyperSpace);
        }
        if crate::ai::items::free_space(s) < 0 {
            return Err(Reject::Overloaded);
        }
        if self.day_speed(s) <= 0.0 {
            return Err(Reject::Speed0);
        }
        Ok(())
    }

    /// Проверяем только взлёт, заказанный самим игроком в эти сутки. После команды
    /// ещё можно продать двигатель или набрать груз, пока напарник не готов.
    pub(crate) fn recheck_takeoff(&mut self, player: PlayerId) {
        let Some(p) = self
            .players
            .get(&player)
            .filter(|p| p.takeoff_day == Some(self.day))
        else {
            return;
        };
        let sid = p.ship;
        let locked = p.locked_takeoff;
        let Some(s) = self.ships.get(&sid).filter(|s| {
            (locked || s.order.kind == OrderKind::TakeOff && s.ai.script_absolute == 0)
                && (s.planet.is_some() || s.docked.is_some())
        }) else {
            return;
        };
        if let Err(e) = self.can_takeoff(s) {
            self.takeoff_undone(player, sid);
            self.new_order_unready(player);
            self.upsert_message(sid, "", 0, self.day as i32, format!("Взлёт отменён. {e}"));
        }
    }

    /// Снятая готовность отменяет и «Взлёт», нажатый в эти же сутки:
    /// иначе следующий конец хода или таймер уводил корабль с места. Приказы скрипта, побега из тюрьмы и вынужденного
    /// вылета с базы остаются.
    fn takeoff_undone(&mut self, player: PlayerId, sid: ShipId) {
        let day = self.day;
        let mine =
            (self.players.get_mut(&player)).is_some_and(|p| p.takeoff_day.take() == Some(day));
        if mine && let Some(p) = self.players.get_mut(&player) {
            p.locked_takeoff = false;
        }
        if mine
            && (self.ships.get(&sid)).is_some_and(|s| {
                s.order.kind == OrderKind::TakeOff
                    && (s.planet.is_some() || s.docked.is_some())
                    && s.ai.script_absolute == 0
            })
        {
            self.give_order(sid, Order::none());
        }
    }

    /// Готов ли игрок к расчёту дня — явным концом хода или многодневным перелётом (`flight.rs`): погибший, ждущий
    /// воскрешения, не готов.
    pub fn player_ready(&self, p: &Player) -> bool {
        // Ждёт ответа на оклик ИИ — не готов; таймер хода считает его ответом `Esc`.
        // Идёт текстовый квест — обычный день ждёт его конца.
        // Погибший, чью капсулу везут, сутки не держит.
        if p.dead.is_some() {
            return self.capsule_waiting(p.id);
        }
        (p.ready || p.auto || self.wb_riding(p.ship))
            && !self.hail_waiting(p.id)
            && !self.ship_talking(p.id)
            && !self.tq_holds(p.id)
            && !self.in_prison_quest(p.id)
    }

    fn respawn(&mut self, player: PlayerId) -> Result<(), Reject> {
        let p = self.players.get(&player).ok_or(Reject::NoPlayer)?;
        self.ships.get(&p.ship).ok_or(Reject::NoPlayer)?;
        self.respawn_with_rule(player)
    }
}
