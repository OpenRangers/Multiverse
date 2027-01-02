use crate::arcade::{input_of, merge};
use anyhow::Context;
use mv_arcade::battle::{Battle, Input, Multi};
use mv_arcade::map::Map;
use mv_proto::{
    ArcadeInput, ArenaEnd, ArenaFighter, ArenaLobby, ArenaMode, ArenaPlayer, ArenaSettings,
    ArenaStart, ClientMsg, PROTOCOL, PlayerId, ServerMsg, encode,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::time::Instant;
use tracing::{info, warn};

/// Игроков в лобби: не больше и не меньше (для старта).
pub const MAX_PLAYERS: usize = 8;
/// Для старых карт работает штатный повтор зоны. Расширенные места — только в отдельных зонах.
fn places(map: &Map) -> usize {
    map.zones
        .iter()
        .filter(|z| matches!(z.kind, 0 | 1))
        .count()
        .clamp(4, MAX_PLAYERS)
}
pub const MIN_PLAYERS: usize = 2;
/// Противников кооператива: 1…8.
pub const MAX_FOES: u8 = 8;
/// Такт боя, мс, и как часто хэш (тактов).
pub const TICK_MS: u32 = 20;
pub const HASH_EVERY: u32 = 50;
/// Предел тактов боя (30 минут при 20 мс): бой без итога кончается ничьей.
pub const MAX_TICKS: u32 = 90_000;
/// Расы картинок кораблей игроков по месту: `Ship.<раса>.Ranger`.
pub const RACES: [&str; 4] = ["People", "Maloc", "Peleng", "Fei"];
/// Арена по умолчанию — первая в списке экрана `ML.LoadAB`.
pub const DEFAULT_MAP: &str = "ABMap.map_1";

/// После победы ещё можно летать, но никогда за пределом боя.
/// Правило общее для комнаты и экрана: последняя победа не открывает свободный полёт.
pub fn free_flight(end: &ArenaEnd) -> bool {
    end.win && end.ticks < MAX_TICKS
}

/// Число противников кооператива по умолчанию: 3 и по одному на каждого игрока сверх первого (не больше 8).
pub fn default_foes(players: usize) -> u8 {
    (3 + players.saturating_sub(1)).min(usize::from(MAX_FOES)) as u8
}

/// Картинка корабля игрока на месте `place` (0…3).
pub fn image_of(place: usize) -> String {
    format!("Ship.{}.Ranger", RACES[place % RACES.len()])
}

/// Бой по описанию — одинаково у сервера и клиентов: `Battle::multi` с картинками игроков по порядку.
pub fn build(map: Map, s: &ArenaStart) -> Battle {
    let images: Vec<String> = s.players.iter().map(|p| p.image.clone()).collect();
    let mode = match s.mode {
        ArenaMode::Coop => Multi::Coop,
        ArenaMode::Versus => Multi::Versus,
    };
    Battle::multi(map, s.seed, mode, &images, usize::from(s.foes))
}

/// Вводы такта (номер игрока, ввод протокола) → вводы `mv_arcade` по порядку игроков боя (нет — пустой).
pub fn inputs_of(s: &ArenaStart, inputs: &[(PlayerId, ArcadeInput)]) -> Vec<Input> {
    s.players
        .iter()
        .map(|p| {
            inputs
                .iter()
                .find(|x| x.0 == p.id)
                .map(|x| input_of(&x.1))
                .unwrap_or_default()
        })
        .collect()
}

/// Карта арены по ключу: путь файла в пакетах и разобранная карта; нет — `None`.
pub type Maps = Box<dyn Fn(&str) -> Option<(String, Map)> + Send>;

/// Карты арен из установки `game` (пакеты и моды процесса); данные не открылись — карт нет. Данные у комнат одного
/// набора модов общие ([`crate::shared`]).
pub fn maps_of(game: &std::path::Path, lang: &str) -> Maps {
    static OPEN: crate::shared::Shared<crate::arcade::ArcadeData> = crate::shared::Shared::new();
    let open = || crate::arcade::ArcadeData::open(game, lang);
    let data = match OPEN.get(game, lang, open) {
        Ok(d) => Some(d),
        Err(e) => {
            warn!("бой арены: данные игры не открылись ({e:#})");
            None
        }
    };
    Box::new(move |key: &str| {
        let d = data.as_ref()?;
        let file = d.map_file(key)?;
        let map = Map::parse(&d.vfs.read(&file).ok()?).ok()?;
        Some((file, map))
    })
}

/// Настройки комнаты: карты арен, набор модов, ключ создателя (`None` — создатель
/// первый вошедший), зерно боёв (`None` — от часов; тесты задают).
pub struct RoomOpts {
    pub maps: Maps,
    pub mods: Option<Vec<String>>,
    pub key: Option<u64>,
    pub seed: Option<u32>,
}

/// Место в лобби.
struct Seat {
    id: PlayerId,
    name: String,
    ready: bool,
    host: bool,
    /// Код портрета игрока.
    face: String,
    /// Подключение замолчало ([`crate::ROOM_STILL`]): старт его не ждёт.
    still: bool,
}

/// Идущий бой: описание, бой, номер следующего такта, последний применённый ввод и пришедшие к будущим тактам,
/// вышедшие из боя (им такты не шлются).
struct Fight {
    waiting: BTreeSet<PlayerId>,
    loaded_by: Instant,
    result: bool,
    start: ArenaStart,
    battle: Battle,
    step: u32,
    last: BTreeMap<PlayerId, ArcadeInput>,
    queued: BTreeMap<PlayerId, Vec<(u32, ArcadeInput)>>,
    out: BTreeSet<PlayerId>,
}

impl Fight {
    fn active(&self) -> impl Iterator<Item = PlayerId> + '_ {
        self.start
            .players
            .iter()
            .map(|p| p.id)
            .filter(|id| !self.out.contains(id))
    }
}

/// Лобби и бой арены — без сети: события на входе, кадры к отправке в [`Room::outbox`], отключаемые — в
/// [`Room::kick`].
pub struct Room {
    pub(crate) hub_status: Option<std::sync::Arc<std::sync::Mutex<crate::hub::RoomStatus>>>,
    network: bool,
    limit: usize,
    capacity: usize,
    password: String,
    seats: Vec<Seat>,
    settings: ArenaSettings,
    next_id: PlayerId,
    maps: Maps,
    mods: Option<Vec<String>>,
    key: Option<u64>,
    seed: Option<u32>,
    battles: u32,
    fight: Option<Fight>,
    /// Кадры к отправке: кому и что.
    pub outbox: Vec<(PlayerId, ServerMsg)>,
    /// Игроки, которых сервер отключает (после отправки их кадров).
    pub kick: Vec<PlayerId>,
    /// Комната закрыта: ушёл создатель (или не пришёл, [`Room::no_creator`]).
    pub closed: bool,
    /// Создатель входил.
    host_seen: bool,
    /// Сколько ждать создателя ([`crate::CREATOR_WAIT`]).
    creator_wait: Duration,
    /// Чат комнаты.
    chat: crate::lounge::Book,
}

impl Room {
    pub fn new(o: RoomOpts) -> Self {
        let capacity = (o.maps)(DEFAULT_MAP).map_or(4, |(_, m)| places(&m));
        Self {
            hub_status: None,
            network: false,
            limit: 4,
            capacity,
            password: String::new(),
            seats: Vec::new(),
            settings: ArenaSettings {
                map: DEFAULT_MAP.to_string(),
                mode: ArenaMode::Coop,
                foes: None,
            },
            next_id: 1,
            maps: o.maps,
            mods: o.mods,
            key: o.key,
            seed: o.seed,
            battles: 0,
            fight: None,
            outbox: Vec::new(),
            kick: Vec::new(),
            closed: false,
            host_seen: false,
            creator_wait: crate::CREATOR_WAIT,
            chat: Default::default(),
        }
    }

    /// Срок ожидания создателя вместо [`crate::CREATOR_WAIT`] (тесты).
    pub fn set_creator_wait(&mut self, d: Duration) {
        self.creator_wait = d;
    }

    /// Создатель так и не вошёл за срок (клиент упал или связь оборвалась после `HubEnter`, вход отказан): комната
    /// закрывается, вошедшим — текст. Создатель входил или комната уже закрыта — ничего.
    pub fn no_creator(&mut self) {
        if self.host_seen || self.closed {
            return;
        }
        info!(
            "арена: создатель не вошёл за {} с — комната закрыта",
            self.creator_wait.as_secs()
        );
        self.closed = true;
        self.fight = None;
        for x in &self.seats {
            self.outbox
                .push((x.id, ServerMsg::Error("Создатель боя не пришёл.".into())));
            self.kick.push(x.id);
        }
        self.seats.clear();
    }

    /// Идёт бой.
    pub fn running(&self) -> bool {
        self.fight.is_some()
    }

    /// Число противников, которое пойдёт в бой.
    fn foes(&self) -> u8 {
        self.settings
            .foes
            .unwrap_or_else(|| default_foes(self.seats.len()))
            .clamp(1, MAX_FOES)
    }

    /// Вход в лобби: номер игрока или текст отказа (сервер шлёт его и рвёт связь).
    pub fn join(
        &mut self,
        protocol: u32,
        name: &str,
        mods: Option<&[String]>,
        key: Option<u64>,
    ) -> Result<PlayerId, String> {
        self.join_as(protocol, name, "", mods, key)
    }

    /// Вход с кодом портрета.
    pub fn join_as(
        &mut self,
        protocol: u32,
        name: &str,
        face: &str,
        mods: Option<&[String]>,
        key: Option<u64>,
    ) -> Result<PlayerId, String> {
        self.enter(protocol, name, face, mods, key, "")
    }

    /// Пускает ли комната клиента с такой сборкой, набором модов и паролем.
    fn fits(&self, protocol: u32, mods: Option<&[String]>, password: &str) -> Result<(), String> {
        if !self.password.is_empty() && self.password != password {
            return Err("Нужен верный пароль комнаты.".into());
        }
        if protocol != PROTOCOL {
            return Err(crate::version_mismatch(protocol));
        }
        if self.closed {
            return Err("бой арены закрыт".into());
        }
        match crate::mods_mismatch(self.mods.as_deref(), mods) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// Игрок с именем `name`: вернувшийся после молчаливого обрыва занимает его место, а не входит «Имя 2».
    fn named(&self, name: &str) -> Option<PlayerId> {
        let same = self.seats.iter().find(|s| s.name == name.trim());
        same.map(|s| s.id)
    }

    /// Игрок `id` вернулся другим подключением: место и право создателя — его, а из идущего боя он вышел (тактов боя у
    /// нового подключения нет).
    fn back(&mut self, id: PlayerId) {
        info!("арена: игрок {id} вернулся, прежнее подключение молчало");
        self.quit(id);
        self.lobby();
    }

    /// Выход игрока боя его вводом к текущему такту.
    fn quit(&mut self, id: PlayerId) {
        if let Some(f) = self.fight.as_mut()
            && f.active().any(|p| p == id)
        {
            let step = f.step;
            f.waiting.remove(&id);
            let q = f.queued.entry(id).or_default();
            q.clear();
            q.push((
                step,
                ArcadeInput {
                    quit: true,
                    ..ArcadeInput::default()
                },
            ));
        }
    }

    /// Подключение игрока замолчало или снова отозвалось. Загрузки его карты бой не ждёт.
    fn still(&mut self, id: PlayerId, still: bool) {
        let Some(s) = (self.seats.iter_mut()).find(|s| s.id == id && s.still != still) else {
            return;
        };
        s.still = still;
        if still {
            info!("арена: игрок {id} молчит — старт его не ждёт");
            if let Some(f) = &mut self.fight {
                f.waiting.remove(&id);
            }
        }
    }

    fn enter(
        &mut self,
        protocol: u32,
        name: &str,
        face: &str,
        mods: Option<&[String]>,
        key: Option<u64>,
        password: &str,
    ) -> Result<PlayerId, String> {
        self.fits(protocol, mods, password)?;
        let host = !self.seats.iter().any(|s| s.host)
            && match self.key {
                Some(want) => key == Some(want),
                None => true,
            };
        let reserved = usize::from(!host && !self.host_seen && self.key.is_some());
        if self.seats.len() + reserved >= self.limit {
            return Err(format!("В комнате нет мест (лимит {}).", self.limit));
        }
        let base = name.trim();
        let base = if base.is_empty() { "Игрок" } else { base };
        let mut name = base.to_string();
        let mut k = 2;
        while self.seats.iter().any(|s| s.name == name) {
            name = format!("{base} {k}");
            k += 1;
        }
        self.host_seen |= host;
        let id = self.next_id;
        self.next_id += 1;
        info!(
            "арена: вошёл игрок {id} «{name}»{}",
            if host { ", создатель" } else { "" }
        );
        self.seats.push(Seat {
            id,
            name,
            ready: false,
            host,
            face: crate::clean_face(face),
            still: false,
        });
        self.lobby();
        Ok(id)
    }

    /// Игрок ушёл (связь порвалась). Создатель — комната закрывается; игрок боя — выход его вводом к текущему такту.
    pub fn gone(&mut self, id: PlayerId) {
        let Some(k) = self.seats.iter().position(|s| s.id == id) else {
            return;
        };
        let seat = self.seats.remove(k);
        info!("арена: ушёл игрок {id} «{}»", seat.name);
        if seat.host {
            self.closed = true;
            self.fight = None;
            for s in &self.seats {
                self.outbox
                    .push((s.id, ServerMsg::Error("Создатель боя вышел.".into())));
                self.kick.push(s.id);
            }
            self.seats.clear();
            return;
        }
        self.quit(id);
        self.lobby();
    }

    /// Настройки создателя: арена (есть в данных), режим, число противников 1…8 (`None` — по умолчанию).
    pub(crate) fn access(&mut self, id: PlayerId, msg: ClientMsg) {
        if !self.is_host(id) {
            return;
        }
        // После победы можно исключить того, кто остаётся в свободном полёте.
        if let Some(f) = &self.fight
            && !matches!(&msg, ClientMsg::ArenaKick(target)
                if f.result && f.active().any(|p| p == *target))
        {
            return;
        }
        match msg {
            ClientMsg::ArenaLimit(n) => {
                let available = self.capacity;
                self.limit = usize::from(n).clamp(self.seats.len().max(MIN_PLAYERS), available);
                if self.limit != usize::from(n) {
                    self.outbox.push((
                        id,
                        ServerMsg::Error(format!(
                            "На арене мест до {available}. Сейчас занято {}.",
                            self.seats.len()
                        )),
                    ));
                }
            }
            ClientMsg::ArenaPassword(p) if p.chars().count() <= 32 => self.password = p,
            ClientMsg::ArenaKick(target)
                if self.seats.iter().any(|s| s.id == target && !s.host) =>
            {
                self.outbox.push((
                    target,
                    ServerMsg::Error("Создатель исключил вас из комнаты.".into()),
                ));
                self.kick.push(target);
                self.gone(target);
                return;
            }
            _ => return,
        }
        self.lobby();
    }

    fn loaded(&mut self, id: PlayerId, battle: u32) {
        if let Some(f) = &mut self.fight
            && f.start.battle == battle
            && f.waiting.remove(&id)
        {
            info!(
                "арена: бой {battle}, игрок {id} загрузил карту, ждём {}",
                f.waiting.len()
            );
        }
    }

    pub fn set(&mut self, id: PlayerId, s: ArenaSettings) {
        if !self.is_host(id) {
            return;
        }
        let Some((_, map)) = (self.maps)(&s.map) else {
            self.outbox
                .push((id, ServerMsg::Error(format!("нет арены {}", s.map))));
            return;
        };
        {
            let max = places(&map);
            if self.seats.len() > max {
                self.outbox.push((
                    id,
                    ServerMsg::Error(format!("На этой карте мест до {max}.")),
                ));
                return;
            }
            self.limit = self.limit.min(max);
            self.capacity = max;
        }
        self.settings = ArenaSettings {
            foes: s.foes.map(|n| n.clamp(1, MAX_FOES)),
            ..s
        };
        self.lobby();
    }

    /// Строка чата комнаты — всем в ней.
    pub fn say(&mut self, id: PlayerId, text: &str) {
        let name = (self.seats.iter()).find(|m| m.id == id);
        let Some(name) = name.map(|m| m.name.clone()) else {
            return;
        };
        if let Some(line) = self.chat.say(id, &name, text) {
            let all: Vec<PlayerId> = self.seats.iter().map(|m| m.id).collect();
            for p in all {
                self.outbox.push((p, ServerMsg::Chat(line.clone())));
            }
        }
    }

    /// Готовность игрока.
    pub fn ready(&mut self, id: PlayerId, ready: bool) {
        if let Some(s) = self.seats.iter_mut().find(|s| s.id == id) {
            s.ready = ready;
            self.lobby();
        }
    }

    fn is_host(&self, id: PlayerId) -> bool {
        self.seats.iter().any(|s| s.id == id && s.host)
    }

    /// «СТАРТ» создателя: игроков 2…4, все прочие готовы, бой не идёт — бой всем игрокам лобби; иначе — текст
    /// создателю.
    pub fn go(&mut self, id: PlayerId) {
        // Повторный старт до получения ArenaStart не должен закрывать клиенту уже начатый бой.
        if !self.is_host(id) || self.fight.is_some() {
            return;
        }
        let silent = self.seats.iter().filter(|s| s.still && !s.host);
        for id in silent.map(|s| s.id).collect::<Vec<_>>() {
            self.kick.push(id);
            self.gone(id);
        }
        let refuse = if self.seats.len() < MIN_PLAYERS {
            Some(format!("для боя нужно хотя бы {MIN_PLAYERS} игрока"))
        } else if self.seats.iter().any(|s| !s.host && !s.ready) {
            Some("не все игроки готовы".to_string())
        } else {
            None
        };
        if let Some(e) = refuse {
            self.outbox.push((id, ServerMsg::Error(e)));
            return;
        }
        let Some((map_file, map)) = (self.maps)(&self.settings.map) else {
            self.outbox.push((
                id,
                ServerMsg::Error(format!("нет арены {}", self.settings.map)),
            ));
            return;
        };
        self.battles += 1;
        let seed = self.seed.map_or_else(
            || {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(1, |d| d.subsec_nanos() | 1)
            },
            |s| s.wrapping_add(self.battles),
        );
        let start = ArenaStart {
            battle: self.battles,
            map: self.settings.map.clone(),
            map_file,
            mode: self.settings.mode,
            foes: match self.settings.mode {
                ArenaMode::Coop => self.foes(),
                ArenaMode::Versus => 0,
            },
            seed,
            bg: 1 + seed % 3,
            players: self
                .seats
                .iter()
                .enumerate()
                .map(|(k, s)| ArenaFighter {
                    id: s.id,
                    name: s.name.clone(),
                    image: image_of(k),
                    face: s.face.clone(),
                })
                .collect(),
            tick_ms: TICK_MS,
            hash_every: HASH_EVERY,
        };
        info!(
            "арена: бой {} — {}, {:?}, противников {}, игроков {}, зерно {seed}",
            start.battle,
            start.map,
            start.mode,
            start.foes,
            start.players.len()
        );
        let battle = build(map, &start);
        for s in &mut self.seats {
            s.ready = false;
            self.outbox
                .push((s.id, ServerMsg::ArenaStart(Box::new(start.clone()))));
        }
        self.fight = Some(Fight {
            waiting: if self.network {
                self.seats.iter().map(|p| p.id).collect()
            } else {
                BTreeSet::new()
            },
            loaded_by: Instant::now() + Duration::from_secs(60),
            result: false,
            start,
            battle,
            step: 0,
            last: BTreeMap::new(),
            queued: BTreeMap::new(),
            out: BTreeSet::new(),
        });
        self.lobby();
    }

    /// Ввод игрока боя к такту `tick` (такт прошёл — со следующего); чужой бой и вышедший — мимо.
    pub fn input(&mut self, id: PlayerId, battle: u32, tick: u32, input: ArcadeInput) {
        let Some(f) = self.fight.as_mut() else {
            return;
        };
        if f.start.battle != battle || !f.active().any(|p| p == id) {
            return;
        }
        if input.quit {
            f.waiting.remove(&id);
        }
        let q = f.queued.entry(id).or_default();
        // Состав вооружения и решения Келлера не задаются участником.
        crate::arcade::enqueue(
            q,
            f.step,
            tick,
            ArcadeInput {
                rearm: None,
                cheat: None,
                keller: None,
                ..input
            },
        );
    }

    /// Такт боя: вводы игроков (пришедшие к этому такту — сведённые, иначе прежние зажатые; вышедшему — пустой), шаг,
    /// рассылка игрокам боя; конец — итог и лобби.
    pub fn tick(&mut self) {
        let Some(f) = self.fight.as_mut() else {
            return;
        };
        if !f.waiting.is_empty() {
            if Instant::now() >= f.loaded_by {
                for id in f.active() {
                    self.outbox.push((
                        id,
                        ServerMsg::Error(
                            "Не все участники загрузили карту. Повторите старт.".into(),
                        ),
                    ));
                }
                self.fight = None;
                self.lobby();
            }
            return;
        }
        let step = f.step;
        let mut inputs = Vec::new();
        for p in &f.start.players {
            let q = f.queued.entry(p.id).or_default();
            let due = q.iter().take_while(|x| x.0 <= step).count();
            let fresh: Vec<ArcadeInput> = q.drain(..due).map(|x| x.1).collect();
            let i = if f.out.contains(&p.id) {
                ArcadeInput::default()
            } else {
                merge(f.last.get(&p.id).copied().unwrap_or_default(), &fresh)
            };
            f.last.insert(p.id, i);
            inputs.push((p.id, i));
        }
        f.battle.tick_all(&inputs_of(&f.start, &inputs));
        f.step += 1;
        for (id, i) in &inputs {
            if i.quit && f.out.insert(*id) {
                info!("арена: игрок {id} вышел из боя на такте {step}");
            }
        }
        let battle = f.start.battle;
        let hash = f
            .step
            .is_multiple_of(f.start.hash_every.max(1))
            .then(|| f.battle.hash());
        let to: Vec<PlayerId> = f.active().collect();
        let over = f.battle.outcome.is_some() || f.step >= MAX_TICKS || to.is_empty();
        let end = (over && !f.result).then(|| {
            let o = f.battle.outcome;
            let winner = o
                .and_then(|o| o.winner)
                .and_then(|ship| f.battle.pilot_of(ship))
                .map(|k| f.start.players[k].id);
            ArenaEnd {
                battle,
                win: o.is_some_and(|o| o.win),
                winner,
                ticks: f.step,
            }
        });
        let leaving = inputs.iter().any(|(_, i)| i.quit);
        let msg = ServerMsg::ArcadeTick {
            battle,
            tick: step,
            inputs,
            hash,
        };
        for &p in &to {
            self.outbox.push((p, msg.clone()));
        }
        if let Some(end) = end {
            info!(
                "арена: бой {battle} кончился на такте {}: победа {}, победитель {:?}",
                end.ticks, end.win, end.winner
            );
            for &p in &to {
                self.outbox.push((p, ServerMsg::ArenaEnd(end.clone())));
            }
            if free_flight(&end) && self.network && !to.is_empty() {
                f.result = true;
                self.lobby();
                return;
            }
            self.fight = None;
            self.lobby();
        } else if f.result && (to.is_empty() || f.step >= MAX_TICKS) {
            for id in to {
                self.outbox
                    .push((id, ServerMsg::Error("Время арены истекло.".into())));
            }
            self.fight = None;
            self.lobby();
        } else if leaving {
            self.lobby();
        }
    }

    /// Лобби — каждому игроку.
    fn lobby(&mut self) {
        if let Some(status) = &self.hub_status {
            let mut s = status.lock().expect("описание арены");
            let host = self.seats.iter().find(|m| m.host).map_or("…", |m| &m.name);
            s.title = format!(
                "{} · {} · {}/{}{}{}",
                self.settings.map,
                host,
                self.seats.len(),
                self.limit,
                if self.running() { " · бой" } else { "" },
                if self.password.is_empty() {
                    ""
                } else {
                    " · пароль"
                }
            );
            s.players = self.seats.iter().map(|m| m.name.clone()).collect();
        }
        let players: Vec<ArenaPlayer> = self
            .seats
            .iter()
            .map(|s| ArenaPlayer {
                id: s.id,
                name: s.name.clone(),
                ready: s.ready,
                host: s.host,
                fighting: self
                    .fight
                    .as_ref()
                    .is_some_and(|f| f.active().any(|p| p == s.id)),
                face: s.face.clone(),
            })
            .collect();
        let foes = self.foes();
        let battle = self.fight.as_ref().map(|f| f.start.battle);
        for s in &self.seats {
            self.outbox.push((
                s.id,
                ServerMsg::ArenaLobby(Box::new(ArenaLobby {
                    capacity: self.capacity as u8,
                    limit: self.limit as u8,
                    locked: !self.password.is_empty(),
                    you: s.id,
                    players: players.clone(),
                    settings: self.settings.clone(),
                    foes,
                    battle,
                    result: self.fight.as_ref().is_some_and(|f| f.result),
                })),
            ));
        }
    }
}

type ConnId = u64;

enum Event {
    Open(ConnId, crate::transport::Outbox),
    Msg(ConnId, ClientMsg),
    Gone(ConnId),
}

/// Подключение: очередь кадров и игрок (после входа).
struct Conn {
    tx: crate::transport::Outbox,
    player: Option<PlayerId>,
    pace: crate::lounge::Pace,
    /// Шагов [`crate::ROOM_STEP`] без единого сообщения.
    still: u32,
}

/// Сеть сервера боя арены: приём подключений, события — комнате, кадры комнаты — подключениям, часы такта боя. Конец —
/// комната закрыта (ушёл создатель).
pub async fn serve_arena(
    listener: impl Into<crate::transport::Accept>,
    mut room: Room,
) -> anyhow::Result<()> {
    let mut rx = crate::transport::listen(
        listener.into(),
        |id, out, _| Event::Open(id, out),
        Event::Msg,
        |id, _| Event::Gone(id),
    );
    let mut conns: BTreeMap<ConnId, Conn> = BTreeMap::new();
    room.network = true;
    let dt = Duration::from_millis(u64::from(TICK_MS));
    let mut next_tick: Option<Instant> = None;
    let far = || Instant::now() + Duration::from_secs(3600 * 24);
    let creator_by = Instant::now() + room.creator_wait;
    let mut step = tokio::time::interval(crate::ROOM_STEP);
    step.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let at = next_tick.unwrap_or_else(far);
        tokio::select! {
            _ = tokio::time::sleep_until(creator_by), if !room.host_seen && !room.closed => {
                room.no_creator();
            }
            _ = step.tick(), if !conns.is_empty() => {
                count_silence(&mut room, &mut conns);
            }
            _ = tokio::time::sleep_until(at), if next_tick.is_some() => {
                room.tick();
                // Часы такта — от начала боя, отставший сервер догоняет не больше 5 тактов.
                let now = Instant::now();
                let mut n = at + dt;
                if n + dt * 5 < now {
                    n = now + dt;
                }
                next_tick = Some(n);
            }
            ev = rx.recv() => {
                let Some(ev) = ev else { return Ok(()) };
                on_event(&mut room, &mut conns, ev);
            }
        }
        if !room.running() {
            next_tick = None;
        } else if next_tick.is_none() {
            next_tick = Some(Instant::now() + dt);
        }
        flush(&mut room, &mut conns);
        if room.closed {
            // Кадры отказа уходят до остановки.
            tokio::time::sleep(Duration::from_millis(200)).await;
            return Ok(());
        }
    }
}

/// Прошёл шаг [`crate::ROOM_STEP`]: кто молчит слишком долго, того не ждут.
fn count_silence(room: &mut Room, conns: &mut BTreeMap<ConnId, Conn>) {
    for c in conns.values_mut() {
        c.still += 1;
        if let Some(p) = c.player {
            room.still(p, c.still >= crate::ROOM_STILL);
        }
    }
}

fn send_conn(conns: &BTreeMap<ConnId, Conn>, c: ConnId, msg: &ServerMsg) {
    if let (Some(conn), Ok(buf)) = (conns.get(&c), encode(msg)) {
        conn.tx.send(buf);
    }
}

fn on_event(room: &mut Room, conns: &mut BTreeMap<ConnId, Conn>, ev: Event) {
    match ev {
        Event::Open(c, tx) => {
            let conn = Conn {
                tx,
                player: None,
                pace: Default::default(),
                still: 0,
            };
            conns.insert(c, conn);
        }
        Event::Gone(c) => {
            if let Some(p) = conns.remove(&c).and_then(|x| x.player) {
                room.gone(p);
            }
        }
        Event::Msg(c, m) => {
            let Some(conn) = conns.get_mut(&c) else {
                return;
            };
            conn.still = 0;
            if let Some(p) = conn.player {
                room.still(p, false);
            }
            let (m, password) = match m {
                ClientMsg::ArenaEnter {
                    protocol,
                    name,
                    mods,
                    face,
                    password,
                } => (
                    ClientMsg::Arena {
                        protocol,
                        name,
                        mods,
                        key: None,
                        face,
                    },
                    password,
                ),
                other => (other, String::new()),
            };
            if let ClientMsg::Arena {
                protocol,
                name,
                mods,
                ..
            } = &m
                && conn.player.is_none()
                && let Some(p) = room.named(name)
                && room.fits(*protocol, mods.as_deref(), &password).is_ok()
                && let Some(old) = (conns.iter())
                    .find(|(_, x)| x.player == Some(p) && x.still >= crate::ROOM_BACK)
                    .map(|(old, _)| *old)
            {
                conns.remove(&old);
                if let Some(conn) = conns.get_mut(&c) {
                    conn.player = Some(p);
                }
                if let Some(log) = room.chat.log() {
                    send_conn(conns, c, &log);
                }
                room.still(p, false);
                room.back(p);
                return;
            }
            let Some(conn) = conns.get_mut(&c) else {
                return;
            };
            match (conn.player, m) {
                (
                    None,
                    ClientMsg::Arena {
                        protocol,
                        name,
                        mods,
                        key,
                        face,
                    },
                ) => match room.enter(protocol, &name, &face, mods.as_deref(), key, &password) {
                    Ok(p) => {
                        if let Some(conn) = conns.get_mut(&c) {
                            conn.player = Some(p);
                        }
                        if let Some(log) = room.chat.log() {
                            send_conn(conns, c, &log);
                        }
                    }
                    Err(e) => {
                        warn!("арена: отказ подключению {c}: {e}");
                        send_conn(conns, c, &ServerMsg::Error(e));
                        conns.remove(&c);
                    }
                },
                (Some(p), ClientMsg::ArenaSet(s)) => room.set(p, s),
                (Some(p), ClientMsg::ArenaReady(r)) => room.ready(p, r),
                (Some(p), ClientMsg::ArenaLoaded(b)) => room.loaded(p, b),
                (
                    Some(p),
                    m @ (ClientMsg::ArenaLimit(_)
                    | ClientMsg::ArenaPassword(_)
                    | ClientMsg::ArenaKick(_)),
                ) => room.access(p, m),
                (Some(p), ClientMsg::ArenaGo) => room.go(p),
                (
                    Some(p),
                    ClientMsg::ArcadeInput {
                        battle,
                        tick,
                        input,
                    },
                ) => room.input(p, battle, tick, input),
                (Some(p), ClientMsg::Chat { text, .. }) => {
                    if conn.pace.take(std::time::Instant::now()) {
                        room.say(p, &text);
                    }
                }
                (Some(_), ClientMsg::Ping { .. }) | (_, ClientMsg::PartyPassword(_)) => {}
                (None, _) => {
                    send_conn(
                        conns,
                        c,
                        &ServerMsg::Error(
                            "это сервер боя арены — входите кнопкой «Мультиплеер» экрана аркадных боёв"
                                .into(),
                        ),
                    );
                    conns.remove(&c);
                }
                (Some(_), _) => {}
            }
        }
    }
}

/// Кадры комнаты — подключениям её игроков; отключаемые — без очереди (запись кончится, связь закроется).
fn flush(room: &mut Room, conns: &mut BTreeMap<ConnId, Conn>) {
    for (p, msg) in room.outbox.drain(..) {
        let Ok(buf) = encode(&msg) else {
            continue;
        };
        for c in conns.values().filter(|c| c.player == Some(p)) {
            c.tx.send(buf.clone());
        }
    }
    for p in room.kick.drain(..) {
        conns.retain(|_, c| c.player != Some(p));
    }
}

/// Свой сервер боя арены у создавшего — в своём потоке. Порт занят сразу; при удалении сервер останавливается,
/// подключения закрываются (у прочих игроков — «связь потеряна»).
pub struct ArenaHost {
    pub port: u16,
    /// Ключ создателя: вход с ним — создатель.
    pub key: u64,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ArenaHost {
    pub fn start(
        game: PathBuf,
        lang: String,
        bind: std::net::IpAddr,
        port: u16,
        mods: Option<Vec<String>>,
    ) -> anyhow::Result<Self> {
        let std_l = std::net::TcpListener::bind((bind, port))
            .with_context(|| format!("бой арены: порт {port} занят"))?;
        std_l.set_nonblocking(true)?;
        let port = std_l.local_addr()?.port();
        let key = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(7, |d| d.as_nanos() as u64)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            | 1;
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("mv-arena".into())
            .spawn(move || {
                let maps = maps_of(&game, &lang);
                let room = Room::new(RoomOpts {
                    maps,
                    mods,
                    key: Some(key),
                    seed: None,
                });
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(r) => r,
                    Err(e) => {
                        warn!("бой арены: {e}");
                        return;
                    }
                };
                rt.block_on(async move {
                    let listener = match TcpListener::from_std(std_l) {
                        Ok(l) => l,
                        Err(e) => {
                            warn!("бой арены: {e}");
                            return;
                        }
                    };
                    info!("бой арены: свой сервер на порту {port}");
                    tokio::select! {
                        r = serve_arena(listener, room) => {
                            if let Err(e) = r {
                                warn!("бой арены: {e:#}");
                            }
                        }
                        _ = stop_rx => info!("бой арены: сервер остановлен"),
                    }
                });
            })
            .context("бой арены: поток")?;
        Ok(Self {
            port,
            key,
            stop: Some(stop_tx),
            thread: Some(thread),
        })
    }
}

impl Drop for ArenaHost {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
        if let Some(t) = self.thread.take() {
            let t0 = std::time::Instant::now();
            while !t.is_finished() && t0.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(10));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}
