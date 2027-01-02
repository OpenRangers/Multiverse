//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.
//!
//! Сеанс мультиплеера и комната: строки
//! директории сервера (список комнат, вход, создание), общая часть лобби для комнаты сервера и LAN-гостя, правила
//! LAN-хозяина (места, команды, ИИ, старт, ре-матч). Исходящие строки копятся в [`Lobby::out`] и уходят в
//! [`Lobby::pump`] — правила проверяются тестами без сокетов.
//!
//! Этап 1 без портретов, модов боя, случайных и своих карт, журналов на сервер и цветов сторон по выбору:
//! комната с модами или с картой, которой нет в комплекте, — без «ГОТОВ» и с объяснением в строке состояния.
//! Этап 2а: вердикт сервера о своей стороне (`RESULT`) — итог, когда окно итога закрыто крестиком; жетон
//! места в папке пользователя (`SEAT` → `ENTER|…|жетон`), новый запуск клиента возвращается в идущий бой; правила матча
//! (`OPT|rules`, `OPT|nomanual`, у хозяина LAN — `rules=` и ключи `-rules`, `-fog`) и пароль комнаты (`CREATE`, `PASS`).
//! Этап 2 ч. 1: файлы карт, которые раздаёт комната, — случайная
//! (`gen_…`), своя (`cm_…`) и наборы моделей своей (`ms_…`): приём (`MAPOFFER` → `MAPNEED` → `MAPFILE`/`MAPCHUNK`/
//! `MAPEND` → `MAPOK`/`MAPFAIL`), `START` ждёт файла; случайная карта у хозяина комнаты сервера (`OPT|gen`, `GENNOW`,
//! `GENSET`, `GENPROG`) и у хозяина LAN (генератор комплекта, раздача гостям); своя карта хозяина — серверу кусками
//! (`MAPPUT` → `MAPPUTGO` → `MAPPART`… `MAPPUTEND` → `MAPPUTOK`), у хозяина LAN — гостям; правило отсутствующей карты
//! (`MapAbsentRule`).

use super::kit::{self, MapInfo};
use super::link::{self, HostEv, Link, LinkEv, Listener};
use super::logs::Logs;
use super::mapfile;
use super::mapgen::{self, GenEv, GenOpts};
use super::maplib::{self, LibMap, Purpose};
use super::modlib::{self, ModLib};
use super::mods::{self, Mods};
use super::wire::{self, RoomInfo, Rules, Slot, State};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Instant;

/// Присланный файл больше — не карта (`MapRxMax`).
const RX_MAX: usize = 32 << 20;
/// Генератора нет (`GenMissing`).
pub const GEN_MISSING: &str =
    "Для случайной карты нет генератора: FightsLab\\maptools\\mapgen.exe из комплекта.";

/// Чем занят сеанс.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Общий сервер: директория комнат, комната.
    Server,
    /// Хозяин LAN-лобби.
    LanHost,
    /// Гость LAN-лобби.
    LanGuest,
}

/// Исходящее.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// Строка серверу или LAN-хозяину.
    Up(String),
    /// Строка гостю `id` (у хозяина LAN).
    To(u32, String),
    /// Закрыть соединение гостя после отправленного.
    Drop(u32),
    /// Файл гостю кусками (`MAPFILE`, `MAPCHUNK`…, `MAPEND`) из своего потока.
    File(u32, String, Arc<Vec<u8>>),
    /// Строки файла мода гостю (`LIBFILE`…`LIBDONE` или `LIBNO`) — в очередь его файлов.
    Lib(u32, Vec<String>),
}

/// Загрузка набора комнаты: его строка, моды с отпечатками, моды в пути, первая беда.
type RoomFetch = (String, Vec<(String, String)>, Vec<String>, Option<String>);

/// Выбор карты вкладки «СООБЩЕСТВО» хозяином (`CloudPick`): карта библиотеки или карта мода на диске, её мод, моды в
/// пути и первая беда с ними.
struct CommunityPick {
    file: String,
    title: String,
    lib: Option<LibMap>,
    local: Option<MapInfo>,
    mod_name: String,
    mods_wait: Vec<String>,
    why: Option<String>,
}

/// Запуск боя: ключи лобби, зритель ли, карта.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    generation: u64,
    pub args: Vec<String>,
    pub spectate: bool,
    /// Люди на стороне 1 в момент START. Поздний STATE уже может отражать уход игрока.
    pub side_one_humans: Option<u8>,
}

/// Гость LAN-хозяина.
#[derive(Clone, Debug, Default)]
struct Guest {
    name: String,
    slot: Option<usize>,
    joined: bool,
    /// Раздаваемый файл: подтвердил (`MAPOK`), предложен; наборы моделей — так же.
    map_ok: String,
    map_offered: String,
    sets_ok: BTreeSet<String>,
    sets_offered: BTreeSet<String>,
    /// Портрет гостя (`AVATAR`, base64 PNG 48×48) — для следующих вошедших.
    avatar: String,
}

/// Файл, который раздаёт хозяин LAN: случайная или своя карта (`genFile`, `genBytes`) и наборы моделей своей.
struct Hand {
    file: String,
    bytes: Arc<Vec<u8>>,
    hash: String,
    /// Своя карта (`cmMap`), не случайная.
    cm: bool,
    sets: Vec<(String, Arc<Vec<u8>>, String)>,
}

/// Состояние хозяина LAN.
struct Host {
    listener: Option<Listener>,
    guests: BTreeMap<u32, Guest>,
    /// Мест за сторону (одно, когда нет).
    seats: BTreeMap<i32, usize>,
    map: MapInfo,
    rng: u64,
    /// Случайная карта: включена, генерируется, работа генератора, карта до неё, настройки, последний `GENPROG`.
    gen_map: bool,
    gen_busy: bool,
    gen_job: Option<mapgen::GenJob>,
    gen_prev: Option<MapInfo>,
    gen_set: GenOpts,
    gen_prog_sent: String,
    hand: Option<Hand>,
}

/// Принимаемый файл (`MAPFILE`): имя, sha256, размер, куски base64.
struct MapRx {
    file: String,
    hash: String,
    size: usize,
    parts: Vec<Option<String>>,
    got: usize,
}

pub struct Lobby {
    pub mode: Mode,
    /// Имя, под которым нас знает комната.
    pub my_name: String,
    /// Штамп сборки движка ([`super::stamp`]).
    pub stamp: String,
    /// Адрес сервера или LAN-хозяина.
    pub host: String,
    pub port: u16,
    pub server_name: String,
    /// Соединение установлено и представились.
    pub connected: bool,
    link: Option<Link>,
    pub out: Vec<Out>,
    /// Список комнат сервера; `rooms_rev` растёт с каждым новым списком.
    pub rooms: Vec<RoomInfo>,
    rooms_tmp: Vec<RoomInfo>,
    pub rooms_rev: u32,
    pub in_room: bool,
    pub room_id: i32,
    pub room_title: String,
    pub owner: bool,
    pub spectator: bool,
    pub state: State,
    pub my_slot: Option<usize>,
    pub my_ready: bool,
    /// Чат комнаты: (кто, текст); `*` — сообщение комнаты.
    pub chat: Vec<(String, String)>,
    pub status: String,
    /// Окна для игрока (отказ двери, чужая версия).
    pub notices: Vec<String>,
    /// Соединение кончилось: причина — экран возвращается назад.
    pub gone: Option<String>,
    /// Комната закрыта паролем: (комната, пароль не подошёл).
    pub need_pass: Option<(i32, bool)>,
    /// Бой: начался; наша сторона; токен места; наше место ждёт; ждут чужие; кто-то победил.
    pub started: bool,
    pub my_side: i32,
    seat_token: String,
    pub absent_mine: bool,
    pub absent_others: BTreeSet<i32>,
    pub battle_decided: bool,
    /// Вердикт сервера о нашей стороне (`RESULT|сторона|кто|1/0`): победа или поражение; `None` — не сказан.
    pub verdict: Option<bool>,
    /// Строки хозяина новой комнаты — правила матча — уходят, когда сервер скажет `ENTERED` хозяину.
    pending_opts: Vec<String>,
    /// Входим с жетоном места или просим `REJOIN`: следующий `START` — возврат в идущий бой.
    rejoining: bool,
    /// Зрителем — по своему выбору (иначе бой зрителю предлагается кнопкой).
    choose_watch: bool,
    /// Бой ждёт запуска движка; бой зрителю предложен.
    launch_generation: u64,
    pub launch: Option<Launch>,
    pub watch_offer: Option<Launch>,
    /// Движок открыт (ставит экран).
    pub game_alive: bool,
    /// Карты комплекта и его корень: карты комнаты нет — «ГОТОВ» недоступен.
    pub known_maps: Vec<MapInfo>,
    pub kit_root: std::path::PathBuf,
    pub kit_only: bool,
    /// Моды комплекта: выбор игрока, набор боя, набор комнаты.
    pub mods: Mods,
    room_mods_wire: Option<String>,
    mods_answered: Option<String>,
    mods_sent: Option<String>,
    /// Набор комнаты ждёт ответа игрока (окно «МОДЫ КОМНАТЫ»).
    pub mods_ask: Option<String>,
    /// Библиотека модов и карт соединения (сервер; у LAN-гостя — файлы хозяина).
    pub modlib: ModLib,
    /// `MAPOFFER` карты библиотеки, которое ждёт её список (`cloudOfferWait`): имя, байт, sha256.
    lib_offer_wait: Option<(String, String, String)>,
    /// Предложение, которое ждёт каталога, карты или её арта.
    lib_target: Option<(String, String)>,
    rx_failed: BTreeSet<String>,
    /// Миниатюры библиотеки, которые экран уже видел.
    thumbs_seen: u32,
    /// Выбор карты сообщества в пути и чем он кончился (забирает экран).
    pick: Option<CommunityPick>,
    pub pick_done: Option<Result<MapInfo, String>>,
    /// Журналы боёв: очередь и отправка серверу.
    pub logs: Logs,
    /// Загрузки, которых ждут: набор комнаты (строка, набор, моды в пути, первая беда), выбор игрока из настроек,
    /// моды, которые игрок качает со страницы модов.
    room_fetch: Option<RoomFetch>,
    picked_fetch: Option<(Vec<String>, Option<String>)>,
    pub page_fetch: Vec<String>,
    pub map_absent: bool,
    pub mods_waiting: bool,
    enter: (i32, bool, String),
    host_state: Option<Host>,
    /// Ход генерации случайной карты комнаты (`GENPROG`).
    pub gen_prog: mapgen::Progress,
    /// Файлы, которые мы просили (`MAPNEED`): имя → sha256; принимаемый файл; `START`, который ждёт файла.
    rx_want: BTreeMap<String, String>,
    /// В LAN наборы новой карты могут быть предложены до самой карты и до STATE.
    offered_sets: BTreeSet<String>,
    rx: Option<MapRx>,
    launch_after_map: Option<Launch>,
    /// Своя карта хозяина комнаты сервера: предложена серверу (`MAPPUT`), наборы моделей следом, ход выгрузки в
    /// процентах (−1 — нет, 100 — сервер проверяет).
    cm_up_sent: String,
    cm_sets_left: VecDeque<String>,
    pub cm_up_pct: Arc<AtomicI32>,
    /// Файл карты лёг на диск — картинку заново.
    pub disk_rev: u32,
    /// Что-то изменилось — экран перестраивает списки.
    pub rev: u32,
    /// Портреты по имени места, смена — `avatars_rev`.
    pub avatars: BTreeMap<String, image::RgbaImage>,
    pub avatars_rev: u32,
    /// Свой портрет base64 (`AvatarB64` лаунчера) и имя, под которым он лежит в `avatars`.
    my_avatar: String,
    my_avatar_key: String,
}

fn now_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(7, |d| d.as_nanos() as u64)
        | 1
}

impl Lobby {
    fn new(mode: Mode, name: &str, stamp: &str, host: &str, port: u16) -> Self {
        Self {
            mode,
            my_name: wire::sanitize(name.trim()),
            stamp: stamp.to_string(),
            host: host.to_string(),
            port,
            server_name: String::new(),
            connected: false,
            link: None,
            out: Vec::new(),
            rooms: Vec::new(),
            rooms_tmp: Vec::new(),
            rooms_rev: 0,
            in_room: false,
            room_id: 0,
            room_title: String::new(),
            owner: false,
            spectator: false,
            state: State::default(),
            my_slot: None,
            my_ready: false,
            chat: Vec::new(),
            status: String::new(),
            notices: Vec::new(),
            gone: None,
            need_pass: None,
            started: false,
            my_side: -1,
            seat_token: String::new(),
            absent_mine: false,
            absent_others: BTreeSet::new(),
            battle_decided: false,
            verdict: None,
            pending_opts: Vec::new(),
            rejoining: false,
            choose_watch: false,
            launch_generation: 0,
            launch: None,
            watch_offer: None,
            game_alive: false,
            known_maps: Vec::new(),
            mods: Mods::default(),
            room_mods_wire: None,
            mods_answered: None,
            mods_sent: None,
            mods_ask: None,
            modlib: ModLib::default(),
            lib_target: None,
            rx_failed: BTreeSet::new(),
            lib_offer_wait: None,
            thumbs_seen: 0,
            pick: None,
            pick_done: None,
            logs: Logs::default(),
            room_fetch: None,
            picked_fetch: None,
            page_fetch: vec![],
            kit_root: Default::default(),
            kit_only: false,
            map_absent: false,
            mods_waiting: false,
            enter: (0, false, String::new()),
            host_state: None,
            gen_prog: mapgen::Progress::default(),
            rx_want: BTreeMap::new(),
            offered_sets: BTreeSet::new(),
            rx: None,
            launch_after_map: None,
            cm_up_sent: String::new(),
            cm_sets_left: VecDeque::new(),
            cm_up_pct: Arc::new(AtomicI32::new(-1)),
            disk_rev: 0,
            rev: 0,
            avatars: BTreeMap::new(),
            avatars_rev: 0,
            my_avatar: String::new(),
            my_avatar_key: String::new(),
        }
    }

    /// Свой портрет: серверу — после `OK`, хозяину LAN — как только есть соединение (за
    /// `JOIN`); уже вошли — сейчас. У хозяина — гостям при входе. Негодная картинка — без портрета.
    pub fn set_avatar(&mut self, b64: String) {
        if crate::profile::avatar_from_b64(&b64).is_none() {
            return;
        }
        self.my_avatar = b64;
        self.own_avatar();
        match self.mode {
            Mode::LanGuest if self.connected => self.send_avatar(),
            Mode::Server if self.connected && !self.server_name.is_empty() => self.send_avatar(),
            Mode::LanGuest => {}
            Mode::LanHost => {
                let l = format!("AV|{}|{}", self.my_name, self.my_avatar);
                self.broadcast(&l);
            }
            Mode::Server => {}
        }
    }

    /// Соединение есть: гость LAN — в лобби и сразу портрет хозяину (за `JOIN`, как `ClientLoop` лаунчера; строки до
    /// соединения не уходят).
    fn on_connected(&mut self) {
        self.connected = true;
        if self.mode == Mode::LanGuest {
            self.in_room = true;
            self.status = "Подключено. Ждём настройки лобби...".into();
            self.send_avatar();
        }
    }

    fn send_avatar(&mut self) {
        if !self.my_avatar.is_empty() {
            let l = format!("AVATAR|{}", self.my_avatar);
            self.up(l);
        }
    }

    /// Свой портрет — под именем, под которым нас знает комната (имя сменилось — переложить).
    fn own_avatar(&mut self) {
        let Some(im) = crate::profile::avatar_from_b64(&self.my_avatar) else {
            return;
        };
        if self.my_avatar_key != self.my_name {
            self.avatars.remove(&self.my_avatar_key);
        }
        self.my_avatar_key = self.my_name.clone();
        self.avatars.insert(self.my_name.clone(), im);
        self.avatars_rev = self.avatars_rev.wrapping_add(1);
        self.rev += 1;
    }

    /// Чужой портрет (`AV|имя|base64`): негодный или пустой — портрета нет.
    fn take_avatar(&mut self, who: &str, b64: &str) {
        if who.is_empty() {
            return;
        }
        match crate::profile::avatar_from_b64(b64) {
            Some(im) => {
                self.avatars.insert(who.to_string(), im);
            }
            None => {
                self.avatars.remove(who);
            }
        }
        self.avatars_rev = self.avatars_rev.wrapping_add(1);
        self.rev += 1;
    }

    /// Вход в комнату: чужие портреты — той комнаты, свой остаётся (`ForgetOthersAvatars`).
    fn forget_others_avatars(&mut self) {
        let mine = self.avatars.remove(&self.my_avatar_key);
        self.avatars.clear();
        if let Some(im) = mine {
            self.avatars.insert(self.my_avatar_key.clone(), im);
        }
        self.avatars_rev = self.avatars_rev.wrapping_add(1);
    }

    pub fn server(name: &str, stamp: &str, host: &str, port: u16) -> Self {
        let mut l = Self::server_mods(name, stamp, Mods::default(), host, port);
        l.kit_only = true;
        l
    }

    pub fn server_mods(name: &str, stamp: &str, mods: Mods, host: &str, port: u16) -> Self {
        let mut l = Self::new(Mode::Server, name, stamp, host, port);
        l.status = format!("Подключение к серверу {host}:{port}...");
        let full = mods.engine_stamp(stamp);
        l.mods = mods;
        let hello = if stamp.is_empty() {
            format!("HELLO|{}", wire::DIR_VER)
        } else {
            format!("HELLO|{}|{full}|{stamp}", wire::DIR_VER)
        };
        l.link = Some(Link::connect(host, port, vec![hello]));
        l
    }

    pub fn lan_guest_mods(name: &str, stamp: &str, mods: Mods, ip: &str) -> Self {
        let mut l = Self::new(Mode::LanGuest, name, stamp, ip, wire::LAN_PORT);
        l.status = format!("Подключение к {ip}...");
        let full = mods.engine_stamp(stamp);
        l.mods = mods;
        let join = format!("JOIN|{}|{}|{full}|{stamp}", l.my_name, wire::LOBBY_VER);
        l.link = Some(Link::connect(ip, wire::LAN_PORT + 1, vec![join]));
        l
    }

    /// LAN-хозяин: порт лобби `27961`, хозяин — на первом свободном месте карты `map`.
    pub fn lan_host(name: &str, stamp: &str, map: MapInfo) -> Result<Self, String> {
        let listener = Listener::listen(wire::LAN_PORT + 1)
            .map_err(|e| format!("Не удалось открыть лобби-порт {}: {e}", wire::LAN_PORT + 1))?;
        let mut l = Self::host_core(name, stamp, map);
        if let Some(h) = l.host_state.as_mut() {
            h.listener = Some(listener);
        }
        Ok(l)
    }

    pub(crate) fn host_core(name: &str, stamp: &str, map: MapInfo) -> Self {
        let mut l = Self::new(Mode::LanHost, name, stamp, "", wire::LAN_PORT);
        let rng = now_seed();
        l.host_state = Some(Host {
            listener: None,
            guests: BTreeMap::new(),
            seats: BTreeMap::new(),
            map,
            rng,
            gen_map: false,
            gen_busy: false,
            gen_job: None,
            gen_prev: None,
            gen_set: GenOpts::room(),
            gen_prog_sent: String::new(),
            hand: None,
        });
        l.connected = true;
        l.in_room = true;
        l.owner = true;
        l.my_ready = true;
        l.state.seed = l.next_seed();
        l.state.port = wire::LAN_PORT;
        l.state.cl = true;
        l.state.colors = wire::default_colors();
        l.rebuild_slots();
        l.status = "Лобби открыто. Ждём игроков.".into();
        l
    }

    fn next_seed(&mut self) -> i32 {
        let Some(h) = self.host_state.as_mut() else {
            return 1;
        };
        h.rng ^= h.rng << 13;
        h.rng ^= h.rng >> 7;
        h.rng ^= h.rng << 17;
        1 + (h.rng % 999_999_998) as i32
    }

    /// Хозяин комнаты: LAN-хозяин или хозяин комнаты сервера.
    pub fn boss(&self) -> bool {
        self.mode == Mode::LanHost || (self.mode == Mode::Server && self.owner)
    }

    fn up(&mut self, line: String) {
        self.out.push(Out::Up(line));
    }

    /// Обмен: входящие строки и события, затем исходящие. Без соединения (тесты) исходящие остаются в очереди.
    pub fn pump(&mut self) {
        let mut evs = Vec::new();
        if let Some(link) = &self.link {
            while let Ok(e) = link.rx.try_recv() {
                evs.push(e);
            }
        }
        for e in evs {
            match e {
                LinkEv::Connected => self.on_connected(),
                LinkEv::Line(l) => self.line(&l),
                LinkEv::Closed(why) => {
                    if self.gone.is_none() {
                        self.gone = Some(if self.connected {
                            format!("Соединение закрыто: {why}")
                        } else {
                            format!("Нет связи с {}:{}: {why}", self.host, self.port)
                        });
                    }
                    self.connected = false;
                    self.link = None;
                }
            }
        }
        let mut hev = Vec::new();
        if let Some(l) = self.host_state.as_ref().and_then(|h| h.listener.as_ref()) {
            while let Ok(e) = l.rx.try_recv() {
                hev.push(e);
            }
        }
        for e in hev {
            match e {
                HostEv::Came(id) => {
                    if let Some(h) = self.host_state.as_mut() {
                        h.guests.insert(id, Guest::default());
                    }
                }
                HostEv::Line(id, l) => self.guest_line(id, &l),
                HostEv::Gone(id) => self.guest_gone(id),
            }
        }
        self.poll_gen();
        if self.mode == Mode::Server && self.connected {
            for l in self.logs.pump(Instant::now(), self.game_alive) {
                self.up(l);
            }
        }
        for n in std::mem::take(&mut self.logs.notes) {
            println!("мультиплеер: {n}");
        }
        self.flush();
    }

    fn flush(&mut self) {
        if self.link.is_none()
            && self
                .host_state
                .as_ref()
                .is_none_or(|h| h.listener.is_none())
        {
            return;
        }
        for o in std::mem::take(&mut self.out) {
            match o {
                Out::Up(l) => {
                    if let Some(k) = &self.link {
                        k.send(&l);
                    }
                }
                Out::To(id, l) => {
                    if let Some(s) = self.host_state.as_ref().and_then(|h| h.listener.as_ref()) {
                        s.send(id, &l);
                    }
                }
                Out::Drop(id) => {
                    if let Some(s) = self.host_state.as_ref().and_then(|h| h.listener.as_ref()) {
                        s.drop_guest(id);
                    }
                }
                Out::File(id, name, data) => {
                    if let Some(s) = self.host_state.as_ref().and_then(|h| h.listener.as_ref()) {
                        s.send_file(id, &name, data);
                    }
                }
                Out::Lib(id, lines) => {
                    if let Some(s) = self.host_state.as_ref().and_then(|h| h.listener.as_ref()) {
                        s.send_queued(id, lines);
                    }
                }
            }
        }
    }

    /// Закрыть сеанс: из комнаты сервера — `LEAVE|`, гость LAN — `LEAVE|`, хозяин закрывает порт.
    pub fn close(&mut self) {
        if self.in_room && self.mode != Mode::LanHost {
            self.up("LEAVE|".into());
        }
        self.flush();
        if let Some(k) = self.link.take() {
            k.close();
        }
        if let Some(h) = self.host_state.as_mut()
            && let Some(l) = h.listener.take()
        {
            l.close();
        }
        self.connected = false;
    }

    fn add_chat(&mut self, who: &str, text: &str) {
        self.chat.push((who.to_string(), text.to_string()));
        if self.chat.len() > 300 {
            self.chat.remove(0);
        }
        self.rev += 1;
    }

    fn note(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.rev += 1;
    }

    // ------------------------------------------------------------------ входящие строки

    /// Строка сервера или LAN-хозяина (`HandleLobbyLine`, `HandleDirectoryLine`).
    pub fn line(&mut self, line: &str) {
        let t = wire::fields(line);
        if self.map_line(&t) {
            return;
        }
        if self.mode != Mode::LanHost && !self.kit_only && self.modlib.line(&mut self.mods, &t) {
            self.lib_after(t[0] == "LIBEND");
            return;
        }
        if self.logs_line(&t) {
            return;
        }
        let at = |i: usize| t.get(i).copied().unwrap_or("");
        match t[0] {
            "OK" if self.mode == Mode::Server => {
                self.server_name = if at(2).is_empty() {
                    "сервер".into()
                } else {
                    at(2).to_string()
                };
                self.mods_sent = None;
                self.mods_announce();
                // Портрет — раз на соединение, сервер раздаёт его комнате (`SendMyAvatar` на `OK`).
                self.send_avatar();
                // Журналы прошлых боёв этому серверу, если ждут (`LogsOnOk`, `LogsKick`).
                self.logs.connected(&self.server_key(), &t);
                self.modlib.reset();
                self.lib_offer_wait = None;
                self.pick = None;
                self.modlib.server =
                    !self.kit_only && t.iter().skip(3).any(|f| f.starts_with("lib="));
                if self.modlib.server {
                    self.up(modlib::LIST_LINE.into());
                }
                self.up("LIST|".into());
                self.up("WATCH|".into());
                self.note(format!(
                    "Сервер «{}». Обновляем список комнат...",
                    self.server_name
                ));
            }
            "WATCHING" => {}
            "ROOMS" => self.rooms_tmp.clear(),
            "ROOM" => {
                if let Some(r) = RoomInfo::parse(&t) {
                    self.rooms_tmp.push(r);
                }
            }
            "ENDROOMS" => {
                self.rooms = std::mem::take(&mut self.rooms_tmp);
                self.rooms_rev += 1;
                if !self.in_room && self.status.starts_with("Сервер «") {
                    self.status.clear();
                }
                self.rev += 1;
            }
            "ENTERED" => {
                self.room_id = at(1).parse().unwrap_or(0);
                self.owner = at(2) == "1";
                if !at(3).is_empty() {
                    self.my_name = at(3).to_string();
                }
                self.forget_others_avatars();
                self.own_avatar();
                let spect = at(4) == "S";
                self.spectator = spect;
                if spect && self.enter.1 {
                    self.choose_watch = true;
                }
                self.in_room = true;
                self.need_pass = None;
                self.chat.clear();
                let opts = std::mem::take(&mut self.pending_opts);
                if self.owner {
                    for o in opts {
                        self.up(o);
                    }
                }
                self.note(if self.owner {
                    "Вы создали комнату. Выберите карту и сторону, затем «НАЧАТЬ»."
                } else if spect && !self.enter.1 {
                    "Все места заняты — вы вошли зрителем."
                } else if spect {
                    "Вы вошли зрителем."
                } else {
                    "Вы в комнате. Выберите сторону и нажмите «ГОТОВ»."
                });
            }
            "OWNER" => {
                self.owner = at(1) == "1";
                self.note("Вы теперь хозяин комнаты.");
            }
            "AV" if t.len() >= 3 => {
                let (who, b64) = (at(1).to_string(), at(2).to_string());
                if who != self.my_name {
                    self.take_avatar(&who, &b64);
                }
            }
            "AV" | "AVOK" | "LOGS" | "LOGWANT" | "LIBREV" => {}
            "RESULT" if t.len() >= 4 => {
                if at(3) == "1" {
                    self.battle_decided = true;
                }
                // Своя сторона — итог для лобби, если окно итога движка закроют крестиком.
                if self.mode == Mode::Server
                    && !self.spectator
                    && at(1).parse::<i32>().is_ok_and(|s| s == self.my_side)
                {
                    self.verdict = Some(at(3) == "1");
                }
                // Только в строку состояния, как у лаунчера: в чат ту же весть кладёт сам сервер (`SAY|*|…`).
                self.note(format!(
                    "{} {}",
                    at(2),
                    if at(3) == "1" {
                        "победил в бою."
                    } else {
                        "проиграл бой."
                    }
                ));
            }
            "NEEDPASS" => {
                let id = at(1).parse().unwrap_or(self.enter.0);
                self.need_pass = Some((id, at(2) == "1"));
                self.note(if at(2) == "1" {
                    "Пароль не подошёл. Попробуйте ещё раз."
                } else {
                    "Комната закрыта паролем: введите пароль."
                });
            }
            "ERR" => {
                if !self.in_room && at(1) == "not in a room" {
                    return;
                }
                let message = format!(
                    "Сервер: {}",
                    if at(1).is_empty() {
                        "ошибка"
                    } else {
                        at(1)
                    }
                );
                // В комнате партии нет ручной кнопки повтора CREATE / ENTER.
                if self.kit_only && !self.in_room {
                    self.notices.push(message);
                } else {
                    self.note(message);
                }
            }
            "STATE" => self.take_state(&t),
            "SAY" if t.len() >= 3 => self.add_chat(at(1), at(2)),
            "RENAMED" if t.len() >= 2 => {
                self.my_name = at(1).to_string();
                self.own_avatar();
            }
            "SEAT" if t.len() >= 2 => {
                if kit::seat_token_ok(at(1)) {
                    self.seat_token = at(1).to_string();
                    // Копия в папке пользователя: новый запуск клиента скажет жетон во `ENTER` (`TakeSeatToken`).
                    if self.mode == Mode::Server
                        && let Err(e) =
                            kit::keep_seat(&self.server_key(), self.room_id, &self.my_name, at(1))
                    {
                        self.notices.push(e);
                    }
                }
            }
            "START" if t.len() >= 2 => self.start_line(at(1).parse().unwrap_or(0), at(2) == "S"),
            "ABSENT" if t.len() >= 4 => {
                let side: i32 = at(1).parse().unwrap_or(0);
                if self.mode == Mode::Server && side == self.my_side && self.started {
                    self.absent_mine = true;
                    self.note(if self.game_alive {
                        format!(
                            "Связь игры с сервером прервалась — игра переподключается сама ({} с).",
                            at(3)
                        )
                    } else {
                        format!(
                            "Игра закрылась. Ваше место в бою ждёт {} с — «В БОЙ».",
                            at(3)
                        )
                    });
                } else {
                    self.absent_others.insert(side);
                    let tail = if self.mode == Mode::Server && self.owner {
                        "
Хозяин может не ждать — «НЕ ЖДАТЬ»."
                    } else {
                        ""
                    };
                    self.note(format!(
                        "Игрок {} выпал из боя. Бой стоит и ждёт его {} с.{tail}",
                        at(2),
                        at(3)
                    ));
                }
            }
            "RESUMED" | "GAVEUP" if t.len() >= 3 => {
                let side: i32 = at(1).parse().unwrap_or(0);
                if side == self.my_side {
                    self.absent_mine = false;
                }
                self.absent_others.remove(&side);
                self.note(if t[0] == "RESUMED" {
                    format!("Игрок {} вернулся в бой.", at(2))
                } else {
                    format!(
                        "Игрок {} не вернулся — его сторона сдалась, бой продолжается.",
                        at(2)
                    )
                });
            }
            "REMATCH" => {
                // Вердикт прошлого боя остаётся до нового `START`: ре-матч приходит, когда движок ещё закрывается.
                self.started = false;
                self.battle_decided = false;
                self.my_ready = false;
                self.reset_launch();
                self.absent_mine = false;
                self.absent_others.clear();
                self.note(if self.spectator {
                    "Хост предлагает ре-матч. Вы по-прежнему зритель."
                } else {
                    "Хост предлагает ре-матч! Нажмите «ГОТОВ»."
                });
            }
            "KICK" => {
                self.gone = Some("Хост исключил вас из лобби.".into());
                self.notices.push("Хост исключил вас из лобби.".into());
            }
            "BADBUILD" if t.len() >= 3 => {
                self.notices.push(format!(
                    "Ваш MatrixGame.exe собран иначе, чем у остальных игроков:\nваш штамп {}, у них {}.\n\nБой \
                     отменён. Нужен один и тот же комплект MatrixNet у всех игроков.",
                    at(1),
                    at(2)
                ));
            }
            "NEEDBUILD" if t.len() >= 4 => {
                let who = if self.mode == Mode::Server {
                    "у игроков комнаты"
                } else {
                    "у хоста"
                };
                let s = format!(
                    "{who} сборка движка {}, у вас {}.\n\nНужен один и тот же комплект MatrixNet у всех игроков.",
                    at(2),
                    at(3)
                );
                self.notices.push(format!(
                    "{}\n{s}",
                    if self.mode == Mode::Server {
                        "В эту комнату не войти:"
                    } else {
                        "В это лобби не войти:"
                    }
                ));
                self.note(format!("Не войти: {}", s.lines().next().unwrap_or("")));
            }
            "FULL" => {
                let s = if self.mode == Mode::Server && !self.in_room {
                    "В комнату не войти: все места заняты живыми игроками."
                } else {
                    "Лобби заполнено (или матч уже идёт)."
                };
                self.notices.push(s.into());
                self.note(s);
            }
            "BADVER" => {
                let (who, mine) = if self.mode == Mode::Server {
                    ("сервера", wire::DIR_VER)
                } else {
                    ("хоста", wire::LOBBY_VER)
                };
                let s = format!("Версии не совпадают: у {who} {}, у нас {mine}.", at(1));
                self.notices.push(s.clone());
                self.gone = Some(s);
            }
            _ => {}
        }
    }

    /// `STATE`: места, наше место, готовность; карта и моды комнаты — можно ли быть «готовым».
    fn take_state(&mut self, t: &[&str]) {
        let Some(s) = State::parse(t) else {
            return;
        };
        if s.map_file != self.state.map_file {
            if self
                .lib_target
                .as_ref()
                .is_some_and(|(file, _)| *file != s.map_file)
            {
                self.lib_target = None;
                self.lib_offer_wait = None;
            }
            // STATE снимает раздачу прежней карты. Хозяин больше не отвечает на её MAPNEED.
            let keep = |file: &str| {
                file == s.map_file
                    || (mapfile::custom_map_name(&s.map_file) && self.offered_sets.contains(file))
            };
            self.rx_want.retain(|file, _| keep(file));
            self.rx_failed.retain(|file| keep(file));
            if self.rx.as_ref().is_some_and(|r| !keep(&r.file)) {
                self.rx = None;
            }
            self.offered_sets.clear();
        }
        // Новая генерация: полоса — с нуля, не со ста прошлой карты.
        if s.gen_busy && !self.state.gen_busy {
            self.gen_prog = mapgen::Progress {
                pct: 0,
                stage: "queue".into(),
                attempt: 1,
                tries: 1,
            };
        }
        self.my_slot = s
            .slots
            .iter()
            .position(|x| x.kind == 'P' && x.name == self.my_name);
        self.spectator = self.mode == Mode::Server
            && self.my_slot.is_none()
            && s.spectators.contains(&self.my_name);
        // `MapAbsentRule`: ни в списке, ни файлом (и в папке мода), и не та, что раздаёт сама комната (случайная, своя
        // при `cm=1`) или библиотека сервера.
        self.map_absent = !self.map_here(&s.map_file)
            && !mapfile::gen_map_name(&s.map_file)
            && !(s.cm && mapfile::custom_map_name(&s.map_file))
            && !(self.mode == Mode::Server && self.modlib.lib_map(&s.map_file).is_some());
        self.mods_from_room(s.mods_said.then(|| s.mods.clone()));
        if let Some(i) = self.my_slot {
            self.my_ready = s.slots[i].ready;
        }
        self.state = s;
        self.resume_launch();
        if (self.map_absent || self.mods_waiting) && self.my_ready && self.my_slot.is_some() {
            self.set_ready(false);
        }
        // Своя карта хозяина в комнате, у сервера которой её файла ещё нет: выгрузить (`CmUploadCheck`).
        self.cm_upload_check();
        // Во время боя строку держат вести боя (вылет, возврат, итог): `STATE` их не стирает.
        if self.started {
            self.rev += 1;
            return;
        }
        self.status = if self.spectator {
            "Вы зритель: после старта откроется игра-наблюдатель.".into()
        } else if self.my_slot.is_some() && self.mods_waiting {
            "Моды боя комнаты не те, что у вас: «ГОТОВ» недоступен, пока они не включены (строка «Моды» лобби)."
                .into()
        } else if self.my_slot.is_some() && self.map_absent {
            "Этой карты нет в вашем комплекте — «ГОТОВ» недоступен.\nПопросите хозяина сменить карту.".into()
        } else if self.my_slot.is_some() {
            if self.boss() {
                "Вы хозяин: выберите карту и места; когда все готовы — «НАЧАТЬ».".into()
            } else {
                "Вы в лобби. Выберите команду и нажмите «ГОТОВ».".into()
            }
        } else {
            "Лобби заполнено — ждём свободного места...".into()
        };
        self.rev += 1;
    }

    /// Карта есть у комплекта: в списке или файлом в `Matrix\Map`.
    fn map_here(&self, file: &str) -> bool {
        self.known_maps
            .iter()
            .any(|m| m.file.eq_ignore_ascii_case(file))
            || (mapfile::safe_map_name(file)
                && self
                    .kit_root
                    .join("Matrix")
                    .join("Map")
                    .join(file)
                    .is_file())
            || maplib::mod_of_local_map(&self.mods, file).is_some()
    }

    pub fn launch_current(&self, a: &Launch) -> bool {
        self.started && self.gone.is_none() && self.launch_generation == a.generation
    }

    fn reset_launch(&mut self) {
        self.launch_generation = self.launch_generation.wrapping_add(1);
        self.launch = None;
        self.watch_offer = None;
        self.launch_after_map = None;
    }

    fn side_one_humans(&self) -> Option<u8> {
        if self.mode != Mode::Server || self.rejoining || self.my_side != 1 {
            return None;
        }
        let slots = &self.state.slots;
        let mine = slots.get(self.my_slot?)?;
        if mine.side != 1 || mine.kind != 'P' || mine.name != self.my_name {
            return None;
        }
        let n = slots
            .iter()
            .filter(|s| s.side == 1 && s.kind == 'P')
            .count();
        (1..=wire::SEATS_PER_SIDE).contains(&n).then_some(n as u8)
    }

    /// `START|сторона[|S]`: ключи боя; зритель не по выбору — бой предлагается кнопкой.
    fn start_line(&mut self, side: i32, spect: bool) {
        self.reset_launch();
        self.started = true;
        self.battle_decided = false;
        self.verdict = None;
        self.absent_mine = false;
        self.my_side = if spect { -1 } else { side };
        let ask = spect && !self.choose_watch;
        let map = self.state.map_file.clone();
        let rec = super::engine::record_path(&map, side, spect);
        let outdir = super::engine::out_dir().unwrap_or_default();
        let ip = self.host.clone();
        let token = std::mem::take(&mut self.seat_token);
        let args = wire::JoinArgs {
            ip: &ip,
            port: self.state.port,
            side,
            record: &rec.to_string_lossy(),
            outdir: &outdir.to_string_lossy(),
            planet: &self.state.map_title,
            spectate: spect,
            seat_token: &token,
            name: &self.my_name,
            side_colors: self.state.side_colors_arg(),
            fog: self.state.fog(),
        }
        .args();
        let l = Launch {
            generation: self.launch_generation,
            args,
            spectate: spect,
            side_one_humans: self.side_one_humans(),
        };
        if ask {
            self.watch_offer = Some(l);
            self.note("В этой комнате идёт бой. «СМОТРЕТЬ» — подключиться зрителем.");
        } else {
            self.request_launch(l);
        }
        self.rejoining = false;
    }

    fn request_launch(&mut self, mut l: Launch) {
        if !self.launch_current(&l) {
            return;
        }
        if !self.rx_failed.is_empty() {
            self.note("Игра не запущена: карта комнаты не принята.");
        } else if self.lib_target.is_some()
            || !self.rx_want.is_empty()
            || self.mods_waiting
            || self.room_fetch.is_some()
        {
            self.launch_after_map = Some(l);
            self.note("Матч начался — бой запустится, когда карта комнаты скачается...");
        } else {
            let spect = l.spectate;
            l.args.extend(self.mods.engine_args(false));
            self.launch = Some(l);
            self.note(if spect {
                "Подключаемся к бою зрителем..."
            } else if self.rejoining {
                "Возвращаемся в бой — игра догонит его сама..."
            } else {
                "Матч начался — запускаем бой..."
            });
        }
    }

    fn resume_launch(&mut self) {
        if let Some(l) = self.launch_after_map.take() {
            self.request_launch(l);
        }
    }

    /// Движок закрылся: итог словами — в чат и строку состояния.
    pub fn battle_over(&mut self, words: &str) {
        self.game_alive = false;
        self.add_chat("*", words);
        let tail = if self.mode == Mode::Server && self.absent_mine {
            "\nВаше место в бою ждёт — «В БОЙ»."
        } else if self.mode == Mode::LanHost {
            "\nХозяин может сыграть «ЕЩЁ РАЗ»."
        } else {
            ""
        };
        self.note(format!("{words}{tail}"));
    }

    // ------------------------------------------------------------------ действия: сервер

    /// Список комнат (`LIST|`).
    pub fn ask_rooms(&mut self) {
        if self.connected && self.mode == Mode::Server && !self.in_room {
            self.up("LIST|".into());
        }
    }

    /// Сервер ключом жетонов (`SeatKey`): `адрес:порт`.
    fn server_key(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// Прошлый вход был зрителем (повтор после `NEEDPASS` — тем же способом).
    pub fn last_enter_spect(&self) -> bool {
        self.enter.1
    }

    /// Для комнаты запомнен жетон места: вход вернёт в идущий бой («В БОЙ» в списке комнат).
    pub fn has_kept_seat(&self, room: i32) -> bool {
        !kit::kept_seat(&self.server_key(), room, &self.my_name).is_empty()
    }

    /// Создать комнату (`CREATE|title|map|maptitle|sides|player|password`); правила матча — следом, хозяину
    /// (`OPT|rules|…`, `OPT|nomanual|1`), когда сервер впустит.
    pub fn create(
        &mut self,
        title: &str,
        map: &MapInfo,
        pass: &str,
        rules: &Rules,
        no_manual: bool,
    ) {
        let title = if title.trim().is_empty() {
            format!("{} · {}", self.my_name, map.title)
        } else {
            title.trim().to_string()
        };
        let sides = map
            .sides
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let l = format!(
            "CREATE|{}|{}|{}|{sides}|{}|{}",
            wire::sanitize(&title),
            map.file,
            wire::sanitize(&map.title),
            self.my_name,
            wire::sanitize(pass)
        );
        self.room_title = title;
        self.up(l);
        self.pending_opts.clear();
        let w = rules.wire();
        if !w.is_empty() {
            self.pending_opts.push(format!("OPT|rules|{w}"));
        }
        if no_manual {
            self.pending_opts.push("OPT|nomanual|1".into());
        }
        self.note(if pass.is_empty() {
            "Создаём комнату..."
        } else {
            "Создаём комнату с паролем..."
        });
    }

    /// Войти в комнату (`ENTER|id|имя|S|пароль[|жетон]`): игроку — жетон места, запомненный для этой комнаты.
    pub fn enter_room(&mut self, id: i32, spect: bool, pass: &str) {
        let tok = if spect {
            String::new()
        } else {
            kit::kept_seat(&self.server_key(), id, &self.my_name)
        };
        self.enter_with(id, spect, pass, &tok);
    }

    fn enter_with(&mut self, id: i32, spect: bool, pass: &str, tok: &str) {
        self.enter = (id, spect, pass.to_string());
        if let Some(r) = self.rooms.iter().find(|r| r.id == id) {
            self.room_title = r.title.clone();
        }
        let mut l = format!(
            "ENTER|{id}|{}|{}|{}",
            self.my_name,
            if spect { "S" } else { "" },
            wire::sanitize(pass)
        );
        if kit::seat_token_ok(tok) {
            l.push('|');
            l.push_str(tok);
        }
        self.rejoining = kit::seat_token_ok(tok);
        self.up(l);
        self.note(if kit::seat_token_ok(tok) {
            format!("Возвращаемся в комнату «{}»...", self.room_title)
        } else {
            format!("Входим в комнату «{}»...", self.room_title)
        });
    }

    // ------------------------------------------------------------------ действия: лобби

    pub fn set_ready(&mut self, on: bool) {
        if self.mode == Mode::LanHost || self.my_slot.is_none() {
            return;
        }
        self.my_ready = on;
        self.up(format!("READY|{}", u8::from(on)));
    }

    /// Можно нажать «ГОТОВ».
    pub fn can_ready(&self) -> bool {
        self.mode != Mode::LanHost
            && self.my_slot.is_some()
            && !self.started
            && !self.map_absent
            && !self.mods_waiting
    }

    /// Пересаживать игроков может хозяин LAN и хозяин комнаты сервера, который знает закрытые места (`cl=1` в
    /// STATE: старый сервер `MOVE` не поймёт) — до боя (`MoveSeatMenu` лаунчера).
    pub fn can_move(&self) -> bool {
        !self.started
            && (self.mode == Mode::LanHost
                || (self.mode == Mode::Server && self.owner && self.state.cl))
    }

    /// Куда пересадить игрока с места `from`: свободные места и места ИИ.
    pub fn move_targets(&self, from: usize) -> Vec<usize> {
        self.state
            .slots
            .iter()
            .enumerate()
            .filter(|(k, s)| *k != from && matches!(s.kind, 'O' | 'A'))
            .map(|(k, _)| k)
            .collect()
    }

    /// Пересадить игрока с места `from` на свободное место или место ИИ `to` (`MoveSeat`): хозяин комнаты сервера
    /// просит сервер (`MOVE|from|to`), хозяин LAN пересаживает гостя или себя сам, объявляет в чат и рассылает
    /// STATE; готовность пересаженного гостя снимается.
    pub fn move_seat(&mut self, from: usize, to: usize) {
        if !self.can_move() || !self.move_targets(from).contains(&to) {
            return;
        }
        if self.mode == Mode::Server {
            if self.state.slots.get(from).is_some_and(|s| s.kind == 'P') {
                self.up(format!("MOVE|{from}|{to}"));
            }
            return;
        }
        let Some(f) = self.state.slots.get(from).cloned() else {
            return;
        };
        match f.kind {
            'H' => self.seat_host(to),
            'P' => {
                let id = self.host_state.as_ref().and_then(|h| {
                    h.guests
                        .iter()
                        .find(|(_, g)| g.slot == Some(from))
                        .map(|(id, _)| *id)
                });
                let Some(id) = id else {
                    return;
                };
                self.seat_guest(id, to);
            }
            _ => return,
        }
        let side = self.state.slots[to].side;
        let me = self.my_name.clone();
        self.announce(&format!("{me} пересадил {} на сторону {side}", f.name));
        self.broadcast_state();
    }

    /// Сесть на место (`SIT|i`); хозяин LAN садится сам.
    pub fn sit(&mut self, idx: usize) {
        if self.mode == Mode::LanHost {
            let ok = self
                .state
                .slots
                .get(idx)
                .is_some_and(|s| matches!(s.kind, 'O' | 'A'));
            if ok && !self.started {
                self.seat_host(idx);
                self.broadcast_state();
            }
            return;
        }
        self.up(format!("SIT|{idx}"));
    }

    pub fn mods_announce(&mut self) {
        if self.mode != Mode::Server {
            return;
        }
        let line = self.mods.mods_line();
        if self.mods_sent.as_deref() == Some(line.as_str()) {
            return;
        }
        self.mods_sent = Some(line.clone());
        self.up(line);
    }

    /// Набор боя комнаты из `STATE` против своего (`ModsFromRoom`): другой — «ГОТОВ» закрыт и окно «МОДЫ КОМНАТЫ»
    /// (раз на набор); хозяин играет своим.
    fn mods_from_room(&mut self, wire: Option<String>) {
        self.room_mods_wire = wire.clone();
        let Some(w) = wire else {
            self.mods_waiting = false;
            return;
        };
        if self.mode == Mode::LanHost
            || (self.mode == Mode::Server && self.owner && self.mods.room.is_none())
        {
            self.mods_waiting = false;
            return;
        }
        if w == self.mods.wire(&self.mods.battle()) {
            self.mods_waiting = false;
            self.mods_ask = None;
            self.mods_announce();
            return;
        }
        self.mods_waiting = true;
        if self.mods_answered.as_deref() == Some(w.as_str())
            || self.mods_ask.as_deref() == Some(w.as_str())
        {
            return;
        }
        if mods::parse_wire(&w).is_none() {
            self.status = "Комната назвала моды не по правилам.".into();
            return;
        }
        self.mods_ask = Some(w);
        self.rev += 1;
    }

    /// Строки журналов боёв (`HandleLogsLine`): у сервера — билет боя, снимок спорного тика, ответы на файлы; у
    /// LAN-гостя — имя боя от хозяина. `true` — разобрана.
    fn logs_line(&mut self, t: &[&str]) -> bool {
        let at = |i: usize| t.get(i).copied().unwrap_or("");
        match (self.mode, t[0]) {
            (Mode::Server, "LOGS") => self.logs.ticket(at(1), at(2)),
            (Mode::Server, "LOGWANT") => self.logs.want(at(1), at(2)),
            (
                Mode::Server,
                "LOGGO" | "LOGOK" | "LOGNO" | "LOGLANOK" | "LOGLANNO" | "LOGLANLATER",
            ) => {
                for l in self.logs.reply(t, Instant::now()) {
                    self.up(l);
                }
            }
            (Mode::LanGuest, "LOGS") => self.logs.ticket_lan(at(1)),
            _ => return false,
        }
        true
    }

    /// После строки библиотеки: её строки — серверу или хозяину, вести — в строку состояния, кончившиеся загрузки — тем,
    /// кто их ждёт; пришёл список сервера (`listed`) — качать выбранные моды, которых нет (`ModsFetchPicked`), и
    /// заново сверить набор комнаты.
    fn lib_after(&mut self, listed: bool) {
        for l in std::mem::take(&mut self.modlib.out) {
            self.up(l);
        }
        if let Some(n) = self.modlib.notes.pop() {
            self.modlib.notes.clear();
            self.status = n;
            self.rev += 1;
        }
        let done = std::mem::take(&mut self.modlib.done);
        for d in done {
            self.lib_done(&d.name, d.ok, d.why);
        }
        self.lib_maps_after(listed);
        if listed {
            self.fetch_picked();
            if let Some(w) = self.room_mods_wire.clone() {
                self.mods_answered = None;
                self.mods_ask = None;
                self.mods_from_room(Some(w));
            }
            self.rev += 1;
        }
    }

    /// Карты библиотеки после её строки: миниатюры и файлы карт легли — экран заново; кончившиеся загрузки — `MAPOK` или
    /// `MAPFAIL` комнате, выбор хозяина — дальше; пришёл список — предложенная карта, которая его ждала.
    fn lib_maps_after(&mut self, listed: bool) {
        if self.modlib.thumbs_rev != self.thumbs_seen {
            self.thumbs_seen = self.modlib.thumbs_rev;
            self.rev += 1;
        }
        if std::mem::take(&mut self.modlib.map_landed) {
            // Карта мода сделала мод из одних карт модом боя: набор — заново (`ModsAnnounce`).
            self.adopt_map();
            self.mods_announce();
        }
        for d in std::mem::take(&mut self.modlib.map_done) {
            match d.purpose {
                Purpose::Offer(hash) => {
                    if !self
                        .lib_target
                        .as_ref()
                        .is_some_and(|(f, sha)| *f == d.map.name && *sha == hash)
                    {
                        continue;
                    }
                    if d.ok {
                        self.up(format!("MAPOK|{}|{hash}", d.map.name));
                        self.note(format!("Карта комнаты «{}» есть.", d.map.title));
                        self.adopt_map();
                        self.map_rx_done(&d.map.name, true, "");
                    } else {
                        self.lib_offer_refuse(&d.map.name, &d.why.unwrap_or_default());
                    }
                }
                Purpose::Pick => self.pick_map_done(&d.map, d.ok, d.why),
            }
        }
        if listed {
            if let Some((f, s, h)) = self.lib_offer_wait.take()
                && !self.lib_offer(&f, &s, &h, false)
            {
                // Не карта библиотеки (своя карта игрока, скажем): предложение как всегда.
                self.map_offer_plain(&f, &s, &h);
            }
            if self.map_absent && self.modlib.lib_map(&self.state.map_file).is_some() {
                self.map_absent = false;
            }
        }
    }

    /// `MAPOFFER` карты библиотеки (`CloudOffer`): её файл и арт сначала, потом `MAPOK`; `false` — не её. Список ещё в
    /// пути или старше карты комнаты (идёт `LIBREV`) — предложение ждёт `LIBEND`.
    fn lib_offer(&mut self, file: &str, size: &str, hash: &str, relist: bool) -> bool {
        // Файл генератора — всегда комнаты, не библиотеки.
        if self.mode != Mode::Server || !self.modlib.server || !maplib::lib_name(file) {
            return false;
        }
        self.lib_target = Some((file.into(), hash.into()));
        let known = self.modlib.lib_map(file).cloned();
        if let Some(e) = &known {
            self.modlib.replace_map_request(&e.path, hash);
        }
        if !self.modlib.listed || (relist && known.as_ref().is_some_and(|e| e.sha != hash)) {
            if self.modlib.listed {
                self.modlib.listed = false;
                self.up(modlib::LIST_LINE.into());
            }
            self.lib_offer_wait = Some((file.into(), size.into(), hash.into()));
            return true;
        }
        let Some(e) = known else {
            self.lib_target = None;
            return false;
        };
        if e.sha != hash {
            self.lib_offer_refuse(file, "карта комнаты - не та, что в списке сервера");
            return true;
        }
        self.modlib
            .map_ensure(&self.mods, &e, Purpose::Offer(hash.into()));
        self.lib_after(false);
        true
    }

    fn lib_offer_refuse(&mut self, file: &str, why: &str) {
        self.up(format!("MAPFAIL|{file}|{}", wire::sanitize(why)));
        self.note(format!("Не удалось взять карту комнаты: {why}"));
        self.map_rx_done(file, false, why);
    }

    /// Хозяин выбрал карту сообщества (`CloudPick`): мод карты экран уже включил; он и всё, что ему нужно, — из
    /// библиотеки (`ModsReadyFor`), потом карта библиотеки и арт её мода (`CloudEnsure`); итог — `pick_done`. `local` —
    /// карта мода на диске (её не качают).
    pub fn community_pick(
        &mut self,
        file: &str,
        local: Option<MapInfo>,
        mod_name: &str,
    ) -> Result<(), String> {
        let lib = match &local {
            Some(_) => None,
            None => Some(
                self.modlib
                    .lib_map(file)
                    .cloned()
                    .ok_or("Этой карты на сервере больше нет.")?,
            ),
        };
        let title = match (&lib, &local) {
            (Some(e), _) => e.title.clone(),
            (_, Some(m)) => m.title.clone(),
            _ => String::new(),
        };
        let mut p = CommunityPick {
            file: file.into(),
            title: title.clone(),
            lib,
            local,
            mod_name: mod_name.into(),
            mods_wait: vec![],
            why: None,
        };
        if !mod_name.is_empty() && self.mode == Mode::Server && self.modlib.listed {
            for n in self.mods.lacking(mod_name) {
                if self.mods.entry(&n).is_some_and(|e| e.lib) {
                    match self.modlib.fetch(&mut self.mods, &n, false, false) {
                        Ok(()) => p.mods_wait.push(n),
                        Err(e) => p.why = p.why.or(Some(e)),
                    }
                }
            }
        }
        self.pick_done = None;
        let wait = !p.mods_wait.is_empty();
        self.pick = Some(p);
        if wait {
            self.note(format!("Скачиваем моды карты «{title}»..."));
            self.lib_after(false);
        } else {
            self.pick_after_mods();
        }
        Ok(())
    }

    /// Выбор отменён (страница закрыта, выбрана другая карта): то, чего он ждал, ни к чему (`MapPickNew`).
    pub fn community_pick_cancel(&mut self) {
        self.pick = None;
    }

    /// Моды выбора пришли: мод карты и всё, что ему нужно, на месте — карта библиотеки (или готово); нет — почему.
    fn pick_after_mods(&mut self) {
        let Some(p) = self.pick.as_ref() else {
            return;
        };
        if let Some(problem) = self.map_mods_problem(&p.mod_name) {
            let why = p.why.as_ref().map_or(String::new(), |w| format!(": {w}"));
            let title = p.title.clone();
            self.pick = None;
            self.pick_done = Some(Err(format!("Карта «{title}» не выбрана: {problem}{why}.")));
            self.rev += 1;
            return;
        }
        let (lib, local) = (p.lib.clone(), p.local.clone());
        self.mods_announce();
        if let Some(e) = lib {
            self.note(format!("Скачиваем с сервера карту «{}»...", e.title));
            self.modlib.map_ensure(&self.mods, &e, Purpose::Pick);
            self.lib_after(false);
        } else if let Some(m) = local {
            self.pick = None;
            self.pick_done = Some(Ok(m));
            self.rev += 1;
        }
    }

    /// Карта выбора скачалась или нет; пришла после своего времени (выбрана другая) — мимо (`MapPickStale`).
    fn pick_map_done(&mut self, map: &LibMap, ok: bool, why: Option<String>) {
        if !self
            .pick
            .as_ref()
            .is_some_and(|p| p.file.eq_ignore_ascii_case(&map.name))
        {
            return;
        }
        self.pick = None;
        let r = if !ok {
            Err(format!("Карта не скачалась: {}", why.unwrap_or_default()))
        } else {
            let root = self.mods.root.clone();
            let (mi, _) = maplib::lib_map_info(&root, &self.mods, map);
            if mi.sides.len() < 2 {
                Err(format!(
                    "Карта «{}» скачалась, но сторон в ней не найдено.",
                    map.title
                ))
            } else {
                self.note(format!("Карта «{}» скачана.", map.title));
                Ok(mi)
            }
        };
        self.pick_done = Some(r);
        self.rev += 1;
    }

    /// Почему карта мода `name` не играет с модами сейчас, или `None` (`MapModsProblem`): мод и всё, что ему нужно, на
    /// диске и включены.
    pub fn map_mods_problem(&self, name: &str) -> Option<String> {
        maplib::mods_problem(&self.mods, name)
    }

    /// Мод карты комнаты: карты библиотеки — из её пути, карты мода на диске — его папка.
    fn room_map_mod(&self) -> Option<String> {
        let f = &self.state.map_file;
        self.modlib
            .lib_map(f)
            .and_then(LibMap::mod_name)
            .or_else(|| maplib::mod_of_local_map(&self.mods, f))
    }

    /// Карта комнаты играет только со своими модами (`StartModsOk`): без мода движок встал бы у каждого места на первом
    /// недостающем файле.
    fn start_mods_ok(&mut self) -> bool {
        let Some(why) = self.room_map_mod().and_then(|m| self.map_mods_problem(&m)) else {
            return true;
        };
        self.note(format!("Бой не начать: {why}."));
        false
    }

    /// Мод `name` пришёл или нет: те, кто его ждал, — дальше.
    fn lib_done(&mut self, name: &str, ok: bool, why: Option<String>) {
        if let Some(p) = self.pick.as_mut()
            && let Some(i) = p
                .mods_wait
                .iter()
                .position(|n| n.eq_ignore_ascii_case(name))
        {
            p.mods_wait.remove(i);
            if !ok && p.why.is_none() {
                p.why = Some(
                    why.clone()
                        .unwrap_or_else(|| format!("мод {name} не пришёл")),
                );
            }
            if p.mods_wait.is_empty() {
                self.pick_after_mods();
            }
        }
        let fail = |w: &mut Option<String>| {
            if !ok && w.is_none() {
                *w = Some(
                    why.clone()
                        .unwrap_or_else(|| format!("мод {name} не пришёл")),
                );
            }
        };
        if let Some(i) = self
            .page_fetch
            .iter()
            .position(|n| n.eq_ignore_ascii_case(name))
        {
            self.page_fetch.remove(i);
            self.status = if ok {
                format!(
                    "Мод «{}» скачан: его можно включить.",
                    self.mods.title(name)
                )
            } else {
                format!("Мод не скачался: {}", why.clone().unwrap_or_default())
            };
            self.rev += 1;
        }
        if let Some(f) = self.room_fetch.as_mut()
            && let Some(i) = f.2.iter().position(|n| n.eq_ignore_ascii_case(name))
        {
            f.2.remove(i);
            fail(&mut f.3);
        }
        if let Some(f) = self.picked_fetch.as_mut()
            && let Some(i) = f.0.iter().position(|n| n.eq_ignore_ascii_case(name))
        {
            f.0.remove(i);
            fail(&mut f.1);
        }
        self.fetch_settle();
    }

    /// Загрузки, которых больше не ждут ни одного мода: итог словами, набор комнаты — включить (`ModsEnsure`).
    fn fetch_settle(&mut self) {
        if self.room_fetch.as_ref().is_some_and(|f| f.2.is_empty()) {
            let (w, want, _, why) = self.room_fetch.take().unwrap_or_default();
            if self.room_mods_wire.as_deref() == Some(w.as_str()) {
                let other = want
                    .iter()
                    .find(|(n, p)| !p.is_empty() && self.mods.print(n) != *p)
                    .map(|(n, _)| n.clone());
                match (why, other) {
                    (Some(why), _) => {
                        self.status = format!("Моды комнаты не включить: {why}");
                        self.rev += 1;
                    }
                    (None, Some(n)) => {
                        let where_ = if self.mode == Mode::Server {
                            "на сервере"
                        } else {
                            "в списке сервера"
                        };
                        self.status = format!(
                            "Моды комнаты не включить: мод {n} {where_} другой версии, чем у хозяина комнаты"
                        );
                        self.rev += 1;
                    }
                    (None, None) => self.mods_room_on(&w, want),
                }
            }
        }
        if self.picked_fetch.as_ref().is_some_and(|f| f.0.is_empty()) {
            let (_, why) = self.picked_fetch.take().unwrap_or_default();
            self.status = match why {
                Some(why) => {
                    let off: Vec<String> = self
                        .mods
                        .picked
                        .iter()
                        .filter(|n| {
                            self.mods.entry(n).is_some_and(|e| e.local)
                                && !self.mods.lacking(n).is_empty()
                        })
                        .map(|n| format!("«{}»", self.mods.title(n)))
                        .collect();
                    let left = if off.is_empty() {
                        String::new()
                    } else {
                        format!(". Без него в бой не идут: {}", off.join(", "))
                    };
                    format!("Мод не скачался: {why}{left}")
                }
                None => "Моды из настроек скачаны.".into(),
            };
            self.rev += 1;
            self.mods_announce();
        }
    }

    /// Выбранные моды (с зависимостями), которых нет на диске, но есть в библиотеке: качать (`ModsFetchPicked`).
    fn fetch_picked(&mut self) {
        let mut all = vec![];
        for n in self.mods.picked.clone() {
            self.mods.with_deps(&n, &mut all);
        }
        let want: Vec<String> = all
            .into_iter()
            .filter(|n| self.mods.entry(n).is_some_and(|e| !e.local && e.lib))
            .collect();
        if want.is_empty() {
            self.mods_announce();
            return;
        }
        self.status = "Скачиваем моды из настроек...".into();
        let mut f = (vec![], None);
        for n in want {
            match self.modlib.fetch(&mut self.mods, &n, false, false) {
                Ok(()) => f.0.push(n),
                Err(e) => f.1 = f.1.or(Some(e)),
            }
        }
        self.picked_fetch = Some(f);
        let out = std::mem::take(&mut self.modlib.out);
        for l in out {
            self.up(l);
        }
        self.lib_after(false);
        self.fetch_settle();
    }

    /// «СКАЧАТЬ» на странице модов: мод целиком из библиотеки сервера (`ModDownload`).
    pub fn mod_download(&mut self, name: &str) -> Result<(), String> {
        if self.mode != Mode::Server || !self.modlib.server || !self.modlib.listed {
            return Err("Скачать мод можно, пока клиент подключён к серверу с библиотекой.".into());
        }
        self.modlib.fetch(&mut self.mods, name, false, false)?;
        if !self.page_fetch.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            self.page_fetch.push(super::modrules::local(name));
        }
        self.lib_after(false);
        Ok(())
    }

    /// Окно «МОДЫ КОМНАТЫ»: строки модов комнаты с тем, что у игрока, и сколько качать.
    pub fn mods_ask_rows(&self) -> Vec<(String, String)> {
        let Some(want) = self.mods_ask.as_deref().and_then(mods::parse_wire) else {
            return vec![];
        };
        want.iter()
            .map(|(n, p)| {
                let here = self.mods.entry(n).is_some_and(|e| e.local) && self.mods.print(n) == *p;
                let lib = self.mods.entry(n).filter(|e| e.lib);
                let kept = (self.mode == Mode::LanGuest)
                    .then(|| modlib::list_kept(&self.mods.root, n))
                    .flatten();
                let say = if here {
                    "есть у вас".to_string()
                } else if self.mode == Mode::LanGuest {
                    match &kept {
                        Some(k) if self.state.lm => {
                            format!("взять у хозяина {}", mods::size_words(k.bytes))
                        }
                        Some(_) => "хозяин моды не раздаёт: поставьте сами".to_string(),
                        None => "нет ни у вас, ни в списке сервера".to_string(),
                    }
                } else if let Some(e) = lib {
                    format!("скачать {}", mods::size_words(e.lib_bytes))
                } else if self.mods.entry(n).is_some_and(|e| e.local) {
                    "у вас другая версия".to_string()
                } else {
                    "нет ни у вас, ни на сервере".to_string()
                };
                let title = match &kept {
                    Some(k) if self.mods.entry(n).is_none_or(|e| !e.local) => k.title.clone(),
                    _ => self.mods.title(n),
                };
                (title, say)
            })
            .collect()
    }

    /// «ВКЛЮЧИТЬ» в окне «МОДЫ КОМНАТЫ»: набор комнаты — на эту комнату, настройки игрока не меняются. Чего нет на
    /// диске с отпечатком комнаты, качается: с сервера или, у LAN-гостя, от хозяина по списку сервера (`ModsEnsure`);
    /// включается, когда всё пришло.
    pub fn mods_take(&mut self) -> Result<(), String> {
        let Some(w) = self.mods_ask.take() else {
            return Ok(());
        };
        self.mods_answered = Some(w.clone());
        let want = mods::parse_wire(&w).ok_or("Комната назвала моды не по правилам.")?;
        let missing: Vec<String> = want
            .iter()
            .filter(|(n, p)| {
                !(self.mods.entry(n).is_some_and(|e| e.local) && self.mods.print(n) == *p)
            })
            .map(|(n, _)| n.clone())
            .collect();
        if missing.is_empty() {
            self.mods_room_on(&w, want);
            return Ok(());
        }
        let lan = self.mode == Mode::LanGuest;
        let mut going = vec![];
        let mut why = None;
        for n in &missing {
            match self.modlib.fetch(&mut self.mods, n, lan, self.state.lm) {
                Ok(()) => going.push(n.clone()),
                Err(e) => why = why.or(Some(e)),
            }
        }
        self.status = if lan {
            "Берём моды комнаты у хозяина...".into()
        } else {
            "Скачиваем моды комнаты...".into()
        };
        self.room_fetch = Some((w, want, going, why));
        self.lib_after(false);
        self.fetch_settle();
        match &self.room_fetch {
            None if self.mods_waiting => Err(self.status.clone()),
            _ => Ok(()),
        }
    }

    /// Набор комнаты `want` (строкой `w`) включён на эту комнату.
    fn mods_room_on(&mut self, w: &str, want: Vec<(String, String)>) {
        self.mods.room = Some(want);
        self.mods_waiting = self.mods.wire(&self.mods.battle()) != w;
        self.mods_announce();
        self.status = if self.mods_waiting {
            "Моды комнаты включены не те - сообщите хозяину.".into()
        } else {
            "Моды комнаты включены на этот бой. Нажмите «ГОТОВ».".into()
        };
        self.resume_launch();
        self.rev += 1;
    }

    /// «ВЫЙТИ ИЗ КОМНАТЫ» в окне: набор отвечен «нет» (выход делает экран).
    pub fn mods_refuse(&mut self) {
        if let Some(w) = self.mods_ask.take() {
            self.mods_answered = Some(w);
        }
    }

    /// Окно «МОДЫ КОМНАТЫ» ещё раз (игрок ответил, но набор не включился): пока набор комнаты не свой.
    pub fn mods_ask_again(&mut self) {
        if self.mods_waiting
            && let Some(w) = self.room_mods_wire.clone()
        {
            self.mods_ask = Some(w);
            self.rev += 1;
        }
    }

    /// Набор боя комнаты, как его знает игрок: гостя — из `STATE`, хозяина — свой (`RoomModsShown`).
    pub fn room_mods_shown(&self) -> Vec<String> {
        if !self.boss()
            && let Some(want) = self.room_mods_wire.as_deref().and_then(mods::parse_wire)
        {
            return want.into_iter().map(|(n, _)| n).collect();
        }
        self.mods.battle()
    }

    pub fn set_mod_picks(&mut self, picks: Vec<String>) {
        let before = self.mods.wire(&self.mods.battle());
        self.mods.picked = self.mods.ordered(&picks);
        if self.boss() {
            self.mods.room = None;
            self.mods_waiting = false;
        }
        let now = self.mods.battle();
        if self.mode == Mode::LanHost && !self.started && self.mods.wire(&now) != before {
            for s in self.state.slots.iter_mut().filter(|s| s.kind == 'P') {
                s.ready = false;
            }
            let titles: Vec<String> = now.iter().map(|n| self.mods.title(n)).collect();
            self.announce(&if titles.is_empty() {
                "Моды боя выключены".to_string()
            } else {
                format!("Моды боя: {}", titles.join(", "))
            });
            self.broadcast_state();
        }
        // Гость сервера с принятым набором комнаты свой выбор хранит, но играет набором комнаты.
        if let Some(w) = self.room_mods_wire.clone() {
            self.mods_from_room(Some(w));
        }
        self.mods_announce();
    }

    /// Цвет сторон выбирает хозяин LAN и хозяин комнаты сервера, до боя (`PickSideColor`).
    pub fn can_pick_colors(&self) -> bool {
        !self.started && (self.mode == Mode::LanHost || (self.mode == Mode::Server && self.owner))
    }

    /// Цвет `c` стороне `side`: хозяин LAN ставит сам и рассылает `STATE`, хозяин комнаты просит сервер
    /// (`OPT|colors|side|c`). Сервер без `colors=` цвета не знает — отказ словами.
    pub fn pick_side_color(&mut self, side: i32, c: i32) -> Result<(), String> {
        if !self.can_pick_colors() || !wire::color_valid(c) {
            return Err("Цвет сторон выбирает хозяин до боя.".into());
        }
        match self.mode {
            Mode::LanHost => {
                if let Ok(i) = usize::try_from(side) {
                    wire::set_side_color(&mut self.state.colors, i, c);
                    self.broadcast_state();
                }
            }
            _ if !self.state.colors_known => {
                return Err(
                    "Этот сервер не умеет цвета сторон (старая версия сервера): цвета здесь — как у сторон игры."
                        .into(),
                );
            }
            _ => self.up(format!("OPT|colors|{side}|{c}")),
        }
        Ok(())
    }

    /// Команда стороны места `idx` (0 — без команды).
    pub fn team(&mut self, idx: usize, team: i32) {
        let team = team.clamp(0, 4);
        match self.mode {
            Mode::LanHost => {
                if let Some(side) = self.state.slots.get(idx).map(|s| s.side) {
                    self.set_side_team(side, team);
                    self.broadcast_state();
                }
            }
            _ if Some(idx) == self.my_slot => self.up(format!("TEAM|{team}")),
            Mode::Server if self.owner => self.up(format!("TEAM|{team}|{idx}")),
            _ => {}
        }
    }

    /// Кнопка ИИ хозяина: открыто → ИИ → закрыто → открыто (старый сервер — только ИИ).
    pub fn ai(&mut self, idx: usize) {
        let Some(s) = self.state.slots.get(idx).cloned() else {
            return;
        };
        match self.mode {
            Mode::LanHost => {
                if matches!(s.kind, 'O' | 'A' | 'C') {
                    let to = match s.kind {
                        'O' => 'A',
                        'A' => 'C',
                        _ => 'O',
                    };
                    self.state.slots[idx].kind = to;
                    self.broadcast_state();
                }
            }
            Mode::Server if self.owner => {
                let cmd = if s.kind == 'O' || !self.state.cl {
                    "AI"
                } else {
                    "CLOSE"
                };
                self.up(format!("{cmd}|{idx}"));
            }
            _ => {}
        }
    }

    /// Выгнать игрока места `idx`.
    pub fn kick(&mut self, idx: usize) {
        match self.mode {
            Mode::Server if self.owner => self.up(format!("KICK|{idx}")),
            Mode::LanHost => {
                let id = self.host_state.as_ref().and_then(|h| {
                    h.guests
                        .iter()
                        .find(|(_, g)| g.slot == Some(idx))
                        .map(|(i, _)| *i)
                });
                if let Some(id) = id {
                    self.out.push(Out::To(id, "KICK|".into()));
                    self.out.push(Out::Drop(id));
                }
            }
            _ => {}
        }
    }

    /// Мест у стороны `side` (1…4).
    pub fn seats(&mut self, side: i32, want: usize) {
        let want = want.clamp(1, wire::SEATS_PER_SIDE);
        match self.mode {
            Mode::Server if self.owner => self.up(format!("SEATS|{side}|{want}")),
            Mode::LanHost if !self.started => {
                let mine: Vec<&Slot> = self.state.slots.iter().filter(|s| s.side == side).collect();
                let (have, last) = (mine.len(), mine.last().map(|s| (s.human(), s.team)));
                let Some((human, team)) = last else {
                    return;
                };
                if want == have || (want < have && human) {
                    return;
                }
                if let Some(h) = self.host_state.as_mut() {
                    h.seats.insert(side, want);
                }
                self.rebuild_slots();
                self.set_side_team(side, team);
                self.broadcast_state();
            }
            _ => {}
        }
    }

    /// Сменить карту комнаты.
    pub fn set_map(&mut self, map: &MapInfo) {
        match self.mode {
            Mode::Server if self.owner => {
                let sides = map
                    .sides
                    .iter()
                    .map(|s| s.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                self.up(format!(
                    "MAP|{}|{}|{sides}",
                    map.file,
                    wire::sanitize(&map.title)
                ));
            }
            Mode::LanHost if !self.started => {
                let mut changed = false;
                if let Some(h) = self.host_state.as_mut() {
                    changed = h.map.file != map.file;
                    // Карта, выбранная рукой, кончает случайную.
                    if changed && h.gen_map {
                        h.gen_map = false;
                        h.hand = None;
                        h.gen_prev = None;
                    }
                    h.map = map.clone();
                    h.seats.clear();
                }
                self.state.seed = self.next_seed();
                self.rebuild_slots();
                if changed {
                    self.hand_out(map);
                }
                self.announce(&format!("Карта: {}", map.title));
                self.broadcast_state();
            }
            _ => {}
        }
    }

    /// Правила матча хозяина (`RulesDialog`): сервер — `OPT|rules|…` и `OPT|nomanual|…`, что изменилось; хозяин LAN —
    /// сам: готовность гостей снимается (новые правила — другой бой), весть в чат, `STATE` всем.
    pub fn set_rules(&mut self, rules: &Rules, no_manual: bool) {
        if self.started || !self.boss() {
            return;
        }
        let (w, was) = (rules.wire(), self.state.rules().wire());
        match self.mode {
            Mode::Server => {
                if no_manual != self.state.no_manual {
                    self.up(format!("OPT|nomanual|{}", u8::from(no_manual)));
                }
                if w != was {
                    self.up(format!("OPT|rules|{w}"));
                }
            }
            Mode::LanHost => {
                let mut changed = false;
                if no_manual != self.state.no_manual {
                    self.state.no_manual = no_manual;
                    self.announce(if no_manual {
                        "Ручное управление роботами запрещено"
                    } else {
                        "Ручное управление роботами разрешено"
                    });
                    changed = true;
                }
                if w != was {
                    self.state.rules = w;
                    for s in self.state.slots.iter_mut().filter(|s| s.kind == 'P') {
                        s.ready = false;
                    }
                    self.announce(&format!("Правила матча изменены: {}", rules.say()));
                    changed = true;
                }
                if changed {
                    self.broadcast_state();
                }
            }
            Mode::LanGuest => {}
        }
    }

    /// Правила хозяина LAN до первого гостя — без вестей.
    pub fn host_rules(&mut self, rules: &Rules, no_manual: bool) {
        if self.mode == Mode::LanHost {
            self.state.rules = rules.wire();
            self.state.no_manual = no_manual;
        }
    }

    /// Пароль комнаты сервера (`PASS|слово`, пусто — снять): только хозяин и не во время боя.
    pub fn set_pass(&mut self, word: &str) {
        if self.mode == Mode::Server && self.owner && !self.started {
            self.up(format!("PASS|{}", wire::sanitize(word)));
        }
    }

    /// «НАЧАТЬ»: сервер — `GO|`, хозяин LAN — старт сам.
    pub fn go(&mut self) {
        match self.mode {
            Mode::Server if self.owner => {
                if self.start_mods_ok() {
                    self.up("GO|".into());
                }
            }
            Mode::LanHost => self.host_start(),
            _ => {}
        }
    }

    /// Строка чата.
    pub fn say(&mut self, text: &str) {
        let txt: String = wire::sanitize(text.trim())
            .chars()
            .take(wire::CHAT_MAX)
            .collect();
        if txt.is_empty() {
            return;
        }
        if self.mode == Mode::LanHost {
            let me = self.my_name.clone();
            self.add_chat(&me, &txt);
            self.broadcast(&format!("SAY|{me}|{txt}"));
        } else {
            self.up(format!("SAY|{txt}"));
        }
    }

    /// Встать с места и смотреть или сесть обратно (сервер, `SPECTATE|1/0`).
    pub fn spectate(&mut self, on: bool) {
        if self.mode == Mode::Server && self.in_room && !self.started {
            self.choose_watch = on;
            self.up(format!("SPECTATE|{}", u8::from(on)));
        }
    }

    /// Вернуться в бой или смотреть снова (`REJOIN|`).
    pub fn rejoin(&mut self) {
        if self.mode == Mode::Server && self.started {
            self.choose_watch = self.spectator || !self.absent_mine;
            self.rejoining = self.absent_mine;
            self.up("REJOIN|".into());
        }
    }

    /// Хозяин не ждёт выпавших (`SKIPWAIT|`).
    pub fn skip_wait(&mut self) {
        if self.mode == Mode::Server && self.owner {
            self.absent_others.clear();
            self.up("SKIPWAIT|".into());
        }
    }

    /// Предложенный бой зрителю — запустить.
    pub fn watch(&mut self) {
        if let Some(l) = self.watch_offer.take() {
            self.choose_watch = true;
            self.request_launch(l);
        }
    }

    // ------------------------------------------------------------------ LAN-хозяин

    fn broadcast(&mut self, line: &str) {
        let ids: Vec<u32> = self
            .host_state
            .as_ref()
            .map(|h| {
                h.guests
                    .iter()
                    .filter(|(_, g)| g.joined)
                    .map(|(i, _)| *i)
                    .collect()
            })
            .unwrap_or_default();
        for id in ids {
            self.out.push(Out::To(id, line.to_string()));
        }
    }

    fn announce(&mut self, text: &str) {
        self.add_chat("*", text);
        self.broadcast(&format!("SAY|*|{}", wire::sanitize(text)));
    }

    fn state_line(&self) -> String {
        let (file, title) = self
            .host_state
            .as_ref()
            .map(|h| (h.map.file.clone(), h.map.title.clone()))
            .unwrap_or_default();
        let h = self.host_state.as_ref();
        let battle = self.mods.battle();
        let (mods, mods_fp) = (self.mods.wire(&battle), self.mods.fp(&battle));
        wire::host_state_line(
            &file,
            &title,
            self.state.seed,
            self.state.port,
            &self.state.slots,
            &wire::HostOpts {
                nm: self.state.no_manual,
                gen_map: h.is_some_and(|h| h.gen_map),
                gen_busy: h.is_some_and(|h| h.gen_busy),
                gen_ok: mapgen::generator(&self.kit_root).is_some(),
                gen_set: h.map(|h| h.gen_set.clone()).unwrap_or_default(),
                colors: Some(&self.state.colors),
                rules: &self.state.rules,
                cm_up: h.is_some_and(|h| h.hand.as_ref().is_some_and(|x| x.cm)),
                mods: &mods,
                mods_fp: &mods_fp,
            },
        )
    }

    fn broadcast_state(&mut self) {
        let l = self.state_line();
        self.broadcast(&l);
        if let Some(h) = &self.host_state {
            self.state.map_file = h.map.file.clone();
            self.state.map_title = h.map.title.clone();
        }
        self.my_slot = self.state.slots.iter().position(|s| s.kind == 'H');
        self.rev += 1;
    }

    /// Места по сторонам карты (`RebuildSlotsForMap`): кто где сидел — на тех же местах стороны; хозяин — на первом
    /// свободном, если его место ушло; гостей без места — на свободные.
    fn rebuild_slots(&mut self) {
        let Some(h) = self.host_state.as_ref() else {
            return;
        };
        let mut old: BTreeMap<i32, Vec<Slot>> = BTreeMap::new();
        for s in &self.state.slots {
            old.entry(s.side).or_default().push(s.clone());
        }
        let mut slots = Vec::new();
        for &side in &h.map.sides {
            let n = h.seats.get(&side).copied().unwrap_or(1).max(1);
            let was = old.get(&side);
            for k in 0..n {
                slots.push(
                    was.and_then(|w| w.get(k).cloned())
                        .unwrap_or_else(|| Slot::open(side)),
                );
            }
        }
        self.state.slots = slots;
        if !self.state.slots.iter().any(|s| s.kind == 'H')
            && let Some(i) = self.state.slots.iter().position(|s| s.kind == 'O')
        {
            self.seat_host(i);
        }
        let names: Vec<(u32, String)> = self
            .host_state
            .as_ref()
            .map(|h| {
                h.guests
                    .iter()
                    .filter(|(_, g)| g.joined)
                    .map(|(i, g)| (*i, g.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for (id, name) in names {
            let at = self
                .state
                .slots
                .iter()
                .position(|s| s.kind == 'P' && s.name == name)
                .or_else(|| self.state.slots.iter().position(|s| s.kind == 'O'));
            if let Some(i) = at {
                self.seat_guest(id, i);
            } else if let Some(g) = self.host_state.as_mut().and_then(|h| h.guests.get_mut(&id)) {
                g.slot = None;
            }
        }
        if let Some(h) = &self.host_state {
            self.state.map_file = h.map.file.clone();
            self.state.map_title = h.map.title.clone();
        }
        self.my_slot = self.state.slots.iter().position(|s| s.kind == 'H');
    }

    fn seat_host(&mut self, idx: usize) {
        for s in self.state.slots.iter_mut().filter(|s| s.kind == 'H') {
            *s = Slot {
                kind: 'O',
                ..Slot::open(s.side)
            }
            .with_team(s.team);
        }
        let s = &mut self.state.slots[idx];
        s.kind = 'H';
        s.name = self.my_name.clone();
        s.ready = true;
        self.my_slot = Some(idx);
    }

    fn seat_guest(&mut self, id: u32, idx: usize) {
        let Some(g) = self
            .host_state
            .as_ref()
            .and_then(|h| h.guests.get(&id))
            .cloned()
        else {
            return;
        };
        if let Some(o) = g.slot.filter(|&o| o != idx)
            && let Some(s) = self.state.slots.get_mut(o)
            && s.kind == 'P'
            && s.name == g.name
        {
            let team = s.team;
            *s = Slot::open(s.side).with_team(team);
        }
        let s = &mut self.state.slots[idx];
        let keep = s.kind == 'P' && s.name == g.name && s.ready;
        s.kind = 'P';
        s.name = g.name.clone();
        s.ready = keep;
        if let Some(g) = self.host_state.as_mut().and_then(|h| h.guests.get_mut(&id)) {
            g.slot = Some(idx);
        }
    }

    fn set_side_team(&mut self, side: i32, team: i32) {
        for s in self.state.slots.iter_mut().filter(|s| s.side == side) {
            s.team = team;
        }
    }

    fn name_taken(&self, n: &str) -> bool {
        n == self.my_name
            || self
                .host_state
                .as_ref()
                .is_some_and(|h| h.guests.values().any(|g| g.joined && g.name == n))
    }

    /// Строка гостя LAN (`HostClientLine`).
    fn guest_line(&mut self, id: u32, line: &str) {
        let t = wire::fields(line);
        let at = |i: usize| t.get(i).copied().unwrap_or("");
        let joined = self
            .host_state
            .as_ref()
            .and_then(|h| h.guests.get(&id))
            .is_some_and(|g| g.joined);
        if !joined && t[0] != "JOIN" {
            if t[0] == "LEAVE" {
                self.out.push(Out::Drop(id));
            }
            return;
        }
        match t[0] {
            "JOIN" if t.len() >= 2 => {
                if at(2) != wire::LOBBY_VER {
                    self.out
                        .push(Out::To(id, format!("BADVER|{}", wire::LOBBY_VER)));
                    self.out.push(Out::Drop(id));
                    return;
                }
                let (build, exe) = (at(3), at(4));
                let theirs = if !exe.is_empty() { exe } else { build };
                if !theirs.is_empty() && !self.stamp.is_empty() && theirs != self.stamp {
                    let l = format!("NEEDBUILD|0|{}|{theirs}", self.stamp);
                    self.out.push(Out::To(id, l));
                    self.out.push(Out::Drop(id));
                    return;
                }
                let mut name = wire::sanitize(at(1));
                if name.is_empty() {
                    name = "Игрок".into();
                }
                if self.started {
                    self.out.push(Out::To(id, "FULL|".into()));
                    self.out.push(Out::Drop(id));
                    return;
                }
                if self.name_taken(&name) {
                    let l = format!(
                        "SAY|*|Имя «{name}» в этом лобби уже занято — возьмите другое и войдите снова"
                    );
                    self.out.push(Out::To(id, l));
                    self.out.push(Out::Drop(id));
                    return;
                }
                let free = self
                    .state
                    .slots
                    .iter()
                    .position(|s| s.kind == 'O')
                    .or_else(|| self.state.slots.iter().position(|s| s.kind == 'A'));
                let Some(free) = free else {
                    self.out.push(Out::To(id, "FULL|".into()));
                    self.out.push(Out::Drop(id));
                    return;
                };
                if let Some(h) = self.host_state.as_mut() {
                    h.guests.insert(
                        id,
                        Guest {
                            name: name.clone(),
                            slot: None,
                            joined: true,
                            ..Guest::default()
                        },
                    );
                }
                self.seat_guest(id, free);
                let from = self.chat.len().saturating_sub(12);
                let back: Vec<String> = self.chat[from..]
                    .iter()
                    .map(|(w, x)| format!("SAY|{w}|{x}"))
                    .collect();
                for l in back {
                    self.out.push(Out::To(id, l));
                }
                self.announce(&format!("{name} вошёл в лобби"));
                self.broadcast_state();
                // Вошедшему — известные портреты: свой и гостей (`SendKnownAvatars`).
                let mut lines = Vec::new();
                if !self.my_avatar.is_empty() {
                    lines.push(format!("AV|{}|{}", self.my_name, self.my_avatar));
                }
                if let Some(h) = self.host_state.as_ref() {
                    for (gid, g) in &h.guests {
                        if *gid != id && g.joined && !g.avatar.is_empty() {
                            lines.push(format!("AV|{}|{}", g.name, g.avatar));
                        }
                    }
                }
                for l in lines {
                    self.out.push(Out::To(id, l));
                }
                // Случайная или своя карта готова: предложить сразу.
                self.offer_map(id);
            }
            // Файл мода боя хозяина гостю по списку сервера (`LanModFileAsk`).
            "LIBGET" if t.len() >= 2 => {
                let lines = match modlib::host_file(&self.mods, at(1)) {
                    Ok(d) => modlib::file_lines(at(1), &d),
                    Err(why) => vec![format!("LIBNO|{}|{}", at(1), wire::sanitize(&why))],
                };
                self.out.push(Out::Lib(id, lines));
            }
            "MAPNEED" if t.len() >= 2 => {
                if let Some(hand) = self.host_state.as_ref().and_then(|h| h.hand.as_ref()) {
                    let mut files = Vec::new();
                    if hand.file == at(1) {
                        files.push((hand.file.clone(), hand.bytes.clone()));
                    }
                    for (n, b, _) in &hand.sets {
                        if n == at(1) {
                            files.push((n.clone(), b.clone()));
                        }
                    }
                    for (n, b) in files {
                        self.out.push(Out::File(id, n, b));
                    }
                }
            }
            "MAPOK" if t.len() >= 3 => {
                let (f, hash) = (at(1).to_string(), at(2).to_string());
                if let Some(h) = self.host_state.as_mut()
                    && let Some(hand) = h.hand.as_ref()
                {
                    let main = hand.file == f && hand.hash == hash;
                    let set = hand.sets.iter().any(|(n, _, x)| *n == f && *x == hash);
                    if let Some(g) = h.guests.get_mut(&id) {
                        if main {
                            g.map_ok = f.clone();
                        }
                        if set {
                            g.sets_ok.insert(f);
                        }
                    }
                }
            }
            "MAPFAIL" if t.len() >= 3 => {
                if let Some(g) = self.host_state.as_mut().and_then(|h| h.guests.get_mut(&id)) {
                    // Предложить снова.
                    g.map_offered.clear();
                    g.sets_offered.remove(at(1));
                }
            }
            "SIT" => {
                if let Ok(i) = at(1).parse::<usize>()
                    && self
                        .state
                        .slots
                        .get(i)
                        .is_some_and(|s| matches!(s.kind, 'O' | 'A'))
                    && !self.started
                {
                    self.seat_guest(id, i);
                }
                self.broadcast_state();
            }
            "TEAM" => {
                let slot = self
                    .host_state
                    .as_ref()
                    .and_then(|h| h.guests.get(&id))
                    .and_then(|g| g.slot);
                if let (Some(i), Ok(team)) = (slot, at(1).parse::<i32>())
                    && (0..=4).contains(&team)
                    && let Some(side) = self.state.slots.get(i).map(|s| s.side)
                {
                    self.set_side_team(side, team);
                }
                self.broadcast_state();
            }
            "READY" => {
                let slot = self
                    .host_state
                    .as_ref()
                    .and_then(|h| h.guests.get(&id))
                    .and_then(|g| g.slot);
                if let Some(s) = slot.and_then(|i| self.state.slots.get_mut(i)) {
                    s.ready = at(1) == "1";
                }
                self.broadcast_state();
            }
            // Портрет гостя: хозяину и всем (`AV`), как сервер в комнате; негодный — никому.
            "AVATAR" if t.len() >= 2 => {
                let b64 = at(1).to_string();
                if crate::profile::avatar_from_b64(&b64).is_none() {
                    return;
                }
                let Some(name) = self
                    .host_state
                    .as_mut()
                    .and_then(|h| h.guests.get_mut(&id))
                    .map(|g| {
                        g.avatar.clone_from(&b64);
                        g.name.clone()
                    })
                else {
                    return;
                };
                self.take_avatar(&name, &b64);
                self.broadcast(&format!("AV|{name}|{b64}"));
            }
            "SAY" if t.len() >= 2 => {
                let who = self
                    .host_state
                    .as_ref()
                    .and_then(|h| h.guests.get(&id))
                    .map(|g| g.name.clone())
                    .unwrap_or_default();
                let txt = wire::sanitize(at(1));
                self.add_chat(&who, &txt);
                self.broadcast(&format!("SAY|{who}|{txt}"));
            }
            "NAME" if t.len() >= 2 => {
                let want = wire::sanitize(at(1)).trim().to_string();
                let Some(g) = self
                    .host_state
                    .as_ref()
                    .and_then(|h| h.guests.get(&id))
                    .cloned()
                else {
                    return;
                };
                let mut now = g.name.clone();
                if !(want.is_empty() || want == g.name) {
                    if self.started {
                        self.out
                            .push(Out::To(id, "SAY|*|Имя не сменить, пока идёт бой".into()));
                    } else if self.name_taken(&want) {
                        self.out.push(Out::To(
                            id,
                            format!("SAY|*|Имя «{want}» в этом лобби уже занято"),
                        ));
                    } else {
                        now = want;
                        if let Some(s) = g.slot.and_then(|i| self.state.slots.get_mut(i))
                            && s.kind == 'P'
                        {
                            s.name = now.clone();
                        }
                        if let Some(x) =
                            self.host_state.as_mut().and_then(|h| h.guests.get_mut(&id))
                        {
                            x.name = now.clone();
                        }
                    }
                }
                self.out.push(Out::To(id, format!("RENAMED|{now}")));
                if now != g.name {
                    self.announce(&format!("{} теперь зовётся {now}", g.name));
                    self.broadcast_state();
                    // Портрет — за именем.
                    if !g.avatar.is_empty() {
                        self.avatars.remove(&g.name);
                        self.take_avatar(&now, &g.avatar);
                        self.broadcast(&format!("AV|{now}|{}", g.avatar));
                    }
                }
            }
            "LEAVE" => self.out.push(Out::Drop(id)),
            _ => {}
        }
    }

    fn guest_gone(&mut self, id: u32) {
        let Some(g) = self.host_state.as_mut().and_then(|h| h.guests.remove(&id)) else {
            return;
        };
        if !g.joined {
            return;
        }
        if let Some(s) = g.slot.and_then(|i| self.state.slots.get_mut(i))
            && s.kind == 'P'
            && s.name == g.name
        {
            let team = s.team;
            *s = Slot::open(s.side).with_team(team);
        }
        if !self.started {
            self.announce(&format!("{} покинул лобби", g.name));
            self.broadcast_state();
        }
    }

    /// Старт LAN-хозяина (`HostStart`): команды сторон, несколько людей за сторону — `-shared`; гостям — `START|сторона`.
    fn host_start(&mut self) {
        if self.started || !self.start_mods_ok() {
            return;
        }
        if !wire::enemies_exist(&self.state.slots) {
            self.note("Все стороны в одной команде — воевать не с кем");
            return;
        }
        // Случайная или своя карта: не начинать, пока она генерируется или пока её нет у каждого сидящего гостя
        // (бой встал бы на штампе карты).
        if let Some(h) = self.host_state.as_ref()
            && (h.gen_map
                || mapfile::custom_map_name(&h.map.file)
                || mapfile::gen_map_name(&h.map.file))
        {
            if h.gen_map && h.gen_busy {
                self.note("Случайная карта ещё генерируется, подождите.");
                return;
            }
            let Some(hand) = h
                .hand
                .as_ref()
                .filter(|x| x.file == h.map.file && x.cm == mapfile::custom_map_name(&h.map.file))
            else {
                self.note("Бой не начать: выбранная карта не подготовлена для раздачи.");
                return;
            };
            let missing: Vec<(u32, String)> = h
                .guests
                .iter()
                .filter(|(_, g)| {
                    g.joined
                        && g.slot.is_some()
                        && (g.map_ok != hand.file
                            || hand.sets.iter().any(|(s, _, _)| !g.sets_ok.contains(s)))
                })
                .map(|(i, g)| (*i, g.name.clone()))
                .collect();
            if !missing.is_empty() {
                for (id, _) in &missing {
                    self.offer_map(*id);
                }
                let names: Vec<String> = missing.into_iter().map(|m| m.1).collect();
                self.note(format!("Ждём, пока карту получат: {}", names.join(", ")));
                return;
            }
        }
        let not_ready: Vec<String> = self
            .state
            .slots
            .iter()
            .filter(|s| s.kind == 'P' && !s.ready)
            .map(|s| s.name.clone())
            .collect();
        if !not_ready.is_empty() {
            self.note(format!("Ещё не готовы: {}", not_ready.join(", ")));
            return;
        }
        let mut teams = [0i32; wire::MAX_SIDES + 1];
        let mut on_side = [0usize; wire::MAX_SIDES + 1];
        let mut humans = 1;
        let mut shared = false;
        for s in &self.state.slots {
            if s.kind == 'P' {
                humans += 1;
            }
            let Ok(i) = usize::try_from(s.side) else {
                continue;
            };
            if !(1..=wire::MAX_SIDES).contains(&i) {
                continue;
            }
            teams[i] = s.team;
            if s.human() {
                on_side[i] += 1;
                shared |= on_side[i] > 1;
            }
        }
        let starts: Vec<(u32, i32)> = self
            .host_state
            .as_ref()
            .map(|h| {
                h.guests
                    .iter()
                    .filter_map(|(id, g)| {
                        let side = self.state.slots.get(g.slot?)?.side;
                        Some((*id, side))
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.started = true;
        self.announce("Матч начинается!");
        // Имя боя для журналов, перед `START`: каждое место отправит их серверу потом (старый гость строку пропустит).
        if let Some(l) = self.logs.lan_start() {
            for (id, _) in &starts {
                self.out.push(Out::To(*id, l.clone()));
            }
        }
        for (id, side) in starts {
            self.out.push(Out::To(id, format!("START|{side}")));
        }
        let side = self
            .my_slot
            .and_then(|i| self.state.slots.get(i))
            .map_or(1, |s| s.side);
        self.my_side = side;
        let map = self
            .host_state
            .as_ref()
            .map(|h| h.map.clone())
            .unwrap_or_else(super::kit::fallback_map);
        let rec = super::engine::record_path(&map.file, side, false);
        let outdir = super::engine::out_dir().unwrap_or_default();
        let args = wire::HostArgs {
            port: self.state.port,
            players: humans,
            side,
            teams,
            map: &map.file,
            seed: self.state.seed,
            no_manual: self.state.no_manual,
            shared,
            record: &rec.to_string_lossy(),
            outdir: &outdir.to_string_lossy(),
            planet: &map.title,
            name: &self.my_name,
            rules: &self.state.rules,
            fog: self.state.fog(),
        }
        .args();
        let mut args = args;
        args.extend(self.mods.engine_args(false));
        self.launch = Some(Launch {
            generation: self.launch_generation,
            args,
            spectate: false,
            side_one_humans: None,
        });
        self.note(format!(
            "Матч запущен ({humans} игрок(а) + ИИ). После боя можно сыграть «ЕЩЁ РАЗ»."
        ));
    }

    /// «ЕЩЁ РАЗ» хозяина LAN (`RematchReset`): тот же состав, новый сид, готовность гостей снята.
    pub fn rematch(&mut self) {
        if self.mode != Mode::LanHost || !self.started {
            return;
        }
        self.started = false;
        self.reset_launch();
        self.state.seed = self.next_seed();
        for s in self.state.slots.iter_mut().filter(|s| s.kind == 'P') {
            s.ready = false;
        }
        self.announce("Ре-матч! Та же карта, новый сид — жмите «ГОТОВ».");
        self.broadcast("REMATCH|");
        self.broadcast_state();
        // Случайная карта: новая на каждый матч, если её не оставили.
        if self.host_state.as_ref().is_some_and(|h| h.gen_map) && !self.gen_keeps() {
            self.start_local_gen();
        }
        self.note("Ре-матч предложен. Ждём готовности игроков...");
    }

    // ------------------------------------------------------------------ файлы карт: приём

    /// Папка карт комплекта (без комплекта — некуда класть).
    fn map_dir(&self) -> Option<std::path::PathBuf> {
        (!self.kit_root.as_os_str().is_empty()).then(|| self.kit_root.join("Matrix").join("Map"))
    }

    /// Строки файлов карт (`HandleMapLine`, `HandleUploadLine`); `true` — разобрана.
    fn map_line(&mut self, t: &[&str]) -> bool {
        let at = |i: usize| t.get(i).copied().unwrap_or("");
        match t[0] {
            "MAPOFFER" if t.len() >= 4 => self.map_offer(at(1), at(2), at(3)),
            // GENPROG|<pct>|<stage>|<attempt>|<try>: где генератор комнаты.
            "GENPROG" if t.len() >= 3 => {
                self.gen_prog = mapgen::Progress {
                    pct: at(1).parse().unwrap_or(0),
                    stage: at(2).to_string(),
                    attempt: at(3).parse().unwrap_or(1),
                    tries: at(4).parse().unwrap_or(1),
                };
                self.rev += 1;
            }
            "MAPFILE" if t.len() >= 5 => self.map_file_begin(at(1), at(2), at(3), at(4)),
            "MAPCHUNK" if t.len() >= 4 => {
                let mut fresh = false;
                if let Some(r) = self.rx.as_mut()
                    && r.file == at(1)
                    && let Ok(i) = at(2).parse::<usize>()
                    && let Some(p) = r.parts.get_mut(i)
                {
                    if p.is_none() {
                        r.got += 1;
                        fresh = true;
                    }
                    *p = Some(at(3).to_string());
                }
                if fresh {
                    self.rev += 1;
                }
            }
            "MAPEND" if t.len() >= 2 => self.map_file_end(at(1)),
            "MAPPUTGO" if t.len() >= 2 && self.mode == Mode::Server => self.cm_upload(at(1)),
            "MAPPUTOK" if t.len() >= 2 && self.mode == Mode::Server => {
                self.cm_up_pct.store(-1, Ordering::Relaxed);
                if !self.cm_sets_next(at(1)) {
                    self.note("Карта на сервере: гости скачивают её.");
                }
            }
            "MAPPUTNO" if t.len() >= 3 && self.mode == Mode::Server => {
                self.cm_up_pct.store(-1, Ordering::Relaxed);
                self.note(format!("Сервер не принял карту: {}", at(2)));
            }
            _ => return false,
        }
        true
    }

    /// Предложенная своя карта или набор не берётся (`CmOfferProblem`): причина или `None`.
    fn cm_offer_problem(&self, file: &str, hash: &str) -> Option<String> {
        if hash.len() != 64 || !hash.starts_with(mapfile::custom_digest(file)) {
            return Some(
                if mapfile::set_name(file) {
                    "sha256 не сходится с именем набора"
                } else {
                    "sha256 не сходится с именем карты"
                }
                .into(),
            );
        }
        let p = self.map_dir()?.join(file);
        std::fs::read(&p)
            .ok()
            .filter(|b| mapfile::sha256_hex(b) != hash)
            .map(|_| "под этим именем у вас другой файл".into())
    }

    /// `MAPOFFER`: карта библиотеки сервера — её путём ([`Self::lib_offer`]), иначе как всегда.
    fn map_offer(&mut self, file: &str, size: &str, hash: &str) {
        if self.kit_only {
            return;
        }
        if mapfile::set_name(file) {
            self.offered_sets.insert(file.into());
        } else if self.state.map_file == file {
            // Карта уже в STATE, её наборы не понадобятся при переходе к следующей карте.
            self.offered_sets.clear();
        }
        if !self.lib_offer(file, size, hash, true) {
            self.map_offer_plain(file, size, hash);
        }
    }

    /// `MAPOFFER` файла комнаты: такой файл уже есть (тот же sha256) — `MAPOK`, иначе просим (`OnMapOffer`).
    fn map_offer_plain(&mut self, file: &str, size: &str, hash: &str) {
        if !mapfile::handed_name(file) {
            return;
        }
        let set = mapfile::set_name(file);
        if (mapfile::custom_map_name(file) || set)
            && let Some(no) = self.cm_offer_problem(file, hash)
        {
            self.map_rx_done(file, false, &no);
            self.note(format!("Карта комнаты не принята: {no}."));
            return;
        }
        let Some(dir) = self.map_dir() else {
            return;
        };
        if std::fs::read(dir.join(file)).is_ok_and(|b| {
            mapfile::sha256_hex(&b) == hash
                && if set {
                    mapfile::set_sane(&b)
                } else {
                    mapfile::map_sane(&b)
                }
        }) {
            self.up(format!("MAPOK|{file}|{hash}"));
            if !set {
                self.adopt_map();
            }
            self.map_rx_done(file, true, "");
            return;
        }
        let kb = size.trim().parse::<i64>().unwrap_or(0) / 1024;
        let what = if mapfile::gen_map_name(file) {
            "Скачиваем случайную карту "
        } else if set {
            "Скачиваем набор моделей карты "
        } else {
            "Скачиваем карту комнаты "
        };
        self.note(format!("{what}{file} ({kb} КБ)..."));
        self.rx_want.insert(file.into(), hash.into());
        self.up(format!("MAPNEED|{file}"));
    }

    /// `MAPFILE|имя|размер|sha256|кусков`: только файл, который мы просили, с тем же sha256.
    fn map_file_begin(&mut self, file: &str, size: &str, hash: &str, n: &str) {
        self.rx = None;
        if self.rx_want.get(file).map(String::as_str) != Some(hash) {
            return;
        }
        let sz: usize = size.trim().parse().unwrap_or(0);
        let n: usize = n.trim().parse().unwrap_or(0);
        if !mapfile::handed_name(file)
            || sz == 0
            || sz > RX_MAX
            || n == 0
            || n > sz / link::CHUNK + 1
        {
            self.map_rx_done(file, false, "файл не по правилам");
            return;
        }
        self.rx = Some(MapRx {
            file: file.into(),
            hash: hash.into(),
            size: sz,
            parts: vec![None; n],
            got: 0,
        });
        self.rev += 1;
    }

    fn map_file_end(&mut self, file: &str) {
        let Some(r) = self.rx.take() else {
            return;
        };
        if r.file != file || !mapfile::handed_name(file) {
            self.rx = Some(r);
            return;
        }
        let mut reason = String::new();
        let mut data = Vec::with_capacity(r.size);
        for (i, p) in r.parts.iter().enumerate() {
            match p.as_deref().map(mapfile::b64_decode) {
                None => {
                    reason = format!("кусок {i} не пришёл");
                    break;
                }
                Some(None) => {
                    reason = format!("кусок {i} не в base64");
                    break;
                }
                Some(Some(b)) => data.extend(b),
            }
        }
        let set = mapfile::set_name(file);
        if reason.is_empty() {
            let sha = mapfile::sha256_hex(&data);
            if data.len() != r.size {
                reason = format!("размер {} вместо {}", data.len(), r.size);
            } else if sha != r.hash {
                reason = "sha256 не сходится".into();
            } else if set && !mapfile::set_sane(&data) {
                reason = "это не набор моделей".into();
            } else if !set && !mapfile::map_sane(&data) {
                reason = "это не карта на две стороны".into();
            } else if let Some(p) = (mapfile::custom_map_name(file) || set)
                .then(|| self.cm_offer_problem(file, &sha))
                .flatten()
            {
                reason = p;
            } else if let Some(dir) = self.map_dir() {
                let p = dir.join(file);
                let had = p.is_file();
                match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&p, &data)) {
                    Ok(()) => {
                        if mapfile::custom_map_name(file) && !had {
                            kit::cm_note(&self.kit_root, "got", file);
                        }
                        self.up(format!("MAPOK|{file}|{sha}"));
                        self.note(if mapfile::gen_map_name(file) {
                            format!("Случайная карта {file} получена.")
                        } else if set {
                            format!("Набор моделей {file} получен.")
                        } else {
                            format!("Карта комнаты {file} получена.")
                        });
                        if !set {
                            self.adopt_map();
                        }
                    }
                    Err(e) => reason = e.to_string(),
                }
            } else {
                reason = "нет папки комплекта".into();
            }
        }
        if !reason.is_empty() {
            self.up(format!("MAPFAIL|{file}|{}", wire::sanitize(&reason)));
            self.note(format!("Не удалось принять карту {file}: {reason}"));
        }
        self.rev += 1;
        self.map_rx_done(file, reason.is_empty(), &reason);
    }

    /// Файл, который мы просили, пришёл или не придёт: `START`, ждавший его, — дальше (`MapRxDone`).
    fn map_rx_done(&mut self, file: &str, ok: bool, why: &str) {
        self.offered_sets.remove(file);
        self.rx_want.remove(file);
        if self.lib_target.as_ref().is_some_and(|(f, _)| f == file) {
            self.lib_target = None;
        }
        if ok {
            self.rx_failed.remove(file);
            self.resume_launch();
        } else {
            self.rx_failed.insert(file.into());
            if self.launch_after_map.take().is_some() {
                self.note(format!("Игра не запущена: карта не принята ({why})"));
            }
        }
    }

    /// Карта на диске: картинку — заново (`AdoptMap`).
    fn adopt_map(&mut self) {
        self.disk_rev += 1;
        self.rev += 1;
    }

    /// Принимаемый файл: доля пришедших кусков в процентах.
    pub fn rx_pct(&self) -> Option<i32> {
        self.rx
            .as_ref()
            .filter(|r| !r.parts.is_empty())
            .map(|r| (r.got * 100 / r.parts.len()) as i32)
    }

    // ------------------------------------------------------------------ своя карта хозяина комнаты сервера

    /// Комната играет нашу свою карту, а у сервера её файла ещё нет (`cm=1`, `cmup=0`): `MAPPUT`.
    fn cm_upload_check(&mut self) {
        if self.mode != Mode::Server || !self.owner || !self.state.cm || self.state.cm_up {
            return;
        }
        let f = self.state.map_file.clone();
        if !mapfile::custom_map_name(&f) || self.cm_up_sent == f {
            return;
        }
        let Some(b) = self.map_dir().and_then(|d| std::fs::read(d.join(&f)).ok()) else {
            return;
        };
        self.cm_up_sent = f.clone();
        self.up(format!(
            "MAPPUT|{f}|{}|{}|{}",
            b.len(),
            mapfile::sha256_hex(&b),
            b.len().div_ceil(link::CHUNK)
        ));
    }

    /// `MAPPUTGO`: файл кусками из своего потока (`CmUpload`): `MAPPART|имя|k|base64`…, `MAPPUTEND|имя`.
    fn cm_upload(&mut self, file: &str) {
        if !(mapfile::custom_map_name(file) || mapfile::set_name(file)) {
            return;
        }
        let Some(b) = self
            .map_dir()
            .and_then(|d| std::fs::read(d.join(file)).ok())
        else {
            return;
        };
        let mut lines: Vec<String> = b
            .chunks(link::CHUNK)
            .enumerate()
            .map(|(i, c)| format!("MAPPART|{file}|{i}|{}", mapfile::b64_encode(c)))
            .collect();
        lines.push(format!("MAPPUTEND|{file}"));
        match &self.link {
            Some(l) => l.send_bulk(lines, self.cm_up_pct.clone()),
            None => {
                for l in lines {
                    self.up(l);
                }
                self.cm_up_pct.store(100, Ordering::Relaxed);
            }
        }
        self.rev += 1;
    }

    /// После карты (или набора) — следующий её набор моделей (`CmSetsNext`); `false` — их не осталось.
    fn cm_sets_next(&mut self, done: &str) -> bool {
        let Some(dir) = self.map_dir() else {
            return false;
        };
        if mapfile::custom_map_name(done) {
            self.cm_sets_left.clear();
            if let Ok(b) = std::fs::read(dir.join(done)) {
                self.cm_sets_left.extend(mapfile::sets(&b).0);
            }
        }
        let Some(set) = self.cm_sets_left.pop_front() else {
            return false;
        };
        let Ok(b) = std::fs::read(dir.join(&set)) else {
            self.note(format!(
                "Нет набора моделей {set} рядом с картой: гости её не получат."
            ));
            return true;
        };
        self.up(format!(
            "MAPPUT|{set}|{}|{}|{}",
            b.len(),
            mapfile::sha256_hex(&b),
            b.len().div_ceil(link::CHUNK)
        ));
        self.note(format!(
            "Карта на сервере, набор моделей {set} уходит следом..."
        ));
        true
    }

    /// Выгрузка своей карты на сервер: доля в процентах (100 — сервер проверяет файл) или `None`.
    pub fn cm_up_pct(&self) -> Option<i32> {
        let p = self.cm_up_pct.load(Ordering::Relaxed);
        (p >= 0).then_some(p.min(100))
    }

    /// Выгрузка своей карты на сервер: текст полосы (`CmUpText`) или `None`.
    pub fn cm_up_text(&self) -> Option<String> {
        let p = self.cm_up_pct.load(Ordering::Relaxed);
        match p {
            ..0 => None,
            100.. => Some("Сервер проверяет карту...".into()),
            _ => Some(format!("Карта уходит на сервер — {p}%")),
        }
    }

    // ------------------------------------------------------------------ случайная карта

    /// Случайную карту можно включить (`RefreshGenRow`): хозяин комнаты сервера с генератором (`genok=1`) или хозяин
    /// LAN с генератором комплекта; не во время боя.
    pub fn can_gen(&self) -> bool {
        !self.started
            && match self.mode {
                Mode::Server => self.owner && self.state.gen_ok,
                Mode::LanHost => mapgen::generator(&self.kit_root).is_some(),
                Mode::LanGuest => false,
            }
    }

    /// Настройки генерации можно менять: хозяин LAN или хозяин комнаты, которая их берёт (`gencfg=1`).
    pub fn can_gen_set(&self) -> bool {
        self.can_gen() && (self.mode == Mode::LanHost || self.state.gen_cfg)
    }

    /// Случайная карта включена; генерируется сейчас.
    pub fn gen_on(&self) -> bool {
        match &self.host_state {
            Some(h) => h.gen_map,
            None => self.state.gen_map,
        }
    }

    pub fn gen_busy(&self) -> bool {
        match &self.host_state {
            Some(h) => h.gen_busy && h.gen_map,
            None => self.state.gen_busy && self.state.gen_map,
        }
    }

    /// Настройки генерации комнаты (`genset=`; у хозяина LAN — свои).
    pub fn gen_set(&self) -> GenOpts {
        match &self.host_state {
            Some(h) => h.gen_set.clone(),
            None => self.state.gen_set.clone().unwrap_or_default(),
        }
    }

    /// Та же карта на следующий матч (`GenKeepsLocal`): оставлена нарочно или её называет номер в настройках.
    fn gen_keeps(&self) -> bool {
        let Some(h) = &self.host_state else {
            return false;
        };
        let Some(hand) = h.hand.as_ref().filter(|x| !x.cm) else {
            return false;
        };
        if h.gen_set.seed > 0 {
            h.gen_set.file_of(h.gen_set.seed) == hand.file
        } else {
            h.gen_set.keep
        }
    }

    /// «СГЕНЕРИРОВАТЬ КАРТУ» (`GenNow`): хозяин комнаты сервера просит сервер (без настроек у сервера — выключить и
    /// включить), хозяин LAN запускает генератор.
    pub fn gen_now(&mut self) {
        match self.mode {
            Mode::Server if self.owner => {
                if self.state.gen_cfg {
                    self.up("GENNOW|".into());
                } else {
                    if self.state.gen_map {
                        self.up("OPT|gen|0".into());
                    }
                    self.up("OPT|gen|1".into());
                }
            }
            Mode::LanHost => {
                if mapgen::generator(&self.kit_root).is_none() {
                    self.note(GEN_MISSING);
                    return;
                }
                let (busy, on, seed) = self.host_state.as_ref().map_or((false, false, 0), |h| {
                    (h.gen_busy, h.gen_map, h.gen_set.seed)
                });
                if busy && on {
                    return;
                }
                if on && seed > 0 && self.gen_keeps() {
                    self.note("Эта карта уже готова.");
                    return;
                }
                if let Some(h) = self.host_state.as_mut() {
                    if !h.gen_map {
                        h.gen_prev = Some(h.map.clone());
                    }
                    if h.hand.as_ref().is_some_and(|x| x.cm) {
                        h.hand = None;
                    }
                    h.gen_map = true;
                }
                self.start_local_gen();
            }
            _ => {}
        }
    }

    /// Выключить случайную карту: сервер — `OPT|gen|0`, хозяин LAN — назад к прежней карте (`HostGenMap(false)`).
    pub fn gen_off(&mut self) {
        match self.mode {
            Mode::Server if self.owner && self.state.gen_map => self.up("OPT|gen|0".into()),
            Mode::LanHost if !self.started => {
                let mut back = None;
                if let Some(h) = self.host_state.as_mut() {
                    if !h.gen_map {
                        return;
                    }
                    h.gen_map = false;
                    h.hand = None;
                    if let Some(p) = h.gen_prev.take() {
                        h.map = p.clone();
                        back = Some(p);
                    }
                }
                self.rebuild_slots();
                let title = self
                    .host_state
                    .as_ref()
                    .map(|h| h.map.title.clone())
                    .unwrap_or_default();
                if let Some(p) = back {
                    // Своя карта прежде — снова раздаётся.
                    self.hand_out(&p);
                }
                self.disk_rev += 1;
                self.announce(&format!("Случайная карта выключена: играем {title}"));
                self.broadcast_state();
            }
            _ => {}
        }
    }

    /// «НАСТРОЙКИ ГЕНЕРАЦИИ» приняты: сервер — `GENSET|…`, хозяин LAN — у себя и весть в чат.
    pub fn set_gen(&mut self, g: &GenOpts) {
        match self.mode {
            Mode::Server if self.owner && self.state.gen_cfg => {
                self.up(format!("GENSET|{}", g.line()))
            }
            Mode::LanHost => {
                if let Some(h) = self.host_state.as_mut() {
                    h.gen_set = g.clone();
                }
                self.announce(&format!("Настройки генерации: {}", g.describe()));
                self.broadcast_state();
            }
            _ => {}
        }
    }

    /// Генератор хозяина LAN (`StartLocalGen`): номер карты из настроек или новый; номер — это карта, не бой (зерно
    /// боя остаётся свежим).
    fn start_local_gen(&mut self) {
        let Some(exe) = mapgen::generator(&self.kit_root) else {
            return;
        };
        if self.host_state.as_ref().is_some_and(|h| h.gen_busy) {
            self.broadcast_state();
            return;
        }
        let g = self
            .host_state
            .as_ref()
            .map(|h| h.gen_set.clone())
            .unwrap_or_default();
        let s = if g.seed > 0 { g.seed } else { self.next_seed() };
        self.state.seed = if g.seed > 0 { self.next_seed() } else { s };
        self.gen_prog = mapgen::Progress {
            pct: 0,
            stage: "start".into(),
            attempt: 1,
            tries: 1,
        };
        let job = mapgen::start(&exe, &self.kit_root, &g, s);
        let title = job.title.clone();
        if let Some(h) = self.host_state.as_mut() {
            h.gen_busy = true;
            h.gen_prog_sent.clear();
            h.gen_job = Some(job);
        }
        self.announce(&format!("Генерация: {title}..."));
        self.broadcast_state();
    }

    /// Вести генератора хозяина LAN: ход — себе и гостям (`GENPROG`), готовая карта — комнате и гостям.
    fn poll_gen(&mut self) {
        let evs: Vec<GenEv> = self
            .host_state
            .as_ref()
            .and_then(|h| h.gen_job.as_ref())
            .map(|j| j.rx.try_iter().collect())
            .unwrap_or_default();
        for e in evs {
            match e {
                GenEv::Progress(p) => {
                    let msg = format!("GENPROG|{}|{}|{}|1", p.pct, p.stage, p.attempt);
                    self.gen_prog = p;
                    self.rev += 1;
                    let fresh = self.host_state.as_mut().is_some_and(|h| {
                        std::mem::replace(&mut h.gen_prog_sent, msg.clone()) != msg
                    });
                    if fresh {
                        self.broadcast(&msg);
                    }
                }
                GenEv::Done(r) => {
                    let job = self.host_state.as_mut().and_then(|h| h.gen_job.take());
                    if let Some(job) = job {
                        self.gen_done(job, r);
                    }
                }
            }
        }
    }

    fn gen_done(&mut self, job: mapgen::GenJob, r: Result<(), String>) {
        let on = self.host_state.as_ref().is_some_and(|h| h.gen_map);
        if !on {
            // Выключили, пока генерировалась: у лобби карта, которую вернул выключатель.
            if let Some(h) = self.host_state.as_mut() {
                h.gen_busy = false;
            }
            self.broadcast_state();
            return;
        }
        let mut err = r.err();
        if err.is_none() {
            match std::fs::read(&job.out) {
                Ok(b) => {
                    let sides = mapfile::sides_from(&b)
                        .map(|x| x.0)
                        .unwrap_or_else(|| vec![1, 2]);
                    let hash = mapfile::sha256_hex(&b);
                    if let Some(h) = self.host_state.as_mut() {
                        h.hand = Some(Hand {
                            file: job.file.clone(),
                            bytes: Arc::new(b),
                            hash,
                            cm: false,
                            sets: vec![],
                        });
                        h.map = MapInfo {
                            file: job.file.clone(),
                            title: job.title.clone(),
                            group: 2,
                            length: 0,
                            sides,
                            lua: false,
                        };
                        for g in h.guests.values_mut() {
                            g.map_ok.clear();
                            g.map_offered.clear();
                        }
                    }
                    self.rebuild_slots();
                }
                Err(e) => err = Some(e.to_string()),
            }
        }
        if let Some(h) = self.host_state.as_mut() {
            h.gen_busy = false;
        }
        if let Some(e) = err {
            // Тем же путём, что при отмене: вернуть карту до генерации и её раздачу.
            self.gen_off();
            self.announce(&format!("Не удалось сгенерировать карту: {e}"));
            return;
        }
        self.disk_rev += 1;
        self.announce(&format!("Случайная карта готова: {}", job.title));
        self.broadcast_state();
        let ids: Vec<u32> = self
            .host_state
            .as_ref()
            .map(|h| h.guests.keys().copied().collect())
            .unwrap_or_default();
        for id in ids {
            self.offer_map(id);
        }
    }

    // ------------------------------------------------------------------ раздача хозяина LAN

    /// Предложить гостю раздаваемый файл и наборы своей карты (`OfferMapLan`).
    fn offer_map(&mut self, id: u32) {
        let Some(h) = self.host_state.as_mut() else {
            return;
        };
        let Some(hand) = h.hand.as_ref() else {
            return;
        };
        let title = wire::sanitize(if h.map.title.is_empty() {
            &hand.file
        } else {
            &h.map.title
        });
        let Some(g) = h.guests.get_mut(&id).filter(|g| g.joined) else {
            return;
        };
        let mut lines = Vec::new();
        if hand.cm {
            for (n, b, x) in &hand.sets {
                if !g.sets_ok.contains(n) && g.sets_offered.insert(n.clone()) {
                    lines.push(format!("MAPOFFER|{n}|{}|{x}|{title}", b.len()));
                }
            }
        }
        if g.map_offered != hand.file && g.map_ok != hand.file {
            g.map_offered = hand.file.clone();
            lines.push(format!(
                "MAPOFFER|{}|{}|{}|{title}",
                hand.file,
                hand.bytes.len(),
                hand.hash
            ));
        }
        for l in lines {
            self.out.push(Out::To(id, l));
        }
    }

    /// Хозяин LAN раздаёт свою карту (`HandOutLan`): файл и наборы моделей, которые она называет, рядом с ней; не
    /// своя — раздачи нет.
    fn hand_out(&mut self, m: &MapInfo) {
        if !mapfile::custom_map_name(&m.file) {
            if let Some(h) = self.host_state.as_mut()
                && h.hand.as_ref().is_some_and(|x| x.cm)
            {
                h.hand = None;
            }
            return;
        }
        let Some(dir) = self.map_dir() else {
            return;
        };
        let made = (|| -> Result<Hand, String> {
            let bytes = std::fs::read(dir.join(&m.file)).map_err(|e| e.to_string())?;
            let (names, why) = mapfile::sets(&bytes);
            if let Some(w) = why {
                return Err(w);
            }
            let mut sets = Vec::new();
            for s in names {
                let b = std::fs::read(dir.join(&s))
                    .map_err(|_| format!("нет набора моделей {s} рядом с картой"))?;
                let x = mapfile::sha256_hex(&b);
                if !x.starts_with(mapfile::custom_digest(&s)) {
                    return Err(format!("набор {s} не сходится со своим именем"));
                }
                sets.push((s, Arc::new(b), x));
            }
            Ok(Hand {
                file: m.file.clone(),
                hash: mapfile::sha256_hex(&bytes),
                bytes: Arc::new(bytes),
                cm: true,
                sets,
            })
        })();
        let ids: Vec<u32> = match (made, self.host_state.as_mut()) {
            (Ok(hand), Some(h)) => {
                h.hand = Some(hand);
                for g in h.guests.values_mut() {
                    g.map_ok.clear();
                    g.map_offered.clear();
                    g.sets_offered.clear();
                }
                h.guests.keys().copied().collect()
            }
            (Err(why), Some(h)) => {
                h.hand = None;
                self.note(format!("Карту не раздать: {why}."));
                return;
            }
            _ => return,
        };
        for id in ids {
            self.offer_map(id);
        }
    }

    /// Хозяин LAN открыл лобби со своей картой: раздавать её (после того как экран назвал комплект).
    pub fn hand_out_current(&mut self) {
        let m = self.host_state.as_ref().map(|h| h.map.clone());
        if let Some(m) = m {
            self.hand_out(&m);
        }
    }
}

impl Slot {
    fn with_team(mut self, team: i32) -> Self {
        self.team = team;
        self
    }
}
