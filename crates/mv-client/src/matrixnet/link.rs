//! Соединения лобби MatrixNet вне потока отрисовки: строка — UTF-8 до `\n` (`\r`, `\r\n` — тоже конец строки), строка
//! длиннее 64 КБ — обрыв (`LineCap`). Клиент ([`Link`]) — к директории сервера или к LAN-хозяину; хозяин
//! ([`Listener`]) — порт лобби LAN и поток на каждого гостя. В сокет пишет один поток соединения: поток окна
//! только кладёт строку в очередь и записи не ждёт. Короткие строки и `PONG` идут вперёд, файл карты или мода (мегабайты
//! кусками: [`Listener::send_file`], [`Link::send_bulk`]) — строка за строкой между ними.

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Запись в сокет не ждёт дольше — соединение считается мёртвым. Ждёт только его пишущий поток: кусок файла (40 КБ) по
/// медленной линии идёт секунды.
const WRITE_TIMEOUT: Duration = Duration::from_secs(20);
/// Сколько закрытие ждёт, пока уйдут последние строки (`LEAVE|`, `KICK`).
const CLOSE_WAIT: Duration = Duration::from_millis(300);
/// Строк в очереди больше — та сторона их не читает: соединение закрывается.
const SHORT_MAX: usize = 20_000;

/// Файл в очереди: оставшиеся строки, сколько их было и куда писать проценты.
struct Bulk {
    lines: VecDeque<String>,
    total: usize,
    pct: Option<Arc<AtomicI32>>,
}

impl Bulk {
    /// Ушла ещё одна строка: проценты — до 99, после последней — 100.
    fn sent(&self) {
        let Some(p) = &self.pct else { return };
        let done = self.total - self.lines.len();
        let v = if self.lines.is_empty() {
            100
        } else {
            ((done * 100 / self.total.max(1)) as i32).min(99)
        };
        p.store(v, Ordering::Relaxed);
    }

    fn failed(&self) {
        if let Some(p) = &self.pct {
            p.store(-1, Ordering::Relaxed);
        }
    }
}

/// Очереди одного соединения.
#[derive(Default)]
struct Queues {
    /// Сокет есть: до соединения и после конца строки не берутся.
    socket: Option<TcpStream>,
    short: VecDeque<String>,
    bulk: VecDeque<Bulk>,
    /// Дописать короткие строки и закрыть.
    closing: bool,
}

/// Пишущая сторона соединения: очереди и поток, который один пишет в сокет.
#[derive(Clone, Default)]
struct Writer(Arc<(Mutex<Queues>, Condvar)>);

impl Writer {
    fn queues(&self) -> std::sync::MutexGuard<'_, Queues> {
        self.0.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Соединение есть: поток записи.
    fn start(&self, s: TcpStream) -> std::io::Result<()> {
        let w = s.try_clone()?;
        self.queues().socket = Some(s);
        let me = self.clone();
        std::thread::spawn(move || {
            me.run(&w);
            me.end();
        });
        Ok(())
    }

    /// Писать, пока не закроют или запись не сорвётся.
    fn run(&self, mut s: &TcpStream) {
        loop {
            let mut q = self.queues();
            let (line, job) = loop {
                if q.socket.is_none() {
                    return;
                }
                if let Some(l) = q.short.pop_front() {
                    break (l, None);
                }
                if q.closing {
                    return;
                }
                if let Some(mut b) = q.bulk.pop_front() {
                    match b.lines.pop_front() {
                        Some(l) => break (l, Some(b)),
                        None => b.sent(),
                    }
                    continue;
                }
                q = (self.0.1.wait(q)).unwrap_or_else(|e| e.into_inner());
            };
            drop(q);
            let ok = s.write_all(format!("{line}\n").as_bytes()).is_ok();
            if let Some(b) = job {
                if !ok {
                    b.failed();
                    return;
                }
                b.sent();
                if !b.lines.is_empty() {
                    let mut q = self.queues();
                    if q.closing || q.socket.is_none() {
                        b.failed();
                    } else {
                        q.bulk.push_front(b);
                    }
                }
            } else if !ok {
                return;
            }
        }
    }

    /// Соединение кончилось: сокет закрыт, недосланное брошено.
    fn end(&self) {
        let mut q = self.queues();
        if let Some(s) = q.socket.take() {
            let _ = s.shutdown(Shutdown::Both);
        }
        q.short.clear();
        for b in q.bulk.drain(..) {
            b.failed();
        }
        drop(q);
        self.0.1.notify_all();
    }

    /// Короткая строка вперёд файлов; `false` — соединения нет.
    fn send(&self, line: &str) -> bool {
        let mut q = self.queues();
        if q.socket.is_none() || q.closing {
            return false;
        }
        if q.short.len() >= SHORT_MAX {
            drop(q);
            self.end();
            return false;
        }
        q.short.push_back(line.to_string());
        drop(q);
        self.0.1.notify_all();
        true
    }

    /// Файл строками, за уже стоящими; `false` — соединения нет.
    fn bulk(&self, lines: Vec<String>, pct: Option<Arc<AtomicI32>>) -> bool {
        let b = Bulk {
            total: lines.len(),
            lines: lines.into(),
            pct,
        };
        let mut q = self.queues();
        if q.socket.is_none() || q.closing {
            b.failed();
            return false;
        }
        q.bulk.push_back(b);
        drop(q);
        self.0.1.notify_all();
        true
    }

    /// Дописать короткие строки (не дольше [`CLOSE_WAIT`]) и закрыть.
    fn close(&self) {
        let mut q = self.queues();
        if q.socket.is_none() {
            return;
        }
        q.closing = true;
        self.0.1.notify_all();
        let (q, _) = (self.0.1)
            .wait_timeout_while(q, CLOSE_WAIT, |q| q.socket.is_some())
            .unwrap_or_else(|e| e.into_inner());
        drop(q);
        self.end();
    }
}

/// Чтение строк из потока байтов: конец — `\n`, `\r` или `\r\n`.
#[derive(Default)]
pub struct Lines {
    buf: Vec<u8>,
    skip_lf: bool,
}

impl Lines {
    /// Скормить байты; готовые строки — в `out`. `Err` — строка длиннее [`super::wire::LINE_MAX`].
    pub fn feed(&mut self, bytes: &[u8], out: &mut Vec<String>) -> Result<(), ()> {
        for &b in bytes {
            if std::mem::take(&mut self.skip_lf) && b == b'\n' {
                continue;
            }
            match b {
                b'\n' | b'\r' => {
                    self.skip_lf = b == b'\r';
                    out.push(String::from_utf8_lossy(&self.buf).into_owned());
                    self.buf.clear();
                }
                _ => {
                    if self.buf.len() >= super::wire::LINE_MAX {
                        return Err(());
                    }
                    self.buf.push(b);
                }
            }
        }
        Ok(())
    }
}

/// Событие клиента.
#[derive(Debug, PartialEq, Eq)]
pub enum LinkEv {
    Connected,
    Line(String),
    /// Соединение кончилось (причина словами).
    Closed(String),
}

/// Клиентское соединение.
pub struct Link {
    out: Writer,
    pub rx: Receiver<LinkEv>,
    closed: Arc<AtomicBool>,
}

/// Чтение соединения до его конца. На `PING` директории отвечает сам, сразу: по этим ответам сервер MatrixNet перед
/// стартом выбирает задержку команд на весь бой. Из потока окна ответ ждал кадра, а окно в этот миг готовит бой — при
/// связи в 50 мс сервер намеривал 600 и ставил наибольшую задержку. Так же и у лаунчера MatrixNet.
fn read_loop(
    mut s: TcpStream,
    pong: Option<&Writer>,
    tx: &Sender<LinkEv>,
    stop: &AtomicBool,
) -> String {
    let mut lines = Lines::default();
    let mut buf = [0u8; 16384];
    loop {
        let n = match s.read(&mut buf) {
            Ok(0) => return "соединение закрыто".into(),
            Ok(n) => n,
            Err(e) => return e.to_string(),
        };
        let mut got = Vec::new();
        if lines.feed(&buf[..n], &mut got).is_err() {
            let _ = s.shutdown(Shutdown::Both);
            return "строка длиннее 64 КБ".into();
        }
        for l in got {
            if let Some(token) = l.strip_prefix("PING|")
                && let Some(w) = pong
            {
                w.send(&format!("PONG|{token}"));
                continue;
            }
            if stop.load(Ordering::Relaxed) || tx.send(LinkEv::Line(l)).is_err() {
                return "закрыто".into();
            }
        }
    }
}

fn send_first(
    first: &[String],
    stop: &AtomicBool,
    mut write: impl FnMut(&[u8]) -> std::io::Result<()>,
) -> std::io::Result<()> {
    for line in first {
        if stop.load(Ordering::Acquire) {
            break;
        }
        write(format!("{line}\n").as_bytes())?;
    }
    Ok(())
}

impl Link {
    /// Подключиться к `host:port` в своём потоке; первые строки (`HELLO`, `JOIN`) уходят сразу после соединения.
    pub fn connect(host: &str, port: u16, first: Vec<String>) -> Link {
        let (tx, rx) = channel();
        let out = Writer::default();
        let closed = Arc::new(AtomicBool::new(false));
        let (w, stop, addr) = (out.clone(), closed.clone(), format!("{host}:{port}"));
        std::thread::spawn(move || {
            let conn = addr
                .to_socket_addrs()
                .map_err(|e| e.to_string())
                .and_then(|mut a| a.next().ok_or_else(|| "адрес не найден".to_string()))
                .and_then(|a| {
                    TcpStream::connect_timeout(&a, Duration::from_secs(8))
                        .map_err(|e| e.to_string())
                });
            let s = match conn {
                Ok(s) => s,
                Err(e) => {
                    let _ = tx.send(LinkEv::Closed(e));
                    return;
                }
            };
            let _ = s.set_nodelay(true);
            let _ = s.set_write_timeout(Some(WRITE_TIMEOUT));
            let Ok(reader) = s.try_clone() else {
                let _ = tx.send(LinkEv::Closed("сокет не клонируется".into()));
                return;
            };
            if let Err(e) = send_first(&first, &stop, |bytes| (&s).write_all(bytes)) {
                let _ = s.shutdown(Shutdown::Both);
                let _ = tx.send(LinkEv::Closed(e.to_string()));
                return;
            }
            if stop.load(Ordering::Relaxed) {
                let _ = s.shutdown(Shutdown::Both);
                return;
            }
            if w.start(s).is_err() {
                let _ = tx.send(LinkEv::Closed("сокет не клонируется".into()));
                return;
            }
            // Закрыли, пока соединялись.
            if stop.load(Ordering::Relaxed) {
                w.close();
                return;
            }
            let _ = tx.send(LinkEv::Connected);
            let why = read_loop(reader, Some(&w), &tx, &stop);
            w.end();
            let _ = tx.send(LinkEv::Closed(why));
        });
        Link { out, rx, closed }
    }

    /// Послать строку (без `\n`): в очередь, записи не ждёт; `false` — соединения нет.
    pub fn send(&self, line: &str) -> bool {
        self.out.send(line)
    }

    /// Много строк между короткими (куски своей карты серверу, `CmUpload`): `pct` — сколько ушло, в процентах, до 99;
    /// после последней строки — 100; запись не прошла — −1.
    pub fn send_bulk(&self, lines: Vec<String>, pct: Arc<AtomicI32>) {
        pct.store(0, Ordering::Relaxed);
        self.out.bulk(lines, Some(pct));
    }

    /// Закрыть: последние строки (`LEAVE|`) ещё уходят, файл — нет.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.out.close();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.close();
    }
}

/// Событие хозяина LAN: гость `id` пришёл, прислал строку, ушёл.
#[derive(Debug, PartialEq, Eq)]
pub enum HostEv {
    Came(u32),
    Line(u32, String),
    Gone(u32),
}

/// Порт лобби LAN-хозяина.
pub struct Listener {
    pub rx: Receiver<HostEv>,
    conns: Arc<Mutex<BTreeMap<u32, Writer>>>,
    stop: Arc<AtomicBool>,
}

/// Кусок файла в строке (`MapRxChunk`).
pub const CHUNK: usize = 30_000;

/// Строки файла для гостя (`SendFileLan`): `MAPFILE|имя|размер|sha256|кусков`, куски `MAPCHUNK|имя|k|base64`,
/// `MAPEND|имя`.
pub fn file_lines(name: &str, data: &[u8]) -> Vec<String> {
    let n = data.len().div_ceil(CHUNK);
    let mut v = Vec::with_capacity(n + 2);
    v.push(format!(
        "MAPFILE|{name}|{}|{}|{n}",
        data.len(),
        super::mapfile::sha256_hex(data)
    ));
    for (i, c) in data.chunks(CHUNK).enumerate() {
        v.push(format!(
            "MAPCHUNK|{name}|{i}|{}",
            super::mapfile::b64_encode(c)
        ));
    }
    v.push(format!("MAPEND|{name}"));
    v
}

impl Listener {
    /// Слушать `port` на всех адресах (`TcpListener(IPAddress.Any, port + 1)` лаунчера).
    pub fn listen(port: u16) -> std::io::Result<Listener> {
        let l = TcpListener::bind(("0.0.0.0", port))?;
        l.set_nonblocking(true)?;
        let (tx, rx) = channel();
        let conns: Arc<Mutex<BTreeMap<u32, Writer>>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (cs, st) = (conns.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut next = 1u32;
            while !st.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((s, _)) => {
                        let id = next;
                        next += 1;
                        let _ = s.set_nonblocking(false);
                        let _ = s.set_nodelay(true);
                        let _ = s.set_write_timeout(Some(WRITE_TIMEOUT));
                        let Ok(reader) = s.try_clone() else { continue };
                        let w = Writer::default();
                        if w.start(s).is_err() {
                            continue;
                        }
                        cs.lock().unwrap().insert(id, w.clone());
                        if tx.send(HostEv::Came(id)).is_err() {
                            return;
                        }
                        let (tx2, st2) = (tx.clone(), st.clone());
                        std::thread::spawn(move || {
                            let (ltx, lrx) = channel();
                            let fwd = std::thread::spawn(move || {
                                while let Ok(LinkEv::Line(l)) = lrx.recv() {
                                    if tx2.send(HostEv::Line(id, l)).is_err() {
                                        return tx2;
                                    }
                                }
                                tx2
                            });
                            read_loop(reader, None, &ltx, &st2);
                            w.end();
                            drop(ltx);
                            if let Ok(tx2) = fwd.join() {
                                let _ = tx2.send(HostEv::Gone(id));
                            }
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(250)),
                }
            }
        });
        Ok(Listener { rx, conns, stop })
    }

    fn conn(&self, id: u32) -> Option<Writer> {
        self.conns.lock().unwrap().get(&id).cloned()
    }

    /// Строка гостю `id` в очередь, записи не ждёт; `false` — его нет.
    pub fn send(&self, id: u32, line: &str) -> bool {
        self.conn(id).is_some_and(|c| c.send(line))
    }

    /// Файл гостю `id` (`SendMapFileLan` — в пул потоков, чтобы окно не стояло): строки [`file_lines`] — в очередь
    /// файлов; режет файл свой поток.
    pub fn send_file(&self, id: u32, name: &str, data: Arc<Vec<u8>>) {
        let Some(c) = self.conn(id) else {
            return;
        };
        let name = name.to_string();
        std::thread::spawn(move || {
            c.bulk(file_lines(&name, &data), None);
        });
    }

    /// Строки гостю `id` в очередь его файлов библиотеки: файлы идут один за другим (гость принимает по одному,
    /// `LanModFilesSend`), окно не ждёт.
    pub fn send_queued(&self, id: u32, lines: Vec<String>) {
        if let Some(c) = self.conn(id) {
            c.bulk(lines, None);
        }
    }

    /// Закрыть соединение гостя (после отказа или `KICK`).
    pub fn drop_guest(&self, id: u32) {
        let c = self.conns.lock().unwrap().remove(&id);
        if let Some(c) = c {
            c.close();
        }
    }

    pub fn close(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let ids: Vec<u32> = self.conns.lock().unwrap().keys().copied().collect();
        for id in ids {
            self.drop_guest(id);
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.close();
    }
}

/// Порт свободен для прослушивания (перед LAN: 27960 и 27961 не заняты чужим MatrixNet).
pub fn port_free(port: u16) -> bool {
    TcpListener::bind(("0.0.0.0", port)).is_ok()
}

/// Адрес адаптера для порядка: шлюз IPv4 у адаптера, проводной или Wi-Fi.
#[derive(Clone, Copy, Debug)]
struct Seen {
    ip: std::net::Ipv4Addr,
    gate: bool,
    wire: bool,
}

/// Порядок адресов (`LocalIps` лаунчера): по тому, насколько вероятно на другом конце гость, — проводной или Wi-Fi
/// со шлюзом, любой другой со шлюзом, потом без шлюза (Hamachi, сеть только с хостом, один кабель); 169.254.* —
/// только если больше ничего; ничего — `127.0.0.1`.
fn order_ips(seen: &[Seen]) -> Vec<String> {
    let (mut lan, mut other, mut no_gate, mut apipa) = (vec![], vec![], vec![], vec![]);
    for s in seen {
        let o = s.ip.octets();
        if s.ip.is_loopback() {
            continue;
        }
        let v = if o[0] == 169 && o[1] == 254 {
            &mut apipa
        } else if !s.gate {
            &mut no_gate
        } else if s.wire {
            &mut lan
        } else {
            &mut other
        };
        if !v.contains(&s.ip.to_string()) {
            v.push(s.ip.to_string());
        }
    }
    lan.append(&mut other);
    lan.append(&mut no_gate);
    if lan.is_empty() {
        lan = apipa;
    }
    if lan.is_empty() {
        lan.push("127.0.0.1".into());
    }
    lan
}

/// Все адреса IPv4 этой машины, вероятный для гостя — первым (`LocalIps`). Адаптеры меняются с кабелем и VPN:
/// перечитываются не чаще раза в 5 с. Один адрес по маршруту в интернет называл сеть VirtualBox, Hyper-V, WSL или
/// VPN, где никого нет.
pub fn local_ips() -> Vec<String> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static SEEN: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
    let mut c = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, v)) = c.as_ref()
        && at.elapsed() < Duration::from_secs(5)
    {
        return v.clone();
    }
    let v = order_ips(&adapters());
    *c = Some((Instant::now(), v.clone()));
    v
}

#[cfg(any(windows, test))]
fn adapter_buffer(mut read: impl FnMut(&mut [u64], &mut u32) -> u32) -> Option<Vec<u64>> {
    let mut size = 32 * 1024;
    for _ in 0..3 {
        let mut buf = vec![0; (size as usize).div_ceil(8)];
        match read(&mut buf, &mut size) {
            0 => return Some(buf),
            111 => continue, // ERROR_BUFFER_OVERFLOW: size — сколько нужно
            _ => break,
        }
    }
    None
}

/// Адреса IPv4 работающих адаптеров (кроме петли и туннелей): шлюз, проводной ли.
#[cfg(windows)]
fn adapters() -> Vec<Seen> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKET_ADDRESS};
    const ETHERNET: u32 = 6;
    const WIFI: u32 = 71;
    const LOOPBACK: u32 = 24;
    const TUNNEL: u32 = 131;
    // SAFETY: указатель — из списка, который система положила в наш буфер; адрес IPv4 — байты 4..8 SOCKADDR_IN.
    let v4 = |a: &SOCKET_ADDRESS| unsafe {
        let p = a.lpSockaddr;
        if p.is_null() || (*p).sa_family != AF_INET || a.iSockaddrLength < 8 {
            return None;
        }
        let b = std::slice::from_raw_parts(p.cast::<u8>(), 8);
        Some(std::net::Ipv4Addr::new(b[4], b[5], b[6], b[7]))
    };
    let flags = GAA_FLAG_INCLUDE_GATEWAYS
        | GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_MULTICAST
        | GAA_FLAG_SKIP_DNS_SERVER;
    let Some(buf) = adapter_buffer(|buf, size| {
        // SAFETY: буфер выровнен на 8 и не меньше `size` байт; система пишет в него список адаптеров.
        unsafe {
            GetAdaptersAddresses(
                u32::from(AF_INET.0),
                flags,
                None,
                Some(buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
                size,
            )
        }
    }) else {
        return vec![];
    };
    let mut out = vec![];
    let mut p = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    // SAFETY: обход связных списков, которые система построила внутри `buf`; `buf` жив до конца функции.
    unsafe {
        while !p.is_null() {
            let a = &*p;
            p = a.Next;
            if a.OperStatus != IfOperStatusUp || a.IfType == LOOPBACK || a.IfType == TUNNEL {
                continue;
            }
            let mut gate = false;
            let mut g = a.FirstGatewayAddress;
            while !g.is_null() {
                gate |= v4(&(*g).Address).is_some_and(|ip| !ip.is_unspecified());
                g = (*g).Next;
            }
            let wire = a.IfType == ETHERNET || a.IfType == WIFI;
            let mut u = a.FirstUnicastAddress;
            while !u.is_null() {
                if let Some(ip) = v4(&(*u).Address) {
                    out.push(Seen { ip, gate, wire });
                }
                u = (*u).Next;
            }
        }
    }
    out
}

#[cfg(not(windows))]
fn adapters() -> Vec<Seen> {
    vec![]
}
