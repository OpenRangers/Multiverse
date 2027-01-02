//! Вымогательство: требование товара или денег, ответ цели, отдача груза.
//!
//! Пират и рейнджер-NPC пытаются вымогать в начале своего хода (враг есть, приказ — следование за ним, `(зерно + N)`
//! делится на 5 у пирата и на 4 у рейнджера, сам он выкуп от врага не принимает) и при выборе нового врага (независимый
//! пират, рейнджер). Отданный груз выпадает тут же: его видят корабли, которые ходят позже в этот день, и сам
//! вымогатель дальше в свой ход.

use super::Patch;
use super::items::{current_wealth, free_space, speed_now};
use super::power::{accepts_ransom, chance, hull_percent};
use super::relation::{ST_MIL_COALITION, ST_MIL_PIRATE};
use super::rng::ShipRng;
use super::view::*;
use crate::aidata::AiItem;
use crate::model::*;
use crate::path::{Pt, dist, dist2, rad};
use crate::speed::{WEAPON_FIRST, WEAPON_LAST, lerp_clamped, round_even};

/// Поля цели, которые меняет вымогательство (её состояние после ответа).
#[derive(Clone, Debug, PartialEq)]
pub struct TargetAfter {
    pub rng: u32,
    pub money: u32,
    pub cargo: [crate::model::CargoSlot; 8],
    pub weight: u32,
    pub enemy: u32,
    pub dropped: Vec<u32>,
}

/// Итог одной попытки вымогательства.
#[derive(Clone, Debug, PartialEq)]
pub struct Extortion {
    pub star: StarId,
    pub extorter: ShipId,
    pub target: ShipId,
    pub after: TargetAfter,
    /// Выпавший груз: предметы-товары с номерами из счётчика галактики; точка — куда падает.
    pub items: Vec<AiItem>,
    /// Деньги, перешедшие вымогателю.
    pub money: u32,
    /// Цель согласилась: перемирие; за груз вымогатель ещё летит к ней «абсолютно».
    pub paid: bool,
    /// Цель следовала за вымогателем: перемирие пересчитывает её показатели.
    pub followed: bool,
    /// Положение цели (точка полёта вымогателя).
    pub pos: Pt,
    /// Уже учтено в слое решений звезды.
    pub applied: bool,
    /// Что требовали (товар или деньги) и причина отказа.
    pub goods: bool,
    pub why: &'static str,
    /// Рейнджер-вымогатель задел цель (`U < 0,05` цели): обида на него — отношение и ещё пиратская активность.
    pub offended: bool,
    /// Пиратская активность вымогателю-рейнджеру: с рейнджера — 2, с пирата — 1 при реакции
    /// `U < 0,05`.
    pub act: u8,
    /// Активность за эту попытку уже разобрана в повторе суток вымогателя.
    pub(crate) counted: bool,
}

impl Extortion {
    /// Приказ вымогателя после удачи при выборе нового врага: за груз — полёт к положению цели
    /// «абсолютно»; за деньги приказ прежний, только следование за самой целью перемирие снимает.
    pub(crate) fn move_extorter(&self, tree: &mut super::tree::Tree) {
        if self.goods {
            tree.set(super::queue::Goal::Fly(self.pos), true);
        } else if tree.kind() == OrderKind::Follow && tree.cur.obj == self.target {
            tree.clear();
        }
    }
}

/// Что согласие цели меняет у вымогателя: перемирие с целью, враг-цель и цели
/// орудий на неё снимаются, давление набега снято, деньги. Возвращает новые деньги вымогателя. `order` — его приказ в этот момент: следовал за
/// целью — показатели и скорость считаются заново.
pub fn settle(s: &Ship, order: &Order, x: &Extortion, patch: &mut Patch) -> u32 {
    patch.truce = Some(x.target);
    if order.kind == OrderKind::Follow && order.obj == x.target {
        patch.refresh = true;
    }
    if patch.enemy.unwrap_or(s.ai.enemy) == x.target {
        patch.enemy = Some(0);
    }
    if let Some(aims) = &mut patch.aims {
        aims.retain(|a| a.2 != (crate::targets::TARGET_SHIP, x.target));
    }
    if patch.pressure.unwrap_or(s.ai.pressure) != 0.0 {
        patch.pressure = Some(0.0);
    }
    let money = patch.money.unwrap_or(s.ai.money).saturating_add(x.money);
    patch.money = Some(money);
    money
}

/// Следующий номер предмета с учётом выпавшего в этом ходу, но ещё не учтённого в слое.
pub fn next_id(v: &View, patch: &Patch) -> u32 {
    patch.next_item_id(v)
}

/// Доля богатства `ДБ(k)` цели: `v = round(Б·d_k)`, при `v ≥ 5000` — `round((v − 5000)·0,3 + 5000)`.
pub(crate) fn wealth_share(cfg: &crate::balance::Factors, wealth: f64, k: usize) -> f64 {
    let v = round_even(wealth * cfg.wealth[k]);
    if v >= cfg.wealth_edge {
        round_even((v - cfg.wealth_edge) * cfg.wealth_excess + cfg.wealth_edge)
    } else {
        v
    }
}

/// Пора вымогать в начале хода: враг есть, приказ — следование за ним,
/// `(зерно + N)` как целое со знаком делится на 5 (рейнджер — на 4), и сам корабль выкуп от врага не принимает.
/// День разговора вымогателя: `(зерно + N)` как целое со знаком делится на 5 (пират) или 4 (рейнджер).
pub fn talk_day(v: &View, s: &Ship) -> bool {
    let rates = &v.w.rules.balance.extortion_rates;
    let m = if s.look.label == LABEL_RANGER {
        rates.ranger_cycle
    } else {
        rates.cycle
    };
    (s.seed.wrapping_add(v.day()) as i32) % m == 0
}

pub fn due(v: &View, s: &Ship) -> Option<ShipId> {
    let e = s.ai.enemy;
    if e == 0 || s.order.kind != OrderKind::Follow || s.order.obj != e {
        return None;
    }
    if !talk_day(v, s) {
        return None;
    }
    // Сам корабль не принимает выкуп от врага (он — цель, враг — вымогатель).
    let t = v.ship(e)?;
    (!accepts_ransom(v, s, t)).then_some(e)
}

/// Точка, куда идёт цель по приказу: полёт и прыжок — точка приказа, посадка и стыковка — положение
/// планеты или станции, следование — положение того, за кем; без приказа — нет.
fn order_point(v: &View, t: &Ship) -> Option<Pt> {
    match t.order.kind {
        OrderKind::Fly => Some((t.order.x, t.order.y)),
        OrderKind::Jump => super::afterburner::jump_point(v, t, &t.order),
        OrderKind::Follow => v.ship(t.order.obj).map(|h| (h.x, h.y)),
        OrderKind::Land => {
            if t.order.obj & OBJ_SHIP_BIT != 0 {
                v.ship(t.order.obj & !OBJ_SHIP_BIT).map(|h| (h.x, h.y))
            } else {
                v.w.planets.get(&t.order.obj).map(|p| p.pos_at(0.0))
            }
        }
        _ => None,
    }
}

/// «Может скрыться»: правила по порядку, первое сработавшее решает; ни одно — **да** (п. 7).
/// `дней = Round(до точки приказа / (скорость цели + 1)) + 1`, без приказа 0.
pub(crate) fn can_hide(v: &View, t: &Ship, a: &Ship) -> bool {
    let rates = &v.w.rules.balance.extortion_rates;
    let st = speed_now(v, t) + 1.0;
    let sa = speed_now(v, a);
    let hp = hull_percent(v, t);
    let to_point = order_point(v, t).map(|p| dist((t.x, t.y), p));
    let days = to_point.map_or(0.0, |x| round_even(x / st) + 1.0);
    // 1. Близко к точке приказа и корпус цел.
    if (days == rates.close_days && hp > rates.close_hp)
        || (days == rates.far_days && hp > rates.far_hp)
    {
        return true;
    }
    // 2. Вымогатель достаёт орудием; дальность — с бонусом «радиус оружия» цели.
    let d = dist((a.x, a.y), (t.x, t.y));
    let bonus = f64::from(v.w.ship_bonus(t, "bonWRadius"));
    let reach = a.gear.equipment.iter().any(|i| {
        (WEAPON_FIRST..=WEAPON_LAST).contains(&i.kind)
            && i.installed
            && !i.broken
            && f64::from(i.range) + bonus > d
    });
    if reach {
        return false;
    }
    let st = st - 1.0;
    // 3–5. Скорости и расстояние.
    if sa < st && rates.close * sa < d {
        return true;
    }
    if rates.close * sa > d {
        return false;
    }
    if rates.far * sa < d {
        return true;
    }
    // 6. Долгая посадка цели; при прыжке вымогателя — долгий путь цели.
    let long = |limit: f64| to_point.is_some_and(|x| x / (st + 1.0) > limit);
    if t.order.kind == OrderKind::Land {
        if long(rates.landing) {
            return false;
        }
    } else if a.order.kind == OrderKind::Jump && long(rates.jump) {
        return false;
    }
    true
}

/// Точка падения выброса: `a = I[0,360]`, `r = I[100,200]` генератора цели, точка = цель +
/// `(r·sin a°, −r·cos a°)` в `f32`; ближе 10 к предмету звезды (кроме последнего в списке) — повтор, всего не больше 17.
pub(crate) fn drop_point(v: &View, t: &Ship, rng: &mut ShipRng) -> Pt {
    let rates = &v.w.rules.balance.extortion_rates;
    let items = v.w.stars.get(&t.star).map_or(&[][..], |s| &s.ai.items[..]);
    let near = items.len().saturating_sub(1);
    let mut p = (t.x, t.y);
    for _ in 0..rates.drop_tries {
        let a = rng.int(0, 360);
        let r = rng.int(rates.drop_min, rates.drop_max) as f32;
        let h = rad(f64::from(a)) as f32;
        let x = t.x as f32 + r * h.sin();
        let y = t.y as f32 - r * h.cos();
        p = (f64::from(x), f64::from(y));
        if !items[..near]
            .iter()
            .any(|i| dist2(p, (i.x, i.y)) < rates.clearance_squared)
        {
            break;
        }
    }
    p
}

/// Врага в этой звезде у цели `t` нет — им становится вымогатель.
/// Сравнивается звезда, в которой враг числится: летящий сюда гипером — уже здесь.
pub(crate) fn takes_enemy(v: &View, t: &Ship) -> bool {
    !v.ship(t.ai.enemy)
        .is_some_and(|e| t.ai.enemy != 0 && e.star == t.star)
}

/// Найденного врага `t` вымогают прямо при выборе: с ограничением цели 6 — нет, а
/// в свой день разговора его не смотрят.
pub(crate) fn at_pick(t: &Ship) -> bool {
    t.ai.target_limit != 6
}

/// Попытка вымогательства `a → t`: тяга `U` вымогателя (крюк надет и свободное место больше 20), ответ цели.
/// `None` — попытки нет (цель не того вида, не в космосе, связи нет); иначе итог, в том числе отказ (цель всё равно
/// может получить врага и тягу `U`). `next_id` — следующий номер предмета галактики. Ограничение цели 6 здесь не
/// смотрится: оно мешает вымогать только при выборе врага ([`at_pick`]).
pub fn attempt(v: &View, a: &Ship, t: &Ship, rng: &mut ShipRng, next_id: u32) -> Option<Extortion> {
    let rates = &v.w.rules.balance.extortion_rates;
    if !(1..=3).contains(&kind_of(t))
        || !v.in_space(t)
        || t.human
        || t.player.is_some()
        || t.star != a.star
        || a.ai.truce_with(t.id)
    {
        return None;
    }
    // «Военный пиратов ↔ военный коалиции» — без разговоров.
    let sides = (a.ai.standing, t.ai.standing);
    if matches!(
        sides,
        (ST_MIL_PIRATE, ST_MIL_COALITION) | (ST_MIL_COALITION, ST_MIL_PIRATE)
    ) {
        return None;
    }
    let linked = dist((a.x, a.y), (t.x, t.y)) <= v.radar_range(a) && !t.ai.no_talk && !a.ai.no_talk;
    if !linked {
        return None;
    }
    let has_goods = t.ai.cargo.iter().any(|c| c.count > 0);
    let goods = v.hook_on(a)
        && free_space(a) > rates.goods_free
        && rng.unit() > rates.goods_roll
        && has_goods;

    let mut trng = ShipRng(t.ai.rng);
    // Реакция на рейнджера-NPC: одна `U` цели до ответа; пиратская активность вымогателю: с рейнджера — 2, с пирата — 1 при `U < 0,05`.
    let (mut act, mut offended) = (0, false);
    if a.look.label == LABEL_RANGER {
        act = v.w.rules.balance.conduct.piracy;
        offended = trng.unit() < rates.pirate_offense;
    }
    let mut after = TargetAfter {
        rng: t.ai.rng,
        money: t.ai.money,
        cargo: t.ai.cargo,
        weight: t.gear.cargo,
        enemy: t.ai.enemy,
        dropped: t.ai.dropped.clone(),
    };
    // Нет врага в этой звезде — вымогатель становится врагом цели (ответ, п. 2).
    if takes_enemy(v, t) {
        after.enemy = a.id;
    }
    let mut x = Extortion {
        star: t.star,
        extorter: a.id,
        target: t.id,
        after,
        items: Vec::new(),
        money: 0,
        paid: false,
        followed: crate::ship_talk::follows(t, a.id),
        pos: (t.x, t.y),
        applied: false,
        counted: false,
        offended,
        act,
        goods,
        why: "",
    };
    // Клановый пират с «военным» и «активным» коалиции не договаривается.
    let sided = t.look.label == LABEL_PIRATE && v.w.truce_refusal(a, t).is_some();
    // Отказ в звезде игрока: ещё одна тяга вымогателя — показать ли требование.
    let mut refused = |x: &mut Extortion, trng: ShipRng| {
        x.after.rng = trng.0;
        if v.w.player_stars().contains(&a.star) {
            let _ = rng.unit();
        }
    };
    x.why = if t.ai.truce_with(a.id) {
        "перемирие"
    } else if sided {
        "по принадлежности"
    } else if !accepts_ransom(v, t, a) {
        "не принимает выкуп"
    } else if can_hide(v, t, a) {
        "может скрыться"
    } else {
        ""
    };
    if !x.why.is_empty() {
        refused(&mut x, trng);
        return Some(x);
    }
    let wealth = f64::from(v.w.ship_measures(t).wealth);
    if goods {
        give_goods(v, t, &mut trng, next_id, wealth, &mut x);
    } else {
        let sum = round_even(current_wealth(a) / rates.wealth_div);
        let limit = lerp_clamped(
            super::power::chance_percent_with(&v.w.rules.balance.strength, chance(v, t, a)),
            0.0,
            wealth_share(&v.w.rules.balance.factors, wealth, 4),
            100.0,
            wealth_share(&v.w.rules.balance.factors, wealth, 2),
        );
        if sum <= limit && f64::from(t.ai.money) >= sum {
            x.money = sum as u32;
            x.after.money -= x.money;
            x.paid = true;
        } else {
            x.why = "сумма";
        }
    }
    if x.paid && x.after.enemy == a.id {
        x.after.enemy = 0;
    }
    if x.paid {
        x.after.rng = trng.0;
    } else {
        refused(&mut x, trng);
    }
    Some(x)
}

/// Общие условия оклика-вымогательства: цель в космосе, в звезде вымогателя, связь есть.
pub(crate) fn reachable(v: &View, a: &Ship, t: &Ship) -> bool {
    v.in_space(t)
        && t.star == a.star
        && dist((a.x, a.y), (t.x, t.y)) <= v.radar_range(a)
        && !t.ai.no_talk
        && !a.ai.no_talk
}

/// Вымогатель `a` требует у игрока `t` — в свой день разговора и сразу при выборе нового врага. Рейнджеру при общих условиях оклика — пиратская активность
/// +2, даже если оклика не будет.
pub(crate) fn demand(v: &View, a: &Ship, t: &Ship, rng: &mut ShipRng, patch: &mut Patch) {
    if a.ai.truce_with(t.id) {
        return;
    }
    if a.look.label == LABEL_RANGER && reachable(v, a, t) {
        let act = &mut patch.activity[crate::rank::PIRATE];
        *act = act.saturating_add(v.w.rules.balance.conduct.piracy);
    }
    if let Some(h) = hail(v, a, t, rng, &patch.hails) {
        patch.hails.push(h);
    }
}

/// Оклик вымогательства игрока `t`: связь, счётчик ≥ 7 и первый оклик за сутки — иначе
/// вымогательства нет до всех тяг; затем тяга «груз или деньги» (`U > 0,4` при крюке и месте > 20) — как у NPC.
fn hail(
    v: &View,
    a: &Ship,
    t: &Ship,
    rng: &mut ShipRng,
    pending: &[crate::hail::Hail],
) -> Option<crate::hail::Hail> {
    let rates = &v.w.rules.balance.extortion_rates;
    if !reachable(v, a, t) || !v.can_hail(t, pending) {
        return None;
    }
    let has_goods = t.ai.cargo.iter().any(|c| c.count > 0);
    let goods = v.hook_on(a)
        && free_space(a) > rates.goods_free
        && rng.unit() > rates.goods_roll
        && has_goods;
    Some(crate::hail::Hail {
        kind: if goods {
            crate::hail::HailKind::Goods
        } else {
            crate::hail::HailKind::Money
        },
        from: a.id,
        to: t.id,
        target: 0,
        money: round_even(current_wealth(a) / rates.wealth_div) as u32,
        day: v.day(),
        // Под маскировкой окно не открывается: сразу «нет».
        answer: crate::cloak::hides_from_talk(v.w, t, a).then_some(false),
    })
}

/// Что вышло у попытки выкупа за мир.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ransom {
    Hail(crate::hail::Hail),
    /// Враг — NPC: сумма и его ответ. `recount` — страх,
    /// который он ради ответа пересчитал: новый враг и давление набега остаются у него при любом ответе.
    Npc {
        to: ShipId,
        money: u32,
        yes: bool,
        recount: Option<super::fear::Recount>,
    },
}

/// Выкуп за мир корабля `r` в страхе своему врагу: транспорт — игроку, который за ним
/// гонится; пират и рейнджер — любому врагу видов 1…4 (рейнджер, транспорт, пират, военный; игрок — как рейнджер).
/// Условия: оба в обычном космосе этой звезды, приказ врага направлен на `r`, у врага нет перемирия с ним, денег больше
/// 100, скрыться нельзя, `r` в дальности орудий врага; пират клана не предлагает врагу в положении 2 или 3; при
/// `(N · id врага) mod 3 = 0` — тяга `U > 0,2`, иначе нужен корпус < 20 %. Запрет разговора у пирата проверяется до
/// дальности и тяги, у рейнджера и транспорта — после. Сумма — `Round(max(100, remap(прочность; 0 → В, вес → Н)))`,
/// `Н = min(деньги, ДБ(1))`, `В = min(деньги, (ДБ(с) + ДБ(4) врага) / 2)`, своя доля `с` — 3 у пирата, 4 у прочих.
/// Враг — игрок: рейнджеру сразу торговая активность +1 (`activity`), при счётчике окликов < 7 — ничего (счётчик не
/// сбрасывается). Враг — NPC: ответ — «уже договорились», отказ по принадлежности, правило ответа; активность +1 от
/// рейнджера и транспорта сразу, от пирата и военного — при согласии; правило ответа с правилом клана и
/// `2·богатство/15` военного — `World::truce_answer`, добавки согласия — `World::truce_deal` при применении. За пирата
/// с напарником-игроком здесь отвечает сам игрок, если пират не отказал по принадлежности — это раньше всего.
pub(crate) fn ransom(
    v: &View,
    r: &Ship,
    rng: &mut ShipRng,
    pending: &[crate::hail::Hail],
    activity: &mut [u8; 3],
) -> Option<Ransom> {
    let rates = &v.w.rules.balance.extortion_rates;
    let e = v.ship(r.ai.enemy).filter(|_| r.ai.enemy != 0)?;
    if e.star != r.star || !v.in_space(e) || !v.in_space(r) {
        return None;
    }
    let player = e.player.is_some();
    let kind_ok = player
        || matches!(
            e.look.label,
            LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE | LABEL_MILITARY
        );
    // Транспорт предлагает и NPC-врагу.
    if !kind_ok {
        return None;
    }
    let aims = match e.order.kind {
        OrderKind::Follow => e.order.obj == r.id,
        OrderKind::Land => e.order.obj == r.id | OBJ_SHIP_BIT,
        _ => false,
    };
    if !aims || e.ai.truce_with(r.id) || r.ai.money <= rates.ransom_funds || can_hide(v, r, e) {
        return None;
    }
    let pirate = r.look.label == LABEL_PIRATE;
    let no_talk = r.ai.no_talk || e.ai.no_talk;
    if pirate && ((super::pirate::is_clan(r) && matches!(e.ai.standing, 2 | 3)) || no_talk) {
        return None;
    }
    let d = dist((e.x, e.y), (r.x, r.y));
    let in_range = e.gear.equipment.iter().any(|i| {
        (WEAPON_FIRST..=WEAPON_LAST).contains(&i.kind)
            && i.installed
            && !i.broken
            && f64::from(i.range) >= d
    });
    if !in_range {
        return None;
    }
    let roll =
        (v.day().wrapping_mul(e.id)) % rates.ransom_cycle == 0 && rng.unit() > rates.ransom_roll;
    if !roll && hull_percent(v, r) >= rates.ransom_hp {
        return None;
    }
    if no_talk {
        return None;
    }
    let money = f64::from(r.ai.money);
    // Обе доли берутся из последнего полного пересчёта. Первый выкуп
    // меняет кошелёк, но не богатство для следующего предложения.
    let wealth = f64::from(v.w.ship_measures(r).wealth);
    let own = if pirate { 3 } else { 4 };
    let low = money.min(wealth_share(&v.w.rules.balance.factors, wealth, 1));
    let high = money.min(
        (wealth_share(&v.w.rules.balance.factors, wealth, own)
            + wealth_share(
                &v.w.rules.balance.factors,
                f64::from(v.w.ship_measures(e).wealth),
                4,
            ))
            / rates.ransom_div,
    );
    let (weight, hp) = v.hull_points(r)?;
    let sum = round_even(
        lerp_clamped(f64::from(hp), 0.0, high, f64::from(weight), low).max(rates.ransom_min),
    ) as u32;
    if sum == 0 {
        return None;
    }
    let parent = (e.look.label == LABEL_PIRATE && !player && e.ai.partner != 0)
        .then(|| v.ship(e.ai.partner))
        .flatten()
        .filter(|s| s.player.is_some() && s.star == e.star);
    // Отказ пирата по принадлежности — раньше ответа его лидера-игрока: ни окна, ни торговой активности.
    let refused = !player && v.w.truce_refusal(r, e).is_some();
    if !player && (parent.is_none() || refused) {
        // Ответ врага-NPC: «уже договорились» (у предлагающего в перемирии враг) и
        // отказ по принадлежности — до правила ответа.
        let (yes, recount) = if refused || r.ai.truce_with(e.id) {
            (false, None)
        } else {
            World::truce_answer(v, r, e, sum)
        };
        // Предлагающий рейнджер: торговая активность +1 — от рейнджера и транспорта сразу, от пирата и военного — при
        // согласии.
        if r.look.label == LABEL_RANGER
            && (matches!(e.look.label, LABEL_RANGER | LABEL_TRANSPORT) || yes)
        {
            let a = &mut activity[crate::rank::TRADER];
            *a = a.saturating_add(1);
        }
        return Some(Ransom::Npc {
            to: e.id,
            money: sum,
            yes,
            recount,
        });
    }
    if r.look.label == LABEL_RANGER {
        let a = &mut activity[crate::rank::TRADER];
        *a = a.saturating_add(1);
    }
    let to = parent.unwrap_or(e);
    let p = to.player.and_then(|id| v.w.players.get(&id))?;
    if pending.iter().any(|h| h.to == to.id && h.from == r.id) {
        return None;
    }
    // Просьба или вымогательство этих же суток счётчик уже обнулили.
    let spent =
        v.hailed.contains(&to.id) || pending.iter().any(|h| h.to == to.id && h.resets_counter());
    let answer = if p.autopilot {
        Some(v.w.truce_agrees(r.id, to.id, sum))
    } else if spent || p.hail_days < v.w.rules.balance.voyage.hail {
        parent?;
        Some(false)
    } else {
        // Под маскировкой окно не открывается: сразу «нет».
        crate::cloak::hides_from_talk(v.w, to, r).then_some(false)
    };
    Some(Ransom::Hail(crate::hail::Hail {
        kind: crate::hail::HailKind::Truce,
        from: r.id,
        to: to.id,
        target: parent.map_or(0, |_| e.id),
        money: sum,
        day: v.day(),
        answer,
    }))
}

/// Ответ игрока `t` на оклик вымогателя `a`: «да» — выброс груза (как у NPC) или плата суммы
/// оклика, если хватает денег. Реакция на рейнджера и запись врага — раньше, при самом оклике
/// ([`World::demand_reaction`]).
pub(crate) fn player_answer(
    v: &View,
    a: &Ship,
    t: &Ship,
    h: &crate::hail::Hail,
    yes: bool,
) -> Extortion {
    let mut trng = ShipRng(t.ai.rng);
    let mut x = Extortion {
        star: t.star,
        extorter: a.id,
        target: t.id,
        after: TargetAfter {
            rng: t.ai.rng,
            money: t.ai.money,
            cargo: t.ai.cargo,
            weight: t.gear.cargo,
            enemy: t.ai.enemy,
            dropped: t.ai.dropped.clone(),
        },
        items: Vec::new(),
        money: 0,
        paid: false,
        followed: crate::ship_talk::follows(t, a.id),
        pos: (t.x, t.y),
        applied: false,
        counted: false,
        offended: false,
        act: 0,
        goods: h.kind == crate::hail::HailKind::Goods,
        why: if yes { "" } else { "отказ игрока" },
    };
    if yes {
        if x.goods {
            give_goods(
                v,
                t,
                &mut trng,
                v.next_item_id(),
                f64::from(v.w.ship_measures(t).wealth),
                &mut x,
            );
        } else if t.ai.money >= h.money {
            x.money = h.money;
            x.after.money -= h.money;
            x.paid = true;
        }
    }
    x.after.rng = trng.0;
    x
}

pub(crate) fn talk_demand(
    v: &View,
    a: &Ship,
    t: &Ship,
    goods: bool,
    sum: u32,
) -> (Extortion, &'static str) {
    let rates = &v.w.rules.balance.extortion_rates;
    let mut trng = ShipRng(t.ai.rng);
    let mut x = Extortion {
        star: t.star,
        extorter: a.id,
        target: t.id,
        after: TargetAfter {
            rng: t.ai.rng,
            money: t.ai.money,
            cargo: t.ai.cargo,
            weight: t.gear.cargo,
            enemy: t.ai.enemy,
            dropped: t.ai.dropped.clone(),
        },
        items: Vec::new(),
        money: 0,
        paid: false,
        followed: crate::ship_talk::follows(t, a.id),
        pos: (a.x, a.y),
        applied: false,
        counted: false,
        offended: false,
        act: 0,
        goods,
        why: "",
    };
    let forced_goods = goods && crate::health::full(a, 14);
    let sided = t.look.label == LABEL_PIRATE && v.w.truce_refusal(a, t).is_some();
    let why =
        if t.look.label == LABEL_MILITARY || sided || (!forced_goods && !accepts_ransom(v, t, a)) {
            "No"
        } else if !forced_goods && can_hide(v, t, a) {
            "LongDistance"
        } else if goods && !t.ai.cargo.iter().any(|c| c.count > 0) {
            "NotGoods"
        } else {
            ""
        };
    if !why.is_empty() {
        return (x, why);
    }
    let wealth = f64::from(v.w.ship_measures(t).wealth);
    if goods {
        give_goods(v, t, &mut trng, v.next_item_id(), wealth, &mut x);
        x.after.rng = trng.0;
        return (x, "Ok");
    }
    // «Шанс %» · л: у игрока с пиратской лицензией — рейнджеру 1,15, транспорту 0,8.
    let l = match t.look.label {
        LABEL_RANGER if a.pirate_licensed() => rates.ranger_license,
        LABEL_TRANSPORT if a.pirate_licensed() => rates.trader_license,
        _ => 1.0,
    };
    let limit = lerp_clamped(
        super::power::chance_percent_with(&v.w.rules.balance.strength, chance(v, t, a)) * l,
        0.0,
        wealth_share(&v.w.rules.balance.factors, wealth, 4),
        100.0,
        wealth_share(&v.w.rules.balance.factors, wealth, 2),
    );
    if f64::from(sum) > limit {
        return (x, "SumIsVeryBig");
    }
    if t.ai.money < sum {
        return (x, "NotMoney");
    }
    x.money = sum;
    x.after.money -= sum;
    x.paid = true;
    (x, "Ok")
}

/// Отдача груза: до трёх проходов по товарам, пока сумма по средним ценам галактики не
/// превысит `В`.
fn give_goods(
    v: &View,
    t: &Ship,
    trng: &mut ShipRng,
    next_id: u32,
    wealth: f64,
    x: &mut Extortion,
) {
    let rates = &v.w.rules.balance.extortion_rates;
    let lo = wealth_share(
        &v.w.rules.balance.factors,
        wealth,
        if kind_of(t) == 3 { 2 } else { 1 },
    );
    let hi = wealth_share(&v.w.rules.balance.factors, wealth, 4);
    let avg = v.w.price_bounds();
    let mut sum = 0.0;
    'passes: for _ in 0..rates.goods_passes {
        for (k, bound) in avg.iter().enumerate() {
            let c = x.after.cargo[k].count;
            if c == 0 {
                continue;
            }
            let mid = f64::from(bound.mid);
            let div = lerp_clamped(
                f64::from(c) * mid,
                lo,
                rates.goods_div_min,
                hi,
                rates.goods_div_max,
            );
            let n = (round_even(f64::from(c) / div) as u32).clamp(1, c);
            sum += f64::from(n) * mid;
            let total = x.after.cargo[k].cost;
            let price = if n == c {
                total
            } else {
                round_even(f64::from(total) / f64::from(c) * f64::from(n)) as i32
            };
            x.after.cargo[k].count -= n;
            x.after.cargo[k].cost -= price;
            if x.after.cargo[k].count == 0 {
                x.after.cargo[k].cost = 0;
            }
            x.after.weight = x.after.weight.saturating_sub(n);
            let (px, py) = drop_point(v, t, trng);
            let id = next_id.wrapping_add(x.items.len() as u32);
            x.items.push(AiItem {
                id,
                kind: k as u8,
                x: px,
                y: py,
                size: n as i32,
                price: price.max(0),
                count: n as i32,
            });
            x.after.dropped.push(id);
            if sum > hi {
                break 'passes;
            }
        }
    }
    x.paid = true;
}
