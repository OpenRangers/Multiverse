//! Общий транспорт партии и арены. Цикл игры не ждёт медленного получателя.
//! При переполнении отключаем только отставшего: терять отдельные такты нельзя.
//!
//! Сохранения идут кусками и только в промежутках между прочими сообщениями: файл в 1,5–2,5 МБ, отданный
//! одним кадром, задерживал итог суток у получателя на всё время своей передачи. Сколько
//! кусков держать в пути, решает [`Pace`] по ответам клиента: иначе они стояли бы в буферах линии впереди итога суток.

use crate::addrs::{self, Door, Seat};
use crate::{ConnId, netstats};
use mv_proto::{ClientMsg, JournalView, NetError, read_client};
use std::{
    collections::VecDeque,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc},
    time::{Instant, timeout},
};

/// Откуда комната берёт подключения: свой порт (`TcpListener`) или хаб — он сам принимает подключение,
/// разбирает выбор комнаты ([`crate::hub`]) и передаёт сокет комнате по каналу (обычным `std`-сокетом: у комнаты свой поток
/// и рантайм). Канал закрыт — комнате новых
/// подключений не будет. На своём порту подключения одного адреса считаются здесь, у хаба место занял он сам.
pub enum Accept {
    Tcp(TcpListener, Door),
    Hub(mpsc::Receiver<Pass>),
}

/// Сокет, переданный комнате хабом, и место его адреса: занято, пока подключение живо.
pub type Pass = (std::net::TcpStream, SocketAddr, Seat);

impl From<TcpListener> for Accept {
    fn from(l: TcpListener) -> Self {
        Self::Tcp(l, Door::default())
    }
}

impl From<mpsc::Receiver<Pass>> for Accept {
    fn from(rx: mpsc::Receiver<Pass>) -> Self {
        Self::Hub(rx)
    }
}

impl Accept {
    /// Следующее подключение; `None` — источник закрыт (канал хаба).
    async fn next(&mut self) -> Option<std::io::Result<(TcpStream, SocketAddr, Seat)>> {
        match self {
            Self::Tcp(l, door) => loop {
                let (sock, addr) = match l.accept().await {
                    Ok(a) => a,
                    Err(e) => return Some(Err(e)),
                };
                match door.knock(addr.ip()) {
                    addrs::Entry::In(seat) => return Some(Ok((sock, addr, seat))),
                    addrs::Entry::Refuse(seat, why) => {
                        info!("{addr}: {why}");
                        tokio::spawn(refuse(sock, seat, why));
                    }
                    addrs::Entry::Shut => {}
                }
            },
            // Сокет хаба приходит из другого потока и рантайма — регистрируется здесь (`from_std`).
            Self::Hub(rx) => rx.recv().await.map(|(s, a, seat)| {
                s.set_nonblocking(true)?;
                Ok((TcpStream::from_std(s)?, a, seat))
            }),
        }
    }
}

/// Отказ подключению сверх предела его адреса. Первое сообщение клиента дочитывается: сокет, закрытый с непрочитанным,
/// рвётся, и причина не дошла бы.
pub(crate) async fn refuse(mut sock: TcpStream, _seat: Seat, why: String) {
    let short = Duration::from_secs(3);
    let _ = timeout(short, mv_proto::read_hub_request(&mut sock)).await;
    let _ = timeout(
        short,
        mv_proto::write_msg(&mut sock, &mv_proto::ServerMsg::Error(why)),
    )
    .await;
}
use tracing::{Instrument, info};

pub(crate) const FIRST: Duration = Duration::from_secs(15);
const FRAME: Duration = Duration::from_secs(30);
/// Срок [`FRAME`] — на такую часть кадра; весь кадр — не дольше [`FRAME_LONG`].
const FRAME_PART: usize = 32 << 10;
const FRAME_LONG: Duration = Duration::from_secs(15 * 60);
// Даже при одном байте на исходе ожидания чтение оборвётся до двух минут.
pub(crate) const SILENT: Duration = Duration::from_secs(85);
/// Молчание считаем такими шагами: после сна компьютера часы прыгают разом, и прыжок стоит одного шага — у клиента
/// остаётся время отозваться.
const SILENT_STEP: Duration = Duration::from_secs(5);

pub(crate) fn keepalive(sock: &TcpStream) {
    let params = socket2::TcpKeepalive::new().with_time(Duration::from_secs(40));
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    let params = params.with_interval(Duration::from_secs(10));
    if let Err(e) = socket2::SockRef::from(sock).set_tcp_keepalive(&params) {
        tracing::warn!("не удалось включить проверку TCP: {e}");
    }
}

async fn next_command(
    reader: &mut (impl tokio::io::AsyncBufRead + Unpin),
    first: bool,
) -> Result<ClientMsg, Option<&'static str>> {
    if !first {
        let mut heard = None;
        for _ in 0..SILENT.as_secs() / SILENT_STEP.as_secs() {
            if let Ok(r) = timeout(SILENT_STEP, reader.fill_buf()).await {
                heard = Some(r.is_ok_and(|buf| !buf.is_empty()));
                break;
            }
        }
        match heard {
            None => return Err(Some("клиент перестал отвечать")),
            Some(true) => {}
            Some(false) => return Err(None),
        }
    }
    let limit = if first { FIRST } else { FRAME };
    match timeout(limit, read_client(reader)).await {
        Ok(Ok(m)) => Ok(m),
        Ok(Err(NetError::Io(_))) => Err(None),
        Ok(Err(NetError::TooBig(_))) => Err(Some("кадр команды превышает разрешённый размер")),
        Ok(Err(NetError::HubProtocol(_))) => Err(Some("другая версия протокола хаба")),
        Ok(Err(NetError::Codec(_))) => Err(Some("не удалось прочитать кадр команды")),
        Err(_) => Err(Some("истекло время приёма кадра")),
    }
}
pub(crate) const PENDING: usize = 64;
const OUT_BYTES: usize = 32 << 20;
/// Очередь кадров клиента не пустеет дольше этого — он не успевает за партией, а память занята.
const BEHIND: Duration = Duration::from_secs(300);
pub(super) type Packet = (Arc<Vec<u8>>, OwnedSemaphorePermit);
/// Сколько времени комната тратит на сообщения одного подключения. Предел частоты их цену не
/// видит: сотня тяжёлых команд в секунду занимала бы поток партии целиком, и ход, чат и бой у всех вставали. Перебравший
/// ждёт у себя в сокете, прочие идут мимо него.
#[derive(Default)]
pub(super) struct Load {
    /// Комната считает время ([`Load::done`]); бой арены и комната квеста — нет.
    on: AtomicBool,
    /// Сообщений в очереди комнаты, ещё не разобранных.
    waiting: AtomicUsize,
    owed: Mutex<Option<(Instant, Duration)>>,
    ping: Notify,
}

impl Load {
    /// Доля потока, которую подключение может занимать всё время: четверть.
    const SHARE: u32 = 4;
    /// Запас сверх неё — обычные нажатия, даже тяжёлые, его не выбирают.
    const SPARE: Duration = Duration::from_secs(1);
    /// Больше этого за одно сообщение не спрашивается: дольше двух секунд подключение не ждёт.
    const MOST: Duration = Duration::from_millis(1500);
    /// Сообщений одного подключения в общей очереди комнаты (в ней их 128).
    const AHEAD: usize = 32;

    pub fn count(&self) {
        self.on.store(true, Relaxed);
    }

    /// Комната разобрала сообщение за `took`.
    pub fn done(&self, took: Duration) {
        let mut owed = self.owed.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        *owed = Some((now, (Self::left(&owed, now) + took).min(Self::MOST)));
        drop(owed);
        let less = |n: usize| n.checked_sub(1);
        let _ = self.waiting.try_update(Relaxed, Relaxed, less);
        self.ping.notify_one();
    }

    fn left(owed: &Option<(Instant, Duration)>, now: Instant) -> Duration {
        owed.map_or(Duration::ZERO, |(at, owed)| {
            owed.saturating_sub(now.duration_since(at) / Self::SHARE)
        })
    }

    /// Очередь отдать комнате следующее сообщение.
    async fn turn(&self) {
        if !self.on.load(Relaxed) {
            return;
        }
        loop {
            if self.waiting.load(Relaxed) >= Self::AHEAD {
                self.ping.notified().await;
                continue;
            }
            let owed = {
                let owed = self.owed.lock().unwrap_or_else(|e| e.into_inner());
                Self::left(&owed, Instant::now())
            };
            let over = owed.saturating_sub(Self::SPARE);
            if over.is_zero() {
                break;
            }
            tokio::time::sleep(over * Self::SHARE).await;
        }
        self.waiting.fetch_add(1, Relaxed);
    }
}

/// Место журнала в потоке определяет номер в общей очереди. Его части идут подряд
/// до следующих правок JournalPart. Старый номер не держит снимок в памяти.
enum Outgoing {
    Frame(Packet),
    Journal(u64),
}

/// Первая выдача (включая уже начатую) и не больше одной ожидающей.
/// При повторных открытиях оставляем последний снимок на его месте в очереди.
#[derive(Default)]
struct Journals {
    serial: u64,
    slots: VecDeque<(u64, Option<Arc<JournalView>>)>,
}

impl Journals {
    fn push(&mut self, view: Arc<JournalView>) -> u64 {
        self.serial = self.serial.wrapping_add(1);
        self.slots.truncate(1);
        self.slots.push_back((self.serial, Some(view)));
        self.serial
    }

    fn current(&self, id: u64) -> bool {
        self.slots.front().is_some_and(|(n, _)| *n == id)
    }

    fn begin(&mut self, id: u64) -> Option<Arc<JournalView>> {
        let (n, view) = self.slots.front_mut()?;
        if *n == id { view.take() } else { None }
    }

    fn finish(&mut self, id: u64) {
        if self.current(id) {
            self.slots.pop_front();
        }
    }
}

/// Очередь кадров подключения; копия — та же очередь.
#[derive(Clone)]
pub(super) struct Outbox {
    tx: mpsc::Sender<Outgoing>,
    budget: Arc<Semaphore>,
    full: Arc<Notify>,
    files: Arc<Files>,
    /// Только у копии, которой переданы придержанные сохранения при выходе.
    exiting: bool,
    pub(super) load: Arc<Load>,
}

/// Сохранения, ждущие отправки: имя и сжатый файл. Тем же путём идёт история полётов ([`mv_proto::HISTORY_FILE`]).
#[derive(Default)]
struct Files {
    journals: Mutex<Journals>,
    list: Mutex<VecDeque<Going>>,
    /// Номер входа, чья история полётов ещё нужна ([`Outbox::new_history`]).
    history: AtomicUsize,
    ping: Notify,
    /// Кусков послано, а ответа на них ещё не было.
    due: AtomicUsize,
    /// Игрок в общем планетарном бою ([`Outbox::hold_saves`]).
    hold: AtomicBool,
    /// Автосейв теперь — только снятый на выходе ([`Outbox::last_save`]).
    last: AtomicBool,
    last_turn: AtomicBool,
    /// Сколько помеченных выходных файлов ещё предстоит дописать в сокет.
    exits_left: AtomicUsize,
}

/// Ручные копии в ожидании. Для истории, авто- и пошагового файла есть ещё по одному месту.
const FILES_WAIT: usize = 8;

fn service_file(name: &str) -> bool {
    matches!(
        name,
        crate::AUTOSAVE | crate::TURNSAVE | mv_proto::HISTORY_FILE
    )
}

impl Files {
    fn journals(&self) -> std::sync::MutexGuard<'_, Journals> {
        self.journals.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn push(&self, name: &str, gz: Arc<Vec<u8>>, history: usize, last: bool) -> Option<String> {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        if (name == crate::AUTOSAVE && !last && self.last.load(Relaxed))
            || (name == crate::TURNSAVE && !last && self.last_turn.load(Relaxed))
            || (name == mv_proto::HISTORY_FILE && history != self.history.load(Relaxed))
        {
            return None;
        }
        // Старый файл мог ещё сжиматься, когда началась выдача на выходе.
        if last {
            match name {
                crate::AUTOSAVE => self.last.store(true, Relaxed),
                crate::TURNSAVE => self.last_turn.store(true, Relaxed),
                _ => {}
            }
        }
        let mut missed = None;
        if service_file(name) {
            list.retain(|item| item.name != name);
        } else if list.iter().filter(|item| !service_file(&item.name)).count() >= FILES_WAIT
            && let Some(i) = list.iter().position(|item| !service_file(&item.name))
        {
            missed = list.remove(i).map(|item| item.name);
        }
        list.push_back(Going {
            name: name.to_owned(),
            gz,
            history,
            at: 0,
            exit: last,
        });
        drop(list);
        self.ping.notify_one();
        missed
    }

    /// Клиент ответил на кусок; `false` — неотвеченных нет, ответ лишний.
    fn answered(&self) -> bool {
        let one = |n: usize| n.checked_sub(1);
        self.due.try_update(Relaxed, Relaxed, one).is_ok()
    }

    /// Ждёт ли отправки сохранение с таким именем.
    fn has(&self, name: &str) -> bool {
        let list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        list.iter().any(|item| item.name == name)
    }

    fn drop_history(&self) {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|item| item.name != mv_proto::HISTORY_FILE);
    }

    fn take(&self) -> Option<Going> {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        while let Some(item) = list.pop_front() {
            if item.name != mv_proto::HISTORY_FILE || item.history == self.history.load(Relaxed) {
                return Some(item);
            }
        }
        None
    }
}

/// Что уходит подключению: кадры и сохранения.
pub(super) struct Queue {
    rx: mpsc::Receiver<Outgoing>,
    files: Arc<Files>,
}

/// Сколько кусков сохранения держать в пути: задержка куска против самой быстрой растёт — в линии очередь, окно
/// уменьшается; стоит на месте — растёт. Итог суток ждёт только то, что уже в пути.
struct Pace {
    sent: VecDeque<Instant>,
    window: usize,
    base: Duration,
}

impl Pace {
    const START: usize = 4;
    const MIN: usize = 2;
    const MAX: usize = 64;
    /// Очередь в линии, при которой окно ещё растёт и при которой уже уменьшается.
    const LOW: Duration = Duration::from_millis(50);
    const HIGH: Duration = Duration::from_millis(150);

    fn new() -> Self {
        Self {
            sent: VecDeque::new(),
            window: Self::START,
            base: Duration::MAX,
        }
    }

    fn free(&self) -> bool {
        self.sent.len() < self.window
    }

    fn got(&mut self, now: Instant) {
        let Some(at) = self.sent.pop_front() else {
            return;
        };
        let took = now.duration_since(at);
        self.base = self.base.min(took);
        let queued = took - self.base;
        if queued < Self::LOW {
            self.window = (self.window + 1).min(Self::MAX);
        } else if queued > Self::HIGH {
            self.window = (self.window - 1).max(Self::MIN);
        }
    }
}

/// Сохранение, которое сейчас уходит кусками.
struct Going {
    exit: bool,
    /// [`Files::history`] на время начала.
    history: usize,
    name: String,
    gz: Arc<Vec<u8>>,
    at: usize,
}

impl Going {
    /// Следующий кусок кадром; `true` — последний.
    fn part(&mut self) -> Option<(Vec<u8>, bool)> {
        let end = (self.at + mv_proto::SAVE_PART).min(self.gz.len());
        let buf = mv_proto::encode(&mv_proto::ServerMsg::SavePart {
            name: self.name.clone(),
            len: self.gz.len() as u32,
            at: self.at as u32,
            data: self.gz[self.at..end].to_vec(),
        })
        .ok()?;
        self.at = end;
        Some((buf, end == self.gz.len()))
    }
}

/// Отправка подключению: кадры очереди — сразу, куски сохранений — когда кадров нет и окно [`Pace`] свободно. Очередь
/// закрыта — дослать начатые сохранения и дождаться ответов: закрытый раньше сокет с непрочитанными ответами рвётся, и
/// хвост файла пропал бы.
async fn write_out(
    mut wr: impl tokio::io::AsyncWrite + Unpin,
    queue: Queue,
    mut got: mpsc::UnboundedReceiver<()>,
) {
    let mut rx = queue.rx;
    let files = queue.files;
    let mut pace = Pace::new();
    let mut going: Option<Going> = None;
    let mut open = true;
    // С какого времени очередь ни разу не пустела.
    let mut behind: Option<Instant> = None;
    // Объявление сервера — после первого ответа комнаты: до него клиент ещё не впущен.
    let mut news = crate::announce::Feed::new();
    let mut greeted = false;
    loop {
        if late(&rx, &mut behind) {
            return;
        }
        // Партия отпустила клиента — файлы досылаются и посреди боя.
        let hold = open && files.hold.load(Relaxed);
        // Игрок вышел, а ему ещё шёл прежний автосейв: досылать его незачем, следом стоит снятый на выходе (клиент
        // начинает файл заново с куска 0). По медленной линии это половина ожидания.
        if !open && going.as_ref().is_some_and(|g| files.has(&g.name)) {
            going = None;
        }
        // История полётов нужна только тому входу, для которого собрана.
        let login = files.history.load(Relaxed);
        if !open {
            files.drop_history();
        }
        if (going.as_ref())
            .is_some_and(|g| g.name == mv_proto::HISTORY_FILE && (!open || g.history != login))
        {
            going = None;
        }
        if going.is_none() && !hold {
            going = files.take();
        }
        if !open && going.is_none() && pace.sent.is_empty() {
            return;
        }
        tokio::select! {
            biased;
            p = rx.recv(), if open => match p {
                Some(Outgoing::Journal(id)) => {
                    let Some(view) = files.journals().begin(id) else {
                        continue;
                    };
                    if !write_journal(&mut wr, view, &rx, &mut behind, || files.journals().current(id)).await {
                        return;
                    }
                    files.journals().finish(id);
                }
                Some(Outgoing::Frame((buf, _permit))) => {
                    netstats::out(&buf);
                    let start = (buf.len() >= 4096 && std::env::var_os("MV_TURN_TRACE").is_some())
                        .then(std::time::Instant::now);
                    if !write_frame(&mut wr, &buf, &rx, &mut behind).await {
                        return;
                    }
                    if !std::mem::replace(&mut greeted, true) {
                        news.greet();
                    }
                    if let Some(t) = start {
                        eprintln!(
                            "socket bytes={} write_us={}",
                            buf.len(),
                            t.elapsed().as_micros()
                        );
                    }
                }
                None => open = false,
            },
            buf = news.next(), if greeted && open => {
                if !write_frame(&mut wr, &buf, &rx, &mut behind).await {
                    return;
                }
            }
            Some(()) = got.recv() => pace.got(Instant::now()),
            () = std::future::ready(()), if going.is_some() && !hold && pace.free() => {
                let Some((buf, last)) = going.as_mut().and_then(Going::part) else {
                    going = None;
                    continue;
                };
                let exit = last && going.as_ref().is_some_and(|g| g.exit);
                if last {
                    going = None;
                }
                netstats::out(&buf);
                files.due.fetch_add(1, Relaxed);
                if !matches!(timeout(FRAME, wr.write_all(&buf)).await, Ok(Ok(()))) {
                    return;
                }
                pace.sent.push_back(Instant::now());
                // Leaving в основной очереди мог обогнать ещё идущий ручной или прежний
                // AutoSave. Подтверждение пишем здесь, строго за последним обещанным куском.
                if exit && files.exits_left.fetch_sub(1, Relaxed) == 1 {
                    let Ok(done) = mv_proto::encode(&mv_proto::ServerMsg::Leaving { files: 0 }) else {
                        return;
                    };
                    netstats::out(&done);
                    if !matches!(timeout(FRAME, wr.write_all(&done)).await, Ok(Ok(()))) {
                        return;
                    }
                }
            }
            () = files.ping.notified(), if (going.is_none() || hold) && open => {}
            // Клиент замолчал, а партия его уже отпустила.
            () = tokio::time::sleep(FRAME), if !open => return,
        }
    }
}

/// Очередь кадров не пустеет дольше [`BEHIND`]: клиент не успевает.
fn late(rx: &mpsc::Receiver<Outgoing>, behind: &mut Option<Instant>) -> bool {
    if rx.is_empty() {
        *behind = None;
        return false;
    }
    let late = behind.get_or_insert_with(Instant::now).elapsed() > BEHIND;
    if late {
        info!(
            "клиент отстал: очередь кадров не пустеет {} с",
            BEHIND.as_secs()
        );
    }
    late
}

/// Кадр подключению — частями: срок у каждой свой. Одним сроком на весь кадр вход в большую партию по медленной связи не
/// удавался никогда.
async fn write_frame(
    wr: &mut (impl tokio::io::AsyncWrite + Unpin),
    buf: &[u8],
    rx: &mpsc::Receiver<Outgoing>,
    behind: &mut Option<Instant>,
) -> bool {
    let start = Instant::now();
    for part in buf.chunks(FRAME_PART) {
        if start.elapsed() > FRAME_LONG
            || late(rx, behind)
            || !matches!(timeout(FRAME, wr.write_all(part)).await, Ok(Ok(())))
        {
            return false;
        }
    }
    true
}

/// Крупный журнал превышает весь бюджет обычных кадров. Сериализация идёт
/// вне потока комнаты. Пока сокет пишет один кадр, следующий ещё не собран.
async fn write_journal(
    wr: &mut (impl tokio::io::AsyncWrite + Unpin),
    view: Arc<JournalView>,
    rx: &mpsc::Receiver<Outgoing>,
    behind: &mut Option<Instant>,
    current: impl Fn() -> bool,
) -> bool {
    let make = tokio::task::spawn_blocking(move || Arc::unwrap_or_clone(view).messages());
    let Ok(result) = make.await else {
        return false;
    };
    let mut messages = match result {
        Ok(messages) => messages,
        Err(e) => {
            tracing::warn!("журнал не отправлен: {e}");
            return true;
        }
    };
    while current() {
        let next = tokio::task::spawn_blocking(move || {
            let frame = messages.next().and_then(|msg| crate::packed(&msg));
            (messages, frame)
        });
        let Ok((rest, frame)) = next.await else {
            return false;
        };
        let Some(buf) = frame else {
            break;
        };
        if !current() {
            break;
        }
        netstats::out(&buf);
        if !write_frame(wr, &buf, rx, behind).await {
            return false;
        }
        messages = rest;
    }
    true
}

/// Отправка подключению, которое партия уже отпустила ([`Outbox::tail`]).
pub(super) struct Tail(std::sync::Weak<Files>);

impl Tail {
    /// Ещё идёт: файл собирается, стоит в очереди или не весь подтверждён клиентом.
    pub(super) fn live(&self) -> bool {
        self.0.strong_count() > 0
    }
}

impl Outbox {
    /// Очередь файлов держат партия, поток, который собирает сохранение, и отправка: кончились все — всё ушло.
    pub(super) fn tail(&self) -> Tail {
        Tail(Arc::downgrade(&self.files))
    }

    pub(super) fn new() -> (Self, Queue) {
        let (tx, rx) = mpsc::channel(1024);
        let files = Arc::new(Files::default());
        (
            Self {
                tx,
                budget: Arc::new(Semaphore::new(OUT_BYTES)),
                full: Arc::new(Notify::new()),
                files: files.clone(),
                exiting: false,
                load: Arc::default(),
            },
            Queue { rx, files },
        )
    }

    pub(super) fn hold_saves(&self, on: bool) {
        if self.files.hold.swap(on, Relaxed) && !on {
            self.files.ping.notify_one();
        }
    }

    /// Подключение входит в мир заново: история полётов прежнего входа ему больше не нужна. Номер — для
    /// [`Self::send_history`].
    pub(super) fn new_history(&self) -> usize {
        self.cancel_journals();
        let mut list = self.files.list.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|item| item.name != mv_proto::HISTORY_FILE);
        self.files.history.fetch_add(1, Relaxed) + 1
    }

    /// Вход `login` ещё последний у подключения.
    pub(super) fn wants_history(&self, login: usize) -> bool {
        self.files.history.load(Relaxed) == login
    }

    /// История полётов входа `login`, сжатая gzip, — тем же путём, что сохранения.
    pub(super) fn send_history(&self, login: usize, gz: Vec<u8>) {
        self.files
            .push(mv_proto::HISTORY_FILE, Arc::new(gz), login, false);
    }

    /// Сохранение `name`, сжатое gzip, — кусками, уступая прочим сообщениям. Автосейв, который дожали уже после выхода
    /// игрока, старше снятого на выходе — он не нужен.
    pub(super) fn send_save(&self, name: &str, gz: Arc<Vec<u8>>) {
        if let Some(missed) = self.files.push(name, gz, 0, self.exiting) {
            let line = mv_proto::ChatLine {
                from: None,
                name: String::new(),
                text: format!(
                    "Очередь заполнена. Копия «{missed}» осталась на сервере и не передана на этот компьютер."
                ),
                items: Vec::new(),
            };
            if let Ok(frame) = mv_proto::encode(&mv_proto::ServerMsg::Chat(line)) {
                self.send(frame);
            }
        }
    }

    /// Пометить только эту копию очереди. Старые отправители остаются обычными,
    /// даже если принесут одноимённый файл уже после объявления выхода.
    pub(super) fn exiting(mut self, files: u8) -> Self {
        self.files.exits_left.store(usize::from(files), Relaxed);
        self.exiting = true;
        self
    }

    /// Игрок выходит: под именем автосейва ему уйдёт только [`Self::send_last`].
    pub(super) fn last_save(&self) {
        self.files.exits_left.store(1, Relaxed);
        let _queue = self.files.list.lock().unwrap_or_else(|e| e.into_inner());
        self.files.last.store(true, Relaxed);
    }

    /// Сохранение, снятое на выходе.
    pub(super) fn send_last(&self, gz: Arc<Vec<u8>>) {
        self.files.push(crate::AUTOSAVE, gz, 0, true);
    }

    /// В очереди только номер выдачи. Ждать освобождения места в сокете
    /// или кодировать сразу все куски в потоке партии нельзя.
    pub(super) fn send_journal(&self, view: Arc<JournalView>) {
        if let Err(e) = view.checked_text_len() {
            tracing::warn!("журнал не отправлен: {e}");
            return;
        }
        let mut journals = self.files.journals();
        let id = journals.push(view);
        if self.tx.try_send(Outgoing::Journal(id)).is_err() {
            journals.slots.clear();
            self.full.notify_one();
        }
    }

    /// Выход и вход в другой мир отменяют остаток выдачи после текущего кадра.
    pub(super) fn cancel_journals(&self) {
        self.files.journals().slots.clear();
    }

    pub(super) fn send(&self, buf: Vec<u8>) {
        self.send_shared(Arc::new(buf));
    }

    /// Общие кадры лежат в памяти один раз. Лимит очереди у каждого
    /// сокета свой и учитывает полный размер кадра даже для рассылки.
    pub(super) fn send_shared(&self, buf: Arc<Vec<u8>>) {
        let permit = self
            .budget
            .clone()
            .try_acquire_many_owned(buf.capacity() as u32);
        if let Ok(cost) = permit
            && self.tx.try_send(Outgoing::Frame((buf, cost))).is_ok()
        {
            return;
        }
        self.full.notify_one();
    }
}

struct Rate {
    since: Instant,
    sent: usize,
}

impl Rate {
    fn take(&mut self, now: Instant) -> bool {
        if now.duration_since(self.since) >= Duration::from_secs(1) {
            self.since = now;
            self.sent = 0;
        }
        // С запасом на накопленный в линии ввод аркады за десять секунд.
        self.sent += 1;
        self.sent <= 768
    }
}

/// Имя игрока: не пустое, до 64 знаков, без управляющих и без знаков меток (`<`, `>`, `{`, `}`): имя стоит в текстах,
/// которые клиенты разбирают.
pub(crate) fn name_ok(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= NAME_MAX && !name.chars().any(bad_in_name)
}

pub(crate) const NAME_MAX: usize = 64;

pub(crate) fn bad_in_name(c: char) -> bool {
    c.is_control() || matches!(c, '<' | '>' | '{' | '}') || unseen(c)
}

/// Знак, которого на экране не видно: с ним имя выглядело бы как чужое.
fn unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
        | '\u{e0000}'..='\u{e0fff}')
}

/// Как имя выглядит: пробелы подряд — один, одинаковые на вид буквы латиницы и кириллицы — одна. Два имени с одним видом
/// игроку не различить.
pub(crate) fn look(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let same = |c| match c {
        'A' => 'А',
        'B' => 'В',
        'C' => 'С',
        'E' => 'Е',
        'H' => 'Н',
        'K' => 'К',
        'M' => 'М',
        'O' => 'О',
        'P' => 'Р',
        'T' => 'Т',
        'X' => 'Х',
        'a' => 'а',
        'c' => 'с',
        'e' => 'е',
        'o' => 'о',
        'p' => 'р',
        'x' => 'х',
        'y' => 'у',
        'I' | '|' => 'l',
        c => c,
    };
    (words.join(" ").chars())
        .filter(|c| !unseen(*c))
        .map(same)
        .collect()
}

/// Списки и строки в сообщении клиента — не больше разумного: кадр в 256 КБ пустых строк занимает мегабайты в очереди
/// партии, а мир просматривает поля поиска у каждого предмета галактики.
fn lists_ok(m: &ClientMsg) -> bool {
    use mv_proto::Cmd;
    let short = |v: &[String], n: usize| v.len() <= n && v.iter().all(|s| s.len() <= 1024);
    match m {
        ClientMsg::Hello { mods, .. }
        | ClientMsg::Join { mods, .. }
        | ClientMsg::Tq { mods, .. }
        | ClientMsg::Arena { mods, .. }
        | ClientMsg::ArenaEnter { mods, .. } => mods.as_ref().is_none_or(|v| short(v, 1024)),
        ClientMsg::Profile { got } => got.as_ref().is_none_or(|v| short(v, 1024)),
        ClientMsg::Search(q) => {
            let max = mv_proto::SEARCH_TEXT_MAX;
            let field = |(k, v): &(String, String)| k.len() <= 256 && v.len() <= max;
            q.text.len() <= max
                && short(&q.pressed, 64)
                && q.fields.len() <= 64
                && q.fields.iter().all(field)
        }
        ClientMsg::Command(Cmd::GameOptions { opts, .. }) => {
            opts.len() <= 2048
                && opts.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>() <= 1 << 17
        }
        ClientMsg::Command(Cmd::HoldOrder(v)) => v.len() <= 8192,
        _ => true,
    }
}

fn check(m: &ClientMsg, first: bool) -> Result<(), &'static str> {
    // Пароль партии идёт перед входом и сам входом не считается.
    if let ClientMsg::PartyPassword(p) | ClientMsg::PartyLock(p) = m
        && p.chars().count() > mv_proto::PASSWORD_MAX
    {
        return Err("слишком длинный пароль");
    }
    if first && matches!(m, ClientMsg::PartyPassword(_)) {
        return Ok(());
    }
    let login = match m {
        ClientMsg::Hello { name, .. }
        | ClientMsg::Join { name, .. }
        | ClientMsg::Joining { name, .. }
        | ClientMsg::Arena { name, .. }
        | ClientMsg::ArenaEnter { name, .. }
        | ClientMsg::Tq { name, .. } => Some(name),
        _ => None,
    };
    if let Some(name) = login {
        if !first {
            return Err("повторный вход на одном соединении");
        }
        if !name_ok(name) {
            return Err("недопустимое имя игрока");
        }
    } else if first {
        if matches!(
            m,
            ClientMsg::HubList { .. }
                | ClientMsg::HubJoin { .. }
                | ClientMsg::HubCreate { .. }
                | ClientMsg::HubMods { .. }
                | ClientMsg::HubChat { .. }
        ) {
            return Err("Это партия на компьютере игрока. Входите по адресу хоста.");
        }
        return Err("сначала войдите в игру");
    }
    if !lists_ok(m) {
        return Err("слишком длинный список в сообщении");
    }
    if let ClientMsg::Chat { text, items } = m
        && (text.len() > 4096 || items.len() > 32)
    {
        return Err("слишком большое сообщение чата");
    }
    Ok(())
}

pub(super) fn listen<E: Send + 'static>(
    src: impl Into<Accept>,
    open: fn(ConnId, Outbox, SocketAddr) -> E,
    message: fn(ConnId, ClientMsg) -> E,
    gone: fn(ConnId, Option<&'static str>) -> E,
) -> mpsc::Receiver<E> {
    let mut src = src.into();
    let (tx, rx) = mpsc::channel(128);
    let pending = Arc::new(Semaphore::new(PENDING));
    let accept = async move {
        let mut next = 1;
        loop {
            let accepted = tokio::select! {
                _=tx.closed()=>return,
                r=src.next()=>r,
            };
            let Some(accepted) = accepted else {
                return;
            };
            let Ok((socket, addr, seat)) = accepted else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let Ok(permit) = pending.clone().try_acquire_owned() else {
                continue;
            };
            let _ = socket.set_nodelay(true);
            keepalive(&socket);
            let id = next;
            next += 1;
            let (rd, wr) = socket.into_split();
            let (out, queue) = Outbox::new();
            let full = out.full.clone();
            let files = out.files.clone();
            let (got, parts) = mpsc::unbounded_channel();
            let load = out.load.clone();
            if tx.send(open(id, out, addr)).await.is_err() {
                return;
            }
            let mut writer = tokio::spawn(async move {
                tokio::select! {_=full.notified()=>(),_=write_out(wr, queue, parts)=>()}
            });
            let tx = tx.clone();
            let read = async move {
                let _seat = seat;
                let mut reader = BufReader::new(rd);
                let mut first = Some(permit);
                let enter_by = Instant::now() + FIRST * 2;
                let mut rate = Rate {
                    since: Instant::now(),
                    sent: 0,
                };
                let read = async {
                    loop {
                        let next = next_command(&mut reader, first.is_some());
                        // До входа срок общий: пароль, присланный снова и снова, место входа не держит.
                        let next = if first.is_some() {
                            let late = Err(Some("истекло время входа"));
                            tokio::time::timeout_at(enter_by, next)
                                .await
                                .unwrap_or(late)
                        } else {
                            next.await
                        };
                        let m = match next {
                            Ok(m) => m,
                            Err(reason) => return (reason, reason.is_none()),
                        };
                        if let Err(why) = check(&m, first.is_some()) {
                            return (Some(why), false);
                        }
                        // Ответ на кусок сохранения — не команда: по быстрой линии их тысячи в секунду, но не больше, чем
                        // кусков.
                        let part = matches!(m, ClientMsg::SaveGot) && files.answered();
                        if !part && !rate.take(Instant::now()) {
                            return (Some("слишком частые команды"), false);
                        }
                        netstats::inc(&m);
                        if matches!(m, ClientMsg::SaveGot) {
                            if part {
                                let _ = got.send(());
                            }
                            continue;
                        }
                        let login = !matches!(m, ClientMsg::PartyPassword(_));
                        load.turn().await;
                        if tx.send(message(id, m)).await.is_err() {
                            return (None, false);
                        }
                        if login {
                            first.take();
                        }
                    }
                };
                let (why, lost) = tokio::select! {
                    _=&mut writer=>(None, false),
                    end=read=>end,
                };
                // Соединения нет: ответов на куски не будет. Отправка ждала бы их ещё [`FRAME`], а с ней и пустая комната
                // ([`Party::sending`]): клиент, который получил последний кусок и сразу закрылся, ответить не успевает.
                if lost {
                    writer.abort();
                }
                info!("подключение {id} от {addr} закрыто: {why:?}");
                let _ = tx.send(gone(id, why)).await;
            };
            tokio::spawn(read.in_current_span());
        }
    };
    // Номер комнаты в журнале — и у строк подключений ([`tracing::Span`] потока комнаты).
    tokio::spawn(accept.in_current_span());
    rx
}
