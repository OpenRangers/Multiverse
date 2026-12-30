use crate::{Error, Install, Pkg, Result};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

#[derive(Clone)]
pub struct Vfs {
    pkgs: std::sync::Arc<[Pkg]>,
    /// Ключ — путь в нижнем регистре через `/`.
    index: std::sync::Arc<BTreeMap<String, (usize, usize)>>,
    /// Папка игры для свободных файлов; `None` — только пакеты.
    root: Option<PathBuf>,
}

/// Ключ пути для индекса.
pub fn key(path: &str) -> String {
    path.trim_start_matches(['/', '\\'])
        .replace('\\', "/")
        .to_lowercase()
}

impl Vfs {
    /// Пакеты в порядке поиска: выигрывает первый, где путь нашёлся.
    pub fn from_pkgs(pkgs: Vec<Pkg>) -> Self {
        let mut index = BTreeMap::new();
        for (pi, p) in pkgs.iter().enumerate() {
            for (ei, e) in p.entries().iter().enumerate() {
                index.entry(key(&e.path)).or_insert((pi, ei));
            }
        }
        Self {
            pkgs: pkgs.into(),
            index: index.into(),
            root: None,
        }
    }

    /// Все пакеты установки по её спискам; отсутствующий пакет — ошибка. Свободные файлы — из папки установки.
    pub fn open_install(inst: &Install) -> Result<Self> {
        let pkgs = inst
            .packages
            .iter()
            .map(Pkg::open)
            .collect::<Result<Vec<_>>>()?;
        Ok(Self::from_pkgs(pkgs).with_root(&inst.dir))
    }

    /// Свободные файлы из папки `root` перекрывают пакеты.
    pub fn with_root(mut self, root: impl AsRef<Path>) -> Self {
        self.root = Some(root.as_ref().to_path_buf());
        self
    }

    /// Свободный файл на диске для пути, если он есть. Путь — только вниз от папки игры: компоненты `..`, корень и
    /// диск отвергаются (мод не может сослаться за пределы установки). Регистр имён не важен и в Linux
    /// ([`crate::ci_path`]).
    pub fn loose(&self, path: &str) -> Option<PathBuf> {
        let root = self.root.as_ref()?;
        let rel = path.replace('\\', "/");
        let mut any = false;
        for c in Path::new(rel.trim_start_matches('/')).components() {
            match c {
                Component::Normal(_) => any = true,
                Component::CurDir => {}
                _ => return None,
            }
        }
        let p = crate::ci_path(root, &rel);
        (any && p.is_file()).then_some(p)
    }

    pub fn open_game(dir: impl AsRef<Path>, lang: &str) -> Result<Self> {
        Self::open_install(&Install::open(dir, lang)?)
    }

    /// Пакет, в котором лежит файл (после наложения модов). Свободный файл на диске перекрывает и его — см.
    /// [`Vfs::loose`].
    pub fn source(&self, path: &str) -> Option<&Path> {
        self.entry(path).map(|(p, _)| p.path())
    }

    pub fn pkgs(&self) -> &[Pkg] {
        &self.pkgs
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Есть ли файл: свободный на диске или в пакетах.
    pub fn exists(&self, path: &str) -> bool {
        self.index.contains_key(&key(path)) || self.loose(path).is_some()
    }

    /// Запись пакета (свободные файлы сюда не входят — их даёт [`Vfs::loose`]).
    pub fn entry(&self, path: &str) -> Option<(&Pkg, &crate::Entry)> {
        let &(pi, ei) = self.index.get(&key(path))?;
        let p = &self.pkgs[pi];
        Some((p, &p.entries()[ei]))
    }

    /// Содержимое файла: свободный файл на диске, иначе пакет.
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        if let Some(f) = self.loose(path) {
            return std::fs::read(&f).map_err(|source| Error::Io { path: f, source });
        }
        let (p, e) = self
            .entry(path)
            .ok_or_else(|| Error::NotFound(path.to_string()))?;
        p.read(e)
    }

    /// Пути (в исходном регистре) под префиксом `prefix` — в порядке ключей.
    pub fn list<'a>(&'a self, prefix: &str) -> impl Iterator<Item = &'a str> + 'a {
        let k = key(prefix);
        self.index
            .range(k.clone()..)
            .take_while(move |(kk, _)| kk.starts_with(&k))
            .map(|(_, &(pi, ei))| self.pkgs[pi].entries()[ei].path.as_str())
    }
}
