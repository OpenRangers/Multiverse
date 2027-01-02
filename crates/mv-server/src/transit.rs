//! Карта старого гипера. Генератор и решение о бое остаются на сервере.
use mv_arcade::party::TransitMap;
use mv_arcade::rng::ScreenRng;
use mv_proto::{PlayerId, TransitAction, TransitNode, TransitStep};
use mv_world::World;
use mv_world::arcade::ArcadeCall;

pub(super) struct Trip {
    pub owner: PlayerId,
    /// Режим участия фиксируем на весь перелёт, включая бои в узлах.
    pub join: mv_proto::JoinMode,
    pub call: ArcadeCall,
    pub map: TransitMap,
    pub at: usize,
    id: u32,
    ship: mv_arcade::party::Course,
    path: Vec<usize>,
    moving: bool,
    play: bool,
    once: bool,
    fight: bool,
    ship_open: bool,
    /// Прочность корпуса хозяина при открытии экрана корабля и сутки мира в тот миг.
    hull: i32,
    hull_day: u32,
    /// Код на экране корабля разбил корпус: перелёт кончается гибелью.
    wrecked: bool,
    /// Предел прочности — вес корпуса при открытии аркады, один на весь перелёт.
    max_hp: i32,
    from: u32,
    to: u32,
    day: u32,
    days: u32,
    /// Корабли участников прошлых боёв перелёта и номер такта: один корабль на весь перелёт.
    carry: std::collections::BTreeMap<PlayerId, mv_proto::ArcadeCarry>,
    tick: u32,
}

#[derive(Debug, PartialEq)]
pub(super) enum Progress {
    Rest,
    Move,
    Arena,
    Exit,
}

impl Trip {
    pub fn new(
        w: &World,
        owner: PlayerId,
        call: ArcadeCall,
        id: u32,
        join: mv_proto::JoinMode,
    ) -> Option<Self> {
        let ship = w.ships.get(&call.owner)?;
        let mv_arcade::party::Entry::OldHyper { .. } = call.entry else {
            return None;
        };
        let map = mv_arcade::party::transit(&call.entry, &w.arcade_input(call.owner), call.seed);
        let at = map.entry;
        let path = map.safest_path(at);
        let &path_first = path.first()?;
        Some(Self {
            id,
            owner,
            join,
            call,
            at,
            path,
            moving: true,
            play: false,
            once: false,
            fight: false,
            ship_open: false,
            hull: 0,
            hull_day: 0,
            wrecked: false,
            max_hp: 0,
            // При открытии курс уже направлен на первый узел.
            ship: {
                let (a, b) = (&map.nodes[at], &map.nodes[path_first]);
                mv_arcade::party::Course::toward((a.x, a.y), (b.x, b.y))
            },
            map,
            from: ship.from_star,
            to: ship.star,
            // Дата отправления — сутки до прыжка, номер суток уже увеличен.
            day: w.day.saturating_sub(1),
            days: ship.hyper_info().map_or(0, |(_, days)| days),
            carry: Default::default(),
            tick: 0,
        })
    }

    /// Аркада открыта: полная энергия — у орудий, что стоят на корабле владельца сейчас, а не к первому бою.
    pub fn open(&mut self, w: &World) {
        if let Some(c) = crate::arcade::carry_open(w, self.call.owner) {
            self.carry.insert(self.owner, c);
        }
        self.max_hp = w.arcade_ship(self.call.owner).map_or(0, |g| g.max_hp);
    }

    /// Экран корабля закрыт, прочность корпуса — снова боевая. Прошли сутки мира — изменилась
    /// она в них, и такое остаётся, как в бою; разбитым живой корпус не
    /// остаётся.
    fn hull_back(&self, w: &mut World) {
        let broken = w.arcade_hull(self.call.owner).is_some_and(|h| h.1 <= 0);
        if self.hull_day == w.day || broken {
            w.arcade_hull_back(self.call.owner, self.hull);
        }
    }

    /// Один исход при закрытии окна, потере связи и принудительном выходе с карты.
    fn close_ship(&mut self, w: &mut World) {
        self.ship_open = false;
        let hull = w.arcade_hull(self.call.owner).map(|h| h.1);
        w.arcade_ship_screen(self.call.owner, None);
        match hull {
            Some(..=0) if self.hull > 0 => self.wrecked = true,
            Some(_) => self.hull_back(w),
            None => {}
        }
        self.rearm(w);
    }

    /// Экран корабля закрыт: орудия владельца собираются заново, до первого боя тоже.
    fn rearm(&mut self, w: &World) {
        if let Some(c) = self.carry.get_mut(&self.owner) {
            crate::arcade::carry_rearm(w, self.call.owner, c);
        }
    }

    /// Бой узла начинается: участники — с тем, что осталось у их кораблей от прошлых боёв перелёта.
    pub fn arm(&self, start: &mut mv_proto::ArcadeStart) {
        start.tick0 = self.tick;
        if self.max_hp > 0 {
            start.player.max_hp = self.max_hp;
        }
        let ships = std::iter::once(&mut start.player).chain(&mut start.partners);
        for (p, ship) in start.participants.iter().zip(ships) {
            ship.carry = self.carry.get(p).cloned();
        }
    }

    /// Бой узла кончился: запомнить корабли участников (погибшего — нет) и номер такта.
    pub fn keep(&mut self, live: &crate::arcade::Live) {
        self.tick = live.battle.tick;
        for &p in &live.start.participants {
            match live.carry(p) {
                Some(c) => self.carry.insert(p, c),
                None => self.carry.remove(&p),
            };
        }
    }

    /// Панель оружия хозяина.
    fn panel(&self, w: &World) -> Option<mv_proto::TransitPanel> {
        let c = self.carry.get(&self.owner)?;
        let (ship, id) = (self.call.owner, self.id);
        Some(crate::arcade::carry_panel(w, ship, c, id, self.tick))
    }

    /// Выбор и перенос орудия на карте — и на ходу, и на стоянке.
    pub fn choose(
        &mut self,
        w: &mut World,
        player: PlayerId,
        id: u32,
        action: TransitAction,
    ) -> bool {
        if player != self.owner || id != self.id || self.fight || self.ship_open {
            return false;
        }
        let (select, swap) = match action {
            TransitAction::Select(k) => (Some(k), None),
            TransitAction::Swap(k) => (None, Some(k)),
            _ => return false,
        };
        let Some(c) = self.carry.get_mut(&self.owner) else {
            return false;
        };
        crate::arcade::carry_choose(w, self.call.owner, c, select, swap);
        true
    }

    /// Боёв за перелёт ещё не было.
    pub fn fresh(&self) -> bool {
        self.tick == 0
    }

    pub fn step(&self) -> TransitStep {
        TransitStep {
            trip: self.id,
            at: self.at as u32,
            x: self.ship.x as f32,
            y: self.ship.y as f32,
            heading: self.ship.heading as f32,
            moving: self.moving,
            playing: self.play,
            path: self.path.iter().map(|&n| n as u32).collect(),
        }
    }

    pub fn view(&self, w: &World) -> mv_proto::TransitMap {
        let show = w
            .ships
            .get(&self.call.owner)
            .is_some_and(|s| w.analyzer_active(s, false));
        mv_proto::TransitMap {
            owner: self.owner,
            from: self.from,
            to: self.to,
            day: self.day,
            days: self.days,
            entry: self.map.entry as u32,
            exit: self.map.exit as u32,
            ship: w
                .ships
                .get(&self.call.owner)
                .map_or_else(String::new, |s| s.graph.clone()),
            ship_size: w
                .ships
                .get(&self.call.owner)
                .map_or(0, |s| w.screen_size(s).max(0) as u32),
            bg: self.map.bg.clone(),
            state: self.step(),
            panel: self.panel(w),
            nodes: self
                .map
                .nodes
                .iter()
                .map(|n| TransitNode {
                    x: n.x as f32,
                    y: n.y as f32,
                    kind: n.kind,
                    danger: n.danger,
                    approach: n.approach,
                    foes: show.then_some(n.foes.len() as u32),
                    out: n.out.iter().map(|&i| i as u32).collect(),
                })
                .collect(),
        }
    }

    fn go(&mut self, once: bool) {
        // Выбранный путь стёрт — к выходу, наименее опасным.
        if self.path.is_empty() {
            self.path = self.map.safest_path(self.at);
        }
        if !self.path.is_empty() {
            self.moving = true;
            self.play = true;
            self.once = once;
        }
    }

    pub fn input(&mut self, player: PlayerId, id: u32, action: TransitAction) -> bool {
        if player != self.owner || id != self.id || self.fight || self.ship_open {
            return false;
        }
        match action {
            TransitAction::Play { once } => self.go(once),
            TransitAction::Pause => self.play = false,
            _ if self.moving => return false,
            TransitAction::Fight => self.fight = !self.map.nodes[self.at].foes.is_empty(),
            TransitAction::Node { node, append, once } => {
                let node = node as usize;
                if node >= self.map.nodes.len() {
                    return false;
                }
                if node == self.at {
                    self.fight = !self.map.nodes[self.at].foes.is_empty();
                } else if self.path.last() == Some(&node) {
                    self.go(once);
                } else {
                    let start = if append {
                        self.path.last().copied().unwrap_or(self.at)
                    } else {
                        self.at
                    };
                    // До узла не дойти: без `Ctrl` прежний путь стирается, с `Ctrl` добавлять нечего.
                    let extra = self.map.path_to(start, node);
                    if !append {
                        self.path.clear();
                    }
                    self.path.extend(extra);
                }
            }
            TransitAction::Select(_) | TransitAction::Swap(_) => return false,
        }
        true
    }

    pub fn tick(&mut self) -> Progress {
        if self.ship_open {
            return Progress::Rest;
        }
        if self.fight {
            return Progress::Arena;
        }
        if !self.moving {
            return Progress::Rest;
        }
        let Some(&next) = self.path.first() else {
            return Progress::Exit;
        };
        let node = &self.map.nodes[next];
        if !self.ship.advance((node.x, node.y)) {
            return Progress::Move;
        }
        self.at = next;
        self.path.remove(0);
        if self.at == self.map.exit {
            return Progress::Exit;
        }
        if !node.foes.is_empty() {
            let mut rng = ScreenRng(self.map.rng);
            self.fight = rng.int(1, 100) <= node.danger;
            self.map.rng = rng.0;
        }
        if self.fight || self.once || !self.play || self.path.is_empty() {
            self.stop();
        }
        if self.fight {
            Progress::Arena
        } else {
            Progress::Move
        }
    }

    /// Корабль встал в узле. Остаток пути, выбранного игроком, цел; путь до выхода по умолчанию — когда узлов в пути не
    /// осталось.
    fn stop(&mut self) {
        self.moving = false;
        self.play = false;
        self.once = false;
        if self.path.is_empty() {
            self.path = self.map.safest_path(self.at);
        }
    }

    /// После боя в узле путь всегда строится заново.
    pub fn resume(&mut self, dead: &[usize]) {
        let mut i = 0;
        self.map.nodes[self.at].foes.retain(|_| {
            let keep = !dead.contains(&i);
            i += 1;
            keep
        });
        self.fight = false;
        self.path.clear();
        self.stop();
    }
}
use super::{Duration, Instant, Party, ServerMsg};

impl Party {
    /// Кто смотрит карту: хозяин прыжка, а при принудительном участии в боях аркады — все в сети.
    /// Остальные в основной игре, в бой их позовёт предложение у узла.
    pub(super) fn transit_viewers(&self) -> Vec<PlayerId> {
        let Some(t) = &self.transit else {
            return Vec::new();
        };
        if t.join == mv_proto::JoinMode::All {
            self.online()
        } else {
            vec![t.owner]
        }
    }

    fn broadcast_transit(&self, msg: ServerMsg) {
        for p in self.transit_viewers() {
            self.send_player(p, &msg);
        }
    }

    pub(super) fn enter_transit(&mut self, call: ArcadeCall) {
        let Some(owner) = self
            .player_of(call.owner)
            .filter(|p| self.online().contains(p))
        else {
            self.world.arcade_skip(&call);
            return;
        };
        if let Some(mut trip) = Trip::new(
            &self.world,
            owner,
            call,
            self.next_battle,
            self.battle_pvp().join(mv_proto::Activity::Arcade),
        ) {
            self.next_battle += 1;
            // Событие — до сборки орудий.
            self.world.arcade_start_event(trip.call.owner);
            trip.open(&self.world);
            self.transit = Some(trip);
            self.show_transit();
        }
    }

    pub(super) fn show_transit(&mut self) {
        if let Some(t) = &self.transit {
            self.broadcast_transit(ServerMsg::TransitMap(Some(Box::new(t.view(&self.world)))));
            self.next_tick = Some(Instant::now() + Duration::from_millis(u64::from(self.tick_ms)));
        }
    }

    /// Карта идущего перелёта вошедшему `p`: он хозяин или зритель, а она разослана до него.
    /// Бой в узле кончится — карту получат все.
    pub(super) fn send_transit(&self, p: PlayerId) {
        if let Some(t) = &self.transit
            && self.arcade.is_none()
            && self.transit_viewers().contains(&p)
        {
            let map = ServerMsg::TransitMap(Some(Box::new(t.view(&self.world))));
            self.send_player(p, &map);
        }
    }

    fn send_transit_panel(&self) {
        if let Some(panel) = self.transit.as_ref().and_then(|t| t.panel(&self.world)) {
            self.broadcast_transit(ServerMsg::TransitPanel(Box::new(panel)));
        }
    }

    pub(super) fn transit_command(&mut self, p: PlayerId, id: u32, action: TransitAction) {
        if self.arcade.is_some() || self.join_ask.is_some() {
            return;
        }
        if matches!(action, TransitAction::Select(_) | TransitAction::Swap(_)) {
            if let Some(t) = &mut self.transit
                && t.choose(&mut self.world, p, id, action)
            {
                self.send_transit_panel();
            }
            return;
        }
        if let Some(t) = &mut self.transit
            && t.input(p, id, action)
        {
            let state = t.step();
            self.broadcast_transit(ServerMsg::TransitStep(state));
        }
    }

    pub(super) fn transit_ship(&mut self, p: PlayerId, id: u32, open: bool) {
        let Some(t) = &mut self.transit else { return };
        if t.owner != p || t.id != id || t.fight || self.arcade.is_some() || t.ship_open == open {
            return;
        }
        let ship = t.call.owner;
        if open {
            t.ship_open = true;
            t.hull = self.world.arcade_hull(ship).map_or(0, |h| h.1);
            t.hull_day = self.world.day;
            self.world.transit_ship_screen(ship);
        } else {
            t.close_ship(&mut self.world);
            self.send_transit_panel();
        }
        if let Some(me) = super::views::me_view(&self.world, p) {
            self.send_me(p, me);
        }
    }

    pub(super) fn transit_disconnect(&mut self, p: PlayerId) {
        if let Some(t) = &mut self.transit
            && t.owner == p
            && t.ship_open
            && !t.fight
        {
            t.close_ship(&mut self.world);
        }
    }

    pub(super) fn transit_tick(&mut self) {
        let online = self.online();
        let Some(t) = self.transit.as_mut() else {
            return;
        };
        // Хозяин перелёта вышел или отошёл от игры: остальных карта не держит. Погиб в сутках мира — тоже.
        let dead = (self.world.players.get(&t.owner)).is_some_and(|p| p.dead.is_some());
        let end = dead || t.wrecked || !online.contains(&t.owner) || self.away.contains(&t.owner);
        let progress = if end { Progress::Exit } else { t.tick() };
        match progress {
            Progress::Exit => {
                if t.ship_open && !dead {
                    t.close_ship(&mut self.world);
                } else {
                    self.world.arcade_ship_screen(t.call.owner, None);
                }
                if t.wrecked && !dead {
                    let (owner, call) = (t.owner, t.call.clone());
                    let lost = mv_world::arcade::ArcadeResult {
                        hull_hp: 1,
                        ..Default::default()
                    };
                    self.world.arcade_result(&call, &lost);
                    tracing::info!("карта гипера: корпус игрока {owner} разбит на экране корабля");
                    if let Some(me) = super::views::me_view(&self.world, owner) {
                        self.send_me(owner, me);
                    }
                }
                self.world.ai.ab.player_mods.clear();
                self.next_tick = None;
                self.send_in_game(&ServerMsg::TransitMap(None));
                self.transit = None;
                self.start_requests();
                if !self.battle_on() {
                    self.check_ready();
                    self.broadcast_waiting();
                }
            }
            Progress::Arena => {
                let call = t.call.clone();
                self.next_tick = None;
                self.start_arcade(call);
                if self.join_ask.is_none() && self.arcade.is_none() {
                    // Нет арены в установке. Пропускаем узел без потери партии.
                    if let Some(t) = &mut self.transit {
                        t.resume(&[]);
                    }
                    self.show_transit();
                }
            }
            Progress::Rest | Progress::Move => {
                if progress == Progress::Move {
                    let state = t.step();
                    self.broadcast_transit(ServerMsg::TransitStep(state));
                }
                self.arcade_after_tick();
            }
        }
    }
}
