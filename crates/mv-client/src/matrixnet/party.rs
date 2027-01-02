use super::kit::{Kit, MapInfo};
use super::lobby::Lobby;
use super::wire::{self, Rules};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Сколько хозяин комнаты ждёт всех людей боя; дальше — бой с пришедшими (хост прямого боя ждал гостей 180 с).
pub const WAIT_ALL: Duration = Duration::from_secs(150);
/// Сколько комната может не начинаться, пока клиент не сдастся (владелец — после [`WAIT_ALL`] и попыток начать).
pub const GIVE_UP: Duration = Duration::from_secs(240);
/// Не чаще раза в столько — одна и та же команда комнате.
pub const RETRY: Duration = Duration::from_secs(3);
pub const MEASURE: Duration = Duration::from_millis(2500);

/// Что вышло из шага.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ev {
    /// Матч начался: ключи входа движку (без `-outdir`: папку даёт запуск боя).
    Launch {
        args: Vec<String>,
        humans: Option<u8>,
    },
    /// Боя через сервер не будет — почему.
    Failed(String),
}

/// Раскладка людей боя партии по сторонам карты: у каждого из `players` игроков боя по порядку (владелец —
/// первым) — сторона или `None` (места нет — смотрит бой зрителем). Кооператив — все на стороне 1, не больше
/// [`wire::SEATS_PER_SIDE`]. PvP — стороны карты `sides` перемешаны зерном боя `seed`, игроки кроме владельца — тоже;
/// j-й по этому порядку садится на сторону `j mod число сторон`: сверх числа сторон — на уже занятые (совместное
/// управление), пока на стороне есть место. Одинаково у всех клиентов боя.
pub fn battle_plan(sides: &[i32], players: usize, pvp: bool, seed: u32) -> Vec<Option<i32>> {
    let cap = wire::SEATS_PER_SIDE;
    if !pvp {
        return (0..players).map(|i| (i < cap).then_some(1)).collect();
    }
    let mut ss: Vec<i32> = Vec::new();
    for &x in sides {
        if x >= 1 && !ss.contains(&x) {
            ss.push(x);
        }
    }
    if ss.is_empty() {
        ss = vec![1, 2];
    }
    // SplitMix64 от зерна боя: свой, без общего ГПСЧ.
    let mut st = u64::from(seed);
    let mut below = |n: usize| -> usize {
        st = st.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = st;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n as u64) as usize
    };
    for i in (1..ss.len()).rev() {
        let j = below(i + 1);
        ss.swap(i, j);
    }
    let mut order: Vec<usize> = (1..players).collect();
    for i in (1..order.len()).rev() {
        let j = below(i + 1);
        order.swap(i, j);
    }
    if players > 0 {
        order.insert(0, 0);
    }
    let mut out = vec![None; players];
    for (j, &i) in order.iter().enumerate() {
        if j < ss.len() * cap {
            out[i] = Some(ss[j % ss.len()]);
        }
    }
    out
}

/// Комната боя партии.
pub struct PartyRoom {
    pub lobby: Lobby,
    /// Владелец боя: создаёт комнату и начинает.
    owner: bool,
    room: String,
    pass: String,
    map: MapInfo,
    created: bool,
    entered: bool,
    launched: bool,
    /// Ждать всех перестали: мест стороны 1 — сколько пришло.
    shrink: Option<usize>,
    /// PvP: мест людей по сторонам и своя сторона (`None` — зритель).
    pvp: bool,
    want: BTreeMap<i32, usize>,
    my_side: Option<i32>,
    /// Когда какая команда ушла последней.
    sent: BTreeMap<String, Instant>,
    since: Instant,
    /// Сколько людей собралось готовыми и когда ([`MEASURE`]).
    gathered: Option<(usize, Instant)>,
}

impl PartyRoom {
    /// Комната боя `net` на карте `map_file` комплекта `kit`; `owner` — этот игрок владелец боя, `me` — его место в
    /// `net.players`.
    pub fn new(
        kit: &Kit,
        name: &str,
        net: &mv_proto::RobotNet,
        owner: bool,
        map_file: &str,
        me: usize,
        now: Instant,
    ) -> Result<Self, String> {
        let (host, port) = wire::server_addr(&net.matrixnet)
            .ok_or_else(|| format!("неверный адрес сервера MatrixNet «{}»", net.matrixnet))?;
        let map = kit
            .map(map_file)
            .cloned()
            .ok_or_else(|| format!("карты {map_file} нет в комплекте MatrixNet"))?;
        let mut lobby = Lobby::server(name, &kit.stamp, &host, port);
        lobby.known_maps = kit.maps.clone();
        lobby.kit_root = kit.root.clone();
        let plan = battle_plan(&map.sides, net.players.len(), net.pvp, net.seed);
        let mut room = Self::with_lobby(
            lobby,
            owner,
            net.players.len(),
            &net.room,
            &net.pass,
            map,
            now,
        );
        room.set_plan(&plan, me, net.pvp);
        Ok(room)
    }

    /// Раскладка [`battle_plan`] и своё место `me` в ней.
    fn set_plan(&mut self, plan: &[Option<i32>], me: usize, pvp: bool) {
        self.pvp = pvp;
        self.want.clear();
        for s in plan.iter().flatten() {
            *self.want.entry(*s).or_default() += 1;
        }
        if self.want.is_empty() {
            self.want.insert(1, 1);
        }
        self.my_side = plan.get(me).copied().flatten();
        // Владелец бьётся всегда (он первым в раскладке).
        if self.owner && self.my_side.is_none() {
            self.my_side = Some(1);
        }
    }

    /// Этот игрок смотрит бой зрителем: места на сторонах ему не хватило.
    pub fn spectator(&self) -> bool {
        self.my_side.is_none()
    }

    fn with_lobby(
        lobby: Lobby,
        owner: bool,
        players: usize,
        room: &str,
        pass: &str,
        map: MapInfo,
        now: Instant,
    ) -> Self {
        Self {
            lobby,
            owner,
            room: wire::sanitize(room),
            pass: wire::sanitize(pass),
            map,
            created: false,
            entered: false,
            launched: false,
            shrink: None,
            pvp: false,
            want: [(1, players.clamp(1, wire::SEATS_PER_SIDE))].into(),
            my_side: Some(1),
            sent: BTreeMap::new(),
            since: now,
            gathered: None,
        }
    }

    /// Обмен с сервером и шаг комнаты.
    pub fn tick(&mut self, now: Instant) -> Option<Ev> {
        self.lobby.pump();
        let ev = self.step(now);
        // Команды шага — сразу, не следующим кадром.
        self.lobby.pump();
        ev
    }

    /// Шаг без сети: строки сервера уже разобраны лобби, исходящие копятся в [`Lobby::out`].
    fn step(&mut self, now: Instant) -> Option<Ev> {
        if self.launched {
            return None;
        }
        if let Some(a) = self.lobby.launch.take() {
            if a.spectate && !self.spectator() {
                return Some(Ev::Failed("бой в комнате начался без вас".into()));
            }
            self.launched = true;
            return Some(Ev::Launch {
                args: without_outdir(a.args),
                humans: if self.pvp || self.spectator() {
                    None
                } else {
                    a.side_one_humans
                },
            });
        }
        if let Some(why) = self.lobby.gone.clone() {
            return Some(Ev::Failed(why));
        }
        if let Some(n) = self.lobby.notices.first() {
            return Some(Ev::Failed(n.replace('\n', " ")));
        }
        if self.lobby.need_pass.is_some() {
            return Some(Ev::Failed("комната боя не приняла пароль".into()));
        }
        if self.lobby.watch_offer.is_some() {
            return Some(Ev::Failed("бой в комнате начался без вас".into()));
        }
        if now.duration_since(self.since) > GIVE_UP {
            return Some(Ev::Failed(format!(
                "комната боя на сервере MatrixNet не собралась за {} с",
                GIVE_UP.as_secs()
            )));
        }
        if self.lobby.started {
            return None;
        }
        if self.lobby.in_room {
            self.in_room(now);
        } else {
            self.find_room();
        }
        None
    }

    /// До комнаты: владелец создаёт её, когда сервер ответил на приветствие; гость входит, когда она есть в списке.
    fn find_room(&mut self) {
        let l = &mut self.lobby;
        if l.server_name.is_empty() {
            return;
        }
        if self.owner {
            if !self.created {
                l.create(&self.room, &self.map, &self.pass, &Rules::default(), false);
                self.created = true;
            }
        } else if !self.entered
            && let Some(id) = l.rooms.iter().find(|r| r.title == self.room).map(|r| r.id)
        {
            // Без места — зрителем по своему выбору: бой ему запустится сам.
            l.enter_room(id, self.my_side.is_none(), &self.pass);
            self.entered = true;
        }
    }

    /// Команда `tag` ушла меньше [`RETRY`] назад.
    fn fresh(&self, tag: &str, now: Instant) -> bool {
        self.sent
            .get(tag)
            .is_some_and(|t| now.duration_since(*t) < RETRY)
    }

    fn mark(&mut self, tag: impl Into<String>, now: Instant) {
        self.sent.insert(tag.into(), now);
    }

    /// В комнате: места и ИИ (владелец), своё место за стороной 1, «готов», начало (владелец).
    fn in_room(&mut self, now: Instant) {
        // Зритель только смотрит: мест не берёт, готовности не жмёт.
        let Some(my_side) = self.my_side else {
            return;
        };
        let slots = self.lobby.state.slots.clone();
        let present = slots.iter().filter(|s| s.kind == 'P').count();
        // Владелец боя пропал — комнату сервер отдал гостю: ждать всех дольше некому, кроме него.
        let owner = self.owner || self.lobby.owner;
        if owner
            && now.duration_since(self.since) > WAIT_ALL
            && self.shrink.is_none_or(|n| n > present.max(1))
        {
            self.shrink = Some(present.max(1));
            self.gathered = None;
            self.sent.remove("seats1");
        }
        // Мест людей по сторонам; ждать перестали — в кооперативе сколько пришло, в PvP — кто уже сидит (сторона без
        // людей отходит ИИ).
        let want: BTreeMap<i32, usize> = match (self.shrink, self.pvp) {
            (None, _) => self.want.clone(),
            (Some(n), false) => [(1, n)].into(),
            (Some(_), true) => {
                let mut m = BTreeMap::new();
                for s in slots.iter().filter(|s| s.kind == 'P') {
                    *m.entry(s.side).or_default() += 1;
                }
                if m.is_empty() {
                    m.insert(my_side, 1);
                }
                m
            }
        };
        let total: usize = want
            .values()
            .map(|&n| n.clamp(1, wire::SEATS_PER_SIDE))
            .sum();
        if self.lobby.owner {
            for (&side, &n) in &want {
                let n = n.clamp(1, wire::SEATS_PER_SIDE);
                if slots.iter().filter(|s| s.side == side).count() != n {
                    let tag = format!("seats{side}");
                    if !self.fresh(&tag, now) {
                        self.lobby.seats(side, n);
                        self.mark(tag, now);
                    }
                    return;
                }
            }
            let mut sides: Vec<i32> = slots
                .iter()
                .map(|s| s.side)
                .filter(|s| !want.contains_key(s))
                .collect();
            sides.sort_unstable();
            sides.dedup();
            let mut open = false;
            for side in sides {
                if let Some(i) = slots.iter().position(|s| s.side == side && s.kind == 'O') {
                    open = true;
                    let tag = format!("ai{side}");
                    if !self.fresh(&tag, now) {
                        self.lobby.ai(i);
                        self.mark(tag, now);
                    }
                }
            }
            if open {
                return;
            }
        }
        // Вошедший раньше, чем владелец добавил места, стоит зрителем: садится, как только на его стороне откроется
        // место.
        let mine = self.lobby.my_slot.and_then(|i| slots.get(i));
        let Some(mine) = mine.filter(|m| m.side == my_side) else {
            if let Some(i) = slots
                .iter()
                .position(|s| s.side == my_side && s.kind == 'O')
                && !self.fresh("sit", now)
            {
                self.lobby.sit(i);
                self.mark("sit", now);
            } else if self.pvp
                && !self.lobby.owner
                && mine.is_some()
                && !slots.iter().any(|s| s.side == my_side && s.kind == 'O')
                && !self.fresh("stand", now)
            {
                // Две занятые стороны могут ждать друг друга. Гость освобождает чужое
                // место, а на своё садится по следующему STATE, как и вошедший зрителем.
                self.lobby.spectate(true);
                self.mark("stand", now);
            }
            return;
        };
        if !mine.ready {
            if self.lobby.can_ready() && !self.fresh("ready", now) {
                self.lobby.set_ready(true);
                self.mark("ready", now);
            }
            return;
        }
        if !self.lobby.owner || self.fresh("go", now) {
            return;
        }
        let people: Vec<_> = slots.iter().filter(|s| s.kind == 'P').collect();
        let all_ready = people.iter().all(|s| s.ready && want.contains_key(&s.side));
        if people.len() < total || !all_ready {
            self.gathered = None;
            return;
        }
        let at = match self.gathered {
            Some((n, at)) if n == people.len() => at,
            _ => now,
        };
        self.gathered = Some((people.len(), at));
        if now.duration_since(at) >= MEASURE {
            self.lobby.go();
            self.mark("go", now);
        }
    }
}

/// Ключи входа без `-outdir <папка>` (папку журналов боя даёт запуск боя партии).
fn without_outdir(args: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "-outdir" {
            it.next();
        } else {
            out.push(a);
        }
    }
    out
}
