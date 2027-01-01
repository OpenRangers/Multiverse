//! Торговцы, лайнеры, дипломаты: очередь планет и одна тяга `I`.

use super::queue::*;
use super::rng::ShipRng;
use super::view::*;
use super::{Act, Patch};
use crate::model::*;

pub fn decide(v: &View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch) -> Act {
    let here = s.star;
    let queue = trader_queue(v, s);
    patch.planet_queue = Some(queue.clone());
    // Страх; цикл угроз может сменить врага — дальше решение видит нового.
    let (fear, changed) = super::fear::trader_day(v, s, patch);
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
    // Выкуп при страхе — в общей части решения
    // (`ai::decide_ship`), до этого дерева: оплата и перемирие меняют мир.
    let mut cur = s.order;
    let mut act = Act::Keep;

    // Следование за кораблём, исчезнувшим из звезды, снимается; телепорт внутри своей звезды — не уход.
    if cur.kind == OrderKind::Follow && !v.ship(cur.obj).is_some_and(|t| t.star == here) {
        cur = Order::none();
        act = Act::Clear;
    }

    if !fear {
        // Враг и погоня. Враг хранится между сутками — его дают и вымогатель,
        // и чужая просьба о помощи; выбор самого торговца — [`super::enemy::trader_pick`]. Прежнее следование снимается
        // всегда; следование за врагом в космосе — если звезда не под пиратами или в ней идёт бой. Враг не по силам —
        // просьба о помощи: согласие хоть одного ставит следование «абсолютно» в любой звезде.
        let st = v.w.stars.get(&here);
        let side = st.map_or(SIDE_COALITION, |st| st.ai.control[0]);
        let battle = st.is_some_and(|st| st.ai.battle);
        let mut enemy = v
            .ship(s.ai.enemy)
            .filter(|e| s.ai.enemy != 0 && e.id != s.id && e.star == here && !e.hyper);
        if let Some(id) = super::enemy::trader_pick(v, s) {
            patch.enemy = Some(id);
            enemy = v.ship(id);
        }
        if cur.kind == OrderKind::Follow {
            cur = Order::none();
            act = Act::Clear;
        }
        if let Some(e) = enemy
            && v.in_space(e)
        {
            let mut follow = side != SIDE_PIRATES || battle;
            if super::power::chance(v, s, e) < super::help::pursuit_limit(v, s) {
                let got = super::help::ask(v, s, e, rng, patch);
                if !got.is_empty() {
                    patch.helpers.extend(got);
                    patch.absolute = true;
                    follow = true;
                }
            }
            if follow {
                return Act::Set(Goal::Follow(e.id, 1));
            }
        }
    } else if matches!(cur.kind, OrderKind::Land | OrderKind::Jump) {
        fear_dump(v, s, &cur, rng, patch);
    } else if !queue.is_empty() {
        // Бегство «абсолютно»: с вероятностью 10 % или при полном баке — на последнюю планету очереди, иначе на ближайшую.
        let far = rng.unit() > v.w.rules.balance.trader.far || v.tank_full(s);
        let e = if far {
            queue.last().copied()
        } else {
            nearest_in_queue(v, s, &queue)
        };
        if s.speed <= 0.0 {
            // Стоящему бегство не ложится и прежний приказ снимает, дальше — «приказа нет».
            cur = Order::none();
            act = Act::Clear;
        } else if let Some(e) = e {
            patch.absolute = true;
            // Сброс груза смотрит приказ после бегства: транспорт 546 `regress_menu_A` 311 бросил следование, ушёл в
            // прыжок на 64 и в тот же день сбросил товар (137503, 137504).
            let g = e.goal(here);
            fear_dump(v, s, &g.order(), rng, patch);
            return Act::Set(g);
        }
    }

    if cur.kind != OrderKind::None {
        return act;
    }

    if !v.hull_full(s) {
        if let Some(e) = nearest_in_queue(v, s, &queue) {
            return Act::Set(e.goal(here));
        }
    } else if !queue.is_empty() {
        let tries = tries_for_ratio(v);
        let mut pick = queue[0];
        for _ in 0..tries {
            let i = rng.int(0, queue.len() as i32 - 1) as usize;
            pick = queue[i];
            let coal =
                v.w.planets
                    .get(&pick.planet)
                    .is_some_and(|p| coalition(p.owner));
            if coal {
                break;
            }
        }
        return Act::Set(pick.goal(here));
    }
    // Очередь пуста: полёт в точку «ящика» ±2000.
    Act::Set(Goal::Fly(box_point_with(&v.w.rules.balance.conduct, rng)))
}

/// Сброс груза в страхе: приказ (прежний или после бегства) — посадка или прыжок дольше 4 суток пути, враг
/// (рейнджер или пират) следует за кораблём и дойдёт быстрее чем за 3 суток — тяга `U`; при `U < 0,2` и чётном `зерно + день` — сброс товара
/// до суммы `max(200, «мини-деньги» владельца div 2)`, у пирата — `max(200, «мини-деньги»)` целиком. Выброшенное видят решающие позже в этой звезде (транспорт 419
/// `regress_menu_A` 301 — пират 830 летит к его товару).
pub(super) fn fear_dump(v: &View, s: &Ship, cur: &Order, rng: &mut ShipRng, patch: &mut Patch) {
    let rates = &v.w.rules.balance.trader;
    if super::afterburner::days_now(v, s, cur) <= rates.dump_days {
        return;
    }
    let Some(e) = v
        .ship(s.ai.enemy)
        .filter(|e| s.ai.enemy != 0 && e.star == s.star && v.in_space(e))
    else {
        return;
    };
    // Враг — рейнджер или пират.
    if !(crate::death::is_ranger(e) || e.look.label == LABEL_PIRATE)
        || !(e.order.kind == OrderKind::Follow && e.order.obj == s.id)
        || super::afterburner::days_now(v, e, &e.order) >= rates.dump_chase
    {
        return;
    }
    if rng.unit() >= rates.dump_chance || !s.seed.wrapping_add(v.day()).is_multiple_of(2) {
        return;
    }
    let goal = dump_goal(v, s);
    let next = super::extort::next_id(v, patch);
    let Some(mut o) = super::overload::dump_cargo(v, s, rng, next, goal) else {
        return;
    };
    if let Some(prev) = patch.overload.take() {
        o.after(prev);
    }
    patch.overload = Some(o);
    patch.fear_of = Some(e.id);
}

/// Сумма сброса груза в страхе: `max(200, «мини-деньги» владельца div 2)`, у пирата — без деления.
pub(crate) fn dump_goal(v: &View, s: &Ship) -> f64 {
    let owner = s.owner.clamp(0, 7) as u8;
    let share = if s.look.label == LABEL_PIRATE { 1 } else { 2 };
    let mini = v.w.galaxy_money(crate::money::Size::Mini, owner) / share;
    (mini as f64).max(v.w.rules.balance.trader.dump_floor)
}

/// Число попыток выбора коалиционной планеты: от 4 при отношении коалиционных звёзд к
/// `max(1, пиратских − 1)` 0,3 до 1 при 1 и больше — то же отношение, что в просьбе о помощи и у клана.
pub(crate) fn tries_for_ratio(v: &View) -> usize {
    let r = v.coalition_stars as f64 / ((v.pirate_stars as f64) - 1.0).max(1.0);
    crate::speed::lerp_clamped(
        r,
        v.w.rules.balance.conduct.ratio,
        v.w.rules.balance.conduct.tries,
        1.0,
        1.0,
    )
    .round_ties_even() as usize
}
