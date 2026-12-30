//! Остановка сервера: `systemctl restart`, `docker stop`, перезагрузка машины и Ctrl+C. Партии
//! сохраняются и закрываются, и только потом процесс выходит; раньше пропадало всё после последнего автосейва.
//!
//! Второй сигнал обрывает процесс сразу. Объявления функций системы — свои: их две, и ради них не нужен ни признак
//! `signal` у tokio, ни новая зависимость.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;
use tokio::sync::watch;
use tracing::info;

static STOP: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::channel(false).0);

/// Остановить сервер: комнаты сохраняются и закрываются, хаб никого больше не пускает.
pub fn request() {
    STOP.send_replace(true);
}

/// Ждать просьбы об остановке.
pub(crate) async fn requested() {
    let _ = STOP.subscribe().wait_for(|stop| *stop).await;
}

/// Сигнал пришёл: обработчику сигнала нельзя ничего, кроме записи признака.
static SIGNAL: AtomicBool = AtomicBool::new(false);

/// Слушать сигналы системы ([`request`] по первому). Зовёт только `mv-server`: у сервера внутри клиента своя остановка.
pub fn listen_signals() {
    sys::install();
    std::thread::spawn(|| {
        while !SIGNAL.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(100));
        }
        info!("сервер останавливается: партии сохраняются");
        request();
    });
}

#[cfg(unix)]
mod sys {
    use std::ffi::c_int;

    const SIGINT: c_int = 2;
    const SIGTERM: c_int = 15;
    /// Обычное действие сигнала (`SIG_DFL`).
    const DEFAULT: usize = 0;

    unsafe extern "C" {
        fn signal(sig: c_int, handler: usize) -> usize;
    }

    extern "C" fn on_signal(sig: c_int) {
        super::SIGNAL.store(true, super::SeqCst);
        // SAFETY: `signal` разрешён внутри обработчика; второй сигнал кончает процесс обычным путём.
        unsafe {
            signal(sig, DEFAULT);
        }
    }

    pub fn install() {
        let handler: extern "C" fn(c_int) = on_signal;
        for sig in [SIGINT, SIGTERM] {
            // SAFETY: обработчик — функция нужного вида, живёт всё время процесса.
            unsafe {
                signal(sig, handler as usize);
            }
        }
    }
}

#[cfg(windows)]
mod sys {
    type Handler = unsafe extern "system" fn(u32) -> i32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<Handler>, add: i32) -> i32;
    }

    /// Ctrl+C и Ctrl+Break; прочее — закрытие окна, выход из системы, выключение.
    const CTRL_BREAK: u32 = 1;

    unsafe extern "system" fn on_event(event: u32) -> i32 {
        let again = super::SIGNAL.swap(true, super::SeqCst);
        if event > CTRL_BREAK {
            // Система закрывает процесс, как только обработчик вернулся, и ждёт его около пяти секунд.
            std::thread::sleep(std::time::Duration::from_secs(10));
        }
        i32::from(!again)
    }

    pub fn install() {
        // SAFETY: обработчик — функция нужного вида, живёт всё время процесса.
        unsafe {
            SetConsoleCtrlHandler(Some(on_event), 1);
        }
    }
}
