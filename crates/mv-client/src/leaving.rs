//! Игрок выходит из партии сам: хаб отдаёт ему сохранение на этот миг. Ждать его окну незачем — связь
//! партии доживает здесь, в своём потоке, файл ложится в папку `Save` под именем автосейва.
//!
//! Ждут его двое: список сохранений главного меню (иначе в нём была бы прежняя строка) и конец программы.
//!
//! Срок считается от последнего пришедшего куска, а не от выхода: по медленной линии файл в
//! 2 МБ шёл дольше прежних 20 с, и у обоих игроков оставался автосейв, отставший на 29 суток.

use crate::net::{Net, NetEvent};
use mv_proto::{ClientMsg, ServerMsg};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Столько тишины — и сохранения больше не ждём: сервер не ответил.
const QUIET: Duration = Duration::from_secs(20);
/// А всего — не дольше, даже если куски ещё идут.
const TOP: Duration = Duration::from_secs(300);

/// Сколько прощаний ещё идёт.
static LEFT: (Mutex<u32>, Condvar) = (Mutex::new(0), Condvar::new());

fn count(d: i32) {
    let mut n = LEFT.0.lock().unwrap_or_else(|e| e.into_inner());
    *n = n.saturating_add_signed(d);
    LEFT.1.notify_all();
}

/// Почему последнего прощания в папке нет: об этом говорит окно загрузки.
static TROUBLE: Mutex<Option<String>> = Mutex::new(None);

const LOST: &str = "не дошло: связь с сервером пропала";

/// Беда последнего прощания, если была.
pub fn trouble() -> Option<String> {
    TROUBLE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Сколько сохранения уже здесь, % (для [`coming`]).
static PERCENT: AtomicU32 = AtomicU32::new(0);

/// Кто последним записал сохранение с таким именем: номер прощания (у идущей партии — следующий) и время файла после
/// записи.
#[derive(Default)]
struct Wrote {
    leaves: u64,
    last: BTreeMap<String, (u64, Option<SystemTime>)>,
}

static WROTE: Mutex<Option<Wrote>> = Mutex::new(None);

fn with_wrote<T>(f: impl FnOnce(&mut Wrote) -> T) -> T {
    let mut g = WROTE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_default())
}

fn mtime(p: &Path) -> Option<SystemTime> {
    p.metadata().and_then(|m| m.modified()).ok()
}

/// Номер записи идущей партии: следующий за последним прощанием. Берётся, когда файл пришёл, а не когда записан: игрок
/// мог за это время выйти, и прощание сочло бы более старый файл новее своего.
pub fn now() -> u64 {
    with_wrote(|w| w.leaves + 1)
}

/// Сохранение `name` записано в `path`: прощанием `by` или идущей партией ([`now`]).
pub fn wrote(name: &str, path: &Path, by: u64) {
    with_wrote(|w| w.last.insert(name.to_string(), (by, mtime(path))));
}

/// Не лежит ли в `path` уже сохранение новее того, что идёт прощанию `by`: файл шёл минуты, а игрок за это время мог
/// сыграть дальше — в этом окне (номер записи больше) или в новом (`was` — время файла в миг выхода — сменилось не
/// нами).
fn newer(name: &str, path: &Path, by: u64, was: Option<SystemTime>) -> bool {
    let last = with_wrote(|w| w.last.get(name).copied());
    let now = mtime(path);
    last.is_some_and(|(n, _)| n > by)
        || now.is_some() && now != was && now != last.and_then(|(_, t)| t)
}

/// Одно прощание: уменьшает счёт и при панике потока.
struct One;

impl Drop for One {
    fn drop(&mut self) {
        count(-1);
    }
}

/// Проститься с партией по связи `net` (корабль игрока — `ship`): сервер пришлёт сохранение и закроет её. `shot` — картинки
/// этого сохранения: ложатся вместе с файлом. `hub` — партия хаба: в гостях у чужого своего сервера сохранений не ждём.
pub fn start(
    net: Net,
    hub: bool,
    ship: Option<u32>,
    copies: crate::save_copy::TurnCopies,
    shot: Option<crate::game::Preview>,
) {
    let tell = |why: Option<&str>| {
        *TROUBLE.lock().unwrap_or_else(|e| e.into_inner()) =
            why.map(|why| format!("Последнее сохранение партии {why}"));
    };
    if net.tx.send(ClientMsg::Leave).is_err() {
        tell(hub.then_some(LOST));
        return;
    }
    count(1);
    PERCENT.store(0, Relaxed);
    tell(None);
    let by = with_wrote(|w| {
        w.leaves += 1;
        w.leaves
    });
    let names = crate::hub_saves::room();
    let one = One;
    run_leave(
        |task| {
            std::thread::Builder::new()
                .name("mv-leave".into())
                .spawn(task)
                .map(|_| ())
        },
        move || {
            let _one = one;
            // При запрете нового снимка хаб может дослать более свежий TurnSave.
            // Дождаться предыдущей записи в тот же файл здесь, вне потока окна.
            drop(copies);
            // Сервер шлёт сам только эти два; под прочими именами — сохранения, которые игрок заказал.
            let was = ["AutoSave", "TurnSave"].map(|n| (n, crate::hub_save_path(n)));
            let was = was.map(|(n, p)| (n, p.as_deref().and_then(mtime)));
            let mut failed = false;
            let whole = receive(&net, QUIET, TOP, |name, gz| {
                // Проверка и запись — вместе: разом могут прощаться две партии.
                static WRITE: Mutex<()> = Mutex::new(());
                let _write = WRITE.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((_, t)) = was.iter().find(|(n, _)| *n == name)
                    && crate::hub_save_path(name).is_some_and(|p| newer(name, &p, by, *t))
                {
                    println!("сохранение на выходе: «{name}» уже новее — не заменяю");
                    return;
                }
                let p = names.store(name, gz);
                failed |= p.is_none();
                if let Some(p) = p {
                    wrote(name, &p, by);
                    if name == "AutoSave"
                        && let (Some(shot), Some(dir)) = (&shot, p.parent())
                    {
                        shot.write(dir);
                    }
                    crate::save_copy::here(&p, ship);
                }
            });
            if failed || hub && !whole {
                let why = if failed {
                    "не записалось: файл занят или нет места"
                } else {
                    LOST
                };
                eprintln!("сохранение на выходе {why}");
                tell(Some(why));
            }
        },
    );
}

/// Связь передаём потоку только после того, как ОС его создала. При нехватке ресурсов
/// дожидаемся файла в вызывающем потоке, сохраняя тот же счётчик ожидания и диагностику.
fn run_leave<F>(spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> std::io::Result<()>, task: F)
where
    F: FnOnce() + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel::<F>();
    let worker = move || {
        if let Ok(task) = rx.recv() {
            task();
        }
    };
    if let Err(e) = spawn(Box::new(worker)) {
        eprintln!("сохранение на выходе: поток не запущен ({e}), жду файл здесь");
        task();
    } else if let Err(e) = tx.send(task) {
        (e.0)();
    }
}

/// Сохранения из связи `net` — в `keep`, пока сервер её не закроет, но не дольше `quiet` тишины и `top` всего. `true` —
/// пришло всё, что сервер обещал ([`ServerMsg::Leaving`]). По дороге могло идти и прежнее автосохранение: последнее — то,
/// что снято на выходе.
fn receive(net: &Net, quiet: Duration, top: Duration, mut keep: impl FnMut(&str, &[u8])) -> bool {
    let start = Instant::now();
    let (mut heard, mut parts) = (start, net.file.parts());
    // Только сервер знает, какие файлы ещё шли до выхода. После последнего
    // куска последнего обещанного сохранения он подтверждает, что ждать больше нечего.
    let mut complete = false;
    while heard.elapsed() < quiet && start.elapsed() < top {
        let got = net.rx.recv_timeout(quiet.min(Duration::from_millis(100)));
        if parts != net.file.parts() {
            (heard, parts) = (Instant::now(), net.file.parts());
            PERCENT.store(net.file.percent(), Relaxed);
        }
        match got {
            Ok(NetEvent::Msg(m, _)) => {
                heard = Instant::now();
                match *m {
                    ServerMsg::SaveFile { name, gz } => keep(&name, &gz),
                    ServerMsg::Leaving { files } => complete = files == 0,
                    _ => {}
                }
            }
            // Связь кончилась посреди файла — он не дошёл.
            Ok(NetEvent::Lost(_)) | Err(RecvTimeoutError::Disconnected) => {
                return complete && (net.file.parts() == 0 || net.file.percent() >= 100);
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    false
}

/// Дождаться сохранений, которые ещё идут, но не дольше `top`.
pub fn wait(top: Duration) {
    let n = LEFT.0.lock().unwrap_or_else(|e| e.into_inner());
    let _ = LEFT.1.wait_timeout_while(n, top, |n| *n > 0);
}

/// Идёт ли ещё сохранение партии, из которой вышли: сколько его уже здесь, %.
pub fn coming() -> Option<u32> {
    let n = LEFT.0.lock().unwrap_or_else(|e| e.into_inner());
    (*n > 0).then(|| PERCENT.load(Relaxed))
}

/// Конец программы: сохранения доходят и после закрытия окна, а начатая замена файлов обновления — до конца.
pub struct AtExit;

impl Drop for AtExit {
    fn drop(&mut self) {
        wait(TOP);
        crate::selfupdate::finish_swap();
    }
}
