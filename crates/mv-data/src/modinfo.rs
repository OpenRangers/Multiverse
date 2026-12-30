use std::path::Path;

/// Откуда моды наших библиотек — сервера и MatrixNet: сборка Space Rangers Universe и обновление к ней.
pub const SOURCES: [(&str, &str); 2] = [
    ("Space Rangers Universe 18.09.26", "сборка модов сообщества"),
    ("Space Rangers Universe - Update", "сборка модов сообщества"),
];

const SRU_MODS: &str = include_str!("sru_mods.txt");

pub fn from_sru(name: &str) -> bool {
    let name = name.replace('/', "\\");
    SRU_MODS.lines().any(|l| {
        l.eq_ignore_ascii_case(&name)
            || l.rsplit('\\')
                .next()
                .is_some_and(|n| n.eq_ignore_ascii_case(&name))
    })
}

/// Источник мода строками его описания: каждая ссылка — своей строкой.
pub fn sources_text() -> String {
    let mut s = String::from("Источник:");
    for (what, url) in SOURCES {
        s.push_str(&format!("\n{what}\n{url}"));
    }
    s
}

/// Мод.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mod {
    pub path: String,
    /// ID (`Name`); пусто — в списке `[путь]`.
    pub name: String,
    pub section: String,
    pub small: String,
    pub full: String,
    pub author: String,
    pub deps: Vec<String>,
    pub conflicts: Vec<String>,
    pub priority: i32,
    /// Выбран в `ModCFG.txt`, но папки или ресурсов нет.
    pub missing: bool,
    /// Без перевода на язык игры.
    pub foreign: bool,
}

/// Текстовый файл игры: UTF-16 с меткой, UTF-8 с меткой или ANSI.
pub fn read_text(d: &[u8]) -> String {
    if let Some(r) = d.strip_prefix(&[0xFF, 0xFE]) {
        let u: Vec<u16> = r
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&u);
    }
    if let Some(r) = d.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(r).into_owned();
    }
    encoding_rs::WINDOWS_1251.decode(d).0.into_owned()
}

/// Значения ключа по порядку.
pub fn values<'a>(text: &'a str, key: &str) -> Vec<&'a str> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| k.trim().eq_ignore_ascii_case(key))
        .map(|(_, v)| v.trim_end_matches('\r'))
        .collect()
}

/// Ключ с вариантом языка (`SectionEng` важнее `Section`), строки — через перевод строки.
pub fn field(text: &str, key: &str, lang: &str) -> String {
    let own = values(text, &format!("{key}{lang}"));
    let v = if own.is_empty() {
        values(text, key)
    } else {
        own
    };
    v.join("\n")
}

fn list(s: &str) -> Vec<String> {
    s.split(',')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

/// Мод планетарных боёв, на который ссылаются оба набора КР2 сборки SRU. В библиотеке хаба его нет — он у MatrixNet, поэтому там зависимость от него выполнена.
pub fn battle_dep(name: &str) -> bool {
    matches!(name, "PBFirstPerson" | "PBSR2Balance")
}

/// Ресурсы папки: общие, текущего языка, другого языка.
fn resources(dir: &Path, lang: &str, lang_file: &str) -> (bool, bool, bool) {
    // Черта — прямая: на Linux (сервер хаба) `CFG\Main.dat` — имя файла, и мод без перевода на другой язык «пропадал».
    let has = |p: &str| crate::ci_path(dir, p).exists();
    let common = has("install.txt") || has("CFG/Main.dat") || has("CFG/CacheData.dat");
    let cur = has(&format!("install_{lang_file}.txt")) || has(&format!("CFG/{lang}/Lang.dat"));
    let mut other = false;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.filter_map(Result::ok) {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.starts_with("install_")
                && n.ends_with(".txt")
                && n.len() > 12
                && n != format!("install_{}.txt", lang_file.to_lowercase())
            {
                other = true;
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir(crate::ci_path(dir, "CFG")) {
        for e in rd.filter_map(Result::ok) {
            let n = e.file_name().to_string_lossy().into_owned();
            if !n.eq_ignore_ascii_case(lang) && crate::ci_path(&e.path(), "Lang.dat").exists() {
                other = true;
            }
        }
    }
    (common, cur, other)
}

/// Мод в папке `dir` (путь `rel`), если это мод.
pub fn read_mod(dir: &Path, rel: &str, lang: &str, lang_file: &str) -> Option<Mod> {
    let (common, cur, other) = resources(dir, lang, lang_file);
    let info = std::fs::read(crate::ci_path(dir, "ModuleInfo.txt"))
        .ok()
        .map(|d| read_text(&d));
    let no_normal = info.as_deref().is_some_and(|t| {
        t.lines()
            .any(|l| l.trim_start().starts_with("NoNormalResources"))
    });
    if !(common || cur || other || no_normal) {
        return None;
    }
    let Some(t) = info else {
        return Some(Mod {
            path: rel.into(),
            foreign: true,
            ..Mod::default()
        });
    };
    let mut m = mod_from_info(rel, &t, lang);
    if values(&t, "Languages").is_empty() {
        m.foreign = !cur && other;
    }
    Some(m)
}

/// Мод по тексту `ModuleInfo.txt` (мод сервера, который ещё не скачан): без перевода — если `Languages` есть и языка игры
/// в нём нет.
pub fn mod_from_info(rel: &str, t: &str, lang: &str) -> Mod {
    let foreign = values(t, "Languages")
        .first()
        .is_some_and(|l| !list(l).iter().any(|x| x.eq_ignore_ascii_case(lang)));
    Mod {
        path: rel.into(),
        name: field(t, "Name", lang),
        section: field(t, "Section", lang),
        small: field(t, "SmallDescription", lang),
        full: field(t, "FullDescription", lang),
        author: field(t, "Author", lang),
        deps: list(&field(t, "Dependence", lang)),
        conflicts: list(&field(t, "Conflict", lang)),
        priority: field(t, "Priority", lang)
            .bytes()
            .filter(u8::is_ascii_digit)
            .fold(0_i32, |n, b| {
                n.saturating_mul(10).saturating_add(i32::from(b - b'0'))
            }),
        missing: false,
        foreign,
    }
}

pub fn scan(mods: &Path, lang: &str, lang_file: &str) -> Vec<Mod> {
    fn walk(dir: &Path, rel: &str, lang: &str, lf: &str, out: &mut Vec<Mod>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut subs: Vec<_> = rd
            .filter_map(Result::ok)
            .filter(|e| e.path().is_dir())
            .collect();
        subs.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
        for e in subs {
            let name = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() {
                name
            } else {
                format!("{rel}\\{name}")
            };
            match read_mod(&e.path(), &r, lang, lf) {
                Some(m) => out.push(m),
                None => walk(&e.path(), &r, lang, lf, out),
            }
        }
    }
    let mut out = vec![];
    walk(mods, "", lang, lang_file, &mut out);
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Пути `CurrentMod=…`: `/` — как `\`, пробелы по краям частей отбрасываются.
pub fn current(text: &str) -> Vec<String> {
    values(text, "CurrentMod")
        .first()
        .map(|v| list(&v.replace('/', "\\")))
        .unwrap_or_default()
}
