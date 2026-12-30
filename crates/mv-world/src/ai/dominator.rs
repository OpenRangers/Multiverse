//! Доминаторы: погоня за любым чужим кораблём звезды, ремонт посадкой на свою планету, патруль
//! по орбите первой планеты; боссы — особые приказы; эскорт Клигов Бертора; миссия
//! Келлера — в `keller`.

use super::queue::*;
use super::rng::ShipRng;
use super::tree::Tree;
use super::view::*;
use super::{Act, Patch};
use crate::model::*;
use crate::path::dist;

/// Серия босса `id` — его место среди трёх: 0 Блазер, 1 Келлер, 2 Террон; не босс — `None`.
pub(super) fn boss_series(w: &World, id: ShipId) -> Option<usize> {
    w.ai.bosses.iter().position(|&b| b == id && id != 0)
}

/// Игрок в звезде `star`: корабль числится за ней, где бы он ни
/// был, — летящий сюда гипером тоже. В партии — любой из игроков.
fn player_in(w: &World, star: StarId) -> bool {
    w.ships.in_star(star).any(|s| w.is_player_ship(s))
}

/// Ремонт и заправка босса `s` серии `series` — первый шаг его собственной логики, после общей части суток (дроид, бак и
/// износ смотрят ещё не чиненного), где бы он ни был: в космосе, на планете, у корабля, в гипере. `true` — снаряжение изменилось.
pub(super) fn service(w: &World, s: &mut Ship, series: usize) -> bool {
    use crate::speed::{HULL, TANK};
    let cfg = &w.rules.balance.invader;
    let present = player_in(w, s.star);
    let own = series == 0
        && w.stars
            .get(&s.star)
            .is_some_and(|st| st.ai.quest_counts.dominators == w.ships.ids_in(s.star).len());
    // Блазер при игроке не чинится и не заправляется вовсе.
    let works = !present || series != 0;
    let mut changed = false;
    let on_planet = s.planet.is_some();
    let gear = &mut *s.gear;
    for it in gear.equipment.iter_mut().chain(&mut gear.artifacts) {
        if it.kind == HULL {
            if !it.installed {
                continue;
            }
            let hp = it.hp;
            if (on_planet && works) || (own && !present) {
                it.hp = it.size;
            } else if !present {
                let part = if series == 1 {
                    cfg.keller_hull
                } else {
                    cfg.boss_hull
                };
                it.hp = it.hp.max(it.size / part);
            }
            changed |= hp != it.hp;
        } else if works {
            if it.broken || it.condition < cfg.worn {
                changed = true;
                it.broken = false;
                it.condition = 100.;
            }
            if it.kind == TANK && it.installed {
                changed |= it.fuel != u32::from(it.cap);
                it.fuel = u32::from(it.cap);
            }
        }
    }
    changed
}

/// [`service`] корабля мира — при записи итога его суток и у босса в гипере.
pub(super) fn service_boss(w: &mut World, id: ShipId) {
    let Some((series, mut s)) = boss_series(w, id).zip(w.ships.get(&id).cloned()) else {
        return;
    };
    if service(w, &mut s, series) {
        w.ships.insert(id, s);
        w.refresh_ship_measures(id);
    }
}

/// Миссия Келлера: после ремонта, до вторжений; на планете и у корабля — тоже.
pub(super) fn mission(v: &View, rng: &mut ShipRng, patch: &mut Patch) {
    if let Some((t, attack)) = super::keller::launch(v, rng) {
        patch.keller = Some((1, t));
        patch.keller_attack = attack.then_some(t);
    }
}

/// Вторжения серии босса `s` на его месте обхода: только сам босс и в обычном космосе. Тяги — его
/// генератор и генератор галактики; отправка — при записи итога, решающие позже видят её сразу.
fn invade(v: &View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch) {
    if v.invasions
        && let Some(series) = boss_series(v.w, s.id)
    {
        patch.invasion = super::galaxy::plan_invasions(v, series, rng);
    }
}

/// Босс без скорости: дерева нет, а миссия и вторжения идут.
pub(super) fn standing(v: &View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch) {
    match boss_series(v.w, s.id) {
        Some(0) if v.w.boss_turn(6) != 0 => return,
        Some(2) if v.w.terron_phase() != 0 => return,
        Some(1) => mission(v, rng, patch),
        _ => {}
    }
    invade(v, s, rng, patch);
}

/// Враг доминатора годен: в этой звезде, не дальше дневного пробега, в космосе. Севший на планету и
/// пристыкованный годны, пока не простояли там двое суток подряд.
pub(crate) fn enemy_valid(v: &View, s: &Ship, series: u8) -> bool {
    let Some(e) = v.ship(s.ai.enemy).filter(|_| s.ai.enemy != 0) else {
        return false;
    };
    e.star == s.star
        && !e.hyper
        && e.id != s.id
        && (!same_series(e, series) || v.w.own_script_faction(s.id))
        && s.speed * s.speed >= (e.x - s.x).powi(2) + (e.y - s.y).powi(2)
        && (v.in_space(e) || e.ai.days_docked < v.w.rules.balance.invader.dock)
}

/// Выбор врага «ближе чаще»: по одной тяге `F[0,3; 3]` на каждый подходящий корабль звезды в порядке списка, кроме
/// доминаторов своей серии (без «особой» позиции скрипта); станции берутся, только если корабль ещё не выбран или
/// выбранный — тоже станция. Игрок, на кого действует маскировка, пропускается без тяги; проверка до тяги может раскрыть
/// серию — раскрытия дописываются в `reveals`. Доминатор со своей фракцией скрипта щадит только корабли той же фракции: серия и маскировка игрока не проверяются.
pub fn pick_enemy(
    v: &View,
    s: &Ship,
    series: u8,
    rng: &mut ShipRng,
    reveals: &mut Vec<crate::cloak::Reveal>,
) -> Option<ShipId> {
    let invader = &v.w.rules.balance.invader;
    let me = (s.x, s.y);
    let own = v.w.own_faction_text(s.id);
    let mut enemy: Option<(ShipId, bool)> = None;
    let mut best = invader.limit;
    for &id in v.ships_in(s.star) {
        let Some(e) = v.ship(id) else { continue };
        if e.id == s.id || !v.in_space(e) {
            continue;
        }
        let player = v.w.is_player_ship(e);
        let friend = match own {
            Some(_) => !player && v.w.own_faction_text(e.id) == own,
            None => same_series(e, series),
        };
        if friend {
            continue;
        }
        let station = e.is_fixed();
        if station && enemy.is_some_and(|(_, st)| !st) {
            continue;
        }
        if player && own.is_none() {
            let (cloaked, rev) = crate::cloak::on_dominator(v.w, e, s, reveals);
            reveals.extend(rev);
            if cloaked {
                continue;
            }
        }
        let d = dist(me, (e.x, e.y));
        let f = rng.real(invader.noise_min, invader.noise_max);
        if f * best > d {
            enemy = Some((id, station));
            best = d;
        }
    }
    enemy.map(|(id, _)| id)
}

/// Доминатор серии `series` без «особой» позиции скрипта.
fn same_series(e: &Ship, series: u8) -> bool {
    e.look.label == LABEL_DOMINATOR
        && e.ai.standing != super::relation::ST_SPECIAL
        && e.look.dominator.is_some_and(|(_, s)| s == series)
}

pub fn decide(v: &View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch) -> Act {
    let (kind, series) = s.look.dominator.unwrap_or((1, 0));
    if kind == 0 {
        return boss(v, s, series, rng, patch);
    }
    // Цели орудий — первым делом: маскировку игрока первым проверяет этот проход.
    super::aim(v, s, rng, patch);
    // «Гатрикс матрица»: после выбора целей — только полёт к случайной точке патруля, и сбор у
    // Террона под ней не идёт. На решение «Бертора» программы не влияют.
    if kind != 6 && crate::dom_program::program_on(s) == Some(8) {
        return Act::Set(Goal::Fly(patrol_point(v, s.star, rng)));
    }
    if let Some(act) = to_terron(v, s, kind, series) {
        return act;
    }
    let mut tree = Tree::new(s);
    let reached = run(v, s, kind, series, rng, patch, &mut tree);
    let (mut act, abs) = tree.finish();
    patch.absolute = abs;
    // Эскорт Бертора: в конце решения, если ветки дошли до конца и приказ — не прыжок.
    let final_kind = match act {
        Act::Set(g) => g.order().kind,
        Act::Keep => s.order.kind,
        Act::Clear => OrderKind::None,
    };
    if kind == 6 && reached && final_kind != OrderKind::Jump {
        let n = escort_due(v, s, rng);
        if n > 0 {
            patch.escort = vec![0; n];
            act = Act::Clear;
        }
    }
    act
}

/// Сколько Клигов создаёт Бертор: `e` — кораблей с ним напарником в его звезде и в звезде, откуда он
/// прилетел; тяга `I[0, 10]`; при значении не меньше `5 − e` — `5 − e` (при `e ≥ 5` — 0, тяга всё равно есть).
fn escort_due(v: &View, s: &Ship, rng: &mut ShipRng) -> usize {
    let invader = &v.w.rules.balance.invader;
    let e =
        v.w.ships
            .values()
            .filter(|x| x.ai.partner == s.id && x.id != s.id)
            .filter(|x| x.star == s.star || (s.from_star != 0 && x.star == s.from_star))
            .count();
    let x = rng.int(0, invader.roll) as usize;
    let need = invader.guards.saturating_sub(e);
    if need == 0 || x < need { 0 } else { need }
}

/// Клиги эскорта Бертора `bertor` с зернами `seeds` (уже вытянуты из генератора галактики): вид 7, серия
/// Бертора (в чужой звезде — с заменой на Келлера, [`World::newborn_series`]), создаются как доминатор в звезде
/// Бертора; напарник — Бертор, положение — его, пристыкован к нему; приказ «взлёт» к точке `(Trunc(x + sin a·400),
/// Trunc(y − cos a·400))`, `a = ((зерно Бертора + зерно Клига)·N mod 2³²) mod 361`, курс — на неё. Счётчик звезды «дней
/// без порождения» эскорт не меняет.
pub(crate) fn escort(w: &mut World, bertor: ShipId, seeds: &[u32]) {
    let Some(b) = w.ships.get(&bertor).cloned() else {
        return;
    };
    let series = b.look.dominator.map_or(0, |d| d.1);
    let keep = w.stars.get(&b.star).map(|st| st.days_without_birth);
    for &seed in seeds {
        let mut s = w.spawn_dominator(b.star, seed, 7, series);
        let a = f64::from(b.seed.wrapping_add(s.seed).wrapping_mul(w.day) % 361).to_radians();
        let pt = (
            (b.x + a.sin() * w.rules.balance.invader.radius).trunc(),
            (b.y - a.cos() * w.rules.balance.invader.radius).trunc(),
        );
        (s.x, s.y, s.docked, s.ai.partner) = (b.x, b.y, Some(bertor), bertor);
        s.angle = (pt.0 - b.x)
            .atan2(-(pt.1 - b.y))
            .to_degrees()
            .rem_euclid(360.0);
        s.order = Order {
            kind: OrderKind::TakeOff,
            state: 0,
            obj: 0,
            x: pt.0,
            y: pt.1,
        };
        w.add_to_star(s);
    }
    if let (Some(d), Some(st)) = (keep, w.stars.get_mut(&b.star)) {
        st.days_without_birth = d;
    }
}

pub(crate) fn kamikaze(v: &View, s: &Ship, e: &Ship) -> bool {
    let cfg = &v.w.rules.balance.invader;
    v.hull_points(e).is_some_and(|(_, hp)| hp > 0)
        && (s.afterburner
            || (dist((s.x, s.y), (e.x, e.y)) <= cfg.kamikaze_reach * s.speed
                && super::power::chance(v, s, e) <= cfg.kamikaze_chance))
}

/// Ветки обычного доминатора; `false` — решение кончилось раньше (переселение Бертора, прыжок за напарником,
/// абсолютное следование или близкий прыжок).
fn run(
    v: &View,
    s: &Ship,
    kind: u8,
    series: u8,
    rng: &mut ShipRng,
    patch: &mut Patch,
    tree: &mut Tree,
) -> bool {
    let invader = &v.w.rules.balance.invader;
    let star = s.star;

    // Следование за кораблём, который не враг и сам не летит и не прыгает, снимается.
    if tree.kind() == OrderKind::Follow {
        let keep = v.ship(s.order.obj).is_some_and(|t| {
            t.star == star
                && !t.hyper
                && (t.id == s.ai.enemy || matches!(t.order.kind, OrderKind::Fly | OrderKind::Jump))
        });
        if !keep {
            tree.clear();
        }
    }

    // Напарник: в другой звезде — прыжок «абсолютно» за ним; в обычном космосе с приказом
    // прыжка, до точки которого не больше 3 ходов, — следование за ним, режим 0, «абсолютно».
    if let Some(p) = v
        .ship(s.ai.partner)
        .filter(|p| s.ai.partner != 0 && p.id != s.id)
    {
        if p.star != star {
            tree.set(Goal::Jump(p.star), true);
            return false;
        }
        if v.in_space(p)
            && p.order.kind == OrderKind::Jump
            && turns(dist((p.x, p.y), (p.order.x, p.order.y)), p.speed) <= invader.approach
        {
            tree.set(Goal::Follow(p.id, 0), true);
        }
    }

    let absolute_to_ship = tree.absolute && tree.kind() == OrderKind::Follow;
    let far_enough = match tree.kind() {
        OrderKind::Jump => turns(dist((s.x, s.y), (s.order.x, s.order.y)), s.speed) >= invader.jump,
        _ => true,
    };
    if absolute_to_ship || !far_enough {
        return false;
    }

    patch.afterburner = Some(false);
    // Враг: прежний, пока годен, иначе выбор; погоня заново каждый день.
    let enemy = daily_enemy(v, s, series, rng, patch);
    if tree.kind() == OrderKind::Follow {
        tree.clear();
    }
    if let Some(e) = enemy
        .and_then(|id| v.ship(id))
        .filter(|e| e.star == star && !e.hyper)
    {
        if v.in_space(e) {
            let dive = kind == 7 && kamikaze(v, s, e);
            tree.set(Goal::Follow(e.id, if dive { 3 } else { 1 }), false);
            patch.afterburner = Some(dive && super::afterburner::available(v, s));
        } else if let Some(p) = e.planet.and_then(|p| v.w.planets.get(&p)) {
            // К врагу на планете — полёт; к пристыкованному погоня ничего не выдаёт, идут обычные ветки.
            tree.set(Goal::Fly(p.pos_at(0.0)), false);
        }
    }

    // Очередь доминатора: планеты доминаторов, в звезде исследования Келлера — любая обитаемая.
    let keller = super::keller::keller_id(v.w).and_then(|id| v.ship(id));
    let research = keller.is_some() && research_star(v.w) == Some(star);
    let land = |rng: &mut ShipRng, tree: &mut Tree| {
        let q = local_queue(v, star, |p| p.owner == OWNER_DOMINATORS || research);
        if !q.is_empty() {
            let i = rng.int(0, q.len() as i32 - 1) as usize;
            tree.set(q[i].goal(star), false);
        }
    };
    // Повреждён и приказа нет — посадка на случайную планету очереди.
    if tree.empty() && v.damaged(s) {
        land(rng, tree);
    }
    // Посадка в звезде исследования Келлера и полёт к самому Келлеру — по броску `I[0, 99]` на каждое. Где
    // Келлер, посадке не важно, а полёту нужен он в обычном космосе этой звезды. Звезду исследования ставит только
    // скрипт: в обычной партии её нет — свита миссии при Келлере в гипере не бросает. У обычного
    // доминатора со своей фракцией скрипта этот бросок впустую, «Бертор» садится.
    if tree.empty()
        && research
        && rng.int(0, 99) < invader.escort_chance
        && (kind == 6 || !v.w.own_script_faction(s.id))
    {
        land(rng, tree);
    }
    if tree.empty()
        && let Some(k) = keller.filter(|k| k.id != s.id && k.star == star && v.in_space(k))
        && rng.int(0, 99) < invader.escort_chance
    {
        tree.set(Goal::Fly((k.x, k.y)), false);
    }

    if kind == 6
        && (tree.empty() || tree.kind() == OrderKind::Fly)
        && let Some(star_to) = berthor_move(v, s, series, rng, &mut patch.reveals)
    {
        tree.set(Goal::Jump(star_to), true);
        return false;
    }

    if kind != 6
        && (tree.empty() || tree.kind() == OrderKind::Fly)
        && let Some(b) = leader(v, s, series, &mut patch.reveals).and_then(|id| v.ship(id))
        && dist((b.x, b.y), (0.0, 0.0)) > (invader.lead * b.speed).min(invader.follow * s.speed)
    {
        tree.set(Goal::Follow(b.id, 1), false);
    }

    if tree.empty() {
        tree.set(Goal::Fly(patrol_point(v, star, rng)), false);
    }
    true
}

fn leader(
    v: &View,
    s: &Ship,
    series: u8,
    reveals: &mut Vec<crate::cloak::Reveal>,
) -> Option<ShipId> {
    let mut players = vec![];
    let mut berts = vec![];
    for e in v.ships_in(s.star).iter().filter_map(|id| v.ship(*id)) {
        if e.id == s.id || !v.in_space(e) {
            continue;
        }
        if v.w.is_player_ship(e) {
            let (hidden, rev) = crate::cloak::on_dominator(v.w, e, s, reveals);
            reveals.extend(rev);
            if hidden && e.look.chameleon && e.look.chameleon_kind == 6 {
                players.push(e.id);
            }
        } else if e.look.label == LABEL_DOMINATOR && e.look.dominator == Some((6, series)) {
            berts.push(e.id);
        }
    }
    if berts.contains(&s.ai.partner) {
        return Some(s.ai.partner);
    }
    let n = players.len() + berts.len();
    if n == 0 {
        return None;
    }
    let seed = v.w.stars.get(&s.star).map_or(0, |st| st.seed as u32);
    players
        .into_iter()
        .chain(berts)
        .nth(s.seed.wrapping_add(seed) as usize % n)
}

/// Патруль по орбите или у края карты при избытке хлама.
/// Угол берётся до проверки, обе тяги обязательны даже на чистой звезде.
pub fn patrol_point(v: &View, star: StarId, rng: &mut ShipRng) -> crate::path::Pt {
    let invader = &v.w.rules.balance.invader;
    let angle = rng.int(0, 359);
    let radius = if rng.int(0, invader.patrol) == 0
        && let Some(st) = v.w.stars.get(&star)
        && st.items.len() as f64 > invader.junk * v.w.junk_t()
    {
        v.w.map_diameter(st) / 2.0
    } else {
        v.planets_of(star).first().map_or(0.0, |p| p.orbit_r)
    };
    single_polar(angle, radius)
}

fn single_polar(angle: i32, radius: f64) -> crate::path::Pt {
    let r = f64::from((f64::from(angle) * crate::path::PI_GAME / 180.0) as f32);
    (
        f64::from((r.sin() * radius) as f32),
        f64::from((-r.cos() * radius) as f32),
    )
}

/// «Звезда исследования Келлера»: шестое число поля 54, его ставит только скрипт
/// (`KellerNewResearch`); 0 — нет. Звезда цели миссии (`keller_star`) — другое.
fn research_star(w: &World) -> Option<StarId> {
    StarId::try_from(w.boss_turn(5)).ok().filter(|&t| t != 0)
}

/// Округление сложности до восьмых долей: `round(сложность / 8)`.
fn difficulty_step(v: &View) -> i64 {
    (f64::from(v.w.effective_level()) / 8.0).round_ties_even() as i64
}

/// Переселение Бертора: звезда — не звезда исследования Келлера
/// (или Келлера нет), `(день + зерно) mod (200 − 20·round(сложность/8)) = 0`; не созвездие 20; в звезде в обычном
/// космосе нет не-доминаторов (игрок под действующей маскировкой — не мешает, проверка может раскрыть серию) и
/// доминаторов другой серии, а доминаторов видов 1…5 — не меньше двух. Кандидаты — звёзды созвездия по порядку: не эта,
/// не под защитой скрипта, доминаторов ≥ 6, без Келлера, Террона и Блазера в обычном космосе, под доминаторами этой
/// серии, без боя и своей фракции; больше двух — без звезды прихода. Выбор `I[0, n − 1]`; кандидатов нет — тяги нет.
fn berthor_move(
    v: &View,
    s: &Ship,
    series: u8,
    rng: &mut ShipRng,
    reveals: &mut Vec<crate::cloak::Reveal>,
) -> Option<StarId> {
    let invader = &v.w.rules.balance.invader;
    let keller = super::keller::keller_id(v.w).is_some();
    if keller && research_star(v.w) == Some(s.star) {
        return None;
    }
    let interval = invader.interval - invader.step * difficulty_step(v);
    if interval <= 0 || (i64::from(v.day()) + i64::from(s.seed)) % interval != 0 {
        return None;
    }
    let cons = v.w.stars.get(&s.star)?.ai.constellation;
    if cons == FORBIDDEN_CONSTELLATION {
        return None;
    }
    let mut escort = 0;
    for x in v.ships_in(s.star).iter().filter_map(|id| v.ship(*id)) {
        if x.id == s.id || !v.in_space(x) {
            continue;
        }
        if x.look.label != LABEL_DOMINATOR {
            if v.w.is_player_ship(x) {
                let (cloaked, rev) = crate::cloak::on_dominator(v.w, x, s, reveals);
                reveals.extend(rev);
                if cloaked {
                    continue;
                }
            }
            return None;
        }
        match x.look.dominator {
            Some((k, c)) if c == series => {
                if (1..=5).contains(&k) {
                    escort += 1;
                }
            }
            _ => return None,
        }
    }
    if escort < invader.escort {
        return None;
    }
    let boss_here = |t: StarId| {
        v.w.ai
            .bosses
            .iter()
            .filter(|&&b| b != 0)
            .filter_map(|b| v.ship(*b))
            .any(|b| b.star == t && v.in_space(b))
    };
    let mut cands: Vec<StarId> = v
        .star_ids
        .iter()
        .copied()
        .filter(|&t| {
            let st = &v.w.stars[&t];
            t != s.star
                && st.ai.constellation == cons
                && !v.w.star_protected(t)
                && v.count_dominators(t) >= invader.garrison
                && !boss_here(t)
                && st.ai.control[0] == SIDE_DOMINATORS
                && st.ai.control[2] == series
                && !st.ai.battle
                && !st.ai.faction
        })
        .collect();
    if cands.len() > invader.options {
        cands.retain(|&t| t != s.from_star);
    }
    if cands.is_empty() {
        return None;
    }
    Some(cands[rng.int(0, cands.len() as i32 - 1) as usize])
}

/// Террон дошёл до звезды: обычные доминаторы серии
/// Террон в космосе (и Клиги) без своей фракции скрипта и Берторы серии (без этой проверки) прыгают в звезду Террона, а
/// в ней садятся на него. Сам он в это время стоит в гипере своей звезды — этого не смотрят. Приказы не «абсолютные».
fn to_terron(v: &View, s: &Ship, kind: u8, series: u8) -> Option<Act> {
    if series != 2 || !(1..=7).contains(&kind) || v.w.terron_phase() != 2 {
        return None;
    }
    if s.planet.is_some() || s.docked.is_some() || (kind != 6 && v.w.own_script_faction(s.id)) {
        return None;
    }
    let id = v.w.ai.bosses[2];
    let t = v.w.ships.get(&id).filter(|_| id != 0)?;
    Some(Act::Set(if t.star == s.star {
        Goal::Dock(id)
    } else {
        Goal::Jump(t.star)
    }))
}

/// Порог усиленной звезды по расстоянию от родного созвездия.
fn retreat_threshold(w: &World, target: u32) -> f64 {
    let invader = &w.rules.balance.invader;
    let home = crate::scripts::script_player(w)
        .and_then(|id| w.ships.get(&id))
        .and_then(|s| w.planets.get(&s.ai.home))
        .and_then(|p| w.stars.get(&p.star))
        .map(|st| st.ai.constellation);
    let Some(home) = home else {
        return invader.remote;
    };
    let mut reached = std::collections::BTreeSet::from([home]);
    for threshold in [invader.near, invader.second, invader.third] {
        let mut next = reached.clone();
        for c in &w.ai.constellations {
            if reached.contains(&c.id) {
                next.extend(&c.neighbors);
            }
        }
        if next.contains(&target) {
            return threshold;
        }
        reached = next;
    }
    invader.remote
}

pub(super) fn retreat_stars(v: &View, s: &Ship, series: u8) -> Vec<StarId> {
    let mut stars: Vec<_> = v
        .star_ids
        .iter()
        .copied()
        .filter(|&t| {
            let st = &v.w.stars[&t];
            let count = st.ai.quest_counts.dominators;
            if t == s.star
                || count < v.w.rules.balance.invader.few
                || st.ai.constellation == FORBIDDEN_CONSTELLATION
                || st.ai.battle
                || st.ai.faction
                || st.ai.control[0] != SIDE_DOMINATORS
                || st.ai.control[2] != series
                || v.w.star_protected(t)
                || v.w.ai.bosses[1..]
                    .iter()
                    .filter(|&&id| id != 0)
                    .filter_map(|&id| v.ship(id))
                    .any(|b| b.star == t && v.in_space(b))
            {
                return false;
            }
            count >= v.w.rules.balance.invader.many
                || v.ships_in(t)
                    .iter()
                    .filter_map(|&id| v.ship(id))
                    .filter(|x| {
                        x.look.label == LABEL_DOMINATOR
                            && v.in_space(x)
                            && !v.w.ai.bosses.contains(&x.id)
                    })
                    .map(|x| super::progress::strength_share(v, x))
                    .sum::<f64>()
                    >= retreat_threshold(v.w, st.ai.constellation)
        })
        .collect();
    if stars.len() > v.w.rules.balance.invader.paths && stars.first() != Some(&s.from_star) {
        stars.retain(|&t| t != s.from_star);
    }
    stars
}

fn daily_enemy(
    v: &View,
    s: &Ship,
    series: u8,
    rng: &mut ShipRng,
    patch: &mut Patch,
) -> Option<ShipId> {
    if enemy_valid(v, s, series) {
        return Some(s.ai.enemy);
    }
    if !v.armed(s) {
        return None;
    }
    let enemy = pick_enemy(v, s, series, rng, &mut patch.reveals);
    patch.enemy = Some(enemy.unwrap_or(0));
    enemy
}

/// Погоня Блазера: враг в космосе — следование, на планете — полёт к ней, пристыкован — приказа нет.
fn chase(v: &View, e: &Ship) -> Option<Goal> {
    if v.in_space(e) {
        return Some(Goal::Follow(e.id, 1));
    }
    let p = v.w.planets.get(&e.planet?)?;
    Some(Goal::Fly(p.pos_at(0.0)))
}

/// Блазер: с планетой посадки — только летит на неё; раз в несколько суток и при беде
/// отступает в усиленную звезду серии; без приказа — патруль; не отступает, а игрок в звезде — погоня за врагом.
/// Боссы, уже после ремонта ([`service`]); вторжения серии — здесь же, у Келлера после миссии. Террон летит в (0, 0), а пока «идёт к звезде» (`[3]` поля 54) — в (−100, −100); Блазер при беде или раз в несколько суток отступает в
/// усиленную звезду серии, без приказа — патруль; Келлер решает о миссии, уходит в дыру
/// миссии, без приказа кружит у дыры.
fn boss(v: &View, s: &Ship, series: u8, rng: &mut ShipRng, patch: &mut Patch) -> Act {
    let invader = &v.w.rules.balance.invader;
    let star = s.star;
    let cur = s.order;
    let player_here = || player_in(v.w, star);
    match series {
        2 if v.w.terron_phase() > 0 => Act::Set(Goal::Fly((-invader.offset, -invader.offset))),
        2 => {
            invade(v, s, rng, patch);
            super::aim(v, s, rng, patch);
            if player_here() {
                daily_enemy(v, s, series, rng, patch);
            }
            Act::Set(Goal::Fly((0.0, 0.0)))
        }
        0 => {
            let land = u32::try_from(v.w.boss_turn(6)).unwrap_or(0);
            if land != 0 {
                return Act::Set(Goal::Land(land));
            }
            invade(v, s, rng, patch);
            let retreat = |rng: &mut ShipRng| {
                let strong = retreat_stars(v, s, series);
                (!strong.is_empty()).then(|| strong[rng.int(0, strong.len() as i32 - 1) as usize])
            };
            let mut act = Act::Keep;
            if !s.ai.absolute {
                let modulo = (invader.period - difficulty_step(v)).max(1);
                let periodic = s.ai.no_player_days > invader.alone
                    && (i64::from(v.day()) + i64::from(s.seed)) % modulo == 0
                    && v.w.stars[&star].ai.quest_counts.dominators >= 1;
                if periodic && let Some(t) = retreat(rng) {
                    patch.absolute = true;
                    act = Act::Set(Goal::Jump(t));
                } else if matches!(cur.kind, OrderKind::None | OrderKind::Fly) {
                    // Тяги патруля уже сделаны, даже если далее придётся отступить.
                    act = Act::Set(Goal::Fly(patrol_point(v, star, rng)));
                }
            }
            // Цели орудий — после отступления и патруля, до выбора врага, где бы ни был игрок.
            super::aim(v, s, rng, patch);
            if v.hull_points(s)
                .is_some_and(|(w, hp)| i64::from(hp) * i64::from(invader.hurt) <= i64::from(w))
            {
                if cur.kind == OrderKind::Jump || matches!(act, Act::Set(Goal::Jump(_))) {
                    return act;
                }
                if let Some(t) = retreat(rng) {
                    patch.absolute = true;
                    return Act::Set(Goal::Jump(t));
                }
            }
            if player_here() {
                let enemy = daily_enemy(v, s, series, rng, patch);
                if s.ai.script_absolute == 0 {
                    if let Some(g) = enemy.and_then(|id| v.ship(id)).and_then(|e| chase(v, e)) {
                        patch.absolute = false;
                        return Act::Set(g);
                    }
                    // Снимается только прежнее следование: начатое сегодня отступление остаётся.
                    if cur.kind == OrderKind::Follow && act == Act::Keep {
                        return Act::Clear;
                    }
                }
            }
            act
        }
        _ => {
            mission(v, rng, patch);
            invade(v, s, rng, patch);
            if let Some((h, at)) = super::keller::hole_to_leave(v, s) {
                patch.keller = Some((4, v.w.ai.keller_star));
                return Act::Set(Goal::Hole(h, at));
            }
            if cur.kind != OrderKind::None {
                return Act::Keep;
            }
            // Кружит у дыры миссии своей звезды: угол `I[0, 359]`, затем радиус
            // `I[100, 150]`; нет дыры вида 4 — приказа нет.
            let Some(h) = super::keller::mission_hole(v.w, star) else {
                return Act::Keep;
            };
            let c = h.point(h.side_in(star));
            let a = rng.int(0, 359);
            let r = rng.int(invader.range_min, invader.range_max);
            let p = crate::path::polar(f64::from(a), f64::from(r));
            Act::Set(Goal::Fly((c.0 + p.0, c.1 + p.1)))
        }
    }
}
