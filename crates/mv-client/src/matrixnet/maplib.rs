//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.

use super::kit::{GROUP_CLOUD, MapInfo};
use super::mapfile;
use super::modlib::{Kind, ModLib, part_ok};
use super::mods::Mods;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Предел карты, арта и миниатюры (`CloudMapMax`, `CloudArtMax`, `CloudThumbMax`).
pub const MAP_MAX: i64 = 32 << 20;
pub const ART_MAX: i64 = 16 << 20;
pub const THUMB_MAX: i64 = 256 << 10;

/// Карта списка библиотеки (`LibEntry`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LibMap {
    pub name: String,
    pub path: String,
    pub bytes: i64,
    pub sha: String,
    pub title: String,
    pub thumb: String,
    pub thumb_bytes: i64,
    pub thumb_sha: String,
    /// Мод, чей арт нужен карте (`Раздел/Мод`), пусто — не нужен.
    pub art: String,
    /// Стороны по слову сервера (до загрузки); места комнаты всё равно берутся из файла.
    pub sides: Vec<i32>,
    pub lua: bool,
}

impl LibMap {
    /// Строка `LIB` (`LibEntry.Parse`): поле новее сервера — за концом, у старого сервера нет сторон и метки скрипта.
    pub fn parse(t: &[&str]) -> Option<Self> {
        if t.len() < 10 || t[4].len() != 64 {
            return None;
        }
        let bytes = t[3].parse::<i64>().ok().filter(|&b| b > 0)?;
        Some(Self {
            name: t[1].into(),
            path: t[2].into(),
            bytes,
            sha: t[4].into(),
            title: t[5].into(),
            thumb: t[6].into(),
            thumb_bytes: t[7].parse().unwrap_or(0),
            thumb_sha: t[8].into(),
            art: t[9].into(),
            sides: t.get(10).map_or_else(Vec::new, |s| sides_of(s)),
            lua: t.get(11) == Some(&"1"),
        })
    }

    pub fn mod_name(&self) -> Option<String> {
        let p: Vec<&str> = self.path.split('/').collect();
        (p.len() == 6 && p[0] == "Mods").then(|| format!("{}\\{}", p[1], p[2]))
    }
}

/// Стороны `1..=8`, каждая раз, не меньше двух — что даёт `SidesFrom`; иначе слова нет (`SidesOf`).
fn sides_of(csv: &str) -> Vec<i32> {
    let mut l = vec![];
    for w in csv.split(',') {
        let Some(n) = (w.len() <= 2)
            .then(|| w.parse::<i32>().ok())
            .flatten()
            .filter(|n| (1..=mapfile::SIDE_MAX).contains(n) && !l.contains(n))
        else {
            return vec![];
        };
        l.push(n);
    }
    l.sort_unstable();
    if l.len() >= 2 { l } else { vec![] }
}

/// Имя карты библиотеки в комнате (`HandedLibName`): карта мода — простым именем, своя — по содержимому; случайная —
/// никогда.
pub fn lib_name(s: &str) -> bool {
    mapfile::custom_map_name(s)
        || (part_ok(s) && s.to_ascii_lowercase().ends_with(".cmap") && !mapfile::gen_map_name(s))
}

/// Мод, который этот клиент знает: на диске или в списке сервера (`CloudModOk`).
fn mod_ok(mods: &Mods, sec: &str, m: &str) -> bool {
    mods.entry(&format!("{sec}\\{m}"))
        .is_some_and(|e| e.local || e.lib)
}

fn parts(path: &str) -> Option<Vec<&str>> {
    let p: Vec<&str> = path.split('/').collect();
    p.iter().all(|s| part_ok(s)).then_some(p)
}

fn ext(path: &str) -> String {
    path.rsplit_once('.').map_or(String::new(), |(_, e)| {
        format!(".{}", e.to_ascii_lowercase())
    })
}

/// Карта на диске для пути списка (`CloudLocal`, вид `map`).
pub fn map_local(root: &Path, mods: &Mods, path: &str, name: &str) -> Option<PathBuf> {
    let p = parts(path)?;
    if p.len() == 3
        && p[0] == "Matrix"
        && p[1] == "Map"
        && mapfile::custom_map_name(p[2])
        && p[2] == name
    {
        return Some(root.join("Matrix").join("Map").join(p[2]));
    }
    (p.len() == 6
        && p[0] == "Mods"
        && p[3] == "DATA"
        && p[4] == "Maps"
        && p[5] == name
        && ext(path) == ".cmap"
        && mod_ok(mods, p[1], p[2]))
    .then(|| {
        root.join("Mods")
            .join(p[1])
            .join(p[2])
            .join("DATA")
            .join("Maps")
            .join(p[5])
    })
}

/// Файл арта мода `art` (`Раздел/Мод`) на диске (`CloudLocal`, вид `art`).
pub fn art_local(root: &Path, mods: &Mods, path: &str, art: &str) -> Option<PathBuf> {
    let p = parts(path)?;
    let e = ext(path);
    if !(5..=8).contains(&p.len())
        || p[0] != "Mods"
        || p[3] != "Matrix"
        || !(e == ".png" || e == ".dds")
        || !format!("{}/{}", p[1], p[2]).eq_ignore_ascii_case(art)
        || !mod_ok(mods, p[1], p[2])
    {
        return None;
    }
    let mut l = root.to_path_buf();
    for s in p {
        l.push(s);
    }
    Some(l)
}

pub fn thumb_local(root: &Path, path: &str, name: &str) -> Option<PathBuf> {
    parts(path)?;
    let e = ext(path);
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    (e == ".jpg" || e == ".png").then(|| {
        root.join("FightsLab")
            .join("cloud")
            .join(format!("{stem}{e}"))
    })
}

/// Заголовок того, чем назвался путь; `None` — годится (`CloudContentProblem`).
pub fn content_problem(kind: Kind, ext: &str, d: &[u8]) -> Option<&'static str> {
    let be = |i: usize| u32::from_be_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
    let le = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
    match (kind, ext) {
        (Kind::Mod, _) => None,
        (Kind::Map, _) => match mapfile::sides_from(d) {
            Some((s, _)) if s.len() >= 2 => None,
            _ => Some("это не карта на две стороны"),
        },
        (_, ".png") => {
            if d.len() < 24 || d[..8] != [0x89, b'P', b'N', b'G', 13, 10, 26, 10] {
                Some("это не PNG")
            } else if &d[12..16] != b"IHDR" {
                Some("у PNG нет заголовка")
            } else {
                let (w, h) = (be(16), be(20));
                (!((1..=8192).contains(&w) && (1..=8192).contains(&h)))
                    .then_some("PNG больше 8192 точек")
            }
        }
        (_, ".dds") => {
            if d.len() < 128 || &d[..4] != b"DDS " || le(4) != 124 {
                Some("это не DDS")
            } else {
                let (h, w) = (le(12), le(16));
                (!((1..=8192).contains(&w) && (1..=8192).contains(&h)))
                    .then_some("DDS больше 8192 точек")
            }
        }
        (_, ".jpg") => (!(d.len() > 3 && d[..3] == [0xFF, 0xD8, 0xFF])).then_some("это не JPEG"),
        _ => Some("файл не того вида"),
    }
}

/// Миниатюра карты библиотеки с диска 145×145, если её sha256 — из списка (`CloudThumb`).
pub fn thumb_image(root: &Path, e: &LibMap) -> Option<mv_media::Rgba> {
    let p = thumb_local(root, &e.thumb, &e.name)?;
    let d = std::fs::read(p)
        .ok()
        .filter(|d| mapfile::sha256_hex(d) == e.thumb_sha)?;
    let im = image::load_from_memory(&d).ok()?;
    Some(super::kit::fit145(im.to_rgba8()))
}

/// Почему карта мода `name` не играет с модами сейчас, или `None` (`MapModsProblem`): мод и всё, что ему нужно, на
/// диске, и мод включён — в наборе боя или среди скинов (`ModOn`).
pub fn mods_problem(mods: &Mods, name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let lack = mods.lacking(name);
    if lack.is_empty() {
        let on = mods
            .battle()
            .iter()
            .chain(mods.skins().iter())
            .any(|x| x.eq_ignore_ascii_case(name));
        return (!on).then(|| format!("мод карты «{}» не включён", mods.title(name)));
    }
    let names: Vec<String> = lack
        .iter()
        .map(|m| {
            let far = if mods.entry(m).is_some_and(|e| e.lib) {
                ""
            } else {
                " (нет ни у вас, ни на сервере)"
            };
            format!("«{}»{far}", mods.title(m))
        })
        .collect();
    Some(format!(
        "{} {}",
        if lack.len() > 1 {
            "не хватает модов"
        } else {
            "не хватает мода"
        },
        names.join(", ")
    ))
}

/// Мод с этой картой на диске, `Раздел\Мод` (`ModOfLocalMap`).
pub fn mod_of_local_map(mods: &Mods, file: &str) -> Option<String> {
    if !mapfile::safe_map_name(file) {
        return None;
    }
    mods.names(false).into_iter().find(|n| {
        mods.entry(n).is_some_and(|e| e.local)
            && mods
                .root
                .join("Mods")
                .join(n)
                .join("DATA")
                .join("Maps")
                .join(file)
                .is_file()
    })
}

/// Карта мода на диске: строка вкладки и её мод.
#[derive(Clone, Debug)]
pub struct ModMap {
    pub info: MapInfo,
    pub mod_name: String,
    pub path: PathBuf,
}

/// Карты модов на диске (`LocalModMaps`): `.cmap` из `DATA\Maps` каждого мода на диске, на две стороны и больше;
/// название — имя файла (запись `Lang.dat` мода их не называет).
pub fn local_mod_maps(mods: &Mods) -> Vec<ModMap> {
    let mut seen = BTreeSet::new();
    let mut v = vec![];
    for n in mods.names(false) {
        if !mods.entry(&n).is_some_and(|e| e.local) {
            continue;
        }
        let dir = mods.root.join("Mods").join(&n).join("DATA").join("Maps");
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<(String, PathBuf)> = rd
            .flatten()
            .filter_map(|e| Some((e.file_name().to_str()?.to_string(), e.path())))
            .collect();
        files.sort();
        for (name, path) in files {
            if !name.to_ascii_lowercase().ends_with(".cmap")
                || !mapfile::safe_map_name(&name)
                || !seen.insert(name.to_ascii_lowercase())
            {
                continue;
            }
            let Some((sides, lua)) = std::fs::read(&path)
                .ok()
                .and_then(|d| mapfile::sides_from(&d))
            else {
                continue;
            };
            if sides.len() < 2 {
                continue;
            }
            let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
            v.push(ModMap {
                info: MapInfo {
                    title: stem.replace('_', " "),
                    file: name.clone(),
                    group: GROUP_CLOUD,
                    length: -1,
                    sides,
                    lua,
                },
                mod_name: n.clone(),
                path,
            });
        }
    }
    v
}

/// Строка вкладки карты библиотеки (`CloudMapInfo`): файл на диске — его стороны и скрипт, иначе — слово сервера.
pub fn lib_map_info(root: &Path, mods: &Mods, e: &LibMap) -> (MapInfo, bool) {
    let here = map_local(root, mods, &e.path, &e.name).filter(|p| p.is_file());
    let file = here
        .as_ref()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|d| mapfile::sides_from(&d));
    let (sides, lua) = file.unwrap_or_else(|| (e.sides.clone(), e.lua));
    (
        MapInfo {
            file: e.name.clone(),
            title: e.title.clone(),
            group: GROUP_CLOUD,
            length: -1,
            sides,
            lua,
        },
        here.is_some(),
    )
}

/// Зачем карту делают играемой: выбор хозяина или предложенная карта комнаты (её sha256).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    Pick,
    Offer(String),
}

/// Карта в пути: её файл и арт её мода (`CloudGoal`).
pub(super) struct MapGoal {
    pub map: LibMap,
    pub purpose: Purpose,
    pub need: BTreeSet<String>,
    pub art_wait: bool,
    pub art_files: usize,
    pub failed: Option<String>,
    pub total: i64,
    pub got: i64,
}

/// Чем кончилась загрузка карты.
#[derive(Debug)]
pub struct MapDone {
    pub map: LibMap,
    pub purpose: Purpose,
    pub ok: bool,
    pub why: Option<String>,
}

impl ModLib {
    /// Карта списка по имени (без учёта регистра).
    pub fn lib_map(&self, name: &str) -> Option<&LibMap> {
        self.maps.get(&name.to_ascii_lowercase())
    }

    /// Все карты списка.
    pub fn lib_maps(&self) -> impl Iterator<Item = &LibMap> {
        self.maps.values()
    }

    /// Строки карт библиотеки (`HandleCloudLine`): `LIB`, арт мода; `true` — разобрана.
    pub(super) fn map_line(&mut self, mods: &Mods, t: &[&str]) -> bool {
        match t[0] {
            "LIB" => match LibMap::parse(t).filter(|e| lib_name(&e.name)) {
                Some(e) => self.rx_maps.push(e),
                None => self.notes.push(format!(
                    "Строка библиотеки карт не принята: {}",
                    t.join("|")
                )),
            },
            "LIBARTF" if t.len() >= 5 => {
                self.art_rx
                    .entry(t[1].to_ascii_lowercase())
                    .or_default()
                    .push((
                        t[2].to_string(),
                        t[3].parse().unwrap_or(0),
                        t[4].to_string(),
                    ));
            }
            "LIBARTEND" if t.len() >= 2 => {
                let k = t[1].to_ascii_lowercase();
                let l = self.art_rx.remove(&k).unwrap_or_default();
                self.art.insert(k.clone(), l);
                for i in 0..self.map_goals.len() {
                    if self.map_goals[i].art_wait
                        && self.map_goals[i].map.art.eq_ignore_ascii_case(&k)
                    {
                        self.art_needs(mods, i);
                    }
                }
                self.map_check();
            }
            "LIBARTF" | "LIBARTEND" => {}
            _ => return false,
        }
        true
    }

    /// `LIBEND`: список карт целиком, миниатюры — сразу (`CloudThumbsPrefetch`).
    pub(super) fn maps_listed(&mut self, root: &Path) {
        self.maps.clear();
        for e in std::mem::take(&mut self.rx_maps) {
            self.maps.entry(e.name.to_ascii_lowercase()).or_insert(e);
        }
        let maps: Vec<LibMap> = self.maps.values().cloned().collect();
        for e in maps {
            if e.thumb.is_empty() || e.thumb_bytes <= 0 || e.thumb_bytes > THUMB_MAX {
                continue;
            }
            let Some(local) = thumb_local(root, &e.thumb, &e.name) else {
                continue;
            };
            if std::fs::read(&local).is_ok_and(|d| mapfile::sha256_hex(&d) == e.thumb_sha) {
                continue;
            }
            self.want_file(&e.thumb, Kind::Thumb, local, e.thumb_bytes, &e.thumb_sha);
        }
    }

    /// `LIBREV`: список карт и арта заново.
    pub(super) fn maps_relist(&mut self) {
        self.rx_maps.clear();
        self.art.clear();
        self.art_asked.clear();
    }

    pub(super) fn want_file(
        &mut self,
        path: &str,
        kind: Kind,
        local: PathBuf,
        bytes: i64,
        sha: &str,
    ) {
        if self.want.contains_key(path) {
            return;
        }
        self.want.insert(
            path.to_string(),
            super::modlib::Want {
                local,
                bytes,
                sha: sha.to_string(),
                kind,
            },
        );
        self.out.push(format!("LIBGET|{path}"));
    }

    /// sha256 файла на диске, один раз на размер и время (`LocalSha`).
    pub(super) fn local_sha(&mut self, p: &Path) -> String {
        let Ok(m) = std::fs::metadata(p) else {
            return String::new();
        };
        let key = (m.len(), m.modified().ok());
        if let Some((k, s)) = self.sha_cache.get(p)
            && *k == key
        {
            return s.clone();
        }
        let s = std::fs::read(p)
            .map(|d| mapfile::sha256_hex(&d))
            .unwrap_or_default();
        self.sha_cache.insert(p.to_path_buf(), (key, s.clone()));
        s
    }

    /// Карта скачана и та (sha256 из списка).
    pub fn lib_have(&mut self, mods: &Mods, e: &LibMap) -> bool {
        match map_local(&mods.root, mods, &e.path, &e.name) {
            Some(p) if p.is_file() => self.local_sha(&p) == e.sha,
            _ => false,
        }
    }

    /// Чего карте не хватает — просить; итог — в `map_done` (`CloudEnsure`).
    pub fn map_ensure(&mut self, mods: &Mods, e: &LibMap, purpose: Purpose) {
        let root = mods.root.clone();
        let mut g = MapGoal {
            map: e.clone(),
            purpose,
            need: BTreeSet::new(),
            art_wait: false,
            art_files: 0,
            failed: None,
            total: 0,
            got: 0,
        };
        let mut want = None;
        match map_local(&root, mods, &e.path, &e.name) {
            None => g.failed = Some(format!("путь карты не по правилам: {}", e.path)),
            Some(local) if local.is_file() => {
                if self.local_sha(&local) != e.sha {
                    if self.ours_has(&root, &e.path) {
                        want = Some(local);
                    } else {
                        g.failed = Some(format!("у вас другая версия карты {}", e.name));
                    }
                }
            }
            Some(local) => want = Some(local),
        }
        if let Some(local) = want {
            g.need.insert(e.path.clone());
            g.total += e.bytes;
            self.want_file(&e.path, Kind::Map, local, e.bytes, &e.sha);
        }
        let i = self.map_goals.len();
        let art = e.art.clone();
        self.map_goals.push(g);
        if self.map_goals[i].failed.is_none() && !art.is_empty() {
            let (sec, m) = art.split_once('/').unwrap_or((art.as_str(), ""));
            if !mod_ok(mods, sec, m) {
                self.map_goals[i].failed = Some(format!("в вашем комплекте нет мода {art}"));
            } else if self.art.contains_key(&art.to_ascii_lowercase()) {
                self.art_needs(mods, i);
            } else {
                self.map_goals[i].art_wait = true;
                if self.art_asked.insert(art.to_ascii_lowercase()) {
                    self.out.push(format!("LIBART|{art}"));
                }
            }
        }
        self.shown_mb = -1;
        self.map_check();
    }

    /// Арт мода карты, которого нет на диске (`CloudArtNeeds`).
    fn art_needs(&mut self, mods: &Mods, i: usize) {
        self.map_goals[i].art_wait = false;
        let art = self.map_goals[i].map.art.clone();
        let files = self
            .art
            .get(&art.to_ascii_lowercase())
            .cloned()
            .unwrap_or_default();
        for (path, bytes, sha) in files {
            let Some(local) = art_local(&mods.root, mods, &path, &art) else {
                continue;
            };
            if local.exists() {
                continue;
            }
            if bytes <= 0 || bytes > ART_MAX {
                continue;
            }
            let g = &mut self.map_goals[i];
            g.need.insert(path.clone());
            g.total += bytes;
            g.art_files += 1;
            self.want_file(&path, Kind::Art, local, bytes, &sha);
        }
    }

    /// Кончившиеся загрузки карт — в `map_done` (`CloudCheck`).
    pub(super) fn map_check(&mut self) {
        let mut i = 0;
        while i < self.map_goals.len() {
            let g = &self.map_goals[i];
            if g.failed.is_none() && (g.art_wait || !g.need.is_empty()) {
                i += 1;
                continue;
            }
            let g = self.map_goals.remove(i);
            self.map_done.push(MapDone {
                map: g.map,
                purpose: g.purpose,
                ok: g.failed.is_none(),
                why: g.failed,
            });
        }
    }

    /// Список арта мода уже пришёл (`LIBARTEND`).
    pub fn art_listed(&self, art: &str) -> bool {
        self.art.contains_key(&art.to_ascii_lowercase())
    }

    /// Карты, которые сейчас идут: байты пришли и всего, первая — по названию (`LibDownload`).
    pub fn map_progress(&self) -> Option<(i64, i64, String)> {
        let g: Vec<&MapGoal> = self
            .map_goals
            .iter()
            .filter(|g| g.total > 0 && g.failed.is_none())
            .collect();
        let first = g.first()?;
        Some((
            g.iter().map(|g| g.got.min(g.total)).sum(),
            g.iter().map(|g| g.total).sum(),
            first.map.title.clone(),
        ))
    }

    /// Кусок файла пришёл: он идёт в счёт карт, которые ждут этот файл (`CloudProgress`); весть — раз на мегабайт.
    pub(super) fn map_chunk(&mut self, path: &str, add: i64) {
        let mut hit = false;
        for g in self.map_goals.iter_mut().filter(|g| g.need.contains(path)) {
            g.got = g.total.min(g.got + add);
            hit = true;
        }
        let Some((got, total, _)) = self.map_progress().filter(|_| hit) else {
            return;
        };
        let mb = got >> 20;
        if mb == self.shown_mb {
            return;
        }
        self.shown_mb = mb;
        let first = &self.map_goals[0].map;
        self.notes.push(format!(
            "Скачиваем с сервера карту «{}»{}: {:.1} из {:.1} МБ...",
            first.title,
            if first.art.is_empty() {
                ""
            } else {
                " и арт мода"
            },
            got as f64 / f64::from(1 << 20),
            total as f64 / f64::from(1 << 20)
        ));
    }

    /// Файл пришёл или нет: карты, которые его ждали.
    pub(super) fn map_file_done(&mut self, path: &str, why: Option<&str>) {
        for g in self.map_goals.iter_mut().filter(|g| g.need.contains(path)) {
            match why {
                None => {
                    g.need.remove(path);
                }
                Some(w) if g.failed.is_none() => g.failed = Some(format!("{w} ({path})")),
                Some(_) => {}
            }
        }
        self.map_check();
    }
}
