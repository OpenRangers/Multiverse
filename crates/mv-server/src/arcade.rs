use mv_arcade::battle::{Battle, Carry, Input};
use mv_arcade::map::Map;
use mv_arcade::party::{Entry, Foe};
use mv_arcade::weapon::{FIRST_ITEM, Slot};
use mv_proto::{
    ArcadeArms, ArcadeCarry, ArcadeCheat, ArcadeEnd, ArcadeInput, ArcadeShip, ArcadeStart, PlayerId,
};
use mv_world::World;
use mv_world::arcade::{ArcadeCall, ArcadeResult};
use std::collections::{BTreeMap, BTreeSet};

/// Предел тактов боя (≈ 10 минут при 20 мс) — бой без итога кончается сам.
pub const MAX_TICKS: u32 = 30_000;

/// Данные игры для боя: пакеты и таблица ключей ресурсов (`CacheData`) — путь файла карты арены по ключу.
pub struct ArcadeData {
    pub vfs: mv_data::Vfs,
    pub cfg: mv_data::cfg::Cfg,
}

impl ArcadeData {
    pub fn open(game: &std::path::Path, lang: &str) -> anyhow::Result<Self> {
        let inst = mv_data::Install::open(game, lang)?;
        Ok(Self {
            vfs: mv_data::Vfs::open_game(game, lang)?,
            cfg: mv_data::cfg::Cfg::load(&inst)?,
        })
    }

    /// Кадров анимации `.gai`: по имени графики (`Ruins.Keller`, параметр `Image`) или по ключу ресурсов
    /// (`Bm.Ruins.Keller_Out`); нет — 1.
    pub fn frames(&self, name: &str) -> u32 {
        let path =
            mv_data::cfg::resolve_graphic_param(&self.cfg.main, &self.cfg.cache, name, "Image")
                .and_then(|r| r.vfs_path())
                .or_else(|| mv_data::cfg::resolve_key(&self.cfg.cache, name));
        path.and_then(|p| self.vfs.read(&p).ok())
            .and_then(|d| {
                mv_media::gai::Gai::parse(&d)
                    .ok()
                    .map(|g| g.frames() as u32)
            })
            .unwrap_or(1)
            .max(1)
    }

    /// Путь файла карты арены: `….map` — как есть, иначе ключ ресурсов (`ABMap.map_3`).
    pub fn map_file(&self, key: &str) -> Option<String> {
        if key.to_ascii_lowercase().ends_with(".map") {
            return Some(key.to_string());
        }
        mv_data::cfg::resolve_key(&self.cfg.cache, key)
    }
}

/// Идущий бой.
pub struct Live {
    pub call: ArcadeCall,
    pub start: ArcadeStart,
    pub battle: Battle,
    /// Ждём первого кадра у участников, как на арене.
    pub(crate) loading: BTreeSet<PlayerId>,
    pub(crate) loaded_by: tokio::time::Instant,
    /// Номер следующего такта.
    pub step: u32,
    /// Последний применённый ввод участника и вводы, пришедшие к будущим тактам.
    pub last: BTreeMap<PlayerId, ArcadeInput>,
    pub queued: BTreeMap<PlayerId, Vec<(u32, ArcadeInput)>>,
    /// Разговор Келлера открыт (бой ждёт его конца).
    pub keller_talk_open: bool,
    /// Кому открыт разговор Келлера: хозяин боя, а без него — наследник ([`Live::keller_heir`]).
    pub(crate) keller_asker: PlayerId,
    /// Погибшие противники — номера в описании по порядку гибели (в одном такте — по порядку описания), W38.
    pub died: Vec<usize>,
    /// Гибель Келлера уже передана миру.
    pub keller_done: bool,
    keller_rewarded: Option<usize>,
    /// Экран корабля открыт у участника: бой ждёт.
    pub ship_open: BTreeSet<PlayerId>,
    /// Вопрос о выходе открыт у участника — см. [`Live::asked`].
    pub(crate) asking: BTreeSet<PlayerId>,
    pub(crate) disconnected: BTreeSet<PlayerId>,
    /// Участники, чей корабль погиб в сутках мира, пока шёл бой: из него они вышли.
    fallen: BTreeSet<PlayerId>,
    /// Погибшие, которые смотрят бой партии. Прочим вне боя он не показан: у них идёт основная игра.
    pub(crate) watch: Vec<PlayerId>,
    /// Отошли от игры: после победы бой заканчивает другой.
    pub(crate) away: BTreeSet<PlayerId>,
    /// После победы: выводящий, о котором уже сказано игрокам, и вышел ли он.
    pub(crate) leader_told: Option<PlayerId>,
    /// Предпросмотр наград, который участник уже получил.
    pub(crate) loot_told: BTreeMap<PlayerId, Vec<Option<String>>>,
    left: bool,
    /// Победы идут в счёт «чёрной дырой» ([`World::arcade_in_hole`]).
    pub(crate) in_hole: bool,
    /// Выброшенное на экранах корабля и кем: номера на арене — после куч узла ([`ArcadeStart::pickups`]).
    thrown: Vec<(PlayerId, mv_world::GearItem)>,
    /// Подобранное, что уже в трюмах мира.
    given: BTreeSet<usize>,
    /// Корпуса мира до боя у открывавших экран корабля: он пишет в мир прочность из боя.
    hulls: Vec<(mv_world::ShipId, u32, i32)>,
    /// Корпуса участников на входе в бой — см. [`Live::world_hp`].
    hull_in: BTreeMap<PlayerId, HullIn>,
    /// Владелец в гипере, когда бой начался ([`ArcadeResult::hyper`]).
    hyper: Option<bool>,
    /// Награды выданы при победе: погибших и меток к тому такту ([`ArcadeResult::looted`]).
    looted: Option<(usize, usize)>,
}

/// Корпус участника: номер предмета, прочность на входе в бой, прочность в мире при последней записи и сколько её
/// прибавили или убавили сутки мира.
#[derive(Clone, Copy)]
struct HullIn {
    id: u32,
    start: i32,
    world: i32,
    drift: i32,
    /// Сутки мира при последней записи.
    day: u32,
}

/// Куча минералов узла — как предмет мира.
fn heap_item(heap: &mv_proto::ItemInfo) -> mv_world::GearItem {
    mv_world::GearItem {
        kind: heap.kind,
        size: heap.size,
        price: heap.price.try_into().unwrap_or(i32::MAX),
        owner: heap.maker,
        ..Default::default()
    }
}

fn ship_desc(f: &Foe) -> ArcadeShip {
    ArcadeShip {
        image: f.image.clone(),
        hp: f.hp,
        max_hp: f.max_hp,
        size: f.size,
        speed: f.speed,
        turn: f.turn,
        weapons: f.weapons.clone(),
        damage: f.damage,
        team: f.team,
        label: f.label.clone(),
        keller: f.keller,
        mods: f.mods,
        droids: f.droids,
        object_seed: f.object_seed,
        free: 0,
        hook: 0,
        second: f.second,
        carry: f.carry.as_ref().map(carry_out),
        places: f.places.clone(),
    }
}

/// Корабль игрока между боями одного перелёта: в описание боя и обратно.
fn carry_out(c: &Carry) -> ArcadeCarry {
    let slots = c.slots.iter();
    ArcadeCarry {
        slots: slots
            .map(|s| (s.kind, s.energy, s.last.unwrap_or(0)))
            .collect(),
        cur: c.cur.map(|k| k.map(|k| k as u8)),
        last_fired: c.last_fired.map(|(k, t)| (k as u8, t)),
        bonus: c.bonus,
        reveal: c.reveal,
        fired: c.fired,
    }
}

/// Корабль `ship` при открытии аркады: полная энергия — один раз, у орудий, что стоят сейчас.
pub fn carry_open(w: &World, ship: mv_world::ShipId) -> Option<ArcadeCarry> {
    let g = w.arcade_ship(ship)?;
    Some(carry_out(&Carry::open(&g.weapons, g.second, &g.places)))
}

/// Орудия корабля `ship` на карте перелёта: заряд и выбор — из `c`, группы и гнёзда корпуса — из самих орудий.
fn carry_now(w: &World, ship: mv_world::ShipId, c: &ArcadeCarry) -> Carry {
    let mut own = carry_in(c);
    if let Some(g) = w.arcade_ship(ship) {
        let world = Slot::series(&g.weapons, g.second, &g.places);
        for (s, now) in own.slots.iter_mut().zip(world) {
            (s.group2, s.place) = (now.group2, now.place);
        }
    }
    own
}

/// Выбор и перенос орудия на карте перелёта: действуют в следующем бою, группа пишется в само
/// орудие, как в бою.
pub fn carry_choose(
    w: &mut World,
    ship: mv_world::ShipId,
    c: &mut ArcadeCarry,
    select: Option<u8>,
    swap: Option<u8>,
) {
    let mut own = carry_now(w, ship, c);
    own.choose(select, swap);
    if swap.is_some() {
        w.arcade_groups(ship, own.groups());
    }
    *c = carry_out(&own);
}

/// Панель оружия и бонусы карты перелёта.
pub fn carry_panel(
    w: &World,
    ship: mv_world::ShipId,
    c: &ArcadeCarry,
    trip: u32,
    tick: u32,
) -> mv_proto::TransitPanel {
    let own = carry_now(w, ship, c);
    mv_proto::TransitPanel {
        trip,
        guns: (own.slots.iter())
            .map(|s| mv_proto::TransitGun {
                kind: s.kind,
                place: s.place,
                energy: s.energy,
                second: s.group2,
            })
            .collect(),
        cur: c.cur,
        bonus: c.bonus,
        tick,
    }
}

/// Экран корабля на карте перелёта закрыт: орудия заново — у нового орудия энергия 0.
pub fn carry_rearm(w: &World, ship: mv_world::ShipId, c: &mut ArcadeCarry) {
    if let Some(g) = w.arcade_ship(ship) {
        let mut own = carry_in(c);
        // В описании групп нет: они в самих орудиях, а гнёзда всё равно собираются заново.
        own.rearm(&g.weapons, g.second, &g.places);
        *c = carry_out(&own);
    }
}

fn carry_in(c: &ArcadeCarry) -> Carry {
    let slots = c.slots.iter();
    Carry {
        slots: slots
            .map(|&(kind, energy, last)| Slot {
                energy,
                last: Some(last),
                ..Slot::new(FIRST_ITEM + kind.min(17), false)
            })
            .collect(),
        cur: c.cur.map(|k| k.map(usize::from)),
        last_fired: c.last_fired.map(|(k, t)| (usize::from(k), t)),
        bonus: c.bonus,
        reveal: c.reveal,
        fired: c.fired,
    }
}

/// Корабль боя по описанию протокола (обратное к `ship_desc`) — так же собирает бой клиент.
pub fn foe_of(s: &ArcadeShip) -> Foe {
    Foe {
        image: s.image.clone(),
        hp: s.hp,
        max_hp: s.max_hp,
        size: s.size,
        speed: s.speed,
        turn: s.turn,
        weapons: s.weapons.clone(),
        damage: s.damage,
        team: s.team,
        label: s.label.clone(),
        keller: s.keller,
        mods: s.mods,
        droids: s.droids,
        object_seed: s.object_seed,
        second: s.second,
        places: s.places.clone(),
        carry: s.carry.as_ref().map(carry_in),
    }
}

/// Прочность объекта боя (снятый — 0).
fn foe_hp(b: &Battle, id: u32) -> i32 {
    b.objs
        .iter()
        .find(|o| o.id == id)
        .map_or(0, |o| if o.removed { 0 } else { o.hp })
}

/// Ввод протокола → ввод такта `mv_arcade`.
pub fn input_of(i: &ArcadeInput) -> Input {
    Input {
        forward: i.forward,
        back: i.back,
        left: i.left,
        right: i.right,
        fire1: i.fire1,
        fire2: i.fire2,
        select: i.select,
        swap_group: i.swap_group,
        autopilot: i.autopilot,
        pause: i.pause,
        keller: i.keller,
        rearm: (i.rearm.filter(ArcadeArms::has_guns)).map(|a| {
            let count = a.count.min(5);
            (count, a.kinds, a.second, a.places)
        }),
        hold: i
            .rearm
            .and_then(|a| a.hold)
            .map(|[free, hook]| mv_arcade::pickup::Hold { free, hook }),
        quit: i.quit,
        take_near: i.take_near,
        take: i.take,
        cheat: i.cheat.map(|c| mv_arcade::battle::Cheat {
            boom: c.boom,
            god: c.god,
            ammo: c.ammo,
        }),
    }
}

/// Бой по описанию: карта из байтов файла арены, затем `Battle::party` — одинаково у сервера и клиента.
pub fn build(map: Map, s: &ArcadeStart) -> Battle {
    let foes: Vec<Foe> = s.foes.iter().map(foe_of).collect();
    let partners: Vec<_> = s.partners.iter().map(foe_of).collect();
    let mut b = Battle::party_mode(map, s.seed, &foe_of(&s.player), &foes, &partners, s.versus);
    b.tick = s.tick0;
    b.keller_factor = s.keller_factor;
    b.hard_factor = s.hard_factor;
    b.field.near = s.take_near;
    b.field.reach = s.take_reach;
    b.field.holds = std::iter::once(&s.player)
        .chain(&s.partners)
        .map(|p| mv_arcade::pickup::Hold {
            free: p.free,
            hook: p.hook,
        })
        .collect();
    b.scatter(s.pickups.iter().map(|p| (p.kind, p.size, p.price)));
    // Келлер: объект — по месту в списке противников.
    if let Some(k) = s.keller
        && let Some(i) = s.foes.iter().position(|f| f.keller)
        && let Some(&id) = b.foe_ids.get(i)
    {
        b.keller = Some(mv_arcade::keller::KellerFight::new(
            id,
            [k.frames, k.part_frames, k.out_frames],
            k.leaving,
        ));
    }
    b
}

fn player_ship(w: &World, id: mv_world::ShipId) -> ArcadeShip {
    let ship = w.arcade_ship(id).unwrap_or_default();
    let hold = w.arcade_hold(id);
    let image = w
        .ships
        .get(&id)
        .map(|s| s.graph.clone())
        .unwrap_or_default();
    ArcadeShip {
        image,
        hp: ship.hp,
        max_hp: ship.max_hp,
        size: ship.size,
        // Предел скорости игрока — 11, поворот — как в меню.
        speed: 11.0,
        turn: 0.0,
        weapons: ship.weapons,
        second: ship.second,
        places: ship.places,
        // Отладочный множитель урона партии: урон корабля игрока ×K, у клиентов тот же — бой не
        // расходится.
        damage: f64::from(w.dev_damage.max(1)),
        mods: Some(w.player_mods(id)),
        droids: w.arcade_droids(id),
        free: hold.free,
        hook: hold.hook,
        ..ArcadeShip::default()
    }
}

/// Порядок участников задаёт сервер. Уже занятые боем сюда не передаются.
pub fn add_partners(w: &World, start: &mut ArcadeStart, online: &[PlayerId]) {
    for &p in online {
        let Some(player) = w.players.get(&p) else {
            continue;
        };
        if !start.participants.contains(&p)
            && player.dead.is_none()
            && w.ships.get(&player.ship).is_some_and(|s| !s.ai.in_prison)
            && w.arcade_ship(player.ship).is_some()
        {
            start.participants.push(p);
            start.partners.push(player_ship(w, player.ship));
        }
    }
}

/// После набора участников — событие 55 каждому новому кораблю, затем множители в описание боя.
/// В старом гипере корабль владельца создан при входе на карту, остальные — при первом участии в перелёте.
pub(super) fn start_events(w: &mut World, start: &mut ArcadeStart) {
    for p in &start.participants {
        if let Some(id) = w.players.get(p).map(|player| player.ship)
            && !w.ai.ab.player_mods.contains_key(&id)
        {
            w.arcade_start_event(id);
        }
    }
    let ships = std::iter::once(&mut start.player).chain(&mut start.partners);
    for (p, ship) in start.participants.iter().zip(ships) {
        if let Some(player) = w.players.get(p) {
            ship.mods = Some(w.player_mods(player.ship));
        }
    }
}

/// Вводы по местам в описании боя. Клиент повторяет тот же порядок при пересборке.
pub fn inputs_of(start: &ArcadeStart, inputs: &[(PlayerId, ArcadeInput)]) -> Vec<Input> {
    start
        .participants
        .iter()
        .map(|p| {
            inputs
                .iter()
                .find(|x| x.0 == *p)
                .map(|x| input_of(&x.1))
                .unwrap_or_default()
        })
        .collect()
}

/// Описание боя по заявке `call`: узел старта карты перелёта (у дыры и заказа — единственный), его
/// противники и арена (у дыры — карта дыры, если задана); корабль владельца из мира. `None` — нет карты арены.
pub fn describe(
    w: &World,
    data: &ArcadeData,
    call: &ArcadeCall,
    id: u32,
    owner: PlayerId,
    tick_ms: u32,
    hash_every: u32,
) -> Option<(ArcadeStart, Map)> {
    let input = w.arcade_input(call.owner);
    let m = mv_arcade::party::transit(&call.entry, &input, call.seed);
    describe_at(
        w,
        data,
        call,
        (id, owner),
        (tick_ms, hash_every),
        &m,
        m.start,
    )
}

pub(crate) fn describe_at(
    w: &World,
    data: &ArcadeData,
    call: &ArcadeCall,
    (id, owner): (u32, PlayerId),
    (tick_ms, hash_every): (u32, u32),
    m: &mv_arcade::party::TransitMap,
    at: usize,
) -> Option<(ArcadeStart, Map)> {
    let node = m.nodes.get(at)?;
    let key = match &call.entry {
        Entry::Hole { map, .. } if !map.is_empty() => map.clone(),
        _ => node.arena.clone(),
    };
    let map_file = data.map_file(&key)?;
    let map = Map::parse(&data.vfs.read(&map_file).ok()?).ok()?;
    let mut player = player_ship(w, call.owner);
    player.object_seed = Some(m.player_seed);
    let keller = node.foes.iter().any(|f| f.keller);
    let (keller_factor, hard_factor) = w.arcade_damage(call, keller);
    let entry = match call.entry {
        Entry::Hole { .. } => 0,
        Entry::Order { .. } => 1,
        Entry::OldHyper { .. } => 2,
    };
    Some((
        ArcadeStart {
            battle: id,
            owner,
            participants: vec![owner],
            partners: Vec::new(),
            versus: false,
            entry,
            map_file,
            map: key,
            seed: m.rng,
            exit_kinds: [0, 1, 2].map(|number| m.exit_kind(at, number)),
            // Перенос из прошлого боя перелёта ставит `Party::launch_arcade`.
            tick0: 0,
            bg: m.bg.clone(),
            player,
            foes: node.foes.iter().map(ship_desc).collect(),
            take_near: w.rules.balance.arena.take_near,
            take_reach: w.rules.balance.arena.take_reach,
            pickups: node
                .minerals
                .iter()
                .map(|&mass| {
                    let item = w.arcade_minerals(mass);
                    mv_proto::ItemInfo {
                        kind: item.kind,
                        size: item.size,
                        maker: item.owner,
                        price: item.price.max(0) as u32,
                        ..Default::default()
                    }
                })
                .collect(),
            tick_ms,
            hash_every,
            keller_factor,
            hard_factor,
            keller: keller.then(|| mv_proto::ArcadeKeller {
                frames: data.frames("Ruins.Keller"),
                part_frames: data.frames("Ruins.Keller_P1"),
                out_frames: data.frames("Bm.Ruins.Keller_Out"),
                leaving: w.ai.boss_turns.get(4).copied().unwrap_or(0) != 0,
            }),
        },
        map,
    ))
}

/// Ввод участника на такт из пришедших к нему `due` (по порядку прихода) и прежнего `last`: зажатые клавиши — из
/// последнего пришедшего (не пришло ничего — прежние); разовые команды — по всем пришедшим: автопилот, пауза и выход из
/// боя арены — «или», выбор орудия и перенос группы — последний заданный. Не пришло ничего — разовых нет (они
/// срабатывают один раз).
pub fn merge(last: ArcadeInput, due: &[ArcadeInput]) -> ArcadeInput {
    let mut i = ArcadeInput {
        select: None,
        swap_group: None,
        autopilot: false,
        pause: false,
        keller: None,
        rearm: None,
        quit: false,
        take: None,
        cheat: None,
        ..due.last().copied().unwrap_or(last)
    };
    for d in due {
        i.autopilot |= d.autopilot;
        i.pause |= d.pause;
        i.select = d.select.or(i.select);
        i.swap_group = d.swap_group.or(i.swap_group);
        i.keller = d.keller.or(i.keller);
        i.rearm = match (i.rearm, d.rearm) {
            (Some(a), Some(b)) => Some(a.then(b)),
            (a, b) => b.or(a),
        };
        i.quit |= d.quit;
        i.take = d.take.or(i.take);
        i.cheat = d
            .cheat
            .map(|c| ArcadeCheat {
                boom: c.boom || i.cheat.is_some_and(|x| x.boom),
                ..c
            })
            .or(i.cheat);
    }
    i
}

/// Клиент присылает ввод к ближайшему такту. Оставляем запас в секунду.
/// За один такт сохраняем один итог всех нажатий, даже когда бой стоит на паузе.
pub(crate) fn enqueue(q: &mut Vec<(u32, ArcadeInput)>, step: u32, tick: u32, input: ArcadeInput) {
    if tick > step.saturating_add(50) {
        return;
    }
    let tick = tick.max(step);
    match q.binary_search_by_key(&tick, |x| x.0) {
        Ok(i) => q[i].1 = merge(ArcadeInput::default(), &[q[i].1, input]),
        Err(i) => q.insert(i, (tick, input)),
    }
}

impl Live {
    pub fn new(call: ArcadeCall, start: ArcadeStart, map: Map) -> Self {
        let battle = build(map, &start);
        Self {
            in_hole: matches!(call.entry, Entry::Hole { .. }),
            call,
            keller_asker: start.owner,
            start,
            battle,
            loading: BTreeSet::new(),
            loaded_by: tokio::time::Instant::now() + std::time::Duration::from_secs(60),
            step: 0,
            last: BTreeMap::new(),
            queued: BTreeMap::new(),
            keller_talk_open: false,
            died: Vec::new(),
            keller_done: false,
            keller_rewarded: None,
            ship_open: BTreeSet::new(),
            asking: BTreeSet::new(),
            disconnected: BTreeSet::new(),
            watch: Vec::new(),
            away: BTreeSet::new(),
            fallen: BTreeSet::new(),
            leader_told: None,
            loot_told: BTreeMap::new(),
            left: false,
            thrown: Vec::new(),
            given: BTreeSet::new(),
            hulls: Vec::new(),
            hull_in: BTreeMap::new(),
            hyper: None,
            looted: None,
        }
    }

    /// Бой начинается в мире `w`: корпуса участников и «в гипере» владельца — на входе.
    pub(crate) fn enter(&mut self, w: &World) {
        self.in_hole = w.arcade_in_hole(&self.call);
        self.hyper = w.ships.get(&self.call.owner).map(|s| s.hyper);
        let ships = std::iter::once(&self.start.player).chain(&self.start.partners);
        for (&p, s) in self.start.participants.iter().zip(ships) {
            if let Some((id, _)) = w.players.get(&p).and_then(|v| w.arcade_hull(v.ship)) {
                let hull = HullIn {
                    id,
                    start: s.hp,
                    world: s.hp,
                    drift: 0,
                    day: w.day,
                };
                self.hull_in.insert(p, hull);
            }
        }
    }

    /// Прочность корпуса участника `p`, которую бой пишет в мир `w`: `hp` в бою и всё, что за это время сделали с кораблём
    /// сутки мира — они могли идти без участника. Живого меньше 1 не бывает. Корпус
    /// на экране корабля сменили — у нового прочность из боя.
    pub(crate) fn world_hp(&mut self, w: &World, p: PlayerId, hp: i32) -> i32 {
        let ship = w.players.get(&p).map(|v| v.ship);
        let (Some((id, now)), Some(h)) = (
            ship.and_then(|s| w.arcade_hull(s)),
            self.hull_in.get_mut(&p),
        ) else {
            return hp;
        };
        if h.id == id {
            h.drift += now - h.world;
        } else {
            *h = HullIn {
                id,
                start: now,
                world: now,
                drift: 0,
                day: w.day,
            };
        }
        let hp = (hp + h.drift).max(1);
        (h.world, h.day) = (hp, w.day);
        hp
    }

    /// Экран корабля участника `p` закрыт: прочность корпуса — снова боевая, что бы с ней на
    /// экране ни сделал код предмета или скрипта, и у нового корпуса. Прошли сутки мира — изменилась она в них, и такое
    /// остаётся ([`Live::world_hp`]). `true` — код разбил корпус: корабль гибнет.
    pub(crate) fn screen_closed(&mut self, w: &mut World, p: PlayerId) -> bool {
        let Some(ship) = w
            .players
            .get(&p)
            .filter(|v| v.dead.is_none())
            .map(|v| v.ship)
        else {
            return false;
        };
        let Some((id, now)) = w.arcade_hull(ship) else {
            return false;
        };
        if now <= 0 {
            return true;
        }
        self.keep_hull(w, ship);
        let battle_hp = self.player_hp(p);
        let Some(h) = self.hull_in.get_mut(&p).filter(|h| h.day == w.day) else {
            return false;
        };
        if h.id != id {
            *h = HullIn {
                id,
                start: now,
                world: battle_hp,
                drift: 0,
                day: w.day,
            };
        }
        w.arcade_hull_back(ship, h.world);
        false
    }

    /// Служебное событие не меняет удержания клиента и не повторяет разовые действия.
    fn held_input(&self, p: PlayerId) -> ArcadeInput {
        let input = self
            .queued
            .get(&p)
            .and_then(|q| q.first())
            .filter(|(tick, _)| *tick == self.step)
            .map(|(_, i)| i)
            .or_else(|| self.last.get(&p));
        merge(input.copied().unwrap_or_default(), &[])
    }

    /// Корпус участника `p` разбит на экране корабля: корабль гибнет в ближайшем такте, у всех копий боя в одном.
    pub(crate) fn wreck(&mut self, p: PlayerId) {
        let last = self.held_input(p);
        let input = ArcadeInput { quit: true, ..last };
        self.push(p, self.step, input);
    }

    /// Предпросмотр награды дыры участникам с работающим анализатором — кому и что изменилось. Показывается
    /// награда того, кто её получит: владельца боя, а в бою «все против всех» — своя.
    pub(crate) fn loot_preview(&mut self, w: &World) -> Vec<(PlayerId, Vec<Option<String>>)> {
        if !self.in_hole {
            return Vec::new();
        }
        let ids = self.battle.foe_ids.iter().zip(&self.start.foes);
        let foes: Vec<(u32, bool)> = ids
            .map(|(&id, f)| {
                let seed = f.object_seed.unwrap_or(self.call.seed);
                (seed, foe_hp(&self.battle, id) > 0)
            })
            .collect();
        let down = self.keller_rewarded.is_some();
        let mut out = Vec::new();
        for &p in &self.start.participants {
            let me = w.players.get(&p).and_then(|v| w.ships.get(&v.ship));
            let icons = match me.filter(|s| w.analyzer_active(s, false)) {
                Some(s) => {
                    let to = if self.start.versus {
                        s.id
                    } else {
                        self.call.owner
                    };
                    w.arcade_preview(&self.call, to, &foes, down)
                }
                None => Vec::new(),
            };
            let told = self.loot_told.entry(p).or_default();
            if *told != icons {
                told.clone_from(&icons);
                out.push((p, icons));
            }
        }
        out
    }

    /// Подобранное в этом такте — сразу в трюм: на экране корабля оно уже есть, и его можно выбросить снова. Место
    /// участника — как в [`inputs_of`]; владелец боя и победитель ни при чём.
    pub fn collect(&mut self, w: &mut World) {
        for (i, x) in self.battle.field.pickups.iter().enumerate() {
            let Some(slot) = x.taken.filter(|_| !self.given.contains(&i)) else {
                continue;
            };
            self.given.insert(i);
            let item = match self.start.pickups.get(i) {
                Some(heap) => heap_item(heap),
                None => match self.thrown.get(i - self.start.pickups.len()) {
                    Some((_, it)) => it.clone(),
                    None => continue,
                },
            };
            let who = self.start.participants.get(slot);
            if let Some(ship) = who.and_then(|p| w.players.get(p)).map(|pl| pl.ship) {
                w.arcade_take(ship, item);
            }
        }
    }

    /// Что бой уже изменил в трюмах мира `w` — для сохранения посреди него: поднятые кучи узла,
    /// выброшенное, что лежит на арене, и корпуса.
    pub(crate) fn holds(&self, w: &World) -> mv_world::autosave::ArenaHolds {
        let heaps = self.start.pickups.len();
        let ship = |p: &PlayerId| w.players.get(p).map(|v| v.ship);
        let taken = |&i: &usize| {
            let heap = self.start.pickups.get(i)?;
            let slot = self.battle.field.pickups.get(i)?.taken?;
            let who = ship(self.start.participants.get(slot)?)?;
            Some((who, heap_item(heap)))
        };
        let mut taken: Vec<_> = self.given.iter().filter_map(taken).collect();
        let mut thrown = Vec::new();
        for (i, (owner, item)) in self.thrown.iter().enumerate() {
            let Some(from) = ship(owner) else { continue };
            let index = heaps + i;
            if !self.given.contains(&index) {
                thrown.push((from, item.clone()));
            } else if item.kind <= 7
                && let Some(slot) = self.battle.field.pickups.get(index).and_then(|p| p.taken)
                && let Some(to) = self.start.participants.get(slot).and_then(ship)
                && from != to
            {
                // Поднятый напарником товар уже смешан с его грузом. Откатываем обе стороны
                // передачи, даже если товар выбрасывали и подбирали несколько раз.
                thrown.push((from, item.clone()));
                taken.push((to, item.clone()));
            }
        }
        // Корпус до боя — со всем, что случилось с ним в мире за бой.
        let hull = |&(who, id, hp): &(mv_world::ShipId, u32, i32)| {
            let now = (w.arcade_hull(who)).filter(|now| now.0 == id);
            let known = (self.hull_in.iter())
                .find(|(p, h)| h.id == id && ship(p) == Some(who))
                .zip(now);
            let hp = known.map_or(hp, |((_, h), now)| h.start + h.drift + now.1 - h.world);
            (who, id, hp)
        };
        mv_world::autosave::ArenaHolds {
            taken,
            thrown,
            hulls: self.hulls.iter().map(hull).collect(),
        }
    }

    /// Экран корабля `ship` сейчас запишет в мир прочность из боя: запомнить прежнюю — для сохранения посреди него. В бою
    /// корпус могли сменить: у каждого своя.
    pub(crate) fn keep_hull(&mut self, w: &World, ship: mv_world::ShipId) {
        if let Some((id, hp)) = w.arcade_hull(ship)
            && !self.hulls.iter().any(|h| (h.0, h.1) == (ship, id))
        {
            self.hulls.push((ship, id, hp));
        }
    }

    /// Кучи узла, которых на арене больше нет, — по возрастанию номеров.
    pub fn heaps_gone(&self) -> Vec<usize> {
        let heaps = self.start.pickups.len();
        self.given.iter().copied().filter(|&i| i < heaps).collect()
    }

    /// Участник `p` выбросил предмет на экране корабля: на арену, перед ближайшим тактом.
    pub fn throw_out(&mut self, p: PlayerId, item: mv_world::GearItem) {
        let slot = self.start.participants.iter().position(|&id| id == p);
        let slot = slot.unwrap_or(usize::MAX);
        self.battle
            .throw_out(slot, item.kind, item.size, item.price.max(0) as u32);
        self.thrown.push((p, item));
    }

    /// Корабль участника `p` в бою.
    fn ship_of(&self, p: PlayerId) -> Option<u32> {
        let k = self.start.participants.iter().position(|&id| id == p)?;
        let pilot = self.battle.pilots.get(k);
        Some(pilot.map_or(self.battle.player, |pilot| pilot.ship))
    }

    /// Прочность корабля игрока в бою.
    pub fn player_hp(&self, p: PlayerId) -> i32 {
        self.ship_of(p).map_or(0, |ship| foe_hp(&self.battle, ship))
    }

    /// Группы огня участника `p` после переноса гнезда — биты гнёзд, для записи в орудия мира.
    pub fn groups(&self, p: PlayerId) -> Option<u8> {
        self.battle.groups(self.ship_of(p)?)
    }

    /// Что участник `p` уносит в следующий бой того же перелёта.
    pub fn carry(&self, p: PlayerId) -> Option<ArcadeCarry> {
        self.battle.carry(self.ship_of(p)?).as_ref().map(carry_out)
    }

    /// Победитель боя «все против всех»: участник последнего живого корабля; нет — `None`.
    pub fn winner(&self) -> Option<PlayerId> {
        let ship = self.battle.outcome.and_then(|o| o.winner)?;
        let k = self.battle.pilot_of(ship)?;
        self.start.participants.get(k).copied()
    }

    /// Итог участника `p`: владельцу — общий, партнёру — [`Live::partner_end`]. Все против всех: победа и
    /// победы (`HK`, `BK`) — только у победителя, сбитый не гибнет.
    pub fn end_for(&self, p: PlayerId, end: &ArcadeEnd) -> ArcadeEnd {
        let mut e = if p == self.start.owner {
            end.clone()
        } else {
            self.partner_end(p, end)
        };
        if self.start.versus {
            let won = self.winner() == Some(p);
            e.win = won;
            e.alive = !self.fallen.contains(&p);
            (e.hk, e.bk) = if won { (end.hk, end.bk) } else { (0, 0) };
        }
        e
    }

    /// Итог партнёра меняет только корпус и признак гибели. Отметки побед получает владелец.
    pub fn partner_end(&self, p: PlayerId, end: &ArcadeEnd) -> ArcadeEnd {
        let hp = self.player_hp(p);
        ArcadeEnd {
            alive: hp > 0,
            hull_hp: hp.max(1),
            hk: 0,
            bk: 0,
            ..end.clone()
        }
    }

    /// Келлер добит в этом такте: `true` один раз — сервер передаёт гибель миру.
    pub fn keller_killed_now(&mut self) -> bool {
        if self.keller_done || !self.battle.keller.as_ref().is_some_and(|k| k.killed) {
            return false;
        }
        self.keller_done = true;
        true
    }

    /// Экран корабля закрыт: орудия `arms` — вводом владельца к следующему такту (у всех копий боя одинаково).
    pub fn rearm(&mut self, owner: PlayerId, arms: ArcadeArms) {
        let last = self.held_input(owner);
        self.push(
            owner,
            self.step,
            ArcadeInput {
                rearm: Some(arms),
                ..last
            },
        );
    }

    /// Чит-код хозяина `p` или сменившийся режим партии — его вводом к следующему такту.
    pub fn cheat(&mut self, p: PlayerId, cheat: ArcadeCheat) {
        let last = self.held_input(p);
        self.push(
            p,
            self.step,
            ArcadeInput {
                cheat: Some(cheat),
                ..last
            },
        );
    }

    /// Камера дошла до распавшегося Келлера — бой ждёт итога разговора.
    pub fn keller_waiting(&self) -> bool {
        self.battle.view == 4 && self.battle.keller.as_ref().is_some_and(|k| k.talk_wait)
    }

    /// Только при первом прибытии камеры. Храним номер и при отказе
    /// генератора добычи, чтобы не давать вторую попытку по итогу боя.
    pub fn keller_reward(&mut self) -> Option<(usize, ArcadeResult)> {
        if !self.keller_waiting() || self.keller_rewarded.is_some() {
            return None;
        }
        let id = self.battle.keller.as_ref()?.id;
        let foe = self.battle.foe_ids.iter().position(|&x| x == id)?;
        let (r, _) = self.result();
        if !r.killed_foes.contains(&foe) {
            return None;
        }
        self.keller_rewarded = Some(foe);
        Some((foe, r))
    }

    /// Разговор Келлера кончился: итог — вводом владельца к следующему такту (у всех копий боя одинаково).
    pub fn keller_resume(&mut self, w: &World, kill: bool, leave: bool) {
        let owner = self.start.owner;
        let last = self.held_input(owner);
        if let Some(player) = w.players.get(&owner) {
            let hold = w.arcade_hold(player.ship);
            self.rearm(owner, ArcadeArms::only_hold([hold.free, hold.hook]));
        }
        self.push(
            owner,
            self.step,
            ArcadeInput {
                keller: Some((kill, leave)),
                ..last
            },
        );
        self.keller_talk_open = false;
    }

    /// Снимаем удержание и команды клиента на будущие такты. Уже подтверждённые
    /// изменения снаряжения и итог разговора принадлежат серверу.
    pub(crate) fn disconnect(&mut self, p: PlayerId) {
        if !self.start.participants.contains(&p) || !self.disconnected.insert(p) {
            return;
        }
        self.asking.remove(&p);
        self.last.remove(&p);
        if let Some(q) = self.queued.get_mut(&p) {
            q.retain_mut(|(_, input)| {
                *input = ArcadeInput {
                    rearm: input.rearm,
                    quit: input.quit,
                    keller: input.keller,
                    cheat: input.cheat,
                    ..Default::default()
                };
                input.quit
                    || input.rearm.is_some()
                    || input.keller.is_some()
                    || input.cheat.is_some()
            });
        }
        if p == self.start.owner && self.battle.paused {
            self.push(
                p,
                self.step,
                ArcadeInput {
                    pause: true,
                    ..Default::default()
                },
            );
        }
    }

    pub(crate) fn waiting_for_load(&mut self, now: tokio::time::Instant) -> bool {
        if now >= self.loaded_by || !self.fights(&self.start.owner) {
            self.loading.clear();
        } else {
            self.loading
                .retain(|p| !self.disconnected.contains(p) && !self.away.contains(p));
        }
        !self.loading.is_empty()
    }

    /// Участник, который ещё в бою: его корабль за это время не погиб в мире.
    pub(crate) fn fights(&self, p: &PlayerId) -> bool {
        self.start.participants.contains(p) && !self.fallen.contains(p)
    }

    /// Корабль участника `p` погиб в мире: управление снято, бой хозяина на этом кончается.
    pub(crate) fn fall(&mut self, p: PlayerId) {
        self.disconnect(p);
        self.fallen.insert(p);
    }

    /// Бой стоит под вопросом о выходе: открыт у участника, который остался в бою один — остальных не было или они
    /// ушли из сети. Общий бой не ждёт.
    pub(crate) fn asked(&self) -> bool {
        !self.over()
            && self.asking.iter().any(|p| {
                (self.start.participants.iter())
                    .all(|other| other == p || self.disconnected.contains(other))
            })
    }

    /// Ввод участника `p` к такту `tick` (такт уже прошёл — со следующего; пришедшие к одному такту — по порядку
    /// прихода).
    pub fn push(&mut self, p: PlayerId, tick: u32, input: ArcadeInput) {
        if !self.start.participants.contains(&p) {
            return;
        }
        let q = self.queued.entry(p).or_default();
        enqueue(q, self.step, tick, input);
    }

    /// Такт: вводы участников (пришедшие к этому такту или раньше — сведённые [`merge`], иначе прежние зажатые), шаг
    /// боя. Итог — номер такта, вводы и хэш (раз в `hash_every`).
    pub fn tick(&mut self) -> (u32, Vec<(PlayerId, ArcadeInput)>, Option<u64>) {
        let step = self.step;
        let mut inputs = Vec::new();
        for &p in &self.start.participants {
            let q = self.queued.entry(p).or_default();
            let due = q.iter().take_while(|x| x.0 <= step).count();
            let fresh: Vec<ArcadeInput> = q.drain(..due).map(|x| x.1).collect();
            let i = merge(self.last.get(&p).copied().unwrap_or_default(), &fresh);
            self.last.insert(p, i);
            inputs.push((p, i));
        }
        self.battle.tick_all(&inputs_of(&self.start, &inputs));
        self.step += 1;
        // Порядок гибели противников (W38): погибшие в этом такте — по порядку описания боя.
        for (k, &id) in self.battle.foe_ids.iter().enumerate() {
            if foe_hp(&self.battle, id) <= 0 && !self.died.contains(&k) {
                self.died.push(k);
            }
        }
        // Выход через зону после победы — у того, кто заканчивает бой; участник один — его проверяет сам бой.
        // Корабль отключившегося хозяина в зону заносит и без него.
        if self.won()
            && let Some(p) = self.leader()
            && self.ship_of(p).is_some_and(|s| self.battle.in_exit(s))
        {
            self.left = true;
        }
        let every = self.start.hash_every.max(1);
        let hash = self.step.is_multiple_of(every).then(|| self.battle.hash());
        (step, inputs, hash)
    }

    /// Награды боя уже отданы миру: начинать его после загрузки заново нельзя.
    pub(crate) fn paid(&self) -> bool {
        self.looted.is_some() || self.keller_rewarded.is_some()
    }

    /// Враги разбиты: бой идёт до выхода.
    pub fn won(&self) -> bool {
        self.battle.outcome.is_some_and(|o| o.win && !o.exit)
    }

    /// Кто заканчивает бой после победы: владелец, без него — следующий живой участник в сети; в бою
    /// «все против всех» — победитель.
    pub fn leader(&self) -> Option<PlayerId> {
        let winner = self.winner();
        self.start
            .participants
            .iter()
            .copied()
            .find(|&p| self.present(p) && (!self.start.versus || winner == Some(p)))
    }

    /// Хозяин боя не в сети или отошёл — судьбу Келлера решает следующий живой участник, у которого есть программа
    /// «Дематериализатор»: без хозяина Келлера иначе не добить и не отпустить.
    pub(crate) fn keller_heir(&self, w: &World) -> Option<PlayerId> {
        let program = |p: PlayerId| {
            let ship = w.players.get(&p).and_then(|x| w.ships.get(&x.ship));
            ship.is_some_and(|s| s.ai.programs[mv_world::dom_program::DEMATERIAL] > 0)
        };
        (self.start.participants.iter().copied())
            .find(|&p| p != self.start.owner && self.present(p) && program(p))
    }

    /// Участник в сети и не отошёл, его корабль цел.
    fn present(&self, p: PlayerId) -> bool {
        !self.disconnected.contains(&p) && !self.away.contains(&p) && self.player_hp(p) > 0
    }

    /// Итог на такт победы — один раз: по нему выдаются награды, дальше итог боя их не повторяет.
    pub(crate) fn loot(&mut self) -> Option<ArcadeResult> {
        if self.looted.is_some() || !self.won() {
            return None;
        }
        let r = self.result().0;
        self.looted = Some((r.killed_foes.len(), r.killed.len()));
        Some(r)
    }

    /// Выход из боя после победы: `true` — принят, бой кончится ближайшим тактом.
    pub fn leave(&mut self, p: PlayerId) -> bool {
        if self.won() && self.leader() == Some(p) {
            self.left = true;
        }
        self.left
    }

    /// Бой кончился: поражение, выход через зону, выход после победы (или выводить некому), предел тактов без победы.
    pub fn over(&self) -> bool {
        if self.fallen.contains(&self.start.owner) {
            return true;
        }
        if self.won() {
            return self.left || self.leader().is_none();
        }
        // Такты самого боя: на паузе они стоят.
        let ticks = self.battle.tick.saturating_sub(self.start.tick0);
        self.battle.outcome.is_some() || ticks >= MAX_TICKS
    }

    /// Итог для мира и для протокола: прочность корпуса, победы — погибшие враги (владелец с приказом «в
    /// дыру» — `BK`, иначе `HK`).
    pub fn result(&self) -> (ArcadeResult, ArcadeEnd) {
        let b = &self.battle;
        let hp = |id: u32| foe_hp(b, id);
        let me = hp(b.player);
        let fell = self.fallen.contains(&self.start.owner);
        let alive = me > 0 && !fell;
        let killed = b.first_enemies.iter().filter(|&&id| hp(id) <= 0).count() as i32;
        // По порядку гибели (такты боя); погибшие без записи (не бывает) — следом по порядку описания.
        let mut killed_foes = self.died.clone();
        for (i, id) in b.foe_ids.iter().enumerate() {
            if hp(*id) <= 0 && !killed_foes.contains(&i) {
                killed_foes.push(i);
            }
        }
        let exit = b.outcome.is_some_and(|o| o.exit);
        let (hk, bk) = if self.in_hole {
            (0, killed)
        } else {
            (killed, 0)
        };
        let win = b.outcome.is_some_and(|o| o.win) && !fell;
        // Все против всех: владелец не гибнет; отметка «стрелял» — у победителя.
        let versus = self.start.versus;
        let shooter = if versus {
            b.outcome.and_then(|o| o.winner).unwrap_or(b.player)
        } else {
            b.player
        };
        // Отметка «стрелял» — с начала перелёта, а не боя.
        let fired = b
            .objs
            .iter()
            .find(|o| o.id == shooter)
            .and_then(|o| o.ship())
            .is_some_and(|s| s.fired);
        // Корабли заказа с меткой: живые — с прочностью и пределом, погибшие — по порядку гибели.
        let label = |i: usize| (self.start.foes.get(i)).filter(|f| !f.label.is_empty());
        let survived = (b.foe_ids.iter().enumerate())
            .filter(|(_, id)| hp(**id) > 0)
            .filter_map(|(i, id)| label(i).map(|f| (f.label.clone(), hp(*id), f.max_hp)))
            .collect();
        let dead = (killed_foes.iter())
            .filter_map(|&i| label(i).map(|f| f.label.clone()))
            .collect();
        let r = ArcadeResult {
            alive: alive || versus && !fell,
            survived,
            killed: dead,
            versus,
            hull_hp: me.max(1),
            hk,
            bk,
            killed_foes,
            foe_seeds: (self.start.foes.iter())
                .map(|f| f.object_seed.unwrap_or(self.call.seed))
                .collect(),
            keller_rewarded: self.keller_rewarded,
            exit,
            foes: b.foe_ids.len(),
            keller_killed: b.keller.as_ref().is_some_and(|k| k.killed),
            win,
            fired,
            hyper: self.hyper,
            looted: self.looted,
            ..ArcadeResult::default()
        };
        let end = ArcadeEnd {
            battle: self.start.battle,
            win,
            alive,
            hull_hp: r.hull_hp,
            ticks: self.step,
            hk,
            bk,
            exit,
        };
        (r, end)
    }
}
