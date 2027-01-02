//! Отношение корабля `A` к кораблю `B`, 0…100. Порог 10 — «враждебно».

use super::power::accepts_ransom;
use super::view::*;
use crate::model::*;

/// Таблица отношений 8×8 по расам и владельцам.
pub const TABLE: [[i32; 8]; 8] = [
    [100, 80, 70, 40, 60, 0, 0, 30],
    [70, 100, 70, 30, 40, 0, 0, 30],
    [50, 40, 100, 70, 90, 0, 0, 30],
    [40, 30, 80, 100, 70, 0, 0, 30],
    [70, 70, 80, 90, 100, 0, 0, 30],
    [0, 0, 0, 0, 0, 100, 0, 0],
    [0, 0, 0, 0, 0, 0, 100, 0],
    [50, 50, 50, 50, 50, 0, 0, 100],
];
/// «Дружественность» и «пиратство» расы 0…4.
pub(crate) const FRIEND: [f64; 5] = [0.7, 1.1, 1.0, 1.1, 1.3];
pub(crate) const PIRATE: [f64; 5] = [1.1, 1.5, 0.9, 0.7, 0.6];

/// Множитель расы `race` из таблицы `t` (`FRIEND` или `PIRATE`); раса вне 0…4 — 1.
pub(crate) fn race_k(t: &[f64; 5], race: impl TryInto<usize>) -> f64 {
    race.try_into()
        .ok()
        .and_then(|r| t.get(r).copied())
        .unwrap_or(1.0)
}

/// Положения кораблей.
pub const ST_DOMINATOR: u8 = 0;
pub const ST_MIL_COALITION: u8 = 2;
pub const ST_ACTIVE_COALITION: u8 = 3;
pub const ST_NEUTRAL: u8 = 5;
pub const ST_ACTIVE_PIRATE: u8 = 7;
pub const ST_MIL_PIRATE: u8 = 8;
pub const ST_SPECIAL: u8 = 9;

fn race(s: &Ship) -> i32 {
    s.race.clamp(0, 4)
}

/// Женщина-человек: раса 2, лицо 25…32, не игрок.
pub(super) fn woman_human(s: &Ship) -> bool {
    s.race == 2 && (25..=32).contains(&s.ai.face) && !s.human && s.player.is_none()
}

/// Звезда под коалицией без особой фракции.
pub(super) fn coalition_star(v: &View, star: StarId) -> bool {
    v.w.stars
        .get(&star)
        .is_some_and(|st| st.ai.control[0] == SIDE_COALITION && !st.ai.faction)
}

fn rel_at(list: &[u8], i: Option<usize>) -> i32 {
    i.and_then(|i| list.get(i)).map_or(50, |r| i32::from(*r))
}

/// Хозяин дрона-транклюкатора; не дрон или без хозяина — `None`.
fn drone_master<'a>(v: &'a View, s: &Ship) -> Option<&'a Ship> {
    let d = s.ai.drone.as_ref().filter(|d| d.master != 0)?;
    v.ship(d.master)
        .filter(|m| m.id != s.id && m.ai.drone.is_none())
}

/// Отношение двух кораблей особых фракций: 100, если оба привязаны к скрипту с одним и тем же текстом
/// состояния, иначе 0.
pub(super) fn special_pair(v: &View, a: &Ship, b: &Ship) -> i32 {
    match (v.w.script_state_text(a.id), v.w.script_state_text(b.id)) {
        (Some(x), Some(y)) if x == y => 100,
        _ => 0,
    }
}

/// Отношение `a` к `b`. Дрон с хозяином смотрит глазами хозяина (п. 1), а к нему относятся как к хозяину — после
/// проверок врага, сторон и перемирия с самим дроном (п. 5).
pub fn relation(v: &View, a: &Ship, b: &Ship) -> i32 {
    v.w.ships.read_relation();
    if a.id == b.id {
        return 100;
    }
    if let Some(m) = drone_master(v, a) {
        return relation(v, m, b);
    }
    let (sa, sb) = (a.ai.standing, b.ai.standing);
    if b.id == a.ai.enemy
        || a.id == b.ai.enemy
        || (sa == ST_DOMINATOR) != (sb == ST_DOMINATOR)
        || (sa == ST_SPECIAL) != (sb == ST_SPECIAL)
    {
        return 0;
    }
    if sa == ST_SPECIAL {
        return special_pair(v, a, b);
    }
    let truce = a.ai.truce_with(b.id) || b.ai.truce_with(a.id);
    if !truce
        && ((sa == ST_MIL_COALITION && matches!(sb, ST_ACTIVE_PIRATE | ST_MIL_PIRATE))
            || (sa == ST_MIL_PIRATE && matches!(sb, ST_MIL_COALITION | ST_ACTIVE_COALITION)))
    {
        return 0;
    }
    if kind_of(a) != 0 && kind_of(b) == 0 && sb == ST_NEUTRAL {
        return 100;
    }
    if kind_of(b) == 1 {
        to_ranger(v, a, b)
    } else if let Some(m) = drone_master(v, b) {
        relation(v, a, m)
    } else {
        to_other(v, a, b, truce)
    }
}

/// Отношение `a` к рейнджеру `b`.
fn to_ranger(v: &View, a: &Ship, b: &Ship) -> i32 {
    let i = v.ranger_index(b.id);
    match kind_of(a) {
        1 => {
            if woman_human(a) && woman_human(b) {
                100
            } else {
                rel_at(&a.ai.relations, i)
            }
        }
        2 => rel_at(&a.ai.relations, i),
        3 => {
            if a.look.pirate_kind == 0 {
                rel_at(&a.ai.relations, i)
            } else {
                // Клан: личное отношение и отношение главной пиратской планеты.
                let main =
                    v.w.planets
                        .values()
                        .find(|p| p.ai.main_pirate && p.owner == OWNER_PIRATES);
                match main {
                    Some(p) => rel_at(&a.ai.relations, i).min(rel_at(&p.ai.relations, i)),
                    None => 0,
                }
            }
        }
        4 => v.w.planets.get(&a.ai.home).map_or(100, |p| {
            i.and_then(|i| v.planet_attitude(p, i))
                .map_or(50, i32::from)
        }),
        0 => {
            if a.ai.standing == ST_NEUTRAL {
                100
            } else {
                0
            }
        }
        _ => 100,
    }
}

/// Отношение `a` к не-рейнджеру `b`; дрон здесь — только без хозяина.
fn to_other(v: &View, a: &Ship, b: &Ship, truce: bool) -> i32 {
    let cfg = &v.w.rules.balance.diplomacy;
    let rel = &v.w.rules.balance.relations;
    let tab = |a: i32, b: i32| rel.table[a.clamp(0, 7) as usize][b.clamp(0, 7) as usize];
    let (ka, kb) = (kind_of(a), kind_of(b));
    let (ra, rb) = (race(a), race(b));
    let station_b = (6..=13).contains(&kb);
    let tr_or_dr = matches!(kb, 0 | 5);
    let b_mil_standing = matches!(b.ai.standing, ST_MIL_COALITION | ST_ACTIVE_COALITION);
    match ka {
        3 if a.ai.standing == ST_MIL_PIRATE => match kb {
            2 => {
                let in_coal = coalition_star(v, a.star) && b.star == a.star && !truce;
                if in_coal && !accepts_ransom(v, a, b) {
                    0
                } else {
                    cfg.pirate_cap.min(
                        cfg.merchant_min
                            .max(tab(a.owner, b.owner) - cfg.merchant_penalty),
                    )
                }
            }
            3 => {
                if b.owner == OWNER_PIRATES {
                    // Для пары постоянно, генераторов не двигает: `min(100, 100 + Si[−20, 20](сумма зёрен))`.
                    let z = a.seed.wrapping_add(b.seed);
                    100.min(100 + crate::news::si(-cfg.clan_spread, cfg.clan_spread, z))
                } else {
                    cfg.neutral.max(tab(a.owner, b.owner))
                }
            }
            4 => cfg
                .pirate_cap
                .min(cfg.military_min.max(tab(ra, rb) - cfg.military_penalty)),
            _ if tr_or_dr => cfg.neutral,
            _ if station_b => {
                if b_mil_standing {
                    cfg.military_base
                } else {
                    100
                }
            }
            _ => 0,
        },
        3 => {
            let star_pirate =
                v.w.stars
                    .get(&b.star)
                    .is_some_and(|st| st.ai.control[0] == SIDE_PIRATES && !st.ai.faction);
            if a.ai.standing == ST_ACTIVE_PIRATE && star_pirate && b_mil_standing {
                return 0;
            }
            match kb {
                2 => cfg
                    .pirate_cap
                    .min(cfg.merchant_min.max(tab(ra, rb) - cfg.merchant_penalty)),
                3 => cfg.pirate_min.max(tab(ra, rb)),
                4 => cfg
                    .pirate_cap
                    .min(cfg.military_min.max(tab(ra, rb) - cfg.military_penalty)),
                _ if tr_or_dr => cfg.neutral,
                _ if station_b => {
                    if a.owner == OWNER_PIRATES && b_mil_standing {
                        cfg.military_base
                    } else {
                        100
                    }
                }
                _ => cfg.neutral,
            }
        }
        1 => {
            if (a.ai.standing == ST_ACTIVE_COALITION && b.ai.standing == ST_MIL_PIRATE)
                || (a.ai.standing == ST_ACTIVE_PIRATE && b.ai.standing == ST_MIL_COALITION)
            {
                return 0;
            }
            let pref = a.ai.preference;
            match kb {
                2 => match pref {
                    0 => cfg.trader_friend,
                    2 => tab(ra, rb),
                    _ => tab(ra, rb) / cfg.ranger_div,
                },
                3 => {
                    if b.owner == OWNER_PIRATES && ranger_hates_clan(v) {
                        cfg.pirate_hate
                    } else if pref == 1 {
                        tab(ra, rb)
                    } else {
                        tab(ra, rb) / cfg.ranger_div
                    }
                }
                4 => {
                    v.w.planets
                        .get(&b.ai.home)
                        .map_or(100, |p| rel_at(&p.ai.relations, v.ranger_index(a.id)))
                }
                12 => match pref {
                    0 => cfg.builder_trade,
                    2 => cfg.builder_pirate,
                    _ => cfg.neutral,
                },
                _ if tr_or_dr => cfg.neutral,
                _ => 100,
            }
        }
        4 => match kb {
            3 => {
                let k = rel.pirate[ra as usize];
                let x = f64::from(tab(ra, b.owner)) * cfg.to_pirate * k;
                x.clamp(cfg.pirate_low, cfg.pirate_high).round_ties_even() as i32
            }
            _ if tr_or_dr => cfg.neutral,
            _ => 100,
        },
        2 => match kb {
            2 => {
                let x = f64::from(tab(ra, rb)) * cfg.trader_friend_factor * rel.friend[ra as usize];
                (x.round_ties_even() as i32).min(100)
            }
            3 => cfg.trader_pirate,
            12 => cfg.trader_builder,
            7 => cfg.neutral,
            _ if tr_or_dr => cfg.neutral,
            _ => 100,
        },
        0 => {
            if a.ai.standing == ST_NEUTRAL {
                100
            } else if kb == 0 {
                let same = a.look.dominator.map(|d| d.1) == b.look.dominator.map(|d| d.1);
                if same { 100 } else { cfg.other_series }
            } else {
                0
            }
        }
        // Дрон без хозяина.
        5 if tr_or_dr => cfg.neutral,
        _ => 100,
    }
}

/// Рейнджер видит клановых пиратов врагами: коалиция не разгромлена (сколько у неё звёзд, не важно), а доля звёзд пиратов ×2 больше доли звёзд коалиции ×3 при
/// доле пиратов выше 7 %.
fn ranger_hates_clan(v: &View) -> bool {
    let cfg = &v.w.rules.balance.diplomacy;
    let total = v.star_ids.len().max(1) as f64;
    let share = |n: usize| (n as f64 * 100.0 / total).round_ties_even();
    let (p, c) = (share(v.pirate_stars), share(v.coalition_stars));
    v.coalition_lives() && p * cfg.pirate_share > c * cfg.coalition_share && p > cfg.hate_from
}
