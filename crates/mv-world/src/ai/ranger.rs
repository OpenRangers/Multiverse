//! Рейнджеры-NPC: рейнджер под сценарием, сбор предметов, выбор врага, «ближайшая цель» при нужде
//! в заправке и ремонте, «свободный выход», «убежище», свободный полёт. Задания, торговля, карьерные дела не
//! моделируются.

use super::enemy::{enemy_ok, guarded_prey, pursue, ranger_pick};
use super::items::{Collector, collect_into, free_space};
use super::power::{accepts_ransom, strength};
use super::queue::*;
use super::relation::{
    ST_ACTIVE_COALITION, ST_ACTIVE_PIRATE, ST_MIL_COALITION, ST_MIL_PIRATE, relation,
};
use super::rng::ShipRng;
use super::trade::{sale_price_with, trade_level};
use super::tree::Tree;
use super::view::*;
use super::{Act, Patch};
use crate::model::*;
use crate::path::dist;
use crate::speed::{ENGINE, TANK};
use std::collections::BTreeMap;

/// Лимит ходов сбора предметов рейнджером без напарника.
pub(crate) const PICKUP_TURNS: i64 = 50;

impl crate::model::World {
    /// Отношение планеты `planet` к кораблю `ship` (0…100) — для окна звезды клиента; `None` — нет планеты или
    /// корабля.
    pub fn planet_relation_to(&self, planet: PlanetId, ship: ShipId) -> Option<i32> {
        let p = self.planets.get(&planet)?;
        let s = self.ships.get(&ship)?;
        Some(planet_relation_any(&View::new(self), p, s))
    }

    /// Отношения всех обитаемых планет к кораблю `ship` (0…100) одним видом мира — для карты галактики сервера:
    /// [`World::planet_relation_to`] строит вид (обход всех кораблей) на каждую планету. Нет корабля — пусто.
    pub fn planet_relations_to(&self, ship: ShipId) -> std::collections::BTreeMap<PlanetId, i32> {
        let Some(s) = self.ships.get(&ship) else {
            return std::collections::BTreeMap::new();
        };
        let v = View::new(self);
        self.planets
            .values()
            .filter(|p| p.has_market())
            .map(|p| (p.id, planet_relation_any(&v, p, s)))
            .collect()
    }
}

fn faction_relation(w: &World, st: &Star, s: &Ship) -> i32 {
    let own = !s.human
        && s.player.is_none()
        && w.script_state_text(s.id) == Some(st.ai.faction_name.as_str());
    if own { 100 } else { 0 }
}

/// Видимое отношение планеты к рейнджеру, первое сработавшее: игрок с пиратским званием 7 в созвездии 20 у пиратской планеты,
/// кроме главной, — 100; необитаемая — 100; в звезде особой фракции — 100 для корабля
/// с той же фракцией в состоянии скрипта, иначе 0; владелец «доминаторы» — 0; в звезде рейнджера планета пиратов к рейнджеру стороны коалиции и
/// коалиционная планета к рейнджеру стороны пиратов — 0, кроме игрока у главной пиратской; пиратская планета, кроме
/// главной, берёт запись главной (главная не у пиратов — 50); иначе число из списка отношений планеты по номеру
/// рейнджера.
pub(crate) fn planet_relation(v: &View, p: &Planet, s: &Ship) -> i32 {
    let rates = &v.w.rules.balance.ranger;
    let player = s.human || s.player.is_some();
    let star = v.w.stars.get(&p.star);
    if player
        && p.owner == OWNER_PIRATES
        && !p.ai.main_pirate
        && s.ai.pirate_rank >= rates.clan_rank
        && star.is_some_and(|st| st.ai.constellation == 20)
    {
        return 100;
    }
    if p.owner == crate::econ::OWNER_EMPTY {
        return 100;
    }
    if let Some(st) = star.filter(|st| st.ai.faction) {
        return faction_relation(v.w, st, s);
    }
    if p.owner == OWNER_DOMINATORS {
        return 0;
    }
    let side = s.ai.standing;
    if p.star == s.star
        && !(player && p.ai.main_pirate)
        && ((p.owner == OWNER_PIRATES && matches!(side, ST_MIL_COALITION | ST_ACTIVE_COALITION))
            || (coalition(p.owner) && matches!(side, ST_ACTIVE_PIRATE | ST_MIL_PIRATE)))
    {
        return 0;
    }
    let src = if p.owner == OWNER_PIRATES && !p.ai.main_pirate {
        v.w.planets.values().find(|x| x.ai.main_pirate).unwrap_or(p)
    } else {
        p
    };
    if src.ai.main_pirate && src.owner != OWNER_PIRATES {
        return rates.neutral;
    }
    v.ranger_index(s.id)
        .and_then(|i| v.planet_attitude(src, i))
        .map_or(rates.neutral, i32::from)
}

/// Положение входит в маску положений стороны звезды `FactionStandingMasks`:
/// коалиция — 2…6, доминаторы — 0, пираты — 4…8.
pub(crate) fn standing_in_side_mask(standing: u8, control: u8) -> bool {
    match control {
        SIDE_COALITION => (2..=6).contains(&standing),
        SIDE_DOMINATORS => standing == 0,
        SIDE_PIRATES => (4..=8).contains(&standing),
        _ => false,
    }
}

/// Владельцы, один из которых нужен шаблону модуля с расовым ограничением у станции: положение в маске стороны звезды — владелец стороны (коалиция 0…4, доминаторы
/// 5, пираты 7); иначе по положению 2…5 — 0…4, 6…8 — 7; прочие — без проверки (`None`).
pub(crate) fn station_owners(standing: u8, control: u8) -> Option<std::ops::RangeInclusive<u8>> {
    if standing_in_side_mask(standing, control) {
        return Some(match control {
            SIDE_DOMINATORS => 5..=5,
            SIDE_PIRATES => 7..=7,
            _ => 0..=4,
        });
    }
    match standing {
        2..=5 => Some(0..=4),
        6..=8 => Some(7..=7),
        _ => None,
    }
}

/// Видимое отношение планеты к кораблю любого вида: пп. 1–3 и 5 и проверка положения в звезде — как у рейнджера; п. 4 по виду: рейнджер (и игрок) — как
/// [`planet_relation`]; транспорт — у планеты клана `min(50, ОВ[7][вл])`, иначе `ОВ[вл. планеты][вл]`; пират — у планеты
/// клана 100 своему (владелец 7), иначе `ОВ[7][вл]`, у коалиционной — `max(30, min(потолок, Round(ОВ·множитель)))` по
/// расе жителей; военный — 0 у планеты клана, иначе 100; доминатор — 0; транклюкатор — отношение планеты к его хозяину
/// по этому же правилу (без хозяина — 50); станция — 100, если её положение в маске стороны звезды
/// ([`standing_in_side_mask`]), иначе 0; прочие — 50. Планета доминаторов: к доминатору 100, к прочим 0.
pub(crate) fn planet_relation_any(v: &View, p: &Planet, s: &Ship) -> i32 {
    let rates = &v.w.rules.balance.ranger;
    let player = s.human || s.player.is_some();
    if player || s.look.label == LABEL_RANGER {
        return planet_relation(v, p, s);
    }
    if p.owner == crate::econ::OWNER_EMPTY {
        return 100;
    }
    let star = v.w.stars.get(&p.star);
    if let Some(st) = star.filter(|st| st.ai.faction) {
        return faction_relation(v.w, st, s);
    }
    if p.owner == OWNER_DOMINATORS {
        return if s.look.label == LABEL_DOMINATOR {
            100
        } else {
            0
        };
    }
    let side = s.ai.standing;
    if p.star == s.star
        && ((p.owner == OWNER_PIRATES && matches!(side, ST_MIL_COALITION | ST_ACTIVE_COALITION))
            || (coalition(p.owner) && matches!(side, ST_ACTIVE_PIRATE | ST_MIL_PIRATE)))
    {
        return 0;
    }
    if kind_of(s) == 5 {
        return s
            .ai
            .drone
            .as_ref()
            .and_then(|d| v.ship(d.master))
            .filter(|m| kind_of(m) != 5)
            .map_or(rates.neutral, |m| planet_relation_any(v, p, m));
    }
    if s.is_station() {
        let control = star.map_or(SIDE_COALITION, |st| st.ai.control[0]);
        return if standing_in_side_mask(s.ai.standing, control) {
            100
        } else {
            0
        };
    }
    let ov = |a: i32, b: i32| i32::from(v.w.rules.balance.relations.between(a, b));
    let clan = p.owner == OWNER_PIRATES;
    match s.look.label {
        LABEL_TRANSPORT if clan => ov(OWNER_PIRATES, s.owner).min(rates.neutral),
        LABEL_TRANSPORT => ov(p.owner, s.owner),
        LABEL_PIRATE if clan => {
            if s.owner == OWNER_PIRATES {
                100
            } else {
                ov(OWNER_PIRATES, s.owner)
            }
        }
        LABEL_PIRATE => {
            let factors = &v.w.rules.balance.factors;
            let r = usize::try_from(p.race).ok().filter(|r| *r < 5).unwrap_or(2);
            let x =
                (f64::from(ov(p.owner, s.owner)) * factors.attitude[r]).round_ties_even() as i32;
            x.min(factors.attitude_cap[r]).max(factors.attitude_floor)
        }
        LABEL_MILITARY if clan => 0,
        LABEL_MILITARY => 100,
        LABEL_DOMINATOR => 0,
        _ => rates.neutral,
    }
}

/// На станцию можно сесть: она в обычном космосе, не враг рейнджера, относится к нему не враждебно; станция
/// стороны пиратов принимает только корабль стороны пиратов.
fn station_open(v: &View, x: &Ship, s: &Ship) -> bool {
    (6..=13).contains(&kind_of(x))
        && v.in_space(x)
        && s.ai.enemy != x.id
        && relation(v, x, s) >= v.w.rules.balance.ranger.min_relation
        && (!matches!(x.ai.standing, ST_ACTIVE_PIRATE | ST_MIL_PIRATE)
            || (6..=ST_MIL_PIRATE).contains(&s.ai.standing))
}

/// «Ближайшая цель» рейнджера: планеты текущей звезды с отношением к рейнджеру не хуже
/// «враждебного» (в страхе — любые жилые), потом станции, на которые можно сесть; если ничего нет — звёзды в радиусе
/// прыжка. Оценка — сутки пути с расчётной скоростью корабля на момент решения; при равенстве остаётся первая цель
/// обхода. Последняя посадка не исключается. Тяг нет.
pub fn nearest_target(v: &View, s: &Ship, fear: bool) -> Option<Goal> {
    let rates = &v.w.rules.balance.ranger;
    let me = (s.x, s.y);
    let speed = v.w.day_speed(s);
    let mut best: Option<(i64, Goal)> = None;
    for p in v.planets_of(s.star) {
        if (coalition(p.owner) || p.owner == OWNER_PIRATES)
            && (fear || planet_relation(v, p, s) >= rates.min_relation)
        {
            let t = turns(dist(me, v.planet_pos(p)), speed);
            if t < best.map_or(rates.distance, |b| b.0) {
                best = Some((t, Goal::Land(p.id)));
            }
        }
    }
    for x in v.ships_in(s.star).iter().filter_map(|id| v.ship(*id)) {
        if station_open(v, x, s) {
            let t = turns(dist(me, (x.x, x.y)), speed);
            if t < best.map_or(rates.distance, |b| b.0) {
                best = Some((t, Goal::Dock(x.id)));
            }
        }
    }
    if best.is_some() {
        return best.map(|b| b.1);
    }
    nearest_star(v, s, speed, rates.distance, true)
}

/// «Убежище»: при `U > 0,9` или полном баке — последняя планета очереди Б, иначе
/// ближайшая из очереди. Одна тяга `U` при непустой очереди, пустая — ни тяги, ни цели.
fn refuge(v: &View, s: &Ship, rng: &mut ShipRng, queue: &[Entry]) -> Option<Goal> {
    let last = queue.last()?;
    let far = rng.unit() > v.w.rules.balance.ranger.far || v.tank_full(s);
    let e = if far {
        *last
    } else {
        nearest_in_queue(v, s, queue)?
    };
    Some(e.goal(s.star))
}

/// Конец ветки страха — и без напарника, и с ним: приказа всё ещё нет —
/// «убежище», не «абсолютно»; нет и после него — свободный полёт (`I`, `U`). «Свободного выхода» и торговой планеты
/// в страхе нет.
fn fear_end(v: &View, s: &Ship, rng: &mut ShipRng, tree: &mut Tree, queue: &[Entry]) {
    if !tree.empty() {
        return;
    }
    let g =
        refuge(v, s, rng, queue).unwrap_or_else(|| Goal::Fly(free_flight_point(v, s.star, rng)));
    tree.set(g, false);
}

/// Звезда в радиусе прыжка с наименьшей оценкой суток пути до точки края карты:
/// доминаторские, созвездие 20 и звёзды особой фракции
/// пропускаются. Оценка — строго меньше `limit`.
pub(super) fn nearest_star(
    v: &View,
    s: &Ship,
    speed: f64,
    limit: i64,
    skip20: bool,
) -> Option<Goal> {
    let me = (s.x, s.y);
    let mut best: Option<(i64, Goal)> = None;
    let radius = v.jump_radius(s);
    for st in v.stars_by_dist(s.star) {
        if st == s.star {
            continue;
        }
        if v.dist_round(s.star, st) > radius {
            break;
        }
        let Some(star) = v.w.stars.get(&st) else {
            continue;
        };
        if v.dominated(st)
            || (skip20 && star.ai.constellation == FORBIDDEN_CONSTELLATION)
            || star.ai.faction
        {
            continue;
        }
        // До прямой точки края карты, не до точки отправления прыжка.
        let Some(p) = v.w.edge_point(s, st) else {
            continue;
        };
        let t = turns(dist(me, p), speed);
        if t < best.map_or(limit, |b| b.0) {
            best = Some((t, Goal::Jump(st)));
        }
    }
    best.map(|b| b.1)
}

fn to_station_kind(v: &View, s: &Ship, kind: i32) -> Option<Goal> {
    let mut here = v
        .ships_in(s.star)
        .iter()
        .filter_map(|id| v.ship(*id))
        .filter(|x| kind_of(x) == kind && v.in_space(x))
        .peekable();
    here.peek()?;
    if let Some(x) = here.find(|x| station_open(v, x, s)) {
        return Some(Goal::Dock(x.id));
    }
    let range = v.w.engine_jump_range(s)?;
    for st in v.stars_by_dist(s.star).into_iter().skip(1) {
        let Some(star) = v.w.stars.get(&st) else {
            continue;
        };
        let counts = &star.ai.ship_counts;
        if counts[kind as usize] == 0 || counts[1] as usize > v.w.rules.balance.ranger.crowd {
            continue;
        }
        if v.dist_round(s.star, st) > range {
            break;
        }
        if star.ai.constellation == FORBIDDEN_CONSTELLATION {
            continue;
        }
        return Some(Goal::Jump(st));
    }
    None
}

/// «Запасная ближайшая цель» рейнджера в страхе: жилые планеты
/// этой звезды, кроме последней посадки, станции, на которые можно сесть (кроме последней станции), и звёзды в радиусе прыжка, оценка — сутки
/// пути. Отсчёт идёт от текущего приказа посадки или прыжка: новая
/// цель должна быть строго ближе. Звёзды смотрятся всегда и получают скидку 10 суток, если корпус цел больше чем на
/// 70 % и в звезде последняя посадка или последняя станция. Тяг нет. Планеты — не по очереди Б: та построена по первому
/// пересчёту страха, а здесь страх есть и отношение планеты не смотрится.
fn spare_target(v: &View, s: &Ship, tree: &Tree) -> Option<Goal> {
    let rates = &v.w.rules.balance.ranger;
    let me = (s.x, s.y);
    let mut best = match tree.kind() {
        OrderKind::Land | OrderKind::Jump => super::afterburner::order_days(v, s, &tree.cur),
        _ => rates.distance,
    };
    let mut goal = None;
    for p in v.planets_of(s.star) {
        if (coalition(p.owner) || p.owner == OWNER_PIRATES) && p.id != s.ai.last_planet {
            let t = turns(dist(me, v.planet_pos(p)), s.speed);
            if t < best {
                (best, goal) = (t, Some(Goal::Land(p.id)));
            }
        }
    }
    // Станции звезды, на которые можно сесть, кроме последней станции рейнджера — после планет.
    for x in v.ships_in(s.star).iter().filter_map(|id| v.ship(*id)) {
        if x.id != s.ai.last_station && station_open(v, x, s) {
            let t = turns(dist(me, (x.x, x.y)), s.speed);
            if t < best {
                (best, goal) = (t, Some(Goal::Dock(x.id)));
            }
        }
    }
    // Скидка звёздам: в этой звезде последняя посадка или последняя станция.
    let port_here =
        v.w.planets
            .get(&s.ai.last_planet)
            .is_some_and(|p| p.star == s.star)
            || v.ship(s.ai.last_station)
                .is_some_and(|x| s.ai.last_station != 0 && x.star == s.star);
    let healthy = v
        .hull_points(s)
        .is_some_and(|(w, hp)| hp * rates.hp_scale > w * rates.healthy);
    let discount = if healthy && port_here {
        rates.discount
    } else {
        0
    };
    let radius = v.jump_radius(s);
    for st in v.stars_by_dist(s.star) {
        if st == s.star {
            continue;
        }
        if v.dist_round(s.star, st) > radius {
            break;
        }
        let Some(star) = v.w.stars.get(&st) else {
            continue;
        };
        if v.dominated(st) || star.ai.constellation == FORBIDDEN_CONSTELLATION || star.ai.faction {
            continue;
        }
        // До прямой точки края карты, не до точки отправления прыжка.
        let Some(p) = v.w.edge_point(s, st) else {
            continue;
        };
        let t = turns(dist(me, p), s.speed) - discount;
        if t < best {
            (best, goal) = (t, Some(Goal::Jump(st)));
        }
    }
    goal
}

/// Итог повтора приказа напарника.
enum Repeat {
    /// Сделан: новый приказ или прежнее следование за напарником.
    Done(Option<Goal>),
    /// Не сделан; «ближайшая цель» вместо него — приказ не «абсолютный», сутки ведомого идут дальше.
    Instead(Option<Goal>),
}

/// Повтор приказа напарника. Не сделан — приказ ведомого
/// остаётся. Условие (*) — приказ ведомого не абсолютный или это следование за напарником.
/// - Напарник в космосе той же звезды: при (*) его прыжок (ему меньше 5 суток пути) — прыжок туда же; его посадка на
///   планету, которая ведомому годится, или на станцию, куда можно сесть (меньше 5 суток), — посадка туда же; его следование
///   за кораблём (меньше 3 суток, приказ ведомого не абсолютный) — следование за той же целью, режим 0; прыжок
///   напарника ещё далеко, а бак ведомого не полон — «ближайшая цель», повтор не сделан; иначе, если ведомый ещё не
///   следует за напарником, — следование за напарником, режим 0.
/// - Напарник на годной планете — посадка на неё; у станции, куда можно сесть, — посадка на станцию.
/// - Напарник в другой звезде — прыжок в звезду, куда он прыгает, иначе в его звезду: в радиусе прыжка или при полном
///   баке.
///
/// Повтор вдали, на планете и при заправке может быть абсолютным. Это свойство устанавливает вызывающий код.
fn repeat_partner(v: &View, s: &Ship, p: &Ship, tree: &Tree) -> Repeat {
    let done = |g: Option<Goal>| g.map_or(Repeat::Instead(None), |g| Repeat::Done(Some(g)));
    let rates = &v.w.rules.balance.ranger;
    if p.id == s.id || p.ai.prison != 0 {
        return Repeat::Instead(None);
    }
    let follows = tree.kind() == OrderKind::Follow && tree.cur.obj == p.id;
    let free = !tree.absolute || follows;
    // Планета «годится» ведомому: владелец не доминаторы и отношение не
    // враждебное (в страхе — любое, но в страхе повтора нет). Это не очередь Б: последняя посадка не исключается (пара
    // садится на одну планету раз за разом — ведомые 211 и 678, планета 228, сутки 352…356 `r007tape_A`), необитаемая
    // подходит, радиус прыжка не смотрится.
    let fits = |planet: PlanetId| {
        v.w.planets.get(&planet).is_some_and(|pl| {
            pl.owner != OWNER_DOMINATORS && planet_relation(v, pl, s) >= rates.min_relation
        })
    };
    let open = |id: ShipId| v.ship(id).is_some_and(|x| station_open(v, x, s));
    if p.star != s.star || p.hyper {
        // Обе проверки — по точному расстоянию между звёздами.
        let reach = |z: StarId| z != s.star && (v.jump_reaches(s, z) || v.tank_full(s));
        let can_fly = |z| super::relation::coalition_star(v, z) || v.half_tank_reaches(s, z);
        if p.order.kind == OrderKind::Jump && can_fly(p.order.obj) {
            return done(reach(p.order.obj).then_some(Goal::Jump(p.order.obj)));
        }
        return done((can_fly(p.star) && reach(p.star)).then_some(Goal::Jump(p.star)));
    }
    if let Some(planet) = p.planet {
        return done(fits(planet).then_some(Goal::Land(planet)));
    }
    if let Some(host) = p.docked {
        return done(open(host).then_some(Goal::Dock(host)));
    }
    let days = super::afterburner::order_days(v, p, &p.order);
    let obj = p.order.obj;
    match p.order.kind {
        OrderKind::Jump if days < rates.repeat_travel && free => {
            return done(Some(Goal::Jump(obj)));
        }
        OrderKind::Land if days < rates.repeat_travel && free => {
            if obj & OBJ_SHIP_BIT != 0 {
                if open(obj & !OBJ_SHIP_BIT) {
                    return done(Some(Goal::Dock(obj & !OBJ_SHIP_BIT)));
                }
            } else if fits(obj) {
                return done(Some(Goal::Land(obj)));
            }
        }
        OrderKind::Jump if !v.tank_full(s) => {
            return Repeat::Instead(if super::relation::coalition_star(v, obj) {
                Some(Goal::Jump(obj))
            } else {
                nearest_target(v, s, false)
            });
        }
        // И когда напарник следует за самим ведомым: следование за собой — сутки по прямой, в начале
        // следующих оно снимается.
        OrderKind::Follow if days < rates.repeat_follow && !tree.absolute => {
            return done(Some(Goal::Follow(obj, 0)));
        }
        _ => {}
    }
    if follows {
        return Repeat::Done(None);
    }
    done(free.then_some(Goal::Follow(p.id, 0)))
}

/// Что делает с рейнджером скрипт, к которому он привязан.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scripted {
    /// Не привязан или вид состояния — «обычный ИИ» (вид 5): дерево вида как обычно.
    Free,
    /// Вид 4 «сесть на планету»: на ней — стоит, на другой планете или у станции — взлёт, в космосе — посадка.
    Land(PlanetId),
    /// Сутки ведёт скрипт, а вид состояния неизвестен: прежний приказ остаётся.
    Hold,
}

pub(crate) fn script_kind(script: &str, state: i32, s: &Ship) -> Option<Option<PlanetId>> {
    let name = script.rsplit('.').next().unwrap_or(script);
    match (name, state) {
        ("MS_Begin", 7) => Some(Some(s.ai.home)),
        ("PC_fem_rangers", 1 | 3) => Some(None),
        _ => None,
    }
}

/// Рейнджер под сценарием: привязан к скрипту и вид состояния не «обычный ИИ», либо есть
/// абсолютный приказ скрипта, — дерево вида не выполняется вовсе.
pub fn scripted(v: &View, s: &Ship) -> Scripted {
    // Исходник скрипта подложен и исполняется — вид состояния из него.
    if let Some(o) = v.w.script_state_order(s.id) {
        use crate::scripts::StateOrder;
        return match o {
            StateOrder::Ai if s.ai.script_absolute == 0 => Scripted::Free,
            StateOrder::Land(Some(p)) => Scripted::Land(p),
            _ => Scripted::Hold,
        };
    }
    let Some(b) = v.w.ai.script_ships.iter().find(|b| b.ship == s.id) else {
        return Scripted::Free;
    };
    match script_kind(&b.script, b.state, s) {
        Some(Some(p)) if p != 0 => Scripted::Land(p),
        Some(Some(_)) => Scripted::Hold,
        // «Обычный ИИ» или вид неизвестен: дерево вида, если нет абсолютного приказа скрипта.
        _ if s.ai.script_absolute == 0 => Scripted::Free,
        _ => Scripted::Hold,
    }
}

/// Приказ скрипта рейнджеру в космосе: посадка на планету состояния, если она в этой
/// звезде.
fn script_in_space(v: &View, s: &Ship, how: Scripted) -> Act {
    match how {
        Scripted::Land(p) if v.w.planets.get(&p).is_some_and(|pl| pl.star == s.star) => {
            Act::Set(Goal::Land(p))
        }
        _ => Act::Keep,
    }
}

/// Желаемое свободное место рейнджера: торговец `⌊0,15·вес корпуса⌋ + 30`, пират
/// `⌊0,1·вес⌋ + 40`, воин `⌊0,1·вес⌋ + 30`.
pub(crate) fn desired_free(v: &View, s: &Ship) -> i32 {
    let rates = &v.w.rules.balance.ranger;
    let w = f64::from(v.hull_points(s).map_or(0, |h| h.0));
    match s.ai.preference {
        0 => (rates.free_trade * w).floor() as i32 + rates.reserve,
        1 => (rates.free * w).floor() as i32 + rates.reserve_pirate,
        _ => (rates.free * w).floor() as i32 + rates.reserve,
    }
}

/// «Нужда догнать по богатству»: `богатство / средний капитал < A` или доля от
/// наибольшего капитала (одинарная точность) `< B`; оба капитала — поля корня сейва начала суток, богатство —
/// текущее. `A` и `B` по карьере: торговец 1,5 и 0,4, пират 0,9 и 0,35, воин 0,8 и 0,25.
pub(super) fn catching_up(v: &View, s: &Ship) -> bool {
    catching_up_at(v, s, super::items::current_wealth(s))
}

/// То же при богатстве `wealth`: при продаже груза оно меняется с каждым товаром.
pub(super) fn catching_up_at(v: &View, s: &Ship, wealth: f64) -> bool {
    let (a, b) = [
        (
            v.w.rules.balance.ranger.trade_avg,
            v.w.rules.balance.ranger.trade_best,
        ),
        (
            v.w.rules.balance.ranger.pirate_avg,
            v.w.rules.balance.ranger.pirate_best,
        ),
        (
            v.w.rules.balance.ranger.fighter_avg,
            v.w.rules.balance.ranger.fighter_best,
        ),
    ][usize::from(s.ai.preference.min(2))];
    let top = v.w.ai.max_capital;
    let share = if top > 0 {
        (wealth / f64::from(top)) as f32
    } else {
        0.0
    };
    wealth / f64::from(v.w.ai.avg_capital.max(1)) < a || f64::from(share) < b
}

/// Лучшая торговая планета очереди. По товарам: груз в трюме, который
/// здесь продаётся дороже средней цены закупки, даёт прибыль; товар вне трюма, который здесь дешевле 0,7 средней цены
/// галактики, — выгоду `min(деньги div цена, свободное место, остаток) · (средняя − цена)`. Оценка — `прибыль +
/// min(прибыль, выгода)`, в текущей звезде `× 1,6`; берётся первая планета очереди с наибольшей положительной
/// оценкой. Суммы — в одинарной точности. Тяг нет. Множители угрозы и трафика текущей звезды общие для всех планет
/// и на выбор не влияют — здесь опущены; сдвиги здоровья в навыке торговли не учтены.
fn trade_planet(v: &View, s: &Ship, queue: &[Entry]) -> Option<Goal> {
    let rates = &v.w.rules.balance.ranger;
    let level = trade_level(v, s);
    let mid = v.w.price_bounds();
    let money = i64::from(s.ai.money);
    let free = i64::from(free_space(s));
    let mut best: Option<(f32, Entry)> = None;
    for e in queue {
        let Some(p) = v.w.planets.get(&e.planet) else {
            continue;
        };
        if !(coalition(p.owner) || p.owner == OWNER_PIRATES) {
            continue;
        }
        let (mut profit, mut gain) = (0.0f32, 1.0f32);
        for (k, slot) in p.econ.market.iter().enumerate() {
            let crate::CargoSlot { count, cost, .. } = s.ai.cargo[k];
            let buy = i64::from(slot.buy);
            let avg = i64::from(mid[k].mid);
            if count > 0 {
                let mean = f64::from(cost) / f64::from(count);
                let sale = sale_price_with(&v.w.rules.balance.factors, slot, level) as f64;
                if sale > mean {
                    profit = (f64::from(profit) + (sale - mean) * f64::from(count)) as f32;
                }
            } else if rates.cheap * avg as f64 > buy as f64 {
                let n = (money / buy.max(1)).min(free.min(i64::from(v.stock(p, k))));
                gain = (f64::from(gain) + (n * (avg - buy)) as f64) as f32;
            }
        }
        let mut score = profit + profit.min(gain);
        if e.star == s.star {
            score = (f64::from(score) * rates.local) as f32;
        }
        if score > best.map_or(0.0, |b| b.0) {
            best = Some((score, *e));
        }
    }
    best.map(|b| b.1.goal(s.star))
}

pub fn trade_scores(v: &View, s: &Ship) -> Vec<(PlanetId, StarId, f32, f32, f32)> {
    let rates = &v.w.rules.balance.ranger;
    let level = trade_level(v, s);
    let mid = v.w.price_bounds();
    let money = i64::from(s.ai.money);
    let free = i64::from(free_space(s));
    let mut out = Vec::new();
    for e in super::queue::ranger_queue(v, s, false) {
        let Some(p) = v.w.planets.get(&e.planet) else {
            continue;
        };
        if !(coalition(p.owner) || p.owner == OWNER_PIRATES) {
            continue;
        }
        let (mut profit, mut gain) = (0.0f32, 1.0f32);
        for (k, slot) in p.econ.market.iter().enumerate() {
            let crate::CargoSlot { count, cost, .. } = s.ai.cargo[k];
            let buy = i64::from(slot.buy);
            let avg = i64::from(mid[k].mid);
            if count > 0 {
                let mean = f64::from(cost) / f64::from(count);
                let sale = sale_price_with(&v.w.rules.balance.factors, slot, level) as f64;
                if sale > mean {
                    profit = (f64::from(profit) + (sale - mean) * f64::from(count)) as f32;
                }
            } else if rates.cheap * avg as f64 > buy as f64 {
                let n = (money / buy.max(1)).min(free.min(i64::from(v.stock(p, k))));
                gain = (f64::from(gain) + (n * (avg - buy)) as f64) as f32;
            }
        }
        let mut score = profit + profit.min(gain);
        if e.star == s.star {
            score = (f64::from(score) * rates.local) as f32;
        }
        out.push((e.planet, e.star, profit, gain, score));
    }
    out
}

/// «Перегруз»: `вес корпуса − желаемое свободное место < вес
/// вещей`. Вещи — все предметы, кроме надетого корпуса (надетые и нет, с узлами, микромодулями и запасным корпусом), и
/// все артефакты, без единиц товара. Так же у ведомого.
fn overloaded(v: &View, s: &Ship) -> bool {
    let Some(hull) = v.hull(s) else {
        return false;
    };
    let things: i64 = s
        .gear
        .equipment
        .iter()
        .filter(|i| !std::ptr::eq(*i, hull))
        .chain(s.gear.artifacts.iter())
        .map(|i| i64::from(i.size))
        .sum();
    i64::from(hull.size - desired_free(v, s)) < things
}

/// «Неиспользуемое оборудование»: ненадетый предмет вида 42…49 — корпус, бак,
/// двигатель, радар, сканер, дроид, захват, генератор защиты. Орудия, узлы, микромодули и артефакты не в счёт.
fn unused_gear(s: &Ship) -> bool {
    s.gear
        .equipment
        .iter()
        .any(|i| !i.installed && (crate::speed::HULL..=DEFENSE).contains(&i.kind))
}

fn needs(v: &View, s: &Ship) -> bool {
    overloaded(v, s)
        || !v.hull_full(s)
        || v.gear_broken(s)
        || !v.tank_full(s)
        || (unused_gear(s) && free_space(s) < desired_free(v, s))
}

/// Сведения о звезде для «свободного выхода».
/// «Союзники» (виды 1…5), доминаторы (вид 0) и рейнджеры — из счёта звезды по видам ([`AiStar::ship_counts`]: обычный
/// космос, доминион, станции в гипере; обновляется в конце суток звезды и после Г6, а не сейчас). Кораблей — весь список звезды, с
/// севшими и летящими сюда гипером; силы в лучшем рейнджере — тоже по всему списку, кроме Блазера, Келлера и Террона.
struct StarCount {
    ships: usize,
    allies: usize,
    doms: usize,
    rangers: usize,
    ally_power: f64,
    dom_power: f64,
}

fn star_count(v: &View, st: StarId, best: f64) -> StarCount {
    let counts = v.w.stars.get(&st).map_or([0; 14], |x| x.ai.ship_counts);
    let mut c = StarCount {
        ships: v.listed_in(st),
        allies: counts[1..=5].iter().sum::<u32>() as usize,
        doms: counts[0] as usize,
        rangers: counts[1] as usize,
        ally_power: 0.0,
        dom_power: 0.0,
    };
    for &id in v.w.ships.ids_in(st).iter() {
        let Some(x) = v.ship(id).filter(|x| !v.w.ai.bosses.contains(&x.id)) else {
            continue;
        };
        match kind_of(x) {
            1..=5 => c.ally_power += strength(v, x) / best,
            0 => c.dom_power += strength(v, x) / best,
            _ => {}
        }
    }
    c
}

/// Блазер, если он числится в звезде `st`: сравнивается только его звезда, быть в открытом космосе ему не обязательно.
fn blazer_in<'a>(v: &'a View, st: StarId) -> Option<&'a Ship> {
    let id = v.w.ai.bosses[0];
    v.ship(id).filter(|b| id != 0 && b.star == st)
}

/// Звезда годится как промежуточная на пути «свободного выхода»: жилая не доминаторская планета с отношением к
/// рейнджеру не враждебным, союзников ≤ 20, рейнджеров ≤ 9.
fn waypoint_ok(v: &View, s: &Ship, st: StarId, best: f64) -> bool {
    let rates = &v.w.rules.balance.ranger;
    let planet = v.planets_of(st).into_iter().any(|p| {
        (coalition(p.owner) || p.owner == OWNER_PIRATES)
            && planet_relation(v, p, s) >= i32::from(rates.route_relation)
    });
    if !planet {
        return false;
    }
    let c = star_count(v, st, best);
    c.allies <= rates.route_allies && c.rangers <= rates.route_rangers
}

fn constellation(v: &View, st: StarId) -> u32 {
    v.w.stars.get(&st).map_or(0, |x| x.ai.constellation)
}

/// Первый скачок пути к звезде `goal`: шаг из A в B возможен,
/// если точное расстояние `D` не длиннее `R = min(ёмкость бака, прыжок двигателя)` и `ёмкость/√2` (сырые числа
/// предметов). Источники — звёзды по возрастанию расстояния от текущей, каждый один раз и только уже достигнутый.
/// `Some(текущая)` — цель достижима одним скачком.
fn first_hop(v: &View, s: &Ship, goal: StarId, best: f64) -> Option<StarId> {
    let item = |kind: u8| {
        s.gear
            .equipment
            .iter()
            .find(|i| i.kind == kind && i.installed)
    };
    let cap = f64::from(item(TANK)?.cap);
    let r = cap.min(f64::from(item(ENGINE)?.jump_range()));
    let here = s.star;
    let step = |a: StarId, b: StarId| {
        // Квадраты — без корня: при ёмкости 20 и `D² = 200` шаг проходит ровно по границе.
        v.w.star_dist2(a, b)
            .is_some_and(|d2| d2 <= r * r && 2.0 * d2 <= cap * cap)
    };
    // Звезда → источник, из которого она достигнута (текущая — корень, в карте её нет).
    let mut by: BTreeMap<StarId, StarId> = BTreeMap::new();
    for src in v.stars_by_dist(here) {
        if (src != here && !by.contains_key(&src))
            || constellation(v, src) == FORBIDDEN_CONSTELLATION
        {
            continue;
        }
        for st in v.stars_by_dist(src) {
            if st == src || constellation(v, st) == FORBIDDEN_CONSTELLATION {
                continue;
            }
            if !step(src, st) {
                break;
            }
            if st == goal {
                let mut x = src;
                while let Some(&up) = by.get(&x) {
                    if up == here {
                        break;
                    }
                    x = up;
                }
                return Some(x);
            }
            if st != here && !by.contains_key(&st) && waypoint_ok(v, s, st, best) {
                by.insert(st, src);
            }
        }
    }
    None
}

/// «Свободный выход»: звезда прыжка; `None` — шаг ничего не выдал (в том числе цель
/// достижима одним скачком). Тяга ГПСЧ — одна `U` у звезды с Блазером, где союзников больше 6.
fn free_exit(v: &View, s: &Ship, rng: &mut ShipRng) -> Option<StarId> {
    let rates = &v.w.rules.balance.ranger;
    if s.ai.cargo.iter().any(|c| c.count != 0)
        || !s
            .gear
            .equipment
            .iter()
            .any(|i| i.kind == HOOK && i.installed)
        || !v.hull_full(s)
    {
        return None;
    }
    let here = s.star;
    let best = if v.max_strength > 0.0 {
        v.max_strength
    } else {
        1.0
    };
    let own = strength(v, s) / best;
    let half = i64::from(v.tank(s).map_or(0, |t| t.0) / rates.fuel_div);
    let radius = v.jump_radius(s);
    let aggression = i32::from(s.ai.aggression);
    let threshold = match s.ai.preference {
        0 => rates.trade_threshold,
        1 => 1,
        _ => 0,
    };
    let order = v.stars_by_dist(here);
    let mut remembered: Option<StarId> = None;
    // Первый обход: звёзды в радиусе прыжка.
    for &st in &order {
        if st == here {
            continue;
        }
        let d = v.dist_round(here, st);
        if d > radius {
            break;
        }
        let Some(star) = v.w.stars.get(&st) else {
            continue;
        };
        if star.ai.constellation == FORBIDDEN_CONSTELLATION {
            continue;
        }
        let c = star_count(v, st, best);
        let side = star.ai.control[0];
        if let Some(b) = blazer_in(v, st) {
            let ok = aggression >= rates.aggression
                && (c.allies <= rates.allies || rng.unit() >= rates.exit)
                && !accepts_ransom(v, s, b)
                && (side == SIDE_COALITION || half >= d);
            if !ok {
                continue;
            }
        }
        if c.ships > rates.ships {
            continue;
        }
        let battle = star.ai.battle;
        let dominated = side == SIDE_DOMINATORS;
        if dominated
            && ((half > d && c.allies > 0)
                || (c.allies > rates.team && c.allies > c.doms && c.ally_power > c.dom_power))
        {
            if battle {
                return Some(st);
            }
            remembered.get_or_insert(st);
        }
        if dominated && c.ally_power + own + rates.advantage > c.dom_power && half > d {
            if c.ally_power + own > c.dom_power {
                return Some(st);
            }
            remembered.get_or_insert(st);
        }
        if battle
            && side == SIDE_COALITION
            && (c.ships / rates.team_div > c.doms
                || threshold + rates.ally_margin < c.allies
                || half > d
                || c.ally_power + own > c.dom_power)
        {
            return Some(st);
        }
    }
    if remembered.is_some() {
        return remembered;
    }
    // Второй обход: все звёзды, кандидат — не под коалицией; первый найденный путь кончает обход.
    for &st in &order {
        let Some(star) = v.w.stars.get(&st) else {
            continue;
        };
        if st == here
            || star.ai.constellation == FORBIDDEN_CONSTELLATION
            || star.ai.control[0] == SIDE_COALITION
        {
            continue;
        }
        let c = star_count(v, st, best);
        if c.allies > rates.ally_limit
            || (blazer_in(v, st).is_some()
                && !(aggression >= rates.blazer_aggression && c.allies <= rates.blazer_team))
        {
            continue;
        }
        if let Some(hop) = first_hop(v, s, st, best) {
            return (hop != here).then_some(hop);
        }
    }
    None
}

/// Кандидат `k` становится ведомым `leader`: напарник, дни контракта, деньги `sum`, приказ
/// не «абсолютный».
pub(crate) fn enlist(k: &mut Ship, leader: ShipId, sum: u32, days: u32) {
    k.ai.money = k.ai.money.saturating_add(sum);
    k.ai.partner = leader;
    k.ai.partner_days = days;
    k.ai.absolute = false;
}

/// Вербовка напарника рейнджером. Тяги — из
/// генератора вербующего `В`: `U₁` на каждого прошедшего кандидата; отказ — `U₂` (`> 0,1` — следующий); не прошёл
/// согласие — `U₃`. Согласие — в патч (кандидат, сумма, дни) и деньги `В`. Предложение, на котором обход кончился в
/// звезде игрока, — в эфир.
pub(super) fn recruit(v: &View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch) {
    let terms = &v.w.rules.balance.contract;
    if !v.in_space(s)
        || s.ai.partner != 0
        || s.human
        || s.player.is_some()
        || super::stay::under_script(v, s)
    {
        return;
    }
    let lead = super::buy::skill_of(v.w, s, 5);
    // Завербованные раньше в этом же ходу (повтор суток внутри перемирия) — уже ведомые.
    let mut mine = (v.follower_count(s.id) + patch.recruits.len()) as i32;
    let mut money = patch.money.unwrap_or(s.ai.money);
    let me = v.w.ship_measures(s);
    if lead <= mine
        || me.wealth / terms.recruit_wealth_div > money as i32
        || f64::from(me.wealth) < terms.recruit_capital * f64::from(v.w.ai.avg_capital)
        || me.strength < (terms.recruit_strength * v.avg_strength) as f32
    {
        return;
    }
    let r = v.radar_range(s);
    let r2 = r * r;
    let pirate = s.owner == OWNER_PIRATES;
    let player_here = v.w.player_stars().contains(&s.star);
    let my_place = v.w.last_rating(s.id).0;
    let mut offers = 0;
    for &id in v.ships_in(s.star) {
        let Some(x) = v.ship(id) else { continue };
        if x.id == s.id
            || x.look.label != LABEL_RANGER
            || x.human
            || x.player.is_some()
            || !v.in_space(x)
            || (x.owner == OWNER_PIRATES) != pirate
            || super::stay::under_script(v, x)
            || x.ai.partner == s.id
            || patch.recruits.iter().any(|r| r.0 == x.id)
            || x.ai.enemy == s.id
            || s.ai.enemy == x.id
            || (x.x - s.x).powi(2) + (x.y - s.y).powi(2) > r2
            || relation(v, x, s) < terms.recruit_relation
        {
            continue;
        }
        let u1 = rng.unit();
        if (u1 < terms.recruit_rank_roll && s.ai.rank < x.ai.rank)
            || my_place > v.w.last_rating(x.id).0
        {
            continue;
        }
        let w = v.w.ship_measures(x).wealth.max(0);
        let sum = (crate::econ::rd(f64::from(money) * terms.recruit_share).max(0))
            .min(w / terms.recruit_price_div)
            .max(0) as u32;
        let rel = relation(v, x, s);
        let months = crate::ship_deal::hire_months(
            v.w,
            f64::from(sum),
            super::items::current_wealth(x),
            f64::from(rel),
        );
        // Отказы по порядку и их реплики.
        let no = if rel < terms.join {
            "Suspect"
        } else if x.ai.partner != 0 {
            "AlreadyHavePartner"
        } else if v.follower_count(x.id)
            > usize::from(patch.partner_leave.is_some_and(|p| p.0 == x.id))
        {
            "ILeader"
        } else if lead <= mine {
            "NeedLeadership"
        } else if x.ai.rank > s.ai.rank {
            "YouNeedInMoreRank"
        } else if months == 0 {
            "SmallMoney"
        } else {
            ""
        };
        let refused = !no.is_empty();
        if refused && rng.unit() > terms.recruit_retry {
            continue;
        }
        // Согласие — те же проверки ещё раз: прошли только без отказа выше.
        let agreed = !refused;
        let end_roll = if agreed {
            patch.recruits.push((x.id, sum, terms.month * months));
            money -= sum;
            patch.money = Some(money);
            mine += 1;
            false
        } else {
            rng.unit() > terms.recruit_end
        };
        if (agreed || end_roll) && player_here {
            let reply = if agreed { "Ok" } else { no };
            patch.chats.push(crate::hail::Chat {
                from: s.id,
                to: x.id,
                ask: "Talk.Partner.Send".into(),
                reply: format!("Talk.Partner.{reply}"),
                money: sum,
                months,
                ..Default::default()
            });
            break;
        }
        offers += 1;
        if offers >= terms.recruit_offers {
            break;
        }
    }
}

pub fn decide(v: &mut View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch) -> Act {
    let how = scripted(v, s);
    if how != Scripted::Free {
        patch.tag = "рейн:скрипт";
        return script_in_space(v, s, how);
    }
    let mut tree = Tree::new(s);
    run(v, s, rng, patch, &mut tree);
    let (act, abs) = tree.finish();
    patch.absolute = abs;
    act
}

/// Враг сел на планету (и ушёл в её гарнизон), а приказ — за ним: 20 % — приказ снимается, тяга `U` в любом случае.
pub(super) fn quit_landed(v: &View, s: &Ship, rng: &mut ShipRng, tree: &mut Tree) {
    if v.chases_landed(&tree.cur, s.ai.enemy) && rng.unit() < v.w.rules.balance.raider.chance {
        tree.clear();
    }
}

/// Объект-цель приказа: корабль (0), планета (1), звезда (2), дыра (3); у «нет» и «полёта» — нет.
pub(crate) fn order_object(o: &Order) -> Option<(u8, u32)> {
    match o.kind {
        OrderKind::Follow => Some((0, o.obj)),
        OrderKind::Land if o.obj & OBJ_SHIP_BIT != 0 => Some((0, o.obj & !OBJ_SHIP_BIT)),
        OrderKind::Land => Some((1, o.obj)),
        OrderKind::Jump => Some((2, o.obj)),
        OrderKind::Hole => Some((3, o.obj)),
        _ => None,
    }
}

/// Приказ ведомого `s` в начале дерева уже повторяет лидера `p` — условия ранней проверки. В страхе они и кончают сутки. Без страха — только неабсолютный приказ: следование за
/// лидером или тот же объект, что у приказа лидера, вид которого не смотрится, — погоня за общим врагом тоже. Команда игрока «ко мне» — следование абсолютное, её сутки идут дальше.
fn repeats_leader(v: &View, s: &Ship, p: &Ship, tree: &Tree, fear: bool) -> bool {
    let target = order_object(&tree.cur);
    let same_target = target.is_some() && target == order_object(&p.order);
    if fear {
        return matches!(tree.kind(), OrderKind::Land | OrderKind::Jump)
            && (same_target
                || super::afterburner::order_days(v, s, &tree.cur)
                    < v.w.rules.balance.ranger.repeat_days);
    }
    !tree.absolute && (same_target || target == Some((0, p.id)))
}

/// Ранняя проверка ведомого кончит его сутки: разговоров — вымогательства и
/// просьбы о помощи — в них нет. Те же условия, что в самом дереве ([`run`]); тяг нет.
pub(super) fn follower_done(v: &View, s: &Ship, patch: &Patch) -> bool {
    let Some(p) = v.ship(s.ai.partner).filter(|_| s.ai.partner != 0) else {
        return false;
    };
    let mut tree = Tree::new(s);
    if tree.kind() == OrderKind::Follow && !v.ship(s.order.obj).is_some_and(|t| t.star == s.star) {
        tree.clear();
    }
    let (fear, _) = super::fear::ranger_day(v, s, patch);
    if !repeats_leader(v, s, p, &tree, fear) {
        return false;
    }
    fear || matches!(repeat_partner(v, s, p, &tree), Repeat::Done(_))
}

fn run(v: &mut View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch, tree: &mut Tree) {
    let rates = &v.w.rules.balance.ranger;
    let here = s.star;
    // Цель в другой звезде; телепорт внутри своей (база `CB`) — не уход.
    if tree.kind() == OrderKind::Follow && !v.ship(s.order.obj).is_some_and(|t| t.star == here) {
        tree.clear();
    }
    // Страх; цикл угроз может сменить врага — дальше решение видит нового.
    let (fear, changed) = super::fear::ranger_day(v, s, patch);
    patch.in_fear = Some(fear);
    let renewed;
    let s = match changed {
        Some(e) => {
            patch.enemy = Some(e);
            let mut c = s.clone();
            c.ai.enemy = e;
            renewed = c;
            &renewed
        }
        None => s,
    };
    // Очередь Б — по первому пересчёту страха суток, из общей части, и дальше не перестраивается; ветки ниже — по второму.
    let queue = ranger_queue(v, s, patch.first_fear.unwrap_or(fear));
    // Напарник (игрок или другой рейнджер) ведёт за собой: ведомый каждый день повторяет его приказ.
    if s.ai.partner != 0 {
        patch.tag = "рейн:напарник";
        let Some(p) = v.ship(s.ai.partner) else {
            return;
        };
        patch.planet_queue = Some(queue.clone());
        let early = repeats_leader(v, s, p, tree, fear);
        let other = p.star != here || p.hyper;
        if fear {
            if early {
                return;
            }
            quit_landed(v, s, rng, tree);
            if other && super::relation::coalition_star(v, p.star) {
                let to = if p.order.kind == OrderKind::Jump
                    && p.order.obj != here
                    && super::relation::coalition_star(v, p.order.obj)
                {
                    p.order.obj
                } else {
                    p.star
                };
                if to != here {
                    tree.set(Goal::Jump(to), true);
                    return;
                }
            }
            if let Some(g) = spare_target(v, s, tree) {
                tree.set(g, false);
            }
            super::afterburner::call_if_fleeing(v, s, tree, patch);
            fear_end(v, s, rng, tree, &queue);
            return;
        }
        let near = !other && matches!(p.order.kind, OrderKind::None | OrderKind::Fly);
        let limit = if !early && !tree.absolute && near {
            rates.nearby
        } else {
            0
        };
        let mut list = s.ai.pickups.clone();
        collect_into(v, s, tree, limit, Collector::Ranger, &mut list);
        patch.pickups = Some(list);
        // `true` — повтор сделан.
        let repeat = |tree: &mut Tree| {
            let following = tree.kind() == OrderKind::Follow && tree.cur.obj == p.id;
            let g = match repeat_partner(v, s, p, tree) {
                Repeat::Done(Some(g)) => g,
                Repeat::Done(None) => return true,
                Repeat::Instead(g) => {
                    if let Some(g) = g {
                        tree.set(g, false);
                    }
                    return false;
                }
            };
            let absolute = match g {
                Goal::Jump(_) => other,
                Goal::Land(_) => p.planet.is_some() || !v.tank_full(s),
                Goal::Dock(_) => p.docked.is_none() && (following || !v.tank_full(s)),
                _ => false,
            };
            tree.set(g, absolute);
            true
        };
        // Ранняя проверка: повтор сделан (или ведомый уже следует за напарником — приказ не меняется) — сутки кончены.
        if early && repeat(tree) {
            return;
        }
        quit_landed(v, s, rng, tree);
        follower_tail(v, s, p, rng, patch, tree, &queue, repeat);
        return;
    }
    patch.planet_queue = Some(queue.clone());
    quit_landed(v, s, rng, tree);

    if fear {
        patch.tag = "рейн:страх";
        // «Запасная цель» — при любом приказе, заменяет его только строго более близкая; не «абсолютно».
        if let Some(g) = spare_target(v, s, tree) {
            tree.set(g, false);
        }
        // Несёт узлы — к центру рейнджеров (станция вида 6) как к ближайшему, «абсолютно».
        if s.gear
            .equipment
            .iter()
            .skip(1)
            .any(|i| i.kind == crate::item_look::PROTOPLASM)
            && let Some(g) = to_station_kind(v, s, 6)
        {
            tree.set(g, true);
        }
        // Блазер в звезде и агрессия меньше 40 — «убежище» при любом приказе, «абсолютно».
        if i32::from(s.ai.aggression) < rates.refuge_aggression
            && blazer_in(v, here).is_some()
            && let Some(g) = refuge(v, s, rng, &queue)
        {
            tree.set(g, true);
        }
        // Приказ — посадка или прыжок (и выданный только что): сброс груза преследователю, как у торговца;
        // иначе погоня за врагом. Затем форсаж при посадке или прыжке.
        if matches!(tree.kind(), OrderKind::Land | OrderKind::Jump) {
            super::trader::fear_dump(v, s, &tree.cur, rng, patch);
        } else {
            let enemy = (s.ai.enemy != 0).then_some(s.ai.enemy);
            pursue(v, s, tree, patch, rng, enemy, rates.pursuit);
        }
        super::afterburner::call_if_fleeing(v, s, tree, patch);
        fear_end(v, s, rng, tree, &queue);
        return;
    }
    // Сбор предметов: каждый день, при любом неабсолютном приказе; список подбора рейнджер пополняет только в нём.
    patch.tag = "рейн:сбор";
    let mut list = s.ai.pickups.clone();
    let got = collect_into(v, s, tree, rates.pickup_turns, Collector::Ranger, &mut list);
    patch.pickups = Some(list);
    // Нечего собирать и приказ не «абсолютный» — выбор врага и погоня.
    // Корабль после повтора суток внутри перемирия: прерванный ход идёт дальше с ним.
    let mut again = None;
    if !got && !tree.absolute {
        let mut enemy = (s.ai.enemy != 0).then_some(s.ai.enemy);
        // Рейнджер с карьерой «пират» и охраняемый игроком корабль: враг без обхода и тяг.
        let hunt = (s.ai.preference == 1 && v.armed(s) && !enemy_ok(v, s, false))
            .then(|| guarded_prey(v, s))
            .flatten();
        if let Some(g) = hunt {
            patch.tag = "рейн:охраняемый";
            enemy = Some(g);
            patch.enemy = Some(g);
            super::aim_at(v, s, g, rng, patch);
        } else if v.armed(s) && !enemy_ok(v, s, false) {
            patch.tag = "рейн:выбор";
            let found = ranger_pick(v, s, rng);
            if let Some(f) = found {
                enemy = Some(f);
                patch.enemy = Some(f);
                // Вымогательство при выборе врага: согласие — перемирие, враг прежний; за
                // груз ещё полёт к цели, за деньги приказ прежний, а следовавший за целью решает сутки заново.
                // Враг — игрок: оклик, ответ — команда суток, погоня идёт (Ч-56).
                let mut paid = false;
                // С врага с ограничением цели 6 при выборе не вымогают, и целей орудий заново нет.
                let prey = v.ship(f).filter(|t| super::extort::at_pick(t)).cloned();
                if let Some(t) = prey.as_ref().filter(|t| t.player.is_some()) {
                    super::extort::demand(v, s, t, rng, patch);
                } else if let Some(t) = prey
                    && let Some(x) =
                        super::extort::attempt(v, s, &t, rng, super::extort::next_id(v, patch))
                {
                    if x.paid {
                        paid = true;
                        enemy = Some(s.ai.enemy).filter(|&e| e != 0 && e != x.target);
                        again = super::picked_paid(v, s, x, s.ai.enemy, (rng, patch, tree));
                    } else {
                        patch.extortions.push(x);
                    }
                }
                // Есть связь, а цель не откупилась — цели орудий заново, уже с новым врагом.
                if !paid
                    && v.ship(f).is_some_and(|t| {
                        super::extort::at_pick(t) && super::extort::reachable(v, s, t)
                    })
                {
                    super::aim_at(v, s, f, rng, patch);
                }
            }
        }
        let s = again.as_ref().unwrap_or(s);
        let valid = enemy
            .and_then(|id| v.ship(id))
            .is_some_and(|e| e.star == here && !e.hyper && e.id != s.id);
        pursue(
            v,
            s,
            tree,
            patch,
            rng,
            enemy.filter(|_| valid),
            rates.pursuit,
        );
    }
    if !tree.empty() {
        return;
    }
    let s = again.as_ref().unwrap_or(s);

    // Нужды (б): мало места, ремонт, заправка — ближайшая цель; «догнать по богатству» — лучшая торговая планета. У
    // стоящего приказ не ложится, и шаги «пока приказа нет» идут дальше, до тяг свободного полёта.
    patch.tag = "рейн:нужда";
    // Несёт узлы — к центру рейнджеров, может повыситься в звании — к военной базе.
    let nodes = s
        .gear
        .equipment
        .iter()
        .skip(1)
        .any(|i| i.kind == crate::item_look::PROTOPLASM);
    for (want, kind) in [(nodes, 6), (v.w.rules.balance.rank.can_promote(s), 8)] {
        if want && let Some(g) = to_station_kind(v, s, kind) {
            tree.set(g, true);
            if !tree.empty() {
                return;
            }
        }
    }
    // Товар в трюме и места меньше желаемого: при «нужде догнать по богатству» — лучшая торговая планета (нет
    // положительной оценки — шаг ничего не даёт), иначе ближайшая цель.
    if s.ai.cargo.iter().any(|c| c.count > 0) && free_space(s) < desired_free(v, s) {
        let goal = if catching_up(v, s) {
            trade_planet(v, s, &queue)
        } else {
            nearest_target(v, s, false)
        };
        if let Some(g) = goal {
            tree.set(g, false);
            if !tree.empty() {
                return;
            }
        }
    }
    if needs(v, s)
        && let Some(g) = nearest_target(v, s, false)
    {
        tree.set(g, false);
    }
    tail(v, s, rng, patch, tree, &queue);
}

/// Хвост дерева рейнджера без страха: свободный выход, лучшая торговая планета или
/// случайная из очереди, убежище, свободный полёт — пока приказа нет.
fn tail(
    v: &View,
    s: &Ship,
    rng: &mut ShipRng,
    patch: &mut Patch,
    tree: &mut Tree,
    queue: &[Entry],
) {
    if !tree.empty() {
        return;
    }
    let here = s.star;
    // «Свободный выход»: прыжок к звезде боя, к звезде доминаторов по силам или первым скачком к не коалиционной звезде.
    patch.tag = "рейн:выход";
    if let Some(st) = free_exit(v, s, rng) {
        tree.set(Goal::Jump(st), false);
        if !tree.empty() {
            return;
        }
    }
    // (г) Лучшая торговая планета очереди; положительной оценки нет и корпус неполон — случайная планета очереди.
    // У стоящего очередь пуста.
    patch.tag = "рейн:торговля";
    if let Some(g) = trade_planet(v, s, queue) {
        tree.set(g, false);
        return;
    }
    if !v.hull_full(s) && !queue.is_empty() {
        let i = rng.int(0, queue.len() as i32 - 1) as usize;
        tree.set(queue[i].goal(here), false);
        return;
    }
    patch.tag = "рейн:убежище";
    if let Some(g) = refuge(v, s, rng, queue) {
        tree.set(g, false);
        return;
    }
    tree.set(Goal::Fly(free_flight_point(v, here, rng)), false);
}

/// Нужда ведомого для начала его «ближайшей цели»: может
/// заправиться, товар при нехватке места, перегруз вещами, любое повреждение корпуса, поломки. Порог «корпус меньше
/// 70 %» — только в п. 4 ветки без страха.
pub(crate) fn follower_need(v: &View, s: &Ship) -> bool {
    !v.tank_full(s)
        || (s.ai.cargo.iter().any(|c| c.count > 0) && free_space(s) < desired_free(v, s))
        || overloaded(v, s)
        || !v.hull_full(s)
        || v.gear_broken(s)
}

/// «Ближайшая цель» ведомого с её началом про напарника: напарник в той же звезде садится, а у
/// ведомого нужда или цель напарника — станция, — посадка туда же, абсолютно (на станцию — если можно сесть); напарник
/// прыгает в коалиционную звезду без особой стороны — прыжок туда же, не абсолютно; иначе обычная ближайшая цель.
/// Напарник в другой звезде — прыжок, абсолютно, в звезду его прыжка (если это не звезда ведомого) или в его звезду.
/// Вызывается только без приказа, так что случай «ведомый уже садится туда же» не встречается.
fn follower_nearest(v: &View, s: &Ship, p: &Ship) -> Option<(Goal, bool)> {
    let here = s.star;
    if p.star != here {
        let to = if p.order.kind == OrderKind::Jump && p.order.obj != here {
            p.order.obj
        } else {
            p.star
        };
        return (to != here).then_some((Goal::Jump(to), true));
    }
    match p.order.kind {
        OrderKind::Land if p.order.obj & OBJ_SHIP_BIT != 0 => {
            let id = p.order.obj & !OBJ_SHIP_BIT;
            return v
                .ship(id)
                .filter(|x| station_open(v, x, s))
                .map(|_| (Goal::Dock(id), true));
        }
        OrderKind::Land if follower_need(v, s) => return Some((Goal::Land(p.order.obj), true)),
        // Ещё в гипере на пути сюда: он уже числится здесь, приказ — прыжок в эту же звезду. Коалиционная — ничего не
        // ставится, и вызов кончен; иная звезда и прилёт через дыру — обычная ближайшая цель.
        OrderKind::Jump if super::relation::coalition_star(v, p.order.obj) => {
            return (p.order.obj != here).then_some((Goal::Jump(p.order.obj), false));
        }
        _ => {}
    }
    nearest_target(v, s, false).map(|g| (g, false))
}

/// Сутки ведомого без страха после ранней проверки: погоня
/// за врагом напарника или своим, снятие следования за чужим не враждебным, ближайшая цель по нуждам, повтор, заправка,
/// узлы и повышение, общий хвост (в)…(е). Торговых веток «догнать по богатству», своего выбора врага и сбора с лимитом
/// 50 при напарнике нет.
#[allow(clippy::too_many_arguments)]
fn follower_tail(
    v: &View,
    s: &Ship,
    p: &Ship,
    rng: &mut ShipRng,
    patch: &mut Patch,
    tree: &mut Tree,
    queue: &[Entry],
    repeat: impl Fn(&mut Tree) -> bool,
) {
    let rates = &v.w.rules.balance.ranger;
    let here = s.star;
    let same = p.star == here && !p.hyper;
    let in_space_here = |x: &Ship| x.star == here && !x.hyper && x.id != s.id && v.in_space(x);
    let mut foe = s.ai.enemy;
    // п. 2. Враг напарника, за которым он гонится (или который гонится за ним), — враг ведомого и погоня; иначе — свой
    // враг, если напарник враждебен и к цели своего приказа, и к нему.
    if same && !tree.absolute {
        let chase = v
            .ship(p.ai.enemy)
            .filter(|_| p.ai.enemy != 0)
            .filter(|e| {
                ((p.order.kind == OrderKind::Follow && p.order.obj == e.id)
                    || (e.order.kind == OrderKind::Follow && e.order.obj == p.id))
                    // Обе — сам ведомый и враг напарника; кто напарник, не важно.
                    && !(crate::ship_talk::female(s) && crate::ship_talk::female(e))
            })
            .map(|e| e.id);
        if let Some(e) = chase {
            patch.enemy = Some(e);
            foe = e;
            let valid = v.ship(e).is_some_and(in_space_here);
            pursue(v, s, tree, patch, rng, valid.then_some(e), rates.pursuit);
        } else if let Some(mine) = v
            .ship(s.ai.enemy)
            .filter(|e| s.ai.enemy != 0 && in_space_here(e))
            && p.order.kind == OrderKind::Follow
            && let Some(t) = v.ship(p.order.obj)
            && relation(v, p, t) < rates.min_relation
            && relation(v, p, mine) < rates.min_relation
        {
            pursue(v, s, tree, patch, rng, Some(mine.id), rates.pursuit);
        }
    }
    // п. 3. Следование не за напарником и не за враждебным кораблём снимается; враг напарника уже враг ведомого.
    if tree.kind() == OrderKind::Follow
        && tree.cur.obj != p.id
        && tree.cur.obj != foe
        && !v
            .ship(tree.cur.obj)
            .is_some_and(|x| relation(v, s, x) < rates.min_relation)
    {
        tree.clear();
    }
    // п. 4. Нужды: товар при нехватке места; перегруз или корпус меньше 70 %; неиспользуемое при нехватке места.
    if tree.empty() {
        patch.tag = "рейн:ведомый:нужда";
        let short = free_space(s) < desired_free(v, s);
        let cargo = s.ai.cargo.iter().any(|c| c.count > 0);
        let worn = v
            .hull_points(s)
            .is_some_and(|(w, hp)| f64::from(hp) < 0.7 * f64::from(w));
        if ((cargo && short) || overloaded(v, s) || worn || (unused_gear(s) && short))
            && let Some((g, abs)) = follower_nearest(v, s, p)
        {
            tree.set(g, abs);
        }
    }
    // п. 5. Повтор: приказа нет, следование за напарником или неабсолютный прыжок.
    let following = tree.kind() == OrderKind::Follow && tree.cur.obj == p.id;
    if tree.empty() || following || (tree.kind() == OrderKind::Jump && !tree.absolute) {
        patch.tag = "рейн:напарник";
        let _ = repeat(tree);
    }
    if !tree.empty() {
        return;
    }
    // п. 6. Заправка — ближайшая цель; узлы — к центру рейнджеров; повышение — к военной базе.
    patch.tag = "рейн:ведомый:заправка";
    if !v.tank_full(s)
        && let Some((g, abs)) = follower_nearest(v, s, p)
    {
        tree.set(g, abs);
        if !tree.empty() {
            return;
        }
    }
    let nodes = s
        .gear
        .equipment
        .iter()
        .skip(1)
        .any(|i| i.kind == crate::item_look::PROTOPLASM);
    for (want, kind) in [(nodes, 6), (rates_promote(v, s), 8)] {
        if want && let Some(g) = to_station_kind(v, s, kind) {
            tree.set(g, true);
            if !tree.empty() {
                return;
            }
        }
    }
    // п. 7. Общий хвост (в)…(е).
    tail(v, s, rng, patch, tree, queue);
}

/// Может повыситься в звании.
fn rates_promote(v: &View, s: &Ship) -> bool {
    v.w.rules.balance.rank.can_promote(s)
}
