//! Выделенный сервер партии Multiverse.
//!
//! Один процесс держит мир. Каждое подключение — задача чтения (кадры клиента в общую очередь) и задача записи (своя
//! очередь кадров). Мир трогает только цикл партии: он принимает вход и команды, следит за готовностью и таймером
//! хода, считает день и рассылает каждому игроку плёнку его звезды.

pub mod addrs;
pub mod announce;
pub mod arcade;
pub mod arena;

pub mod away;
pub mod bugs;

pub mod flow;
pub mod host;
pub mod hub;
pub use mv_world::aidata::CHEAT_WIN;
pub mod lounge;
pub mod menu_tq;
pub mod modfiles;
pub mod netstats;

pub mod quest_room;

pub mod savegame;
mod shared;
pub mod stop;
mod transit;
pub mod transport;
mod turn_save;
pub mod update;
pub mod vanilla;
mod vanilla_refs;
pub mod views;

use mv_proto::{ClientMsg, Cmd, PROTOCOL, PathTarget, PlayerId, ServerMsg, Settings, encode};
use mv_world::autosave::SaveFail;
use mv_world::{AiBrain, StarId, World};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::{info, warn};

type ConnId = u64;

/// Отставание боя аркады, которое ещё догоняется.
const ARCADE_LAG: Duration = Duration::from_millis(200);

/// Срок такта боя аркады после такта со сроком `due`: `due + dt`; отстали больше [`ARCADE_LAG`] — заново от `now`.
fn next_due(due: Option<Instant>, now: Instant, dt: Duration) -> Instant {
    due.map(|at| at + dt)
        .filter(|&n| n + ARCADE_LAG >= now)
        .unwrap_or(now + dt)
}

/// Кадр сообщения; не собрался или больше предела — строка в журнале: иначе игрок молча остаётся без него.
fn packed(msg: &ServerMsg) -> Option<Vec<u8>> {
    encode(msg)
        .inspect_err(|e| warn!("сообщение игроку не ушло: {e}"))
        .ok()
}

/// Относится ли просьба к миру партии: посланная до входа в новый мир, она в нём не исполняется. Связь, чат, пароль, темп
/// ходов и вид траекторий от мира не зависят — откат их не теряет.
fn of_world(m: &ClientMsg) -> bool {
    !matches!(
        m,
        ClientMsg::Leave
            | ClientMsg::Ping { .. }
            | ClientMsg::Chat { .. }
            | ClientMsg::Pause(_)
            | ClientMsg::DaySpeed(_)
            | ClientMsg::ActualPaths(_)
            | ClientMsg::PartyPassword(_)
            | ClientMsg::PartyLock(_)
    )
}

/// При штрафе «Игра окончена» кто-то на экране гибели: такой мир ни сохранением, ни точкой отката быть не может — «Далее»
/// возвращало бы в ту же гибель без конца.
fn fallen(w: &World) -> bool {
    w.players.keys().any(|p| w.death_reload_of(*p))
}

/// Байт в записи предмета — ссылке чата, не больше.
const LINK_MAX: usize = 8 << 10;

/// Связь погибшего оборвалась на экране «Игра окончена»: столько ждать его, прежде чем откатить партию без него.
const FALLEN_LINK: Duration = Duration::from_secs(60);

/// Номер вопроса о планетарном бое без исхода: он не от скрипта, их номера идут с единицы.
const HELD_ASK: u64 = u64::MAX - 2;
const HELD_TEXT: &str = "Планетарный бой по заданию кончился без исхода.\r\n\r\nНачать его снова?\r\n\
                         «Отмена» — сдаться: задание пойдёт дальше, как после поражения.";

/// Фоновая запись идёт: признак снимается вместе с её потоком, и когда он упал.
struct SaveBusy(Arc<std::sync::atomic::AtomicBool>, Arc<turn_save::Failures>);

impl Drop for SaveBusy {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
        // Автосейв, пришедшийся на эту запись, ждёт её конца.
        self.1.wake();
    }
}

/// Какое сохранение пишет [`Party::save`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SaveKind {
    /// Окно сохранения: имя — с номером.
    Manual,
    /// Быстрое: прежние `QuickSave` сдвигаются на столько мест.
    Quick(u8),
    /// Автосейв: ни «железная воля», ни окно скрипта ему не мешают.
    Auto,
}

/// Основа имени и номер в последних скобках: между двумя последними
/// скобками (любыми) — целое число, хвост за ними теряется. Нет такого — имя целиком.
pub fn split_number(name: &str) -> (&str, Option<i64>) {
    let mut at = name.rmatch_indices(['(', ')']).map(|(i, _)| i);
    if let (Some(last), Some(first)) = (at.next(), at.next()) {
        let mid = &name[first + 1..last];
        let digits = mid.strip_prefix('-').unwrap_or(mid);
        if !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && let Ok(n) = mid.parse()
        {
            return (name[..first].trim(), Some(n));
        }
    }
    (name, None)
}

/// Номер новому сохранению `name` среди имён `rows` списка окна: наибольший у той же основы плюс один
/// (без номера — 0); имя свободно — `None`. Регистр не важен.
pub fn save_number<'a>(name: &str, rows: impl IntoIterator<Item = &'a str>) -> Option<i64> {
    let base = split_number(name).0.to_lowercase();
    // Ручное сохранение не должно занимать имя следующего авто- или пошагового.
    rows.into_iter()
        .chain([AUTOSAVE, TURNSAVE])
        .filter_map(|r| {
            let (b, n) = split_number(r);
            (b.to_lowercase() == base).then(|| n.unwrap_or(0) + 1)
        })
        .fold(None, |m: Option<i64>, n| Some(m.unwrap_or(0).max(n)))
        .filter(|n| *n != 0)
}

/// Имя файла без знаков, которых Windows не примет, и без точки в начале; пустое — `None`.
pub fn clean_save_name(name: &str) -> Option<String> {
    let s: String = name
        .chars()
        .filter(|c| !"<>\"/\\:*?|".contains(*c) && !c.is_control())
        .collect();
    let s = s.trim_start_matches(|c: char| c == '.' || c.is_whitespace());
    let s = s.trim_end();
    (!s.is_empty()).then(|| s.to_string())
}

/// Постоянные имена: их файл в папке игрока заменяется всегда ([`AUTOSAVE`], [`TURNSAVE`], быстрые).
pub fn fixed_save(name: &str) -> bool {
    name == AUTOSAVE || name == TURNSAVE || (1..=10).any(|k| name == mv_proto::quick_name(k))
}

/// На диске Windows варианты регистра указывают на один слот. Это не даёт права
/// заменять файл в ответ на команду старой комнаты с нестандартным именем.
pub fn fixed_save_alias(name: &str) -> bool {
    name.eq_ignore_ascii_case(AUTOSAVE)
        || name.eq_ignore_ascii_case(TURNSAVE)
        || (1..=10).any(|k| name.eq_ignore_ascii_case(&mv_proto::quick_name(k)))
}

/// В обычной партии у игрока один сокет, ему передаём готовый буфер целиком.
fn send_encoded(conns: &BTreeMap<ConnId, Conn>, player: PlayerId, buf: Vec<u8>) {
    let buf = Arc::new(buf);
    for c in conns.values().filter(|c| c.player == Some(player)) {
        c.tx.send_shared(Arc::clone(&buf));
    }
}

/// Номера длинных текстов сообщений, которые клиент каждого игрока уже получил (протокол 190).
type TextsSent = std::sync::Mutex<BTreeMap<PlayerId, std::collections::HashSet<u64>>>;

/// Вид игрока перед отправкой: известные клиенту тексты — номерами ([`mv_proto::slim_messages`]).
fn slim(sent: &TextsSent, player: PlayerId, me: &mut mv_proto::MeView) {
    let mut sent = sent.lock().unwrap_or_else(|e| e.into_inner());
    mv_proto::slim_messages(sent.entry(player).or_default(), me);
}

/// Имя автосейва партии.
const AUTOSAVE: &str = "AutoSave";
/// Имя сохранения по суткам.
const TURNSAVE: &str = "TurnSave";

/// Отказ сохранения, пока окно скрипта ждёт ответа.
const MODAL_NO_SAVE: &str = "окно скрипта ждёт ответа — сохранять нельзя";
/// Отказ в сохранении по просьбе игрока, пока идёт или собирается бой.
const BATTLE_NO_SAVE: &str = "идёт бой — сохранить партию можно после него";

/// Не переносим вид из другой системы или из предыдущих суток. Сохранение
/// при этом доступно с обычной камерой, как у клиента без вида.
fn save_camera(
    w: &mv_world::World,
    player: PlayerId,
    view: mv_proto::SaveView,
) -> Option<mv_world::SavedCamera> {
    let ship = w.ships.get(&w.players.get(&player)?.ship)?;
    // В клиенте координаты f32. За пределами этой области уже не различим
    // каждый целый пиксель, и такую точку от соединения принимать незачем.
    let exact = |v: i32| v.unsigned_abs() <= 1 << f32::MANTISSA_DIGITS;
    if view.day != w.day
        || view.star != ship.star
        || !ship.in_space()
        || ship.docked.is_some()
        || !exact(view.x)
        || !exact(view.y)
    {
        return None;
    }
    Some(mv_world::SavedCamera {
        ship: ship.id,
        day: w.day,
        x: view.x,
        y: view.y,
        follow: view.follow,
        panel: view.panel,
    })
}

/// Отказ входу с другой сборкой ([`mv_proto::version_mismatch`]).
pub(crate) fn version_mismatch(protocol: u32) -> String {
    mv_proto::version_mismatch(protocol, PROTOCOL)
}

/// Код портрета игрока аркады и квеста: латиница и цифры, до 16 знаков; что за портрет — решает клиент.
pub(crate) fn clean_face(face: &str) -> String {
    face.chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect()
}

/// Комната арены или квеста ждёт создателя столько: не вошёл (клиент упал или связь оборвалась после
/// [`mv_proto::ServerMsg::HubEnter`], вход отказан) — комната закрывается, иначе она живёт до перезапуска сервера. У партии то же закрывает простой без игроков ([`hub::HubOpts::idle`]).
pub const CREATOR_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

pub fn mods_mismatch(ours: Option<&[String]>, theirs: Option<&[String]>) -> Option<String> {
    let (Some(ours), Some(theirs)) = (ours, theirs) else {
        return None;
    };
    // Регистр — и для кириллицы, как в выборе набора комнаты хаба.
    let key = |name: &String| name.replace('/', "\\").to_lowercase();
    let same = ours.len() == theirs.len() && ours.iter().zip(theirs).all(|(a, b)| key(a) == key(b));
    if same {
        return None;
    }
    let diff = |a: &[String], b: &[String]| {
        let names: std::collections::HashSet<_> = b.iter().map(key).collect();
        let mut missing = a.iter().filter(|name| !names.contains(&key(name)));
        let first = missing.next()?;
        let n = missing.count();
        let mut short = first
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(first)
            .chars()
            .filter(|c| !c.is_control())
            .take(30)
            .collect::<String>();
        if n > 0 {
            short.push_str(&format!(" и ещё {n}"));
        }
        Some(short)
    };
    let mut details = Vec::new();
    if ours.is_empty() {
        details.push("сервер без модов".into());
    }
    if theirs.is_empty() {
        details.push("вы без модов".into());
    }
    if let Some(add) = diff(ours, theirs) {
        details.push(format!("включить {add}"));
    }
    if let Some(remove) = diff(theirs, ours) {
        details.push(format!("отключить {remove}"));
    }
    if details.is_empty() {
        details.push("проверьте порядок загрузки".into());
    }
    // На коротких списках виден и весь порядок сервера. Большие доступны на карточке комнаты.
    if !ours.is_empty() && ours.len() <= 4 {
        let order = ours.join(", ");
        if order.chars().count() <= 60 && !order.chars().any(char::is_control) {
            details.push(format!("на сервере: {order}"));
        }
    }
    Some(format!(
        "У партии другой набор модов. Откройте «Моды» — {}.",
        details.join(", ")
    ))
}

enum Event {
    Open(
        ConnId,
        crate::transport::Outbox,
        Option<std::net::SocketAddr>,
    ),
    Msg(ConnId, ClientMsg),
    Gone(ConnId, Option<&'static str>),
}

/// Комната квеста и бой арены считают молчание подключения такими шагами (клиент комнаты пингует раз в 4 с): вошедший с
/// тем же именем заменяет молчащего [`ROOM_BACK`] шагов, а голосование и старт не ждут молчащего [`ROOM_STILL`]. Не по часам: после сна компьютера они прыгают разом.
pub(crate) const ROOM_STEP: Duration = Duration::from_secs(2);
pub(crate) const ROOM_BACK: u32 = 5;
pub(crate) const ROOM_STILL: u32 = 10;

/// Вопрос скрипта, ушедший игроку: кому, что, когда и сказано ли в журнале о долгом ожидании.
struct AskSent {
    player: PlayerId,
    what: String,
    at: std::time::Instant,
    slow: bool,
}

/// Вопрос скрипта без ответа дольше — строка в журнале: партия на нём стоит и не сохраняется.
const ASK_SLOW: std::time::Duration = std::time::Duration::from_secs(30);

/// Прежнее подключение игрока молчит дольше (клиент пингует раз в секунду) — связь оборвалась без извещения: новый вход
/// тем же рейнджером его заменяет, а не ждёт [`transport::SILENT`].
const REJOIN_QUIET: std::time::Duration = std::time::Duration::from_secs(5);

struct Conn {
    tx: crate::transport::Outbox,
    player: Option<PlayerId>,
    /// Настройка `FilmSpeed` клиента (протокол 93): длина его плёнки суток.
    film_speed: u8,
    /// `CountFilmSave` клиента (протокол 136): столько записей истории полётов хранить его игроку.
    film_days: usize,
    /// Экран «Войти» входящего (протокол 95): имя, игрока нет.
    joining: Option<String>,
    /// Повторный вход участника с обрывом: снимок нужен уже с итогом боя.
    after_arcade: Option<Box<ClientMsg>>,
    rtt: Option<u32>,
    ping_at: Option<std::time::Instant>,
    /// Откуда подключение: игрок с машины сервера (петля) поднимает хост общего планетарного боя.
    addr: Option<std::net::SocketAddr>,
    /// Пароль партии, присланный до входа.
    password: Option<String>,
    /// Какие сохранения без окна ему уже ушли.
    auto_push: turn_save::AutoPush,
    /// Сколько ещё сохранений подряд примет от него комната хаба: каждое — файл в несколько мегабайт и стоящий ход.
    pace: turn_save::SavePace,
    /// Когда игрок последний раз что-то делал.
    seen: away::Seen,
    /// Пути кораблей — «фактические».
    actual_paths: bool,
    /// Частота отправки журнала целиком.
    journal: JournalPace,
    /// Номер отправленного после отката входа. На обычной границе суток запрета нет.
    wait_world: Option<u64>,
}

/// Сколько раз подряд журнал уйдёт целиком и как часто потом. Игрок открывает его клавишей реже.
#[derive(Default)]
struct JournalPace(Option<std::time::Instant>);

impl JournalPace {
    const STEP: Duration = Duration::from_millis(250);
    const BURST: u32 = 8;

    fn take(&mut self) -> bool {
        let now = std::time::Instant::now();
        let next = self.0.map_or(now, |t| t.max(now)) + Self::STEP;
        let ok = next <= now + Self::STEP * Self::BURST;
        if ok {
            self.0 = Some(next);
        }
        ok
    }
}

/// `CountFilmSave` по умолчанию, пока клиент не прислал свой.
const FILM_DAYS: usize = 7;

/// Сервер останавливается: столько партия ждёт, пока игроки заберут сохранения и выйдут; ушёл последний — ещё не меньше
/// [`STOP_LINGER`] и пока ему идёт файл ([`Party::sending`]). Вместе с записью — меньше срока службы (`TimeoutStopSec=60`).
const STOP: Duration = Duration::from_secs(35);
const STOP_LINGER: Duration = Duration::from_secs(5);

/// Комната не кончается, пока вышедшему игроку идёт его сохранение ([`Party::sending`]), но не дольше этого: столько же
/// его ждёт и клиент (`leaving.rs`).
const TAIL: Duration = Duration::from_secs(300);
/// Как часто смотреть, дошло ли.
const TAIL_POLL: Duration = Duration::from_millis(200);

/// Рейнджеров в партии всего, вместе с вышедшими: каждое новое имя остаётся в мире и в сохранении навсегда. Вчетверо больше самой большой партии: игрокам предел не заметен.
const RANGERS_MAX: usize = 4 * mv_proto::MAX_PLAYERS_TOP as usize;
/// Новых рейнджеров с одного адреса: столько сразу — все места одного адреса ([`addrs::CONNS`]), дальше один в минуту. Свой
/// компьютер — без предела.
const NEWCOMERS: (u32, u64) = (addrs::CONNS as u32, 60);

/// Автосейв закрываемой комнаты не записался (полон диск, нет прав): повторить через столько и не больше стольких раз.
const CLOSE_AGAIN: Duration = Duration::from_secs(60);
const CLOSE_TRIES: u32 = 5;
/// Остановка сервера: сколько ждать прежней записи и сколько раз пробовать свою.
const STOP_BUSY: Duration = Duration::from_secs(15);
const STOP_TRIES: u32 = 3;

/// Клиент пингует раз в секунду (`ClientMsg::Ping`); молчит дольше — «нет связи» на табло напарников.
const PING_QUIET_MS: u128 = 3000;
/// До первой посылки клиент ещё может грузить данные игры.
const FIRST_PING_GRACE: Duration = Duration::from_secs(25);

impl Conn {
    fn silence(&self) -> Duration {
        self.ping_at.map_or_else(
            || {
                self.seen
                    .opened
                    .elapsed()
                    .saturating_sub(FIRST_PING_GRACE - REJOIN_QUIET)
            },
            |ping| ping.elapsed(),
        )
    }
}

/// Принимать подключения на `listener` и вести партию в мире `world`. Возвращается, только если очередь событий
/// закрылась (на практике — никогда). Без папки сохранений.
pub async fn serve(listener: TcpListener, world: World, settings: Settings) -> anyhow::Result<()> {
    serve_with(listener, world, settings, None).await
}

/// Как [`serve`], с папкой сохранений партии `save_dir` (`ClientMsg::Save`, протокол 32).
pub async fn serve_with(
    listener: TcpListener,
    world: World,
    settings: Settings,
    save_dir: Option<PathBuf>,
) -> anyhow::Result<()> {
    serve_opts(
        listener,
        world,
        settings,
        ServeOpts {
            save_dir,
            ..ServeOpts::default()
        },
    )
    .await
}

/// Настройки сервера сверх протокольных: папка сохранений; папка игры и язык — для боёв аркады (карты арен), такт
/// боя (мс) и как часто слать хэш (тактов).
#[derive(Clone, Debug)]
pub struct ServeOpts {
    pub save_dir: Option<PathBuf>,
    /// Отошедшие от игры игроки.
    pub away: away::AwayRules,
    /// Сохранение по суткам `TurnSave` раз в столько суток; 0 — нет.
    pub turn_save: u32,
    pub game: Option<PathBuf>,
    pub lang: String,
    pub tick_ms: u32,
    pub hash_every: u32,
    /// Отладочный множитель урона партии: 0 — выкл.
    pub dev_damage: u32,
    pub hooks: RunHooks,
    /// Таймер хода, который хост меняет посреди партии (настройки «Мультиплеер»): мс, 0 — без таймера. Есть —
    /// заменяет `Settings::turn_timer_ms` при каждой проверке готовности.
    pub timer: Option<std::sync::Arc<std::sync::atomic::AtomicU64>>,
    /// Чат партии от хоста: `false` — выключен. Нет — включён всегда
    /// (выделенный сервер).
    pub chat: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// История полётов игроков из сохранения партии (`savegame`, протокол 136).
    pub history: savegame::FilmHistory,
    pub mods: Option<Vec<String>>,
    /// Директория сервера MatrixNet `хост:порт` для общих планетарных боёв (протокол 141): бой идёт через его комнату.
    /// `None` — `MV_MATRIXNET`, пусто и там — прямой бой (хост боя — машина игрока).
    pub matrixnet: Option<String>,
    /// Партия — комната хаба: сведения для списка комнат, сохранения — игрокам, пустая закрывается.
    pub hub: Option<hub::PartyHooks>,
    /// Постоянная партия общего сервера: создателя у неё нет, первый вошедший — случайный игрок, поэтому чит-коды
    /// выключены.
    pub ownerless: bool,
    /// Режим ходов при запуске: непрерывно с этой скоростью — партия начинается на паузе; `None` — «по
    /// готовности».
    pub continuous: Option<mv_proto::DaySpeed>,
    /// Режим ходов, который хост меняет посреди партии (настройки «Мультиплеер»): код [`flow::knob_encode`]. Есть —
    /// сервер смотрит его дважды в секунду; включённый режим начинается на паузе, скорость по умолчанию идущий режим не
    /// меняет.
    pub flow_knob: Option<std::sync::Arc<std::sync::atomic::AtomicU64>>,
    /// Сколько ждать «плёнка взята» отстающего сверх срока суток.
    pub film_grace: Duration,
    /// Отладка: корпус игрока с этим именем при входе — столько
    /// очков; в обычной партии нет.
    pub debug_hull: Option<(String, i32)>,
    /// Отладка (`mv-server --debug-kill`): корабль игрока с этим именем гибнет в бою суток с этим номером там, где
    /// стоит (признак мира «к уничтожению», как у сценария `ShipDestroyType`); в обычной партии нет.
    pub debug_kill: Option<(String, u32)>,
    /// Бои партии от хоста: код [`mv_proto::ActivityRules::bits`]; сервер смотрит его в начале каждого боя.
    /// Нет — кооператив.
    pub battle: Option<std::sync::Arc<std::sync::atomic::AtomicU32>>,
    /// Игроков в сети не больше.
    pub max_players: u32,
    /// Пароль партии; пусто — вход свободный. Хозяин меняет его посреди партии ([`ClientMsg::PartyLock`]).
    pub password: String,
    /// Хозяин партии, поднятой после сбоя: он прежний, кто бы ни вошёл первым. `None` — первый вошедший.
    pub owner: Option<String>,
}

/// Общий планетарный бой, из которого ушёл хозяин: сколько ждать итога гостей.
const ORPHAN_LIMIT: Duration = Duration::from_secs(600);
/// Бой одного игрока, чья связь оборвалась: окно боя идёт и без неё, а клиент входит заново до 5 минут —
/// столько ждём его итога, с запасом.
const OWNER_LIMIT: Duration = Duration::from_secs(360);
/// Хозяин такого боя вошёл: окно ещё идёт — клиент говорит об этом сразу ([`ClientMsg::RobotOn`]), иначе бой окончен.
const OWNER_SAYS: Duration = Duration::from_secs(15);
/// Мест людей на стороне карты MatrixNet (`-shared`): в кооперативе людей в бою не больше.
const ROBOT_SEATS: usize = 4;

/// Имя и пароль комнаты MatrixNet для планетарного боя `battle` (протокол 141): метка — наносекунды часов сервера,
/// перемешанные с номером боя (SplitMix64). Имя короче предела сервера MatrixNet (40 знаков), пароль — 12 знаков из 24.
fn matrixnet_room(battle: u32) -> (String, String) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let mut z = now ^ (u64::from(battle) << 32) ^ 0x9E37_79B9_7F4A_7C15;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (
        format!("Multiverse {:04x}-{battle}", z & 0xFFFF),
        format!("{:012x}", z >> 16),
    )
}

/// Снимок для проверки возврата партнёра до выдачи следующей заявки на бой.
pub type AfterArcade = std::sync::Arc<dyn Fn(u32, &World) + Send + Sync>;

#[derive(Clone, Default)]
pub struct RunHooks {
    pub before_day: Option<fn(&mut World)>,
    pub after_day: Option<fn(&mut World)>,
    /// Сразу после команды игрока (до ответа ей).
    pub after_cmd: Option<fn(&mut World)>,
    pub after_arcade: Option<AfterArcade>,
    pub mirror: Option<std::sync::Arc<std::sync::Mutex<Option<World>>>>,
}

impl std::fmt::Debug for RunHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunHooks")
            .field("before_day", &self.before_day.is_some())
            .field("after_day", &self.after_day.is_some())
            .field("after_cmd", &self.after_cmd.is_some())
            .field("after_arcade", &self.after_arcade.is_some())
            .field("mirror", &self.mirror.is_some())
            .finish()
    }
}

impl Default for ServeOpts {
    fn default() -> Self {
        Self {
            save_dir: None,
            turn_save: 0,
            game: None,
            lang: "Rus".into(),
            tick_ms: 20,
            hash_every: 50,
            dev_damage: 0,
            hooks: RunHooks::default(),
            timer: None,
            chat: None,
            history: savegame::FilmHistory::new(),
            mods: None,
            matrixnet: None,
            hub: None,
            ownerless: false,
            continuous: None,
            flow_knob: None,
            film_grace: flow::FILM_GRACE,
            debug_hull: None,
            debug_kill: None,
            battle: None,
            max_players: 0,
            password: String::new(),
            owner: None,
            away: away::AwayRules::default(),
        }
    }
}

/// Как [`serve`], с настройками [`ServeOpts`].
pub async fn serve_opts(
    listener: impl Into<transport::Accept>,
    mut world: World,
    settings: Settings,
    mut opts: ServeOpts,
) -> anyhow::Result<()> {
    if opts.dev_damage > 1 {
        warn!("отладочный множитель урона партии ×{}", opts.dev_damage);
    }
    world.dev_damage = opts.dev_damage;
    netstats::spawn_reporter();
    let ev_rx = transport::listen(
        listener.into(),
        |id, out, addr| Event::Open(id, out, Some(addr)),
        Event::Msg,
        Event::Gone,
    );
    let mut party = Party::new(world, settings);
    party.save_dir = opts.save_dir.clone();
    party.vanilla_shots = opts
        .game
        .as_deref()
        .and_then(|g| mv_data::Install::open(g, &opts.lang).ok())
        .and_then(|i| mv_data::sav::ShotTypes::from_install(&i).ok())
        .or_else(|| Some(mv_data::sav::ShotTypes::vanilla()))
        .map(std::sync::Arc::new);
    party.film_hist = savegame::share(std::mem::take(&mut opts.history));
    party.prisons = party.world.prison_runs.keys().copied().collect();
    party.mods = opts
        .mods
        .clone()
        .or_else(|| opts.game.as_deref().map(mv_data::install::network_mods));
    party.turn_save = opts.turn_save;
    party.matrixnet = opts
        .matrixnet
        .clone()
        .or_else(|| std::env::var("MV_MATRIXNET").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(m) = &party.matrixnet {
        info!("общие планетарные бои — через сервер MatrixNet {m}");
    }
    party.arcade_data =
        opts.game
            .as_deref()
            .and_then(|g| match arcade::ArcadeData::open(g, &opts.lang) {
                Ok(d) => Some(d),
                Err(e) => {
                    warn!("бои аркады: данные игры не открылись ({e:#}) — бои пропускаются");
                    None
                }
            });
    party.tick_ms = opts.tick_ms.max(1);
    party.hash_every = opts.hash_every.max(1);
    party.hooks = opts.hooks.clone();
    party.timer = opts.timer.clone();
    party.chat_knob = opts.chat.clone();
    party.chat_on = opts
        .chat
        .as_ref()
        .is_none_or(|k| k.load(std::sync::atomic::Ordering::Relaxed));
    party.battle_knob = opts.battle.clone();
    party.max_players = mv_proto::max_players(opts.max_players);
    party.password = opts.password.trim().to_string();
    party.hub = opts.hub.clone();
    party.away_rules = opts.away;
    party.ownerless = opts.ownerless;
    party.flow = flow::FlowRun::new(opts.continuous, Instant::now());
    party.flow.grace = opts.film_grace;
    if let Some(name) = &opts.owner {
        party.flow.login(name);
    }
    party.flow_knob = opts.flow_knob.clone();
    party.debug_hull = opts.debug_hull.clone();
    party.debug_kill = opts.debug_kill.clone();
    if party.flow.on {
        info!(
            "непрерывные ходы: скорость {:?}, партия на паузе",
            party.flow.speed
        );
    }
    party.mirror();
    let unsaved = Arc::clone(&party.unsaved);
    party.run(ev_rx).await;
    anyhow::ensure!(
        !unsaved.load(std::sync::atomic::Ordering::Acquire),
        "партия не записана: сервер остановлен без сохранения"
    );
    Ok(())
}

/// Сколько ждать ответов на предложение войти в активность до её начала.
const JOIN_WAIT: Duration = Duration::from_secs(30);

/// Активность, ждущая ответов «по желанию» до начала.
enum Pending {
    Arcade(
        mv_world::arcade::ArcadeCall,
        Box<mv_proto::ArcadeStart>,
        mv_arcade::map::Map,
    ),
    Robot(mv_world::robots::RobotCall, Box<mv_proto::RobotStart>),
}

/// Предложение войти в активность: кому предложено, кто согласился и кто отказался; до
/// начала — срок и ждущая активность, после — вход, пока она идёт.
struct JoinAsk {
    id: u32,
    activity: mv_proto::Activity,
    owner: PlayerId,
    until: Option<Instant>,
    asked: Vec<PlayerId>,
    yes: Vec<PlayerId>,
    no: Vec<PlayerId>,
    pending: Option<Pending>,
}

/// Состояние объединяемой рассылки. Поздние изменения не сдвигают первый срок.
#[derive(Default)]
struct BroadcastGate {
    pending: std::cell::Cell<Option<Instant>>,
    sent: std::cell::Cell<Option<Instant>>,
}

impl BroadcastGate {
    fn request(&self) {
        if self.pending.get().is_none() {
            self.pending.set(Some(Instant::now()));
        }
    }

    fn deadline(&self, empty: bool) -> Option<Instant> {
        let first = self.pending.get()?;
        let at = if empty {
            first
        } else {
            first + Duration::from_millis(200)
        };
        Some(
            self.sent
                .get()
                .map_or(at, |s| at.max(s + Duration::from_millis(100))),
        )
    }

    fn take(&self, empty: bool, now: Instant) -> bool {
        if self.deadline(empty).is_some_and(|at| now >= at) {
            self.pending.set(None);
            self.sent.set(Some(now));
            true
        } else {
            false
        }
    }

    fn close(&self) {
        self.pending.set(None);
        self.sent.set(None);
    }
}

/// История полётов вошедшего, которая идёт вслед за входом ([`Party::history_for`]), и вход, для которого она собрана.
struct Films {
    films: Arc<Vec<mv_proto::FilmRecord>>,
    to: Option<(usize, transport::Outbox)>,
}

impl Films {
    /// После кадра входа. Сжатие — фоном: у ста суток это мегабайты.
    fn send(self) {
        let Some((login, tx)) = self.to.filter(|_| self.films.len() > 1) else {
            return;
        };
        std::thread::spawn(move || {
            // По одной на сервер; пока ждала, вход мог смениться — тогда она уже не нужна.
            static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            if tx.wants_history(login) {
                let old = &self.films[..self.films.len() - 1];
                tx.send_history(login, hub::gzip(&mv_proto::pack_history(old)));
            }
        });
    }
}

struct Party {
    world: World,
    settings: Settings,
    /// Таймер хода от хоста посреди партии (`ServeOpts::timer`) и когда смотреть его снова.
    timer: Option<std::sync::Arc<std::sync::atomic::AtomicU64>>,
    timer_poll: Instant,
    /// Чат партии: выключатель хоста, включён ли и последние строки.
    chat_knob: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    chat_on: bool,
    chat_log: std::collections::VecDeque<mv_proto::ChatLine>,
    /// Бои партии: ручка хоста; нет — кооператив.
    battle_knob: Option<std::sync::Arc<std::sync::atomic::AtomicU32>>,
    /// Отошедшие от игры: правила; кого партия сейчас не ждёт; о ком сказано игрокам; ждёт ли ход экрана
    /// «Войти»; предупреждены ли о закрытии; когда сказано «партия закрыта».
    away_rules: away::AwayRules,
    away: BTreeSet<PlayerId>,
    away_told: BTreeSet<PlayerId>,
    joining_held: bool,
    close_warned: bool,
    closing: Option<Instant>,
    /// Сервер останавливается ([`stop`]): с какого времени и когда ушёл последний игрок.
    stopping: Option<Instant>,
    stop_empty: Option<Instant>,
    /// Вышедшие, которым ещё идёт сохранение, и когда они вышли.
    tails: Vec<(transport::Tail, Instant)>,
    /// Хаб просил закрыть пустую комнату раньше срока ([`hub::PartyHooks::close`]).
    shut: bool,
    /// Автосейв закрываемой комнаты не записался: когда повторить и сколько раз уже пробовали.
    close_again: Option<(Instant, u32)>,
    /// Новые рейнджеры по адресам ([`NEWCOMERS`]).
    newcomers: BTreeMap<std::net::IpAddr, turn_save::Bucket>,
    /// За это сообщение считались сутки: их цена не на том, чьё «готов» пришло последним.
    day_ran: bool,
    /// Предел игроков в сети.
    max_players: u32,
    /// Пароль партии; пусто — вход свободный.
    password: String,
    /// Итоги игроков общего боя. `robot_due` —
    /// срок боя, из которого ушёл хозяин.
    robot_votes: BTreeMap<PlayerId, (i32, [i32; 6])>,
    robot_due: Option<Instant>,
    /// Кто ушёл из партии посреди планетарного боя: их итога не ждём, вернулись — они в основной игре. Итог владельца
    /// PvP-боя, если он уже получен.
    robot_gone: std::collections::BTreeSet<PlayerId>,
    /// Кто вышел из партии посреди кооперативного боя сам, а не потерял связь: их не ждут ([`Self::robot_orphan`]).
    robot_left: BTreeSet<PlayerId>,
    robot_owner_end: Option<mv_proto::RobotEnd>,
    /// Заявки боёв из сохранения, чей хозяин после загрузки (отката) ещё не входил: ждут его входа. И кто из партии с тех
    /// пор выходил.
    late: mv_world::autosave::Battles,
    left: BTreeSet<PlayerId>,
    /// Сутки, на которые отсутствующим уже сдвинуты сроки заданий.
    held_day: Option<u32>,
    held_players: BTreeSet<PlayerId>,
    ordered_players: BTreeSet<PlayerId>,
    /// Награда идущего планетарного боя × число людей в матче — по ручке хоста в начале боя.
    robot_scale: bool,
    /// Предложение войти в активность и номер следующего.
    join_ask: Option<JoinAsk>,
    /// В текущий квест можно войти и после ответа на предложение боя.
    quest_ask: Option<JoinAsk>,
    next_ask: u32,
    /// Кто в идущем текстовом квесте; `None` — все в сети. `quest_on` — участники квеста уже выбраны.
    quest_voters: Option<Vec<PlayerId>>,
    quest_on: bool,
    /// Дни квеста идут (их могло прервать окно скрипта): сколько суток мир ещё должен отработать, прежде чем квест
    /// продолжится. Счёт — сутками, а не их номером: в стазисе номер стоит.
    quest_left: Option<u32>,
    /// Севшие с тюремным квестом, о которых сервер знает: пропал из мира — квест снят (залог).
    prisons: std::collections::BTreeSet<PlayerId>,
    conns: BTreeMap<ConnId, Conn>,
    deadline: Option<Instant>,
    auto_at: Option<Instant>,
    /// Конец плёнки прошлых суток у тех, кто в перелёте: раньше него ход «по готовности» не начинается.
    film_until: Option<Instant>,
    /// Погибшие при штрафе «Игра окончена», которых нет в сети: когда откатить партию без них ([`Self::fallen_check`]).
    fallen_out: BTreeMap<PlayerId, Instant>,
    /// Идущий расчёт суток начат автопрокруткой, а не готовностью игроков.
    auto_run: bool,
    /// ИИ кораблей NPC: выдаёт приказы перед расчётом каждого дня.
    brain: AiBrain,
    /// Папка сохранений партии (`savegame`); нет — сохранять нельзя.
    save_dir: Option<PathBuf>,
    vanilla_shots: Option<std::sync::Arc<mv_data::sav::ShotTypes>>,
    /// Сохранение по суткам: раз в столько суток по номеру суток; 0 — нет.
    turn_save: u32,
    /// Комната хаба и с какого момента в ней нет игроков.
    hub: Option<hub::PartyHooks>,
    /// [`ServeOpts::ownerless`].
    ownerless: bool,
    hub_empty: Option<Instant>,
    /// Созвездия на конец прошлых разосланных суток у каждого игрока:
    /// изменились — уходят ему в итоге суток.
    consts_sent: BTreeMap<PlayerId, Vec<mv_proto::ConstellationInfo>>,
    /// Дыры звезды, которую показывает клиент игрока, — какие он знает: сменились между сутками — [`ServerMsg::Holes`].
    holes_sent: std::cell::RefCell<BTreeMap<PlayerId, (StarId, Vec<mv_proto::HoleInfo>)>>,
    /// Предметы звезды, которые клиент игрока знает: номер и количество. Сменились между сутками — новый список
    /// ([`ServerMsg::StarItems`]).
    items_sent: std::cell::RefCell<BTreeMap<PlayerId, (StarId, views::ItemsMark)>>,
    /// Список предметов сменился — разослать в конце пачки событий, как «ждут» ([`Party::send_items`]).
    items_due: BroadcastGate,
    /// Длинные тексты сообщений, которые клиент игрока уже получил; вход начинает заново.
    texts_sent: TextsSent,
    /// История полётов игроков: плёнки суток, разосланные игроку, от старой к
    /// новой, не больше его `CountFilmSave`; уходит во вход ([`Snapshot::history`]) и в сохранение партии.
    film_hist: savegame::SharedHistory,
    /// Фоновая запись сохранения идёт ([`Party::save_bg`]): следующую не начинаем.
    save_busy: Arc<std::sync::atomic::AtomicBool>,
    /// Сохранения без окна, которые не записались: предупреждение игроку.
    save_fails: Arc<turn_save::Failures>,
    /// Сутки, перед расчётом которых сохранение хода уже сделано: окно скрипта могло прервать расчёт.
    turn_saved: Option<u32>,
    /// Для готовности: отличает и ходы с тем же днём (стазис, откат).
    turn_serial: u64,
    /// Мир, снятый для только что вышедшего и ещё не записанный: следующему в те же сутки он же.
    leave_copy: std::sync::Weak<World>,
    /// Сервер остановлен, а партию записать не вышло ([`Self::stop_save`]).
    unsaved: Arc<std::sync::atomic::AtomicBool>,
    /// Когда партия последний раз записана и за какие сутки: в хабе — не реже раза в 5 минут.
    saved_at: Option<(Instant, u32)>,
    /// Мир последнего сохранения партии; до первого сохранения — начало партии.
    rollback: Option<Arc<World>>,
    /// Отметка снимка точки отката.
    rollback_mark: u64,
    pending_turn: turn_save::Pending,
    /// Придержанное сохранение ещё пишется — отдать его игрокам не раньше этого срока.
    push_retry: Option<Instant>,
    mods: Option<Vec<String>>,
    /// Директория сервера MatrixNet для общих планетарных боёв (протокол 141); `None` — прямой бой.
    matrixnet: Option<String>,
    /// Последний список изменений окон каждого игрока (протокол 137).
    ui_sent: BTreeMap<PlayerId, mv_proto::UiOverrides>,
    /// Бои аркады: данные игры, идущий бой, номер следующего боя, такт и хэш.
    arcade_data: Option<arcade::ArcadeData>,
    arcade: Option<arcade::Live>,
    transit: Option<transit::Trip>,
    next_battle: u32,
    tick_ms: u32,
    hash_every: u32,
    next_tick: Option<Instant>,
    /// «Ждут» (`ServerMsg::Waiting`) нужно разослать — с какого момента ([`Party::broadcast_waiting`]): рассылка
    /// склеивается до конца пачки событий, иначе каждое «готов» шлёт всем полный список (N² кадров за сутки).
    waiting_due: BroadcastGate,
    /// Что знают клиенты в игре после прошлого «ждут» или итога суток: игроки в сети и список (разностная рассылка,
    /// протокол 157); `None` — следующее «ждут» полное (вход клиента — слепок со своим списком).
    waiting_base: std::cell::RefCell<Option<(Vec<PlayerId>, Vec<mv_proto::PlayerInfo>)>>,
    /// Экран идущего квеста нужно разослать — с какого момента: голоса склеиваются до конца пачки событий, как «ждут». Закрытие квеста уходит сразу.
    quest_due: BroadcastGate,
    /// Планетарный бой (протокол 35): идущий (заявка и описание) и заявки мира.
    robot: Option<(mv_world::robots::RobotCall, mv_proto::RobotStart)>,
    /// Владельцу заявки уже сказано, чьего боя он ждёт.
    robot_wait: BTreeMap<PlayerId, PlayerId>,
    /// Итог общего боя из окна гостя (бой, игрок, код, статистика): у всех окон боя одна сторона (`-side 1`), итог общий.
    /// Хозяин прислал «не состоялся» — берётся этот.
    robot_guest: Option<(u32, PlayerId, i32, [i32; 6])>,
    /// Места на старте в каждом окне кооператива. При отказе комнаты у хозяина
    /// и продолжении боя гостями результаты могут относиться к разным запускам.
    robot_seats: BTreeMap<PlayerId, u8>,
    hooks: RunHooks,
    /// Окна скриптов (`mv_world::modal`): разосланные вопросы (номер → игрок) и команды, которые их открыли (ответ
    /// повторяет команду — рассылка после неё как после самой команды).
    modal_sent: BTreeMap<u64, AskSent>,
    /// Кому задан вопрос о планетарном бое без исхода.
    held_asked: BTreeSet<PlayerId>,
    modal_cmds: BTreeMap<u64, Cmd>,
    /// Непрерывные ходы: расписание суток, ручка режима хоста, последнее разосланное состояние, когда
    /// проверить расписание снова; входящих больше не ждём (истёк таймер хода).
    flow: flow::FlowRun,
    flow_knob: Option<std::sync::Arc<std::sync::atomic::AtomicU64>>,
    flow_sent: Option<mv_proto::Flow>,
    flow_at: Option<Instant>,
    joining_waived: bool,
    debug_hull: Option<(String, i32)>,
    debug_kill: Option<(String, u32)>,
    debug_killed: Option<mv_world::ShipId>,
    /// Выбор рейнджера вошедших новым именем (раса, портрет, характер, навыки, предметы и зерно — как при рождении): откат
    /// варианта 1 к точке, где их ещё нет, рождает того же рейнджера заново, а не безликого.
    joiners: BTreeMap<
        String,
        (
            mv_world::newgame_start::NewPlayer,
            mv_world::newgame_start::StartChoice,
        ),
    >,
    /// Последняя строка журнала о гибели игрока: пишется при смене.
    death_seen: BTreeMap<PlayerId, String>,
}

/// Кадр конца планетарного боя: итог владельца `o`.
fn robot_end_msg(
    start: &mv_proto::RobotStart,
    code: i32,
    o: &mv_world::robots::RobotOutcome,
) -> mv_proto::RobotEnd {
    mv_proto::RobotEnd {
        battle: start.battle,
        owner: start.owner,
        code,
        money: o.money,
        exp: o.exp,
        line: o.line.as_ref().map(views::gov_line),
        surrender: o.surrender,
        answers: o.answers,
        award: o.award.join("\r\n"),
    }
}

impl Party {
    /// Сколько ждать конца плёнки суток у игроков `online` (самая длинная), мс.
    fn film_wait_ms(&self, online: &[PlayerId]) -> u64 {
        let steps = u32::from(mv_film::FRAMES - 1);
        let longest = online
            .iter()
            .map(|p| {
                let act = self.world.players.get(p).map_or([0, 0], |x| x.day_act);
                let fs = self
                    .conns
                    .values()
                    .find(|c| c.player == Some(*p))
                    .map_or(1, |c| c.film_speed);
                mv_film::act_tick_at(act[0], act[1], fs, steps)
            })
            .fold(0.0, f64::max);
        (longest * self.settings.film_ms as f64 / 2500.0).round() as u64
    }

    fn new(mut world: World, settings: Settings) -> Self {
        // Окна скриптов ждут ответа игрока (`mv_world::modal`); без сервера — ответ по умолчанию.
        world.modal_enable();
        let rollback = world.death_reload().then(|| Arc::new(world.clone()));
        let chat_log = lounge::from_text(&world.chat);
        Self {
            rollback,
            rollback_mark: 0,
            pending_turn: Default::default(),
            push_retry: None,
            world,
            settings,
            conns: BTreeMap::new(),
            deadline: None,
            auto_at: None,
            film_until: None,
            fallen_out: BTreeMap::new(),
            auto_run: false,
            brain: AiBrain::new(),
            save_dir: None,
            vanilla_shots: None,
            turn_save: 0,
            hub: None,
            ownerless: false,
            hub_empty: None,
            stopping: None,
            stop_empty: None,
            tails: Vec::new(),
            shut: false,
            close_again: None,
            newcomers: Default::default(),
            day_ran: false,
            consts_sent: BTreeMap::new(),
            holes_sent: Default::default(),
            items_sent: Default::default(),
            items_due: Default::default(),
            texts_sent: Default::default(),
            film_hist: BTreeMap::new(),
            save_busy: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            save_fails: Default::default(),
            turn_saved: None,
            turn_serial: 0,
            leave_copy: Default::default(),
            unsaved: Default::default(),
            saved_at: Some((Instant::now(), 0)),
            mods: None,
            matrixnet: None,
            ui_sent: BTreeMap::new(),
            arcade_data: None,
            arcade: None,
            transit: None,
            next_battle: 1,
            tick_ms: 20,
            hash_every: 50,
            next_tick: None,
            waiting_due: BroadcastGate::default(),
            waiting_base: std::cell::RefCell::new(None),
            quest_due: BroadcastGate::default(),
            robot: None,
            robot_wait: BTreeMap::new(),
            robot_guest: None,
            robot_seats: BTreeMap::new(),
            hooks: RunHooks::default(),
            timer: None,
            timer_poll: Instant::now(),
            chat_knob: None,
            chat_on: true,
            chat_log,
            battle_knob: None,
            away_rules: away::AwayRules::default(),
            away: BTreeSet::new(),
            away_told: BTreeSet::new(),
            joining_held: false,
            close_warned: false,
            closing: None,
            max_players: mv_proto::MAX_PLAYERS_DEFAULT,
            password: String::new(),
            robot_votes: BTreeMap::new(),
            robot_due: None,
            robot_gone: Default::default(),
            robot_left: BTreeSet::new(),
            robot_owner_end: None,
            late: Default::default(),
            left: BTreeSet::new(),
            held_day: None,
            held_players: BTreeSet::new(),
            ordered_players: BTreeSet::new(),
            robot_scale: false,
            join_ask: None,
            quest_ask: None,
            next_ask: 1,
            quest_voters: None,
            quest_on: false,
            quest_left: None,
            prisons: Default::default(),
            modal_sent: BTreeMap::new(),
            held_asked: BTreeSet::new(),
            modal_cmds: BTreeMap::new(),
            flow: flow::FlowRun::new(None, Instant::now()),
            flow_knob: None,
            flow_sent: None,
            flow_at: None,
            joining_waived: false,
            debug_hull: None,
            debug_kill: None,
            debug_killed: None,
            joiners: BTreeMap::new(),
            death_seen: BTreeMap::new(),
        }
    }

    /// Идёт бой (аркады или планетарный) или он ждёт ответов «по желанию»: новых боёв не начинаем.
    fn battle_on(&self) -> bool {
        self.arcade.is_some()
            || self.transit.is_some()
            || self.robot.is_some()
            || self.join_ask.as_ref().is_some_and(|a| a.pending.is_some())
    }

    /// Идёт активность: бой, ждущий ответов бой или текстовый квест.
    fn activity_on(&self) -> bool {
        self.battle_on() || self.world.tq_active() || !self.world.prison_runs.is_empty()
    }

    /// Игроки и зрители идущего планетарного боя — первым его хозяин. Закрывший своё окно и ушедший посреди боя — уже не в
    /// бою, и при кооперативе тоже; зритель PvP (−1) — до конца.
    fn robot_players(&self) -> Vec<PlayerId> {
        let Some((_, s)) = &self.robot else {
            return Vec::new();
        };
        let mut all = vec![s.owner];
        if let Some(n) = &s.net {
            let rest = n.players.iter().chain(n.watchers.iter()).copied();
            all.extend(rest.filter(|p| *p != s.owner));
        }
        all.retain(|p| {
            !self.robot_gone.contains(p) && self.robot_votes.get(p).is_none_or(|v| v.0 < 0)
        });
        all
    }

    /// Итога идущего планетарного боя ждать, кроме хозяина, не от кого: напарников нет или они свои окна уже закрыли и
    /// вышли. В PvP — только если их и не было: там ушедшего не ждут.
    fn robot_alone(&self) -> bool {
        let online = self.online();
        let out = |p: &PlayerId| {
            !online.contains(p) || self.robot_gone.contains(p) || self.robot_votes.contains_key(p)
        };
        (self.robot.as_ref()).is_some_and(|(_, s)| {
            s.net.as_ref().is_none_or(|n| {
                self.robot_guest.is_none()
                    && (n.players.iter()).all(|p| *p == s.owner || !n.pvp && out(p))
            })
        })
    }

    /// Игроки в идущей активности: участники боя аркады, игроки и зрители планетарного боя, инициатор
    /// ждущего ответов боя, участники текстового квеста (принудительное участие — все в сети).
    fn activity_players(&self) -> Vec<PlayerId> {
        let mut v = self.battle_players();
        if self.world.tq_active() {
            match &self.quest_voters {
                Some(q) => v.extend(q.iter().copied()),
                None => v.extend(self.online()),
            }
        }
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Кто занят не общим текстовым квестом: в бою, на карте перелёта, ждёт начала своего боя, сидит в тюрьме.
    fn battle_players(&self) -> Vec<PlayerId> {
        // Севшие — в своём тюремном квесте.
        let mut v: Vec<PlayerId> = self.world.prison_runs.keys().copied().collect();
        v.extend(self.transit_viewers());
        if let Some(l) = &self.arcade {
            v.extend(l.start.participants.iter().copied().filter(|p| l.fights(p)));
        }
        v.extend(self.robot_players());
        if let Some(a) = self.join_ask.as_ref().filter(|a| a.pending.is_some()) {
            v.push(a.owner);
        }
        v
    }

    /// Кто отсутствует в сутках, которые отрабатывает текстовый квест: все занятые, кроме его участников. Севший — всегда: у него свой квест.
    fn busy_in_quest(&self) -> Vec<PlayerId> {
        let mut v = self.battle_players();
        let quest = self.quest_voters.clone().unwrap_or_else(|| self.online());
        v.retain(|p| !quest.contains(p) || self.world.in_prison_quest(*p));
        v
    }

    /// Миру — идущие бои и бой, который ждёт ответов «по желанию»: в копии для сохранения их заявки возвращаются в очередь. Выигранный бой — нет: награды уже выданы; перелёт после первого своего боя — тоже.
    fn tell_battles(&mut self) {
        let mut b = mv_world::autosave::Battles::default();
        b.robot.extend(self.robot.iter().map(|(c, _)| c.clone()));
        match self.join_ask.as_ref().and_then(|a| a.pending.as_ref()) {
            Some(Pending::Robot(c, _)) => b.robot.push(c.clone()),
            Some(Pending::Arcade(c, ..)) if self.transit.is_none() => b.arcade.push(c.clone()),
            _ => {}
        }
        let paid = self.arcade.as_ref().is_some_and(|l| l.paid());
        if let Some(t) = self.transit.as_ref().filter(|t| t.fresh() && !paid) {
            b.arcade.push(t.call.clone());
        } else if let Some(l) = (self.arcade.as_ref()).filter(|_| self.transit.is_none() && !paid) {
            b.arcade.push(l.call.clone());
        }
        if !b.arcade.is_empty() {
            b.holds = self.arcade.as_ref().map(|l| l.holds(&self.world));
        }
        b.robot.extend(self.late.robot.iter().cloned());
        b.arcade.extend(self.late.arcade.iter().cloned());
        self.world.autosave.battles = b;
    }

    fn alive(&self, p: PlayerId) -> bool {
        (self.world.players.get(&p)).is_some_and(|x| x.dead.is_none())
    }

    /// Игроки в сети в основной игре: не в идущей активности. Погибшие не в счёт: ждущий капсулу
    /// всегда готов, и без живых сутки бежали бы одни за другими.
    fn main_game(&self) -> Vec<PlayerId> {
        let busy = self.activity_players();
        let online = if self.flow.on {
            self.online()
        } else {
            self.here()
        };
        online
            .into_iter()
            .filter(|p| !busy.contains(p) && self.alive(*p))
            .collect()
    }

    /// Сутки могут идти: активности нет или хотя бы один игрок в сети — в основной игре.
    fn days_may_run(&self) -> bool {
        !self.game_over()
            && !self.waiting_for_return()
            && (!self.activity_on() || !self.main_game().is_empty())
    }

    // Для табло запоминаются даже все отошедшие. Список тех, кого ход
    // пропускает (away), в этом случае пуст, как и при всех активных.
    fn waiting_for_return(&self) -> bool {
        if self.flow.on || self.away_told.is_empty() {
            return false;
        }
        let online = self.online();
        !online.is_empty() && online.iter().all(|p| self.away_told.contains(p))
    }

    /// Конец игры — финал сюжета, один на всех: суток после него нет, иначе непрерывный ход затирал бы
    /// сохранение хода оконченной партией.
    fn game_over(&self) -> bool {
        self.world.ai.game_end.is_some()
    }

    /// Кому, кроме инициатора `owner`, войти в активность `a` по правилам хоста из `available`:
    /// индивидуальное — никому, принудительное — всем; по желанию — `None` (спросить).
    fn join_now(
        &self,
        a: mv_proto::Activity,
        owner: PlayerId,
        available: &[PlayerId],
    ) -> Option<Vec<PlayerId>> {
        let mode = if a == mv_proto::Activity::Arcade {
            self.arcade_join()
        } else {
            self.battle_pvp().join(a)
        };
        match mode {
            mv_proto::JoinMode::Solo => Some(Vec::new()),
            mv_proto::JoinMode::All => {
                Some(available.iter().copied().filter(|&p| p != owner).collect())
            }
            mv_proto::JoinMode::Ask => None,
        }
    }

    /// Предложение войти — игроку `p` (`open: false` — снять виджет).
    fn send_offer(&self, p: PlayerId, a: &JoinAsk, open: bool) {
        let left_ms = a.until.map_or(0, |u| {
            u.saturating_duration_since(Instant::now()).as_millis() as u32
        });
        let owner_name = self
            .world
            .players
            .get(&a.owner)
            .map_or_else(|| format!("#{}", a.owner), |v| v.name.clone());
        self.send_player(
            p,
            &ServerMsg::JoinOffer(mv_proto::JoinOffer {
                id: a.id,
                activity: a.activity,
                owner: a.owner,
                owner_name,
                running: a.until.is_none(),
                left_ms,
                open,
            }),
        );
    }

    /// Новое предложение войти в активность `activity` инициатора `owner` игрокам `asked`; `pending` — ждущая начала
    /// активность (срок [`JOIN_WAIT`]), `None` — уже идёт.
    fn open_ask(
        &mut self,
        activity: mv_proto::Activity,
        owner: PlayerId,
        asked: Vec<PlayerId>,
        pending: Option<Pending>,
    ) {
        // Ждущий бой начинается с согласившимися. Предложение квеста
        // живёт до закрытия квеста независимо от предложений боя.
        self.launch_pending();
        let quest = activity == mv_proto::Activity::Quest;
        self.close_ask(quest);
        let a = JoinAsk {
            id: self.next_ask,
            activity,
            owner,
            until: pending.as_ref().map(|_| Instant::now() + JOIN_WAIT),
            asked,
            yes: Vec::new(),
            no: Vec::new(),
            pending,
        };
        self.next_ask = self.next_ask.wrapping_add(1).max(1);
        info!(
            "участие по желанию: {:?} игрока {owner}, предложено {:?}",
            a.activity, a.asked
        );
        for &p in &a.asked {
            self.send_offer(p, &a, true);
        }
        if quest {
            self.quest_ask = Some(a);
        } else {
            self.join_ask = Some(a);
        }
    }

    /// Снять предложение: виджеты у всех, кому оно открыто.
    fn close_ask(&mut self, quest: bool) {
        let slot = if quest {
            &mut self.quest_ask
        } else {
            &mut self.join_ask
        };
        if let Some(a) = slot.take() {
            for &p in a.asked.iter().filter(|p| !a.no.contains(p)) {
                self.send_offer(p, &a, false);
            }
        }
    }

    /// Ответ игрока `p` на предложение `id`: до начала — в счёт (ответили все — начало); после — вход в
    /// идущую активность (квест — в участники, планетарный бой — зрителем) и виджет снят.
    fn join_answer(&mut self, p: PlayerId, id: u32, join: bool) {
        let Some(a) = self
            .join_ask
            .iter_mut()
            .chain(&mut self.quest_ask)
            .find(|a| a.id == id && a.asked.contains(&p))
        else {
            return;
        };
        if a.yes.contains(&p) || a.no.contains(&p) {
            return;
        }
        if join {
            a.yes.push(p);
        } else {
            a.no.push(p);
        }
        info!(
            "участие по желанию: игрок {p} — {}",
            if join { "да" } else { "нет" }
        );
        if a.pending.is_some() {
            let all = a
                .asked
                .iter()
                .all(|q| a.yes.contains(q) || a.no.contains(q));
            if all {
                self.resolve_ask();
            }
            return;
        }
        let activity = a.activity;
        let snapshot = JoinAsk {
            id: a.id,
            activity: a.activity,
            owner: a.owner,
            until: None,
            asked: Vec::new(),
            yes: Vec::new(),
            no: Vec::new(),
            pending: None,
        };
        self.send_offer(p, &snapshot, false);
        if !join {
            return;
        }
        match activity {
            mv_proto::Activity::Quest => {
                if let Some(mut v) = self.quest_voters.clone()
                    && !v.contains(&p)
                {
                    v.push(p);
                    self.set_quest_voters(Some(v));
                }
                if let Some(q) = views::quest_screen(&self.world) {
                    self.send_quest(&q);
                }
            }
            mv_proto::Activity::Robot => {
                let msg = self.robot.as_mut().and_then(|(_, s)| {
                    let n = s.net.as_mut().filter(|n| !n.matrixnet.trim().is_empty())?;
                    if !n.players.contains(&p) && !n.watchers.contains(&p) {
                        n.watchers.push(p);
                    }
                    self.robot_gone.remove(&p);
                    Some(ServerMsg::RobotStart(Box::new(s.clone())))
                });
                if let Some(m) = msg {
                    self.send_player(p, &m);
                }
            }
            mv_proto::Activity::Arcade => {}
        }
        self.check_ready();
        self.broadcast_waiting();
    }

    /// Срок ответов вышел или ответили все: ждущий бой начинается ([`Self::launch_pending`]).
    fn resolve_ask(&mut self) {
        if self.launch_pending() {
            // Бой снят (хозяина нет в сети) — следующая заявка.
            self.start_requests();
            self.check_ready();
            self.broadcast_waiting();
        }
    }

    /// Ждущий ответов бой начинается с согласившимися в сети; планетарный бой оставляет предложение открытым (вход
    /// зрителем), бой аркады — снимает. `false` — ждущего боя нет.
    fn launch_pending(&mut self) -> bool {
        let Some(mut a) = self.join_ask.take() else {
            return false;
        };
        let Some(pending) = a.pending.take() else {
            self.join_ask = Some(a);
            return false;
        };
        let online = self.online();
        let yes: Vec<PlayerId> = a
            .yes
            .iter()
            .copied()
            .filter(|p| online.contains(p))
            .collect();
        match pending {
            Pending::Arcade(call, mut start, map) => {
                arcade::add_partners(&self.world, &mut start, &yes);
                for &p in a.asked.iter().filter(|p| !a.no.contains(p)) {
                    self.send_offer(p, &a, false);
                }
                self.launch_arcade(call, *start, map);
            }
            Pending::Robot(call, start) => {
                let mut players = vec![start.owner];
                players.extend(yes.iter().copied().filter(|&p| p != start.owner));
                a.until = None;
                // Вход после начала — тем, кто не ответил; отказавшимся виджет снят.
                let left: Vec<PlayerId> = a
                    .asked
                    .iter()
                    .copied()
                    .filter(|p| !a.yes.contains(p) && !a.no.contains(p))
                    .collect();
                for &p in &a.yes {
                    self.send_offer(p, &a, false);
                }
                a.asked = left;
                for &p in &a.asked {
                    self.send_offer(p, &a, true);
                }
                self.launch_robot(call, *start, &players, !a.asked.is_empty());
                // Поздний вход зрителем возможен только там, где действительно начался сетевой бой.
                let shared = self
                    .robot
                    .as_ref()
                    .and_then(|(_, s)| s.net.as_ref())
                    .is_some_and(|n| !n.matrixnet.trim().is_empty());
                if shared && !a.asked.is_empty() {
                    self.join_ask = Some(a);
                } else {
                    for &p in &a.asked {
                        self.send_offer(p, &a, false);
                    }
                }
            }
        }
        true
    }

    /// Текстовый квест начался: участники по правилам хоста — индивидуальное — инициатор, принудительное
    /// — все в сети, по желанию — инициатор и предложение остальным (войти можно, пока квест идёт).
    fn quest_begin(&mut self) {
        let Some((owner, name, prison)) = self
            .world
            .tq_view()
            .map(|r| (r.owner, r.name.clone(), r.prison))
        else {
            return;
        };
        let online = self.online();
        info!(
            "текстовый квест «{name}» игрока {owner} (тюремный: {prison}): участие {:?}",
            self.battle_pvp().quest_join
        );
        match self.battle_pvp().quest_join {
            mv_proto::JoinMode::All => self.set_quest_voters(None),
            mv_proto::JoinMode::Solo => self.set_quest_voters(Some(vec![owner])),
            mv_proto::JoinMode::Ask => {
                // Квест вернулся из стороны или из сохранения: присоединившиеся раньше остаются в нём. Кто за это время начал
                // свой бой — нет: квест ждал бы его голоса до конца боя; ему — предложение, как остальным.
                let mut inside = self.world.tq_members().unwrap_or_default();
                let busy = self.battle_players();
                inside.retain(|p| !busy.contains(p) || self.world.in_prison_quest(*p));
                if !inside.contains(&owner) {
                    inside.insert(0, owner);
                }
                self.set_quest_voters(Some(inside.clone()));
                // Севшие в своём тюремном квесте — не спрашиваем.
                let asked: Vec<PlayerId> = online
                    .into_iter()
                    .filter(|&p| {
                        !inside.contains(&p) && !self.world.in_prison_quest(p) && self.alive(p)
                    })
                    .collect();
                if !asked.is_empty() {
                    self.open_ask(mv_proto::Activity::Quest, owner, asked, None);
                }
            }
        }
    }

    /// Участники квеста — у сервера и в мире (квест держит сутки только их, `World::tq_holds`).
    fn set_quest_voters(&mut self, v: Option<Vec<PlayerId>>) {
        self.world.tq_set_members(v.clone());
        self.quest_voters = v;
    }

    /// Участники квеста в сети (голосуют они).
    fn quest_voters_online(&self) -> Vec<PlayerId> {
        let online = self.here();
        let v: Vec<PlayerId> = match &self.quest_voters {
            Some(v) => v.iter().copied().filter(|p| online.contains(p)).collect(),
            None => online,
        };
        // Севшие голосуют в своём тюремном квесте, общий их не ждёт; погибшему голосовать нечем.
        v.into_iter()
            .filter(|&p| !self.world.in_prison_quest(p) && self.alive(p))
            .collect()
    }

    /// Заявки планетарного боя (протокол 35): заявки мира — в очередь; боя нет — первый: владелец в сети — описание
    // Список проверяем при приглашении и прямо перед запуском, после ответов.
    fn robot_available(&self) -> Vec<PlayerId> {
        self.here()
            .into_iter()
            .filter(|p| self.alive(*p) && !self.world.in_prison_quest(*p))
            .collect()
    }

    /// всем, у боя правительства — автосейв перед ним; иначе заявка снимается.
    fn start_robot(&mut self, call: mv_world::robots::RobotCall) {
        if !self.world.robot_ready(&call) {
            info!(
                "планетарный бой: заявка корабля {} снята — предложение или высадка уже не действуют",
                call.owner
            );
            self.world.robot_skip(&call);
            return;
        }
        let id = self.next_battle;
        let online = self.robot_available();
        let start = self
            .player_of(call.owner)
            .filter(|p| online.contains(p))
            .and_then(|o| views::robot_start(&self.world, &call, id, o));
        let Some(start) = start else {
            warn!(
                "планетарный бой: заявка корабля {} снята — владельца нет в сети или нет карты",
                call.owner
            );
            self.world.robot_skip(&call);
            return;
        };
        self.next_battle += 1;
        let owner = start.owner;
        match self.join_now(mv_proto::Activity::Robot, owner, &online) {
            Some(others) => {
                let mut players = vec![owner];
                players.extend(others);
                self.launch_robot(call, start, &players, false);
            }
            None => {
                let asked: Vec<PlayerId> = online.iter().copied().filter(|&p| p != owner).collect();
                if asked.is_empty() {
                    self.launch_robot(call, start, &[owner], false);
                } else {
                    self.open_ask(
                        mv_proto::Activity::Robot,
                        owner,
                        asked,
                        Some(Pending::Robot(call, Box::new(start))),
                    );
                }
            }
        }
    }

    /// Планетарный бой начинается: игроки боя `players` (инициатор — первым), автосейв, описание всем в сети.
    fn launch_robot(
        &mut self,
        call: mv_world::robots::RobotCall,
        start: mv_proto::RobotStart,
        players: &[PlayerId],
        awaiting_spectators: bool,
    ) {
        let online = self.robot_available();
        let stale_offer = matches!(call.entry, mv_world::robots::RobotEntry::Gov { .. })
            && !self.world.robot_ready(&call);
        if !online.contains(&start.owner) || stale_offer {
            warn!(
                "планетарный бой {}: игрок {} ушёл или заявка устарела — бой снят",
                start.battle, start.owner
            );
            self.world.robot_skip(&call);
            return;
        }
        let id = start.battle;
        let mut start = start;
        let players: Vec<PlayerId> = players
            .iter()
            .copied()
            .filter(|p| online.contains(p))
            .collect();
        start.net = self.robot_net(&players, &start, awaiting_spectators);
        // PvP — только у боя правительства: у Террона и заказа скрипта итог один на мир.
        if let Some(n) = start.net.as_mut() {
            n.pvp = start.entry == 0 && self.battle_pvp().robot;
        }
        self.robot_votes.clear();
        self.robot_gone.clear();
        self.robot_left.clear();
        self.robot_owner_end = None;
        self.robot_due = None;
        self.robot_guest = None;
        self.robot_seats.clear();
        self.robot_scale = self.battle_pvp().robot_scale;
        if matches!(call.entry, mv_world::robots::RobotEntry::Gov { .. }) && self.save_dir.is_some()
        {
            self.world.autosave.on = true;
            self.world.autosave_before(start.owner, false);
            self.flush_autosave();
        }
        info!(
            "планетарный бой {id}: игрок {}, карта {} ({})",
            start.owner, start.map_file, start.map_id
        );
        let msg = ServerMsg::RobotStart(Box::new(start.clone()));
        for p in online {
            self.send_player(p, &msg);
        }
        self.robot = Some((call, start));
        // Табло: кто в бою.
        self.broadcast_waiting();
    }

    /// Общий планетарный бой: в сети больше одного игрока — все в бою; хост боя — игрок с машины сервера
    /// (петля), иначе владелец; адрес хоста для остальных — пусто (адрес сервера) или адрес владельца, каким его видит
    /// сервер.
    fn robot_net(
        &self,
        online: &[PlayerId],
        start: &mv_proto::RobotStart,
        awaiting_spectators: bool,
    ) -> Option<mv_proto::RobotNet> {
        // Только у боя «по желанию» с оставшимся приглашением сохраняем комнату
        // MatrixNet для зрителей. Прямое соединение с одним игроком не открываем.
        let late_entry = awaiting_spectators
            && self
                .matrixnet
                .as_ref()
                .is_some_and(|m| !m.trim().is_empty());
        if online.is_empty() || (online.len() == 1 && !late_entry) {
            return None;
        }
        // Владелец — первым: мест на стороне карты MatrixNet четыре, лишние смотрят бой зрителями, а
        // владелец бьётся всегда.
        let mut players = online.to_vec();
        players.sort_by_key(|&p| p != start.owner);
        let addr_of = |p: PlayerId| {
            self.conns
                .values()
                .filter(|c| c.player == Some(p))
                .find_map(|c| c.addr)
        };
        let local = online
            .iter()
            .copied()
            .find(|&p| addr_of(p).is_some_and(|a| a.ip().is_loopback()));
        let (host, addr) = match local {
            Some(h) => (h, String::new()),
            None => (
                start.owner,
                addr_of(start.owner).map_or_else(String::new, |a| a.ip().to_string()),
            ),
        };
        let seed = start.battle.wrapping_mul(2_654_435_761) & 0x7FFF_FFFF;
        // Через сервер MatrixNet (протокол 141): комнату создаёт владелец; имя и пароль — свои у каждого боя (метка
        // времени сервера), чтобы бои партий на общем сервере MatrixNet не путались и чужие не входили.
        if let Some(m) = &self.matrixnet {
            let (room, pass) = matrixnet_room(start.battle);
            return Some(mv_proto::RobotNet {
                players: players.clone(),
                host: start.owner,
                addr: String::new(),
                port: 0,
                seed,
                matrixnet: m.clone(),
                room,
                pass,
                pvp: false,
                watchers: Vec::new(),
            });
        }
        Some(mv_proto::RobotNet {
            players,
            host,
            addr,
            port: mv_proto::ROBOT_NET_PORT,
            seed,
            ..Default::default()
        })
    }

    /// Итог планетарного боя `battle` (код `code`, статистика `stats`) — в мир; `RobotEnd` и `Me` всем; затем
    /// следующий бой или сутки.
    fn finish_robot(&mut self, code: i32, stats: [i32; 6]) {
        let Some((call, start)) = self.robot.take() else {
            return;
        };
        let guest = self.robot_guest.take();
        self.robot_due = None;
        self.robot_votes.clear();
        self.robot_gone.clear();
        self.robot_left.clear();
        let (source, code, stats) = match guest {
            Some((b, player, c, st)) if !matches!(code, 2..=4) && b == start.battle => {
                info!(
                    "планетарный бой {}: у хозяина итога нет — итог окна гостя, код {c}",
                    start.battle
                );
                (player, c, st)
            }
            _ => (start.owner, code, stats),
        };
        // По окну, которое дало итог. В прямой сети сообщения о составе нет.
        let k = if self.robot_scale {
            self.robot_seats.get(&source).copied().map_or_else(
                || {
                    start
                        .net
                        .as_ref()
                        .map_or(1, |n| n.players.len().clamp(1, ROBOT_SEATS))
                        as u32
                },
                u32::from,
            )
        } else {
            1
        };
        self.robot_seats.clear();
        // Игра боя вылетела без итога, игрок ответил «ОК» — победа засчитана (`FormGov.BattlePlanetQuestCrashed`).
        if code == 3 && stats == [0; 6] {
            warn!(
                "планетарный бой {}: победа без статистики — игра боя вылетела",
                start.battle
            );
        }
        let o = self.world.robot_result_scaled(&call, code, stats, k);
        if !matches!(code, 2..=4) {
            self.world.robot_skip(&call);
        }
        self.robot_end_all(&start, code, &o);
    }

    /// Итог PvP-боя игрока `p`: код его окна (−1 — смотрел зрителем). Своё он получает сразу
    /// ([`Self::settle_pvp`]) и дальше в бою не числится; бой кончается, когда итог прислали все его игроки в сети.
    fn robot_vote(&mut self, p: PlayerId, code: i32, stats: [i32; 6]) {
        let Some((call, start)) = self.robot.clone() else {
            return;
        };
        if !start.net.as_ref().is_some_and(|n| n.players.contains(&p))
            || self.robot_votes.contains_key(&p)
        {
            return;
        }
        info!(
            "планетарный бой {} (PvP): итог игрока {p} — код {code}",
            start.battle
        );
        self.robot_votes.insert(p, (code, stats));
        self.settle_pvp(p, &call, &start, code, stats);
        self.robot_pvp_check();
        if self.robot.is_some() {
            // Закрывший окно — снова в основной игре: сутки могут идти без тех, кто ещё в бою.
            self.broadcast_waiting();
            self.check_ready();
        }
    }

    /// Хозяина в бою нет — ушёл из партии или закрыл своё окно: бой идёт дальше, итог — первое окно гостя с победой,
    /// поражением или сдачей. Пока кто-то бьётся, срок — [`ORPHAN_LIMIT`]. Все, кто бился, потеряли связь, а не вышли
    /// сами: их окна идут и без неё — ждём возвращения [`OWNER_LIMIT`]. Ждать некого —
    /// бой без итога.
    fn robot_orphan(&mut self) {
        let Some((_, s)) = self.robot.as_ref() else {
            return;
        };
        let online = self.online();
        let gone = |p: &PlayerId| !online.contains(p) || self.robot_gone.contains(p);
        // Закрыл своё окно без итога или вышел сам — его итога уже не будет.
        let out = |p: &PlayerId| self.robot_votes.contains_key(p) || self.robot_left.contains(p);
        if !out(&s.owner) && !gone(&s.owner) {
            // Хозяин бьётся: его ждут без срока.
            self.robot_due = None;
            return;
        }
        let guests = s.net.as_ref().map_or(&[][..], |n| &n.players);
        let mut all = guests.iter().filter(|p| **p != s.owner);
        let now = Instant::now();
        if self.robot_guest.is_some() {
            self.finish_robot(0, [0; 6]);
        } else if all.clone().any(|p| !out(p) && !gone(p)) {
            self.robot_due.get_or_insert(now + ORPHAN_LIMIT);
        } else {
            let lost = |p: &PlayerId| !out(p) && !online.contains(p);
            let wait = if lost(&s.owner) || all.clone().any(lost) {
                OWNER_LIMIT
            } else if !out(&s.owner) || all.any(|p| !out(p)) {
                // Вошёл: окно боя ещё идёт — клиент скажет сразу, иначе ждать нечего.
                OWNER_SAYS
            } else {
                self.finish_robot(0, [0; 6]);
                return;
            };
            // Прежний срок мог быть длиннее: бились другие.
            let limit = now + wait;
            self.robot_due = Some(self.robot_due.map_or(limit, |t| t.min(limit)));
        }
    }

    /// Хозяин общего боя закрыл своё окно без итога (вылет, выход), а у гостей бой ещё идёт: матч на сервере MatrixNet
    /// живёт дальше, и их победа засчитывается. Хозяин — снова в основной игре.
    /// `false` — ждать некого, бой кончается его итогом.
    fn robot_owner_out(&mut self, code: i32, stats: [i32; 6]) -> bool {
        if matches!(code, 2..=4) || self.robot_guest.is_some() || !self.robot_guests() {
            return false;
        }
        let Some((_, s)) = self.robot.as_ref() else {
            return false;
        };
        info!(
            "планетарный бой {}: окно хозяина закрыто (код {code}) — бой доигрывают гости",
            s.battle
        );
        self.robot_votes.insert(s.owner, (code.max(0), stats));
        self.robot_orphan();
        true
    }

    /// Есть гости, чьё окно общего боя ещё идёт: не закрыли и сами из партии не вышли; потерявшие связь — в счёт.
    fn robot_guests(&self) -> bool {
        (self.robot.as_ref())
            .and_then(|(_, s)| Some((s.owner, s.net.as_ref()?)))
            .is_some_and(|(owner, n)| {
                n.players.iter().any(|p| {
                    *p != owner && !self.robot_votes.contains_key(p) && !self.robot_left.contains(p)
                })
            })
    }

    /// Бой правительства, взятый игроком `p`, ещё не кончен: сам он своё окно мог уже закрыть, но бой доигрывают гости, и
    /// награда за него — его. Второй раз тот же бой до итога не берётся; в PvP каждый
    /// получает своё сразу.
    fn robot_taken(&self, p: PlayerId) -> bool {
        let Some(ship) = self.world.players.get(&p).map(|v| v.ship) else {
            return false;
        };
        let own = |c: &mv_world::robots::RobotCall| {
            c.owner == ship && matches!(c.entry, mv_world::robots::RobotEntry::Gov { .. })
        };
        let runs = (self.robot.as_ref())
            .is_some_and(|(c, s)| own(c) && !s.net.as_ref().is_some_and(|n| n.pvp));
        runs || matches!(
            self.join_ask.as_ref().and_then(|a| a.pending.as_ref()),
            Some(Pending::Robot(c, _)) if own(c)
        )
    }

    /// Вошедший `p` говорит, что окно боя `battle` у него всё ещё идёт ([`ClientMsg::RobotOn`]): он снова в бою, а итога
    /// хозяина бой опять ждёт без срока. Ушедшего из PvP не ждут и после возвращения.
    fn robot_on(&mut self, p: PlayerId, battle: u32) {
        let alone = self.robot_alone();
        let Some((_, s)) = self.robot.as_ref().filter(|(_, s)| s.battle == battle) else {
            return;
        };
        let inside = (s.net.as_ref())
            .is_some_and(|n| !n.pvp && (n.players.contains(&p) || n.watchers.contains(&p)));
        let owner = s.owner == p;
        // Окно, отдавшее итог, уже не идёт.
        if !(inside || alone && owner)
            || self.robot_votes.contains_key(&p)
            || !self.robot_gone.remove(&p)
        {
            return;
        }
        self.robot_left.remove(&p);
        info!("планетарный бой {battle}: игрок {p} вернулся в партию, его окно боя идёт");
        if owner {
            self.robot_due = None;
        } else if self.robot_due.is_some() {
            // Хозяина в бою нет: срок опять — на бой гостя, а не на его возвращение.
            self.robot_due = Some(Instant::now() + ORPHAN_LIMIT);
        }
        self.broadcast_waiting();
    }

    /// PvP-бой: итог прислали все, кого он ждёт, — конец. Ушедший из партии посреди боя окна больше не ведёт: его не ждём
    /// и после возвращения.
    fn robot_pvp_check(&mut self) {
        let Some((call, start)) = self.robot.as_ref() else {
            return;
        };
        let Some(n) = start.net.as_ref().filter(|n| n.pvp) else {
            return;
        };
        let online = self.online();
        if n.players.iter().any(|p| {
            online.contains(p) && !self.robot_gone.contains(p) && !self.robot_votes.contains_key(p)
        }) {
            return;
        }
        let (call, start) = (call.clone(), start.clone());
        self.robot = None;
        self.robot_votes.clear();
        self.robot_gone.clear();
        self.robot_left.clear();
        match self.robot_owner_end.take() {
            // Владелец своё уже получил: второй `RobotEnd` вернул бы ему прочитанную реплику правительства.
            Some(end) => {
                let msg = ServerMsg::RobotEnd(end);
                for p in self.online() {
                    if p != start.owner {
                        self.send_player(p, &msg);
                    }
                }
                self.robot_over(&start);
            }
            // Итога владельца нет (ушёл посреди боя).
            None => {
                self.world.robot_skip(&call);
                self.robot_end_all(&start, 0, &Default::default());
            }
        }
    }

    fn settle_pvp(
        &mut self,
        p: PlayerId,
        call: &mv_world::robots::RobotCall,
        start: &mv_proto::RobotStart,
        code: i32,
        stats: [i32; 6],
    ) {
        let owner = p == start.owner;
        let code = match code {
            4 if owner => 4,
            2 | 4 => 2,
            3 => 3,
            _ => 0,
        };
        let Some((ship, name)) = self.world.players.get(&p).map(|v| (v.ship, v.name.clone()))
        else {
            return;
        };
        // Награда по числу участников: игроков с итогом поражения, победы или сдачи и ещё не кончивших бой.
        let k = if self.robot_scale {
            let online = self.online();
            let n = start.net.as_ref().map_or(1, |n| {
                n.players
                    .iter()
                    .filter(|p| match self.robot_votes.get(p) {
                        Some(v) => (2..=4).contains(&v.0),
                        None => online.contains(p) && !self.robot_gone.contains(p),
                    })
                    .count()
            });
            n.max(1) as u32
        } else {
            1
        };
        let o = if owner || code != 0 {
            let call = mv_world::robots::RobotCall {
                owner: if owner { call.owner } else { ship },
                entry: call.entry.clone(),
            };
            let o = self.world.robot_result_scaled(&call, code, stats, k);
            if code == 0 {
                self.world.robot_skip(&call);
            }
            o
        } else {
            Default::default()
        };
        info!(
            "планетарный бой {} (PvP): игрок {p} — код {code}, деньги {}, опыт {}",
            start.battle, o.money, o.exp
        );
        let said = match code {
            3 => Some(format!("победа, +{} кр., +{} опыта", o.money, o.exp)),
            2 => Some(format!("поражение, утешение {} кр.", o.money)),
            4 => Some("сдача".to_string()),
            _ => None,
        };
        if let Some(t) = said {
            // Реплику правительства слышит только владелец; остальным награда боя — личным сообщением.
            if !owner {
                let mut text = format!("Планетарный бой (PvP), планета {}: {t}", start.planet);
                if !text.ends_with('.') {
                    text.push('.');
                }
                for l in o.award.iter().filter(|l| !l.trim().is_empty()) {
                    text.push_str("\r\n");
                    text.push_str(l.trim());
                }
                self.world.robot_note(ship, text);
            }
            let x = if k > 1 {
                format!(" (награда по числу участников: {k})")
            } else {
                String::new()
            };
            let dot = if t.ends_with('.') { "" } else { "." };
            self.system_line(format!("Планетарный бой (PvP){x}: {name} - {t}{dot}"));
        }
        if owner {
            let end = robot_end_msg(start, code, &o);
            self.send_player(p, &ServerMsg::RobotEnd(end.clone()));
            self.robot_owner_end = Some(end);
        }
        if let Some(me) = views::me_view(&self.world, p) {
            self.send_me(p, me);
        }
    }

    /// Конец планетарного боя для всех: `RobotEnd` и `Me`, затем следующий бой или сутки.
    fn robot_end_all(
        &mut self,
        start: &mv_proto::RobotStart,
        code: i32,
        o: &mv_world::robots::RobotOutcome,
    ) {
        info!(
            "планетарный бой {} кончился: код {code}, деньги {}, опыт {}",
            start.battle, o.money, o.exp
        );
        let msg = ServerMsg::RobotEnd(robot_end_msg(start, code, o));
        for p in self.online() {
            self.send_player(p, &msg);
        }
        self.robot_over(start);
    }

    /// Планетарный бой кончился у всех: приглашение зрителям снято, `Me` всем, затем следующий бой или сутки.
    fn robot_over(&mut self, start: &mv_proto::RobotStart) {
        if self
            .join_ask
            .as_ref()
            .is_some_and(|a| a.activity == mv_proto::Activity::Robot && a.pending.is_none())
        {
            self.close_ask(false);
        }
        info!("планетарный бой {}: все вышли", start.battle);
        for p in self.online() {
            if start.owner == p || start.net.as_ref().is_some_and(|n| n.players.contains(&p)) {
                self.send_hail(p);
            }
            if let Some(me) = views::me_view(&self.world, p) {
                self.send_me(p, me);
            }
        }
        self.start_requests();
        if !self.battle_on() {
            self.check_ready();
            self.broadcast_waiting();
        }
    }

    /// Бои партии сейчас: ручка хоста; нет — кооператив.
    fn battle_pvp(&self) -> mv_proto::ActivityRules {
        self.battle_knob
            .as_ref()
            .map_or_else(mv_proto::ActivityRules::default, |k| {
                mv_proto::ActivityRules::from_bits(k.load(std::sync::atomic::Ordering::Relaxed))
            })
    }

    /// Новое имя `name` на вид не отличить от имени рейнджера партии.
    fn twin(&self, name: &str) -> Option<String> {
        let players = &self.world.players;
        if players.values().any(|p| p.name == name) || self.world.free_ship_named(name).is_some() {
            return None;
        }
        let look = transport::look(name);
        let other = players
            .values()
            .find(|p| transport::look(&p.name) == look)?;
        Some(format!(
            "Имя «{name}» не отличить от имени «{}» - такой рейнджер в партии уже есть. Выберите другое.",
            other.name
        ))
    }

    /// Мест нет: игроков в сети — предел хоста, а входящий `name` не из них (свой вход заново пускаем). Имя
    /// двойника — тоже отказ ([`Self::twin`]).
    fn party_full(&self, name: &str) -> Option<String> {
        // По правилам «Новой игры». Сохранённые длинные имена по-прежнему допускаем.
        if name.chars().count() > 13 && !self.ranger_known(name) {
            return Some("Имя нового рейнджера не должно быть длиннее 13 знаков.".into());
        }
        if let Some(why) = self.twin(name) {
            return Some(why);
        }
        self.no_room(name)
    }

    fn no_room(&self, name: &str) -> Option<String> {
        let online = self.online();
        let back = online
            .iter()
            .any(|p| self.world.players.get(p).is_some_and(|v| v.name == name));
        (!back && online.len() as u32 >= self.max_players).then(|| {
            format!(
                "В партии уже {} игроков в сети - мест нет (предел хоста «Игроков в партии»: {}).",
                online.len(),
                self.max_players
            )
        })
    }

    /// Строка чата от сервера (без игрока) — в журнал чата и всем игрокам в игре.
    fn system_line(&mut self, text: String) {
        let line = mv_proto::ChatLine {
            from: None,
            name: String::new(),
            text,
            items: Vec::new(),
        };
        self.chat_say(line);
    }

    /// Владелец боя — игрок, чей корабль `ship`.
    /// У игрока есть ожидающий или идущий бой аркады: заявка мира, очередь сервера или бой (владелец — его корабль).
    fn arcade_waits(&self, player: PlayerId) -> bool {
        let Some(ship) = self.world.players.get(&player).map(|p| p.ship) else {
            return false;
        };
        self.world.arcade_calls.iter().any(|c| c.owner == ship)
            || self.join_ask.as_ref().is_some_and(|a| {
                a.owner == player && matches!(a.pending, Some(Pending::Arcade(..)))
            })
            || self.arcade.as_ref().is_some_and(|l| l.fights(&player))
    }

    fn mods_mismatch(&self, theirs: Option<&[String]>) -> Option<String> {
        mods_mismatch(self.mods.as_deref(), theirs)
    }

    fn player_of(&self, ship: mv_world::ShipId) -> Option<PlayerId> {
        self.world
            .players
            .iter()
            .find(|(_, p)| p.ship == ship)
            .map(|(id, _)| *id)
    }

    /// Бой из сохранения (чёрная дыра, старый гипер, Террон, заказ боя аркады скриптом) начинается, когда войдёт его хозяин: первым после загрузки мог
    /// войти напарник, и его команда снимала бы заявку. Кто уже выходил — тот ушёл сам, а корабль с
    /// автоботом летит без хозяина: их бои снимаются.
    fn late_battles(&mut self) {
        let online = self.online();
        let late: BTreeSet<_> = (self.world.players.iter())
            .filter(|(p, _)| !online.contains(p) && !self.left.contains(p) && !self.unattended(**p))
            .map(|(_, v)| v.ship)
            .collect();
        let robots = &mut self.world.robot_calls;
        self.late.robot.extend(robots.extract_if(.., |c| {
            matches!(c.entry, mv_world::robots::RobotEntry::Terron { .. })
                && late.contains(&c.owner)
        }));
        let arcade = &mut self.world.arcade_calls;
        // Прыгнул снова — прежний бой уже не его.
        (self.late.arcade).retain(|old| arcade.iter().all(|c| c.owner != old.owner));
        self.late
            .arcade
            .extend(arcade.extract_if(.., |c| late.contains(&c.owner)));
        // Заказ стоит в своей очереди мира до итога боя: там и ждёт.
        self.world.orders_late = late;
    }

    /// Один общий выбор на все очереди. После снятия негодной заявки выбираем заново.
    fn start_requests(&mut self) {
        use mv_world::scripts::NextBattle;
        self.late_battles();
        // Прошлый бой мог кончиться этим же событием — в автосейв перед квестом заявки он не идёт.
        self.tell_battles();
        let video = self.world.video_player();
        // Сервер останавливается: заявки уедут в сохранение, бой начнётся после загрузки.
        while self.stopping.is_none() && !self.battle_on() {
            match self.world.next_battle_request() {
                Some(NextBattle::Robot) => {
                    let c = self.world.robot_calls.remove(0);
                    self.start_robot(c);
                }
                Some(NextBattle::Arcade) => {
                    let c = self.world.arcade_calls.remove(0);
                    if matches!(c.entry, mv_arcade::party::Entry::OldHyper { .. })
                        && self.arcade_data.is_some()
                    {
                        self.enter_transit(c);
                    } else {
                        self.start_arcade(c);
                    }
                }
                Some(NextBattle::Order) => {
                    let Some(c) = self.world.arcade_order_call() else {
                        break;
                    };
                    self.start_arcade(c);
                }
                None if self.video_offline() => continue,
                None => break,
            }
        }
        if self.world.take_tq_new() {
            self.quest_step();
        }
        if self.world.video_player() != video {
            self.me_all();
        }
        self.tell_robot_wait();
    }

    fn tell_robot_wait(&mut self) {
        let owner = self
            .robot
            .as_ref()
            .map(|(_, s)| s.owner)
            .or_else(|| self.arcade.as_ref().map(|l| l.start.owner))
            .or_else(|| self.transit.as_ref().map(|t| t.owner))
            .or_else(|| {
                self.join_ask
                    .as_ref()
                    .filter(|a| a.pending.is_some())
                    .map(|a| a.owner)
            });
        if self.robot_wait.is_empty() && self.world.robot_calls.is_empty() {
            return;
        }
        let mut waiting = BTreeMap::new();
        if let Some(owner) = owner {
            for call in &self.world.robot_calls {
                if let Some(p) = self.player_of(call.owner)
                    && matches!(call.entry, mv_world::robots::RobotEntry::Gov { .. })
                    && p != owner
                {
                    waiting.insert(p, owner);
                }
            }
        }
        for (&p, &other) in &waiting {
            if self.robot_wait.get(&p) != Some(&other) {
                self.send_player(p, &ServerMsg::RobotQueued(Some(other)));
            }
        }
        for p in self.robot_wait.keys().filter(|p| !waiting.contains_key(*p)) {
            self.send_player(*p, &ServerMsg::RobotQueued(None));
        }
        self.robot_wait = waiting;
    }

    fn arcade_join(&self) -> mv_proto::JoinMode {
        self.transit.as_ref().map_or_else(
            || self.battle_pvp().join(mv_proto::Activity::Arcade),
            |t| t.join,
        )
    }

    fn start_arcade(&mut self, mut call: mv_world::arcade::ArcadeCall) {
        self.world.arcade_recheck(&mut call);
        // Как и при запуске боя, без хозяина заявку снимаем до приглашения напарникам.
        if self.transit.is_none()
            && let Some(p) = self.player_of(call.owner)
            && (!self.online().contains(&p) || !self.alive(p) || self.unattended(p))
        {
            info!("бой аркады: игрок {p} не может участвовать — заявка снята");
            self.world.arcade_skip(&call);
            return;
        }
        let id = self.next_battle;
        let built = match (&self.arcade_data, self.player_of(call.owner), &self.transit) {
            (Some(d), Some(owner), Some(t)) => arcade::describe_at(
                &self.world,
                d,
                &call,
                (id, owner),
                (self.tick_ms, self.hash_every),
                &t.map,
                t.at,
            ),
            (Some(d), Some(owner), None) => arcade::describe(
                &self.world,
                d,
                &call,
                id,
                owner,
                self.tick_ms,
                self.hash_every,
            ),
            _ => None,
        };
        let Some((mut start, map)) = built else {
            warn!(
                "бой аркады: заявка корабля {} снята — нет данных игры, игрока или карты арены",
                call.owner
            );
            if self.transit.is_none() {
                self.world.arcade_skip(&call);
            }
            return;
        };
        self.world.arcade_entered(&call);
        // Бой собран — событие 55 игроку.
        let available: Vec<_> = self
            .here()
            .into_iter()
            .filter(|&p| {
                !self.arcade_waits(p)
                    && self.world.players.get(&p).is_some_and(|pl| {
                        !self.world.robot_calls.iter().any(|c| c.owner == pl.ship)
                    })
            })
            .collect();
        let owner = start.owner;
        match self.join_now(mv_proto::Activity::Arcade, owner, &available) {
            Some(others) => {
                arcade::add_partners(&self.world, &mut start, &others);
                self.launch_arcade(call, start, map);
            }
            None => {
                let asked: Vec<PlayerId> =
                    available.iter().copied().filter(|&p| p != owner).collect();
                if asked.is_empty() {
                    self.launch_arcade(call, start, map);
                } else {
                    self.open_ask(
                        mv_proto::Activity::Arcade,
                        owner,
                        asked,
                        Some(Pending::Arcade(call, Box::new(start), map)),
                    );
                }
            }
        }
    }

    /// Бой аркады начинается: описание всем в сети, такты.
    fn launch_arcade(
        &mut self,
        call: mv_world::arcade::ArcadeCall,
        mut start: mv_proto::ArcadeStart,
        map: mv_arcade::map::Map,
    ) {
        let id = start.battle;
        // Хозяин ушёл или погиб в сутках мира до начала (ждали ответов или суток) — бой снят, как планетарный
        // ([`Self::launch_robot`]).
        if !self.online().contains(&start.owner) || !self.alive(start.owner) {
            warn!(
                "бой аркады {id}: игрок {} ушёл или погиб до начала — заявка снята",
                start.owner
            );
            self.world.arcade_skip(&call);
            if self.transit.take().is_some() {
                self.next_tick = None;
                for p in self.online() {
                    self.send_player(p, &ServerMsg::TransitMap(None));
                }
            }
            return;
        }
        // Все против всех — только с партнёрами.
        start.versus = self.battle_pvp().arcade && !start.partners.is_empty();
        if let Some(t) = &self.transit {
            t.arm(&mut start);
            for p in self.online() {
                self.send_player(p, &ServerMsg::TransitMap(None));
            }
        }
        arcade::start_events(&mut self.world, &mut start);
        self.next_battle += 1;
        info!(
            "бой аркады {id}: игрок {}, арена {}, противников {}",
            start.owner,
            start.map,
            start.foes.len()
        );
        let msg = ServerMsg::ArcadeStart(Box::new(start.clone()));
        let mut live = arcade::Live::new(call, start, map);
        live.enter(&self.world);
        // Отошедшие ещё до начала: набор меняется редко, и бой узнал бы о них поздно.
        live.away.clone_from(&self.away);
        if self.arcade_join() == mv_proto::JoinMode::All {
            live.watch = self.here();
            live.watch.retain(|p| !self.alive(*p));
        }
        for p in self.arcade_viewers(&live) {
            if live.fights(&p) && !live.away.contains(&p) {
                live.loading.insert(p);
            }
            self.send_player(p, &msg);
        }
        // Режимы партии «бог» и «патроны» — с первого такта.
        let (god, ammo) = self.world.arcade_modes();
        if god || ammo {
            let c = mv_proto::ArcadeCheat {
                boom: false,
                god,
                ammo,
            };
            live.cheat(live.start.owner, c);
        }
        self.arcade = Some(live);
        self.next_tick = Some(Instant::now() + Duration::from_millis(u64::from(self.tick_ms)));
    }

    /// Кто в сети видит бой: участники и смотрящие погибшие — набор на весь бой. Погибший в мире
    /// участник из него уже вышел.
    fn arcade_viewers(&self, live: &arcade::Live) -> Vec<PlayerId> {
        let mut v = self.online();
        v.retain(|p| live.fights(p) || live.watch.contains(p));
        v
    }

    /// После суток: участник боя аркады, чей корабль за них погиб в мире, бой не доигрывает. Погиб хозяин — бой кончается ближайшим тактом поражением, а ждущий ответов снимается; погиб напарник —
    /// выходит он один. Карту перелёта погибшего хозяина закрывает её такт.
    fn arcade_fallen(&mut self) {
        let waits = self.join_ask.as_ref().is_some_and(|a| {
            matches!(a.pending, Some(Pending::Arcade(..))) && !self.alive(a.owner)
        });
        if waits {
            self.launch_pending();
        }
        let fallen: Vec<PlayerId> = (self.arcade.iter())
            .flat_map(|l| l.start.participants.iter().filter(|p| l.fights(p)))
            .copied()
            .filter(|p| !self.alive(*p))
            .collect();
        for p in fallen {
            info!("бой аркады: корабль игрока {p} погиб в мире — он выходит из боя");
            let Some(live) = self.arcade.as_mut() else {
                return;
            };
            live.fall(p);
            let owner = live.start.owner == p;
            let mut end = live.result().1;
            (end.win, end.alive) = (false, false);
            // Открытый экран корабля держал бы такт.
            let open: Vec<PlayerId> = (live.ship_open.iter().copied())
                .filter(|q| owner || *q == p)
                .collect();
            for q in open {
                self.arcade_ship_close(q);
            }
            if !owner {
                self.send_player(p, &ServerMsg::ArcadeEnd(end));
            }
        }
    }

    /// Экран корабля участника `p` в бою аркады закрыт: обычные правила снаряжения, орудия — заново по
    /// снаряжению мира вводом владельца к следующему такту.
    fn arcade_ship_close(&mut self, p: PlayerId) {
        let Some(ship) = self.world.players.get(&p).map(|x| x.ship) else {
            return;
        };
        let Some(live) = self.arcade.as_mut().filter(|l| l.ship_open.contains(&p)) else {
            return;
        };
        live.ship_open.remove(&p);
        // Выброшенное — на арену, у всех копий боя перед одним и тем же тактом.
        let mut drops = Vec::new();
        for item in self.world.arcade_thrown(ship) {
            drops.push(ServerMsg::ArcadeDrop {
                battle: live.start.battle,
                tick: live.step,
                player: p,
                item: Box::new(views::thrown_info(&self.world, &item)),
            });
            info!("бой аркады: игрок {p} выбросил {} ({})", item.id, item.kind);
            live.throw_out(p, item);
        }
        let wrecked = live.screen_closed(&mut self.world, p);
        self.world.arcade_ship_screen(ship, None);
        info!(
            "бой аркады: экран корабля закрыт у игрока {p} на такте {}",
            live.step
        );
        let to = (self.arcade.as_ref()).map_or_else(Vec::new, |l| self.arcade_viewers(l));
        for m in &drops {
            for &p in &to {
                self.send_player(p, m);
            }
        }
        self.arcade_rearm(p, ship);
        if wrecked && let Some(live) = self.arcade.as_mut() {
            info!("бой аркады: корпус игрока {p} разбит на экране корабля");
            live.wreck(p);
        }
    }

    /// Орудия, свободное место и захват участника `p` — бою по кораблю мира, вводом к следующему такту.
    fn arcade_rearm(&mut self, p: PlayerId, ship: mv_world::ShipId) {
        let Some(live) = self.arcade.as_mut() else {
            return;
        };
        let g = self.world.arcade_ship(ship).unwrap_or_default();
        let hold = self.world.arcade_hold(ship);
        live.rearm(
            p,
            mv_proto::ArcadeArms {
                hold: Some([hold.free, hold.hook]),
                second: g.second,
                ..mv_proto::ArcadeArms::of(&g.weapons).at(&g.places)
            },
        );
    }

    /// Срок следующего такта боя или карты перелёта: от срока прошлого, а не от «сейчас» — опоздавший такт догоняется, и
    /// в среднем их ровно 50 в секунду; отставание больше 200 мс отбрасывается.
    fn arcade_after_tick(&mut self) {
        let dt = Duration::from_millis(u64::from(self.tick_ms));
        self.next_tick = Some(next_due(self.next_tick, Instant::now(), dt));
    }

    /// Такт боя: вводы участников, шаг, рассылка; конец — итог в мир, следующий бой или сутки.
    fn arcade_tick(&mut self) {
        if self.arcade.is_none() && self.transit.is_some() {
            self.transit_tick();
            return;
        }
        // Экран корабля участника или вопрос о выходе: бой ждёт; участник вышел из сети —
        // экран и вопрос закрыты.
        if self.arcade.as_mut().is_some_and(|l| {
            l.waiting_for_load(Instant::now()) || !l.ship_open.is_empty() || l.asked()
        }) {
            self.next_tick = Some(Instant::now() + Duration::from_millis(100));
            return;
        }
        if let Some((open, mut asker)) = self
            .arcade
            .as_ref()
            .filter(|l| l.keller_waiting() && l.fights(&l.start.owner))
            .map(|l| (l.keller_talk_open, l.keller_asker))
        {
            if !open {
                if let Some(l) = self.arcade.as_mut() {
                    if let Some((foe, result)) = l.keller_reward() {
                        self.world.keller_arcade_reward(&l.call, &result, foe);
                    }
                    l.keller_talk_open = true;
                }
                asker = self.keller_ask();
            }
            // Кто решал, отключился или отошёл: его окно закрываем без ответа, а решает следующий — награда хозяина при нём.
            let gone =
                |l: &arcade::Live| l.disconnected.contains(&asker) || l.away.contains(&asker);
            if self.world.ship_talking(asker) && self.arcade.as_ref().is_some_and(gone) {
                let _ = self
                    .world
                    .apply(asker, &mv_world::cmd::Command::ShipTalkClose);
                if (self.arcade.as_ref()).is_some_and(|l| l.keller_heir(&self.world).is_some()) {
                    asker = self.keller_ask();
                }
            }
            if self.world.ship_talking(asker) {
                self.next_tick = Some(Instant::now() + Duration::from_millis(100));
                return;
            }
            let (kill, leave) = self.world.keller_arcade_answer();
            info!("бой аркады: разговор Келлера кончился — добить {kill}, уходит {leave}");
            if let Some(l) = self.arcade.as_mut() {
                l.keller_resume(&self.world, kill, leave);
            }
        }
        let Some(live) = self.arcade.as_mut() else {
            self.next_tick = None;
            return;
        };
        let (tick, inputs, hash) = live.tick();
        live.collect(&mut self.world);
        // Перенос гнезда между группами огня сразу остаётся в самом орудии.
        for (p, _) in inputs.iter().filter(|(_, i)| i.swap_group.is_some()) {
            if let (Some(second), Some(v)) = (live.groups(*p), self.world.players.get(p)) {
                let ship = v.ship;
                self.world.arcade_groups(ship, second);
            }
        }
        let battle = live.start.battle;
        let over = live.over();
        // Игра считает предпросмотр наград каждый кадр; здесь — раз в 10 тактов, шлётся только новое.
        let previews = if tick.is_multiple_of(10) && !over {
            live.loot_preview(&self.world)
        } else {
            Vec::new()
        };
        // Келлер добит: корабль Келлера в мире уничтожается в этом такте, не в конце боя.
        if live.keller_killed_now() {
            let owner = live.call.owner;
            if self.world.keller_arcade_killed(owner) {
                info!(
                    "бой аркады {battle}: Келлер добит на такте {tick} — корабль Келлера уничтожен"
                );
            }
        }
        let msg = ServerMsg::ArcadeTick {
            battle,
            tick,
            inputs,
            hash,
        };
        let won = live
            .leader()
            .filter(|&l| live.won() && !over && live.leader_told != Some(l));
        let mut rewards = (None, Vec::new());
        // Враги разбиты: счёт и награды — сразу, бой идёт до выхода.
        if let Some(mut r) = live.loot() {
            let to = if live.start.versus {
                live.winner()
            } else {
                Some(live.start.owner)
            };
            r.winner = to.and_then(|p| self.world.players.get(&p).map(|v| v.ship));
            if let Some(t) = &self.transit {
                let n = &t.map.nodes[t.at];
                r.hyper_danger = Some(n.danger + n.approach);
            }
            rewards = (to, self.world.arcade_win(&live.call, &r));
            info!(
                "бой аркады {battle}: победа на такте {tick}, награды {:?}",
                rewards.1
            );
        }
        if let Some(leader) = won {
            live.leader_told = won;
            info!("бой аркады {battle}: заканчивает игрок {leader}");
        }
        // Награды заняли место в трюме, а кучи можно подбирать и после победы. Орудия прежние: их перезарядка идёт.
        if let Some((p, ship)) =
            (rewards.0).and_then(|p| Some((p, self.world.players.get(&p)?.ship)))
        {
            let hold = self.world.arcade_hold(ship);
            live.rearm(p, mv_proto::ArcadeArms::only_hold([hold.free, hold.hook]));
        }
        for (p, icons) in previews {
            self.send_player(p, &ServerMsg::ArcadeLoot { battle, icons });
        }
        let viewers = (self.arcade.as_ref()).map_or_else(Vec::new, |l| self.arcade_viewers(l));
        if let Some(buf) = packed(&msg).map(Arc::new) {
            for c in self
                .conns
                .values()
                .filter(|c| c.player.is_some_and(|p| viewers.contains(&p)))
            {
                c.tx.send_shared(Arc::clone(&buf));
            }
        }
        for p in viewers {
            if let Some(leader) = won {
                let rewards = if rewards.0 == Some(p) {
                    rewards.1.clone()
                } else {
                    Vec::new()
                };
                self.send_player(
                    p,
                    &ServerMsg::ArcadeWon {
                        battle,
                        leader,
                        rewards,
                    },
                );
            }
        }
        if !over {
            self.arcade_after_tick();
            return;
        }
        let mut live = self.arcade.take().expect("бой");
        self.next_tick = None;
        let owner_fell = !live.fights(&live.start.owner);
        let (mut r, end) = live.result();
        if end.alive {
            r.hull_hp = live.world_hp(&self.world, live.start.owner, r.hull_hp);
        }
        // Все против всех: награды — победителю.
        if live.start.versus {
            r.winner = live
                .winner()
                .and_then(|p| self.world.players.get(&p).map(|v| v.ship));
        }
        self.world.arcade_ship_screen(live.call.owner, None);
        if let Some(t) = &mut self.transit {
            for &i in live.heaps_gone().iter().rev() {
                t.map.nodes[t.at].minerals.remove(i);
            }
            let n = &t.map.nodes[t.at];
            r.hyper_danger = Some(n.danger + n.approach);
            if r.alive {
                t.keep(&live);
                t.resume(&r.killed_foes);
            } else {
                self.transit = None;
            }
        }
        if owner_fell && self.alive(live.start.owner) {
            // Погиб в мире и уже нажал «Далее»: его корабль — не из этого боя.
            self.world.arcade_skip(&live.call);
        } else if self.transit.is_some() {
            self.world.arcade_node_result(&live.call, &r);
        } else {
            self.world.arcade_result(&live.call, &r);
        }
        info!(
            "бой аркады {battle} кончился: победа {}, жив {}, корпус {}, тактов {}",
            end.win, end.alive, end.hull_hp, end.ticks
        );
        for p in (live.start.participants.iter().skip(1))
            .filter(|p| live.fights(p))
            .copied()
            .collect::<Vec<_>>()
        {
            if let Some(ship) = self.world.players.get(&p).map(|pl| pl.ship) {
                // Сбитый в бою «все против всех» не гибнет.
                let hp = match live.player_hp(p) {
                    hp if hp > 0 => live.world_hp(&self.world, p, hp),
                    hp if live.start.versus => hp.max(1),
                    hp => hp,
                };
                self.world.arcade_partner_result(ship, hp);
            }
        }
        if live.start.versus {
            let who = live
                .winner()
                .and_then(|p| self.world.players.get(&p))
                .map(|v| v.name.clone());
            self.system_line(match who {
                Some(n) => format!("Бой в чёрной дыре (все против всех): победил {n}."),
                None => "Бой в чёрной дыре (все против всех): победителя нет.".to_string(),
            });
        }
        if let Some(probe) = &self.hooks.after_arcade {
            probe(battle, &self.world);
        }
        let viewers = self.arcade_viewers(&live);
        let owner = owner_fell.then_some(live.start.owner);
        for p in self.online() {
            if viewers.contains(&p) || owner == Some(p) {
                let own = if live.start.participants.contains(&p) {
                    live.end_for(p, &end)
                } else {
                    end.clone()
                };
                self.send_player(p, &ServerMsg::ArcadeEnd(own));
                self.send_hail(p);
            }
            if let Some(me) = views::me_view(&self.world, p) {
                self.send_me(p, me);
            }
        }
        self.show_transit();
        let waiting: Vec<_> = self
            .conns
            .iter_mut()
            .filter_map(|(&id, c)| c.after_arcade.take().map(|hello| (id, *hello)))
            .collect();
        for (id, hello) in waiting {
            self.on_event(Event::Msg(id, hello));
        }
        self.start_requests();
        if !self.battle_on() {
            self.check_ready();
            self.broadcast_waiting();
        }
    }

    fn quick_save(
        &mut self,
        player: PlayerId,
        slots: u8,
        view: Option<mv_proto::SaveView>,
    ) -> Result<String, String> {
        if let Some(e) = self.save_ban() {
            return Err(e.into());
        }
        let name = mv_proto::quick_name(1);
        let done = self.save(player, &name, Some(&name), SaveKind::Quick(slots), view);
        if done.is_err() {
            self.save_fails.push(player, SaveFail::Quick);
        }
        done
    }

    /// Просьба прежнего мира не исполняется, но ответа клиент ждёт: молчание запирало у него сохранение, поиск и отчёт об
    /// ошибке.
    fn refuse_old(&self, id: ConnId, m: &ClientMsg) {
        let why = || Some("партия вернулась к последнему сохранению".to_string());
        let answer = match m {
            ClientMsg::Command(_) | ClientMsg::Readiness { .. } => ServerMsg::CommandResult {
                ok: false,
                reason: Some("Партия восстановлена.".into()),
                reject: Some(mv_proto::RejectCode::TurnPassed),
            },
            ClientMsg::Save { .. }
            | ClientMsg::SaveWithView { .. }
            | ClientMsg::QuickSave { .. }
            | ClientMsg::QuickSaveWithView { .. } => ServerMsg::Saved {
                file: String::new(),
                error: why(),
            },
            ClientMsg::BugSave => ServerMsg::BugSave {
                gz: vec![],
                error: why(),
            },
            ClientMsg::Search(_) => ServerMsg::SearchResult {
                outcome: mv_proto::SEARCH_NOTHING,
                entries: vec![],
            },
            _ => return,
        };
        self.send(id, &answer);
    }

    /// Подключение с самой машины сервера: его папка сохранений и есть папка сервера.
    fn at_home(&self, id: ConnId) -> bool {
        (self.conns.get(&id).and_then(|c| c.addr)).is_none_or(|a| a.ip().is_loopback())
    }

    /// Почему сохранять по просьбе игрока сейчас нельзя: «железная воля», модальное окно, гибель с откатом (загрузка вернула бы на тот же экран гибели), нет папки.
    fn save_ban(&self) -> Option<&'static str> {
        if fallen(&self.world) {
            Some("игрок погиб: до его «Далее» сохранять партию нельзя")
        } else if self.world.ai.iron_will {
            Some("железная воля: сохранять партию нельзя")
        } else if self.world.modal_waiting() {
            Some(MODAL_NO_SAVE)
        } else if self.save_dir.is_none() {
            Some("у сервера нет папки сохранений")
        } else {
            None
        }
    }

    fn save(
        &mut self,
        player: PlayerId,
        name: &str,
        replace: Option<&str>,
        kind: SaveKind,
        view: Option<mv_proto::SaveView>,
    ) -> Result<String, String> {
        self.finish_turn_save();
        // Бой ещё числится идущим только у закрываемой комнаты ([`Self::hub_close`]).
        self.tell_battles();
        // Ожидание окна в сейв не пишется (`mv_world::modal`).
        if kind != SaveKind::Auto
            && let Some(e) = self.save_ban()
        {
            return Err(e.into());
        }
        let dir = self
            .save_dir
            .as_ref()
            .ok_or("у сервера нет папки сохранений")?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        // Удалять после замены можно лишь выбранное имя, а не похожий на него постоянный слот.
        let old = replace.and_then(|r| clean_save_name(r).filter(|s| s == r));
        let base = clean_save_name(name).unwrap_or_else(|| "Сохранение".into());
        // write_shared сначала пишет временный файл. Старое имя убираем лишь после успешной записи.
        let same = |stem: &str| {
            old.as_deref().is_some_and(|r| {
                if cfg!(windows) {
                    r.to_lowercase() == stem.to_lowercase()
                } else {
                    r == stem
                }
            })
        };
        // Описание (имя записи) — введённое целиком, номер дописывается к нему же.
        let (stem, title) = if kind == SaveKind::Manual {
            let title = match name.trim() {
                "" => base.clone(),
                t => t.to_string(),
            };
            let rows: std::collections::BTreeSet<String> = std::fs::read_dir(dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?
                .filter_map(|e| Some(e.ok()?.path()))
                .filter(|p| {
                    p.extension().is_some_and(|x| {
                        x.eq_ignore_ascii_case(savegame::EXT) || x.eq_ignore_ascii_case("sav")
                    })
                })
                .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
                .filter(|s| !same(s))
                .collect();
            let root = match split_number(&base).0 {
                "" => base.as_str(),
                b => b,
            };
            // Комната хаба не видит папки игрока: выбранной им строки здесь ещё нет — её имя, с номером, остаётся.
            let chosen = self.hub.is_some()
                && !base.eq_ignore_ascii_case(AUTOSAVE)
                && !base.eq_ignore_ascii_case(TURNSAVE)
                && same(&base)
                && !dir.join(format!("{base}.{}", savegame::EXT)).exists();
            match save_number(&base, rows.iter().map(String::as_str)) {
                _ if chosen => (base.clone(), title),
                Some(n) => (format!("{root} ({n})"), format!("{title} ({n})")),
                None => (root.to_string(), title),
            }
        } else {
            (base.clone(), base)
        };
        // Автосейв с этим именем ещё пишется фоном: два потока писали бы один временный файл.
        if stem.eq_ignore_ascii_case(AUTOSAVE)
            && self.save_busy.load(std::sync::atomic::Ordering::Acquire)
        {
            return Err("прошлое сохранение ещё пишется".into());
        }
        let path = dir.join(format!("{stem}.{}", savegame::EXT));
        // Во время тюремного квеста — мир до ареста.
        let place = self.world.save_place(player);
        let battles = self.world.autosave.battles.clone();
        let w = self.world.save_world();
        // Шапка — хост партии (первый игрок), кто бы ни сохранял: по её пилоту «Загрузить» главного меню даёт хосту
        // его рейнджера, вошедшие возвращаются к своим по имени.
        let head = savegame::header(w, &title, place);
        // Ветка отката и экспорт используют один снимок. Запись .mvsave
        // идёт одновременно с его созданием. Успех сообщаем после rename.
        let history = &self.film_hist;
        let slots = match kind {
            SaveKind::Quick(n) => n,
            _ => 0,
        };
        let write = |world: &mv_world::World| {
            savegame::write_shared_with(world, &head, history, &path, slots)
        };
        let camera = view.and_then(|v| save_camera(w, player, v));
        let (result, snapshot) = if camera.is_some() || !battles.is_empty() {
            // Только копия для записи, экспорта и отката. В текущей партии
            // камера других соединений и состояние мира не меняются.
            let mut copy = w.clone();
            if camera.is_some() {
                copy.saved_camera = camera;
            }
            copy.battles_back(&battles);
            (write(&copy), Arc::new(copy))
        } else {
            rayon::join(|| write(w), || Arc::new(w.clone()))
        };
        result.map_err(|e| format!("{e:#}"))?;
        if !same(&stem)
            && let Some(r) = old
        {
            let previous = dir.join(format!("{r}.{}", savegame::EXT));
            match std::fs::remove_file(&previous) {
                Ok(()) => {
                    let _ = std::fs::remove_file(previous.with_extension("sav"));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => warn!(
                    "новый файл сохранён, прежний остался {}: {e}",
                    previous.display()
                ),
            }
        }
        if self.hub.is_none()
            && let Some(shots) = self.vanilla_shots.clone()
            && let Some(ship) = w.players.get(&player).map(|p| p.ship)
        {
            let (w, path) = (Arc::clone(&snapshot), path.clone());
            std::thread::spawn(move || turn_save::export(&w, ship, &title, &path, &shots));
        }
        if self.hub.is_some() && kind == SaveKind::Manual {
            turn_save::prune_room(dir);
        }
        // Точка отката варианта 1; при «железной воле» — начало партии.
        if !snapshot.ai.iron_will {
            let mark = self.world.autosave.next_mark();
            self.set_rollback(snapshot, mark);
        }
        // Запасная копия — автосейв или сохранение хода: чьё-то быстрое или ручное сохранение её не заменяет.
        if kind == SaveKind::Auto {
            self.saved_at = Some((Instant::now(), self.world.day));
        }
        info!("партия сохранена: {} (игрок {player})", path.display());
        // Быстрое — только нажавшему: у напарника оно встало бы на место его собственного. Так же и ручное в
        // строку быстрого.
        let to = match kind {
            SaveKind::Quick(_) => self.save_target(player),
            SaveKind::Manual if fixed_save_alias(&stem) => self.save_target(player),
            _ => self.save_targets(),
        };
        turn_save::send_file(&path, &stem, &to)
            .map_err(|e| format!("не удалось прочитать копию для отправки: {e}"))?;
        Ok(stem)
    }

    /// Копия мира перед действием игрока (`mv_world::autosave`: взлёт, квест, арест…) — в файл автосейва. Прошлый
    /// автосейв ещё пишется — копия ждёт его конца. Взлёты — не чаще раза в сутки: в большой
    /// партии они идут подряд.
    fn flush_autosave(&mut self) {
        if self.world.autosave.ready.is_none()
            || self.save_busy.load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        let Some(a) = self.world.autosave.ready.take() else {
            return;
        };
        if fallen(&a.world) {
            info!("автосейв пропущен: игрок на экране гибели");
            return;
        }
        let day = a.world.day;
        match self.save_bg(a.player, AUTOSAVE, a.world, a.mark) {
            Ok(file) => {
                if a.takeoff {
                    self.world.autosave.takeoff_day = Some(day);
                }
                info!("автосейв: действие игрока {}", a.player);
                // Клиент пишет превью автосейва (протокол 110).
                self.send_player(a.player, &ServerMsg::Saved { file, error: None });
            }
            Err(e) => {
                warn!("автосейв: {e}");
                self.save_fails.push(a.player, SaveFail::Auto);
            }
        }
    }

    fn flush_save_fails(&mut self) {
        for (p, what) in self.save_fails.take() {
            self.push_failed(what);
            self.world.save_failed(p, what);
            if let Some(me) = views::me_view(&self.world, p) {
                self.send_me(p, me);
            }
        }
    }

    fn save_bg(
        &mut self,
        player: PlayerId,
        name: &str,
        snapshot: Arc<World>,
        mark: u64,
    ) -> Result<String, String> {
        use std::sync::atomic::Ordering;
        if self.save_busy.load(Ordering::Acquire) {
            return Err("прошлое сохранение ещё пишется".into());
        }
        let dir = self
            .save_dir
            .clone()
            .ok_or("у сервера нет папки сохранений")?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let stem = name.to_string();
        let path = dir.join(format!("{stem}.{}", savegame::EXT));
        let place = snapshot.save_place(player);
        let title = if place.is_empty() {
            stem.clone()
        } else {
            place.clone()
        };
        let head = savegame::header(&snapshot, &stem, place);
        // Копия могла ждать записи, пока считались сутки: их плёнок в её мире ещё не было. Номер
        // суток с тех пор прежний — лишних плёнок нет, а с номером самого мира — плёнки стазиса.
        let mut history = self.film_hist.clone();
        let same_day = self.world.day == snapshot.day;
        for h in history.values_mut() {
            let past = |day| same_day || film_of_past(&snapshot, day);
            if h.iter().any(|r| !past(r.film.day)) {
                Arc::make_mut(h).retain(|r| past(r.film.day));
            }
        }
        self.saved_at = Some((Instant::now(), snapshot.day));
        let ship = snapshot.players.get(&player).map(|p| p.ship);
        let shots = self.vanilla_shots.clone().filter(|_| self.hub.is_none());
        // Хаб: сохранение — игрокам в их папку `Save`, но не чаще раза в 5 минут.
        let push = self.auto_targets(turn_save::AutoFile::Auto);
        // Точка отката: при «железной воле» — начало партии. Копия, ждавшая прошлую запись, может быть
        // старше сохранения хода — тогда точкой будет оно, как только запишется.
        if !snapshot.ai.iron_will {
            self.set_rollback(Arc::clone(&snapshot), mark);
        }
        self.save_busy.store(true, Ordering::Release);
        let fails = Arc::clone(&self.save_fails);
        let busy = SaveBusy(Arc::clone(&self.save_busy), Arc::clone(&fails));
        let name = stem.clone();
        let span = tracing::Span::current();
        std::thread::spawn(move || {
            let _room = span.entered();
            let _busy = busy;
            let t = std::time::Instant::now();
            match savegame::write_shared(&snapshot, &head, &history, &path) {
                Ok(()) => info!(
                    "партия сохранена фоном: {} (игрок {player}; запись {:.0} мс)",
                    path.display(),
                    t.elapsed().as_secs_f64() * 1000.0
                ),
                Err(e) => {
                    warn!("сохранение фоном {}: {e:#}", path.display());
                    fails.push(player, SaveFail::Auto);
                    return;
                }
            }
            if let (Some(shots), Some(ship)) = (shots, ship) {
                let out = path.with_extension("sav");
                match crate::vanilla::export_bytes(&snapshot, ship, &title, &shots)
                    .and_then(|b| savegame::write_bytes(&out, &b))
                {
                    Ok(()) => info!("копия в формате ванили: {}", out.display()),
                    Err(e) => warn!("копия в формате ванили {}: {e:#}", out.display()),
                }
            }
            push.send(&path, &name);
        });
        Ok(stem)
    }

    /// Сохранение для отчёта об ошибке: как [`Self::save`], но в память и сжатое gzip — только просившему;
    /// железная воля не мешает (сохранение не для игры, а для разбора).
    fn bug_save(&mut self, player: PlayerId) -> Result<Vec<u8>, String> {
        if self.world.modal_waiting() {
            return Err(MODAL_NO_SAVE.into());
        }
        let place = self.world.save_place(player);
        let w = self.world.save_world();
        let head = savegame::header(w, "Отчёт об ошибке", place);
        let raw =
            savegame::to_bytes_shared(w, &head, &self.film_hist).map_err(|e| format!("{e:#}"))?;
        Ok(hub::gzip(&raw))
    }

    /// Конец пустой комнаты хаба: автосейв в папке комнаты.
    ///
    /// При остановке сервера — и у партии вне хаба: `--continue` начнёт с этого автосейва. `false` — записать не вышло,
    /// партия прежняя.
    fn hub_close(&mut self, why: &str) -> bool {
        let first = self.world.players.keys().next().copied();
        let Some(p) = first.filter(|_| self.save_dir.is_some()) else {
            return true;
        };
        // Оконченная партия прежний автосейв не затирает: из него ещё можно сыграть другой финал.
        if self.game_over() {
            info!("{why} — партия окончена, автосейв прежний, закрытие");
            return true;
        }
        let mut was = None;
        // Погибший ждёт отката — в файл идёт мир, к которому партия вернулась бы.
        if fallen(&self.world)
            && let Some(w) = self.rollback.clone()
        {
            was = Some((
                std::mem::replace(&mut self.world, (*w).clone()),
                self.film_hist.clone(),
            ));
            for history in self.film_hist.values_mut() {
                Arc::make_mut(history).retain(|r| film_of_past(&self.world, r.film.day));
            }
            self.world.chat = lounge::to_text(&self.chat_log);
        } else if let Some(days) = self.quest_left.take()
            && let Some(r) = self.world.tq_run.as_mut()
        {
            // Комната закрылась посреди дней квеста: остаток — в файл.
            r.days = days;
        }
        match self.save(p, AUTOSAVE, Some(AUTOSAVE), SaveKind::Auto, None) {
            Ok(_) => {
                info!("{why} — автосейв, закрытие");
                true
            }
            Err(e) => {
                warn!("{why} — автосейв: {e}");
                if let Some((world, history)) = was {
                    self.world = world;
                    self.film_hist = history;
                }
                false
            }
        }
    }

    /// Автосейв закрываемой комнаты не записался: закрыть её позже и попробовать снова. `false` —
    /// ждать больше незачем: попытки кончились или ту же партию уже загрузили заново.
    fn close_later(&mut self) -> bool {
        let tries = self.close_again.map_or(1, |(_, n)| n + 1);
        if self.shut || tries >= CLOSE_TRIES {
            tracing::error!("комната закрывается без автосейва: записать его не вышло ({tries})");
            return false;
        }
        self.close_again = Some((Instant::now() + CLOSE_AGAIN, tries));
        true
    }

    /// Сервер останавливается: ни боёв, ни суток больше не начинать, идущие бои кончить, мир записать.
    async fn stop_now(&mut self) {
        self.stopping = Some(Instant::now());
        self.deadline = None;
        self.auto_at = None;
        self.stop_battles();
        self.stop_save().await;
    }

    /// Остановка сервера посреди боя: заявки идущего боя в мире уже нет, и сохранённый как есть он
    /// терял её навсегда. Бой кончается, как при уходе его игроков: у планетарного — без исхода (заказ скрипта после
    /// загрузки спросит «начать снова»), у карты перелёта — выходом; выигранный бой аркады засчитан, у прерванного итога
    /// нет, а заказ скрипта ждёт в мире и начнётся заново.
    fn stop_battles(&mut self) {
        let waits = self.join_ask.as_mut().and_then(|a| a.pending.take());
        self.close_ask(false);
        if let Some(Pending::Robot(call, _)) = &waits {
            self.world.robot_skip(call);
        }
        if let Some(l) = self.arcade.as_mut() {
            let players = l.start.participants.clone();
            for &p in &players {
                l.disconnect(p);
            }
            for p in players {
                self.arcade_ship_close(p);
            }
            self.arcade_tick();
        }
        if let Some(l) = self.arcade.take() {
            info!("бой аркады {} прерван остановкой сервера", l.start.battle);
            self.world.arcade_ship_screen(l.call.owner, None);
        }
        if let Some(t) = self.transit.take() {
            self.world.arcade_ship_screen(t.call.owner, None);
        }
        self.world.ai.ab.player_mods.clear();
        self.next_tick = None;
        if let Some((_, s)) = &self.robot {
            if let Some(n) = s.net.as_ref().filter(|n| n.pvp) {
                self.robot_gone.extend(n.players.iter().copied());
                self.robot_pvp_check();
            } else {
                self.finish_robot(0, [0; 6]);
            }
        }
    }

    /// Автосейв при остановке сервера: прежний ещё пишется — после него. Не записался — ещё [`STOP_TRIES`] − 1 раза.
    async fn stop_save(&mut self) {
        use std::sync::atomic::Ordering;
        let until = Instant::now() + STOP_BUSY;
        while self.save_busy.load(Ordering::Acquire) && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        for left in (0..STOP_TRIES).rev() {
            if self.hub_close("сервер останавливается") {
                self.unsaved.store(false, Ordering::Release);
                return;
            }
            if left > 0 {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
        tracing::error!("сервер останавливается, а партию записать не вышло");
        self.unsaved.store(true, Ordering::Release);
    }

    /// Когда комната останавливающегося сервера кончается: игроки забрали сохранения и вышли, но не позже [`STOP`].
    fn stop_at(&mut self) -> Option<Instant> {
        let at = self.stopping?;
        if !self.online().is_empty() {
            self.stop_empty = None;
            return Some(at + STOP);
        }
        let empty = *self.stop_empty.get_or_insert_with(Instant::now);
        let mut end = empty + STOP_LINGER;
        if self.sending() {
            end = end.max(Instant::now() + TAIL_POLL);
        }
        Some(end.min(at + STOP))
    }

    /// Идёт ли ещё сохранение кому-то из вышедших: конец комнаты оборвал бы его на полуслове, а другого у игрока нет.
    fn sending(&mut self) -> bool {
        self.tails.retain(|(t, at)| t.live() && at.elapsed() < TAIL);
        !self.tails.is_empty()
    }

    /// Когда закрыть пустую комнату хаба: по сроку `idle_at` ([`Self::hub_tick`]), по просьбе хаба — сразу, но не раньше,
    /// чем дойдут сохранения вышедших.
    fn room_end(&mut self, idle_at: Option<Instant>) -> Option<Instant> {
        // Кто-то вошёл — просьба хаба отпала.
        self.shut &= self.hub_empty.is_some();
        // Кто-то вошёл — и повторы автосейва отпали.
        if self.hub_empty.is_none() && self.closing.is_none() {
            self.close_again = None;
        }
        let mut end = idle_at?;
        if self.shut {
            end = Instant::now();
        } else if let Some((at, _)) = self.close_again {
            end = end.max(at);
        }
        if self.sending() {
            end = end.max(Instant::now() + TAIL_POLL);
        }
        Some(end)
    }

    /// Комната хаба: сведения для списка комнат; когда опустела. Пустая — срок закрытия (`ServeOpts::hub`).
    fn hub_tick(&mut self) -> Option<Instant> {
        let h = self.hub.as_ref()?;
        let online = self.online();
        if let Ok(mut st) = h.status.lock() {
            st.title = self
                .world
                .players
                .values()
                .next()
                .map(|p| p.name.clone())
                .unwrap_or_default();
            st.players = online
                .iter()
                .filter_map(|p| self.world.players.get(p).map(|p| p.name.clone()))
                .collect();
            st.day = self.world.day;
            st.locked = !self.password.is_empty();
            st.password.clone_from(&self.password);
            st.opened |= !online.is_empty();
            st.rangers = self
                .world
                .players
                .values()
                .map(|p| {
                    let s = self.world.ships.get(&p.ship);
                    mv_proto::HubRanger {
                        name: p.name.clone(),
                        race: s.map_or(0, |s| s.race),
                        face: s.map_or(0, |s| s.ai.face),
                        online: online.contains(&p.id),
                    }
                })
                .collect();
            st.party = Some(mv_proto::HubParty {
                private_treasury: self.world.private_treasury,
                private_storage: self.world.private_storage,
                private_maps: self.world.private_maps,
                private_survey: self.world.private_survey,
                private_probes: self.world.private_probes,
                private_clan_side: self.world.private_clan_side,
                private_clan_story: self.world.private_clan_story,
                death_penalty: self.world.death_rule.penalty.number(),
                capsule_days: self.world.death_rule.capsule_days,
                death_capsule: self.world.death_rule.capsule,
                timer_ms: self.settings.turn_timer_ms,
                chat: self.chat_on,
                turn_save: self.turn_save,
                continuous: self.flow.on.then_some(self.flow.speed),
                battle_pvp: self.battle_pvp(),
                max_players: self.max_players,
            });
        }
        let idle_close = h.idle_close;
        let joining = self.joining_alive();
        if joining && online.is_empty() {
            // Из закрываемой партии все вышли, а кто-то как раз входит: она живёт дальше.
            (self.closing, self.close_warned) = (None, false);
        }
        if !online.is_empty() || joining {
            self.hub_empty = None;
            return self.close_forced().filter(|_| !joining);
        }
        let since = *self.hub_empty.get_or_insert_with(Instant::now);
        idle_close.map(|d| self.close_at(since, d))
    }

    /// Запись в историю полётов игрока: записей больше его `CountFilmSave` — уходит та, у
    /// которой день меньше (при равных — первая).
    fn hist_push(&mut self, p: PlayerId, rec: mv_proto::FilmRecord) {
        let days = self
            .conns
            .values()
            .find(|c| c.player == Some(p))
            .map_or(FILM_DAYS, |c| c.film_days);
        let h = Arc::make_mut(self.film_hist.entry(p).or_default());
        h.push(rec);
        while h.len() > days {
            let old = (0..h.len()).min_by_key(|&i| h[i].film.day).unwrap_or(0);
            h.remove(old);
        }
    }

    fn online(&self) -> Vec<PlayerId> {
        let mut v: Vec<PlayerId> = self.conns.values().filter_map(|c| c.player).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    fn send(&self, conn: ConnId, msg: &ServerMsg) {
        if let Some(c) = self.conns.get(&conn)
            && let Some(buf) = packed(msg)
        {
            c.tx.send(buf);
        }
    }

    fn send_player(&self, player: PlayerId, msg: &ServerMsg) {
        let Some(buf) = packed(msg) else { return };
        self.send_player_buf(player, buf);
    }

    /// Вид игрока: тексты сообщений, которые клиент уже получил, — номерами (протокол 190).
    fn send_me(&self, player: PlayerId, mut me: mv_proto::MeView) {
        slim(&self.texts_sent, player, &mut me);
        self.send_player(player, &ServerMsg::Me(Box::new(me)));
    }

    /// Готовый кадр игроку (все его подключения).
    fn send_player_buf(&self, player: PlayerId, buf: Vec<u8>) {
        send_encoded(&self.conns, player, buf);
    }

    /// Входящие (протокол 95): имена подключений экрана «Войти», по порядку подключений.
    fn joining(&self) -> Vec<String> {
        let mut v: Vec<(ConnId, String)> = self
            .conns
            .iter()
            .filter_map(|(id, c)| Some((*id, c.joining.clone()?)))
            .collect();
        v.sort_by_key(|(id, _)| *id);
        v.into_iter().map(|(_, n)| n).collect()
    }

    fn mirror(&self) {
        if let Some(m) = &self.hooks.mirror
            && !self.battle_on()
            && let Ok(mut g) = m.lock()
        {
            *g = Some(self.world.clone());
        }
    }

    /// «Ждут» всем — не сразу, а в конце пачки событий цикла ([`Party::flush_waiting`]): состояние на момент
    /// рассылки, одно сообщение вместо одного на каждое «готов». Прочие сообщения той же пачки
    /// (итог суток, вход) уходят раньше; после суток «ждут» и так рассылается заново.
    fn broadcast_waiting(&self) {
        self.waiting_due.request();
    }

    /// Экран квеста всем в сети; кто в квесте — в `voters`.
    fn send_quest(&self, q: &mv_proto::QuestScreen) {
        let mut q = q.clone();
        q.voters = self.quest_voters.clone().unwrap_or_default();
        // Севшие в своём тюремном квесте: экран общего им не шлём.
        let Some(buf) = packed(&ServerMsg::Quest(Box::new(q))) else {
            return;
        };
        let buf = Arc::new(buf);
        for c in self
            .conns
            .values()
            .filter(|c| c.player.is_some_and(|p| !self.world.in_prison_quest(p)))
        {
            c.tx.send_shared(Arc::clone(&buf));
        }
    }

    /// Тюремные квесты: начатые и начатые заново — экран севшему; пропавшие без исхода (залог) — закрытие,
    /// экран правительства «после тюрьмы» и `Me`.
    fn sync_prisons(&mut self) {
        for p in self.world.take_prison_new() {
            info!("тюремный квест игрока {p}: экран ему одному");
            self.prison_step(p);
        }
        let now: std::collections::BTreeSet<PlayerId> =
            self.world.prison_runs.keys().copied().collect();
        let gone: Vec<PlayerId> = self.prisons.difference(&now).copied().collect();
        let changed = self.prisons != now;
        self.prisons = now;
        if changed {
            self.refresh_governments(None);
        }
        for p in gone {
            self.prison_closed(p);
        }
    }

    /// Шаг тюремного квеста севшего `p`: голос — его один, дни квеста мир не двигают; экран — ему.
    fn send_prison_screen(&mut self, player: PlayerId, mut q: mv_proto::QuestScreen) {
        if let Some(days) = self.world.prison_sentence(player) {
            q.params.insert(0, format!("Осталось сидеть: {days} сут."));
        }
        q.voters = vec![player];
        self.send_player(player, &ServerMsg::Quest(Box::new(q)));
    }

    fn prison_step(&mut self, p: PlayerId) {
        let treasury = self.world.treasury;
        self.world.prison_death_fine = self.battle_pvp().prison_fine;
        let screen = self
            .world
            .with_prison(p, |w| {
                loop {
                    while w.tq_take_days() > 0 {
                        w.tq_after_days();
                    }
                    if !w.tq_resolve(&[p]) {
                        break;
                    }
                }
                views::quest_screen(w)
            })
            .flatten();
        self.wallet_news(treasury);
        if let Some(q) = screen {
            self.send_prison_screen(p, q);
        }
        // Гибель — квест начат заново с тем же сроком: новый экран и `Me` (штраф залогом).
        if self.world.take_prison_new_of(p) {
            info!("тюремный квест игрока {p} начат заново после гибели");
            if let Some(me) = views::me_view(&self.world, p) {
                self.send_me(p, me);
            }
            self.prison_step(p);
        }
    }

    /// Тюремный квест севшего `p` кончился (исход или залог): закрытие экрана, правительство «после тюрьмы» (победа,
    /// залог) и `Me` (побег — выход из ангара или взлёт).
    fn prison_closed(&mut self, p: PlayerId) {
        info!("тюремный квест игрока {p} закрыт");
        self.send_player(
            p,
            &ServerMsg::Quest(Box::new(mv_proto::QuestScreen {
                closed: true,
                voters: vec![p],
                ..Default::default()
            })),
        );
        let talk = self.world.players.get(&p).and_then(|x| x.talk.as_ref());
        if let Some(t) = talk {
            self.send_gov(p, t);
        }
        if let Some(me) = views::me_view(&self.world, p) {
            self.send_me(p, me);
        }
        if let Some(x) = self.world.players.get_mut(&p) {
            x.prison_exit = None;
        }
        self.broadcast_waiting();
    }

    /// Разослать отложенный экран квеста (состояние на момент рассылки) — как [`Party::flush_waiting`].
    fn flush_quest(&mut self, queue_empty: bool) {
        if !self.quest_due.take(queue_empty, Instant::now()) {
            return;
        }
        if let Some(q) = views::quest_screen(&self.world) {
            self.send_quest(&q);
        }
    }

    /// Разослать отложенное «ждут», если очередь событий пуста или оно ждёт дольше 200 мс.
    fn flush_waiting(&self, queue_empty: bool) {
        if !self.waiting_due.take(queue_empty, Instant::now()) {
            return;
        }
        self.mirror();
        let online = self.online();
        let is_on = |p: PlayerId| online.contains(&p);
        let players = views::players_info(
            &self.world,
            &is_on,
            &self.robot_players(),
            &self.activity_players(),
        );
        // Разность (протокол 157): те же игроки в сети и те же записи по порядку — только изменившиеся.
        let changed: Option<Vec<mv_proto::PlayerInfo>> = self
            .waiting_base
            .borrow()
            .as_ref()
            .filter(|(on, old)| {
                *on == online
                    && old.len() == players.len()
                    && old.iter().zip(&players).all(|(a, b)| a.id == b.id)
            })
            .map(|(_, old)| {
                players
                    .iter()
                    .zip(old)
                    .filter(|(n, o)| n != o)
                    .map(|(n, _)| n.clone())
                    .collect()
            });
        let msg = |players: Vec<mv_proto::PlayerInfo>, delta: bool| ServerMsg::Waiting {
            day: self.world.day,
            players,
            timer_left_ms: self
                .deadline
                .map(|d| d.saturating_duration_since(Instant::now()).as_millis() as u64),
            joining: self.joining(),
            turn_timer_ms: self.settings.turn_timer_ms,
            free: self
                .world
                .player_ships_free
                .iter()
                .filter_map(|s| self.world.ships.get(s))
                .map(|s| s.name.clone())
                .collect(),
            delta,
        };
        let shared = |m: &ServerMsg| packed(m).map(Arc::new);
        // Полный — входящим (экран «Войти» видит партию) всегда, игрокам — если разности нет.
        let full = (changed.is_none() || self.conns.values().any(|c| c.joining.is_some()))
            .then(|| shared(&msg(players.clone(), false)))
            .flatten();
        let part = changed.and_then(|ch| shared(&msg(ch, true)));
        self.waiting_base.replace(Some((online.clone(), players)));
        for c in self.conns.values() {
            let buf = if c.joining.is_some() {
                full.as_ref()
            } else if c.player.is_some_and(|p| online.contains(&p)) {
                part.as_ref().or(full.as_ref())
            } else {
                None
            };
            if let Some(b) = buf {
                c.tx.send_shared(Arc::clone(b));
            }
        }
    }

    async fn run(mut self, mut rx: mpsc::Receiver<Event>) {
        let far = || Instant::now() + Duration::from_secs(3600 * 24);
        let mut logged = 0;
        // Ошибки кода модов — в обычный журнал, каждая один раз: по ним находят причину пропажи.
        let mut script_errors = std::collections::BTreeSet::new();
        let save_done = Arc::clone(&self.save_fails);
        if tracing::enabled!(target:"mv_scripts",tracing::Level::DEBUG) {
            for name in self.world.script_code.keys() {
                tracing::debug!(target:"mv_scripts","template={name}");
            }
        }
        loop {
            let idle_at = self.hub_tick();
            let idle_at = self.room_end(idle_at);
            let stop_at = self.stop_at();
            // Пустую комнату хаб закрывает и раньше срока — когда ту же партию загрузили заново (`hub::close_stale`).
            let close = self.hub.as_ref().map(|h| h.close.clone());
            let lines = &self.world.script_log;
            for line in lines.since(logged) {
                tracing::debug!(target:"mv_scripts",day=self.world.day,"entry={line}");
                let error = line.starts_with("ошибка") || line.starts_with("код ");
                if error && script_errors.len() < 200 && script_errors.insert(line.to_string()) {
                    tracing::info!(day = self.world.day, "код мода: {line}");
                }
            }
            logged = lines.cursor();
            let deadline = self.deadline.unwrap_or_else(far);
            let auto_at = self.auto_at.unwrap_or_else(far);
            let next_tick = self.next_tick.unwrap_or_else(far);
            let timer_poll = self.timer_poll;
            let flow_at = self.flow_at;
            let robot_due = self.robot_due;
            let join_due = self.join_ask.as_ref().and_then(|a| a.until);
            let push_due = self.push_due();
            let shared_battle = matches!(&self.robot, Some((_, s)) if s.net.is_some());
            for c in self.conns.values() {
                c.tx.hold_saves(shared_battle);
            }
            // После последнего голоса или «готов» событий может больше не быть.
            let empty = rx.is_empty();
            let flush = self
                .waiting_due
                .deadline(empty)
                .into_iter()
                .chain(self.quest_due.deadline(empty))
                .chain(self.items_due.deadline(empty))
                .min();
            let mut refresh = true;
            self.day_ran = false;
            tokio::select! {
                _ = tokio::time::sleep_until(flush.unwrap_or_else(far)), if flush.is_some() => {}
                // Таймер хода от хоста (`ServeOpts::timer`) — дважды в секунду, даже когда все молчат.
                _ = tokio::time::sleep_until(timer_poll), if self.timer.is_some() || self.chat_knob.is_some() || self.flow_knob.is_some() => {
                    self.timer_poll = Instant::now() + Duration::from_millis(500);
                    self.sync_chat();
                    let flow = self.sync_flow();
                    if self.sync_timer() || flow {
                        self.broadcast_waiting();
                        self.check_ready();
                    }
                }
                // Непрерывные ходы: срок следующих суток или конец ожидания «плёнка взята».
                _ = tokio::time::sleep_until(flow_at.unwrap_or_else(far)), if flow_at.is_some() => {
                    self.flow_at = None;
                    self.check_ready();
                }
                _ = tokio::time::sleep_until(next_tick), if self.next_tick.is_some() => {
                    self.arcade_tick();
                }
                // Участие по желанию: срок ответов до начала вышел.
                _ = tokio::time::sleep_until(join_due.unwrap_or_else(far)), if join_due.is_some() => {
                    info!("участие по желанию: срок ответов вышел");
                    self.resolve_ask();
                }
                // Хозяин общего боя ушёл, а гости итога не прислали — конец по сроку.
                _ = tokio::time::sleep_until(robot_due.unwrap_or_else(far)), if robot_due.is_some() => {
                    self.robot_due = None;
                    info!("планетарный бой: срок сбора итогов вышел");
                    self.finish_robot(0, [0; 6]);
                }
                ev = rx.recv() => {
                    let Some(ev) = ev else { return };
                    // Ввод в аркаде меняет очередь клавиш. Сам мир получает изменения на такте.
                    refresh = !matches!(&ev, Event::Msg(_,ClientMsg::ArcadeInput{..} | ClientMsg::ArcadeLoaded(_)));
                    self.timed_event(ev);
                }
                // Остановка сервера: сперва сохранить, потом сказать игрокам.
                () = stop::requested(), if self.stopping.is_none() => {
                    self.stop_now().await;
                    // Партия своего порта и постоянная после перезапуска продолжатся сами (`--continue`), и файлов у
                    // игроков нет: связь рвётся, и клиенты входят заново.
                    let room = self.hub.as_ref().is_some_and(|h| h.idle_close.is_some());
                    if !room || self.online().is_empty() && !self.sending() {
                        return;
                    }
                    self.stopping = Some(Instant::now());
                    self.send_in_game(&ServerMsg::PartyClosed { minutes: 0 });
                }
                _ = tokio::time::sleep_until(stop_at.unwrap_or_else(far)), if stop_at.is_some() => {
                    if self.stop_at().is_none_or(|t| t <= Instant::now()) {
                        self.stop_save().await;
                        return;
                    }
                }
                // Фоновая запись кончилась или не удалась.
                () = save_done.wait() => {}
                // Придержанному сохранению пора к игрокам.
                _ = tokio::time::sleep_until(push_due.unwrap_or_else(far)), if push_due.is_some() => {}
                _ = tokio::time::sleep_until(deadline), if self.deadline.is_some() => {
                    self.deadline = None;
                    if self.flow.on {
                        // Непрерывные ходы: таймер хода ограничивает только держателей суток — окнам скриптов
                        // «отмена» (окно посреди суток — сутки досчитываются ниже), входящих сутки больше не ждут.
                        info!("таймер хода истёк — окнам скриптов «отмена», входящих не ждём");
                        self.modal_timeout();
                        self.exchanges_timeout();
                        self.send_script_asks();
                        if self.conns.values().any(|c| c.joining.is_some()) {
                            self.joining_waived = true;
                        }
                        self.check_ready();
                    } else if self.days_may_run() || self.quest_left.is_some() {
                        info!("таймер хода истёк — день идёт без неготовых");
                        self.exchanges_timeout();
                        // Окна скриптов — «отмена»; окно посреди суток после ответа — снова «отмена» (`run_day`
                        // возвращает «не досчитаны»).
                        self.finish_timed_day();
                    }
                }
                _ = tokio::time::sleep_until(idle_at.unwrap_or_else(far)), if idle_at.is_some() => {
                    // Комната хаба без игроков дольше срока: сохранение в папке комнаты и конец.
                    if !self.sending() {
                        let done = self.hub_close(if self.closing.is_some() {
                            "комната хаба: никто не играл"
                        } else if self.shut {
                            "комната хаба пуста, партию загрузили заново"
                        } else {
                            "комната хаба пуста"
                        });
                        if done || !self.close_later() {
                            return;
                        }
                    }
                }
                _ = async { if let Some(c) = &close { c.notified().await } }, if close.is_some() => {
                    // Забрать сигнал и при новом входе, не оставляя его до следующего опустения.
                    self.shut = self.hub_empty.is_some() && idle_at.is_some();
                }
                _ = tokio::time::sleep_until(auto_at), if self.auto_at.is_some() => {
                    self.auto_at = None;
                    self.auto_run = true;
                    self.check_ready();
                    self.auto_run = false;
                }
            }
            self.flush_autosave();
            self.flush_save_fails();
            self.push_held();
            self.send_achievements();
            self.send_script_boxes();
            self.send_script_ui();
            if self.send_script_asks() && !self.world.modal_day_pending() {
                // Помехой могла оставаться только команда ушедшего игрока.
                self.check_ready();
            }
            self.ask_held_robots();
            self.resume_days();
            // Непрерывные ходы: после любой пачки событий — не пора ли суткам (держатели могли отпустить), новое
            // состояние хода — всем.
            if self.flow.on {
                self.flow_check();
            }
            if refresh || self.day_ran {
                self.send_ui_overrides();
                self.send_holes();
            }
            if refresh || self.day_ran || self.items_due.pending.get().is_some() {
                self.send_items(rx.is_empty());
            }
            self.flow_broadcast();
            self.flush_quest(rx.is_empty());
            self.flush_waiting(rx.is_empty());
        }
    }

    /// «Отмена» окна команды сама может запустить день через check_ready.
    /// Смотрим на запуск расчёта, потому что в стазисе дата не меняется.
    fn finish_timed_day(&mut self) {
        for _ in 0..64 {
            self.day_ran = false;
            self.modal_timeout();
            self.send_script_asks();
            if self.day_ran {
                if !self.world.modal_day_pending() {
                    break;
                }
            } else if self.run_day() {
                break;
            }
        }
    }

    /// Ответ на окно суток — сутки заново с ответами (`mv_world::modal`), если есть кому их вести: чужой бой их не держит. За ними — остаток дней квеста.
    fn resume_days(&mut self) {
        let days = self.quest_left.is_some() || self.days_may_run();
        if days && self.world.modal_day_pending() && !self.world.modal_waiting() {
            self.run_day();
            self.send_script_asks();
        }
        if self.quest_left.is_some() {
            self.quest_resume();
            self.send_script_asks();
        }
    }

    /// Окна скриптов, которые ждут ответа (`mv_world::modal`, протокол 124): новые — игрокам; снятые — «закрыть»; окно
    /// игрока не в сети — сразу «отмена» (ответить некому).
    fn send_script_asks(&mut self) -> bool {
        let mut cancelled = false;
        for _ in 0..256 {
            let off = (self.world.modal.waits.iter()).find(|w| self.ask_lost(w));
            let Some(w) = off else {
                break;
            };
            cancelled = true;
            let (id, ship, what) = (w.id, w.ship, w.ask.label());
            if w.ask.waits_player() {
                info!("вопрос скрипта {id} ({what}): игрока нет в сети или он отошёл — «отмена»");
            } else {
                tracing::debug!("вопрос скрипта {id} ({what}): игрока нет — «отмена»");
            }
            self.cancel_ask(id, ship);
        }
        let live: Vec<u64> = self.world.modal.waits.iter().map(|w| w.id).collect();
        let gone: Vec<(u64, PlayerId)> = self
            .modal_sent
            .iter()
            .filter(|(id, _)| !live.contains(id))
            .map(|(&id, a)| (id, a.player))
            .collect();
        for (id, p) in gone {
            if let Some(a) = self.modal_sent.remove(&id)
                && a.slow
            {
                info!(
                    "вопрос скрипта {id}: ответ через {} с",
                    a.at.elapsed().as_secs()
                );
            }
            self.send_player(p, &ServerMsg::ScriptAskDone { id });
        }
        for (id, a) in self.modal_sent.iter_mut().filter(|(_, a)| !a.slow) {
            if a.at.elapsed() >= ASK_SLOW {
                a.slow = true;
                warn!(
                    "вопрос скрипта {id} ({}): игрок {} не отвечает {} с, партия стоит",
                    a.what,
                    a.player,
                    a.at.elapsed().as_secs()
                );
            }
        }
        let new: Vec<(u64, PlayerId, mv_proto::ScriptAsk, bool, String)> = self
            .world
            .modal
            .waits
            .iter()
            .filter(|w| !self.modal_sent.contains_key(&w.id))
            .filter_map(|w| {
                let p = self.player_of(w.ship)?;
                Some((
                    w.id,
                    p,
                    views::script_ask(&w.ask),
                    w.ask.waits_player(),
                    w.ask.label(),
                ))
            })
            .collect();
        for (id, p, ask, waits, what) in new {
            // Чтения экрана (`CurrentForm`, `UICheckElement`…) клиент отвечает сам, у модов их сотни за сутки.
            if waits {
                info!("вопрос скрипта {id} ({what}) — игроку {p}");
            } else {
                tracing::debug!("вопрос скрипта {id} ({what}) — игроку {p}");
            }
            let at = std::time::Instant::now();
            self.modal_sent.insert(
                id,
                AskSent {
                    player: p,
                    what,
                    at,
                    slow: false,
                },
            );
            self.send_player(p, &ServerMsg::ScriptAsk { id, ask });
        }
        cancelled
    }

    /// Бои скриптов без исхода: игроку в сети — вопрос «начать снова или сдаться», один раз за вход.
    fn ask_held_robots(&mut self) {
        if self.stopping.is_some() || self.battle_on() || self.world.robot_held.is_empty() {
            return;
        }
        for p in self.online() {
            let Some(ship) = self.world.players.get(&p).map(|x| x.ship) else {
                continue;
            };
            if self.held_asked.contains(&p) || self.world.robot_held_by(ship).is_none() {
                continue;
            }
            self.held_asked.insert(p);
            info!("планетарный бой без исхода: вопрос игроку {p}");
            let ask = mv_proto::ScriptAsk::YesNo {
                text: HELD_TEXT.into(),
                buttons: 1 | 2 | 16,
                dx: 0,
                dy: 0,
            };
            self.send_player(p, &ServerMsg::ScriptAsk { id: HELD_ASK, ask });
        }
    }

    /// Ответ игрока `p` на [`Self::ask_held_robots`].
    fn held_answer(&mut self, p: PlayerId, answer: &mv_proto::ScriptAnswer) {
        if !self.held_asked.remove(&p) {
            return;
        }
        let Some(ship) = self.world.players.get(&p).map(|x| x.ship) else {
            return;
        };
        let again = matches!(answer, mv_proto::ScriptAnswer::Ok);
        info!("планетарный бой без исхода: игрок {p} — снова {again}");
        self.world.robot_held_answer(ship, again);
        self.start_requests();
        self.me_all();
    }

    /// Таймер хода истёк: окнам скриптов — «отмена» (как `Esc`): окну команды — через обычный путь команды (рассылка
    /// после неё), окну суток — в мире.
    fn modal_timeout(&mut self) {
        for _ in 0..256 {
            let Some(w) = self.world.modal.waits.first() else {
                return;
            };
            let (id, ship) = (w.id, w.ship);
            self.cancel_ask(id, ship);
        }
        self.world.modal_timeout();
    }

    /// «Отмена» окну скрипта `id` за игрока корабля `ship`. Окно открыла его команда, а он на связи, — через обычный путь
    /// команды: разговор у сервера после неё уже другой, и без рассылки номер следующего ответа попал бы в чужой список.
    fn cancel_ask(&mut self, id: u64, ship: mv_world::ShipId) {
        let conn = self.player_of(ship).and_then(|p| {
            let mut own = self.conns.iter().filter(|(_, c)| c.player == Some(p));
            own.next().map(|(&cid, _)| cid)
        });
        if let Some(cid) = conn.filter(|_| self.modal_cmds.contains_key(&id)) {
            let answer = mv_proto::ScriptAnswer::Cancel;
            self.on_event(Event::Msg(
                cid,
                ClientMsg::Command(Cmd::ScriptAnswer { id, answer }),
            ));
            return;
        }
        self.modal_cmds.remove(&id);
        self.world
            .modal_answer_id(id, &mv_world::modal::Answer::Cancel);
        if self.cheat_tell() {
            self.broadcast_waiting();
        }
    }

    /// Разговор служебной станции мостика — после входа в игру или команды скрипта.
    fn send_bridge(&self, player: PlayerId) {
        if let Some(t) = self
            .world
            .players
            .get(&player)
            .and_then(|p| p.station.as_ref())
            // Мод мог спрятать ответы самого мостика — режим от этого не закрыт.
            .filter(|t| t.is_bridge() || self.world.bridge_station_active(t.station))
        {
            let view = views::talk_view(&self.world, t);
            self.send_player(player, &ServerMsg::Talk(Box::new(view)));
        }
    }

    /// Разговоры мостика, которые просил скрипт, окна `MessageBox` скриптов и клиентские события
    /// скриптов (`StarMapCenterView`, `ShowStaticEffect`) — клиентам их игроков; игроку не в сети — теряются.
    fn send_script_ui(&mut self) {
        let requests = self
            .world
            .bridges
            .iter_mut()
            .filter_map(|(&sid, b)| std::mem::take(&mut b.publish).then_some(sid))
            .collect::<Vec<_>>();
        for sid in requests {
            if let Some(p) = self.player_of(sid) {
                self.send_bridge(p);
                self.world.bridge_sent(p);
            }
        }
        let mut refreshed = std::collections::BTreeSet::new();
        for (sid, e) in std::mem::take(&mut self.world.script_ui) {
            if let Some(p) = self.player_of(sid) {
                let ev = views::script_ui(e);
                // UpdateFormShip может прийти после ответа на запрос к интерфейсу.
                // У ScriptAnswer нет обычного обновления трюма. Данные нужны до
                // перерисовки, одни на все изменения руки в этом вызове.
                if matches!(
                    ev,
                    mv_proto::ScriptUiEvent::ShipUpdate(_)
                        | mv_proto::ScriptUiEvent::GoodsUsed { .. }
                ) && refreshed.insert(p)
                    && let Some(me) = views::me_view(&self.world, p)
                {
                    self.send_me(p, me);
                }
                self.send_player(p, &ServerMsg::ScriptUi { ev });
            }
        }
    }

    fn send_ui_overrides(&mut self) {
        for p in self.online() {
            let sent = self.ui_sent.entry(p).or_default();
            if views::ui_unchanged(&self.world, p, sent) {
                continue;
            }
            let ui = views::ui_overrides(&self.world, p);
            if *sent != ui {
                sent.clone_from(&ui);
                self.send_player(p, &ServerMsg::UiOverrides { ui });
            }
        }
    }

    /// Дыра появилась или снята между сутками — клиентам,
    /// которые показывают её звезду.
    fn send_holes(&self) {
        let online = self.online();
        for (p, (star, known)) in self.holes_sent.borrow_mut().iter_mut() {
            if !online.contains(p) || !self.world.stars.contains_key(star) {
                continue;
            }
            let holes = views::holes_info(&self.world, *star);
            if *known != holes {
                known.clone_from(&holes);
                self.send_player(*p, &ServerMsg::Holes { star: *star, holes });
            }
        }
    }

    /// Предметы звезды сменились между сутками — выброс из трюма, груз по требованию, скрипт: в игре выброшенное лежит у
    /// корабля сразу, видят его все, кто смотрит на эту звезду.
    ///
    /// Список звезды собирается один раз на всех зрителей и уходит в конце пачки событий: товар, выброшенный по штуке, иначе
    /// вешал бы партию.
    fn send_items(&self, queue_empty: bool) {
        let online = self.online();
        let mut sent = self.items_sent.borrow_mut();
        let mut marks: BTreeMap<StarId, views::ItemsMark> = BTreeMap::new();
        let mut late: BTreeMap<StarId, Vec<PlayerId>> = BTreeMap::new();
        for (p, (star, known)) in sent.iter() {
            if !online.contains(p) || !self.world.stars.contains_key(star) {
                continue;
            }
            let mark =
                (marks.entry(*star)).or_insert_with(|| views::items_mark(&self.world, *star));
            if known != mark {
                late.entry(*star).or_default().push(*p);
            }
        }
        if late.is_empty() {
            // Итог суток успел раньше.
            self.items_due.pending.set(None);
            return;
        }
        self.items_due.request();
        if !self.items_due.take(queue_empty, Instant::now()) {
            return;
        }
        for (star, players) in late {
            let (items, gear) = views::items_and_gear(&self.world, star);
            for p in players {
                let Some(pl) = self.world.players.get(&p) else {
                    continue;
                };
                let mut items = items.clone();
                views::mark_items(&self.world, pl.ship, &gear, &mut items);
                if let Some(buf) = packed(&ServerMsg::StarItems { star, items }) {
                    self.send_player_buf(p, buf);
                    if let Some(known) = sent.get_mut(&p) {
                        known.1.clone_from(&marks[&star]);
                    }
                }
            }
        }
    }

    /// Фоновые образы экрана системы игрока: хранит мир — для входа и сохранений.
    fn set_sky(&mut self, player: PlayerId, star: StarId, images: &[mv_proto::SpaceImageInfo]) {
        let finite = |i: &mv_proto::SpaceImageInfo| {
            i.center.iter().chain(&i.point).all(|v| v.is_finite()) && i.step.is_finite()
        };
        let Some(ship) = self.world.players.get(&player).map(|p| p.ship) else {
            return;
        };
        if images.len() > mv_proto::SKY_MAX
            || !images.iter().all(finite)
            || !self.world.stars.contains_key(&star)
        {
            return;
        }
        let list = images
            .iter()
            .map(|i| mv_world::model::SpaceImage {
                template: i.template,
                center: i.center.map(f64::from),
                point: i.point.map(f64::from),
                step: f64::from(i.step),
                frame: i.frame,
            })
            .collect();
        self.world.skies.insert(ship, (star, list));
    }

    fn receiving(&self, p: PlayerId) -> bool {
        self.conns
            .values()
            .any(|c| c.player == Some(p) && c.silence().as_millis() <= PING_QUIET_MS)
    }

    fn send_script_boxes(&mut self) {
        for (sid, text) in std::mem::take(&mut self.world.script_boxes) {
            if let Some(p) = self.player_of(sid) {
                if self.receiving(p) {
                    self.send_player(p, &ServerMsg::ScriptBox { text });
                } else {
                    self.world.script_boxes.push((sid, text));
                }
            }
        }
    }

    /// События профилей достижений — клиентам их игроков; игроку не в сети — откладываются у его
    /// корабля и уходят при входе (`send_held_achievements`).
    fn send_achievements(&mut self) {
        for (sid, key, op) in self.world.take_achieved() {
            let Some(p) = self.player_of(sid) else {
                continue;
            };
            if self.receiving(p) {
                self.send_player(p, &ach_msg(key, op));
            } else {
                self.world.ach_hold(sid, key, op);
            }
        }
    }

    fn send_held_achievements(&mut self, p: PlayerId) {
        let Some(sid) = self.world.players.get(&p).map(|x| x.ship) else {
            return;
        };
        for (key, op) in self.world.ach_release(sid) {
            self.send_player(p, &ach_msg(key, op));
        }
    }

    /// Событие из очереди: время, которое заняли сообщения подключения, — ему в счёт.
    fn timed_event(&mut self, ev: Event) {
        let (id, open) = match &ev {
            Event::Open(id, ..) => (*id, true),
            Event::Msg(id, _) => (*id, false),
            Event::Gone(..) => return self.on_event(ev),
        };
        // Не в счёт только вход: у подключения он один ([`transport`] второго не пропускает), а стоит дорого всякому.
        let counts = !matches!(
            &ev,
            Event::Msg(
                _,
                ClientMsg::Hello { .. } | ClientMsg::Join { .. } | ClientMsg::Joining { .. }
            )
        );
        let load = |s: &Self| s.conns.get(&id).map(|c| c.tx.load.clone());
        let before = load(self);
        self.day_ran = false;
        let start = std::time::Instant::now();
        self.on_event(ev);
        match before.or_else(|| load(self)) {
            Some(l) if open => l.count(),
            Some(l) if counts && !self.day_ran => l.done(start.elapsed()),
            Some(l) => l.done(Duration::ZERO),
            None => {}
        }
    }

    fn on_event(&mut self, ev: Event) {
        self.world.autosave.on = self.save_dir.is_some();
        self.tell_battles();
        // Копия мира, снятая вышедшему, годится следующему, пока никто ничего не сделал.
        if !matches!(
            &ev,
            Event::Open(..)
                | Event::Gone(..)
                | Event::Msg(_, ClientMsg::Leave | ClientMsg::Ping { .. })
        ) {
            self.leave_copy = Default::default();
        }
        self.handle_event(ev);
        self.flush_autosave();
    }

    fn handle_event(&mut self, ev: Event) {
        // Уже прочитанные команды не должны воскрешать закрытое подключение.
        if let Event::Msg(id, m) = &ev {
            if !self.conns.contains_key(id) {
                return;
            }
            if let ClientMsg::Hello { name, .. }
            | ClientMsg::Join { name, .. }
            | ClientMsg::Joining { name, .. } = m
                && let Some(old) = self.conn_named(name.trim())
            {
                let (id, name) = (*id, name.trim().to_string());
                let quiet = self.conns[&old].silence();
                // Экран «Войти» отказа не получает: второе окно на том же компьютере называет имя первого, а выбрать
                // другое можно только там, где видно, кто в партии. Отказ — на самом входе.
                let screen = matches!(m, ClientMsg::Joining { .. })
                    && (quiet.as_millis() <= PING_QUIET_MS || !self.password_ok(id));
                if screen {
                    info!(
                        "подключение {id}: «{name}» уже в игре (подключение {old}) — только экран входа"
                    );
                } else if !self.password_fits(id) {
                    // Ждать, пока закроется прежняя связь, незачем: спросить пароль.
                    return;
                } else if quiet < REJOIN_QUIET {
                    info!("подключение {id}: «{name}» уже в игре (подключение {old}) — отказ");
                    let text = if quiet.as_millis() > PING_QUIET_MS {
                        mv_proto::LINK_BUSY
                    } else {
                        mv_proto::NAME_BUSY
                    };
                    self.send(id, &ServerMsg::Error(text.into()));
                    self.drop_conn(id);
                    return;
                } else {
                    info!(
                        "«{name}» возвращается (подключение {id}): прежнее подключение {old} молчит {} с — закрыто",
                        quiet.as_secs()
                    );
                    self.handle_event(Event::Gone(old, None));
                }
            }
        }
        match ev {
            Event::Msg(id, ClientMsg::WorldSeen(turn)) => {
                if let Some(c) = self.conns.get_mut(&id) && c.wait_world == Some(turn) {
                    c.wait_world = None;
                }
            }
            // Один TCP-поток на подключение: всё до подтверждения нового входа относится
            // к прежнему миру, даже если дата и номер корабля не изменились.
            Event::Msg(id, ref msg) if self.conns[&id].wait_world.is_some() && of_world(msg) => {
                self.refuse_old(id, msg);
            }
            Event::Open(id, tx, addr) => {
                self.conns.insert(
                    id,
                    Conn {
                        tx,
                        player: None,
                        film_speed: 1,
                        film_days: FILM_DAYS,
                        joining: None,
                        after_arcade: None,
                        rtt: None,
                        ping_at: None,
                        addr,
                        password: None,
                        auto_push: Default::default(),
                        pace: Default::default(),
                        seen: away::Seen::new(),
                        actual_paths: false,
                        journal: Default::default(),
                        wait_world: None,
                    },
                );
            }
            Event::Gone(id, refusal) => {
                if let Some(message) = refusal {
                    self.send(id, &ServerMsg::Error(message.into()));
                }
                // Входящий закрыл экран «Войти» (или вошёл другим подключением) — ход больше его не ждёт.
                if self
                    .conns
                    .get(&id)
                    .is_some_and(|c| c.joining.is_some() && c.player.is_none())
                {
                    let n = self.conns.remove(&id).and_then(|c| c.joining);
                    info!("входящий {n:?} ушёл с экрана входа (подключение {id})");
                    self.broadcast_waiting();
                    self.check_ready();
                    return;
                }
                if let Some(c) = self.conns.remove(&id)
                    && let Some(p) = c.player
                {
                    c.tx.cancel_journals();
                    info!("игрок {p} ушёл (подключение {id})");
                    self.left.insert(p);
                    if !self.conns.values().any(|c| c.player == Some(p)) {
                        if let Some(l) = self.arcade.as_mut() {
                            l.disconnect(p);
                        }
                        self.arcade_ship_close(p);
                        self.transit_disconnect(p);
                        self.world.leave_mod_shop(p);
                        if let Some(player) = self.world.players.get_mut(&p) {
                            player.ship_screen = None;
                        }
                    }
                    // Ушёл инициатор ждущего ответов боя — начинаем сразу (без него бой снимется).
                    if !self.conns.values().any(|c| c.player == Some(p))
                        && self
                            .join_ask
                            .as_ref()
                            .is_some_and(|a| a.owner == p && a.pending.is_some())
                    {
                        self.resolve_ask();
                    }
                    let pvp = !self.robot_alone()
                        && (self.robot.as_ref())
                            .is_some_and(|(_, s)| s.net.as_ref().is_some_and(|n| n.pvp));
                    // Ушедший посреди боя — вернётся уже в основную игру ([`Self::robot_players`]).
                    if self.robot.is_some() && !self.conns.values().any(|c| c.player == Some(p)) {
                        self.robot_gone.insert(p);
                    }
                    if pvp {
                        // PvP-бой: ушедший итога не пришлёт — может быть, остальные уже прислали.
                        self.robot_pvp_check();
                    } else {
                        self.robot_orphan();
                    }
                    // Ушедший не голосует: голосов оставшихся может хватить.
                    if self.world.tq_active() {
                        self.quest_step();
                    }
                    // Ролик ждал ушедшего — итог 3; конец игры и прочее — всем.
                    if self.video_offline() {
                        self.me_all();
                        if self.world.take_tq_new() {
                            self.quest_step();
                        }
                    }
                    self.broadcast_waiting();
                    self.check_ready();
                }
            }
            Event::Msg(
                id,
                ClientMsg::Join {
                    protocol,
                    name,
                    ranger,
                    mods,
                },
            ) => {
                if protocol == PROTOCOL && !self.password_fits(id) {
                    return;
                }
                if protocol == PROTOCOL
                    && let Some(e) = self
                        .mods_mismatch(mods.as_deref())
                        .or_else(|| self.party_full(name.trim()))
                {
                    self.send(id, &ServerMsg::Error(e));
                    self.drop_conn(id);
                    return;
                }
                // Новое имя — сначала рейнджер в звезде хоста (самый ранний игрок в сети), потом вход как `Hello`. Имя
                // игрока сейва (свободный корабль с тем же именем) — не новое: вход к своему рейнджеру.
                let known = self.ranger_known(name.trim());
                if protocol == PROTOCOL
                    && !known
                    && !name.trim().is_empty()
                    && let Some(e) = self.newcomer_ban(id)
                {
                    self.send(id, &ServerMsg::Error(e.into()));
                    self.drop_conn(id);
                    return;
                }
                let mut born_new = false;
                if protocol == PROTOCOL && !known && !name.trim().is_empty() {
                    let host_star = self
                        .online()
                        .iter()
                        .filter_map(|p| self.world.players.get(p))
                        .filter_map(|p| self.world.ships.get(&p.ship))
                        .map(|s| s.star)
                        .next()
                        .or_else(|| {
                            self.world
                                .local_ship
                                .and_then(|s| self.world.ships.get(&s))
                                .map(|s| s.star)
                        })
                        .or_else(|| self.world.stars.keys().next().copied());
                    let character = ranger.character.clamp(1, 5);
                    let seed = name.trim().bytes().fold(self.world.day, |h, b| {
                        h.wrapping_mul(31).wrapping_add(u32::from(b))
                    });
                    let np = mv_world::newgame_start::NewPlayer {
                        seed,
                        careers: mv_gen::stage2b::careers_with(
                            &self.world.rules.balance.generation,
                            &mut mv_world::ai::rng::ShipRng(seed),
                            character,
                        ),
                        race: ranger.race.min(4),
                        face: ranger.face,
                        name: name.trim().to_string(),
                    };
                    let c = mv_world::newgame_start::StartChoice {
                        character,
                        background: ranger.background,
                        skills: ranger.skills.map(|k| k.min(5)),
                        items: ranger.items.map(|k| k.clamp(1, 12)),
                        iron: false,
                        seed: 0,
                    };
                    let born = host_star.and_then(|st| self.world.new_joiner(st, &np, &c));
                    info!(
                        "новый рейнджер «{}» в звезде {host_star:?}: корабль {born:?}",
                        np.name
                    );
                    if born.is_some() {
                        self.joiners.insert(np.name.clone(), (np, c));
                        born_new = true;
                    }
                }
                self.on_event(Event::Msg(
                    id,
                    ClientMsg::Hello {
                        protocol,
                        name,
                        mods,
                    },
                ));
                // Стартовые предметы новичка легли на склад места (`player_start`): при общем складе склад и
                // страница «Собственность вне корабля» изменились у всей партии.
                if born_new && !self.world.private_storage {
                    self.me_all();
                }
            }
            // Вход в бой арены или в комнату квеста (протокол 143) — это сервер партии: отказ; прочие сообщения арены и
            // комнаты квеста — мимо.
            Event::Msg(id, ClientMsg::Arena { .. } | ClientMsg::Tq { .. }) => {
                self.send(
                    id,
                    &ServerMsg::Error(
                        "это сервер партии, а не боя арены или комнаты квеста — войдите через «Войти» главного меню"
                            .into(),
                    ),
                );
                self.drop_conn(id);
            }
            Event::Msg(
                _,
                ClientMsg::ArenaSet(_)
                | ClientMsg::ArenaReady(_)
                | ClientMsg::ArenaGo
                | ClientMsg::TqPick(_)
                | ClientMsg::TqGo
                | ClientMsg::TqReady { .. }
                | ClientMsg::TqWatch(_)
                | ClientMsg::ArenaLoaded(_)
                | ClientMsg::ArenaLimit(_)
                | ClientMsg::ArenaKick(_)
                | ClientMsg::ArenaPassword(_)
                | ClientMsg::ArenaEnter { .. }
                // Ответ на кусок сохранения забирает отправка подключения ([`transport`]).
                | ClientMsg::SaveGot
                // Запросы хаба — не партии: их разбирает хаб до входа в комнату.
                | ClientMsg::HubList { .. }
                | ClientMsg::HubCreate { .. }
                | ClientMsg::HubChunk(_)
                | ClientMsg::HubJoin { .. }
                | ClientMsg::HubMods { .. }
                | ClientMsg::HubModGet { .. }
                | ClientMsg::HubModGetFrom { .. }
                | ClientMsg::UpdateGet { .. }
                | ClientMsg::UpdateGetFrom { .. }
                | ClientMsg::HubChat { .. },
            ) => {}
            // Пароль партии: присланный до входа — подключению, новый от хозяина — партии.
            Event::Msg(id, ClientMsg::PartyPassword(p)) => {
                if let Some(c) = self.conns.get_mut(&id) {
                    c.password = Some(p);
                }
            }
            Event::Msg(id, ClientMsg::PartyLock(p)) => self.party_lock(id, &p),
            // Обновление клиентов раздаёт хаб; сервер партии отвечает пустой описью — «не раздаю».
            Event::Msg(id, ClientMsg::UpdateCheck { .. }) => {
                self.send(
                    id,
                    &ServerMsg::UpdateManifest {
                        text: vec![],
                        sig: vec![],
                    },
                );
                self.drop_conn(id);
            }
            Event::Msg(id, ClientMsg::Joining { protocol, name }) => {
                if protocol != PROTOCOL {
                    self.send(id, &ServerMsg::Error(version_mismatch(protocol)));
                    self.drop_conn(id);
                    return;
                }
                if !self.password_fits(id) {
                    return;
                }
                let name = name.trim().to_string();
                if let Some(e) = self.no_room(&name) {
                    self.send(id, &ServerMsg::Error(e));
                    self.drop_conn(id);
                    return;
                }
                if let Some(mods) = &self.mods {
                    self.send(id, &ServerMsg::PartyMods(mods.clone()));
                }
                info!("входит «{name}» (подключение {id})");
                // Срок ожидания входящих — общий: экран «Войти», открытый заново до закрытия прежнего, его не продлевает.
                let since = self.conns.values().filter(|c| c.joining.is_some());
                let since = since.map(|c| c.seen.opened).min();
                if let Some(c) = self.conns.get_mut(&id) {
                    c.joining = Some(name);
                    c.seen.opened = since.map_or(c.seen.opened, |t| t.min(c.seen.opened));
                }
                self.broadcast_waiting();
            }
            Event::Msg(
                id,
                ClientMsg::Hello {
                    protocol,
                    name,
                    mods,
                },
            ) => {
                if protocol != PROTOCOL {
                    self.send(id, &ServerMsg::Error(version_mismatch(protocol)));
                    self.drop_conn(id);
                    return;
                }
                if !self.password_fits(id) {
                    return;
                }
                if let Some(e) = self.mods_mismatch(mods.as_deref()) {
                    self.send(id, &ServerMsg::Error(e));
                    self.drop_conn(id);
                    return;
                }
                let name = name.trim().to_string();
                if name.is_empty() {
                    self.send(id, &ServerMsg::Error("пустое имя".into()));
                    return;
                }
                if let Some(e) = self.party_full(&name) {
                    self.send(id, &ServerMsg::Error(e));
                    self.drop_conn(id);
                    return;
                }
                if self.arcade.as_ref().is_some_and(|l| {
                    l.disconnected
                        .iter()
                        .any(|p| self.world.players.get(p).is_some_and(|v| v.name == name))
                }) && let Some(c) = self.conns.get_mut(&id)
                {
                    c.after_arcade = Some(Box::new(ClientMsg::Hello {
                        protocol,
                        name,
                        mods,
                    }));
                    // Бой идёт до 10 минут: без слова это похоже на зависание.
                    self.send(id, &ServerMsg::EntryWait(self.entry_wait()));
                    return;
                }
                if !self.ranger_known(&name)
                    && let Some(e) = self.newcomer_ban(id)
                {
                    self.send(id, &ServerMsg::Error(e.into()));
                    self.drop_conn(id);
                    return;
                }
                let player = self.world.join(&name);
                if let Some(c) = self.conns.get_mut(&id) {
                    c.player = Some(player);
                }
                // Его бой из сохранения — снова в очередь, если корабль ещё там.
                if let Some(ship) = self.world.players.get(&player).map(|v| v.ship) {
                    let own = self.late.take_of(ship);
                    self.world.battles_back(&own);
                    self.late_battles();
                }
                // Отладка `--debug-hull`: корпус этого игрока — столько очков, один раз.
                if self.debug_hull.as_ref().is_some_and(|(n, _)| *n == name)
                    && let Some((_, hp)) = self.debug_hull.take()
                {
                    let ship = self.world.players.get(&player).map(|p| p.ship);
                    if let Some(h) = ship
                        .and_then(|s| self.world.ships.get_mut(&s))
                        .and_then(|s| {
                            s.gear
                                .equipment
                                .iter_mut()
                                .find(|i| i.kind == mv_world::speed::HULL)
                        })
                    {
                        h.hp = hp;
                        warn!("отладка: корпус «{name}» — {hp} очков (--debug-hull)");
                    }
                }
                // Первый вошедший — хозяин партии.
                self.flow.login(&name);
                if let Some(h) = &self.hub
                    && let Ok(mut st) = h.status.lock()
                {
                    st.owner = self.flow.owner_name().map(str::to_string);
                }
                // Окна скриптов игрока — заново новому подключению (`send_script_asks`).
                self.modal_sent.retain(|_, a| a.player != player);
                self.held_asked.remove(&player);
                info!("вошёл «{name}» — игрок {player} (подключение {id})");
                let online = self.online();
                let is_on = |p: PlayerId| online.contains(&p);
                if let Some(mut snapshot) = views::snapshot(&self.world, player, &is_on) {
                    self.waiting_base.replace(None);
                    let films = self.history_for(id, player, &mut snapshot);
                    // Созвездия, которые клиент уже знает: итог суток шлёт их, только если изменились (протокол 130).
                    self.consts_sent
                        .insert(player, snapshot.constellations.clone());
                    let open = (snapshot.resume_station, snapshot.resume_gov);
                    // Боты читают зеркало сразу по Welcome. Ближайшее Waiting
                    // может быть отложено из-за предыдущего входа.
                    self.mirror();
                    // Хаб отвечает на запросы списка в другом потоке. После
                    // Welcome в карточке уже должен быть виден вошедший игрок.
                    let _ = self.hub_tick();
                    if let Some(buf) = self.welcome(snapshot)
                        && let Some(c) = self.conns.get(&id)
                    {
                        c.tx.send(buf);
                    }
                    films.send();
                    self.send_open(player, open);
                }
                self.send(id, &self.chat_state());
                // Непрочитанные скрипты игры и модов — каждому вошедшему, в журнал чата не идут.
                for text in &self.world.bad_scripts {
                    let line = mv_proto::ChatLine {
                        from: None,
                        name: String::new(),
                        text: text.clone(),
                        items: Vec::new(),
                    };
                    self.send(id, &ServerMsg::Chat(line));
                }
                self.send_transit(player);
                // Вошёл хозяин боя, который вёл его один, или последний, кто в нём бился.
                if self.robot_alone() {
                    self.robot_orphan();
                }
                // Загрузка посреди диалога тоже восстанавливает участников до первого экрана.
                if self.world.tq_active() && !self.quest_on {
                    self.quest_on = true;
                    self.quest_begin();
                }
                self.quest_presence();
                // Идущий квест.
                // Севший — экран своего тюремного квеста, остальные — общего.
                if self.world.in_prison_quest(player) {
                    let q = self
                        .world
                        .with_prison(player, |w| views::quest_screen(w))
                        .flatten();
                    if let Some(q) = q {
                        self.send_prison_screen(player, q);
                    }
                } else if let Some(mut q) = views::quest_screen(&self.world) {
                    q.voters = self.quest_voters.clone().unwrap_or_default();
                    self.send_player(player, &ServerMsg::Quest(Box::new(q)));
                }
                // Предложения войти, на которые он не успел ответить до обрыва.
                for a in self.join_ask.iter().chain(&self.quest_ask) {
                    let open = a.asked.contains(&player)
                        && !a.yes.contains(&player)
                        && !a.no.contains(&player);
                    if open {
                        self.send_offer(player, a, true);
                    }
                }
                // Сохранение посреди дней квеста: экран без ответов, дальше его ведёт только сервер.
                if self.world.tq_paused() {
                    self.quest_step();
                }
                self.broadcast_waiting();
                // Вошедший — у компьютера: партия, которую закрывали, живёт дальше.
                self.away_check();
                self.fallen_check();
            }
            Event::Msg(id, ClientMsg::Transit { trip, action }) => {
                if let Some(player) = self.conns.get(&id).and_then(|c| c.player) {
                    self.transit_command(player, trip, action);
                }
            }
            Event::Msg(
                id,
                ClientMsg::ArcadeInput {
                    battle,
                    tick,
                    input,
                },
            ) => {
                let player = self.conns.get(&id).and_then(|c| c.player);
                if let (Some(p), Some(live)) = (player, self.arcade.as_mut())
                    && live.start.battle == battle
                    && !live.disconnected.contains(&p)
                {
                    // Выход — только просьба: зажатые клавиши она не меняет.
                    if input.quit {
                        if live.leave(p) {
                            info!(
                                "бой аркады {battle}: игрок {p} закончил бой после победы на такте {}",
                                live.step
                            );
                        }
                        return;
                    }
                    let input = mv_proto::ArcadeInput {
                        quit: false,
                        rearm: None,
                        keller: None,
                        cheat: None,
                        ..input
                    };
                    live.push(p, tick, input);
                }
            }
            Event::Msg(id, ClientMsg::ArcadeLoaded(battle)) => {
                if let Some(p) = self.conns.get(&id).and_then(|c| c.player)
                    && let Some(live) = self.arcade.as_mut()
                    && live.start.battle == battle
                {
                    live.loading.remove(&p);
                }
            }
            // Вопрос о выходе поверх боя.
            Event::Msg(id, ClientMsg::ArcadeAsk { battle, open }) => {
                let player = self.conns.get(&id).and_then(|c| c.player);
                if let (Some(p), Some(live)) = (player, self.arcade.as_mut())
                    && live.start.battle == battle
                    && live.start.participants.contains(&p)
                    && !live.disconnected.contains(&p)
                {
                    if open {
                        live.asking.insert(p);
                    } else {
                        live.asking.remove(&p);
                    }
                }
            }
            // Экран корабля в бою аркады: только участник, не после итога.
            Event::Msg(id, ClientMsg::ArcadeShip { battle, open }) => {
                let player = self.conns.get(&id).and_then(|c| c.player);
                if self.arcade.is_none() && let Some(p) = player {
                    self.transit_ship(p, battle, open);
                    return;
                }
                let Some(p) = player.filter(|p| {
                    self.arcade.as_ref().is_some_and(|l| {
                        l.start.battle == battle
                            && l.start.participants.contains(p)
                            && !l.disconnected.contains(p)
                            // Закрыть можно и после конца боя: он ждёт именно этого.
                            && !(open && l.over())
                    })
                }) else {
                    return;
                };
                if open {
                    let Some(ship) = self.world.players.get(&p).map(|x| x.ship) else {
                        return;
                    };
                    let Some(live) = self
                        .arcade
                        .as_mut()
                        .filter(|l| !l.ship_open.contains(&p) && l.player_hp(p) > 0)
                    else {
                        return;
                    };
                    live.ship_open.insert(p);
                    live.keep_hull(&self.world, ship);
                    let hp = live.world_hp(&self.world, p, live.player_hp(p));
                    self.world.arcade_ship_screen(ship, Some(hp));
                    info!(
                        "бой аркады {battle}: экран корабля у игрока {p} на такте {}, корпус {hp}",
                        live.step
                    );
                    if let Some(me) = views::me_view(&self.world, p) {
                        self.send_me(p, me);
                    }
                } else {
                    self.arcade_ship_close(p);
                }
            }
            Event::Msg(
                id,
                ClientMsg::RobotResult {
                    battle,
                    code,
                    stats,
                },
            ) => {
                let player = self.conns.get(&id).and_then(|c| c.player);
                let Some((_, s)) = self.robot.as_ref() else {
                    return;
                };
                if s.battle != battle {
                    return;
                }
                if let Some(p) = player
                    && code == 0
                    && (s.net.as_ref().is_some_and(|n| n.watchers.contains(&p))
                        || self.robot_votes.get(&p).is_some_and(|v| v.0 == -1))
                {
                    // Не вошёл в комнату или закрыл окно зрителя. Голоса бойца у него нет.
                    if let Some(vote) = self.robot_votes.get_mut(&p) {
                        vote.0 = 0;
                    }
                    if let Some((_, start)) = &mut self.robot
                        && let Some(net) = &mut start.net
                    {
                        net.watchers.retain(|&id| id != p);
                    }
                    self.broadcast_waiting();
                    self.check_ready();
                } else if s.net.as_ref().is_some_and(|n| n.pvp) {
                    if let Some(p) = player {
                        self.robot_vote(p, code, stats);
                    }
                } else if Some(s.owner) == player {
                    if self.robot_owner_out(code, stats) {
                        self.broadcast_waiting();
                        self.check_ready();
                    } else {
                        self.finish_robot(code, stats);
                    }
                } else if let Some(p) = player
                    && (s.net.as_ref())
                        .is_some_and(|n| n.players.contains(&p) || n.watchers.contains(&p))
                {
                    // Итог окна гостя общего боя — запасной: применяется, только если хозяин итога не получит.
                    info!("планетарный бой {battle}: итог окна гостя (игрок {p}) — код {code}");
                    self.robot_votes.insert(p, (code.max(0), stats));
                    // «Выход» из меню боя (1) — не итог: остальные ещё бьются.
                    if matches!(code, 2..=4) {
                        self.robot_guest = Some((battle, p, code, stats));
                    }
                    self.robot_orphan();
                    if self.robot.is_some() {
                        // Закрывший окно — снова в основной игре.
                        self.broadcast_waiting();
                        self.check_ready();
                    }
                }
            }
            Event::Msg(id, ClientMsg::RobotSeats { battle, humans }) => {
                if let Some(p) = self.conns.get(&id).and_then(|c| c.player)
                    && let Some((_, s)) = &self.robot
                    && s.battle == battle
                    && let Some(n) = &s.net
                    && !n.pvp && !n.matrixnet.is_empty()
                    && n.players.iter().take(ROBOT_SEATS).any(|&id| id == p)
                    && !self.robot_votes.contains_key(&p)
                    && (1..=n.players.len().min(ROBOT_SEATS)).contains(&usize::from(humans))
                {
                    self.robot_seats.entry(p).or_insert(humans);
                }
            }
            Event::Msg(id, ClientMsg::RobotOn { battle }) => {
                if let Some(p) = self.conns.get(&id).and_then(|c| c.player) {
                    self.robot_on(p, battle);
                }
            }
            // Участие по желанию: ответ на предложение войти.
            Event::Msg(id, ClientMsg::JoinAnswer { id: ask, join }) => {
                if let Some(p) = self.conns.get(&id).and_then(|c| c.player) {
                    self.join_answer(p, ask, join);
                }
            }
            // Чат партии: строка игрока — всем игрокам в игре.
            Event::Msg(id, ClientMsg::Chat { text, items }) => {
                let now = Instant::now().into_std();
                let Some(c) = self.conns.get_mut(&id) else {
                    return;
                };
                if let Some(player) = c.player
                    && c.pace.chat.take(now)
                {
                    self.chat(player, &text, items);
                }
            }
            // Профиль вошедшего: список полученных — по нему, затем отложенные события.
            Event::Msg(id, ClientMsg::Profile { got }) => {
                let Some(player) = self.conns.get(&id).and_then(|c| c.player) else {
                    return;
                };
                let ship = self.world.players.get(&player).map(|p| p.ship);
                if let (Some(sid), Some(got)) = (ship, got) {
                    self.world.ach_sync(sid, &got);
                    if let Some(me) = views::me_view(&self.world, player) {
                        self.send_me(player, me);
                    }
                }
                self.send_held_achievements(player);
            }
            // Непрерывные ходы: пауза — любой игрок, имя поставившего — всем.
            Event::Msg(id, ClientMsg::Pause(on)) => {
                let Some(player) = self.conns.get(&id).and_then(|c| c.player) else {
                    return;
                };
                let name = self
                    .world
                    .players
                    .get(&player)
                    .map_or_else(|| format!("#{player}"), |p| p.name.clone());
                let now = Instant::now();
                let changed = if on {
                    self.flow.pause(&name, now)
                } else {
                    self.flow.resume(now)
                };
                if changed {
                    info!(
                        "непрерывные ходы: {} — {name}",
                        if on { "пауза" } else { "пуск" }
                    );
                    // Новое состояние — до суток, которые пуск может начать сразу.
                    self.flow_broadcast();
                }
                self.check_ready();
            }
            // Скорость — только хозяин партии; прочим ползунок показывает её без выбора.
            Event::Msg(id, ClientMsg::DaySpeed(speed)) => {
                let Some(player) = self.conns.get(&id).and_then(|c| c.player) else {
                    return;
                };
                if self.flow_state().owner != Some(player) {
                    info!("скорость ходов от игрока {player}, не хозяина партии, — мимо");
                    return;
                }
                if self.flow.set_speed(speed, Instant::now()) {
                    info!("непрерывные ходы: скорость {:?}", self.flow.speed);
                    self.flow_broadcast();
                }
                self.check_ready();
            }
            // Плёнку суток игрок взял в показ — следующие сутки его больше не ждут.
            Event::Msg(id, ClientMsg::Sky { star, images }) => {
                if let Some(player) = self.conns.get(&id).and_then(|c| c.player) {
                    self.set_sky(player, star, &images);
                }
            }
            Event::Msg(id, ClientMsg::FilmDone { day }) => {
                let Some(player) = self.conns.get(&id).and_then(|c| c.player) else {
                    return;
                };
                self.flow.film_done(player, day);
                self.check_ready();
            }
            // Связь для табло (протокол 109): ответ — метка клиента и таблица пингов игроков с подключением.
            Event::Msg(id, ClientMsg::Ping { t, rtt, idle }) => {
                let now = std::time::Instant::now();
                let mut resumed = None;
                if let Some(c) = self.conns.get_mut(&id) {
                    if c.silence().as_millis() > PING_QUIET_MS {
                        resumed = c.player;
                    }
                    c.rtt = rtt;
                    c.ping_at = Some(now);
                    if let Some(ms) = idle {
                        c.seen.report(ms);
                    }
                }
                if let Some(player) = resumed {
                    self.send_held_achievements(player);
                }
                self.away_check();
                self.fallen_check();
                let rows = self
                    .conns
                    .values()
                    .filter_map(|c| {
                        let player = c.player?;
                        let quiet = c.ping_at.map_or(0, |a| now.duration_since(a).as_millis());
                        Some(mv_proto::PingRow {
                            player,
                            rtt: c.rtt,
                            quiet_ms: if quiet > PING_QUIET_MS {
                                quiet.min(u32::MAX as u128) as u32
                            } else {
                                0
                            },
                            away_s: self.away_secs(player),
                        })
                    })
                    .collect();
                self.send(id, &ServerMsg::Pong { t, rows });
            }
            // Рейтинг рейнджеров: меняются только лица рейнджеров без портрета.
            Event::Msg(id, ClientMsg::Rating) => {
                let Some(player) = self.conns.get(&id).and_then(|c| c.player) else {
                    self.send(id, &ServerMsg::Error("сначала Hello".into()));
                    return;
                };
                // Портреты выдающихся берутся при открытии — по порядку торговец, воин, пират; в виде они — торговец, пират, воин. Раскрытая строка — своя, лицо у неё есть.
                let v = views::rating_view(&self.world, player);
                let mut set = false;
                for k in [0, 2, 1] {
                    let ship = v.outstanding[k];
                    if ship != 0 {
                        set |= self.world.rating_face(player, ship);
                    }
                }
                let v = if set {
                    views::rating_view(&self.world, player)
                } else {
                    v
                };
                self.send(id, &ServerMsg::Rating(Box::new(v)));
            }
            Event::Msg(id, ClientMsg::RatingFace(ship)) => {
                let Some(player) = self.conns.get(&id).and_then(|c| c.player) else {
                    self.send(id, &ServerMsg::Error("сначала Hello".into()));
                    return;
                };
                if self.world.rating_face(player, ship) {
                    let v = views::rating_view(&self.world, player);
                    self.send(id, &ServerMsg::Rating(Box::new(v)));
                }
            }
            Event::Msg(id, ClientMsg::Path(t)) => {
                let conn = self.conns.get(&id);
                let actual = conn.is_some_and(|c| c.actual_paths);
                let Some(player) = conn.and_then(|c| c.player) else {
                    self.send(id, &ServerMsg::Error("сначала Hello".into()));
                    return;
                };
                let mut path = |ship| {
                    let p = views::ship_path(&mut self.world, player, ship, actual);
                    ServerMsg::ShipPath(Box::new(p))
                };
                let msg = match t {
                    PathTarget::Own => path(None),
                    PathTarget::Ship(s) => path(Some(s)),
                    PathTarget::Asteroid(a) => ServerMsg::AsteroidPath(Box::new(
                        views::asteroid_path(&self.world, player, a),
                    )),
                };
                self.send(id, &msg);
            }
            // «Отображение траекторий» клиента: помнит подключение, мир не трогает.
            Event::Msg(id, ClientMsg::ActualPaths(on)) => {
                if let Some(c) = self.conns.get_mut(&id) {
                    c.actual_paths = on;
                }
            }
            // Поиск инфоцентра: выдача — спросившему; удачный стоит 3 cr. из казны
            // партии — новый кошелёк всем в сети.
            Event::Msg(id, ClientMsg::Search(q)) => {
                let Some(player) = self.conns.get(&id).and_then(|c| c.player) else {
                    self.send(id, &ServerMsg::Error("сначала Hello".into()));
                    return;
                };
                let wq = mv_world::search::SearchQuery {
                    cat: q.cat,
                    text: q.text,
                    fields: q.fields,
                    pressed: q.pressed,
                    limit: q.limit,
                };
                let r = self.world.info_search(player, &wq);
                info!(
                    "поиск игрока {player}: категория {}, исход {}, записей {}",
                    wq.cat,
                    r.outcome,
                    r.entries.len()
                );
                let entries = r
                    .entries
                    .into_iter()
                    .map(|e| mv_proto::SearchEntry {
                        kind: e.kind,
                        title: e.title,
                        text: e.text,
                        graph: e.graph,
                        size: e.size,
                        emblem: e.emblem,
                        goods: e.goods,
                        slots: e.slots.map(|(c, forsage)| mv_proto::SlotsInfo {
                            tank: c.gear[0],
                            engine: c.gear[1],
                            radar: c.gear[2],
                            scanner: c.gear[3],
                            droid: c.gear[4],
                            hook: c.gear[5],
                            defense: c.gear[6],
                            weapons: c.weapons,
                            artifacts: c.artifacts,
                            forsage,
                        }),
                    })
                    .collect();
                self.send(
                    id,
                    &ServerMsg::SearchResult {
                        outcome: r.outcome,
                        entries,
                    },
                );
                if r.outcome == mv_proto::SEARCH_FOUND {
                    for p in self.online() {
                        if let Some(me) = views::me_view(&self.world, p) {
                            self.send_me(p, me);
                        }
                    }
                }
            }
            Event::Msg(id, msg @ (ClientMsg::Save { .. } | ClientMsg::QuickSave { .. } | ClientMsg::SaveWithView { .. } | ClientMsg::QuickSaveWithView { .. })) => {
                let Some(player) = self.conns.get(&id).and_then(|c| c.player) else {
                    self.send(id, &ServerMsg::Error("сначала Hello".into()));
                    return;
                };
                let view = match &msg {
                    ClientMsg::SaveWithView { view, .. } | ClientMsg::QuickSaveWithView { view, .. } => Some(*view),
                    _ => None,
                };
                // Папка сервера — папка хозяина: заменять в ней файлы может только он.
                let guest = self.hub.is_none() && !self.at_home(id);
                let busy = self.hub.is_some()
                    && !self.conns.get_mut(&id).is_some_and(|c| c.pace.saves.take());
                let (name, done) = match msg {
                    // Идущий бой в сохранение не попадает.
                    _ if self.battle_on() => (String::new(), Err(BATTLE_NO_SAVE.to_string())),
                    _ if busy => (String::new(), Err("слишком часто: подождите несколько секунд".into())),
                    ClientMsg::QuickSave { .. } | ClientMsg::QuickSaveWithView { .. } if guest => {
                        let who = self.world.players.get(&player).map(|p| p.name.clone());
                        let name = format!("Быстрое — {}", who.unwrap_or_default());
                        let r = self.save(player, &name, Some(&name), SaveKind::Manual, view);
                        (name, r)
                    }
                    ClientMsg::QuickSave { slots } | ClientMsg::QuickSaveWithView { slots, .. } => {
                        (mv_proto::quick_name(1), self.quick_save(player, slots, view))
                    }
                    ClientMsg::Save { name, replace } | ClientMsg::SaveWithView { name, replace, .. } => {
                        let replace = replace.filter(|_| !guest);
                        let r = self.save(player, &name, replace.as_deref(), SaveKind::Manual, view);
                        (name, r)
                    }
                    _ => return,
                };
                let msg = match done {
                    Ok(file) => ServerMsg::Saved { file, error: None },
                    Err(e) => {
                        warn!("сохранение «{}»: {e}", hub::line(&name, 100));
                        ServerMsg::Saved {
                            file: String::new(),
                            error: Some(e),
                        }
                    }
                };
                self.send(id, &msg);
            }
            // Игрок выходит сам: сохранение ему вдогонку, партия дальше без него. Связь закроется, когда
            // очередь его подключения опустеет.
            Event::Msg(id, ClientMsg::Leave) => {
                // Бой, который он вёл один, кончается с ним: это не обрыв связи, ждать некого.
                let player = self.conns.get(&id).and_then(|c| c.player);
                let own = (self.robot.as_ref())
                    .filter(|(_, s)| Some(s.owner) == player)
                    .map(|(_, s)| s.battle);
                if self.robot.is_some() {
                    self.robot_left.extend(player);
                }
                if self.robot_alone() && own.is_some() && !self.robot_guests() {
                    self.finish_robot(0, [0; 6]);
                }
                self.leave_save(id);
                // Погибший вышел сам: ждать его незачем.
                if let Some(p) = player.filter(|p| !self.alive(*p)) {
                    self.fallen_out.insert(p, Instant::now());
                }
                self.on_event(Event::Gone(id, None));
                self.fallen_check();
            }
            // Отчёт об ошибке: сохранение на этот миг — только просившему.
            Event::Msg(id, ClientMsg::BugSave) => {
                let Some(player) = self.conns.get(&id).and_then(|c| c.player) else {
                    self.send(id, &ServerMsg::Error("сначала Hello".into()));
                    return;
                };
                let often = self.hub.is_some()
                    && !self.conns.get_mut(&id).is_some_and(|c| c.pace.bugs.take());
                let made = if often {
                    Err("слишком часто: подождите минуту".into())
                } else {
                    self.bug_save(player)
                };
                let msg = match made {
                    Ok(gz) => {
                        info!("сохранение для отчёта об ошибке: {} КБ (игрок {player})", gz.len() / 1024);
                        ServerMsg::BugSave { gz, error: None }
                    }
                    Err(e) => {
                        warn!("сохранение для отчёта об ошибке: {e}");
                        ServerMsg::BugSave {
                            gz: vec![],
                            error: Some(e),
                        }
                    }
                };
                self.send(id, &msg);
            }
            // Отчёты об ошибках принимает хаб; сервер партии — отказ словами.
            Event::Msg(id, ClientMsg::BugReport { .. } | ClientMsg::BugChunk(_)) => {
                self.send(
                    id,
                    &ServerMsg::Error("этот сервер не принимает отчёты об ошибках".into()),
                );
                self.drop_conn(id);
            }
            Event::Msg(id, ClientMsg::Readiness { turn, ready, no_flight }) => {
                if turn != self.turn_serial {
                    self.send(id, &ServerMsg::CommandResult {
                        ok: false,
                        reason: Some("Ход уже завершён.".into()),
                        reject: Some(mv_proto::RejectCode::TurnPassed),
                    });
                    self.broadcast_waiting();
                } else {
                    let cmd = if ready && no_flight { Cmd::ReadyNoFlight } else { Cmd::Ready(ready) };
                    self.on_event(Event::Msg(id, ClientMsg::Command(cmd)));
                }
            }
            Event::Msg(id, ClientMsg::Command(cmd)) => {
                let Some(player) = self.conns.get(&id).and_then(|c| c.player) else {
                    self.send(id, &ServerMsg::Error("сначала Hello".into()));
                    return;
                };
                // Ответ на окно разговора — только на то, что стоит сейчас: в непрерывных ходах щелчок по старому окну
                // стал бы «да» вымогателю, которого игрок ещё не видел.
                let cmd = match cmd {
                    Cmd::WindowAnswer { mark, id: answer } => {
                        let now = views::hail_info(&self.world, player);
                        if now.is_none_or(|h| h.mark() != mark) {
                            self.window_changed(id, player);
                            return;
                        }
                        answer.map_or(Cmd::ShipTalkClose, |id| Cmd::HailAnswer { id })
                    }
                    cmd => cmd,
                };
                // Темп плёнки клиента (протокол 93) — сервер помнит у подключения, мир не трогает.
                if let Cmd::FilmSpeed { speed, days } = cmd {
                    if let Some(c) = self.conns.get_mut(&id) {
                        c.film_speed = speed.min(3);
                        if days > 0 {
                            c.film_days = usize::from(days.min(100));
                        }
                    }
                    self.send(
                        id,
                        &ServerMsg::CommandResult {
                            ok: true,
                            reason: None,
                            reject: None,
                        },
                    );
                    return;
                }
                // Настройки клиента для `GetGameOptions` (протокол 137) — у корабля игрока, ход не двигают. Пределы —
                // от мусора: 2000 ключей, 256 знаков.
                if let Cmd::GameOptions { res, opts } = cmd {
                    if let Some(ship) = self.world.players.get(&player).map(|p| p.ship) {
                        let cut = |s: String| s.chars().take(256).collect::<String>();
                        let opts = opts
                            .into_iter()
                            .take(2000)
                            .map(|(k, v)| (cut(k), cut(v)))
                            .collect();
                        self.world.set_game_options(ship, mv_world::GameOptions { res, opts });
                    }
                    self.send(
                        id,
                        &ServerMsg::CommandResult {
                            ok: true,
                            reason: None,
                            reject: None,
                        },
                    );
                    return;
                }
                if let Cmd::Cheat(call) = cmd {
                    self.cheat_cmd(id, player, call);
                    return;
                }
                // Порядок полосы трюма (протокол 182) — для сохранений, ход не двигает. Предел — от мусора.
                let closed_ship = self.arcade.as_ref().is_some_and(|l| l.fights(&player) && !l.ship_open.contains(&player));
                if !closed_ship && let Cmd::HoldOrder(mut cells) = cmd {
                    cells.truncate(2000);
                    self.world.set_hold_order(player, &cells);
                    self.send(
                        id,
                        &ServerMsg::CommandResult {
                            ok: true,
                            reason: None,
                            reject: None,
                        },
                    );
                    return;
                }
                if let Cmd::ScriptAnswer { id: HELD_ASK, answer } = &cmd {
                    self.held_answer(player, answer);
                    return;
                }
                // Ответ на окно скрипта команды (протокол 124): мир повторяет команду, которая окно открыла, — рассылка
                // как после неё; итога команды ответ не шлёт (клиент его не ждёт).
                let answer = matches!(cmd, Cmd::ScriptAnswer { .. });
                // Чужой или уже закрытый вопрос: команду хозяина окна не трогать.
                if let Cmd::ScriptAnswer { id: wid, .. } = &cmd {
                    let ship = self.world.players.get(&player).map(|p| p.ship);
                    let mut waits = self.world.modal.waits.iter();
                    if !waits.any(|w| w.id == *wid && Some(w.ship) == ship) {
                        tracing::debug!("ответ игрока {player} на вопрос {wid}: такого у него нет");
                        return;
                    }
                }
                let orig = match &cmd {
                    Cmd::ScriptAnswer { id: wid, .. } => self.modal_cmds.remove(wid),
                    _ => None,
                };
                let wire = orig.is_some().then(|| cmd.clone());
                let cmd = orig.unwrap_or(cmd);
                // При выходе из магазина мода заново срабатывает третий блок
                // мостика. Отдаём реплику и после ответа на FormChange().
                let bridge_return = matches!(cmd, Cmd::Form { form: mv_proto::form::SHOP, open: false })
                    && self.world.players.get(&player).is_some_and(|p| self.world.bridge_shop(p.ship).is_some());
                let modal_before = self.world.modal_last_id();
                let treasury = self.world.treasury;
                // Находки общие: взятое одним меняет оценку и у соседей по планете.
                let grades: Vec<_> = (self.online().into_iter())
                    .filter_map(|p| Some((p, views::wild_grade(&self.world, p)?)))
                    .collect();
                let storage = views::storage_mark(&self.world);
                let stock = matches!(cmd, Cmd::TalkAnswer { .. })
                    .then(|| views::station_stock(&self.world, player)).flatten();
                let talking = self.world.ship_talking(player);
                let video_before = self.world.video_player();
                // Повтор своего же голоса за тот же ответ мира не меняет — экран квеста заново не рассылается.
                let prisoner = self.world.in_prison_quest(player);
                let same_vote = matches!(cmd, Cmd::QuestVote { id, .. }
                    if if prisoner {
                        self.world.prison_runs.get(&player).and_then(|r| r.votes.get(&player)) == Some(&id)
                    } else {
                        self.world.tq_view().and_then(|r| r.votes.get(&player)) == Some(&id)
                    });
                let ended = self.world.ai.game_end.is_some();
                // Первое открытие экрана планеты — глобальный запуск скриптов: после него — `Me`.
                let first_open = self.world.planet_unseen(player)
                    && matches!(
                        cmd,
                        Cmd::Form {
                            form: mv_proto::form::PLANET,
                            open: true,
                        }
                    );
                // «Преследование» до команды: выстрел по станции снимает его, даже когда отказан «вне дальности», — клиенту вид игрока и путь заново.
                let pursuit = |w: &mv_world::World| {
                    w.players
                        .get(&player)
                        .and_then(|p| w.follow_targets.get(&p.ship).copied())
                };
                let pursued = pursuit(&self.world);
                // Выбор комплектации — без ожидающих боёв аркады игрока: заявки мира, очередь
                // сервера и идущий бой. Так же вживление модуля в предмет трюма и заправка бака в трюме: заявки мира проверяет мир, очередь сервера и бой — здесь.
                // Пока бой не остановлен открытием экрана корабля, нельзя менять его снаряжение
                // даже косвенно.
                let locked = closed_ship && (views::is_planet_command(&cmd) || matches!(cmd,
                    Cmd::HoldOrder(_) | Cmd::ShipForm { .. } | Cmd::ComplSave { .. }))
                    || self.arcade_waits(player)
                    && (matches!(cmd, Cmd::ComplPick { .. })
                        || self.world.arcade_locks(player, &views::command(&cmd)));
                let script_log_start = self.world.script_log.cursor();
                self.tell_presence();
                if matches!(cmd, Cmd::Respawn) && self.world.death_reload_of(player) {
                    self.send(
                        id,
                        &ServerMsg::CommandResult {
                            ok: true,
                            reason: None,
                            reject: None,
                        },
                    );
                    self.rollback(player);
                    return;
                }
                // Свой бой правительства ещё доигрывают напарники — за новым приходить после его итога.
                let taken = matches!(cmd, Cmd::RobotTake { .. }) && self.robot_taken(player);
                let queued = matches!(cmd, Cmd::RobotTake { .. }) && self.world.players.get(&player)
                    .is_some_and(|v| self.world.robot_calls.iter().any(|c| c.owner == v.ship));
                let r = if locked {
                    Err(mv_world::Reject::InHyper)
                } else if taken || queued {
                    Err(mv_world::Reject::NoQuest)
                } else if let Some(e) =
                    views::stale(&self.world, player, wire.as_ref().unwrap_or(&cmd))
                {
                    Err(e)
                } else {
                    self.world
                        .apply(player, &views::command(wire.as_ref().unwrap_or(&cmd)))
                };
                if let Some(f) = self.hooks.after_cmd {
                    f(&mut self.world);
                }
                if let Cmd::UiCode {
                    form, node, kind, ..
                } = &cmd
                {
                    tracing::debug!(player, form, node, kind, "script_ui");
                }
                for line in self.world.script_log.since(script_log_start) {
                    tracing::debug!(player, "script_ui: {line}");
                }
                let ok = r.is_ok();
                let err = r.err();
                if ok && matches!(cmd,Cmd::UseItem{..}) && self.world.script_ui.iter().any(|(_,e)| matches!(e,mv_world::modal::ScriptUi::ShipFilm{..}|mv_world::modal::ScriptUi::UseNote{..})) {
                    self.send_script_ui();
                }
                if ok && matches!(cmd, Cmd::HailAnswer { .. }) {
                    self.mirror();
                }
                if !answer {
                    self.send(
                        id,
                        &ServerMsg::CommandResult {
                            ok,
                            reason: err.as_ref().map(|e| {
                                if queued {
                                    "Заявка на планетарный бой уже принята.".into()
                                } else if taken {
                                    "Прошлый ваш бой ещё не кончен: его доигрывают напарники.".into()
                                } else {
                                    e.to_string()
                                }
                            }),
                            reject: if queued { Some(mv_proto::RejectCode::RobotQueued) } else { err.as_ref().map(views::reject_code) },
                        },
                    );
                }
                // Команда ждёт ответа на окно скрипта: мир как до неё, рассылка — после ответа.
                let waits: Vec<u64> = self
                    .world
                    .modal
                    .waits
                    .iter()
                    .filter(|w| {
                        w.id > modal_before && matches!(w.unit, mv_world::modal::Unit::Cmd(..))
                    })
                    .map(|w| w.id)
                    .collect();
                if !waits.is_empty() {
                    for w in waits {
                        self.modal_cmds.insert(w, cmd.clone());
                    }
                    // Скрипт показывает чужой корабль (`FormChange('Ship', x)`): вид с ним — до самого вопроса.
                    let shown = (self.world.players.get(&player))
                        .and_then(|p| self.world.script_shown_ship(p.ship))
                        .is_some();
                    if shown && let Some(me) = views::me_view(&self.world, player) {
                        self.send_me(player, me);
                    }
                    return;
                }
                if answer && wire.is_none() {
                    // Строка `SUDO` ждала окна скрипта: код доработал с ответом.
                    self.cheat_done();
                    return;
                }
                // Ответ правительства — самому игроку, до `Me`.
                let talk = self
                    .world
                    .players
                    .get(&player)
                    .and_then(|p| p.talk.as_ref());
                if let Some(t) = talk.filter(|_| ok && views::is_gov_command(&cmd)) {
                    self.send_gov(player, t);
                    if matches!(cmd, Cmd::GovMenu) {
                        self.send_gov_lines(player, t);
                    }
                }
                // Разговор на станции — самому игроку; после `GovOpen` — разговор скрипта в
                // правительстве, если привязанный к планете диалог поставил реплику.
                if ok
                    && (views::is_talk_command(&cmd) || matches!(cmd, Cmd::GovOpen) || bridge_return && !self.world.modal.asking())
                    && let Some(t) = self
                        .world
                        .players
                        .get(&player)
                        .and_then(|p| p.station.as_ref())
                        .filter(|t| t.planet.is_some() || !matches!(cmd, Cmd::GovOpen))
                {
                    // Сборка меню правительства сдала задание: текст сдачи — до разговора.
                    if matches!(cmd, Cmd::TalkAnswer { .. })
                        && let Some(p) = self.world.players.get(&player)
                        && p.talk_handed
                        && let Some(g) = &p.talk
                    {
                        self.send_gov(player, g);
                    }
                    let mut view = views::talk_view(&self.world, t);
                    // Звук ответа (протокол 115): ставит мир на этот ответ.
                    view.sound = self
                        .world
                        .players
                        .get(&player)
                        .and_then(|p| p.talk_sound.clone());
                    // Экран выбора лица: цены смены подданства этого игрока.
                    if view.exit.as_deref() == Some(mv_world::talk::FACE_EXIT)
                        && let Some(p) = self.world.players.get(&player)
                    {
                        view.nation_prices = self.world.nation_prices(p.ship).to_vec();
                    }
                    self.send_player(player, &ServerMsg::Talk(Box::new(view)));
                    self.world.bridge_sent(player);
                }
                // Отказ стыковки меняет приказ на «лететь в точку» — вид игрока и путь заново.
                let turned_away = matches!(cmd, Cmd::Dock { .. })
                    && matches!(
                        err,
                        Some(
                            mv_world::Reject::LandingCancelScript
                                | mv_world::Reject::LandingCancelPirate
                                | mv_world::Reject::LandingCancelWar
                        )
                    );
                let pursuit_changed = pursued != pursuit(&self.world);
                if ok || turned_away || pursuit_changed {
                    let stored = storage != views::storage_mark(&self.world);
                    let shop = stock.filter(|before| Some(before) != views::station_stock(&self.world, player).as_ref()).map(|s| s.0);
                    self.after_command(player, &cmd, self.world.treasury != treasury, stored, shop);
                } else if matches!(err, Some(mv_world::Reject::NoItem))
                    && let Some(me) = views::me_view(&self.world, player)
                {
                    self.send_me(player, me);
                }
                // Оценка клада — в описании звезды: окно «о планете» не ждёт суток.
                for (p, grade) in grades {
                    if views::wild_grade(&self.world, p) != Some(grade) {
                        self.send_map(p);
                    }
                }
                if !ok && matches!(cmd, Cmd::GovBail { .. } | Cmd::GovBribe) {
                    self.refresh_gov(player);
                } else if ok && matches!(cmd, Cmd::GovBail { .. }) {
                    self.refresh_governments(Some(player));
                }
                if matches!(cmd, Cmd::GovBuyMap { .. }) {
                    if ok {
                        self.map_bought(player);
                    } else {
                        self.send_gov_map(player);
                    }
                }
                // Экран сканера: вид корабля цели.
                if ok
                    && let Cmd::Scan { target } | Cmd::ScanRight { target } = cmd
                    && let Some(me) = self.world.players.get(&player).map(|p| p.ship)
                    && let Some(v) = (self.world)
                        .with_garrison(me, target, |w| views::scan_view(w, player, target))
                {
                    self.send_player(player, &ServerMsg::Scan(Box::new(v)));
                }
                if ok
                    && let Cmd::Form {
                        form: mv_proto::form::INFO_CENTER,
                        open: true,
                    } = cmd
                    && self
                        .world
                        .players
                        .get(&player)
                        .and_then(|p| self.world.ships.get(&p.ship))
                        .is_some_and(|s| s.planet.is_none() && s.docked.is_none())
                {
                    self.send_player(player, &ServerMsg::News(views::news_info(&self.world)));
                }
                if let Some(part) = views::journal_part(&self.world, player, &cmd) {
                    if ok {
                        self.send_player(player, &part);
                    }
                } else if views::is_journal_command(&cmd)
                    && (self.conns.get_mut(&id)).is_none_or(|c| c.journal.take())
                {
                    let j = Arc::new(views::journal_view(&self.world, player));
                    for c in self.conns.values().filter(|c| c.player == Some(player)) {
                        c.tx.send_journal(Arc::clone(&j));
                    }
                }
                // Предсказанный путь своего корабля после приказа движения.
                // Отказанный прыжок снимает прежний приказ — пути больше нет.
                if ok && views::is_move_command(&cmd)
                    || turned_away
                    || pursuit_changed
                    || !ok && matches!(cmd, Cmd::Jump { .. })
                {
                    let actual = self.conns.get(&id).is_some_and(|c| c.actual_paths);
                    let path = views::ship_path(&mut self.world, player, None, actual);
                    self.send_player(player, &ServerMsg::ShipPath(Box::new(path)));
                }
                // После ответа на оклик — следующий ждущий, если есть.
                if ok && !talking && matches!(cmd, Cmd::HailAnswer { .. }) {
                    self.send_hail(player);
                }
                // Разговор с кораблём (протокол 29): следующий экран или конец, затем ждущие оклики.
                if ok && views::is_ship_talk_command(&cmd, talking) {
                    if !self.world.ship_talking(player) {
                        self.send_player(player, &ServerMsg::HailClose);
                    }
                    self.send_hail(player);
                }
                self.exchange_news((ok && views::is_ship_talk_command(&cmd, talking)).then_some(player));
                if ok && !same_vote && prisoner && matches!(cmd, Cmd::QuestVote { .. }) {
                    self.prison_step(player);
                } else if ok && !same_vote && matches!(cmd, Cmd::QuestRun | Cmd::QuestVote { .. }) {
                    self.quest_step();
                }
                // Арест, залог, гибель в тюрьме: тюремные квесты севших.
                if ok && let Cmd::GovBail{ship,..}=cmd
                    && let Some(free)=self.world.players.values().find(|q|q.ship==ship)
                    && let Some(payer)=self.world.players.get(&player){
                    self.system_line(format!("{} внёс залог. {} на свободе.",payer.name,free.name));
                }
                self.sync_prisons();
                // Ролик заявки: ждёт игрока не в сети — итог 3; после итога или конца игры — `Me` всем
                // (конец игры общий); новый ролик — `Me` его игроку (заявку мог поставить чужой разговор).
                let dropped = self.video_offline();
                let video_now = self.world.video_player();
                if dropped
                    || (ok && matches!(cmd, Cmd::VideoDone { .. }))
                    || (!ended && self.world.ai.game_end.is_some())
                {
                    self.me_all();
                } else {
                    let video = video_now.filter(|q| video_before != Some(*q));
                    for q in video.into_iter().chain((ok && first_open).then_some(player)) {
                        if let Some(me) = views::me_view(&self.world, q) {
                            self.send_me(q, me);
                        }
                    }
                }
                // Квест скрипта, начатый кодом разговора, — экран всем.
                if self.world.take_tq_new() {
                    self.quest_step();
                }
                // «Я берусь» за планетарный бой — бой сразу (протокол 35).
                self.start_requests();
                self.check_ready();
                self.broadcast_waiting();
            }
        }
    }

    /// Закрыть подключение `id` после отказа или ответа — с тем же разбором, что при обрыве: иначе бой, квест и ход ждали
    /// бы игрока, которого уже нет.
    fn drop_conn(&mut self, id: ConnId) {
        self.handle_event(Event::Gone(id, None));
    }

    /// Почему новому рейнджеру с подключения `id` нельзя в партию: их слишком много или с одного адреса — подряд.
    fn newcomer_ban(&mut self, id: ConnId) -> Option<&'static str> {
        if self.world.players.len() >= RANGERS_MAX {
            return Some(
                "В этой партии слишком много рейнджеров - войдите тем, который в ней уже есть.",
            );
        }
        let ip = (self.conns.get(&id)?.addr).and_then(|a| addrs::key(a.ip()))?;
        let (most, every) = NEWCOMERS;
        let pace =
            (self.newcomers.entry(ip)).or_insert_with(|| turn_save::Bucket::new(most, every));
        (!pace.take())
            .then_some("С вашего адреса слишком много новых рейнджеров - подождите минуту.")
    }

    /// Чего ждёт вернувшийся участник боя аркады: кто ещё в бою.
    fn entry_wait(&self) -> String {
        let live = self.arcade.as_ref();
        let names: Vec<&str> = (live.iter())
            .flat_map(|l| (l.start.participants.iter()).filter(|p| !l.disconnected.contains(p)))
            .filter_map(|p| Some(self.world.players.get(p)?.name.as_str()))
            .collect();
        if names.is_empty() {
            "Ваш бой ещё идёт: корабль ведёт автопилот. Вы войдёте в партию, как только он закончится.".into()
        } else {
            format!(
                "Ваш бой ещё идёт, в нём {}. Вы войдёте в партию, как только он закончится.",
                names.join(", ")
            )
        }
    }

    /// Рейнджер с именем `name` в партии есть: игрок или свободный корабль сейва.
    fn ranger_known(&self, name: &str) -> bool {
        self.world.players.values().any(|p| p.name == name)
            || self.world.free_ship_named(name).is_some()
    }

    /// Подключение игрока с именем `name`.
    fn conn_named(&self, name: &str) -> Option<ConnId> {
        let named = |p: PlayerId| self.world.players.get(&p).is_some_and(|v| v.name == name);
        (self.conns.iter())
            .find(|(_, c)| c.player.is_some_and(named))
            .map(|(&id, _)| id)
    }

    fn password_ok(&self, id: ConnId) -> bool {
        let sent = self.conns.get(&id).and_then(|c| c.password.as_deref());
        self.password.is_empty() || sent == Some(self.password.as_str())
    }

    /// Подходит ли пароль подключения `id`; нет — отказ [`ServerMsg::PasswordNeeded`], подключение закрыто.
    fn password_fits(&mut self, id: ConnId) -> bool {
        if self.password_ok(id) {
            return true;
        }
        let wrong = (self.conns.get(&id)).is_some_and(|c| c.password.is_some());
        info!(
            "подключение {id}: {}",
            if wrong {
                "пароль партии не подошёл"
            } else {
                "нужен пароль партии"
            }
        );
        self.send(id, &ServerMsg::PasswordNeeded { wrong });
        self.drop_conn(id);
        false
    }

    /// Новый пароль партии от хозяина: вошедшие остаются, следующим нужен он.
    fn party_lock(&mut self, id: ConnId, password: &str) {
        let Some(player) = self.conns.get(&id).and_then(|c| c.player) else {
            return;
        };
        let name = (self.world.players.get(&player)).map_or("", |p| p.name.as_str());
        if self.ownerless || !self.flow.is_owner(name) {
            info!("пароль партии от игрока {player}, не хозяина партии, — мимо");
            return;
        }
        let password = password.trim();
        if password == self.password {
            return;
        }
        let text = if password.is_empty() {
            "Вход в партию снова свободный."
        } else {
            "Хозяин закрыл вход в партию паролем."
        };
        info!("{text}");
        self.password = password.to_string();
        let line = mv_proto::ChatLine {
            from: None,
            name: String::new(),
            text: text.into(),
            items: Vec::new(),
        };
        self.send_in_game(&ServerMsg::Chat(line));
    }

    /// Чит-код: только сам хозяин партии; условие кода проверяет мир.
    fn cheat_cmd(&mut self, id: ConnId, player: PlayerId, call: mv_core::cheat::Call) {
        let word = (mv_core::cheat::CODES.get(usize::from(call.code))).map_or("", |c| c.word);
        let name = (self.world.players.get(&player)).map_or(String::new(), |p| p.name.clone());
        let refuse = cheat_refusal(
            word,
            self.flow.is_owner(&name),
            self.hub.is_some(),
            self.ownerless,
        );
        if let Some(text) = refuse {
            info!("чит-код {word} от игрока {player}: {text}");
            let line = mv_proto::ChatLine {
                from: None,
                name: String::new(),
                text: text.into(),
                items: Vec::new(),
            };
            self.send_player(player, &ServerMsg::Chat(line));
        }
        let fight = (self.arcade.as_ref())
            .filter(|l| l.fights(&player) && !l.over())
            .map(|l| match l.start.keller {
                Some(_) => mv_world::cheat::InArcade::Keller,
                None => mv_world::cheat::InArcade::Fight,
            });
        // `WIN` — не посреди боя, чьим бы он ни был.
        let busy = word == "WIN" && (self.battle_on() || self.transit.is_some());
        let r = if refuse.is_some() || busy {
            Err(mv_world::Reject::CheatMiss)
        } else {
            let clock = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos() ^ d.as_secs() as u32);
            self.world.ai.sys_rng ^= clock;
            self.tell_presence();
            let arcade = fight;
            self.world
                .apply(player, &mv_world::Command::Cheat { call, arcade })
        };
        self.send(
            id,
            &ServerMsg::CommandResult {
                ok: r.is_ok(),
                reason: r.as_ref().err().map(|e| e.to_string()),
                reject: r.as_ref().err().map(views::reject_code),
            },
        );
        if r.is_ok() {
            self.cheat_done();
        }
    }

    /// Чит-код доработал: рассылка и то, что он мог начать.
    fn cheat_done(&mut self) {
        if self.cheat_tell() {
            self.start_requests();
            self.check_ready();
            self.broadcast_waiting();
        }
    }

    /// Чит-код сработал: окно — тому, кто ввёл, строка чата — всем, мир заново — всем в сети (экраны не меняются). Кто
    /// ответил на окно строки `SUDO` — он сам или сервер за него, — не важно.
    fn cheat_tell(&mut self) -> bool {
        let Some(out) = self.world.cheat_out.take() else {
            return false;
        };
        let Some(player) = self.player_of(out.ship) else {
            return false;
        };
        let word = mv_core::cheat::CODES[usize::from(out.code)].word;
        let total = self.world.ai.protection.cheat_points;
        info!("чит-код {word} от игрока {player}: всего очков {total}");
        let (god, ammo) = self.world.arcade_modes();
        if let Some(live) = self.arcade.as_mut().filter(|l| !l.over()) {
            let who = if live.start.participants.contains(&player) {
                player
            } else {
                live.start.owner
            };
            live.cheat(
                who,
                mv_proto::ArcadeCheat {
                    boom: out.arcade_boom,
                    god,
                    ammo,
                },
            );
        }
        self.mirror();
        self.me_all();
        self.send_maps();
        self.send_stars_now();
        self.send_player(
            player,
            &ServerMsg::Cheated {
                code: out.code,
                total,
                window: out.window,
                lines: out.lines,
            },
        );
        if self.online().len() > 1 {
            let name = (self.world.players.get(&player)).map_or(String::new(), |p| p.name.clone());
            self.system_line(format!("{name}: чит-код {word}."));
        }
        true
    }

    /// Звезда каждого игрока в сети заново, «стоящей» плёнкой: мир сменился между сутками (чит-код).
    fn send_stars_now(&self) {
        let w = &self.world;
        for p in self.online() {
            let Some(ship) = w.players.get(&p).and_then(|x| w.ships.get(&x.ship)) else {
                continue;
            };
            if !w.stars.contains_key(&ship.star) {
                continue;
            }
            let mut star = views::star_view(w, ship.star, [], &BTreeMap::new());
            views::add_cards(&mut star, w, ship.id);
            let mark = views::items_mark(w, ship.star);
            self.items_sent.borrow_mut().insert(p, (ship.star, mark));
            let msg = ServerMsg::StarNow {
                star: Box::new(star),
                film: Box::new(views::still_film(w, ship.star)),
            };
            self.send_player(p, &msg);
        }
    }

    /// Карта галактики заново всем в сети.
    fn send_maps(&mut self) {
        for p in self.online() {
            self.send_map(p);
        }
    }

    /// Карта галактики игроку `p` по карте его корабля.
    fn send_map(&mut self, p: PlayerId) {
        let Some(ship) = self.world.players.get(&p).map(|x| x.ship) else {
            return;
        };
        let constellations = views::constellations_info(&self.world, Some(ship));
        self.consts_sent.insert(p, constellations.clone());
        let stars = views::stars_info(&self.world, Some(ship));
        self.send_player(
            p,
            &ServerMsg::StarMap {
                stars,
                constellations,
            },
        );
    }

    /// Игрок купил карту сектора: карта галактики сразу — ему, при общих картах всем в сети; напарникам на
    /// планетах — новое предложение их правительств.
    fn map_bought(&mut self, buyer: PlayerId) {
        for p in self.online() {
            if p == buyer || !self.world.private_maps {
                self.send_map(p);
            }
            if p != buyer {
                self.send_gov_map(p);
            }
        }
    }

    /// Что правительство планеты, на которой сидит игрок, предлагает ему по «купить карту» сейчас.
    fn refresh_gov(&self, player: PlayerId) {
        let w = &self.world;
        let Some(planet) = w
            .players
            .get(&player)
            .and_then(|p| w.ships.get(&p.ship)?.planet)
        else {
            return;
        };
        let gov = mv_proto::GovView {
            planet,
            bribe: views::bribe_info(w, player, planet),
            map: views::map_info(w, player, planet),
            prisoners: views::prisoners_info(w, player, planet),
            no_quest: !w.quest_answer(planet),
            handed: None,
            reply: None,
            greeting: None,
            ceremony: None,
            prison: None,
        };
        self.send_player(player, &ServerMsg::Gov(Box::new(gov)));
    }

    fn refresh_governments(&self, except: Option<PlayerId>) {
        for player in self.online() {
            if Some(player) != except
                && self
                    .world
                    .players
                    .get(&player)
                    .is_some_and(|pl| pl.talk.is_some())
            {
                self.refresh_gov(player);
            }
        }
    }

    fn send_gov_map(&self, player: PlayerId) {
        let ship = self.world.players.get(&player).map(|p| p.ship);
        if let Some(planet) = ship.and_then(|s| self.world.ships.get(&s)?.planet) {
            let map = views::map_info(&self.world, player, planet);
            self.send_player(player, &ServerMsg::GovMap(map));
        }
    }

    /// После принятой команды: на планете или у станции — `Me` игроку и людям в сети на том же месте (у них изменились
    /// остатки рынка и магазина, склад места); после команды склада при общем складе — всем людям в сети;
    /// после атаки, её отмены и воскрешения — `Me` самому игроку.
    /// Изменение одной лишь общей казны у напарника передаём коротким сообщением.
    fn after_command(
        &self,
        player: PlayerId,
        cmd: &Cmd,
        paid: bool,
        stored: bool,
        shop: Option<mv_world::ShipId>,
    ) {
        let planet = views::is_planet_command(cmd) || views::is_gov_command(cmd);
        // Разговор с кораблём меняет деньги и трюм (торговля, «мир», «плати», напарник) — тоже `Me`.
        let ship_talk = views::is_ship_talk_command(cmd, true);
        // Разговор станции меняет деньги (взнос, починка) и открывает экран корабля станции.
        let talk = views::is_talk_command(cmd);
        if !paid
            && !stored
            && !planet
            && !ship_talk
            && !talk
            && !views::is_aim_command(cmd)
            && !views::is_keys_command(cmd)
            // Приказ движения снимает преследование и следование: без `Me` клиент менял бы приказ «по кругу» у корабля, на
            // который приказа уже нет.
            && !views::is_move_command(cmd)
            // «+» навыка меняет навыки и свободный опыт: без `Me` подъём был виден только после суток.
            && !matches!(cmd, Cmd::Respawn | Cmd::RaiseSkill { .. })
            // Порядок и число видимых наград: без `Me` полоса прежняя до следующих суток.
            && !matches!(cmd, Cmd::RewardsSwap { .. } | Cmd::RewardsVisible { .. })
            // Код нажатия может изменить журнал (CustomEther), в том числе после
            // ответа на ListBox. Обновляем Me после завершения всей команды.
            && !matches!(cmd, Cmd::UiCode { kind: mv_core::ml::PRESS, .. })
            // Подсветка целей и своя цель отвечают через `Me`; прочие события экранов — только
            // при кодах действий: код мог поменять данные игрока.
            && !matches!(cmd, Cmd::Usability { .. } | Cmd::CustomTarget { .. })
            && !(self.world.act_ready()
                && matches!(
                    cmd,
                    Cmd::Form { .. } | Cmd::ShipForm { .. } | Cmd::ScanClose { .. } | Cmd::Card { .. }
                ))
        {
            return;
        }
        let w = &self.world;
        // Me обновляет трюм, но не добавляет корабли в звезду. Показываем выпуск всем
        // наблюдателям в этой системе, без перезагрузки клиента и без смены экрана.
        if let Cmd::UseItem { id, .. } = cmd
            && let Some(owner) = w.players.get(&player).and_then(|p| w.ships.get(&p.ship))
            && let Some(drone) = w.ships_in_star(owner.star).find(|s| {
                s.in_space()
                    && s.ai.drone.as_ref().is_some_and(|d| {
                        d.master == owner.id && d.item.as_ref().is_some_and(|it| it.id == *id)
                    })
            })
        {
            for p in self.online() {
                if let Some(me) = w.players.get(&p).and_then(|p| w.ships.get(&p.ship))
                    && me.star == drone.star
                {
                    self.send_player(p, &views::drone_released(w, me.id, drone));
                }
            }
        }
        // Воскрешение: корабль уже у центра рейнджеров, а клиент после суток гибели показывает звезду гибели (`film_star`)
        // — весь вид заново, как при входе: звезда центра, камера на корабле, разговор станции.
        if matches!(cmd, Cmd::Respawn) {
            let online = self.online();
            let is_on = |p: PlayerId| online.contains(&p);
            if let Some(mut snapshot) = views::snapshot(w, player, &is_on) {
                self.waiting_base.replace(None);
                let films = self.history_of(player, &mut snapshot);
                let open = (snapshot.resume_station, snapshot.resume_gov);
                if let Some(buf) = self.welcome(snapshot) {
                    self.send_player_buf(player, buf);
                    films.into_iter().for_each(Films::send);
                }
                self.send_open(player, open);
                return;
            }
        }
        // Место игрока: планета или станция, к которой он пристыкован.
        let at = |p: &PlayerId| {
            w.players
                .get(p)
                .and_then(|pl| w.ships.get(&pl.ship))
                .and_then(|s| {
                    s.planet
                        .map(|id| (0u8, id))
                        .or(s.docked.map(|id| (1u8, id)))
                })
        };
        let here = at(&player);
        // Общий склад: склад места и страница «Собственность вне корабля» — у всей партии, где бы кто ни
        // стоял.
        let shared_store = stored;
        // Общие зонды: снятый или переставленный зонд может быть чужим — хозяину обновить его страницы.
        let shared_store = shared_store || (!w.private_probes && views::is_probe_command(cmd));
        for p in self.online() {
            let local = planet && here.is_some() && at(&p) == here;
            if p == player || shared_store || local || shop.is_some_and(|s| at(&p) == Some((1, s)))
            {
                if let Some(mut me) = views::me_view(w, p) {
                    me.usability_reply = p == player && matches!(cmd, Cmd::Usability { .. });
                    self.send_me(p, me);
                }
            } else if paid && let Some(s) = w.players.get(&p).and_then(|pl| w.ships.get(&pl.ship)) {
                self.send_player(
                    p,
                    &ServerMsg::Wallet {
                        money: s.ai.money,
                        debt: w.debt_of(p),
                    },
                );
            }
        }
    }

    /// Ролик заявки скрипта ждёт игрока не в сети — итог 3 сразу, и так для следующих роликов того же
    /// игрока; `true` — хоть один снят.
    fn video_offline(&mut self) -> bool {
        let online = self.online();
        let mut dropped = false;
        for _ in 0..64 {
            match self.world.video_player() {
                Some(p) if !online.contains(&p) => {
                    info!("ролик заявки: игрока {p} нет в сети — итог 3");
                    self.world.video_drop();
                    dropped = true;
                }
                _ => break,
            }
        }
        dropped
    }

    /// `Me` всем игрокам в сети.
    fn me_all(&self) {
        for p in self.online() {
            if let Some(me) = views::me_view(&self.world, p) {
                self.send_me(p, me);
            }
        }
    }

    /// Шаг квеста: подсчёт голосов игроков в сети, дни квеста — полными сутками мира, экран всем.
    /// Ответ правительства `t` — игроку `player`: вид с взяткой, картой и задержанными.
    fn send_gov(&self, player: PlayerId, t: &mv_world::gov::GovTalk) {
        let mut gov = views::gov_view(&self.world, player, t);
        gov.bribe = views::bribe_info(&self.world, player, t.planet);
        gov.map = views::map_info(&self.world, player, t.planet);
        gov.prisoners = views::prisoners_info(&self.world, player, t.planet);
        self.send_player(player, &ServerMsg::Gov(Box::new(gov)));
        // Отказ — меню правительства собрано заново с третьим блоком: новые вставки вслед.
        if matches!(t.talk, Some(mv_world::gov::Talk::Refuse(_))) && t.prison.is_none() {
            self.send_gov_lines(player, t);
        }
    }

    /// Строки вставок скриптов (или разговор скрипта) заново собранного меню правительства.
    fn send_gov_lines(&self, player: PlayerId, t: &mv_world::gov::GovTalk) {
        if let Some(st) = (self.world.players.get(&player))
            .and_then(|p| p.station.as_ref())
            .filter(|s| s.planet == Some(t.planet))
        {
            let view = views::talk_view(&self.world, st);
            self.send_player(player, &ServerMsg::Talk(Box::new(view)));
        }
    }

    /// Оставшиеся дни квеста [`Self::quest_left`] (отнимает их [`Self::run_day`]); прошли — квест продолжается с места
    /// `Days`. `false` — посреди суток открылось окно скрипта: остаток — после ответа ([`Self::quest_resume`]).
    fn quest_days(&mut self) -> bool {
        while self.quest_left.is_some_and(|n| n > 0) {
            if !self.run_day() {
                return false;
            }
        }
        self.quest_left = None;
        self.world.tq_after_days();
        true
    }

    /// Квест, у которого в сети не осталось участников, держал бы бои и квесты скриптов всей партии: он ждёт своего
    /// игрока в стороне. Слот свободен — квест вернувшегося идёт дальше.
    fn quest_presence(&mut self) {
        if self.quest_left.is_some() {
            return;
        }
        // Погибший участник к квесту вернётся живым, отошедший — когда тронет мышь: список тот же, по которому квест
        // уходит в сторону, иначе он возвращался бы тут же.
        let mut here = self.here();
        here.retain(|p| self.alive(*p));
        if self.world.tq_active()
            && !self.online().is_empty()
            && self.quest_voters_online().is_empty()
            && self.world.tq_park()
        {
            info!("текстовый квест: участников в сети нет — ждёт их возвращения");
            self.quest_voters = None;
            self.quest_on = false;
            self.close_ask(true);
            self.quest_due.close();
            self.send_quest(&mv_proto::QuestScreen {
                closed: true,
                ..Default::default()
            });
            self.start_requests();
        }
        if !self.world.tq_active() && self.world.tq_unpark(&here) {
            self.quest_step();
        }
    }

    /// Окно скрипта, прервавшее дни квеста, закрыто: остаток дней и дальше сам квест.
    fn quest_resume(&mut self) {
        if self.quest_left.is_some() && !self.world.modal_waiting() && self.quest_days() {
            self.quest_step();
        }
    }

    /// Квест поменял казну `was` не командой: новый кошелёк — всем, иначе товарищи видят потраченное.
    fn wallet_news(&self, was: Option<i64>) {
        let w = &self.world;
        if w.private_treasury || w.treasury == was {
            return;
        }
        for p in self.online() {
            if let Some(s) = w.players.get(&p).and_then(|x| w.ships.get(&x.ship)) {
                let (money, debt) = (s.ai.money, w.debt_of(p));
                self.send_player(p, &ServerMsg::Wallet { money, debt });
            }
        }
    }

    fn quest_step(&mut self) {
        let treasury = self.world.treasury;
        // Квест начался (взят игроком или начат скриптом) — участники по правилам хоста.
        if self.world.tq_active() && !self.quest_on {
            self.quest_on = true;
            self.quest_begin();
        }
        // Дни квеста ещё не прошли (окно скрипта ждёт ответа): голоса — потом, продолжит [`Self::quest_days`].
        if self.quest_left.is_some() {
            return;
        }
        let was = self.world.tq_active();
        // Сутки квеста — на месте `Days`: исполнитель там стоит, пока мир их не отработает; дни бывают и
        // у старта, до первого голоса.
        loop {
            loop {
                let days = self.world.tq_take_days();
                if days == 0 {
                    // Дней не осталось, а квест стоит: файл записан посреди них.
                    if self.world.tq_paused() {
                        self.world.tq_after_days();
                        continue;
                    }
                    break;
                }
                // Игроки в основной игре — дни квеста внутри него: сутки идут своим ходом.
                if self.main_game().is_empty() {
                    self.quest_left = Some(days);
                    if !self.quest_days() {
                        return;
                    }
                } else {
                    self.world.tq_after_days();
                }
            }
            let voters = self.quest_voters_online();
            // Ответ — когда проголосовали все или абсолютным большинством.
            if !self
                .world
                .tq_resolve_by(&voters, self.battle_pvp().quest_majority)
            {
                break;
            }
        }
        if !self.world.tq_active() {
            self.quest_voters = None;
            self.quest_on = false;
            self.close_ask(true);
        }
        self.wallet_news(treasury);
        let screen = views::quest_screen(&self.world).or_else(|| {
            was.then(|| mv_proto::QuestScreen {
                closed: true,
                ..Default::default()
            })
        });
        match screen {
            // Квест идёт — экран в конце пачки событий ([`Party::flush_quest`]).
            Some(q) if !q.closed => {
                self.quest_due.request();
            }
            Some(q) => {
                self.quest_due.close();
                self.send_quest(&q);
                // Задание сдано или провалено: без нового вида карточка планеты предлагала бы «Выполнить» снова, а сервер
                // отвечал отказом.
                self.me_all();
            }
            None => {}
        }
        // Чей-то бой ждал конца квеста, а кончиться он мог и без команды: участник вышел или отошёл.
        if was && !self.world.tq_active() {
            self.start_requests();
        }
    }

    /// Обмен между игроками: окно тем, у кого оно сменилось не их командой (`acted` своё уже получил), после
    /// состоявшегося — новый трюм и строка чата обоим, что отдано и что получено.
    fn exchange_news(&mut self, acted: Option<PlayerId>) {
        let line = |text: String| mv_proto::ChatLine {
            from: None,
            name: String::new(),
            text,
            items: Vec::new(),
        };
        for p in self.world.take_exchange_news() {
            if acted == Some(p) {
                continue;
            }
            if !self.world.ship_talking(p) {
                self.send_player(p, &ServerMsg::HailClose);
            }
            self.send_hail(p);
            // Окно запроса видно только в космосе, а игрок мог смотреть свой корабль или карту.
            if let Some(name) = self.world.exchange_asker(p) {
                let text = format!("{name} предлагает вам обмен.");
                self.send_player(p, &ServerMsg::Chat(line(text)));
            }
        }
        for (p, text) in self.world.take_peace_told() {
            self.send_player(p, &ServerMsg::Chat(line(text)));
        }
        for e in self.world.take_exchanged() {
            // «3 ед.» и «500 кр.» уже кончаются точкой.
            let what = |s: &String| match s.trim_end_matches('.') {
                "" => "ничего".to_string(),
                s => s.to_string(),
            };
            for (k, p) in e.who.into_iter().enumerate() {
                if acted != Some(p)
                    && let Some(me) = views::me_view(&self.world, p)
                {
                    self.send_me(p, me);
                }
                let other = self.world.players.get(&e.who[1 - k]);
                let text = format!(
                    "Обмен с игроком {}. Отдано: {}. Получено: {}.",
                    other.map_or("", |p| p.name.as_str()),
                    what(&e.gave[k]),
                    what(&e.gave[1 - k])
                );
                self.send_player(p, &ServerMsg::Chat(line(text)));
                self.send_player(p, &ServerMsg::ExchangeDone);
            }
        }
    }

    /// Окна, на которое ответил игрок, больше нет: отказ без слов и нынешнее окно, если оно есть.
    fn window_changed(&mut self, id: ConnId, player: PlayerId) {
        self.send(
            id,
            &ServerMsg::CommandResult {
                ok: false,
                reason: Some("окно разговора уже другое".into()),
                reject: Some(mv_proto::RejectCode::WindowChanged),
            },
        );
        match views::hail_info(&self.world, player) {
            Some(h) => self.send(id, &ServerMsg::Hail(Box::new(h))),
            None => self.send(id, &ServerMsg::HailClose),
        }
    }

    /// Самый ранний оклик ИИ, ждущий ответа игрока, — ему (протокол 25).
    fn send_hail(&self, player: PlayerId) {
        if let Some(h) = views::hail_info(&self.world, player)
            && (h.kind == 4 || !self.battle_on() || !self.battle_players().contains(&player))
        {
            self.send_player(player, &ServerMsg::Hail(Box::new(h)));
        }
    }

    /// Миру — кто в сети и кто занят боем или квестом.
    fn tell_presence(&mut self) {
        let online = self.online();
        self.world.set_online(&online);
        let busy = if self.activity_on() {
            self.activity_players()
        } else {
            Vec::new()
        };
        self.world.set_busy(&busy);
    }

    /// Таймер хода прерывает и обмены: обоим строка чата — и при обычных ходах, где окна закрыли бы сутки.
    fn exchanges_timeout(&mut self) {
        for p in self.world.exchanges_timeout() {
            let line = mv_proto::ChatLine {
                from: None,
                name: String::new(),
                text: "Время хода вышло — обмен прерван.".into(),
                items: Vec::new(),
            };
            self.send_player(p, &ServerMsg::Chat(line));
        }
        self.exchange_news(None);
    }

    /// Все в сети готовы — день; кто-то готов и есть таймер — завести таймер.
    fn check_ready(&mut self) {
        self.quest_presence();
        let _ = self.sync_timer();
        self.tell_presence();
        self.exchange_news(None);
        // Партия останавливающегося сервера уже записана: сутки больше не идут.
        if self.stopping.is_some() {
            return;
        }
        if self.waiting_for_return() {
            self.deadline = None;
            self.auto_at = None;
            return;
        }
        if self.game_over() {
            self.deadline = None;
            return;
        }
        if self.flow.on {
            self.flow_check();
            return;
        }
        // Идёт активность (бой, квест) — сутки ждут её конца, если только в основной игре нет игроков:
        // тогда ход — по их готовности и таймеру.
        if self.auto_at.is_some() {
            return;
        }
        let online = if self.activity_on() {
            self.main_game()
        } else {
            self.here()
        };
        if online.is_empty() {
            self.deadline = None;
            return;
        }
        let joining = self.joining_here();
        // Все готовы; двое и больше только в перелёте — ждут явного конца хода (`World::day_ready`).
        if !joining && self.world.day_ready(&online) {
            // Кто в перелёте, досматривает прошлые сутки: напарник, жмущий «конец хода» подряд, не оставит его в прошлом. Проснёмся по [`Self::auto_at`].
            if let Some(t) = self.film_until.filter(|t| *t > Instant::now())
                && !self.flying(&online).is_empty()
            {
                self.auto_at = Some(t);
                return;
            }
            self.run_day();
        } else {
            self.arm_timer(&online, 0);
        }
    }

    /// Кто из `players` летит без нажатий «конец хода» — в перелёте или вместе со станцией.
    fn flying(&self, players: &[PlayerId]) -> Vec<PlayerId> {
        let soft = |p: &&PlayerId| {
            (self.world.players.get(p))
                .is_some_and(|x| !x.ready && (x.auto || self.world.wb_riding(x.ship)))
        };
        players.iter().filter(soft).copied().collect()
    }

    /// Штраф «Игра окончена»: погибший вышел из партии или отошёл, не нажав «Далее», — откат сразу, за него. Иначе остальные играли бы без сохранений, а его «Далее» потом отменило бы всё. Связь оборвалась — его ждут
    /// [`FALLEN_LINK`]. Играть некому — откат подождёт.
    fn fallen_check(&mut self) {
        let online = self.online();
        self.fallen_out.retain(|p, _| !online.contains(p));
        if !fallen(&self.world) {
            self.fallen_out.clear();
            return;
        }
        let now = Instant::now();
        let dead: Vec<PlayerId> = (self.world.players.keys().copied())
            .filter(|p| self.world.death_reload_of(*p))
            .collect();
        let mut due = None;
        for p in dead {
            let late = if online.contains(&p) {
                self.away.contains(&p)
            } else {
                *self.fallen_out.entry(p).or_insert(now + FALLEN_LINK) <= now
            };
            due = due.or(late.then_some(p));
        }
        let playing = (online.iter()).any(|p| self.alive(*p) && !self.away.contains(p));
        if let Some(p) = due.filter(|_| playing) {
            info!("погибший игрок {p} вышел или отошёл — откат партии без него");
            self.rollback(p);
        }
    }

    /// Разговор Келлера в бою — хозяину боя, а нет его — наследнику
    /// ([`arcade::Live::keller_heir`]); итог — кому.
    fn keller_ask(&mut self) -> PlayerId {
        let Some(l) = self.arcade.as_mut() else {
            return 0;
        };
        let owner = l.start.owner;
        let away = l.disconnected.contains(&owner) || l.away.contains(&owner);
        let p = (away.then(|| l.keller_heir(&self.world)).flatten()).unwrap_or(owner);
        l.keller_asker = p;
        if self.world.keller_arcade_talk(p) {
            info!("бой аркады: разговор Келлера у игрока {p}");
            self.send_hail(p);
        }
        p
    }

    /// Таймер хода — с первого готового из `players`; `film` — сколько ещё идёт плёнка суток, мс.
    fn arm_timer(&mut self, players: &[PlayerId], film: u64) {
        let ready = |p: &PlayerId| {
            (self.world.players.get(p))
                .is_some_and(|pl| pl.dead.is_none() && self.world.player_ready(pl))
        };
        if self.deadline.is_none()
            && let Some(ms) = self.settings.turn_timer_ms
            && players.iter().any(ready)
        {
            self.deadline = Some(Instant::now() + Duration::from_millis(ms + film));
        }
    }

    /// Последняя плёнка истории полётов — во вход, прежние — следом, как
    /// сохранения: десятки суток по медленной связи держали бы вход минутами.
    fn history_for(
        &self,
        id: ConnId,
        player: PlayerId,
        snapshot: &mut mv_proto::Snapshot,
    ) -> Films {
        let films = self.film_hist.get(&player).cloned().unwrap_or_default();
        snapshot.history = films.last().cloned().into_iter().collect();
        let to = self.conns.get(&id).map(|c| c.tx.clone());
        Films {
            films,
            to: to.map(|tx| (tx.new_history(), tx)),
        }
    }

    /// То же — каждому подключению игрока `player`.
    fn history_of(&self, player: PlayerId, snapshot: &mut mv_proto::Snapshot) -> Vec<Films> {
        let ids: Vec<ConnId> = (self.conns.iter())
            .filter(|(_, c)| c.player == Some(player))
            .map(|(&id, _)| id)
            .collect();
        (ids.into_iter())
            .map(|id| self.history_for(id, player, snapshot))
            .collect()
    }

    /// Кадр входа.
    fn welcome(&self, mut snapshot: mv_proto::Snapshot) -> Option<Vec<u8>> {
        // Новое подключение не знает ничего: тексты сообщений — здесь целиком, дальше — номерами.
        let player = snapshot.me.player;
        if let Ok(mut t) = self.texts_sent.lock() {
            t.remove(&player);
        }
        slim(&self.texts_sent, player, &mut snapshot.me);
        let star = (snapshot.star.id, snapshot.star.holes.clone());
        let msg = ServerMsg::Welcome {
            turn: self.turn_serial,
            private_treasury: self.world.private_treasury,
            private_storage: self.world.private_storage,
            private_maps: self.world.private_maps,
            private_survey: self.world.private_survey,
            private_probes: self.world.private_probes,
            private_clan_side: self.world.private_clan_side,
            private_clan_story: self.world.private_clan_story,
            battle_pvp: self.battle_pvp(),
            max_players: self.max_players,
            settings: self.settings.clone(),
            snapshot,
            flow: self.flow_state(),
        };
        let buf = encode(&msg)
            .inspect_err(|e| warn!("вход игрока: {e}"))
            .ok()?;
        let mark = views::items_mark(&self.world, star.0);
        self.items_sent.borrow_mut().insert(player, (star.0, mark));
        self.holes_sent.borrow_mut().insert(player, star);
        Some(buf)
    }

    /// Где игрок остановился — вслед за входом: разговор станции и правительства (`open` — признаки слепка `resume_station`
    /// и `resume_gov`), мостик и оклик ИИ, ждущий ответа. Без них сервер ждал бы ответа на окно,
    /// которого у игрока нет.
    fn send_open(&self, player: PlayerId, (station, gov): (bool, bool)) {
        // Продолжение с той же реплики. Повтор открытия меняет состояние задания и ГПСЧ.
        let Some(pl) = self.world.players.get(&player) else {
            return;
        };
        let mut overlay = None;
        if gov && let Some(t) = &pl.talk {
            self.send_gov(player, t);
            if t.prison.is_some() || !matches!(t.talk, Some(mv_world::gov::Talk::Refuse(_))) {
                overlay = Some(t.planet);
            }
        }
        if let Some(t) = &pl.station
            && (station || (overlay.is_some() && t.planet == overlay))
        {
            let view = views::talk_view(&self.world, t);
            self.send_player(player, &ServerMsg::Talk(Box::new(view)));
        }
        self.send_bridge(player);
        self.send_hail(player);
        if let Some(&other) = self.robot_wait.get(&player) {
            self.send_player(player, &ServerMsg::RobotQueued(Some(other)));
        }
    }

    /// Вход целиком одному игроку (как после «Далее» на экране гибели): звезда корабля, камера на корабле.
    fn welcome_player(&mut self, player: PlayerId) {
        let online = self.online();
        let is_on = |p: PlayerId| online.contains(&p);
        if let Some(mut snapshot) = views::snapshot(&self.world, player, &is_on) {
            self.waiting_base.replace(None);
            // Вход после отката: созвездия, которые клиент знает, — эти.
            self.consts_sent
                .insert(player, snapshot.constellations.clone());
            let films = self.history_of(player, &mut snapshot);
            let open = (snapshot.resume_station, snapshot.resume_gov);
            if let Some(buf) = self.welcome(snapshot) {
                self.send_player_buf(player, buf);
                films.into_iter().for_each(Films::send);
            }
            self.send_open(player, open);
        }
    }

    fn rollback(&mut self, dead: PlayerId) {
        self.finish_turn_save();
        let Some(saved) = self.rollback.clone() else {
            return;
        };
        let who = self
            .world
            .players
            .get(&dead)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let names: Vec<(ConnId, PlayerId, String)> = self
            .conns
            .iter()
            .filter_map(|(cid, c)| {
                let old = c.player?;
                let name = self.world.players.get(&old)?.name.clone();
                Some((*cid, old, name))
            })
            .collect();
        // То же, что загрузка партии из файла: ход стоит, скрипты модов при чтении исполняются.
        self.drop_activities();
        self.world = (*saved).clone();
        // Чат откат не трогает: строки после сохранения остаются и поедут со следующим.
        self.world.chat = lounge::to_text(&self.chat_log);
        self.world.autosave = Default::default();
        self.late = Default::default();
        self.left.clear();
        self.rollback_mark = 0;
        self.turn_serial += 1;
        self.robot_wait.clear();
        savegame::stop_days(&mut self.world);
        self.world.after_load();
        self.world.scripts_on_load();
        // Режим мостика снимок помнит, а разговор — нет: заново, как при загрузке.
        self.world.restore_bridge_talks();
        self.world.modal_enable();
        // Плёнки суток, которых в этом мире ещё не было, — из истории полётов прочь.
        for h in self.film_hist.values_mut() {
            Arc::make_mut(h).retain(|r| film_of_past(&self.world, r.film.day));
        }
        // Звезда хоста — у первого вошедшего заново (самый ранний в сети), как у нового имени при `Hello`.
        let mut host_star: Option<mv_world::StarId> = None;
        // Вошедшие после снимка могут получить другие номера. Их бездействие
        // сохраняется за подключением, как и время последнего действия.
        let away = std::mem::take(&mut self.away);
        let told = std::mem::take(&mut self.away_told);
        for (cid, old, name) in names {
            let known = self.world.players.values().any(|p| p.name == name)
                || self.world.free_ship_named(&name).is_some();
            if !known && let Some((np, c)) = self.joiners.get(&name).cloned() {
                let star = host_star
                    .or_else(|| {
                        self.world
                            .local_ship
                            .and_then(|s| self.world.ships.get(&s))
                            .map(|s| s.star)
                    })
                    .or_else(|| self.world.stars.keys().next().copied());
                let born = star.and_then(|st| self.world.new_joiner(st, &np, &c));
                info!("откат: рейнджер «{name}» заново в звезде {star:?}: корабль {born:?}");
            }
            let pid = self.world.join(&name);
            if away.contains(&old) {
                self.away.insert(pid);
            }
            if told.contains(&old) {
                self.away_told.insert(pid);
            }
            host_star = host_star.or_else(|| {
                self.world
                    .players
                    .get(&pid)
                    .and_then(|p| self.world.ships.get(&p.ship))
                    .map(|s| s.star)
            });
            if let Some(c) = self.conns.get_mut(&cid) {
                c.player = Some(pid);
                c.wait_world = Some(self.turn_serial);
            }
        }
        self.deadline = None;
        self.auto_at = None;
        self.film_until = None;
        self.fallen_out.clear();
        self.modal_sent.clear();
        self.held_asked.clear();
        self.modal_cmds.clear();
        self.consts_sent.clear();
        self.holes_sent.get_mut().clear();
        self.items_sent.get_mut().clear();
        info!(
            "гибель «{who}» — откат партии к сохранению, сутки {}",
            self.world.day
        );
        // Откат — загрузка партии: в непрерывных ходах она начинается на паузе, как загруженная.
        self.flow.reset();
        self.flow.pause("", Instant::now());
        let players: Vec<PlayerId> = self.conns.values().filter_map(|c| c.player).collect();
        for p in players {
            self.welcome_player(p);
        }
        // Квесты, которые шли в самом сохранении, — экраны заново.
        self.prisons = self.world.prison_runs.keys().copied().collect();
        for p in self.prisons.clone() {
            self.prison_step(p);
        }
        if self.world.tq_active() {
            self.quest_step();
        }
        let line = mv_proto::ChatLine {
            from: None,
            name: String::new(),
            text: format!(
                "Гибель «{who}» — игра окончена, откат к сохранению (сутки {})",
                self.world.day
            ),
            items: Vec::new(),
        };
        self.chat_say(line);
        self.flow_broadcast();
        self.broadcast_waiting();
        // Входившие ждали конца боя аркады прежнего мира.
        let waiting: Vec<_> = self
            .conns
            .iter_mut()
            .filter_map(|(&id, c)| c.after_arcade.take().map(|hello| (id, *hello)))
            .collect();
        for (id, hello) in waiting {
            self.on_event(Event::Msg(id, hello));
        }
    }

    /// Мир партии сейчас заменят (откат): его бои и квесты кончаются без итога — в новый мир итог лечь не должен;
    /// клиентам — конец боя, закрытие квеста и снятие предложений.
    fn drop_activities(&mut self) {
        let online = self.online();
        if self.transit.take().is_some() {
            for &p in &online {
                self.send_player(p, &ServerMsg::TransitMap(None));
            }
        }
        if let Some(l) = self.arcade.take() {
            info!("откат: бой аркады {} кончился без итога", l.start.battle);
            let end = ServerMsg::ArcadeEnd(mv_proto::ArcadeEnd {
                battle: l.start.battle,
                alive: true,
                exit: true,
                ticks: l.step,
                ..Default::default()
            });
            for &p in &online {
                self.send_player(p, &end);
            }
        }
        self.next_tick = None;
        if let Some((_, s)) = self.robot.take() {
            info!("откат: планетарный бой {} кончился без итога", s.battle);
            let end = ServerMsg::RobotEnd(mv_proto::RobotEnd {
                battle: s.battle,
                owner: s.owner,
                ..Default::default()
            });
            for &p in &online {
                self.send_player(p, &end);
            }
        }
        self.robot_guest = None;
        self.robot_seats.clear();
        self.robot_votes.clear();
        self.robot_gone.clear();
        self.robot_left.clear();
        self.robot_owner_end = None;
        self.robot_due = None;
        self.held_day = None;
        self.held_players.clear();
        self.ordered_players.clear();
        self.close_ask(false);
        self.close_ask(true);
        let closed = mv_proto::QuestScreen {
            closed: true,
            ..Default::default()
        };
        self.quest_due.close();
        if self.world.tq_active() {
            self.send_quest(&closed);
        }
        for &p in self.world.prison_runs.keys() {
            let mut q = closed.clone();
            q.voters = vec![p];
            self.send_player(p, &ServerMsg::Quest(Box::new(q)));
        }
        self.quest_voters = None;
        self.quest_on = false;
        self.quest_left = None;
        self.turn_saved = None;
    }

    /// Строка чата от сервера тем, кто сейчас в игре: ни в журнале, ни в сохранении её нет.
    fn say_now(&self, text: String) {
        let line = mv_proto::ChatLine {
            from: None,
            name: String::new(),
            text,
            items: Vec::new(),
        };
        self.send_in_game(&ServerMsg::Chat(line));
    }

    /// Строка — в журнал чата, в мир (чтобы уехала с сохранением) и всем игрокам в игре.
    fn chat_say(&mut self, line: mv_proto::ChatLine) {
        lounge::keep(&mut self.chat_log, line.clone());
        self.world.chat = lounge::to_text(&self.chat_log);
        self.send_in_game(&ServerMsg::Chat(line));
    }

    /// Чат целиком — для входящего и при смене выключателя.
    fn chat_state(&self) -> ServerMsg {
        ServerMsg::ChatLog {
            on: self.chat_on,
            lines: self.chat_log.iter().cloned().collect(),
        }
    }

    /// Строка чата игрока `player`: без управляющих знаков, не длиннее [`mv_proto::CHAT_MAX`], ссылок на предметы — не
    /// больше [`mv_proto::CHAT_LINKS`]; пустая или чат выключен — отбрасывается. Иначе — в журнал чата и всем игрокам в
    /// игре.
    fn chat(&mut self, player: PlayerId, text: &str, mut items: Vec<mv_proto::ItemInfo>) {
        if !self.chat_on {
            return;
        }
        let Some(text) = lounge::clean(text) else {
            return;
        };
        let name = self
            .world
            .players
            .get(&player)
            .map_or_else(|| format!("#{player}"), |p| p.name.clone());
        info!("чат: {name}: {text}");
        items.truncate(mv_proto::CHAT_LINKS);
        // Запись предмета присылает клиент: строка чата остаётся в сохранении и уходит всем.
        items.retain(|i| mv_proto::encode(i).is_ok_and(|b| b.len() <= LINK_MAX));
        let line = mv_proto::ChatLine {
            from: Some(player),
            name,
            text,
            items,
        };
        self.chat_say(line);
    }

    /// Всем подключениям с игроком.
    fn send_in_game(&self, msg: &ServerMsg) {
        let timing = if matches!(msg, ServerMsg::Flow(_)) {
            self.flow.paused_timing()
        } else {
            None
        };
        let Ok(buf) = mv_proto::encode_turn(msg, timing)
            .inspect_err(|e| warn!("сообщение игрокам не ушло: {e}"))
        else {
            return;
        };
        let buf = Arc::new(buf);
        for c in self.conns.values().filter(|c| c.player.is_some()) {
            c.tx.send_shared(Arc::clone(&buf));
        }
    }

    /// Выключатель чата от хоста (`ServeOpts::chat`): сменился — всем игрокам чат целиком.
    fn sync_chat(&mut self) {
        let Some(k) = &self.chat_knob else { return };
        let on = k.load(std::sync::atomic::Ordering::Relaxed);
        if on != self.chat_on {
            info!(
                "чат партии: {}",
                if on {
                    "включён"
                } else {
                    "выключен"
                }
            );
            self.chat_on = on;
            self.send_in_game(&self.chat_state());
        }
    }

    /// Непрерывные ходы: сутки по сроку, когда их ничего не держит. Держат, как в режиме «по готовности»:
    /// бой аркады и планетарный бой, окно скрипта (таймер хода отвечает «отменой»), экран «Войти» (таймер хода
    /// ограничивает ожидание) и текстовый квест (его сутки считает сам квест, `quest_step`). Экраны планеты, станции,
    /// разговоры и оклики не держат: к расчёту суток мир закрывает их, как при таймере хода.
    fn flow_check(&mut self) {
        self.flow_at = None;
        if self.stopping.is_some() || !self.days_may_run() || self.auto_at.is_some() {
            return;
        }
        let online = if self.activity_on() {
            self.main_game()
        } else {
            self.online()
        };
        // Погибшие могут ждать капсулу или откат, но не ведут ход сами.
        if !online.iter().any(|&p| self.alive(p)) {
            return;
        }
        let now = Instant::now();
        let timer = self.settings.turn_timer_ms.map(Duration::from_millis);
        // Обмен между игроками сутки держит и при непрерывных ходах: предмет не должен уйти посреди торга.
        if self.world.modal_waiting() || self.world.exchange_running() {
            if self.deadline.is_none()
                && let Some(t) = timer
            {
                self.deadline = Some(now + t);
            }
            return;
        }
        let joining = self.joining_here();
        if !joining {
            self.joining_waived = false;
        }
        if joining && !self.joining_waived {
            if self.deadline.is_none()
                && let Some(t) = timer
            {
                self.deadline = Some(now + t);
            }
            return;
        }
        self.deadline = None;
        match self.flow.check(now, &online) {
            Ok(()) => {
                self.run_day();
            }
            Err(at) => self.flow_at = at,
        }
    }

    /// Ход партии для клиентов: хозяин — среди игроков в сети.
    fn flow_state(&self) -> Box<mv_proto::Flow> {
        let online = self.online();
        let named: Vec<(PlayerId, &str)> = online
            .iter()
            .filter_map(|p| self.world.players.get(p).map(|x| (*p, x.name.as_str())))
            .collect();
        Box::new(self.flow.state(&named))
    }

    /// Ход партии сменился (режим, скорость, пауза, хозяин) — всем в игре. В режиме «по готовности» — молча.
    fn flow_broadcast(&mut self) {
        let s = *self.flow_state();
        if self.flow_sent.as_ref() == Some(&s) {
            return;
        }
        if s.on || self.flow_sent.as_ref().is_some_and(|f| f.on) {
            self.send_in_game(&ServerMsg::Flow(s.clone()));
        }
        self.flow_sent = Some(s);
    }

    /// Режим ходов от хоста (`ServeOpts::flow_knob`): сменился — `true`.
    fn sync_flow(&mut self) -> bool {
        let Some(k) = &self.flow_knob else {
            return false;
        };
        let mode = flow::knob_decode(k.load(std::sync::atomic::Ordering::Relaxed));
        if self.flow.set_mode(mode, Instant::now()) {
            info!("режим ходов от хоста: {mode:?}");
            return true;
        }
        false
    }

    /// Таймер хода от хоста (`ServeOpts::timer`, настройки «Мультиплеер»): сменился — новое значение сразу; снят — идущий
    /// отсчёт тоже; другое значение — отсчёт заново от этого момента. `true` — сменился.
    fn sync_timer(&mut self) -> bool {
        let Some(k) = &self.timer else {
            return false;
        };
        let v = k.load(std::sync::atomic::Ordering::Relaxed);
        let t = (v > 0).then_some(v);
        if t != self.settings.turn_timer_ms {
            info!(
                "таймер хода: {:?} → {:?} мс",
                self.settings.turn_timer_ms, t
            );
            self.settings.turn_timer_ms = t;
            self.deadline = t
                .filter(|_| self.deadline.is_some())
                .map(|ms| Instant::now() + Duration::from_millis(ms));
            return true;
        }
        false
    }

    fn protect_absent(&mut self, away: &[PlayerId]) {
        if self.held_day.replace(self.world.day) != Some(self.world.day) {
            self.held_players.clear();
            self.ordered_players.clear();
        }
        for &p in away {
            if self.ordered_players.insert(p) {
                self.world.guard_away(&[p], self.held_players.insert(p));
            }
        }
    }

    /// Расчёт суток; `false` — окно скрипта ждёт ответа посреди суток (`mv_world::modal`): мир как до них, таймер хода
    /// заведён снова.
    fn run_day(&mut self) -> bool {
        self.day_ran = true;
        self.deadline = None;
        self.world.autosave.on = self.save_dir.is_some();
        self.tell_battles();
        // Сохранение хода — по «концу хода», до расчёта: день — текущий;
        // приказы и покупки, сделанные перед «концом хода», в файле есть. Так же перед каждыми продолженными сутками. Дни
        // текстового квеста — нет: остаток их помнит сервер, а не мир.
        let step = self.turn_save > 0 && self.world.day.is_multiple_of(self.turn_save);
        if (step || self.backup_due())
            && self.turn_saved != Some(self.world.day)
            && !self.world.ai.iron_will
            && !self.world.modal_waiting()
            && !self.world.requests_pending()
            && self.quest_left.is_none()
            && !fallen(&self.world)
            && self.save_dir.is_some()
            && let Some(&p) = self.world.players.keys().next()
        {
            let day = self.world.day;
            self.turn_saved = Some(day);
            if let Err(e) = self.save_turn(p, day, step) {
                warn!("сохранение по суткам: {e:#}");
                self.save_fails.push(p, SaveFail::Turn);
            }
        }
        // Отсутствующие: вне сети, и в идущей активности, пока сутки идут без них, — корабль к причалу,
        // сроки заданий ждут.
        self.tell_presence();
        let online = self.online();
        let busy = if self.quest_left.is_some() {
            self.busy_in_quest()
        } else if self.activity_on() && !self.main_game().is_empty() {
            self.activity_players()
        } else {
            // Севшие отсутствуют всегда, и в сутках квеста партии тоже.
            self.world.prison_runs.keys().copied().collect()
        };
        // И отошедший от игры, если его корабль сам ничего не делает.
        let idle = self.away_idle();
        let away: Vec<PlayerId> = self
            .world
            .players
            .keys()
            .copied()
            .filter(|p| !online.contains(p) || busy.contains(p) || idle.contains(p))
            .collect();
        // Окно скрипта прервало сутки — они начинаются заново: сроки заданий сдвигаются один раз за сутки.
        self.protect_absent(&away);
        if !busy.is_empty() && self.world.tq_active() {
            self.world.tq_others_played();
        }
        // Отладка `--debug-kill`: с этих суток корабль игрока — «к уничтожению».
        if self
            .debug_kill
            .as_ref()
            .is_some_and(|(_, d)| self.world.day >= *d)
            && let Some((name, _)) = self.debug_kill.take()
        {
            let ship = self
                .world
                .players
                .values()
                .find(|p| p.name == name)
                .map(|p| p.ship);
            if let Some(s) = ship.and_then(|s| self.world.ships.get_mut(&s)) {
                s.ai.to_destroy = true;
                warn!(
                    "отладка: корабль «{name}» к уничтожению на сутки {} (--debug-kill)",
                    self.world.day
                );
                self.debug_killed = ship;
            }
        }
        // Погибшие до суток: кого за сутки воскресила доставка капсулы — тому вход целиком после рассылки.
        let dead_before: Vec<PlayerId> = self
            .world
            .players
            .values()
            .filter(|p| p.dead.is_some())
            .map(|p| p.id)
            .collect();
        let t = std::time::Instant::now();
        // Корпус на начало показанного дня и погибшие за день — до расчёта, в звёздах игроков.
        let stars = self.world.player_stars();
        let before = views::ships_before(&self.world, &stars);
        // Предметы в их звёздах — до расчёта: исчезнувшие за сутки клиент ведёт по плёнке до их кадра.
        let items_before: BTreeMap<_, _> = stars
            .iter()
            .map(|&star| (star, views::items_and_gear(&self.world, star)))
            .collect();
        // Разговоры с кораблями, открытые к расчёту, мир закрывает перед днём — окна закрыть (протокол 29). Разговор
        // Келлера остаётся: его ждёт бой аркады.
        let talking: Vec<PlayerId> = self
            .world
            .players
            .keys()
            .copied()
            .filter(|p| self.world.ship_talking(*p) && !self.world.keller_talking(*p))
            .collect();
        // Звезда корабля игрока в начале суток и «в гипере»: ушедшему за сутки в гипер — плёнка звезды ухода. Уход и
        // его звук мир пишет в плёнку звезды, сутки которой считались, а корабль к концу суток уже
        // в списке звезды назначения; без этого игрок не видел своего ухода и экран перелёта открывался сразу.
        let start: BTreeMap<PlayerId, (StarId, bool)> = self
            .world
            .players
            .iter()
            .filter_map(|(&p, pl)| {
                self.world
                    .ships
                    .get(&pl.ship)
                    .map(|s| (p, (s.star, s.hyper)))
            })
            .collect();
        // Летящие с базой: кто прилетел за сутки — разговор прилёта, который мир кладёт в конце
        // суток, — после дня, без команды.
        let riding: Vec<PlayerId> = self
            .world
            .players
            .values()
            .filter(|p| self.world.wb_riding(p.ship))
            .map(|p| p.id)
            .collect();
        if let Some(f) = self.hooks.before_day {
            f(&mut self.world);
        }
        // Для карточек плёнки — сведения до расчёта суток; для истории полётов — где игрок сейчас.
        let film_info: BTreeMap<PlayerId, (bool, views::FilmCards)> = online
            .iter()
            .filter_map(|&p| {
                let ship = self.world.players.get(&p)?.ship;
                let star = self.world.ships.get(&ship)?.star;
                Some((
                    p,
                    (
                        self.world.film_kept(ship),
                        views::film_cards(&self.world, ship, star),
                    ),
                ))
            })
            .collect();
        let calc = std::time::Instant::now();
        // При повторе после окна берём текущих игроков основной игры.
        if self.flow.on && self.quest_left.is_none() {
            self.world.continuous_turn = self.main_game();
        }
        let result = self.world.try_next_day_with(&mut self.brain);
        self.world.continuous_turn.clear();
        let Some(r) = result else {
            tracing::debug!("сутки ждут ответа на вопрос скрипта");
            self.deadline = self
                .settings
                .turn_timer_ms
                .map(|ms| Instant::now() + Duration::from_millis(ms));
            return false;
        };
        let post = std::time::Instant::now();
        // Сутки посчитаны до конца: день квеста прошёл, чем бы их расчёт ни был начат.
        if let Some(n) = self.quest_left.as_mut() {
            *n = n.saturating_sub(1);
        }
        // Стазис: номер суток прежний, но следующий «конец хода» — новый, и сохранение хода перед ним — тоже.
        self.turn_serial += 1;
        self.ordered_players.clear();
        let still = self.world.day == r.day;
        if still {
            self.turn_saved = None;
        }
        if let Some(f) = self.hooks.after_day {
            f(&mut self.world);
        }
        // Ролик заявки за сутки встал у игрока не в сети — итог 3 до рассылки суток.
        self.video_offline();
        // Отладка `--debug-kill`: погиб — признак снят (корабль человека остаётся в мире и гиб бы снова каждые сутки).
        if let Some(sid) = self.debug_killed
            && self
                .world
                .players
                .values()
                .any(|p| p.ship == sid && p.dead.is_some())
        {
            if let Some(s) = self.world.ships.get_mut(&sid) {
                s.ai.to_destroy = false;
            }
            self.debug_killed = None;
        }
        // Гибель — в журнал при каждой смене: вариант, штраф, обломки, где капсула и у кого, «Далее».
        for p in self.world.players.values() {
            let line = self.world.death_status(p.id).map(|d| {
                format!(
                    "штраф {}, сумма {}, обломки {:?}, капсула {:?}, «Далее» {}",
                    d.penalty, d.fine, d.wreck, d.capsule, d.can_respawn
                )
            });
            if self.death_seen.get(&p.id) != line.as_ref() {
                match &line {
                    Some(l) => info!("гибель «{}» (сутки {}): {l}", p.name, r.day),
                    None => info!("«{}» жив (сутки {})", p.name, r.day),
                }
                match line {
                    Some(l) => self.death_seen.insert(p.id, l),
                    None => self.death_seen.remove(&p.id),
                };
            }
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let t_send = std::time::Instant::now();
        let online = self.online();
        let is_on = |p: PlayerId| online.contains(&p);
        let players = views::players_info(
            &self.world,
            &is_on,
            &self.robot_players(),
            &self.activity_players(),
        );
        // Итог суток несёт список всем в игре — от него и разность следующего «ждут» (протокол 157).
        self.waiting_base
            .replace(Some((online.clone(), players.clone())));
        let mut bytes = 0usize;
        // Созвездия изменились за сутки — игроку в итоге суток; у каждого свои, сравнение — с его прошлыми сутками или входом.
        let mut consts_new: BTreeMap<PlayerId, Vec<mv_proto::ConstellationInfo>> = BTreeMap::new();
        for &p in &online {
            let Some(ship) = self.world.players.get(&p).map(|x| x.ship) else {
                continue;
            };
            let c = views::constellations_info(&self.world, Some(ship));
            if self.consts_sent.get(&p).is_some_and(|old| *old != c) {
                consts_new.insert(p, c.clone());
            }
            self.consts_sent.insert(p, c);
        }
        use rayon::prelude::*;
        // На всех игроков один мир. Неизменный вид звезды до добавления
        // личных карточек — один на звезду, только если её показываем.
        let timing = self.flow.on.then(|| mv_proto::FilmTiming {
            day: r.day,
            film_ms: self.film_wait_ms(&online),
            paused_ms: self.flow.paused().then_some(0),
        });
        let world = &self.world;
        let conns = &self.conns;
        let texts = &self.texts_sent;
        let common: BTreeMap<_, _> = world
            .stars
            .keys()
            .map(|&id| (id, OnceLock::new()))
            .collect();
        let dispatch = |&p: &PlayerId| {
            let mut me = views::me_view(world, p)?;
            let fstar = views::film_star(
                start.get(&p).copied(),
                me.star,
                me.hyper_to.is_some(),
                me.dead.is_some(),
                me.ship,
                &r.films,
            );
            let film = r.films.get(&fstar).cloned().unwrap_or_default();
            let mut star = common[&fstar]
                .get_or_init(|| {
                    let mut v =
                        views::star_view(world, fstar, film.ships.iter().map(|s| s.id), &before);
                    for ship in &mut v.ships {
                        if ship.script_visibility.is_none()
                            && let Some(alpha) = r.connected_visibility(fstar, ship.id)
                        {
                            ship.script_visibility = Some(alpha);
                        }
                    }
                    v
                })
                .clone();
            if let Some((was, gear)) = items_before.get(&fstar) {
                star.gone = views::items_gone(was, &star.items, &film);
                let mut fallen = views::fallen_info(world, fstar, &r.fallen);
                fallen.retain(|i| !was.iter().any(|w| w.id == i.id));
                (star.gone).extend(views::items_gone(&fallen, &star.items, &film));
                if let Some(viewer) = world.ships.get(&me.ship) {
                    for item in &mut star.gone {
                        if let Some(info) = &mut item.info
                            && let Some(g) = (gear.iter().chain(r.fallen.iter().map(|f| &f.2)))
                                .find(|g| g.id == item.id)
                        {
                            views::viewer_marks(world, viewer, g, info);
                        }
                    }
                }
            }
            views::add_cards(&mut star, world, me.ship);
            let kept = film_info.get(&p).is_some_and(|(kept, cards)| {
                views::add_film_cards(&mut star, cards);
                *kept
            });
            let stars = views::stars_info(world, Some(me.ship));
            let activity = world.players.get(&p).map_or([0, 0], |x| x.day_act);
            let anchor = world
                .players
                .get(&p)
                .and_then(|x| x.day_anchor)
                .map(|((x, y), must)| ([x as f32, y as f32], must));
            let anchor_to = world.players.get(&p).and_then(|x| x.day_anchor_to);
            // Звуки игрока из расчёта суток (протокол 136) и запись в его историю полётов.
            let sounds = world
                .day_sounds
                .iter()
                .filter(|(s, _)| *s == me.ship)
                .map(|(_, k)| (*k).to_string())
                .collect();
            let range = if me.radar_ok() { me.radar_range() } else { 0.0 };
            slim(texts, p, &mut me);
            let msg = ServerMsg::DayResult {
                turn: self.turn_serial,
                day: r.day,
                star,
                film,
                players: players.clone(),
                me,
                stars,
                activity,
                anchor,
                constellations: consts_new.get(&p).cloned(),
                sounds,
                kept,
                anchor_to,
                still,
            };
            let size = if let Ok(buf) = mv_proto::encode_turn(&msg, timing)
                .inspect_err(|e| warn!("итог суток не ушёл: {e}"))
            {
                let size = buf.len();
                send_encoded(conns, p, buf);
                size
            } else {
                0
            };
            // Уже отправленные данные переходят в историю без второго
            // клонирования плёнки и объектов звезды.
            let ServerMsg::DayResult { star, film, .. } = msg else {
                unreachable!()
            };
            Some((p, mv_proto::FilmRecord::new(star, film, range), size, kept))
        };
        let records: Vec<_> = if online.len() > 1 && rayon::current_num_threads() > 1 {
            online.par_iter().map(dispatch).collect()
        } else {
            online.iter().map(dispatch).collect()
        };
        if std::env::var_os("MV_TURN_TRACE").is_some() {
            let us = |since: std::time::Instant, now: std::time::Instant| (now - since).as_micros();
            eprintln!(
                "turn day={} players={} pre_us={} calc_us={} post_us={} save=deferred dispatch_us={} bytes={} us={}",
                r.day,
                online.len(),
                us(t, calc),
                us(calc, post),
                us(post, t_send),
                t_send.elapsed().as_micros(),
                records
                    .iter()
                    .flatten()
                    .map(|(_, _, n, _)| *n)
                    .sum::<usize>(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_micros()
            );
        }
        // Игроку сначала уходит его день, потом диалоги в прежнем порядке.
        // По мягкой готовности ждём только те плёнки, которые игроки
        // смотрят. История и график непрерывных ходов остаются общими.
        let mut viewers = Vec::with_capacity(online.len());
        for (p, record, size, kept) in records.into_iter().flatten() {
            let in_panel = self
                .world
                .players
                .get(&p)
                .and_then(|pl| self.world.ships.get(&pl.ship))
                .is_some_and(|s| record.film.behind_jump_panel(s.id, s.hyper));
            if !in_panel {
                viewers.push(p);
            }
            bytes += size;
            self.holes_sent
                .get_mut()
                .insert(p, (record.star.id, record.star.holes.clone()));
            let mark = views::items_mark(&self.world, record.star.id);
            self.items_sent.get_mut().insert(p, (record.star.id, mark));
            // Стоянка и сутки посреди гипера в историю не идут.
            if kept {
                self.hist_push(p, record);
            }
            if talking.contains(&p) {
                self.send_player(p, &ServerMsg::HailClose);
            }
            // Прилетел — разговор прилёта; полетел, не нажав «конец хода», — экран перелёта.
            if let Some(pl) = self.world.players.get(&p)
                && riding.contains(&p) != self.world.wb_riding(pl.ship)
                && let Some(t) = pl.station.as_ref()
            {
                let view = views::talk_view(&self.world, t);
                self.send_player(p, &ServerMsg::Talk(Box::new(view)));
            }
            if !self.world.keller_talking(p) {
                self.send_hail(p);
            }
        }
        info!(
            "день {} посчитан за {ms:.1} мс, игроков в сети {}, разослано {bytes} байт за {:.1} мс",
            r.day,
            online.len(),
            t_send.elapsed().as_secs_f64() * 1000.0
        );
        let playing = if self.activity_on() {
            self.main_game()
        } else {
            self.here()
        };
        if let Some(timing) = timing {
            self.flow.sent_day(
                r.day,
                online.iter().copied(),
                Instant::now(),
                timing.film_ms,
                ms.round() as u64,
            );
        } else {
            let after = |wait: u64| {
                Instant::now() + Duration::from_millis(wait.saturating_sub(ms.round() as u64 + 50))
            };
            let flying = self.flying(&playing);
            self.film_until = (!flying.is_empty()).then(|| after(self.film_wait_ms(&flying)));
            if self.world.day_ready(&playing) {
                self.auto_at = Some(after(self.film_wait_ms(&viewers)));
            }
        }
        for p in dead_before {
            if self.world.players.get(&p).is_some_and(|x| x.dead.is_none()) {
                info!("капсула доставлена: игрок {p} воскрес");
                self.welcome_player(p);
            }
        }
        self.arcade_fallen();
        self.refresh_governments(None);
        // Заявки боёв аркады — после рассылки дня.
        self.start_requests();
        // Квест скрипта, начатый за сутки, — экран всем.
        if self.world.take_tq_new() {
            self.quest_step();
        }
        // Перелётный готов сам, без «конца хода»: таймер для остальных — отсюда, с конца плёнки, а не с чьей-нибудь
        // команды.
        if !self.flow.on && self.auto_at.is_none() {
            let playing = if self.activity_on() {
                self.main_game()
            } else {
                self.here()
            };
            let film = self.film_wait_ms(&viewers);
            self.arm_timer(&playing, film);
        }
        self.broadcast_waiting();
        true
    }
}

/// Почему код `word` не принят: у партии нет хозяина; вводит не он; `SUDO` на общем сервере `hub`.
fn cheat_refusal(word: &str, host: bool, hub: bool, ownerless: bool) -> Option<&'static str> {
    if ownerless {
        Some("У постоянной партии сервера нет хозяина — чит-коды в ней выключены.")
    } else if !host {
        Some("Чит-коды в партии вводит только хозяин.")
    } else if word == "SUDO" && hub {
        Some("Чит-код SUDO на общем сервере не работает.")
    } else {
        None
    }
}

/// Плёнка суток `day` — из прошлого мира `w`, а не из суток, которых в нём ещё не было. В стазисе номер суток стоит, и плёнки прошлых ходов — с номером самого мира.
fn film_of_past(w: &World, day: u32) -> bool {
    day < w.day || day == w.day && w.cheat_stasis()
}

/// Сообщение клиенту о событии профиля достижений.
fn ach_msg(key: String, op: mv_world::achievements::Op) -> ServerMsg {
    let op = match op {
        mv_world::achievements::Op::Once => mv_proto::AchOp::Once,
        mv_world::achievements::Op::Add(n) => mv_proto::AchOp::Add(n),
        mv_world::achievements::Op::Max(v) => mv_proto::AchOp::Max(v),
    };
    ServerMsg::Achievement { key, op }
}
