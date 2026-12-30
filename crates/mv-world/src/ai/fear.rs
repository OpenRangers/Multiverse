use super::power::{accepts_ransom, chance, fear_threshold_with, strength};
use super::relation::relation;
use super::view::*;
use crate::model::*;
use crate::path::dist;
use crate::speed::lerp_clamped;

/// Общий признак: нет годного оружия (пустые ракетные не в счёт) и враг есть в этой звезде — где угодно, в том числе на
/// планете и у станции: сравнивается только звезда.
fn unarmed_with_enemy(v: &View, s: &Ship) -> bool {
    !v.armed_ready(s)
        && v.ship(s.ai.enemy)
            .is_some_and(|e| s.ai.enemy != 0 && e.star == s.star)
}

/// «X идёт на корабль»: цель приказа X — этот корабль (следование за ним или посадка на него), вид приказа не важен.
fn goes_at(x: &Ship, s: &Ship) -> bool {
    match x.order.kind {
        OrderKind::Follow => x.order.obj == s.id,
        OrderKind::Land => x.order.obj == (s.id | OBJ_SHIP_BIT),
        _ => false,
    }
}

/// Враг гонится за кораблём (идёт на него или враг — игрок), и корабль готов от него откупиться — страх торговца, рейнджера и независимого пирата.
fn would_pay(v: &View, s: &Ship) -> bool {
    v.ship(s.ai.enemy).is_some_and(|e| {
        s.ai.enemy != 0
            && (goes_at(e, s) || e.human || e.player.is_some())
            && accepts_ransom(v, s, e)
    })
}

/// Правило суммы угроз вида корабля.
struct Threat {
    /// Радиус для «идущих на меня» (и доминаторов): у пирата и торговца — любой, у рейнджера 1200.
    at_me: f64,
    /// Радиус для кораблей с отношением меньше 10.
    hostile: f64,
    /// Доминаторы входят в сумму без условий (рейнджер).
    dominators: bool,
    /// Коэффициент «лишних» участников.
    k: f64,
    /// Счётчик участников растёт и за корабли второй категории (у торговца — только за врага).
    count_others: bool,
}

/// Участник суммы угроз: текущий враг `enemy` (на любом расстоянии) или отобранный по правилу вида; `Some(d)` —
/// расстояние, `true` во втором поле — текущий враг.
fn threat_member(
    v: &View,
    s: &Ship,
    x: &Ship,
    rule: &Threat,
    enemy: ShipId,
) -> Option<(f64, bool)> {
    if x.id == s.id || !v.in_space(x) || (6..=13).contains(&kind_of(x)) || kind_of(x) == 5 {
        return None;
    }
    let d = dist((s.x, s.y), (x.x, x.y));
    if x.id == enemy {
        return Some((d, true));
    }
    let at_me = x.ai.enemy == s.id && goes_at(x, s);
    let dom = rule.dominators && x.ai.standing == 0;
    (((at_me || dom) && d < rule.at_me)
        || (d < rule.hostile && relation(v, x, s) < v.w.rules.balance.risk.hostile))
        .then_some((d, false))
}

/// Сумма угроз со сменой врага в цикле: участник второй
/// категории становится врагом, если врага нет (или он не в космосе этой звезды) либо цель приказа корабля — не враг и
/// враг дальше участника (квадраты расстояний, строго). Дальше в цикле текущий враг — уже новый: прежний, если стоит в
/// списке позже, учитывается только по второй категории. Возвращает страх и врага после цикла.
fn threat_change(v: &View, s: &Ship, rule: &Threat, tol: f64) -> (bool, ShipId) {
    let mut enemy = s.ai.enemy;
    let (mut n, mut t) = (0.0, 0.0);
    for &id in v.ships_in(s.star) {
        let Some(x) = v.ship(id) else { continue };
        let Some((d, first)) = threat_member(v, s, x, rule, enemy) else {
            continue;
        };
        t += chance(v, x, s);
        if first || rule.count_others {
            n += 1.0;
        }
        if !first {
            let cur = v
                .ship(enemy)
                .filter(|e| enemy != 0 && e.star == s.star && !e.hyper && v.in_space(e));
            if cur.is_none_or(|e| !goes_at(s, e) && dist((s.x, s.y), (e.x, e.y)) > d) {
                enemy = x.id;
            }
        }
    }
    ((n - 1.0) * t * rule.k + t > tol, enemy)
}

fn trader_threat(v: &View) -> Threat {
    let cfg = &v.w.rules.balance.risk;
    Threat {
        at_me: f64::INFINITY,
        hostile: cfg.trade_range,
        dominators: false,
        k: cfg.trader,
        count_others: false,
    }
}

fn ranger_threat(v: &View) -> Threat {
    let cfg = &v.w.rules.balance.risk;
    Threat {
        at_me: cfg.direct,
        hostile: cfg.ranger_range,
        dominators: true,
        k: cfg.ranger,
        count_others: true,
    }
}

fn pirate_threat(v: &View) -> Threat {
    let cfg = &v.w.rules.balance.risk;
    Threat {
        at_me: f64::INFINITY,
        hostile: cfg.pirate_range,
        dominators: false,
        k: cfg.pirate,
        count_others: true,
    }
}

pub fn trader_enemy_twice(v: &View, s: &Ship) -> (bool, Option<ShipId>) {
    let (fear, changed) = trader_enemy(v, s);
    let Some(e) = changed else {
        return (fear, None);
    };
    let mut c = s.clone();
    c.ai.enemy = e;
    let (fear, again) = trader_enemy(v, &c);
    (fear, again.or(Some(e)).filter(|&x| x != s.ai.enemy))
}

/// Страх рейнджера в космосе за его сутки: пересчёт в общей
/// части суток, потом в дереве; второй видит врага первого как текущего. Итог: страх второго и враг, если сменился.
pub fn ranger_enemy_twice(v: &View, s: &Ship) -> (bool, Option<ShipId>) {
    let (fear, changed) = ranger_enemy(v, s);
    let Some(e) = changed else {
        return (fear, None);
    };
    let mut c = s.clone();
    c.ai.enemy = e;
    let (fear, again) = ranger_enemy(v, &c);
    (fear, again.or(Some(e)).filter(|&x| x != s.ai.enemy))
}

/// Страх торговца в дереве: [`trader_enemy_twice`], а у отпущенного кодом состояния (`released`) — один пересчёт: первый
/// уже прошёл в общей части его суток, до суток скрипта.
pub fn trader_day(v: &View, s: &Ship, released: bool) -> (bool, Option<ShipId>) {
    if released {
        trader_enemy(v, s)
    } else {
        trader_enemy_twice(v, s)
    }
}

/// То же для рейнджера: [`ranger_enemy_twice`] или один пересчёт у отпущенного.
pub fn ranger_day(v: &View, s: &Ship, released: bool) -> (bool, Option<ShipId>) {
    if released {
        ranger_enemy(v, s)
    } else {
        ranger_enemy_twice(v, s)
    }
}

/// То же для независимого пирата: [`independent_pirate_twice`] или [`independent_pirate_once`].
pub fn independent_pirate_day(v: &View, s: &Ship, released: bool) -> (bool, Option<ShipId>, f64) {
    independent_pirate_passes(v, s, if released { 1 } else { 2 })
}

/// Страх независимого пирата за его сутки: два пересчёта — в общей части и в
/// дереве; второй видит врага первого. Каждый пересчёт со страхом делит давление набега пополам (кроме страха «нет
/// годного оружия при враге в звезде»); если до проверки
/// выкупа дошло (оружие есть, корпус не ниже пятой части) и пират принял бы выкуп от гонящегося врага — давление
/// сначала обнуляется. Итог: страх второго пересчёта, враг (если сменился) и давление
/// набега после обоих.
pub fn independent_pirate_twice(v: &View, s: &Ship) -> (bool, Option<ShipId>, f64) {
    independent_pirate_passes(v, s, 2)
}

/// Один пересчёт страха независимого пирата (как в [`independent_pirate_twice`]) — первый, в общей части суток на
/// планете и у станции.
pub fn independent_pirate_once(v: &View, s: &Ship) -> (bool, Option<ShipId>, f64) {
    independent_pirate_passes(v, s, 1)
}

fn independent_pirate_passes(v: &View, s: &Ship, passes: usize) -> (bool, Option<ShipId>, f64) {
    let mut c = s.clone();
    let mut fear = false;
    for _ in 0..passes {
        if !unarmed_with_enemy(v, &c) && !hull_below_fifth(v, &c) && would_pay(v, &c) {
            c.ai.pressure = 0.0;
        }
        // Страх «нет годного оружия при враге в звезде» кончает расчёт раньше и давление не меняет.
        let halves = !disarmed(v, &c);
        let (f, e) = independent_pirate_enemy(v, &c);
        if let Some(e) = e {
            c.ai.enemy = e;
        }
        if f && halves {
            c.ai.pressure *= 0.5;
        }
        fear = f;
    }
    (
        fear,
        (c.ai.enemy != s.ai.enemy).then_some(c.ai.enemy),
        c.ai.pressure,
    )
}

/// Страх дало «нет годного оружия, и враг в этой звезде»: давления набега он не делит, напарник-игрок
/// его не снимает.
pub(super) fn disarmed(v: &View, s: &Ship) -> bool {
    unarmed_with_enemy(v, s)
}

/// Пересчёт страха в чужой ход и в разговоре: страх, новый враг и давление набега.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recount {
    pub fear: bool,
    pub enemy: Option<ShipId>,
    pub pressure: Option<f64>,
}

impl Recount {
    /// Записать пересчёт в патч решения.
    pub(super) fn store(&self, patch: &mut super::Patch) {
        patch.in_fear = Some(self.fear);
        patch.enemy = self.enemy.or(patch.enemy);
        patch.pressure = self.pressure.or(patch.pressure);
    }

    pub fn apply(&self, s: &mut Ship) {
        s.ai.in_fear = self.fear;
        if let Some(e) = self.enemy {
            s.ai.enemy = e;
        }
        if let Some(p) = self.pressure {
            s.ai.pressure = p;
        }
    }
}

/// Один пересчёт страха корабля по его виду — в чужой ход, в разговоре и первый за сутки (в общей части) у корабля, чьё
/// дерево сегодня не считается. У игрока меняется только сам признак.
pub fn recount(v: &View, s: &Ship) -> Recount {
    let mut out = Recount {
        fear: false,
        enemy: None,
        pressure: None,
    };
    if s.human || s.player.is_some() {
        out.fear = of(v, s);
        return out;
    }
    match s.look.label {
        LABEL_TRANSPORT => (out.fear, out.enemy) = trader_enemy(v, s),
        LABEL_RANGER if !v.in_space(s) && !s.hyper => out.fear = ranger_grounded(v, s),
        LABEL_RANGER => (out.fear, out.enemy) = ranger_enemy(v, s),
        LABEL_PIRATE if s.look.pirate_kind == 0 => {
            let (fear, enemy, pressure) = independent_pirate_once(v, s);
            (out.fear, out.enemy) = (fear, enemy);
            out.pressure = (pressure != s.ai.pressure).then_some(pressure);
        }
        LABEL_PIRATE => {
            out.fear = clan_pirate(v, s);
            if out.fear && !disarmed(v, s) && s.ai.pressure != 0.0 {
                out.pressure = Some(s.ai.pressure * 0.5);
            }
        }
        _ => out.fear = of(v, s),
    }
    out
}

/// Корпус рейнджера ниже `вес·(1 − k)`, `k` от 0,7 до 0,9 по агрессии.
fn ranger_hull_low(v: &View, s: &Ship) -> bool {
    let cfg = &v.w.rules.balance.risk;
    let k = lerp_clamped(
        f64::from(s.ai.aggression),
        0.0,
        cfg.calm,
        100.0,
        cfg.aggressive,
    );
    v.hull_points(s)
        .is_some_and(|(w, hp)| f64::from(w) * (1.0 - k) > f64::from(hp))
}

/// Корпус меньше 20 % веса (торговец, независимый пират).
fn hull_below_fifth(v: &View, s: &Ship) -> bool {
    v.hull_points(s)
        .is_some_and(|(w, hp)| hp * v.w.rules.balance.risk.critical < w)
}

/// Новый враг из пересчёта страха после принятого выкупа: выбирается
/// только в ветке «сумма угроз» — если страх дала быстрая проверка (корпус ниже порога, нет годного оружия при враге в
/// звезде, готовность откупиться от гонящегося врага), врага нет. Отбор — участники суммы угроз по правилу вида
/// (рейнджер: идущие на него и доминаторы ближе 1200, отношение к нему < 10 ближе 600; транспорт и пират не клана:
/// идущие на него на любом расстоянии, отношение < 10 ближе 500); из них первый, затем каждый ближе. Перемирие отбор
/// не исключает. У прочих видов (клан, военный) — `None`.
pub fn threat_enemy(v: &View, s: &Ship) -> Option<ShipId> {
    let (rule, low) = match s.look.label {
        LABEL_TRANSPORT => (&trader_threat(v), hull_below_fifth(v, s)),
        LABEL_RANGER => (&ranger_threat(v), ranger_hull_low(v, s)),
        LABEL_PIRATE if s.look.pirate_kind == 0 => (&pirate_threat(v), hull_below_fifth(v, s)),
        _ => return None,
    };
    if low || unarmed_with_enemy(v, s) || would_pay(v, s) {
        return None;
    }
    let mut best: Option<(f64, ShipId)> = None;
    for &id in v.ships_in(s.star) {
        let Some(x) = v.ship(id) else { continue };
        if let Some((d, _)) = threat_member(v, s, x, rule, s.ai.enemy)
            && best.is_none_or(|(bd, _)| d < bd)
        {
            best = Some((d, x.id));
        }
    }
    best.map(|(_, id)| id)
}

/// Допуск от прочности корпуса: линейно от 0 (очки 50) до 3 (очки равны весу).
fn tolerance(v: &View, s: &Ship) -> f64 {
    let cfg = &v.w.rules.balance.risk;
    let (w, hp) = v.hull_points(s).unwrap_or((1, 1));
    lerp_clamped(f64::from(hp), cfg.minimum, 0.0, f64::from(w), cfg.tolerance)
}

/// Страх торговца: корпус меньше 20 % веса, готовность откупиться от гонящегося врага или сумма угроз — враг и идущие
/// на него на любом расстоянии, враждебные в радиусе 500; участником считается только враг, коэффициент 0,5.
pub fn trader(v: &View, s: &Ship) -> bool {
    trader_enemy(v, s).0
}

/// Страх торговца и новый враг из цикла угроз. Цикла
/// нет, если страх дали быстрые проверки (безоружен при враге в звезде, корпус, готовность откупиться).
pub fn trader_enemy(v: &View, s: &Ship) -> (bool, Option<ShipId>) {
    if unarmed_with_enemy(v, s) || hull_below_fifth(v, s) || would_pay(v, s) {
        return (true, None);
    }
    let (fear, e) = threat_change(v, s, &trader_threat(v), tolerance(v, s));
    (fear, (e != s.ai.enemy).then_some(e))
}

/// Страх рейнджера в космосе: корпус ниже `вес·(1 − k)` (`k` от 0,7 до 0,9 по агрессии), готовность откупиться либо
/// сумма угроз: враг — на любом расстоянии, идущие на него и доминаторы — в радиусе 1200, враждебные — в радиусе 600;
/// коэффициент 0,3, допуск плюс агрессия/100.
pub fn ranger(v: &View, s: &Ship) -> bool {
    ranger_enemy(v, s).0
}

/// Страх рейнджера в космосе и новый враг из цикла угроз.
/// Напарник-игрок рядом снимает страх от корпуса, выкупа и суммы угроз, но не «нет годного оружия при враге в звезде».
pub fn ranger_enemy(v: &View, s: &Ship) -> (bool, Option<ShipId>) {
    if unarmed_with_enemy(v, s) {
        return (true, None);
    }
    let (fear, e) = if ranger_hull_low(v, s) || would_pay(v, s) {
        (true, s.ai.enemy)
    } else {
        threat_change(
            v,
            s,
            &ranger_threat(v),
            tolerance(v, s) + lerp_clamped(f64::from(s.ai.aggression), 0.0, 0.0, 100.0, 1.0),
        )
    };
    let protected = s.ai.absolute
        && v.hull_points(s).is_some_and(|(w, hp)| {
            w > 0
                && crate::speed::round_even(100. * f64::from(hp) / f64::from(w))
                    > v.w.rules.balance.risk.chase
        })
        && v.ship(s.ai.partner)
            .is_some_and(|p| (p.human || p.player.is_some()) && p.star == s.star && v.in_space(p));
    (fear && !protected, (e != s.ai.enemy).then_some(e))
}

/// Страх рейнджера на планете или у станции: враг стоит в этой звезде и сильнее его.
pub fn ranger_grounded(v: &View, s: &Ship) -> bool {
    v.ship(s.ai.enemy)
        .is_some_and(|e| s.ai.enemy != 0 && e.star == s.star && strength(v, e) > strength(v, s))
}

/// Страх независимого пирата: корпус меньше 20 %, готовность откупиться или сумма угроз — враг и идущие на него на
/// любом расстоянии, враждебные в радиусе 500; коэффициент 0,33.
pub fn independent_pirate(v: &View, s: &Ship) -> bool {
    independent_pirate_enemy(v, s).0
}

/// Страх независимого пирата и новый враг из цикла угроз.
pub fn independent_pirate_enemy(v: &View, s: &Ship) -> (bool, Option<ShipId>) {
    if unarmed_with_enemy(v, s) || hull_below_fifth(v, s) || would_pay(v, s) {
        return (true, None);
    }
    let (fear, e) = threat_change(v, s, &pirate_threat(v), tolerance(v, s));
    (fear, (e != s.ai.enemy).then_some(e))
}

/// Враг идёт на корабль, и корабль ему проигрывает: `доля·k·вес > корпус` и `Шанс(я → враг) − k/2 < 0` (клан и
/// военный).
fn losing_to_chaser(v: &View, s: &Ship, share: f64) -> bool {
    let k = fear_threshold_with(&v.w.rules.balance.factors, s.owner);
    v.hull_points(s)
        .is_some_and(|(w, hp)| share * k * f64::from(w) > f64::from(hp))
        && v.ship(s.ai.enemy).is_some_and(|e| {
            s.ai.enemy != 0
                && goes_at(e, s)
                && chance(v, s, e) - k / v.w.rules.balance.risk.div < 0.0
        })
}

/// Страх пирата клана: корпус `< 15 %` и `< 100`, или `< 65`, или враг идёт на него и он проигрывает при корпусе
/// ниже четверти порога.
pub fn clan_pirate(v: &View, s: &Ship) -> bool {
    let cfg = &v.w.rules.balance.risk;
    unarmed_with_enemy(v, s)
        || v.hull_points(s).is_some_and(|(w, hp)| {
            (hp * cfg.clan_div < w * cfg.clan_mul && hp < cfg.clan_high) || hp < cfg.clan_low
        })
        || losing_to_chaser(v, s, cfg.clan_risk)
}

/// Страх военного: корпус `< 30 %` и `< 200`, или `< 130`, или враг идёт на него и он проигрывает при корпусе ниже
/// половины порога.
pub fn military(v: &View, s: &Ship) -> bool {
    let cfg = &v.w.rules.balance.risk;
    unarmed_with_enemy(v, s)
        || v.hull_points(s).is_some_and(|(w, hp)| {
            (hp * cfg.army_div < w * cfg.army_mul && hp < cfg.army_high) || hp < cfg.army_low
        })
        || losing_to_chaser(v, s, cfg.army_risk)
}

/// Страх корабля по его виду, без смены врага и давления набега ([`recount`] — с ними).
pub fn of(v: &View, s: &Ship) -> bool {
    match s.look.label {
        LABEL_TRANSPORT => trader(v, s),
        LABEL_RANGER => ranger(v, s),
        LABEL_PIRATE if s.look.pirate_kind == 0 => independent_pirate(v, s),
        LABEL_PIRATE => clan_pirate(v, s),
        LABEL_MILITARY => military(v, s),
        _ => false,
    }
}
