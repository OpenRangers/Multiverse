//! Экран — планетарному бою. Движок боя рисует через Direct3D 9 и просит
//! устройство один раз: пока экран монопольно у другой программы, Windows отвечает «устройство потеряно», и бой падает с
//! окном «D3D9 CreateDevice failed». Держит экран наше
//! же окно: монопольный режим оно отдаёт, только потеряв фокус, — а движок к этому мигу уже спросил.
//!
//! Поэтому запуск боя из полного экрана идёт в три шага: окно отпускает экран (`display` по [`wanted`]), здесь ждём, пока
//! Direct3D 9 согласится дать устройство, и только потом стартует процесс. Окно возвращает `display`, когда бой кончился.
//! Из оконного режима и без окна бой стартует сразу, как прежде.
//!
//! Звук — тоже бою: у него своя музыка, а игра остаётся открытой (на ней связь с сервером). Пока процесс идёт
//! ([`running`]), музыка, фон и звуки игры молчат.

use std::process::{Child, Command, ExitStatus};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Чем окно игры держит экран ([`hold`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Hold {
    /// Окно (или его нет): экран ничей.
    Free = 0,
    /// Безрамочное во весь экран: обычно не мешает, но драйвер может отдать экран целиком и ему.
    Cover = 1,
    /// Монопольный режим со своим разрешением.
    Exclusive = 2,
}

static HOLD: AtomicU8 = AtomicU8::new(Hold::Free as u8);
/// Боёв, которым нужен экран.
static WANT: AtomicUsize = AtomicUsize::new(0);
/// Окно экран отпустило.
static FREED: AtomicBool = AtomicBool::new(false);
/// Бой, начатый из полного экрана, кончился: окну вернуться вперёд.
static BACK: AtomicBool = AtomicBool::new(false);

/// Боёв, процесс которых идёт или ждёт экрана.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// Идёт планетарный бой, начатый игрой: её звук молчит.
pub fn running() -> bool {
    RUNNING.load(Ordering::Acquire) != 0
}

/// Счёт идущего боя; снимается, когда бой кончился или его забыли.
struct Running;

impl Running {
    fn start() -> Self {
        RUNNING.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::AcqRel);
    }
}

const STEP: Duration = Duration::from_millis(100);
/// Сколько ждать, пока окно отпустит экран.
const RELEASE: Duration = Duration::from_secs(2);
/// Сколько ждать устройства; дольше — пусть отказ покажет сам движок.
const DEVICE: Duration = Duration::from_secs(8);
/// Безрамочное окно мешает дольше этого — отпустить экран и ему.
const COVER: Duration = Duration::from_millis(500);

/// Режим окна сменился.
pub fn hold(h: Hold) {
    HOLD.store(h as u8, Ordering::Relaxed);
}

/// Экран нужен бою: окну — отпустить и не забирать.
pub fn wanted() -> bool {
    WANT.load(Ordering::Acquire) != 0
}

/// Окно экран отпустило (или отпускать нечего).
pub fn freed() {
    FREED.store(true, Ordering::Release);
}

/// Бой из полного экрана кончился — окну вернуться (один раз).
pub fn back() -> bool {
    BACK.swap(false, Ordering::AcqRel)
}

/// Просьба боя об экране; снимается, когда бой кончился.
#[derive(Default)]
struct Lease(AtomicBool);

impl Lease {
    fn ask(&self) {
        if !self.0.swap(true, Ordering::AcqRel) {
            FREED.store(false, Ordering::Release);
            WANT.fetch_add(1, Ordering::AcqRel);
        }
    }

    fn asked(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.asked() {
            WANT.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

/// Что Direct3D 9 ответил на просьбу об устройстве.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Device {
    Ready,
    /// Экран занят: устройство «потеряно» ещё до рождения.
    Busy,
    /// Другой отказ: ожидание не поможет.
    Refused,
}

/// Дождаться экрана: монопольный режим отпускается сразу, безрамочное окно — если мешает.
fn wait(
    exclusive: bool,
    lease: &Lease,
    freed: &dyn Fn() -> bool,
    device: &mut dyn FnMut() -> Device,
    sleep: &mut dyn FnMut(Duration),
) -> Device {
    let mut t = Duration::ZERO;
    if exclusive {
        lease.ask();
        while !freed() && t < RELEASE {
            sleep(STEP);
            t += STEP;
        }
    }
    t = Duration::ZERO;
    loop {
        let d = device();
        if d != Device::Busy || t >= DEVICE {
            return d;
        }
        if t >= COVER {
            lease.ask();
        }
        sleep(STEP);
        t += STEP;
    }
}

/// Процесс боя: ждёт экрана или уже идёт.
pub struct Process {
    job: Option<std::thread::JoinHandle<std::io::Result<Child>>>,
    child: Option<Child>,
    lease: Arc<Lease>,
    /// Начат из полного экрана: окно свернулось, и вернуть его — нам.
    full: bool,
    running: Option<Running>,
}

impl Process {
    /// Запустить `cmd`; из полного экрана — когда экран свободен.
    pub fn start(mut cmd: Command) -> std::io::Result<Self> {
        let lease = Arc::new(Lease::default());
        let h = HOLD.load(Ordering::Relaxed);
        if h == Hold::Free as u8 {
            return Ok(Self {
                job: None,
                child: Some(cmd.spawn()?),
                lease,
                full: false,
                running: Some(Running::start()),
            });
        }
        let l = lease.clone();
        let job = std::thread::Builder::new()
            .name("battle-screen".into())
            .spawn(move || {
                let t0 = Instant::now();
                let d = wait(
                    h == Hold::Exclusive as u8,
                    &l,
                    &|| FREED.load(Ordering::Acquire),
                    &mut device,
                    &mut |t| std::thread::sleep(t),
                );
                println!(
                    "экран — бою: Direct3D 9 {d:?}, {} мс{}",
                    t0.elapsed().as_millis(),
                    if l.asked() {
                        ", окно свёрнуто"
                    } else {
                        ""
                    }
                );
                cmd.spawn()
            })?;
        Ok(Self {
            job: Some(job),
            child: None,
            lease,
            full: true,
            running: Some(Running::start()),
        })
    }

    /// Бой кончился — код выхода; `Some(None)` — процесс не запустился или код неизвестен.
    pub fn poll(&mut self) -> Option<Option<ExitStatus>> {
        if let Some(j) = self.job.take_if(|j| j.is_finished()) {
            match j.join() {
                Ok(Ok(c)) => self.child = Some(c),
                Ok(Err(e)) => println!("процесс боя не запустился: {e}"),
                Err(_) => println!("процесс боя не запустился"),
            }
        }
        if self.job.is_some() {
            return None;
        }
        let done = match self.child.as_mut().map(Child::try_wait) {
            Some(Ok(None)) => return None,
            Some(Ok(s)) => s,
            Some(Err(_)) | None => None,
        };
        self.lease = Arc::default();
        self.running = None;
        BACK.fetch_or(self.full, Ordering::AcqRel);
        Some(done)
    }
}

/// Итога нет — бой упал или не начался: конец журнала загрузки движка — в журнал клиента (он уходит с отчётом об ошибке).
pub fn log_failure(dir: &std::path::Path) {
    let Ok(b) = std::fs::read(dir.join("fightslab_boot.log")) else {
        return println!("движок боя: журнала загрузки нет");
    };
    let text = String::from_utf8_lossy(&b);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let end = &lines[lines.len().saturating_sub(4)..];
    println!(
        "движок боя: журнал загрузки кончается на: {}",
        end.join(" | ")
    );
}

/// Разрешить бою выйти вперёд: окно сворачивается, и без этого Windows могла бы открыть бой позади чужих окон.
#[cfg(windows)]
pub fn allow_front() {
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // SAFETY: без указателей; отказ (мы не впереди) — не ошибка.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

#[cfg(not(windows))]
pub fn allow_front() {}

/// Попросить устройство Direct3D 9, как его попросит движок боя (оконное, на основном экране), и сразу отпустить.
#[cfg(windows)]
fn device() -> Device {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Direct3D9::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
    };
    use windows::core::w;
    // SAFETY: окно и устройство — свои, живут до конца функции в одном потоке; окно не показывается.
    unsafe {
        let Some(d3d) = Direct3DCreate9(D3D_SDK_VERSION) else {
            return Device::Refused;
        };
        let Ok(h) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            64,
            64,
            HWND::default(),
            None,
            None,
            None,
        ) else {
            return Device::Refused;
        };
        let mut pp = D3DPRESENT_PARAMETERS {
            BackBufferFormat: D3DFMT_UNKNOWN,
            BackBufferCount: 1,
            SwapEffect: D3DSWAPEFFECT_DISCARD,
            hDeviceWindow: h,
            Windowed: true.into(),
            ..Default::default()
        };
        let mut dev = None;
        let r = d3d.CreateDevice(
            D3DADAPTER_DEFAULT,
            D3DDEVTYPE_HAL,
            h,
            (D3DCREATE_SOFTWARE_VERTEXPROCESSING | D3DCREATE_FPU_PRESERVE) as u32,
            &mut pp,
            &mut dev,
        );
        drop(dev);
        let _ = DestroyWindow(h);
        match r {
            Ok(()) => Device::Ready,
            Err(e) if e.code().0 as u32 == LOST => Device::Busy,
            Err(e) => {
                println!("Direct3D 9: {e}");
                Device::Refused
            }
        }
    }
}

/// `D3DERR_DEVICELOST`.
#[cfg(windows)]
const LOST: u32 = 0x8876_0868;

#[cfg(not(windows))]
fn device() -> Device {
    Device::Refused
}
