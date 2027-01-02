//! Корабль на планете или у станции: остаться (ремонт корпуса, тюрьма, гарнизон) или взлететь;
//! торговля товарами транспортов и пиратов до взлёта; шаг «покупка
//! снаряжения» — набор предложений планеты или станции вида 6…13 и покупка.

use super::military::patrol_day_with;
use super::queue::Goal;
use super::rng::ShipRng;
use super::shop::Seller;
use super::view::*;
use super::{Act, Patch, progress, trade};
use crate::model::*;

/// Досрочное освобождение: в звезде идёт бой, и доминаторы были в
/// ней вчера или сегодня (третий счётчик звезды, `seen_days[0] ≥ день − 1`).
fn prison_released(v: &View, s: &Ship) -> bool {
    v.w.stars
        .get(&s.star)
        .is_some_and(|st| st.ai.battle && st.ai.seen_days[0] >= v.day() as i32 - 1)
}

fn pirate_arrest(v: &View, s: &Ship, p: &Planet, rng: &mut ShipRng) -> bool {
    // В бою с недавним присутствием доминаторов отпускают и до первого задержания
    // (pg302b_B, Данио, пират 859 и военный 364). Нет ни срока, ни пробы U.
    if prison_released(v, s) {
        return false;
    }
    let hunted =
        v.w.ships
            .values()
            .chain(v.w.garrison.values().flatten())
            .any(|x| x.look.label == LABEL_MILITARY && x.ai.home == p.id && x.ai.enemy == s.id);
    if hunted {
        return true;
    }
    let u = rng.unit();
    u < v.w.rules.balance.on_ground.prison
        || super::ranger::planet_relation_any(v, p, s) < v.w.rules.balance.risk.hostile
}

/// Задержание рейнджера на планете владельца 0…4 или 7, в том числе пиратской: отношение
/// планеты к нему враждебное или какой-либо воин этой планеты (в космосе или в гарнизоне) считает его врагом. Тяг нет.
fn ranger_arrest(v: &View, s: &Ship, p: &Planet) -> bool {
    super::ranger::planet_relation_any(v, p, s) < v.w.rules.balance.risk.hostile
        || v.w
            .ships
            .values()
            .chain(v.w.garrison.values().flatten())
            .any(|x| x.look.label == LABEL_MILITARY && x.ai.home == p.id && x.ai.enemy == s.id)
}

/// Остаток срока сидящего: при «бое при доминаторах», а у пирата и на пиратской планете —
/// сразу 0, иначе −1.
fn term_left(v: &View, s: &Ship) -> u32 {
    let haven = s.look.label == LABEL_PIRATE
        && s.planet
            .and_then(|p| v.w.planets.get(&p))
            .is_some_and(|p| p.owner == OWNER_PIRATES);
    if haven || prison_released(v, s) {
        0
    } else {
        s.ai.prison.saturating_sub(1)
    }
}

/// Корабль со сроком `days`: положение пересчитано сразу — в тюрьме «нейтральный», в день
/// освобождения обычное, до дел на планете.
fn with_term(v: &View, s: &Ship, days: u32, patch: &mut Patch) -> Ship {
    let mut t = s.clone();
    t.ai.prison = days;
    patch.prison = Some(days);
    if patch.arrest.is_some() {
        (t.ai.system_wins[1], t.ai.system_wins[2]) = (0, 0);
    }
    if let Some(x) = v.w.standing_of(&t)
        && x != t.ai.standing
    {
        t.ai.standing = x;
        patch.standing = Some(x);
    }
    t
}

/// Срок тюрьмы рейнджера и пирата под скриптом: на планете и при сроке > 0 — по
/// обычному правилу; распорядка планеты, нового задержания и тяг в эти сутки нет.
pub(crate) fn script_prison(v: &View, s: &Ship, patch: &mut Patch) {
    if s.ai.prison > 0 && s.planet.is_some() && matches!(s.look.label, LABEL_RANGER | LABEL_PIRATE)
    {
        let left = term_left(v, s);
        if left > 0 {
            patch.prison = Some(left);
        } else {
            with_term(v, s, left, patch);
        }
    }
}

/// Лечение корпуса ремонтным дроидом в общей части суток: корпус повреждён, дроид надет,
/// исправен и годен по технологии — две тяги `U` генератора корабля, корпус получает `min(очки, вес − прочность)`
/// (очки — с бонусом вида 6, как в космосе: `super::droid_repair`). Проверка блокировки (первая `U`) не прошла — второй
/// тяги и износа нет, лечат только артефакты-дроиды.
///
/// Повтор суток в тот же день суточную часть пропускает.
pub(crate) fn droid(v: &View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch) {
    if patch.rerun {
        return;
    }
    if let Some(hp) = super::droid_repair(v, s) {
        if super::blocks_droid(v, s, rng.unit()) {
            patch.hull_hp = super::artifact_heal(v, s);
        } else {
            // У доминатора дроид не изнашивается — тяги износа нет, как в космосе.
            if s.look.label != LABEL_DOMINATOR {
                patch.droid_wear = super::droid_wear(v, s, rng.unit());
            }
            patch.hull_hp = Some(hp);
        }
    }
    patch.leak = super::leak(v, s, rng);
}

/// Во время боя ремонт не задерживает корабль, если уже восстановлено по пятой части корпуса на каждого своего в
/// обычном космосе звезды. Свои — рейнджеры (и игроки), торговцы, военные и
/// пираты, у которых ответ «владелец — раса 0…4?» тот же, что у чинящегося; пираты с владельцем-расой, доминаторы,
/// станции и дроны не считаются. Положение и отношения не смотрятся.
pub(super) fn battle_departure(v: &View, s: &Ship, hp: i32, size: i32) -> bool {
    if size <= 0 || !v.w.stars.get(&s.star).is_some_and(|st| st.ai.battle) {
        return false;
    }
    let ours = |o: &Ship| match o.look.label {
        LABEL_PIRATE => !coalition(o.owner) && !coalition(s.owner),
        LABEL_RANGER | LABEL_TRANSPORT | LABEL_MILITARY => coalition(o.owner) == coalition(s.owner),
        _ => (o.human || o.player.is_some()) && coalition(o.owner) == coalition(s.owner),
    };
    let quota = (i64::from(hp.max(0)) * 5 / i64::from(size)) as usize;
    v.ships_in(s.star)
        .iter()
        .filter_map(|&id| v.ship(id))
        .filter(|o| o.id != s.id && v.in_space(o) && ours(o))
        .nth(quota)
        .is_none()
}

/// Ремонт корпуса на 10 % веса в сутки (после лечения дроидом, если оно было): `Some(true)` — может продолжать ход, `Some(false)` — остаётся и чинится («занят»), `None` — корпус цел.
fn repair(v: &View, s: &Ship, patch: &mut Patch) -> Option<bool> {
    let (w, hp) = v.hull_points(s)?;
    let hp = patch.hull_hp.unwrap_or(hp);
    if hp >= w {
        return None;
    }
    let step = w / v.w.rules.balance.on_ground.piece;
    if hp + step > w {
        patch.hull_hp = Some(w);
        Some(true)
    } else {
        patch.hull_hp = Some(hp + step);
        Some(battle_departure(v, s, hp + step, w))
    }
}

/// Второй за сутки ремонт военного на родной планете при тревоге — тем же правилом, что в его
/// ход: новая прочность корпуса, если менялась, и «занят» — остаётся чиниться.
pub(super) fn alarm_repair(v: &View, s: &Ship) -> (Option<i32>, bool) {
    let mut patch = Patch::default();
    let busy = repair(v, s, &mut patch) == Some(false);
    (patch.hull_hp, busy)
}

pub(crate) fn under_script(v: &View, s: &Ship) -> bool {
    v.w.under_script(s)
}

/// Сутки стоянки ведёт скрипт: корабль привязан к нему, и при этом вид состояния
/// не 5 либо стоит абсолютный приказ. Замок без привязки дел не отменяет: торговля, починка, покупки и тяги идут каждые
/// сутки, не ставится только приказ.
fn held(v: &View, s: &Ship) -> bool {
    (v.w.script_bound_to(s.id) || v.w.ai.script_ships.iter().any(|b| b.ship == s.id))
        && under_script(v, s)
}

/// Планета, на которой корабль торгует: жилая коалиционная или пиратская, корабль не под скриптом.
fn market<'w>(v: &View<'w>, s: &Ship, planet: Option<&'w Planet>) -> Option<&'w Planet> {
    planet.filter(|p| trade::trade_planet(p) && !held(v, s))
}

/// Продавец шага «покупка снаряжения»: планета владельца 0…4 или 7 либо станция вида 6…13, к которой корабль
/// пристыкован.
fn seller<'a>(v: &'a View, s: &Ship, planet: Option<&'a Planet>) -> Option<Seller<'a>> {
    if let Some(p) = planet {
        return matches!(p.owner, 0..=4 | 7).then_some(Seller::Planet(p));
    }
    let st = v.ship(s.docked?)?;
    (6..=13)
        .contains(&st.ship_type)
        .then_some(Seller::Station(st))
}

/// Протоплазма сдаётся узлами, а не продаётся: рейнджер у центра рейнджеров, «дней без
/// игрока» > 100 или флагман военных.
fn keeps_nodes(v: &View, s: &Ship) -> bool {
    let at_rc = s
        .docked
        .is_some_and(|b| s.planet.is_none() && v.w.station_kind(b) == "RC");
    (s.look.label == LABEL_RANGER && at_rc)
        || s.ai.no_player_days > v.w.rules.balance.on_ground.alone
        || (s.look.label == LABEL_MILITARY && s.ai.sub_kind == 1)
}

/// Продажа снятого дошла до протоплазмы у корабля из исключения ([`keeps_nodes`]) — вместо неё сдача всей протоплазмы и
/// тренировка навыков. Защищены все стопки — сдачи нет.
pub(super) fn surrender_removed(v: &View, s: &mut Ship) -> bool {
    let due = (s.gear.equipment.iter().skip(1)).any(|i| {
        i.kind == crate::countables::PROTOPLASM && !i.installed && !super::buy::protected(v.w, i)
    });
    due && keeps_nodes(v, s) && super::buy::surrender_nodes(v, s) > 0
}

pub(super) fn sell_removed(v: &View, s: &mut Ship) -> Vec<u32> {
    let trade = super::buy::skill(v, s, 3);
    let nodes_kept = keeps_nodes(v, s);
    let sells = |i: &GearItem| {
        !i.installed && !super::buy::protected(v.w, i) && !(i.kind == 69 && nodes_kept)
    };
    let mut sold = Vec::new();
    let mut sell = |s: &mut Ship, it: GearItem| {
        let price = super::buy::residual_with(&v.w.rules.balance.factors, &it, trade);
        s.ai.money = (i64::from(s.ai.money) + price).clamp(0, i64::from(u32::MAX)) as u32;
        sold.push(it.id);
        super::buy::note_sale(v, s, &it);
    };
    // Первый предмет трюма — корпус корабля, он не продаётся.
    let mut k = 1;
    while let Some(i) = s.gear.equipment.get(k) {
        if sells(i) {
            let it = s.gear.equipment.remove(k);
            sell(s, it);
        } else {
            k += 1;
        }
    }
    let mut k = 0;
    while let Some(i) = s.gear.artifacts.get(k) {
        if sells(i) {
            let it = s.gear.artifacts.remove(k);
            sell(s, it);
        } else {
            k += 1;
        }
    }
    sold
}

/// Итог дел без покупки: снаряжение и деньги корабля `s` как есть.
fn unbought(v: &View, s: &Ship) -> super::buy::Bought {
    super::buy::Bought {
        equipment: s.gear.equipment.clone(),
        artifacts: None,
        nodes_in: None,
        money: s.ai.money,
        wealth: s.ai.wealth,
        smooth: s.ai.smooth,
        next_item_id: v.next_item_id(),
        bought: Vec::new(),
        sold: Vec::new(),
        taken: Vec::new(),
        wear_log: Default::default(),
    }
}

/// «Надеть лучшее» и оптимизация трюма: сразу после починки —
/// до продажи груза, прогресса и ремонта корпуса, поэтому и в сутки, «занятые» ремонтом. Раскладка;
/// лишнее надетое при нехватке желаемого места; снятое — продать (протоплазма в исключениях — сдача узлами с
/// тренировкой, [`surrender_removed`]); места всё ещё не хватает — товары месту стоянки. Корабль под скриптом шага не
/// делает. Итог — корабль после них (в `patch` — снаряжение, деньги, сделки); ничего не изменилось — `None`.
fn optimize(v: &View, s: &Ship, planet: Option<&Planet>, patch: &mut Patch) -> Option<Ship> {
    if held(v, s) {
        return None;
    }
    let mut cur = s.clone();
    let mut changed = super::buy::arrange(v, &mut cur);
    let mut sold = super::buy::shed_excess(v, &mut cur);
    if surrender_removed(v, &mut cur) {
        patch.nodes_in = Some(super::buy::NodesIn::of(&cur));
        changed = true;
    }
    sold.extend(sell_removed(v, &mut cur));
    patch.wear_log.append(&mut cur.ai.wear_log);
    if let Some(t) = trade::sell_overload(v, &cur, seller(v, s, planet), patch.trade.as_ref()) {
        load_trade(&mut cur, &t);
        patch.trade = Some(t);
        changed = true;
    }
    if !changed && sold.is_empty() {
        return None;
    }
    if cur.gear.artifacts != s.gear.artifacts {
        patch.artifacts = Some(cur.gear.artifacts.clone());
    }
    let b = patch.bought.get_or_insert_with(|| unbought(v, &cur));
    b.equipment.clone_from(&cur.gear.equipment);
    b.money = cur.ai.money;
    b.sold.extend(sold);
    Some(cur)
}

/// Трюм и деньги корабля после сделок `t`.
fn load_trade(s: &mut Ship, t: &trade::Trade) {
    (s.ai.cargo, s.ai.money, s.gear.cargo) = (t.cargo, t.money, t.weight);
}

/// Торговля товарами посадки: итог `next` — поверх продажи перегруза, деньги — и в итог починки и оптимизации. Возвращает
/// корабль после сделок.
fn traded(s: &Ship, next: Option<trade::Trade>, patch: &mut Patch) -> Ship {
    let mut cur = s.clone();
    patch.trade = trade::after(patch.trade.take(), next);
    if let Some(t) = &patch.trade {
        load_trade(&mut cur, t);
        if let Some(b) = &mut patch.bought {
            b.money = t.money;
        }
    }
    cur
}

/// Шаг «покупка снаряжения»: корабль не под скриптом, продавец —
/// планета или станция. Звезда не игрока — продавец выдумывает набор предложений: на планете покупают транспорт и пират, у станции — пират
/// и воин (`super::buy`, повтор наборов); рейнджер — только тяги одного набора; торговец до станции не доходит. `s` —
/// корабль после починки, оптимизации и торговли. После покупки на планете — доход лайнера и дипломата.
fn buy(v: &View, s: &Ship, planet: Option<&Planet>, rng: &mut ShipRng, patch: &mut Patch) {
    // Воин у станции уже тренировался перед ремонтом корпуса.
    if buy_then(v, s, planet, None, patch) && s.look.label != LABEL_MILITARY {
        land_finish(v, s, planet, rng, patch);
    }
}

/// Покупка без конца дел посадки ([`land_finish`]: прогресс, тренировка). Рейнджер на планете заканчивает дела сам — после
/// покупки товара и незаконных сделок ([`illegal_deals`]). `stored` — богатство до платы за заправку. `true` — покупка была (корабль не под сценарием, продавец есть).
fn buy_then(
    v: &View,
    s: &Ship,
    planet: Option<&Planet>,
    stored: Option<i32>,
    patch: &mut Patch,
) -> bool {
    if held(v, s) {
        return false;
    }
    let Some(seller) = seller(v, s, planet) else {
        return false;
    };
    let sets = v.offer_sets;
    let buyer = match seller {
        Seller::Planet(_) => matches!(s.look.label, LABEL_TRANSPORT | LABEL_PIRATE | LABEL_RANGER),
        Seller::Station(_) => {
            matches!(s.look.label, LABEL_PIRATE | LABEL_MILITARY | LABEL_RANGER)
        }
    };
    if buyer {
        // Корабль и после ремонта корпуса.
        let mut cur = s.clone();
        if let Some(hp) = patch.hull_hp
            && let Some(h) = cur
                .gear
                .equipment
                .iter_mut()
                .find(|i| i.kind == crate::speed::HULL)
        {
            h.hp = hp;
        }
        if sets {
            // Ранний прогресс (у станции до покупки) уже мог выдать опыт от генератора галактики.
            let mut draws = seller.draws(v);
            if let Some(g) = patch.progress.as_ref().and_then(|p| p.galaxy_rng) {
                draws[2] = g;
            }
            let (offers, bought) =
                super::buy::purchase_stored(v, &cur, seller, stored, patch.next_item_id(v), draws);
            // Последнее состояние хранит набор. Если набора нет, остаётся состояние прогресса.
            if !offers.is_empty()
                && let Some(p) = &mut patch.progress
            {
                p.galaxy_rng = None;
            }
            patch.offers = offers;
            if let Some(mut b) = bought {
                patch.wear_log.append(&mut b.wear_log);
                if let Some(n) = b.nodes_in.take() {
                    n.apply(&mut cur);
                    patch.nodes_in = Some(n);
                }
                if let Some(a) = b.artifacts.take() {
                    cur.gear.artifacts.clone_from(&a);
                    patch.artifacts = Some(a);
                }
                cur.gear.equipment = b.equipment.clone();
                crate::model::World::sync_hull_look(&mut cur);
                cur.ai.money = b.money;
                if let Some(early) = &patch.bought {
                    b.sold.splice(0..0, early.sold.iter().copied());
                }
                patch.bought = Some(b);
            }
        }
        if let Seller::Planet(p) = seller
            && s.look.label == LABEL_TRANSPORT
        {
            patch.income = super::buy::income(v, &cur, p);
        }
    } else if sets {
        let set = seller.offer_set(v, s, &seller.draws(v), patch.next_item_id(v));
        patch.offers = set.into_iter().collect();
    }
    true
}

fn illegal_deals(v: &View, s: &Ship, planet: &Planet, rng: &mut ShipRng, patch: &mut Patch) {
    let cfg = &v.w.rules.balance.on_ground;
    if s.look.label != LABEL_RANGER || s.player.is_some() || s.human {
        return;
    }
    let Some(t) = &patch.trade else {
        return;
    };
    let cap = v.w.ai.avg_capital;
    for &sum in &t.illegal {
        let d = crate::econ::rd(crate::econ::remap(
            sum as f64,
            f64::from(cap / cfg.low_div),
            f64::from(cap / cfg.high_div),
            cfg.min_loss,
            cfg.max_loss,
        ));
        patch.planet_relations.push((planet.id, -d));
        if rng.unit() < cfg.crime {
            let a = &mut patch.activity[crate::rank::PIRATE];
            *a = a.saturating_add(cfg.gain);
        }
    }
}

/// Конец дел посадки: корабль после сдачи узлов, сделок, покупки и ремонта; «невидимый прогресс» и тренировка навыков.
fn land_finish(v: &View, s: &Ship, planet: Option<&Planet>, rng: &mut ShipRng, patch: &mut Patch) {
    // Корабль после дел посадки: сдача узлов, сделки, покупка, ремонт корпуса (не купленного).
    let mut t = s.clone();
    if let Some(n) = &patch.nodes_in {
        n.apply(&mut t);
    }
    if let Some(tr) = &patch.trade {
        (t.ai.money, t.ai.cargo, t.gear.cargo) = (tr.money, tr.cargo, tr.weight);
    }
    if let Some(b) = &patch.bought {
        t.gear.equipment = b.equipment.clone();
        if let Some(a) = &patch.artifacts {
            t.gear.artifacts.clone_from(a);
        }
        t.ai.money = b.money;
    }
    if let Some(hp) = patch.hull_hp {
        let fresh: &[u32] = patch.bought.as_ref().map_or(&[], |b| b.bought.as_slice());
        if let Some(h) = t
            .gear
            .equipment
            .iter_mut()
            .find(|i| i.kind == crate::speed::HULL && !fresh.contains(&i.id))
        {
            h.hp = hp;
        }
    }
    // «Невидимый прогресс» — после покупки, перед тренировкой (ремонт корпуса «занят» — до сюда не
    // доходит; законченный в эти сутки ремонт прогресс не отменяет: с таким условием опыт сходится хуже, 22 275 / 24 726
    // против 22 284 / 24 733): торговец и рейнджер на планете, пират на планете и у станции. Рейнджер у станции и воин —
    // в начале дел (`on_ground`).
    let late = match s.look.label {
        LABEL_TRANSPORT | LABEL_RANGER => planet.is_some(),
        LABEL_PIRATE => true,
        _ => false,
    };
    let place = match planet {
        Some(p) => progress::Place::Planet(p),
        None => progress::Place::Station,
    };
    let mut progressed = false;
    if late && let Some(x) = progress::run(v, &t, place, rng, patch) {
        t = x;
        progressed = true;
    }
    if super::buy::train_skills(v, &mut t) || progressed {
        patch.nodes_in = Some(super::buy::NodesIn::of(&t));
    }
}

/// Флагман военных на коалиционной планете или у носителя — станции, а по приказу скрипта и другого корабля: до починки и прочего вся
/// протоплазма трюма, и под запретом выброса или с привязкой к скрипту, сдаётся узлами (опыт ×2) с
/// тренировкой — каждые сутки на месте, и в «занятые» починкой. Итог — корабль после сдачи (в `patch` — узлы и
/// снаряжение без протоплазмы); сдачи нет — `None`.
fn flagship_surrender(v: &View, s: &Ship, patch: &mut Patch) -> Option<Ship> {
    if s.look.label != LABEL_MILITARY || s.ai.sub_kind != 1 || held(v, s) {
        return None;
    }
    let mut t = s.clone();
    if super::buy::surrender_nodes(v, &mut t) == 0 {
        return None;
    }
    patch.nodes_in = Some(super::buy::NodesIn::of(&t));
    patch.bought = Some(unbought(v, &t));
    Some(t)
}

fn military_base(v: &View, s: &Ship, patch: &mut Patch) -> Option<Ship> {
    /// Звание, до которого повышение идёт без оглядки на игрока, и высшее.
    const FREE: u8 = 6;
    const TOP: u8 = 7;
    let at_wb = s.planet.is_none()
        && s.docked.is_some_and(|b| {
            v.ship(b).is_some_and(|x| x.is_station()) && v.w.station_kind(b) == "WB"
        });
    if s.look.label != LABEL_RANGER || !at_wb || !v.w.rules.balance.rank.can_promote(s) {
        return None;
    }
    let led = || {
        crate::scripts::script_player(v.w)
            .and_then(|id| v.ship(id))
            .is_some_and(|p| p.ai.rank >= TOP)
    };
    if s.ai.rank >= FREE && !led() {
        return None;
    }
    let mut t = s.clone();
    t.ai.rank += 1;
    t.ai.rank_points = 0;
    patch.rank = Some((t.ai.rank, t.ai.rank_points));
    Some(t)
}

/// Рейнджер у центра рейнджеров: в
/// начале дел у станции вся протоплазма трюма сдаётся узлами ([`super::buy::surrender_nodes`], с тренировкой), без
/// протоплазмы — только тренировка навыков. Дальше («невидимый прогресс», починка, покупки) — от корабля после них. Итог
/// — корабль после сдачи и тренировки (в `patch` — узлы, при сдаче и снаряжение); ничего не изменилось — `None`.
fn ranger_center(v: &View, s: &Ship, patch: &mut Patch) -> Option<Ship> {
    let at_rc = s.planet.is_none()
        && s.docked.is_some_and(|b| {
            v.ship(b).is_some_and(|x| x.is_station()) && v.w.station_kind(b) == "RC"
        });
    if s.look.label != LABEL_RANGER || !at_rc {
        return None;
    }
    let mut t = s.clone();
    let given = super::buy::surrender_nodes(v, &mut t);
    if given == 0 && !super::buy::train_skills(v, &mut t) {
        return None;
    }
    patch.nodes_in = Some(super::buy::NodesIn::of(&t));
    if given > 0 {
        patch.bought = Some(super::buy::Bought {
            equipment: t.gear.equipment.clone(),
            artifacts: None,
            nodes_in: None,
            money: t.ai.money,
            wealth: s.ai.wealth,
            smooth: s.ai.smooth,
            next_item_id: v.next_item_id(),
            bought: Vec::new(),
            sold: Vec::new(),
            taken: Vec::new(),
            wear_log: Default::default(),
        });
    }
    Some(t)
}

/// Кто как чинит на месте посадки.
#[derive(Clone, Copy, PartialEq)]
enum Mend {
    /// Рейнджер и пират типа 0: надетое, годное по технологии, не орудие «ремонт в узле»; за деньги, если их больше цены
    /// (чинится в любом случае).
    Paid,
    /// Клановый пират: то же бесплатно.
    Free,
    /// Транспорт и военный: любой предмет трюма, и снятый, без проверки технологии и вида орудия, бесплатно.
    All,
}

/// Место чинит артефакты: главная пиратская планета, пиратская и научная база, станция `…_licensed`.
fn mends_artifacts(v: &View, s: &Ship) -> bool {
    s.planet
        .and_then(|p| v.w.planets.get(&p))
        .is_some_and(|p| p.ai.main_pirate)
        || v.w.repair_licensed(s.id)
}

/// Починка корабля `cur`: сломанное или с состоянием ниже `limit` — до 100 %; снаряжение с конца трюма, затем
/// надетые артефакты с начала списка — где место их чинит (`artifacts`), без проверки технологии. `true` — что-то
/// починено.
fn mend_gear(v: &View, cur: &mut Ship, limit: f64, how: Mend, artifacts: bool) -> bool {
    let factors = &v.w.rules.balance.factors;
    let mut money = cur.ai.money;
    let mut changed = false;
    let mut fix = |it: &mut GearItem, price: i64| {
        if how == Mend::Paid && i64::from(money) > price {
            money -= price as u32;
        }
        it.condition = 100.0;
        it.broken = false;
        changed = true;
    };
    let worn = |it: &GearItem| it.broken || it.condition < limit;
    let mut equipment = std::mem::take(&mut cur.gear.equipment);
    for it in equipment.iter_mut().rev() {
        if worn(it)
            && matches!(it.kind, 43..=68 | crate::storage_page::SATELLITE)
            && (how == Mend::All
                || (it.installed && v.w.usable_by_tech(cur, it) && !v.w.node_weapon(it)))
        {
            let price = super::buy::repair_price_with(factors, it);
            fix(it, price);
        }
    }
    cur.gear.equipment = equipment;
    if artifacts {
        for it in cur.gear.artifacts.iter_mut() {
            if it.installed && worn(it) {
                let price = super::buy::artifact_repair_price_with(factors, it);
                fix(it, price);
            }
        }
    }
    cur.ai.money = money;
    changed
}

fn mend(v: &View, s: &Ship, limit: f64, how: Mend, patch: &mut Patch) -> Option<Ship> {
    let mut cur = s.clone();
    if let Some(wear) = patch.droid_wear {
        super::apply_droid_wear(&mut cur, wear);
    }
    if !mend_gear(v, &mut cur, limit, how, mends_artifacts(v, s)) {
        return None;
    }
    patch.droid_wear = None;
    patch.speed_recalc = true;
    if cur.gear.artifacts != s.gear.artifacts {
        patch.artifacts = Some(cur.gear.artifacts.clone());
    }
    patch.bought = Some(super::buy::Bought {
        equipment: cur.gear.equipment.clone(),
        artifacts: None,
        nodes_in: None,
        money: cur.ai.money,
        wealth: s.ai.wealth,
        smooth: s.ai.smooth,
        next_item_id: v.next_item_id(),
        bought: Vec::new(),
        sold: Vec::new(),
        taken: Vec::new(),
        wear_log: Default::default(),
    });
    Some(cur)
}

/// Вторая починка рейнджера у станции — после покупки и «комплекта»: купленное
/// с состоянием ниже порога сразу становится целым, за полную цену ремонта.
fn mend_purchase(v: &View, s: &Ship, limit: f64, patch: &mut Patch) {
    let Some(b) = patch.bought.as_mut() else {
        return;
    };
    let mut cur = s.clone();
    cur.gear.equipment = b.equipment.clone();
    cur.ai.money = b.money;
    if let Some(a) = &patch.artifacts {
        cur.gear.artifacts = a.clone();
    }
    let before = cur.gear.artifacts.clone();
    if !mend_gear(v, &mut cur, limit, Mend::Paid, mends_artifacts(v, s)) {
        return;
    }
    b.equipment = cur.gear.equipment.clone();
    b.money = cur.ai.money;
    if cur.gear.artifacts != before {
        patch.artifacts = Some(cur.gear.artifacts.clone());
    }
    patch.speed_recalc = true;
}

/// Починка на планете. Сначала заправка и её оплата, затем надетые вещи
/// с конца списка. Следующая продажа и выбор снаряжения должны видеть уже починенный комплект.
fn ranger_repair(v: &View, s: &Ship, p: &Planet, patch: &mut Patch) -> Option<Ship> {
    let mut cur = if let Some(mut full) = trade::refueled(v.w, s, p) {
        full.ai.money -= trade::fuel_cost(v.w, s, p) as u32;
        full
    } else {
        s.clone()
    };
    if let Some(wear) = patch.droid_wear {
        super::apply_droid_wear(&mut cur, wear);
    }
    let changed = mend_gear(
        v,
        &mut cur,
        v.w.rules.balance.on_ground.repair,
        Mend::Paid,
        p.ai.main_pirate || mends_artifacts(v, s),
    );
    if !changed {
        return None;
    }
    patch.droid_wear = None;
    patch.speed_recalc = true;
    if cur.gear.artifacts != s.gear.artifacts {
        patch.artifacts = Some(cur.gear.artifacts.clone());
    }
    Some(cur)
}

/// Пират у станции после своих дел: станция в обычном космосе и
/// звезды перелёта нет или станция уже в ней — взлёт (`true`); иначе остаётся без приказа — база увезёт его к цели, — и
/// если станция летит не «домой» (звезда перелёта — не её доминион и цель её приказа 7 — не звезда её доминиона),
/// давление набега +0,05.
fn pirate_leaves_station(v: &View, s: &Ship, patch: &mut Patch) -> bool {
    let Some(st) = s
        .docked
        .filter(|_| s.planet.is_none())
        .and_then(|b| v.ship(b))
    else {
        return true;
    };
    let z = st.ai.station_fly_to.0;
    if v.in_space(st) && (z == 0 || z == st.star) {
        return true;
    }
    let dom = |star: StarId| v.w.stars.get(&star).is_some_and(|x| x.ai.dominion == st.id);
    let home = dom(z) || (st.order.kind == OrderKind::Teleport && dom(st.order.obj));
    if !home {
        patch.pressure = Some(s.ai.pressure + v.w.rules.balance.on_ground.pressure);
    }
    false
}

/// Боезапас ракетницы или торпедного орудия — до полного.
pub(super) fn rearm(it: &mut GearItem) {
    if let Some((left, top)) = &mut it.ammo {
        *left = (*left).max(*top);
    }
}

/// Боезапас надетых орудий корабля, давно не видевшего игрока, пополняется и сам, раз в 50 суток по номеру корабля; у
/// станций и дронов — нет.
pub(crate) fn rearm_due(v: &View, s: &Ship) -> bool {
    const PERIOD: u32 = 50;
    !s.is_station()
        && s.ai.drone.is_none()
        && s.look.label != crate::drone::LABEL_TRANCLUCATOR
        && s.ai.no_player_days > v.w.rules.balance.on_ground.alone
        && v.day().wrapping_add(s.id).is_multiple_of(PERIOD)
}

/// Корабль стоит у станции вида 6…13.
fn at_station(v: &View, s: &Ship) -> bool {
    s.planet.is_none()
        && (s.docked.and_then(|b| v.ship(b))).is_some_and(|b| (6..=13).contains(&b.ship_type))
}

/// Носитель, к которому корабль пристыкован.
fn host<'a>(v: &'a View, s: &Ship) -> Option<&'a Ship> {
    s.docked
        .filter(|_| s.planet.is_none())
        .and_then(|b| v.ship(b))
}

/// Взлёт без дел: с чужой планеты, а от носителя — если он в обычном
/// космосе, иначе приказ снимается. Заправки нет.
fn leave(v: &View, s: &Ship, patch: &mut Patch) -> Act {
    patch.refuel = false;
    lift(v, s)
}

/// Взлёт; носитель не в обычном космосе — приказ снимается.
fn lift(v: &View, s: &Ship) -> Act {
    if s.planet.is_none() && s.docked.is_some() && !host(v, s).is_some_and(|b| v.in_space(b)) {
        Act::Clear
    } else {
        Act::Set(Goal::TakeOff)
    }
}

/// Военная база «в переходе»: звезда перелёта задана, а база ещё не в ней или не в обычном космосе.
pub(crate) fn base_moves(v: &View, b: &Ship) -> bool {
    let z = b.ai.station_fly_to.0;
    b.is_station() && v.w.station_kind(b.id) == "WB" && z != 0 && (b.star != z || !v.in_space(b))
}

/// Корабль остаётся на борту военной базы, которая собралась в перелёт: обычный
/// военный — своей; рейнджер и флагман — только первой такой по списку звёзд и их кораблей.
fn riding(v: &View, s: &Ship) -> bool {
    host(v, s).filter(|b| base_moves(v, b)).is_some_and(|b| {
        (s.look.label == LABEL_MILITARY && s.ai.sub_kind != 1)
            || (v.star_ids.iter())
                .flat_map(|&t| v.ships_in(t))
                .filter_map(|&id| v.ship(id))
                .find(|x| base_moves(v, x))
                .is_some_and(|x| x.id == b.id)
    })
}

pub fn on_ground(v: &View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch) -> Act {
    let cfg = &v.w.rules.balance.on_ground;
    // Ожидающий взлёт: дерево решений проходит заново; если оно снова зовёт взлёт, приказ
    // выдаётся с текущим номером дня, иначе исполняется сохранённый.
    let takeoff = Act::Set(Goal::TakeOff);
    // Доминатор, пристыкованный к Террону, вместо решения помечается к уничтожению — гибель в общей очереди, без
    // выпадения и наград; от Блазера и Келлера взлетает.
    let bosses = &v.w.ai.bosses;
    if s.look.label == LABEL_DOMINATOR
        && s.planet.is_none()
        && s.docked.is_some_and(|d| d != 0 && d == bosses[2])
        && !bosses.contains(&s.id)
    {
        droid(v, s, rng, patch);
        patch.refuel = false;
        patch.to_destroy = true;
        return Act::Keep;
    }
    // Босс вне космоса: общая часть, ремонт по таблице боссов, у Келлера — ещё миссия; взлёта нет.
    if let Some(series) = super::dominator::boss_series(v.w, s.id) {
        droid(v, s, rng, patch);
        patch.refuel = false;
        patch.serviced = true;
        if series == 1 {
            super::dominator::mission(v, rng, patch);
        }
        return Act::Keep;
    }
    let planet = s.planet.and_then(|p| v.w.planets.get(&p));
    match s.look.label {
        LABEL_DOMINATOR => {
            // Сначала общая часть — лечение дроидом с двумя тягами.
            droid(v, s, rng, patch);
            // Чинится и заправляется он только на планете. От Блазера и Келлера взлетает, «Бертор» — от любого носителя;
            // у станции и прочих кораблей обычный стоит, прежний приказ остаётся. Носитель сам не в обычном космосе — взлетать неоткуда.
            if s.planet.is_none() {
                patch.refuel = false;
                let leaves = s.docked.is_some_and(|d| d != 0 && bosses.contains(&d))
                    || s.look.dominator.is_some_and(|d| d.0 == 6);
                return if leaves && host(v, s).is_some_and(|b| v.in_space(b)) {
                    takeoff
                } else {
                    Act::Keep
                };
            }
            if let Some((size, hp)) = v.hull_points(s)
                && hp < size
            {
                patch.hull_hp = Some(size);
            }
            // Надетое снаряжение с состоянием ниже 10 % — до 100 %: в сейвах обеих партий 12 из 12 таких предметов
            // доминаторов на планете, а от 10 % и выше — 0 из 1 909 (`regress_menu_A` 310: 1261, двигатель 8 → 100;
            // `r007tape_A` 343: 1345, радар 6 → 100).
            let mut cur = s.clone();
            let mut changed = false;
            for it in cur.gear.equipment.iter_mut() {
                if it.installed
                    && matches!(it.kind, 43..=68)
                    && (it.broken || it.condition < v.w.rules.balance.on_ground.dominator_mend)
                {
                    it.condition = 100.0;
                    it.broken = false;
                    changed = true;
                }
            }
            if changed {
                if let Some(hp) = patch.hull_hp
                    && let Some(h) = cur
                        .gear
                        .equipment
                        .iter_mut()
                        .find(|i| i.kind == crate::speed::HULL)
                {
                    h.hp = hp;
                }
                patch.speed_recalc = true;
                patch.bought = Some(unbought(v, &cur));
            }
            takeoff
        }
        // Транспорт на планете рас или пиратов: лечение дроидом, починка, оптимизация трюма, ремонт корпуса («занят» — день
        // окончен), торговля товарами, покупка снаряжения, взлёт. На чужой планете и у любого носителя — сразу взлёт.
        LABEL_TRANSPORT => {
            droid(v, s, rng, patch);
            if !planet.is_some_and(trade::trade_planet) {
                return leave(v, s, patch);
            }
            // Починка: всё ниже 20 %, и снятое, бесплатно.
            let mended = mend(v, s, cfg.trader_mend, Mend::All, patch);
            let s = mended.as_ref().unwrap_or(s);
            let sorted = optimize(v, s, planet, patch);
            let s = sorted.as_ref().unwrap_or(s);
            patch.rearm = true;
            if repair(v, s, patch) == Some(false) {
                return Act::Keep;
            }
            let deals = market(v, s, planet).and_then(|p| trade::transport(v, s, p, rng));
            let s = &traded(s, deals, patch);
            buy(v, s, planet, rng, patch);
            takeoff
        }
        // Пират: лечение дроидом; задержание (независимый не на пиратской планете); починка, оптимизация трюма; продажа
        // всего груза; ремонт корпуса; покупка снаряжения; взлёт.
        LABEL_PIRATE => {
            droid(v, s, rng, patch);
            let clan = super::pirate::is_clan(s);
            let pirate_planet = planet.is_some_and(|p| p.owner == OWNER_PIRATES);
            // Чужая планета (необитаемая и доминаторская, у кланового — любая не пиратская) и носитель не вида 6…13 — взлёт
            // без дел, задержания и его тяги.
            let home = planet.is_some_and(|p| pirate_planet || (!clan && coalition(p.owner)));
            if !home && !at_station(v, s) {
                return leave(v, s, patch);
            }
            let mut freed = None;
            if !clan && s.ai.prison > 0 {
                // Тюрьма: на пиратской планете и в звезде с боем, где доминаторы были
                // вчера или сегодня, срок обнуляется; иначе −1, и пока он > 0, сутки окончены. Срок дошёл до 0 —
                // корабль в этот же день работает и взлетает.
                let left = term_left(v, s);
                if left > 0 {
                    patch.prison = Some(left);
                    patch.refuel = false;
                    return Act::Keep;
                }
                freed = Some(with_term(v, s, left, patch));
            } else if !clan
                && let Some(p) = planet.filter(|_| !pirate_planet)
                && pirate_arrest(v, s, p, rng)
            {
                // Задержание: срок `I[61, 140]`, враг сбрасывается; последствия — в мире.
                patch.refuel = false;
                patch.arrest = Some(p.id);
                with_term(v, s, rng.int(cfg.days_min, cfg.days_max) as u32, patch);
                patch.enemy = Some(0);
                return Act::Keep;
            }
            let s = freed.as_ref().unwrap_or(s);
            // Свободный пират на планете коалиции (не в тюрьме, не задержан сегодня) пишет её «последней планетой посадки»
            // и без взлёта (сейвы обеих партий: оставшиеся на планете — 126 из 126; в тюрьме — 1 из 893; пиратские
            // планеты — в общей части суток). `r007tape_A` 341: пират 826 на планете 88 чинится и остаётся: 96 → 88.
            if let Some(p) = planet.filter(|_| !pirate_planet) {
                patch.last_planet = Some(p.id);
            }
            // Починка: тип 0 — за деньги, порог 50 %; клановые — бесплатно, порог 30 %. Здесь решает
            // один подвид, владелец не смотрится.
            let mended = if s.look.pirate_kind != 0 {
                mend(v, s, cfg.clan_mend, Mend::Free, patch)
            } else {
                mend(v, s, cfg.repair, Mend::Paid, patch)
            };
            let s = mended.as_ref().unwrap_or(s);
            let sorted = optimize(v, s, planet, patch);
            let s = sorted.as_ref().unwrap_or(s);
            let deals = if let Some(p) = market(v, s, planet) {
                trade::pirate(v, s, p)
            } else if !held(v, s)
                && let Some(st) = host(v, s)
                && let Some(m) = st.market.as_ref()
            {
                // У станции пират продаёт весь груз по ценам станции.
                trade::station_sale(v, s, st.id, m, &[], &|_| true, false)
            } else {
                None
            };
            let s = &traded(s, deals, patch);
            patch.rearm = true;
            // У станции клановый пират после ремонта корпуса «занят» день не кончает.
            let clan_at_station = clan && planet.is_none() && s.docked.is_some();
            match repair(v, s, patch) {
                Some(false) if !clan_at_station => Act::Keep,
                _ => {
                    buy(v, s, planet, rng, patch);
                    if pirate_leaves_station(v, s, patch) {
                        takeoff
                    } else {
                        Act::Clear
                    }
                }
            }
        }
        LABEL_MILITARY => {
            // Лечение дроидом — общая часть суток любого корабля.
            droid(v, s, rng, patch);
            // Выплата флагману — каждые его сутки и на стоянке.
            let paid = (s.ai.sub_kind == 1)
                .then(|| super::military::flagship_pay(v, s))
                .flatten()
                .map(|money| {
                    patch.money = Some(money);
                    let mut c = s.clone();
                    c.ai.money = money;
                    c
                });
            let s = paid.as_ref().unwrap_or(s);
            // Планета не коалиции и (у обычного) носитель не вида 6…13 — взлёт без дел; флагман вид носителя не проверяет.
            let flagship = s.ai.sub_kind == 1;
            let service = match planet {
                Some(p) => coalition(p.owner),
                None => at_station(v, s) || (flagship && host(v, s).is_some()),
            };
            if !service {
                return leave(v, s, patch);
            }
            // Флагман — сначала сдача протоплазмы, дальше дела идут от корабля после неё.
            let early = flagship_surrender(v, s, patch);
            let s = early.as_ref().unwrap_or(s);
            // Починка воина и флагмана: всё ниже 30 %, и снятое, бесплатно; до прогресса и ремонта
            // корпуса. За ней — раскладка и оптимизация трюма с продажей перегруза.
            let mended = mend(v, s, cfg.military_mend, Mend::All, patch);
            let s = mended.as_ref().unwrap_or(s);
            let sorted = optimize(v, s, planet, patch);
            let s = sorted.as_ref().unwrap_or(s);
            patch.rearm = true;
            // «Невидимый прогресс» воина — на планете и у станции, до ремонта и покупок.
            let place = match planet {
                Some(p) => progress::Place::Planet(p),
                None => progress::Place::Station,
            };
            let mut progressed = progress::run_early(v, s, place, rng, patch);
            // Военный тренируется после прогресса, до ремонта корпуса и покупки у станции. После ранней сдачи узлов сохраняем и опыт прогресса.
            if !held(v, s) {
                let t = progressed.get_or_insert_with(|| s.clone());
                if super::buy::train_skills(v, t) || patch.nodes_in.is_some() {
                    patch.nodes_in = Some(super::buy::NodesIn::of(t));
                }
            }
            let s = progressed.as_ref().unwrap_or(s);
            // У станции: ремонт корпуса («занят» — конец), покупка снаряжения, дальше — дерево.
            let fixing = repair(v, s, patch);
            if planet.is_none() && fixing != Some(false) {
                buy(v, s, planet, rng, patch);
            }
            // Пристыкованный к базе в пути (звезда перелёта задана, база в гипере или не в ней) не взлетает: база
            // увезёт его к цели; пришла — обычный взлёт.
            if riding(v, s) {
                return Act::Keep;
            }
            if fixing == Some(false) {
                return Act::Keep;
            }
            let landed = host(v, s).is_none_or(|b| v.in_space(b));
            let native = planet.is_some_and(|p| p.id == s.ai.home);
            let group = v.w.ai.groups.iter().find(|g| g.ships.contains(&s.id));
            let in_group = group.is_some();
            // Севший на планету посадки группы получает следующий шаг маршрута и взлетает.
            if let (Some(g), Some(p)) = (group, planet) {
                let step = usize::from(s.ai.group_step);
                if g.route
                    .get(step)
                    .is_some_and(|r| r.kind == 2 && r.obj & !OBJ_SHIP_BIT == p.id)
                {
                    patch.group_step = Some(step as u16 + 1);
                }
            }
            // Носитель не в обычном космосе — прежний приказ остаётся.
            if landed
                && (!native
                    || in_group
                    || patrol_day_with(&v.w.rules.balance.military, s.id, v.day()))
            {
                takeoff
            } else {
                Act::Keep
            }
        }
        LABEL_RANGER => {
            // Под сценарием срок тюрьмы всё равно идёт ([`script_prison`]), а дерево (тюрьма,
            // заправка, ремонт, взлёт) не выполняется: вид 4 «сесть на планету» — на ней стоит, на другой планете или у
            // станции взлетает.
            droid(v, s, rng, patch);
            let how = super::ranger::scripted(v, s);
            if how != super::ranger::Scripted::Free {
                patch.refuel = false;
                script_prison(v, s, patch);
                return match how {
                    super::ranger::Scripted::Land(p) if s.planet == Some(p) => Act::Clear,
                    super::ranger::Scripted::Land(_) => takeoff,
                    _ => Act::Keep,
                };
            }
            // Планета не расы и не пиратов — взлёт, больше ничего: ведомый садится за
            // напарником и на необитаемую. Носитель не вида 6…13 — тоже.
            let at_station = at_station(v, s);
            if !at_station && !planet.is_some_and(trade::trade_planet) {
                return leave(v, s, patch);
            }
            // Тюрьма: срок −1 (досрочно — 0 в звезде с боем,
            // где доминаторы были вчера или сегодня), пока он > 0, сутки окончены; дошёл до 0 — рейнджер в этот день
            // работает и взлетает.
            let mut freed = None;
            if s.ai.prison > 0 {
                let left = term_left(v, s);
                if left > 0 {
                    patch.prison = Some(left);
                    patch.refuel = false;
                    return Act::Keep;
                }
                freed = Some(with_term(v, s, left, patch));
            } else if let Some(p) = planet.filter(|p| matches!(p.owner, 0..=4 | OWNER_PIRATES))
                && ranger_arrest(v, s, p)
            {
                // Задержание: срок `Round(remap(карьера пирата; 0…100 → 61…140))`, у рейнджерши —
                // 0, тяг нет, сутки окончены без торговли и заправки; свой враг остаётся (`regress_menu_A` 306, 310:
                // рейнджеры 199 и 91 — сроки 108 и 70, деньги и груз без изменений).
                let days = if super::relation::woman_human(s) {
                    0
                } else {
                    crate::econ::rd(crate::econ::remap(
                        f64::from(s.ai.career[1]),
                        0.0,
                        100.0,
                        f64::from(cfg.days_min),
                        f64::from(cfg.days_max),
                    ))
                };
                patch.refuel = false;
                patch.arrest = Some(p.id);
                with_term(v, s, days.max(0) as u32, patch);
                return Act::Keep;
            }
            let s = freed.as_ref().unwrap_or(s);
            // Центр рейнджеров — сдача узлов и тренировка в начале дел у станции.
            let center = ranger_center(v, s, patch);
            let s = center.as_ref().unwrap_or(s);
            // Военная база — повышение.
            let promoted = military_base(v, s, patch);
            let s = promoted.as_ref().unwrap_or(s);
            // «Невидимый прогресс» у станции 6…13 — перед починкой и покупками.
            let progressed = if at_station {
                progress::run_early(v, s, progress::Place::Station, rng, patch)
            } else {
                None
            };
            let s = progressed.as_ref().unwrap_or(s);
            // Починка у станции — за полную цену, до продажи груза; ещё раз — после покупки.
            let service = at_station && !held(v, s);
            let serviced = if service {
                mend(v, s, cfg.repair, Mend::Paid, patch)
            } else {
                None
            };
            let s = serviced.as_ref().unwrap_or(s);
            // Дела на планете: заправка за деньги, починка, оптимизация трюма, продажа груза, ремонт
            // корпуса («занят» — сутки окончены без взлёта и без покупок), покупка товара рейнджером без напарника и
            // ведомых. У станции порядок тот же, заправка — после продажи.
            let mut goods = None;
            let place = market(v, s, planet);
            patch.rearm = service || place.is_some();
            let landed_money = s.ai.money;
            let prepared = place.and_then(|p| {
                let mended = ranger_repair(v, s, p, patch);
                if let Some(x) = &mended {
                    patch.bought = Some(unbought(v, x));
                }
                mended.or_else(|| {
                    let mut full = trade::refueled(v.w, s, p)?;
                    full.ai.money -= trade::fuel_cost(v.w, s, p) as u32;
                    Some(full)
                })
            });
            let s = prepared.as_ref().unwrap_or(s);
            let sorted = if service || place.is_some() {
                optimize(v, s, planet, patch)
            } else {
                None
            };
            let mut s = sorted.as_ref().unwrap_or(s);
            let sold;
            // Плата за заправку после продажи: полного пересчёта за ней нет, и первая покупка берёт богатство до неё.
            let mut fuel_paid = 0;
            if let Some(p) = place {
                // Очередь Б — после первой заправки: дальность прыжка с полным баком. Иначе у рейнджера с
                // почти пустым баком в очереди только своя звезда и сбыта нет.
                // Страх очереди — единственный пересчёт этих суток, «враг здесь и сильнее».
                let fear = patch.in_fear.unwrap_or(s.ai.in_fear);
                let queue = super::queue::ranger_queue(v, s, fear);
                patch.planet_queue = Some(queue.clone());
                let lone = s.ai.partner == 0 && !v.w.ships.values().any(|x| x.ai.partner == s.id);
                let need = |wealth: f64| super::ranger::catching_up_at(v, s, wealth);
                let (deals, fueled) = trade::ranger(v, s, p, &queue, &need);
                patch.refuel = fueled;
                if fueled {
                    fuel_paid = trade::fuel_cost(v.w, s, p);
                }
                sold = traded(s, deals, patch);
                s = &sold;
                // Одна заправка, без сделок и починки, — тоже итог: деньги уплачены.
                if patch.trade.is_none() && patch.bought.is_none() && s.ai.money != landed_money {
                    patch.trade = Some(trade::Trade {
                        planet: p.id,
                        station: None,
                        ..trade::money_only(s, 0)
                    });
                }
                // Покупка товара — рейнджер без напарника и ведомых; подбираемые предметы звезды
                // проверяются на момент покупки (ниже).
                if lone {
                    goods = Some((p, queue));
                }
            } else if service
                && let Some(st) = host(v, s)
                && let Some(m) = st.market.as_ref()
            {
                // Очередь Б и продажа груза по правилу планеты с ценами станции.
                let fear = patch.in_fear.unwrap_or(s.ai.in_fear);
                let queue = super::queue::ranger_queue(v, s, fear);
                let need = |wealth: f64| super::ranger::catching_up_at(v, s, wealth);
                let deals = trade::station_sale(v, s, st.id, m, &queue, &need, true);
                // Заправка у станции за деньги — после продажи (в отличие от планеты): цена как у необитаемой планеты
                // (владелец 6), частичной нет. Сейвы: рейнджеры у станций платят 0,72 за единицу (`regress_menu_A`
                // 301: рейнджер 36 у станции 719 — 25 единиц, на 18 меньше денег; 314: рейнджер 187 с 10 кредитами
                // заправляется на выручку от груза).
                let mut t = deals.unwrap_or_else(|| trade::money_only(s, st.id));
                let cost = trade::fuel_cost_owner(v.w, s, 6);
                let deals = if cost > 0 && cost <= i64::from(t.money) {
                    t.money -= cost as u32;
                    fuel_paid = cost;
                    Some(t)
                } else {
                    if cost > 0 {
                        patch.refuel = false;
                    }
                    (t.stock != [0; crate::econ::GOODS]).then_some(t)
                };
                sold = traded(s, deals, patch);
                s = &sold;
                patch.planet_queue = Some(queue);
            }
            if riding(v, s) {
                return Act::Keep;
            }
            if repair(v, s, patch) == Some(false) {
                if let Some(p) = planet {
                    illegal_deals(v, s, p, rng, patch);
                }
                return Act::Keep;
            }
            // Покупка снаряжения, затем покупка товара на оставшиеся деньги (п. 12), незаконные сделки и
            // конец дел (прогресс, тренировка) — после них.
            let stored = (fuel_paid > 0)
                .then(|| (super::items::current_wealth(s) + fuel_paid as f64) as i32);
            let done = buy_then(v, s, planet, stored, patch);
            if service {
                mend_purchase(v, s, cfg.repair, patch);
            }
            if let Some((p, queue)) = goods {
                let mut cur = s.clone();
                if let Some(t) = &patch.trade {
                    cur.ai.cargo = t.cargo;
                    cur.ai.money = t.money;
                    cur.gear.cargo = t.weight;
                }
                if let Some(b) = &patch.bought {
                    cur.gear.equipment = b.equipment.clone();
                    if let Some(a) = &patch.artifacts {
                        cur.gear.artifacts.clone_from(a);
                    }
                    crate::model::World::sync_hull_look(&mut cur);
                    cur.ai.money = b.money;
                }
                // «Догоняет по богатству» и «в звезде есть подбираемый предмет» — на момент покупки товара: после
                // продажи груза и покупки снаряжения — текущие богатство, свободное место и скорость.
                let need =
                    super::ranger::catching_up(v, &cur) && !super::items::has_pickable(v, &cur);
                if let Some(t) = trade::ranger_goods(v, &cur, p, &queue, need, patch.trade.as_ref())
                {
                    // Деньги после покупки товара: сделки пишутся в корабль раньше итога покупки снаряжения.
                    if let Some(b) = &mut patch.bought {
                        b.money = t.money;
                    }
                    patch.trade = Some(t);
                }
            }
            if let Some(p) = planet {
                illegal_deals(v, s, p, rng, patch);
            }
            if done {
                land_finish(v, s, planet, rng, patch);
            }
            lift(v, s)
        }
        _ => lift(v, s),
    }
}
