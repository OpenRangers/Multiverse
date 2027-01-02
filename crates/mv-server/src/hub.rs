use crate::addrs::{self, ByAddr, Door};
use crate::host::{self, NewParams};
use crate::modfiles::ModFiles;
use crate::savegame::FilmHistory;
use crate::transport::{FIRST, PENDING, Pass};
use crate::update::UpdateFiles;
use crate::{ServeOpts, mods_mismatch, serve_opts, version_mismatch};
use anyhow::Context;
use mv_proto::{
    ClientMsg, HubKind, HubNew, HubNewGame, HubParty, HubRanger, HubRoom, PROTOCOL, ServerMsg,
    Settings, read_client, write_msg,
};
use mv_world::World;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::time::timeout;
use tracing::{error, info, warn};

/// Партия без игроков живёт столько (переподключение, перезапуск клиента), потом закрывается, — если у сервера не
/// задан свой срок.
pub const IDLE_CLOSE: Duration = Duration::from_secs(180);
/// Предел файла партии: сжатого и распакованного.
const MAX_GZ: u64 = 64 << 20;
pub(crate) const MAX_RAW: u64 = 256 << 20;
/// Срок записи одного ответа хаба (список модов и комнат бывает большим, а связь — медленной).
const REPLY: Duration = Duration::from_secs(60);
/// Файл партии принимается не дольше, чем при такой скорости, байт в секунду: медленной связи — [`UPLOAD_SLOW`], но не
/// дольше [`UPLOAD_LONG`] секунд (принимаемый файл держит место партии), большому файлу — [`UPLOAD_RATE`].
const UPLOAD_RATE: u64 = 32 << 10;
const UPLOAD_SLOW: u64 = 3 << 10;
const UPLOAD_LONG: u64 = 15 * 60;
/// Срок одного куска файла партии ([`mv_proto::HUB_CHUNK`]) — как у вложений отчёта об ошибке. Прежние 15 с требовали
/// 13 КБ/с, и игрок с медленной связью не мог загрузить своё сохранение.
const UPLOAD_CHUNK: Duration = Duration::from_secs(60);
/// Байт за [`UPLOAD_CHUNK`], не меньше: треть от [`UPLOAD_SLOW`].
const UPLOAD_LEAST: usize = 60 << 10;
/// Предел комнат боя и квеста (партии — `HubOpts::max_parties`).
const MAX_SMALL: usize = 64;
/// Столько новая партия ждёт своего создателя: до него войти нельзя.
const CREATOR_FIRST: Duration = Duration::from_secs(60);
/// Столько новая партия ждёт места, если прежняя партия того же игрока уже уступает, а другие ещё не ушли
/// ([`take_place`]).
const LEFT_ROOM: Duration = Duration::from_secs(15);
/// Уходящих партий сверх предела: они пусты, но досылают вышедшим сохранения, и память их ещё занята.
const LEAVING: usize = 1;
/// Столько сервер при остановке ждёт сохранения партий (служба даёт ему 60 с, `TimeoutStopSec`).
const STOP_WAIT: Duration = Duration::from_secs(55);
/// Одновременных раздач модов (у каждой — свой клиент).
pub const MOD_DOWNLOADS: usize = 8;

/// Поднятая после сбоя партия упала снова раньше этого — больше её не поднимаем: ошибка та же ([`spawn_party`]).
const FALL_GAP: Duration = Duration::from_secs(600);

/// Чужая строка для журнала и ответа: управляющие знаки и переводы строк — пробелами, не длиннее `n` знаков. Иначе
/// присланным именем можно подделать записи журнала и вытеснить старые.
pub(crate) fn line(s: &str, n: usize) -> String {
    let flat = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let mut out: String = (s.chars().take(n))
        .map(|c| if flat(c) { ' ' } else { c })
        .collect();
    if s.chars().nth(n).is_some() {
        out.push('…');
    }
    out
}

/// Раздача модов хаба: список файлов набора (считается при первом запросе) и предел раздач; комплект обновления и время его описи.
struct ModShare {
    files: tokio::sync::OnceCell<Arc<ModFiles>>,
    downloads: Semaphore,
    /// Раздач одному адресу ([`addrs::LOADS`]).
    loads: ByAddr,
    update: tokio::sync::Mutex<Option<(std::time::SystemTime, Arc<UpdateFiles>)>>,
    /// Отчёты об ошибках: приём разом и пределы по адресам.
    bug_uploads: Semaphore,
    bug_limits: crate::bugs::Limits,
    /// Принимаемый отчёт у адреса один: два медленных не займут весь приём.
    bug_from: ByAddr,
    /// Чат сервера для лобби.
    lounge: crate::lounge::Lounge,
}

/// Отчётов об ошибках, принимаемых разом.
const BUG_UPLOADS: usize = 2;

impl ModShare {
    /// Место раздачи адресу `addr`: общее и его собственное.
    fn load(
        &self,
        addr: SocketAddr,
        what: &str,
    ) -> Result<(tokio::sync::SemaphorePermit<'_>, addrs::Seat), String> {
        self.loads
            .take(addr.ip(), addrs::LOADS)
            .and_then(|seat| Some((self.downloads.try_acquire().ok()?, seat)))
            .ok_or_else(|| {
                format!("сервер сейчас раздаёт {what} другим игрокам — повтор через минуту")
            })
    }
}

/// Комплект обновления клиентов: `None` — папки `--update` нет. Опись перечитывается, когда сменилось
/// время её файла (новый комплект кладут без перезапуска службы).
async fn update_files(
    opts: &HubOpts,
    share: &ModShare,
) -> Result<Option<Arc<UpdateFiles>>, String> {
    let Some(root) = opts.update.clone() else {
        return Ok(None);
    };
    let stamp = std::fs::metadata(root.join(mv_proto::update::MANIFEST))
        .and_then(|m| m.modified())
        .map_err(|e| format!("обновление клиентов: {e}"))?;
    let mut g = share.update.lock().await;
    if let Some((t, u)) = g.as_ref()
        && *t == stamp
    {
        return Ok(Some(u.clone()));
    }
    let u = tokio::task::spawn_blocking(move || UpdateFiles::load(&root))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| {
            warn!("обновление клиентов: {e:#}");
            format!("комплект обновления на сервере не годен: {e:#}")
        })?;
    let u = Arc::new(u);
    *g = Some((stamp, u.clone()));
    Ok(Some(u))
}

async fn mod_files(opts: &HubOpts, share: &ModShare) -> Result<Arc<ModFiles>, String> {
    share
        .files
        .get_or_try_init(|| async {
            let game = opts.game.clone();
            tokio::task::spawn_blocking(move || {
                let mods = mv_data::install::chosen_mods(&game);
                ModFiles::scan(&game, &mods).map(Arc::new)
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("моды сервера: {e:#}"))
        })
        .await
        .cloned()
}

/// Сведения комнаты для списка ([`HubRoom`]).
#[derive(Clone, Debug, Default)]
pub struct RoomStatus {
    pub title: String,
    pub players: Vec<String>,
    pub day: u32,
    /// Рейнджеры и настройки партии для карточки лобби (протокол 148); у арены и квеста пусто.
    pub rangers: Vec<HubRanger>,
    pub party: Option<HubParty>,
    /// Вход по паролю.
    pub locked: bool,
    /// В комнату уже кто-то входил ([`Entry::may_join`]).
    pub opened: bool,
    /// Для хаба, в список не идут: пароль сейчас (хозяин меняет его посреди партии) и примета партии ([`galaxy_mark`]).
    pub(crate) password: String,
    pub(crate) galaxy: u64,
    /// Хозяин партии: после сбоя расчёта она поднимается с ним же ([`ServeOpts::owner`]).
    pub(crate) owner: Option<String>,
}

/// Примета партии: имена звёзд её галактики. Имён игроков мало: «Рейнджер» по умолчанию бывает у многих.
fn galaxy_mark(world: &World) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    for s in world.stars.values() {
        (s.id, &s.name).hash(&mut h);
    }
    h.finish()
}

/// Крючки партии-комнаты для [`ServeOpts::hub`]: сведения для списка; срок жизни без игроков (`None` — постоянная);
/// сигнал хаба закрыть пустую комнату раньше срока ([`close_stale`]).
#[derive(Clone, Debug)]
pub struct PartyHooks {
    pub status: Arc<Mutex<RoomStatus>>,
    pub idle_close: Option<Duration>,
    pub close: Arc<tokio::sync::Notify>,
}

/// Настройки хаба.
#[derive(Clone, Debug)]
pub struct HubOpts {
    pub game: PathBuf,
    pub lang: String,
    /// Папка сохранений: постоянная партия — в ней, комнаты — в `rooms\<номер>-<время>`.
    pub save_dir: PathBuf,
    pub matrixnet: Option<String>,
    pub max_parties: usize,
    pub idle: Duration,
    /// Мир вместо генератора и загрузки (тесты без данных игры).
    pub test_world: Option<fn() -> World>,
    /// Отошедшие от игры игроки: когда их не ждать и когда закрывать партию, в которой никто не играет.
    pub away: crate::away::AwayRules,
    /// Папка комплекта для обновления клиентов; `None` — не раздаётся.
    pub update: Option<PathBuf>,
}

struct Entry {
    kind: HubKind,
    /// Набор модов комнаты.
    mods: Vec<String>,
    tx: mpsc::Sender<Pass>,
    status: Arc<Mutex<RoomStatus>>,
    /// Закрыть пустую комнату сейчас (у партии — [`PartyHooks::close`]; у арены не слушается).
    close: Arc<tokio::sync::Notify>,
    /// Адрес создателя ([`addrs::key`]); `None` — свой компьютер или постоянная партия.
    from: Option<IpAddr>,
    made: Instant,
    /// Хаб просил комнату закрыться ([`Self::going`]).
    closing: bool,
    /// Постоянная партия сервера (`--continue`): пустой она не закрывается, и просить её об этом нельзя.
    permanent: bool,
}

impl Entry {
    fn new(
        kind: HubKind,
        mods: Vec<String>,
        tx: mpsc::Sender<Pass>,
        status: Arc<Mutex<RoomStatus>>,
        from: Option<IpAddr>,
    ) -> Self {
        Self {
            kind,
            mods,
            tx,
            status,
            close: Arc::default(),
            from,
            made: Instant::now(),
            closing: false,
            permanent: false,
        }
    }

    fn status(&self) -> RoomStatus {
        let st = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        st.clone()
    }

    /// Комната уходит по просьбе хаба: место отдано, войти нельзя, в списке её нет. Кто-то успел войти раньше просьбы —
    /// она живёт дальше.
    fn going(&self) -> bool {
        self.closing && self.status().players.is_empty()
    }

    /// Можно ли войти подключению с адреса `from`. Новая партия сперва ждёт создателя (его подключение приходит без
    /// этой проверки): раньше вошедший первым посторонний становился хозяином и забирал рейнджера создателя. С адреса создателя можно — он мог потерять связь и прийти заново.
    fn may_join(&self, from: Option<IpAddr>, now: Instant) -> Result<(), &'static str> {
        if self.going() {
            return Err("эта партия закрывается — обновите список");
        }
        let waits = self.kind == HubKind::Party
            && self.from != from
            && now.duration_since(self.made) < CREATOR_FIRST
            && !self.status().opened;
        if waits {
            return Err("создатель ещё входит в свою партию — попробуйте через несколько секунд");
        }
        Ok(())
    }

    /// Пустая комната, в которой уже были.
    fn left(&self) -> bool {
        let st = self.status();
        !self.closing && st.opened && st.players.is_empty()
    }
}

#[derive(Default)]
struct Rooms {
    next: u32,
    /// Партии, которые создаются сейчас ([`Slot`]): адреса создателей.
    making: Vec<Option<IpAddr>>,
    map: BTreeMap<u32, Entry>,
}

type Reg = Arc<Mutex<Rooms>>;

/// Реестр под замком. Паника под замком его не портит: записи меняются по одной, целиком.
fn rooms(reg: &Reg) -> MutexGuard<'_, Rooms> {
    reg.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Запись комнаты в списке: уходит вместе с потоком комнаты, и когда его расчёт упал. Иначе комната висела бы в
/// списке и занимала место до перезапуска сервера.
struct Listed {
    reg: Reg,
    id: u32,
    what: &'static str,
}

impl Drop for Listed {
    fn drop(&mut self) {
        rooms(&self.reg).map.remove(&self.id);
        if std::thread::panicking() {
            error!("хаб: {} {}: сбой расчёта, закрыта", self.what, self.id);
        } else {
            info!("хаб: {} {}: закрыта", self.what, self.id);
        }
    }
}

/// Место партии, которая ещё создаётся: без него одновременные запросы все видели бы одно свободное место.
struct Slot {
    reg: Reg,
    from: Option<IpAddr>,
}

impl Slot {
    /// Занять место адресу `from`, если готовых и создаваемых партий меньше `max`, а его собственных — меньше
    /// [`addrs::parties`].
    fn take(reg: &Reg, max: usize, from: Option<IpAddr>) -> Result<Self, String> {
        let mut r = rooms(reg);
        let ready = (r.map.values()).filter(|e| e.kind == HubKind::Party);
        let (going, ready): (Vec<&Entry>, Vec<&Entry>) = ready.partition(|e| e.going());
        let all: Vec<Option<IpAddr>> = (ready.iter().map(|e| e.from))
            .chain(r.making.iter().copied())
            .collect();
        if all.len() + going.len().saturating_sub(LEAVING) >= max {
            return Err(format!(
                "Достигнут лимит партий на сервере ({max}). Попробуйте позже."
            ));
        }
        let own = addrs::parties();
        if from.is_some() && all.iter().filter(|a| **a == from).count() >= own {
            return Err(format!(
                "С вашего адреса на сервере уже открыто партий: {own}. Новую можно создать, когда одна из них закроется."
            ));
        }
        r.making.push(from);
        Ok(Self {
            reg: reg.clone(),
            from,
        })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut r = rooms(&self.reg);
        if let Some(n) = r.making.iter().position(|a| *a == self.from) {
            r.making.swap_remove(n);
        }
    }
}

/// Партия, которую игрок `name` с адреса `from` только что оставил: он был в ней один. Второе — вышел ли он уже.
fn own_party(reg: &Reg, from: Option<IpAddr>, name: &str) -> Option<(u32, bool)> {
    let r = rooms(reg);
    let mut own = r.map.iter().filter_map(|(&id, e)| {
        let st = e.status();
        let alone = e.kind == HubKind::Party
            && !e.closing
            && !e.permanent
            && e.from == from
            && st.opened
            && matches!(&st.rangers[..], [one] if one.name == name);
        alone.then_some((id, st.players.is_empty()))
    });
    let first = own.next()?;
    // Пустая — вперёд: вторую игрок может ещё играть в другом окне.
    Some(own.find(|r| r.1 && !first.1).unwrap_or(first))
}

/// Место новой партии игрока `name`. Мест нет, а одно держит его же покинутая партия (F8, «Загрузить», повторное
/// «СОЗДАТЬ») — она закрывается с автосейвом, не дожидаясь своего срока, как только дошлёт ему сохранение; место отдаёт сразу. Партии, где есть другие рейнджеры, не трогаются.
async fn take_place(
    reg: &Reg,
    max: usize,
    from: Option<IpAddr>,
    name: &str,
) -> Result<Slot, String> {
    let why = match Slot::take(reg, max, from) {
        Ok(slot) => return Ok(slot),
        Err(why) => why,
    };
    // Клиент бросает прежнюю партию и тут же просит новую: комната могла ещё не заметить, что опустела.
    let until = tokio::time::Instant::now() + Duration::from_secs(3);
    let old = loop {
        match own_party(reg, from, name) {
            Some((id, true)) => break id,
            Some(_) if tokio::time::Instant::now() < until => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            _ => return Err(why),
        }
    };
    let mark = |on: bool| {
        let mut r = rooms(reg);
        r.map.get_mut(&old).map(|e| {
            e.closing = on;
            e.close.clone()
        })
    };
    let close = mark(true);
    let until = tokio::time::Instant::now() + LEFT_ROOM;
    let slot = loop {
        match Slot::take(reg, max, from) {
            Ok(slot) => break slot,
            Err(_) if tokio::time::Instant::now() < until => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(why) => {
                mark(false);
                return Err(why);
            }
        }
    };
    info!("хаб: «{name}» создаёт партию, мест нет — его пустая прежняя {old} закрывается");
    // Просьба не теряется, даже если комната сейчас занята.
    if let Some(c) = close {
        c.notify_one();
    }
    Ok(slot)
}

/// Место комнаты боя или квеста с адреса `from`. Своих у адреса уже [`addrs::ROOMS`] — уступает его же пустая, самая
/// давняя: иначе брошенные комнаты одного клиента занимали бы все места.
fn small_place(reg: &Reg, kind: HubKind, from: Option<IpAddr>, full: &str) -> Result<(), String> {
    let mut r = rooms(reg);
    let live = |e: &&mut Entry| e.kind == kind && !e.closing;
    if r.map.values_mut().filter(live).count() >= MAX_SMALL {
        return Err(full.into());
    }
    let mine = |e: &&mut Entry| from.is_some() && live(e) && e.from == from;
    if r.map.values_mut().filter(mine).count() < addrs::ROOMS {
        return Ok(());
    }
    let Some(old) = r.map.values_mut().filter(mine).find(|e| e.left()) else {
        return Err(format!(
            "С вашего адреса на сервере уже открыто комнат: {}. Новую можно создать, когда одна из них закроется.",
            addrs::ROOMS
        ));
    };
    old.closing = true;
    old.close.notify_one();
    Ok(())
}

/// Сжать gzip (сохранения игрокам, файл партии от клиента).
pub fn gzip(raw: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    // Запись в Vec не отказывает.
    let _ = e.write_all(raw);
    e.finish().unwrap_or_default()
}

/// Распаковать gzip не больше `limit` байт.
pub fn gunzip(gz: &[u8], limit: u64) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(gz)
        .take(limit + 1)
        .read_to_end(&mut out)
        .context("файл партии не распаковался")?;
    anyhow::ensure!(out.len() as u64 <= limit, "файл партии больше {limit} байт");
    Ok(out)
}

/// Постоянная партия хаба — из её последнего сохранения `p`. Не читается — хаб работает без неё: прежде служба падала
/// и перезапускалась без конца, и войти не мог никто. Прежнее сохранение вместо него не берётся:
/// её автосейв лёг бы поверх непрочитанного файла.
pub fn permanent<T>(
    p: &std::path::Path,
    load: impl FnOnce(&std::path::Path) -> anyhow::Result<T>,
) -> Option<T> {
    info!("хаб: постоянная партия из {}", p.display());
    load(p)
        .inspect_err(|e| {
            error!(
                "хаб: сохранение постоянной партии {} не читается, хаб работает без неё: {e:#}",
                p.display()
            );
        })
        .ok()
}

/// Набор модов сервера — к написанию на диске ([`mv_data::install::mod_on_disk`]). Мода нет — громко в журнал: опечатка
/// или съеденная службой обратная черта. Из библиотеки хаба такой мод убирается: с ним игроки не получали бы ни списка
/// модов, ни партии с любым другим.
pub fn mods_on_disk(set: Vec<String>, root: &std::path::Path, hub: bool) -> Vec<String> {
    let real = |m: String| match mv_data::install::mod_on_disk(root, &m) {
        Some(real) => Some(real),
        None => {
            error!(
                "мода «{m}» из набора сервера (--mods, MV_MODS) нет в папке {}. Пути пишутся так: \"Expansion\\ExpPanel, Tweaks\\German\"",
                root.display()
            );
            (!hub).then_some(m)
        }
    };
    set.into_iter().filter_map(real).collect()
}

/// Принимать подключения хаба на `listener`; `first` — постоянная партия сервера (`--continue`), комната 1.
pub async fn serve_hub(
    listener: TcpListener,
    opts: HubOpts,
    first: Option<(World, FilmHistory)>,
) -> anyhow::Result<()> {
    let reg: Reg = Arc::default();
    if let Some((world, history)) = first {
        let id = take_id(&reg);
        let (tx, _rx_ready) = std::sync::mpsc::channel();
        // Постоянная партия — на наборе процесса.
        let mods = mv_data::install::chosen_mods(&opts.game);
        spawn_party(
            reg.clone(),
            id,
            opts.clone(),
            mods,
            opts.save_dir.clone(),
            HubParty {
                private_treasury: world.private_treasury,
                private_storage: world.private_storage,
                private_maps: world.private_maps,
                private_survey: world.private_survey,
                private_probes: world.private_probes,
                private_clan_side: world.private_clan_side,
                private_clan_story: world.private_clan_story,
                death_penalty: world.death_rule.penalty.number(),
                capsule_days: world.death_rule.capsule_days,
                death_capsule: world.death_rule.capsule,
                timer_ms: None,
                chat: true,
                turn_save: 1,
                continuous: None,
                battle_pvp: mv_proto::ActivityRules::default(),
                max_players: 0,
            },
            None,
            None,
            // У постоянной партии хозяина нет — и пароля тоже.
            String::new(),
            move |_| Ok((world, history, None)),
            tx,
        )?;
    }
    info!("хаб: комнаты партий до {}", opts.max_parties);
    // До передачи сокета комнате транспорт партии ещё не ограничивает вход.
    // Отдельная общая квота хаба включает также приём файла и создание комнаты.
    let pending = Arc::new(Semaphore::new(PENDING));
    let share = Arc::new(ModShare {
        files: tokio::sync::OnceCell::new(),
        downloads: Semaphore::new(MOD_DOWNLOADS),
        loads: ByAddr::default(),
        update: tokio::sync::Mutex::new(None),
        bug_uploads: Semaphore::new(BUG_UPLOADS),
        bug_limits: crate::bugs::Limits::default(),
        bug_from: ByAddr::default(),
        lounge: crate::lounge::Lounge::open(&opts.save_dir),
    });
    let door = Door::default();
    loop {
        let accepted = tokio::select! {
            a = listener.accept() => a,
            () = crate::stop::requested() => break,
        };
        let (sock, addr) = match accepted {
            Ok(a) => a,
            Err(e) => {
                warn!("хаб: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let seat = match door.knock(addr.ip()) {
            addrs::Entry::In(seat) => seat,
            addrs::Entry::Refuse(seat, why) => {
                info!("хаб: {addr}: {why}");
                tokio::spawn(crate::transport::refuse(sock, seat, why));
                continue;
            }
            addrs::Entry::Shut => continue,
        };
        let Ok(permit) = pending.clone().try_acquire_owned() else {
            continue;
        };
        let _ = sock.set_nodelay(true);
        crate::transport::keepalive(&sock);
        let (reg, opts, share) = (reg.clone(), opts.clone(), share.clone());
        tokio::spawn(async move {
            let mut permit = Some(permit);
            let mut sock = sock;
            match handle(&mut sock, addr, &reg, &opts, &share, &mut permit).await {
                Ok(None) => {}
                // Кадры хаба записаны целиком (`write_msg`), буферов чтения нет — сокет уходит комнате как есть.
                Ok(Some(tx)) => match sock.into_std() {
                    Ok(s) => {
                        if tx.send((s, addr, seat)).await.is_err() {
                            info!("хаб: {addr}: комната закрылась до входа");
                        }
                    }
                    Err(e) => warn!("хаб: {addr}: {e}"),
                },
                Err(why) => {
                    info!("хаб: {addr}: {}", line(&why, 300));
                    let _ = reply(&mut sock, &ServerMsg::Error(why)).await;
                }
            }
        });
    }
    // Остановка: комнаты партий закрываются сами ([`crate::stop`]), процесс ждёт их сохранений.
    drop(listener);
    let until = tokio::time::Instant::now() + STOP_WAIT;
    let parties = |reg: &Reg| count(reg, HubKind::Party);
    while parties(&reg) > 0 && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    info!("хаб: остановлен, партий осталось {}", parties(&reg));
    Ok(())
}

fn take_id(reg: &Reg) -> u32 {
    let mut r = rooms(reg);
    r.next += 1;
    r.next
}

fn list(reg: &Reg) -> Vec<HubRoom> {
    let r = rooms(reg);
    r.map
        .iter()
        .filter(|(_, e)| !e.going())
        .map(|(&id, e)| {
            let st = e.status();
            HubRoom {
                id,
                kind: e.kind,
                title: st.title,
                players: st.players,
                day: st.day,
                rangers: st.rangers,
                party: st.party,
                mods: e.mods.clone(),
                locked: st.locked,
            }
        })
        .collect()
}

/// Присланный набор модов разумного размера — тот же предел, что у входа в партию (`transport`).
fn mods_fit(mods: Option<&[String]>) -> Result<(), String> {
    let fits = |v: &[String]| v.len() <= 1024 && v.iter().all(|m| m.len() <= 1024);
    match mods.is_none_or(fits) {
        true => Ok(()),
        false => Err("слишком длинный набор модов".into()),
    }
}

fn room_mods(opts: &HubOpts, theirs: Option<&[String]>) -> Result<Vec<String>, String> {
    let lib = mv_data::install::chosen_mods(&opts.game);
    let Some(theirs) = theirs else {
        return Ok(lib);
    };
    let norm = |s: &str| s.replace('/', "\\").to_lowercase();
    let mut out = Vec::new();
    for m in theirs.iter().filter(|m| !m.starts_with("MVRules:")) {
        match lib.iter().find(|l| norm(l) == norm(m)) {
            Some(l) if !out.contains(l) => out.push(l.clone()),
            Some(_) => {}
            None => {
                return Err(format!(
                    "мода «{}» на этом сервере нет — отключите его в «Модификациях» и создайте партию снова",
                    line(m, 100)
                ));
            }
        }
    }
    let ours = mv_data::install::network_set(&opts.game, out.clone());
    match mods_mismatch(Some(&ours), Some(theirs)) {
        Some(why) => Err(why),
        None => Ok(out),
    }
}

async fn first_request(
    sock: &mut (impl tokio::io::AsyncRead + Unpin),
) -> Result<ClientMsg, String> {
    match timeout(FIRST, mv_proto::read_hub_request(sock)).await {
        Ok(Err(mv_proto::NetError::HubProtocol(protocol))) => Err(version_mismatch(protocol)),
        Ok(Ok(m)) => Ok(m),
        Ok(Err(e)) => Err(format!("не удалось прочитать запрос хаба: {e}")),
        Err(_) => Err("истекло время запроса хаба".into()),
    }
}

/// Отказ `why` клиенту, который уже шлёт файл: закрытие сокета с непрочитанными кусками даёт RST вместо причины отказа
/// (10054 в Windows). Сначала FIN, затем ограниченно (до `limit` байт) дочитываем уже отправленные данные.
async fn refuse(
    sock: &mut TcpStream,
    addr: SocketAddr,
    why: String,
    limit: u64,
) -> Result<(), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    info!("хаб: {addr}: {why}");
    reply(sock, &ServerMsg::Error(why)).await?;
    let _ = sock.shutdown().await;
    let _ = timeout(
        Duration::from_secs(2),
        tokio::io::copy(&mut sock.take(limit), &mut tokio::io::sink()),
    )
    .await;
    Ok(())
}

/// Ответ хаба со сроком: клиент, который не читает, не держит место запроса.
async fn reply(sock: &mut TcpStream, msg: &ServerMsg) -> Result<(), String> {
    match timeout(REPLY, write_msg(sock, msg)).await {
        Ok(r) => r.map_err(|e| e.to_string()),
        Err(_) => Err("клиент не принимает ответ".into()),
    }
}

fn upload_term(size: u64) -> Duration {
    let slow = (size / UPLOAD_SLOW).min(UPLOAD_LONG);
    FIRST + Duration::from_secs(slow.max(size / UPLOAD_RATE))
}

fn slow(got: usize, size: u64) -> String {
    format!(
        "сохранение не дошло до сервера — слишком медленная связь: принято {} из {} КБ",
        got / 1024,
        size / 1024
    )
}

/// Сроки присылаемого файла: место приёма занято, пока он идёт, поэтому и всему файлу — [`upload_term`], и каждую
/// минуту должно прийти хотя бы [`UPLOAD_LEAST`].
pub(crate) struct Term {
    end: tokio::time::Instant,
    mark: tokio::time::Instant,
    had: usize,
}

impl Term {
    pub(crate) fn new(size: u64) -> Self {
        let now = tokio::time::Instant::now();
        Self {
            end: now + upload_term(size),
            mark: now,
            had: 0,
        }
    }

    /// Пришло уже `got` байт: сколько ждать следующего куска; `None` — слишком медленно.
    pub(crate) fn wait(&mut self, got: usize) -> Option<Duration> {
        let now = tokio::time::Instant::now();
        if self.mark.elapsed() >= UPLOAD_CHUNK {
            if got - self.had < UPLOAD_LEAST {
                return None;
            }
            (self.mark, self.had) = (now, got);
        }
        Some(self.end.saturating_duration_since(now).min(UPLOAD_CHUNK))
    }
}

/// Файл партии от создателя: куски до [`mv_proto::HUB_CHUNK`], всего ровно `size` байт. Память растёт по пришедшему,
/// пустой кусок — отказ, общий срок — [`upload_term`].
async fn upload(
    sock: &mut (impl tokio::io::AsyncRead + Unpin),
    size: u64,
) -> Result<Vec<u8>, String> {
    if size > MAX_GZ {
        return Err("файл партии слишком большой".into());
    }
    let mut term = Term::new(size);
    let mut gz = Vec::new();
    while (gz.len() as u64) < size {
        let Some(wait) = term.wait(gz.len()) else {
            return Err(slow(gz.len(), size));
        };
        match timeout(wait, read_client(sock)).await {
            Ok(Ok(ClientMsg::HubChunk(c))) if !c.is_empty() && c.len() <= mv_proto::HUB_CHUNK => {
                gz.extend(c)
            }
            Ok(Ok(_)) => return Err("ожидался кусок файла партии".into()),
            Ok(Err(e)) => return Err(format!("файл партии: {e}")),
            Err(_) => return Err(slow(gz.len(), size)),
        }
    }
    if gz.len() as u64 != size {
        return Err("файл партии: размер не сошёлся".into());
    }
    Ok(gz)
}

/// Сохранение `known` среди файлов папок комнат: тот же размер, потом sha256 прочитанного. Прочитанное и отдаётся:
/// файл могут тут же переписать или убрать.
fn find_copy(rooms: &std::path::Path, known: mv_proto::SaveId) -> Option<(PathBuf, Vec<u8>)> {
    use sha2::{Digest, Sha256};
    if known.size > MAX_RAW {
        return None;
    }
    let dirs = std::fs::read_dir(rooms).ok()?.flatten();
    let files = dirs.filter_map(|d| std::fs::read_dir(d.path()).ok());
    for f in files.flat_map(|d| d.flatten()) {
        let path = f.path();
        if path.extension().is_none_or(|e| e != crate::savegame::EXT)
            || !f
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() == known.size)
        {
            continue;
        }
        if let Ok(raw) = std::fs::read(&path)
            && raw.len() as u64 == known.size
            && <[u8; 32]>::from(Sha256::digest(&raw)) == known.sha256
        {
            return Some((path, raw));
        }
    }
    None
}

/// Ответ хаба: `Some` — сокет уходит этой комнате (`HubEnter` уже записан).
type Handled = Result<Option<mpsc::Sender<Pass>>, String>;

async fn handle(
    sock: &mut TcpStream,
    addr: SocketAddr,
    reg: &Reg,
    opts: &HubOpts,
    share: &ModShare,
    permit: &mut Option<OwnedSemaphorePermit>,
) -> Handled {
    match first_request(sock).await? {
        // Обновление клиентов — вне версии протокола: старый клиент спрашивает новый сервер.
        ClientMsg::UpdateCheck { build } => {
            let u = update_files(opts, share).await?;
            let build = line(&build, 64);
            let (text, sig) = match &u {
                Some(u) => {
                    info!(
                        "хаб: {addr} — проверка обновления: у клиента {build}, у сервера {}",
                        u.manifest.build
                    );
                    (u.text.clone(), u.sig.clone())
                }
                None => (vec![], vec![]),
            };
            let msg = ServerMsg::UpdateManifest { text, sig };
            match timeout(REPLY, mv_proto::write_update_manifest(sock, &msg)).await {
                Ok(r) => r.map_err(|e| e.to_string())?,
                Err(_) => return Err("клиент не принимает ответ".into()),
            }
            Ok(None)
        }
        m @ (ClientMsg::UpdateGet { .. } | ClientMsg::UpdateGetFrom { .. }) => {
            let files = match m {
                ClientMsg::UpdateGetFrom { files } => files,
                ClientMsg::UpdateGet { files } => files.into_iter().map(|f| (f, 0)).collect(),
                _ => vec![],
            };
            permit.take();
            let _slot = share.load(addr, "файлы")?;
            let u = update_files(opts, share)
                .await?
                .ok_or_else(|| "сервер не раздаёт обновления".to_string())?;
            let (sent, wire) = u.send(sock, &files).await?;
            info!(
                "хаб: {addr} — обновление {}: файлов {} (с места обрыва — {}), {} МБ, по сети {} МБ",
                u.manifest.build,
                files.len(),
                files.iter().filter(|f| f.1 > 0).count(),
                sent >> 20,
                wire >> 20
            );
            Ok(None)
        }
        // Отчёт об ошибке — вне версии протокола: доходит и от клиента другой сборки.
        ClientMsg::BugReport {
            build,
            text,
            meta,
            files,
        } => {
            permit.take();
            let place = crate::bugs::check_files(&files).and_then(|size| {
                // С одного адреса — один отчёт разом: иначе два неспешных отправителя заняли бы все места.
                let seat = (share.bug_from.take(addr.ip(), 1))
                    .ok_or_else(|| "ваш прошлый отчёт ещё отправляется".to_string())?;
                let slot = share.bug_uploads.try_acquire().map_err(|_| {
                    "сервер сейчас принимает другие отчёты — повтор через минуту".to_string()
                })?;
                share
                    .bug_limits
                    .admit(addr.ip(), std::time::Instant::now())?;
                Ok((size, seat, slot))
            });
            // Вложения уже идут следом: причину отказа клиент иначе не прочёл бы.
            let (size, _seat, _slot) = match place {
                Ok(place) => place,
                Err(why) => {
                    refuse(sock, addr, why, mv_proto::BUG_FILES_MAX * 2).await?;
                    return Ok(None);
                }
            };
            let data = crate::bugs::read_files(sock, &files, Term::new(size)).await?;
            let report = crate::bugs::Report {
                addr,
                build: &build,
                text: &text,
                meta: &meta,
                files: &files,
                data: &data,
            };
            let root = opts.save_dir.join("bugs");
            let id = crate::bugs::store(&root, &report, std::time::SystemTime::now())?;
            info!(
                "хаб: {addr} — отчёт об ошибке № {id}: сборка {}, вложений {}, {} КБ",
                line(&build, 64),
                files.len(),
                data.iter().map(Vec::len).sum::<usize>() / 1024
            );
            reply(sock, &ServerMsg::BugAccepted { id }).await?;
            Ok(None)
        }
        ClientMsg::HubMods { protocol } => {
            if protocol != PROTOCOL {
                return Err(version_mismatch(protocol));
            }
            let mf = mod_files(opts, share).await?;
            reply(sock, &ServerMsg::HubModList(Box::new(mf.list.clone()))).await?;
            Ok(None)
        }
        m @ (ClientMsg::HubModGet { .. } | ClientMsg::HubModGetFrom { .. }) => {
            let (protocol, files) = match m {
                ClientMsg::HubModGetFrom { protocol, files } => (protocol, files),
                ClientMsg::HubModGet { protocol, files } => {
                    (protocol, files.into_iter().map(|f| (f, 0)).collect())
                }
                _ => return Ok(None),
            };
            if protocol != PROTOCOL {
                return Err(version_mismatch(protocol));
            }
            // Долгая раздача — не в квоте ожидающих запросов хаба, а в своём пределе.
            permit.take();
            let _slot = share.load(addr, "моды")?;
            let mf = mod_files(opts, share).await?;
            let (sent, wire) = mf.send_from(sock, &files).await?;
            info!(
                "хаб: {addr} — моды: файлов {} (с места обрыва — {}), {} МБ, по сети {} МБ",
                files.len(),
                files.iter().filter(|f| f.1 > 0).count(),
                sent >> 20,
                wire >> 20
            );
            Ok(None)
        }
        ClientMsg::HubList { protocol } => {
            if protocol != PROTOCOL {
                return Err(version_mismatch(protocol));
            }
            reply(sock, &ServerMsg::HubRooms(list(reg))).await?;
            Ok(None)
        }
        ClientMsg::HubJoin {
            protocol,
            mods,
            room,
        } => {
            if protocol != PROTOCOL {
                return Err(version_mismatch(protocol));
            }
            mods_fit(mods.as_deref())?;
            let (tx, set, may) = {
                let r = rooms(reg);
                r.map.get(&room).map(|e| {
                    let may = e.may_join(addrs::key(addr.ip()), Instant::now());
                    (e.tx.clone(), e.mods.clone(), may)
                })
            }
            .ok_or_else(|| format!("комнаты {room} на сервере нет — обновите список"))?;
            may?;
            // Партия упала и поднимается из сохранения ([`spawn_party`]): клиент повторит вход сам.
            if tx.is_closed() {
                return Err(mv_proto::PARTY_RISING.into());
            }
            // Набор комнаты: войти можно только с тем же.
            let ours = mv_data::install::network_set(&opts.game, set);
            if let Some(why) = mods_mismatch(Some(&ours), mods.as_deref()) {
                return Err(why);
            }
            enter(sock, room, None, String::new(), None).await?;
            info!("хаб: {addr} — в комнату {room}");
            Ok(Some(tx))
        }
        // Чат сервера: подключение живёт, пока открыто лобби, — не в квоте ожидающих запросов.
        ClientMsg::HubChat { protocol, name } => {
            if protocol != PROTOCOL {
                return Err(version_mismatch(protocol));
            }
            if !crate::transport::name_ok(&name) {
                return Err("недопустимое имя игрока".into());
            }
            permit.take();
            share.lounge.serve(sock, addr, &name).await?;
            Ok(None)
        }
        ClientMsg::HubCreate {
            protocol,
            name,
            mods,
            room,
            password,
        } => {
            if protocol != PROTOCOL {
                return Err(version_mismatch(protocol));
            }
            // Имя видно всем в списке комнат: та же проверка, что при входе в комнату.
            if !crate::transport::name_ok(&name) {
                return Err("недопустимое имя игрока".into());
            }
            if password.chars().count() > mv_proto::PASSWORD_MAX {
                return Err("слишком длинный пароль партии".into());
            }
            mods_fit(mods.as_deref())?;
            if let HubNew::Load { file, .. } | HubNew::LoadKnown { file, .. } = &room
                && file.len() > 1024
            {
                return Err("слишком длинное имя файла партии".into());
            }
            let set = room_mods(opts, mods.as_deref())?;
            let password = password.trim().to_string();
            create(sock, addr, reg, opts, name, room, set, password).await
        }
        _ => Err("это сервер с комнатами (хаб): нужен запрос хаба — обновите Multiverse".into()),
    }
}

async fn enter(
    sock: &mut TcpStream,
    room: u32,
    key: Option<u64>,
    line: String,
    screen: Option<i32>,
) -> Result<(), String> {
    reply(
        sock,
        &ServerMsg::HubEnter {
            room,
            key,
            line,
            screen,
        },
    )
    .await
}

fn count(reg: &Reg, kind: HubKind) -> usize {
    let r = rooms(reg);
    r.map.values().filter(|e| e.kind == kind).count()
}

#[allow(clippy::too_many_arguments)]
async fn create(
    sock: &mut TcpStream,
    addr: SocketAddr,
    reg: &Reg,
    opts: &HubOpts,
    name: String,
    room: HubNew,
    mods: Vec<String>,
    password: String,
) -> Handled {
    info!(
        "хаб: {addr} — набор модов новой комнаты: {}",
        if mods.is_empty() {
            "без модов".to_string()
        } else {
            mods.join(", ")
        }
    );
    let from = addrs::key(addr.ip());
    let (room, known) = match room {
        HubNew::LoadKnown {
            file,
            size,
            party,
            known,
        } => (HubNew::Load { file, size, party }, Some(*known)),
        room => (room, None),
    };
    match room {
        HubNew::LoadKnown { .. } => Err("сервер не понял запрос партии".into()),
        HubNew::Arena => {
            let full = "на сервере слишком много боёв арены — попробуйте позже";
            small_place(reg, HubKind::Arena, from, full)?;
            let id = take_id(reg);
            let (tx, key) = spawn_arena(reg.clone(), id, opts, name, mods, from)
                .map_err(|e| format!("{e:#}"))?;
            enter(sock, id, Some(key), String::new(), None).await?;
            info!("хаб: {addr} создал бой арены {id}");
            Ok(Some(tx))
        }
        HubNew::Tq => {
            let full = "на сервере слишком много комнат квестов — попробуйте позже";
            small_place(reg, HubKind::Tq, from, full)?;
            let id = take_id(reg);
            let (tx, key) =
                spawn_tq(reg.clone(), id, opts, name, mods, from).map_err(|e| format!("{e:#}"))?;
            enter(sock, id, Some(key), String::new(), None).await?;
            info!("хаб: {addr} создал комнату квеста {id}");
            Ok(Some(tx))
        }
        HubNew::New { game, party } => {
            let slot = take_place(reg, opts.max_parties, from, &name).await?;
            let p = new_params(&game, &name);
            let (g, lang, test) = (opts.game.clone(), opts.lang.clone(), opts.test_world);
            let what = format!("новая игра «{name}», зерно {}", p.seed);
            party_room(
                sock,
                addr,
                slot,
                opts,
                mods,
                party,
                password,
                what,
                None,
                move |stage| {
                    if let Some(make) = test {
                        return Ok((make(), FilmHistory::new(), None));
                    }
                    let w = host::world_new_staged(&p, &g, &lang, &|k| {
                        stage.store(k, Ordering::Relaxed)
                    })?;
                    Ok((w, FilmHistory::new(), None))
                },
            )
            .await
        }
        HubNew::Load { file, size, party } => {
            // Место — до приёма файла: принимаемых разом файлов не больше, чем партий.
            let slot = match take_place(reg, opts.max_parties, from, &name).await {
                Ok(slot) => slot,
                Err(why) => {
                    refuse(sock, addr, why, MAX_GZ * 2).await?;
                    return Ok(None);
                }
            };
            let copy = match known {
                Some(known) => {
                    let dir = opts.save_dir.join("rooms");
                    tokio::task::spawn_blocking(move || find_copy(&dir, known))
                        .await
                        .map_err(|e| format!("поиск сохранения: {e}"))?
                }
                None => None,
            };
            let raw = if let Some((path, raw)) = copy {
                info!(
                    "хаб: {addr} — сохранение уже на сервере, без отправки: {}",
                    path.display()
                );
                raw
            } else {
                if known.is_some() {
                    reply(sock, &ServerMsg::HubUpload).await?;
                }
                let t0 = std::time::Instant::now();
                let gz = upload(sock, size).await?;
                info!(
                    "хаб: {addr} — файл партии {} КБ принят за {:.1} с",
                    size / 1024,
                    t0.elapsed().as_secs_f32()
                );
                tokio::task::spawn_blocking(move || gunzip(&gz, MAX_RAW))
                    .await
                    .map_err(|e| format!("чтение партии: {e}"))?
                    .map_err(|e| format!("{e:#}"))?
            };
            let ext = std::path::Path::new(&file)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let saved = ext == crate::savegame::EXT;
            let (g, lang, test) = (opts.game.clone(), opts.lang.clone(), opts.test_world);
            let what = format!("партия «{name}» из файла {}", line(&file, 100));
            party_room(
                sock,
                addr,
                slot,
                opts,
                mods,
                party,
                password,
                what,
                Some(&name),
                move |_| {
                    if let Some(make) = test {
                        return Ok((make(), FilmHistory::new(), None));
                    }
                    // Файл — во временную папку процесса: загрузчики читают путь.
                    let tmp = Upload::create(&raw, saved, unique())?;
                    drop(raw);
                    if saved {
                        crate::savegame::load_all(&tmp.0, &g, &lang).map(|(w, h)| (w, h, None))
                    } else {
                        host::hosted_sav(&tmp.0, &g, &lang)
                            .map(|(w, s)| (w, FilmHistory::new(), Some(s)))
                    }
                },
            )
            .await
        }
    }
}

/// Временный путь принадлежит загрузчику с успешного create_new до конца чтения.
struct Upload(PathBuf);

impl Upload {
    fn create(raw: &[u8], saved: bool, stamp: u64) -> anyhow::Result<Self> {
        use std::io::Write;
        let ext = if saved { crate::savegame::EXT } else { "sav" };
        for n in 0..u32::MAX {
            let path = std::env::temp_dir()
                .join(format!("mv-hub-{}-{stamp}-{n}.{ext}", std::process::id()));
            match std::fs::File::create_new(&path) {
                Ok(mut file) => {
                    let tmp = Self(path);
                    let result = file.write_all(raw);
                    drop(file);
                    result?;
                    return Ok(tmp);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        anyhow::bail!("нет свободного имени для загрузки партии")
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn unique() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

/// Партия-комната: мир строит поток комнаты (этапы новой игры — создателю), готово — `HubEnter` и сокет комнате.
#[allow(clippy::too_many_arguments)]
async fn party_room(
    sock: &mut TcpStream,
    addr: SocketAddr,
    slot: Slot,
    opts: &HubOpts,
    mods: Vec<String>,
    party: HubParty,
    password: String,
    what: String,
    reload_by: Option<&str>,
    make: impl FnOnce(&AtomicU8) -> anyhow::Result<(World, FilmHistory, Option<i32>)> + Send + 'static,
) -> Handled {
    let (reg, from) = (slot.reg.clone(), slot.from);
    let id = take_id(&reg);
    let dir = opts
        .save_dir
        .join("rooms")
        .join(format!("{id}-{}", unique() / 1_000_000_000));
    let stage = Arc::new(AtomicU8::new(0));
    let (tx, rx) = std::sync::mpsc::channel();
    info!("хаб: {addr} — {what}, комната {id}");
    spawn_party(
        reg.clone(),
        id,
        opts.clone(),
        mods,
        dir,
        party,
        Some((stage.clone(), slot)),
        from,
        password,
        make,
        tx,
    )
    .map_err(|e| format!("{e:#}"))?;
    let mut sent = 0u8;
    let mut last = Instant::now();
    let ready = loop {
        match rx.try_recv() {
            Ok(r) => break r,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return Err("партия не создалась".into());
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        let k = stage.load(Ordering::Relaxed);
        if k != sent || last.elapsed() >= Duration::from_secs(5) {
            sent = k;
            reply(sock, &ServerMsg::HubStage(k)).await?;
            last = Instant::now();
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let (line, screen, tx) = ready?;
    if let Some(name) = reload_by {
        close_stale(&reg, id, name);
    }
    enter(sock, id, None, line, screen).await?;
    Ok(Some(tx))
}

/// Партию загрузили заново: у прежней комнаты той же партии (то же имя в списке и та же галактика, загрузивший — её рейнджер),
/// если в ней никого нет, срок ожидания не нужен — иначе в списке две комнаты с одним именем, и вошедший попадает в
/// пустую прежнюю. Она закрывается сразу, с автосейвом в своей папке, как по сроку.
fn close_stale(reg: &Reg, id: u32, creator: &str) {
    let r = rooms(reg);
    let Some(new) = r.map.get(&id).map(Entry::status) else {
        return;
    };
    let title = &new.title;
    for (&old, e) in &r.map {
        if old == id || e.kind != HubKind::Party || e.permanent {
            continue;
        }
        let Ok(st) = e.status.lock() else {
            continue;
        };
        if st.players.is_empty()
            && st.title == *title
            && st.galaxy == new.galaxy
            && st.rangers.iter().any(|x| x.name == creator)
        {
            info!(
                "хаб: «{creator}» загрузил партию «{title}» в комнату {id} — пустая прежняя {old} закрывается"
            );
            e.close.notify_one();
        }
    }
}

/// Настройки создателя — миру партии.
fn set_party(world: &mut World, party: &HubParty) {
    world.set_private_treasury(party.private_treasury);
    world.set_private_storage(party.private_storage);
    world.set_private_maps(party.private_maps);
    world.set_private_survey(party.private_survey);
    world.set_private_probes(party.private_probes);
    world.set_private_clan_side(party.private_clan_side);
    world.set_private_clan_story(party.private_clan_story);
    world.set_death_rule(crate::host::death_rule((
        party.death_penalty,
        party.death_capsule,
    )));
    world.death_rule.capsule_days = party.capsule_days;
}

/// Последнее сохранение без окна в папке упавшей партии `dir`: новое, а не читается — прежнее.
fn last_saved(dir: &std::path::Path, opts: &HubOpts) -> Option<(PathBuf, World, FilmHistory)> {
    let mut files: Vec<_> = [crate::AUTOSAVE, crate::TURNSAVE]
        .iter()
        .map(|stem| dir.join(format!("{stem}.{}", crate::savegame::EXT)))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .collect();
    files.sort();
    files.into_iter().rev().find_map(|(_, p)| {
        let read = match opts.test_world {
            Some(make) => Ok((make(), FilmHistory::new())),
            None => crate::savegame::load_all(&p, &opts.game, &opts.lang),
        };
        read.inspect_err(|e| error!("хаб: {}: {e:#}", p.display()))
            .ok()
            .map(|(w, h)| (p, w, h))
    })
}

/// Итог постройки мира комнаты: строка о мире, экран возврата, вход комнаты.
type Ready = Result<(String, Option<i32>, mpsc::Sender<Pass>), String>;

/// Поток партии-комнаты: мир, регистрация в реестре, `serve_opts` с подключениями от хаба; конец — из реестра.
/// `making` — этапы новой игры и место создаваемой партии (у постоянной партии сервера — нет).
#[allow(clippy::too_many_arguments)]
fn spawn_party(
    reg: Reg,
    id: u32,
    opts: HubOpts,
    mods: Vec<String>,
    dir: PathBuf,
    mut party: HubParty,
    making: Option<(Arc<AtomicU8>, Slot)>,
    from: Option<IpAddr>,
    password: String,
    make: impl FnOnce(&AtomicU8) -> anyhow::Result<(World, FilmHistory, Option<i32>)> + Send + 'static,
    ready: std::sync::mpsc::Sender<Ready>,
) -> anyhow::Result<()> {
    let permanent = making.is_none();
    std::thread::Builder::new()
        .name(format!("mv-room-{id}"))
        .stack_size(host::PARTY_STACK)
        .spawn(move || {
            // В журнале строки до четырёх партий вперемешку — у каждой номер комнаты.
            let _room = tracing::info_span!("room", n = id).entered();
            // Данные партии — с набором модов комнаты.
            mv_data::install::set_thread_mods(Some(mods.clone()));
            let (stage, slot) = making.unzip();
            let stage = stage.unwrap_or_default();
            let (mut world, history, screen) = match make(&stage) {
                Ok(mut w) => {
                    crate::savegame::clean_names(&mut w.0);
                    w
                }
                Err(e) => {
                    warn!("хаб: комната {id}: {e:#}");
                    let _ = ready.send(Err(format!("партия не создалась: {e:#}")));
                    return;
                }
            };
            set_party(&mut world, &party);
            let line = host::world_line(&world);
            // Имя в списке — сразу, до первого хода комнаты: по нему хаб узнаёт прежнюю комнату партии.
            let status = Arc::new(Mutex::new(RoomStatus {
                title: world
                    .players
                    .values()
                    .next()
                    .map(|p| p.name.clone())
                    .unwrap_or_default(),
                locked: !password.is_empty(),
                // У постоянной партии создателя нет — ждать некого.
                opened: permanent,
                password,
                galaxy: galaxy_mark(&world),
                ..RoomStatus::default()
            }));
            let (tx, rx) = mpsc::channel::<Pass>(16);
            let mut entry = Entry::new(HubKind::Party, mods, tx.clone(), status.clone(), from);
            entry.permanent = permanent;
            let close = entry.close.clone();
            rooms(&reg).map.insert(id, entry);
            let listed = Listed {
                reg,
                id,
                what: "комната",
            };
            // Комната в списке — место создаваемой больше не нужно.
            drop(slot);
            info!("хаб: комната {id} — партия: {line}");
            let _ = ready.send(Ok((line, screen, tx)));
            let hooks = PartyHooks {
                status,
                idle_close: (!permanent).then_some(opts.idle),
                close,
            };
            let (mut rx, mut state) = (rx, (world, history));
            let mut fell: Option<Instant> = None;
            loop {
                let (world, history) = state;
                let run = || run_party(rx, world, history, &opts, &dir, &party, &hooks);
                let Err(why) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) else {
                    return;
                };
                // Расчёт упал: партия поднимается под тем же номером из последнего сохранения, и клиенты входят в неё
                // сами. Упала вскоре опять — ошибка та же, комната закрывается; сохранение, с
                // которого она поднималась, у игроков уже есть: первое после входа уходит им сразу.
                let again = fell.is_some_and(|t| t.elapsed() < FALL_GAP);
                fell = Some(Instant::now());
                let saved = (!again).then(|| last_saved(&dir, &opts)).flatten();
                let Some((file, mut world, history)) = saved else {
                    std::panic::resume_unwind(why);
                };
                crate::savegame::clean_names(&mut world);
                // Ход, чат и пароль — те, что были у партии перед сбоем.
                let now = {
                    let mut st = hooks.status.lock().unwrap_or_else(PoisonError::into_inner);
                    st.players.clear();
                    st.party
                };
                party = now.unwrap_or(party);
                set_party(&mut world, &party);
                error!(
                    "хаб: комната {id}: сбой расчёта, партия поднята из {}: {}",
                    file.display(),
                    host::world_line(&world)
                );
                let (tx, new) = mpsc::channel::<Pass>(16);
                if let Some(e) = rooms(&listed.reg).map.get_mut(&id) {
                    e.tx = tx;
                }
                (rx, state) = (new, (world, history));
            }
        })
        .context("хаб: поток комнаты")?;
    Ok(())
}

/// Вести партию комнаты `dir` до её конца — на этом потоке, со своим рантаймом: он уходит вместе с партией, и упавшая не
/// оставляет ни подключений, ни задач.
fn run_party(
    rx: mpsc::Receiver<Pass>,
    world: World,
    history: FilmHistory,
    opts: &HubOpts,
    dir: &std::path::Path,
    party: &HubParty,
    hooks: &PartyHooks,
) {
    // Цикл партии остаётся на потоке комнаты. Чтение и отправку
    // сокетов обслуживает отдельный поток даже во время расчёта.
    // Общий пул мира доступен всем комнатам.
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            warn!("хаб: комната: {e}");
            return;
        }
    };
    let settings = Settings {
        turn_timer_ms: party.timer_ms,
        film_ms: 2500,
    };
    let (password, owner) = {
        let st = hooks.status.lock().unwrap_or_else(PoisonError::into_inner);
        (st.password.clone(), st.owner.clone())
    };
    let permanent = hooks.idle_close.is_none();
    let r = rt.block_on(serve_opts(
        rx,
        world,
        settings,
        ServeOpts {
            save_dir: Some(dir.to_path_buf()),
            turn_save: party.turn_save,
            game: Some(opts.game.clone()),
            lang: opts.lang.clone(),
            chat: Some(Arc::new(std::sync::atomic::AtomicBool::new(party.chat))),
            // Бои партии и предел игроков создателя.
            battle: Some(Arc::new(std::sync::atomic::AtomicU32::new(
                party.battle_pvp.bits(),
            ))),
            max_players: party.max_players,
            password,
            owner,
            history,
            matrixnet: opts.matrixnet.clone(),
            away: opts.away,
            hub: Some(hooks.clone()),
            ownerless: permanent,
            // Режим ходов создателя на момент создания.
            continuous: party.continuous,
            ..ServeOpts::default()
        },
    ));
    if let Err(e) = r {
        warn!("хаб: комната: {e:#}");
    }
}

/// Поток комнаты текстового квеста: комната с ключом создателя на квестах и текстах
/// установки (с модами сервера); ушёл создатель — комната закрыта и уходит из реестра. В списке — имя создателя.
fn spawn_tq(
    reg: Reg,
    id: u32,
    opts: &HubOpts,
    creator: String,
    set: Vec<String>,
    from: Option<IpAddr>,
) -> anyhow::Result<(mpsc::Sender<Pass>, u64)> {
    let key = unique().wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let (tx, rx) = mpsc::channel::<Pass>(16);
    let status = Arc::new(Mutex::new(RoomStatus {
        title: creator,
        ..RoomStatus::default()
    }));
    let entry = Entry::new(HubKind::Tq, set.clone(), tx.clone(), status.clone(), from);
    let close = entry.close.clone();
    rooms(&reg).map.insert(id, entry);
    let (game, lang) = (opts.game.clone(), opts.lang.clone());
    // Поток не создался — запись уходит вместе с замыканием.
    let listed = Listed {
        reg,
        id,
        what: "комната квеста",
    };
    std::thread::Builder::new()
        .name(format!("mv-tq-{id}"))
        .spawn(move || {
            let _room = tracing::info_span!("room", n = id).entered();
            let _listed = listed;
            // Квесты и тексты — с набором модов комнаты.
            mv_data::install::set_thread_mods(Some(set));
            let mods = Some(mv_data::install::network_mods(&game));
            let room = match crate::quest_room::QuestData::shared(&game, &lang) {
                Ok(d) => d.room_of(mods, Some(key), None),
                Err(e) => {
                    // Без данных игры квестов нет: выбор отвечает «нет квеста».
                    warn!("хаб: комната квеста {id}: данные игры не открылись ({e:#})");
                    crate::quest_room::Room::new(crate::quest_room::RoomOpts {
                        quests: Box::new(|_| None),
                        texts: crate::menu_tq::MenuTexts::default(),
                        mods,
                        key: Some(key),
                        seed: None,
                    })
                }
            };
            let mut room = room;
            room.hub_status = Some(status);
            room.close = close;
            if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                rt.block_on(async move {
                    if let Err(e) = crate::quest_room::serve_quest(rx, room).await {
                        warn!("хаб: комната квеста {id}: {e:#}");
                    }
                });
            }
        })
        .context("хаб: поток комнаты квеста")?;
    Ok((tx, key))
}

/// Поток боя арены: комната с ключом создателя; ушёл создатель — комната закрыта и уходит из реестра.
fn spawn_arena(
    reg: Reg,
    id: u32,
    opts: &HubOpts,
    creator: String,
    set: Vec<String>,
    from: Option<IpAddr>,
) -> anyhow::Result<(mpsc::Sender<Pass>, u64)> {
    let key = unique().wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let (tx, rx) = mpsc::channel::<Pass>(16);
    let status = Arc::new(Mutex::new(RoomStatus {
        title: creator,
        ..RoomStatus::default()
    }));
    let entry = Entry::new(
        HubKind::Arena,
        set.clone(),
        tx.clone(),
        status.clone(),
        from,
    );
    rooms(&reg).map.insert(id, entry);
    let (game, lang) = (opts.game.clone(), opts.lang.clone());
    let listed = Listed {
        reg,
        id,
        what: "бой арены",
    };
    std::thread::Builder::new()
        .name(format!("mv-arena-{id}"))
        .spawn(move || {
            let _room = tracing::info_span!("room", n = id).entered();
            let _listed = listed;
            // Арены — с набором модов комнаты.
            mv_data::install::set_thread_mods(Some(set));
            let room = crate::arena::Room::new(crate::arena::RoomOpts {
                maps: crate::arena::maps_of(&game, &lang),
                mods: Some(mv_data::install::network_mods(&game)),
                key: Some(key),
                seed: None,
            });
            let mut room = room;
            room.hub_status = Some(status);
            if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                rt.block_on(async move {
                    if let Err(e) = crate::arena::serve_arena(rx, room).await {
                        warn!("хаб: бой арены {id}: {e:#}");
                    }
                });
            }
        })
        .context("хаб: поток боя арены")?;
    Ok((tx, key))
}

/// Выбор экрана новой игры из запроса клиента: раса, характер и уровни сложности — в своих
/// границах.
fn new_params(game: &HubNewGame, name: &str) -> NewParams {
    NewParams {
        seed: game.seed,
        race: game.race.min(4),
        character: game.character.clamp(1, 5),
        background: game.background,
        difficulty: game.difficulty.map(|l| l.min(9)),
        rules: game.rules.clone(),
        prerun: 301,
        name: name.into(),
        face: game.face,
        skills: game.skills,
        items: game.items,
        iron: game.iron,
    }
}
