use super::enemy::*;
use super::extort;
use super::items::{Collector, collect_into, desired_free, free_space, pickup_list};
use super::queue::*;
use super::rng::ShipRng;
use super::tree::Tree;
use super::view::*;
use super::{Act, Patch};
use crate::model::*;

/// Пират живёт по порядку клана: подвид 1…3 **и** владелец
/// 7. С другим владельцем (его меняет только скрипт мода) — порядок независимого, а по одному подвиду решаются очередь,
/// «сервисная» планета, выбор врага, свободное место, починка надетого, оценка покупок и отношение к рейнджеру.
pub(crate) fn is_clan(s: &Ship) -> bool {
    s.look.pirate_kind != 0 && s.owner == OWNER_PIRATES
}

/// «Прыжок на бой рядом» независимого пирата, без тяг: трюм без товаров;
/// не клановый; звёзды по таблице расстояний своей звезды с элемента 1, пока расстояние ≤ радиуса прыжка; первая, где идёт бой, звезда коалиционная или `топливо div 2 >` расстояния, `кораблей − 3 ≥ доминаторов` и
/// кораблей < 13. Сторона звезды не проверяется.
fn battle_near(v: &View, s: &Ship) -> Option<StarId> {
    let raider = &v.w.rules.balance.raider;
    if is_clan(s) || s.ai.cargo.iter().any(|c| c.count != 0) {
        return None;
    }
    let here = s.star;
    let radius = v.jump_radius(s);
    let half = i64::from(v.tank(s).map_or(0, |t| t.0) / raider.tank);
    for &st in v.stars_by_dist(here).iter().skip(1) {
        let d = v.dist_round(here, st);
        if d > radius {
            break;
        }
        let Some(star) = v.w.stars.get(&st) else {
            continue;
        };
        let ships = v.listed_in(st) as i64;
        let doms = v.count_dominators(st) as i64;
        if star.ai.battle
            && (star.ai.control[0] == SIDE_COALITION || half > d)
            && ships - raider.advantage >= doms
            && ships < raider.crowd
        {
            return Some(st);
        }
    }
    None
}

pub fn decide(v: &mut View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch) -> Act {
    let mut tree = Tree::new(s);
    if is_clan(s) {
        clan(v, s, rng, patch, &mut tree);
    } else {
        independent(v, s, rng, patch, &mut tree);
    }
    let (act, abs) = tree.finish();
    patch.absolute = abs;
    act
}

/// Следование за кораблём, исчезнувшим из звезды, снимается; телепорт внутри своей звезды (база `CB`) — не уход.
fn drop_dead_follow(v: &View, s: &Ship, tree: &mut Tree) {
    if tree.kind() == OrderKind::Follow && !v.ship(s.order.obj).is_some_and(|t| t.star == s.star) {
        tree.clear();
    }
}

/// Посадка на станцию, которой уже нет в звезде (ушла, в гипере, погибла), снимается в начале суток пирата.
fn drop_gone_dock(v: &View, s: &Ship, tree: &mut Tree) {
    let o = tree.cur;
    if o.kind == OrderKind::Land
        && o.obj & OBJ_SHIP_BIT != 0
        && !v
            .ship(o.obj & !OBJ_SHIP_BIT)
            .is_some_and(|b| b.star == s.star && !b.hyper)
    {
        tree.clear();
    }
}

/// Пираты и база перед походом: шаг в конце дерева
/// суток пирата (у обоих видов), перед «нет приказа → полёт». Доминион-база звезды (вид 12) в обычном космосе принимает
/// пирата, у неё задана звезда
/// перелёта, в звезде нет боя, а других пиратов владельца 7 в звезде (не в гипере, без напарника, без скрипта, не
/// пристыкованных к базе) ≥ 3 — посадка на неё поверх любого приказа, не абсолютная; форсаж, если `N + путь + 1 > день
/// перелёта`. Затем у той же базы: приказа нет или «в точку», а в звезду летит в гипере похищенный кланом — полёт в точку
/// базы, не абсолютный. Тяг нет.
fn board_base(v: &View, s: &Ship, patch: &mut Patch, tree: &mut Tree) {
    let Some(star) = v.w.stars.get(&s.star) else {
        return;
    };
    let Some(b) = v
        .ship(star.ai.dominion)
        .filter(|b| b.star == s.star && kind_of(b) == 12 && v.in_space(b))
    else {
        return;
    };
    let accepts = !b.ai.no_landing
        && b.ai.enemy != s.id
        && s.ai.enemy != b.id
        && super::military::admits(b, s);
    if accepts && b.ai.station_fly_to.0 != 0 && !star.ai.battle {
        let others = v
            .ships_in(s.star)
            .iter()
            .filter_map(|id| v.ship(*id))
            .filter(|x| {
                x.id != s.id
                    && kind_of(x) == 3
                    && x.owner == OWNER_PIRATES
                    && x.ai.partner == 0
                    && x.docked != Some(b.id)
                    && !super::stay::under_script(v, x)
            })
            .count();
        if others >= v.w.rules.balance.raider.boarding {
            tree.set(Goal::Dock(b.id), false);
            let late = i64::from(v.w.day) + super::afterburner::order_days(v, s, &tree.cur) + 1
                > i64::from(b.ai.station_fly_to.1);
            if late {
                super::afterburner::call(v, s, tree, patch);
            }
        }
    }
    if matches!(tree.kind(), OrderKind::None | OrderKind::Fly)
        && v.w
            .ships
            .values()
            .any(|x| x.star == s.star && x.hyper && x.ai.kidnapped)
    {
        tree.set(Goal::Fly((b.x, b.y)), false);
    }
}

/// Посадка или прыжок «абсолютно».
fn land_abs(tree: &mut Tree, e: Entry, here: StarId) {
    tree.set(e.goal(here), true);
}

/// «Ближайшая цель» пирата — только в повторе приказа лидера: отсчёт — от
/// текущей посадки или прыжка, новая цель строго ближе; планеты звезды (клану — своего владельца, как в «годится»),
/// потом станции, куда можно сесть; звёзды — если лучшая цель не планета и не станция. Тяг нет.
fn nearest_target(v: &View, s: &Ship, tree: &Tree) -> Option<Goal> {
    let me = (s.x, s.y);
    let speed = v.w.day_speed(s);
    let mut best = match tree.kind() {
        OrderKind::Land | OrderKind::Jump | OrderKind::Hole => {
            super::afterburner::order_days(v, s, &tree.cur)
        }
        _ => v.w.rules.balance.ranger.distance,
    };
    let mut goal = None;
    for p in v.planets_of(s.star) {
        let fits = p.owner == OWNER_PIRATES || (!is_clan(s) && coalition(p.owner));
        let t = turns(crate::path::dist(me, v.planet_pos(p)), speed);
        if fits && t < best {
            (best, goal) = (t, Some(Goal::Land(p.id)));
        }
    }
    for x in super::military::stations(v, s, |_| true) {
        let t = turns(crate::path::dist(me, (x.x, x.y)), speed);
        if t < best {
            (best, goal) = (t, Some(Goal::Dock(x.id)));
        }
    }
    if goal.is_some() || tree.kind() == OrderKind::Land {
        return goal;
    }
    super::ranger::nearest_star(v, s, speed, best, false)
}

/// Пират с напарником — лидером-рейнджером: `true` — сутки
/// кончены. Приказ пирата «абсолютный» — кончены сразу; иначе повтор приказа лидера ([`repeat_partner`]): сделан —
/// кончены, не сделан — дальше обычное дерево, вместе с выбором врага. Тяг нет.
fn with_partner(v: &View, s: &Ship, patch: &mut Patch, tree: &mut Tree) -> bool {
    let Some(p) = v
        .ship(s.ai.partner)
        .filter(|p| s.ai.partner != 0 && p.id != s.id)
    else {
        return false;
    };
    if (tree.absolute && !tree.empty()) || repeat_partner(v, s, p, tree) {
        patch.tag = "пират:напарник";
        return true;
    }
    false
}

/// Повтор приказа лидера `p` пиратом, при
/// неабсолютном приказе самого пирата; `true` — сделан. Планета лидера годна независимому — любая не доминаторская,
/// клановому — владельца 7. Лидер уже в другой звезде — прыжок только в коалиционную звезду без своей фракции; звезда,
/// куда он прыгает, годная лишь по топливу, повтор кончает.
fn repeat_partner(v: &View, s: &Ship, p: &Ship, tree: &mut Tree) -> bool {
    use super::relation::coalition_star;
    let rates = &v.w.rules.balance.ranger;
    // Лидер в тюрьме: читается срок, у игрока он всегда 0.
    if p.ai.prison != 0 && p.player.is_none() && !p.human {
        return false;
    }
    let fits = |planet: PlanetId| {
        v.w.planets.get(&planet).is_some_and(|x| {
            if is_clan(s) {
                x.owner == OWNER_PIRATES
            } else {
                x.owner != OWNER_DOMINATORS
            }
        })
    };
    let open = |id: ShipId| {
        super::military::stations(v, s, |_| true)
            .iter()
            .any(|x| x.id == id)
    };
    let full = v.tank_full(s);
    if p.star != s.star || p.hyper {
        // Обе проверки — по точному расстоянию между звёздами.
        let fuel = |z: StarId| v.half_tank_reaches(s, z);
        let go = |z: StarId| coalition_star(v, z) && z != s.star && (v.jump_reaches(s, z) || full);
        let z = p.order.obj;
        let to = if p.order.kind == OrderKind::Jump && (coalition_star(v, z) || fuel(z)) {
            z
        } else {
            p.star
        };
        if go(to) {
            tree.set(Goal::Jump(to), true);
        }
        return go(to);
    }
    if let Some(planet) = p.planet {
        if fits(planet) {
            tree.set(Goal::Land(planet), true);
        }
        return fits(planet);
    }
    if let Some(host) = p.docked {
        let ok = open(host);
        if ok {
            tree.set(Goal::Dock(host), false);
        }
        return ok;
    }
    let follows = tree.kind() == OrderKind::Follow && tree.cur.obj == p.id;
    let days = super::afterburner::order_days(v, p, &p.order);
    let obj = p.order.obj;
    match p.order.kind {
        OrderKind::Jump if days < rates.repeat_travel => {
            tree.set(Goal::Jump(obj), false);
            return true;
        }
        // Лидер прыгает нескоро, а бак пирата не полон — «ближайшая цель» с её началом (лидер прыгает в коалиционную
        // звезду — прыжок туда же); повтор считается не сделанным.
        OrderKind::Jump if !full => {
            if coalition_star(v, obj) {
                tree.set(Goal::Jump(obj), false);
            } else if let Some(g) = nearest_target(v, s, tree) {
                tree.set(g, false);
            }
            return false;
        }
        OrderKind::Land if days < rates.repeat_travel => {
            let host = obj & !OBJ_SHIP_BIT;
            if obj & OBJ_SHIP_BIT != 0 {
                if open(host) {
                    tree.set(Goal::Dock(host), follows || !full);
                    return true;
                }
            } else if fits(obj) {
                tree.set(Goal::Land(obj), !full);
                return true;
            }
        }
        // И когда лидер следует за самим пиратом: следование за собой.
        OrderKind::Follow if days < rates.repeat_follow => {
            tree.set(Goal::Follow(obj, 0), false);
            return true;
        }
        _ => {}
    }
    if !follows {
        tree.set(Goal::Follow(p.id, 0), false);
    }
    true
}

/// Страх клана: корпус `< 15 %` и `< 100`, или `< 65`.
fn clan_afraid(v: &View, s: &Ship) -> bool {
    super::fear::clan_pirate(v, s)
}

/// Ближайшая станция в положении 6…8 (`PB`, `CB`), которая принимает кланового пирата.
fn nearest_station(v: &View, s: &Ship) -> Option<ShipId> {
    super::military::nearest_station(v, s, |k| (6..=8).contains(&k))
}

/// Первая по списку звезды станция, которая принимает независимого пирата.
fn first_station(v: &View, s: &Ship) -> Option<ShipId> {
    (super::military::stations(v, s, |_| true).first()).map(|x| x.id)
}

fn clan(v: &View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch, tree: &mut Tree) {
    let raider = &v.w.rules.balance.raider;
    let here = s.star;
    drop_dead_follow(v, s, tree);
    drop_gone_dock(v, s, tree);
    let queue = local_queue(v, s, |p| p.owner == s.owner);
    patch.planet_queue = Some(queue.clone());
    // Пересчёты страха клана: в общей части суток и в дереве — с одним входом,
    // третий — после выбора врага и погони. Каждый со страхом делит давление набега пополам, кроме страха «нет годного
    // оружия при враге в звезде». У отпущенного кодом состояния первый уже прошёл до суток скрипта.
    let mut fear = clan_afraid(v, s);
    let halves = !super::fear::disarmed(v, s);
    let halved;
    let s = if fear && halves && s.ai.pressure != 0.0 {
        let mut c = s.clone();
        c.ai.pressure *= if patch.released { 0.5 } else { 0.25 };
        patch.pressure = Some(c.ai.pressure);
        halved = c;
        &halved
    } else {
        s
    };

    // Выбор врага: первое после подготовки дня, без проверки приказа.
    let mut enemy = (s.ai.enemy != 0).then_some(s.ai.enemy);
    if v.armed(s) && !enemy_ok(v, s, true) {
        enemy = clan_pick(v, s, rng);
        patch.enemy = Some(enemy.unwrap_or(0));
    } else if s.ai.enemy != 0 && !enemy_ok(v, s, true) {
        enemy = None;
    }
    let pursuit_enemy = enemy.filter(|_| enemy_ok_for(v, s, enemy));
    pursue(v, s, tree, patch, rng, pursuit_enemy, raider.pursuit);
    // Третий пересчёт видит уже нового врага.
    let picked;
    let me = if let Some(e) = patch.enemy.filter(|&e| e != s.ai.enemy) {
        let mut c = s.clone();
        c.ai.enemy = e;
        picked = c;
        &picked
    } else {
        s
    };
    fear = clan_afraid(v, me);
    if fear && !super::fear::disarmed(v, me) {
        let p = patch.pressure.unwrap_or(s.ai.pressure);
        if p != 0.0 {
            patch.pressure = Some(p * 0.5);
        }
    }

    patch.in_fear = Some(fear);
    // Отступление из системы: прыжок держится, посадка на базу рядом или прыжок — сутки кончены.
    if retreat(v, s, rng, patch, tree, fear, enemy) {
        patch.tag = "clan:отступление";
        return;
    }

    let pirate_star =
        v.w.stars
            .get(&here)
            .is_some_and(|st| st.ai.control[0] == SIDE_PIRATES);
    if fear && pirate_star {
        patch.tag = "clan:страх";
        if !matches!(tree.kind(), OrderKind::Land | OrderKind::Jump) && !tree.absolute {
            if let Some(e) = nearest_in_queue(v, s, &queue) {
                land_abs(tree, e, here);
            } else if let Some(st) = nearest_station(v, s) {
                tree.set(Goal::Dock(st), true);
            } else {
                pursue(v, me, tree, patch, rng, pursuit_enemy, raider.pursuit);
            }
        }
        // Страх в пиратской звезде: форсаж, если приказ — посадка или прыжок; иначе ещё
        // одна погоня. Пропускается только п. 5, пп. 6–12 идут как обычно.
        if matches!(tree.kind(), OrderKind::Land | OrderKind::Jump) {
            super::afterburner::call(v, s, tree, patch);
        } else {
            pursue(v, me, tree, patch, rng, pursuit_enemy, raider.pursuit);
        }
    }
    let fled = fear && pirate_star;

    // Обычный путь: предметы в радиусе крюка — в список подбора.
    let mut list = if fled {
        s.ai.pickups.clone()
    } else {
        pickup_list(v, s)
    };
    if !fled {
        patch.pickups = Some(list.clone());
        // Есть напарник — повтор его приказа; сделан или свой приказ «абсолютный» — сутки кончены.
        if with_partner(v, s, patch, tree) {
            return;
        }
    }

    // Повреждён и приказа нет — случайная планета очереди, не «абсолютно».
    if !fled {
        patch.tag = if tree.empty() {
            "clan:пусто"
        } else {
            "clan:с приказом"
        };
    }
    if v.damaged(s) && tree.empty() && !queue.is_empty() {
        patch.tag = "clan:ремонт";
        let i = rng.int(0, queue.len() as i32 - 1) as usize;
        tree.set(queue[i].goal(here), false);
    }

    // Приказа нет — сбор предметов; не дал — посадка на ближайшую при нехватке места, иначе 20 %-я.
    if tree.empty() {
        collect_into(v, s, tree, raider.pickup, Collector::Pirate, &mut list);
        patch.pickups = Some(list.clone());
        if tree.empty() {
            let need_room = desired_free(v, s, true) > free_space(s);
            if need_room {
                if let Some(e) = nearest_in_queue(v, s, &queue) {
                    land_abs(tree, e, here);
                }
            } else if rng.int(1, 10) <= raider.clan
                && let Some(e) = nearest_in_queue(v, s, &queue)
            {
                land_abs(tree, e, here);
            }
        }
    }

    // Приказ — полёт, а список подбора пуст: 30 % суток сбор заново.
    if tree.kind() == OrderKind::Fly && list.is_empty() && rng.int(1, 10) <= raider.collect {
        collect_into(v, s, tree, raider.pickup, Collector::Pirate, &mut list);
        patch.pickups = Some(list.clone());
    }

    // Приказа нет: 20 % — ближайшая станция пиратской стороны.
    if tree.empty()
        && rng.int(1, 10) <= raider.last
        && let Some(st) = nearest_station(v, s)
    {
        tree.set(Goal::Dock(st), true);
    }

    // Приказа нет: «случайный враг» тянет из генератора, враг запоминается на завтра. Прежний забывается, даже если
    // нового нет.
    if tree.empty() {
        patch.enemy = Some(clan_random_enemy(v, s, rng, patch).unwrap_or(0));
    }

    // Пираты и база перед походом: посадка на базу, полёт к её точке.
    board_base(v, s, patch, tree);

    // Приказа нет: патруль по орбите первой планеты, угол — последняя тяга суток.
    if tree.empty() {
        patch.tag = "clan:патруль";
        tree.set(Goal::Fly(orbit_point(v, here, rng)), false);
    }
}

/// Враг годен для погони: в этой звезде.
fn enemy_ok_for(v: &View, s: &Ship, enemy: Option<ShipId>) -> bool {
    enemy
        .and_then(|id| v.ship(id))
        .is_some_and(|e| e.star == s.star && e.id != s.id)
}

/// База `CB`, пришедшая походом, рядом: первая по списку звезды станция вида 12, которая не
/// доминион этой звезды, в обычном космосе, принимает пирата, у неё нет звезды перелёта или она эта.
fn dominion_near(v: &View, s: &Ship) -> Option<ShipId> {
    let star = v.w.stars.get(&s.star)?;
    v.ships_in(s.star)
        .iter()
        .filter_map(|id| v.ship(*id))
        .find(|x| {
            kind_of(x) == 12
                && star.ai.dominion != x.id
                && v.in_space(x)
                && x.ai.enemy != s.id
                && s.ai.enemy != x.id
                && !x.ai.no_landing
                && super::military::admits(x, s)
                && (x.ai.station_fly_to.0 == 0 || x.ai.station_fly_to.0 == s.star)
        })
        .map(|x| x.id)
}

/// Враг преследует: следует за этим кораблём и до него не больше 2 суток пути.
fn chased(v: &View, s: &Ship, enemy: Option<ShipId>) -> bool {
    enemy.and_then(|id| v.ship(id)).is_some_and(|e| {
        e.order.kind == OrderKind::Follow
            && e.order.obj == s.id
            && super::afterburner::order_days(v, e, &e.order) <= v.w.rules.balance.raider.chased
    })
}

/// «Отступление из системы»: `true` — сутки корабля
/// кончены (прыжок держится, посадка на базу `CB` рядом или прыжок в звезду по углу). Вне созвездия 20; проверяет пират с
/// владельцем 7 (вне пиратской звезды `K ×0,25`), пират с владельцем-расой — только во враждебной звезде при базе рядом.
/// `K = (100 + S(−15, 15, зерно + id)) · 0,02`: враг не преследует — ×0,5; базы рядом нет — ×`remap(давление; 0 → 1,
/// 15 → 0,1)`; страх вне пиратской звезды — ×1,4. Условие `|C − 2,5·D| · K ≥ P` (к `P` — пираты 7, 8, летящие в эту
/// звезду, ×0,75, если у корабля есть «из звезды») или без оружия вне пиратской звезды. Звезда — по списку расстояний,
/// пока не дальше прыжка с топливом: наименьший угол «пеленг на звезду − пеленг корабля» среди пиратских; в страхе при
/// `2·K·P < |C − D|` тяга `I[0, 9] < 5` — среди любых. Звезды нет — шаг не сработал. Форсаж — только «срочно» (страх и
/// враг преследует), у посадки на базу — и при опоздании к её вылету.
fn retreat(
    v: &View,
    s: &Ship,
    rng: &mut ShipRng,
    patch: &mut Patch,
    tree: &mut Tree,
    fear: bool,
    enemy: Option<ShipId>,
) -> bool {
    let raider = &v.w.rules.balance.raider;
    let here = s.star;
    let Some(star) = v.w.stars.get(&here) else {
        return false;
    };
    if star.ai.constellation == FORBIDDEN_CONSTELLATION {
        return false;
    }
    let pirate_star = star.ai.control[0] == SIDE_PIRATES && !star.ai.faction;
    let hostile = star.ai.control[0] == SIDE_DOMINATORS || star.ai.faction;
    let base = if pirate_star {
        None
    } else {
        dominion_near(v, s)
    };
    let z = s.seed.wrapping_add(s.id);
    let mut k = (100.0 + f64::from(-raider.scatter + (z % (2 * raider.scatter as u32 + 1)) as i32))
        * raider.sensitivity;
    let chasing = chased(v, s, enemy);
    if !chasing {
        k *= raider.quiet;
    }
    if base.is_none() {
        let pressure = patch.pressure.unwrap_or(s.ai.pressure);
        k *= crate::econ::remap(pressure, 0.0, raider.pressure, 1.0, raider.pressed);
    }
    if fear && !pirate_star {
        k *= raider.fear;
    }
    if s.owner == OWNER_PIRATES {
        if !pirate_star {
            k *= raider.foreign;
        }
    } else if !(hostile && base.is_some()) {
        return false;
    }
    let (c, d, mut p) = super::forces::star_forces_day(v, here);
    if s.from_star != 0 {
        let avg = v.avg_strength.max(1.0);
        for x in v.w.ships.values().filter(|x| x.star == here) {
            if x.id != s.id
                && matches!(
                    x.ai.standing,
                    super::relation::ST_ACTIVE_PIRATE | super::relation::ST_MIL_PIRATE
                )
                && x.order.kind == OrderKind::Jump
                && x.order.obj == here
            {
                p += (super::power::strength(v, x) / avg)
                    .clamp(raider.weight_min, raider.weight_max)
                    * v.w.rules.balance.pirate.retreat;
            }
        }
    }
    if !((c - raider.enemy * d).abs() * k >= p || (!v.armed_ready(s) && !pirate_star)) {
        return false;
    }
    let urgent = fear && chasing;
    if tree.kind() == OrderKind::Jump {
        if urgent {
            super::afterburner::call(v, s, tree, patch);
        }
        return true;
    }
    if let Some(b) = base {
        tree.set(Goal::Dock(b), false);
        let late = v.ship(b).is_some_and(|x| {
            i64::from(v.w.day) + super::afterburner::order_days(v, s, &tree.cur) + 1
                > i64::from(x.ai.station_fly_to.1)
        });
        if urgent || late {
            super::afterburner::call(v, s, tree, patch);
        }
        return true;
    }
    let reach = v.jump_radius(s);
    let hs = (star.x, star.y);
    let bearing = crate::path::dir((0.0, 0.0), (s.x, s.y));
    // Наименьший угол и звезда: любая и пиратская.
    let mut any: Option<(f64, StarId)> = None;
    let mut pir: Option<(f64, StarId)> = None;
    for &t in v.stars_by_dist(here).iter().skip(1) {
        if v.dist_round(here, t) > reach {
            break;
        }
        let Some(ts) = v.w.stars.get(&t) else {
            continue;
        };
        let b = crate::path::dir(hs, (ts.x, ts.y));
        let a = ((b - bearing + 540.0).rem_euclid(360.0) - 180.0).abs();
        if any.is_none_or(|x| a < x.0) {
            any = Some((a, t));
        }
        if ts.ai.control[0] == SIDE_PIRATES && !ts.ai.faction && pir.is_none_or(|x| a < x.0) {
            pir = Some((a, t));
        }
    }
    let mut pick = pir.map(|x| x.1);
    if fear && raider.danger * k * p < (c - d).abs() && rng.int(0, 9) < raider.escape {
        pick = any.map(|x| x.1);
    }
    let Some(t) = pick else {
        return false;
    };
    if !(tree.kind() == OrderKind::Jump && tree.cur.obj == t) {
        tree.set(Goal::Jump(t), false);
    }
    if urgent {
        super::afterburner::call(v, s, tree, patch);
    }
    true
}

fn independent(v: &mut View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch, tree: &mut Tree) {
    let raider = &v.w.rules.balance.raider;
    let here = s.star;
    // Страх; цикл угроз может сменить врага — дальше решение видит нового.
    // Два пересчёта страха за сутки и давление набега.
    let (fear0, changed, pressure) = super::fear::independent_pirate_day(v, s, patch);
    patch.in_fear = Some(fear0);
    let renewed;
    let s = if changed.is_some() || pressure != s.ai.pressure {
        let mut c = s.clone();
        if let Some(e) = changed {
            patch.enemy = Some(e);
            c.ai.enemy = e;
        }
        if pressure != s.ai.pressure {
            patch.pressure = Some(pressure);
            c.ai.pressure = pressure;
        }
        renewed = c;
        &renewed
    } else {
        s
    };
    drop_dead_follow(v, s, tree);
    drop_gone_dock(v, s, tree);
    // Отступление из системы стоит до сбора предметов и выбора врага.
    let enemy0 = (s.ai.enemy != 0).then_some(s.ai.enemy);
    if retreat(v, s, rng, patch, tree, fear0, enemy0) {
        patch.tag = "нез:отступление";
        return;
    }
    // Подвид 1…3 с владельцем не 7: очередь — планеты его владельца в этой звезде.
    let odd = s.look.pirate_kind != 0;
    let queue = if odd {
        local_queue(v, s, |p| p.owner == s.owner)
    } else {
        pirate_queue(v, s)
    };
    patch.planet_queue = Some(queue.clone());
    let fear = fear0;

    if fear {
        patch.tag = "нез:страх";
        // Шаг страха — только если приказ не посадка, не прыжок и не «абсолютный»: иначе
        // приказ остаётся и тяг нет (пират 785, сутки 301…304 `regress_menu_A`, держит прыжок и включает форсаж).
        if !matches!(tree.kind(), OrderKind::Land | OrderKind::Jump) && !tree.absolute {
            // Станция при `U > 0,8` — первая по списку звезды; нет такой — приказ не меняется.
            if rng.unit() > raider.solo
                && let Some(st) = first_station(v, s)
            {
                tree.set(Goal::Dock(st), true);
            }
            // Приказ не посадка: «бегство» при `U > 0,66` (при непустой очереди ещё одна тяга: последняя планета
            // при `U > 0,9` или полном баке), иначе ближайшая планета очереди.
            if tree.kind() != OrderKind::Land {
                let far = rng.unit() > raider.queue
                    && !queue.is_empty()
                    && (rng.unit() > raider.fuel || v.tank_full(s));
                let e = if far {
                    queue.last().copied()
                } else {
                    nearest_in_queue(v, s, &queue)
                };
                if let Some(e) = e {
                    land_abs(tree, e, here);
                }
            }
            // Сброс груза: приказ теперь посадка или прыжок — то же правило, что у торговца.
            if matches!(tree.kind(), OrderKind::Land | OrderKind::Jump) {
                super::trader::fear_dump(v, s, &tree.cur, rng, patch);
            }
        }
        // После бегства: форсаж, если приказ — посадка или прыжок.
        super::afterburner::call_if_fleeing(v, s, tree, patch);
    }
    let mut list = if fear {
        s.ai.pickups.clone()
    } else {
        pickup_list(v, s)
    };
    if !fear {
        patch.pickups = Some(list.clone());
        // Есть напарник — повтор его приказа, как у клана; в страхе напарник не учитывается.
        if with_partner(v, s, patch, tree) {
            return;
        }
    }

    // Сбор предметов — каждый день при любом приказе.
    if !fear {
        patch.tag = "нез:сбор";
    }
    let got = if fear {
        false
    } else {
        let got = collect_into(v, s, tree, raider.pickup, Collector::Pirate, &mut list);
        patch.pickups = Some(list.clone());
        got
    };

    if !fear && !got && desired_free(v, s, odd) > free_space(s) {
        // Станция — первая по списку звезды, на которую можно сесть, как в шаге страха. Нет такой
        // — приказ не меняется: к планете — только при `U ≤ 0,8`.
        if rng.unit() > v.w.rules.balance.pirate.station {
            if let Some(st) = first_station(v, s) {
                tree.set(Goal::Dock(st), true);
            }
        } else if let Some(e) = nearest_in_queue(v, s, &queue) {
            land_abs(tree, e, here);
        }
    }

    // Враг сидит на планете, а мы летим к нему: 20 % — приказ снимается. В страхе броска нет.
    if !fear && v.chases_landed(&tree.cur, s.ai.enemy) && rng.unit() < raider.chance {
        tree.clear();
    }

    // Приказ не «абсолютный», сбор ложь (или страх и приказа нет): выбор врага и погоня.
    // Для выбора нужен надетый крюк, исправность и техника не смотрятся.
    let can_pick = v.hook_on(s);
    // Корабль после повтора суток внутри перемирия: прерванный ход идёт дальше с ним.
    let mut again = None;
    if (!tree.absolute || tree.empty()) && !got && (!fear || tree.empty()) {
        let mut enemy = (s.ai.enemy != 0).then_some(s.ai.enemy);
        patch.tag = "нез:погоня";
        let hunt = (!odd && can_pick && v.armed(s) && !enemy_ok(v, s, false))
            .then(|| guarded_prey(v, s))
            .flatten();
        if odd {
            // Выбор врага решает подвид: по-клановому — без крюка и вымогательства, прежний враг забывается
            // после трёх суток стоянки.
            if v.armed(s) && !enemy_ok(v, s, true) {
                patch.tag = "нез:выбор клана";
                enemy = clan_pick(v, s, rng);
                patch.enemy = Some(enemy.unwrap_or(0));
            } else if !enemy_ok(v, s, true) {
                enemy = None;
            }
        } else if let Some(g) = hunt {
            // Охраняемый игроком корабль — враг до обычного выбора, без тяг и вымогательства.
            patch.tag = "нез:охраняемый";
            enemy = Some(g);
            patch.enemy = Some(g);
            super::aim_at(v, s, g, rng, patch);
        } else if can_pick && v.armed(s) && !enemy_ok(v, s, false) {
            patch.tag = "нез:выбор";
            let (found, quick) = independent_pick(v, s, rng);
            let prev = enemy;
            enemy = found;
            if let Some(f) = found.and_then(|id| v.ship(id)).cloned() {
                // Вымогательство при выборе врага: согласие — враг прежний; за груз ещё
                // полёт к цели, за деньги приказ прежний, а следовавший за целью решает сутки заново.
                // Ранний выход упрощённой ветви (Шанс > 0,5) — «тяг нет, вымогательства нет».
                // Враг — игрок: оклик, ответ — команда суток, погоня идёт (Ч-56).
                // С врага с ограничением цели 6 при выборе не вымогают ([`extort::at_pick`]).
                let mut paid = false;
                let ask = !quick && extort::at_pick(&f);
                if f.player.is_some() {
                    if ask {
                        extort::demand(v, s, &f, rng, patch);
                    }
                } else if ask
                    && let Some(x) = extort::attempt(v, s, &f, rng, extort::next_id(v, patch))
                {
                    if x.paid {
                        paid = true;
                        enemy = prev.filter(|&e| e != x.target);
                        let prev = enemy.unwrap_or(0);
                        again = super::picked_paid(v, s, x, prev, (rng, patch, tree));
                    } else {
                        patch.extortions.push(x);
                    }
                }
                // Враг найден обходом, а не ранним выходом, и не откупился — цели орудий заново.
                if !quick && !paid {
                    super::aim_at(v, s, f.id, rng, patch);
                }
            } else {
                enemy = prev;
            }
            if let Some(e) = enemy {
                patch.enemy = Some(e);
            }
        }
        let s = again.as_ref().unwrap_or(s);
        let pursuit = enemy.filter(|_| enemy_ok_for(v, s, enemy));
        pursue(v, s, tree, patch, rng, pursuit, raider.pursuit);
    }

    let s = again.as_ref().unwrap_or(s);
    // Приказа нет и страха нет — «прыжок на бой рядом» (без тяг), не «абсолютно».
    if tree.empty()
        && !fear
        && let Some(z) = battle_near(v, s)
    {
        patch.tag = "нез:бой рядом";
        tree.set(Goal::Jump(z), false);
    }
    // Приказа нет и страха нет — «сервисная» планета: первая запись очереди или случайная; посадка не «абсолютная».
    if tree.empty() && !fear && !queue.is_empty() {
        // У подвида 1…3 — всегда случайная, без проверок и без `U`.
        let first = !odd && (!v.tank_full(s) || v.damaged(s) || rng.unit() < raider.priority);
        let e = if first {
            queue[0]
        } else {
            queue[rng.int(0, queue.len() as i32 - 1) as usize]
        };
        tree.set(e.goal(here), false);
    }
    // Пираты и база перед походом: посадка на базу, полёт к её точке — всегда после «сервисной» планеты.
    board_base(v, s, patch, tree);
    // Приказа нет — свободный полёт: радиус и угол.
    if tree.empty() {
        patch.tag = "нез:свободный";
        tree.set(Goal::Fly(free_flight_point(v, here, rng)), false);
    }
}
