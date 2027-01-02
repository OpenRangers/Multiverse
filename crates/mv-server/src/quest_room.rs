use crate::menu_tq::{End, MenuTexts, MenuTq};
use anyhow::Context;
use mv_proto::{
    ClientMsg, Cmd, PROTOCOL, PlayerId, QuestScreen, ServerMsg, TqMember, TqRoom, encode,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tracing::{info, warn};

/// Квест по имени блока записи: разобранный файл; нет — `None`.
pub type Quests = Box<dyn Fn(&str) -> Option<Arc<mv_tq::Quest>> + Send>;

/// Настройки комнаты: квесты, тексты режима «из меню», набор модов, ключ создателя
/// (`None` — создатель первый вошедший), зерно прохождений (`None` — от часов; тесты задают).
pub struct RoomOpts {
    pub quests: Quests,
    pub texts: MenuTexts,
    pub mods: Option<Vec<String>>,
    pub key: Option<u64>,
    pub seed: Option<u32>,
}

struct Member {
    ready: bool,
    watching: bool,
    id: PlayerId,
    name: String,
    host: bool,
    /// Код портрета игрока.
    face: String,
    /// Подключение замолчало ([`crate::ROOM_STILL`]): голосование и старт его не ждут.
    still: bool,
}

/// Идущее прохождение: номер, исполнитель, голоса, генератор равенства голосов.
struct Run {
    n: u32,
    tq: MenuTq,
    votes: BTreeMap<PlayerId, i32>,
    rng: mv_core::Rng,
}

/// Мест в комнате.
pub const SEATS: usize = 16;
/// Список комнаты и экран с голосами уходят игроку не чаще этого, последние: участник, который без конца меняет голос или
/// просмотр, иначе засыпал бы кадрами всех. Новый экран квеста не ждёт.
const EVERY: Duration = Duration::from_millis(250);
/// Сколько живёт комната, из которой все вышли: с недоигранным квестом — час, к нему можно вернуться; без идущего квеста —
/// как пустая партия.
const UNFINISHED: Duration = Duration::from_secs(3600);

/// Комната квеста — без сети: события на входе, кадры к отправке в [`Room::outbox`], отключаемые — в [`Room::kick`].
pub struct Room {
    pub(crate) hub_status: Option<Arc<std::sync::Mutex<crate::hub::RoomStatus>>>,
    pub(crate) empty_until: Option<tokio::time::Instant>,
    /// Хаб просит закрыть пустую комнату раньше срока.
    pub(crate) close: Arc<tokio::sync::Notify>,
    members: Vec<Member>,
    quest: Option<String>,
    next_id: PlayerId,
    quests: Quests,
    texts: MenuTexts,
    mods: Option<Vec<String>>,
    key: Option<u64>,
    seed: Option<u32>,
    runs: u32,
    run: Option<Run>,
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
        Self {
            members: Vec::new(),
            hub_status: None,
            empty_until: None,
            close: Arc::default(),
            quest: None,
            next_id: 1,
            quests: o.quests,
            texts: o.texts,
            mods: o.mods,
            key: o.key,
            seed: o.seed,
            runs: 0,
            run: None,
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
            "квест: создатель не вошёл за {} с — комната закрыта",
            self.creator_wait.as_secs()
        );
        self.closed = true;
        self.run = None;
        for x in &self.members {
            self.outbox
                .push((x.id, ServerMsg::Error("Создатель квеста не пришёл.".into())));
            self.kick.push(x.id);
        }
        self.members.clear();
    }

    /// Идёт прохождение.
    pub fn running(&self) -> bool {
        self.run.is_some()
    }

    /// Текущий экран квеста (с голосами), если квест идёт.
    pub fn screen(&self) -> Option<QuestScreen> {
        let r = self.run.as_ref()?;
        let mut s = r.tq.screen.clone();
        s.owner = self.members.iter().find(|m| m.host).map_or(0, |m| m.id);
        s.name = r.tq.id.clone();
        s.run = r.n;
        for a in &mut s.answers {
            a.voters = self
                .members
                .iter()
                .filter(|m| r.votes.get(&m.id) == Some(&a.id))
                .map(|m| m.id)
                .collect();
        }
        Some(s)
    }

    /// Вход в комнату: номер игрока или текст отказа (сервер шлёт его и рвёт связь). Посреди квеста вошедший сразу
    /// получает текущий экран.
    pub fn join(
        &mut self,
        protocol: u32,
        name: &str,
        mods: Option<&[String]>,
        key: Option<u64>,
    ) -> Result<PlayerId, String> {
        self.join_as(protocol, name, "", mods, key)
    }

    /// Пускает ли комната клиента с такой сборкой и таким набором модов.
    fn fits(&self, protocol: u32, mods: Option<&[String]>) -> Result<(), String> {
        if protocol != PROTOCOL {
            return Err(crate::version_mismatch(protocol));
        }
        if self.closed {
            return Err("комната квеста закрыта".into());
        }
        match crate::mods_mismatch(self.mods.as_deref(), mods) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// Участник с именем `name`: вернувшийся после молчаливого обрыва занимает его место, а не входит «Имя 2».
    fn named(&self, name: &str) -> Option<PlayerId> {
        let same = self.members.iter().find(|m| m.name == name.trim());
        same.map(|m| m.id)
    }

    pub(super) fn back(&mut self, id: PlayerId) {
        // На новом подключении нет прежней страницы лобби зрителя.
        // Раз выдаём экран, он должен принимать ответы и следующие страницы.
        if let Some(m) = self.members.iter_mut().find(|m| m.id == id) {
            m.watching = false;
        }
        info!("квест: игрок {id} вернулся, прежнее подключение молчало");
        self.room();
        if let Some(s) = self.screen() {
            self.outbox.push((id, ServerMsg::Quest(Box::new(s))));
        }
    }

    /// Подключение игрока замолчало или снова отозвалось.
    pub(crate) fn still(&mut self, id: PlayerId, still: bool) {
        let Some(m) = (self.members.iter_mut()).find(|m| m.id == id && m.still != still) else {
            return;
        };
        m.still = still;
        if !self.running() {
            self.room();
        }
        if still {
            info!("квест: игрок {id} молчит — голосование его не ждёт");
            self.resolve();
        }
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
        self.fits(protocol, mods)?;
        if self.members.len() >= SEATS {
            return Err(format!("В комнате квеста уже {SEATS} игроков — мест нет."));
        }
        let base = name.trim();
        let base = if base.is_empty() { "Игрок" } else { base };
        let mut name = base.to_string();
        let mut k = 2;
        while self.members.iter().any(|m| m.name == name) {
            name = format!("{base} {k}");
            k += 1;
        }
        let host = !self.members.iter().any(|m| m.host)
            && match self.key {
                Some(want) => key == Some(want),
                None => true,
            };
        // Когда создатель уже был в комнате хаба, ключ больше не нужен для восстановления.
        let host = host || (self.hub_status.is_some() && self.host_seen && self.members.is_empty());
        self.empty_until = None;
        self.host_seen |= host;
        let id = self.next_id;
        self.next_id += 1;
        info!(
            "квест: вошёл игрок {id} «{name}»{}",
            if host { ", создатель" } else { "" }
        );
        self.members.push(Member {
            ready: false,
            watching: false,
            id,
            name,
            host,
            face: crate::clean_face(face),
            still: false,
        });
        self.room();
        if let Some(s) = self.screen() {
            self.outbox.push((id, ServerMsg::Quest(Box::new(s))));
        }
        Ok(id)
    }

    /// Игрок ушёл (выход или обрыв). Создатель — комната закрывается у всех; прочий — его голос снимается, и если
    /// оставшиеся все проголосовали — ответ применяется.
    pub fn gone(&mut self, id: PlayerId) {
        let Some(k) = self.members.iter().position(|m| m.id == id) else {
            return;
        };
        let m = self.members.remove(k);
        info!("квест: ушёл игрок {id} «{}»", m.name);
        if m.host && self.hub_status.is_none() {
            self.closed = true;
            self.run = None;
            for x in &self.members {
                self.outbox
                    .push((x.id, ServerMsg::Error("Создатель квеста вышел.".into())));
                self.kick.push(x.id);
            }
            self.members.clear();
            return;
        }
        if m.host {
            if let Some(first) = self.members.first_mut() {
                first.host = true;
            } else {
                let keep = if self.running() {
                    UNFINISHED
                } else {
                    crate::hub::IDLE_CLOSE
                };
                self.empty_until = Some(tokio::time::Instant::now() + keep);
            }
        }
        if let Some(r) = self.run.as_mut() {
            r.votes.remove(&id);
        }
        self.room();
        if self.running() && !self.resolve() {
            self.broadcast_screen();
        }
    }

    pub(crate) fn is_host(&self, id: PlayerId) -> bool {
        self.members.iter().any(|m| m.id == id && m.host)
    }

    /// Выбор квеста создателем (пока квест не идёт): есть в данных — квест комнаты; нет — текст создателю.
    pub fn pick(&mut self, id: PlayerId, quest: &str) {
        if !self.is_host(id) {
            return;
        }
        if self.running() {
            self.outbox
                .push((id, ServerMsg::Error("квест уже идёт".into())));
            return;
        }
        // Тот же квест: файл заново не читается, рассылки нет.
        if self.quest.as_deref() == Some(quest) {
            return;
        }
        if (self.quests)(quest).is_none() {
            self.outbox
                .push((id, ServerMsg::Error(format!("нет квеста {quest}"))));
            return;
        }
        for m in &mut self.members {
            m.ready = false;
        }
        self.quest = Some(quest.to_string());
        self.room();
    }

    /// «СТАРТ» создателя — выбранный квест всем в комнате; посреди прохождения — тот же квест заново (`R`).
    pub fn ready(&mut self, id: PlayerId, quest: &str, ready: bool) {
        if !self.running()
            && self.quest.as_deref() == Some(quest)
            && let Some(m) = self.members.iter_mut().find(|m| m.id == id && !m.host)
            && m.ready != ready
        {
            m.ready = ready;
            self.room();
        }
    }

    /// Строка чата комнаты — всем в ней.
    pub fn say(&mut self, id: PlayerId, text: &str) {
        let name = (self.members.iter()).find(|m| m.id == id);
        let Some(name) = name.map(|m| m.name.clone()) else {
            return;
        };
        if let Some(line) = self.chat.say(id, &name, text) {
            let all: Vec<PlayerId> = self.members.iter().map(|m| m.id).collect();
            for p in all {
                self.outbox.push((p, ServerMsg::Chat(line.clone())));
            }
        }
    }

    pub fn watch(&mut self, id: PlayerId, watching: bool) {
        if !self.running() {
            return;
        }
        let Some(m) = (self.members.iter_mut()).find(|m| m.id == id && m.watching != watching)
        else {
            return;
        };
        m.watching = watching;
        if watching && let Some(r) = &mut self.run {
            r.votes.remove(&id);
        }
        self.room();
        if !self.resolve() {
            self.broadcast_screen();
        }
    }

    fn all_ready(&self) -> bool {
        self.members.iter().all(|m| m.host || m.ready || m.still)
    }

    pub fn go(&mut self, id: PlayerId) {
        if !self.is_host(id) {
            return;
        }
        let Some(quest) = self
            .run
            .as_ref()
            .map(|r| r.tq.id.clone())
            .or_else(|| self.quest.clone())
        else {
            self.outbox
                .push((id, ServerMsg::Error("квест не выбран".into())));
            return;
        };
        if !self.running() && !self.all_ready() {
            self.outbox.push((
                id,
                ServerMsg::Error("Ждём готовности всех участников.".into()),
            ));
            return;
        }
        let started = (self.quests)(&quest).and_then(|q| {
            self.runs += 1;
            let seed = self.seed.map_or_else(
                || {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(1, |d| d.subsec_nanos() | 1)
                },
                |s| s.wrapping_add(self.runs),
            );
            MenuTq::start(q, &quest, seed, &self.texts).map(|tq| Run {
                n: self.runs,
                tq,
                votes: BTreeMap::new(),
                rng: mv_core::Rng::new(seed.rotate_left(16) ^ 0x5bd1_e995),
            })
        });
        let Some(run) = started else {
            self.outbox
                .push((id, ServerMsg::Error(format!("квест {quest} не запустился"))));
            return;
        };
        info!(
            "квест: прохождение {} квеста {quest}, игроков {}",
            run.n,
            self.members.len()
        );
        self.quest = Some(quest);
        for m in &mut self.members {
            m.ready = false;
            m.watching = false;
        }
        self.run = Some(run);
        self.room();
        self.broadcast_screen();
    }

    /// Голос игрока за ответ `answer` текущего экрана (серые и чужие номера — мимо); все проголосовали — подсчёт.
    pub fn vote(&mut self, id: PlayerId, answer: i32) {
        if !self.members.iter().any(|m| m.id == id && !m.watching) {
            return;
        }
        let Some(r) = self.run.as_mut() else {
            return;
        };
        if !r.tq.can(answer) {
            return;
        }
        // Тот же голос: прочим рассылать нечего, а голосовавший без ответа не проголосует снова 15 с (`VoteGate`).
        if r.votes.insert(id, answer) == Some(answer) {
            if let Some(s) = self.screen() {
                self.outbox.push((id, ServerMsg::Quest(Box::new(s))));
            }
            return;
        }
        if !self.resolve() {
            self.broadcast_screen();
        }
    }

    /// Подсчёт голосов: решают все в комнате, кроме замолчавших; большинство, при равенстве — случайный из лидеров (в
    /// порядке ответов на экране) генератором прохождения. `true` — ответ применён (экран или итог уже разосланы).
    fn resolve(&mut self) -> bool {
        let Some(r) = self.run.as_mut() else {
            return false;
        };
        if r.votes.is_empty()
            || !self
                .members
                .iter()
                .all(|m| m.watching || m.still || r.votes.contains_key(&m.id))
        {
            return false;
        }
        let mut count: BTreeMap<i32, usize> = BTreeMap::new();
        for m in self.members.iter().filter(|m| !m.watching) {
            if let Some(&a) = r.votes.get(&m.id) {
                *count.entry(a).or_default() += 1;
            }
        }
        let top = count.values().copied().max().unwrap_or(0);
        let leaders: Vec<i32> =
            r.tq.screen
                .answers
                .iter()
                .map(|a| a.id)
                .filter(|id| count.get(id) == Some(&top))
                .collect();
        let Some(&first) = leaders.first() else {
            return false;
        };
        let pick = if leaders.len() > 1 {
            leaders[r.rng.below(leaders.len() as u32) as usize]
        } else {
            first
        };
        if let Some(s) = self.screen() {
            for m in self.members.iter().filter(|m| !m.watching) {
                self.outbox.push((
                    m.id,
                    ServerMsg::TqResult {
                        screen: Box::new(s.clone()),
                        answer: pick,
                    },
                ));
            }
        }
        let r = self.run.as_mut().expect("текущий квест");
        r.votes.clear();
        match r.tq.answer(pick) {
            Some(end) => self.finish(end),
            None => self.broadcast_screen(),
        }
        true
    }

    /// Итог: экран с исходом и `closed` всем в комнате (победа — отметка у каждого клиента), затем комната.
    fn finish(&mut self, end: End) {
        let mut s = self.screen().unwrap_or_default();
        s.outcome = Some(end.code());
        s.answers.clear();
        s.closed = true;
        let n = self.run.as_ref().map_or(0, |r| r.n);
        info!(
            "квест: прохождение {n} кончилось — {end:?}, в комнате {}",
            self.members.len()
        );
        self.run = None;
        for m in &mut self.members {
            m.watching = false;
            self.outbox
                .push((m.id, ServerMsg::Quest(Box::new(s.clone()))));
        }
        self.room();
    }

    fn broadcast_screen(&mut self) {
        let Some(s) = self.screen() else {
            return;
        };
        for m in self.members.iter().filter(|m| !m.watching) {
            self.outbox
                .push((m.id, ServerMsg::Quest(Box::new(s.clone()))));
        }
    }

    /// Комната — каждому в ней.
    fn room(&mut self) {
        if let Some(status) = &self.hub_status {
            let mut s = status.lock().expect("описание комнаты квеста");
            let host = self
                .members
                .iter()
                .find(|m| m.host)
                .map_or("нет ведущего", |m| &m.name);
            s.opened |= !self.members.is_empty();
            s.title = format!(
                "{} · {} · {}",
                self.quest.as_deref().unwrap_or("Выбор квеста"),
                host,
                if self.running() {
                    "идёт"
                } else {
                    "сбор"
                }
            );
            s.players = self.members.iter().map(|m| m.name.clone()).collect();
        }
        let players: Vec<TqMember> = self
            .members
            .iter()
            .map(|m| TqMember {
                ready: m.ready,
                watching: m.watching,
                id: m.id,
                name: m.name.clone(),
                host: m.host,
                face: m.face.clone(),
            })
            .collect();
        let run = self.run.as_ref().map(|r| r.n);
        for m in &self.members {
            self.outbox.push((
                m.id,
                ServerMsg::TqRoom(Box::new(TqRoom {
                    you: m.id,
                    players: players.clone(),
                    quest: self.quest.clone(),
                    run,
                    all_ready: self.all_ready(),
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
    /// Список комнаты и экран квеста: метка — номер прохождения; у экрана после ответа её нет.
    room: Held,
    quest: Held,
    /// Последнее «начать»: чаще [`EVERY`] прохождение не начинается заново.
    go_at: Option<tokio::time::Instant>,
    /// Шагов [`crate::ROOM_STEP`] без единого сообщения.
    still: u32,
}

/// Сообщение, которое уходит не чаще [`EVERY`]: когда и с какой меткой ушло последнее и придержанное новое.
#[derive(Default)]
struct Held {
    at: Option<tokio::time::Instant>,
    mark: Option<Option<u32>>,
    new: Option<ServerMsg>,
}

impl Held {
    /// Когда уходит придержанное.
    fn due(&self) -> Option<tokio::time::Instant> {
        self.new.as_ref()?;
        self.at.map(|t| t + EVERY)
    }

    /// Придержать `msg` с той же меткой, если прошлое ушло только что; иначе — вернуть, пора слать.
    fn hold(&mut self, mark: Option<u32>, msg: ServerMsg) -> Option<ServerMsg> {
        let now = tokio::time::Instant::now();
        if self.mark == Some(mark) && self.at.is_some_and(|t| now < t + EVERY) {
            self.new = Some(msg);
            return None;
        }
        *self = Self {
            at: Some(now),
            mark: Some(mark),
            new: None,
        };
        Some(msg)
    }

    /// Придержанное, которому пора.
    fn ripe(&mut self) -> Option<ServerMsg> {
        let now = tokio::time::Instant::now();
        self.due().filter(|t| *t <= now)?;
        self.at = Some(now);
        self.new.take()
    }
}

/// Сеть сервера комнаты квеста: приём подключений, события — комнате, кадры комнаты — подключениям. Конец — комната
/// закрыта (ушёл создатель).
pub async fn serve_quest(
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
    let creator_by = tokio::time::Instant::now() + room.creator_wait;
    let close = room.close.clone();
    let mut step = tokio::time::interval(crate::ROOM_STEP);
    step.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let held = (conns.values())
            .flat_map(|c| [c.room.due(), c.quest.due()])
            .flatten()
            .min();
        tokio::select! {
            ev = rx.recv() => {
                let Some(ev) = ev else { return Ok(()) };
                on_event(&mut room, &mut conns, ev);
            }
            _ = step.tick(), if !conns.is_empty() => {
                count_silence(&mut room, &mut conns);
            }
            _ = tokio::time::sleep_until(room.empty_until.unwrap_or(creator_by)), if room.empty_until.is_some() => {
                room.closed=true;
            }
            _ = tokio::time::sleep_until(creator_by), if !room.host_seen && !room.closed => {
                room.no_creator();
            }
            _ = tokio::time::sleep_until(held.unwrap_or(creator_by)), if held.is_some() => {
                flush_held(&mut conns);
            }
            // Просьба хаба уступить место — только пустой комнате; занятая доживает до ухода игроков.
            () = close.notified(), if room.empty_until.is_some() => {
                room.closed = true;
            }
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
                room: Held::default(),
                quest: Held::default(),
                go_at: None,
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
            if let ClientMsg::Tq {
                protocol,
                name,
                mods,
                ..
            } = &m
                && conn.player.is_none()
                && let Some(p) = room.named(name)
                && room.fits(*protocol, mods.as_deref()).is_ok()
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
                    ClientMsg::Tq {
                        protocol,
                        name,
                        mods,
                        key,
                        face,
                    },
                ) => match room.join_as(protocol, &name, &face, mods.as_deref(), key) {
                    Ok(p) => {
                        if let Some(conn) = conns.get_mut(&c) {
                            conn.player = Some(p);
                        }
                        if let Some(log) = room.chat.log() {
                            send_conn(conns, c, &log);
                        }
                    }
                    Err(e) => {
                        warn!("квест: отказ подключению {c}: {e}");
                        send_conn(conns, c, &ServerMsg::Error(e));
                        conns.remove(&c);
                    }
                },
                (Some(p), ClientMsg::TqPick(q)) => room.pick(p, &q),
                (Some(p), ClientMsg::TqReady { quest, ready }) => room.ready(p, &quest, ready),
                (Some(p), ClientMsg::TqWatch(w)) => room.watch(p, w),
                (Some(p), ClientMsg::TqGo) => {
                    let now = tokio::time::Instant::now();
                    if conn.go_at.is_none_or(|t| now >= t + EVERY) {
                        conn.go_at = Some(now);
                        room.go(p);
                    }
                }
                (Some(p), ClientMsg::Command(Cmd::QuestVote { id, run, page })) => {
                    if room
                        .run
                        .as_ref()
                        .is_some_and(|r| (r.n, r.tq.screen.page) == (run, page))
                    {
                        room.vote(p, id);
                    }
                }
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
                            "это сервер текстового квеста — входите кнопкой «Мультиплеер» экрана текстовых квестов"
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

/// Придержанным спискам и экранам пора к игрокам.
fn flush_held(conns: &mut BTreeMap<ConnId, Conn>) {
    for c in conns.values_mut() {
        for m in [c.room.ripe(), c.quest.ripe()].into_iter().flatten() {
            if let Ok(buf) = encode(&m) {
                c.tx.send(buf);
            }
        }
    }
}

/// Кадры комнаты — подключениям её игроков; отключаемые — без очереди (запись кончится, связь закроется). Одинаковый у
/// всех кадр лежит в памяти один раз.
fn flush(room: &mut Room, conns: &mut BTreeMap<ConnId, Conn>) {
    let mut last: Option<(ServerMsg, Arc<Vec<u8>>)> = None;
    let mut send = |c: &Conn, msg: ServerMsg| {
        if last.as_ref().is_none_or(|(m, _)| *m != msg) {
            let Ok(buf) = encode(&msg) else {
                return;
            };
            last = Some((msg, Arc::new(buf)));
        }
        if let Some((_, buf)) = &last {
            c.tx.send_shared(buf.clone());
        }
    };
    for (p, msg) in room.outbox.drain(..) {
        for c in conns.values_mut().filter(|c| c.player == Some(p)) {
            let msg = match &msg {
                ServerMsg::TqRoom(r) => c.room.hold(r.run, msg.clone()),
                ServerMsg::Quest(s) if !s.closed => {
                    let msg = c.quest.hold(Some(s.run), msg.clone());
                    // Список прохождения — раньше его первого экрана.
                    if msg.is_some()
                        && let Some(r) = c.room.new.take()
                    {
                        send(c, r);
                    }
                    msg
                }
                // Ответ применён или квест кончился: голоса прежнего экрана уже никому не нужны, следующий идёт сразу.
                ServerMsg::TqResult { .. } | ServerMsg::Quest(_) => {
                    c.quest = Held::default();
                    Some(msg.clone())
                }
                _ => Some(msg.clone()),
            };
            if let Some(msg) = msg {
                send(c, msg);
            }
        }
    }
    for p in room.kick.drain(..) {
        conns.retain(|_, c| c.player != Some(p));
    }
}

/// Данные квестов установки: пакеты и `Lang.dat` с модами — квесты записей `ML.LoadQuest` и тексты режима «из меню».
pub struct QuestData {
    pub vfs: mv_data::Vfs,
    pub cfg: mv_data::cfg::Cfg,
}

impl QuestData {
    pub fn open(game: &std::path::Path, lang: &str) -> anyhow::Result<Self> {
        let inst = mv_data::Install::open(game, lang)?;
        Ok(Self {
            vfs: mv_data::Vfs::open_game(game, lang)?,
            cfg: mv_data::cfg::Cfg::load(&inst)?,
        })
    }

    /// Те же данные у всех комнат одного набора модов ([`crate::shared`]).
    pub fn shared(game: &std::path::Path, lang: &str) -> anyhow::Result<Arc<Self>> {
        static OPEN: crate::shared::Shared<QuestData> = crate::shared::Shared::new();
        OPEN.get(game, lang, || Self::open(game, lang))
    }

    /// Квест записи `id`: файл по ключу `PlanetQuest.PlanetQuest.<id>`, разобранный.
    pub fn quest(&self, id: &str) -> Option<Arc<mv_tq::Quest>> {
        let path = crate::menu_tq::quest_path(&self.cfg, id)?;
        let bytes = self.vfs.read(&path).ok()?;
        mv_tq::Quest::parse(&bytes).ok().map(Arc::new)
    }

    /// Комната на этих данных.
    pub fn room(self, mods: Option<Vec<String>>, key: Option<u64>, seed: Option<u32>) -> Room {
        Arc::new(self).room_of(mods, key, seed)
    }

    /// Комната на общих данных ([`Self::shared`]).
    pub fn room_of(
        self: Arc<Self>,
        mods: Option<Vec<String>>,
        key: Option<u64>,
        seed: Option<u32>,
    ) -> Room {
        let texts = MenuTexts::from_lang(&self.cfg.lang);
        Room::new(RoomOpts {
            quests: Box::new(move |id: &str| self.quest(id)),
            texts,
            mods,
            key,
            seed,
        })
    }
}

/// Свой сервер комнаты квеста у создавшего — в своём потоке. Порт занят сразу; при удалении сервер останавливается,
/// подключения закрываются (у прочих игроков — «связь потеряна»).
pub struct QuestHost {
    pub port: u16,
    /// Ключ создателя: вход с ним — создатель.
    pub key: u64,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl QuestHost {
    pub fn start(
        game: PathBuf,
        lang: String,
        bind: std::net::IpAddr,
        port: u16,
        mods: Option<Vec<String>>,
    ) -> anyhow::Result<Self> {
        let data = QuestData::open(&game, &lang).context("квест: данные игры")?;
        let std_l = std::net::TcpListener::bind((bind, port))
            .with_context(|| format!("квест: порт {port} занят"))?;
        std_l.set_nonblocking(true)?;
        let port = std_l.local_addr()?.port();
        let key = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(7, |d| d.as_nanos() as u64)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            | 1;
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("mv-quest".into())
            .spawn(move || {
                let room = data.room(mods, Some(key), None);
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(r) => r,
                    Err(e) => {
                        warn!("квест: {e}");
                        return;
                    }
                };
                rt.block_on(async move {
                    let listener = match TcpListener::from_std(std_l) {
                        Ok(l) => l,
                        Err(e) => {
                            warn!("квест: {e}");
                            return;
                        }
                    };
                    info!("квест: свой сервер на порту {port}");
                    tokio::select! {
                        r = serve_quest(listener, room) => {
                            if let Err(e) = r {
                                warn!("квест: {e:#}");
                            }
                        }
                        _ = stop_rx => info!("квест: сервер остановлен"),
                    }
                });
            })
            .context("квест: поток")?;
        Ok(Self {
            port,
            key,
            stop: Some(stop_tx),
            thread: Some(thread),
        })
    }
}

impl Drop for QuestHost {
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
