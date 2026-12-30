//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.

use super::kit;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Окно игры (HWND) — владелец лаунчера.
static HOST: AtomicIsize = AtomicIsize::new(0);
/// Лаунчер открыт: окно игры не сворачивается при потере фокуса (`display`).
static OPEN: AtomicBool = AtomicBool::new(false);
/// Процесс лаунчера (0 — нет): его окна и его бой — «свои» для фокуса.
static PID: AtomicU32 = AtomicU32::new(0);

/// Запомнить окно игры (после создания окна).
pub fn set_host(w: &winit::window::Window) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(h) = w.window_handle()
        && let RawWindowHandle::Win32(h) = h.as_raw()
    {
        HOST.store(h.hwnd.get(), Ordering::Relaxed);
    }
}

/// Лаунчер закрылся: фокус — окну игры (запасной путь; сам лаунчер отдаёт его, закрываясь).
pub fn focus_host() {
    let h = HOST.load(Ordering::Relaxed);
    if h == 0 {
        return;
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};
        // SAFETY: окно своё; отказ системы (чужое окно впереди) — не ошибка.
        unsafe {
            let w = HWND(h as *mut std::ffi::c_void);
            if GetForegroundWindow() != w {
                let _ = SetForegroundWindow(w);
            }
        }
    }
}

/// Лаунчер открыт поверх окна игры.
pub fn open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

/// Активное окно — своё: игры, лаунчера или его боя; нет активного или
/// оно — оболочки Windows ([`SHELL`]) — тоже своё (миг переключения: так система отдаёт фокус, когда закрылось
/// активное окно, — конец боя). Чужое — игрок ушёл в другую программу: игра сворачивается, как без лаунчера
/// (`display`), иначе её окно и лаунчер «поверх всех» закрыли бы всё.
pub fn foreground_ours() -> bool {
    let Some((pid, class)) = foreground() else {
        return true;
    };
    if SHELL.contains(&class.as_str()) {
        return true;
    }
    let launcher = PID.load(Ordering::Relaxed);
    if pid == std::process::id() || (launcher != 0 && pid == launcher) {
        return true;
    }
    if launcher == 0 {
        return false;
    }
    // Родителя спрашиваем один раз на процесс: список процессов — не на каждый кадр.
    static SEEN: std::sync::Mutex<(u32, u32, bool)> = std::sync::Mutex::new((0, 0, false));
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.0 != pid || seen.1 != launcher {
        *seen = (pid, launcher, parent_of(pid) == Some(launcher));
    }
    seen.2
}

/// Окна оболочки Windows: рабочий стол, панель задач, переключатель Alt+Tab, окно-перевалка смены активного окна.
/// Фокус у них — не чужая программа, а переход.
pub const SHELL: [&str; 7] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "MultitaskingViewFrame",
    "XamlExplorerHostIslandWindow",
    "ForegroundStaging",
];

pub fn foreground_desc() -> String {
    match foreground() {
        Some((pid, class)) => {
            let exe = processes()
                .into_iter()
                .find(|(p, _, _)| *p == pid)
                .map_or_else(|| "?".into(), |(_, _, e)| e);
            format!("pid {pid}, {exe}, окно {class}")
        }
        None => "нет активного окна".into(),
    }
}

pub fn old_lobby() -> bool {
    std::env::var("MV_MP_LOBBY").is_ok_and(|v| v.trim().eq_ignore_ascii_case("old"))
}

/// Лаунчер комплекта.
pub fn exe_of(root: &Path) -> PathBuf {
    root.join(r"FightsLab\MatrixNetLauncher.exe")
}

/// Ключи запуска: окно-владелец, сервер этого запуска, выбор модов боя (пусто — без модов, как у боя кампании), имя
/// игрока (пустое не передаётся — у лаунчера своё из ini).
pub fn args(host: isize, server: &str, mods: &str, name: &str) -> Vec<String> {
    let mut a = vec![
        format!("--host={host}"),
        format!("--server={server}"),
        format!("--mods={mods}"),
    ];
    let name = name.trim();
    if !name.is_empty() {
        a.push(format!("--name={name}"));
    }
    a
}

const NO_KIT: &str = "Не найден комплект MatrixNet для планетарных боёв.\n\nОн лежит в папке MatrixNet рядом с \
                      Multiverse.exe. Переустановите комплект Multiverse.";

const PREPARE_LIMIT: Duration = Duration::from_secs(120);

fn check_prepare_time(elapsed: Duration) -> Result<bool, String> {
    if elapsed >= PREPARE_LIMIT {
        return Err("Подготовка MatrixNet заняла больше двух минут. Запустите MatrixNet.exe отдельно и повторите попытку.".into());
    }
    Ok(true)
}

enum Stage {
    Prepare(Child, Instant),
    /// Лаунчер открыт.
    Run(Child),
}

/// Открытый лаунчер (или первый запуск комплекта перед ним).
pub struct Run {
    stage: Stage,
    exe: PathBuf,
    args: Vec<String>,
    /// Идёт бой: музыка меню выключена.
    battle: bool,
    /// Когда последний раз смотрели список процессов (мс от старта).
    looked: Option<std::time::Instant>,
}

impl Run {
    /// Открыть лаунчер: комплект — как у боя кампании ([`kit::candidates`]), не готов — сперва его первый запуск.
    pub fn start(game: Option<&Path>, name: &str) -> Result<Run, String> {
        let set = kit::Settings::load();
        let saved = (!set.kit.is_empty()).then(|| PathBuf::from(&set.kit));
        let root = kit::candidates(saved.as_deref(), game)
            .into_iter()
            .next()
            .ok_or_else(|| NO_KIT.to_string())?;
        let exe = exe_of(&root);
        if !exe.is_file() {
            return Err(format!(
                "В комплекте MatrixNet нет лаунчера:\n{}\n\nПереустановите комплект Multiverse.",
                exe.display()
            ));
        }
        let host = HOST.load(Ordering::Relaxed);
        let mut args = args(host, &kit::server(), &set.mods, name);
        // Проверки без рук: ключи лаунчера сверх своих.
        if let Ok(extra) = std::env::var("MV_LAUNCHER_ARGS") {
            args.extend(extra.split_whitespace().map(String::from));
        }
        let stage = match kit::ready(&root) {
            Ok(_) => Stage::Run(spawn(&exe, &args)?),
            Err(why) => {
                let Some(game) = game else {
                    return Err(why);
                };
                println!(
                    "лаунчер MatrixNet: первый запуск комплекта {}",
                    root.display()
                );
                Stage::Prepare(
                    prepare(&root, game).map_err(|e| format!("{why}\n\n{e}"))?,
                    Instant::now(),
                )
            }
        };
        OPEN.store(true, Ordering::Relaxed);
        println!("лаунчер MatrixNet: {}", exe.display());
        Ok(Run {
            stage,
            exe,
            args,
            battle: false,
            looked: None,
        })
    }

    pub fn preparing(&self) -> bool {
        matches!(self.stage, Stage::Prepare(..))
    }

    /// Шаг кадра: `Ok(true)` — лаунчер открыт, `Ok(false)` — закрыт, `Err` — не открылся (текст игроку).
    pub fn poll(&mut self) -> Result<bool, String> {
        match &mut self.stage {
            Stage::Prepare(c, since) => match c.try_wait() {
                Ok(None) => check_prepare_time(since.elapsed()),
                Ok(Some(st)) if st.success() => {
                    println!("лаунчер MatrixNet: комплект готов");
                    self.stage = Stage::Run(spawn(&self.exe, &self.args)?);
                    Ok(true)
                }
                Ok(Some(st)) => Err(format!(
                    "Первый запуск комплекта MatrixNet не удался (код {}).\n\nЗапустите MatrixNet.exe из папки \
                     MatrixNet рядом с Multiverse.exe — он скажет, чего не хватает.",
                    st.code().unwrap_or(-1)
                )),
                Err(e) => Err(format!("Первый запуск комплекта MatrixNet: {e}")),
            },
            Stage::Run(c) => match c.try_wait() {
                Ok(None) => {
                    let pid = c.id();
                    if self.looked.is_none_or(|t| t.elapsed().as_millis() >= 1000) {
                        self.looked = Some(std::time::Instant::now());
                        let battle = child_named(pid, "MatrixGame.exe");
                        if battle != self.battle {
                            println!(
                                "лаунчер MatrixNet: бой {}",
                                if battle {
                                    "идёт — музыка меню молчит"
                                } else {
                                    "кончился"
                                }
                            );
                        }
                        self.battle = battle;
                    }
                    Ok(true)
                }
                Ok(Some(st)) => {
                    println!("лаунчер MatrixNet закрыт ({st})");
                    Ok(false)
                }
                Err(e) => Err(format!("Лаунчер MatrixNet: {e}")),
            },
        }
    }

    /// Идёт бой лаунчера.
    pub fn battle(&self) -> bool {
        self.battle
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // Отмена и истечение срока прерывают только подготовку, не открытый лаунчер.
        if let Stage::Prepare(c, _) = &mut self.stage
            && c.kill().is_ok()
        {
            let _ = c.wait();
        }
        OPEN.store(false, Ordering::Relaxed);
        PID.store(0, Ordering::Relaxed);
    }
}

fn spawn(exe: &Path, args: &[String]) -> Result<Child, String> {
    let dir = exe.parent().unwrap_or(Path::new("."));
    println!("MatrixNet: запускаем {} в {}", exe.display(), dir.display());
    let c = detached(exe)
        .args(args)
        .current_dir(dir)
        .spawn()
        .map_err(|e| {
            eprintln!("MatrixNet: запуск процесса {} из {}: {e} ({:?})",exe.display(),dir.display(),e.raw_os_error());
            format!("Windows не смогла открыть MatrixNet. {e}\n\nПроверьте запуск этого файла отдельно и целостность комплекта.\n{}",exe.display())
        })?;
    println!("MatrixNet: процесс {} запущен", c.id());
    PID.store(c.id(), Ordering::Relaxed);
    Ok(c)
}

/// И при подготовке, и при запуске у клиента может не быть консоли.
fn detached(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

fn prepare_command(root: &Path, game: &Path) -> Command {
    let mut c = detached(&root.join("MatrixNet.exe"));
    c.arg("-install").arg(game).current_dir(root);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

fn prepare(root: &Path, game: &Path) -> Result<Child, String> {
    let mut c = prepare_command(root, game);
    c.spawn().map_err(|e| {
        format!(
            "Не удалось запустить {}: {e}",
            Path::new(c.get_program()).display()
        )
    })
}

/// Процесс активного окна и класс окна.
#[cfg(windows)]
fn foreground() -> Option<(u32, String)> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId,
    };
    // SAFETY: только чтение: активное окно, номер его процесса и имя класса в свой буфер.
    unsafe {
        let w = GetForegroundWindow();
        if w.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, Some(&mut pid));
        let mut buf = [0u16; 128];
        let n = GetClassNameW(w, &mut buf).max(0) as usize;
        (pid != 0).then(|| (pid, String::from_utf16_lossy(&buf[..n.min(buf.len())])))
    }
}

#[cfg(not(windows))]
fn foreground() -> Option<(u32, String)> {
    None
}

/// Есть дочерний процесс `parent` с именем `name` (без учёта регистра).
fn child_named(parent: u32, name: &str) -> bool {
    processes()
        .iter()
        .any(|(_, pp, exe)| *pp == parent && exe.eq_ignore_ascii_case(name))
}

/// Родитель процесса `pid`.
fn parent_of(pid: u32) -> Option<u32> {
    processes()
        .into_iter()
        .find(|(p, _, _)| *p == pid)
        .map(|(_, pp, _)| pp)
}

/// Процессы:.
#[cfg(windows)]
fn processes() -> Vec<(u32, u32, String)> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    // SAFETY: снимок процессов закрывается здесь же; запись — своя, с заданным размером.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let len = e
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(e.szExeFile.len());
            out.push((
                e.th32ProcessID,
                e.th32ParentProcessID,
                String::from_utf16_lossy(&e.szExeFile[..len]),
            ));
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

#[cfg(not(windows))]
fn processes() -> Vec<(u32, u32, String)> {
    Vec::new()
}
