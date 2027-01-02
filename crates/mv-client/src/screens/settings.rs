use crate::forms::{Event, Form, Kind, NodeId, Rect, build, res::Res};
use mv_data::cfg::Cfg;
use mv_media::aft::{self, Font};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Пункты, которые движок применяет сам: значения из `CFG.TXT` своей папки, затем шаблона установки, затем
/// встроенные умолчания пунктов.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Live {
    pub shot_type: i32,
    pub shot_quality: u8,
    pub show_fps: bool,
    pub bg_image: bool,
    pub anim_menu_ship: bool,
    pub anim_gov: i32,
    pub anim_star: bool,
    space_image: i32,
    pub bgo: (u32, u64),
    pub sputnik_show: bool,
    pub comet: i32,
    pub wind: i32,
    pub planet_clouds: bool,
    pub planet_atm: bool,
    pub anim_main_fon: bool,
    pub dynamic_tips_pos: bool,
    pub hardware_render: bool,
    pub refresh_hz: u32,
    pub vsync: bool,
    pub triple: bool,
    pub frame_limit: bool,
    pub caption: bool,
    pub position: Option<(i32, i32)>,
    /// Яркость и контрастность, положения ползунков.
    pub gamma: [i32; 2],
    pub system_mouse: bool,
    /// «Звуки», «Музыка» — вкл/выкл.
    pub sound: bool,
    /// «Звуки в космосе» — при воспроизведении событий плёнки.
    pub sound_space: bool,
    pub music: bool,
    /// Громкость, 0…100 (сразу).
    pub sound_volume: i32,
    pub music_volume: i32,
    /// «Скорость скроллинга» `ScrollStep`, 1…80.
    pub scroll_step: i32,
    /// «Автоцентрирование камеры на корабль» `ViewFollowShip`.
    pub follow: bool,
    pub shade_action_circle: bool,
    pub view_path_length: bool,
    /// «Отображение траекторий» `MvPaths`: пути посадки и прыжка — как корабль полетит на деле.
    pub actual_paths: bool,
    pub action_double_click: bool,
    /// «Проигрывать заставки» (`SkipIntro` наоборот) и «Проигрывать фильмы» (`SkipVideo` наоборот).
    pub intro: bool,
    pub video: bool,
    /// «Дополнительные слоты под быстрое сохранение» `QuickSaveExtraSlots`, 0…9.
    pub quick_slots: u8,
    /// «История полетов (дни)» `CountFilmSave`, ≥ 1.
    pub film_days: usize,
    /// Шлейфы по ShipTail (никто, игроки, все).
    pub ship_tail: u8,
    /// «Музыка в космосе» `MusicInSpace`, «на планетах и базах» `MusicInPlanet`, «в гиперпространстве» `MusicInHyper`: выключена — на этом месте музыка затихает.
    pub music_space: bool,
    pub music_planet: bool,
    pub music_hyper: bool,
    pub music_arcade: bool,
    pub arcade_fire: u8,
    /// Бой из меню: время без ввода до автопилота и запрет его автоматического включения.
    pub autopilot_after_s: u32,
    pub autopilot_disabled: bool,
    /// «Анимация ангара» `AnimHangar`: при входе в ангар — звук `Sound.HangarOpen`.
    pub anim_hangar: bool,
    /// «Анимированный переход между экранами» `AnimChangeForm`: шторки панели загрузки едут, если мод их добавил; выключено — как без шторок.
    pub anim_change_form: bool,
    /// «Анимация оборудования» `AnimItem`: анимации значков магазина снаряжения и их «показ».
    pub anim_item: bool,
    /// «Анимация кораблей» `AnimShipFull`: «Сокращенная» (0) — станции статичной картинкой `ImageI`, переход военной
    /// базы прозрачностью.
    pub anim_ship: bool,
    /// Правая кнопка по кораблю: 0 — скан, 1 — разговор, 2 — приказ по кругу.
    pub right_click_ship: i32,
    /// «Приказ по умолчанию» `DefaultOrder`: 0 — по отношению, 1 — атака, 2 — «рядом», 3 — «на
    /// дистанции выстрела».
    pub default_order: i32,
    /// «Пошаговые сохранения» `TurnSaveStep`: своему серверу.
    pub turn_save: u32,
    /// «Шрифт в диалогах» `FontDialog`: 0 маленький … 3+ огромный.
    pub font_dialog: i32,
    /// «Шрифт в квестах» `FontQuest`: то же правило, текстовый квест.
    pub font_quest: i32,
    /// «Шрифт на гала-карте» `FontGalaxy`: имена звёзд карты галактики.
    pub font_galaxy: i32,
    /// «Скорость плёнки» `FilmSpeed`, 0…3 — поправка тика плёнки суток ([`mv_film::act_tick_ms`]).
    pub film_speed: i32,
    /// «Сглаживание маленьких шрифтов» `FontSmooth` — подмена шрифтов надписей.
    pub font_smooth: bool,
    /// «Использовать столы в правительстве» `UseTablesForGov`: при HD-экране — классический портрет
    /// со столом вместо HD-портрета.
    pub tables_gov: bool,
    /// «Таймер завершения хода» `MvTurnTimer` (вкладка «Мультиплеер»), секунд; 0 — без таймера.
    pub turn_timer_s: u32,
    pub private_treasury: bool,
    /// «Склад» `MvPrivateStorage`: личный при создании или загрузке следующей партии.
    pub private_storage: bool,
    /// «Звёздные карты» `MvPrivateMaps`: личные при создании или загрузке следующей партии.
    pub private_maps: bool,
    /// «Прогресс исследования планет» `MvPrivateSurvey` и «Зонды и находки» `MvPrivateProbes`:
    /// индивидуальный и приватные — при создании или загрузке следующей партии.
    pub private_survey: bool,
    pub private_probes: bool,
    /// «Переход на сторону пиратов» `MvPrivateClanSide` и «Прогресс сюжета пиратов» `MvPrivateClanStory`:
    /// у каждого игрока свои — при создании или загрузке следующей партии.
    pub private_clan_side: bool,
    pub private_clan_story: bool,
    /// «Штраф за гибель» `MvDeathPenalty` 1…6, 6 — «спасательная капсула»: при создании или загрузке
    /// следующей партии ([`Live::death`]).
    pub death_penalty: u8,
    pub capsule_days: u16,
    /// «Чат партии» `MvChat`.
    pub chat: bool,
    /// «Кнопка отчёта об ошибке» `MvBugButton`: язычок с жуком у края космоса.
    pub bug_button: bool,
    pub camera_zoom: bool,
    pub gpu: i32,
    pub small_textures: bool,
    /// «Журналы планетарных боёв на сервер» `MvBattleLogs`; `None` — ключа нет:
    /// прежний выбор экрана боёв ([`battle_logs`]).
    pub battle_logs: Option<bool>,
    /// «Игроков в партии» `MvMaxPlayers`: в сети не больше; при создании и загрузке своей партии.
    pub max_players: u32,
    /// «Планетарные бои» `MvRobotPvp` и «Аркадные бои» `MvArcadePvp`: PvP вместо кооператива.
    pub robot_pvp: bool,
    pub arcade_pvp: bool,
    /// «Награда планетарных боёв» `MvRobotReward`: x число участников матча.
    pub robot_scale: bool,
    /// Участие в планетарных боях, текстовых квестах и боях аркады `MvJoinRobot`, `MvJoinQuest`, `MvJoinArcade`: 0 — индивидуальное, 1 — принудительное, 2 — по желанию.
    pub robot_join: mv_proto::JoinMode,
    pub quest_join: mv_proto::JoinMode,
    pub arcade_join: mv_proto::JoinMode,
    /// «Утверждение ответа в текстовых квестах» `MvQuestVote`: абсолютным большинством, иначе — когда
    /// проголосовали все.
    pub quest_majority: bool,
    /// «Штраф за смерть в тюрьме» `MvPrisonFine`: размером с залог, иначе без штрафа.
    pub prison_fine: bool,
    /// «Разрешение» `VideoMode`: ширина и высота; `(0, 0)` — «Авто». С запуска.
    pub video_mode: (i32, i32),
    /// «Оконный режим» `Window`; нет — во весь экран. С запуска.
    pub window: bool,
    /// «Анимация капитанов» `AnimCaptain`: выключена — портреты капитанов только первым кадром.
    pub anim_captain: bool,
    /// «Автозакрытие формы при клике за ее пределами» `ClickAutoCloseForm`: экран корабля,
    /// карта галактики и рейтинг закрываются щелчком вне окна.
    pub click_close: bool,
    /// «Затенять задний план» `BackgroundShade` и «Задний план в оттенках серого» `BackgroundGrayscale`: снимок под окном — каждый канал `c div 2`, затем в серое.
    pub bg_shade: bool,
    pub bg_gray: bool,
    /// Такт прокрутки карты стрелками и у края экрана `ScrollTime`, мс.
    pub scroll_time: u32,
    /// Стиль планетного квеста `PQuestStyle` и «листание» `PQuestAnim`.
    pub pquest_style: i32,
    pub pquest_anim: bool,
    /// «Количество результатов поиска в ЦР» `MaxSearchResult`, 1…100.
    pub max_search: u32,
    /// «Режим ходов» `MvTurnMode`: `true` — «непрерывно», иначе «по готовности».
    pub continuous: bool,
    /// «Скорость по умолчанию» `MvDaySpeed` непрерывных ходов: мс на сутки (деления [`DAY_STEPS`]); 0 — «Макс».
    pub day_speed_ms: u32,
}

/// Шаг и предел таймера хода, секунд.
pub const TURN_TIMER_STEP: i32 = 5;
pub const TURN_TIMER_MAX: i32 = 600;

/// Таймер хода партии (вкладка «Мультиплеер»): ручка своего сервера у хоста; у вошедшего — признак и значение хоста.
#[derive(Default)]
struct PartyCfg {
    /// Изменение пароля действительно только до сброса этого подключения.
    pending_lock: Option<String>,
    knob: Option<Arc<AtomicU64>>,
    chat_knob: Option<Arc<std::sync::atomic::AtomicBool>>,
    joined: bool,
    /// Вошедший — сам хозяин партии: вернулся в неё после обрыва или через «ВОЙТИ» (`mv_proto::Flow::owner`).
    owner: bool,
    host_ms: Option<u64>,
    host_chat: Option<bool>,
    host_private_treasury: bool,
    host_private_storage: bool,
    host_private_maps: bool,
    host_private_survey: bool,
    host_private_probes: bool,
    host_private_clan: (bool, bool),
    /// Правило гибели партии хоста, у вошедшего.
    host_death: Option<(u8, bool, u16)>,
    /// Ручка режима ходов своего сервера.
    flow_knob: Option<Arc<AtomicU64>>,
    /// Режим ходов партии от сервера, у вошедшего: непрерывно с этой скоростью; `Some(None)` — по готовности.
    host_flow: Option<Option<mv_proto::DaySpeed>>,
    /// Ручка боёв партии своего сервера.
    battle_knob: Option<Arc<std::sync::atomic::AtomicU32>>,
    /// Бои партии и предел игроков хоста, у вошедшего.
    host_battle: Option<(mv_proto::ActivityRules, u32)>,
}

static PARTY: Mutex<Option<PartyCfg>> = Mutex::new(None);

fn party_with<T>(f: impl FnOnce(&mut PartyCfg) -> T) -> Option<T> {
    let mut g = PARTY.lock().ok()?;
    Some(f(g.get_or_insert_with(PartyCfg::default)))
}

/// Партия кончилась (переход меню ↔ игра): вкладка снова своя.
pub fn party_reset() {
    let _ = party_with(|p| *p = PartyCfg::default());
}

/// Своя партия («Новая игра», «Загрузить»): таймер своего сервера — ручка `knob` (мс, 0 — нет), чат — `chat`, режим
/// ходов — `flow`.
pub fn party_host(
    knob: Arc<AtomicU64>,
    chat: Arc<std::sync::atomic::AtomicBool>,
    flow: Arc<AtomicU64>,
    battle: Arc<std::sync::atomic::AtomicU32>,
) {
    let _ = party_with(|p| {
        *p = PartyCfg {
            knob: Some(knob),
            chat_knob: Some(chat),
            flow_knob: Some(flow),
            battle_knob: Some(battle),
            ..PartyCfg::default()
        }
    });
}

/// Бои партии и предел игроков от сервера: у вошедшего вкладка показывает значения хоста.
pub fn party_seen_battle(b: mv_proto::ActivityRules, max_players: u32) {
    let _ = party_with(|p| p.host_battle = Some((b, max_players)));
}

/// Бои своей партии, с которыми хост запускает сервер или создаёт комнату хаба.
pub fn battle_pvp() -> mv_proto::ActivityRules {
    let l = live();
    mv_proto::ActivityRules {
        robot: l.robot_pvp,
        arcade: l.arcade_pvp,
        robot_scale: l.robot_scale,
        robot_join: l.robot_join,
        quest_join: l.quest_join,
        arcade_join: l.arcade_join,
        quest_majority: l.quest_majority,
        prison_fine: l.prison_fine,
    }
}

/// Режим ходов партии от сервера: у вошедшего вкладка показывает значения хоста.
pub fn party_seen_flow(mode: Option<mv_proto::DaySpeed>) {
    let _ = party_with(|p| p.host_flow = Some(mode));
}

/// Хозяин ли партии этот игрок — по `mv_proto::Flow`: пароль партии меняет он, каким бы путём ни вошёл.
pub fn party_seen_owner(owner: bool) {
    let _ = party_with(|p| p.owner = owner);
}

/// Деление «Скорости по умолчанию» для срока суток: ближайшее по логарифму; «Макс» — последнее.
fn day_step_of(s: mv_proto::DaySpeed) -> i32 {
    if s.max {
        return DAY_STEPS.len() as i32 - 1;
    }
    let ln = |ms: u64| (ms.max(1) as f64).ln();
    DAY_STEPS[..DAY_STEPS.len() - 1]
        .iter()
        .enumerate()
        .min_by(|a, b| {
            let (da, db) = ((ln(*a.1) - ln(s.ms)).abs(), (ln(*b.1) - ln(s.ms)).abs());
            da.total_cmp(&db)
        })
        .map_or(3, |(i, _)| i as i32)
}

/// Чат партии от сервера (`ChatLog`): у вошедшего вкладка показывает значение хоста.
pub fn party_seen_chat(on: bool) {
    let _ = party_with(|p| p.host_chat = Some(on));
}

/// Значение чата хоста для вкладки вошедшего; не вошедший — `None`.
fn party_locked_chat() -> Option<bool> {
    party_with(|p| p.joined.then(|| p.host_chat.unwrap_or(true))).flatten()
}

/// Вошёл в чужую партию («Войти»): вкладка показывает значение хоста без выбора.
pub fn party_join() {
    let _ = party_with(|p| {
        *p = PartyCfg {
            joined: true,
            ..PartyCfg::default()
        }
    });
}

/// Правило гибели партии от сервера: у вошедшего вкладка показывает значение хоста.
pub fn party_seen_death(rule: (u8, bool, u16)) {
    let _ = party_with(|p| p.host_death = Some(rule));
}

/// Вошедший видит режим загруженной партии, настройка его следующих партий не меняется.
pub fn party_seen_treasury(private: bool) {
    let _ = party_with(|p| p.host_private_treasury = private);
}

/// Склад загруженной партии у вошедшего — значение хоста; своя настройка не меняется.
pub fn party_seen_storage(private: bool) {
    let _ = party_with(|p| p.host_private_storage = private);
}

/// Звёздные карты загруженной партии у вошедшего — значение хоста; своя настройка не меняется.
pub fn party_seen_maps(private: bool) {
    let _ = party_with(|p| p.host_private_maps = private);
}

/// Прогресс исследования планет и зонды с находками загруженной партии у вошедшего — значения хоста; свои
/// настройки не меняются.
pub fn party_seen_survey(survey: bool, probes: bool) {
    let _ = party_with(|p| (p.host_private_survey, p.host_private_probes) = (survey, probes));
}

/// Переход на сторону пиратов и прогресс сюжета клана загруженной партии у вошедшего — значения хоста.
pub fn party_seen_clan(side: bool, story: bool) {
    let _ = party_with(|p| p.host_private_clan = (side, story));
}

/// Таймер хода партии от сервера (`Welcome`, `Waiting`).
pub fn party_seen(ms: Option<u64>) {
    let _ = party_with(|p| p.host_ms = ms);
}

/// Режим ходов своей партии, с которым хост запускает сервер или создаёт комнату хаба: непрерывно с
/// этой скоростью; `None` — «по готовности».
/// Пункт «спасательная капсула» штрафа за гибель: гибель без штрафа, но пилота должны привезти.
const DEATH_CAPSULE: u8 = 6;

pub fn death_option((penalty, capsule): (u8, bool)) -> u8 {
    match (penalty, capsule) {
        (0 | 2, true) => DEATH_CAPSULE,
        (0, false) => 2,
        (n, _) => n.min(5),
    }
}

impl Live {
    /// Штраф за гибель своей партии для сервера: номер 1…5 и капсула.
    pub fn death(&self) -> (u8, bool) {
        match self.death_penalty {
            DEATH_CAPSULE => (2, true),
            n => (n, false),
        }
    }
}

/// Прежняя строка «Капсула: да» (`MvDeathCapsule`) при гибели без штрафа — это нынешний шестой пункт. При штрафах 3 и 4
/// остаётся штраф: его игрок выбрал сам.
fn old_capsule(option: i32, text: &str, template: &str) -> i32 {
    let on = get(text, "MvDeathCapsule")
        .or_else(|| get(template, "MvDeathCapsule"))
        .is_some_and(truthy);
    if option == 2 && on {
        i32::from(DEATH_CAPSULE)
    } else {
        option
    }
}

fn rule_summary(continuous: bool, (penalty, capsule, days): (u8, bool, u16)) -> String {
    let mode = if continuous {
        "непрерывно"
    } else {
        "по ходам"
    };
    let death = match death_option((penalty, capsule)) {
        1 => "откат",
        3 => "деньги и износ",
        4 => "потеря корабля",
        5 => "потеря героя",
        DEATH_CAPSULE => "спасательная капсула",
        _ => "без штрафа",
    };
    let rescue = match (penalty, capsule, days) {
        (0 | 2, true, 0) => " без срока".to_owned(),
        (0 | 2, true, n) => format!(" до {n} сут."),
        (3 | 4, true, 0) => " / капсула без срока".to_owned(),
        (3 | 4, true, n) => format!(" / капсула до {n} сут."),
        _ => String::new(),
    };
    format!("{mode} / {death}{rescue}")
}

/// Загруженная партия наследует параметры запускающего хоста, файл при чтении не меняется.
pub(super) fn load_rules() -> String {
    let l = live();
    let (penalty, capsule) = l.death();
    rule_summary(l.continuous, (penalty, capsule, l.capsule_days))
}

pub fn continuous() -> Option<mv_proto::DaySpeed> {
    let l = live();
    l.continuous.then(|| mv_proto::DaySpeed {
        ms: if l.day_speed_ms == 0 {
            mv_proto::DAY_MS_DEFAULT
        } else {
            u64::from(l.day_speed_ms)
        },
        max: l.day_speed_ms == 0,
    })
}

/// Таймер хода своей партии (мс), с которым хост запускает сервер; 0 в настройке — `None`.
pub fn turn_timer_ms() -> Option<u64> {
    let s = live().turn_timer_s;
    (s > 0).then_some(u64::from(s) * 1000)
}

/// Значение хоста для вкладки вошедшего, позиция ползунка; не вошедший — `None`.
fn party_locked() -> Option<i32> {
    party_with(|p| {
        p.joined.then(|| {
            let s = p.host_ms.map_or(0, |ms| (ms / 1000) as i32);
            (s / TURN_TIMER_STEP).clamp(0, TURN_TIMER_MAX / TURN_TIMER_STEP)
        })
    })
    .flatten()
}

/// После «Применить» у хоста — новый таймер своему серверу сразу.
fn party_apply() {
    let ms = turn_timer_ms().unwrap_or(0);
    let chat = live().chat;
    let _ = party_with(|p| {
        if let Some(k) = &p.knob {
            k.store(ms, Ordering::Relaxed);
        }
        if let Some(k) = &p.chat_knob {
            k.store(chat, Ordering::Relaxed);
        }
        // Бои партии — с ближайшего боя.
        if let Some(k) = &p.battle_knob {
            k.store(battle_pvp().bits(), Ordering::Relaxed);
        }
        // Режим ходов посреди своей партии: включён — партия встаёт на паузу с этой скоростью; новая скорость по
        // умолчанию идущий режим не трогает (`mv_server::flow::FlowRun::set_mode`).
        if let Some(k) = &p.flow_knob {
            k.store(
                mv_server::flow::knob_encode(continuous()),
                Ordering::Relaxed,
            );
        }
    });
}

/// Шрифт текста диалогов и квестов по настройке `FontDialog` / `FontQuest`: 0 — `Font.2Normal`, 1 —
/// `Font.Verdana11`, 2 — `Font.Verdana12`, 3 и больше — `Font.Verdana13`. При 0 надпись рисуется с подменой
/// `FontSmooth` ([`smooth_font`]).
/// Подмена шрифта надписи по `FontSmooth`: включена —
/// `Font.2Small`, `2SmallBold`, `2Normal`, `2NormalBold` → `Font.Verdana8`, `Verdana8bold`, `Verdana9`, `Verdana9bold`;
/// выключена — наоборот. Прочие шрифты — как есть.
pub fn smooth_font(key: &str, smooth: bool) -> &str {
    const PAIRS: [(&str, &str); 4] = [
        ("Font.2Small", "Font.Verdana8"),
        ("Font.2SmallBold", "Font.Verdana8bold"),
        ("Font.2Normal", "Font.Verdana9"),
        ("Font.2NormalBold", "Font.Verdana9bold"),
    ];
    for (plain, sm) in PAIRS {
        if smooth && key == plain {
            return sm;
        }
        if !smooth && key == sm {
            return plain;
        }
    }
    key
}

pub fn dialog_font_of(v: i32) -> &'static str {
    match v {
        i32::MIN..=0 => "Font.2Normal",
        1 => "Font.Verdana11",
        2 => "Font.Verdana12",
        _ => "Font.Verdana13",
    }
}

pub fn dialog_font() -> &'static str {
    dialog_font_of(live().font_dialog)
}

/// Шрифт текстового квеста по `FontQuest` ([`dialog_font_of`]): абзацы и ответы.
pub fn quest_font() -> &'static str {
    dialog_font_of(live().font_quest)
}

/// Шрифт имён звёзд карты галактики по `FontGalaxy`: 1 `2Ranger`, 2 `2Mini`, 3 `2Small`, 4 `2SmallBold`,
/// 5 `2Normal`, 6 и любое другое — `2NormalBold`.
pub fn galaxy_font_of(v: i32) -> &'static str {
    match v {
        1 => "Font.2Ranger",
        2 => "Font.2Mini",
        3 => "Font.2Small",
        4 => "Font.2SmallBold",
        5 => "Font.2Normal",
        _ => "Font.2NormalBold",
    }
}

/// Шрифт имён звёзд по текущей настройке ([`galaxy_font_of`]).
pub fn galaxy_font() -> &'static str {
    galaxy_font_of(live().font_galaxy)
}

/// Папка установки (шаблон `CFG.TXT`) и прочитанные значения.
static LIVE: Mutex<Option<(Option<PathBuf>, Live)>> = Mutex::new(None);

/// Значения пунктов из текста своей папки `own` и шаблона `template`.
pub fn live_from(own: Option<&str>, template: &str) -> Live {
    let text = own.unwrap_or(template);
    // Скрытые пункты `CFG.TXT` (их нет на вкладках): число или признак, иначе `def`.
    let hidden = |key: &str, def: i32| -> i32 {
        match get(text, key).or_else(|| get(template, key)).map(str::trim) {
            Some(v) if v.chars().any(|c| c.is_ascii_digit()) => digits(v),
            Some(v) if truthy(v) => 1,
            Some("False" | "false" | "FALSE" | "No" | "no") => 0,
            _ => def,
        }
    };
    let val = |key: &str| -> i32 {
        let Some(d) = [MAIN, GRAPH, SOUND, MULTI]
            .iter()
            .flat_map(|g| g.iter())
            .find(|d| d.key == key)
        else {
            return 0;
        };
        get(text, key)
            .or_else(|| get(template, key))
            .map_or(d.def, |v| read(d, v))
    };
    Live {
        gamma: [val("Brightness"), val("Contrast")],
        shot_type: hidden("ScreenShotType", 1),
        shot_quality: val("ScreenShotQuality").clamp(0, 100) as u8,
        show_fps: val("ShowFPS") != 0,
        bg_image: val("BGImage") != 0,
        anim_menu_ship: val("AnimMenuShip") != 0,
        anim_gov: val("AnimGov").clamp(0, 2),
        anim_star: val("AnimStar") != 0,
        space_image: val("SpaceImage").clamp(0, 2),
        bgo: (
            hidden("BGOCount", 50).max(0) as u32,
            hidden("BGOTime", 300).max(1) as u64,
        ),
        sputnik_show: val("SputnikShow") != 0,
        comet: val("Comet").clamp(0, 2),
        wind: val("Wind").clamp(0, 2),
        planet_clouds: val("PlanetClouds") != 0,
        planet_atm: val("PlanetAtm") != 0,
        anim_main_fon: val("AnimMainFon") != 0,
        dynamic_tips_pos: val("DynamicTipsPos") != 0,
        hardware_render: val("HardwareRender") != 0,
        system_mouse: val("ShowSystemMouse") != 0,
        sound: val("Sound") != 0,
        sound_space: val("SoundInSpace") != 0,
        music: val("Music") != 0,
        sound_volume: val("SoundVolume").clamp(0, 100),
        music_volume: val("MusicVolume").clamp(0, 100),
        scroll_step: val("ScrollStep").clamp(1, 80),
        follow: val("ViewFollowShip") != 0,
        shade_action_circle: val("CircleAction") != 0,
        view_path_length: val("ViewPathLength") != 0,
        actual_paths: val("MvPaths") != 0,
        action_double_click: val("ActionDoubleClick") != 0,
        intro: val("SkipIntro") != 0,
        video: val("SkipVideo") != 0,
        quick_slots: val("QuickSaveExtraSlots").clamp(0, 9) as u8,
        ship_tail: val("ShipTail").clamp(0, 2) as u8,
        film_days: val("CountFilmSave").max(1) as usize,
        music_space: val("MusicInSpace") != 0,
        music_planet: val("MusicInPlanet") != 0,
        music_hyper: val("MusicInHyper") != 0,
        music_arcade: match val("MvMusicArcade") {
            1 => true,
            2 => false,
            _ => val("MusicInHyper") != 0,
        },
        arcade_fire: val("MvArcadeFire").clamp(0, 2) as u8,
        autopilot_after_s: hidden("ChangeAutoPilot", 4).clamp(2, 20) as u32,
        autopilot_disabled: val("DisableAutoPilot") != 0,
        anim_hangar: val("AnimHangar") != 0,
        anim_change_form: val("AnimChangeForm") != 0,
        anim_item: val("AnimItem") != 0,
        anim_ship: val("AnimShipFull") != 0,
        right_click_ship: val("RightClickOnShip"),
        default_order: val("DefaultOrder"),
        turn_save: val("TurnSaveStep").clamp(0, 365) as u32,
        font_dialog: val("FontDialog").max(0),
        font_quest: val("FontQuest").max(0),
        font_galaxy: val("FontGalaxy"),
        film_speed: val("FilmSpeed").clamp(0, 3),
        font_smooth: val("FontSmooth") != 0,
        tables_gov: val("UseTablesForGov") != 0,
        turn_timer_s: (val("MvTurnTimer").clamp(0, TURN_TIMER_MAX / TURN_TIMER_STEP)
            * TURN_TIMER_STEP) as u32,
        private_treasury: val("MvPrivateTreasury") != 0,
        private_storage: val("MvPrivateStorage") != 0,
        private_maps: val("MvPrivateMaps") != 0,
        private_survey: val("MvPrivateSurvey") != 0,
        private_probes: val("MvPrivateProbes") != 0,
        private_clan_side: val("MvPrivateClanSide") != 0,
        private_clan_story: val("MvPrivateClanStory") != 0,
        death_penalty: old_capsule(val("MvDeathPenalty"), text, template)
            .clamp(1, i32::from(DEATH_CAPSULE)) as u8,
        capsule_days: val("MvCapsuleDays").clamp(0, 365) as u16,
        chat: val("MvChat") != 0,
        bug_button: val("MvBugButton") != 0,
        camera_zoom: val("MvCameraZoom") != 0,
        gpu: val("MvGpu"),
        small_textures: val("MvSmallTextures") != 0,
        battle_logs: get(text, "MvBattleLogs")
            .or_else(|| get(template, "MvBattleLogs"))
            .map(|_| val("MvBattleLogs") != 0),
        max_players: mv_proto::max_players(val("MvMaxPlayers").max(0) as u32),
        robot_pvp: val("MvRobotPvp") != 0,
        arcade_pvp: val("MvArcadePvp") != 0,
        robot_scale: val("MvRobotReward") != 0,
        robot_join: mv_proto::JoinMode::from_code(val("MvJoinRobot").max(0) as u32),
        quest_join: mv_proto::JoinMode::from_code(val("MvJoinQuest").max(0) as u32),
        arcade_join: mv_proto::JoinMode::from_code(val("MvJoinArcade").max(0) as u32),
        quest_majority: val("MvQuestVote") != 0,
        prison_fine: val("MvPrisonFine") != 0,
        video_mode: get(text, "VideoMode")
            .or_else(|| get(template, "VideoMode"))
            .map_or((0, 0), mode_pair),
        window: val("Window") != 0,
        refresh_hz: get(text, "VideoMode")
            .or_else(|| get(template, "VideoMode"))
            .and_then(|s| s.split(',').nth(2)?.trim().parse().ok())
            .unwrap_or(0),
        vsync: val("VSync") != 0,
        triple: hidden("DisableTripleBuffer", 0) == 0,
        frame_limit: hidden("DisableFrameLimit", 0) == 0,
        caption: hidden("ShowCaption", 1) != 0,
        position: get(text, "OverrideWindowPosition")
            .or_else(|| get(template, "OverrideWindowPosition"))
            .and_then(|s| {
                let (x, y) = s.split_once(',')?;
                Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
            }),
        anim_captain: val("AnimCaptain") != 0,
        click_close: val("ClickAutoCloseForm") != 0,
        bg_shade: val("BackgroundShade") != 0,
        bg_gray: val("BackgroundGrayscale") != 0,
        scroll_time: hidden("ScrollTime", 20).clamp(1, 1000) as u32,
        pquest_style: hidden("PQuestStyle", 0),
        pquest_anim: hidden("PQuestAnim", 1) != 0,
        max_search: val("MaxSearchResult").clamp(1, 100) as u32,
        continuous: val("MvTurnMode") != 0,
        day_speed_ms: DAY_STEPS[(val("MvDaySpeed").max(0) as usize).min(DAY_STEPS.len() - 1)]
            as u32,
    }
}

fn low_graphics(template: &str) -> String {
    // Только графика космоса и меню. Разрешение, язык и звук остаются
    // пользовательскими. Каждый пункт можно включить по отдельности.
    let vals = [
        "AnimMainFon",
        "AnimMenuShip",
        "AnimShipFull",
        "AnimStar",
        "SpaceImage",
        "SputnikShow",
        "PlanetClouds",
        "PlanetAtm",
        "MvSmallTextures",
    ]
    .into_iter()
    .filter_map(|k| {
        let def = GRAPH.iter().chain(MAIN).find(|d| d.key == k)?;
        Some((k, write(def, i32::from(k == "MvSmallTextures"))))
    })
    .collect::<Vec<_>>();
    put(template, &vals)
}

fn is_auto_weak(own: &[u8], template: &str) -> bool {
    let auto: Vec<u8> = low_graphics(template)
        .chars()
        .flat_map(super::new_game::cp1251_byte)
        .collect();
    own == auto.as_slice()
}

pub(crate) fn undo_auto_weak_profile() {
    let Some(dir) = super::main_menu::profile_dir() else {
        return;
    };
    let file = dir.join("CFG.TXT");
    let kept = dir.join("CFG.TXT.mvweak");
    let Ok(own) = std::fs::read(&file) else {
        return;
    };
    if kept.exists() {
        return;
    }
    let game = game_dir();
    let template = cfg_template(game.as_deref());
    if is_auto_weak(&own, &template) && std::fs::rename(&file, &kept).is_ok() {
        live_reload();
        eprintln!(
            "настройки графики: снят профиль слабой видеокарты, записанный сборкой f76430ce (копия — CFG.TXT.mvweak)"
        );
    }
}

/// Возможности, которых нет в установке: выключены с запуска, что бы ни стояло в
/// `CFG.TXT`. `Robot` здесь не нужен: планетарные бои у движка — своя программа.
fn without_missing(mut l: Live, flags: &[String]) -> Live {
    let has = |k: &str| flags.iter().any(|f| f == k);
    l.sound &= has("Sound");
    l.sound_space &= has("SoundInSpace");
    l.music &= has("Music");
    l.music_space &= has("MusicInSpace");
    l.anim_captain &= has("AnimCaptain");
    if !has("AnimGov") {
        l.anim_gov = 0;
    }
    if !has("Video") {
        l.intro = false;
        l.video = false;
    }
    l
}

pub(super) fn cfg_template(game: Option<&Path>) -> String {
    vanilla_cfg()
        .or_else(|| game.and_then(|d| std::fs::read(d.join("CFG.TXT")).ok()))
        .map(|d| decode(&d))
        .unwrap_or_default()
}

fn own_cfg() -> Option<String> {
    if cfg!(test) && std::env::var_os("MV_PROFILE_DIR").is_none() {
        return None;
    }
    super::main_menu::profile_dir()
        .and_then(|p| crate::safe_file::read(&p.join("CFG.TXT")).ok()?)
        .map(|d| decode(&d))
}

fn live_load(game: Option<&Path>) -> Live {
    let template = cfg_template(game);
    let own = own_cfg();
    let l = live_from(own.as_deref(), &template);
    match game.and_then(install_flags) {
        Some(flags) => without_missing(l, &flags),
        None => l,
    }
}

/// Ini планетарного боя по настройкам игрока: вкладки
/// «Графика» и «Звук» боёв и «Оконный режим» космоса (отдельного пункта у боёв нет). Полный экран: «Разрешение» боёв
/// «Авто» или равно экрану `screen` — окно без рамки во весь экран (`fullscreen=1` без размера: без смены режима
/// дисплея, Alt-Tab не теряет устройство); другой размер — смена режима дисплея на него (`fullscreen=1` с размером).
/// В окне — окно этого размера, «Авто» — рабочая область экрана.
pub fn robot_ini(screen: Option<(u32, u32)>) -> String {
    let template = cfg_template(game_dir().as_deref());
    let own = own_cfg();
    robot_ini_from(own.as_deref(), &template, screen)
}

/// [`robot_ini`] по тексту своей папки `own` и шаблону `template`.
pub fn robot_ini_from(own: Option<&str>, template: &str, screen: Option<(u32, u32)>) -> String {
    let text = own.unwrap_or(template);
    let raw = |key: &str| get(text, key).or_else(|| get(template, key));
    let val = |key: &str| -> i32 {
        let Some(d) = GROUPS.iter().flat_map(|g| g.iter()).find(|d| d.key == key) else {
            return 0;
        };
        raw(key).map_or(d.def, |v| read(d, v))
    };
    let window = val("Window") != 0;
    let mode = raw("RobotResolution").map_or((0, 0), mode_pair);
    let screen = screen.map(|(w, h)| (w as i32, h as i32));
    let (full, (rx, ry)) = if window {
        (0, mode)
    } else if mode == (0, 0) || Some(mode) == screen {
        (1, (0, 0))
    } else {
        (1, mode)
    };
    let fsaa = samples()[(val("RobotFSAASamples").max(0) as usize).min(samples().len() - 1)];
    let pairs: [(&str, i32); 21] = [
        ("resx", rx),
        ("resy", ry),
        ("fullscreen", full),
        ("vsync", val("RobotVSync")),
        ("fsaa", fsaa),
        ("af", val("RobotAnisotropy").clamp(0, 16)),
        ("viewdist", val("RobotMaxDistance").clamp(0, 100)),
        ("brightness", val("RobotBrightness").clamp(0, 100)),
        ("contrast", val("RobotContrast").clamp(0, 100)),
        ("stencilshadows", val("RobotShowStencilShadows")),
        ("projshadows", val("RobotShowProjShadows")),
        ("robotshadows", i32::from(val("RobotRobotShadow") != 0)),
        ("musicon", val("RobotMusic")),
        ("musicvol", val("RobotMusicVolume").clamp(0, 100)),
        ("soundon", val("RobotSound")),
        ("soundvol", val("RobotSoundVolume").clamp(0, 100)),
        ("softcursor", val("RobotSoftwareCursor")),
        ("landgloss", val("RobotLandTexturesGloss")),
        ("objgloss", val("RobotObjTexturesGloss")),
        ("skybox", val("RobotSky").clamp(0, 2)),
        ("izvratms", val("RobotSelectEx")),
    ];
    pairs.iter().map(|(k, v)| format!("{k}={v}\n")).collect()
}

fn vanilla_cfg() -> Option<Vec<u8>> {
    let path = match std::env::var_os("MV_VANILLA_CFG") {
        Some(p) => PathBuf::from(p),
        // Тесты не зависят от настроек игрока машины.
        None if cfg!(test) => return None,
        None => super::main_menu::documents_dir()?
            .join("SpaceRangersHD")
            .join("CFG.TXT"),
    };
    std::fs::read(path).ok()
}

/// `FontSmooth` для рисования надписей (каждый кадр — без замка и чтения файлов): ставят [`live_init`] и «Применить».
static SMOOTH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Текущее «Сглаживание маленьких шрифтов».
pub fn font_smooth() -> bool {
    SMOOTH.load(std::sync::atomic::Ordering::Relaxed)
}

/// Запуск: прочесть настройки установки `game` и своей папки; звук берёт громкость и вкл/выкл.
pub fn live_init(game: &Path) {
    GEN.fetch_add(1, Ordering::Relaxed);
    let l = live_load(Some(game));
    SMOOTH.store(l.font_smooth, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut g) = LIVE.lock() {
        *g = Some((Some(game.to_path_buf()), l));
    }
    crate::audio::settings(&l, true);
}

/// Папка установки, с которой запущен клиент ([`live_init`]): видео и прочие файлы игры вне архивов.
pub fn game_dir() -> Option<PathBuf> {
    LIVE.lock().ok()?.as_ref()?.0.clone()
}

/// Поколение настроек: растёт при каждом чтении файлов ([`live_init`], «Применить») — клиент по нему пересылает
/// настройки серверу (`mv_proto::Cmd::GameOptions`, протокол 137).
static GEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn options_gen() -> u32 {
    GEN.load(Ordering::Relaxed)
}

/// Адрес своего сервера впишите сюда или в настройки игры; пусто — игра со своего компьютера.
pub const DEFAULT_SERVER: &str = "";

/// «Сервер мультиплеера» `MvServer`: адрес хаба с портом (без порта — 27215);
/// `None` — пусто, мультиплеер со своего компьютера (свой сервер в клиенте, вход по адресу). Нет ключа —
/// [`DEFAULT_SERVER`]. `MV_SERVER` задаёт его сразу (проверки без рук; пусто — свой компьютер).
pub fn server() -> Option<String> {
    let v = match std::env::var("MV_SERVER") {
        Ok(v) => v,
        // Тесты без `MV_SERVER` — свой компьютер: в сеть они не ходят.
        Err(_) if cfg!(test) => String::new(),
        Err(_) => {
            let own = own_cfg();
            let template = cfg_template(game_dir().as_deref());
            server_from(own.as_deref(), &template)
        }
    };
    server_addr(&v)
}

impl PartyCfg {
    fn change_lock(&mut self, value: String) {
        if self.knob.is_some() || (self.joined && self.owner) {
            self.pending_lock = Some(value);
        }
    }
}

/// Пароль, который хозяин сменил в настройках: забирает идущая партия.
pub fn take_party_lock() -> Option<String> {
    party_with(|p| p.pending_lock.take()).flatten()
}

/// Действующий пароль: включён и не пуст.
fn password_of(on: bool, text: Option<&String>) -> String {
    text.filter(|_| on)
        .map(|t| t.trim().to_string())
        .unwrap_or_default()
}

/// Пароль своей партии: при создании и загрузке; пусто — вход свободный.
pub fn party_password() -> String {
    if cfg!(test) {
        return String::new();
    }
    let template = cfg_template(game_dir().as_deref());
    password_from(own_cfg().as_deref(), &template)
}

fn password_from(own: Option<&str>, template: &str) -> String {
    let val = |k: &str| {
        own.and_then(|t| get(t, k))
            .or_else(|| get(template, k))
            .map(str::to_string)
    };
    let on = val("MvPartyLock").is_some_and(|v| read(&MULTI[M_LOCK], &v) != 0);
    password_of(on, val("MvPartyPassword").as_ref())
}

/// Журналы планетарных боёв уходят на сервер: ключа ещё нет — прежний выбор экрана боёв
/// (`sendlogs=0` в настройках комплекта — «нет»), по умолчанию — да, как у лаунчера.
pub fn battle_logs() -> bool {
    live().battle_logs.unwrap_or_else(battle_logs_legacy)
}

/// Прежний выбор журналов боёв: строка «Журналы боёв» экрана боёв (`sendlogs` файла `matrixnet.txt`).
fn battle_logs_legacy() -> bool {
    !crate::matrixnet::kit::Settings::load().nologs
}

/// Значение `MvServer` из своего файла, затем шаблона; нет ключа — [`DEFAULT_SERVER`].
fn server_from(own: Option<&str>, template: &str) -> String {
    own.and_then(|t| get(t, "MvServer"))
        .or_else(|| get(template, "MvServer"))
        .map_or_else(|| DEFAULT_SERVER.to_string(), |v| v.trim().to_string())
}

/// Адрес из строки настройки: пусто — `None`; без порта — порт 27215.
pub fn server_addr(v: &str) -> Option<String> {
    let v = v.trim();
    if v.is_empty() {
        return None;
    }
    if let Ok(ip) = v.parse::<std::net::IpAddr>() {
        return Some(std::net::SocketAddr::new(ip, 27215).to_string());
    }
    let has_port = v
        .rsplit_once(':')
        .is_some_and(|(h, p)| !h.is_empty() && !h.ends_with(':') && p.parse::<u16>().is_ok())
        && !v.ends_with(']');
    Some(if has_port {
        v.to_string()
    } else {
        format!("{v}:27215")
    })
}

/// Пары «ключ — значение» `CFG.TXT` для скриптов: шаблон, поверх — свой файл.
pub fn game_options() -> Vec<(String, String)> {
    let template = cfg_template(game_dir().as_deref());
    let own = own_cfg();
    options_from(own.as_deref(), &template)
}

/// Ключи файла `key=value`: шаблон, поверх — свой; последняя строка ключа побеждает, по алфавиту ключей.
pub fn options_from(own: Option<&str>, template: &str) -> Vec<(String, String)> {
    let mut m = std::collections::BTreeMap::new();
    for t in [Some(template), own].into_iter().flatten() {
        for (k, v) in t.lines().filter_map(|l| l.split_once('=')) {
            let k = k.trim();
            // Пароль партии скриптам и серверу не нужен.
            if !k.is_empty() && !k.eq_ignore_ascii_case("MvPartyPassword") {
                m.insert(k.to_string(), v.trim().to_string());
            }
        }
    }
    m.into_iter().collect()
}

impl Live {
    /// Нет слоя либо предел числа туманностей. Сохранённые обломки входят в тот же
    /// слой, но в предел не засчитываются.
    pub fn space_image_limit(&self) -> Option<usize> {
        (self.space_image > 0).then_some(self.space_image as usize)
    }
}

/// Текущие значения (до [`live_init`] — из своей папки и встроенных умолчаний).
pub fn live() -> Live {
    if let Ok(g) = LIVE.lock()
        && let Some((_, l)) = g.as_ref()
    {
        return *l;
    }
    live_load(None)
}

/// «Листание» переключается на самом экране квеста, не открывая окно настроек.
pub(super) fn set_quest_animation(enabled: bool) {
    if let Ok(mut g) = LIVE.lock()
        && let Some((_, l)) = g.as_mut()
    {
        l.pquest_anim = enabled;
    }
    GEN.fetch_add(1, Ordering::Relaxed);
}

/// После «Применить»: перечитать; громкость — сразу всем звучащим. `true` — сменились «Звуки» или «Музыка»
/// вкл/выкл: нужен перезапуск.
fn live_reload() -> bool {
    let Ok(mut g) = LIVE.lock() else {
        return false;
    };
    let dir = g.as_ref().and_then(|(d, _)| d.clone());
    let old = g.as_ref().map(|(_, l)| *l);
    let l = live_load(dir.as_deref());
    *g = Some((dir, l));
    drop(g);
    GEN.fetch_add(1, Ordering::Relaxed);
    SMOOTH.store(l.font_smooth, std::sync::atomic::Ordering::Relaxed);
    crate::audio::settings(&l, false);
    old.is_some_and(|o| {
        o.sound != l.sound
            || o.music != l.music
            || o.video_mode != l.video_mode
            || o.tables_gov != l.tables_gov
    })
}

/// Перезапуск сессии: «Звуки» и «Музыка» вкл/выкл — по текущим настройкам.
pub fn live_restart() {
    crate::audio::settings(&live(), true);
}

/// Ширина списка, место кружка, ширина поля подписи варианта.
const W: i32 = 385;
const SWITCH_X: i32 = 318;
const OPT_W: i32 = 308;
/// Ползунок: левый край, дорожка между кнопками «−» (27) и «+» (28).
const SL_X: i32 = 186;
const TRACK_X: i32 = SL_X + 27;
const TRACK_W: i32 = 144;
const PLUS_X: i32 = TRACK_X + TRACK_W;
/// Место подписи своей строки ползунка левее «−»: подпись и первая строка значения стоят рядом с ползунком, со
/// второй строки значения (ниже ползунка) — ширина списка.
const VALUE_W: i32 = SL_X - 4;
/// Колесо — ±2 строки шрифта `Font.2Ranger`.
pub(super) const WHEEL: i32 = 28;
/// Удержание «−» / «+» ползунка: первый повтор и следующие, мс.
const SL_FIRST_MS: u64 = 300;
const SL_REPEAT_MS: u64 = 50;
const NORMAL: &str = "205,205,205";
const PICKED: &str = "255,234,118";
const VALUE: &str = "255,240,100";
/// Полоса прокрутки списка: `RectBarY` от основной панели.
const BAR: (i32, i32, i32, i32) = (690, 149, 707, 589);
const IMG: &str = "GI,Bm.FormOptions2.2";
/// Разрешения основного монитора, частота в мГц. Заполняется при первом
/// создании окна. Для запуска без дисплея оставляем прежний набор.
type Mode = (i32, i32, u32);
static MONITOR_MODES: std::sync::OnceLock<Vec<Mode>> = std::sync::OnceLock::new();
fn mode_list(input: impl Iterator<Item = Mode>) -> Vec<Mode> {
    let mut pairs = std::collections::BTreeMap::new();
    for (w, h, hz) in input.filter(|&(_, h, _)| h >= 720) {
        let max = pairs.entry((w, h)).or_insert(0u32);
        *max = (*max).max(hz);
    }
    pairs
        .into_iter()
        .map(|((w, h), hz)| (w, h, hz))
        .chain([(0, 0, 0)])
        .collect()
}
pub fn set_monitor_modes(modes: impl Iterator<Item = Mode>) {
    let _ = MONITOR_MODES.set(mode_list(modes));
}
fn modes() -> &'static [Mode] {
    MONITOR_MODES.get().map_or(
        &[
            (1280, 720, 0),
            (1366, 768, 0),
            (1600, 900, 0),
            (1920, 1080, 0),
            (2560, 1440, 0),
            (0, 0, 0),
        ],
        Vec::as_slice,
    )
}
fn mode_auto() -> i32 {
    modes().len() as i32 - 1
}
static SAMPLES: std::sync::OnceLock<Vec<i32>> = std::sync::OnceLock::new();
fn samples() -> &'static [i32] {
    SAMPLES.get().map_or(&[0, 2, 4, 8, 16], Vec::as_slice)
}
fn sample_list(supported: impl Fn(u32) -> bool) -> Vec<i32> {
    std::iter::once(0)
        .chain(
            [2, 4, 8, 16]
                .into_iter()
                .filter(|n| supported(*n))
                .map(|n| n as i32),
        )
        .collect()
}
pub(crate) fn adapter_samples(adapter: &wgpu::Adapter, format: wgpu::TextureFormat) {
    let color = adapter.get_texture_format_features(format).flags;
    let depth = adapter
        .get_texture_format_features(wgpu::TextureFormat::Depth24PlusStencil8)
        .flags;
    let counts =
        sample_list(|n| color.sample_count_supported(n) && depth.sample_count_supported(n));
    eprintln!("сглаживание боёв, выборки {counts:?}");
    let _ = SAMPLES.set(counts);
}

/// Как значение пункта хранится в `CFG.TXT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Conv {
    /// Флажок: 1 — `True`.
    Flag,
    /// Флажок наоборот (`SkipIntro`, `SkipVideo`).
    Inv,
    /// Число по цифрам строки.
    Num,
    /// Яркость, контрастность: дробь `−1…1`, позиция `50 + 50 · v`.
    Gamma,
    /// Режим экрана `Ш,В`.
    Mode,
    /// Число выборок сглаживания.
    Samples,
    /// Язык — `Lang.txt`.
    Lang,
    /// Секунды в файле, деления по [`TURN_TIMER_STEP`] на экране (таймер хода).
    Sec5,
    /// Мс на сутки в файле (0 — «Макс»), на экране — деления [`DAY_STEPS`].
    DaySpeed,
    /// Строка как есть (адрес сервера); значение — в `Settings::texts`, число не используется.
    Text,
    /// Не настройка: кнопка действия («Проверить» обновление), в файл не пишется.
    Action,
}

/// Вид числа в подписи ползунка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fmt {
    ReturnDays,
    Num,
    Forsage,
    TurnSave,
    Mode,
    Samples,
    /// Таймер хода: деления по 5 с; 0 — «нет».
    Timer,
    /// Скорость по умолчанию — деление [`DAY_STEPS`].
    DaySpeed,
    /// Игроков в партии: число; у вошедшего — «(задаёт хост)».
    Players,
}

/// Вариант: значение, подпись `FormCfgSettings.*`, признак установки (пусто — без признака).
type Opt = (i32, &'static str, &'static str);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ui {
    Radio(&'static [Opt]),
    Slider(i32, i32, Fmt),
    /// Поле строки до стольких знаков.
    Text(usize),
    /// Кнопка под подписью.
    Button,
}

/// Пункт: подпись `FormCfgSettings.<cap>`, ключ `CFG.TXT`, вид, встроенное умолчание.
#[derive(Clone, Copy, Debug)]
struct Def {
    cap: &'static str,
    key: &'static str,
    conv: Conv,
    ui: Ui,
    def: i32,
    /// Старший вариант выбран и при большем значении.
    ge: bool,
    /// Пишется только при смене.
    on_change: bool,
}

const fn radio(
    cap: &'static str,
    key: &'static str,
    conv: Conv,
    o: &'static [Opt],
    def: i32,
) -> Def {
    Def {
        cap,
        key,
        conv,
        ui: Ui::Radio(o),
        def,
        ge: false,
        on_change: false,
    }
}

const fn flag(cap: &'static str, o: &'static [Opt], def: i32) -> Def {
    radio(cap, cap, Conv::Flag, o, def)
}

const fn yn(cap: &'static str, def: i32) -> Def {
    flag(cap, YN, def)
}

const fn slider(
    cap: &'static str,
    key: &'static str,
    (min, max): (i32, i32),
    def: i32,
    f: Fmt,
) -> Def {
    Def {
        cap,
        key,
        conv: Conv::Num,
        ui: Ui::Slider(min, max, f),
        def,
        ge: false,
        on_change: false,
    }
}

const fn text(key: &'static str, max: usize) -> Def {
    Def {
        cap: key,
        key,
        conv: Conv::Text,
        ui: Ui::Text(max),
        def: 0,
        ge: false,
        on_change: false,
    }
}

const fn button(key: &'static str) -> Def {
    Def {
        cap: key,
        key,
        conv: Conv::Action,
        ui: Ui::Button,
        def: 0,
        ge: false,
        on_change: false,
    }
}

const fn sec5(d: Def) -> Def {
    Def {
        conv: Conv::Sec5,
        ..d
    }
}

const fn ge(d: Def) -> Def {
    Def { ge: true, ..d }
}

const fn changed(d: Def) -> Def {
    Def {
        on_change: true,
        ..d
    }
}

const fn conv(d: Def, conv: Conv) -> Def {
    Def { conv, ..d }
}

const YN: &[Opt] = &[(1, "Yes", ""), (0, "No", "")];
const FONT_SIZE: &[Opt] = &[
    (0, "FontGalaxySmall", ""),
    (1, "FontSizeMid", ""),
    (2, "FontSizeBig", ""),
    (3, "FontSizeLarge", ""),
];
/// Свои пункты кружками: подписи вариантов — `MV_TEXT`, с заглавной буквы.
const MV_TREASURY: &[Opt] = &[(0, "MvShared", ""), (1, "MvPersonal", "")];
const MV_STORAGE: &[Opt] = &[(0, "MvStoreShared", ""), (1, "MvStorePersonal", "")];
const MV_MAPS: &[Opt] = &[(0, "MvMapsShared", ""), (1, "MvMapsPersonal", "")];
const MV_SURVEY: &[Opt] = &[(0, "MvSurveyRace", ""), (1, "MvSurveyPersonal", "")];
const MV_PROBES: &[Opt] = &[(0, "MvProbesShared", ""), (1, "MvProbesPersonal", "")];
const MV_CLAN_SIDE: &[Opt] = &[(0, "MvClanSideAll", ""), (1, "MvClanSideOwn", "")];
const MV_CLAN_STORY: &[Opt] = &[(0, "MvClanStoryShared", ""), (1, "MvClanStoryOwn", "")];
const MV_DEATH: &[Opt] = &[
    (1, "MvDeath1", ""),
    (2, "MvDeath2", ""),
    (3, "MvDeath3", ""),
    (4, "MvDeath4", ""),
    (5, "MvDeath5", ""),
    (DEATH_CAPSULE as i32, "MvDeath6", ""),
];
const MV_TURN_MODE: &[Opt] = &[(0, "MvTurnReady", ""), (1, "MvTurnFlow", "")];
/// Бои партии: кооператив или PvP.
const MV_BATTLE: &[Opt] = &[(0, "MvBattleCoop", ""), (1, "MvBattlePvp", "")];
/// Награда планетарного боя: без множителя или × число участников матча.
const MV_REWARD: &[Opt] = &[(0, "MvRewardPlain", ""), (1, "MvRewardScaled", "")];
/// Штраф за смерть в тюрьме: отсутствует, равен залогу.
const MV_PFINE: &[Opt] = &[(0, "MvPrisonFineNone", ""), (1, "MvPrisonFineBail", "")];
/// Утверждение ответа в текстовых квестах: все проголосовали, абсолютное большинство.
const MV_QVOTE: &[Opt] = &[(0, "MvQVoteAll", ""), (1, "MvQVoteMajority", "")];
/// Участие в активности: индивидуальное, принудительное, по желанию.
const MV_JOIN: &[Opt] = &[
    (0, "MvJoinSolo", ""),
    (1, "MvJoinAll", ""),
    (2, "MvJoinAsk", ""),
];
const MV_PATHS: &[Opt] = &[(0, "MvPathsClassic", ""), (1, "MvPathsActual", "")];
const MV_GPU: &[Opt] = &[
    (0, "MvGpuAuto", ""),
    (1, "MvGpuDx12", ""),
    (2, "MvGpuVulkan", ""),
    (3, "MvGpuGl", ""),
    (4, "MvGpuWarp", ""),
];
const MANY: &[Opt] = &[
    (2, "CometLarge", ""),
    (1, "CometSmall", ""),
    (0, "CometOff", ""),
];

/// «Общее».
const MAIN: &[Def] = &[
    radio("Lang", "Lang", Conv::Lang, &[], 0),
    yn("MultiThread", 0),
    radio(
        "DefaultOrder",
        "DefaultOrder",
        Conv::Num,
        &[
            (0, "DefaultOrderAuto", ""),
            (2, "DefaultOrderNear", ""),
            (3, "DefaultOrderFar", ""),
        ],
        0,
    ),
    radio(
        "RightClickOnShip",
        "RightClickOnShip",
        Conv::Num,
        &[
            (0, "RightClickOnShipScaner", ""),
            (1, "RightClickOnShipTalk", ""),
            (2, "RightClickOnShipChangeOrder", ""),
        ],
        0,
    ),
    radio(
        "FilmSpeed",
        "FilmSpeed",
        Conv::Num,
        &[
            (0, "FilmSpeed0", ""),
            (1, "FilmSpeed1", ""),
            (2, "FilmSpeed2", ""),
            (3, "FilmSpeed3", ""),
        ],
        2,
    ),
    yn("ViewFollowShip", 1),
    yn("ViewPathLength", 0),
    radio("MvPaths", "MvPaths", Conv::Num, MV_PATHS, 0),
    yn("ActionDoubleClick", 1),
    yn("ClickAutoCloseForm", 1),
    slider(
        "ForsageTurnOff",
        "ForsageDeactivatePercent",
        (0, 100),
        35,
        Fmt::Forsage,
    ),
    slider(
        "MaxSearchResult",
        "MaxSearchResult",
        (1, 100),
        100,
        Fmt::Num,
    ),
    slider("MaxPlayerNews", "MaxPlayerNews", (0, 100), 30, Fmt::Num),
    slider("TurnSaveStep", "TurnSaveStep", (0, 365), 0, Fmt::TurnSave),
    slider("QuickSaveSlots", "QuickSaveExtraSlots", (0, 9), 0, Fmt::Num),
    slider("CountFilmSave", "CountFilmSave", (1, 100), 7, Fmt::Num),
    slider("ScrollSpeed", "ScrollStep", (1, 80), 20, Fmt::Num),
    slider(
        "BeginCalcNextTurn",
        "BeginCalcNextTurn",
        (0, 100),
        100,
        Fmt::Num,
    ),
    slider("ChangeAutoPilot", "ChangeAutoPilot", (2, 20), 2, Fmt::Num),
    yn("DisableAutoPilot", 0),
    // Своё: язычок отчёта об ошибке у правого края экрана космоса, по умолчанию — есть.
    yn("MvBugButton", 1),
    // Своё: масштаб камеры космоса колесом мыши, по умолчанию — нет.
    yn("MvCameraZoom", 0),
    // Личные настройки аркады оставляем вместе с остальными дополнениями в «Общем».
    radio(
        "MvMusicArcade",
        "MvMusicArcade",
        Conv::Num,
        &[(0, "MvLikeHyper", ""), (1, "Yes", ""), (2, "No", "")],
        0,
    ),
    radio(
        "MvArcadeFire",
        "MvArcadeFire",
        Conv::Num,
        &[
            (0, "MvClassicFire", ""),
            (1, "MvFireZX", ""),
            (2, "MvFireJK", ""),
        ],
        0,
    ),
];

/// «Графика».
const GRAPH: &[Def] = &[
    conv(
        slider(
            "Resolution",
            "VideoMode",
            (0, 0), // границы и значение по умолчанию зависят от монитора
            0,
            Fmt::Mode,
        ),
        Conv::Mode,
    ),
    changed(yn("VSync", 1)),
    changed(yn("Window", 0)),
    changed(yn("HardwareRender", 1)),
    changed(yn("UseTablesForGov", 0)),
    yn("FontSmooth", 0),
    ge(radio("FontDialog", "FontDialog", Conv::Num, FONT_SIZE, 0)),
    ge(radio("FontQuest", "FontQuest", Conv::Num, FONT_SIZE, 0)),
    conv(
        slider("Brightness", "Brightness", (0, 100), 50, Fmt::Num),
        Conv::Gamma,
    ),
    conv(
        slider("Contrast", "Contrast", (0, 100), 50, Fmt::Num),
        Conv::Gamma,
    ),
    radio(
        "Intro",
        "SkipIntro",
        Conv::Inv,
        &[(1, "Yes", "Video"), (0, "No", "")],
        0,
    ),
    radio(
        "Video",
        "SkipVideo",
        Conv::Inv,
        &[(1, "Yes", "Video"), (0, "No", "")],
        1,
    ),
    radio(
        "SoftwareCursor",
        "ShowSystemMouse",
        Conv::Flag,
        &[
            (1, "SoftwareCursorHardware", ""),
            (0, "SoftwareCursorSoftware", ""),
        ],
        1,
    ),
    flag("BGImage", &[(1, "Yes", "BGImage"), (0, "No", "")], 1),
    flag(
        "AnimCaptain",
        &[(1, "Yes", "AnimCaptain"), (0, "No", "")],
        1,
    ),
    radio(
        "AnimShip",
        "AnimShipFull",
        Conv::Flag,
        &[
            (1, "AnimShipFull", "AnimShipFull"),
            (0, "AnimShipSmall", "AnimShipSmall"),
        ],
        1,
    ),
    flag("AnimItem", &[(1, "Yes", "AnimItem"), (0, "No", "")], 1),
    yn("AnimMenuShip", 1),
    radio(
        "AnimGov",
        "AnimGov",
        Conv::Num,
        &[
            (2, "AnimGovFull", "AnimGov"),
            (1, "AnimGovHalf", "AnimGov"),
            (0, "AnimGovOff", ""),
        ],
        2,
    ),
    yn("AnimHangar", 1),
    flag("AnimStar", &[(1, "Yes", "AnimStar"), (0, "No", "")], 1),
    changed(ge(radio("SpaceImage", "SpaceImage", Conv::Num, MANY, 1))),
    flag(
        "SputnikShow",
        &[(1, "Yes", "SputnikShow"), (0, "No", "")],
        1,
    ),
    flag(
        "CircleAction",
        &[(0, "CircleActionNormal", ""), (1, "CircleActionHide", "")],
        0,
    ),
    radio(
        "Tails",
        "ShipTail",
        Conv::Num,
        &[
            (2, "TailAll", ""),
            (1, "TailPlayer", ""),
            (0, "TailOff", ""),
        ],
        2,
    ),
    ge(radio("Comet", "Comet", Conv::Num, MANY, 1)),
    ge(radio(
        "Wind",
        "Wind",
        Conv::Num,
        &[
            (2, "WindFull", ""),
            (1, "WindSmall", ""),
            (0, "WindOff", ""),
        ],
        1,
    )),
    yn("PlanetClouds", 1),
    yn("PlanetAtm", 1),
    yn("AnimChangeForm", 1),
    yn("AnimMainFon", 1),
    yn("BackgroundShade", 1),
    yn("BackgroundGrayscale", 0),
    yn("DynamicTipsPos", 1),
    yn("ShowFPS", 0),
    radio(
        "ScreenShotType",
        "ScreenShotType",
        Conv::Num,
        &[(0, "ShotBMP", ""), (1, "ShotPNG", ""), (2, "ShotJPG", "")],
        1,
    ),
    slider(
        "ScreenShotQuality",
        "ScreenShotQuality",
        (0, 100),
        85,
        Fmt::Num,
    ),
    radio(
        "FontGalaxy",
        "FontGalaxy",
        Conv::Num,
        &[
            (6, "FontGalaxyNormalBold", ""),
            (5, "FontGalaxyNormal", ""),
            (4, "FontGalaxySmallBold", ""),
            (3, "FontGalaxySmall", ""),
            (2, "FontGalaxyMini", ""),
            (1, "FontGalaxyRanger", ""),
        ],
        6,
    ),
    changed(radio("MvGpu", "MvGpu", Conv::Num, MV_GPU, 0)),
    changed(yn("MvSmallTextures", 0)),
];

/// «Музыка».
const SOUND: &[Def] = &[
    changed(flag("Sound", &[(1, "Yes", "Sound"), (0, "No", "")], 1)),
    flag(
        "SoundInSpace",
        &[(1, "Yes", "SoundInSpace"), (0, "No", "")],
        1,
    ),
    slider("SoundVolume", "SoundVolume", (0, 100), 100, Fmt::Num),
    changed(flag("Music", &[(1, "Yes", "Music"), (0, "No", "")], 1)),
    flag(
        "MusicInSpace",
        &[(1, "Yes", "MusicInSpace"), (0, "No", "")],
        1,
    ),
    slider("MusicVolume", "MusicVolume", (0, 100), 100, Fmt::Num),
    yn("MusicInHyper", 1),
    yn("MusicInPlanet", 1),
];

/// «Графика» планетарных боёв.
const ROBOT_GRAPH: &[Def] = &[
    conv(
        slider(
            "Resolution",
            "RobotResolution",
            (0, 0), // границы и значение по умолчанию зависят от монитора
            0,
            Fmt::Mode,
        ),
        Conv::Mode,
    ),
    radio("VSync", "RobotVSync", Conv::Flag, YN, 1),
    conv(
        slider("RobotFSAA", "RobotFSAASamples", (0, 3), 0, Fmt::Samples),
        Conv::Samples,
    ),
    slider("RobotAnisotropy", "RobotAnisotropy", (0, 16), 0, Fmt::Num),
    slider(
        "RobotMaxDistance",
        "RobotMaxDistance",
        (0, 100),
        100,
        Fmt::Num,
    ),
    conv(
        slider("Brightness", "RobotBrightness", (0, 100), 50, Fmt::Num),
        Conv::Gamma,
    ),
    conv(
        slider("Contrast", "RobotContrast", (0, 100), 50, Fmt::Num),
        Conv::Gamma,
    ),
    flag(
        "RobotShowStencilShadows",
        &[
            (1, "RobotShowStencilShadowsOn", ""),
            (0, "RobotShowStencilShadowsOff", ""),
        ],
        1,
    ),
    flag(
        "RobotShowProjShadows",
        &[
            (1, "RobotShowProjShadowsOn", ""),
            (0, "RobotShowProjShadowsOff", ""),
        ],
        1,
    ),
    radio(
        "RobotRobotShadow",
        "RobotRobotShadow",
        Conv::Num,
        &[
            (1, "RobotRobotShadowStencil", ""),
            (0, "RobotRobotShadowOff", ""),
        ],
        1,
    ),
    flag(
        "RobotSelectEx",
        &[
            (0, "RobotSelectExNormal", ""),
            (1, "RobotSelectExSpecial", ""),
        ],
        0,
    ),
    flag("RobotLandTexturesGloss", YN, 1),
    flag("RobotObjTexturesGloss", YN, 1),
    flag(
        "RobotSoftwareCursor",
        &[
            (0, "RobotSoftwareCursorHardware", ""),
            (1, "RobotSoftwareCursorSoftware", ""),
        ],
        0,
    ),
    radio(
        "RobotSky",
        "RobotSky",
        Conv::Num,
        &[
            (2, "RobotSkyGood", ""),
            (1, "RobotSkyLow", ""),
            (0, "RobotSkyOff", ""),
        ],
        2,
    ),
];

/// «Музыка» планетарных боёв.
const ROBOT_SOUND: &[Def] = &[
    flag("RobotMusic", YN, 1),
    slider("MusicVolume", "RobotMusicVolume", (0, 100), 100, Fmt::Num),
    flag("RobotSound", YN, 1),
    slider("SoundVolume", "RobotSoundVolume", (0, 100), 100, Fmt::Num),
];

/// «Мультиплеер»: таймер завершения хода, казна, чат партии и сервер.
const MULTI: &[Def] = &[
    text("MvServer", 64),
    sec5(slider(
        "MvTurnTimer",
        "MvTurnTimer",
        (0, TURN_TIMER_MAX / TURN_TIMER_STEP),
        0,
        Fmt::Timer,
    )),
    radio(
        "MvPrivateTreasury",
        "MvPrivateTreasury",
        Conv::Num,
        MV_TREASURY,
        0,
    ),
    radio(
        "MvPrivateStorage",
        "MvPrivateStorage",
        Conv::Num,
        MV_STORAGE,
        0,
    ),
    // Купленная карта сектора открывает его всей партии или только купившему.
    radio("MvPrivateMaps", "MvPrivateMaps", Conv::Num, MV_MAPS, 0),
    // Необитаемые планеты: у партии один счёт исследованного или у каждого свой; зонды на орбитах и
    // открытые ими находки — любому или только хозяину.
    radio(
        "MvPrivateSurvey",
        "MvPrivateSurvey",
        Conv::Num,
        MV_SURVEY,
        0,
    ),
    radio(
        "MvPrivateProbes",
        "MvPrivateProbes",
        Conv::Num,
        MV_PROBES,
        0,
    ),
    // Пиратский клан: на его сторону переходит вся партия или каждый сам; сюжет, звание и очки — одни на
    // партию или у каждого свои.
    radio(
        "MvPrivateClanSide",
        "MvPrivateClanSide",
        Conv::Num,
        MV_CLAN_SIDE,
        0,
    ),
    radio(
        "MvPrivateClanStory",
        "MvPrivateClanStory",
        Conv::Num,
        MV_CLAN_STORY,
        0,
    ),
    yn("MvChat", 1),
    yn("MvBattleLogs", 1),
    radio("MvDeathPenalty", "MvDeathPenalty", Conv::Num, MV_DEATH, 2),
    // Срок возврата капсулы — сразу под штрафом, где она выбирается.
    slider(
        "MvCapsuleDays",
        "MvCapsuleDays",
        (0, 365),
        0,
        Fmt::ReturnDays,
    ),
    // Штраф за смерть в тюремном квесте.
    radio("MvPrisonFine", "MvPrisonFine", Conv::Flag, MV_PFINE, 0),
    radio("MvTurnMode", "MvTurnMode", Conv::Num, MV_TURN_MODE, 0),
    conv(
        slider(
            "MvDaySpeed",
            "MvDaySpeed",
            (0, DAY_STEPS.len() as i32 - 1),
            3,
            Fmt::DaySpeed,
        ),
        Conv::DaySpeed,
    ),
    // Игроков в сети не больше и бои партии.
    slider(
        "MvMaxPlayers",
        "MvMaxPlayers",
        (2, mv_proto::MAX_PLAYERS_TOP as i32),
        mv_proto::MAX_PLAYERS_DEFAULT as i32,
        Fmt::Players,
    ),
    // Вход в свою партию по паролю; у вошедшего в чужую строк нет ([`Settings::hidden`]).
    yn("MvPartyLock", 0),
    text("MvPartyPassword", mv_proto::PASSWORD_MAX),
    radio("MvRobotPvp", "MvRobotPvp", Conv::Flag, MV_BATTLE, 0),
    radio("MvRobotReward", "MvRobotReward", Conv::Flag, MV_REWARD, 0),
    radio("MvArcadePvp", "MvArcadePvp", Conv::Flag, MV_BATTLE, 0),
    // Участие в активностях.
    radio("MvJoinRobot", "MvJoinRobot", Conv::Num, MV_JOIN, 1),
    radio("MvJoinQuest", "MvJoinQuest", Conv::Num, MV_JOIN, 1),
    // Утверждение ответа в текстовых квестах.
    radio("MvQuestVote", "MvQuestVote", Conv::Flag, MV_QVOTE, 0),
    radio("MvJoinArcade", "MvJoinArcade", Conv::Num, MV_JOIN, 1),
    button("MvUpdate"),
];

const M_TIMER: usize = 1;
const M_TREASURY: usize = 2;
const M_STORAGE: usize = 3;
const M_MAPS: usize = 4;
/// Строки прогресса исследования планет и зондов с находками.
const M_SURVEY: usize = 5;
const M_PROBES: usize = 6;
/// Строки перехода к пиратам и их сюжета.
const M_SIDE: usize = 7;
const M_STORY: usize = 8;
const M_CHAT: usize = 9;
const M_LOGS: usize = 10;
/// Строки штрафа за гибель и срока капсулы.
const M_DEATH: usize = 11;
const M_RETURN: usize = 12;
/// Строка штрафа за смерть в тюрьме.
const M_PFINE: usize = 13;
/// Строки режима ходов и скорости по умолчанию.
const M_MODE: usize = 14;
const M_SPEED: usize = 15;
/// Строки предела игроков и боёв партии.
const M_MAXP: usize = 16;
/// Строки пароля партии.
const M_LOCK: usize = 17;

/// Строки «Вход в партию по паролю».
fn lock_row(d: &Def) -> bool {
    matches!(d.key, "MvPartyLock" | "MvPartyPassword")
}

const M_ROBOT: usize = 19;
const M_REWARD: usize = 20;
const M_ARCADE: usize = 21;
/// Строки участия в планетарных боях, квестах и аркаде.
const M_JROBOT: usize = 22;
const M_JQUEST: usize = 23;
/// Строка утверждения ответа в квестах.
const M_QVOTE: usize = 24;
const M_JARCADE: usize = 25;

/// Деления «Скорости по умолчанию», мс на сутки: метки ползунка под картой; 0 — «Макс».
pub const DAY_STEPS: [u64; 9] = [
    600_000, 300_000, 60_000, 30_000, 20_000, 10_000, 5_000, 1_000, 0,
];

/// Номер группы «Мультиплеер».
const G_MULTI: usize = 5;

/// Подписи своих пунктов.
const MV_TEXT: &[(&str, &str)] = &[
    ("MvMusicArcade", "Музыка в аркаде:"),
    ("MvLikeHyper", "как в гипере"),
    ("MvArcadeFire", "Аркада, огонь 1 и 2:"),
    ("MvClassicFire", "Ctrl / Пробел"),
    ("MvFireZX", "Z / X"),
    ("MvFireJK", "J / K"),
    // Значение — второй строкой: в строке с ползунком подпись должна уместиться левее «−». Подпись переключателя — без знака в конце: точку ставит вкладка
    // («Чат партии:.»).
    ("MvTurnTimer", "Таймер завершения хода:<br><Value>"),
    ("MvTimerOff", "нет"),
    ("MvHost", "задаёт хост"),
    ("MvPrivateTreasury", "Казна:"),
    ("MvShared", "общая"),
    ("MvPersonal", "личная"),
    ("MvPrivateStorage", "Склад:"),
    ("MvStoreShared", "общий"),
    ("MvStorePersonal", "личный"),
    ("MvPrivateMaps", "Звёздные карты:"),
    ("MvMapsShared", "общие"),
    ("MvMapsPersonal", "индивидуальные"),
    ("MvPrivateSurvey", "Прогресс исследования<br>планет:"),
    ("MvSurveyRace", "конкурирующий"),
    ("MvSurveyPersonal", "индивидуальный"),
    ("MvPrivateProbes", "Зонды и находки:"),
    ("MvProbesShared", "общие"),
    ("MvProbesPersonal", "приватные"),
    // Вторая строка подписи — короткой: рядом с ней кружок.
    ("MvPrivateClanSide", "Переход на сторону<br>пиратов:"),
    ("MvClanSideAll", "все игроки"),
    ("MvClanSideOwn", "индивидуальный"),
    ("MvPrivateClanStory", "Прогресс сюжета<br>пиратов:"),
    ("MvClanStoryShared", "общий"),
    ("MvClanStoryOwn", "индивидуальный"),
    // Строка карточки чужого зонда на орбите (`planet_no.rs`).
    ("MvProbeOwner", "Зонд игрока"),
    ("MvChat", "Чат партии:"),
    ("MvYes", "да"),
    ("MvNo", "нет"),
    ("MvDeathPenalty", "Штраф за гибель:"),
    // Вторая строка подписи — короткой: рядом кружок «Равен залогу».
    ("MvPrisonFine", "Штраф за смерть<br>в тюрьме:"),
    ("MvPrisonFineNone", "отсутствует"),
    ("MvPrisonFineBail", "равен залогу"),
    ("MvDeath1", "игра окончена - откат"),
    ("MvDeath2", "нет - центр рейнджеров"),
    ("MvDeath3", "деньги и износ"),
    ("MvDeath4", "потеря корабля"),
    ("MvDeath5", "потеря персонажа"),
    ("MvDeath6", "спасательная капсула"),
    ("MvCapsuleDays", "Автовозврат капсулы:<br><Value>"),
    ("MvTurnMode", "Режим ходов:"),
    ("MvTurnReady", "по готовности"),
    ("MvTurnFlow", "непрерывно"),
    ("MvDaySpeed", "Скорость по умолчанию:<br><Value>"),
    ("MvDayMax", "Макс"),
    ("MvTimerFlow", "не действует: ходы непрерывные"),
    // У вошедшего — без причины: она видна в «Режиме ходов», а с «(задаёт хост)» значение переносилось бы и вкладка
    // не входила в окно без прокрутки.
    ("MvTimerFlowHost", "не действует"),
    // Одной строкой; что значит пустое поле — серым в самом поле ([`SERVER_EMPTY`]).
    ("MvServer", "Сервер мультиплеера:"),
    // Переключатель с экрана планетарных боёв: журналы движка, запись боя и дамп рассинхрона после боя на
    // сервере MatrixNet. Да / нет.
    ("MvBattleLogs", "Отправлять журналы боёв на сервер:"),
    // Вкладка «Основные»: выбор игрока, не хоста.
    ("MvBugButton", "Кнопка отчёта об ошибке:"),
    ("MvPaths", "Отображение траекторий:"),
    ("MvPathsClassic", "классическое"),
    ("MvPathsActual", "фактическое"),
    ("MvGpu", "Видеодрайвер (при запуске):"),
    ("MvGpuAuto", "Авто"),
    ("MvGpuDx12", "DirectX 12"),
    ("MvGpuVulkan", "Vulkan"),
    ("MvGpuGl", "OpenGL"),
    ("MvGpuWarp", "WARP"),
    (
        "MvSmallTextures",
        "Уменьшать крупные текстуры<br>(при запуске):",
    ),
    ("MvCameraZoom", "Масштаб камеры колесом мыши:"),
    // Подпись со значением и кнопка — в одной строке; не входит рядом с кнопкой — значение второй строкой.
    ("MvUpdate", "Обновление Multiverse: <Value>"),
    ("MvMaxPlayers", "Игроков в партии:<br><Value>"),
    ("MvPartyLock", "Вход в партию по паролю:"),
    ("MvPartyPassword", "Пароль партии:"),
    ("MvRobotPvp", "Планетарные бои:"),
    ("MvArcadePvp", "Аркадные бои:"),
    ("MvRobotReward", "Награда планетарных боёв:"),
    // В одну строку подпись заходит на «Индивидуальное» — две строки, как у «Уменьшать крупные текстуры».
    ("MvJoinRobot", "Участие<br>в планетарных боях:"),
    ("MvJoinQuest", "Участие<br>в текстовых квестах:"),
    ("MvJoinArcade", "Участие<br>в боях аркады:"),
    // Вторая строка подписи — короткой: рядом с ней кружок «Абсолютное большинство».
    ("MvQuestVote", "Утверждение ответа<br>в квестах:"),
    ("MvQVoteAll", "все проголосовали"),
    ("MvQVoteMajority", "абсолютное большинство"),
    ("MvJoinSolo", "индивидуальное"),
    ("MvJoinAll", "принудительное"),
    ("MvJoinAsk", "по желанию"),
    ("MvRewardPlain", "обычная"),
    // Знака «×» в шрифте игры нет; длиннее — не входит рядом с кружком.
    ("MvRewardScaled", "x число участников"),
    ("MvBattleCoop", "кооператив"),
    ("MvBattlePvp", "PvP"),
    ("MvUpdateBtn", "ПРОВЕРИТЬ"),
];

/// Переключатель — выбор самого игрока (журналы боёв, кнопка отчёта об ошибке, масштаб камеры): у вошедшего в чужую
/// партию без «задаёт хост».
fn own_choice(key: &str) -> bool {
    matches!(
        key,
        "MvBattleLogs"
            | "MvBugButton"
            | "MvCameraZoom"
            | "MvPaths"
            | "MvGpu"
            | "MvSmallTextures"
            | "MvArcadeFire"
            | "MvMusicArcade"
    )
}

/// Первая буква — заглавной.
fn cap_first(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// Слово вкладки «Мультиплеер» по ключу (`MvShared`, `MvDeath2`…): карточка партии в лобби «ВОЙТИ» говорит о
/// настройках партии теми же словами; чужой ключ — пусто.
pub fn mv_word(key: &str) -> &'static str {
    MV_TEXT
        .iter()
        .find(|(k, _)| *k == key)
        .map_or("", |&(_, v)| v)
}

/// Значение строки «Обновление Multiverse».
fn update_line() -> String {
    crate::selfupdate::status_line()
}

/// Пустое поле «Сервера мультиплеера»: серая подпись в поле, пока его не правят. Длинного тире в шрифте
/// экрана нет — подпись без него.
const SERVER_EMPTY: &str = "пусто - игра со своего компьютера";
/// Пустое поле «Пароль партии».
const PASSWORD_EMPTY: &str = "не задан - вход свободный";
const SERVER_EMPTY_COLOR: &str = "112,112,112";
const EDIT_COLOR: &str = "255,170,40";
/// Промежуток между подписью и кнопкой в одной строке.
const BUTTON_GAP: i32 = 6;

/// Группы по порядку снятия значений: «Общее», «Графика», «Музыка», «Графика боёв», «Музыка боёв»,
/// «Мультиплеер».
const GROUPS: [&[Def]; 6] = [MAIN, GRAPH, SOUND, ROBOT_GRAPH, ROBOT_SOUND, MULTI];

/// Готовый набор.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    High,
    Middle,
    Low,
    Auto,
}

/// Значения набора по ключам `CFG.TXT`. Для разрешения — позиция в списке монитора.
fn preset_values(p: Preset) -> Vec<(&'static str, i32)> {
    let (hi, mid) = match p {
        Preset::High | Preset::Auto => (true, true),
        Preset::Middle => (false, true),
        Preset::Low => (false, false),
    };
    let b = |on: bool| i32::from(on);
    let lvl = if hi { 2 } else { b(mid) };
    let mut v = vec![
        (
            "CountFilmSave",
            if hi {
                30
            } else if mid {
                20
            } else {
                1
            },
        ),
        ("ScrollStep", 20),
        ("FilmSpeed", lvl),
        ("BeginCalcNextTurn", if mid { 100 } else { 0 }),
        ("Brightness", 50),
        ("Contrast", 50),
        ("RobotBrightness", 50),
        ("RobotContrast", 50),
        ("CircleAction", 0),
        ("SoundVolume", 100),
        ("MusicVolume", 75),
        ("RobotSoundVolume", 100),
        ("RobotMusicVolume", 75),
        ("RobotShowStencilShadows", b(hi)),
        ("RobotShowProjShadows", b(mid)),
        ("RobotRobotShadow", b(hi)),
        ("RobotLandTexturesGloss", b(hi)),
        ("RobotObjTexturesGloss", b(hi)),
        ("RobotSky", lvl),
        ("RobotSound", b(mid)),
        ("RobotMusic", b(mid)),
    ];
    for k in [
        "SkipVideo",
        "BGImage",
        "AnimCaptain",
        "AnimShipFull",
        "AnimItem",
        "AnimMenuShip",
        "AnimHangar",
        "AnimStar",
        "SputnikShow",
        "Sound",
        "SoundInSpace",
        "Music",
        "MusicInSpace",
    ] {
        v.push((k, b(mid)));
    }
    for k in ["AnimGov", "SpaceImage", "ShipTail", "Comet", "Wind"] {
        v.push((k, lvl));
    }
    for k in ["PlanetClouds", "PlanetAtm", "AnimChangeForm", "AnimMainFon"] {
        v.push((k, b(hi)));
    }
    match p {
        Preset::High | Preset::Auto => v.push(("VideoMode", 2)),
        Preset::Low => v.push(("VideoMode", 1)),
        Preset::Middle => {}
    }
    if p == Preset::Auto {
        v.push(("ShowSystemMouse", 1));
        v.push(("RobotSoftwareCursor", 0));
    }
    v
}

/// Что сделать владельцу.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Close,
    /// Применено со сменой «Звуков» или «Музыки» вкл/выкл: перезапуск сессии через экран загрузки.
    Restart,
    /// Сообщение с кнопкой «ОК» (набор применён).
    Notice(String),
    /// «Применить» не записало настройки — почему; окно остаётся открытым.
    Failed(String),
    /// «Проверить» обновление: проверку ведёт главное меню.
    UpdateCheck,
}

/// Узлы ползунка: «−», «+», дорожка до бегунка и после, бегунок, метка.
#[derive(Clone, Copy, Debug)]
struct SliderNodes {
    minus: NodeId,
    plus: NodeId,
    lit: NodeId,
    dim: NodeId,
    pol: NodeId,
    mark: NodeId,
}

/// Строка списка видимой группы.
#[derive(Clone, Debug)]
struct Row {
    item: usize,
    label: NodeId,
    /// Кружок и подпись каждого варианта.
    opts: Vec<(NodeId, NodeId)>,
    slider: Option<SliderNodes>,
    /// Поле строки (`Ui::Text`).
    edit: Option<NodeId>,
    /// Кнопка (`Ui::Button`).
    button: Option<NodeId>,
}

/// Экран настроек поверх формы `ML.CfgSettings`.
pub struct Settings {
    cfg: Arc<Cfg>,
    font: Option<Arc<Font>>,
    /// Значения по группам: число у выбранного варианта или позиция ползунка.
    vals: [Vec<i32>; 6],
    /// Значения при открытии: по ним — цвет подписей вариантов и «пишется только при смене».
    init: [Vec<i32>; 6],
    /// Вошёл в чужую партию: «Мультиплеер» — значение хоста без выбора.
    host_view: bool,
    /// Вошедший — хозяин этой партии: строки её пароля — его.
    host_owner: bool,
    /// Добавленные разрешения обычного и планетарного режимов.
    extra_modes: [Option<(i32, i32)>; 2],
    /// Языки установки: код и подпись.
    langs: Vec<(String, String)>,
    /// Признаки установки (`INSTALL.TXT`); `None` — файла нет, ничего не запрещается.
    flags: Option<Vec<String>>,
    /// Текст `CFG.TXT`, поверх которого пишется.
    text: String,
    /// Строки пунктов `Ui::Text` по ключу: сейчас и при открытии; поле в работе — ключ и каретка.
    texts: std::collections::BTreeMap<&'static str, String>,
    texts_init: std::collections::BTreeMap<&'static str, String>,
    edit: Option<(&'static str, usize)>,
    /// Режим «Планетарные бои» и состояние действующей кнопки режима (0 — обычная, 1 — под мышью, 2 — нажата).
    battle: bool,
    mode_state: u8,
    mode_leave: Option<std::time::Instant>,
    /// Видимая группа (0…4) и прокрутка.
    group: usize,
    scroll: i32,
    content: i32,
    rows: Vec<Row>,
    /// Вариант под мышью: строка, вариант.
    hover: Option<(usize, usize)>,
    /// Кнопка ползунка под мышью и нажатая: строка, −1 / +1.
    sl_hover: Option<(usize, i32)>,
    sl_pressed: Option<(usize, i32)>,
    /// Когда следующий шаг удерживаемой кнопки ползунка (`None` — назначить на ближайшем кадре).
    sl_next: Option<u64>,
    /// Ползунок, бегунок которого тянут.
    drag: Option<usize>,
    /// Нажатая часть полосы прокрутки списка: повтор и таскание бегунка.
    sb: super::textscroll::Sb,
    caps: std::collections::BTreeMap<String, (i32, i32, u32, u32)>,
    /// Места вкладок 1 и 2 по файлу формы (в «Боях» они встают на места 0 и 1).
    tab_y: [i32; 3],
    /// Места панелей кнопок режима «Бои» (`ModeLeftPanel`) и «Космос» (`ModeRightPanel`) по файлу формы.
    mode_at: [(i32, i32); 2],
    /// Строка «Обновление Multiverse» видна (главное меню) и что в ней показано: строка хода и действует ли кнопка.
    update_row: bool,
    update_shown: (String, bool),
}

/// Байты ANSI → текст и обратно (`new_game.rs`).
fn decode(d: &[u8]) -> String {
    d.iter()
        .map(|&b| super::new_game::encoding_cp1251(b))
        .collect()
}

/// Значение ключа файла `ключ=значение` (последняя строка с этим ключом).
fn get<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim())
        .next_back()
}

/// Флажок: истина только у `Yes`, `yes`, `True`, `true`, `TRUE`, `1`.
fn truthy(v: &str) -> bool {
    matches!(v, "Yes" | "yes" | "True" | "true" | "TRUE" | "1")
}

/// Число по цифрам строки, без знака.
fn digits(v: &str) -> i32 {
    let s: String = v.chars().filter(char::is_ascii_digit).take(9).collect();
    s.parse().unwrap_or(0)
}

/// Пределы при чтении.
fn limit(key: &str, v: i32) -> i32 {
    match key {
        "TurnSaveStep" => v.min(365),
        "QuickSaveExtraSlots" => v.min(9),
        "MaxPlayerNews" | "MaxSearchResult" | "ForsageDeactivatePercent" => v.min(100),
        "CountFilmSave" => v.max(1),
        _ => v,
    }
}

/// Текущий режим файла. Малые разрешения попадают в «Авто».
fn mode_pair(v: &str) -> (i32, i32) {
    let mut parts = v.split(',').map(|s| digits(s.trim()));
    let pair = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    if pair.0 < 1024 || pair.1 < 720 {
        (0, 0)
    } else {
        pair
    }
}

fn mode_pos(v: &str) -> i32 {
    let pair = mode_pair(v);
    modes()
        .iter()
        .position(|&(w, h, _)| (w, h) == pair)
        .unwrap_or(modes().len()) as i32
}

fn extra_mode(v: &str) -> Option<(i32, i32)> {
    let pair = mode_pair(v);
    (!modes().iter().any(|&(w, h, _)| (w, h) == pair)).then_some(pair)
}

/// Значение пункта из строки файла.
fn read(d: &Def, v: &str) -> i32 {
    match d.conv {
        Conv::Flag => i32::from(truthy(v)),
        Conv::Inv => i32::from(!truthy(v)),
        Conv::Num => limit(d.key, digits(v)),
        Conv::Gamma => {
            let f: f64 = v.trim().parse().unwrap_or(0.0);
            (50.0 + 50.0 * f).round().clamp(0.0, 100.0) as i32
        }
        Conv::Mode => mode_pos(v),
        Conv::Samples => samples().iter().position(|&s| s == digits(v)).unwrap_or(0) as i32,
        Conv::Lang | Conv::Text | Conv::Action => 0,
        Conv::Sec5 => digits(v).min(TURN_TIMER_MAX) / TURN_TIMER_STEP,
        Conv::DaySpeed => match digits(v).max(0) as u64 {
            0 => DAY_STEPS.len() as i32 - 1,
            ms => day_step_of(mv_proto::DaySpeed { ms, max: false }),
        },
    }
}

/// Строка файла для значения пункта.
fn write(d: &Def, v: i32) -> String {
    let tf = |b: bool| if b { "True" } else { "False" }.to_string();
    match d.conv {
        Conv::Flag => tf(v != 0),
        Conv::Inv => tf(v == 0),
        Conv::Num => v.to_string(),
        Conv::Gamma => format!("{:.2}", f64::from(v - 50) / 50.0),
        Conv::Mode => {
            let (w, h, _) = modes()[v.clamp(0, mode_auto()) as usize];
            format!("{w},{h}")
        }
        Conv::Samples => samples()[(v.max(0) as usize).min(samples().len() - 1)].to_string(),
        Conv::Lang | Conv::Text | Conv::Action => String::new(),
        Conv::Sec5 => (v.max(0) * TURN_TIMER_STEP).to_string(),
        Conv::DaySpeed => DAY_STEPS[(v.max(0) as usize).min(DAY_STEPS.len() - 1)].to_string(),
    }
}

/// Текст файла с новыми значениями: существующий ключ — на месте, новый — в конец.
pub(crate) fn put(text: &str, vals: &[(&str, String)]) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    for (k, v) in vals {
        let hit = lines
            .iter_mut()
            .rev()
            .find(|l| l.split_once('=').is_some_and(|(a, _)| a.trim() == *k));
        match hit {
            Some(l) => *l = format!("{k}={v}"),
            None => lines.push(format!("{k}={v}")),
        }
    }
    let mut s = lines.join("\r\n");
    s.push_str("\r\n");
    s
}

/// Языки установки: файлы `INSTALL_*.TXT` (UTF-16 с меткой или ANSI) — код `Lang`, подпись `LangName`.
fn languages(game: &Path) -> Vec<(String, String)> {
    let Ok(rd) = std::fs::read_dir(game) else {
        return vec![];
    };
    let mut out: Vec<(String, String)> = rd
        .filter_map(Result::ok)
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_uppercase();
            n.starts_with("INSTALL_") && n.ends_with(".TXT")
        })
        .filter_map(|e| {
            let d = std::fs::read(e.path()).ok()?;
            let t = if d.starts_with(&[0xFF, 0xFE]) {
                let u: Vec<u16> = d[2..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .collect();
                String::from_utf16_lossy(&u)
            } else {
                decode(&d)
            };
            let code = get(&t, "Lang")?.to_string();
            let name = get(&t, "LangName").unwrap_or(&code).to_string();
            Some((code, name))
        })
        .collect();
    out.sort();
    out
}

/// Язык, выбранный в настройках: `Lang.txt` своей папки пользователя; файла нет — `None`.
pub fn chosen_lang() -> Option<String> {
    lang_in(&super::main_menu::profile_dir()?)
}

fn lang_in(dir: &Path) -> Option<String> {
    let d = std::fs::read(dir.join("Lang.txt")).ok()?;
    let code = get(&decode(&d), "Lang")?.trim().to_string();
    (!code.is_empty()).then_some(code)
}

/// Признаки установки (`INSTALL.TXT`, `ключ=Yes`).
fn install_flags(game: &Path) -> Option<Vec<String>> {
    let d = std::fs::read(game.join("INSTALL.TXT")).ok()?;
    let t = decode(&d);
    Some(
        t.lines()
            .filter_map(|l| l.split_once('='))
            .filter(|(_, v)| truthy(v.trim()))
            .map(|(k, _)| k.trim().to_string())
            .collect(),
    )
}

/// Высота текста по плоскостям знаков: `низ − верх + 2`.
pub(super) fn text_h(f: &Font, lines: &[String]) -> i32 {
    let lh = f.line_height();
    let (mut t, mut b) = (0, 0);
    for (i, s) in lines.iter().enumerate() {
        let ln = aft::layout(f, s);
        let base = i as i32 * lh;
        t = t.min(base + ln.rect.1);
        b = b.max(base + ln.rect.3);
    }
    b - t + 2
}

/// Бегунок ползунка от левого края списка: `x + 1 + round(143 · доля)`.
fn thumb_x(pos: i32, min: i32, max: i32) -> i32 {
    let span = (max - min).max(1);
    let k = f64::from((pos - min).clamp(0, span)) / f64::from(span);
    TRACK_X + 1 + (f64::from(TRACK_W - 1) * k).round_ties_even() as i32
}

/// Позиция ползунка по мыши: `dx` — от левого края дорожки (у ползунка — 27), `Round(dx / 143 · (max − min)) +
/// min`, в пределах `[min, max]`.
pub(super) fn track_pos(dx: i32, min: i32, max: i32) -> i32 {
    let k = f64::from(dx) / f64::from(TRACK_W - 1);
    ((f64::from(max - min) * k).round_ties_even() as i32 + min).clamp(min, max.max(min))
}

/// Удержание кнопки ползунка: `next` — когда следующий шаг; `true` — пора шагнуть.
pub(super) fn slider_repeat(next: &mut Option<u64>, now: u64) -> bool {
    match *next {
        None => {
            *next = Some(now + SL_FIRST_MS);
            false
        }
        Some(t) if now >= t => {
            *next = Some(now + SL_REPEAT_MS);
            true
        }
        Some(_) => false,
    }
}

/// Готовим обе записи до замены. Если язык заменить не удалось,
/// восстанавливаем прежний CFG.TXT, пока его не изменила другая копия.
fn save_profile(
    file: &Path,
    bytes: &[u8],
    language: Option<&str>,
    old: Option<&[u8]>,
) -> Result<(), String> {
    use crate::safe_file::{prepare, read, write};
    use mv_server::savegame::BUSY;
    let cfg_err = |e: std::io::Error| format!("CFG.TXT — {e}");
    let cfg = prepare(file, bytes).map_err(cfg_err)?;
    let lang = language
        .map(|code| {
            let text = format!("Lang={code}\r\n");
            prepare(&file.with_file_name("Lang.txt"), text.as_bytes())
                .map_err(|e| format!("Lang.txt — {e}"))
        })
        .transpose()?;
    cfg.commit(BUSY).map_err(cfg_err)?;
    if let Some(lang) = lang
        && let Err(e) = lang.commit(BUSY)
    {
        let rollback = if read(file).is_ok_and(|data| data.as_deref() == Some(bytes)) {
            match old {
                Some(previous) => write(file, previous),
                None => std::fs::remove_file(file),
            }
        } else {
            Err(std::io::Error::other("CFG.TXT изменён или недоступен"))
        };
        if let Err(reason) = rollback {
            return Err(format!(
                "Lang.txt — {e}. CFG.TXT был записан, вернуть прежние настройки не удалось ({reason})"
            ));
        }
        return Err(format!("Lang.txt — {e}"));
    }
    Ok(())
}

impl Settings {
    pub fn open(form: &mut Form, res: &mut Res, game: Option<(&Path, &str)>) -> Self {
        let template = cfg_template(game.map(|(dir, _)| dir));
        Self::open_cfg(form, res, game, template, own_cfg())
    }

    fn open_cfg(
        form: &mut Form,
        res: &mut Res,
        game: Option<(&Path, &str)>,
        template: String,
        own: Option<String>,
    ) -> Self {
        let (langs, flags) = match game {
            Some((dir, _)) => (languages(dir), install_flags(dir)),
            None => (vec![], None),
        };
        let text = own.unwrap_or_else(|| template.clone());
        // Язык — на котором игра идёт: у установки выбранного может не быть.
        let cur = game
            .map(|(dir, lang)| {
                let inst = mv_data::Install::open(dir, lang).ok();
                inst.and_then(|i| i.lang).unwrap_or_else(|| lang.into())
            })
            .unwrap_or_else(|| "Rus".into());
        let mut langs = langs;
        if !langs.iter().any(|(c, _)| *c == cur) {
            langs.push((cur.clone(), cur.clone()));
        }
        let extra_modes = ["VideoMode", "RobotResolution"].map(|key| {
            get(&text, key)
                .or_else(|| get(&template, key))
                .and_then(extra_mode)
        });
        let mut vals: [Vec<i32>; 6] = std::array::from_fn(|g| {
            GROUPS[g]
                .iter()
                .map(|d| {
                    if d.conv == Conv::Lang {
                        return langs.iter().position(|(c, _)| *c == cur).unwrap_or(0) as i32;
                    }
                    if d.conv == Conv::Mode {
                        return get(&text, d.key)
                            .or_else(|| get(&template, d.key))
                            .map_or_else(mode_auto, mode_pos);
                    }
                    // Журналы боёв без своего ключа — прежний выбор экрана боёв.
                    let def = if d.key == "MvBattleLogs" {
                        i32::from(battle_logs_legacy())
                    } else {
                        d.def
                    };
                    let v = get(&text, d.key)
                        .or_else(|| get(&template, d.key))
                        .map_or(def, |v| read(d, v));
                    let v = if d.key == "MvDeathPenalty" {
                        old_capsule(v, &text, &template)
                    } else {
                        v
                    };
                    match d.ui {
                        Ui::Slider(min, max, _) => v.clamp(min, max),
                        Ui::Radio(_) | Ui::Text(_) | Ui::Button => v,
                    }
                })
                .collect()
        });
        let texts: std::collections::BTreeMap<&'static str, String> = GROUPS
            .iter()
            .flat_map(|g| g.iter())
            .filter(|d| d.conv == Conv::Text)
            .map(|d| {
                let v = match d.key {
                    "MvServer" => server_from(Some(&text), &template),
                    k => get(&text, k)
                        .or_else(|| get(&template, k))
                        .unwrap_or("")
                        .trim()
                        .to_string(),
                };
                (d.key, v)
            })
            .collect();
        let locked = party_locked();
        if let Some(v) = locked {
            vals[G_MULTI][M_TIMER] = v;
            vals[G_MULTI][M_TREASURY] =
                i32::from(party_with(|p| p.host_private_treasury).unwrap_or_default());
            vals[G_MULTI][M_STORAGE] =
                i32::from(party_with(|p| p.host_private_storage).unwrap_or_default());
            vals[G_MULTI][M_MAPS] =
                i32::from(party_with(|p| p.host_private_maps).unwrap_or_default());
            vals[G_MULTI][M_SURVEY] =
                i32::from(party_with(|p| p.host_private_survey).unwrap_or_default());
            vals[G_MULTI][M_PROBES] =
                i32::from(party_with(|p| p.host_private_probes).unwrap_or_default());
            let (side, story) = party_with(|p| p.host_private_clan).unwrap_or_default();
            vals[G_MULTI][M_SIDE] = i32::from(side);
            vals[G_MULTI][M_STORY] = i32::from(story);
            vals[G_MULTI][M_CHAT] = i32::from(party_locked_chat().unwrap_or(true));
            let death = party_with(|p| p.host_death)
                .flatten()
                .unwrap_or((2, false, 0));
            vals[G_MULTI][M_DEATH] = i32::from(death_option((death.0, death.1)));
            vals[G_MULTI][M_RETURN] = i32::from(death.2);
            let (battle, max) = party_with(|p| p.host_battle).flatten().unwrap_or_default();
            vals[G_MULTI][M_MAXP] = mv_proto::max_players(max) as i32;
            vals[G_MULTI][M_ROBOT] = i32::from(battle.robot);
            vals[G_MULTI][M_REWARD] = i32::from(battle.robot_scale);
            vals[G_MULTI][M_JROBOT] = battle.robot_join.code() as i32;
            vals[G_MULTI][M_JQUEST] = battle.quest_join.code() as i32;
            vals[G_MULTI][M_QVOTE] = i32::from(battle.quest_majority);
            vals[G_MULTI][M_PFINE] = i32::from(battle.prison_fine);
            vals[G_MULTI][M_JARCADE] = battle.arcade_join.code() as i32;
            vals[G_MULTI][M_ARCADE] = i32::from(battle.arcade);
            let flow = party_with(|p| p.host_flow).flatten().flatten();
            vals[G_MULTI][M_MODE] = i32::from(flow.is_some());
            if let Some(s) = flow {
                vals[G_MULTI][M_SPEED] = day_step_of(s);
            }
        }
        let tab_y = ["ButGroup0", "ButGroup1", "ButGroup2"]
            .map(|n| form.find(n).map_or(0, |id| form.nodes[id].pos.1));
        let mut s = Self {
            cfg: res.cfg.clone(),
            font: res.font("Font.2Normal"),
            host_view: locked.is_some(),
            host_owner: party_with(|p| p.owner).unwrap_or(false),
            extra_modes,
            init: vals.clone(),
            vals,
            langs,
            flags,
            text,
            texts_init: texts.clone(),
            texts,
            edit: None,
            battle: false,
            mode_state: 0,
            mode_leave: None,
            group: 0,
            scroll: 0,
            content: 0,
            rows: vec![],
            hover: None,
            sl_hover: None,
            sl_pressed: None,
            sl_next: None,
            drag: None,
            sb: Default::default(),
            caps: ["Bm.SB.2V2_TopN", "Bm.SB.2V2_BottomN"]
                .iter()
                .filter_map(|k| res.frame(k).map(|r| (k.to_string(), r)))
                .collect(),
            tab_y,
            mode_at: ["ModeLeftPanel", "ModeRightPanel"]
                .map(|n| form.find(n).map_or((0, 0), |id| form.nodes[id].pos)),
            update_row: false,
            update_shown: (String::new(), false),
        };
        // Предупреждения: бой — своя программа, модов в настройках нет.
        form.set_text("Warning", "");
        form.set_active("WarningMod", false);
        if let Some(id) = form.find("ButGroup3") {
            form.nodes[id]
                .p
                .insert("CaptionText".into(), "МУЛЬТИПЛЕЕР".into());
        }
        form.set_active("LabelHelp", false);
        s.set_mode(form, false);
        s
    }

    /// Строка «Обновление Multiverse» с кнопкой «Проверить» — только в главном меню.
    pub fn with_update(&mut self, form: &mut Form) {
        self.update_row = true;
        self.build(form);
    }

    /// Кадр: ход проверки или загрузки сменился — строка обновления заново.
    pub fn update_tick(&mut self, form: &mut Form) {
        if !self.update_row {
            return;
        }
        let now = (
            crate::selfupdate::status_line(),
            crate::selfupdate::can_check(),
        );
        if now != self.update_shown {
            self.update_shown = now;
            if self.group == G_MULTI {
                self.restyle(form);
            }
        }
    }

    /// Подпись строки с кнопкой и где кнопка: значение в той же строке, если входит левее кнопки; иначе
    /// второй строкой — тоже левее кнопки, если входит, а нет — кнопка под подписью (`true`).
    fn button_label(&self, form: &Form, d: &Def) -> (String, bool) {
        let t = self.button_text(d);
        let bw = form
            .find("ButGroup0")
            .map_or(124, |id| form.nodes[id].size.0);
        let Some(f) = &self.font else {
            return (t, false);
        };
        let fits = |s: &str| {
            s.split("<br>")
                .all(|l| aft::layout(f, l).rect.2 <= W - bw - BUTTON_GAP)
        };
        if fits(&t) {
            return (t, false);
        }
        let two = t.replacen(": ", ":<br>", 1);
        let below = !fits(&two);
        (two, below)
    }

    fn button_text(&self, d: &Def) -> String {
        self.lang(d.cap).replace("<Value>", &update_line())
    }

    fn lang(&self, key: &str) -> String {
        build::lang(&self.cfg, &format!("FormCfgSettings.{key}"))
            .or_else(|| {
                MV_TEXT
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, t)| (*t).to_string())
            })
            .unwrap_or_default()
    }

    /// Вкладка без выбора: «Мультиплеер» у вошедшего в партию «ВОЙТИ» (пароль своей партии — [`Self::fixed`]).
    fn locked(&self, g: usize) -> bool {
        g == G_MULTI && self.host_view
    }

    /// Пункта в списке нет: пароль чужой партии вошедшему не показывают.
    fn hidden(&self, d: &Def) -> bool {
        self.host_view && !self.host_owner && lock_row(d)
    }

    /// Пункт без выбора: правила партии у вошедшего; пароль своей партии хозяин меняет и вернувшись в неё.
    fn fixed(&self, g: usize, d: &Def) -> bool {
        self.locked(g) && !(self.host_owner && lock_row(d))
    }

    /// Вариант запрещён: нет признака установки; язык — никогда (мир в меню не загружен).
    fn disabled(&self, flag: &str) -> bool {
        !flag.is_empty()
            && self
                .flags
                .as_ref()
                .is_some_and(|f| !f.iter().any(|x| x == flag))
    }

    /// Варианты пункта: значение, подпись, признак.
    fn options(&self, d: &Def) -> Vec<(i32, String, &'static str)> {
        match (d.conv, d.ui) {
            (Conv::Lang, _) => self
                .langs
                .iter()
                .enumerate()
                .map(|(i, (_, n))| (i as i32, n.clone(), ""))
                .collect(),
            (_, Ui::Radio(o)) => o
                .iter()
                .map(|&(v, k, f)| {
                    let t = self.lang(k);
                    let t = if k.starts_with("Mv") {
                        cap_first(&t)
                    } else {
                        t
                    };
                    (v, t, f)
                })
                .collect(),
            _ => vec![],
        }
    }

    /// Выбранный вариант при значении `v`.
    fn picked(d: &Def, opts: &[(i32, String, &str)], v: i32) -> Option<usize> {
        opts.iter().position(|o| o.0 == v).or_else(|| {
            let top = opts.iter().enumerate().max_by_key(|(_, o)| o.0)?;
            (d.ge && v > top.1.0).then_some(top.0)
        })
    }

    fn extra_mode(&self, d: &Def) -> Option<(i32, i32)> {
        self.extra_modes[usize::from(d.key == "RobotResolution")]
    }

    fn slider_ui(&self, d: &Def) -> Ui {
        match d.ui {
            Ui::Slider(min, _, fmt) if d.conv == Conv::Samples => {
                Ui::Slider(min, samples().len() as i32 - 1, fmt)
            }
            Ui::Slider(min, _, fmt) if d.conv == Conv::Mode => Ui::Slider(
                min,
                mode_auto() + i32::from(self.extra_mode(d).is_some()),
                fmt,
            ),
            ui => ui,
        }
    }

    /// Значение своей строки ползунка по словам: первая строка — не шире места левее «−» ([`VALUE_W`]), остальные
    /// (ниже ползунка) — в ширину списка; скобка — одним куском, «(задаёт хост)» не рвётся. Без шрифта — одной строкой.
    fn fit_value(&self, value: &str) -> Vec<String> {
        let Some(font) = self.font.as_deref() else {
            return vec![value.to_string()];
        };
        let mut parts: Vec<String> = Vec::new();
        for w in value.split(' ') {
            match parts.last_mut() {
                Some(p) if p.starts_with('(') && !p.ends_with(')') => {
                    p.push(' ');
                    p.push_str(w);
                }
                _ => parts.push(w.to_string()),
            }
        }
        let mut lines: Vec<String> = Vec::new();
        for p in parts {
            let max = if lines.len() < 2 && !self.locked(self.group) {
                VALUE_W
            } else {
                W
            };
            match lines.last_mut() {
                Some(l) if aft::layout(font, &format!("{l} {p}")).rect.2 <= max => {
                    l.push(' ');
                    l.push_str(&p);
                }
                _ => lines.push(p),
            }
        }
        lines
    }

    /// В чужой партии вместо переключателей показываем выбранный хостом ответ (свой выбор игрока — журналы боёв — без
    /// «задаёт хост»).
    fn radio_text(&self, d: &Def, v: i32) -> String {
        let cap = self.lang(d.cap);
        if !self.fixed(self.group, d) {
            return if d.key.starts_with("Mv") {
                cap
            } else {
                format!("{cap}.")
            };
        }
        let opts = self.options(d);
        let value = Self::picked(d, &opts, v).map_or(String::new(), |k| opts[k].1.to_lowercase());
        // Кружков справа нет — подпись в одну строку, значение второй (перенос подписи — только ради кружков).
        let cap = cap.replace("<br>", " ");
        let cap = cap.trim_end_matches(':');
        if own_choice(d.key) {
            return format!("{cap}:<br><color={VALUE}>{value}</color>");
        }
        format!(
            "{cap}:<br><color={VALUE}>{value} ({})</color>",
            self.lang("MvHost")
        )
    }

    /// Подпись ползунка с числом.
    fn slider_text(&self, d: &Def, v: i32) -> String {
        let hl = |s: &str| format!("<color={VALUE}>{s}</color>");
        let Ui::Slider(_, _, fmt) = d.ui else {
            return String::new();
        };
        let value = match fmt {
            Fmt::Num => v.to_string(),
            Fmt::Players => {
                if self.host_view {
                    format!("{v} ({})", self.lang("MvHost"))
                } else {
                    v.to_string()
                }
            }
            Fmt::Mode => match modes()
                .get(v as usize)
                .map(|&(w, h, _)| (w, h))
                .or_else(|| self.extra_mode(d))
            {
                Some((w, h)) if w > 0 => format!("{w}x{h}"),
                _ => self.lang("HelpAuto"),
            },
            Fmt::Samples => samples()[(v.max(0) as usize).min(samples().len() - 1)].to_string(),
            Fmt::Forsage => match v {
                0 => self.lang("ForsageTurnOffNever"),
                100.. => self.lang("ForsageTurnOffAlways"),
                _ => self
                    .lang("ForsageTurnOffStep")
                    .replace("<Value>", &(100 - v).to_string()),
            },
            Fmt::DaySpeed => {
                let t = match DAY_STEPS[(v.max(0) as usize).min(DAY_STEPS.len() - 1)] {
                    0 => self.lang("MvDayMax"),
                    ms => format!("{} на сутки", super::flow_bar::dur_text(ms)),
                };
                if self.host_view {
                    format!("{t} ({})", self.lang("MvHost"))
                } else {
                    t
                }
            }
            Fmt::ReturnDays => {
                let t = if v == 0 {
                    self.lang("MvTimerOff")
                } else {
                    format!("{v} сут.")
                };
                if self.host_view {
                    format!("{t} ({})", self.lang("MvHost"))
                } else {
                    t
                }
            }
            Fmt::Timer => {
                let s = v.max(0) * TURN_TIMER_STEP;
                let t = match (s / 60, s % 60) {
                    // Таймер хода в непрерывных ходах не действует.
                    _ if self.vals[G_MULTI][M_MODE] != 0 && self.host_view => {
                        self.lang("MvTimerFlowHost")
                    }
                    _ if self.vals[G_MULTI][M_MODE] != 0 => self.lang("MvTimerFlow"),
                    (0, 0) => self.lang("MvTimerOff"),
                    (0, s) => format!("{s} с"),
                    (m, 0) => format!("{m} мин"),
                    (m, s) => format!("{m} мин {s} с"),
                };
                if self.host_view {
                    format!("{t} ({})", self.lang("MvHost"))
                } else {
                    t
                }
            }
            Fmt::TurnSave => match v {
                0 => self.lang("TurnSaveStepNever"),
                1 => self.lang("TurnSaveStep1"),
                2..=4 => self
                    .lang("TurnSaveStep2")
                    .replace("<Value>", &v.to_string()),
                _ => self
                    .lang("TurnSaveStep3")
                    .replace("<Value>", &v.to_string()),
            },
        };
        let cap = self.lang(d.cap);
        if d.key.starts_with("Mv") && cap.contains("<br><Value>") {
            // Своё значение — отдельными строками: в строке с ползунком только то, что входит левее «−».
            let lines: Vec<String> = self.fit_value(&value).iter().map(|l| hl(l)).collect();
            cap.replace("<Value>", &lines.join("<br>"))
        } else if cap.contains("<Value>") || cap.contains("<Text>") {
            cap.replace("<Value>", &hl(&value))
                .replace("<Text>", &hl(&value))
        } else {
            format!("{cap} {}", hl(&value))
        }
    }

    /// Режим: картинки, подложки, вкладки, группа «Общее» / «Графика боёв»; прокрутка — в начало.
    fn set_mode(&mut self, form: &mut Form, battle: bool) {
        self.battle = battle;
        self.mode_state = 0;
        self.mode_leave = None;
        form.set_active("ModeLeft", !battle);
        form.set_active("ModeRight", battle);
        form.set_active("ModeLeftSmall", !battle);
        form.set_active("ModeRightSmall", battle);
        // Панель действующей кнопки — под большой картинкой (глубина −1, кнопка видна в её вырезе), недействующей — над
        // ней (−3): снимки `v31_set_open`, `v31_set_modeR`.
        for (n, act) in [("ModeLeftPanel", !battle), ("ModeRightPanel", battle)] {
            if let Some(id) = form.find(n) {
                form.nodes[id].depth = if act { -1.0 } else { -3.0 };
            }
        }
        form.set_active("ButGroup0", !battle);
        form.set_active("ButGroup3", !battle);
        let (y1, y2) = if battle {
            (self.tab_y[0], self.tab_y[1])
        } else {
            (self.tab_y[1], self.tab_y[2])
        };
        if let Some(id) = form.find("ButGroup1") {
            form.nodes[id].pos.1 = y1;
        }
        if let Some(id) = form.find("ButGroup2") {
            form.nodes[id].pos.1 = y2;
        }
        self.set_group(form, if battle { 3 } else { 0 });
    }

    /// Вид кнопок режима: действующая — ведёт в другой режим; в состоянии 0 её панель «утоплена» на
    /// (∓1, +4) — подложка, картинка и надпись вместе.
    fn mode_style(&self, form: &mut Form) {
        let (act, idle, k, dx) = if self.battle {
            ("ModeRight", "ModeLeft", 1, 1)
        } else {
            ("ModeLeft", "ModeRight", 0, -1)
        };
        let st = self.mode_state;
        let base = self.mode_at[k];
        let at = if st == 0 {
            (base.0 + dx, base.1 + 4)
        } else {
            base
        };
        form.move_to(&format!("{act}Panel"), at.0, at.1);
        let idle_at = self.mode_at[1 - k];
        form.move_to(&format!("{idle}Panel"), idle_at.0, idle_at.1);
        for (n, on) in [("ButtonN", st != 2), ("ButtonD", st == 2)] {
            form.set_active(&format!("{act}{n}"), on);
        }
        form.set_active(&format!("{idle}ButtonN"), true);
        form.set_active(&format!("{idle}ButtonD"), false);
        for (n, lit) in [(act, st == 1), (idle, false)] {
            let label = format!("{n}Name");
            if let Some(id) = form.find(&label) {
                let p = &mut form.nodes[id].p;
                p.insert(
                    "TextColor".into(),
                    if lit { "0,255,255" } else { "0,44,70" }.into(),
                );
                p.insert("TextShadow".into(), if lit { "0" } else { "1" }.into());
            }
        }
        form.relayout();
    }

    /// Группа: вкладка нажата, список заново, прокрутка в начало.
    fn set_group(&mut self, form: &mut Form, g: usize) {
        // Взятый ползунок — строка прежней вкладки: в новой строк меньше. В `build` сбрасывать
        // нельзя: он идёт и посреди перетаскивания.
        self.release();
        self.group = g;
        self.scroll = 0;
        let tab = match g {
            0 => "ButGroup0",
            1 | 3 => "ButGroup1",
            G_MULTI => "ButGroup3",
            _ => "ButGroup2",
        };
        for n in ["ButGroup0", "ButGroup1", "ButGroup2", "ButGroup3"] {
            if let Some(id) = form.find(n) {
                form.nodes[id].btn.down = n == tab;
            }
        }
        self.build(form);
        self.mode_style(form);
    }

    /// Список пунктов группы: разделитель, подпись, варианты или ползунок.
    fn build(&mut self, form: &mut Form) {
        form.clear_added("PanelSet");
        self.rows.clear();
        self.hover = None;
        self.sl_hover = None;
        let Some(set) = form.find("PanelSet") else {
            return;
        };
        let Some(font) = self.font.clone() else {
            return;
        };
        let list = form.add_child(set, Kind::Panel, Rect::new(0, 0, W, 0), 0.0);
        form.nodes[list].name = "MvSetList".into();
        let defs = GROUPS[self.group];
        let mut lines = Vec::<String>::new();
        if self.group == G_MULTI {
            if let Some((death, mode)) =
                party_with(|p| p.host_death.map(|d| (d, p.host_flow.flatten().is_some()))).flatten()
            {
                lines.push("Сейчас в партии".into());
                lines.push(rule_summary(mode, death));
            }
            lines.push(
                if self.host_view {
                    "Параметры сервера"
                } else {
                    "При создании и загрузке / правила хоста"
                }
                .into(),
            );
        }
        let mut y = 0;
        if !lines.is_empty() {
            y = text_h(&font, &lines) + 10;
            label(
                form,
                list,
                &lines,
                Rect::new(0, 0, W, y),
                "Left",
                "Top",
                VALUE,
            );
        }
        for (i, d) in defs.iter().enumerate() {
            if d.conv == Conv::Samples && samples().len() < 2 {
                continue;
            }
            if (d.ui == Ui::Button && !self.update_row) || self.hidden(d) {
                continue;
            }
            if i > 0 {
                // На 1 ниже места (снимки `v31_set_*`: все разделители трёх вкладок); у вкладки «Мультиплеер» — так же.
                image(form, list, "Line", Rect::new(0, y + 1, W, 14), 2.0);
                y += 16;
            }
            let v = self.vals[self.group][i];
            let text = match d.ui {
                Ui::Radio(_) => self.radio_text(d, v),
                Ui::Slider(..) => self.slider_text(d, v),
                Ui::Text(_) => self.lang(d.cap),
                Ui::Button => self.button_label(form, d).0,
            };
            let lines: Vec<String> = text.split("<br>").map(str::to_string).collect();
            let h = text_h(&font, &lines) + 4 + 1;
            let cap = label(
                form,
                list,
                &lines,
                Rect::new(0, y, W, h),
                "Left",
                "Top",
                NORMAL,
            );
            y += 2;
            let mut row = Row {
                item: i,
                label: cap,
                opts: vec![],
                slider: None,
                edit: None,
                button: None,
            };
            match d.ui {
                Ui::Slider(..) | Ui::Radio(_) if self.fixed(self.group, d) => y += h - 2,
                Ui::Radio(_) => {
                    let opts = self.options(d);
                    let init = Self::picked(d, &opts, self.init[self.group][i]);
                    for (k, (_, name, _)) in opts.iter().enumerate() {
                        let oh = (text_h(&font, std::slice::from_ref(name)) + 4).max(17);
                        let c = if init == Some(k) { PICKED } else { NORMAL };
                        let sw = image(form, list, "SwitchN", Rect::new(SWITCH_X, y, 17, 17), 1.0);
                        let l = label(
                            form,
                            list,
                            std::slice::from_ref(name),
                            Rect::new(0, y, OPT_W, oh),
                            "Right",
                            "CenterEx",
                            c,
                        );
                        row.opts.push((sw, l));
                        y += oh + 5;
                    }
                }
                Ui::Slider(..) => {
                    let mut im = |k: &str, x: i32, w: i32, kx: &str, depth: f64| {
                        let id = image(form, list, k, Rect::new(x, y, w, 20), depth);
                        form.nodes[id].p.insert("KindX".into(), kx.into());
                        id
                    };
                    row.slider = Some(SliderNodes {
                        minus: im("TrackLeftN", SL_X, 27, "Left", 1.0),
                        plus: im("TrackRightN", PLUS_X, 28, "Left", 1.0),
                        lit: im("TrackRight", TRACK_X, TRACK_W, "Left", 1.0),
                        dim: im("TrackLeft", TRACK_X, TRACK_W, "Right", 1.0),
                        pol: im("TrackPol", TRACK_X, 1, "Left", 0.5),
                        mark: im("TrackUp", TRACK_X, 7, "Left", 0.0),
                    });
                    y += if d.key.starts_with("Mv") {
                        26.max(h - 2)
                    } else {
                        26
                    };
                }
                Ui::Text(_) => {
                    // Поле — под подписью во всю ширину (как поля окна «Присоединиться»).
                    let ey = y - 2 + h;
                    let e = label(
                        form,
                        list,
                        &[String::new()],
                        Rect::new(0, ey, W, 21),
                        "Left",
                        "CenterEx",
                        EDIT_COLOR,
                    );
                    let n = &mut form.nodes[e];
                    n.name = format!("MvEdit{}", d.key);
                    n.p.insert("MvFill".into(), "8,16,28".into());
                    n.p.insert("MvBorder".into(), "40,70,110".into());
                    n.p.insert("CursorColor".into(), "255,200,90".into());
                    row.edit = Some(e);
                    y = ey + 21 + 4;
                }
                Ui::Button => {
                    // Кнопка — справа в строке подписи; подпись рядом не входит —
                    // под подписью, как прежде. Копия `ButGroup0`, как вкладки: картинки, звуки, шрифт, надпись текстом
                    // (у кнопок наборов надпись в картинке).
                    let below = self.button_label(form, d).1;
                    let by = if below { y - 2 + h } else { y - 2 };
                    if let Some(src) = form.find("ButGroup0") {
                        let (w, bh) = form.nodes[src].size;
                        let bx = if below {
                            0
                        } else {
                            form.nodes[cap].size.0 = W - w - BUTTON_GAP;
                            W - w
                        };
                        let id = form.add_child(list, Kind::Button, Rect::new(bx, by, w, bh), 1.0);
                        let p = form.nodes[src].p.clone();
                        let caption = self.lang("MvUpdateBtn");
                        let n = &mut form.nodes[id];
                        n.p = p;
                        n.p.remove("Pos");
                        n.p.remove("Kind");
                        n.btn.down = false;
                        n.name = "MvUpdateCheck".into();
                        n.p.insert("Name".into(), n.name.clone());
                        n.p.insert("CaptionText".into(), caption);
                        if let Some(img) = n.p.get("ImageNormal").cloned() {
                            n.p.entry("ImageDisable".into()).or_insert(img);
                        }
                        n.p.insert("CaptionColorDisable".into(), "128,128,128".into());
                        row.button = Some(id);
                        y = if below {
                            by + bh + 4
                        } else {
                            by + h.max(bh) + 4
                        };
                    } else {
                        y += h;
                    }
                }
            }
            self.rows.push(row);
        }
        self.content = y;
        form.nodes[list].size.1 = y;
        self.restyle(form);
    }

    fn view_h(form: &Form) -> i32 {
        form.find("PanelSet")
            .map_or(488, |id| form.nodes[id].size.1)
    }

    /// Состояние на экране: кружки, ползунки, подписи ползунков, прокрутка и полоса.
    fn restyle(&mut self, form: &mut Form) {
        let g = self.group;
        let view = Self::view_h(form);
        self.scroll = self.scroll.clamp(0, (self.content - view).max(0));
        let mut rebuild = false;
        for (r, row) in self.rows.clone().iter().enumerate() {
            let d = &GROUPS[g][row.item];
            let v = self.vals[g][row.item];
            if d.ui == Ui::Button {
                let (text, below) = self.button_label(form, d);
                let lines: Vec<String> = text.split("<br>").map(str::to_string).collect();
                // Значение перестало входить рядом с кнопкой (или снова входит) — строка другой высоты.
                rebuild |= lines.len() != form.nodes[row.label].text.len()
                    || row
                        .button
                        .is_some_and(|b| (form.nodes[b].pos.0 == 0) != below);
                form.nodes[row.label].text = lines;
                if let Some(b) = row.button {
                    form.nodes[b].btn.disable = !crate::selfupdate::can_check();
                }
            }
            if let Some(e) = row.edit {
                let t = self.texts.get(d.key).cloned().unwrap_or_default();
                let caret = self.edit.filter(|(k, _)| *k == d.key).map(|(_, c)| c);
                // Пустой «Сервер мультиплеера» вне правки — серая подпись, что это значит.
                let empty = t.is_empty() && caret.is_none();
                let hint = if d.key == "MvServer" {
                    SERVER_EMPTY
                } else {
                    PASSWORD_EMPTY
                };
                form.nodes[e].text = vec![if empty { hint.into() } else { t }];
                form.nodes[e].p.insert(
                    "TextColor".into(),
                    if empty {
                        SERVER_EMPTY_COLOR
                    } else {
                        EDIT_COLOR
                    }
                    .into(),
                );
                crate::forms::edit::mark(form, e, caret, true);
            }
            if !row.opts.is_empty() {
                let opts = self.options(d);
                let sel = Self::picked(d, &opts, v);
                for (k, &(sw, _)) in row.opts.iter().enumerate() {
                    let off = d.conv != Conv::Lang && self.disabled(opts[k].2);
                    let key = if sel == Some(k) {
                        "SwitchD"
                    } else if off {
                        "SwitchH"
                    } else if self.hover == Some((r, k)) {
                        "SwitchA"
                    } else {
                        "SwitchN"
                    };
                    set_img(form, sw, key);
                }
            }
            if let (Some(s), Ui::Slider(min, max, _)) = (row.slider, self.slider_ui(d)) {
                let t = thumb_x(v, min, max);
                let state = |side: i32, at_end: bool| {
                    if at_end {
                        "H"
                    } else if self.sl_pressed == Some((r, side)) && self.sl_hover == Some((r, side))
                    {
                        "D"
                    } else if self.sl_hover == Some((r, side)) {
                        "A"
                    } else {
                        "N"
                    }
                };
                set_img(form, s.minus, &format!("TrackLeft{}", state(-1, v <= min)));
                set_img(form, s.plus, &format!("TrackRight{}", state(1, v >= max)));
                let y = form.nodes[s.lit].pos.1;
                form.nodes[s.lit].size.0 = t - TRACK_X;
                form.nodes[s.dim].pos = (t + 1, y);
                form.nodes[s.dim].size.0 = PLUS_X - t - 1;
                form.nodes[s.pol].pos = (t, y);
                form.nodes[s.mark].pos = (t - 3, y);
            }
            let text = match d.ui {
                Ui::Slider(..) => Some(self.slider_text(d, v)),
                Ui::Radio(_) if self.fixed(g, d) => Some(self.radio_text(d, v)),
                _ => None,
            };
            if let Some(text) = text {
                let lines: Vec<String> = text.split("<br>").map(str::to_string).collect();
                // Перенос значения дал другое число строк — у строки другая высота: список заново.
                rebuild |= lines.len() != form.nodes[row.label].text.len();
                form.nodes[row.label].text = lines;
            }
        }
        if rebuild {
            self.build(form);
            return;
        }
        if let Some(list) = form.find("MvSetList") {
            form.nodes[list].pos.1 = -self.scroll;
        }
        if let Some(panel) = form.find("PanelSet").and_then(|s| form.nodes[s].parent) {
            let caps = &self.caps;
            // При `ΔH > 0` полоса растёт вместе со списком.
            let dh = (form.size.1 - 768).max(0);
            super::textscroll::bar_styled(
                form,
                panel,
                (BAR.0, BAR.1, BAR.2, BAR.3 + dh),
                (view, self.content, self.scroll),
                &|k| caps.get(k).copied(),
                "Set",
                "2V2",
            );
            // Над большой картинкой режима (глубина −2), как список.
            for n in &mut form.nodes {
                if n.name.starts_with("MvSbSet") {
                    n.depth = -4.0;
                }
            }
        }
        form.relayout();
    }

    /// Вариант под точкой: строка, вариант.
    fn option_at(&self, form: &Form, x: i32, y: i32) -> Option<(usize, usize)> {
        self.rows.iter().enumerate().find_map(|(r, row)| {
            row.opts
                .iter()
                .position(|&(sw, l)| form.nodes[sw].clip.has(x, y) || form.nodes[l].clip.has(x, y))
                .map(|k| (r, k))
        })
    }

    /// Кнопка ползунка под точкой: строка, −1 / +1.
    fn slider_btn_at(&self, form: &Form, x: i32, y: i32) -> Option<(usize, i32)> {
        self.rows.iter().enumerate().find_map(|(r, row)| {
            let s = row.slider?;
            if form.nodes[s.minus].clip.has(x, y) {
                Some((r, -1))
            } else if form.nodes[s.plus].clip.has(x, y) {
                Some((r, 1))
            } else {
                None
            }
        })
    }

    /// Дорожка ползунка под точкой (в видимой части списка).
    fn track_at(&self, form: &Form, x: i32, y: i32) -> Option<usize> {
        let view = form.find("PanelSet").map(|id| form.nodes[id].clip)?;
        if !view.has(x, y) {
            return None;
        }
        self.rows.iter().position(|row| {
            row.slider.is_some_and(|s| {
                let lit = &form.nodes[s.lit];
                Rect::new(lit.rect.x, lit.rect.y, TRACK_W, 20).has(x, y)
            })
        })
    }

    /// Кнопка режима под точкой: картинка или надпись действующей кнопки.
    fn mode_hit(&self, form: &Form, x: i32, y: i32) -> bool {
        let act = if self.battle { "ModeRight" } else { "ModeLeft" };
        [
            format!("{act}ButtonN"),
            format!("{act}ButtonD"),
            format!("{act}Name"),
        ]
        .iter()
        .filter_map(|n| form.find(n))
        .any(|id| form.nodes[id].active && form.nodes[id].clip.has(x, y))
    }

    fn sound(form: &mut Form, k: &str) {
        form.events.push(Event::Sound(format!("Sound.{k}")));
    }

    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        if let Some(r) = self.drag {
            self.drag_to(form, r, x);
            return;
        }
        // Увели мышь с нажатой кнопки ползунка — повтор кончается.
        if self.sl_pressed.is_some() && self.slider_btn_at(form, x, y) != self.sl_pressed {
            self.sl_pressed = None;
        }
        let h = self.option_at(form, x, y);
        let sb = self
            .slider_btn_at(form, x, y)
            .filter(|&(r, side)| self.can_step(r, side));
        if sb != self.sl_hover {
            if sb.is_some() {
                Self::sound(form, "ButtonEnter");
            } else {
                Self::sound(form, "ButtonLeave");
            }
        }
        let on_mode = self.mode_hit(form, x, y);
        if on_mode {
            self.mode_leave = None;
        } else if self.mode_state != 0 {
            self.mode_leave.get_or_insert_with(std::time::Instant::now);
        }
        let ms = match (on_mode, self.mode_state) {
            (true, 0) => {
                Self::sound(form, "ButtonEnter");
                1
            }
            (_, s) => s,
        };
        if (h, sb, ms) != (self.hover, self.sl_hover, self.mode_state) {
            self.hover = h;
            self.sl_hover = sb;
            self.mode_state = ms;
            self.restyle(form);
            self.mode_style(form);
        }
    }

    fn can_step(&self, r: usize, side: i32) -> bool {
        let Some(row) = self.rows.get(r) else {
            return false;
        };
        let d = &GROUPS[self.group][row.item];
        let v = self.vals[self.group][row.item];
        if self.locked(self.group) {
            return false;
        }
        match self.slider_ui(d) {
            Ui::Slider(min, max, _) => (side < 0 && v > min) || (side > 0 && v < max),
            Ui::Radio(_) | Ui::Text(_) | Ui::Button => false,
        }
    }

    fn preview_gamma(&self) {
        let pos = |key: &str| {
            GRAPH
                .iter()
                .position(|d| d.key == key)
                .map_or(50, |i| self.vals[1][i])
        };
        if let Ok(mut g) = LIVE.lock()
            && let Some((_, l)) = g.as_mut()
        {
            l.gamma = [pos("Brightness"), pos("Contrast")];
        }
    }

    fn drag_to(&mut self, form: &mut Form, r: usize, x: i32) {
        let Some(row) = self.rows.get(r) else {
            self.drag = None;
            return;
        };
        let d = &GROUPS[self.group][row.item];
        let Ui::Slider(min, max, _) = self.slider_ui(d) else {
            return;
        };
        if self.locked(self.group) {
            return;
        }
        let x0 = form.nodes[row.slider.map_or(row.label, |s| s.lit)].rect.x;
        let v = track_pos(x - x0, min, max);
        if v != self.vals[self.group][row.item] {
            self.vals[self.group][row.item] = v;
            if matches!(d.key, "Brightness" | "Contrast") {
                self.preview_gamma();
            }
            self.restyle(form);
        }
    }

    /// Шаг кнопки ползунка «−» / «+»; на краю кнопка запрещается — наведение с неё снято.
    fn slider_step(&mut self, form: &mut Form, (r, side): (usize, i32)) {
        if !self.can_step(r, side) {
            return;
        }
        let item = self.rows[r].item;
        self.vals[self.group][item] += side;
        if matches!(GROUPS[self.group][item].key, "Brightness" | "Contrast") {
            self.preview_gamma();
        }
        self.restyle(form);
        let (x, y) = form.mouse;
        let h = self
            .slider_btn_at(form, x, y)
            .filter(|&(r, s)| self.can_step(r, s));
        if h != self.sl_hover {
            self.sl_hover = h;
            self.restyle(form);
        }
    }

    /// Нажатие (после формы): вкладка, вариант, кнопка и дорожка ползунка, кнопка
    /// режима.
    pub fn mouse_down(&mut self, form: &mut Form) {
        let (x, y) = form.mouse;
        if self.edit_click(form, x, y) {
            return;
        }
        if let Some(b) = form.hover {
            let name = form.nodes[b].name.clone();
            let g = match (name.as_str(), self.battle) {
                ("ButGroup0", false) => Some(0),
                ("ButGroup1", false) => Some(1),
                ("ButGroup2", false) => Some(2),
                ("ButGroup3", false) => Some(G_MULTI),
                ("ButGroup1", true) => Some(3),
                ("ButGroup2", true) => Some(4),
                _ => None,
            };
            if let Some(g) = g {
                if g == self.group {
                    // Залипающая кнопка второй раз не отжимается.
                    form.nodes[b].btn.down = true;
                    form.events.retain(|e| *e != Event::Click(name.clone()));
                } else {
                    self.set_group(form, g);
                }
                return;
            }
        }
        if let Some((r, k)) = self.option_at(form, x, y) {
            let row = &self.rows[r];
            let d = &GROUPS[self.group][row.item];
            let opts = self.options(d);
            if d.conv == Conv::Lang || !self.disabled(opts[k].2) {
                self.vals[self.group][row.item] = opts[k].0;
                Self::sound(form, "ButtonClick");
                self.restyle(form);
            }
            return;
        }
        if let Some((r, side)) = self.slider_btn_at(form, x, y) {
            if self.can_step(r, side) {
                self.sl_pressed = Some((r, side));
                self.sl_next = None;
                Self::sound(form, "ButtonClick");
                self.slider_step(form, (r, side));
            }
            return;
        }
        if let Some(r) = self.track_at(form, x, y) {
            self.drag = Some(r);
            self.drag_to(form, r, x);
            return;
        }
        if self.mode_hit(form, x, y) {
            self.mode_state = 2;
            Self::sound(form, "ButtonClick");
            self.mode_style(form);
            return;
        }
        // Полоса прокрутки: кнопки — на 28, дорожка — на страницу, сразу (дальше — повтор, [`Self::sb_tick`]).
        let page = Self::view_h(form);
        if let Some(dy) = self.sb.down(form, "Set", self.scroll, (WHEEL, page)) {
            self.scroll += dy;
            self.restyle(form);
            super::textscroll::look(form, "Set", &self.sb);
        }
    }

    /// Кадр: повтор удерживаемой кнопки ползунка и полосы прокрутки, таскание бегунка, картинки частей по состоянию.
    pub fn sb_tick(&mut self, form: &mut Form, now: u64) {
        if self
            .mode_leave
            .is_some_and(|at| at.elapsed() >= std::time::Duration::from_millis(20))
        {
            self.mode_leave = None;
            if self.mode_state != 0 {
                Self::sound(form, "ButtonLeave");
                self.mode_state = 0;
                self.mode_style(form);
            }
        }
        // Удерживаемая кнопка ползунка повторяет шаг.
        if let Some(b) = self.sl_pressed
            && slider_repeat(&mut self.sl_next, now)
        {
            self.slider_step(form, b);
        }
        let view = Self::view_h(form);
        if let Some(t) = self.sb.tick(
            form,
            "Set",
            now,
            (view, self.content, self.scroll),
            (WHEEL, view),
        ) {
            self.scroll = t;
            self.restyle(form);
        }
        super::textscroll::look(form, "Set", &self.sb);
    }

    /// Кнопка мыши отпущена не над окном игры (окно потеряло фокус) или вкладка сменилась: ползунки больше не держит.
    pub fn release(&mut self) {
        self.drag = None;
        self.sl_pressed = None;
        self.sb.up();
    }

    /// Отпускание: кнопки низа, кнопка ползунка, кнопка режима.
    pub fn mouse_up(&mut self, form: &mut Form, clicks: &[String]) -> Option<Out> {
        self.drag = None;
        self.sb.up();
        for c in clicks {
            match c.as_str() {
                "Ok" => {
                    return Some(self.apply(super::main_menu::profile_dir()));
                }
                "Cancel" => return Some(Out::Close),
                "ButAUp" => return Some(self.preset(form, Preset::High)),
                "ButAMiddle" => return Some(self.preset(form, Preset::Middle)),
                "ButADown" => return Some(self.preset(form, Preset::Low)),
                "ButAAuto" => return Some(self.preset(form, Preset::Auto)),
                "MvUpdateCheck" if crate::selfupdate::can_check() => {
                    return Some(Out::UpdateCheck);
                }
                _ => {}
            }
        }
        let (x, y) = form.mouse;
        if self.sl_pressed.take().is_some() {
            self.sl_hover = self
                .slider_btn_at(form, x, y)
                .filter(|&(r, s)| self.can_step(r, s));
            self.restyle(form);
        }
        if self.mode_state == 2 {
            if self.mode_hit(form, x, y) {
                self.set_mode(form, !self.battle);
            } else {
                self.mode_state = 0;
                self.mode_style(form);
            }
            return None;
        }
        // Отпускание на недействующей кнопке режима: вкладка — первая в режиме, прокрутка — в начало.
        let idle = if self.battle { "ModeLeft" } else { "ModeRight" };
        let on_idle = [format!("{idle}ButtonN"), format!("{idle}Name")]
            .iter()
            .filter_map(|n| form.find(n))
            .any(|id| form.nodes[id].active && form.nodes[id].clip.has(x, y));
        if on_idle {
            self.set_group(form, if self.battle { 3 } else { 0 });
        }
        None
    }

    /// `Enter` — «Применить», `Esc` — «Отменить».
    pub fn key(&mut self, code: &str) -> Option<Out> {
        match code {
            "Enter" | "NumpadEnter" => Some(self.apply(super::main_menu::profile_dir())),
            "Escape" => Some(Out::Close),
            _ => None,
        }
    }

    pub fn wheel(&mut self, form: &mut Form, lines: i32) {
        self.scroll -= lines * WHEEL;
        self.restyle(form);
    }

    /// Подсказка кнопок низа: видна, пока мышь над одной из шести кнопок.
    pub fn help(&self, form: &mut Form) {
        let text = form.help_text(&self.cfg).unwrap_or_default();
        let Some(id) = form.find("LabelHelp") else {
            return;
        };
        let n = &form.nodes[id];
        if n.active != !text.is_empty() || n.text.concat() != text {
            form.set_text("LabelHelp", &text);
            form.set_active("LabelHelp", !text.is_empty());
        }
    }

    /// Набор: пункты всех групп — как выбранные мышью (запрещённый вариант и значение вне вариантов не
    /// ставятся), без звука; сообщение с «ОК».
    fn preset(&mut self, form: &mut Form, p: Preset) -> Out {
        for (k, v) in preset_values(p) {
            for (g, defs) in GROUPS.iter().enumerate() {
                for (i, d) in defs.iter().enumerate() {
                    if d.key != k {
                        continue;
                    }
                    // В таблице наборов — значения пунктов экрана; у «наоборот» — тоже (`Video` = 1 — фильмы есть).
                    match self.slider_ui(d) {
                        Ui::Slider(min, max, _) => self.vals[g][i] = v.clamp(min, max),
                        Ui::Text(_) | Ui::Button => {}
                        Ui::Radio(o) => {
                            if o.iter().any(|&(ov, _, f)| ov == v && !self.disabled(f)) {
                                self.vals[g][i] = v;
                            }
                        }
                    }
                }
            }
        }
        self.preview_gamma();
        self.restyle(form);
        let key = match p {
            Preset::High => "AutoMax",
            Preset::Middle => "AutoMiddle",
            Preset::Low => "AutoMin",
            Preset::Auto => "Auto",
        };
        Out::Notice(self.lang(key))
    }

    /// Новый текст `CFG.TXT` и язык: все группы по порядку; «только при смене» — если значение сменилось.
    fn changes(&self) -> (Vec<(&'static str, String)>, Option<String>) {
        let mut out = vec![];
        let mut lang = None;
        for (g, defs) in GROUPS.iter().enumerate() {
            for (i, d) in defs.iter().enumerate() {
                if self.fixed(g, d) {
                    continue;
                }
                let v = self.vals[g][i];
                if matches!(d.conv, Conv::Text | Conv::Action) {
                    continue;
                }
                if d.conv == Conv::Lang {
                    if v != self.init[g][i] {
                        lang = self.langs.get(v as usize).map(|l| l.0.clone());
                    }
                    continue;
                }
                if d.conv == Conv::Samples && samples().len() < 2 {
                    continue;
                }
                // Сохраняем заданную вручную частоту, если пару не меняли.
                if (d.on_change || (d.key == "VideoMode" && get(&self.text, d.key).is_some()))
                    && v == self.init[g][i]
                {
                    continue;
                }
                let value = if d.conv == Conv::Mode
                    && v > mode_auto()
                    && let Some((w, h)) = self.extra_mode(d)
                {
                    format!("{w},{h}")
                } else {
                    write(d, v)
                };
                out.push((d.key, value));
            }
        }
        // Капсула теперь в самом штрафе: прежняя строка файла его больше не меняет.
        if !self.locked(G_MULTI) && get(&self.text, "MvDeathCapsule").is_some() {
            out.push(("MvDeathCapsule", "False".into()));
        }
        // Строки (сервер мультиплеера) — не настройка партии: пишутся и у вошедшего в чужую партию.
        for (k, v) in &self.texts {
            if self.texts_init.get(k) != Some(v) {
                out.push((k, v.clone()));
            }
        }
        (out, lang)
    }

    /// Поле строки: щелчок по полю — в работу, мимо — из работы. `true` — по полю.
    fn edit_click(&mut self, form: &mut Form, x: i32, y: i32) -> bool {
        let g = self.group;
        let hit = self.rows.iter().find_map(|row| {
            let e = row.edit?;
            form.nodes[e]
                .rect
                .has(x, y)
                .then(|| GROUPS[g][row.item].key)
        });
        let was = self.edit.is_some();
        self.edit = hit.map(|k| (k, self.texts.get(k).map_or(0, |t| t.chars().count())));
        if hit.is_some() || was {
            self.restyle(form);
        }
        hit.is_some()
    }

    pub(super) fn editing(&self) -> bool {
        self.edit.is_some()
    }

    /// Клавиша у поля строки в работе: правка (стрелки, `Home`, `End`, `Backspace`, `Delete`, знаки, `Ctrl+V`),
    /// `Enter` / `Esc` / `Tab` — из работы. `true` — клавиша поля (дальше не идёт).
    pub fn edit_key(&mut self, form: &mut Form, code: &str, text: &str, ctrl: bool) -> bool {
        let Some((key, mut pos)) = self.edit else {
            return false;
        };
        let max = GROUPS
            .iter()
            .flat_map(|g| g.iter())
            .find_map(|d| match d.ui {
                Ui::Text(m) if d.key == key => Some(m),
                _ => None,
            })
            .unwrap_or(64);
        // Пароль партии — любые знаки `CFG.TXT` (cp1251), адрес сервера — без пробелов и только латиница.
        let password = key == "MvPartyPassword";
        let fits = |c: &char| {
            if password {
                !c.is_control() && (*c == '?' || super::new_game::cp1251_byte(*c) != *b"?")
            } else {
                c.is_ascii_graphic()
            }
        };
        let t = self.texts.entry(key).or_default();
        match code {
            "Enter" | "NumpadEnter" | "Escape" | "Tab" => {
                self.edit = None;
                self.restyle(form);
                return true;
            }
            _ => {}
        }
        if ctrl {
            if (matches!(text, "v" | "м" | "V" | "М") || code == "KeyV")
                && let Some(c) = crate::clipboard::get_text()
            {
                let c = crate::clipboard::one_line(&c);
                *t = (c.trim().chars())
                    .filter(|c| !password || fits(c))
                    .take(max)
                    .collect();
                pos = t.chars().count();
            }
        } else if !crate::forms::edit::key(t, &mut pos, code, false) {
            let text = if code == "Space" { " " } else { text };
            for c in text.chars().filter(fits) {
                crate::forms::edit::insert(t, &mut pos, c, max);
            }
        }
        self.edit = Some((key, pos));
        self.restyle(form);
        true
    }

    /// «Применить» в папке пользователя `dir`. Не записалось — окно не закрывается, и ничего не действует: иначе
    /// настройки молча вернулись бы прежними после перезапуска.
    fn apply(&self, dir: Option<PathBuf>) -> Out {
        let saved = dir
            .ok_or_else(|| "не найдена папка «Документы»".to_string())
            .and_then(|d| self.save(&d));
        match saved {
            Ok(true) => Out::Restart,
            Ok(false) => Out::Close,
            Err(e) => {
                eprintln!("ошибка сохранения настроек: {e}");
                Out::Failed(super::msgbox::error_text(
                    &format!("Ошибка сохранения настроек. {e}"),
                    Some(
                        "Проверьте, есть ли место на диске и не занят ли файл другой программой, и нажмите «Применить» \
                         ещё раз.",
                    ),
                ))
            }
        }
    }

    /// `CFG.TXT` и `Lang.txt` папки `dir`; `true` — нужен перезапуск.
    fn save(&self, dir: &Path) -> Result<bool, String> {
        let (vals, lang) = self.changes();
        let file = dir.join("CFG.TXT");
        let lost = |e: std::io::Error| format!("CFG.TXT — {e}");
        // Свой файл — каким он стал сейчас: стиль квеста пишет в него и другой экран. Не читается — не трогаем.
        let previous = crate::safe_file::read(&file).map_err(lost)?;
        let own = previous.as_deref().map(decode);
        let text = put(own.as_deref().unwrap_or(&self.text), &vals);
        let bytes: Vec<u8> = text
            .chars()
            .flat_map(super::new_game::cp1251_byte)
            .collect();
        save_profile(&file, &bytes, lang.as_deref(), previous.as_deref())?;
        let restart = live_reload() || lang.is_some();
        party_apply();
        // Пароль партии сменился: своей идущей партии — сразу.
        let was = password_of(
            self.init[G_MULTI][M_LOCK] != 0,
            self.texts_init.get("MvPartyPassword"),
        );
        let now = password_of(
            self.vals[G_MULTI][M_LOCK] != 0,
            self.texts.get("MvPartyPassword"),
        );
        if (!self.locked(G_MULTI) || self.host_owner) && was != now {
            let _ = party_with(|party| party.change_lock(now));
        }
        // Журналы боёв выключены: очередь неотправленных стирается, как прежде строкой экрана боёв и у
        // лаунчера (`sendlogs`).
        if !self.locked(G_MULTI)
            && self.init[G_MULTI][M_LOGS] != 0
            && self.vals[G_MULTI][M_LOGS] == 0
        {
            crate::matrixnet::logs::Logs::turn_off_saved_kit();
        }
        Ok(restart)
    }

    /// Состояние для журнала шагов: режим, группа, прокрутка, значения видимой группы с отличием от открытия.
    pub fn state(&self) -> String {
        let g = self.group;
        let diff: Vec<String> = GROUPS[g]
            .iter()
            .enumerate()
            .filter(|&(i, _)| self.vals[g][i] != self.init[g][i])
            .map(|(i, d)| format!("{}={}", d.key, self.vals[g][i]))
            .collect();
        format!(
            "настройки: {}, группа {g}, прокрутка {}/{}{}",
            if self.battle {
                "бои"
            } else {
                "космос"
            },
            self.scroll,
            self.content,
            if diff.is_empty() {
                String::new()
            } else {
                format!(", {}", diff.join(" "))
            }
        )
    }
}

pub(super) fn set_img(form: &mut Form, id: NodeId, key: &str) {
    form.nodes[id]
        .p
        .insert("Image".into(), format!("{IMG}{key}"));
}

pub(super) fn image(form: &mut Form, parent: NodeId, key: &str, r: Rect, depth: f64) -> NodeId {
    let id = form.add_child(parent, Kind::Image, r, depth);
    let n = &mut form.nodes[id];
    n.p.insert("Image".into(), format!("{IMG}{key}"));
    n.p.insert("KindX".into(), "Left".into());
    n.p.insert("KindY".into(), "Top".into());
    id
}

pub(super) fn label(
    form: &mut Form,
    parent: NodeId,
    lines: &[String],
    r: Rect,
    ax: &str,
    ay: &str,
    color: &str,
) -> NodeId {
    let id = form.add_child(parent, Kind::Label, r, 1.0);
    let n = &mut form.nodes[id];
    n.text = lines.to_vec();
    for (k, v) in [
        ("Font", "Font.2Normal"),
        ("TextColor", color),
        ("AlignX", ax),
        ("AlignY", ay),
        ("WordWrap", "False"),
    ] {
        n.p.insert(k.into(), v.into());
    }
    id
}
