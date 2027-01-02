use crate::{Error, Result};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Install {
    pub dir: PathBuf,
    /// Пакеты в порядке поиска: выигрывает первый (см. шапку модуля).
    pub packages: Vec<PathBuf>,
    /// Общие пакеты игры (`INSTALL.TXT`) по порядку строк.
    common: Vec<PathBuf>,
    /// Языковые пакеты игры (`INSTALL_<ЯЗЫК>.TXT`).
    lang_pkgs: Vec<PathBuf>,
    /// Пакеты модов в порядке `CurrentMod`: (общие, языковые); при пустом списке — безымянного мода.
    mod_pkgs: Vec<(Vec<PathBuf>, Vec<PathBuf>)>,
    /// Код языка из файла языка (`Rus`), если он найден.
    pub lang: Option<String>,
    /// Имя файла языка игры (`INSTALL_RUSSIAN.TXT`).
    pub lang_file: Option<String>,
    /// Запрошенного языка в установке нет, взят запасной: строка для журнала.
    pub lang_note: Option<String>,
    /// Активные моды по порядку (`Tweaks\German`).
    pub mods: Vec<String>,
}

/// Папка клиента задаётся до первого входа. При смене набора берём новый выбор.
static CLIENT_GAME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn set_client_game(path: &Path) {
    let _ = CLIENT_GAME.set(path.to_path_buf());
}

pub fn network_choice() -> Option<Vec<String>> {
    CLIENT_GAME
        .get()
        .map(|dir| network_mods(dir))
        .or_else(current_choice)
}

/// Суффикс существует только в рукопожатии. В CurrentMods, пути и окно выбора не попадает.
/// Отсутствие всех слоёв оставляет прежний обмен без изменений.
pub fn network_mods(dir: &Path) -> Vec<String> {
    network_set(dir, chosen_mods(dir))
}

pub fn network_set(dir: &Path, mut mods: Vec<String>) -> Vec<String> {
    use sha2::{Digest, Sha256};
    let paths = cfg_paths(dir, &mods, "MVRules.txt");
    if !paths.is_empty() {
        let mut hash = Sha256::new();
        for path in paths {
            let Ok(bytes) = std::fs::read(&path) else {
                mods.push("MVRules:ошибка чтения".into());
                return mods;
            };
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        }
        mods.push(format!("MVRules:{:x}", hash.finalize()));
    }
    mods
}

pub(crate) fn cfg_paths(dir: &Path, selected: &[String], rel: &str) -> Vec<PathBuf> {
    let mut out = vec![];
    let base = pkg_path(dir, &format!("CFG\\{rel}"));
    if base.is_file() {
        out.push(base);
    }
    let mods = crate::ci_path(dir, "Mods");
    let dirs: Vec<PathBuf> = if selected.is_empty() {
        vec![mods]
    } else {
        selected.iter().map(|m| pkg_path(&mods, m)).collect()
    };
    for d in dirs {
        let p = pkg_path(&d, &format!("CFG\\{rel}"));
        if p.is_file() {
            out.push(p);
        }
    }
    out
}

pub fn is_universe(dir: &Path) -> bool {
    ["Universe_Logo.png", "Universe_Readme.html"]
        .iter()
        .all(|name| crate::ci_path(dir, name).is_file())
}

pub fn mods_dir(dir: &Path) -> PathBuf {
    crate::ci_path(dir, "Mods")
}

pub fn mod_on_disk(mods: &Path, rel: &str) -> Option<String> {
    let mut dir = mods.to_path_buf();
    let mut real = Vec::new();
    for part in rel.split(['\\', '/']).filter(|s| !s.is_empty()) {
        let low = part.to_lowercase();
        let names = std::fs::read_dir(&dir).ok()?.flatten();
        let names: Vec<String> = names
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.to_lowercase() == low)
            .collect();
        let name = (names.iter().find(|n| *n == part)).or(names.first())?;
        dir.push(name);
        real.push(name.clone());
    }
    (!real.is_empty() && dir.is_dir()).then(|| real.join("\\"))
}

/// Выбор модов процесса ([`set_mods`]); `None` — не задан.
static CHOSEN: std::sync::RwLock<Option<Vec<String>>> = std::sync::RwLock::new(None);

/// Задать набор модов процесса: все [`Install::open`] дальше берут его вместо `ModCFG.txt` установки.
/// `None` — снова по `MV_MODS` и `ModCFG.txt`.
pub fn set_mods(mods: Option<Vec<String>>) {
    if let Ok(mut g) = CHOSEN.write() {
        *g = mods;
    }
}

thread_local! {
    /// Набор модов потока: у комнаты хаба свой набор, его поток открывает данные с ним.
    static THREAD_CHOSEN: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// Задать набор модов этого потока: [`Install::open`], [`chosen_mods`] и [`network_mods`] в нём берут его
/// раньше набора процесса. `None` — снова набор процесса.
pub fn set_thread_mods(mods: Option<Vec<String>>) {
    THREAD_CHOSEN.with(|t| *t.borrow_mut() = mods);
}

/// Выбор потока, иначе процесса.
fn choice() -> Option<Vec<String>> {
    THREAD_CHOSEN
        .with(|t| t.borrow().clone())
        .or_else(|| CHOSEN.read().ok().and_then(|g| g.clone()))
}

/// Выбор модов потока или процесса, если задан ([`set_thread_mods`], [`set_mods`]).
pub fn current_choice() -> Option<Vec<String>> {
    choice()
}

/// Список модов из строки `CurrentMod` (пути через запятую, пробелы по краям срезаются, пустые выкидываются).
pub fn split_mods(line: &str) -> Vec<String> {
    line.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn chosen_mods(dir: &Path) -> Vec<String> {
    if let Some(m) = choice() {
        return m;
    }
    if let Some(v) = std::env::var_os("MV_MODS") {
        return split_mods(&v.to_string_lossy());
    }
    mods_from_cfg(dir)
}

/// Строка `CurrentMod` набора модов: у `ModCFG.txt` установки — как
/// записана, обрезанная по краям; у выбора процесса и `MV_MODS` — пути через «, », как пишет окно модов; модов нет —
/// пусто.
pub fn mod_line(dir: &Path) -> String {
    let chosen = choice();
    if chosen.is_some() || std::env::var_os("MV_MODS").is_some() {
        return chosen_mods(dir).join(", ");
    }
    read(&crate::ci_path(dir, "Mods\\ModCFG.txt"))
        .ok()
        .and_then(|t| values(&t, "CurrentMod").next())
        .unwrap_or_default()
}

pub fn mods_from_cfg(dir: &Path) -> Vec<String> {
    let Ok(text) = read(&crate::ci_path(dir, "Mods\\ModCFG.txt")) else {
        return vec![];
    };
    values(&text, "CurrentMod")
        .next()
        .map(|line| split_mods(&line))
        .unwrap_or_default()
}

/// Текст файла установки: UTF-16LE с меткой или cp1251.
pub fn decode_text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        let (s, _, _) = encoding_rs::WINDOWS_1251.decode(bytes);
        s.into_owned()
    }
}

/// Пакеты читаются из блока Packages, а в старых плоских списках — из корня.
/// Lang и CurrentMod — параметры корня. Комментарии снимает общий разборщик.
fn values(text: &str, key: &str) -> std::vec::IntoIter<String> {
    let root = crate::cfg::parse_text(text, &|_| None);
    let mut parts = vec![];
    if key.eq_ignore_ascii_case("Package") {
        parts
            .extend(root.blocks().filter_map(|(name, block)| {
                name.eq_ignore_ascii_case("Packages").then_some(block)
            }));
    }
    if parts.is_empty() {
        parts.push(&root);
    }
    parts
        .into_iter()
        .flat_map(|b| b.params())
        .filter(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, value)| value.trim().to_owned())
        .collect::<Vec<_>>()
        .into_iter()
}

fn read(path: &Path) -> Result<String> {
    std::fs::read(path)
        .map(|b| decode_text(&b))
        .map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })
}

/// Путь файла установки по записи (`data\common.pkg`) — без учёта регистра ([`crate::ci_path`]).
fn pkg_path(dir: &Path, rel: &str) -> PathBuf {
    crate::ci_path(dir, rel)
}

impl Install {
    /// Установка в `dir` с языком `lang` (`Rus`, `Eng`, …) и набором модов [`chosen_mods`].
    pub fn open(dir: impl AsRef<Path>, lang: &str) -> Result<Self> {
        let mods = chosen_mods(dir.as_ref());
        Self::open_with_mods(dir, lang, &mods)
    }

    /// Установка с заданным списком модов. Язык ищется среди `INSTALL_*.TXT` по ключу `Lang`.
    pub fn open_with_mods(dir: impl AsRef<Path>, lang: &str, mods: &[String]) -> Result<Self> {
        let mut inst = Self::open_base(dir, lang)?;
        let mods_dir = crate::ci_path(&inst.dir, "Mods");
        for m in mods {
            let mdir = pkg_path(&mods_dir, m);
            if !mdir.is_dir() {
                return Err(Error::Other(format!(
                    "мод «{m}» не найден: {}",
                    mdir.display()
                )));
            }
        }
        let dirs: Vec<PathBuf> = if mods.is_empty() {
            vec![mods_dir.clone()]
        } else {
            mods.iter().map(|m| pkg_path(&mods_dir, m)).collect()
        };
        for mdir in dirs {
            let list = |p: PathBuf| -> Result<Vec<PathBuf>> {
                if !p.is_file() {
                    return Ok(vec![]);
                }
                let text = read(&p)?;
                Ok(values(&text, "Package")
                    .map(|v| pkg_path(&inst.dir, &v))
                    .collect())
            };
            let common = list(crate::ci_path(&mdir, "INSTALL.TXT"))?;
            let lang = match &inst.lang_file {
                Some(lf) => list(crate::ci_path(&mdir, lf))?,
                None => vec![],
            };
            inst.mod_pkgs.push((common, lang));
        }
        inst.mods = mods.to_vec();
        inst.packages = inst.search_order();
        Ok(inst)
    }

    fn search_order(&self) -> Vec<PathBuf> {
        let mut out = vec![];
        for (_, lang) in &self.mod_pkgs {
            out.extend(lang.iter().cloned());
        }
        out.extend(self.lang_pkgs.iter().cloned());
        for (common, _) in &self.mod_pkgs {
            out.extend(common.iter().cloned());
        }
        out.extend(self.common.iter().cloned());
        out
    }

    /// Слои файла настроек `CFG\<rel>` (`Main.dat`, `Rus\Lang.dat`): игра, затем моды по порядку `CurrentMod`, у
    /// которых он есть. Позднее перекрывает раннее.
    pub fn cfg_layers(&self, rel: &str) -> Vec<PathBuf> {
        cfg_paths(&self.dir, &self.mods, rel)
    }

    fn open_base(dir: impl AsRef<Path>, lang: &str) -> Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        let main = read(&crate::ci_path(&dir, "INSTALL.TXT"))?;
        let common: Vec<PathBuf> = values(&main, "Package")
            .map(|v| pkg_path(&dir, &v))
            .collect();
        let mut lang_pkgs = vec![];
        let mut found = None;
        let mut lang_file = None;
        let rd = std::fs::read_dir(&dir).map_err(|source| Error::Io {
            path: dir.clone(),
            source,
        })?;
        let mut lang_files: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| {
                        let n = n.to_ascii_uppercase();
                        n.starts_with("INSTALL_") && n.ends_with(".TXT")
                    })
                    .unwrap_or(false)
            })
            .collect();
        lang_files.sort();
        // (файл, код языка, текст) всех `INSTALL_*.TXT` по имени файла.
        let mut langs = vec![];
        for f in lang_files {
            let text = read(&f)?;
            let l = values(&text, "Lang").next();
            langs.push((f, l, text));
        }
        let mut lang_note = None;
        let pick = langs
            .iter()
            .position(|(_, l, _)| l.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(lang)))
            .or_else(|| {
                let by_stem = |want: &str| {
                    langs.iter().position(|(f, l, _)| {
                        l.is_some() && stem_lang(f).is_some_and(|x| x.eq_ignore_ascii_case(want))
                    })
                };
                let k = vanilla_lang()
                    .and_then(|v| by_stem(&v))
                    .or_else(|| by_stem("russian"))
                    .or_else(|| langs.iter().position(|(_, l, _)| l.is_some()))?;
                lang_note = Some(format!(
                    "языка «{lang}» в установке нет — взят «{}» ({})",
                    langs[k].1.as_deref().unwrap_or("?"),
                    langs[k]
                        .0
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("?")
                ));
                Some(k)
            });
        if let Some(k) = pick {
            let (f, l, text) = &langs[k];
            lang_pkgs.extend(values(text, "Package").map(|v| pkg_path(&dir, &v)));
            found = l.clone();
            lang_file = f.file_name().and_then(|n| n.to_str()).map(str::to_string);
        }
        if common.is_empty() && lang_pkgs.is_empty() {
            return Err(Error::Other(format!(
                "{}: в INSTALL.TXT нет пакетов",
                dir.display()
            )));
        }
        let mut inst = Self {
            dir,
            packages: vec![],
            common,
            lang_pkgs,
            mod_pkgs: vec![],
            lang: found,
            lang_file,
            lang_note,
            mods: vec![],
        };
        inst.packages = inst.search_order();
        Ok(inst)
    }
}

/// `INSTALL_ENGLISH.TXT` → `ENGLISH`.
fn stem_lang(f: &Path) -> Option<String> {
    let n = f.file_stem()?.to_str()?;
    let (head, tail) = n.split_at_checked(8)?;
    head.eq_ignore_ascii_case("INSTALL_")
        .then(|| tail.to_string())
}

fn vanilla_lang() -> Option<String> {
    let mut dirs = vec![];
    for var in ["USERPROFILE", "OneDrive"] {
        if let Some(h) = std::env::var_os(var) {
            dirs.push(PathBuf::from(h).join("Documents"));
        }
    }
    dirs.iter().find_map(|d| {
        let text = read(&d.join("SpaceRangersHD").join("Lang.txt")).ok()?;
        values(&text, "Lang").next().filter(|v| !v.is_empty())
    })
}
