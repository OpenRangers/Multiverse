//! Цепочка «имя графики → ключ CacheData → путь файла в пакетах».
//!
//! Имена `Ship.Fei.Ranger`, `Star.03`, `Planet.000` — не ключи CacheData, а описания графики в `Main.dat`, блок
//! `Data.SE.<имя>`. Параметр описания (`Image`, `ImageS`, `Anim`, `ImageMap`, `2ImageP`, `Cloud0`, …) хранит ключ
//! CacheData, перед которым может стоять вид загрузки (`GI,`, `Alpha,`, `GAI,`) или число (`1.50,` у облаков).
//! Ключ даёт путь (`data\Star\star03.gi`), путь ищется в пакетах без учёта регистра от корня пакета — то
//! есть это путь [`crate::Vfs`] с `/` вместо `\`.

use super::blockpar::BlockPar;
use super::rescache::ResCache;

/// Ссылка на ресурс в значении параметра: `[приставка,]ключ`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResRef<'a> {
    /// Всё до последней запятой: вид загрузки (`GI`, `Alpha`, `GAI`, `Bitmap`, `Trans`, `Sound`, `PlanetTempl`) или
    /// число (`1.50` у `CloudN`).
    pub prefix: Option<&'a str>,
    /// Ключ CacheData (`Bm.Star.03`).
    pub key: &'a str,
}

/// Разбор значения `GI,Bm.Star.03` → приставка `GI`, ключ `Bm.Star.03`. Ключ — после последней запятой: в ключах
/// CacheData запятых нет.
pub fn parse_res_ref(value: &str) -> ResRef<'_> {
    match value.rsplit_once(',') {
        Some((prefix, key)) => ResRef {
            prefix: Some(prefix),
            key,
        },
        None => ResRef {
            prefix: None,
            key: value,
        },
    }
}

/// Путь CacheData (`data\Star\star03.gi`) как путь [`crate::Vfs`] (`data/Star/star03.gi`); регистр — как в
/// CacheData, Vfs ищет без учёта регистра.
pub fn to_vfs_path(cache_path: &str) -> String {
    cache_path.replace('\\', "/")
}

/// Разрешённая ссылка со всеми промежуточными звеньями.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// Путь параметра в `Main.dat`: `Data.SE.Star.03.Image`.
    pub param: String,
    /// Значение параметра как есть: `GI,Bm.Star.03`.
    pub value: String,
    /// Приставка перед ключом: `GI`.
    pub prefix: Option<String>,
    /// Ключ CacheData: `Bm.Star.03`.
    pub key: String,
    /// Путь из CacheData как есть: `data\Star\star03.gi`; `None` — ключа в CacheData нет.
    pub path: Option<String>,
}

impl Resolved {
    /// Путь для [`crate::Vfs`]: `data/Star/star03.gi`. Есть ли файл в пакетах, решает Vfs.
    pub fn vfs_path(&self) -> Option<String> {
        self.path.as_deref().map(to_vfs_path)
    }
}

/// Путь Vfs по ключу CacheData, который код собирает сам.
pub fn resolve_key(cache: &ResCache, key: &str) -> Option<String> {
    cache.get(key).map(to_vfs_path)
}

/// Любой параметр `Main.dat` со ссылкой на ресурс (`Data.Race.Emblem.2Fei`). `None` — параметра нет или по пути
/// блок (у кораблей `Anim` — блок кадров, у звёзд — параметр).
pub fn resolve_param(main: &BlockPar, cache: &ResCache, param: &str) -> Option<Resolved> {
    let value = main.get(param)?;
    let r = parse_res_ref(value);
    Some(Resolved {
        param: param.to_string(),
        value: value.to_string(),
        prefix: r.prefix.map(str::to_string),
        key: r.key.to_string(),
        path: cache.get(r.key).map(str::to_string),
    })
}

/// Параметр `param` описания графики `name`: `Data.SE.<name>.<param>`.
pub fn resolve_graphic_param(
    main: &BlockPar,
    cache: &ResCache,
    name: &str,
    param: &str,
) -> Option<Resolved> {
    resolve_param(main, cache, &format!("Data.SE.{name}.{param}"))
}

/// Основная картинка описания графики (параметр `Image`) — путь Vfs: `Ship.Fei.Ranger` → `data/Ship/FeiR.hai`,
/// `Star.03` → `data/Star/star03.gi`, `Planet.000` → `data/Planet2/120/01x120.psd`. Промежуточный ключ (`Bm.*`) —
/// через [`resolve_graphic_param`].
pub fn resolve_graphic(main: &BlockPar, cache: &ResCache, name: &str) -> Option<String> {
    resolve_graphic_param(main, cache, name, "Image")?.vfs_path()
}
