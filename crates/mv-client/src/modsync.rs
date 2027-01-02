use mv_proto::{ClientMsg, HubModFile, HubModList, PROTOCOL, ServerMsg, read_msg, write_msg};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Опись скачанных файлов в папке модов: размер, время, sha256, путь.
const INDEX: &str = "mv-files.txt";
const CFG: &str = "ModCFG.txt";
/// Отложенные замены: sha256 и путь файла, чей `*.mvpart` ждёт следующего запуска.
const PENDING: &str = "mv-pending.txt";
const PART: &str = ".mvpart";
/// Ожидание связи, списка (сервер считает его при первом запросе) и куска файла.
const CONNECT: Duration = Duration::from_secs(5);
const LIST_WAIT: Duration = Duration::from_secs(180);
const CHUNK_WAIT: Duration = Duration::from_secs(60);
/// Попыток раздачи подряд без продвижения сохранённой части файла.
const TRIES: u32 = 5;
/// Все места раздачи сервера заняты: это не неудача, а очередь — ждём, сколько нужно, спрашивая раз в [`BUSY_WAIT`].
const BUSY: &str = "раздаёт моды другим";
const BUSY_WAIT: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_secs(30)
};
static QUEUED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Загрузка стоит в очереди сервера.
pub fn queued() -> bool {
    QUEUED.load(std::sync::atomic::Ordering::Relaxed)
}
/// Пауза перед повтором, секунд.
const RETRY: u64 = if cfg!(test) { 0 } else { 3 };
/// Файл собран, а sha256 не тот.
const SPOILED: &str = "пришёл испорченным";

/// Что с модами сервера.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    Checking,
    Offered {
        need: u64,
    },
    Busy {
        got: u64,
        total: u64,
    },
    /// Моды сервера в папке; `fresh` — набор ещё не применён (меню перезапустится на нём).
    Ready {
        mods: Vec<String>,
        fresh: bool,
    },
    /// Не вышло (нет связи, старая сборка сервера): игра на прежнем наборе.
    Failed(String),
}

static STATE: Mutex<State> = Mutex::new(State::Off);
/// Папка игры и папка модов клиента.
static WHERE: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);
struct Remote {
    addr: Option<String>,
    request: u64,
}
static REMOTE: Mutex<Remote> = Mutex::new(Remote {
    addr: None,
    request: 0,
});
/// Что есть у сервера.
static OFFER: Mutex<Option<Arc<Offer>>> = Mutex::new(None);

/// Моды сервера для окна «Модификации»: набор, размеры, описания.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    /// Набор сервера по порядку `CurrentMod`.
    pub mods: Vec<String>,
    /// По пути мода (как в наборе): байт всего и сколько недостаёт.
    pub size: BTreeMap<String, (u64, u64)>,
    /// По пути мода: текст `ModuleInfo.txt`.
    pub info: BTreeMap<String, String>,
}

impl Offer {
    /// Сколько байт недостаёт всего.
    pub fn need(&self) -> u64 {
        self.size.values().map(|s| s.1).sum()
    }
}

pub fn offer() -> Option<Offer> {
    offer_snapshot().as_deref().cloned()
}

/// Экран модов сравнивает снимок на каждом кадре без копирования описаний.
pub fn offer_snapshot() -> Option<Arc<Offer>> {
    OFFER.lock().ok().and_then(|g| g.clone())
}
/// Набор, применённый из папки модов (`None` — папка не в ходу: моды установки и свой выбор окна «Моды»).
static USING: Mutex<Option<Vec<String>>> = Mutex::new(None);
/// Часть файлов заменится только при следующем запуске.
static LATER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Загрузка модов партии, начатая в лобби.
struct Going {
    mods: Vec<String>,
    /// Хаб и номер партии: в неё вход продолжится сам.
    room: (String, u32),
    /// Игрок тем временем ушёл в другую партию или выбрал моды сам: скачанное останется на диске, само не включится.
    shelved: bool,
}

/// Замок берётся после [`STATE`].
static GOING: Mutex<Option<Going>> = Mutex::new(None);

fn set_state(s: State) {
    if let Ok(mut g) = STATE.lock() {
        *g = s;
    }
}

pub fn state() -> State {
    STATE.lock().map(|g| g.clone()).unwrap_or(State::Off)
}

/// Набор модов идёт из папки модов сервера.
pub fn active() -> bool {
    USING.lock().is_ok_and(|g| g.is_some())
}

pub fn cache_dir() -> Option<PathBuf> {
    crate::screens::main_menu::profile_dir().map(|p| p.join("Mods"))
}

pub fn startup(game: &Path, server: Option<String>) {
    let Some(cache) = cache_dir() else {
        return;
    };
    // И без сервера: его могут вписать в настройках ([`follow`]).
    if let Ok(mut w) = WHERE.lock() {
        *w = Some((game.to_path_buf(), cache.clone()));
    }
    match server {
        Some(addr) => start(game, &cache, addr),
        None => {
            let own = mv_data::install::mods_dir(game);
            let line = crate::screens::mods::own_line();
            if keeps_library(
                &own,
                &cache,
                line.as_deref(),
                &mv_data::install::mods_from_cfg(game),
            ) {
                let mine = library(game, &cache);
                eprintln!("моды без сервера, скачанные: {}", show(&mine));
            }
        }
    }
}

/// Брать ли без сервера скачанную библиотеку `cache`, а не моды установки `own`: в ней есть выбранные игроком моды, и не
/// меньше, чем в установке (сохранения партий сделаны со скачанными). Без модов — тоже она: их видно в окне; но игрок,
/// который модов здесь не выбирал, а в самой игре включил (`game`), остаётся со своими.
fn keeps_library(own: &Path, cache: &Path, choice: Option<&[String]>, game: &[String]) -> bool {
    if !cache.join(INDEX).is_file() {
        return false;
    }
    let found = |dir: &Path, list: &[String]| {
        let on_disk =
            |m: &&String| crate::screens::mods::mod_dir(dir, m).is_some_and(|d| d.is_dir());
        list.iter().filter(on_disk).count()
    };
    match choice {
        Some(list) if !list.is_empty() => {
            let here = found(cache, list);
            here > 0 && here >= found(own, list)
        }
        Some(_) => true,
        None => game.is_empty(),
    }
}

/// Папка модов — скачанная библиотека; набор — выбор игрока, нет его — скачанный прошлый раз.
fn library(game: &Path, cache: &Path) -> Vec<String> {
    let n = finish_pending(cache);
    if n > 0 {
        eprintln!("моды сервера: отложенных замен встало на место — {n}");
    }
    mv_data::set_mods_root(game, Some(cache));
    own_now();
    let mine = match crate::screens::mods::own_choice(game) {
        Some(m) => m,
        None => saved_set(cache).unwrap_or_default(),
    };
    apply(game, cache, mine.clone());
    mine
}

/// [`startup`] с явной папкой модов.
pub fn start(game: &Path, cache: &Path, addr: String) {
    if let Ok(mut w) = WHERE.lock() {
        *w = Some((game.to_path_buf(), cache.to_path_buf()));
    }
    // Моды сервера лежат в своей папке модов, включены — те, что выбраны в окне.
    let mine = library(game, cache);
    eprintln!("моды: выбор игрока — {}", show(&mine));
    verify(cache, addr);
}

pub fn follow(server: Option<String>, retry: bool) -> bool {
    let Some(addr) = server.filter(|s| !s.trim().is_empty()) else {
        if let Ok(mut remote) = REMOTE.lock()
            && remote.addr.take().is_some()
        {
            remote.request = remote.request.wrapping_add(1);
            if let Ok(mut offer) = OFFER.lock() {
                *offer = None;
            }
            // Уже начатая запись файлов завершается сама. Не пускаем вторую загрузку параллельно.
            if let Ok(mut state) = STATE.lock()
                && let Ok(mut going) = GOING.lock()
            {
                *going = None;
                if !matches!(*state, State::Busy { .. }) {
                    *state = State::Off;
                }
            }
        }
        return false;
    };
    let Some((game, cache)) = WHERE.lock().ok().and_then(|w| w.clone()) else {
        return false;
    };
    let same = REMOTE.lock().is_ok_and(|r| r.addr.as_ref() == Some(&addr));
    if !verify_again(&state(), same, retry) {
        return false;
    }
    if active() {
        verify(&cache, addr);
        false
    } else {
        start(&game, &cache, addr);
        true
    }
}

fn verify_again(s: &State, same: bool, retry: bool) -> bool {
    match s {
        State::Busy { .. } | State::Ready { fresh: true, .. } => false,
        State::Off => true,
        State::Failed(_) => retry || !same,
        _ => !same,
    }
}

fn verify(cache: &Path, addr: String) {
    let Some(request) = begin_check(&addr) else {
        return;
    };
    let cache = cache.to_path_buf();
    std::thread::spawn(move || {
        let r = check(&addr, &cache);
        complete_check(request, &cache, r);
    });
}

fn begin_check(addr: &str) -> Option<u64> {
    let mut remote = REMOTE.lock().ok()?;
    if remote.addr.as_deref() != Some(addr) {
        *OFFER.lock().ok()? = None;
    }
    remote.addr = Some(addr.to_owned());
    remote.request = remote.request.wrapping_add(1);
    set_state(State::Checking);
    Some(remote.request)
}

fn complete_check(request: u64, cache: &Path, r: Result<Offer, String>) {
    let Ok(remote) = REMOTE.lock() else { return };
    if remote.request != request || remote.addr.is_none() {
        return;
    }
    match r {
        Ok(o) => {
            let need = o.need();
            eprintln!(
                "моды сервера: {} — недостаёт {} МБ ({} байт){}",
                show(&o.mods),
                need >> 20,
                need,
                if need > 0 {
                    ", ждёт «Скачать всё»"
                } else {
                    ""
                }
            );
            let mods = o.mods.clone();
            if let Ok(mut g) = OFFER.lock() {
                *g = Some(Arc::new(o));
            }
            if need > 0 {
                set_state(State::Offered { need });
            } else {
                // Всё уже на диске; выбор игрока не меняется.
                LATER.store(
                    cache.join(PENDING).is_file(),
                    std::sync::atomic::Ordering::Relaxed,
                );
                set_state(State::Ready { mods, fresh: false });
            }
        }
        Err(e) => finish(Err(e)),
    }
}

/// Чего не хватает, чтобы включить набор партии (лобби «ВОЙТИ»).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Have {
    /// Все моды набора на диске.
    Ready,
    /// Сервер раздаёт недостающее: столько байт.
    Need(u64),
    /// Этих модов нет ни на диске, ни у сервера.
    Lacks(Vec<String>),
}

pub fn have(game: &Path, mods: &[String]) -> Have {
    have_of(&mv_data::install::mods_dir(game), offer().as_ref(), mods)
}

// Незавершённый файл в пустой папке не превращает исчезнувший из выдачи
// мод в собственную установку игрока. Старые части рядом с целым модом допустимы.
fn only_download_parts(dir: &Path) -> bool {
    let mut todo = vec![dir.to_owned()];
    let mut part = false;
    while let Some(path) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(path) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                todo.push(entry.path());
            } else if kind.is_file() {
                if !entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("mvpart"))
                {
                    return false;
                }
                part = true;
            }
        }
    }
    part
}

fn have_of(dir: &Path, offer: Option<&Offer>, mods: &[String]) -> Have {
    let lang_file = crate::screens::mods::language_file();
    let mut need = 0;
    let mut lacks = vec![];
    for m in mods {
        let left = offer.and_then(|o| {
            o.size
                .iter()
                .find(|(k, _)| key(k) == key(m))
                .map(|(_, s)| s.1)
        });
        match left {
            Some(n) if n > 0 => need += n,
            _ if crate::screens::mods::mod_dir(dir, m)
                .is_some_and(|d| d.is_dir() && (left.is_some() || !only_download_parts(&d)))
                && crate::screens::mods::lacks_package(dir, m, lang_file.as_deref()).is_none() => {}
            _ => lacks.push(m.rsplit(['\\', '/']).next().unwrap_or(m).to_string()),
        }
    }
    match (lacks.is_empty(), need) {
        (false, _) => Have::Lacks(lacks),
        (true, 0) => Have::Ready,
        (true, n) => Have::Need(n),
    }
}

/// Включён набор партии, а не свой выбор игрока.
static PARTY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Включён свой выбор игрока.
pub fn own_now() {
    PARTY.store(false, std::sync::atomic::Ordering::Relaxed);
}

pub fn use_set(mods: &[String]) -> Result<(), String> {
    // Сам ничего не выбирал — у него последний скачанный набор ([`library`]), а им стал бы набор партии: записать тот,
    // что был до неё.
    if active() && crate::screens::mods::own_line().is_none() {
        let mine = mv_data::install::current_choice().unwrap_or_default();
        crate::screens::mods::save_choice(&mine)?;
    }
    crate::screens::mods::save_party(mods)?;
    PARTY.store(true, std::sync::atomic::Ordering::Relaxed);
    match WHERE.lock().ok().and_then(|w| w.clone()) {
        Some((game, cache)) if active() => apply(&game, &cache, mods.to_vec()),
        _ => mv_data::install::set_mods(Some(mods.to_vec())),
    }
    Ok(())
}

/// Партия кончилась или вход в неё отменён: снова свой выбор игрока. `true` — набор сменился, данные открыть заново.
pub fn own_set() -> bool {
    if !PARTY.swap(false, std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    let Some((game, cache)) = WHERE.lock().ok().and_then(|w| w.clone()) else {
        return false;
    };
    let was = mv_data::install::current_choice();
    let mine = if active() {
        library(&game, &cache)
    } else {
        let mine = crate::screens::mods::startup_choice(&game);
        mv_data::install::set_mods(Some(mine.clone()));
        mine
    };
    eprintln!("моды: после партии снова выбор игрока — {}", show(&mine));
    was.as_ref() != Some(&mine)
}

/// Сохранение `path` — партии, ради которой игрок уже включал её набор, и моды на диске: набор включается
/// на время партии без вопроса.
pub fn use_saved(path: &Path) -> Result<bool, String> {
    let Some(want) = saved_choice(path) else {
        return Ok(false);
    };
    eprintln!("моды: набор партии из сохранения — {}", show(&want));
    use_set(&want)?;
    Ok(true)
}

/// Проверка до выбора пилота не должна менять действующий набор.
pub fn saved_choice(path: &Path) -> Option<Vec<String>> {
    let sorted = |set: &[String]| {
        let mut set: Vec<String> = set.iter().map(|m| key(m)).collect();
        set.sort();
        set
    };
    let want = mv_server::savegame::mods_of(path)?;
    let party = crate::screens::mods::party_line()?;
    let game = WHERE.lock().ok().and_then(|w| w.clone()).map(|w| w.0);
    if sorted(&want) != sorted(&party) || game.is_none_or(|g| have(&g, &want) != Have::Ready) {
        return None;
    }
    Some(want)
}

/// «Скачать всё» окна «Модификации»: докачка недостающего в фоне. `false` — нечего или уже идёт.
pub fn download_all() -> bool {
    start_download(None)
}

/// Партия, моды которой качаются или скачаны, но ещё не включены (лобби закрывали и открыли снова).
pub fn fetching() -> Option<(String, u32)> {
    let g = STATE.lock().ok()?;
    if !matches!(*g, State::Busy { .. } | State::Ready { fresh: true, .. }) {
        return None;
    }
    let going = GOING.lock().ok()?;
    (going.as_ref())
        .filter(|g| !g.shelved)
        .map(|g| g.room.clone())
}

/// Игрок входит в другую партию: моды, которые качаются для прежней, сами не включатся.
pub fn shelve() {
    let need = offer().map_or(0, |o| o.need());
    let (Ok(mut g), Ok(mut going)) = (STATE.lock(), GOING.lock()) else {
        return;
    };
    let Some(mine) = going.as_mut() else {
        return;
    };
    match &*g {
        State::Busy { .. } => mine.shelved = true,
        State::Ready { mods, fresh: true } => {
            *g = rest(mods.clone(), need);
            *going = None;
        }
        _ => {}
    }
}

/// Скачанное не включается: остальное по-прежнему можно скачать.
fn rest(mods: Vec<String>, need: u64) -> State {
    if need > 0 {
        State::Offered { need }
    } else {
        State::Ready { mods, fresh: false }
    }
}

pub fn download_set(mods: Vec<String>, room: (String, u32)) -> bool {
    if let (Ok(g), Ok(mut going)) = (STATE.lock(), GOING.lock())
        && matches!(*g, State::Busy { .. })
        && let Some(mine) = going.as_mut().filter(|m| m.mods == mods)
    {
        mine.room = room;
        mine.shelved = false;
        return true;
    }
    start_download(Some((mods, room)))
}

fn start_download(set: Option<(Vec<String>, (String, u32))>) -> bool {
    let Ok(remote) = REMOTE.lock() else {
        return false;
    };
    if !matches!(state(), State::Offered { .. } | State::Failed(_)) {
        return false;
    }
    let (Some((_, cache)), Some(addr)) = (
        WHERE.lock().ok().and_then(|w| w.clone()),
        remote.addr.clone(),
    ) else {
        return false;
    };
    let request = remote.request;
    let only = set.as_ref().map(|(mods, _)| mods.clone());
    if let Ok(mut g) = GOING.lock() {
        *g = set.map(|(mods, room)| Going {
            mods,
            room,
            shelved: false,
        });
    }
    QUEUED.store(false, std::sync::atomic::Ordering::Relaxed);
    set_state(State::Busy { got: 0, total: 0 });
    std::thread::spawn(move || {
        let mut current = offer();
        let r = run_set(
            &addr,
            &cache,
            only.as_deref(),
            &mut current,
            &|got, total| set_state(State::Busy { got, total }),
            Some(request),
        );
        let Ok(remote) = REMOTE.lock() else { return };
        if remote.request != request {
            QUEUED.store(false, std::sync::atomic::Ordering::Relaxed);
            if remote.addr.is_none() {
                set_state(State::Off);
            }
            return;
        }
        if let Ok((mods, ..)) = &r
            && let Some(o) = current.as_mut()
        {
            (o.size.iter_mut())
                .filter(|(k, _)| mods.iter().any(|m| key(m) == key(k)))
                .for_each(|(_, s)| s.1 = 0);
        }
        if let Ok(mut published) = OFFER.lock() {
            *published = current.map(Arc::new);
        }
        finish(r);
    });
    true
}

fn show(set: &[String]) -> String {
    if set.is_empty() {
        "без модов".into()
    } else {
        set.join(", ")
    }
}

fn apply(game: &Path, cache: &Path, set: Vec<String>) {
    mv_data::set_mods_root(game, Some(cache));
    mv_data::install::set_mods(Some(set.clone()));
    if let Ok(mut u) = USING.lock() {
        *u = Some(set);
    }
}

fn finish(r: Result<(Vec<String>, usize, bool), String>) {
    match r {
        Ok((mods, written, later)) => {
            LATER.store(later, std::sync::atomic::Ordering::Relaxed);
            let fresh = written > 0
                || USING
                    .lock()
                    .map(|u| u.as_ref() != Some(&mods))
                    .unwrap_or(true);
            let need = offer().map_or(0, |o| o.need());
            let (Ok(mut g), Ok(mut going)) = (STATE.lock(), GOING.lock()) else {
                return;
            };
            let shelved = going.as_ref().is_some_and(|m| m.shelved);
            eprintln!(
                "моды сервера: {} — докачано файлов {written}{}",
                show(&mods),
                match (fresh, shelved) {
                    (_, true) => ", игрок выбрал другое — не включаются",
                    (true, _) => ", меню перезапустится",
                    _ => "",
                }
            );
            *g = if shelved {
                *going = None;
                rest(mods, need)
            } else {
                State::Ready { mods, fresh }
            };
        }
        Err(e) => {
            eprintln!("моды сервера: {e}");
            set_state(State::Failed(e));
        }
    }
}

/// [`take_fresh`] для меню без открытых окон: набор партии, скачанный без её лобби, сам не включается — его включит вход
/// в партию.
pub fn take_idle() -> Result<bool, String> {
    if matches!(state(), State::Ready { fresh: true, .. }) && fetching().is_some() {
        shelve();
        return Ok(false);
    }
    take_fresh()
}

/// Скачанный набор ещё не применён: применить (папка модов и набор процесса) — владелец меню перезапускает его.
pub fn take_fresh() -> Result<bool, String> {
    let State::Ready { mods, fresh: true } = state() else {
        return Ok(false);
    };
    let Some((game, cache)) = WHERE.lock().ok().and_then(|w| w.clone()) else {
        return Ok(false);
    };
    let party = GOING.lock().is_ok_and(|g| g.is_some());
    // До успешной записи сохраняем текущий выбор и готовый набор для повтора.
    if party {
        use_set(&mods)?;
    } else {
        crate::screens::mods::save_choice(&mods)?;
        own_now();
        apply(&game, &cache, mods.clone());
    }
    if let Ok(mut going) = GOING.lock() {
        *going = None;
    }
    set_state(rest(mods, offer().map_or(0, |o| o.need())));
    Ok(true)
}

/// Игрок сам выбрал набор в окне «Модификации»: скачанное его не заменит — и то, что ещё качается: новые моды лягут на диск, а включит их он сам.
pub fn keep_choice() {
    let need = offer().map_or(0, |o| o.need());
    let (Ok(mut g), Ok(mut going)) = (STATE.lock(), GOING.lock()) else {
        return;
    };
    match &*g {
        State::Busy { .. } => {
            let all = || Going {
                mods: vec![],
                room: (String::new(), 0),
                shelved: true,
            };
            going.get_or_insert_with(all).shelved = true;
        }
        State::Ready { mods, fresh: true } => {
            *g = rest(mods.clone(), need);
            *going = None;
        }
        _ => {}
    }
}

/// Почему в комнату сервера пока нельзя: моды качаются или скачаны, но меню ещё не перезапущено на них. Нескачанные
/// моды не мешают: партия создаётся со своим набором, вход в чужую сверит сервер. `join` — вход в чужую
/// партию: игроку без модов папка модов не нужна, ждать нечего, и загрузка, отложенная ради неё
/// ([`shelve`]), тоже не мешает — меню она не перезапустит, поэтому и своей партии перезапуска не обещаем.
pub fn blocking(join: bool) -> Option<String> {
    let shelved = GOING
        .lock()
        .is_ok_and(|g| g.as_ref().is_some_and(|m| m.shelved));
    let bare = mv_data::install::current_choice().is_some_and(|m| m.is_empty());
    if join && (bare || shelved) {
        return None;
    }
    match state() {
        State::Busy { got, total } if shelved => {
            let done = if total > 0 {
                format!(": {} из {} МБ", got >> 20, (total >> 20).max(1))
            } else {
                String::new()
            };
            Some(format!(
                "Моды ещё качаются{done}. Свою партию можно создать, когда загрузка кончится."
            ))
        }
        State::Busy { got, total } if total > 0 => Some(format!(
            "Моды сервера ещё загружаются: {} из {} МБ. Когда загрузка кончится, меню перезапустится с ними — тогда \
             войдите снова.",
            got >> 20,
            (total >> 20).max(1)
        )),
        State::Busy { .. } => {
            Some("Моды сервера готовятся к загрузке — подождите несколько секунд и войдите снова.".into())
        }
        State::Ready { fresh: true, .. } => Some(
            "Моды сервера загружены: вернитесь в главное меню — оно перезапустится с ними, — и войдите снова.".into(),
        ),
        _ => None,
    }
}

pub fn progress_line() -> Option<String> {
    match state() {
        State::Busy { got, total } if queued() => Some(format!(
            "Моды сервера: ждём очереди на загрузку, {} из {} МБ",
            got >> 20,
            (total >> 20).max(1)
        )),
        State::Busy { got, total } if total > 0 => Some(format!(
            "Моды сервера: {} из {} МБ",
            got >> 20,
            (total >> 20).max(1)
        )),
        State::Busy { .. } | State::Checking => Some("Моды сервера: сверка…".into()),
        State::Offered { need } => Some(format!(
            "Моды сервера можно скачать ({} МБ) — «Модификации»",
            (need >> 20).max(1)
        )),
        _ if LATER.load(std::sync::atomic::Ordering::Relaxed) => {
            Some("Моды сервера обновлены — перезапустите Multiverse".into())
        }
        _ => None,
    }
}

/// Кусок файла `dst`; начало sha256 в имени — продолжать можно только тот же файл.
fn part_of(dst: &Path, sha: &str) -> PathBuf {
    let mut p = dst.as_os_str().to_owned();
    p.push(format!(".{}{PART}", sha.get(..8).unwrap_or(sha)));
    PathBuf::from(p)
}

/// Кусок прежних сборок, без sha256 в имени.
fn old_part_of(dst: &Path) -> PathBuf {
    let mut p = dst.as_os_str().to_owned();
    p.push(PART);
    PathBuf::from(p)
}

/// Файл `dst` скачан куском `keep`: прочие его куски — прежних версий файла, в том числе не дождавшиеся замены, — больше
/// не нужны.
fn drop_old_parts(dst: &Path, keep: &Path) {
    let _ = std::fs::remove_file(old_part_of(dst));
    let (Some(dir), Some(name)) = (dst.parent(), dst.file_name().and_then(|n| n.to_str())) else {
        return;
    };
    let old = |n: &str| {
        n.strip_prefix(name)
            .and_then(|n| n.strip_prefix('.'))
            .and_then(|n| n.strip_suffix(PART))
            .is_some_and(|sha| sha.len() == 8 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name().to_str().is_some_and(old) && e.path() != keep {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Сколько байт файла `f` лежит куском с прошлой попытки: раздача продолжится с этого места.
fn got_before(cache: &Path, f: &HubModFile) -> u64 {
    file_path(cache, &f.path)
        .and_then(|dst| std::fs::metadata(part_of(&dst, &hex(&f.sha256))).ok())
        .map_or(0, |m| if m.len() <= f.size { m.len() } else { 0 })
}

/// Отложить замену файла `f`: его `*.mvpart` встанет на место при следующем запуске.
fn pending_add(cache: &Path, f: &HubModFile) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(cache.join(PENDING))?;
    writeln!(o, "{}\t{}", hex(&f.sha256), f.path)
}

/// Отложенные замены — на место (при запуске, пока данные не загружены): `*.mvpart` с тем же sha256, что в описи.
/// Итог — сколько встало; не вставшие остаются в описи.
pub fn finish_pending(cache: &Path) -> usize {
    let list = cache.join(PENDING);
    let Ok(text) = std::fs::read_to_string(&list) else {
        return 0;
    };
    let (mut done, mut left) = (0, String::new());
    for l in text.lines() {
        let Some((sha, path)) = l.split_once('\t') else {
            continue;
        };
        let Some(dst) = file_path(cache, path) else {
            continue;
        };
        let Some(part) = [part_of(&dst, sha), old_part_of(&dst)]
            .into_iter()
            .find(|p| p.is_file())
        else {
            continue;
        };
        if sha256_file(&part).is_ok_and(|h| hex(&h) == sha) && std::fs::rename(&part, &dst).is_ok()
        {
            done += 1;
        } else {
            left.push_str(l);
            left.push('\n');
        }
    }
    let _ = if left.is_empty() {
        std::fs::remove_file(&list)
    } else {
        std::fs::write(&list, left)
    };
    done
}

/// Набор из `ModCFG.txt` папки модов, если все его моды на месте.
fn saved_set(cache: &Path) -> Option<Vec<String>> {
    let text = mv_data::install::decode_text(&std::fs::read(cache.join(CFG)).ok()?);
    let line = text.lines().find_map(|l| {
        let (k, v) = l.trim().split_once('=')?;
        k.trim()
            .eq_ignore_ascii_case("CurrentMod")
            .then(|| v.to_string())
    })?;
    let set = mv_data::install::split_mods(&line);
    (have_of(cache, None, &set) == Have::Ready).then_some(set)
}

/// `ModCFG.txt` папки модов — UTF-16LE с меткой (как карточки модов).
fn save_set(cache: &Path, set: &[String]) -> std::io::Result<()> {
    let text = format!("CurrentMod={}\r\n", set.join(", "));
    let mut b = vec![0xFF, 0xFE];
    b.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(cache.join(CFG), b)
}

fn local(cache: &Path, parts: &[&str]) -> PathBuf {
    let mut p = cache.to_path_buf();
    for s in parts {
        p.push(s);
    }
    p
}

fn file_path(cache: &Path, path: &str) -> Option<PathBuf> {
    mv_proto::mod_path_parts(path).map(|p| local(cache, &p))
}

fn key(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Список сервера годится: пути только вниз и внутри модов набора, расширения данных, пределы, без двойников.
fn check_list(list: &HubModList) -> Result<(), String> {
    if list.mods.len() > 1000 || list.files.len() > mv_proto::HUB_MOD_FILES_MAX {
        return Err("список модов сервера больше предела".into());
    }
    if let Some(m) = list
        .mods
        .iter()
        .find(|m| mv_proto::mod_path_parts(m).is_none())
    {
        return Err(format!("сервер назвал мод с негодным путём «{m}»"));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut total = 0u64;
    for f in &list.files {
        if !mv_proto::mod_file_ok(&f.path, &list.mods) || f.size > mv_proto::HUB_MOD_FILE_MAX {
            return Err(format!("сервер назвал негодный файл мода «{}»", f.path));
        }
        if !seen.insert(key(&f.path)) {
            return Err(format!("файл мода «{}» назван дважды", f.path));
        }
        total += f.size;
    }
    if total > mv_proto::HUB_MOD_TOTAL_MAX {
        return Err("моды сервера больше предела".into());
    }
    Ok(())
}

/// Строка описи: размер, время изменения (нс), sha256.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Mark {
    size: u64,
    mtime: u128,
    sha: String,
}

/// Опись файлов папки модов, которые клиент скачал или сверил.
#[derive(Default)]
struct Index(BTreeMap<String, (Mark, String)>);

fn mtime(md: &std::fs::Metadata) -> u128 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

fn sha256_file(p: &Path) -> std::io::Result<[u8; 32]> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().into())
}

impl Index {
    fn load(cache: &Path) -> Self {
        let mut me = Self::default();
        let Ok(text) = std::fs::read_to_string(cache.join(INDEX)) else {
            return me;
        };
        for l in text.lines() {
            let mut it = l.splitn(4, '\t');
            let (Some(s), Some(t), Some(h), Some(p)) = (it.next(), it.next(), it.next(), it.next())
            else {
                continue;
            };
            let (Ok(size), Ok(mtime)) = (s.parse(), t.parse()) else {
                continue;
            };
            let mark = Mark {
                size,
                mtime,
                sha: h.to_string(),
            };
            me.0.insert(key(p), (mark, p.to_string()));
        }
        me
    }

    fn save(&self, cache: &Path) -> std::io::Result<()> {
        let mut out = String::new();
        for (m, p) in self.0.values() {
            out.push_str(&format!("{}\t{}\t{}\t{p}\n", m.size, m.mtime, m.sha));
        }
        let tmp = cache.join(format!("{INDEX}.tmp"));
        std::fs::write(&tmp, out)?;
        std::fs::rename(tmp, cache.join(INDEX))
    }

    fn put(&mut self, f: &HubModFile, md: &std::fs::Metadata) {
        let mark = Mark {
            size: md.len(),
            mtime: mtime(md),
            sha: hex(&f.sha256),
        };
        self.0.insert(key(&f.path), (mark, f.path.clone()));
    }

    /// Файл на диске — тот, что в списке: по описи (размер и время те же) или, нет в описи, по sha256.
    fn verify(&mut self, cache: &Path, f: &HubModFile) -> bool {
        let Some(p) = file_path(cache, &f.path) else {
            return false;
        };
        let Ok(md) = std::fs::metadata(&p) else {
            return false;
        };
        if !md.is_file() || md.len() != f.size {
            return false;
        }
        let want = hex(&f.sha256);
        if let Some((m, _)) = self.0.get(&key(&f.path))
            && m.size == md.len()
            && m.mtime == mtime(&md)
        {
            return m.sha == want;
        }
        if sha256_file(&p).is_ok_and(|h| h == f.sha256) {
            self.put(f, &md);
            return true;
        }
        false
    }
}

/// Ход докачки: байт докачано, из скольких.
pub type Report<'a> = &'a dyn Fn(u64, u64);

// Отключение сервера не прерывает запись начатого файла, но отменяет очередь
// и дальнейшие запросы к прежнему адресу, даже если его вернули в настройках.
fn still_wanted(request: Option<u64>) -> Result<(), String> {
    if request.is_some_and(|id| {
        !REMOTE
            .lock()
            .is_ok_and(|r| r.addr.is_some() && r.request == id)
    }) {
        Err("Загрузка отменена при смене сервера".into())
    } else {
        Ok(())
    }
}

/// То же, но только моды набора `only` (`None` — всё, что раздаёт сервер): он же в итоге.
fn run_set(
    addr: &str,
    cache: &Path,
    only: Option<&[String]>,
    current: &mut Option<Offer>,
    report: Report,
    request: Option<u64>,
) -> Result<(Vec<String>, usize, bool), String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        still_wanted(request)?;
        let list = fetch_list(addr).await?;
        still_wanted(request)?;
        check_list(&list)?;
        std::fs::create_dir_all(cache)
            .map_err(|e| format!("папка модов {}: {e}", cache.display()))?;
        let mut index = Index::load(cache);
        if let Some(set) = only {
            // В партии бывают и свои моды, которых сервер никогда не раздавал. Их достаточно на диске.
            for m in set {
                if list.mods.iter().any(|name| key(name) == key(m)) {
                    continue;
                }
                let one = std::slice::from_ref(m);
                if have_of(cache, current.as_ref(), one) != Have::Ready {
                    *current = Some(inventory(cache, &list, &mut index).0);
                    return Err(format!("мод партии «{m}» больше не раздаётся сервером"));
                }
            }
        }
        let need: Vec<HubModFile> = list
            .files
            .iter()
            .filter(|f| only.is_none_or(|o| mod_of(&f.path, o).is_some()))
            .filter(|f| !index.verify(cache, f))
            .cloned()
            .collect();
        let total: u64 = need.iter().map(|f| f.size).sum();
        report(0, total);
        if !need.is_empty() {
            eprintln!(
                "моды сервера: докачать файлов {} ({} МБ) из {}",
                need.len(),
                total >> 20,
                list.files.len()
            );
        }
        let (mut done, mut base, mut fails, mut high) = (0usize, 0u64, 0u32, 0u64);
        while done < need.len() {
            still_wanted(request)?;
            let left = request_part(&need[done..]);
            let came = |got, total| {
                QUEUED.store(false, std::sync::atomic::Ordering::Relaxed);
                report(got, total)
            };
            let (n, bytes, err) =
                download(addr, cache, left, &mut index, (base, total), &came, request).await?;
            if n > 0 {
                high = 0;
                fails = 0;
            }
            done += n;
            base += bytes;
            let _ = index.save(cache);
            still_wanted(request)?;
            let Some(e) = err else {
                continue;
            };
            // Все места сервера заняты — это очередь, а не неудача: попыток не тратит.
            if e.contains(BUSY) {
                if !QUEUED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    eprintln!("моды сервера: {e} — ждём в очереди");
                }
                tokio::time::sleep(BUSY_WAIT).await;
                continue;
            }
            // Повтор одного и того же куска не продвигает докачку.
            let saved = got_before(cache, &need[done]);
            if saved > high {
                fails = 0;
                high = saved;
            }
            fails += 1;
            if fails >= TRIES {
                return Err(e);
            }
            eprintln!("моды сервера: {e} — повтор");
            tokio::time::sleep(Duration::from_secs(RETRY)).await;
        }
        index.save(cache).map_err(|e| format!("опись модов: {e}"))?;
        still_wanted(request)?;
        let set = match only {
            Some(o) => {
                if let Have::Lacks(missing) = have_of(cache, None, o) {
                    *current = Some(inventory(cache, &list, &mut index).0);
                    return Err(format!(
                        "не хватает файлов модов партии: {}",
                        show(&missing)
                    ));
                }
                o.to_vec()
            }
            None => {
                save_set(cache, &list.mods).map_err(|e| format!("набор модов: {e}"))?;
                list.mods
            }
        };
        Ok((set, need.len(), cache.join(PENDING).is_file()))
    })
}

fn mod_of<'a>(path: &str, mods: &'a [String]) -> Option<&'a String> {
    let k = key(path);
    mods.iter().find(|m| k.starts_with(&format!("{}/", key(m))))
}

/// Сверить опись с диском. Карточки, которых на диске нет, можно запросить отдельно.
fn inventory(
    cache: &Path,
    list: &HubModList,
    index: &mut Index,
) -> (Offer, Vec<(String, HubModFile)>) {
    let mut o = Offer {
        mods: list.mods.clone(),
        ..Offer::default()
    };
    for m in &list.mods {
        o.size.insert(m.clone(), (0, 0));
    }
    let mut cards = vec![];
    for f in &list.files {
        let Some(m) = mod_of(&f.path, &list.mods) else {
            continue;
        };
        let ok = index.verify(cache, f);
        let e = o.size.entry(m.clone()).or_default();
        e.0 += f.size;
        if !ok {
            e.1 += f.size;
        }
        if key(&f.path) == format!("{}/moduleinfo.txt", key(m)) {
            let own = ok
                .then(|| file_path(cache, &f.path))
                .flatten()
                .and_then(|p| std::fs::read(p).ok());
            match own {
                Some(d) => {
                    o.info.insert(m.clone(), mv_data::modinfo::read_text(&d));
                }
                None => cards.push((m.clone(), f.clone())),
            }
        }
    }
    (o, cards)
}

pub fn check(addr: &str, cache: &Path) -> Result<Offer, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        let list = fetch_list(addr).await?;
        check_list(&list)?;
        let mut index = Index::load(cache);
        let (mut o, cards) = inventory(cache, &list, &mut index);
        if cache.is_dir() {
            let _ = index.save(cache);
        }
        if !cards.is_empty() {
            let files: Vec<HubModFile> = cards.iter().map(|c| c.1.clone()).collect();
            // Описания — не главное: не пришли — строки окна без них.
            let mut offset = 0;
            while offset < files.len() {
                let part = request_part(&files[offset..]);
                if let Ok(texts) = fetch_small(addr, part).await {
                    for ((m, _), d) in cards[offset..].iter().zip(texts) {
                        o.info.insert(m.clone(), mv_data::modinfo::read_text(&d));
                    }
                }
                offset += part.len();
            }
        }
        Ok(o)
    })
}

/// Один HubModGetFrom должен помещаться в клиентский кадр даже при
/// десятках тысяч путей. Верхняя оценка для postcard: до 10 байт
/// на длину пути и на место в файле, отдельно номер варианта, версия и число файлов.
/// Индекс файла в HubModData начинается с нуля для каждого запроса.
fn request_part(files: &[HubModFile]) -> &[HubModFile] {
    let mut space = mv_proto::CLIENT_FRAME_MAX - 30;
    for (i, f) in files.iter().enumerate() {
        let len = f.path.len() + 20;
        if len > space {
            // Пути ограничены при проверке описи. Не зацикливаемся и на
            // некорректном входе: пусть сервер вернёт ошибку кадра.
            return &files[..i.max(1)];
        }
        space -= len;
    }
    files
}

async fn fetch_small(addr: &str, files: &[HubModFile]) -> Result<Vec<Vec<u8>>, String> {
    const SMALL: u64 = 1 << 20;
    if files.iter().any(|f| f.size > SMALL) {
        return Err("описание мода больше предела".into());
    }
    let mut s = connect(addr).await?;
    write_msg(
        &mut s,
        &ClientMsg::HubModGet {
            protocol: PROTOCOL,
            files: files.iter().map(|f| f.path.clone()).collect(),
        },
    )
    .await
    .map_err(|e| e.to_string())?;
    let mut out = vec![];
    for (i, f) in files.iter().enumerate() {
        let mut d = Vec::with_capacity(f.size as usize);
        while (d.len() as u64) < f.size {
            match tokio::time::timeout(CHUNK_WAIT, read_msg::<_, ServerMsg>(&mut s)).await {
                Ok(Ok(ServerMsg::HubModData {
                    file,
                    data,
                    deflate,
                })) if file == i as u32 => {
                    d.extend(mv_server::modfiles::unpack(data, deflate)?);
                    if d.len() as u64 > f.size {
                        return Err(format!("файл мода «{}» пришёл длиннее списка", f.path));
                    }
                }
                Ok(Ok(ServerMsg::Error(e))) => return Err(e),
                Ok(Ok(_)) => return Err("сервер прислал не то".into()),
                Ok(Err(e)) => return Err(format!("раздача модов оборвалась: {e}")),
                Err(_) => return Err("сервер перестал присылать моды".into()),
            }
        }
        if <[u8; 32]>::from(Sha256::digest(&d)) != f.sha256 {
            return Err(format!("файл мода «{}» не сошёлся по sha256", f.path));
        }
        out.push(d);
    }
    Ok(out)
}

async fn connect(addr: &str) -> Result<tokio::net::TcpStream, String> {
    match tokio::time::timeout(CONNECT, tokio::net::TcpStream::connect(addr)).await {
        Ok(Ok(s)) => {
            let _ = s.set_nodelay(true);
            Ok(s)
        }
        Ok(Err(e)) => Err(format!("нет связи с сервером {addr}: {e}")),
        Err(_) => Err(format!("сервер {addr} не отвечает")),
    }
}

async fn fetch_list(addr: &str) -> Result<HubModList, String> {
    let mut s = connect(addr).await?;
    write_msg(&mut s, &ClientMsg::HubMods { protocol: PROTOCOL })
        .await
        .map_err(|e| e.to_string())?;
    match tokio::time::timeout(LIST_WAIT, read_msg::<_, ServerMsg>(&mut s)).await {
        Ok(Ok(ServerMsg::HubModList(l))) => Ok(*l),
        Ok(Ok(ServerMsg::Error(e))) => Err(e),
        Ok(Ok(_)) | Ok(Err(_)) => Err(format!(
            "{addr} не раздаёт моды (сервер старой сборки или без комнат)"
        )),
        Err(_) => Err(format!("сервер {addr} не прислал список модов")),
    }
}

/// Раздача с места обрыва: докачанные файлы, их размер и причина обрыва. Ошибка установки завершает загрузку.
async fn download(
    addr: &str,
    cache: &Path,
    files: &[HubModFile],
    index: &mut Index,
    (base, total): (u64, u64),
    report: Report<'_>,
    request: Option<u64>,
) -> Result<(usize, u64, Option<String>), String> {
    let mut s = match connect(addr).await {
        Ok(s) => s,
        Err(e) => return Ok((0, 0, Some(e))),
    };
    let from: Vec<u64> = files.iter().map(|f| got_before(cache, f)).collect();
    let ask = files.iter().map(|f| f.path.clone()).zip(from.clone());
    if let Err(e) = write_msg(
        &mut s,
        &ClientMsg::HubModGetFrom {
            protocol: PROTOCOL,
            files: ask.collect(),
        },
    )
    .await
    {
        return Ok((0, 0, Some(e.to_string())));
    }
    let (mut n, mut bytes) = (0usize, 0u64);
    for (i, (f, from)) in files.iter().zip(from).enumerate() {
        if let Err(e) = still_wanted(request) {
            return Ok((n, bytes, Some(e)));
        }
        let at = |got| report(base + bytes + got, total);
        let (part, dst) = match receive(&mut s, cache, (i as u32, f, from), &at).await {
            Ok(paths) => paths,
            Err(e) => return Ok((n, bytes, Some(e))),
        };
        if let Some(md) = install_part(cache, f, &part, &dst)? {
            index.put(f, &md);
        }
        n += 1;
        bytes += f.size;
    }
    Ok((n, bytes, None))
}

async fn receive(
    s: &mut tokio::net::TcpStream,
    cache: &Path,
    (i, f, from): (u32, &HubModFile, u64),
    at: &dyn Fn(u64),
) -> Result<(PathBuf, PathBuf), String> {
    let dst = file_path(cache, &f.path).ok_or_else(|| format!("негодный путь «{}»", f.path))?;
    if let Some(dir) = dst.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let part = part_of(&dst, &hex(&f.sha256));
    let lost = |e: std::io::Error| format!("{}: {e}", part.display());
    let mut h = Sha256::new();
    let mut out = if from > 0 {
        let mut old = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&part)
            .map_err(lost)?;
        old.set_len(from).map_err(lost)?;
        // Прочитано до конца — дальше запись идёт за последним байтом.
        std::io::copy(&mut old, &mut h).map_err(lost)?;
        at(from);
        old
    } else {
        std::fs::File::create(&part).map_err(lost)?
    };
    let mut got = from;
    while got < f.size {
        let m = match tokio::time::timeout(CHUNK_WAIT, read_msg::<_, ServerMsg>(s)).await {
            Ok(Ok(m)) => m,
            Ok(Err(e)) => return Err(format!("раздача модов оборвалась: {e}")),
            Err(_) => return Err("сервер перестал присылать моды".into()),
        };
        match m {
            ServerMsg::HubModData {
                file,
                data,
                deflate,
            } if file == i => {
                let data = mv_server::modfiles::unpack(data, deflate)?;
                if got + data.len() as u64 > f.size {
                    return Err(format!("файл мода «{}» пришёл длиннее списка", f.path));
                }
                out.write_all(&data).map_err(lost)?;
                h.update(&data);
                got += data.len() as u64;
                at(got);
            }
            ServerMsg::Error(e) => return Err(e),
            _ => return Err(format!("сервер прислал не тот кусок файла «{}»", f.path)),
        }
    }
    out.flush().map_err(|e| e.to_string())?;
    drop(out);
    if <[u8; 32]>::from(h.finalize()) != f.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(format!("файл мода «{}» {SPOILED}", f.path));
    }
    Ok((part, dst))
}

/// Занятый пакет Windows заменится при следующем запуске. Остальные ошибки — сразу игроку.
fn install_part(
    cache: &Path,
    f: &HubModFile,
    part: &Path,
    dst: &Path,
) -> Result<Option<std::fs::Metadata>, String> {
    drop_old_parts(dst, part);
    if let Err(e) = std::fs::rename(part, dst) {
        if !dst.is_file() {
            return Err(format!("не удалось установить {}: {e}", dst.display()));
        }
        pending_add(cache, f).map_err(|e| format!("{PENDING}: {e}"))?;
        eprintln!(
            "моды сервера: {} занят ({e}) — заменится при следующем запуске",
            dst.display()
        );
        return Ok(None);
    }
    std::fs::metadata(dst).map(Some).map_err(|e| e.to_string())
}
