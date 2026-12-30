//! Сохранения партии хаба в папке `Save` игрока: под каким именем ложится пришедший файл.
//!
//! Имя сервер выбирает по папке своей комнаты, а она у каждой партии и у каждой загрузки новая и пустая. Поэтому имя в
//! своей папке решает клиент: занятое чужим файлом не трогается, новый ложится рядом с номером. Поверх пишется только выбранная игроком строка и то, что пришло из этой же комнаты под этим же
//! именем. `AutoSave`, `TurnSave` и `QuickSave` — свои постоянные места.

use mv_server::savegame;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Имена одной комнаты: переживают переподключение к ней.
#[derive(Default)]
pub struct Names(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    /// Имя у сервера (строчными) — имя в папке игрока.
    local: BTreeMap<String, String>,
    /// Просьба «Сохранить», на которую ответа ещё нет.
    asked: Option<Asked>,
}

struct Asked {
    /// Имя, ушедшее серверу.
    sent: String,
    local: String,
    /// Строка, которую игрок выбрал заменить: её файл уходит, когда записан новый.
    replace: Option<String>,
}

static ROOM: Mutex<Option<(String, Arc<Names>)>> = Mutex::new(None);

/// Игрок вошёл в комнату `key` (адрес и номер): в прежнюю — с прежними именами.
pub fn enter(key: &str) {
    let mut g = ROOM.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_none_or(|(k, _)| k != key) {
        *g = Some((key.to_string(), Arc::default()));
    }
}

/// Имена комнаты, в которой игрок сейчас.
pub fn room() -> Arc<Names> {
    let mut g = ROOM.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(&g.get_or_insert_default().1)
}

/// Имя файла без знаков, которых Windows не примет, и без точки в начале; пустое — `None`.
pub fn clean(name: &str) -> Option<String> {
    let s: String = name
        .chars()
        .filter(|c| !"<>\"/\\:*?|".contains(*c) && !c.is_control())
        .collect();
    let s = s.trim_start_matches(|c: char| c == '.' || c.is_whitespace());
    let s = s.trim_end();
    (!s.is_empty()).then(|| s.to_string())
}

/// Постоянные места: их файл заменяется всегда.
fn fixed(name: &str) -> bool {
    name == "AutoSave" || name == "TurnSave" || quick(name)
}

fn quick(name: &str) -> bool {
    (1..=10).any(|k| name == mv_proto::quick_name(k))
}

/// Имена сохранений папки, кроме `but`.
fn rows(dir: &Path, but: Option<&str>) -> Vec<String> {
    let but = but.map(str::to_lowercase);
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            (p.extension()).is_some_and(|x| x == savegame::EXT || x.eq_ignore_ascii_case("sav"))
        })
        .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
        .filter(|s| but.as_ref().is_none_or(|b| s.to_lowercase() != *b))
        .collect()
}

fn numbered(name: &str, rows: &[String]) -> String {
    let root = match mv_server::split_number(name).0 {
        "" => name,
        b => b,
    };
    match mv_server::save_number(name, rows.iter().map(String::as_str)) {
        Some(n) => format!("{root} ({n})"),
        None => root.to_string(),
    }
}

impl Names {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Игрок сохраняет под именем `name`, выбрав заменить строку `replace`: что просить у сервера. Своей папки сервер не
    /// видит — заменять ему можно только то, что записано в этой же комнате.
    pub fn ask(&self, name: &str, replace: Option<&str>, dir: &Path) -> (String, Option<String>) {
        let mut g = self.lock();
        let mut taken = rows(dir, replace);
        // Ещё не дошедшие файлы этой комнаты.
        taken.extend(
            (g.local.values())
                .filter(|l| Some(l.as_str()) != replace)
                .cloned(),
        );
        let own = clean(name).unwrap_or_else(|| "Сохранение".into());
        let local = numbered(&own, &taken);
        let old = replace.and_then(|r| {
            let r = r.to_lowercase();
            (g.local.iter()).find_map(|(s, l)| (l.to_lowercase() == r).then(|| s.clone()))
        });
        // Та же строка — и у сервера то же имя.
        let sent = match &old {
            Some(o) if replace == Some(name) => o.clone(),
            _ => name.to_string(),
        };
        g.asked = Some(Asked {
            sent: sent.clone(),
            local,
            replace: replace.map(str::to_string),
        });
        (sent, old)
    }

    /// Сервер отказал: просьбы больше нет.
    pub fn refused(&self) {
        self.lock().asked = None;
    }

    /// Имя в папке игрока для записи `server` — по ответу «сохранено» или по пришедшему файлу, что раньше.
    pub fn local(&self, server: &str, dir: &Path) -> Option<String> {
        let name = clean(server)?;
        if fixed(&name) {
            return Some(name);
        }
        let mut g = self.lock();
        let key = name.to_lowercase();
        // Своя просьба: ответ на неё — с той же основой имени.
        let base = |s: &str| {
            let s = clean(s).unwrap_or_default().to_lowercase();
            mv_server::split_number(&s).0.to_string()
        };
        if let Some(a) = g.asked.as_ref().filter(|a| base(&a.sent) == base(&name)) {
            let l = a.local.clone();
            g.local.insert(key, l.clone());
            return Some(l);
        }
        if let Some(l) = g.local.get(&key) {
            return Some(l.clone());
        }
        // Сохранил напарник: своё с тем же именем остаётся.
        let mut taken = rows(dir, None);
        taken.extend(g.local.values().cloned());
        let free = !taken.iter().any(|t| t.to_lowercase() == key);
        let l = if free { name } else { numbered(&name, &taken) };
        g.local.insert(key, l.clone());
        Some(l)
    }

    /// Файл `server` записан под именем `local`: своя просьба исполнена — заменённую строку убрать.
    fn written(&self, local: &str, dir: &Path) {
        let mut g = self.lock();
        if !g.asked.as_ref().is_some_and(|a| a.local == local) {
            return;
        }
        let Some(r) = g.asked.take().and_then(|a| a.replace) else {
            return;
        };
        if r.to_lowercase() == local.to_lowercase() || clean(&r).as_ref() != Some(&r) {
            return;
        }
        g.local.retain(|_, l| *l != r);
        for ext in [savegame::EXT, "sav", "png", "map.png"] {
            let _ = std::fs::remove_file(dir.join(format!("{r}.{ext}")));
        }
    }

    /// Записать пришедшее сохранение `server` в папку игрока: путь файла; не записалось — `None`, причина в журнале.
    pub fn store(&self, server: &str, gz: &[u8]) -> Option<PathBuf> {
        let dir = crate::screens::save_load::save_dir()?;
        let local = self.local(server, &dir)?;
        let path = dir.join(format!("{local}.{}", savegame::EXT));
        save_to(&path, gz)?;
        if !matches!(local.as_str(), "AutoSave" | "TurnSave") {
            // Картинки прежнего файла этого места к новому не относятся: свои лягут следом.
            for ext in ["png", "map.png"] {
                let _ = std::fs::remove_file(dir.join(format!("{local}.{ext}")));
            }
            self.written(&local, &dir);
        }
        Some(path)
    }
}

/// Прежние быстрые сохранения — на место дальше, с картинками: число мест — из своих настроек.
fn shift_quick(dir: &Path) -> anyhow::Result<()> {
    let slots = crate::screens::settings::live().quick_slots;
    mv_server::shift_quick(dir, slots)?;
    for k in (1..=slots.min(9)).rev() {
        for ext in ["png", "map.png"] {
            let to = dir.join(format!("{}.{ext}", mv_proto::quick_name(k + 1)));
            let _ = std::fs::remove_file(&to);
            let _ = std::fs::rename(dir.join(format!("{}.{ext}", mv_proto::quick_name(k))), to);
        }
    }
    Ok(())
}

/// Сжатое сохранение — в файл `path`: сперва рядом и на диск, потом на место прежнего; занятый файл ждём. Не вышло —
/// прежний остаётся.
pub fn save_to(path: &Path, gz: &[u8]) -> Option<PathBuf> {
    // Сохранения двух партий (идущей и той, из которой вышли) могут прийти разом — временные файлы у них свои.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let part = path.with_extension(format!("mvsave.{}-{n}.tmp", std::process::id()));
    let r = mv_server::hub::gunzip(gz, 256 << 20).and_then(|raw| {
        use std::io::Write;
        let dir = path.parent().unwrap_or(path);
        std::fs::create_dir_all(dir)?;
        let mut f = std::fs::File::create(&part)?;
        f.write_all(&raw)?;
        f.sync_all()?;
        drop(f);
        if path.file_stem().is_some_and(|s| s == "QuickSave") {
            shift_quick(dir)?;
        }
        savegame::keep_foreign(path);
        savegame::replace_file(&part, path)
    });
    match r {
        Ok(()) => {
            println!("сохранение партии с сервера: {}", path.display());
            Some(path.to_path_buf())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            eprintln!("сохранение партии с сервера: {}: {e:#}", path.display());
            None
        }
    }
}
