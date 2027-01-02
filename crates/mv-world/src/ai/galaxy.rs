//! Приказы от галактики: итоги войны, военные операции (создание группы, роспуск),
//! гарнизоны военных, рейды клановых пиратов, вторжения доминаторов.
//!
//! Галактика не выбирает приказ самому кораблю: она меняет состав групп и гарнизонов и выдаёт «абсолютные» приказы.
//! Свои случайные числа она берёт из состояния генератора галактики (`World::ai.rng`), рейды — из генератора главной
//! пиратской планеты, группа — из своего; рецепт тяг тот же, что у корабля (`rng.rs`).
//!
//! Шаг маршрута группы у каждого корабля свой и ведётся решением корабля (`military.rs`, `stay.rs`).

use super::military::patrol_day_with;
use super::rng::ShipRng;
use super::view::*;
use crate::aidata::{Group, RoutePoint};
use crate::model::*;
use crate::path::{dir, polar};
use std::collections::BTreeMap;

/// Группа живёт до дня создания + 150 включительно, потом распускается.
pub const GROUP_LIFETIME: u32 = 150;
/// Не больше двух групп одновременно.
pub const MAX_GROUPS: usize = 2;
/// Операции по интервалу начинаются с этого хода.
pub const OPERATIONS_FROM_DAY: u32 = 300;
/// Меньше стольких военных группа не создаётся (вне аварийного режима).
pub const MIN_GROUP_SIZE: usize = 5;
/// Группа набирается, пока в ней меньше стольких кораблей.
pub const MAX_GROUP_SHIPS: usize = 30;
/// Условие войны: итоги войны коалиции (третье число) ниже этого порога.
pub const WAR_LIMIT: i32 = -5;
/// Вид новости о сборе освободительной группы.
pub const LIBERATION_NEWS: u8 = 26;
/// Дальше стольких единиц карты галактики до звезды сбора операция проваливается.
pub const GATHER_MAX_DISTANCE: i64 = 28;

#[derive(Clone, Debug, Default)]
pub struct GalaxyLog {
    pub groups_created: usize,
    pub group_ships: usize,
    pub groups_dissolved: usize,
    pub garrisoned: usize,
    pub released: usize,
    /// Отправленные пачки: рейды пиратов и вторжения доминаторов.
    pub raids: Vec<Sent>,
    /// Походы баз `CB` из рейдов: база и звезда цели.
    pub cb_trips: Vec<(ShipId, StarId)>,
    pub invasions: Vec<Sent>,
    /// Налёты на базу: звезда цели, база, номера родившихся.
    pub base_raids: Vec<(StarId, ShipId, Vec<ShipId>)>,
    /// Переезды боссов и Бертора, отходы Блазера.
    pub boss_moves: usize,
    /// Тяга дыры начала суток и звёзды новой дыры, если она выпала (вторая — `None`: запись
    /// выброшена).
    pub hole_roll: Option<i32>,
    pub hole_stars: Option<(StarId, Option<StarId>)>,
}

/// Пачка кораблей, отправленная галактикой прыжком «абсолютно».
#[derive(Clone, Copy, Debug)]
pub struct Sent {
    pub from: StarId,
    pub to: StarId,
    pub ships: usize,
    pub action: u8,
}

impl GalaxyLog {
    pub fn clear(&mut self) {
        *self = GalaxyLog::default();
    }
}

fn is_garrison_candidate(s: &Ship) -> bool {
    s.look.label == LABEL_MILITARY
}

/// Список «своих военных» планет при загрузке: сначала гарнизон планеты в его порядке,
/// затем обход списков кораблей звёзд (звёзды по порядку сейва, корабли по порядку списка) — каждый военный в конец
/// списка своей родной планеты. Военные в гипере — наравне с прочими.
pub fn rebuild_military_order(w: &mut World) {
    let mut order: BTreeMap<PlanetId, Vec<ShipId>> = BTreeMap::new();
    for (pid, list) in &w.garrison {
        order
            .entry(*pid)
            .or_default()
            .extend(list.iter().map(|s| s.id));
    }
    let mut by_star: BTreeMap<StarId, Vec<(u32, ShipId, PlanetId)>> = BTreeMap::new();
    for s in w.ships.values() {
        if is_garrison_candidate(s) && s.ai.home != 0 {
            by_star
                .entry(s.star)
                .or_default()
                .push((s.list_pos, s.id, s.ai.home));
        }
    }
    let stars: Vec<StarId> = if w.ai.star_order.is_empty() {
        w.stars.keys().copied().collect()
    } else {
        w.ai.star_order.clone()
    };
    for z in stars {
        let Some(mut v) = by_star.remove(&z) else {
            continue;
        };
        v.sort_unstable();
        for (_, id, home) in v {
            let list = order.entry(home).or_default();
            if !list.contains(&id) {
                list.push(id);
            }
        }
    }
    w.military_order = order;
}

/// Уборка списков своих военных в начале суток: погибшие и сменившие родную планету уходят, новые — в конец.
fn tidy_military_order(w: &mut World) {
    let mut gone = std::mem::take(&mut w.disowned);
    gone.retain(|id, home| w.ships.get(id).is_some_and(|s| s.ai.home == *home));
    w.disowned = gone;
    w.military_order = carry_military_order(&w.military_order, w);
}

pub fn carry_military_order(
    prev: &BTreeMap<PlanetId, Vec<ShipId>>,
    w: &World,
) -> BTreeMap<PlanetId, Vec<ShipId>> {
    let mut home: BTreeMap<ShipId, PlanetId> = BTreeMap::new();
    for s in w
        .ships
        .values()
        .chain(w.garrison.values().flat_map(|l| l.iter()))
    {
        // Выпавшие из списка планеты, ушедшей к пиратам, в него не возвращаются.
        if is_garrison_candidate(s) && s.ai.home != 0 && w.disowned.get(&s.id) != Some(&s.ai.home) {
            home.insert(s.id, s.ai.home);
        }
    }
    let mut out: BTreeMap<PlanetId, Vec<ShipId>> = BTreeMap::new();
    for (pid, list) in prev {
        let kept: Vec<ShipId> = list
            .iter()
            .copied()
            .filter(|id| home.get(id) == Some(pid))
            .collect();
        if !kept.is_empty() {
            out.insert(*pid, kept);
        }
    }
    let mut add = |id: ShipId, pid: PlanetId| {
        let list = out.entry(pid).or_default();
        if !list.contains(&id) {
            list.push(id);
        }
    };
    for (pid, list) in &w.military_order {
        for &id in list {
            if home.get(&id) == Some(pid) {
                add(id, *pid);
            }
        }
    }
    for (&id, &pid) in &home {
        add(id, pid);
    }
    out
}

/// В мирный день не участвуют военные, привязанные к скрипту при любом состоянии, и в группе освобождения; замок
/// приказов здесь не смотрится.
pub(super) fn free_guard(w: &World, s: &Ship, pid: PlanetId) -> bool {
    is_garrison_candidate(s)
        && s.planet == Some(pid)
        && !w.script_bound(s)
        && !w.ai.groups.iter().any(|g| g.ships.contains(&s.id))
}

pub(super) fn patrol_here(w: &World, s: &Ship, p: &Planet, day: u32) -> bool {
    (s.ai.home == p.id || w.planets.get(&s.ai.home).is_some_and(|h| h.star == p.star))
        && patrol_day_with(&w.rules.balance.military, s.id, day)
}

/// Созвездие звезды.
fn constellation_of(w: &World, star: StarId) -> u32 {
    w.stars.get(&star).map_or(0, |s| s.ai.constellation)
}

pub fn release_to_patrol(w: &mut World, planet: PlanetId, id: ShipId) -> bool {
    if !release_from_garrison(w, planet, id) {
        return false;
    }
    w.give_order(
        id,
        Order {
            kind: OrderKind::TakeOff,
            ..Order::default()
        },
    );
    true
}

/// Выход в патруль после двух покупок, отдельно от взлёта по тревоге.
/// У флагмана меняется родная планета, но не место, откуда он взлетает.
pub(super) fn launch_patrol(w: &mut World, p: &Planet, id: ShipId) {
    if release_to_patrol(w, p.id, id) {
        super::flag_home::rebind(w, p, id);
    }
}

/// Вынуть воина из резерва. В список своих военных он по-прежнему входит.
pub(crate) fn take_from_garrison(w: &mut World, planet: PlanetId, id: ShipId) -> Option<Ship> {
    let list = w.garrison.get_mut(&planet)?;
    let pos = list.iter().position(|s| s.id == id)?;
    let s = list.remove(pos);
    // Места оставшихся — подряд с нуля.
    for (i, g) in list.iter_mut().enumerate() {
        g.list_pos = i as u32;
    }
    if list.is_empty() {
        w.garrison.remove(&planet);
    }
    Some(s)
}

/// Внести воина гарнизона в конец списка кораблей звезды — и только: приказ, «последняя планета» и место среди «своих
/// военных» прежние, стоит он на той же планете.
pub(crate) fn enlist_from_garrison(w: &mut World, planet: PlanetId, id: ShipId) -> bool {
    let Some(mut s) = take_from_garrison(w, planet, id) else {
        return false;
    };
    s.planet = Some(planet);
    s.docked = None;
    // В партиях, начатых раньше, у воина гарнизона из сейва скорость не посчитана.
    if s.speed <= 0.0 && !s.gear.is_empty() {
        s.speed = w.formula_speed(&s);
    }
    s.list_pos = w.next_list_pos;
    w.next_list_pos += 1;
    w.ships.insert(id, s);
    let day = w.day;
    w.released_today.retain(|_, d| *d == day);
    w.released_today.insert(id, day);
    true
}

/// То же с приказом «взлёт».
pub fn release_from_garrison(w: &mut World, planet: PlanetId, id: ShipId) -> bool {
    if !enlist_from_garrison(w, planet, id) {
        return false;
    }
    let s = w.ships.get_mut(&id).expect("воин только что внесён");
    // Состояние приказа — прежнее: у воина гарнизона — 1.
    s.order = Order {
        kind: OrderKind::TakeOff,
        state: s.order.state,
        ..Order::default()
    };
    // «Последняя планета посадки» — уже при выходе из гарнизона, до самого взлёта: в сейвах обеих партий 41 из 41 и
    // 43 из 43 вышедших (`regress_menu_A` 316: военный 984 — 262 при приказе «взлёт»).
    s.ai.last_planet = planet;
    s.ai.group_step = 0;
    s.ai.absolute = false;
    true
}

/// Убрать корабль с родной планеты в гарнизон: корпус цел независимо от повреждений, враг, перемирие и напарник
/// сброшены.
fn garrison_ship(w: &mut World, id: ShipId) -> bool {
    let Some(mut s) = w.ships.remove(&id) else {
        return false;
    };
    let Some(planet) = s.planet else {
        w.ships.insert(id, s);
        return false;
    };
    // Показатели при уходе не пересчитываются: запомненная сила — с прежним корпусом.
    if s.ai.measures.is_none() {
        s.ai.measures = Some(w.measure_ship(&s));
    }
    if let Some(h) = s
        .gear
        .equipment
        .iter_mut()
        .find(|i| i.kind == crate::speed::HULL)
    {
        h.hp = h.size;
    }
    s.ai.enemy = 0;
    s.ai.clear_truces();
    s.ai.partner = 0;
    s.ai.partner_days = 0;
    s.ai.group_step = 0;
    s.ai.absolute = false;
    s.order.clear();
    let day = w.day;
    w.garrisoned_today.retain(|_, d| *d == day);
    w.garrisoned_today.insert(id, day);
    // Место в гарнизоне — по списку «своих военных» планеты: вошедший встаёт перед первым, кто в
    // списке позже него. Нет в списке — в конец списка и гарнизона.
    let order = w.military_order.entry(planet).or_default();
    if !order.contains(&id) {
        order.push(id);
    }
    let rank: BTreeMap<ShipId, usize> = order.iter().enumerate().map(|(i, &x)| (x, i)).collect();
    let me = rank[&id];
    let list = w.garrison.entry(planet).or_default();
    let at = list
        .iter()
        .position(|g| rank.get(&g.id).is_some_and(|&r| r > me))
        .unwrap_or(list.len());
    list.insert(at, s);
    for (i, g) in list.iter_mut().enumerate() {
        g.list_pos = i as u32;
    }
    true
}

/// Тревога планеты: в космосе звезды есть корабль, к которому планета относится враждебно — любой доминатор; любой корабль в положении 7 или 8; рейнджер с отношением планеты ниже
/// 10; станция, чьё положение не годится стороне звезды (в звезде коалиции — не 2…6: пришедшая база `CB`);
/// дрон-транклюкатор, к чьему хозяину планета враждебна. В звезде особой фракции —
/// любой корабль не её фракции.
pub(crate) fn alarm(w: &World, star: StarId, planet: &Planet) -> bool {
    let st = w.stars.get(&star);
    if let Some(st) = st.filter(|st| st.ai.faction) {
        return w.ships.in_star(star).any(|s| {
            crate::targets::in_space(s)
                && (w.is_player_ship(s)
                    || w.script_state_text(s.id) != Some(st.ai.faction_name.as_str()))
        });
    }
    let side = st.map(|s| s.ai.control[0]);
    // Рейнджер (и игрок) — запись отношений планеты по его месту в списке рейнджеров.
    let disliked = |id: ShipId| {
        w.ai.ranger_ids
            .iter()
            .position(|r| *r == id)
            .and_then(|i| planet.ai.relations.get(i))
            .is_some_and(|r| *r < w.rules.balance.galaxy.alarm)
    };
    w.ships.in_star(star).any(|s| {
        !s.hyper
            && s.planet.is_none()
            && s.docked.is_none()
            && match s.ship_type {
                0 => true,
                6..=13 => {
                    side.is_some_and(|c| !super::ranger::standing_in_side_mask(s.ai.standing, c))
                }
                _ if matches!(s.ai.standing, 7 | 8) => true,
                1 => disliked(s.id),
                // Хозяин — по тому же правилу: положение смотрится, только пока он в этой звезде.
                5 => {
                    s.ai.drone
                        .as_ref()
                        .and_then(|d| w.ships.get(&d.master))
                        .is_some_and(|m| match m.ship_type {
                            0 => true,
                            _ if m.star == star && matches!(m.ai.standing, 7 | 8) => true,
                            1 => disliked(m.id),
                            _ => false,
                        })
                }
                _ => false,
            }
    })
}

/// Конец суток звезды `star` (номер дня — `day`): дела её планет — гарнизоны военных. Налёты — в сутках главной планеты.
pub fn end_of_star(w: &mut World, star: StarId, day: u32, log: &mut GalaxyLog) {
    // В звезде со своей фракцией сутки планет кончаются раньше: гарнизон не взлетает и не собирается.
    if w.stars.get(&star).is_some_and(|st| st.ai.faction) {
        return;
    }
    let planets: Vec<PlanetId> = w
        .stars
        .get(&star)
        .map(|s| s.planets.clone())
        .unwrap_or_default();
    for pid in planets {
        let Some(p) = w.planets.get(&pid) else {
            continue;
        };
        if !coalition(p.owner) {
            continue;
        }
        let alarmed = alarm(w, star, p);
        let mut here = Vec::new();
        if alarmed && let Some(list) = w.garrison.get(&pid) {
            here.extend(list.iter().map(|s| (s.list_pos, s.id)));
        }
        let reserved = here.len();
        here.extend(
            w.ships
                .in_star(star)
                .filter(|s| {
                    s.planet == Some(pid)
                        && s.ai.home == pid
                        // Выпавший из списка планеты, уходившей к пиратам, в обход не попадает.
                        && w.disowned.get(&s.id) != Some(&pid)
                        && !s.human
                        && s.player.is_none()
                        && !s.hyper
                        && s.docked.is_none()
                        && if alarmed {
                            is_garrison_candidate(s)
                        } else {
                            // При отбое ожидающий приказ сохраняется, не уводим в гарнизон.
                            s.order.kind != OrderKind::TakeOff && free_guard(w, s, pid)
                        }
                })
                .map(|s| (s.list_pos, s.id)),
        );
        // Новые военные, ещё не занесённые в список, идут в конце.
        here[reserved..].sort_unstable();
        if let Some(list) = w.military_order.get(&pid) {
            here.sort_by_key(|&(_, id)| list.iter().position(|&n| n == id).unwrap_or(usize::MAX));
        }
        if alarmed {
            for (_, id) in &here {
                let out = !w.ships.contains_key(id);
                if out {
                    if !release_from_garrison(w, pid, *id) {
                        continue;
                    }
                    log.released += 1;
                }
                let (hp, busy) = super::stay::alarm_repair(&View::new(w), &w.ships[id]);
                let s = w.ships.get_mut(id).expect("военный из списка звезды");
                let hull = (s.gear.equipment.iter_mut()).find(|i| i.kind == crate::speed::HULL);
                let hulled = hull.is_some();
                if let (Some(h), Some(hp)) = (hull, hp) {
                    h.hp = hp;
                }
                let state = s.order.state;
                if busy {
                    if out {
                        s.order = Order {
                            state,
                            ..Order::default()
                        };
                    }
                    continue;
                }
                // Замок приказов скрипта «взлёт» не пускает.
                if out || s.ai.script_absolute == 0 && hulled {
                    s.ai.absolute = false;
                    s.order = Order {
                        kind: OrderKind::TakeOff,
                        state,
                        ..Order::default()
                    };
                    w.give_order(
                        *id,
                        Order {
                            kind: OrderKind::TakeOff,
                            ..Order::default()
                        },
                    );
                }
            }
        } else {
            for (_, id) in here.iter().rev() {
                if garrison_ship(w, *id) {
                    log.garrisoned += 1;
                }
            }
        }
        // При тревоге взлёт сразу. В мирный день только считаем назначенные патрули для журнала.
        // Сам выход — после двух покупок в конце суток планеты.
        if !alarmed {
            let p = &w.planets[&pid];
            log.released += w
                .garrison
                .get(&pid)
                .into_iter()
                .flatten()
                .filter(|s| free_guard(w, s, pid) && patrol_here(w, s, p, day))
                .count();
        }
    }
}

/// Эффективный уровень сложности `Э`: сумма восьми уровней, при своих
/// правилах партии — их байт 1.
pub fn effective_level(w: &World) -> i32 {
    w.effective_level()
}

/// Интервал операций по эффективному уровню: ≤ 0 — 25; 0…8 — 25…30; 8…16 — 30…50; 16…24 — 50…80; дальше — продолжение
/// отрезка 16…24.
pub fn operation_interval(w: &World) -> i32 {
    let x = f64::from(effective_level(w));
    let cfg = &w.rules.balance.ai;
    let y = if x <= 0.0 {
        cfg.interval0
    } else if x <= 8.0 {
        cfg.interval0 + (x / 8.0) * (cfg.interval8 - cfg.interval0)
    } else if x <= 16.0 {
        cfg.interval8 + (x - 8.0) / 8.0 * (cfg.interval16 - cfg.interval8)
    } else {
        cfg.interval16 + (x - 16.0) / 8.0 * (cfg.interval24 - cfg.interval16)
    };
    // Свои правила партии: интервал делится на `0,5 + b/16` агрессии коалиции (байт 5).
    // Округление одно, после деления.
    let y = match w.rule(5) {
        Some(_) => y / w.rule_mult(5),
        None => y,
    };
    y.round_ties_even() as i32
}

/// Пора ли пробовать создать группу: групп меньше двух и выполнено любое из условий — день по
/// интервалу, война, нехватка коалиционных звёзд, единственная коалиционная звезда.
pub fn operation_due(w: &World, v: &View) -> bool {
    if w.ai.groups.len() >= w.rules.balance.ai.max_groups {
        return false;
    }
    let interval = operation_interval(w).max(1);
    let by_interval = w.day >= w.rules.balance.ai.operations_from_day
        && (w.day as i32).wrapping_add(w.ai.seed) % interval == 0;
    let by_war = w.ai.war[2] < w.rules.balance.ai.war_limit;
    let by_shortage = v.coalition_stars < w.rules.balance.ai.shortage && w.ai.groups.is_empty();
    by_interval || by_war || by_shortage || v.coalition_stars == 1
}

/// Фактор уровня пиратов в итогах войны: 10 на уровне 0, 5 на уровне 1 и выше.
fn war_factor(w: &World) -> f64 {
    let r = &w.rules.balance.ai;
    let table = [r.weight_low, r.weight_normal, r.weight_hard, r.weight_max];
    crate::levels::geometric(w.ai.difficulty[0], table)
}

/// Поправка итогов войны в начале суток: по отношению числа коалиционных звёзд к пиратским
/// 0…3 тяги `I[1, 1000]` с порогами 3, 10, 30 ‰; сработала — пираты +1, коалиция −1.
pub fn war_update(w: &mut World, rng: &mut ShipRng) {
    let v = View::light(w);
    let ratio = v.coalition_stars as f64 / ((v.pirate_stars as f64) - 1.0).max(1.0) / war_factor(w);
    drop(v);
    let hit = (ratio < w.rules.balance.ai.war_ratio1
        && !w.coalition_beaten()
        && rng.int(1, 1000) <= w.rules.balance.ai.war_chance1)
        || (ratio < w.rules.balance.ai.war_ratio2
            && rng.int(1, 1000) <= w.rules.balance.ai.war_chance2)
        || (ratio < w.rules.balance.ai.war_ratio3
            && rng.int(1, 1000) <= w.rules.balance.ai.war_chance3);
    if hit {
        w.ai.war[1] += 1;
        w.ai.war[2] -= 1;
    }
}

/// Сумма округлённых расстояний от `star` до всех коалиционных звёзд без особой фракции.
fn distance_weight(v: &View, star: StarId) -> i64 {
    v.star_ids
        .iter()
        .filter(|&&c| {
            let st = &v.w.stars[&c];
            st.ai.control[0] == SIDE_COALITION && !st.ai.faction
        })
        .map(|&c| if c == star { 0 } else { v.dist_round(star, c) })
        .sum()
}

/// Звезда уже нацелена другой операцией (любая звезда маршрута любой группы).
fn targeted(w: &World, star: StarId) -> bool {
    w.ai.groups
        .iter()
        .any(|g| g.route.iter().any(|p| p.kind == 3 && p.obj == star))
}

/// Созвездие без доминаторов и клановых пиратов.
pub(super) fn quiet_constellation(w: &World, c: &crate::aidata::Constellation) -> bool {
    !c.stars.iter().any(|id| {
        w.stars
            .get(id)
            .is_some_and(|st| st.ai.quest_counts.dominators > 0)
    }) && !w.ships.values().any(|s| {
        c.stars.contains(&s.star)
            && s.ship_type == 3
            && s.owner == OWNER_PIRATES
            && s.look.pirate_kind != 0
    })
}

/// Доля звёзд коалиции без своей фракции среди всех звёзд — целый процент, `Round` к чётному: пороги операции сравниваются уже с ним.
pub(crate) fn coalition_percent(w: &World) -> f64 {
    let v = View::light(w);
    (v.coalition_stars as f64 / v.star_ids.len().max(1) as f64 * 100.0).round_ties_even()
}

/// Запомненная сила корабля: отряды операций, рейдов и вторжений считаются по
/// ней — у вернувшегося в гарнизон она остаётся с раненым корпусом до ближайшего пересчёта.
fn known_strength(w: &World, s: &Ship) -> f64 {
    f64::from(w.ship_measures(s).strength)
}

fn group_target_taken(w: &World, star: StarId) -> bool {
    targeted(w, star)
        || w.ships
            .values()
            .any(|s| s.ai.station_fly_to.0 == star && w.station_kind(s.id) == "WB")
}

/// Военный, которого можно взять в группу освобождения: не привязан к скрипту. Замок приказов мешает только на
/// этапе 2, из космоса.
fn recruitable(w: &World, s: &Ship) -> bool {
    is_garrison_candidate(s) && !w.script_bound(s)
}

fn emergency_power(w: &World, power: f64) -> f64 {
    power
        + 2.0
            * w.players
                .values()
                .filter_map(|p| w.ships.get(&p.ship))
                .map(|s| known_strength(w, s))
                .sum::<f64>()
}

/// Создать военную операцию: созвездие, цель, звезда сбора, состав, маршрут из четырёх точек.
/// Возвращает, создана ли группа.
fn create_group(w: &mut World, rng: &mut ShipRng, log: &mut GalaxyLog) -> bool {
    let share = coalition_percent(w);
    // 0. Выход без группы — две независимые проверки. Доля больше 90 % — тяга `U` всегда, при любом `К`;
    //    `К > 5` — вторая тяга, при любой доле.
    let war = w.ai.war[2];
    let cfg = &w.rules.balance.ai;
    if share > cfg.control_share * 100.0 && rng.unit() < cfg.cancel_chance && war > cfg.cancel_first
    {
        return false;
    }
    if war > cfg.cancel_second && rng.unit() < cfg.cancel_extra {
        return false;
    }
    // 1. Созвездие: случайное, дальше по кругу первое без доминаторов и клановых пиратов.
    let cons = w.ai.constellations.clone();
    if cons.is_empty() {
        return false;
    }
    let start = rng.int(0, cons.len() as i32 - 1) as usize;
    let mut pick = start;
    for k in 1..=cons.len() {
        let i = (start + k) % cons.len();
        pick = i;
        if quiet_constellation(w, &cons[i]) {
            break;
        }
    }
    let constellation = cons[pick].clone();
    // 2. Цель: звезда не коалиции, без боя и не в созвездии 20; вес — сумма расстояний до коалиционных звёзд,
    //    случайно растянутая в [1; 2].
    let v = View::new(w);
    let mut target: Option<StarId> = None;
    for _try in 0..w.rules.balance.galaxy.attempts {
        let mut best: Option<(i64, StarId)> = None;
        let weights = crate::parallel::ordered(&v.star_ids, 10, |&sid| {
            let st = &w.stars[&sid];
            if st.ai.control[0] == SIDE_COALITION
                || st.ai.battle
                || st.ai.constellation == FORBIDDEN_CONSTELLATION
            {
                return None;
            }
            Some((sid, distance_weight(&v, sid) as f64))
        });
        for (sid, wt) in weights.into_iter().flatten() {
            let score = rng
                .real(wt, w.rules.balance.galaxy.weight * wt)
                .round_ties_even() as i64;
            if best.is_none_or(|(b, _)| score < b) {
                best = Some((score, sid));
            }
        }
        let Some((_, t)) = best else {
            return false;
        };
        if !group_target_taken(w, t) {
            target = Some(t);
            break;
        }
    }
    let Some(target) = target else {
        return false;
    };
    // 3. Звезда сбора: ближайшая к цели (по округлённому расстоянию) коалиционная звезда без боя и без особой фракции;
    // с порогом 28 сравнивается точное расстояние, следующие звёзды не пробуются.
    let gather = v
        .stars_by_dist(target)
        .into_iter()
        .filter(|&s| s != target)
        .find(|s| {
            let st = &w.stars[s];
            st.ai.control[0] == SIDE_COALITION && !st.ai.battle && !st.ai.faction
        });
    let Some(gather) = gather else {
        return false;
    };
    let far = w.rules.balance.ai.gather_max_distance as f64;
    if w.star_dist(target, gather).is_none_or(|d| d > far) {
        return false;
    }
    // 4. Сила врага: корабли цели в космосе со стойкой стороны звезды — свои числа, не маска: у пиратов 7 и 8
    // (база `PB` с положением 6 не считается), у звезды со своей фракцией 9.
    let goal = &w.stars[&target].ai;
    let foe: &[u8] = match goal.control[0] {
        _ if goal.faction => &[9],
        SIDE_DOMINATORS => &[0],
        SIDE_PIRATES => &[7, 8],
        _ => &[],
    };
    let mut enemy_power: f64 = v
        .ships_in(target)
        .iter()
        .filter_map(|id| v.ship(*id))
        .filter(|s| v.in_space(s) && foe.contains(&s.ai.standing))
        .map(|s| known_strength(w, s))
        .sum();
    // 5. Набор: звезды созвездия по кругу со следующей за случайной.
    let emergency = share <= w.rules.balance.galaxy.emergency * 100.0;
    let cstars = &constellation.stars;
    let mut from_garrison: Vec<(PlanetId, ShipId)> = Vec::new();
    let mut from_space: Vec<ShipId> = Vec::new();
    let mut power = 0.0;
    let mut flag_seen = false;
    // Тяги `I[0,1]` генераторов обойдённых планет: записываются в мир после обхода.
    let mut planet_draws: Vec<(PlanetId, u32)> = Vec::new();
    if !cstars.is_empty() {
        let first = rng.int(0, cstars.len() as i32 - 1) as usize;
        let order: Vec<StarId> = (1..=cstars.len())
            .map(|k| cstars[(first + k) % cstars.len()])
            .collect();
        let ok_star = |sid: StarId| {
            w.stars.get(&sid).is_some_and(|st| {
                st.ai.control[0] == SIDE_COALITION
                    && !st.ai.battle
                    && !st.ai.faction
                    && (emergency || !targeted(w, sid))
            })
        };
        let done = |n: usize, p: f64, e: f64| {
            n >= w.rules.balance.ai.min_group_size
                && (p >= e || n >= w.rules.balance.ai.max_group_ships)
        };
        // Этап 1: гарнизоны.
        'stage1: for &sid in &order {
            if !ok_star(sid) {
                continue;
            }
            for &pid in &w.stars[&sid].planets {
                let Some(pl) = w.planets.get(&pid) else {
                    continue;
                };
                if !coalition(pl.owner) {
                    continue;
                }
                // Начальный индекс `I[0, 1]` генератора каждой планеты владельца 0–4, в том числе без гарнизона — в списке своих военных планеты, где бы они
                // ни были: пропущенный первый часто не на планете, и тогда берётся весь гарнизон (`regress_menu_A` 318:
                // пропущен 289 в космосе, взяты 754 и 1179).
                let mut pr = ShipRng(pl.ai.rng);
                let skip = pr.int(0, 1) as usize;
                planet_draws.push((pid, pr.0));
                let (Some(own), Some(list)) = (w.military_order.get(&pid), w.garrison.get(&pid))
                else {
                    continue;
                };
                let here = |id: &ShipId| list.iter().find(|s| s.id == *id);
                for s in own.iter().skip(skip).filter_map(here) {
                    if !recruitable(w, s) {
                        continue;
                    }
                    from_garrison.push((pid, s.id));
                    power += known_strength(w, s)
                        * if s.ai.sub_kind == 1 {
                            w.rules.balance.galaxy.flagship
                        } else {
                            1.0
                        };
                    if s.ai.sub_kind == 1 && !flag_seen {
                        flag_seen = true;
                        enemy_power *= w.rules.balance.galaxy.foe;
                    }
                    if done(from_garrison.len() + from_space.len(), power, enemy_power) {
                        break 'stage1;
                    }
                }
            }
        }
        // Этап 2: свободные военные звёзд созвездия — все подходящие. Условие проверяется один раз, перед этапом: сила группы не больше силы врага и кораблей меньше 30.
        if power <= enemy_power && from_garrison.len() < w.rules.balance.ai.max_group_ships {
            for &sid in &order {
                if !ok_star(sid) {
                    continue;
                }
                for &id in v.ships_in(sid) {
                    let Some(s) = v.ship(id) else { continue };
                    let free = recruitable(w, s)
                        && s.ai.script_absolute == 0
                        && s.ai.home != 0
                        && w.planets.get(&s.ai.home).is_some_and(|p| p.star == sid)
                        && !s.human
                        && s.player.is_none()
                        && v.in_space(s)
                        && matches!(s.order.kind, OrderKind::None | OrderKind::Fly)
                        && !w.ai.groups.iter().any(|g| g.ships.contains(&id));
                    if !free {
                        continue;
                    }
                    from_space.push(id);
                    let flagship = s.ai.sub_kind == 1;
                    power += known_strength(w, s)
                        * if flagship {
                            w.rules.balance.galaxy.flagship
                        } else {
                            1.0
                        };
                    if flagship && !flag_seen {
                        flag_seen = true;
                        enemy_power *= w.rules.balance.galaxy.foe;
                    }
                }
            }
        }
    }
    drop(v);
    for (pid, state) in planet_draws {
        if let Some(p) = w.planets.get_mut(&pid) {
            p.ai.rng = state;
        }
    }
    let n = from_garrison.len() + from_space.len();
    let enough = if emergency {
        n >= 1
            && (emergency_power(w, power) * w.rules.balance.galaxy.power
                >= enemy_power
                    * f64::from(rng.int(
                        w.rules.balance.galaxy.roll_min,
                        w.rules.balance.galaxy.roll_max,
                    ))
                || rng.int(0, w.rules.balance.ai.emergency_roll) == 0)
    } else {
        n >= w.rules.balance.ai.min_group_size
    };
    if !enough {
        for (p, id) in from_garrison {
            enlist_from_garrison(w, p, id);
        }
        return false;
    }
    // 6. Маршрут: сбор, посадка на первую обитаемую планету, граничная точка 0,4·D, прыжок на цель.
    let landing = w
        .stars
        .get(&gather)
        .into_iter()
        .flat_map(|s| s.planets.iter())
        .filter_map(|p| w.planets.get(p))
        .find(|p| p.owner != 6)
        .map(|p| p.id);
    let Some(landing) = landing else {
        return false;
    };
    let (gs, ts) = (&w.stars[&gather], &w.stars[&target]);
    let b = dir((gs.x, gs.y), (ts.x, ts.y));
    let edge = polar(b, w.rules.balance.galaxy.edge * w.map_diameter(gs));
    let seed_src = (w.ai.seed as u32).wrapping_mul(w.day);
    let seed = (seed_src % (2_147_483_647 - 100_000 + 1)) + 100_000;
    let mut grng = ShipRng(seed);
    let wait_day =
        w.day as i32 + grng.int(w.rules.balance.ai.gather_min, w.rules.balance.ai.gather_max);
    let route = vec![
        RoutePoint {
            kind: 3,
            obj: gather,
            ..RoutePoint::default()
        },
        RoutePoint {
            kind: 2,
            obj: landing,
            ..RoutePoint::default()
        },
        RoutePoint {
            kind: 1,
            obj: 0,
            x: edge.0.trunc(),
            y: edge.1.trunc(),
            wait_mode: 3,
            wait_day,
        },
        RoutePoint {
            kind: 3,
            obj: target,
            ..RoutePoint::default()
        },
    ];
    let mut ships: Vec<ShipId> = Vec::new();
    for (p, id) in from_garrison {
        if release_from_garrison(w, p, id) {
            ships.push(id);
        }
    }
    for id in from_space {
        if let Some(s) = w.ships.get_mut(&id) {
            s.ai.group_step = 0;
            ships.push(id);
        }
    }
    log.groups_created += 1;
    log.group_ships += ships.len();
    w.ai.groups.push(Group {
        day: w.day,
        seed,
        rng: grng.0,
        ships,
        route,
    });
    // Новость о сборе освободительной группы: звезда сбора, цель, дата удара; ключ по цели —
    // своей фракции `…Create<фракция>`, пиратская `…CreatePirates`, иначе `…Create`; офсет — ГПСЧ группы после тяги дня
    // удара × `(N mod 71)`.
    let g = w.ai.groups.last().cloned().unwrap_or_default();
    let gather = g.route.first().map_or(0, |p| p.obj);
    let target = g.route.last().map_or(0, |p| p.obj);
    let when = g
        .route
        .get(2)
        .map_or(i64::from(w.day), |p| i64::from(p.wait_day));
    let key = match w.stars.get(&target) {
        Some(s) if s.ai.faction => format!(
            "GalaxyNews.Group.WarriorLiberator.Create{}",
            s.ai.faction_name
        ),
        Some(s) if s.ai.control[0] == crate::ai::view::SIDE_PIRATES => {
            "GalaxyNews.Group.WarriorLiberator.CreatePirates".to_string()
        }
        _ => "GalaxyNews.Group.WarriorLiberator.Create".to_string(),
    };
    let subs = [
        ("StarNormal", w.star_name(gather)),
        ("SectorNormal", w.sector_name(gather)),
        ("StarEnemy", w.star_name(target)),
        ("SectorEnemy", w.sector_name(target)),
        ("Date", w.date_text(when)),
    ];
    let off = (g.rng as i32).wrapping_mul((w.day % 71) as i32);
    w.galaxy_news(LIBERATION_NEWS, &key, off, &subs, false);
    true
}

/// Военная операция по заказу игрока на военной базе: та же попытка создать группу, что ежедневная,
/// с тягами генератора галактики; создана ли группа (она — последняя в `ai.groups`).
pub(crate) fn order_operation(w: &mut World) -> bool {
    let mut rng = ShipRng(w.ai.rng);
    let mut log = GalaxyLog::default();
    let ok = create_group(w, &mut rng, &mut log);
    w.ai.rng = rng.0;
    ok
}

/// Состав и срок групп: убитые уходят из списка; пустая группа удаляется, а группа старше 150 суток распускается.
pub fn maintain_groups(w: &mut World, log: &mut GalaxyLog) {
    let day = w.day;
    let mut dissolved: Vec<ShipId> = Vec::new();
    let mut groups = std::mem::take(&mut w.ai.groups);
    for g in &mut groups {
        g.ships.retain(|id| w.ships.contains_key(id));
    }
    groups.retain(|g| {
        let old = day > g.day + w.rules.balance.ai.group_lifetime;
        if old {
            dissolved.extend(g.ships.iter().copied());
        }
        let keep = !old && !g.ships.is_empty();
        if !keep {
            log.groups_dissolved += 1;
        }
        keep
    });
    w.ai.groups = groups;
    for id in dissolved {
        if let Some(s) = w.ships.get_mut(&id) {
            s.ai.group_step = 0;
        }
    }
}

/// Наибольшая тяга материала исследований по уровню сложности «сканирование»: 2 / 4 / 5 / 6,
/// выше 3 — линейно, целое.
fn research_max(w: &World, level: u8) -> i32 {
    w.rules.balance.difficulty.materials(level)
}

/// Ключи программ против серий 0…2 (`Programms.<имя>`): новость готовности исследования.
pub const SERIES_PROGRAMS: [&str; 3] = ["LogicalNegation", "Dematerial", "Energotron"];

/// Скорость исследования серии `series`: эффективность `э = ⌊remap(материал; 0, 300 → 20, 100)⌋`
/// (проценты) и прирост прогресса в сутки `р = remap(э; 0, 100 → 0,00001, Рмакс) · кс` в `f32`; `Рмакс` по сложности
/// «сканирование» — 0,05 / 0,04 / 0,03 / 0,02, выше — ×2/3 за уровень; `кс` — Блазер 1,0, Келлер 1,2, Террон 0,8.
pub fn research_rate(material: u32, level: u8, series: usize) -> (i32, f32) {
    research_rate_with(&Default::default(), material, level, series)
}
pub(crate) fn research_rate_with(
    cfg: &crate::balance::Galaxy,
    material: u32,
    level: u8,
    series: usize,
) -> (i32, f32) {
    let e = crate::speed::lerp_clamped(f64::from(material), 0.0, cfg.initial, cfg.materials, 100.0)
        .floor() as i32;
    let pmax = crate::levels::geometric(
        level,
        [cfg.rate_easy, cfg.rate_normal, cfg.rate_hard, cfg.rate_max],
    ) as f32;
    let r = crate::speed::lerp_clamped(f64::from(e), 0.0, cfg.floor, 100.0, f64::from(pmax));
    let kc = [cfg.blazer, cfg.keller, cfg.terron][series.min(2)];
    (e, (r * f64::from(kc)) as f32)
}

/// Б1. Исследования доминаторов: если у какой-то серии прогресс < 100 и в
/// галактике есть научная база — по сериям Блазер, Келлер, Террон с прогрессом < 100: скорость `р` по
/// материалу до расхода; `v = I[2, 5]`, при `N mod v = 0` — `d = I[1, Мx]`, материал `max(0, материал − d)`; прогресс
/// `+= р` (в `f32`), не выше 100. Дошёл до 100 — новость вида 43 с сообщением `Programms.<программа>.GalaxyNews`
/// (вариант `Si(зерно галактики · (N div 10))`) и поле статистики «программы исследований» +1 каждому игроку.
pub fn research_day(w: &mut World, rng: &mut ShipRng) {
    if w.ship_total(9) == 0 || !w.ai.research.iter().any(|r| r.0 < 100.0) {
        return;
    }
    let day = w.day;
    let level = w.ai.difficulty[2];
    let mx = research_max(w, level);
    let mut ready = Vec::new();
    for (k, r) in w.ai.research.iter_mut().enumerate() {
        if r.0 >= 100.0 {
            continue;
        }
        let (_, rate) = research_rate_with(&w.rules.balance.galaxy, r.1, level, k);
        let v = rng.int(
            w.rules.balance.galaxy.period_min,
            w.rules.balance.galaxy.period_max,
        );
        if day.is_multiple_of(v as u32) {
            let d = rng.int(1, mx);
            r.1 = r.1.saturating_sub(d as u32);
        }
        let p = r.0 as f32 + rate;
        if p >= 100.0 {
            ready.push(k);
        }
        r.0 = f64::from(p.min(100.0));
    }
    let off = (w.ai.seed as u32).wrapping_mul(day / 10) as i32;
    for k in ready {
        let key = format!("Programms.{}.GalaxyNews", SERIES_PROGRAMS[k]);
        w.galaxy_news(43, &key, off, &[], true);
        w.ach_stat_world(crate::achievements::Stat::Science, 1);
    }
}

/// Созвездие звезды видно игроку.
fn visible_star(w: &World, star: StarId) -> bool {
    w.ai.constellations
        .iter()
        .any(|c| c.visible && c.stars.contains(&star))
}

/// Б3. Дыра: если есть игрок — `h = I[0, M]`
/// (`M` = 80 при уровне сложности «дыры» 0, иначе 100). При `h = 0`, дыр ≤ 2 и номере суток > 300 — новая дыра: номер
/// со счётчика (расходуется, даже если звёзд не нашлось), звёзды — первая `I[0, звёзд − 1]` до 100 раз, пока звезда не
/// годится (не созвездие 20, не звезда игрока, созвездие видно, игрок не был в ней ≥ 30 суток, не доминаторская, без
/// своей фракции); вторая — так же, ≠ первой, без условия о доминаторах и фракции; `k` — номер удачной тяги второй.
/// Точки — разовые случайности ([`hole_point`]); вид 1, день `N`, графика `Hole.00`, карта боя пустая; в конец списка
/// дыр. Новость 36 — при неразбитой коалиции.
pub fn hole_day(w: &mut World, rng: &mut ShipRng, log: &mut GalaxyLog) {
    if !w.ships.values().any(|s| w.is_player_ship(s)) {
        return;
    }
    let r = &w.rules.balance.galaxy;
    let table = [r.hole_easy, r.hole, r.hole_hard_roll, r.hole_max_roll];
    let m = crate::levels::linear_int(w.ai.difficulty[6], table);
    let h = rng.int(0, m);
    log.hole_roll = Some(h);
    if h != 0
        || w.holes.len() > w.rules.balance.galaxy.hole_limit
        || w.day <= w.rules.balance.galaxy.hole_start
    {
        return;
    }
    let stars: Vec<StarId> = w.stars.keys().copied().collect();
    let players = w.player_stars();
    let base = |sid: StarId| {
        let st = &w.stars[&sid];
        st.ai.constellation != FORBIDDEN_CONSTELLATION
            && !players.contains(&sid)
            && visible_star(w, sid)
            && st.days_without_player >= w.rules.balance.galaxy.hole_away
    };
    // Номер — сразу, до выбора звёзд: брошенная запись его расходует.
    let id =
        w.ai.next_hole
            .max(w.holes.keys().next_back().map_or(1, |x| x + 1));
    let mut pick = |ok: &dyn Fn(StarId) -> bool| {
        (1..=w.rules.balance.galaxy.hole_attempts)
            .map(|k| (k, stars[rng.int(0, stars.len() as i32 - 1) as usize]))
            .find(|&(_, s)| ok(s))
    };
    let first = pick(&|s| {
        let st = &w.stars[&s];
        base(s) && st.ai.control[0] != SIDE_DOMINATORS && !st.ai.faction
    })
    .map(|x| x.1);
    let second = first.and_then(|first| pick(&|s| s != first && base(s)));
    w.ai.next_hole = id + 1;
    let Some(first) = first else {
        return;
    };
    log.hole_stars = Some((first, second.map(|x| x.1)));
    let Some((k, second)) = second else {
        return;
    };
    let (x1, y1) = hole_point(w, first, k);
    let (x2, y2) = hole_point(w, second, k);
    w.holes.insert(
        id,
        Hole {
            id,
            star1: first,
            x1,
            y1,
            star2: second,
            x2,
            y2,
            day: w.day as i32,
            kind: 1,
            graph: HOLE_GRAPH.to_string(),
            map: String::new(),
        },
    );
    if !w.coalition_beaten() {
        let n = w.day as i32;
        let off = w.stars[&first].seed.wrapping_add(n).wrapping_mul(w.ai.seed);
        let subs = [
            ("Star1", w.star_name(first)),
            ("Star2", w.star_name(second)),
        ];
        w.galaxy_news(HOLE_NEWS, "GalaxyNews.BlackHole.Create", off, &subs, false);
    }
}

/// Графика обычной дыры: `Hole.<имя>`, имя — блок `SE.Hole` с номером `Si[0, блоков − 1](номер + N)`; в данных блок
/// один, итог всегда `Hole.00`.
pub const HOLE_GRAPH: &str = "Hole.00";

/// Новость о новой дыре.
pub const HOLE_NEWS: u8 = 36;

/// Точка обычной дыры в звезде `star`, без тяг: угол `u = Si[0, 360]((ЗЗ + N) · ЗГ)`
/// (больше 180 — минус 360), в радианах `u · 3,1415926 / 180` до `f32`; радиус `Si[Round(0,35·D), Round(0,45·D)]((ЗЗ +
/// N + k) · ЗГ)`, `D` — диаметр карты звезды, `k` — номер удачной тяги второй звезды; точка `(sin a · r, −cos a · r)`
/// в `f32`. Арифметика зёрен — 32 бита со знаком.
pub fn hole_point(w: &World, star: StarId, k: i32) -> (f64, f64) {
    let Some(st) = w.stars.get(&star) else {
        return (0.0, 0.0);
    };
    let (zz, zg, n) = (st.seed, w.ai.seed, w.day as i32);
    let mut u = crate::news::si(0, 360, zz.wrapping_add(n).wrapping_mul(zg) as u32);
    if u > 180 {
        u -= 360;
    }
    #[allow(clippy::approx_constant)]
    let a = f64::from((f64::from(u) * (3.141_592_6 / 180.0)) as f32);
    let d = w.kept_diameter(st);
    let r = crate::news::si(
        (d * 0.5 * w.rules.balance.galaxy.hole_min).round_ties_even() as i32,
        (d * 0.5 * w.rules.balance.galaxy.hole_max).round_ties_even() as i32,
        zz.wrapping_add(n).wrapping_add(k).wrapping_mul(zg) as u32,
    );
    let r = f64::from(r);
    (
        f64::from((a.sin() * r) as f32),
        f64::from((-a.cos() * r) as f32),
    )
}

/// В. Эффект прыжка игрока: игрок ушёл в прыжок в своей звезде — `e = I[0, 2]`, пока `e` не
/// станет отличным от прежнего вида эффекта; запомнить.
pub fn jump_effect_day(w: &mut World, rng: &mut ShipRng) {
    if !w.ai.player_jumped {
        return;
    }
    let prev = w.ai.jump_effect;
    loop {
        let e = rng.int(0, 2) as u8;
        if e != prev {
            w.ai.jump_effect = e;
            break;
        }
    }
}

/// Дела галактики после звёзд игроков: тяги генератора галактики до дел звёзд по порядку —
/// исследования доминаторов (Б1), дыра (Б3), зонды игроков на орбитах (Б4, `planet_finds.rs`), итоги серий боссов (Б5,
/// без тяг, `boss_series.rs`), эффект прыжка игрока (В), итоги войны (Г1), попытка военной операции (Г2); затем суточный
/// шаг групп (Г3): пустая и просроченная сегодня в попытке ещё есть.
pub fn start_of_day(w: &mut World, log: &mut GalaxyLog) {
    tidy_military_order(w);
    let mut rng = ShipRng(w.ai.rng);
    research_day(w, &mut rng);
    // Б2: снятие старых дыр — без тяг.
    super::keller::drop_holes(w);
    hole_day(w, &mut rng, log);
    w.probes_day(&mut rng);
    w.boss_series_day();
    w.coalition_defeat_day();
    jump_effect_day(w, &mut rng);
    war_update(w, &mut rng);
    let due = {
        let v = View::new(w);
        operation_due(w, &v)
    };
    if due {
        create_group(w, &mut rng, log);
    }
    w.ai.rng = rng.0;
    maintain_groups(w, log);
}

/// Отправить корабль прыжком «абсолютно» к звезде `to`.
pub(crate) fn send_absolute(w: &mut World, id: ShipId, to: StarId) -> bool {
    if !w.give_order(
        id,
        Order {
            kind: OrderKind::Jump,
            obj: to,
            ..Order::default()
        },
    ) {
        return false;
    }
    if let Some(s) = w.ships.get_mut(&id) {
        s.ai.absolute = true;
        s.ai.enemy = 0;
    }
    true
}

/// Корабль, которого галактика может отправить: в космосе звезды, не в пути, без «абсолютного» приказа и скрипта.
/// База-доминион `CB` звезды `star`, годная для похода: её дом — эта звезда,
/// она в ней в обычном космосе, без приказа, без скрипта и управления скриптом, без звезды перелёта.
fn cb_ready(w: &World, star: StarId) -> Option<ShipId> {
    let id = w.stars.get(&star)?.ai.dominion;
    let s = w.ships.get(&id)?;
    (s.star == star
        && s.is_station()
        && w.station_kind(id) == "CB"
        && !s.hyper
        && s.planet.is_none()
        && s.docked.is_none()
        && s.order.kind == OrderKind::None
        && s.ai.script_absolute == 0
        && !w.script_bound(s)
        && s.ai.station_fly_to.0 == 0)
        .then_some(id)
}

fn sendable(s: &Ship) -> bool {
    crate::dom_program::program_on(s).is_none()
        && !s.human
        && s.player.is_none()
        && !s.hyper
        && s.planet.is_none()
        && s.docked.is_none()
        && !s.ai.absolute
        && s.ai.script_absolute == 0
        && s.ai.partner == 0
        && s.speed > 0.0
}

/// `n` ближайших звёзд к `from` (без неё самой).
fn nearest_stars(v: &View, from: StarId, n: usize) -> Vec<StarId> {
    v.stars_by_dist(from)
        .into_iter()
        .filter(|&s| s != from)
        .take(n)
        .collect()
}

/// Звёзды с кораблями игроков и звёзды рядом с ними на ходу ≤ 300: рейды и вторжения их не трогают.
fn protected_stars(w: &World, margin: f64) -> Vec<StarId> {
    if w.day > w.rules.balance.conduct.protection {
        return Vec::new();
    }
    let reach = (1.0 - f64::from(w.day) / f64::from(w.rules.balance.conduct.protection))
        * w.rules.balance.conduct.distance
        + margin;
    let players = w.player_stars();
    let human: Vec<StarId> = if players.is_empty() {
        w.ships
            .values()
            .filter(|s| s.human)
            .map(|s| s.star)
            .collect()
    } else {
        players
    };
    w.stars
        .keys()
        .copied()
        .filter(|&t| {
            human
                .iter()
                .any(|&p| p == t || w.star_dist(p, t).is_some_and(|d| d * d < reach * reach))
        })
        .collect()
}

fn is_clan_pirate(s: &Ship) -> bool {
    s.look.label == LABEL_PIRATE && s.owner == OWNER_PIRATES
}

/// Шанс рейда в тысячных на пиратскую звезду в сутки: `База` и `Предел` по уровню пиратов,
/// линейно от доли пиратских звёзд (`1 → База`, `Предел → 0`) и от итогов войны пиратов (`0…5 → 1…0,3`).
pub fn raid_chance(w: &World, v: &View) -> i64 {
    let total = v.star_ids.len().max(1) as f64;
    let share = (v.pirate_stars as f64 * 100.0 / total).round_ties_even();
    let level = f64::from(w.pirate_level());
    let mut base = (w.rules.balance.ai.raid_base
        * w.rules
            .balance
            .galaxy
            .raid_growth
            .powf(level / w.rules.balance.galaxy.raid_step))
    .round_ties_even();
    let mut limit = w.rules.balance.ai.raid_limit
        + (level * w.rules.balance.ai.raid_level / w.rules.balance.galaxy.raid_step)
            .round_ties_even();
    // «Концовка» пиратов — вид победы пиратов.
    match w.ai.boss_turns.get(12).copied().unwrap_or(0) {
        1 => {
            (base, limit) = (
                base * w.rules.balance.galaxy.raid_one,
                limit * w.rules.balance.galaxy.limit_one,
            )
        }
        2 => {
            (base, limit) = (
                (base * w.rules.balance.galaxy.raid_two).round_ties_even(),
                (limit * w.rules.balance.galaxy.limit_two).round_ties_even(),
            )
        }
        3 => (base, limit) = (0.0, 0.0),
        5 => {
            (base, limit) = (
                (base * w.rules.balance.galaxy.raid_five).round_ties_even(),
                (limit * w.rules.balance.galaxy.limit_five).round_ties_even(),
            )
        }
        _ => {}
    }
    let by_share = crate::speed::lerp_clamped(share, 1.0, base, limit, 0.0).round_ties_even();
    let by_war = crate::speed::lerp_clamped(
        f64::from(w.ai.war[1]),
        0.0,
        1.0,
        w.rules.balance.galaxy.war_end,
        w.rules.balance.ai.raid_war,
    );
    (by_share * by_war).round_ties_even() as i64
}

/// «Соседское значение» звезды: по десяти ближайшим звёздам (у созвездия
/// 20 — тоже десяти) доминаторская или со своей фракцией −1, коалиционная +2; `remap(сумма; −10 → 0,8, 20 → 1,2)` с
/// зажимом, в `f32`.
pub(crate) fn neighbour_value(w: &World, v: &View, star: StarId) -> f32 {
    let sum: i32 = nearest_stars(v, star, w.rules.balance.galaxy.neighbours)
        .into_iter()
        .filter_map(|t| w.stars.get(&t))
        .map(|t| {
            if t.ai.control[0] == SIDE_DOMINATORS || t.ai.faction {
                -1
            } else if t.ai.control[0] == SIDE_COALITION {
                w.rules.balance.galaxy.ally_score
            } else {
                0
            }
        })
        .sum();
    crate::speed::lerp_clamped(
        f64::from(sum),
        -w.rules.balance.galaxy.negative,
        w.rules.balance.galaxy.bonus_min,
        w.rules.balance.galaxy.positive,
        w.rules.balance.galaxy.bonus_max,
    ) as f32
}

/// Силы звезды для рейда: пираты клана (число, сумма сил; `absolute` — и с приказом «абсолютно») и
/// противники — все прочие корабли списка звезды и гарнизоны её планет.
struct RaidForces {
    pirates: usize,
    pirate_power: f64,
    enemies: usize,
    enemy_power: f64,
}

fn raid_forces(w: &World, v: &View, star: StarId, absolute: bool) -> RaidForces {
    use crate::ai::relation::ST_SPECIAL;
    let mut f = RaidForces {
        pirates: 0,
        pirate_power: 0.0,
        enemies: 0,
        enemy_power: 0.0,
    };
    let inhabited = |p: PlanetId| {
        w.planets
            .get(&p)
            .is_some_and(|x| x.owner != crate::econ::OWNER_EMPTY)
    };
    for s in v.ships_in(star).iter().filter_map(|id| v.ship(*id)) {
        if s.ai.standing == ST_SPECIAL {
            continue;
        }
        if s.owner == OWNER_PIRATES {
            // Пираты клана: в обычном космосе; у источника — без приказа «абсолютно».
            if (s.look.label == LABEL_PIRATE || w.is_player_ship(s))
                && v.in_space(s)
                && (absolute || !s.ai.absolute)
            {
                f.pirates += 1;
                f.pirate_power += known_strength(w, s);
            }
            continue;
        }
        // Противники: не на необитаемой планете; игрок — только в космосе звезды.
        if s.planet.is_some_and(|p| !inhabited(p)) {
            continue;
        }
        if (s.human || s.player.is_some()) && !v.in_space(s) {
            continue;
        }
        f.enemies += 1;
        f.enemy_power += known_strength(w, s);
    }
    let planets = w
        .stars
        .get(&star)
        .map_or(&[][..], |st| st.planets.as_slice());
    for g in planets.iter().filter_map(|p| w.garrison.get(p)).flatten() {
        if g.owner != OWNER_PIRATES && g.ai.standing != ST_SPECIAL {
            f.enemies += 1;
            f.enemy_power += known_strength(w, g);
        }
    }
    f
}

/// Годный к рейду пират источника: класс пират, владелец 7, в обычном космосе, без приказа «абсолютно» и
/// абсолютного приказа скрипта, без управления скриптом и напарника; обычный приказ не мешает.
fn raid_ready(w: &World, v: &View, s: &Ship) -> bool {
    is_clan_pirate(s)
        && v.in_space(s)
        && !s.human
        && s.player.is_none()
        && !s.ai.absolute
        && s.ai.script_absolute == 0
        && s.ai.partner == 0
        && !w.script_bound(s)
}

/// Рейды клановых пиратов: считает главная пиратская
/// планета до роста населения по своему генератору. Источник — пиратская звезда без боя и своей фракции, без
/// доминаторов, военных и активных коалиции в списке, с ≥ 5 годными пиратами (и `годных div 4 ≥ посторонних`); шанс
/// `I[1, 1000]`; цель — из `L` ближайших по кругу с `I[1, L]`, с пропуском `U < 0,5` при большем соседском значении
/// источника; действие по силам цели; при действиях 2…4 — тяга присутствия игрока `I[1, 60]` всегда; уходит `Ч + 1`
/// годный корабль.
pub(crate) fn planet_raids(w: &mut World, main: PlanetId, log: &mut GalaxyLog) {
    use crate::ai::relation::{ST_ACTIVE_COALITION, ST_DOMINATOR, ST_MIL_COALITION};
    #[cfg(feature = "starstats")]
    let star = w.planets[&main].star;
    // Нет игрока — рейдов нет; налёт на базу проверяет своё сам.
    let anyone = !w.players.is_empty() || w.ships.values().any(|s| s.human);
    type Plan = Vec<(StarId, StarId, Vec<ShipId>, u8)>;
    let mut prng = ShipRng(w.planets[&main].ai.rng);
    // Походы баз `CB`: база и звезда цели.
    let mut trips: Vec<(ShipId, StarId)> = Vec::new();
    let planned: Plan = {
        let v = View::new(w);
        if v.pirate_stars == 0 {
            return;
        }
        let chance = if anyone { raid_chance(w, &v) } else { 0 };
        let skip = protected_stars(w, w.rules.balance.galaxy.safe_radius);
        let beaten = w.ai.boss_turns.get(13).is_some_and(|&b| b != 0);
        let mut plan: Plan = Vec::new();
        // Шанс 0 — тяг рейда нет.
        for &sid in v.star_ids.iter().filter(|_| chance > 0) {
            let st = &w.stars[&sid];
            if st.ai.control[0] != SIDE_PIRATES || st.ai.battle || st.ai.faction {
                continue;
            }
            let list = w.ships.listed(sid);
            // Блокирующие силы — по всему списку звезды: доминаторы, военные и активные коалиции.
            if list.iter().any(|s| {
                matches!(
                    s.ai.standing,
                    ST_DOMINATOR | ST_MIL_COALITION | ST_ACTIVE_COALITION
                )
            }) {
                continue;
            }
            // Посторонние — пассивные коалиции, пока коалиция не побеждена.
            let strangers = if beaten {
                0
            } else {
                list.iter().filter(|s| s.ai.standing == 4).count()
            };
            let ships: Vec<ShipId> = list
                .iter()
                .filter(|s| raid_ready(w, &v, s))
                .map(|s| s.id)
                .collect();
            let n = ships.len();
            if n < w.rules.balance.galaxy.raid_count
                || n / w.rules.balance.galaxy.strangers < strangers
            {
                continue;
            }
            if i64::from(prng.int(1, 1000)) > chance {
                continue;
            }
            let reach = if st.ai.constellation == FORBIDDEN_CONSTELLATION {
                w.rules.balance.galaxy.special_search
            } else {
                w.rules.balance.galaxy.search
            };
            let near = nearest_stars(&v, sid, reach);
            if near.is_empty() {
                continue;
            }
            let start = (prng.int(1, reach as i32) as usize - 1) % near.len();
            let f_src = neighbour_value(w, &v, sid);
            let mine = raid_forces(w, &v, sid, false);
            let main_star = w.planets.get(&main).is_some_and(|p| p.star == sid);
            for k in 0..reach.min(near.len()) {
                let t = near[(start + k) % near.len()];
                let ts = &w.stars[&t];
                if ts.ai.constellation == FORBIDDEN_CONSTELLATION
                    || t == sid
                    || w.star_protected(t)
                    || skip.contains(&t)
                {
                    continue;
                }
                let tf = raid_forces(w, &v, t, true);
                let f_t = neighbour_value(w, &v, t);
                if f_src > f_t && prng.unit() < w.rules.balance.ai.raid_superior {
                    continue;
                }
                let (tp, te) = (tf.pirates, tf.enemies);
                let weaker = tp < te || tf.pirate_power < tf.enemy_power;
                let action = if ts.ai.control[0] == SIDE_PIRATES {
                    if ts.ai.faction {
                        0
                    } else if weaker {
                        2
                    } else if tp > 0
                        && n as f64 * f64::from(f_src)
                            > tp as f64 * f64::from(f_t) * w.rules.balance.galaxy.advantage
                    {
                        1
                    } else {
                        0
                    }
                } else if tp > 0
                    && (weaker || prng.int(1, 100) <= w.rules.balance.ai.raid_exception)
                {
                    3
                } else if tp == 0 && (te < n || tf.enemy_power < mine.pirate_power || main_star) {
                    4
                } else {
                    0
                };
                if action == 0 {
                    continue;
                }
                // Присутствие игрока у цели: для действий 2…4 тяга `I[1, 60]` всегда; `≤ присутствия` —
                // отказ, поиск кончается, источник в эти сутки никого не шлёт.
                if action >= 2
                    && i64::from(prng.int(1, w.rules.balance.ai.presence_roll))
                        <= i64::from(ts.presence)
                {
                    break;
                }
                // Вторжение в коалиционную звезду при годной базе-доминионе источника — тяга `I[0, 100]`: `> 70` —
                // поход базы, пираты в эти сутки не уходят.
                if action == 4
                    && ts.ai.control[0] == SIDE_COALITION
                    && let Some(base) = cb_ready(w, sid)
                    && prng.int(0, 100) > w.rules.balance.ai.base_threshold
                {
                    trips.push((base, t));
                    break;
                }
                // Уходит `Ч + 1`: проверка «отправлено ≤ Ч» стоит перед каждым кораблём.
                let count = if action == 1 {
                    n / w.rules.balance.galaxy.raid_divisor
                } else {
                    n - n / w.rules.balance.galaxy.raid_divisor
                } + 1;
                plan.push((sid, t, ships[..count.min(n)].to_vec(), action));
                break;
            }
        }
        plan
    };
    if let Some(p) = w.planets.get_mut(&main) {
        p.ai.rng = prng.0;
    }
    base_raid(w, main, log);
    // Поход базы: звезда перелёта — цель, вылет на `N + 10`; пузырь
    // анализатора (п. 6; своей фракции у цели нет — такие цели отсеяны).
    let n = w.day as i32;
    for (base, to) in trips {
        if let Some(s) = w.ships.get_mut(&base) {
            s.ai.station_fly_to = (to, n + w.rules.balance.galaxy.base_delay);
        }
        log.cb_trips.push((base, to));
        if !w.stars.get(&to).is_some_and(|s| s.ai.faction) {
            analyzer_bubble(w, "Artefacts.ArtAnalyzer.AttackPirates", to);
        }
    }
    for (from, to, ids, action) in planned {
        let mut sent = 0;
        for id in ids {
            if send_absolute(w, id, to) {
                if let Some(s) = w.ships.get_mut(&id) {
                    s.ai.pressure += 1.0;
                }
                sent += 1;
            }
        }
        if sent > 0 {
            #[cfg(feature = "starstats")]
            crate::starstats::record(w, star, |c| c.raids += 1);
            log.raids.push(Sent {
                from,
                to,
                ships: sent,
                action,
            });
            // Вторжение в коалиционную звезду без своей фракции — пузырь анализатора (п. 6).
            if action == 4
                && w.stars
                    .get(&to)
                    .is_some_and(|s| s.ai.control[0] == SIDE_COALITION && !s.ai.faction)
            {
                analyzer_bubble(w, "Artefacts.ArtAnalyzer.AttackPirates", to);
            }
        }
    }
}

fn base_raid_blocked(here: &[&Ship]) -> bool {
    here.iter()
        .any(|s| matches!(s.ai.standing, 0 | 9) || s.owner == OWNER_PIRATES)
}

/// Налёт на базу: главная пиратская планета `main` раз в `55 − 5·уровень` суток с шансом рождает
/// у пиратской базы в звезде коалиции `I[6, 8]` воинов клана — их «покупает» случайная обитаемая планета звезды, на время
/// покупки ставшая пиратской. Тяги шанса, цели и числа — генератора главной планеты, планета-покупатель — звезды-цели,
/// бюджет и вид — самого покупателя. Игроку с работающим вероятностным анализатором —
/// пузырь `Artefacts.ArtAnalyzer.AttackPirates` с именем звезды налёта ([`analyzer_bubble`]). При «концовке пиратов»
/// 3 и 5 — поле сейва 54 «вид победы пиратов» — налёта нет.
fn base_raid(w: &mut World, main: PlanetId, log: &mut GalaxyLog) {
    let Some(mp) = w.planets.get(&main) else {
        return;
    };
    if mp.ai.flags & 8 != 0 || w.players.is_empty() || matches!(w.boss_turn(12), 3 | 5) {
        return;
    }
    // Уровень пиратов `Ур`: выключены — `8 · L0`, то есть `Round(Ур/8) = L0`.
    let ur = f64::from(w.pirate_level());
    let level = (ur / w.rules.balance.galaxy.base_step).round_ties_even() as i64;
    if w.day as i64
        % (w.rules.balance.galaxy.interval - w.rules.balance.galaxy.reduction * level).max(1)
        != 0
    {
        return;
    }
    let mut prng = ShipRng(mp.ai.rng);
    let (coal, pir) =
        w.stars
            .values()
            .filter(|st| !st.ai.faction)
            .fold((0usize, 0usize), |(c, p), st| match st.ai.control[0] {
                SIDE_COALITION => (c + 1, p),
                SIDE_PIRATES => (c, p + 1),
                _ => (c, p),
            });
    let r = if pir == 0 {
        0.0
    } else {
        coal as f64 / (pir as f64 - 1.0).max(1.0)
    };
    let chance = ((ur + w.rules.balance.galaxy.chance_base)
        * crate::speed::lerp_clamped(
            r,
            w.rules.balance.galaxy.ratio_min,
            w.rules.balance.galaxy.weight_min,
            w.rules.balance.galaxy.ratio_max,
            1.0,
        )
        * crate::speed::lerp_clamped(
            f64::from(w.ai.war[1]),
            0.0,
            1.0,
            w.rules.balance.galaxy.war_threshold,
            w.rules.balance.galaxy.war_weight,
        ))
    .round_ties_even() as i64;
    let roll = i64::from(prng.int(1, 100));
    let target = if roll > chance {
        None
    } else {
        let v = View::new(w);
        let skip = protected_stars(w, w.rules.balance.galaxy.base_protection);
        let mut best: Option<(f64, StarId, ShipId)> = None;
        for &sid in &v.star_ids {
            let st = &w.stars[&sid];
            if st.ai.control[0] != SIDE_COALITION
                || st.ai.faction
                || st.ai.battle
                || w.star_protected(sid)
                || skip.contains(&sid)
            {
                continue;
            }
            let here = w.ships.listed(sid);
            if base_raid_blocked(&here) {
                continue;
            }
            let Some(base) = here
                .iter()
                .rev()
                .find(|s| {
                    s.ship_type == 7
                        && !s.hyper
                        && s.planet.is_none()
                        && s.docked.is_none()
                        && !w.ai.script_ships.iter().any(|x| x.ship == s.id)
                })
                .map(|s| s.id)
            else {
                continue;
            };
            let peaceful = here
                .iter()
                .filter(|s| matches!(s.look.label, LABEL_RANGER | LABEL_TRANSPORT))
                .count();
            let military = here
                .iter()
                .filter(|s| {
                    !matches!(s.look.label, LABEL_RANGER | LABEL_TRANSPORT)
                        && matches!(s.ai.standing, 2 | 3)
                })
                .count();
            let near: i32 = nearest_stars(&v, sid, w.rules.balance.galaxy.base_neighbours)
                .iter()
                .filter_map(|t| w.stars.get(t))
                .map(|t| {
                    if t.ai.faction || t.ai.control[0] == SIDE_DOMINATORS {
                        -1
                    } else if t.ai.control[0] == SIDE_COALITION {
                        w.rules.balance.galaxy.good
                    } else if t.ai.control[0] == SIDE_PIRATES {
                        -w.rules.balance.galaxy.bad
                    } else {
                        0
                    }
                })
                .sum();
            let near = crate::speed::lerp_clamped(
                f64::from(near),
                -w.rules.balance.galaxy.limit,
                w.rules.balance.galaxy.near_min,
                w.rules.balance.galaxy.limit,
                w.rules.balance.galaxy.near_max,
            );
            let score = f64::from(prng.int(
                w.rules.balance.galaxy.random_min,
                w.rules.balance.galaxy.random_max,
            )) * near
                / (peaceful as f64
                    + w.rules.balance.galaxy.peace
                    + w.rules.balance.galaxy.military * military as f64);
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, sid, base));
            }
        }
        best.map(|b| (b.1, b.2))
    };
    let Some((star, base)) = target else {
        if let Some(p) = w.planets.get_mut(&main) {
            p.ai.rng = prng.0;
        }
        return;
    };
    let planets: Vec<PlanetId> = w.stars[&star]
        .planets
        .iter()
        .copied()
        .filter(|p| {
            w.planets
                .get(p)
                .is_some_and(|x| x.owner != crate::econ::OWNER_EMPTY)
        })
        .collect();
    let (bx, by) = w.ships.get(&base).map_or((0.0, 0.0), |b| (b.x, b.y));
    let mut born = Vec::new();
    let count = prng.int(
        w.rules.balance.galaxy.attack_min,
        w.rules.balance.galaxy.attack_max,
    );
    for _ in 0..count {
        if planets.is_empty() {
            break;
        }
        let Some(st) = w.stars.get_mut(&star) else {
            break;
        };
        let mut srng = ShipRng(st.rng);
        let k = srng.int(1, planets.len() as i32) as usize - 1;
        st.rng = srng.0;
        let Some(mut buyer) = w.planets.get(&planets[k]).cloned() else {
            continue;
        };
        let mut brng = ShipRng(buyer.ai.rng);
        buyer.owner = OWNER_PIRATES;
        let b = crate::birth::Birth::Pirate {
            clan: true,
            kind: crate::birth::CLAN_WARRIOR,
            percent: 100,
        };
        let id = w.birth(&buyer, &mut brng, b);
        if let Some(p) = w.planets.get_mut(&planets[k]) {
            p.ai.rng = brng.0;
        }
        if let Some(s) = w.ships.get_mut(&id) {
            (s.planet, s.docked, s.x, s.y) = (None, Some(base), bx, by);
            s.ai.pressure = 1.0;
        }
        born.push(id);
    }
    if let Some(p) = w.planets.get_mut(&main) {
        p.ai.rng = prng.0;
    }
    analyzer_bubble(w, "Artefacts.ArtAnalyzer.AttackPirates", star);
    log.base_raids.push((star, base, born));
}

/// Пузырь вероятностного анализатора: каждому игроку, у которого анализатор работает —
/// по правилу расчёта суток, — текст `key` с `<Star>` = имя звезды. Новый пузырь того же ключа
/// заменяет прежний. Вид пузыря — 0.
pub(crate) fn analyzer_bubble(w: &mut World, key: &str, star: StarId) {
    let name = w.star_name(star);
    analyzer_message(w, key, key, &name);
}

/// Пузырь анализатора о доминаторах: вид 0, без ключа
/// записи, имя звезды — жёлтым.
pub(crate) fn analyzer_news(w: &mut World, key: &str, star: StarId) {
    let name = crate::talk::yellow(&w.star_name(star));
    analyzer_message(w, key, "", &name);
}

/// Текст `key` с `<Star>` = `name` — каждому игроку с работающим анализатором, сообщением с ключом `record`.
fn analyzer_message(w: &mut World, key: &str, record: &str, name: &str) {
    let Some(text) = w.lines_opt(key) else {
        return;
    };
    let text = text.replace("<Star>", name);
    let ships: Vec<ShipId> = w
        .players
        .values()
        .map(|p| p.ship)
        .filter(|id| w.ships.get(id).is_some_and(|s| w.analyzer_active(s, true)))
        .collect();
    let day = w.day as i32;
    for sid in ships {
        w.upsert_message(sid, record, 0, day, text.clone());
    }
}

/// Шанс вторжения в тысячных на звезду серии в сутки: `База = round(10·2^(Ур/8))`,
/// `Порог = round(5·Ур/8) + 80`, линейно от доли звёзд доминаторов (`1 → База`, `Порог → 0`) и от итогов войны
/// доминаторов (`0…10 → 1…0,3`). Правило партии «уровень доминаторов» 1…3 с 666-х суток — 400 / 600 / 800.
pub fn invasion_chance(w: &World, v: &View) -> i64 {
    let g = &w.rules.balance.galaxy;
    match w.dom_level() {
        1 => return g.invasion_level1,
        2 => return g.invasion_level2,
        3 => return g.invasion_level3,
        _ => {}
    }
    let total = v.star_ids.len().max(1) as f64;
    let share = (v.dominator_stars as f64 * 100.0 / total).round_ties_even();
    let level = f64::from(w.dom_aggro());
    let base = (w.rules.balance.galaxy.invasion
        * w.rules
            .balance
            .galaxy
            .growth
            .powf(level / w.rules.balance.galaxy.step))
    .round_ties_even();
    let limit = (w.rules.balance.galaxy.gain * level / w.rules.balance.galaxy.step)
        .round_ties_even()
        + w.rules.balance.galaxy.invasion_limit;
    let by_share = crate::speed::lerp_clamped(share, 1.0, base, limit, 0.0).round_ties_even();
    let by_war = crate::speed::lerp_clamped(
        f64::from(w.ai.war[0]),
        0.0,
        1.0,
        w.rules.balance.galaxy.invasion_war,
        w.rules.balance.galaxy.invasion_weight,
    );
    (by_share * by_war).round_ties_even() as i64
}

/// Посчитанные боссом вторжения: генератор галактики после их тяг и отправки.
#[derive(Clone, Debug)]
pub(crate) struct Invasion {
    pub galaxy_rng: u32,
    pub sent: Vec<Fleets>,
}

/// Одна отправка: из звезды, в звезду, корабли, действие.
#[derive(Clone, Debug)]
pub(crate) struct Fleets {
    pub from: StarId,
    pub to: StarId,
    pub ships: Vec<ShipId>,
    pub action: u8,
}

pub(crate) fn apply_invasion(
    w: &mut World,
    x: &Invasion,
    orders: &mut Vec<(ShipId, Order)>,
    log: &mut GalaxyLog,
) {
    w.ai.rng = x.galaxy_rng;
    for f in &x.sent {
        let mut sent = 0;
        for &id in &f.ships {
            if send_absolute(w, id, f.to) {
                orders.retain(|o| o.0 != id);
                sent += 1;
            }
        }
        if sent > 0 {
            #[cfg(feature = "starstats")]
            crate::starstats::record(w, f.from, |c| c.invasions += 1);
            log.invasions.push(Sent {
                from: f.from,
                to: f.to,
                ships: sent,
                action: f.action,
            });
            if f.action == 6 && !w.stars.get(&f.to).is_some_and(|s| s.ai.faction) {
                analyzer_news(w, "Artefacts.ArtAnalyzer.AttackDomik", f.to);
            }
        }
    }
}

#[derive(Default)]
struct Fleet {
    n: usize,
    power: f32,
}

impl Fleet {
    fn add(&mut self, v: &View, s: &Ship) {
        self.n += 1;
        self.power += v.w.ship_measures(s).strength;
    }

    fn weaker(&self, other: &Self) -> bool {
        self.n < other.n || self.power < other.power
    }
}

/// Силы звезды для вторжения: `Свои`, `Чужие` и `Посторонние`.
#[derive(Default)]
struct InvasionTarget {
    mine: Fleet,
    others: Fleet,
    strangers: Fleet,
}

/// Серия доминатора, который идёт в счёт кораблей серии: в обычном космосе, любого вида, кроме трёх
/// боссов, без действующей программы игрока и не в положении 9.
fn counted_series(v: &View, s: &Ship) -> Option<usize> {
    let (kind, series) = s.look.dominator?;
    (kind != 0
        && s.look.label == LABEL_DOMINATOR
        && v.in_space(s)
        && s.ai.standing != super::relation::ST_SPECIAL
        && !v.w.ai.bosses.contains(&s.id)
        && crate::dom_program::program_on(s).is_none())
    .then_some(usize::from(series))
}

/// Посторонние силы звезды: по владельцу — любой, кроме доминаторов, и корабли в положении 9 с любым
/// владельцем. Счёт — как у «противников» рейда: и гарнизоны, и стоящие на обитаемой планете или у станции; не
/// в гипере, не на необитаемой планете, игрок — только в космосе. На орбите может быть меньше кораблей, чем в отряде,
/// хотя вся оборона сильнее него (Алиот → Сезмен, переход 309 → 310).
fn invasion_strangers<'a>(v: &'a View, sid: StarId) -> impl Iterator<Item = &'a Ship> {
    let garrison = v.w.stars[&sid]
        .planets
        .iter()
        .filter_map(move |id| v.w.garrison.get(id))
        .flatten();
    v.ships_in(sid)
        .iter()
        .filter_map(move |id| v.ship(*id))
        .chain(garrison)
        .filter(move |s| {
            (s.owner != OWNER_DOMINATORS || s.ai.standing == super::relation::ST_SPECIAL)
                && !s.hyper
                && (!(s.human || s.player.is_some()) || v.in_space(s))
                && !s.planet.is_some_and(|p| {
                    v.w.planets
                        .get(&p)
                        .is_none_or(|x| x.owner == crate::econ::OWNER_EMPTY)
                })
        })
}

fn invasion_target(v: &View, sid: StarId, series: usize) -> InvasionTarget {
    let mut target = InvasionTarget::default();
    for s in v.ships_in(sid).iter().filter_map(|id| v.ship(*id)) {
        match counted_series(v, s) {
            Some(sr) if sr == series => target.mine.add(v, s),
            Some(_) => target.others.add(v, s),
            None => {}
        }
    }
    for s in invasion_strangers(v, sid) {
        target.strangers.add(v, s);
    }
    target
}

/// Место по расстоянию от `from` (ближайший сосед — 1) первой звезды, для которой верно `ok`; такой нет — дальше всех.
fn distance_rank(v: &View, from: StarId, ok: impl Fn(&Star) -> bool) -> usize {
    v.stars_by_dist(from)
        .into_iter()
        .filter(|&s| s != from)
        .position(|s| ok(&v.w.stars[&s]))
        .map_or(usize::MAX, |i| i + 1)
}

/// Действие вторжения серии `series` из `from` в `to`: 0 — не подходит. Действие 1 проверяется первым и
/// окончательно; дальше условия идут по порядку, и последнее выполненное побеждает. `share` — доля серии. Тяги — ГПСЧ
/// босса, каждая — только когда верно всё до неё: день (`I[0, 1000]`), затем доля (`I[0, 1000]` у 3, `I[0, 1400]` у 4).
fn invasion_action(
    v: &View,
    series: usize,
    (from, to): (StarId, StarId),
    source: &Fleet,
    t: &InvasionTarget,
    share: f64,
    rng: &mut ShipRng,
) -> u8 {
    let cfg = &v.w.rules.balance.galaxy;
    let radius = [cfg.blazer_radius, cfg.keller_radius, cfg.terron_radius][series];
    let terron = v.w.ai.bosses[2];
    let at_terron = terron != 0 && v.ship(terron).is_some_and(|b| b.star == to);
    if series == 2 && at_terron && (t.mine.n < t.strangers.n || t.mine.n < t.others.n) {
        return 1;
    }
    let mut war = |top: i32| {
        rng.int(0, cfg.war_day_roll) + cfg.war_day < v.day() as i32
            && f64::from(rng.int(0, top)) > share * 1000.0
    };
    let st = &v.w.stars[&to];
    let (n, mine) = (source.n as f64, t.mine.n as f64);
    let mut action = 0;
    if st.ai.control[0] != SIDE_DOMINATORS {
        if t.mine.n > 0 && t.mine.weaker(&t.strangers) {
            action = 5;
        }
        if series != 1 && t.mine.n == 0 && t.others.n == 0 && t.strangers.weaker(source) {
            action = 6;
        }
    } else if usize::from(st.ai.control[2]) == series && !st.ai.faction {
        if t.others.n == 0 && t.mine.n > 0 {
            if n > cfg.inner_share * mine {
                let foreign = |s: &Star| {
                    s.ai.faction
                        || s.ai.control[0] != SIDE_DOMINATORS
                        || usize::from(s.ai.control[2]) != series
                };
                let rank = distance_rank(v, from, foreign);
                if rank > radius && rank > distance_rank(v, to, foreign) {
                    action = 7;
                }
            }
            if source.n > cfg.superiority * t.mine.n {
                action = 2;
            }
        }
        if t.mine.weaker(&t.strangers) {
            action = 3;
        }
        if t.mine.weaker(&t.others) && war(cfg.defend_roll) {
            action = 3;
        }
    } else {
        if t.mine.n > 0 && t.mine.weaker(&t.others) {
            action = 5;
        }
        let others = t.others.n as f64;
        if series != 1
            && !at_terron
            && t.mine.n == 0
            && (n > cfg.strike * others
                || (n > cfg.strike_inner * others
                    && distance_rank(v, from, |s| {
                        !s.ai.faction && s.ai.control[0] != SIDE_DOMINATORS
                    }) > radius))
            && war(cfg.strike_roll)
        {
            action = 4;
        }
    }
    action
}

/// Вторжения серии `series`: их считает корабль-босс серии в свой ход, из обычного космоса. Тяги ГПСЧ галактики:
/// `I[1, 1000]` шанса на каждую звезду серии без боя и своей фракции, у годного источника — `I[1, радиус]` первого
/// соседа; прочие — ГПСЧ босса `boss_rng`. Поиск у источника кончается на первом соседе с действием: и на отказе по присутствию игрока
/// тоже. Нет игрока или шанс 0 — ни вторжений, ни тяг.
pub(crate) fn plan_invasions(v: &View, series: usize, boss_rng: &mut ShipRng) -> Option<Invasion> {
    let w = v.w;
    if w.players.is_empty() && !w.ships.values().any(|s| s.human) {
        return None;
    }
    let chance = invasion_chance(w, v);
    // Шанс 0 — звёзды не обходятся, тяг нет.
    if chance <= 0 {
        return None;
    }
    let cfg = &w.rules.balance.galaxy;
    let minimum = [cfg.blazer_min, cfg.keller_min, cfg.terron_min][series];
    let radius = [cfg.blazer_radius, cfg.keller_radius, cfg.terron_radius][series];
    let mut rng = ShipRng(v.galaxy_rng());
    let skip = protected_stars(w, cfg.invasion_protection);
    // Звезда Блазера, пока ему задана планета посадки, — не цель.
    let blazer = w
        .ships
        .get(&w.ai.bosses[0])
        .filter(|_| w.ai.bosses[0] != 0 && w.boss_turn(6) != 0)
        .map(|b| b.star);
    let share = super::keller::series_share(w, series as u8);
    let mut sent: Vec<Fleets> = Vec::new();
    // Планы применяются после обхода. Дорогой расчёт силы нужен только
    // у выбранных целей, и по одному разу для каждой из них.
    let mut forces = BTreeMap::new();
    for &sid in &v.star_ids {
        let st = &w.stars[&sid];
        if st.ai.control[0] != SIDE_DOMINATORS
            || usize::from(st.ai.control[2]) != series
            || st.ai.battle
            || st.ai.faction
        {
            continue;
        }
        if i64::from(rng.int(1, 1000)) > chance {
            continue;
        }
        // Корабли серии и посторонние силы в источнике.
        let here = || v.ships_in(sid).iter().filter_map(|id| v.ship(*id));
        if invasion_strangers(v, sid).next().is_some()
            || here().any(|s| counted_series(v, s).is_some_and(|sr| sr != series))
        {
            continue;
        }
        let mut source = Fleet::default();
        for s in here().filter(|s| !s.ai.absolute && counted_series(v, s) == Some(series)) {
            source.add(v, s);
        }
        let n = source.n;
        if n < minimum {
            continue;
        }
        let near = nearest_stars(v, sid, radius);
        if near.is_empty() {
            continue;
        }
        let start = (rng.int(1, radius as i32) as usize - 1) % near.len();
        for k in 0..near.len() {
            let t = near[(start + k) % near.len()];
            let ts = &w.stars[&t];
            if ts.ai.constellation == FORBIDDEN_CONSTELLATION
                || w.star_protected(t)
                || skip.contains(&t)
                || blazer == Some(t)
            {
                continue;
            }
            let target = forces
                .entry(t)
                .or_insert_with(|| invasion_target(v, t, series));
            let action = invasion_action(v, series, (sid, t), &source, target, share, boss_rng);
            if action == 0 {
                continue;
            }
            // Присутствие игрока у цели: отправка, только если тяга больше уровня; отказ
            // кончает поиск — источник в эти сутки никого не шлёт.
            if matches!(action, 3 | 5 | 6)
                && i64::from(boss_rng.int(1, cfg.presence)) <= i64::from(ts.presence)
            {
                break;
            }
            let count = match action {
                2 => n / cfg.divisor,
                7 => n / cfg.inner_divisor,
                _ => n - n / cfg.divisor,
            } + 1;
            // Летят только виды 1…5: Бертор и Клиг входят в счёт, но остаются.
            let ships: Vec<ShipId> = here()
                .filter(|s| {
                    sendable(s)
                        && counted_series(v, s) == Some(series)
                        && matches!(s.look.dominator, Some((1..=5, _)))
                })
                .map(|s| s.id)
                .take(count)
                .collect();
            sent.push(Fleets {
                from: sid,
                to: t,
                ships,
                action,
            });
            break;
        }
    }
    Some(Invasion {
        galaxy_rng: rng.0,
        sent,
    })
}

pub fn garrison_by_constellation(w: &World) -> BTreeMap<u32, usize> {
    let mut m: BTreeMap<u32, usize> = BTreeMap::new();
    for (pid, list) in &w.garrison {
        if let Some(p) = w.planets.get(pid) {
            *m.entry(constellation_of(w, p.star)).or_default() += list.len();
        }
    }
    m
}
