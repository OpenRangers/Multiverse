//! Данные установки, общие для комнат одного набора модов: своя копия `Main.dat`, `Lang.dat` и
//! оглавления пакетов у каждой комнаты квеста и арены — десятки мегабайт, а комнат бывает до 128. Данные живут, пока
//! жива хоть одна комната.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

/// Установка, язык и набор модов потока ([`mv_data::install::set_thread_mods`]).
type Key = (PathBuf, String, Vec<String>);

pub(crate) struct Shared<T>(Mutex<Vec<(Key, Weak<T>)>>);

impl<T> Shared<T> {
    pub const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// Уже открытые данные этого набора или новые — от `open`.
    pub fn get(
        &self,
        game: &Path,
        lang: &str,
        open: impl FnOnce() -> anyhow::Result<T>,
    ) -> anyhow::Result<Arc<T>> {
        let mods = mv_data::install::chosen_mods(game);
        let key = (game.to_path_buf(), lang.to_string(), mods);
        let mut list = self.0.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|(_, d)| d.strong_count() > 0);
        let found = list.iter().find(|(k, _)| *k == key);
        if let Some(d) = found.and_then(|(_, d)| d.upgrade()) {
            return Ok(d);
        }
        let d = Arc::new(open()?);
        list.push((key, Arc::downgrade(&d)));
        Ok(d)
    }
}
