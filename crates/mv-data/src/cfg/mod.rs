//! Файлы настроек `CFG\*.dat`.
//!
//! - Оболочка форматов A и B: внешний заголовок с длиной и суммой, CRC-32, шифр XOR с гаммой ГПСЧ Лемера,
//!   сжатие ZL01 — [`decrypt`], [`open_shell`], обратно — [`encode`], [`seal`].
//! - Формат A — `Main.dat`, `<Lang>\Lang.dat`: дерево блоков и параметров [`BlockPar`], поиск по пути
//!   `Data.SE.Star.03.Image`, `Data.GalaxyStar.:19`.
//! - Формат B — `CacheData.dat`: каталог «ключ ресурса → путь» [`ResCache`].
//! - Цепочка «имя графики → ключ `Bm.*` → путь в пакетах» — [`resolve_graphic`], [`resolve_graphic_param`].
//! - Слои модов — [`load_layers`], [`load_cache_layers`], всё вместе — [`Cfg::load`].
//!
//! Формат C здесь не разбирается: его читает `MatrixGame.dll`.

mod bin;
mod blockpar;
mod rules;
pub use rules::{load_rules, parse_rules, rule_layers};
mod rescache;
mod resolve;
mod shell;
mod spaceimg;

mod text;
pub use text::{mod_names, parse_text};

pub use blockpar::{BlockPar, Item, KIND_BLOCK, KIND_PARAM, Stats, Value, dump, flatten};
pub use rescache::{KIND_DIR, KIND_FILE, ResCache, ResItem, ResValue, dump_cache};
pub use resolve::{
    ResRef, Resolved, parse_res_ref, resolve_graphic, resolve_graphic_param, resolve_key,
    resolve_param, to_vfs_path,
};
pub use shell::{
    Crc32, K1, K2, KSEED_A, KSEED_B, Kind, Lehmer, Shell, ZL01, crc32, decrypt, encode, is_zl01,
    open_shell, outer_sum, seal, unzl01, xor_keystream, zl01,
};
pub use spaceimg::{SpaceImgTemplate, space_img_path, space_img_template};

use crate::{Error, Install, Result};
use std::path::Path;

/// Груз файла с диска: прочитать, снять оболочку ключом `kind`, распаковать ZL01. Путь — в тексте ошибки.
pub fn read_payload(path: &Path, kind: Kind) -> Result<Vec<u8>> {
    let bytes = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    decrypt(&bytes, kind).map_err(|e| Error::Other(format!("{}: {e}", path.display())))
}

/// Дерево формата A из файла (`Main.dat`, `Lang.dat`).
pub fn load_blockpar(path: &Path) -> Result<BlockPar> {
    BlockPar::parse(&read_payload(path, Kind::BlockPar)?)
        .map_err(|e| Error::Other(format!("{}: {e}", path.display())))
}

/// Каталог формата B из файла (`CacheData.dat`).
pub fn load_cache(path: &Path) -> Result<ResCache> {
    ResCache::parse(&read_payload(path, Kind::Cache)?)
        .map_err(|e| Error::Other(format!("{}: {e}", path.display())))
}

/// Дерево формата A `CFG\<rel>` (`Main.dat`, `Rus\Lang.dat`) со слоями модов: база, затем `CFG\<rel>` активных
/// модов по порядку, каждый — [`BlockPar::merge`] поверх предыдущего; у `Main.dat` блок `Music` затем заменяет
/// файл [`MUSIC_CHANGE`]. Нет ни одного слоя — `NotFound`.
pub fn load_layers(inst: &Install, rel: &str) -> Result<BlockPar> {
    if Kind::from_file_name(rel) == Kind::Cache {
        return Err(Error::Other(format!(
            "CFG\\{rel} — формат B, его читает load_cache_layers"
        )));
    }
    let mut layers = inst.cfg_layers(rel).into_iter();
    let first = layers
        .next()
        .ok_or_else(|| Error::NotFound(format!("CFG\\{rel}")))?;
    let mut tree = load_blockpar(&first)?;
    for p in layers {
        tree.merge(load_blockpar(&p)?);
    }
    if rel.eq_ignore_ascii_case("Main.dat") {
        music_change(&inst.dir, &mut tree);
    }
    Ok(tree)
}

/// Файл музыки в корне игры: действует при любом наборе модов.
const MUSIC_CHANGE: &str = "MusicChange.txt";

/// Блок `Music` дерева `Main.dat`, уже сложенного с модами, очищается и заполняется файлом [`MUSIC_CHANGE`] целиком;
/// файла нет — остаётся как был.
fn music_change(dir: &Path, main: &mut BlockPar) {
    let near = |name: &str| {
        let bytes = std::fs::read(crate::ci_path(dir, name)).ok()?;
        Some(crate::install::decode_text(&bytes))
    };
    let Some(text) = near(MUSIC_CHANGE) else {
        return;
    };
    if !(main.items.iter()).any(|it| it.name == "Music" && it.value.as_block().is_some()) {
        main.insert(Item::block("Music", BlockPar::new(true)));
    }
    let music = (main.items.iter_mut())
        .filter(|it| it.name == "Music")
        .find_map(|it| match &mut it.value {
            Value::Block(b) => Some(b),
            Value::Param(_) => None,
        });
    if let Some(music) = music {
        music.items.clear();
        music.append(parse_text(&text, &near));
    }
}

/// `CFG\CacheData.dat` со слоями модов. Дополнение из `Lang.dat` — отдельно,
/// [`ResCache::add_planet_quest`] (его делает [`Cfg::load`]).
pub fn load_cache_layers(inst: &Install) -> Result<ResCache> {
    let mut layers = inst.cfg_layers("CacheData.dat").into_iter();
    let first = layers
        .next()
        .ok_or_else(|| Error::NotFound("CFG\\CacheData.dat".into()))?;
    let mut cache = load_cache(&first)?;
    for p in layers {
        cache.merge(load_cache(&p)?);
    }
    Ok(cache)
}

/// Все три файла настроек установки, как их видит игра после загрузки.
#[derive(Clone, Debug)]
pub struct Cfg {
    /// `CFG\Main.dat` с модами.
    pub main: BlockPar,
    /// `CFG\<Lang>\Lang.dat` с модами.
    pub lang: BlockPar,
    /// `CFG\CacheData.dat` с модами и с дополнением `PlanetQuest` из `lang`.
    pub cache: ResCache,
    pub base: Option<ResCache>,
}

impl Cfg {
    /// Язык — [`Install::lang`] (`Rus`); без него — ошибка.
    pub fn load(inst: &Install) -> Result<Self> {
        let lang_dir = inst.lang.as_deref().ok_or_else(|| {
            Error::Other(format!(
                "{}: язык установки не найден — не знаю, где Lang.dat",
                inst.dir.display()
            ))
        })?;
        let main = load_layers(inst, "Main.dat")?;
        let lang = load_layers(inst, &format!("{lang_dir}\\Lang.dat"))?;
        let mut cache = load_cache_layers(inst)?;
        cache.add_planet_quest(&lang);
        let layers = inst.cfg_layers("CacheData.dat");
        let base = (layers.len() > 1)
            .then(|| load_cache(&layers[0]).ok())
            .flatten();
        Ok(Self {
            main,
            lang,
            cache,
            base,
        })
    }

    /// [`resolve_graphic`] по этим файлам.
    pub fn graphic(&self, name: &str) -> Option<String> {
        resolve_graphic(&self.main, &self.cache, name)
    }
}
