//! Мелкие файлы игрока в папке пользователя (достижения, рекорды, пройденные квесты, настройки, имя): запись — рядом и на
//! место прежнего, чтобы обрыв не оставил половину; чтение отличает «файла нет» от «файл занят».

use std::io::{Error, ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Сколько ждать файл, который держит другая программа.
pub const BUSY: Duration = Duration::from_millis(300);

/// Содержимое файла; `None` — файла нет. Занятый на миг файл ждём; не дождались — ошибка: писать поверх нельзя.
pub fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    read_within(path, BUSY)
}

/// [`read`], но занятый файл ждём не дольше `wait`.
pub fn read_within(path: &Path, wait: Duration) -> Result<Option<Vec<u8>>> {
    let until = Instant::now() + wait;
    loop {
        match std::fs::read(path) {
            Ok(d) => return Ok(Some(d)),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) if Instant::now() >= until => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// Записать файл целиком или оставить прежний.
pub fn write(path: &Path, data: &[u8]) -> Result<()> {
    write_within(path, data, mv_server::savegame::BUSY)
}

/// [`write`], но занятый файл ждём не дольше `wait`.
pub fn write_within(path: &Path, data: &[u8], wait: Duration) -> Result<()> {
    prepare(path, data)?.commit(wait)
}

/// Подготовленная запись. Отказ до замены оставляет старый файл на месте.
pub(crate) struct Prepared {
    path: PathBuf,
    part: PathBuf,
}

impl Prepared {
    pub(crate) fn commit(self, wait: Duration) -> Result<()> {
        mv_server::savegame::replace_until(&self.part, &self.path, Instant::now() + wait)
            .map_err(|e| Error::other(format!("{e:#}")))
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.part);
    }
}

/// Запись и синхронизация без замены. Можно подготовить несколько файлов до первой замены.
pub(crate) fn prepare(path: &Path, data: &[u8]) -> Result<Prepared> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let part = beside(path, &format!("{}-{n}.tmp", std::process::id()));
    let staged = Prepared {
        path: path.to_owned(),
        part,
    };
    let mut file = std::fs::File::create(&staged.part)?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(staged)
}

/// Испорченный файл — в сторону (`имя.bad`, дальше `имя.bad2`…): новый на его место его не сотрёт.
pub fn keep_bad(path: &Path) -> Result<()> {
    let to = (1..=20)
        .map(|n| match n {
            1 => beside(path, "bad"),
            n => beside(path, &format!("bad{n}")),
        })
        .find(|p| !p.exists())
        .ok_or_else(|| Error::other("испорченных копий слишком много"))?;
    std::fs::rename(path, &to)?;
    eprintln!(
        "{}: файл испорчен, отложен в {}",
        path.display(),
        to.display()
    );
    Ok(())
}

fn beside(path: &Path, tail: &str) -> PathBuf {
    let mut n = path.file_name().unwrap_or_default().to_os_string();
    n.push(".");
    n.push(tail);
    path.with_file_name(n)
}
