use mv_proto::ServerMsg;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;
use tracing::info;

pub const FILE: &str = "announce.txt";
const LOOK: Duration = Duration::from_secs(2);
/// Столько объявление держится после срока, секунд: версию меняет человек, а партии ещё идут.
const AFTER: u64 = 900;
/// Предел текста, знаков: четыре строки плашки клиента.
pub const TEXT_MAX: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct News {
    /// Время записи, мс: клиент узнаёт по нему то же объявление после входа в другую комнату.
    id: u64,
    /// Срок, секунды Unix.
    until: Option<u64>,
    text: String,
}

type Now = Option<Arc<News>>;
static NOW: LazyLock<watch::Sender<Now>> = LazyLock::new(|| watch::Sender::new(None));

fn unix() -> Duration {
    (SystemTime::now().duration_since(UNIX_EPOCH)).unwrap_or_default()
}

impl News {
    fn new(text: &str, minutes: Option<u64>) -> Result<Self, String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let text = words.join(" ");
        if text.is_empty() {
            return Err("пустое объявление".into());
        }
        if text.chars().count() > TEXT_MAX {
            return Err(format!("объявление длиннее {TEXT_MAX} знаков"));
        }
        if text.contains(['<', '>', '{', '}']) {
            return Err("в объявлении нельзя знаки < > { }".into());
        }
        let now = unix();
        Ok(Self {
            id: now.as_millis() as u64,
            until: minutes.map(|m| now.as_secs() + m * 60),
            text,
        })
    }

    fn parse(file: &str) -> Option<Self> {
        let (head, text) = file.split_once('\n')?;
        let (id, until) = head.trim().split_once(' ')?;
        let text = text.trim();
        (!text.is_empty()).then_some(Self {
            id: id.parse().ok()?,
            until: match until {
                "-" => None,
                u => Some(u.parse().ok()?),
            },
            text: text.chars().take(TEXT_MAX).collect(),
        })
    }

    fn file(&self) -> String {
        let until = self.until.map_or("-".into(), |u| u.to_string());
        format!("{} {until}\n{}\n", self.id, self.text)
    }

    /// Показывать ли в `now` серверу, запущенному в `started`.
    fn live(&self, now: u64, started: u64) -> bool {
        self.until.is_none_or(|u| u > started && now < u + AFTER)
    }
}

/// Записать объявление для сервера с папкой сохранений `dir`; ответ — строка для консоли.
pub fn write(dir: &Path, text: &str, minutes: Option<u64>) -> Result<String, String> {
    let n = News::new(text, minutes)?;
    let file = dir.join(FILE);
    let part = dir.join("announce.part");
    let done = std::fs::write(&part, n.file()).and_then(|()| std::fs::rename(&part, &file));
    done.map_err(|e| format!("{}: {e}", file.display()))?;
    let when = minutes.map_or("без срока".into(), |m| format!("срок {m} мин"));
    Ok(format!("объявление ({when}): {}", n.text))
}

/// Снять объявление.
pub fn clear(dir: &Path) -> Result<String, String> {
    let file = dir.join(FILE);
    match std::fs::remove_file(&file) {
        Ok(()) => Ok("объявление снято".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("объявления не было".into()),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// Следить за объявлением в `dir`, пока сервер работает.
pub async fn follow(dir: PathBuf) {
    let started = unix().as_secs();
    let file = dir.join(FILE);
    loop {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let new = News::parse(&text).filter(|n| n.live(unix().as_secs(), started));
        let changed = NOW.send_if_modified(|cur| {
            let other = cur.as_deref() != new.as_ref();
            if other {
                *cur = new.clone().map(Arc::new);
            }
            other
        });
        if changed {
            match &new {
                Some(n) => info!("объявление игрокам: {}", n.text),
                None => info!("объявление игрокам снято"),
            }
        }
        tokio::time::sleep(LOOK).await;
    }
}

/// Объявление для одного подключения.
pub(crate) struct Feed(watch::Receiver<Now>);

impl Feed {
    pub(crate) fn new() -> Self {
        Self(NOW.subscribe())
    }

    /// Подключение впущено: действующее объявление ему ещё не говорили.
    pub(crate) fn greet(&mut self) {
        if self.0.borrow().is_some() {
            self.0.mark_changed();
        }
    }

    /// Дождаться перемены и вернуть её кадр.
    pub(crate) async fn next(&mut self) -> Arc<Vec<u8>> {
        loop {
            if self.0.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
            if let Ok(buf) = mv_proto::encode(&message(self.0.borrow_and_update().as_deref())) {
                return Arc::new(buf);
            }
        }
    }
}

fn message(n: Option<&News>) -> ServerMsg {
    let now = unix().as_secs();
    ServerMsg::Announce {
        id: n.map_or(0, |n| n.id),
        text: n.map_or(String::new(), |n| n.text.clone()),
        left: (n.and_then(|n| n.until)).map(|u| u.saturating_sub(now) as u32),
    }
}
