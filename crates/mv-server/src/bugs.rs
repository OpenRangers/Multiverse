use mv_proto::{
    BUG_FILES, BUG_FILES_MAX, BUG_META_MAX, BUG_TEXT_MAX, BugFile, ClientMsg, HUB_CHUNK,
    read_client,
};
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};
use tokio::time::timeout;

/// Наименьший промежуток между отчётами с одного адреса.
pub const GAP: Duration = Duration::from_secs(20);
/// Отчётов с одного адреса за сутки.
pub const PER_DAY: usize = 30;
/// Предел папки отчётов, байт.
pub const DIR_MAX: u64 = 4 << 30;
const DAY: Duration = Duration::from_secs(86_400);

/// Отчёты с адресов за последние сутки.
#[derive(Default)]
pub struct Limits {
    seen: Mutex<BTreeMap<IpAddr, Vec<Instant>>>,
}

impl Limits {
    /// Можно ли принять отчёт с адреса `ip` в миг `now`; да — попытка записана.
    pub fn admit(&self, ip: IpAddr, now: Instant) -> Result<(), String> {
        let mut g = self.seen.lock().map_err(|_| "отчёты: замок".to_string())?;
        g.retain(|_, v| {
            v.retain(|t| now.duration_since(*t) < DAY);
            !v.is_empty()
        });
        let v = g.entry(ip).or_default();
        if v.last().is_some_and(|t| now.duration_since(*t) < GAP) {
            return Err("отчёт только что отправлен — следующий можно через полминуты".into());
        }
        if v.len() >= PER_DAY {
            return Err(
                "с этого адреса сегодня отправлено слишком много отчётов — повтор завтра".into(),
            );
        }
        v.push(now);
        Ok(())
    }
}

/// Опись вложений: имена — из [`BUG_FILES`], без повторов; итог — байт всего.
pub fn check_files(files: &[BugFile]) -> Result<u64, String> {
    let mut total = 0u64;
    for (i, f) in files.iter().enumerate() {
        if !BUG_FILES.contains(&f.name.as_str()) {
            return Err(format!("вложение отчёта «{}» не принимается", f.name));
        }
        if files[..i].iter().any(|g| g.name == f.name) {
            return Err(format!("вложение отчёта «{}» дважды", f.name));
        }
        total = total.saturating_add(f.size);
    }
    if total > BUG_FILES_MAX {
        return Err(format!(
            "вложения отчёта — {} МБ, сервер принимает до {} МБ",
            total >> 20,
            BUG_FILES_MAX >> 20
        ));
    }
    Ok(total)
}

/// Вложения по описи из сокета: кусками [`ClientMsg::BugChunk`] до размера каждого, все — в срок `term`: мест приёма
/// два, и байт раз в минуту закрывал бы его для всех.
pub(crate) async fn read_files(
    sock: &mut (impl tokio::io::AsyncRead + Unpin),
    files: &[BugFile],
    mut term: crate::hub::Term,
) -> Result<Vec<Vec<u8>>, String> {
    let mut out = Vec::with_capacity(files.len());
    let mut got = 0;
    for f in files {
        let mut data = Vec::with_capacity(f.size as usize);
        while (data.len() as u64) < f.size {
            let Some(wait) = term.wait(got) else {
                return Err(format!(
                    "вложение отчёта «{}» не дошло — слишком медленная связь",
                    f.name
                ));
            };
            let chunk = match timeout(wait, read_client(sock)).await {
                Ok(Ok(ClientMsg::BugChunk(c))) => c,
                Ok(Ok(_)) => return Err("ждали кусок вложения отчёта".into()),
                Ok(Err(e)) => return Err(format!("вложение отчёта «{}»: {e}", f.name)),
                Err(_) => return Err(format!("вложение отчёта «{}» не дошло", f.name)),
            };
            if chunk.is_empty()
                || chunk.len() > HUB_CHUNK
                || data.len() as u64 + chunk.len() as u64 > f.size
            {
                return Err(format!("вложение отчёта «{}»: кусок не по описи", f.name));
            }
            got += chunk.len();
            data.extend_from_slice(&chunk);
        }
        out.push(data);
    }
    Ok(out)
}

/// Байт в папке отчётов (два уровня: `bugs/<номер>/<файл>`).
fn dir_size(root: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(root) else {
        return 0;
    };
    rd.flatten()
        .map(|e| match std::fs::read_dir(e.path()) {
            Ok(inner) => inner
                .flatten()
                .filter_map(|f| f.metadata().ok())
                .map(|m| m.len())
                .sum(),
            Err(_) => e.metadata().map(|m| m.len()).unwrap_or(0),
        })
        .sum()
}

pub fn utc_text(t: SystemTime) -> String {
    let secs = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Гражданская дата по числу суток от 1970-01-01 (алгоритм Хиннанта).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// Отчёт целиком — для записи.
pub struct Report<'a> {
    pub addr: SocketAddr,
    pub build: &'a str,
    pub text: &'a str,
    pub meta: &'a str,
    pub files: &'a [BugFile],
    pub data: &'a [Vec<u8>],
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Записать отчёт в `root/<номер>/`; номер — следующий за наибольшим в папке.
pub fn store(root: &Path, r: &Report, now: SystemTime) -> Result<u32, String> {
    std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let total: u64 = r.data.iter().map(|d| d.len() as u64).sum();
    if dir_size(root) + total > DIR_MAX {
        return Err("на сервере нет места для отчётов — сообщите разработчикам".into());
    }
    let mut id = std::fs::read_dir(root)
        .map_err(|e| format!("{}: {e}", root.display()))?
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
        + 1;
    // Номер занимает тот, кто создал папку первым: два отчёта разом получают разные.
    let dir = loop {
        let d = root.join(format!("{id:05}"));
        match std::fs::create_dir(&d) {
            Ok(()) => break d,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => id += 1,
            Err(e) => return Err(format!("{}: {e}", d.display())),
        }
    };
    let list: Vec<String> = r
        .files
        .iter()
        .map(|f| format!("{} ({} КБ)", f.name, f.size.div_ceil(1024)))
        .collect();
    let head = format!(
        "Отчёт об ошибке № {id}\nВремя (UTC): {}\nАдрес: {}\nСборка: {}\nСлужебная строка: {}\nВложения: {}\n\n{}\n",
        utc_text(now),
        r.addr,
        crate::hub::line(r.build, 64),
        crate::hub::line(r.meta, BUG_META_MAX),
        if list.is_empty() {
            "нет".to_string()
        } else {
            list.join(", ")
        },
        cut(r.text, BUG_TEXT_MAX)
    );
    let write = |name: &str, bytes: &[u8]| {
        std::fs::write(dir.join(name), bytes).map_err(|e| format!("{}: {e}", dir.display()))
    };
    for (f, d) in r.files.iter().zip(r.data) {
        write(&f.name, d)?;
    }
    write("report.txt", head.as_bytes())?;
    Ok(id)
}
