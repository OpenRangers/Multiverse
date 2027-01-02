//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.

use super::mapfile;
use super::maplib::{self, LibMap, MapDone, MapGoal};
use super::modrules;
use super::mods::{ModEntry, Mods};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Строка списка библиотеки: движок умеет модели мода для корня игры (`vo`).
pub const LIST_LINE: &str = "LIBLIST|vo";
/// Кусок файла библиотеки; файл мода не больше 64 МБ.
pub const CHUNK: usize = 30_000;
pub const FILE_MAX: i64 = 64 << 20;
const EXTS: [&str; 13] = [
    ".txt", ".dat", ".vo", ".cvo", ".png", ".dds", ".jpg", ".jpeg", ".bmp", ".tga", ".wav", ".ogg",
    ".cmap",
];

/// Мод в пути: список, файлы, которые ещё идут, и чем кончилось.
struct Goal {
    name: String,
    listed: bool,
    /// Только сохранить список (файлов не брать).
    list_only: bool,
    /// Файлы — от хозяина LAN по хранимому списку.
    lan: bool,
    files: Vec<Vec<String>>,
    need: BTreeSet<String>,
    failed: Option<String>,
    total: i64,
    got: i64,
}

/// Что за файл библиотеки: файл мода, карта, арт мода, миниатюра карты — свой предел и своя проверка заголовка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mod,
    Map,
    Art,
    Thumb,
}

/// Файл, который ждут: куда, размер, sha256, что это.
#[derive(Clone)]
pub(super) struct Want {
    pub local: PathBuf,
    pub bytes: i64,
    pub sha: String,
    pub kind: Kind,
}

/// Принимаемый файл.
struct Rx {
    path: String,
    data: Vec<u8>,
    have: Vec<bool>,
    got: usize,
}

/// Хранимый список мода: карточка библиотеки и строки файлов.
pub struct ModList {
    pub title: String,
    pub sha: String,
    pub bytes: i64,
    pub files: Vec<Vec<String>>,
}

/// Чем кончилась загрузка мода.
#[derive(Debug, PartialEq, Eq)]
pub struct Done {
    pub name: String,
    pub ok: bool,
    pub why: Option<String>,
}

/// Библиотека модов соединения.
#[derive(Default)]
pub struct ModLib {
    /// Сервер назвал библиотеку (`lib=` в `OK`).
    pub server: bool,
    /// Список сервера пришёл (`LIBEND`).
    pub listed: bool,
    rx_mods: Vec<ModEntry>,
    goals: Vec<Goal>,
    pub(super) want: BTreeMap<String, Want>,
    /// Ответы на заменённые запросы могут прийти уже после обновления каталога.
    obsolete: BTreeSet<(String, String)>,
    rx: Option<Rx>,
    ours: Option<BTreeMap<String, String>>,
    pub(super) shown_mb: i64,
    /// Строки серверу или хозяину (`LIBMODLS`, `LIBGET`), вести и конец загрузок — забирает лобби.
    pub out: Vec<String>,
    pub notes: Vec<String>,
    pub done: Vec<Done>,
    /// Карты библиотеки: список по имени без регистра и строки, которые ещё идут; арт модов (`LIBARTF`)
    /// и арт, который просили; карты в пути; sha256 файлов на диске по размеру и времени.
    pub(super) maps: BTreeMap<String, LibMap>,
    pub(super) rx_maps: Vec<LibMap>,
    pub(super) art: BTreeMap<String, Vec<(String, i64, String)>>,
    pub(super) art_rx: BTreeMap<String, Vec<(String, i64, String)>>,
    pub(super) art_asked: BTreeSet<String>,
    pub(super) map_goals: Vec<MapGoal>,
    pub(super) sha_cache: BTreeMap<PathBuf, ((u64, Option<SystemTime>), String)>,
    /// Кончившиеся загрузки карт; пришла миниатюра; файл карты лёг на диск — забирает лобби и экран.
    pub map_done: Vec<MapDone>,
    pub thumbs_rev: u32,
    pub map_landed: bool,
}

/// Часть пути библиотеки (`CloudPart`): латиница, цифры, пробел и `_ - . ( )`, без точки или пробела впереди.
pub fn part_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && !s.starts_with([' ', '.'])
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || " _-.()".contains(c))
}

pub fn mod_local(root: &Path, path: &str, pre: &str) -> Option<PathBuf> {
    if path.len() > 300
        || path
            .get(..pre.len())
            .is_none_or(|p| !p.eq_ignore_ascii_case(pre))
    {
        return None;
    }
    let p: Vec<&str> = path.split('/').collect();
    if !(4..=12).contains(&p.len()) || !p.iter().all(|s| part_ok(s)) {
        return None;
    }
    let low = path.to_ascii_lowercase();
    if !EXTS.iter().any(|e| low.ends_with(e)) {
        return None;
    }
    let mut l = root.to_path_buf();
    for s in p {
        l.push(s);
    }
    Some(l)
}

/// Пак держит копию размера перед некоторыми картинками (`PakUnwrap`).
pub fn pak_unwrap(d: Vec<u8>) -> Vec<u8> {
    if d.len() <= 12 {
        return d;
    }
    let png = d[4] == 0x89 && &d[5..8] == b"PNG";
    let dds = &d[4..8] == b"DDS ";
    if png || dds { d[4..].to_vec() } else { d }
}

/// Строки файла мода гостю LAN (`LanModFilesSend`): `LIBFILE`, куски `LIBCHUNK`, `LIBDONE`.
pub fn file_lines(path: &str, data: &[u8]) -> Vec<String> {
    let n = data.len().div_ceil(CHUNK);
    let mut v = Vec::with_capacity(n + 2);
    v.push(format!(
        "LIBFILE|{path}|{}|{}|{n}",
        data.len(),
        mapfile::sha256_hex(data)
    ));
    for (i, c) in data.chunks(CHUNK).enumerate() {
        v.push(format!("LIBCHUNK|{path}|{i}|{}", mapfile::b64_encode(c)));
    }
    v.push(format!("LIBDONE|{path}"));
    v
}

/// sha256 списка из строки `LIBMOD` (последнее поле); старый сервер его не шлёт — пусто.
fn line_sha(t: &[&str]) -> String {
    t.get(10)
        .filter(|s| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        .map_or(String::new(), |s| s.to_string())
}

/// Строка файла списка мода, как её шлёт `LIBMODLS` (`ModListLineOk`).
fn list_line_ok(t: &[String], wire: &str) -> bool {
    t.len() >= 5
        && t[1] == wire
        && mod_local(Path::new(""), &t[2], &format!("Mods/{wire}/")).is_some()
        && ((t[0] == "LIBMODF"
            && t.len() == 5
            && t[3]
                .parse::<i64>()
                .is_ok_and(|b| (1..=FILE_MAX).contains(&b)))
            || (t[0] == "LIBMODP" && t.len() == 6 && !t[3].is_empty()))
        && t.last()
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn list_valid(header: &[&str], files: &[Vec<String>]) -> bool {
    let mut seen = BTreeSet::new();
    if header.len() < 10
        || header[0] != "LIBMOD"
        || !modrules::name_safe(header[1])
        || files.is_empty()
        || files.len() > modrules::MAX_FILES
        || header[4].parse::<usize>().ok() != Some(files.len())
        || !files
            .iter()
            .all(|t| list_line_ok(t, header[1]) && seen.insert(t[2].to_ascii_lowercase()))
    {
        return false;
    }
    if header.get(10).is_none_or(|s| s.is_empty()) {
        return true;
    }
    let lines: Vec<_> = files.iter().map(|t| t.join("|")).collect();
    modrules::list_sha(&lines) == line_sha(header)
}

fn list_dir(root: &Path) -> PathBuf {
    root.join("FightsLab").join("libmods")
}

fn list_path(root: &Path, name: &str) -> PathBuf {
    list_dir(root).join(format!("{}.lst", modrules::wire(name).replace('/', "@")))
}

/// Метка начатой загрузки мода: пока она есть, мод на диске неполон. В папку мода не кладётся: её читает движок.
fn load_mark(root: &Path, name: &str) -> PathBuf {
    list_path(root, name).with_extension("load")
}

fn mark_put(root: &Path, name: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(list_dir(root))?;
    std::fs::write(load_mark(root, name), b"")
}

fn mark_off(root: &Path, name: &str) {
    let _ = std::fs::remove_file(load_mark(root, name));
}

/// Загрузка мода не закончена. Файлы, которых не хватало, мог доложить лаунчер MatrixNet или сам игрок: все на месте по
/// хранимому списку — метка больше не в счёт. Размеры — сперва, sha256 — только когда сошлись они: у прежней версии мода
/// файлы на месте, но не те.
pub fn unfinished(root: &Path, name: &str) -> bool {
    if !load_mark(root, name).is_file() {
        return false;
    }
    let pre = format!("Mods/{}/", modrules::wire(name));
    let local = |t: &[String]| mod_local(root, t.get(2).map_or("", String::as_str), &pre);
    let here = |t: &Vec<String>| {
        let Some(m) = local(t).and_then(|p| std::fs::metadata(p).ok()) else {
            return false;
        };
        m.is_file() && (t[0] != "LIBMODF" || t.get(3).and_then(|n| n.parse().ok()) == Some(m.len()))
    };
    let same = |t: &Vec<String>| {
        local(t)
            .and_then(|p| std::fs::read(p).ok())
            .is_some_and(|d| t.last() == Some(&mapfile::sha256_hex(&d)))
    };
    let whole =
        list_kept(root, name).is_some_and(|k| k.files.iter().all(here) && k.files.iter().all(same));
    if whole {
        mark_off(root, name);
    }
    !whole
}

/// Хранимый список мода, проверенный при чтении (правленый руками — не список) (`ModListKept`).
pub fn list_kept(root: &Path, name: &str) -> Option<ModList> {
    let text = std::fs::read_to_string(list_path(root, name)).ok()?;
    let all: Vec<&str> = text.split('\n').filter(|l| !l.is_empty()).collect();
    let h: Vec<&str> = all.first()?.split('|').collect();
    if h.len() < 11
        || h[0] != "LIBMOD"
        || !modrules::name_safe(h[1])
        || !modrules::local(h[1]).eq_ignore_ascii_case(name)
    {
        return None;
    }
    let mut k = ModList {
        title: modrules::clean(h[5], 60),
        sha: line_sha(&h),
        bytes: 0,
        files: vec![],
    };
    if k.sha.is_empty() || all.len() - 1 > modrules::MAX_FILES {
        return None;
    }
    for l in &all[1..] {
        let t: Vec<String> = l.split('|').map(str::to_string).collect();
        if !list_line_ok(&t, h[1]) {
            return None;
        }
        if t[0] == "LIBMODF" {
            k.bytes += t[3].parse::<i64>().unwrap_or(0);
        }
        k.files.push(t);
    }
    list_valid(&h, &k.files).then_some(k)
}

/// Сохранить список, который дала библиотека, если он тот, что назвал `LIBMOD` (`ModListKeep`).
pub fn list_keep(root: &Path, lib_line: &str, files: &[Vec<String>]) -> bool {
    let h: Vec<&str> = lib_line.split('|').collect();
    if line_sha(&h).is_empty() || !list_valid(&h, files) {
        return false;
    }
    let lines: Vec<_> = files.iter().map(|t| t.join("|")).collect();
    let p = list_path(root, &modrules::local(h[1]));
    let part = p.with_extension("lst.part");
    std::fs::create_dir_all(list_dir(root)).is_ok()
        && std::fs::write(&part, format!("{lib_line}\n{}\n", lines.join("\n"))).is_ok()
        && std::fs::rename(&part, &p).is_ok()
}

impl ModLib {
    fn goal(&mut self, wire: &str) -> Option<&mut Goal> {
        self.goals
            .iter_mut()
            .find(|g| modrules::wire(&g.name).eq_ignore_ascii_case(wire))
    }

    /// Идёт ли загрузка мода.
    pub fn busy(&self, name: &str) -> bool {
        self.goals
            .iter()
            .any(|g| g.name.eq_ignore_ascii_case(name) && !g.list_only)
    }

    /// Что идёт: байты пришли и всего, мод — первый (`LibDownload`).
    pub fn progress(&self) -> Option<(i64, i64, String)> {
        let g: Vec<&Goal> = self.goals.iter().filter(|g| !g.list_only).collect();
        let first = g.first()?;
        Some((
            g.iter().map(|g| g.got).sum(),
            g.iter().map(|g| g.total).sum(),
            first.name.clone(),
        ))
    }

    /// Новое соединение: что шло, бросается (`ModsReset`, `CloudReset`).
    pub fn reset(&mut self) {
        *self = Self {
            ours: self.ours.take(),
            ..Self::default()
        };
    }

    fn installed(&mut self, root: &Path) -> &mut BTreeMap<String, String> {
        self.ours.get_or_insert_with(|| {
            std::fs::read_to_string(root.join("FightsLab").join("cloud.txt"))
                .unwrap_or_default()
                .lines()
                .filter_map(|line| line.split_once('|'))
                .map(|(path, sha)| (path.to_ascii_lowercase(), sha.to_string()))
                .collect()
        })
    }

    pub(super) fn ours_has(&mut self, root: &Path, path: &str, local: &Path) -> bool {
        self.installed(root)
            .get(&path.to_ascii_lowercase())
            .is_some_and(|sha| std::fs::read(local).is_ok_and(|d| mapfile::sha256_hex(&d) == *sha))
    }

    fn ours_add(&mut self, root: &Path, path: &str, sha: &str) {
        use std::io::Write;
        let key = path.to_ascii_lowercase();
        if self.installed(root).get(&key).is_some_and(|old| old == sha) {
            return;
        }
        let dir = root.join("FightsLab");
        let saved = std::fs::create_dir_all(&dir)
            .and_then(|_| {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(dir.join("cloud.txt"))
            })
            .and_then(|mut f| write!(f, "{path}|{sha}\r\n"));
        if let Err(e) = saved {
            self.notes
                .push(format!("Не удалось запомнить версию {path}: {e}"));
        } else {
            self.installed(root).insert(key, sha.to_string());
        }
    }

    /// Строка библиотеки; `true` — разобрана. `LIBEND` кладёт моды сервера в каталог и просит списки модов боя,
    /// которые изменились (`ModsLibListed`, `ModListsRefresh`).
    pub fn line(&mut self, mods: &mut Mods, t: &[&str]) -> bool {
        let root = mods.root.clone();
        if self.map_line(mods, t) {
            return true;
        }
        match t[0] {
            "LIBMOD" => {
                if t.len() >= 10 && modrules::name_safe(t[1]) {
                    let name = modrules::local(t[1]);
                    let card = modrules::ModCard {
                        name: name.clone(),
                        title: modrules::clean(t[5], 60),
                        desc: modrules::clean(t[9], 300),
                        deps: t[6]
                            .split(',')
                            .map(str::trim)
                            .filter(|d| !d.is_empty())
                            .map(str::to_string)
                            .collect(),
                        conflicts: t[7]
                            .split(',')
                            .map(str::trim)
                            .filter(|d| !d.is_empty())
                            .map(str::to_string)
                            .collect(),
                        priority: t[8].parse().unwrap_or(7),
                    };
                    self.rx_mods.push(ModEntry {
                        name,
                        card,
                        lib: true,
                        lib_skin: t[2] == "skin",
                        lib_line: t.join("|"),
                        lib_bytes: t[3].parse().unwrap_or(0),
                        lib_files: t[4].parse().unwrap_or(0),
                        ..ModEntry::default()
                    });
                }
            }
            "LIBEND" => {
                self.maps_listed(&root);
                mods.lib_clear();
                let rx = std::mem::take(&mut self.rx_mods);
                for r in &rx {
                    mods.lib_set(r);
                }
                self.listed = true;
                self.notes.push(format!("Моды сервера: {}.", rx.len()));
                // Списки модов боя, которые изменились: хранить для LAN.
                for r in rx.iter().filter(|r| !r.lib_skin) {
                    let sha = line_sha(&r.lib_line.split('|').collect::<Vec<_>>());
                    if sha.is_empty() || list_kept(&root, &r.name).is_some_and(|k| k.sha == sha) {
                        continue;
                    }
                    if self.goal(&modrules::wire(&r.name)).is_none() {
                        self.goals.push(Goal {
                            name: r.name.clone(),
                            listed: false,
                            list_only: true,
                            lan: false,
                            files: vec![],
                            need: BTreeSet::new(),
                            failed: None,
                            total: 0,
                            got: 0,
                        });
                        self.out
                            .push(format!("LIBMODLS|{}", modrules::wire(&r.name)));
                    }
                }
            }
            "LIBREV" => {
                self.listed = false;
                self.rx_mods.clear();
                self.maps_relist();
                self.out.push(LIST_LINE.into());
            }
            "LIBMODF" | "LIBMODP" => {
                let wire = t.get(1).copied().unwrap_or("");
                if let Some(g) = self.goal(wire)
                    && !g.listed
                {
                    g.files.push(t.iter().map(|s| s.to_string()).collect());
                }
            }
            "LIBMODEND" => {
                let wire = t.get(1).copied().unwrap_or("").to_string();
                if let Some(g) = self.goal(&wire).filter(|g| !g.listed) {
                    if t.get(2)
                        .is_some_and(|n| n.parse::<usize>().ok() != Some(g.files.len()))
                    {
                        g.failed = Some("Неполный список файлов мода".into());
                        self.check(mods);
                    } else {
                        self.listed_goal(mods, &wire);
                    }
                }
            }
            "LIBFILE" if t.len() >= 5 => self.file_begin(mods, t[1], t[2], t[3], t[4]),
            "LIBCHUNK" if t.len() >= 4 => self.chunk(mods, t[1], t[2], t[3]),
            "LIBDONE" if t.len() >= 2 => self.file_end(mods, t[1]),
            "LIBNO" if t.len() >= 2 => {
                let why = t.get(2).copied().unwrap_or("нет на сервере").to_string();
                self.fail(mods, t[1], &why);
            }
            _ => return false,
        }
        true
    }

    /// Мод целиком: с сервера (`LIBMODLS`) или, у LAN-гостя, от хозяина по хранимому списку (`ModFetch`); сразу
    /// нельзя — `Err(почему)`.
    pub fn fetch(
        &mut self,
        mods: &mut Mods,
        name: &str,
        lan_guest: bool,
        host_hands: bool,
    ) -> Result<(), String> {
        let wire = modrules::wire(name);
        if let Some(g) = self.goal(&wire) {
            g.list_only = false;
            return Ok(());
        }
        let mut g = Goal {
            name: modrules::local(name),
            listed: false,
            list_only: false,
            lan: lan_guest,
            files: vec![],
            need: BTreeSet::new(),
            failed: None,
            total: 0,
            got: 0,
        };
        if lan_guest {
            if !host_hands {
                return Err(format!(
                    "хозяин этой LAN-комнаты моды не раздаёт (его лаунчер старше): поставьте мод {name} сами"
                ));
            }
            let Some(k) = list_kept(&mods.root, name) else {
                return Err(format!(
                    "мода {name} нет ни у вас, ни в списке, который давал сервер: зайдите на сервер, где он есть, - \
                     список запомнится"
                ));
            };
            g.files = k.files;
            self.goals.push(g);
            self.listed_goal(mods, &wire);
            return Ok(());
        }
        if !self.server || !mods.entry(name).is_some_and(|e| e.lib) {
            return Err(format!("мода {name} нет на сервере"));
        }
        self.goals.push(g);
        self.out.push(format!("LIBMODLS|{wire}"));
        Ok(())
    }

    /// Список пришёл: чего нет — просить, файлы игры — из `robots.pkg` (`ModGoalListed`).
    fn listed_goal(&mut self, mods: &mut Mods, wire: &str) {
        let root = mods.root.clone();
        let Some(i) = self
            .goals
            .iter()
            .position(|g| modrules::wire(&g.name).eq_ignore_ascii_case(wire))
        else {
            return;
        };
        self.goals[i].listed = true;
        let (name, lan) = (self.goals[i].name.clone(), self.goals[i].lan);
        if !lan {
            let line = mods.entry(&name).map_or("", |e| e.lib_line.as_str());
            if !list_valid(&line.split('|').collect::<Vec<_>>(), &self.goals[i].files) {
                self.goals[i].failed = Some("Список файлов мода не совпадает с каталогом".into());
                self.check(mods);
                return;
            }
            list_keep(&root, line, &self.goals[i].files);
        }
        if self.goals[i].list_only {
            self.goals.remove(i);
            return;
        }
        let pre = format!("Mods/{}/", modrules::wire(&name));
        let files = std::mem::take(&mut self.goals[i].files);
        // Метка — перед первым же файлом на диск, снимается только у мода, пришедшего целиком. Отказ до первого файла
        // оставляет прежнее состояние, поэтому файлы игры пишутся, когда весь список проверен.
        let mut failed = None;
        let mut need = vec![];
        let mut packed = vec![];
        for t in &files {
            let path = t.get(2).cloned().unwrap_or_default();
            let Some(local) = mod_local(&root, &path, &pre) else {
                failed = Some(format!("путь не по правилам: {path}"));
                break;
            };
            if t[0] == "LIBMODF" && t.len() >= 5 {
                let bytes: i64 = t[3].parse().unwrap_or(0);
                let sha = t[4].clone();
                if bytes <= 0 || bytes > FILE_MAX || sha.len() != 64 {
                    failed = Some(format!("файл не по правилам: {path}"));
                    break;
                }
                if local.is_file() {
                    if std::fs::read(&local).is_ok_and(|d| mapfile::sha256_hex(&d) == sha) {
                        continue;
                    }
                    if !self.ours_has(&root, &path, &local) {
                        failed = Some(format!(
                            "у вас другая версия мода {name} ({path}), её этот клиент не трогает"
                        ));
                        break;
                    }
                }
                need.push((path, local, bytes, sha));
            } else if t[0] == "LIBMODP" && t.len() >= 6 {
                let sha = t[5].clone();
                if local.is_file() {
                    if std::fs::read(&local).is_ok_and(|d| mapfile::sha256_hex(&d) == sha) {
                        continue;
                    }
                    if !self.ours_has(&root, &path, &local) {
                        failed = Some(format!("у вас другая версия мода {name} ({path})"));
                        break;
                    }
                }
                packed.push((path, local, t, sha));
            }
        }
        if failed.is_some() {
            packed.clear();
        }
        let pkg = (!packed.is_empty())
            .then(|| mv_data::pkg::Pkg::open(root.join("DATA").join("robots.pkg")).ok())
            .flatten();
        let mut marked = false;
        for (path, local, t, sha) in packed {
            let want = t[3]
                .replace('\\', "/")
                .trim_start_matches('/')
                .to_ascii_lowercase();
            let d = pkg.as_ref().and_then(|p| {
                let e = p
                    .entries()
                    .iter()
                    .find(|e| e.path.to_ascii_lowercase() == want)?;
                p.read(e).ok()
            });
            let d = d.map(|d| if t[4] == "wrap" { pak_unwrap(d) } else { d });
            match d {
                Some(d) if mapfile::sha256_hex(&d) == sha => {
                    if !marked {
                        if let Err(e) = mark_put(&root, &name) {
                            failed = Some(format!("Не удалось отметить загрузку мода {name}: {e}"));
                            break;
                        }
                        marked = true;
                    }
                    if local.exists() && !self.ours_has(&root, &path, &local) {
                        failed = Some(format!("у вас другая версия файла {path}"));
                        break;
                    }
                    if super::kit::replace(&local, &d).is_err() {
                        failed = Some(format!("файл игры не записан: {}", local.display()));
                        break;
                    }
                    self.ours_add(&root, &path, &sha);
                }
                _ => {
                    failed = Some(format!("в вашей игре нет файла {} или он другой", t[3]));
                    break;
                }
            }
        }
        if failed.is_none()
            && !marked
            && !need.is_empty()
            && let Err(e) = mark_put(&root, &name)
        {
            failed = Some(format!("Не удалось отметить загрузку мода {name}: {e}"));
        }
        let g = &mut self.goals[i];
        g.failed = failed;
        if g.failed.is_none() {
            for (path, local, bytes, sha) in need {
                g.need.insert(path.clone());
                g.total += bytes;
                if !self.want.contains_key(&path) {
                    self.want.insert(
                        path.clone(),
                        Want {
                            local,
                            bytes,
                            sha,
                            kind: Kind::Mod,
                        },
                    );
                    self.out.push(format!("LIBGET|{path}"));
                }
            }
        }
        self.check(mods);
    }

    pub(super) fn replace_map_request(&mut self, path: &str, sha: &str) {
        self.map_goals
            .retain(|g| g.map.path != path || g.map.sha == sha);
        if let Some(old) = self.want.get(path)
            && old.kind == Kind::Map
            && old.sha != sha
        {
            if self.rx.take_if(|r| r.path == path).is_none() {
                self.obsolete.insert((path.into(), old.sha.clone()));
            }
            self.want.remove(path);
        }
    }

    fn file_begin(&mut self, mods: &mut Mods, path: &str, bytes: &str, sha: &str, n: &str) {
        let Some(w) = self.want.get(path) else {
            return;
        };
        if sha != w.sha && self.obsolete.remove(&(path.into(), sha.into())) {
            return;
        }
        let bytes: i64 = bytes.parse().unwrap_or(-1);
        let n: usize = n.parse().unwrap_or(0);
        let max = match w.kind {
            Kind::Mod => FILE_MAX,
            Kind::Map => maplib::MAP_MAX,
            Kind::Art => maplib::ART_MAX,
            Kind::Thumb => maplib::THUMB_MAX,
        };
        if sha != w.sha
            || bytes != w.bytes
            || bytes <= 0
            || bytes > max
            || n != (bytes as usize).div_ceil(CHUNK)
        {
            self.fail(mods, path, "файл не тот, что в списке сервера");
            return;
        }
        self.rx = Some(Rx {
            path: path.to_string(),
            data: vec![0; bytes as usize],
            have: vec![false; n],
            got: 0,
        });
    }

    /// Файл снимается с ожидания, мод получает причину отказа.
    fn pending_fail(&mut self, path: &str, why: &str) {
        self.want.remove(path);
        for g in self.goals.iter_mut().filter(|g| g.need.contains(path)) {
            g.need.remove(path);
            if g.failed.is_none() {
                g.failed = Some(format!("{why} ({path})"));
            }
        }
        self.map_file_done(path, Some(why));
    }

    fn chunk(&mut self, mods: &mut Mods, path: &str, i: &str, b64: &str) {
        let Some(rx) = self.rx.as_mut().filter(|r| r.path == path) else {
            return;
        };
        let Some(i) = i.parse::<usize>().ok().filter(|&i| i < rx.have.len()) else {
            return;
        };
        let Some(b) = mapfile::b64_decode(b64) else {
            self.fail(mods, path, "кусок не в base64");
            return;
        };
        let at = i * CHUNK;
        if b.len() != CHUNK.min(rx.data.len() - at) {
            self.fail(mods, path, "кусок не своего размера");
            return;
        }
        rx.data[at..at + b.len()].copy_from_slice(&b);
        if rx.have[i] {
            return;
        }
        rx.have[i] = true;
        rx.got += 1;
        // Миниатюра — не часть загрузки; карта и арт — в счёт своих карт (`CloudProgress`).
        match self.want.get(path).map(|w| w.kind) {
            Some(Kind::Thumb) | None => return,
            Some(Kind::Map | Kind::Art) => return self.map_chunk(path, b.len() as i64),
            Some(Kind::Mod) => {}
        }
        {
            let mut total = 0;
            let mut got = 0;
            let mut first = String::new();
            for g in &mut self.goals {
                if g.need.contains(path) {
                    g.got = g.total.min(g.got + b.len() as i64);
                }
                if !g.list_only {
                    total += g.total;
                    got += g.got;
                    if first.is_empty() {
                        first = format!(
                            "{}«{}»",
                            if g.lan {
                                "Берём у хозяина мод "
                            } else {
                                "Скачиваем с сервера мод "
                            },
                            mods.title(&g.name)
                        );
                    }
                }
            }
            let mb = got >> 20;
            if total > 0 && mb != self.shown_mb {
                self.shown_mb = mb;
                self.notes.push(format!(
                    "{first}: {:.1} из {:.1} МБ...",
                    got as f64 / f64::from(1 << 20),
                    total as f64 / f64::from(1 << 20)
                ));
            }
        }
    }

    fn file_end(&mut self, mods: &mut Mods, path: &str) {
        let root = mods.root.clone();
        let Some(rx) = self.rx.take_if(|r| r.path == path) else {
            return;
        };
        let Some(w) = self.want.get(path).cloned() else {
            return;
        };
        let ext = w.local.extension().map_or(String::new(), |e| {
            format!(".{}", e.to_string_lossy().to_ascii_lowercase())
        });
        let why = if rx.got != rx.have.len() {
            Some("пришли не все куски".to_string())
        } else if mapfile::sha256_hex(&rx.data) != w.sha {
            Some("sha256 не сходится".to_string())
        } else if let Some(p) = maplib::content_problem(w.kind, &ext, &rx.data) {
            Some(p.to_string())
        } else if w.kind != Kind::Thumb && w.local.exists() && !self.ours_has(&root, path, &w.local)
        {
            Some(format!("у вас другая версия файла {path}"))
        } else {
            super::kit::replace(&w.local, &rx.data)
                .err()
                .map(|e| format!("не записан {}: {e}", w.local.display()))
        };
        if let Some(why) = why {
            self.fail(mods, path, &why);
            return;
        }
        let (sha, kind) = (w.sha.clone(), w.kind);
        self.want.remove(path);
        match kind {
            Kind::Thumb => self.thumbs_rev += 1,
            _ => self.ours_add(&root, path, &sha),
        }
        if kind == Kind::Map {
            self.map_landed = true;
            // Карта мода приходит отдельно от мода: с ней мод из одних карт — мод боя (`ModRules`), диск — заново.
            if path.starts_with("Mods/") {
                mods.scan_local();
            }
        }
        for g in self.goals.iter_mut() {
            g.need.remove(path);
        }
        self.map_file_done(path, None);
        self.check(mods);
    }

    fn fail(&mut self, mods: &mut Mods, path: &str, why: &str) {
        if self.rx.as_ref().is_some_and(|r| r.path == path) {
            self.rx = None;
        }
        self.pending_fail(path, why);
        self.check(mods);
    }

    /// Кончившиеся загрузки — в `done`; каталог заново: мод пришёл или остался неполным (`ModGoalCheck`).
    fn check(&mut self, mods: &mut Mods) {
        let mut rescan = false;
        let mut i = 0;
        while i < self.goals.len() {
            let g = &self.goals[i];
            if g.failed.is_none() && (!g.listed || !g.need.is_empty()) {
                i += 1;
                continue;
            }
            let g = self.goals.remove(i);
            if g.list_only {
                continue;
            }
            rescan = true;
            if g.failed.is_none() {
                mark_off(&mods.root, &g.name);
            }
            self.done.push(Done {
                name: g.name,
                ok: g.failed.is_none(),
                why: g.failed,
            });
        }
        if rescan {
            mods.scan_local();
        }
    }
}

/// Файл мода боя хозяина для гостя LAN (`LanModFileAsk`): путь под одним из модов набора боя, файл на диске.
pub fn host_file(mods: &Mods, path: &str) -> Result<Vec<u8>, String> {
    let local = mods.battle().iter().find_map(|m| {
        let pre = format!("Mods/{}/", modrules::wire(m));
        mod_local(&mods.root, path, &pre)
    });
    let Some(local) = local else {
        return Err("не файл мода этой комнаты".into());
    };
    let meta = std::fs::metadata(&local).map_err(|_| "у хозяина нет этого файла".to_string())?;
    if meta.len() == 0 || meta.len() > FILE_MAX as u64 {
        return Err("файл больше предела".into());
    }
    std::fs::read(&local).map_err(|e| format!("не прочитан: {e}"))
}
