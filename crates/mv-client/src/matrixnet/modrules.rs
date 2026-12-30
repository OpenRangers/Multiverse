//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.

use std::path::{Path, PathBuf};

/// Начальное число FNV-1a.
pub const FNV0: u32 = 2_166_136_261;
/// Файлов мода в штампе не больше; глубина папок.
pub const MAX_FILES: usize = 16_384;
const MAX_DEPTH: usize = 16;

/// Карточка мода (`ModuleInfo.txt`): папка, название, описание, зависимости, конфликты, приоритет.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModCard {
    pub name: String,
    /// `Name=` карточки, иначе имя папки.
    pub title: String,
    /// `SmallDescription=` без тегов и `|`.
    pub desc: String,
    /// `Dependence=`: голые имена модов.
    pub deps: Vec<String>,
    /// `Conflict=`.
    pub conflicts: Vec<String>,
    pub priority: i32,
}

impl Default for ModCard {
    fn default() -> Self {
        Self {
            name: String::new(),
            title: String::new(),
            desc: String::new(),
            deps: vec![],
            conflicts: vec![],
            priority: 7,
        }
    }
}

/// sha256 списка файлов мода словами библиотеки (`ListSha`): строки `LIBMODF`/`LIBMODP` через перевод строки, UTF-8.
pub fn list_sha(lines: &[String]) -> String {
    super::mapfile::sha256_hex(lines.join("\n").as_bytes())
}

/// Нижний регистр только для A–Z (`Lower`): так считает движок.
pub fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

/// Имя мода в строке лобби — с `/`, на диске и у движка — с `\`.
pub fn wire(name: &str) -> String {
    name.replace('\\', "/")
}

pub fn local(wire: &str) -> String {
    wire.replace('/', "\\")
}

/// `Раздел\Мод`: две простые части, ничего, что не унесёт строка лобби или шапка записи (`NameSafe`).
pub fn name_safe(name: &str) -> bool {
    let l = local(name);
    let p: Vec<&str> = l.split('\\').collect();
    p.len() == 2
        && p.iter().all(|s| {
            !s.is_empty()
                && s.chars().count() <= 60
                && !s.starts_with('.')
                && !s.contains("..")
                && s.chars()
                    .all(|c| c > ' ' && c <= '~' && !"\\/:*?\"<>|,;=@".contains(c))
        })
}

/// Файл, который только видно или слышно (`FLModVisualFile`); путь в нижнем регистре, части через `\`.
pub fn visual_file(rel: &str) -> bool {
    const EXT: [&str; 8] = [
        ".png", ".dds", ".jpg", ".jpeg", ".bmp", ".tga", ".wav", ".ogg",
    ];
    if EXT.iter().any(|e| rel.ends_with(e)) {
        return true;
    }
    if rel == "moduleinfo.txt" || rel.starts_with("data\\maps\\") {
        return true;
    }
    rel.starts_with("cfg\\") && (rel.ends_with("\\lang.dat") || rel.ends_with("\\iface.txt"))
}

/// Файлы мода: путь в нижнем регистре через `\` → файл, в порядке штампа (кодовые единицы UTF-16, как `CompareOrdinal`).
pub fn files(mod_dir: &Path) -> Vec<(String, PathBuf)> {
    let mut all = vec![];
    walk(mod_dir, "", 0, &mut all);
    all.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    all.truncate(MAX_FILES);
    all
}

fn walk(dir: &Path, rel: &str, depth: usize, out: &mut Vec<(String, PathBuf)>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut dirs = vec![];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        match e.file_type() {
            Ok(t) if t.is_dir() => dirs.push((name, e.path())),
            Ok(_) => out.push((lower(&format!("{rel}{name}")), e.path())),
            Err(_) => {}
        }
    }
    for (name, p) in dirs {
        walk(&p, &format!("{rel}{name}\\"), depth + 1, out);
    }
}

fn fnv(h: u32, b: u8) -> u32 {
    (h ^ u32::from(b)).wrapping_mul(16_777_619)
}

/// Строка в штамп: A–Z в нижнем регистре, UTF-16LE и два нулевых байта.
fn wide(mut h: u32, s: &str) -> u32 {
    for c in lower(s).encode_utf16() {
        h = fnv(h, (c & 0xFF) as u8);
        h = fnv(h, (c >> 8) as u8);
    }
    fnv(fnv(h, 0), 0)
}

/// Часть штампа одного мода (`FLModFoldOne`): имя, затем каждый считаемый файл — путь, длина (32 бита, младший байт
/// первым), байты; мода без папки нет — штамп как был.
pub fn fold_one(mut h: u32, root: &Path, name: &str) -> u32 {
    let name = local(name);
    let mut dir = root.join("Mods");
    for p in name.split('\\') {
        dir.push(p);
    }
    if !dir.is_dir() {
        return h;
    }
    h = wide(h, &name);
    for (rel, path) in files(&dir) {
        if visual_file(&rel) {
            continue;
        }
        let Ok(d) = std::fs::read(&path) else {
            continue;
        };
        h = wide(h, &rel);
        for b in (d.len() as u32).to_le_bytes() {
            h = fnv(h, b);
        }
        for &b in &d {
            h = fnv(h, b);
        }
    }
    h
}

pub fn fold(mut h: u32, root: &Path, mods: &[String]) -> u32 {
    for m in mods {
        h = fold_one(h, root, m);
    }
    h
}

/// Отпечаток мода: его часть штампа от начального числа FNV, восемь шестнадцатеричных прописью.
pub fn print(root: &Path, name: &str) -> String {
    format!("{:08X}", fold_one(FNV0, root, name))
}

pub fn stamp_with(exe_hex: &str, root: &Path, mods: &[String]) -> String {
    match u32::from_str_radix(exe_hex, 16) {
        Ok(h) => format!("{:08X}", fold(h, root, mods)),
        Err(_) => String::new(),
    }
}

// ---- скины -------------------------------------------------------------

/// Список `FLModLook`: блок или значение, которые скин даёт целиком; шаг `*` — блок любого имени (оружие
/// `WeaponsConfig`); `*` вместо пути — весь файл.
const LOOK: [(&str, &str); 15] = [
    ("data.txt", "camera"),
    ("data.txt", "sky"),
    ("data.txt", "weaponsconfig\\*\\gunflash"),
    ("data.txt", "weaponsconfig\\*\\contrail"),
    ("data.txt", "weaponsconfig\\*\\groundhit"),
    ("data.txt", "weaponsconfig\\*\\waterhit"),
    ("data.txt", "weaponsconfig\\*\\particleflame"),
    ("data.txt", "weaponsconfig\\*\\stunanimation"),
    (
        "data.txt",
        "weaponsconfig\\*\\mapobjectsignition\\animationsprites",
    ),
    ("cache.txt", "map\\textures\\sky"),
    ("cache.txt", "map\\textures\\water"),
    ("cache.txt", "map\\textures\\terrain"),
    ("cache.txt", "interface"),
    ("cache.txt", "sprites"),
    ("iface.txt", "*"),
];

/// 2 — блок, который скин даёт целиком; 1 — на пути к такому; 0 — ни то ни другое (`LookAt`).
pub fn look_at(file: &str, path: &str) -> i32 {
    let mut best = 0;
    let lp = lower(path);
    let p: Vec<&str> = lp.split('\\').collect();
    let file = lower(file);
    for (f, k) in LOOK {
        if f != file {
            continue;
        }
        if k == "*" {
            return 2;
        }
        let q: Vec<&str> = k.split('\\').collect();
        let mut i = 0;
        while i < p.len() && i < q.len() && (q[i] == "*" || q[i] == p[i]) {
            i += 1;
        }
        if i == p.len() && i == q.len() {
            return 2;
        }
        if i == p.len() {
            best = 1;
        }
    }
    best
}

/// Конфиг скина: `cfg\<язык>\robots\<data|cache>.txt` или `cfg\robots\…`; вид файла (`LookConfig`).
pub fn look_config(rel: &str) -> Option<&'static str> {
    let p: Vec<&str> = rel.split('\\').collect();
    if p[0] != "cfg" || (p.len() != 4 && p.len() != 3) || p[p.len() - 2] != "robots" {
        return None;
    }
    match p[p.len() - 1] {
        "data.txt" => Some("data.txt"),
        "cache.txt" => Some("cache.txt"),
        _ => None,
    }
}

/// Текст конфига: `FF FE` — UTF-16LE, иначе байт за знак, всё вне ASCII — `?` (`Decode`).
fn decode(d: &[u8]) -> String {
    if d.len() >= 2 && d[0] == 0xFF && d[1] == 0xFE {
        let u: Vec<u16> = d[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&u);
    }
    d.iter()
        .map(|&b| if b < 128 { b as char } else { '?' })
        .collect()
}

/// Каждый блок файла — тот, что скин может дать (или на пути к нему), и ни одного значения вне их (`LookFile`).
/// Грубое чтение грамматики движка, в сомнении — «нет»: движок сам берёт у скина только эти блоки.
pub fn look_file(data: &[u8], file: &str) -> bool {
    let mut path: Vec<String> = vec![];
    let mut whole: isize = -1;
    let trim = |s: &str| s.trim_matches(|c| c == ' ' || c == '\t').to_string();
    for raw in decode(data).split('\n') {
        let mut line = raw.to_string();
        if let Some(com) = line.find("//") {
            line.truncate(com);
        }
        line = line
            .trim_matches(|c| c == ' ' || c == '\t' || c == '\r')
            .to_string();
        while !line.is_empty() {
            if line.starts_with('}') {
                if path.is_empty() {
                    return false;
                }
                path.pop();
                if whole >= path.len() as isize {
                    whole = -1;
                }
                line = trim(&line[1..]);
                continue;
            }
            let br = line.find('{');
            let eq = line.find('=');
            if let Some(br) = br
                && (eq.is_none_or(|e| e > br) || whole >= 0)
            {
                let head = trim(&line[..br]);
                if head.contains('=') && whole < 0 {
                    return false;
                }
                let name = match head.find([' ', '\t', '!', '=']) {
                    Some(cut) => head[..cut].to_string(),
                    None => head.clone(),
                };
                let rest = trim(&line[br + 1..]);
                if whole < 0 {
                    let at = if path.is_empty() {
                        name.clone()
                    } else {
                        format!("{}\\{name}", path.join("\\"))
                    };
                    let k = look_at(file, &at);
                    if k == 0 {
                        return false;
                    }
                    if k == 2 {
                        whole = path.len() as isize;
                    }
                }
                if let Some(after) = rest.strip_prefix('}') {
                    if whole == path.len() as isize {
                        whole = -1;
                    }
                    line = trim(after);
                    continue;
                }
                path.push(name);
                line = rest;
                continue;
            }
            if whole < 0 {
                let Some(eq) = eq.filter(|&e| e > 0) else {
                    return false;
                };
                if br.is_some() {
                    return false;
                }
                let key = trim(&line[..eq]);
                let at = if path.is_empty() {
                    key
                } else {
                    format!("{}\\{key}", path.join("\\"))
                };
                if look_at(file, &at) != 2 {
                    return false;
                }
            }
            break;
        }
    }
    path.is_empty()
}

/// Скин (`IsSkin`): ни одного считаемого файла, кроме конфигов, и в них — только оформление; мод с картой
/// (`data\maps\*.cmap`) скином не бывает. Файл — путь и чтение его байтов (`None` — файл только назван).
pub fn is_skin<'a>(
    files: impl IntoIterator<Item = (String, Option<Box<dyn Fn() -> Option<Vec<u8>> + 'a>>)>,
) -> bool {
    let mut any = false;
    for (rel, read) in files {
        any = true;
        if rel.starts_with("data\\maps\\") && rel.ends_with(".cmap") {
            return false;
        }
        if visual_file(&rel) {
            continue;
        }
        let Some(kind) = look_config(&rel) else {
            return false;
        };
        let Some(d) = read.and_then(|r| r()) else {
            return false;
        };
        if !look_file(&d, kind) {
            return false;
        }
    }
    any
}

/// Скин ли мод на диске.
pub fn is_skin_dir(mod_dir: &Path) -> bool {
    is_skin(files(mod_dir).into_iter().map(|(rel, p)| {
        let read: Box<dyn Fn() -> Option<Vec<u8>>> = Box::new(move || std::fs::read(&p).ok());
        (rel, Some(read))
    }))
}

// ---- карточка и порядок -------------------------------------------------

/// Карточка мода из `ModuleInfo.txt` (`Card`): UTF-16 с меткой, UTF-8 с меткой, UTF-8 без неё; иначе ANSI, буквы вне
/// ASCII не читаются.
pub fn card(info: Option<&[u8]>, name: &str) -> ModCard {
    let name = local(name);
    let mut c = ModCard {
        title: name.rsplit('\\').next().unwrap_or(&name).to_string(),
        name,
        ..ModCard::default()
    };
    let Some(info) = info else {
        return c;
    };
    let text = if info.len() >= 2 && info[0] == 0xFF && info[1] == 0xFE {
        decode(info)
    } else if info.len() >= 3 && info[..3] == [0xEF, 0xBB, 0xBF] {
        String::from_utf8_lossy(&info[3..]).into_owned()
    } else {
        String::from_utf8(info.to_vec()).unwrap_or_else(|_| decode(info))
    };
    for raw in text.split('\n') {
        let Some(eq) = raw.find('=').filter(|&e| e > 0) else {
            continue;
        };
        let k = raw[..eq].trim();
        let v = raw[eq + 1..].trim_matches(|c| c == ' ' || c == '\t' || c == '\r');
        match k {
            "Name" if !v.is_empty() => c.title = clean(v, 60),
            "SmallDescription" => c.desc = clean(v, 300),
            "Priority" => c.priority = v.parse().unwrap_or(c.priority),
            "Dependence" => c.deps = names(v),
            "Conflict" => c.conflicts = names(v),
            _ => {}
        }
    }
    c
}

fn names(v: &str) -> Vec<String> {
    v.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty() && t.chars().count() <= 60)
        .map(str::to_string)
        .collect()
}

/// Текст карточки для строки лобби (`Clean`): без тегов, `|`, `;` и управляющих знаков, не длиннее `max`.
pub fn clean(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut n = 0;
    let mut tag = false;
    for ch in s.chars() {
        if ch == '<' {
            tag = true;
            continue;
        }
        if tag {
            if ch == '>' {
                tag = false;
            }
            continue;
        }
        if ch < ' ' || ch == '|' || ch == ';' {
            continue;
        }
        out.push(ch);
        n += 1;
        if n >= max {
            break;
        }
    }
    out.trim().to_string()
}

/// Голое имя (`Dependence=PBEngine`) против полного (`PlanetaryBattles\PBEngine`) (`SameMod`).
pub fn same_mod(full: &str, bare: &str) -> bool {
    let f = local(full);
    let last = f.rsplit('\\').next().unwrap_or(&f);
    last.eq_ignore_ascii_case(bare) || f.eq_ignore_ascii_case(&local(bare))
}

/// Порядок загрузки набора, кто бы его ни выбрал (`Order`): мод — после тех, от кого зависит, дальше по `Priority=`,
/// дальше по имени. `card` — карточка мода по имени (нет — умолчания).
pub fn order(mods: &[String], card: &dyn Fn(&str) -> Option<ModCard>) -> Vec<String> {
    let mut left: Vec<String> = vec![];
    for m in mods {
        let l = local(m);
        if !left.iter().any(|x| x.eq_ignore_ascii_case(&l)) {
            left.push(l);
        }
    }
    let mut out = vec![];
    while !left.is_empty() {
        let mut best: Option<usize> = None;
        let mut best_pri = 0;
        let mut any_ready = false;
        for pass in 0..2 {
            if best.is_some() {
                break;
            }
            for (i, m) in left.iter().enumerate() {
                let c = card(m).unwrap_or(ModCard {
                    name: m.clone(),
                    ..ModCard::default()
                });
                let ready = pass == 1
                    || !c
                        .deps
                        .iter()
                        .any(|dep| left.iter().any(|o| o != m && same_mod(o, dep)));
                if !ready {
                    continue;
                }
                any_ready = true;
                let better = match best {
                    None => true,
                    Some(b) => {
                        c.priority < best_pri
                            || (c.priority == best_pri
                                && lower(m).encode_utf16().cmp(lower(&left[b]).encode_utf16())
                                    == std::cmp::Ordering::Less)
                    }
                };
                if better {
                    best = Some(i);
                    best_pri = c.priority;
                }
            }
        }
        let b = if !any_ready && best.is_none() {
            0
        } else {
            best.unwrap_or(0)
        };
        out.push(left.remove(b));
    }
    out
}
