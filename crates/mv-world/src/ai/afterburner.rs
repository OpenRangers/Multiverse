//! Форсаж NPC: вызов включения в ветках страха. Условие одно для рейнджера, пирата и военного:
//! слот форсажа есть, двигатель надет, его состояние больше 10 и до цели приказа больше суток пути. Вызов делается
//! каждые сутки, пока ветка достигается; после него скорость дня считается с его итогом — и при включении, и при
//! отказе. Тяг генератора нет.
//!
//! Отступление пиратов со «срочным» форсажем — `pirate.rs`; приказ скрипта — `OrderForsage` (`scripts/api_more4.rs`).
//! У Клига нет проверки суток пути. Износ двигателя от форсажа — в начале движения звезды (`World::afterburner_wear`), после
//! решений: состояние для условия «> 10» берётся из начала суток.

use super::Patch;
use super::tree::Tree;
use super::view::*;
use crate::model::*;
use crate::path::dist;
use crate::shopdata::forsage_slot;
use crate::speed::{ENGINE, round_even};

/// Записанная точка приказа `o` на прыжок: при выдаче — точка отправления, у края карты построение пути меняет её
/// на последний узел ухода или точку выравнивания. У приказа, выданного в этом же проходе, она
/// ещё не записана — это будет точка отправления.
pub(super) fn jump_point(v: &View, s: &Ship, o: &Order) -> Option<(f64, f64)> {
    if (o.x, o.y) == (0.0, 0.0) {
        v.w.departure_point(s, o.obj)
    } else {
        Some((o.x, o.y))
    }
}

/// Точка, до которой считаются сутки пути по приказу `o`: полёт, прыжок и дыра — записанная точка приказа,
/// посадка — текущее положение планеты или станции, следование — цель.
fn target(v: &View, s: &Ship, o: &Order) -> Option<(f64, f64)> {
    match o.kind {
        OrderKind::Fly | OrderKind::Hole => Some((o.x, o.y)),
        OrderKind::Jump => jump_point(v, s, o),
        OrderKind::Land => {
            if o.obj & OBJ_SHIP_BIT != 0 {
                v.ship(o.obj & !OBJ_SHIP_BIT).map(|h| (h.x, h.y))
            } else {
                v.w.planets.get(&o.obj).map(|p| p.pos_at(0.0))
            }
        }
        OrderKind::Follow => v.ship(o.obj).map(|t| (t.x, t.y)),
        _ => None,
    }
}

/// Сутки пути до цели приказа: `Round(расстояние / (скорость + 1)) + 1`; приказа с целью нет — 0. Скорость —
/// расчётная с признаком форсажа `on` (при первом вызове за сутки — признак из начала суток).
fn days(v: &View, s: &Ship, o: &Order, on: bool) -> f64 {
    let Some(p) = target(v, s, o) else {
        return 0.0;
    };
    let mut probe = s.clone();
    probe.afterburner = on;
    let speed = v.w.day_speed(&probe);
    round_even(dist((s.x, s.y), p) / (speed + 1.0)) + 1.0
}

/// Сутки пути до цели приказа `Round(расстояние / (скорость + 1)) + 1` с нынешним признаком форсажа; приказа с целью нет — 0.
pub(crate) fn days_now(v: &View, s: &Ship, o: &Order) -> f64 {
    days(v, s, o, s.afterburner)
}

/// Сутки пути до цели приказа с нынешней скоростью корабля — отсчёт «запасной цели» рейнджера и путь лидера. У
/// решающего корабля в `speed` уже расчётная скорость этого момента.
pub fn order_days(v: &View, s: &Ship, o: &Order) -> i64 {
    target(v, s, o).map_or(1000, |p| {
        super::queue::turns(dist((s.x, s.y), p), v.speed_of(s))
    })
}

pub(super) fn available(v: &View, s: &Ship) -> bool {
    s.gear
        .equipment
        .iter()
        .any(|i| i.kind == ENGINE && i.installed && i.condition > v.w.rules.balance.conduct.engine)
        && forsage_slot(v.w, s)
}

/// Форсаж дрона в общей части суток: то же условие при нынешнем приказе.
pub(crate) fn wanted(v: &View, s: &Ship) -> bool {
    available(v, s) && days_now(v, s, &s.order) > 1.0
}

/// Вызов включения форсажа при приказе дерева `tree`: итог ложится в `patch` (повторный вызов за сутки видит скорость,
/// пересчитанную первым).
pub fn call(v: &View, s: &Ship, tree: &Tree, patch: &mut Patch) {
    let was = patch.afterburner.unwrap_or(s.afterburner);
    let on = available(v, s) && days(v, s, &tree.cur, was) > 1.0;
    patch.afterburner = Some(on);
}

/// Вызов в ветке страха, если приказ — посадка или прыжок (рейнджер, пираты, первый вызов военного).
pub fn call_if_fleeing(v: &View, s: &Ship, tree: &Tree, patch: &mut Patch) {
    if matches!(tree.kind(), OrderKind::Land | OrderKind::Jump) {
        call(v, s, tree, patch);
    }
}
