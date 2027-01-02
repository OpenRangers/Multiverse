//! Сеть клиента: отдельный поток с tokio. Команды из окна — в очередь, сообщения сервера — в очередь окну.

use mv_proto::{ClientMsg, PROTOCOL, ServerMsg, read_msg, write_msg};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc;
use tokio::sync::mpsc as tmpsc;

// Протокольная проверка жизни нужна и при долгом чтении квеста,
// выборе персонажа и свёрнутом окне. Не зависит от отрисовки.
// У метки служебного пинга нет времени отсчёта для табло.
const IDLE_PING: u64 = u64::MAX;
const PING_AFTER: std::time::Duration = std::time::Duration::from_secs(25);
/// Комнате квеста, бою арены и чату лобби — чаще: по тишине сервер узнаёт, что связь пропала, не ждёт молчащего и отдаёт
/// вернувшемуся его место.
const ROOM_PING: std::time::Duration = std::time::Duration::from_secs(4);

fn ping_after(hello: &ClientMsg) -> std::time::Duration {
    match hello {
        ClientMsg::Tq { .. }
        | ClientMsg::Arena { .. }
        | ClientMsg::ArenaEnter { .. }
        | ClientMsg::HubChat { .. } => ROOM_PING,
        _ => PING_AFTER,
    }
}

async fn write_commands(
    mut wr: impl tokio::io::AsyncWrite + Unpin,
    mut commands: tmpsc::UnboundedReceiver<ClientMsg>,
    after: std::time::Duration,
) -> Result<(), mv_proto::NetError> {
    loop {
        let msg = match tokio::time::timeout(after, commands.recv()).await {
            Ok(None) => return Ok(()),
            Ok(Some(msg)) => msg,
            Err(_) => ClientMsg::Ping {
                idle: None,
                t: IDLE_PING,
                rtt: None,
            },
        };
        write_msg(&mut wr, &msg).await?;
    }
}

pub enum NetEvent {
    Msg(Box<ServerMsg>, Option<mv_proto::FilmTiming>),
    Lost(String),
}

pub struct Net {
    pub tx: tmpsc::UnboundedSender<ClientMsg>,
    pub rx: mpsc::Receiver<NetEvent>,
    /// Сохранение, которое сейчас идёт по связи.
    pub file: std::sync::Arc<FileOnWay>,
}

/// Ход сохранения, которое идёт с сервера кусками ([`ServerMsg::SavePart`]): сколько кусков пришло за всю связь, место
/// и размер последнего файла. И ход файла партии на хаб ([`Route::Create`]): сколько отдано системе и сколько всего.
#[derive(Default)]
pub struct FileOnWay {
    parts: AtomicU32,
    at: AtomicU32,
    len: AtomicU32,
    up_at: AtomicU32,
    /// Отмена, пока ещё устанавливается связь. Штатный выход передаёт Net в leaving целиком.
    cancel: tokio::sync::Notify,
    up_len: AtomicU32,
}

impl FileOnWay {
    pub(crate) fn heard(&self, m: &ServerMsg) {
        if let ServerMsg::SavePart {
            name,
            len,
            at,
            data,
        } = m
            && name != mv_proto::HISTORY_FILE
        {
            self.at.store(at + data.len() as u32, Relaxed);
            self.len.store(*len, Relaxed);
            self.parts.fetch_add(1, Relaxed);
        }
    }

    pub fn parts(&self) -> u32 {
        self.parts.load(Relaxed)
    }

    /// Сколько файла уже здесь, %.
    pub fn percent(&self) -> u32 {
        let (at, len) = (self.at.load(Relaxed), self.len.load(Relaxed));
        (u64::from(at) * 100 / u64::from(len.max(1))).min(100) as u32
    }

    /// Сколько файла партии ушло на сервер, %; `None` — отправки нет или она кончилась.
    pub fn sent(&self) -> Option<u32> {
        let (at, len) = (self.up_at.load(Relaxed), self.up_len.load(Relaxed));
        (at < len).then(|| (u64::from(at) * 100 / u64::from(len)) as u32)
    }
}

/// Запись файла партии со счётом в [`FileOnWay`]. Мелкими кусками: целый кусок сообщения (192 КБ) система берёт сразу, и на
/// медленной линии счёт стоял бы полминуты.
struct Counted<'a, W> {
    wr: &'a mut W,
    way: &'a FileOnWay,
}

impl<W: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for Counted<'_, W> {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        const PART: usize = 16 << 10;
        let part = &buf[..buf.len().min(PART)];
        let got = std::pin::Pin::new(&mut *self.wr).poll_write(cx, part);
        if let std::task::Poll::Ready(Ok(n)) = &got {
            self.way.up_at.fetch_add(*n as u32, Relaxed);
        }
        got
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut *self.wr).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut *self.wr).poll_shutdown(cx)
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        self.file.cancel.notify_one();
    }
}

impl Net {
    /// Забрать связь; на месте остаётся закрытая.
    pub fn take(&mut self) -> Net {
        let (tx, rx) = (tmpsc::unbounded_channel().0, mpsc::channel().1);
        let file = Default::default();
        std::mem::replace(self, Net { tx, rx, file })
    }
}

pub fn start(addr: String, name: String) -> Net {
    start_join(addr, name, None)
}

/// Адрес комнаты хаба: `хост:порт#номер`. Без `#` — свой сервер или выделенный без комнат.
pub fn split_hub(addr: &str) -> (String, Option<u32>) {
    match addr.rsplit_once('#') {
        Some((a, r)) => match r.trim().parse() {
            Ok(n) => (a.trim().to_string(), Some(n)),
            Err(_) => (addr.trim().to_string(), None),
        },
        None => (addr.trim().to_string(), None),
    }
}

/// Как попасть к серверу: прямо или через хаб — в комнату, или создать комнату (с файлом партии, gzip).
pub enum Route {
    Direct,
    Join(u32),
    Create {
        name: String,
        room: mv_proto::HubNew,
        upload: Option<Vec<u8>>,
        /// Пароль новой партии; пусто — вход свободный.
        password: String,
    },
}

/// Пароли партий, введённые или заданные в этом запуске: по адресу входа (`хост:порт`, у комнаты хаба —
/// с `#номер`). С ними клиент входит, переподключается и входит в свою закрытую партию без вопроса.
static PASSWORDS: std::sync::Mutex<std::collections::BTreeMap<String, String>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Помнить пароль партии по адресу `addr`; пустой — забыть.
pub fn remember_password(addr: &str, password: &str) {
    let Ok(mut m) = PASSWORDS.lock() else { return };
    let password = password.trim();
    if password.is_empty() {
        m.remove(addr.trim());
    } else {
        m.insert(addr.trim().to_string(), password.to_string());
    }
}

/// Пароль партии по адресу `addr`, если его вводили.
pub fn password_for(addr: &str) -> Option<String> {
    PASSWORDS.lock().ok()?.get(addr.trim()).cloned()
}

/// Отказ партии с паролем — словами (вход не из лобби «ВОЙТИ», где пароль спросят).
pub fn password_text(wrong: bool) -> String {
    if wrong {
        "пароль партии не подошёл".into()
    } else {
        "партия закрыта паролем — войдите в неё через «Войти» главного меню".into()
    }
}

/// Первое сообщение комнаты по ключу создателя из [`ServerMsg::HubEnter`] (у арены и квеста — ключ входа).
pub type Hello = Box<dyn FnOnce(Option<u64>) -> ClientMsg + Send>;

/// Запрос хаба до входа в комнату: `HubJoin` / `HubCreate` (+ куски файла), ответы до [`ServerMsg::HubEnter`]
/// включительно — окну (этапы новой игры, номер комнаты). Итог — комната и ключ создателя; отказ — текст.
async fn hub_enter<R, W>(
    rd: &mut R,
    wr: &mut W,
    route: Route,
    ev: &mpsc::Sender<NetEvent>,
    way: &FileOnWay,
) -> Result<(Option<u32>, Option<u64>), String>
where
    R: tokio::io::AsyncReadExt + Unpin,
    W: tokio::io::AsyncWriteExt + Unpin,
{
    if !matches!(route, Route::Direct)
        && let Some(why) = crate::modsync::blocking(matches!(route, Route::Join(_)))
    {
        return Err(why);
    }
    let mods = mv_data::install::network_choice();
    let known = matches!(
        &route,
        Route::Create {
            room: mv_proto::HubNew::LoadKnown { .. },
            ..
        }
    );
    let (first, upload) = match route {
        Route::Direct => return Ok((None, None)),
        Route::Join(room) => (
            ClientMsg::HubJoin {
                protocol: PROTOCOL,
                mods,
                room,
            },
            None,
        ),
        Route::Create {
            name,
            room,
            upload,
            password,
        } => (
            ClientMsg::HubCreate {
                protocol: PROTOCOL,
                name,
                mods,
                room,
                password,
            },
            upload,
        ),
    };
    write_msg(wr, &first).await.map_err(|e| e.to_string())?;
    let Some(file) = upload else {
        return wait_for_room(rd, ev, None).await;
    };
    // Сервер сперва ищет это сохранение у себя: файл — только по его просьбе.
    if known && let Answer::Entered(room, key) = hub_answer(rd, ev).await? {
        return Ok((room, key));
    }
    upload_and_enter(rd, wr, &file, ev, way).await
}

/// Что ответил хаб на создание комнаты: она готова (номер и ключ создателя) или нужен файл партии.
enum Answer {
    Entered(Option<u32>, Option<u64>),
    Upload,
}

// Хаб может отказать уже на HubCreate, например когда места кончились.
// Читаем параллельно с записью. При обрыве записи дочитываем тот же ответ
// (в том числе частично полученный заголовок), чтобы не потерять причину.
async fn upload_and_enter(
    rd: &mut (impl tokio::io::AsyncRead + Unpin),
    wr: &mut (impl tokio::io::AsyncWrite + Unpin),
    file: &[u8],
    ev: &mpsc::Sender<NetEvent>,
    way: &FileOnWay,
) -> Result<(Option<u32>, Option<u64>), String> {
    way.up_len.store(file.len() as u32, Relaxed);
    let mut wr = Counted { wr, way };
    let upload = async {
        for chunk in file.chunks(mv_proto::HUB_CHUNK) {
            write_msg(&mut wr, &ClientMsg::HubChunk(chunk.to_vec())).await?;
        }
        Ok::<_, mv_proto::NetError>(())
    };
    let reply = wait_for_room(rd, ev, Some(way));
    tokio::pin!(reply);
    tokio::select! {
        biased;
        result = &mut reply => result,
        sent = upload => match sent {
            Ok(()) => reply.await,
            Err(e) => tokio::time::timeout(std::time::Duration::from_secs(2), reply)
                .await.unwrap_or_else(|_| Err(format!("файл партии на сервер: {e}"))),
        }
    }
}

async fn wait_for_room(
    rd: &mut (impl tokio::io::AsyncRead + Unpin),
    ev: &mpsc::Sender<NetEvent>,
    upload: Option<&FileOnWay>,
) -> Result<(Option<u32>, Option<u64>), String> {
    match hub_answer_in(rd, ev, upload, HUB_QUIET).await? {
        Answer::Entered(room, key) => Ok((room, key)),
        Answer::Upload => Err("сервер попросил файл партии, который уже получил".into()),
    }
}

const HUB_QUIET: std::time::Duration = std::time::Duration::from_secs(60);

async fn hub_answer(
    rd: &mut (impl tokio::io::AsyncRead + Unpin),
    ev: &mpsc::Sender<NetEvent>,
) -> Result<Answer, String> {
    hub_answer_in(rd, ev, None, HUB_QUIET).await
}

async fn hub_answer_in(
    rd: &mut (impl tokio::io::AsyncRead + Unpin),
    ev: &mpsc::Sender<NetEvent>,
    upload: Option<&FileOnWay>,
    quiet: std::time::Duration,
) -> Result<Answer, String> {
    loop {
        // Пока грузим файл, хаб может молчать. При продлении срока дочитываем то же сообщение.
        let incoming = read_msg::<_, ServerMsg>(&mut *rd);
        tokio::pin!(incoming);
        let response = loop {
            let sent = || upload.map(|way| way.up_at.load(Relaxed));
            let before = sent();
            match tokio::time::timeout(quiet, &mut incoming).await {
                Ok(reply) => break reply,
                Err(_) if sent() != before => continue,
                Err(_) => {
                    let why = "Сервер не ответил за минуту. Попробуйте войти снова.".to_string();
                    let _ = ev.send(NetEvent::Msg(Box::new(ServerMsg::Error(why.clone())), None));
                    return Err(why);
                }
            }
        };
        match response {
            // Отказ — и окну, как отказ самой партии: обрыв связи от него отличают.
            Ok(ServerMsg::Error(e)) => {
                crate::selfupdate::refused(&e);
                let _ = ev.send(NetEvent::Msg(Box::new(ServerMsg::Error(e.clone())), None));
                return Err(e);
            }
            Ok(ServerMsg::HubUpload) => return Ok(Answer::Upload),
            Ok(m) => {
                let entered = match &m {
                    ServerMsg::HubEnter { room, key, .. } => {
                        Some(Answer::Entered(Some(*room), *key))
                    }
                    _ => None,
                };
                let _ = ev.send(NetEvent::Msg(Box::new(m), None));
                if let Some(entered) = entered {
                    return Ok(entered);
                }
            }
            Err(e) => return Err(format!("сервер не ответил: {e}")),
        }
    }
}

/// Список комнат хаба `addr` — по одному подключению, с ожиданием до 5 с.
pub fn hub_list(addr: &str) -> Result<Vec<mv_proto::HubRoom>, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(fetch_hub_list(addr))
}

/// Сроки попыток подключиться к серверу. Каждая — новым сокетом: на дальней дороге первый запрос теряется, и одна попытка в
/// 3 с кончалась «не отвечает» при живом сервере. Отказ сервера приходит сразу и повторов не ждёт.
const TRIES: [std::time::Duration; 3] = [std::time::Duration::from_secs(3); 3];

/// Фора адресам IPv4: свой сервер игрока слушает только их, а имя компьютера Windows отдаёт сперва адресом IPv6.
const V6_LATER: std::time::Duration = std::time::Duration::from_millis(250);

/// Подключение к `addr` за [`TRIES`]; не ответил ни разу — [`std::io::ErrorKind::TimedOut`]. У имени бывает несколько
/// адресов — пробуются все разом, берётся первый ответивший.
pub(crate) async fn connect(addr: &str) -> std::io::Result<tokio::net::TcpStream> {
    for t in TRIES {
        let one = async {
            let all = tokio::net::lookup_host(addr).await?.collect();
            connect_any(all).await
        };
        if let Ok(r) = tokio::time::timeout(t, one).await {
            return r;
        }
    }
    Err(std::io::ErrorKind::TimedOut.into())
}

/// Первый ответивший из адресов `all`; отказали все — отказ последнего.
pub(crate) async fn connect_any(
    all: Vec<std::net::SocketAddr>,
) -> std::io::Result<tokio::net::TcpStream> {
    let v4 = all.iter().any(std::net::SocketAddr::is_ipv4);
    let mut tries = tokio::task::JoinSet::new();
    for a in all {
        tries.spawn(async move {
            if v4 && a.is_ipv6() {
                tokio::time::sleep(V6_LATER).await;
            }
            tokio::net::TcpStream::connect(a).await
        });
    }
    let mut last = std::io::ErrorKind::NotFound.into();
    while let Some(r) = tries.join_next().await {
        match r {
            Ok(Ok(s)) => return Ok(s),
            Ok(Err(e)) => last = e,
            Err(e) => last = std::io::Error::other(e),
        }
    }
    Err(last)
}

/// Моды комнаты названы путями внутри папки модов: сетевой путь (`\\\\сервер\\папка`) заставил бы лобби обратиться к
/// чужой машине — такую комнату не показываем.
fn sound_mods(mods: &[String]) -> bool {
    mods.iter().all(|m| mv_proto::mod_path_parts(m).is_some())
}

// Короткий HubList понимают и прежние комплекты. В HubCreate меняются
// поля новой игры, поэтому старый хаб может не дочитать его до проверки версии.
async fn fetch_hub_list(addr: &str) -> Result<Vec<mv_proto::HubRoom>, String> {
    let to = std::time::Duration::from_secs(5);
    let mut s = match connect(addr).await {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
            return Err(format!("сервер {addr} не отвечает"));
        }
        Err(e) => return Err(format!("нет связи с сервером {addr}: {e}")),
    };
    write_msg(&mut s, &ClientMsg::HubList { protocol: PROTOCOL })
        .await
        .map_err(|e| e.to_string())?;
    match tokio::time::timeout(to, read_msg::<_, ServerMsg>(&mut s)).await {
        Ok(Ok(ServerMsg::HubRooms(mut r))) => {
            r.retain(|r| sound_mods(&r.mods));
            Ok(r)
        }
        Ok(Ok(ServerMsg::Error(e))) => {
            crate::selfupdate::refused(&e);
            Err(e)
        }
        Ok(Ok(_)) | Ok(Err(_)) => Err(format!(
            "{addr} — не сервер с комнатами (старая сборка или свой сервер игрока)"
        )),
        Err(_) => Err(format!("сервер {addr} не отвечает")),
    }
}

/// Подключение экрана «Войти» (протокол 95): [`ClientMsg::Joining`], дальше — только чтение (`Waiting` партии).
/// Связь рвётся, когда `Net` выброшен (очередь команд закрыта). Пароль партии — если его уже вводили.
pub fn start_probe(addr: String, name: String) -> Net {
    crate::selfupdate::ask_again();
    let password = password_for(&addr);
    let hi = ClientMsg::Joining {
        protocol: PROTOCOL,
        name,
    };
    let first = password.map(ClientMsg::PartyPassword);
    start_reader(addr, first.into_iter().chain([hi]).collect())
}

/// Чат сервера `addr` для лобби: связь живёт, пока жив `Net`.
pub fn start_lounge(addr: String, name: String) -> Net {
    let hi = ClientMsg::HubChat {
        protocol: PROTOCOL,
        name,
    };
    start_reader(addr, vec![hi])
}

/// Подключение к `addr` (комната хаба — `адрес#номер`): первые сообщения `first`, дальше — чтение и команды окна.
fn start_reader(addr: String, first: Vec<ClientMsg>) -> Net {
    let (addr, room) = split_hub(&addr);
    let ping = first.last().map_or(PING_AFTER, ping_after);
    let (cmd_tx, cmd_rx) = tmpsc::unbounded_channel::<ClientMsg>();
    let (ev_tx, ev_rx) = mpsc::channel::<NetEvent>();
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        rt.block_on(async move {
            let sock = match connect(&addr).await {
                Ok(s) => s,
                Err(e) => {
                    let _ = ev_tx.send(NetEvent::Lost(match e.kind() {
                        std::io::ErrorKind::TimedOut => format!("{addr} не отвечает"),
                        _ => format!("нет связи с {addr}: {e}"),
                    }));
                    return;
                }
            };
            let (mut rd, mut wr) = sock.into_split();
            if let Some(room) = room
                && let Err(e) = hub_enter(
                    &mut rd,
                    &mut wr,
                    Route::Join(room),
                    &ev_tx,
                    &Default::default(),
                )
                .await
            {
                let _ = ev_tx.send(NetEvent::Lost(e));
                return;
            }
            for m in &first {
                if write_msg(&mut wr, m).await.is_err() {
                    let _ = ev_tx.send(NetEvent::Lost(format!("нет связи с {addr}")));
                    return;
                }
            }
            let notes = crate::screens::announce::Link::new();
            let read = async {
                while let Ok(m) = read_msg::<_, ServerMsg>(&mut rd).await {
                    if let ServerMsg::PartyMods(mods) = m {
                        let local = mv_data::install::network_choice();
                        if let Some(e) = mv_server::mods_mismatch(Some(&mods), local.as_deref()) {
                            let _ = ev_tx.send(NetEvent::Msg(Box::new(ServerMsg::Error(e)), None));
                            return;
                        }
                        continue;
                    }
                    if matches!(m, ServerMsg::Pong { t: IDLE_PING, .. }) || notes.heard(&m) {
                        continue;
                    }
                    if let ServerMsg::Error(e) = &m {
                        crate::selfupdate::refused(e);
                    }
                    if ev_tx.send(NetEvent::Msg(Box::new(m), None)).is_err() {
                        return;
                    }
                }
                let _ = ev_tx.send(NetEvent::Lost("связь с хостом потеряна".into()));
            };
            // Экран закрыт (`Net` выброшен) — очередь команд закрыта: связь рвётся.
            // Не ушла запись — связи нет, и об этом надо сказать: чат лобби иначе молчал бы до закрытия экрана.
            tokio::select! {
                _ = read => {}
                result = write_commands(wr,cmd_rx,ping) => {
                    if let Err(e) = result {
                        let _ = ev_tx.send(NetEvent::Lost(format!("связь с хостом потеряна: {e}")));
                    }
                }
            }
        });
    });
    Net {
        tx: cmd_tx,
        rx: ev_rx,
        file: Default::default(),
    }
}

/// Подключение «Войти» (протокол 94): с выбором экрана создания `ranger` — [`ClientMsg::Join`], без него — `Hello`.
pub fn start_join(addr: String, name: String, ranger: Option<mv_proto::NewRanger>) -> Net {
    let hello = match ranger {
        Some(ranger) => ClientMsg::Join {
            protocol: PROTOCOL,
            name,
            ranger,
            mods: mv_data::install::network_choice(),
        },
        None => ClientMsg::Hello {
            protocol: PROTOCOL,
            name,
            mods: mv_data::install::network_choice(),
        },
    };
    start_with(addr, hello)
}

/// Подключение к `addr` с первым сообщением `hello` (вход в партию или в бой арены, протокол 143); дальше — команды
/// окна серверу и сообщения сервера окну.
pub fn start_with(addr: String, hello: ClientMsg) -> Net {
    let (addr, room) = split_hub(&addr);
    let route = room.map_or(Route::Direct, Route::Join);
    start_route(addr, route, Box::new(move |_| hello))
}

/// История полётов, пришедшая вслед за входом.
fn films(gz: &[u8]) -> Option<ServerMsg> {
    let raw = mv_server::hub::gunzip(gz, 256 << 20).ok()?;
    mv_proto::unpack_history(&raw).map(ServerMsg::FilmHistory)
}

/// Подключение к `addr` по пути `route`; первое сообщение комнаты — `hello` по ключу из `HubEnter`.
pub fn start_route(addr: String, route: Route, hello: Hello) -> Net {
    crate::selfupdate::ask_again();
    let (cmd_tx, cmd_rx) = tmpsc::unbounded_channel::<ClientMsg>();
    let (ev_tx, ev_rx) = mpsc::channel::<NetEvent>();
    // Своя сильная ссылка держала бы очередь команд открытой: связь рвётся, когда `Net` выброшен.
    let replies = cmd_tx.downgrade();
    let file = std::sync::Arc::new(FileOnWay::default());
    let on_way = file.clone();
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                let _ = ev_tx.send(NetEvent::Lost(e.to_string()));
                return;
            }
        };
        rt.block_on(async move {
            let enter = async {
                // Сначала проверяем версию, в том числе до передачи файла партии.
                if matches!(route, Route::Create { .. })
                    && let Err(e) = fetch_hub_list(&addr).await
                {
                    let _ = ev_tx.send(NetEvent::Lost(e));
                    return None;
                }
                let sock = match connect(&addr).await {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ev_tx.send(NetEvent::Lost(match e.kind() {
                            std::io::ErrorKind::TimedOut => format!("{addr} не отвечает"),
                            _ => format!("нет связи с {addr}: {e}"),
                        }));
                        return None;
                    }
                };
                let _ = sock.set_nodelay(true);
                let (mut rd, mut wr) = sock.into_split();
                let made = match &route {
                    Route::Create { password, .. } => Some(password.clone()),
                    _ => None,
                };
                let (room, key) = match hub_enter(&mut rd, &mut wr, route, &ev_tx, &on_way).await {
                    Ok(k) => k,
                    Err(e) => {
                        let _ = ev_tx.send(NetEvent::Lost(e));
                        return None;
                    }
                };
                let hello = hello(key);
                let ping = ping_after(&hello);
                // Пароль партии — до входа; свою новую комнату помним с её паролем.
                let place = room.map_or_else(|| addr.clone(), |n| format!("{addr}#{n}"));
                if let Some(p) = made {
                    remember_password(&place, &p);
                }
                if matches!(hello, ClientMsg::Hello { .. } | ClientMsg::Join { .. })
                    && let Some(p) = password_for(&place)
                    && let Err(e) = write_msg(&mut wr, &ClientMsg::PartyPassword(p)).await
                {
                    let _ = ev_tx.send(NetEvent::Lost(e.to_string()));
                    return None;
                }
                if let Err(e) = write_msg(&mut wr, &hello).await {
                    let _ = ev_tx.send(NetEvent::Lost(e.to_string()));
                    return None;
                }
                Some((rd, wr, ping))
            };
            // Отмена покрывает и запрос версии, и передачу файла. При одновременном
            // ответе хаба и закрытии экрана не посылаем HubCreate.
            let (rd, wr, ping) = tokio::select! {
                biased;
                _ = on_way.cancel.notified() => return,
                result = enter => match result {
                    Some(link) => link,
                    None => return,
                },
            };
            exchange(rd, wr, cmd_rx, ping, &ev_tx, replies, &on_way).await;
        });
    });
    Net {
        tx: cmd_tx,
        rx: ev_rx,
        file,
    }
}

/// Читать сообщения, пока идёт и запись. Закрытая окном очередь — штатный конец,
/// ошибка записи — обрыв, даже если сервер оставил чтение открытым.
async fn exchange(
    mut rd: impl tokio::io::AsyncRead + Unpin,
    wr: impl tokio::io::AsyncWrite + Unpin,
    cmd_rx: tmpsc::UnboundedReceiver<ClientMsg>,
    ping: std::time::Duration,
    ev_tx: &mpsc::Sender<NetEvent>,
    replies: tmpsc::WeakUnboundedSender<ClientMsg>,
    on_way: &FileOnWay,
) {
    let mut refusal = None;
    let read = async {
        let mut welcomed = false;
        let mut save = mv_proto::SaveParts::default();
        let mut journal = mv_proto::JournalParts::default();
        let mut texts = mv_proto::MessageTexts::default();
        let notes = crate::screens::announce::Link::new();
        loop {
            match mv_proto::read_game(&mut rd).await {
                Ok((m, timing, n, r, d)) => {
                    on_way.heard(&m);
                    // Сохранение партии хаба идёт кусками: окну — целым, серверу — ответ на каждый кусок.
                    let Some(m) = journal.feed(m) else {
                        continue;
                    };
                    let (m, reply) = save.feed(m);
                    if reply && let Some(tx) = replies.upgrade() {
                        let _ = tx.send(ClientMsg::SaveGot);
                    }
                    let mut m = match m {
                        None | Some(ServerMsg::Pong { t: IDLE_PING, .. }) => continue,
                        Some(m) if notes.heard(&m) => continue,
                        Some(ServerMsg::SaveFile { name, gz })
                            if name == mv_proto::HISTORY_FILE =>
                        {
                            match films(&gz) {
                                Some(m) => m,
                                None => continue,
                            }
                        }
                        Some(m) => m,
                    };
                    texts.fill(&mut m);
                    if crate::turn_bench::active() {
                        match &m {
                            ServerMsg::DayResult { day, .. } => eprintln!(
                                "turn_receive day={day} us={} bytes={n} read_us={} decode_us={} timing={timing:?}",
                                crate::turn_bench::us(),
                                r.as_micros(),
                                d.as_micros()
                            ),
                            ServerMsg::SaveFile { .. } => eprintln!(
                                "save_receive us={} bytes={n} read_us={} decode_us={}",
                                crate::turn_bench::us(),
                                r.as_micros(),
                                d.as_micros()
                            ),
                            _ => {}
                        }
                    }
                    match &m {
                        ServerMsg::Error(reason) if !welcomed => {
                            crate::selfupdate::refused(reason);
                            refusal = Some(reason.clone())
                        }
                        ServerMsg::PasswordNeeded { wrong } => {
                            refusal = Some(password_text(*wrong))
                        }
                        ServerMsg::Welcome { .. } => {
                            welcomed = true;
                            refusal = None;
                        }
                        _ => {}
                    }
                    if ev_tx.send(NetEvent::Msg(Box::new(m), timing)).is_err() {
                        break Ok(());
                    }
                }
                Err(e) => break Err(e),
            }
        }
    };
    let result = tokio::select! {
        // Если хост уже прислал отказ, прочитать его раньше ошибки записи.
        biased;
        result = read => result,
        result = write_commands(wr, cmd_rx, ping) => result,
    };
    if let Err(e) = result {
        let reason = refusal.unwrap_or_else(|| format!("связь потеряна: {e}"));
        let _ = ev_tx.send(NetEvent::Lost(reason));
    }
}
