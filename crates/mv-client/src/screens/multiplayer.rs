//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.
//!
//! Мультиплеер планетарных боёв в главном меню: лаунчер MatrixNet v1.1.2 внутри игры. Вход —
//! кнопка «Мультиплеер» экрана `ML.LoadRobot` на месте «Отмены»; сеть, комнаты и бой — модуль [`crate::matrixnet`].
//!
//! Вид — та же форма `ML.LoadRobot`: рамка окна, заголовок, три кнопки-вкладки сверху,
//! список слева строками `Bm.FormLoadRobot.2Slot*`, картинка карты, окно описания с полосой, «Старт» / «Отмена» и
//! крестик; своих картинок нет. Кнопки столбца действий лобби — копии вкладок справа от картинки карты.
//!
//! Страницы: главная (папка комплекта; «на сервер», «по LAN», реплеи), комнаты сервера, выбор карты
//! (создание комнаты, смена карты, игра по LAN), правила матча и пароль комнаты, лобби (места, чат, готовность, старт, итог), LAN (создать,
//! присоединиться). Крестик — назад на экран боёв; `Esc` — на шаг назад.
//!
//! Настройки игрока — в главном меню: имя и портрет — виджет игрока;
//! сервер — хост «Сервера мультиплеера» настроек с портом директории MatrixNet ([`kit::server`]); журналы боёв —
//! переключатель вкладки «Мультиплеер» ([`crate::screens::settings::battle_logs`]); моды боя и вида — группа
//! «Планетарные бои» окна «Модификации». Здесь из модов — только набор боя комнаты в лобби.
//!
//! Карты: третья вкладка формы — «СВОИ» (файлы `.cmap` в `Matrix\Map` комплекта), «ПРАВИЛА» и
//! «РЕДАКТОР КАРТ» — в столбце кнопок справа от картинки; картинка карты — из комплекта
//! (`kit::thumb`: картинка рядом, своя картинка пака или рисунок рельефа). В лобби — строка «Случайная карта» со своими
//! кнопками («СГЕНЕРИРОВАТЬ», «НАСТРОЙКИ», «ВЫКЛЮЧИТЬ») и полосой хода словами; страница «НАСТРОЙКИ ГЕНЕРАЦИИ» —
//! строками, как правила матча.
//!
//! Флажки, рамки образца цвета, полосы хода, метки вида мода и значки строк — из атласа лаунчера ([`super::mp_atlas`],
//! данными: мод подменяет раскладку и картинку); строки, кнопки и рамка картинки карты — из игры.

use super::mp_atlas::{Atlas, Deco, State};
use super::textscroll::{self, Sb};
use crate::forms::{Form, Kind, NodeId, Rect, build, res::Res};
use crate::gfx::{Gfx, TexId};
use crate::matrixnet::kit::MapInfo;
use crate::matrixnet::kit::{self, Kit, Settings};
use crate::matrixnet::lobby::{Lobby, Mode};
use crate::matrixnet::mapgen::{self, GenOpts};
use crate::matrixnet::maplib::{self, LibMap};
use crate::matrixnet::mods::{self, Mods};
use crate::matrixnet::wire::Rules;
use crate::matrixnet::{engine, link, replays, wire};
use mv_media::Rgba;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

const ROW_W: i32 = 519;
/// Миниатюра карты в строке (комнаты, «СООБЩЕСТВО»): квадрат с рамкой, картинка внутри; текст строки — правее.
const ROW_PIC: i32 = 35;
const ROW_PIC_IN: u32 = 29;
const ROW_TEXT_X: i32 = 46;
/// Рамка картинки карты в окне `Bm.FormLoadRobot.2BG`: квадрат 149×149 от (630, 106) — уголки, линия, шум.
const PIC_FRAME: (u32, u32, u32) = (630, 106, 149);
const ROW_H: i32 = 37;
/// Ширина названия стороны в строке лобби: щелчок по нему у хозяина — цвет стороны.
const COLOR_HIT_W: i32 = 124;
const ROW_STEP: i32 = 42;
const LIST_H: i32 = 457;
const BAR: (i32, i32, i32, i32) = (574, 161, 591, 618);
const CYAN: &str = "88,229,255";
const GREY: &str = "112,112,112";
const YELLOW: &str = "255,239,132";
const BLUE: &str = "0,71,234";
/// Кнопок в столбце действий лобби.
const ACTS: usize = 5;
/// Что делает кнопка столбца: места лобби (0 занять / выгнать, 1 команда, 2 ИИ, 3 «+ место», 4 «− место»), правила
/// матча, редактор карт, случайная карта — сгенерировать, настройки, выключить.
const ACT_RULES: usize = 5;
const ACT_EDITOR: usize = 6;
const ACT_GEN: usize = 7;
const ACT_GENSET: usize = 8;
const ACT_GENOFF: usize = 9;
const ACT_MODS: usize = 10;
const ACT_MODS_ASK: usize = 11;
/// Кнопка «ПЕРЕСАДИТЬ» над местом игрока.
const ACT_MOVE: usize = 12;
/// Вкладка «СООБЩЕСТВО» страницы карт — кнопкой столбца (четвёртой вкладке над списком места нет: справа картинка).
const ACT_COMMUNITY: usize = 13;
/// Цвета значков атласа (белых в картинке): голубой, серый, янтарный, зелёный.
const T_CYAN: [u8; 3] = [88, 229, 255];
const T_GREY: [u8; 3] = [112, 112, 112];
const T_AMBER: [u8; 3] = [240, 200, 90];
const T_GREEN: [u8; 3] = [120, 230, 140];
/// Полоса хода и метка вида мода в строке: ширина; промежуток между деталями; край строки для деталей.
const BAR_W: u32 = 150;
const TAG_W: u32 = 54;
const DECO_GAP: i32 = 6;
const DECO_EDGE: i32 = 10;
/// Надпись на метке вида мода.
const TAG_TEXT: &str = "6,22,34";

/// Что сделать главному меню.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// Назад на экран боёв.
    Back,
    /// Окно с текстом.
    Notice(String),
}

/// Страница.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    Lan,
    Rooms,
    Maps,
    Lobby,
    /// Правила матча и пароль комнаты.
    Rules,
    /// Настройки генерации случайной карты.
    GenSet,
    /// Цвет стороны: палитра и свой цвет.
    Colors,
    /// Записи боёв: смотреть, удалить.
    Replays,
    /// Моды боя комнаты (из лобби): набор хозяина. Выбор игрока — в окне «Модификации» главного меню.
    Mods,
    /// Окно «МОДЫ КОМНАТЫ»: набор боя комнаты не тот, что у игрока.
    RoomMods,
    /// Пересадка игрока: свободные места и места ИИ.
    Move,
}

/// Поле ввода.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Kit,
    LanIp,
    Title,
    Pass,
    Chat,
    /// Пароль своей комнаты (при создании и у хозяина в лобби).
    RoomPass,
    /// Номер случайной карты (только цифры).
    GenSeed,
    /// Свой цвет стороны: шесть шестнадцатеричных цифр `RRGGBB`.
    Rgb,
}

/// Для какой комнаты правила матча.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RulesFor {
    /// Новая комната сервера (с паролем).
    Create,
    /// Новое лобби LAN.
    LanHost,
    /// Комната, где мы сейчас: правит хозяин, остальные смотрят.
    Room,
}

/// Строка правил матча (`AskRules`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RuleRow {
    Balance,
    Manual,
    Leave,
    Fog,
    Start,
    Income,
    Ban(usize),
}

/// Строка настроек генерации (`AskGenOpts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GenRow {
    Land,
    Center,
    Size,
    Fac,
    Keep,
    Bases,
}

/// Для чего выбирается карта.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MapFor {
    /// Новая комната сервера.
    Create,
    /// Хозяин LAN открывает лобби.
    LanHost,
    /// Смена карты лобби.
    Change,
}

/// Что делает строка.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Act {
    None,
    Field(Field),
    Server,
    Lan,
    LanHost,
    LanJoin,
    Room(i32),
    Map(String),
    Seat(usize),
    Rule(RuleRow),
    Gen(GenRow),
    /// Строка лобби «Случайная карта».
    GenMap,
    /// Цвет палитры на странице цвета стороны.
    Color(i32),
    /// Строка «Реплеи» главной страницы.
    Replays,
    /// Запись боя по номеру в списке страницы реплеев.
    Replay(usize),
    /// Мод на странице модов.
    Mod(String),
    /// Строка лобби «Моды боя».
    RoomMods,
    /// Место, куда пересадить игрока (страница пересадки).
    MoveTo(usize),
    /// Карта вкладки «СООБЩЕСТВО»: библиотеки сервера или мода на диске.
    Community(String),
}

#[derive(Clone, Debug)]
struct Row {
    left: String,
    mid: String,
    right: String,
    /// Цвет левой надписи (сторона) или всей строки.
    color: String,
    act: Act,
    enabled: bool,
    /// Карта, чья миниатюра — слева в строке.
    pic: Option<String>,
    /// Детали атласа: в начале строки (флажок, образец цвета, значок), перед средней надписью лобби, в конце строки
    /// (первая — у правого края, следующие левее; правая надпись — левее их).
    lead: Option<Deco>,
    mid_icon: Option<Deco>,
    tail: Vec<Deco>,
    /// Место человека с портретом: имя в лобби — портрет перед средней надписью.
    face: Option<String>,
}

impl Row {
    fn new(left: impl Into<String>, right: impl Into<String>, act: Act) -> Self {
        Self {
            left: left.into(),
            mid: String::new(),
            right: right.into(),
            color: CYAN.into(),
            act,
            enabled: true,
            pic: None,
            lead: None,
            mid_icon: None,
            tail: vec![],
            face: None,
        }
    }
}

/// Карта вкладки «СООБЩЕСТВО» (`CommunityMapList`): строка, карта библиотеки (её нет — карта мода на диске), скачана
/// ли, мод карты.
struct Community {
    info: MapInfo,
    lib: Option<LibMap>,
    here: bool,
    mod_name: String,
}

/// Миниатюра строки: картинка, есть ли в ней карта (нет — пустая рамка, попробовать снова, когда придёт), при каких
/// миниатюрах библиотеки и файлах сделана, версия для текстуры.
struct RowImg {
    img: Rgba,
    full: bool,
    rev: u32,
    ver: u32,
}

pub struct Multiplayer {
    pub page: Page,
    set: Settings,
    /// Сервер MatrixNet — из настроек при открытии экрана ([`kit::server`]).
    server: String,
    game: Option<PathBuf>,
    kit: Result<Kit, String>,
    kit_edit: String,
    /// Свой портрет для комнат (base64 PNG 48×48, `AVATAR`).
    avatar: String,
    lobby: Option<Lobby>,
    battle: Option<engine::Battle>,
    /// Журналы боёв без лобби (вышли из комнаты или соединение пересоздано): очередь и бой, чей движок идёт.
    logs_keep: Option<crate::matrixnet::logs::Logs>,
    /// Место игрока, которого пересаживают.
    move_from: usize,
    /// Бой ждёт закрытия прошлого окна движка.
    pending: Option<(i32, crate::matrixnet::lobby::Launch)>,
    rows: Vec<Row>,
    row_nodes: Vec<(NodeId, NodeId)>,
    act_nodes: Vec<NodeId>,
    /// Что делает кнопка столбца по порядку: 0 занять / выгнать, 1 команда, 2 ИИ, 3 «+ место», 4 «− место».
    act_kinds: Vec<usize>,
    sel: Option<usize>,
    hover: Option<usize>,
    scroll: i32,
    focus: Option<Field>,
    title: String,
    pass: String,
    chat: String,
    map_tab: i32,
    /// Карта под редактором правил и её вкладка. Если карта исчезнет, ждём явного выбора другой.
    rules_map: Option<(i32, Act)>,
    map_for: MapFor,
    picture: Option<Rgba>,
    pic_of: String,
    pic_dirty: bool,
    tex: Option<TexId>,
    /// Карты модов на диске для вкладки «СООБЩЕСТВО» (читаются при входе на страницу карт).
    mod_maps: Vec<maplib::ModMap>,
    /// Выбор карты сообщества ждёт загрузки: для чего (создать комнату, сменить карту).
    pick_for: Option<MapFor>,
    /// Миниатюры строк: узлы и карты, картинки, текстуры; рамка (из игры: в атласе A рамки нет) и узел кнопки
    /// «СООБЩЕСТВО», нажатой как вкладка.
    row_pics: Vec<(NodeId, String)>,
    row_pics_dirty: bool,
    row_imgs: BTreeMap<String, RowImg>,
    row_tex: BTreeMap<String, (TexId, u32)>,
    row_frame: Option<Option<Rgba>>,
    community_btn: Option<NodeId>,
    /// Атлас лаунчера; узлы деталей строк (узел, строка, деталь) и их текстуры по детали и состоянию; при каких
    /// мыши, выборе и строках узлы получили картинки; ход отправки журналов, показанный на главной.
    atlas: Atlas,
    deco_nodes: Vec<(NodeId, usize, Deco)>,
    /// Портреты мест лобби: узлы с именем места, текстуры по имени и смена портретов лобби, под которую они
    /// собраны.
    av_nodes: Vec<(NodeId, String)>,
    av_tex: BTreeMap<String, (TexId, (u32, u32))>,
    av_seen: u32,
    deco_tex: BTreeMap<(Deco, State), (TexId, (u32, u32))>,
    deco_rev: u32,
    deco_seen: (Option<usize>, Option<usize>, u32),
    logs_seen: Option<(u32, u32)>,
    seen: (u32, u32, Page),
    last_click: Option<(Page, Act, Instant)>,
    rooms_asked: Instant,
    sb: Sb,
    msg_sb: Sb,
    caps: BTreeMap<String, (i32, i32, u32, u32)>,
    font: Option<std::sync::Arc<mv_media::aft::Font>>,
    /// Окна для главного меню.
    notices: Vec<String>,
    /// Правила матча и пароль — для новой комнаты (держатся до выхода) или правка своей; запрет ручного управления.
    rules: Rules,
    no_manual: bool,
    room_pass: String,
    /// Пароль комнаты в лобби правили (`PASS|` уйдёт и пустым — снять).
    pass_dirty: bool,
    rules_for: RulesFor,
    /// Куда вернуться со страницы правил; что вернуть по «НАЗАД».
    rules_back: Page,
    rules_undo: (Rules, bool, String, bool),
    /// Настройки генерации на странице и номер карты строкой; куда вернуться.
    gen_edit: GenOpts,
    gen_seed: String,
    /// Картинка снята при таком `disk_rev` лобби (файл карты лёг — заново).
    pic_rev: u32,
    /// Строка-весть страницы карт (редактор открывается, своя карта не раздаётся).
    maps_note: String,
    /// Сторона, которой выбирают цвет, и свой цвет строкой.
    color_side: i32,
    color_hex: String,
    /// Записи боёв страницы реплеев; запись, ждущая второго «УДАЛИТЬ»; весть страницы.
    replays: Vec<replays::ReplayInfo>,
    del_armed: Option<PathBuf>,
    replay_note: String,
    /// Моды комплекта вне лобби (выбор игрока из «Модификаций»: карты сообщества, LAN, скины реплеев); выбор на
    /// странице набора боя комнаты.
    mods: Mods,
    mods_edit: Vec<String>,
}

fn set(form: &mut Form, id: NodeId, params: &[(&str, &str)]) {
    for (k, v) in params {
        form.nodes[id].p.insert((*k).into(), (*v).into());
    }
}

fn label(form: &mut Form, parent: NodeId, text: &str, r: Rect, color: &str, align: &str) -> NodeId {
    let id = form.add_child(parent, Kind::Label, r, 7.0);
    form.nodes[id].text = vec![glyphs(text)];
    set(
        form,
        id,
        &[
            ("Font", "Font.2Normal"),
            ("TextColor", color),
            ("AlignX", align),
            ("AlignY", "CenterEx"),
            ("WordWrap", "False"),
        ],
    );
    id
}

/// Подпись кнопки.
fn caption(form: &mut Form, name: &str, text: &str) {
    if let Some(id) = form.find(name) {
        form.nodes[id].p.insert("CaptionText".into(), glyphs(text));
    }
}

/// Показать кнопку с подписью или спрятать (пустая подпись).
fn button(form: &mut Form, name: &str, text: &str, enabled: bool) {
    if let Some(id) = form.find(name) {
        let n = &mut form.nodes[id];
        n.active = !text.is_empty();
        n.btn.disable = !enabled;
        n.p.insert("CaptionText".into(), glyphs(text));
    }
}

/// Строка с обрезкой по числу знаков (длинный путь — с многоточием в начале).
fn clip_left(s: &str, n: usize) -> String {
    let c = s.chars().count();
    if c <= n {
        s.to_string()
    } else {
        format!("…{}", s.chars().skip(c - n + 1).collect::<String>())
    }
}

fn clip_right(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    }
}

/// Разметка надписи: текст игрока без своих тегов.
fn plain(s: &str) -> String {
    s.replace('<', "(").replace('>', ")")
}

/// Знаки, которых нет в шрифтах игры (кавычки-ёлочки, тире, многоточие), — простыми.
pub fn glyphs(s: &str) -> String {
    s.replace(['«', '»'], "\"")
        .replace(['—', '−', '–', '·'], "-")
        .replace('…', "...")
}

impl Multiplayer {
    /// Открыть поверх формы `LoadRobot` (её собрал и разложил владелец): своё на месте списка, сложности и кнопок.
    pub fn open(form: &mut Form, res: &mut Res, game: Option<&Path>) -> Self {
        let mut set = Settings::load();
        // Имя и портрет — профиль игрока; портрет комнатам — 48×48 PNG.
        let prof = crate::profile::get();
        set.name.clone_from(&prof.name);
        let pic = res.rgba(&prof.key());
        let avatar = pic
            .as_ref()
            .and_then(crate::profile::avatar_b64)
            .unwrap_or_default();
        println!(
            "мультиплеер: игрок «{}», портрет {} ({}, base64 {} знаков)",
            prof.name,
            prof.code(),
            pic.as_ref().map_or("картинки нет".to_string(), |p| format!(
                "{}×{}",
                p.w, p.h
            )),
            avatar.len()
        );
        if set.lan_ip.trim().is_empty() {
            set.lan_ip = "192.168.1.".into();
        }
        let saved = (!set.kit.is_empty()).then(|| PathBuf::from(&set.kit));
        let found = kit::candidates(saved.as_deref(), game);
        let kit = match found.first() {
            Some(p) => open_kit(p),
            None => Err("Комплект MatrixNet v1.1.2 не найден.\n\nРаспакуйте его в отдельную папку (рядом с папкой игры \
                         он найдётся сам), запустите один раз MatrixNet.exe — первый запуск подключает данные игры. \
                         Потом укажите папку здесь: строка «Папка MatrixNet»."
                .to_string()),
        };
        let mut notices = Vec::new();
        if let Ok(k) = &kit {
            if let Some(note) = kit_notice(saved.as_deref(), k) {
                notices.push(note);
            }
            if set.kit.is_empty() {
                set.kit = k.root.display().to_string();
            }
        }
        let kit_edit = kit
            .as_ref()
            .map_or_else(|_| set.kit.clone(), |k| k.root.display().to_string());
        let mut s = Self {
            page: Page::Home,
            set,
            // Сервер боёв — всегда из настроек: прежний `server=` комплекта не читается.
            server: kit::server(),
            game: game.map(Path::to_path_buf),
            kit,
            kit_edit,
            avatar,
            lobby: None,
            battle: None,
            logs_keep: None,
            move_from: 0,
            pending: None,
            rows: vec![],
            row_nodes: vec![],
            act_nodes: vec![],
            act_kinds: vec![],
            sel: None,
            hover: None,
            scroll: 0,
            focus: None,
            title: String::new(),
            pass: String::new(),
            chat: String::new(),
            map_tab: 0,
            rules_map: None,
            map_for: MapFor::Create,
            picture: None,
            pic_of: String::new(),
            pic_dirty: true,
            tex: None,
            mod_maps: vec![],
            pick_for: None,
            row_pics: vec![],
            row_pics_dirty: false,
            row_imgs: BTreeMap::new(),
            row_tex: BTreeMap::new(),
            row_frame: None,
            community_btn: None,
            atlas: Atlas::load(&|p| res.read_path(p)),
            deco_nodes: vec![],
            av_nodes: vec![],
            av_tex: BTreeMap::new(),
            av_seen: u32::MAX,
            deco_tex: BTreeMap::new(),
            deco_rev: 0,
            deco_seen: (None, None, u32::MAX),
            logs_seen: None,
            seen: (u32::MAX, u32::MAX, Page::Home),
            last_click: None,
            rooms_asked: Instant::now(),
            sb: Sb::default(),
            msg_sb: Sb::default(),
            caps: ["Bm.SB.2V1_TopN", "Bm.SB.2V1_BottomN"]
                .iter()
                .filter_map(|k| res.frame(k).map(|r| (k.to_string(), r)))
                .collect(),
            font: textscroll::font_key(form, &textscroll::MESSAGE).and_then(|k| res.font(&k)),
            notices,
            rules: Rules::default(),
            no_manual: false,
            room_pass: String::new(),
            pass_dirty: false,
            rules_for: RulesFor::Create,
            rules_back: Page::Maps,
            rules_undo: (Rules::default(), false, String::new(), false),
            gen_edit: GenOpts::room(),
            gen_seed: String::new(),
            pic_rev: 0,
            maps_note: String::new(),
            color_side: 1,
            color_hex: String::new(),
            replays: vec![],
            del_armed: None,
            replay_note: String::new(),
            mods: Mods::default(),
            mods_edit: vec![],
        };
        if let Some(e) = &s.set.read_error {
            s.notices.push(e.clone());
        }
        s.mods = s.mods_new();
        s.prepare(form);
        s.goto(form, res, Page::Home);
        s
    }

    /// Один раз: сложность спрятать, вкладки — обычными кнопками, столбец действий и надпись справа от картинки.
    fn prepare(&mut self, form: &mut Form) {
        for n in ["Dif1", "Dif2", "Dif3"] {
            form.set_active(n, false);
        }
        for n in form.nodes.iter_mut() {
            if n.param("Text")
                .is_some_and(|t| t.trim().starts_with("FormLoadRobot.Dif"))
            {
                n.active = false;
            }
        }
        for k in 0..3 {
            if let Some(id) = form.find(&format!("ButGroup{k}")) {
                let n = &mut form.nodes[id];
                n.p.remove("Kind");
                n.btn.down = false;
                // Недоступная вкладка — та же картинка, серая подпись (своей картинки «недоступна» у вкладок нет).
                if let Some(img) = n.p.get("ImageNormal").cloned() {
                    n.p.entry("ImageDisable".into()).or_insert(img);
                }
                n.p.insert("CaptionColorDisable".into(), GREY.into());
            }
        }
        let Some(src) = form.find("ButGroup0") else {
            return;
        };
        let Some(parent) = form.nodes[src].parent else {
            return;
        };
        for k in 0..ACTS {
            let r = Rect::new(795, 112 + 29 * k as i32, 124, 25);
            let id = form.add_child(parent, Kind::Button, r, form.nodes[src].depth);
            let p = form.nodes[src].p.clone();
            let n = &mut form.nodes[id];
            n.p = p;
            n.p.remove("Pos");
            n.name = format!("MvAct{k}");
            n.p.insert("Name".into(), n.name.clone());
            self.act_nodes.push(id);
        }
        let info = form.add_child(parent, Kind::Label, Rect::new(790, 112, 140, 150), 7.0);
        let n = &mut form.nodes[info];
        n.name = "MvInfo".into();
        set(
            form,
            info,
            &[
                ("Font", "Font.2Normal"),
                ("TextColor", CYAN),
                ("AlignX", "Left"),
                ("AlignY", "Top"),
                ("WordWrap", "True"),
            ],
        );
        form.relayout();
    }

    /// Идёт бой (музыку меню — выключить).
    pub fn battle_running(&self) -> bool {
        self.battle.is_some()
    }

    /// Состояние для журнала шагов.
    pub fn state(&self) -> String {
        let l = self.lobby.as_ref();
        format!(
            "мультиплеер {:?}, строк {}, выбрана {:?}, лобби {}",
            self.page,
            self.rows.len(),
            self.sel,
            l.map_or("нет".into(), |l| format!(
                "{:?} комнат {} в комнате {} мест {} статус «{}»",
                l.mode,
                l.rooms.len(),
                l.in_room,
                l.state.slots.len(),
                l.status.lines().next().unwrap_or("")
            ))
        )
    }

    fn reset_kit_edit(&mut self) {
        self.kit_edit = self
            .kit_ok()
            .map_or_else(|| self.set.kit.clone(), |k| k.root.display().to_string());
    }

    fn change_kit(&mut self) {
        self.set.kit = self.kit_edit.trim().to_string();
        self.kit = open_kit(Path::new(&self.set.kit));
        self.mods = self.mods_new();
        self.mod_maps.clear();
        self.row_imgs.clear();
        // В другом комплекте та же карта по имени может иметь другую миниатюру.
        for (_, version) in self.row_tex.values_mut() {
            *version = u32::MAX;
        }
        self.pic_of.clear();
        self.reset_kit_edit();
    }

    fn kit_ok(&self) -> Option<&Kit> {
        self.kit.as_ref().ok()
    }

    fn save(&mut self) {
        if let Err(e) = self.set.save() {
            self.notices.push(e);
        }
    }

    // ------------------------------------------------------------------ страницы

    fn goto(&mut self, form: &mut Form, res: &Res, page: Page) {
        if !matches!(page, Page::Maps | Page::Rules) {
            self.rules_map = None;
        }
        self.last_click = None;
        self.page = page;
        self.sel = None;
        self.hover = None;
        self.scroll = 0;
        self.focus = match page {
            Page::Maps if self.map_for == MapFor::Create => Some(Field::Title),
            Page::Lobby => Some(Field::Chat),
            _ => None,
        };
        self.seen = (u32::MAX, u32::MAX, page);
        self.refresh(form, res);
    }

    /// Всё на форме — по состоянию страницы и лобби.
    fn refresh(&mut self, form: &mut Form, res: &Res) {
        if self.page == Page::Home && self.focus != Some(Field::Kit) {
            self.reset_kit_edit();
        }
        let rows = self.build_rows(res);
        let keep = self
            .sel
            .and_then(|i| self.rows.get(i))
            .map(|r| r.act.clone());
        let previous = self.sel;
        self.rows = rows;
        let keep = keep.or_else(|| {
            self.rules_map
                .as_ref()
                .filter(|(tab, _)| self.page == Page::Maps && self.map_tab == *tab)
                .map(|(_, a)| a.clone())
        });
        self.sel = keep
            .as_ref()
            .and_then(|a| self.rows.iter().position(|r| &r.act == a && r.enabled));
        if self.page == Page::Maps && self.sel.is_none() && self.rules_map.is_some() {
            self.maps_note = "Выбранной карты больше нет. Выберите другую карту.".into();
        } else if self.sel.is_none() {
            self.sel = match self.page {
                Page::Rooms | Page::Maps | Page::Rules | Page::GenSet => {
                    self.rows.iter().position(|r| r.enabled)
                }
                Page::Replays | Page::Mods | Page::RoomMods | Page::Move => {
                    self.rows.iter().position(|r| r.enabled)
                }
                Page::Colors => {
                    let now = self.side_color_now();
                    self.rows.iter().position(|r| r.act == Act::Color(now))
                }
                Page::Home => self.rows.iter().position(|r| r.act == Act::Server),
                Page::Lan => self.rows.iter().position(|r| r.act == Act::LanHost),
                Page::Lobby => self.lobby.as_ref().and_then(|l| l.my_slot),
            };
        }
        if self.page == Page::Maps && self.sel.is_some() && self.rules_map.take().is_some() {
            self.maps_note.clear();
        }
        if self.page == Page::Maps
            && let Some(Act::Map(f)) = self
                .sel
                .and_then(|i| self.rows.get(i))
                .map(|r| r.act.clone())
        {
            self.set.map = f;
        }
        if let Some(i) = self.sel.filter(|&i| i < self.rows.len())
            && (previous != Some(i) || keep.as_ref() != Some(&self.rows[i].act))
        {
            let top = ROW_STEP * i as i32;
            self.scroll = self.scroll.clamp(top + ROW_H - LIST_H, top);
        }
        self.scroll = self.scroll.clamp(0, self.max_scroll());
        self.draw_rows(form);
        self.row_images(res);
        self.buttons(form, res);
        self.texts(form, res);
        self.picture_for(res);
        form.relayout();
    }

    /// Миниатюры библиотеки и файлы карт на диске: картинки строк и карты справа — заново, когда меняются.
    fn pics_rev(&self) -> u32 {
        self.lobby
            .as_ref()
            .map_or(0, |l| l.disk_rev.wrapping_add(l.modlib.thumbs_rev << 16))
    }

    /// Картинки строк с миниатюрой: рамка и картинка карты; без картинки — пустая рамка, до новой миниатюры или файла.
    fn row_images(&mut self, res: &Res) {
        if self.row_pics.is_empty() {
            return;
        }
        if self.row_frame.is_none() {
            self.row_frame = Some(
                res.rgba("Bm.FormLoadRobot.2BG")
                    .and_then(|bg| row_frame(&bg)),
            );
        }
        let rev = self.pics_rev();
        let keys: BTreeSet<String> = self.row_pics.iter().map(|(_, k)| k.clone()).collect();
        for k in keys {
            let old = self.row_imgs.get(&k);
            if old.is_some_and(|e| e.full || e.rev == rev) {
                continue;
            }
            let ver = old.map_or(0, |e| e.ver + 1);
            let thumb = self.map_thumb(res, &k);
            let img = match self.atlas.thumb_frame(State::Normal) {
                Some((f, hole)) => framed(&f, hole, thumb.as_ref()),
                None => row_pic(
                    self.row_frame.as_ref().and_then(Option::as_ref),
                    thumb.as_ref(),
                ),
            };
            self.row_imgs.insert(
                k,
                RowImg {
                    img,
                    full: thumb.is_some(),
                    rev,
                    ver,
                },
            );
        }
    }

    /// Картинка карты 145×145 (`MapThumb`): карты библиотеки — её миниатюра; из комплекта (картинка рядом, своя картинка
    /// пака, рисунок рельефа); карты игры; карты мода на диске и скачанной карты библиотеки — по их файлу.
    fn map_thumb(&self, res: &Res, file: &str) -> Option<Rgba> {
        let root = self.kit_ok().map(|k| k.root.clone());
        let mods = self.mods_cat();
        let lib = self
            .lobby
            .as_ref()
            .filter(|l| l.mode == Mode::Server)
            .and_then(|l| l.modlib.lib_map(file));
        let from_file = |p: Option<PathBuf>| {
            p.and_then(|p| std::fs::read(p).ok())
                .and_then(|d| kit::thumb_of_map(&d))
        };
        if let (Some(e), Some(r)) = (lib, &root)
            && let Some(t) = maplib::thumb_image(r, e)
                .or_else(|| from_file(maplib::map_local(r, mods, &e.path, &e.name)))
        {
            return Some(t);
        }
        root.as_ref()
            .and_then(|r| kit::thumb(r, file))
            .or_else(|| load_picture(res, file))
            .or_else(|| {
                let known = self
                    .mod_maps
                    .iter()
                    .find(|m| m.info.file.eq_ignore_ascii_case(file))
                    .map(|m| m.path.clone());
                from_file(known.or_else(|| {
                    maplib::mod_of_local_map(mods, file).map(|m| {
                        mods.root
                            .join("Mods")
                            .join(m)
                            .join("DATA")
                            .join("Maps")
                            .join(file)
                    })
                }))
            })
    }

    /// Карты вкладки «СООБЩЕСТВО» (`CommunityMapList`): библиотека сервера в его комнатах, карты модов на диске везде;
    /// по названию. Стороны карты библиотеки — по слову сервера (места комнаты при выборе — из скачанного файла).
    fn community(&self) -> Vec<Community> {
        let mods = self.mods_cat();
        let mut seen = BTreeSet::new();
        let mut v = vec![];
        if let Some(l) = self.lobby.as_ref().filter(|l| l.mode == Mode::Server) {
            for e in l.modlib.lib_maps() {
                seen.insert(e.name.to_lowercase());
                v.push(Community {
                    info: MapInfo {
                        file: e.name.clone(),
                        title: e.title.clone(),
                        group: kit::GROUP_CLOUD,
                        length: -1,
                        sides: e.sides.clone(),
                        lua: e.lua,
                    },
                    here: maplib::map_local(&mods.root, mods, &e.path, &e.name)
                        .is_some_and(|p| p.is_file()),
                    mod_name: e.mod_name().unwrap_or_default(),
                    lib: Some(e.clone()),
                });
            }
        }
        for m in &self.mod_maps {
            if seen.insert(m.info.file.to_lowercase()) {
                v.push(Community {
                    info: m.info.clone(),
                    lib: None,
                    here: true,
                    mod_name: m.mod_name.clone(),
                });
            }
        }
        v.sort_by_cached_key(|c| c.info.title.to_lowercase());
        v
    }

    /// Описание карты сообщества: стороны, откуда она и скачана ли (`CloudMeta`), что выбор включит её мод, скрипт.
    fn community_text(&mut self, c: &Community, sides: &str) -> String {
        let hi = |v: &str| format!("<color={BLUE}>{}</color>", plain(v));
        let mut m = format!("\nКарта: {}\n", hi(&c.info.title));
        if c.info.sides.is_empty() {
            m.push_str("Стороны: станут известны после загрузки\n");
        } else {
            m.push_str(&format!("Сторон: {} ({sides})\n", c.info.sides.len()));
        }
        match &c.lib {
            Some(e) => {
                let (have, art) = self.lobby.as_mut().map_or((false, false), |l| {
                    (l.modlib.lib_have(&l.mods, e), l.modlib.art_listed(&e.art))
                });
                m.push_str(if e.art.is_empty() && c.mod_name.is_empty() {
                    "Карта с сервера"
                } else {
                    "Карта мода с сервера"
                });
                if have {
                    m.push_str(" (скачана)");
                } else {
                    m.push_str(&format!(
                        ", скачается при выборе: {:.1} МБ",
                        e.bytes as f64 / 1_048_576.0
                    ));
                }
                if !e.art.is_empty() && !art {
                    m.push_str(" и недостающий арт мода");
                }
                m.push_str(".\nИгроки комнаты скачают её с сервера.\n");
            }
            None => m.push_str(&format!(
                "Карта мода «{}» с вашего диска, файл {}.\nИгрокам комнаты нужен этот мод: его раздаст сервер или \
                 хозяин LAN.\n",
                plain(&self.mods_cat().title(&c.mod_name)),
                plain(&c.info.file)
            )),
        }
        if !c.mod_name.is_empty() && !self.mod_on(&c.mod_name) {
            m.push_str(&format!(
                "\nЭта карта — из мода «{}». Выбор включит мод в настройках; его получат все игроки комнаты.\n",
                plain(&self.mods_cat().title(&c.mod_name))
            ));
        }
        if c.info.lua {
            m.push_str("Эта карта содержит Lua-скрипты, которые могут значительно менять игровые механики.\n");
        }
        m
    }

    /// Мод включён: в наборе боя или среди скинов (`ModOn`).
    fn mod_on(&self, name: &str) -> bool {
        let m = self.mods_cat();
        m.battle()
            .iter()
            .chain(m.skins().iter())
            .any(|x| x.eq_ignore_ascii_case(name))
    }

    /// Выбрана карта сообщества (`AcceptMapPick` → `CloudPick`): её мод — в настройки (согласие игрока — в описании
    /// карты над кнопкой), карта библиотеки — сперва скачать (места комнаты — из её файла); готово — комната.
    fn community_activate(&mut self, form: &mut Form, res: &Res, file: &str) -> Option<Out> {
        let Some(c) = self
            .community()
            .into_iter()
            .find(|c| c.info.file.eq_ignore_ascii_case(file))
        else {
            self.maps_note = "Этой карты больше нет.".into();
            self.refresh(form, res);
            return None;
        };
        if !c.mod_name.is_empty() && !self.mod_on(&c.mod_name) {
            let mut picks = Mods::picks_from(&self.set.mods);
            if !picks.iter().any(|x| x.eq_ignore_ascii_case(&c.mod_name)) {
                picks.push(c.mod_name.clone());
            }
            let picks = self.mods_cat().ordered(&picks);
            self.set.mods = picks.join(",");
            self.save();
            self.mods.picked = picks.clone();
            if let Some(l) = self.lobby.as_mut() {
                l.set_mod_picks(picks);
            }
        }
        let local = c.lib.is_none().then(|| c.info.clone());
        match self.map_for {
            MapFor::LanHost => {
                let Some(map) = local else {
                    self.maps_note =
                        "Карта библиотеки сервера играется только в комнате сервера.".into();
                    self.refresh(form, res);
                    return None;
                };
                let mods = self.mods_new();
                if let Some(why) = maplib::mods_problem(&mods, &c.mod_name) {
                    self.maps_note = format!("Карта «{}» не выбрана: {why}.", map.title);
                    self.refresh(form, res);
                    return None;
                }
                match Lobby::lan_host(&self.set.name, &self.stamp(), map) {
                    Ok(mut l) => {
                        self.kit_into(&mut l);
                        l.mods = mods;
                        l.hand_out_current();
                        l.host_rules(&self.rules, self.no_manual);
                        self.lobby = Some(l);
                        self.goto(form, res, Page::Lobby);
                    }
                    Err(e) => {
                        self.goto(form, res, Page::Lan);
                        return Some(Out::Notice(e));
                    }
                }
            }
            MapFor::Create | MapFor::Change => {
                let l = self.lobby.as_mut()?;
                match l.community_pick(&c.info.file, local, &c.mod_name) {
                    Err(e) => self.maps_note = e,
                    Ok(()) => {
                        self.pick_for = Some(self.map_for);
                        self.maps_note = l.status.clone();
                    }
                }
                if self.map_for == MapFor::Change && self.pick_for.is_some() {
                    self.goto(form, res, Page::Lobby);
                } else {
                    self.refresh(form, res);
                }
                self.pick_done(form, res);
            }
        }
        None
    }

    /// Выбор карты сообщества кончился: создать комнату или сменить карту; нет — почему.
    fn pick_done(&mut self, form: &mut Form, res: &Res) {
        let Some(r) = self.lobby.as_mut().and_then(|l| l.pick_done.take()) else {
            return;
        };
        let what = self.pick_for.take();
        match (r, what) {
            (Ok(map), Some(MapFor::Create)) if self.page == Page::Maps => {
                let t = self.title.clone();
                let pass = std::mem::take(&mut self.room_pass);
                if let Some(l) = self.lobby.as_mut() {
                    l.create(&t, &map, &pass, &self.rules, self.no_manual);
                }
                self.goto(form, res, Page::Rooms);
            }
            (Ok(map), Some(MapFor::Change)) => {
                if let Some(l) = self.lobby.as_mut() {
                    l.set_map(&map);
                }
            }
            (Err(e), Some(MapFor::Create)) if self.page == Page::Maps => {
                self.maps_note = e;
                self.refresh(form, res);
            }
            (Err(e), _) => {
                if let Some(l) = self.lobby.as_mut() {
                    l.status = e;
                    l.rev += 1;
                }
            }
            _ => {}
        }
    }

    fn lang(res: &Res, k: &str) -> String {
        build::lang(&res.cfg, k).unwrap_or_default()
    }

    fn build_rows(&self, res: &Res) -> Vec<Row> {
        let field = |f: Field, name: &str, v: &str, n: usize| {
            let mut r = Row::new(name, clip_left(v, n), Act::Field(f));
            if self.focus == Some(f) {
                r.right = format!("{}_", clip_left(v, n));
                r.color = YELLOW.into();
            }
            r
        };
        match self.page {
            Page::Home => {
                // Имя, сервер, моды и журналы — в главном меню: виджет игрока, «Настройки» →
                // «Мультиплеер», «Модификации»; справа у строки сервера — его адрес из настроек.
                let stamp = self.kit_ok().map_or("-".to_string(), |k| k.stamp.clone());
                let mut v = vec![
                    field(Field::Kit, "Папка MatrixNet", &self.kit_edit, 34),
                    Row::new("Сборка движка", stamp, Act::None),
                    Row::new(
                        "Играть на сервере",
                        clip_left(&self.server, 30),
                        Act::Server,
                    ),
                    Row::new("Играть по локальной сети", "LAN", Act::Lan),
                    Row::new("Реплеи", "записи боёв", Act::Replays),
                ];
                v[1].enabled = false;
                let ok = self.kit_ok().is_some();
                for r in &mut v[2..] {
                    r.enabled = ok;
                }
                v
            }
            Page::Lan => vec![
                Row::new("Создать игру", "вы — хозяин", Act::LanHost),
                field(Field::LanIp, "Адрес хоста", &self.set.lan_ip, 30),
                Row::new("Присоединиться", "к адресу хоста", Act::LanJoin),
            ],
            Page::Rooms => {
                let Some(l) = &self.lobby else {
                    return vec![];
                };
                let (exe, eng) = (l.stamp.as_str(), l.stamp.as_str());
                l.rooms
                    .iter()
                    .map(|r| {
                        let fits = r.build_fits(exe, eng);
                        let mut t = r.title.clone();
                        if !fits {
                            t = format!(
                                "{t} [сборка {}]",
                                if r.exe.is_empty() { &r.build } else { &r.exe }
                            );
                        }
                        let st = if r.in_battle() {
                            "идёт бой".to_string()
                        } else if r.max > 0 && r.humans >= r.max {
                            "мест нет".to_string()
                        } else {
                            format!("{}/{}", r.humans, r.max)
                        };
                        let mut row = Row::new(clip_right(&t, 36), st, Act::Room(r.id));
                        if !fits || !r.mods.is_empty() {
                            row.color = GREY.into();
                        }
                        // Картинка карты комнаты в её строке (`RoomThumb`).
                        row.pic = (!r.map_file.is_empty()).then(|| r.map_file.clone());
                        // Значки справа налево: пароль, нужны моды, другая сборка, идёт бой (можно смотреть).
                        if r.locked {
                            row.tail.push(Deco::Icon("Lock", T_CYAN));
                        }
                        if !r.mods.is_empty() {
                            row.tail.push(Deco::Icon("Wrench", T_AMBER));
                        }
                        if !fits {
                            row.tail.push(Deco::Icon("Warning", T_AMBER));
                        }
                        if r.in_battle() {
                            row.tail.push(Deco::Icon("Eye", T_CYAN));
                        }
                        row
                    })
                    .chain(self.logs_row())
                    .collect()
            }
            Page::Maps if self.map_tab == kit::GROUP_CLOUD => self
                .community()
                .into_iter()
                .map(|c| {
                    let sides = if c.info.sides.is_empty() {
                        "стороны после загрузки".to_string()
                    } else {
                        format!("{} ст.", c.info.sides.len())
                    };
                    let what = match (&c.lib, c.here) {
                        (Some(e), false) => format!("{:.1} МБ", e.bytes as f64 / 1_048_576.0),
                        (Some(_), true) => "скачана".to_string(),
                        (None, _) => "мод".to_string(),
                    };
                    let lua = if c.info.lua { ", Lua" } else { "" };
                    let mut r = Row::new(
                        clip_right(&c.info.title, 30),
                        format!("{sides} · {what}{lua}"),
                        Act::Community(c.info.file.clone()),
                    );
                    r.pic = Some(c.info.file);
                    match (&c.lib, c.here) {
                        (Some(_), false) => r.tail.push(Deco::Icon("Download", T_CYAN)),
                        (Some(_), true) => r.tail.push(Deco::Icon("Tick", T_GREEN)),
                        _ => {}
                    }
                    r
                })
                .collect(),
            Page::Maps => {
                let Some(k) = self.kit_ok() else {
                    return vec![];
                };
                k.maps
                    .iter()
                    .filter(|m| m.group == self.map_tab)
                    .map(|m| {
                        let len = if m.group == kit::GROUP_CUSTOM {
                            if m.lua {
                                "своя, Lua".to_string()
                            } else {
                                "своя".to_string()
                            }
                        } else {
                            Self::lang(res, &format!("FormLoadRobot.Length{}", m.length))
                        };
                        Row::new(
                            m.title.clone(),
                            format!("{} ст. · {len}", m.sides.len()),
                            Act::Map(m.file.clone()),
                        )
                    })
                    .collect()
            }
            Page::Rules => self.rule_rows(),
            Page::GenSet => self.gen_rows(),
            Page::Colors => self.color_rows(),
            Page::Move => self.move_rows(),
            Page::Mods => self.mod_rows(),
            Page::RoomMods => self
                .lobby
                .as_ref()
                .map(|l| l.mods_ask_rows())
                .unwrap_or_default()
                .into_iter()
                .map(|(t, say)| {
                    // Значок по слову строки (`Lobby::mods_ask_rows`): есть у игрока — галка, скачать с сервера или
                    // взять у хозяина — стрелка, иначе — предупреждение.
                    let icon = if say.starts_with("есть") {
                        Deco::Icon("Tick", T_GREEN)
                    } else if say.starts_with("скачать") || say.starts_with("взять") {
                        Deco::Icon("Download", T_CYAN)
                    } else {
                        Deco::Icon("Warning", T_AMBER)
                    };
                    let mut r = Row::new(clip_right(&t, 26), say, Act::None);
                    r.color = CYAN.into();
                    r.lead = Some(icon);
                    r
                })
                .collect(),
            Page::Replays => self
                .replays
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let mut right =
                        crate::screens::save_load::file_date_local("dd.mm.yyyy hh:nn", r.when);
                    if r.ticks > 0 {
                        right.push_str(&format!(" · {}", replays::fmt_dur(r.ticks)));
                    }
                    Row::new(clip_right(&r.map_title, 24), right, Act::Replay(i))
                })
                .collect(),
            Page::Lobby => {
                let Some(l) = &self.lobby else {
                    return vec![];
                };
                l.state
                    .slots
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let c = l
                            .state
                            .colors
                            .get(s.side as usize)
                            .copied()
                            .unwrap_or(s.side);
                        let rgb = wire::color_text_rgb(c);
                        let side = usize::try_from(c)
                            .ok()
                            .and_then(|c| wire::SIDE_NAMES.get(c))
                            .map_or_else(|| format!("Сторона {}", s.side), |n| n.to_string());
                        let who = match s.kind {
                            'A' => "ИИ".to_string(),
                            'O' => "Открыто".to_string(),
                            'C' => "Закрыто".to_string(),
                            _ if Some(i) == l.my_slot => format!("{} (вы)", s.name),
                            _ => s.name.clone(),
                        };
                        let team = if s.team == 0 {
                            "без команды".to_string()
                        } else {
                            format!("команда {}", s.team)
                        };
                        // Хозяин — корона (хозяин LAN; на сервере видно только своё хозяйство), ИИ — голова
                        // робота; готовность человека — галка, не готов — серая.
                        let crown = s.kind == 'H'
                            || (l.mode == Mode::Server && l.owner && Some(i) == l.my_slot);
                        let mid_icon = if crown {
                            Some(Deco::Icon("Crown", T_AMBER))
                        } else if s.kind == 'A' {
                            Some(Deco::Icon("Robot", T_CYAN))
                        } else {
                            None
                        };
                        let tail = if s.human() {
                            vec![Deco::Icon("Tick", if s.ready { T_GREEN } else { T_GREY })]
                        } else {
                            vec![]
                        };
                        Row {
                            left: side,
                            mid: clip_right(&who, 22),
                            right: team,
                            color: format!("{},{},{}", rgb[0], rgb[1], rgb[2]),
                            act: Act::Seat(i),
                            enabled: true,
                            pic: None,
                            lead: None,
                            mid_icon,
                            tail,
                            face: (s.human() && l.avatars.contains_key(&s.name))
                                .then(|| s.name.clone()),
                        }
                    })
                    .chain(self.gen_row())
                    .chain(self.room_mods_row())
                    .chain(self.logs_row())
                    .collect()
            }
        }
    }

    /// Строка лобби «Моды боя»: набор комнаты (у хозяина — свой) названиями; не тот, что у игрока, — жёлтым.
    fn room_mods_row(&self) -> Option<Row> {
        let l = self.lobby.as_ref()?;
        let titles: Vec<String> = l
            .room_mods_shown()
            .iter()
            .map(|n| l.mods.title(n))
            .collect();
        let mut r = Row::new(
            "Моды",
            if titles.is_empty() {
                "нет".to_string()
            } else {
                clip_right(&titles.join(", "), 34)
            },
            Act::RoomMods,
        );
        r.mid = "боя".into();
        r.color = if l.mods_waiting {
            YELLOW.into()
        } else {
            CYAN.into()
        };
        // Моды в пути: процент вместо названий.
        if let Some((got, total, _)) = l.modlib.progress().filter(|p| p.1 > 0) {
            r.right = "загрузка".into();
            r.tail.push(Deco::Bar(
                BAR_W,
                (got * 100 / total).clamp(0, 100) as u8,
                false,
            ));
        }
        Some(r)
    }

    /// Каталог модов страницы: лобби — его (там и моды сервера), иначе свой.
    fn mods_cat(&self) -> &Mods {
        self.lobby.as_ref().map_or(&self.mods, |l| &l.mods)
    }

    /// Моды комплекта с выбором из настроек.
    fn mods_new(&self) -> Mods {
        match self.kit_ok() {
            Some(k) => Mods::open(&k.root, &self.set.mods),
            None => Mods::default(),
        }
    }

    /// Набор боя комнаты правит хозяин до боя (гость видит набор комнаты).
    fn mods_edit_ok(&self) -> bool {
        self.lobby.as_ref().is_some_and(|l| l.boss() && !l.started)
    }

    /// Строки страницы набора боя комнаты: флажок (включён ли) или, мода нет на диске, стрелка загрузки; название;
    /// справа — метка «бой», у мода в пути — полоса хода; мод только в библиотеке сервера — серый.
    fn mod_rows(&self) -> Vec<Row> {
        let m = self.mods_cat();
        m.names(true)
            .into_iter()
            .map(|n| {
                let e = m.entry(&n).cloned().unwrap_or_default();
                let on = self.mods_edit.iter().any(|x| x.eq_ignore_ascii_case(&n));
                let busy = self.lobby.as_ref().is_some_and(|l| l.modlib.busy(&n));
                let prog = self
                    .lobby
                    .as_ref()
                    .and_then(|l| l.modlib.progress())
                    .filter(|p| busy && p.1 > 0);
                let mut r = Row::new(
                    clip_right(&e.card.title, 30),
                    if !e.local && busy && prog.is_none() {
                        "скачивается...".to_string()
                    } else if e.partial && !busy {
                        "ДОКАЧАТЬ".to_string()
                    } else if !e.local && !busy {
                        format!("СКАЧАТЬ · {}", mods::size_words(e.lib_bytes))
                    } else {
                        String::new()
                    },
                    Act::Mod(n),
                );
                r.lead = Some(if e.local {
                    Deco::Check(on)
                } else {
                    Deco::Icon("Download", T_CYAN)
                });
                r.tail.push(Deco::Tag(e.skin(), TAG_W));
                if let Some((got, total, _)) = prog {
                    r.tail.push(Deco::Bar(
                        BAR_W,
                        (got * 100 / total).clamp(0, 100) as u8,
                        false,
                    ));
                }
                if on && e.local {
                    r.color = YELLOW.into();
                }
                // Мод только на сервере — серый (качается из «Модификаций» главного меню или окном «МОДЫ КОМНАТЫ»).
                r.enabled = e.local;
                if !e.local {
                    r.color = GREY.into();
                }
                r
            })
            .collect()
    }

    /// На страницу набора боя комнаты (из лобби).
    fn open_mods(&mut self, form: &mut Form, res: &Res) {
        self.mods_edit = self
            .lobby
            .as_ref()
            .map(|l| l.room_mods_shown())
            .unwrap_or_default();
        self.sel = None;
        self.scroll = 0;
        self.goto(form, res, Page::Mods);
    }

    /// «ГОТОВО» страницы набора боя комнаты: выбор — в настройки и лобби; меняются только моды боя, скины остаются
    /// (`RoomModsDialog`).
    fn apply_mods(&mut self, form: &mut Form, res: &Res) {
        if !self.mods_edit_ok() {
            return;
        }
        let m = self.mods_cat();
        let mut picks: Vec<String> = Mods::picks_from(&self.set.mods)
            .into_iter()
            .filter(|x| !m.entry(x).is_some_and(|e| (e.local || e.lib) && !e.skin()))
            .collect();
        for n in &self.mods_edit {
            if !picks.iter().any(|x| x.eq_ignore_ascii_case(n)) {
                picks.push(n.clone());
            }
        }
        let picks = m.ordered(&picks);
        self.set.mods = picks.join(",");
        self.save();
        self.mods.picked = picks.clone();
        let back = if let Some(l) = self.lobby.as_mut() {
            l.set_mod_picks(picks);
            if l.in_room || l.mode != Mode::Server {
                Page::Lobby
            } else {
                Page::Home
            }
        } else {
            Page::Home
        };
        self.goto(form, res, back);
    }

    /// Строка лобби «Случайная карта» (`RefreshGenRow`): у того, кто может её включить, и у всех, когда она включена или
    /// файл карты в пути; справа — состояние или ход (загрузка, выгрузка своей карты, генерация).
    fn gen_row(&self) -> Option<Row> {
        let l = self.lobby.as_ref()?;
        let state = Self::map_progress(l).unwrap_or_else(|| {
            if l.gen_on() {
                "включена".into()
            } else {
                "выключена".into()
            }
        });
        if !(l.can_gen() || l.gen_on() || Self::map_progress(l).is_some()) {
            return None;
        }
        // Ход с долей — полосой справа, этап словами в середине.
        let bar = Self::map_bar(l).and_then(|(w, p)| p.map(|p| (w, p)));
        Some(Row {
            left: "Карта".into(),
            mid: bar
                .as_ref()
                .map_or_else(|| "случайная".into(), |(w, _)| clip_right(w, 22)),
            right: if bar.is_some() {
                String::new()
            } else {
                clip_right(&state, 34)
            },
            color: CYAN.into(),
            act: Act::GenMap,
            enabled: true,
            pic: None,
            lead: None,
            mid_icon: None,
            face: None,
            tail: bar
                .map(|(_, p)| Deco::Bar(BAR_W, p.clamp(0, 100) as u8, false))
                .into_iter()
                .collect(),
        })
    }

    /// Ход файла карты для строки: этап словами и доля в процентах (выгрузка дошла до проверки сервером — без доли).
    fn map_bar(l: &Lobby) -> Option<(String, Option<i32>)> {
        if let Some(p) = l.rx_pct() {
            return Some(("загрузка карты".into(), Some(p)));
        }
        if let Some(p) = l.cm_up_pct() {
            return Some(if p >= 100 {
                ("Сервер проверяет карту...".into(), None)
            } else {
                ("выгрузка карты".into(), Some(p))
            });
        }
        l.gen_busy().then(|| {
            (
                format!("генерация: {}", l.gen_prog.stage_name()),
                Some(l.gen_prog.pct),
            )
        })
    }

    /// Ход файла карты комнаты словами: загрузка, выгрузка своей карты на сервер, генерация; ничего — `None`.
    fn map_progress(l: &Lobby) -> Option<String> {
        if let Some(p) = l.rx_pct() {
            return Some(format!("Загрузка карты — {p}%"));
        }
        if let Some(t) = l.cm_up_text() {
            return Some(t);
        }
        l.gen_busy().then(|| l.gen_prog.text())
    }

    /// Строки настроек генерации: значение справа, не умолчание — жёлтым; номер карты — поле.
    fn gen_rows(&self) -> Vec<Row> {
        let g = &self.gen_edit;
        let row = |left: &str, right: &str, changed: bool, k: GenRow| {
            let mut x = Row::new(left, right, Act::Gen(k));
            if changed {
                x.color = YELLOW.into();
            }
            x
        };
        let mut v = vec![
            row(
                "Ландшафт",
                mapgen::LAND_NAMES[g.land_index()],
                g.land_index() > 0,
                GenRow::Land,
            ),
            row(
                "База посередине",
                mapgen::CENTER_NAMES[g.center_index()],
                g.center_index() > 0,
                GenRow::Center,
            ),
            row(
                "Размер",
                mapgen::SIZE_NAMES[g.size_index()],
                g.size_index() > 0,
                GenRow::Size,
            ),
            row(
                "Нейтральные заводы",
                mapgen::FAC_NAMES[g.fac_index()],
                g.fac_index() > 0,
                GenRow::Fac,
            ),
            row(
                "После боя",
                mapgen::KEEP_NAMES[usize::from(g.keep)],
                !g.keep,
                GenRow::Keep,
            ),
            row(
                "Баз игроков",
                mapgen::BASES_NAMES[g.bases_index()],
                g.bases_index() > 0,
                GenRow::Bases,
            ),
        ];
        let mut seed = Row::new(
            "Номер карты",
            if self.gen_seed.is_empty() {
                "новый".to_string()
            } else {
                self.gen_seed.clone()
            },
            Act::Field(Field::GenSeed),
        );
        if self.focus == Some(Field::GenSeed) {
            seed.right = format!("{}_", self.gen_seed);
            seed.color = YELLOW.into();
        }
        v.push(seed);
        v
    }

    /// Цвет, который сейчас носит сторона страницы цвета.
    fn side_color_now(&self) -> i32 {
        self.lobby
            .as_ref()
            .and_then(|l| {
                l.state
                    .colors
                    .get(usize::try_from(self.color_side).ok()?)
                    .copied()
            })
            .unwrap_or(self.color_side)
    }

    /// Строки страницы цвета: двадцать цветов палитры (их цветом; носит другая сторона — её номер справа) и свой цвет.
    fn color_rows(&self) -> Vec<Row> {
        let colors = self
            .lobby
            .as_ref()
            .map_or_else(wire::default_colors, |l| l.state.colors);
        let now = self.side_color_now();
        let mut v: Vec<Row> = (1..=wire::PALETTE as i32)
            .map(|c| {
                let rgb = wire::color_text_rgb(c);
                let other = (1..=wire::MAX_SIDES)
                    .find(|&i| i as i32 != self.color_side && colors[i] == c)
                    .map(|i| format!("у стороны {i}"));
                let right = if c == now {
                    String::new()
                } else {
                    other.unwrap_or_default()
                };
                let mut r = Row::new(wire::color_name(c), right, Act::Color(c));
                r.color = format!("{},{},{}", rgb[0], rgb[1], rgb[2]);
                // Образец цвета; выбранный — галка справа (и нажатая рамка выбранной строки).
                r.lead = Some(Deco::Swatch(wire::color_rgb(c)));
                if c == now {
                    r.tail.push(Deco::Icon("Tick", T_CYAN));
                }
                r
            })
            .collect();
        let mut own = Row::new(
            "Свой цвет (RRGGBB)",
            if self.color_hex.is_empty() && now >= wire::ANY_COLOR {
                format!("{:06X}", now - wire::ANY_COLOR)
            } else {
                self.color_hex.clone()
            },
            Act::Field(Field::Rgb),
        );
        if let Some(c) = wire::any_color(&self.color_hex) {
            let rgb = wire::color_text_rgb(c);
            own.color = format!("{},{},{}", rgb[0], rgb[1], rgb[2]);
        }
        if let Some(c) =
            wire::any_color(&self.color_hex).or((now >= wire::ANY_COLOR).then_some(now))
        {
            own.lead = Some(Deco::Swatch(wire::color_rgb(c)));
        }
        if self.focus == Some(Field::Rgb) {
            own.right = format!("{}_", self.color_hex);
            own.color = YELLOW.into();
        }
        v.push(own);
        v
    }

    /// На страницу реплеев: записи заново из папок (своей, лаунчера, корня комплекта).
    fn open_replays(&mut self, form: &mut Form, res: &Res) {
        self.reload_replays();
        self.replay_note.clear();
        self.sel = None;
        self.scroll = 0;
        self.goto(form, res, Page::Replays);
    }

    fn reload_replays(&mut self) {
        self.del_armed = None;
        self.replays = match self.kit_ok() {
            Some(k) => replays::list(
                &replays::dirs(engine::out_dir().map(|d| d.join("replays")), &k.root),
                &k.maps,
            ),
            None => vec![],
        };
    }

    /// Выбранная запись страницы реплеев.
    fn sel_replay(&self) -> Option<&replays::ReplayInfo> {
        match self.sel_act() {
            Act::Replay(i) => self.replays.get(i),
            _ => None,
        }
    }

    /// «СМОТРЕТЬ»: движок с ключами записи (`WatchReplay`); окно движка ещё открыто — весть.
    fn watch_replay(&mut self) {
        let Some(r) = self.sel_replay().cloned() else {
            return;
        };
        if self.battle.is_some() {
            self.replay_note = "Игра ещё открыта — закройте её окно.".into();
            return;
        }
        let Some(k) = self.kit_ok() else {
            return;
        };
        let (exe, root) = (k.exe.clone(), k.root.clone());
        let out = engine::out_dir().unwrap_or_else(|| root.join("FightsLab").join("out"));
        let skins = self.mods_new().engine_args(true);
        let r = replays::watch_args(&r, &out).and_then(|mut a| {
            a.extend(skins);
            engine::launch(&exe, &root, a)
        });
        match r {
            Ok(b) => {
                self.battle = Some(b);
                self.replay_note = "Запись идёт в окне MatrixGame.".into();
            }
            Err(e) => self.replay_note = e,
        }
    }

    /// «УДАЛИТЬ»: первое нажатие спрашивает, второе по той же записи — удаляет файл (`DeleteReplay`).
    fn delete_replay(&mut self) {
        let Some(p) = self.sel_replay().map(|r| r.path.clone()) else {
            return;
        };
        if self.del_armed.as_ref() != Some(&p) {
            self.replay_note = format!(
                "Удалить запись «{}»? Нажмите «ТОЧНО УДАЛИТЬ?» ещё раз.",
                p.file_name().unwrap_or_default().to_string_lossy()
            );
            self.del_armed = Some(p);
            return;
        }
        self.replay_note = match std::fs::remove_file(&p) {
            Ok(()) => format!(
                "Запись «{}» удалена.",
                p.file_name().unwrap_or_default().to_string_lossy()
            ),
            Err(e) => format!("Не удалось удалить: {e}"),
        };
        self.reload_replays();
    }

    /// На страницу цвета стороны `side`.
    fn open_colors(&mut self, form: &mut Form, res: &Res, side: i32) {
        self.color_side = side;
        self.color_hex.clear();
        self.focus = None;
        self.goto(form, res, Page::Colors);
    }

    /// Строки пересадки: место, его сторона её цветом, свободно или вместо ИИ.
    fn move_rows(&self) -> Vec<Row> {
        let Some(l) = &self.lobby else {
            return vec![];
        };
        let slots = &l.state.slots;
        l.move_targets(self.move_from)
            .into_iter()
            .map(|k| {
                let s = &slots[k];
                let n = slots.iter().filter(|x| x.side == s.side).count();
                let seat = slots[..k].iter().filter(|x| x.side == s.side).count() + 1;
                let left = if n > 1 {
                    format!("Сторона {}, место {seat}", s.side)
                } else {
                    format!("Сторона {}", s.side)
                };
                let mut r = Row::new(
                    left,
                    if s.kind == 'A' {
                        "вместо ИИ"
                    } else {
                        "свободно"
                    },
                    Act::MoveTo(k),
                );
                let c = usize::try_from(s.side)
                    .ok()
                    .and_then(|i| l.state.colors.get(i))
                    .copied()
                    .unwrap_or(0);
                let rgb = wire::color_text_rgb(c);
                r.color = format!("{},{},{}", rgb[0], rgb[1], rgb[2]);
                if s.kind == 'A' {
                    r.tail.push(Deco::Icon("Robot", T_CYAN));
                }
                r
            })
            .collect()
    }

    /// Пересадить игрока страницы на место `to` и назад в лобби.
    fn apply_move(&mut self, form: &mut Form, res: &Res, to: usize) {
        let from = self.move_from;
        if let Some(l) = self.lobby.as_mut() {
            l.move_seat(from, to);
        }
        self.goto(form, res, Page::Lobby);
    }

    /// Цвет `c` стороне страницы; удалось — назад в лобби, отказ — словами в лобби.
    fn apply_color(&mut self, form: &mut Form, res: &Res, c: i32) {
        self.focus = None;
        if let Some(l) = self.lobby.as_mut()
            && let Err(e) = l.pick_side_color(self.color_side, c)
        {
            l.status = e;
        }
        self.goto(form, res, Page::Lobby);
    }

    /// Щелчок по строке настроек генерации: следующее значение.
    fn cycle_gen(&mut self, k: GenRow) {
        let g = &mut self.gen_edit;
        let next = |list: &[&str], i: usize| list[(i + 1) % list.len()].to_string();
        match k {
            GenRow::Land => g.land = next(&mapgen::LANDS, g.land_index()),
            GenRow::Center => g.center = next(&mapgen::CENTERS, g.center_index()),
            GenRow::Size => g.size = next(&mapgen::SIZES, g.size_index()),
            GenRow::Fac => g.fac = next(&mapgen::FACS, g.fac_index()),
            GenRow::Keep => g.keep = !g.keep,
            GenRow::Bases => g.bases = next(&mapgen::BASES, g.bases_index()),
        }
    }

    /// Настройки генерации можно менять: хозяин LAN или хозяин комнаты, которая их берёт.
    fn gen_edit_ok(&self) -> bool {
        self.lobby.as_ref().is_some_and(|l| l.can_gen_set())
    }

    /// На страницу настроек генерации — с настройками комнаты.
    fn open_gen_set(&mut self, form: &mut Form, res: &Res) {
        let g = self.lobby.as_ref().map(|l| l.gen_set()).unwrap_or_default();
        self.gen_seed = if g.seed > 0 {
            g.seed.to_string()
        } else {
            String::new()
        };
        self.gen_edit = g;
        self.goto(form, res, Page::GenSet);
    }

    /// Пароль задаётся здесь: новая комната сервера или своя комната сервера у хозяина.
    fn pass_row(&self) -> bool {
        match self.rules_for {
            RulesFor::Create => true,
            RulesFor::LanHost => false,
            RulesFor::Room => self
                .lobby
                .as_ref()
                .is_some_and(|l| l.mode == Mode::Server && l.owner),
        }
    }

    /// Правила можно менять: новая комната — всегда, своя — хозяину до боя.
    fn rules_edit(&self) -> bool {
        match self.rules_for {
            RulesFor::Create | RulesFor::LanHost => true,
            RulesFor::Room => self.lobby.as_ref().is_some_and(|l| l.boss() && !l.started),
        }
    }

    /// Строки правил матча: значение справа, изменённое против умолчаний — жёлтым.
    fn rule_rows(&self) -> Vec<Row> {
        let r = &self.rules;
        let pct = |p: i32, base: &str| {
            if p == 100 {
                base.to_string()
            } else {
                format!("{p}%")
            }
        };
        let row = |left: &str, right: String, changed: bool, k: RuleRow| {
            let mut x = Row::new(left, right, Act::Rule(k));
            if changed {
                x.color = YELLOW.into();
            }
            x
        };
        let pick = |on: bool, a: &str, b: &str| if on { a } else { b }.to_string();
        let mut v = Vec::new();
        if self.pass_row() {
            let locked = self.rules_for == RulesFor::Room
                && self.lobby.as_ref().is_some_and(|l| l.state.locked);
            let shown = if self.pass_dirty || self.rules_for == RulesFor::Create {
                if self.room_pass.is_empty() {
                    "нет".to_string()
                } else {
                    "*".repeat(self.room_pass.chars().count())
                }
            } else if locked {
                "есть".to_string()
            } else {
                "нет".to_string()
            };
            let mut x = Row::new("Пароль комнаты", shown, Act::Field(Field::RoomPass));
            if self.focus == Some(Field::RoomPass) {
                x.right = format!("{}_", "*".repeat(self.room_pass.chars().count()));
                x.color = YELLOW.into();
            }
            v.push(x);
        }
        v.push(row(
            "Баланс деталей",
            pick(r.alt_balance, "Альтернативный", "Обычный"),
            r.alt_balance,
            RuleRow::Balance,
        ));
        v.push(row(
            "Ручное управление",
            pick(self.no_manual, "Запрещено", "Разрешено"),
            self.no_manual,
            RuleRow::Manual,
        ));
        v.push(row(
            "Здания вышедшего",
            pick(r.leave_kill, "Взрываются", "Нейтральны"),
            r.leave_kill,
            RuleRow::Leave,
        ));
        v.push(row(
            "Туман войны",
            pick(r.fog, "Есть", "Нет"),
            r.fog,
            RuleRow::Fog,
        ));
        v.push(row(
            "Стартовые ресурсы",
            pct(r.start_pct, "как на карте"),
            r.start_pct != 100,
            RuleRow::Start,
        ));
        v.push(row(
            "Доход заводов и баз",
            pct(r.income_pct, "обычный"),
            r.income_pct != 100,
            RuleRow::Income,
        ));
        for (i, name) in wire::PART_NAMES.iter().enumerate() {
            let ban = r.banned & wire::PART_BITS[i] != 0;
            v.push(row(
                &format!("Деталь: {name}"),
                pick(ban, "ЗАПРЕЩЕНА", "можно"),
                ban,
                RuleRow::Ban(i),
            ));
        }
        v
    }

    /// Щелчок по строке правил: следующее значение.
    fn cycle_rule(&mut self, k: RuleRow) {
        let r = &mut self.rules;
        let next = |list: &[i32], cur: i32| {
            let i = list.iter().position(|&p| p == cur).unwrap_or(0);
            list[(i + 1) % list.len()]
        };
        match k {
            RuleRow::Balance => r.alt_balance = !r.alt_balance,
            RuleRow::Manual => self.no_manual = !self.no_manual,
            RuleRow::Leave => r.leave_kill = !r.leave_kill,
            RuleRow::Fog => r.fog = !r.fog,
            RuleRow::Start => r.start_pct = next(&wire::START_CHOICES, r.start_pct),
            RuleRow::Income => r.income_pct = next(&wire::INCOME_CHOICES, r.income_pct),
            RuleRow::Ban(i) => r.banned ^= wire::PART_BITS[i],
        }
    }

    /// Правила словами (как скажет сервер) и запрет ручного управления.
    fn rules_words(r: &Rules, no_manual: bool) -> String {
        let mut s = r.say();
        if no_manual {
            s.push_str(", ручное управление запрещено");
        }
        s
    }

    fn cancel_create(&mut self) {
        if self.pick_for == Some(MapFor::Create) {
            self.pick_for = None;
            if let Some(l) = self.lobby.as_mut() {
                l.community_pick_cancel();
            }
        }
    }

    /// На страницу правил: для новой комнаты — текущие, для своей — из `STATE` комнаты.
    fn open_rules(&mut self, form: &mut Form, res: &Res, what: RulesFor, back: Page) {
        // Уход с карты отменяет создание: редактор ещё не подтвердил правила и пароль.
        self.cancel_create();
        if back == Page::Maps
            && let a @ (Act::Map(_) | Act::Community(_)) = self.sel_act()
        {
            self.rules_map = Some((self.map_tab, a));
        }
        if what == RulesFor::Room
            && let Some(l) = &self.lobby
        {
            self.rules = l.state.rules();
            self.no_manual = l.state.no_manual;
            self.room_pass.clear();
            self.pass_dirty = false;
        }
        self.rules_for = what;
        self.rules_back = back;
        self.rules_undo = (
            self.rules,
            self.no_manual,
            self.room_pass.clone(),
            self.pass_dirty,
        );
        self.goto(form, res, Page::Rules);
    }

    /// Со страницы правил — туда, откуда пришли (к списку карт — с выбранной картой).
    fn leave_rules(&mut self, form: &mut Form, res: &Res) {
        self.focus = None;
        if self.rules_back == Page::Maps {
            self.open_maps(form, res);
        } else {
            let to = self.rules_back;
            self.goto(form, res, to);
        }
    }

    fn draw_rows(&mut self, form: &mut Form) {
        form.clear_added("PanelSlot");
        self.row_nodes.clear();
        self.row_pics.clear();
        self.row_pics_dirty = true;
        self.deco_nodes.clear();
        self.av_nodes.clear();
        self.deco_rev = self.deco_rev.wrapping_add(1);
        let Some(slot) = form.find("PanelSlot") else {
            return;
        };
        for (n, r) in self.rows.clone().iter().enumerate() {
            let row = form.add_child(
                slot,
                Kind::Panel,
                Rect::new(0, ROW_STEP * n as i32, ROW_W, ROW_H),
                1.0,
            );
            let bg = form.add_child(row, Kind::Image, Rect::new(0, 0, ROW_W, ROW_H), 10.0);
            set(form, bg, &[("KindX", "Left"), ("KindY", "Top")]);
            let color = if r.enabled { r.color.as_str() } else { GREY };
            let text = if r.enabled { CYAN } else { GREY };
            let right_end = self.place_tail(form, row, n, &r.tail);
            if self.page == Page::Lobby {
                label(
                    form,
                    row,
                    &r.left,
                    Rect::new(14, 0, 110, ROW_H),
                    color,
                    "Left",
                );
                let mut mx = 125;
                if let Some(name) = &r.face {
                    let s = ROW_H - 8;
                    let id = form.add_child(
                        row,
                        Kind::GraphBuf,
                        Rect::new(mx, (ROW_H - s) / 2, s, s),
                        7.0,
                    );
                    self.av_nodes.push((id, name.clone()));
                    mx += s + 4;
                }
                if let Some(d) = &r.mid_icon
                    && let Some(w) = self.place(form, row, n, d, mx)
                {
                    mx += w + 4;
                }
                label(
                    form,
                    row,
                    &plain(&r.mid),
                    Rect::new(mx, 0, 325 - mx, ROW_H),
                    text,
                    "Left",
                );
                label(
                    form,
                    row,
                    &r.right,
                    Rect::new(300, 0, right_end - 300, ROW_H),
                    text,
                    "Right",
                );
            } else {
                let lc = if matches!(r.act, Act::Field(_) | Act::Room(_) | Act::Color(_)) {
                    color
                } else {
                    text
                };
                let mut x = match &r.pic {
                    Some(p) => {
                        let id = form.add_child(
                            row,
                            Kind::GraphBuf,
                            Rect::new(5, 1, ROW_PIC, ROW_PIC),
                            7.0,
                        );
                        self.row_pics.push((id, p.clone()));
                        ROW_TEXT_X
                    }
                    None => 14,
                };
                if let Some(d) = &r.lead {
                    let lx = if r.pic.is_some() { x } else { DECO_EDGE };
                    if let Some(w) = self.place(form, row, n, d, lx) {
                        x = lx + w + 8;
                    }
                }
                label(
                    form,
                    row,
                    &plain(&r.left),
                    Rect::new(x, 0, 314 - x, ROW_H),
                    lc,
                    "Left",
                );
                label(
                    form,
                    row,
                    &plain(&r.right),
                    Rect::new(190, 0, right_end - 190, ROW_H),
                    color,
                    "Right",
                );
            }
            self.row_nodes.push((row, bg));
        }
        self.restyle(form);
    }

    /// Деталь атласа в строке `n` от `x`, по середине высоты (метка — с надписью); нет её в атласе — ничего.
    /// Ширина детали.
    fn place(&mut self, form: &mut Form, row: NodeId, n: usize, d: &Deco, x: i32) -> Option<i32> {
        let (w, h) = self.atlas.deco_size(d)?;
        let (w, h) = (w as i32, h as i32);
        let r = Rect::new(x, (ROW_H - h) / 2, w, h);
        let depth = if matches!(d, Deco::Tag(..)) { 8.0 } else { 7.0 };
        let id = form.add_child(row, Kind::GraphBuf, r, depth);
        self.deco_nodes.push((id, n, d.clone()));
        if let Deco::Tag(look, _) = d {
            label(
                form,
                row,
                if *look { "ВИД" } else { "БОЙ" },
                r,
                TAG_TEXT,
                "Center",
            );
        }
        Some(w)
    }

    /// Детали конца строки — от правого края влево; левый край занятого (до него — правая надпись).
    fn place_tail(&mut self, form: &mut Form, row: NodeId, n: usize, tail: &[Deco]) -> i32 {
        let mut right = ROW_W - DECO_EDGE - 4;
        for d in tail {
            if let Some((w, _)) = self.atlas.deco_size(d) {
                let w = w as i32;
                self.place(form, row, n, d, right - w);
                right -= w + DECO_GAP;
            }
        }
        right
    }

    /// Деталь и её состояние по строке: выключенная строка — `Off` (значок — серым), рамка образца выбранной строки —
    /// `Down`, флажок и рамка под мышью — `Hover`.
    fn deco_look(&self, n: usize, d: Deco) -> (Deco, State) {
        let Some(r) = self.rows.get(n) else {
            return (d, State::Normal);
        };
        if !r.enabled {
            return match d {
                Deco::Icon(name, _) => (Deco::Icon(name, T_GREY), State::Normal),
                d => (d, State::Off),
            };
        }
        let st = match d {
            Deco::Swatch(_) if self.sel == Some(n) => State::Down,
            Deco::Check(_) | Deco::Swatch(_) if self.hover == Some(n) => State::Hover,
            _ => State::Normal,
        };
        (d, st)
    }

    /// Ход отправки журналов боёв: файлов папки принято и всего. Шлёт только соединение с сервером (список комнат,
    /// комната); журналы без лобби стоят.
    fn logs_progress(&self) -> Option<(u32, u32)> {
        self.lobby
            .as_ref()
            .filter(|l| l.mode == Mode::Server && l.connected)
            .and_then(|l| l.logs.progress())
    }

    /// Строка «Журналы боёв» с полосой, пока журналы уходят серверу (`LogsSend`; у лаунчера — полоса в окне).
    fn logs_row(&self) -> Option<Row> {
        let (done, all) = self.logs_progress()?;
        let mut r = if self.page == Page::Lobby {
            let mut r = Row::new("Журналы", String::new(), Act::None);
            r.mid = "боёв: отправка".into();
            r
        } else {
            Row::new("Журналы боёв", "отправка", Act::None)
        };
        r.tail
            .push(Deco::Bar(BAR_W, (done * 100 / all) as u8, false));
        Some(r)
    }

    fn restyle(&self, form: &mut Form) {
        for (n, &(row, bg)) in self.row_nodes.iter().enumerate() {
            let r = &self.rows[n];
            let focused = matches!(r.act, Act::Field(f) if self.focus == Some(f));
            let state = if !r.enabled {
                "Disabled"
            } else if self.sel == Some(n) || focused {
                "Active"
            } else if self.hover == Some(n) {
                "OnMouse"
            } else {
                "Normal"
            };
            form.nodes[bg]
                .p
                .insert("Image".into(), format!("GI,Bm.FormLoadRobot.2Slot{state}"));
            form.nodes[row].pos = (0, ROW_STEP * n as i32 - self.scroll);
        }
        if let Some(panel) = form.find("MainPanel") {
            let content = ROW_STEP * self.rows.len() as i32 - (ROW_STEP - ROW_H);
            let caps = &self.caps;
            textscroll::bar_styled(
                form,
                panel,
                BAR,
                (LIST_H, content, self.scroll),
                &|k| caps.get(k).copied(),
                "Battle",
                "2V1",
            );
        }
        form.relayout();
    }

    fn sel_act(&self) -> Act {
        self.sel
            .and_then(|i| self.rows.get(i))
            .map_or(Act::None, |r| r.act.clone())
    }

    /// Кнопки страницы: вкладки сверху, «Старт», «Отмена», столбец действий лобби.
    fn buttons(&mut self, form: &mut Form, res: &Res) {
        let caption_text = match self.page {
            Page::Home => "МУЛЬТИПЛЕЕР".to_string(),
            Page::Lan => "ЛОКАЛЬНАЯ СЕТЬ".to_string(),
            Page::Rooms => "КОМНАТЫ НА СЕРВЕРЕ".to_string(),
            Page::Maps => "ВЫБОР КАРТЫ".to_string(),
            Page::Rules if self.rules_edit() => "ПРАВИЛА МАТЧА".to_string(),
            Page::Rules => "ПРАВИЛА (ЗАДАЁТ ХОЗЯИН)".to_string(),
            Page::GenSet => "НАСТРОЙКИ ГЕНЕРАЦИИ".to_string(),
            Page::Colors => format!("ЦВЕТ СТОРОНЫ {}", self.color_side),
            Page::Move => "ПЕРЕСАДКА".to_string(),
            Page::Replays => "БОИ: РЕПЛЕИ".to_string(),
            Page::Mods => "МОДЫ БОЯ КОМНАТЫ".to_string(),
            Page::RoomMods => "МОДЫ КОМНАТЫ".to_string(),
            Page::Lobby => match self.lobby.as_ref().map(|l| l.mode) {
                Some(Mode::Server) => "КОМНАТА НА СЕРВЕРЕ".to_string(),
                Some(Mode::LanHost) => "LAN: ВЫ ХОЗЯИН".to_string(),
                _ => "LAN: ЛОББИ ХОЗЯИНА".to_string(),
            },
        };
        for n in form.nodes.iter_mut() {
            if n.param("Text").map(str::trim) == Some("FormLoadRobot.Caption") {
                n.text = vec![caption_text.clone()];
            }
        }
        let sel = self.sel_act();
        let mut acts: Vec<(usize, String, bool)> = vec![];
        let (g, start, cancel): ([(String, bool); 3], (String, bool), String) = match self.page {
            Page::Home => (
                [
                    ("НАЙТИ ПАПКУ".into(), true),
                    (String::new(), false),
                    (String::new(), false),
                ],
                (
                    if sel == Act::Replays {
                        "ОТКРЫТЬ".into()
                    } else {
                        "ИГРАТЬ".into()
                    },
                    matches!(sel, Act::Server | Act::Lan | Act::Replays) && self.kit_ok().is_some(),
                ),
                "НАЗАД".into(),
            ),
            Page::Mods => {
                let edit = self.mods_edit_ok();
                (
                    [
                        ("ВЫКЛЮЧИТЬ ВСЕ".into(), edit && !self.mods_edit.is_empty()),
                        (String::new(), false),
                        (String::new(), false),
                    ],
                    if edit {
                        ("ГОТОВО".into(), true)
                    } else {
                        (String::new(), false)
                    },
                    "НАЗАД".into(),
                )
            }
            Page::RoomMods => (
                [
                    (String::new(), false),
                    (String::new(), false),
                    (String::new(), false),
                ],
                ("ВКЛЮЧИТЬ".into(), true),
                "ВЫЙТИ ИЗ КОМНАТЫ".into(),
            ),
            Page::Replays => {
                let one = matches!(sel, Act::Replay(_));
                let armed = one && self.del_armed.as_ref() == self.sel_replay().map(|r| &r.path);
                (
                    [
                        (
                            if armed {
                                "ТОЧНО УДАЛИТЬ?".into()
                            } else {
                                "УДАЛИТЬ".into()
                            },
                            one,
                        ),
                        ("ОБНОВИТЬ".into(), true),
                        (String::new(), false),
                    ],
                    ("СМОТРЕТЬ".into(), one && self.battle.is_none()),
                    "НАЗАД".into(),
                )
            }
            Page::Lan => (
                [
                    (String::new(), false),
                    (String::new(), false),
                    (String::new(), false),
                ],
                ("ИГРАТЬ".into(), matches!(sel, Act::LanHost | Act::LanJoin)),
                "НАЗАД".into(),
            ),
            Page::Rooms => {
                let room = matches!(sel, Act::Room(_));
                let on = self.lobby.as_ref().is_some_and(|l| l.connected);
                (
                    [
                        ("ОБНОВИТЬ".into(), on),
                        ("СОЗДАТЬ".into(), on),
                        ("ЗРИТЕЛЕМ".into(), on && room),
                    ],
                    (
                        if self.back_to_battle() {
                            "В БОЙ".into()
                        } else {
                            "ВОЙТИ".into()
                        },
                        on && room,
                    ),
                    "НАЗАД".into(),
                )
            }
            Page::Rules => {
                let edit = self.rules_edit();
                (
                    [
                        ("ПО УМОЛЧАНИЮ".into(), edit),
                        (String::new(), false),
                        (String::new(), false),
                    ],
                    if edit {
                        ("ГОТОВО".into(), true)
                    } else {
                        (String::new(), false)
                    },
                    "НАЗАД".into(),
                )
            }
            Page::GenSet => {
                let edit = self.gen_edit_ok();
                (
                    [
                        ("ПО УМОЛЧАНИЮ".into(), edit),
                        (String::new(), false),
                        (String::new(), false),
                    ],
                    if edit {
                        ("ГОТОВО".into(), true)
                    } else {
                        (String::new(), false)
                    },
                    "НАЗАД".into(),
                )
            }
            Page::Move => (
                [
                    (String::new(), false),
                    (String::new(), false),
                    (String::new(), false),
                ],
                ("ПЕРЕСАДИТЬ".into(), matches!(sel, Act::MoveTo(_))),
                "НАЗАД".into(),
            ),
            Page::Colors => (
                [
                    ("ПО УМОЛЧАНИЮ".into(), true),
                    (String::new(), false),
                    (String::new(), false),
                ],
                (
                    "ГОТОВО".into(),
                    match sel {
                        Act::Color(_) => true,
                        Act::Field(Field::Rgb) => wire::any_color(&self.color_hex).is_some(),
                        _ => false,
                    },
                ),
                "НАЗАД".into(),
            ),
            Page::Maps => {
                acts.push((ACT_RULES, "ПРАВИЛА".into(), true));
                if self.kit_ok().and_then(|k| k.editor()).is_some() {
                    acts.push((ACT_EDITOR, "РЕДАКТОР КАРТ".into(), true));
                }
                // Вкладка сообщества — есть, когда в ней есть карты (`bTabCloud.Visible`).
                if self.map_tab == kit::GROUP_CLOUD || !self.community().is_empty() {
                    acts.push((ACT_COMMUNITY, "СООБЩЕСТВО".into(), true));
                }
                (
                    [
                        (Self::lang(res, "FormLoadRobot.Group0"), true),
                        (Self::lang(res, "FormLoadRobot.Group1"), true),
                        (Self::lang(res, "FormLoadRobot.Group2"), true),
                    ],
                    (
                        if self.map_for == MapFor::Change {
                            "ВЫБРАТЬ".into()
                        } else {
                            "СОЗДАТЬ".into()
                        },
                        matches!(sel, Act::Map(_) | Act::Community(_)),
                    ),
                    "НАЗАД".into(),
                )
            }
            Page::Lobby => {
                let Some(l) = &self.lobby else {
                    return;
                };
                let boss = l.boss();
                let server = l.mode == Mode::Server;
                let mut g: [(String, bool); 3] = Default::default();
                if server && l.owner && !l.started {
                    g[0] = (
                        if l.my_ready {
                            "НЕ ГОТОВ"
                        } else {
                            "ГОТОВ"
                        }
                        .into(),
                        l.can_ready(),
                    );
                }
                if boss && !l.started {
                    g[1] = ("КАРТА".into(), true);
                } else {
                    g[1] = ("ПРАВИЛА".into(), true);
                }
                if l.mode == Mode::LanHost && !l.started {
                    g[2] = ("ПРАВИЛА".into(), true);
                } else if server && l.owner && l.started && !l.absent_others.is_empty() {
                    g[2] = ("НЕ ЖДАТЬ".into(), true);
                } else if server && !l.started {
                    g[2] = (
                        if l.spectator {
                            "ИГРАТЬ"
                        } else {
                            "ЗРИТЕЛЬ"
                        }
                        .into(),
                        true,
                    );
                }
                let start: (String, bool) = if l.watch_offer.is_some() {
                    ("СМОТРЕТЬ".into(), true)
                } else if l.started {
                    if server && l.absent_mine && self.battle.is_none() {
                        ("В БОЙ".into(), true)
                    } else if l.mode == Mode::LanHost && self.battle.is_none() {
                        ("ЕЩЁ РАЗ".into(), true)
                    } else if l.mode == Mode::LanGuest && self.battle.is_none() {
                        // Бой у гостя кончился: новый начнёт хозяин («ЕЩЁ РАЗ»).
                        ("ЖДЁМ ХОЗЯИНА".into(), false)
                    } else {
                        ("ИДЁТ БОЙ".into(), false)
                    }
                } else if boss {
                    ("НАЧАТЬ".into(), true)
                } else {
                    (
                        if l.my_ready {
                            "НЕ ГОТОВ"
                        } else {
                            "ГОТОВ"
                        }
                        .into(),
                        l.can_ready(),
                    )
                };
                // Строка «Моды боя»: хозяин правит набор, гость с чужим набором — окно ещё раз.
                if sel == Act::RoomMods && !l.started {
                    acts.push((
                        ACT_MODS,
                        if boss {
                            "НАСТРОИТЬ"
                        } else {
                            "ПОСМОТРЕТЬ"
                        }
                        .into(),
                        true,
                    ));
                    if !boss && l.mods_waiting {
                        acts.push((ACT_MODS_ASK, "ВКЛЮЧИТЬ".into(), true));
                    }
                }
                // Строка «Случайная карта»: её кнопки.
                if sel == Act::GenMap && !l.started {
                    let can = l.can_gen();
                    acts.push((ACT_GEN, "СГЕНЕРИРОВАТЬ".into(), can && !l.gen_busy()));
                    acts.push((ACT_GENSET, "НАСТРОЙКИ".into(), true));
                    acts.push((ACT_GENOFF, "ВЫКЛЮЧИТЬ".into(), can && l.gen_on()));
                }
                // Столбец действий над выбранным местом.
                if let Act::Seat(i) = sel
                    && let Some(s) = l.state.slots.get(i)
                    && !l.started
                {
                    let mine = Some(i) == l.my_slot;
                    let free = s.kind == 'O' || (s.kind == 'A' && l.state.cl);
                    if free && !l.spectator {
                        acts.push((0, "ЗАНЯТЬ".into(), true));
                    } else if boss && s.kind == 'P' && !mine {
                        acts.push((0, "ВЫГНАТЬ".into(), true));
                    }
                    let team = if s.team == 0 {
                        "-".to_string()
                    } else {
                        s.team.to_string()
                    };
                    if boss || mine {
                        acts.push((1, format!("КОМАНДА: {team}"), true));
                    }
                    // Пересадка игрока (у лаунчера — правой кнопкой по месту): страница свободных мест.
                    if l.can_move() && matches!(s.kind, 'P' | 'H') {
                        acts.push((ACT_MOVE, "ПЕРЕСАДИТЬ".into(), !l.move_targets(i).is_empty()));
                    }
                    if boss && matches!(s.kind, 'O' | 'A' | 'C') {
                        let t = match s.kind {
                            'O' => "ИИ",
                            'A' if l.state.cl || l.mode == Mode::LanHost => "ЗАКРЫТЬ",
                            _ => "ОТКРЫТЬ",
                        };
                        acts.push((2, t.into(), true));
                    }
                    if boss {
                        let on_side: Vec<&wire::Slot> =
                            l.state.slots.iter().filter(|x| x.side == s.side).collect();
                        let last = on_side.last().copied();
                        acts.push((
                            3,
                            "+ МЕСТО".into(),
                            on_side.len() < wire::SEATS_PER_SIDE
                                && last.is_some_and(|x| x.kind != 'C'),
                        ));
                        acts.push((
                            4,
                            "- МЕСТО".into(),
                            on_side.len() > 1 && last.is_some_and(|x| !x.human()),
                        ));
                    }
                }
                (g, start, "ПОКИНУТЬ".into())
            }
        };
        for (k, (t, on)) in g.iter().enumerate() {
            let name = format!("ButGroup{k}");
            button(form, &name, t, *on);
            if let Some(id) = form.find(&name) {
                let tab = [0, 1, kit::GROUP_CUSTOM][k];
                form.nodes[id].btn.down = self.page == Page::Maps && tab == self.map_tab;
            }
        }
        button(form, "ButStart", &start.0, start.1);
        caption(form, "ButCancel", &cancel);
        if let Some(id) = form.find("ButCancel") {
            form.nodes[id].btn.disable = false;
        }
        self.act_kinds = acts.iter().map(|a| a.0).collect();
        for (k, &id) in self.act_nodes.iter().enumerate() {
            let (_, t, on) = acts.get(k).cloned().unwrap_or_default();
            let n = &mut form.nodes[id];
            n.active = !t.is_empty();
            n.btn.disable = !on;
            n.p.insert("CaptionText".into(), glyphs(&t));
        }
        // «СООБЩЕСТВО» нажата, пока открыта её вкладка; узел, который был ею, отпускается.
        if let Some(id) = self.community_btn.take() {
            form.nodes[id].btn.down = false;
        }
        if self.page == Page::Maps
            && let Some(k) = self.act_kinds.iter().position(|&a| a == ACT_COMMUNITY)
            && let Some(&id) = self.act_nodes.get(k)
        {
            form.nodes[id].btn.down = self.map_tab == kit::GROUP_CLOUD;
            self.community_btn = Some(id);
        }
        form.set_active("MvInfo", acts.is_empty());
    }

    /// Описание и надпись справа от картинки.
    fn texts(&mut self, form: &mut Form, res: &Res) {
        let hi = |v: &str| format!("<color={BLUE}>{}</color>", plain(v));
        let (info, msg, to_end) = match self.page {
            Page::Home => {
                // Длинного тире в шрифте экрана нет — подписи без него; текст входит в окно описания без прокрутки.
                let menu = format!(
                    "В главном меню: имя и портрет - виджет игрока; сервер боёв (хост «Сервера мультиплеера», \
                     порт {}) и журналы боёв (сейчас: {}) - «Настройки», вкладка «Мультиплеер»; моды боя и вида - \
                     «Модификации», группа «Планетарные бои».",
                    wire::DIR_PORT,
                    if crate::screens::settings::battle_logs() {
                        "на сервер"
                    } else {
                        "не отправлять"
                    }
                );
                let msg = match &self.kit {
                    Ok(k) => format!(
                        "Комплект: {}\nСборка движка: {} - одна у всех игроков. Карт: {}.\n\n«Играть на сервере» - \
                         комнаты, общие с игроками MatrixNet; «по локальной сети» - без интернета; «Реплеи» - \
                         записи боёв. Папку меняет щелчок по строке или «НАЙТИ ПАПКУ».\n\n{menu}",
                        hi(&k.root.display().to_string()),
                        hi(&k.stamp),
                        hi(&k.maps.len().to_string())
                    ),
                    Err(e) => format!("{}\n\n{menu}", plain(e)),
                };
                (
                    "MatrixNet v1.1.2\n\nсетевые\nпланетарные бои".to_string(),
                    msg,
                    false,
                )
            }
            Page::Lan => {
                let ips = link::local_ips();
                let ip = ips.join(", ");
                let busy: Vec<String> = [wire::LAN_PORT, wire::LAN_PORT + 1]
                    .iter()
                    .filter(|&&p| !link::port_free(p))
                    .map(|p| p.to_string())
                    .collect();
                let ports = if busy.is_empty() {
                    "Порты TCP 27960 и 27961 на этой машине свободны.".to_string()
                } else {
                    format!(
                        "Заняты порты {} — их держит другая программа (открытый MatrixNet?). Создать игру здесь \
                         нельзя, присоединиться можно.",
                        busy.join(", ")
                    )
                };
                (
                    "Игра без интернета, в одной сети".to_string(),
                    format!(
                        "Один игрок создаёт игру и называет остальным свой адрес. Адреса этой машины: {} — гость \
                         вводит один из них (вероятный — первым).\n\nУ \
                         хозяина нужны порты TCP 27960 и 27961 (Windows спросит про брандмауэр — разрешите).\n\
                         {ports}\n\nОстальные вводят адрес хоста и присоединяются.",
                        hi(&ip)
                    ),
                    false,
                )
            }
            Page::Rooms => {
                let Some(l) = &self.lobby else {
                    return;
                };
                let mut m = if l.connected {
                    format!(
                        "Сервер «{}» {}:{}\nКомнат: {}\n",
                        plain(&l.server_name),
                        l.host,
                        l.port,
                        l.rooms.len()
                    )
                } else {
                    format!("{}\n", plain(&l.status))
                };
                let mut info = String::new();
                if let Act::Room(id) = self.sel_act()
                    && let Some(r) = l.rooms.iter().find(|r| r.id == id)
                {
                    info = plain(&r.map_title);
                    m.push_str(&format!(
                        "\n{}\nКарта: {}\nИгроков: {} из {}{}\nСостояние: {}\n",
                        hi(&r.title),
                        hi(&r.map_title),
                        r.humans,
                        r.max,
                        if r.spectators > 0 {
                            format!(", зрителей {}", r.spectators)
                        } else {
                            String::new()
                        },
                        if r.in_battle() {
                            "идёт бой"
                        } else {
                            "набор игроков"
                        }
                    ));
                    if !r.build_fits(&l.stamp, &l.stamp) {
                        m.push_str(&format!(
                            "Сборка движка комнаты {} — у вас {}: не войти.\n",
                            if r.exe.is_empty() { &r.build } else { &r.exe },
                            l.stamp
                        ));
                    }
                    if !r.mods.is_empty() {
                        m.push_str("Комната играет с модами боя — Multiverse их пока не ставит.\n");
                    }
                    if r.locked {
                        m.push_str("Комната закрыта паролем.\n");
                    }
                    if self.back_to_battle() {
                        m.push_str(
                            "Здесь идёт ваш бой, место ждёт вас — «В БОЙ» вернёт в него (жетон места сохранён).\n",
                        );
                    }
                }
                if l.need_pass.is_some() {
                    let cur = if self.focus == Some(Field::Pass) {
                        "_"
                    } else {
                        ""
                    };
                    m.push_str(&format!(
                        "\n{}\nПароль: {}{cur}\n(«ВОЙТИ» — войти с ним)",
                        plain(&l.status),
                        "*".repeat(self.pass.chars().count())
                    ));
                } else if l.connected && !l.status.is_empty() {
                    m.push_str(&format!("\n{}", plain(&l.status)));
                }
                (info, m, false)
            }
            Page::Maps => {
                let comm = match self.sel_act() {
                    Act::Community(f) if self.map_tab == kit::GROUP_CLOUD => {
                        self.community().into_iter().find(|c| c.info.file == f)
                    }
                    _ => None,
                };
                let map = if self.map_tab == kit::GROUP_CLOUD {
                    comm.as_ref().map(|c| c.info.clone())
                } else {
                    self.kit_ok()
                        .and_then(|k| k.map(&self.set.map))
                        .filter(|m| m.group == self.map_tab)
                        .cloned()
                };
                let mut m = String::new();
                if !self.maps_note.is_empty() {
                    m.push_str(&format!("{}\n\n", plain(&self.maps_note)));
                }
                if self.map_tab == kit::GROUP_CUSTOM && self.rows.is_empty() {
                    m.push_str(
                        "Своих карт нет.\n\nПоложите файлы .cmap в папку Matrix\\Map комплекта MatrixNet. Карта \
                         редактора - terrain.cmap из её папки, под своим именем.\n\n",
                    );
                }
                if self.map_for == MapFor::Create {
                    let cur = if self.focus == Some(Field::Title) {
                        "_"
                    } else {
                        ""
                    };
                    let def = map
                        .as_ref()
                        .map(|mp| format!("{} · {}", self.set.name, mp.title))
                        .unwrap_or_default();
                    m.push_str(&format!(
                        "Название комнаты (печатайте):\n> {}{cur}\n{}\n",
                        hi(&self.title),
                        if self.title.is_empty() {
                            format!("(пусто — «{}»)", plain(&def))
                        } else {
                            String::new()
                        }
                    ));
                }
                if let Some(mp) = &map {
                    let sides = mp
                        .sides
                        .iter()
                        .filter_map(|&s| wire::SIDE_NAMES.get(usize::try_from(s).ok()?).copied())
                        .collect::<Vec<_>>()
                        .join(", ");
                    if let Some(c) = &comm {
                        m.push_str(&self.community_text(c, &sides));
                    } else if mp.group == kit::GROUP_CUSTOM {
                        m.push_str(&format!(
                            "\nКарта: {}\nСторон: {} ({sides})\nСвоя карта (Matrix\\Map), файл {}\n",
                            hi(&mp.title),
                            mp.sides.len(),
                            plain(&mp.file)
                        ));
                        if mp.lua {
                            m.push_str(
                                "Эта карта содержит Lua-скрипты, которые могут значительно менять игровые механики.\n",
                            );
                        }
                        m.push_str("Комната раздаст её всем игрокам.\n");
                    } else {
                        m.push_str(&format!(
                            "\nКарта: {}\nСторон: {} ({sides})\nРазмер: {}\n",
                            hi(&mp.title),
                            mp.sides.len(),
                            Self::lang(res, &format!("FormLoadRobot.Length{}", mp.length))
                        ));
                    }
                }
                if self.map_for != MapFor::Change {
                    if self.map_for == MapFor::Create {
                        m.push_str(&format!(
                            "Пароль: {}\n",
                            if self.room_pass.is_empty() {
                                "нет"
                            } else {
                                "задан"
                            }
                        ));
                    }
                    m.push_str(&format!(
                        "Правила: {}\n«ПРАВИЛА» — правила матча{}.\n",
                        plain(&Self::rules_words(&self.rules, self.no_manual)),
                        if self.map_for == MapFor::Create {
                            " и пароль комнаты"
                        } else {
                            ""
                        }
                    ));
                }
                (map.map(|m| m.title).unwrap_or_default(), m, false)
            }
            Page::Rules => {
                let edit = self.rules_edit();
                let hint = match self.sel_act() {
                    Act::Field(Field::RoomPass) => {
                        if self.rules_for == RulesFor::Create {
                            "Пароль комнаты: щёлкните строку и печатайте. Пусто — комната открыта всем."
                        } else {
                            "Пароль комнаты: щёлкните строку и печатайте новый. Стёртый до пустого — пароль снимается. \
                             Кто уже внутри, остаётся."
                        }
                    }
                    Act::Rule(RuleRow::Balance) => {
                        "Баланс деталей. Альтернативный (проба): локатор видит дальше, но дороже и замедляет робота; \
                         блокиратор дороже и защищает сильнее; разрядник дольше остывает."
                    }
                    Act::Rule(RuleRow::Manual) => {
                        "Ручное управление роботами. Запрещено: никто не берёт робота под своё управление, роботы \
                         воюют только по приказам."
                    }
                    Act::Rule(RuleRow::Leave) => {
                        "Здания игрока, вышедшего из боя. Нейтральны: остаются ничьими, их можно захватить; роботы и \
                         турели без здания гибнут. Взрываются: гибнет вся его сторона."
                    }
                    Act::Rule(RuleRow::Fog) => {
                        "Туман войны прячет врага вне обзора ваших роботов, турелей и зданий и затемняет землю. Зритель \
                         видит всё."
                    }
                    Act::Rule(RuleRow::Start) => {
                        "Стартовые ресурсы каждой стороны — доля того, что даёт карта. Малые доли не дают сразу строить \
                         лучших роботов."
                    }
                    Act::Rule(RuleRow::Income) => {
                        "Доход заводов и баз — доля каждой выплаты от обычной."
                    }
                    Act::Rule(RuleRow::Ban(_)) => {
                        "Запрещённую деталь нельзя ставить на роботов в этом бою: ни игрокам, ни ИИ, ни подкреплению."
                    }
                    _ => "",
                };
                let m = format!(
                    "{}\n\n{hint}\n\nСейчас: {}\n\n{}",
                    if edit {
                        "Правила матча меняют бой: их получает движок каждого игрока, запись боя хранит их для повтора."
                    } else {
                        "Правила матча задаёт хозяин комнаты — здесь их можно только посмотреть."
                    },
                    hi(&Self::rules_words(&self.rules, self.no_manual)),
                    if edit {
                        "Щелчок по строке меняет значение; «ГОТОВО» — принять, «НАЗАД» — отменить."
                    } else {
                        ""
                    }
                );
                ("Правила\nматча".to_string(), m, false)
            }
            Page::GenSet => {
                let edit = self.gen_edit_ok();
                let mut g = self.gen_edit.clone();
                g.fit_size();
                g.seed = self.gen_seed.parse().unwrap_or(0);
                let m = format!(
                    "{}\n\nСледующая карта: {}\n\nНомер пусто - новый для каждой карты; номер из названия карты \
                     повторит её. Генерация: малая ~30 с, средняя ~45 с, большая ~1,5 мин.\n\n{}",
                    if edit {
                        "Настройки случайной карты комнаты: их получает генератор сервера или хозяина LAN."
                    } else {
                        "Настройки генерации задаёт хозяин комнаты - здесь их можно только посмотреть."
                    },
                    hi(&g.describe()),
                    if edit {
                        "Щелчок по строке меняет значение; «ГОТОВО» - принять, «НАЗАД» - отменить."
                    } else {
                        ""
                    }
                );
                ("Случайная\nкарта".to_string(), m, false)
            }
            Page::Mods => {
                let m = self.mods_cat();
                let hint = match self.sel_act() {
                    Act::Mod(n) => m.hint(&n),
                    _ => String::new(),
                };
                let head = if self.mods_edit_ok() {
                    "Моды боя комнаты: у всех в комнате набор хозяина. Мод, которому нужен другой, включает и его."
                } else {
                    "Моды боя комнаты выбирает её хозяин — здесь их можно только посмотреть."
                };
                let m = format!(
                    "{head}\n\n{}\n\n{}",
                    plain(&hint),
                    if self.mods_edit_ok() {
                        "Щелчок по строке включает и выключает мод; «ГОТОВО» — принять, «НАЗАД» — отменить."
                    } else {
                        ""
                    }
                );
                ("Моды".to_string(), m, false)
            }
            Page::RoomMods => {
                let m = match &self.lobby {
                    Some(l) if l.mods_ask.as_deref().is_some_and(str::is_empty) => {
                        "Хозяин комнаты играет без модов, меняющих бой.\nВыключить ваши моды на этот бой?".to_string()
                    }
                    Some(_) => "Хозяин комнаты играет с модами, меняющими бой (список слева). Включить их на этот бой?"
                        .to_string(),
                    None => String::new(),
                };
                (
                    "Моды\nкомнаты".to_string(),
                    format!(
                        "{m}\n\nВаши настройки модов не изменятся. «ВЫЙТИ ИЗ КОМНАТЫ» — отказаться."
                    ),
                    false,
                )
            }
            Page::Replays => match self.sel_replay() {
                Some(r) => {
                    let mut m = format!(
                        "{}\n\nДата: {}\n",
                        hi(&r.map_title),
                        crate::screens::save_load::file_date_local("dd.mm.yyyy hh:nn", r.when)
                    );
                    if !r.humans.is_empty() {
                        m.push_str(&format!("Игроки: стороны {}\n", plain(&r.humans)));
                    }
                    if r.ticks > 0 {
                        m.push_str(&format!("Длительность: ~{}\n", replays::fmt_dur(r.ticks)));
                    }
                    m.push_str(&format!(
                        "Сид: {}\n\n{}\n\n{}\n\nДостоверно воспроизводятся записи, сделанные на текущей версии \
                         сборки.",
                        r.seed,
                        plain(&r.path.display().to_string()),
                        plain(&self.replay_note)
                    ));
                    (plain(&r.map_title), m, false)
                }
                None => (
                    "Реплеи".to_string(),
                    format!(
                        "Записей пока нет. Сыграйте сетевой матч — он запишется сам.\n\n{}",
                        plain(&self.replay_note)
                    ),
                    false,
                ),
            },
            Page::Move => {
                let who = self
                    .lobby
                    .as_ref()
                    .and_then(|l| l.state.slots.get(self.move_from))
                    .map(|s| format!("{} (сторона {})", s.name, s.side))
                    .unwrap_or_default();
                let m = format!(
                    "Пересадить {} на другое место: свободное или вместо ИИ.\n\nЩелчок по строке, потом \
                     «ПЕРЕСАДИТЬ» (или двойной щелчок). Готовность пересаженного снимается.",
                    hi(&who)
                );
                ("Пересадка\nигрока".to_string(), m, false)
            }
            Page::Colors => {
                let now = self.side_color_now();
                let m = format!(
                    "Сторона {}: сейчас {}.\n\nЩелчок по цвету - выбрать. Цвет, который носит другая сторона, \
                     переходит к ней: стороны меняются цветами.\n\nСвой цвет - шесть шестнадцатеричных цифр \
                     RRGGBB (например FF8000), потом «ГОТОВО».\n\nЦвет только для глаз: движок красит им полосу \
                     стороны в бою, на игру он не влияет.",
                    self.color_side,
                    hi(&wire::color_name(now))
                );
                ("Цвет\nстороны".to_string(), m, false)
            }
            Page::Lobby => {
                let Some(l) = &self.lobby else {
                    return;
                };
                let room = match l.mode {
                    Mode::Server => format!("Комната: {}\n", hi(&l.room_title)),
                    Mode::LanHost => {
                        // Вероятный адрес первым, остальные — второй строкой: какую сеть хозяин и гость делят, не
                        // знать нам (`LanCardLine`).
                        let ips = link::local_ips();
                        let rest = if ips.len() > 1 {
                            format!("Другие адреса машины: {}\n", hi(&ips[1..].join(", ")))
                        } else {
                            String::new()
                        };
                        format!(
                            "Адрес для гостей: {} (порты TCP {} и {})\n{rest}",
                            hi(&ips[0]),
                            wire::LAN_PORT,
                            wire::LAN_PORT + 1
                        )
                    }
                    Mode::LanGuest => format!("Хозяин: {}\n", hi(&l.host)),
                };
                let rules = l.state.rules();
                let rules = if rules.wire().is_empty() && !l.state.no_manual {
                    String::new()
                } else {
                    format!(
                        "Правила: {}\n",
                        plain(&Self::rules_words(&rules, l.state.no_manual))
                    )
                };
                let genline = match Self::map_progress(l) {
                    Some(p) => format!("{p}\n"),
                    None if l.gen_on() => "Случайная карта включена.\n".to_string(),
                    None => String::new(),
                };
                let colors = if l.can_pick_colors() {
                    "Щелчок по названию стороны - её цвет.\n"
                } else {
                    ""
                };
                let mut m = format!(
                    "{room}Карта: {}\n{genline}{rules}{colors}{}\n",
                    hi(&l.state.map_title),
                    plain(&l.status)
                );
                if !l.state.spectators.is_empty() {
                    m.push_str(&format!(
                        "Зрители: {}\n",
                        plain(&l.state.spectators.join(", "))
                    ));
                }
                m.push('\n');
                for (who, t) in l.chat.iter().rev().take(40).rev() {
                    if who == "*" {
                        m.push_str(&format!("<color=90,90,90>{}</color>\n", plain(t)));
                    } else {
                        m.push_str(&format!("{}: {}\n", hi(who), plain(t)));
                    }
                }
                let cur = if self.focus == Some(Field::Chat) {
                    "_"
                } else {
                    ""
                };
                m.push_str(&format!("> {}{cur}", plain(&self.chat)));
                (plain(&l.state.map_title), m, true)
            }
        };
        let gaps = |t: &str| crate::forms::gaps(&glyphs(t));
        let (info, msg) = (gaps(&info), gaps(&msg));
        form.set_text("MvInfo", &info);
        let changed = form
            .find("MessageText")
            .is_some_and(|id| form.nodes[id].text.join("\n") != msg.replace("\r\n", "\n"));
        if changed {
            form.set_text("MessageText", &msg);
            if let Some(font) = self.font.clone() {
                let caps = &self.caps;
                textscroll::reset_in(form, &textscroll::MESSAGE, &font, &|k| caps.get(k).copied());
                if to_end {
                    textscroll::by_in(form, &textscroll::MESSAGE, 1 << 20, &|k| {
                        caps.get(k).copied()
                    });
                }
            }
        }
    }

    /// Картинка карты: выбранной (комнаты, списка карт) или карты лобби.
    fn picture_for(&mut self, res: &Res) {
        let rev = self.pics_rev();
        let file = match self.page {
            Page::Rooms => match self.sel_act() {
                Act::Room(id) => self
                    .lobby
                    .as_ref()
                    .and_then(|l| l.rooms.iter().find(|r| r.id == id))
                    .map(|r| r.map_file.clone())
                    .unwrap_or_default(),
                _ => String::new(),
            },
            Page::Replays => self
                .sel_replay()
                .map(|r| {
                    r.map_file
                        .rsplit(['\\', '/'])
                        .next()
                        .unwrap_or_default()
                        .to_string()
                })
                .unwrap_or_default(),
            // Карта выбранной строки: на пустой вкладке картинки нет.
            Page::Maps => match self.sel_act() {
                Act::Map(f) | Act::Community(f) => f,
                _ => String::new(),
            },
            Page::Rules if self.rules_for != RulesFor::Room => self.set.map.clone(),
            Page::Lobby | Page::Rules | Page::Colors | Page::Move => self
                .lobby
                .as_ref()
                .map(|l| l.state.map_file.clone())
                .unwrap_or_default(),
            // Пустая рамка главной и LAN — эмблема планетарных боёв.
            Page::Home | Page::Lan => EMBLEM.into(),
            _ => String::new(),
        };
        if file == self.pic_of && rev == self.pic_rev {
            return;
        }
        self.pic_of = file.clone();
        self.pic_rev = rev;
        if file == EMBLEM {
            self.picture = emblem(res);
            self.pic_dirty = true;
            return;
        }
        self.picture = (!file.is_empty())
            .then(|| self.map_thumb(res, &file))
            .flatten();
        self.pic_dirty = true;
    }

    /// Картинка карты — видеокарте.
    pub fn upload(&mut self, form: &mut Form, gfx: &mut Gfx) {
        // Портреты мест: пришли новые — текстуры заново.
        if let Some(l) = self.lobby.as_ref() {
            if l.avatars_rev != self.av_seen {
                self.av_seen = l.avatars_rev;
                for (_, (t, _)) in std::mem::take(&mut self.av_tex) {
                    gfx.free(t);
                }
            }
            let s = (ROW_H - 8) as u32;
            for (id, name) in &self.av_nodes {
                let got = match self.av_tex.get(name) {
                    Some(&e) => Some(e),
                    None => l.avatars.get(name).map(|im| {
                        let small = image::imageops::resize(
                            im,
                            s,
                            s,
                            image::imageops::FilterType::Triangle,
                        );
                        let e = (gfx.upload(&super::mp_atlas::to_rgba(small)), (s, s));
                        self.av_tex.insert(name.clone(), e);
                        e
                    }),
                };
                if let Some(n) = form.nodes.get_mut(*id) {
                    n.buf = got;
                }
            }
        }
        // Детали атласа: картинка по детали и состоянию строки (мышь, выбор), текстура одна на пару.
        let sig = (self.hover, self.sel, self.deco_rev);
        if sig != self.deco_seen {
            self.deco_seen = sig;
            for i in 0..self.deco_nodes.len() {
                let (node, n, d) = self.deco_nodes[i].clone();
                let key = self.deco_look(n, d);
                let got = match self.deco_tex.get(&key) {
                    Some(&e) => Some(e),
                    None => match self.atlas.render(&key.0, key.1) {
                        Some(im) => {
                            let e = (gfx.upload(&im), (im.w, im.h));
                            self.deco_tex.insert(key, e);
                            Some(e)
                        }
                        None => None,
                    },
                };
                if let Some(nd) = form.nodes.get_mut(node) {
                    nd.buf = got;
                }
            }
        }
        if std::mem::take(&mut self.row_pics_dirty) {
            for (node, key) in &self.row_pics {
                let Some(im) = self.row_imgs.get(key) else {
                    continue;
                };
                let t = match self.row_tex.get(key) {
                    Some(&(t, v)) if v == im.ver => t,
                    Some(&(t, _)) => gfx.update(t, &im.img),
                    None => gfx.upload(&im.img),
                };
                self.row_tex.insert(key.clone(), (t, im.ver));
                if let Some(n) = form.nodes.get_mut(*node) {
                    n.buf = Some((t, (im.img.w, im.img.h)));
                }
            }
        }
        if !std::mem::take(&mut self.pic_dirty) {
            return;
        }
        let Some(id) = form.find("ImageMap") else {
            return;
        };
        form.nodes[id].kind = Kind::GraphBuf;
        match &self.picture {
            Some(p) => {
                let t = match self.tex {
                    Some(t) => gfx.update(t, p),
                    None => gfx.upload(p),
                };
                self.tex = Some(t);
                form.nodes[id].buf = Some((t, (p.w, p.h)));
            }
            None => form.nodes[id].buf = None,
        }
    }

    // ------------------------------------------------------------------ кадр

    /// Кадр: сеть, бой, перестройка по изменениям лобби; полосы прокрутки.
    pub fn tick(&mut self, form: &mut Form, res: &Res, now: u64) -> Option<Out> {
        if let Some(l) = self.lobby.as_mut() {
            l.pump();
            // Первый бой с журналами сделал id игрока — в настройки (`playerid`).
            if l.logs.pid_new {
                l.logs.pid_new = false;
                self.set.playerid = l.logs.player_id.clone();
                if let Err(e) = self.set.save() {
                    self.notices.push(e);
                }
            }
            if self.page == Page::Rooms
                && l.connected
                && !l.in_room
                && self.rooms_asked.elapsed().as_secs() >= 5
            {
                l.ask_rooms();
                self.rooms_asked = Instant::now();
            }
        }
        self.poll_battle();
        if self.lobby.as_ref().is_some_and(|l| l.pick_done.is_some()) {
            self.pick_done(form, res);
        }
        let mut out = None;
        if let Some(l) = self.lobby.as_mut() {
            if let Some(n) = l.notices.pop() {
                out = Some(Out::Notice(glyphs(&n)));
                l.notices.clear();
            }
            if let Some(why) = l.gone.take() {
                let mode = l.mode;
                let had_room = l.in_room;
                self.leave_lobby();
                match mode {
                    Mode::Server if had_room => {
                        // Из комнаты — снова к списку комнат.
                        self.connect_server(form, res);
                    }
                    Mode::Server => {
                        self.goto(form, res, Page::Home);
                        out = out.or(Some(Out::Notice(glyphs(&why))));
                    }
                    _ => {
                        self.goto(form, res, Page::Lan);
                        out = out.or(Some(Out::Notice(glyphs(&why))));
                    }
                }
                return out;
            }
        }
        if let Some(l) = self.lobby.as_ref() {
            if l.in_room && matches!(self.page, Page::Rooms) {
                self.goto(form, res, Page::Lobby);
            }
            // Набор боя комнаты не тот: окно «МОДЫ КОМНАТЫ» (из лобби и страниц лобби).
            let l = self.lobby.as_ref().unwrap();
            if l.mods_ask.is_some()
                && matches!(
                    self.page,
                    Page::Lobby | Page::Rules | Page::Colors | Page::GenSet
                )
            {
                self.focus = None;
                self.goto(form, res, Page::RoomMods);
            }
            let l = self.lobby.as_ref().unwrap();
            let seen = (l.rev, l.rooms_rev, self.page);
            if seen != self.seen {
                self.seen = seen;
                self.refresh(form, res);
            }
        }
        if let Some(l) = self.lobby.as_mut()
            && let Some(a) = l.launch.take()
        {
            self.pending = Some((l.room_id, a));
            if self.battle.is_some() {
                l.status = "Игра ещё открыта — закройте её окно, и матч запустится сам.".into();
                l.rev += 1;
            }
        }
        self.run_pending(|k, args, l| engine::launch_with(&k.exe, &k.root, args, &l.avatars));
        if matches!(self.page, Page::Rooms | Page::Lobby) {
            let p = self.logs_progress();
            if p != self.logs_seen {
                self.logs_seen = p;
                self.refresh(form, res);
            }
        }
        let content = (ROW_STEP * self.rows.len() as i32 - (ROW_STEP - ROW_H)).max(LIST_H);
        if let Some(t) = self.sb.tick(
            form,
            "Battle",
            now,
            (LIST_H, content, self.scroll),
            (ROW_STEP, LIST_H),
        ) {
            self.scroll = t;
            self.restyle(form);
        }
        textscroll::look(form, "Battle", &self.sb);
        let caps = &self.caps;
        textscroll::tick_in(form, &textscroll::MESSAGE, &mut self.msg_sb, now, &|k| {
            caps.get(k).copied()
        });
        out
    }

    /// И ожидающий, и немедленный запуск требуют того же лобби и того же матча.
    fn run_pending(
        &mut self,
        launch: impl FnOnce(&Kit, Vec<String>, &Lobby) -> Result<engine::Battle, String>,
    ) {
        let Some((room, a)) = self.pending.take() else {
            return;
        };
        let (Ok(k), Some(l)) = (&self.kit, &mut self.lobby) else {
            return;
        };
        if !l.in_room
            || !l.connected
            || l.room_id != room
            || l.kit_root != k.root
            || !l.launch_current(&a)
        {
            return;
        }
        if self.battle.is_some() {
            self.pending = Some((room, a));
            return;
        }
        let stamp = &k.stamp;
        let args = a.args.clone();
        l.logs.before_launch(&args);
        let r = launch(k, a.args, l);
        match r {
            Ok(b) => {
                self.battle = Some(b);
                l.logs.stamps = format!("{stamp} build={}", l.mods.engine_stamp(stamp));
                l.logs.launched(&args, l.mode == Mode::Server);
                l.game_alive = true;
                l.status = "Бой идёт в окне MatrixGame. После боя — снова здесь.".into();
            }
            Err(e) => {
                l.status = format!("Не удалось запустить бой: {e}");
                l.game_alive = false;
            }
        }
        l.rev += 1;
    }

    fn poll_battle(&mut self) {
        let Some(o) = self.battle.as_mut().and_then(|b| b.poll()) else {
            return;
        };
        self.battle = None;
        println!("мультиплеер: бой окончен {o:?}");
        // Журналы этого боя — в очередь (без лобби — тоже: отправятся при следующем входе на сервер).
        if let Some(g) = match self.lobby.as_mut() {
            Some(l) => Some(&mut l.logs),
            None => self.logs_keep.as_mut(),
        } {
            g.engine_done(o.exit);
            for n in std::mem::take(&mut g.notes) {
                println!("мультиплеер: {n}");
            }
        }
        if let Some(l) = self.lobby.as_mut() {
            let words = o.words_with(l.verdict);
            l.battle_over(&words);
        }
    }

    // ------------------------------------------------------------------ ввод

    fn row_at(&self, form: &Form, x: i32, y: i32) -> Option<usize> {
        let slot = &form.nodes[form.find("PanelSlot")?];
        if !slot.clip.has(x, y) {
            return None;
        }
        let ly = y - slot.rect.y + self.scroll;
        let n = (ly / ROW_STEP) as usize;
        (ly % ROW_STEP < ROW_H && n < self.rows.len()).then_some(n)
    }

    /// Мышь сдвинулась (кнопки формы — у владельца): строка под мышью.
    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        let h = self.row_at(form, x, y).filter(|&n| self.rows[n].enabled);
        if h != self.hover {
            self.hover = h;
            self.restyle(form);
        }
    }

    pub fn wheel(&mut self, form: &mut Form, lines: i32) {
        let caps = &self.caps;
        if !textscroll::wheel_in(form, &textscroll::MESSAGE, lines, &|k| caps.get(k).copied()) {
            self.scroll_by(form, -lines * ROW_STEP);
        }
    }

    fn max_scroll(&self) -> i32 {
        (ROW_STEP * self.rows.len() as i32 - (ROW_STEP - ROW_H) - LIST_H).max(0)
    }

    fn scroll_by(&mut self, form: &mut Form, dy: i32) {
        self.scroll = (self.scroll + dy).clamp(0, self.max_scroll());
        self.restyle(form);
    }

    fn double_row(&mut self, n: usize, now: Instant) -> bool {
        let act = &self.rows[n].act;
        if self.last_click.take().is_some_and(|(page, prev, time)| {
            self.page == page && prev == *act && now.duration_since(time).as_millis() < 500
        }) {
            return true;
        }
        self.last_click = Some((self.page, act.clone(), now));
        false
    }

    /// Нажатие (кнопки формы нажал владелец): полосы, строка списка (выбор сразу; поле — ввод), окно описания (поле
    /// названия или пароля).
    pub fn mouse_down(&mut self, form: &mut Form, res: &Res) {
        self.mouse_down_at(form, res, Instant::now());
    }

    fn mouse_down_at(&mut self, form: &mut Form, res: &Res, now: Instant) {
        if let Some(dy) = self
            .sb
            .down(form, "Battle", self.scroll, (ROW_STEP, LIST_H))
        {
            self.scroll_by(form, dy);
            textscroll::look(form, "Battle", &self.sb);
            return;
        }
        let caps = &self.caps;
        if textscroll::down_in(form, &textscroll::MESSAGE, &mut self.msg_sb, &|k| {
            caps.get(k).copied()
        }) {
            return;
        }
        if form.hover.is_some() {
            return;
        }
        let (x, y) = form.mouse;
        if let Some(n) = self.row_at(form, x, y).filter(|&n| self.rows[n].enabled) {
            let double = self.double_row(n, now);
            self.sel = Some(n);
            match self.rows[n].act.clone() {
                // Номер случайной карты правит только тот, кто задаёт настройки.
                Act::Field(f) if f != Field::GenSeed || self.gen_edit_ok() => self.focus = Some(f),
                Act::Rule(k) => {
                    self.focus = None;
                    if self.rules_edit() {
                        self.cycle_rule(k);
                    }
                    self.refresh(form, res);
                    return;
                }
                Act::Gen(k) => {
                    self.focus = None;
                    if self.gen_edit_ok() {
                        self.cycle_gen(k);
                    }
                    self.refresh(form, res);
                    return;
                }
                // Мод на диске — включить или выключить (набор боя комнаты).
                Act::Mod(name) => {
                    self.focus = None;
                    let local = self.mods_cat().entry(&name).is_some_and(|e| e.local);
                    if local && self.mods_edit_ok() {
                        let on = !self.mods_edit.iter().any(|x| x.eq_ignore_ascii_case(&name));
                        let mut edit = std::mem::take(&mut self.mods_edit);
                        self.mods_cat().toggle(&mut edit, &name, on);
                        self.mods_edit = edit;
                    }
                    self.refresh(form, res);
                    return;
                }
                // Цвет палитры — сразу стороне, как пункт меню лаунчера.
                Act::Color(c) => {
                    self.apply_color(form, res, c);
                    return;
                }
                Act::MoveTo(to) if double => {
                    self.apply_move(form, res, to);
                    return;
                }
                // Название стороны у хозяина — страница её цвета (точка стороны у лаунчера).
                Act::Seat(i)
                    if x < form
                        .find("PanelSlot")
                        .map_or(0, |id| form.nodes[id].rect.x + COLOR_HIT_W)
                        && self.lobby.as_ref().is_some_and(|l| l.can_pick_colors()) =>
                {
                    if let Some(side) = self
                        .lobby
                        .as_ref()
                        .and_then(|l| l.state.slots.get(i))
                        .map(|s| s.side)
                    {
                        self.open_colors(form, res, side);
                        return;
                    }
                }
                _ if self.page != Page::Lobby => self.focus = None,
                _ => {}
            }
            if let Act::Map(f) = &self.rows[n].act {
                self.set.map = f.clone();
            }
            if double
                && matches!(
                    (self.page, &self.rows[n].act),
                    (Page::Home, Act::Server | Act::Lan | Act::Replays)
                        | (Page::Lan, Act::LanHost | Act::LanJoin)
                        | (Page::Rooms, Act::Room(_))
                        | (Page::Maps, Act::Map(_) | Act::Community(_))
                        | (Page::Replays, Act::Replay(_))
                )
            {
                self.activate(form, res);
                return;
            }
            self.refresh(form, res);
            return;
        }
        // Окно описания: поле названия комнаты или пароля.
        let in_msg = form
            .find("MessageWindow")
            .is_some_and(|id| form.nodes[id].clip.has(x, y));
        if in_msg {
            let want = match self.page {
                Page::Maps if self.map_for == MapFor::Create => Some(Field::Title),
                Page::Rooms if self.lobby.as_ref().is_some_and(|l| l.need_pass.is_some()) => {
                    Some(Field::Pass)
                }
                Page::Lobby => Some(Field::Chat),
                _ => None,
            };
            if want.is_some() {
                self.focus = want;
                self.refresh(form, res);
            }
        }
    }

    /// Отпускание: кнопки.
    pub fn mouse_up(&mut self, form: &mut Form, res: &Res) -> Option<Out> {
        if self.sb.up() | self.msg_sb.up() {
            form.mouse_up();
            take_clicks(form);
            return None;
        }
        form.mouse_up();
        let clicks = take_clicks(form);
        let mut out = None;
        for c in clicks {
            out = out.or(self.press(form, res, &c));
        }
        out
    }

    fn press(&mut self, form: &mut Form, res: &Res, name: &str) -> Option<Out> {
        match name {
            "ButClose" => {
                self.close();
                return Some(Out::Back);
            }
            "ButCancel" => return self.back(form, res),
            "ButStart" => return self.activate(form, res),
            "ButGroup0" | "ButGroup1" | "ButGroup2" => {
                let k: i32 = name[8..].parse().unwrap_or(0);
                return self.tab(form, res, k);
            }
            n if n.starts_with("MvAct") => {
                let k: usize = n[5..].parse().unwrap_or(0);
                return self.act_button(form, res, k);
            }
            _ => {}
        }
        self.refresh(form, res);
        None
    }

    /// Вкладки сверху: у каждой страницы своё.
    fn tab(&mut self, form: &mut Form, res: &Res, k: i32) -> Option<Out> {
        match (self.page, k) {
            (Page::Home, 0) => {
                let saved = self.kit_ok().map(|k| k.root.clone());
                let found = kit::candidates(None, self.game.as_deref());
                // По кругу: следующая найденная после текущей.
                let next = match saved.and_then(|s| found.iter().position(|p| *p == s)) {
                    Some(i) => found.get((i + 1) % found.len()).cloned(),
                    None => found.first().cloned(),
                };
                match next {
                    Some(p) => {
                        self.kit_edit = p.display().to_string();
                        self.change_kit();
                        self.save();
                    }
                    None => {
                        self.refresh(form, res);
                        return Some(Out::Notice(
                            "Комплект MatrixNet не найден ни рядом с игрой, ни в известных местах (C:\\Games, \
                             D:\\Games, рабочий стол, «Загрузки», «Документы»).\n\nУкажите папку вручную: щёлкните \
                             строку «Папка MatrixNet» и впечатайте путь."
                                .into(),
                        ));
                    }
                }
            }
            (Page::Rooms, 0) => {
                if let Some(l) = self.lobby.as_mut() {
                    l.ask_rooms();
                }
            }
            (Page::Rooms, 1) => {
                self.map_for = MapFor::Create;
                self.title.clear();
                self.open_maps(form, res);
                return None;
            }
            (Page::Rooms, 2) => {
                if let (Act::Room(id), Some(l)) = (self.sel_act(), self.lobby.as_mut()) {
                    // Закрытую паролем комнату и зритель проходит с паролем (сервер спрашивает его у всех).
                    let p = if l.need_pass.is_some_and(|(r, _)| r == id) {
                        l.need_pass = None;
                        self.pass.clone()
                    } else {
                        self.pass.clear();
                        String::new()
                    };
                    l.enter_room(id, true, &p);
                }
            }
            (Page::Maps, k) => {
                self.rules_map = None;
                self.map_tab = [0, 1, kit::GROUP_CUSTOM][k.clamp(0, 2) as usize];
                self.sel = None;
                self.scroll = 0;
                self.maps_note.clear();
            }
            (Page::Replays, 0) => self.delete_replay(),
            (Page::Mods, 0) => {
                if self.mods_edit_ok() {
                    let m = self.mods_cat();
                    let keep: Vec<String> = self
                        .mods_edit
                        .iter()
                        .filter(|x| m.entry(x).is_some_and(|e| e.skin()))
                        .cloned()
                        .collect();
                    self.mods_edit = keep;
                }
            }
            (Page::Replays, 1) => {
                self.reload_replays();
                self.replay_note.clear();
            }
            (Page::Colors, 0) => {
                let side = self.color_side;
                self.apply_color(form, res, side);
            }
            (Page::GenSet, 0) => {
                if self.gen_edit_ok() {
                    self.gen_edit = GenOpts::room();
                    self.gen_seed.clear();
                }
            }
            (Page::Rules, 0) => {
                if self.rules_edit() {
                    self.rules = Rules::default();
                    self.no_manual = false;
                }
            }
            (Page::Lobby, 1)
                if self
                    .lobby
                    .as_ref()
                    .is_some_and(|l| !(l.boss() && !l.started)) =>
            {
                self.open_rules(form, res, RulesFor::Room, Page::Lobby);
                return None;
            }
            (Page::Lobby, 2) if self.lobby.as_ref().is_some_and(|l| l.mode == Mode::LanHost) => {
                self.open_rules(form, res, RulesFor::Room, Page::Lobby);
                return None;
            }
            (Page::Lobby, 0) => {
                if let Some(l) = self.lobby.as_mut() {
                    let on = !l.my_ready;
                    l.set_ready(on);
                }
            }
            (Page::Lobby, 1) => {
                self.map_for = MapFor::Change;
                if let Some(l) = &self.lobby {
                    self.set.map = l.state.map_file.clone();
                }
                self.open_maps(form, res);
                return None;
            }
            (Page::Lobby, 2) => {
                if let Some(l) = self.lobby.as_mut() {
                    if l.owner && l.started {
                        l.skip_wait();
                    } else {
                        let on = !l.spectator;
                        l.spectate(on);
                    }
                }
            }
            _ => {}
        }
        self.refresh(form, res);
        None
    }

    fn open_maps(&mut self, form: &mut Form, res: &Res) {
        // Свои карты и карты модов — заново: файл могли положить, пока клиент открыт.
        if let Ok(k) = self.kit.as_mut() {
            k.rescan();
        }
        self.mod_maps = maplib::local_mod_maps(self.mods_cat());
        self.maps_note.clear();
        if let Some((tab, _)) = &self.rules_map {
            self.map_tab = *tab;
            self.goto(form, res, Page::Maps);
            return;
        }
        let found = self
            .kit_ok()
            .and_then(|k| k.map(&self.set.map))
            .map(|m| (m.group, m.file.clone()));
        let (tab, file) = found.unwrap_or_else(|| (0, kit::fallback_map().file));
        self.map_tab = tab;
        self.goto(form, res, Page::Maps);
        // Выбрать строку карты из настроек.
        self.set.map = file.clone();
        let want = Act::Map(file);
        if let Some(i) = self.rows.iter().position(|r| r.act == want) {
            self.sel = Some(i);
            let top = ROW_STEP * i as i32;
            if top + ROW_H > LIST_H {
                self.scroll = top + ROW_H - LIST_H;
            }
            self.refresh(form, res);
        }
    }

    /// Кнопка столбца справа от картинки: правила, редактор, случайная карта или действие над местом.
    fn act_button(&mut self, form: &mut Form, res: &Res, k: usize) -> Option<Out> {
        match self.act_kinds.get(k).copied().unwrap_or(usize::MAX) {
            ACT_RULES => {
                let (what, back) = match self.map_for {
                    MapFor::Create => (RulesFor::Create, Page::Maps),
                    MapFor::LanHost => (RulesFor::LanHost, Page::Maps),
                    MapFor::Change => (RulesFor::Room, Page::Maps),
                };
                self.open_rules(form, res, what, back);
                return None;
            }
            ACT_EDITOR => self.start_editor(),
            ACT_COMMUNITY => {
                self.rules_map = None;
                self.map_tab = kit::GROUP_CLOUD;
                self.mod_maps = maplib::local_mod_maps(self.mods_cat());
                self.sel = None;
                self.scroll = 0;
                self.maps_note.clear();
            }
            ACT_GEN => {
                if let Some(l) = self.lobby.as_mut() {
                    l.gen_now();
                }
            }
            ACT_GENSET => {
                self.open_gen_set(form, res);
                return None;
            }
            ACT_GENOFF => {
                if let Some(l) = self.lobby.as_mut() {
                    l.gen_off();
                }
            }
            ACT_MODS => {
                self.open_mods(form, res);
                return None;
            }
            ACT_MODS_ASK => {
                if let Some(l) = self.lobby.as_mut() {
                    l.mods_ask_again();
                }
            }
            ACT_MOVE => {
                if let Act::Seat(i) = self.sel_act() {
                    self.move_from = i;
                    self.goto(form, res, Page::Move);
                }
                return None;
            }
            _ => self.seat_act(k),
        }
        self.refresh(form, res);
        None
    }

    /// Редактор карт комплекта (`StartMapEditor`): страница в браузере, которую держит окно его консоли; сохраняет
    /// папку карты, ландшафт играет, когда его `.cmap` лежит в `Matrix\Map`.
    fn start_editor(&mut self) {
        let Some((exe, root)) = self
            .kit_ok()
            .and_then(|k| k.editor().map(|e| (e, k.root.clone())))
        else {
            return;
        };
        let root = root.display().to_string();
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg("--game").arg(root.trim_end_matches('\\'));
        if let Some(d) = exe.parent() {
            cmd.current_dir(d);
        }
        self.maps_note = match cmd.spawn() {
            Ok(_) => {
                "Редактор карт открывается в браузере; закрыть его - окно консоли редактора.".into()
            }
            Err(e) => format!("Редактор карт не запустился: {e}"),
        };
    }

    /// Кнопки столбца действий лобби над выбранным местом.
    fn seat_act(&mut self, k: usize) {
        let Act::Seat(i) = self.sel_act() else {
            return;
        };
        let Some(l) = self.lobby.as_mut() else {
            return;
        };
        let Some(s) = l.state.slots.get(i).cloned() else {
            return;
        };
        match self.act_kinds.get(k).copied().unwrap_or(usize::MAX) {
            0 => {
                if s.kind == 'P' && l.boss() {
                    l.kick(i);
                } else {
                    l.sit(i);
                }
            }
            1 => l.team(i, (s.team + 1) % 5),
            2 => l.ai(i),
            kind @ (3 | 4) => {
                let n = l.state.slots.iter().filter(|x| x.side == s.side).count();
                l.seats(
                    s.side,
                    if kind == 3 {
                        n + 1
                    } else {
                        n.saturating_sub(1)
                    },
                );
            }
            _ => {}
        }
    }

    /// «Старт» страницы и двойной щелчок по строке.
    fn activate(&mut self, form: &mut Form, res: &Res) -> Option<Out> {
        match (self.page, self.sel_act()) {
            (Page::Home, Act::Server) => {
                self.save();
                self.connect_server(form, res);
                return None;
            }
            (Page::Home, Act::Lan) => {
                self.save();
                self.goto(form, res, Page::Lan);
                return None;
            }
            (Page::Home, Act::Replays) => {
                self.save();
                self.open_replays(form, res);
                return None;
            }
            (Page::Mods, _) => {
                self.apply_mods(form, res);
                return None;
            }
            (Page::RoomMods, _) => {
                let r = self.lobby.as_mut().map(|l| l.mods_take());
                self.goto(form, res, Page::Lobby);
                if let Some(Err(e)) = r {
                    return Some(Out::Notice(glyphs(&e)));
                }
                return None;
            }
            (Page::Replays, Act::Replay(_)) => {
                self.watch_replay();
                self.refresh(form, res);
                return None;
            }
            (Page::Lan, Act::LanHost) => {
                self.save();
                let busy = [wire::LAN_PORT, wire::LAN_PORT + 1]
                    .iter()
                    .any(|&p| !link::port_free(p));
                if busy {
                    return Some(Out::Notice(
                        "Порты TCP 27960 и 27961 заняты другой программой (открытый MatrixNet?): создать игру по \
                         LAN здесь нельзя."
                            .into(),
                    ));
                }
                self.map_for = MapFor::LanHost;
                self.open_maps(form, res);
                return None;
            }
            (Page::Lan, Act::LanJoin) => {
                self.save();
                let ip = self.set.lan_ip.trim().to_string();
                if ip.is_empty() || ip.ends_with('.') {
                    return Some(Out::Notice(
                        "Впишите адрес хоста: щёлкните строку «Адрес хоста».".into(),
                    ));
                }
                let mut l =
                    Lobby::lan_guest_mods(&self.set.name, &self.stamp(), self.mods_new(), &ip);
                self.kit_into(&mut l);
                self.lobby = Some(l);
                self.goto(form, res, Page::Lobby);
                return None;
            }
            (Page::Rooms, Act::Room(id)) => {
                if let Some(l) = self.lobby.as_mut() {
                    if l.need_pass.is_some_and(|(r, _)| r == id) {
                        // Повтор с паролем — тем же способом, что и первая попытка (игроком или зрителем).
                        let p = self.pass.clone();
                        let spect = l.last_enter_spect();
                        l.need_pass = None;
                        l.enter_room(id, spect, &p);
                    } else {
                        self.pass.clear();
                        l.enter_room(id, false, "");
                    }
                }
            }
            (Page::Maps, Act::Community(file)) => return self.community_activate(form, res, &file),
            (Page::Maps, Act::Map(file)) => {
                // Карта, выбранная рукой, кончает выбор карты сообщества в пути (`MapPickNew`).
                if self.pick_for.take().is_some()
                    && let Some(l) = self.lobby.as_mut()
                {
                    l.community_pick_cancel();
                }
                let picked = self.kit_ok().and_then(|k| k.map(&file)).cloned()?;
                self.set.map = picked.file.clone();
                self.save();
                // Своя карта комнаты — копией под именем раздачи (`HandOwnMap`).
                let root = self.kit_ok().map(|k| k.root.clone()).unwrap_or_default();
                let map = match kit::hand_own_map(&root, &picked) {
                    Ok(m) => m,
                    Err(why) => {
                        self.maps_note = format!("Карту не раздать: {why}");
                        self.refresh(form, res);
                        return None;
                    }
                };
                match self.map_for {
                    MapFor::Create => {
                        let t = self.title.clone();
                        let pass = std::mem::take(&mut self.room_pass);
                        if let Some(l) = self.lobby.as_mut() {
                            l.create(&t, &map, &pass, &self.rules, self.no_manual);
                        }
                        self.goto(form, res, Page::Rooms);
                    }
                    MapFor::LanHost => match Lobby::lan_host(&self.set.name, &self.stamp(), map) {
                        Ok(mut l) => {
                            self.kit_into(&mut l);
                            l.mods = self.mods_new();
                            l.hand_out_current();
                            l.host_rules(&self.rules, self.no_manual);
                            self.lobby = Some(l);
                            self.goto(form, res, Page::Lobby);
                        }
                        Err(e) => {
                            self.goto(form, res, Page::Lan);
                            return Some(Out::Notice(e));
                        }
                    },
                    MapFor::Change => {
                        if let Some(l) = self.lobby.as_mut() {
                            l.set_map(&map);
                        }
                        self.goto(form, res, Page::Lobby);
                    }
                }
                return None;
            }
            (Page::Move, Act::MoveTo(to)) => {
                self.apply_move(form, res, to);
                return None;
            }
            (Page::Colors, _) => {
                match self.sel_act() {
                    Act::Color(c) => self.apply_color(form, res, c),
                    Act::Field(Field::Rgb) => {
                        if let Some(c) = wire::any_color(&self.color_hex) {
                            self.apply_color(form, res, c);
                        }
                    }
                    _ => {}
                }
                return None;
            }
            (Page::GenSet, _) => {
                if !self.gen_edit_ok() {
                    return None;
                }
                let mut g = self.gen_edit.clone();
                g.fit_size();
                g.seed = self
                    .gen_seed
                    .parse::<i32>()
                    .ok()
                    .filter(|&s| s > 0 && s <= mapgen::SEED_MAX)
                    .unwrap_or(0);
                self.focus = None;
                if let Some(l) = self.lobby.as_mut() {
                    l.set_gen(&g);
                }
                self.goto(form, res, Page::Lobby);
                return None;
            }
            (Page::Rules, _) => {
                if !self.rules_edit() {
                    return None;
                }
                if self.rules_for == RulesFor::Room
                    && let Some(l) = self.lobby.as_mut()
                {
                    l.set_rules(&self.rules, self.no_manual);
                    if self.pass_dirty {
                        l.set_pass(&self.room_pass);
                    }
                    self.room_pass.clear();
                    self.pass_dirty = false;
                }
                self.leave_rules(form, res);
                return None;
            }
            (Page::Lobby, _) => {
                if let Some(l) = self.lobby.as_mut() {
                    if l.watch_offer.is_some() {
                        l.watch();
                    } else if l.started {
                        if l.mode == Mode::LanHost && self.battle.is_none() {
                            l.rematch();
                        } else if l.mode == Mode::Server && l.absent_mine && self.battle.is_none() {
                            l.rejoin();
                        }
                    } else if l.boss() {
                        l.go();
                    } else if l.can_ready() {
                        let on = !l.my_ready;
                        l.set_ready(on);
                    }
                }
            }
            _ => {}
        }
        self.refresh(form, res);
        None
    }

    fn stamp(&self) -> String {
        self.kit_ok().map(|k| k.stamp.clone()).unwrap_or_default()
    }

    fn kit_into(&mut self, l: &mut Lobby) {
        l.set_avatar(self.avatar.clone());
        let keep = self.logs_keep.take();
        if let Some(k) = self.kit_ok() {
            l.known_maps = k.maps.clone();
            l.kit_root = k.root.clone();
            // Журналы боёв: прежняя очередь этого комплекта (бой мог идти, пока соединение менялось) или новая.
            l.logs = keep.filter(|g| g.root == k.root).unwrap_or_else(|| {
                crate::matrixnet::logs::Logs::new(
                    crate::screens::settings::battle_logs(),
                    &k.root,
                    &engine::out_dir().unwrap_or_default(),
                    &self.set.playerid,
                )
            });
            l.logs.on = crate::screens::settings::battle_logs();
            l.logs.name = self.set.name.clone();
            l.logs.stamps = k.stamp.clone();
        }
    }

    /// При разрыве и при выходе оставляем только очередь журналов.
    fn leave_lobby(&mut self) {
        self.pending = None;
        self.chat.clear();
        self.pick_for = None;
        if let Some(mut l) = self.lobby.take() {
            l.close();
            self.logs_keep = Some(std::mem::take(&mut l.logs));
        }
    }

    fn connect_server(&mut self, form: &mut Form, res: &Res) {
        let Some((host, port)) = wire::server_addr(&self.server) else {
            self.notices.push(format!(
                "Адрес сервера боёв «{}» не разобран: поправьте «Сервер мультиплеера» во вкладке «Мультиплеер» \
                 настроек главного меню.",
                self.server
            ));
            self.goto(form, res, Page::Home);
            return;
        };
        let mut l = Lobby::server_mods(&self.set.name, &self.stamp(), self.mods_new(), &host, port);
        self.kit_into(&mut l);
        self.lobby = Some(l);
        self.rooms_asked = Instant::now();
        self.goto(form, res, Page::Rooms);
    }

    /// «Назад» страницы.
    fn back(&mut self, form: &mut Form, res: &Res) -> Option<Out> {
        match self.page {
            Page::Home => {
                self.close();
                return Some(Out::Back);
            }
            Page::Lan => self.goto(form, res, Page::Home),
            Page::Rooms => {
                self.leave_lobby();
                self.goto(form, res, Page::Home);
            }
            Page::Maps => {
                self.cancel_create();
                let to = match self.map_for {
                    MapFor::Create => Page::Rooms,
                    MapFor::LanHost => Page::Lan,
                    MapFor::Change => Page::Lobby,
                };
                self.goto(form, res, to);
            }
            Page::Rules => {
                (self.rules, self.no_manual, self.room_pass, self.pass_dirty) =
                    self.rules_undo.clone();
                self.leave_rules(form, res);
            }
            Page::GenSet | Page::Colors | Page::Move => {
                self.focus = None;
                self.goto(form, res, Page::Lobby);
            }
            Page::Replays => self.goto(form, res, Page::Home),
            Page::Mods => self.goto(form, res, Page::Lobby),
            Page::RoomMods => {
                if let Some(l) = self.lobby.as_mut() {
                    l.mods_refuse();
                }
                self.page = Page::Lobby;
                return self.back(form, res);
            }
            Page::Lobby => {
                let mode = self.lobby.as_ref().map(|l| l.mode);
                self.leave_lobby();
                if mode.is_none() {
                    self.goto(form, res, Page::Home);
                } else if mode == Some(Mode::Server) {
                    self.connect_server(form, res);
                } else {
                    self.goto(form, res, Page::Lan);
                }
            }
        }
        None
    }

    /// Закрыть сеть (бой, если идёт, остаётся своим окном).
    pub fn close(&mut self) {
        self.leave_lobby();
        self.save();
    }

    /// Клавиши: ввод в поле, `Enter` — действие, `Esc` — назад, стрелки — по списку.
    pub fn key(
        &mut self,
        form: &mut Form,
        res: &Res,
        code: &str,
        text: &str,
        mods: bool,
    ) -> Option<Out> {
        let _ = mods;
        if let Some(f) = self.focus {
            match code {
                "Enter" | "NumpadEnter" => {
                    match f {
                        Field::Chat => {
                            let t = std::mem::take(&mut self.chat);
                            if let Some(l) = self.lobby.as_mut() {
                                l.say(&t);
                            }
                        }
                        Field::Pass | Field::Title => return self.activate(form, res),
                        Field::RoomPass | Field::GenSeed => self.focus = None,
                        Field::Rgb => return self.activate(form, res),
                        Field::Kit => {
                            self.change_kit();
                            self.focus = None;
                            self.save();
                        }
                        _ => {
                            self.focus = None;
                            self.save();
                        }
                    }
                    self.refresh(form, res);
                    return None;
                }
                "Escape" if f != Field::Chat || !self.chat.is_empty() => {
                    if f == Field::Chat {
                        self.chat.clear();
                    } else {
                        if f == Field::Kit {
                            self.reset_kit_edit();
                        } else {
                            self.save();
                        }
                        self.focus = None;
                    }
                    self.refresh(form, res);
                    return None;
                }
                "Escape" => {}
                "Backspace" => {
                    self.field_mut(f).pop();
                    self.pass_dirty |= f == Field::RoomPass;
                    self.refresh(form, res);
                    return None;
                }
                _ => {
                    let add: String = text
                        .chars()
                        .filter(|c| {
                            !c.is_control()
                                && (f != Field::GenSeed || c.is_ascii_digit())
                                && (f != Field::Rgb || c.is_ascii_hexdigit())
                        })
                        .collect();
                    if !add.is_empty() {
                        let max = match f {
                            Field::Chat => wire::CHAT_MAX,
                            Field::Kit => 260,
                            Field::Title => 40,
                            Field::Pass | Field::RoomPass => 24,
                            Field::GenSeed => 9,
                            Field::Rgb => 6,
                            _ => 64,
                        };
                        let s = self.field_mut(f);
                        let before = s.len();
                        for c in add.chars().filter(|c| !"|;<>".contains(*c)) {
                            if s.chars().count() < max {
                                s.push(c);
                            }
                        }
                        let accepted = s.len() != before;
                        self.pass_dirty |= f == Field::RoomPass && accepted;
                        self.refresh(form, res);
                        return None;
                    }
                }
            }
        }
        match code {
            "Escape" => return self.back(form, res),
            "Enter" | "NumpadEnter" => return self.activate(form, res),
            "ArrowUp" | "ArrowDown" => {
                let n = self.rows.len();
                if n > 0 {
                    let cur = self.sel.unwrap_or(0);
                    let next = if code == "ArrowUp" {
                        (0..cur).rev().find(|&i| self.rows[i].enabled)
                    } else {
                        (cur + 1..n).find(|&i| self.rows[i].enabled)
                    };
                    if let Some(i) = next {
                        self.sel = Some(i);
                        if let Act::Map(f) = &self.rows[i].act {
                            self.set.map = f.clone();
                        }
                        self.refresh(form, res);
                    }
                }
            }
            _ => {}
        }
        None
    }

    fn field_mut(&mut self, f: Field) -> &mut String {
        match f {
            Field::Kit => &mut self.kit_edit,
            Field::LanIp => &mut self.set.lan_ip,
            Field::Title => &mut self.title,
            Field::Pass => &mut self.pass,
            Field::Chat => &mut self.chat,
            Field::RoomPass => &mut self.room_pass,
            Field::GenSeed => &mut self.gen_seed,
            Field::Rgb => &mut self.color_hex,
        }
    }

    /// Выбранная комната сервера идёт боем, и для неё запомнен жетон нашего места: «В БОЙ».
    fn back_to_battle(&self) -> bool {
        let (Act::Room(id), Some(l)) = (self.sel_act(), self.lobby.as_ref()) else {
            return false;
        };
        l.rooms.iter().any(|r| r.id == id && r.in_battle()) && l.has_kept_seat(id)
    }

    /// Окна для главного меню, накопленные вне кадра.
    pub fn take_notice(&mut self) -> Option<String> {
        self.notices.pop().map(|n| glyphs(&n))
    }
}

fn take_clicks(f: &mut Form) -> Vec<String> {
    let mut out = Vec::new();
    f.events.retain(|e| match e {
        crate::forms::Event::Click(n) => {
            out.push(n.clone());
            false
        }
        crate::forms::Event::Sound(_) => true,
    });
    out
}

/// Приоритет поиска задан комплектом поставки и переменными среды.
fn kit_notice(saved: Option<&Path>, kit: &Kit) -> Option<String> {
    let saved = saved.filter(|p| *p != kit.root)?;
    Some(format!(
        "Вместо сохранённой папки MatrixNet «{}» открыта «{}». Проверьте папку перед запуском боя или записи.",
        saved.display(),
        kit.root.display()
    ))
}

/// Открыть комплект и убрать старые случайные и полученные карты сверх 20 — как лаунчер при каждой загрузке списка карт. Не открылся комплект или идёт проверка —
/// ничего не удаляется; не прочиталась запись боя — уборка откладывается ([`kit::prune_gen_maps`]).
fn open_kit(root: &Path) -> Result<Kit, String> {
    let mut kit = Kit::open(root)?;
    if cfg!(test) {
        return Ok(kit);
    }
    let dirs = crate::matrixnet::replays::dirs(engine::out_dir().map(|d| d.join("replays")), root);
    let gone = kit::prune_gen_maps(root, &dirs);
    if gone > 0 {
        println!(
            "мультиплеер: удалено старых случайных и полученных карт {gone} (остаются {} новых и те, что названы \
             записями боёв)",
            kit::KEEP_GEN_MAPS
        );
        kit.rescan();
    }
    Ok(kit)
}

/// Ключ картинки страницы: эмблема вместо карты.
const EMBLEM: &str = "*emblem";

/// Эмблема 145×145 главной и LAN: портрет базы роботов из атласа интерфейса боя игры
/// (`Matrix\IFace\interface3.png` в `robots.pkg`: ячейки 149×117, вторая в верхнем ряду — база), середина
/// 117×117, увеличенная до рамки.
const EMBLEM_ATLAS: &str = "Matrix\\IFace\\interface3.png";
const EMBLEM_RECT: (u32, u32, u32) = (149 + 16, 0, 117);

fn emblem(res: &Res) -> Option<Rgba> {
    let bytes = res.read_path(EMBLEM_ATLAS)?;
    let im = mv_media::decode(EMBLEM_ATLAS, &bytes).ok()?;
    let raw = image::RgbaImage::from_raw(im.w, im.h, im.px)?;
    let (x, y, s) = EMBLEM_RECT;
    if x + s > raw.width() || y + s > raw.height() {
        return None;
    }
    let sq = image::imageops::crop_imm(&raw, x, y, s, s).to_image();
    let mut px =
        image::imageops::resize(&sq, 145, 145, image::imageops::FilterType::Lanczos3).into_raw();
    for a in px.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    Some(Rgba { w: 145, h: 145, px })
}

/// Рамка миниатюры строки — из игры, в атласе A рамки нет (в B и C есть, код возьмёт её сам: [`framed`]): рамка
/// картинки карты окна `Bm.FormLoadRobot.2BG` ([`PIC_FRAME`]),
/// сжатая девятью частями до [`ROW_PIC`]: уголки 8×8 как есть, края — чистый срез рамки, середина — шум подложки.
fn row_frame(bg: &Rgba) -> Option<Rgba> {
    let (x0, y0, s) = PIC_FRAME;
    if bg.w < x0 + s || bg.h < y0 + s {
        return None;
    }
    let (n, c) = (ROW_PIC as u32, 8);
    let src = |t: u32| -> u32 {
        if t < c {
            t
        } else if t >= n - c {
            s - (n - t)
        } else {
            // Края — срез на 20-й точке (там нет уголков и меток), середина — шум как есть.
            20 + (t - c)
        }
    };
    let mut px = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (sx, sy) = (x0 + src(x), y0 + src(y));
            let i = ((sy * bg.w + sx) * 4) as usize;
            px.extend_from_slice(&bg.px[i..i + 3]);
            px.push(255);
        }
    }
    Some(Rgba { w: n, h: n, px })
}

/// Картинка строки в рамке атласа: картинка карты — в прозрачной середине рамки (`ThumbHole`), рамка поверх.
fn framed(frame: &Rgba, hole: [u32; 4], thumb: Option<&Rgba>) -> Rgba {
    let mut out = image::RgbaImage::new(frame.w, frame.h);
    let [l, t, r, b] = hole;
    let (iw, ih) = (frame.w.saturating_sub(l + r), frame.h.saturating_sub(t + b));
    if let Some(th) = thumb
        && iw > 0
        && ih > 0
        && let Some(raw) = image::RgbaImage::from_raw(th.w, th.h, th.px.clone())
    {
        let small = image::imageops::resize(&raw, iw, ih, image::imageops::FilterType::Triangle);
        image::imageops::overlay(&mut out, &small, i64::from(l), i64::from(t));
    }
    if let Some(f) = image::RgbaImage::from_raw(frame.w, frame.h, frame.px.clone()) {
        image::imageops::overlay(&mut out, &f, 0, 0);
    }
    Rgba {
        w: frame.w,
        h: frame.h,
        px: out.into_raw(),
    }
}

/// Картинка строки: рамка и внутри неё картинка карты ([`ROW_PIC_IN`] от (3, 3)); без рамки — тёмный квадрат.
fn row_pic(frame: Option<&Rgba>, thumb: Option<&Rgba>) -> Rgba {
    let n = ROW_PIC as u32;
    let mut out = frame.cloned().unwrap_or_else(|| Rgba {
        w: n,
        h: n,
        px: [4, 18, 28, 255].repeat((n * n) as usize),
    });
    if let Some(t) = thumb
        && let Some(raw) = image::RgbaImage::from_raw(t.w, t.h, t.px.clone())
    {
        let small = image::imageops::resize(
            &raw,
            ROW_PIC_IN,
            ROW_PIC_IN,
            image::imageops::FilterType::Triangle,
        );
        for (x, y, p) in small.enumerate_pixels() {
            let i = (((y + 3) * n + x + 3) * 4) as usize;
            out.px[i..i + 3].copy_from_slice(&p.0[..3]);
            out.px[i + 3] = 255;
        }
    }
    out
}

fn load_picture(res: &Res, file: &str) -> Option<Rgba> {
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    if stem.contains(['\\', '/', ':']) {
        return None;
    }
    let path = format!("Matrix\\Map\\{stem}.jpg");
    let bytes = res.read_path(&path)?;
    let im = mv_media::decode(&path, &bytes).ok()?;
    let raw = image::RgbaImage::from_raw(im.w, im.h, im.px)?;
    let raw = if (raw.width(), raw.height()) == (145, 145) {
        raw
    } else {
        image::imageops::resize(&raw, 145, 145, image::imageops::FilterType::Triangle)
    };
    let mut px = raw.into_raw();
    for a in px.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    Some(Rgba { w: 145, h: 145, px })
}
