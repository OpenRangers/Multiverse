//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Кусок файла в строке; файл после упаковки не больше 16 МБ, источник читается не дальше 64 МБ с конца.
pub const CHUNK: usize = 30_000;
const FILE_MAX: u64 = 16 << 20;
const SRC_MAX: u64 = 64 << 20;
/// Очередь на диске: не больше 256 МБ и 7 дней; папка без файлов уходит через 6 часов, без билета — через час.
const Q_MAX: u64 = 256 << 20;
const Q_DAYS: u64 = 7;
const Q_EMPTY_H: u64 = 6;
/// Сколько ждать ответа сервера: на `LOGLAN` и `LOGPUT` — 30 с, после `LOGEND` — 60 с.
const WAIT: Duration = Duration::from_secs(30);
const WAIT_END: Duration = Duration::from_secs(60);

/// id боя сервера (`BattleLogs.IdOk`): `ГГГГММДД-ччммсс-<комната>[-n]`, цифры и дефисы.
pub fn id_ok(id: &str) -> bool {
    let b = id.as_bytes();
    b.len() >= 17
        && b.len() <= 29
        && b[..8].iter().all(u8::is_ascii_digit)
        && b[8] == b'-'
        && b[9..15].iter().all(u8::is_ascii_digit)
        && b[15] == b'-'
        && b[16..].iter().all(|c| c.is_ascii_digit() || *c == b'-')
        && !id.ends_with('-')
}

/// id LAN-боя (`BattleLogs.LanIdOk`): день и время хозяина, `-lan-`, 8 hex.
pub fn lan_id_ok(id: &str) -> bool {
    let b = id.as_bytes();
    b.len() == 28
        && b[..8].iter().all(u8::is_ascii_digit)
        && b[8] == b'-'
        && b[9..15].iter().all(u8::is_ascii_digit)
        && &id[15..20] == "-lan-"
        && hex_ok(&id[20..], 8)
}

fn hex_ok(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// Случайные `16·n` hex (токен места — 32, `playerid` — 16).
pub fn new_hex(n: usize) -> String {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static K: AtomicU64 = AtomicU64::new(0);
    let mut out = String::new();
    for _ in 0..n {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(K.fetch_add(1, Ordering::Relaxed));
        h.write_u128(
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// Местное время `ГГГГ ММ ДД чч мм сс` по часовому поясу Windows.
#[cfg(windows)]
fn local(t: SystemTime) -> [u16; 6] {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let secs = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let v = (secs + 11_644_473_600) * 10_000_000;
    let ft = FILETIME {
        dwLowDateTime: v as u32,
        dwHighDateTime: (v >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut loc = SYSTEMTIME::default();
    // SAFETY: указатели — на локальные структуры этой функции, живые на время вызовов.
    let ok = unsafe {
        FileTimeToSystemTime(&ft, &mut utc).is_ok()
            && SystemTimeToTzSpecificLocalTime(None, &utc, &mut loc).is_ok()
    };
    let s = if ok { loc } else { utc };
    [s.wYear, s.wMonth, s.wDay, s.wHour, s.wMinute, s.wSecond]
}

#[cfg(not(windows))]
fn local(_t: SystemTime) -> [u16; 6] {
    [1970, 1, 1, 0, 0, 0]
}

/// `ГГГГ-ММ-ДД чч:мм:сс`.
fn when(t: SystemTime) -> String {
    let l = local(t);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        l[0], l[1], l[2], l[3], l[4], l[5]
    )
}

/// Имя LAN-боя (`NewLanLogId`).
pub fn new_lan_id(t: SystemTime) -> String {
    let l = local(t);
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}-lan-{}",
        l[0],
        l[1],
        l[2],
        l[3],
        l[4],
        l[5],
        &new_hex(1)[..8]
    )
}

/// Значение ключа запуска (`ArgOf`): элемент после `key`.
fn arg_of(args: &[String], key: &str) -> String {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_default()
}

/// Путь профиля Windows, как его могут нести журналы: UTF-8 и кодовая страница Windows.
fn profile_patterns() -> Vec<Vec<u8>> {
    let p = std::env::var("USERPROFILE").unwrap_or_default();
    if p.len() < 4 {
        return vec![];
    }
    let mut v = vec![p.as_bytes().to_vec()];
    if let Some(a) = ansi(&p)
        && a != v[0]
    {
        v.push(a);
    }
    v
}

#[cfg(windows)]
fn ansi(s: &str) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::Globalization::{CP_ACP, WideCharToMultiByte};
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut buf = vec![0u8; w.len() * 4 + 4];
    let mut lossy = BOOL(0);
    // SAFETY: буферы — локальные векторы этой функции, длины переданы срезами.
    let n = unsafe {
        WideCharToMultiByte(
            CP_ACP,
            0,
            &w,
            Some(&mut buf),
            windows::core::PCSTR::null(),
            Some(&mut lossy),
        )
    };
    (n > 0 && !lossy.as_bool()).then(|| buf[..n as usize].to_vec())
}

#[cfg(not(windows))]
fn ansi(_s: &str) -> Option<Vec<u8>> {
    None
}

/// Каждое вхождение образца (латиница — без учёта регистра) — `%USERPROFILE%` (`ScrubProfile`).
pub fn scrub(data: &[u8], pats: &[Vec<u8>]) -> Vec<u8> {
    if pats.is_empty() {
        return data.to_vec();
    }
    let mut o = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        let hit = pats.iter().find(|p| {
            !p.is_empty()
                && i + p.len() <= data.len()
                && data[i..i + p.len()].eq_ignore_ascii_case(p)
        });
        if let Some(p) = hit {
            o.extend_from_slice(b"%USERPROFILE%");
            i += p.len();
        } else {
            o.push(data[i]);
            i += 1;
        }
    }
    o
}

/// Байты `[from, to)` файла, который другой процесс может держать открытым.
fn read_range(path: &Path, from: u64, to: u64) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    let to = to.min(f.metadata().ok()?.len());
    if from >= to {
        return Some(vec![]);
    }
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut b = Vec::with_capacity((to - from) as usize);
    f.take(to - from).read_to_end(&mut b).ok()?;
    Some(b)
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).ok()?.modified().ok()
}

/// Файлы маски `pre*suf` в папке, записанные с начала запуска (минус 2 с), по имени.
fn own_files(dir: &Path, pre: &str, suf: &str, since: SystemTime) -> Vec<PathBuf> {
    let from = since - Duration::from_secs(2);
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            n.starts_with(pre) && n.ends_with(suf) && mtime(p).is_some_and(|t| t >= from)
        })
        .collect();
    v.sort_by_key(|p| p.to_string_lossy().to_ascii_lowercase());
    v
}

/// Снимок до запуска: размер и время изменения каждого возможного источника.
/// Если каталог не удалось прочитать, файлы запуска безопаснее не отправлять.
type Sources = BTreeMap<PathBuf, (u64, SystemTime)>;

fn sources(root: &Path, out: &Path, args: &[String]) -> std::io::Result<Sources> {
    let mut files = Sources::new();
    let mut remember = |path: PathBuf| -> std::io::Result<()> {
        match std::fs::metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
            Ok(m) => {
                files.insert(path, (m.len(), m.modified()?));
            }
        }
        Ok(())
    };
    match std::fs::read_dir(out) {
        Ok(rd) => {
            for item in rd {
                remember(item?.path())?;
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let side = arg_of(args, "-side");
    remember(root.join(format!("fightslab_hash_side{side}.log")))?;
    remember(root.join("fightslab_hash_spectator.log"))?;
    let rec = arg_of(args, "-record");
    if !rec.is_empty() {
        remember(root.join(rec))?;
    }
    Ok(files)
}

/// Бой, журналы которого ждёт сервер: id, наш токен, куда кладётся.
#[derive(Clone, Debug)]
struct Battle {
    id: String,
    token: String,
    server: String,
    dir: PathBuf,
    since: SystemTime,
    parts: u32,
    before: Option<Sources>,
    args: Vec<String>,
    at: SystemTime,
    lan: bool,
}

enum Wait {
    Idle,
    Lan,
    Put(PathBuf, Vec<u8>),
    End(PathBuf),
}

/// Папка очереди, которую сейчас шлём: билет, замок (`sending.lock`, общий с лаунчером того же комплекта), чего ждём.
struct Sending {
    dir: PathBuf,
    ticket: BTreeMap<String, String>,
    _lock: File,
    wait: Wait,
    since: Instant,
    /// Файлов `.gz` в папке при начале и сколько из них сервер уже принял (полоса хода на главной).
    files: u32,
    done: u32,
}

/// Журналы боёв соединения.
#[derive(Default)]
pub struct Logs {
    /// Игрок отправляет журналы (`sendlogs=1`, по умолчанию).
    pub on: bool,
    /// Корень комплекта (очередь, журнал хэшей) и папка боёв движка (`-outdir`).
    pub root: PathBuf,
    pub out: PathBuf,
    pub player_id: String,
    /// `playerid` только что сделан — экрану сохранить его в настройках.
    pub pid_new: bool,
    pub name: String,
    /// Карточке: клиент и штампы.
    pub client: String,
    pub stamps: String,
    pats: Vec<Vec<u8>>,
    battle: Option<Battle>,
    run: Option<Battle>,
    armed: bool,
    server: String,
    lan_ok: bool,
    send: Option<Sending>,
    tried: BTreeSet<PathBuf>,
    idle: bool,
    trimmed: bool,
    /// Строки для журнала клиента (что упаковано и отправлено).
    pub notes: Vec<String>,
}

impl Logs {
    pub fn new(on: bool, root: &Path, out: &Path, player_id: &str) -> Self {
        let logs = Self {
            on,
            root: root.to_path_buf(),
            out: out.to_path_buf(),
            player_id: player_id.to_string(),
            client: format!("Multiverse {}", env!("CARGO_PKG_VERSION")),
            pats: profile_patterns(),
            ..Self::default()
        };
        if on && !root.as_os_str().is_empty() {
            logs.trim();
        }
        logs
    }

    fn queue(&self) -> PathBuf {
        self.root.join("FightsLab").join("out").join("logq")
    }

    fn pid(&mut self) {
        if self.player_id.is_empty() {
            self.player_id = new_hex(1);
            self.pid_new = true;
        }
    }

    /// `OK` сервера: его ключ (`адрес:порт`), берёт ли он LAN-бои (`logs=lan`); ждущее этому серверу — слать.
    pub fn connected(&mut self, server: &str, ok: &[&str]) {
        self.server = server.to_string();
        self.lan_ok = ok.iter().skip(3).any(|f| *f == "logs=lan");
        self.send = None;
        self.trimmed = false;
        self.kick();
    }

    /// Новое дело для отправки (бой упакован, снимок сохранён, соединение): начать заново.
    fn kick(&mut self) {
        self.idle = false;
        self.tried.clear();
    }

    /// `LOGS|id|токен` сервера: папка боя и билет в ней (`LogsTicket`).
    pub fn ticket(&mut self, id: &str, token: &str) {
        if !self.on || !id_ok(id) || !hex_ok(token, 32) {
            return;
        }
        if let Some(b) = self.battle.as_mut()
            && b.id == id
            && b.server == self.server
        {
            b.token = token.to_string();
            self.armed = true;
            return;
        }
        self.pid();
        let b = Battle {
            id: id.to_string(),
            token: token.to_string(),
            server: self.server.clone(),
            dir: self.queue().join(format!("{id}.{}", &token[..8])),
            since: SystemTime::now(),
            parts: 0,
            before: None,
            args: vec![],
            at: SystemTime::now(),
            lan: false,
        };
        if std::fs::create_dir_all(&b.dir).is_err() || !self.write_ticket(&b) {
            return;
        }
        self.notes.push(format!("журналы: сервер хранит бой {id}"));
        self.battle = Some(b);
        self.armed = true;
    }

    /// LAN-бой: id хозяина (свой или `LOGS|id` от хозяина), токен — свой (`LogsTicketLan`).
    pub fn ticket_lan(&mut self, id: &str) {
        if !self.on || !lan_id_ok(id) {
            return;
        }
        if self.battle.as_ref().is_some_and(|b| b.id == id) {
            self.armed = true;
            return;
        }
        self.pid();
        let token = new_hex(2);
        let b = Battle {
            id: id.to_string(),
            dir: self.queue().join(format!("{id}.{}", &token[..8])),
            token,
            server: "lan".into(),
            since: SystemTime::now(),
            parts: 0,
            before: None,
            args: vec![],
            at: SystemTime::now(),
            lan: true,
        };
        if std::fs::create_dir_all(&b.dir).is_err() {
            return;
        }
        self.notes.push(format!("журналы: LAN-бой {id}"));
        self.battle = Some(b);
        self.armed = true;
    }

    /// Старт хозяина LAN: имя боя всем местам перед `START` (`LogsLanStart`).
    pub fn lan_start(&mut self) -> Option<String> {
        if !self.on {
            return None;
        }
        let id = new_lan_id(SystemTime::now());
        self.ticket_lan(&id);
        Some(format!("LOGS|{id}"))
    }

    /// Билет: какому серверу и месту файлы папки; у LAN-боя — и что сказать серверу (`WriteTicket`).
    fn write_ticket(&self, b: &Battle) -> bool {
        let mut t = format!(
            "server={}\r\nid={}\r\ntoken={}\r\n",
            b.server, b.id, b.token
        );
        if b.lan {
            let spect = b.args.iter().any(|a| a == "-spectate");
            let side = if spect {
                "0".into()
            } else {
                arg_of(&b.args, "-side")
            };
            let name: String = self
                .name
                .chars()
                .filter(|c| !"\r\n|".contains(*c))
                .collect();
            t += &format!(
                "lan=1\r\nside={side}\r\nname={name}\r\nmap={}\r\n",
                arg_of(&b.args, "-map")
            );
        }
        std::fs::write(b.dir.join("ticket.txt"), t).is_ok()
    }

    /// До создания процесса: он может записать журнал ещё до возврата из launch_with.
    pub fn before_launch(&mut self, args: &[String]) {
        if self.armed
            && let Some(b) = &mut self.battle
        {
            let out = arg_of(args, "-outdir");
            let dir = if out.is_empty() {
                self.out.as_path()
            } else {
                Path::new(&out)
            };
            b.before = sources(&self.root, dir, args).ok();
        }
    }

    /// Движок запущен с ключами `args` (`LogsLaunched`): бой сервера — `-join`, LAN — `-join` или `-host`.
    pub fn launched(&mut self, args: &[String], server_mode: bool) {
        let Some(b) = self.battle.as_ref() else {
            return;
        };
        let join = args.iter().any(|a| a == "-join");
        let host = args.iter().any(|a| a == "-host");
        if !self.armed
            || (b.lan && (server_mode || !(join || host)))
            || (!b.lan && (!server_mode || !join))
        {
            return;
        }
        self.armed = false;
        let mut r = b.clone();
        r.args = args.to_vec();
        // Копия для архива диагностики. Жетон возврата в бой остаётся только у клиента.
        for (i, pair) in args.windows(2).enumerate() {
            if pair[0].eq_ignore_ascii_case("-seattoken") {
                r.args[i + 1] = "<скрыто>".into();
            }
        }
        r.at = SystemTime::now();
        if r.lan {
            self.write_ticket(&r);
        }
        self.run = Some(r);
    }

    fn out_of(&self, b: &Battle) -> PathBuf {
        let o = arg_of(&b.args, "-outdir");
        if o.is_empty() {
            self.out.clone()
        } else {
            PathBuf::from(o)
        }
    }

    /// Движок боя закрылся с кодом `code` — упаковать, что он оставил (`LogsPump`, `LogsPackRun`).
    pub fn engine_done(&mut self, code: Option<i32>) {
        let Some(mut b) = self.run.take() else {
            return;
        };
        b.parts += 1;
        let n = b.parts;
        if let Some(c) = self.battle.as_mut().filter(|c| c.id == b.id) {
            c.parts = b.parts;
        }
        let out = self.out_of(&b);
        let spect = b.args.iter().any(|a| a == "-spectate");
        let side = arg_of(&b.args, "-side");
        let rec = arg_of(&b.args, "-record");
        let at = Some(b.at);
        let mut files = 0;
        for (kind, src) in [
            ("events", out.join("events.log")),
            ("boot", out.join("fightslab_boot.log")),
            ("ui", out.join("ui.log")),
            ("script", out.join("script.log")),
        ] {
            files += self.put(&b, &format!("{kind}_{n}.log"), &src, at);
        }
        let hash = if spect {
            "fightslab_hash_spectator.log".to_string()
        } else {
            format!("fightslab_hash_side{side}.log")
        };
        files += self.put(&b, &format!("hash_{n}.log"), &self.root.join(hash), at);
        if !rec.is_empty() {
            files += self.put(&b, &format!("replay_{n}.txt"), &self.root.join(&rec), at);
        }
        for f in own_files(&out, "desync_", ".txt", b.at) {
            let name = f
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            let Some(rest) = name.strip_prefix("desync_") else {
                continue;
            };
            let tick: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if !tick.is_empty() && rest[tick.len()..].starts_with(&format!("_side{side}_slot")) {
                files += self.put(&b, &format!("desync_{tick}.txt"), &f, at);
            }
        }
        // Один минидамп запуска — последний.
        let dump = own_files(&out, &format!("crash_side{side}_slot"), ".dmp", b.at)
            .into_iter()
            .max_by_key(|p| mtime(p));
        if let Some(d) = dump {
            files += self.put(&b, &format!("crash_{n}.dmp"), &d, at);
        }
        let ini = out.join("matrixnet.ini");
        if n == 1 && ini.is_file() {
            files += self.put(&b, "settings_1.ini", &ini, None);
        }
        let quoted: Vec<String> = b
            .args
            .iter()
            .map(|a| {
                if a.contains(' ') {
                    format!("\"{a}\"")
                } else {
                    a.clone()
                }
            })
            .collect();
        let meta = format!(
            "player_id={}\r\nname={}\r\nlauncher={}\r\nexe={}\r\nserver={} battle={}\r\nside={}{} part={n}\r\n\
             started={} ended={} exit={}\r\nargs={}\r\nos=Windows {}\r\n",
            self.player_id,
            self.name,
            self.client,
            self.stamps,
            b.server,
            b.id,
            side,
            if spect { " spectator" } else { "" },
            when(b.at),
            when(SystemTime::now()),
            code.unwrap_or(-1),
            quoted.join(" "),
            std::env::consts::ARCH,
        );
        if self.pack(&b, &format!("meta_{n}.txt"), meta.as_bytes(), true) {
            files += 1;
        }
        self.notes.push(format!(
            "журналы: бой {}, часть {n}: упаковано файлов {files} (выход {})",
            b.id,
            code.unwrap_or(-1)
        ));
        self.trim();
        self.kick();
    }

    /// Источник, если этот запуск его писал: 1 — упакован.
    fn put(&self, b: &Battle, name: &str, src: &Path, since: Option<SystemTime>) -> usize {
        let Ok(m) = std::fs::metadata(src) else {
            return 0;
        };
        if m.len() == 0
            || since.is_some_and(|s| {
                let (Some(before), Ok(modified)) = (&b.before, m.modified()) else {
                    return true;
                };
                modified < s - Duration::from_secs(2)
                    || before.get(src) == Some(&(m.len(), modified))
            })
        {
            return 0;
        }
        let Some(d) = read_range(src, m.len().saturating_sub(SRC_MAX), m.len()) else {
            return 0;
        };
        usize::from(self.pack(b, name, &d, !name.ends_with(".dmp")))
    }

    /// `<имя>.gz` в папку боя: сначала рядом, потом переименование — отправка не берёт недописанного (`LogsPack`).
    fn pack(&self, b: &Battle, name: &str, data: &[u8], text: bool) -> bool {
        let data = if text {
            scrub(data, &self.pats)
        } else {
            data.to_vec()
        };
        let dst = b.dir.join(format!("{name}.gz"));
        let tmp = b.dir.join(format!("{name}.gz.tmp"));
        if std::fs::create_dir_all(&b.dir).is_err() {
            return false;
        }
        if !b.lan && !b.dir.join("ticket.txt").exists() {
            self.write_ticket(b);
        }
        let ok = File::create(&tmp).is_ok_and(|f| {
            let mut z = flate2::write::GzEncoder::new(f, flate2::Compression::default());
            z.write_all(&data).is_ok() && z.finish().is_ok()
        });
        if !ok || std::fs::metadata(&tmp).map_or(true, |m| m.len() > FILE_MAX) {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        let _ = std::fs::remove_file(&dst);
        std::fs::rename(&tmp, &dst).is_ok()
    }

    /// `LOGWANT|id|тик`: свой снимок спорного тика сейчас — кольцо движка держит его 32 с боя (`LogsWant`).
    pub fn want(&mut self, id: &str, tick: &str) {
        let b = match (&self.run, &self.battle) {
            (Some(r), _) if r.id == id => r.clone(),
            (_, Some(b)) if b.id == id => b.clone(),
            _ => return,
        };
        if tick.is_empty() || tick.len() > 9 || !tick.bytes().all(|c| c.is_ascii_digit()) {
            return;
        }
        let side = arg_of(&b.args, "-side");
        let got = own_files(
            &self.out_of(&b),
            &format!("desync_snap_{tick}_side{side}_slot"),
            ".tmp",
            b.since,
        );
        let ok = got
            .first()
            .is_some_and(|f| self.put(&b, &format!("snap_{tick}.txt"), f, Some(b.since)) > 0);
        self.notes.push(format!(
            "журналы: снимок тика {tick} {}",
            if ok {
                "сохранён для сервера"
            } else {
                "не найден"
            }
        ));
        if ok {
            self.kick();
        }
    }

    /// Игрок выключил отправку: ждущее уходит тоже (`LogsSettingsSaved`).
    /// Журналы выключены в настройках игры: очередь комплекта игрока — сохранённая папка
    /// экрана боёв, иначе первый найденный комплект — стирается.
    pub fn turn_off_saved_kit() {
        if cfg!(test) {
            return;
        }
        let saved = super::kit::Settings::load().kit;
        let saved = (!saved.is_empty()).then(|| PathBuf::from(saved));
        let game = crate::screens::settings::game_dir();
        if let Some(root) = super::kit::candidates(saved.as_deref(), game.as_deref())
            .into_iter()
            .next()
        {
            Self::turn_off(&root);
        }
    }

    pub fn turn_off(root: &Path) {
        let q = root.join("FightsLab").join("out").join("logq");
        if q.is_dir() {
            let _ = std::fs::remove_dir_all(q);
        }
    }

    /// Очередь не растёт: бои других серверов ждут 7 дней, вся — до 256 МБ (`LogsTrim`).
    fn trim(&self) {
        self.trim_to(Q_MAX);
    }

    fn trim_to(&self, limit: u64) {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(self.queue())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        let mine = |d: &Path| {
            self.send.as_ref().is_some_and(|s| s.dir == d)
                || [&self.battle, &self.run]
                    .iter()
                    .any(|b| b.as_ref().is_some_and(|b| b.dir == d))
        };
        // Сначала учесть объём защищённых папок, затем оставлять самые свежие.
        dirs.sort_by_key(|p| std::cmp::Reverse((mine(p), p.file_name().map(|n| n.to_owned()))));
        let now = SystemTime::now();
        let mut total = 0;
        for d in dirs {
            let (mut size, mut gz) = (0u64, 0);
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                size += e.metadata().map_or(0, |m| m.len());
                gz += usize::from(e.path().extension().is_some_and(|x| x == "gz"));
            }
            let tf = d.join("ticket.txt");
            let ticket = tf.is_file();
            let age = mtime(if ticket { &tf } else { &d })
                .and_then(|t| now.duration_since(t).ok())
                .map_or(0, |a| a.as_secs() / 3600);
            // Проверяем замок до удаления: на Windows сам открытый файл блокирует удаление папки.
            let remove = !mine(&d)
                && (age > Q_DAYS * 24
                    || total + size > limit
                    || (!ticket && age >= 1)
                    || (gz == 0 && age > Q_EMPTY_H))
                && lock(&d).is_some();
            if remove && std::fs::remove_dir_all(&d).is_ok() {
                continue;
            }
            total += size;
        }
    }

    /// Следующая папка этого сервера, в которой есть что слать, под нашим замком (`LogsNextDir`).
    fn next_dir(&mut self, now: Instant) -> Option<Sending> {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(self.queue())
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
        for d in dirs {
            if self.tried.contains(&d) {
                continue;
            }
            let Some(t) = read_ticket(&d) else {
                continue;
            };
            if t["server"] != self.server && !(t["server"] == "lan" && self.lan_ok) {
                continue;
            }
            if first_gz(&d).is_none() {
                continue;
            }
            let Some(l) = lock(&d) else {
                continue;
            };
            self.tried.insert(d.clone());
            let files = gz_count(&d);
            return Some(Sending {
                dir: d,
                ticket: t,
                _lock: l,
                wait: Wait::Idle,
                since: now,
                files,
                done: 0,
            });
        }
        None
    }

    /// Такт отправки (`LogsSend`): строки серверу. Пока идёт бой (`game`), новый файл не начинается.
    pub fn pump(&mut self, now: Instant, game: bool) -> Vec<String> {
        let mut out = vec![];
        if !self.on || self.server.is_empty() || self.idle {
            return out;
        }
        loop {
            let Some(s) = self.send.as_mut() else {
                if game {
                    return out;
                }
                if !self.trimmed {
                    self.trim();
                    self.trimmed = true;
                }
                let Some(mut s) = self.next_dir(now) else {
                    self.idle = true;
                    return out;
                };
                if s.ticket.contains_key("lan") {
                    let f = |k: &str| s.ticket.get(k).cloned();
                    let (Some(side), Some(name), Some(map)) = (f("side"), f("name"), f("map"))
                    else {
                        let d = s.dir.clone();
                        drop(s);
                        let _ = std::fs::remove_dir_all(d);
                        continue;
                    };
                    out.push(format!(
                        "LOGLAN|{}|{}|{side}|{name}|{map}",
                        s.ticket["id"], s.ticket["token"]
                    ));
                    s.wait = Wait::Lan;
                    s.since = now;
                }
                self.send = Some(s);
                continue;
            };
            match &s.wait {
                Wait::Idle => {
                    let Some(gz) = first_gz(&s.dir) else {
                        self.send = None;
                        continue;
                    };
                    if game {
                        return out;
                    }
                    let Ok(d) = std::fs::read(&gz) else {
                        self.send = None;
                        self.idle = true;
                        return out;
                    };
                    let name = gz
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_string();
                    out.push(format!(
                        "LOGPUT|{}|{}|{name}|{}|{}|{}",
                        s.ticket["id"],
                        s.ticket["token"],
                        d.len(),
                        super::mapfile::sha256_hex(&d),
                        d.len().div_ceil(CHUNK)
                    ));
                    s.wait = Wait::Put(gz, d);
                    s.since = now;
                    return out;
                }
                w => {
                    let lim = if matches!(w, Wait::End(_)) {
                        WAIT_END
                    } else {
                        WAIT
                    };
                    if now.duration_since(s.since) > lim {
                        self.notes
                            .push("журналы: сервер не ответил, отправка отложена".into());
                        self.send = None;
                        self.idle = true;
                    }
                    return out;
                }
            }
        }
    }

    /// Ход отправки папки: файлов принято и всего; ничего не уходит — `None`.
    pub fn progress(&self) -> Option<(u32, u32)> {
        self.send
            .as_ref()
            .filter(|s| s.files > 0 && !matches!(s.wait, Wait::Lan))
            .map(|s| (s.done.min(s.files), s.files))
    }

    /// Ответ сервера (`LOGGO`, `LOGOK`, `LOGNO`, `LOGLAN*`): строки кусков после `LOGGO`.
    pub fn reply(&mut self, t: &[&str], now: Instant) -> Vec<String> {
        let mut out = vec![];
        let at = |i: usize| t.get(i).copied().unwrap_or("");
        let Some(s) = self.send.as_mut() else {
            return out;
        };
        let file = |p: &Path| {
            p.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string()
        };
        match (t[0], &mut s.wait) {
            ("LOGLANOK", Wait::Lan) if at(1) == s.ticket["id"] => s.wait = Wait::Idle,
            ("LOGLANNO", Wait::Lan) if at(1) == s.ticket["id"] => {
                self.notes.push(format!(
                    "журналы: сервер не взял LAN-бой {}: {}",
                    at(1),
                    at(2)
                ));
                let d = s.dir.clone();
                self.send = None;
                let _ = std::fs::remove_dir_all(d);
            }
            ("LOGLANLATER", Wait::Lan) if at(1) == s.ticket["id"] => {
                self.notes
                    .push(format!("журналы: LAN-бой {} — не сейчас: {}", at(1), at(2)));
                self.send = None;
                self.idle = true;
            }
            ("LOGGO", Wait::Put(p, d)) if at(1) == file(p) => {
                let name = file(p);
                for (i, c) in d.chunks(CHUNK).enumerate() {
                    out.push(format!(
                        "LOGPART|{name}|{i}|{}",
                        super::mapfile::b64_encode(c)
                    ));
                }
                out.push(format!("LOGEND|{name}"));
                s.wait = Wait::End(p.clone());
                s.since = now;
            }
            ("LOGGO", Wait::End(p)) if at(1) == file(p) => {
                self.send = None;
                self.idle = true;
            }
            ("LOGOK" | "LOGNO", Wait::Put(p, _) | Wait::End(p)) if at(1) == file(p) => {
                if t[0] == "LOGNO" {
                    self.notes
                        .push(format!("журналы: сервер не взял {}: {}", at(1), at(2)));
                }
                let p = p.clone();
                s.done += 1;
                let _ = std::fs::remove_file(&p);
                if p.exists() {
                    // Файл, который не удалить, уходил бы снова и снова.
                    self.send = None;
                    self.idle = true;
                } else {
                    s.wait = Wait::Idle;
                }
            }
            _ => {}
        }
        out
    }
}

fn gz_count(d: &Path) -> u32 {
    std::fs::read_dir(d).map_or(0, |r| {
        r.flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "gz"))
            .count() as u32
    })
}

fn first_gz(d: &Path) -> Option<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(d)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "gz"))
        .collect();
    v.sort();
    v.into_iter().next()
}

fn read_ticket(d: &Path) -> Option<BTreeMap<String, String>> {
    let text = std::fs::read_to_string(d.join("ticket.txt")).ok()?;
    let kv: BTreeMap<String, String> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| !k.is_empty())
        .map(|(k, v)| (k.to_string(), v.trim().to_string()))
        .collect();
    (kv.contains_key("server") && kv.contains_key("id") && kv.contains_key("token")).then_some(kv)
}

/// Замок папки на время отправки: файл без общего доступа, удаляется при закрытии (как у лаунчера).
fn lock(d: &Path) -> Option<File> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.share_mode(0).custom_flags(0x0400_0000);
    }
    o.open(d.join("sending.lock")).ok()
}
