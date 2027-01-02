//! Протокол Multiverse П0.
//!
//! Транспорт — TCP, кадр — `u32` длина (LE) и тело `postcard`. Клиент шлёт [`ClientMsg`], сервер — [`ServerMsg`].
//! Сервер — истина: клиент получает снимок при входе, потом плёнку каждого дня своей звезды и сведения о галактике.
//! Крейт не зависит от мира: клиент собирается без `mv-world`.

use mv_film::Film;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const PROTOCOL: u32 = 197;

/// Игроков в партии по умолчанию: настройка «Игроков в партии» хоста.
pub const MAX_PLAYERS_DEFAULT: u32 = 32;
/// Верх ползунка «Игроков в партии»: после разностной рассылки «ждут» и
/// фонового автосейва (не чаще раза в сутки) — 128.
pub const MAX_PLAYERS_TOP: u32 = 128;

/// Предел игроков партии по настройке (0 — по умолчанию), в пределах ползунка.
pub fn max_players(v: u32) -> u32 {
    if v == 0 {
        MAX_PLAYERS_DEFAULT
    } else {
        v.clamp(2, MAX_PLAYERS_TOP)
    }
}

/// Участие в активности: кто, кроме инициатора, в ней.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum JoinMode {
    /// Индивидуальное: только инициатор.
    Solo,
    /// Принудительное: все игроки партии в сети (прежнее поведение).
    #[default]
    All,
    /// По желанию: виджет «Присоединиться / Отказаться» остальным.
    Ask,
}

impl JoinMode {
    /// Код: 0 — индивидуальное, 1 — принудительное, 2 — по желанию.
    pub fn code(self) -> u32 {
        match self {
            JoinMode::Solo => 0,
            JoinMode::All => 1,
            JoinMode::Ask => 2,
        }
    }

    pub fn from_code(c: u32) -> Self {
        match c {
            0 => JoinMode::Solo,
            2 => JoinMode::Ask,
            _ => JoinMode::All,
        }
    }
}

/// Вид активности партии.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Activity {
    #[default]
    Robot,
    Quest,
    Arcade,
}

/// Правила активностей партии — настройки «Мультиплеер» хоста: бои — кооператив или PvP, награда
/// планетарного боя, участие в планетарных боях, текстовых квестах и боях аркады.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityRules {
    pub robot: bool,
    /// Бои аркады (чёрные дыры, заказы скриптов): все игроки против всех и против противников; награда — победителю.
    pub arcade: bool,
    /// Награда планетарного боя (деньги и опыт победы, утешение) × число людей в матче; `false` — без множителя.
    #[serde(default)]
    pub robot_scale: bool,
    /// Участие в планетарных боях, текстовых квестах и боях аркады.
    #[serde(default)]
    pub robot_join: JoinMode,
    #[serde(default)]
    pub quest_join: JoinMode,
    #[serde(default)]
    pub arcade_join: JoinMode,
    /// Ответ текстового квеста утверждается абсолютным большинством: как только вариант уже не догнать
    /// голосами тех, кто ещё не голосовал; `false` — когда проголосовали все.
    #[serde(default)]
    pub quest_majority: bool,
    /// Гибель в тюремном квесте — штраф размером с залог; `false` — без штрафа.
    #[serde(default)]
    pub prison_fine: bool,
}

impl ActivityRules {
    /// Код для ручки сервера: бит 1 — планетарные PvP, бит 2 — аркада PvP, бит 4 — награда по числу участников; биты 3…4,
    /// 5…6, 7…8 — участие в планетарных боях, квестах и аркаде ([`JoinMode::code`]); бит 9 — ответ квеста большинством,
    /// бит 10 — штраф за гибель в тюрьме.
    pub fn bits(self) -> u32 {
        u32::from(self.robot)
            | (u32::from(self.arcade) << 1)
            | (u32::from(self.robot_scale) << 2)
            | (self.robot_join.code() << 3)
            | (self.quest_join.code() << 5)
            | (self.arcade_join.code() << 7)
            | (u32::from(self.quest_majority) << 9)
            | (u32::from(self.prison_fine) << 10)
    }

    pub fn from_bits(b: u32) -> Self {
        Self {
            robot: b & 1 != 0,
            arcade: b & 2 != 0,
            robot_scale: b & 4 != 0,
            robot_join: JoinMode::from_code((b >> 3) & 3),
            quest_join: JoinMode::from_code((b >> 5) & 3),
            arcade_join: JoinMode::from_code((b >> 7) & 3),
            quest_majority: b & (1 << 9) != 0,
            prison_fine: b & (1 << 10) != 0,
        }
    }

    /// Участие в активности `a`.
    pub fn join(self, a: Activity) -> JoinMode {
        match a {
            Activity::Robot => self.robot_join,
            Activity::Quest => self.quest_join,
            Activity::Arcade => self.arcade_join,
        }
    }
}

/// Предложение войти в активность другого игрока: виджет «Присоединиться /
/// Отказаться». `open: false` — виджет снять (активность кончилась или вход закрыт). С версии 157.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinOffer {
    /// Номер предложения (растёт у сервера): ответ [`ClientMsg::JoinAnswer`] — по нему.
    pub id: u32,
    pub activity: Activity,
    /// Инициатор и его имя.
    pub owner: PlayerId,
    pub owner_name: String,
    /// Активность уже идёт (войти — позже: в квест, в планетарный бой зрителем); `false` — до начала.
    pub running: bool,
    /// Сколько мс до начала без ответивших (до начала); 0 — без срока.
    pub left_ms: u32,
    pub open: bool,
}

/// Начало ответа [`ScriptAnswer::Text`] на [`ScriptAsk::Ui`], которое у сервера становится исключением скрипта.
pub const SCRIPT_UI_ERROR: &str = "\u{1}";

/// Ответ «кнопка закрыла экран корабля»: остаток кода скрипта молча не исполняется.
pub const SCRIPT_UI_STOP: &str = "\u{2}";

/// Вопрос модального окна скрипта. С версии
/// 124.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ScriptAsk {
    /// Окно сообщения: кнопки — биты (1 «да», 2 «отмена», 8 предупреждение, 16 вопрос, 32 ошибка, 64 текст влево).
    Message {
        text: String,
        buttons: u32,
        dx: i32,
        dy: i32,
    },
    /// Вопрос «да» / «отмена».
    YesNo {
        text: String,
        buttons: u32,
        dx: i32,
        dy: i32,
    },
    /// Окно числа `ML.Number`: заголовки — ключи картинок (`GI,`), варианты — подписи вместо чисел.
    Number {
        title: String,
        text: String,
        min: i32,
        max: i32,
        limit: i32,
        title2: String,
        start: i32,
        variants: Vec<String>,
    },
    /// Окно ввода строки.
    Text {
        title: String,
        text: String,
        len: i32,
        dx: i32,
        dy: i32,
    },
    /// Окно количества `ML.Count`.
    Count {
        title: String,
        text: String,
        min: i32,
        max: i32,
        price: i32,
        limit: i32,
        avail: i32,
        total: i32,
        start: i32,
    },
    /// Клиентская функция скрипта с итогом: `CurrentForm`, `FormChange`, `ButtonClick`, `UICheckElement`,
    /// `RunChildForm`, `OpenCustomForm` и её аргументы строками. Ответ — [`ScriptAnswer::Text`] с итогом (у ошибки —
    /// [`SCRIPT_UI_ERROR`] и текст исключения). С версии 128.
    Ui { func: String, args: Vec<String> },
    /// Своё окно мода ждёт событие: форма `ML.<name>` и отличия окна от описания.
    /// Ответ — [`ScriptAnswer::Form`]. С версии 139.
    Form { name: String, state: FormState },
    /// Окно выбора `ListBox`: ответ — [`ScriptAnswer::Number`] с номером варианта с 0 или
    /// [`ScriptAnswer::Cancel`]. С версии 139.
    List {
        title: String,
        items: Vec<String>,
        dx: i32,
        dy: i32,
    },
}

/// Отличия своего окна мода от описания формы ([`ScriptAsk::Form`]): элементы по номеру в описании (`mv_core::ml`) и
/// фокус ввода. С версии 139.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormState {
    pub nodes: Vec<FormNode>,
    pub focus: Option<u32>,
}

/// Отличие элемента своего окна: что поменял код (`CustomInterface*`, `UICheckElement`); `None` — как в описании.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormNode {
    pub node: u32,
    pub active: Option<bool>,
    pub disable: Option<bool>,
    pub down: Option<bool>,
    pub text: Option<String>,
    pub image: Option<String>,
    pub style: Option<String>,
    pub pos: Option<(i32, i32)>,
    pub size: Option<(i32, i32)>,
    pub depth: Option<i32>,
}

/// Событие своего окна мода ([`ScriptAnswer::Form`]): вид кода (`mv_core::ml::PRESS` … `KEY`; 9 — закрыть окно без
/// кода), элемент, клавиша, ввод игрока (тексты полей, нажатость фиксируемых кнопок, фокус). С версии 139.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormEvent {
    pub kind: u8,
    pub node: u32,
    pub key: i32,
    pub keymod: i32,
    pub texts: Vec<(u32, String)>,
    pub downs: Vec<(u32, bool)>,
    pub focus: Option<u32>,
    /// У клиента идёт плёнка суток — `IsFilm` кода (W173). С версии 140.
    #[serde(default)]
    pub film: bool,
}

/// Клиентское событие скрипта без итога ([`ServerMsg::ScriptUi`]). С версии 128.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ScriptUiEvent {
    /// `StarMapCenterView(x, y [, кругов])`: центр карты галактики, кругов кольца `Bm.SI.Ring`.
    MapCenter {
        x: i32,
        y: i32,
        rings: i32,
    },
    /// `ShowStaticEffect(имя, x, y [, масштаб])`: эффект `Effect.<имя>` в точке системы, масштаб длительности в %.
    Effect {
        name: String,
        x: f64,
        y: f64,
        scale: i32,
    },
    /// Своё окно мода `name` закрылось — назад на экран под ним. С версии 139.
    FormClosed {
        name: String,
    },
    Sound {
        key: String,
    },
    Shot(mv_film::ScriptFx),
    ShipFilm {
        file: String,
        music: String,
    },
    ShipUpdate(Option<mv_core::ml::HandChange>),
    LargeHelp(String),
    UseNote {
        key: String,
    },
    /// `Chameleon(s, имя, 1)`: экран системы, если открыт он, закрыть и открыть заново; на прочих экранах — ничего.
    SystemReenter,
    /// Дыра создана между сутками: показать появление при ближайшем открытии экрана системы или после разговора на нём.
    HoleMade {
        hole: u32,
    },
    /// `BlinkingWarning(вид)`: мигнуть деньгами (`money`) или местом в трюме.
    Blink {
        money: bool,
    },
    /// Код применения предмета закрыл экран корабля: «Чёрная дыра» или итог 1; товар на предмет
    /// с итогом < 0.
    ShipClose,
    /// `ButtonClick('StarMap', 'CenterShip')` посреди суток: камера — на свой корабль. С версии 190.
    CenterShip,
    /// Товар отпущен на предмет экрана корабля: рука до события (`Empty` — её забрал сам
    /// код), остаток товара в ней, уложен ли он в трюм как обычно, перестроен ли экран.
    GoodsUsed {
        hand: mv_core::ml::ShipHand,
        left: u32,
        laid: bool,
        again: bool,
    },
}

/// Ответ на окно скрипта ([`Cmd::ScriptAnswer`]). С версии 124.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScriptAnswer {
    Ok,
    Cancel,
    Number(i32),
    Text(String),
    /// Событие своего окна мода ([`ScriptAsk::Form`]). С версии 139.
    Form(FormEvent),
}

/// Виды экранов [`Cmd::Form`] и режимы [`Cmd::ShipForm`] — те же, что `mv_world::act_screens`.
pub mod update;

pub mod form {
    pub const SYSTEM: u8 = 0;
    pub const PLANET: u8 = 1;
    pub const DEAD_PLANET: u8 = 2;
    pub const SHOP: u8 = 3;
    pub const MARKET: u8 = 4;
    pub const HANGAR: u8 = 5;
    pub const INFO_CENTER: u8 = 6;
    pub const JOURNAL: u8 = 7;
    pub const RATING: u8 = 8;
    pub const GOV: u8 = 9;
    pub const RUINS_TALK: u8 = 10;
    pub const TEXT_QUEST: u8 = 11;
    pub const GALAXY_MAP: u8 = 12;
    /// Окно разговора в космосе показано заново: карта под ним сдвинулась; при торговле — рынок после отмены окна
    /// количества или отказа при продаже. С версии 182.
    pub const TALK: u8 = 13;
    pub const SHIP_OPEN: u8 = 0;
    pub const SHIP_CLOSE: u8 = 1;
    pub const SHIP_AGAIN: u8 = 2;
    pub const SHIP_HAND: u8 = 3;
    /// Карточки [`Cmd::Card`](super::Cmd::Card): предмет, строка сведений, корабль, звезда.
    pub const CARD_ITEM: u8 = 0;
    pub const CARD_INFO: u8 = 1;
    pub const CARD_SHIP: u8 = 2;
    pub const CARD_STAR: u8 = 3;
}

/// Ссылки объектов скриптов (вид в старшей тетраде, номер — в остальных) — объект своей цели [`Cmd::CustomTarget`],
/// место карточки [`Cmd::Card`].
pub mod script_ref {
    /// Биты вида.
    pub const MASK: u32 = 0xF000_0000;
    pub const STAR: u32 = 0x1000_0000;
    pub const PLANET: u32 = 0x2000_0000;
    pub const SHIP: u32 = 0x3000_0000;
    pub const ITEM: u32 = 0x4000_0000;
    /// Дыра: щелчок по ней гасит режим своей цели без события.
    pub const HOLE: u32 = 0x9000_0000;
    pub const MISSILE: u32 = 0xB000_0000;
    pub const ASTEROID: u32 = 0xC000_0000;
}

pub const ROBOT_NET_PORT: u16 = 27216;

/// Предел строки чата, знаков (сервер режет длиннее). С версии 111.
pub const CHAT_MAX: usize = 200;
const OTHER_BUILD: &str = "другая сборка Multiverse (протокол ";
const HOST_BUILD: &str = ", у хоста ";

/// Отказ входу с другой сборкой: словами, что делать, а не только номера протокола. Начало текста читает
/// клиент ([`host_is_newer`]) — и прежних версий: не менять.
pub fn version_mismatch(protocol: u32, host: u32) -> String {
    format!(
        "{OTHER_BUILD}{protocol}{HOST_BUILD}{host}) — нужен тот же комплект, что у хоста: \
         «Настройки» → «Мультиплеер» → «ПРОВЕРИТЬ» обновит его с сервера"
    )
}

/// Отказ `why` — оттого, что хост новее: обновление поможет войти.
pub fn host_is_newer(why: &str) -> bool {
    let host = why
        .split_once(OTHER_BUILD)
        .and_then(|(_, t)| t.split_once(HOST_BUILD))
        .and_then(|(_, t)| t.split_once(')'));
    host.is_some_and(|(n, _)| n.parse::<u32>().is_ok_and(|n| n > PROTOCOL))
}

/// Отказы входу, которые проходят сами: прежнее подключение того же рейнджера ещё живо.
pub const NAME_BUSY: &str = "игрок с таким именем уже в игре";
pub const LINK_BUSY: &str =
    "прежняя связь этого рейнджера ещё не закрыта — повторите через несколько секунд";

/// Партия хаба упала и поднимается из последнего сохранения.
pub const PARTY_RISING: &str = "партия восстанавливается после сбоя";

/// Отказ входу `why` скоро пройдёт сам: прежнее подключение закроется, партия поднимется после сбоя, или медленная связь
/// не уложилась в срок сервера.
/// Прочие отказы (версия, моды, нет комнаты, нет мест) сами не проходят — вернувшемуся после обрыва повторять вход
/// незачем.
pub fn refusal_passes(why: &str) -> bool {
    [NAME_BUSY, LINK_BUSY, PARTY_RISING].contains(&why) || why.starts_with("истекло время")
}

/// Предел пароля партии, знаков.
pub const PASSWORD_MAX: usize = 32;

/// Предел ссылок на предметы в одной строке чата. С версии 111.
pub const CHAT_LINKS: usize = 4;
/// Строк чата, которые помнят сервер и окна клиента: на виду — последние, остальные — листанием.
pub const CHAT_KEEP: usize = 100;

/// Строка чата партии: от кого (`None` — служебная строка сервера), имя и текст. С версии 111.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatLine {
    pub from: Option<PlayerId>,
    pub name: String,
    pub text: String,
    /// Ссылки на предметы: в тексте — `[имя предмета]`, по порядку; запись предмета — для карточки у читающих.
    pub items: Vec<ItemInfo>,
}

/// Предел строки и поля в запросе поиска, байт UTF-8: длиннее сервер не берёт, клиент столько же и вставляет.
pub const SEARCH_TEXT_MAX: usize = 1024;

/// Запрос поиска инфоцентра: категория 0…15, строка `TextSearch`, тексты полей фильтров по
/// именам узлов (`M01Speed`…), имена нажатых кнопок страницы фильтров, `MaxSearchResult` клиента.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchQuery {
    pub cat: u8,
    pub text: String,
    pub fields: Vec<(String, String)>,
    pub pressed: Vec<String>,
    pub limit: u32,
}

/// Запись выдачи поиска: вид ([`SEARCH_STATION`] …), заголовок и текст с метками цвета, графика
/// (корабль, звезда, планета — их `graph`; предмет — номер вида) и размер планеты.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchEntry {
    pub kind: u8,
    pub title: String,
    pub text: String,
    pub graph: String,
    pub size: i32,
    /// Эмблема `Bm.Race.Emblem.2<имя>`; пусто — без эмблемы (протокол 105).
    #[serde(default)]
    pub emblem: String,
    /// Корпус: места для схемы у правого края записи; прочие — `None` (протокол 106).
    #[serde(default)]
    pub slots: Option<SlotsInfo>,
    /// Ссылка «запомнить» `GOODS <n>`: планета — id, станция с посадкой — id + 2³¹; 0 — нет (протокол 106).
    #[serde(default)]
    pub goods: u32,
}

/// Виды записей выдачи поиска.
pub const SEARCH_STATION: u8 = 0;
pub const SEARCH_SHIP: u8 = 1;
pub const SEARCH_PLANET: u8 = 2;
pub const SEARCH_STAR: u8 = 3;
pub const SEARCH_ITEM: u8 = 4;
pub const SEARCH_HULL: u8 = 5;
/// Исходы поиска: нет денег, ничего, найдено, оборвано.
pub const SEARCH_NO_MONEY: u8 = 0;
pub const SEARCH_NOTHING: u8 = 1;
pub const SEARCH_FOUND: u8 = 2;
pub const SEARCH_BROKEN: u8 = 3;

pub fn message_ident(kind: u8, _day: i32, text: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    let bytes = [kind].into_iter().chain(text.bytes());
    for b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h.max(1)
}

/// Имя быстрого сохранения в слоте `k`: 1 — `QuickSave`, дальше — `QuickSave2`, `QuickSave3`…
pub fn quick_name(k: u8) -> String {
    if k <= 1 {
        "QuickSave".into()
    } else {
        format!("QuickSave{k}")
    }
}
/// Порт сервера по умолчанию.
pub const DEFAULT_PORT: u16 = 27215;
/// Самый большой кадр.
pub const MAX_FRAME: usize = 16 << 20;

pub type StarId = u32;
pub type PlanetId = u32;
pub type ShipId = u32;
pub type PlayerId = u32;

/// Действие с достижением в профиле игрока: засчитать разовое,
/// прибавить, поднять до счётчика партии.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AchOp {
    Once,
    Add(u32),
    Max(u32),
}

/// Что сделать с отделённой частью стопки ([`Cmd::StackPart`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StackOp {
    Drop,
    Sell,
    FromStorage,
    /// Со склада на предмет трюма с этим номером: часть сливается с ним, если годна. С версии 133.
    FromStorageOnto(u32),
    /// Из трюма в ячейку склада со вставкой (окно `StorageItem`). С версии 133.
    ToStorageAt(i32),
}

/// Команда игрока (зеркало команд мира).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Cmd {
    MoveTo {
        x: f64,
        y: f64,
    },
    Land {
        planet: PlanetId,
    },
    /// Лететь к станции своей звезды и пристыковаться; отстыковка — `TakeOff`. С версии 20. `x`, `y` — точка
    /// стыковки, смещение от станции; повторная команда к той же станции в полёте —
    /// полёт в эту точку без стыковки. С версии 21.
    Dock {
        station: ShipId,
        x: f64,
        y: f64,
    },
    TakeOff,
    Jump {
        star: StarId,
    },
    /// Прыжок в дыру своей звезды: приказ «в дыру», `x`, `y` — место щелчка; если корабль уже
    /// летит в эту дыру — полёт в точку. Дыра с закрытым входом — отказ `HoleClosed`. С версии 34.
    Hole {
        hole: u32,
        x: f64,
        y: f64,
    },
    Ready(bool),
    /// «Прервать» многодневный перелёт (`PM_Break`): следующие сутки ждут явного конца хода.
    BreakFlight,
    /// Конец хода без продолжения перелёта (`Shift` + конец хода).
    ReadyNoFlight,
    /// Воскрешение после гибели.
    Respawn,
    /// Атаковать корабль своей звезды; `pursue` — следовать за ним. С версии 6. С версии 30:
    /// `pursue` — «атака с преследованием» (как [`Cmd::Pursue`]), иначе щелчок при «всех орудиях» — цель каждому целому
    /// орудию, у которого корабль в дальности, прочим — без цели; «врага» не ставит.
    Attack {
        target: ShipId,
        pursue: bool,
    },
    /// Снять цели всех орудий и «атаку с преследованием». С версии 30 — и преследование.
    CeaseFire,
    /// Мостик флагмана (клавиша `B`, кнопка `DestrInto`): ответ — [`ServerMsg::Talk`] с видом `"Bridge"`. С версии 127.
    BridgeOpen,
    /// Дыра флагмана в звезду `star` (карта галактики после выхода `bridge_map`). С версии 127.
    BridgeHole {
        star: u32,
    },
    /// Ручная цель перехватчиков (клавиша `N`). С версии 127.
    InterceptorTarget {
        target: ShipId,
    },
    /// Команды на планете с рынком (исполняются сразу). С версии 6.
    BuyGoods {
        kind: u8,
        count: u32,
    },
    SellGoods {
        kind: u8,
        count: u32,
    },
    /// `swap` — у корпуса: на что согласился игрок, замена с зачётом своего (`true`) или покупка на склад; казна могла
    /// измениться, пока он читал вопрос, — тогда отказ [`RejectCode::OfferChanged`]. `None` — не проверять. Так же и `price`,
    /// цена предмета из вопроса без зачёта корпуса (с версии 195): её меняют скрипты.
    BuyItem {
        id: u32,
        #[serde(default)]
        swap: Option<bool>,
        #[serde(default)]
        price: Option<u32>,
    },
    /// Открыт экран магазина снаряжения или его сетка построена заново (протокол 120): магазин места — порядком ячеек.
    ShopOpen,
    SellItem {
        id: u32,
    },
    Install {
        id: u32,
        on: bool,
    },
    RepairHull,
    RepairItem {
        id: u32,
        /// Ответ «да» на вопрос об узлах у орудия «за узлы» (`FormShip.RepairMsgEnoughNode`, [`RejectCode::AskNodes`]).
        /// С версии 142.
        nodes: bool,
    },
    Refuel,
    /// Слот 3 «зарядка / заправка»: `n` единиц топлива баку или цистерне либо зарядов ракетному
    /// орудию `id` корабля экрана. С версии 68.
    Refill {
        id: u32,
        n: u32,
    },
    /// «Зарядить все»: ракетные орудия на местах (`hold` — в трюме), кроме `except` (предмет в
    /// руке). С версии 68.
    LoadAll {
        hold: bool,
        except: Option<u32>,
    },
    /// Окно маскировки «хамелеон»: `None` — выключить, `Some(с)` — серия `с` 0…2. С версии 69.
    Chameleon {
        series: Option<u8>,
    },
    /// Экран корабля. С версии 11. Поставить предмет из трюма или со склада места в место `slot`:
    /// орудие — место орудий 0…4, артефакт — место артефактов 0…3, у видов 43…49 номер не важен; занятое место —
    /// замена, бывший предмет места — в трюм не надетым. Снять в трюм — `Install { on: false }`.
    Place {
        id: u32,
        slot: u8,
    },
    /// Выбросить через шлюз: на планете исчезает, в космосе ложится в звезду.
    Drop {
        id: u32,
    },
    /// Часть стопки протоплазмы или счётного предмета: `count` единиц стопки `id` выбросить,
    /// продать или взять со склада в трюм — окна количества `ThrowItem`, `SellItem`, `FromStorageItem`. С версии 121.
    StackPart {
        id: u32,
        count: u32,
        op: StackOp,
    },
    /// Выбросить через шлюз `count` единиц товара `kind`. С версии 60.
    DropGoods {
        kind: u8,
        count: u32,
    },
    /// Применить артефакт корабля — панель «использовать». С версии 56.
    UseItem {
        id: u32,
        #[serde(default)]
        hand: mv_core::ml::ShipHand,
    },
    /// Вживить микромодуль `module` из трюма в предмет `item` корабля. С версии 87.
    Implant {
        module: u32,
        item: u32,
    },
    /// Склад места (обитаемая планета): положить с корабля; взять в трюм; заменить корпус корпусом со склада (старый —
    /// на склад). `SellItem` продаёт и со склада места.
    ToStorage {
        id: u32,
    },
    FromStorage {
        id: u32,
    },
    SwapHull {
        id: u32,
    },
    /// Товар на склад места и со склада в трюм: `count` штук вида `kind`. Цена записи склада —
    /// доля суммы стоимости трюма. С версии 61.
    GoodsToStorage {
        kind: u8,
        count: u32,
    },
    GoodsFromStorage {
        kind: u8,
        count: u32,
    },
    /// Продать `count` штук товара `kind` прямо со склада места — сделка с рынком места, как из трюма; трюм не
    /// меняется. Отказы — как у продажи предмета со склада. С версии
    /// 70.
    SellStoredGoods {
        kind: u8,
        count: u32,
    },
    /// Выбросить `count` штук товара `kind` прямо со склада места в шлюз — на планете и у станции выброшенное
    /// уничтожается, денег нет. С версии 109.
    DropStoredGoods {
        kind: u8,
        count: u32,
    },
    /// Необитаемая планета: зонд трюма `item` на орбиту `orbit` (свой, стоявший там, — в
    /// трюм), свой зонд с орбиты в трюм, открытая находка клетки сетки `col`, `row` — игроку. С версии 63.
    ProbeToOrbit {
        item: u32,
        orbit: u8,
        /// Ожидаемый зонд цели, None — пустая орбита.
        target: Option<u32>,
    },
    /// `item` здесь и в [`Cmd::ProbeSwap`] — зонд, который игрок взял в руку: при общих зондах напарник мог поставить на
    /// орбиту другой, тогда отказ; 0 — не проверять.
    ProbeFromOrbit {
        orbit: u8,
        #[serde(default)]
        item: u32,
    },
    /// Зонд с орбиты `from` — на орбиту `to`; зонд, стоявший на `to`, — в трюм; `from = to` — возврат из руки. С версии 140.
    ProbeSwap {
        from: u8,
        to: u8,
        #[serde(default)]
        item: u32,
        /// Ожидаемый зонд цели, при возврате — тот же предмет.
        target: Option<u32>,
    },
    /// Первая открытая находка клетки. За время доставки её мог забрать напарник.
    TakeFind {
        planet: u32,
        item: u32,
        col: u8,
        row: u8,
    },
    /// Полный ремонт надетого и корпуса одной суммой. `nodes` — ответ на вопрос об орудиях «за
    /// узлы» ([`RejectCode::AskAllNodes`], [`RejectCode::AllNeedNodes`]): `None` — вопроса не было, `Some(false)` —
    /// без них. С версии 142. `hand` — предмет в руке: не чинится, а после починки сам встаёт на место.
    RepairAll {
        nodes: Option<bool>,
        #[serde(default)]
        hand: Option<u32>,
    },
    /// Открыть экран правительства: сервер сдаёт готовое задание и отвечает [`ServerMsg::Gov`]. С версии 14.
    GovOpen,
    /// «Есть ли для меня специальное задание?» — ответ [`ServerMsg::Gov`] с отказом или предложением.
    QuestAsk,
    /// «Я берусь за это задание» с уровнем торга −1 («полегче»), 0, +1 («потруднее»).
    QuestAccept {
        haggle: i8,
    },
    /// «Мне надо подумать».
    QuestDecline,
    /// «Отказываюсь выполнять это задание» (`FormGov.I_PlanetQuestClose`, только у планетного квеста): запись
    /// «отвергнуто навсегда», ответ — [`GovReply::Refuse`] `FormGov.GovAfterPlanetQuestClose`. С версии 82.
    QuestClose,
    /// Планетарный бой правительства: «Я берусь» и вид поддержки — 1 без поддержки
    /// (`PlayerBeforeBattleNone`), 2 подкрепление (`…Help`, нет у карты без подкреплений), 3 бомбардировка
    /// (`…Damage`). Принято — сервер шлёт [`ServerMsg::RobotStart`]. С версии 35.
    RobotTake {
        support: u8,
    },
    /// «Я отказываюсь в этом участвовать» (`FormGov.I_PlanetBattleQuestClose`): ответ — [`GovReply::Refuse`]
    /// `FormGov.GovAfterBattlePlanetQuestClose`. С версии 35.
    RobotClose,
    /// Отказ от всех боёв, подтверждённый (`…RejectAllConfirmYes`): ответ — [`GovReply::Refuse`]
    /// `FormGov.I_PlanetBattleRejectAllConfirmAfterYes`. Вопрос и «нет» — у клиента. С версии 35.
    RobotRejectAll,
    /// Ответ после сдачи (`FormGov.PlanetBattle.PlayerAfterCancelNormal` / `…Prison`): ответ — [`GovReply::Refuse`]
    /// `GovBeforeNormal` или `GovBeforePrison` (`…PirateClan`). С версии 35.
    RobotSurrender {
        prison: bool,
    },
    /// Взятка правительству планеты — оплата: ответ — [`ServerMsg::Gov`] без реплики, деньги и
    /// отношения — в `Me`. Вопрос, «нет» и `GotoPB` — у клиента. С версии 71.
    GovBribe,
    /// Купить карту соседнего созвездия — «да»: ответ — [`ServerMsg::Gov`] без реплики, деньги — в
    /// `Me`, созвездие — в карте. Вопрос и «нет» — у клиента. С версии 72; `place` и `price` — из показанного вопроса
    /// ([`MapInfo`]): предложение уже другое — отказ [`RejectCode::OfferChanged`], с версии 188.
    GovBuyMap {
        place: u32,
        price: i64,
    },
    /// Поручиться за заключённого `ship`: ответ — [`ServerMsg::Gov`] без реплики, деньги — в `Me`.
    /// Список, вопрос и «нет» — у клиента. С версии 73.
    GovBail {
        ship: ShipId,
        price: i64,
    },
    /// Ответ «в тюрьму» на приветствии [`GovView::prison`]: арест и тюремный квест — экран
    /// квеста всем ([`ServerMsg::Quest`]). С версии 76.
    GoToPrison,
    /// «Далее» после выхода из тюрьмы: ответ — [`ServerMsg::Gov`]
    /// с репликой `…GovAfterPrisonNext` ([`GovReply::Refuse`]) или сданным заданием и главным меню. С версии 76.
    PrisonContinue,
    /// Ролик [`MeView::video`] кончился: `shown` — показан до конца или
    /// пропущен клавишей, кнопкой мыши, закрытием экрана; `false` — не показан
    /// (3: файл не открылся, «без видео»). Ролик не ждёт игрока — отказ [`RejectCode::NoVideo`]. С версии 79.
    VideoDone {
        shown: bool,
    },
    /// «Поднять навык» `skill` (0 точность, 1 манёвренность, 2 техника, 3 торговля, 4 обаяние, 5 лидерство) за
    /// свободный опыт. С версии 15.
    RaiseSkill {
        skill: u8,
    },
    /// Удалить сообщение игрока с ключом `key`. С версии 17.
    DeleteMessage {
        key: String,
    },
    /// Удалить сообщение номер `index` в списке `MeView.messages`. С версии 42.
    DeleteMessageAt {
        index: u32,
        key: String,
        /// Отпечаток сообщения ([`message_ident`]), 0 — нет. С версии 104.
        ident: u32,
    },
    /// Сообщение номер `index` (ключ `key`) прочитано — мышь над значком. С версии 42.
    ReadMessage {
        index: u32,
        key: String,
        /// Отпечаток сообщения ([`message_ident`]), 0 — нет. С версии 104.
        ident: u32,
    },
    /// Экран наград: поменять местами награды `i`, `j` своего корабля. С версии 39.
    RewardsSwap {
        i: u32,
        j: u32,
    },
    /// Экран наград: число видимых наград := `n` (1…длина списка). С версии 39.
    RewardsVisible {
        n: u32,
    },
    /// Бортовой журнал открыт: новости по месту, ответ [`ServerMsg::Journal`]. С версии 44.
    JournalOpen,
    /// Запись в журнал (день ставит сервер; пустая — отказ `EmptyRecord`). С версии 44.
    JournalAdd {
        text: String,
    },
    /// Удалить запись журнала номер `index`. С версии 44.
    JournalDelete {
        index: u32,
    },
    /// Очистить журнал. С версии 44.
    JournalClear,
    JournalNewsClear,
    /// Скан корабля `target`: ответ [`ServerMsg::Scan`] или отказ. С версии 45.
    Scan {
        target: ShipId,
    },
    /// Открыть разговор на станции, к которой пристыкован корабль: ответ [`ServerMsg::Talk`]. С версии 19.
    TalkOpen,
    /// Ответ `id` текущего разговора на станции: новый [`ServerMsg::Talk`]. С версии 19.
    TalkAnswer {
        id: u32,
    },
    /// Закрыть разговор на станции. С версии 19.
    TalkClose,
    /// Итог экрана выбора лица `ML.SelectFace` при смене подданства: выбор или отказ (`None`).
    /// Разговор должен ждать экрана (выход `face`); после команды — новый [`ServerMsg::Talk`]. С версии 67.
    ChangeNation {
        pick: Option<NationPick>,
    },
    /// Запустить текстовый квест задания вида 2 на планете-цели (кнопка `QuestInfo_Run`). С версии 27.
    QuestRun,
    /// Голос за ответ окна квеста: `id` из [`QuestAnswer`] (−1 «далее», −2 кнопка исхода). С версии 27.
    QuestVote {
        id: i32,
        run: u32,
        page: u32,
    },
    /// Ответ `id` (номер ответа [`HailInfo::answers`]) на текущий оклик ИИ; закрыть окно или `Esc` — ответ «нет».
    /// Применяется в начале следующего дня. С версии 25.
    HailAnswer {
        id: u32,
    },
    /// Поговорить с кораблём `ship` своей звезды по щелчку (в радаре, не станция): окно — [`ServerMsg::Hail`] вида 4,
    /// ответы — [`Cmd::HailAnswer`]. С версии 29.
    ShipTalk {
        ship: ShipId,
    },
    /// Закрыть разговор с кораблём («выход», `Esc`). С версии 29; клиент шлёт [`Cmd::WindowAnswer`].
    ShipTalkClose,
    /// Клавиши экрана системы. С версии 48: форсаж вкл/выкл (`F`).
    Afterburner {
        on: bool,
    },
    /// Подбор предметов: `all` — все, что захват может взять (`Num .`), иначе в зоне захвата (`Num 0`). С версии 48.
    PickupToggle {
        all: bool,
    },
    /// Щелчок по предмету в космосе: в список подбора или из него. С версии 107.
    PickupItem {
        item: u32,
    },
    /// Запомнить цены видимых мест (`Insert`) или одного места `obj` (правый щелчок; станция — с битом корабля). Итог —
    /// новый `Me` с сообщениями; ничего не записано — отказ `NotNeeded`. С версии 48.
    RememberPrices {
        obj: Option<u32>,
    },
    /// Убрать сообщения о ценах (`F11`), а если их нет — все удаляемые. С версии 48.
    ClearGoodsMessages,
    /// Заметка игрока — сообщение вида 7 с текстом `text`. Итог — новый `Me`; пустой текст — `EmptyRecord`, такая заметка уже есть —
    /// `NotNeeded`. С версии 92.
    UserNote {
        text: String,
        /// Ключ `GOODS <n>` заметки «запомнить» поиска; 0 — без ключа. С версии 106.
        #[serde(default)]
        goods: u32,
    },
    /// Настройка `FilmSpeed` клиента 0…3: сервер по ней ждёт конца плёнки перед сутками
    /// автопрокрутки. Мира не меняет. С версии 93. `days` — `CountFilmSave` клиента 1…100:
    /// столько записей истории полётов сервер хранит игроку и пишет в сохранение; 0 — не прислан (7). С версии 136.
    FilmSpeed {
        speed: u8,
        #[serde(default)]
        days: u8,
    },
    /// Настройки клиента для скриптов: размер экрана игры и пары «ключ —
    /// значение» его `CFG.TXT`. Шлёт при входе и после смены
    /// настроек. Мира не меняет (ход не двигает). С версии 137.
    GameOptions {
        res: (i32, i32),
        opts: Vec<(String, String)>,
    },
    /// Событие элемента штатного экрана с кодом интерфейса: форма `ML.<form>`, номер элемента в
    /// её описании (`mv_core::ml`), вид кода (`PRESS`, `ENTER`, `LEAVE`, `RIGHT`, `KEY`), клавиша Windows и
    /// модификаторы (Shift 1, Ctrl 2, Alt 4) у `KEY`. Код исполняет сервер. С версии 139.
    UiCode {
        form: String,
        node: u32,
        kind: u8,
        key: i32,
        keymod: i32,
        /// У клиента идёт плёнка суток — `IsFilm` кода (W173). С версии 140.
        #[serde(default)]
        film: bool,
        #[serde(default)]
        hand: mv_core::ml::ShipHand,
    },
    /// Комплектация `k` 0…9: запомнить; выбрать (`install` — надеть). С версии 48. `hand` — предмет
    /// в руке: в наборах не участвует.
    ComplSave {
        k: u8,
        #[serde(default)]
        hand: Option<u32>,
    },
    ComplPick {
        k: u8,
        install: bool,
        #[serde(default)]
        hand: Option<u32>,
    },
    /// Цель орудию места `place` (0…4): объект вида `kind` (1 корабль, 2 предмет, 3 астероид, 4 снаряд) с номером `id`;
    /// `расстояние ≤ дальность` на момент команды, иначе `OutOfRange`. С версии 30.
    AimWeapon {
        place: u8,
        kind: u8,
        id: u32,
    },
    /// Снять цель орудия места `place`. С версии 30.
    ClearWeaponTarget {
        place: u8,
    },
    /// Снять цели всех орудий (преследование остаётся). С версии 30.
    ClearTargets,
    /// «Атака с преследованием» корабля `ship`: в начале суток — приказ следовать на дистанции выстрела, цели орудиям в
    /// дальности, прочим — нет. С версии 30.
    Pursue {
        ship: ShipId,
    },
    /// Снять «атаку с преследованием». С версии 30.
    PursueStop,
    /// Приказ по кораблю щелчком: корабль `ship` своей звезды — `mode` 0 «рядом» (следовать, вид 0),
    /// 1 «на дистанции выстрела» (вид 1), 2 «атака с преследованием» (как [`Cmd::Pursue`]), 3 — по отношению корабля к
    /// игроку («война» — атака, иначе «рядом»); корабль, которого нельзя целить, вместо атаки и «на дистанции» — «рядом».
    /// С версии 52.
    Follow {
        ship: ShipId,
        mode: u8,
    },
    /// Купить у собеседника по щелчку `count` единиц товара `kind` на экране товаров «космос»;
    /// отказы `NoGoods`, `NoSpace`, `NoMoney`, `NoTalk`. С версии 31.
    ShipTradeBuy {
        kind: u8,
        count: u32,
    },
    /// Продать собеседнику `count` единиц товара `kind` (пределы — его место и деньги). С версии 31.
    ShipTradeSell {
        kind: u8,
        count: u32,
    },
    ShipTradeClose,
    /// Склад места по ячейкам: предмет `id` — с корабля или с этого склада — в ячейку `cell`
    /// (занята — вставка со сдвигом номеров ≥ `cell`; ячейка `cell + 1` пуста — номера > `cell` на −1). С версии 99.
    StoreAt {
        id: u32,
        cell: i32,
    },
    /// Товар из трюма — `count` штук вида `kind` — в ячейку `cell` склада: слияние с записью вида — запись переезжает в
    /// `cell`. С версии 99.
    GoodsStoreAt {
        kind: u8,
        count: u32,
        cell: i32,
    },
    /// Запись товара склада вида `kind` (взятая в руку) — в ячейку `cell`. С версии 99.
    StoredGoodsAt {
        kind: u8,
        cell: i32,
    },
    /// Предмет из руки `hand` на предмет корабля `target`. С версии 121.
    ItemOnItem {
        hand: u32,
        target: u32,
    },
    /// Товар из трюма — `count` штук вида `kind` — на предмет корабля `target`. С
    /// версии 121. `store` — товар со склада места (с версии 152): на предмет трюма `count` — число из окна количества,
    /// итог 0 — товар в трюм как обычно; в слоте и на корпусе — весь товар руки, итог 0 — товар остаётся на складе.
    GoodsOnItem {
        kind: u8,
        count: u32,
        target: u32,
        store: bool,
    },
    /// Экран вида `form` открыт или закрыт. С
    /// версии 121.
    Form {
        form: u8,
        open: bool,
    },
    /// Экран корабля `ship`: открыт, закрыт, заново, «взять со склада в руку» (события 24…29). С версии 121.
    ShipForm {
        ship: u32,
        mode: u8,
    },
    /// Экран сканера корабля `ship` закрыт (25). С версии 121.
    ScanClose {
        ship: u32,
    },
    /// Карточка под курсором. С версии 121.
    Card {
        kind: u8,
        id: u32,
        ship: u32,
        place: u32,
    },
    /// Предмет или товар в руке на экране корабля — подсветка целей (события 58…60), ответ — [`MeView::usable`]. С
    /// версии 121.
    Usability {
        ship: u32,
        hand: u32,
        goods: u8,
        count: u32,
    },
    /// Своя цель на карте: объект под курсором, щелчок (события 53, 54), ответ — [`MeView::custom_target`]. `obj` = 0 —
    /// пустое место: проверка есть и над ним, а `click` — снять режим без события. С версии 121.
    CustomTarget {
        obj: u32,
        click: bool,
    },
    /// Ответ на модальное окно скрипта `id` ([`ServerMsg::ScriptAsk`]). С версии 124.
    ScriptAnswer {
        id: u64,
        answer: ScriptAnswer,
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
    /// Посадка по щелчку. Смещение от центра планеты в координатах мира.
    LandAt {
        planet: PlanetId,
        x: f64,
        y: f64,
    },
    /// Шаг «Продать всё» из трюма игрока или со склада.
    SellAllItem {
        id: u32,
    },
    /// Перенумеровать ячейки у места посадки. Сами записи остаются в порядке списка.
    SortStorage(mv_core::ml::StorageSort),
    /// Транклюкатор `id` лёг из руки в ячейку трюма экрана корабля (`hold`) или склада места: следом
    /// за переносом, меняет хозяина дрона внутри. Кнопки «всё из трюма на склад» и «всё со склада в
    /// трюм» его не шлют.
    HandPut {
        id: u32,
        hold: bool,
    },

    /// Щелчок по пустому месту: лететь в точку, но без лишних коротких суток в конце пути — точку
    /// переносит сервер. [`Cmd::MoveTo`] — ровно в точку.
    MoveClick {
        x: f64,
        y: f64,
    },
    /// Порядок ячеек полосы трюма — пишется в сохранения; как в [`MeView::hold`]. С версии 182.
    HoldOrder(Vec<(u8, u8, u32)>),
    /// Предмет корабля прошёл через руку и вернулся: в конец списка,
    /// орудие без цели; `slot` — место, с которого снят.
    HandBack {
        id: u32,
        slot: Option<u8>,
    },
    /// «Отмена» вопроса о переливе или вживлении над предметом трюма `target`: события 19 и
    /// 20, затем предмет `hand` в трюм.
    HoldPut {
        hand: u32,
        target: u32,
    },
    /// «Всё со склада в трюм» и «всё из трюма на склад»; взятое в руку не участвует.
    AllFromStorage {
        hand: mv_core::ml::ShipHand,
    },
    AllToStorage {
        hand: mv_core::ml::ShipHand,
    },
    /// Продать `count` штук товара из руки; `store` — взят со склада места. Остаток — в трюме
    /// игрока.
    SellHandGoods {
        kind: u8,
        count: u32,
        store: bool,
    },
    /// Щелчок по диску звезды: лететь ровно в точку; в отличие от [`Cmd::MoveTo`]
    /// «преследование» не снимается.
    MoveStar {
        x: f64,
        y: f64,
    },
    /// Скан правой кнопкой: свой порядок проверок, свой транклюкатор — всегда.
    ScanRight {
        target: ShipId,
    },
    /// Щелчок по своему кораблю: приказа нет, «преследование» снято.
    Stop,
    /// Зонд трюма `item` уложен щелчком в ячейку полосы панели исследования: в конец списка
    /// снаряжения, цель снята.
    ProbeLay {
        item: u32,
    },
    /// Новое имя своего транклюкатора, чей экран корабля открыт.
    RenameDrone {
        name: String,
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
    /// «Прыжок» карты галактики, открытой скриптом в режиме 0: телепорт к звезде.
    MapTeleport {
        star: StarId,
    },
    /// Двойной щелчок по предмету в космосе: первым в список подбора, даже если уже отмечен.
    PickupFirst {
        item: u32,
    },
    Cheat(mv_core::cheat::Call),
    /// Обмен с другим игроком: предложить `count` единиц товара вида `goods` или, без него, предмета трюма
    /// `item` (не стопка — 1); 0 — убрать строку. С версии 190.
    ExchangePut {
        item: u32,
        goods: Option<u8>,
        count: u32,
    },
    /// Предложить деньги — всего столько. С версии 190.
    ExchangeMoney {
        money: u32,
    },
    /// Согласие с обменом, каким игрок его видел ([`ExchangeInfo::rev`]), или его снятие. С версии 190.
    ExchangeOk {
        rev: u32,
        ok: bool,
    },
    /// Ответ `id` окна разговора или оклика [`HailInfo`] с меткой `mark` ([`HailInfo::mark`]); `None` — закрыть разговор
    /// («выход», `Esc`). Окно у сервера уже другое — отказ [`RejectCode::WindowChanged`] без действия. С версии 191.
    WindowAnswer {
        mark: u64,
        id: Option<u32>,
    },
    /// Возврат в главное меню правительства, который показал сам клиент: сервер собирает меню заново — ответ [`ServerMsg::Gov`] без реплики и
    /// строки вставок скриптов ([`ServerMsg::Talk`]). С версии 191.
    GovMenu,
}

/// Вид системы в момент сохранения. Хозяина камеры
/// определяет сервер по соединению, номер корабля от клиента не нужен.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveView {
    pub day: u32,
    pub star: StarId,
    pub x: i32,
    pub y: i32,
    pub follow: bool,
    pub panel: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClientMsg {
    Hello {
        protocol: u32,
        name: String,
        #[serde(default)]
        mods: Option<Vec<String>>,
    },
    Command(Cmd),
    /// Сохранить партию под именем `name` (имя файла без расширения); `replace` — имя своего сохранения, которое
    /// сначала удаляется (выбранная строка окна сохранения). С версии 32.
    Save {
        name: String,
        replace: Option<String>,
    },
    /// Быстрое сохранение: прежние сдвигаются на `slots` (0…9) слотов — `QuickSave` →
    /// `QuickSave2` → … → `QuickSave<slots + 1>`, затем пишется новое `QuickSave`. Ответ — [`ServerMsg::Saved`]. С
    /// версии 33.
    QuickSave {
        slots: u8,
    },
    /// Ввод участника боя аркады к такту `tick` (номер такта, к которому ввод относится; раньше текущего — в силе со
    /// следующего). Не участник не шлёт. С версии 34.
    ArcadeInput {
        battle: u32,
        tick: u32,
        input: ArcadeInput,
    },
    /// Экран корабля в бою аркады открыт (`open`) или закрыт участником: открыт — прочность корпуса в мире := прочность в бою, бой ждёт; закрыт — орудия
    /// собираются заново вводом [`ArcadeInput::rearm`] к следующему такту. Смена снаряжения — по правилу
    /// `ABChangeEq` (36). С версии 140.
    ArcadeShip {
        battle: u32,
        open: bool,
    },
    /// Итог планетарного боя от его владельца: код `Run` (0 закрыто, 1 меню, 2 поражение,
    /// 3 победа, 4 сдача; сбой с ответом «ОК» на `FormGov.BattlePlanetQuestCrashed` — 3) и 6 чисел статистики (время,
    /// построено и убито роботов, построено и убито турелей, разрушено зданий). С версии 35.
    RobotResult {
        battle: u32,
        code: i32,
        stats: [i32; 6],
    },
    /// Запрос предсказанного пути: ответ — [`ServerMsg::ShipPath`] или [`ServerMsg::AsteroidPath`].
    /// С версии 38.
    Path(PathTarget),
    /// Поиск инфоцентра: ответ — [`ServerMsg::SearchResult`]. С версии 104.
    Search(SearchQuery),
    /// Рейтинг рейнджеров открыт: ответ — [`ServerMsg::Rating`]. Выдающимся без лица мир ставит
    /// лицо. С версии 47.
    Rating,
    /// Портрет раскрытой строки рейтинга показан: кораблю без лица мир ставит лицо, ответ —
    /// [`ServerMsg::Rating`], если лицо поставлено. С версии 108.
    RatingFace(ShipId),
    /// Вход из главного меню «Войти» (версия 94): как [`ClientMsg::Hello`], но новое имя — новый рейнджер с выбором
    /// экрана создания `ranger` в звезде хоста; известное имя — свой прежний корабль, выбор не читается.
    Join {
        protocol: u32,
        name: String,
        ranger: NewRanger,
        /// Набор модов клиента, как у [`ClientMsg::Hello`]. С версии 138.
        #[serde(default)]
        mods: Option<Vec<String>>,
    },
    /// Экран «Войти» открыт с адресом этого сервера: подключение без игрока — «входит» `name` (лобби, версия 95). Сам
    /// вход — отдельным подключением ([`ClientMsg::Join`] или `Hello`); это закрывается.
    Joining {
        protocol: u32,
        name: String,
    },
    Ping {
        t: u64,
        rtt: Option<u32>,
        idle: Option<u32>,
    },
    /// Строка в чат партии: сервер режет до [`CHAT_MAX`] знаков без управляющих и рассылает всем
    /// игрокам [`ServerMsg::Chat`]; чат выключен хостом или пусто — молча отбрасывается. С версии 111.
    Chat {
        text: String,
        /// Ссылки на предметы строки (`[имя]` в тексте по порядку), не больше [`CHAT_LINKS`].
        items: Vec<ItemInfo>,
    },
    /// Вход в лобби боя арены на сервере «только аркада»: имя, набор модов (как у [`ClientMsg::Hello`]);
    /// `key` — ключ своего сервера у создавшего (с ним вход — создатель); `face` — код портрета игрока. Отказ — [`ServerMsg::Error`] и разрыв. С версии 143.
    Arena {
        protocol: u32,
        name: String,
        mods: Option<Vec<String>>,
        key: Option<u64>,
        face: String,
    },
    /// Создатель меняет настройки боя арены. С версии 143.
    ArenaSet(ArenaSettings),
    /// Игрок готов (или нет) к бою арены. С версии 143.
    ArenaReady(bool),
    /// Создатель начинает бой арены: все прочие готовы, игроков 2…4. С версии 143.
    ArenaGo,
    /// Вход в комнату текстового квеста на сервере «только квест»: имя, набор модов (как у
    /// [`ClientMsg::Hello`]); `key` — ключ своего сервера у создавшего (с ним вход — создатель); `face` — код портрета
    /// (как у [`ClientMsg::Arena`], с версии 147). Отказ — [`ServerMsg::Error`] и разрыв. Голос в квесте —
    /// [`Cmd::QuestVote`] в [`ClientMsg::Command`]. С версии 143.
    Tq {
        protocol: u32,
        name: String,
        mods: Option<Vec<String>>,
        key: Option<u64>,
        face: String,
    },
    /// Создатель выбирает квест комнаты: имя блока записи списка `ML.LoadQuest`.
    /// С версии 143.
    TqPick(String),
    /// Создатель начинает выбранный квест; посреди прохождения — заново тот же (`R`). С версии 143.
    TqGo,
    /// Хаб: список комнат сервера — ответ [`ServerMsg::HubRooms`], затем разрыв. С версии 143.
    HubList {
        protocol: u32,
    },
    /// Хаб: создать комнату `room` от имени `name`; набор модов — как у [`ClientMsg::Hello`]. Партия из файла — следом
    /// [`ClientMsg::HubChunk`] до размера файла. Комната готова — [`ServerMsg::HubEnter`], дальше подключение —
    /// комнаты: вход как в свой сервер (`Hello` / `Join` / `Arena` / `Tq`). Отказ — [`ServerMsg::Error`] и разрыв. С
    /// версии 143.
    HubCreate {
        protocol: u32,
        name: String,
        mods: Option<Vec<String>>,
        room: HubNew,
        /// Пароль партии; пусто — вход свободный. У боя и квеста не действует. С версии 183.
        password: String,
    },
    /// Кусок файла партии для [`HubNew::Load`], сжатого gzip, — не больше [`HUB_CHUNK`] байт. С версии 143.
    HubChunk(Vec<u8>),
    /// Хаб: войти в комнату `room` (ответ [`ServerMsg::HubEnter`], дальше — как [`ClientMsg::HubCreate`]). С версии 143.
    HubJoin {
        protocol: u32,
        mods: Option<Vec<String>>,
        room: u32,
    },
    /// Непрерывные ходы: поставить (`true`) или снять паузу — любой игрок; всем — [`ServerMsg::Flow`] с его
    /// именем. В режиме «по готовности» — мимо. С версии 144.
    Pause(bool),
    /// Хозяин партии меняет скорость непрерывных ходов (ползунок под картой); от прочих — мимо. С версии 144.
    DaySpeed(DaySpeed),
    FilmDone {
        day: u32,
    },
    /// Хаб: набор модов сервера и его файлы — ответ [`ServerMsg::HubModList`], затем разрыв. С версии 146.
    HubMods {
        protocol: u32,
    },
    /// Хаб: файлы модов по путям списка [`HubModList::files`] — по порядку, каждый кусками [`ServerMsg::HubModData`]
    /// до его размера (файл в 0 байт кусков не имеет), затем разрыв. Пути не из списка — [`ServerMsg::Error`]. С версии
    /// 146.
    HubModGet {
        protocol: u32,
        files: Vec<String>,
    },
    /// Обновление клиента: опись последнего комплекта сервера — ответ
    /// [`ServerMsg::UpdateManifest`], затем разрыв. `build` — сборка клиента (для журнала сервера). **Вне версии
    /// протокола:** старый клиент спрашивает новый сервер, поэтому номер варианта и поля не меняются никогда — новые
    /// варианты [`ClientMsg`] только после [`ClientMsg::UpdateGet`] (тест `update_variants_frozen`). С 146.
    UpdateCheck {
        build: String,
    },
    /// Обновление: файлы комплекта по путям описи — по порядку кусками [`ServerMsg::UpdateData`], затем разрыв; путь не
    /// из описи — [`ServerMsg::Error`]. Вне версии протокола (как [`ClientMsg::UpdateCheck`]). С 146.
    UpdateGet {
        files: Vec<String>,
    },
    /// Отчёт об ошибке: сохранение партии на этот миг — ответ [`ServerMsg::BugSave`] только просившему; в
    /// папку сохранений сервера ничего не пишется. С версии 154.
    BugSave,
    /// Отчёт об ошибке хабу: текст игрока, служебная строка (ход, звезда, сборка, моды) и опись вложений
    /// `files`; следом — вложения по порядку описи кусками [`ClientMsg::BugChunk`] до их размера. Ответ —
    /// [`ServerMsg::BugAccepted`] или [`ServerMsg::Error`], затем разрыв. **Вне версии протокола**, как
    /// [`ClientMsg::UpdateCheck`]: отчёт доходит и от клиента другой сборки, поэтому номера вариантов и поля не меняются
    /// (тест `bug_variants_frozen`). С 154.
    BugReport {
        build: String,
        text: String,
        meta: String,
        files: Vec<BugFile>,
    },
    /// Кусок вложения отчёта об ошибке — не больше [`HUB_CHUNK`] байт. Вне версии протокола. С 154.
    BugChunk(Vec<u8>),
    /// Ответ на предложение войти в активность [`ServerMsg::JoinOffer`]: присоединиться или отказаться.
    /// С версии 157.
    JoinAnswer {
        id: u32,
        join: bool,
    },
    /// Готовность привязана к выбранному квесту.
    TqReady {
        quest: String,
        ready: bool,
    },
    /// Временный возврат из прохождения в комнату и обратно.
    TqWatch(bool),
    ArenaLoaded(u32),
    ArenaLimit(u8),
    ArenaKick(PlayerId),
    ArenaPassword(String),
    /// Пароль передаётся только при входе в закрытую комнату.
    ArenaEnter {
        protocol: u32,
        name: String,
        mods: Option<Vec<String>>,
        face: String,
        password: String,
    },
    /// Сохранить вид и партию одним сообщением. Старые варианты остаются для ботов.
    SaveWithView {
        name: String,
        replace: Option<String>,
        view: SaveView,
    },
    QuickSaveWithView {
        slots: u8,
        view: SaveView,
    },
    /// Картой перелёта управляет только хозяин прыжка.
    Transit {
        trip: u32,
        action: TransitAction,
    },
    /// Ключи достижений, полученные в профиле этого клиента, — сразу после [`ServerMsg::Welcome`]: список полученных игрока
    /// в партии приводится к профилю, затем приходят отложенные без него события
    /// ([`ServerMsg::Achievement`]). `None` — профиля нет, список остаётся прежним. Бот не шлёт.
    Profile {
        got: Option<Vec<String>>,
    },
    /// Поверх боя аркады у участника открыт (`open`) или закрыт вопрос о выходе: пока он открыт, бой
    /// стоит, если управляет в нём один этот участник. Общий бой не ждёт.
    ArcadeAsk {
        battle: u32,
        open: bool,
    },
    /// Фоновые образы экрана системы этого игрока в звезде `star` сменились: список создан заново
    /// при уходе в другую звезду или отобран при закрытии экрана. Сервер хранит его для входа и сохранений. С версии 182.
    Sky {
        star: StarId,
        images: Vec<SpaceImageInfo>,
    },
    /// Пароль партии — до [`ClientMsg::Joining`], [`ClientMsg::Hello`] или [`ClientMsg::Join`] на том же
    /// подключении; не подошёл или его нет — [`ServerMsg::PasswordNeeded`] и разрыв. С версии 183.
    PartyPassword(String),
    /// Хозяин партии меняет её пароль; пусто — вход свободный. От прочих — мимо. С версии 183.
    PartyLock(String),
    /// Хаб: войти в чат сервера именем `name`, пока открыто лобби. Ответ — [`ServerMsg::ChatLog`] и
    /// [`ServerMsg::HubPeople`], дальше [`ClientMsg::Chat`] и [`ClientMsg::Ping`]. С версии 183.
    HubChat {
        protocol: u32,
        name: String,
    },
    /// Игрок выходит из партии сам: хаб отдаёт ему сохранение на этот миг — [`ServerMsg::SaveFile`]
    /// `AutoSave`, рвёт связь после него, а партия сразу считает игрока ушедшим. Номер версии не менялся: прежний сервер
    /// такого сообщения не знает и просто рвёт связь, прежний клиент его не шлёт.
    Leave,
    /// Кусок сохранения [`ServerMsg::SavePart`] пришёл: по этим ответам сервер решает, сколько кусков держать в пути. Шлёт
    /// сеть клиента. С версии 184.
    SaveGot,
    /// Обновление с места обрыва: путь описи и сколько байт файла у клиента уже есть. Ответ — как у
    /// [`ClientMsg::UpdateGet`], куски с этого байта. Вне версии протокола; шлётся только серверу, который сам сказал, что
    /// умеет ([`RESUME_TAG`]): прежний такого запроса не разбирает.
    UpdateGetFrom {
        files: Vec<(String, u64)>,
    },
    ActualPaths(bool),
    /// Клиент вошёл заново после обрыва связи, а окно его планетарного боя `battle` всё это время шло: бой ждёт его итога
    /// ([`ClientMsg::RobotResult`]). Шлётся сразу после [`ServerMsg::Welcome`]. С v2.0.7.
    RobotOn {
        battle: u32,
    },
    /// Хаб: файлы модов с места обрыва — путь списка и сколько байт файла у клиента уже есть; ответ — как у
    /// [`ClientMsg::HubModGet`], куски с этого байта. С версии 191.
    HubModGetFrom {
        protocol: u32,
        files: Vec<(String, u64)>,
    },
    /// Первый кадр боя партии готов. Ждём только его участников, не зрителей.
    ArcadeLoaded(u32),
    /// Готовность по последнему показанному входу или итогу суток.
    Readiness {
        turn: u64,
        ready: bool,
        no_flight: bool,
    },
    /// Вход принят в очереди команд клиента. После отката только за ним идут действия нового мира.
    WorldSeen(u64),
    /// Кооперативный бой MatrixNet. Число людей на стороне 1 при старте этого окна.
    /// Если хозяин не вошёл в комнату и играет один, он сообщает 1. С версии 196.
    RobotSeats {
        battle: u32,
        humans: u8,
    },
}

impl ClientMsg {
    /// Готовность со старого экрана не должна завершать следующий ход.
    pub fn command_at(cmd: Cmd, turn: u64) -> Self {
        match cmd {
            Cmd::Ready(ready) => Self::Readiness {
                turn,
                ready,
                no_flight: false,
            },
            Cmd::ReadyNoFlight => Self::Readiness {
                turn,
                ready: true,
                no_flight: true,
            },
            _ => Self::Command(cmd),
        }
    }
}

/// Кусок сохранения в [`ServerMsg::SavePart`]: при 100 КБ/с итог суток ждёт его не дольше шестой доли секунды.
pub const SAVE_PART: usize = 16 * 1024;
/// Предел сохранения в сжатом виде, которое клиент соберёт из кусков.
pub const SAVE_MAX: usize = 256 << 20;

/// Под этим именем кусками [`ServerMsg::SavePart`] идёт не сохранение, а история полётов ([`pack_history`], gzip): вход не
/// ждёт её по медленной связи. Знаков `<` и `>` в именах сохранений не бывает.
pub const HISTORY_FILE: &str = "<history>";

/// Плёнки истории полётов — в байты для [`HISTORY_FILE`].
pub fn pack_history(films: &[FilmRecord]) -> Vec<u8> {
    postcard::to_allocvec(films).unwrap_or_default()
}

/// Обратно; испорчено — `None`.
pub fn unpack_history(raw: &[u8]) -> Option<Vec<FilmRecord>> {
    postcard::from_bytes(raw).ok()
}

/// Сборка сохранения из кусков [`ServerMsg::SavePart`] у клиента.
#[derive(Debug, Default)]
pub struct SaveParts {
    name: String,
    gz: Vec<u8>,
}

impl SaveParts {
    /// Сообщение сервера: кусок сохранения остаётся здесь, последний превращается в [`ServerMsg::SaveFile`], прочее
    /// проходит как есть. `true` — ответить серверу [`ClientMsg::SaveGot`].
    pub fn feed(&mut self, m: ServerMsg) -> (Option<ServerMsg>, bool) {
        let ServerMsg::SavePart {
            name,
            len,
            at,
            data,
        } = m
        else {
            return (Some(m), false);
        };
        if at == 0 {
            self.name = name.clone();
            self.gz.clear();
        }
        let (len, at) = (len as usize, at as usize);
        // Кусок не по порядку или файл сверх предела — не наш: собранное выбросить.
        if name != self.name || at != self.gz.len() || len > SAVE_MAX || at + data.len() > len {
            *self = Self::default();
            return (None, true);
        }
        self.gz.extend_from_slice(&data);
        if self.gz.len() < len {
            return (None, true);
        }
        let done = std::mem::take(self);
        (
            Some(ServerMsg::SaveFile {
                name: done.name,
                gz: done.gz,
            }),
            true,
        )
    }
}

pub const SKY_MAX: usize = 256;

/// Вложение отчёта об ошибке: имя из [`BUG_FILES`] и размер в байтах.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BugFile {
    pub name: String,
    pub size: u64,
}

/// Имена вложений отчёта об ошибке: снимок экрана, сохранение партии (gzip), журнал клиента.
pub const BUG_FILES: [&str; 3] = ["shot.jpg", "save.mvsave.gz", "client.log"];
/// Предел текста отчёта об ошибке, знаков.
pub const BUG_TEXT_MAX: usize = 4000;
/// Предел служебной строки отчёта, знаков.
pub const BUG_META_MAX: usize = 1000;
/// Предел всех вложений одного отчёта, байт.
pub const BUG_FILES_MAX: u64 = 48 << 20;

/// Кусок файла партии в [`ClientMsg::HubChunk`] (кадр команды клиента — до 256 КБ).
pub const HUB_CHUNK: usize = 192 * 1024;

/// Кусок файла мода в [`ServerMsg::HubModData`].
pub const HUB_MOD_CHUNK: usize = 1 << 20;
/// Предел файла мода и всех файлов набора.
pub const HUB_MOD_FILE_MAX: u64 = 1 << 30;
pub const HUB_MOD_TOTAL_MAX: u64 = 32 << 30;
/// Предел числа файлов набора и длины пути.
pub const HUB_MOD_FILES_MAX: usize = 100_000;
const MOD_PATH_MAX: usize = 240;

/// Расширения файлов, которые хаб раздаёт и клиент принимает: данные, картинки, звук, видео, скрипты и
/// квесты игры, модели, карты и страницы справки. Исполняемые файлы Windows не раздаются.
pub const MOD_EXTS: [&str; 34] = [
    "txt", "dat", "pkg", "gi", "gai", "hai", "png", "jpg", "jpeg", "bmp", "tga", "dds", "gif",
    "wav", "ogg", "mp3", "webm", "vdo", "scr", "qm", "qmm", "cmap", "vo", "cvo", "map", "opt",
    "aft", "ico", "psd",
    // Страницы справки модов: клиент открывает их в браузере только по кнопке игрока.
    "htm", "html", "css", "js", "svg",
];

pub fn mod_path_parts(path: &str) -> Option<Vec<&str>> {
    if path.is_empty() || path.len() > MOD_PATH_MAX {
        return None;
    }
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    for p in &parts {
        if p.is_empty()
            || *p == "."
            || *p == ".."
            || p.ends_with('.')
            || p.ends_with(' ')
            || p.chars().any(|c| c.is_control() || "<>:\"|?*".contains(c))
        {
            return None;
        }
        let stem = p.split('.').next().unwrap_or_default().to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ((stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.len() == 4
                && stem.as_bytes()[3].is_ascii_digit());
        if device {
            return None;
        }
    }
    Some(parts)
}

pub fn mod_file_ok(path: &str, mods: &[String]) -> bool {
    let Some(parts) = mod_path_parts(path) else {
        return false;
    };
    let ext = parts
        .last()
        .and_then(|n| n.rsplit_once('.'))
        .map(|(_, e)| e.to_ascii_lowercase());
    if !ext.is_some_and(|e| MOD_EXTS.contains(&e.as_str())) {
        return false;
    }
    mods.iter().any(|m| {
        let Some(mp) = mod_path_parts(m) else {
            return false;
        };
        parts.len() > mp.len()
            && parts
                .iter()
                .zip(&mp)
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubModFile {
    pub path: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

/// Набор модов хаба: моды по порядку `CurrentMod` и все их файлы, которые хаб раздаёт.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubModList {
    pub mods: Vec<String>,
    pub files: Vec<HubModFile>,
}

/// Вид комнаты хаба.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HubKind {
    /// Партия (мир).
    Party,
    /// Бой арены.
    Arena,
    /// Текстовый квест.
    Tq,
}

/// Строка списка комнат хаба.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubRoom {
    pub id: u32,
    pub kind: HubKind,
    /// Создатель (у партии — пилот первого игрока).
    pub title: String,
    /// Игроки в сети.
    pub players: Vec<String>,
    /// Сутки партии (у арены и квеста — 0).
    pub day: u32,
    /// Рейнджеры партии — все, в сети и нет, в порядке мира (первый — создатель); у арены и квеста пусто. С версии 148.
    pub rangers: Vec<HubRanger>,
    /// Настройки партии сейчас (казна, склад, гибель, режим ходов, таймер, чат); у арены и квеста — `None`. С версии
    /// 148.
    pub party: Option<HubParty>,
    /// Набор модов комнаты по порядку (пути `Tweaks\…`; пусто — без модов): его выбрал создатель из модов сервера, войти можно только с тем же. С версии 154.
    pub mods: Vec<String>,
    /// Вход по паролю; сам пароль сервер не раздаёт. С версии 183.
    pub locked: bool,
}

/// Рейнджер партии в строке комнаты хаба (карточка лобби «ВОЙТИ»): портрет — `Bm.Captain.2<раса><лицо>i`, как у
/// [`PlayerInfo`]. С версии 148.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubRanger {
    pub name: String,
    pub race: i32,
    pub face: i32,
    pub online: bool,
}

/// Выбор экрана новой игры для партии хаба (как `mv_server::host::NewParams`, без предпрогона — он у сервера свой).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubNewGame {
    pub seed: i32,
    pub race: u8,
    pub character: u8,
    pub difficulty: [u8; 8],
    /// Свои правила партии; пусто — без тонкой настройки.
    pub rules: Vec<u8>,
    pub face: i32,
    pub skills: [u8; 2],
    pub items: [u8; 2],
    pub iron: bool,
    /// Выбор в GameSettings. Ноль — обычная партия без предыстории.
    pub background: u8,
}

/// Настройки «Мультиплеер» создателя партии хаба: таймер хода, чат, сохранение по суткам (`TurnSaveStep`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubParty {
    #[serde(default)]
    pub private_treasury: bool,
    #[serde(default)]
    pub private_storage: bool,
    #[serde(default)]
    pub private_maps: bool,
    /// Индивидуальный прогресс исследования планет; приватные зонды и находки. С версии 162.
    #[serde(default)]
    pub private_survey: bool,
    #[serde(default)]
    pub private_probes: bool,
    /// Переход на сторону пиратов и прогресс сюжета клана — у каждого свои; иначе вся партия сразу и общий.
    /// С версии 197.
    #[serde(default)]
    pub private_clan_side: bool,
    #[serde(default)]
    pub private_clan_story: bool,
    #[serde(default)]
    pub death_penalty: u8,
    #[serde(default)]
    pub death_capsule: bool,
    pub capsule_days: u16,
    pub timer_ms: Option<u64>,
    pub chat: bool,
    pub turn_save: u32,
    /// Режим ходов: непрерывно с этой скоростью; `None` — «по готовности». С версии 144.
    #[serde(default)]
    pub continuous: Option<DaySpeed>,
    /// Бои партии: кооператив или PvP. С версии 157.
    #[serde(default)]
    pub battle_pvp: ActivityRules,
    /// Игроков в сети не больше. С версии 157.
    #[serde(default)]
    pub max_players: u32,
}

/// Что создать в хабе.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HubNew {
    /// Новая игра («СОЗДАТЬ»).
    New {
        game: Box<HubNewGame>,
        party: HubParty,
    },
    /// Партия из файла («ЗАГРУЗИТЬ»): имя файла с расширением,
    /// размер сжатого gzip файла.
    Load {
        file: String,
        size: u64,
        party: HubParty,
    },
    /// Комната боя арены.
    Arena,
    /// Комната текстового квеста.
    Tq,
    /// [`HubNew::Load`] сохранения, которое сервер, может быть, уже держит: нашёл тот же файл — партия из
    /// своей копии, нет — просит файл ([`ServerMsg::HubUpload`]), и клиент шлёт его как обычно. С версии 187.
    LoadKnown {
        file: String,
        size: u64,
        party: HubParty,
        known: Box<SaveId>,
    },
}

/// Сохранение по содержимому: размер и sha256 файла `.mvsave` (несжатого). С версии 187.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveId {
    pub size: u64,
    pub sha256: [u8; 32],
}

/// Выбор экрана создания персонажа для входа новым именем: раса 0…4, портрет, характер 1…5, два
/// навыка 0…5, два стартовых предмета 1…12. С версии 94.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewRanger {
    pub race: u8,
    pub face: i32,
    pub character: u8,
    pub skills: [u8; 2],
    pub items: [u8; 2],
    /// Выбор в GameSettings. Ноль — обычная партия без предыстории.
    pub background: u8,
}

/// Планетарный бой — что клиент кладёт в задание боя. С версии 35.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RobotStart {
    pub battle: u32,
    /// Владелец: он ведёт бой и шлёт итог; прочие — «идёт бой у <игрок>».
    pub owner: PlayerId,
    /// 0 — задание правительства, 1 — Террон, 2 — заказ скрипта.
    pub entry: u8,
    /// Блок `RobotsMap` (у скрипта — пусто) и файл карты.
    pub map_id: String,
    pub map_file: String,
    /// Три знака впереди текста начала: значок расы брифинга 1…6 и ключ сложности (`11` … `43`).
    pub race: u8,
    pub difficulty: u8,
    /// Тексты начала, победы, поражения: ключи `Lang.dat` (`RobotsMap.<id>.RobotsStart` …); у скрипта — строка
    /// скрипта (ключ или готовый текст). Подстановки `<Star>`, `<Planet>`, `<Player>` — поля ниже, жёлтым.
    pub start: String,
    pub win: String,
    pub loss: String,
    pub star: String,
    pub planet: String,
    pub player: String,
    /// Место: у правительства — «`planet`, `FormShip.StorageInfo.StarInfo` `place_star`»; у Террона — его полное
    /// имя; у скрипта — строка скрипта.
    pub place: String,
    pub place_star: String,
    /// Общий бой: `None` — бой одного владельца. С версии 112.
    #[serde(default)]
    pub net: Option<RobotNet>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RobotNet {
    /// Игроки боя по порядку (владелец среди них).
    pub players: Vec<PlayerId>,
    /// Кто поднимает хост боя (`-host`): игрок на машине сервера (её порт партии уже открыт другим), иначе владелец.
    pub host: PlayerId,
    /// Адрес хоста боя для остальных; пусто — адрес сервера партии, к которому подключён клиент.
    pub addr: String,
    pub port: u16,
    /// Зерно боя (хост отдаёт его гостям сам; здесь — чтобы бой был тем же при повторе).
    pub seed: u32,
    /// Директория выделенного сервера MatrixNet `хост:порт` (протокол 141): бой идёт через неё — `host` (владелец)
    /// создаёт закрытую паролем комнату `room` с картой боя, остальные входят в неё; все люди — за сторону 1, прочие
    /// стороны — ИИ. Проброс порта боя никому не нужен. Пусто — прямой бой (`-host` у `host`, `-join` у прочих).
    #[serde(default)]
    pub matrixnet: String,
    /// Имя комнаты MatrixNet для боя.
    #[serde(default)]
    pub room: String,
    /// Пароль комнаты: посторонние на сервере MatrixNet в неё не войдут.
    #[serde(default)]
    pub pass: String,
    /// Вошли после начала: смотрят бой зрителями, мест не берут. С версии 157.
    #[serde(default)]
    pub watchers: Vec<PlayerId>,
    /// PvP: игроки — на случайных сторонах карты (раскладку считает каждый клиент из `seed`, порядка
    /// `players` и сторон карты комплекта — одинаково), стороны без людей — ИИ; итог каждый шлёт свой. `false` — все
    /// люди за сторону 1. С версии 157.
    #[serde(default)]
    pub pvp: bool,
}

/// Конец планетарного боя: итог применён к миру. Владельцу — реплика правительства
/// после боя (`line`: `GovTextWin` / `GovTextLoss` с `<Money>`; у сдачи — `FormGov.PlanetBattle.GovAfterCancel` и
/// ответы [`Cmd::RobotSurrender`], `answers` — зёрна вариантов `PlayerAfterCancelPrison` и `PlayerGoToPrison`). С
/// версии 35.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RobotEnd {
    pub battle: u32,
    pub owner: PlayerId,
    pub code: i32,
    pub money: i64,
    pub exp: i64,
    pub line: Option<GovLine>,
    pub surrender: bool,
    pub answers: [u32; 2],
    /// Строки дополнительной награды победы; пусто — нет. С версии 39.
    #[serde(default)]
    pub award: String,
}

/// Ввод участника на такт боя — то же, что `mv_arcade::battle::Input`: зажатые клавиши и разовые
/// команды. С версии 34.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArcadeInput {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub fire1: bool,
    pub fire2: bool,
    /// `1…5` — выбор орудия гнезда корпуса с этим номером.
    pub select: Option<u8>,
    /// `Shift+1…5` — перенос орудия этого гнезда между группами.
    pub swap_group: Option<u8>,
    /// Автопилот вкл./выкл.
    pub autopilot: bool,
    /// Пауза.
    pub pause: bool,
    /// Итог разговора Келлера («добить», «уходит»): ставит сервер во ввод владельца после разговора. С версии 65.
    #[serde(default)]
    pub keller: Option<(bool, bool)>,
    /// Пересборка орудий корабля участника после экрана корабля: ставит сервер во ввод владельца.
    /// С версии 140.
    #[serde(default)]
    pub rearm: Option<ArcadeArms>,
    /// Бой арены: игрок вышел из боя — его корабль убирается, как погибший; разрыв связи сервер ставит
    /// так же. С версии 143. Бой партии после победы: выводящий закончил бой у всех, до победы не действует. С версии 181.
    #[serde(default)]
    pub quit: bool,
    /// Alt удерживается, номер предмета от щелчка действует один раз.
    #[serde(default)]
    pub take_near: bool,
    #[serde(default)]
    pub take: Option<u16>,
    /// Чит-код хозяина партии и режимы партии в бою: ставит сервер. С версии 183.
    #[serde(default)]
    pub cheat: Option<ArcadeCheat>,
}

/// Чит-коды в бою аркады. С версии 183.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArcadeCheat {
    /// `BOOM`: смертельный урон всем врагам корабля того, чей это ввод.
    pub boom: bool,
    /// Режим «бог»: корабли игроков неуязвимы.
    pub god: bool,
    /// Режим «патроны»: орудия игроков не тратят заряд.
    pub ammo: bool,
}

/// Орудия корабля игрока в бою аркады: число и аркадные виды 0…17 по порядку гнёзд (до 5). С версии 140.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArcadeArms {
    pub count: u8,
    pub kinds: [u8; 5],
    /// Свободное место в трюме и сила захвата после смены снаряжения. С версии 180.
    pub hold: Option<[i32; 2]>,
    /// Вторая группа огня — биты гнёзд.
    pub second: u8,
    /// Гнёзда корпуса 0…4 этих орудий.
    pub places: [u8; 5],
}

impl ArcadeArms {
    /// `count` ввода, который меняет только место и захват: орудия, их заряд и перезарядка — прежние.
    const KEEP: u8 = u8::MAX;

    /// Только место и захват (награды победы легли в трюм).
    pub fn only_hold(hold: [i32; 2]) -> Self {
        Self {
            count: Self::KEEP,
            hold: Some(hold),
            ..Self::default()
        }
    }

    /// Меняет ли ввод орудия.
    pub fn has_guns(&self) -> bool {
        self.count != Self::KEEP
    }

    /// Ввод `next` вслед за этим в том же такте: одно место орудий не отменяет.
    pub fn then(self, next: Self) -> Self {
        if next.has_guns() {
            next
        } else {
            Self {
                hold: next.hold.or(self.hold),
                ..self
            }
        }
    }

    /// Те же орудия, но в гнёздах корпуса `places`.
    pub fn at(mut self, places: &[u8]) -> Self {
        for (to, &p) in self.places.iter_mut().zip(places) {
            *to = p;
        }
        self
    }

    /// Из списка аркадных видов (лишние сверх пяти отбрасываются), гнёзда — подряд.
    pub fn of(kinds: &[u8]) -> Self {
        let mut a = Self::default();
        for (i, k) in kinds.iter().take(5).enumerate() {
            a.kinds[i] = *k;
            a.places[i] = i as u8;
            a.count = i as u8 + 1;
        }
        a
    }

    pub fn list(&self) -> Vec<u8> {
        self.kinds[..usize::from(self.count.min(5))].to_vec()
    }
}

/// Что корабль игрока уносит из боя в следующий бой того же перелёта: гнёзда (аркадный вид, энергия,
/// такт последнего выстрела), текущие гнёзда групп, прошлые выстрелы групп (гнездо, такт), счётчики бонусов, «раскрытие»
/// невидимости, отметка «стрелял».
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArcadeCarry {
    pub slots: Vec<(u8, i32, u32)>,
    pub cur: [Option<u8>; 2],
    pub last_fired: [(u8, u32); 2],
    pub bonus: [u32; 8],
    pub reveal: u32,
    pub fired: bool,
}

/// Корабль боя аркады (`mv_arcade::party::Foe` и корабль игрока): картинка, прочность и предел, размер, скорость и
/// поворот, орудия (виды предметов 50…67), множитель урона, команда, метка. С версии 34.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArcadeShip {
    pub image: String,
    pub hp: i32,
    pub max_hp: i32,
    pub size: i32,
    pub speed: f64,
    pub turn: f64,
    pub weapons: Vec<u8>,
    pub damage: f64,
    pub team: i32,
    pub label: String,
    pub keller: bool,
    /// Множители `ABShipModifiers` ×100 (`damage`, `recharge`, `speed`, `gravity`, `regen`, `fragility`, `luck`);
    /// `None` — по умолчанию. С версии 36.
    #[serde(default)]
    pub mods: Option<[i32; 7]>,
    /// Действующие артефакты-дроиды игрока: раз в 10 тактов прочность `+ droids`. С общей версии 164.
    #[serde(default)]
    pub droids: i32,
    /// Зерно объекта, если корабль был создан при построении карты перелёта.
    #[serde(default)]
    pub object_seed: Option<u32>,
    #[serde(default)]
    pub free: i32,
    #[serde(default)]
    pub hook: i32,
    /// Вторая группа огня — биты гнёзд.
    #[serde(default)]
    pub second: u8,
    /// Корабль игрока из прошлого боя того же перелёта; `None` — аркада только открыта.
    #[serde(default)]
    pub carry: Option<ArcadeCarry>,
    /// Гнёзда корпуса 0…4 орудий [`ArcadeShip::weapons`]; пусто — подряд.
    #[serde(default)]
    pub places: Vec<u8>,
}

/// Описание боя аркады — всё, чтобы клиент собрал тот же бой без мира (`mv_arcade::battle::Battle::party`): арена
/// (путь файла карты в пакетах), зерно генератора экрана, фон, корабль владельца и противники узла. С версии 34.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArcadeStart {
    /// Номер боя (растёт с каждым боем партии).
    pub battle: u32,
    /// Владелец боя (влетевший в дыру; у заказа — игрок скриптов) и участники, владелец первым.
    pub owner: PlayerId,
    pub participants: Vec<PlayerId>,
    /// Вид входа: 0 — чёрная дыра, 1 — заказ скрипта, 2 — старый гипер.
    pub entry: u8,
    /// Карта арены: путь файла `.map` в пакетах игры (`DATA/ABMap/…`) и ключ (`ABMap.map_3`).
    pub map_file: String,
    pub map: String,
    /// Зерно боя (`Battle::party`) и фон.
    pub seed: u32,
    pub bg: String,
    /// Корабли: владельца (первым) и противники.
    pub player: ArcadeShip,
    #[serde(default)]
    pub partners: Vec<ArcadeShip>,
    pub foes: Vec<ArcadeShip>,
    /// Длина такта, мс (20), и как часто приходит хэш (тактов).
    pub tick_ms: u32,
    pub hash_every: u32,
    /// Множители урона по игроку: бой с Келлером и строка сложности `L6`. С версии 36.
    #[serde(default = "one")]
    pub keller_factor: f64,
    #[serde(default = "one")]
    pub hard_factor: f64,
    /// Келлер среди противников: кадров анимаций и «уходит». С версии 65.
    #[serde(default)]
    pub keller: Option<ArcadeKeller>,
    #[serde(default)]
    pub versus: bool,
    /// Объекты имеют постоянные номера по порядку узла.
    #[serde(default)]
    pub pickups: Vec<ItemInfo>,
    #[serde(default)]
    pub take_near: i32,
    #[serde(default)]
    pub take_reach: i32,
    /// Виды узлов за выходами 1…3 для окраски арены.
    #[serde(default)]
    pub exit_kinds: [Option<u8>; 3],
    /// Номер такта `T` в начале боя: растёт через все бои перелёта.
    #[serde(default)]
    pub tick0: u32,
}

/// Келлер в дыре: кадров анимаций `Ruins.Keller`, части `Ruins.Keller_P1` и ухода
/// `Bm.Ruins.Keller_Out` (из данных — одинаково у всех), «уходит» (день ухода ≠ 0). С версии 65.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArcadeKeller {
    pub frames: u32,
    pub part_frames: u32,
    pub out_frames: u32,
    pub leaving: bool,
}

fn one() -> f64 {
    1.0
}

/// Режим боя арены: кооператив против противников чёрной дыры или все против всех. С версии 143.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArenaMode {
    #[default]
    Coop,
    Versus,
}

/// Настройки боя арены — меняет создатель: арена (ключ `ABMap.map_<n>` списка экрана `ML.LoadAB`),
/// режим, число противников кооператива 1…8 (`None` — по умолчанию: 3 и по одному на каждого игрока сверх первого).
/// С версии 143.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArenaSettings {
    pub map: String,
    pub mode: ArenaMode,
    pub foes: Option<u8>,
}

/// Игрок лобби арены: номер, имя, готов, создатель, в идущем бою, код портрета (с версии 147). С версии 143.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArenaPlayer {
    pub id: PlayerId,
    pub name: String,
    pub ready: bool,
    pub host: bool,
    pub fighting: bool,
    pub face: String,
}

/// Лобби арены — каждому игроку при каждой смене: свой номер, игроки по порядку входа (их места в бою), настройки и
/// число противников, которое пойдёт в бой, номер идущего боя. С версии 143.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArenaLobby {
    pub capacity: u8,
    pub limit: u8,
    pub locked: bool,
    pub you: PlayerId,
    pub players: Vec<ArenaPlayer>,
    pub settings: ArenaSettings,
    pub foes: u8,
    pub battle: Option<u32>,
    /// Победа уже объявлена, но игроки остались в свободном полёте. С версии 193.
    pub result: bool,
}

/// Игрок боя арены: номер, имя, картинка корабля (`Ship.<раса>.Ranger` по месту), код портрета (с версии 147). С
/// версии 143.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArenaFighter {
    pub id: PlayerId,
    pub name: String,
    pub image: String,
    pub face: String,
}

/// Бой арены — всё, чтобы клиент собрал тот же бой (`mv_arcade::battle::Battle::multi`): арена (ключ и путь файла
/// карты в пакетах), режим, число противников, зерно, фон `2bg<1…3>`, игроки по порядку кораблей, такт и как часто
/// хэш. С версии 143.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArenaStart {
    pub battle: u32,
    pub map: String,
    pub map_file: String,
    pub mode: ArenaMode,
    pub foes: u8,
    pub seed: u32,
    pub bg: u32,
    pub players: Vec<ArenaFighter>,
    pub tick_ms: u32,
    pub hash_every: u32,
}

/// Итог боя арены: кооператив — победа (`win`) или поражение; все против всех — победитель (`winner`, нет — ничья);
/// тактов. С версии 143.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArenaEnd {
    pub battle: u32,
    pub win: bool,
    pub winner: Option<PlayerId>,
    pub ticks: u32,
}

/// Игрок комнаты текстового квеста: номер, имя, создатель, код портрета (с версии 147). С версии 143.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TqMember {
    pub ready: bool,
    pub watching: bool,
    pub id: PlayerId,
    pub name: String,
    pub host: bool,
    pub face: String,
}

/// Комната текстового квеста — каждому при каждой смене: свой номер, игроки по порядку входа, выбранный
/// квест (имя блока записи `ML.LoadQuest`), номер идущего прохождения (`None` — квест не идёт, у создателя выбор).
/// С версии 143.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TqRoom {
    pub you: PlayerId,
    pub players: Vec<TqMember>,
    pub quest: Option<String>,
    pub run: Option<u32>,
    /// Готовность для старта по мнению сервера, с учётом замолчавших подключений (196).
    pub all_ready: bool,
}

/// Итог боя аркады: победа, игрок жив, прочность корпуса, тактов, побед за бой. С версии 34.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArcadeEnd {
    pub battle: u32,
    pub win: bool,
    pub alive: bool,
    pub hull_hp: i32,
    pub ticks: u32,
    pub hk: i32,
    pub bk: i32,
    /// Выход через зону 2…4. С версии 36.
    #[serde(default)]
    pub exit: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Таймер хода: через столько мс после первого «готов» неготовые считаются готовыми.
    pub turn_timer_ms: Option<u64>,
    /// Пауза между днями автопрокрутки (сколько клиент проигрывает день), мс.
    pub film_ms: u64,
}

/// Самый короткий срок суток ползунка скорости непрерывных ходов, мс.
pub const DAY_MS_MIN: u64 = 1_000;
/// Самый долгий срок суток ползунка скорости, мс.
pub const DAY_MS_MAX: u64 = 600_000;
/// Срок суток по умолчанию (настройка «Скорость по умолчанию» без значения), мс.
pub const DAY_MS_DEFAULT: u64 = 30_000;

/// Скорость непрерывных ходов: срок суток или «Макс». С версии 144.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaySpeed {
    /// Срок суток, мс: [`DAY_MS_MIN`]…[`DAY_MS_MAX`]. Срок короче плёнки суток работает как «Макс».
    pub ms: u64,
    /// «Макс» — крайнее положение ползунка: следующие сутки сразу, как плёнка прошлых доиграна; `ms` не действует.
    pub max: bool,
}

impl Default for DaySpeed {
    fn default() -> Self {
        Self {
            ms: DAY_MS_DEFAULT,
            max: false,
        }
    }
}

impl DaySpeed {
    /// Срок в пределах ползунка.
    pub fn clamped(self) -> Self {
        Self {
            ms: self.ms.clamp(DAY_MS_MIN, DAY_MS_MAX),
            max: self.max,
        }
    }
}

/// Ход партии: «по готовности» или непрерывно — срок суток, пауза, хозяин партии. Уходит в
/// [`ServerMsg::Welcome`] и [`ServerMsg::Flow`] при каждой смене. С версии 144.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flow {
    /// Непрерывно: сутки начинает сервер сам, раз в срок, готовность не нужна. `false` — «по готовности», прочие поля
    /// не действуют.
    pub on: bool,
    pub speed: DaySpeed,
    /// Пауза: имя поставившего (пусто — партия начата или загружена на паузе, режим только что включён); `None` —
    /// сутки идут.
    pub paused: Option<String>,
    /// Хозяин партии — скорость меняет только он: у своего сервера — хост, у хаба — создатель комнаты (первый вошедший
    /// в партию); его нет в сети — игрок в сети с меньшим номером.
    pub owner: Option<PlayerId>,
    /// `owner` — заместитель: самого хозяина в сети нет. Чит-кодов у заместителя нет. С версии 183.
    #[serde(default)]
    pub deputy: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StarInfo {
    pub id: StarId,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub graph: String,
    /// Зерно звезды: значок карты галактики `Data.GalaxyStar` = зерно mod число записей. С версии 18.
    #[serde(default)]
    pub seed: i32,
    /// Созвездие и видна ли звезда на карте: звёзды открытых созвездий и та, где стоит игрок. С версии
    /// 18.
    #[serde(default)]
    pub constellation: u32,
    #[serde(default)]
    pub visible: bool,
    /// Владельцы обитаемых планет для имени на карте: первый — владелец первой обитаемой
    /// планеты, дальше — остальные разные по номеру (0…4 расы, 7 пираты). С версии 18.
    #[serde(default)]
    pub owners: Vec<u8>,
    /// Звезда особой фракции: у планет нет эмблемы, лица и значка экономики. С версии 24.
    #[serde(default)]
    pub faction: bool,
    /// Имя особой фракции звезды; пусто — нет. С версии 140.
    #[serde(default)]
    pub faction_name: String,
    /// Строки окна звезды `InfoStar` по удалённости от центра звезды: планеты и станции в
    /// обычном космосе. Отношение планет — к игроку, которому список послан. С версии 24.
    #[serde(default)]
    pub objects: Vec<StarObject>,
    /// Значок боя на карте: 0 — нет, 1 `BattleRoyale`, 2 `BattleNormalsVsPirates`,
    /// 3 `BattleNormalsVsDominators`, 4 `BattlePiratesVsDominators`, 5 `Defend`. С версии 55.
    #[serde(default)]
    pub battle: u8,
    /// Из звезды ведёт дыра — значок `BlackHole`. С версии 55.
    #[serde(default)]
    pub hole: bool,
    /// Картинка дыры с наибольшим приоритетом. Пусто — обычный значок.
    #[serde(default)]
    pub hole_image: String,
    /// Силы под именем звезды: числа групп через `-` с разметкой цвета и буквы распознанных
    /// боссов; пусто — нет (звезда вне радиуса или нет артефакта-радара). С версии 58.
    #[serde(default)]
    pub forces: String,
    /// Сводка кораблей окна звезды: строки с разметкой цвета, каждая с `\r\n`; пусто — нет. С
    /// версии 59.
    #[serde(default)]
    pub summary: String,
    /// Половина запомненного диаметра карты — для образов фона и масштаба числа комет.
    /// С версии 156. Радиус самой звезды к этому размеру не относится.
    #[serde(default)]
    pub map_radius: f32,
    /// Подпись на карте галактики — дописывается к имени. С версии 182.
    #[serde(default)]
    pub label: String,
}

/// Строка окна звезды. С версии 24.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StarObject {
    /// Номер планеты или корабля-станции. С версии 26.
    pub id: u32,
    pub name: String,
    /// Графика: у планеты — `Planet.<номер>`, у станции — `Ruins.<вид>`.
    pub graph: String,
    pub kind: StarObjectKind,
}

/// Что за строка окна звезды. С версии 24.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StarObjectKind {
    /// Планета: размер; владелец обитаемой (0…4 — расы, 7 — пираты; необитаемая —
    /// `None`) и раса жителей (эмблема пиратов — `PirateClan<раса>`); главная пиратская; экономика (0 аграрная,
    /// 1 смешанная, 2 промышленная); уровень отношения к игроку 0…4 (`None` — не известно: лицо «иное», `Face2`).
    Planet {
        size: i32,
        owner: Option<u8>,
        race: u8,
        main_pirate: bool,
        economy: u8,
        relation: Option<u8>,
        /// Население и правление — карточка `InfoPlanet`. С версии 26.
        population: u32,
        government: u8,
        /// Владелец как есть (0…4 — расы, 5 — доминаторы, 6 — никто, 7 — пираты) и неисследованных клеток воды, суши и
        /// гор — описание планеты в `InfoStd`. С версии 28.
        holder: u8,
        unexplored: [u32; 3],
        /// Оценка клада анализатором у необитаемой планеты своей звезды: 0 — `Nothing`, 1 — `Few`,
        /// 2 — `Some`, 3 — `Many`, 4 — `Lots`; `None` — не показывать. С версии 119.
        #[serde(default)]
        treasure: Option<u8>,
        /// Особая фракция планеты; пусто — нет. С версии 140.
        #[serde(default)]
        faction: String,
        /// Картинка эмблемы хозяина: раса, пираты, серия доминаторов, особая фракция;
        /// пусто — нет (необитаемая, главная пиратская). С версии 190.
        #[serde(default)]
        emblem: String,
    },
    /// Станция в обычном космосе: вид (`RC`, `PB`, … — подпись `ShipType.TypeName.<вид>`).
    Station {
        kind: String,
        /// Где строка видна: биты [`STAR_ROW_ORDERS`] и [`STAR_ROW_FILM`]. С версии 182.
        views: u8,
    },
}

/// Строка окна звезды видна на карте галактики и на экране системы в режиме приказов.
pub const STAR_ROW_ORDERS: u8 = 1;
/// Строка окна звезды видна на экране системы во время плёнки дня.
pub const STAR_ROW_FILM: u8 = 2;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerInfo {
    pub id: PlayerId,
    pub name: String,
    pub ship: ShipId,
    pub star: StarId,
    /// В гипере — куда летит.
    pub hyper_to: Option<StarId>,
    pub online: bool,
    /// Готов к расчёту дня — явным концом хода или перелётом.
    pub ready: bool,
    /// В многодневном перелёте: сутки идут без нажатий — «мягкая» готовность.
    #[serde(default)]
    pub flight: bool,
    /// Раса пилота 0…4 (портрет на табло, если корпус незнакомый).
    #[serde(default)]
    pub race: i32,
    /// Лицо пилота (`Bm.Captain.2<раса><лицо>i`): портрет места в составе общего планетарного боя. С версии 125.
    #[serde(default)]
    pub face: i32,
    /// Картинка корпуса (`Ship.People.Ranger`) — портрет корабля на табло.
    #[serde(default)]
    pub graph: String,
    /// Где корабль: 0 — в космосе, 1 — на планете, 2 — у станции; [`PlayerInfo::place`] — имя планеты или станции.
    #[serde(default)]
    pub place_kind: u8,
    #[serde(default)]
    pub place: String,
    /// Сейчас в планетарном бою: игрок боя или зритель, окно ещё не закрыл. С версии 184.
    #[serde(default)]
    pub battle: bool,
    /// Не в основной игре: бой, текстовый или тюремный квест — ход его не ждёт. С версии 191.
    #[serde(default)]
    pub busy: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanetInfo {
    pub id: PlanetId,
    pub name: String,
    pub r: f32,
    pub angle: f32,
    pub speed: f32,
    pub size: i32,
    pub graph: String,
    pub race: i32,
    pub owner: i32,
    /// Вращение картинки: период шага, мс, и шаг; вид колец (0 — нет). С версии протокола 2.
    pub spin_ms: i32,
    pub spin_step: i32,
    pub ring: i32,
    #[serde(default)]
    pub graph_r: i32,
    /// Графика, 37 байт параметров и угол.
    #[serde(default)]
    pub moons: Vec<(String, Vec<u8>, f32)>,
    /// Товар рекламного щита у колец; `None` — ни один не дешевле обычного.
    #[serde(default)]
    pub ad_goods: Option<u8>,
    /// Запрет посадки скриптом: щелчок по планете — полёт в точку.
    #[serde(default)]
    pub no_landing: bool,
}

impl PlanetInfo {
    /// Радиус, которым планета рисуется и ловит мышь: [`PlanetInfo::graph_r`], без него — `size`.
    pub fn draw_r(&self) -> i32 {
        if self.graph_r > 0 {
            self.graph_r
        } else {
            self.size
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShipInfo {
    pub id: ShipId,
    pub name: String,
    pub graph: String,
    pub player: Option<PlayerId>,
    /// Сторона квадрата, в который кадр `.hai` вписан на экране, пиксели. Масштаб кадра —
    /// `size / SizeImage`, центр поворота — `SmeImage · size / SizeImage`. Для станций 128 — не масштабировать.
    /// С версии протокола 3.
    pub size: i32,
    /// Станция или босс (`Ruins.*`): рисуется в родном холсте `.gai` без поворота и масштаба. С версии 3.
    pub station: bool,
    /// Прозрачность (255 — непрозрачный). С версии 3.
    pub alpha: u8,
    /// Плёнка корабля по ShipVisibility (протокол 143).
    #[serde(default)]
    pub script_visibility: Option<(f32, f32)>,
    /// Форсаж на начало плёнки.
    #[serde(default)]
    pub tail_boost: bool,
    /// Владелец корабля — цвет числа урона. С версии 5.
    pub owner: i32,
    /// Прочность корпуса и наибольшая прочность (вес корпуса) на начало показанного дня. С версии 6.
    pub hull: i32,
    pub hull_max: i32,
    /// Пристыкован к станции или кораблю: стоит у неё и не в космосе — атаковать его нельзя. С версии 6.
    pub docked: bool,
    /// Карточка `InfoShip` для этого игрока: готовые значения — скан и отношение зависят от
    /// игрока. С версии 22.
    pub card: Option<ShipCard>,
    /// Щелчок по кораблю стыкует (`Cmd::Dock`): станция; Террон — только при дне высадки ≠ 0.
    /// Иначе щелчок — как по обычному кораблю (цель, преследование), даже если он рисуется как станция
    /// ([`ShipInfo::station`]). С версии 80.
    #[serde(default)]
    pub dock: bool,
    /// Карточка на плёнке суток: сведения на начало суток; `None` — та же,
    /// что [`ShipInfo::card`]. С версии 182.
    #[serde(default)]
    pub film_card: Option<ShipCard>,
    /// Цвет стороны корабля названной фракции скрипта: числа урона по нему; `None` — по
    /// владельцу.
    #[serde(default)]
    pub side_color: Option<[u8; 3]>,
    /// Раса пилота игрока на начало плёнки. У остальных кораблей — None.
    #[serde(default)]
    pub pilot_race: Option<i32>,
    /// Облик задал скрипт (`Chameleon` с именем): «графика доминаторов» его не меняет.
    #[serde(default)]
    pub script_look: bool,
    /// В начале суток корабля в звезде не было: на их плёнке карточки у него нет.
    #[serde(default)]
    pub newcomer: bool,
}

/// Показания артефакта-сканера для карточки корабля.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipScan {
    pub accuracy: i32,
    pub repair: i32,
    pub mobility: i32,
    pub damage: (i32, i32),
    /// Есть ли орудие хоть в одном гнезде: без орудий урон — просто «0».
    #[serde(default)]
    pub armed: bool,
}

/// Куда перевести камеру с портрета напарника.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartnerSpot {
    Space,
    Planet(PlanetId),
    Station(ShipId),
    Away,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartnerInfo {
    pub id: ShipId,
    pub portrait: String,
    pub spot: PartnerSpot,
}

/// Карточка корабля при наведении в космосе. С версии 22.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShipCard {
    /// Полное имя, части через пробел («Центр рейнджеров Сапфир»).
    pub name: String,
    /// Корабль — напарник игрока (строка `FormInfo.Partner` под именем).
    pub partner: bool,
    /// Ключ картинки эмблемы `Bm.Race.Emblem.2<имя>` (`Fei`, `Kling`, `Blazer`, `PirateClan`…); `None` — нет.
    pub emblem: Option<String>,
    /// Строка типа: у рейнджера — характер, у прочих — название вида; у станции — `None` (строки нет).
    pub kind: Option<String>,
    /// Расчётная скорость, целым.
    pub speed: i32,
    /// Виден сканером игрока, или это сам игрок, напарник, транклюкатор; `false` — «Структура: ???», без брони.
    pub open: bool,
    /// Прочность и вес корпуса.
    pub hull: i32,
    pub hull_max: i32,
    /// Процент защиты `Round((1 − К) · 100)`.
    pub defense: i32,
    /// Броня (только при `open`).
    pub armor: Option<i32>,
    /// Подробности сканера и независимая оценка анализатора.
    #[serde(default)]
    pub scan: Option<ShipScan>,
    #[serde(default)]
    pub win: Option<i32>,
    /// Уровень отношения к игроку 0…4 (`Relations.Type.<N>`); у самого игрока — `None`.
    pub relation: Option<u8>,
    /// Ширина полосы прочности, 32…192 (не открыто — 64).
    pub bar: i32,
    /// Действующая программа 6…11 на доминаторе (красная строка `Programms.<имя>.AddToShipInfo`). С версии 49.
    pub program: Option<u8>,
    #[serde(default)]
    pub effects: Vec<(u8, Option<i32>)>,
    /// Строки состояния особых сведений скриптов — после строк эффектов. С
    /// версии 121.
    #[serde(default)]
    pub status: Vec<String>,
}

/// Астероид системы: картинка; положение в кадре — в плёнке (`Film::asteroids`). С версии 3.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AsteroidInfo {
    pub id: u32,
    /// Графика `Asteroid.Blue12` (блок `Data.SE`): холст родной, вращение — анимация, кадр 0.
    pub graph: String,
}

/// Предмет в космосе: холст родной, центр холста в `Trunc(x, y)`. С версии 3.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpaceItemInfo {
    pub id: u32,
    /// Вид предмета.
    pub kind: u8,
    pub x: f32,
    pub y: f32,
    /// Блок `Data.SE.Item.<block>`, параметр `2Image`.
    pub block: String,
    /// Если блок с таким именем есть в `Data.SE.Item` — брать его вместо `block` (хлам по имени конфига).
    pub first: Option<String>,
    /// Запись предмета для карточки `InfoItem`: имя, вес, цена, строки. С версии 107.
    #[serde(default)]
    pub info: Option<ItemInfo>,
}

/// Сохранённый фоновой образ космоса: один список на галактику. С версии 3.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpaceImageInfo {
    /// Порядок параметра в блоке `Data.SpaceImg` (`Main.dat`).
    pub template: i32,
    /// Центр орбиты (x, y, z).
    pub center: [f32; 3],
    /// Точка (x, y, глубина).
    pub point: [f32; 3],
    /// Шаг орбиты, градусов за 10 мс реального времени.
    pub step: f32,
    pub frame: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StarView {
    pub id: StarId,
    pub name: String,
    pub graph: String,
    pub bg: i32,
    pub planets: Vec<PlanetInfo>,
    /// Корабли звезды и все, кто встречается в плёнке дня.
    pub ships: Vec<ShipInfo>,
    /// Нанятые этим игроком напарники во всех системах. С версии 171.
    #[serde(default)]
    pub partners: Vec<PartnerInfo>,
    /// Астероиды. С версии 3.
    pub asteroids: Vec<AsteroidInfo>,
    /// Предметы в космосе. С версии 3.
    pub items: Vec<SpaceItemInfo>,
    /// Предметы, которых к концу суток нет, а в их плёнке есть (подобраны крюком, взорваны), — на начало суток: до своего
    /// кадра они видны. С версии 184.
    #[serde(default)]
    pub gone: Vec<SpaceItemInfo>,
    /// Чёрные дыры звезды на конец суток (открытые и закрытые за сутки — событиями плёнки `HoleOpened`,
    /// `HoleClosed`). С версии 10.
    pub holes: Vec<HoleInfo>,
    /// Радиус системы: попадание курсора в звезду. С версии 26.
    #[serde(default)]
    pub radius: f32,
}

/// Чёрная дыра в звезде: номер, вид и точка в
/// этой звезде. У дыры между двумя звёздами в каждой — своя точка. С версии 10.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HoleInfo {
    pub id: u32,
    /// Имя блока Data.SE, задающего вид, радиус и ключи текста дыры.
    #[serde(default)]
    pub graph: String,
    pub kind: i32,
    pub x: f32,
    pub y: f32,
    /// Вход закрыт: курсор дыру не берёт, приказа «в дыру» нет; на карте
    /// галактики значок дыры у звезды — по другим дырам. С версии 34.
    #[serde(default)]
    pub closed: bool,
    /// День появления дыры: равен номеру суток — дыра появилась сегодня. С версии 37.
    #[serde(default)]
    pub day: i32,
}

/// Режим своей цели на карте: радиус, курсоры «можно» и «нельзя»,
/// цвет, итог последней проверки (объект, «можно») и крупная подсказка после щелчка. С версии 121.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomTargetView {
    /// Режим включён (после щелчка выключен, но подсказка ещё может прийти).
    pub on: bool,
    pub radius: f64,
    pub cursor_ok: String,
    pub cursor_no: String,
    pub color: [i32; 3],
    pub last: Option<(u32, bool)>,
    pub hint: Option<String>,
}

/// Достижения игрока в партии: полученные ключи и счётчики партии по ключу (передняя полоса
/// экрана достижений). С версии 121.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AchView {
    #[serde(default)]
    pub got: Vec<String>,
    #[serde(default)]
    pub progress: Vec<(String, u32)>,
}

/// Что ждёт погибшего: вариант штрафа, сумма, где капсула и кто её везёт, где обломки, воскрешает ли
/// «Далее». С версии 144.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeathView {
    pub capsule_left: Option<u32>,
    pub carrier_ship: Option<ShipId>,
    pub penalty: u8,
    pub fine: i64,
    /// Звезда капсулы; пусто — капсулы нет.
    pub capsule_star: String,
    /// Игрок, у которого капсула в трюме; пусто — она в космосе.
    pub capsule_carrier: String,
    /// Звезда обломков варианта 4; пусто — нет.
    pub wreck_star: String,
    pub can_respawn: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeView {
    pub player: PlayerId,
    pub ship: ShipId,
    pub star: StarId,
    pub landed_on: Option<PlanetId>,
    pub hyper_to: Option<StarId>,
    pub hyper_days: u32,
    pub jump_targets: Vec<StarId>,
    /// Дальности прыжка: двигателя (число расстояния на карте — красным, если дальше) и с топливом —
    /// `min(топливо + бонус, двигатель)`, без бака — 1 (круг на карте и проверка прыжка). С версии 18.
    #[serde(default)]
    pub jump_engine: f32,
    #[serde(default)]
    pub jump_fuel: f32,
    /// Круг радара на карте галактики: радиус в единицах галактики, 0 — круга нет (нет радара или
    /// действующего артефакта-радара). С версии 58.
    #[serde(default)]
    pub radar_map: f32,
    /// Дальность радара. С версии 163.
    #[serde(default)]
    pub radar_dist: f32,
    pub speed: f32,
    /// Центр камеры экрана системы при входе и флаг «следовать за кораблём». С версии 3.
    pub camera_x: i32,
    pub camera_y: i32,
    pub camera_follow: bool,
    /// Панель оружия экрана системы выдвинута при входе: открытие экрана
    /// системы — сразу в этом положении, без анимации. С версии 140.
    #[serde(default)]
    pub panel_up: bool,
    /// «Скан закрыт» у игрока: наведение и щелчок сканера — отказ
    /// `Help.ScanImpossible`. С версии 140.
    #[serde(default)]
    pub scan_closed: bool,
    /// Корабль погиб в сутки с этим номером и ждёт воскрешения: клиент показывает экран гибели и «Далее»
    /// (`Cmd::Respawn`). С версии 5.
    pub dead: Option<u32>,
    /// Причина гибели (1 луч, 2 ракета, 3 перехватчик, 4 астероид, 5 взрыв, 6 звезда, 7 планета захвачена
    /// доминаторами, 8 погибла станция стыковки; 0 — не записана) и был ли медполис — текст `LossKilledBy*`,
    /// `LossInPlanet`, `LossInShip` и `<Money>` 20.000 экрана гибели. С версии 85, 7 и 8 — с 110.
    #[serde(default)]
    pub death: (u8, bool),
    /// Планета гибели при захвате (`<Planet>` текста `LossInPlanet`); иначе пусто. С версии 110.
    #[serde(default)]
    pub death_planet: String,
    /// Особые фракции планеты и звезды гибели при захвате.
    /// С версии 128.
    #[serde(default)]
    pub death_factions: Vec<String>,
    /// Правило гибели партии: штраф 1…5 и капсула — вкладка «Мультиплеер» вошедшего. С версии 144.
    #[serde(default)]
    pub death_rule: (u8, bool, u16),
    /// Погибший ждёт воскрешения: штраф, капсула, обломки — строки экрана гибели. С версии 144.
    #[serde(default)]
    pub death_status: Option<DeathView>,
    /// Корпус: прочность и наибольшая. С версии 6 — и всё ниже.
    pub hull: i32,
    pub hull_max: i32,
    /// Топливо и ёмкость бака.
    pub fuel: u32,
    pub fuel_cap: u32,
    pub money: u32,
    /// Долг: на счету 0, доход сперва гасит его. С версии 190.
    #[serde(default)]
    pub debt: u64,
    /// Трюм: 8 товаров по порядку видов 0…7.
    pub cargo: Vec<CargoInfo>,
    /// Свободное место (меньше 0 — перегружен: не взлетит, пока груз не продан).
    pub free_space: i32,
    /// Масса корабля по миру; 0 — нет. С версии
    /// 114.
    #[serde(default)]
    pub mass: i32,
    /// Защита корабля над схемой: процент защиты с бонусами и броня корпуса с бонусами минус
    /// кислота — как в карточке корабля. С версии 115.
    #[serde(default)]
    pub defense: Option<(i32, i32)>,
    /// Корпус флагмана: признак, щиты, перехватчики, энергия, наибольшая, число атакуемых. С версии
    /// 127.
    #[serde(default)]
    pub capital: Option<CapitalInfo>,
    /// Цель атаки; с версии 30 — цель «атаки с преследованием» (`Cmd::Pursue`).
    pub attack: Option<ShipId>,
    /// Приказ следовать без «атаки с преследованием»: цель и вид (0 «рядом», 1 «на дистанции
    /// выстрела»). С версии 52.
    pub follow: Option<(ShipId, u8)>,
    /// Станция (корабль), к которой пристыкован корабль игрока: атаковать отсюда нельзя.
    pub docked: Option<ShipId>,
    #[serde(default)]
    pub docked_hyper: bool,
    /// Снаряжение: надетое и лежащее в трюме.
    pub gear: Vec<ItemInfo>,
    /// Планета с рынком, на которой стоит корабль.
    pub planet: Option<PlanetDesk>,
    /// Артефакты корабля: надетые и нет. С версии 9.
    pub artifacts: Vec<ItemInfo>,
    /// Усиленные артефакты своего корабля (номера; вид — действующий) — рамка `…Ex`. С версии 134.
    #[serde(default)]
    pub amp_arts: Vec<u32>,
    /// Предметы склада игрока на планете, где стоит корабль. С
    /// версии 9.
    pub storage: Vec<ItemInfo>,
    /// Места корпуса корабля. С версии 11.
    pub slots: SlotsInfo,
    /// Запас узлов корабля. С версии 11.
    pub nodes: u16,
    /// Задания игрока по порядку списка и опыт. С версии 14.
    pub quests: Vec<QuestInfo>,
    pub exp: i64,
    /// Пилот для экранов корабля, ангара и торговли. С версии 14.
    pub pilot: PilotInfo,
    /// У игрока есть хоть что-то на складе где угодно — склад экрана корабля выдвигается. С версии
    /// 17.
    pub storage_any: bool,
    /// Сообщения игрока по порядку списка. С версии 17.
    pub messages: Vec<MessageInfo>,
    /// Награды (ордена) корабля по порядку — номера `Reward.<n>` — и число видимых. С
    /// версии 39.
    #[serde(default)]
    pub rewards: Vec<u8>,
    #[serde(default)]
    pub rewards_visible: i32,
    /// Счётчики программ 0…11. С версии 39.
    #[serde(default)]
    pub programs: [i32; 12],
    /// Прыжки запрещены скриптом. С версии 41.
    #[serde(default)]
    pub no_jump: bool,
    /// «Разговор после хода» скрипта: > 0 — после конца хода клиент открывает разговор
    /// станции (пристыкован) или правительство (на обитаемой планете); ≥ 2 — на экране правительства не работают
    /// кнопки других экранов планеты и конца хода. С версии 57.
    #[serde(default)]
    pub goto_gov: u8,
    /// Конец игры: у всех игроков экран `ML.GameEnd`. С версии 46.
    #[serde(default)]
    pub game_end: Option<GameEndInfo>,
    /// Клавиши экрана системы. С версии 48: признак форсажа и есть ли место форсажа (`F`, кнопка
    /// экрана корабля), список подбора (метки целей), комплектации — выбранная и непустые (кнопки `Compl0…2`).
    #[serde(default)]
    pub afterburner: bool,
    #[serde(default)]
    pub forsage_slot: bool,
    #[serde(default)]
    pub pickups: Vec<u32>,
    /// Предметы своей звезды, которые захват может взять, и радиус захвата (синий
    /// круг подбора; нет годного захвата — `None`). С версии 112.
    #[serde(default)]
    pub takeable: Vec<u32>,
    #[serde(default)]
    pub hook_radius: Option<f32>,
    #[serde(default)]
    pub config_sel: u8,
    #[serde(default)]
    pub configs_set: Vec<bool>,
    /// Товар на складе игрока в месте, где стоит корабль (тот же склад, что [`MeView::storage`]), по порядку записей:
    /// вид, количество, общая цена партии. С версии 61.
    #[serde(default)]
    pub storage_goods: Vec<StorageGoods>,
    /// Необитаемая планета, на которой стоит корабль. С версии 63.
    #[serde(default)]
    pub wild: Option<WildView>,
    /// Открыт экран корабля станции: корабль станции, к которой пристыкован игрок, — как экран
    /// корабля (у предметов — цены продажи по навыку игрока и починки, места схемы). Склад экрана — [`MeView::storage`]
    /// (склад игрока у станции), деньги — игрока. С версии 66.
    #[serde(default)]
    pub station_ship: Option<ScanView>,
    /// Маскировка «хамелеон»; маскировка от скрипта — `None`. С версии 69.
    #[serde(default)]
    pub chameleon: Option<ChameleonInfo>,
    /// Игрок летит с военной базой: база в пути, игрок пристыкован, сутки идут без нажатий до
    /// прилёта — экран перелёта (полоса загрузки). С версии 75.
    #[serde(default)]
    pub wb_flight: bool,
    /// Игрок в тюрьме: идёт тюремный квест. С версии 78.
    #[serde(default)]
    pub in_prison: bool,
    /// Исход побега из тюрьмы, один раз после закрытия квеста: `takeoff` — взлёт лёг (карта звезды), `hangar` —
    /// экран ангара без сообщения. С версии 78.
    #[serde(default)]
    pub prison_exit: Option<String>,
    /// Ролик заявки скрипта ждёт показа у этого игрока: игрок — игрок скриптов, пристыкован к
    /// станции. Только у него; ответ — [`Cmd::VideoDone`]. С версии 79.
    #[serde(default)]
    pub video: Option<VideoReq>,
    /// Подсвеченные цели экрана корабля для предмета или товара в руке ([`Cmd::Usability`]). С версии 121.
    #[serde(default)]
    pub usable: Vec<u32>,
    /// Этот ответ вызван самой подсветкой цели. Новый запрос не нужен.
    #[serde(default)]
    pub usability_reply: bool,
    /// Достижения игрока в партии: полученные и счётчики партии. С версии 121.
    #[serde(default)]
    pub achievements: AchView,
    /// Режим своей цели на карте ([`Cmd::CustomTarget`]). С версии 121.
    #[serde(default)]
    pub custom_target: Option<CustomTargetView>,
    #[serde(default)]
    pub health_fx: u8,
    /// Цель приказа до входа в гипер, в том числе от скрипта.
    #[serde(default)]
    pub jump_order: Option<StarId>,
    /// Порядок ячеек полосы трюма: вид (0 пусто, 1 товар, 2 снаряжение, 3 артефакт), номер товара,
    /// номер предмета. С версии 182.
    #[serde(default)]
    pub hold: Vec<(u8, u8, u32)>,
    /// Правило партии «одинаковые артефакты»: второй артефакт той же группы надеть можно.
    #[serde(default)]
    pub art_repeat: bool,
    /// Что решает щелчок по кораблям звезды.
    #[serde(default)]
    pub clicks: ClickRules,
    /// Террон «у звезды» своей звезды: наведение на звезду показывает его карточку.
    #[serde(default)]
    pub star_terron: Option<Box<ShipInfo>>,
    /// Эмблема груза своего корабля в карточке товара — ключ картинки.
    #[serde(default)]
    pub cargo_emblem: String,
    #[serde(default)]
    pub mods: Vec<String>,
    /// Свободное место, запомненное последним пересчётом корабля: с ним, а не с `free_space`, магазин снаряжения
    /// сравнивает вес покупаемого. Нет — то же, что `free_space`.
    #[serde(default)]
    pub noted_space: Option<i32>,
    /// Места снаряжения на экране корабля закрыты: гипер, ждущий или идущий бой аркады без правила
    /// партии «смена снаряжения в боях» — щелчок по ним даёт отказ раньше любого действия.
    #[serde(default)]
    pub gear_locked: bool,
    /// Пороги правил, по которым экраны решают сами: мод меняет их в `MVRules.txt`.
    #[serde(default)]
    pub limits: RuleLimits,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RuleLimits {
    /// Отношение планеты ниже — торговля, магазин и инфо закрыты.
    pub trade: i32,
    /// Отношение планеты ниже — «война»: арест.
    pub arrest: i32,
    /// Состояние предмета ниже, % — «требует ремонта».
    pub repair: f32,
}

impl Default for RuleLimits {
    fn default() -> Self {
        Self {
            trade: 30,
            arrest: 10,
            repair: 90.0,
        }
    }
}

/// Корабли звезды игрока, с которыми щелчок поступает по-особому, — номера по
/// возрастанию.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClickRules {
    /// «Без скана» (скрипт `NoScanToShip`); общий запрет — [`MeView::scan_closed`].
    pub no_scan: Vec<ShipId>,
    /// «Без разговора» (`NoTalkToShip`).
    pub no_talk: Vec<ShipId>,
    /// Общий запрет разговоров у игрока.
    pub talk_closed: bool,
    /// Нельзя целить.
    pub no_aim: Vec<ShipId>,
    /// На корабль уже идут перехватчики.
    pub swarmed: Vec<ShipId>,
    /// Свои транклюкаторы.
    pub drones: Vec<ShipId>,
}

/// Ролик заявки скрипта (`StartVideo(ролик, музыка)`): файл как в заявке (`data/outro.vdo`) и музыка — второй
/// аргумент. С версии 79. `n` — номер заявки: скрипт может поставить один и тот же ролик дважды подряд. С версии 195.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoReq {
    pub n: u32,
    pub file: String,
    pub music: String,
}

/// Маскировка игрока: включена ли, серия 0…2, облик по корпусу сейчас (вид доминатора 1…7), заряды серий. С версии 69.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChameleonInfo {
    pub on: bool,
    pub series: u8,
    pub kind: u8,
    pub charges: [i32; 3],
}

/// Необитаемая планета посадки: клетки, исследовано и суток до конца по видам (вода, суша, горы;
/// 0 — зонды вида не работают), число орбит, находки, свои зонды на орбитах. С версии 63.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WildView {
    pub planet: u32,
    pub cells: [i32; 3],
    pub explored: [i32; 3],
    pub days: [i32; 3],
    pub orbits: u8,
    pub finds: Vec<FindView>,
    pub probes: Vec<OrbitProbe>,
}

/// Находка: клетка сетки 14×7, открыта ли (закрытые приходят только при работающем анализаторе), предмет (у товара
/// количество — в `size`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FindView {
    pub col: u8,
    pub row: u8,
    pub open: bool,
    pub item: ItemInfo,
}

/// Зонд партии на орбите: орбита 0…5, предмет, суток до конца (0 — делать нечего или сломан).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OrbitProbe {
    pub orbit: u8,
    pub item: ItemInfo,
    pub days: i32,
    /// Имя хозяина, если зонд другого игрока; у своего пусто. С версии 162.
    #[serde(default)]
    pub owner: String,
    /// Чужой при приватных зондах: виден, но не берётся, его орбита занята. С версии 162.
    #[serde(default)]
    pub locked: bool,
}

/// Запись товара на складе: вид 0…7, количество, общая цена партии. С версии 61.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageGoods {
    pub kind: u8,
    pub count: u32,
    pub price: u32,
    /// Номер ячейки. С версии 99.
    #[serde(default)]
    pub cell: i32,
}

/// Конец игры: причина (0 — свой конец скрипта, 4 — «обращение в Террон», 5 и выше —
/// финалы сюжета `EndGame`) и день; свой конец — `custom_win` (`Some(true)` — `CustomWin`, `Some(false)` —
/// `CustomLose`), текст и картинка; для причины 4 — коалиция разгромлена, вид победы пиратов, завершена серия Келлера
/// или Блазера. С версии 46.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GameEndInfo {
    pub reason: i32,
    pub day: i32,
    pub custom_win: Option<bool>,
    pub custom_text: String,
    pub custom_pic: String,
    pub coalition_defeated: bool,
    pub pirate_win: i32,
    pub boss_series_done: bool,
    /// Поля записи «Рекордов» этого игрока: клиент пишет её в `score.dat`. С версии 79.
    #[serde(default)]
    pub score: Option<ScoreRecord>,
}

/// Запись «Рекордов».
/// С версии 79.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScoreRecord {
    /// Победа: причина конца > 4 или `CustomWin`.
    pub win: bool,
    /// 8 уровней сложности партии, как в сейве.
    pub difficulty: [u8; 8],
    /// Имя персонажа (имя корабля игрока), номер портрета, раса 0…4.
    pub name: String,
    pub face: i32,
    pub race: i32,
    /// Ход (день) конца игры.
    pub day: i32,
    pub rank: u8,
    pub pirate_rank: u8,
    /// Убито: прочих (всего побед без пиратов и доминаторов), пиратов, доминаторов; освобождено систем; убито в
    /// аркаде (особые победы в гиперпространстве и в чёрных дырах).
    pub killed_other: i32,
    pub killed_pirates: i32,
    pub killed_dominators: i32,
    pub systems_freed: i32,
    pub killed_arcade: i32,
    /// Наград (поле «наград») и номера наград по порядку.
    pub rewards_count: i32,
    pub rewards: Vec<u8>,
    pub exp: i64,
    /// Навыки (базовые): точность, манёвренность, техника, торговля, обаяние, лидерство.
    pub skills: [u8; 6],
    /// Зерно генерации галактики.
    pub galaxy_seed: u32,
    /// Задания игрока — история (успех, вид, номер).
    pub quests: Vec<ScoreQuest>,
    /// Планетарных боёв (побед в боях правительства).
    pub robot_battles: i32,
    /// Исходы: Блазер, Келлер, Террон (`DomiksDefeated(0…2)`, 0 — не решено) и пираты (вид победы пиратов, 0 — нет).
    pub outcomes: [i32; 4],
    /// История планетарных боёв.
    pub robot_history: Vec<ScoreRobot>,
    /// «Дисквалифицирован»: по полям защиты сейва партии, читам и своим правилам. С версии 80.
    #[serde(default)]
    pub disqualified: bool,
}

/// Задание в записи «Рекордов»: успех, вид, номер.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoreQuest {
    pub success: bool,
    pub kind: u8,
    pub number: u16,
}

/// Планетарный бой в записи «Рекордов» (34 байта в файле): карта, 6 чисел статистики, итог, режим, ход.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoreRobot {
    pub map: i32,
    pub stats: [i32; 6],
    pub result: i32,
    pub mode: i32,
    pub day: i32,
}

/// Сообщение игрока: ключ, вид (3 — задание, 9 — склад, 7 — заметка, …), день,
/// текст с метками цвета как есть, «прочитано». С версии 17.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MessageInfo {
    pub key: String,
    pub kind: u8,
    pub day: i32,
    pub text: String,
    pub read: bool,
    /// Цели: корабли 1–3 и планеты 1–3, id (0 — нет). С версии 43.
    #[serde(default)]
    pub ships: [u32; 3],
    #[serde(default)]
    pub planets: [u32; 3],
    /// «Вид звука»: 0 — `Sound.NewMsg`, 1 — `Sound.LiberationSystem`. С версии 43.
    #[serde(default)]
    pub sound: u32,
    /// Своя картинка значка; пусто — по виду. С версии 122.
    #[serde(default)]
    pub pic: String,
    /// Вид сменился молча: запись, звук которой уже сыгран, нового вида не озвучивает.
    #[serde(default)]
    pub silent: bool,
    /// Номер длинного текста (0 — короткий, идёт всегда): с текстом — запомнить, без текста — тот же, что уже
    /// пришёл под этим номером. С версии 190.
    #[serde(default)]
    pub same: u64,
}

/// Короче этого текст сообщения идёт целиком всегда: номер его не окупает.
const LONG_TEXT: usize = 64;

/// Длинные тексты сообщений, которые у клиента уже есть (`sent` — номера из прошлого вида этого игрока), — номерами.
/// Новый вход начинает с пустого `sent`.
pub fn slim_messages(sent: &mut std::collections::HashSet<u64>, me: &mut MeView) {
    use std::hash::{Hash, Hasher};
    let mut now = std::collections::HashSet::new();
    for m in &mut me.messages {
        if m.text.len() < LONG_TEXT {
            m.same = 0;
            continue;
        }
        let mut h = std::hash::DefaultHasher::new();
        m.text.hash(&mut h);
        m.same = h.finish().max(1);
        // Повтор в том же виде — тоже номером.
        if !now.insert(m.same) || sent.contains(&m.same) {
            m.text = String::new();
        }
    }
    *sent = now;
}

/// Длинные тексты сообщений у клиента: номер → текст последнего вида своего игрока (обратное [`slim_messages`]).
#[derive(Default)]
pub struct MessageTexts(std::collections::HashMap<u64, String>);

impl MessageTexts {
    /// Вернуть тексты в пришедший кадр.
    pub fn fill(&mut self, msg: &mut ServerMsg) {
        let me = match msg {
            ServerMsg::Me(me) => &mut **me,
            ServerMsg::DayResult { me, .. } => me,
            // Вход несёт тексты целиком, вместе с их номерами.
            ServerMsg::Welcome { snapshot, .. } => {
                self.0.clear();
                &mut snapshot.me
            }
            _ => return,
        };
        let mut now = std::collections::HashMap::new();
        for m in me.messages.iter_mut().filter(|m| m.same != 0) {
            if m.text.is_empty()
                && let Some(t) = now.get(&m.same).or_else(|| self.0.get(&m.same))
            {
                m.text = String::clone(t);
            }
            now.entry(m.same).or_insert_with(|| m.text.clone());
            m.same = 0;
        }
        self.0 = now;
    }
}

/// Пилот и корабль игрока для правой панели экрана корабля и портретов: имя
/// персонажа `CharName` (имя корабля игрока), раса пилота 0…4 (`Maloc` … `Gaal` для `Bm.Captain.2<Раса><лицо>i`),
/// номер лица, звание 0…7 и пиратское звание, навыки — базовые (поле навыков) и действующие
/// (с бонусами) в порядке точность, манёвренность, техника, торговля, обаяние, лидерство; свободный («новый») опыт;
/// графика корабля (`Ship.People.Ranger`) — портрет `SE.<графика>.2ImageP` из `Main.dat`. С версии 14.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PilotInfo {
    pub char_name: String,
    pub race: i32,
    pub face: i32,
    pub rank: u8,
    pub pirate_rank: u8,
    pub skills: Vec<u8>,
    pub skills_now: Vec<u8>,
    pub free_exp: i64,
    pub graph: String,
    /// Статусы карьеры рейнджера: торговец, пират, воин — для характера `ShipCharacter`. С версии 17.
    pub careers: Vec<u8>,
    /// «Можно повыситься»: звание < 7 и очки звания набраны — «+» `RankAdd` у значка звания. С версии
    /// 53.
    #[serde(default)]
    pub rank_add: bool,
    /// Строки панели доп. сведений `PanelAddInfo` своего корабля: болезни, стимуляторы, облучение,
    /// медполис, кредит, вклад, лицензия, программы. С версии 54.
    #[serde(default)]
    pub add_info: Vec<AddInfoLine>,
    /// Очков звания до следующего — текст карточки звания `RankWnd`. С версии 55.
    #[serde(default)]
    pub rank_need: u32,
    /// Пират (владелец 7): вместо звания коалиции — пиратское `RankI2`, «+» — `RankAdd2`. С версии 114.
    #[serde(default)]
    pub pirate: bool,
    /// Пиратских очков до следующего пиратского звания (0 — набраны или звание 7). С версии 114.
    #[serde(default)]
    pub pirate_need: u32,
    /// Особое имя вида корабля — ключ, заданный скриптом `ShipType(к, ключ)`; пусто — нет. Характер
    /// берётся из блока `ShipCharacter<ключ>`, если он есть. С версии 102.
    #[serde(default)]
    pub type_key: String,
    /// Бонус зондов корабля: `<N>` в карточке «техники» — `таблица[уровень] + бонус`.
    /// С версии 116.
    #[serde(default)]
    pub probe_bonus: i32,
    /// Здоровье по бокам портрета капитана: действует био-артефакт — 0
    /// болезней нет, 1 есть, но не действуют, 2 есть действующая; артефакта нет — `None`.
    #[serde(default)]
    pub life: Option<u8>,
    /// Только у своего пилота, по действующим правилам партии.
    #[serde(default)]
    pub skill_prices: Option<SkillPrices>,
}

/// Цена следующего уровня каждого навыка и проценты торговли на текущем уровне с бонусами.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkillPrices {
    pub next: [i32; 6],
    pub trade: f64,
    pub residual: f64,
}

/// Строка `PanelAddInfo`: значок `Bm.FormShip2.<2>AI_<icon>` (0 сведения, 1 болезнь, 2 стимулятор,
/// 3 программа), название и текст карточки (`<br>` — перевод строки, подстановки уже сделаны). С версии 54.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddInfoLine {
    pub icon: u8,
    pub name: String,
    pub text: String,
    /// Ссылка особых сведений скриптов: наведение — [`Cmd::Card`] вида
    /// [`form::CARD_INFO`]; у прочих строк 0. С версии 121.
    #[serde(default)]
    pub info: u32,
}

/// Задание игрока: вид (0 — доставка, 1 — уничтожить корабль, 3 — защитить систему, 4 — защитить
/// корабль), номер `Quest.<SendLetter|KillShip|DefSystem|DefShip>.<номер>`, заказчик и цель с их звёздами и именами,
/// срок (день `D`), награда. Цель: у доставки — планета, у вида 3 — звезда (`target` — id звезды), у видов 1 и 4 —
/// корабль (`target_star` — где он сейчас, `<InStar>`; `target` 0 — погиб). Описание клиент собирает по номеру:
/// `….Start` с подстановками `<ToPlanet>`, `<ToStar>`, `<FromPlanet>`, `<FromStar>`, `<InStar>`, `<Ship>`,
/// `<FullShip>`, `<Date>` (день `deadline`), `<Day>`, `<Money>`. С версии 14.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct QuestInfo {
    pub kind: u8,
    pub number: u16,
    pub planet: PlanetId,
    pub planet_name: String,
    pub planet_star: StarId,
    pub target: u32,
    pub target_name: String,
    pub target_star: StarId,
    pub deadline: i32,
    pub reward: i32,
    /// Полное имя корабля-цели (вид и имя, `<FullShip>`); у прочих видов — пусто. С версии 23.
    #[serde(default)]
    pub target_full: String,
    /// Задание выполнено (у охраны — по сроку, у вида 1 — гибелью цели), ждёт сдачи. С версии 23.
    #[serde(default)]
    pub done: bool,
    /// Вид 2: описание задания из квеста (у прочих — пусто, текст по ключу `Quest.<блок>`). С версии 27.
    #[serde(default)]
    pub text: String,
    /// При запуске задания на планете нужно спросить согласие игрока.
    #[serde(default)]
    pub warn_certificate: bool,
    /// Вид 2: владелец задания квест планеты-цели уже сыграл. Окна «планетный квест» и пуска нет:
    /// задание сдаётся предметом у заказчика.
    #[serde(default)]
    pub played: bool,
}

/// Реплика правительства: ключ `Lang.dat` и зерно варианта — показывается вариант `ключ`, `ключ1`, … номер
/// `pick mod число_вариантов`. С версии 14.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GovLine {
    pub key: String,
    pub pick: u32,
}

/// Предложение доставки: задание до торга, `<Parsec>` — округлённое расстояние от звезды цели до
/// звезды игрока, шаги торга: «полегче» — срок `+step_days`, награда `−step_reward`, «потруднее» — наоборот. С версии
/// 14.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct QuestOffer {
    pub quest: QuestInfo,
    pub parsec: i64,
    pub step_reward: i32,
    pub step_days: i32,
    /// К описанию — строка `Quest.DefShip.AddText`.
    #[serde(default)]
    pub extra: bool,
}

/// Ответ правительства на запрос, согласие или отказ. С версии 14.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum GovReply {
    /// Отказ (`FormGov.DontQuest.*`): текст и снова главное меню.
    Refuse(GovLine),
    Offer(QuestOffer),
    /// Задание взято, посылка `parcel` в трюме; ответ `FormGov.AfterPlayerTakeQuest` и «Пока».
    Taken {
        quest: QuestInfo,
        parcel: u32,
        line: GovLine,
    },
    /// «Нет проблем.» (`FormGov.PlayerDontTakeQuest`) и «Пока».
    Declined,
    /// Предложение планетарного боя. С версии 35.
    Robot(RobotOffer),
}

/// Предложение планетарного боя: текст `RobotsMap.<map_id>.GovTextStart` (`<Star>`,
/// `<Planet>`, `<Player>` жёлтым); ответы «Я берусь» (серый, если модуль боя не поддерживается), «отказываюсь»
/// ([`Cmd::RobotClose`]), «больше никогда» (вопрос `…RejectAllConfirm` → [`Cmd::RobotRejectAll`]), «Пока». После «Я
/// берусь» — реплика `before` и выбор поддержки ([`Cmd::RobotTake`]); у карты без подкреплений нет ответа `…Help`.
/// С версии 35.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RobotOffer {
    pub map_id: String,
    pub before: GovLine,
    pub no_reinforcements: bool,
    /// От наименьшей до наибольшей суммы за победу при доступных вариантах
    /// поддержки. Подстановка `<Money>` некоторых карт SRU, с версии 163.
    pub win_range: Option<[i64; 2]>,
}

/// Сданное задание: запись, ключ текста сдачи (`Quest.SendLetter.<номер>.End` или
/// `Quest.GenericCongratPirate` / `…Coal`, подстановки `<Player>`, `<Money>`, `<FromPlanet>`) и опыт (строка
/// `PlanetCongratulations.Quest.AddPoints`). С версии 14.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuestDone {
    pub quest: QuestInfo,
    pub key: String,
    pub points: i64,
    /// Вид 2: сообщение правительства об успехе из квеста (иначе пусто). С версии 27.
    #[serde(default)]
    pub text: String,
    /// Строки дополнительной награды через `\r\n`, подстановки жёлтым; пусто — награды нет. С
    /// версии 39.
    #[serde(default)]
    pub award: String,
}

/// Ответ окна квеста: номер для [`Cmd::QuestVote`] (номер перехода, −1 «далее», −2 кнопка исхода), подпись (готовая,
/// с `<clr>`), серый (не голосуется), проголосовавшие игроки. С версии 27.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuestAnswer {
    pub id: i32,
    pub text: String,
    pub gray: bool,
    pub voters: Vec<PlayerId>,
}

/// Экран текстового квеста: владелец (взявший задание), номер и имя квеста, текст
/// (с `<clr>`, `<fix>`), картинка `Bm.PQI.<имя>`, строки параметров, ответы, исход (0 победа, 1 провал, 2 смерть),
/// `closed` — квест кончился, экран закрыть. С версии 27.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct QuestScreen {
    pub owner: PlayerId,
    pub number: u32,
    pub name: String,
    pub text: String,
    pub image: Option<String>,
    pub params: Vec<String>,
    pub answers: Vec<QuestAnswer>,
    pub outcome: Option<u8>,
    pub closed: bool,
    /// Кто в квесте: окно квеста — у них, голосуют они; пусто — все в сети (принудительное участие). С
    /// версии 157.
    #[serde(default)]
    pub voters: Vec<PlayerId>,
    /// Музыка и звуки последнего шага квеста: категория `Music.<имя>` и ключи `Sound.<имя>`. Играть их
    /// один раз — когда сменился `cue` прохождения `run`: тот же экран приходит снова с новыми голосами.
    #[serde(default)]
    pub music: Option<String>,
    #[serde(default)]
    pub sounds: Vec<String>,
    #[serde(default)]
    pub cue: u32,
    /// Номер прохождения: сменился без `closed` (квест заново, следом другой) — экран открыт заново, `cue` — с начала.
    #[serde(default)]
    pub run: u32,
    /// Номер страницы внутри прохождения для голоса. Меняется и на страницах без звука.
    #[serde(default)]
    pub page: u32,
}

/// Корпус флагмана. С версии 127.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CapitalInfo {
    pub flagship: u8,
    pub shields: bool,
    pub interceptors: bool,
    pub energy: i32,
    pub energy_max: i32,
    /// Сколько кораблей галактики атакуют перехватчики (`<Count>`, расход `3 · N` в день).
    pub count: u32,
    pub deploy_cost: i32,
    pub energy_out: i32,
    pub energy_in: i32,
    pub bridge_available: bool,
    /// Дальность ручной цели перехватчиков (`Swarm.Range` правил, мод её меняет). С версии 191.
    #[serde(default)]
    pub swarm_range: Option<f32>,
}

/// Строка-ответ разговора на станции: номер для [`Cmd::TalkAnswer`], подпись (у станции — с `- `), серый (без действия).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TalkLine {
    pub id: u32,
    pub text: String,
    pub blocked: bool,
    /// Ответ `snap` скрипта или вставки, вход в настройки дрона и их переключатель: у следующего списка ответов прокрутка прежняя.
    #[serde(default)]
    pub snap: bool,
}

/// Разговор на станции: станция, её вид (`RC`, `PB`, `WB`, `SB`, `BK`, `MC`, `CB`,
/// `UB`), владелец (раса 0…4), особое имя вида, текст реплики (готовый, с `<color>`), ответы. `exit` — разговор кончился
/// переходом (`takeoff`, `hangar`, `goods`, `shop`, `planet`, …): клиент закрывает экран разговора и открывает этот.
/// С версии 19. Разговор скрипта в правительстве: после `GovOpen`, если
/// привязанный к планете диалог поставил реплику, сервер шлёт ещё [`ServerMsg::Talk`] с `station` 0 и `kind`
/// `"Planet"` (владелец — владелец планеты); ответы — `TalkAnswer`, переходы `planet`, `goods`, `hangar` — в `exit`,
/// выход `exit` — к обычному правительству.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TalkView {
    pub station: ShipId,
    pub kind: String,
    pub owner: u8,
    pub special: Option<String>,
    pub text: String,
    pub answers: Vec<TalkLine>,
    pub exit: Option<String>,
    /// Вставки третьего блока скриптов поверх правительства:
    /// строки `answers` — над встроенными ответами правительства (ответ — `TalkAnswer`), непустой `text` — дописать к
    /// тексту окна с новой строки, [`GovInject::replace`] — сначала заменить текст окна. С `exit` `"exit"` — возврат к
    /// правительству после разговора скрипта: строки вставок заново, текст окна — прежний.
    pub gov_inject: Option<GovInject>,
    /// Цены смены подданства по расам 0…4 — при выходе `face`, иначе пусто. С версии 67.
    #[serde(default)]
    pub nation_prices: Vec<i64>,
    /// Фон окна вместо обычного фона станции — ключ картинки. С версии 75.
    #[serde(default)]
    pub background: Option<String>,
    /// Звук ответа (ключ `Sound.*`), например `Sound.Sell` покупки заряда маскировки. С версии 115.
    #[serde(default)]
    pub sound: Option<String>,
    /// Выход `hyperjump`: ключ видео (`FormRuins.WB.HyperJumpVideo`, у `CB` —
    /// `FormRuins.CB.HyperJumpVideo`; значение — путь и музыка через запятую); без видео — сразу полоса загрузки, дальше
    /// сутки без нажатий, пока [`MeView::wb_flight`]. С версии 75.
    #[serde(default)]
    pub video: Option<String>,
    /// Стол `Table2` вместо `Table` у портрета военной базы. С версии 182.
    #[serde(default)]
    pub table2: bool,
}

/// Выбор экрана лица ([`Cmd::ChangeNation`]): раса 0…4, номер портрета, имя (до 13 знаков, без `< > { }`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NationPick {
    pub race: u8,
    pub face: i32,
    pub name: String,
}

/// Вставки поверх правительства ([`TalkView::gov_inject`]): замена текста окна (вставка «заменить» с наибольшим
/// приоритетом); нет — текст правительства остаётся.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GovInject {
    pub replace: Option<String>,
    /// Правила `AddDialogBlock` (подстрока, режим: 1 — строка серая, от 2 — строки нет) строкам меню и вопросов
    /// правительства, которые строит клиент.
    pub rules: Vec<(String, i32)>,
}

/// Оклик ИИ: кто окликнул; вид — 0 просьба о помощи, 1 вымогательство
/// груза, 2 вымогательство денег, 3 выкуп за мир (транспорт платит игроку), 4 разговор по щелчку игрока (с версии 29:
/// `from` — собеседник, ответов сколько угодно, следующий экран приходит после каждого ответа), 5 уход напарника (с
/// версии 31: `from` — напарник, любой ответ закрывает окно); имя корабля; ключ портрета капитана без
/// суффикса `Bm.Captain.2<раса пилота><лицо>` (клиент дописывает `i` / `a`); вторая строка под именем (как
/// [`ShipCard`] `kind`); цель просьбы о помощи (0 — нет: клиент красит её имя в тексте ссылкой); готовый текст с
/// подстановками; ответы (`id` — номер ответа). С версии 25.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HailInfo {
    pub from: ShipId,
    pub kind: u8,
    pub name: String,
    pub captain: String,
    pub kind_line: Option<String>,
    pub target: ShipId,
    pub text: String,
    pub answers: Vec<TalkLine>,
    /// Экран товаров «космос» с собеседником (вид 4), пока он открыт. С версии 31.
    pub trade: Option<ShipTradeInfo>,
    /// Звук ответа: клиент играет его, когда окно пришло новым. С версии 110.
    pub sound: Option<String>,
    /// Ремонт корпуса кораблём поддержки в этом ответе — `р`: клиент показывает «+р» над своим кораблём, когда
    /// разговор закрыт. С версии 113.
    #[serde(default)]
    pub repair: Option<i32>,
    /// Разговор без ответа-выхода. Клиент выключает кнопку закрытия и Esc (с версии 151).
    #[serde(default)]
    pub close_disabled: bool,
    /// Идущий обмен с другим игроком: вместо окна разговора — окно обмена. С версии 190.
    #[serde(default)]
    pub exchange: Option<Box<ExchangeInfo>>,
}

impl HailInfo {
    /// Метка окна для [`Cmd::WindowAnswer`]: собеседник, вид, реплика и ответы. Одинакова у клиента и сервера, пока окно
    /// то же; торговля, обмен и серые строки её не меняют.
    pub fn mark(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut add = |b: &[u8]| {
            for &x in b.iter().chain(&[0xFF]) {
                h = (h ^ u64::from(x)).wrapping_mul(0x0000_0100_0000_01B3);
            }
        };
        add(&self.from.to_le_bytes());
        add(&[self.kind]);
        add(self.text.as_bytes());
        for a in &self.answers {
            add(&a.id.to_le_bytes());
            add(a.text.as_bytes());
        }
        h
    }
}

/// Обмен между игроками партии: предложения сторон. С версии 190.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExchangeInfo {
    /// Номер состояния: с ним уходит согласие.
    pub rev: u32,
    pub mine: ExchangeSide,
    pub theirs: ExchangeSide,
    /// Сколько денег игрок может предложить; `None` — казна партии общая, денег в обмене нет.
    pub money: Option<u32>,
    /// Сколько строк помещается в предложение.
    pub max: u8,
}

/// Предложение одной стороны обмена: строки, деньги, согласие и сколько места ей не хватит для чужого предложения.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExchangeSide {
    pub lots: Vec<ExchangeLot>,
    pub money: u32,
    pub ok: bool,
    pub short: i32,
}

/// Строка предложения: предмет (стопка — с предложенным числом) или товар; число, вес и цена всего предложенного.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExchangeLot {
    pub item: Option<ItemInfo>,
    pub goods: Option<u8>,
    pub count: u32,
    pub size: i32,
    pub price: u32,
}

/// Экран товаров «космос»: левая колонка — трюм собеседника; 8 товаров по видам
/// 0…7, свободное место собеседника для покупки у игрока («место `К`») и его деньги. Цены пересчитываются после каждой
/// сделки (приходит новое окно). С версии 31.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShipTradeInfo {
    pub goods: Vec<ShipGoodsInfo>,
    pub space: i32,
    pub money: u32,
    /// Реплики собеседника на отказ: `[нет места, нет денег]`, теги цвета — как у текста
    /// разговора; пусто — общий текст клиента. С версии 142.
    #[serde(default)]
    pub refusals: Vec<String>,
    /// Пилот собеседника-рейнджера: его характер по карьере — подпись `CharFace`; у прочих кораблей —
    /// `None`.
    #[serde(default)]
    pub ranger: Option<PilotInfo>,
}

/// Товар экрана торговли с кораблём: количество у собеседника, цена покупки игроком, цена продажи игроком (с его
/// навыком), сколько игрок может купить (товар собеседника, своё место и деньги) и продать (свой груз, место и деньги
/// собеседника по цене с навыком собеседника). С версии 31.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipGoodsInfo {
    pub count: u32,
    pub buy: u32,
    pub sell: u32,
    pub max_buy: u32,
    pub max_sell: u32,
}

/// Разговор с правительством планеты после команды игрока: сданное задание (при `GovOpen`) и ответ. С версии 14.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GovView {
    pub planet: PlanetId,
    pub handed: Option<QuestDone>,
    pub reply: Option<GovReply>,
    /// Приветствие — при `GovOpen` (нет — приветствия нет). С версии 16.
    pub greeting: Option<GreetingInfo>,
    /// Церемония освобождения при `GovOpen`: готовый текст — поздравление,
    /// строки награды, опыт зелёным. С версии 39.
    #[serde(default)]
    pub ceremony: Option<String>,
    /// Ответ «взятка»: есть ли он, цена и варианты текстов; нет — ответа нет. С версии 71.
    #[serde(default)]
    pub bribe: Option<BribeInfo>,
    /// Ответ «купить карту»: созвездие, цена и варианты текстов; нет — ответа нет. С версии 72.
    #[serde(default)]
    pub map: Option<MapInfo>,
    /// Заключённые под залог на планете, по порядку кораблей звезды; пусто — ответа нет. С версии 73.
    #[serde(default)]
    pub prisoners: Vec<PrisonerInfo>,
    /// Ответа «Есть ли для меня специальное задание?» нет. С версии 74.
    #[serde(default)]
    pub no_quest: bool,
    /// Приветствие «тюрьма» или «после тюрьмы»: реплика и единственный ответ; пока оно
    /// есть, других ответов нет, кнопки панели планеты и «конец хода» гаснут. С версии 76.
    #[serde(default)]
    pub prison: Option<PrisonView>,
}

/// Приветствие тюрьмы: реплика (`FormGov.Prison.GovBeforePrison` / `FormGov.PirateClanPrison.…`, после сдачи в бою —
/// `FormGov.PlanetBattle.GovBeforePrison…`; после победы — `…GovAfterPrison`), ключ единственного ответа
/// (`…PlayerGoToPrison` — команда [`Cmd::GoToPrison`]; после победы `FormGov.I_Continue` — [`Cmd::PrisonContinue`]) и
/// после ли это победы. С версии 76.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PrisonView {
    pub text: GovLine,
    /// Единственный ответ: ключ и вариант (с версии 77; в 76 — строка-ключ).
    pub answer: GovLine,
    pub freed: bool,
}

/// Заключённый под залог: корабль, полное имя, цена. С версии 73.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrisonerInfo {
    pub ship: ShipId,
    pub name: String,
    pub price: i64,
}

/// Купить карту: место созвездия в списке (имя — `Constellations.Name.<place + 1>`), цена и номера
/// вариантов ключей `FormGov.BuyMap.GovAsk`, `GovAfterOk`, `GovAfterNo`. С версии 72.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapInfo {
    pub place: u32,
    pub price: i64,
    pub picks: [u32; 3],
}

/// Взятка: цена (`None` — пиратская планета, текст `GotoPB`) и номера вариантов ключей
/// `FormGov.Bribe.*` по порядку: `I_Bribe`, `Question`, `Ok`, `No`, `QuestionOk`, `QuestionNo`, `GotoPB`. С версии 71.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BribeInfo {
    pub price: Option<i64>,
    pub picks: [u32; 7],
}

/// Приветствие правительства: номер правила — текст `GovGreetings.<rule>.Text` у клиента
/// (`<Player>`, `<PlayerRank>`, `<CurPlanet>`, `<CurStar>` и раскраску клиент делает сам); от сервера — `<ToPlanet>`,
/// `<ToStar>` (пусто — правило без планеты-цели) и числа товара правила текущей планеты и цели. С версии 16.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GreetingInfo {
    pub rule: u32,
    pub to_planet: String,
    pub to_star: String,
    pub goods: Option<GreetGoods>,
    pub to_goods: Option<GreetGoods>,
}

/// Числа товара для подстановок `<…GoodsCnt>` (запас планеты), `<…GoodsSale>` (цена покупки игроком), `<…GoodsBuy>`
/// (цена продажи игроком, с его навыком торговли). С версии 16.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GreetGoods {
    pub cnt: i64,
    pub sale: i64,
    pub buy: i64,
}

/// Орудие предмета: дальность в бою, урон и текущая цель. С версии 6.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WeaponInfo {
    pub range: f32,
    pub dmg_min: i32,
    pub dmg_max: i32,
    pub target: Option<ShipId>,
    /// Цель любого вида: вид (1 корабль, 2 предмет, 3 астероид, 4 снаряд) и номер; нет — `None`. С версии 30.
    pub aim: Option<(u8, u32)>,
    /// Орудие с боезапасом (ракетное): зарядов осталось и наибольший; нет — без боезапаса. С версии 101.
    #[serde(default)]
    pub ammo: Option<(u32, u32)>,
    /// Вид выстрела 5…7, включая орудия модов.
    #[serde(default)]
    pub missile: bool,
    /// Старший бит места установленного орудия. С версии 178.
    #[serde(default)]
    pub secondary: bool,
    /// Знак `Bm.Items.WeaponTarget` у цели: у орудия есть сканерная метка, и сканер игрока эту цель
    /// пробивает.
    #[serde(default)]
    pub pierce: bool,
}

/// Предмет снаряжения игрока или магазина планеты. С версии 6; `Default` — с версии 9 (для литералов в тестах клиента).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemInfo {
    /// Номер предмета: им называют предмет команды `BuyItem`, `SellItem`, `Install`, `RepairItem`.
    pub id: u32,
    /// Вид.
    pub kind: u8,
    pub size: i32,
    /// Уровень техники.
    pub tech: u8,
    /// Производитель (расы 0…4, 5 — доминаторы, 7 — пираты).
    pub maker: u8,
    /// Цена предмета.
    pub price: u32,
    /// У предмета магазина — цена покупки `max(1, цена − ремонт)`. С версии 9.
    pub buy: Option<u32>,
    pub installed: bool,
    pub broken: bool,
    /// Состояние, %.
    pub condition: f32,
    pub weapon: Option<WeaponInfo>,
    /// Своё на планете с рынком: цена продажи планете и цена починки (нет — не нужна). У
    /// своего корпуса `sell` — остаточная цена для зачёта при покупке корпуса; корпус с запретом снятия или привязкой к скрипту — без зачёта, `None`. С версии 10 — и у корпуса. У
    /// предмета `None` — слот «продажа» закрыт: запрет выброса, а у предмета с привязкой к скрипту —
    /// только её флаг `CanSellItem` 0.
    pub sell: Option<u32>,
    pub repair: Option<u32>,
    /// Корпус: тип 0…5 (R, W, P, T, L, D) для значка `Bm.Items.2Hull_<владелец>_<тип>_` и тип корабля для названия. С версии 9.
    pub hull_type: Option<u8>,
    pub ship_type: Option<u8>,
    /// Строки характеристик для карточки предмета. С версии 9.
    pub stats: Vec<ItemStat>,
    /// Хрупкость для полосы прочности. С версии 9.
    pub fragility: f32,
    /// Место надетого орудия (0…4) или артефакта (0…3) — порядок среди надетых того же рода. С версии 11.
    pub place: Option<u8>,
    /// Зонд: тип 0…5. С версии 64.
    #[serde(default)]
    pub probe: Option<u8>,
    /// Пополнение на месте услуг: бак, цистерна или ракетное орудие с недостачей. С версии 68.
    #[serde(default)]
    pub refill: Option<RefillInfo>,
    /// Есть код применения на панели «использовать»: бесполезный предмет с `OnUseCode`. Артефакты с применением клиент знает по виду. С версии 83.
    #[serde(default)]
    pub usable: bool,
    /// Ключ значка без окончания (`i`, `a`, `s`) у видов 69–72, 74 — протоплазма, бесполезный предмет, микромодуль,
    /// цистерна, карта сокровищ; у прочих — `None`, значок клиент строит сам. С версии 86.
    #[serde(default)]
    pub icon: Option<String>,
    /// Название у тех же видов (у модуля — с разметкой цвета имени). С версии 86.
    #[serde(default)]
    pub name: Option<String>,
    /// Текст карточки у тех же видов — готовый, с разметкой цвета. С версии 112.
    #[serde(default)]
    pub text: Option<String>,
    /// У микромодуля в трюме своего корабля — номера предметов корабля, которым он подходит. С
    /// версии 87.
    #[serde(default)]
    pub fits: Vec<u32>,
    /// У корпуса — места по корпусу для схемы карточки. С версии 89.
    #[serde(default)]
    pub slots: Option<SlotsInfo>,
    /// У корпуса с серией — строка под названием («Серия "…"») и абзац серии перед характеристиками. С версии 89.
    #[serde(default)]
    pub series: Option<(String, String)>,
    /// У снаряжения, орудия и корпуса с микромодулем — ключ метки модуля `…_Set`. С версии 90.
    #[serde(default)]
    pub mm_icon: Option<String>,
    /// Предмет своего корабля не годен кораблю по технологии: в ангаре бак и двигатель — `CanNotUse`. С версии 98.
    #[serde(default)]
    pub unfit: bool,
    /// Номер ячейки предмета склада места; у прочих — `None`. С версии
    /// 99.
    #[serde(default)]
    pub cell: Option<i32>,
    /// Описание особого модуля для карточки — готовое, с
    /// разметкой цвета и пустой строкой впереди; дописывается после строк характеристик, до строки состояния. С версии
    /// 113.
    #[serde(default)]
    pub mods: Option<String>,
    /// Приписки «от корабля»: метка строки (`Speed`, `Radius`, `Bonus`…) и готовый текст без цвета
    /// (`(+20)`, `(-5)`, `+30`, `5)`); только у надетого предмета своего корабля. С версии 117.
    #[serde(default)]
    pub ship_add: Vec<(String, String)>,
    /// Число в стопке протоплазмы и счётного предмета: окна количества руки
    /// (`ThrowItem`, `SellItem`, `FromStorageItem`). Не стопка — `None`. С версии 121.
    #[serde(default)]
    pub stack: Option<u32>,
    /// Виды артефактов, которым предмет годится усилителем — подсказка рамки `…Ex` с предметом в руке. С версии 134.
    #[serde(default)]
    pub amp: u64,
    /// Остаток топлива и ёмкость бака или цистерны (с версии 150).
    pub tank: Option<(u32, u32)>,
    /// Своё на планете с рынком: входит в сумму «полного ремонта» и сколько узлов за его починку (0 — не «за узлы»). С версии 142.
    #[serde(default)]
    pub full_repair: bool,
    #[serde(default)]
    pub repair_nodes: i64,
    /// Разбивка для карточки оборудования (метка, микромодуль, особые модули).
    /// Не меняет рабочие показатели в stats. С версии 159.
    #[serde(default)]
    pub module_add: Vec<(String, i32, i32)>,
    /// Запрет выброса: 0 — нет, больше 1 — свой текст окна `FormShip.NoDrop<число>`. Место с таким предметом не подсвечено, артефакт на нём не заменить,
    /// в раскрытом трюме он не берётся в руку обменом.
    #[serde(default)]
    pub no_drop: u8,
    /// Артефакт: группа запрета двух одинаковых — вид `#<вид>` или имя шаблона мода.
    #[serde(default)]
    pub art_group: Option<String>,
    /// Предмет привязан к скрипту: сумма вопроса «продать всё из трюма» его не считает.
    #[serde(default)]
    pub script: bool,
    /// Игрок не умеет чинить предмет — строка состояния карточки.
    #[serde(default)]
    pub no_repair: bool,
    /// Артефакт: вид, чьё действие у него: у артефакта мода — засчитанный. По нему и маске
    /// [`ItemInfo::amp`] — рамка `Ex` и строка усиления карточки.
    #[serde(default)]
    pub art_kind: Option<u8>,
    /// Эмблема карточки — ключ картинки; пустая строка — картинки нет, `None` —
    /// по изготовителю.
    #[serde(default)]
    pub emblem: Option<String>,
    /// Ключ `Lang.dat` шаблона строк карточки, если он не обычный.
    #[serde(default)]
    pub text_key: Option<String>,
    /// Данные скрипта для меток текста карточки: метка без скобок (`Data1`, `TextData1`) и значение.
    #[serde(default)]
    pub data: Vec<(String, String)>,
    /// Орудие: прибавка микромодуля готовым текстом по меткам `Bonus` и `Radius` (`+5`, `-3`, `-0`), знак — цвет. В числах `stats` орудия её уже нет.
    #[serde(default)]
    pub gun_add: Vec<(String, String)>,
    /// Микромодуль и цистерна: места схемы сейчас закрыты — гипер или бой аркады без правила «смена снаряжения в боях»; в корпус вживить можно. С версии 182.
    #[serde(default)]
    pub fit_locked: bool,
    /// Текст применения предмета дал скрипт: панель «использовать» выезжает
    /// по наведению и на экране корабля из аркады.
    #[serde(default)]
    pub script_use: bool,
}

/// Пополнение предмета: топливо (`fuel`) или заряды, недостача, цена единицы (у топлива — без
/// округления) и цена всей недостачи (подпись слота 3). С версии 68.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RefillInfo {
    pub fuel: bool,
    pub lack: u32,
    pub unit: f64,
    pub full: u32,
}

/// Число мест каждого вида по корпусу корабля: 0 — места нет (`<место>off`). С версии 11.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotsInfo {
    pub tank: u8,
    pub engine: u8,
    pub radar: u8,
    pub scanner: u8,
    pub droid: u8,
    pub hook: u8,
    pub defense: u8,
    /// Орудий 1…5, артефактов 0…4.
    pub weapons: u8,
    pub artifacts: u8,
    /// Место форсажа есть. С версии 89.
    #[serde(default)]
    pub forsage: bool,
}

/// Строка характеристики предмета: метка шаблона `Lang.dat` без угловых скобок (`Speed` для
/// `<Speed>`), значение и значение «по уровню» — у свежего предмета того же вида, уровня, веса и
/// производителя; число лучше — зелёное, хуже — красное, нет — без сравнения. Метки по видам: бак — `Capacity`,
/// `Fuel`; двигатель — `Speed`, `Parsec`; радар — `Radius`; сканер — `Percent`; дроид — `RecoverHitPoints`; захват —
/// `PickUpSize`, `Radius`, `SpeedMin`, `SpeedMax`; генератор защиты — `Percent`; корпус — `Size`, `MaxSize`,
/// `HitProtect`, `FragilityE`, `FragilityS`, `FragilityM`; орудие — `MinDamage`, `MaxDamage`, `Radius`, `Count`,
/// `MaxCount`. С версии 9.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemStat {
    pub label: String,
    pub value: f32,
    pub level: Option<f32>,
    /// Цвет числа, если его решает не сравнение с `level`: 1 — лучше, 0 — по умолчанию, −1 — хуже.
    #[serde(default)]
    pub tone: Option<i8>,
}

/// Груз одного товара: количество и сумма стоимости. С версии 6.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CargoInfo {
    pub count: u32,
    pub cost: u32,
}

/// Товар планеты для игрока. С версии 6.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoodsInfo {
    /// Количество на планете.
    pub count: i32,
    /// Цена покупки игроком и цена продажи игроком (с навыком торговли).
    pub buy: u32,
    pub sell: u32,
    /// Торговля законна.
    pub legal: bool,
    /// Текущий базовый запас и границы цены галактики.
    pub stock: i32,
    pub min: i32,
    pub max: i32,
}

/// Планета с рынком, на которой стоит корабль игрока. С версии 6.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanetDesk {
    pub planet: PlanetId,
    /// Бизнес-центр закрыл товары, магазин и информацию из-за просрочек.
    #[serde(default)]
    pub debt_no_access: bool,
    /// Рынок: 8 товаров по порядку видов 0…7.
    pub goods: Vec<GoodsInfo>,
    /// Магазин снаряжения.
    pub shop: Vec<ItemInfo>,
    /// Цена полной заправки и починки корпуса; нет — не нужна.
    pub refuel: Option<u32>,
    pub repair_hull: Option<u32>,
    /// Вид экономики (0 аграрная, 1 смешанная, 2 промышленная) и правительство (0…4).
    pub economy: u8,
    pub government: u8,
    /// Отношение планеты к игроку, 0…100.
    pub relation: i32,
    /// Население планеты как в сейве. С версии 14.
    pub population: u32,
    /// Новости галактики для инфоцентра в порядке списка;
    /// записи без текста не отдаются. С версии 15.
    pub news: Vec<NewsInfo>,
    /// Другие корабли в ангаре: корабли звезды на этой планете по порядку списка звезды, затем
    /// гарнизон планеты; не больше 8. С версии 15.
    pub hangar: Vec<HangarShip>,
    /// Эмблема окна «о планете»: `<имя>` картинки `Bm.Race.Emblem.2<имя>`; `None` — эмблемы нет
    /// (своя фракция, станция). С версии 100.
    #[serde(default)]
    pub emblem: Option<String>,
    /// Карточка своего корабля на месте 0 ангара: наведение на него — та же карточка, что у
    /// чужих. С версии 107.
    #[serde(default)]
    pub hangar_me: Option<ShipCard>,
    /// «Записать цены» торговли недоступна: у игрока есть сообщение с точно таким же текстом
    /// записки цен этого места.
    #[serde(default)]
    pub prices_noted: bool,
}

/// Сведения от мира для сканера. Графику корабля может заменить мод.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScanIdentity {
    /// Характер рейнджера или название вида.
    #[serde(default)]
    pub kind: Option<String>,
    /// Номер картинки звания доминатора, руин или транклюкатора.
    #[serde(default)]
    pub fixed_rank: Option<u8>,
}

/// Корабль цели для экрана сканера — как экран корабля без кнопок: имя целиком, графика, пилот
/// (характер, звание, навыки), корпус, скорость, защита и броня, трюм по товарам, свободно, снаряжение и артефакты,
/// места по корпусу, награды. С версии 45.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScanView {
    pub ship: ShipId,
    #[serde(default)]
    pub identity: Option<ScanIdentity>,
    pub name: String,
    pub graph: String,
    pub pilot: PilotInfo,
    pub hull: i32,
    pub hull_max: i32,
    pub speed: f32,
    pub defense: i32,
    pub armor: i32,
    pub cargo: Vec<CargoInfo>,
    pub free_space: i32,
    /// Масса корабля по миру, как [`MeView::mass`]. С версии 114.
    #[serde(default)]
    pub mass: i32,
    pub gear: Vec<ItemInfo>,
    pub artifacts: Vec<ItemInfo>,
    pub slots: SlotsInfo,
    pub rewards: Vec<u8>,
    pub rewards_visible: i32,
    /// Усиленные артефакты (номера): надет, не сломан, надет усилитель его вида по записи — рамка `…Ex`. С версии 134.
    #[serde(default)]
    pub amplified: Vec<u32>,
    /// Лампа форсажа `ForsageLight`: форсаж включён и двигатель годен. С версии 140.
    #[serde(default)]
    pub afterburner: bool,
    /// Эмблема груза корабля, как [`MeView::cargo_emblem`].
    #[serde(default)]
    pub cargo_emblem: String,
}

/// Строка рейтинга рейнджеров: корабль, имя, раса и лицо пилота (портрет
/// `Bm.Captain.2<Раса><лицо>`), звание, весь опыт, статусы карьер (торговец, пират, воин), счётчики побед (всего,
/// пиратов, доминаторов, освобождённых систем, мирных, военных, рейнджеров), сила и богатство — доли к сильнейшему и
/// богатейшему 0…1, награды (видимые — первые `rewards_visible`), тюрьма (срок, 0 — нет, и планета), напарник (имя командира и
/// дней контракта) и подчинённые (имена). С версии 47.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RatingRow {
    pub ship: ShipId,
    pub name: String,
    pub race: i32,
    pub face: i32,
    pub rank: u8,
    pub exp: i64,
    pub careers: Vec<u8>,
    pub wins: [i32; 7],
    pub strength: f32,
    pub wealth: f32,
    pub rewards: Vec<u8>,
    pub rewards_visible: i32,
    pub prison: u32,
    pub prison_name: String,
    /// Командир: его корабль, имя и оставшиеся дни контракта.
    pub partner: Option<(ShipId, String, u32)>,
    /// Подчинённые для текста подсказки: рейнджеры (не игроки), у которых напарник — этот корабль, в порядке рейтинга;
    /// имя и оставшиеся дни.
    pub subordinates: Vec<(String, u32)>,
    /// Командует: хоть у одного корабля галактики (пираты тоже) напарник — этот корабль.
    pub commands: bool,
}

/// Рейтинг рейнджеров: строки без «вне рейтинга» (свой игрок — всегда) в порядке галактики,
/// выдающиеся (торговец, пират, воин; 0 — нет); своему игроку — особые победы (в гипере, дырой), победы над доминаторами
/// по видам 0…7, пираты-напарники (имя, дней контракта). С версии 47.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RatingView {
    pub rows: Vec<RatingRow>,
    pub outstanding: [u32; 3],
    pub special_wins: [i32; 2],
    pub dom_wins: [i32; 8],
    pub pirate_partners: Vec<(String, u32)>,
    /// Выдающиеся «вне рейтинга» — их нет в `rows`, а портрет и имя слева есть: корабль, имя, раса
    /// пилота, лицо.
    #[serde(default)]
    pub outside: Vec<(ShipId, String, i32, i32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JournalView {
    pub records: Vec<(i32, String)>,
    pub news: Vec<NewsInfo>,
}

const JOURNAL_MAX: usize = 64 << 20;

impl JournalView {
    /// Проверить до постановки в очередь, не собирая весь журнал в байты.
    pub fn checked_text_len(&self) -> Result<usize, NetError> {
        let len = self.records.iter().map(|(_, t)| t.len()).sum::<usize>()
            + self.news.iter().map(|n| n.text.len()).sum::<usize>();
        if len > JOURNAL_MAX {
            return Err(NetError::TooBig(len));
        }
        Ok(len)
    }

    /// Маленький журнал уходит прежним сообщением. В большом можно разделить и одну
    /// запись посередине символа: сначала собираются все байты, потом читается текст.
    /// Следующая часть создаётся, когда отправитель готов её забрать.
    pub fn messages(self) -> Result<impl Iterator<Item = ServerMsg>, NetError> {
        let upper = 32 + self.checked_text_len()? + 16 * self.records.len() + 24 * self.news.len();
        let (whole, bytes) = if upper <= MAX_FRAME {
            (Some(Box::new(self)), Vec::new())
        } else {
            let bytes = postcard::to_allocvec(&self)?;
            if bytes.len() > JOURNAL_MAX {
                return Err(NetError::TooBig(bytes.len()));
            }
            (None, bytes)
        };
        const PART: usize = MAX_FRAME / 4;
        let chunks = (0..bytes.len())
            .step_by(PART)
            .map(move |at| ServerMsg::JournalChunk {
                offset: at as u32,
                total: bytes.len() as u32,
                data: bytes[at..(at + PART).min(bytes.len())].to_vec(),
            });
        Ok(whole.into_iter().map(ServerMsg::Journal).chain(chunks))
    }

    pub fn send(self, send: impl FnMut(ServerMsg)) -> Result<(), NetError> {
        self.messages()?.for_each(send);
        Ok(())
    }
}

/// Сборка полной выдачи в пределах одного соединения.
#[derive(Default)]
pub struct JournalParts {
    total: usize,
    bytes: Vec<u8>,
}

impl JournalParts {
    pub fn feed(&mut self, m: ServerMsg) -> Option<ServerMsg> {
        let ServerMsg::JournalChunk {
            offset,
            total,
            data,
        } = m
        else {
            // При входе в другой мир сервер отменяет остаток прежней выдачи.
            if matches!(m, ServerMsg::Journal(_) | ServerMsg::Welcome { .. }) {
                *self = Self::default();
            }
            return Some(m);
        };
        let (at, total) = (offset as usize, total as usize);
        if at == 0 {
            self.total = total;
            self.bytes.clear();
        }
        if total > JOURNAL_MAX
            || total != self.total
            || self.bytes.len() != at
            || at + data.len() > total
        {
            *self = Self::default();
            return None;
        }
        self.bytes.extend(data);
        if self.bytes.len() != total {
            return None;
        }
        let joined = std::mem::take(self);
        let journal = postcard::from_bytes::<JournalView>(&joined.bytes).ok()?;
        Some(ServerMsg::Journal(Box::new(journal)))
    }
}

/// Запись новостей: номер, день, текст с метками цвета как есть. С версии 15.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NewsInfo {
    pub id: u32,
    pub day: u32,
    pub text: String,
}

/// Корабль в ангаре: id и графика (`Ship.People.Ranger`; портрет — `SE.<graph>.2ImageP` из `Main.dat`); у доминатора —
/// вид и серия. С версии 15.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HangarShip {
    pub id: ShipId,
    pub graph: String,
    pub dominator: Option<(u8, u8)>,
    /// Карточка `InfoShip` для этого игрока — как в космосе. С версии 84.
    #[serde(default)]
    pub card: Option<ShipCard>,
    /// Рейнджер или пират в тюрьме: строка «(арестован)» `FormHangar.Prison` красным под именем. С версии 84.
    #[serde(default)]
    pub prison: bool,
    /// Правая кнопка — экран сканера (`Cmd::Scan`, звук `Sound.Scan`): не доминатор и без запрета скана скриптом. С
    /// версии 84.
    #[serde(default)]
    pub scan: bool,
    /// Свой транклюкатор: правая кнопка — экран корабля на нём (с Ctrl — обратно в артефакт). С версии 84.
    #[serde(default)]
    pub drone: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub day: u32,
    pub stars: Vec<StarInfo>,
    pub players: Vec<PlayerInfo>,
    pub star: StarView,
    /// «Стоящая» плёнка: положения в начале дня, чтобы показать систему сразу.
    pub film: Film,
    pub me: MeView,
    /// Сохранённые фоновые образы космоса галактики. С версии 3.
    pub space_images: Vec<SpaceImageInfo>,
    /// Созвездия по порядку списка галактики — карта галактики. С версии 18.
    #[serde(default)]
    pub constellations: Vec<ConstellationInfo>,
    /// История полётов игрока от старой записи к новой: плёнки суток, которые сервер ему
    /// разослал, — и из сохранения партии. Пусто — у клиента одна запись, стоящая плёнка входа. С версии 136. Во входе —
    /// только последняя, прочие досылаются следом ([`HISTORY_FILE`]).
    #[serde(default)]
    pub history: Vec<FilmRecord>,
    /// При входе ответ придёт вслед за снимком, открывать разговор заново не надо.
    #[serde(default)]
    pub resume_station: bool,
    #[serde(default)]
    pub resume_gov: bool,
    /// Переопределения окон скриптов партии (`InterfaceState`, `InterfacePos`). С версии 137.
    #[serde(default)]
    pub ui: UiOverrides,
    /// Ворота гиперперехода из сейва в звезде игрока: стоят открытыми до следующих суток. С
    /// версии 182.
    #[serde(default)]
    pub gates: Vec<GateInfo>,
}

/// Ворота гиперперехода сейва: точка, угол картинки в градусах курса, сторона, подпись (пусто — нет).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GateInfo {
    pub x: f32,
    pub y: f32,
    pub angle: f32,
    pub side: f32,
    pub label: String,
}

/// Переопределения окон скриптов: `state` — форма, путь
/// элемента через точку, состояние (0 — не виден, 1 — виден, 2 — виден, кнопка выключена, 3 — кнопка включена);
/// `pos` — форма, путь, сдвиг `x, y, z` от исходных точки и глубины элемента. Клиент накладывает их на свои экраны с этими именами. С версии 137.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiOverrides {
    pub state: Vec<(String, String, i32)>,
    pub pos: Vec<(String, String, [i32; 3])>,
    #[serde(default)]
    pub text: Vec<(String, String, String)>,
    // У postcard нет ключей полей. Даже пустой список должен попасть в кадр.
    #[serde(default)]
    pub image: Vec<(String, String, String)>,
    #[serde(default)]
    pub size: Vec<(String, String, [i32; 2])>,
}

/// Запись истории полётов: звезда и плёнка суток, дальность радара игрока в эти сутки (круг
/// радара повтора). С версии 136.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilmRecord {
    pub star: StarView,
    pub film: Film,
    pub range: f32,
}

impl ShipInfo {
    /// Карточка: на плёнке суток (`film`) — со сведениями на их начало; кого тогда не было, у того её нет.
    pub fn card_at(&self, film: bool) -> Option<&ShipCard> {
        if film && self.newcomer {
            return None;
        }
        self.film_card
            .as_ref()
            .filter(|_| film)
            .or(self.card.as_ref())
    }
}

impl FilmRecord {
    /// Запись суток: корабли — со своими карточками плёнки (повтор показывает только их).
    pub fn new(mut star: StarView, film: Film, range: f32) -> Self {
        for s in &mut star.ships {
            if let Some(c) = s.film_card.take() {
                s.card = Some(c);
            }
        }
        Self { star, film, range }
    }
}

impl MeView {
    /// Дальность радара с бонусами корабля, артефактами и стимулятором, без радара 0.
    pub fn radar_range(&self) -> f32 {
        self.radar_dist
    }

    /// Радар годен: надет, цел и по технологии. При «сверхсканере» дальность есть и без него, а разговор в космосе и
    /// запись плёнки ждут годного.
    pub fn radar_ok(&self) -> bool {
        (self.gear.iter()).any(|i| i.kind == 45 && i.installed && !i.broken && !i.unfit)
    }
}

/// Созвездие для карты галактики: видимость, контур отрезками и многоугольниками (у всех созвездий — запасной, если
/// он задан и открыт скриптом; «упрощение»: всегда основной), связи звёзд. Имя — `Constellations.Name.<место + 1>`, место
/// — номер в списке. Координаты — единицы галактики. С версии 18.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConstellationInfo {
    pub id: u32,
    pub visible: bool,
    pub edges: Vec<[f32; 4]>,
    pub links: Vec<[f32; 4]>,
    pub polygons: Vec<Vec<[f32; 2]>>,
}

/// Код отказа команды: тот же набор, что отказы мира (`mv_world::cmd::Reject`), без текста; «последний бак или
/// двигатель» разделён на два кода — у них разные строки игры.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RejectCode {
    NoPlayer,
    Landed,
    NotLanded,
    InHyper,
    NoPlanet,
    NoStar,
    OutOfRange,
    NoFuel,
    Jumping,
    Dead,
    NotDead,
    NoTarget,
    TargetAway,
    OwnShip,
    NoMarket,
    NoMoney,
    NoSpace,
    NoGoods,
    NoItem,
    Hull,
    NotNeeded,
    NotRepairable,
    Broken,
    NoSlot,
    Overloaded,
    NoDrop,
    LastEngine,
    LastTank,
    BadRelation,
    TooAdvanced,
    NoNodes,
    NoLicense,
    /// Правительство не предлагает этого задания (согласие без предложения). С версии 14.
    NoQuest,
    /// Навык уже наибольший; не хватает свободного опыта. С версии 15.
    SkillMax,
    NoExp,
    /// Сообщение вида 3 или 9 удалить нельзя. С версии 17.
    KeepMessage,
    /// Корабль не пристыкован к станции. С версии 19.
    NotDocked,
    /// Цель стыковки — не станция. С версии 20.
    NotStation,
    /// Стыковка запрещена: станция в гипере (запрет скрипта) — `Help.LandingCancelScript`. С версии 21.
    LandingCancelScript,
    /// Пиратская станция, игрок не пират — `Help.LandingCancelPirate`. С версии 21.
    LandingCancelPirate,
    /// Станция — враг игрока или её отношение к нему < 10 — `Help.LandingCancelWar`. С версии 21.
    LandingCancelWar,
    /// Разговора на станции нет (не открыт или кончился). С версии 19.
    NoTalk,
    /// Нет такого ответа в разговоре. С версии 19.
    NoAnswer,
    /// Сначала ответ на оклик ИИ. С версии 29.
    HailFirst,
    /// Со станцией не говорят по щелчку — к ней стыкуются. С версии 29.
    TalkStation,
    /// Корабль уже говорит с другим игроком. С версии 29.
    TalkBusy,
    /// Корабль с ограничением цели не взять целью, пока ни он нам, ни мы ему не «враг». С версии 30.
    TargetForbidden,
    /// Нет такой дыры в звезде корабля. С версии 34.
    NoHole,
    /// Вход в дыру закрыт. С версии 34.
    HoleClosed,
    /// Пустая запись журнала. С версии 44.
    EmptyRecord,
    /// Скан нельзя (`Help.ScanImpossible`). С версии 45.
    ScanImpossible,
    /// Корабль дальше радара (`Help.ScanOutRange`). С версии 45.
    ScanOutRange,
    /// Сканер не пробивает защиту (`Help.ScanPowerLow`). С версии 45.
    ScanPowerLow,
    /// Прыжки запрещены скриптом. С версии 41.
    NoJump,
    /// Применение — только в обычном космосе (`FormShip.UseOnlyInSpace`). С версии 56.
    OnlyInSpace,
    /// Выпуск транклюкатора в ангар: мест нет (`FormShip.NotUseTranclucator`). С версии 109.
    NoHangarPlace,
    /// У предмета нет применения. С версии 56.
    NoUse,
    /// Запрет экрана корабля станции: имя предмета — текст причины
    /// [`ServerMsg::CommandResult::reason`]. С версии 66.
    RuinItem,
    /// «Война» с планетой, на которой стоит игрок: взлёт и конец хода заперты, правительство ведёт в тюрьму. С версии 78.
    PrisonLock,
    /// [`Cmd::VideoDone`], а ролик этого игрока не ждёт. С версии 79.
    NoVideo,
    /// Маяк разряжен (`FormShip.NotUseTransmitter`): сколько суток до заряда — текст причины. С версии 88.
    TransmitterLow,
    TalkImpossible,
    /// [`Cmd::ScriptAnswer`], а такое окно скрипта игрока не ждёт. С версии 124.
    NoScriptAsk,
    /// Мостика нет (не флагман, гипер, мало энергии); с версии 127.
    NoBridge,
    /// Прыжок при нулевой скорости. С версии 129.
    Speed0,
    /// Вопрос перед починкой орудия «за узлы» (`FormShip.RepairMsgEnoughNode`): причина — «узлы номер_предмета»;
    /// «да» — [`Cmd::RepairItem`] с `nodes`. С версии 142. Недостача узлов — [`RejectCode::NoNodes`] с числом.
    AskNodes,
    /// Вопрос полного ремонта об орудиях «за узлы» (тот же `FormShip.RepairMsgEnoughNode`): причина — узлы. С версии 142.
    AskAllNodes,
    /// Полный ремонт: узлов не хватает (`FormShip.RepairMsgAllNeedNode`), причина — узлы всего; клиент повторяет
    /// [`Cmd::RepairAll`] без них. С версии 142.
    AllNeedNodes,
    /// Скан правой кнопкой: сканер пробивает, но читать корабль нельзя — без подсказки.
    ScanRefused,
    /// Взлёт под замком приказов скрипта: экран остаётся ангаром, без сообщения.
    OrderLock,
    /// Условие чит-кода не выполнено — код молчит. С версии 183.
    CheatMiss,
    /// Правительство предлагает уже другую карту или цену ([`Cmd::GovBuyMap`]), корпус — на других условиях
    /// ([`Cmd::BuyItem`]). С версии 188.
    OfferChanged,
    /// Окно разговора, на которое ответил игрок, уже не то ([`Cmd::WindowAnswer`]): нынешнее приходит следом. Без слов.
    /// С версии 191.
    WindowChanged,
    /// Заявка на планетарный бой уже принята.
    RobotQueued,
    /// Текстовый квест ждёт окончания другого прохождения.
    QuestBusy,
    /// Сутки, за которые клиент подтвердил готовность, уже прошли.
    TurnPassed,
    RuinInHyperSpace,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ServerMsg {
    Welcome {
        /// Счётчик ходов сервера. Растёт и в стазисе, и при откате.
        turn: u64,
        #[serde(default)]
        private_treasury: bool,
        #[serde(default)]
        private_storage: bool,
        #[serde(default)]
        private_maps: bool,
        /// Прогресс исследования планет индивидуальный; зонды и находки приватные. С версии 162.
        #[serde(default)]
        private_survey: bool,
        #[serde(default)]
        private_probes: bool,
        /// Переход на сторону пиратов и прогресс сюжета клана — у каждого свои. С версии 197.
        #[serde(default)]
        private_clan_side: bool,
        #[serde(default)]
        private_clan_story: bool,
        settings: Settings,
        snapshot: Snapshot,
        /// Ход партии: режим, срок суток, пауза, хозяин. С версии 144.
        #[serde(default)]
        flow: Box<Flow>,
        /// Бои партии и предел игроков в сети. С версии 157.
        #[serde(default)]
        battle_pvp: ActivityRules,
        #[serde(default)]
        max_players: u32,
    },
    CommandResult {
        ok: bool,
        /// Причина отказа словами (русский текст сервера).
        reason: Option<String>,
        /// Код отказа — для строки игры на клиенте. С версии 12.
        reject: Option<RejectCode>,
    },
    Waiting {
        day: u32,
        players: Vec<PlayerInfo>,
        /// Сколько мс до истечения таймера хода, если он идёт.
        timer_left_ms: Option<u64>,
        /// Входящие — имена с открытым экраном «Войти» (версия 95): ход ждёт их.
        joining: Vec<String>,
        /// Таймер хода партии, мс (`Settings::turn_timer_ms` хоста сейчас; версия 96).
        #[serde(default)]
        turn_timer_ms: Option<u64>,
        /// Свободные рейнджеры сохранения — имена кораблей игроков слепка, в которые ещё никто не вошёл (версия 104):
        /// экран «Войти» подсказывает, под каким именем войти в своего рейнджера.
        #[serde(default)]
        free: Vec<String>,
        /// Разностная рассылка (протокол 157): в `players` — только изменившиеся с прошлого «ждут» или итога суток
        /// записи, остальные клиент берёт из прошлого списка (по `id`). Полный список — при входе и уходе игроков, после
        /// входа клиента и экранам «Войти»; разностью рассылка на N игроков — O(N) вместо O(N²) байт.
        #[serde(default)]
        delta: bool,
    },
    DayResult {
        /// Номер следующего хода на сервере.
        turn: u64,
        /// Посчитанный день; дальше идёт `day + 1`.
        day: u32,
        star: StarView,
        film: Film,
        players: Vec<PlayerInfo>,
        me: MeView,
        /// Звёзды галактики на конец дня — как `Snapshot.stars`, с отношениями к этому игроку. С версии 24.
        stars: Vec<StarInfo>,
        /// Активность плёнки этого игрока — начальная и конечная, 0…2. С версии 93.
        activity: [u8; 2],
        /// Якорь камеры плёнки этого игрока: точка и «двигать обязательно». С версии 93.
        anchor: Option<([f32; 2], bool)>,
        /// Созвездия с контурами, если за сутки они изменились;
        /// нет — прежние, из `Snapshot.constellations` или прошлых суток. С версии 130.
        #[serde(default)]
        constellations: Option<Vec<ConstellationInfo>>,
        #[serde(default)]
        sounds: Vec<String>,
        /// Эти сутки идут в историю полётов игрока: он был в космосе, взлетал или кончал
        /// гипер. С версии 182.
        #[serde(default)]
        kept: bool,
        /// За кем на шагах плёнки едет якорь `anchor`: (0, планета) или
        /// (1, корабль) — цель посадки и следования; `None` — якорь стоит. С версии 182.
        #[serde(default)]
        anchor_to: Option<(u8, u32)>,
        /// Стазис: номер суток прежний — дальше снова идёт `day`. С версии 182.
        #[serde(default)]
        still: bool,
    },
    /// Состояние корабля игрока после команды на планете: самому игроку и людям на той же планете (у них
    /// изменились остатки). С версии 6.
    Me(Box<MeView>),
    /// Ответ правительства на команду разговора — только самому игроку. С версии 14.
    Gov(Box<GovView>),
    /// Разговор на станции после команды разговора — только самому игроку. С версии 19.
    Talk(Box<TalkView>),
    /// Экран текстового квеста — всем в сети. С версии 27.
    Quest(Box<QuestScreen>),
    /// Оклик ИИ — только окликнутому: после `DayResult`, после `Welcome` и после ответа на прежний, пока есть
    /// ждущие. С версии 25.
    Hail(Box<HailInfo>),
    /// Разговор по щелчку кончился — закрыть окно разговора (вид 4). С версии 29.
    HailClose,
    Error(String),
    /// Ответ на [`ClientMsg::Save`]: имя записанного файла или ошибка. С версии 32. С версии 110 — и автосейв при
    /// взлёте (`AutoSave`, без ошибки): клиент пишет к нему превью, снятое при отправке взлёта.
    Saved {
        file: String,
        error: Option<String>,
    },
    /// Бой аркады начался — всем игрокам в сети; сутки ждут его конца. С версии 34.
    ArcadeStart(Box<ArcadeStart>),
    /// Такт боя: вводы участников, применённые на такте `tick` (не пришёл — прежний); раз в `hash_every` тактов — хэш
    /// состояния после такта (`Battle::hash`). С версии 34.
    ArcadeTick {
        battle: u32,
        tick: u32,
        inputs: Vec<(PlayerId, ArcadeInput)>,
        hash: Option<u64>,
    },
    /// Бой кончился, итог применён к миру. С версии 34.
    ArcadeEnd(ArcadeEnd),
    /// Планетарный бой начался: всем в сети; бой ведёт владелец. С версии 35.
    RobotStart(Box<RobotStart>),
    /// Планетарный бой кончился: всем в сети; затем `Me`. С версии 35.
    RobotEnd(RobotEnd),
    /// Предсказанный путь корабля: ответ на [`ClientMsg::Path`]; свой — и после приказа движения.
    /// С версии 38.
    ShipPath(Box<ShipPath>),
    /// Выдача поиска инфоцентра: исход ([`SEARCH_NO_MONEY`] …) и записи по порядку. С версии 104.
    SearchResult {
        outcome: u8,
        entries: Vec<SearchEntry>,
    },
    Journal(Box<JournalView>),
    /// Рейтинг рейнджеров: ответ на [`ClientMsg::Rating`]. С версии 47.
    Rating(Box<RatingView>),
    /// Экран сканера: ответ на [`Cmd::Scan`]. С версии 45.
    Scan(Box<ScanView>),
    /// Путь и карточка астероида: ответ на [`ClientMsg::Path`]. С версии 38.
    AsteroidPath(Box<AsteroidPath>),
    /// Ответ на [`ClientMsg::Ping`]: метка клиента и связь игроков в игре — пинг и тишина. С версии
    /// 109.
    Pong {
        t: u64,
        rows: Vec<PingRow>,
    },
    /// Новая строка чата партии — всем игрокам в игре. С версии 111.
    Chat(ChatLine),
    /// Чат партии целиком: включён ли хостом и последние строки — при входе и когда хост включает или выключает чат.
    /// С версии 111.
    ChatLog {
        on: bool,
        lines: Vec<ChatLine>,
    },
    /// Достижение игрока: клиент применяет действие к своему `achievements.dat`, пишет
    /// файл и при получении показывает уведомление. С версии 121.
    Achievement {
        key: String,
        op: AchOp,
    },
    /// Окно-сообщение скрипта `MessageBox`: текст игроку, код скрипта не ждёт ответа. С версии 123.
    ScriptBox {
        text: String,
    },
    /// Модальное окно скрипта ждёт ответа игрока: ход стоит до ответа [`Cmd::ScriptAnswer`] или
    /// таймера хода. С версии 124.
    ScriptAsk {
        id: u64,
        ask: ScriptAsk,
    },
    /// Окно `id` больше не ждёт (таймер хода ответил «отменой») — закрыть. С версии 124.
    ScriptAskDone {
        id: u64,
    },
    /// Клиентское событие скрипта (`StarMapCenterView`, `ShowStaticEffect`). С версии 128.
    ScriptUi {
        ev: ScriptUiEvent,
    },
    /// Переопределения окон скриптов сменились (`InterfaceState`, `InterfacePos`) — весь список. С версии 137.
    UiOverrides {
        ui: UiOverrides,
    },
    /// Лобби боя арены сменилось. С версии 143.
    ArenaLobby(Box<ArenaLobby>),
    /// Бой арены начался — его игрокам; дальше [`ServerMsg::ArcadeTick`] с номером боя. С версии 143.
    ArenaStart(Box<ArenaStart>),
    /// Бой арены кончился — его игрокам, затем лобби. С версии 143.
    ArenaEnd(ArenaEnd),
    /// Комната текстового квеста сменилась — каждому в комнате. С версии 143.
    TqRoom(Box<TqRoom>),
    /// Хаб: комнаты сервера по порядку номеров. С версии 143.
    HubRooms(Vec<HubRoom>),
    /// Хаб: этап генерации новой игры комнаты 1…6, 8 — для вступления создателя. С версии 143.
    HubStage(u8),
    HubEnter {
        room: u32,
        key: Option<u64>,
        line: String,
        screen: Option<i32>,
    },
    /// Сохранение партии хаба (`name` — имя файла без расширения `.mvsave`), сжатое gzip, — игроку в его папку `Save`:
    /// «Загрузить» видит его как своё. С версии 143. С версии 184 сервер шлёт его кусками ([`ServerMsg::SavePart`]), целым
    /// его собирает сеть клиента ([`SaveParts`]).
    SaveFile {
        name: String,
        gz: Vec<u8>,
    },
    /// Ход партии сменился: режим, срок суток, пауза и кто её поставил, хозяин партии — всем в игре. С
    /// версии 144.
    Flow(Flow),
    /// Хаб: набор модов и его файлы — ответ на [`ClientMsg::HubMods`]. С версии 146.
    HubModList(Box<HubModList>),
    /// Хаб: кусок файла `file` (номер в запросе [`ClientMsg::HubModGet`]) — не больше [`HUB_MOD_CHUNK`] байт;
    /// `deflate` — кусок сжат (поток deflate без заголовка; сервер жмёт, когда это даёт выигрыш). С версии 146.
    HubModData {
        file: u32,
        data: Vec<u8>,
        deflate: bool,
    },
    /// Обновление: опись комплекта `text` ([`update::Manifest`]) и её подпись ed25519 `sig` (64 байта);
    /// пустая опись — сервер обновлений не раздаёт. **Вне версии протокола:** номер варианта и поля не меняются никогда,
    /// новые варианты [`ServerMsg`] — только после [`ServerMsg::UpdateData`]. С 146.
    UpdateManifest {
        text: Vec<u8>,
        sig: Vec<u8>,
    },
    /// Обновление: кусок файла `file` (номер в запросе [`ClientMsg::UpdateGet`]) — не больше [`HUB_MOD_CHUNK`] байт,
    /// `deflate` — как у [`ServerMsg::HubModData`]. Вне версии протокола. С 146.
    UpdateData {
        file: u32,
        data: Vec<u8>,
        deflate: bool,
    },
    /// Сохранение для отчёта об ошибке (ответ на [`ClientMsg::BugSave`]): файл партии, сжатый gzip; `error` — почему
    /// его нет. С версии 154.
    BugSave {
        gz: Vec<u8>,
        error: Option<String>,
    },
    /// Хаб принял отчёт об ошибке: его номер. Вне версии протокола. С 154.
    BugAccepted {
        id: u32,
    },
    /// Предложение войти в активность другого игрока или снять его виджет. С версии 157.
    JoinOffer(JoinOffer),
    News(Vec<NewsInfo>),
    /// Снимок до перехода, включая голоса и ответ, выбранный сервером при ничьей.
    TqResult {
        screen: Box<QuestScreen>,
        answer: i32,
    },
    /// Куплена карта сектора: карта галактики заново, не дожидаясь суток, — купившему, при
    /// общих картах всем в сети. Поля — как у [`ServerMsg::DayResult`]. С версии 160.
    StarMap {
        stars: Vec<StarInfo>,
        constellations: Vec<ConstellationInfo>,
    },
    /// Выпуск в космосе между ходами. Карточка рассчитывается для каждого наблюдателя. С версии 161.
    DroneReleased {
        star: StarId,
        ship: Box<ShipInfo>,
        track: mv_film::ShipTrack,
    },
    /// Между боями — карта старого гипера. None закрывает её.
    TransitMap(Option<Box<TransitMap>>),
    TransitStep(TransitStep),
    /// Враги разбиты: бой идёт дальше, закончить его может игрок `leader` — владелец боя, без него —
    /// следующий живой участник. Приходит при победе и при смене выводящего. С версии 181.
    /// `rewards` — имена полученных предметов для панели победы, только тому, кому они достанутся.
    ArcadeWon {
        battle: u32,
        leader: PlayerId,
        rewards: Vec<String>,
    },
    /// Предпросмотр награды дыры под кольцами врагов: ключ картинки по порядку
    /// [`ArcadeStart::foes`]. Участнику с работающим анализатором — при начале боя и при всякой перемене.
    ArcadeLoot {
        battle: u32,
        icons: Vec<Option<String>>,
    },
    /// Чёрные дыры звезды `star` сменились между сутками — субпортал, карта галактики, скрипт: весь
    /// список, не дожидаясь суток. С версии 182.
    Holes {
        star: StarId,
        holes: Vec<HoleInfo>,
    },
    /// Чит-код сработал — тому, кто его ввёл: окно `Cheat.Info` и `Cheat.Ok`, `total` — всего очков
    /// партии. Без окна (`HOLE`, `WIN` и коды без цены) — `window: false`. С версии 183.
    Cheated {
        code: u8,
        total: i32,
        window: bool,
        /// Строки кодов `EVENTS`, `INFOS`, `SUDO` — в журнал клиента, `FITNESS` — в `PlayerFit.txt`.
        lines: Vec<String>,
    },
    /// Звезда игрока сменилась между сутками (чит-код): корабли, предметы, дыры и «стоящая» плёнка заново, экран не
    /// меняется. С версии 183.
    StarNow {
        star: Box<StarView>,
        film: Box<Film>,
    },
    /// Партия закрыта паролем: `wrong` — присланный не подошёл, иначе его не было. Дальше разрыв. С версии
    /// 183.
    PasswordNeeded {
        wrong: bool,
    },
    /// Кто сейчас в чате сервера, по порядку входа. С версии 183.
    HubPeople(Vec<String>),
    /// Кусок сохранения `name` (сжатого gzip, всего `len` байт) с места `at` — не больше [`SAVE_PART`]; ответ —
    /// [`ClientMsg::SaveGot`]. Куски идут, только пока других сообщений нет. С версии 184.
    SavePart {
        name: String,
        len: u32,
        at: u32,
        data: Vec<u8>,
    },
    /// Предметы звезды `star` сменились между сутками (выброс из трюма, скрипт): весь список, не дожидаясь суток. С версии
    /// 184.
    StarItems {
        star: StarId,
        items: Vec<SpaceItemInfo>,
    },
    /// Участник `player` выбросил предмет на экране корабля: перед тактом `tick` он ложится на арену,
    /// его номер — следующий после [`ArcadeStart::pickups`] и выброшенных раньше. Место считает бой, координаты `item`
    /// пустые. С версии 185.
    ArcadeDrop {
        battle: u32,
        tick: u32,
        player: PlayerId,
        item: Box<SpaceItemInfo>,
    },
    /// Партия хаба закрывается: `minutes` минут никто не играл. Клиент забирает сохранение и выходит в
    /// меню, как по кнопке «Выход». С версии 186.
    PartyClosed {
        /// 0 — сервер останавливается.
        minutes: u32,
    },
    /// Хаб: такого сохранения на сервере нет — слать файл ([`HubNew::LoadKnown`]). С версии 187.
    HubUpload,
    /// Предложение «купить карту» правительства своей планеты сменилось: сектор открыл напарник или отказано в покупке
    /// ([`GovView::map`]). С версии 188.
    GovMap(Option<MapInfo>),
    /// История полётов до последней плёнки (та — во входе, [`Snapshot::history`]), от старой к новой. По сети не ходит:
    /// клиент складывает её из [`HISTORY_FILE`].
    FilmHistory(Vec<FilmRecord>),
    /// Чат сервера: вошедший — участник `id` под именем `name` (у тёзки — с номером); с этим `id` приходят его строки
    /// ([`ChatLine::from`]). С версии 191.
    HubYou {
        id: PlayerId,
        name: String,
    },
    /// Вход принят, но откроется позже: вернувшийся участник ждёт конца боя своей партии. Текст — игроку, до
    /// [`ServerMsg::Welcome`]. С версии 191.
    EntryWait(String),
    /// Никто не играет: через `minutes` минут партия сохранится и закроется. Держать на экране, пока игрок не
    /// тронет мышь или клавиши; 0 — кто-то вернулся, закрытия не будет. С версии 191.
    CloseSoon {
        minutes: u32,
    },
    /// Обмен между игроками состоялся — обоим: звук покупки. Окно закрывает [`ServerMsg::HailClose`], он
    /// приходит и при прерванном обмене. С версии 191.
    ExchangeDone,
    /// Правка своего бортового журнала после [`Cmd::JournalAdd`] и [`Cmd::JournalDelete`] вместо журнала целиком: новая
    /// запись в конец, номер удалённой и сколько записей теперь. У клиента вышло другое число — журнал запрашивается
    /// заново ([`Cmd::JournalOpen`]). С версии 191.
    JournalPart {
        add: Option<(i32, String)>,
        delete: Option<u32>,
        len: u32,
    },
    /// Объявление сервера: `id` — то же оно или новое, `left` — секунд до срока, если он назначен. Пустой
    /// `text` — объявление снято. Приходит всем подключениям комнат и чата лобби. С версии 192.
    Announce {
        id: u64,
        text: String,
        left: Option<u32>,
    },
    /// До первого Waiting на экране входа. Сам Joining сохраняет прежний формат для обновления.
    PartyMods(Vec<String>),
    /// Поменялась общая казна, прочие страницы игрока прежние.
    Wallet {
        money: u32,
        debt: u64,
    },
    /// Отошедший участник больше не держит такт открытым экраном корабля.
    ArcadeShipClosed {
        battle: u32,
    },
    /// Чьего боя ждёт заявка на планетарный бой. None — ожидание кончилось.
    RobotQueued(Option<PlayerId>),
    /// Панель оружия на карте перелёта сменилась: выбор, группы, экран корабля.
    TransitPanel(Box<TransitPanel>),
    /// Ответ на [`ClientMsg::Leave`]: сколько сохранений ещё придёт. Ноль — последнее у игрока уже есть. С версии 195.
    Leaving {
        files: u8,
    },
    /// Полная выдача журнала не поместилась в один кадр. С версии 196.
    JournalChunk {
        offset: u32,
        total: u32,
        data: Vec<u8>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum TransitAction {
    Play {
        once: bool,
    },
    Pause,
    Node {
        node: u32,
        append: bool,
        once: bool,
    },
    Fight,
    /// `1…5` — выбор орудия гнезда корпуса, `Shift+1…5` и щелчок по `F<n>` — перенос его между группами огня.
    Select(u8),
    Swap(u8),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TransitNode {
    pub x: f32,
    pub y: f32,
    pub kind: u8,
    pub danger: i32,
    #[serde(default)]
    pub approach: i32,
    pub foes: Option<u32>,
    pub out: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TransitMap {
    pub owner: PlayerId,
    pub ship: String,
    /// Сторона картинки корабля — та же, что в космосе.
    pub ship_size: u32,
    pub from: StarId,
    pub to: StarId,
    pub day: u32,
    pub days: u32,
    pub entry: u32,
    pub exit: u32,
    pub bg: String,
    pub nodes: Vec<TransitNode>,
    pub state: TransitStep,
    /// Панель оружия хозяина прыжка.
    #[serde(default)]
    pub panel: Option<TransitPanel>,
}

/// Орудие на карте перелёта: аркадный вид 0…17, гнездо корпуса 0…4, заряд, вторая группа.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitGun {
    pub kind: u8,
    pub place: u8,
    pub energy: i32,
    pub second: bool,
}

/// Панель оружия и бонусы на карте перелёта: какими остались после боя. `cur` — места текущих орудий
/// групп в `guns`, `tick` — такт, на котором кончился бой (по нему стоит мигалка «нет энергии»).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitPanel {
    pub trip: u32,
    pub guns: Vec<TransitGun>,
    pub cur: [Option<u8>; 2],
    pub bonus: [u32; 8],
    pub tick: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TransitStep {
    pub trip: u32,
    pub at: u32,
    pub x: f32,
    pub y: f32,
    /// Курс корабля, радианы: 0 — вправо, π/2 — вниз.
    pub heading: f32,
    pub playing: bool,
    pub moving: bool,
    pub path: Vec<u32>,
}

/// Связь игрока для табло (ответ [`ServerMsg::Pong`]): `rtt` — круг до его клиента, мс; `quiet_ms` —
/// сколько его клиент молчит сверх порога (0 — связь есть). С версии 109.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PingRow {
    pub player: PlayerId,
    pub rtt: Option<u32>,
    pub quiet_ms: u32,
    /// Игрок отошёл от игры и столько секунд ничего не делал; 0 — на месте. С версии 186.
    pub away_s: u32,
}

/// Что показать путём. С версии 38.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PathTarget {
    /// Свой корабль (режим приказов).
    Own,
    /// Чужой корабль под карточкой `InfoShip`.
    Ship(ShipId),
    /// Астероид под карточкой `InfoStd`.
    Asteroid(u32),
}

/// Значок конца пути: `Move`, `Landing`, `JumpHole`, `FollowNear` /
/// `FollowMin` / `FollowMax` (режим преследования 0 / 1 / иначе), `Kamikaze`. С версии 38; с версии 62 — `AutoBattle`
/// (своя отложенная «атака с преследованием» до начала суток).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PathEnd {
    #[default]
    Move,
    Landing,
    JumpHole,
    FollowNear,
    FollowMin,
    FollowMax,
    Kamikaze,
    AutoBattle,
}

/// Предсказанный путь корабля: узлы шагов движения по порядку до конца приказа (не дальше 30 суток),
/// число суток (у посадки — сутки посадки), значок конца. `refused` — пути нет (корабль вне радара, Террон, в гипере,
/// без приказа движения). С версии 38.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShipPath {
    pub ship: ShipId,
    pub nodes: Vec<[f32; 2]>,
    pub days: u32,
    /// Конец каждых суток — число узлов к концу этих суток (граница суток, `Bm.PI.Path3`).
    pub day_ends: Vec<u32>,
    pub end: PathEnd,
    pub refused: bool,
    /// Планета посадки «фактического» пути ([`ClientMsg::ActualPaths`]). С версии 189.
    pub planet: Option<PathPlanet>,
}

/// Планета в «фактическом» пути посадки: её положения отсюда до посадки по порядку, `step` на сутки; последнее — где она
/// будет, когда корабль сядет. С версии 189.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PathPlanet {
    pub id: PlanetId,
    pub track: Vec<[f32; 2]>,
    pub step: u32,
}

/// Путь астероида — 2 400 предсказанных положений (первые 800 — точки, все — линия мини-карты) — и карточка
/// `InfoStd`: имя (`Asteroid.Name`), текст (`Asteroid.Text`, подстановки жёлтым), скорость, число минералов.
/// `refused` — астероида нет в звезде игрока. С версии 38.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AsteroidPath {
    pub id: u32,
    pub points: Vec<[f32; 2]>,
    pub name: String,
    pub text: String,
    pub speed: i32,
    pub count: i32,
    pub refused: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("сеть: {0}")]
    Io(#[from] std::io::Error),
    #[error("кадр: {0}")]
    Codec(#[from] postcard::Error),
    #[error("кадр {0} байт больше предела")]
    TooBig(usize),
    #[error("другая версия протокола хаба: {0}")]
    HubProtocol(u32),
}

/// Необязательные часы непрерывных ходов. Дополнение ПОСЛЕ целого
/// ServerMsg, только у DayResult и Flow. Старый read_msg читает первый
/// объект postcard и пропускает остаток именно этого кадра. Поля сообщений,
/// номера вариантов и формат в обратном направлении не меняются.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilmTiming {
    pub day: u32,
    /// Естественная длина самой длинной плёнки участников.
    pub film_ms: u64,
    /// На общей паузе — сколько прошло от начала срока этих суток.
    pub paused_ms: Option<u64>,
}

const FILM_TAG: [u8; 4] = *b"MVF4";

pub fn encode_turn(msg: &ServerMsg, timing: Option<FilmTiming>) -> Result<Vec<u8>, NetError> {
    if let Some(t) = timing {
        debug_assert!(matches!(
            msg,
            ServerMsg::DayResult { .. } | ServerMsg::Flow(_)
        ));
        match encode(&(msg, FILM_TAG, t)) {
            // Кадр у предела важнее необязательных часов.
            Err(NetError::TooBig(_)) => (),
            result => return result,
        }
    }
    encode(msg)
}

pub async fn read_game<R: AsyncReadExt + Unpin>(
    r: &mut R,
) -> Result<
    (
        ServerMsg,
        Option<FilmTiming>,
        usize,
        std::time::Duration,
        std::time::Duration,
    ),
    NetError,
> {
    let n = r.read_u32_le().await? as usize;
    let start = std::time::Instant::now();
    let body = read_body(r, MAX_FRAME, n).await?;
    let ready = std::time::Instant::now();
    let (msg, rest) = postcard::take_from_bytes(&body)?;
    let timing = match &msg {
        ServerMsg::DayResult { .. } | ServerMsg::Flow(_) => rest
            .strip_prefix(&FILM_TAG)
            .and_then(|b| postcard::from_bytes::<FilmTiming>(b).ok())
            .filter(|t| t.film_ms <= DAY_MS_MAX),
        _ => None,
    };
    Ok((msg, timing, n, ready - start, ready.elapsed()))
}

/// Дополнение после [`ServerMsg::UpdateManifest`]: сервер продолжает раздачу с места обрыва
/// ([`ClientMsg::UpdateGetFrom`]). Прежний клиент остаток кадра пропускает.
const RESUME_TAG: [u8; 4] = *b"MVR1";

/// Ответ хаба на [`ClientMsg::UpdateCheck`] — с пометкой [`RESUME_TAG`].
pub async fn write_update_manifest<W: AsyncWriteExt + Unpin>(
    w: &mut W,
    msg: &ServerMsg,
) -> Result<(), NetError> {
    write_msg(w, &(msg, RESUME_TAG)).await
}

/// Ответ сервера на [`ClientMsg::UpdateCheck`] и умеет ли он продолжать раздачу.
pub async fn read_update_manifest<R: AsyncReadExt + Unpin>(
    r: &mut R,
) -> Result<(ServerMsg, bool), NetError> {
    let body = frame(r, MAX_FRAME).await?;
    let (msg, rest) = postcard::take_from_bytes(&body)?;
    Ok((msg, rest == RESUME_TAG))
}

/// Кадр в байты (длина + тело).
pub fn encode<T: Serialize>(msg: &T) -> Result<Vec<u8>, NetError> {
    let body = postcard::to_allocvec(msg)?;
    if body.len() > MAX_FRAME {
        return Err(NetError::TooBig(body.len()));
    }
    let mut buf = Vec::with_capacity(body.len() + 4);
    buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
    buf.extend_from_slice(&body);
    Ok(buf)
}

pub async fn write_msg<W, T>(w: &mut W, msg: &T) -> Result<(), NetError>
where
    W: AsyncWriteExt + Unpin,
    T: Serialize,
{
    w.write_all(&encode(msg)?).await?;
    w.flush().await?;
    Ok(())
}

pub async fn read_msg<R, T>(r: &mut R) -> Result<T, NetError>
where
    R: AsyncReadExt + Unpin,
    T: DeserializeOwned,
{
    let body = frame(r, MAX_FRAME).await?;
    Ok(postcard::from_bytes(&body)?)
}

/// Память растёт по пришедшим байтам, а не по обещанной длине.
async fn frame<R: AsyncReadExt + Unpin>(r: &mut R, limit: usize) -> Result<Vec<u8>, NetError> {
    let n = r.read_u32_le().await? as usize;
    read_body(r, limit, n).await
}

pub async fn read_timed<R, T>(
    r: &mut R,
) -> Result<(T, usize, std::time::Duration, std::time::Duration), NetError>
where
    R: AsyncReadExt + Unpin,
    T: DeserializeOwned,
{
    let n = r.read_u32_le().await? as usize;
    let start = std::time::Instant::now();
    let body = read_body(r, MAX_FRAME, n).await?;
    let ready = std::time::Instant::now();
    let message = postcard::from_bytes(&body)?;
    Ok((message, n, ready - start, ready.elapsed()))
}

async fn read_body<R: AsyncReadExt + Unpin>(
    r: &mut R,
    limit: usize,
    n: usize,
) -> Result<Vec<u8>, NetError> {
    if n > limit {
        return Err(NetError::TooBig(n));
    }
    if n == 0 {
        return Err(NetError::Codec(postcard::Error::DeserializeUnexpectedEnd));
    }
    let mut body = Vec::with_capacity(n.min(8192));
    while body.len() < n {
        let end = (body.len() + 8192).min(n);
        let start = body.len();
        body.resize(end, 0);
        r.read_exact(&mut body[start..]).await?;
    }
    Ok(body)
}

/// Максимум байт в теле одного сообщения от клиента (без длины кадра).
pub const CLIENT_FRAME_MAX: usize = 256 * 1024;

/// К серверу идут команды, а не снимки мира. Запас под набор модов и ссылки чата.
/// Остаток после команды не принимаем: сообщение должно занимать ровно один кадр.
pub async fn read_client<R: AsyncReadExt + Unpin>(r: &mut R) -> Result<ClientMsg, NetError> {
    let body = frame(r, CLIENT_FRAME_MAX).await?;
    decode_client(&body)
}

/// Первое сообщение хаба. У HubCreate версия идёт сразу за номером
/// варианта. Состав параметров партии после неё зависит от сборки.
/// Запросы обновления и отчёты об ошибках остаются межверсионными.
pub async fn read_hub_request<R: AsyncReadExt + Unpin>(r: &mut R) -> Result<ClientMsg, NetError> {
    let body = frame(r, CLIENT_FRAME_MAX).await?;
    if let Some((&HUB_CREATE_TAG, rest)) = body.split_first() {
        let (protocol, _) = postcard::take_from_bytes::<u32>(rest)?;
        if protocol != PROTOCOL {
            return Err(NetError::HubProtocol(protocol));
        }
    }
    decode_client(&body)
}

const HUB_CREATE_TAG: u8 = 23;

fn decode_client(body: &[u8]) -> Result<ClientMsg, NetError> {
    let (msg, tail) = postcard::take_from_bytes(body)?;
    if !tail.is_empty() {
        return Err(NetError::Codec(postcard::Error::DeserializeBadEncoding));
    }
    Ok(msg)
}
