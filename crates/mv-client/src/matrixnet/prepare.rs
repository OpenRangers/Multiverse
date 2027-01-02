use super::kit;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Пока подготовка идёт.
pub const WAIT: &str =
    "Готовлю планетарные бои из данных вашей игры. Обычно это меньше минуты — подождите немного.";

const LIMIT: Duration = Duration::from_secs(600);

/// Держит тот, кто готовит: второй Multiverse на том же комплекте ждёт первого.
const LOCK: &str = "Multiverse.lock";

/// Дело подготовки одной папки.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    /// Кончилась; `Err` — текст игроку.
    Done(Result<(), String>),
}

static JOBS: Mutex<Vec<(PathBuf, State)>> = Mutex::new(Vec::new());

fn set(root: &Path, s: State) {
    let mut jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
    match jobs.iter_mut().find(|j| j.0 == root) {
        Some(j) => j.1 = s,
        None => jobs.push((root.to_path_buf(), s)),
    }
}

pub fn state(root: &Path) -> Option<State> {
    let jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
    jobs.iter().find(|j| j.0 == root).map(|j| j.1.clone())
}

pub fn running(root: &Path) -> bool {
    state(root) == Some(State::Running)
}

/// Готовить комплект `root` из игры `game`; уже готовится — ничего.
pub fn begin(root: &Path, game: &Path) {
    let game = std::path::absolute(game).unwrap_or_else(|_| game.to_path_buf());
    let dir = root.to_path_buf();
    begin_with(root, move || work(&dir, &game));
}

fn begin_with(root: &Path, work: impl FnOnce() -> Result<(), String> + Send + 'static) {
    if running(root) {
        return;
    }
    set(root, State::Running);
    let dir = root.to_path_buf();
    let run = move || {
        let r = work().map_err(|why| {
            eprintln!("MatrixNet: подготовка не вышла — {why}");
            failed(&why)
        });
        set(&dir, State::Done(r));
    };
    if let Err(e) = std::thread::Builder::new().spawn(run) {
        set(root, State::Done(Err(failed(&e.to_string()))));
    }
}

fn failed(why: &str) -> String {
    format!(
        "Подготовить планетарные бои не вышло: {why}.\n\nПроверьте, цела ли игра (в Steam и GOG есть проверка файлов), \
         есть ли место на диске и не остановил ли антивирус MatrixNet.exe. Потом перезапустите Multiverse: подготовка \
         пойдёт заново."
    )
}

/// Запуск игры: комплект рядом с программой не готов или его подготовку оборвали посреди текстур — доделать в фоне.
pub fn at_start(game: &Path) {
    if let Some(root) = kit::bundled().filter(|r| unfinished(r)) {
        println!(
            "MatrixNet: комплект {} не готов — готовим в фоне",
            root.display()
        );
        begin(&root, game);
    }
}

/// Без движка подготовка не поможет: об этом скажет [`kit::ready`].
fn unfinished(root: &Path) -> bool {
    kit::exe_of(root).is_file() && (kit::lacks(root).is_some() || !kit::painted(root))
}

/// Комплект к бою — путь к движку. Комплект рядом с программой, который не готов, начинает готовиться сам; чужую папку
/// без спроса не трогаем — её текст говорит, что сделать.
pub fn ready(root: &Path, game: Option<&Path>) -> Result<PathBuf, String> {
    if running(root) {
        return Err(WAIT.into());
    }
    let why = match kit::ready(root) {
        Ok(exe) => return Ok(exe),
        Err(e) => e,
    };
    if let Some(State::Done(Err(e))) = state(root) {
        return Err(e);
    }
    match game {
        Some(game) if kit::bundled().as_deref() == Some(root) && unfinished(root) => {
            begin(root, game);
            Err(WAIT.into())
        }
        _ => Err(why),
    }
}

fn work(root: &Path, game: &Path) -> Result<(), String> {
    let start = Instant::now();
    let lock = std::fs::File::create(root.join(LOCK));
    let _lock = lock
        .and_then(|f| f.lock().map(|()| f))
        .map_err(|e| format!("в папку {} нельзя записывать ({e})", root.display()))?;
    if !unfinished(root) {
        return Ok(());
    }
    let (status, said) = run(install(root, game), LIMIT)?;
    println!(
        "MatrixNet: подготовка из {} — {status}, {} с",
        game.display(),
        start.elapsed().as_secs()
    );
    for l in said.lines() {
        println!("MatrixNet:   {l}");
    }
    // Код выхода не судья: с нечитаемым `robots.pkg` он 0, а списка карт нет.
    match kit::lacks(root) {
        None => Ok(()),
        Some(f) => Err(format!("нет {f}{}", reason(&said))),
    }
}

fn reason(said: &str) -> String {
    let bad: Vec<&str> = said
        .lines()
        .map(str::trim)
        .filter(|l| l.contains("не вышло") || l.starts_with("нет "))
        .collect();
    if bad.is_empty() {
        String::new()
    } else {
        format!(" (MatrixNet: {})", bad.join("; "))
    }
}

fn install(root: &Path, game: &Path) -> Command {
    let mut c = Command::new(root.join("MatrixNet.exe"));
    c.arg("-install").arg(game).current_dir(root);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// Дождаться программы не дольше `limit`: чем кончилась и что напечатала.
fn run(mut c: Command, limit: Duration) -> Result<(ExitStatus, String), String> {
    let mut p = c
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            let exe = Path::new(c.get_program()).display().to_string();
            format!("не удалось запустить {exe} ({e})")
        })?;
    let pipe = p.stdout.take();
    let said = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut b);
        }
        b
    });
    let end = Instant::now() + limit;
    loop {
        if let Some(st) = p.try_wait().map_err(|e| e.to_string())? {
            return Ok((st, text(&said.join().unwrap_or_default())));
        }
        if Instant::now() >= end {
            let _ = p.kill();
            let _ = p.wait();
            return Err(format!(
                "MatrixNet.exe не закончил за {} мин",
                limit.as_secs() / 60
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Вывод программы .NET: UTF-8, страница консоли (866) или Windows (1251) — у какой вышло больше русских строчных букв.
fn text(b: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_string();
    }
    let of = |e: &'static encoding_rs::Encoding| e.decode(b).0.into_owned();
    let letters = |s: &String| s.chars().filter(|c| ('а'..='я').contains(c)).count();
    let (dos, win) = (of(encoding_rs::IBM866), of(encoding_rs::WINDOWS_1251));
    if letters(&dos) > letters(&win) {
        dos
    } else {
        win
    }
}
