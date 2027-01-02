//! План дня корабля: приказ превращается в путь и исход.
//!
//! Планирование читает мир и ничего не меняет; исход применяет `sim.rs`. Все «случайные» выборы — остатки от
//! деления зёрен, поэтому план зависит только от мира и номера дня.

use crate::model::*;
use crate::path::*;
use crate::speed::{WEAPON_FIRST, WEAPON_LAST, lerp_clamped, round_even};
use std::collections::BTreeMap;

/// Чем кончается день корабля.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// Идёт дальше; приказ остаётся.
    Move,
    /// Долетел до точки: приказ снят.
    Arrived,
    /// Сел на планету на шаге `stop`.
    Land(PlanetId),
    /// Причалил к станции или кораблю на шаге `stop`.
    Dock(ShipId),
    /// Закончил путь ухода: переходит в гиперпространство к звезде.
    Depart { to: StarId, days: u32 },
    /// Вошёл в чёрную дыру на стороне `side`.
    HoleEnter { hole: u32, side: u32 },
    /// Вышел из чёрной дыры.
    HoleExit,
    /// Вышел из гипера в звезде.
    JumpArrive,
    /// Ждёт в гипере: счётчик дней уменьшился.
    HyperWait,
    /// Телепорт: уход в гипер; к звезде `to` (своя — «телепорт на месте»).
    TeleportOut { to: StarId },
    /// Телепорт: приход из гипера в начале суток в точке приказа.
    TeleportIn,
    /// Телепорт в той же звезде без гипера (`d` ≤ 0): с шага `half` — в точке приказа.
    TeleportHere { half: usize },
    /// Взлетел: планета и стыковка сняты.
    TakeOff,
    /// Приказ потерял смысл (нет цели, нет двигателя): снят, корабль стоит.
    Clear,
}

/// План одного корабля на день.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Положение и курс в кадре 0.
    pub start: Node,
    /// Узлы пути (не больше `max_nodes`).
    pub nodes: Vec<Node>,
    /// Сколько узлов корабль займёт за день (положение в конце — узел `stop`; 0 — остаётся в начале).
    pub stop: usize,
    pub end: End,
    /// Новый приказ корабля после дня.
    pub order: Order,
    /// Признак «абсолютный» нового приказа, если план его меняет.
    pub absolute: Option<bool>,
    /// Шаги дня, на которых корабль втягивал предмет крюком и стоял, по возрастанию: плёнка
    /// ставит узлы пути на их настоящие шаги — корабль в ролике останавливается на втягивании.
    pub idle_at: Vec<usize>,
    /// Приход похищенного базой `CB` в её точку: точка базы — эффект `Effect.CBAbductEffect`.
    pub abduct_at: Option<(f64, f64)>,
    /// Новая вспомогательная точка расталкивания, если план её пишет.
    pub rep: Option<Pt>,
    /// Ведомый, чья цель уходит из звезды ([`World::followers_left`]): `stop` и приказ до снятия следования — на случай,
    /// если втягивание крюком задержит вход цели в дыру.
    pub before_left: Option<(usize, Order)>,
    /// Форсаж снят, хотя корабль никуда не ушёл: начатый уход в гипер прервал перегруз ([`crate::combat`]).
    pub burn_off: bool,
}

impl Plan {
    pub(crate) fn new(s: &Ship) -> Plan {
        Plan {
            start: Node {
                x: s.x,
                y: s.y,
                h: s.angle,
            },
            nodes: Vec::new(),
            stop: 0,
            end: End::Move,
            order: s.order,
            absolute: None,
            idle_at: Vec::new(),
            abduct_at: None,
            rep: None,
            before_left: None,
            burn_off: false,
        }
    }

    /// Когда корабль с этим планом уходит из звезды: телепорт — до
    /// первого шага, прыжок и вход в дыру — на шаге последнего узла (на шагах втягивания крюком корабль стоит).
    pub(crate) fn leave_step(&self) -> usize {
        if matches!(self.end, End::TeleportOut { .. }) {
            return 0;
        }
        let stop = self.stop.min(self.nodes.len());
        let mut k = stop;
        while k - self.idle_at.iter().filter(|&&i| i < k).count() < stop {
            k += 1;
        }
        k + 1
    }

    /// Положение и курс в конце дня.
    pub fn finish(&self) -> Node {
        if self.stop == 0 {
            self.start
        } else {
            self.nodes[self.stop - 1]
        }
    }

    fn with_nodes(mut self, nodes: Vec<Node>, steps: usize) -> Plan {
        self.stop = nodes.len().min(steps);
        self.nodes = nodes;
        self
    }
}

/// Куда садится корабль: на планету (хвост пути внутри диска) или к станции (хвост ровно в точке стыковки).
enum Goal {
    Planet {
        id: PlanetId,
        at: Pt,
        radius: f64,
    },
    Dock {
        id: ShipId,
        at: Pt,
    },
    /// Цель стыковки ушла из звезды, а приказ держит замок скрипта: лететь, не садясь.
    Gone,
}

impl Goal {
    /// Доводит ли путь `nodes` от места `me` приказ до конца. Стыковка — только с непустым путём.
    fn reached(&self, me: Pt, nodes: &[Node]) -> Option<End> {
        let tail = nodes.last().map_or(me, Node::pt);
        match *self {
            Goal::Planet { id, at, radius } => {
                (dist2(tail, at) <= radius * radius + 1.0).then_some(End::Land(id))
            }
            Goal::Dock { id, at } => {
                (!nodes.is_empty() && dist(tail, at) < 1e-6).then_some(End::Dock(id))
            }
            Goal::Gone => None,
        }
    }
}

/// Приказ «телепорт», который начало суток снимает: корабль в обычном космосе без двигателя или бака, не под замком скрипта. Пустое снаряжение — его нет в исходных данных (как у [`World::day_speed`]).
pub(crate) fn teleport_refused(s: &Ship) -> bool {
    let has = |kind| {
        let mut worn = s.gear.equipment.iter();
        worn.any(|i| i.kind == kind && i.installed)
    };
    s.order.kind == OrderKind::Teleport
        && crate::targets::in_space(s)
        && !s.gear.is_empty()
        && s.ai.script_absolute == 0
        && !(has(crate::speed::ENGINE) && has(crate::speed::TANK))
}

/// Условия дня одной звезды.
pub struct Ctx<'a> {
    pub star: &'a Star,
    pub steps: usize,
    /// Номер дня `T` (в формулах зёрен).
    pub day: u32,
    /// В звезде есть корабль игрока.
    pub has_player: bool,
}

impl World {
    pub(crate) fn graph_radius(&self, p: &Planet) -> f64 {
        f64::from(if p.graph_radius > 0 {
            p.graph_radius
        } else {
            p.size
        })
    }

    /// Диаметр карты звезды: `2 · round(радиус орбиты последней планеты + её размер + 800)`, без планет —
    /// `2 · (радиус системы + 800)`. «Последняя» — по списку звезды, а не самая дальняя. Размер, а не радиус рисунка: у обычных планет они равны, у
    /// планет ExpPlanets — нет.
    ///
    /// Счёт заново — прыжок (уход, приход, сутки пути), свободный полёт, патруль у края, сбор группы, радар. Астероиды,
    /// новые дыры, следование, оценка флагмана, места и орбиты скрипта и образы фона берут [`World::kept_diameter`].
    pub fn map_diameter(&self, star: &Star) -> f64 {
        let routes = &self.rules.balance.routes;
        let last = (star.planets.iter().rev()).find_map(|p| self.planets.get(p));
        match last {
            Some(p) => 2.0 * (p.orbit_r + f64::from(p.size) + routes.margin).round_ties_even(),
            None => 2.0 * (star.sys_radius + routes.margin),
        }
    }

    /// Диаметр карты, запомненный у звезды: каким
    /// он был при создании галактики или при загрузке сохранения. Отличается от [`World::map_diameter`], только если
    /// скрипт мода с тех пор сменил планеты звезды.
    pub fn kept_diameter(&self, star: &Star) -> f64 {
        star.map_kept.unwrap_or_else(|| self.map_diameter(star))
    }

    /// Скрипт сейчас добавит звезде планету или сменит её орбиту либо размер: запомнить прежний диаметр карты, если он
    /// ещё не запомнен ([`World::kept_diameter`]).
    pub(crate) fn keep_diameter(&mut self, star: StarId) {
        let Some(z) = self.stars.get(&star).filter(|z| z.map_kept.is_none()) else {
            return;
        };
        let d = self.map_diameter(z);
        if let Some(z) = self.stars.get_mut(&star) {
            z.map_kept = Some(d);
        }
    }

    /// То же для звезды планеты `id`.
    pub(crate) fn keep_diameter_of(&mut self, id: PlanetId) {
        if let Some(star) = self.planets.get(&id).map(|p| p.star) {
            self.keep_diameter(star);
        }
    }

    /// Точка звезды `dest` в оценке суток пути: на краю карты текущей звезды прямо по
    /// направлению на `dest` — радиус — половина диаметра карты, координаты отброшены до целого. Не точка отправления
    /// прыжка: у той угол сдвинут по зёрнам ([`World::departure_point`]).
    pub fn edge_point(&self, s: &Ship, dest: StarId) -> Option<Pt> {
        let from = self.stars.get(&s.star)?;
        let to = self.stars.get(&dest)?;
        let o = polar(
            dir((from.x, from.y), (to.x, to.y)),
            self.map_diameter(from) / 2.0,
        );
        Some((o.0.trunc(), o.1.trunc()))
    }

    /// Точка отправления прыжка к звезде `dest`: записывается в точку приказа при выдаче.
    pub fn departure_point(&self, s: &Ship, dest: StarId) -> Option<Pt> {
        self.departure_from(s.star, s.seed, dest)
    }

    /// То же у корабля с зерном `seed` от звезды `from` (`MakeShipEnterStar` — не та, где он стоит).
    pub(crate) fn departure_from(&self, from: StarId, seed: u32, dest: StarId) -> Option<Pt> {
        let routes = &self.rules.balance.routes;
        let from = self.stars.get(&from)?;
        let to = self.stars.get(&dest)?;
        let b = dir((from.x, from.y), (to.x, to.y))
            + f64::from(rnd(
                (from.seed as u32)
                    .wrapping_add(seed)
                    .wrapping_mul(to.seed as u32),
                -routes.exit_angle,
                routes.exit_angle,
            ));
        let o = polar(b, self.map_diameter(from) / 2.0);
        Some((o.0.trunc(), o.1.trunc()))
    }

    /// Сколько дней длится перелёт между звёздами: `max(2, round(расстояние · 0,1) + 1)`.
    pub fn hyper_days(&self, from: StarId, to: StarId) -> u32 {
        let routes = &self.rules.balance.routes;
        let d = self.star_dist(from, to).unwrap_or(0.0);
        (((d * routes.hyper_factor).round_ties_even()) as i64 + 1).max(routes.hyper_min) as u32
    }

    /// Параметры движения корабля в этот день.
    fn motion(&self, s: &Ship, ctx: &Ctx) -> Motion {
        Motion::with_turn(&self.rules.balance.propulsion, s.speed, ctx.steps)
    }

    /// План корабля `id` на день; `None` — корабль в этот день не двигается и не в плёнке (на планете, станция).
    pub fn plan_ship(&self, id: ShipId, ctx: &Ctx) -> Option<Plan> {
        let s = self.ships.get(&id)?;
        // Телепорт — у станций тоже; пристыкованный и севший приказ не исполняют (переходят со станцией).
        if s.order.kind == OrderKind::Teleport && s.planet.is_none() && s.docked.is_none() {
            // Сутки снимают такой приказ раньше ([`World::drop_dead_teleports`]), здесь — показ пути.
            if teleport_refused(s) {
                let mut plan = Plan::new(s);
                plan.end = End::Clear;
                plan.order = Order::none();
                return Some(plan);
            }
            return Some(self.plan_teleport(s, ctx));
        }
        // Станция стоит, пока у неё нет приказа: обычный приказ приходит только от
        // скрипта и исполняется теми же формулами.
        if s.is_fixed() && s.order.kind == OrderKind::None && !s.hyper {
            return None;
        }
        if s.hyper {
            return Some(self.plan_hyper(s, ctx));
        }
        if s.planet.is_some() || s.docked.is_some() {
            if s.order.kind == OrderKind::TakeOff {
                // Перелёт «по очереди» с базы `CB`: взлёт сразу в гипер.
                if let Some(p) = self.plan_shuffle(s, ctx) {
                    return Some(p);
                }
                return Some(self.plan_takeoff(s, ctx));
            }
            // Стоит; пристыкованный — на месте хозяина ([`World::berth`]), севший на планету не виден.
            return s.planet.is_none().then(|| {
                let mut plan = Plan::new(s);
                if let Some(at) = self.berth(s) {
                    (plan.start.x, plan.start.y) = at;
                }
                plan
            });
        }
        let mut plan = Plan::new(s);
        let moving = matches!(
            s.order.kind,
            OrderKind::Fly
                | OrderKind::Land
                | OrderKind::Jump
                | OrderKind::Hole
                | OrderKind::Follow
        );
        if moving && s.speed <= 0.0 {
            // Под замком скрипта «нет приказа» отказывает: корабль стоит с прежним приказом.
            if s.ai.script_absolute == 0 {
                plan.end = End::Clear;
                plan.order = Order::none().keeping_point(&plan.order);
            }
            return Some(plan);
        }
        Some(match s.order.kind {
            OrderKind::Fly => self.plan_fly(s, ctx, plan),
            OrderKind::Land => self.plan_land(s, ctx, plan),
            OrderKind::Jump => self.plan_jump(s, ctx, plan),
            OrderKind::Hole => self.plan_hole(s, ctx, plan),
            // Следование — отдельным проходом (`plan_follow`), телепорт — `plan_teleport`.
            _ => plan,
        })
    }

    /// Место хозяина, куда пристыкованный встаёт в свои сутки: рейнджер,
    /// пират и обычный военный — у станции, флагман и игрок — у любого хозяина; хозяин на планете — место планеты.
    /// `None` — корабль остаётся в последнем узле пути стыковки до взлёта: транспорт, доминатор, дрон и NPC под
    /// управлением скрипта.
    fn berth(&self, s: &Ship) -> Option<Pt> {
        use crate::ai::view::{LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, View};
        let host = self.ships.get(&s.docked?)?;
        let moves = self.is_player_ship(s)
            || s.human
            || ((s.is_military_flagship()
                || (matches!(s.look.label, LABEL_RANGER | LABEL_PIRATE | LABEL_MILITARY)
                    && host.is_station()))
                && !crate::ai::stay::under_script(&View::light(self), s));
        moves.then(|| {
            (host.planet.and_then(|p| self.planets.get(&p)))
                .map_or((host.x, host.y), |p| p.pos_at(0.0))
        })
    }

    /// Телепорт: звезда `obj`, точка прихода `(x, y)`, дни перехода — состояние.
    /// В обычном космосе — уход (форсаж и путь снимаются), при `d` ≤ 0 в своей звезде — перенос на середине суток без
    /// гипера; в гипере — `d` − 1, на 0 и ниже — приход в начале суток. Проверки скорости нет.
    fn plan_teleport(&self, s: &Ship, ctx: &Ctx) -> Plan {
        let mut plan = Plan::new(s);
        let to = s.order.obj;
        let at = Node {
            x: s.order.x,
            y: s.order.y,
            h: s.angle,
        };
        let d = s.order.state as i32;
        if s.hyper {
            if d - 1 > 0 {
                plan.order.state = (d - 1) as u32;
                plan.end = End::HyperWait;
                return plan;
            }
            plan.start = at;
            plan.end = End::TeleportIn;
            plan.order = Order::none();
            plan.absolute = Some(false);
            return plan;
        }
        if d <= 0 && to == s.star {
            // На шаге `шагов div 2` положение := точка приказа (узел `k` — положение после шага `k + 1`).
            let half = (ctx.steps / 2).max(1);
            let mut nodes = vec![plan.start; half - 1];
            nodes.resize(ctx.steps, at);
            plan = plan.with_nodes(nodes, ctx.steps);
            plan.end = End::TeleportHere { half };
            plan.order = Order::none();
            plan.absolute = Some(false);
            return plan;
        }
        plan.end = End::TeleportOut { to };
        plan
    }

    /// Путь к точке с обходом звезды и растяжением звезды игрока, затем привязка конца.
    fn path_to_stretched(&self, s: &Ship, ctx: &Ctx, d: Pt) -> Vec<Node> {
        self.path_of(Path::new((s.x, s.y), s.angle, self.motion(s, ctx)), ctx, d)
    }

    /// Путь приказа `p` к `d` в этих сутках звезды.
    fn path_of(&self, mut p: Path, ctx: &Ctx, d: Pt) -> Vec<Node> {
        if self.stretch_here(ctx) {
            p.around_stretched(d, ctx.star.safe_radius);
        } else {
            p.around(d, ctx.star.safe_radius);
        }
        p.nodes
    }

    /// Точка приказа «лететь» по щелчку в пустое место: путь целиком делится на
    /// куски по 200 узлов (сутки движения). Если по прямой от первого узла последнего куска до конца пути меньше 70, цель
    /// переносится назад по пути — к первому узлу не ближе 5 от начала куска. Путь в один кусок не меняется. `None` —
    /// путь пуст.
    pub fn click_point(&self, s: &Ship, d: Pt) -> Option<Pt> {
        // Предел построения — чтобы щелчок в далёкой дали с малой скоростью не занял сервер.
        const MAX_DAYS: usize = 200;
        let routes = &self.rules.balance.routes;
        let Some(star) = self.stars.get(&s.star).filter(|_| s.speed > 0.0) else {
            return Some(d);
        };
        let mut mv = Motion::with_turn(&self.rules.balance.propulsion, s.speed, STRETCH_NODES);
        mv.max_nodes = STRETCH_NODES * MAX_DAYS;
        let mut p = Path::new((s.x, s.y), s.angle, mv);
        p.around(d, star.safe_radius);
        let end = p.nodes.last()?.pt();
        let head = (p.nodes.len() - 1) / STRETCH_NODES * STRETCH_NODES;
        let from = p.nodes[head].pt();
        if p.full() || dist(from, end) >= routes.click_tail {
            return Some(d);
        }
        let back = (p.nodes[..head].iter().rev())
            .map(Node::pt)
            .find(|n| dist(*n, from) >= routes.click_back);
        Some(back.unwrap_or(d))
    }

    /// Растягивать ли пути: звезда игрока и её игрок не стоит на планете — в космосе, у
    /// станции или ещё в гипере к ней (в сутки прихода и до них) — либо взлетает с неё. Пишется ли плёнка — не важно.
    /// Партия — любой игрок этой звезды.
    pub(crate) fn stretch_here(&self, ctx: &Ctx) -> bool {
        ctx.has_player
            && self.ships.values().any(|s| {
                s.star == ctx.star.id
                    && self.is_player_ship(s)
                    && (s.planet.is_none() || s.order.kind == OrderKind::TakeOff)
            })
    }

    fn plan_fly(&self, s: &Ship, ctx: &Ctx, plan: Plan) -> Plan {
        let d = (s.order.x, s.order.y);
        if s.id != 0 && self.ai.bosses[2] == s.id && self.terron_phase() == 0 {
            return plan_terron(s, ctx, plan);
        }
        let nodes = self.path_to_stretched(s, ctx, d);
        let mut plan = plan.with_nodes(nodes, ctx.steps);
        settle_fly(s, ctx, &mut plan);
        plan
    }

    /// Посадка или причаливание.
    fn plan_land(&self, s: &Ship, ctx: &Ctx, mut plan: Plan) -> Plan {
        let routes = &self.rules.balance.routes;
        let me = (s.x, s.y);
        let target: Pt;
        let goal: Goal;
        if s.order.obj & OBJ_SHIP_BIT == 0 {
            let Some(pl) = self
                .planets
                .get(&s.order.obj)
                .filter(|p| p.star == ctx.star.id)
            else {
                plan.end = End::Clear;
                plan.order = Order::none();
                return plan;
            };
            let pn = pl.pos_at(0.0);
            let pk = pl.pos_at(1.0);
            let rg = self.graph_radius(pl);
            let (r_out, r_in) = (rg + routes.approach, rg + routes.landing);
            target = if !(s.human || s.player.is_some()) {
                let a = dir(pn, me)
                    + f64::from(rnd(
                        s.seed.wrapping_add(pl.seed as u32),
                        -routes.landing_angle,
                        routes.landing_angle,
                    ));
                if dist(me, pn) > r_out {
                    let o = polar(a, r_in);
                    (pk.0 + o.0, pk.1 + o.1)
                } else {
                    let sum = (pl.seed as u32)
                        .wrapping_add(s.seed)
                        .wrapping_add(ctx.star.seed as u32);
                    let d = routes.landing_radius * f64::from(abs_signed(sum) % (rg as u32).max(1));
                    let o = polar(a, d);
                    (pk.0 + o.0, pk.1 + o.1)
                }
            } else {
                let t = (pk.0 + s.order.x, pk.1 + s.order.y);
                if dist(me, pn) > r_out && dist(t, pk) < r_in {
                    shrink_to_ring(me, t, pk, r_in)
                } else {
                    t
                }
            };
            goal = Goal::Planet {
                id: pl.id,
                at: pk,
                radius: rg,
            };
        } else {
            let tid = s.order.obj & !OBJ_SHIP_BIT;
            let here = |t: &Ship| self.takes_docking(t, ctx.star.id);
            // Под замком скрипта приказ остаётся: корабль летит по координатам ушедшего (там же), но не садится.
            let Some(t) = (self.ships.get(&tid))
                .filter(|t| t.id != s.id && (here(t) || s.ai.script_absolute != 0))
            else {
                plan.end = End::Clear;
                plan.order = Order::none();
                return plan;
            };
            let pc = (t.x, t.y);
            let pp = (s.order.x, s.order.y);
            target = if dist(me, pc) > routes.base_far {
                let o = polar(
                    f64::from(rnd(t.id.wrapping_add(s.seed), 0, 360)),
                    routes.base_near,
                );
                (pc.0 + o.0, pc.1 + o.1)
            } else {
                (pc.0 + pp.0, pc.1 + pp.1)
            };
            goal = if here(t) {
                Goal::Dock {
                    id: tid,
                    at: (pc.0 + pp.0, pc.1 + pp.1),
                }
            } else {
                Goal::Gone
            };
        }
        let nodes = self.path_to_stretched(s, ctx, target);
        let end = (nodes.len() <= ctx.steps + 1)
            .then(|| goal.reached(me, &nodes))
            .flatten();
        let len = nodes.len();
        plan = plan.with_nodes(nodes, ctx.steps);
        if let Some(e) = end {
            // Садится на шаге, после которого остаётся не более одного узла: положение — предпоследний узел. Пустой путь —
            // только у посадки: садится на месте на первом шаге, узлов у плёнки нет.
            plan.stop = if len >= 2 { len - 1 } else { len };
            plan.end = e;
            // Точка приказа — та же, что в пути: у игрока — смещение щелчка.
            plan.order = Order {
                kind: OrderKind::None,
                state: 1,
                obj: 0,
                ..s.order
            };
        }
        plan
    }

    fn takes_docking(&self, t: &Ship, star: StarId) -> bool {
        t.star == star
            && (!t.hyper || (t.id == self.ai.bosses[2] && self.terron_phase() == 2))
            && !(t.order.kind == OrderKind::Teleport
                && t.order.obj != star
                && t.planet.is_none()
                && t.docked.is_none())
    }

    /// Корабль уже стоит ровно в точке стыковки — подбор накануне отменил её: точка
    /// приказа := две `−5…5` системного генератора (сперва `x`), и путь суток строится к ней. Выпали (0, 0) — путь пуст, ещё
    /// сутки ожидания. `ids` — корабли звезды.
    pub(crate) fn dock_points(&mut self, ids: &[ShipId]) {
        let mut on_spot: Vec<ShipId> = (ids.iter().copied())
            .filter(|id| {
                let Some(s) = self.ships.get(id).filter(|s| {
                    s.order.kind == OrderKind::Land
                        && s.order.obj & OBJ_SHIP_BIT != 0
                        && crate::targets::in_space(s)
                        && s.speed > 0.0
                }) else {
                    return false;
                };
                (self.ships.get(&(s.order.obj & !OBJ_SHIP_BIT))).is_some_and(|t| {
                    t.id != s.id
                        && self.takes_docking(t, s.star)
                        && dist((s.x, s.y), (t.x, t.y)) <= self.rules.balance.routes.base_far
                        && same_point((s.x, s.y), (t.x + s.order.x, t.y + s.order.y))
                })
            })
            .collect();
        on_spot.sort_by_key(|id| (self.ships[id].list_pos, *id));
        for id in on_spot {
            let r = self.rules.balance.routes.dock_shift;
            let at = (self.sys_ri(-r, r), self.sys_ri(-r, r));
            if let Some(s) = self.ships.get_mut(&id) {
                (s.order.x, s.order.y) = (f64::from(at.0), f64::from(at.1));
            }
        }
    }

    /// Выбрать для взлёта точку и курс при выдаче приказа: `(положение, курс, точка)`.
    /// `others` — курсы кораблей, уже взлетающих с той же планеты.
    pub fn takeoff_choice(&self, s: &Ship, others: &[f64]) -> Option<(Pt, f64, Pt)> {
        let routes = &self.rules.balance.routes;
        let t = self.day;
        if let Some(pid) = s.planet {
            let pl = self.planets.get(&pid)?;
            let pp = pl.pos_at(0.0);
            let z = (pl.seed as u32).wrapping_mul(s.seed).wrapping_mul(t);
            let mut res = None;
            for j in 0..=routes.exit_tries {
                let a = rnd(z.wrapping_mul(j + 1), 0, 360);
                let d = launch_point(pp, a, routes.takeoff);
                let (dx, dy) = (d.0 - pp.0, d.1 - pp.1);
                let base = if t % 2 == 1 {
                    (-dy).atan2(-dx)
                } else {
                    dy.atan2(dx)
                };
                let h = norm360(
                    deg(base)
                        + f64::from(rnd(
                            z.wrapping_mul(j + 4),
                            -routes.takeoff_angle,
                            routes.takeoff_angle,
                        )),
                );
                res = Some((pp, h, d));
                if !others
                    .iter()
                    .any(|o| delta(*o, h).abs() < routes.separation)
                {
                    break;
                }
            }
            res
        } else {
            let st = self.ships.get(&s.docked?)?;
            // Станция сама на планете — место планеты.
            let pp = (st.planet.and_then(|p| self.planets.get(&p)))
                .map_or((st.x, st.y), |p| p.pos_at(0.0));
            let a = rnd(st.seed.wrapping_add(s.seed).wrapping_mul(t), 0, 360);
            let d = launch_point(pp, a, routes.takeoff);
            // Обратное направлению на точку — в 24 битах: при сдвиге 0 цель ровно позади.
            let h = norm24(
                dir24(d, pp)
                    + f64::from(rnd(
                        st.seed
                            .wrapping_add(s.seed)
                            .wrapping_add(234)
                            .wrapping_mul(t)
                            .wrapping_mul(4),
                        -routes.takeoff_angle,
                        routes.takeoff_angle,
                    )),
            );
            Some((pp, h, d))
        }
    }

    fn plan_takeoff(&self, s: &Ship, ctx: &Ctx) -> Plan {
        let mut plan = Plan::new(s);
        if s.speed <= 0.0 {
            plan.end = End::TakeOff;
            plan.order = Order::none();
            return plan;
        }
        let d = (s.order.x, s.order.y);
        let mv = self.motion(s, ctx).halved();
        let nodes = self.path_of(Path::new((s.x, s.y), s.angle, mv), ctx, d);
        let mut plan = plan.with_nodes(nodes, ctx.steps);
        plan.end = End::TakeOff;
        plan.order.kind = OrderKind::None;
        plan
    }

    /// Взлёт игрока с назначенной звездой перелёта «по очереди»: к
    /// краю не летит — в те же сутки `число шагов` узлов от места взлёта по курсу «своя звезда → звезда перелёта» на карте
    /// галактики, длиной узла прихода (299,5 за сутки: ворота корабль проходит насквозь), приказ 3, точка (0, 0); сутки
    /// гипера — [`crate::talk::cb::shuffle_days`]. `None` — звезды нет.
    fn plan_shuffle(&self, s: &Ship, ctx: &Ctx) -> Option<Plan> {
        let to = s.ai.route_star;
        if to == 0 || to == ctx.star.id || !self.is_player_ship(s) {
            return None;
        }
        let (from, dest) = (self.stars.get(&ctx.star.id)?, self.stars.get(&to)?);
        let h = dir((from.x, from.y), (dest.x, dest.y));
        let mut plan =
            Plan::new(s).with_nodes(hyper_nodes((s.x, s.y), h, ctx.steps, false), ctx.steps);
        let d = self.star_dist(from.id, to).unwrap_or(0.0);
        plan.end = End::Depart {
            to,
            days: crate::talk::cb::shuffle_days_with(&self.rules.balance, d),
        };
        plan.order = Order {
            kind: OrderKind::Jump,
            obj: to,
            ..Order::none()
        };
        Some(plan)
    }

    /// Прыжок к звезде: полёт к точке отправления, выравнивание, уход.
    fn plan_jump(&self, s: &Ship, ctx: &Ctx, mut plan: Plan) -> Plan {
        let routes = &self.rules.balance.routes;
        let dest = s.order.obj;
        let (Some(from), Some(to)) = (self.stars.get(&ctx.star.id), self.stars.get(&dest)) else {
            plan.end = End::Clear;
            plan.order = Order::none();
            return plan;
        };
        if dest == from.id {
            plan.end = End::Clear;
            plan.order = Order::none();
            return plan;
        }
        let me = (s.x, s.y);
        let half = self.map_diameter(from) / 2.0;
        let dpt = (s.order.x, s.order.y);
        let r = me.0.hypot(me.1);
        let to_dest = dir((from.x, from.y), (to.x, to.y));
        if r >= half - routes.jump_distance
            && delta(dir((0.0, 0.0), me), to_dest).abs() <= routes.jump_angle
        {
            let theta = delta(s.angle, dir(me, (0.0, 0.0))).abs();
            if (theta >= routes.reverse && s.speed > routes.fast) || theta >= routes.full_reverse {
                // В звезде игрока при курсе не от звезды сначала разворот к далёкой точке по радиусу наружу; узлы
                // разворота занимают начало дня, остальное — уход (за день корабль проходит `число шагов` узлов).
                let (mut origin, mut h) = (me, s.angle);
                let mut nodes = Vec::new();
                if theta < routes.full_reverse && s.speed >= routes.fast && ctx.has_player {
                    let far = polar(dir((0.0, 0.0), me), 1e6);
                    let mut p = Path::new(me, s.angle, self.motion(s, ctx));
                    p.turn(far, false);
                    if let Some(n) = p.nodes.last() {
                        origin = n.pt();
                        h = n.h;
                    }
                    nodes = p.nodes;
                }
                nodes.extend(hyper_nodes_after(origin, h, ctx.steps, true, nodes.len()));
                plan = plan.with_nodes(nodes, ctx.steps);
                plan.end = End::Depart {
                    to: dest,
                    days: self.hyper_days(from.id, dest),
                };
                plan.order.x = 0.0;
                plan.order.y = 0.0;
                return plan;
            }
            // Выравнивание: точка приказа уходит наружу по радиусу, на следующий день пробуем снова.
            let k = (r + (routes.extension).max(s.speed / routes.extend_div)) / r.max(1e-9);
            let out = (me.0 * k, me.1 * k);
            plan.order.x = out.0;
            plan.order.y = out.1;
            let nodes = self.path_to_stretched(s, ctx, out);
            return plan.with_nodes(nodes, ctx.steps);
        }
        let nodes = self.path_to_stretched(s, ctx, dpt);
        // Путь пуст — корабль уже в точке приказа, а уход не вышел: точка считается заново, полёт к ней — завтра.
        if nodes.is_empty()
            && let Some(p) = self.departure_point(s, dest)
        {
            (plan.order.x, plan.order.y) = p;
        }
        plan.with_nodes(nodes, ctx.steps)
    }

    /// Точка приказа прыжка после построения пути: у края карты — последний узел ухода или
    /// точка выравнивания, внутри круга — прежняя. По ней считаются «сутки пути». Корабль не в
    /// обычном космосе, без прыжка или без скорости — `None`.
    pub(crate) fn jump_point(&self, s: &Ship) -> Option<Pt> {
        if s.order.kind != OrderKind::Jump || !crate::targets::in_space(s) {
            return None;
        }
        let steps = self.steps_of(s.star);
        let ctx = Ctx {
            star: self.stars.get(&s.star)?,
            steps,
            day: self.day,
            has_player: steps == crate::sim::STEPS_PLAYER_STAR,
        };
        let p = self.plan_ship(s.id, &ctx)?;
        match p.end {
            End::Clear => None,
            End::Depart { .. } => Some(p.nodes.last().map_or(p.start.pt(), Node::pt)),
            _ => Some((p.order.x, p.order.y)),
        }
    }

    /// Копия корабля с точкой прыжка, какой её делает показ пути на карте, — для «может скрыться» в разговоре на карте.
    pub(crate) fn with_shown_path(&self, s: &Ship) -> Ship {
        let mut s = s.clone();
        if let Some(p) = self.jump_point(&s) {
            (s.order.x, s.order.y) = p;
        }
        s
    }

    /// Игроку не хватает топлива на прыжок: проверка идёт после построения пути, путь не
    /// перестраивается. Приказ — полёт к точке этого пути: в сутки ухода корабль проходит разворот и узлы ухода и
    /// встаёт в последнем узле, приказ снимается. Сообщение и приказ — [`World::no_fuel_jump`].
    pub(crate) fn fuel_holds_departures(&self, ctx: &Ctx, plans: &mut BTreeMap<ShipId, Plan>) {
        for (id, p) in plans.iter_mut() {
            let s = &self.ships[id];
            // Под замком скрипта приказ остаётся: корабль уходит в гипер без нужного топлива.
            if matches!(p.end, End::Clear) || s.ai.script_absolute != 0 || !self.fuel_short(s) {
                continue;
            }
            let at = match p.end {
                End::Depart { .. } => p.nodes.last().map_or(p.start.pt(), Node::pt),
                _ => (p.order.x, p.order.y),
            };
            p.order = Order::fly(at.0, at.1);
            if flight_done(s, ctx, p, at) {
                p.end = End::Arrived;
                p.order.kind = OrderKind::None;
                p.absolute = Some(false);
            } else {
                p.end = End::Move;
                p.absolute = None;
            }
        }
    }

    /// Полёт к чёрной дыре и вход в неё.
    fn plan_hole(&self, s: &Ship, ctx: &Ctx, mut plan: Plan) -> Plan {
        let routes = &self.rules.balance.routes;
        let Some(hole) = self.holes.get(&s.order.obj) else {
            plan.end = End::Clear;
            plan.order = Order::none();
            return plan;
        };
        let side = hole.side_in(ctx.star.id);
        let pt = hole.point(side);
        let me = (s.x, s.y);
        // «Точка входа»: порог и промежуточная точка меряются от дыры, а входит корабль в точке приказа (у игрока —
        // место щелчка).
        let entry = (s.order.x, s.order.y);
        let near = dist(me, pt) <= routes.hole_far;
        let target = if near {
            entry
        } else {
            let a = dir(pt, me)
                + f64::from(rnd(
                    hole.id.wrapping_add(s.seed),
                    -routes.hole_angle,
                    routes.hole_angle,
                ));
            let o = polar(a, routes.hole_near);
            (pt.0 + o.0, pt.1 + o.1)
        };
        let mut nodes = self.path_to_stretched(s, ctx, target);
        if near && nodes.is_empty() {
            // Уже ровно в точке приказа: сутки идёт по кругу и входит на последнем шаге.
            nodes = circle_nodes(entry, s.angle, routes.hole_circle, ctx.steps);
        }
        let len = nodes.len();
        let at = nodes.last().map_or(me, Node::pt);
        plan = plan.with_nodes(nodes, ctx.steps);
        if near && len <= ctx.steps && dist(at, entry) < 1e-6 {
            plan.end = End::HoleEnter {
                hole: hole.id,
                side,
            };
        }
        plan
    }

    /// Корабль в гиперпространстве: счётчик дней, приход и выход из дыры.
    fn plan_hyper(&self, s: &Ship, ctx: &Ctx) -> Plan {
        let routes = &self.rules.balance.routes;
        let mut plan = Plan::new(s);
        let star = ctx.star;
        if s.order.kind == OrderKind::Hole {
            let low = s.order.state & 0xFFFF;
            if low > 1 {
                plan.order.state = (s.order.state & 0xFFFF_0000) | (low - 1);
                plan.end = End::HyperWait;
                return plan;
            }
            let Some(hole) = self.holes.get(&s.order.obj) else {
                plan.end = End::HoleExit;
                plan.order = Order::none();
                return plan;
            };
            // У дыры с обеими сторонами в одной звезде (тупиковой) выход — в первой точке.
            let exit_side = if hole.star1 == hole.star2 {
                0
            } else {
                1 - ((s.order.state >> 16) & 1)
            };
            let pt = hole.point(exit_side);
            let t = ctx.day;
            let a = rnd(
                s.seed
                    .wrapping_add(star.seed as u32)
                    .wrapping_add(1)
                    .wrapping_mul(t),
                0,
                360,
            );
            let d = launch_point(pt, a, routes.takeoff);
            // В 24 битах, как у взлёта со станции.
            let h = norm24(
                dir24(d, pt)
                    + f64::from(rnd(
                        (star.seed as u32)
                            .wrapping_add(t)
                            .wrapping_mul(s.seed)
                            .wrapping_mul(4),
                        -routes.takeoff_angle,
                        routes.takeoff_angle,
                    )),
            );
            let mut mv = self.motion(s, ctx).halved();
            mv.max_nodes = 1000;
            let nodes = self.path_of(Path::new(pt, h, mv), ctx, d);
            let tail = nodes.last().map_or(pt, Node::pt);
            plan.start = Node {
                x: pt.0,
                y: pt.1,
                h,
            };
            plan = plan.with_nodes(nodes, ctx.steps);
            plan.end = End::HoleExit;
            plan.order = Order {
                kind: OrderKind::None,
                state: 0xFFFF_0000,
                obj: 0,
                x: tail.0,
                y: tail.1,
            };
            return plan;
        }
        // У Келлера и Террона (боссы серий) счётчик прыжка в гипере не убывает: они стоят в гипере, пока приказ не
        // сменят дела их серии.
        // Отсчёт и приход — только у прыжка. С другим приказом или без него корабль стоит в гипере, пока не получит новый.
        if self.ai.bosses[1] == s.id || self.ai.bosses[2] == s.id || s.order.kind != OrderKind::Jump
        {
            plan.end = End::HyperWait;
            return plan;
        }
        if s.order.state > 1 {
            plan.order.state = s.order.state - 1;
            if plan.order.state > 1 && !s.ai.kidnapped {
                let arts = self.active_artifacts(s, 34) as u32;
                let reduction = arts * (1 + u32::from(self.art_amplified(s, 34)));
                plan.order.state = plan.order.state.saturating_sub(reduction).max(1);
            }
            plan.end = End::HyperWait;
            return plan;
        }
        let diam = self.map_diameter(star);
        let sum = (star.seed as u32).wrapping_add(s.seed);
        // Точка и курс — в 24 битах.
        let turned = |h: f64| {
            norm24(r24(h + f64::from(abs_signed(sum) % routes.entry_span)) - routes.entry_offset)
        };
        // Похищенный: угол — направление на звезду ухода ±5°, а не курс.
        let taken = (self.stars.get(&s.from_star).filter(|_| s.ai.kidnapped))
            .map(|from| turned(dir24((star.x, star.y), (from.x, from.y))));
        // Край карты со стороны, противоположной углу: обычный прыжок приходит со стороны звезды ухода, похищенный без
        // базы — с обратной.
        let mut pos = arrival_point(taken.unwrap_or_else(|| turned(s.angle)), -diam / 2.0);
        let mut h = dir24(pos, (0.0, 0.0));
        // База `CB` в обычном космосе этой звезды: место — её точка, курс — угол с обратным знаком.
        if let Some(a) = taken
            && let Some(b) = self.ships.get(&star.ai.dominion).filter(|b| {
                b.star == star.id && !b.hyper && b.planet.is_none() && b.docked.is_none()
            })
        {
            pos = (b.x, b.y);
            plan.abduct_at = Some(pos);
            h = norm360(-a);
        }
        let nodes = hyper_nodes(pos, h, ctx.steps, false);
        let tail = nodes.last().map_or(pos, Node::pt);
        plan.start = Node {
            x: pos.0,
            y: pos.1,
            h,
        };
        plan = plan.with_nodes(nodes, ctx.steps);
        plan.end = End::JumpArrive;
        // Пришедший тут же получает приказ «лететь» к концу пути и в эти же сутки до него доходит; под замком скрипта
        // приказ остаётся.
        plan.order = Order {
            kind: if s.ai.script_absolute == 0 {
                OrderKind::None
            } else {
                OrderKind::Fly
            },
            state: 0,
            obj: 0,
            x: tail.0,
            y: tail.1,
        };
        plan
    }

    /// Вес того, что цель следования тянет крюком: у корабля игрока в обычном
    /// космосе — размеры предметов его списка подбора, которые крюк может взять и которые не дальше его радиуса; у прочих 0.
    fn pulled_weight(&self, t: &Ship, star: &Star) -> i32 {
        if !self.is_player_ship(t) || t.hyper || t.planet.is_some() || t.docked.is_some() {
            return 0;
        }
        let Some((radius, ..)) = self.hook_params(t) else {
            return 0;
        };
        let v = crate::ai::view::View::new(self);
        (star.items.iter())
            .filter(|i| {
                t.ai.pickups.contains(&i.id)
                    && dist((t.x, t.y), (i.x, i.y)) <= radius
                    && crate::aim::player_hook_takes(&v, t, i)
            })
            .map(|i| i.size)
            .sum()
    }

    /// Радиус слежения корабля `s` за `tg` и есть ли надетое оружие (даже сломанное). Считается
    /// по режиму приказа, даже если эффективный режим стал 0; целое: 0,85 дальности, округлённое.
    pub(crate) fn follow_ring(&self, s: &Ship, tg: &Ship) -> (f64, bool) {
        let routes = &self.rules.balance.routes;
        let guns = s
            .gear
            .equipment
            .iter()
            .filter(|i| (WEAPON_FIRST..=WEAPON_LAST).contains(&i.kind) && i.installed);
        let armed = guns.clone().next().is_some();
        let ranges = guns
            .filter(|i| !i.broken && self.usable_by_tech(s, i))
            .map(|i| self.weapon_range(s, i).max(routes.min_range));
        let range = match s.order.state & 0xFF {
            1 => ranges.reduce(f64::min),
            2 => ranges.reduce(f64::max),
            _ => None,
        };
        let r = range.map_or_else(
            || (s.collision_radius + tg.collision_radius).trunc() + routes.gap,
            |r| round_even(routes.pursuit * r),
        );
        (r, armed)
    }

    pub fn plan_followers(
        &self,
        ids: &[ShipId],
        ctx: &Ctx,
        plans: &mut BTreeMap<ShipId, Plan>,
    ) -> Vec<(ShipId, Plan)> {
        let routes = &self.rules.balance.routes;
        struct F {
            id: ShipId,
            target: ShipId,
            r: f64,
            eff0: bool,
            direct: bool,
            offset: Pt,
            v: Pt,
        }
        let t = ctx.day;
        let half = self.kept_diameter(ctx.star) / 2.0;
        let mut out = Vec::new();
        let mut fs: Vec<F> = Vec::new();
        for &id in ids {
            let s = &self.ships[&id];
            let mut plan = Plan::new(s);
            let here = |x: &Ship| {
                x.star == ctx.star.id
                    && !plans.get(&x.id).is_some_and(
                        |p| matches!(p.end, End::TeleportOut { to } if to != ctx.star.id),
                    )
            };
            // Под замком скрипта уход цели следования не снимает: дальше — по её координатам в новой звезде.
            // Снимает только её гибель.
            let locked = s.ai.script_absolute != 0;
            // Цель — он сам: правило то же, и корабль
            // летит по прямой под углом личного смещения.
            let target = (self.ships.get(&s.order.obj)).filter(|x| locked || here(x));
            // Нулевая скорость приказ под замком скрипта не снимает; упакованный в артефакт дрон — не
            // погибшая цель: приказ остаётся, корабль стоит.
            let packed = target.is_none() && self.packed_drone(s.order.obj);
            if locked && (packed || target.is_some_and(|x| s.speed <= 0.0 || x.id == s.id)) {
                out.push((id, plan));
                continue;
            }
            let Some(tg) = target.filter(|_| s.speed > 0.0) else {
                plan.end = End::Clear;
                plan.order = Order::none().keeping_point(&plan.order);
                out.push((id, plan));
                continue;
            };
            // Режим слежения и радиус.
            let mode = s.order.state & 0xFF;
            let (r, armed) = self.follow_ring(s, tg);
            let mut eff = mode;
            if mode == 0 || mode == 3 || !armed {
                eff = 0;
            }
            let npc = !(s.human || s.player.is_some());
            if npc && rnd(s.seed.wrapping_add(t), 0, routes.chase_roll) == 0 {
                eff = 0;
            }
            let my_r = s.x.hypot(s.y);
            if my_r > half && tg.x.hypot(tg.y) > my_r {
                eff = 0;
            }
            // Дрон с «следовать» за хозяином — ровно в точку хозяина, без смещения; хозяин — в этой звезде и не в гипере.
            let back = self.drone_returns(s);
            let eff = if back && s.ai.drone.as_ref().is_some_and(|d| d.master == tg.id) {
                0
            } else {
                eff
            };
            let direct = back && eff == 0;
            let offset = if eff == 0 && !direct {
                let prod = (s.seed as i32)
                    .wrapping_mul(tg.seed as i32)
                    .wrapping_mul(t as i32);
                let phi = f64::from(prod.unsigned_abs() % 360);
                polar(phi, r)
            } else {
                (0.0, 0.0)
            };
            fs.push(F {
                id,
                target: tg.id,
                r,
                eff0: eff == 0,
                direct,
                offset,
                v: (s.x, s.y),
            });
        }
        // Конец пути цели в этот день: путь из плана, иначе положение (на планете — планеты на долю суток `t`, у станции —
        // станции).
        let plans_now = &*plans;
        let rest = |tid: ShipId, t: f64| -> Pt {
            let x = &self.ships[&tid];
            // Пристыкованная без приказа — место хозяина, где бы ни стояла сама.
            if x.order.kind == OrderKind::None
                && let Some(h) = x.docked.and_then(|h| self.ships.get(&h))
            {
                return (h.x, h.y);
            }
            if let Some(p) = plans_now.get(&tid) {
                // Следующий идёт к концу построенного пути цели, даже если цель по дороге остановится.
                return p.nodes.last().map_or(p.start.pt(), Node::pt);
            }
            match x.planet.and_then(|p| self.planets.get(&p)) {
                Some(pl) => pl.pos_at(t),
                None => (x.x, x.y),
            }
        };
        // Цель и шаг постоянны. В цепочке ведомых читаем обновлённую
        // точку по индексу, для остальных хватает одной конечной точки.
        let targets: Vec<_> = fs
            .iter()
            .map(|f| {
                let k = fs.iter().position(|x| x.id == f.target);
                let t = &self.ships[&f.target];
                // Перегруженная цель: свободного места меньше, чем она тянет, — идти к её месту на начало
                // суток. Стоящих на планете и у станции без приказа это не касается (пп. 2 и 3).
                let parked =
                    t.order.kind == OrderKind::None && (t.planet.is_some() || t.docked.is_some());
                let laden =
                    !parked && crate::ai::items::free_space(t) < self.pulled_weight(t, ctx.star);
                let fixed = if laden {
                    (t.x, t.y)
                } else if k.is_none() {
                    // К севшему хозяину возвращающийся дрон идёт в место планеты на конец суток.
                    let master = (self.ships[&f.id].ai.drone.as_ref()).map(|d| d.master);
                    rest(
                        f.target,
                        f64::from(f.direct && master == Some(f.target) && parked),
                    )
                } else {
                    (0.0, 0.0)
                };
                (k, laden, fixed, self.ships[&f.id].speed / ctx.steps as f64)
            })
            .collect();
        for _ in 0..ctx.steps {
            for i in 0..fs.len() {
                let (r, eff0, offset) = (fs[i].r, fs[i].eff0, fs[i].offset);
                let direct = fs[i].direct;
                let (leader, laden, fixed, s) = targets[i];
                let lead_v = leader.map(|k| fs[k].v);
                let tp = lead_v.filter(|_| !laden).unwrap_or(fixed);
                let q = if eff0 {
                    (tp.0 + offset.0, tp.1 + offset.1)
                } else {
                    tp
                };
                let v = fs[i].v;
                let q = (r24(q.0), r24(q.1));
                // Возвращающийся дрон: без предела шага и поворота у края.
                if direct {
                    fs[i].v = q;
                    continue;
                }
                let (ex, ey) = (r24(q.0 - v.0), r24(q.1 - v.1));
                let d = r24(r24(r24(ex * ex) + r24(ey * ey)).sqrt());
                let s = r24(s);
                let mv = |toward: bool, by: f64| -> Pt {
                    if d < 1e-12 {
                        return v;
                    }
                    let by = r24(by);
                    let k = if toward { r24(by / d) } else { -r24(by / d) };
                    (r24(v.0 + r24(ex * k)), r24(v.1 + r24(ey * k)))
                };
                let nv = if eff0 {
                    mv(true, d.min(s))
                } else if d > r {
                    mv(true, (d - r).min(s))
                } else if d < r {
                    mv(false, (r - d).min(s))
                } else {
                    v
                };
                // Поворот у края карты: сдвиг наружу заворачивается, если цель — тоже следующая и не дальше от центра.
                let mut shift = (nv.0 - v.0, nv.1 - v.1);
                let rv = v.0.hypot(v.1);
                if rv > routes.rim * half
                    && shift.0 * v.0 + shift.1 * v.1 > 0.0
                    && lead_v.is_some_and(|p| p.0.hypot(p.1) <= rv)
                {
                    let mut a = lerp_clamped(
                        rv - routes.rim * half,
                        0.0,
                        0.0,
                        routes.rim_width * half,
                        routes.rim_angle,
                    );
                    if shift.0 * v.1 - shift.1 * v.0 > 0.0 {
                        a = -a;
                    }
                    let (sn, cs) = rad(a).sin_cos();
                    shift = (shift.0 * cs - shift.1 * sn, shift.0 * sn + shift.1 * cs);
                }
                fs[i].v = (
                    f64::from((v.0 + shift.0) as f32),
                    f64::from((v.1 + shift.1) as f32),
                );
            }
        }
        // Личное смещение хранится в поле вспомогательной точки.
        let mut reps: BTreeMap<ShipId, Pt> = (fs.iter())
            .filter(|f| f.eff0)
            .map(|f| (f.id, f.offset))
            .collect();
        // Расталкивание — только в сутки с плёнкой.
        if ctx.has_player && self.star_films(ctx.star.id) {
            let goals: Vec<(ShipId, Pt)> = fs.iter().map(|f| (f.id, f.v)).collect();
            let pushed = self.push_apart(ctx, &goals, plans);
            for f in &mut fs {
                if self.pushes(&self.ships[&f.id]) {
                    f.v = pushed[&f.id];
                }
            }
            reps.extend(pushed);
        }
        for (id, p) in plans.iter_mut() {
            p.rep = reps.get(id).copied();
        }
        let stretch = self.stretch_here(ctx);
        for f in fs {
            let s = &self.ships[&f.id];
            let v = star_correction((s.x, s.y), f.v, ctx.star.safe_radius);
            let mut p = Path::new((s.x, s.y), s.angle, self.motion(s, ctx));
            p.around_follow(v, ctx.star.safe_radius, stretch);
            let tail = p.nodes.last().map_or((s.x, s.y), Node::pt);
            let mut plan = Plan::new(s).with_nodes(p.nodes, ctx.steps);
            plan.order.x = tail.0;
            plan.order.y = tail.1;
            plan.rep = reps.get(&f.id).copied();
            out.push((f.id, plan));
        }
        out
    }

    fn pushes(&self, s: &Ship) -> bool {
        !s.ai.drone.as_ref().is_some_and(|d| d.follow) && self.terron_id() != Some(s.id)
    }

    /// Расталкивание в звезде игрока: вспомогательные точки следующих и летящих в точку подтягиваются к своим целям и отодвигают точки следующих. Итог — новые точки
    /// всех участников.
    pub(crate) fn push_apart(
        &self,
        ctx: &Ctx,
        goals: &[(ShipId, Pt)],
        plans: &BTreeMap<ShipId, Plan>,
    ) -> BTreeMap<ShipId, Pt> {
        struct Push<'a> {
            s: &'a Ship,
            goal: Pt,
            follows: bool,
            pushes: bool,
            speed: f64,
            rep: Pt,
        }
        let routes = &self.rules.balance.routes;
        let stasis = self.cheat_stasis();
        let mut list: Vec<Push> = goals
            .iter()
            .map(|&(id, goal)| (id, goal, true))
            .chain(plans.iter().filter_map(|(&id, p)| {
                let s = &self.ships[&id];
                let flies = s.order.kind == OrderKind::Fly
                    && !matches!(p.end, End::Clear)
                    && !s.hyper
                    && s.planet.is_none()
                    && s.docked.is_none()
                    && self.pushes(s);
                flies.then_some((id, (s.order.x, s.order.y), false))
            }))
            .map(|(id, goal, follows)| {
                let s = &self.ships[&id];
                Push {
                    s,
                    goal,
                    follows,
                    pushes: self.pushes(s) && (!stasis || self.is_player_ship(s)),
                    // Скорость в весах — посчитанная заново: выход двигателя этих суток уже прибавлен.
                    speed: self.day_speed(s),
                    // У летящего точка остаётся с прошлого раза, у следующего — его место.
                    rep: if follows { (s.x, s.y) } else { s.ai.rep },
                }
            })
            .collect();
        list.sort_by_key(|p| (p.s.list_pos, p.s.id));
        let weight = |p: &Push| (p.speed / dist(p.rep, (p.s.x, p.s.y)).max(0.01)).max(0.01);
        for _ in 1..ctx.steps {
            for i in 0..list.len() {
                let Push {
                    s,
                    goal,
                    pushes,
                    rep,
                    ..
                } = list[i];
                if !pushes || rep == goal {
                    continue;
                }
                let step = s.speed * 0.005;
                let d = dist(rep, goal);
                let me = if d <= step {
                    goal
                } else {
                    (
                        rep.0 + (goal.0 - rep.0) / d * step,
                        rep.1 + (goal.1 - rep.1) / d * step,
                    )
                };
                list[i].rep = me;
                if stasis {
                    continue;
                }
                let wi = weight(&list[i]);
                // Свой отход копится и применяется один раз — после обхода всех соседей.
                let mut back = (0.0, 0.0);
                for (j, o) in list.iter_mut().enumerate() {
                    if j == i || !o.follows {
                        continue;
                    }
                    let d = dist(me, o.rep);
                    let overlap = d - s.collision_radius - o.s.collision_radius - routes.clearance;
                    if overlap >= -0.01 {
                        continue;
                    }
                    let z = ctx.day.wrapping_mul(s.seed.wrapping_add(o.s.seed));
                    let share = f64::from(z % routes.yield_span + routes.yield_base) * wi
                        / (wi + weight(o))
                        * 0.01;
                    let vec = if d <= 1.0 {
                        polar(f64::from(z % 361), -overlap)
                    } else {
                        (
                            (o.rep.0 - me.0) * (-overlap / d),
                            (o.rep.1 - me.1) * (-overlap / d),
                        )
                    };
                    let rep = &mut o.rep;
                    *rep = (rep.0 + vec.0 * share, rep.1 + vec.1 * share);
                    back.0 += vec.0 * (1.0 - share);
                    back.1 += vec.1 * (1.0 - share);
                }
                list[i].rep = (me.0 - back.0, me.1 - back.1);
            }
        }
        list.iter().map(|p| (p.s.id, p.rep)).collect()
    }

    pub(crate) fn group_departures(&self, ctx: &Ctx, plans: &mut BTreeMap<ShipId, Plan>) {
        if !ctx.has_player {
            return;
        }
        let routes = &self.rules.balance.routes;
        let mut rangers: Vec<ShipId> = (plans.iter())
            .filter(|(id, p)| {
                let s = &self.ships[id];
                (s.look.label == crate::ai::view::LABEL_RANGER || self.is_player_ship(s))
                    && s.order.kind == OrderKind::Jump
                    && p.order.kind == OrderKind::Jump
                    && !s.hyper
                    && s.planet.is_none()
                    && s.docked.is_none()
            })
            .map(|(id, _)| *id)
            .collect();
        rangers.sort_by_key(|id| (self.ships[id].list_pos, *id));
        // Между первым и последним узлом: строго длиннее «скорость + 100».
        let long = |s: &Ship, p: &Plan| {
            (p.nodes.first().zip(p.nodes.last()))
                .is_some_and(|(a, b)| dist(a.pt(), b.pt()) > s.speed + routes.group_extra)
        };
        for &a in &rangers {
            let sa = &self.ships[&a];
            if !long(sa, &plans[&a]) {
                continue;
            }
            let lead = if sa.ai.partner != 0 { sa.ai.partner } else { a };
            let at = (sa.x, sa.y);
            for &b in &rangers {
                let sb = &self.ships[&b];
                let me = (sb.x, sb.y);
                let theta = delta(sb.angle, dir(at, (0.0, 0.0))).abs();
                if b == a
                    || sb.order.obj != sa.order.obj
                    || (b != lead && sb.ai.partner != lead)
                    || long(sb, &plans[&b])
                    || !sb.ai.pickups.is_empty()
                    || dist(at, me) > routes.group_reach
                    || !((theta >= routes.group_angle && sb.speed >= routes.fast)
                        || theta >= routes.full_reverse)
                {
                    continue;
                }
                let (mut origin, mut h) = (me, sb.angle);
                let mut nodes = Vec::new();
                if theta < routes.full_reverse && sb.speed >= routes.fast {
                    let o = polar(dir((0.0, 0.0), at), 10_000.0);
                    let mut p = Path::new(me, sb.angle, self.motion(sb, ctx));
                    p.turn((me.0 + o.0, me.1 + o.1), false);
                    if let Some(n) = p.nodes.last() {
                        (origin, h) = (n.pt(), n.h);
                    }
                    nodes = p.nodes;
                }
                nodes.extend(hyper_nodes_after(origin, h, ctx.steps, true, nodes.len()));
                if let Some(p) = plans.get_mut(&b) {
                    p.stop = nodes.len().min(ctx.steps);
                    p.nodes = nodes;
                    let tail = p.nodes.last().map_or(me, Node::pt);
                    (p.order.x, p.order.y) = tail;
                }
            }
        }
    }

    /// Растаскивание путей в звезде игрока: хвост пути, накрывающий «конец»
    /// корабля, записанного раньше, обрезается, остаток растягивается. Порядок — по квадрату прямого расстояния от
    /// корабля до конца его пути; у обработанных берётся уже новый «конец».
    pub(crate) fn untangle(&self, ctx: &Ctx, plans: &mut BTreeMap<ShipId, Plan>) {
        if !ctx.has_player {
            return;
        }
        struct Rec {
            id: ShipId,
            end: Pt,
            far: f64,
            r: f64,
        }
        let mut ids: Vec<ShipId> = (plans.iter())
            .filter(|(id, p)| self.may_tangle(&self.ships[id], p))
            .map(|(id, _)| *id)
            .collect();
        ids.sort_by_key(|id| (self.ships[id].list_pos, *id));
        let mut recs: Vec<Rec> = ids
            .into_iter()
            .map(|id| {
                let p = &plans[&id];
                let end = p.nodes.last().map_or(p.start.pt(), Node::pt);
                Rec {
                    id,
                    end,
                    far: dist2(p.start.pt(), end),
                    r: self.ships[&id].collision_radius,
                }
            })
            .collect();
        // Устойчивая сортировка: равные — по порядку списка звезды.
        recs.sort_by(|a, b| a.far.total_cmp(&b.far));
        for i in 0..recs.len() {
            let Some(p) = plans.get_mut(&recs[i].id) else {
                continue;
            };
            let full = p.nodes.len();
            // Последний узел без столкновения: накрывает чужой «конец» и ближе к нему, чем предыдущий.
            let clear = |k: usize| {
                let at = p.nodes[k - 1].pt();
                let before = if k > 1 {
                    p.nodes[k - 2].pt()
                } else {
                    p.start.pt()
                };
                !recs[..i].iter().any(|o| {
                    let d = dist2(at, o.end);
                    d < (recs[i].r + o.r).powi(2) && d < dist2(before, o.end)
                })
            };
            let keep = (1..=full).rev().find(|&k| clear(k)).unwrap_or(0);
            if keep == full {
                continue;
            }
            p.nodes.truncate(keep);
            if let Some(nodes) = stretched(&p.nodes) {
                p.nodes = nodes;
            }
            p.stop = p.nodes.len().min(ctx.steps);
            recs[i].end = p.nodes.last().map_or(p.start.pt(), Node::pt);
            let s = &self.ships[&recs[i].id];
            if s.order.kind == OrderKind::Fly && !s.hyper {
                settle_fly(s, ctx, p);
            }
            match p.end {
                // Вышедший из дыры: точка приказа — конец пути.
                End::HoleExit => (p.order.x, p.order.y) = recs[i].end,
                // Пришедший из гипера летит к точке выхода: она прежняя, а приказ остаётся, если за
                // сутки он до неё не дошёл.
                End::JumpArrive if !flight_done(s, ctx, p, (p.order.x, p.order.y)) => {
                    p.order.kind = OrderKind::Fly;
                }
                // Посадка у самого края планеты ([`World::may_tangle`]): обрезанный путь до неё не доводит.
                End::Land(id) => {
                    let sits = self.planets.get(&id).is_some_and(|pl| {
                        let rg = self.graph_radius(pl);
                        dist2(recs[i].end, pl.pos_at(1.0)) <= rg * rg + 1.0
                    });
                    if sits {
                        let len = p.nodes.len();
                        p.stop = if len >= 2 { len - 1 } else { len };
                    } else {
                        (p.end, p.order) = (End::Move, s.order);
                    }
                }
                _ => {}
            }
        }
    }

    /// Участвует ли корабль в растаскивании: не на планете, не у станции и не в гипере, приказ в эти сутки не
    /// кончается посадкой, стыковкой или уходом; не станция, не Террон, без «абсолютного» приказа, не дрон у хозяина.
    fn may_tangle(&self, s: &Ship, p: &Plan) -> bool {
        if s.planet.is_some() || s.docked.is_some() || s.is_station() {
            return false;
        }
        match p.end {
            // Пришедшие в эти сутки — уже в обычном космосе и без приказа; у потерявших приказ нет и «абсолютного».
            End::JumpArrive | End::HoleExit | End::TeleportIn | End::Clear => {}
            End::Move | End::Arrived if !s.ai.absolute => {}
            // Приказ доводит до конца только непустой путь с концом строго внутри планеты; у самой посадки допуск +1.
            End::Land(id)
                if !s.ai.absolute
                    && self.planets.get(&id).is_some_and(|pl| {
                        let rg = self.graph_radius(pl);
                        (p.nodes.last()).is_none_or(|n| dist2(n.pt(), pl.pos_at(1.0)) >= rg * rg)
                    }) => {}
            _ => return false,
        }
        if self.terron_id() == Some(s.id) {
            return false;
        }
        !(self.drone_returns(s)
            && (s.ai.drone.as_ref().and_then(|d| self.ships.get(&d.master)))
                .is_some_and(|m| dist((s.x, s.y), (m.x, m.y)) < s.speed))
    }

    /// Дрон, который возвращается к хозяину: «следовать за хозяином» стоит, хозяин есть, он в этой
    /// звезде и не в гипере.
    fn drone_returns(&self, s: &Ship) -> bool {
        (s.ai.drone.as_ref().filter(|d| d.follow))
            .and_then(|d| self.ships.get(&d.master))
            .is_some_and(|m| m.star == s.star && !m.hyper)
    }

    /// Уход целей следования в течение суток — после растаскивания: до ухода цели ведомый идёт
    /// по окончательному пути. `ids` — следующие.
    pub(crate) fn followers_left(
        &self,
        ids: &[ShipId],
        ctx: &Ctx,
        plans: &mut BTreeMap<ShipId, Plan>,
    ) {
        for id in ids {
            let s = &self.ships[id];
            let Some(tg) = self.ships.get(&s.order.obj) else {
                continue;
            };
            let Some(mut plan) = plans.remove(id) else {
                continue;
            };
            // Под замком скрипта путь этих суток проходится до конца, приказ остаётся, прыжка вдогонку нет.
            if plan.order.kind == OrderKind::Follow
                && s.ai.script_absolute == 0
                && let Some(tp) = plans.get(&tg.id)
            {
                self.target_leaves(s, tg, tp, ctx, &mut plan);
            }
            plans.insert(*id, plan);
        }
    }

    fn target_leaves(&self, s: &Ship, tg: &Ship, tp: &Plan, ctx: &Ctx, plan: &mut Plan) {
        if s.ai.script_absolute != 0 {
            return;
        }
        let dest = match tp.end {
            End::Depart { to, .. } => to,
            End::HoleEnter { hole, side } => match self.holes.get(&hole) {
                Some(h) => h.star(1 - side),
                None => return,
            },
            _ => return,
        };
        let k = tp.stop.min(tp.nodes.len());
        let jumps = matches!(tp.end, End::Depart { .. });
        let before = (s.list_pos, s.id) < (tg.list_pos, tg.id);
        let walked = if before { k } else { k.saturating_sub(1) };
        plan.before_left = Some((plan.stop, plan.order));
        if jumps
            && (self.dominator_jumps_after(s, tg, dest, ctx)
                || self.pirate_jumps_after(s, tg, dest, ctx))
        {
            let mut o = Order {
                kind: OrderKind::Jump,
                state: self.hyper_days(ctx.star.id, dest),
                obj: dest,
                x: plan.order.x,
                y: plan.order.y,
            };
            if let Some(p) = self.departure_point(s, dest) {
                o.x = p.0;
                o.y = p.1;
            }
            plan.order = o;
            plan.end = End::Move;
            plan.absolute = Some(true);
        } else {
            plan.stop = plan.stop.min(walked);
            // Состояние (режим слежения) остаётся.
            plan.order.kind = OrderKind::None;
            plan.order.obj = 0;
            plan.end = End::Clear;
        }
    }

    /// Доля прочности корпуса.
    fn hull_share(x: &Ship) -> f64 {
        x.gear
            .equipment
            .iter()
            .find(|i| i.kind == crate::speed::HULL)
            .map_or(0.0, |h| f64::from(h.hp) / f64::from(h.size.max(1)))
    }

    /// Звезда годится для прыжка вдогонку: игрок есть, звезда под коалицией и не защищена, номер хода больше 300
    /// или игрока там нет.
    fn chase_star_ok(&self, dest: StarId, ctx: &Ctx) -> bool {
        let has_player = !self.players.is_empty() || self.ships.values().any(|x| x.human);
        has_player
            && self
                .stars
                .get(&dest)
                .is_some_and(|st| st.ai.control[0] == crate::ai::view::SIDE_COALITION)
            && !self.star_protected(dest)
            && (ctx.day > self.rules.balance.routes.safe_days
                || !self.player_stars().contains(&dest))
    }

    fn pirate_jumps_after(&self, s: &Ship, tg: &Ship, dest: StarId, ctx: &Ctx) -> bool {
        use crate::ai::view::{LABEL_PIRATE, View, coalition};
        let routes = &self.rules.balance.routes;
        s.look.label == LABEL_PIRATE
            && s.look.pirate_kind == 0
            && s.player.is_none()
            && !s.human
            && coalition(tg.owner)
            && s.speed > 0.0
            && ctx.day.is_multiple_of(routes.pirate_cycle)
            && Self::hull_share(s) > routes.pirate_hp
            && Self::hull_share(tg) > routes.target_hp
            && self.stars.get(&dest).is_some_and(|st| !st.ai.faction)
            && self.chase_star_ok(dest, ctx)
            && crate::ai::power::chance(&View::light(self), s, tg) > routes.pirate_chance
    }

    fn dominator_jumps_after(&self, s: &Ship, tg: &Ship, dest: StarId, ctx: &Ctx) -> bool {
        let routes = &self.rules.balance.routes;
        use crate::ai::view::{LABEL_DOMINATOR, coalition};
        if s.look.label != LABEL_DOMINATOR
            || !coalition(tg.owner)
            || s.speed <= 0.0
            || !ctx.day.is_multiple_of(routes.follow_cycle)
        {
            return false;
        }
        let Some((kind, _)) = s.look.dominator else {
            return false;
        };
        if Self::hull_share(s) <= routes.follow_hp || Self::hull_share(tg) <= routes.target_hp {
            return false;
        }
        let mut list: Vec<&Ship> = self
            .ships
            .values()
            .filter(|x| x.star == ctx.star.id)
            .collect();
        list.sort_by_key(|x| (x.list_pos, x.id));
        let n = list.len();
        let Some(i) = list.iter().position(|x| x.id == s.id) else {
            return false;
        };
        // Счёт звезды по видам — только обычный космос.
        let doms = list
            .iter()
            .filter(|x| x.look.label == LABEL_DOMINATOR && crate::targets::in_space(x))
            .count();
        let kind_ok = (3..=5).contains(&kind)
            || ((1..=2).contains(&kind) && (i == 5 || i == 6) && doms > routes.minor_team);
        if i <= (n / routes.team_div).max(routes.skip_first) || doms <= routes.team || !kind_ok {
            return false;
        }
        self.chase_star_ok(dest, ctx)
    }
}

/// Снимается ли за сутки приказ «лететь» в точку `d`: на шаге, где корабль занял узел ровно в
/// точке, или на шаге, где узлов больше нет, — и когда путь пуст или кончился не в точке. Узлы кончились ровно с последним шагом вдали
/// от точки — приказ остаётся. Под замком скрипта не снимается никогда.
fn flight_done(s: &Ship, ctx: &Ctx, plan: &Plan, d: Pt) -> bool {
    let done = plan.nodes.len() < ctx.steps
        || (plan.nodes.len() == ctx.steps
            && (plan.nodes.last()).is_some_and(|n| dist(n.pt(), d) < 1e-6));
    done && s.ai.script_absolute == 0
}

/// Исход полёта в точку приказа ([`flight_done`]).
fn settle_fly(s: &Ship, ctx: &Ctx, plan: &mut Plan) {
    plan.order = s.order;
    if flight_done(s, ctx, plan, (s.order.x, s.order.y)) {
        plan.end = End::Arrived;
        plan.order.kind = OrderKind::None;
        plan.absolute = Some(false);
    } else {
        plan.end = End::Move;
        plan.absolute = None;
    }
}

/// Террон с приказом «полёт» до похода к звезде: вместо прямой — круг вокруг центра звезды
/// с нынешним радиусом. Шаг узла — поворот на `скорость / число_шагов / радиус` рад в сторону роста `atan2(y, x)`,
/// узлов на один меньше, чем шагов; курс не меняется, приказ остаётся.
fn plan_terron(s: &Ship, ctx: &Ctx, plan: Plan) -> Plan {
    let r = s.x.hypot(s.y);
    if r < 1e-6 || ctx.steps < 2 {
        return plan;
    }
    let a0 = s.y.atan2(s.x);
    let da = s.speed / ctx.steps as f64 / r;
    let nodes = (1..ctx.steps)
        .map(|i| {
            let a = a0 + da * i as f64;
            Node {
                x: r * a.cos(),
                y: r * a.sin(),
                h: s.angle,
            }
        })
        .collect();
    plan.with_nodes(nodes, ctx.steps)
}

fn star_correction(p: Pt, v: Pt, rc: f64) -> Pt {
    if !(dist2(p, (0.0, 0.0)) > rc * rc && dist2(v, (0.0, 0.0)) < rc * rc) {
        return v;
    }
    let u = (v.0 - p.0, v.1 - p.1);
    let a = u.0 * u.0 + u.1 * u.1;
    if a < 1e-12 {
        return v;
    }
    let b = 2.0 * (p.0 * u.0 + p.1 * u.1);
    let c = p.0 * p.0 + p.1 * p.1 - rc * rc;
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return v;
    }
    let t = (-b - disc.sqrt()) / (2.0 * a);
    let tp = (p.0 + u.0 * t, p.1 + u.1 * t);
    let l = dist(tp, v);
    let alpha = deg(l / rc);
    let theta = dir((0.0, 0.0), tp);
    let back = dir(tp, p);
    let th = if delta(theta, back) < 0.0 {
        theta + alpha
    } else {
        theta - alpha
    };
    polar(norm360(th), rc + 0.1)
}

/// Точка на луче от корабля к цели внутри кольца планеты: делим расстояние пополам, пока точка не выйдет за кольцо
/// (или расстояние не станет ≤ 30), затем двоичным поиском (до точности 10) берём нижнюю границу.
fn shrink_to_ring(me: Pt, target: Pt, planet: Pt, r_in: f64) -> Pt {
    let total = dist(me, target);
    // Координаты из присланного файла бывают любыми: поиск обязан кончиться, он идёт в общем пуле всех партий.
    if total < 1e-9 || !total.is_finite() {
        return target;
    }
    let u = ((target.0 - me.0) / total, (target.1 - me.1) / total);
    let at = |d: f64| (me.0 + u.0 * d, me.1 + u.1 * d);
    let mut d = total;
    for _ in 0..64 {
        d /= 2.0;
        if d <= 30.0 || dist(at(d), planet) > r_in {
            break;
        }
    }
    let (mut lo, mut hi) = (d, d * 2.0);
    for _ in 0..100 {
        if hi - lo <= 10.0 {
            break;
        }
        let mid = (lo + hi) / 2.0;
        if dist(at(mid), planet) > r_in {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(lo)
}
