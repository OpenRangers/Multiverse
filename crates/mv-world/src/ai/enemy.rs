//! Выбор врага и погоня: независимые пираты, клан, рейнджеры; общая погоня.
//!
//! Враг хранится в корабле между сутками; новый выбирается, только если прежнего нет, он в другой звезде
//! или (клан, военные) сидит на планете или в доке больше трёх суток. Погоня выдаётся заново каждый день.

use super::Patch;
use super::power::{accepts_ransom, chance, hull_percent, strength};
use super::queue::Goal;
use super::relation::{
    ST_ACTIVE_COALITION, ST_DOMINATOR, ST_MIL_COALITION, ST_MIL_PIRATE, relation,
};
use super::rng::ShipRng;
use super::tree::Tree;
use super::view::*;
use crate::model::*;
use crate::path::dist;

pub fn enemy_ok(v: &View, s: &Ship, sticky_dock: bool) -> bool {
    if s.ai.enemy != 0 && v.ship(s.ai.enemy).is_none() {
        return !v.w.packed_drone(s.ai.enemy);
    }
    let Some(e) = v.ship(s.ai.enemy).filter(|_| s.ai.enemy != 0) else {
        return false;
    };
    if e.star != s.star || e.id == s.id {
        return false;
    }
    !(sticky_dock
        && (e.planet.is_some() || e.docked.is_some())
        && e.ai.days_docked > v.w.rules.balance.opponent.docked)
}

/// Корабль мирно стоящей станции (положение 5…8) — не цель.
fn peaceful_station(x: &Ship) -> bool {
    (6..=13).contains(&kind_of(x)) && (5..=8).contains(&x.ai.standing)
}

fn truce_between(a: &Ship, b: &Ship) -> bool {
    a.ai.truce_with(b.id) || b.ai.truce_with(a.id)
}

/// Охраняемый игроком корабль — враг до обычного выбора: первый по порядку слотов, который
/// в звезде корабля `s`, в обычном космосе, не он сам, не корабль его перемирия и не корабль скрипта. Тяг нет. Зовут
/// независимый пират (с крюком и годным оружием) и рейнджер с карьерой «пират», когда годного врага нет.
pub fn guarded_prey(v: &View, s: &Ship) -> Option<ShipId> {
    v.guarded().find(|&g| {
        v.ship(g).is_some_and(|x| {
            x.id != s.id
                && x.star == s.star
                && v.in_space(x)
                && !truce_between(s, x)
                && !v.w.script_bound(x)
        })
    })
}

/// Выбор врага клана: кандидат — отношение ниже 10 или «похищен»; по одной тяге `F[0,3; 3]`
/// на кандидата, берётся тот, у кого `F · лучшее_расстояние > расстояние`. Нет кандидатов — врага нет.
pub fn clan_pick(v: &View, s: &Ship, rng: &mut ShipRng) -> Option<ShipId> {
    let opponent = &v.w.rules.balance.opponent;
    let me = (s.x, s.y);
    let mut enemy = None;
    let mut best = opponent.limit;
    for &id in v.ships_in(s.star) {
        let Some(x) = v.ship(id) else { continue };
        if x.id == s.id || !v.in_space(x) || truce_between(s, x) || peaceful_station(x) {
            continue;
        }
        if !(relation(v, s, x) < opponent.hostile || x.ai.kidnapped) {
            continue;
        }
        let f = rng.real(opponent.noise_min, opponent.noise_max);
        let d = dist(me, (x.x, x.y));
        if f * best > d {
            enemy = Some(x.id);
            best = d;
        }
    }
    enemy
}

/// «Случайный враг» клана: тянет из генератора по кораблям звезды; враг запоминается на
/// завтра. Возвращает выбранного.
pub fn clan_random_enemy(
    v: &View,
    s: &Ship,
    rng: &mut ShipRng,
    patch: &mut Patch,
) -> Option<ShipId> {
    let opponent = &v.w.rules.balance.opponent;
    let pirates =
        v.w.ships
            .in_star(s.star)
            .filter(|x| {
                x.owner == OWNER_PIRATES
                    && x.ai.standing != super::relation::ST_SPECIAL
                    && (kind_of(x) == 3 || v.w.is_player_ship(x))
            })
            .count() as f64;
    let ratio = v.coalition_stars as f64 / ((v.pirate_stars as f64) - 1.0).max(1.0);
    let mut aggression = crate::speed::lerp_clamped(
        ratio,
        opponent.ratio,
        opponent.high_aggro,
        1.0,
        -opponent.low_aggro,
    )
    .round_ties_even() as i32;
    let limit =
        crate::speed::lerp_clamped(pirates, opponent.clan_low, 0.0, opponent.clan_high, 100.0)
            * (1.0 + s.ai.pressure * opponent.pressure);
    if f64::from(rng.int(1, 100)) < limit {
        aggression = 100;
    }
    let me = (s.x, s.y);
    let mut enemy = None;
    let mut best = opponent.limit;
    for &id in v.ships_in(s.star) {
        let Some(x) = v.ship(id) else { continue };
        // «Перемирие» — только поле самого пирата: обратное не мешает.
        if x.id == s.id
            || !v.in_space(x)
            || s.ai.truce_with(x.id)
            || (6..=13).contains(&kind_of(x))
            || kind_of(x) == 5
            || matches!(x.ai.target_limit, 1 | 2 | 3 | 5)
            || accepts_ransom(v, s, x)
        {
            continue;
        }
        let rel = relation(v, s, x);
        let mut ok = true;
        for (step, add) in [
            (opponent.excellent, -1),
            (opponent.good, opponent.good_add),
            (opponent.normal, opponent.normal_add),
            (opponent.poor, opponent.poor_add),
        ] {
            if rel >= step {
                let t = rng.int(1, 100);
                if t > aggression + add {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        if kind_of(x) == 3 || x.human || x.player.is_some() || x.owner == OWNER_PIRATES {
            // Пират, игрок и любой корабль пиратов: раса и пиратское звание. Тяга — только при своём
            // условии и пока прошли прежние.
            let over = i32::from(x.ai.pirate_rank) - i32::from(s.ai.pirate_rank);
            let passed = [
                (
                    x.owner == OWNER_PIRATES && x.race == s.race,
                    opponent.same_race,
                ),
                (over > 0, opponent.senior),
                (over > 1, opponent.senior),
                (over > 2, opponent.senior),
                (x.ai.pirate_rank == 7, opponent.baron),
            ]
            .into_iter()
            .all(|(applies, limit)| !applies || rng.int(1, 100) <= limit);
            if !passed {
                continue;
            }
        }
        let f = rng.real(opponent.noise_min, opponent.noise_max);
        let d = dist(me, (x.x, x.y));
        if f * best > d {
            enemy = Some(x.id);
            best = d;
        }
    }
    if enemy.is_none() {
        patch.pressure =
            Some(s.ai.pressure + f64::from(aggression.max(0)) * opponent.pressure_step);
    }
    enemy
}

/// Прочность корпуса больше 70 %.
fn sturdy(v: &View, x: &Ship) -> bool {
    hull_percent(v, x) > v.w.rules.balance.opponent.sturdy
}

/// Выбор врага торговца, лайнера, дипломата; страх проверяет вызывающий. Нужны
/// годное орудие и звезда не под коалицией или со своей фракцией; прежний враг в этой звезде остаётся, если он не
/// доминатор и не корабль своей фракции (положения 0 и 9) — тех торговец выбирает заново каждые сутки. Сравнивается
/// только звезда: ушедший в гипер держится, пока числится в этой. Ссылка на корабль, которого уже нет в мире, тоже
/// держится, а упакованный дрон — нет: он «в другой звезде» (оба — как в [`enemy_ok`]). Обход с первого: первый с `Шанс > порог страха владельца`, иначе последний подходящий;
/// `None` — враг не меняется. Тяг нет.
pub(crate) fn trader_pick(v: &View, s: &Ship) -> Option<ShipId> {
    let hostile = |x: &Ship| matches!(x.ai.standing, 0 | 9);
    let kept = s.ai.enemy != 0
        && match v.ship(s.ai.enemy) {
            Some(e) => e.star == s.star && !hostile(e),
            None => !v.w.packed_drone(s.ai.enemy),
        };
    if !v.armed(s)
        || kept
        || v.w
            .stars
            .get(&s.star)
            .is_some_and(|st| !st.ai.faction && st.ai.control[0] == SIDE_COALITION)
    {
        return None;
    }
    let threshold = super::power::fear_threshold_with(&v.w.rules.balance.factors, s.owner);
    let mut last = None;
    for x in v.ships_in(s.star).iter().filter_map(|id| v.ship(*id)) {
        if x.id == s.id || !v.in_space(x) || !hostile(x) {
            continue;
        }
        last = Some(x.id);
        if chance(v, s, x) > threshold {
            break;
        }
    }
    last
}

/// Находится ли корабль в группе освобождения звезды.
fn in_group(v: &View, id: ShipId) -> bool {
    v.group_of(id).is_some()
}

fn target_chance(base: f64, guarded: bool, simplified: bool, factor: f64) -> f64 {
    if guarded && !simplified {
        base * factor
    } else {
        base
    }
}

/// Выбор врага независимого пирата. `Some(x)` — найденный, `None` — не найден (тогда остаётся
/// прежний); второе — ранний выход упрощённой ветви (Шанс > 0,5): «тяг нет, вымогательства нет».
pub fn independent_pick(v: &View, s: &Ship, rng: &mut ShipRng) -> (Option<ShipId>, bool) {
    let opponent = &v.w.rules.balance.opponent;
    let me = (s.x, s.y);
    let Some(star) = v.w.stars.get(&s.star) else {
        return (None, false);
    };
    let simplified = star.ai.control[0] == SIDE_DOMINATORS
        || star.ai.faction
        || (star.ai.control[0] == SIDE_PIRATES && s.owner == OWNER_PIRATES && v.coalition_lives());
    // Множитель против игрока — по «балансу», не по «пиратам».
    let k_player = v.w.rules.balance.difficulty.event(v.w.ai.difficulty[7]);
    let avg = v.avg_strength;
    let mut best = 0.0;
    let mut priority = false;
    let mut enemy: Option<ShipId> = None;
    let power = strength(v, s);
    for &id in v.ships_in(s.star) {
        let Some(x) = v.ship(id) else { continue };
        if x.id == s.id
            || matches!(x.ai.target_limit, 1 | 2 | 3 | 5)
            || !v.in_space(x)
            || truce_between(s, x)
            || in_group(v, x.id)
            || kind_of(x) == 5
            || v.is_kill_target(x.id)
        {
            // Цель уничтожения игрока — до тяги `I[0, 30]`, тяга не тратится.
            continue;
        }
        if (6..=13).contains(&kind_of(x))
            && (s.owner != OWNER_PIRATES || !star.ai.battle || (5..=8).contains(&x.ai.standing))
        {
            // Станция: мирная или без боя — не цель.
            if s.owner != OWNER_PIRATES || !star.ai.battle {
                continue;
            }
            if (5..=8).contains(&x.ai.standing) {
                continue;
            }
        }
        // Приоритетная цель — ограничение 6, только в обычной ветви: первая вытесняет найденных без тяг и
        // проверок, лучший Шанс — её Шанс без множителей; дальше сравниваем только такие, не тратя тяги на прочих. В
        // упрощённой ветви `priority` не ставится, и корабль с 6 проверяется как все.
        if priority && x.ai.target_limit != 6 {
            continue;
        }
        // Охраняемый игроком: в обычной ветви Шанс против него ×5, «далеко прыгает» не проверяется.
        let guarded = v.is_guarded(x.id);
        let base = chance(v, s, x);
        if !simplified && !priority && x.ai.target_limit == 6 {
            priority = true;
            enemy = Some(x.id);
            best = base;
            continue;
        }
        let ch = target_chance(base, guarded, simplified, opponent.guard);
        if simplified {
            let ordinary = (1..=4).contains(&kind_of(x));
            if !ordinary || (s.owner == OWNER_PIRATES && x.owner != OWNER_PIRATES) {
                if ch > opponent.priority {
                    return (Some(x.id), true);
                }
                enemy = Some(x.id);
            }
            continue;
        }
        let t = rng.int(0, opponent.relation_roll);
        if t + opponent.friend < relation(v, s, x) && !x.ai.kidnapped {
            continue;
        }
        let mut ch = ch;
        if x.human || x.player.is_some() {
            if f64::from(v.day()) < opponent.grace / k_player + opponent.grace_base {
                continue;
            }
            let t = rng.int(0, 100);
            if f64::from(t) * k_player < opponent.player {
                continue;
            }
            ch *= k_player;
        }
        if ch < opponent.chance && avg > 0.0 && power / avg < opponent.power {
            continue;
        }
        if kind_of(x) == 1 {
            // Старший статус цели, а не предпочтение, выпавшее ей при создании.
            let pirate_career = super::progress::main_career(x) == crate::rank::PIRATE;
            if ch
                < if pirate_career {
                    opponent.pirate_career
                } else {
                    opponent.other_career
                }
            {
                continue;
            }
        }
        if kind_of(x) == 3 && ch < opponent.pirate {
            continue;
        }
        // Игрока, как и охраняемого, «далеко прыгает» не отсеивает.
        if !(guarded || x.human || x.player.is_some())
            && x.order.kind == OrderKind::Jump
            && dist(me, (x.x, x.y)) >= opponent.jump * s.speed
        {
            continue;
        }
        if ch > best {
            best = ch;
            enemy = Some(x.id);
        }
        if x.human || x.player.is_some() {
            break;
        }
    }
    (enemy, false)
}

/// Погоня за врагом: прежнее следование снимается; враг в космосе той же звезды — следование за
/// ним (режим 1), а если он не по силам — просьба о помощи (п. 3; тяги из `rng`): согласие хоть одного делает
/// следование абсолютным; на планете или в доке — полёт в его положение при Шансе выше порога и крепких корпусах, а
/// враг-NPC в тюрьме планеты при тех же порогах сбрасывается вместе с приказом. Пороги не пройдены — ничего не меняется.
pub fn pursue(
    v: &View,
    s: &Ship,
    tree: &mut Tree,
    patch: &mut Patch,
    rng: &mut ShipRng,
    enemy: Option<ShipId>,
    threshold: f64,
) {
    pursue_or_retreat(v, s, tree, patch, rng, enemy, threshold, |_| None);
}

/// Погоня с отходом военного к флагману: `retreat(враг)` — флагман, за которым
/// следовать в режиме 0 вместо врага (у врага в космосе); просьба о помощи — в обоих случаях.
#[allow(clippy::too_many_arguments)]
pub fn pursue_or_retreat(
    v: &View,
    s: &Ship,
    tree: &mut Tree,
    patch: &mut Patch,
    rng: &mut ShipRng,
    enemy: Option<ShipId>,
    threshold: f64,
    retreat: impl FnOnce(&Ship) -> Option<ShipId>,
) {
    if tree.kind() == OrderKind::Follow {
        tree.clear();
    }
    let Some(e) = enemy.and_then(|id| v.ship(id)) else {
        return;
    };
    if e.star != s.star || e.hyper || e.id == s.id {
        return;
    }
    if v.in_space(e) {
        let goal = match retreat(e) {
            Some(f) => Goal::Follow(f, 0),
            None => Goal::Follow(e.id, 1),
        };
        tree.set(goal, false);
        if chance(v, s, e) < super::help::pursuit_limit(v, s) {
            let got = super::help::ask(v, s, e, rng, patch);
            if !got.is_empty() {
                match super::help::hero_joins(v, s, e.id, patch) {
                    Some(true) => tree.clear(),
                    Some(false) => {}
                    None => tree.set(goal, true),
                }
                patch.helpers.extend(got);
            }
        }
        return;
    }
    let ch = chance(v, s, e);
    let ok_hull = threshold < 1.0 || (sturdy(v, s) && sturdy(v, e));
    if ch > threshold && ok_hull {
        // Здесь читается прямо срок тюрьмы: у игрока он всегда 0, сидящего игрока ждут у его
        // планеты. У станции проверки тюрьмы нет.
        if e.planet.is_some()
            && matches!(kind_of(e), 1 | 3)
            && !(e.human || e.player.is_some())
            && e.ai.prison > 0
        {
            patch.enemy = Some(0);
            tree.clear();
            return;
        }
        let pos = match (e.planet, e.docked) {
            (Some(p), _) => v.w.planets.get(&p).map(|p| p.pos_at(0.0)),
            (None, Some(h)) => v.ship(h).map(|h| (h.x, h.y)),
            _ => None,
        };
        if let Some(p) = pos {
            tree.set(Goal::Fly(p), false);
        }
    }
}

/// Выбор врага рейнджера. Тяги: `U` по доминаторам слабее лучшего и `I`/`U` по пиратской
/// карьере.
pub fn ranger_pick(v: &View, s: &Ship, rng: &mut ShipRng) -> Option<ShipId> {
    let opponent = &v.w.rules.balance.opponent;
    let mut best = 0.0;
    let mut enemy: Option<ShipId> = None;
    let avg = v.max_strength;
    let power = strength(v, s);
    let pirate_career = s.ai.preference == 1;
    let mut priority = false;
    let want = v
        .hull_points(s)
        .map_or(0, |h| (f64::from(h.0) * opponent.hull_factor) as i32)
        + opponent.hull_base;
    let room = super::items::free_space(s) >= want && v.hook_on(s);
    let in_battle = v.w.stars.get(&s.star).is_some_and(|st| st.ai.battle);
    for &id in v.ships_in(s.star) {
        let Some(x) = v.ship(id) else { continue };
        let woman_pair = crate::ship_talk::female(s) && crate::ship_talk::female(x);
        // «Перемирие» — только поле самого рейнджера: ограбленный может выбрать врагом своего вымогателя.
        if x.id == s.id
            || !v.in_space(x)
            || s.ai.truce_with(x.id)
            || matches!(x.ai.target_limit, 1..=4)
            || woman_pair
            // Напарник числится в этой звезде — и летящий сюда гипером.
            || (x.ai.partner != 0
                && v.ship(x.ai.partner).is_some_and(|p| p.star == x.star))
            || in_group(v, x.id)
        {
            continue;
        }
        if priority && x.ai.target_limit != 6 {
            continue;
        }
        let ch = chance(v, s, x);
        if pirate_career && !priority && x.ai.target_limit == 6 {
            priority = true;
            best = ch;
            enemy = Some(x.id);
            continue;
        }
        if x.owner == OWNER_DOMINATORS {
            if ch < best && rng.unit() > opponent.skip {
                continue;
            }
        } else {
            if ch < best
                || (ch < opponent.chance && avg > 0.0 && power / avg < opponent.ranger_power)
            {
                continue;
            }
            let rel = relation(v, s, x);
            if pirate_career && room {
                let t = rng.int(0, opponent.relation_roll);
                if t + opponent.friend < rel {
                    continue;
                }
                if rel >= opponent.friend {
                    if f64::from(s.ai.aggression) / 100.0 + ch < opponent.aggressive {
                        continue;
                    }
                    if rng.unit() > opponent.risk {
                        continue;
                    }
                }
            } else if in_battle || rel >= opponent.hostile {
                continue;
            }
            // Идущий в прыжок сильнее рейнджера — мимо, только если до него не меньше двух его суточных скоростей.
            if (ch < 1.0
                && x.order.kind == OrderKind::Jump
                && dist((s.x, s.y), (x.x, x.y)) >= opponent.jump * s.speed)
                || (kind_of(x) == 1 && ch < opponent.rival && !x.human)
            {
                continue;
            }
        }
        best = ch;
        enemy = Some(x.id);
    }
    enemy
}

/// Враг военного: корабль в космосе с отношением ниже 10 без перемирия; доминатор или
/// клановый пират — берётся сразу (поиск кончается при Шансе больше 1), остальные — по оценке `шанс / (ходы + 0,1)`.
pub fn military_pick(v: &View, s: &Ship, in_group: bool) -> Option<ShipId> {
    let opponent = &v.w.rules.balance.opponent;
    let me = (s.x, s.y);
    let mut enemy: Option<ShipId> = None;
    let mut best = f64::MIN;
    let mut hard_set = false;
    for &id in v.ships_in(s.star) {
        let Some(x) = v.ship(id) else { continue };
        if x.id == s.id || !v.in_space(x) || truce_between(s, x) {
            continue;
        }
        if relation(v, s, x) >= opponent.hostile {
            continue;
        }
        let hard = matches!(x.ai.standing, ST_DOMINATOR | ST_MIL_PIRATE);
        if hard {
            enemy = Some(x.id);
            hard_set = true;
            if chance(v, s, x) > 1.0 {
                return enemy;
            }
            continue;
        }
        if !in_group || x.human {
            let d = dist(me, (x.x, x.y));
            let score = chance(v, s, x) / (d / (s.speed + 1.0) + opponent.distance);
            if score > best || !hard_set && enemy.is_none() {
                best = score;
                enemy = Some(x.id);
                hard_set = false;
            }
        }
    }
    enemy
}

/// Положение «военный коалиции» или «активный коалиции» (для сборок станций).
pub fn is_coalition_force(x: &Ship) -> bool {
    matches!(x.ai.standing, ST_MIL_COALITION | ST_ACTIVE_COALITION)
}
