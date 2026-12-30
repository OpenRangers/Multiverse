//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.

use super::kit::MapInfo;
use super::mapfile;
use super::wire;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Запись боя: файл, карта, сид, стороны людей, длина в тактах (сотые секунды), время файла (секунды Unix).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplayInfo {
    pub path: PathBuf,
    pub map_file: String,
    pub map_title: String,
    pub humans: String,
    pub seed: i32,
    pub ticks: i32,
    pub when: u64,
}

/// Ключ заголовка — целым словом с числом или списком чисел после `=` (`RecordKeys` лаунчера).
fn key_ok(k: &str, v: &str) -> bool {
    let num = |s: &str| {
        let s = s.strip_prefix('-').unwrap_or(s);
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
    };
    let list = |s: &str| {
        !s.is_empty()
            && s.split(',')
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    match k {
        "seed" | "ct" | "nm" => num(v),
        "humans" | "teams" | "sc" => list(v),
        _ => false,
    }
}

/// Слова заголовка записи (`ReadRecordHeader`, правило движка `FLRecordHeaderParse`): ключ считается только целым
/// словом с числом после `=`, повтор побеждает; карта — единственный свободный текст: в кавычках, когда в имени
/// пробел, а в старых записях без кавычек — до следующего ключа.
pub fn read_header(line: &str) -> BTreeMap<String, String> {
    let mut keys = BTreeMap::new();
    let mut in_map = false;
    let mut rest = line;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        // `слово="…"` — с закрывающей кавычкой.
        let w = rest
            .char_indices()
            .find(|&(_, c)| !(c.is_alphanumeric() || c == '_'))
            .map_or(rest.len(), |(i, _)| i);
        if w > 0
            && rest[w..].starts_with("=\"")
            && let Some(end) = rest[w + 2..].find('"')
        {
            keys.insert(rest[..w].to_string(), rest[w + 2..w + 2 + end].to_string());
            in_map = false;
            rest = &rest[w + 3 + end..];
            continue;
        }
        let n = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..n];
        rest = &rest[n..];
        let (k, v) = word
            .split_once('=')
            .filter(|(k, _)| !k.is_empty())
            .unwrap_or(("", ""));
        if key_ok(k, v) {
            keys.insert(k.to_string(), v.to_string());
            in_map = false;
        } else if k == "map" {
            keys.insert("map".into(), v.to_string());
            in_map = true;
        } else if in_map && let Some(m) = keys.get_mut("map") {
            m.push(' ');
            m.push_str(word);
        }
    }
    keys
}

/// Простое имя файла из пути записи (`Path.GetFileName`): после последней косой.
fn file_name(s: &str) -> &str {
    s.rsplit(['\\', '/']).next().unwrap_or(s)
}

/// Запись из текста (`ParseReplayHeader`): нет заголовка — `None`; название карты — из списка карт комплекта.
pub fn parse(path: &Path, text: &str, when: u64, maps: &[MapInfo]) -> Option<ReplayInfo> {
    let mut lines = text.lines();
    let header = lines.next()?.trim_start_matches('\u{feff}');
    if !header.starts_with("# matrixnet replay") {
        return None;
    }
    let keys = read_header(header);
    let last_c = lines.rfind(|l| l.starts_with("C "));
    let map_file = keys.get("map").cloned().unwrap_or_default();
    let base = file_name(&map_file);
    let map_title = maps
        .iter()
        .find(|m| m.file.eq_ignore_ascii_case(base))
        .map(|m| m.title.clone())
        .unwrap_or_else(|| {
            if map_file.is_empty() {
                "?".into()
            } else if mapfile::custom_map_name(base) {
                // Розданная своя карта — по имени, без дайджеста (как в списке своих карт).
                base[3..base.rfind('_').unwrap_or(base.len())].to_string()
            } else {
                base.to_string()
            }
        });
    Some(ReplayInfo {
        path: path.to_path_buf(),
        seed: keys.get("seed").and_then(|v| v.parse().ok()).unwrap_or(0),
        humans: keys.get("humans").cloned().unwrap_or_default(),
        ticks: last_c
            .and_then(|l| l.split(' ').nth(1))
            .and_then(|t| t.parse().ok())
            .unwrap_or(0),
        map_file,
        map_title,
        when,
    })
}

/// Папки записей: боёв Multiverse, лаунчера комплекта; и старое место — корень комплекта (только `mp_*.txt`).
pub fn dirs(ours: Option<PathBuf>, kit_root: &Path) -> Vec<(PathBuf, bool)> {
    let mut v = vec![];
    if let Some(o) = ours {
        v.push((o, false));
    }
    v.push((
        kit_root.join("FightsLab").join("out").join("replays"),
        false,
    ));
    v.push((kit_root.to_path_buf(), true));
    v
}

/// Все записи папок `dirs` (у папки с флагом — только `mp_*.txt`), свежие сверху (`FillReplayList`).
pub fn list(dirs: &[(PathBuf, bool)], maps: &[MapInfo]) -> Vec<ReplayInfo> {
    let mut seen: Vec<PathBuf> = vec![];
    let mut out = vec![];
    for (dir, only_mp) in dirs {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !name.ends_with(".txt") || (*only_mp && !name.starts_with("mp_")) {
                continue;
            }
            let p = e.path();
            let canon = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            if seen.contains(&canon) {
                continue;
            }
            seen.push(canon);
            let when = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            let Ok(bytes) = std::fs::read(&p) else {
                continue;
            };
            if let Some(r) = parse(&p, &String::from_utf8_lossy(&bytes), when, maps) {
                out.push(r);
            }
        }
    }
    out.sort_by(|a: &ReplayInfo, b: &ReplayInfo| b.when.cmp(&a.when).then(a.path.cmp(&b.path)));
    out
}

/// Длина боя словами (`FmtDur`): такты — сотые секунды, `м:сс`.
pub fn fmt_dur(ticks: i32) -> String {
    let sec = ticks.max(0) / 100;
    format!("{}:{:02}", sec / 60, sec % 60)
}

/// Ключи движку для просмотра (`WatchReplay`): глазами первого человека записи (иначе сторона 1 стоит без мозгов ИИ);
/// карта записи — только простое имя в папке карт.
pub fn watch_args(r: &ReplayInfo, out_dir: &Path) -> Result<Vec<String>, String> {
    if r.map_file.is_empty() {
        return Err("В записи нет карты — смотреть её нельзя.".into());
    }
    if !mapfile::map_name_safe(&r.map_file) {
        return Err("Запись ссылается на карту вне папки карт — смотреть её нельзя.".into());
    }
    let view: i32 = r
        .humans
        .split(',')
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut a: Vec<String> = vec![
        "-map".into(),
        r.map_file.clone(),
        "-seed".into(),
        r.seed.to_string(),
        "-replay".into(),
        r.path.display().to_string(),
    ];
    if (1..=4).contains(&view) {
        a.extend(["-side".into(), view.to_string()]);
    }
    a.extend([
        "-nobrief".into(),
        "-outdir".into(),
        out_dir.display().to_string(),
        "-planet".into(),
        wire::planet_arg(&r.map_title),
    ]);
    Ok(a)
}
