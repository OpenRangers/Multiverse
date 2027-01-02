use mv_proto::update::{self, Manifest, UpdateFile};
use mv_proto::{ClientMsg, ServerMsg, read_msg, write_msg};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const CONNECT: Duration = Duration::from_secs(5);
const REPLY: Duration = Duration::from_secs(20);
/// Срок одного куска (до 1 МБ): хватает линии от 7 КБ/с.
const CHUNK_WAIT: Duration = Duration::from_secs(150);
/// Попыток раздачи подряд без продвижения дальше прежнего максимума.
const TRIES: u32 = 5;
/// Все места раздачи сервера заняты: это не неудача, а очередь — ждём, сколько нужно, спрашивая раз в [`BUSY_WAIT`].
const BUSY: &str = "раздаёт файлы другим";
const BUSY_WAIT: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_secs(30)
};
static QUEUED: AtomicBool = AtomicBool::new(false);
/// Идёт замена файлов комплекта ([`apply`]).
static SWAP: Mutex<()> = Mutex::new(());

/// Слова отказа: sha256 докачанного не сошёлся с описью.
const SPOILED: &str = "пришёл испорченным";

/// Программа, запущенная этим процессом (до замены файлов).
/// Программа комплекта ([`update::path_key`]).
const PROGRAM: &str = "multiverse.exe";
static EXE: OnceLock<PathBuf> = OnceLock::new();
static STATE: Mutex<State> = Mutex::new(State::Idle);
static EVENTS: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());
static OFFER: Mutex<Option<Offer>> = Mutex::new(None);
static RESTART: AtomicBool = AtomicBool::new(false);
/// Предложение нашла проверка при запуске, а не кнопка.
static AT_START: AtomicBool = AtomicBool::new(false);
static REFUSALS: Mutex<Refusals> = Mutex::new(Refusals::new());

/// Отказы серверов, которые новее. После «Отмены» не переспрашивать, пока игрок сам не попробует войти ещё раз: список
/// комнат и чат лобби обращаются к серверу сами.
#[derive(Debug)]
struct Refusals {
    /// Предложение — по отказу.
    now: bool,
    declined: bool,
}

impl Refusals {
    const fn new() -> Self {
        Self {
            now: false,
            declined: false,
        }
    }

    /// Отказ `why`: предлагать ли обновиться.
    fn heard(&mut self, why: &str) -> bool {
        let offer = !self.declined && mv_proto::host_is_newer(why);
        self.now |= offer;
        offer
    }

    fn answered(&mut self, yes: bool) {
        if std::mem::take(&mut self.now) {
            self.declined = !yes;
        }
    }
}

/// Сервер отказал: он новее — проверить обновление и предложить его. Зовётся из потоков сети.
pub fn refused(why: &str) {
    if local_build().is_none() || !REFUSALS.lock().is_ok_and(|mut r| r.heard(why)) {
        return;
    }
    if !start_check(servers(crate::screens::settings::server()), true, false) {
        // Проверка уже идёт или ответа ждёт предложение: показать его, где бы игрок ни был.
        AT_START.store(false, Ordering::Relaxed);
    }
}

/// Игрок сам пробует войти или просит список: на новый отказ — снова предложение.
pub fn ask_again() {
    if let Ok(mut r) = REFUSALS.lock() {
        r.declined = false;
    }
}

/// Что делается сейчас.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Checking,
    /// Ждёт ответа игрока на предложение.
    Offered,
    Downloading {
        got: u64,
        total: u64,
    },
    /// Новые файлы на месте — нужен перезапуск.
    Installed,
}

/// Итог для окна главного меню.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Сообщение с одной кнопкой.
    Notice(String),
    /// Ошибка.
    Failed(String),
    /// Установлено: после «ОК» — перезапуск.
    Installed(String),
}

/// Предложение: сервер, его опись с подписью, что качать.
#[derive(Clone, Debug)]
pub struct Offer {
    addr: String,
    text: Vec<u8>,
    sig: Vec<u8>,
    remote: Manifest,
    need: Vec<UpdateFile>,
    /// Сервер продолжает раздачу с места обрыва.
    resume: bool,
    /// Сколько байт из `need` скачано прошлый раз.
    have: u64,
    /// Версия та же, а файлы комплекта не её: починка, а не обновление.
    repair: bool,
}

impl Offer {
    pub fn bytes(&self) -> u64 {
        self.need.iter().map(|f| f.size).sum()
    }

    /// Вопрос окна; `local` — своя сборка.
    fn question(&self, local: &str) -> String {
        if self.repair {
            return format!(
                "Файлы Multiverse не сходятся с версией {}: {}.\n\nСкачать {} МБ, исправить и перезапустить Multiverse?",
                shown(&self.remote.build),
                count_files(self.need.len()),
                mb(self.bytes() - self.have)
            );
        }
        let ask = if self.have > 0 {
            format!(
                "Скачано {} из {} МБ. Докачать и перезапустить Multiverse?",
                mb(self.have),
                mb(self.bytes())
            )
        } else {
            format!(
                "Скачать {} МБ и перезапустить Multiverse?",
                mb(self.bytes())
            )
        };
        format!(
            "Доступна новая версия Multiverse: {}.\nУ вас - {}.\n\n{ask}",
            shown(&self.remote.build),
            shown(local)
        )
    }
}

/// «1 файл», «2 файла», «5 файлов».
fn count_files(n: usize) -> String {
    let word = match (n % 10, n % 100) {
        (_, 11..=14) => "файлов",
        (1, _) => "файл",
        (2..=4, _) => "файла",
        _ => "файлов",
    };
    format!("{n} {word}")
}

/// Программа, которая сейчас работает: её файл и вшитый в неё номер протокола. Опись комплекта говорит о файлах папки, а
/// игрок мог запустить старую копию или файл мог вернуться прежним: номер в описи тогда новый, а программа — нет, и
/// проверка по одному номеру отвечала «последняя версия».
pub struct Running {
    pub exe: PathBuf,
    pub protocol: u32,
}

impl Running {
    /// Эта самая программа.
    fn this() -> Self {
        Self {
            exe: EXE.get().cloned().unwrap_or_default(),
            protocol: mv_proto::PROTOCOL,
        }
    }

    /// Запущен ли файл из описи `m`.
    fn listed(&self, m: &Manifest) -> bool {
        let name = self.exe.file_name().map(|n| n.to_string_lossy());
        name.is_some_and(|n| m.files.iter().any(|f| f.path.eq_ignore_ascii_case(&n)))
    }

    /// Что запускать после обновления папки `kit`: свой файл, а если работает копия под другим именем — программу
    /// комплекта: копию обновление не меняет.
    fn restart_target(&self, kit: &Path) -> PathBuf {
        match local_manifest(kit) {
            Some(m) if !self.listed(&m) && m.files.iter().any(|f| f.path == MAIN) => {
                let main = kit.join(MAIN);
                if main.is_file() {
                    main
                } else {
                    self.exe.clone()
                }
            }
            _ => self.exe.clone(),
        }
    }
}

/// Программа комплекта.
const MAIN: &str = "Multiverse.exe";

/// Предложение, на которое игрок ещё не ответил.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub text: String,
    /// Нашла проверка при запуске: игрок окна не ждёт.
    pub at_start: bool,
}

/// Вопрос «обновиться?», пока на него нет ответа: меню, открытое заново, спросит снова.
pub fn question() -> Option<Question> {
    if state() != State::Offered {
        return None;
    }
    let g = OFFER.lock().ok()?;
    let mut text = g.as_ref()?.question(&local_build().unwrap_or_default());
    if REFUSALS.lock().is_ok_and(|r| r.now) {
        text.insert_str(
            0,
            "Сервер уже обновлён: с вашей версией на него не войти.\n\n",
        );
    }
    Some(Question {
        text,
        at_start: AT_START.load(Ordering::Relaxed),
    })
}

/// Итог одной проверки.
#[derive(Debug)]
pub enum Outcome {
    /// Ни один сервер обновлений не раздаёт.
    NoServer(String),
    /// Своя версия не старше: сборка сервера.
    Latest(String),
    /// Комплект сервера собран раньше своего: его сборка и другой ли у него протокол.
    Older(String, bool),
    /// Файлы комплекта верные, а работает не его программа: сборка комплекта.
    OtherProgram(String),
    Offer(Offer),
}

fn set_state(s: State) {
    if let Ok(mut g) = STATE.lock() {
        *g = s;
    }
}

pub fn state() -> State {
    STATE.lock().map(|g| g.clone()).unwrap_or(State::Idle)
}

fn push(e: Event) {
    if let Ok(mut q) = EVENTS.lock() {
        q.push_back(e);
    }
}

/// Следующий итог для окна главного меню.
pub fn take_event() -> Option<Event> {
    EVENTS.lock().ok().and_then(|mut q| q.pop_front())
}

/// При выходе: дождаться конца начатой замены файлов и новой не начинать — закрытое в этот миг окно оставляло бы комплект
/// без программы.
pub fn finish_swap() {
    std::mem::forget(SWAP.lock());
}

/// При запуске: запомнить свою программу и убрать `*.mvold` прошлой замены.
pub fn init() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe = EXE.get_or_init(|| exe);
    if let Some(kit) = exe.parent() {
        let n = cleanup(kit);
        if n > 0 {
            eprintln!("обновление: убрано прежних файлов — {n}");
        }
    }
}

/// Папка своего комплекта.
pub fn kit_dir() -> Option<PathBuf> {
    EXE.get().and_then(|e| e.parent()).map(Path::to_path_buf)
}

/// Опись комплекта в папке `kit`.
pub fn local_manifest(kit: &Path) -> Option<Manifest> {
    let t = std::fs::read_to_string(kit.join(update::MANIFEST)).ok()?;
    Manifest::parse(&t).ok()
}

/// Своя сборка для строки настроек: `None` — программа не из комплекта. Читается один раз: после замены файлов
/// строка показывает «установлено», а новая сборка видна уже у перезапущенной программы.
pub fn local_build() -> Option<String> {
    static BUILD: OnceLock<Option<String>> = OnceLock::new();
    BUILD
        .get_or_init(|| kit_dir().and_then(|k| local_manifest(&k)).map(|m| m.build))
        .clone()
}

/// Сборка для игрока: у комплекта с номером — только номер, у прежних —
/// как есть.
fn shown(build: &str) -> &str {
    match build.split_once(' ') {
        Some((v, _)) if v.starts_with('v') => v,
        _ => build,
    }
}

/// Номер своей версии для угла главного меню; у комплекта без номера и у своей сборки его нет.
pub fn local_version() -> Option<String> {
    let b = local_build()?;
    (shown(&b) != b).then(|| shown(&b).to_string())
}

/// Строка «Обновление» во вкладке «Мультиплеер» (без длинного тире: его нет в шрифте экрана).
pub fn status_line() -> String {
    match state() {
        State::Checking => "проверка...".into(),
        State::Offered => {
            let repair = (OFFER.lock().ok()).is_some_and(|o| o.as_ref().is_some_and(|o| o.repair));
            if repair {
                "файлы не сходятся"
            } else {
                "есть новая версия"
            }
            .into()
        }
        State::Downloading { got, total } => {
            let what = if QUEUED.load(Ordering::Relaxed) {
                "в очереди сервера"
            } else {
                "загрузка"
            };
            format!("{what}: {} из {} МБ", mb(got), mb(total))
        }
        State::Installed => "установлено - нужен перезапуск".into(),
        State::Idle => match local_build() {
            Some(b) => format!("версия {b}"),
            None => "сборка не из комплекта - обновление недоступно".into(),
        },
    }
}

/// Ход загрузки для строки версии главного меню.
pub fn progress_line() -> Option<String> {
    progress_line_for(state())
}

/// Строка загрузки для уже прочитанного состояния обновления.
pub fn progress_line_for(state: State) -> Option<String> {
    match state {
        State::Downloading { got, total } => Some(format!(
            "обновление Multiverse{}: {} из {} МБ",
            if QUEUED.load(Ordering::Relaxed) {
                " - ждём очереди на загрузку"
            } else {
                ""
            },
            mb(got),
            mb(total)
        )),
        _ => None,
    }
}

/// Кнопка «Проверить» действует.
pub fn can_check() -> bool {
    state() == State::Idle && local_build().is_some()
}

fn mb(b: u64) -> String {
    let m = b as f64 / f64::from(1u32 << 20);
    if m < 10.0 {
        format!("{m:.1}")
    } else {
        format!("{}", m.round() as u64)
    }
}

pub fn servers(configured: Option<String>) -> Vec<String> {
    let mut v: Vec<String> = configured.into_iter().collect();
    let def = crate::screens::settings::DEFAULT_SERVER.to_string();
    if !def.is_empty() && !v.contains(&def) {
        v.push(def);
    }
    v
}

/// Проверка при запуске главного меню: окно — только у новой версии ([`question`]). Программа не из
/// комплекта — ничего.
pub fn startup(addrs: Vec<String>) {
    if local_build().is_some() {
        start_check(addrs, true, true);
    }
}

/// «Проверить»: проверка в фоне; итог — [`question`] или [`take_event`]. `false` — уже идёт или программа не из
/// комплекта.
pub fn check(addrs: Vec<String>) -> bool {
    start_check(addrs, false, false)
}

/// `quiet` — без новой версии игроку ничего не говорить; `at_start` — предложение ждёт главного меню.
fn start_check(addrs: Vec<String>, quiet: bool, at_start: bool) -> bool {
    let Some(kit) = kit_dir() else {
        return false;
    };
    {
        let Ok(mut g) = STATE.lock() else {
            return false;
        };
        if *g != State::Idle {
            return false;
        }
        *g = State::Checking;
    }
    AT_START.store(at_start, Ordering::Relaxed);
    std::thread::spawn(move || {
        let run = Running::this();
        let r = run_async(check_servers(
            &addrs,
            &kit,
            &update::UPDATE_KEY,
            &run,
            !quiet,
        ));
        match r {
            Ok(Outcome::Offer(o)) => {
                eprintln!("обновление: есть {}", o.remote.build);
                if let Ok(mut g) = OFFER.lock() {
                    *g = Some(o);
                }
                set_state(State::Offered);
            }
            Ok(Outcome::OtherProgram(b)) => {
                eprintln!(
                    "обновление: работает не программа комплекта {b}: {}",
                    run.exe.display()
                );
                set_state(State::Installed);
                push(Event::Installed(format!(
                    "Запущена старая программа Multiverse:\n{}\n\nСейчас запустится программа версии {} из той же папки. Старую копию больше не запускайте.",
                    run.exe.display(),
                    shown(&b)
                )));
            }
            // Проверка без спроса и без новой версии игроку не мешает.
            Ok(Outcome::Latest(b)) if quiet => {
                set_state(State::Idle);
                eprintln!("обновление: версия последняя, на сервере {b}");
            }
            Ok(Outcome::Older(b, _)) if quiet => {
                set_state(State::Idle);
                eprintln!("обновление: на сервере прежняя версия {b}");
            }
            Ok(Outcome::Older(b, other)) => {
                set_state(State::Idle);
                let other = if other {
                    "\nВаша версия на этот сервер не войдёт, пока его не обновят."
                } else {
                    ""
                };
                push(Event::Notice(format!(
                    "Обновлять нечего: на сервере версия Multiverse собрана раньше вашей.\nУ вас - {}, на сервере - {b}.{other}",
                    local_build().unwrap_or_default()
                )));
            }
            Ok(Outcome::NoServer(why)) | Err(why) if quiet => {
                set_state(State::Idle);
                eprintln!("обновление: проверить не удалось: {why}");
            }
            Ok(Outcome::Latest(b)) => {
                set_state(State::Idle);
                push(Event::Notice(format!(
                    "Установлена последняя версия Multiverse ({}).\nНа сервере - {b}.",
                    local_build().unwrap_or_default()
                )));
            }
            Ok(Outcome::NoServer(why)) | Err(why) => {
                set_state(State::Idle);
                push(Event::Failed(format!(
                    "Проверить обновление не удалось.\n\n{why}"
                )));
            }
        }
    });
    true
}

/// «Да» на предложение: докачка и замена в фоне; итог — [`take_event`].
pub fn accept() {
    if let Ok(mut r) = REFUSALS.lock() {
        r.answered(true);
    }
    let (Some(kit), Some(offer)) = (kit_dir(), OFFER.lock().ok().and_then(|mut g| g.take())) else {
        set_state(State::Idle);
        return;
    };
    let total = offer.bytes();
    set_state(State::Downloading {
        got: offer.have,
        total,
    });
    std::thread::spawn(move || {
        let r = run_async(download_all(&offer, &kit, &|got, total| {
            set_state(State::Downloading { got, total })
        }))
        .and_then(|_| apply(&kit, &offer));
        match r {
            Ok(()) => {
                set_state(State::Installed);
                let done = if offer.repair {
                    "Файлы Multiverse исправлены, версия"
                } else {
                    "Multiverse обновлён до версии"
                };
                push(Event::Installed(format!(
                    "{done} {}.\n\nПрограмма перезапустится.",
                    shown(&offer.remote.build)
                )));
            }
            Err(e) => {
                set_state(State::Idle);
                push(Event::Failed(format!(
                    "Обновить Multiverse не удалось.\n\n{e}\n\nПовторите проверку обновлений. Сохранившиеся файлы будут проверены перед загрузкой."
                )));
            }
        }
    });
}

/// «Отмена» на предложение.
pub fn decline() {
    if let Ok(mut r) = REFUSALS.lock() {
        r.answered(false);
    }
    if let Ok(mut g) = OFFER.lock() {
        *g = None;
    }
    set_state(State::Idle);
}

/// Перезапуск после выхода из окна.
pub fn request_restart() {
    RESTART.store(true, Ordering::Relaxed);
}

/// Выход из окна: перезапуск, если обновление установлено, — один раз. Зовётся из `exiting` окна, пока окно и
/// видеокарта ещё не разобраны, и запасом —
/// после цикла окна.
pub fn relaunch_if_requested() {
    if !RESTART.swap(false, Ordering::Relaxed) {
        return;
    }
    let Some(exe) = EXE.get() else {
        return;
    };
    let run = Running::this();
    let exe = &exe.parent().map_or(exe.clone(), |k| run.restart_target(k));
    let args = relaunch_args(std::env::args_os().skip(1));
    match std::process::Command::new(exe).args(args).spawn() {
        Ok(_) => eprintln!("обновление: перезапуск {}", exe.display()),
        Err(e) => eprintln!("обновление: перезапуск {}: {e}", exe.display()),
    }
}

/// Ключи перезапуска: те же, кроме шагов без рук (`--form-steps` — для одного запуска).
fn relaunch_args(args: impl Iterator<Item = std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    let mut out = vec![];
    let mut skip = false;
    for a in args {
        if std::mem::take(&mut skip) {
            continue;
        }
        let s = a.to_string_lossy();
        if s == "--form-steps" {
            skip = true;
            continue;
        }
        if s.starts_with("--form-steps=") {
            continue;
        }
        out.push(a);
    }
    out
}

fn run_async<T>(f: impl std::future::Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(f)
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

/// Опись, подпись и умеет ли сервер продолжать раздачу.
type Answer = (Vec<u8>, Vec<u8>, bool);

/// Опись сервера `addr`: `None` — сервер обновлений не раздаёт.
async fn fetch(addr: &str, build: &str) -> Result<Option<Answer>, String> {
    let mut s = connect(addr).await?;
    write_msg(
        &mut s,
        &ClientMsg::UpdateCheck {
            build: build.to_string(),
        },
    )
    .await
    .map_err(|e| e.to_string())?;
    match tokio::time::timeout(REPLY, mv_proto::read_update_manifest(&mut s)).await {
        Ok(Ok((ServerMsg::UpdateManifest { text, .. }, _))) if text.is_empty() => Ok(None),
        Ok(Ok((ServerMsg::UpdateManifest { text, sig }, resume))) => Ok(Some((text, sig, resume))),
        Ok(Ok((ServerMsg::Error(e), _))) if e.starts_with("не удалось прочитать запрос") => {
            Ok(None)
        }
        Ok(Ok((ServerMsg::Error(e), _))) => Err(format!("{addr}: {e}")),
        Ok(Ok(_)) => Err(format!("{addr} ответил не описью обновления")),
        Ok(Err(_)) => Ok(None),
        Err(_) => Err(format!("сервер {addr} не ответил на проверку обновления")),
    }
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

/// Файл `f` лежит в папке `dir` тот же (размер и sha256).
fn same(dir: &Path, f: &UpdateFile) -> bool {
    let p = dir.join(&f.path);
    std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() == f.size)
        && sha256_file(&p).is_ok_and(|h| h == f.sha256)
}

pub async fn check_servers(
    addrs: &[String],
    kit: &Path,
    key: &[u8; 32],
    run: &Running,
    deep: bool,
) -> Result<Outcome, String> {
    let local = local_manifest(kit);
    let mut build = local
        .as_ref()
        .map_or("dev".to_string(), |m| m.build.clone());
    // Журналу сервера: по одной описи старую программу не видно.
    if local.as_ref().is_some_and(|m| m.protocol != run.protocol) {
        build.push_str(&format!(" (программа {})", run.protocol));
    }
    let build = build.as_str();
    let mut best: Option<(String, Answer, Manifest)> = None;
    let mut why = vec![];
    for a in addrs {
        match fetch(a, build).await {
            Ok(Some((text, sig, resume))) => {
                let m = update::verify_with(key, &text, &sig).and_then(|_| {
                    std::str::from_utf8(&text)
                        .map_err(|e| e.to_string())
                        .and_then(Manifest::parse)
                });
                match m {
                    Ok(m) if best.as_ref().is_none_or(|b| m.seq > b.2.seq) => {
                        best = Some((a.clone(), (text, sig, resume), m));
                    }
                    Ok(_) => {}
                    Err(e) => why.push(format!("{a}: {e}")),
                }
            }
            Ok(None) => why.push(format!("{a} не раздаёт обновления (сервер старой сборки)")),
            Err(e) => why.push(e),
        }
    }
    let Some((addr, (text, sig, resume), remote)) = best else {
        return Ok(Outcome::NoServer(why.join("\n")));
    };
    let local_seq = local.as_ref().map_or(0, |m| m.seq);
    let stale = remote.protocol != run.protocol;
    let repair = remote.seq == local_seq;
    if remote.seq < local_seq {
        return Ok(Outcome::Older(remote.build, stale));
    }
    if repair && !deep && !stale {
        return Ok(Outcome::Latest(remote.build));
    }
    let kit2 = kit.to_path_buf();
    let files = remote.files.clone();
    let (need, have) = tokio::task::spawn_blocking(move || {
        let need: Vec<UpdateFile> = files.into_iter().filter(|f| !same(&kit2, f)).collect();
        let staging = kit2.join(update::STAGING);
        let have = need.iter().map(|f| got_before(&staging, f, resume)).sum();
        (need, have)
    })
    .await
    .map_err(|e| e.to_string())?;
    let offer = Offer {
        addr,
        text,
        sig,
        remote,
        need,
        resume,
        have,
        repair,
    };
    if offer.need.is_empty() {
        // Файлы уже те (замена прервалась до описи): только опись.
        if !repair {
            write_manifest(kit, &offer)?;
        }
        // Работает файл комплекта, и он верный: при запуске переспрашивать нечего, игроку — перезапуск.
        let other = stale && (deep || !run.listed(&offer.remote));
        let b = offer.remote.build;
        return Ok(if other {
            Outcome::OtherProgram(b)
        } else {
            Outcome::Latest(b)
        });
    }
    Ok(Outcome::Offer(offer))
}

/// Ход докачки: байт докачано, из скольких.
pub type Report<'a> = &'a dyn Fn(u64, u64);

/// Временный файл докачки `f`: начало sha256 в имени — кусок прошлой версии к новой не приклеится.
fn part_of(staging: &Path, f: &UpdateFile) -> PathBuf {
    let sha: String = f.sha256[..4].iter().map(|b| format!("{b:02x}")).collect();
    with_suffix(&staging.join(&f.path), &format!(".{sha}.mvpart"))
}

/// Сколько байт файла `f` скачано раньше: целиком или кусок, с которого сервер продолжит (`resume`).
fn got_before(staging: &Path, f: &UpdateFile, resume: bool) -> u64 {
    if same(staging, f) {
        return f.size;
    }
    match std::fs::metadata(part_of(staging, f)) {
        Ok(m) if resume && m.len() <= f.size => m.len(),
        _ => 0,
    }
}

/// Докачка файлов предложения в `.mv-update` папки `kit`; уже докачанные (sha256 сходится) не качаются.
pub async fn download_all(offer: &Offer, kit: &Path, report: Report<'_>) -> Result<(), String> {
    let staging = kit.join(update::STAGING);
    std::fs::create_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let total = offer.bytes();
    let mut base = 0u64;
    let mut left: Vec<UpdateFile> = vec![];
    for f in &offer.need {
        if same(&staging, f) {
            base += f.size;
        } else {
            left.push(f.clone());
        }
    }
    let (mut done, mut fails, mut high) = (0usize, 0u32, 0u64);
    while done < left.len() {
        // Сначала — что уже лежит кусками: полоса не прыгает назад при повторе.
        let from: Vec<u64> = left[done..]
            .iter()
            .map(|f| got_before(&staging, f, offer.resume))
            .collect();
        let parts: u64 = from.iter().sum();
        report(base + parts, total);
        let fresh = std::sync::atomic::AtomicU64::new(0);
        let count = |k: u64| {
            QUEUED.store(false, Ordering::Relaxed);
            let k = fresh.fetch_add(k, Ordering::Relaxed) + k;
            report((base + parts + k).min(total), total);
        };
        let (n, bytes, err) = download(offer, &staging, (&left[done..], &from), &count).await;
        let reached = base + parts + fresh.load(Ordering::Relaxed);
        if n > 0 {
            fails = 0;
        }
        done += n;
        base += bytes;
        let Some(e) = err else {
            continue;
        };
        if e.contains(BUSY) {
            if !QUEUED.swap(true, Ordering::Relaxed) {
                eprintln!("обновление: {e} — ждём в очереди");
            }
            tokio::time::sleep(BUSY_WAIT).await;
            continue;
        }
        // Сервер без докачки каждый раз присылает начало файла. Один и тот же кусок не даёт новых попыток.
        if reached > high && !e.contains(SPOILED) {
            high = reached;
            fails = 0;
        }
        fails += 1;
        if fails >= TRIES {
            return Err(e);
        }
        eprintln!("обновление: {e} — повтор");
        if !cfg!(test) {
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }
    Ok(())
}

// По одному запросу на соединение, с нулевого номера файла. В postcard
// резервируем 10 байт на каждую длину и смещение, 20 на вариант и число файлов.
fn update_request(files: &[UpdateFile], from: &[u64], resume: bool) -> (usize, ClientMsg) {
    let mut space = mv_proto::CLIENT_FRAME_MAX - 20;
    let n = files
        .iter()
        .position(|f| {
            let len = f.path.len() + 20;
            if len > space {
                return true;
            }
            space -= len;
            false
        })
        .unwrap_or(files.len())
        .max(1);
    let files = &files[..n];
    let paths = files.iter().map(|f| f.path.clone());
    let ask = if resume {
        ClientMsg::UpdateGetFrom {
            files: paths.zip(from.iter().copied()).collect(),
        }
    } else {
        ClientMsg::UpdateGet {
            files: paths.collect(),
        }
    };
    (n, ask)
}

/// Одна раздача файлов `files` по порядку, каждого — с байта `from`: (докачано файлов, их байт, ошибка, если раздача
/// оборвалась). `count` — сколько байт пришло.
async fn download(
    offer: &Offer,
    staging: &Path,
    (files, from): (&[UpdateFile], &[u64]),
    count: &dyn Fn(u64),
) -> (usize, u64, Option<String>) {
    let mut s = match connect(&offer.addr).await {
        Ok(s) => s,
        Err(e) => return (0, 0, Some(e)),
    };
    let (n_files, ask) = update_request(files, from, offer.resume);
    let files = &files[..n_files];
    if let Err(e) = write_msg(&mut s, &ask).await {
        return (0, 0, Some(e.to_string()));
    }
    let (mut n, mut bytes) = (0usize, 0u64);
    for (i, (f, &from)) in files.iter().zip(from).enumerate() {
        match receive(&mut s, staging, (i as u32, f, from), count).await {
            Ok(()) => {
                n += 1;
                bytes += f.size;
            }
            Err(e) => return (n, bytes, Some(e)),
        }
    }
    (n, bytes, None)
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Файл `f` (номер `i` в раздаче) с байта `from` — в `.mvpart` со sha256, затем на его место в папке докачки.
async fn receive(
    s: &mut tokio::net::TcpStream,
    staging: &Path,
    (i, f, from): (u32, &UpdateFile, u64),
    count: &dyn Fn(u64),
) -> Result<(), String> {
    let dst = staging.join(&f.path);
    if let Some(dir) = dst.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let part = part_of(staging, f);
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
        old
    } else {
        std::fs::File::create(&part).map_err(lost)?
    };
    let mut got = from;
    while got < f.size {
        let m = match tokio::time::timeout(CHUNK_WAIT, read_msg::<_, ServerMsg>(s)).await {
            Ok(Ok(m)) => m,
            Ok(Err(e)) => return Err(format!("загрузка оборвалась: {e}")),
            Err(_) => return Err("сервер перестал присылать файлы".into()),
        };
        match m {
            ServerMsg::UpdateData {
                file,
                data,
                deflate,
            } if file == i => {
                let data = mv_server::modfiles::unpack(data, deflate)?;
                if got + data.len() as u64 > f.size {
                    return Err(format!("файл «{}» пришёл длиннее описи", f.path));
                }
                out.write_all(&data).map_err(lost)?;
                h.update(&data);
                got += data.len() as u64;
                count(data.len() as u64);
            }
            ServerMsg::Error(e) => return Err(e),
            _ => return Err(format!("сервер прислал не тот кусок файла «{}»", f.path)),
        }
    }
    // На диск — до переименования: пропади питание сразу после замены, файл комплекта оказался бы пустым.
    out.sync_all().map_err(|e| e.to_string())?;
    drop(out);
    if <[u8; 32]>::from(h.finalize()) != f.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(format!("файл «{}» {SPOILED}", f.path));
    }
    std::fs::rename(&part, &dst).map_err(|e| format!("{}: {e}", dst.display()))
}

/// Опись и подпись сервера — в папку `kit` (через временные файлы: сперва готовы оба). Встал только один — прежний назад.
fn write_manifest(kit: &Path, offer: &Offer) -> Result<(), String> {
    let sig: [u8; 64] = offer
        .sig
        .as_slice()
        .try_into()
        .map_err(|_| "подпись не той длины".to_string())?;
    let tmp = |name: &str| kit.join(format!("{name}.tmp"));
    let put = |name: &str, data: &[u8]| {
        std::fs::File::create(tmp(name))
            .and_then(|mut f| f.write_all(data).and_then(|()| f.sync_all()))
            .map_err(|e| format!("{}: {e}", tmp(name).display()))
    };
    let set =
        |name: &str| std::fs::rename(tmp(name), kit.join(name)).map_err(|e| format!("{name}: {e}"));
    let (sign, text) = (update::SIGNATURE, update::MANIFEST);
    let was = match std::fs::read(kit.join(sign)) {
        Ok(d) => Some(d),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("не удалось прочитать прежнюю подпись: {e}")),
    };
    let done = put(sign, update::sig_to_text(&sig).as_bytes())
        .and_then(|()| put(text, &offer.text))
        .and_then(|()| set(sign))
        .and_then(|()| {
            set(text).map_err(|cause| {
                let path = kit.join(sign);
                let restored = match &was {
                    Some(d) => put(sign, d).and_then(|()| set(sign)).and_then(|()| {
                        if std::fs::read(&path).as_ref().ok() == Some(d) {
                            Ok(())
                        } else {
                            Err("подпись после возврата не совпала".into())
                        }
                    }),
                    None => std::fs::remove_file(&path).map_err(|e| e.to_string()),
                };
                match restored {
                    Ok(()) => cause,
                    Err(e) => format!("{cause}. Требуется восстановление подписи: {e}"),
                }
            })
        });
    if done.is_err() {
        for name in [sign, text] {
            let _ = std::fs::remove_file(tmp(name));
        }
    }
    done
}

/// Старое имя работающей программы должно оставаться доступным и во время замены.
/// Второе имя сохраняет прежнюю версию, переименование нового файла переключает путь запуска за один шаг.
/// Второго имени файловая система не даёт (exFAT, FAT32) — прежний файл уходит под него сам, как и остальные. Итог — осталось ли прежнее имя.
fn backup(dst: &Path, old: &Path, program: bool) -> std::io::Result<bool> {
    backup_with(dst, old, program, |a, b| std::fs::hard_link(a, b))
}

fn backup_with(
    dst: &Path,
    old: &Path,
    program: bool,
    link: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> std::io::Result<bool> {
    if program && link(dst, old).is_ok() {
        return Ok(true);
    }
    std::fs::rename(dst, old).map(|()| false)
}

/// Что уже поменялось на диске. У прежнего файла сохраняем также сумму для проверки отката.
struct Change {
    dst: PathBuf,
    old: Option<(PathBuf, [u8; 32])>,
    staged: Option<PathBuf>,
    /// Прежний файл сохранён вторым именем: своё место он освободил, только когда на него встал новый.
    linked: bool,
}

fn replace_one(
    kit: &Path,
    staging: &Path,
    f: &UpdateFile,
    moved: &mut Vec<Change>,
) -> Result<(), String> {
    let dst = kit.join(&f.path);
    let program = update::path_key(&f.path) == PROGRAM;
    let error = |e| format!("«{}»: {e}", f.path);
    let mut linked = false;
    let old = if dst.try_exists().map_err(error)? {
        let to = with_suffix(&dst, update::OLD);
        let hash = sha256_file(&dst).map_err(error)?;
        if to.try_exists().map_err(error)? {
            std::fs::remove_file(&to).map_err(error)?;
        }
        linked = backup(&dst, &to, program).map_err(|e| format!(
            "Не удалось сохранить прежний «{}» ({e}). Закройте программы из папки Multiverse и повторите.",
            f.path
        ))?;
        Some((to, hash))
    } else {
        None
    };
    let src = staging.join(&f.path);
    let mut r = dst
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::rename(&src, &dst));
    // Заменить работающую программу разом даёт не всякая Windows: тогда — прежним путём, в два имени.
    if r.is_err()
        && linked
        && let Some((to, _)) = &old
        && std::fs::remove_file(to).is_ok()
    {
        std::fs::rename(&dst, to).map_err(error)?;
        linked = false;
        r = std::fs::rename(&src, &dst);
    }
    moved.push(Change {
        dst,
        old,
        staged: r.is_ok().then_some(src),
        linked,
    });
    r.map_err(error)
}

fn rollback(moved: &[Change], cause: String) -> String {
    let mut errors = vec![];
    for change in moved.iter().rev() {
        let dst = &change.dst;
        if let Some(new) = &change.staged {
            // Как и при установке, не оставлять ярлык без программы между двумя операциями.
            if let Err(e) = backup(dst, new, change.linked) {
                errors.push(format!(
                    "{}: не удалось вернуть загрузку ({e})",
                    dst.display()
                ));
            }
        }
        if let Some((old, hash)) = &change.old {
            let restore = if change.linked && change.staged.is_none() {
                // Новое имя не встало, прежний файл ещё на месте.
                std::fs::remove_file(old)
            } else {
                std::fs::rename(old, dst)
            };
            if let Err(e) = restore {
                errors.push(format!(
                    "{}: не удалось вернуть прежний файл ({e})",
                    dst.display()
                ));
            }
            if !sha256_file(dst).is_ok_and(|h| h == *hash) {
                errors.push(format!(
                    "{}: прежний файл не прошёл проверку",
                    dst.display()
                ));
            }
        } else if dst.try_exists().unwrap_or(true) {
            errors.push(format!("{}: новый файл остался на месте", dst.display()));
        }
    }
    if errors.is_empty() {
        cause
    } else {
        format!(
            "{cause}\nТребуется восстановление комплекта:\n{}",
            errors.join("\n")
        )
    }
}

/// Замена: файл за файлом — свой в `*.mvold`, докачанный на его место, программа комплекта последней, затем опись; что-то
/// не вышло — всё назад. Оборвалась — без файла остаётся самое большее один, и его вернёт [`cleanup`].
pub fn apply(kit: &Path, offer: &Offer) -> Result<(), String> {
    let _swap = SWAP.lock().unwrap_or_else(|e| e.into_inner());
    let staging = kit.join(update::STAGING);
    let mut moved = vec![];
    let mut order: Vec<&UpdateFile> = offer.need.iter().collect();
    order.sort_by_key(|f| update::path_key(&f.path) == PROGRAM);
    for f in order {
        replace_one(kit, &staging, f, &mut moved).map_err(|e| rollback(&moved, e))?;
    }
    // Новая версия — только если на месте и правда новые файлы.
    if let Some(f) = offer.need.iter().find(|f| !same(kit, f)) {
        return Err(rollback(
            &moved,
            format!("«{}» после замены остался прежним или пропал.", f.path),
        ));
    }
    // Опись не записалась — и файлы прежние: новые рядом со старой описью проверка сочла бы испорченными.
    write_manifest(kit, offer).map_err(|e| rollback(&moved, e))?;
    let _ = std::fs::remove_dir_all(&staging);
    eprintln!(
        "обновление: версия {} — файлов заменено {}",
        offer.remote.build,
        offer.need.len()
    );
    Ok(())
}

/// Убрать `*.mvold` файлов описи папки `kit` (прошлая замена); итог — сколько убрано. Замена оборвалась — нового файла нет
/// или он не по описи, — прежний возвращается на место: разницу докачает следующая проверка.
pub fn cleanup(kit: &Path) -> usize {
    let Some(m) = local_manifest(kit) else {
        return 0;
    };
    let mut gone = 0;
    for f in &m.files {
        let dst = kit.join(&f.path);
        let old = with_suffix(&dst, update::OLD);
        if !old.is_file() {
            continue;
        }
        // По содержимому: недописанный или чужой файл бывает и той же длины.
        if same(kit, f) {
            gone += usize::from(std::fs::remove_file(&old).is_ok());
        } else {
            let r = std::fs::rename(&old, &dst);
            eprintln!(
                "обновление: замена не кончилась, прежний «{}» — на место: {r:?}",
                f.path
            );
        }
    }
    gone
}
