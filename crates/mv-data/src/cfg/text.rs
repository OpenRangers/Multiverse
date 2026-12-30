use super::{BlockPar, Item};
use crate::Install;
use std::collections::BTreeMap;

/// Дерево из текста. `Имя {` … `}` — блок (знак `~` в конце имени — неупорядоченный), `Имя=значение` — параметр, всё от
/// `//` — комментарий, прочие строки пропускаются. `file` читает вложенный файл записи `Имя=<файл> {`.
pub fn parse_text(src: &str, file: &dyn Fn(&str) -> Option<String>) -> BlockPar {
    /// Открытый блок: имя, содержимое, вложенный файл.
    struct Open {
        name: String,
        block: BlockPar,
        file: Option<String>,
    }
    let edge = [' ', '\t'];
    let mut root = BlockPar::new(true);
    let mut stack: Vec<Open> = Vec::new();
    for line in src.trim_start_matches('\u{feff}').lines() {
        let line = line.split("//").next().unwrap_or("");
        let mut rest = line.trim_matches(edge);
        while let Some((head, tail)) = rest.split_once('{') {
            let head = head.trim_matches(edge);
            let sorted = !head.ends_with('~');
            let head = head
                .strip_suffix(['^', '~'])
                .unwrap_or(head)
                .trim_matches(edge);
            let (name, file) = match head.split_once('=') {
                Some((name, file)) => (name, Some(file.trim_matches(edge).to_string())),
                None => (head, None),
            };
            stack.push(Open {
                name: name.trim_matches(edge).to_string(),
                block: BlockPar::new(sorted),
                file,
            });
            rest = tail.trim_matches(edge);
        }
        if rest.contains('}') {
            // Остаток строки пропадает, до скобки и после. Лишняя скобка конца блока не открывает и не закрывает.
            let Some(mut open) = stack.pop() else {
                continue;
            };
            if let Some(text) = open.file.as_deref().and_then(file) {
                // Второй раз вложенный файл не вкладывает: круг ссылок не повесит чтение.
                open.block.append(parse_text(&text, &|_| None));
            }
            let up = stack.last_mut().map_or(&mut root, |o| &mut o.block);
            up.insert(Item::block(open.name, open.block));
        } else if let Some((name, value)) = rest.split_once('=') {
            let up = stack.last_mut().map_or(&mut root, |o| &mut o.block);
            up.insert(Item::param(name.trim_matches(edge), value));
        }
    }
    root
}

fn names(inst: &Install, file: &str) -> BTreeMap<String, Vec<String>> {
    let mods = crate::install::mods_dir(&inst.dir);
    let read = |name: &str| {
        let bytes = std::fs::read(crate::ci_path(&mods, name)).ok()?;
        Some(crate::install::decode_text(&bytes))
    };
    let mut out = BTreeMap::new();
    if let Some(text) = read(file) {
        // Вложенные файлы игра ищет от своей папки.
        let near = |name: &str| {
            let bytes = std::fs::read(crate::ci_path(&inst.dir, name)).ok()?;
            Some(crate::install::decode_text(&bytes))
        };
        crate::sav::name_lists(&parse_text(&text, &near), "", &mut out);
    }
    out
}

pub fn mod_names(inst: &Install) -> (BTreeMap<String, Vec<String>>, BTreeMap<String, Vec<String>>) {
    (names(inst, "ShipName.txt"), names(inst, "RuinName.txt"))
}
