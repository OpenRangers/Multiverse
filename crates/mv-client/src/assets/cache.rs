//! Кэш декодированных картинок профиля. Ключ включает исходные байты и
//! тип ресурса. Смена установки, мода или свободного файла не оставляет
//! у того же пути старую картинку. Ошибки кэша не влияют на загрузку.
use super::Sheet;
use mv_media::Rgba;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};
type Art = (Rgba, Option<Sheet>);
const MAX: u64 = 1024 * 1024 * 1024;
const MAX_IMAGE: usize = 128 * 1024 * 1024;
const MAGIC: &[u8; 4] = b"MVG1";
const HEADER: usize = 4 + 8 * 4;
struct Cache {
    dir: PathBuf,
    size: AtomicU64,
}
static CACHE: OnceLock<Cache> = OnceLock::new();

/// Кэш — в `%LOCALAPPDATA%\Multiverse\cache`: «Документы» Windows может копировать в облако.
/// Своя папка профиля (`MV_PROFILE_DIR`) или нет `LOCALAPPDATA` — в самом профиле.
pub(crate) fn enable(profile: &Path) {
    let old = profile.join("cache").join("art-v1");
    let local = std::env::var_os("LOCALAPPDATA")
        .filter(|p| !p.is_empty() && std::env::var_os("MV_PROFILE_DIR").is_none());
    let dir = match local {
        Some(p) => Path::new(&p)
            .join("Multiverse")
            .join("cache")
            .join("art-v1"),
        None => old.clone(),
    };
    if let Some(c) = open(&old, dir) {
        let _ = CACHE.set(c);
    }
}

/// Кэш в папке `dir`; кэш прежнего места `old` переезжает целиком. Не переехал (другой диск, занят) — остаётся, где был:
/// удалить его может только сам игрок.
fn open(old: &Path, dir: PathBuf) -> Option<Cache> {
    if dir != old && old.is_dir() && !dir.exists() {
        let up = dir.parent().unwrap_or(&dir);
        match fs::create_dir_all(up).and_then(|()| fs::rename(old, &dir)) {
            Ok(()) => {
                println!("кэш картинок переехал: {}", dir.display());
                // Пустая папка `cache` профиля больше не нужна; не пустая не удалится.
                let _ = old.parent().map(fs::remove_dir);
            }
            Err(e) => eprintln!(
                "прежний кэш картинок остался, папку можно удалить: {} ({e})",
                old.display()
            ),
        }
    }
    fs::create_dir_all(&dir).ok()?;
    let mut size = 0;
    for f in fs::read_dir(&dir).ok()?.flatten() {
        let Ok(m) = f.metadata() else { continue };
        // Недописанное прошлым запуском; свежее может писать вторая копия игры.
        let stale = f.path().extension().is_some_and(|x| x == "tmp")
            && (m.modified().ok())
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|t| t.as_secs() > 3600);
        if !stale || fs::remove_file(f.path()).is_err() {
            size += m.len();
        }
    }
    Some(Cache {
        dir,
        size: AtomicU64::new(size),
    })
}

/// `recoded` — сколько раз разбор этой картинки изменился: прежняя запись кэша под другим ключом и не берётся.
fn key(ext: &str, recoded: u8, source: &[u8]) -> String {
    let mut digest = Sha256::new();
    digest.update(MAGIC);
    digest.update(ext.as_bytes());
    if recoded > 0 {
        digest.update([b'/', b'1' + recoded]);
    }
    digest.update([0]);
    digest.update(source);
    format!("{:x}.mvi", digest.finalize())
}

pub(super) fn get(
    path: &str,
    recoded: u8,
    source: &[u8],
    decode: impl FnOnce() -> Option<Art>,
) -> Option<Art> {
    match CACHE.get().filter(|_| source.len() >= 8192) {
        Some(cache) => cache.get(path, recoded, source, decode),
        None => decode(),
    }
}

impl Cache {
    fn get(
        &self,
        path: &str,
        recoded: u8,
        source: &[u8],
        decode: impl FnOnce() -> Option<Art>,
    ) -> Option<Art> {
        let cache = self;
        let ext = path.rsplit('.').next().unwrap_or(path);
        let file = cache.dir.join(key(ext, recoded, source));
        if let Ok(f) = fs::File::open(&file) {
            let mut f = std::io::BufReader::with_capacity(64 * 1024, f);
            if let Some(im) = read(&mut f) {
                return Some(im);
            }
            // Обрезок: выход из игры или нехватка места посреди записи — запишется заново.
            let len = f.get_ref().metadata().map_or(0, |m| m.len());
            drop(f);
            if fs::remove_file(&file).is_ok() {
                let _ = cache
                    .size
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                        Some(used.saturating_sub(len))
                    });
            }
        }
        let art = decode()?;
        let n = art.0.px.len();
        let bytes = n as u64 + HEADER as u64 + art.1.as_ref().map_or(0, |s| s.seq.len() as u64 * 8);
        if (32 * 1024..=MAX_IMAGE).contains(&n)
            && cache
                .size
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                    used.checked_add(bytes).filter(|&n| n <= MAX)
                })
                .is_ok()
            && store(&file, &art).is_err()
        {
            cache.size.fetch_sub(bytes, Ordering::Relaxed);
        }
        Some(art)
    }
}

/// Запись — рядом и под окончательное имя, только когда она дописана.
fn store(file: &Path, art: &Art) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let part = file.with_extension(format!("{}-{n}.tmp", std::process::id()));
    let done = fs::File::create(&part)
        .and_then(|f| write(std::io::BufWriter::with_capacity(64 * 1024, f), art))
        .and_then(|()| fs::rename(&part, file));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

fn write(mut out: impl Write, (im, sheet): &Art) -> std::io::Result<()> {
    let meta = sheet.as_ref().map_or([0; 6], |s| {
        [
            s.cols,
            s.rows,
            s.n,
            s.canvas.0,
            s.canvas.1,
            s.seq.len() as u32,
        ]
    });
    out.write_all(MAGIC)?;
    for v in [im.w, im.h].into_iter().chain(meta) {
        out.write_all(&v.to_le_bytes())?
    }
    if let Some(s) = sheet {
        for &(frame, delay) in s.seq.iter() {
            out.write_all(&frame.to_le_bytes())?;
            out.write_all(&delay.to_le_bytes())?;
        }
    }
    out.write_all(&im.px)?;
    out.flush()
}

fn read(mut input: impl Read) -> Option<Art> {
    let mut header = [0u8; HEADER];
    input.read_exact(&mut header).ok()?;
    if header[..4] != *MAGIC {
        return None;
    }
    let [w, h, cols, rows, n, cw, ch, count] = std::array::from_fn(|i| {
        let start = 4 + i * 4;
        u32::from_le_bytes(header[start..start + 4].try_into().unwrap())
    });
    let size = w.checked_mul(h)?.checked_mul(4)? as usize;
    if size == 0 || size > MAX_IMAGE || count > 65536 || w > 32768 || h > 32768 {
        return None;
    }
    let sheet = if n == 0 {
        if cols | rows | cw | ch | count != 0 {
            return None;
        }
        None
    } else {
        if cols > w
            || rows > h
            || n > cols.checked_mul(rows)?
            || cw == 0
            || ch == 0
            || cw > 32768
            || ch > 32768
        {
            return None;
        }
        let mut seq = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let mut pair = [0u8; 8];
            input.read_exact(&mut pair).ok()?;
            let k = u32::from_le_bytes(pair[..4].try_into().ok()?);
            if k >= n {
                return None;
            }
            seq.push((k, u32::from_le_bytes(pair[4..].try_into().ok()?)));
        }
        Some(Sheet {
            cols,
            rows,
            n,
            canvas: (cw, ch),
            seq: std::sync::Arc::new(seq),
        })
    };
    let mut px = vec![0u8; size];
    input.read_exact(&mut px).ok()?;
    if input.read(&mut [0]).ok()? != 0 {
        return None;
    }
    Some((Rgba { w, h, px }, sheet))
}
