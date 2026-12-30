//! Текстовый слой CFG/MVRules.txt. Установка и порядок слоёв
//! те же, что у Main.dat. Данные чисел и проверка диапазонов принадлежат миру.
use super::{BlockPar, Item};
use crate::{Error, Result};
use std::{collections::BTreeSet, path::Path};

/// Блоки Group { Key=value } или по одному Group.Key=value на строку.
pub fn parse_rules(src: &str) -> Result<BlockPar> {
    let mut root = BlockPar::new(false);
    let mut group = String::new();
    let mut seen = BTreeSet::new();
    let mut pending = None;
    for (n, line) in src.trim_start_matches('\u{feff}').lines().enumerate() {
        let error = |why: &str| {
            Error::Other(format!(
                "MVRules.txt, строка {} «{}» — {why}",
                n + 1,
                line.trim()
            ))
        };
        let clean = line.split("//").next().unwrap_or("").trim();
        if clean.starts_with('#') || clean.starts_with(';') || clean.is_empty() {
            continue;
        }
        let mut s = clean;
        while !s.is_empty() {
            if let Some(rest) = s.strip_prefix('}') {
                if group.is_empty() || pending.is_some() {
                    return Err(error("лишняя }"));
                }
                group.clear();
                s = rest.trim();
                continue;
            }
            let stop = s.find(['{', '}', '=']).unwrap_or(s.len());
            let name = s[..stop].trim();
            let rest = &s[stop..];
            if let Some(tail) = rest.strip_prefix('{') {
                if !group.is_empty() || (!name.is_empty() && pending.is_some()) {
                    return Err(error("ожидается один уровень групп"));
                }
                group = pending.take().unwrap_or_else(|| name.to_string());
                if group.is_empty() {
                    return Err(error("нужно имя группы"));
                }
                s = tail.trim();
                continue;
            }
            if rest.is_empty() && group.is_empty() && pending.is_none() {
                pending = Some(name.to_string());
                break;
            }
            let Some(value) = rest.strip_prefix('=') else {
                return Err(error("ожидается ключ=значение"));
            };
            if pending.is_some() || name.is_empty() {
                return Err(error("ожидается блок или ключ"));
            }
            let stop = value.find('}').unwrap_or(value.len());
            let val = value[..stop].trim();
            if val.contains(['=', '{']) {
                return Err(error("по одному ключу на строку"));
            }
            let full = if group.is_empty() {
                name.to_string()
            } else {
                format!("{group}.{name}")
            };
            if !seen.insert(full.clone()) {
                return Err(error(&format!("повтор ключа {full}")));
            }
            // Путь параметра уже полный. Так обе формы записи дают одинаковое дерево для merge.
            root.insert(Item::param(full, val));
            s = value[stop..].trim();
        }
    }
    if !group.is_empty() || pending.is_some() {
        return Err(Error::Other(
            "MVRules.txt — незакрытая группа или пропущен знак =".into(),
        ));
    }
    Ok(root)
}

pub fn load_rules(dir: &Path, mods: &[String]) -> Result<BlockPar> {
    let mut out = BlockPar::new(false);
    for (_, layer) in rule_layers(dir, mods)? {
        out.merge(layer);
    }
    Ok(out)
}

/// Сохраняем происхождение слоя для диагностики значений при запуске сервера.
/// Порядок тот же, что у Main.dat. Имена каталогов не сортируем.
pub fn rule_layers(dir: &Path, mods: &[String]) -> Result<Vec<(std::path::PathBuf, BlockPar)>> {
    let mut out = Vec::new();
    for path in crate::install::cfg_paths(dir, mods, "MVRules.txt") {
        let bytes =
            std::fs::read(&path).map_err(|e| Error::Other(format!("{} — {e}", path.display())))?;
        let src = std::str::from_utf8(&bytes)
            .map(str::to_owned)
            .unwrap_or_else(|_| crate::install::decode_text(&bytes));
        let layer =
            parse_rules(&src).map_err(|e| Error::Other(format!("{} — {e}", path.display())))?;
        out.push((path, layer));
    }
    Ok(out)
}
