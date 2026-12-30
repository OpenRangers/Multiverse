//! Чтение установки игры: пакеты `.pkg`, списки установки и виртуальная ФС поверх них.
//!
//! Движок только читает установку игрока и ничего в неё не пишет.

#![recursion_limit = "512"]
pub mod cfg;
pub mod install;
pub mod modinfo;
pub mod pkg;
pub mod sav;
pub mod scr;
#[doc(hidden)]
pub mod spoil;
pub mod testdata;
pub mod vfs;

pub use install::Install;
pub use pkg::{Entry, Pkg};
pub use vfs::Vfs;

use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{0}: не пакет .pkg или испорчен: {1}")]
    BadPkg(PathBuf, String),
    #[error("нет файла в данных игры: {0}")]
    NotFound(String),
    /// Имя скрипта в `Data.Script` повторено; `path` — файл настроек, где
    /// оно записано, от папки игры.
    #[error("Script name not unique: {name} ({path})")]
    ScriptTwice { name: String, path: String },
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Папка установки из переменной `MV_GAME_DIR` (для тестов и инструментов); нет — пропуск проверки ([`testdata`]).
pub fn game_dir_from_env() -> Option<PathBuf> {
    let dir = std::env::var_os("MV_GAME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir());
    if dir.is_none() {
        testdata::missing("MV_GAME_DIR");
    }
    dir
}

/// Файл рядом с программой, в котором записана папка игры (первая непустая строка; пишет запускалка комплекта).
pub const GAME_TXT: &str = "game.txt";

pub fn is_game_dir(p: &Path) -> bool {
    ci_path(p, "Rangers.exe").is_file() && ci_path(p, "DATA").is_dir()
}

/// Папка модов установки в другом месте: `(папка игры, папка модов)` — моды, скачанные клиентом с
/// сервера, лежат в его папке пользователя, а установка только читается.
static MODS_ROOT: std::sync::RwLock<Option<(PathBuf, PathBuf)>> = std::sync::RwLock::new(None);

pub fn set_mods_root(game: &Path, root: Option<&Path>) {
    if let Ok(mut g) = MODS_ROOT.write() {
        *g = root.map(|r| (game.to_path_buf(), r.to_path_buf()));
    }
}

/// Папка модов установки `game`, если она перенесена ([`set_mods_root`]).
pub fn mods_root(game: &Path) -> Option<PathBuf> {
    let g = MODS_ROOT.read().ok()?;
    g.as_ref()
        .filter(|(d, _)| d == game)
        .map(|(_, r)| r.clone())
}

fn mods_redirect<'a>(dir: &Path, rel: &'a str) -> Option<(PathBuf, &'a str)> {
    let t = rel.trim_start_matches(['\\', '/']);
    let (first, rest) = match t.find(['\\', '/']) {
        Some(i) => (&t[..i], &t[i + 1..]),
        None => (t, ""),
    };
    if !first.eq_ignore_ascii_case("Mods") {
        return None;
    }
    mods_root(dir).map(|r| (r, rest))
}

pub fn ci_path(dir: &Path, rel: &str) -> PathBuf {
    if let Some((root, rest)) = mods_redirect(dir, rel) {
        return ci_walk(&root, rest);
    }
    ci_walk(dir, rel)
}

// Windows сама ищет компоненты пути без учёта регистра. Отдельный
// обход всех папок особенно дорог для файлов, которые есть только в пакете.
#[cfg(windows)]
fn ci_walk(dir: &Path, rel: &str) -> PathBuf {
    rel.split(['\\', '/'])
        .filter(|s| !s.is_empty())
        .fold(dir.to_owned(), |mut p, s| {
            p.push(s);
            p
        })
}

#[cfg(not(windows))]
fn ci_walk(dir: &Path, rel: &str) -> PathBuf {
    let mut p = dir.to_path_buf();
    for part in rel.split(['\\', '/']).filter(|s| !s.is_empty()) {
        let exact = p.join(part);
        if exact.exists() || part == "." || part == ".." {
            p = exact;
            continue;
        }
        let want = part.to_lowercase();
        let found = std::fs::read_dir(&p).ok().and_then(|rd| {
            rd.filter_map(|e| e.ok())
                .find(|e| {
                    e.file_name()
                        .to_str()
                        .is_some_and(|n| n.to_lowercase() == want)
                })
                .map(|e| e.path())
        });
        p = found.unwrap_or(exact);
    }
    p
}

/// Папка игры из текста `game.txt`: первая непустая строка без кавычек и пробелов по краям.
pub fn game_dir_from_text(text: &str) -> Option<PathBuf> {
    let line = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())?;
    let line = line.trim_matches('"').trim();
    (!line.is_empty()).then(|| PathBuf::from(line))
}

/// Папка игры для программ комплекта: `MV_GAME_DIR`; иначе `game.txt` рядом с программой, если там ещё есть игра; иначе
/// сама папка программы или её родитель, если там установка игры (комплект распакован внутрь папки игры).
pub fn find_game_dir() -> Option<PathBuf> {
    if let Some(p) = game_dir_from_env() {
        return Some(p);
    }
    let exe = std::env::current_exe().ok()?;
    game_dir_beside(exe.parent()?)
}

/// То же для программы в папке `here`. Игру удалили или перенесли, а папка с остатками осталась — записи не верим: клиент
/// откроет окно установки.
fn game_dir_beside(here: &Path) -> Option<PathBuf> {
    if let Some(p) = std::fs::read_to_string(here.join(GAME_TXT))
        .ok()
        .as_deref()
        .and_then(game_dir_from_text)
        .filter(|p| is_game_dir(p))
    {
        return Some(p);
    }
    [Some(here), here.parent()]
        .into_iter()
        .flatten()
        .find(|p| is_game_dir(p))
        .map(Path::to_path_buf)
}
