//! Сбор предметов: какой предмет звезды корабль берёт и в какую точку летит.
//!
//! Тяг генератора нет. Вызов с лимитом ходов: обход предметов звезды по порядку списка, потом летящих; допущенные в
//! радиусе крюка только заносятся в список подбора; допущенные дальше — кандидаты, лучший выбирается по ходу обхода.

use super::queue::Goal;
use super::tree::Tree;
use super::view::*;
use crate::aidata::AiItem;
use crate::model::*;
use crate::path::{Pt, dist};
use crate::speed::HULL;

/// Свободное место в трюме: вес корпуса минус занятое оборудованием, артефактами и товаром.
pub fn free_space(s: &Ship) -> i32 {
    let hull = s
        .gear
        .equipment
        .iter()
        .find(|i| i.kind == HULL)
        .map_or(0, |h| h.size);
    let used: i32 = s
        .gear
        .equipment
        .iter()
        .filter(|i| i.kind != HULL)
        .chain(s.gear.artifacts.iter())
        .map(|i| i.size)
        .sum();
    hull - used - s.gear.cargo as i32
}

/// Свободное место, запомненное последним полным пересчётом; ещё не запомнено —
/// свежее.
pub fn noted_space(s: &Ship) -> i32 {
    (s.ai.measures.and_then(|m| m.free)).unwrap_or_else(|| free_space(s))
}

/// Точка подбора: положение предмета со смещением `(±h/2, ±h/2)` в сторону корабля: знак по
/// `x` отрицательный, если предмет левее корабля, иначе положительный; по `y` отрицательный, если предмет выше.
pub fn pickup_point(item: Pt, ship: Pt, hook: i32) -> Pt {
    let half = f64::from(hook / 2);
    let sx = if item.0 < ship.0 { -half } else { half };
    let sy = if item.1 < ship.1 { -half } else { half };
    (item.0 + sx, item.1 + sy)
}

/// Кто собирает: вид определяет, какие далёкие предметы берутся.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Collector {
    Ranger,
    Pirate,
    /// Флагман военных: `30·скорость ≥ расстояние` или правило цены;
    /// какие предметы он берёт — [`kind_accepts`].
    Flagship,
}

/// Желаемое свободное место: клан — `trunc(линейно(вес корпуса; 250→10, 1000→50))`, независимый пират 30…150.
pub fn desired_free(v: &View, s: &Ship, clan: bool) -> i32 {
    let cfg = &v.w.rules.balance.collect;
    let w = v.hull_points(s).map_or(0, |h| h.0);
    let (a, b) = if clan {
        (cfg.clan_small, cfg.clan_large)
    } else {
        (cfg.small, cfg.large)
    };
    crate::speed::lerp_clamped(f64::from(w), cfg.hull_min, a, cfg.hull_max, b).trunc() as i32
}

/// Текущее богатство корабля: деньги + цены всех
/// предметов снаряжения (с корпусом) + цены артефактов + суммарная стоимость груза; не сглаженное из сейва.
pub fn current_wealth(s: &Ship) -> f64 {
    let gear: f64 = s
        .gear
        .equipment
        .iter()
        .chain(s.gear.artifacts.iter())
        .map(|i| f64::from(i.price))
        .sum();
    let cargo: f64 = s.ai.cargo.iter().map(|c| f64::from(c.cost)).sum();
    f64::from(s.ai.money) + gear + cargo
}

impl World {
    /// Богатство корабля — одна величина для долей богатства и награды задания `W`: [`current_wealth`]; у корабля человека ещё все предметы его склада и вся сумма
    /// вклада к выдаче (с процентами, предел 10⁸, `talk/bank.rs`); итог не больше `i32::MAX`.
    pub fn ship_wealth(&self, s: &Ship) -> f64 {
        let mut w = current_wealth(s);
        if s.human || s.player.is_some() {
            let stored: f64 = self
                .stored_items
                .iter()
                .filter(|x| x.ship == s.id)
                .map(|x| f64::from(x.item.price))
                .sum();
            w += stored + crate::talk::deposit_accrued(&s.ai.bank) as f64;
        }
        w.min(f64::from(i32::MAX))
    }
}

/// Скорость корабля для сбора — по формуле, не сглаженная из сейва.
pub fn speed_now(v: &View, s: &Ship) -> f64 {
    v.w.day_speed(s)
}

/// Берёт ли корабль предмет на расстоянии `d` (скорость `speed`, богатство `wealth` — текущие).
fn accepts(v: &View, who: Collector, speed: f64, wealth: f64, it: &AiItem, d: f64) -> bool {
    let cfg = &v.w.rules.balance.collect;
    let sp = speed.max(1.0);
    let by_price = || {
        let share = crate::speed::lerp_clamped(d / sp, 1.0, cfg.near, cfg.days, cfg.far);
        f64::from(it.price) >= share * wealth
    };
    match who {
        Collector::Pirate => matches!(it.kind, 2 | 3 | 5 | 6 | 7) || 2.0 * speed >= d || by_price(),
        Collector::Ranger => {
            if it.kind == 69 {
                return it.size >= cfg.size || d / sp <= cfg.turns;
            }
            cfg.range * speed >= d || by_price()
        }
        Collector::Flagship => cfg.flag_range * speed >= d || by_price(),
    }
}

/// Сила крюка корабля с бонусом `bonHook` (без годного крюка — 0).
pub(crate) fn hook_power(v: &View, s: &Ship) -> i32 {
    v.hook(s).map_or(0, |h| v.w.hook_strength(s, h))
}

/// Крюк корабля может поднять предмет, и корабль берёт его в учёт: [`takes`], и не в списке «недавно выброшенных» этим
/// кораблём.
fn liftable(w: &World, s: &Ship, power: i32, i: &AiItem) -> bool {
    !s.ai.dropped.contains(&i.id) && takes(w, s, power, i)
}

/// Захват силы `power` корабля ИИ «может взять» предмет: не спутник (вид 73), по силе крюка;
/// именной предмет скрипта, «пример астероида» и помеченный «уничтожить» NPC не берёт, как и крюк
/// ([`crate::aim::hook_takes`]).
fn takes(w: &World, s: &Ship, power: i32, i: &AiItem) -> bool {
    i.kind != 73
        && i.size <= power.max(0)
        && w.ai.space_gear.get(&i.id).is_none_or(|g| g.destroy <= 0)
        && !crate::aim::named_script_item(w, i.id)
        && !crate::aim::example_asteroid(w, s.star, i.id, i.kind)
}

/// Предметы звезды, которые крюк может поднять и корабль берёт в учёт: список звезды, потом летящие.
fn candidates<'a>(v: &'a View, s: &'a Ship) -> impl Iterator<Item = (&'a AiItem, bool)> + 'a {
    let st = v.w.stars.get(&s.star);
    let power = hook_power(v, s);
    let regular = st
        .into_iter()
        .flat_map(|st| st.ai.items.iter().map(|i| (i, false)));
    let flying = st
        .into_iter()
        .flat_map(|st| st.ai.flying.iter().map(|i| (i, true)));
    // Груз, выпавший по вымогательству в ходах раньше, — тоже «летящий».
    let dropped = v.flying_extra(s.star).iter().map(|i| (i, true));
    regular
        .chain(flying)
        .chain(dropped)
        // Спутники (вид 73) и неподъёмное NPC не берёт.
        .filter(move |(i, _)| liftable(v.w, s, power, i))
}

/// Вид корабля принимает предмет в список подбора: пираты и рейнджеры — любой;
/// флагман военных — протоплазму и, у пилотов рас 1…3, останки доминаторов; обычный военный — ничего; станции
/// 6…13 — товары и снаряжение не доминаторов, у «Доминиона» свой набор; торговцы, лайнеры, дипломаты и
/// доминаторы — никогда.
fn kind_accepts(v: &View, o: &Ship, it: &AiItem) -> bool {
    match o.look.label {
        LABEL_PIRATE | LABEL_RANGER => true,
        LABEL_MILITARY => {
            o.is_military_flagship()
                && (it.kind == 69
                    || (1..=3).contains(&o.race)
                        && (v.w.ai.space_gear.get(&it.id))
                            .is_some_and(crate::ship_support::dominator_remains))
        }
        _ if kind_of(o) == 12 => matches!(it.kind, 0..=22 | 26..=34 | 36..=68 | 71),
        _ => {
            (6..=13).contains(&kind_of(o))
                && (it.kind <= 7 || (42..=68).contains(&it.kind))
                && v.w
                    .ai
                    .space_gear
                    .get(&it.id)
                    .is_none_or(|g| i32::from(g.owner) != OWNER_DOMINATORS)
        }
    }
}

/// Корабль может занести предмет звезды в свой список подбора: крюк надет,
/// исправен и годен по технологии, скорость больше 0, предмет в радиусе крюка, поднимается крюком, не в «недавно
/// выброшенных», вид корабля его принимает. «Стоит брать» проверяет вызывающий.
fn may_list(v: &View, o: &Ship, it: &AiItem) -> bool {
    v.hook(o).is_some()
        && speed_now(v, o) > 0.0
        && kind_accepts(v, o, it)
        && liftable(v.w, o, hook_power(v, o), it)
        && v.hook_range(o)
            .is_some_and(|r| dist((o.x, o.y), (it.x, it.y)) <= f64::from(r))
}

/// Список «что подобрать» пирата в начале хода: прежний и предметы звезды в
/// радиусе крюка, которые «стоит брать» (вес занятого растёт с каждым занесённым).
pub fn pickup_list(v: &View, s: &Ship) -> Vec<u32> {
    let mut list = s.ai.pickups.clone();
    let Some(st) = v.w.stars.get(&s.star) else {
        return list;
    };
    let free = free_space(s);
    let mut taken = taken_weight(v, s, &list);
    let (spare_w, spare_c) = spare(s);
    let spare_rate = spare_c / f64::from(spare_w.max(1));
    for it in &st.ai.items {
        if list.contains(&it.id) || !may_list(v, s, it) {
            continue;
        }
        if worth(it, false, free, taken, spare_w, spare_rate) || worn_better(v, s, it, free) {
            list.push(it.id);
            taken += it.size;
        }
    }
    list
}

/// «Подбирать ближние предметы» состояния скрипта: в список `list` — все предметы звезды в радиусе крюка, которые он может взять и которые
/// «стоит брать»; вид корабля, «недавно выброшенные» и скорость не проверяются. Корабль — в космосе, крюк годен.
pub(crate) fn add_near(v: &View, s: &Ship, list: &mut Vec<u32>) {
    let (Some(st), Some(range)) = (v.w.stars.get(&s.star), v.hook_range(s)) else {
        return;
    };
    let power = hook_power(v, s);
    let free = free_space(s);
    let mut taken = taken_weight(v, s, list);
    let (spare_w, spare_c) = spare(s);
    let spare_rate = spare_c / f64::from(spare_w.max(1));
    for it in &st.ai.items {
        if !list.contains(&it.id)
            && takes(v.w, s, power, it)
            && dist((s.x, s.y), (it.x, it.y)) <= f64::from(range)
            && (worth(it, false, free, taken, spare_w, spare_rate) || worn_better(v, s, it, free))
        {
            list.push(it.id);
            taken += it.size;
        }
    }
}

/// Вес занятого: суммарный вес предметов звезды (и летящих), которые сейчас в списке подбора.
fn taken_weight(v: &View, s: &Ship, list: &[u32]) -> i32 {
    v.w.stars.get(&s.star).map_or(0, |st| {
        st.ai
            .items
            .iter()
            .chain(st.ai.flying.iter())
            .chain(v.flying_extra(s.star).iter())
            .filter(|i| list.contains(&i.id))
            .map(|i| i.size)
            .sum()
    })
}

/// «Стоит брать»: (а) уже в списке; (б) влезает за вычетом занятого; (в) товар или счётный
/// предмет — хоть сколько-то места; (д) «дороже незанятого»: влезает вместе с ненадетыми и дороже их за единицу веса.
/// Правило (г) «лучше надетого» — [`worn_better`].
fn worth(it: &AiItem, in_list: bool, free: i32, taken: i32, spare_w: i32, spare_rate: f64) -> bool {
    (in_list && free > 0)
        || free - taken >= it.size
        || ((it.kind <= 7 || crate::countables::is_stack(it.kind)) && free - taken > 0)
        || (spare_w + free >= it.size
            && f64::from(it.price) / f64::from(it.size.max(1)) > spare_rate)
}

/// Только условия (а)–(д), без проверки доступности крюком.
pub(crate) fn worth_for_ship(v: &View, s: &Ship, it: &AiItem) -> bool {
    let free = free_space(s);
    let list = &s.ai.pickups;
    let (weight, cost) = spare(s);
    worth(
        it,
        list.contains(&it.id),
        free,
        taken_weight(v, s, list),
        weight,
        cost / f64::from(weight.max(1)),
    ) || worn_better(v, s, it, free)
}

fn worn_better(v: &View, s: &Ship, it: &AiItem, free: i32) -> bool {
    v.w.ai
        .space_gear
        .get(&it.id)
        .is_some_and(|g| super::buy::better_than_worn(v, s, g, free))
}

/// Сумма веса и цены ненадетого снаряжения без корпуса.
fn spare(s: &Ship) -> (i32, f64) {
    s.gear
        .equipment
        .iter()
        .filter(|i| i.kind != HULL && !i.installed)
        .fold((0, 0.0), |(w, c), i| (w + i.size, c + f64::from(i.price)))
}

/// Та же точка в пределах точности `f32`, в которой игра хранит точки приказов и положения предметов.
fn same_point(a: Pt, b: Pt) -> bool {
    a.0 as f32 == b.0 as f32 && a.1 as f32 == b.1 as f32
}

/// У уже ходивших кораблей, в том числе станций, слой хранит фактический список подбора.
fn neighbours<'a>(v: &'a View, s: &'a Ship) -> impl Iterator<Item = &'a Ship> {
    v.ships_in(s.star)
        .iter()
        .filter(|&&id| id != s.id)
        .filter_map(|id| v.ship(*id))
}

/// Правило «нацелено» для обычного предмета звезды: если предмет лежит в списках подбора
/// двух и больше других кораблей звезды, он допускается, только если корабль дойдёт до него раньше всех. Список
/// корабля, ещё не ходившего в этот день (номер в списке звезды меньше), — как в сейве; у уже сходившего — новый список из слоя [`View`]. «Раньше всех» нарушает любой другой корабль в космосе
/// звезды со скоростью не меньше 1, чья «точка приказа» (у сходивших — новая) — его собственная точка подбора этого
/// предмета и кто дойдёт до предмета быстрее: `расстояние / скорость` меньше нашего. Вид приказа не
/// проверяется: снятие и «следовать» точку не стирают ([`Order::keeping_point`]).
fn contested_ok(v: &View, s: &Ship, it: &AiItem, d: f64, speed: f64) -> bool {
    let targeted = neighbours(v, s)
        .filter(|o| o.ai.pickups.contains(&it.id))
        .count();
    if targeted < v.w.rules.balance.collect.others {
        return true;
    }
    let mine = d / speed;
    !neighbours(v, s).any(|o| {
        let os = speed_now(v, o);
        v.in_space(o)
            && os >= 1.0
            && v.hook_range(o).is_some_and(|h| {
                same_point(
                    pickup_point((it.x, it.y), (o.x, o.y), h),
                    (o.order.x, o.order.y),
                )
            })
            && dist((o.x, o.y), (it.x, it.y)) / os < mine
    })
}

/// Вызов сбора предметов с лимитом `limit` ходов. Выдаёт или снимает приказ полёта; возвращает
/// «после вызова приказ — полёт». Без годного крюка или при скорости < 1 приказ не трогается, а итог — «нет», даже когда
/// он — полёт: корабль идёт дальше по дереву.
///
/// Список подбора на входе — список корабля после занесения предметов в радиусе крюка в начале хода: все вызывающие делают это до сбора. «Вес занятого» — суммарный вес
/// предметов звезды, которые сейчас в этом списке, вместе с занесёнными по ходу обхода (п. 2).
pub fn collect(v: &View, s: &Ship, tree: &mut Tree, limit: i64, who: Collector) -> bool {
    let mut list = pickup_list(v, s);
    collect_into(v, s, tree, limit, who, &mut list)
}

/// Есть ли в звезде «подбираемый предмет» для рейнджера: лежащий, не летящий; крюк годен и может его взять, предмет «стоит брать», его нет в
/// списке подбора ни у одного другого корабля звезды, расстояние допустимо.
/// «Недавно выброшенные» и радиус крюка не проверяются. Тяг нет.
pub fn has_pickable(v: &View, s: &Ship) -> bool {
    if v.hook_range(s).is_none() {
        return false;
    }
    let speed = speed_now(v, s);
    if speed < 1.0 {
        return false;
    }
    let wealth = current_wealth(s);
    let me = (s.x, s.y);
    let free = free_space(s);
    let list = &s.ai.pickups;
    let taken = taken_weight(v, s, list);
    let (spare_w, spare_c) = spare(s);
    let spare_rate = spare_c / f64::from(spare_w.max(1));
    let power = hook_power(v, s);
    let lying = v.w.stars.get(&s.star).map_or(&[][..], |st| &st.ai.items);
    lying.iter().any(|it| {
        let in_list = list.contains(&it.id);
        takes(v.w, s, power, it)
            && (worth(it, in_list, free, taken, spare_w, spare_rate) || worn_better(v, s, it, free))
            && accepts(
                v,
                Collector::Ranger,
                speed,
                wealth,
                it,
                dist(me, (it.x, it.y)),
            )
            && !neighbours(v, s).any(|o| o.ai.pickups.contains(&it.id))
    })
}

/// Вызов сбора со списком подбора `list` на входе; предметы в радиусе крюка, прошедшие проверки, заносятся в него.
pub fn collect_into(
    v: &View,
    s: &Ship,
    tree: &mut Tree,
    limit: i64,
    who: Collector,
    list: &mut Vec<u32>,
) -> bool {
    let cfg = &v.w.rules.balance.collect;
    let Some(hook) = v.hook_range(s) else {
        return false;
    };
    let speed = speed_now(v, s);
    if speed < 1.0 {
        return false;
    }
    let wealth = current_wealth(s);
    let me = (s.x, s.y);
    let free = free_space(s);
    let mut taken = taken_weight(v, s, list);
    let (spare_w, spare_c) = spare(s);
    let spare_rate = spare_c / f64::from(spare_w.max(1));
    let mut best: Option<(&AiItem, f64)> = None;
    for (it, flying) in candidates(v, s) {
        // Флагман берёт только то, что принимает его вид (протоплазму), и только при свободном месте > 0.
        if matches!(who, Collector::Flagship)
            && !((free > 0 || it.kind != 69) && kind_accepts(v, s, it))
        {
            continue;
        }
        let in_list = list.contains(&it.id);
        // «Стоит брать»: (а) уже в списке; (б) влезает за вычетом занятого; (в) товар или счётный предмет — хоть
        // сколько-то места; (г) лучше надетого; (д) «дороже незанятого»: влезает вместе с ненадетыми и дороже их за
        // единицу веса.
        if !(worth(it, in_list, free, taken, spare_w, spare_rate) || worn_better(v, s, it, free)) {
            continue;
        }
        let d = dist(me, (it.x, it.y));
        if !flying && !contested_ok(v, s, it, d, speed) {
            continue;
        }
        if !flying && d <= f64::from(hook) {
            if !in_list {
                list.push(it.id);
                taken += it.size;
            }
            continue;
        }
        if d / speed > limit as f64 {
            continue;
        }
        if !accepts(v, who, speed, wealth, it, d)
            || (tree.absolute && tree.kind() != OrderKind::Fly)
        {
            continue;
        }
        let better = match best {
            None => true,
            Some((b, bd)) => {
                let (pb, pi) = (f64::from(b.price), f64::from(it.price));
                (cfg.advantage * pb < pi && pb > cfg.share * wealth)
                    || (cfg.closer * d < bd && pb < cfg.difference * pi)
            }
        };
        if better {
            best = Some((it, d));
        }
    }
    if let Some((it, _)) = best {
        let p = pickup_point((it.x, it.y), me, hook);
        // Прежний приказ-полёт на ту же точку остаётся как есть.
        tree.set(Goal::Fly(p), false);
        true
    } else {
        if tree.kind() == OrderKind::Fly {
            tree.clear();
        }
        false
    }
}
