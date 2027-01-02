//! Состояние клиента, экраны и ввод.
//!
//! Клиент ничего не считает: всё, что он показывает, — снимок, плёнка дня и сведения от сервера. Плёнка
//! проигрывается своим темпом ([`Film::sample`] по номеру кадра), приказы уходят серверу.

mod ambience;
pub(crate) mod anim;

mod bertor;
mod camera;
mod cheats;
mod flow_film;
mod fx;
mod fx_clock;
mod fx_dots;
mod fx_draw;
mod fx_particles;
mod hologram;
mod hover;
mod moons;
mod new_hole;
mod paths;
mod planet;
mod transit;
use planet::ReturnScreen;
mod scene;
mod sky;
mod stage;
mod star_card;
pub(crate) mod tails;
mod terron;

use crate::assets;
use crate::gfx::{Draw, Gfx, Inst, Pipe, TexId};
use crate::text::Fonts;
use camera::Camera;
use mv_core::Rng;
use mv_data::Vfs;
use mv_film::{FRAMES, Film, Pose};
use mv_proto::quick_name;
use mv_proto::{
    ClientMsg, Cmd, MeView, PlayerInfo, RejectCode, ServerMsg, Settings, StarInfo, StarView,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

/// Прокрутка вида системы: шаг `ScrollStep` точек каждые `ScrollTime` мс (оба — настройки,
/// `settings::Live`), полоса у края окна `ScrollSense` — 1.
const SCROLL_SENSE: f32 = 1.0;

fn scroll_edge((x, y): (f32, f32), (w, h): (f32, f32)) -> (f32, f32) {
    const OUTSIDE: f32 = 30.0;
    if !(-OUTSIDE..w + OUTSIDE).contains(&x) || !(-OUTSIDE..h + OUTSIDE).contains(&y) {
        return (0.0, 0.0);
    }
    let axis = |v: f32, max: f32| {
        if v < SCROLL_SENSE {
            -1.0
        } else if v >= max - SCROLL_SENSE {
            1.0
        } else {
            0.0
        }
    };
    (axis(x, w), axis(y, h))
}

/// После CursorLeft winit больше не передаёт движения. Точка нужна только для
/// прокрутки, передавать её кнопкам и подсказкам как наведение нельзя. По ней же — нажатие в окно, которое вернулось под
/// неподвижный курсор (`App::cursor_at`).
#[cfg(windows)]
pub fn outside_pointer(window: &winit::window::Window) -> Option<(f32, f32)> {
    use windows::Win32::{
        Foundation::{HWND, POINT},
        Graphics::Gdi::ScreenToClient,
        UI::WindowsAndMessaging::GetCursorPos,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    let mut pos = POINT::default();
    // SAFETY: окно заимствовано на всё время запроса, обе функции пишут в локальную точку.
    unsafe {
        GetCursorPos(&mut pos).ok()?;
        if !ScreenToClient(HWND(handle.hwnd.get() as _), &mut pos).as_bool() {
            return None;
        }
    }
    Some((pos.x as f32, pos.y as f32))
}
/// Группа звука петли экрана товаров `Sound.GoodsLoop`.
const GOODS_LOOP_GROUP: u32 = 900_001;
/// То же — петля экрана корабля `Sound.ShipLoop`.
const SHIP_LOOP_GROUP: u32 = 900_002;
/// Группы петель сигнала зондов `Sound.ProbeSignal<n>`: своя у каждого `n`.
const PROBE_LOOP_GROUP: u32 = 900_100;

/// Сведения звезды на начало суток `day` — карточки планет и предметов на их плёнке.
struct Morning {
    day: u32,
    info: mv_proto::StarInfo,
    items: Vec<mv_proto::SpaceItemInfo>,
}

/// Повтор плёнки `ML.Film`: запись истории, живая плёнка на время повтора, пауза.
struct Replay {
    sight: ReplaySight,
    idx: usize,
    /// Живые плёнка, звезда и начало проигрывания — вернуть при выходе.
    live: (Option<Film>, Option<StarView>, i64),
    /// Слежение экрана системы: у повтора оно своё, при выходе возвращается.
    follow: bool,
    /// Пауза: мс проигрывания, на которых стоит запись.
    paused: Option<u64>,
    /// Последняя запись кончилась, и повтор встал: часы показа в этот миг — с них идут хвост эффектов и таймеры сцены.
    rest: Option<i64>,
    /// Живые ворота экрана системы — вернуть при выходе.
    gates: Vec<fx::Gate>,
    /// Сколько эффектов скриптов и телепортов живой плёнки уже показано ([`Game::film_fx_at`], [`Game::tele_at`]) и какие
    /// станции ушли — вернуть при выходе.
    shown: (FilmSeen, FilmSeen, HashMap<u32, u32>),
    /// Дальность радара, записанная с плёнкой.
    range: f32,
}

/// Плёнка (звезда, сутки) и сколько её событий уже показано.
type FilmSeen = ((u32, u32), usize);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    System,
    Map,
}

/// PM_Gal и горячая клавиша подчиняются одной блокировке.
/// Плёнка под уже открытой картой не мешает вернуться к системе.
fn map_toggle(screen: Screen, locked: bool) -> Option<Screen> {
    match screen {
        Screen::Map => Some(Screen::System),
        Screen::System if locked => None,
        Screen::System => Some(Screen::Map),
    }
}

/// Настройки клиента для сервера: `FilmSpeed` 0…3 и `CountFilmSave` 1…100 (протоколы 93, 136).
fn film_cfg() -> (u8, u8) {
    let l = crate::screens::settings::live();
    (
        l.film_speed.clamp(0, 3) as u8,
        l.film_days.clamp(1, 100) as u8,
    )
}

/// Игрок с кораблём `ship` в многодневном перелёте.
fn me_flight(players: &[PlayerInfo], ship: u32) -> bool {
    players.iter().any(|p| p.ship == ship && p.flight)
}

/// Плёнку входа в систему держим с первого кадра до снятия Jump.
/// В гипере продолжается расчёт суток, а при перелёте со станцией открывается разговор.
fn wait_for_arrival(jump_shown: bool, in_hyper: bool, docked: bool) -> bool {
    jump_shown && !in_hyper && !docked
}

/// Выбранные орудия, достающие цель. И курсор, и приказ берут этот список.
fn aiming_slots(
    selected: u8,
    distance: f32,
    range: impl Fn(u8) -> Option<f32>,
) -> impl Iterator<Item = u8> {
    (0..5).filter(move |&k| selected & (1 << k) != 0 && range(k).is_some_and(|r| distance <= r))
}

/// Курсор режима «можно» (`…Full`) над кораблём, и над своим: перехватчики — не
/// дальше `icpt` и на него они ещё не идут, в том числе над станцией; сканер и разговор — в радиусе радара и не над
/// станцией, сканер ещё и не над доминатором. Запретов и «можно ли целить» курсор не проверяет.
fn mode_cursor_full(
    mode: PickMode,
    distance: f32,
    radar: f32,
    swarmed: bool,
    dominator: bool,
    station: bool,
    icpt: f32,
) -> bool {
    match mode {
        PickMode::Interceptors => distance <= icpt && !swarmed,
        PickMode::Scan => distance <= radar && !dominator && !station,
        PickMode::Talk => distance <= radar && !station,
        PickMode::None => false,
    }
}

struct AimShip {
    id: u32,
    name: String,
    at: (f32, f32),
    dock: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Ready,
    /// «Прервать» многодневный перелёт (`PM_Break`).
    Break,
    Map,
    TakeOff,
    Follow,
}

/// Команда в пути (у каждой — ровно один `CommandResult`): взлёт — после «ok» клиент сам жмёт «готов»; применение
/// предмета вида `u8` — после «ok» экран корабля закрывается или показывает окно-ответ.
/// У табло одно место. После ответа на новое предложение возвращается
/// предыдущее, если сервер ещё не закрыл именно его.
fn update_join_offers(
    offers: &mut Vec<(mv_proto::JoinOffer, Instant)>,
    offer: mv_proto::JoinOffer,
) {
    offers.retain(|(j, _)| j.id != offer.id);
    if offer.open {
        offers.push((offer, Instant::now()));
    }
}

fn join_offer_text(o: &mv_proto::JoinOffer, elapsed: std::time::Duration) -> String {
    let what = match o.activity {
        mv_proto::Activity::Robot => "планетарный бой",
        mv_proto::Activity::Quest => "текстовый квест",
        mv_proto::Activity::Arcade => "бой в чёрной дыре",
    };
    if o.running {
        return format!("{} — {what}. Можно присоединиться", o.owner_name);
    }
    let mut line = format!("{} начинает {what}", o.owner_name);
    if o.left_ms > 0 {
        let left = u128::from(o.left_ms).saturating_sub(elapsed.as_millis());
        line.push_str(&format!(" · {} с", left.div_ceil(1000)));
    }
    line
}

/// Абсолютное состояние после нажатия. Следующее нажатие учитывает и команды в пути.
#[derive(Clone, Copy)]
enum ShipChange {
    Order(u32, u8),
    ClearOrder,
    Burn(bool),
}

impl ShipChange {
    fn from_cmd(c: &Cmd) -> Option<Self> {
        Some(match *c {
            Cmd::Afterburner { on } => Self::Burn(on),
            Cmd::Pursue { ship } | Cmd::Follow { ship, mode: 2 } => Self::Order(ship, 1),
            Cmd::Follow { ship, mode: 0 } => Self::Order(ship, 2),
            Cmd::Follow { ship, mode: 1 } => Self::Order(ship, 3),
            Cmd::MoveTo { .. }
            | Cmd::MoveClick { .. }
            | Cmd::Stop
            | Cmd::Land { .. }
            | Cmd::LandAt { .. }
            | Cmd::Dock { .. }
            | Cmd::Jump { .. }
            | Cmd::Hole { .. }
            | Cmd::PursueStop => Self::ClearOrder,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sent {
    Course(u64),
    JournalAdd,
    JournalDelete,
    Ready,
    Unready,
    Plain,
    StorageHull,
    Goods(crate::screens::planet_ui::GoodsAction),
    TakeOff,
    /// Текстовый квест, сдача под арест: перед ними сервер пишет автосейв, снимок для превью уже заказан.
    AutoSave,
    Use(u8),
    /// Приказ, чей отказ не показывают: последней уже вышла другая подсказка. Номер — как у `Course`.
    Quiet(Option<u64>),
    /// Разговор с кораблём по щелчку.
    Talk,
    /// Ответ в окне оклика. Только его отказ снимает ожидание следующей реплики.
    WindowAnswer,
    /// Щелчок или снятие режима своей цели: до ответа режим считается выключенным.
    Custom,
    /// Одна проверка своей цели до получения ответа (событие 54).
    CustomCheck,
    /// Предмет из руки экрана корабля: при отказе он в ней и остаётся.
    Hand(u32),
    /// Перенос зонда на другую орбиту или в трюм.
    Probe(u32),
    /// «Я берусь» за планетарный бой: отказ — ждать нечего.
    RobotTake,
    /// Голос в текстовом квесте: отказ — экран уже другой, он идёт следом.
    Vote,
    /// Ответ в разговоре станции или скрипта: отказ — новой реплики не будет, отвечать можно снова.
    Answer,
    /// Починка на экране корабля: перестройка — последний шаг удачной, после ответа мира; `sound` — тогда же
    /// и звук.
    Repair {
        sound: bool,
        /// Предмет, исключённый при исходном расчёте полного ремонта.
        hand: Option<u32>,
    },
    /// Чит-код `HOLE` с выбранной картой: дыра ответа появляется сразу.
    CheatHole,
    /// Оплата у правительства: ответ и звук — с решением сервера.
    GovPayment,
    /// Ответ на предложение правительства: повторный выбор — после новой реплики или отказа.
    GovChoice,
    /// Цель орудию: «вне дальности» от сервера — крупной подсказкой вместо уже показанной `Help.ShotSet`.
    Aim,
}

impl Sent {
    /// Отказ на эту команду не показывать; номер пути остаётся.
    fn hush(&mut self) {
        *self = Self::Quiet(match *self {
            Self::Course(n) => Some(n),
            Self::Quiet(n) => n,
            _ => None,
        });
    }
}

/// Предмет, который команда берёт из руки экрана корабля.
fn hand_item(c: &Cmd) -> Option<u32> {
    match *c {
        Cmd::Place { id, .. }
        | Cmd::PlaceStored { id, .. }
        | Cmd::Drop { id }
        | Cmd::StackPart { id, .. }
        | Cmd::SellItem { id }
        | Cmd::ToStorage { id }
        | Cmd::StoreAt { id, .. }
        | Cmd::FromStorage { id }
        | Cmd::SwapHull { id } => Some(id),
        Cmd::ItemOnItem { hand, .. } | Cmd::HoldPut { hand, .. } => Some(hand),
        _ => None,
    }
}

/// Разговор с Терроном «у звезды»: после него — `Help.TalkImpossible`. Окно закрывает сам игрок
/// (ответ, `Esc`) ещё до слова сервера, поэтому окно здесь ни при чём.
#[derive(Debug, Default)]
struct StarTalk(bool);

impl StarTalk {
    /// Щелчок по звезде — разговор запрошен.
    fn ask(&mut self) {
        self.0 = true;
    }

    /// Сервер в разговоре отказал: подсказку даёт сам отказ.
    fn refused(&mut self) {
        self.0 = false;
    }

    /// Сервер закончил разговор: нужна ли подсказка.
    fn closed(&mut self) -> bool {
        std::mem::take(&mut self.0)
    }
}

/// Превью автосейва, когда сервер сообщил о записи.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AutoShot {
    /// Снимок сделан до действия.
    Taken,
    /// О таком автосейве клиент заранее не знал (ответ разговора, взлёт с улетающей базы, квест скрипта, бой
    /// правительства) — снимок сейчас.
    Now,
    /// Снимки заняты своим сохранением.
    Busy,
}

/// `own` — ждём превью своего сохранения; `auto` — сутки действия, перед которым снят экран; `day` — нынешние. Запись
/// фоном может кончиться уже в следующих сутках; снимок старше — от действия, автосейва которого не было.
fn auto_shot(own: bool, auto: Option<u32>, day: u32) -> AutoShot {
    match auto {
        _ if own => AutoShot::Busy,
        Some(d) if day <= d + 1 => AutoShot::Taken,
        _ => AutoShot::Now,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TakeoffRequest {
    Button,
    StationAnswer,
}
impl TakeoffRequest {
    fn hold(self, screen: &str) -> bool {
        matches!(
            (self, screen),
            (Self::Button, "Hangar") | (Self::StationAnswer, "RuinsTalk")
        )
    }
}

/// Взлёт из ангара или с экрана станции;
/// сутки посчитаны (мир: взлетели) — шторки закрываются поверх стоп-кадра ангара, закрылись — панель взлёта.
struct TakeoffHold {
    /// Вид фона шторок и панели взлёта — выбран при нажатии, один на весь переход.
    seed: u32,
    /// Мир уже в космосе — под шторками стоп-кадр ангара (снят в кадре нажатия, `Game::takeoff_tex`).
    snap: bool,
    /// Шторки закрываются.
    closing: bool,
}

/// Статичный эффект на карте системы: ключ картинки, точка мира, ход анимации и кадр показа, в
/// котором он поставлен.
struct StaticFx {
    key: String,
    at: (f32, f32),
    anim: fx::StaticAnim,
    frame: u64,
}

/// Прошлый кадр экрана системы: номер кадра показа, плёнка (звезда, сутки, запись повтора), такт сцены и мс.
#[derive(Clone, Copy)]
struct SceneSeen {
    frame: u64,
    day: (u32, u32, Option<usize>),
    tick: u32,
    ms: u64,
}

/// Что прошло на экране системы с прошлого кадра: шагов плёнки, тактов сцены после неё, тактов сцены на паузе посреди
/// плёнки, мс. Экран только что открыт — нули; `new_day` — началась плёнка других суток.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct SceneStep {
    film: u32,
    rest: u32,
    idle: u32,
    ms: u64,
    opened: bool,
    new_day: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct TalkCamera {
    center: (f32, f32),
    zoom: f32,
    size: (f32, f32),
}

#[derive(Clone, Copy)]
struct CachedTick {
    clock: (f64, fx_clock::DayClock),
    tick: u32,
}

/// Разговор, сканер и перехватчики используют один и тот же следующий щелчок.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PickMode {
    #[default]
    None,
    Talk,
    Scan,
    Interceptors,
}

impl PickMode {
    fn toggle(&mut self, next: Self, weapons: &mut u8) {
        *weapons = 0;
        *self = if *self == next { Self::None } else { next };
    }

    fn cancel(&mut self, weapons: &mut u8) {
        *self = Self::None;
        *weapons = 0;
    }
}

/// Дальность ручной цели перехватчиков, пока сервер не назвал свою.
const ICPT_RANGE: f32 = 1000.0;

/// Круг действия режима приказов: радиус и цвет — по первому подходящему: сканер, разговор,
/// перехватчики, особый выбор скрипта `custom`, выбранные орудия `guns` (наибольшая дальность). `None` — режима нет.
fn mode_circle(
    mode: PickMode,
    custom: Option<(f32, [u8; 3])>,
    guns: Option<f32>,
    radar: f32,
    icpt: f32,
) -> Option<(f32, [u8; 3])> {
    match mode {
        PickMode::Scan => Some((radar, [255, 255, 0])),
        PickMode::Talk => Some((radar, [255, 0, 255])),
        PickMode::Interceptors => Some((icpt, [255, 100, 0])),
        PickMode::None => custom.or(guns.map(|r| (r, [255, 0, 0]))),
    }
}

/// Клавиша экрана системы не действует с зажатыми `m`: буквы, цифры и `Esc` — ни с
/// одной, пробел, `C`, `X`, `Z`, `Insert` и F-клавиши — с `Ctrl` и `Alt`.
fn space_key_off(k: &winit::keyboard::Key, m: crate::screens::ship::Mods) -> bool {
    use winit::keyboard::{Key, NamedKey as N};
    let (hard, any) = (m.ctrl || m.alt, m.ctrl || m.alt || m.shift);
    match k {
        Key::Named(N::Escape) => any,
        Key::Named(
            N::Space | N::Insert | N::F1 | N::F2 | N::F3 | N::F5 | N::F6 | N::F7 | N::F8 | N::F11,
        ) => hard,
        Key::Character(c) => match c.to_lowercase().as_str() {
            "c" | "с" | "x" | "ч" | "z" | "я" => hard,
            "1" | "2" | "3" | "4" | "5" | "`" | "ё" | "+" | "=" | "-" => any,
            "i" | "ш" | "t" | "е" | "n" | "т" | "b" | "и" | "f" | "а" | "s" | "ы" => any,
            "m" | "ь" | "r" | "к" | "h" | "р" | "w" | "ц" | "a" | "ф" => any,
            _ => false,
        },
        _ => false,
    }
}

fn next_ship_order(cur: Option<u8>, back: bool, first: i32) -> i32 {
    match (cur, back) {
        (Some(1), false) | (Some(3), true) => 2,
        (Some(2), false) | (Some(1), true) => 3,
        (Some(3), false) | (Some(2), true) => 1,
        _ => first,
    }
}

fn left_ship_order(right: i32, order: Option<u8>) -> bool {
    right != 2 || order.is_none()
}

/// Значок конца пути приказа по кораблю: 1 — атака с преследованием, 2 — «рядом», 3 — «на дистанции».
fn order_icon(order: u8) -> mv_proto::PathEnd {
    match order {
        1 => mv_proto::PathEnd::AutoBattle,
        2 => mv_proto::PathEnd::FollowNear,
        _ => mv_proto::PathEnd::FollowMin,
    }
}

/// Станция по виду: щелчок к ней стыкует, но это не Террон — тот корабль и с днём высадки.
fn ruins(s: &mv_proto::ShipInfo) -> bool {
    s.dock && !s.graph.eq_ignore_ascii_case("Ruins.Terron")
}

/// Кто под мышью среди попавших: `(ступень, кто)` в порядке списка звезды — 0 корабль, 1 станция, 2
/// пристыкованный; первый из младшей ступени. Предмет в той же точке закрывает всех, кроме ступени 0.
fn first_under<T>(hits: impl Iterator<Item = (u8, T)>, item: impl FnOnce() -> bool) -> Option<T> {
    let (rank, first) = hits.min_by_key(|h| h.0)?;
    (rank == 0 || !item()).then_some(first)
}

/// Точка мира на диске звезды: круг радиуса системы.
fn on_star((x, y): (f32, f32), radius: f32) -> bool {
    radius > 0.0 && x * x + y * y < radius * radius
}

/// Картинки текущей и предыдущей систем. Смена облика одной планеты устаревает сразу.
#[derive(Default)]
struct ArtVisits {
    star: Option<u32>,
    ages: HashMap<String, u8>,
    planets: HashMap<(bool, u32), String>,
    changed: bool,
}

impl ArtVisits {
    fn visit(&mut self, star: u32) {
        if self.star.replace(star) != Some(star) {
            for age in self.ages.values_mut() {
                *age = age.saturating_add(1);
            }
            self.changed = true;
        }
    }

    fn local(key: &str) -> bool {
        matches!(
            key.split_once(':').map(|(kind, _)| kind),
            Some(
                "star"
                    | "stargai"
                    | "bg"
                    | "planet"
                    | "neb"
                    | "hai"
                    | "ship"
                    | "ruin"
                    | "ruinI"
                    | "ruinTo"
                    | "ruinFrom"
                    | "ast"
                    | "item"
                    | "mis"
            )
        )
    }

    fn touch(&mut self, key: &str) {
        if let Some(age) = self.ages.get_mut(key) {
            *age = 0;
        } else {
            self.ages.insert(key.to_owned(), 0);
        }
    }

    fn planet(&mut self, hd: bool, id: u32, key: &str) {
        self.touch(key);
        if self.planets.get(&(hd, id)).is_some_and(|s| s == key) {
            return;
        }
        if let Some(old) = self.planets.insert((hd, id), key.to_owned()) {
            self.ages.insert(old, 2);
            self.changed = true;
        }
    }

    fn expired(&mut self) -> Vec<String> {
        if !std::mem::take(&mut self.changed) {
            return vec![];
        }
        let old = self
            .ages
            .extract_if(|_, age| *age > 1)
            .map(|(k, _)| k)
            .collect();
        self.planets.retain(|_, key| self.ages.contains_key(key));
        old
    }
}

pub struct Game {
    art_visits: ArtVisits,
    /// Карта разговора. Подсказки, радар и кольца остаются поверх снимка.
    talk_map: Option<TexId>,
    talk_view: Option<TalkCamera>,
    /// Карта под окном разговора сдвинулась или текст ушёл «в журнал» — окно «открыто заново»: серверу — события экрана, когда вид встал.
    talk_moved: bool,
    audio: crate::audio::Audio,
    name: String,
    loader: assets::Loader,
    pending: HashSet<String>,
    /// Загруженное, но ещё не отданное видеокарте: за кадр уходит не больше [`UPLOAD_BYTES`].
    upload_q: VecDeque<assets::Loaded>,
    sheets: HashMap<String, assets::Sheet>,
    missile_masks: HashMap<String, MissileMask>,
    // Попадание мышью по той же картинке, которая ушла на экран.
    ship_masks: HashMap<String, ShipMask>,
    ship_frames: HashMap<u32, Inst>,
    rock_frames: HashMap<u32, Inst>,
    /// Ход анимации кораблей по id.
    ship_anim: HashMap<u32, anim::ShipAnim>,
    anim_start: Instant,
    /// Миллисекунды с начала работы клиента на этот кадр (для анимации, считается в начале кадра).
    now_ms: u64,
    /// Графика кораблей и станций по имени (и признаку станции).
    art: HashMap<(String, bool), Arc<scene::ShipArt>>,
    /// Что рисуется в системе: корабли и станции, астероиды, предметы.
    scene: scene::Scene,
    // Параметры графики неизменны до смены партии и её набора модов.
    planet_graph: HashMap<String, Option<assets::PlanetGfx>>,
    /// Щиты у колец планет звезды: наборы роликов считаются один раз при открытии экрана системы.
    planet_screens: HashMap<u32, assets::PlanetScreen>,
    ship_icons: HashMap<String, (bool, Option<String>)>,
    /// Сохранённые фоновые образы галактики.
    space_imgs: Vec<scene::SpaceArt>,
    /// Звёздные точки текущей звезды.
    field: Option<((u32, u32), Vec<FieldPoint>)>,
    /// Образы глубокого космоса текущей звезды.
    nebulae: Vec<Nebula>,
    sky: sky::Sky,
    /// Планеты HD: поток сборки, текстуры, последний заказ (смещение, облако, свет), заказанные загрузки.
    planets_r: crate::planets::Renderer,
    star_cards: Option<star_card::StarCards>,
    /// Текстура планеты (с кольцами) и центр диска в ней.
    p_tex: HashMap<String, (TexId, (i32, i32))>,
    /// Картинки планет, чьи части не собрались (рисуется старая) — «устоялось» их не ждёт.
    p_failed: HashSet<String>,
    p_last: HashMap<String, (PlanetWant, Instant)>,
    /// Голограммы планет «фактических» путей (`game/hologram.rs`): какие показаны (радиус планеты) и их текстуры.
    holo_want: HashMap<String, i32>,
    holo_tex: HashMap<String, (TexId, (i32, i32))>,
    /// Графика по конфигурации игры (нет — угаданные таблицы П0).
    db: Option<assets::GfxDb>,
    p_loaded: HashSet<String>,
    frame_work: (u32, u32, f64),
    fonts: Fonts,
    cmd: UnboundedSender<ClientMsg>,
    tex: HashMap<String, Option<TexId>>,
    text: HashMap<(String, u32), TexId>,
    settings: Option<Settings>,
    day: u32,
    stars: Vec<StarInfo>,
    /// Экран планеты на прошлом кадре — строка журнала при смене.
    ui_screen_seen: String,
    /// Предсказанные пути на карте.
    paths: paths::Paths,
    /// Фон космоса; звучал ли на этом кадре (экрана системы нет — петли выключаются).
    ambience: Option<ambience::Ambience>,
    amb_live: bool,
    /// Созвездия для карты галактики (протокол 18).
    constellations: Vec<mv_proto::ConstellationInfo>,
    players: Vec<PlayerInfo>,
    star: Option<StarView>,
    film: Option<Film>,
    /// История плёнок для повтора: звезда и плёнка последних суток, старые — первыми.
    /// История повтора: звезда, плёнка суток и дальность радара игрока в те сутки.
    hist: VecDeque<(StarView, Film, f32)>,
    /// Идёт повтор плёнки.
    replay: Option<Replay>,
    /// Сообщения сервера, придержанные до конца идущей плёнки: итог следующих суток и всё, что пришло после него.
    held: std::collections::VecDeque<(ServerMsg, Option<mv_proto::FilmTiming>, i64)>,
    cadence: flow_film::Cadence,
    shared_ms: u64,
    /// Набранное чит-кода, звезда заново после чит-кода, ждущая конца плёнки, и сказано ли
    /// серверу держать карту перелёта под окном кода ([`cheats`]).
    typing: mv_core::cheat::Typing,
    star_now: Option<(Box<StarView>, Box<Film>)>,
    /// Предметы звезды, сменившиеся между сутками, ждут конца плёнки ([`Self::items_now_tick`]).
    items_now: Option<(u32, Vec<mv_proto::SpaceItemInfo>)>,
    cheat_hold: bool,
    /// Стрелки, которые держат (влево, вправо, вверх, вниз), курсор в окне, время последнего шага прокрутки.
    arrows: [bool; 4],
    mouse_in: bool,
    scroll_t: i64,
    me: Option<MeView>,
    /// Начало проигрывания плёнки дня по часам клиента [`Game::clock`], мс.
    play_from: i64,
    /// Непрерывные ходы: во сколько раз плёнка суток растянута на срок суток (1 — своей скоростью, на общей
    /// паузе — тоже: сутки доигрываются до конца).
    stretch: f64,
    /// Длина идущей плёнки по часам клиента, мс (своя скорость × растяжка): конец — `play_from + film_len`; стоянка на
    /// границе суток — от него до начала следующей плёнки (журнал).
    film_len: f64,
    /// Часы без реального времени: каждый кадр — ровно [`VIRTUAL_FRAME_MS`] (снимки боя по тикам без рук).
    virtual_ms: Option<u64>,
    /// Одинаковое время и скорость плёнки дают один тик для всего кадра.
    tick_cache: std::cell::Cell<Option<CachedTick>>,
    /// Эффекты боя текущего дня.
    fx: fx::Fx,
    fx_tail: Vec<fx_draw::Tail>,
    /// Зерно случайности эффектов: своё у клиента, не генератор мира.
    fx_seed: u32,
    traces: fx_particles::Traces,
    /// Виды блоков выстрелов по (блок, палитра) и наборы вспышек — из конфигурации, один раз.
    /// Данные игры — длине анимаций выстрелов ([`Game::named_look`]).
    fx_vfs: Vfs,
    fx_looks: HashMap<(String, u16), Arc<crate::weapon_gfx::WeaponLook>>,
    fx_hits: Option<Arc<Vec<crate::weapon_gfx::HitSet>>>,
    /// Сколько живут записи вспышек; `fx_flash_real` — посчитано по картинкам установки, а не по таблице.
    fx_flash: Arc<Vec<fx_clock::FlashLife>>,
    fx_flash_real: bool,
    /// Последний тик, звуки которого уже сыграны.
    fx_heard: Option<u32>,
    /// Номер кадра и кадр, на котором вид системы рисовали в последний раз; до него он был скрыт ([`Game::fx_view`]).
    frame_no: u64,
    fx_seen: u64,
    fx_missed: bool,
    /// Выстрелы вида 65 между кадрами, ключ — эффект, стрелок и цель; когда рисовали.
    ezos: HashMap<(u32, u32, u32), (fx_particles::Ezodafer, u64)>,
    /// Ворота гиперперехода на карте системы: этих суток и закрывающиеся прошлых.
    gates: Vec<fx::Gate>,
    /// Экраны планеты из дерева `ML` (нет — конфигурации игры нет) и признак новых данных игрока для них.
    planet_ui: Option<crate::screens::planet_ui::PlanetUi>,
    /// Экран планеты при посадке (`--landed-screen`, по умолчанию `Planet`).
    pub landed_screen: String,
    restore_screen: ReturnScreen,
    /// Окно звезды на карте без мыши (`--map-star`).
    pub map_star: Option<mv_proto::StarId>,
    /// Оклик ИИ, ждущий ответа (протокол 25): окно `ML.Talk` поверх вида системы.
    hail: Option<mv_proto::HailInfo>,
    /// Текстовый квест (протокол 27): экран `ML.PlanetQuest` поверх всего, у всех игроков в сети.
    quest: Option<mv_proto::QuestScreen>,
    quest_gate: crate::screens::pquest::VoteGate,
    /// Бой аркады партии (протокол 34): экран боя поверх всего, у всех игроков в сети; ввод — у участника.
    arcade: Option<Box<crate::arcade_view::ArcadeView>>,
    transit: Option<Box<transit::MapView>>,
    /// Карта перелёта, которая ждёт отъезда камеры боя.
    transit_next: Option<Box<mv_proto::TransitMap>>,
    /// Автопилот на карте перелёта и видна ли картинка «монитор»: первая карта после запуска показывает монитор, хотя
    /// автопилот выключен.
    transit_auto: (bool, bool),
    /// Перелёт, карту которого зритель закрыл: до его конца она не открывается.
    transit_hidden: Option<u32>,
    /// Планетарный бой кампании у этого игрока (протокол 35): описание сервера и процесс MatrixGame.
    robot_crash: Option<RobotOutcome>,
    /// Свой общий бой, окно которого закрылось без итога: ждём, что скажет сервер ([`Self::robot_end`]).
    robot_empty: Option<Box<mv_proto::RobotStart>>,
    robot: Option<(
        Box<mv_proto::RobotStart>,
        crate::screens::robot_battle::Battle,
        bool, // В этом окне действительно запущен сетевой бой.
    )>,
    /// Общий планетарный бой через сервер MatrixNet (протокол 141): комната до начала матча — описание боя, места для
    /// портретов, комната.
    robot_room: Option<(
        Box<mv_proto::RobotStart>,
        Vec<crate::screens::robot_battle::Seat>,
        crate::matrixnet::party::PartyRoom,
    )>,
    /// Комната идущего общего боя: держится до конца боя (сервер MatrixNet ждёт её `PONG`).
    robot_lobby: Option<crate::matrixnet::party::PartyRoom>,
    /// Идущий бой этот игрок смотрит зрителем: итог окна серверу не шлётся.
    robot_spect: bool,
    /// Предложение войти в активность другого игрока: кнопки на табло партии.
    join_offers: Vec<(mv_proto::JoinOffer, Instant)>,
    /// Папка и язык игры — для экрана боя аркады.
    game_dir: Option<(std::path::PathBuf, String)>,
    /// Адрес сервера партии (`хост:порт`): гость общего планетарного боя стучится на тот же хост
    /// ([`mv_proto::RobotNet::addr`] пуст).
    pub server_addr: String,
    /// Вошёл «ВОЙТИ» (сервер — у хоста): сохранение пишет хост к себе, загрузить партию может только он.
    pub guest: bool,
    /// Сервер партии работает в этом клиенте: выйдет он — партия кончится у всех.
    pub own_server: bool,
    /// Строка игроку при входе в партию: своя партия поднялась без сети.
    pub entry_note: Option<String>,
    /// Она же при выключенном чате: ждёт вида системы, где рисуется крупная подсказка (вход бывает на планете).
    entry_large: Option<String>,
    /// Размер кадра (прошлый кадр) — для экрана боя, открытого по сообщению сервера.
    frame_px: (f32, f32),
    /// Разговор на станции (протокол 19): последняя реплика, пока корабль пристыкован и разговор не кончился.
    station_talk: Option<mv_proto::TalkView>,
    ui_dirty: bool,
    /// Последнее известное положение корабля или станции из плёнок (у станций дорожек в плёнке дня нет).
    known_pos: HashMap<u32, Pose>,
    /// Кольца `Bm.SI.2Ring`: точка мира, часы начала, число колец серии.
    rings: Vec<(f32, f32, i64, i64)>,
    /// Игрок был на планете или станции в прошлом кадре: взлёт — открытие экрана системы, кольца снимаются.
    rings_landed: bool,
    /// Где кольца стоят: уход с этого места снимает их все ([`Game::rings_watch`]).
    ring_place: RingPlace,
    /// Числа «+р» ремонта корпуса кораблём поддержки: ждут конца разговора
    /// (`repair_wait`), потом живут 50 тиков по 18 мс над своим кораблём — `(р, часы начала)`.
    repair_wait: Vec<i32>,
    repair_numbers: Vec<(i32, i64)>,
    /// «Показанная» щелчками по значкам сообщений цель — пара id (корабль, планета), одна на полосу.
    msg_go: paths::Shown,
    /// Петля экрана товаров `Sound.GoodsLoop`: `None` — снята, `Some(true)` — звучит, `Some(false)` — приглушена.
    goods_loop: Option<bool>,
    /// Петля экрана корабля `Sound.ShipLoop` звучит.
    ship_loop: bool,
    /// Кто над кем в слоях экрана системы и где стоят планеты-шары.
    stage: stage::Stage,
    spots: stage::Spots,
    /// Петля помех превью сейва звучит.
    save_loop: bool,
    /// Петли сигнала зондов: звучащая и затухающая — `(n, громкость)`, время прошлого шага, мс.
    probe_loop: Option<(usize, f32)>,
    probe_fade: Option<(usize, f32)>,
    probe_at: u64,
    timer_left: Option<(u64, Instant)>,
    /// Связь для табло (протокол 109): когда послан последний пинг и пришёл последний ответ (мс от `anim_start`), свой
    /// круг и таблица пингов игроков из ответа.
    ping_sent: Option<u64>,
    pong_at: Option<u64>,
    ping_rtt: Option<u32>,
    pings: Vec<mv_proto::PingRow>,
    /// Входящие с экрана «Войти» (протокол 95) — строка табло «Входят: …».
    joining: Vec<String>,
    /// Когда взялись за планетарный бой: участие «по желанию» — сервер до полуминуты ждёт ответа напарников, и бой ещё не
    /// начался ([`Game::robot_asking`]).
    robot_asked: Option<Instant>,
    /// Ожидаем Gov после успешного ответа именно на RobotTake.
    robot_gov_pending: bool,
    /// Чего ждёт заявка: хозяин чужого боя, если он ещё не окончен.
    robot_wait: Option<mv_proto::PlayerId>,
    /// У кого идёт планетарный бой (протокол 35, от `RobotStart` до `RobotEnd`) — табло: «в планетарном бою» и
    /// «Планетарный бой: … — сутки ждут».
    /// Виджет табло партии в левом верхнем углу и его текстура.
    party_board: crate::screens::party_board::Board,
    board_tex: Option<TexId>,
    /// Панель непрерывных ходов под радаром: картинка и где она на экране.
    flow_bar: crate::screens::flow_bar::FlowBar,
    flow_tex: Option<TexId>,
    flow_at: Option<(i32, i32)>,
    /// Чат партии в левом нижнем углу и его текстура.
    chat: crate::screens::chat::Chat,
    chat_link_pressed: bool,
    chat_tex: Option<TexId>,
    /// Отчёт об ошибке: язычок у правого края космоса, окно и уведомление; их
    /// текстуры и когда заказан кадр для снимка отчёта.
    bug: crate::screens::bug_report::Layer,
    /// Объявление сервера и последнее, о котором есть строка в чате.
    announce: crate::screens::announce::Layer,
    announce_told: u64,
    /// Окно обрыва связи: текст, для которого построено, и окно-сообщение игры.
    lost_box: Option<(String, crate::screens::msgbox::MsgBox)>,
    missile_scales: std::cell::RefCell<std::collections::HashMap<String, f32>>,
    /// Стоп-кадр под меню игры и окном сохранения: текстура (живёт между открытиями) и снят ли
    /// он для открытого сейчас меню.
    freeze_tex: Option<TexId>,
    frozen: bool,
    /// Снимок экрана под рейтингом и журналом: текстура и снят ли
    /// он для открытого сейчас окна.
    overlay_tex: Option<TexId>,
    ship_back: Option<TexId>,
    ship_frozen: bool,
    /// Снимок вида системы под экраном кода мода (`RunChildForm` поверх космоса): экран под окном не перерисовывается.
    script_back: Option<TexId>,
    script_frozen: bool,
    /// `F2` / `F3` в окне кода мода поверх космоса: окно закрыто с кодом 1, следующий экран — сохранение / загрузка;
    /// код мода может его перебить (`FormChange('StarMap')`). Окно меню — после ответа сервера на пинг-метку, посланную
    /// вслед за ответом на окно (сервер разбирает сообщения по порядку: просьбы кода мода приходят раньше `Pong`).
    child_menu: Option<crate::screens::game_menu::Out>,
    child_menu_fence: Option<u64>,
    overlay_frozen: bool,
    map_frozen: bool,
    map_tex: Option<TexId>,
    screen: Screen,
    camera: Camera,
    /// Шаг плёнки, до которого камера уже сдвинута следом за кораблём (`-1` — плёнка началась, шагов не было);
    /// `None` — плёнки нет (вход в игру).
    follow_from: Option<i32>,
    zoom: f32,
    /// Масштаб менял игрок колесом (настройка `MvCameraZoom`): настройку выключили — камера снова 1:1.
    wheel_zoomed: bool,
    follow: bool,
    /// Игрок нажал «конец хода» (или взлёт): ближайшие сутки начаты им — активность 0.
    manual_day: bool,
    /// Идущая плёнка — сутки, начатые игроком (для журнала).
    day_paced: bool,
    /// Активность идущей плёнки — начальная и конечная: тик 18 / 14 / 10 мс.
    activity: [u8; 2],
    /// Скорость фиксируется в начале плёнки. Настройки меняются и посреди показа.
    film_speed: u8,
    /// Посланные серверу `FilmSpeed` и `CountFilmSave` (протоколы 93, 136).
    film_speed_sent: Option<(u8, u8)>,
    /// Ход партии: режим, срок суток, пауза, хозяин — из `Welcome` и `Flow`.
    pub flow: mv_proto::Flow,
    /// Поколение настроек, посланных серверу для `GetGameOptions` (протокол 137).
    options_sent: Option<(u32, (i32, i32))>,
    /// Размер экрана прошлого кадра: пока окно тянут мышью, новый не шлётся.
    options_res: (i32, i32),
    /// Якорь камеры идущей плёнки и «камера в этой плёнке двигается».
    anchor: Option<([f32; 2], bool)>,
    moving_anchor: Option<camera::MovingAnchor>,
    /// Сутки прихода сняли слежение: поставленный ими центр вида — для непрерывных ходов.
    arrival_follow: Option<(f32, f32)>,
    camera_start: (f32, f32),
    cam_moving: bool,
    status: String,
    mouse: (f32, f32),
    /// Объект под курсором.
    hover: hover::Hover,
    /// Звезда показанных суток, какой она была до их расчёта: последние плёнки.
    mornings: VecDeque<Morning>,
    /// Мышь экрана системы не на карте ([`Game::off_map`]) — по последнему движению.
    map_off: bool,
    /// Точка мыши, при которой объект под курсором снова стал «новым»: пока мышь в ней, события
    /// карточки нет.
    card_hold: Option<(f32, f32)>,
    /// Нажатые Alt / Ctrl / Shift (сокращения правой кнопки экрана корабля).
    mods: crate::screens::ship::Mods,
    /// Физическая клавиша последнего нажатия (имя кода winit) — код `KEY` для `OnKey` модов.
    phys_key: Option<String>,
    /// Таскание карты: где мышь была на прошлом движении.
    drag: Option<(f32, f32)>,
    /// Левая кнопка нажата на радаре — протаскивание ставит центр камеры.
    radar_drag: bool,
    /// Панель космоса рисуется фоном другого экрана ([`Game::draw_hud_under`]): без фоновых звуков панели.
    hud_under: bool,
    /// Экран корабля открыт в космосе.
    space_ship: bool,
    /// Выбранные орудия по местам 0…4: щелчок по кораблю — атака.
    weapon_sel: u8,
    /// Панель оружия открыта: при входе — байт 0 пролога сейва; убирается при каждом взлёте и выходе из своего боя аркады.
    weapons_open: bool,
    /// Свой бой аркады (участник) на экране.
    arcade_mine: bool,
    arcade_loading: bool,
    /// Экран корабля поверх боя аркады открыт: бой ждёт; ввод — экрану корабля.
    arcade_ship: bool,
    /// Этап генерации своего сервера новой игры (`Host::stage`): вступление зажигает этапы по нему.
    pub intro_stage: Option<std::sync::Arc<std::sync::atomic::AtomicU8>>,
    /// Конец хода отправлен, итога суток ещё нет — панель действий уехала.
    ready_sent: bool,
    turn_serial: u64,
    /// Готовность снята здесь своим приказом, а сервер её ещё не снял: до какого времени ждать его слова (мс часов
    /// клиента, [`Game::ready_word`]).
    unready_at: Option<i64>,
    /// Нажатия «конец хода» из скрипта в одиночной партии на планете.
    script_turns: u32,
    /// Вопросы скриптов без ответа: сервер ждёт, партия стоит ([`Self::script_asks_check`]).
    script_asks: std::collections::BTreeSet<u64>,
    /// Часы клиента в момент «готов» — задержка до итога суток в журнале.
    ready_at: Option<i64>,
    pick_mode: PickMode,
    /// Эффекты скриптов `ShowStaticEffect` на карте системы (протокол 128).
    static_fx: Vec<StaticFx>,
    script_shots: Vec<fx_draw::ScriptShot>,
    scene_seen: Option<SceneSeen>,
    scene_step: SceneStep,
    /// Своя гибель: сутки и до какого мгновения часов клиента держится экран системы.
    dying_to: Option<(u32, i64)>,
    /// Эффекты скриптов плёнки ([`mv_film::Film::fx`]): плёнка (звезда, сутки) и сколько уже запущено.
    film_fx_at: FilmSeen,
    /// Эффекты телепорта и похищения ([`fx::TeleFx`]): плёнка (звезда, сутки) и сколько уже запущено.
    tele_at: FilmSeen,
    /// Идущие переходы станций со своими картинками.
    trans: Vec<scene::Trans>,
    /// Станция после картинки прихода: обычная анимация с кадра 0 с этого мгновения.
    station_anim0: HashMap<u32, u64>,
    /// Станции, ушедшие картинкой ухода, и звезда ухода: со сцены убраны (вид после суток ещё держит их по плёнке).
    station_gone: HashMap<u32, u32>,
    /// Мостик флагмана открыт: разговор мостика — экран `RuinsTalk` поверх вида системы.
    bridge: bool,
    /// Карта галактики выбирает звезду дыры флагмана (выход мостика `bridge_map`): `Enter` / `J` — `Cmd::BridgeHole`.
    hole_pick: bool,
    /// Экран сканера `ML.Scaner`: корабль цели от сервера; `scan_new` — пришёл, экран ещё не открыт.
    scan: Option<Box<mv_proto::ScanView>>,
    scan_new: bool,
    /// Пришло новое окно разговора с товарами — экран торговли с кораблём перезаполнить (протокол 31).
    trade_dirty: bool,
    /// Открывать экран корабля в космосе при каждом показе дня (`--space-ship`).
    ship_on_idle: bool,
    buttons: Vec<((f32, f32, f32, f32), Action)>,
    log: Option<std::fs::File>,
    autoplay: Option<Rng>,
    /// Прыжок автоигры: звезда, из которой прыгаем, и день приказа — до ухода в гипер (не дольше 30 суток) новых
    /// приказов нет, иначе прыжок перебивается.
    autoplay_jump: Option<(mv_proto::StarId, u32)>,
    /// Команды до отката на том же соединении: ответы на них идут перед ответами новой партии ([`Game::old_result`]).
    old_sent: VecDeque<Sent>,
    /// Команды в пути — у каждой ровно один `CommandResult`, по порядку; `true` — взлёт: после его «ok» клиент сам
    /// жмёт «готов».
    inflight: std::collections::VecDeque<Sent>,
    /// Рядом с `inflight`: команда перестраивает экран корабля — номер его посещения ([`PlanetUi::ship_sent`]).
    inflight_ship: std::collections::VecDeque<(Option<u32>, Option<ShipChange>)>,
    /// Между успешным CommandResult и следующим видом корабля.
    ship_accepted: Option<ShipChange>,
    /// Этот номер — следующей отправленной команде.
    ship_cmd: Option<u32>,
    /// Стыковка пришла с итогом суток: разговор
    /// станции открыть, когда плёнка суток доиграла и игрок жив.
    talk_after_film: bool,
    /// Подбор в космосе: начало анимации отметок списка подбора (режим приказов, щелчок —
    /// заново) и предмет под мышью с началом вращения пунктира кругов.
    pick_t0: Option<u64>,
    /// Прошлое нажатие левой по карте — ждёт второго.
    press: Option<Press>,
    /// Нынешнее нажатие — второе после этого: до карты оно идёт обычным путём, экраны забирают его как всякое.
    second: Option<Press>,
    /// Час конца хода после двойного щелчка.
    turn_at: Option<u64>,
    pick_hover: Option<(u32, u64)>,
    circle_start: Option<(u8, u64)>,
    /// Оклик пришёл с плёнкой суток: окно, камера на окликнувшем и кольца — когда
    /// плёнка доиграет; номер окликнувшего.
    hail_after_film: Option<u32>,
    /// Корабль, с которым игрок сам начал разговор (`T`, щелчок): его окно — без звука оклика, `Sound.Talk` уже был.
    talk_asked: Option<u32>,
    /// Место игрока и чья музыка выбрана.
    music_at: MusicPlace,
    /// Экран, для которого музыка уже решена ([`Game::music_tick`]).
    music_seen: String,
    talk_star: StarTalk,
    /// Оклик остановил расчёт: следующая плёнка — новое начало показа и в перелёте ([`film_begins`]).
    hail_broke: bool,
    /// Звук оклика ждёт отложенного окна (после плёнки суток).
    hail_sound_due: bool,
    /// «Разговор после хода»: после суток открыть правительство.
    goto_gov_open: bool,
    /// Автоигра уже нажала «Далее» на экране гибели этих суток.
    autoplay_respawn: Option<u32>,
    /// Последний день, на который автоигра уже отдала приказ.
    autoplay_day: u32,
    pub lost: Option<String>,
    /// Открыть меню игры на следующем кадре (`Esc`, `PM_Logo`; размер экрана — у кадра).
    menu_req: bool,
    /// `F1` — открыть бортовой журнал; открывает кадр (нужен размер окна).
    journal_req: bool,
    /// `R`, `PM_Quest` — открыть рейтинг рейнджеров; открывает кадр.
    rating_req: bool,
    /// Быстрая загрузка: слот 1…3 (`F8`, `F7`, `F6`) — окно на ближайшем кадре.
    quick_req: Option<u8>,
    /// Вступление новой игры: имя игрока — окно на ближайшем кадре.
    intro_req: Option<String>,
    /// Ход файла партии на сервер — строка экрана загрузки.
    pub upload: Option<std::sync::Arc<crate::net::FileOnWay>>,
    /// Загрузка сейва: экран `ML.GameLoad` на ближайшем кадре.
    load_req: bool,
    /// На ближайшем кадре — приказ из ангара или готовность после ответа станции.
    takeoff_req: Option<TakeoffRequest>,
    /// Панели загрузки при взлёте: без окна и в автоигре — нет.
    panels: bool,
    /// Игрок был на планете или станции в прошлом кадре (взлёт — переход в космос).
    was_landed: Option<bool>,
    /// Плёнка последних суток — «взлёт», при котором скрипт удержал корабль на месте: она видна,
    /// экран планеты или станции открывается после неё.
    stay_film: bool,
    /// Панель взлёта на экране: с какого мгновения и сколько картинок ждала самое большее (строка журнала).
    takeoff_panel: Option<(u64, usize)>,
    /// Взлёт из ангара ждёт суток и закрытия шторок ([`TakeoffHold`]); текстура стоп-кадра ангара.
    takeoff_hold: Option<TakeoffHold>,
    takeoff_tex: Option<TexId>,
    /// Сколько картинок вида системы заказано за всё время и сколько было к последнему кадру на планете или станции:
    /// разница — «список» панели взлёта.
    requests: u64,
    req_mark: u64,
    /// Экран гибели показан для гибели в эти сутки; раса игрока (картинка).
    end_for: Option<u32>,
    /// Экран конца игры открыт (протокол 46): гибель его не снимает.
    end_game_shown: bool,
    /// С экрана конца открыто окно загрузки: отмена открывает экран заново.
    end_load: bool,
    race_seen: Option<String>,
    /// Последний увиденный исход побега из тюрьмы (`MeView::prison_exit`): реакция — один раз на смену.
    prison_exit_seen: Option<String>,
    /// Экраны с событиями 24 / 25 вне экрана планеты ([`Game::form_events_tick`]): система, журнал, рейтинг, квест —
    /// открыты ли на прошлом кадре.
    forms_open: [bool; 4],
    /// Дыра, созданная между сутками: появление при ближайшем открытии экрана системы.
    new_hole: new_hole::NewHole,
    /// Ответ в разговоре с кораблём послан, следующего экрана или [`ServerMsg::HailClose`] ещё нет: разговор не кончился.
    hail_sent: bool,
    /// Перелёт с военной базой: ключ ролика из выхода `hyperjump` — экран перелёта
    /// откроется с ним.
    wb_film: Option<String>,
    /// Перелёт: «готов» отправлен за эти сутки.
    hyper_ready_day: Option<u32>,
    /// Плёнка ухода показала вход своего корабля в дыру.
    hyper_hole: bool,
    /// Начало списка заказов для системы прилёта.
    arrival_req_mark: u64,
    /// Превью сохранения: просьба снять экран на ближайшем кадре,
    /// снимок 300×225, имя записанного сохранения (ответ `Saved` на свою просьбу) и заменённое своё сохранение.
    preview_req: bool,
    /// Снимок экрана партии для превью строки «новое сохранение» окна сохранения: на ближайшем кадре.
    new_preview_req: bool,
    /// Кусок карты галактики для той же строки: сколько кадров ждём картинок карты (0 — не просили).
    map_piece_wait: u32,
    preview: Option<image::RgbaImage>,
    save_wait: bool,
    /// Ждём автосейв перед своим действием — сутки действия; `None` при `save_wait` — своё сохранение.
    save_auto: Option<u32>,
    /// Своя просьба о записи до ответа сервера: время и нужно ли окно подтверждения.
    requested_save: Option<(Instant, bool)>,
    /// Когда ушла последняя своя просьба о записи ([`Game::save_late`]).
    save_from: Option<Instant>,
    /// Запись, чья копия в папку игрока не легла: сказано уже по приходу файла.
    failed_copy: Option<String>,
    /// Своё сохранение партии хаба записано сервером, а файл ещё идёт: имя и «сказать окном».
    came_wait: Option<(String, bool)>,
    /// Имя последнего пришедшего файла и картинки, ждущие своего.
    came: Option<String>,
    shot_wait: Option<Preview>,
    saved_stem: Option<String>,
    save_replace: Option<String>,
    /// Быстрое сохранение со сдвигом на столько слотов: превью сдвигаются так же.
    save_shift: u8,
    /// Кусок карты галактики для превью своего сохранения и
    /// сколько кадров ждём картинок карты (0 — не ждём).
    save_map: Option<image::RgbaImage>,
    save_map_wait: u32,
    /// Картинки автосейва партии хаба: сам файл приходит реже, и до него в папке лежит прежний — вместе с
    /// прежними картинками ([`Self::save_came`]). Число — сутки снимка.
    preview_held: Option<(u32, Preview)>,
    /// Файл последнего автосейва уже пришёл — раньше, чем снят его экран: придерживать картинки незачем.
    auto_came: bool,
    /// Экран партии хаба, каким он был, когда игрок открыл меню игры, — картинки сохранения, которое сервер пришлёт на
    /// выходе ([`Self::exit_preview`]); число — сутки.
    exit_shot: Option<(u32, Preview)>,
    /// Кусок карты для него: сколько кадров ждём картинок карты (0 — не ждём).
    exit_map_wait: u32,
    /// «Выход» из меню игры подтверждён: партия кончается, клиент — в главное меню.
    pub exit_to_menu: bool,
    /// Последнее действие игрока мышью или клавишами ([`Game::touch`]).
    touched: Option<Instant>,
    /// Партию закрыл сервер: что сказать в главном меню.
    pub closed: Option<String>,
    /// Партия скоро закроется, никто не играет: надпись, пока игрок не тронул мышь ([`ServerMsg::CloseSoon`]).
    close_soon: Option<String>,
    /// Вход ждёт конца боя партии ([`ServerMsg::EntryWait`]): окно до самого входа.
    entry_wait: Option<String>,
    /// Свернуть окно — забирает цикл окна.
    pub minimize_req: bool,
    /// «Загрузить» из меню игры: после выхода из партии — запуск этого сохранения.
    pub load_after: Option<crate::screens::main_menu::Launch>,
    /// Выход в главное меню после конца игры: `Some(false)` — «Рекорды», `Some(true)` — «Об
    /// авторах» с возвратом в «Рекорды».
    pub end_menu: Option<bool>,
    /// Ролик заявки скрипта, уже взятый к показу (протокол 79): тот же `MeView.video` не открывается снова, пока
    /// сервер его не снял.
    video_for: Option<mv_proto::VideoReq>,
    /// Ролик заявки прерван клавишей или щелчком — снять на следующем кадре.
    video_skip: bool,
    /// Клик, прервавший Film, целиком принадлежит ролику, даже если кадр сменился до отпускания.
    video_left_down: bool,
}

const PLAY_MS_MIN: u64 = 1500;
/// Шаг часов без реального времени, мс.
const VIRTUAL_FRAME_MS: u64 = 16;
/// Радиус выбора чёрной дыры курсором.
const HOLE_PICK_R: f32 = 80.0;
/// Сколько байт загруженных картинок отдаём видеокарте за кадр (станция в 64 кадра — 40 МБ).
const UPLOAD_BYTES: usize = 6 << 20;

/// Заказ картинки планеты: смещение поверхности, смещения облаков, угол света.
type PlanetWant = (i32, Vec<i32>, u8);

/// Дальний слой. В широком окне увеличиваем только
/// картинку, сохраняя пропорции. У края ограничиваем её сдвиг, чтобы
/// камера не открывала чёрную полосу. Масштаб не зависит от движения.
fn system_backdrop(
    (w, h): (f32, f32),
    (tw, th): (f32, f32),
    [x, y]: [f32; 2],
) -> ([f32; 2], [f32; 2]) {
    let scale = 1.0_f32.max(w / tw).max(h / th);
    let half = [(tw * scale).max(w) * 0.5, (th * scale).max(h) * 0.5];
    let center = [x.clamp(w - half[0], half[0]), y.clamp(h - half[1], half[1])];
    (center, half)
}

/// Звёздная точка фона: место в системе, глубина параллакса, цвет.
struct FieldPoint {
    x: f32,
    y: f32,
    d: f32,
    c: [f32; 4],
}

fn star_field(star: u32, r: f32) -> Vec<FieldPoint> {
    let mut rng = Rng::new(0x5EED_0000 ^ star.wrapping_mul(2_654_435_761));
    let scale = 1.0 + (r.clamp(2500.0, 4500.0) - 2500.0) / 2000.0;
    let count = (scale * 2000.0).round();
    let d_sys = 2.0 * r;
    let mut out = Vec::new();
    let mut group = |share: f32, span: f32, rng: &mut Rng, depth: &dyn Fn(&mut Rng) -> f32| {
        let n = (count * share).round() as u32 + 1;
        for _ in 0..n {
            let x = (rng.unit() as f32 * 2.0 - 1.0) * span;
            let y = (rng.unit() as f32 * 2.0 - 1.0) * span;
            let d = depth(rng);
            let k = 100.0 + 40.0 * rng.below(4) as f32;
            let v = k / 255.0;
            let lo = 1.0 / 255.0;
            let c = match rng.below(3) {
                0 => [v, lo, lo, 1.0],
                1 => [lo, v, lo, 1.0],
                _ => [lo, lo, v, 1.0],
            };
            out.push(FieldPoint { x, y, d, c });
        }
    };
    group(0.6, 5.0 * r, &mut rng, &|g| g.range(2, 8) as f32);
    group(0.3, d_sys, &mut rng, &|g| {
        1.0 + g.range(1, 100) as f32 / 100.0
    });
    group(0.1, r, &mut rng, &|_| 1.1);
    out
}

/// Где стоят кольца `Bm.SI.2Ring`: не на экране системы, под окном разговора, в режиме
/// приказов, на плёнке суток.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RingPlace {
    Away,
    Talk,
    Orders,
    Film,
}

impl RingPlace {
    /// Остаются ли кольца при переходе на `next`: только с плёнки в режим приказов.
    fn keeps(self, next: Self) -> bool {
        self == next || (self, next) == (Self::Film, Self::Orders)
    }
}

/// Образ глубокого космоса (`SpaceImg`): файл, место в системе, глубина параллакса, сдвиг анимации.
struct Nebula {
    path: String,
    x: f32,
    y: f32,
    d: f32,
    phase_ms: u64,
}

fn system_radius(star: &StarView) -> f32 {
    match star.planets.last() {
        Some(p) => (p.r + p.size as f32 + 800.0).round_ties_even(),
        None if star.radius > 0.0 => star.radius + 800.0,
        None => 1000.0,
    }
}

fn remap_r(r: f32, a: f32, b: f32) -> f32 {
    a + (r.clamp(2500.0, 4000.0) - 2500.0) / 1500.0 * (b - a)
}

fn nebulae(star: u32, home: u32, r: f32, kinds: &[Vec<(u32, String)>]) -> Vec<Nebula> {
    let mut out: Vec<Nebula> = Vec::new();
    if kinds.is_empty() {
        return out;
    }
    let seeded = |star: u32| Rng::new(0x0E3B_0000 ^ star.wrapping_mul(2_246_822_519));
    let mut rng = seeded(star);
    let mut away = (home != star).then(|| seeded(home));
    let scale = 1.0 + (r.clamp(2500.0, 4500.0) - 2500.0) / 2000.0;
    let n = scale.clamp(1.0, 2.0).round() as usize;
    let d_sys = 2.0 * r;
    let far = remap_r(r, 3000.0, 6000.0);
    for _ in 0..n {
        let kind = &kinds[rng.below(kinds.len() as u32) as usize];
        let total: u32 = kind.iter().map(|k| k.0.max(1)).sum();
        let mut pick = rng.below(total.max(1));
        let path = kind
            .iter()
            .find(|k| {
                let w = k.0.max(1);
                if pick < w {
                    true
                } else {
                    pick -= w;
                    false
                }
            })
            .map_or_else(|| kind[0].1.clone(), |k| k.1.clone());
        let mut spot = None;
        for _ in 0..100 {
            let x = (rng.unit() as f32 * 2.0 - 1.0) * d_sys;
            let y = (rng.unit() as f32 * 2.0 - 1.0) * d_sys;
            let near = out
                .iter()
                .map(|o| ((o.x - x).powi(2) + (o.y - y).powi(2)).sqrt())
                .fold(f32::INFINITY, f32::min);
            if near > far {
                spot = Some((x, y));
                break;
            }
        }
        let Some((x, y)) = spot else { break };
        // Свои тяги делаются и в повторе: места следующих образов от них не сдвигаются.
        let look = |g: &mut Rng| (g.unit() as f32, u64::from(g.below(100_000)));
        let own = look(&mut rng);
        let (depth, phase_ms) = away.as_mut().map_or(own, look);
        let d = (5.5 + depth * 0.5) * 1.1 + remap_r(r, 0.0, 3.0);
        out.push(Nebula {
            path,
            x,
            y,
            d,
            phase_ms,
        });
    }
    out
}

fn rgba(r: f32, g: f32, b: f32, a: f32) -> [f32; 4] {
    [r, g, b, a]
}

/// Зерно клиента по имени игрока.
fn name_seed(name: &str) -> u32 {
    name.bytes()
        .fold(0x0F1A_7E55u32, |h, b| h.wrapping_mul(31) ^ u32::from(b))
}

/// Выход в главное меню, пока сервер не подтвердил сохранение.
const SAVE_PENDING: &str =
    "Сохранение ещё не подтверждено. Дождитесь окончания записи перед выходом.";

/// Хозяин своего сервера просит выйти из общего боя аркады, а в партии есть ещё игроки в сети.
const HOST_LEAVES: &str = "Сервер партии — в вашей игре: выйдете вы — партия кончится у всех. Дождитесь конца боя: \
                           выйти можно будет из меню игры.";

/// Гость открыл «Загрузить» в меню игры.
const GUEST_LOAD: &str = "Загрузить партию может только хост: у него мир и сохранения. Чтобы сыграть своё \
                          сохранение, выйдите в главное меню.";

/// Что показано вместо вида системы и поверх него ([`system_open`]).
#[derive(Clone, Copy, Default)]
struct SystemView {
    /// Показана карта галактики; `child_map` — открыта скриптом через `RunChildForm`.
    map: bool,
    child_map: bool,
    /// Торговля в космосе или экран кода мода: окна поверх, экрана системы не закрывают.
    kept: bool,
    /// Корабль, сканер, история плёнки, меню игры и его окна: экран системы закрыт.
    replaced: bool,
    /// Экран планеты или станции.
    planet: bool,
    /// Экран, сменивший вид системы, ещё не закрылся сам.
    closing: bool,
}

/// Открыт ли экран системы для событий 24 / 25.
fn system_open(v: SystemView) -> bool {
    !v.replaced && (!v.map || v.child_map) && (v.kept || !v.planet && !v.closing)
}

fn freeze_background(
    gfx: &mut Gfx,
    out: &mut Vec<Draw>,
    tex: &mut Option<TexId>,
    frozen: &mut bool,
    gray: bool,
) {
    if !*frozen {
        *frozen = gfx.snapshot(out, tex, gray).is_some();
    }
    if let Some(t) = tex.filter(|_| *frozen) {
        let (w, h) = gfx.size();
        out.clear();
        out.push(Draw {
            tex: t,
            pipe: Pipe::Sprite,
            inst: Inst {
                center: [w / 2.0, h / 2.0],
                half: [w / 2.0, h / 2.0],
                rot: 0.0,
                color: [1.0; 4],
                extra: [0.0; 4],
                uv: [0.0, 0.0, 1.0, 1.0],
            },
        });
    }
}

#[derive(Clone, Copy)]
struct ReplaySight {
    radar: bool,
    ships: bool,
}
impl ReplaySight {
    fn open(blind: bool) -> Self {
        Self {
            radar: blind,
            ships: blind,
        }
    }
    fn select(&mut self, blind: bool) {
        self.ships = blind;
    }
}

/// Последняя из новых дыр списка.
fn new_hole(old: &[mv_proto::HoleInfo], now: &[mv_proto::HoleInfo]) -> Option<u32> {
    now.iter()
        .map(|h| h.id)
        .filter(|id| old.iter().all(|o| o.id != *id))
        .max()
}

/// Такты сцены между соседними кадрами `s` и `now` ([`SceneStep`]): `stretched` — плёнка растянута, `paused` — плёнка
/// стоит (пауза повтора): сцене идут такты по 18 мс.
fn scene_step(s: SceneSeen, now: SceneSeen, stretched: bool, paused: bool) -> SceneStep {
    const LAST: u32 = FRAMES as u32 - 1;
    let ms = now.ms.saturating_sub(s.ms).min(4000);
    let new_day = s.day != now.day;
    let by_clock = (now.ms / 18).saturating_sub(s.ms / 18) as u32;
    let (film, rest) = if paused {
        (0, 0)
    } else if stretched {
        (by_clock, 0)
    } else {
        let from = if new_day { 0 } else { s.tick };
        (
            now.tick.min(LAST).saturating_sub(from.min(LAST)),
            now.tick.max(LAST).saturating_sub(from.max(LAST)),
        )
    };
    // Плёнку прервали — такт прыгает далеко вперёд: сцена столько не прошла.
    let most = (ms / 5 + 1) as u32;
    SceneStep {
        film,
        rest: rest.min(most),
        idle: if paused { by_clock.min(most) } else { 0 },
        ms,
        opened: false,
        new_day,
    }
}

/// Экран системы держится после плёнки своей гибели: `to` — сутки и срок показа
/// ([`Game::dying_to`]); срок этих суток ещё не поставлен — держит взрыв своего корабля `boom`.
fn dying_now(dead: Option<u32>, to: Option<(u32, i64)>, clock: i64, boom: bool) -> bool {
    dead.is_some_and(|d| match to {
        Some((day, till)) if day == d => clock < till,
        _ => boom,
    })
}

fn hole_graph(h: &mv_proto::HoleInfo) -> &str {
    if h.graph.is_empty() {
        "Hole.00"
    } else {
        &h.graph
    }
}

impl Game {
    fn hole_path(&self, graph: &str) -> Option<String> {
        let db = self.db.as_ref()?;
        db.image_path(graph)
            .or_else(|| db.key_path(&format!("Bm.{graph}")))
    }

    fn hole_radius(&self, h: &mv_proto::HoleInfo) -> f32 {
        self.db
            .as_ref()
            .and_then(|d| d.cfg.main.get(&format!("Data.SE.{}.Radius", hole_graph(h))))
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(HOLE_PICK_R)
    }

    /// Масштаб картинки ракеты; конфигурация читается один раз на код — рисуется и ищется каждый кадр.
    fn missile_scale(&self, code: &str) -> f32 {
        if let Some(k) = self.missile_scales.borrow().get(code) {
            return *k;
        }
        let k = self
            .db
            .as_ref()
            .and_then(|d| d.cfg.main.get(&format!("Data.SE.Missile.w{code}.Scale")))
            // Дробное — по цифрам.
            .map(|s| mv_data::sav::by_digits(s) as f32)
            .filter(|s| *s > 0.)
            .unwrap_or(1.);
        if self.db.is_some() {
            self.missile_scales.borrow_mut().insert(code.to_owned(), k);
        }
        k
    }

    /// Ракета на этом кадре.
    fn missile_pose(&self, m: &mv_film::MissileTrack) -> Option<Pose> {
        match self.frame_f() {
            Some(f) => flow_film::missile_at(m, f),
            None => m.at(self.frame()),
        }
    }

    fn missile_under(&self, wx: f32, wy: f32) -> Option<(&mv_film::MissileTrack, Pose)> {
        for m in &self.film.as_ref()?.missiles {
            let Some(p) = self.missile_pose(m) else {
                continue;
            };
            let code = m.graph_code();
            let key = format!("mis:{code}");
            let scale = self.missile_scale(code);
            if let (Some(mask), Some(sheet)) = (self.missile_masks.get(&key), self.sheets.get(&key))
                && mask.hit(
                    sheet,
                    self.tick(),
                    p.angle,
                    (wx - p.x) / scale,
                    (wy - p.y) / scale,
                    crate::screens::settings::live().hardware_render,
                )
            {
                return Some((m, p));
            }
        }
        None
    }
}

fn missile_sprite(kind: u8) -> u8 {
    match kind {
        64 => 1,
        67 => 2,
        _ => 0,
    }
}
const MISSILE_HALF: f32 = 16.0;
/// Два бита на точку листа, для аппаратного и программного режима.
/// При смене режима на ходу не надо перечитывать листы.
struct ShipMask {
    width: u32,
    height: u32,
    alpha: Vec<u8>,
    ruins: bool,
}

fn sprite_point(i: &Inst, (x, y): (f32, f32)) -> Option<(f32, f32)> {
    let (s, c) = i.rot.sin_cos();
    let (x, y) = (x - i.center[0], y - i.center[1]);
    let u = (x * c + y * s) / (2.0 * i.half[0]) + 0.5;
    let v = (y * c - x * s) / (2.0 * i.half[1]) + 0.5;
    (i.color[3] > 0. && (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v)).then_some((u, v))
}

fn target_alpha(alpha: u8, hardware: bool) -> bool {
    alpha > if hardware { 0 } else { 8 }
}

impl ShipMask {
    fn new(im: &mv_media::Rgba, ruins: bool) -> Self {
        let alpha = im
            .px
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| if ruins && p[..3] == [0; 3] { 0 } else { p[3] })
            .collect();
        Self {
            width: im.w,
            height: im.h,
            alpha,
            ruins,
        }
    }

    fn rotated(&self, i: &Inst, mouse: (f32, f32)) -> bool {
        let [a, b, c, d] = i.ship_corners();
        let pt = [mouse.0.trunc(), mouse.1.trunc()];
        let tri = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
            let edge = |p: [f32; 2], q: [f32; 2]| {
                let dx = q[0] - p[0];
                let dy = q[1] - p[1];
                let v = dx * (pt[1] - p[1]) - dy * (pt[0] - p[0]);
                (v > 0. || (v == 0. && (dy < 0. || (dy == 0. && dx > 0.)))).then_some(v)
            };
            let [x, y, z] = [edge(b, c)?, edge(c, a)?, edge(a, b)?];
            let area = x + y + z;
            (area > 0.).then_some([x / area, y / area, z / area])
        };
        let (u, v) = if let Some([_, y, z]) = tri(a, b, c) {
            (y + z, z)
        } else if let Some([_, y, z]) = tri(a, c, d) {
            (y, y + z)
        } else {
            return false;
        };
        let [x0, y0, x1, y1] = i.uv;
        let sample = |p: f32, lo: f32, hi: f32, n: u32| {
            let a = (lo * n as f32).round();
            let b = (hi * n as f32).round();
            let k = (a + p * (b - a) - 0.5).clamp(a, (b - 1.).max(a));
            (k as u32, (k.ceil() as u32).min(n - 1), k.fract())
        };
        let (x, x2, tx) = sample(u, x0, x1, self.width);
        let (y, y2, ty) = sample(v, y0, y1, self.height);
        let row = |j: u32| {
            let alpha = |k: u32| f32::from(self.alpha[(j * self.width + k) as usize]);
            alpha(x) * (1. - tx) + alpha(x2) * tx
        };
        (row(y) * (1. - ty) + row(y2) * ty) * i.color[3] >= 1.
    }

    fn hit(&self, i: &Inst, mouse: (f32, f32), hardware: bool) -> bool {
        if hardware && !self.ruins && i.extra != [0.; 4] && self.width > 0 && self.height > 0 {
            return self.rotated(i, mouse);
        }
        let Some((u, v)) = sprite_point(i, mouse) else {
            return false;
        };
        let [x, y, r, b] = i.uv;
        let col = ((x + u * (r - x)) * self.width as f32) as u32;
        let row = ((y + v * (b - y)) * self.height as f32) as u32;
        let k = (row * self.width + col) as usize;
        col < self.width && row < self.height && target_alpha(self.alpha[k], hardware || self.ruins)
    }
}

/// Планетарный бой, который переживает обрыв связи: окно MatrixGame и комната MatrixNet с партией не связаны, поэтому
/// переходят в новую [`Game`].
#[derive(Default)]
pub struct RobotKeep {
    crash: Option<RobotOutcome>,
    robot: Option<(
        Box<mv_proto::RobotStart>,
        crate::screens::robot_battle::Battle,
        bool, // В этом окне действительно запущен сетевой бой.
    )>,
    room: Option<(
        Box<mv_proto::RobotStart>,
        Vec<crate::screens::robot_battle::Seat>,
        crate::matrixnet::party::PartyRoom,
    )>,
    lobby: Option<crate::matrixnet::party::PartyRoom>,
    spect: bool,
}

/// Кооператив MatrixNet. При отказе комнаты хозяин играет один, у прямой связи нет сведений о рассадке.
fn robot_seats(
    s: &mv_proto::RobotStart,
    mine: bool,
    role: Option<&crate::screens::robot_battle::NetRole>,
    room_humans: Option<u8>,
) -> Option<ClientMsg> {
    use crate::screens::robot_battle::NetRole;
    let net = s
        .net
        .as_ref()
        .filter(|n| !n.pvp && !n.matrixnet.is_empty())?;
    let humans = match role {
        None if mine => 1,
        Some(NetRole::Room { .. }) => room_humans?,
        _ => return None,
    };
    (1..=net.players.len())
        .contains(&usize::from(humans))
        .then_some(ClientMsg::RobotSeats {
            battle: s.battle,
            humans,
        })
}

/// После отказа комнаты бой могли запустить в одиночку. В таком окне отсутствие итога — вопрос игроку.
fn robot_not_started(networked: bool, code: Option<i32>) -> bool {
    networked && code.is_none()
}

struct RobotOutcome {
    /// Вопрос о сбое боя уже на экране.
    asked: bool,
    battle: u32,
    number: Option<usize>,
    dif: i32,
    time: i64,
    stats: [i32; 6],
}

struct MissileMask {
    width: u32,
    height: u32,
    alpha: Vec<u8>,
}
impl MissileMask {
    fn hit(
        &self,
        sheet: &assets::Sheet,
        tick: u32,
        angle: f32,
        dx: f32,
        dy: f32,
        hardware: bool,
    ) -> bool {
        // Обратный поворот того же кадра, что в draw_missiles. Вход уже в координатах мира.
        let (s, c) = scene::byte_angle(angle).sin_cos();
        let u = (dx * c + dy * s) / (2.0 * MISSILE_HALF) + 0.5;
        let v = (dy * c - dx * s) / (2.0 * MISSILE_HALF) + 0.5;
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return false;
        }
        let [x, y, r, b] = sheet.uv((tick / 3) % sheet.n.max(1));
        let col = ((x + u * (r - x)) * self.width as f32) as u32;
        let row = ((y + v * (b - y)) * self.height as f32) as u32;
        col < self.width
            && row < self.height
            && target_alpha(self.alpha[(row * self.width + col) as usize], hardware)
    }
}

impl Game {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        name: String,
        vfs: Vfs,
        fonts: Fonts,
        cmd: UnboundedSender<ClientMsg>,
        log: Option<std::fs::File>,
        autoplay: Option<u32>,
        audio: crate::audio::Audio,
        planets_r: crate::planets::Renderer,
        db: Option<assets::GfxDb>,
        forms: Option<crate::forms::res::Res>,
    ) -> Self {
        let fx_seed = name_seed(&name);
        Self {
            audio,
            name,
            star_cards: None,
            loader: assets::Loader::start(vfs.clone()),
            art_visits: ArtVisits::default(),
            pending: HashSet::new(),
            upload_q: VecDeque::new(),
            sheets: HashMap::new(),
            missile_masks: HashMap::new(),
            ship_masks: HashMap::new(),
            ship_frames: HashMap::new(),
            rock_frames: HashMap::new(),
            ship_anim: HashMap::new(),
            anim_start: Instant::now(),
            ping_sent: None,
            pong_at: None,
            ping_rtt: None,
            pings: Vec::new(),
            now_ms: 0,
            art: HashMap::new(),
            scene: scene::Scene::default(),
            planet_graph: HashMap::new(),
            planet_screens: HashMap::new(),
            ship_icons: HashMap::new(),
            space_imgs: vec![],
            field: None,
            nebulae: vec![],
            sky: Default::default(),
            planets_r,
            p_tex: HashMap::new(),
            p_failed: HashSet::new(),
            p_last: HashMap::new(),
            holo_want: HashMap::new(),
            holo_tex: HashMap::new(),
            p_loaded: HashSet::new(),
            db,
            frame_work: (0, 0, 0.0),
            fonts,
            cmd,
            tex: HashMap::new(),
            text: HashMap::new(),
            settings: None,
            day: 0,
            stars: vec![],
            ui_screen_seen: String::new(),
            paths: Default::default(),
            ambience: None,
            amb_live: false,
            constellations: vec![],
            players: vec![],
            star: None,
            film: None,
            hist: VecDeque::new(),
            replay: None,
            held: std::collections::VecDeque::new(),
            cadence: Default::default(),
            shared_ms: 0,
            typing: Default::default(),
            star_now: None,
            items_now: None,
            cheat_hold: false,
            arrows: [false; 4],
            mouse_in: false,
            scroll_t: 0,
            me: None,
            play_from: 0,
            stretch: 1.0,
            film_len: 0.0,
            virtual_ms: None,
            tick_cache: std::cell::Cell::new(None),
            fx: fx::Fx::default(),
            fx_tail: Vec::new(),
            fx_seed,
            traces: fx_particles::Traces::new(fx_seed),
            fx_looks: HashMap::new(),
            fx_vfs: vfs,
            fx_hits: None,
            fx_flash: Arc::new(fx_clock::default_flash()),
            fx_flash_real: false,
            fx_heard: None,
            frame_no: 0,
            fx_seen: 0,
            fx_missed: false,
            ezos: HashMap::new(),
            gates: Vec::new(),
            planet_ui: forms.map(crate::screens::planet_ui::PlanetUi::new),
            landed_screen: "Planet".into(),
            restore_screen: ReturnScreen::None,
            map_star: None,
            hail: None,
            quest: None,
            quest_gate: Default::default(),
            arcade: None,
            transit: None,
            transit_next: None,
            transit_auto: (false, true),
            transit_hidden: None,
            robot: None,
            robot_asked: None,
            robot_gov_pending: false,
            robot_wait: None,
            robot_crash: None,
            robot_empty: None,
            robot_room: None,
            robot_lobby: None,
            robot_spect: false,
            join_offers: Vec::new(),
            game_dir: None,
            server_addr: String::new(),
            own_server: false,
            entry_note: None,
            entry_large: None,
            guest: false,
            frame_px: (1280.0, 720.0),
            station_talk: None,
            ui_dirty: true,
            known_pos: HashMap::new(),
            rings: Vec::new(),
            rings_landed: false,
            ring_place: RingPlace::Away,
            repair_wait: Vec::new(),
            repair_numbers: Vec::new(),
            msg_go: None,
            goods_loop: None,
            ship_loop: false,
            stage: Default::default(),
            spots: Default::default(),
            save_loop: false,
            probe_loop: None,
            probe_fade: None,
            probe_at: 0,
            timer_left: None,
            joining: Vec::new(),
            party_board: crate::screens::party_board::Board::new(),
            board_tex: None,
            flow_bar: crate::screens::flow_bar::FlowBar::new(),
            flow_tex: None,
            flow_at: None,
            chat: crate::screens::chat::Chat::new(),
            chat_link_pressed: false,
            chat_tex: None,
            bug: crate::screens::bug_report::Layer::default(),
            announce: Default::default(),
            announce_told: 0,
            lost_box: None,
            missile_scales: Default::default(),
            freeze_tex: None,
            frozen: false,
            overlay_tex: None,
            ship_back: None,
            ship_frozen: false,
            script_back: None,
            script_frozen: false,
            child_menu: None,
            child_menu_fence: None,
            talk_map: None,
            talk_view: None,
            talk_moved: false,
            overlay_frozen: false,
            map_frozen: false,
            map_tex: None,
            screen: Screen::System,
            camera: Camera::new(),
            follow_from: None,
            zoom: 1.0,
            wheel_zoomed: false,
            follow: true,
            manual_day: false,
            day_paced: false,
            activity: [0, 0],
            film_speed: film_cfg().0,
            film_speed_sent: None,
            flow: mv_proto::Flow::default(),
            options_sent: None,
            options_res: (0, 0),
            anchor: None,
            moving_anchor: None,
            arrival_follow: None,
            camera_start: (0.0, 0.0),
            cam_moving: false,
            status: "Подключение…".into(),
            mouse: (0.0, 0.0),
            hover: Default::default(),
            mornings: VecDeque::new(),
            map_off: false,
            card_hold: None,
            mods: Default::default(),
            phys_key: None,
            drag: None,
            radar_drag: false,
            hud_under: false,
            space_ship: false,
            weapon_sel: 0,
            weapons_open: false,
            arcade_mine: false,
            arcade_loading: false,
            arcade_ship: false,
            intro_stage: None,
            upload: None,
            ready_sent: false,
            turn_serial: 0,
            unready_at: None,
            script_turns: 0,
            script_asks: Default::default(),
            ready_at: None,
            pick_mode: PickMode::None,
            static_fx: Vec::new(),
            script_shots: Vec::new(),
            scene_seen: None,
            scene_step: SceneStep::default(),
            dying_to: None,
            film_fx_at: ((0, 0), 0),
            tele_at: ((0, 0), 0),
            trans: Vec::new(),
            station_anim0: HashMap::new(),
            station_gone: HashMap::new(),
            bridge: false,
            hole_pick: false,
            scan: None,
            scan_new: false,
            trade_dirty: false,
            ship_on_idle: false,
            buttons: vec![],
            log,
            autoplay: autoplay.map(Rng::new),
            autoplay_day: 0,
            autoplay_jump: None,
            old_sent: Default::default(),
            inflight: std::collections::VecDeque::new(),
            inflight_ship: std::collections::VecDeque::new(),
            ship_accepted: None,
            ship_cmd: None,
            talk_after_film: false,
            pick_t0: None,
            press: None,
            second: None,
            turn_at: None,
            pick_hover: None,
            circle_start: None,
            hail_after_film: None,
            hail_broke: false,
            talk_asked: None,
            music_at: MusicPlace::default(),
            music_seen: String::new(),
            talk_star: StarTalk::default(),
            hail_sound_due: false,
            goto_gov_open: false,
            autoplay_respawn: None,
            lost: None,
            menu_req: false,
            journal_req: false,
            rating_req: false,
            wb_film: None,
            prison_exit_seen: None,
            forms_open: [false; 4],
            new_hole: Default::default(),
            hail_sent: false,
            quick_req: None,
            intro_req: None,
            load_req: false,
            takeoff_req: None,
            panels: true,
            was_landed: None,
            stay_film: false,
            takeoff_panel: None,
            takeoff_hold: None,
            takeoff_tex: None,
            requests: 0,
            req_mark: 0,
            end_for: None,
            end_game_shown: false,
            end_load: false,
            race_seen: None,
            hyper_ready_day: None,
            hyper_hole: false,
            arrival_req_mark: 0,
            preview_req: false,
            new_preview_req: false,
            map_piece_wait: 0,
            preview: None,
            save_wait: false,
            save_auto: None,
            requested_save: None,
            save_from: None,
            failed_copy: None,
            came_wait: None,
            came: None,
            shot_wait: None,
            saved_stem: None,
            save_replace: None,
            save_shift: 0,
            save_map: None,
            preview_held: None,
            auto_came: false,
            exit_shot: None,
            exit_map_wait: 0,
            save_map_wait: 0,
            exit_to_menu: false,
            touched: None,
            closed: None,
            close_soon: None,
            entry_wait: None,
            minimize_req: false,
            load_after: None,
            end_menu: None,
            video_for: None,
            video_skip: false,
            video_left_down: false,
        }
    }

    /// Рейтинг рейнджеров открыт.
    fn rating_shown(&self) -> bool {
        self.planet_ui
            .as_ref()
            .is_some_and(crate::screens::planet_ui::PlanetUi::rating_shown)
    }

    /// Бортовой журнал открыт.
    fn journal_shown(&self) -> bool {
        self.planet_ui
            .as_ref()
            .is_some_and(crate::screens::planet_ui::PlanetUi::journal_shown)
    }

    /// Итог окна журнала → команды серверу (протокол 44).
    fn journal_outs(&mut self, outs: Vec<crate::screens::journal::Out>) {
        use crate::screens::journal::Out;
        for o in outs {
            let c = match o {
                Out::Close => {
                    self.log_line("журнал закрыт");
                    continue;
                }
                Out::Add(text) => Cmd::JournalAdd { text },
                Out::Delete(i) => Cmd::JournalDelete { index: i as u32 },
                Out::Clear => Cmd::JournalClear,
                Out::NewsClear => Cmd::JournalNewsClear,
                Out::Note(text) => Cmd::UserNote { text, goods: 0 },
            };
            self.send(c);
        }
    }

    /// Меню игры открыто.
    fn game_menu_shown(&self) -> bool {
        self.planet_ui
            .as_ref()
            .is_some_and(crate::screens::planet_ui::PlanetUi::game_menu_shown)
    }

    /// Просьба сохранить ушла, ответа ещё нет: выход в главное меню ждёт.
    fn save_pending(&self) -> bool {
        self.requested_save
            .is_some_and(|(t, _)| t.elapsed().as_secs() < 30)
            && self.lost.is_none()
    }

    /// Из боя аркады или с карты перелёта сейчас не выйти: сохранение не подтверждено или этот клиент держит сервер
    /// партии, а в ней есть другие игроки в сети ([`HOST_LEAVES`]).
    fn leave_refusal(&self) -> Option<&'static str> {
        let me = self.me.as_ref().map(|m| m.player);
        if self.save_pending() {
            Some(SAVE_PENDING)
        } else if holds_party(self.own_server, me, &self.players) {
            Some(HOST_LEAVES)
        } else {
            None
        }
    }

    /// Ответ меню игры: «Выход» — в главное меню; «Сохранить» — запись партии сервером под именем места игрока.
    fn game_menu_out(&mut self, out: Option<crate::screens::game_menu::Out>) {
        match out {
            Some(crate::screens::game_menu::Out::Exit) => {
                if self.save_pending() {
                    let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
                    if let Some(ui) = &mut self.planet_ui {
                        ui.notice(size, SAVE_PENDING);
                    }
                    return;
                }
                self.log_line("меню игры: выход в главное меню");
                self.exit_to_menu = true;
            }
            Some(crate::screens::game_menu::Out::Save) => {
                let new = self.save_row();
                self.log_line(&format!(
                    "окно сохранения: «{}», экран {:?}",
                    new.name, self.frame_px
                ));
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.save_open((self.frame_px.0 as i32, self.frame_px.1 as i32), new);
                    self.new_preview_req = true;
                }
            }
            // Гость партию не загружает: свой сервер на сейве — это другая партия.
            Some(crate::screens::game_menu::Out::Load) if self.guest => self.guest_load(),
            Some(crate::screens::game_menu::Out::Load) => {
                self.log_line("окно загрузки");
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.load_open((self.frame_px.0 as i32, self.frame_px.1 as i32));
                }
            }
            // Настройки и достижения из меню игры: те же экраны, что из главного меню.
            Some(crate::screens::game_menu::Out::Settings) => {
                self.log_line("настройки из игры");
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.sub_open(true);
                }
            }
            Some(crate::screens::game_menu::Out::Achievements) => {
                self.log_line("достижения из игры");
                if let Some(ui) = self.planet_ui.as_mut() {
                    if let Some(me) = self.me.as_ref() {
                        ui.set_party_ach(&me.achievements);
                    }
                    ui.sub_open(false);
                }
            }
            // Справка: окно сворачивается, файл справки установки запускается своим процессом.
            Some(crate::screens::game_menu::Out::Help) => {
                let help = self.planet_ui.as_ref().and_then(|u| u.help_file());
                let line = match help {
                    Some((exe, dir)) => {
                        match std::process::Command::new(&exe).current_dir(&dir).spawn() {
                            Ok(_) => {
                                self.minimize_req = true;
                                format!("справка: {}", exe.display())
                            }
                            Err(e) => format!("справка: {}: {e}", exe.display()),
                        }
                    }
                    None => "справка: нет файла справки".to_string(),
                };
                self.log_line(&line);
            }
            _ => {}
        }
        // Окно загрузки выбрало сохранение: партия кончается, клиент запускает его (свой сервер).
        let load = self.planet_ui.as_mut().and_then(|u| u.take_load());
        // Гость сюда приходит и клавишами F6–F8, и с экрана гибели: запрет один на все входы.
        if load.is_some() && self.guest {
            self.guest_load();
        } else if let Some((path, pilot)) = load {
            // Свой рейнджер, если он есть в партии сохранения: в шапке — хост (гость по `F8` становился им).
            let pilot = mv_server::savegame::load_pilot(&path, &pilot, &self.name);
            self.log_line(&format!("загрузить {} (пилот «{pilot}»)", path.display()));
            self.load_after = Some(crate::screens::main_menu::Launch {
                what: crate::screens::main_menu::LaunchKind::Sav(path),
                pilot,
            });
            self.exit_to_menu = true;
        }
        // Окно сохранения попросило записать партию (протокол 32).
        if let Some((name, replace)) = self.planet_ui.as_mut().and_then(|u| u.take_save()) {
            self.manual_request(name, replace);
        }
    }

    fn manual_request(&mut self, name: String, replace: Option<String>) {
        if self.save_busy() {
            return;
        }
        self.log_line(&format!("→ сохранить «{name}», заменить {replace:?}"));
        self.preview_wait(replace.clone());
        // Партия хаба: занятые имена и заменяемую строку знает только своя папка.
        let (name, replace) = match crate::screens::save_load::save_dir() {
            Some(dir) if self.hub_party() => {
                match crate::hub_saves::room().ask(&name, replace.as_deref(), &dir) {
                    Ok(request) => request,
                    Err(e) => {
                        self.preview_drop();
                        self.status = format!("Не удалось прочитать папку сохранений: {e}");
                        let line = self.status.clone();
                        self.log_line(&line);
                        return;
                    }
                }
            }
            _ => (name, replace),
        };
        let msg = match self.save_view() {
            Some(view) => ClientMsg::SaveWithView {
                name,
                replace,
                view,
            },
            None => ClientMsg::Save { name, replace },
        };
        self.send_save(msg, true);
    }

    /// Партия комнаты хаба: сохранения сервер присылает каждому.
    fn hub_party(&self) -> bool {
        !self.own_server && !self.guest
    }

    /// Только успешная запись служебной копии обходится без уведомления.
    pub fn save_stored(&mut self, s: crate::save_copy::Stored) {
        match s.path {
            Some(_) if s.name == "TurnSave" => {}
            Some(p) => {
                let stem = p.file_stem().unwrap_or_default().to_string_lossy();
                self.save_came(&stem);
            }
            None => self.copy_failed(&s.name),
        }
    }

    /// Пришедшее сохранение `name` не записалось в папку игрока.
    pub fn copy_failed(&mut self, name: &str) {
        let line = format!(
            "Сохранение «{name}» есть на сервере, но на этот компьютер не записалось: файл занят или нет места."
        );
        self.log_line(&line);
        if !matches!(name, "AutoSave" | "TurnSave") || !self.own_preview() {
            self.failed_copy = Some(name.to_string());
            self.came_wait = None;
            self.shot_wait = None;
        }
        self.status = line.clone();
        if name != "AutoSave"
            && let Some(ui) = self.planet_ui.as_mut()
        {
            ui.notice((self.frame_px.0 as i32, self.frame_px.1 as i32), &line);
        }
    }

    /// Камера вида системы не обязана совпадать с положением корабля.
    /// Позиции повтора и камеры спасательной капсулы в обычную игру не переносим.
    fn save_view(&self) -> Option<mv_proto::SaveView> {
        let me = self.me.as_ref()?;
        if self.replay.is_some()
            || self.playing()
            || me.dead.is_some()
            || me.docked.is_some()
            || me.landed_on.is_some()
            || me.hyper_to.is_some()
        {
            return None;
        }
        Some(mv_proto::SaveView {
            day: self.day,
            star: me.star,
            x: self.camera.x as i32,
            y: self.camera.y as i32,
            follow: self.follow,
            panel: self.weapons_open,
        })
    }

    /// Строка «новое сохранение»: имя — место игрока, раса — по картинке своего корабля, пилот,
    /// день, деньги.
    fn save_row(&self) -> crate::screens::save_load::NewRow {
        let me = self.me.as_ref();
        let race = me
            .and_then(|m| self.star.as_ref()?.ships.iter().find(|s| s.id == m.ship))
            .and_then(|s| s.graph.split('.').nth(1).map(str::to_string))
            .filter(|r| ["Maloc", "Peleng", "People", "Fei", "Gaal"].contains(&r.as_str()))
            .unwrap_or_else(|| "People".into());
        crate::screens::save_load::NewRow {
            name: self.save_name(),
            race,
            pilot: self.name.clone(),
            day: i64::from(self.day),
            money: me.map_or(0, |m| i64::from(m.money)),
        }
    }

    /// Имя новой записи — место игрока: «Планета `<Planet>`» на планете, у станции — её имя
    /// (`FormSaveManager.SaveInShip`, `<ShipName>`), иначе «Система `<Star>`».
    fn save_name(&self) -> String {
        let star = self.star.as_ref();
        let planet = self
            .me
            .as_ref()
            .and_then(|m| m.landed_on)
            .and_then(|p| star?.planets.iter().find(|x| x.id == p))
            .map(|p| p.name.clone());
        let lang = |k: &str, d: &str| {
            self.planet_ui
                .as_ref()
                .and_then(|u| u.lang(k))
                .unwrap_or_else(|| d.to_string())
        };
        let station = self
            .me
            .as_ref()
            .and_then(|m| m.docked)
            .and_then(|d| self.scene.ships.get(&d))
            .map(|(s, _)| s.name.clone());
        match (planet, station) {
            (Some(p), _) => {
                lang("FormSaveManager.SaveInPlanet", "Планета <Planet>").replace("<Planet>", &p)
            }
            (None, Some(s)) => {
                lang("FormSaveManager.SaveInShip", "<ShipName>").replace("<ShipName>", &s)
            }
            (None, None) => lang("FormSaveManager.SaveInSpace", "Система <Star>")
                .replace("<Star>", star.map_or("", |s| s.name.as_str())),
        }
    }

    /// Свой корабль (по последнему `Me` сервера).
    pub fn my_ship(&self) -> Option<u32> {
        self.me.as_ref().map(|m| m.ship)
    }

    /// Корабль звезды для шага `ship:` — id и точка системы: `me` — свой, `near` — ближайший к своему (не станция:
    /// щелчок не стыкует, `ShipInfo::dock`), иначе — по id.
    fn ship_point(&self, which: &str) -> Option<(u32, f32, f32)> {
        let (_, ships) = self.poses();
        let me = self.me.as_ref().map(|m| m.ship)?;
        let mine = ships.iter().find(|q| q.id == me)?;
        let station = |id: u32| {
            self.star
                .as_ref()
                .is_some_and(|s| s.ships.iter().any(|x| x.id == id && x.dock))
        };
        let dist = |q: &Pose| (q.x - mine.x).hypot(q.y - mine.y);
        let q = match which {
            "me" => Some(mine),
            "near" => ships
                .iter()
                .filter(|q| q.id != me && !station(q.id))
                .min_by(|a, b| dist(a).total_cmp(&dist(b))),
            id => id
                .parse::<u32>()
                .ok()
                .and_then(|id| ships.iter().find(|q| q.id == id)),
        }?;
        Some((q.id, q.x, q.y))
    }

    /// Предмет применён: экран корабля остаётся, у части артефактов — окно-ответ поверх; закрывает
    /// его только событие `ShipClose`.
    fn item_used(&mut self, kind: u8) {
        let note = match kind {
            31 => Some("FormShip.UseMissileDef"),
            // Транклюкатор выпущен в ангар на планете или станции: окно `FormShip.UseTranclucator`.
            25 if !self.space_ship => Some("FormShip.UseTranclucator"),
            // Маяк: окно `FormShip.UseTransmitter`, `<Star>` — звезда игрока; звук `Sound.UseATranc`.
            23 => Some("FormShip.UseTransmitter"),
            _ => None,
        };
        let star = self
            .star
            .as_ref()
            .map(|s| s.name.clone())
            .unwrap_or_default();
        // Маяк, выпуск транклюкатора в космосе и карта сокровищ (74) — со звуком.
        if matches!(kind, 23 | 74) || kind == 25 && self.space_ship {
            self.play_key("Sound.UseATranc");
        }
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.item_used(note, &star);
        }
    }

    /// Ответ на окно скрипта (протокол 124): итога команды сервер не шлёт — мимо очереди отправленных.
    /// Игрок на виде системы: не на планете, не у станции и не в гипере.
    fn space_view(&self) -> bool {
        self.screen == Screen::System
            && self.me.as_ref().is_some_and(|m| {
                m.landed_on.is_none() && m.docked.is_none() && m.hyper_to.is_none()
            })
    }

    /// Клиентское событие скрипта (протокол 128). `StarMapCenterView` — карта
    /// **системы**: камера в точку `(x, y)`, слежение снимается (как прокрутка); на экране системы (окна поверх не
    /// мешают) — `кругов` колец `Bm.SI.2Ring` в точке, нулевой кадр кольца `k` — `200·k` мс. Эффект `Effect.<имя>` —
    /// анимация в точке системы.
    fn script_ui_event(&mut self, ev: mv_proto::ScriptUiEvent) {
        match ev {
            mv_proto::ScriptUiEvent::MapCenter { x, y, rings } => {
                self.log_line(&format!("← центр карты скрипта ({x}, {y}), кругов {rings}"));
                let (x, y) = (x as f32, y as f32);
                self.follow = false;
                self.camera.set(x, y);
                let system = self.screen == Screen::System
                    && !self
                        .me
                        .as_ref()
                        .is_some_and(|m| m.landed_on.is_some() || m.docked.is_some());
                if system && rings > 0 {
                    self.rings_at(x, y, i64::from(rings));
                }
            }
            mv_proto::ScriptUiEvent::Effect { name, x, y, scale } => {
                self.log_line(&format!("← эффект скрипта {name} ({x}, {y}) {scale}%"));
                self.spawn_static_fx(&name, (x as f32, y as f32), scale, None);
            }
            mv_proto::ScriptUiEvent::LargeHelp(text) => {
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.large_message(text);
                }
            }
            mv_proto::ScriptUiEvent::ShipUpdate(change) => {
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.script_ship_update(change);
                }
            }
            mv_proto::ScriptUiEvent::UseNote { key } => {
                if let Some(cmd @ Sent::Use(_)) = self.inflight.front_mut() {
                    *cmd = Sent::Plain;
                }
                if !key.is_empty()
                    && let Some(ui) = self.planet_ui.as_mut()
                {
                    ui.item_used(Some(&key), "");
                }
            }
            mv_proto::ScriptUiEvent::Shot(fx) => self.show_script_shot(fx, false),
            mv_proto::ScriptUiEvent::Sound { key } => {
                self.play_key(&key);
            }
            mv_proto::ScriptUiEvent::ShipFilm { file, music } => {
                if let Some(cmd @ Sent::Use(_)) = self.inflight.front_mut() {
                    *cmd = Sent::Plain;
                }
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.ship_film_open(&file, &music);
                }
            }
            mv_proto::ScriptUiEvent::GoodsUsed {
                hand,
                left,
                laid,
                again,
            } => {
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.goods_used(hand, left, laid, again);
                }
            }
            mv_proto::ScriptUiEvent::ShipClose => {
                if (self.planet_ui.as_mut()).is_some_and(|ui| ui.ship_closed()) {
                    self.space_ship = false;
                }
            }
            mv_proto::ScriptUiEvent::SystemReenter => {
                let space_view = self.space_view();
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.space_view = space_view;
                    ui.reenter_system();
                }
            }
            mv_proto::ScriptUiEvent::HoleMade { hole } => {
                let now = self.clock().max(0) as u64;
                self.new_hole.made(hole, now);
            }
            mv_proto::ScriptUiEvent::CenterShip => self.snap_to_me(),
            mv_proto::ScriptUiEvent::Blink { money } => {
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.blinking_warning(money);
                }
            }
            mv_proto::ScriptUiEvent::FormClosed { name } => {
                self.log_line(&format!("← своё окно {name} закрыто"));
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.own_closed(&name);
                }
            }
        }
    }

    /// Настройки клиента для `GetGameOptions` (протокол 137): при входе и после смены настроек — экран игры и ключи
    /// `CFG.TXT`.
    fn send_game_options(&mut self) {
        let g = crate::screens::settings::options_gen();
        let (w, h) = (self.frame_px.0 as i32, self.frame_px.1 as i32);
        let res = if w > 0 && h > 0 { (w, h) } else { (1280, 720) };
        // Вход случается раньше первого кадра — настоящий размер экрана уходит следом.
        let still = std::mem::replace(&mut self.options_res, res) == res;
        if self.options_sent == Some((g, res))
            || self.options_sent.is_some_and(|s| s.0 == g && !still)
        {
            return;
        }
        self.options_sent = Some((g, res));
        let opts = crate::screens::settings::game_options();
        self.send(Cmd::GameOptions { res, opts });
    }

    /// Эффект `Effect.<имя>` в точке системы с масштабом длительности `scale` %: с шага плёнки `film` или с этого
    /// мгновения.
    fn spawn_static_fx(&mut self, name: &str, at: (f32, f32), scale: i32, film: Option<u16>) {
        let key = format!("fx:Effect.{name}");
        if let Some(p) = self.db.as_ref().and_then(|d| d.effect_path(name)) {
            self.want(&key, vec![p]);
            let late = match film {
                Some(f) if self.stretch_now() <= 1.0 => {
                    (self.tick().min(u32::from(FRAMES - 1))).saturating_sub(u32::from(f))
                }
                _ => 0,
            };
            self.static_fx.push(StaticFx {
                key,
                at,
                anim: fx::StaticAnim::new(scale, film.is_some(), late),
                frame: self.sky.frame,
            });
        }
    }

    /// Эффекты скриптов плёнки: запуск, когда плёнка дошла до их кадра; новая плёнка — с начала.
    fn film_script_fx(&mut self, gfx: &Gfx) {
        let Some(f) = self.film.as_ref() else {
            return;
        };
        let key = (f.star, f.day);
        if self.film_fx_at.0 != key {
            self.film_fx_at = (key, 0);
        }
        // Последний кадр хвоста — у звуков и эффектов гибели пристыкованных.
        let frame = self.tick().min(u32::from(mv_film::TAIL_START) + 1) as u16;
        let due: Vec<mv_film::ScriptFx> =
            f.fx.iter()
                .skip(self.film_fx_at.1)
                .take_while(|x| x.frame <= frame)
                .cloned()
                .collect();
        self.film_fx_at.1 += due.len();
        for mut x in due {
            // Вид системы был скрыт — звук давно прошедшего не звучит.
            if self.fx_missed && u32::from(frame - x.frame) > fx_draw::FX_LATE {
                match x.shot.as_mut() {
                    Some(s) => s.sound = false,
                    None if x.sound.is_some() => continue,
                    None => {}
                }
            }
            self.log_line(&format!(
                "эффект скрипта плёнки {} на кадре {}",
                x.name, x.frame
            ));
            if x.shot.is_some() {
                self.show_script_shot(x, true)
            } else if let Some(id) = x.sound {
                let (w, h) = gfx.size();
                let (a, b) = self.to_screen(gfx, x.x, x.y);
                // Без объекта звук молчит.
                if id != 0 && (0.0..w).contains(&a) && (0.0..h).contains(&b) {
                    self.play_key(&x.name)
                }
            } else {
                self.spawn_static_fx(&x.name, (x.x, x.y), x.scale, Some(x.frame));
            }
        }
    }

    /// Телепорт и похищение в плёнке: на кадре события — эффект
    /// `Effect.<имя>` в точке; у станции со своими картинками перехода вместо эффекта — переход ([`scene::Trans`]).
    /// Кончившиеся переходы снимаются; после прихода — обычная анимация с кадра 0.
    fn film_tele_fx(&mut self, star: u32) {
        let now = self.now_ms;
        self.trans.retain(|t| t.star == star);
        let mut done = Vec::new();
        for (i, t) in self.trans.iter().enumerate() {
            // Картинка не пришла за 15 с — переход снят (иначе станция не рисовалась бы вовсе).
            if self.trans_frame(t, now).is_none() && now.saturating_sub(t.t0) > 15_000
                || self.trans_finished(t, now)
            {
                done.push(i);
            }
        }
        for i in done.into_iter().rev() {
            let t = self.trans.remove(i);
            if t.out {
                self.station_gone.insert(t.ship, t.star);
            } else {
                self.station_anim0.insert(t.ship, now);
            }
        }
        // Другая звезда — пометки ухода прежней не нужны.
        self.station_gone.retain(|_, s| *s == star);
        let Some(f) = self.film.as_ref() else {
            return;
        };
        let key = (f.star, f.day);
        if self.tele_at.0 != key {
            self.tele_at = (key, 0);
        }
        let frame = self.frame();
        let fade = !crate::screens::settings::live().anim_ship;
        let due: Vec<fx::TeleFx> = self
            .fx
            .tele
            .iter()
            .skip(self.tele_at.1)
            .take_while(|x| x.frame <= frame)
            .cloned()
            .collect();
        self.tele_at.1 += due.len();
        for x in due {
            if let Some(out) = x.out
                && self.scene.trans.contains_key(&x.ship)
            {
                // Событие уже позади (клиент вошёл или вернулся на карту посреди суток) — сцену открыли посреди
                // перехода: картинка с кадра 0 сразу.
                let late = scene::tele_late(frame, x.frame);
                self.log_line(&format!(
                    "переход станции {} {} {}{}",
                    x.ship,
                    if fade {
                        "прозрачностью"
                    } else {
                        "картинкой"
                    },
                    if out { "ухода" } else { "прихода" },
                    if late {
                        " (посреди перехода)"
                    } else {
                        ""
                    }
                ));
                self.trans.retain(|t| t.ship != x.ship);
                self.station_anim0.remove(&x.ship);
                self.station_gone.remove(&x.ship);
                self.trans.push(scene::Trans {
                    star,
                    ship: x.ship,
                    out,
                    at: x.at,
                    t0: now,
                    late,
                    fade,
                });
                continue;
            }
            self.log_line(&format!("эффект {} на кадре {}", x.name, x.frame));
            self.spawn_static_fx(x.name, x.at, x.scale, Some(x.frame));
        }
    }

    /// Переход кончился: картинка доиграла (картинка есть, а кадра на `now` уже нет).
    fn trans_finished(&self, t: &scene::Trans, now: u64) -> bool {
        let Some(keys) = self.scene.trans.get(&t.ship) else {
            return true;
        };
        if t.fade {
            return scene::fade_alpha(t.out, now.saturating_sub(t.t0)).is_none();
        }
        let key = &keys[usize::from(!t.out)];
        self.art_tex(key).is_some() && self.trans_frame(t, now).is_none()
    }

    /// Гостю на попытку загрузить партию — окно, почему нельзя.
    fn guest_load(&mut self) {
        let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.notice(size, GUEST_LOAD);
        }
    }

    fn send_script_answer(&mut self, id: u64, answer: mv_proto::ScriptAnswer) {
        self.script_asks.remove(&id);
        self.log_line(&script_answer_log(id, &answer));
        let _ = self
            .cmd
            .send(ClientMsg::Command(Cmd::ScriptAnswer { id, answer }));
    }

    /// Вопросы, которых на экранах уже нет: игрок на них не ответит, а партия на них стоит и не сохраняется — «отмена» сразу.
    fn script_asks_check(&mut self) {
        let lost: Vec<u64> = (self.script_asks.iter().copied())
            .filter(|&id| self.planet_ui.as_ref().is_none_or(|u| !u.script_holds(id)))
            .collect();
        for id in lost {
            self.log_line(&format!("вопрос скрипта {id} потерян экранами — «отмена»"));
            self.send_script_answer(id, mv_proto::ScriptAnswer::Cancel);
        }
    }

    /// Приказ, отказ на который не показывать ([`Sent::Quiet`]).
    fn send_quiet(&mut self, c: Cmd) {
        self.send(c);
        if let Some(s) = self.inflight.back_mut() {
            s.hush();
        }
    }

    /// Режим своей цели на карте включён: по виду игрока и без ждущего ответа щелчка.
    pub(super) fn custom_active(&self) -> bool {
        self.replay.is_none()
            && (self.me.as_ref())
                .and_then(|m| m.custom_target.as_ref())
                .is_some_and(|t| t.on)
            && !self.inflight.iter().any(|s| matches!(s, Sent::Custom))
    }

    /// Снять режим своей цели без события и подсказки: обычный щелчок карты, правая кнопка, выбор орудия, сканера,
    /// разговора или перехватчиков, конец хода.
    pub(super) fn custom_end(&mut self) {
        if !self.custom_active() {
            return;
        }
        self.send(Cmd::CustomTarget {
            obj: 0,
            click: true,
        });
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.custom_frame(false, None, false);
        }
    }

    /// Обычный щелчок при включённом режиме (выбраны орудия или перехватчики): окна `Help.Speed0` тогда нет, а у орудий
    /// последней выходит своя подсказка — отказы на приказы щелчка не показываются.
    fn map_order_quiet(&mut self, gfx: &Gfx, at: (f32, f32), planets: &[Pose], ships: &[Pose]) {
        let n = self.inflight.len();
        self.map_order(gfx, at, planets, ships);
        self.inflight.iter_mut().skip(n).for_each(Sent::hush);
    }

    fn send(&mut self, c: Cmd) {
        // События экранов и карточек — корабля, а его нет: сервер ответил бы отказом «корабль погиб».
        if matches!(c, Cmd::Form { .. } | Cmd::Card { .. })
            && self.me.as_ref().is_some_and(|m| m.dead.is_some())
        {
            return;
        }
        self.log_line(&format!("→ {c:?}"));
        // Новый приказ кораблю после конца хода снимает готовность (мир — `World::new_order_unready`).
        if matches!(
            c,
            Cmd::MoveTo { .. }
                | Cmd::MoveClick { .. }
                | Cmd::MoveStar { .. }
                | Cmd::Stop
                | Cmd::Land { .. }
                | Cmd::LandAt { .. }
                | Cmd::Dock { .. }
                | Cmd::Jump { .. }
                | Cmd::MapTeleport { .. }
                | Cmd::Hole { .. }
                | Cmd::Pursue { .. }
                | Cmd::Follow { .. }
                | Cmd::Attack { pursue: true, .. }
        ) && std::mem::take(&mut self.ready_sent)
        {
            self.unready_at = Some(i64::MAX);
        }
        if matches!(
            c,
            Cmd::Ready(_) | Cmd::ReadyNoFlight | Cmd::BreakFlight | Cmd::TakeOff
        ) {
            self.unready_at = None;
        }
        if matches!(c, Cmd::Ready(false)) {
            self.script_turns = 0;
            self.ready_sent = false;
            // Мир снимает и приказ «взлёт» (`World::takeoff_undone`): кнопка ангара снова ждёт нажатия. Начатые шторки
            // доигрывают сами.
            if (self.takeoff_hold.as_ref()).is_some_and(|h| !h.snap && !h.closing) {
                self.takeoff_hold = None;
            }
        }
        if matches!(c, Cmd::Ready(true) | Cmd::ReadyNoFlight) {
            // Конец хода гасит и режим своей цели.
            self.custom_end();
            self.ready_sent = true;
            self.ready_at = Some(self.clock());
            if crate::turn_bench::active() {
                eprintln!(
                    "turn_command day={} us={}",
                    self.day,
                    crate::turn_bench::us()
                );
            }
            // Конец хода (и взлёт — он сразу ведёт к расчёту суток): «следовать за кораблём» — по настройке
            // `ViewFollowShip`, даже если прежде игрок двигал камеру сам.
            self.follow = crate::screens::settings::live().follow;
            self.manual_day = true;
            // Выбор орудий гаснет в конце режима приказов.
            self.weapon_sel = 0;
        }
        // Взлёт, текстовый квест и сдача под арест ведут к автосейву сервера: снимок экрана до них —
        // его превью, когда придёт `Saved` (протокол 110).
        if matches!(c, Cmd::TakeOff | Cmd::QuestRun | Cmd::GoToPrison) && !self.own_preview() {
            self.preview_wait(None);
            self.save_auto = Some(self.day);
        }
        if matches!(c, Cmd::Jump { .. } | Cmd::Hole { .. })
            && let Some(ui) = self.planet_ui.as_mut()
        {
            ui.prepare_jump((self.frame_px.0 as i32, self.frame_px.1 as i32));
        }
        let course = self.requested_course(&c);
        self.inflight_ship
            .push_back((self.ship_cmd.take(), ShipChange::from_cmd(&c)));
        self.inflight.push_back(match c {
            Cmd::Ready(true) | Cmd::ReadyNoFlight => Sent::Ready,
            Cmd::Ready(false) => Sent::Unready,
            Cmd::TakeOff => Sent::TakeOff,
            Cmd::JournalAdd { .. } => Sent::JournalAdd,
            Cmd::JournalDelete { .. } => Sent::JournalDelete,
            Cmd::QuestRun | Cmd::GoToPrison => Sent::AutoSave,
            Cmd::BuyItem { id, .. }
                if self
                    .planet_ui
                    .as_ref()
                    .is_some_and(|ui| ui.hull_to_storage(id)) =>
            {
                Sent::StorageHull
            }
            Cmd::GoodsOnItem { .. } => self
                .planet_ui
                .as_ref()
                .map_or(Sent::Plain, |ui| Sent::Goods(ui.goods_action())),
            Cmd::ProbeToOrbit { item, .. } | Cmd::ProbeFromOrbit { item, .. } => Sent::Probe(item),
            Cmd::ProbeSwap { from, to, item, .. } if from != to => Sent::Probe(item),
            Cmd::UseItem { .. } => Sent::Use(0),
            Cmd::ShipTalk { .. } => Sent::Talk,
            // Предмет, который не взять, щелчок пропускает молча.
            Cmd::PickupItem { .. } | Cmd::PickupFirst { .. } | Cmd::PickupToggle { .. } => {
                Sent::Quiet(course)
            }
            // У «Полного ремонта» и после вопроса об узлах звук уже был — при отправке.
            Cmd::RepairItem { nodes, .. } => Sent::Repair {
                sound: !nodes,
                hand: None,
            },
            Cmd::RepairAll { hand, .. } => Sent::Repair { sound: false, hand },
            Cmd::GovBuyMap { .. } | Cmd::GovBribe | Cmd::GovBail { .. } => Sent::GovPayment,
            Cmd::QuestAsk
            | Cmd::QuestAccept { .. }
            | Cmd::QuestDecline
            | Cmd::QuestClose
            | Cmd::RobotClose
            | Cmd::RobotRejectAll => Sent::GovChoice,
            Cmd::RobotTake { .. } => Sent::RobotTake,
            Cmd::QuestVote { .. } => Sent::Vote,
            Cmd::TalkAnswer { .. } => Sent::Answer,
            Cmd::WindowAnswer { .. } => Sent::WindowAnswer,
            // События экранов — не приказы: игра отказа на них не знает.
            Cmd::Form { .. } | Cmd::ShipForm { .. } | Cmd::Card { .. } | Cmd::GovMenu => {
                Sent::Quiet(None)
            }
            Cmd::CustomTarget { click: true, .. } => Sent::Custom,
            Cmd::CustomTarget { click: false, .. } => Sent::CustomCheck,
            Cmd::AimWeapon { .. } => Sent::Aim,
            Cmd::Cheat(ref k) if mv_core::cheat::find("HOLE") == Some(k.code) => Sent::CheatHole,
            _ => match hand_item(&c) {
                Some(id) => Sent::Hand(id),
                None => course.map_or(Sent::Plain, Sent::Course),
            },
        });
        let cancel = matches!(c, Cmd::Ready(false));
        let _ = self.cmd.send(ClientMsg::command_at(c, self.turn_serial));
        if cancel {
            self.station_resume();
        }
    }

    /// Перед запуском суток ответ «взлёт» закрыл реплику на сервере. За свежей обращаемся после снятия готовности.
    fn station_resume(&mut self) {
        if let Some(talk) = &mut self.station_talk
            && talk.exit.as_deref() == Some("takeoff")
            && self
                .me
                .as_ref()
                .is_some_and(|m| m.docked == Some(talk.station) && m.dead.is_none())
        {
            talk.exit = None;
            self.takeoff_req = None;
            self.send(Cmd::TalkOpen);
        }
    }

    /// Приказ снял готовность здесь, а сервер мог его не принять: скорость 0, корабль под замком скрипта. Отказ сам по себе ничего не говорит: приказ сесть на закрытую станцию отклонён, а готовность
    /// мир уже снял. Слово сервера — список игроков, пришедший после ответа (`told`), или прежний список, если нового нет
    /// секунду. Сервер всё ещё считает игрока готовым — кнопка конца хода снова зажата.
    fn ready_word(&mut self, told: bool) {
        let Some(at) = self.unready_at else {
            return;
        };
        // В непрерывных ходах готовности нет.
        if self.flow.on {
            self.unready_at = None;
            return;
        }
        if !self.inflight.is_empty() {
            return;
        }
        let me = self.me.as_ref().map(|m| m.player);
        let ready = self.players.iter().any(|p| Some(p.id) == me && p.ready);
        let now = self.clock();
        if at == i64::MAX {
            self.unready_at = Some(now + 1000);
        } else if told || now >= at {
            self.unready_at = None;
            if ready {
                self.ready_sent = true;
                self.log_line("приказ не принят — готовность прежняя");
            }
        }
    }

    /// Взлёта из ангара не будет (готовность снята, сутки прошли на месте или кончились гибелью): кнопка «Взлёт» снова
    /// действует. Начатые шторки доигрывают сами, а пока сервер не ответил на сам «Взлёт»,
    /// ожидание остаётся: пришедшее раньше ответа — ещё не о нём (итог суток, посчитанных до нажатия).
    fn takeoff_forget(&mut self) {
        let asked = (self.inflight.iter()).any(|s| matches!(s, Sent::TakeOff));
        if !asked
            && self
                .takeoff_hold
                .as_ref()
                .is_some_and(|h| !h.snap && !h.closing)
        {
            self.takeoff_hold = None;
        }
    }

    /// Мир заменён целиком (вход, откат партии, воскрешение): окна прежнего мира закрыты — разговор с кораблём, экран
    /// станции, планеты, корабля и сканера, свой путь; новое место откроет свои.
    fn drop_windows(&mut self) {
        if self.ui_screen_seen == "Hangar" {
            self.audio.stop_simple();
        }
        self.ui_screen_seen.clear();
        self.hail_drop();
        self.repair_wait.clear();
        self.talk_asked = None;
        self.talk_star = StarTalk::default();
        self.talk_view = None;
        (self.bridge, self.station_talk, self.talk_after_film) = (false, None, false);
        (self.scan, self.scan_new) = (None, false);
        (self.space_ship, self.arcade_ship) = (false, false);
        (self.hole_pick, self.goto_gov_open) = (false, false);
        (self.takeoff_req, self.takeoff_hold) = (None, None);
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.take_shut_takeoff();
            ui.drop_world();
        }
        self.path_day_start();
    }

    /// Ответ на приказ прежнего мира: действия у него нет, но замок журнала, который приказ поставил, он снимает.
    /// `false` — таких приказов больше нет, ответ — новому миру.
    fn old_result(&mut self, ok: bool) -> bool {
        let Some(sent) = self.old_sent.pop_front() else {
            return false;
        };
        if let (Sent::JournalAdd | Sent::JournalDelete, Some(ui)) = (sent, self.planet_ui.as_mut())
        {
            ui.journal_old(sent == Sent::JournalAdd, ok);
        }
        true
    }

    /// Окна оклика или разговора с кораблём больше нет, ответа по нему сервер не ждёт.
    fn hail_drop(&mut self) {
        (self.hail, self.hail_sent) = (None, false);
        (self.hail_after_film, self.hail_sound_due) = (None, false);
        self.exchange_sync();
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.hail_end();
        }
    }

    /// Шаг без рук в космосе (`--space-steps`): клавиша, `Esc`, щелчок (нажатие), щелчок с `Ctrl`, `tap` (нажатие и
    /// отпускание); итог — строкой журнала.
    pub fn space_step(&mut self, gfx: &Gfx, step: &str) {
        use winit::keyboard::{Key, NamedKey};
        let parts: Vec<&str> = step.split(':').collect();
        // Чит-код — на любом экране.
        if let Some(word) = crate::cheat::step_word(step) {
            self.cheat_step(word);
            return;
        }
        // Бой аркады: свои клавиши и щелчок — [`Game::arcade_step`].
        if self.in_arcade() && self.arcade_step(gfx, &parts) {
            return;
        }
        match parts.as_slice() {
            ["key", k] => self.key(&Key::Character((*k).into())),
            // Клавиша с зажатым `Ctrl` (комплектации экрана корабля).
            ["ctrlkey", k] => {
                self.set_mods(false, true, false);
                self.key(&Key::Character((*k).into()));
                self.set_mods(false, false, false);
            }
            ["esc"] => self.key(&Key::Named(NamedKey::Escape)),
            // Отчёт об ошибке: открыть как щелчком по язычку, набрать текст, отправить (`Ctrl+Enter`).
            ["bug", "open"] => self.bug_open(),
            ["bug", "type", t] => self.bug.type_text(t),
            ["bug", "send"] => {
                self.set_mods(false, true, false);
                self.key(&Key::Named(NamedKey::Enter));
                self.set_mods(false, false, false);
            }
            ["enter"] => self.key(&Key::Named(NamedKey::Enter)),
            ["space"] => self.key(&Key::Named(NamedKey::Space)),
            // Только навести мышь (курсоры, карточки).
            ["move", x, y] => self.mouse_move(x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0)),
            // Правая кнопка там, где мышь: корабль ангара, предмет экрана корабля.
            ["right"] => {
                self.right(gfx, true);
                self.right(gfx, false);
            }
            // Будто игрок не трогал мышь и клавиши столько секунд.
            ["idle", s] => {
                let s = std::time::Duration::from_secs(s.parse().unwrap_or(0));
                self.touched = Instant::now().checked_sub(s);
            }
            ["f1"] => self.key(&Key::Named(NamedKey::F1)),
            ["f11"] => self.key(&Key::Named(NamedKey::F11)),
            ["insert"] => self.key(&Key::Named(NamedKey::Insert)),
            // Номер доступного ответа на текущем экране для синхронного нажатия цифры во всех окнах.
            ["votes"] => {
                let answers = self.quest.as_ref().map(|q| {
                    q.answers
                        .iter()
                        .take(9)
                        .enumerate()
                        .filter_map(|(i, a)| (!a.gray).then_some((i + 1, &a.text, &a.voters)))
                        .collect::<Vec<_>>()
                });
                self.log_line(&format!("шаг votes: {answers:?}"));
            }
            ["num0"] => {
                self.pickup_key(false);
            }
            ["numdot"] => {
                self.pickup_key(true);
            }
            ["down"] => self.key(&Key::Named(NamedKey::ArrowDown)),
            ["backspace"] => self.key(&Key::Named(NamedKey::Backspace)),
            ["pgdn"] => self.key(&Key::Named(NamedKey::PageDown)),
            ["f5"] => self.key(&Key::Named(NamedKey::F5)),
            ["f6"] => self.key(&Key::Named(NamedKey::F6)),
            ["f7"] => self.key(&Key::Named(NamedKey::F7)),
            ["f8"] => self.key(&Key::Named(NamedKey::F8)),
            ["answer", n] => {
                let id = n
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.hail.as_ref()?.answers.get(i).map(|a| a.id));
                if id.is_some() {
                    self.hail_answer(id);
                }
            }
            // Элемент карты галактики или нижней панели — щелчком мыши игры; иначе — экран планеты (`ui:hover:<имя>` —
            // только навести).
            // Навести на элемент карты галактики или нижней панели (табло «Прыжок в…» у `ButJump`).
            ["ui", "hover", name]
                if let Some((x, y)) = self
                    .planet_ui
                    .as_ref()
                    .and_then(|u| u.outer_node_center(name)) =>
            {
                self.log_line(&format!("шаг ui:hover:{name}: мышь игры в {x:.0},{y:.0}"));
                self.mouse_move(x, y);
            }
            ["ui", rest @ ..] if !rest.is_empty() => {
                let name = rest.join(":");
                match self
                    .planet_ui
                    .as_ref()
                    .and_then(|u| u.outer_node_center(&name))
                {
                    Some((x, y)) => {
                        self.log_line(&format!("шаг ui:{name}: щелчок мыши игры в {x:.0},{y:.0}"));
                        self.mouse_move(x, y);
                        self.left_click(gfx);
                        self.left_release();
                    }
                    None => self.click_named(&name),
                }
            }
            // Щелчок по звезде на открытой карте (выбор цели прыжка).
            ["star", id] => {
                let at = id.parse::<u32>().ok().and_then(|id| {
                    self.planet_ui
                        .as_ref()
                        .and_then(|u| u.galaxy_star_point(id))
                });
                self.log_line(&format!("шаг star:{id}: точка {at:?}"));
                if let Some((x, y)) = at {
                    self.mouse_move(x, y);
                    self.left_click(gfx);
                    self.left_release();
                }
            }
            // Щелчок по первой открытой дыре своей звезды.
            ["hole"] => {
                let at = self
                    .star
                    .as_ref()
                    .and_then(|s| s.holes.iter().find(|h| !h.closed))
                    .map(|h| (h.x, h.y));
                let n = self.star.as_ref().map_or(0, |s| s.holes.len());
                self.log_line(&format!("шаг hole: дыр в звезде {n}, открытая {at:?}"));
                if let Some((x, y)) = at {
                    let (sx, sy) = self.to_screen(gfx, x, y);
                    self.mouse_move(sx, sy);
                    self.left_click(gfx);
                    self.left_release();
                }
            }
            // Корабль звезды: `ship:<id>`, `ship:near` — ближайший к своему (не станция), `ship:me` — свой; щелчок
            // (нажатие и отпускание), `ship:hover:…` — только навести (курсоры режимов).
            ["ship", rest @ ..] if !rest.is_empty() => {
                let hover = rest[0] == "hover";
                let right = rest[0] == "right";
                // `ship:double:<id>` — двойной щелчок: приказ и конец хода.
                let double = rest[0] == "double";
                // `ship:ctrl:<id>` — щелчок с `Ctrl` (атака с преследованием).
                let ctrl = rest[0] == "ctrl";
                let which = rest.last().copied().unwrap_or("near");
                let at = self.ship_point(which);
                self.log_line(&format!("шаг ship:{}: {at:?}", rest.join(":")));
                if let Some((_, x, y)) = at {
                    // Цель — в центр вида: точка за краем окна включила бы прокрутку у края.
                    self.follow = false;
                    self.camera.set(x, y);
                    let (sx, sy) = self.to_screen(gfx, x, y);
                    self.mouse_move(sx, sy);
                    if right {
                        self.right(gfx, true);
                        self.right(gfx, false);
                    } else if double {
                        for _ in 0..2 {
                            self.left_press(gfx);
                            self.left_release();
                        }
                    } else if !hover {
                        if ctrl {
                            self.set_mods(false, true, false);
                        }
                        self.left_click(gfx);
                        self.left_release();
                        if ctrl {
                            self.set_mods(false, false, false);
                        }
                    }
                }
            }
            // Навести мышь на астероид звезды (`rock:<n>` — n-й в плёнке дня): камера на него — путь и карточка.
            ["rock", n] => {
                let n = n.parse::<usize>().unwrap_or(0);
                let frame = self.frame();
                let at = (self.film.as_ref())
                    .and_then(|f| f.sample_asteroids(frame).get(n).map(|a| (a.id, a.x, a.y)));
                self.log_line(&format!("шаг rock:{n}: {at:?}"));
                if let Some((_, x, y)) = at {
                    self.follow = false;
                    self.camera.set(x, y);
                    let (sx, sy) = self.to_screen(gfx, x, y);
                    self.mouse_move(sx, sy);
                }
            }
            // Левая кнопка по предмету в космосе (`item:<id>`): камера на предмет, щелчок (с выбранными орудиями — цель);
            // `item:hover:<id>` — только навести (курсор `Take`).
            // Ближайший к своему кораблю астероид — щелчок (камера на него), `asteroid:hover` — только навести.
            ["asteroid", rest @ ..] => {
                let me = self.my_point();
                let at = self.film.as_ref().zip(me).and_then(|(f, (mx, my))| {
                    f.sample_asteroids(self.frame())
                        .into_iter()
                        .min_by(|a, b| {
                            (a.x - mx)
                                .hypot(a.y - my)
                                .total_cmp(&(b.x - mx).hypot(b.y - my))
                        })
                        .map(|q| (q.id, q.x, q.y))
                });
                self.log_line(&format!("шаг asteroid: {at:?}"));
                if let Some((_, x, y)) = at {
                    self.follow = false;
                    self.camera.set(x, y);
                    let (sx, sy) = self.to_screen(gfx, x, y);
                    self.mouse_move(sx, sy);
                    if rest.first() != Some(&"hover") {
                        self.left_click(gfx);
                        self.left_release();
                    }
                }
            }
            // Предмет в космосе: `item:<id>`; `item:capsule` — спасательная капсула звезды,
            // `item:last` — новейший предмет, `item:near` — ближайший к своему кораблю (обломки погибшего рядом);
            // `item:hover:…` — только навести.
            ["item", rest @ ..] if !rest.is_empty() => {
                let hover = rest[0] == "hover";
                let items = self.star.as_ref().map_or(&[][..], |s| &s.items[..]);
                let me = self.my_pose(&self.poses().1).map(|p| (p.x, p.y));
                let id = match rest.last().copied() {
                    Some("near") => me
                        .and_then(|(mx, my)| {
                            self.scene
                                .items
                                .iter()
                                .min_by(|a, b| {
                                    (a.x - mx)
                                        .hypot(a.y - my)
                                        .total_cmp(&(b.x - mx).hypot(b.y - my))
                                })
                                .map(|i| i.id)
                        })
                        .unwrap_or(0),
                    Some("capsule") => items
                        .iter()
                        .filter(|i| i.kind == 70)
                        .map(|i| i.id)
                        .max()
                        .unwrap_or(0),
                    Some("last") => items.iter().map(|i| i.id).max().unwrap_or(0),
                    v => v.and_then(|v| v.parse::<u32>().ok()).unwrap_or(0),
                };
                let at = self
                    .scene
                    .items
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| (i.x, i.y));
                self.log_line(&format!("шаг item:{}: {at:?}", rest.join(":")));
                if let Some((x, y)) = at {
                    self.follow = false;
                    self.camera.set(x, y);
                    let (sx, sy) = self.to_screen(gfx, x, y);
                    self.mouse_move(sx, sy);
                    if !hover {
                        self.left_click(gfx);
                        self.left_release();
                    }
                }
            }
            // Левая кнопка по планете своей звезды (`planet:<id>`): камера на планету, щелчок — курс на посадку.
            ["planet", id] | ["planet", "hover", id] => {
                let id = id.parse::<u32>().unwrap_or(0);
                let at = self
                    .poses()
                    .0
                    .iter()
                    .find(|q| q.id == id)
                    .map(|q| (q.x, q.y));
                self.log_line(&format!("шаг planet:{id}: {at:?}"));
                if let Some((x, y)) = at {
                    self.follow = false;
                    self.camera.set(x, y);
                    let (sx, sy) = self.to_screen(gfx, x, y);
                    self.mouse_move(sx, sy);
                    if parts.len() == 2 {
                        self.left_click(gfx);
                        self.left_release();
                    }
                }
            }
            // Правая кнопка по планете своей звезды (`planet:right:<id>`): камера на планету, нажать и отпустить.
            ["planet", "right", id] => {
                let id = id.parse::<u32>().unwrap_or(0);
                let at = self
                    .poses()
                    .0
                    .iter()
                    .find(|q| q.id == id)
                    .map(|q| (q.x, q.y));
                self.log_line(&format!("шаг planet:right:{id}: {at:?}"));
                if let Some((x, y)) = at {
                    self.follow = false;
                    self.camera.set(x, y);
                    let (sx, sy) = self.to_screen(gfx, x, y);
                    self.mouse_move(sx, sy);
                    self.right(gfx, true);
                    self.right(gfx, false);
                }
            }
            // Нажать и отпустить (кнопки форм срабатывают на отпускание).
            ["tap", x, y] => {
                let (x, y) = (x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
                self.mouse_move(x, y);
                self.left_click(gfx);
                self.left_release();
            }
            [kind @ ("click" | "ctrl"), x, y] => {
                let (x, y) = (x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
                self.mouse_move(x, y);
                self.set_mods(false, *kind == "ctrl", false);
                // Меню, журнал и окно разговора в космосе отвечают на отпускание.
                let release = self.game_menu_shown() || self.journal_shown() || self.hail_open();
                self.left_click(gfx);
                if release {
                    self.left_release();
                }
                self.set_mods(false, false, false);
            }
            _ => {}
        }
        let hint = self
            .planet_ui
            .as_ref()
            .and_then(|u| u.large_text())
            .unwrap_or_default();
        let asking = self
            .planet_ui
            .as_ref()
            .is_some_and(crate::screens::planet_ui::PlanetUi::game_menu_asking);
        let menu = if self.exit_to_menu {
            "выход"
        } else if asking {
            "открыто, вопрос"
        } else if self.game_menu_shown() {
            "открыто"
        } else if self.menu_req {
            "открывается"
        } else {
            "нет"
        };
        // Чего ждёт «устоялось» (шаги без рук ждут его до 5 с): картинки в загрузке, картинки планет, экран планеты.
        let wait = if self.settled() {
            String::new()
        } else {
            let first: Vec<&str> = self.pending.iter().take(3).map(String::as_str).collect();
            format!(
                "; ждёт: картинок {} {first:?}, планет {:?}, экран планеты {}",
                self.pending.len(),
                self.p_loaded
                    .iter()
                    .filter(|k| !self.p_tex.contains_key(*k) && !self.p_failed.contains(*k))
                    .take(3)
                    .collect::<Vec<_>>(),
                !self.planet_settled()
            )
        };
        let line = format!(
            "шаг {step}: статус «{}», подсказка «{hint}», меню игры {menu}, камера {:.0},{:.0}, курсор {}{wait}",
            self.status,
            self.camera.x,
            self.camera.y,
            self.cursor_kind(gfx)
        );
        println!("{line}");
        self.log_line(&line);
    }

    fn play_ms(&self) -> u64 {
        self.settings
            .as_ref()
            .map_or(2500, |s| s.film_ms)
            .max(PLAY_MS_MIN)
    }

    /// Часы клиента, мс: реальное время с запуска, а в режиме снимков боя — по [`VIRTUAL_FRAME_MS`] за кадр.
    fn clock(&self) -> i64 {
        match self.virtual_ms {
            Some(v) => v as i64,
            None => self.anim_start.elapsed().as_millis() as i64,
        }
    }

    /// Часы без реального времени (снимки боя по тикам).
    pub fn set_virtual_clock(&mut self) {
        self.virtual_ms = Some(self.clock().max(0) as u64);
    }

    fn arrival_behind_panel(&self) -> bool {
        self.replay.is_none()
            && self.me.as_ref().is_some_and(|m| {
                m.dead.is_none()
                    && wait_for_arrival(
                        self.planet_ui.as_ref().is_some_and(|ui| ui.jump_held()),
                        m.hyper_to.is_some() || m.wb_flight,
                        m.docked.is_some(),
                    )
            })
    }

    /// Мс с начала проигрывания плёнки дня; на паузе повтора время плёнки стоит, пока запись не кончилась.
    fn played_ms(&self) -> u64 {
        if self.arrival_behind_panel() {
            return 0;
        }
        if let Some((p, rest)) = (self.replay.as_ref()).and_then(|r| Some((r.paused?, r.rest))) {
            return p + rest.map_or(0, |at| (self.clock() - at).max(0) as u64);
        }
        (self.clock() - self.play_from).max(0) as u64
    }

    /// Общая пауза непрерывных ходов. Мир сервера стоит в конце посчитанных суток, поэтому картинка не
    /// замирает посреди них: плёнка доигрывает своей скоростью и встаёт на последнем шаге.
    fn party_paused(&self) -> bool {
        self.flow.on && self.flow.paused.is_some()
    }

    /// Растяжка идущей плёнки; у повтора истории — своя скорость.
    fn stretch_now(&self) -> f64 {
        if self.replay.is_some() {
            1.0
        } else {
            self.stretch
        }
    }

    /// Мс плёнки своей скоростью (без растяжки) с начала проигрывания и её параметры тика: активность и `FilmSpeed`.
    fn film_clock(&self) -> (f64, [u8; 2], u8) {
        let fs = self.film_speed;
        let act = if self.fx.me_fight {
            [0, 0]
        } else {
            self.activity
        };
        let scale = (self.play_ms() as f64 / 2500.0).max(1e-3);
        (
            self.played_ms() as f64 / self.stretch_now() / scale,
            act,
            fs,
        )
    }

    /// Мс плёнки и часы эффектов этих суток. Между сутками — режим приказов, так же и повтор, вставший в конце последней записи; в непрерывных ходах, в идущем повторе и при своей
    /// гибели в этих сутках — темп плёнки.
    fn day_clock(&self) -> (f64, fx_clock::DayClock) {
        let (el, act, speed) = self.film_clock();
        let day = fx_clock::DayClock {
            act,
            speed,
            scale: (self.play_ms() as f64 / 2500.0).max(1e-3),
            rest: match &self.replay {
                Some(r) => r.rest.is_some(),
                None => (!self.flow.on || self.party_paused()) && !self.own_boom(),
            },
        };
        (el, day)
    }

    /// Свой корабль погиб взрывом, который плёнка этих суток показывает (или ещё доигрывает хвост).
    fn own_boom(&self) -> bool {
        self.me.as_ref().is_some_and(|m| {
            m.dead.is_some()
                && (self.fx.boom_of(m.ship).is_some()
                    || self.fx_tail.iter().any(|t| t.has_boom(m.ship)))
        })
    }

    /// Такт эффектов боя: шаг плёнки, а между сутками — два за такт карты.
    fn fx_tick(&self) -> u32 {
        self.day_clock().1.fx_tick(self.tick())
    }

    /// Такты сцены с прошлого кадра открытого экрана системы ([`SceneStep`]); в растянутой плёнке — по
    /// 18 мс, обычной скоростью.
    fn scene_clock(&mut self) {
        let shown = self.sky.is_shown();
        let day = (
            self.film.as_ref().map_or(0, |f| f.star),
            self.film.as_ref().map_or(0, |f| f.day),
            self.replay.as_ref().map(|r| r.idx),
        );
        let now = SceneSeen {
            frame: self.sky.frame,
            day,
            tick: self.tick(),
            ms: self.now_ms,
        };
        let old = std::mem::replace(&mut self.scene_seen, shown.then_some(now))
            .filter(|s| shown && s.frame.wrapping_add(1) == now.frame);
        self.scene_step = match old {
            None => SceneStep {
                opened: true,
                ..SceneStep::default()
            },
            Some(s) => {
                let paused =
                    (self.replay.as_ref()).is_some_and(|r| r.paused.is_some() && r.rest.is_none());
                scene_step(s, now, self.stretch_now() > 1.0, paused)
            }
        };
        self.fx_idle(self.scene_step.idle);
    }

    /// Тик с долей: в растянутой плёнке движение берётся между кадрами; без растяжки — целый тик.
    fn tick_f(&self) -> f64 {
        let n = self.tick();
        if self.stretch_now() <= 1.0 {
            return f64::from(n);
        }
        let (el, [a0, a1], fs) = self.film_clock();
        flow_film::tick_frac(el, n, |k| mv_film::act_tick_at(a0, a1, fs, k))
    }

    /// Длина такта сцены системы, мс: между сутками — 18, на плёнке суток и в повторе
    /// (на паузе тоже) — шаг плёнки. Растяжка непрерывных ходов такт не меняет: собственные анимации идут обычной
    /// скоростью.
    fn scene_step_ms(&self) -> f64 {
        let film = self.replay.is_some() || self.playing();
        if !film || self.film.is_none() {
            return mv_media::planet::TICK_MS;
        }
        let (_, [a0, a1], fs) = self.film_clock();
        let t = self.tick().min(u32::from(FRAMES) - 2);
        let at = |k| mv_film::act_tick_at(a0, a1, fs, k);
        (at(t + 1) - at(t)) * self.play_ms() as f64 / 2500.0
    }

    /// Дробный кадр растянутой плёнки; `None` — плёнка своей скоростью, кадр целый.
    fn frame_f(&self) -> Option<f32> {
        (self.stretch_now() > 1.0).then(|| self.tick_f().min(f64::from(FRAMES - 1)) as f32)
    }

    /// Тик собственной анимации эффекта (вспышка, взрыв, число урона), начатого на тике `start`, при тике плёнки `t`:
    /// в растянутой плёнке — обычная скорость от растянутого момента начала.
    fn fx_t(&self, start: u32, t: u32) -> u32 {
        flow_film::anim_tick(start, t, self.tick_f(), self.stretch_now())
    }

    /// Прозрачность корабля сейчас: путь дня и скрытие скриптом — по тику плёнки, взрыв — по своей анимации.
    fn ship_fade_now(&self, ship: u32) -> f32 {
        let t = self.fx_tick();
        let boom = self.fx.boom_of(ship).map_or(t, |b| self.fx_t(b.start, t));
        self.fx.ship_fade_with(ship, t, boom)
    }

    /// «Макс» — срок самой длинной плёнки участников. Для одиночной
    /// партии без серверной метки остаётся своя длина.
    fn film_stretch(&self, held_ms: u64) -> f64 {
        if !self.flow.on || self.party_paused() {
            return 1.0;
        }
        let period = flow_film::period(self.flow.speed, self.shared_ms, held_ms);
        flow_film::stretch(period, self.film_natural_ms())
    }

    /// Длина плёнки этих суток своей скоростью, мс.
    fn film_natural_ms(&self) -> f64 {
        let (_, [a0, a1], fs) = self.film_clock();
        mv_film::act_tick_at(a0, a1, fs, u32::from(FRAMES - 1)) * self.play_ms() as f64 / 2500.0
    }

    /// Ход партии от сервера: на паузе остаток плёнки доигрывает своей скоростью ([`Self::party_paused`]),
    /// пуск и новая скорость растягивают остаток на срок суток, пройденная часть остаётся. Во время повтора истории
    /// пауза доигрывает отложенную живую плёнку, а новая скорость действует со следующих суток.
    /// Хозяин партии с режимом ходов `f` — этот игрок, а не заместитель.
    fn party_owner(&self, f: &mv_proto::Flow) -> bool {
        let me = self.me.as_ref().map(|m| m.player);
        me.is_some() && f.owner == me && !f.deputy
    }

    /// Игрок — хозяин партии: менять её пароль можно ему.
    pub fn owns_party(&self) -> bool {
        self.party_owner(&self.flow)
    }

    fn set_flow(&mut self, f: mv_proto::Flow) {
        let now = self.clock();
        let el = self.played_ms() as f64 / self.stretch.max(1.0);
        let was = self.party_paused();
        if f != self.flow {
            self.log_line(&format!("ход партии: {f:?}"));
        }
        crate::screens::settings::party_seen_flow(f.on.then_some(f.speed));
        crate::screens::settings::party_seen_owner(self.party_owner(&f));
        let changed = f.on != self.flow.on || f.speed != self.flow.speed;
        if changed || f.paused.is_some() {
            self.cadence = Default::default();
        }
        self.flow = f;
        if !changed && was == self.party_paused() {
            return;
        }
        if let Some(r) = self.replay.as_mut() {
            if self.flow.on && self.flow.paused.is_some() {
                let el = (now - r.live.2).max(0) as f64 / self.stretch.max(1.0);
                r.live.2 = now - el.round() as i64;
                self.stretch = 1.0;
            }
            return;
        }
        let k = self.film_stretch(0);
        if self.film.is_some() && (k - self.stretch).abs() > 1e-9 {
            self.play_from = now - (el * k).round() as i64;
            self.stretch = k;
            if self.film_len > 0.0 {
                self.film_len = self.film_natural_ms() * k;
            }
        }
        // Пуск после доигранных суток: следующая плёнка начнётся не от их конца — стоянку на границе не считать.
        if was && !self.playing() {
            self.film_len = 0.0;
        }
    }

    /// Строка состояния — приглашение к ходу: в непрерывных ходах пробел — пауза и пуск.
    fn turn_hint(&self) -> String {
        if self.flow.on {
            format!("Вы в игре: «{}». Пробел — пауза и пуск.", self.name)
        } else {
            format!("Вы в игре: «{}». Пробел — конец хода.", self.name)
        }
    }

    /// Свой игрок — хозяин партии: скорость непрерывных ходов его.
    fn flow_owner(&self) -> bool {
        self.flow.owner.is_some() && self.flow.owner == self.me.as_ref().map(|m| m.player)
    }

    /// Панель непрерывных ходов видна: режим включён, экран космоса без повтора — или экран места, где стоит корабль.
    fn flow_bar_on(&self) -> bool {
        let video = self
            .planet_ui
            .as_ref()
            .is_some_and(|u| u.script_video_playing());
        self.flow_bar_here(video)
    }

    /// Квест, обмен и ролик закрывают панель и в космосе, и в месте посадки.
    fn flow_bar_here(&self, video: bool) -> bool {
        self.flow.on
            && self.screen == Screen::System
            && self.me.as_ref().is_some_and(|m| {
                !self.planet_active() || m.docked.is_some() || m.landed_on.is_some()
            })
            && self.replay.is_none()
            && self.arcade.is_none()
            && self.transit.is_none()
            && self.quest.is_none()
            && !self.exchange_open()
            && !video
    }

    /// Панель непрерывных ходов: в космосе — под рамкой радара (при разговоре — слева от его окна), вровень с её правым краем, на экранах
    /// планеты и станции — в правом верхнем углу ([`crate::screens::planet_ui::PlanetUi::flow_bar_at`]).
    fn draw_flow_bar(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        use crate::screens::flow_bar as fb;
        self.flow_at = None;
        if !self.flow_bar_on() || !self.flow_bar.ready() {
            self.flow_bar.cancel();
            return;
        }
        let m = fb::Model {
            speed: self.flow.speed,
            paused: self.flow.paused.clone(),
            owner: self.flow_owner(),
        };
        if self.flow_bar.update(&m) || self.flow_tex.is_none() {
            let im = self.flow_bar.image();
            self.flow_tex = Some(match self.flow_tex {
                Some(t) => gfx.update(t, &im),
                None => gfx.upload(&im),
            });
        }
        let Some(t) = self.flow_tex else { return };
        let (sw, _) = gfx.size();
        let ui = self.planet_ui.as_ref();
        let (x, y) = match ui.filter(|_| self.planet_active()) {
            Some(ui) => ui.flow_bar_at(sw as i32, fb::W),
            None => (ui.filter(|_| self.hail_open()))
                .and_then(|u| u.talk_bar_at(fb::W))
                .unwrap_or_else(|| {
                    let frame = (ui.and_then(|u| u.radar_frame()))
                        .unwrap_or(crate::forms::Rect::new(sw as i32 - fb::W, 0, fb::W, 204));
                    (frame.x + frame.w - fb::W, frame.y + frame.h + 2)
                }),
        };
        self.flow_at = Some((x, y));
        let (w, h) = gfx.tex_size(t);
        out.push(Draw {
            tex: t,
            pipe: Pipe::Sprite,
            inst: Inst {
                center: [x as f32 + w / 2.0, y as f32 + h / 2.0],
                half: [w / 2.0, h / 2.0],
                rot: 0.0,
                color: [1.0; 4],
                extra: [0.0; 4],
                uv: [0.0, 0.0, 1.0, 1.0],
            },
        });
    }

    /// Пауза и пуск непрерывных ходов от самого игрока (пробел, «конец хода», кнопка панели). Свой пуск — «следовать за
    /// кораблём» по настройке, как своё нажатие конца хода «по готовности»; начало суток в непрерывных ходах слежение не
    /// трогает.
    fn send_pause(&mut self, on: bool) {
        if !on {
            self.follow = crate::screens::settings::live().follow;
        }
        let _ = self.cmd.send(ClientMsg::Pause(on));
    }

    /// Нажатие на панели непрерывных ходов: `true` — съедено.
    fn flow_bar_down(&mut self, mx: i32, my: i32) -> bool {
        match self.flow_at {
            Some((x, y)) if self.flow_bar_on() => self.flow_bar.mouse_down(mx - x, my - y),
            _ => false,
        }
    }

    /// Отпускание на панели: пауза — любому, скорость — хозяину; `true` — съедено.
    pub(super) fn flow_bar_up(&mut self, mx: i32, my: i32) -> bool {
        use crate::screens::flow_bar::Act;
        if !self.flow_bar_on() {
            self.flow_bar.cancel();
            return false;
        }
        let Some((x, y)) = self.flow_at else {
            return false;
        };
        let (eaten, act) = self.flow_bar.mouse_up(mx - x, my - y);
        match act {
            Some(Act::Pause(on)) => {
                self.log_line(&format!("→ {} (панель)", if on { "пауза" } else { "пуск" }));
                self.send_pause(on);
            }
            Some(Act::Speed(s)) => {
                self.log_line(&format!("→ скорость {s:?}"));
                let _ = self.cmd.send(ClientMsg::DaySpeed(s));
            }
            None => {}
        }
        eaten
    }

    /// Картинки дыр: графика у каждого входа своя, ключ не зависит от номера дыры.
    fn want_holes(&mut self, holes: &[mv_proto::HoleInfo]) {
        let graphs: std::collections::BTreeSet<_> =
            holes.iter().map(|h| hole_graph(h).to_owned()).collect();
        for graph in graphs {
            if let Some(path) = self.hole_path(&graph) {
                self.want(&format!("fx:Bm.{graph}"), vec![path]);
            }
        }
    }

    /// Дыры звезды сменились между сутками; новая у игрока в космосе — откроется при показе экрана системы.
    fn holes_changed(&mut self, star: u32, holes: Vec<mv_proto::HoleInfo>) {
        self.want_holes(&holes);
        let in_space = self
            .me
            .as_ref()
            .is_some_and(|m| m.landed_on.is_none() && m.docked.is_none() && m.hyper_to.is_none());
        let view = match self.replay.as_ref() {
            Some(r) => r.live.1.as_ref(),
            None => self.star.as_ref(),
        };
        let Some(view) = view.filter(|v| v.id == star) else {
            return;
        };
        if let Some(id) = new_hole(&view.holes, &holes).filter(|_| in_space) {
            let now = self.clock().max(0) as u64;
            self.new_hole.made(id, now);
        }
        let view = match self.replay.as_mut() {
            Some(r) => r.live.1.as_mut(),
            None => self.star.as_mut(),
        };
        if let Some(view) = view {
            view.holes = holes;
        }
    }

    /// Плёнка суток запирает приказы и экраны — в режиме «по готовности»; показ своей гибели после неё — тоже. В непрерывных ходах плёнка идёт почти всё время: приказы, экраны и окна
    /// доступны и во время неё.
    fn film_locks(&self) -> bool {
        (self.playing() || self.dying()) && !self.flow.on
    }

    /// Плёнка для мыши и колец — и в те кадры перелёта, когда её сутки кончились, а следующие ещё не пришли.
    fn film_now(&mut self) -> bool {
        let plays = self.film_locks() || self.replay.is_some();
        let flies = self.in_flight() && !self.flow.on;
        let now = self.clock().max(0) as u64;
        self.hover.filming(plays, flies, now)
    }

    /// Плёнка своей гибели кончилась, экран системы ещё держится ([`Game::death_watch`]).
    fn dying(&self) -> bool {
        let dead = self.me.as_ref().and_then(|m| m.dead);
        dead.is_some() && dying_now(dead, self.dying_to, self.clock(), self.own_boom())
    }

    /// Плёнка суток `d` ещё идёт — экран гибели и конца игры после неё. В непрерывных ходах плёнка идёт
    /// всё время: достаточно, чтобы шла плёнка более поздних суток.
    fn film_of_day(&self, d: u32) -> bool {
        self.playing() && !(self.flow.on && self.film.as_ref().is_some_and(|f| f.day > d))
    }

    /// Свой корабль погиб в сутки `d`: их плёнка ещё идёт или экран системы держится 200 тиков после неё, пока виден
    /// взрыв.
    fn death_film(&self, d: u32) -> bool {
        self.film_of_day(d)
            || (self.dying_to).is_some_and(|(day, till)| day == d && self.clock() < till)
    }

    /// Плёнка суток гибели кончилась — сколько ещё держать экран системы: 200 тиков плёнки, если её кончил взрыв своего
    /// корабля; без взрыва (вход после гибели, гибель вне карты системы) — нисколько.
    fn death_watch(&mut self) {
        let Some(d) = self.me.as_ref().and_then(|m| m.dead) else {
            self.dying_to = None;
            return;
        };
        if self.dying_to.is_some_and(|(day, _)| day == d) || self.film_of_day(d) {
            return;
        }
        let wait = if self.own_boom() {
            (200.0 * self.day_clock().1.last_tick()).round() as i64
        } else {
            0
        };
        self.dying_to = Some((d, self.clock() + wait));
    }

    /// Тик проигрывания: шаг плёнки, а после последнего шага — такты сцены: между сутками по
    /// 18 мс, иначе темпом плёнки. Такт эффектов — [`Game::fx_tick`].
    /// Длина тика — по активности плёнки от сервера (протокол 93: 18 → 14 → 10 мс с плавной сменой, явный конец хода — с 0)
    /// и `FilmSpeed`; день «боя с игроком» — активность 0. `film_ms` сервера — масштаб.
    fn tick(&self) -> u32 {
        // Растянутая плёнка непрерывных ходов — те же тики, часы медленнее.
        let clock = self.day_clock();
        if let Some(c) = self.tick_cache.get()
            && c.clock == clock
        {
            return c.tick;
        }
        let tick = clock.1.tick(clock.0);
        self.tick_cache.set(Some(CachedTick { clock, tick }));
        tick
    }

    fn frame(&self) -> u16 {
        self.tick().min(u32::from(FRAMES - 1)) as u16
    }

    /// Идёт день с боем: (день, тик, тик конца всех эффектов) — для снимков по тикам.
    pub fn fight_tick(&self) -> Option<(u32, u32, u32)> {
        let f = self.film.as_ref()?;
        (self.fx.has_shots() && self.follow_from.is_some()).then(|| {
            let end = self.fx.end(&self.fx_clock(&fx_clock::Past::default()));
            (f.day, self.fx_tick(), end.max(u32::from(FRAMES - 1)))
        })
    }

    fn playing(&self) -> bool {
        // Сначала даём открыть экран. Дальше пустые для игрока сутки
        // не удерживают уже полученный прилёт. Сам прилёт и уход показываем.
        if self.replay.is_none()
            && self.planet_ui.as_ref().is_some_and(|ui| ui.jump_held())
            && let (Some(me), Some(film)) = (&self.me, &self.film)
            && film.behind_jump_panel(me.ship, me.hyper_to.is_some())
        {
            return false;
        }
        self.frame() < FRAMES - 1
    }

    /// Стыковка сменилась: к станции — разговор с начала, от станции — экран станции закрыть.
    /// `after_film` — смена пришла с итогом суток: разговор открыть, когда плёнка доиграет и игрок жив.
    fn docked_changed(&mut self, was: Option<u32>, now: Option<u32>, after_film: bool) {
        if now == was {
            return;
        }
        self.log_line(&format!("стыковка: {was:?} -> {now:?}"));
        self.bridge = false;
        self.station_talk = None;
        self.leave_planet();
        self.talk_after_film = false;
        if now.is_some() {
            // Погиб в бою аркады — на станцию его поставил сервер; разговор ждёт воскрешения.
            if after_film || self.me.as_ref().is_some_and(|m| m.dead.is_some()) {
                self.talk_after_film = true;
            } else {
                self.send(Cmd::TalkOpen);
            }
        }
    }

    /// Отложенное окно оклика: плёнка суток доиграла — камера на окликнувшего, кольца, окно.
    fn hail_after_film_tick(&mut self) {
        if self.hail_after_film.is_none() || self.film_locks() || self.hail_in_battle() {
            return;
        }
        if let Some(from) = self.hail_after_film.take() {
            self.log_line("плёнка доиграла — окно оклика");
            self.hail_rings(from);
            if self.autoplay.is_some() && !self.hail_sent {
                self.hail_answer(None);
            }
            if std::mem::take(&mut self.hail_sound_due) {
                self.play_key("Sound.Talk");
            }
        }
    }

    /// Отложенный разговор станции: плёнка суток доиграла, игрок жив и всё ещё пристыкован.
    fn talk_after_film_tick(&mut self) {
        // В непрерывных ходах плёнка не запирает, но прилёт на станцию виден целиком, как посадка.
        if !self.talk_after_film
            || self.film_locks()
            || self.landing_film()
            || self.replay.is_some()
        {
            return;
        }
        let Some(me) = self.me.as_ref() else {
            return;
        };
        if me.dead.is_some() {
            return;
        }
        self.talk_after_film = false;
        if me.docked.is_some() {
            self.log_line("стыковка за сутки — разговор станции");
            self.send(Cmd::TalkOpen);
        }
    }

    pub fn cycle_screen(&self) -> &'static str {
        if self.screen == Screen::Map {
            "карта"
        } else if self.space_ship {
            "корабль"
        } else if self.planet_active() {
            "планета"
        } else if self.me.is_some() {
            "система"
        } else {
            "ожидание"
        }
    }

    pub fn show_map(&mut self) {
        if self.screen != Screen::Map {
            self.map_frozen = false;
        }
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.hide_item_card();
        }
        self.screen = Screen::Map;
    }

    /// Карта галактики формой `ML.Galaxy` (есть данные игры, не в гипере — там прежняя карта).
    fn galaxy_shown(&self) -> bool {
        self.planet_ui.is_some() && self.me.as_ref().is_some_and(|m| m.hyper_to.is_none())
    }

    /// Прыжок к выбранной на карте звезде.
    fn map_jump(&mut self) {
        let cmds = self
            .planet_ui
            .as_mut()
            .map(|ui| ui.galaxy_jump())
            .unwrap_or_default();
        self.run_ui(cmds);
    }

    /// Закрыть карту галактики — на вид системы.
    pub(super) fn close_map(&mut self) {
        self.screen = Screen::System;
        self.press = None;
        self.hole_pick = false;
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.galaxy_close();
        }
    }

    /// Экран корабля в космосе при каждом показе дня, между сутками (`--space-ship`, снимки без рук).
    pub fn open_space_ship(&mut self) {
        self.ship_on_idle = true;
    }

    /// Исход побега из тюрьмы: «взлёт» — экран планеты закрыть и
    /// «готов» за игрока (сразу расчёт суток, как у кнопки взлёта ангара); «ангар» — экран ангара без сообщения. Один
    /// раз на смену исхода.
    fn prison_exit_react(&mut self) {
        let now = self.me.as_ref().and_then(|m| m.prison_exit.clone());
        match prison_exit_action(self.prison_exit_seen.as_deref(), now.as_deref()) {
            Some("takeoff") => {
                self.log_line("побег — взлёт, готов");
                self.leave_planet();
                self.send(Cmd::Ready(true));
            }
            Some("hangar") => {
                self.log_line("побег — ангар");
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.open_here("Hangar");
                }
            }
            _ => {}
        }
        self.prison_exit_seen = now;
    }

    /// Экраны с событиями скриптов 24 `OnEnteringForm` / 25 `OnLeavingForm` вне экрана планеты:
    /// экран системы — 24 при каждом показе, 25 при уходе с него; журнал, рейтинг, текстовый квест — открытие и
    /// закрытие. Решение движка: «показ» экрана системы — смена видимости ([`system_open`]; аркадный бой и квест его
    /// закрывают); ожидание конца расчёта суток перед 25 — у сервера (команды по порядку).
    fn form_events_tick(&mut self) {
        use mv_proto::form as f;
        let live = self.me.is_some();
        let ui = self.planet_ui.as_ref();
        let system = live
            && self.arcade.is_none()
            && self.quest.is_none()
            && system_open(SystemView {
                map: self.screen == Screen::Map,
                child_map: ui.is_some_and(|u| u.child_galaxy()),
                kept: self.ship_trade_open() || ui.is_some_and(|u| u.space_script()),
                replaced: self.space_ship
                    || self.scan.is_some()
                    || self.replay.is_some()
                    || ui.is_some_and(|u| u.menu_closes_system()),
                planet: self.planet_here(),
                closing: !self.forms_open[0] && ui.is_some_and(|u| u.is_open()),
            });
        // Дыра, созданная между сутками, появляется, когда экран системы открылся или закрылся разговор на нём.
        let clear = system
            && self.screen == Screen::System
            && !self.ship_trade_open()
            && !self.planet_ui.as_ref().is_some_and(|u| u.space_script())
            && !self.hail_open()
            && !self.hail_sent;
        let clock = self.clock().max(0) as u64;
        let star = self.star.as_ref();
        self.new_hole.tick(clock, clear, |id| {
            star.is_some_and(|s| s.holes.iter().any(|h| h.id == id))
        });
        let now = [
            (f::SYSTEM, system),
            (f::JOURNAL, live && self.journal_shown()),
            (f::RATING, live && self.rating_shown()),
            (f::TEXT_QUEST, live && self.quest.is_some()),
        ];
        for (i, (form, open)) in now.into_iter().enumerate() {
            if open != self.forms_open[i] {
                self.forms_open[i] = open;
                // Экран системы открывается заново после 25 экрана, который его сменил.
                if form == f::SYSTEM && open {
                    self.run_ui(vec![]);
                    // Режим приказов — с нуля: орудия, сканер, разговор,
                    // перехватчики; свою цель снимает мир.
                    self.pick_mode.cancel(&mut self.weapon_sel);
                }
                self.send(Cmd::Form { form, open });
            }
        }
        // `FormChange('StarMap')` кода мода (ExpInfoCenter после `RunChildForm('Info')`) и закрытое окно чит-кода `HOLE`: экран системы закрывается и открывается заново — 25, затем 24; следующий экран теперь он,
        // `F2`/`F3` из окна перебиты.
        if self
            .planet_ui
            .as_mut()
            .is_some_and(|u| std::mem::take(&mut u.system_reenter))
        {
            self.child_menu = None;
            self.child_menu_fence = None;
            if system && self.forms_open[0] {
                self.sky_reenter();
                self.log_line("экран системы заново: 25, 24");
                // Как при всяком открытии: режим приказов — с нуля, созданная между сутками дыра появляется.
                self.pick_mode.cancel(&mut self.weapon_sel);
                if clear {
                    let star = self.star.as_ref();
                    self.new_hole.reopened(clock, |id| {
                        star.is_some_and(|s| s.holes.iter().any(|h| h.id == id))
                    });
                }
                self.send(Cmd::Form {
                    form: f::SYSTEM,
                    open: false,
                });
                self.send(Cmd::Form {
                    form: f::SYSTEM,
                    open: true,
                });
            }
        }
    }

    /// Курсора нет: экран перелёта с роликом, ролик заявки скрипта.
    pub fn cursor_off(&self) -> bool {
        self.planet_ui
            .as_ref()
            .is_some_and(|u| u.jump_film_shown() || u.script_video_playing())
    }

    /// Курсор: имя `Graph.Cursor` или ключ значка в руке (`Bm.…`). Экраны планеты и корабля — их
    /// курсор ([`PlanetUi::cursor`](crate::screens::planet_ui::PlanetUi::cursor)); на экране системы: таскание вида
    /// (правая кнопка, радар) — `Scroll`; сканер, разговор, перехватчики — `…Full` по [`mode_cursor_full`], иначе
    /// `…Small`; выбраны орудия — `FireFull` над кораблём (и своим), станцией, предметом, астероидом или снарядом в
    /// дальности хоть одного выбранного орудия, иначе `FireSmall`. Над панелью, радаром и напарниками — всегда `…Small`.
    pub fn cursor_kind(&self, gfx: &Gfx) -> String {
        if let Some(v) = &self.arcade
            && !self.arcade_ship
            && !self.cheat_over()
        {
            return if v.take_cursor() { "Take" } else { "Main" }.into();
        }
        if let Some(t) = self.transit.as_ref().filter(|_| self.transit_front()) {
            return t.cursor().into();
        }
        if self.game_menu_shown() || self.journal_shown() || self.rating_shown() {
            return "Main".into();
        }
        if self.planet_active() {
            return self
                .planet_ui
                .as_ref()
                .and_then(|u| u.cursor())
                .unwrap_or_else(|| "Main".into());
        }
        if self.screen != Screen::System {
            return "Main".into();
        }
        // Перетаскивание карты или радара и полоса прокрутки у края окна.
        if self.drag.is_some() || self.radar_drag || self.on_scroll_strip(gfx) {
            return "Scroll".into();
        }
        // Своя цель на карте: над картой, и над пустым местом, — курсор скрипта.
        if let Some(t) = (self.me.as_ref())
            .and_then(|m| m.custom_target.as_ref())
            .filter(|_| self.custom_active())
        {
            return (self.planet_ui.as_ref())
                .and_then(|ui| ui.custom_under())
                .map_or_else(|| "Main".into(), |obj| custom_cursor(t, obj));
        }
        if self.pick_mode == PickMode::None && self.weapon_sel == 0 {
            // Над предметом, который захват может взять, — `Take`.
            if self.pick_item_under(gfx).is_some_and(|(_, take)| take) {
                return "Take".into();
            }
            return "Main".into();
        }
        let (wx, wy) = self.to_world(gfx, self.mouse.0, self.mouse.1);
        let (_, ships) = self.poses();
        let me = self.me.as_ref().map(|m| m.ship);
        let mine = ships.iter().find(|q| Some(q.id) == me).map(|q| (q.x, q.y));
        if self.pick_mode == PickMode::None {
            // Свой корабль — не цель, но для курсора — корабль, как любой.
            let own = || {
                let at = mine.filter(|_| self.own_under((wx, wy)))?;
                Some((1, self.me.as_ref()?.ship, at))
            };
            let at = self
                .weapon_target_at(&ships, wx, wy)
                .map(|hit| (hit.0, hit.1, hit.3))
                .or_else(own);
            let full = !self.map_off
                && at.zip(mine).is_some_and(|((kind, id, at), me)| {
                    let distance = self.aim_distance(me, (kind, id), at);
                    aiming_slots(self.weapon_sel, distance, |k| {
                        self.weapon_at(k).map(|w| w.range)
                    })
                    .next()
                    .is_some()
                });
            return if full { "FireFull" } else { "FireSmall" }.into();
        }
        // Первый корабль под мышью, и свой; станция закрывает пристыкованных к ней.
        let full = self
            .ship_at_mouse(gfx, true)
            .filter(|_| !self.map_off)
            .zip(mine)
            .is_some_and(|((id, _, at), m)| {
                let owner = self
                    .star
                    .as_ref()
                    .and_then(|s| s.ships.iter().find(|x| x.id == id))
                    .map_or(0, |x| x.owner);
                mode_cursor_full(
                    self.pick_mode,
                    (at.0 - m.0).hypot(at.1 - m.1),
                    self.radar_range(),
                    self.clicks().is_some_and(|c| c.swarmed.contains(&id)),
                    owner == 5,
                    self.is_ruins(id),
                    self.icpt_range(),
                )
            });
        let kind = if self.pick_mode == PickMode::Interceptors {
            "Interceptors"
        } else if self.pick_mode == PickMode::Scan {
            "Scan"
        } else if self.pick_mode == PickMode::Talk {
            "Talk"
        } else {
            "Fire"
        };
        format!("{kind}{}", if full { "Full" } else { "Small" })
    }

    /// Масштаб вида системы: экранных пикселей на единицу мира.
    pub fn set_zoom(&mut self, z: f32) {
        self.wheel_zoomed = false;
        self.zoom = z.clamp(0.05, 3.0);
    }

    pub fn log_line(&mut self, s: &str) {
        if let Some(f) = self.log.as_mut() {
            let _ = writeln!(f, "{s}");
        }
    }

    /// Все заказанные картинки пришли и у каждой заказанной планеты есть картинка (для снимка).
    /// Держать прежний кадр: картинки нового экрана планеты или окна ещё грузятся (`Res::holding`).
    pub fn hold_frame(&self) -> bool {
        self.planet_ui.as_ref().is_some_and(|u| u.res().holding())
    }

    /// Отметить первый показ GameLoad после удержания старого кадра.
    pub fn frame_presented(&mut self) {
        let now = self.clock().max(0) as u64;
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.game_load_presented(now);
        }
    }

    pub fn settled(&self) -> bool {
        self.pending.is_empty()
            && self
                .p_loaded
                .iter()
                .all(|k| self.p_tex.contains_key(k) || self.p_failed.contains(k))
            && self.planet_settled()
    }

    /// День `d` получен и показан до конца. `d == 0` — снимок при входе. В
    /// непрерывных ходах плёнка идёт почти всё время — день считается показанным с начала его плёнки.
    pub fn day_shown(&self, d: u32) -> bool {
        self.me.is_some() && !self.film_locks() && (d == 0 || self.day > d)
    }

    /// Сообщение сервера: итог суток, пришедший во время своей плёнки (не повтора), и всё после него ждут её конца
    /// ([`Game::release_held`]).
    pub fn recv(&mut self, m: ServerMsg, timing: Option<mv_proto::FilmTiming>) {
        let now = self.clock();
        // TCP сохраняет порядок. Все итоги ПЕРЕД общей паузой уже посчитаны, и на паузе все игроки доходят до последнего
        // из них. Отстающему — сразу к последнему: прежние плёнки очереди он не доигрывает.
        if let ServerMsg::Flow(f) = &m
            && f.on
            && f.paused.is_some()
        {
            let days = |g: &Self| {
                let day = |m: &ServerMsg| matches!(m, ServerMsg::DayResult { .. });
                g.held.iter().filter(|(m, ..)| day(m)).count()
            };
            if days(self) > 1 {
                self.log_line(&format!("общая пауза: в очереди суток {}", days(self)));
            }
            while days(self) > 1
                && let Some((msg, stamp, at)) = self.held.pop_front()
            {
                self.show_message(msg, stamp, at);
            }
        }
        // Чтение верхнего экрана (`CurrentForm`) отвечает сразу: сервер на нём стоит посреди суток, а очередь ждала бы
        // конца плёнки. Другой вопрос в очереди мог бы экран сменить — тогда по порядку.
        let read = matches!(&m, ServerMsg::ScriptAsk { ask: mv_proto::ScriptAsk::Ui { func, args }, .. }
            if func == "CurrentForm" && args.is_empty())
            && !(self.held.iter()).any(|(h, ..)| matches!(h, ServerMsg::ScriptAsk { .. }));
        if read || passes_held(&m) {
            self.show_message(m, timing, now);
            return;
        }
        // Откат партии или переподключение полностью заменяет старый мир.
        // Чат, пинг и состояние партии уже проходят мимо очереди.
        if matches!(m, ServerMsg::Welcome { .. }) {
            // Непоказанные сутки сервер ждал бы ещё 10 с, а конец прежнего квеста или боя второй раз не придёт.
            let mut skipped = Vec::new();
            for (msg, stamp, at) in std::mem::take(&mut self.held) {
                match msg {
                    ServerMsg::DayResult { day, .. } if self.flow.on => {
                        let _ = self.cmd.send(ClientMsg::FilmDone { day });
                    }
                    ServerMsg::CommandResult { ok, .. } => skipped.push(ok),
                    msg if outlives_world(&msg) => self.show_message(msg, stamp, at),
                    _ => {}
                }
            }
            self.script_asks.clear();
            self.shared_ms = 0;
            self.cadence = Default::default();
            self.show_message(m, timing, now);
            // Эти ответы уже прочитаны из TCP, но ждали конца плёнки и были отброшены.
            for ok in skipped {
                self.old_result(ok);
            }
            return;
        }
        // Свой бой аркады, а напарники ходят дальше: плёнок их суток в бою не видно, и такты боя за ними не
        // ждут.
        if self.arcade.is_some() || self.transit.is_some() {
            while let Some((msg, stamp, at)) = self.held.pop_front() {
                self.show_message(msg, stamp, at);
            }
            self.show_message(m, timing, now);
            return;
        }
        // Ответ о пути в непрерывных ходах — на экран сразу: за итогом следующих суток он стоял бы всю плёнку, и путь то
        // был, то нет.
        if let ServerMsg::ShipPath(p) = &m
            && let Some(days) = self.days_ahead()
        {
            self.path_reply((**p).clone(), days);
            return;
        }
        // Сутки могут досчитаться и на паузе (например, после ответа на окно скрипта): они играют так же.
        let day = matches!(m, ServerMsg::DayResult { .. });
        // Ждёт итог суток и то, что пришло после него; ответы на свои действия без итога в очереди видны сразу.
        let queued = (self.held.iter()).any(|(m, ..)| matches!(m, ServerMsg::DayResult { .. }));
        if queued || (day && self.film_waits()) {
            self.held.push_back((m, timing, now));
            return;
        }
        self.show_message(m, timing, now);
    }

    /// Следующий итог суток ждёт конца идущей плёнки: она на экране. Под экранами планеты, станции и квеста плёнки не видно, и итог показывается сразу — иначе второй подряд конец хода отвечал до 3,6 с. Плёнка своей посадки, стыковки и взлёта видна.
    fn film_waits(&self) -> bool {
        self.playing() && self.replay.is_none() && !self.film_unseen()
    }

    fn film_unseen(&self) -> bool {
        self.quest.is_some()
            || (self.me.as_ref())
                .is_some_and(|m| m.dead.is_none() && (m.landed_on.is_some() || m.docked.is_some()))
                && self.planet_here()
                && !self.landing_film()
    }

    /// Плёнка доиграла — придержанные сообщения по порядку; новый итог суток снова ждёт конца своей плёнки.
    pub fn release_held(&mut self) {
        // Непрерывные ходы, отстали на двое суток и больше (заминка связи на «Макс») — прежние сутки показываются разом,
        // играют только последние, как на общей паузе: по одним партию не догнать никогда. «По
        // готовности» перелёт играет все сутки подряд: пропускать ли их или ждать летящего, решает пользователь.
        let days = |g: &Self| {
            let day = |m: &ServerMsg| matches!(m, ServerMsg::DayResult { .. });
            g.held.iter().filter(|(m, ..)| day(m)).count()
        };
        let mut due = if self.film_waits() || !self.flow.on {
            0
        } else {
            days(self)
        };
        if due > 1 {
            self.log_line(&format!("отстали: в очереди суток {due}, играем последние"));
        }
        // Итог показан — идёт его плёнка, а то, что стояло за ним, ждать её конца не должно: в
        // непрерывных ходах следующий итог приходит раньше, чем кончится плёнка, и очередь не пустела никогда.
        while let Some((m, ..)) = self.held.front() {
            let day = matches!(m, ServerMsg::DayResult { .. });
            if day && due == 0 && self.film_waits() {
                break;
            }
            due = due.saturating_sub(usize::from(day));
            let Some((m, timing, at)) = self.held.pop_front() else {
                break;
            };
            self.show_message(m, timing, at);
        }
    }

    /// Партия уже пришла (вход Welcome).
    pub fn welcomed(&self) -> bool {
        self.settings.is_some()
    }

    fn show_message(&mut self, m: ServerMsg, timing: Option<mv_proto::FilmTiming>, received: i64) {
        if let ServerMsg::ScriptAsk { id, .. } = &m {
            self.script_asks.insert(*id);
        }
        let trace = match &m {
            ServerMsg::DayResult { day, .. } if crate::turn_bench::active() => {
                Some((*day, std::time::Instant::now()))
            }
            _ => None,
        };
        self.apply_message(m, timing, received);
        if let Some((day, start)) = trace {
            crate::turn_bench::applied(day, start.elapsed());
        }
    }

    fn apply_message(&mut self, m: ServerMsg, timing: Option<mv_proto::FilmTiming>, received: i64) {
        // Пинг приходит раз в секунду: экран он не меняет и перестраивать его не должен.
        self.ui_dirty |= changes_screen(&m);
        // Только новый вид мира, не каждое служебное сообщение и не собственный ответ на подсветку.
        if let Some(ui) = self.planet_ui.as_mut() {
            match &m {
                ServerMsg::Welcome { .. } | ServerMsg::DayResult { .. } => ui.refresh_hand(false),
                ServerMsg::Me(me) => ui.refresh_hand(me.usability_reply),
                ServerMsg::Talk(_) => ui.talk_came(),
                _ => {}
            }
        }
        match m {
            ServerMsg::Welcome {
                turn,
                settings,
                snapshot,
                private_treasury,
                private_storage,
                private_maps,
                private_survey,
                private_probes,
                private_clan_side,
                private_clan_story,
                flow,
                battle_pvp,
                max_players,
            } => {
                // В тот же канал, что и приказы, перед всеми действиями нового мира.
                let _ = self.cmd.send(ClientMsg::WorldSeen(turn));
                self.turn_serial = turn;
                self.entry_wait = None;
                self.set_flow(*flow);
                self.drop_windows();
                crate::screens::settings::party_seen_treasury(private_treasury);
                crate::screens::settings::party_seen_storage(private_storage);
                crate::screens::settings::party_seen_maps(private_maps);
                crate::screens::settings::party_seen_survey(private_survey, private_probes);
                crate::screens::settings::party_seen_clan(private_clan_side, private_clan_story);
                crate::screens::settings::party_seen_battle(battle_pvp, max_players);
                crate::screens::settings::party_seen_death(snapshot.me.death_rule);
                self.old_sent.append(&mut self.inflight);
                self.inflight_ship.clear();
                self.star_now = None;
                self.items_now = None;
                self.hyper_hole = false;
                // Окно оклика или разговора прежнего мира: своё сервер пришлёт следом.
                self.hail = None;
                self.hail_after_film = None;
                (self.hail_broke, self.hail_sound_due) = Default::default();
                self.repair_wait.clear();
                self.exchange_sync();
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.hail_end();
                    if ui.is_ship_trade() {
                        ui.close();
                    }
                }
                crate::screens::settings::party_seen(settings.turn_timer_ms);
                self.settings = Some(settings);
                // Темп плёнки клиента (протокол 93) — сразу при входе.
                let (speed, days) = film_cfg();
                self.film_speed = speed;
                self.film_speed_sent = Some((speed, days));
                self.send(Cmd::FilmSpeed { speed, days });
                // Новое подключение начинает с «классических» траекторий.
                self.paths.reset();
                let _ = self.cmd.send(ClientMsg::Profile {
                    got: crate::screens::achievements::profile_got(),
                });
                self.options_sent = None;
                self.send_game_options();
                // Вошли заново, а окно планетарного боя всё это время шло: бой ждёт его итога.
                if let Some(battle) = self.robot_battle() {
                    let _ = self.cmd.send(ClientMsg::RobotOn { battle });
                }
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.hold_reset();
                    ui.gov_reset();
                    ui.script_reset();
                    ui.ui_over = snapshot.ui.clone();
                    ui.resume_gov = snapshot.resume_gov;
                }
                // Открытый журнал показывает записи прежнего мира: номер строки при удалении был бы чужим.
                if self.planet_ui.as_ref().is_some_and(|ui| ui.journal_shown()) {
                    self.send(Cmd::JournalOpen);
                }
                self.day = snapshot.day;
                // Откат мог вернуть те же сутки: «готов» из гипера за них шлётся заново.
                self.hyper_ready_day = None;
                self.script_turns = 0;
                if let Some(ui)=self.planet_ui.as_mut(){ui.galaxy_stars_changed();}
                self.stars = snapshot.stars;
                self.constellations = snapshot.constellations;
                self.players = snapshot.players;
                self.replay_drop();
                (self.film_fx_at, self.tele_at) = Default::default();
                self.station_gone.clear();
                self.station_anim0.clear();
                self.trans.clear();
                self.scene = Default::default();
                self.robot_asked = None;
                self.robot_wait = None;
                // История полётов от сервера (протокол 136: разосланные сутки и записи сохранения партии); нет — пусто,
                // повтор не открывается.
                self.hist.clear();
                for r in &snapshot.history {
                    self.hist_add(r.star.clone(), r.film.clone(), r.range);
                }
                self.sky.terron = None;
                self.star = Some(snapshot.star);
                self.film = Some(snapshot.film);
                // Камера при входе — из сейва, а не по кораблю.
                self.camera
                    .set(snapshot.me.camera_x as f32, snapshot.me.camera_y as f32);
                // Слежение — из сейва, если в настройках не выключено автоцентрирование (`ViewFollowShip`).
                self.follow = snapshot.me.camera_follow && crate::screens::settings::live().follow;
                // Панель оружия — из сейва: экран системы сразу в этом положении.
                self.weapons_open = snapshot.me.panel_up;
                self.follow_from = None;
                self.ship_accepted = None;
                self.me = Some(snapshot.me);
                self.unready_at = None;
                // Режим ходов пришёл раньше вида игрока: хозяин ли он, видно только теперь.
                crate::screens::settings::party_seen_owner(self.owns_party());
                // Готовность — как её помнит сервер: после отката и загрузки ход стоит, у вернувшегося — прежняя.
                self.ready_sent = self
                    .me
                    .as_ref()
                    .is_some_and(|m| self.players.iter().any(|p| p.id == m.player && p.ready));
                crate::screens::shop::set_dom_look(self.me.as_ref());
                crate::screens::shop::set_repair_limit(self.me.as_ref());
                self.prison_exit_react();
                let forces = self.stars.iter().filter(|s| !s.forces.is_empty()).count();
                let radar = self.me.as_ref().map_or(0.0, |m| m.radar_map);
                self.log_line(&format!(
                    "карта: круг радара {radar}, силы у {forces} звёзд"
                ));
                // В ангаре из сейва не запускаем разговор и его побочные эффекты.
                if snapshot.resume_station || snapshot.resume_gov {
                    self.restore_screen = ReturnScreen::None;
                } else {
                    self.restore_screen = self.restore_screen.at(
                        self.me.as_ref().is_some_and(|m| m.docked.is_some()),
                        self.me.as_ref().is_some_and(|m| m.landed_on.is_some()),
                    );
                }
                if !snapshot.resume_station
                    && self.restore_screen != ReturnScreen::Hangar
                    && self.me.as_ref().is_some_and(|m| m.docked.is_some())
                {
                    self.log_line("вход пристыкованным — разговор станции");
                    // Стыковка, замеченная до входа целиком (воскрешение), — та же самая.
                    self.talk_after_film = false;
                    self.send(Cmd::TalkOpen);
                }
                let star = self.star.as_ref().map_or(0, |s| s.id);
                self.sky.enter_galaxy(star, snapshot.space_images);
                // Музыку ставит открывшийся экран ([`Self::music_tick`]).
                self.music_at = MusicPlace::entered(self.music_spot());
                self.music_seen.clear();
                self.new_hole = Default::default();
                self.dying_to = None;
                self.preload(false);
                self.build_fx();
                self.gates_day(false);
                for s in self.stars.clone() {
                    self.star_image(&s.graph);
                }
                self.play_from = self.clock() - 600_000;
                self.fx_heard = Some(self.fx_tick());
                // Снимок входа — не плёнка суток: стоянку на границе считать от первой плёнки.
                self.film_len = 0.0;
                self.stretch = 1.0;
                self.gates_enter(&snapshot.gates);
                self.status = self.turn_hint();
            }
            ServerMsg::DayResult {
                turn,
                day,
                star,
                film,
                players,
                me,
                stars,
                activity,
                anchor,
                constellations,
                sounds,
                kept,
                anchor_to,
                still,
            } => {
                self.turn_serial = turn;
                let replayed = self.replay_drop();
                // Звезда после чит-кода старше этого итога.
                self.star_now = None;
                self.items_now = None;
                // Оклик ИИ, на который не ответили до этих суток, расчёт уже счёл отказом: окно прочь, новый придёт следом. Разговор по щелчку и скрипта (вид 4) закрывает сервер.
                if self.hail.as_ref().is_some_and(|h| h.kind != 4) {
                    self.hail_drop();
                }
                let audio_start=crate::turn_bench::active().then(Instant::now);
                for k in &sounds {
                    self.play_key(k);
                }
                if let Some(t)=audio_start{
                    eprintln!("turn_sound day={day} us={} enqueue_us={} sounds={}",crate::turn_bench::us(),t.elapsed().as_micros(),sounds.len());
                }
                // Скрипт изменил созвездия за сутки — карта берёт новые контуры.
                if let Some(c) = constellations {
                    self.constellations = c;
                }
                // Сутки пошли не от своего конца хода (нажал другой игрок, перелёт, гипер) — «следовать за кораблём» по
                // настройке, как при своём нажатии. В непрерывных ходах сутки начинает сервер: слежение ставит только свой пуск
                // ([`Game::send_pause`]), иначе камера каждые сутки уходила к своему кораблю.
                if follow_on_day(self.ready_sent, self.flow.on) {
                    self.follow = crate::screens::settings::live().follow;
                }
                // Слежение, снятое сутками прихода: в непрерывных ходах своего нажатия, которое его вернёт, нет.
                // Сдвинул игрок вид сам — не возвращаем.
                if self.flow.on && self.arrival_follow == Some((self.camera.x, self.camera.y)) {
                    self.follow = true;
                }
                self.arrival_follow = None;
                // Свой путь убирается, когда сутки пошли, а не по своему «готов» — пока ждём остальных, он виден.
                self.camera_start = (self.camera.x, self.camera.y);
                self.moving_anchor = camera::moving_anchor(&film, anchor_to);
                self.path_next_day(film.star);
                self.anchor = anchor;
                // `FilmSpeed` сменился в настройках — серверу (он ждёт конца плёнки такой длины).
                let (speed, days) = film_cfg();
                if self.film_speed_sent != Some((speed, days)) {
                    self.film_speed_sent = Some((speed, days));
                    self.send(Cmd::FilmSpeed { speed, days });
                }
                self.send_game_options();
                // «Готов. Ждём остальных…» к новым суткам устарело — снова приглашение к ходу.
                if self.status.starts_with("Готов.") {
                    self.status = self.turn_hint();
                }
                // Владельцы и отношения планет на карте — на конец дня (протокол 24).
                if let Some(ui)=self.planet_ui.as_mut(){ui.galaxy_stars_changed();}
                self.morning_push(film.star, film.day);
                self.stars = stars;
                let h = film.playback_hash();
                let flight = me_flight(&players, me.ship);
                if let Some(f) = self.log.as_mut() {
                    let _ = writeln!(f, "день {day} звезда {} хэш {h:016x}", film.star);
                    let _ = writeln!(f, "  перелёт {}", if flight { "идёт" } else { "нет" });
                    if let Some(e) = me.gear.iter().find(|i| i.kind == 44 && i.installed) {
                        let _ = writeln!(
                            f,
                            "  свой двигатель: {:.3} %{}, форсаж {}",
                            e.condition,
                            if e.broken { ", сломан" } else { "" },
                            if me.afterburner { "вкл" } else { "выкл" }
                        );
                    }
                }
                // Стазис: номер суток стоит; эффекты новой плёнки того же номера — с начала.
                self.day = if still { day } else { day + 1 };
                if still {
                    (self.film_fx_at, self.tele_at) = Default::default();
                }
                let own_turn = own_day(self.ready_sent, self.flow.on);
                let flying = self.in_flight();
                self.ready_sent = false;
                self.unready_at = None;
                // После прыжка в систему и взлёта камера — на игроке в этот момент: у взлетевшего —
                // планета в первом кадре плёнки суток (корабль на планете стоит в её точке), после прыжка — свой корабль в
                // первом кадре; позы нет — камера сервера (конец суток). Иначе стоит там, где её оставили.
                let takeoff = camera::takes_off(&film, me.ship);
                if takeoff {
                    // Из разговора станции и после боя «готов» может прийти без Cmd::TakeOff.
                    self.follow = follow_takeoff(self.me.as_ref());
                }
                let moved = takeoff || self.me.as_ref().is_none_or(|p| {
                    p.star != me.star || p.landed_on.is_some() || p.docked.is_some() || p.hyper_to.is_some()
                });
                let was_flying = self
                    .me
                    .as_ref()
                    .is_some_and(|p| p.hyper_to.is_some() || p.wb_flight);
                if was_flying && me.hyper_to.is_none() && !me.wb_flight {
                    self.arrival_req_mark = self.requests;
                }
                if !was_flying && me.hyper_to.is_some() {
                    self.hyper_hole = film.events.iter().any(|e| {
                        matches!(e.kind, mv_film::EventKind::HoleIn { ship, .. } if ship == me.ship)
                    });
                    // Вид фона выбирает уход в гипер, даже если дальше бой аркады, а не экран перелёта.
                    let group = if self.hyper_hole { 2 } else { 1 };
                    crate::screens::jump::note_style(group, self.day);
                }
                if moved {
                    let (planets, ships) = film.sample(0);
                    let from = self
                        .me
                        .as_ref()
                        .and_then(|p| p.landed_on)
                        .filter(|_| self.me.as_ref().is_some_and(|p| p.star == me.star));
                    let start = match from {
                        Some(pl) => planets.iter().find(|q| q.id == pl),
                        None => ships.iter().find(|q| q.id == me.ship),
                    };
                    let (cx, cy) = start.map_or((me.camera_x as f32, me.camera_y as f32), |q| {
                        (q.x.trunc(), q.y.trunc())
                    });
                    self.camera.set(cx, cy);
                }
                // Сутки прихода из гипера, дыры или телепорта через экран перелёта: центр — точка
                // прихода, слежение снято — камера стоит весь день; вернут его `C` и следующий конец хода.
                if self.me.as_ref().is_some_and(|p| p.hyper_to.is_some())
                    && me.hyper_to.is_none()
                    && let Some((x, y)) = camera::arrival_view(&film, me.ship)
                {
                    self.camera.set(x, y);
                    self.arrival_follow =
                        std::mem::replace(&mut self.follow, false).then_some((x, y));
                }
                self.follow_from = Some(-1);
                let remaining = if replayed {
                    Default::default()
                } else {
                    self.remaining_fx(&film)
                };
                let launches = fx::Fx::launches_today(self.film.as_ref(), &film);
                let fresh = fx::Fx::missiles_today(self.film.as_ref(), &film);
                self.terron_day(&star, &film);
                // Стоянка и сутки посреди гипера в историю не идут.
                if kept {
                    self.hist_push(&star, &film);
                }
                self.star = Some(star);
                // Хвост предыдущих суток уже снят по их часам.
                self.activity = activity;
                self.film_speed = speed;
                self.film = Some(film);
                self.new_hole.film();
                self.players = players;
                let was = self.me.as_ref().and_then(|m| m.docked);
                let now = me.docked;
                self.stay_film = self.me.as_ref().is_some_and(|m| stays_after_takeoff(kept, m, &me));
                // Сутки с открытым мостиком кончились посадкой: дальше — экран планеты.
                if self.bridge
                    && me.landed_on.is_some()
                    && self.me.as_ref().and_then(|m| m.landed_on) != me.landed_on
                {
                    self.bridge = false;
                    self.station_talk = None;
                    self.leave_planet();
                }
                self.ship_accepted = None;
                self.me = Some(me);
                if (self.me.as_ref())
                    .is_some_and(|m| m.dead.is_some() || m.landed_on.is_some() || m.docked.is_some())
                {
                    self.takeoff_forget();
                    if !self.inflight.contains(&Sent::Ready) {
                        self.station_resume();
                    }
                }
                crate::screens::shop::set_dom_look(self.me.as_ref());
                crate::screens::shop::set_repair_limit(self.me.as_ref());
                self.prison_exit_react();
                // Многодневный перелёт: сутки идут сами; все в сети в перелёте — ждут
                // явного конца хода.
                if self.in_flight() {
                    self.status = if self.all_in_flight() {
                        "Все в перелёте — Пробел: следующие сутки, A — прервать.".into()
                    } else {
                        "Перелёт: сутки идут сами. A — прервать.".into()
                    };
                } else if self.status.starts_with("Перелёт")
                    || self.status.starts_with("Все в перелёте")
                {
                    self.status = self.turn_hint();
                }
                // Стыковка за сутки — разговор после плёнки (раньше её видел только ответ на команду).
                self.docked_changed(was, now, true);
                if self.stay_film {
                    self.log_line("взлёт удержан скриптом — экран места после плёнки");
                    self.station_talk = None;
                    self.leave_planet();
                    self.talk_after_film = now.is_some();
                }
                // Экран системы открылся сразу в плёнку (взлёт, выход из гипера и дыры) — выбор музыки; просто новые
                // сутки в космосе дорожку не меняют.
                let spot = self.music_spot();
                let opened = self.music_at.day(spot);
                // «Разговор после хода» скрипта: пристыкован — разговор станции, на
                // обитаемой планете — правительство.
                let goto = self.me.as_ref().filter(|m| m.goto_gov > 0).map(|m| {
                    (
                        m.docked.is_some(),
                        m.landed_on.is_some() && m.planet.is_some(),
                    )
                });
                // Экран разговора откроется заново целиком — с выбором музыки. В космосе и на
                // необитаемой планете разговора нет — музыка как была.
                if matches!(goto, Some((true, _) | (_, true))) {
                    self.music_at.chosen = None;
                    self.music_seen.clear();
                }
                match goto {
                    Some((true, _)) if was == now => {
                        self.log_line("разговор после хода — станция");
                        // Уже на экране разговора — он открывается заново целиком. С другого экрана
                        // станции — на экран разговора, он просит разговор сам.
                        if !(self.planet_ui.as_mut())
                            .is_some_and(|u| u.talk_reopen() || u.station_after_turn())
                        {
                            self.send(Cmd::TalkOpen);
                        }
                    }
                    Some((false, true)) => {
                        self.log_line("разговор после хода — правительство");
                        self.goto_gov_open = true;
                    }
                    // Обычные сутки на том же месте: открытый разговор начинается сначала.
                    None if own_turn
                        && was == now
                        && !self.bridge
                        && (self.planet_ui.as_mut()).is_some_and(|u| u.talk_again()) =>
                    {
                        self.log_line("экран места после своих суток — заново");
                    }
                    _ => {}
                }
                self.preload(opened);
                self.build_fx();
                (self.fx.launches, self.fx.fresh) = (launches, fresh);
                self.restore_fx(remaining);
                self.gates_day(true);
                let talked = std::mem::take(&mut self.hail_broke);
                if film_begins(opened || talked, flying, own_turn) {
                    self.battle_music();
                }
                // Стоянка на границе суток: от конца прошлой плёнки до начала этой — в журнал.
                let edge = (self.flow.on && self.film_len > 0.0 && !self.party_paused())
                    .then(|| self.clock() - (self.play_from + self.film_len.round() as i64));
                self.play_from = self.clock();
                // Непрерывные ходы: плёнка растянута на срок суток; сервер узнаёт, что её взяли в показ (запас в одни
                // сутки: следующие он считает, пока идёт эта).
                self.shared_ms = match timing {
                    Some(t) if t.day == day => t.film_ms,
                    _ if self.flow.on && !self.party_paused()
                        && self.players.iter().filter(|p| p.online).count() > 1
                        && (self.flow.speed.max || self.flow.speed.ms < self.play_ms() * 8 / 5) => {
                            // До 20 мс на тик при самой медленной настройке.
                            let longest = self.play_ms() * 20 * u64::from(FRAMES - 1) / 2500;
                            self.cadence.observe(received,longest)
                        }
                    _ => 0,
                };
                let held_ms = (self.play_from - received).max(0) as u64;
                self.stretch = self.film_stretch(held_ms);
                self.film_len = self.film_natural_ms() * self.stretch;
                if self.flow.on {
                    let _ = self.cmd.send(ClientMsg::FilmDone { day });
                }
                self.day_paced = std::mem::take(&mut self.manual_day);
                self.timer_left = None;
                let me_ship = self.me.as_ref().map(|m| m.ship);
                let moves = self.film.as_ref().and_then(|f| {
                    let t = f.ships.iter().find(|t| Some(t.id) == me_ship)?;
                    let last = t
                        .keys
                        .windows(2)
                        .filter(|w| (w[1].x, w[1].y) != (w[0].x, w[0].y))
                        .map(|w| w[1].frame)
                        .max();
                    let a = (t.keys.first()?.angle, t.keys.last()?.angle);
                    Some((t.from, last, t.keys.len(), a))
                });
                let fs = self.film_speed;
                let [a0, a1] = self.activity;
                let since = self.ready_at.take().map_or(String::new(), |t| {
                    format!(", через {} мс после «готов»", self.play_from - t)
                });
                let mut stretched = if self.stretch > 1.0 {
                    format!(", растянута ×{:.2} на срок суток", self.stretch)
                } else {
                    String::new()
                };
                if let Some(ms) = edge {
                    stretched.push_str(&format!(", стоянка на границе {} мс", ms.max(0)));
                }
                let line = format!(
                    "плёнка: {}, активность {a0} → {a1}, тик {:.0} → {:.0} мс, длина {:.0} мс{since}{stretched}, свой \
                     корабль (с кадра, движется до кадра, ключей, курс в начале и в конце) {moves:?}",
                    if self.day_paced {
                        "сутки игрока"
                    } else {
                        "автопрокрутка"
                    },
                    mv_film::act_tick_ms(a0, fs),
                    mv_film::act_tick_ms(a1, fs),
                    mv_film::act_tick_at(a0, a1, fs, u32::from(FRAMES - 1)),
                );
                self.log_line(&line);
            }
            ServerMsg::Waiting {
                day,
                players,
                timer_left_ms,
                joining,
                turn_timer_ms,
                delta,
                ..
            } => {
                crate::screens::settings::party_seen(turn_timer_ms);
                self.day = day;
                // Разность (протокол 157): изменившиеся записи — поверх прошлого списка.
                if delta {
                    for p in players {
                        match self.players.iter_mut().find(|x| x.id == p.id) {
                            Some(x) => *x = p,
                            None => self.players.push(p),
                        }
                    }
                } else {
                    self.players = players;
                }
                self.timer_left = timer_left_ms.map(|ms| (ms, Instant::now()));
                self.joining = joining;
                self.ready_word(true);
                // До ответа на приказ это может быть список, отосланный до нажатия.
                if self.unready_at.is_none() && !self.inflight.iter().any(|s| matches!(s, Sent::Ready | Sent::Unready))
                    && let Some(me) = &self.me
                    && let Some(p) = self.players.iter().find(|p| p.id == me.player)
                {
                    self.ready_sent = p.ready;
                }
            }
            ServerMsg::CommandResult { ok, reason, reject } => {
                self.log_line(&format!("← ok {ok}, {reason:?}, {reject:?}"));
                if self.old_result(ok) {
                    return;
                }
                let sent = self.inflight.pop_front();
                self.ready_word(false);
                if !ok && matches!(sent, Some(Sent::JournalAdd | Sent::JournalDelete))
                    && let Some(ui) = self.planet_ui.as_mut()
                {
                    ui.journal_rejected(sent == Some(Sent::JournalAdd));
                }
                if !ok && sent == Some(Sent::WindowAnswer) {
                    self.hail_sent = false;
                }
                let (visit, change) = self.inflight_ship.pop_front().unwrap_or_default();
                if ok && change.is_some() {
                    self.ship_accepted = change;
                }
                if let Some(visit) = visit
                    && let Some(ui) = self.planet_ui.as_mut()
                {
                    ui.ship_result(visit, ok);
                }
                // Отказ: автосейва не будет. Взлёт под замком скрипта — уже записан.
                if !ok
                    && reject != Some(RejectCode::OrderLock)
                    && matches!(sent, Some(Sent::TakeOff | Sent::AutoSave))
                    && self.save_auto.is_some()
                {
                    self.preview_drop();
                }
                // Взлёт принят — сразу расчёт суток: «готов» за игрока.
                // Скан правой кнопкой корабля, который сканер не читает, — тоже без слов.
                // Взлёт при нулевой скорости или под замком скрипта — тоже. Условие чит-кода не
                // выполнено — код молчит.
                let quiet = matches!(sent, Some(Sent::Quiet(_) | Sent::Custom | Sent::Vote))
                    || matches!(
                        reject,
                        Some(
                            RejectCode::ScanRefused
                                | RejectCode::OrderLock
                                | RejectCode::CheatMiss
                                | RejectCode::WindowChanged
                                | RejectCode::TurnPassed
                        )
                    )
                    || (matches!(sent, Some(Sent::TakeOff)) && reject == Some(RejectCode::Speed0));
                match sent {
                    Some(Sent::Course(serial) | Sent::Quiet(Some(serial)))=>self.paths.accept(serial),
                    Some(Sent::Ready) if !ok=>{
                        self.ready_sent=false;
                        self.script_turns=0;
                        self.takeoff_forget();
                        self.station_resume();
                    },
                    Some(Sent::RobotTake) if !self.inflight.contains(&Sent::RobotTake) => {
                        self.robot_gov_pending = ok;
                        if !ok && self.robot_wait.is_none() {
                            self.robot_asked = None;
                        }
                    }
                    Some(Sent::Vote) if !ok => self.quest_gate.open(),
                    Some(Sent::Answer) if !ok => {
                        if let Some(ui) = self.planet_ui.as_mut() {
                            ui.talk_refused();
                        }
                    }
                    Some(Sent::Talk) if !ok => {
                        self.talk_star.refused();
                        // Окна не будет: звук за собой не держит (`Dialog` скрипта с тем же кораблём прозвучит).
                        self.talk_asked = None;
                    }
                    // Режим снят и до нового вида игрока; включил его снова код скрипта — скажет вид, он идёт следом.
                    Some(Sent::Custom) => {
                        if let Some(t) = self.me.as_mut().and_then(|m| m.custom_target.as_mut()) {
                            t.on = false;
                        }
                    }
                    Some(Sent::Goods(action)) if ok => {
                        if let Some(ui) = self.planet_ui.as_mut() {
                            ui.goods_accepted(action);
                        }
                    }
                    Some(Sent::Probe(id)) => {
                        if let Some(ui) = self.planet_ui.as_mut() {
                            ui.wild.probe_result(id, ok);
                        }
                    }
                    Some(Sent::Hand(id)) => {
                        if let Some(ui) = self.planet_ui.as_mut() {
                            ui.hand_result(id, ok);
                        }
                    }
                    Some(Sent::Repair { sound, .. }) if ok => {
                        // Починка предмета в месте ремонта.
                        if sound {
                            self.play_key("Sound.Repair");
                        }
                        if let Some(ui) = self.planet_ui.as_mut() {
                            ui.repaired();
                        }
                    }
                    Some(Sent::GovChoice) if !ok => {
                        if let Some(ui) = self.planet_ui.as_mut() {
                            ui.gov_reset();
                        }
                    }
                    Some(Sent::GovPayment) => {
                        if ok {
                            self.play_key("Sound.Sell");
                        }
                        if let Some(ui) = self.planet_ui.as_mut() {
                            ui.gov_payment_result(ok);
                        }
                    }
                    Some(Sent::StorageHull) if ok => {
                        if let Some(ui)=self.planet_ui.as_mut() {ui.after_buy_hull();}
                    }
                    Some(Sent::TakeOff) if ok => {
                        self.log_line("взлёт принят — готов");
                        self.send(Cmd::Ready(true));
                        self.follow = follow_takeoff(self.me.as_ref());
                    }
                    // Взлёт не принят — ангар как был.
                    Some(Sent::TakeOff) => {
                        self.takeoff_hold = None;
                        // Замок скрипта или нулевая скорость — кнопки ангара остаются недоступными.
                        if quiet && let Some(ui) = self.planet_ui.as_mut() {
                            ui.takeoff_refused();
                        }
                    }
                    Some(Sent::Use(kind)) if ok => self.item_used(kind),
                    Some(Sent::CheatHole) if ok => self.new_hole.reply(),
                    Some(Sent::Aim)
                        if reject == Some(RejectCode::OutOfRange)
                            && self.quest.is_none()
                            && let Some(ui) = self.planet_ui.as_mut() =>
                    {
                        ui.large_help("Help.ShotOutRange");
                    }
                    // Корабль, который целить нельзя: клиент узнал об этом только из отказа.
                    Some(Sent::Aim)
                        if reject == Some(RejectCode::TargetForbidden)
                            && self.quest.is_none()
                            && let Some(ui) = self.planet_ui.as_mut() =>
                    {
                        ui.large_help("Help.ShotCancel");
                    }
                    _ => {}
                }
                if !ok && !quiet {
                    let reason = reason.unwrap_or_default();
                    // На планете отказ виден окном экрана планеты: строку статуса там не показывают.
                    let landed = self.me.as_ref().is_some_and(|m| m.landed_on.is_some() || m.docked.is_some());
                    // На экране корабля в космосе и на станции — тоже: он закрывает строку статуса.
                    let ship = |ui: &&mut crate::screens::planet_ui::PlanetUi| {
                        landed || (reject.is_some() && ui.screen_name() == "Ship")
                    };
                    // Под экраном квеста окна не видно, а клавиши оно забирало бы.
                    let mut told = false;
                    if self.quest.is_none()
                        && let Some(ui) = self.planet_ui.as_mut().filter(ship)
                    {
                        if let Some(Sent::Repair { hand, .. }) = sent {
                            ui.repair_reply(&reason, reject, hand);
                        } else {
                            ui.refused(&reason, reject);
                        }
                        told = true;
                    }
                    // Отказ стыковки — строкой игры `Help.LandingCancel*`.
                    let key = match reject {
                        Some(RejectCode::LandingCancelScript) => Some("Help.LandingCancelScript"),
                        Some(RejectCode::LandingCancelPirate) => Some("Help.LandingCancelPirate"),
                        Some(RejectCode::LandingCancelWar) => Some("Help.LandingCancelWar"),
                        // Сканер.
                        Some(RejectCode::ScanImpossible) => Some("Help.ScanImpossible"),
                        Some(RejectCode::TalkImpossible) => Some("Help.TalkImpossible"),
                        Some(RejectCode::OutOfRange) if sent == Some(Sent::Talk) => Some("Help.TalkOutRange"),
                        Some(RejectCode::ScanOutRange) => Some("Help.ScanOutRange"),
                        Some(RejectCode::ScanPowerLow) => Some("Help.ScanPowerLow"),
                        // Прыжок при нулевой скорости.
                        Some(RejectCode::Speed0) => Some("Help.Speed0"),
                        _ => None,
                    };
                    let text = key.and_then(|k| self.planet_ui.as_ref()?.lang(k));
                    let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
                    let space = !told && self.screen == Screen::System && self.quest.is_none()
                        && !self.battle_shown() && !self.planet_active() && !self.space_ship && self.transit.is_none();
                    if let (Some(k), Some(ui)) = (key, self.planet_ui.as_mut()) {
                        // Нулевая скорость — окно с кнопкой, а не крупная подсказка: три строки в неё
                        // и не помещались.
                        if reject != Some(RejectCode::Speed0) {
                            if space { ui.large_help(k); }
                        } else if self.quest.is_none() && !landed && ui.screen_name() != "Ship" {
                            ui.error_notice(size, k);
                        }
                    }
                    // Прочие причины — своими словами: строки статуса в космосе нет. Под картой
                    // галактики подсказки не видно, она вспыхнула бы потом; там у отказа своё окно.
                    if space
                        && key.is_none()
                        && let Some(t) = reject.and_then(refusal_text)
                        && let Some(ui) = self.planet_ui.as_mut()
                    {
                        ui.large_message(t.to_string());
                    }
                    self.status = text.unwrap_or_else(|| format!("Отказ: {reason}"));
                }
            }
            ServerMsg::Cheated {
                code,
                total,
                window,
                lines,
            } => self.cheated(code, total, window, lines),
            ServerMsg::StarNow { star, film } => self.star_now_msg(star, film),
            ServerMsg::DroneReleased { star, ship, track } => {
                self.star_now_drone(star, &ship, &track);
                // Если наблюдатель смотрит повтор, обновляем только живую систему.
                let (film, view) = match self.replay.as_mut() {
                    Some(r) => (&mut r.live.0, &mut r.live.1),
                    None => (&mut self.film, &mut self.star),
                };
                if let (Some(f), Some(v)) = (film, view)
                    && f.star == star && v.id == star
                {
                    v.ships.retain(|s| s.id != ship.id);
                    f.ships.retain(|s| s.id != track.id);
                    v.ships.push(*ship);
                    f.ships.push(track);
                    if self.replay.is_none() {
                        // В сцене хранятся и спрайт, и маска для попадания мышью.
                        self.build_scene();
                    }
                }
            }
            ServerMsg::Wallet { money, debt } => {
                if let Some(me) = self.me.as_mut() {
                    me.money = money;
                    me.debt = debt;
                }
            }
            ServerMsg::ArcadeShipClosed { battle } => {
                if self.arcade_ship && self.arcade.as_ref().and_then(|v| v.net_battle()) == Some(battle) {
                    self.arcade_ship_closed();
                }
            }
            ServerMsg::PartyMods(_) => {}
            // Ответ на выход слушает прощание (`leaving`): этой игры уже нет.
            ServerMsg::Leaving { .. } => {}
            ServerMsg::Me(me) => {
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.wild.probe_snapshot();
                }
                let was = self.me.as_ref().and_then(|m| m.docked);
                let now = me.docked;
                if let Some(v) = &mut self.arcade {
                    v.set_scanner(&me.artifacts);
                    v.set_hull(&me);
                }
                self.ship_accepted = None;
                self.me = Some(*me);
                crate::screens::shop::set_dom_look(self.me.as_ref());
                crate::screens::shop::set_repair_limit(self.me.as_ref());
                self.prison_exit_react();
                self.docked_changed(was, now, false);
            }
            ServerMsg::Error(e) => self.status = format!("Сервер: {e}"),
            ServerMsg::EntryWait(text) => {
                self.log_line(&format!("вход отложен: {text}"));
                self.status.clone_from(&text);
                self.entry_wait = Some(text);
            }
            // Чат выключен или игрок в партии один — предупреждение всё равно на экране.
            ServerMsg::CloseSoon { minutes: 0 } => self.close_soon = None,
            ServerMsg::CloseSoon { minutes } => {
                self.log_line(&format!("партия закроется через {minutes} мин: никто не играет"));
                self.close_soon = Some(format!(
                    "Никто не играет: через {minutes} мин партия сохранится и закроется. Двиньте мышью, чтобы остаться."
                ));
            }
            // Никто не играл: сохранение заберёт выход, как по кнопке.
            ServerMsg::PartyClosed { minutes } => {
                let why = match minutes {
                    0 => "сервер останавливается".to_string(),
                    n => format!("{n} мин никто не играл"),
                };
                self.log_line(&format!("партия закрыта сервером: {why}"));
                self.closed = Some(closed_text(minutes));
                self.exit_to_menu = true;
            }
            // Выдача поиска инфоцентра.
            ServerMsg::SearchResult { outcome, entries } => {
                self.log_line(&format!(
                    "← поиск: исход {outcome}, записей {}",
                    entries.len()
                ));
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.search_result(outcome, entries);
                }
            }
            // Бой аркады партии: экран боя у всех, такты — от сервера.
            ServerMsg::TransitMap(map) => {
                // Камера боя ещё отъезжает: карта откроется, когда она дойдёт.
                if map.is_some() && self.arcade.as_ref().is_some_and(|v| v.departing()) {
                    self.transit_next = map;
                } else {
                    self.transit_open(map);
                }
            }
            ServerMsg::TransitStep(state) => {
                if let Some(m) = &mut self.transit_next
                    && m.state.trip == state.trip
                {
                    m.state = state;
                } else if let Some(v) = &mut self.transit
                    && v.map.state.trip == state.trip
                {
                    v.set_state(state);
                }
            }
            ServerMsg::TransitPanel(panel) => {
                if let Some(m) = &mut self.transit_next
                    && m.state.trip == panel.trip
                {
                    m.panel = Some(*panel);
                } else if let Some(v) = &mut self.transit
                    && v.map.state.trip == panel.trip
                {
                    v.set_panel(*panel);
                }
            }
            ServerMsg::ArcadeStart(s) => self.arcade_start(*s),
            ServerMsg::RobotQueued(owner) => {
                self.robot_wait = owner;
                self.robot_asked = owner.map(|_| Instant::now());
            }
            ServerMsg::ArcadeTick {
                battle,
                tick,
                inputs,
                hash,
            } => {
                if let Some(v) = self.arcade.as_mut()
                    && v.net_battle() == Some(battle)
                {
                    v.net_tick(tick, &inputs, hash);
                }
            }
            ServerMsg::ArcadeDrop {
                battle,
                tick,
                player,
                item,
            } => {
                if let Some(v) = self.arcade.as_mut()
                    && v.net_battle() == Some(battle)
                {
                    v.net_drop(tick, player, *item);
                }
            }
            // Планетарный бой кампании: ведёт владелец, прочие ждут.
            ServerMsg::RobotStart(s) => self.robot_start(s),
            ServerMsg::RobotEnd(e) => self.robot_end(e),
            // Предсказанные пути.
            ServerMsg::ShipPath(p) => self.path_reply(*p, 0),
            // Журнал `F1` (протокол 44): экрана `ML.Journal` ещё нет — только строка журнала клиента.
            // Сканер: экран `ML.Scaner` — между сутками, на виде системы; звук
            // `Sound.Scan`.
            ServerMsg::Scan(v) => {
                // Из ангара планеты или станции: вместо него, вид системы ни при чём.
                if self.me.as_ref().is_some_and(|m| m.landed_on.is_some() || m.docked.is_some()) {
                    let ship = v.ship;
                    self.log_line(&format!("скан в ангаре: {}", v.name));
                    if self.planet_active()
                        && (self.planet_ui.as_mut()).is_some_and(|ui| ui.open_scan_over(*v))
                    {
                        self.play_key("Sound.Scan");
                    } else {
                        self.send(Cmd::ScanClose { ship });
                        // 25 ангара мир уже разослал, а он на экране.
                        if self.planet_ui.as_ref().is_some_and(|ui| ui.screen_name() == "Hangar") {
                            self.send(Cmd::Form {
                                form: mv_proto::form::HANGAR,
                                open: true,
                            });
                        }
                    }
                    return;
                }
                // 25 экрана системы мир уже разослал — перед 16 `OnScan`.
                self.forms_open[0] = false;
                self.log_line(&format!(
                    "скан: {} — снаряжения {}, артефактов {}",
                    v.name,
                    v.gear.len(),
                    v.artifacts.len()
                ));
                if !self.film_locks() && self.screen == Screen::System {
                    self.play_key("Sound.Scan");
                    if let Some(ui) = self.planet_ui.as_mut() {
                        ui.close();
                    }
                    self.space_ship = false;
                    self.scan = Some(v);
                    self.scan_new = true;
                } else {
                    self.send(Cmd::ScanClose { ship: v.ship });
                }
            }
            // Рейтинг рейнджеров (протокол 47).
            ServerMsg::Rating(v) => {
                self.log_line(&format!(
                    "рейтинг: рейнджеров {}, выдающиеся {:?}",
                    v.rows.len(),
                    v.outstanding
                ));
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.rating_set(*v);
                }
            }
            ServerMsg::Journal(j) => {
                self.log_line(&format!(
                    "журнал: записей {}, новостей в ленте {}",
                    j.records.len(),
                    j.news.len()
                ));
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.journal_set(*j);
                }
            }
            ServerMsg::JournalPart { add, delete, len } => {
                let ui = self.planet_ui.as_mut();
                if ui.is_some_and(|ui| !ui.journal_part(add, delete, len as usize)) {
                    self.send(Cmd::JournalOpen);
                }
            }
            ServerMsg::AsteroidPath(a) => self.asteroid_reply(*a),
            // Куски сохранения собирает сеть клиента ([`crate::net`]) — сюда доходит целое.
            ServerMsg::SavePart { .. } | ServerMsg::JournalChunk { .. } => {}
            ServerMsg::FilmHistory(films) => self.hist_before(films),
            ServerMsg::BugSave { gz, error } => {
                self.log_line(&format!(
                    "отчёт об ошибке: сохранение {} КБ{}",
                    gz.len() / 1024,
                    error.as_deref().map(|e| format!(" ({e})")).unwrap_or_default()
                ));
                self.bug.set_save(gz, error);
            }
            ServerMsg::Chat(l) => {
                let line = self.chat_line(l);
                self.log_line(&format!("чат: {}: {}", line.name, line.text));
                self.chat.push(line);
            }
            ServerMsg::ChatLog { on, lines } => {
                crate::screens::settings::party_seen_chat(on);
                self.log_line(&format!(
                    "чат: {}",
                    if on {
                        "включён"
                    } else {
                        "выключен хостом"
                    }
                ));
                let lines = lines.into_iter().map(|l| self.chat_line(l)).collect();
                self.chat.set_log(on, lines);
                if let Some(text) = self.entry_note.take() {
                    self.entry_note_show(on, text);
                }
            }
            ServerMsg::Pong { t, rows } => {
                if self.child_menu_fence == Some(t) {
                    self.child_menu_fence = None;
                    let overridden = self.planet_ui.as_ref().is_some_and(|u| u.system_reenter);
                    let busy = self.planet_ui.as_ref().is_some_and(|u| u.script_busy());
                    if overridden {
                        self.child_menu = None;
                    } else if !busy && let Some(m) = self.child_menu.take() {
                        self.game_menu_out(Some(m));
                    }
                }
                let now = self.anim_start.elapsed().as_millis() as u64;
                self.ping_rtt = Some(now.saturating_sub(t).min(u32::MAX as u64) as u32);
                self.pong_at = Some(now);
                self.pings = rows;
            }
            ServerMsg::ArcadeWon {
                battle,
                leader,
                rewards,
            } => {
                let name = self.player_name(leader);
                let mine = self.me.as_ref().is_some_and(|m| m.player == leader);
                self.log_line(&format!(
                    "бой аркады №{battle}: враги разбиты, заканчивает {name}, награды {rewards:?}"
                ));
                if let Some(v) = self.arcade.as_mut()
                    && v.net_battle() == Some(battle)
                {
                    v.net_won(leader, &name, rewards);
                    if mine && self.autoplay.is_some() {
                        v.net_leave();
                    }
                }
            }
            ServerMsg::StarItems { star, items } => {
                if let Some((s, _)) = self.star_now.as_mut().filter(|(s, _)| s.id == star) {
                    s.items = items.clone();
                }
                self.items_now = Some((star, items));
                self.items_now_tick();
            }
            ServerMsg::Holes { star, holes } => {
                if let Some((s, _)) = self.star_now.as_mut().filter(|(s, _)| s.id == star) {
                    s.holes = holes.clone();
                }
                self.holes_changed(star, holes)
            }
            ServerMsg::ArcadeLoot { battle, icons } => {
                if let Some(v) = self.arcade.as_mut()
                    && v.net_battle() == Some(battle)
                {
                    v.net_loot(icons);
                }
            }
            ServerMsg::ArcadeEnd(e) => {
                self.log_line(&format!(
                    "бой аркады №{}: итог — {}, игрок {}, корпус {}, тактов {}",
                    e.battle,
                    if e.win {
                        "победа"
                    } else if e.exit {
                        "выход через зону"
                    } else {
                        "без победы"
                    },
                    if e.alive { "жив" } else { "погиб" },
                    e.hull_hp,
                    e.ticks
                ));
                if let Some(v) = self.arcade.as_mut()
                    && v.net_battle() == Some(e.battle)
                {
                    v.net_end(e);
                }
            }
            // Итог сохранения партии (протокол 32).
            // Гость: файл — у хоста, в своей папке ему делать нечего; сказать окном, где сохранение.
            ServerMsg::Saved { file, error } if self.guest && file != "AutoSave" => {
                self.requested_save = None;
                self.preview_drop();
                let text = match error {
                    None => format!(
                        "Партия сохранена у хоста: «{file}».\nЗагружает её хост («Загрузить»), остальные входят «ВОЙТИ» \
                         под теми же именами."
                    ),
                    Some(e) => format!("Сохранение не удалось: {e}"),
                };
                self.log_line(&format!("← {text}"));
                let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.notice(size, &text);
                }
            }
            ServerMsg::Achievement { key, op } => {
                let op = match op {
                    mv_proto::AchOp::Once => crate::screens::achievements::Op::Once,
                    mv_proto::AchOp::Add(n) => crate::screens::achievements::Op::Add(n),
                    mv_proto::AchOp::Max(v) => crate::screens::achievements::Op::Max(v),
                };
                let got = crate::screens::achievements::profile_apply(&key, op);
                self.log_line(&format!(
                    "← достижение {key} {op:?}{}",
                    if got.is_empty() { "" } else { ": получено" }
                ));
                self.achieved(&got);
            }
            // Клиентская функция скрипта (протокол 128): ответ сразу, по своим экранам.
            ServerMsg::ScriptAsk {
                id,
                ask: mv_proto::ScriptAsk::Ui { func, args },
            } => {
                if let Some(out) =
                    crate::mod_util::query(&func, &args, self.mods.shift && self.mods.ctrl)
                {
                    // Содержимое буфера и параметры в журнал клиента не попадают.
                    self.send_script_answer(id, mv_proto::ScriptAnswer::Text(out));
                    return;
                }
                let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
                let out = match func.as_str() {
                    "StartMusic" | "MusicControls" => self.audio.script_music(&func,&args, |cat| {
                        self.planet_ui.as_ref().map(|ui| ui.music_of(cat)).unwrap_or_default()
                    }),
                    "StarMapCurPosX" => (self.camera.x as i32).to_string(),
                    "StarMapCurPosY" => (self.camera.y as i32).to_string(),
                    _ => {
                        let space_view = self.space_view();
                        self.planet_ui
                            .as_mut()
                            .map(|ui| {
                                ui.space_view = space_view;
                                ui.script_ui_query(size, &func, &args)
                            })
                            .unwrap_or_default()
                    }
                };
                // Скрипт открыл карту галактики; в гипере её нет — сразу закрыта.
                if let Some(mode) = (self.planet_ui.as_mut()).and_then(|ui| ui.take_galaxy_ask()) {
                    if self.galaxy_shown() {
                        self.hole_pick = mode == 3;
                        self.show_map();
                    } else {
                        self.close_map();
                    }
                }
                // `RunChildForm` / `OpenCustomForm` открыли экран — ответ при его закрытии.
                let child = self.planet_ui.as_mut().and_then(|ui| ui.take_child_open());
                if let Some(c) = child {
                    self.log_line(&format!(
                        "← функция скрипта {func}{args:?} — ждёт закрытия {}",
                        c.name
                    ));
                    if let Some(ui) = self.planet_ui.as_mut() {
                        ui.child_wait(id, c);
                    }
                } else {
                    self.log_line(&format!("← функция скрипта {func}{args:?} → {out:?}"));
                    self.send_script_answer(id, mv_proto::ScriptAnswer::Text(out));
                    if func == "ButtonClick" {
                        self.script_clicked();
                    }
                }
            }
            ServerMsg::ScriptUi { ev } => self.script_ui_event(ev),
            ServerMsg::UiOverrides { ui } => {
                self.log_line(&format!(
                    "← переопределения окон скриптов: состояний {}, положений {}",
                    ui.state.len(),
                    ui.pos.len()
                ));
                if let Some(u) = self.planet_ui.as_mut() {
                    u.ui_over = ui;
                }
            }
            // Своё окно мода (протокол 139): экран формы поверх, отличия — на него.
            ServerMsg::ScriptAsk {
                id,
                ask: mv_proto::ScriptAsk::Form { name, state },
            } => {
                self.log_line(&format!(
                    "← своё окно {name} ({id}): отличий {}",
                    state.nodes.len()
                ));
                let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
                match self.planet_ui.as_mut() {
                    Some(ui) => ui.own_ask(size, id, &name, &state),
                    None => self.send_script_answer(id, mv_proto::ScriptAnswer::Cancel),
                }
            }
            ServerMsg::ScriptAsk { id, ask } => {
                self.log_line(&format!("← окно скрипта {id}: {ask:?}"));
                let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.script_ask(size, id, ask);
                } else {
                    // Экранов нет (нет данных игры) — ответ по умолчанию, чтобы ход не стоял.
                    self.send_script_answer(id, mv_proto::ScriptAnswer::Cancel);
                }
            }
            ServerMsg::ScriptAskDone { id } => {
                self.script_asks.remove(&id);
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.script_ask_done(id);
                }
            }
            ServerMsg::ScriptBox { text } => {
                self.log_line(&format!("← окно скрипта: {text}"));
                let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.notice(size, &text);
                }
            }
            ServerMsg::Saved { file, error } => {
                self.auto_came &= file != "AutoSave";
                if file == "AutoSave" && self.own_preview() {
                    self.log_line("← автосейв во время своей записи");
                    return;
                }
                let manual = file != "AutoSave"
                    && self.requested_save.take().is_some_and(|(_, show)| show);
                // Файл обогнал ответ и не записался — об этом уже сказано.
                if error.is_none() && self.failed_copy.as_ref() == Some(&file) {
                    self.failed_copy = None;
                    self.preview_drop();
                    return;
                }
                // Партия хаба: в своей папке запись может лежать под другим именем.
                let hub = self.hub_party() && !matches!(file.as_str(), "AutoSave" | "TurnSave");
                let file = if !hub {
                    file
                } else if error.is_some() {
                    crate::hub_saves::room().refused();
                    file
                } else {
                    crate::screens::save_load::save_dir()
                        .and_then(|dir| crate::hub_saves::room().local(&file, &dir))
                        .unwrap_or(file)
                };
                if file == "AutoSave" && error.is_none() {
                    // Гость: файл — у хоста, превью без файла дало бы недоступную строку списка.
                    if self.guest {
                        if self.save_auto.is_some() {
                            self.preview_drop();
                        }
                        return;
                    }
                    let own = self.save_auto.is_none() && (self.save_wait || self.saved_stem.is_some());
                    match auto_shot(own, self.save_auto, self.day) {
                        AutoShot::Taken => {}
                        AutoShot::Now => self.preview_wait(None),
                        AutoShot::Busy => {
                            self.log_line("← автосейв во время своей записи");
                            return;
                        }
                    }
                }
                if std::mem::take(&mut self.save_wait) {
                    self.save_auto = None;
                    if error.is_none() {
                        self.saved_stem = Some(file.clone());
                        self.write_preview();
                    } else {
                        self.preview_drop();
                    }
                }
                if file == "AutoSave" && error.is_none() {
                    self.log_line("← автосейв: превью");
                    return;
                }
                let manual = manual || (error.is_some() && file != "AutoSave" && file != "TurnSave");
                // Файл ещё идёт: «сохранена» — когда он здесь.
                if hub && error.is_none() && self.came.as_ref() != Some(&file) {
                    self.status = format!("Сохранение «{file}» идёт с сервера…");
                    let line = self.status.clone();
                    self.log_line(&format!("← {line}"));
                    self.came_wait = Some((file, manual));
                    return;
                }
                self.status = match error {
                    None => format!("Игра сохранена: {file}"),
                    Some(e) => format!("Сохранение не удалось: {e}"),
                };
                let line = self.status.clone();
                self.log_line(&format!("← {line}"));
                if manual && let Some(ui) = self.planet_ui.as_mut() {
                    ui.notice((self.frame_px.0 as i32, self.frame_px.1 as i32), &line);
                }
            }
            // Экран текстового квеста (протокол 27): у всех в сети при каждой смене; `closed` — квест кончился.
            ServerMsg::Quest(q) => {
                self.log_line(&format!(
                    "квест {} «{}»: ответов {}, исход {:?}, закрыт {}",
                    q.number,
                    q.name,
                    q.answers.len(),
                    q.outcome,
                    q.closed
                ));
                // Участие в квесте: не участник — в основной игре, окна нет.
                let me = self.me.as_ref().map(|m| m.player);
                if !q.closed && !q.voters.is_empty() && !me.is_some_and(|m| q.voters.contains(&m)) {
                    if self.quest.is_some() {
                        self.quest_music_end();
                        self.party_board.quest(false);
                        self.quest = None;
                    }
                    return;
                }
                self.quest_gate.open();
                self.quest_sound(&q);
                self.party_board.quest(!q.closed);
                self.quest = (!q.closed).then_some(*q);
            }
            // Оклик ИИ (протокол 25): по одному, самый ранний; ответ — `Cmd::HailAnswer`, следующий придёт сам.
            ServerMsg::Hail(h) => {
                self.log_line(&format!(
                    "оклик от {} ({}): вид {}, ответов {}",
                    h.from,
                    h.name.replace('\n', " "),
                    h.kind,
                    h.answers.len()
                ));
                // Экран товаров «космос» (протокол 31): окно без товаров — торговля кончилась, экран закрыть.
                if h.trade.is_some() {
                    self.trade_dirty = true;
                } else if let Some(ui) = self.planet_ui.as_mut().filter(|u| u.is_ship_trade()) {
                    ui.close();
                    ui.hail_return();
                }
                let answers: Vec<String> = h.answers.iter().map(|a| a.text.clone()).collect();
                let text: String = h.text.chars().take(160).collect();
                self.log_line(&format!("  текст: {text}"));
                if let Some(t) = &h.trade {
                    let goods: Vec<String> = t
                        .goods
                        .iter()
                        .map(|g| {
                            format!(
                                "{}/{}/{}/{}/{}",
                                g.count, g.buy, g.sell, g.max_buy, g.max_sell
                            )
                        })
                        .collect();
                    let hold: Vec<u32> = self
                        .me
                        .as_ref()
                        .map(|m| m.cargo.iter().map(|c| c.count).collect())
                        .unwrap_or_default();
                    self.log_line(&format!(
                        "  товары (есть/купить/продать/пред.куп/пред.прод): {} | место {} деньги {} | трюм игрока {hold:?}",
                        goods.join(" "),
                        t.space,
                        t.money
                    ));
                }
                self.log_line(&format!("  ответы: {}", answers.join(" | ")));
                // Звук ответа — только с новым окном, не с повтором прежнего.
                // Экран после своего ответа — новый, даже слово в слово прежний.
                let next = std::mem::take(&mut self.hail_sent) || self.hail.as_ref() != Some(&*h);
                if let Some(s) = h.sound.as_deref()
                    && next
                {
                    self.audio.play(s);
                }
                // Ремонт корпуса кораблём поддержки — число «+р» после разговора, тоже с новым окном.
                if let Some(r) = h.repair.filter(|&r| r > 0)
                    && next
                {
                    self.repair_wait.push(r);
                }
                if next && let Some(ui) = self.planet_ui.as_mut() {
                    ui.hail_next();
                }
                // Новый собеседник — три кольца на его месте.
                let fresh = self.hail.as_ref().map(|o| o.from) != Some(h.from);
                if fresh {
                    eprintln!(
                        "оклик: корабль {} «{}», портрет {}",
                        h.from,
                        h.name.replace('\n', " "),
                        h.captain
                    );
                }
                let from = h.from;
                // Разговор по щелчку (вид 4) расчёт не прерывает.
                self.hail_broke |= fresh && h.kind != 4;
                self.hail = Some(*h);
                self.exchange_sync();
                if fresh {
                    // Оклик ИИ (не разговор по щелчку игрока) — звук `Sound.Talk` с появлением окна.
                    let me = self.me.as_ref().map(|m| m.ship);
                    let asked = self.talk_asked.take();
                    let sound = talk_sound(asked, from, me, self.arcade.is_some());
                    if self.hail_in_battle() || (self.film_locks() && self.arcade.is_none() && self.replay.is_none()) {
                        self.hail_after_film = Some(from);
                        self.hail_sound_due = sound;
                    } else {
                        self.hail_rings(from);
                        if sound {
                            self.play_key("Sound.Talk");
                        }
                    }
                }
                // Автоигра не ждёт таймера хода: сразу «нет».
                if self.autoplay.is_some() && !self.hail_in_battle() {
                    self.hail_answer(None);
                }
            }
            // Конец разговора с кораблём по щелчку (протокол 29): окно закрыть.
            ServerMsg::HailClose => {
                self.log_line("← разговор закрыт");
                self.hail = None;
                self.hail_sent = false;
                self.exchange_sync();
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.hail_end();
                }
                if self.talk_star.closed()
                    && let Some(ui) = self.planet_ui.as_mut()
                {
                    ui.large_help("Help.TalkImpossible");
                }
                self.hail_after_film = None;
                // Числа ремонта — на карту системы, когда разговор закрыт.
                let now = self.clock();
                for r in std::mem::take(&mut self.repair_wait) {
                    self.repair_numbers.push((r, now));
                }
                if let Some(ui) = self.planet_ui.as_mut().filter(|u| u.is_ship_trade()) {
                    ui.close();
                }
            }
            // Обмен состоялся: при прерванном окно закрывается так же, но молча.
            ServerMsg::ExchangeDone => {
                self.log_line("← обмен состоялся");
                self.play_key("Sound.Buy");
            }
            // Бой арены и комната квеста (протокол 143) идут на своих серверах «только аркада» и «только квест», в
            // партии их нет.
            ServerMsg::ArenaLobby(_)
            | ServerMsg::ArenaStart(_)
            | ServerMsg::ArenaEnd(_)
            | ServerMsg::TqRoom(_)
            | ServerMsg::TqResult { .. }
            // Хаб: этапы, вход в комнату и сохранения разбирает сессия (`main.rs`, `Session::poll`).
            | ServerMsg::HubRooms(_)
            | ServerMsg::HubPeople(_)
            | ServerMsg::HubYou { .. }
            | ServerMsg::PasswordNeeded { .. }
            | ServerMsg::HubStage(_)
            | ServerMsg::HubUpload
            | ServerMsg::HubEnter { .. }
            | ServerMsg::SaveFile { .. }
            // Моды с сервера идут отдельным подключением (`modsync`), не партии.
            | ServerMsg::HubModList(_)
            | ServerMsg::HubModData { .. }
            | ServerMsg::UpdateManifest { .. }
            | ServerMsg::UpdateData { .. }
            | ServerMsg::BugAccepted { .. }
            // Объявление сервера забирает сеть ([`crate::screens::announce::Link`]).
            | ServerMsg::Announce { .. } => {}
            // Участие по желанию: предложение войти — кнопки на табло; `open: false` — снять.
            ServerMsg::News(n) => {
                self.log_line(&format!("лента инфоцентра вне планеты: новостей {}", n.len()));
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.set_space_news(n);
                }
            }
            // Куплена карта сектора: карта галактики сразу, не дожидаясь суток.
            ServerMsg::StarMap {
                stars,
                constellations,
            } => {
                self.log_line(&format!(
                    "карта галактики: открыто созвездий {} из {}",
                    constellations.iter().filter(|c| c.visible).count(),
                    constellations.len()
                ));
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.galaxy_stars_changed();
                }
                self.stars = stars;
                self.constellations = constellations;
            }
            ServerMsg::JoinOffer(o) => {
                self.log_line(&format!(
                    "предложение войти №{}: {:?} у {}, идёт {}, открыто {}",
                    o.id, o.activity, o.owner_name, o.running, o.open
                ));
                update_join_offers(&mut self.join_offers, o);
            }
            // Ход партии сменился: режим, скорость, пауза, хозяин.
            ServerMsg::Flow(f) => {
                self.set_flow(f);
            }
            // Разговор с правительством (протокол 14): ответ — экрану правительства.
            ServerMsg::Gov(v) => {
                // При смене карты приходит новое предложение или отказ вместо заявки.
                if std::mem::take(&mut self.robot_gov_pending)
                    && v.reply.is_some() && self.robot_wait.is_none()
                    && !self.inflight.contains(&Sent::RobotTake)
                {
                    self.robot_asked = None;
                }
                let stars = self.stars.iter().map(|s| (s.id, s.name.clone())).collect();
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.gov_reply(&v, &self.name, stars);
                }
            }
            ServerMsg::GovMap(map) => {
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.gov_map(map);
                }
            }
            // Разговор скрипта в правительстве: реплика — поверх экрана
            // правительства, переход — экран планеты.
            ServerMsg::Talk(v) if v.station == 0 && v.kind == "Planet" => {
                self.log_line(&format!(
                    "разговор скрипта в правительстве: ответов {}, выход {:?}, текст {} знаков",
                    v.answers.len(),
                    v.exit,
                    v.text.chars().count()
                ));
                // Ответ «взлёт»: приказ взлёта мир уже отдал — экран планеты закрыть и
                // «готов» за игрока, как у разговора станции. Раньше клиент открывал экран планеты, а на главной
                // пиратской и при «войне» тот перенаправлялся в правительство — игрок оставался в зале.
                if v.exit.as_deref() == Some("takeoff") {
                    self.log_line("взлёт из разговора в правительстве — готов");
                    self.leave_planet();
                    self.send(Cmd::Ready(true));
                } else if !self.planet_ui.as_mut().is_none_or(|u| u.gov_script(&v)) {
                    self.status = format!(
                        "Переход «{}» пока недоступен.",
                        v.exit.as_deref().unwrap_or_default()
                    );
                }
            }
            // Мостик флагмана (протокол 127).
            ServerMsg::Talk(v) if v.kind == "Bridge" => {
                self.log_line(&format!(
                    "мостик: ответов {}, выход {:?}",
                    v.answers.len(),
                    v.exit
                ));
                self.bridge_talk(*v);
            }
            // Разговор на станции (протокол 19): реплика — экрану `ML.RuinsTalk`; конец разговора переходом — раздел
            // станции (ангар, рынок, магазин), прочее — экран закрыть (взлёт сервер уже сделал).
            ServerMsg::Talk(v) => {
                // Станция ответила своим разговором — мостика на экране нет.
                self.bridge = false;
                self.log_line(&format!(
                    "разговор станции {}: ответов {}, выход {:?}, текст {} знаков",
                    v.station,
                    v.answers.len(),
                    v.exit,
                    v.text.chars().count()
                ));
                // Звук ответа.
                if let Some(s) = v.sound.as_deref() {
                    self.audio.play(s);
                }
                // Перелёт с базой: «поехали» — ролик и полоса перелёта; разговор остаётся под экраном.
                if v.exit.as_deref() == Some("hyperjump") {
                    self.log_line(&format!("перелёт с базой: ролик {:?}", v.video));
                    self.wb_film = Some(v.video.clone().unwrap_or_default());
                } else if v.exit.as_deref() == Some("face") {
                    // Экран выбора лица — поверх разговора, разговор остаётся; не
                    // собралась форма — отказ.
                    let money = self.me.as_ref().map_or(0, |m| i64::from(m.money));
                    let shown = self
                        .planet_ui
                        .as_mut()
                        .is_some_and(|u| u.face_open(&v.nation_prices, money));
                    if !shown {
                        self.send(Cmd::ChangeNation { pick: None });
                    }
                } else if v.exit.as_deref() == Some("restart") {
                    // «Перезапуск»: экран разговора
                    // закрывается и открывается снова — разговор заново; ролик заявки сервер даёт в `MeView.video`.
                    self.log_line("разговор станции: перезапуск");
                    self.send(Cmd::TalkOpen);
                } else if let Some(exit) = v.exit.as_deref() {
                    // Переход в раздел станции (ангар) — экран раздела; взлёт и прочее — экран закрыть.
                    let shown = exit != "takeoff"
                        && self
                            .planet_ui
                            .as_mut()
                            .is_some_and(|u| u.station_exit(exit));
                    if !shown {
                        if exit != "takeoff" {
                            self.status = format!("Раздел станции «{exit}» пока недоступен.");
                        }
                        // Приказ уже отдан. Станция остаётся на экране до настоящего отстыковывания.
                        if exit == "takeoff"
                            && self.panels
                            && self.planet_ui.as_ref().is_some_and(|ui| {
                                TakeoffRequest::StationAnswer.hold(ui.screen_name())
                            })
                        {
                            let talk = self.station_talk.get_or_insert_with(|| (*v).clone());
                            talk.exit = Some("takeoff".into());
                            for answer in &mut talk.answers {
                                answer.blocked = true;
                            }
                            if let Some(ui) = &mut self.planet_ui {
                                ui.station_talk(talk);
                            }
                            self.takeoff_req = Some(TakeoffRequest::StationAnswer);
                        } else {
                            self.station_talk = None;
                            self.leave_planet();
                            if exit == "takeoff" {
                                self.send(Cmd::Ready(true));
                            }
                        }
                    }
                } else {
                    let name = self
                        .star
                        .as_ref()
                        .and_then(|s| s.ships.iter().find(|x| x.id == v.station))
                        .map(|x| x.name.clone())
                        .unwrap_or_default();
                    if let Some(ui) = self.planet_ui.as_mut() {
                        ui.face_close();
                        ui.station_name(&name);
                        ui.station_talk(&v);
                    }
                    self.station_talk = Some(*v);
                }
            }
        }
    }

    // ---------- ресурсы ----------

    /// Картинка, если уже загружена; иначе — заказ загрузчику (рисуется со следующих кадров).
    fn image(&mut self, _gfx: &mut Gfx, key: &str, paths: Vec<String>) -> Option<TexId> {
        if ArtVisits::local(key) {
            self.art_visits.touch(key);
        }
        if let Some(t) = self.tex.get(key) {
            return *t;
        }
        self.want(key, paths);
        None
    }

    fn want(&mut self, key: &str, paths: Vec<String>) {
        if ArtVisits::local(key) {
            self.art_visits.touch(key);
        }
        if !self.tex.contains_key(key) && self.pending.insert(key.to_string()) {
            self.requests += 1;
            self.loader.request(key.to_string(), paths);
        }
    }

    /// Музыка и звуки экрана текстового квеста при новом его виде `q` (прежний ещё в `self.quest`):
    /// открылся (или прохождение сменилось) — категория `Quest`; событие с музыкой — одна дорожка его категории, потом снова `Quest`; закрылся —
    /// звучащая доигрывает, дальше — музыка места. «Музыка на планетах» выключена — тишина.
    fn quest_sound(&self, q: &mv_proto::QuestScreen) {
        let Some(ui) = self.planet_ui.as_ref() else {
            return;
        };
        if q.closed {
            if self.quest.is_some() {
                self.quest_music_end();
            }
            return;
        }
        let music = crate::screens::settings::live().music_planet;
        let last = self.quest.as_ref().map(|o| (o.run, o.cue));
        let (open, event) = crate::audio::quest_step(last, q);
        if open {
            self.audio.all(ui.music_of("All"));
            if music {
                self.audio.menu(ui.music_of("Quest"));
                self.audio.mood(crate::audio::Mood::Menu);
            } else {
                self.audio.mood(crate::audio::Mood::Silent);
            }
        }
        if !event {
            return;
        }
        if let Some(m) = q.music.as_ref().filter(|_| music) {
            self.audio.event(ui.music_of(m));
        }
        for s in &q.sounds {
            self.play_key(&format!("Sound.{s}"));
        }
    }

    /// Экран текстового квеста закрылся: дальше — музыка места (выключена настройкой или своей у места нет — тишина).
    fn quest_music_end(&self) {
        if let Some(ui) = self.planet_ui.as_ref() {
            let list = self.place_category().flatten().map(|c| ui.music_of(&c));
            self.audio.after_quest(list);
        }
    }

    /// Музыка по месту игрока — категории блока `Music`: на планете — `Nation.<владелец>` (пиратская — `Nation.<раса>Pirate`, главная пиратская —
    /// `Nation.PiratePlanetMain`, доминаторов — `Nation.Kling`, без владельца — `Nation.None`); у станции — по
    /// `PlanetUi::station_music`; в космосе — `StarMap` (`Destroyer` — у корпуса «капитальный», его ставит только
    /// скрипт квеста эсминца: в мире признака нет). В гипере — без изменений.
    /// Музыка места выключена в настройках — затихание.
    fn place_music(&mut self) {
        // Открыт экран текстового квеста — выбор за ним ([`Self::quest_sound`]).
        if self.quest.is_some() {
            return;
        }
        let (Some(ui), Some(cat)) = (self.planet_ui.as_ref(), self.place_category()) else {
            return;
        };
        self.audio.all(ui.music_of("All"));
        match cat {
            Some(c) => {
                self.audio.menu(ui.music_of(&c));
                self.audio.mood(crate::audio::Mood::Menu);
            }
            None => self.audio.mood(crate::audio::Mood::Silent),
        }
    }

    /// Экран загрузки сейва закрылся: дорожка места звучит около 3 с и гаснет, дальше выбирает
    /// открытый экран. «Музыку на планетах и базах» этот выбор не спрашивает.
    fn load_music(&self) {
        if self.quest.is_some() {
            return;
        }
        if let (Some(ui), Some(Some(c))) = (self.planet_ui.as_ref(), self.place_music_of(true)) {
            self.audio.all(ui.music_of("All"));
            self.audio.loaded(ui.music_of(&c));
        }
    }

    /// Где игрок для выбора музыки: в гипере и перелёте со станцией — нигде.
    fn music_spot(&self) -> Option<MusicSpot> {
        let m = self.me.as_ref()?;
        if m.hyper_to.is_some() || m.wb_flight {
            return None;
        }
        Some(match (m.landed_on, m.docked) {
            (Some(p), _) => MusicSpot::Planet(p),
            (None, Some(s)) => MusicSpot::Station(s),
            (None, None) => MusicSpot::Space,
        })
    }

    /// Открытый экран партии для музыки; `None` — выбора сейчас нет (загрузки, вступление, конец игры, аркада и карта
    /// перелёта) или экран ещё не открылся.
    fn music_screen(&self) -> Option<&str> {
        let ui = self.planet_ui.as_ref()?;
        if self.me.is_none() || self.arcade.is_some() || self.transit.is_some() {
            return None;
        }
        let name = if let Some(cover) = ui.music_cover() {
            cover
        } else if self.quest.is_some() {
            "PlanetQuest"
        } else if self.screen != Screen::System {
            "Galaxy"
        } else if self.planet_active() {
            ui.screen_name()
        } else if self.hail_open() {
            "Talk"
        } else {
            "StarMap"
        };
        (!name.is_empty()).then_some(name)
    }

    /// Музыка при открытии экрана партии. Экран системы, открытый в плёнку суток, выбирает музыку сам — в итоге суток.
    fn music_tick(&mut self) {
        let Some(name) = self
            .music_screen()
            .filter(|n| *n != self.music_seen)
            .map(str::to_string)
        else {
            return;
        };
        let live = crate::screens::settings::live();
        let spot = self.music_spot();
        // С мостика место игрока открывается не «впервые»: сетка магазина строится на выходе из него.
        if !self.bridge {
            self.music_at.left(&self.music_seen);
        }
        // Мостик флагмана — не станция: первого прибытия у него нет.
        let first = self.music_at.first(spot) && !self.bridge;
        let act = music_on_open(&name, first, live.music_planet, live.music_space);
        self.music_seen = name;
        self.log_line(&format!("музыка: экран «{}» — {act:?}", self.music_seen));
        match act {
            ScreenMusic::Select { arrival } => {
                self.music_at.select(spot, arrival);
                self.place_music();
            }
            ScreenMusic::None => self.audio.after_quest(None),
            ScreenMusic::Fade if matches!(self.place_category(), Some(None)) => {
                self.audio.mood(crate::audio::Mood::Silent);
            }
            // Сканер при выключенной «Музыке в космосе»: дорожка доигрывает, дальше тишина.
            ScreenMusic::Play
                if self.music_seen == "Scaner" && matches!(self.place_category(), Some(None)) =>
            {
                self.audio.after_quest(None);
            }
            // Погасла, а место само не молчит: следующую дорожку оно выберет в тишине.
            ScreenMusic::Fade => {
                self.audio.stop_file();
                self.resume_music();
            }
            ScreenMusic::Play => self.resume_music(),
        }
    }

    /// Звучащая дорожка доигрывает, следующая — из категории места (своей у него нет — как было).
    fn resume_music(&self) {
        if let (Some(ui), Some(Some(c)), None) = (
            self.planet_ui.as_ref(),
            self.place_category(),
            self.quest.as_ref(),
        ) {
            self.audio.all(ui.music_of("All"));
            self.audio.after_quest(Some(ui.music_of(&c)));
        }
    }

    /// Категория музыки места: `None` — музыка не меняется, `Some(None)` — затихнуть (настройка места).
    fn place_category(&self) -> Option<Option<String>> {
        self.place_music_of(crate::screens::settings::live().music_planet)
    }

    /// То же при «Музыке на планетах и базах» `on_planet`.
    fn place_music_of(&self, on_planet: bool) -> Option<Option<String>> {
        let ui = self.planet_ui.as_ref()?;
        // Гиперпространство и перелёт с базой: открыт только экран перелёта — его выбор пуст, музыка не меняется.
        if self
            .me
            .as_ref()
            .is_some_and(|m| m.hyper_to.is_some() || m.wb_flight)
        {
            return None;
        }
        let live = crate::screens::settings::live();
        let landed = self.me.as_ref().and_then(|m| m.landed_on);
        let docked = self.me.as_ref().is_some_and(|m| m.docked.is_some());
        // Сканер, и открытый из ангара, — всегда космос.
        let scan = ui.is_scan() && ui.music_cover().is_none();
        Some(if scan {
            live.music_space.then(|| "StarMap".to_string())
        } else if let Some(id) = landed {
            on_planet.then(|| self.planet_music(id))
        } else if docked {
            if on_planet {
                // У вида станции без своей категории (`UB`) музыка не меняется.
                Some(ui.station_music()?)
            } else {
                None
            }
        } else {
            live.music_space.then(|| "StarMap".to_string())
        })
    }

    /// Бой игрока в плёнке суток: в космосе, если корабль игрока стрелял или по нему стреляли, —
    /// категория `Battle` на одну дорожку (при выключенной «Музыке в космосе» — ничего); обратно бой не переключает.
    fn battle_music(&mut self) {
        let Some(me) = self.me.as_ref() else {
            return;
        };
        if me.landed_on.is_some() || me.docked.is_some() || me.hyper_to.is_some() {
            return;
        }
        let ship = me.ship;
        let fought = self.fx.shots.iter().any(|s| s.from == ship || s.to == ship);
        if fought
            && crate::screens::settings::live().music_space
            && let Some(ui) = self.planet_ui.as_ref()
        {
            self.audio.once(ui.music_of("Battle"));
            self.log_line("музыка: бой игрока в плёнке — Battle");
        }
    }

    /// Категория музыки планеты `id`: владелец 0…4 — его раса, 7 — пираты (главная пиратская — своя), 5 — доминаторы
    /// (`Kling`), прочее — `None`.
    /// Главная пиратская планета (по описанию звёзд).
    fn main_pirate(&self, id: mv_proto::PlanetId) -> bool {
        self.stars.iter().flat_map(|s| &s.objects).any(|o| {
            o.id == id
                && matches!(
                    o.kind,
                    mv_proto::StarObjectKind::Planet {
                        main_pirate: true,
                        ..
                    }
                )
        })
    }

    /// Раздел звуков экранов планеты и правительства: раса планеты + 1 (1…5), у главной пиратской
    /// и без расы — 0.
    pub(super) fn planet_section(&self, id: mv_proto::PlanetId) -> i32 {
        let race = self
            .star
            .as_ref()
            .and_then(|s| s.planets.iter().find(|p| p.id == id))
            .map(|p| p.race);
        match race {
            Some(r @ 0..=4) if !self.main_pirate(id) => r + 1,
            _ => 0,
        }
    }

    fn planet_music(&self, id: mv_proto::PlanetId) -> String {
        const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
        let race = |r: i32| {
            usize::try_from(r)
                .ok()
                .and_then(|i| RACES.get(i).copied())
                .unwrap_or("People")
        };
        let planet = self
            .star
            .as_ref()
            .and_then(|s| s.planets.iter().find(|p| p.id == id));
        let main = self.main_pirate(id);
        let name = match planet.map(|p| (p.owner, p.race)) {
            Some((7, _)) if main => "PiratePlanetMain".to_string(),
            Some((7, r)) => format!("{}Pirate", race(r)),
            Some((o @ 0..=4, _)) => race(o).to_string(),
            Some((5, _)) => "Kling".to_string(),
            _ => "None".to_string(),
        };
        format!("Nation.{name}")
    }

    /// Заказать заранее всё, что понадобится на экране звезды; музыка — по месту.
    fn preload(&mut self, select_music: bool) {
        // Во время вступления играет музыка главного меню.
        if select_music && !self.planet_ui.as_ref().is_some_and(|u| u.intro_shown()) {
            self.place_music();
        }
        let Some(s) = self.star.clone() else { return };
        self.art_visits.visit(s.id);
        self.star_image(&s.graph);
        self.want(
            &format!("bg:{}", s.bg),
            vec![format!("DATA/BGObj/bg{:02}.gai", s.bg)],
        );
        for p in &s.planets {
            self.want(
                &format!("planet:{}:{}", p.graph, p.draw_r()),
                assets::planet_paths(&p.graph, p.draw_r()),
            );
        }
        // Фоны городов обитаемых планет звезды — заранее (посадка без чёрного кадра).
        let cities: Vec<(i32, i32)> = s.planets.iter().map(|p| (p.race, p.owner)).collect();
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.preload_cities(&cities);
        }
        self.want_holes(&s.holes);
        // Отметка предмета из списка подбора.
        if let Some(p) = self
            .db
            .as_ref()
            .and_then(|d| d.key_path("Bm.PI.ItemTakeAnim"))
        {
            self.want("fx:Bm.PI.ItemTakeAnim", vec![p]);
        }
        self.want_path_art();
        self.build_scene();
    }

    /// Анимация корабля HD: по конфигурации (`Image`, затем `ImageS`), иначе — угаданная таблица П0.
    fn ship_hd_paths(&self, graph: &str) -> Vec<String> {
        match self.db.as_ref().and_then(|d| d.ship(graph)) {
            Some(s) => s.image.into_iter().chain(s.image_s).collect(),
            None => assets::ship_hai_paths(graph),
        }
    }

    fn star_image(&mut self, graph: &str) -> Option<TexId> {
        let key = format!("star:{graph}");
        self.art_visits.touch(&key);
        if let Some(t) = self.tex.get(&key) {
            return *t;
        }
        if !self.pending.contains(&key) {
            let mut paths = assets::star_paths(graph);
            if let Some(path) = self.db.as_ref().and_then(|db| db.image_path(graph)) {
                paths.insert(0, path);
            }
            self.want(&key, paths);
        }
        None
    }

    /// Анимация звезды: по конфигурации (`Anim`), иначе по имени.
    fn star_anim_paths(&self, graph: &str) -> Vec<String> {
        match self.db.as_ref().map(|d| d.star(graph)) {
            Some((Some(a), _)) => vec![a],
            _ => assets::star_gai_paths(graph),
        }
    }

    /// Планеты звезды из её строк окна звезды: графика и размер (для шаров окна и карточки).
    pub(super) fn star_planets(
        stars: &[mv_proto::StarInfo],
        id: mv_proto::StarId,
    ) -> Vec<(String, i32)> {
        stars
            .iter()
            .find(|s| s.id == id)
            .map(|s| {
                s.objects
                    .iter()
                    .filter_map(|o| match o.kind {
                        mv_proto::StarObjectKind::Planet { size, .. } => {
                            Some((o.graph.clone(), size))
                        }
                        mv_proto::StarObjectKind::Station { .. } => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Шары планет для окна звезды и карточки планеты: поверхность сборщиком планет, свет под
    /// углом 224, без облаков, атмосферы и колец — как картинка «о планете». Заказ — один раз на графику; готовые — с
    /// размером.
    pub(super) fn planet_pics(
        &mut self,
        gfx: &Gfx,
        planets: &[(String, i32)],
    ) -> HashMap<String, (TexId, (u32, u32))> {
        let mut out = HashMap::new();
        for (graph, size) in planets {
            let key = format!("istar:{graph}");
            self.art_visits.touch(&key);
            if self.p_loaded.insert(key.clone()) {
                let pg = self.db.as_ref().and_then(|d| d.planet(graph));
                self.planets_r.load(
                    &key,
                    crate::planets::PlanetSpec {
                        fallback_clouds: false,
                        graph: graph.clone(),
                        radius: pg.as_ref().map_or(*size, |g| g.radius),
                        surface: pg.as_ref().map(|g| g.surface.clone()),
                        clouds: vec![],
                        atm: None,
                        ring: 0,
                    },
                );
                self.planets_r.render(&key, 0, vec![], 224);
            }
            if let Some(&(t, _)) = self.p_tex.get(&key) {
                let (w, h) = gfx.tex_size(t);
                out.insert(graph.clone(), (t, (w as u32, h as u32)));
            }
        }
        out
    }

    /// На карте окно звезды показывает неподвижную заготовку спутника из поверхности планеты.
    fn galaxy_planet_pics(
        &mut self,
        gfx: &Gfx,
        planets: &[(String, i32)],
    ) -> HashMap<String, (TexId, (u32, u32))> {
        let (Some(db), Some(cards)) = (self.db.as_ref(), self.star_cards.as_ref()) else {
            return self.planet_pics(gfx, planets);
        };
        let mut out = HashMap::new();
        let mut fallback = Vec::new();
        for (graph, size) in planets {
            let key = format!("gal-star:{graph}");
            self.art_visits.touch(&key);
            if self.p_loaded.insert(key.clone()) {
                if let Some(p) = db.planet(graph) {
                    let mask = db
                        .key_path("Bm.Planet.S.Mask050")
                        .unwrap_or_else(|| "DATA/Planet/Mask050.png".into());
                    let light = db
                        .key_path("Bm.Planet.S.Light094")
                        .unwrap_or_else(|| "DATA/Planet/Light094.png".into());
                    cards.request(key.clone(), p.surface, mask, light);
                } else {
                    self.p_failed.insert(key.clone());
                }
            }
            if let Some(&(tex, _)) = self.p_tex.get(&key) {
                let (w, h) = gfx.tex_size(tex);
                out.insert(graph.clone(), (tex, (w as u32, h as u32)));
            } else if self.p_failed.contains(&key) {
                fallback.push((graph.clone(), *size));
            }
        }
        out.extend(self.planet_pics(gfx, &fallback));
        out
    }

    fn take_planets(&mut self, gfx: &mut Gfx) {
        for (key, image) in self.star_cards.iter().flat_map(star_card::StarCards::ready) {
            if !self.p_loaded.contains(&key) {
                continue;
            }
            if let Some(image) = image {
                let center = ((image.w / 2) as i32, (image.h / 2) as i32);
                self.p_tex
                    .insert(key, (gfx.picture(None, image, true), center));
            } else {
                self.p_failed.insert(key);
            }
        }
        for k in self.planets_r.failed() {
            if !self.p_loaded.contains(&k) {
                continue;
            }
            self.log_line(&format!(
                "картинка планеты {k} не собралась — старая картинка"
            ));
            self.p_failed.insert(k);
        }
        for r in self.planets_r.ready() {
            if !self.p_loaded.contains(&r.key) {
                continue;
            }
            self.take_hologram(gfx, &r.key, &r.im, r.center);
            let t = gfx.picture(self.p_tex.get(&r.key).map(|v| v.0), r.im, true);
            self.p_tex.insert(r.key, (t, r.center));
        }
    }

    /// Готовые картинки — видеокарте, но не больше [`UPLOAD_BYTES`] за кадр: большая анимация станции не должна
    /// задерживать кадр.
    fn take_loaded(&mut self, gfx: &mut Gfx) {
        self.upload_q.extend(self.loader.ready());
        let mut bytes = 0;
        while bytes < UPLOAD_BYTES
            && let Some((key, got)) = self.upload_q.pop_front()
        {
            if ArtVisits::local(&key) && !self.art_visits.ages.contains_key(&key) {
                self.pending.remove(&key);
                continue;
            }
            let t = got.map(|(im, sheet)| {
                let ruins = key.starts_with("ruin:") || key.starts_with("ruinI:");
                if ruins || key.starts_with("hai:") || key.starts_with("ship:") {
                    self.ship_masks
                        .insert(key.clone(), ShipMask::new(&im, ruins));
                }
                if let Some(s) = sheet {
                    if key.starts_with("mis:") {
                        self.missile_masks.insert(
                            key.clone(),
                            MissileMask {
                                width: im.w,
                                height: im.h,
                                alpha: im.px.as_chunks::<4>().0.iter().map(|p| p[3]).collect(),
                            },
                        );
                    }
                    self.sheets.insert(key.clone(), s);
                } else if key.starts_with("ruinI:") {
                    // Статичная картинка станции (`ImageI`, «Сокращенная» анимация) — лист из одного кадра.
                    self.sheets.insert(
                        key.clone(),
                        assets::Sheet {
                            cols: 1,
                            rows: 1,
                            n: 1,
                            canvas: (im.w, im.h),
                            seq: Default::default(),
                        },
                    );
                }
                bytes += im.px.len();
                gfx.picture(
                    None,
                    im,
                    key.starts_with("bg:") || key.starts_with("planet:"),
                )
            });
            self.pending.remove(&key);
            self.tex.insert(key, t);
            self.frame_work.0 += 1;
        }
    }

    /// Сколько картинок вида системы ещё грузится — панель взлёта ждёт их: заказанные
    /// загрузчику, не отданные видеокарте и заказанные планеты звезды, чья картинка ещё не собрана.
    fn space_waiting(&self) -> usize {
        let planets = self.star.as_ref().map_or(0, |s| {
            s.planets
                .iter()
                .filter(|p| {
                    let k = sky::planet_key(p, &crate::screens::settings::live());
                    self.p_loaded.contains(&k)
                        && !self.p_tex.contains_key(&k)
                        && !self.p_failed.contains(&k)
                })
                .count()
        });
        // Ключ остаётся в pending до выгрузки на видеокарту, в том числе в очереди upload_q.
        self.pending.len() + planets
    }

    /// Что тяжёлого было в последнем кадре: (картинок загружено, строк растрировано, мс на строки).
    pub fn take_frame_work(&mut self) -> (u32, u32, f64) {
        std::mem::take(&mut self.frame_work)
    }

    fn text_tex(&mut self, gfx: &mut Gfx, s: &str, px: u32) -> TexId {
        let k = (s.to_string(), px);
        if let Some(&t) = self.text.get(&k) {
            return t;
        }
        // Предел кэша строк: строки с меняющимися числами копили текстуры весь запуск.
        if self.text.len() >= crate::forms::res::TEXT_KEEP {
            for (_, t) in self.text.drain() {
                crate::gfx::free_later(t);
            }
        }
        let t0 = Instant::now();
        let im = self.fonts.render(s, px as f32);
        let t = gfx.upload(&im);
        self.text.insert(k, t);
        self.frame_work.1 += 1;
        self.frame_work.2 += t0.elapsed().as_secs_f64() * 1000.0;
        t
    }

    /// Надпись: `center` — `x` середина строки, иначе левый край; `y` — верх строки.
    #[allow(clippy::too_many_arguments)]
    fn label(
        &mut self,
        gfx: &mut Gfx,
        out: &mut Vec<Draw>,
        s: &str,
        px: u32,
        x: f32,
        y: f32,
        color: [f32; 4],
        center: bool,
    ) {
        let labels = gfx.measure();
        let t = self.text_tex(gfx, s, px);
        let (w, h) = gfx.tex_size(t);
        let cx = if center { x } else { x + w / 2.0 };
        out.push(Draw {
            tex: t,
            pipe: Pipe::Sprite,
            inst: Inst {
                center: [cx, y + h / 2.0],
                half: [w / 2.0, h / 2.0],
                rot: 0.0,
                color,
                extra: [0.0; 4],
                uv: [0.0, 0.0, 1.0, 1.0],
            },
        });
        gfx.layout_time(labels, true);
    }

    fn rect(gfx: &Gfx, out: &mut Vec<Draw>, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        out.push(Draw {
            tex: gfx.white,
            pipe: Pipe::Sprite,
            inst: Inst {
                center: [x + w / 2.0, y + h / 2.0],
                half: [w / 2.0, h / 2.0],
                rot: 0.0,
                color,
                extra: [0.0; 4],
                uv: [0.0, 0.0, 1.0, 1.0],
            },
        });
    }

    fn ring(gfx: &Gfx, out: &mut Vec<Draw>, x: f32, y: f32, r: f32, px: f32, color: [f32; 4]) {
        if r < 1.0 {
            return;
        }
        out.push(Draw {
            tex: gfx.white,
            pipe: Pipe::Ring,
            inst: Inst {
                center: [x, y],
                half: [r, r],
                rot: 0.0,
                color,
                extra: [(px / r).min(1.0), 0.0, 0.0, 0.0],
                uv: [0.0, 0.0, 1.0, 1.0],
            },
        });
    }

    // ---------- кадр ----------

    fn poses(&self) -> (Vec<Pose>, Vec<Pose>) {
        let Some(f) = self.film.as_ref() else {
            return Default::default();
        };
        let (planets, mut ships) = match self.frame_f() {
            Some(x) => flow_film::sample(f, x),
            None => f.sample(self.frame()),
        };
        if let Some(id) = self.terron_hidden() {
            ships.retain(|p| p.id != id);
        }
        (planets, ships)
    }

    /// Корабль стоит у станции (или другого корабля): в космосе его не рисуют, и щелчков он не ловит. Стыкуется в эти сутки — виден, пока идёт плёнка.
    fn at_station(&self, star: &StarView, id: u32) -> bool {
        let docks = |f: &Film| {
            (f.events.iter())
                .any(|e| matches!(e.kind, mv_film::EventKind::Dock { ship, .. } if ship == id))
        };
        star.ships.iter().any(|s| s.id == id && s.docked)
            && !(self.playing() && self.film.as_ref().is_some_and(docks))
    }

    fn my_pose(&self, ships: &[Pose]) -> Option<Pose> {
        let me = self.me.as_ref()?;
        ships.iter().copied().find(|p| p.id == me.ship)
    }

    /// Центр камеры.
    fn cam(&self) -> (f32, f32) {
        (self.camera.x, self.camera.y)
    }

    /// Центр экрана: половина размера, деление нацело.
    fn screen_center(&self, gfx: &Gfx) -> (f32, f32) {
        let (w, h) = gfx.size();
        ((w / 2.0).floor(), (h / 2.0).floor())
    }

    /// Мир → экран: `центр экрана + Trunc(точка) − камера`, в нашем
    /// масштабе.
    fn to_screen(&self, gfx: &Gfx, x: f32, y: f32) -> (f32, f32) {
        let (cx, cy) = self.screen_center(gfx);
        (
            (x.trunc() - self.camera.x) * self.zoom + cx,
            (y.trunc() - self.camera.y) * self.zoom + cy,
        )
    }

    /// Центр для карточки. Картинку рисуем от Trunc, карточку ставим от Round.
    fn card_center(&self, gfx: &Gfx, x: f32, y: f32) -> (i32, i32) {
        let (sx, sy) = self.to_screen(gfx, x.round_ties_even(), y.round_ties_even());
        (sx as i32, sy as i32)
    }

    fn to_world(&self, gfx: &Gfx, sx: f32, sy: f32) -> (f32, f32) {
        let (cx, cy) = self.screen_center(gfx);
        (
            (sx - cx) / self.zoom + self.camera.x,
            (sy - cy) / self.zoom + self.camera.y,
        )
    }

    /// Свой фоновый звук экрана товаров: `Sound.GoodsLoop` по кругу, пока открыт экран товаров;
    /// на время чужих окон (карта, рейтинг, меню игры) — приглушён до тишины и потом включается.
    /// Петля `Sound.SaveLoadLoop` окна сохранения поверх партии: пока превью не показано.
    fn save_loop_tick(&mut self) {
        let lp = self.planet_ui.as_ref().is_some_and(|u| u.save_loop());
        if lp == self.save_loop {
            return;
        }
        self.save_loop = lp;
        let path = lp
            .then(|| {
                self.planet_ui
                    .as_ref()
                    .and_then(|u| u.res().path("Sound.SaveLoadLoop"))
            })
            .flatten();
        self.audio
            .loop_set(crate::form_view::SAVE_LOOP_GROUP, path, 1.0);
    }

    fn goods_loop_tick(&mut self) {
        let muted = self.screen == Screen::Map || self.rating_shown() || self.game_menu_shown();
        let goods = self
            .planet_ui
            .as_ref()
            .is_some_and(|u| u.is_open() && u.screen_name() == "GoodsShop");
        let want = (goods && (self.planet_active() || muted)).then_some(!muted);
        if want == self.goods_loop {
            return;
        }
        self.goods_loop = want;
        let path = want.and_then(|_| {
            self.planet_ui
                .as_ref()
                .and_then(|u| u.res().path("Sound.GoodsLoop"))
        });
        let vol = if want == Some(true) { 1.0 } else { 0.0 };
        self.audio.loop_set(GOODS_LOOP_GROUP, path, vol);
    }

    /// Фоновый звук экрана корабля: `Sound.ShipLoop` по кругу, пока экран открыт, откуда бы ни открыли;
    /// перестройка экрана его не прерывает, на время ролика `StartVideo` он снят, потом — с начала.
    fn ship_loop_tick(&mut self) {
        let want = (self.planet_ui.as_ref())
            .is_some_and(|u| u.is_open() && u.screen_name() == "Ship" && !u.ship_film_playing());
        if want == self.ship_loop {
            return;
        }
        self.ship_loop = want;
        let path = want
            .then(|| self.planet_ui.as_ref()?.res().path("Sound.ShipLoop"))
            .flatten();
        self.audio.loop_set(SHIP_LOOP_GROUP, path, 1.0);
    }

    /// Петля сигнала зондов экрана необитаемой планеты: пока на орбитах `n` зондов (панель
    /// исследования открыта) — `Sound.ProbeSignal<n>` по кругу; при смене `n` старая затихает на 0,02 за 20 мс, новая
    /// нарастает так же.
    fn probe_loop_tick(&mut self) {
        let now = self.now_ms;
        let dv = now.saturating_sub(self.probe_at).min(1000) as f32 * 0.001;
        self.probe_at = now;
        let n = self.planet_ui.as_ref().map_or(0, |u| u.probe_signal());
        let want = (n > 0).then_some(n);
        if want != self.probe_loop.map(|l| l.0) {
            // Вернулись к затухающей — она нарастает дальше со своей громкости.
            let back = self.probe_fade.filter(|f| Some(f.0) == want);
            if back.is_none()
                && let Some((k, _)) = self.probe_fade.take()
            {
                self.audio.loop_set(PROBE_LOOP_GROUP + k as u32, None, 0.0);
            }
            self.probe_fade = self.probe_loop.take();
            self.probe_loop = back.or(want.map(|k| (k, 0.0)));
        }
        if let Some((k, v)) = self.probe_loop.as_mut()
            && *v < 1.0
        {
            *v = (*v + dv).min(1.0);
            let path = self
                .planet_ui
                .as_ref()
                .and_then(|u| u.res().path(&format!("Sound.ProbeSignal{k}")));
            self.audio.loop_set(PROBE_LOOP_GROUP + *k as u32, path, *v);
        }
        if let Some((k, v)) = self.probe_fade.as_mut() {
            *v -= dv;
            let group = PROBE_LOOP_GROUP + *k as u32;
            if *v <= 0.0 {
                self.audio.loop_set(group, None, 0.0);
                self.probe_fade = None;
            } else {
                let path = self
                    .planet_ui
                    .as_ref()
                    .and_then(|u| u.res().path(&format!("Sound.ProbeSignal{k}")));
                self.audio.loop_set(group, path, *v);
            }
        }
    }

    /// Идёт плёнка суток ухода в гипер: корабль игрока уже «в гипере», а в плёнке звезды ухода — его дорожка.
    fn leaving_film(&self) -> bool {
        self.playing()
            && self.me.as_ref().is_some_and(|m| {
                m.hyper_to.is_some()
                    && self
                        .film
                        .as_ref()
                        .is_some_and(|f| f.ships.iter().any(|t| t.id == m.ship))
            })
    }

    /// Камера за все прошедшие шаги плёнки. Прилипание снимает только
    /// обычное движение. Обязательная привязка и личные события действуют до конца дня.
    /// Якоря нет — цель корабль, события камеры не участвуют. Слежение выключено — вид стоит, но шаги идут: включённое
    /// посреди плёнки (`C`, «к кораблю») ведёт камеру со следующего шага. Повтор камеру не ведёт.
    fn update_camera(&mut self, gfx: &Gfx) {
        if self.replay.is_none()
            && let Some(m) = &self.me
            && let Some(d) = m
                .death_status
                .as_ref()
                .filter(|s| !s.can_respawn && !s.capsule_star.is_empty())
            && !m.dead.is_some_and(|day| self.death_film(day))
        {
            let pos = d
                .carrier_ship
                .and_then(|id| {
                    self.film
                        .as_ref()?
                        .ships
                        .iter()
                        .find(|t| t.id == id)?
                        .at(self.frame())
                })
                .map_or((m.camera_x as f32, m.camera_y as f32), |p| (p.x, p.y));
            self.camera.set(pos.0, pos.1);
            return;
        }
        let Some(last) = self.follow_from.filter(|_| self.replay.is_none()) else {
            return;
        };
        if !self.follow {
            if last < 0 {
                self.cam_moving = false;
                self.camera.begin_follow();
            }
            self.follow_from = Some(last.max(i32::from(self.frame())));
            return;
        }
        let (Some(me), Some(film)) = (self.me.as_ref(), self.film.as_ref()) else {
            return;
        };
        let now = i32::from(self.frame());
        if last >= now && last >= 0 {
            return;
        }
        let Some(track) = film.ships.iter().find(|t| t.id == me.ship) else {
            return;
        };
        let (w, h) = gfx.size();
        let half = (
            (((w / 2.0).floor() - camera::MARGIN) / self.zoom).max(0.0),
            (((h / 2.0).floor() - camera::MARGIN) / self.zoom).max(0.0),
        );
        let Some(([ax, ay], must)) = self.anchor else {
            if last < 0 {
                self.camera.begin_follow();
            }
            for step in (last + 1).max(1)..=now {
                if let Some(p) = track.at(step as u16) {
                    self.camera.follow_step((p.x.trunc(), p.y.trunc()), half);
                }
            }
            self.follow_from = Some(now);
            return;
        };
        if last < 0 {
            let quarter = ((w / 4.0).floor() / self.zoom, (h / 4.0).floor() / self.zoom);
            self.cam_moving = camera::film_moves(self.camera_start, (ax, ay), must, quarter);
            self.camera.begin_follow();
        }
        let events = film.camera.iter().any(|e| e.ship == me.ship);
        let event_half = (
            ((w / 2.).floor() - 100.) / self.zoom,
            ((h / 2.).floor() - 100.) / self.zoom,
        );
        let trace = std::env::var_os("MV_CAMERA_TRACE").is_some();
        for step in (last + 1)..=now {
            if !(self.cam_moving || must || events || trace) {
                break;
            }
            if let Some(p) = track.at(step as u16) {
                let (ax, ay) = self
                    .moving_anchor
                    .and_then(|a| a.at(film, step as u16))
                    .unwrap_or((ax, ay));
                let t = camera::film_target((p.x.trunc(), p.y.trunc()), (ax, ay), half);
                let t = if step > 0 && events {
                    self.camera
                        .event_target(&film.camera, me.ship, step as u16, event_half, t)
                } else {
                    t
                };
                if step > 0 && (self.cam_moving || must || events) && self.camera.step_to(t) {
                    self.cam_moving = false;
                }
                if trace && let Some(log) = self.log.as_mut() {
                    let _ = writeln!(
                        log,
                        "камера {step} {} {} игрок {:.2} {:.2} якорь {ax:.2} {ay:.2} {must} цель {:.2} {:.2} ход {}",
                        self.camera.x, self.camera.y, p.x, p.y, t.0, t.1, self.cam_moving
                    );
                }
            }
        }
        self.follow_from = Some(now);
    }

    /// Камера — на корабль игрока (кнопка «центр на корабле»), если он сейчас в космосе.
    /// Плёнка суток — в историю повтора: записей больше предела — уходит та, у которой день
    /// меньше (при равных — первая).
    fn hist_push(&mut self, star: &StarView, film: &Film) {
        let range = self.radar_range();
        let r = mv_proto::FilmRecord::new(star.clone(), film.clone(), range);
        self.hist_add(r.star, r.film, r.range);
    }

    /// Старые плёнки истории, досланные после входа, — перед теми, что уже есть; сверх `CountFilmSave` — не старейшие.
    fn hist_before(&mut self, films: Vec<mv_proto::FilmRecord>) {
        let free = (crate::screens::settings::live().film_days).saturating_sub(self.hist.len());
        let skip = films.len().saturating_sub(free);
        let mut added = 0;
        for r in films.into_iter().skip(skip).rev() {
            self.hist.push_front((r.star, r.film, r.range));
            added += 1;
        }
        // Повтор уже открыт — его запись сдвинулась.
        if let Some(r) = self.replay.as_mut() {
            r.idx += added;
        }
    }

    /// Запись в историю с её дальностью радара; лишние по `CountFilmSave` — как в [`Game::hist_push`].
    fn hist_add(&mut self, star: StarView, film: Film, range: f32) {
        self.hist.push_back((star, film, range));
        while self.hist.len() > crate::screens::settings::live().film_days {
            let old = (0..self.hist.len())
                .min_by_key(|&i| self.hist[i].1.day)
                .unwrap_or(0);
            self.hist.remove(old);
        }
    }

    /// Открыть повтор: в космосе, в режиме приказов, при непустой истории; последняя запись
    /// с первого шага и сразу воспроизведение. Вид — где был на экране системы, следование выключено.
    fn film_open(&mut self) {
        let away = self
            .me
            .as_ref()
            .is_none_or(|m| m.landed_on.is_some() || m.hyper_to.is_some());
        if self.screen != Screen::System
            || away
            || self.playing()
            || self.film_locks()
            || self.hist.is_empty()
            || self.replay.is_some()
        {
            return;
        }
        let Some(ui) = self.planet_ui.as_mut() else {
            return;
        };
        ui.film_open();
        if !ui.film_shown() {
            return;
        }
        self.paths.enter_replay();
        self.replay = Some(Replay {
            sight: ReplaySight::open(self.live_blind()),
            idx: 0,
            live: (self.film.take(), self.star.take(), self.play_from),
            follow: std::mem::replace(&mut self.follow, false),
            paused: None,
            rest: None,
            gates: std::mem::take(&mut self.gates),
            shown: (
                self.film_fx_at,
                self.tele_at,
                std::mem::take(&mut self.station_gone),
            ),
            range: 0.0,
        });
        self.replay_select(self.hist.len() - 1, true);
        self.log_line(&format!("повтор плёнки: записей {}", self.hist.len()));
    }

    fn replay_select(&mut self, idx: usize, play: bool) {
        let Some((star, film, range)) = self.hist.get(idx).cloned() else {
            return;
        };
        self.star = Some(star);
        self.film = Some(film);
        // Повтор плёнки музыку не выбирает.
        self.preload(false);
        self.build_fx();
        if let Some(today) = self.film.as_ref() {
            let previous = idx
                .checked_sub(1)
                .and_then(|i| self.hist.get(i))
                .map(|(_, film, _)| film)
                .filter(|film| film.day.checked_add(1) == Some(today.day));
            self.fx.launches = fx::Fx::launches_today(previous, today);
            self.fx.fresh = fx::Fx::missiles_today(previous, today);
        }
        // Эффекты скриптов и телепорты записи — с начала, и у последних суток тоже.
        (self.film_fx_at, self.tele_at) = Default::default();
        self.trans.clear();
        self.station_gone.clear();
        self.gates_day(false);
        self.play_from = self.clock();
        self.follow_from = Some(-1);
        if self.follow
            && let Some((x, y)) = self
                .film
                .as_ref()
                .zip(self.me.as_ref())
                .and_then(|(f, m)| camera::view_command(f, m.ship))
        {
            self.camera.set(x, y);
        }
        let blind = self.live_blind();
        if let Some(r) = self.replay.as_mut() {
            r.sight.select(blind);
            r.idx = idx;
            r.paused = (!play).then_some(0);
            r.rest = None;
            r.range = range;
        }
        let day = self.film.as_ref().map_or(0, |f| f.day);
        let n = self.hist.len();
        self.log_line(&format!(
            "повтор плёнки: запись {} из {n}, день {day}{}",
            idx + 1,
            if play { "" } else { ", пауза" }
        ));
    }

    /// Пуск / пауза: «пуск» включает следование, сам вид не сдвигает; запись кончилась — с начала
    /// последней.
    fn replay_toggle(&mut self) {
        let Some(r) = self.replay.as_ref() else {
            return;
        };
        match r.paused {
            Some(_) if !self.playing() => {
                self.follow = true;
                let last = self.hist.len().saturating_sub(1);
                self.replay_select(last, true);
            }
            Some(p) => {
                self.play_from = self.clock() - p as i64;
                self.follow = true;
                if let Some(r) = self.replay.as_mut() {
                    r.paused = None;
                }
            }
            None => self.replay_pause(),
        }
    }

    /// Повтор встаёт на этом месте; запись кончилась — эффекты и сцена идут дальше.
    fn replay_pause(&mut self) {
        let p = self.played_ms();
        let rest = (!self.playing()).then(|| self.clock());
        if let Some(r) = self.replay.as_mut() {
            r.paused = Some(p);
            r.rest = rest;
        }
    }

    /// Выход из повтора: живые плёнка и звезда обратно, экран системы.
    fn replay_exit(&mut self) {
        let Some(r) = self.replay.take() else {
            return;
        };
        let (film, star, from) = r.live;
        self.film = film;
        self.star = star;
        self.preload(false);
        self.build_fx();
        self.gates = r.gates;
        self.play_from = from;
        // Живая плёнка давно доиграна: её звуки и эффекты скриптов уже были.
        self.fx_heard = Some(self.fx_tick());
        (self.film_fx_at, self.tele_at, self.station_gone) = r.shown;
        self.trans.clear();
        self.gates_reopen();
        self.follow = r.follow;
        self.follow_from = None;
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.film_close();
        }
        self.log_line("повтор плёнки: выход");
    }

    /// Новые сутки или вход в игру во время повтора: повтор закрывается, живое приходит заново. Прошлые сутки — снова
    /// живые, а эффекты на экране — ещё записи; был ли повтор открыт.
    fn replay_drop(&mut self) -> bool {
        let Some(r) = self.replay.take() else {
            return false;
        };
        (self.film, self.star, self.play_from) = r.live;
        (self.film_fx_at, self.tele_at, self.station_gone) = r.shown;
        // Уход станции из записи поверх живых суток не доигрывает: по его концу она пропала бы с экрана.
        self.trans.clear();
        self.gates = r.gates;
        self.follow = r.follow;
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.film_close();
        }
        true
    }

    /// Кадр повтора: конец записи — следующая с первого шага, конец последней — пауза; пульт.
    fn replay_tick(&mut self) {
        let Some(r) = self.replay.as_ref() else {
            return;
        };
        let (idx, paused) = (r.idx, r.paused.is_some());
        if !paused && !self.playing() {
            if idx + 1 < self.hist.len() {
                self.replay_select(idx + 1, true);
            } else {
                self.replay_pause();
            }
        }
        let (idx, playing) = self
            .replay
            .as_ref()
            .map_or((0, false), |r| (r.idx, r.paused.is_none()));
        let day = self.film.as_ref().map_or(0, |f| f.day);
        let count = self.hist.len();
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.film_set(idx, count, day, playing);
        }
    }

    /// Вид один раз — на нынешнее место своего корабля (дробь отброшена); слежение снимается, как при любой ручной
    /// установке.
    pub(super) fn snap_to_me(&mut self) {
        let (_, ships) = self.poses();
        if let Some(p) = self.my_pose(&ships) {
            self.follow = false;
            self.camera.set(p.x.trunc(), p.y.trunc());
            self.camera.begin_follow();
        }
    }

    /// Щелчок по значку сообщения номер `index`: камера на следующую цель
    /// ([`paths::message_next`]); «показанная» — одна на полосу и забывается с её перестройкой. На месте — три кольца, во
    /// время плёнки их нет.
    pub(super) fn message_go(&mut self, index: usize) {
        let Some(m) = self
            .me
            .as_ref()
            .and_then(|me| me.messages.get(index))
            .cloned()
        else {
            return;
        };
        let (planets, ships) = self.poses();
        if (self.planet_ui.as_mut()).is_some_and(|u| u.take_msgs_rebuilt()) {
            self.msg_go = None;
        }
        let (shown, spot) = paths::message_next(self.msg_go, &m, &planets, &ships);
        self.msg_go = shown;
        let Some((x, y)) = spot else {
            return;
        };
        self.follow = false;
        self.camera.set(x.trunc(), y.trunc());
        if !self.film_locks() {
            self.ring_burst(x.trunc(), y.trunc());
        }
    }

    /// Клавиша `C` и кнопка `CenterShip`: в режиме приказов — камера сразу на свой корабль, слежение
    /// снято, три кольца в его точке. На плёнке дня камера не прыгает и колец нет: включаются слежение и «камера
    /// двигается» — со следующего шага она плавно едет к обычной цели плёнки ([`Game::update_camera`]).
    fn center_key(&mut self) {
        if self.screen == Screen::System && self.film_locks() {
            self.follow = true;
            self.cam_moving = true;
            self.log_line("к кораблю: слежение плёнки включено");
            return;
        }
        let follow = self.follow;
        self.snap_to_me();
        // Непрерывные ходы: плёнка и приказы идут вместе — прыжок к кораблю слежения плёнки не меняет.
        if self.flow.on {
            self.follow = follow;
        }
        let (_, ships) = self.poses();
        if self.screen == Screen::System
            && let Some(p) = self.my_pose(&ships)
        {
            self.ring_burst(p.x.trunc(), p.y.trunc());
        }
    }

    /// Три кольца `Bm.SI.2Ring` в точке мира с задержкой нулевого кадра 0, 200, 400 мс.
    fn ring_burst(&mut self, x: f32, y: f32) {
        self.rings_at(x, y, 3);
    }

    /// Кольца `Bm.SI.2Ring` в точке мира с задержками нулевого кадра `delays`, мс.
    fn rings_at(&mut self, x: f32, y: f32, count: i64) {
        self.rings_watch();
        let path = self.db.as_ref().and_then(|d| d.key_path("Bm.SI.2Ring"));
        if let Some(p) = &path {
            self.want("fx:Bm.SI.2Ring", vec![p.clone()]);
        }
        let now = self.clock();
        self.rings.push((x, y, now, count));
        let have = self.art_tex("fx:Bm.SI.2Ring").map(|i| i.1.n);
        self.log_line(&format!(
            "кольца в ({x}, {y}): картинка {}, кадров {have:?}",
            path.as_deref().unwrap_or("не найдена")
        ));
    }

    /// Кольца (слой `IAnim` −8 — перед кораблями и боем), в координатах мира; отыгравшие убираются. Пока картинка не
    /// загружена — не рисуются, но время идёт.
    /// «Вспышка» ремонта корпуса кораблём поддержки: число «+р» как число урона — от точки своего корабля минус (30, 30), за тик (−1, −1), 50 тиков по 18 мс; цвет —
    /// цвет стороны по расе пилота ([`fx::side_color`]).
    fn draw_repair_numbers(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        if self.repair_numbers.is_empty() {
            return;
        }
        let now = self.clock();
        self.repair_numbers
            .retain(|&(_, t0)| (now - t0).div_euclid(18) < 50);
        let Some(me) = self.me.as_ref().map(|m| m.ship) else {
            return;
        };
        let (_, ships) = self.poses();
        let Some(p) = ships.iter().find(|p| p.id == me).copied() else {
            return;
        };
        let [r, g, b] = self
            .scene
            .ships
            .get(&me)
            .map_or([255, 255, 255], |(i, _)| fx::number_color(i));
        let color = rgba(
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
            1.0,
        );
        let (x, y) = self.to_screen(gfx, p.x, p.y);
        for (n, t0) in self.repair_numbers.clone() {
            let shift = -30.0 - ((now - t0).max(0) / 18) as f32;
            self.label(
                gfx,
                out,
                &format!("+{n}"),
                13,
                x + shift,
                y + shift,
                color,
                false,
            );
        }
    }

    /// Кольца снимаются разом при выходе из режима приказов (конец хода, другой экран) и при открытии экрана системы или
    /// окна разговора; поставленные на плёнке доигрывают и после неё. Между сутками перелёта
    /// режима приказов нет.
    fn rings_watch(&mut self) {
        let film = self.film_now();
        let place =
            if self.system_shown().0.is_none() || self.replay.is_some() || self.planet_active() {
                RingPlace::Away
            } else if self.hail_open() {
                RingPlace::Talk
            } else if film {
                RingPlace::Film
            } else {
                RingPlace::Orders
            };
        if !std::mem::replace(&mut self.ring_place, place).keeps(place) {
            self.rings.clear();
        }
    }

    fn draw_rings(&mut self, gfx: &Gfx, out: &mut Vec<Draw>) {
        if self.rings.is_empty() {
            return;
        }
        let now = self.clock();
        let img = self.art_tex("fx:Bm.SI.2Ring");
        let n = img.as_ref().map_or(32, |i| i.1.n);
        self.rings
            .retain(|r| camera::ring_frame(now - r.2, (r.3 - 1) * 200, n).is_some() || now < r.2);
        // Последнее кольцо повторяет движение мыши: подсказка под окном разговора ищется сама.
        if self.rings.is_empty()
            && self.hail_open()
            && let Some(ui) = self.planet_ui.as_mut()
        {
            ui.hail_rings_over();
        }
        if let Some(img) = img {
            for r in &self.rings {
                let sp = self.to_screen(gfx, r.0, r.1);
                for f in camera::ring_frames_at(now - r.2, r.3, n) {
                    self.blit_at(gfx, out, &img, f, sp, 1.0);
                }
            }
        }
    }

    /// `X` / `Z`: камера на ближайшего (`far = false`) или самого дальнего доминатора звезды —
    /// по расстоянию от корабля игрока; доминатор — корабль владельца 5, только те, что в космосе
    /// (есть на плёнке). Слежение за кораблём снимается, как при прокрутке; три кольца `Bm.SI.2Ring` в точке.
    fn snap_to_dominator(&mut self, far: bool) {
        let (_, ships) = self.poses();
        let Some(me) = self.my_pose(&ships) else {
            return;
        };
        let Some(star) = self.star.as_ref() else {
            return;
        };
        let cands: Vec<(u32, f32, f32)> = star
            .ships
            .iter()
            .filter(|s| s.owner == 5)
            .filter_map(|s| {
                ships
                    .iter()
                    .find(|p| p.id == s.id)
                    .map(|p| (p.id, p.x, p.y))
            })
            .collect();
        let pick = camera::pick_by_distance((me.x, me.y), &cands, far);
        let key = if far { "Z" } else { "X" };
        match pick {
            Some((id, x, y)) => {
                self.follow = false;
                self.camera.set(x.trunc(), y.trunc());
                self.ring_burst(x.trunc(), y.trunc());
                self.log_line(&format!(
                    "{key}: камера на доминатора {id} ({}, {}), доминаторов в звезде {}",
                    x.trunc(),
                    y.trunc(),
                    cands.len()
                ));
            }
            None => self.log_line(&format!("{key}: доминаторов в звезде нет")),
        }
    }

    /// Кусок карты галактики 300×225 в масштабе 1:1 с центром на своей звезде, внутри поля карты: форма карты рисуется невидимо ([`crate::screens::planet_ui::PlanetUi::galaxy_preview`]), после снимка её
    /// состояние прежнее, событий карты скриптам нет. В гипере своей звезды нет — снимка нет, ячейка остаётся с анимацией.
    ///
    /// Картинки значков звёзд грузятся в фоне: пока они не пришли (и не `force`) — `None`, снимок на следующем кадре;
    /// `Some(None)` — снимка не будет.
    fn galaxy_piece(&mut self, gfx: &mut Gfx, force: bool) -> Option<Option<mv_media::Rgba>> {
        const W: i32 = 300;
        const H: i32 = 225;
        let Some(m) = self.me.as_ref() else {
            return Some(None);
        };
        if m.hyper_to.is_some() {
            return Some(None);
        }
        let star = m.star;
        let targets = m.jump_targets.clone();
        let (jump_fuel, jump_engine, radar_map, money, debt, free) = (
            m.jump_fuel,
            m.jump_engine,
            m.radar_map,
            m.money,
            m.debt,
            m.free_space,
        );
        let jump = m.landed_on.is_none() && m.docked.is_none();
        let no_jump = m.no_jump;
        let now = self.clock().max(0) as u64;
        let pics = std::collections::HashMap::new();
        let stars = std::mem::take(&mut self.stars);
        let consts = &self.constellations;
        let day = self.day;
        let got = self.planet_ui.as_mut().map(|ui| {
            let g = crate::screens::planet_ui::GalaxyInfo {
                stars: &stars,
                me: Some(star),
                jump_order: m.jump_order,
                targets: &targets,
                jump,
                no_jump,
                moving: m.speed > 0.,
                jump_fuel,
                jump_engine,
                radar_map,
                consts,
                money,
                debt,
                free,
                day,
                planet_pics: &pics,
            };
            // Первый вызов соберёт форму и закажет картинки; снимок — когда они пришли.
            ui.galaxy_preview(true);
            ui.galaxy_draw(gfx, now, &g);
            let ready = force || ui.res().settled();
            let mut draws = vec![];
            if ready {
                draws = ui.galaxy_draw(gfx, now, &g);
            }
            let at = ui.galaxy_piece_rect(W, H);
            ui.galaxy_preview(false);
            (ready, draws, at)
        });
        self.stars = stars;
        let (draws, (x, y)) = match got {
            Some((false, _, _)) => return None,
            Some((true, d, Some(at))) => (d, at),
            _ => return Some(None),
        };
        let piece = gfx
            .render_image(&draws)
            .ok()
            .and_then(|full| image::RgbaImage::from_raw(full.w, full.h, full.px))
            .filter(|full| {
                x >= 0 && y >= 0 && x + W <= full.width() as i32 && y + H <= full.height() as i32
            })
            .map(|full| {
                image::imageops::crop_imm(&full, x as u32, y as u32, W as u32, H as u32).to_image()
            });
        Some(piece.map(|p| mv_media::Rgba {
            w: p.width(),
            h: p.height(),
            px: p.into_raw(),
        }))
    }

    /// Кадр: экран игры и поверх — меню игры, если открыто.
    pub fn draw(&mut self, gfx: &mut Gfx) -> Vec<Draw> {
        // Размер кадра — каждый кадр, на любом экране: по нему ставятся окна, открытые клавишей (F2, F3).
        self.frame_px = gfx.size();
        self.now_ms = self.clock().max(0) as u64;
        self.frame_no += 1;
        self.ready_word(false);
        // После «Применить» меняется поколение настроек. Не ждём следующего пакета состояния,
        // иначе игрок успеет открыть журнал или завершить ход со старым порогом форсажа.
        if self.options_sent.is_some() {
            self.send_game_options();
        }
        // «Масштаб камеры колесом мыши» выключили — масштаб игрока снят.
        if self.wheel_zoomed && !crate::screens::settings::live().camera_zoom {
            self.wheel_zoomed = false;
            self.zoom = 1.0;
        }
        self.double_turn();
        self.sky.next_frame();
        self.death_watch();
        self.sky_watch();
        self.rings_watch();
        if let Some(ui) = &mut self.planet_ui {
            ui.begin_frame(self.now_ms);
        }
        self.scroll_tick(gfx);
        let tt = gfx.measure();
        let mut out = self.draw_screen(gfx);
        gfx.stage(tt, 0);
        // Взлёт из ангара ([`TakeoffHold`]): мир уже в космосе — под шторками стоп-кадр ангара.
        let landed = self
            .me
            .as_ref()
            .is_some_and(|m| m.landed_on.is_some() || m.docked.is_some());
        // Экран системы открывается после планеты и станции: кольца
        // `StarMapCenterView` снимаются.
        if self.rings_landed && !landed {
            self.rings.clear();
            // Взлёт убирает панель оружия.
            self.weapons_open = false;
        }
        self.rings_landed = landed;
        if let Some(h) = self.takeoff_hold.as_mut() {
            h.snap |= !landed;
            if h.snap
                && let Some(t) = self.takeoff_tex
            {
                let (w, hh) = gfx.size();
                out.clear();
                out.push(Draw {
                    tex: t,
                    pipe: Pipe::Sprite,
                    inst: Inst {
                        center: [w / 2.0, hh / 2.0],
                        half: [w / 2.0, hh / 2.0],
                        rot: 0.0,
                        color: [1.0; 4],
                        extra: [0.0; 4],
                        uv: [0.0, 0.0, 1.0, 1.0],
                    },
                });
            }
        }
        if std::mem::take(&mut self.preview_req) {
            self.preview = gfx
                .render_image(&out)
                .ok()
                .and_then(|im| image::RgbaImage::from_raw(im.w, im.h, im.px))
                .map(|im| preview_43(&im));
            self.write_preview();
        }
        // Превью строки «новое сохранение»: тот же снимок партии без меню, сразу окну сохранения.
        if std::mem::take(&mut self.new_preview_req)
            && let Some(img) = gfx
                .render_image(&out)
                .ok()
                .and_then(|im| image::RgbaImage::from_raw(im.w, im.h, im.px))
            && let Some(ui) = self.planet_ui.as_mut()
        {
            let img = preview_43(&img);
            ui.save_new_preview(mv_media::Rgba {
                w: img.width(),
                h: img.height(),
                px: img.into_raw(),
            });
            // Нижняя ячейка той же строки — кусок карты галактики вокруг своей звезды, когда придут её картинки.
            self.map_piece_wait = 1;
        }
        // Кусок карты для превью своего сохранения (`<имя>.map.png`): когда снят — превью пишутся.
        if self.save_map_wait > 0 {
            match self.galaxy_piece(gfx, self.save_map_wait >= MAP_PIECE_FRAMES) {
                None => self.save_map_wait += 1,
                Some(map) => {
                    self.save_map_wait = 0;
                    self.save_map = map.and_then(|m| image::RgbaImage::from_raw(m.w, m.h, m.px));
                    self.write_preview();
                }
            }
        }
        if self.map_piece_wait > 0 {
            match self.galaxy_piece(gfx, self.map_piece_wait >= MAP_PIECE_FRAMES) {
                None => self.map_piece_wait += 1,
                Some(map) => {
                    self.map_piece_wait = 0;
                    if let (Some(map), Some(ui)) = (map, self.planet_ui.as_mut()) {
                        ui.save_new_map(map);
                    }
                }
            }
        }
        // Меню игры — путь к выходу: экран партии под ним пойдёт картинкой сохранения, которое придёт на выходе.
        if self.menu_req && !self.own_server && !self.guest {
            self.exit_shot = gfx
                .render_image(&out)
                .ok()
                .and_then(|im| image::RgbaImage::from_raw(im.w, im.h, im.px))
                .map(|im| {
                    let p = Preview {
                        stem: "AutoSave".into(),
                        img: preview_43(&im),
                        map: None,
                    };
                    (self.day, p)
                });
            self.exit_map_wait = u32::from(self.exit_shot.is_some());
        }
        if self.exit_map_wait > 0 {
            match self.galaxy_piece(gfx, self.exit_map_wait >= MAP_PIECE_FRAMES) {
                None => self.exit_map_wait += 1,
                Some(map) => {
                    self.exit_map_wait = 0;
                    if let Some((_, p)) = self.exit_shot.as_mut() {
                        p.map = map.and_then(|m| image::RgbaImage::from_raw(m.w, m.h, m.px));
                    }
                }
            }
        }
        if std::mem::take(&mut self.menu_req)
            && let Some(ui) = self.planet_ui.as_mut()
        {
            let (w, h) = gfx.size();
            ui.game_menu_open((w as i32, h as i32));
        }
        if std::mem::take(&mut self.rating_req)
            && !self.rating_shown()
            && !self.journal_shown()
            && let (Some(ui), Some(me)) =
                (self.planet_ui.as_mut(), self.me.as_ref().map(|m| m.ship))
        {
            let (w, h) = gfx.size();
            ui.rating_open((w as i32, h as i32), me);
            self.log_line("рейтинг открыт");
            let _ = self.cmd.send(ClientMsg::Rating);
        }
        // Раскрыта строка рейнджера без лица — лицо ставит мир при первом показе портрета.
        if let Some(ship) = self
            .planet_ui
            .as_mut()
            .and_then(|ui| ui.rating_face_wanted())
        {
            let _ = self.cmd.send(ClientMsg::RatingFace(ship));
        }
        if std::mem::take(&mut self.journal_req) && !self.journal_shown() {
            let reception = self.me.as_ref().is_some_and(|m| {
                m.docked.is_some()
                    || m.landed_on.is_some_and(|p| {
                        self.star.as_ref().is_some_and(|s| {
                            s.planets
                                .iter()
                                .any(|q| q.id == p && ((0..=4).contains(&q.owner) || q.owner == 7))
                        })
                    })
            });
            if let Some(ui) = self.planet_ui.as_mut() {
                let (w, h) = gfx.size();
                ui.journal_open((w as i32, h as i32), reception);
                self.log_line(&format!("журнал открыт, приём {reception}"));
                self.send(Cmd::JournalOpen);
            }
        }
        if self.guest && self.quick_req.take().is_some() {
            self.guest_load();
        }
        if let Some(slot) = self.quick_req.take()
            && let Some(ui) = self.planet_ui.as_mut()
        {
            let (w, h) = gfx.size();
            ui.quick_load((w as i32, h as i32), slot);
        }
        let now = self.clock().max(0) as u64;
        if let Some(p) = self.intro_req.take()
            && let Some(ui) = self.planet_ui.as_mut()
        {
            let (w, h) = gfx.size();
            ui.intro_open((w as i32, h as i32), &p);
            self.audio.menu(ui.base_music());
            self.audio.mood(crate::audio::Mood::Menu);
        }
        if std::mem::take(&mut self.load_req)
            && let Some(ui) = self.planet_ui.as_mut()
        {
            let (w, h) = gfx.size();
            // Вид фона: «Загрузить» выбрало его заново, быстрая загрузка — выбранный последним.
            let style = crate::screens::jump::last_style();
            ui.game_load_open((w as i32, h as i32), style);
            self.audio.hush();
        }
        // «Взлёт» из ангара: приказ уходит сразу, шторки мода — когда сутки
        // посчитаны ([`TakeoffHold`], `takeoff_screen`). Повторное нажатие, пока ждём, не шлётся.
        if let Some(request) = self.takeoff_req.take()
            && self.takeoff_hold.is_none()
        {
            let snapshot = self.panels
                && self
                    .planet_ui
                    .as_ref()
                    .is_some_and(|ui| request.hold(ui.screen_name()));
            if snapshot && let Ok(im) = gfx.render_image(&out) {
                self.takeoff_tex = Some(match self.takeoff_tex {
                    Some(t) => gfx.update(t, &im),
                    None => gfx.upload(&im),
                });
                self.takeoff_hold = Some(TakeoffHold {
                    seed: self.day,
                    snap: false,
                    closing: false,
                });
            }
            match request {
                TakeoffRequest::Button => self.act(Action::TakeOff),
                TakeoffRequest::StationAnswer => {
                    self.log_line("взлёт из разговора — готов");
                    self.send(Cmd::Ready(true));
                }
            }
        }
        let world = self.me.is_some();
        let sent = self.upload.as_ref().and_then(|w| w.sent());
        if self
            .planet_ui
            .as_mut()
            .is_some_and(|ui| ui.game_load_tick(now, world, sent))
        {
            self.load_music();
            self.log_line("загрузка сейва: экран снят");
        }
        self.takeoff_screen(gfx, now);
        self.death_screen(gfx);
        self.jump_screen(gfx, now);
        self.script_video_screen(now);
        self.goods_loop_tick();
        self.ship_loop_tick();
        self.ping_tick();
        // Небо звезды за военной базой (`station::star_backdrop`): номер неба текущей звезды. Идёт ли плёнка — `IsFilm`
        // кода своего окна мода (W173).
        let film_on = self.playing();
        if let Some(u) = self.planet_ui.as_mut() {
            u.star_bg = self.star.as_ref().map(|s| s.bg);
            u.film_on = film_on;
        }
        self.save_loop_tick();
        self.probe_loop_tick();
        self.music_tick();
        let ready = self.me.is_some();
        let stage = self
            .intro_stage
            .as_ref()
            .map(|s| s.load(std::sync::atomic::Ordering::Relaxed));
        let intro = self.planet_ui.as_mut().map(|ui| {
            let lit = ui.intro_lit();
            ui.intro_tick(now, ready, stage);
            (lit, ui.intro_lit(), ui.take_intro_closed())
        });
        if let Some((was, lit, closed)) = intro {
            // Новый этап вступления — в журнал (проверка этапов генерации без снимков).
            if let Some(n) = lit
                && lit != was
            {
                self.log_line(&format!(
                    "вступление: зажжено {n} из 8 (генератор — {stage:?}, партия пришла: {ready})"
                ));
            }
            if closed {
                self.place_music();
                self.log_line("вступление закрыто");
            }
        }
        let mut sounds = Vec::new();
        // Бой аркады партии — поверх всего: формы игры над ним не рисуются (в гипере — экран перелёта `ML.Jump`,
        // он открыт всё время боя в дыре).
        let arcade = self.arcade.is_some() || self.transit.is_some();
        // Табло партии — поверх экрана перелёта.
        let board_last = self.jump_only();
        if arcade {
            self.flow_at = None;
            self.flow_bar.cancel();
        }
        if !arcade && !board_last {
            self.draw_board(gfx, &mut out);
            self.draw_flow_bar(gfx, &mut out);
            self.draw_chat(gfx, &mut out);
        }
        if !arcade
            && self
                .planet_ui
                .as_ref()
                .is_some_and(|ui| ui.rating_shown() || ui.journal_shown())
        {
            // Под окном — снимок экрана на первом кадре окна: дальше экран под ним
            // не движется, хотя логика идёт.
            freeze_background(
                gfx,
                &mut out,
                &mut self.overlay_tex,
                &mut self.overlay_frozen,
                crate::screens::settings::live().bg_gray,
            );
            let now = self.clock().max(0) as u64;
            let space = !self.planet_here();
            // В журнале и рейтинге нижняя панель остаётся цветной поверх снимка.
            let panel = if !space || crate::screens::settings::live().bg_gray {
                self.planet_ui
                    .as_mut()
                    .map(|ui| ui.bottom_panel_draw(gfx, now, space))
                    .unwrap_or_default()
            } else {
                vec![]
            };
            Self::dim_under_overlay(gfx, &mut out, !panel.is_empty());
            out.extend(panel);
        }
        if !arcade
            && let Some(ui) = self.planet_ui.as_mut()
            && ui.rating_shown()
        {
            let (d, s) = ui.rating_draw(gfx, now);
            out.extend(d);
            sounds.extend(s);
        }
        if !arcade
            && let Some(ui) = self.planet_ui.as_mut()
            && ui.journal_shown()
        {
            let (d, s) = ui.journal_draw(gfx, now);
            out.extend(d);
            sounds.extend(s);
        }
        if !arcade
            && let Some(ui) = self.planet_ui.as_mut()
            && ui.game_menu_shown()
        {
            // Под меню игры и окном сохранения экран темнее: вдвое, с экрана планеты окно
            // сохранения — вчетверо ([`PlanetUi::shade_under`]). Под ними не живой экран, а стоп-кадр: снят на первом
            // кадре открытого меню и держится, пока оно открыто (логика экрана идёт как шла, не видна только картинка).
            if let Some(a) = ui.shade_under() {
                // «Затенять задний план» выключено — стоп-кадр без затенения.
                let a = if crate::screens::settings::live().bg_shade {
                    a
                } else {
                    0.0
                };
                let (w, h) = gfx.size();
                freeze_background(
                    gfx,
                    &mut out,
                    &mut self.freeze_tex,
                    &mut self.frozen,
                    crate::screens::settings::live().bg_gray,
                );
                Self::rect(gfx, &mut out, 0.0, 0.0, w, h, [0.0, 0.0, 0.0, a]);
            } else {
                self.frozen = false;
            }
            let (d, s) = ui.game_menu_draw(gfx, now);
            out.extend(d);
            sounds.extend(s);
        }
        if self.cheat_over()
            && let Some(ui) = self.planet_ui.as_mut()
        {
            out.extend(ui.cheat_draw(gfx, now));
        }
        // Код интерфейса модов (протокол 139): события элементов штатных экранов — серверу командами (события своего
        // окна мода — ответами ниже).
        let ui_code = self
            .planet_ui
            .as_mut()
            .map(|u| u.take_ui_code())
            .unwrap_or_default();
        for e in ui_code {
            let film = self.playing();
            let hand = if e.form == "Ship" {
                self.planet_ui
                    .as_ref()
                    .map(|u| u.ship_hand())
                    .unwrap_or_default()
            } else {
                Default::default()
            };
            self.send(Cmd::UiCode {
                hand,
                form: e.form,
                node: e.node,
                kind: e.kind,
                key: e.key,
                keymod: e.keymod,
                film,
            });
        }
        // Ответы на окна скриптов (протокол 124) — серверу.
        let answers = self
            .planet_ui
            .as_mut()
            .map(|u| u.take_script_answers())
            .unwrap_or_default();
        let answered = !answers.is_empty();
        for (id, a) in answers {
            self.send_script_answer(id, a);
        }
        self.script_asks_check();
        if answered && self.child_menu.is_some() && self.child_menu_fence.is_none() {
            let t = self.anim_start.elapsed().as_millis() as u64;
            self.child_menu_fence = Some(t);
            let _ = self.cmd.send(ClientMsg::Ping {
                t,
                rtt: self.ping_rtt,
                idle: None,
            });
        }
        self.script_turn_tick();
        if !arcade && board_last {
            self.draw_board(gfx, &mut out);
            self.draw_flow_bar(gfx, &mut out);
            self.draw_chat(gfx, &mut out);
        }
        // Шторки мода — ближе всего на экране (панель загрузки, глубина −1000).
        if !arcade && let Some(ui) = self.planet_ui.as_mut() {
            let system = self.screen == Screen::System && !landed;
            out.extend(ui.shutters_draw(gfx, now, system));
        }
        // Объявление сервера — на любом экране.
        self.draw_announce(gfx, &mut out);
        // Отчёт об ошибке: язычок, окно, уведомление — поверх экранов игры.
        self.draw_bug(gfx, &mut out);
        // Уведомления о достижениях — поверх всех экранов, и в бою аркады.
        if let Some(ui) = self.planet_ui.as_mut() {
            out.extend(ui.ach_toasts_draw(gfx, now));
        }
        // Обрыв связи посреди партии — окно-сообщение игры поверх всего.
        if !arcade {
            self.draw_rescue(gfx, &mut out);
        }
        self.draw_lost(gfx, &mut out);
        self.draw_close_soon(gfx, &mut out);
        // Рейтинг и журнал закрыты — снимок под ними сброшен.
        if !self
            .planet_ui
            .as_ref()
            .is_some_and(|ui| ui.rating_shown() || ui.journal_shown())
        {
            self.overlay_frozen = false;
        }
        // Меню закрыто — стоп-кадр сброшен (следующее открытие снимет новый).
        if !self
            .planet_ui
            .as_ref()
            .is_some_and(|ui| ui.game_menu_shown() && ui.shade_under().is_some())
        {
            self.frozen = false;
        }
        for p in sounds {
            self.audio.play(&p);
        }
        out
    }

    fn dim_under_overlay(gfx: &Gfx, out: &mut Vec<Draw>, own_panel: bool) {
        // «Затенять задний план» выключено — снимок как есть.
        if !crate::screens::settings::live().bg_shade {
            return;
        }
        let (w, h) = gfx.size();
        let hh = if own_panel { h } else { (h - 48.0).max(0.0) };
        Self::rect(gfx, out, 0.0, 0.0, w, hh, [0.0, 0.0, 0.0, 0.5]);
    }

    /// Прежний экран под экраном корабля или торговлей в космосе — вид системы, бой аркады, карта перелёта:
    /// серый и вдвое темнее по настройкам.
    fn ship_backdrop(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let live = crate::screens::settings::live();
        if live.bg_gray {
            freeze_background(gfx, out, &mut self.ship_back, &mut self.ship_frozen, true);
        } else {
            self.ship_frozen = false;
        }
        let (w, h) = gfx.size();
        // При торговле без затенения темнит слой самой формы.
        if live.bg_shade {
            Self::rect(gfx, out, 0.0, 0.0, w, h, [0.0, 0.0, 0.0, 0.5]);
        }
    }

    /// Гибель игрока: после плёнки дня и взрыва своего корабля ([`Game::death_film`]) — экран
    /// `ML.GameEnd`; «Далее» — `Cmd::Respawn`, «Загрузить» — окно загрузки; воскрес — экран снят. Музыка экрана —
    /// `Loss`.
    fn death_screen(&mut self, gfx: &Gfx) {
        // Раса — пока корабль виден (после гибели его в звезде нет).
        if let Some(r) = self.me.as_ref().and_then(|m| {
            let s = self.star.as_ref()?.ships.iter().find(|s| s.id == m.ship)?;
            s.graph.split('.').nth(1).map(str::to_string)
        }) {
            self.race_seen = Some(r);
        }
        let dead = self.me.as_ref().and_then(|m| m.dead);
        let end = self.me.as_ref().and_then(|m| m.game_end.clone());
        let film = self.death_film(
            end.as_ref()
                .and_then(|e| u32::try_from(e.day).ok())
                .or(dead)
                .unwrap_or(self.day),
        );
        if let Some(e) = end.as_ref().filter(|e| e.reason == mv_server::CHEAT_WIN) {
            if !film {
                self.cheat_win(e);
            }
            return;
        }
        let mut log = Vec::new();
        let mut place = false;
        let Some(ui) = self.planet_ui.as_mut() else {
            return;
        };
        // Окно загрузки отменено: экран — заново, с начала текста, новым вариантом и записью в «Рекорды» (та же строка).
        if self.end_load && !ui.save_win_shown() {
            self.end_load = false;
            ui.end_close();
            self.end_for = None;
            self.end_game_shown = false;
        }
        // Конец игры: у всех игроков, после плёнки суток; музыка — `Win` при победе.
        if let Some(e) = end.as_ref()
            && !self.end_game_shown
            && !film
        {
            let (w, h) = gfx.size();
            let race = self.race_seen.clone().unwrap_or_default();
            let day = u32::try_from(e.day).unwrap_or(self.day);
            ui.end_open(
                (w as i32, h as i32),
                &self.name,
                "",
                &race,
                day,
                Some(e),
                (0, false),
                &[],
            );
            self.end_game_shown = true;
            // Запись результата в «Рекорды» — при показе экрана.
            log.extend(e.score.as_ref().map(|s| score_line(ui, s)));
            let win = crate::screens::game_end::is_win(Some(e));
            self.audio
                .menu(ui.music_of(if win { "Win" } else { "Loss" }));
            self.audio.mood(crate::audio::Mood::Menu);
            log.push(format!(
                "экран конца игры: причина {}, победа {win}",
                e.reason
            ));
        }
        match dead {
            _ if self.end_game_shown => {}
            Some(_)
                if self
                    .me
                    .as_ref()
                    .and_then(|m| m.death_status.as_ref())
                    .is_some_and(|s| !s.can_respawn && !s.capsule_star.is_empty()) =>
            {
                if ui.end_shown() {
                    ui.end_close();
                }
                self.end_for = None;
            }
            Some(d) if self.end_for != Some(d) && !film => {
                let (w, h) = gfx.size();
                let race = self.race_seen.clone().unwrap_or_default();
                let death = self.me.as_ref().map_or((0, false), |m| m.death);
                let planet = self
                    .me
                    .as_ref()
                    .map(|m| m.death_planet.clone())
                    .unwrap_or_default();
                let factions = self
                    .me
                    .as_ref()
                    .map(|m| m.death_factions.clone())
                    .unwrap_or_default();
                ui.end_open(
                    (w as i32, h as i32),
                    &self.name,
                    &planet,
                    &race,
                    d,
                    None,
                    death,
                    &factions,
                );
                self.end_for = Some(d);
                self.audio.menu(ui.music_of("Loss"));
                self.audio.mood(crate::audio::Mood::Menu);
                log.push(format!("экран гибели (сутки {d})"));
            }
            None if ui.end_shown() => {
                ui.end_close();
                self.end_for = None;
                place = true;
                log.push("воскрешение: экран гибели снят".to_string());
            }
            _ => {}
        }
        // Штраф партии и капсула — строки экрана гибели; капсулу везут — «Далее» скрыта.
        if !self.end_game_shown
            && ui.end_shown()
            && let Some(m) = self.me.as_ref()
            && let Some(d) = m.death_status.as_ref()
        {
            ui.end_status(
                crate::screens::game_end::status_lines(d, m.money, m.debt),
                !d.can_respawn,
            );
        }
        if self.guest && ui.end_shown() {
            ui.end_no_load();
        }
        let out = ui.take_end_out();
        if out == Some(crate::screens::game_end::Out::Load) && self.guest {
            ui.notice((self.frame_px.0 as i32, self.frame_px.1 as i32), GUEST_LOAD);
        } else if out == Some(crate::screens::game_end::Out::Load) {
            ui.load_open((self.frame_px.0 as i32, self.frame_px.1 as i32));
            self.end_load = ui.save_win_shown();
            log.push("экран гибели: загрузить".to_string());
        }
        for l in log {
            self.log_line(&l);
        }
        if place {
            self.place_music();
        }
        if out == Some(crate::screens::game_end::Out::Next) && self.end_game_shown {
            // «Далее» после конца игры: причина ≤ 4 — «Рекорды», иначе — «Об авторах» с возвратом в «Рекорды».
            let reason = self
                .me
                .as_ref()
                .and_then(|m| m.game_end.as_ref())
                .map_or(0, |e| e.reason);
            let about = reason > 4;
            self.log_line(if about {
                "экран конца игры: далее — «Об авторах», затем «Рекорды»"
            } else {
                "экран конца игры: далее — «Рекорды»"
            });
            self.end_menu = Some(about);
            self.exit_to_menu = true;
        } else if out == Some(crate::screens::game_end::Out::Next) {
            self.log_line("экран гибели: далее — воскрешение");
            self.send(Cmd::Respawn);
        }
    }

    /// Ролик заявки скрипта: сервер ждёт его
    /// у этого игрока (`MeView.video`) — на весь экран поверх всего, музыка — категория заявки; конец ролика —
    /// `VideoDone { shown: true }` и музыка места; видео выключено в настройках, нет файла или декодера —
    /// `shown: false` сразу. Прерван (любая клавиша, любая кнопка мыши) — как показан.
    fn script_video_screen(&mut self, now: u64) {
        let req = self.me.as_ref().and_then(|m| m.video.clone());
        // Одна заявка видна много кадров. Запоминаем её и без форм, чтобы вернуть один отказ.
        let fresh = req.is_some() && self.video_for != req;
        self.video_for = req;
        let skip = std::mem::take(&mut self.video_skip);
        let Some(ui) = self.planet_ui.as_mut() else {
            if fresh {
                self.send(Cmd::VideoDone { shown: false });
            }
            return;
        };
        let mut log = Vec::new();
        let mut done = false;
        let mut refused = false;
        if fresh && let Some(r) = self.video_for.as_ref() {
            if ui.script_video_open(&r.file, &r.music) {
                log.push(format!("ролик заявки: {} (музыка {})", r.file, r.music));
            } else {
                log.push(format!("ролик заявки: {} не открылся — не показан", r.file));
                refused = true;
            }
        }
        let ship_film = ui.ship_film_playing();
        if ui.script_video_tick(now, skip) {
            log.push(
                if skip {
                    "ролик заявки прерван"
                } else {
                    "ролик заявки кончился"
                }
                .to_string(),
            );
            done = true;
        }
        let cue = ui.script_video_take_cue();
        if let Some(cue) = cue {
            self.audio.track(cue);
        }
        for l in log {
            self.log_line(&l);
        }
        // Отказ — сразу, и пока идёт «синодиск» экрана корабля: сервер ждёт ответа на заявку, а не конца чужого ролика.
        if refused {
            self.send(Cmd::VideoDone { shown: false });
        }
        if done {
            if !ship_film {
                self.send(Cmd::VideoDone { shown: true });
            }
            self.place_music();
        }
    }

    /// Перелёт: ушёл в гипер (после плёнки дня) — экран `ML.Jump`; в гипере «готов» каждые сутки
    /// сам, если сутки не ведёт сервер многодневным перелётом (протокол 50: иначе «готов» опаздывал к уже идущим
    /// суткам и запускал лишние после прихода); прилетел — полоса до конца, экран снят.
    fn jump_screen(&mut self, gfx: &Gfx, now: u64) {
        // Экран квеста — поверх: панель ждёт его конца, плёнка прилёта — тоже.
        let quest = self.quest.is_some();
        if self
            .planet_ui
            .as_mut()
            .is_some_and(|ui| ui.jump_yield(quest))
        {
            if self.arrival_behind_panel() {
                self.play_from = self.clock();
            }
            return;
        }
        // Перелёт с военной базой (протокол 75) — тот же экран: игрок пристыкован, база летит, сутки идут сами.
        let flying = self
            .me
            .as_ref()
            .is_some_and(|m| (m.hyper_to.is_some() || m.wb_flight) && m.dead.is_none());
        let film_key = if flying { self.wb_film.take() } else { None };
        let film = self.playing();
        let in_hyper = self.me.as_ref().is_some_and(|m| m.hyper_to.is_some());
        let hold = if in_hyper { self.leaving_film() } else { film };
        let day = self.day;
        let soft = self.in_flight();
        let space_load = (!flying).then(|| {
            let total = self.requests.saturating_sub(self.arrival_req_mark) as usize;
            (total, self.space_waiting().min(total))
        });
        // Вид фона: дыра и перелёт со станцией — группа 2, обычный прыжок — 1.
        let ride = self.me.as_ref().is_some_and(|m| m.wb_flight);
        let group = if self.hyper_hole || ride { 2 } else { 1 };
        if self.arrival_behind_panel() {
            self.play_from = self.clock();
        }
        let Some(ui) = self.planet_ui.as_mut() else {
            return;
        };
        let mut opened = false;
        let trace = crate::turn_bench::active();
        let open_at = trace.then(Instant::now);
        if flying && !hold && !ui.jump_shown() && self.arcade.is_none() && self.hail.is_none() {
            let (w, h) = gfx.size();
            match film_key.as_deref() {
                Some(k) if !k.is_empty() => ui.jump_open_film((w as i32, h as i32), day, k),
                _ => ui.jump_open((w as i32, h as i32), day, group),
            }
            opened = true;
        }
        let closed = ui.jump_tick(now, flying, space_load);
        if let Some(at) = open_at
            && (opened || closed || (!flying && ui.jump_shown()))
        {
            let (total, left) = space_load.unwrap_or_default();
            eprintln!(
                "turn_panel day={day} us={} open={opened} close={closed} tick_us={} total={total} left={left}",
                crate::turn_bench::us(),
                at.elapsed().as_micros()
            );
        }
        // Ролик перелёта со станцией: музыка ролика сразу, его конец — обрыв; пока он идёт, ход перелёта не
        // начинается — «готов» не шлётся.
        let video = ui.jump_film_playing();
        if let Some(cue) = ui.jump_take_cue() {
            self.log_line(&format!("перелёт: музыка ролика {cue:?}"));
            self.audio.track(cue);
        }
        if opened {
            self.log_line(&format!(
                "перелёт: экран открыт, день {day}, группа фона {group}"
            ));
        }
        if flying && !film && !soft && !video && self.hyper_ready_day != Some(day) {
            self.hyper_ready_day = Some(day);
            self.send(Cmd::Ready(true));
        }
        if closed {
            self.log_line("перелёт: прилёт, экран снят");
        }
    }

    /// Новая игра: показать вступление с именем игрока, пока партия создаётся.
    pub fn intro_start(&mut self, player: &str) {
        self.intro_req = Some(player.to_string());
    }

    /// Загрузка сейва: панель `ML.GameLoad`, пока свой сервер поднимает партию.
    pub fn load_start(&mut self) {
        self.load_req = true;
    }

    /// Без панелей загрузки при взлёте (без окна, автоигра).
    pub fn no_panels(&mut self) {
        self.panels = false;
    }

    /// Взлёт: игрок ушёл с планеты или станции в космос — панель `ML.Load`, вид фона —
    /// заново из группы 0 (`Style1` / `Style2`; у нас — по чётности суток). Из ангара —
    /// сперва шторки мода закрываются поверх стоп-кадра ангара, панель — когда закрылись, вид фона — выбранный при
    /// нажатии.
    fn takeoff_screen(&mut self, gfx: &Gfx, now: u64) {
        let landed = self
            .me
            .as_ref()
            .map(|m| m.landed_on.is_some() || m.docked.is_some());
        let took_off = self.was_landed == Some(true) && landed == Some(false);
        // Посадка и стыковка выбирают вид фона заново.
        if self.was_landed == Some(false) && landed == Some(true) {
            crate::screens::jump::choose_style(0);
        }
        if landed.is_some() {
            self.was_landed = landed;
        }
        let alive = self.me.as_ref().is_some_and(|m| m.dead.is_none());
        let open = took_off && alive && self.panels;
        let day = self.day;
        let left = self.space_waiting();
        let size = {
            let (w, h) = gfx.size();
            (w as i32, h as i32)
        };
        let mut hold = self.takeoff_hold.take();
        if took_off && !alive {
            hold = None;
        }
        let Some(ui) = self.planet_ui.as_mut() else {
            self.takeoff_hold = hold;
            return;
        };
        // Вид фона панели: из ангара — тот, что у шторок.
        let mut panel = None;
        if open {
            match hold.as_mut() {
                Some(h) if ui.shutters_close(size, h.seed, now) => h.closing = true,
                Some(h) => panel = Some(h.seed),
                None => panel = Some(day),
            }
            if panel.is_some() {
                hold = None;
            }
        }
        // Стоп-кадр снят, а взлёта нет (ушли с планеты иначе) — ждать нечего.
        if hold.as_ref().is_some_and(|h| h.snap && !h.closing) {
            hold = None;
        }
        if hold.as_ref().is_some_and(|h| h.closing) && ui.take_shut_takeoff() {
            panel = hold.take().map(|h| h.seed);
        }
        // «Список» панели — картинки, заказанные после последнего кадра на планете (у нас вид системы заказывает их и
        // под закрывающимися шторками): нет таких и ничего не ждёт — панель снята сразу, без кадра, полоса полная.
        let fresh = self.requests - self.req_mark;
        let skip = panel.is_some() && fresh == 0 && left == 0;
        if let Some(seed) = panel {
            ui.space_load_open(size, seed);
            if skip {
                ui.space_load_skip();
            }
        }
        let closed = ui.space_load_tick(now, left);
        let shown = ui.space_load_shown();
        let closing = hold.as_ref().is_some_and(|h| h.closing);
        self.takeoff_hold = hold;
        if landed == Some(true) {
            self.req_mark = self.requests;
        }
        if open && closing {
            self.log_line("взлёт: сутки посчитаны, шторки закрываются");
        }
        if skip {
            self.log_line("взлёт: картинок грузить не нужно — панель снята сразу");
        } else if panel.is_some() {
            self.takeoff_panel = Some((now, left));
            self.log_line(&format!(
                "взлёт: панель загрузки, заказано картинок {fresh}"
            ));
        }
        if let Some((t0, most)) = self.takeoff_panel.as_mut() {
            *most = (*most).max(left);
            if closed {
                let line = format!(
                    "взлёт: панель снята через {} мс, картинок ждала до {most}",
                    now.saturating_sub(*t0)
                );
                self.takeoff_panel = None;
                self.log_line(&line);
            }
        }
        if (shown || self.takeoff_hold.as_ref().is_some_and(|h| h.snap)) && self.replay.is_none() {
            self.play_from = self.clock();
        }
    }

    /// Папка установки и язык — экрану настроек из меню игры.
    pub fn set_game_dir(&mut self, dir: Option<std::path::PathBuf>, lang: &str) {
        self.star_cards = dir
            .as_ref()
            .and_then(|d| Vfs::open_game(d, lang).ok())
            .map(star_card::StarCards::start);
        self.game_dir = dir.clone().map(|d| (d, lang.to_string()));
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.set_game_dir(dir, lang);
        }
    }

    /// Поверх карты системы открылся бой или карта перелёта: отпускания стрелки и правой кнопки до неё не дойдут.
    fn release_view(&mut self) {
        self.arrows = [false; 4];
        self.drag = None;
        self.radar_drag = false;
    }

    /// Бой аркады партии начался (`ArcadeStart`): экран боя поверх игры; участник в автоигре — автопилот и «вперёд».
    /// Нет папки игры или арена не открылась — боя на экране нет (сервер ведёт его и без нас).
    fn arcade_start(&mut self, s: mv_proto::ArcadeStart) {
        self.release_view();
        let me = self.me.as_ref().map(|m| m.player);
        let mine = me.is_some_and(|p| s.participants.contains(&p));
        self.arcade_mine = mine;
        let owner = self
            .players
            .iter()
            .find(|p| p.id == s.owner)
            .map_or_else(|| s.owner.to_string(), |p| p.name.clone());
        self.log_line(&format!(
            "бой аркады №{}: владелец {owner}, {}, противников {}, арена {}",
            s.battle,
            if mine {
                "участник"
            } else {
                "смотрю"
            },
            s.foes.len(),
            s.map_file
        ));
        let Some((dir, lang)) = self.game_dir.clone() else {
            self.log_line("бой аркады: нет папки игры — экрана боя нет");
            return;
        };
        let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
        match crate::arcade_view::ArcadeView::open_net(
            &dir,
            &lang,
            &s,
            me.unwrap_or(u32::MAX),
            size,
            self.audio.clone(),
        ) {
            Ok(mut v) => {
                if let Some(player) = &self.me {
                    v.set_scanner(&player.artifacts);
                    v.set_hull(player);
                }
                if mine && self.autoplay.is_some() {
                    v.net_autoplay();
                    self.log_line("автоигра: бой аркады — автопилот и «вперёд»");
                }
                self.arcade_loading = mine;
                self.arcade = Some(Box::new(v));
                self.transit_auto = (false, false);
            }
            Err(e) => self.log_line(&format!("бой аркады: экран не открылся: {e:#}")),
        }
    }

    /// Кадр боя аркады: экран боя, свои вводы — серверу; итог показан — экран снят, музыка обстановки.
    fn arcade_frame(&mut self, gfx: &mut Gfx) -> Vec<Draw> {
        // Экран корабля поверх боя: закрыт — серверу, орудия соберутся заново.
        if self.arcade_ship && !self.space_ship {
            self.arcade_ship_close();
        }
        let pale = self.live_blind();
        let Some(v) = self.arcade.as_mut() else {
            return Vec::new();
        };
        v.pale_ships = pale;
        let mut out = v.draw(gfx);
        if std::mem::take(&mut self.arcade_loading)
            && let Some(battle) = v.net_battle()
        {
            let _ = self.cmd.send(ClientMsg::ArcadeLoaded(battle));
        }
        let pace = v.net_pace();
        if let Some(line) = pace {
            self.log_line(&line);
        }
        let Some(v) = self.arcade.as_mut() else {
            return out;
        };
        if v.take_leave_party() {
            if let Some(why) = self.leave_refusal() {
                // Окно игры под боем не видно — сообщение показывает сам бой.
                if let Some(v) = self.arcade.as_mut() {
                    v.tell(why);
                }
            } else {
                self.game_menu_out(Some(crate::screens::game_menu::Out::Exit));
            }
            return out;
        }
        let battle = v.net_battle().unwrap_or(0);
        if v.take_ship_req() && !self.arcade_ship {
            self.log_line(&format!("→ экран корабля в бою №{battle}"));
            let _ = self.cmd.send(ClientMsg::ArcadeShip { battle, open: true });
            self.arcade_ship = true;
            self.space_ship = true;
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.close();
            }
        }
        let cover = self.cheat_over();
        let Some(v) = self.arcade.as_mut() else {
            return out;
        };
        v.cover = cover;
        if let Some(open) = v.take_asked() {
            self.log_line(&format!(
                "→ вопрос поверх боя №{battle}: {}",
                if open { "открыт" } else { "закрыт" }
            ));
            let _ = self.cmd.send(ClientMsg::ArcadeAsk { battle, open });
        }
        let Some(v) = self.arcade.as_mut() else {
            return out;
        };
        let sends = v.net_take_out();
        let report = v.quit().then(|| v.net_report());
        for (tick, input) in sends {
            self.log_line(&format!("→ ввод боя №{battle} к такту {tick}: {input:?}"));
            let _ = self.cmd.send(ClientMsg::ArcadeInput {
                battle,
                tick,
                input,
            });
        }
        if let Some(r) = report {
            if self.arcade_ship {
                self.arcade_ship = false;
                self.space_ship = false;
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.close();
                }
            }
            // Выход из своего боя аркады убирает панель оружия.
            if self.arcade_mine {
                self.weapons_open = false;
            }
            self.arcade = None;
            self.log_line(&format!("бой аркады №{battle}: экран снят; {r}"));
            // На карте перелёта играет та же музыка, что в бою.
            match self.transit_next.take() {
                Some(map) => self.transit_open(Some(map)),
                None => self.place_music(),
            }
        }
        // Экран корабля поверх боя.
        if self.arcade.is_some() && self.arcade_ship {
            self.ship_backdrop(gfx, &mut out);
            out.extend(self.draw_planet(gfx));
            return out;
        }
        self.ship_frozen = false;
        // Разговор Келлера посреди боя — окно `ML.Talk` поверх боя.
        if self.arcade.is_some() && self.hail_open() {
            let now = self.clock().max(0) as u64;
            let talk = self.hail.as_ref().map(crate::screens::talk::from_hail);
            if let Some(ui) = self.planet_ui.as_mut() {
                out.extend(ui.hail_draw(gfx, now, talk.as_ref(), None));
            }
        }
        // Звуки окна — тем же кадром, как у вида системы, и после его закрытия: щелчок по ответу
        // закрывает окно раньше следующего кадра. Иначе они копились до конца боя и звучали разом.
        if let Some(ui) = self.planet_ui.as_mut() {
            for p in ui.take_sounds() {
                self.audio.play(&p);
            }
        }
        out
    }

    /// Имя игрока по номеру (нет — номер).
    fn player_name(&self, id: mv_proto::PlayerId) -> String {
        self.players
            .iter()
            .find(|p| p.id == id)
            .map_or_else(|| id.to_string(), |p| p.name.clone())
    }

    /// Планетарный бой начался (`RobotStart`): свой — задание и процесс MatrixGame; чужой —
    /// «идёт бой у <игрок>», сутки ждут. Автоигра — победа без боя; модуля боя нет или не запустился — итог 0
    /// («ничего»), чтобы сутки партии не встали.
    /// Согласие на планетарный бой. Второе, пока сервер ждёт напарников, а бой собирается или идёт, не шлётся: он ответил
    /// бы «правительство не предлагает этого задания».
    fn robot_take(&mut self, support: u8) {
        let going = self.robot.is_some() || self.robot_room.is_some();
        if !going && self.robot_asking().is_none() {
            self.robot_gov_pending = false;
            self.robot_asked = Some(Instant::now());
            self.send(Cmd::RobotTake { support });
        }
    }

    /// Номер планетарного боя, окно которого у этого игрока ещё не отдало итог.
    fn robot_battle(&self) -> Option<u32> {
        (self.robot.as_ref().map(|(s, ..)| s.battle))
            .or_else(|| self.robot_room.as_ref().map(|(s, ..)| s.battle))
            .or_else(|| self.robot_crash.as_ref().map(|r| r.battle))
    }

    /// Планетарный бой — новой игре, которая входит в ту же партию после обрыва связи; она заберёт его
    /// [`Game::robot_in`].
    pub fn robot_out(&mut self) -> RobotKeep {
        let mut crash = self.robot_crash.take();
        if let Some(c) = &mut crash {
            c.asked = false;
        }
        RobotKeep {
            crash,
            robot: self.robot.take(),
            room: self.robot_room.take(),
            lobby: self.robot_lobby.take(),
            spect: std::mem::take(&mut self.robot_spect),
        }
    }

    pub fn robot_in(&mut self, k: RobotKeep) {
        (self.robot_crash, self.robot, self.robot_room) = (k.crash, k.robot, k.room);
        (self.robot_lobby, self.robot_spect) = (k.lobby, k.spect);
    }

    /// Сколько уже ждём начала взятого боя; срок ответов напарников (`JOIN_WAIT` сервера — 30 с) с запасом вышел — не ждём.
    fn robot_asking(&self) -> Option<std::time::Duration> {
        self.robot_asked
            .map(|t| t.elapsed())
            .filter(|t| self.robot_wait.is_some() || *t < std::time::Duration::from_secs(40))
    }

    fn robot_start(&mut self, s: Box<mv_proto::RobotStart>) {
        if self.robot_wait.is_none() || self.me.as_ref().is_some_and(|m| m.player == s.owner) {
            self.robot_wait = None;
            self.robot_asked = None;
        }
        let owner = self.player_name(s.owner);
        self.log_line(&format!(
            "планетарный бой №{}: владелец {owner}, вход {}, карта {} {}, раса {}, сложность {:02}",
            s.battle, s.entry, s.map_id, s.map_file, s.race, s.difficulty
        ));
        self.robot_spect = false;
        let me = self.me.as_ref().map(|m| m.player);
        let mine = me == Some(s.owner);
        // Стороны людей: кооператив — все за сторону 1, PvP — случайные стороны карты комплекта; без места
        // — зритель.
        let plan: Vec<Option<i32>> = match &s.net {
            Some(n) => {
                let sides = crate::screens::robot_battle::kit(
                    self.game_dir.as_ref().map(|(d, _)| d.as_path()),
                )
                .ok()
                .and_then(|k| k.map(&s.map_file).map(|m| m.sides.clone()))
                .unwrap_or_default();
                crate::matrixnet::party::battle_plan(&sides, n.players.len(), n.pvp, n.seed)
            }
            None => Vec::new(),
        };
        // Вошедший после начала — зритель: места в раскладке у него нет.
        let my_index = s.net.as_ref().and_then(|n| {
            me.and_then(|m| {
                n.players
                    .iter()
                    .position(|&p| p == m)
                    .or_else(|| n.watchers.contains(&m).then_some(usize::MAX))
            })
        });
        let seat = my_index.and_then(|i| plan.get(i).copied().flatten());
        let seated = plan.iter().flatten().count() as u32;
        // Общий бой: игрок боя — в том же бою MatrixNet; хост боя поднимает порт, прочие
        // входят на него.
        let mut role = s
            .net
            .as_ref()
            .filter(|n| me.is_some_and(|m| n.players.contains(&m) || n.watchers.contains(&m)))
            .map(|n| self.robot_role(n, me, seat.unwrap_or(1), seated));
        if !mine && role.is_none() {
            self.status = format!("Идёт планетарный бой у {owner}: сутки ждут.");
            return;
        }
        if self.autoplay.is_some() {
            if mine {
                self.robot_result(s.battle, 3, [0; 6], "автоигра — победа без боя");
            } else {
                self.robot_skip(&s, 0);
            }
            return;
        }
        if let Some(r) = &role {
            self.log_line(&format!("планетарный бой №{}: сеть — {r:?}", s.battle));
        }
        let name = self.name.clone();
        // Места боя для портретов: общий бой — все его игроки, свой — только свой.
        let ids: Vec<mv_proto::PlayerId> = match (&s.net, role.is_some()) {
            (Some(n), true) => n.players.clone(),
            _ => me.into_iter().collect(),
        };
        let seats: Vec<crate::screens::robot_battle::Seat> = ids
            .iter()
            .filter_map(|id| self.players.iter().find(|p| p.id == *id))
            .map(|p| crate::screens::robot_battle::Seat {
                name: p.name.clone(),
                race: p.race,
                face: p.face,
            })
            .collect();
        // Через сервер MatrixNet (протокол 141): сперва комната, процесс боя — по её `START`. Комнаты не будет —
        // владелец бьётся один (сутки партии не встанут), гость ждёт итога владельца.
        if let Some(n) = s
            .net
            .as_ref()
            .filter(|n| !n.matrixnet.is_empty() && role.is_some())
        {
            let made =
                crate::screens::robot_battle::kit(self.game_dir.as_ref().map(|(d, _)| d.as_path()))
                    .and_then(|k| {
                        crate::matrixnet::party::PartyRoom::new(
                            &k,
                            &name,
                            n,
                            mine,
                            &s.map_file,
                            my_index.unwrap_or(0),
                            Instant::now(),
                        )
                    });
            match made {
                Ok(room) => {
                    self.log_line(&format!(
                        "планетарный бой №{}: комната «{}» на сервере MatrixNet {}",
                        s.battle, n.room, n.matrixnet
                    ));
                    self.status = format!(
                        "Планетарный бой: собираемся в комнате на сервере MatrixNet {}...",
                        n.matrixnet
                    );
                    self.robot_room = Some((s, seats, room));
                    return;
                }
                Err(e) if mine => {
                    self.log_line(&format!(
                        "планетарный бой №{}: комнаты MatrixNet не будет ({e}) — бой без партии",
                        s.battle
                    ));
                    role = None;
                }
                Err(e) => {
                    self.log_line(&format!(
                        "планетарный бой: не вошёл в комнату боя {owner}: {e}"
                    ));
                    self.status = format!("Идёт планетарный бой у {owner}: войти не вышло ({e}).");
                    self.robot_notice(&format!(
                        "Войти в планетарный бой у игрока {owner} не вышло: {e}."
                    ));
                    self.robot_skip(&s, 0);
                    return;
                }
            }
        }
        // Прямой бой (без сервера MatrixNet) зрителей не принимает: без места — ждать итога.
        if role.is_some() && seat.is_none() && !mine {
            self.log_line(&format!(
                "планетарный бой №{}: мест на сторонах нет — ждём итога",
                s.battle
            ));
            self.status = format!("Идёт планетарный бой у {owner}: мест нет, сутки ждут.");
            self.robot_notice(&format!(
                "В планетарном бою у игрока {owner} нет свободных мест: ждём его итога."
            ));
            self.robot_skip(&s, 0);
            return;
        }
        let seats = if role.is_some() {
            seats
        } else {
            seats.into_iter().filter(|p| p.name == name).collect()
        };
        self.robot_launch(s, role, seats, None);
    }

    /// Почему планетарного боя не будет — окном: строки состояния в игре не видно, а вопрос правительства перед игроком
    /// прежний.
    fn robot_notice(&mut self, text: &str) {
        let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.notice(size, text);
        }
    }

    /// Процесс боя `s`: место `role` в общем бою (`None` — свой бой), портреты мест `seats`.
    fn robot_launch(
        &mut self,
        s: Box<mv_proto::RobotStart>,
        role: Option<crate::screens::robot_battle::NetRole>,
        seats: Vec<crate::screens::robot_battle::Seat>,
        room_humans: Option<u8>,
    ) -> bool {
        let owner = self.player_name(s.owner);
        let mine = self.me.as_ref().map(|m| m.player) == Some(s.owner);
        let name = self.name.clone();
        let started = match (self.game_dir.clone(), self.planet_ui.as_ref()) {
            (Some((dir, lang)), Some(ui)) => crate::screens::robot_battle::start_campaign(
                ui.res(),
                &dir,
                &lang,
                &s,
                role.as_ref(),
                &name,
                &seats,
            ),
            _ => Err("нет папки игры".to_string()),
        };
        match started {
            Ok(b) => {
                if let Some(msg) = robot_seats(&s, mine, role.as_ref(), room_humans) {
                    let _ = self.cmd.send(msg);
                }
                // Вид фона перед планетарным боем — группа 3.
                crate::screens::jump::note_style(3, 0);
                self.status = "Планетарный бой: окно MatrixGame.".to_string();
                self.robot = Some((s, b, role.is_some()));
                true
            }
            Err(e) if mine => {
                self.robot_result(s.battle, 0, [0; 6], &format!("бой не запустился: {e}"));
                self.robot_notice(&format!("Планетарный бой не начался: {e}."));
                false
            }
            Err(e) => {
                self.log_line(&format!("планетарный бой: не вошёл в бой {owner}: {e}"));
                self.status = format!("Идёт планетарный бой у {owner}: войти не вышло ({e}).");
                self.robot_notice(&format!(
                    "Войти в планетарный бой у игрока {owner} не вышло: {e}."
                ));
                self.robot_skip(&s, 0);
                false
            }
        }
    }

    /// Гость общего боя шлёт серверу итог без боя: `0` — не вошёл или закрыл окно, `−1` — смотрит PvP зрителем. Он не в бою, и ход без него не идёт — и при кооперативе. Владелец — ничего.
    fn robot_skip(&self, s: &mv_proto::RobotStart, code: i32) {
        if s.net.is_some() && self.me.as_ref().map(|m| m.player) != Some(s.owner) {
            let _ = self.cmd.send(ClientMsg::RobotResult {
                battle: s.battle,
                code,
                stats: [0; 6],
            });
        }
    }

    /// Комната общего боя на сервере MatrixNet (протокол 141): шаг; матч начался — процесс боя с ключами входа из
    /// `START`; не вышло — владелец бьётся один, гость ждёт итога владельца. Комната идущего боя — на связи до конца.
    fn robot_room_tick(&mut self) {
        use crate::matrixnet::party::Ev;
        let now = Instant::now();
        if let Some(l) = self.robot_lobby.as_mut() {
            l.tick(now);
        }
        // Чей это бой, известно после входа в партию (комната могла прийти из прежнего подключения).
        if self.me.is_none() {
            return;
        }
        let Some(ev) = self.robot_room.as_mut().and_then(|(_, _, r)| r.tick(now)) else {
            return;
        };
        let Some((s, seats, mut room)) = self.robot_room.take() else {
            return;
        };
        let owner = self.player_name(s.owner);
        let mine = self.me.as_ref().map(|m| m.player) == Some(s.owner);
        match ev {
            Ev::Launch { args, humans } => {
                self.log_line(&format!(
                    "планетарный бой №{}: матч комнаты начался{}",
                    s.battle,
                    if room.spectator() {
                        ", смотрим зрителем"
                    } else {
                        ""
                    }
                ));
                if self.robot_launch(
                    s,
                    Some(crate::screens::robot_battle::NetRole::Room { args }),
                    seats,
                    humans,
                ) {
                    // Зритель кооператива скажет о себе, когда закроет окно.
                    self.robot_spect = room.spectator();
                    if self.robot_spect
                        && let Some((start, ..)) = self.robot.as_ref()
                        && start.net.as_ref().is_some_and(|n| n.pvp)
                    {
                        self.robot_skip(start, -1);
                    }
                    self.robot_lobby = Some(room);
                } else {
                    // Процесса нет, обычного выхода через robot_tick тоже не будет.
                    self.robot_spect = false;
                    room.lobby.close();
                }
            }
            Ev::Failed(why) => {
                room.lobby.close();
                self.log_line(&format!(
                    "планетарный бой №{}: комната MatrixNet — {why}",
                    s.battle
                ));
                if mine {
                    let me: Vec<_> = seats.into_iter().filter(|p| p.name == self.name).collect();
                    self.robot_launch(s, None, me, None);
                } else {
                    self.status =
                        format!("Идёт планетарный бой у {owner}: войти не вышло ({why}).");
                    self.robot_notice(&format!(
                        "Войти в планетарный бой у игрока {owner} не вышло: {why}."
                    ));
                    self.robot_skip(&s, 0);
                }
            }
        }
    }

    /// Место этого игрока в общем бою: хост (порт, сколько людей) или гость (адрес хоста).
    /// `side` — своя сторона, `seated` — людей с местом.
    fn robot_role(
        &self,
        n: &mv_proto::RobotNet,
        me: Option<mv_proto::PlayerId>,
        side: i32,
        seated: u32,
    ) -> crate::screens::robot_battle::NetRole {
        use crate::screens::robot_battle::NetRole;
        if me == Some(n.host) {
            return NetRole::Host {
                port: n.port,
                players: seated.max(1),
                seed: n.seed,
                side,
            };
        }
        let host = if n.addr.is_empty() {
            // Адрес сервера партии без порта (`хост:порт`, IPv6 — `[…]:порт`).
            match self.server_addr.rsplit_once(':') {
                Some((h, _)) => h.to_string(),
                None => self.server_addr.clone(),
            }
        } else if n.addr.contains(':') {
            format!("[{}]", n.addr)
        } else {
            n.addr.clone()
        };
        NetRole::Join {
            addr: format!("{host}:{}", n.port),
            side,
        }
    }

    /// Свой бой кончился (процесс вышел): итог серверу; победа в бою правительства — отметка в `robotcomplate.dat`.
    /// Если нет файла итога, только «ОК» игрока означает победу.
    fn robot_tick(&mut self, size: (f32, f32)) {
        // Без связи итог слать некому: окно закроют — он дождётся входа заново.
        if self.me.is_none() || self.lost.is_some() {
            return;
        }
        if let Some(asked) = self.robot_crash.as_ref().map(|c| c.asked) {
            if !asked {
                let ui = self.planet_ui.as_mut();
                let shown = ui.is_some_and(|ui| ui.ask_robot_crash((size.0 as i32, size.1 as i32)));
                match self.robot_crash.as_mut().filter(|_| shown) {
                    Some(c) => c.asked = true,
                    None => {
                        if let Some(crash) = self.robot_crash.take() {
                            self.robot_finish(crash, None, "сбой планетарного боя");
                        }
                    }
                }
                return;
            }
            let Some(yes) = self
                .planet_ui
                .as_mut()
                .and_then(|ui| ui.take_robot_answer())
            else {
                return;
            };
            if let Some(crash) = self.robot_crash.take() {
                self.robot_finish(crash, yes.then_some(3), "ответ на сбой планетарного боя");
            }
            return;
        }
        let Some(o) = self.robot.as_mut().and_then(|(_, b, _)| b.poll()) else {
            return;
        };
        let Some((s, b, networked)) = self.robot.take() else {
            return;
        };
        // После боя с Терроном вид фона — снова группы 0.
        if s.entry == 1 {
            crate::screens::jump::choose_style(0);
        }
        if let Some(mut l) = self.robot_lobby.take() {
            l.lobby.close();
        }
        // Гость общего боя: итог применяет владелец; свой итог (сторона у окон одна) — серверу запасным: окно
        // владельца, потерявшее хоста боя, итога не пишет.
        if self.me.as_ref().map(|m| m.player) != Some(s.owner) {
            self.log_line(&format!(
                "планетарный бой №{}: окно боя у гостя закрыто, код {:?}",
                s.battle, o.code
            ));
            // Об открытии зритель PvP уже сообщил. Теперь он вернулся к основным суткам.
            if std::mem::take(&mut self.robot_spect) {
                self.robot_skip(&s, 0);
            } else if s.net.is_some() {
                let _ = self.cmd.send(ClientMsg::RobotResult {
                    battle: s.battle,
                    code: o.code.unwrap_or(0),
                    stats: o.stats,
                });
            }
            self.status.clear();
            return;
        }
        // Общий бой без файла итога — он не состоялся (гость не пришёл, хост не поднялся): «ничего», а не победа.
        if robot_not_started(networked, o.code) {
            self.status.clear();
            self.robot_result(s.battle, 0, [0; 6], "сетевой бой не состоялся");
            // Итог может дать окно гостя: слово — за сервером ([`Self::robot_end`]).
            self.robot_empty = Some(s);
            return;
        }
        let result = RobotOutcome {
            asked: true,
            battle: s.battle,
            number: b.number,
            dif: b.dif,
            time: o.time,
            stats: o.stats,
        };
        if o.code.is_none()
            && self
                .planet_ui
                .as_mut()
                .is_some_and(|ui| ui.ask_robot_crash((size.0 as i32, size.1 as i32)))
        {
            self.robot_crash = Some(result);
            return;
        }
        self.robot_finish(result, o.code, "процесс боя вышел");
    }

    fn robot_finish(&mut self, r: RobotOutcome, code: Option<i32>, why: &str) {
        self.status.clear();
        let Some(code) = code else {
            // Как при ошибке запуска: снимаем ожидание, не начисляя победу.
            self.status = "Ошибка планетарного боя. Нет файла итога.".into();
            self.robot_result(
                r.battle,
                0,
                [0; 6],
                "ошибка планетарного боя без подтверждения победы",
            );
            return;
        };
        if code == 3
            && let Some(n) = r.number
            && let Err(e) = crate::screens::robot_battle::save_win(n, r.dif, r.time)
        {
            self.log_line(&format!("robotcomplate.dat: {e}"));
        }
        self.robot_result(r.battle, code, r.stats, why);
    }

    fn robot_result(&mut self, battle: u32, code: i32, stats: [i32; 6], why: &str) {
        self.log_line(&format!(
            "→ итог планетарного боя №{battle}: код {code}, статистика {stats:?} ({why})"
        ));
        let _ = self.cmd.send(ClientMsg::RobotResult {
            battle,
            code,
            stats,
        });
    }

    /// Итог планетарного боя (`RobotEnd`): владельцу — реплика правительства; чужой — ожидание снято.
    fn robot_end(&mut self, e: mv_proto::RobotEnd) {
        let owner = self.player_name(e.owner);
        self.log_line(&format!(
            "планетарный бой №{}: итог у {owner} — код {}, деньги {}, опыт {}{}",
            e.battle,
            e.code,
            e.money,
            e.exp,
            if e.surrender { ", сдача" } else { "" }
        ));
        self.status.clear();
        // Комната боя, который кончился без нас (владелец бился один): закрыть.
        if self
            .robot_room
            .as_ref()
            .is_some_and(|(s, _, _)| s.battle == e.battle)
            && let Some((_, _, mut r)) = self.robot_room.take()
        {
            r.lobby.close();
        }
        if self.me.as_ref().map(|m| m.player) == Some(e.owner) {
            let name = self.name.clone();
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.gov_robot_end(&e, &name);
            }
            // Своё окно закрылось без итога, и гости его не дали. О бое скрипта спрашивает сам
            // сервер: начать снова или сдаться.
            if let Some(s) = self.robot_empty.take()
                && s.battle == e.battle
                && !matches!(e.code, 2..=4)
                && s.entry != 2
            {
                let what = if s.net.as_ref().is_some_and(|n| n.pvp) {
                    "Ваше окно планетарного боя закрылось без итога."
                } else {
                    "Общий планетарный бой не состоялся: он закрылся без итога."
                };
                let again = if s.entry == 0 {
                    " Его можно взять снова."
                } else {
                    ""
                };
                self.robot_notice(&format!("{what}{again}"));
            }
        }
    }

    /// Шаг без рук в бою аркады: `key:<k>`, `esc`, `space`, `enter` — нажатие и отпускание кодом winit (буква —
    /// `Key<K>`, цифра — `Digit<n>`, иначе код как есть: `key:ArrowUp`); `hold:<k>` / `release:<k>` — только нажать или
    /// отпустить (полёт и огонь держатся); `click:x:y` — нажатие и отпускание мышью боя. `false` — шаг не аркадный.
    fn arcade_step(&mut self, gfx: &Gfx, parts: &[&str]) -> bool {
        let (press, release, k) = match parts {
            ["key", k] => (true, true, *k),
            [k @ ("esc" | "space" | "enter")] => (true, true, *k),
            ["hold", k] => (true, false, *k),
            ["release", k] => (false, true, *k),
            ["click", x, y] => {
                self.mouse_move(x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
                self.left_click(gfx);
                self.left_release();
                self.log_line(&format!("шаг аркады {}", parts.join(":")));
                return true;
            }
            _ => return false,
        };
        let (code, text) = match k {
            "esc" => ("Escape".to_string(), String::new()),
            "space" => ("Space".to_string(), " ".to_string()),
            "enter" => ("Enter".to_string(), String::new()),
            k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() => {
                (format!("Digit{k}"), k.to_string())
            }
            k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphabetic() => (
                format!("Key{}", k.to_ascii_uppercase()),
                k.to_ascii_lowercase(),
            ),
            k => (k.to_string(), String::new()),
        };
        if press {
            self.arcade_key(&code, &text, true);
        }
        if release {
            self.arcade_key(&code, &text, false);
        }
        self.log_line(&format!("шаг аркады {}: код {code}", parts.join(":")));
        true
    }

    /// Идёт бой аркады партии (экран боя поверх игры); экран корабля поверх боя, окно обрыва связи и отчёт об ошибке
    /// берут клавиши себе.
    pub fn in_arcade(&self) -> bool {
        (self.arcade.is_some() || self.transit.is_some())
            && !self.arcade_ship
            && !self.cheat_over()
            && self.lost_box.is_none()
            && !self.bug.modal()
    }

    /// Наезд камеры боя кончился: курсор — один раз в правый нижний угол окна.
    pub fn take_corner(&mut self) -> bool {
        self.arcade.as_mut().is_some_and(|v| v.take_corner())
    }

    /// Экран боя аркады — своего или чужого — закрывает игру.
    fn battle_shown(&self) -> bool {
        self.arcade.is_some() && !self.arcade_ship && !self.cheat_over()
    }

    /// Поверх игры только экран перелёта: табло, чат и панель непрерывных ходов нарисованы над ним и действуют.
    fn jump_only(&self) -> bool {
        self.planet_ui.as_ref().is_some_and(|ui| ui.jump_only())
    }

    /// Карта перелёта на экране и берёт мышь: поверх неё нет окна.
    fn transit_front(&self) -> bool {
        self.transit.is_some() && self.in_arcade()
    }

    /// Экран корабля поверх боя закрыт: серверу, экран снят.
    fn arcade_ship_closed(&mut self) {
        self.arcade_ship = false;
        self.space_ship = false;
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.close();
        }
    }

    fn arcade_ship_close(&mut self) {
        self.arcade_ship_closed();
        if let Some(battle) = self.arcade.as_ref().and_then(|v| v.net_battle()) {
            self.log_line(&format!("→ экран корабля в бою №{battle} закрыт"));
            let _ = self.cmd.send(ClientMsg::ArcadeShip {
                battle,
                open: false,
            });
        }
    }

    /// Окно потеряло фокус: взятое мышью отпущено ([`PlanetUi::release_mouse`], карта и радар).
    pub fn release_mouse(&mut self) {
        self.flow_bar.cancel();
        self.drag = None;
        self.radar_drag = false;
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.release_mouse();
        }
    }

    /// Клавиша в бою аркады (код winit): нажатие или отпускание.
    pub fn arcade_release_keys(&mut self) {
        self.release_view();
        if let Some(t) = &mut self.transit {
            t.clear();
        }
        if let Some(v) = &mut self.arcade {
            v.release_keys();
        }
        self.chat_link_pressed = false;
    }
    /// Автоповтор клавиши в бою: только убирает окно кучи и круг подбора.
    pub fn arcade_key_repeat(&mut self) {
        if let Some(v) = &mut self.arcade {
            v.key_repeat();
        }
    }
    pub fn arcade_key(&mut self, code: &str, text: &str, down: bool) {
        if code == "F10" && down && self.mods.ctrl {
            self.bug_open();
            return;
        }
        if code == "Escape" && down && self.transit_dismiss() {
            return;
        }
        if self.transit.is_some() && self.transit_ask_key(code, text, down) {
            return;
        }
        let (shift, ctrl) = (self.mods.shift, self.mods.ctrl);
        // Как и в бою, `S` — только без `Shift` и `Ctrl`.
        if self.transit.is_some() && code == "KeyS" && down && !shift && !ctrl {
            self.transit_ship(true);
            return;
        }
        if let Some(v) = &mut self.transit {
            let action = v.key(code, shift, ctrl, down);
            self.transit_input(action);
            return;
        }
        // Разговор Келлера поверх боя: нажатия бою не идут, отпускания — да.
        if down && self.hail_open() {
            return;
        }
        let me = self.me.as_ref().map(|m| m.player);
        let stay = holds_party(self.own_server, me, &self.players).then_some(HOST_LEAVES);
        if let Some(v) = self.arcade.as_mut() {
            v.stay = stay;
            if down {
                v.key(code, text, shift, ctrl);
            } else {
                v.key_up(code);
            }
        }
    }

    // Ответ, снимок и передача файла могут закончиться на разных кадрах. До последнего
    // из них новая просьба не должна менять имя замены или сдвиг быстрых слотов.
    fn own_preview(&self) -> bool {
        self.requested_save.is_some()
            || (self.save_wait && self.save_auto.is_none())
            || self.saved_stem.as_deref().is_some_and(|s| s != "AutoSave")
            || self.came_wait.is_some()
            || self.shot_wait.is_some()
    }

    /// Ответ или файл прежней просьбы не пришёл за срок: ждать его дальше — не сохраниться до конца партии.
    fn save_late(&mut self, now: Instant) {
        let limit = if self.requested_save.is_some() {
            SAVE_ANSWER
        } else {
            SAVE_FILE
        };
        if self.own_preview()
            && self
                .save_from
                .is_some_and(|t| now.saturating_duration_since(t) > limit)
        {
            self.log_line("прежнее сохранение не дождалось ответа сервера");
            self.save_from = None;
            self.requested_save = None;
            self.came_wait = None;
            self.shot_wait = None;
            self.preview_drop();
        }
    }

    fn save_busy(&mut self) -> bool {
        self.save_late(Instant::now());
        if !self.own_preview() {
            return false;
        }
        let line = "Предыдущее сохранение ещё не завершено. Повторите запись позже.";
        self.status = line.into();
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.notice((self.frame_px.0 as i32, self.frame_px.1 as i32), line);
        }
        true
    }

    fn send_save(&mut self, msg: ClientMsg, show: bool) {
        if self.cmd.send(msg).is_ok() {
            let now = Instant::now();
            self.save_from = Some(now);
            self.requested_save = Some((now, show));
        } else {
            self.preview_drop();
        }
    }

    /// Сохранения не будет: снимок и ожидание `Saved` снять.
    fn preview_drop(&mut self) {
        self.preview_req = false;
        self.preview = None;
        self.save_wait = false;
        self.save_auto = None;
        self.saved_stem = None;
        self.save_replace = None;
        self.save_shift = 0;
        self.save_map = None;
        self.save_map_wait = 0;
    }

    /// Просьба сохранить ушла: снять экран для превью и ждать ответа `Saved`; `replace` — заменяемое своё.
    fn preview_wait(&mut self, replace: Option<String>) {
        self.preview_req = true;
        self.preview = None;
        self.saved_stem = None;
        self.save_wait = true;
        self.save_auto = None;
        self.save_replace = replace;
        self.save_shift = 0;
        self.came = None;
        self.failed_copy = None;
        self.save_map = None;
        self.save_map_wait = 1;
    }

    /// Сохранение `name` партии хаба легло в папку: картинки его строки — к нему. Автосейв приходит всем, а `Saved` — лишь
    /// тому, чьё действие его вызвало: у напарника снимка ещё нет — он снимается сейчас.
    pub fn save_came(&mut self, name: &str) {
        if name != "AutoSave" {
            self.came = Some(name.to_string());
            if let Some(p) = self.shot_wait.take_if(|p| p.stem == name)
                && let Some(dir) = crate::screens::save_load::save_dir()
            {
                for line in p.write(&dir) {
                    self.log_line(&line);
                }
            }
            if let Some((_, manual)) = self.came_wait.take_if(|(n, _)| n == name) {
                self.status = format!("Игра сохранена: {name}");
                let line = self.status.clone();
                self.log_line(&line);
                if manual && let Some(ui) = self.planet_ui.as_mut() {
                    ui.notice((self.frame_px.0 as i32, self.frame_px.1 as i32), &line);
                }
            }
            return;
        }
        self.auto_came = true;
        let day = self.day;
        if let Some((d, _)) = self.preview_held {
            if day <= d + 1 {
                self.flush_preview();
                return;
            }
            // Файл шёл долго и уже о других сутках.
            self.preview_held = None;
        }
        let own = self.save_auto.is_none() && (self.save_wait || self.saved_stem.is_some());
        match auto_shot(own || self.own_preview(), self.save_auto, day) {
            // Снимок сделан перед своим действием, а записан автосейв другого.
            AutoShot::Taken => {
                self.save_auto = None;
                self.save_wait = false;
                self.saved_stem = Some(name.into());
                self.write_preview();
            }
            AutoShot::Now => {
                self.preview_wait(None);
                self.save_wait = false;
                self.saved_stem = Some(name.into());
            }
            // Идёт своё сохранение или снимок этого же автосейва.
            AutoShot::Busy => (),
        }
    }

    /// Картинки сохранения, которое сервер пришлёт на выходе из партии; снимок прошлых суток не годится.
    pub fn exit_preview(&mut self) -> Option<Preview> {
        self.exit_shot
            .take()
            .filter(|(d, _)| *d == self.day)
            .map(|(_, p)| p)
    }

    /// Придержанные картинки автосейва — в папку: пришёл файл или партия кончается и он придёт вслед.
    pub fn flush_preview(&mut self) {
        if let Some((_, p)) = self.preview_held.take()
            && let Some(dir) = crate::screens::save_load::save_dir()
        {
            for line in p.write(&dir) {
                self.log_line(&line);
            }
        }
    }

    /// Снимок и имя записанного сохранения есть — превью `Save/<имя>.png` рядом с `.mvsave`; превью заменённого —
    /// убрать.
    fn write_preview(&mut self) {
        // Ждём ответа сервера, снимка экрана или куска карты.
        if self.save_wait || self.preview_req || self.save_map_wait > 0 {
            return;
        }
        let map = self.save_map.take();
        // Нет имени (сохранение не удалось) или снимка — сбросить оба.
        let (Some(stem), Some(img)) = (self.saved_stem.take(), self.preview.take()) else {
            self.save_replace = None;
            return;
        };
        let Some(dir) = crate::screens::save_load::save_dir() else {
            return;
        };
        // Быстрое сохранение со слотами: превью сдвигаются, как файлы на сервере (`QuickSave` → `QuickSave2` → …). В партии
        // хаба файлы этой папки двигает и убирает приём (`hub_saves`), картинки — вместе с ними.
        let hub = self.hub_party();
        let shift = std::mem::take(&mut self.save_shift) * u8::from(!hub);
        for k in (1..=shift).rev() {
            for ext in ["png", "map.png"] {
                let from = dir.join(format!("{}.{ext}", quick_name(k)));
                if from.exists() {
                    let _ =
                        std::fs::rename(&from, dir.join(format!("{}.{ext}", quick_name(k + 1))));
                }
            }
        }
        if let Some(r) = self.save_replace.take()
            && !hub
            && r != stem
        {
            let _ = std::fs::remove_file(dir.join(format!("{r}.png")));
            let _ = std::fs::remove_file(dir.join(format!("{r}.map.png")));
        }
        // Партия хаба: автосейв придёт, когда сервер его отдаст. Прочие сохранения — вслед за ответом.
        let held = stem == "AutoSave" && hub && !self.auto_came;
        let wait = stem != "AutoSave" && hub && self.came.as_ref() != Some(&stem);
        let p = Preview { stem, img, map };
        if held {
            self.preview_held = Some((self.day, p));
        } else if wait {
            self.shot_wait = Some(p);
        } else {
            for line in p.write(&dir) {
                self.log_line(&line);
            }
        }
    }

    fn free_old_art(&mut self, gfx: &mut Gfx) {
        for key in self.art_visits.expired() {
            if let Some(Some(t)) = self.tex.remove(&key) {
                gfx.free(t);
            }
            self.sheets.remove(&key);
            self.ship_masks.remove(&key);
            self.missile_masks.remove(&key);
            if self.p_loaded.remove(&key) {
                if let Some((t, _)) = self.p_tex.remove(&key) {
                    gfx.free(t);
                }
                if let Some((t, _)) = self.holo_tex.remove(&key) {
                    gfx.free(t);
                }
                self.holo_want.remove(&key);
                self.p_last.remove(&key);
                self.p_failed.remove(&key);
                self.planets_r.forget(key);
            }
        }
    }

    fn draw_screen(&mut self, gfx: &mut Gfx) -> Vec<Draw> {
        self.free_old_art(gfx);
        if let Some(v) = self.virtual_ms.as_mut() {
            *v += VIRTUAL_FRAME_MS;
        }
        self.take_loaded(gfx);
        self.take_planets(gfx);
        self.autoplay_tick();
        // Экрана системы на прошлом кадре не было — фон космоса молчит.
        if !std::mem::take(&mut self.amb_live) {
            let outs = self
                .ambience
                .as_mut()
                .map(ambience::Ambience::off)
                .unwrap_or_default();
            self.ambience_send(outs);
        }
        self.cheat_tick();
        self.talk_after_film_tick();
        self.hail_after_film_tick();
        self.robot_room_tick();
        self.robot_tick(gfx.size());
        self.form_events_tick();
        self.frame_px = gfx.size();
        if self.transit.is_some() {
            return self.transit_frame(gfx);
        }
        if self.arcade.is_some() {
            return self.arcade_frame(gfx);
        }
        // Экран текстового квеста — поверх всего.
        if self.quest.is_some() {
            let now = self.clock().max(0) as u64;
            let names: Vec<(mv_proto::PlayerId, String)> = self
                .players
                .iter()
                .map(|p| (p.id, p.name.clone()))
                .collect();
            let name = |id: mv_proto::PlayerId| {
                names
                    .iter()
                    .find(|(p, _)| *p == id)
                    .map_or_else(|| id.to_string(), |(_, n)| n.clone())
            };
            let q = self.quest.clone();
            if let Some(ui) = self.planet_ui.as_mut() {
                let out = ui.quest_draw(gfx, now, q.as_ref(), &name);
                if !out.is_empty() {
                    return out;
                }
            }
        }
        // На планете с рынком — экраны планеты из данных игры; служебная строка клиента — только
        // при потере связи.
        // Экран корабля в космосе — только между сутками: пошла плёнка дня
        // или сели на планету — закрыть (на планете откроется её экран).
        // Экран сканера — так же.
        let space_script = self.planet_ui.as_ref().is_some_and(|u| u.space_script());
        if (self.space_ship || self.scan.is_some() || space_script)
            && (self.film_locks() || self.me.as_ref().is_some_and(|m| m.landed_on.is_some()))
        {
            self.space_ship = false;
            self.scan = None;
            self.leave_planet();
        }
        if self.ship_on_idle
            && !self.space_ship
            && !self.film_locks()
            && self
                .me
                .as_ref()
                .is_some_and(|m| m.landed_on.is_none() && m.hyper_to.is_none())
        {
            self.space_ship = true;
        }
        if self.planet_active() {
            let mut out = Vec::new();
            // Экран корабля в космосе — поверх вида системы с панелью космоса, затемнённого вдвое при «Затенять задний план».
            let ship = self.space_ship || self.scan.is_some();
            // Экран кода мода поверх космоса (инфоцентр ExpInfoCenter): под ним вид системы с панелью, без затенения.
            let script = self.planet_ui.as_ref().is_some_and(|u| u.space_script());
            // Ушли с экрана системы — крупной подсказки нет и после возврата.
            if (ship || !script)
                && let Some(ui) = self.planet_ui.as_mut()
            {
                ui.large_hide();
            }
            if script && !ship {
                // Экран под окном не работает: последний кадр вида системы с панелью, неподвижный.
                if !self.script_frozen {
                    self.draw_system(gfx, &mut out);
                    self.draw_hud_under(gfx, &mut out);
                }
                freeze_background(
                    gfx,
                    &mut out,
                    &mut self.script_back,
                    &mut self.script_frozen,
                    false,
                );
                self.ship_frozen = false;
            } else if ship || self.ship_trade_open() {
                self.script_frozen = false;
                self.draw_system(gfx, &mut out);
                self.draw_hud_under(gfx, &mut out);
                self.ship_backdrop(gfx, &mut out);
            } else {
                self.ship_frozen = false;
                self.script_frozen = false;
            }
            out.extend(self.draw_planet(gfx));
            if self.lost.is_some() {
                self.draw_ui(gfx, &mut out);
            }
            return out;
        }
        self.ship_frozen = false;
        self.script_frozen = false;
        // Карту поверх корабля открывает и код мода (`RunChildForm('Galaxy')`): корабль под ней остаётся, после карты код
        // сам его закрывает или игрок возвращается к нему.
        let map_over_ship = self.screen == Screen::Map
            && self.space_ship
            && self.planet_ui.as_ref().is_some_and(|u| u.child_galaxy());
        let map_over_planet = self.screen == Screen::Map
            && self.galaxy_shown()
            && !self.space_ship
            && self.scan.is_none()
            && self.planet_here();
        if !map_over_ship {
            self.space_ship = false;
            self.scan = None;
            if !map_over_planet {
                self.leave_planet();
            }
        }
        let mut out = Vec::new();
        // Плёнка суток ухода — ещё вид системы (уход, ворота, звук); карта перелёта — после неё.
        // Разговор скрипта, принятый в сутки ухода, — над видом системы, экран перелёта ждёт его конца.
        let in_hyper = self.me.as_ref().is_some_and(|m| m.hyper_to.is_some())
            && !self.leaving_film()
            && self.hail.is_none();
        if self.screen == Screen::Map && !in_hyper && self.galaxy_shown() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.large_hide();
            }
            if !self.map_frozen {
                if map_over_planet {
                    out.extend(self.draw_planet(gfx));
                } else {
                    self.draw_system(gfx, &mut out);
                    self.draw_hud_under(gfx, &mut out);
                    if map_over_ship {
                        self.ship_backdrop(gfx, &mut out);
                        out.extend(self.draw_planet(gfx));
                    }
                }
            }
            freeze_background(
                gfx,
                &mut out,
                &mut self.map_tex,
                &mut self.map_frozen,
                crate::screens::settings::live().bg_gray,
            );
            Self::dim_under_overlay(gfx, &mut out, true);
            let now = self.clock().max(0) as u64;
            let me = self.me.as_ref().map(|m| m.star);
            let targets = self
                .me
                .as_ref()
                .map(|m| m.jump_targets.clone())
                .unwrap_or_default();
            // Запрет прыжков: кнопка `ButJump` выключена, звёзды смотреть можно.
            let jump = self
                .me
                .as_ref()
                .is_some_and(|m| m.landed_on.is_none() && m.docked.is_none());
            let stars = std::mem::take(&mut self.stars);
            if let (Some(s), Some(ui)) = (self.map_star, self.planet_ui.as_mut()) {
                ui.set_galaxy_info(Some(s));
            }
            let shown = self.planet_ui.as_ref().and_then(|ui| ui.galaxy_info_star());
            let objs = shown
                .map(|id| Self::star_planets(&stars, id))
                .unwrap_or_default();
            let planet_pics = self.galaxy_planet_pics(gfx, &objs);
            let mut sounds = Vec::new();
            if let Some(ui) = self.planet_ui.as_mut() {
                let (money, debt, free, jump_fuel, jump_engine, radar_map) =
                    self.me.as_ref().map_or((0, 0, 0, 0.0, 0.0, 0.0), |m| {
                        (
                            m.money,
                            m.debt,
                            m.free_space,
                            m.jump_fuel,
                            m.jump_engine,
                            m.radar_map,
                        )
                    });
                let g = crate::screens::planet_ui::GalaxyInfo {
                    stars: &stars,
                    me,
                    jump_order: self.me.as_ref().and_then(|m| m.jump_order),
                    targets: &targets,
                    jump,
                    no_jump: self.me.as_ref().is_some_and(|m| m.no_jump),
                    moving: self.me.as_ref().is_some_and(|m| m.speed > 0.),
                    jump_fuel,
                    jump_engine,
                    radar_map,
                    consts: &self.constellations,
                    money,
                    debt,
                    free,
                    day: self.day,
                    planet_pics: &planet_pics,
                };
                let layout = gfx.measure();
                out.extend(ui.galaxy_draw(gfx, now, &g));
                gfx.layout_time(layout, false);
                sounds = ui.take_sounds();
            }
            for p in sounds {
                self.audio.play(&p);
            }
            self.stars = stars;
            if self.lost.is_some() {
                self.draw_ui(gfx, &mut out);
            }
            return out;
        }
        if self.screen == Screen::Map || in_hyper {
            self.draw_map(gfx, &mut out);
        } else {
            let tt = gfx.measure();
            self.draw_system(gfx, &mut out);
            gfx.stage(tt, 1);
            if self.hail_open() {
                let view = TalkCamera {
                    center: (self.camera.x, self.camera.y),
                    zoom: self.zoom,
                    size: gfx.size(),
                };
                let mut frozen = self.talk_view == Some(view);
                if frozen {
                    // Окно закрылось и открылось над новым видом карты — 25 и 24 скриптам. Решение
                    // движка: одна пара на сдвиг, когда карта встала, а не на каждый кадр таскания.
                    if std::mem::take(&mut self.talk_moved) {
                        self.send(Cmd::Form {
                            form: mv_proto::form::TALK,
                            open: true,
                        });
                    }
                } else {
                    self.talk_moved |= self.talk_view.is_some();
                    if let Some(ui) = &mut self.planet_ui {
                        ui.hail_recenter(self.now_ms);
                    }
                }
                freeze_background(gfx, &mut out, &mut self.talk_map, &mut frozen, false);
                self.talk_view = frozen.then_some(view);
                self.draw_rings(gfx, &mut out);
            } else {
                self.talk_view = None;
                self.talk_moved = false;
            }
            // Объекты для прилёта уже собраны, но до снятия Jump слышать их
            // рано. Жизнь петель привязана к видимой сцене.
            if !self.arrival_behind_panel() {
                self.ambience_tick(gfx);
            }
            // Вид системы — с нижней панелью игры; служебная панель клиента — только без данных игры или при
            // потере связи.
            let tt = gfx.measure();
            let hud = self.draw_hud(gfx, &mut out);
            gfx.stage(tt, 2);
            if hud && self.lost.is_none() {
                return out;
            }
        }
        self.draw_ui(gfx, &mut out);
        out
    }

    /// Фон космоса на кадре экрана системы: петли и случайные звуки планет, кораблей, станций, дыр
    /// и астероидов сцены.
    fn ambience_tick(&mut self, gfx: &Gfx) {
        self.amb_live = true;
        if self.ambience.is_none() {
            let seed = self.name.bytes().map(u32::from).sum::<u32>() ^ 0x5EED;
            self.ambience = self
                .planet_ui
                .as_ref()
                .map(|u| ambience::Ambience::new(&u.res().cfg.main, seed));
        }
        let Some(star) = self.star.as_ref() else {
            return;
        };
        let (planets, ships) = self.poses();
        let mut objs = Vec::new();
        for p in &planets {
            // Обитаемая — у планеты есть владелец (6 — никто).
            let civil = star
                .planets
                .iter()
                .find(|q| q.id == p.id)
                .is_some_and(|q| q.owner != 6);
            objs.push(ambience::Obj {
                key: (0, p.id),
                kind: ambience::Kind::Planet(civil),
                at: self.to_screen(gfx, p.x, p.y),
            });
        }
        for sp in &ships {
            let Some(info) = star.ships.iter().find(|q| q.id == sp.id) else {
                continue;
            };
            let kind = match info.graph.strip_prefix("Ruins.") {
                Some(k) if info.station => {
                    ambience::Kind::Station(k.split('.').next().unwrap_or(k).to_string())
                }
                _ => ambience::Kind::Ship,
            };
            objs.push(ambience::Obj {
                key: (1, sp.id),
                kind,
                at: self.to_screen(gfx, sp.x, sp.y),
            });
        }
        for h in &star.holes {
            objs.push(ambience::Obj {
                key: (2, h.id),
                kind: ambience::Kind::Hole,
                at: self.to_screen(gfx, h.x, h.y),
            });
        }
        // Та же звезда и те же такты, что у видимых ворот в draw_gates.
        let tick = self.tick();
        for (i, gate) in self.gates.iter().enumerate() {
            if gate.star == star.id && gate.frame(tick).is_some() {
                objs.push(ambience::Obj {
                    key: (4, i as u32),
                    kind: ambience::Kind::Gate,
                    at: self.to_screen(gfx, gate.at.0, gate.at.1),
                });
            }
        }
        if let Some(f) = self.film.as_ref() {
            for a in f.sample_asteroids(self.frame()) {
                objs.push(ambience::Obj {
                    key: (3, a.id),
                    kind: ambience::Kind::Comet,
                    at: self.to_screen(gfx, a.x, a.y),
                });
            }
        }
        let (w, h) = gfx.size();
        let center = self.screen_center(gfx);
        let now = self.now_ms;
        let outs = match self.ambience.as_mut() {
            Some(a) => a.frame(&objs, center, h / 2.0, (w, h), now),
            None => return,
        };
        self.ambience_send(outs);
    }

    /// Решения фона космоса — звуку: ключ `Sound.*` → файл по каталогу ресурсов.
    fn ambience_send(&self, outs: Vec<ambience::Out>) {
        let path = |k: &str| self.planet_ui.as_ref().and_then(|u| u.res().path(k));
        for o in outs {
            match o {
                ambience::Out::Loop { group, key, vol } => {
                    self.audio
                        .loop_set(group, key.as_deref().and_then(path), vol);
                }
                ambience::Out::Rnd { group, key } => {
                    if let Some(p) = path(&key) {
                        self.audio.group_play(group, &p);
                    }
                }
            }
        }
    }

    fn draw_system(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        // Вид звезды не клонируется на каждый кадр: на время рисования он забирается из `self`.
        let Some(star) = self.star.take() else {
            return;
        };
        self.draw_system_of(&star, gfx, out);
        self.star = Some(star);
    }

    fn draw_planet_screen(&mut self, out: &mut Vec<Draw>, planet: u32, center: (f32, f32)) {
        let Some(screen) = self.planet_screens.get_mut(&planet) else {
            return;
        };
        // Непрочитанный ролик пропускается; больше кругов, чем роликов, искать незачем.
        for _ in 0..screen.clips() {
            let Some(path) = screen.current().map(str::to_string) else {
                return;
            };
            let key = format!("advt:{path}");
            let Some(texture) = self.tex.get(&key) else {
                self.want(&key, vec![path]);
                return;
            };
            if let (Some(&tex), Some(sh)) = (texture.as_ref(), self.sheets.get(&key)) {
                let elapsed = self
                    .now_ms
                    .saturating_sub(*screen.start_ms.get_or_insert(self.now_ms));
                let duration = if sh.seq.is_empty() {
                    u64::from(sh.n) * 50
                } else {
                    sh.seq.iter().map(|s| u64::from(s.1.max(1))).sum()
                };
                let (x, y) = screen.offset;
                let (w, h) = sh.canvas;
                out.push(Draw {
                    tex,
                    pipe: Pipe::Sprite,
                    inst: Inst {
                        center: [center.0 + x * self.zoom, center.1 + y * self.zoom],
                        half: [w as f32 * 0.5 * self.zoom, h as f32 * 0.5 * self.zoom],
                        rot: 0.,
                        color: [1.; 4],
                        extra: [0.; 4],
                        uv: sh.uv(sh.frame_at(0, elapsed, 50)),
                    },
                });
                if elapsed >= duration {
                    screen.advance();
                } else if elapsed + 500 >= duration {
                    let next = screen.following().map(str::to_string);
                    if let Some(path) = next {
                        self.want(&format!("advt:{path}"), vec![path]);
                    }
                }
                return;
            }
            screen.advance();
        }
    }

    fn draw_system_of(&mut self, star: &StarView, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let (w, h) = gfx.size();
        let (cx, cy) = self.screen_center(gfx);
        let (planets, mut ships) = self.poses();
        ships.retain(|p| !self.at_station(star, p.id));
        self.add_dying(&mut ships);
        self.now_ms = self.clock().max(0) as u64;
        self.scene_clock();
        self.update_camera(gfx);
        let (camx, camy) = self.cam();
        let r_sys = system_radius(star);
        // Повтор суток другой звезды: размер системы в фоне — от звезды, где игрок сейчас.
        let live_star = self.replay.as_ref().and_then(|r| r.live.1.as_ref());
        let (home, r_bg) = live_star.map_or((star.id, r_sys), |s| (s.id, system_radius(s)));
        let bg_key = format!("bg:{}", star.bg);
        let bg_path = format!("DATA/BGObj/bg{:02}.gai", star.bg);
        let live = crate::screens::settings::live();
        if !live.bg_image {
            Self::rect(gfx, out, 0.0, 0.0, w, h, [0.0, 0.0, 0.0, 1.0]);
        } else if let Some(t) = self.image(gfx, &bg_key, vec![bg_path]) {
            let s = 2.0 * r_bg * 3.0 / 2000.0;
            let (center, half) = system_backdrop(
                (w, h),
                gfx.tex_size(t),
                [
                    cx + (-camx / s).round() * self.zoom,
                    cy + (-camy / s).round() * self.zoom,
                ],
            );
            out.push(Draw {
                tex: t,
                pipe: Pipe::Sprite,
                inst: Inst {
                    center,
                    half,
                    rot: 0.0,
                    color: [1.0; 4],
                    extra: [0.0; 4],
                    uv: [0.0, 0.0, 1.0, 1.0],
                },
            });
        }
        if self.field.as_ref().map(|f| f.0) != Some((star.id, home)) {
            self.field = Some(((star.id, home), star_field(star.id, r_bg)));
            let kinds = self
                .db
                .as_ref()
                .map(|d| d.nebulae(star.bg))
                .unwrap_or_default();
            self.nebulae = nebulae(star.id, home, r_bg, &kinds);
            let paths: Vec<String> = self.nebulae.iter().map(|n| n.path.clone()).collect();
            for p in paths {
                self.want(&format!("neb:{p}"), vec![p.clone()]);
            }
            let line = format!(
                "звезда {} фон {:02}: образов космоса {} — {}",
                star.id,
                star.bg,
                self.nebulae.len(),
                self.nebulae
                    .iter()
                    .map(|n| format!("{} ({:.0},{:.0}) глубина {:.2}", n.path, n.x, n.y, n.d))
                    .collect::<Vec<_>>()
                    .join("; ")
            );
            self.log_line(&line);
        }
        if let Some((_, pts)) = &self.field {
            for p in pts {
                let x = (((p.x - camx) / p.d).round() * self.zoom + cx).round();
                let y = (((p.y - camy) / p.d).round() * self.zoom + cy).round();
                if x >= 0.0 && y >= 0.0 && x < w && y < h {
                    out.push(Draw {
                        tex: gfx.white,
                        pipe: Pipe::Sprite,
                        inst: Inst {
                            center: [x + 0.5, y + 0.5],
                            half: [0.5, 0.5],
                            rot: 0.0,
                            color: p.c,
                            extra: [0.0; 4],
                            uv: [0.0, 0.0, 1.0, 1.0],
                        },
                    });
                }
            }
        }
        // Образы глубокого космоса и сохранённые образы галактики
        // — один слой над точками, под объектами системы.
        let tt = gfx.measure();
        self.draw_wind(gfx, out, live.wind, true);
        self.sky_step();
        self.stage_step(star, &mut ships);
        if let Some(limit) = live.space_image_limit() {
            self.draw_space_images(gfx, out, limit);
        }
        self.draw_wind(gfx, out, live.wind, false);
        self.draw_bgo(gfx, out, &ships, live.bgo);
        gfx.stage(tt, 3);
        let tt = gfx.measure();
        let (sx0, sy0) = self.to_screen(gfx, 0.0, 0.0);
        // Дыры (глубина 101) — дальше звезды.
        self.draw_holes(gfx, out, star);
        // Звезда: анимация `.gai`, пока она грузится — картинка `.gi`.
        if let Some(((t, sh), f)) = self.star_animation(star, live.anim_star) {
            let (fw, fh) = (sh.canvas.0 as f32, sh.canvas.1 as f32);
            out.push(Draw {
                tex: t,
                pipe: Pipe::Sprite,
                inst: Inst {
                    center: [sx0, sy0],
                    half: [fw / 2.0 * self.zoom, fh / 2.0 * self.zoom],
                    rot: 0.0,
                    color: [1.0; 4],
                    extra: [0.0; 4],
                    uv: sh.uv(f),
                },
            });
        } else if let Some(t) = self.system_star_image(star) {
            let (tw, th) = gfx.tex_size(t);
            out.push(Draw {
                tex: t,
                pipe: Pipe::Sprite,
                inst: Inst {
                    center: [sx0, sy0],
                    half: [tw / 2.0 * self.zoom, th / 2.0 * self.zoom],
                    rot: 0.0,
                    color: [1.0; 4],
                    extra: [0.0; 4],
                    uv: [0.0, 0.0, 1.0, 1.0],
                },
            });
        }
        // Ворота гиперперехода: глубина 98 — перед звездой, за планетами и кораблями.
        self.draw_gates(gfx, out, star.id);
        // Планеты: первая по списку — сверху.
        let frame = f32::from(self.frame()) / f32::from(FRAMES - 1);
        let restart = self.sky.pace.restart;
        let mut like_stations = Vec::new();
        for p in star.planets.iter().rev() {
            let Some(pose) = planets.iter().find(|q| q.id == p.id) else {
                continue;
            };
            let spot = self.spots.place(pose, restart);
            if live.sputnik_show {
                self.draw_moons(gfx, out, p, spot.center, false);
            }
            // У планеты с графикой Ruins.* — анимация станции в слое станций, в усечённой точке.
            if (self.scene.planet_stations.get(&p.id))
                .is_some_and(|a| self.art_tex(&a.key).is_some() || self.pending.contains(&a.key))
            {
                if live.sputnik_show {
                    self.draw_moons(gfx, out, p, spot.center, true);
                }
                like_stations.push((p.id, self.to_screen(gfx, pose.x, pose.y)));
                continue;
            }
            // Повтор ставит планету раньше, чем показывает, — у него точка всегда усечена.
            let ball = if self.replay.is_some() {
                (pose.x, pose.y)
            } else {
                spot.ball()
            };
            let (sx, sy) = self.to_screen(gfx, ball.0, ball.1);
            let key = format!("planet:{}:{}", p.graph, p.draw_r());
            let r = (p.draw_r() as f32 * self.zoom).max(3.0);
            // Планета HD: картинка собирается в потоке планет при повороте и смене света.
            let hkey = sky::planet_key(p, &live);
            self.art_visits.planet(true, p.id, &hkey);
            if !self.planet_graph.contains_key(&p.graph) {
                self.planet_graph.insert(
                    p.graph.clone(),
                    self.db.as_ref().and_then(|d| d.planet(&p.graph)),
                );
            }
            let pg = self.planet_graph[&p.graph].as_ref();
            if !self.p_loaded.contains(&hkey) {
                self.p_loaded.insert(hkey.clone());
                self.requests += 1;
                self.planets_r.load(
                    &hkey,
                    crate::planets::PlanetSpec {
                        fallback_clouds: live.planet_clouds,
                        graph: p.graph.clone(),
                        radius: if p.graph_r > 0 {
                            p.graph_r
                        } else {
                            pg.as_ref().map_or(p.size, |g| g.radius)
                        },
                        surface: pg.as_ref().map(|g| g.surface.clone()),
                        clouds: pg
                            .as_ref()
                            .filter(|_| live.planet_clouds)
                            .map(|g| g.clouds.iter().map(|c| c.1.clone()).collect())
                            .unwrap_or_default(),
                        atm: pg.as_ref().filter(|_| live.planet_atm).and_then(|g| g.atm),
                        ring: p.ring,
                    },
                );
            }
            let spin = mv_media::planet::Spin::surface(
                if p.spin_ms > 0 { p.spin_ms as u32 } else { 100 },
                if p.spin_step != 0 { p.spin_step } else { -1 },
            );
            let speeds: Vec<f64> = pg
                .as_ref()
                .map(|g| g.clouds.iter().map(|c| c.0).collect())
                .unwrap_or_else(|| vec![0.3]);
            // Смещения — с 0, растут по тактам сцены, пока экран системы показан.
            let spins: Vec<_> = std::iter::once(spin)
                .chain(speeds.iter().map(|v| spin.cloud(*v)))
                .collect();
            let mut offsets = self.sky.turn(p.id, &spins);
            let clouds = offsets.split_off(1);
            let want = (
                offsets[0],
                clouds,
                mv_media::planet::light_angle((f64::from(pose.x), f64::from(pose.y)), (0.0, 0.0)),
            );
            if self.p_last.get(&hkey).map(|w| &w.0) != Some(&want) {
                self.planets_r.render(&hkey, want.0, want.1.clone(), want.2);
                self.p_last.insert(hkey.clone(), (want, Instant::now()));
            }
            if let Some(&(t, (pcx, pcy))) = self.p_tex.get(&hkey) {
                let (tw, th) = gfx.tex_size(t);
                // Центр диска — в точке планеты; с кольцами середина картинки от него смещена.
                out.push(Draw {
                    tex: t,
                    pipe: Pipe::Sprite,
                    inst: Inst {
                        center: [
                            sx + (tw / 2.0 - pcx as f32) * self.zoom,
                            sy + (th / 2.0 - pcy as f32) * self.zoom,
                        ],
                        half: [tw / 2.0 * self.zoom, th / 2.0 * self.zoom],
                        rot: 0.0,
                        color: [1.0; 4],
                        extra: [0.0; 4],
                        uv: [0.0, 0.0, 1.0, 1.0],
                    },
                });
                if sx + r * 1.5 >= 0.
                    && sx - r * 1.5 <= w
                    && sy + r * 1.5 >= 0.
                    && sy - r * 1.5 <= h
                {
                    self.draw_planet_screen(out, p.id, (sx, sy));
                }
            } else if let Some(t) =
                self.image(gfx, &key, assets::planet_paths(&p.graph, p.draw_r()))
            {
                let dir = (-pose.x, -pose.y);
                let l = (dir.0 * dir.0 + dir.1 * dir.1).sqrt().max(1.0);
                let spin = ((self.day as f32 + frame) * 0.35 + p.id as f32)
                    .rem_euclid(std::f32::consts::TAU);
                out.push(Draw {
                    tex: t,
                    pipe: Pipe::Planet,
                    inst: Inst {
                        center: [sx, sy],
                        half: [r, r],
                        rot: 0.0,
                        color: [1.0; 4],
                        extra: [spin, dir.0 / l, dir.1 / l, 0.0],
                        uv: [0.0, 0.0, 1.0, 1.0],
                    },
                });
            }
            if live.sputnik_show {
                self.draw_moons(gfx, out, p, spot.center, true);
            }
        }
        // Объекты системы сзади вперёд по глубинам `Main.dat`: станции (30), астероиды (25),
        // предметы (20), Блазер и Келлер (11), корабли (10), рой перехватчиков (9).
        gfx.stage(tt, 4);
        let tt = gfx.measure();
        self.ship_frames.clear();
        self.rock_frames.clear();
        // На время рисования звезда вынута из self.star. Снять старые пометки до отрисовки станций.
        self.film_tele_fx(star.id);
        self.draw_stations(gfx, out, &ships, scene::Layer::Far);
        // Планеты встают на сцену раньше станций.
        for (id, at) in like_stations {
            self.draw_planet_station(gfx, out, id, at);
        }
        self.draw_terron(gfx, out);
        self.draw_comets(gfx, out, star, r_sys, live.comet, &planets);
        self.draw_asteroids(gfx, out);
        self.draw_items(gfx, out);
        // Пути — над предметами; ракеты (14) — под хвостами (13) и кораблями.
        self.draw_paths(gfx, out, star);
        self.draw_missiles(gfx, out);
        self.draw_tails(gfx, out, &ships);
        self.draw_stations(gfx, out, &ships, scene::Layer::UnderShips);
        gfx.stage(tt, 5);
        let layout = gfx.measure();
        self.draw_ships(gfx, out, &ships);
        gfx.layout_time(layout, false);
        self.draw_pickup(gfx, out, &ships);
        // Бой: рой, эффекты, вспышки и взрывы перед кораблями, числа урона перед взрывами.
        self.draw_fx(gfx, out, &ships);
        self.film_script_fx(gfx);
        self.draw_transitions(gfx, out);
        self.draw_static_fx(gfx, out);
        self.draw_repair_numbers(gfx, out);
        if !self.hail_open() {
            self.draw_rings(gfx, out);
        }
        // Карточки «Вы на планете …» посредине космоса больше нет — экран планеты открывается сам после плёнки посадки.
    }

    /// Очередь появления на сцене: экран открыт — по списку звезды, прибывшие — под стоящими; `ships`
    /// ставятся по ней.
    fn stage_step(&mut self, star: &StarView, ships: &mut [Pose]) {
        if self.sky.pace.opened {
            self.stage = Default::default();
        }
        let here: std::collections::HashSet<u32> = ships.iter().map(|p| p.id).collect();
        let now = star.ships.iter().map(|s| s.id);
        let mut now: Vec<u32> = now.filter(|id| here.contains(id)).collect();
        // Погибший в прошлые сутки, чей взрыв ещё идёт, со сцены не ушёл.
        let tick = self.fx_tick();
        for (p, _) in self.fx_tail.iter().flat_map(|t| t.victims(tick)) {
            if !now.contains(&p.id) {
                now.push(p.id);
            }
        }
        self.stage.ships.step(&now);
        self.stage.ships.sort(ships, |p| p.id);
        let items = self.scene.items.iter();
        let items: Vec<u32> = items
            .filter(|i| self.item_spot(i).is_some())
            .map(|i| i.id)
            .collect();
        self.stage.items.step(&items);
    }

    fn map_xf(&self, gfx: &Gfx) -> impl Fn(f32, f32) -> (f32, f32) + use<> {
        let (w, h) = gfx.size();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for s in &self.stars {
            x0 = x0.min(s.x);
            y0 = y0.min(s.y);
            x1 = x1.max(s.x);
            y1 = y1.max(s.y);
        }
        let m = 80.0;
        let k = ((w - 2.0 * m) / (x1 - x0).max(1.0)).min((h - 2.0 * m - 60.0) / (y1 - y0).max(1.0));
        let ox = (w - (x1 - x0) * k) / 2.0;
        let oy = 60.0 + (h - 60.0 - (y1 - y0) * k) / 2.0;
        move |x, y| (ox + (x - x0) * k, oy + (y - y0) * k)
    }

    fn draw_map(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let xf = self.map_xf(gfx);
        let me = self.me.clone();
        let stars = self.stars.clone();
        for s in &stars {
            let (x, y) = xf(s.x, s.y);
            if let Some(t) = self.star_image(&s.graph) {
                out.push(Draw {
                    tex: t,
                    pipe: Pipe::Sprite,
                    inst: Inst {
                        center: [x, y],
                        half: [11.0, 11.0],
                        rot: 0.0,
                        color: [1.0; 4],
                        extra: [0.0; 4],
                        uv: [0.0, 0.0, 1.0, 1.0],
                    },
                });
            }
            self.label(
                gfx,
                out,
                &s.name,
                12,
                x,
                y + 12.0,
                rgba(0.7, 0.8, 0.95, 0.85),
                true,
            );
            if let Some(m) = &me {
                if m.star == s.id {
                    Self::ring(gfx, out, x, y, 18.0, 2.0, rgba(0.3, 1.0, 0.4, 1.0));
                }
                if m.hyper_to == Some(s.id) {
                    Self::ring(gfx, out, x, y, 18.0, 2.0, rgba(0.3, 0.8, 1.0, 1.0));
                }
                if m.hyper_to.is_none() && m.jump_targets.contains(&s.id) {
                    Self::ring(gfx, out, x, y, 15.0, 1.2, rgba(0.4, 0.7, 1.0, 0.55));
                }
            }
        }
        // Игроки: имена у звёзд.
        let players = self.players.clone();
        let mut per_star: HashMap<u32, u32> = HashMap::new();
        for p in &players {
            let at = p.hyper_to.unwrap_or(p.star);
            let Some(s) = stars.iter().find(|s| s.id == at) else {
                continue;
            };
            let (x, y) = xf(s.x, s.y);
            let n = per_star.entry(at).or_default();
            let mut t = p.name.clone();
            if p.hyper_to.is_some() {
                t.push_str(" (гипер)");
            }
            let c = if Some(p.id) == me.as_ref().map(|m| m.player) {
                rgba(0.4, 1.0, 0.5, 1.0)
            } else {
                rgba(1.0, 0.85, 0.3, 1.0)
            };
            self.label(
                gfx,
                out,
                &t,
                12,
                x + 16.0,
                y - 22.0 + *n as f32 * 13.0,
                c,
                false,
            );
            *n += 1;
        }
    }

    /// Свой корабль в многодневном перелёте (протокол 50): сутки идут без нажатий.
    fn in_flight(&self) -> bool {
        self.me
            .as_ref()
            .is_some_and(|m| me_flight(&self.players, m.ship))
    }

    /// «Взлёт» нажат и ждёт суток — кнопка светится зелёным и не нажимается. «По готовности» взлёт и есть конец хода; в
    /// непрерывных ходах конец хода зажат, пока сутки идут, а взлететь при этом можно.
    fn takeoff_held(&self) -> bool {
        if self.flow.on {
            return self.ready_sent && self.replay.is_none();
        }
        self.turn_held()
    }

    /// Кнопка конца хода зажата: подан «готов» и
    /// сутки ещё не пошли, или ход идёт сам — сервер ведёт сутки без нажатий (многодневный перелёт: маршрут,
    /// следование, атака с преследованием — [`PlayerInfo::flight`]) или корабль в гипере. Сам приказ следовать или
    /// атаковать — не признак: у цели сервер сутки останавливает, приказ остаётся, и кнопка горела зелёной и не
    /// нажималась, хотя ход стоял.
    fn turn_held(&self) -> bool {
        if self.flow.on {
            return self.flow.paused.is_none() && self.replay.is_none();
        }
        let auto = self.in_flight() || self.me.as_ref().is_some_and(|m| m.hyper_to.is_some());
        (self.ready_sent && !self.playing() && self.replay.is_none()) || auto
    }

    /// Дело кнопки, нажатой кодом мода (`ButtonClick`), — сразу после ответа: ни щелчка, ни кадра оно не ждёт.
    fn script_clicked(&mut self) {
        let Some(ui) = self.planet_ui.as_mut() else {
            return;
        };
        let (mut cmds, turn) = (ui.take_out(), ui.take_script_turn());
        // «Конец хода»: Assistant у единственного игрока жмёт его подряд — столько же суток. Иначе — «готов» один раз:
        // второе нажатие у нас сняло бы готовность.
        let mut free = !self.ready_sent && !self.turn_held();
        cmds.retain(|c| {
            !matches!(c, crate::screens::planet_ui::UiCmd::Ready) || std::mem::take(&mut free)
        });
        self.run_ui(cmds);
        if turn && self.solo_planet() {
            self.script_turns = self.script_turns.saturating_add(1);
        } else if turn && free {
            self.act(Action::Ready);
        }
    }

    fn solo_planet(&self) -> bool {
        self.players.len() == 1
            && self.joining.is_empty()
            && !self.flow.on
            && self.replay.is_none()
            && self.me.as_ref().is_some_and(|m| m.landed_on.is_some())
            && self
                .planet_ui
                .as_ref()
                .is_some_and(|ui| matches!(ui.screen_name(), "Planet" | "PlanetNO"))
    }

    fn script_turn_tick(&mut self) {
        if self.script_turns == 0 {
            return;
        }
        if !self.solo_planet()
            || self.quest.is_some()
            || self.lost_box.is_some()
            || self
                .planet_ui
                .as_ref()
                .is_some_and(|u| u.gov_locked() || u.script_busy())
        {
            self.script_turns = 0;
        } else if !self.ready_sent && !self.game_menu_shown() && !self.bug.modal() {
            self.script_turns -= 1;
            self.send(Cmd::Ready(true));
        }
    }

    /// Уведомления о достижениях, полученных сейчас.
    fn achieved(&mut self, keys: &[String]) {
        let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
        if let Some(ui) = self.planet_ui.as_mut() {
            for key in keys {
                ui.achievement_notice(size, key);
            }
        }
    }

    /// Игроков в сети больше одного, и все в перелёте: сутки ждут явного конца хода хоть от кого-то.
    fn all_in_flight(&self) -> bool {
        let on: Vec<&PlayerInfo> = self.players.iter().filter(|p| p.online).collect();
        on.len() > 1 && on.iter().all(|p| p.flight)
    }

    /// Табло сетевой партии в левом верхнем углу кадра — при двоих и больше в сети: ход, игроки, «Ждём: …» или «Все готовы, ждут вас», таймер хода.
    /// Содержимое виджета табло: шапка — ход и состояние, по
    /// карточке на игрока (имя, место, портрет корабля по корпусу, полоса готовности), ниже — нештатные строки.
    /// Пинг для табло (протокол 109) раз в секунду, пока есть свой игрок; первый пинг заводит часы ответа, чтобы
    /// молчащий сервер дал «Нет связи».
    fn ping_tick(&mut self) {
        if self.me.is_none() {
            return;
        }
        let now = self.anim_start.elapsed().as_millis() as u64;
        if self.ping_sent.is_some_and(|t| now < t + PING_EVERY_MS) {
            return;
        }
        self.ping_sent = Some(now);
        self.pong_at.get_or_insert(now);
        // Достижения, ждущие занятого файла профиля.
        let got = crate::screens::achievements::profile_retry(false);
        self.achieved(&got);
        // Свой планетарный бой идёт в другом окне: там игрок и играет.
        if self.robot.is_some() || self.robot_room.is_some() {
            self.touched = Some(Instant::now());
            self.close_soon = None;
        }
        let _ = self.cmd.send(ClientMsg::Ping {
            t: now,
            rtt: self.ping_rtt,
            idle: self
                .touched
                .map(|at| at.elapsed().as_millis().min(u128::from(u32::MAX)) as u32),
        });
    }

    /// Игрок тронул мышь или клавиши: по этому партия знает, что он не отошёл. Без окна не зовётся — такой
    /// клиент не «отходит» никогда.
    pub fn touch(&mut self) {
        self.close_soon = None;
        // Вернулся — серверу об этом сразу: команду отошедшего он ещё считает ничьей.
        let previous = self.touched.replace(Instant::now());
        if previous.is_some_and(|at| at.elapsed() > BACK_AFTER) {
            self.ping_sent = None;
            self.ping_tick();
        }
    }

    /// Окно партии показано: бездействие считается с этого мига.
    pub fn touch_first(&mut self) {
        if self.touched.is_none() {
            self.touch();
        }
    }

    fn board_model(&self) -> Option<crate::screens::party_board::Model> {
        use crate::screens::party_board as pb;
        if !board_wanted(&self.players, &self.joining) {
            return None;
        }
        let me = self.me.as_ref().map(|m| m.player);
        let star = |id| {
            self.stars
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.name.as_str())
        };
        let main = self.planet_ui.as_ref().map(|u| &u.res().cfg.main);
        let away = |p: mv_proto::PlayerId| self.pings.iter().any(|r| r.player == p && r.away_s > 0);
        // Ход ждёт этого игрока: в перелёте сутки идут и без него, отошедшего и занятого боем, квестом или тюрьмой не
        // ждут.
        let held = |p: &PlayerInfo| {
            let free = p.ready || p.flight || p.battle || p.busy || away(p.id);
            p.online && !self.flow.on && !free
        };
        let picked = board_pick(&self.players, me, held);
        let cards = picked
            .iter()
            .map(|&i| &self.players[i])
            .map(|p| {
                let fighting = p.online && p.battle;
                let (state, rgb) = if !p.online {
                    ("вне игры".to_string(), pb::GREY)
                } else if fighting {
                    ("в планетарном бою".to_string(), pb::YELLOW)
                } else if self.flow.on && self.flow.paused.is_some() {
                    ("Пауза".to_string(), pb::YELLOW)
                } else {
                    (
                        pb::place_text(p, star(p.star)),
                        // Непрерывные ходы: готовности нет — все в сети «в игре».
                        if p.ready || self.flow.on {
                            pb::CARD_READY
                        } else {
                            pb::CARD_WAIT
                        },
                    )
                };
                let (state, rgb) = match self.pings.iter().find(|r| r.player == p.id) {
                    Some(r) if p.online && me != Some(p.id) => ping_state(state, rgb, r),
                    _ => (state, rgb),
                };
                let portrait = main
                    .and_then(|m| m.get(&format!("Data.SE.{}.2ImageP", p.graph)))
                    .map(|v| v.rsplit(',').next().unwrap_or(v).trim().to_string());
                pb::Card {
                    player: p.id,
                    name: p.name.clone(),
                    state,
                    rgb,
                    ready: p.online && (p.ready || self.flow.on) && self.flow.paused.is_none(),
                    race: p.race,
                    portrait,
                }
            })
            .collect();
        let playing = self.playing();
        let on: Vec<_> = self.players.iter().filter(|p| p.online).collect();
        // Кто в планетарном бою, суток не держит: готовность — по остальным; в бою все — ждём его конца.
        let (fight, rest): (Vec<&PlayerInfo>, Vec<&PlayerInfo>) = on.iter().partition(|p| p.battle);
        // Севший и занятый квестом хода тоже не держат.
        let rest: Vec<&PlayerInfo> = rest.into_iter().filter(|p| !p.busy).collect();
        let all_ready = !rest.is_empty() && rest.iter().all(|p| p.ready || away(p.id));
        let (status, status_rgb) = if playing || (all_ready && self.joining.is_empty()) {
            ("Обработка хода", pb::GREEN)
        } else if rest.is_empty() && !fight.is_empty() {
            ("Ждём конца боя", pb::YELLOW)
        } else {
            ("Синхронизировано", pb::GREEN)
        };
        // Непрерывные ходы: вместо готовности — режим: срок суток или кто поставил паузу.
        let flow_status = self.flow.on.then(|| match &self.flow.paused {
            Some(who) => (crate::screens::flow_bar::pause_text(who), pb::YELLOW),
            None => (
                crate::screens::flow_bar::period_text(self.flow.speed),
                pb::GREEN,
            ),
        });
        // Свой клиент не получает ответов на пинг — связи с сервером нет (шапка жёлтым).
        let lost = self.pong_at.is_some_and(|a| {
            (self.anim_start.elapsed().as_millis() as u64).saturating_sub(a) > PING_LOST_MS
        });
        let (status, status_rgb) = if lost {
            ("Нет связи".to_string(), pb::YELLOW)
        } else if playing && self.me.as_ref().is_some_and(|m| m.dead.is_some()) {
            ("Ждём итог хода".to_string(), pb::YELLOW)
        } else {
            flow_status.unwrap_or((status.to_string(), status_rgb))
        };
        // Здесь — только то, что происходит с партией: справок о клавишах и прочих обычных подсказок в табло нет.
        let mut lines = Vec::new();
        let rest: Vec<&PlayerInfo> = (self.players.iter().enumerate())
            .filter(|(i, _)| !picked.contains(i))
            .map(|(_, p)| p)
            .collect();
        if !rest.is_empty() {
            let wait = rest.iter().filter(|p| !playing && held(p));
            let wait: Vec<&str> = wait.map(|p| p.name.as_str()).collect();
            lines.push((board_rest(rest.len(), &wait), pb::YELLOW));
        }
        if self.flow.paused.is_some() {
            lines.push((
                crate::screens::flow_bar::period_text(self.flow.speed),
                pb::YELLOW,
            ));
        }
        if self.flow.on && !self.party_paused() && !self.flow.speed.max && self.film_len > 0.0 {
            let end = self.play_from + self.film_len.round() as i64;
            let left = (end - self.clock()).max(0) as u64;
            if left > 0 {
                lines.push((format!("До хода: {} с", left.div_ceil(1000)), pb::YELLOW));
            }
        }
        if !fight.is_empty() && !playing {
            let names: Vec<&str> = fight.iter().map(|p| p.name.as_str()).collect();
            lines.push((format!("Планетарный бой: {}", names.join(", ")), pb::YELLOW));
        }
        // Не сразу: когда ждать некого, бой начинается через миг.
        if let Some(p) = self.robot_wait {
            lines.push((
                format!(
                    "Заявка принята. Ждём конца боя игрока {}",
                    self.player_name(p)
                ),
                pb::YELLOW,
            ));
        } else if self.robot_asking().is_some_and(|t| t.as_millis() > 1200) {
            lines.push(("Бой: ждём ответа напарников".to_string(), pb::YELLOW));
        }
        if !self.joining.is_empty() {
            lines.push((format!("Входят: {}", self.joining.join(", ")), pb::YELLOW));
        }
        if let Some((ms, at)) = self.timer_left
            && !playing
            && !self.flow.on
        {
            let t = ms
                .saturating_sub(at.elapsed().as_millis() as u64)
                .div_ceil(1000);
            lines.push((format!("Таймер хода: {t} с"), pb::YELLOW));
        }
        if let Some((s, at)) = &self.party_board.flash
            && at.elapsed().as_secs_f32() < 6.0
        {
            lines.push((s.clone(), pb::YELLOW));
        }
        let offer = self
            .join_offers
            .last()
            .map(|(o, start)| (o.id, join_offer_text(o, start.elapsed())));
        Some(pb::Model {
            head: format!("Ход {}", self.day),
            status,
            status_rgb,
            cards,
            lines,
            offer,
        })
    }

    /// Виджет табло: `false` — его нет (нет игроков, частей или шрифта), тогда табло строками.
    fn draw_widget(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) -> bool {
        let model = self.board_model();
        let (Some(m), Some(ui)) = (model, self.planet_ui.as_ref()) else {
            self.party_board.set_shown(false);
            return false;
        };
        let res = ui.res();
        let get = |k: &str| {
            if k.starts_with("Bm.PanelSpace2.") {
                res.rgba_vanilla(k)
            } else {
                res.rgba(k)
            }
        };
        if !self.party_board.ready(&get) {
            self.party_board.set_shown(false);
            return false;
        }
        self.party_board.set_height(gfx.size().1 as i32);
        if self.party_board.update(&m, &get) || self.board_tex.is_none() {
            let im = self.party_board.image();
            self.board_tex = Some(match self.board_tex {
                Some(t) => gfx.update(t, &im),
                None => gfx.upload(&im),
            });
        }
        let Some(t) = self.board_tex else {
            return false;
        };
        let off = self.party_board.offset(Instant::now()) as f32;
        let (w, h) = gfx.tex_size(t);
        out.push(Draw {
            tex: t,
            pipe: Pipe::Sprite,
            inst: Inst {
                center: [w / 2.0 - off, h / 2.0],
                half: [w / 2.0, h / 2.0],
                rot: 0.0,
                color: [1.0; 4],
                extra: [0.0; 4],
                uv: [0.0, 0.0, 1.0, 1.0],
            },
        });
        self.party_board.set_shown(true);
        true
    }

    /// Щелчок виджета табло: язычок — в журнал; карточка — камера на корабль игрока, если он в космосе показанной
    /// звезды (и три кольца), иначе строка «Имя — где» на 6 с.
    fn board_click(&mut self, c: crate::screens::party_board::Click) {
        use crate::screens::party_board::{self as pb, Click};
        match c {
            // Предложение войти: ответ серверу, кнопки сняты.
            Click::Offer(id, join) => {
                if let Some(i) = self.join_offers.iter().position(|(o, _)| o.id == id) {
                    let (o, _) = self.join_offers.remove(i);
                    self.log_line(&format!(
                        "предложение войти №{}: {}",
                        o.id,
                        if join {
                            "присоединяюсь"
                        } else {
                            "отказываюсь"
                        }
                    ));
                    let _ = self.cmd.send(ClientMsg::JoinAnswer { id: o.id, join });
                }
            }
            Click::Toggle => self.log_line(&format!(
                "табло: {}",
                if self.party_board.coll {
                    "задвинуто к левому краю"
                } else {
                    "выдвинуто"
                }
            )),
            Click::Card(id) => {
                let Some(p) = self.players.iter().find(|p| p.id == id).cloned() else {
                    return;
                };
                let (_, ships) = self.poses();
                let pose =
                    (self.screen == Screen::System && p.hyper_to.is_none() && p.place_kind == 0)
                        .then(|| ships.iter().copied().find(|s| s.id == p.ship))
                        .flatten();
                if let Some(s) = pose {
                    self.camera.set(s.x.trunc(), s.y.trunc());
                    self.ring_burst(s.x.trunc(), s.y.trunc());
                } else {
                    let star = self
                        .stars
                        .iter()
                        .find(|s| s.id == p.star)
                        .map(|s| s.name.clone());
                    let s = format!("{} — {}", p.name, pb::place_text(&p, star.as_deref()));
                    self.log_line(&format!("табло: щелчок по карточке — {s}"));
                    self.party_board.flash = Some((s, Instant::now()));
                }
            }
        }
    }

    /// Строка чата от сервера — строкой окна: своя — другим цветом имени, без отправителя — служебная.
    fn chat_line(&self, l: mv_proto::ChatLine) -> crate::screens::chat::Line {
        let me = self.me.as_ref().map(|m| m.player);
        let links = l
            .items
            .into_iter()
            .map(|it| (self.link_name(&it), it))
            .collect();
        crate::screens::chat::Line {
            mine: l.from.is_some() && l.from == me,
            sys: l.from.is_none(),
            name: l.name,
            text: l.text,
            links,
        }
    }

    /// Строка при входе — служебной строкой чата, а выключен чат — крупной подсказкой в виде системы.
    fn entry_note_show(&mut self, chat: bool, text: String) {
        self.log_line(&text);
        if chat {
            let line = self.chat_line(mv_proto::ChatLine {
                from: None,
                name: String::new(),
                text,
                items: Vec::new(),
            });
            self.chat.push(line);
        } else {
            self.entry_large = Some(text);
        }
    }

    /// Имя предмета для ссылки в чате — без меток цвета: чат их не разбирает. Обе стороны считают его одинаково,
    /// по нему ссылка и узнаётся в строке.
    fn link_name(&self, it: &mv_proto::ItemInfo) -> String {
        (self.planet_ui.as_ref()).map_or_else(String::new, |u| {
            crate::screens::infoship::plain(&u.item_name(it))
        })
    }

    /// Места частей чата на текущем кадре.
    fn chat_geom(&self) -> crate::screens::chat::Geom {
        self.chat
            .geom(self.frame_px.0 as i32, self.frame_px.1 as i32)
    }

    /// Действие чата: отправить строку серверу, открыть или закрыть окно.
    fn chat_act(&mut self, a: crate::screens::chat::Act) {
        use crate::screens::chat::Act;
        match a {
            Act::Send(text, items) => {
                let _ = self.cmd.send(ClientMsg::Chat { text, items });
            }
            Act::Opened => self.log_line("чат: окно открыто"),
            Act::Closed => self.log_line("чат: окно закрыто"),
        }
    }

    /// Чат партии: кнопка и окно в левом нижнем углу, одним спрайтом 1:1 — когда в партии двое и больше.
    fn draw_chat(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        // Кнопка лежит на корпусе кнопки меню нижней панели: нет панели (торговля с кораблём в космосе) — нет и чата.
        if self.players.len() < 2
            || self
                .planet_ui
                .as_ref()
                .is_some_and(|u| u.space_trade_shown())
        {
            self.chat.shown = false;
            return;
        }
        if let Some(ui) = self.planet_ui.as_ref() {
            let res = ui.res();
            self.chat.load(&|p: &str| res.read_path(p));
        }
        let (sw, sh) = (self.frame_px.0 as i32, self.frame_px.1 as i32);
        self.chat.quest(self.quest.is_some());
        let Some((im, x, y, changed)) = self.chat.image(sw, sh, Instant::now()) else {
            self.chat.shown = false;
            return;
        };
        self.chat.shown = true;
        if changed || self.chat_tex.is_none() {
            self.chat_tex = Some(match self.chat_tex {
                Some(t) => gfx.update(t, &im),
                None => gfx.upload(&im),
            });
        }
        let Some(t) = self.chat_tex else { return };
        let (w, h) = gfx.tex_size(t);
        out.push(Draw {
            tex: t,
            pipe: Pipe::Sprite,
            inst: Inst {
                center: [x as f32 + w / 2.0, y as f32 + h / 2.0],
                half: [w / 2.0, h / 2.0],
                rot: 0.0,
                color: [1.0; 4],
                extra: [0.0; 4],
                uv: [0.0, 0.0, 1.0, 1.0],
            },
        });
        // Ссылка на предмет под мышью — карточка предмета.
        if let Some((it, r)) = self.chat.hover_card().map(|(i, r)| (i.clone(), r))
            && let Some(ui) = self.planet_ui.as_mut()
        {
            let now_ms = self.anim_start.elapsed().as_millis() as u64;
            out.extend(ui.chat_card_draw(gfx, now_ms, (sw, sh), &it, r));
        }
    }

    /// Места частей отчёта об ошибке на текущем кадре.
    fn bug_geom(&self) -> crate::screens::bug_report::Geom {
        self.bug
            .lay
            .geom(self.frame_px.0 as i32, self.frame_px.1 as i32)
    }

    /// Язычок отчёта об ошибке — на любом экране игры, и поверх открытых окон.
    ///
    /// На узком экране окно обмена занимает его весь, и язычок закрывал бы клетки трюма.
    fn bug_tab_shown(&self) -> bool {
        let narrow = self.frame_px.0 < 1200.0 && self.exchange_open();
        self.bug.on && self.bug_allowed() && !narrow
    }

    /// Окно обрыва связи — последнее: после него главное меню со своим язычком.
    fn bug_allowed(&self) -> bool {
        self.lost_box.is_none()
    }

    /// Нажатие левой кнопки — отчёту об ошибке: открытое окно забирает любое, язычок — своё; затем объявлению.
    fn bug_press(&mut self) -> bool {
        let (mx, my) = self.mouse_at();
        let (g, tab) = (self.bug_geom(), self.bug_tab_shown());
        self.lost_box.is_none()
            && (self.bug.mouse_down(&g, mx, my, tab) || self.announce.mouse_down(mx, my))
    }

    /// Отпускание левой кнопки: кнопки окна и язычок.
    fn bug_release(&mut self) -> bool {
        if self.lost_box.is_some() {
            return false;
        }
        let (mx, my) = self.mouse_at();
        let g = self.bug_geom();
        let (taken, act) = self.bug.mouse_up(&g, mx, my, Instant::now());
        self.bug_act(act);
        taken || self.announce.mouse_up(mx, my)
    }

    fn bug_open(&mut self) {
        let act = self.bug.start();
        self.bug_act(act);
    }

    /// Служебная строка отчёта: игрок, ход, звезда, сборка, протокол, моды, размер экрана.
    fn bug_meta(&self) -> String {
        let star = self
            .me
            .as_ref()
            .and_then(|m| self.stars.iter().find(|s| s.id == m.star))
            .map_or_else(|| "-".to_string(), |s| s.name.clone());
        crate::screens::bug_report::meta(
            &format!("{} · ход {} · {star}", self.name, self.day),
            self.frame_px,
        )
    }

    /// Действие окна отчёта об ошибке.
    fn bug_act(&mut self, a: Option<crate::screens::bug_report::Act>) {
        let Some(a) = a else { return };
        // Клавиши полёта и огня не должны остаться нажатыми под окном.
        if self.arcade.is_some() || self.transit.is_some() {
            self.arcade_release_keys();
        }
        let meta = self.bug_meta();
        let cmd = &self.cmd;
        let ask = || {
            let _ = cmd.send(ClientMsg::BugSave);
        };
        let said = self.bug.act(a, || meta, Some(&ask));
        self.log_line(&said);
    }

    /// Отчёт об ошибке: кадр для снимка, ожидание сохранения и итог отправки, спрайты 1:1.
    /// Окно обрыва связи: текст [`Game::lost`] окном-сообщением игры (значок-крест, кнопка «закрыть» —
    /// выход в главное меню, [`Game::lost_close`]); текст сменился (попытки переподключения) — окно заново.
    fn draw_rescue(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        if self.game_menu_shown() || self.end_game_shown || self.screen != Screen::System {
            return;
        }
        let Some(m) = &self.me else { return };
        let Some(d) = m
            .death_status
            .as_ref()
            .filter(|s| !s.can_respawn && !s.capsule_star.is_empty())
        else {
            return;
        };
        if m.dead.is_some_and(|day| self.death_film(day)) {
            return;
        }
        let who = if d.capsule_carrier.is_empty() {
            "Ожидаем помощи".into()
        } else {
            format!(
                "Везёт {}",
                d.capsule_carrier.chars().take(22).collect::<String>()
            )
        };
        let line = format!("Спасательная капсула · {} · {who}", d.capsule_star);
        let timer = d.capsule_left.map_or_else(
            || "Без автовозврата".into(),
            |n| format!("Возврат через {n} сут."),
        );
        let penalty = match d.penalty {
            3 => format!("Штраф {} и износ", d.fine),
            4 => "Потеря корабля".to_owned(),
            _ => "Без штрафа".to_owned(),
        };
        let (w, h) = gfx.size();
        let y = h - 174.0;
        let width = (w - 16.).min(640.);
        Self::rect(
            gfx,
            out,
            (w - width) * 0.5,
            y,
            width,
            76.,
            [0.01, 0.06, 0.10, 0.91],
        );
        self.label(
            gfx,
            out,
            &line,
            17,
            w / 2.,
            y + 5.,
            [0.40, 0.94, 1., 1.],
            true,
        );
        self.label(
            gfx,
            out,
            &format!("{penalty} / {timer}"),
            14,
            w / 2.,
            y + 30.,
            [1.; 4],
            true,
        );
        self.label(
            gfx,
            out,
            "Доставьте на станцию или жилую планету. Esc - меню",
            14,
            w / 2.,
            y + 50.,
            [1.; 4],
            true,
        );
    }
    /// «Партия скоро закроется» — полосой вверху поверх любого экрана.
    fn draw_close_soon(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let Some(text) = self.close_soon.clone() else {
            return;
        };
        let (w, _) = gfx.size();
        let tex = self.text_tex(gfx, &text, 18);
        let width = (gfx.tex_size(tex).0 + 32.0).min(w);
        let color = rgba(0.3, 0.02, 0.02, 0.92);
        Self::rect(gfx, out, (w - width) / 2.0, 64.0, width, 36.0, color);
        let color = rgba(1.0, 0.9, 0.9, 1.0);
        self.label(gfx, out, &text, 18, w / 2.0, 72.0, color, true);
    }

    fn draw_lost(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        // До входа — то же окно: сервер держит вход до конца боя.
        let wait = self.entry_wait.as_ref().filter(|_| self.lost.is_none());
        let icon = match wait {
            Some(_) => crate::screens::msgbox::Icon::Info,
            None => crate::screens::msgbox::Icon::Error,
        };
        let Some(text) = wait.or(self.lost.as_ref()).cloned() else {
            self.lost_box = None;
            return;
        };
        let Some(ui) = self.planet_ui.as_mut() else {
            return;
        };
        if self.lost_box.as_ref().is_none_or(|(t, _)| *t != text) {
            let (w, h) = gfx.size();
            let body = crate::screens::msgbox::error_text(
                &text,
                Some("Крестик внизу закрывает партию и выводит в главное меню."),
            );
            self.lost_box = ui
                .msg_open((w as i32, h as i32), &body, icon, false)
                .map(|mut m| {
                    m.mouse_move(self.mouse.0 as i32, self.mouse.1 as i32);
                    (text, m)
                });
        }
        if let Some((_, m)) = self.lost_box.as_mut() {
            let (d, sounds) = ui.msg_draw(m, gfx, self.now_ms);
            out.extend(d);
            for p in sounds {
                self.audio.play(&p);
            }
        }
    }

    /// Окно обрыва связи закрыто: партия без связи не идёт — выход в главное меню.
    fn lost_close(&mut self) {
        self.lost_box = None;
        (self.lost, self.entry_wait) = (None, None);
        self.log_line("окно связи закрыто: выход в главное меню");
        self.exit_to_menu = true;
    }

    fn draw_announce(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        use crate::screens::announce;
        if let Some(text) = announce::chat_line(&mut self.announce_told) {
            self.log_line(&text);
            let line = self.chat_line(mv_proto::ChatLine {
                from: None,
                name: String::new(),
                text,
                items: Vec::new(),
            });
            self.chat.push(line);
        }
        self.announce.draw(gfx, out, announce::Place::Party);
    }

    fn draw_bug(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let ui = self.planet_ui.as_ref();
        let acts = self
            .bug
            .step(gfx, &|p: &str| ui.and_then(|u| u.res().read_path(p)));
        for a in acts {
            self.bug_act(Some(a));
        }
        let tab = self.bug_tab_shown();
        self.bug.draw(gfx, out, tab);
    }

    fn draw_board(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        // Окну обмена нужен весь экран: на 1280 табло закрыло бы его угол.
        if self.exchange_open() {
            self.party_board.set_shown(false);
            return;
        }
        // Иначе за табло не видно, чей зонд. Положение и свёрнутость не меняем.
        if self
            .planet_ui
            .as_ref()
            .is_some_and(|ui| ui.survey_card_shown())
        {
            self.party_board.set_shown(false);
            return;
        }
        if self.draw_widget(gfx, out) {
            return;
        }
        let me = self.me.as_ref().map(|m| m.ship);
        let timer = self.timer_left.map(|(ms, at)| {
            ms.saturating_sub(at.elapsed().as_millis() as u64)
                .div_ceil(1000)
        });
        let mut lines = board_lines_with(
            self.day,
            &self.players,
            &self.stars,
            me,
            self.playing() || self.flow.on,
            timer.filter(|_| !self.flow.on),
            &self.joining,
        );
        // Непрерывные ходы: в шапке — режим.
        if self.flow.on
            && let Some(head) = lines.first_mut()
        {
            head.0 = format!(
                "Ход {} · {}",
                self.day,
                match &self.flow.paused {
                    Some(who) => crate::screens::flow_bar::pause_text(who),
                    None => crate::screens::flow_bar::period_text(self.flow.speed),
                }
            );
        }
        if lines.is_empty() {
            return;
        }
        let (_, h) = gfx.size();
        let k = h / 720.0;
        let px = (13.0 * k).round().max(10.0) as u32;
        let step = px as f32 + 4.0 * k;
        let (x, y, pad) = (8.0 * k, 8.0 * k, 6.0 * k);
        let mut wmax = 0.0f32;
        for (s, _) in &lines {
            let t = self.text_tex(gfx, s, px);
            wmax = wmax.max(gfx.tex_size(t).0);
        }
        Self::rect(
            gfx,
            out,
            x,
            y,
            wmax + 2.0 * pad,
            lines.len() as f32 * step + 2.0 * pad - 4.0 * k,
            rgba(0.02, 0.04, 0.09, 0.72),
        );
        for (i, (s, c)) in lines.iter().enumerate() {
            self.label(
                gfx,
                out,
                s,
                px,
                x + pad,
                y + pad + i as f32 * step,
                *c,
                false,
            );
        }
    }

    fn draw_ui(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let (w, h) = gfx.size();
        Self::rect(gfx, out, 0.0, 0.0, w, 52.0, rgba(0.02, 0.03, 0.07, 0.85));
        let total = self.players.iter().filter(|p| p.online).count();
        let ready = self.players.iter().filter(|p| p.online && p.ready).count();
        let mut line = format!("День {}", self.day);
        if let Some(s) = &self.star {
            line.push_str(&format!("   ·   {}", s.name));
        }
        if let Some(m) = &self.me
            && let Some(to) = m.hyper_to
        {
            let n = self
                .stars
                .iter()
                .find(|s| s.id == to)
                .map_or("?".into(), |s| s.name.clone());
            line.push_str(&format!("   ·   в гипере до {n}, ещё {} дн.", m.hyper_days));
        }
        line.push_str(&format!("   ·   готовы {ready} из {total}"));
        if self.in_flight() {
            line.push_str("   ·   перелёт");
        }
        if let Some((ms, at)) = self.timer_left {
            let left = ms.saturating_sub(at.elapsed().as_millis() as u64) / 1000;
            line.push_str(&format!("   ·   таймер {left} с"));
        }
        if self.playing() {
            line.push_str("   ·   идёт день");
        }
        if let Some((_, t, end)) = self.fight_tick()
            && t <= end
        {
            line.push_str(&format!("   ·   бой, тик {t}"));
        }
        self.label(
            gfx,
            out,
            &line,
            18,
            14.0,
            6.0,
            rgba(0.9, 0.95, 1.0, 1.0),
            false,
        );
        let st = format!("{}   [{}]", self.status, self.name);
        self.label(
            gfx,
            out,
            &st,
            13,
            14.0,
            30.0,
            rgba(0.65, 0.75, 0.9, 1.0),
            false,
        );
        // Кнопки.
        self.buttons.clear();
        let landed = self.me.as_ref().is_some_and(|m| m.landed_on.is_some());
        let mut items: Vec<(String, Action)> = vec![
            // Непрерывные ходы: пробел — пауза и пуск.
            (
                if self.flow.on {
                    "Пауза и пуск — Пробел"
                } else {
                    "Конец хода — Пробел"
                }
                .into(),
                Action::Ready,
            ),
            (
                if self.screen == Screen::Map {
                    "Система — M"
                } else {
                    "Карта — M"
                }
                .into(),
                Action::Map,
            ),
            (
                format!("Следить — F: {}", if self.follow { "вкл" } else { "выкл" }),
                Action::Follow,
            ),
        ];
        if landed {
            items.insert(1, ("Взлёт — T".into(), Action::TakeOff));
        }
        // На время перелёта — «прервать».
        if self.in_flight() {
            items.insert(1, ("Прервать перелёт — A".into(), Action::Break));
        }
        let mut x = 14.0;
        let y = h - 46.0;
        for (label, a) in items {
            let t = self.text_tex(gfx, &label, 16);
            let (tw, _) = gfx.tex_size(t);
            let bw = tw + 24.0;
            Self::rect(gfx, out, x, y, bw, 34.0, rgba(0.08, 0.14, 0.25, 0.9));
            self.label(
                gfx,
                out,
                &label,
                16,
                x + 12.0,
                y + 6.0,
                rgba(0.9, 0.95, 1.0, 1.0),
                false,
            );
            self.buttons.push(((x, y, bw, 34.0), a));
            x += bw + 10.0;
        }
        // Без форм — прежняя полоса.
        if self.planet_ui.is_none()
            && let Some(l) = self.lost.clone()
        {
            let (first, second) = l
                .split_once(" — ")
                .map_or((l.as_str(), None), |(a, b)| (a, Some(b)));
            let lines = [Some(first), second];
            let width = lines
                .iter()
                .flatten()
                .fold(600_f32, |width, line| {
                    let tex = self.text_tex(gfx, line, 18);
                    width.max(gfx.tex_size(tex).0 + 32.0)
                })
                .min(w);
            Self::rect(
                gfx,
                out,
                (w - width) / 2.0,
                h / 2.0 - 30.0,
                width,
                60.0,
                rgba(0.3, 0.02, 0.02, 0.92),
            );
            let y = h / 2.0 - if second.is_some() { 24.0 } else { 12.0 };
            for (row, line) in lines.into_iter().flatten().enumerate() {
                self.label(
                    gfx,
                    out,
                    line,
                    18,
                    w / 2.0,
                    y + row as f32 * 24.0,
                    rgba(1.0, 0.9, 0.9, 1.0),
                    true,
                );
            }
        }
    }

    // ---------- ввод ----------

    /// Звук по ключу `Sound.<имя>`.
    fn play_key(&self, key: &str) {
        if let Some(p) = self.planet_ui.as_ref().and_then(|u| u.res().path(key)) {
            self.audio.play(&p);
        }
    }

    /// Действие экрана системы. Горячие клавиши звука кнопки не играют; начало суток — `Sound.Turn`.
    fn act(&mut self, a: Action) {
        // Враждебная планета: конец хода открывает правительство, там тюрьма.
        if matches!(a, Action::Ready)
            && !self.flow.on
            && !self.ready_sent
            && self.replay.is_none()
            && self.planet_active()
            && self.planet_ui.as_mut().is_some_and(|u| u.turn_to_gov())
        {
            self.log_line("конец хода на враждебной планете — правительство");
            return;
        }
        match a {
            // Показ своей гибели после плёнки: приказов и конца хода нет, взрыв доигрывает.
            Action::Ready if self.film_locks() && !self.playing() => {}
            // Непрерывные ходы: пробел и кнопка конца хода — пауза и пуск партии; готовности нет.
            Action::Ready
                if !self.flow.on
                    && self.replay.is_none()
                    && self.mods.shift
                    && self.in_flight()
                    && self.me.as_ref().is_some_and(|m| m.hyper_to.is_none()) =>
            {
                self.send(Cmd::BreakFlight);
                self.send(Cmd::ReadyNoFlight);
                self.status = "Одни сутки без продолжения автохода".into();
            }
            Action::Ready if self.flow.on && self.replay.is_none() => {
                let on = self.flow.paused.is_none();
                self.log_line(&format!("→ {}", if on { "пауза" } else { "пуск" }));
                self.send_pause(on);
            }
            Action::Ready
                if self.screen == Screen::System
                    && self.playing()
                    && self.replay.is_none()
                    && self.virtual_ms.is_none()
                    && self.in_flight() =>
            {
                self.act(Action::Break);
            }
            // Вне перелёта — плёнка и эффекты сразу к концу, звуки пропущенного не звучат; «готов» — следующим нажатием.
            // На экране планеты и станции плёнки не видно — нажатие сразу «готов».
            Action::Ready
                if self.screen == Screen::System
                    && !self.planet_active()
                    && self.playing()
                    && self.replay.is_none()
                    && self.virtual_ms.is_none() =>
            {
                self.play_from = self.clock() - 600_000;
                self.fx_heard = Some(u32::MAX / 2);
                // Взрыв своего корабля пропущен вместе с плёнкой — держать экран незачем.
                if let Some(d) = self.me.as_ref().and_then(|m| m.dead) {
                    self.dying_to = Some((d, self.clock()));
                }
                self.log_line("плёнка суток прервана");
            }
            // Заперт в правительстве или в разговоре станции (`GotoGov` ≥ 2): конца хода нет.
            Action::Ready if self.planet_ui.as_ref().is_some_and(|u| u.gov_locked()) => {}
            // С мостика флагмана конца хода нет.
            Action::Ready if self.bridge && !self.ready_sent => {}
            // Повторное нажатие зелёной кнопки — готовность снята, приказы снова можно менять, ход ждёт нового конца
            // хода.
            Action::Ready
                if self.ready_sent
                    && !self.playing()
                    && self.replay.is_none()
                    && !self.in_flight()
                    && self.me.as_ref().is_none_or(|m| m.hyper_to.is_none()) =>
            {
                self.send(Cmd::Ready(false));
                self.log_line("готовность снята");
                self.status = "Готовность снята: можно менять приказы.".into();
            }
            // В гипере конца хода нет (кнопка зажата, сутки ведёт экран перелёта).
            Action::Ready if self.me.as_ref().is_some_and(|m| m.hyper_to.is_some()) => {}
            // Многодневный перелёт между сутками — то же, что на плёнке: перелёт снят, дальше — по концу хода.
            Action::Ready
                if self.screen == Screen::System && self.in_flight() && self.replay.is_none() =>
            {
                self.act(Action::Break);
            }
            Action::Ready => {
                self.probe_home();
                if let Some(u) = self.planet_ui.as_mut() {
                    u.leave_search();
                }
                self.dismiss_projectiles();
                self.play_key("Sound.Turn");
                // `Shift` + конец хода — сутки без продолжения перелёта.
                self.send(if self.mods.shift {
                    Cmd::ReadyNoFlight
                } else {
                    Cmd::Ready(true)
                });
                self.status = "Готов. Ждём остальных…".into();
            }
            Action::Break if self.flow.on => {}
            Action::Break => {
                self.send(Cmd::BreakFlight);
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.move_break_help();
                }
                self.log_line("перелёт прерван");
                self.status = "Перелёт прерван: следующие сутки — по концу хода.".into();
            }
            Action::Map => {
                self.probe_home();
                match map_toggle(self.screen, self.film_locks() && !self.planet_active()) {
                    Some(Screen::System) => self.close_map(),
                    Some(Screen::Map) => self.show_map(),
                    None => {}
                }
            }
            Action::TakeOff => {
                if !self.ready_sent && !self.inflight.contains(&Sent::TakeOff) {
                    self.send(Cmd::TakeOff);
                }
            }
            Action::Follow => {
                let on = !self.follow;
                if on {
                    self.snap_to_me();
                }
                self.follow = on;
            }
        }
    }

    pub fn chat_repeat(&mut self, k: &winit::keyboard::Key) {
        use winit::keyboard::{Key, NamedKey};
        // Окно отчёта об ошибке: повторы набора; `Enter` и `Esc` — только нажатием.
        if self.bug.modal() {
            if !matches!(k, Key::Named(NamedKey::Enter | NamedKey::Escape)) {
                let act = self.bug.key(k, self.mods.ctrl, Instant::now()).flatten();
                self.bug_act(act);
            }
            return;
        }
        if self.chat.focus
            && (!self.game_menu_shown() || self.jump_only())
            && matches!(
                k,
                Key::Named(
                    NamedKey::Backspace
                        | NamedKey::Delete
                        | NamedKey::ArrowLeft
                        | NamedKey::ArrowRight
                )
            )
        {
            self.chat.key_mods(k, self.mods.ctrl, self.mods.shift);
        }
    }

    /// Физическая клавиша нажатия перед [`Self::key`] (имя кода winit; `None` — неизвестна).
    pub fn set_phys_key(&mut self, code: Option<String>) {
        self.phys_key = code;
    }

    /// Экран квеста: `1`…`9` — голос по порядку ответов; `Esc` — меню игры поверх квеста (в нём
    /// «Выход» с вопросом `FormGameMenu.QExit`); прочие клавиши и любые с `Ctrl`, `Shift`, `Alt` — мимо.
    fn quest_key(&mut self, k: &winit::keyboard::Key) {
        use winit::keyboard::{Key, NamedKey};
        if self.mods.ctrl || self.mods.shift || self.mods.alt {
            return;
        }
        match k {
            Key::Named(NamedKey::Escape) => self.menu_req = true,
            Key::Character(c) => {
                if let Some(d) = c.chars().next().and_then(|ch| ch.to_digit(10))
                    && let Some(id) = (self.quest.as_ref())
                        .and_then(|q| crate::screens::pquest::answer_by_key(q, d as usize))
                {
                    self.quest_vote(id);
                }
            }
            _ => {}
        }
    }

    /// Голос за ответ `id` экрана квеста: один до следующего экрана; за свой же ответ второй раз — мимо (сервер на него
    /// экрана не шлёт).
    fn quest_vote(&mut self, id: i32) {
        let me = self.me.as_ref().map(|m| m.player);
        let mine = self.quest.as_ref().is_some_and(|q| {
            (q.answers.iter()).any(|a| a.id == id && me.is_some_and(|m| a.voters.contains(&m)))
        });
        if mine || !self.quest_gate.pass() {
            self.log_line(&format!(
                "квест: голос {id} не ушёл — прежний ещё без ответа"
            ));
            return;
        }
        if let Some(q) = &self.quest {
            self.send(Cmd::QuestVote {
                id,
                run: q.run,
                page: q.page,
            });
        }
    }

    pub fn key(&mut self, k: &winit::keyboard::Key) {
        use winit::keyboard::{Key, NamedKey};
        // Отчёт об ошибке — раньше всех экранов: открытое окно модальное, `Ctrl+F10` открывает его и при
        // скрытом язычке.
        if self.lost_box.is_none() {
            if let Some(act) = self.bug.key(k, self.mods.ctrl, Instant::now()) {
                self.bug_act(act);
                return;
            }
            if self.mods.ctrl && matches!(k, Key::Named(NamedKey::F10)) {
                self.bug_open();
                return;
            }
        }
        // Ролик заявки скрипта — поверх всего: любая клавиша прерывает его.
        if self
            .planet_ui
            .as_ref()
            .is_some_and(|u| u.script_video_playing())
        {
            self.video_skip = true;
            return;
        }
        // Окно обрыва связи — модальное: Enter и Esc закрывают его (выход в главное меню).
        if self.lost_box.is_some() {
            if matches!(k, Key::Named(NamedKey::Enter | NamedKey::Escape)) {
                self.lost_close();
            }
            return;
        }
        // Чат партии с вводом: клавиши — окну (под меню игры).
        if (!self.game_menu_shown() || self.jump_only())
            && let Some(act) = self.chat.key_mods(k, self.mods.ctrl, self.mods.shift)
        {
            if let Some(a) = act {
                self.chat_act(a);
            }
            return;
        }
        // Ручная смена на экране системы: затихнуть и выбрать заново.
        if self.mods.ctrl && matches!(k,Key::Character(c) if c.as_str()=="+") {
            if self.music_screen() == Some("StarMap") {
                self.audio.stop_file();
            }
            return;
        }
        // Рейтинг: клавиши — окну (под меню игры).
        if self.rating_shown() && !self.game_menu_shown() {
            let code = match k {
                Key::Named(NamedKey::Escape) => "Escape".to_string(),
                Key::Named(NamedKey::ArrowUp) => "ArrowUp".to_string(),
                Key::Named(NamedKey::ArrowDown) => "ArrowDown".to_string(),
                Key::Named(NamedKey::ArrowLeft) => "ArrowLeft".to_string(),
                Key::Named(NamedKey::ArrowRight) => "ArrowRight".to_string(),
                Key::Named(NamedKey::Home) => "Home".to_string(),
                Key::Named(NamedKey::End) => "End".to_string(),
                Key::Named(NamedKey::PageUp) => "PageUp".to_string(),
                Key::Named(NamedKey::PageDown) => "PageDown".to_string(),
                Key::Character(c) => c.to_lowercase(),
                _ => return,
            };
            if self.mods.ctrl || self.mods.shift || self.mods.alt {
                return;
            }
            if self.planet_ui.as_mut().is_some_and(|u| u.rating_key(&code)) {
                self.log_line("рейтинг закрыт");
            }
            return;
        }
        // Бортовой журнал: клавиши — окну (под меню игры). Сочетания с `Ctrl` — без `Shift` и `Alt`:
        // под `Ctrl` и `Shift` набирают чит-коды.
        if self.journal_shown() && !self.game_menu_shown() {
            if self.mods.ctrl && (self.mods.shift || self.mods.alt) {
                return;
            }
            let (code, text) = match k {
                Key::Named(NamedKey::Escape) => ("Escape".to_string(), String::new()),
                Key::Named(NamedKey::F1) => ("F1".to_string(), String::new()),
                Key::Named(NamedKey::Enter) => ("Enter".to_string(), String::new()),
                Key::Named(NamedKey::Backspace) => ("Backspace".to_string(), String::new()),
                Key::Named(NamedKey::Delete) => ("Delete".to_string(), String::new()),
                Key::Named(NamedKey::Insert) => ("Insert".to_string(), String::new()),
                Key::Named(NamedKey::Home) => ("Home".to_string(), String::new()),
                Key::Named(NamedKey::End) => ("End".to_string(), String::new()),
                Key::Named(NamedKey::ArrowLeft) => ("ArrowLeft".to_string(), String::new()),
                Key::Named(NamedKey::ArrowRight) => ("ArrowRight".to_string(), String::new()),
                Key::Named(NamedKey::ArrowUp) => ("ArrowUp".to_string(), String::new()),
                Key::Named(NamedKey::ArrowDown) => ("ArrowDown".to_string(), String::new()),
                Key::Named(NamedKey::PageUp) => ("PageUp".to_string(), String::new()),
                Key::Named(NamedKey::PageDown) => ("PageDown".to_string(), String::new()),
                Key::Named(NamedKey::Space) => (" ".to_string(), " ".to_string()),
                Key::Character(c) => (c.to_lowercase(), c.to_string()),
                _ => return,
            };
            let ctrl = self.mods.ctrl;
            let out = self
                .planet_ui
                .as_mut()
                .map(|u| u.journal_key(&code, &text, ctrl))
                .unwrap_or_default();
            self.journal_outs(out);
            return;
        }
        // Буквы и знаки при зажатых вместе `Ctrl` и `Shift` — не сочетания экранов и не ввод в поля: ими набирают чит-коды.
        let coded = self.mods.ctrl && self.mods.shift && matches!(k, Key::Character(_));
        // Окна скриптов знают `Ctrl` сами (`Ctrl+C`, `Ctrl+V`).
        let script = self.planet_ui.as_ref().is_some_and(|u| u.script_open());
        // В партии по готовности перелёт может ждать напарника без ограничения времени.
        if matches!(k, Key::Named(NamedKey::Escape))
            && !self.flow.on
            && self.players.len() > 1
            && self.jump_only()
        {
            self.menu_req = true;
            return;
        }
        // Непрерывные ходы: пробел — пауза и пуск и на экране перелёта.
        if matches!(k, Key::Named(NamedKey::Space)) && self.flow.on && self.jump_only() {
            self.act(Action::Ready);
            return;
        }
        if coded && self.game_menu_shown() && !script {
            return;
        }
        if self.game_menu_shown() {
            if let Some(ui) = self.planet_ui.as_mut() {
                let keymod = i32::from(self.mods.shift)
                    | (i32::from(self.mods.ctrl) << 1)
                    | (i32::from(self.mods.alt) << 2);
                let name = match k {
                    Key::Character(c) => c.to_string(),
                    Key::Named(n) => format!("{n:?}"),
                    _ => String::new(),
                };
                ui.menu_key_code(&name, self.phys_key.as_deref(), keymod);
            }
            // Текст — для поля имени окна сохранения (как набран), код — для кнопок (буква в нижнем регистре).
            let (code, text) = match k {
                Key::Named(NamedKey::Escape) => ("Escape".to_string(), String::new()),
                Key::Named(NamedKey::Enter) => ("Enter".to_string(), String::new()),
                Key::Named(NamedKey::F2) => ("F2".to_string(), String::new()),
                Key::Named(NamedKey::F3) => ("F3".to_string(), String::new()),
                Key::Named(NamedKey::Backspace) => ("Backspace".to_string(), String::new()),
                Key::Named(NamedKey::ArrowUp) => ("ArrowUp".to_string(), String::new()),
                Key::Named(NamedKey::ArrowDown) => ("ArrowDown".to_string(), String::new()),
                Key::Named(NamedKey::PageUp) => ("PageUp".to_string(), String::new()),
                Key::Named(NamedKey::PageDown) => ("PageDown".to_string(), String::new()),
                Key::Named(NamedKey::ArrowRight) => ("ArrowRight".to_string(), String::new()),
                // Каретка поля имени окна сохранения.
                Key::Named(NamedKey::ArrowLeft) => ("ArrowLeft".to_string(), String::new()),
                Key::Named(NamedKey::Home) => ("Home".to_string(), String::new()),
                Key::Named(NamedKey::End) => ("End".to_string(), String::new()),
                Key::Named(NamedKey::Delete) => ("Delete".to_string(), String::new()),
                Key::Named(NamedKey::Space) => (" ".to_string(), " ".to_string()),
                Key::Character(c) => (c.to_lowercase(), c.to_string()),
                _ => return,
            };
            let (ctrl, shift) = (self.mods.ctrl, self.mods.shift);
            if let Some(u) = self.planet_ui.as_mut() {
                u.set_script_mods(ctrl, shift);
            }
            let out = self
                .planet_ui
                .as_mut()
                .and_then(|u| u.game_menu_key(&code, &text));
            self.game_menu_out(out);
            return;
        }
        // Экран квеста закрывает экран места: клавиши — только ему, что бы под ним ни осталось открытым.
        if self.quest.is_some() {
            self.quest_key(k);
            return;
        }
        // Выбор лица при смене подданства: клавиши и ввод имени — окну.
        if self.planet_ui.as_ref().is_some_and(|u| u.face_shown()) {
            let (code, text) = match k {
                Key::Named(NamedKey::Escape) => ("Escape".to_string(), String::new()),
                Key::Named(NamedKey::Enter) => ("Enter".to_string(), String::new()),
                Key::Named(NamedKey::Backspace) => ("Backspace".to_string(), String::new()),
                Key::Named(NamedKey::Space) => (" ".to_string(), " ".to_string()),
                // Клавиши поля имени: раньше доходили только Backspace и знаки.
                Key::Named(
                    n @ (NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
                    | NamedKey::Home
                    | NamedKey::End
                    | NamedKey::Delete),
                ) => (format!("{n:?}"), String::new()),
                // Буква с `Ctrl` — не ввод в поле, а с `Ctrl+Shift` — набор чит-кода.
                Key::Character(_) if self.mods.ctrl => return,
                Key::Character(c) => (c.to_lowercase(), c.to_string()),
                _ => return,
            };
            let mods = self.mods.ctrl || self.mods.shift || self.mods.alt;
            let shift = self.mods.shift;
            let cmds = self
                .planet_ui
                .as_mut()
                .map(|u| u.face_key(&code, &text, mods, shift))
                .unwrap_or_default();
            self.run_ui(cmds);
            return;
        }
        // Окно маскировки: модальное — клавиши только ему, и в космосе тоже.
        if coded && self.planet_ui.as_ref().is_some_and(|u| u.cham_shown()) {
            return;
        }
        if self.planet_ui.as_ref().is_some_and(|u| u.cham_shown()) {
            let code = match k {
                Key::Named(NamedKey::Escape) => "Escape".to_string(),
                Key::Named(NamedKey::Enter) => "Enter".to_string(),
                Key::Named(NamedKey::ArrowUp) => "ArrowUp".to_string(),
                Key::Named(NamedKey::ArrowDown) => "ArrowDown".to_string(),
                Key::Character(c) => c.to_lowercase(),
                _ => return,
            };
            let cmds = self
                .planet_ui
                .as_mut()
                .and_then(|u| u.key(&code))
                .unwrap_or_default();
            self.run_ui(cmds);
            return;
        }
        // Код интерфейса модов: своё окно мода забирает клавиши; на штатном экране —
        // `OnKey` его форм серверу, а клавиша идёт дальше.
        if self.replay.is_none() {
            let name = match k {
                Key::Character(c) => Some(c.to_string()),
                Key::Named(n) => Some(format!("{n:?}")),
                _ => None,
            };
            let text = match k {
                Key::Character(c) => c.to_string(),
                Key::Named(NamedKey::Space) => " ".to_string(),
                _ => String::new(),
            };
            let keymod = i32::from(self.mods.shift)
                | (i32::from(self.mods.ctrl) << 1)
                | (i32::from(self.mods.alt) << 2);
            if let Some(name) = name
                && self
                    .planet_ui
                    .as_mut()
                    .is_some_and(|u| u.ui_code_key(&name, self.phys_key.as_deref(), &text, keymod))
            {
                return;
            }
        }
        if coded {
            return;
        }
        // Повтор плёнки: только без Ctrl, Shift и Alt — пробел (пуск / пауза), `Esc` (выход),
        // `C` (к кораблю); прочее — мимо.
        if self.replay.is_some() {
            if self.mods.ctrl || self.mods.shift || self.mods.alt {
                return;
            }
            match k {
                Key::Named(NamedKey::Space) => self.replay_toggle(),
                Key::Named(NamedKey::Escape) => self.replay_exit(),
                Key::Character(c) if matches!(c.to_lowercase().as_str(), "c" | "с") => {
                    self.snap_to_me()
                }
                _ => {}
            }
            return;
        }
        // Пока на экране оклик, игрок выбирает ответ. Сохранение и быстрая
        // загрузка ждут возврата к приказам.
        if self.hail_open() && is_quick_save_or_load(k) {
            return;
        }
        // Окно обмена с другим игроком забирает все клавиши.
        if self.exchange_open() {
            let named = match k {
                Key::Named(n) => format!("{n:?}"),
                _ => String::new(),
            };
            let text = match k {
                Key::Character(c) => c.as_str(),
                _ => "",
            };
            let act = (self.planet_ui.as_mut()).and_then(|ui| ui.exchange_key(&named, text));
            if let Some(act) = act {
                self.hail_click(act);
            }
            return;
        }
        // ML.Talk: прокрутка ответов работает и во время въезда окна.
        if self.hail_open() && !self.mods.ctrl && !self.mods.alt {
            let scroll = match k {
                Key::Named(NamedKey::ArrowUp) => Some((false, false)),
                Key::Named(NamedKey::ArrowDown) => Some((true, false)),
                Key::Named(NamedKey::PageUp) => Some((false, true)),
                Key::Named(NamedKey::PageDown) => Some((true, true)),
                _ => None,
            };
            if let Some((down, page)) = scroll {
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.hail_scroll(down, page);
                }
                return;
            }
        }
        // Прочие клавиши окна — только `C` и `Esc`, без `Ctrl` и `Alt`: пробел под окном заканчивал ход, и сутки шли,
        // едва разговор закроется. В непрерывных ходах пробел — общая пауза, она нужна и здесь.
        if self.hail_open() {
            let own = match k {
                Key::Named(NamedKey::Escape) => true,
                Key::Named(NamedKey::Space) => self.flow.on,
                Key::Character(c) => matches!(c.to_lowercase().as_str(), "c" | "с"),
                _ => false,
            };
            if !own || self.mods.ctrl || self.mods.alt {
                return;
            }
        }
        // В космической торговле свои клавиши остаются у дочернего окна.
        // Без него принимается только Esc без модификаторов.
        if self.ship_trade_open() {
            let child = self.planet_ui.as_ref().is_some_and(|ui| ui.over_screen());
            let allowed = match k {
                Key::Named(NamedKey::Escape) => {
                    child || !(self.mods.ctrl || self.mods.shift || self.mods.alt)
                }
                Key::Named(
                    NamedKey::Enter
                    | NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
                    | NamedKey::Home
                    | NamedKey::End,
                )
                | Key::Character(_) => child,
                _ => false,
            };
            if !allowed {
                return;
            }
        }
        // Экран системы: клавиши с `Ctrl`, `Alt` и `Shift` — не его.
        if self.screen == Screen::System
            && !self.planet_active()
            && !self.hail_open()
            && !self.planet_ui.as_ref().is_some_and(|u| u.space_script())
            && space_key_off(k, self.mods)
        {
            return;
        }
        // Клавиши нижней панели на планете и корабле без модификаторов.
        // Буквы и цифры сначала проходят обработчики полей, комплектаций и склада.
        if self.planet_active()
            && (self.mods.alt || self.mods.shift || self.mods.ctrl)
            && matches!(
                k,
                Key::Named(
                    NamedKey::Escape
                        | NamedKey::Space
                        | NamedKey::F1
                        | NamedKey::F2
                        | NamedKey::F3
                        | NamedKey::F5
                        | NamedKey::F6
                        | NamedKey::F7
                        | NamedKey::F8
                        | NamedKey::F11
                )
            )
            && self.planet_ui.as_ref().is_some_and(|u| u.plain_keys())
        {
            return;
        }
        // На плёнке суток выбора орудий, разговора, рейтинга и журнала нет, как и у их кнопок; на экранах планеты плёнки не видно.
        let locked = self.film_locks() && !self.planet_active();
        match k {
            Key::Named(NamedKey::Insert) if self.planet_key("Insert") => {}
            Key::Named(NamedKey::F11) if self.planet_key("F11") => {}
            Key::Named(NamedKey::Enter) if self.planet_key("Enter") => {}
            // Прокрутка текста разговора.
            Key::Named(NamedKey::ArrowUp) if self.planet_key("ArrowUp") => {}
            Key::Named(NamedKey::ArrowDown) if self.planet_key("ArrowDown") => {}
            Key::Named(NamedKey::PageUp) if self.planet_key("PageUp") => {}
            Key::Named(NamedKey::PageDown) if self.planet_key("PageDown") => {}
            Key::Named(NamedKey::Backspace) if self.planet_key("Backspace") => {}
            Key::Named(NamedKey::Delete) if self.planet_key("Delete") => {}
            Key::Named(NamedKey::Home) if self.planet_key("Home") => {}
            Key::Named(NamedKey::End) if self.planet_key("End") => {}
            Key::Named(NamedKey::ArrowLeft) if self.planet_key("ArrowLeft") => {}
            Key::Named(NamedKey::ArrowRight) if self.planet_key("ArrowRight") => {}
            Key::Character(c) if self.planet_typed(c) => {}
            // На корабле сначала исполняется OnKey (например, выбор набора артефактов).
            // Нажатие не передаётся нижней панели даже с пустой рукой.
            _ if ship_blocks_panel_key(k)
                && self.planet_active()
                && self
                    .planet_ui
                    .as_ref()
                    .is_some_and(|ui| matches!(ui.top_screen().as_str(), "Ship" | "Scaner")) => {}
            // Окно кода мода поверх космоса (`RunChildForm`): сутки, журнал, быстрые сохранения и клавиши экрана системы
            // (`S`, `M`, `R`…) молчат; `Esc` закрывает окно, `F2`/`F3` работают.
            Key::Named(
                NamedKey::Space
                | NamedKey::Tab
                | NamedKey::F1
                | NamedKey::F5
                | NamedKey::F6
                | NamedKey::F7
                | NamedKey::F8,
            )
            | Key::Character(_)
                if self.planet_ui.as_ref().is_some_and(|u| u.space_script()) => {}
            // Бортовой журнал — с экрана системы и экранов планеты.
            Key::Named(NamedKey::F1)
                if self.screen == Screen::System
                    && self.me.is_some()
                    && !self.hail_open()
                    && !self.ship_trade_open()
                    && self.replay.is_none()
                    && !self.info_by_script()
                    && !locked =>
            {
                self.journal_req = true
            }
            // В режиме поиска инфоцентра пробел — знак поля, а не конец хода.
            Key::Named(NamedKey::Space)
                if self.planet_active() && self.planet_ui.as_ref().is_some_and(|u| u.finding()) =>
            {
                self.planet_typed(" ");
            }
            Key::Named(NamedKey::Space) => self.act(Action::Ready),
            Key::Named(NamedKey::Tab) => self.act(Action::Map),
            // Запомнить цены видимых мест и убрать сообщения о ценах (`F11`) — в режиме
            // приказов.
            Key::Named(NamedKey::Insert) if self.orders_mode() => {
                self.send(Cmd::RememberPrices { obj: None });
                self.play_key("Sound.UserMsgAdd");
            }
            Key::Named(NamedKey::F11) if self.orders_mode() => {
                self.send(Cmd::ClearGoodsMessages);
                self.play_key("Sound.DelMsg");
            }
            // Окно въезжает и выводит текст или крестик выключен — `Esc` тоже не действует.
            Key::Named(NamedKey::Escape)
                if self.hail_open()
                    && (self.planet_ui.as_ref())
                        .is_some_and(|u| u.hail_busy() || u.hail_close_off()) => {}
            Key::Named(NamedKey::Escape) if self.hail_open() => self.hail_answer(None),
            // Торговля с кораблём: `Esc` — назад в разговор.
            // Сперва окно количества или сообщение поверх неё.
            Key::Named(NamedKey::Escape)
                if self.ship_trade_open()
                    && !self.planet_ui.as_ref().is_some_and(|u| u.over_screen()) =>
            {
                self.ship_trade_close()
            }
            Key::Named(NamedKey::Escape) if self.planet_escape() => {}
            Key::Named(NamedKey::Escape) if self.screen == Screen::Map => self.close_map(),
            // Закрывать нечего — меню игры.
            Key::Named(NamedKey::Escape) => self.menu_req = true,
            // Быстрое сохранение: прежние сдвигаются на `QuickSaveExtraSlots` слотов
            // (`QuickSave` → `QuickSave2` → …), новое — `QuickSave`; итог — строкой состояния.
            Key::Named(NamedKey::F5) => {
                if self.save_busy() {
                    return;
                }
                let slots = crate::screens::settings::live().quick_slots;
                self.log_line(&format!("→ быстрое сохранение, слотов {slots}"));
                self.preview_wait(Some("QuickSave".into()));
                self.save_shift = slots;
                let msg = match self.save_view() {
                    Some(view) => ClientMsg::QuickSaveWithView { slots, view },
                    None => ClientMsg::QuickSave { slots },
                };
                self.send_save(msg, false);
            }
            // Быстрая загрузка: `F8` — `QuickSave`, `F7` — `QuickSave2`, `F6` — `QuickSave3`.
            Key::Named(NamedKey::F8) => self.quick_req = Some(1),
            Key::Named(NamedKey::F7) => self.quick_req = Some(2),
            Key::Named(NamedKey::F6) => self.quick_req = Some(3),
            // Окно сохранения и загрузки прямо из игры, без меню.
            // Окно кода мода поверх космоса: `F2`/`F3` закрывают его с кодом 1, следующий экран — сохранение / загрузка; код мода может перебить его своим `FormChange('StarMap')`.
            Key::Named(n @ (NamedKey::F2 | NamedKey::F3))
                if self.planet_ui.as_ref().is_some_and(|u| u.space_script()) =>
            {
                let m = if *n == NamedKey::F2 {
                    crate::screens::game_menu::Out::Save
                } else {
                    crate::screens::game_menu::Out::Load
                };
                let waiting = self.planet_ui.as_ref().is_some_and(|u| u.child_waiting());
                if let Some(u) = self.planet_ui.as_mut() {
                    u.close();
                }
                if waiting {
                    self.child_menu = Some(m);
                    self.child_menu_fence = None;
                } else {
                    self.game_menu_out(Some(m));
                }
            }
            Key::Named(NamedKey::F2) => {
                self.game_menu_out(Some(crate::screens::game_menu::Out::Save));
            }
            Key::Named(NamedKey::F3) => {
                self.game_menu_out(Some(crate::screens::game_menu::Out::Load));
            }
            // Карта галактики: `Enter` и `J` — прыжок к выбранной звезде.
            Key::Named(NamedKey::Enter) if self.screen == Screen::Map && self.hole_pick => {
                self.hole_jump()
            }
            Key::Named(NamedKey::Enter) if self.screen == Screen::Map => self.map_jump(),
            Key::Character(c) => match c.to_lowercase().as_str() {
                "j" | "о" if self.screen == Screen::Map && self.hole_pick => self.hole_jump(),
                "j" | "о" if self.screen == Screen::Map => self.map_jump(),
                "a" | "ф" if self.in_flight() => self.act(Action::Break),
                "m" | "ь" => self.act(Action::Map),
                // В космосе `T` — режим разговора. На карте галактики такой клавиши нет, а взлёт — кнопкой и `F` ангара; клавишей — только без экранов игры.
                "t" | "е"
                    if self.screen == Screen::System
                        && !locked
                        && self.me.as_ref().is_some_and(|m| m.landed_on.is_none()) =>
                {
                    self.toggle_talk()
                }
                "t" | "е" if self.planet_ui.is_none() => self.act(Action::TakeOff),
                // Форсаж — в режиме приказов в обычном космосе; иначе — слежение камеры.
                "f" | "а" if self.orders_mode() && self.in_open_space() => self.afterburner_key(),
                "f" | "а" => self.act(Action::Follow),
                // Повтор плёнки.
                "h" | "р" if self.screen == Screen::System => self.film_open(),
                // Панель оружия — только в режиме приказов.
                "w" | "ц" if self.screen == Screen::System && !self.film_locks() => {
                    self.weapons_open = !self.weapons_open
                }
                // Экран корабля в космосе (`PM_Ship`); на планете клавишу забирает экран планеты.
                "s" | "ы" if self.screen == Screen::System && !self.film_locks() => {
                    self.space_ship = true
                }
                // Рейтинг рейнджеров.
                "r" | "к" if self.screen == Screen::System && !locked => self.rating_req = true,
                // Мостик флагмана: признак флагмана, не в гипере.
                "b" | "и" if self.screen == Screen::System && !self.film_locks() => {
                    self.bridge_key()
                }
                // Цель перехватчиков (`N`): корпус их несёт — режим выбора цели щелчком.
                "n" | "т" if self.screen == Screen::System && !self.film_locks() => {
                    self.toggle_icpt()
                }
                // Режим сканера — только в режиме приказов.
                "i" | "ш" if self.screen == Screen::System && !self.film_locks() => {
                    self.toggle_scan()
                }
                // Окно разговора въезжает и выводит текст — `C` не действует.
                "c" | "с"
                    if self.hail_open()
                        && self.planet_ui.as_ref().is_some_and(|u| u.hail_busy()) => {}
                // «К своему кораблю».
                "c" | "с" => self.center_key(),
                // Камера на ближайшего / самого дальнего доминатора — только в режиме приказов.
                "x" | "ч" if self.screen == Screen::System && !self.film_locks() => {
                    self.snap_to_dominator(false)
                }
                "z" | "я" if self.screen == Screen::System && !self.film_locks() => {
                    self.snap_to_dominator(true)
                }
                // Орудия: `1`…`5` — цель места снимается, выбор переключается; `` ` `` — все
                // годные; `+` — все годные без цели; `−` — снять цели у всех.
                d @ ("1" | "2" | "3" | "4" | "5") if self.screen == Screen::System && !locked => {
                    let k = d.parse::<u8>().unwrap_or(1) - 1;
                    if self.weapon_at(k).is_some_and(|w| w.aim.is_some()) {
                        self.send(Cmd::ClearWeaponTarget { place: k });
                    }
                    self.toggle_weapon(k);
                }
                "`" | "ё" if self.screen == Screen::System => self.weapons_all(),
                "+" | "=" if self.screen == Screen::System && !locked => {
                    self.pick_mode = PickMode::None;
                    let free = (0..5u8)
                        .filter(|&k| self.weapon_at(k).is_some_and(|w| w.aim.is_none()))
                        .fold(0u8, |acc, k| acc | 1 << k);
                    self.weapon_sel = self.selectable_weapons() & free;
                    self.weapon_status();
                }
                "-" if self.screen == Screen::System && !locked => {
                    self.weapon_sel = 0;
                    self.send(Cmd::ClearTargets);
                    if let Some(ui) = self.planet_ui.as_mut() {
                        ui.large_help("Help.ShotCancel");
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// Курсор ушёл из окна. Последняя внутренняя точка больше не действует.
    pub fn mouse_out(&mut self) {
        self.mouse_in = false;
    }

    /// Стрелка нажата или отпущена (прокрутка вида, пока держат).
    pub fn arrow(&mut self, k: &winit::keyboard::Key, down: bool) {
        use winit::keyboard::{Key, NamedKey};
        let i = match k {
            Key::Named(NamedKey::ArrowLeft) => 0,
            Key::Named(NamedKey::ArrowRight) => 1,
            Key::Named(NamedKey::ArrowUp) => 2,
            Key::Named(NamedKey::ArrowDown) => 3,
            _ => return,
        };
        // Стрелки в окне отчёта об ошибке двигают каретку, а не камеру.
        if self.bug.modal() {
            self.arrows = [false; 4];
            return;
        }
        // Нажатие с `Ctrl` или `Alt` — не прокрутка, отпускание останавливает её всегда.
        self.arrows[i] = down && !self.mods.ctrl && !self.mods.alt;
    }

    /// Клавиша и карточка под курсором: отпускание любой и нажатие без `Ctrl`, `Shift`, `Alt` делают
    /// тот же объект «новым» — событие придёт при следующем движении мыши, а после отпускания стрелки — сразу.
    pub fn card_key(&mut self, k: &winit::keyboard::Key, down: bool) {
        use winit::keyboard::{Key, NamedKey};
        let modifier = matches!(
            k,
            Key::Named(NamedKey::Control | NamedKey::Shift | NamedKey::Alt | NamedKey::AltGraph)
        ) || self.mods.ctrl
            || self.mods.shift
            || self.mods.alt;
        if down && modifier {
            return;
        }
        let arrow = matches!(
            k,
            Key::Named(
                NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
                    | NamedKey::ArrowUp
                    | NamedKey::ArrowDown
            )
        );
        self.card_forget(!down && arrow);
    }

    /// Объект под курсором снова «новый»; `now` — без движения мыши.
    fn card_forget(&mut self, now: bool) {
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.card_forget();
        }
        self.card_hold = (!now).then_some(self.mouse);
    }

    /// Курсор на полосе прокрутки у края окна: там курсор `Scroll`.
    fn on_scroll_strip(&self, gfx: &Gfx) -> bool {
        let (w, h) = gfx.size();
        let (x, y) = self.mouse;
        self.mouse_in
            && (x < SCROLL_SENSE
                || x >= w - SCROLL_SENSE
                || y < SCROLL_SENSE
                || y >= h - SCROLL_SENSE)
    }

    /// Прокрутка вида системы: стрелки, пока держат, и курсор у края окна
    /// — шаг `ScrollStep` точек экрана каждые `ScrollTime` мс (в мире — с масштабом клиента); любая прокрутка
    /// снимает слежение за кораблём. Только вид системы без окон поверх.
    fn scroll_tick(&mut self, gfx: &Gfx) {
        let now = self.clock();
        let free = self.screen == Screen::System
            && !self.planet_active()
            && !self.game_menu_shown()
            && !self.journal_shown()
            && !self.rating_shown()
            && self.quest.is_none()
            && !self.hail_open();
        // Стрелки при наборе в чате двигают каретку.
        let typing = self.chat.focus || self.bug.modal() || self.lost_box.is_some();
        let a = |i: usize| f32::from(u8::from(self.arrows[i] && !typing));
        let (mut dx, mut dy) = (a(1) - a(0), a(3) - a(2));
        if free && gfx.window.as_ref().is_none_or(|w| w.has_focus()) {
            let point = self.mouse_in.then_some(self.mouse);
            #[cfg(windows)]
            let point = point.or_else(|| gfx.pointer());
            if let Some(pos) = point {
                let (x, y) = scroll_edge(pos, gfx.size());
                dx += x;
                dy += y;
            }
        }
        let (dx, dy) = (dx.clamp(-1.0, 1.0), dy.clamp(-1.0, 1.0));
        if !free || (dx == 0.0 && dy == 0.0) {
            self.scroll_t = now;
            return;
        }
        let live = crate::screens::settings::live();
        let tick_ms = i64::from(live.scroll_time.max(1));
        let steps = (now - self.scroll_t) / tick_ms;
        if steps <= 0 {
            return;
        }
        self.scroll_t += steps * tick_ms;
        let step = live.scroll_step as f32;
        let d = step * steps.min(10) as f32 / self.zoom;
        self.follow = false;
        self.camera
            .set(self.camera.x + dx * d, self.camera.y + dy * d);
    }

    /// Точка мыши игры, пиксели окна.
    pub fn mouse_at(&self) -> (i32, i32) {
        (self.mouse.0 as i32, self.mouse.1 as i32)
    }

    pub fn mouse_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        self.mouse_in = true;
        if self.lost_box.is_none() {
            let (g, tab) = (self.bug_geom(), self.bug_tab_shown());
            self.bug.hover(&g, x as i32, y as i32, tab);
            // Под окном отчёта об ошибке карточки и курсоры игры не меняются.
            if self.bug.modal() {
                return;
            }
            self.announce.hover(x as i32, y as i32);
        }
        if self.transit_front()
            && let Some(t) = &mut self.transit
        {
            t.movement((x, y));
            return;
        }
        // Окно обрыва связи — модальное.
        if let Some((_, m)) = self.lost_box.as_mut() {
            m.mouse_move(x as i32, y as i32);
            return;
        }
        self.party_board.hover(x as i32, y as i32);
        if let Some((bx, by)) = self.flow_at {
            self.flow_bar.hover(x as i32 - bx, y as i32 - by);
        }
        let g = self.chat_geom();
        self.chat.hover(&g, x as i32, y as i32);
        if self.arcade.is_some() && !self.arcade_ship && !self.cheat_over() {
            // Разговор Келлера посреди боя: бой ждёт, мышь — окну разговора.
            if self.hail_open() {
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.hail_mouse_move(x as i32, y as i32);
                }
            } else if let Some(v) = self.arcade.as_mut() {
                v.mouse_move(x as i32, y as i32);
            }
            return;
        }
        if self.game_menu_shown() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.game_menu_mouse_move(x as i32, y as i32);
            }
            return;
        }
        if self.journal_shown() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.journal_mouse_move(x as i32, y as i32);
            }
            return;
        }
        if self.rating_shown() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.rating_mouse_move(x as i32, y as i32);
            }
            return;
        }
        if self.quest.is_some()
            && let Some(ui) = self.planet_ui.as_mut()
        {
            ui.quest_mouse_move(x as i32, y as i32);
            return;
        }
        if self.hail_open()
            && let Some(ui) = self.planet_ui.as_mut()
            && ui.hail_mouse_move(x as i32, y as i32)
        {
            // Протаскивание по малому радару или по карте под окном.
            if self.radar_drag {
                self.radar_camera();
            } else {
                self.drag_map(x, y);
            }
            return;
        }
        if self.screen == Screen::Map && self.galaxy_shown() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.galaxy_mouse_move(x as i32, y as i32);
            }
            return;
        }
        if self.planet_mouse(false) {
            return;
        }
        self.hud_mouse(None);
        self.map_off = self.off_map();
        if self.radar_drag && self.radar_camera() {
            return;
        }
        // Мышь ушла с карты — на панель, радар или напарников: таскание кончилось.
        if self.drag.is_some() && self.off_map() {
            self.drag = None;
        }
        self.drag_map(x, y);
    }

    /// Мышь экрана системы не на карте: панель, радар, полоса напарников.
    fn off_map(&mut self) -> bool {
        let (x, y) = self.mouse_at();
        self.screen == Screen::System
            && self.planet_ui.as_mut().is_some_and(|ui| {
                ui.hud_covers()
                    || ui.radar_point(x, y).is_some()
                    || ui.radar_partner(x, y).is_some()
            })
    }

    /// Таскание карты: каждое движение сдвигает центр вида на разность точек — без порога и
    /// инерции; первый же сдвиг снимает слежение.
    fn drag_map(&mut self, x: f32, y: f32) {
        let Some((mx, my)) = self.drag.filter(|p| *p != (x, y)) else {
            return;
        };
        self.drag = Some((x, y));
        self.follow = false;
        self.camera.set(
            self.camera.x - (x - mx) / self.zoom,
            self.camera.y - (y - my) / self.zoom,
        );
        self.talk_shifted(false);
    }

    /// Карту под окном разговора сдвинули: оно открывается заново, прежние кольца сняты. `again` — и на
    /// том же месте карты.
    fn talk_shifted(&mut self, again: bool) {
        if !self.hail_open() {
            return;
        }
        self.rings.clear();
        if again {
            self.talk_view = None;
            self.talk_moved = true;
        }
    }

    /// Мышь на радаре экрана системы: центр камеры — в точку под мышью, слежение выключено. `false` — мышь не на радаре.
    fn radar_camera(&mut self) -> bool {
        if self.screen != Screen::System || self.planet_active() {
            return false;
        }
        let (x, y) = (self.mouse.0 as i32, self.mouse.1 as i32);
        // В окне разговора — малый радар окна, иначе радар панели.
        let hail = self.hail_open();
        let Some(p) = self.planet_ui.as_ref().and_then(|u| {
            if hail {
                u.talk_radar_point(x, y)
            } else {
                u.radar_point(x, y)
            }
        }) else {
            return false;
        };
        self.follow = false;
        self.camera.set(p.0, p.1);
        self.talk_shifted(false);
        true
    }

    pub fn wheel(&mut self, d: f32) {
        if self.lost_box.is_none() && self.bug.wheel(d) {
            return;
        }
        if self.transit_front() {
            return;
        }
        if self.lost_box.is_some() {
            return;
        }
        let (mx, my) = self.mouse_at();
        let g = self.chat_geom();
        if (!self.game_menu_shown() || self.jump_only()) && self.chat.wheel(&g, mx, my, d) {
            return;
        }
        if self.game_menu_shown() {
            // Окно сохранения: колесо — как стрелки.
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.game_menu_wheel(d.round() as i32);
            }
            return;
        }
        if self.journal_shown() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.journal_wheel(d.round() as i32);
            }
            return;
        }
        if self.rating_shown() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.rating_wheel(d.round() as i32);
            }
            return;
        }
        if self.quest.is_some() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.quest_wheel(d.round() as i32);
            }
            return;
        }
        // Окно разговора в космосе: колесо над окном — ответы и текст.
        let (mx, my) = (self.mouse.0 as i32, self.mouse.1 as i32);
        if self.hail_open()
            && self
                .planet_ui
                .as_ref()
                .is_some_and(|u| u.hail_busy() || u.hail_hit(mx, my))
        {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.hail_wheel(d);
            }
            return;
        }
        // Карты под боем не видно.
        if self.battle_shown() {
            return;
        }
        // На экране разговора колесо прокручивает текст.
        if self.planet_active() && self.planet_ui.as_mut().is_some_and(|u| u.wheel(d)) {
            return;
        }
        // Масштаб камеры колесом — только с настройкой «Масштаб камеры колесом мыши»; без неё
        // колесо меняет вид приказа по кораблю.
        if !crate::screens::settings::live().camera_zoom {
            self.wheel_order(d);
            return;
        }
        // Масштаб — только у карты системы на экране.
        if self.screen != Screen::System || self.planet_active() {
            return;
        }
        self.wheel_zoomed = true;
        self.zoom = (self.zoom * 1.12f32.powf(d)).clamp(0.05, 3.0);
    }

    /// Клавиши-модификаторы окна.
    pub fn set_mods(&mut self, alt: bool, ctrl: bool, shift: bool) {
        self.mods = crate::screens::ship::Mods { alt, ctrl, shift };
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.set_ctrl(ctrl);
        }
    }

    /// Нажатие на карте в режиме приказов прячет крупную подсказку сразу; на плёнке
    /// она домигивает.
    fn large_hide(&mut self) {
        if !self.film_locks()
            && self.replay.is_none()
            && let Some(ui) = self.planet_ui.as_mut()
        {
            ui.large_hide();
        }
    }

    pub fn right(&mut self, gfx: &Gfx, down: bool) {
        // Кнопка отпущена — таскание кончилось, какое бы окно ни открылось с нажатия.
        if !down {
            self.drag = None;
            self.radar_drag = false;
        }
        if self.transit_front()
            && let Some(t) = &mut self.transit
        {
            t.right(down);
            return;
        }
        if self.bug.modal() || self.lost_box.is_some() {
            return;
        }
        // Ролик заявки скрипта: нажатие правой кнопки прерывает его.
        if self
            .planet_ui
            .as_ref()
            .is_some_and(|u| u.script_video_playing())
        {
            self.video_skip |= down;
            return;
        }
        // Под боем аркады и текстовым квестом карты не видно: приказов ей нет.
        if self.battle_shown() || self.quest.is_some() {
            return;
        }
        if self.game_menu_shown() {
            if down && let Some(ui) = self.planet_ui.as_mut() {
                ui.menu_right_code();
            }
            return;
        }
        if self.journal_shown() || self.rating_shown() {
            return;
        }
        // Окно разговора в космосе: правая кнопка только тянет карту под окном, приказов нет.
        if self.hail_open() && self.arcade.is_none() {
            self.drag = down.then_some(self.mouse);
            return;
        }
        if self.screen == Screen::Map && self.galaxy_shown() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.galaxy_right(down);
            }
            return;
        }
        if self.planet_active()
            && self
                .planet_ui
                .as_mut()
                .is_some_and(|ui| ui.shop_right(down))
        {
            return;
        }
        if self.planet_right(down) {
            return;
        }
        if self.screen == Screen::System
            && !self.planet_active()
            && self.replay.is_none()
            && let Some((id, _)) = self
                .planet_ui
                .as_ref()
                .and_then(|u| u.radar_partner(self.mouse.0 as i32, self.mouse.1 as i32))
        {
            if down {
                let talk = self.partner_action(id, true);
                if !self.film_locks()
                    && let Some(ui) = self.planet_ui.as_mut()
                {
                    ui.hud_right_partner(id, talk);
                }
            }
            self.drag = None;
            return;
        }
        if down
            && !self
                .planet_ui
                .as_ref()
                .is_some_and(|u| u.radar_center_hit(self.mouse.0 as i32, self.mouse.1 as i32))
            && self.radar_camera()
        {
            self.radar_drag = true;
            return;
        }
        if !down {
            self.radar_drag = false;
            return;
        }
        if self.screen != Screen::System {
            self.drag = Some(self.mouse);
            return;
        }
        let coded = self.planet_ui.as_ref().map_or(0, |ui| ui.hud_coded());
        // Правая кнопка на значке сообщения панели космоса — удалить.
        if self.replay.is_none() {
            let cmds = self
                .planet_ui
                .as_mut()
                .map(|ui| ui.hud_right_click())
                .unwrap_or_default();
            self.run_ui(cmds);
        }
        // Панель карту закрывает.
        if self.planet_ui.as_mut().is_some_and(|ui| ui.hud_covers()) {
            return;
        }
        // Карта едет за мышью с нажатия — и в приказах, и на плёнке, и в повторе. Действие кнопки — только в режиме приказов и сразу по нажатию, отпускания не ждёт.
        self.drag = Some(self.mouse);
        if self.film_locks() || self.replay.is_some() {
            return;
        }
        self.large_hide();
        self.hover.again();
        if self.right_ship(gfx)
            && let Some(ui) = self.planet_ui.as_mut()
        {
            ui.hud_right_cut(coded);
        }
        if self.space_ship || self.planet_active() {
            self.drag = None;
        }
    }

    /// Келлер и скрипт боя требуют ответа в самом бою. Оклики ИИ подождут.
    fn hail_in_battle(&self) -> bool {
        (self.arcade.is_some()
            || self.transit.is_some()
            || self.robot.is_some()
            || self.robot_room.is_some())
            && self.hail.as_ref().is_some_and(|h| h.kind != 4)
    }

    /// Окно оклика на экране: вид системы, не на планете, оклик ждёт ответа.
    fn hail_open(&self) -> bool {
        self.hail.is_some()
            && self.hail_after_film.is_none()
            && !self.hail_in_battle()
            && self.screen == Screen::System
            && !self.planet_active()
    }

    /// Ответ на оклик: номер ответа; `None` — «закрыть» / `Esc`, это последний ответ («нет»).
    fn hail_answer(&mut self, id: Option<u32>) {
        // Обычный Esc не должен ни прятать окно, ни отправлять закрытие
        // вместо обязательного выбора. Автоигра продолжает отвечать сама.
        if id.is_none()
            && self.autoplay.is_none()
            && self.hail.as_ref().is_some_and(|h| h.close_disabled)
        {
            return;
        }
        // Прежний ответ ещё в пути.
        if self.hail_sent {
            return;
        }
        let Some(h) = self.hail.as_ref() else {
            return;
        };
        self.hail_after_film = None;
        // Разговор по щелчку (вид 4): `Esc` — закрыть (`Cmd::ShipTalkClose`); следующий экран или `HailClose` — от
        // сервера. До него окно стоит с прежней репликой: убранное на время ответа, оно въезжало заново на каждой
        // реплике.
        let (from, talk, mark) = (h.from, h.kind == 4, h.mark());
        let id = match id {
            None if talk => None,
            id => Some(id.or_else(|| h.answers.last().map(|a| a.id)).unwrap_or(0)),
        };
        self.hail_sent = talk;
        if !talk {
            self.hail = None;
        }
        match id {
            None => {
                self.log_line(&format!("разговор с {from} закрыт"));
            }
            Some(id) => self.log_line(&format!("ответ на оклик {from}: {id}")),
        }
        self.send(Cmd::WindowAnswer { mark, id });
    }

    /// Щелчок в окне разговора: ответ, «закрыть» или кнопки камеры.
    fn hail_click(&mut self, c: crate::screens::planet_ui::HailClick) {
        use crate::screens::planet_ui::HailClick;
        match c {
            HailClick::Answer(id) => self.hail_answer(Some(id)),
            HailClick::Close => self.hail_answer(None),
            HailClick::Exchange(act) => {
                use crate::screens::exchange::Act;
                match act {
                    Act::Put { item, goods, count } => {
                        self.send(Cmd::ExchangePut { item, goods, count })
                    }
                    Act::Money(money) => self.send(Cmd::ExchangeMoney { money }),
                    Act::Ok { rev, ok } => self.send(Cmd::ExchangeOk { rev, ok }),
                    Act::Close => self.hail_answer(None),
                }
            }
            HailClick::CenterShip => {
                if let Some(from) = self.hail.as_ref().map(|h| h.from) {
                    self.hail_center(from);
                }
            }
            HailClick::CenterPlayer => {
                if let Some(me) = self.me.as_ref().map(|m| m.ship) {
                    self.hail_center(me);
                }
            }
            // «В журнал»: заметка — серверу; окно закрывается и открывается над тем же видом карты, в гипере — остаётся
            // открытым.
            HailClick::Note => {
                if let Some(text) = self.planet_ui.as_mut().and_then(|u| u.hail_note()) {
                    self.send(Cmd::UserNote { text, goods: 0 });
                    if self.me.as_ref().is_some_and(|m| m.hyper_to.is_none()) {
                        self.talk_shifted(true);
                    }
                }
            }
            HailClick::Link(crate::screens::talk::LinkTarget::Ship(id)) => self.hail_center(id),
            HailClick::Link(crate::screens::talk::LinkTarget::Planet(id)) => {
                let (planets, _) = self.poses();
                if let Some(p) = planets.iter().find(|p| p.id == id).copied() {
                    let (x, y) = (p.x.trunc(), p.y.trunc());
                    self.talk_shifted(true);
                    self.follow = false;
                    self.camera.set(x, y);
                    self.ring_burst(x, y);
                    self.log_line(&format!(
                        "окно разговора: камера на планету {id} ({x}, {y})"
                    ));
                }
            }
        }
    }

    /// Кнопка окна разговора: центр камеры — место корабля `id` (целое, усечение), три кольца там же; слежение снято.
    fn hail_center(&mut self, id: u32) {
        let (_, ships) = self.poses();
        let Some(p) = ships.iter().find(|p| p.id == id).copied() else {
            self.log_line(&format!("окно разговора: корабля {id} на плёнке нет"));
            return;
        };
        let (x, y) = (p.x.trunc(), p.y.trunc());
        self.follow = false;
        self.camera.set(x, y);
        self.talk_shifted(true);
        self.ring_burst(x, y);
        self.log_line(&format!("окно разговора: камера на {id} ({x}, {y})"));
    }

    /// Окно разговора открылось с новым собеседником: центр карты — на его место, три кольца там же (вид системы,
    /// не бой аркады).
    fn hail_rings(&mut self, id: u32) {
        self.talk_view = None;
        if self.arcade.is_some() || self.screen != Screen::System {
            return;
        }
        let (_, ships) = self.poses();
        if let Some(p) = ships.iter().find(|p| p.id == id).copied() {
            let (x, y) = (p.x.trunc(), p.y.trunc());
            self.camera.set(x, y);
            // Слежение плёнки на этом кончается: оклик приходит на последнем кадре, и недоигранные шаги слежения увели
            // бы камеру с окликнувшего.
            self.follow_from = Some(i32::from(self.frame()));
            self.cam_moving = false;
            self.rings.clear();
            self.ring_burst(x, y);
            self.log_line(&format!(
                "окно разговора открыто: камера на {id} ({x}, {y})"
            ));
        }
    }

    /// Идёт обмен с другим игроком и его окно на экране.
    pub(super) fn exchange_open(&self) -> bool {
        self.hail_open() && self.planet_ui.as_ref().is_some_and(|u| u.exchange_open())
    }

    /// Данные окна обмена — из окна разговора и вида своего корабля.
    fn exchange_sync(&mut self) {
        let Some(ui) = self.planet_ui.as_mut() else {
            return;
        };
        let (Some(h), Some(me)) = (self.hail.as_ref(), self.me.as_ref()) else {
            ui.exchange_set(None);
            return;
        };
        let ships = self.star.as_ref().map_or(&[][..], |s| s.ships.as_slice());
        let ship = ships.iter().find(|s| s.id == h.from);
        let name = self.players.iter().find(|p| p.ship == h.from);
        let data = h.exchange.as_ref().map(|e| crate::screens::exchange::Data {
            info: (**e).clone(),
            name: name.map_or_else(|| h.name.replace('\n', " "), |p| p.name.clone()),
            title: h.name.clone(),
            kind_line: h.kind_line.clone().unwrap_or_default(),
            partner: crate::screens::trade_form::Partner {
                captain: h.captain.clone(),
                ship: ship.and_then(|s| ui.portrait_key(&s.graph)),
            },
            pilot: me.pilot.clone(),
            hold: crate::screens::ship::hold_ordered(&crate::screens::ship::view(me)),
            emblem: me.cargo_emblem.clone(),
        });
        ui.exchange_set(data);
    }

    /// Открыт экран товаров с кораблём-собеседником (окно разговора с товарами, протокол 31).
    pub(super) fn ship_trade_open(&self) -> bool {
        self.hail.as_ref().is_some_and(|h| h.trade.is_some())
    }

    /// Выход с экрана товаров в разговор: экран закрыть, серверу `ShipTradeClose` (ответ — окно с `AfterTrade`).
    pub(super) fn ship_trade_close(&mut self) {
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.close();
            ui.hail_return();
        }
        // Товары окна снять сразу: иначе до ответа сервера экран откроется снова.
        if let Some(h) = self.hail.as_mut() {
            h.trade = None;
        }
        self.send(Cmd::ShipTradeClose);
    }

    /// Дальность радара: надетый исправный радар (вид 45), строка карточки `Radius`; 0 — радара нет.
    pub(super) fn radar_range(&self) -> f32 {
        self.me.as_ref().map_or(0.0, |m| m.radar_range())
    }

    /// Радар годен — без него в космосе не поговорить и при «сверхсканере».
    pub(super) fn radar_ok(&self) -> bool {
        (self.me.as_ref()).is_some_and(|m| m.radar_ok())
    }

    /// Кнопка «Сканер» доступна: годны радар и сканер, а при режиме партии
    /// «сверхсканер» — всегда.
    pub(super) fn scan_ready(&self) -> bool {
        (self.me.as_ref()).is_some_and(crate::screens::space_hud::scan_ready)
    }

    /// Особый выбор скрипта: радиус и цвет круга, пока режим включён.
    pub(super) fn custom_circle(&self) -> Option<(f32, [u8; 3])> {
        let t = self.me.as_ref()?.custom_target.as_ref().filter(|t| t.on)?;
        Some((t.radius as f32, t.color.map(|c| c.clamp(0, 255) as u8)))
    }

    /// `I` и `T` гасят и особый выбор скрипта — без события и подсказки, как щелчок по дыре.
    fn custom_cancel(&mut self) {
        let on = (self.me.as_mut())
            .and_then(|m| m.custom_target.as_mut())
            .is_some_and(|t| std::mem::take(&mut t.on));
        if on {
            self.send(Cmd::CustomTarget {
                obj: mv_proto::script_ref::HOLE,
                click: true,
            });
        }
    }

    /// Круг действия на радаре в режиме приказов: по режиму ([`mode_circle`]), иначе дальность радара —
    /// зелёным, а над предметом без надетого захвата — чёрным.
    pub(super) fn radar_circle(&self, gfx: &Gfx, radar: f32) -> (f32, [u8; 3]) {
        let guns = (self.weapon_sel != 0).then(|| {
            (0..5)
                .filter(|k| self.weapon_sel & (1 << k) != 0)
                .filter_map(|k| self.weapon_at(k).map(|w| w.range))
                .fold(0.0, f32::max)
        });
        let icpt = self.icpt_range();
        mode_circle(self.pick_mode, self.custom_circle(), guns, radar, icpt).unwrap_or_else(|| {
            let bare = self.me.as_ref().is_some_and(|m| m.hook_radius.is_none())
                && self.pick_item_under(gfx).is_some();
            (radar, if bare { [0, 0, 0] } else { [0, 255, 0] })
        })
    }

    /// Режим разговора: включается при годном радаре, снимает выбор орудий и прочие режимы; без радара
    /// клавиша только снимает их — без текста и звука.
    pub(super) fn toggle_talk(&mut self) {
        self.custom_cancel();
        if !self.radar_ok() {
            self.pick_mode.cancel(&mut self.weapon_sel);
        } else {
            self.pick_mode.toggle(PickMode::Talk, &mut self.weapon_sel);
        }
        self.status = if self.pick_mode == PickMode::Talk {
            "Разговор: щелчок по кораблю в радаре.".into()
        } else {
            String::new()
        };
    }

    /// Корпус флагмана своего корабля (протокол 127).
    fn capital(&self) -> Option<&mv_proto::CapitalInfo> {
        self.me.as_ref().and_then(|m| m.capital.as_ref())
    }

    /// Дальность ручной цели перехватчиков — из правил сервера, их меняет мод.
    fn icpt_range(&self) -> f32 {
        self.capital()
            .and_then(|c| c.swarm_range)
            .unwrap_or(ICPT_RANGE)
    }

    /// `B`: мостик — признак флагмана > 0 и не в гипере; ответ сервера — разговор вида `Bridge`.
    fn bridge_key(&mut self) {
        let hyper = self.me.as_ref().is_none_or(|m| m.hyper_to.is_some());
        if self
            .capital()
            .is_some_and(|c| c.flagship > 0 && c.bridge_available)
            && !hyper
            && !self.bridge
        {
            self.pick_mode = PickMode::None;
            self.send(Cmd::BridgeOpen);
        }
    }

    /// `N`: режим цели перехватчиков, если корпус их несёт.
    fn toggle_icpt(&mut self) {
        if self.pick_mode != PickMode::Interceptors
            && !self.capital().is_some_and(|c| c.interceptors)
        {
            return;
        }
        self.pick_mode
            .toggle(PickMode::Interceptors, &mut self.weapon_sel);
        self.status = if self.pick_mode == PickMode::Interceptors {
            "Перехватчики: щелчок по кораблю — цель.".into()
        } else {
            String::new()
        };
    }

    /// Звезда дыры флагмана — выбранная на карте.
    fn hole_jump(&mut self) {
        let star = self.planet_ui.as_ref().and_then(|u| u.galaxy_selected());
        if let Some(star) = star {
            self.log_line(&format!("→ дыра флагмана в {star}"));
            self.send(Cmd::BridgeHole { star });
            self.close_map();
        }
    }

    /// Разговор мостика от сервера (протокол 127): выход `bridge_exit` — к пилотированию, `bridge_map` — карта
    /// галактики в режиме выбора звезды дыры; иначе — экран `RuinsTalk` поверх вида системы.
    fn bridge_talk(&mut self, v: mv_proto::TalkView) {
        match v.exit.as_deref() {
            Some(e @ ("bridge_exit" | "bridge_map")) => {
                self.bridge_left();
                if e == "bridge_map" {
                    self.hole_pick = true;
                    self.act(Action::Map);
                    if let Some(ui) = self.planet_ui.as_mut() {
                        ui.set_galaxy_mode(3);
                    }
                } else {
                    self.bridge_place();
                }
            }
            _ => {
                if !self.bridge {
                    self.space_ship = false;
                    self.leave_planet();
                }
                self.bridge = true;
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.station_talk(&v);
                }
                self.station_talk = Some(v);
            }
        }
    }

    /// Режим сканера: включается при годных сканере и радаре, снимает разговор и выбор орудий;
    /// недоступен — клавиша только снимает их, без текста и звука.
    pub(super) fn toggle_scan(&mut self) {
        self.custom_cancel();
        if self.scan_ready() {
            self.pick_mode.toggle(PickMode::Scan, &mut self.weapon_sel);
        } else {
            self.pick_mode.cancel(&mut self.weapon_sel);
        }
        self.status = if self.pick_mode == PickMode::Scan {
            "Сканер: щелчок по кораблю в радаре.".into()
        } else {
            String::new()
        };
    }

    /// Правила щелчков по кораблям звезды от сервера.
    fn clicks(&self) -> Option<&mv_proto::ClickRules> {
        self.me.as_ref().map(|m| &m.clicks)
    }

    fn ship_by_order(
        &self,
        at: (f32, f32),
        keep: impl Fn(&mv_proto::ShipInfo) -> bool,
    ) -> Option<&mv_proto::ShipInfo> {
        let film = self.film_locks() || self.replay.is_some();
        let hits = self
            .star
            .as_ref()?
            .ships
            .iter()
            .filter(|s| keep(s) && self.ship_hit(s.id))
            .map(|s| {
                // Пристыкованный корабль клиент рисует в точке станции, а приказы ему сервер отвергает («цель не в
                // космосе»): станция впереди него.
                let rank = match (film, s.docked) {
                    (true, _) => u8::from(s.station),
                    (false, true) => 2,
                    (false, false) => u8::from(ruins(s)),
                };
                (rank, s)
            });
        first_under(hits, || self.item_at(at.0, at.1).is_some())
    }

    /// Корабль звезды под мышью: id, имя, точка; `stations` — и станции. Первый по порядку может быть и своим:
    /// того, кто под ним, мышь не находит.
    fn ship_at_mouse(&self, gfx: &Gfx, stations: bool) -> Option<(u32, String, (f32, f32))> {
        let (_, ships) = self.poses();
        let at = self.to_world(gfx, self.mouse.0, self.mouse.1);
        let x = self.ship_by_order(at, |x| stations || !ruins(x))?;
        let p = ships.iter().find(|p| p.id == x.id)?;
        Some((x.id, x.name.clone(), (p.x, p.y)))
    }

    /// Щелчок по кораблю `id` стыкует ([`mv_proto::ShipInfo::dock`]): станция или Террон с днём высадки.
    fn docks(&self, id: u32) -> bool {
        self.star
            .as_ref()
            .is_some_and(|s| s.ships.iter().any(|x| x.id == id && x.dock))
    }

    /// Станция звезды (не Террон).
    fn is_ruins(&self, id: u32) -> bool {
        self.star
            .as_ref()
            .is_some_and(|s| s.ships.iter().any(|x| x.id == id && ruins(x)))
    }

    /// Одинаковая зона и порядок планет для первого и второго нажатия.
    fn planet_hit(
        &self,
        planets: &[Pose],
        (wx, wy): (f32, f32),
    ) -> Option<(&mv_proto::PlanetInfo, f32, f32)> {
        self.star.as_ref()?.planets.iter().find_map(|p| {
            let pose = planets.iter().find(|q| q.id == p.id)?;
            let d = (pose.x - wx).hypot(pose.y - wy);
            (d * self.zoom < (p.draw_r() as f32 * self.zoom).max(10.0) + 6.0).then_some((
                p,
                wx - pose.x,
                wy - pose.y,
            ))
        })
    }

    fn planet_at_mouse(&self, gfx: &Gfx) -> Option<u32> {
        let at = self.to_world(gfx, self.mouse.0, self.mouse.1);
        self.planet_hit(&self.poses().0, at).map(|hit| hit.0.id)
    }

    /// Режим приказов экрана системы: не плёнка, не повтор, не экран планеты и не карта. В непрерывных ходах — и во время плёнки.
    fn orders_mode(&self) -> bool {
        self.screen == Screen::System
            && !self.film_locks()
            && self.replay.is_none()
            && self.me.is_some()
            && !self.planet_active()
    }

    /// Свой корабль в обычном космосе: не на планете, не у станции, не в гипере.
    fn in_open_space(&self) -> bool {
        self.me
            .as_ref()
            .is_some_and(|m| m.landed_on.is_none() && m.docked.is_none() && m.hyper_to.is_none())
    }

    /// Инфоцентр, открытый кодом мода поверх другого экрана.
    fn info_by_script(&self) -> bool {
        (self.planet_ui.as_ref()).is_some_and(|u| u.child_waiting() && u.top_screen() == "Info")
    }

    /// `F`: переключить признак, звук и большая подсказка. Включить — с местом
    /// форсажа, годным двигателем и в обычном космосе, иначе ничего; выключить — всегда.
    fn afterburner_key(&mut self) {
        let Some(me) = self.me.as_ref() else {
            return;
        };
        let mut view = crate::screens::ship::view(me);
        if let Some(ShipChange::Burn(on)) = self
            .ship_changes()
            .find(|c| matches!(c, ShipChange::Burn(_)))
        {
            view.burning = on;
        }
        if !view.burn_key() {
            return;
        }
        let on = !view.burning;
        self.log_line(&format!("форсаж: {}", if on { "вкл" } else { "выкл" }));
        self.send(Cmd::Afterburner { on });
        self.play_key(if on {
            "Sound.ForsageOn"
        } else {
            "Sound.ForsageOff"
        });
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.large_help(if on {
                "Help.ForsageOn"
            } else {
                "Help.ForsageOff"
            });
        }
    }

    /// `Num 0` / `Num .`: подбор предметов — в режиме приказов; `true` — клавиша взята.
    pub fn pickup_key(&mut self, all: bool) -> bool {
        if !self.orders_mode() || !self.in_open_space() || self.mods.ctrl || self.mods.alt {
            return false;
        }
        // Поверх карты окно: цифры набирают в нём.
        if self.chat.focus
            || self.game_menu_shown()
            || self.journal_shown()
            || self.rating_shown()
            || self.bug.modal()
            || self.lost_box.is_some()
            || self.quest.is_some()
            || self.hail_open()
            || self.battle_shown()
            || (self.planet_ui.as_ref()).is_some_and(|u| u.space_script() || u.end_shown())
        {
            return false;
        }
        // Для клавиш список takeable не подходит: они берут и недавно выброшенное.
        if self.me.as_ref().is_none_or(|m| m.hook_radius.is_none()) {
            return true;
        }
        self.log_line(&format!(
            "подбор предметов: {}",
            if all {
                "все"
            } else {
                "в зоне захвата"
            }
        ));
        self.send(Cmd::PickupToggle { all });
        true
    }

    /// Обычный щелчок. Без подходящего захвата команда и отметка не появляются.
    /// Сам список придёт с ответом сервера, повторный щелчок снимает предмет.
    fn pickup_click(&mut self, id: u32) {
        if self.me.as_ref().is_some_and(|m| m.takeable.contains(&id)) {
            self.send(Cmd::PickupItem { item: id });
            self.pick_t0 = None;
        }
    }

    /// Точка своего корабля в плёнке.
    fn my_point(&self) -> Option<(f32, f32)> {
        let me = self.me.as_ref().map(|m| m.ship)?;
        let (_, ships) = self.poses();
        ships.iter().find(|q| q.id == me).map(|q| (q.x, q.y))
    }

    /// Скан корабля под мышью левой кнопкой, по порядку: не корабль, корабль «без скана» или запрет
    /// у игрока (и на себя) — `Help.ScanImpossible`; станция и Террон с днём высадки — обычная стыковка, последней —
    /// `Help.ScanImpossible`; сам игрок — экран своего корабля; дальше радара, и свой транклюкатор, —
    /// `Help.ScanOutRange`; прочее решает сервер (`Cmd::Scan`).
    fn scan_at(&mut self, gfx: &Gfx) {
        let me = self.me.as_ref().map(|m| m.ship);
        let hit = self.ship_at_mouse(gfx, true);
        let banned = |id: &u32| {
            self.me
                .as_ref()
                .is_some_and(|m| m.scan_closed || m.clicks.no_scan.contains(id))
        };
        let help = match (hit, self.my_point()) {
            (None, _) => Some("Help.ScanImpossible"),
            (Some((id, ..)), _) if banned(&id) => Some("Help.ScanImpossible"),
            (Some((id, name, at)), _) if self.docks(id) => {
                self.dock_click(gfx, id, &name, at, true);
                Some("Help.ScanImpossible")
            }
            (Some((id, ..)), _) if Some(id) == me => {
                self.space_ship = true;
                None
            }
            (Some((id, name, at)), Some(m))
                if self.aim_distance(m, (1, id), at) <= self.radar_range() =>
            {
                self.log_line(&format!("→ скан {id} ({name})"));
                self.send(Cmd::Scan { target: id });
                None
            }
            (Some(_), _) => Some("Help.ScanOutRange"),
        };
        if let Some(k) = help
            && let Some(ui) = self.planet_ui.as_mut()
        {
            ui.large_help(k);
        }
    }

    /// Стыковка щелчком: точка — место щелчка относительно станции; `quiet` — отказ сервера не
    /// показывать.
    fn dock_click(&mut self, gfx: &Gfx, id: u32, name: &str, at: (f32, f32), quiet: bool) {
        let (wx, wy) = self.to_world(gfx, self.mouse.0, self.mouse.1);
        let c = Cmd::Dock {
            station: id,
            x: f64::from(wx - at.0),
            y: f64::from(wy - at.1),
        };
        if quiet {
            self.send_quiet(c);
        } else {
            self.send(c);
        }
        self.status = format!("Курс на {name}, стыковка.");
    }

    /// Разговор с кораблём под мышью: не корабль, сам игрок, «без разговора» или запрет у игрока —
    /// `Help.TalkImpossible`; станция — обычная стыковка и последней та же подсказка; дальше радара —
    /// `Help.TalkOutRange`; иначе — `Cmd::ShipTalk`, отказы сервера — кодом. Звезда, у которой стоит Террон, — разговор с
    /// ним, если он не дальше радара, без запретов; `Help.TalkImpossible` — и после разговора, и вместо него.
    /// `true` — разговор запрошен.
    /// `right` — правой кнопкой: у отключённого программой доминатора порядок другой ([`talk_click`]).
    fn talk_at(&mut self, gfx: &Gfx, right: bool) -> bool {
        let range = self.radar_range();
        let hit = self.ship_at_mouse(gfx, true);
        self.talk_star = StarTalk::default();
        if hit.is_none()
            && self.item_under(gfx).is_none()
            && self.asteroid_under().is_none()
            && matches!(
                self.hover_space(gfx),
                Some(crate::screens::planet_ui::SpaceCard::Star { .. })
            )
            && let Some((id, name)) = self.star_terron().map(|t| (t.id, t.name.clone()))
            && self
                .my_point()
                .is_some_and(|m| self.aim_distance(m, (1, id), (0., 0.)) <= range)
        {
            self.play_key("Sound.Talk");
            self.talk_asked = Some(id);
            self.talk_star.ask();
            self.send(Cmd::ShipTalk { ship: id });
            self.status = format!("Разговор: {name}.");
            return true;
        }
        let me = self.me.as_ref().map(|m| m.ship);
        let banned = |id: &u32| {
            me == Some(*id)
                || self
                    .clicks()
                    .is_some_and(|c| c.talk_closed || c.no_talk.contains(id))
        };
        // Доминатор под программой «отключение» — его карточка несёт номер программы.
        let off = |id: u32| {
            let ship = self.star.as_ref()?.ships.iter().find(|s| s.id == id)?;
            Some(ship.card_at(false)?.program == Some(11))
        };
        let help = match hit {
            None => Err(Some("Help.TalkImpossible")),
            Some((id, name, at)) if !banned(&id) && self.is_ruins(id) => {
                self.dock_click(gfx, id, &name, at, true);
                Err(Some("Help.TalkImpossible"))
            }
            Some((id, name, at)) => {
                let near = self
                    .my_point()
                    .is_some_and(|m| self.aim_distance(m, (1, id), at) <= range);
                let click = talk_click(right, off(id).unwrap_or(false), banned(&id), near);
                if click.is_ok() {
                    self.play_key("Sound.Talk");
                    self.talk_asked = Some(id);
                    self.send(Cmd::ShipTalk { ship: id });
                    self.status = format!("Разговор: {name}.");
                }
                click
            }
        };
        if let Err(Some(k)) = help
            && let Some(ui) = self.planet_ui.as_mut()
        {
            ui.large_help(k);
        }
        help.is_ok()
    }

    /// Правая кнопка по кораблю вида системы, только в режиме приказов: снимает режимы и выбор
    /// орудий; сам игрок — экран своего корабля, свой транклюкатор — его экран, всегда; корабль
    /// (не станция) — по настройке `RightClickOnShip`: 0 — скан (при годных сканере и радаре), 1 — разговор, 2 — приказ
    /// по кругу (`order_ship`). На удержании доступна карточка объекта.
    /// `true` — разговор запрошен.
    fn right_ship(&mut self, gfx: &Gfx) -> bool {
        if self.film_locks() || self.replay.is_some() || self.planet_active() {
            return false;
        }
        self.pick_mode.cancel(&mut self.weapon_sel);
        self.custom_end();
        self.status.clear();
        let Some((id, name, at)) = self.ship_at_mouse(gfx, false) else {
            // Планета или станция под мышью — запомнить её цены.
            let obj = self
                .ship_at_mouse(gfx, true)
                .filter(|(id, ..)| self.is_ruins(*id))
                .map(|(id, ..)| id | 0x8000_0000)
                .or_else(|| self.planet_at_mouse(gfx));
            if let Some(obj) = obj {
                self.log_line(&format!("правая кнопка по месту {obj:#x}: запомнить цены"));
                self.send(Cmd::RememberPrices { obj: Some(obj) });
                self.play_key("Sound.UserMsgAdd");
            }
            return false;
        };
        let mode = crate::screens::settings::live().right_click_ship;
        self.log_line(&format!(
            "правая кнопка по кораблю {id} ({name}), RightClickOnShip {mode}"
        ));
        if self.me.as_ref().is_some_and(|m| m.ship == id) {
            self.space_ship = true;
            return false;
        }
        if self.clicks().is_some_and(|c| c.drones.contains(&id)) {
            self.send(Cmd::ScanRight { target: id });
            return false;
        }
        match mode {
            // Сперва дальность; сила сканера, «можно ли читать» и последним запрет — у сервера.
            0 if self.scan_ready() => {
                let near = self
                    .my_point()
                    .is_some_and(|m| self.aim_distance(m, (1, id), at) <= self.radar_range());
                if near {
                    self.log_line(&format!("→ скан {id} ({name})"));
                    self.send(Cmd::ScanRight { target: id });
                } else if let Some(ui) = self.planet_ui.as_mut() {
                    ui.large_help("Help.ScanOutRange");
                }
            }
            1 => return self.talk_at(gfx, true),
            2 => self.order_ship(id, &name, false, false),
            _ => {}
        }
        false
    }

    /// Нажатие левой кнопки окна: второе подряд в той же точке — двойной щелчок.
    pub fn left_press(&mut self, gfx: &Gfx) {
        let now = self.clock().max(0) as u64;
        self.second = self.press.take().filter(|p| {
            let map = self.screen == Screen::Map;
            p.galaxy.is_some() == map
                && (map || crate::screens::settings::live().action_double_click)
                && p.pairs_with(now, self.mouse, paths::double_click_ms())
        });
        self.left_click(gfx);
        self.second = None;
    }

    /// Второе нажатие двойного щелчка по карте: приказ по объекту и через 200 мс конец хода. У
    /// игры второе нажатие — ещё раз обычная левая и за ней действие; здесь — сразу их общий итог: приказы идут через
    /// сервер, и вид приказа, сменённый дважды до ответа, сбился бы.
    fn double_click(&mut self, gfx: &Gfx, first: &Press) {
        // Второе нажатие строит путь заново — значок окончательный сразу.
        self.paths.choice = None;
        self.double_order(gfx, first);
        self.turn_at = Some(self.clock().max(0) as u64 + DOUBLE_TURN_MS);
    }

    /// Конец хода после двойного щелчка — как по пробелу. Экран закрылся, сутки уже пошли или ход ведёт сервер
    /// (перелёт, непрерывные ходы, гипер) — отмена.
    fn double_turn(&mut self) {
        if self.turn_at.is_none_or(|t| self.now_ms < t) {
            return;
        }
        self.turn_at = None;
        if self.screen == Screen::System
            && !self.planet_active()
            && !self.hail_open()
            && !self.game_menu_shown()
            && !self.journal_shown()
            && !self.rating_shown()
            && self.quest.is_none()
            && self.lost_box.is_none()
            && !self.bug.modal()
            && !self.playing()
            && self.replay.is_none()
            && !self.ready_sent
            && !self.turn_held()
            && !self.flow.on
        {
            self.act(Action::Ready);
        }
    }

    /// Приказ двойного щелчка по объекту под мышью.
    fn double_order(&mut self, gfx: &Gfx, first: &Press) {
        if self.at_berth() {
            return;
        }
        let (x, y) = self.to_world(gfx, self.mouse.0, self.mouse.1);
        if let Some((id, name, at)) = self.ship_at_mouse(gfx, true) {
            if self.me.as_ref().is_some_and(|m| m.ship == id) {
                // «Стоп» — ещё раз: первое нажатие могло уйти на отмену режима.
                self.send(Cmd::Stop);
                return;
            }
            if self.docks(id) {
                for cmd in arrival_sequence(
                    (x, y),
                    Cmd::Dock {
                        station: id,
                        x: f64::from(x - at.0),
                        y: f64::from(y - at.1),
                    },
                ) {
                    self.send(cmd);
                }
            } else if first.ship != Some(id) && self.order_on(id).is_none() {
                // Приказ дало первое нажатие; здесь — только если оно ушло на другое (цель орудиям, отмена режима).
                self.order_ship(id, &name, false, false);
            }
            return;
        }
        if let Some((2, id, _, at)) = self.thing_at(x, y) {
            let Some(me) = self.me.as_ref() else {
                return;
            };
            let Some(ship) = self.my_pose(&self.poses().1) else {
                return;
            };
            let take = me.takeable.contains(&id);
            let radius = me.hook_radius.unwrap_or(0.0);
            let (tx, ty) = pickup_approach((ship.x, ship.y), at, radius);
            self.send(Cmd::MoveTo {
                x: tx.into(),
                y: ty.into(),
            });
            // Первым в списке подбора, как бы ни перекинуло отметку первое нажатие; что взять нельзя — только лететь.
            if take {
                self.send(Cmd::PickupFirst { item: id });
            }
            self.pick_t0 = None;
            return;
        }
        let Some(star) = &self.star else {
            return;
        };
        if let Some((planet, dx, dy)) = self.planet_hit(&self.poses().0, (x, y)) {
            let id = planet.id;
            if self.planet_closed(id) {
                self.send(Cmd::MoveTo {
                    x: x.into(),
                    y: y.into(),
                });
            } else {
                for cmd in arrival_sequence(
                    (x, y),
                    Cmd::LandAt {
                        planet: id,
                        x: f64::from(dx),
                        y: f64::from(dy),
                    },
                ) {
                    self.send(cmd);
                }
            }
        } else if on_star((x, y), star.radius) {
            // Своего действия у звезды нет — приказ обычной левой.
            self.send(Cmd::MoveStar {
                x: x.into(),
                y: y.into(),
            });
        } else if !self.me.as_ref().is_some_and(|m| m.no_jump)
            && let Some(hole) = star
                .holes
                .iter()
                .find(|h| !h.closed && (h.x - x).hypot(h.y - y) < self.hole_radius(h))
        {
            for cmd in arrival_sequence(
                (x, y),
                Cmd::Hole {
                    hole: hole.id,
                    x: x.into(),
                    y: y.into(),
                },
            ) {
                self.send(cmd);
            }
        } else {
            // Точку переносит сервер: без коротких последних суток пути.
            self.send(Cmd::MoveClick {
                x: x.into(),
                y: y.into(),
            });
        }
    }

    /// Приказ игрока по кораблю: 1 — атака с преследованием, 2 — «рядом», 3 — «на дистанции выстрела».
    fn order_on(&self, id: u32) -> Option<u8> {
        self.ship_order().filter(|o| o.0 == id).map(|o| o.1)
    }

    fn ship_changes(&self) -> impl Iterator<Item = ShipChange> {
        self.inflight_ship
            .iter()
            .rev()
            .filter_map(|(_, change)| *change)
            .chain(self.ship_accepted)
    }

    fn ship_order(&self) -> Option<(u32, u8)> {
        let me = self.me.as_ref()?;
        for change in self.ship_changes() {
            match change {
                ShipChange::Order(ship, mode) => return Some((ship, mode)),
                ShipChange::ClearOrder => return None,
                ShipChange::Burn(_) => {}
            }
        }
        me.attack.map(|id| (id, 1)).or_else(|| {
            me.follow
                .map(|(id, mode)| (id, if mode == 0 { 2 } else { 3 }))
        })
    }

    /// Колесо мыши в режиме приказов: приказ по тому же кораблю — вверх 1 → 2 → 3 → 1, вниз
    /// обратно, где бы ни стояла мышь. Приказа по кораблю нет — ничего.
    fn wheel_order(&mut self, d: f32) {
        if d == 0.0
            || self.screen != Screen::System
            || self.planet_active()
            || self.hail_open()
            || self.film_locks()
            || self.replay.is_some()
        {
            return;
        }
        let Some((id, _)) = self.ship_order() else {
            return;
        };
        let name = self
            .star
            .as_ref()
            .and_then(|s| s.ships.iter().find(|x| x.id == id))
            .map(|x| x.name.clone());
        if let Some(name) = name {
            self.order_ship(id, &name, d < 0.0, false);
        }
    }

    /// Приказ по кораблю щелчком: повторный щелчок по тому же кораблю — по кругу 1 → 2 → 3 → 1
    /// (`back` — колесом вниз — 3 → 2 → 1 → 3), первый — по `DefaultOrder` (0 — по отношению, 1 — атака с
    /// преследованием, 2 — «рядом», 3 — «на дистанции выстрела»). Отказы — от сервера. `click` — обычный щелчок левой:
    /// только у него смена приказа меняет значок с задержкой.
    fn order_ship(&mut self, id: u32, name: &str, back: bool, click: bool) {
        let before = self.order_on(id);
        let next = next_ship_order(before, back, crate::screens::settings::live().default_order);
        // Вид команды: 0 «рядом», 1 «на дистанции», 2 атака, 3 по отношению.
        let (mode, help, what) = match next {
            1 => (2, Some("Help.MoveAuto"), "атака с преследованием"),
            2 => (0, Some("Help.MoveNear"), "рядом"),
            3 => (1, Some("Help.MoveShot"), "на дистанции выстрела"),
            _ => (3, None, "по отношению"),
        };
        let live = crate::screens::settings::live();
        self.paths.choice = before
            .filter(|_| click && live.action_double_click && live.right_click_ship != 2)
            .map(|was| (self.now_ms, order_icon(was)));
        self.send(Cmd::Follow { ship: id, mode });
        self.status = format!("Приказ по кораблю {name}: {what}.");
        if let Some(k) = help
            && let Some(ui) = self.planet_ui.as_mut()
        {
            ui.large_help(k);
        }
    }

    /// Годные орудия по местам (бит `k` — место `k`): надето, не сломано.
    fn usable_weapons(&self) -> u8 {
        self.me
            .as_ref()
            .map_or(0, |m| crate::screens::space_hud::weapon_masks(&m.gear).0)
    }

    /// Орудия, которые можно выбрать: годные, кроме ракетного без зарядов.
    fn selectable_weapons(&self) -> u8 {
        self.me
            .as_ref()
            .map_or(0, |m| crate::screens::space_hud::weapon_masks(&m.gear).1)
    }

    /// Орудие на месте `k` (0…4): надетое, с данными орудия.
    fn weapon_at(&self, k: u8) -> Option<&mv_proto::WeaponInfo> {
        self.me.as_ref().and_then(|m| {
            m.gear
                .iter()
                .find(|i| i.installed && i.place == Some(k) && i.weapon.is_some())
                .and_then(|i| i.weapon.as_ref())
        })
    }

    /// Кнопка орудия `PS_W<k>`, только в режиме приказов: режим разговора снимается; у орудия была
    /// цель — цель снимается и выбор гаснет; иначе выбор переключается (негодное не выбирается).
    fn weapon_button(&mut self, k: u8) {
        self.card_forget(false);
        if self.film_locks() {
            return;
        }
        self.pick_mode = PickMode::None;
        if self.weapon_at(k).is_some_and(|w| w.aim.is_some()) {
            self.send(Cmd::ClearWeaponTarget { place: k });
            self.weapon_sel &= !(1 << k);
            self.weapon_status();
            return;
        }
        self.toggle_weapon(k);
    }

    /// «Все годные»: цели орудий снимаются, выбраны —
    /// все годные.
    fn weapons_all(&mut self) {
        if self.film_locks() {
            return;
        }
        self.pick_mode = PickMode::None;
        self.send(Cmd::ClearTargets);
        self.weapon_sel = self.selectable_weapons();
        self.weapon_status();
    }

    /// Кнопки орудий для панели: места нет, пусто, негодно, выбрано, с целью, готово; значок —
    /// значок предмета.
    fn weapon_slots(&self) -> Vec<crate::screens::space_hud::WeaponSlot> {
        use crate::screens::space_hud::{WeaponSlot, WeaponState};
        let Some(me) = self.me.as_ref() else {
            return vec![WeaponSlot::default(); 5];
        };
        let usable = self.usable_weapons();
        (0..5u8)
            .map(|k| {
                if k >= me.slots.weapons {
                    return WeaponSlot::default();
                }
                let Some(it) = me
                    .gear
                    .iter()
                    .find(|i| i.installed && i.place == Some(k) && i.weapon.is_some())
                else {
                    return WeaponSlot {
                        state: WeaponState::Empty,
                        icon: None,
                        name: None,
                    };
                };
                let state = if usable & (1 << k) == 0 {
                    WeaponState::Bad
                } else if self.weapon_sel & (1 << k) != 0 {
                    WeaponState::Selected
                } else if it.weapon.as_ref().is_some_and(|w| w.aim.is_some()) {
                    WeaponState::Target
                } else {
                    WeaponState::Ready
                };
                WeaponSlot {
                    state,
                    icon: crate::screens::shop::icon_key(it),
                    name: self
                        .planet_ui
                        .as_ref()
                        .map(|u| crate::screens::shop::name(it, &|k| u.lang(k))),
                }
            })
            .collect()
    }

    /// Одинаковый порядок для курсора и приказа. Ракета проверяется первой.
    fn weapon_target_at(
        &self,
        ships: &[Pose],
        wx: f32,
        wy: f32,
    ) -> Option<(u8, u32, String, (f32, f32))> {
        if let Some((m, p)) = self.missile_under(wx, wy) {
            let name = self
                .planet_ui
                .as_ref()
                .and_then(|ui| ui.lang(&format!("Items.Weapon.Missile.{}.Name", m.graph_code())))
                .unwrap_or_else(|| "ракета".into());
            return Some((4, p.id, name, (p.x, p.y)));
        }
        if self.own_under((wx, wy)) {
            return None;
        }
        self.aim_ship_under(ships, (wx, wy))
            .map(|hit| (1, hit.id, hit.name, hit.at))
            .or_else(|| self.thing_at(wx, wy))
    }

    fn live_blind(&self) -> bool {
        self.me.as_ref().is_some_and(|m| m.health_fx & 1 != 0)
    }

    fn ship_blind(&self) -> bool {
        self.replay
            .as_ref()
            .map_or_else(|| self.live_blind(), |r| r.sight.ships)
    }

    fn own_under(&self, at: (f32, f32)) -> bool {
        let me = self.me.as_ref().map(|m| m.ship);
        self.ship_by_order(at, |_| true)
            .is_some_and(|x| Some(x.id) == me)
    }

    fn aim_ship_under(&self, ships: &[Pose], at: (f32, f32)) -> Option<AimShip> {
        let me = self.me.as_ref().map(|m| m.ship);
        let x = self.ship_by_order(at, |x| Some(x.id) != me)?;
        let p = ships.iter().find(|p| p.id == x.id)?;
        Some(AimShip {
            id: x.id,
            name: x.name.clone(),
            at: (p.x, p.y),
            dock: x.dock,
        })
    }

    /// Предмет (вид 2) или астероид (вид 3) под точкой мира `(wx, wy)` — цель орудий: предмет по
    /// прямоугольнику картинки, иначе астероид по холсту; вид, номер, имя для строки состояния,
    /// точка мира.
    fn thing_at(&self, wx: f32, wy: f32) -> Option<(u8, u32, String, (f32, f32))> {
        let frame = self.frame();
        let item = self.item_at(wx, wy).map(|i| (2u8, i.id, 0., (i.x, i.y)));
        let rock = || {
            self.film.as_ref().and_then(|f| {
                f.sample_asteroids(frame)
                    .into_iter()
                    .find(|a| self.rock_hit(a.id))
                    .map(|a| (3u8, a.id, 0., (a.x, a.y)))
            })
        };
        item.or_else(rock).map(|(k, id, _, at)| {
            let name = if k == 2 {
                "предмет"
            } else {
                "астероид"
            };
            (k, id, name.to_string(), at)
        })
    }

    /// Посадки на планету своей звезды нет: доминаторы, обитаемая планета звезды особой фракции или
    /// запрет скрипта `NoLanding` — щелчок по ней ведёт в точку.
    fn planet_closed(&self, planet: u32) -> bool {
        self.star.as_ref().is_some_and(|star| {
            let faction = self.stars.iter().any(|s| s.id == star.id && s.faction);
            star.planets.iter().any(|p| {
                p.id == planet && (p.no_landing || p.owner == 5 || (faction && p.owner != 6))
            })
        })
    }

    /// Клавиша орудия `k`: негодное не выбирается; ракетное без зарядов гасит весь выбор — молча, без строки и звука; иначе выбор переключается.
    fn toggle_weapon(&mut self, k: u8) {
        self.pick_mode = PickMode::None;
        if self.selectable_weapons() & (1 << k) == 0 {
            if self.usable_weapons() & (1 << k) != 0 {
                self.weapon_sel = 0;
            } else {
                self.status = format!("Орудия {} нет или оно негодно.", k + 1);
            }
            return;
        }
        self.weapon_sel ^= 1 << k;
        self.weapon_status();
    }

    fn weapon_status(&mut self) {
        let on: Vec<String> = (0..5)
            .filter(|k| self.weapon_sel & (1 << k) != 0)
            .map(|k| (k + 1).to_string())
            .collect();
        self.status = if on.is_empty() {
            "Орудия не выбраны.".into()
        } else {
            format!("Орудия {}: щелчок по кораблю — атака.", on.join(", "))
        };
    }

    pub fn left_click(&mut self, gfx: &Gfx) {
        if self.bug_press() {
            return;
        }
        if self.transit_front()
            && let Some(t) = &mut self.transit
        {
            t.down();
            return;
        }
        self.chat_link_pressed = false;
        self.video_left_down = false;
        if self
            .planet_ui
            .as_ref()
            .is_some_and(|u| u.script_video_playing())
        {
            self.video_skip = true;
            self.video_left_down = true;
            return;
        }
        // Окно обрыва связи забирает любой щелчок.
        if let Some((_, m)) = self.lost_box.as_mut() {
            m.mouse_down();
            return;
        }
        if self.arcade.is_some() && !self.arcade_ship && !self.cheat_over() {
            if self.hail_open() {
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.hail_mouse_down();
                }
            } else if let Some(v) = self.arcade.as_mut() {
                v.mouse_down();
            }
            return;
        }
        if self.jump_only() {
            let (mx, my) = self.mouse_at();
            let g = self.chat_geom();
            let _ = self.party_board.mouse_down(mx, my)
                || self.flow_bar_down(mx, my)
                || self.chat.mouse_down(&g, mx, my);
            return;
        }
        if self.game_menu_shown() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.game_menu_mouse_down();
            }
            return;
        }
        if self.journal_shown() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.journal_mouse_down();
            }
            return;
        }
        if self.rating_shown() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.rating_mouse_down();
            }
            return;
        }
        // Ссылка на предмет в чат: `Shift` + левая по предмету, у которого показана карточка.
        if self.mods.shift
            && self.chat.on
            && self.players.len() >= 2
            && self.screen != Screen::Map
            && let Some(it) = self
                .planet_ui
                .as_ref()
                .and_then(|ui| ui.shown_card())
                .cloned()
        {
            let name = self.link_name(&it);
            self.chat_link_pressed = true;
            if !name.is_empty() && self.chat.add_link(&name, it) {
                self.log_line(&format!("чат: ссылка на предмет «{name}»"));
            }
            return;
        }
        // Виджет табло: язычок и карточки.
        let (mx, my) = self.mouse_at();
        if self.party_board.mouse_down(mx, my) {
            return;
        }
        // Панель непрерывных ходов.
        if self.flow_bar_down(mx, my) {
            return;
        }
        // Чат партии: кнопка и окно; щелчок мимо — клавиатура игре.
        let g = self.chat_geom();
        if self.chat.mouse_down(&g, mx, my) {
            return;
        }
        // Экран квеста: полосы прокрутки — на нажатие, прочие щелчки — на отпускание.
        if self.quest.is_some() {
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.quest_mouse_down();
            }
            return;
        }
        // Окно разговора: малый радар — центр камеры и протаскивание; окно — его щелчки; мимо окна —
        // карта под ним тянется, приказов нет.
        if self.hail_open() {
            let (mx, my) = (self.mouse.0 as i32, self.mouse.1 as i32);
            let button = self
                .planet_ui
                .as_ref()
                .is_some_and(|u| u.hail_button(mx, my));
            if self.planet_ui.as_ref().is_some_and(|u| u.hail_busy()) {
                return;
            }
            if !button && self.radar_camera() {
                self.radar_drag = true;
                self.log_line(&format!("окно разговора: малый радар ({mx}, {my})"));
            } else if button || self.planet_ui.as_ref().is_some_and(|u| u.hail_hit(mx, my)) {
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.hail_mouse_down();
                }
            } else {
                self.drag = Some(self.mouse);
                self.log_line(&format!("окно разговора: мимо окна ({mx}, {my}) — карта"));
            }
            return;
        }
        if self.screen == Screen::Map && self.galaxy_shown() {
            let route_key = self.mods.ctrl || self.mods.shift || self.mods.alt;
            let picked = self
                .planet_ui
                .as_mut()
                .and_then(|ui| ui.galaxy_mouse_down(route_key, self.mods.alt));
            if let Some(star) = picked {
                if self
                    .second
                    .as_ref()
                    .is_some_and(|prev| prev.galaxy == Some(star))
                {
                    self.map_jump();
                } else {
                    self.press = Some(Press {
                        t: self.clock().max(0) as u64,
                        at: self.mouse,
                        galaxy: Some(star),
                        ship: None,
                    });
                }
            }
            return;
        }
        if self.planet_mouse(true) || self.hud_mouse(Some(gfx)) {
            return;
        }
        // Повтор плёнки: щелчок по сцене приказов не даёт, по радару — вид в эту точку.
        if self.replay.is_some() {
            self.radar_drag = self.radar_camera();
            return;
        }
        if self.screen == Screen::System
            && !self.planet_active()
            && self
                .planet_ui
                .as_ref()
                .is_some_and(|u| u.radar_center_hit(self.mouse.0 as i32, self.mouse.1 as i32))
        {
            // Как клавиша `C`: камера на корабль и, в режиме приказов, три кольца.
            self.center_key();
            return;
        }
        if self.radar_camera() {
            self.radar_drag = true;
            return;
        }
        let (mx, my) = self.mouse;
        if let Some(&(_, a)) = self
            .buttons
            .iter()
            .find(|((x, y, w, h), _)| mx >= *x && mx <= x + w && my >= *y && my <= y + h)
        {
            self.act(a);
            return;
        }
        let in_hyper = self.me.as_ref().is_some_and(|m| m.hyper_to.is_some());
        if self.screen == Screen::Map || in_hyper {
            let xf = self.map_xf(gfx);
            let hit = self
                .stars
                .iter()
                .map(|s| {
                    let (x, y) = xf(s.x, s.y);
                    (s.id, s.name.clone(), (x - mx).hypot(y - my))
                })
                .filter(|(_, _, d)| *d < 16.0)
                .min_by(|a, b| a.2.total_cmp(&b.2));
            if let Some((id, name, _)) = hit {
                let ok = self
                    .me
                    .as_ref()
                    .is_some_and(|m| m.jump_targets.contains(&id) && !m.no_jump);
                if ok {
                    self.send(Cmd::Jump { star: id });
                    self.status = format!("Прыжок в {name}: разгон в этот день, дальше гипер.");
                    self.screen = Screen::System;
                } else {
                    self.status = format!("{name} — дальше прыжка.");
                }
            }
            return;
        }
        if !self.orders_mode() {
            return;
        }
        self.large_hide();
        // Нажатие дошло до карты. Второе подряд — двойной щелчок, если между ними не включили режим или орудие.
        if let Some(first) = self.second.take()
            && self.pick_mode == PickMode::None
            && self.weapon_sel == 0
        {
            self.double_click(gfx, &first);
            return;
        }
        self.press = Some(Press {
            galaxy: None,
            t: self.clock().max(0) as u64,
            at: self.mouse,
            ship: None,
        });
        let (wx, wy) = self.to_world(gfx, mx, my);
        let (planets, ships) = self.poses();
        // Режим сканера: щелчок снимает режим, проверки — в `scan_at`.
        if self.pick_mode == PickMode::Scan {
            self.pick_mode = PickMode::None;
            self.status.clear();
            self.scan_at(gfx);
            return;
        }
        // Режим цели перехватчиков: корабль дальше 1000 —
        // `Help.InterceptorsOutRange`, ближе — ручная цель; уже идут на него — ничего; пустое место — ручная цель
        // снимается, а щелчок идёт дальше как обычный («лететь в точку»). Свой корабль — не цель: обычный щелчок, ручная цель остаётся. Режим снимается после щелчка, кроме корабля, которого нельзя целить.
        if self.pick_mode == PickMode::Interceptors {
            let hit = self.ship_at_mouse(gfx, true);
            let own = hit
                .as_ref()
                .is_some_and(|h| self.me.as_ref().is_some_and(|m| m.ship == h.0));
            if let Some((id, ..)) = &hit
                && self.clicks().is_some_and(|c| c.no_aim.contains(id))
            {
                return;
            }
            self.pick_mode = PickMode::None;
            self.status.clear();
            if own {
                self.map_order_quiet(gfx, (wx, wy), &planets, &ships);
                return;
            }
            if let Some((id, name, (x, y))) = hit {
                let far = self
                    .my_point()
                    .is_some_and(|m| self.aim_distance(m, (1, id), (x, y)) > self.icpt_range());
                if far {
                    // У станции и «вне дальности» снимает преследование — это делает мир.
                    if self.docks(id) {
                        self.send_quiet(Cmd::InterceptorTarget { target: id });
                    }
                    if let Some(ui) = self.planet_ui.as_mut() {
                        ui.large_help("Help.InterceptorsOutRange");
                    }
                } else if !self.clicks().is_some_and(|c| c.swarmed.contains(&id)) {
                    self.log_line(&format!("→ перехватчики на {id} ({name})"));
                    self.send(Cmd::InterceptorTarget { target: id });
                }
                return;
            }
            self.send(Cmd::InterceptorTarget { target: 0 });
            self.map_order_quiet(gfx, (wx, wy), &planets, &ships);
            return;
        }
        // Режим разговора: щелчок снимает режим, проверки — в `talk_at`.
        if self.pick_mode == PickMode::Talk {
            self.pick_mode = PickMode::None;
            self.status.clear();
            self.talk_at(gfx, false);
            return;
        }
        // Выбраны орудия: по кораблю или станции, а без них — по предмету или
        // астероиду под мышью. Ракета идёт первой. Цель каждому выбранному орудию в дальности
        // (`Help.ShotSet`), ни одного в дальности — `Help.ShotOutRange`. Корабль нельзя целить — `Help.ShotCancel`, выбор
        // орудий остаётся; прочее (пустое место, планета, дыра, звезда, свой корабль) — обычный приказ, и последней
        // `Help.ShotCancel`. Выбор после щелчка снимается.
        if self.weapon_sel != 0 {
            let help = self.weapon_click((wx, wy), &ships).unwrap_or_else(|| {
                self.weapon_sel = 0;
                self.map_order_quiet(gfx, (wx, wy), &planets, &ships);
                "Help.ShotCancel"
            });
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.large_help(help);
            }
            return;
        }
        // Щелчок по пустому месту или дыре в режиме своей цели — обычный, и гасит режим; при нулевой скорости — только окно
        // `Help.Speed0`, режим остаётся.
        let custom = self.custom_active() && self.my_speed().is_none_or(|v| v > 0);
        self.map_order(gfx, (wx, wy), &planets, &ships);
        if custom {
            self.custom_end();
        }
    }

    /// Скорость своего корабля по его карточке.
    fn my_speed(&self) -> Option<i32> {
        let me = self.me.as_ref()?.ship;
        let ships = &self.star.as_ref()?.ships;
        Some(ships.iter().find(|s| s.id == me)?.card.as_ref()?.speed)
    }

    /// Расстояние от своего корабля до цели орудий: по концу посчитанных суток — там стоит мир сервера, и дальность он
    /// меряет по нему, а в непрерывных ходах картинка ещё в пути. Кого в конце суток на карте нет, тот — как
    /// на картинке (`me`, `to`).
    fn aim_distance(&self, me: (f32, f32), (kind, id): (u8, u32), to: (f32, f32)) -> f32 {
        let last = FRAMES - 1;
        let film = self.film.as_ref().filter(|_| self.playing());
        let ships = film.map(|f| f.sample(last).1).unwrap_or_default();
        let end = |id: u32, all: &[Pose]| all.iter().find(|p| p.id == id).map(|p| (p.x, p.y));
        let own = (self.me.as_ref()).and_then(|m| end(m.ship, &ships));
        let target = match kind {
            1 => end(id, &ships),
            3 => film.and_then(|f| end(id, &f.sample_asteroids(last))),
            4 => film
                .and_then(|f| f.missiles.iter().find(|m| m.id == id)?.at(last))
                .map(|p| (p.x, p.y)),
            _ => None,
        };
        let (me, to) = (own.unwrap_or(me), target.unwrap_or(to));
        (to.0 - me.0).hypot(to.1 - me.1)
    }

    /// Щелчок при выбранных орудиях по кораблю, станции, предмету, астероиду или ракете: подсказка;
    /// `None` — под мышью не цель.
    fn weapon_click(&mut self, at: (f32, f32), ships: &[Pose]) -> Option<&'static str> {
        let (kind, id, name, to) = self.weapon_target_at(ships, at.0, at.1)?;
        if kind == 1 && self.clicks().is_some_and(|c| c.no_aim.contains(&id)) {
            return Some("Help.ShotCancel");
        }
        let sel = std::mem::take(&mut self.weapon_sel);
        let Some(m) = self.my_pose(ships) else {
            return Some("Help.ShotCancel");
        };
        let dist = self.aim_distance((m.x, m.y), (kind, id), to);
        let aims: Vec<u8> =
            aiming_slots(sel, dist, |k| self.weapon_at(k).map(|w| w.range)).collect();
        for &place in &aims {
            self.send(Cmd::AimWeapon { place, kind, id });
        }
        if aims.is_empty() {
            // У станции и «вне дальности» снимает преследование — это делает мир.
            if kind == 1 && self.docks(id) {
                self.send_quiet(Cmd::AimWeapon {
                    place: sel.trailing_zeros() as u8,
                    kind,
                    id,
                });
            }
            return Some("Help.ShotOutRange");
        }
        self.status = format!("Цель орудий: {name}.");
        Some("Help.ShotSet")
    }

    /// Корабль уже сел или пристыковался, а на экране ещё космос — плёнка этих суток: приказов с карты нет, сервер их не
    /// примет.
    fn at_berth(&self) -> bool {
        (self.me.as_ref()).is_some_and(|m| m.landed_on.is_some() || m.docked.is_some())
    }

    /// Обычный щелчок левой по карте — приказ по объекту под точкой мира `at`.
    fn map_order(&mut self, gfx: &Gfx, (wx, wy): (f32, f32), planets: &[Pose], ships: &[Pose]) {
        if self.at_berth() {
            return;
        }
        // Сам игрок — стоп, что бы ни было под его кораблём (звезда, планета, предмет).
        if self.own_under((wx, wy)) {
            self.send(Cmd::Stop);
            self.status = "Стоп: приказ снят.".to_string();
            return;
        }
        // Корабль или станция под мышью (не сам игрок). Станция — та, к которой щелчок стыкует: Террон без дня высадки рисуется станцией, но щелчок по нему — как по
        // кораблю (цель, преследование). Предмет поверх станции её закрывает.
        let under = self.aim_ship_under(ships, (wx, wy));
        // `Ctrl` по кораблю — атака с преследованием; запрет цели — отказ сервера.
        if self.mods.ctrl
            && let Some(AimShip {
                id,
                name,
                dock: false,
                ..
            }) = &under
        {
            self.paths.choice = None;
            self.send(Cmd::Pursue { ship: *id });
            if let Some(p) = &mut self.press {
                p.ship = Some(*id);
            }
            self.status = format!("Атака с преследованием: {name}.");
            if let Some(ui) = self.planet_ui.as_mut() {
                ui.large_help("Help.MoveAuto");
            }
            return;
        }
        // Предмет под мышью (не корабль): в список подбора или из него.
        if under.is_none()
            && let Some((2, id, _, _)) = self.thing_at(wx, wy)
        {
            self.pickup_click(id);
            return;
        }
        // Станция своей звезды под мышью — стыковка. Отказы — от сервера.
        // Корабль — приказ по кораблю по кругу.
        if let Some(AimShip { id, name, at, dock }) = under {
            if dock {
                self.dock_click(gfx, id, &name, at, false);
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.large_help("Help.MoveLanding");
                }
                return;
            }
            if let Some(p) = &mut self.press {
                p.ship = Some(id);
            }
            // Круг отдан правой кнопке — левая даёт только первый приказ.
            if left_ship_order(
                crate::screens::settings::live().right_click_ship,
                self.order_on(id),
            ) {
                self.order_ship(id, &name, false, true);
            }
            return;
        }
        let star = self.star.clone();
        let hit = self.planet_hit(planets, (wx, wy));
        // Дыра своей звезды: прыжок в неё,
        // точка — место щелчка (уже летим в неё — сервер даёт полёт в точку). Дыру с закрытым входом курсор не берёт.
        // Запрет прыжков: дыра под курсором не берётся — щелчок по ней — полёт в точку.
        let no_jump = self.me.as_ref().is_some_and(|m| m.no_jump);
        let hole = star.as_ref().and_then(|s| {
            s.holes
                .iter()
                .filter(|h| !h.closed && !no_jump)
                .find(|h| (h.x - wx).hypot(h.y - wy) < self.hole_radius(h))
                .map(|h| h.id)
        });
        let (x, y) = (f64::from(wx), f64::from(wy));
        if let Some((planet, dx, dy)) = hit {
            let (pid, name) = (planet.id, planet.name.clone());
            self.send(Cmd::LandAt {
                planet: pid,
                x: dx.into(),
                y: dy.into(),
            });
            if self.planet_closed(pid) {
                self.status = format!("Курс к планете {name}: посадки на неё нет.");
            } else {
                self.status = format!("Курс на {name}, посадка.");
                if let Some(ui) = self.planet_ui.as_mut() {
                    ui.large_help("Help.MoveLanding");
                }
            }
        } else if star.is_some_and(|s| on_star((wx, wy), s.radius)) {
            // Диск звезды: приказ «лететь», «преследование» остаётся.
            self.send(Cmd::MoveStar { x, y });
            self.status = format!("Курс в точку ({wx:.0}, {wy:.0}).");
        } else if let Some(id) = hole {
            self.send(Cmd::Hole { hole: id, x, y });
            self.status = "Курс в чёрную дыру.".to_string();
        } else {
            // Точку переносит сервер: без коротких последних суток пути.
            self.send(Cmd::MoveClick { x, y });
            self.status = format!("Курс в точку ({wx:.0}, {wy:.0}).");
        }
    }

    pub fn wheel_lines(&mut self, lines: f32) {
        self.wheel(lines);
    }

    /// Автоигра: случайный приказ и «готов» после показа каждого дня.
    fn autoplay_tick(&mut self) {
        let Some(mut rng) = self.autoplay.take() else {
            return;
        };
        let dead = self.me.as_ref().and_then(|m| m.dead);
        if dead.is_some() {
            if self.end_for == dead && self.autoplay_respawn != dead {
                self.autoplay_respawn = dead;
                self.log_line("автоигра: экран гибели — далее");
                self.send(Cmd::Respawn);
            }
            self.autoplay = Some(rng);
            return;
        }
        if self.me.is_some() && !self.playing() && self.autoplay_day != self.day {
            self.autoplay_day = self.day;
            let me = self.me.clone().expect("есть");
            let star = self.star.clone();
            // Прыжок в пути: пока корабль в той же звезде и не в гипере (не дольше 30 суток: до края большой системы
            // бывает и 13) — только «готов».
            if let Some((from, day)) = self.autoplay_jump {
                if me.hyper_to.is_some() || me.star != from || self.day > day + 30 {
                    self.autoplay_jump = None;
                } else {
                    self.send(Cmd::Ready(true));
                    self.autoplay = Some(rng);
                    return;
                }
            }
            if me.hyper_to.is_none() {
                if me.landed_on.is_some() {
                    if rng.chance(0.6) {
                        self.send(Cmd::TakeOff);
                    }
                } else {
                    let r = rng.unit();
                    if let (true, Some(s)) = (r < 0.45, star.as_ref())
                        && !s.planets.is_empty()
                    {
                        let p = &s.planets[rng.below(s.planets.len() as u32) as usize];
                        self.send(Cmd::Land { planet: p.id });
                    } else if r < 0.88 {
                        let a = rng.unit() * std::f64::consts::TAU;
                        let d = 2500.0 * rng.unit();
                        self.send(Cmd::MoveTo {
                            x: d * a.cos(),
                            y: d * a.sin(),
                        });
                    } else if !me.jump_targets.is_empty() && !me.no_jump {
                        let t = me.jump_targets[rng.below(me.jump_targets.len() as u32) as usize];
                        self.send(Cmd::Jump { star: t });
                        self.autoplay_jump = Some((me.star, self.day));
                    }
                }
            }
            self.send(Cmd::Ready(true));
        }
        self.autoplay = Some(rng);
    }
}

/// Действие по исходу побега: новый исход (не тот, что уже видели) — его имя.
fn prison_exit_action<'a>(seen: Option<&str>, now: Option<&'a str>) -> Option<&'a str> {
    now.filter(|n| seen != Some(*n))
}

/// Картинки строки сохранения: снимок экрана и кусок карты.
pub struct Preview {
    stem: String,
    img: image::RgbaImage,
    map: Option<image::RgbaImage>,
}

impl Preview {
    /// Записать в папку сохранений `dir` (в чистом профиле её ещё нет); итог — строки журнала.
    pub fn write(&self, dir: &std::path::Path) -> Vec<String> {
        // Имя пришло от сервера: из папки сохранений картинки не выходят.
        let Some(stem) = crate::hub_saves::clean(&self.stem) else {
            return vec![format!("превью: негодное имя «{}»", self.stem)];
        };
        let _ = std::fs::create_dir_all(dir);
        let path = dir.join(format!("{stem}.png"));
        let mut said = vec![match self.img.save(&path) {
            Ok(()) => format!("превью {}", path.display()),
            Err(e) => format!("превью {}: {e}", path.display()),
        }];
        // Нижняя ячейка — кусок карты; не снят (в гипере) — прежний файл убрать.
        let map_path = dir.join(format!("{stem}.map.png"));
        match &self.map {
            Some(m) => {
                if let Err(e) = m.save(&map_path) {
                    said.push(format!("превью карты {}: {e}", map_path.display()));
                }
            }
            None => {
                let _ = std::fs::remove_file(&map_path);
            }
        }
        said
    }
}

/// Превью сохранения 300×225 из снимка экрана: вырезка 4:3 по центру — во всю высоту у
/// широкого экрана (1920×1080: x 240…1679), во всю ширину у узкого, — затем уменьшение фильтром игры: Ланцош с окном 3,
/// выборка — с края, а не с середины шага. Было: весь кадр, сплющенный до 4:3.
fn preview_43(im: &image::RgbaImage) -> image::RgbaImage {
    let (w, h) = im.dimensions();
    let (cw, ch) = if u64::from(w) * 3 >= u64::from(h) * 4 {
        ((h * 4 / 3).min(w), h)
    } else {
        (w, (w * 3 / 4).min(h))
    };
    let cut = image::imageops::crop_imm(im, (w - cw) / 2, (h - ch) / 2, cw, ch).to_image();
    let out = crate::screens::load_quest::scaled(
        &mv_media::Rgba {
            w: cw,
            h: ch,
            px: cut.into_raw(),
        },
        300,
        225,
    );
    let mut out = image::RgbaImage::from_raw(out.w, out.h, out.px).unwrap_or_default();
    // У снимка экрана прозрачности нет, а веса фильтра в сумме чуть меньше единицы.
    out.pixels_mut().for_each(|p| p[3] = 255);
    out
}

/// Строки табло сетевой партии с цветом; пусто, если в сети меньше двоих. `me` — свой корабль, `timer_s` — секунд до
/// конца таймера хода.
/// Сколько кадров превью карты ждёт картинок значков звёзд (≈2 с при 60 кадрах), потом снимает как есть.
const MAP_PIECE_FRAMES: u32 = 120;

/// Где игрок для музыки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MusicSpot {
    Space,
    Planet(mv_proto::PlanetId),
    Station(mv_proto::ShipId),
}

/// Место игрока для музыки.
#[derive(Clone, Copy, Debug, Default)]
struct MusicPlace {
    /// Место, чья музыка выбрана: экраны планеты, правительства и станции выбирают её только первыми после прибытия.
    chosen: Option<MusicSpot>,
    /// Где игрок был в прошлый раз — в том числе там, где `chosen` не меняется (ангар, необитаемая планета).
    was: Option<MusicSpot>,
}

impl MusicPlace {
    /// Вход в партию: музыку места выберет первый экран, экран системы — не сам.
    fn entered(spot: Option<MusicSpot>) -> Self {
        Self {
            chosen: spot.filter(|s| *s == MusicSpot::Space),
            was: spot,
        }
    }

    /// Итог суток. `true` — открылся экран системы сразу в плёнку: игрок в космосе, а прежде был в другом месте —
    /// взлёт, отстыковка, выход из гипера и дыры. Новые сутки в космосе экран не открывают.
    fn day(&mut self, spot: Option<MusicSpot>) -> bool {
        let opened = spot == Some(MusicSpot::Space) && self.was != spot;
        if spot.is_none() || opened {
            self.chosen = spot;
        }
        self.was = spot;
        opened
    }

    /// Экран `seen` сменился другим. Закрытие магазина снаряжения снимает его сетку, и следующее открытие планеты,
    /// правительства или станции — снова первое. Корабль, карта и рейтинг магазин не закрывают, но
    /// сами музыку не выбирают и возвращают в него же.
    fn left(&mut self, seen: &str) {
        if seen == "EquipmentShop" {
            self.chosen = None;
        }
    }

    /// Экран места ещё не открывался после прибытия (или после магазина снаряжения).
    fn first(&self, spot: Option<MusicSpot>) -> bool {
        spot.is_some() && self.chosen != spot
    }

    /// Открывшийся экран выбрал музыку.
    fn select(&mut self, spot: Option<MusicSpot>, arrival: bool) {
        if arrival {
            self.chosen = spot;
        }
        self.was = spot;
    }
}

/// Показ плёнки начинается заново — проверка на музыку боя: экран системы открылся или разговор прервал
/// расчёт (`opened`), или был «конец хода». Сутки, которые многодневный перелёт (`flying`) продолжает сам, без своего
/// нажатия (`own`), — нет.
fn film_begins(opened: bool, flying: bool, own: bool) -> bool {
    opened || own || !flying
}

/// Что с музыкой при открытии экрана партии.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScreenMusic {
    /// Выбор музыки места; `arrival` — первое открытие экрана места после прибытия.
    Select { arrival: bool },
    /// Своей музыки у экрана нет: дорожка доигрывает, дальше тишина.
    None,
    /// Музыка этого экрана выключена настройкой: дорожка гаснет.
    Fade,
    /// Дорожка доигрывает, дальше — музыка места.
    Play,
}

/// Музыка при открытии экрана `name`: `first` — первый экран места после прибытия, `planet` и `space`
/// — настройки «Музыка на планетах и базах» и «Музыка в космосе».
fn music_on_open(name: &str, first: bool, planet: bool, space: bool) -> ScreenMusic {
    match name {
        "Hangar" | "PlanetNO" => ScreenMusic::Select { arrival: false },
        "Planet" | "Gov" | "RuinsTalk" if first => ScreenMusic::Select { arrival: true },
        "Planet" | "Gov" | "RuinsTalk" | "EquipmentShop" | "GoodsShop" | "Info" | "Journal"
            if !planet =>
        {
            ScreenMusic::Fade
        }
        "StarMap" | "Talk" if !space => ScreenMusic::Fade,
        "SaveManager" | "Achievements" => ScreenMusic::None,
        _ => ScreenMusic::Play,
    }
}

/// Звучит ли `Sound.Talk` у нового окна разговора в космосе с кораблём `from`: оклик, `Dialog` скрипта —
/// да, один раз до окна; разговор по щелчку игрока (`asked`) уже прозвучал; разговор с самим собой (`me`) и с Келлером
/// после аркады (`arcade`) — без звука.
fn talk_sound(asked: Option<u32>, from: u32, me: Option<u32>, arcade: bool) -> bool {
    !arcade && asked != Some(from) && me != Some(from)
}

/// Разговор щелчком по кораблю: `right` — правой кнопкой, `off` — доминатор под программой
/// «отключение», `banned` — запрет разговора у корабля или общий, `near` — не дальше радара. Отказ — подсказка или, у
/// правой кнопки по отключённому рядом, ничего.
fn talk_click(
    right: bool,
    off: bool,
    banned: bool,
    near: bool,
) -> Result<(), Option<&'static str>> {
    if right && off {
        // Запрет разговора здесь не важен.
        return Err((!near).then_some("Help.TalkOutRange"));
    }
    if banned {
        Err(Some("Help.TalkImpossible"))
    } else if !near {
        Err(Some("Help.TalkOutRange"))
    } else if off {
        Err(Some("Help.TalkImpossible"))
    } else {
        Ok(())
    }
}

fn holds_party(own: bool, me: Option<mv_proto::PlayerId>, players: &[PlayerInfo]) -> bool {
    own && players.iter().any(|p| p.online && Some(p.id) != me)
}

/// «Следовать» при взлёте: из ангара, со станции и после планетарного боя — всегда, не по
/// `ViewFollowShip`; с необитаемой планеты — снимается. `me` — игрок до взлёта.
fn follow_takeoff(me: Option<&MeView>) -> bool {
    me.is_none_or(|m| m.wild.is_none())
}

/// Начало суток ставит «следовать за кораблём» по настройке: «по готовности» — когда сутки пошли не от своего конца хода; в непрерывных ходах — никогда: сутки начинает сервер, слежение ставит свой пуск.
fn follow_on_day(ready_sent: bool, continuous: bool) -> bool {
    !ready_sent && !continuous
}

fn own_day(ready_sent: bool, continuous: bool) -> bool {
    ready_sent && !continuous
}

/// Результат партии — в «Рекорды»; итог — строка журнала.
fn score_line(ui: &crate::screens::planet_ui::PlanetUi, s: &mv_proto::ScoreRecord) -> String {
    let rec = crate::screens::score::record_of(s);
    let (pts, disq) = (rec.score(), rec.disq);
    let at = crate::screens::score::add_result(rec, &|k| ui.lang(k).unwrap_or_default());
    format!(
        "рекорды: результат {pts} очков, место {}, дисквалифицирован {}",
        at + 1,
        if disq { "да" } else { "нет" }
    )
}

/// Окно главного меню после закрытия партии сервером.
fn closed_text(minutes: u32) -> String {
    let why = match minutes {
        0 => "сервер перезапускается".to_string(),
        n => format!("{n} мин никто не играл"),
    };
    format!("Партия закрыта: {why}. Она сохранена - продолжить можно через «Загрузить».")
}

/// Сколько ждать ответа сервера на просьбу сохранить и сколько — самого файла партии хаба ([`Game::save_late`]).
const SAVE_ANSWER: Duration = Duration::from_secs(60);
const SAVE_FILE: Duration = Duration::from_secs(300);

/// Сообщение без мира идёт мимо придержанного итога суток ([`Game::recv`]): ход партии, ответ на пинг, строка чата,
/// окно чит-кода.
fn passes_held(m: &ServerMsg) -> bool {
    matches!(
        m,
        ServerMsg::Flow(_)
            | ServerMsg::Pong { .. }
            | ServerMsg::Chat(_)
            | ServerMsg::Cheated { .. }
            | ServerMsg::PartyClosed { .. }
            | ServerMsg::CloseSoon { .. }
    )
}

/// Сообщение из очереди, которое вход целиком не отменяет ([`Game::recv`]): конец квеста и боя прежнего мира,
/// предложения войти, закрытое окно скрипта, достижения и сохранения. Просьба ждёт ровно одного ответа: поиск и сохранение
/// к отчёту тоже доходят.
fn outlives_world(m: &ServerMsg) -> bool {
    match m {
        ServerMsg::Quest(q) => q.closed,
        ServerMsg::RobotEnd(_)
        | ServerMsg::ArcadeEnd(_)
        | ServerMsg::TransitMap(None)
        | ServerMsg::JoinOffer(_)
        | ServerMsg::ScriptAskDone { .. }
        | ServerMsg::Achievement { .. }
        | ServerMsg::SearchResult { .. }
        | ServerMsg::BugSave { .. }
        | ServerMsg::Saved { .. } => true,
        _ => false,
    }
}

fn refusal_text(r: RejectCode) -> Option<&'static str> {
    Some(match r {
        RejectCode::TalkBusy => "Корабль уже говорит с другим игроком",
        RejectCode::HailFirst => "Сначала ответьте тому, кто вас вызывает",
        RejectCode::TargetAway => "Этого корабля здесь уже нет",
        // И предмет, астероид или ракета — цели орудий.
        RejectCode::NoTarget => "Этой цели здесь уже нет",
        RejectCode::NoPlanet => "На эту планету сесть нельзя",
        RejectCode::NoHole => "Этой чёрной дыры уже нет",
        RejectCode::HoleClosed => "Вход в чёрную дыру закрыт",
        RejectCode::NoFuel => "Не хватит топлива",
        RejectCode::NoJump => "Прыгать сейчас нельзя",
        RejectCode::Jumping => "Корабль уже уходит в прыжок",
        RejectCode::OnlyInSpace => "Это можно сделать только в обычном космосе",
        _ => return None,
    })
}

/// Есть ли в сообщении то, что показывает экран планеты, станции или корабля: пинг, чат, список ожидаемых и части
/// сохранения рисуются отдельно, каждый кадр.
fn changes_screen(m: &ServerMsg) -> bool {
    !matches!(
        m,
        ServerMsg::Pong { .. }
            | ServerMsg::Chat(_)
            | ServerMsg::ChatLog { .. }
            | ServerMsg::Waiting { .. }
            | ServerMsg::SavePart { .. }
    )
}

/// Пинг табло (протокол 109): раз в секунду; без ответа дольше 5 с — «Нет связи» в шапке.
const PING_EVERY_MS: u64 = 1000;
/// После такого бездействия первое же движение мыши — внеочередной пинг ([`Game::touch`]).
const BACK_AFTER: std::time::Duration = std::time::Duration::from_secs(60);
const PING_LOST_MS: u64 = 5000;

fn ping_state(state: String, rgb: u32, r: &mv_proto::PingRow) -> (String, u32) {
    use crate::screens::party_board as pb;
    let sep = |a: &'static str| if state.is_empty() { "" } else { a };
    if r.quiet_ms > 0 {
        let s = format!("{state}{}нет связи {} с", sep(" · "), r.quiet_ms / 1000);
        (s, pb::YELLOW)
    } else if r.away_s > 0 {
        // Отошёл от игры: ход его не ждёт, место уже не важно.
        (format!("отошёл · {} мин", r.away_s / 60), pb::GREY)
    } else if let Some(ms) = r.rtt {
        (format!("{state}{}{ms} мс", sep("  ")), rgb)
    } else {
        (state, rgb)
    }
}

fn board_wanted(players: &[PlayerInfo], joining: &[String]) -> bool {
    players.len() >= 2 || !joining.is_empty()
}

/// Чьи карточки на табло, когда игроков больше, чем мест: своя, потом те, кого ждёт ход (`held`),
/// прочие в сети, вышедшие; стоят они, как и раньше, по номерам. Итог — места в списке `players`.
fn board_pick(
    players: &[PlayerInfo],
    me: Option<mv_proto::PlayerId>,
    held: impl Fn(&PlayerInfo) -> bool,
) -> Vec<usize> {
    let rank = |p: &PlayerInfo| match p {
        _ if me == Some(p.id) => 0,
        _ if held(p) => 1,
        _ if p.online => 2,
        _ => 3,
    };
    let mut v: Vec<usize> = (0..players.len()).collect();
    v.sort_by_key(|&i| rank(&players[i]));
    v.truncate(crate::screens::party_board::MAX_CARDS);
    v.sort_unstable();
    v
}

/// Строка под карточками: сколько игроков в них не поместилось и кого из них (`wait`) ждёт ход.
fn board_rest(n: usize, wait: &[&str]) -> String {
    const NAMES: usize = 6;
    if wait.is_empty() {
        return format!("Ещё игроков: {n}");
    }
    let names = wait[..wait.len().min(NAMES)].join(", ");
    let more = if wait.len() > NAMES {
        " и другие"
    } else {
        ""
    };
    format!("Ещё игроков: {n}, ждём: {names}{more}")
}

fn ship_blocks_panel_key(key: &winit::keyboard::Key) -> bool {
    use winit::keyboard::{Key, NamedKey};
    is_quick_save_or_load(key)
        || matches!(
            key,
            Key::Named(
                NamedKey::Space | NamedKey::Tab | NamedKey::F1 | NamedKey::F2 | NamedKey::F3
            )
        )
        || matches!(key, Key::Character(c) if matches!(c.as_str(), "m" | "M" | "ь" | "Ь"))
}

fn is_quick_save_or_load(key: &winit::keyboard::Key) -> bool {
    use winit::keyboard::{Key, NamedKey};
    matches!(
        key,
        Key::Named(NamedKey::F5 | NamedKey::F6 | NamedKey::F7 | NamedKey::F8)
    )
}

/// Табло партии; `joining` — входящие с экрана «Войти» (протокол 95): с ними табло видно и одному игроку в сети,
/// строка «Входят: …», ход ждёт их. `robot` — у кого идёт планетарный бой (протокол 35): у него «в планетарном бою»,
/// вместо «Ждём: …» — «Планетарный бой: … — сутки ждут» (бой у владельца, остальные ждут его конца).
#[allow(clippy::too_many_arguments)]
fn board_lines_with(
    day: u32,
    players: &[PlayerInfo],
    stars: &[mv_proto::StarInfo],
    me: Option<mv_proto::ShipId>,
    playing: bool,
    timer_s: Option<u64>,
    joining: &[String],
) -> Vec<(String, [f32; 4])> {
    let on: Vec<&PlayerInfo> = players.iter().filter(|p| p.online).collect();
    if on.len() < 2 && joining.is_empty() {
        return vec![];
    }
    let white = rgba(0.92, 0.96, 1.0, 1.0);
    let green = rgba(0.55, 0.95, 0.55, 1.0);
    let grey = rgba(0.7, 0.75, 0.82, 1.0);
    let gold = rgba(1.0, 0.85, 0.4, 1.0);
    let all_ready = on.iter().all(|p| p.ready);
    let mut head = format!("Ход {day}");
    if playing {
        head.push_str(" · идёт день");
    } else if all_ready && !joining.is_empty() {
        head.push_str(" · ждём входящих");
    } else if all_ready {
        head.push_str(" · обработка хода");
    }
    let mut v = vec![(head, white)];
    let star = |id| stars.iter().find(|s| s.id == id).map(|s| s.name.as_str());
    for (i, p) in players.iter().enumerate() {
        let mine = Some(p.ship) == me;
        let fighting = p.online && p.battle;
        let state = if !p.online {
            "не в сети"
        } else if fighting {
            "в планетарном бою"
        } else if p.ready {
            "готов"
        } else {
            "не готов"
        };
        let mut s = format!(
            "{}. {}{} — {state}",
            i + 1,
            p.name,
            if mine { " (вы)" } else { "" }
        );
        if p.online {
            if let Some(to) = p.hyper_to {
                s.push_str(&format!(", в гипере к {}", star(to).unwrap_or("?")));
            } else {
                if p.flight {
                    s.push_str(", в перелёте");
                }
                if let Some(n) = star(p.star) {
                    s.push_str(&format!(", {n}"));
                }
            }
        }
        let c = match (p.online, p.ready) {
            _ if fighting => gold,
            (false, _) => grey,
            (true, true) => green,
            (true, false) => white,
        };
        v.push((s, c));
    }
    let fight: Vec<&str> = (on.iter().filter(|p| p.battle))
        .map(|p| p.name.as_str())
        .collect();
    if !fight.is_empty() {
        if !playing {
            v.push((format!("Планетарный бой: {}", fight.join(", ")), gold));
        }
    } else if !playing && !all_ready {
        let me_ready = on.iter().any(|p| Some(p.ship) == me && p.ready);
        let wait: Vec<&str> = on
            .iter()
            .filter(|p| !p.ready && Some(p.ship) != me)
            .map(|p| p.name.as_str())
            .collect();
        if me_ready && !wait.is_empty() {
            v.push((format!("Ждём: {}", wait.join(", ")), gold));
        } else if !me_ready && wait.is_empty() && on.len() > 1 {
            v.push(("Все готовы, ждут вас".into(), gold));
        }
    }
    if !joining.is_empty() {
        v.push((format!("Входят: {}", joining.join(", ")), gold));
    }
    if let Some(t) = timer_s
        && !playing
    {
        v.push((format!("Таймер хода: {t} с"), gold));
    }
    v
}

fn script_answer_log(id: u64, answer: &mv_proto::ScriptAnswer) -> String {
    use mv_proto::ScriptAnswer;
    let kind = match answer {
        ScriptAnswer::Text(text) => {
            return format!("→ ответ окну скрипта {id}: Text ({} байт)", text.len());
        }
        ScriptAnswer::Number(_) => "Number",
        ScriptAnswer::Form(_) => "Form",
        ScriptAnswer::Ok => "Ok",
        ScriptAnswer::Cancel => "Cancel",
    };
    format!("→ ответ окну скрипта {id}: {kind}")
}

/// Курсор режима своей цели над объектом `obj`: «можно», если последняя
/// проверка сервера (событие 54; дальше радиуса — «нельзя» без события) была по этому объекту и с итогом «можно»,
/// иначе «нельзя» (ответа по нему ещё нет — тоже). Пустое имя курсора — `Main`.
pub fn custom_cursor(t: &mv_proto::CustomTargetView, obj: u32) -> String {
    let name = if t.last == Some((obj, true)) {
        &t.cursor_ok
    } else {
        &t.cursor_no
    };
    if name.is_empty() {
        "Main".into()
    } else {
        name.clone()
    }
}

/// Цель подбора средней кнопкой, на четверть дальности ближе к игроку.
fn pickup_approach(ship: (f32, f32), item: (f32, f32), radius: f32) -> (f32, f32) {
    let (dx, dy) = (ship.0 - item.0, ship.1 - item.1);
    let distance = dx.hypot(dy);
    if distance == 0.0 {
        return item;
    }
    let k = radius.max(0.0) / (4.0 * distance);
    let at = (item.0 + k * dx, item.1 + k * dy);
    (at.0.round_ties_even(), at.1.round_ties_even())
}

/// Сутки пошли «взлётом» (плёнка пишется, `kept`), а корабль остался, где стоял: его удержал замок приказов скрипта.
fn stays_after_takeoff(kept: bool, was: &MeView, now: &MeView) -> bool {
    kept && now.dead.is_none()
        && now.hyper_to.is_none()
        && !now.wb_flight
        && (now.landed_on.is_some() || now.docked.is_some())
        && (was.landed_on, was.docked) == (now.landed_on, now.docked)
}

fn arrival_sequence((x, y): (f32, f32), command: Cmd) -> [Cmd; 2] {
    [
        Cmd::MoveTo {
            x: x.into(),
            y: y.into(),
        },
        command,
    ]
}

/// Через сколько после двойного щелчка кончается ход, мс.
const DOUBLE_TURN_MS: u64 = 200;

/// Нажатие левой по карте: час, точка окна и что оно сделало — корабль, получивший приказ, и предмет с его новой
/// отметкой подбора.
struct Press {
    galaxy: Option<u32>,
    t: u64,
    at: (f32, f32),
    ship: Option<u32>,
}

impl Press {
    /// Нажатие в час `now` в точке `at` — второе двойного щелчка: не позже интервала Windows и не дальше 2 точек (её
    /// прямоугольник 4×4).
    fn pairs_with(&self, now: u64, at: (f32, f32), interval: u64) -> bool {
        now.saturating_sub(self.t) <= interval
            && (at.0 - self.at.0).abs() <= 2.0
            && (at.1 - self.at.1).abs() <= 2.0
    }
}
