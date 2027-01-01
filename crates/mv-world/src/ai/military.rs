use super::enemy::{enemy_ok, military_pick, pursue_or_retreat};
use super::queue::*;
use super::rng::ShipRng;
use super::tree::Tree;
use super::view::*;
use super::{Act, Patch};
use crate::effects::{BOOST, NO_REPAIR, add_effect_with, effect};
use crate::model::*;
use crate::path::dist;
use crate::speed::{HULL, WEAPON_FIRST, WEAPON_LAST, lerp_clamped};

/// Что флагман делает узлами за сутки: списать, прибавка прочности и «запрета починки», новое состояние снаряжения
/// (номер, состояние), прибавка усиления; `avg` — средний вес корпуса (потолок состояний).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlagNodes {
    pub spend: i32,
    pub hull_add: i32,
    pub no_repair_add: f64,
    pub repairs: Vec<(u32, f64)>,
    pub boost_add: f64,
    pub avg: f64,
    /// Показатели и скорость пересчитаны: починка состоялась или манёвр дошёл до усиления — и без
    /// потраченных узлов.
    pub recalc: bool,
}

pub fn apply_flag_nodes_with(cfg: &crate::balance::Decay, s: &mut Ship, fl: &FlagNodes) {
    crate::ship_support::spend_nodes(s, fl.spend);
    if fl.hull_add > 0
        && let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL)
    {
        h.hp = (h.hp + fl.hull_add).min(h.size);
    }
    if fl.no_repair_add > 0.0 {
        add_effect_with(cfg, s, NO_REPAIR, fl.no_repair_add, s.id, fl.avg);
    }
    for &(id, c) in &fl.repairs {
        if let Some(it) = s.gear.items_mut().find(|i| i.id == id) {
            it.condition = c;
            if c > 0.0 {
                it.broken = false;
            }
        }
    }
    if fl.boost_add > 0.0 {
        add_effect_with(cfg, s, BOOST, fl.boost_add, s.id, fl.avg);
    }
}

/// Починка флагмана узлами: корпус — пилот малок или пеленг в страхе, `нужно = ⌈(П − прочность) ·
/// (1 + 0,002·з) / 10 / 2 · Т⌉`, прочность `+ ⌈remap(д/нужно; 0 → 0,01, 1 → П − прочность)⌉`, «запрет починки» `+ р/2`;
/// снаряжение — фэянин или гаалец: годное надетое (не корпус, не орудия «за узлы», доминаторское — по знанию техники),
/// хоть одно не выше порога `Round(remap(свободно; 0 → 90, П div 4 → 50))` — `Ц = Round(Σ цена ремонта · 0,0025 / 2 ·
/// Т)` (не меньше 1), каждому годному — `remap(д/Ц; 0 → состояние, 1 → 100)`.
fn flag_repairs(v: &View, s: &Ship, fear: bool, fl: &mut FlagNodes) {
    let mil = &v.w.rules.balance.military;
    let mut left = crate::ship_support::nodes(s) - fl.spend;
    let t = crate::ship_support::tech_k(v.w);
    let Some(h) = s.gear.equipment.iter().find(|i| i.kind == HULL) else {
        return;
    };
    let p = h.size;
    if fear && matches!(s.race, 0 | 1) && left > 0 {
        let lack = (p - h.hp).max(0);
        let z = f64::from(effect(s, NO_REPAIR));
        let need = (f64::from(lack) * (1.0 + mil.damage * z) / mil.hull_div / mil.repair_div * t)
            .ceil() as i32;
        if need > 0 {
            let d = need.min(left);
            left -= d;
            fl.spend += d;
            let r = lerp_clamped(
                f64::from(d) / f64::from(need),
                0.0,
                mil.base_repair,
                1.0,
                f64::from(lack),
            )
            .ceil() as i32;
            fl.hull_add = r;
            fl.recalc = true;
            fl.no_repair_add = f64::from(r) / mil.no_repair_div;
        }
    }
    if matches!(s.race, 3 | 4) && left > 0 {
        let know = i32::from(s.gear.tech_knowledge);
        let good: Vec<&GearItem> = s
            .gear
            .equipment
            .iter()
            .chain(s.gear.artifacts.iter())
            .filter(|i| i.installed && i.kind != HULL && !v.w.node_weapon(i))
            .filter(|i| v.w.repair_tech(i, know))
            .collect();
        let free = super::items::free_space(s);
        let thr = crate::econ::rd(lerp_clamped(
            f64::from(free),
            0.0,
            mil.condition_full,
            f64::from(p / mil.space_div),
            mil.condition_free,
        ));
        if good.iter().any(|i| i.condition <= f64::from(thr)) {
            let sum: i64 = good
                .iter()
                .map(|i| super::buy::repair_price_with(&v.w.rules.balance.factors, i))
                .sum();
            let c = crate::econ::rd(sum as f64 * mil.equipment / mil.repair_div * t).max(1);
            let d = c.min(left);
            fl.spend += d;
            fl.recalc = true;
            let k = f64::from(d) / f64::from(c);
            for i in good {
                fl.repairs
                    .push((i.id, lerp_clamped(k, 0.0, i.condition, 1.0, 100.0)));
            }
        }
    }
}

/// Поле боя флагмана для манёвра: враги (уровень
/// отношения < 10) и союзники (≥ 60: военный или воюет с врагом флагмана) звезды в обычном космосе по порядку списка,
/// свои дальности орудий. `None` — условия манёвра не выполнены (нет годного оружия, врагов ≤ 2, союзников нет,
/// наибольшая дальность < 300): погоня.
struct Field<'a> {
    enemies: Vec<&'a Ship>,
    allies: Vec<&'a Ship>,
    min_c: f64,
    max_c: f64,
}

/// Годное орудие корабля `x` глазами флагмана `s`: надето, не сломано, флагман знает технологию; ракетное — с
/// боезапасом.
fn good_weapon(v: &View, s: &Ship, it: &GearItem) -> bool {
    (WEAPON_FIRST..=WEAPON_LAST).contains(&it.kind)
        && it.installed
        && !it.broken
        && v.w.usable_by_tech(s, it)
        && !(super::buy::weapon_of(v.w, it).is_some_and(|w| w.0.missile())
            && it.ammo.is_some_and(|a| a.0 == 0))
}

/// Наименьшая и наибольшая дальность годных орудий `x` (нет — `−1`).
fn ranges(v: &View, s: &Ship, x: &Ship) -> (f64, f64) {
    let r: Vec<f64> = x
        .gear
        .equipment
        .iter()
        .filter(|i| good_weapon(v, s, i))
        .map(|i| v.w.weapon_range(x, i))
        .collect();
    if r.is_empty() {
        return (-1.0, -1.0);
    }
    (
        r.iter().copied().fold(f64::MAX, f64::min),
        r.iter().copied().fold(f64::MIN, f64::max),
    )
}

/// Площадные очки: цепные +1, снаряды-ракеты (вид 6, только у модов) и торпеды +2, зона +5; «Бертор» +12, «Клиг» +3.
fn area_points(v: &View, s: &Ship, x: &Ship) -> f64 {
    let mil = &v.w.rules.balance.military;
    use super::buy::Shot;
    let mut n: f64 = x
        .gear
        .equipment
        .iter()
        .filter(|i| good_weapon(v, s, i))
        .filter_map(|i| super::buy::weapon_of(v.w, i))
        .map(|w| match w.0 {
            Shot::Chain(_) => 1.0,
            Shot::Torpedo | Shot::Missile(_) => mil.torpedo,
            Shot::Area => mil.area,
            _ => 0.0,
        })
        .sum();
    match x.look.dominator.map(|d| d.0) {
        Some(6) => n += mil.bertor,
        Some(7) => n += mil.minor,
        _ => {}
    }
    n
}

/// «Ремонт»: уровень техники дроида + 5 при корпусе > 50 % и годном дроиде, иначе 5 — общий с силой корабля.
fn repair_of(v: &View, x: &Ship) -> f64 {
    super::power::repair_factor(v, x)
}

/// Сырая дальность радара (наибольшая у надетых исправных; нет или сломан — 0), без «не меньше 500» радиуса связи.
fn raw_radar(f: &Ship) -> i64 {
    f.gear
        .equipment
        .iter()
        .filter(|i| i.kind == RADAR && i.installed && !i.broken)
        .map(|i| i64::from(i.radar))
        .max()
        .unwrap_or(0)
}

/// Ближайший дружественный флагман: военный подвида 1 в космосе звезды, не сам
/// корабль, с отношением флагмана к кораблю не ниже 10; наименьший квадрат расстояния в `f32`, при равенстве — первый по
/// списку звезды. Возвращает флагман и квадрат расстояния.
fn nearest_flagship<'a>(v: &'a View, s: &Ship) -> Option<(&'a Ship, f32)> {
    use crate::ai::relation::relation;
    let mut best: Option<(&Ship, f32)> = None;
    for f in v.ships_in(s.star).iter().filter_map(|id| v.ship(*id)) {
        if f.id == s.id
            || f.look.label != LABEL_MILITARY
            || f.ai.sub_kind != 1
            || !v.in_space(f)
            || relation(v, f, s) < v.w.rules.balance.military.enemy
        {
            continue;
        }
        let d2 = ((f.x - s.x) as f32).powi(2) + ((f.y - s.y) as f32).powi(2);
        if best.is_none_or(|(_, b)| d2 < b) {
            best = Some((f, d2));
        }
    }
    best
}

/// Ежедневная выплата флагману: каждые его сутки до решения деньги
/// `+max(1000, min(5000, К div 15))`, `К` — наибольший капитал. Под скриптом с управлением выплаты нет. Повтор суток
/// после перемирия проходит решение заново и платит её ещё раз (флагман 1489 `lpp285_B` 580: +5 000 сверх выкупа).
/// Деньги после выплаты; `None` — выплаты нет.
pub(super) fn flagship_pay(v: &View, s: &Ship) -> Option<u32> {
    if super::ranger::scripted(v, s) != super::ranger::Scripted::Free {
        return None;
    }
    let m = &v.w.rules.balance.military;
    let pay =
        (i64::from(v.w.ai.max_capital) / m.pay_div).clamp(m.pay_min, m.pay_max.max(m.pay_min));
    let pay = u32::try_from(pay).unwrap_or(0);
    Some(s.ai.money.saturating_add(pay))
}

/// Рядом дружественный флагман: сам военный — флагман; иначе он строго в сыром радаре
/// ближайшего дружественного флагмана (`расстояние² < радар²`). Проверяется только ближайший.
pub(crate) fn near_flagship(v: &View, s: &Ship) -> bool {
    if s.ai.sub_kind == 1 {
        return true;
    }
    nearest_flagship(v, s).is_some_and(|(f, d2)| {
        let r = raw_radar(f);
        f64::from(d2) < (r * r) as f64
    })
}

/// Отход к флагману вместо погони: ближайший дружественный флагман (радар не нужен),
/// если враг в космосе, вооружён, держит военного и в поле «враг», и объектом приказа, быстрее его (строго) и сам враг
/// этому флагману (отношение флагмана к врагу ниже 10).
fn retreat_to(v: &View, s: &Ship, e: &Ship) -> Option<ShipId> {
    use crate::ai::relation::relation;
    let (f, _) = nearest_flagship(v, s)?;
    (v.in_space(e)
        && v.armed_ready(e)
        && e.ai.enemy == s.id
        && e.order.obj == s.id
        && v.speed_of(e) > s.speed
        && relation(v, f, e) < v.w.rules.balance.military.enemy)
        .then_some(f.id)
}

/// Враг военного рядом с флагманом: кандидат — корабль в космосе звезды с отношением
/// ниже 10 без перемирия, по порядку списка звезды; `о = атака · max(1; атака_моя / защита)`; ближе наибольшей дальности
/// своих годных орудий (строго) — `о · линейно(d; мин → 1,5, макс → 1)`, иначе (и без орудий) — `о · d / (скорость_моя +
/// 1) · линейно(к; 0,5 → 0,25, 2 → 1)`, `к = (скорость_моя + 1) / (скорость_канд + 1)`; «Бертор» ×5, «Клиг» ×0,25.
/// Лучшая оценка в начале −1, берётся строго большая; не нашёлся — `None` (враг не меняется).
pub(crate) fn flagship_pick(v: &View, s: &Ship) -> Option<ShipId> {
    let mil = &v.w.rules.balance.military;
    use crate::ai::relation::relation;
    let (my_attack, _) = super::power::attack_defense(v, s);
    let (min_r, max_r) = ranges(v, s, s);
    let mut best = -1.0;
    let mut enemy = None;
    for &id in v.ships_in(s.star) {
        let Some(x) = v.ship(id) else { continue };
        if x.id == s.id
            || !v.in_space(x)
            || s.ai.truce_with(x.id)
            || x.ai.truce_with(s.id)
            || relation(v, s, x) >= mil.enemy
        {
            continue;
        }
        let (attack, defense) = super::power::attack_defense(v, x);
        let mut score = attack * defense.map_or(1.0, |d| (my_attack / d.max(1e-12)).max(1.0));
        let d = dist((s.x, s.y), (x.x, x.y));
        if max_r > d {
            score *= lerp_clamped(d, min_r, mil.near, max_r, 1.0);
        } else {
            let k = (s.speed + 1.0) / (x.speed + 1.0);
            score = score * d / (s.speed + 1.0)
                * lerp_clamped(k, mil.low_ratio, mil.weak, mil.high_ratio, 1.0);
        }
        match x.look.dominator.map(|d| d.0) {
            Some(6) => score *= mil.target_bertor,
            Some(7) => score *= mil.target_minor,
            _ => {}
        }
        if score > best {
            best = score;
            enemy = Some(x.id);
        }
    }
    enemy
}

/// Выбор врага военного: рядом дружественный флагман — по его оценке каждые сутки (без «липкости»
/// и годного оружия); иначе — обычный выбор, если прежний враг не годен и оружие есть.
fn choose_enemy(v: &View, s: &Ship) -> Option<ShipId> {
    if near_flagship(v, s) {
        flagship_pick(v, s)
    } else if v.armed(s) && !enemy_ok(v, s, true) {
        military_pick(v, s, false)
    } else {
        None
    }
}

fn field<'a>(v: &'a View, s: &Ship) -> Option<Field<'a>> {
    let mil = &v.w.rules.balance.military;
    use crate::ai::relation::relation;
    if !v.armed_ready(s) {
        return None;
    }
    let (min_c, max_c) = ranges(v, s, s);
    if max_c < mil.minimum_range {
        return None;
    }
    let others: Vec<&Ship> = v
        .ships_in(s.star)
        .iter()
        .filter_map(|id| v.ship(*id))
        .filter(|o| o.id != s.id && crate::ship_talk::in_open_space(o))
        .collect();
    let hostile = |o: &Ship| relation(v, s, o) < mil.enemy;
    let enemies: Vec<&Ship> = others.iter().copied().filter(|o| hostile(o)).collect();
    let allies: Vec<&Ship> = others
        .iter()
        .copied()
        .filter(|o| {
            relation(v, s, o) >= mil.friend
                && (o.look.label == LABEL_MILITARY
                    || v.ship(o.ai.enemy)
                        .is_some_and(|e| o.ai.enemy != 0 && hostile(e)))
        })
        .collect();
    if enemies.len() <= mil.field_threshold || allies.is_empty() {
        return None;
    }
    Some(Field {
        enemies,
        allies,
        min_c,
        max_c,
    })
}

/// Врагов ближе наибольшей своей дальности.
fn near_enemies(s: &Ship, f: &Field) -> usize {
    f.enemies
        .iter()
        .filter(|o| (o.x - s.x).powi(2) + (o.y - s.y).powi(2) < f.max_c * f.max_c)
        .count()
}

/// Усиление узлами в бою («Манёвр флагмана»): пилот малок, человек или гаалец, `в` > 0: `ф = remap(свободно; 0 → 0,5,
/// П div 4 → 1) · 3 / (в + 2) · remap(прочность; 0 → 0,1, П div 2 → 1)`; пока `50 − 90·ф > усиление` и узлов ≥ 50 —
/// списать 50, усиление `+20`.
fn flag_boost(cfg: &crate::balance::Military, s: &Ship, f: &Field, fl: &mut FlagNodes) {
    if !matches!(s.race, 0 | 2 | 4) {
        return;
    }
    let near = near_enemies(s, f);
    let Some(h) = s.gear.equipment.iter().find(|i| i.kind == HULL) else {
        return;
    };
    if near == 0 {
        return;
    }
    fl.recalc = true;
    let free = f64::from(super::items::free_space(s));
    let k = lerp_clamped(
        free,
        0.0,
        cfg.boost_crowded,
        f64::from(h.size / cfg.boost_free),
        1.0,
    ) * cfg.boost_factor
        / (near as f64 + cfg.boost_near)
        * lerp_clamped(
            f64::from(h.hp),
            0.0,
            cfg.boost_low,
            f64::from(h.size / cfg.boost_hull),
            1.0,
        );
    let mut left = crate::ship_support::nodes(s) - fl.spend;
    let mut boost = f64::from(effect(s, BOOST));
    while cfg.boost_target - cfg.boost_slope * k > boost && left >= cfg.boost_price {
        left -= cfg.boost_price;
        fl.spend += cfg.boost_price;
        fl.boost_add += cfg.boost_step;
        boost += cfg.boost_step;
    }
}

/// Флагман после пересчёта показателей: узлы потрачены, форсаж снят, скорость — с выходом
/// двигателя после суточной прибавки. `None` — пересчёта не было.
fn recalculated(v: &View, s: &Ship, fl: &FlagNodes) -> Option<Ship> {
    if !fl.recalc {
        return None;
    }
    let mut s = s.clone();
    apply_flag_nodes_with(&v.w.rules.balance.decay, &mut s, fl);
    s.afterburner = false;
    s.ai.speed_recalc = true;
    s.speed = v.w.day_speed(&s);
    Some(s)
}

/// Манёвр флагмана: усиление узлами, пересчёт показателей, выбор — уже с новой скоростью.
fn boosted_maneuver(v: &View, s: &Ship, f: &Field, rng: &mut ShipRng, fl: &mut FlagNodes) -> Goal {
    flag_boost(&v.w.rules.balance.military, s, f, fl);
    let speed = recalculated(v, s, fl).map_or(s.speed, |x| x.speed);
    maneuver(v, s, f, speed, rng)
}

#[allow(clippy::approx_constant)]
const PI_VANILLA: f64 = 3.141_592_6;

/// Враг в оценке манёвра: атака, защита, ремонт, площадные очки, дальности орудий.
type Foe = (f64, f64, f64, f64, (f64, f64));

/// Оценщик точки манёвра (п. 4 «Выбор манёвра»): веса считаются один раз.
struct Judge<'a> {
    s: &'a Ship,
    f: &'a Field<'a>,
    /// Враги и союзники: атака, защита, ремонт, площадные очки, дальности.
    en: Vec<Foe>,
    al: Vec<(f64, f64, (f64, f64))>,
    vp: f64,
    vs: f64,
    near: usize,
    att: f64,
    def: f64,
    speed: f64,
    diam: f64,
    /// Протоплазма звезды, которую флагман может взять и которая не в радиусе захвата: точка, узлы; радиус захвата.
    nodes: Vec<((f64, f64), f64)>,
    hook_r: f64,
    fei: bool,
}

impl<'a> Judge<'a> {
    fn new(v: &View, s: &'a Ship, f: &'a Field<'a>, speed: f64) -> Judge<'a> {
        let mil = &v.w.rules.balance.military;
        let ad = |x: &Ship| {
            let (a, d) = super::power::attack_defense(v, x);
            (a, d.unwrap_or(1.0))
        };
        let en: Vec<_> = f
            .enemies
            .iter()
            .map(|e| {
                let (a, d) = ad(e);
                (a, d, repair_of(v, e), area_points(v, s, e), ranges(v, s, e))
            })
            .collect();
        let al: Vec<_> = f
            .allies
            .iter()
            .map(|x| {
                let (a, d) = ad(x);
                (a, d, ranges(v, s, x))
            })
            .collect();
        let pl_s =
            area_points(v, s, s) + f.allies.iter().map(|x| area_points(v, s, x)).sum::<f64>();
        let rem_s = repair_of(v, s) + f.allies.iter().map(|x| repair_of(v, x)).sum::<f64>();
        let pl_v: f64 = en.iter().map(|e| e.3).sum();
        let rem_v: f64 = en.iter().map(|e| e.2).sum();
        let vp = lerp_clamped(
            pl_s * rem_v - pl_v * rem_s,
            -mil.field_scale,
            -mil.field_power,
            mil.field_scale,
            mil.field_power,
        );
        let hull = s.gear.equipment.iter().find(|i| i.kind == HULL);
        let vs = hull.map_or(mil.healthy, |h| {
            lerp_clamped(
                f64::from(h.hp),
                0.0,
                mil.wounded,
                f64::from(h.size),
                mil.healthy,
            )
        });
        let (att, def) = ad(s);
        let star = v.w.stars.get(&s.star);
        let diam = star.map_or(4000.0, |st| v.w.kept_diameter(st));
        // Узлы — если у флагмана годный захват.
        let hook_r = v.hook_range(s).map_or(0.0, f64::from);
        let power = v.hook(s).map(|_| super::items::hook_power(v, s));
        let free = super::items::free_space(s).max(0);
        let nodes = match (power, star) {
            (Some(pw), Some(st)) => st
                .ai
                .items
                .iter()
                .filter(|it| it.kind == crate::item_look::PROTOPLASM && it.size <= pw)
                .filter(|it| (it.x - s.x).hypot(it.y - s.y) > hook_r)
                .map(|it| ((it.x, it.y), f64::from(it.size.min(free))))
                .collect(),
            _ => Vec::new(),
        };
        Judge {
            s,
            f,
            en,
            al,
            vp,
            vs,
            near: near_enemies(s, f),
            att,
            def,
            speed: speed.round_ties_even(),
            diam,
            nodes,
            hook_r,
            fei: s.race == 3,
        }
    }

    /// `Оц(p) = Выг − Риск`.
    fn score(&self, cfg: &crate::balance::Military, p: (f64, f64)) -> f64 {
        let v = self.speed;
        let dist = |x: &Ship| (p.0 - x.x).hypot(p.1 - x.y);
        let (mut inc, mut ap, mut best, mut pp) = (0.0, 0.0, 0.0f64, 0.0);
        for (e, &(a0, de, re, pl, (mn, mx))) in self.f.enemies.iter().zip(&self.en) {
            let d = dist(e);
            let ve = e.speed;
            let a = a0
                * (1.0
                    + pl * cfg.attack
                        * lerp_clamped(self.vp, 0.0, cfg.small_attack, cfg.field_power, 1.0));
            let mut t = a * lerp_clamped(d, mn, 1.0, mx, 0.0);
            if cfg.effective * a > t {
                t += (a - t) * ve / (ve + d - mn).max(1e-6);
            }
            if e.order.kind == OrderKind::Follow && e.order.obj == self.s.id {
                t *= lerp_clamped(v / ve.max(1.0), cfg.relative_speed, 0.0, 1.0, 1.0);
            }
            inc += t;
            let mut u = a * lerp_clamped(d, self.f.min_c, 1.0, self.f.max_c, 0.0);
            if cfg.effective * a > u {
                u += (a - u) * v / (v + d - self.f.min_c).max(1e-6);
            }
            u /= self.att.max(de)
                * (1.0
                    + re * cfg.area_defense
                        * lerp_clamped(self.vp, 0.0, 1.0, cfg.field_power, cfg.small_defense));
            if e.look.dominator.is_some_and(|x| x.0 == 6) {
                u *= cfg.bertor_defense;
            }
            best = best.max(u);
            ap += cfg.extra_gain * u;
        }
        ap += best;
        for (x, &(a, dx, (mn, mx))) in self.f.allies.iter().zip(&self.al) {
            let d = dist(x);
            pp += a * lerp_clamped(d, self.f.min_c, 1.0, self.f.max_c, 0.0) / self.att.max(dx);
            let mut t = a * lerp_clamped(d, mn, 1.0, mx, 0.0);
            let rest = a - t;
            if rest > cfg.rest * t {
                t += rest * x.speed / (x.speed + d - mn).max(1e-6);
            }
            inc -= cfg.penalty * t;
        }
        let mut nod = 0.0;
        for &(q, k) in &self.nodes {
            let d = (p.0 - q.0).hypot(p.1 - q.1);
            nod += if d <= self.hook_r {
                k
            } else {
                k * lerp_clamped(
                    d,
                    self.hook_r,
                    cfg.hook_gain,
                    cfg.hook_distance * self.hook_r,
                    0.0,
                )
            };
        }
        if !self.fei {
            nod *= cfg.nodes_bonus;
        }
        let (mut gain, risk) = if self.near > 0 {
            (
                ap + cfg.nodes * nod + pp * self.vp,
                inc / self.def.max(1e-9) * self.vs,
            )
        } else {
            (ap + cfg.nodes * nod, 0.0)
        };
        let c = p.0.hypot(p.1);
        let dd = self.diam;
        gain *= lerp_clamped(c, cfg.near_edge * dd, 1.0, cfg.far_edge * dd, cfg.edge_gain);
        if c > cfg.far_edge * dd {
            gain = dd * gain * cfg.far_edge / c;
        }
        gain - risk
    }

    /// Деление на сутки пути: `⌊|p − флагман| / (v + 1)⌋ + 1`.
    fn per_day(&self, p: (f64, f64), x: f64) -> f64 {
        let d = (p.0 - self.s.x).hypot(p.1 - self.s.y);
        x / ((d / (self.speed + 1.0)).floor() + 1.0)
    }
}

/// Только боевой манёвр флагмана, без суточной починки и патруля.
pub(crate) fn combat_maneuver(
    v: &View,
    s: &Ship,
    rng: &mut ShipRng,
    patch: &mut Patch,
) -> Option<Goal> {
    if s.ai.sub_kind != 1 {
        return None;
    }
    let f = field(v, s)?;
    let mut fl = FlagNodes {
        avg: v.w.rules.hull_average_size,
        ..Default::default()
    };
    let goal = boosted_maneuver(v, s, &f, rng, &mut fl);
    patch.refresh |= fl.recalc;
    if fl.spend > 0 {
        patch.flag_nodes = Some(fl);
    }
    Some(goal)
}

/// Выбор манёвра (пп. 5–7): корабли-кандидаты (союзники, затем враги), 41 точка (82 тяги `I` генератора флагмана);
/// корабль не хуже лучшей точки — следование (союзнику режим 0, врагу 1), иначе полёт в лучшую точку.
fn maneuver(v: &View, s: &Ship, f: &Field, speed: f64, rng: &mut ShipRng) -> Goal {
    let mil = &v.w.rules.balance.military;
    let j = Judge::new(v, s, f, speed);
    let mut ship: Option<(ShipId, u32, f64)> = None;
    for (list, mode) in [(&f.allies, 0), (&f.enemies, 1)] {
        for x in list.iter() {
            let o = j.per_day((x.x, x.y), j.score(mil, (x.x, x.y)));
            if ship.is_none_or(|b| o > b.2) {
                ship = Some((x.id, mode, o));
            }
        }
    }
    let rs =
        v.w.stars
            .get(&s.star)
            .map_or(mil.safe_radius, |st| st.safe_radius);
    let speed = j.speed as i32;
    let mut best: Option<((f64, f64), f64)> = None;
    for n in 0..mil.trials {
        let rho = f64::from(rng.int(speed / mil.speed_div, speed));
        let mut a = f64::from(rng.int(0, 360));
        if a > 180.0 {
            a -= 360.0;
        }
        let a = a * PI_VANILLA / 180.0;
        let (mut x, mut y) = (s.x + a.cos() * rho, s.y + a.sin() * rho);
        let r2 = x * x + y * y;
        if r2 < mil.center {
            let lim = (mil.safe_factor * rs).round_ties_even() as i32;
            for _ in 0..mil.attempts {
                x = f64::from(rng.int(-lim, lim));
                y = f64::from(rng.int(-lim, lim));
                if x * x + y * y > rs * rs {
                    break;
                }
            }
        } else if r2 <= rs * rs {
            let k = (rs + 1.0) / r2.sqrt();
            (x, y) = (x * k, y * k);
        }
        let raw = j.score(mil, (x, y));
        let o = if n == 0 { raw } else { j.per_day((x, y), raw) };
        if best.is_none_or(|b| o > b.1) {
            best = Some(((x, y), o));
        }
    }
    match (ship, best) {
        (Some((id, mode, o)), Some((_, b))) if o >= b => Goal::Follow(id, mode),
        (_, Some((p, _))) => Goal::Fly(p),
        (Some((id, mode, _)), None) => Goal::Follow(id, mode),
        (None, None) => Goal::Fly((s.x, s.y)),
    }
}

/// «Патрульный день» военного: `(id + номер дня) mod 100 < 25`.
pub fn patrol_day(id: ShipId, day: u32) -> bool {
    patrol_day_with(&Default::default(), id, day)
}
pub(crate) fn patrol_day_with(cfg: &crate::balance::Military, id: ShipId, day: u32) -> bool {
    (id.wrapping_add(day)) % 100 < cfg.patrol
}

/// Страх военного: корпус `< 30 %` и `< 200`, или `< 130`.
pub(crate) fn afraid(v: &View, s: &Ship) -> bool {
    super::fear::military(v, s)
}

/// Группа военной операции, в которую входит корабль.
pub(crate) fn group_of<'a>(v: &'a View, id: ShipId) -> Option<&'a crate::aidata::Group> {
    v.group_of(id)
}

/// Бой в звезде.
fn battle(v: &View, star: StarId) -> bool {
    v.w.stars.get(&star).is_some_and(|st| st.ai.battle)
}

/// Итог шага маршрута группы.
enum Step {
    /// Корабль остаётся в группе, шаг (возможно, изменился).
    Stay(u16),
    /// Пришёл на звезду-цель: корабль выходит из группы и воюет по своему дереву.
    Leave,
    /// Выход из группы в бой: выбор врага и обычная погоня ещё внутри шага, затем дерево.
    Fight,
}

fn group_step(
    v: &View,
    s: &Ship,
    g: &crate::aidata::Group,
    tree: &mut Tree,
    rng: &mut ShipRng,
    patch: &mut Patch,
    fl: Option<&FlagNodes>,
) -> Step {
    let mil = &v.w.rules.balance.military;
    let here = s.star;
    let mut step = usize::from(s.ai.group_step);
    for _ in 0..4 {
        let Some(p) = g.route.get(step) else {
            return Step::Leave;
        };
        match (step, p.kind) {
            (0 | 3, 3) => {
                if p.obj == here {
                    step += 1;
                    if step >= 4 {
                        return Step::Leave;
                    }
                    continue;
                }
                if tree.empty() || tree.kind() == OrderKind::Follow {
                    tree.set(Goal::Jump(p.obj), false);
                }
            }
            (1, 2) => {
                let planet = p.obj & !OBJ_SHIP_BIT;
                let pl = v.w.planets.get(&planet);
                if pl.is_some_and(|pl| pl.star == here) {
                    if battle(v, here) || pl.is_some_and(|pl| !coalition(pl.owner)) {
                        return Step::Fight;
                    }
                    if tree.empty() || tree.kind() == OrderKind::Follow {
                        tree.set(Goal::Land(planet), false);
                    }
                }
            }
            (2, 1) => {
                if battle(v, here) {
                    return Step::Fight;
                }
                if p.wait_day <= v.day() as i32 {
                    step += 1;
                    continue;
                }
                if p.wait_day - v.day() as i32 > mil.alert_days
                    && let Some(e) = v.ship(s.ai.enemy).filter(|e| {
                        s.ai.enemy != 0 && e.id != s.id && e.star == here && v.in_space(e)
                    })
                {
                    alert_group(v, s, g, step as u16, e.id, patch);
                    aim_repaired(v, s, fl, rng, patch);
                    pursue_or_retreat(v, s, tree, patch, rng, Some(e.id), mil.retreat, |e| {
                        retreat_to(v, s, e)
                    });
                    return Step::Stay(step as u16);
                }
                let dx = rng.real(-mil.scatter, mil.scatter);
                let dy = rng.real(-mil.scatter, mil.scatter);
                tree.set(Goal::Fly((p.x + dx, p.y + dy)), false);
            }
            _ => {}
        }
        break;
    }
    Step::Stay(step as u16)
}

/// Записать врага `enemy` корабля `s` товарищам по группе на точке ожидания:
/// корабли списка звезды в обычном космосе на том же шаге `step`, у которых врага нет (враг в другой звезде — уже занят)
/// и перемирие не с ним. Гонятся они в свой ход.
fn alert_group(
    v: &View,
    s: &Ship,
    g: &crate::aidata::Group,
    step: u16,
    enemy: ShipId,
    patch: &mut Patch,
) {
    patch.alerted.extend(
        v.ships_in(s.star)
            .iter()
            .filter_map(|id| v.ship(*id))
            .filter(|x| {
                x.id != s.id
                    && g.ships.contains(&x.id)
                    && v.in_space(x)
                    && x.ai.group_step == step
                    && x.ai.enemy == 0
                    && !x.ai.truce_with(enemy)
            })
            .map(|x| super::help::Helper {
                ship: x.id,
                target: enemy,
            }),
    );
}

/// Станции текущей звезды по порядку её списка, на которые корабль может сесть: вид 6…13, в обычном космосе, не враг самого корабля, её
/// отношение к нему не «враждебно» (≥ 10), посадка не запрещена, положение 7 и 8 — только для кораблей в положении
/// 6…8, и проходит `ok(положение)`.
pub(super) fn stations<'a>(v: &'a View, s: &Ship, ok: impl Fn(u8) -> bool) -> Vec<&'a Ship> {
    let hostile = v.w.rules.balance.conduct.hostile;
    v.ships_in(s.star)
        .iter()
        .filter_map(|id| v.ship(*id))
        .filter(|x| {
            x.id != s.id
                && (6..=13).contains(&kind_of(x))
                && v.in_space(x)
                && s.ai.enemy != x.id
                && !x.ai.no_landing
                && admits(x, s)
                && ok(x.ai.standing)
                && super::relation::relation(v, x, s) >= hostile
        })
        .collect()
}

/// Пускает ли станция по положению: 7 и 8 — только корабль в положении 6…8, прочие, и
/// пиратская база `PB` (6), — всех.
pub(super) fn admits(station: &Ship, s: &Ship) -> bool {
    !matches!(station.ai.standing, 7 | 8) || (6..=8).contains(&s.ai.standing)
}

/// Ближайшая из [`stations`] по квадрату расстояния; при равенстве — первая по списку звезды.
pub(super) fn nearest_station(v: &View, s: &Ship, ok: impl Fn(u8) -> bool) -> Option<ShipId> {
    let mut best: Option<(f64, ShipId)> = None;
    for x in stations(v, s, ok) {
        let d = (x.x - s.x).powi(2) + (x.y - s.y).powi(2);
        if best.is_none_or(|(b, _)| d < b) {
            best = Some((d, x.id));
        }
    }
    best.map(|(_, id)| id)
}

/// Сбор предметов флагмана: лимит 50 ходов, тяг нет.
fn flag_collect(v: &View, s: &Ship, tree: &mut Tree) {
    let limit = v.w.rules.balance.military.flag_pickup;
    super::items::collect(v, s, tree, limit, super::items::Collector::Flagship);
}

/// Назначить цели орудий корабля; у флагмана — после сегодняшней починки узлами `fl`: починенное
/// орудие стреляет, и при втором назначении тоже.
fn aim_repaired(v: &View, s: &Ship, fl: Option<&FlagNodes>, rng: &mut ShipRng, patch: &mut Patch) {
    let Some(fl) = fl.filter(|f| f.spend > 0) else {
        return super::aim(v, s, rng, patch);
    };
    let mut c = s.clone();
    apply_flag_nodes_with(&v.w.rules.balance.decay, &mut c, fl);
    super::aim(v, &c, rng, patch);
}

pub fn decide(v: &View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch) -> Act {
    // Флагман: выплата и починка узлами до решения.
    let flagship = s.ai.sub_kind == 1;
    if flagship && let Some(money) = flagship_pay(v, s) {
        patch.money = Some(money);
    }
    let mut fl = FlagNodes {
        avg: v.w.rules.hull_average_size,
        ..FlagNodes::default()
    };
    if flagship && crate::ship_talk::in_open_space(s) {
        flag_repairs(v, s, afraid(v, s), &mut fl);
    }
    // Список подбора — каждый день в космосе: обычный военный не
    // принимает ничего, флагман — протоплазму в радиусе крюка (menu, сутки 303, звезда 9: флагман 1038 тянет две
    // протоплазмы и проходит 75 вместо 207).
    if v.in_space(s) {
        let list = super::items::pickup_list(v, s);
        if list != s.ai.pickups {
            patch.pickups = Some(list);
        }
    }
    // Починка узлами стоит до выбора врага, отхода и погони: решения дерева —
    // уже с новой скоростью и без форсажа начала суток. Сами узлы кораблю дерева не записаны: их счёт ведёт `fl`.
    let fixed = recalculated(v, s, &fl).map(|r| {
        let mut c = s.clone();
        (c.speed, c.afterburner, c.ai.speed_recalc) = (r.speed, r.afterburner, true);
        c
    });
    let s = fixed.as_ref().unwrap_or(s);
    // Флагман назначает цели орудий после починки узлами и списка подбора.
    if flagship {
        aim_repaired(v, s, Some(&fl), rng, patch);
    }
    let act = decide_tree(v, s, rng, patch, flagship.then_some(&mut fl));
    patch.refresh |= fl.recalc;
    if fl.spend > 0 {
        patch.flag_nodes = Some(fl);
    }
    act
}

/// Флагман без приказа после манёвра, вне группы.
/// Вторая тяга нужна и при единственной подходящей станции.
fn flagship_station(v: &View, s: &Ship, rng: &mut ShipRng) -> Option<ShipId> {
    let roll = rng.int(1, 100);
    if roll > v.w.rules.balance.military.station_chance {
        let speed = super::items::speed_now(v, s);
        let far: Vec<ShipId> = stations(v, s, |k| (2..=5).contains(&k))
            .into_iter()
            .filter(|st| {
                let (dx, dy) = ((st.x - s.x) as f32, (st.y - s.y) as f32);
                dx * dx + dy * dy >= (speed * speed) as f32
            })
            .map(|st| st.id)
            .collect();
        if !far.is_empty() {
            let i = rng.int(0, far.len() as i32 - 1) as usize;
            return Some(far[i]);
        }
    }
    None
}

fn decide_tree(
    v: &View,
    s: &Ship,
    rng: &mut ShipRng,
    patch: &mut Patch,
    mut fl: Option<&mut FlagNodes>,
) -> Act {
    let mil = &v.w.rules.balance.military;
    let here = s.star;
    let flagship = fl.is_some();
    let mut tree = Tree::new(s);
    // Цель в другой звезде; телепорт внутри своей (база `CB`) — не уход.
    if tree.kind() == OrderKind::Follow && !v.ship(s.order.obj).is_some_and(|t| t.star == here) {
        tree.clear();
    }

    // Страх — и у члена группы: сперва бегство, в те же сутки шаг маршрута.
    let fear = afraid(v, s);
    patch.in_fear = Some(fear);
    let group = group_of(v, s.id);
    let mut landing = false;
    if fear {
        // Форсаж в страхе: вызов при посадке или прыжке; затем, если приказ не
        // посадка, — посадка на планету очереди и ещё один вызов.
        super::afterburner::call_if_fleeing(v, s, &tree, patch);
        landing = tree.kind() == OrderKind::Land;
        if !landing {
            let q = local_queue(v, s, |p| coalition(p.owner));
            // Очередь пуста — ближайшая станция в положении «коалиция военное» или «активное», на которую можно сесть: посадка «абсолютно», форсаж пересчитывается. Тяг нет.
            let refuge = match nearest_in_queue(v, s, &q) {
                Some(e) => Some(e.goal(here)),
                None => nearest_station(v, s, |k| matches!(k, 2 | 3)).map(Goal::Dock),
            };
            if let Some(g) = refuge {
                tree.set(g, true);
                super::afterburner::call(v, s, &tree, patch);
                landing = true;
            }
        }
    }
    // Перед шагом маршрута форсаж снимается с пересчётом показателей: бегущий член группы летит без
    // него. У флагмана — уже после сегодняшней починки узлами: её счёт в `fl`, не на корабле.
    let calm;
    let s = if group.is_some() {
        patch.afterburner = Some(false);
        let mut c = s.clone();
        (c.afterburner, c.ai.speed_recalc) = (false, true);
        c.speed = fl
            .as_deref()
            .and_then(|f| recalculated(v, &c, f))
            .map_or_else(|| v.w.day_speed(&c), |x| x.speed);
        calm = c;
        &calm
    } else {
        s
    };
    let mut grouped = false;
    let mut broke_up = false;
    if let Some(g) = group {
        match group_step(v, s, g, &mut tree, rng, patch, fl.as_deref()) {
            Step::Stay(step) => {
                if step != s.ai.group_step {
                    patch.group_step = Some(step);
                }
                grouped = true;
            }
            Step::Leave => {
                patch.leave_group = true;
                broke_up = true;
            }
            Step::Fight => {
                patch.leave_group = true;
                broke_up = true;
                // Цели орудий заново до выбора врага: враг прежний, но проход по враждебным уже идёт.
                aim_repaired(v, s, fl.as_deref(), rng, patch);
                if let Some(e) = choose_enemy(v, s) {
                    patch.enemy = Some(e);
                }
                let enemy = patch.enemy.unwrap_or(s.ai.enemy);
                pursue_or_retreat(
                    v,
                    s,
                    &mut tree,
                    patch,
                    rng,
                    (enemy != 0).then_some(enemy),
                    mil.retreat,
                    |e| retreat_to(v, s, e),
                );
            }
        }
    }
    // Дальше корабль — с врагом, выбранным внутри шага.
    let chosen;
    let s = match patch.enemy {
        Some(e) if e != s.ai.enemy => {
            let mut c = s.clone();
            c.ai.enemy = e;
            chosen = c;
            &chosen
        }
        _ => s,
    };
    if grouped {
        let (act, abs) = tree.finish();
        patch.absolute = abs;
        return act;
    }
    // Группа распалась на этом шаге — враг и погоня и в страхе, дальше как без него.
    let fear = fear && !broke_up;
    // Враг «липкий»: выбирается заново, только если его нет, он в другой звезде или сидит на планете больше трёх суток.
    // Если новый не нашёлся, прежний остаётся: военный сутками держит врага, сидящего на
    // планете, и каждый день летит в точку планеты.
    // Рядом дружественный флагман — выбор по его оценке каждые сутки; в страхе выбор — ниже, только
    // если корабль не садится и сесть некуда.
    let mut enemy = (s.ai.enemy != 0).then_some(s.ai.enemy);
    if !fear && let Some(e) = choose_enemy(v, s) {
        enemy = Some(e);
        patch.enemy = Some(e);
    }
    let mut valid = enemy
        .and_then(|id| v.ship(id))
        .is_some_and(|e| e.star == here && !e.hyper && e.id != s.id);
    // Флагман: манёвр вместо погони, если его условия выполнены.
    let man = fl.is_some().then(|| field(v, s)).flatten();
    if !fear {
        match (&man, fl.as_deref_mut()) {
            (Some(f), Some(nodes)) => {
                tree.set(boosted_maneuver(v, s, f, rng, nodes), false);
            }
            _ => pursue_or_retreat(
                v,
                s,
                &mut tree,
                patch,
                rng,
                enemy.filter(|_| valid),
                mil.retreat,
                |e| retreat_to(v, s, e),
            ),
        }
    }
    if fear {
        // Выбор врага в страхе: не садится и сесть некуда.
        if !landing && let Some(e) = choose_enemy(v, s) {
            enemy = Some(e);
            patch.enemy = Some(e);
            valid = v
                .ship(e)
                .is_some_and(|x| x.star == here && !x.hyper && x.id != s.id);
        }
        // Шаг погони в страхе — когда сесть некуда: прежнее следование снимается при любом приказе.
        if !landing {
            match (&man, fl) {
                (Some(f), Some(nodes)) => {
                    tree.set(boosted_maneuver(v, s, f, rng, nodes), false);
                }
                _ => pursue_or_retreat(
                    v,
                    s,
                    &mut tree,
                    patch,
                    rng,
                    enemy.filter(|_| valid),
                    mil.retreat,
                    |e| retreat_to(v, s, e),
                ),
            }
        }
        // Флагман без станции и группы патрульной точки не берёт: может остаться без приказа.
        if tree.empty() && !flagship {
            tree.set(
                Goal::Fly(box_point_with(&v.w.rules.balance.conduct, rng)),
                false,
            );
        }
        let (act, abs) = tree.finish();
        patch.absolute = abs;
        return act;
    }
    if !tree.empty() {
        let (act, abs) = tree.finish();
        patch.absolute = abs;
        return act;
    }
    if flagship {
        // Расстояния до станций и предметов — уже с пересчитанной скоростью.
        let after = fl.as_deref().and_then(|fl| recalculated(v, s, fl));
        let s = after.as_ref().unwrap_or(s);
        if broke_up {
            flag_collect(v, s, &mut tree);
            if tree.empty() {
                let roll = rng.int(1, 100);
                if roll > mil.station_breakup
                    && let Some(st) = nearest_station(v, s, |_| true)
                {
                    tree.set(Goal::Dock(st), false);
                }
            }
        } else {
            if let Some(id) = flagship_station(v, s, rng) {
                tree.set(Goal::Dock(id), false);
            }
            if tree.empty() {
                flag_collect(v, s, &mut tree);
            }
        }
    }

    // Патрульный день — только в родной звезде: вдали от неё и в такой день летят домой.
    let at_home = (v.w.planets.get(&s.ai.home)).is_some_and(|p| p.star == here);
    if tree.empty()
        && !broke_up
        && at_home
        && patrol_day_with(&v.w.rules.balance.military, s.id, v.day())
    {
        tree.set(Goal::Fly(orbit_point(v, here, rng)), false);
    } else if tree.empty() {
        // «Домой»: родная планета в этой звезде — посадка; иначе прыжок в родную звезду или случайная планета очереди.
        let home = s.ai.home;
        let mut done = false;
        if let Some(hp) = v.w.planets.get(&home) {
            if hp.star == here {
                tree.set(Goal::Land(home), false);
                done = true;
            } else {
                let r = v.jump_radius(s);
                let d = v.w.star_dist(here, hp.star).unwrap_or(f64::MAX);
                if v.tank_full(s) || (r as f64) * (r as f64) >= d * d {
                    tree.set(Goal::Jump(hp.star), false);
                    done = true;
                }
            }
        }
        if !done {
            let q = local_queue(v, s, |p| coalition(p.owner));
            if q.is_empty() {
                tree.set(
                    Goal::Fly(box_point_with(&v.w.rules.balance.conduct, rng)),
                    false,
                );
            } else {
                let i = rng.int(0, q.len() as i32 - 1) as usize;
                tree.set(q[i].goal(here), false);
            }
        }
    }
    let (act, abs) = tree.finish();
    patch.absolute = abs;
    let _ = dist;
    act
}
