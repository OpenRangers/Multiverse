//! Просьба о помощи: корабль, которому враг не по силам, зовёт союзников звезды.
//!
//! В звезде игрока показанный ему ответ обрывает обход сразу.
//! Просят пират, рейнджер, торговец и военный — в погоне, если Шанс против врага ниже порога вида, и в «разговоре» в
//! начале своего хода. Тяги идут из генератора просящего: одна `U` на каждого подходящего кандидата и ещё одна при
//! отказе; спрашиваются не больше двух. Согласившийся и сам просящий получают врага и следование за ним «абсолютно».
//! Орудия обоих, у которых враг в дальности, целят его. Кандидат-игрок (вошедший в партию) — оклик: после тяги `U ≤ 0,9` при счётчике < 7 или втором оклике за сутки он пропускается и не
//! считается спрошенным; иначе — оклик, игрок считается спрошенным, обход продолжается.

use super::power::{accepts_ransom, chance, hull_percent};
use super::relation::relation;
use super::rng::ShipRng;
use super::view::*;
use crate::model::*;
use crate::path::dist2;
use crate::speed::{lerp_clamped, round_even};

/// Согласившийся на просьбу: кто и за кем теперь следует.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Helper {
    pub ship: ShipId,
    pub target: ShipId,
}

/// Порог Шанса, ниже которого просят в погоне: торговец 0,9, остальные 0,8.
pub fn pursuit_limit(v: &View, s: &Ship) -> f64 {
    let cfg = &v.w.rules.balance.assistance;
    if s.look.label == LABEL_TRANSPORT {
        cfg.transport
    } else {
        cfg.other
    }
}

/// Просьба в «разговоре» в начале хода: враг есть, приказ — следование за ним, `(зерно + N)` как целое со знаком
/// делится на 4 (пират), 6 (рейнджер) или 7 (торговец), и Шанс мал при корпусе больше 30 % (пират клана в пиратской
/// звезде без особой фракции просит и при Шансе меньше 2). Возвращает цель просьбы.
pub fn talk_due(v: &View, s: &Ship) -> Option<ShipId> {
    let cfg = &v.w.rules.balance.assistance;
    let e = s.ai.enemy;
    if e == 0 || s.order.kind != OrderKind::Follow || s.order.obj != e {
        return None;
    }
    let (div, limit) = match s.look.label {
        LABEL_PIRATE => (cfg.pirate, cfg.limit),
        LABEL_RANGER => (cfg.ranger, cfg.limit),
        LABEL_TRANSPORT => (cfg.trader, cfg.trade_limit),
        _ => return None,
    };
    if (s.seed.wrapping_add(v.day()) as i32) % div != 0 {
        return None;
    }
    let ch = chance(v, s, v.ship(e)?);
    let weak = ch < limit && hull_percent(v, s) > cfg.hull;
    let clan_at_home = s.look.label == LABEL_PIRATE
        && s.owner == OWNER_PIRATES
        && ch < cfg.upper
        && v.w
            .stars
            .get(&s.star)
            .is_some_and(|st| st.ai.control[0] == SIDE_PIRATES && !st.ai.faction);
    (weak || clan_at_home).then_some(e)
}

/// Приказ корабля направлен на корабль `t`: следование за ним или стыковка с ним.
fn order_on(x: &Ship, t: ShipId) -> bool {
    match x.order.kind {
        OrderKind::Follow => x.order.obj == t,
        OrderKind::Land => x.order.obj == t | OBJ_SHIP_BIT,
        _ => false,
    }
}

/// У корабля есть враг в его звезде: сравнивается звезда, в которой враг числится, — и летящий сюда гипером.
fn has_enemy_here(v: &View, x: &Ship) -> bool {
    x.ai.enemy != 0
        && v.ship(x.ai.enemy)
            .is_some_and(|e| e.id != x.id && e.star == x.star)
}

/// Кандидат в помощники до тяги. `reach` — квадрат радиуса связи просящего.
fn candidate(v: &View, a: &Ship, t: &Ship, x: &Ship, reach: f64) -> bool {
    let cfg = &v.w.rules.balance.assistance;
    if x.id == a.id || x.id == t.id || !v.in_space(x) {
        return false;
    }
    let kind = kind_of(x);
    if x.look.label == LABEL_DOMINATOR || kind == 0 || kind == 5 || (6..=13).contains(&kind) {
        return false;
    }
    if x.human && x.player.is_none() {
        return false;
    }
    if order_on(x, t.id) || has_enemy_here(v, x) {
        return false;
    }
    // У игрока-кандидата — отношение просящего к игроку.
    let to_a = if x.player.is_some() {
        relation(v, a, x)
    } else {
        relation(v, x, a)
    };
    if to_a < cfg.candidate {
        return false;
    }
    let both_pirates = x.look.label == LABEL_PIRATE && a.look.label == LABEL_PIRATE;
    if relation(v, x, t) > cfg.target && !both_pirates {
        return false;
    }
    if matches!(x.ai.target_limit, 1 | 2) || matches!(t.ai.target_limit, 1 | 2) {
        return false;
    }
    if dist2((a.x, a.y), (x.x, x.y)) > reach || a.ai.no_talk || x.ai.no_talk {
        return false;
    }
    x.ai.partner != t.id && t.ai.partner != x.id
}

/// «Закреплённый» приказ: абсолютный, приказ скрипта или любое следование.
pub(crate) fn pinned(x: &Ship) -> bool {
    x.ai.absolute || x.ai.script_absolute != 0 || x.order.kind == OrderKind::Follow
}

/// Ответ кандидата на просьбу о помощи с причиной отказа: перемирие с целью, цель — друг, не доверяет просящему, занят, боится, согласен.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpAnswer {
    Pact,
    Friends,
    Suspect,
    Busy,
    Fear,
    Ok,
}

/// Враждебных кораблей в космосе звезды флагмана `x` — счёт до двух; у прочих 0.
fn flagship_foes(v: &View, x: &Ship) -> usize {
    if x.look.label != LABEL_MILITARY || x.ai.sub_kind != 1 {
        return 0;
    }
    v.ships_in(x.star)
        .iter()
        .filter_map(|id| v.ship(*id))
        .filter(|e| e.id != x.id && v.in_space(e) && hostile(v, x, e))
        .take(2)
        .count()
}

fn hostile(v: &View, x: &Ship, e: &Ship) -> bool {
    relation(v, x, e) < v.w.rules.balance.opponent.hostile
}

/// Ответ кандидата `x` на просьбу `a` против `t` с причиной.
pub(crate) fn answer(v: &View, a: &Ship, t: &Ship, x: &Ship) -> HelpAnswer {
    let group = v.group_of(a.id);
    answer_to(v, a, group, t, x)
}

/// То же; `group` — группа освобождения просящего (`None` — её нет или он вышел из неё в этот ход).
fn answer_to(
    v: &View,
    a: &Ship,
    group: Option<&crate::aidata::Group>,
    t: &Ship,
    x: &Ship,
) -> HelpAnswer {
    let cfg = &v.w.rules.balance.assistance;
    let military = x.look.label == LABEL_MILITARY;
    let foes = flagship_foes(v, x);
    // Напарник просящего согласен всегда; приказ уже на враждебную цель — тоже (бывает только в разговоре с игроком).
    if (x.look.label == LABEL_RANGER && x.ai.partner == a.id)
        || (order_on(x, t.id) && hostile(v, x, t) && foes <= 1)
    {
        return HelpAnswer::Ok;
    }
    // Военный группы освобождения занят, если просит не товарищ по группе.
    if military && v.group_of(x.id).is_some() && !group.is_some_and(|g| g.ships.contains(&x.id)) {
        return HelpAnswer::Busy;
    }
    // Перемирие — только поле самого отвечающего.
    if x.ai.truce_with(t.id) {
        return HelpAnswer::Pact;
    }
    let to_t = relation(v, x, t);
    let to_a = relation(v, x, a);
    let friendly = match x.look.label {
        LABEL_PIRATE => {
            // «Друзья предпочтительнее»: чем меньше у коалиции звёзд против пиратских, тем выше планка.
            let r = v.coalition_stars as f64 / ((v.pirate_stars as f64) - 1.0).max(1.0);
            let bar =
                round_even(f64::from(to_a) * lerp_clamped(r, cfg.ratio, cfg.friend, 1.0, 0.0));
            to_t >= cfg.friendly && f64::from(to_t) >= bar
        }
        LABEL_RANGER => to_t >= cfg.ally || (x.ai.preference != 1 && to_t >= cfg.threshold),
        _ => to_t >= cfg.threshold,
    };
    if friendly {
        return HelpAnswer::Friends;
    }
    // Недоверие к просящему транспорт проверяет до страха, остальные — после.
    let wary = to_a < cfg.refuse;
    if wary && x.look.label == LABEL_TRANSPORT {
        return HelpAnswer::Suspect;
    }
    // Страх пересчитывает только военный; торговец, пират и рейнджер берут посчитанный раньше.
    let afraid = if military {
        super::fear::military(v, x)
    } else {
        x.ai.in_fear
    };
    if accepts_ransom(v, x, t) || afraid {
        return HelpAnswer::Fear;
    }
    if wary {
        return HelpAnswer::Suspect;
    }
    // Закреплённый приказ военного снимает просящий того же звания или старше.
    if (pinned(x) && !(military && a.ai.rank >= x.ai.rank)) || foes > 0 {
        return HelpAnswer::Busy;
    }
    HelpAnswer::Ok
}

impl HelpAnswer {
    /// Ключ реплики корабля вида `kind` — в окне и в эфире.
    pub(crate) fn key(self, kind: &str) -> String {
        match self {
            HelpAnswer::Pact => "Talk.Attack.WeAlreadyHavePact".to_string(),
            HelpAnswer::Friends => format!("Talk.Attack.{kind}WeFriends"),
            HelpAnswer::Suspect => format!("Talk.Attack.{kind}Suspect"),
            HelpAnswer::Busy => format!("Talk.Attack.{kind}HaveBusiness"),
            HelpAnswer::Fear => format!("Talk.Attack.{kind}Fear"),
            HelpAnswer::Ok => format!("Talk.Attack.{kind}Ok"),
        }
    }
}

/// Просьба напасть на `t` портит его отношение к просящему рейнджеру: цель — рейнджер, транспорт, пират.
pub(crate) fn slighted(t: &Ship) -> bool {
    (1..=3).contains(&kind_of(t))
}

/// Активность просящему за спрошенного `x`: против доминатора и пирата — воинская, против прочих — пиратская.
pub(crate) fn asked_activity(cfg: &crate::balance::Assistance, t: &Ship, x: &Ship) -> (usize, u8) {
    if matches!(t.look.label, LABEL_DOMINATOR | LABEL_PIRATE) {
        (crate::rank::WARRIOR, cfg.war_activity)
    } else if x.look.label == LABEL_PIRATE {
        (crate::rank::PIRATE, cfg.pirate_activity)
    } else {
        (crate::rank::PIRATE, cfg.raid_activity)
    }
}

/// Просьба корабля `a` о помощи против `t`. Возвращает согласившихся. Из `patch` берётся то, чего в слое мира ещё нет:
/// согласившиеся раньше в этом ходу и товарищи по группе, которым враг только что записан, — у них враг
/// в звезде, они не кандидаты; вышедший из группы просит уже не как товарищ. Туда же ложатся оклики, активность, обиды
/// цели (`slights`: по одной за каждого спрошенного рейнджером, до его ответа) и эфир игрокам. Тяги — из `rng` просящего.
pub fn ask(
    v: &View,
    a: &Ship,
    t: &Ship,
    rng: &mut ShipRng,
    patch: &mut super::Patch,
) -> Vec<Helper> {
    let cfg = &v.w.rules.balance.assistance;
    let group = v.group_of(a.id).filter(|_| !patch.leave_group);
    let (hails, activity) = (&mut patch.hails, &mut patch.activity);
    let (slights, chats) = (&mut patch.slights, &mut patch.chats);
    let busy = |id: ShipId| {
        let mut told = patch.helpers.iter().chain(&patch.alerted);
        told.any(|h| h.ship == id)
    };
    let mut out = Vec::new();
    // Связь с целью: радар просящего, но не меньше 500 (в квадрате — 250 000).
    let reach = v.radar_range(a).powi(2);
    if t.star != a.star || !v.in_space(t) || dist2((a.x, a.y), (t.x, t.y)) > reach {
        return out;
    }
    // Активность карьеры просящего рейнджера: раз за просьбу и за каждого спрошенного.
    let ranger = a.look.label == LABEL_RANGER;
    let mut rate = |(k, n): (usize, u8)| {
        if ranger {
            activity[k] = activity[k].saturating_add(n);
        }
    };
    rate((crate::rank::WARRIOR, cfg.request_activity));
    let mut slight = || {
        if ranger && slighted(t) {
            slights.push((t.id, false));
        }
    };
    let mut watched = None;
    let mut asked = 0;
    for &id in v.ships_in(a.star) {
        let Some(x) = v.ship(id) else { continue };
        if busy(x.id) || !candidate(v, a, t, x, reach) {
            continue;
        }
        if rng.unit() > cfg.chance {
            continue;
        }
        // Флагман военных не откликается (проверяется после тяги).
        if x.look.label == LABEL_MILITARY && x.ai.sub_kind == 1 {
            continue;
        }
        if x.player.is_some() {
            if !v.can_hail(x, hails) {
                continue;
            }
            hails.push(crate::hail::Hail {
                kind: crate::hail::HailKind::Help,
                from: a.id,
                to: x.id,
                target: t.id,
                money: 0,
                day: v.day(),
                // Под маскировкой окно не открывается: сразу «нет», со всеми последствиями отказа.
                answer: crate::cloak::hides_from_talk(v.w, x, a).then_some(false),
            });
            slight();
            rate(asked_activity(cfg, t, x));
            asked += 1;
            if asked >= cfg.asked {
                break;
            }
            continue;
        }
        slight();
        rate(asked_activity(cfg, t, x));
        asked += 1;
        let answer = answer_to(v, a, group, t, x);
        let agreed = answer == HelpAnswer::Ok;
        if agreed {
            out.push(Helper {
                ship: x.id,
                target: t.id,
            });
        }
        // Вторая тяга при отказе — показать ли его игроку. Показанный ответ в звезде игрока обрывает обход.
        let shown = (agreed || rng.unit() > cfg.shown)
            && *watched.get_or_insert_with(|| v.w.player_stars().contains(&a.star));
        if shown {
            // Переговоры в эфир игрокам рядом.
            chats.push(crate::hail::Chat {
                from: a.id,
                to: x.id,
                target: t.id,
                ask: format!("Talk.Attack.{}Send", crate::hail::sender_kind(a)),
                reply: answer.key(crate::hail::sender_kind(x)),
                ..Default::default()
            });
        }
        if asked >= cfg.asked || shown {
            break;
        }
    }
    // Тот же набор — враг, цели орудий — получает и сам просящий.
    if !out.is_empty() {
        let own = v.w.help_aims(a, t);
        let aims = patch.aims.get_or_insert_with(|| crate::targets::aims_of(a));
        aims.retain(|x| !own.iter().any(|y| (x.0, x.1) == (y.0, y.1)));
        aims.extend(own);
    }
    out
}

/// Союзник согласился, а просящий — корабль игрока, которого ведёт `ShipFreeFlight`: вместо абсолютного следования — «атака с преследованием» [`super::Patch::pursuit`], а приказ
/// снимает вызвавший (`Some(true)`). Стоящему — ни того ни другого (`Some(false)`). `None` — корабль ИИ.
pub(super) fn hero_joins(v: &View, s: &Ship, t: ShipId, patch: &mut super::Patch) -> Option<bool> {
    // На время вызова метка игрока с корабля снята, игроков знает мир.
    if !v.w.players.values().any(|p| p.ship == s.id) {
        return None;
    }
    let moves = s.speed > 0.0;
    if moves {
        patch.pursuit = Some(t);
    }
    Some(moves)
}

/// Записать согласие в корабль: враг — цель, следование за ней «абсолютно». Возвращает выданный приказ.
pub fn accept(x: &mut Ship, target: ShipId) -> Option<Order> {
    x.ai.enemy = target;
    if x.speed <= 0.0 || x.ai.script_absolute != 0 {
        return None;
    }
    let ord = super::queue::Goal::Follow(target, 1)
        .order()
        .keeping_point(&x.order);
    x.order = ord;
    x.ai.absolute = true;
    Some(ord)
}
