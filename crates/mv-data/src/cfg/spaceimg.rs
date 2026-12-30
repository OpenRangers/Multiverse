//! Шаблоны сохранённых образов космоса: блок `Data.SpaceImg`.
//!
//! Сейв хранит у фонового образа **номер шаблона** — порядковый номер параметра в блоке `Data.SpaceImg` в порядке
//! хранения блока (блок отсортирован по имени; повторяющиеся имена идут подряд). Запись шаблона — `<вес>,<ключ>`,
//! ключ `Bm.Garbage.<NN>_<MM>_<KK>` даёт файл `.gai` через CacheData.

use super::blockpar::BlockPar;
use super::rescache::ResCache;
use super::resolve::{resolve_key, to_vfs_path};

/// Один шаблон образа.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceImgTemplate {
    /// Имя параметра блока — вид образа (`305`, `1005`).
    pub kind: String,
    /// Номер повтора этого имени в блоке (`305:1` — второй).
    pub nth: usize,
    /// Вес выбора внутри вида (для сохранённых образов не нужен).
    pub weight: u32,
    /// Ключ ресурса (`Bm.Garbage.03_03_01`).
    pub key: String,
}

/// Шаблон по номеру из сейва; `None`, если блока нет, номер вне блока или параметр — не `<вес>,<ключ>`.
pub fn space_img_template(main: &BlockPar, index: i32) -> Option<SpaceImgTemplate> {
    let table = main.block("Data.SpaceImg")?;
    let index = usize::try_from(index).ok()?;
    let item = table.items.get(index)?;
    let nth = table.items[..index]
        .iter()
        .filter(|it| it.name == item.name)
        .count();
    let (weight, key) = item.value.as_param()?.split_once(',')?;
    Some(SpaceImgTemplate {
        kind: item.name.clone(),
        nth,
        weight: weight.trim().parse().unwrap_or(1),
        key: key.trim().to_string(),
    })
}

/// Шаблон и путь файла образа в пакетах (для [`crate::Vfs`]).
pub fn space_img_path(
    main: &BlockPar,
    cache: &ResCache,
    index: i32,
) -> Option<(SpaceImgTemplate, String)> {
    let t = space_img_template(main, index)?;
    let path = to_vfs_path(&resolve_key(cache, &t.key)?);
    Some((t, path))
}
