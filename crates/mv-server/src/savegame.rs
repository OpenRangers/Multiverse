use anyhow::Context;
use mv_world::World;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::Path;
use tracing::{info, warn};

/// История полётов игроков: игрок → записи от старой к новой.
pub type FilmHistory = BTreeMap<mv_proto::PlayerId, Vec<mv_proto::FilmRecord>>;

/// История полётов в памяти сервера: записи игрока — общим куском (`Arc`), снимок для фоновой записи сохранения — без
/// копирования плёнок. В файле — как [`FilmHistory`].
pub type SharedHistory = BTreeMap<mv_proto::PlayerId, std::sync::Arc<Vec<mv_proto::FilmRecord>>>;

/// [`FilmHistory`] → [`SharedHistory`].
pub fn share(h: FilmHistory) -> SharedHistory {
    h.into_iter()
        .map(|(k, v)| (k, std::sync::Arc::new(v)))
        .collect()
}

type Films<'a> = BTreeMap<mv_proto::PlayerId, &'a [mv_proto::FilmRecord]>;

/// Схема файла сохранения.
pub const SCHEMA: &str = "mv-save-1";

/// Расширение файла сохранения.
pub const EXT: &str = "mvsave";

/// Шапка сохранения — первая строка файла.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub schema: String,
    /// Имя записи (имя файла без расширения).
    pub name: String,
    pub day: u32,
    /// Имя игрока, сохранившего партию, и раса его корабля.
    pub pilot: String,
    pub race: String,
    /// Общая казна партии, без неё — деньги корабля игрока.
    pub money: i64,
    #[serde(default)]
    pub place: String,
}

type MilitaryOrder = BTreeMap<mv_world::PlanetId, Vec<mv_world::ShipId>>;

/// Только для .mvsave. Старый сервер и peek читают обычную шапку и пропускают
/// добавочные поля. Сам слепок мира, история полётов и протокол не меняются.
#[derive(Serialize, Deserialize)]
struct FileHeader {
    #[serde(flatten)]
    head: Header,
    /// Набор комнаты для автономной выгрузки .sav. Пустая строка означает
    /// партию без модов. Если поля нет, файл старый и набор неизвестен.
    vanilla_mods: Option<String>,
    military_order: Option<MilitaryOrder>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quest_military_order: Option<MilitaryOrder>,
}

fn restore_order(world: &mut World, order: Option<MilitaryOrder>) {
    if let Some(order) = order {
        // Пустой список новой партии тоже значим.
        world.military_order = order;
    } else {
        // В старых файлах порядка нет. Восстанавливаем как при импорте .sav.
        mv_world::ai::galaxy::rebuild_military_order(world);
    }
}

/// Шапка сохранения мира `w` с именем записи `name`: игрок и казна — хоста партии (первого игрока), кто бы ни
/// сохранял; `place` — место сохранившего ([`mv_world::World::save_place`]).
pub fn header(w: &World, name: &str, place: String) -> Header {
    let pl = w.players.values().next();
    let ship = pl.and_then(|p| w.ships.get(&p.ship));
    Header {
        schema: SCHEMA.into(),
        name: name.to_string(),
        day: w.day,
        pilot: pl.map(|p| p.name.clone()).unwrap_or_default(),
        race: ship.map(|s| race_name(s.race)).unwrap_or_default(),
        money: w
            .treasury
            .or(ship.map(|s| i64::from(s.ai.money)))
            .unwrap_or(0),
        place,
    }
}

/// Файл сохранения в память — те же строки, что пишет [`write`].
pub fn to_bytes(world: &World, head: &Header, history: &FilmHistory) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    write_save(
        &mut out,
        world,
        head,
        history.iter().map(|(&k, v)| (k, v.as_slice())).collect(),
        crate::hub::MAX_RAW,
    )?;
    Ok(out)
}

/// [`to_bytes`] с историей сервера.
pub fn to_bytes_shared(
    world: &World,
    head: &Header,
    history: &SharedHistory,
) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    write_save(
        &mut out,
        world,
        head,
        history.iter().map(|(&k, v)| (k, v.as_slice())).collect(),
        crate::hub::MAX_RAW,
    )?;
    Ok(out)
}

/// Раса корабля строкой заголовка сейва (эмблема строки окна сохранений `Bm.FormSave2.2<раса>N`).
pub fn race_name(race: i32) -> String {
    ["Maloc", "Peleng", "People", "Fei", "Gaal"]
        .get(race.clamp(0, 4) as usize)
        .copied()
        .unwrap_or("People")
        .to_string()
}

/// Записать мир в `path` с шапкой `head`: сперва во временный файл рядом, потом переименование (обрыв записи не портит
/// прежнее сохранение).
pub fn write(
    world: &World,
    head: &Header,
    history: &FilmHistory,
    path: &Path,
) -> anyhow::Result<()> {
    write_path(
        world,
        head,
        history.iter().map(|(&k, v)| (k, v.as_slice())).collect(),
        path,
        0,
    )
}

/// [`write`] с историей сервера.
pub fn write_shared(
    world: &World,
    head: &Header,
    history: &SharedHistory,
    path: &Path,
) -> anyhow::Result<()> {
    write_shared_with(world, head, history, path, 0)
}

/// [`write_shared`], где перед заменой имени — когда временный файл записан целиком — выполняется сдвиг
/// прежних быстрых сохранений.
pub fn write_shared_with(
    world: &World,
    head: &Header,
    history: &SharedHistory,
    path: &Path,
    slots: u8,
) -> anyhow::Result<()> {
    write_path(
        world,
        head,
        history.iter().map(|(&k, v)| (k, v.as_slice())).collect(),
        path,
        slots,
    )
}

/// До установки нового файла помним каждое переименование. Старшие слоты,
/// у которых нет следующего места, сохраняются до конца операции.
#[derive(Default)]
struct Rotation {
    changes: Vec<(std::path::PathBuf, std::path::PathBuf)>,
    discard: Vec<std::path::PathBuf>,
}

impl Rotation {
    fn rename(&mut self, from: &Path, to: &Path, until: std::time::Instant) -> anyhow::Result<()> {
        replace_until(from, to, until)?;
        self.changes.push((from.to_owned(), to.to_owned()));
        Ok(())
    }

    fn clear(&mut self, path: &Path, until: std::time::Instant) -> anyhow::Result<()> {
        if path.try_exists()? {
            let (tmp, file) = temporary(path)?;
            drop(file);
            if let Err(e) = self.rename(path, &tmp, until) {
                let _ = std::fs::remove_file(tmp);
                return Err(e);
            }
            self.discard.push(tmp);
        }
        Ok(())
    }

    // Чужой .sav не должен оказаться спутником нового .mvsave, иначе экспорт затрёт его.
    fn keep_foreign(&mut self, path: &Path, until: std::time::Instant) -> anyhow::Result<()> {
        let sav = path.with_extension("sav");
        if path.try_exists()? || !sav.try_exists()? {
            return Ok(());
        }
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        for n in 1..1000 {
            let to = path.with_file_name(match n {
                1 => format!("{stem} (ваниль).sav"),
                n => format!("{stem} (ваниль {n}).sav"),
            });
            if !to.try_exists()? && !to.with_extension(EXT).try_exists()? {
                self.rename(&sav, &to, until)?;
                info!("сейв игрока {} теперь {}", sav.display(), to.display());
                return Ok(());
            }
        }
        anyhow::bail!("не найдено свободное имя для сохранения обычной игры")
    }

    fn shift(
        &mut self,
        dir: &Path,
        slots: u8,
        previews: bool,
        until: std::time::Instant,
    ) -> anyhow::Result<()> {
        for k in (1..=slots.min(9)).rev() {
            let from = dir.join(format!("{}.{EXT}", mv_proto::quick_name(k)));
            if !from.try_exists()? {
                continue;
            }
            let to = dir.join(format!("{}.{EXT}", mv_proto::quick_name(k + 1)));
            self.keep_foreign(&to, until)?;
            let extensions: &[&str] = if previews {
                &[EXT, "sav", "png", "map.png"]
            } else {
                &[EXT, "sav"]
            };
            for ext in extensions {
                let old = from.with_extension(ext);
                let next = to.with_extension(ext);
                self.clear(&next, until)?;
                if *ext == EXT || old.try_exists()? {
                    self.rename(&old, &next, until)?;
                }
            }
        }
        Ok(())
    }

    fn finish(mut self) {
        self.changes.clear();
        for tmp in &self.discard {
            if let Err(e) = std::fs::remove_file(tmp) {
                warn!("временный файл {}: {e}", tmp.display());
            }
        }
    }
}

impl Drop for Rotation {
    fn drop(&mut self) {
        let until = std::time::Instant::now() + BUSY;
        for (from, to) in self.changes.iter().rev() {
            // Если возврат одного файла невозможен, не затереть его следующим переименованием.
            if !matches!(from.try_exists(), Ok(false)) || replace_until(to, from, until).is_err() {
                warn!("не удалось вернуть {} из {}", from.display(), to.display());
            }
        }
    }
}

/// Поставить полностью записанный файл на место. Клиент хаба сдвигает также снимки.
pub fn install_save(tmp: &Path, path: &Path, slots: u8, previews: bool) -> anyhow::Result<()> {
    let mut rotation = Rotation::default();
    let until = std::time::Instant::now() + BUSY;
    if slots != 0 {
        rotation.shift(
            path.parent().context("нет папки сохранений")?,
            slots,
            previews,
            until,
        )?;
    }
    rotation.keep_foreign(path, until)?;
    replace_file(tmp, path)?;
    rotation.finish();
    Ok(())
}

/// Свой файл в той же папке для каждой записи, в том числе из второго процесса.
fn temporary(path: &Path) -> std::io::Result<(std::path::PathBuf, std::fs::File)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!(".mv-{}-{id}.tmp", std::process::id()));
        match std::fs::File::create_new(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

/// На место прежнего файла попадает только полностью записанная копия.
fn atomic_write(
    path: &Path,
    write: impl FnOnce(&mut std::io::BufWriter<std::fs::File>) -> anyhow::Result<()>,
    install: impl FnOnce(&Path) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let (tmp, file) = temporary(path)?;
    let result = (|| {
        let mut out = std::io::BufWriter::new(file);
        write(&mut out)?;
        out.into_inner()?.sync_all()?;
        install(&tmp)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub(crate) fn write_bytes(path: &Path, raw: &[u8]) -> anyhow::Result<()> {
    atomic_write(
        path,
        |out| Ok(out.write_all(raw)?),
        |tmp| replace_file(tmp, path),
    )
}

fn write_path(
    world: &World,
    head: &Header,
    history: Films<'_>,
    path: &Path,
    slots: u8,
) -> anyhow::Result<()> {
    // Игроку — имя сохранения: путь ему ни к чему и в окно не влезает; он в журнале.
    let title = || {
        tracing::warn!("сохранение не записано: {}", path.display());
        let name = path.file_stem().unwrap_or_default();
        format!("«{}»", name.to_string_lossy())
    };
    atomic_write(
        path,
        |out| write_save(out, world, head, history, crate::hub::MAX_RAW),
        |tmp| install_save(tmp, path, slots, false),
    )
    .with_context(title)
}

/// Поставить готовый файл `from` на место `to`. Прежний файл на миг бывает занят (антивирус, резервная копия, просмотр):
/// Windows тогда отказывает в доступе — ждём до [`BUSY`] и пробуем снова.
pub fn replace_file(from: &Path, to: &Path) -> anyhow::Result<()> {
    replace_until(from, to, std::time::Instant::now() + BUSY)
}

/// То же со сроком `until`: он один на все файлы, которые двигают вместе.
pub fn replace_until(from: &Path, to: &Path, until: std::time::Instant) -> anyhow::Result<()> {
    loop {
        match std::fs::rename(from, to) {
            Err(e) if busy(&e) && std::time::Instant::now() < until => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) if busy(&e) => {
                tracing::warn!("{}: {e}", to.display());
                anyhow::bail!("файл занят другой программой");
            }
            r => return Ok(r?),
        }
    }
}

pub const BUSY: std::time::Duration = std::time::Duration::from_millis(1500);

/// Отказ в доступе или «файл занят» (32, 33) — временные; на Linux занятый файл замене не мешает.
fn busy(e: &std::io::Error) -> bool {
    cfg!(windows)
        && (e.kind() == std::io::ErrorKind::PermissionDenied
            || matches!(e.raw_os_error(), Some(32 | 33)))
}

trait SaveOutput: Write {
    fn truncate_at(&mut self, len: u64) -> std::io::Result<()>;
}

impl SaveOutput for Vec<u8> {
    fn truncate_at(&mut self, len: u64) -> std::io::Result<()> {
        self.truncate(len as usize);
        Ok(())
    }
}

impl SaveOutput for std::io::BufWriter<std::fs::File> {
    fn truncate_at(&mut self, len: u64) -> std::io::Result<()> {
        use std::io::Seek;
        self.seek(std::io::SeekFrom::Start(len))?;
        self.get_ref().set_len(len)
    }
}

struct Limited<W> {
    out: W,
    left: u64,
    overflow: bool,
}

impl<W: Write> Write for Limited<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if buf.len() as u64 > self.left {
            self.overflow = true;
            return Err(std::io::Error::other("превышен сетевой предел сохранения"));
        }
        let n = self.out.write(buf)?;
        self.left -= n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

// Лишь при переполнении. Считаем байты JSON вместе с ключами игроков и разделителями.
// Крупная запись, которая не влезла, не мешает сохранить более короткие.
fn recent<'a>(
    history: &Films<'a>,
    budget: u64,
) -> anyhow::Result<BTreeMap<mv_proto::PlayerId, Vec<&'a mv_proto::FilmRecord>>> {
    let mut all = Vec::new();
    for (&id, &records) in history {
        for (i, record) in records.iter().enumerate() {
            all.push((record.film.day, i, id, record));
        }
    }
    all.sort_unstable_by_key(|&(day, i, id, _)| std::cmp::Reverse((day, i, id)));
    let mut left = budget.saturating_sub(3); // перевод строки и {}
    let mut kept: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (_, _, id, record) in all {
        let overhead = if kept.contains_key(&id) {
            1
        } else {
            id.to_string().len() as u64 + 5 + u64::from(!kept.is_empty())
        };
        if left <= overhead {
            continue;
        }
        let mut measured = Limited {
            out: std::io::sink(),
            left: left - overhead,
            overflow: false,
        };
        let size = serde_json::to_writer(&mut measured, record);
        if measured.overflow {
            continue;
        }
        size?;
        left = measured.left;
        kept.entry(id).or_default().push(record);
    }
    for records in kept.values_mut() {
        records.reverse();
    }
    Ok(kept)
}

fn write_save(
    dst: &mut impl SaveOutput,
    world: &World,
    head: &Header,
    history: Films<'_>,
    limit: u64,
) -> anyhow::Result<()> {
    let header = FileHeader {
        head: head.clone(),
        vanilla_mods: Some(world.mods_line.clone()),
        military_order: Some(world.military_order.clone()),
        quest_military_order: world.quest_snapshot().map(|w| w.military_order.clone()),
    };
    let mut out = Limited {
        out: dst,
        left: limit,
        overflow: false,
    };
    serde_json::to_writer(&mut out, &header)?;
    anyhow::ensure!(
        limit - out.left < HEADER_LIMIT,
        "слишком большая шапка партии"
    );
    out.write_all(b"\n")?;
    serde_json::to_writer(Gauge::new(&mut out), world)?;
    if history.is_empty() {
        return Ok(());
    }
    let budget = out.left;
    // Обычный путь — один проход без второй копии истории в памяти.
    let written = out
        .write_all(b"\n")
        .map_err(serde_json::Error::io)
        .and_then(|()| serde_json::to_writer(&mut out, &history));
    if !out.overflow {
        written?;
        return Ok(());
    }
    let kept = recent(&history, budget)?;
    out.out.truncate_at(limit - budget)?;
    out.left = budget;
    out.overflow = false;
    if !kept.is_empty() {
        out.write_all(b"\n")?;
        serde_json::to_writer(&mut out, &kept)?;
    }
    Ok(())
}

/// Шапка сохранения (первая строка) — для списка, без чтения мира.
pub fn peek(path: &Path) -> anyhow::Result<Header> {
    let file = std::fs::File::open(path).with_context(|| format!("{}", path.display()))?;
    let mut line = String::new();
    std::io::BufReader::new(file).read_line(&mut line)?;
    let head: Header =
        serde_json::from_str(&line).with_context(|| format!("{}", path.display()))?;
    anyhow::ensure!(
        head.schema == SCHEMA,
        "{}: схема {}, ожидалась {SCHEMA}",
        path.display(),
        head.schema
    );
    Ok(head)
}

/// Моды партии в сохранении `path` — из шапки, мир не читается; `None` — файл старый, набора в нём нет.
pub fn mods_of(path: &Path) -> Option<Vec<String>> {
    let mut line = String::new();
    let file = std::fs::File::open(path).ok()?;
    std::io::BufReader::new(file).read_line(&mut line).ok()?;
    let head: FileHeader = serde_json::from_str(&line).ok()?;
    head.vanilla_mods.map(|l| mv_data::install::split_mods(&l))
}

/// Имена рейнджеров партии в сохранении `path` (шапка называет только хоста, [`header`]): без разбора мира целиком.
pub fn player_names(path: &Path) -> anyhow::Result<Vec<String>> {
    let file = std::fs::File::open(path).with_context(|| format!("{}", path.display()))?;
    let mut r = std::io::BufReader::new(file);
    let mut line = String::new();
    r.read_line(&mut line)?;
    line.clear();
    r.read_line(&mut line)?;
    let v: serde_json::Value =
        serde_json::from_str(&line).with_context(|| format!("{}", path.display()))?;
    let name = |p: &serde_json::Value| p.get("name")?.as_str().map(str::to_string);
    Ok(match v.get("players") {
        Some(serde_json::Value::Object(m)) => m.values().filter_map(name).collect(),
        Some(serde_json::Value::Array(a)) => a.iter().filter_map(name).collect(),
        _ => Vec::new(),
    })
}

/// Пилот загрузки сохранения `path` игроком `me`:
/// есть в партии рейнджер `me` — он; иначе пилот шапки (сохранение другого пилота, одиночная игра).
pub fn load_pilot(path: &Path, head_pilot: &str, me: &str) -> String {
    let me = me.trim();
    if !me.is_empty()
        && me != head_pilot
        && player_names(path).is_ok_and(|n| n.iter().any(|x| x == me))
    {
        return me.to_string();
    }
    head_pilot.to_string()
}

/// Прочитать сохранение: шапка и мир без данных установки.
pub fn read(path: &Path) -> anyhow::Result<(Header, World)> {
    read_all(path).map(|(h, w, _)| (h, w))
}

/// Прочитать сохранение: шапка, мир без данных установки и история полётов (в старых файлах — пусто).
pub fn read_all(path: &Path) -> anyhow::Result<(Header, World, FilmHistory)> {
    read_file(path, None)
}

/// Мир для копии .sav. Только записываем название набора в копию.
/// При обычной загрузке выбор модов по-прежнему задаёт сервер.
pub fn read_for_export(path: &Path, game: &Path) -> anyhow::Result<World> {
    read_file(path, Some(game)).map(|(_, world, _)| world)
}

/// Чтение JSON партии с пределом на число записей: короткая запись предмета — 25 байт файла и сотни в памяти, поэтому
/// предела на размер файла мало. У настоящих сохранений на 128 игроков записей 3,1 млн, в одном списке — до 2 100.
struct Gauge<R> {
    inner: R,
    /// Внутри строки; следующий знак строки экранирован.
    text: bool,
    esc: bool,
    /// Записей (объектов и списков) в каждом открытом списке и всего.
    open: Vec<u32>,
    all: u32,
    exceeded: bool,
}

const HEADER_LIMIT: u64 = 1 << 20;
const IN_ONE: u32 = 20_000;
const IN_ALL: u32 = 8_000_000;

impl<R> Gauge<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            text: false,
            esc: false,
            open: vec![0],
            all: 0,
            exceeded: false,
        }
    }

    fn step(&mut self, b: u8) -> bool {
        if self.text {
            match b {
                _ if self.esc => self.esc = false,
                b'\\' => self.esc = true,
                b'"' => self.text = false,
                _ => {}
            }
            return true;
        }
        match b {
            b'"' => self.text = true,
            b'[' | b'{' => {
                self.all += 1;
                let n = self.open.last_mut().map_or(0, |n| {
                    *n += 1;
                    *n
                });
                self.open.push(0);
                return n <= IN_ONE && self.all <= IN_ALL;
            }
            b']' | b'}' if self.open.len() > 1 => {
                self.open.pop();
            }
            _ => {}
        }
        true
    }

    fn valid_prefix(&mut self, buf: &[u8]) -> usize {
        buf.iter().position(|&b| !self.step(b)).unwrap_or(buf.len())
    }

    fn limit_error() -> std::io::Error {
        std::io::Error::other("в файле партии слишком много записей")
    }
}

// Тот же предел до замены файла и сдвига быстрых сохранений, без второй копии мира.
impl<W: Write> Write for Gauge<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.valid_prefix(buf) < buf.len() {
            return Err(Self::limit_error());
        }
        self.inner.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl<R: std::io::Read> std::io::Read for Gauge<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.exceeded {
            return Err(Self::limit_error());
        }
        let n = self.inner.read(buf)?;
        let valid = self.valid_prefix(&buf[..n]);
        if valid < n {
            // В той же порции может быть конец мира. Отдаём его, а на первой
            // лишней записи (возможно, уже в плёнках) чтение останавливаем.
            self.exceeded = true;
            if valid == 0 {
                return Err(Self::limit_error());
            }
        }
        Ok(valid)
    }
}

fn read_file(
    path: &Path,
    export_game: Option<&Path>,
) -> anyhow::Result<(Header, World, FilmHistory)> {
    let file = std::fs::File::open(path).with_context(|| format!("{}", path.display()))?;
    // Разбор берёт память в разы больше файла: на сервере — по одному.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut rd = std::io::BufReader::new(file);
    let mut line = String::new();
    // Настоящая шапка — единицы килобайт.
    std::io::Read::take(&mut rd, HEADER_LIMIT).read_line(&mut line)?;
    let FileHeader {
        head,
        vanilla_mods,
        military_order,
        quest_military_order,
    } = serde_json::from_str(&line).with_context(|| format!("{}", path.display()))?;
    anyhow::ensure!(
        head.schema == SCHEMA,
        "{}: схема {}, ожидалась {SCHEMA}",
        path.display(),
        head.schema
    );
    let mut de = serde_json::Deserializer::from_reader(std::io::BufReader::new(Gauge::new(rd)));
    let mut world = World::deserialize(&mut de).with_context(|| format!("{}", path.display()))?;
    if let Some(game) = export_game {
        world.mods_line = vanilla_mods.unwrap_or_else(|| mv_data::install::mod_line(game));
    }
    world.restore_galaxy_tech();
    world.restore_nation_days();
    world.restore_terron_star();
    world.restore_first_rng();
    restore_order(&mut world, military_order);
    if let Some(before) = world.quest_snapshot_mut() {
        restore_order(before, quest_military_order);
    }
    // Плёнки прошлых суток партии не нужны: не прочитались — она открывается без них.
    let history = match FilmHistory::deserialize(&mut de) {
        Ok(h) => {
            de.end().with_context(|| format!("{}", path.display()))?;
            h
        }
        Err(e) => {
            if !e.is_eof() {
                tracing::warn!("{}: история полётов не прочитана: {e}", path.display());
            }
            FilmHistory::new()
        }
    };
    Ok((head, world, history))
}

/// Мир из сохранения с данными установки `game` (скрипты, тексты, текстовые квесты).
pub fn load(path: &Path, game: &Path, lang: &str) -> anyhow::Result<World> {
    load_all(path, game, lang).map(|(w, _)| w)
}

pub fn stop_days(world: &mut World) {
    for p in world.players.values_mut() {
        p.ready = false;
        p.auto = false;
        p.one_day = false;
    }
}

/// Мир из сохранения с данными установки и история полётов игроков.
pub fn load_all(path: &Path, game: &Path, lang: &str) -> anyhow::Result<(World, FilmHistory)> {
    load_file(path, game, lang)
}

/// Имена рейнджеров из файла — по правилам входа ([`crate::transport::name_ok`]): они идут в общий список комнат, и
/// одно длинное закрывало лобби всему серверу. Имя корабля — то же, что у игрока.
pub(crate) fn clean_names(world: &mut World) {
    let bad: Vec<_> = (world.players.iter())
        .filter(|(_, p)| !crate::transport::name_ok(&p.name))
        .map(|(id, p)| (*id, p.ship))
        .collect();
    for (id, ship) in bad {
        let old = &world.players[&id].name;
        let name = old.chars().filter(|c| !crate::transport::bad_in_name(*c));
        let base: String = name.take(crate::transport::NAME_MAX - 4).collect();
        let base = if base.trim().is_empty() {
            "Рейнджер"
        } else {
            base.trim()
        };
        let mut name = base.to_string();
        let mut k = 2;
        while world.players.values().any(|p| p.name == name) {
            name = format!("{base} {k}");
            k += 1;
        }
        if let Some(s) = world.ships.get_mut(&ship) {
            s.name.clone_from(&name);
        }
        if let Some(p) = world.players.get_mut(&id) {
            p.name = name;
        }
    }
}

fn load_file(path: &Path, game: &Path, lang: &str) -> anyhow::Result<(World, FilmHistory)> {
    let (_, mut world, history) = read_all(path)?;
    clean_names(&mut world);
    world.rules.balance = crate::host::balance_with_shop(game, &world.rules.shop)?;
    // Загрузка партии — +1 к числу загрузок.
    world.ai.loads = world.ai.loads.saturating_add(1);
    world.drop_coop_storage_pages();
    stop_days(&mut world);
    crate::host::attach_install(&mut world, game, lang);
    crate::host::attach_scripts(&mut world, Some(game), lang);
    world.restore_hull_graphs();
    world.restore_station_hulls();
    world.after_load();
    world.scripts_on_load();
    let rules = world.rules.balance.clone();
    world
        .restore_quest(|before| {
            before.restore_galaxy_tech();
            before.restore_nation_days();
            before.restore_terron_star();
            before.ai.loads = before.ai.loads.saturating_add(1);
            before.drop_coop_storage_pages();
            stop_days(before);
            before.rules.balance = rules.clone();
            crate::host::attach_install(before, game, lang);
            crate::host::attach_scripts(before, Some(game), lang);
            before.restore_hull_graphs();
            before.restore_station_hulls();
            let _ = before.restore_prison_runs();
            before.refresh_all_aims();
            before.restore_bridge_talks();
            if let std::borrow::Cow::Owned(packed) = before.with_packed_drones() {
                *before = packed;
            }
        })
        .map_err(anyhow::Error::msg)?;
    // Тюремные квесты севших: сейв до него держал тюремный в общем слоте.
    world.park_saved_prison_run();
    world.restore_prison_runs().map_err(anyhow::Error::msg)?;
    world.refresh_all_aims();
    world.restore_bridge_talks();
    if let std::borrow::Cow::Owned(restored) = world.with_packed_drones() {
        world = restored;
    }
    Ok((world, history))
}
