use mv_proto::{ClientMsg, Cmd};
use std::{
    cell::Cell,
    path::PathBuf,
    sync::OnceLock,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

static TRACE: OnceLock<bool> = OnceLock::new();
static GATE: OnceLock<PathBuf> = OnceLock::new();

thread_local! {
    static APPLIED:Cell<Option<(u32,Instant)>>=const {Cell::new(None)};
    static LAST:Cell<Option<u32>>=const {Cell::new(None)};
}

pub fn init(server: &str) {
    let Some(path) = std::env::var_os("MV_TURN_GATE") else {
        return;
    };
    if super::net::split_hub(server)
        .0
        .parse::<std::net::SocketAddr>()
        .is_ok_and(|a| a.ip().is_loopback())
    {
        let _ = GATE.set(path.into());
    }
}

pub fn active() -> bool {
    GATE.get().is_some() || *TRACE.get_or_init(|| std::env::var_os("MV_TURN_TRACE").is_some())
}

pub fn us() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros()
}

pub fn applied(day: u32, duration: Duration) {
    APPLIED.set(Some((day, Instant::now())));
    eprintln!(
        "turn_apply day={day} us={} apply_us={}",
        us(),
        duration.as_micros()
    );
}

// render может отложить повторный показ, поэтому отмечаем только сам present.
pub fn shown() {
    if let Some((day, t)) = APPLIED.take() {
        eprintln!(
            "turn_present day={day} us={} prepare_us={}",
            us(),
            t.elapsed().as_micros()
        );
    }
}

pub(super) fn tick(s: &super::Session) {
    if GATE.get().is_none() || !s.game.welcomed() || !s.game.day_shown(0) {
        return;
    }
    let Some(path) = GATE.get() else { return };
    if LAST.get().is_none() {
        eprintln!("turn_window us={}", us());
        LAST.set(Some(0));
    }
    let Some(step) = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
    else {
        return;
    };
    if LAST.get().is_some_and(|last| step > last) {
        let at = us();
        if s.net
            .tx
            .send(ClientMsg::Command(Cmd::ReadyNoFlight))
            .is_ok()
        {
            LAST.set(Some(step));
            eprintln!("turn_ready step={step} us={at}");
        }
    }
}
