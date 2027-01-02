//! Счёт кадров сети по видам сообщений — диагностика нагрузки сервера (`MV_NET_STATS=1`, без неё — ничего не
//! считается). Исходящие — по номеру варианта `ServerMsg` (первый байт тела кадра postcard: варианты < 128 — один
//! байт), входящие — по имени команды. Раз в 10 с — строка в журнал: кадры и байты за окно, по убыванию байт.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tracing::info;

/// Номера вариантов, которые считаются отдельно; больше — в последнюю ячейку.
const KINDS: usize = 128;

static OUT_N: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
static OUT_B: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
static IN_N: OnceLock<Mutex<BTreeMap<String, u64>>> = OnceLock::new();

/// Счёт включён переменной окружения `MV_NET_STATS` (любое значение, кроме пустого и `0`).
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("MV_NET_STATS").is_ok_and(|v| !v.is_empty() && v != "0"))
}

/// Исходящий кадр (длина 4 байта + тело).
pub fn out(frame: &[u8]) {
    if !on() {
        return;
    }
    let k = frame
        .get(4)
        .map_or(KINDS - 1, |b| usize::from(*b).min(KINDS - 1));
    OUT_N[k].fetch_add(1, Relaxed);
    OUT_B[k].fetch_add(frame.len() as u64, Relaxed);
}

// Производный Debug сначала выводит имя варианта. Останавливаем форматирование
// на нём, до обхода полей (в том числе паролей, текста чата и содержимого файлов).
fn variant(value: &impl std::fmt::Debug) -> String {
    use std::fmt::Write;
    #[derive(Default)]
    struct Tag(String);
    impl Write for Tag {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.extend(
                s.chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_'),
            );
            Err(std::fmt::Error)
        }
    }
    let mut tag = Tag::default();
    let _ = write!(tag, "{value:?}");
    tag.0
}

fn key(m: &mv_proto::ClientMsg) -> String {
    match m {
        mv_proto::ClientMsg::Command(cmd) => format!("Command({})", variant(cmd)),
        _ => variant(m),
    }
}

pub fn inc(m: &mv_proto::ClientMsg) {
    if !on() {
        return;
    }
    let name = key(m);
    let map = IN_N.get_or_init(|| Mutex::new(BTreeMap::new()));
    if let Ok(mut g) = map.lock() {
        *g.entry(name).or_default() += 1;
    }
}

/// Отчёт раз в 10 с, пока жив рантайм (только при включённом счёте).
pub fn spawn_reporter() {
    if !on() {
        return;
    }
    tokio::spawn(async {
        loop {
            tokio::time::sleep(Duration::from_secs(10)).await;
            let mut out: Vec<(u64, u64, usize)> = (0..KINDS)
                .map(|k| (OUT_B[k].swap(0, Relaxed), OUT_N[k].swap(0, Relaxed), k))
                .filter(|(_, n, _)| *n > 0)
                .collect();
            out.sort_unstable_by(|a, b| b.cmp(a));
            let total: u64 = out.iter().map(|x| x.0).sum();
            let parts: Vec<String> = out
                .iter()
                .take(8)
                .map(|(b, n, k)| format!("вид {k}: {n} кадров, {b} байт"))
                .collect();
            let ins: Vec<String> = IN_N
                .get()
                .and_then(|m| m.lock().ok().map(|mut g| std::mem::take(&mut *g)))
                .unwrap_or_default()
                .into_iter()
                .map(|(k, n)| format!("{k} {n}"))
                .collect();
            info!(
                "сеть за 10 с: исходящих {total} байт — {}; входящие — {}",
                parts.join("; "),
                ins.join(", ")
            );
        }
    });
}
