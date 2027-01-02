//! Предсказанный путь корабля и путь астероида на карте. Путь считает сервер правилами
//! мира, клиент рисует: точки `Bm.PI.Path1…3`, значок конца `Bm.PI.PathEnd*`, число суток.
//! - свой корабль — в режиме приказов: при входе в него клиент просит путь, после приказа движения сервер шлёт сам;
//!   при начале суток путь убирается;
//! - чужой корабль — с его карточки до пустого места или звезды под мышью: прямой переход на планету, предмет, дыру и
//!   прочее путь не убирает; астероид — вместе с его карточкой `InfoStd`.
//!
//! В непрерывных ходах граница суток не видна, и путь на ней не убирается: показ начинается от корабля —
//! остатком идущей плёнки, дальше — узлы сервера, пройденные сутки с них снимаются; ответ сервера приходит на смену.
//!
//! На радаре — тот же путь линией (`screens/radar.rs`). Своя отложенная «атака с преследованием» — значок
//! `PathEndAutoBattle` (протокол 62). У своего пути учитываются настройки выбора приказа и длины.
//!
//! «Отображение траекторий: фактическое»: сервер шлёт пути посадки и прыжка такими, какими корабль
//! полетит на деле, а у посадки — и дорожку планеты с голограммой в её конце (`hologram.rs`).

use super::{Game, Screen};
use crate::gfx::{Draw, Gfx, Inst, Pipe};
use mv_film::{FRAMES, Film};
use mv_proto::{
    AsteroidPath, ClientMsg, PathEnd, PathPlanet, PathTarget, ServerMsg, ShipId, ShipPath,
};

/// Узлов в куске пути без концов суток.
const CHUNK: usize = 199;
/// Наименьшее расстояние между точками пути корабля и астероида, точек экрана.
const SHIP_GAP: f32 = 15.0;
const ASTEROID_GAP: f32 = 12.0;
/// Положений астероида — точками (первые 200 — `Path1`), всего от сервера — 2 400.
const ASTEROID_DOTS: usize = 800;
const ASTEROID_DAY: usize = 200;

/// Сторона картинки предмета в космосе, точек.
const ITEM_SIDE: f32 = 38.0;

/// Точка мира `p` в прямоугольнике картинки предмета, лежащего в `at`.
fn in_item(at: (f32, f32), p: (f32, f32)) -> bool {
    (at.0.trunc() - p.0).abs() <= ITEM_SIDE / 2.0 && (at.1.trunc() - p.1).abs() <= ITEM_SIDE / 2.0
}

/// Астероид: центр на экране, размер холста и положение в мире.
pub(super) type AstSpot = ((i32, i32), (i32, i32), (f32, f32));

fn asteroid_text(
    me: Option<(f32, f32)>,
    range: f32,
    pos: (f32, f32),
    text: &str,
    lang: impl FnOnce(&str) -> Option<String>,
) -> String {
    if crate::screens::radar::in_range(me, range, pos.0, pos.1) {
        text.to_owned()
    } else {
        lang("FormInfo.ObjOutOfRange").unwrap_or_default()
    }
}

/// Что под мышью для путей.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PathHover {
    /// Ничего или звезда: чужой путь убирается целиком.
    #[default]
    Empty,
    Own,
    /// Чужой корабль с карточкой `InfoShip` (в радаре).
    Ship(ShipId),
    Asteroid(u32),
    /// Планета, предмет, ракета, дыра, корабль дальше радара: прежний путь остаётся.
    Other,
}

/// Чей путь линией на радаре: последний наведённый — своего корабля, чужого, астероида.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Line {
    #[default]
    None,
    Own,
    Ship,
    Asteroid,
}

/// Значок конца и число суток пути, который сменил путь другого корабля: стоят до пустого места.
#[derive(Clone, Debug, PartialEq)]
struct OldEnd {
    ship: ShipId,
    at: [f32; 2],
    end: PathEnd,
    days: u32,
}

#[derive(Clone, Debug, PartialEq)]
struct Seen {
    path: ShipPath,
    lead: i32,
}

impl Seen {
    /// Первые сутки пути, которые идущая плёнка уже показывает или показала.
    fn flown(&self) -> usize {
        usize::try_from(-self.lead).unwrap_or(0)
    }

    fn days(&self) -> usize {
        chunk_ends(self.path.nodes.len(), &self.path.day_ends).len()
    }

    /// Идущая плёнка и ещё `queued` суток очереди доводят корабль до конца пути.
    fn arrives_in(&self, queued: usize) -> bool {
        let days = self.flown() + queued;
        days > 0 && days >= self.days()
    }

    /// Пошла плёнка следующих суток. `false` — путь кончился на прошлой.
    fn next_day(&mut self) -> bool {
        self.lead -= 1;
        self.flown() <= self.days()
    }
}

/// Ответ сервера `p` вместо показанного пути того же корабля. Пути больше нет — показанный убирается, но если корабль
/// долетает в плёнках, которые ещё идут и ждут показа, стоит до их конца: сервер уже видит его на месте.
fn renew(shown: &mut Option<Seen>, p: ShipPath, lead: i32) {
    if !p.refused && !p.nodes.is_empty() {
        *shown = Some(Seen { path: p, lead });
    } else if !(shown.as_ref()).is_some_and(|s| s.arrives_in(usize::try_from(lead).unwrap_or(0))) {
        *shown = None;
    }
}

/// Положения корабля `ship` в плёнке `f` после кадра `after`; стоит на месте — пусто.
fn film_nodes(f: &Film, ship: ShipId, after: f32) -> Vec<[f32; 2]> {
    let Some(t) = f.ships.iter().find(|t| t.id == ship) else {
        return Vec::new();
    };
    let first = (after.floor() + 1.0).max(0.0) as u16;
    let at = (first..FRAMES).filter_map(|n| t.at(n));
    let nodes: Vec<[f32; 2]> = at.map(|p| [p.x, p.y]).collect();
    let still = |end: &[f32; 2]| {
        let near = |p: &[f32; 2]| (p[0] - end[0]).hypot(p[1] - end[1]) < 1.0;
        nodes.iter().all(near)
    };
    if nodes.last().is_none_or(still) {
        return Vec::new();
    }
    nodes
}

/// Путь от корабля: сутки плёнок `films` (первые — остаток идущей), дальше — узлы пути, которых на экране ещё не было.
/// Число суток — после идущей плёнки.
fn joined(s: &Seen, films: &[Vec<[f32; 2]>]) -> ShipPath {
    let p = &s.path;
    let ends = chunk_ends(p.nodes.len(), &p.day_ends);
    let cut = match s.flown() {
        0 => 0,
        k => ends.get(k - 1).copied().unwrap_or(p.nodes.len()),
    };
    let (mut nodes, mut day_ends) = (Vec::new(), Vec::new());
    for f in films.iter().filter(|f| !f.is_empty()) {
        nodes.extend_from_slice(f);
        day_ends.push(nodes.len() as u32);
    }
    let seam = nodes.len();
    nodes.extend_from_slice(&p.nodes[cut..]);
    let rest = ends.iter().filter(|&&e| e > cut);
    day_ends.extend(rest.map(|e| (e - cut + seam) as u32));
    ShipPath {
        ship: p.ship,
        nodes,
        days: p.days.saturating_add_signed(s.lead),
        day_ends,
        end: p.end,
        refused: p.refused,
        planet: None,
    }
}

fn planet_track(
    g: &PathPlanet,
    lead: i32,
    film: impl Fn(usize) -> Option<[f32; 2]>,
) -> Vec<[f32; 2]> {
    let step = g.step.max(1) as usize;
    match usize::try_from(lead) {
        Ok(k) => {
            let before = (0..(k + 1) * step).filter_map(film);
            before.chain(g.track.iter().copied()).collect()
        }
        Err(_) => {
            let gone = (lead.unsigned_abs() as usize - 1) * step;
            g.track.get(gone..).unwrap_or_default().to_vec()
        }
    }
}

/// Путь, каким он виден сейчас ([`Game::path_ahead`]).
struct Ahead {
    path: ShipPath,
    /// Сколько первых узлов — остаток идущей плёнки: в подпись длины они не входят.
    film: usize,
    /// Планета посадки и где на её дорожке планета сейчас, шагов.
    planet: Option<(PathPlanet, f32)>,
}

/// Каждый запрос наведения получает ровно один ответ. После входа в повтор
/// ответы на прежние запросы не годятся даже при наведении на тот же объект.
#[derive(Default)]
struct HoverWait {
    sent: usize,
    stale: usize,
}

impl HoverWait {
    fn received(&mut self) -> bool {
        self.sent = self.sent.saturating_sub(1);
        let fresh = self.stale == 0;
        self.stale = self.stale.saturating_sub(1);
        fresh
    }
}

/// Что показывает клиент.
#[derive(Default)]
pub(super) struct Paths {
    ships_wait: HoverWait,
    rocks_wait: HoverWait,
    // Указатель до прихода ответа мира. Не изменяет принятый маршрут.
    serial: u64,
    pending: Option<(u64, [f32; 2], [f32; 2])>,
    /// Свой путь (режим приказов).
    own: Option<Seen>,
    /// Смена приказа повторным щелчком: когда и значок прежнего приказа — он стоит, пока ждём двойной щелчок.
    pub(super) choice: Option<(u64, PathEnd)>,
    /// Объект под мышью на прошлом кадре и чей путь на радаре.
    hover: PathHover,
    line: Line,
    /// Чужой корабль: последний запрошенный номер, показанный путь и концы прежних путей.
    ship_want: Option<ShipId>,
    ship: Option<Seen>,
    ends: Vec<OldEnd>,
    /// Астероид под мышью: запрошенный номер и ответ.
    ast_want: Option<u32>,
    ast: Option<AsteroidPath>,
    /// Режим приказов на прошлом кадре: вход в него — запрос своего пути.
    orders: bool,
    /// Непрерывные ходы: пошли новые сутки — пути просить снова, показанные стоят до ответа.
    again: bool,
    /// Какие траектории сервер шлёт этому подключению: «фактические» или «классические».
    pub(super) actual: bool,
}

impl Paths {
    /// У записанной плёнки нет прогноза маршрутов. Вернувшись, запросим актуальные.
    pub(super) fn enter_replay(&mut self) {
        self.day_start();
        self.hover = PathHover::Empty;
        self.line = Line::None;
        self.ast_want = None;
        self.ast = None;
        self.again = false;
        self.ships_wait.stale = self.ships_wait.sent;
        self.rocks_wait.stale = self.rocks_wait.sent;
    }

    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn accept(&mut self, serial: u64) {
        if self.pending.is_some_and(|p| p.0 == serial) {
            self.pending = None;
        }
    }

    /// Под мышью другой объект: что убрать и чей путь просить у сервера.
    fn hover(&mut self, h: PathHover) -> Option<PathTarget> {
        if std::mem::replace(&mut self.hover, h) == h {
            return None;
        }
        // Путь астероида — только пока он под мышью.
        self.ast_want = None;
        self.ast = None;
        if self.line == Line::Asteroid {
            self.line = Line::None;
        }
        match h {
            PathHover::Empty => {
                self.drop_ship();
                self.line = Line::None;
                None
            }
            PathHover::Other => None,
            PathHover::Own => {
                self.line = Line::Own;
                None
            }
            PathHover::Ship(id) => {
                self.ship_want = Some(id);
                self.line = Line::Ship;
                Some(PathTarget::Ship(id))
            }
            PathHover::Asteroid(id) => {
                self.ast_want = Some(id);
                self.line = Line::Asteroid;
                Some(PathTarget::Asteroid(id))
            }
        }
    }

    /// Чужой путь целиком: точки, значок конца, число суток, линия на радаре.
    fn drop_ship(&mut self) {
        self.ship_want = None;
        self.ship = None;
        self.ends.clear();
        if self.line == Line::Ship {
            self.line = Line::None;
        }
    }

    /// Путь чужого корабля от сервера: точки прежнего сменяются, его значок конца и число суток остаются. Пути нет (стоит
    /// на месте, отказ) — прежний путь как был; в непрерывных ходах путь того же корабля при этом кончился.
    fn ship_reply(&mut self, p: ShipPath, lead: Option<i32>) {
        if self.ship_want != Some(p.ship) {
            return;
        }
        if p.refused || p.nodes.is_empty() {
            if let Some(lead) = lead
                && self.ship.as_ref().is_some_and(|s| s.path.ship == p.ship)
            {
                renew(&mut self.ship, p, lead);
            }
            return;
        }
        self.ends.retain(|e| e.ship != p.ship);
        let id = p.ship;
        let seen = Seen {
            path: p,
            lead: lead.unwrap_or(0),
        };
        if let Some(old) = self.ship.replace(seen).map(|s| s.path)
            && old.ship != id
            && let Some(at) = old.nodes.last()
        {
            self.ends.push(OldEnd {
                ship: old.ship,
                at: *at,
                end: old.end,
                days: old.days,
            });
        }
    }

    /// Вход в режим приказов: наведение плёнки кончилось, путь чужого корабля под неподвижной мышью просится заново — с
    /// показом его карточки.
    fn orders_start(&mut self) {
        self.drop_ship();
        if matches!(self.hover, PathHover::Ship(_)) {
            self.hover = PathHover::Empty;
        }
    }

    fn day_start(&mut self) {
        self.own = None;
        self.choice = None;
        // Чужой путь убирает и конец хода.
        self.drop_ship();
        // Запросить новый приказ и при пропуске плёнки без промежуточного кадра.
        self.orders = false;
    }

    fn next_day(&mut self) {
        if self.own.as_mut().is_some_and(|s| !s.next_day()) {
            self.own = None;
        }
        self.ends.clear();
        let hover = self.hover;
        if !(self.ship.as_mut())
            .is_some_and(|s| hover == PathHover::Ship(s.path.ship) && s.next_day())
        {
            self.drop_ship();
        }
        self.again = true;
    }

    /// Путь чужого корабля под неподвижной мышью — снова, от нового места.
    fn hover_again(&mut self) -> Option<PathTarget> {
        let PathHover::Ship(id) = self.hover else {
            return None;
        };
        self.ship_want = Some(id);
        self.line = Line::Ship;
        Some(PathTarget::Ship(id))
    }
}

/// Точки пути корабля: узел и картинка — 1 `Path1` (первый кусок), 2 `Path2` (дальше), 3 `Path3` (конец
/// куска — граница суток). Куски — по концам суток `day_ends` (их нет — по [`CHUNK`] узлов); кусок проходится с конца к
/// началу, точка ставится, если она дальше `gap` от прежней поставленной этого куска; в самом конце пути точки нет (там
/// значок конца). `scale` — точек экрана на единицу мира.
pub(super) fn ship_marks(
    nodes: &[[f32; 2]],
    day_ends: &[u32],
    scale: f32,
    gap: f32,
) -> Vec<(usize, u8)> {
    let n = nodes.len();
    let ends = chunk_ends(n, day_ends);
    let gap2 = (gap / scale.max(1e-6)).powi(2);
    let d2 = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
    let mut out = Vec::new();
    let mut start = 0;
    for (k, &end) in ends.iter().enumerate() {
        if end <= start {
            continue;
        }
        let last = end - 1;
        let mut prev = nodes[last];
        if last != n - 1 {
            out.push((last, 3));
        }
        for i in (start..last).rev() {
            if d2(nodes[i], prev) > gap2 {
                out.push((i, if k == 0 { 1 } else { 2 }));
                prev = nodes[i];
            }
        }
        start = end;
    }
    out
}

/// Длина пути в подписи: сумма расстояний между соседними точками пунктира внутри каждого
/// куска — с его последнего узла (у последнего куска — конец пути, хотя точки там нет) к началу, по узлам дальше `gap`
/// от прежней точки; между кусками и от корабля до первого узла не считается. Единицы — мира, сумма в `f32`.
pub(super) fn dotted_length(nodes: &[[f32; 2]], day_ends: &[u32], scale: f32, gap: f32) -> f32 {
    let n = nodes.len();
    let gap2 = (gap / scale.max(1e-6)).powi(2);
    let d2 = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
    let mut sum = 0.0f32;
    let mut start = 0;
    for end in chunk_ends(n, day_ends) {
        if end <= start {
            continue;
        }
        let mut prev = nodes[end - 1];
        for i in (start..end - 1).rev() {
            let d = d2(nodes[i], prev);
            if d > gap2 {
                sum += d.sqrt();
                prev = nodes[i];
            }
        }
        start = end;
    }
    sum
}

/// Концы кусков пути: по концам суток `day_ends`, их нет — по [`CHUNK`] узлов; последний — конец пути.
fn chunk_ends(n: usize, day_ends: &[u32]) -> Vec<usize> {
    let mut ends: Vec<usize> = day_ends
        .iter()
        .map(|&e| (e as usize).min(n))
        .filter(|&e| e > 0)
        .collect();
    ends.dedup();
    if ends.is_empty() {
        ends = (1..=n.div_ceil(CHUNK))
            .map(|k| (k * CHUNK).min(n))
            .collect();
    }
    if n > 0 && ends.last() != Some(&n) {
        ends.push(n);
    }
    ends
}

/// Точки пути астероида: первые [`ASTEROID_DOTS`] положений по порядку, точка — дальше `gap` от прежней;
/// первые [`ASTEROID_DAY`] — `Path1`, дальше — `Path2`.
pub(super) fn asteroid_marks(points: &[[f32; 2]], scale: f32, gap: f32) -> Vec<(usize, u8)> {
    let gap2 = (gap / scale.max(1e-6)).powi(2);
    let mut out = Vec::new();
    let mut prev: Option<[f32; 2]> = None;
    for (i, p) in points.iter().take(ASTEROID_DOTS).enumerate() {
        if prev.is_none_or(|q| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) > gap2) {
            out.push((i, if i < ASTEROID_DAY { 1 } else { 2 }));
            prev = Some(*p);
        }
    }
    out
}

/// Значок конца пути.
pub(super) fn end_key(e: PathEnd) -> &'static str {
    match e {
        PathEnd::Move => "Bm.PI.PathEndMove",
        PathEnd::Landing => "Bm.PI.PathEndLanding",
        PathEnd::JumpHole => "Bm.PI.PathEndJumpHole",
        PathEnd::FollowNear => "Bm.PI.PathEndFollowNear",
        PathEnd::FollowMin => "Bm.PI.PathEndFollowMin",
        PathEnd::FollowMax => "Bm.PI.PathEndFollowMax",
        PathEnd::Kamikaze => "Bm.PI.PathEndKamikaze",
        PathEnd::AutoBattle => "Bm.PI.PathEndAutoBattle",
    }
}

/// Все картинки пути — для заказа заранее.
pub(super) fn keys() -> Vec<&'static str> {
    let mut v = vec!["Bm.PI.Path1", "Bm.PI.Path2", "Bm.PI.Path3"];
    for e in [
        PathEnd::Move,
        PathEnd::Landing,
        PathEnd::JumpHole,
        PathEnd::FollowNear,
        PathEnd::FollowMin,
        PathEnd::FollowMax,
        PathEnd::Kamikaze,
        PathEnd::AutoBattle,
    ] {
        v.push(end_key(e));
    }
    v
}

/// Предмет под мышью: запись для карточки, центр и размер на экране.
pub(super) type ItemUnder = (mv_proto::ItemInfo, (i32, i32), (i32, i32), bool);

impl Game {
    pub(super) fn requested_course(&mut self, c: &mv_proto::Cmd) -> Option<u64> {
        use mv_proto::Cmd;
        if !self.flow.on || !self.order_mode() {
            return None;
        }
        let ship = self.me.as_ref()?.ship;
        let (planets, ships) = self.film.as_ref()?.sample(mv_film::FRAMES - 1);
        let start = ships.iter().find(|p| p.id == ship)?;
        let dest = match *c {
            Cmd::MoveTo { x, y }
            | Cmd::MoveClick { x, y }
            | Cmd::MoveStar { x, y }
            | Cmd::Hole { x, y, .. } => [x as f32, y as f32],
            Cmd::LandAt { planet, x, y } => {
                let p = planets.iter().find(|p| p.id == planet)?;
                [p.x + x as f32, p.y + y as f32]
            }
            Cmd::Land { planet } => {
                let p = planets.iter().find(|p| p.id == planet)?;
                [p.x, p.y]
            }
            Cmd::Dock { station, x, y } => {
                let p = ships.iter().find(|p| p.id == station)?;
                [p.x + x as f32, p.y + y as f32]
            }
            Cmd::Follow { ship, .. } | Cmd::Pursue { ship } => {
                let p = ships.iter().find(|p| p.id == ship)?;
                [p.x, p.y]
            }
            _ => return None,
        };
        self.paths.serial = self.paths.serial.wrapping_add(1);
        self.paths.pending = Some((self.paths.serial, [start.x, start.y], dest));
        Some(self.paths.serial)
    }

    /// Заказать картинки пути (раз на звезду).
    pub(super) fn want_path_art(&mut self) {
        for k in keys() {
            if let Some(p) = self.db.as_ref().and_then(|d| d.key_path(k)) {
                self.want(&format!("fx:{k}"), vec![p]);
            }
        }
    }

    pub(super) fn path_reply(&mut self, p: ShipPath, lead: i32) {
        let me = self.me.as_ref().map(|m| m.ship);
        if Some(p.ship) != me {
            if self.paths.ships_wait.received() && self.replay.is_none() {
                self.paths.ship_reply(p, self.flow.on.then_some(lead));
            }
            return;
        }
        if self.replay.is_some() {
            return;
        }
        if self.flow.on {
            renew(&mut self.paths.own, p, lead);
        } else {
            self.paths.own =
                (!p.refused && !p.nodes.is_empty()).then_some(Seen { path: p, lead: 0 });
        }
    }

    /// Непрерывные ходы: сколько итогов суток ждёт показа. Ответ о пути за ними не стоит — он достраивается их
    /// плёнками. `None` — они уводят корабль в другую звезду: тогда по порядку.
    pub(super) fn days_ahead(&self) -> Option<i32> {
        if !self.flow.on {
            return None;
        }
        let star = self.film.as_ref()?.star;
        let mut days = 0;
        for (m, ..) in &self.held {
            if let ServerMsg::DayResult { film, me, .. } = m {
                if film.star != star || me.hyper_to.is_some() {
                    return None;
                }
                days += 1;
            }
        }
        Some(days)
    }

    /// Путь от корабля, каким он виден сейчас. По готовности — как прислал сервер.
    fn path_ahead(&self, s: &Seen) -> Ahead {
        let film = self.film.as_ref().filter(|_| self.flow.on);
        let Some(film) = film else {
            return Ahead {
                path: s.path.clone(),
                film: 0,
                planet: s.path.planet.clone().map(|g| (g, 0.0)),
            };
        };
        let next = self.held.iter().filter_map(|(m, ..)| match m {
            ServerMsg::DayResult { film, .. } => Some(film),
            _ => None,
        });
        let queued = usize::try_from(s.lead).unwrap_or(0);
        let films: Vec<&Film> = std::iter::once(film).chain(next.take(queued)).collect();
        let now = (self.frame_f()).unwrap_or_else(|| f32::from(self.frame()));
        let nodes: Vec<_> = (films.iter().enumerate())
            .map(|(k, f)| film_nodes(f, s.path.ship, if k == 0 { now } else { -1.0 }))
            .collect();
        let planet = s.path.planet.as_ref().map(|g| {
            let step = g.step.max(1) as usize;
            let last = usize::from(FRAMES - 1);
            let at = |k: usize| {
                let p = films.get(k / step)?.planets.iter().find(|p| p.id == g.id)?;
                let (x, y) = p.at((k % step * last / step) as u16);
                Some([x, y])
            };
            let track = planet_track(g, s.lead, at);
            let g = PathPlanet { track, ..*g };
            (g, now / last as f32 * step as f32)
        });
        Ahead {
            path: joined(s, &nodes),
            film: nodes[0].len(),
            planet,
        }
    }

    /// Ответ сервера: путь и карточка астероида — если он всё ещё под мышью.
    pub(super) fn asteroid_reply(&mut self, a: AsteroidPath) {
        if self.paths.rocks_wait.received()
            && self.replay.is_none()
            && self.paths.ast_want == Some(a.id)
        {
            self.paths.ast = (!a.refused).then_some(a);
        }
    }

    /// Начало суток: свой и чужой пути убираются; путь под неподвижной мышью просит заново вход в режим приказов.
    pub(super) fn path_day_start(&mut self) {
        self.paths.day_start();
    }

    /// Пошли сутки в звезде `star`; прежняя плёнка ещё на месте. В непрерывных ходах граница суток не видна,
    /// и пути на ней стоят.
    pub(super) fn path_next_day(&mut self, star: u32) {
        if self.flow.on && self.film.as_ref().is_some_and(|f| f.star == star) {
            self.paths.next_day();
        } else {
            self.paths.day_start();
        }
    }

    fn path_ask(&mut self, t: PathTarget) {
        self.log_line(&format!("→ путь {t:?}"));
        match t {
            PathTarget::Ship(_) => self.paths.ships_wait.sent += 1,
            PathTarget::Asteroid(_) => self.paths.rocks_wait.sent += 1,
            PathTarget::Own => {}
        }
        let _ = self.cmd.send(ClientMsg::Path(t));
    }

    /// Режим приказов: экран системы, плёнка суток доиграна, не повтор и не экран планеты.
    fn order_mode(&self) -> bool {
        self.screen == Screen::System
            && !self.film_locks()
            && self.replay.is_none()
            && !self.planet_active()
            && self.me.as_ref().is_some_and(|m| m.hyper_to.is_none())
    }

    /// Кадр: вход в режим приказов — запрос своего пути; под мышью другой чужой корабль или астероид — запрос его пути.
    pub(super) fn paths_tick(&mut self, hover: PathHover) {
        if self.replay.is_some() {
            return;
        }
        let actual = crate::screens::settings::live().actual_paths;
        if self.paths.actual != actual {
            self.paths.actual = actual;
            let _ = self.cmd.send(ClientMsg::ActualPaths(actual));
            // Показанные пути — прежнего вида: просим заново.
            self.paths.orders = false;
        }
        let orders = self.order_mode();
        if orders && !self.paths.orders {
            self.paths.orders_start();
            self.path_ask(PathTarget::Own);
        } else if orders && self.paths.again {
            self.path_ask(PathTarget::Own);
            if let Some(t) = self.paths.hover_again() {
                self.path_ask(t);
            }
        }
        self.paths.again = false;
        self.paths.orders = orders;
        if let Some(t) = self.paths.hover(hover) {
            self.path_ask(t);
        }
    }

    /// Путь для радара: последнего наведённого — своего корабля, чужого, астероида.
    pub(super) fn radar_paths(&self) -> Vec<Vec<(f32, f32)>> {
        let p = &self.paths;
        let nodes = match p.line {
            Line::None => None,
            Line::Own => (p.own.as_ref())
                .filter(|_| self.order_mode())
                .map(|s| self.path_ahead(s).path.nodes),
            Line::Ship => (p.ship.as_ref())
                .filter(|s| p.ship_want == Some(s.path.ship))
                .map(|s| self.path_ahead(s).path.nodes),
            Line::Asteroid => p
                .ast
                .as_ref()
                .filter(|a| p.ast_want == Some(a.id))
                .map(|a| a.points.clone()),
        };
        nodes
            .map(|n| n.iter().map(|p| (p[0], p[1])).collect())
            .into_iter()
            .collect()
    }

    /// Карточка астероида под мышью: имя и текст от сервера; ответа ещё нет — карточки нет.
    pub(super) fn asteroid_card(&self, pos: (f32, f32)) -> Option<(String, String)> {
        let a = self.paths.ast.as_ref()?;
        (self.paths.ast_want == Some(a.id)).then(|| {
            let (_, ships) = self.poses();
            let me = self.my_pose(&ships).map(|p| (p.x, p.y));
            let text = asteroid_text(me, self.radar_range(), pos, &a.text, |k| {
                self.planet_ui.as_ref()?.lang(k)
            });
            (a.name.clone(), text)
        })
    }

    /// Астероид под мышью.
    pub(super) fn asteroid_under(&self) -> Option<u32> {
        if self.screen != Screen::System || self.planet_active() {
            return None;
        }
        let film = self.film.as_ref()?;
        let rocks = film.sample_asteroids(self.frame()).into_iter();
        rocks.map(|p| p.id).find(|&id| self.rock_hit(id))
    }

    /// Астероид `id` на экране: центр, размер холста и точка мира.
    pub(super) fn asteroid_spot(&self, gfx: &Gfx, id: u32) -> Option<AstSpot> {
        let rocks = self.film.as_ref()?.sample_asteroids(self.frame());
        let p = rocks.into_iter().find(|p| p.id == id)?;
        let art = self.scene.asteroids.iter().find(|a| a.id == id)?;
        let (_, sh) = self.art_tex(&art.key)?;
        let side = |v: u32| (v as f32 * self.zoom) as i32;
        Some((
            self.card_center(gfx, p.x, p.y),
            (side(sh.canvas.0), side(sh.canvas.1)),
            (p.x, p.y),
        ))
    }

    /// Предмет в космосе под мышью.
    pub(super) fn item_under(&self, gfx: &Gfx) -> Option<u32> {
        if self.screen != Screen::System || self.planet_active() {
            return None;
        }
        let (wx, wy) = self.to_world(gfx, self.mouse.0, self.mouse.1);
        self.item_at(wx, wy).map(|i| i.id)
    }

    /// Карточка предмета `id`: запись, центр и размер на экране, дальше ли радара.
    /// Предмет без записи (сервер старше 107) — `None`; на плёнке (`film`) — и появившийся в эти сутки, а записи — на их
    /// начало.
    pub(super) fn item_card(&self, gfx: &Gfx, id: u32, film: bool) -> Option<ItemUnder> {
        let star = self.star.as_ref()?;
        let (x, y) = self.item_spot(self.scene.items.iter().find(|i| i.id == id)?)?;
        if film && self.fx.drop_at(id, self.frame()).is_some() {
            return None;
        }
        let morning = self.morning().filter(|_| film);
        let known = (morning.into_iter().flat_map(|m| &m.items))
            .chain(star.gone.iter().filter(|_| film))
            .chain(&star.items);
        let info = known.filter(|i| i.id == id).find_map(|i| i.info.clone())?;
        let side = (ITEM_SIDE * self.zoom) as i32;
        let me_at = self.my_pose(&self.poses().1).map(|p| (p.x, p.y));
        let range = (self.replay.as_ref()).map_or_else(|| self.radar_range(), |r| r.range);
        let far = !crate::screens::radar::in_range(me_at, range, x, y);
        Some((info, self.card_center(gfx, x, y), (side, side), far))
    }

    /// Первый по списку звезды предмет, в прямоугольник картинки которого попала точка мира.
    pub(super) fn item_at(&self, wx: f32, wy: f32) -> Option<&super::scene::ItemArt> {
        let film = self.film_locks() || self.replay.is_some();
        self.scene.items.iter().find(|i| {
            (film || !i.gone) && self.item_spot(i).is_some_and(|at| in_item(at, (wx, wy)))
        })
    }

    /// Пути на карте: свой — в режиме приказов, чужой и астероид — пока под мышью. Под кораблями; решётка волны
    /// «Бертора» — между точками своего пути и его концом.
    pub(super) fn draw_paths(
        &mut self,
        gfx: &mut Gfx,
        out: &mut Vec<Draw>,
        star: &mv_proto::StarView,
    ) {
        // До снимка карты убираются и свой путь, и след наведения на собеседника или астероид. Иначе старый путь останется под окном до следующего сдвига камеры.
        if self.hail_open() {
            self.draw_waves(gfx, out);
            return;
        }
        if let Some((_, a, b)) = self.paths.pending
            && self.order_mode()
        {
            let start = self.to_screen(gfx, a[0], a[1]);
            let end = self.to_screen(gfx, b[0], b[1]);
            let d = (end.0 - start.0, end.1 - start.1);
            let n = (d.0.hypot(d.1) / 10.).ceil().clamp(1., 512.) as usize;
            for k in 0..=n {
                let t = k as f32 / n as f32;
                Self::rect(
                    gfx,
                    out,
                    start.0 + t * d.0 - 1.5,
                    start.1 + t * d.1 - 1.5,
                    3.,
                    3.,
                    [1., 0.8, 0.2, 1.],
                );
            }
            self.label(
                gfx,
                out,
                "Ожидаем приказ",
                13,
                end.0,
                end.1 + 14.,
                [1., 0.86, 0.4, 1.],
                true,
            );
        }
        let own = self.paths.own.as_ref().filter(|_| self.order_mode());
        let own = own.map(|s| self.path_ahead(s));
        let other = self.paths.ship.as_ref().map(|s| self.path_ahead(s));
        for e in self.paths.ends.clone() {
            self.draw_path_end(gfx, out, e.at, (e.end, self.now_ms), e.days, None);
        }
        let ghosts = own.iter().chain(other.iter());
        let ghosts: Vec<_> = ghosts.filter_map(|p| p.planet.as_ref()).collect();
        if ghosts.is_empty() {
            self.holo_want.clear();
        } else {
            for (g, now) in ghosts {
                if let Some(p) = star.planets.iter().find(|p| p.id == g.id) {
                    self.draw_path_planet(gfx, out, g, *now, p);
                }
            }
        }
        // Глубины: точки чужого пути 18, его конец 17; точки своего и астероида 16; решётка `Hex` и
        // конец своего 15.
        if let Some(p) = &other {
            self.draw_path_dots(gfx, out, p);
            self.draw_ship_end(gfx, out, p);
        }
        if let Some(p) = &own {
            self.draw_path_dots(gfx, out, p);
        }
        if let Some(a) = self.paths.ast.clone()
            && self.paths.ast_want == Some(a.id)
        {
            for (i, k) in asteroid_marks(&a.points, self.zoom, ASTEROID_GAP) {
                self.path_dot(gfx, out, a.points[i], k);
            }
        }
        self.draw_waves(gfx, out);
        if let Some(p) = &own {
            self.draw_ship_end(gfx, out, p);
        }
    }

    fn path_dot(&self, gfx: &Gfx, out: &mut Vec<Draw>, at: [f32; 2], kind: u8) {
        let key = match kind {
            1 => "fx:Bm.PI.Path1",
            2 => "fx:Bm.PI.Path2",
            _ => "fx:Bm.PI.Path3",
        };
        // Точка — в целых координатах узла, центр картинки в узле.
        let c = self.to_screen(gfx, at[0].trunc(), at[1].trunc());
        self.path_sprite(gfx, out, key, c, self.now_ms);
    }

    /// Картинка пути центром в точке экрана — в родном размере при любом масштабе вида: точки и значок — метки
    /// интерфейса. Лист `.gai` — кадр через `ms` от начала анимации, одиночная `.gi` — целиком.
    fn path_sprite(&self, gfx: &Gfx, out: &mut Vec<Draw>, key: &str, c: (f32, f32), ms: u64) {
        let (t, size, uv) = if let Some((t, sh)) = self.art_tex(key) {
            let f = sh.frame_at(0, ms, 50);
            (t, (sh.canvas.0 as f32, sh.canvas.1 as f32), sh.uv(f))
        } else if let Some(Some(t)) = self.tex.get(key).copied() {
            (t, gfx.tex_size(t), [0.0, 0.0, 1.0, 1.0])
        } else {
            return;
        };
        out.push(Draw {
            tex: t,
            pipe: Pipe::Sprite,
            inst: Inst {
                center: [c.0, c.1],
                half: [size.0 / 2.0, size.1 / 2.0],
                rot: 0.0,
                color: [1.0; 4],
                extra: [0.0; 4],
                uv,
            },
        });
    }

    fn draw_path_dots(&self, gfx: &Gfx, out: &mut Vec<Draw>, a: &Ahead) {
        let p = &a.path;
        for (i, k) in ship_marks(&p.nodes, &p.day_ends, self.zoom, SHIP_GAP) {
            self.path_dot(gfx, out, p.nodes[i], k);
        }
    }

    /// Конец пути корабля: значок и подпись.
    fn draw_ship_end(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>, a: &Ahead) {
        let p = &a.path;
        let Some(end) = p.nodes.last() else {
            return;
        };
        let own = self.me.as_ref().is_some_and(|m| m.ship == p.ship);
        let icon = if own {
            path_icon(p.end, self.paths.choice, self.now_ms, double_click_ms())
        } else {
            (p.end, self.now_ms)
        };
        let label = path_label(
            p,
            a.film,
            own && crate::screens::settings::live().view_path_length,
            self.zoom,
        );
        self.draw_path_end(gfx, out, *end, icon, p.days, Some(label));
    }

    /// Конец пути: значок (`icon` — какой и мс его анимации) и число суток — `конец + (20, −32)`, влево.
    fn draw_path_end(
        &mut self,
        gfx: &mut Gfx,
        out: &mut Vec<Draw>,
        end: [f32; 2],
        icon: (PathEnd, u64),
        days: u32,
        label: Option<String>,
    ) {
        let c = self.to_screen(gfx, end[0].trunc(), end[1].trunc());
        self.path_sprite(gfx, out, &format!("fx:{}", end_key(icon.0)), c, icon.1);
        if days > 0 {
            self.label(
                gfx,
                out,
                &label.unwrap_or_else(|| days.to_string()),
                13,
                c.0 + 20.0,
                c.1 - 32.0,
                [1.0, 1.0, 1.0, 1.0],
                false,
            );
        }
    }
}

/// Интервал двойного щелчка пользователя Windows.
#[cfg(windows)]
pub(super) fn double_click_ms() -> u64 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDoubleClickTime() -> u32;
    }
    // Системный запрос без указателей и без изменения состояния.
    u64::from(unsafe { GetDoubleClickTime() })
}
#[cfg(not(windows))]
pub(super) fn double_click_ms() -> u64 {
    500
}

/// Значок своего приказа по кораблю и мс его анимации. `choice` — приказ сменён повторным щелчком: пока ждём
/// двойной щелчок (интервал + 50 мс), стоит значок прежнего приказа, потом — нового с первого кадра.
fn path_icon(
    end: PathEnd,
    choice: Option<(u64, PathEnd)>,
    now: u64,
    interval: u64,
) -> (PathEnd, u64) {
    if matches!(
        end,
        PathEnd::FollowNear | PathEnd::FollowMin | PathEnd::FollowMax | PathEnd::AutoBattle
    ) && let Some((start, old)) = choice
    {
        let since = start + interval + 50;
        return match now.checked_sub(since) {
            Some(ms) => (end, ms),
            None => (old, now),
        };
    }
    (end, now)
}

/// Подпись пути: сутки; у своего полёта при настройке длины — `сутки (длина)`, длина — по точкам пунктира
/// ([`dotted_length`]), `Round` к чётному. Первые
/// `film` узлов — остаток идущей плёнки — длину не меняют, иначе число бежало бы всю плёнку.
fn path_label(p: &ShipPath, film: usize, length: bool, scale: f32) -> String {
    if length && p.end == PathEnd::Move {
        let ends = p.day_ends.iter().map(|e| e.saturating_sub(film as u32));
        let ends: Vec<u32> = ends.filter(|&e| e > 0).collect();
        let d = dotted_length(&p.nodes[film..], &ends, scale, SHIP_GAP);
        format!("{} ({})", p.days, d.round_ties_even() as i64)
    } else {
        p.days.to_string()
    }
}

/// «Показанная» цель сообщений — пара id (корабль, планета).
pub(super) type Shown = Option<(u32, u32)>;

/// Щелчок по значку сообщения: «показанная» пара целей `shown` — корабль и планета, одна на всю
/// полосу — сдвигается на следующую по местам сообщения, негодная (нет в звезде на экране, `planets` и `ships` — её
/// положения) пробуется дальше, всего до трёх раз. Итог — последняя проверенная пара и точка цели, если нашлась.
pub(super) fn message_next(
    mut shown: Shown,
    m: &mv_proto::MessageInfo,
    planets: &[mv_film::Pose],
    ships: &[mv_film::Pose],
) -> (Shown, Option<(f32, f32)>) {
    // Место после места показанного; 0 («нет цели») сравнивается наравне с id.
    let after = |ids: &[u32; 3], id: u32| {
        (ids.iter().position(|&x| x == id)).map_or(0, |i| ids[(i + 1) % ids.len()])
    };
    let one = |ship: u32, planet: u32| if ship != 0 { (ship, 0) } else { (0, planet) };
    for _ in 0..3 {
        let next = match shown {
            Some((s, p)) => (after(&m.ships, s), after(&m.planets, p)),
            None => (0, 0),
        };
        let goal = if next == (0, 0) {
            one(m.ships[0], m.planets[0])
        } else {
            one(next.0, next.1)
        };
        shown = Some(goal).filter(|g| *g != (0, 0));
        let at = |list: &[mv_film::Pose], id: u32| {
            (list.iter().find(|p| id != 0 && p.id == id)).map(|p| (p.x, p.y))
        };
        if let Some(spot) = at(ships, goal.0).or_else(|| at(planets, goal.1)) {
            return (shown, Some(spot));
        }
    }
    (shown, None)
}
