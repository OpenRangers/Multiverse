//! Чат вне партии: общий чат сервера — для лобби партий, боёв арены и текстовых квестов, чтобы игроки могли
//! договориться об игре, и журнал чата комнат боя и квеста.
//!
//! Чат сервера — своё подключение к хабу: [`ClientMsg::HubChat`] с именем, в ответ — последние строки
//! ([`ServerMsg::ChatLog`]), под каким номером и именем он здесь ([`ServerMsg::HubYou`]) и кто сейчас в чате
//! ([`ServerMsg::HubPeople`]); дальше строки [`ClientMsg::Chat`] уходят всем. Тёзке к имени дописывается номер.
//! Подключение живёт, пока у игрока открыто лобби. Строки лежат и в файле ([`Lounge::open`]): перезапуск сервера их не
//! стирает.

use crate::addrs::ByAddr;
use mv_proto::{CHAT_KEEP, ChatLine, ClientMsg, PlayerId, ServerMsg, encode, read_client};
use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tracing::{info, warn};

/// Файл чата сервера в папке сохранений хаба.
pub const FILE: &str = "lounge-chat.json";
/// Участников чата сервера не больше.
pub const PEOPLE: usize = 256;
/// Из них с одного адреса: иначе одна машина закрывала бы чат остальным.
const OF_ADDR: usize = 8;
/// Прежнее место того же игрока, молчащее дольше, уступает вернувшемуся: клиент лобби пингует раз в 4 с.
const QUIET: Duration = Duration::from_secs(10);
/// Имён в списке участников не больше.
const NAMES: usize = 64;
/// Очередь кадров участника: не успевает читать — отключается.
const QUEUE: usize = 128;
/// Строка за это время, с запасом [`BURST`] подряд.
const EVERY: Duration = Duration::from_millis(1500);
const BURST: u32 = 5;
const WRITE: Duration = Duration::from_secs(30);

/// Текст строки: без управляющих знаков, не длиннее [`mv_proto::CHAT_MAX`]; пустой — `None`.
pub fn clean(text: &str) -> Option<String> {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(mv_proto::CHAT_MAX)
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Строка — в журнал чата; помнятся последние [`CHAT_KEEP`].
pub fn keep(log: &mut VecDeque<ChatLine>, line: ChatLine) {
    log.push_back(line);
    while log.len() > CHAT_KEEP {
        log.pop_front();
    }
}

/// Журнал чата строкой — для файла и сохранения партии.
pub fn to_text(log: &VecDeque<ChatLine>) -> String {
    serde_json::to_string(log).unwrap_or_default()
}

/// Обратно; пусто или испорчено — чат с начала.
pub fn from_text(text: &str) -> VecDeque<ChatLine> {
    serde_json::from_str(text).unwrap_or_default()
}

/// Последние строки чата.
#[derive(Default)]
pub struct Book(VecDeque<ChatLine>);

impl Book {
    /// Строка игрока `from`; пустая — `None`. Ссылок на предметы вне партии нет.
    pub fn say(&mut self, from: PlayerId, name: &str, text: &str) -> Option<ChatLine> {
        let line = ChatLine {
            from: Some(from),
            name: name.to_string(),
            text: clean(text)?,
            items: Vec::new(),
        };
        keep(&mut self.0, line.clone());
        Some(line)
    }

    /// Чат целиком — вошедшему; строк ещё нет — `None`.
    pub fn log(&self) -> Option<ServerMsg> {
        (!self.0.is_empty()).then(|| ServerMsg::ChatLog {
            on: true,
            lines: self.0.iter().cloned().collect(),
        })
    }
}

/// Темп строк одного игрока: одна за [`EVERY`], подряд — до [`BURST`].
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    left: u32,
    at: Instant,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            left: BURST,
            at: Instant::now(),
        }
    }
}

impl Pace {
    pub fn take(&mut self, now: Instant) -> bool {
        let n = (now.duration_since(self.at).as_millis() / EVERY.as_millis()) as u32;
        if n > 0 {
            self.left = self.left.saturating_add(n).min(BURST);
            self.at = now;
        }
        let ok = self.left > 0;
        self.left = self.left.saturating_sub(1);
        ok
    }
}

type Frame = Arc<Vec<u8>>;

#[derive(Default)]
struct Hall {
    next: PlayerId,
    book: Book,
    /// Где лежит чат; нет — только в памяти.
    file: Option<PathBuf>,
    people: BTreeMap<PlayerId, Guest>,
    /// Темп рассылки списка участников и не разосланная им перемена.
    names_pace: Pace,
    names_new: bool,
}

/// Участник чата.
struct Guest {
    name: String,
    tx: mpsc::Sender<Frame>,
    /// Чей он ([`crate::addrs::key`]), как назвался и когда писал последний раз.
    from: Option<IpAddr>,
    asked: String,
    heard: Instant,
}

impl Hall {
    /// Кадр всем; кто не успевает читать — вон.
    fn send_all(&mut self, msg: &ServerMsg) {
        self.send_but(None, msg);
    }

    fn send_but(&mut self, but: Option<PlayerId>, msg: &ServerMsg) {
        let Ok(buf) = encode(msg) else { return };
        let buf = Arc::new(buf);
        self.people
            .retain(|id, g| Some(*id) == but || g.tx.try_send(Arc::clone(&buf)).is_ok());
    }

    /// Список участников сменился — всем; частые перемены копятся до [`Lounge::flush_names`].
    /// `but` список уже получил.
    fn tell_names(&mut self, but: Option<PlayerId>) {
        self.names_new = !self.names_pace.take(Instant::now());
        if !self.names_new {
            let names = self.names();
            self.send_but(but, &names);
        }
    }

    fn names(&self) -> ServerMsg {
        let names = self.people.values().map(|g| g.name.clone());
        ServerMsg::HubPeople(names.take(NAMES).collect())
    }
}

/// Чат сервера.
#[derive(Default)]
pub struct Lounge(Mutex<Hall>, ByAddr);

/// Место в чате: ушёл — остальным новый список.
struct Seat<'a> {
    lounge: &'a Lounge,
    id: PlayerId,
    _of: crate::addrs::Seat,
}

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        let mut h = self.lounge.hall();
        if h.people.remove(&self.id).is_some() {
            h.tell_names(None);
        }
    }
}

impl Lounge {
    /// Чат сервера с историей из папки `dir`.
    pub fn open(dir: &Path) -> Self {
        let file = dir.join(FILE);
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let book = Book(from_text(&text));
        // Строки переживают перезапуск, а клиент узнаёт свои по номеру: номера продолжаются, а не начинаются заново.
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let last = book.0.iter().filter_map(|l| l.from).max().unwrap_or(0);
        let hall = Hall {
            next: last.max(now.map_or(0, |d| d.as_secs() as PlayerId)),
            book,
            file: Some(file),
            ..Hall::default()
        };
        Self(Mutex::new(hall), ByAddr::default())
    }

    fn hall(&self) -> MutexGuard<'_, Hall> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Впустить игрока `name` с адреса `ip`. Его же прежнее место, если оно замолчало (связь пропала без разрыва),
    /// уходит; имя уже занято или на вид такое же — с номером.
    fn enter(
        &self,
        ip: IpAddr,
        name: &str,
    ) -> Result<(Seat<'_>, mpsc::Receiver<Frame>), &'static str> {
        let from = crate::addrs::key(ip);
        let mut h = self.hall();
        h.people.retain(|_, g| {
            g.from != from || g.asked != name || g.heard.elapsed() < QUIET || g.name != name
        });
        if h.people.len() >= PEOPLE {
            return Err("в чате сервера слишком много игроков");
        }
        let of = (self.1.take(ip, OF_ADDR)).ok_or("с вашего адреса в чате уже много игроков")?;
        h.next = h.next.wrapping_add(1);
        let id = h.next;
        let look = crate::transport::look;
        let mut shown = name.to_string();
        let mut k = 2;
        while h.people.values().any(|g| look(&g.name) == look(&shown)) {
            shown = format!("{name} {k}");
            k += 1;
        }
        let (tx, rx) = mpsc::channel(QUEUE);
        let you = ServerMsg::HubYou {
            id,
            name: shown.clone(),
        };
        let guest = Guest {
            name: shown,
            tx,
            from,
            asked: name.to_string(),
            heard: Instant::now(),
        };
        h.people.insert(id, guest);
        let first = [Some(you), h.book.log(), Some(h.names())];
        for buf in first.iter().flatten().filter_map(|m| encode(m).ok()) {
            let _ = h.people[&id].tx.try_send(Arc::new(buf));
        }
        // Вошедшему список уже ушёл, прочим — в свой черёд.
        h.tell_names(Some(id));
        drop(h);
        let seat = Seat {
            lounge: self,
            id,
            _of: of,
        };
        Ok((seat, rx))
    }

    /// Придержанному списку участников пора.
    fn flush_names(&self) {
        let mut h = self.hall();
        if h.names_new {
            h.tell_names(None);
        }
    }

    fn heard(&self, id: PlayerId) {
        if let Some(g) = self.hall().people.get_mut(&id) {
            g.heard = Instant::now();
        }
    }

    fn say(&self, id: PlayerId, text: &str) {
        let mut h = self.hall();
        let Some(name) = h.people.get(&id).map(|g| g.name.clone()) else {
            return;
        };
        if let Some(line) = h.book.say(id, &name, text) {
            info!("чат сервера: {name}: {}", line.text);
            // Строк мало и темп их ограничен ([`Pace`]) — файл пишется целиком.
            if let Some(f) = &h.file {
                let part = f.with_extension("part");
                let text = to_text(&h.book.0);
                if let Err(e) = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, f))
                {
                    warn!("чат сервера: {}: {e}", f.display());
                }
            }
            h.send_all(&ServerMsg::Chat(line));
        }
    }

    fn answer(&self, id: PlayerId, msg: &ServerMsg) {
        let h = self.hall();
        if let (Some(g), Ok(buf)) = (h.people.get(&id), encode(msg)) {
            let _ = g.tx.try_send(Arc::new(buf));
        }
    }

    /// Вести подключение `sock` игрока `name`, пока он в чате.
    pub async fn serve(
        &self,
        sock: &mut TcpStream,
        addr: SocketAddr,
        name: &str,
    ) -> Result<(), String> {
        let name = name.trim();
        let (seat, mut rx) = self.enter(addr.ip(), name)?;
        info!("чат сервера: вошёл «{name}» ({addr})");
        let (mut rd, mut wr) = sock.split();
        let write = async {
            let mut news = crate::announce::Feed::new();
            news.greet();
            loop {
                let buf = tokio::select! {
                    biased;
                    b = rx.recv() => match b {
                        Some(b) => b,
                        None => break,
                    },
                    b = news.next() => b,
                };
                if !matches!(timeout(WRITE, wr.write_all(&buf)).await, Ok(Ok(()))) {
                    break;
                }
            }
        };
        let read = async {
            let mut pace = Pace::default();
            while let Ok(Ok(m)) = timeout(crate::transport::SILENT, read_client(&mut rd)).await {
                self.heard(seat.id);
                match m {
                    ClientMsg::Chat { text, .. } => {
                        if pace.take(Instant::now()) {
                            self.say(seat.id, &text);
                        }
                    }
                    ClientMsg::Ping { t, .. } => {
                        self.answer(seat.id, &ServerMsg::Pong { t, rows: vec![] });
                    }
                    _ => break,
                }
            }
        };
        let names = async {
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                self.flush_names();
            }
        };
        tokio::select! {
            () = write => {}
            () = read => {}
            () = names => {}
        }
        info!("чат сервера: вышел «{name}» ({addr})");
        Ok(())
    }
}
