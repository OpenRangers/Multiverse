//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.

use super::mapfile;
use std::path::{Path, PathBuf};

/// Группа своих карт (`GroupCustom`): её нет ни в одном `Lang.dat`.
pub const GROUP_CUSTOM: i32 = 100;
/// Вкладка «СООБЩЕСТВО» (`GroupCloud`): карты библиотеки сервера и карты модов на диске.
pub const GROUP_CLOUD: i32 = 101;

/// Карта списка (`MapInfo`): файл, название, вкладка, длина
/// (`FormLoadRobot.Length*`, −1 — неизвестна), стороны, есть ли у карты скрипт Lua.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapInfo {
    pub file: String,
    pub title: String,
    pub group: i32,
    pub length: i32,
    pub sides: Vec<i32>,
    pub lua: bool,
}

/// Карта по умолчанию, когда списка нет (`LoadManifest`).
pub fn fallback_map() -> MapInfo {
    MapInfo {
        file: "Winter1_1e.cmap".into(),
        title: "Мерзлота".into(),
        group: 0,
        length: 4,
        sides: vec![1, 2],
        lua: false,
    }
}

/// Список карт комплекта (`file|title|group|length|sides`, UTF-8 с BOM): карты меньше чем с двумя сторонами пропускаются.
pub fn parse_manifest(text: &str) -> Vec<MapInfo> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|raw| {
            let t: Vec<&str> = raw.trim().split('|').collect();
            if t.len() < 5 {
                return None;
            }
            let sides: Vec<i32> = t[4]
                .split(',')
                .filter_map(|s| s.trim().parse().ok())
                .collect();
            (sides.len() >= 2).then(|| MapInfo {
                file: t[0].to_string(),
                title: t[1].to_string(),
                group: t[2].trim().parse().unwrap_or(0),
                length: t[3].trim().parse().unwrap_or(0),
                sides,
                lua: false,
            })
        })
        .collect()
}

/// Готовый комплект.
#[derive(Clone, Debug)]
pub struct Kit {
    pub root: PathBuf,
    pub exe: PathBuf,
    pub stamp: String,
    pub maps: Vec<MapInfo>,
}

pub fn exe_of(root: &Path) -> PathBuf {
    if let Some(p) = std::env::var_os("MV_MATRIX_EXE")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return p;
    }
    let a = root.join(r"FightsLab\build\MatrixGame\MatrixGame.exe");
    if a.is_file() {
        a
    } else {
        root.join(r"FightsLab\MatrixGame.exe")
    }
}

pub fn looks_like_kit(p: &Path) -> bool {
    p.join("MatrixNet.exe").is_file() && p.join("FightsLab").is_dir()
}

impl Kit {
    /// Открыть комплект `root`; не готов — текст, что сделать игроку.
    pub fn open(root: &Path) -> Result<Kit, String> {
        let exe = ready(root)?;
        let mut maps = std::fs::read_to_string(root.join(r"FightsLab\maps\manifest.txt"))
            .map(|t| parse_manifest(&t))
            .unwrap_or_default();
        maps.extend(custom_maps(root, &maps));
        let stamp = super::stamp::of_file(&exe);
        Ok(Kit {
            root: root.to_path_buf(),
            exe,
            stamp,
            maps,
        })
    }

    /// Свои карты заново (после раздачи, приёма, нового файла в папке).
    pub fn rescan(&mut self) {
        self.maps.retain(|m| m.group != GROUP_CUSTOM);
        let more = custom_maps(&self.root, &self.maps);
        self.maps.extend(more);
    }

    pub fn editor(&self) -> Option<PathBuf> {
        let p = self.root.join(r"FightsLab\maptools\MapEditor.exe");
        p.is_file().then_some(p)
    }

    /// Карта по имени файла (без учёта регистра).
    pub fn map(&self, file: &str) -> Option<&MapInfo> {
        self.maps.iter().find(|m| m.file.eq_ignore_ascii_case(file))
    }
}

/// Случайных карт в `Matrix\\Map` остаётся не больше (`KeepGenMaps` лаунчера).
pub const KEEP_GEN_MAPS: usize = 20;

pub fn prune_gen_maps(root: &Path, dirs: &[(PathBuf, bool)]) -> usize {
    match try_prune(root, dirs) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("MatrixNet: очистка карт отложена, не удалось проверить повторы: {e}");
            0
        }
    }
}

fn try_prune(root: &Path, dirs: &[(PathBuf, bool)]) -> std::io::Result<usize> {
    let got = received_maps(root);
    let mut gens = Vec::new();
    for e in std::fs::read_dir(root.join("Matrix").join("Map"))? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        if (mapfile::gen_map_name(&name) || got.contains(&name.to_lowercase()))
            && e.file_type()?.is_file()
        {
            gens.push((e.path(), name, e.metadata()?.modified()?));
        }
    }
    if gens.len() <= KEEP_GEN_MAPS {
        return Ok(0);
    }
    let mut named = std::collections::BTreeSet::new();
    for (dir, only_mp) in dirs {
        let entries = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        for e in entries {
            let e = e?;
            let low = e.file_name().to_string_lossy().to_lowercase();
            if !low.ends_with(".txt") || (*only_mp && !low.starts_with("mp_")) {
                continue;
            }
            let f = std::fs::File::open(e.path())?;
            let mut first = String::new();
            std::io::BufRead::read_line(&mut std::io::BufReader::new(f), &mut first)?;
            if !first.starts_with("# matrixnet replay") {
                continue;
            }
            if let Some(m) = super::replays::read_header(first.trim_end()).get("map") {
                named.insert(
                    m.rsplit(['\\', '/'])
                        .next()
                        .unwrap_or_default()
                        .to_lowercase(),
                );
            }
        }
    }
    gens.sort_by_key(|g| std::cmp::Reverse(g.2));
    Ok(gens
        .iter()
        .skip(KEEP_GEN_MAPS)
        .filter(|(p, name, _)| {
            !named.contains(&name.to_lowercase()) && std::fs::remove_file(p).is_ok()
        })
        .count())
}

/// Полученные чужие свои карты (`ReceivedCustomMaps`): имена (строчными), чья последняя запись в `cm_maps.txt` — `got`;
/// запись — словарь по имени без регистра, поздняя побеждает (полученная, а потом своя копия раздачи — своя).
pub fn received_maps(root: &Path) -> std::collections::BTreeSet<String> {
    let mut how = std::collections::BTreeMap::new();
    for (h, f) in cm_record(root) {
        how.insert(f.to_lowercase(), h);
    }
    how.into_iter()
        .filter(|(_, h)| h == "got")
        .map(|(f, _)| f)
        .collect()
}

/// Запись файлов своих карт, которые написал клиент (`CmRecord`): `made <имя>` — копия раздачи, `got <имя>` —
/// полученная от комнаты.
pub fn cm_record(root: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(root.join(r"FightsLab\cm_maps.txt"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (how, f) = l.trim_end().split_once(' ')?;
            (!f.contains(' ') && mapfile::custom_map_name(f))
                .then(|| (how.to_string(), f.to_string()))
        })
        .collect()
}

/// Строка в запись своих карт (`CmNote`).
pub fn cm_note(root: &Path, how: &str, file: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join(r"FightsLab\cm_maps.txt"))
    {
        let _ = write!(f, "{how} {file}\r\n");
    }
}

/// Свои карты (`ScanCustomMaps`): файлы `.cmap` из `Matrix\Map`, которых нет в списке `known` и которые не копии
/// раздачи; стороны — из файла (меньше двух — не карта). Полученная от комнаты зовётся по имени без дайджеста.
pub fn custom_maps(root: &Path, known: &[MapInfo]) -> Vec<MapInfo> {
    let Ok(rd) = std::fs::read_dir(root.join("Matrix").join("Map")) else {
        return vec![];
    };
    let made: Vec<String> = cm_record(root)
        .into_iter()
        .filter(|(h, _)| h == "made")
        .map(|(_, f)| f.to_lowercase())
        .collect();
    let mut found: Vec<MapInfo> = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // Маска `*.cmap` Windows ловит и длинные расширения.
        if !name.to_lowercase().ends_with(".cmap")
            || known.iter().any(|m| m.file.eq_ignore_ascii_case(&name))
            || made.contains(&name.to_lowercase())
        {
            continue;
        }
        let Some((sides, lua)) = mapfile::sides_of(&e.path()) else {
            continue;
        };
        if sides.len() < 2 {
            continue;
        }
        let title = if mapfile::custom_map_name(&name) {
            let u = name.rfind('_').unwrap_or(name.len());
            name[3..u].to_string()
        } else {
            name[..name.len() - 5].to_string()
        };
        found.push(MapInfo {
            file: name,
            title,
            group: GROUP_CUSTOM,
            length: -1,
            sides,
            lua,
        });
    }
    found.sort_by_key(|m| m.title.to_lowercase());
    found
}

pub fn hand_own_map(root: &Path, m: &MapInfo) -> Result<MapInfo, String> {
    if m.group != GROUP_CUSTOM {
        return Ok(m.clone());
    }
    let dir = root.join("Matrix").join("Map");
    let data = std::fs::read(dir.join(&m.file)).map_err(|e| e.to_string())?;
    let sha = mapfile::sha256_hex(&data);
    if mapfile::custom_map_name(&m.file) && sha.starts_with(mapfile::custom_digest(&m.file)) {
        return Ok(m.clone());
    }
    let name = mapfile::custom_file_for(&m.file, &sha, 16);
    let p = dir.join(&name);
    if p.is_file() {
        let have = std::fs::read(&p).map_err(|e| e.to_string())?;
        if mapfile::sha256_hex(&have) != sha {
            return Err(format!("под именем {name} лежит другой файл"));
        }
    } else {
        std::fs::write(&p, &data).map_err(|e| e.to_string())?;
        cm_note(root, "made", &name);
    }
    Ok(MapInfo {
        file: name,
        ..m.clone()
    })
}

pub fn thumb(root: &Path, file: &str) -> Option<mv_media::Rgba> {
    let name = Path::new(file).file_name()?.to_string_lossy().into_owned();
    if name != file || name.contains(['\\', '/', ':']) {
        return None;
    }
    let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
    let maps = root.join(r"FightsLab\maps");
    let mapdir = root.join("Matrix").join("Map");
    for p in [
        maps.join(format!("{stem}.jpg")),
        maps.join(format!("{stem}.png")),
        mapdir.join(format!("{stem}.jpg")),
        mapdir.join(format!("{stem}.png")),
    ] {
        if let Some(im) = std::fs::read(&p)
            .ok()
            .and_then(|b| image::load_from_memory(&b).ok())
        {
            return Some(fit145(im.to_rgba8()));
        }
    }
    thumb_of_map(&std::fs::read(mapdir.join(&name)).ok()?)
}

/// Картинка файла карты 145×145: своя картинка пака (`ui/preview.png`) или рисунок рельефа.
pub fn thumb_of_map(data: &[u8]) -> Option<mv_media::Rgba> {
    if let Some(png) = mapfile::preview(data)
        && let Ok(im) = image::load_from_memory(&png)
    {
        return Some(fit145(im.to_rgba8()));
    }
    let rgb = mapfile::thumb_rgb(data, 145, 145)?;
    let px = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|c| [c[0], c[1], c[2], 255])
        .collect();
    Some(mv_media::Rgba { w: 145, h: 145, px })
}

/// Картинка — к 145×145, непрозрачной.
pub fn fit145(raw: image::RgbaImage) -> mv_media::Rgba {
    let raw = if (raw.width(), raw.height()) == (145, 145) {
        raw
    } else {
        image::imageops::resize(&raw, 145, 145, image::imageops::FilterType::Triangle)
    };
    let mut px = raw.into_raw();
    for a in px.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    mv_media::Rgba { w: 145, h: 145, px }
}

/// Комплект `root` готов к бою: есть движок и файлы первого запуска (`CFG\robots.dat`, `DATA\robots.pkg`, список
/// карт) — путь к движку; иначе текст, что сделать игроку. Без штампа и списка карт: так движок ищет и бой кампании.
pub fn ready(root: &Path) -> Result<PathBuf, String> {
    if !root.is_dir() {
        return Err(format!(
            "Папка комплекта MatrixNet не найдена:\n{}\n\nУкажите папку, где лежит MatrixNet.exe.",
            root.display()
        ));
    }
    let exe = exe_of(root);
    if !exe.is_file() {
        return Err(format!(
            "В папке {} нет движка боя FightsLab\\build\\MatrixGame\\MatrixGame.exe.\n\nНужен распакованный комплект \
             MatrixNet v1.1.4 (папка с MatrixNet.exe). Если движок там был, его мог убрать антивирус.",
            root.display()
        ));
    }
    if let Some(f) = lacks(root) {
        return Err(format!(
            "Комплект MatrixNet ещё не готов: в папке {} нет {f}.\n\nОткройте в главном меню «Планетарные бои» и нажмите \
             «Мультиплеер»: Multiverse подготовит его сам.",
            root.display()
        ));
    }
    Ok(exe)
}

/// Чего не хватает из файлов первого запуска ([`super::prepare`]).
pub fn lacks(root: &Path) -> Option<&'static str> {
    let first_run = [
        "CFG\\robots.dat",
        "DATA\\robots.pkg",
        "FightsLab\\maps\\manifest.txt",
    ];
    first_run.into_iter().find(|f| !root.join(f).is_file())
}

/// Текстуры первого запуска дописаны: этот файл — последний из них (`dist/SetupArt.cs` MatrixNet). Бой идёт и без них,
/// но цвета сторон неполные.
pub fn painted(root: &Path) -> bool {
    root.join("Matrix\\IFace\\flautopan.png").is_file()
}

/// Папка комплекта MatrixNet в архиве Multiverse — рядом с программой.
pub const BUNDLED: &str = "MatrixNet";

/// Комплект рядом с программой, если он там есть.
pub fn bundled() -> Option<PathBuf> {
    let root = std::env::current_exe().ok()?.parent()?.join(BUNDLED);
    looks_like_kit(&root).then_some(root)
}

/// Где искать комплект, по порядку (без повторов): `MV_MATRIXNET_DIR`, папка вокруг
/// `MV_MATRIX_EXE`, комплект из архива Multiverse ([`BUNDLED`] рядом с программой — раньше соседей игры: у всех
/// игроков партии один движок боя), сохранённая папка, соседи папки игры и папки программы, известные места — на один уровень вглубь.
pub fn candidates(saved: Option<&Path>, game: Option<&Path>) -> Vec<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf));
    candidates_in(saved, game, exe_dir.as_deref())
}

/// [`candidates`] с папкой программы `exe_dir` (тест подставляет свою).
fn candidates_in(
    saved: Option<&Path>,
    game: Option<&Path>,
    exe_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| {
        if looks_like_kit(&p) && !out.iter().any(|q| q == &p) {
            out.push(p);
        }
    };
    if let Some(p) = std::env::var_os("MV_MATRIXNET_DIR") {
        push(PathBuf::from(p));
    }
    if let Some(p) = std::env::var_os("MV_MATRIX_EXE").map(PathBuf::from) {
        for up in p.ancestors().skip(1).take(4) {
            push(up.to_path_buf());
        }
    }
    if let Some(dir) = exe_dir {
        push(dir.join(BUNDLED));
    }
    if let Some(p) = saved {
        push(p.to_path_buf());
    }
    let mut parents: Vec<PathBuf> = Vec::new();
    if let Some(g) = game.and_then(Path::parent) {
        parents.push(g.to_path_buf());
    }
    if let Some(dir) = exe_dir {
        parents.extend(dir.ancestors().take(5).map(Path::to_path_buf));
    }
    for d in ["C:\\Games", "D:\\Games", "C:\\", "D:\\"] {
        parents.push(PathBuf::from(d));
    }
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        for d in ["Desktop", "Downloads", "Documents"] {
            parents.push(home.join(d));
        }
    }
    for dir in parents {
        push(dir.clone());
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut subs: Vec<PathBuf> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        subs.sort();
        for s in subs {
            push(s);
        }
    }
    out
}

/// Настройки мультиплеера Multiverse (`<папка пользователя>\matrixnet.txt`, строки `ключ=значение`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub name: String,
    pub kit: String,
    pub map: String,
    pub lan_ip: String,
    /// Выбор модов боя и вида.
    pub mods: String,
    /// Журналы боёв на сервер не отправлять (`sendlogs=0`; по умолчанию отправлять, как у лаунчера). Выбор теперь —
    /// в настройках игры; строка нужна для перехода, пока ключа там нет.
    pub nologs: bool,
    /// Случайный id игрока для журналов боёв (16 hex, делается при первом бое, `playerid`).
    pub playerid: String,
    /// Не сохранять пустые настройки поверх файла, который не удалось прочитать.
    pub read_error: Option<String>,
}

fn read_optional(path: &Path) -> std::io::Result<String> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        result => result,
    }
}

/// Временный файл рядом с назначением. При любой ошибке прежняя версия остаётся на месте.
pub(super) fn replace_with(
    path: &Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!(
        "part.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = std::fs::File::create_new(&tmp)?;
    let result = write(&mut file).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub(super) fn replace(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    replace_with(path, |f| f.write_all(data))
}

impl Settings {
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        // Файл, сохранённый блокнотом или PowerShell, начинается с метки UTF-8.
        for l in text.trim_start_matches('\u{feff}').lines() {
            let Some((k, v)) = l.split_once('=') else {
                continue;
            };
            let v = v.trim().to_string();
            match k.trim() {
                "name" => s.name = v,
                // `server=` прежних файлов не читается: сервер боёв — хост «Сервера мультиплеера» настроек.
                // Из этой папки запускается программа боя: сетевой путь мог вписать не игрок.
                "kit" if v.starts_with("\\\\") || v.starts_with("//") => {
                    eprintln!("бои: папка комплекта в сети не берётся: {v}");
                }
                "kit" => s.kit = v,
                "map" => s.map = v,
                "lan_ip" => s.lan_ip = v,
                "mods" => s.mods = v,
                "sendlogs" => s.nologs = v == "0",
                "playerid" => s.playerid = v,
                _ => {}
            }
        }
        s
    }

    pub fn text(&self) -> String {
        format!(
            "# Multiverse: мультиплеер планетарных боёв (MatrixNet)\nname={}\nkit={}\nmap={}\nlan_ip={}\nmods={}\n\
             sendlogs={}\n{}",
            self.name,
            self.kit,
            self.map,
            self.lan_ip,
            self.mods,
            u8::from(!self.nologs),
            if self.playerid.is_empty() {
                String::new()
            } else {
                format!("playerid={}\n", self.playerid)
            }
        )
    }

    fn path() -> Option<PathBuf> {
        crate::screens::main_menu::profile_dir().map(|p| p.join("matrixnet.txt"))
    }

    /// Прочитать (тесты профиль пользователя не трогают); нет файла — пусто.
    pub fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        Self::path().map_or_else(Self::default, |p| Self::read_path(&p))
    }

    fn read_path(path: &Path) -> Self {
        match read_optional(path) {
            Ok(text) => Self::parse(&text),
            Err(e) => Self {
                read_error: Some(format!("Не удалось прочитать настройки MatrixNet: {e}")),
                ..Self::default()
            },
        }
    }

    fn save_path(&self, path: &Path) -> Result<(), String> {
        if let Some(error) = &self.read_error {
            return Err(error.clone());
        }
        replace(path, self.text().as_bytes())
            .map_err(|e| format!("Настройки MatrixNet не сохранены: {e}"))
    }

    pub fn save(&self) -> Result<(), String> {
        if cfg!(test) {
            return Ok(());
        }
        let path = Self::path().ok_or("Не найдена папка настроек MatrixNet")?;
        self.save_path(&path)
    }
}

/// Сервер боёв MatrixNet: хост «Сервера мультиплеера» настроек игры и порт директории
/// MatrixNet; сервера в настройках нет (игра со своего компьютера) — прежнее умолчание лаунчера. Сохранённый `server=`
/// файла `matrixnet.txt` не читается; `MV_SERVER` подменяет хост сразу (проверки без рук).
pub fn server() -> String {
    match crate::screens::settings::server() {
        Some(a) => {
            let host = a.rsplit_once(':').map_or(a.as_str(), |(h, _)| h);
            format!("{host}:{}", super::wire::DIR_PORT)
        }
        None => super::wire::DEFAULT_SERVER.into(),
    }
}

/// Имя гостя для первого входа (`GuestName`): `Guest` и пять цифр.
pub fn guest_name(seed: u64) -> String {
    format!("Guest{}", 10_000 + seed % 90_000)
}

/// Жетонов мест в файле не больше (`SEAT_KEEP`): старые уходят первыми.
pub const SEAT_KEEP: usize = 16;

/// Жетон места боя (`SeatTokenOk`): 16 строчных шестнадцатеричных знаков.
pub fn seat_token_ok(t: &str) -> bool {
    t.len() == 16
        && t.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Ключ жетона (`SeatKey`): сервер `адрес:порт`, номер комнаты и имя — с `|` на конце.
pub fn seat_key(server: &str, room: i32, name: &str) -> String {
    format!("{server}|{room}|{name}|")
}

/// Файл жетонов с новым (`TakeSeatToken`): прежний жетон того же ключа уходит, новый — в конец, не больше
/// [`SEAT_KEEP`] строк.
pub fn seats_with(text: &str, key: &str, token: &str) -> String {
    let line = format!("{key}{token}");
    let mut keep: Vec<&str> = text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with(key))
        .collect();
    keep.push(&line);
    let from = keep.len().saturating_sub(SEAT_KEEP);
    let mut out = keep[from..].join("\n");
    out.push('\n');
    out
}

/// Жетон ключа в файле (`KeptSeatToken`); нет — пусто.
pub fn seat_in(text: &str, key: &str) -> String {
    text.lines()
        .filter_map(|l| l.strip_prefix(key))
        .find(|t| seat_token_ok(t))
        .unwrap_or_default()
        .to_string()
}

fn seats_path() -> Option<PathBuf> {
    crate::screens::main_menu::profile_dir().map(|p| p.join("matrixnet_seats.txt"))
}

/// Запомнить жетон места в папке пользователя (тесты профиль не трогают).
pub fn keep_seat(server: &str, room: i32, name: &str, token: &str) -> Result<(), String> {
    if cfg!(test) || !seat_token_ok(token) {
        return Ok(());
    }
    let path = seats_path().ok_or("Не найдена папка настроек MatrixNet")?;
    update_seats(&path, &seat_key(server, room, name), token)
        .map_err(|e| format!("Место для возврата в бой не сохранено: {e}"))
}

fn update_seats(path: &Path, key: &str, token: &str) -> std::io::Result<()> {
    let old = read_optional(path)?;
    replace(path, seats_with(&old, key, token).as_bytes())
}

/// Жетон места, запомненный для комнаты сервера; нет — пусто.
pub fn kept_seat(server: &str, room: i32, name: &str) -> String {
    if cfg!(test) {
        return String::new();
    }
    seats_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| seat_in(&t, &seat_key(server, room, name)))
        .unwrap_or_default()
}
