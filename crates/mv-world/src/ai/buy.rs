//! Покупка снаряжения на планете и у станции: значения выдуманных
//! предметов набора с улучшениями, оценка полезности торговца (транспорт, лайнер, дипломат) и пирата (типы 0…3),
//! вызов покупки с повтором и доход лайнера и дипломата.
//!
//! Вызов: обновить гладкие показатели корабля, сдать бесполезное надетое, выбрать заменяемое орудие, посчитать
//! свободный вес, просмотреть предложения и купить одно с наибольшим усилением (старое продаётся за остаточную цену),
//! расходовать номера предметов набора; если денег стало больше, чем в начале вызова, — новый набор сразу же.
//!
//! Предметы с модулями: суммы бонусов корабля в показателях, сканерные метки орудий и синергия особого модуля
//! (пп. 1…9); обычный микромодуль предложений главной пиратской планеты.
//!
//! Корпус-предложение: значения предмета, оценка по броне, слотам и массе, обратный
//! знак свободного веса, новый корпус — первым в списке; в оценке слотов — и места артефактов и форсажа.
//! «Необходимый комплект»: после покупки, если нет двигателя, орудий или захвата при его слоте, —
//! обычные вызовы с вливаниями 1000·1,3ⁿ, деньги в конце не больше начальных. Особый модуль корпуса корабля переходит
//! на предложение с пересчётом веса и цены; корпус с пиратской планеты — «построен пиратами».
//!
//! Защита предмета учитывает запрет выброса и имя привязки скрипта. Покупают транспорты, пираты и рейнджеры. Оценка урона
//! пирата: начальный множитель артефактов, сбои с множителем `k`, кислота, «выводящее» ×4 у
//! типа 3 и ракетное ×1,2 у всех. Сила сканера учитывает артефакты и годность. ReduceEngine меняет замедление, ScanBonus — множитель.

use super::power;
use super::shop::{self, OFFER_HULL, OFFER_WEAPON, Offer, OfferSet, Seller};
use super::view::*;
use crate::model::*;
use crate::shopdata::{
    forsage_slot, gear_slot, gun_slots, hull_has_forsage, module_price, module_weight,
    special_price,
};
use crate::speed::{ENGINE, HULL, TANK, WEAPON_FIRST, WEAPON_LAST, lerp_clamped};

const SCANNER: u8 = 46;
/// Захват (вид 48, слот 3).
const GRAB: u8 = 48;
/// Артефакт-антиграв (вид 22).
const ART_ANTIGRAV: u8 = 22;

/// Множитель цены по владельцу 0…7: тот же, что у цены топлива и дохода.
pub use crate::loot::OWNER_PRICE;
/// Веса слотов радара, сканера, дроида, захвата, защиты, орудий, артефактов, форсажа в оценке `ОП`: пират, торговец, рейнджер по карьере (торговец, пират, воин), воин.
pub(crate) const SLOT_PIRATE: [f64; 8] = [100.0, 150.0, 150.0, 400.0, 150.0, 100.0, 20.0, 100.0];
pub(crate) const SLOT_TRADER: [f64; 8] = [200.0, 0.0, 150.0, 0.0, 150.0, 50.0, 0.0, 0.0];
pub(crate) const SLOT_RANGER: [[f64; 8]; 3] = [
    [150.0, 80.0, 100.0, 500.0, 100.0, 75.0, 30.0, 30.0],
    [100.0, 150.0, 150.0, 500.0, 150.0, 150.0, 30.0, 50.0],
    [120.0, 120.0, 200.0, 500.0, 200.0, 100.0, 30.0, 30.0],
];
pub(crate) const SLOT_WARRIOR: [f64; 8] = [80.0, 80.0, 200.0, 0.0, 200.0, 150.0, 0.0, 10.0];
/// Веса «базы»: места и навыки — у дрона.
pub(crate) const SLOT_BASE: [f64; 8] = [100.0, 100.0, 200.0, 100.0, 200.0, 75.0, 10.0, 30.0];
pub(crate) const SKILL_BASE: [f64; 6] = [100.0, 100.0, 80.0, 80.0, 60.0, 60.0];
/// Веса навыков 22…27.
pub(crate) const SKILL_PIRATE: [f64; 6] = [90.0, 90.0, 90.0, 90.0, 30.0, 5.0];
pub(crate) const SKILL_TRADER: [f64; 6] = [80.0, 80.0, 100.0, 100.0, 60.0, 5.0];
pub(crate) const SKILL_RANGER: [[f64; 6]; 3] = [
    [70.0, 70.0, 100.0, 100.0, 50.0, 50.0],
    [100.0, 80.0, 80.0, 80.0, 70.0, 50.0],
    [80.0, 100.0, 100.0, 80.0, 50.0, 80.0],
];
pub(crate) const SKILL_WARRIOR: [f64; 6] = [100.0, 100.0, 80.0, 10.0, 10.0, 10.0];
/// Веса навыков станции.
pub(crate) const SKILL_STATION: [f64; 6] = [100.0, 100.0, 80.0, 0.0, 0.0, 0.0];
pub(crate) const STATION_NOISE: i32 = 0;
/// Множитель дальности выдуманного орудия по уровню 1…8.
/// Доля остаточной цены по навыку торговли 0…6, %.
pub(crate) const RESIDUAL_PERCENT: [f64; 7] = [30.0, 38.0, 47.0, 55.0, 63.0, 72.0, 80.0];

/// Поправки здоровья к навыкам: номер записи 1…24 и сдвиг меткости, манёвра, техники,
/// торговли, обаяния, лидерства.
pub(crate) const HEALTH_SKILLS: [(usize, [i32; 6]); 21] = [
    (1, [-3, -3, -3, -3, 0, 0]),
    (3, [1, 1, 0, 0, -1, 2]),
    (5, [-2, 0, 0, 0, 3, 0]),
    (6, [-3, -3, -2, 0, 0, 0]),
    (7, [-2, -5, 0, -10, 0, 0]),
    (8, [-2, -2, -2, 0, -1, -1]),
    (9, [0, 0, 0, 3, 0, 3]),
    (10, [0, 0, -10, 0, 0, 0]),
    (11, [-1, 0, -2, 2, 0, 0]),
    (12, [1, 1, 0, 0, 0, 0]),
    (13, [4, 3, 0, 0, 0, 0]),
    (14, [0, 0, 0, 0, -1, -1]),
    (15, [1, 1, 1, 1, 0, 0]),
    (16, [0, 0, 5, 0, 0, 0]),
    (17, [4, 2, 0, 0, 0, 0]),
    (19, [0, 0, 0, 0, 10, 0]),
    (20, [0, 0, 0, 0, 1, 4]),
    (21, [0, 0, 0, 0, -3, 0]),
    (22, [0, 0, 0, 8, 0, 0]),
    (23, [-1, -1, 0, 0, 0, 0]),
    (24, [0, 0, 0, 0, 2, 0]),
];

/// Вид выстрела орудия; число — выстрелов за залп.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shot {
    Normal,
    Rocket(u8),
    Chain(u8),
    Splash,
    /// «Взрыв при гибели» (вид 3, орудие 61).
    Exploder,
    /// «Зона».
    Area,
    Torpedo,
    /// «Снаряд-ракета» (вид 6 `Missile`) — только у своих орудий модов; число — выстрелов.
    Missile(u8),
}

impl Shot {
    /// По имени `ShotType` (`custom_weapons::SHOT_NAMES`) и числу выстрелов; иное имя — обычный.
    pub(crate) fn named(name: &str, n: u8) -> Self {
        match name {
            "Splash" => Shot::Splash,
            "Exploder" => Shot::Exploder,
            "AreaDamage" => Shot::Area,
            "Torpedo" => Shot::Torpedo,
            "Missile" => Shot::Missile(n),
            "Rocket" => Shot::Rocket(n),
            "Chain" => Shot::Chain(n),
            _ => Shot::Normal,
        }
    }

    /// Имя `ShotType` и число выстрелов.
    pub(crate) fn name(self) -> (&'static str, u8) {
        match self {
            Shot::Normal => ("Normal", 1),
            Shot::Rocket(n) => ("Rocket", n),
            Shot::Missile(n) => ("Missile", n),
            Shot::Chain(n) => ("Chain", n),
            Shot::Splash => ("Splash", 1),
            Shot::Exploder => ("Exploder", 1),
            Shot::Area => ("AreaDamage", 1),
            Shot::Torpedo => ("Torpedo", 1),
        }
    }

    fn shots(self) -> f64 {
        match self {
            Shot::Rocket(n) | Shot::Missile(n) | Shot::Chain(n) => f64::from(n),
            _ => 1.0,
        }
    }

    /// Ракеты и торпеды: дальность не больше радара, подвид улучшения всегда 1.
    pub(crate) fn missile(self) -> bool {
        matches!(self, Shot::Rocket(_) | Shot::Missile(_) | Shot::Torpedo)
    }

    /// Боезапас — виды выстрела 5…7: торпеды, снаряды-ракеты и ракеты.
    pub(crate) fn ammo(self) -> bool {
        matches!(self, Shot::Rocket(_) | Shot::Missile(_) | Shot::Torpedo)
    }
}

pub(crate) const DECELERATE: u8 = 1;
pub(crate) const DRAIN: u8 = 2;
pub(crate) const DESTRUCT: u8 = 4;
pub(crate) const ACID: u8 = 8;
pub(crate) const NO_DELTA: u8 = 16;
pub(crate) const SHOCK: u8 = 32;
pub(crate) const MAGNETIC: u8 = 64;
pub(crate) const UNDEFENDABLE: u8 = 128;

fn is_weapon(kind: u8) -> bool {
    (WEAPON_FIRST..=WEAPON_LAST).contains(&kind)
}

/// Орудие с метками попадания `marks` для бонусов и оценки: вид выстрела, класс урона, метки.
pub(crate) fn gun_info(shot: Shot, marks: u32) -> (Shot, u8, u8) {
    use crate::combat_events::mark;
    let class = match marks {
        m if m & mark::MISSILE != 0 => 11,
        m if m & mark::SPLINTER != 0 => 10,
        _ => 9,
    };
    let tags = [
        (mark::DECELERATE, DECELERATE),
        (mark::DESTRUCT, DESTRUCT),
        (mark::DRAIN, DRAIN),
        (mark::SHOCK, SHOCK),
        (mark::ACID, ACID),
        (mark::MAGNETIC, MAGNETIC),
        (mark::UNDEFENDABLE, UNDEFENDABLE),
        (mark::NO_DELTA, NO_DELTA),
    ]
    .iter()
    .filter(|(bit, _)| marks & bit != 0)
    .fold(0, |m, (_, tag)| m | tag);
    (shot, class, tags)
}

/// Орудие предмета: обычное — по виду ([`crate::stock_guns::StockGuns`]), своё орудие модов — по полям описания.
pub(crate) fn weapon_of(w: &World, it: &GearItem) -> Option<(Shot, u8, u8)> {
    w.custom_of(it)
        .map_or_else(|| w.rules.shop.guns.info(it.kind), |c| Some(c.info()))
}

/// Наибольший урон орудия `it` корабля `s` с бонусом класса урона.
fn top_damage_of(w: &World, s: &Ship, it: &GearItem, shot: Shot, class: u8) -> f64 {
    let key = ["bonWEnergy", "bonWSplinter", "bonWMissile"][usize::from(class - 9)];
    let of = |m: &ModRef| {
        w.template(m)
            .and_then(|t| t.bon.get(key))
            .copied()
            .unwrap_or(0)
    };
    let mut sum = w.ship_bonus(s, key);
    let mut top = it.dmg_max.max(it.dmg_min);
    // Особый пересчёт ракет: бонус своего модуля вычитается из урона, бонус
    // класса делится на выстрелы. Правило «старые бонусы ракет» — без пересчёта.
    // Улучшение орудия пересчитывает так же — [`improve_as`].
    if matches!(shot, Shot::Rocket(_) | Shot::Missile(_)) && !w.rule_on(38) {
        let own = it.mm.as_ref().map_or(0, of);
        top -= own;
        sum = (f64::from(sum + own) / shot.shots()).ceil() as i32;
    }
    sum += it.extra.iter().map(|(m, n)| of(m) * n).sum::<i32>();
    f64::from(it.dmg_min.max(top + sum))
}

/// Наибольший урон надетого орудия корабля с бонусом класса урона от модулей и артефактов корабля — слагаемое
/// «Шанса».
pub(crate) fn worn_top_damage(w: &World, s: &Ship, it: &GearItem) -> f64 {
    match weapon_of(w, it) {
        Some((shot, class, _)) => top_damage_of(w, s, it, shot, class),
        None => f64::from(it.dmg_max.max(it.dmg_min)),
    }
}

fn rd(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// `RdТ(x) = ⌊Round(x)/10⌋·10`.
fn rd10(x: f64) -> i64 {
    rd(x).div_euclid(10) * 10
}

/// `Si(a, b, s) = a + s mod (b − a + 1)`.
fn si(a: i32, b: i32, s: u32) -> i32 {
    a + (s % (b - a + 1).max(1) as u32) as i32
}

/// `Sf(s, a, b) = Si(⌊1000a+1⌋, ⌊1000b+1⌋, s)/1000`.
fn sf(s: u32, a: f64, b: f64) -> f64 {
    let lo = (1000.0 * a + 1.0).floor() as i32;
    let hi = (1000.0 * b + 1.0).floor() as i32;
    f64::from(si(lo, hi, s)) / 1000.0
}

/// `Su(s) = Si(1, 1000, s)/1000`.
fn su(s: u32) -> f64 {
    f64::from(si(1, 1000, s)) / 1000.0
}

/// Уровень `n` (1…8) таблицы `Lang.dat` `key`; нет таблицы — 0.
fn level_value(v: &View, key: &str, n: i32) -> f64 {
    v.w.rules
        .shop
        .item_levels
        .get(key)
        .and_then(|x| x.get(usize::try_from(n - 1).ok()?))
        .copied()
        .unwrap_or(0.0)
}

/// Броня при оценке урона. В исходной таблице совпадает с уровнем,
/// у модов берётся из той же строки, что при создании корпуса.
fn galaxy_alloy(v: &View, level: i32) -> f64 {
    v.w.rules
        .shop
        .item_levels
        .get("Hull.mAlloy")
        .and_then(|row| row.get(usize::try_from(level - 1).ok()?))
        .copied()
        .map(single)
        .unwrap_or(f64::from(level))
}

/// Одно число таблицы `Lang.dat` `key` (параметр орудия).
fn one(v: &View, key: &str) -> f64 {
    level_value(v, key, 1)
}

/// Эффективный навык `i`: навык пилота, поправки активных
/// записей здоровья, бонус навыка от модулей и корабля, 0…6.
pub fn skill(v: &View, s: &Ship, i: usize) -> i32 {
    skill_of(v.w, s, i)
}

/// Навык торговли, с которым продаётся предмет `it` корабля `s`: к продаже он уже снят и своего бонуса не даёт; корпус — надет всегда.
fn sale_skill(v: &View, s: &Ship, it: &GearItem) -> i32 {
    let own = if it.kind == HULL {
        0
    } else {
        v.w.gear_share(s, it, SKILL_BONUS[3])
    };
    skill_without(v.w, s, 3, own)
}

/// Виды бонусов навыков по порядку.
const SKILL_BONUS: [&str; 6] = [
    "bonSkill1",
    "bonSkill2",
    "bonSkill3",
    "bonSkill4",
    "bonSkill5",
    "bonSkill6",
];

/// То же по миру.
pub(crate) fn skill_of(w: &World, s: &Ship, i: usize) -> i32 {
    skill_without(w, s, i, 0)
}

/// [`skill_of`] без бонуса `less` снятого предмета.
fn skill_without(w: &World, s: &Ship, i: usize, less: i32) -> i32 {
    let mut x = i32::from(s.ai.skills[i]) - less;
    for &(n, d) in &w.rules.balance.ship_trade.health_skills {
        if s.gear.full_effect(n) {
            x += d[i];
        }
    }
    x += w.ship_bonus(s, SKILL_BONUS[i]);
    // Программа «Шоккер-5300» на доминаторе — навыки точности, манёвренности и техники −4.
    if i < 3 && crate::dom_program::program_on(s) == Some(9) {
        x -= 4;
    }
    x.clamp(0, 6)
}

/// Подвид улучшения двигателя, захвата, орудия: `Su(T·(k+1)·Id) < 0,5` — 1, иначе 2 (`k` — 0 малое, 1 среднее).
fn upgrade_kind(v: &View, day: u32, grade: u32, id: u32) -> u8 {
    if su(day.wrapping_mul(grade + 1).wrapping_mul(id)) < v.w.rules.balance.purchase.first_upgrade {
        1
    } else {
        2
    }
}

pub fn offer_item(v: &View, o: &Offer) -> Option<GearItem> {
    let shop_rates = &v.w.rules.balance.purchase;
    if o.kind == OFFER_HULL {
        // У станции значения те же; состояние и улучшение — по виду станции, у бизнес-центра
        // цена ×1,2 до улучшения; модуль переносится до наценки и улучшения.
        let mut it =
            crate::birth::hull_item(v, o.hull_type, o.level, o.size, o.owner, o.series, o.id);
        // hull_item уже прочитал Hull.mAlloy. Только при отсутствии строки
        // в неполных таблицах остаётся прежняя оценка по уровню.
        if v.w
            .rules
            .shop
            .item_levels
            .get("Hull.mAlloy")
            .and_then(|row| row.get(usize::from(it.tech) - 1))
            .is_none()
        {
            it.armor = i32::from(it.tech);
        }
        it.condition = f64::from(o.condition);
        it.pirate_built = o.pirate_built;
        if let Some(r) = o.hull_special {
            if let Some(m) = v.w.rules.shop.module_by(&r) {
                it.size = module_weight(it.size, m.size);
                it.price = special_price(it.price.into(), m.cost, shop_rates.cost_floor) as i32;
            }
            it.special = Some(r);
            it.hull_kind = 9;
            it.hp = it.size;
        }
        if o.station == 10 {
            it.price = rd(f64::from(it.price) * shop_rates.bank_factor).min(100_000_000) as i32;
        }
        if let Some(g) = o.grade_with(&v.w.rules.balance.economy) {
            improve(v, &mut it, 0, g);
        }
        if let Some(pos) = o.mm
            && let Some(m) = v.w.rules.shop.modules.get(pos)
        {
            install(v, &mut it, pos, m);
        }
        return Some(it);
    }
    // Сам предмет — общая функция А; дальше — особый модуль, наценка станции, улучшение, микромодуль.
    let mut it =
        v.w.new_gear(o.kind, o.weapon, o.level, o.size, o.owner, o.id);
    it.installed = true;
    it.condition = f64::from(o.condition);
    let tables = &v.w.rules.shop;
    let mut price = i64::from(it.price);
    // Номер кандидата — место модуля в списке.
    if let Some((_, Some(pick))) = o.special
        && let Some(m) = usize::try_from(pick)
            .ok()
            .and_then(|i| tables.modules.get(i))
    {
        // `Round` — половина к чётному: гарнизон 257 `regress_menu_A` 316 — 55 · 110 % = 60,5 → 60,
        // клановый пират 1347 `r007tape_A` 343 — 15 · 110 % = 16,5 → 16.
        it.size = module_weight(o.size.max(1), m.size);
        price = special_price(price, m.cost, shop_rates.cost_floor);
        let link = ModRef {
            index: pick + 1,
            hash: m.hash,
        };
        it.special = Some(link);
        let gun = weapon_of(v.w, &it);
        special_gun_edit(&mut it, gun, v.w.template(&link), 1);
    }
    if o.station == 10 {
        price = rd(price as f64 * shop_rates.bank_factor).min(100_000_000);
    }
    it.price = price as i32;
    if let Some(g) = o.grade_with(&v.w.rules.balance.economy) {
        improve(v, &mut it, o.weapon, g);
    } else if o.kind == OFFER_WEAPON && o.upgrade == shop::UPGRADE_FLAGSHIP {
        improve_flagship_weapon(v, &mut it, o.weapon);
    }
    if let Some(pos) = o.mm
        && let Some(m) = tables.modules.get(pos)
    {
        install(v, &mut it, pos, m);
    }
    Some(it)
}

/// Что особый модуль с шаблоном `t` меняет в самом орудии `gun` ([`weapon_of`]) — у предложения магазина и у скрипта: наибольший урон `±` бонус класса урона, дальность `± bonWRadius`, у ракет
/// и торпед ёмкость боезапаса `± bonAmmo`; `sign` — 1 при установке, −1 при снятии. Не орудие — без изменений.
pub(crate) fn special_gun_edit(
    it: &mut GearItem,
    gun: Option<(Shot, u8, u8)>,
    t: Option<&MicroTpl>,
    sign: i64,
) {
    let (Some((shot, class, _)), Some(t)) = (gun, t) else {
        return;
    };
    let b = |key: &str| sign * i64::from(t.bon.get(key).copied().unwrap_or(0));
    let key = ["bonWEnergy", "bonWSplinter", "bonWMissile"][usize::from(class.clamp(9, 11) - 9)];
    it.dmg_max = (i64::from(it.dmg_max) + b(key)).max(i64::from(it.dmg_min)) as i32;
    it.range = (i64::from(it.range) + b("bonWRadius")).clamp(0, 65535) as u16;
    if shot.ammo()
        && let Some((left, top)) = it.ammo
    {
        let top = (i64::from(top) + b("bonAmmo")).clamp(0, i64::from(u32::MAX)) as u32;
        it.ammo = Some((left.min(top), top));
    }
}

pub(crate) fn install(v: &View, it: &mut GearItem, pos: usize, m: &crate::shopdata::MicroModule) {
    it.size = module_weight(it.size, m.size);
    it.price = module_price(it.price.into(), m.cost) as i32;
    if it.kind == HULL {
        it.hp = it.hp.min(it.size);
    }
    let link = ModRef {
        index: pos as i32 + 1,
        hash: m.hash,
    };
    it.mm = Some(link);
    // Шаблона в таблице бонусов нет — модуль меняет только вес и цену.
    let Some(t) = v.w.template(&link) else {
        return;
    };
    let b = |key: &str| i64::from(t.bon.get(key).copied().unwrap_or(0));
    let add16 = |x: u16, d: i64| (i64::from(x) + d).clamp(0, 65535) as u16;
    let add8 = |x: u8, d: i64| (i64::from(x) + d).clamp(0, 255) as u8;
    match it.kind {
        HULL => it.armor = (it.armor + b("bonHull") as i32).max(0),
        // Бонус бака поднимает только ёмкость, топливо прежнее (сейвы: баки с модулем или улучшением в магазинах планет —
        // 20 из 20 неполные; бак 144737 пирата 1245 `r007tape_A` 351: ёмкость 32 → 35, топливо 32).
        TANK => it.cap = add8(it.cap, b("bonFuel")),
        ENGINE => {
            it.speed += b("bonSpeed") as i32;
            // Прыжок и сканер — байт со знаком: бонус мода уводит их и в минус.
            it.jump = (i64::from(it.jump_range()) + b("bonJump")) as u8;
        }
        RADAR => it.radar = add16(it.radar, b("bonRadar")),
        SCANNER => it.scanner = (i64::from(it.scan_level()) + b("bonScan")) as u8,
        DROID => it.droid = add8(it.droid, b("bonDroid")),
        HOOK => {
            it.hook_power = add16(it.hook_power, b("bonHook"));
            it.hook_range = add16(it.hook_range, b("bonHookRadius"));
            it.hook_min = (it.hook_min + b("bonHookMinSpeed") as f64).max(0.0);
            it.hook_max = (it.hook_max + b("bonHookMaxSpeed") as f64).max(0.0);
        }
        DEFENSE => it.defense = it.defense.map(|k| k - b("bonDef") as f64 / 100.0),
        _ => {
            if let Some((_, class, _)) = weapon_of(v.w, it) {
                let key = ["bonWEnergy", "bonWSplinter", "bonWMissile"][usize::from(class - 9)];
                it.dmg_max = (i64::from(it.dmg_max) + b(key)).max(i64::from(it.dmg_min)) as i32;
                it.range = add16(it.range, b("bonWRadius"));
                if let Some((left, top)) = &mut it.ammo {
                    *top = (i64::from(*top) + b("bonAmmo")).clamp(0, i64::from(u32::MAX)) as u32;
                    *left = (*left).min(*top);
                }
            }
        }
    }
}

/// Улучшение предложения: малое (`grade` 0), среднее (1) или крупное — по номеру предмета, подвид — по дню. См. [`improve_as`].
pub(crate) fn improve(v: &View, it: &mut GearItem, weapon: u8, grade: u32) {
    if !v.w.rules.shop.blocks_improvement(it) {
        improve_as(v, it, weapon, grade, None);
    }
}

/// «Любое» улучшение: вид `Si(0, 2, N · Id)` — малое, среднее или крупное,
/// произведение беззнаковое с переполнением, тяг ГПСЧ нет.
pub(crate) fn improve_any(v: &View, it: &mut GearItem, weapon: u8) {
    let grade = si(0, 2, v.day().wrapping_mul(it.id)).clamp(0, 2) as u32;
    improve(v, it, weapon, grade);
}

/// Орудие флагмана, «подвид 3»: тяг ГПСЧ нет; дальность
/// `+= RdТ(дальн · Sf(Id·976247, 0,12…0,18) + (√(баз_дальн² + 90000) − баз_дальн))`, урон прежний; цена — по виду
/// улучшения `Si(0, 2, T · Id)`, как у прочих.
pub(crate) fn improve_flagship_weapon(v: &View, it: &mut GearItem, weapon: u8) {
    if v.w.rules.shop.blocks_improvement(it) || !is_weapon(it.kind) {
        return;
    }
    let grade = si(0, 2, v.day().wrapping_mul(it.id)).clamp(0, 2) as usize;
    improve_range(v, it, weapon);
    improve_price(&v.w.rules.balance.improvement, it, grade);
}

/// Дальность орудия «подвида 3»; урон прежний, цена — отдельно.
fn improve_range(v: &View, it: &mut GearItem, weapon: u8) {
    let bonus = &v.w.rules.balance.improvement;
    let id = it.id;
    let base_r = match v.w.custom_of(it) {
        Some(c) => f64::from(c.avg_range),
        None => one(v, &format!("Weapon.{weapon}.AverageRadius")),
    };
    let (a, b) = bonus.flagship_range;
    let r = f64::from(it.range);
    let dr = rd10(
        r * sf(id.wrapping_mul(976247), a, b)
            + ((base_r * base_r + bonus.flagship_range_square).sqrt() - base_r),
    );
    it.range = (i64::from(it.range) + dr).clamp(0, 65535) as u16;
}

/// Цена улучшенного предмета: `+= rd10(цена · k) div 2` по виду улучшения `grade`.
fn improve_price(bonus: &crate::balance::Improvement, it: &mut GearItem, grade: usize) {
    let p = i64::from(it.price);
    it.price = (p + rd10(p as f64 * bonus.cost[grade]) / bonus.price_divisor) as i32;
}

/// Улучшение предмета: малое (`grade` 0), среднее (1) или крупное (2); величины тянутся с зёрнами
/// `Id · K`. Подвид двигателя, захвата и орудия (1, 2) задан `sub` или
/// тянется по дню `Su(T · (вид + 1) · Id)`; у ракетных орудий без заданного — 1. Корпус — броня `Si(1,2 / 2,3 /
/// 3,4)`, у транклюкатора (тип 7) ещё вес и прочность `Round(Si(3,7 / 8,12 / 13,17) · max(вес, 500) · 0,01)`. Цена
/// `+= rd10(цена · k) div 2`, `k` = 0,3 / 0,6 / 1,2. У ракет (вид выстрела 7) с микромодулем урон первого члена — без
/// прибавки модуля: `⌈макс − (1 − 1/выстрелов) · прибавка⌉`; с правилом «старые бонусы ракет» (байт 38) — от
/// полного `макс`. Подвид 3 у орудия — только дальность, как у «орудия флагмана»; прочие
/// числа у двигателя, захвата и орудия — растёт одна цена. Запрет особого модуля
/// (`BlockImp`) проверяет вызывающий: функция скрипта его не смотрит.
pub(crate) fn improve_as(v: &View, it: &mut GearItem, weapon: u8, grade: u32, sub: Option<u8>) {
    let id = it.id;
    let m = |k: u32| id.wrapping_mul(k);
    let g = grade.min(2) as usize;
    let day = v.day();
    let bonus = &v.w.rules.balance.improvement;
    let pick = || sub.unwrap_or_else(|| upgrade_kind(v, day, grade, id));
    let price_only = sub.is_some_and(|x| !(1..=2).contains(&x));
    match it.kind {
        k if price_only && (matches!(k, ENGINE | HOOK) || is_weapon(k)) => {
            if sub == Some(3) && is_weapon(k) {
                improve_range(v, it, weapon);
            }
        }
        HULL => {
            let (a, b) = bonus.armor[g];
            it.armor += si(a, b, m(254571));
            if it.hull_kind == 7 {
                let (a, b) = bonus.drone[g];
                let add = rd(f64::from(si(a, b, m(214571)))
                    * f64::from(it.size.max(bonus.drone_base))
                    * 0.01);
                it.size += add as i32;
                it.hp += add as i32;
            }
        }
        TANK => {
            let (a, b, add) = bonus.tank[g];
            let cap = i64::from(it.cap);
            let cap = cap + rd(cap as f64 * sf(m(254571), a, b)) + add;
            it.cap = cap.clamp(0, 255) as u8;
        }
        ENGINE => {
            let sp = f64::from(it.speed);
            let (pa, pb, sa, sb, ja, jb) = bonus.engine[usize::from(pick() != 1)][g];
            let add = rd10(sp * sf(m(374571), pa, pb) + f64::from(si(sa, sb, m(254571))));
            it.speed += add as i32;
            let jump = it.jump_range() + si(ja, jb, m(354571));
            it.jump = jump as u8;
        }
        RADAR => {
            let (a, b) = bonus.radar[g];
            let r = f64::from(it.radar);
            let add = rd10(
                r * sf(m(354571), bonus.radar_rate.0, bonus.radar_rate.1)
                    + f64::from(si(a, b, m(254571))),
            );
            it.radar = (i64::from(it.radar) + add).clamp(0, 65535) as u16;
        }
        SCANNER => {
            let (a, b) = bonus.scanner[g];
            let p = i64::from(it.scan_level());
            let p = p
                + rd(p as f64 * sf(m(254571), bonus.scanner_rate.0, bonus.scanner_rate.1))
                + i64::from(si(a, b, m(354571)));
            it.scanner = p as u8;
        }
        DROID => {
            let (a, b) = bonus.droid[g];
            let p = i64::from(it.droid);
            let p = p
                + rd(p as f64 * sf(m(254571), bonus.droid_rate.0, bonus.droid_rate.1))
                + i64::from(si(a, b, m(354571)));
            it.droid = p.clamp(0, 255) as u8;
        }
        HOOK => {
            let p = f64::from(it.hook_power);
            let (pa, pb, aa, ab, ra, rb) = bonus.hook[usize::from(pick() != 1)][g];
            let power = i64::from(it.hook_power)
                + rd(p * sf(m(374571), pa, pb))
                + i64::from(si(aa, ab, m(254571)));
            it.hook_power = power.clamp(0, 65535) as u16;
            let range = i32::from(it.hook_range) + si(ra, rb, m(354571));
            it.hook_range = range.clamp(0, 65535) as u16;
        }
        DEFENSE => {
            let (a, b) = bonus.defense[g];
            let d = sf(m([254573, 254572, 254571][g]), a, b);
            it.defense = it.defense.map(|k| k - d);
        }
        k if is_weapon(k) => {
            // Своё орудие — по описанию предмета, номер `weapon` у него не нужен.
            let (shot, base, base_r) = match v.w.custom_of(it) {
                Some(c) => (
                    weapon_of(v.w, it).map_or(Shot::Normal, |x| x.0),
                    f64::from(c.dmg_max),
                    f64::from(c.avg_range),
                ),
                None => (
                    (v.w.rules.shop.guns.shot(49 + weapon.clamp(1, 18))).unwrap_or(Shot::Normal),
                    one(v, &format!("Weapon.{weapon}.MaxDamage")),
                    one(v, &format!("Weapon.{weapon}.AverageRadius")),
                ),
            };
            let sub = sub.unwrap_or_else(|| {
                if shot.missile() {
                    1
                } else {
                    upgrade_kind(v, day, grade, id)
                }
            });
            // Максимальный урон: два множителя и прибавка; дальность: два множителя.
            let ((xa, xb), (ya, yb), add, (ra, rb), (qa, qb)) =
                bonus.weapon[usize::from(sub != 1)][g];
            let mx = match shot {
                Shot::Rocket(n) if !v.w.rule_on(38) => {
                    let add = it
                        .mm
                        .as_ref()
                        .and_then(|m| v.w.template(m))
                        .map_or(0, |t| t.bon.get("bonWMissile").copied().unwrap_or(0));
                    (f64::from(it.dmg_max) - (1.0 - 1.0 / f64::from(n)) * f64::from(add)).ceil()
                }
                _ => f64::from(it.dmg_max),
            };
            it.dmg_max +=
                (rd(mx * sf(m(276247), xa, xb) + base * sf(m(976247), ya, yb)) + add) as i32;
            let r = f64::from(it.range);
            let dr = rd10(r * sf(m(354571), ra, rb) + base_r * sf(m(976247), qa, qb));
            it.range = (i64::from(it.range) + dr).clamp(0, 65535) as u16;
        }
        _ => {}
    }
    improve_price(bonus, it, g);
}

/// Цены NPC: операции x87 с 24 значащими битами, затем Round к чётному.
/// Целые и константы загружаются до сужения результата операции.
fn currency_round(x: f64) -> i64 {
    single(x).round_ties_even() as i64
}

fn repair_tens(wear: f64, fixed: i64) -> i64 {
    currency_round(single(wear + fixed as f64) + 10.0).div_euclid(10) * 10
}

/// Цена ремонта предмета видов 43…68: 0 при состоянии 100 %, иначе
/// `RdТ((100 − Round(состояние)) · (цена div 7)/100 + цена div 20 + 10)`, у сломанного `Round(× 1,3)`.
pub fn repair_price(it: &GearItem) -> i64 {
    repair_price_with(&Default::default(), it)
}
pub fn repair_price_with(cfg: &crate::balance::Factors, it: &GearItem) -> i64 {
    let price = i64::from(it.price);
    // Стопка (69, 75): состояние 0 % и «сломан» ничего не значат — цена ремонта 0.
    if it.condition >= 100.0 || crate::countables::is_stack(it.kind) {
        return 0;
    }
    let r = repair_tens(
        single(
            (100 - it.condition.round_ties_even() as i64) as f64
                * single((price / cfg.workshop.wear_div) as f64 / 100.0),
        ),
        price / cfg.workshop.fixed_div,
    );
    if it.broken {
        currency_round(r as f64 * cfg.workshop.broken)
    } else {
        r
    }
}

/// Цена починки артефакта: 0 при состоянии 100 % и целом, иначе
/// `RdТ((100 − Round(состояние)) · (цена div 5)/100 + цена div 10 + 10)`, у сломанного ×1,3 (Round), затем ×2.
pub fn artifact_repair_price(it: &GearItem) -> i64 {
    artifact_repair_price_with(&Default::default(), it)
}
pub fn artifact_repair_price_with(cfg: &crate::balance::Factors, it: &GearItem) -> i64 {
    let price = i64::from(it.price);
    if it.condition >= 100.0 && !it.broken {
        return 0;
    }
    let r = repair_tens(
        single(
            (100 - it.condition.round_ties_even() as i64) as f64
                * single((price / cfg.workshop.artifact_wear) as f64 / 100.0),
        ),
        price / cfg.workshop.artifact_fixed,
    );
    let r = if it.broken {
        currency_round(r as f64 * cfg.workshop.broken)
    } else {
        r
    };
    r * cfg.workshop.artifact_mult
}

/// Цена ремонта корпуса: 0 при прочности, равной весу, иначе
/// `RdТ((цена div 40)/100 · (100/вес · (вес − прочность)) + 10)`.
pub fn hull_repair_price(hull: &GearItem) -> i64 {
    hull_repair_price_with(&Default::default(), hull)
}
pub fn hull_repair_price_with(cfg: &crate::balance::Factors, hull: &GearItem) -> i64 {
    let w = f64::from(hull.size.max(1));
    if hull.hp >= hull.size {
        return 0;
    }
    let price = (i64::from(hull.price) / cfg.workshop.hull_div) as f64 / 100.0;
    let missing = single(single(100.0 / w) * (w - f64::from(hull.hp)));
    repair_tens(single(single(price) * missing), 0)
}

/// Ремонт, который вычитается из цены предмета при продаже, покупке игроком и в поиске, — по виду: корпус — по прочности (состояние ничего не значит), артефакты с износом — своя формула,
/// снаряжение, орудия и зонд — [`repair_price_with`], у прочих его нет.
pub fn repair_of(cfg: &crate::balance::Factors, it: &GearItem) -> i64 {
    match it.kind {
        HULL => hull_repair_price_with(cfg, it),
        43..=68 | 73 => repair_price_with(cfg, it),
        8 | 10..=22 | 26..=34 | 39..=41 => artifact_repair_price_with(cfg, it),
        _ => 0,
    }
}

/// Остаточная цена предмета при навыке торговли `trade`.
pub fn residual(it: &GearItem, trade: i32) -> i64 {
    residual_with(&Default::default(), it, trade)
}
pub(crate) fn residual_with(cfg: &crate::balance::Factors, it: &GearItem, trade: i32) -> i64 {
    let price = i64::from(it.price);
    let repair = repair_of(cfg, it);
    let base = single((price - repair) as f64 * 0.01);
    currency_round(base * cfg.residual[trade.clamp(0, 6) as usize]).max(1)
}

pub(crate) fn desired_free_with(cfg: &crate::balance::Factors, sub: u8, hull: i32) -> i64 {
    let w = f64::from(hull);
    match sub {
        1 => (cfg.workshop.cargo * w).floor() as i64 + cfg.workshop.first_extra,
        2 => (cfg.workshop.cargo * w).floor() as i64 + cfg.workshop.second_extra,
        _ => (cfg.workshop.other_cargo * w).floor() as i64,
    }
}

/// Сканерные метки урона орудия: их дают особые модули.
const SCAN_TAGS: [&str; 7] = [
    "ScanBonus",
    "BonusToDamaged",
    "MoreDrop",
    "DropCargo",
    "ReduceEngine",
    "BlockWeapon",
    "BlockDroid",
];

/// Чья оценка: торговец с подвидом (0 транспорт, 1 лайнер, 2 дипломат) или пират с типом 0…3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Trader(u8),
    Pirate(u8),
    /// Рейнджер с предпочитаемой карьерой 0 торговец, 1 пират, 2 воин.
    Ranger(u8),
    /// Военный; `true` — флагман.
    Warrior(bool),
    /// Дрон-транклюкатор: свои веса параметров, «база» мест и навыков, без шума
    /// и без множителя расы.
    Drone,
    /// Доминатор — базовая версия оценки: как у дрона, но со своими топливом, прыжком, радаром
    /// и сканером, `Ж_д = 0,2`, `Мк = 1`.
    Dominator,
    /// Станция, покупающая из своего магазина: свои веса,
    /// оценка без цены; `true` — база клана (вид 12: ещё захват).
    Station(bool),
}

impl Who {
    fn is_station(self) -> bool {
        matches!(self, Who::Station(_))
    }
}

/// Орудие площадное или ракетное — виды выстрела 4…7 станции.
fn area_or_missile(shot: Shot) -> bool {
    shot.ammo() || shot == Shot::Area
}

/// Оценка урона орудия у станции: «разрушение» и «магнит» без множителя, шок
/// `×(1,05 + 0,05·n)`, кислота `×1,05`; сканерные метки — множитель `ст` и добавки блокировок `5·СФ` (`blocks` — их
/// число у орудия), кислотные надетые прибавляют любому орудию; без поправки на скорость у площадных; без шума; орудие
/// вида 4…7 при одних таких надетых — `×0,5`. `range` — дальность самого предмета.
#[allow(clippy::too_many_arguments)]
fn station_damage(
    w: &World,
    impact: &crate::balance::ImpactValue,
    others: &[&GearItem],
    shot: Shot,
    tags: u8,
    dmg: f64,
    (extra, range): (f64, f64),
    (st, blocks): (f64, f64),
    additions: bool,
    shots_sum: f64,
    tag_count: impl Fn(u8) -> f64,
) -> f64 {
    let mut ou = dmg;
    if tags & DRAIN != 0 {
        ou *= impact.station_drain;
    }
    if tags & SHOCK != 0 {
        ou *= impact.station_shock + impact.station_shock_extra * tag_count(SHOCK);
    }
    if tags & ACID != 0 {
        ou *= impact.station_acid;
    }
    if additions {
        ou += impact.station_extra * blocks + tag_count(ACID) * shot.shots();
        if tags & ACID != 0 {
            ou += impact.station_acid_extra * (1.0 + shots_sum);
        }
    }
    let torpedo = extra * impact.station_torpedo / 100.0;
    ou *= match shot {
        // Вид 3 — своей прибавки нет (как у прочих).
        Shot::Normal | Shot::Exploder => 1.0 + st,
        Shot::Rocket(n) => impact.station_rocket * f64::from(n) * (1.0 + st),
        Shot::Missile(n) => (impact.station_rocket + torpedo + st) * f64::from(n),
        Shot::Splash => 1.0 + extra * impact.station_splash / 100.0 + st,
        Shot::Torpedo => 1.0 + torpedo + st,
        Shot::Chain(n) => {
            (impact.station_chain + f64::from(n - 1) * impact.station_chain_extra) * (1.0 + st)
        }
        Shot::Area => 1.0 + range * impact.station_area / 100.0 + st,
    };
    let plain = others
        .iter()
        .filter_map(|i| weapon_of(w, i))
        .any(|x| !area_or_missile(x.0));
    if area_or_missile(shot) && !plain {
        ou *= impact.station_alone;
    }
    ou
}

/// Покупка станции из своего магазина: предложения —
/// не корпуса магазина станции, без тяг и денег; оценка — эффективность `Э` со своими весами; бак или двигатель при
/// пустом месте — сразу; орудие — в свободный слот, иначе вместо худшего; прочее — вид в вид или в свободное место;
/// усиление `Э_нов (−10 %, если хуже) − Э_ст`, берётся наибольшее > 0, при равенстве — первое; одна покупка. Меняет
/// снаряжение `s` (старое уничтожается); итог — номер взятого из магазина предмета.
pub fn station_buy(v: &View, s: &mut Ship) -> Option<u32> {
    let hull = v.hull(s)?.clone();
    let smooth = Smooth {
        eff: 0.0,
        wealth: 0,
        money_share: 0.0,
        free_share: 0.0,
        price_sense: 0.0,
    };
    let j = Judge::new(v, s, &smooth)?;
    let eq = &s.gear.equipment;
    let own = crate::shopdata::own_slot_bonuses(s);
    let offers: Vec<GearItem> = s
        .shop
        .iter()
        .filter(|i| compatible(v.w, &hull, own, true, i))
        .map(|i| {
            let mut it = i.clone();
            it.installed = true;
            it
        })
        .collect();
    let worn_weapons: Vec<usize> = (0..eq.len())
        .filter(|&n| eq[n].installed && is_weapon(eq[n].kind))
        .collect();
    let repl = (usize::from(v.w.slot_counts(s).weapons) <= worn_weapons.len())
        .then(|| {
            worn_weapons
                .iter()
                .copied()
                .fold(None, |b: Option<(usize, f64)>, n| {
                    let o = j.eff(&eq[n], eq, Some(n));
                    if b.is_none_or(|(_, x)| o < x) {
                        Some((n, o))
                    } else {
                        b
                    }
                })
        })
        .flatten();
    let used: i32 = eq
        .iter()
        .filter(|i| i.kind != HULL)
        .chain(s.gear.artifacts.iter())
        .map(|i| i.size)
        .sum();
    let free = i64::from(hull.size - used) - i64::from(s.gear.cargo);
    let mut best: Option<(usize, Option<usize>, f64)> = None;
    for (k, new) in offers.iter().enumerate() {
        let old = if is_weapon(new.kind) {
            repl.map(|r| r.0)
        } else {
            eq.iter().position(|i| i.installed && i.kind == new.kind)
        };
        let w_new = i64::from(new.size);
        if matches!(new.kind, TANK | ENGINE) && old.is_none() && free >= w_new {
            best = Some((k, None, f64::INFINITY));
            break;
        }
        let gain = match old {
            Some(o) => {
                if protected(v.w, &eq[o]) || free + i64::from(eq[o].size) - w_new < 0 {
                    continue;
                }
                let e_old = j.eff(&eq[o], eq, Some(o));
                let mut e_new = j.eff(new, eq, Some(o));
                if e_new < e_old {
                    e_new -= v.w.rules.balance.purchase.worse * e_new.abs();
                }
                e_new - e_old
            }
            None => {
                if free - w_new < 0 {
                    continue;
                }
                j.eff(new, eq, None)
            }
        };
        if gain > 0.0 && best.is_none_or(|b| gain > b.2) {
            best = Some((k, old, gain));
        }
    }
    let (k, old, _) = best?;
    let new = offers[k].clone();
    if let Some(o) = old {
        s.gear.equipment.remove(o);
    }
    let id = new.id;
    s.gear.equipment.push(new);
    s.shop.retain(|i| i.id != id);
    Some(id)
}

/// Оценка торговца или пирата для одного состояния корабля в вызове: множители `Мд`, `Мэ`, `Мв` до шума и всё, от
/// чего зависят эффективности предметов.
struct Judge<'a, 'w> {
    v: &'a View<'w>,
    s: &'a Ship,
    who: Who,
    /// Желаемое свободное место.
    want_free: i64,
    seed: u32,
    hull_frag: f64,
    hull_w: f64,
    acc: f64,
    range_bonus: i32,
    /// Дальность годного радара с бонусами и артефактами — предел дальности ракетных.
    radar_dist: f64,
    /// Своя скорость для оценки дальности орудий.
    own_speed: f64,
    md: f64,
    me: f64,
    mv: f64,
    /// Чувствительность к цене `Ч` рейнджера: меняется по ходу просмотра предложений.
    sense: std::cell::Cell<f64>,
}

impl<'a, 'w> Judge<'a, 'w> {
    fn new(v: &'a View<'w>, s: &'a Ship, smooth: &Smooth) -> Option<Judge<'a, 'w>> {
        let weights = &v.w.rules.balance.judgement;
        let hull = v.hull(s)?;
        let who = if s.is_station() {
            Who::Station(v.w.station_kind(s.id) == "CB")
        } else if s.look.label == crate::drone::LABEL_TRANCLUCATOR {
            Who::Drone
        } else if s.look.label == LABEL_PIRATE {
            Who::Pirate(s.look.pirate_kind.min(3))
        } else if s.look.label == LABEL_MILITARY {
            Who::Warrior(s.ai.sub_kind == 1)
        } else if s.look.label == LABEL_RANGER {
            Who::Ranger(s.ai.preference.min(2))
        } else if s.look.label == LABEL_DOMINATOR {
            Who::Dominator
        } else {
            Who::Trader(s.ai.sub_kind.min(2))
        };
        let hull_w = f64::from(hull.size);
        // Желаемая доля денег: у торговца — по подвиду, с множителем силы корабля и долей звёзд коалиции; у
        // пирата — 0,1.
        let want = match who {
            Who::Trader(sub) => {
                let mut want = [
                    weights.transport_cash,
                    weights.liner_cash,
                    weights.diplomat_cash,
                ][usize::from(sub)];
                let avg = v.avg_strength;
                if avg > 0.0 {
                    let r = power::strength(v, s) / avg;
                    if r < weights.poor {
                        want *= weights.poor_scale;
                    } else if r > weights.rich {
                        want *= weights.rich_scale;
                    }
                }
                let c = v.coalition_stars as f64;
                let p = v.pirate_stars as f64;
                ((c / (c + 1.0 + p) + weights.coalition_base) * want).clamp(0.01, 0.99)
            }
            Who::Pirate(_) | Who::Warrior(_) | Who::Drone | Who::Station(_) => weights.cash,
            Who::Dominator => weights.dominator_cash,
            // Рейнджер по карьере: торговец 0,1, пират 0,07, воин 0,05.
            Who::Ranger(pref) => [
                weights.ranger_cash_a,
                weights.ranger_cash_b,
                weights.ranger_cash_c,
            ][usize::from(pref)],
        };
        let want_free = match who {
            Who::Trader(sub) => desired_free_with(&v.w.rules.balance.factors, sub, hull.size),
            Who::Pirate(t) => i64::from(super::items::desired_free(v, s, t != 0)),
            Who::Ranger(_) => i64::from(super::ranger::desired_free(v, s)),
            // Воин: желаемое свободное место 0.
            Who::Warrior(_) | Who::Drone | Who::Dominator | Who::Station(_) => 0,
        };
        let md = ((1.0 / smooth.money_share.max(0.01) - 1.0) / (1.0 / want - 1.0)).powi(2)
            / (weights.wealth * smooth.wealth as f64).max(weights.wealth_min);
        let me = weights.efficiency / smooth.eff.max(weights.efficiency_min);
        let free_share = (want_free as f64 / hull_w.max(weights.hull_min)).clamp(0.01, 0.99);
        let mv = ((1.0 / smooth.free_share.max(0.01) - 1.0) / (1.0 / free_share - 1.0)).powi(2)
            / (weights.volume * hull_w).max(weights.volume_min);
        Some(Judge {
            v,
            s,
            who,
            want_free,
            seed: s.seed,
            hull_frag: power::fragility(v.w, hull),
            hull_w,
            acc: f64::from(skill(v, s, 0)),
            range_bonus: v.w.ship_bonus(s, "bonWRadius"),
            radar_dist: v.w.radar_dist(s),
            own_speed: f64::from(s.ai.smooth_speed),
            md,
            me,
            mv,
            sense: std::cell::Cell::new(smooth.price_sense),
        })
    }

    /// Орудие предмета: вид выстрела, класс урона и метки — вида и модулей.
    fn gun(&self, it: &GearItem) -> Option<(Shot, u8, u8)> {
        let (shot, class, _) = weapon_of(self.v.w, it)?;
        Some((shot, class, gun_info(shot, self.v.w.gun_marks(it)).2))
    }

    /// Метки WeaponMods особого, обычного и дополнительных модулей.
    fn mod_tags<'b>(&'b self, it: &'b GearItem) -> impl Iterator<Item = &'b str> {
        // Сканерные метки бывают и у самого описания своего орудия (биты 13…19).
        let own = self.v.w.custom_of(it).map_or(0, |c| c.flags);
        let own = crate::custom_weapons::FLAG_NAMES
            .iter()
            .enumerate()
            .filter(move |(bit, _)| (13..=19).contains(bit) && own >> bit & 1 != 0)
            .map(|(_, name)| *name);
        crate::custom_weapons::gun_modules(it)
            .filter_map(|m| self.v.w.template(m))
            .map(|t| t.mods.as_str())
            .chain(own)
    }

    /// У предмета есть хоть одна сканерная метка.
    fn scan_tagged(&self, it: &GearItem) -> bool {
        self.mod_tags(it)
            .any(|m| SCAN_TAGS.iter().any(|t| m.contains(t)))
    }

    /// Число надетых орудий со сканерной меткой, без снятого со слота.
    fn scan_weapons(&self, eq: &[GearItem], skip: Option<usize>) -> f64 {
        eq.iter()
            .enumerate()
            .filter(|(i, w)| {
                Some(*i) != skip && is_weapon(w.kind) && w.installed && self.scan_tagged(w)
            })
            .count() as f64
    }

    /// Артефакт проверяем для оцениваемого сканера, в том числе ещё не надетого.
    fn scanner_power(&self, sc: &GearItem, bonus: f64, factor: bool) -> f64 {
        let w = self.v.w;
        if factor && (sc.broken || !w.usable_by_tech(self.s, sc)) {
            return 0.;
        }
        let count = w.active_artifacts(self.s, 15);
        let art = if count == 0 {
            0.
        } else {
            let extra = if w.amplifies(sc, 15) {
                w.artifact_number(("kArtefactScanerEx", 10.))
            } else {
                0.
            };
            count as f64 * (w.artifact_number(("kArtefactScaner", 10.)) + extra)
        };
        let power = (f64::from(sc.scan_level()) + bonus + art).max(0.);
        if factor && crate::health::full(self.s, 21) {
            power + self.v.w.rules.balance.judgement.scanner_boost
        } else {
            power
        }
    }

    /// Сумма бонуса сканера корабля `Σ5` без предмета, снятого со слота на время оценки.
    fn scan_bonus(&self, eq: &[GearItem], skip: Option<usize>) -> f64 {
        let off = skip
            .and_then(|n| eq.get(n))
            .filter(|o| o.installed && !o.broken)
            .map_or(0, |o| self.v.w.worn_bonus(self.s, o, "bonScan"));
        f64::from(self.v.w.ship_bonus(self.s, "bonScan") - off)
    }

    /// `ОП` без орудий со сканерными метками (`n_скан = 0`).
    fn op(&self, kind: u8, x: f64, radar: bool) -> f64 {
        self.op_n(kind, x, radar, 0.0)
    }

    /// Оценка параметра `ОП(вид, значение)`: база по таблице вида, множитель вида и шум
    /// `0,01·(100 + Si(−B, B, Seed + 131·вид))`; `n_scan` — число надетых орудий со сканерными метками (вид 5).
    fn op_n(&self, kind: u8, x: f64, radar: bool, n_scan: f64) -> f64 {
        let w = &self.v.w.rules.balance.appraisal;
        let es = f64::from(self.s.ai.enemy_speed).max(w.speed_floor);
        let os = self.own_speed.max(w.speed_floor);
        let missile = if radar { 1.0 } else { w.blind_missile };
        // Средний размер корпуса: границы оценки массы — он и он же вчетверо.
        let avg = self.v.w.rules.hull_average_size;
        let shield = |m: f64| {
            x * m * 100.0 / (100.0 - x).max(w.shield_floor) * w.shield_pivot
                / (w.shield_pivot - x).max(w.shield_floor)
        };
        let base = match self.who {
            Who::Trader(_) => match kind {
                0 => x * w.trader_armor,
                1 => x * w.trader_fuel,
                2 => x * w.trader_speed,
                3 => x * w.trader_jump,
                4 => x * w.trader_radar,
                5 => x * (w.trader_scanner + w.trader_scan_tag * n_scan),
                6 => x * w.trader_droid / self.hull_frag.max(w.frag_floor),
                8 => shield(w.trader_shield),
                9 | 10 => x * w.trader_damage,
                11 => x * w.trader_missile * missile,
                12 => x * (es / os).powi(2) * w.trader_range,
                13..=20 => {
                    x * self.v.w.rules.balance.ship_trade.slot_trader[usize::from(kind - 13)]
                }
                // Масса у торговца: `remap(зн + 0,2·вес надетого корпуса; 500 → 1, 2000 →
                // 0,333)·5500`; ×1,3 дипломата — в множителе вида.
                28 => {
                    lerp_clamped(
                        x + w.trader_hull_part * self.hull_w,
                        avg,
                        1.0,
                        w.size_limit * avg,
                        w.size_low,
                    ) * w.trader_mass
                }
                _ => 0.0,
            },
            Who::Pirate(_) => match kind {
                0 => x * w.pirate_armor,
                1 => x * w.pirate_fuel,
                2 => x * w.pirate_speed,
                3 => x * w.pirate_jump,
                4 => x * w.pirate_radar,
                5 => x * (w.pirate_scanner + w.pirate_scan_tag * n_scan),
                6 => x * w.pirate_droid / self.hull_frag.max(w.frag_floor),
                7 => (x.min(w.hook_cap) + w.hook_factor * x) * w.pirate_hook,
                8 => shield(w.pirate_shield),
                9 | 10 => x * w.pirate_damage,
                11 => x * w.pirate_missile * missile,
                12 => x * (es / os).powi(2),
                21 => x * w.pirate_hook_range,
                13..=20 => {
                    x * self.v.w.rules.balance.ship_trade.slot_pirate[usize::from(kind - 13)]
                }
                28 => {
                    lerp_clamped(
                        x + w.hull_part * self.hull_w,
                        avg,
                        1.0,
                        w.size_limit * avg,
                        w.size_low,
                    ) * w.pirate_mass
                }
                _ => 0.0,
            },
            // Рейнджер: столбец «рейнджер»; броня корпуса 200, дальность захвата 0,15, масса — с
            // десятой веса корпуса, ×5000; слоты — по карьере.
            Who::Ranger(pref) => match kind {
                0 => x * w.ranger_armor,
                1 => x * w.ranger_fuel,
                2 => x,
                3 => x * w.ranger_jump,
                4 => x * w.ranger_radar,
                5 => x * (w.ranger_scanner + w.ranger_scan_tag * n_scan),
                6 => x * w.ranger_droid / self.hull_frag.max(w.frag_floor),
                7 => (x.min(w.hook_cap) + w.hook_factor * x) * w.ranger_hook,
                8 => shield(w.ranger_shield),
                9 | 10 => x * w.ranger_damage,
                11 => x * w.ranger_missile * missile,
                12 => x * (es / os).powi(2),
                21 => x * w.ranger_hook_range,
                13..=20 => {
                    x * self.v.w.rules.balance.ship_trade.slot_ranger[usize::from(pref)]
                        [usize::from(kind - 13)]
                }
                28 => {
                    lerp_clamped(
                        x + w.hull_part * self.hull_w,
                        avg,
                        1.0,
                        w.size_limit * avg,
                        w.size_low,
                    ) * w.ranger_mass
                }
                _ => 0.0,
            },
            // Воин: своя таблица, у флагмана — топливо ×0,5, радар и дроид ×1,5, захват и дальность захвата,
            // ракетный урон 0, дальность `3·зн`.
            Who::Warrior(flag) => {
                let f = |a: f64, b: f64| if flag { b } else { a };
                match kind {
                    0 => x * w.warrior_armor,
                    1 => x * f(w.warrior_fuel, w.flag_fuel),
                    2 => x * w.warrior_speed,
                    3 => x * w.warrior_jump,
                    4 => x * f(w.warrior_radar, w.flag_radar),
                    5 => x * (w.warrior_scanner + w.warrior_scan_tag * n_scan),
                    6 => {
                        x * w.warrior_droid / self.hull_frag.max(w.frag_floor)
                            * f(1.0, w.flag_droid)
                    }
                    7 if flag => (x.min(w.hook_cap) + w.hook_factor * x) * w.warrior_hook,
                    8 => shield(w.warrior_shield),
                    9 | 10 => x * w.warrior_damage,
                    11 if !flag => x * w.warrior_missile * missile,
                    12 if flag => w.flag_range * x,
                    12 => w.warrior_range * x * (es / os).powi(2),
                    21 if flag => x,
                    13..=20 => {
                        x * self.v.w.rules.balance.ship_trade.slot_warrior[usize::from(kind - 13)]
                    }
                    28 => {
                        lerp_clamped(x, avg, 1.0, w.size_limit * avg, w.size_low) * w.warrior_mass
                    }
                    _ => 0.0,
                }
            }
            // Дрон: корпус 200, топливо, прыжок и радар 0, скорость ×1, сканер `20·n_скан`, дроид
            // `10 / max(0,1, Ф)`, захват `0,1·зн + min(зн, 250)`, дальность захвата `0,1`; прочее — «база».
            Who::Drone => match kind {
                0 => x * w.drone_armor,
                2 => x,
                5 => x * w.drone_scan_tag * n_scan,
                6 => x * w.drone_droid / self.hull_frag.max(w.frag_floor),
                7 => x.min(w.hook_cap) + w.hook_factor * x,
                8 => shield(w.drone_shield),
                9 | 10 => x * w.drone_damage,
                11 => x * w.drone_missile * missile,
                12 => x * (es / os).powi(2),
                21 => x * w.drone_hook_range,
                13..=20 => x * self.v.w.rules.balance.ship_trade.slot_base[usize::from(kind - 13)],
                28 => lerp_clamped(x, avg, 1.0, w.size_limit * avg, w.size_low) * w.drone_mass,
                _ => 0.0,
            },
            Who::Dominator => match kind {
                0 => x * w.drone_armor,
                1 => x * w.base_fuel,
                2 => x,
                3 => x * w.base_jump,
                4 => x * w.base_radar,
                5 => x * (w.base_scanner + w.drone_scan_tag * n_scan),
                6 => x * w.drone_droid / self.hull_frag.max(w.frag_floor),
                7 => x.min(w.hook_cap) + w.hook_factor * x,
                8 => shield(w.drone_shield),
                9 | 10 => x * w.drone_damage,
                11 => x * w.drone_missile * missile,
                12 => x * (es / os).powi(2),
                21 => x * w.drone_hook_range,
                13..=20 => x * self.v.w.rules.balance.ship_trade.slot_base[usize::from(kind - 13)],
                28 => lerp_clamped(x, avg, 1.0, w.size_limit * avg, w.size_low) * w.drone_mass,
                _ => 0.0,
            },
            // Станция: броня `300·зн`, радар — 1 без своего радара, сканер `20·зн·n_скан`, дроид
            // `20·зн / max(0,1; Ф)`, защита `×8`, урон `10·зн` (ракеты — ×0,1 без радара), дальность `зн`; у базы клана —
            // захват и его дальность `1,5·зн`; топливо, скорость, прыжок, масса и слоты — 0.
            Who::Station(cb) => match kind {
                _ if x == 0.0 => 0.0,
                0 => x * w.station_armor,
                4 => {
                    let has = self
                        .s
                        .gear
                        .equipment
                        .iter()
                        .any(|i| i.kind == RADAR && i.installed);
                    if has { 0.0 } else { 1.0 }
                }
                5 => x * w.station_scan_tag * n_scan,
                6 => x * w.station_droid / self.hull_frag.max(w.frag_floor),
                7 if cb => x.min(w.hook_cap) + w.hook_factor * x,
                8 => shield(w.station_shield),
                9 | 10 => x * w.station_damage,
                11 => x * w.station_missile * missile,
                12 => x,
                21 if cb => w.station_hook_range * x,
                _ => 0.0,
            },
        };
        base * self.kind_k(kind)
    }

    /// Множитель вида и шум оценки параметра `0,01·(100 + Si(−B, B, Seed + 131·вид))`: `B` — 20 у торговца, 25
    /// у пирата, 15 у рейнджера, 10 у воина.
    fn kind_k(&self, kind: u8) -> f64 {
        let w = &self.v.w.rules.balance.appraisal;
        let es = f64::from(self.s.ai.enemy_speed).max(w.speed_floor);
        let os = self.own_speed.max(w.speed_floor);
        let (k, noise) = match self.who {
            Who::Trader(sub) => (
                match (sub, kind) {
                    (0, 1 | 3) | (1, 0 | 4 | 6 | 8) | (2, 2 | 9 | 10 | 11 | 12 | 18 | 28) => {
                        w.trader_bonus
                    }
                    _ => 1.0,
                },
                w.trader_noise,
            ),
            Who::Pirate(t) => (
                match (t, kind) {
                    (0, 2) => w.pirate_speed_ratio * es / os,
                    (0 | 3, 28)
                    | (1, 0 | 2 | 6 | 8 | 9..=11)
                    | (2, 5 | 9..=12)
                    | (3, 2 | 4 | 6 | 12) => w.pirate_bonus,
                    (3, 9..=11) => w.pirate_penalty,
                    _ => 1.0,
                },
                w.pirate_noise,
            ),
            // Карьера воин ×1,3 для корпуса, радара, дроида, защиты, дальности; пират — для скорости, урона 9 и 10,
            // массы; торговец — для топлива и прыжка.
            Who::Ranger(pref) => (
                match (pref, kind) {
                    (2, 0 | 4 | 6 | 8 | 12) | (1, 2 | 9 | 10 | 28) | (0, 1 | 3) => w.ranger_bonus,
                    _ => 1.0,
                },
                w.ranger_noise,
            ),
            Who::Warrior(_) => (1.0, w.warrior_noise),
            Who::Drone | Who::Dominator => (1.0, 0),
            Who::Station(_) => (1.0, self.v.w.rules.balance.ship_trade.station_noise),
        };
        let salt = self.seed.wrapping_add(131u32.wrapping_mul(u32::from(kind)));
        k * 0.01 * f64::from(100 + si(-noise, noise, salt))
    }

    /// Оценка разности числа слотов вида `kind` (13…20) корпуса-кандидата против текущего:
    /// `d` — разность, `n` — слотов у текущего корпуса; одна форма у пирата, рейнджера и воина, у торговца — линейная
    /// `d·вес`. Затем множитель вида и шум.
    fn slot_value(&self, kind: u8, d: i32, n: i32, eq: &[GearItem]) -> f64 {
        let weights = &self.v.w.rules.balance.judgement;
        let w = match self.who {
            // У торговца — та же условная форма, только радар, дроид, защита и орудия; сканер, захват, артефакты и
            // форсаж — 0.
            Who::Trader(_) if matches!(kind, 14 | 16 | 19 | 20) => return 0.0,
            Who::Trader(_) => &self.v.w.rules.balance.ship_trade.slot_trader,
            Who::Pirate(_) => &self.v.w.rules.balance.ship_trade.slot_pirate,
            Who::Ranger(pref) => &self.v.w.rules.balance.ship_trade.slot_ranger[usize::from(pref)],
            Who::Warrior(_) => &self.v.w.rules.balance.ship_trade.slot_warrior,
            Who::Drone | Who::Dominator => &self.v.w.rules.balance.ship_trade.slot_base,
            // Станция корпуса не меняет — слоты не оцениваются.
            Who::Station(_) => return 0.0,
        };
        let wk = w[usize::from(kind - 13)];
        let worn = |k: u8| eq.iter().any(|i| i.installed && i.kind == k);
        let one = |item: u8, extra: f64| {
            if n == 0 && d > 0 {
                weights.lost_slot * wk
            } else if worn(item) && d < 0 {
                -wk - extra
            } else if n == 1 && d < 0 {
                -weights.lost_slot * wk
            } else {
                0.0
            }
        };
        let weapons = || eq.iter().filter(|i| i.installed && is_weapon(i.kind));
        let raw = match kind {
            13 => {
                let rockets = weapons()
                    .filter(|i| weapon_of(self.v.w, i).is_some_and(|x| x.0.missile()))
                    .count() as f64;
                one(RADAR, w[5] * rockets)
            }
            14 => one(
                SCANNER,
                weights.scan_slot * w[5] * self.scan_weapons(eq, None),
            ),
            15 => one(DROID, 0.0),
            16 => one(HOOK, 0.0),
            17 => one(DEFENSE, 0.0),
            18 => {
                let mut x = if d > 0 && n < 5 {
                    f64::from(d.min(5 - n)) * wk
                } else if d < 0 {
                    f64::from(d.max(-n)) * wk
                } else {
                    0.0
                };
                let worn_n = weapons().count() as i32;
                if worn_n > (d + n).max(1) {
                    x -= weights.weapon_slot * wk * f64::from(worn_n - (d + n).max(1));
                }
                x
            }
            19 if wk == 0.0 => 0.0,
            19 => {
                let limit = i32::from(self.v.w.max_art_slots());
                let arts = self.s.gear.artifacts.iter().filter(|a| a.installed).count() as i32;
                if arts > (d + n).max(0) {
                    -weights.artifact_loss
                } else if d > 0 && n < limit {
                    f64::from(d.min(limit - n)) * wk
                } else if d < 0 {
                    f64::from(d.max(-n)) * wk
                } else {
                    0.0
                }
            }
            20 if n == 0 && d > 0 => wk,
            20 if n == 1 && d < 0 => -wk,
            _ => 0.0,
        };
        raw * self.kind_k(kind)
    }

    /// Эффективность предмета `Э_п` при снаряжении `eq`; `skip` — надетое орудие, снятое
    /// со слота на время оценки (оно не входит в «другие» орудия).
    fn eff(&self, it: &GearItem, eq: &[GearItem], skip: Option<usize>) -> f64 {
        let weights = &self.v.w.rules.balance.judgement;
        if !self.v.w.usable_by_tech(self.s, it) {
            return 0.0;
        }
        // Артефакт: `5000 / max(1, вес) / max(0,25, Ф_п)`, сломанный вне планеты и станции — 0;
        // прочее не-оборудование (69…75) — `цена / max(1, вес)`. Множитель `Fragility` модулей не применяется (как в
        // `score`).
        if (8..=41).contains(&it.kind) {
            if it.broken && self.s.planet.is_none() && self.s.docked.is_none() {
                return 0.0;
            }
            let frag = self.v.w.item_fragility(it);
            return weights.artifact / f64::from(it.size.max(1)) / frag.max(weights.artifact_floor);
        }
        if (69..=75).contains(&it.kind) {
            return f64::from(it.price) / f64::from(it.size.max(1));
        }
        let in_space = self.s.planet.is_none() && self.s.docked.is_none();
        let gear = (TANK..=WEAPON_LAST).contains(&it.kind);
        if in_space
            && gear
            && (it.broken && it.kind != ENGINE
                || it.ammo.is_some_and(|a| a.0 == 0)
                    && weapon_of(self.v.w, it).is_some_and(|x| x.0.ammo()))
        {
            return 0.0;
        }
        // Чинит ли корабль предмет по технологии; доминатору годно всё.
        let repairs = self.s.ship_type == 0 || self.v.w.repair_known(self.s, it);
        let radar = eq
            .iter()
            .find(|i| i.kind == RADAR && i.installed)
            .map_or(0, |r| i32::from(r.radar));
        // Показатель предмета с суммой бонуса корабля и своим бонусом, не меньше нуля.
        let with = |x: f64, key: &str| (x + self.bonus(key, it, eq, skip)).max(0.0);
        let base = match it.kind {
            TANK => self.op(1, f64::from(it.cap), radar > 0),
            ENGINE => {
                // У станции медленный двигатель не обнуляется.
                if it.speed < weights.engine_min && !self.who.is_station() {
                    return 0.0;
                }
                let b = f64::from(it.speed);
                // Сломанный — 0,6 скорости в космосе или без знания техники.
                let own = if it.broken && (in_space || !repairs) {
                    rd(b * weights.broken) as f64
                } else {
                    b
                };
                let sp = b
                    .min(weights.speed_base)
                    .max(own + self.bonus("bonSpeed", it, eq, skip));
                self.op(2, sp, radar > 0)
                    + self.op(3, with(f64::from(it.jump_range()), "bonJump"), radar > 0)
            }
            RADAR => self.op(4, with(f64::from(it.radar), "bonRadar"), true),
            SCANNER => {
                if radar > 0 {
                    let power = self.scanner_power(it, self.bonus("bonScan", it, eq, skip), false);
                    self.op_n(5, power, true, self.scan_weapons(eq, skip))
                } else {
                    0.0
                }
            }
            DROID => self.op(6, with(f64::from(it.droid), "bonDroid"), radar > 0),
            HOOK => self.op(7, with(f64::from(it.hook_power), "bonHook"), radar > 0),
            DEFENSE => {
                let p = self.bonus("bonDef", it, eq, skip);
                self.op(8, shield_percent(it, p), radar > 0)
            }
            HULL => self.hull_eff(it, eq, skip, radar > 0),
            k if is_weapon(k) => self.weapon_eff(it, eq, skip, radar),
            _ => 0.0,
        };
        let eff = base + self.synergy(it, eq, skip, radar);
        // «После синергии» — первое сработавшее правило: защищённый — ×10, и сломанный тоже; сломанное
        // орудие «ремонт за узлы» и сломанное оборудование, которое корабль не чинит по технологии, — 0.
        if protected(self.v.w, it) {
            eff.max(0.0) * weights.eff_scale
        } else if it.broken && gear && (!repairs || self.v.w.node_weapon(it)) {
            0.0
        } else {
            eff
        }
    }

    /// Эффективность корпуса-кандидата: оценка брони (с бонусами модулей); если это не надетый
    /// корпус — разности числа слотов радара, сканера, дроида, захвата, защиты и орудий против надетого и
    /// `Round(ОП(масса, масса_надетого) − ОП(масса, масса_надетого + масса_кандидата − масса_текущего))`, масса корпуса —
    /// `Round(remap(уровень; 1, 8; 0,6·вес, 0,8·вес))`.
    fn hull_eff(&self, it: &GearItem, eq: &[GearItem], skip: Option<usize>, radar: bool) -> f64 {
        let weights = &self.v.w.rules.balance.judgement;
        let armor = (f64::from(it.armor) + self.bonus("bonHull", it, eq, skip)).max(0.0);
        let mut e = self.op(0, armor, radar);
        let Some(cur) = eq.iter().find(|x| x.kind == HULL) else {
            return e;
        };
        if cur.id == it.id {
            return e;
        }
        // Слоты корпусов — с бонусами их модулей.
        let w = self.v.w;
        for slot in 0..5 {
            let has = |h: &GearItem| i32::from(gear_slot(w, h, 0, slot) == Some(true));
            let d = has(it) - has(cur);
            if d != 0 {
                e += self.slot_value(13 + slot as u8, d, has(cur), eq);
            }
        }
        let counts = |h: &GearItem| {
            [
                gun_slots(w, h, 0),
                i32::from(w.hull_art_slots(h)),
                i32::from(hull_has_forsage(w, h, 0)),
            ]
        };
        for ((kind, new), old) in (18..).zip(counts(it)).zip(counts(cur)) {
            if new != old {
                e += self.slot_value(kind, new - old, old, eq);
            }
        }
        let mass = |h: &GearItem| {
            let w = f64::from(h.size);
            rd(lerp_clamped(
                f64::from(h.tech.clamp(1, 8)),
                1.0,
                weights.hull_mass_low * w,
                8.0,
                weights.hull_mass_high * w,
            )) as f64
        };
        // Масса надетого — с бонусом массы и антигравами, массы корпусов — без них.
        let now = self.mass(eq, skip, 0.0);
        e += (self.op(28, now, radar) - self.op(28, now + mass(it) - mass(cur), radar))
            .round_ties_even();
        e
    }

    /// `М(x) = Round(масса · (1 + (Σ28 + x)/100) · Аᵏ)`: масса корпуса по уровню, вес надетых
    /// предметов (без снятого со слота `skip`) и артефактов; `Σ28` — бонус массы корабля, `k` — действующих антигравов.
    /// Каждое действие — 24 бита, `Round` один.
    fn mass(&self, eq: &[GearItem], skip: Option<usize>, x: f64) -> f64 {
        let weights = &self.v.w.rules.balance.judgement;
        let w = self.v.w;
        let Some(hull) = eq.iter().find(|x| x.kind == HULL) else {
            return 0.0;
        };
        let size = f64::from(hull.size);
        let own = rd(lerp_clamped(
            f64::from(hull.tech.clamp(1, 8)),
            1.0,
            weights.hull_mass_low * size,
            8.0,
            weights.hull_mass_high * size,
        )) as f64;
        let worn: i32 = (eq.iter().enumerate())
            .filter(|(i, x)| Some(*i) != skip && x.installed && x.kind != HULL)
            .map(|(_, x)| x.size)
            .chain(
                (self.s.gear.artifacts.iter())
                    .filter(|x| x.installed)
                    .map(|x| x.size),
            )
            .sum();
        let off = skip
            .and_then(|n| eq.get(n))
            .filter(|o| o.kind != HULL && o.installed && !o.broken)
            .map_or(0, |o| w.worn_bonus(self.s, o, "bonMass"));
        let sum = f64::from(w.ship_bonus(self.s, "bonMass") - off) + x;
        let mut m = single((own + f64::from(worn)) * single(1.0 + single(sum / 100.0)));
        let n = w.active_artifacts(self.s, ART_ANTIGRAV);
        if n > 0 {
            let k = w.artifact_factor(
                self.s,
                ART_ANTIGRAV,
                ("kArtefactAntigrav", 0.75),
                ("kArtefactAntigravEx", -0.25),
            );
            for _ in 0..n {
                m = single(m * single(k));
            }
        }
        rd(m) as f64
    }

    /// Сумма бонуса вида `key` для оценки предмета `it`: сумма корабля без
    /// предмета, снятого со слота на время оценки (`skip`), плюс собственный бонус `it`, если он сам не надет —
    /// предложение набора или снятый со слота (у надетого бонус уже в сумме корабля).
    fn bonus(&self, key: &str, it: &GearItem, eq: &[GearItem], skip: Option<usize>) -> f64 {
        let w = &self.v.w;
        let off = skip
            .and_then(|n| eq.get(n))
            .filter(|o| o.installed && !o.broken)
            .map_or(0, |o| w.worn_bonus(self.s, o, key));
        let worn = eq
            .iter()
            .enumerate()
            .any(|(i, x)| Some(i) != skip && x.installed && x.id == it.id);
        let own = if worn {
            0
        } else {
            w.worn_bonus(self.s, it, key)
        };
        f64::from(w.ship_bonus(self.s, key) - off + own)
    }

    /// Синергия особого модуля предмета: оценки его бонусов по видам — броня корпуса, скорость и
    /// прыжок, радар, сканер, дроид, захват, защита, дальность и урон надетых орудий, навыки, масса; положительные и
    /// отрицательные слагаемые складываются. Поправки обычного микромодуля («акрин») нет: такого модуля в `Lang.dat`
    /// обычным нет. Корабль не под расовым ограничением модуля — 0.
    fn synergy(&self, it: &GearItem, eq: &[GearItem], skip: Option<usize>, radar: i32) -> f64 {
        let Some(t) = it.special.as_ref().and_then(|m| self.v.w.template(m)) else {
            return 0.0;
        };
        if !self.v.w.module_suits(self.s, it) {
            return 0.0;
        }
        // Старый корпус на время оценки не снимается: его бонусы остаются в суммах корабля.
        let skip = skip.filter(|_| it.kind != HULL);
        let b = |key: &str| {
            if it.extra.is_empty() || key == "bonMass" {
                f64::from(t.bon.get(key).copied().unwrap_or(0))
            } else {
                f64::from(self.v.w.item_bonus(it, key))
            }
        };
        let worn = |kind: u8| {
            eq.iter()
                .enumerate()
                .any(|(i, x)| Some(i) != skip && x.kind == kind && x.installed)
        };
        let has_radar = radar > 0;
        let mut sum = if it.extra.is_empty() {
            0.0
        } else {
            b("bonAIValue")
        };
        if it.kind != ENGINE {
            sum += self.op(2, b("bonSpeed"), has_radar) + self.op(3, b("bonJump"), has_radar);
        }
        if has_radar && it.kind != RADAR {
            sum += self.op(4, b("bonRadar"), true);
        }
        if worn(SCANNER) && it.kind != SCANNER {
            sum += self.op_n(5, b("bonScan"), has_radar, self.scan_weapons(eq, skip));
        }
        if worn(DROID) && it.kind != DROID {
            sum += self.op(6, b("bonDroid"), has_radar);
        }
        // Броня корпуса (п. 1).
        if it.kind != HULL {
            sum += self.op(0, b("bonHull"), has_radar);
        }
        let other = |kind: u8| {
            eq.iter()
                .enumerate()
                .find(|(i, x)| Some(*i) != skip && x.kind == kind && x.installed)
                .map(|(_, x)| x)
        };
        // Захват (п. 4): оценка бонуса мощности, сырая мощность надетого захвата с суммой бонуса плюсом и её же оценка
        // минусом — так в игре; и бонус дальности захвата.
        if it.kind != HOOK
            && let Some(h) = other(HOOK)
        {
            let p = f64::from(h.hook_power) + self.bonus("bonHook", h, eq, skip);
            sum += self.op(7, b("bonHook"), has_radar) + p - self.op(7, p, has_radar);
            sum += self.op(21, b("bonHookRadius"), has_radar);
        }
        // Защита (п. 5): прирост оценки процента надетого генератора от бонуса модуля.
        if it.kind != DEFENSE
            && let Some(g) = other(DEFENSE)
        {
            let d = shield_percent(g, self.bonus("bonDef", g, eq, skip));
            sum += self.op(8, b("bonDef") + d, has_radar) - self.op(8, d, has_radar);
        }
        // Урон надетых орудий (п. 7): оценка бонуса класса урона орудия идёт уроном в цепочку оценки урона этого
        // орудия без добавок. Орудие здесь из слота не вынуто и само входит в счёт надетых.
        if !is_weapon(it.kind) {
            for (n, w) in eq.iter().enumerate() {
                let Some((_, class, _)) = weapon_of(self.v.w, w) else {
                    continue;
                };
                if Some(n) == skip || !w.installed {
                    continue;
                }
                let key = ["bonWEnergy", "bonWSplinter", "bonWMissile"][usize::from(class - 9)];
                let x = self.op(class, b(key), has_radar);
                if x.abs() > 0.001 {
                    sum += self.damage_value(w, eq, skip, radar, x, false);
                }
            }
        }
        // Навыки (п. 8).
        for i in 0..6 {
            let x = b(&format!("bonSkill{}", i + 1));
            if x != 0.0 {
                sum += self.skill_value(i, x);
            }
        }
        // Масса (п. 9): оценка массы корабля с бонусом модуля против оценки без него.
        let bm = b("bonMass");
        if bm != 0.0 && eq.iter().any(|x| x.kind == HULL) {
            sum += self.op(28, self.mass(eq, skip, bm), has_radar)
                - self.op(28, self.mass(eq, skip, 0.0), has_radar);
        }
        let weapons = eq
            .iter()
            .enumerate()
            .filter(|(i, x)| Some(*i) != skip && is_weapon(x.kind) && x.installed)
            .count() as f64;
        sum + self.op(12, b("bonWRadius"), has_radar) * weapons
    }

    /// Оценка бонуса навыка `i` (0 меткость … 5 лидерство) величины `x`: прибавка навыка до 6 — по весу
    /// навыка, сверх 6 — 5 % веса; убыль — по весу, ниже нуля — 3 % веса; шум по зерну корабля (пират ±75, торговец ±50,
    /// рейнджер ±60, воин ±30) и коэффициент расы пилота. Веса торговца — транспортные (у лайнера и дипломата в
    /// спецификации свои не выписаны).
    fn skill_value(&self, i: usize, x: f64) -> f64 {
        let weights = &self.v.w.rules.balance.judgement;
        let (weights, k, noise) = match self.who {
            Who::Pirate(_) => (
                &self.v.w.rules.balance.ship_trade.skill_pirate,
                1.0,
                weights.pirate_noise,
            ),
            Who::Ranger(pref) => (
                &self.v.w.rules.balance.ship_trade.skill_ranger[usize::from(pref)],
                1.0,
                weights.ranger_noise,
            ),
            Who::Warrior(_) => (
                &self.v.w.rules.balance.ship_trade.skill_warrior,
                1.0,
                weights.warrior_noise,
            ),
            Who::Drone | Who::Dominator => (&self.v.w.rules.balance.ship_trade.skill_base, 1.0, 0),
            // Станция — формула навыков пирата со своими весами, без шума и множителя расы.
            Who::Station(_) => (&self.v.w.rules.balance.ship_trade.skill_station, 1.0, 0),
            // Транспорт — шум навыков ±50.
            Who::Trader(sub) => (
                &self.v.w.rules.balance.ship_trade.skill_trader,
                if sub == 2 && i == 4 {
                    weights.diplomat_bonus
                } else {
                    1.0
                },
                weights.trader_noise,
            ),
        };
        let w = weights[i];
        let l = f64::from(skill(self.v, self.s, i));
        let value = if x > 0.0 {
            (6.0 - l).min(x) * w
                + self.v.w.rules.balance.judgement.excess * w * (x + l - 6.0).max(0.0)
        } else {
            -l.min(-x) * w + self.v.w.rules.balance.judgement.deficit * w * (x + l).min(0.0)
        };
        let race = usize::try_from(self.s.race)
            .ok()
            .filter(|_| !matches!(self.who, Who::Drone | Who::Dominator | Who::Station(_)))
            .and_then(|r| self.v.w.rules.balance.ship_trade.race_skill.get(r))
            .map_or(1.0, |row| row[i]);
        let salt = self.seed.wrapping_add(131u32.wrapping_mul(22 + i as u32));
        value * k * 0.01 * f64::from(100 + si(-noise, noise, salt)) * race
    }

    /// Дальность орудия для оценки `Дал`: с суммой бонуса дальности корабля; у ракетных — не дальше
    /// радара (правило партии «ракеты на полную дальность», байт 29, поднимает её до дальности ракеты), а у станции и босса
    /// — наибольшая из дальности орудия и ракеты, без радара, как в бою; в конце
    /// у любого — не меньше 100, поэтому ракетное без годного радара — 100.
    fn reach(&self, it: &GearItem) -> f64 {
        let w = self.v.w;
        let extra = w.extra_module_bonus(it, "bonWRadius");
        let mut dal = f64::from(i32::from(it.range) + self.range_bonus + extra);
        if weapon_of(w, it).is_some_and(|x| x.0.missile()) {
            let far = self.s.is_station() || w.ai.bosses.contains(&self.s.id);
            if far || w.rule_on(29) {
                dal = dal.max(crate::combat::gun_param(
                    w,
                    it.kind,
                    &it.name,
                    "MissileRadius",
                ));
            }
            if !far {
                dal = dal.min(self.radar_dist);
            }
        }
        dal.max(f64::from(w.rules.balance.judgement.range_min))
    }

    /// Начальный множитель артефактов урона `Ар` по классу орудия: энергия — за каждый
    /// «энергетический импульс» (27) `× (1 + 1,3 · 0,3)`, при надетом генераторе защиты и `A` артефактах «защита в
    /// энергию» (26) — `× (1 + ((n + 1)·f(n + 1) − n·f(n) − 1) · A)`, `f(m) = remap(m; 1, 5; 1,6, 1,1)`, `n` — прочие
    /// надетые энергетические; осколки — за каждый артефакт осколков (29) `× 1,2`. Действующие — надетые и целые;
    /// константы и поправки усиления — `Artefacts.NumericValues`.
    fn art_damage(&self, eq: &[GearItem], skip: Option<usize>, class: u8) -> f64 {
        let w = self.v.w;
        let arts = |kind| w.active_artifacts(self.s, kind) as i32;
        let factor = |kind, base, extra| w.artifact_factor(self.s, kind, base, extra);
        let mut ar = 1.0;
        match class {
            9 => {
                let pulse = arts(27);
                if pulse > 0 {
                    let multiplier =
                        factor(27, ("kArtEnergyPulse", 1.3), ("kArtEnergyPulseEx", 0.3));
                    let chance = w.artifact_number(("kArtEnergyPulseChance", 0.3));
                    ar *= (1.0 + multiplier * chance).powi(pulse);
                }
                let def = eq
                    .iter()
                    .enumerate()
                    .any(|(i, x)| Some(i) != skip && x.kind == 49 && x.installed && !x.broken);
                let a = arts(26);
                if def && a > 0 {
                    let n = eq
                        .iter()
                        .enumerate()
                        .filter(|(i, w)| {
                            Some(*i) != skip
                                && w.installed
                                && weapon_of(self.v.w, w).is_some_and(|x| x.1 == 9)
                        })
                        .count() as f64;
                    let up = factor(26, ("kArtDefToEnergyUp", 1.6), ("kArtDefToEnergyUpEx", 0.6));
                    let min = factor(
                        26,
                        ("kArtDefToEnergyMin", 1.1),
                        ("kArtDefToEnergyMinEx", 0.1),
                    );
                    let f = |m: f64| lerp_clamped(m, 1.0, up, 5.0, min);
                    ar *= 1.0 + ((n + 1.0) * f(n + 1.0) - n * f(n) - 1.0) * f64::from(a);
                }
            }
            10 => {
                let splinter = arts(29);
                if splinter > 0 {
                    ar *= factor(29, ("kArtSplinter", 1.2), ("kArtSplinterEx", 0.2)).powi(splinter);
                }
            }
            _ => {}
        }
        ar
    }

    /// Множитель сбоев `k`: `d = 1` у орудия с меткой `Decelerate`, у осколочного ещё `+ n` (`n` —
    /// действующие артефакты сбоя, вид 30, с учётом усиления); `Σd = d +` по прочим надетым `1` за `Decelerate` и `n` за
    /// осколочное; `k = d / max(Σd, 1) · remap(Σd; 1, 3; 1, 2)`.
    fn decelerate_k(&self, others: &[&GearItem], class: u8, tags: u8) -> f64 {
        let weights = &self.v.w.rules.balance.judgement;
        let n = (self.v.w.active_artifacts(self.s, 30)
            * (1 + usize::from(self.v.w.art_amplified(self.s, 30)))) as f64;
        let one = |c: u8, t: u8| {
            (if t & DECELERATE != 0 { 1.0 } else { 0.0 }) + if c == 10 { n } else { 0.0 }
        };
        let d = one(class, tags);
        let sum = d + others
            .iter()
            .filter_map(|w| self.gun(w))
            .map(|x| one(x.1, x.2))
            .sum::<f64>();
        d / sum.max(1.0) * lerp_clamped(sum, 1.0, 1.0, weights.stacks, weights.slow)
    }

    /// Сканерный фактор `СФ` орудия: по силе надетого сканера с суммой бонуса против защиты галактики; без
    /// сканера, радара или сканерных меток у орудия — 0.
    fn scan_factor(&self, it: &GearItem, eq: &[GearItem], skip: Option<usize>, radar: i32) -> f64 {
        let weights = &self.v.w.rules.balance.judgement;
        let v = self.v;
        let scanner = eq
            .iter()
            .enumerate()
            .find(|(i, x)| Some(*i) != skip && x.kind == SCANNER && x.installed)
            .map(|(_, x)| x);
        match scanner {
            Some(sc) if radar > 0 && self.scan_tagged(it) => {
                let power = self.scanner_power(sc, self.scan_bonus(eq, skip), true);
                // Защита галактики здесь — уровня `Т`, а не `min(Т + 1, 8)`, как в уроне.
                let def = rd(100.0 * level_value(v, "DefGenerator.mDef", v.tech.max(1))) as f64;
                lerp_clamped(
                    power - def + 1.0,
                    -weights.scan_low,
                    weights.scan_low_weight,
                    weights.scan_high,
                    weights.scan_high_weight,
                )
            }
            _ => 0.0,
        }
    }

    /// Оценка урона орудия `it` от урона `dmg`: множители меток, добавки (при `additions`), множитель
    /// вида выстрела и шум. «Другие» орудия — надетые без снятого со слота `skip`. Без добавок цепочку берёт
    /// синергия особого модуля (п. 7).
    fn damage_value(
        &self,
        it: &GearItem,
        eq: &[GearItem],
        skip: Option<usize>,
        radar: i32,
        dmg: f64,
        additions: bool,
    ) -> f64 {
        let impact = &self.v.w.rules.balance.impact_value;
        let Some((shot, class, tags)) = self.gun(it) else {
            return 0.0;
        };
        let v = self.v;
        let others: Vec<&GearItem> = eq
            .iter()
            .enumerate()
            .filter(|(i, w)| Some(*i) != skip && is_weapon(w.kind) && w.installed)
            .map(|(_, w)| w)
            .collect();
        let tag_count = |t: u8| {
            others
                .iter()
                .filter(|w| self.gun(w).is_some_and(|x| x.2 & t != 0))
                .count() as f64
        };
        let shots_sum: f64 = others
            .iter()
            .filter_map(|w| weapon_of(v.w, w))
            .map(|x| x.0.shots())
            .sum();
        let dal = self.reach(it);
        // Начальный множитель артефактов `Ар` по меткам вида орудия, у всех видов кораблей.
        let mut ou = single(dmg * single(self.art_damage(eq, skip, class)));
        let speed_k = f64::from(self.s.ai.enemy_speed).max(impact.enemy_min) * self.hull_w
            / (impact.hull * (self.own_speed * impact.own).max(impact.own_min));
        let custom = v.w.custom_of(it);
        let extra = match custom {
            Some(c) => c.radius2,
            None => one(v, &format!("Weapon.{}.SecondaryDamageRadius", it.kind - 49)),
        };
        let attacks = custom.map_or(1.0, |_| crate::combat::weapon_attacks(v.w, it) as f64);
        if self.who.is_station() {
            let tag = |name: &str| self.mod_tags(it).any(|m| m.contains(name));
            let sf = self.scan_factor(it, eq, skip, radar);
            let mark = |name: &str| if tag(name) { sf } else { 0.0 };
            let st = (1.0 + impact.station_scan * mark("ScanBonus"))
                * (1.0 + impact.station_scan * mark("BonusToDamaged"))
                - 1.0;
            let blocks = mark("BlockWeapon") + mark("BlockDroid");
            let ou = station_damage(
                v.w,
                impact,
                &others,
                shot,
                tags,
                ou,
                (extra, f64::from(it.range)),
                (st, blocks),
                additions,
                shots_sum,
                tag_count,
            );
            return ou * attacks;
        }
        match self.who {
            // Рейнджер — своя оценка по карьере `к`: рейнджер 704 `regress_menu_A` 311 берёт орудие с «Джавитором» —
            // BlockDroid даёт `+5·СФ` до `Round`.
            Who::Ranger(k) => {
                let tag = |name: &str| self.mod_tags(it).any(|m| m.contains(name));
                let sf = self.scan_factor(it, eq, skip, radar);
                let (trader, pirate, warrior) = (k == 0, k == 1, k == 2);
                let on = |b: bool| if b { 1.0 } else { 0.0 };
                if tags & DRAIN != 0 {
                    ou = single(ou * 1.5);
                }
                if tags & SHOCK != 0 {
                    ou = single(ou * (1.15 + 0.07 * tag_count(SHOCK) - 0.05 * on(warrior)));
                }
                if tags & ACID != 0 {
                    ou = single(ou * (1.25 - 0.05 * on(warrior)));
                }
                if tags & MAGNETIC != 0 {
                    ou = single(ou * (1.25 - 0.05 * on(warrior)));
                }
                if trader && tags & DESTRUCT != 0 {
                    ou = single(ou * 1.05);
                }
                if tag("ReduceEngine") {
                    ou = single(ou * (1.0 + sf * (0.1 + 0.1 * on(trader))));
                }
                let st = (if tag("ScanBonus") {
                    1.0 + 0.1 * sf
                } else {
                    1.0
                }) * (if tag("BonusToDamaged") {
                    1.0 + 0.1 * sf
                } else {
                    1.0
                }) - 1.0;
                if additions {
                    if pirate && tags & DECELERATE != 0 {
                        ou += 2.0;
                    }
                    if trader && tags & DESTRUCT != 0 {
                        ou += 1.0;
                    }
                    ou += tag_count(ACID) * shot.shots();
                    if tags & ACID != 0 {
                        ou += 3.0 * (1.0 + shots_sum);
                    }
                    for (name, add) in [
                        ("MoreDrop", 5.0 + 5.0 * on(pirate)),
                        ("DropCargo", 5.0 + 5.0 * on(pirate)),
                        ("ReduceEngine", 1.0 + on(trader)),
                        ("BlockWeapon", 5.0 + 5.0 * on(trader)),
                        ("BlockDroid", 5.0),
                    ] {
                        if tag(name) {
                            ou += add * sf;
                        }
                    }
                }
                let r = extra / 100.0;
                let (rocket, splash, area) = match k {
                    0 => (1.2, 0.1, 0.16),
                    1 => (0.6, 0.2, 0.16),
                    _ => (0.8, 1.0, 1.3),
                };
                let torpedo = [0.2, 0.1, 0.5][usize::from(k.min(2))];
                ou *= match shot {
                    Shot::Normal => 1.0 + st,
                    Shot::Rocket(n) => rocket * f64::from(n) * (1.0 + st),
                    Shot::Missile(n) => (rocket + torpedo * r + st) * f64::from(n),
                    Shot::Torpedo => 1.0 + torpedo * r + st,
                    Shot::Chain(n) => (1.1 + 0.2 * f64::from(n - 1)) * (1.0 + st),
                    Shot::Splash => 1.0 + splash * r * speed_k + st,
                    Shot::Exploder if warrior => 1.0 + 0.1 * r * speed_k + st,
                    Shot::Exploder => 1.0 + st,
                    Shot::Area => 1.0 + area * dal / 100.0 * speed_k + st,
                };
            }
            // Дрон и доминатор — базовая версия.
            Who::Drone | Who::Dominator => {
                let tag = |name: &str| self.mod_tags(it).any(|m| m.contains(name));
                let sf = self.scan_factor(it, eq, skip, radar);
                let mark = |name: &str| if tag(name) { sf } else { 0.0 };
                let on = |t: u8| tags & t != 0;
                let shock = impact.base_shock + impact.base_shock_extra * tag_count(SHOCK);
                for (tagged, k) in [
                    (on(DESTRUCT), impact.base_destruct),
                    (on(DRAIN), impact.base_drain),
                    (on(SHOCK), shock),
                    (on(ACID), impact.base_acid),
                    (on(MAGNETIC), impact.base_magnetic),
                ] {
                    if tagged {
                        ou = single(ou * k);
                    }
                }
                let st = (1.0 + impact.base_scan * mark("ScanBonus"))
                    * (1.0 + impact.base_scan * mark("BonusToDamaged"))
                    * (1.0 + impact.base_scan_slow * mark("ReduceEngine"))
                    - 1.0;
                if additions {
                    if on(DESTRUCT) {
                        ou += impact.base_destruct_extra;
                    }
                    if on(DECELERATE) {
                        ou += impact.base_decelerate;
                    }
                    // Артефакт сбоев (вид 30) — осколочному; усиленный или не один — вдвое.
                    let arts = v.w.active_artifacts(self.s, 30);
                    if class == 10 && arts > 0 {
                        let twice = arts > 1 || v.w.amplifies(it, 30);
                        ou += impact.base_decelerate_art * if twice { 2.0 } else { 1.0 };
                    }
                    ou += tag_count(ACID) * shot.shots();
                    if on(ACID) {
                        ou += impact.base_acid_extra * (1.0 + shots_sum);
                    }
                    for name in ["MoreDrop", "DropCargo", "BlockWeapon", "BlockDroid"] {
                        ou += impact.base_extra * mark(name);
                    }
                    ou += impact.base_slow_extra * mark("ReduceEngine");
                }
                let r = extra / 100.0;
                let torpedo = impact.base_torpedo * r;
                ou *= match shot {
                    Shot::Normal => 1.0 + st,
                    Shot::Rocket(n) => f64::from(n) * (1.0 + st),
                    Shot::Missile(n) => (1.0 + torpedo + st) * f64::from(n),
                    Shot::Torpedo => 1.0 + torpedo + st,
                    Shot::Chain(n) => {
                        (impact.base_chain + impact.base_chain_extra * f64::from(n - 1))
                            * (1.0 + st)
                    }
                    Shot::Splash => 1.0 + impact.base_splash * r * speed_k + st,
                    Shot::Exploder => 1.0 + impact.base_explosion * r * speed_k + st,
                    Shot::Area => 1.0 + impact.base_area * dal / 100.0 * speed_k + st,
                };
            }
            // Станция посчитана выше.
            Who::Trader(_) | Who::Station(_) => {
                let sf = self.scan_factor(it, eq, skip, radar);
                let tag = |name: &str| sf != 0.0 && self.mod_tags(it).any(|m| m.contains(name));
                let mut scan = 1.0;
                for name in ["ScanBonus", "BonusToDamaged", "ReduceEngine"] {
                    if tag(name) {
                        scan *= 1.0 + impact.trade_scan * sf;
                    }
                }
                if tags & DESTRUCT != 0 {
                    ou *= impact.trade_destruct;
                }
                if tags & DRAIN != 0 {
                    ou *= impact.trade_drain;
                }
                if tags & SHOCK != 0 {
                    ou *= impact.trade_shock + impact.trade_shock_extra * tag_count(SHOCK);
                }
                if additions {
                    // Кислотные надетые прибавляют любому орудию, своя кислота — ещё.
                    ou += tag_count(ACID) * shot.shots();
                    if tags & ACID != 0 {
                        ou += impact.trade_acid * (1.0 + shots_sum);
                    }
                    for name in ["ReduceEngine", "BlockWeapon"] {
                        if tag(name) {
                            ou += impact.trade_extra * sf;
                        }
                    }
                }
                let status = scan - 1.0;
                ou *= match shot {
                    Shot::Normal | Shot::Exploder => scan,
                    Shot::Rocket(n) => f64::from(n) * scan,
                    Shot::Missile(n) => {
                        (1.0 + extra * impact.trade_torpedo / 100.0 + status) * f64::from(n)
                    }
                    Shot::Splash => 1.0 + extra * impact.trade_splash / 100.0 * speed_k + status,
                    Shot::Torpedo => 1.0 + extra * impact.trade_torpedo / 100.0 + status,
                    Shot::Chain(n) => {
                        (impact.trade_chain + f64::from(n - 1) * impact.trade_chain_extra) * scan
                    }
                    Shot::Area => 1.0 + dal * impact.trade_area / 100.0 * speed_k + status,
                };
            }
            Who::Warrior(flag) => {
                let tag = |name: &str| self.mod_tags(it).any(|m| m.contains(name));
                let sf = self.scan_factor(it, eq, skip, radar);
                let st = (if tag("ScanBonus") {
                    1.0 + impact.military_scan * sf
                } else {
                    1.0
                }) * (if tag("BonusToDamaged") {
                    1.0 + impact.military_scan * sf
                } else {
                    1.0
                }) - 1.0;
                if tags & DRAIN != 0 {
                    ou *= if flag {
                        impact.flag_drain
                    } else {
                        impact.military_drain
                    };
                }
                if tags & SHOCK != 0 {
                    ou *= impact.military_shock + impact.military_shock_extra * tag_count(SHOCK);
                }
                if tags & ACID != 0 {
                    ou *= impact.military_acid;
                }
                for name in ["BlockWeapon", "BlockDroid"] {
                    if additions && tag(name) {
                        ou += impact.military_extra * sf;
                    }
                }
                if additions {
                    ou += tag_count(ACID) * shot.shots();
                    if tags & ACID != 0 {
                        ou += impact.military_acid_extra * (1.0 + shots_sum);
                    }
                }
                ou *= match shot {
                    Shot::Normal => 1.0 + st,
                    Shot::Rocket(n) => impact.military_rocket * f64::from(n) * (1.0 + st),
                    Shot::Missile(n) => {
                        (impact.military_rocket + extra / 100.0 + st) * f64::from(n)
                    }
                    Shot::Splash => 1.0 + impact.military_splash * extra / 100.0 * speed_k + st,
                    Shot::Torpedo => 1.0 + extra / 100.0 + st,
                    Shot::Chain(n) => {
                        (impact.military_chain + impact.military_chain_extra * f64::from(n - 1))
                            * (1.0 + st)
                    }
                    Shot::Exploder => {
                        1.0 + impact.military_explosion * extra / 100.0 * speed_k + st
                    }
                    Shot::Area => 1.0 + impact.military_area * dal / 100.0 * speed_k + st,
                };
            }
            Who::Pirate(t) => {
                let tag = |name: &str| self.mod_tags(it).any(|m| m.contains(name));
                let sf = self.scan_factor(it, eq, skip, radar);
                let scan_k = (if tag("ScanBonus") {
                    1.0 + impact.pirate_scan * sf
                } else {
                    1.0
                }) * (if tag("BonusToDamaged") {
                    1.0 + impact.pirate_extra * sf
                } else {
                    1.0
                }) - 1.0;
                // «Замедление» `з`: 1 у «Destruct», с меткой ReduceEngine — `1 + 2·з`; множитель — `1 + 0,1·з` у типа 2,
                // `1 + 0,5·з` у типа 3, `1 + 0,05·з` у прочих; то же `з` умножает добавку замедления.
                let mut slow = if tags & DESTRUCT != 0 { 1.0 } else { 0.0 };
                if tag("ReduceEngine") {
                    slow = 1.0 + impact.pirate_slow * slow;
                }
                if tags & DRAIN != 0 {
                    ou *= if t == 1 {
                        impact.pirate_drain_b
                    } else {
                        impact.pirate_drain
                    };
                }
                if tags & SHOCK != 0 {
                    let n = tag_count(SHOCK);
                    ou *= if t == 2 {
                        impact.pirate_shock_c + impact.pirate_shock_extra_c * n
                    } else {
                        impact.pirate_shock + impact.pirate_shock_extra * n
                    };
                }
                if tags & MAGNETIC != 0 {
                    ou *= [
                        impact.magnetic_type0,
                        impact.magnetic_type1,
                        impact.magnetic_type2,
                        impact.magnetic_type3,
                    ][usize::from(t)];
                }
                ou *= 1.0
                    + ([
                        impact.slow_type0,
                        impact.slow_type1,
                        impact.slow_type2,
                        impact.slow_type3,
                    ][usize::from(t)]
                        - 1.0)
                        * slow;
                // Пират типа 3 ценит сам выстрел: урон заменяется средним с 300.
                if t == 3 {
                    ou = (impact.pirate_base + ou) / 2.0;
                }
                // Добавки «сбои» и «замедление» — «тип 2 / тип 3 / прочие»: сбои `5·k / 50·k / 10·k` при `k > 0,01`, замедление `2·з / 10·з / 1·з`.
                let k = self.decelerate_k(&others, class, tags);
                if additions && k > impact.pirate_slow_min {
                    ou += [
                        impact.bonus_type0,
                        impact.bonus_type1,
                        impact.bonus_type2,
                        impact.bonus_type3,
                    ][usize::from(t)]
                        * k;
                }
                if additions {
                    ou += [
                        impact.effect_type0,
                        impact.effect_type1,
                        impact.effect_type2,
                        impact.effect_type3,
                    ][usize::from(t)]
                        * slow;
                }
                // Кислота: при добавках всегда `+ кислотных надетых · выстрелы`; у кислотного орудия ещё
                // `(1 + Σ выстрелов надетых) · 5` у типа 1, `· 3` у прочих.
                if additions {
                    ou += tag_count(ACID) * shot.shots();
                    if tags & ACID != 0 {
                        ou += (1.0 + shots_sum)
                            * if t == 1 {
                                impact.pirate_acid_b
                            } else {
                                impact.pirate_acid
                            };
                    }
                }
                for (name, add) in [
                    ("MoreDrop", impact.more_drop),
                    ("DropCargo", impact.cargo),
                    ("BlockWeapon", impact.block_weapon),
                    ("BlockDroid", impact.block_droid),
                ] {
                    if additions && tag(name) {
                        ou += add * sf;
                    }
                }
                ou *= match shot {
                    Shot::Normal => 1.0 + scan_k,
                    Shot::Rocket(n) => impact.pirate_rocket * f64::from(n) * (1.0 + scan_k),
                    Shot::Missile(n) => {
                        (impact.pirate_rocket + extra * impact.pirate_torpedo / 100.0 + scan_k)
                            * f64::from(n)
                    }
                    Shot::Splash => 1.0 + extra * impact.pirate_splash / 100.0 * speed_k + scan_k,
                    Shot::Torpedo => 1.0 + extra * impact.pirate_torpedo / 100.0 + scan_k,
                    Shot::Chain(n) => {
                        (impact.pirate_chain + f64::from(n - 1) * impact.pirate_chain_extra)
                            * (1.0 + scan_k)
                    }
                    Shot::Exploder => 1.0 + scan_k,
                    Shot::Area => 1.0 + dal * impact.pirate_area / 100.0 * speed_k + scan_k,
                };
                // В конце: тип 3, у орудия «выводящие» метки и ни у одного надетого нет ни одной из них
                // (другая выводящая не мешает) — ×4; иначе ракетное (класс `Missile`) — ×1,2, у пирата любого типа.
                let disable = tags & (DECELERATE | DESTRUCT | MAGNETIC);
                let alone = !others
                    .iter()
                    .any(|w| self.gun(w).is_some_and(|x| x.2 & disable != 0));
                if t == 3 && disable != 0 && alone {
                    ou *= impact.disable;
                } else if class == 11 {
                    ou *= impact.missile;
                }
            }
        }
        ou *= attacks;
        // Соль шума — «хэш» описания: у обычного `171 · вид`, у своего — сумма имени.
        let salt = self
            .seed
            .wrapping_add(custom.map_or(171 * u32::from(it.kind), |c| c.hash));
        // Шум — тоже в `f32`.
        single(single(single(ou) * 0.01) * f64::from(100 + si(-impact.noise, impact.noise, salt)))
    }

    /// Наибольший урон орудия с бонусом класса урона корабля: `max(мин, max(макс, мин) + Σ)`.
    /// `Σ` — сумма бонуса класса по кораблю без орудий (их бонус класса вшит в урон); у ракет и снарядов-ракет бонус
    /// класса обычного микромодуля орудия вынут из урона в `Σ`, и `Σ` делится на число выстрелов с округлением вверх;
    /// бонусы класса дополнительных модулей орудия прибавляются всегда.
    fn top_damage(&self, it: &GearItem, shot: Shot, class: u8) -> f64 {
        top_damage_of(self.v.w, self.s, it, shot, class)
    }

    /// Эффективность орудия.
    fn weapon_eff(&self, it: &GearItem, eq: &[GearItem], skip: Option<usize>, radar: i32) -> f64 {
        let shop_rates = &self.v.w.rules.balance.purchase;
        let impact = &self.v.w.rules.balance.impact_value;
        let Some((shot, class, tags)) = self.gun(it) else {
            return 0.0;
        };
        let v = self.v;
        let others: Vec<&GearItem> = eq
            .iter()
            .enumerate()
            .filter(|(i, w)| Some(*i) != skip && is_weapon(w.kind) && w.installed)
            .map(|(_, w)| w)
            .collect();
        let dal = self.reach(it);
        // Урон против защиты галактики.
        let t = f64::from(v.tech.max(1));
        let t1 = (v.tech + 1).min(8);
        // Вся цепочка — в `f32` по действиям.
        let u = single(
            1.0 - single(
                lerp32(t, 1.0, impact.shield_start, 8.0, impact.shield_end)
                    * single(level_value(v, "DefGenerator.mDef", t1)),
            ),
        );
        let armor =
            single(lerp32(t, 1.0, impact.armor_start, 8.0, impact.armor_end) * galaxy_alloy(v, t1));
        let (u, armor) = if tags & UNDEFENDABLE != 0 {
            (1.0, 0.0)
        } else {
            (u, armor)
        };
        let top = self.top_damage(it, shot, class);
        // Все `Round` в `Э_п` — банкирские.
        let mx = rd(single(single(top * u) - armor)).max(1);
        let mn = if tags & NO_DELTA != 0 {
            mx
        } else {
            rd(single(single(f64::from(it.dmg_min) * u) - armor)).max(1)
        };
        let dmg = lerp32(
            self.acc,
            0.0,
            ((shop_rates.damage_weight * mn + mx) / (shop_rates.damage_weight + 1)) as f64,
            6.0,
            ((mn + shop_rates.damage_weight * mx) / (shop_rates.damage_weight + 1)) as f64,
        );
        let ou = self.damage_value(it, eq, skip, radar, dmg, true);
        // Эффективность: класс урона, дальность, середина с наименьшей дальностью надетых. Наименьшая — вместе с
        // оцениваемым орудием.
        let min_other = others.iter().map(|w| self.reach(w)).fold(dal, f64::min);
        let has_radar = radar > 0;
        let mut eo = self.op(class, rd(ou) as f64, has_radar)
            * (1.0 + self.op(12, rd(dal) as f64, has_radar) * impact.range_factor)
            + self.op(12, rd((dal + min_other) / 2.0) as f64, has_radar) * impact.range_add;
        // Ёмкость боезапаса — только на планете и у станции.
        if shot.ammo() && (self.s.planet.is_some() || self.s.docked.is_some()) {
            let a = f64::from(it.ammo.map_or(0, |a| a.1));
            eo *= lerp_clamped(a, impact.ammo_pivot, 0.0, 100.0, impact.ammo_weight)
                + lerp_clamped(a, 0.0, 0.0, impact.ammo_pivot, impact.ammo_weight);
        }
        eo
    }

    /// Оценка `О(предмет, режим, Э)` для не-корпуса: режим 4 — цена, 3 — остаточная цена
    /// (`res`), 2 — без цены.
    fn score(&self, it: &GearItem, mode: u8, e: f64, res: i64) -> f64 {
        let weights = &self.v.w.rules.balance.judgement;
        // Станция — оценка без цены: `О = Э` в любом режиме.
        if self.who.is_station() {
            return e;
        }
        // Шум множителей: `0,01·(100 + Si(−A, A, соль))` по номеру и зерну
        // корабля — `Мд` `Id + Seed`, `Мэ` `Seed + 3·Id`, `Мв` `Seed + 5·Id`; `A` — 15 у торговца, 25 у пирата, 20 у
        // рейнджера, 10 у воина. (Прежде он был выключен: по номеру предмета он портил выбор.)
        let a = match self.who {
            Who::Trader(_) => weights.trader_score,
            Who::Pirate(_) => weights.pirate_score,
            Who::Ranger(_) => weights.ranger_score,
            Who::Warrior(_) => weights.warrior_score,
            Who::Drone | Who::Dominator | Who::Station(_) => 0,
        };
        let (id, sd) = (self.s.id, self.seed);
        let nz = |x: f64, salt: u32| x * 0.01 * f64::from(100 + si(-a, a, salt));
        let md = nz(self.md, id.wrapping_add(sd));
        let mut me = nz(self.me, sd.wrapping_add(id.wrapping_mul(3)));
        // Режим 0: цена, вес и член хрупкости обнуляются, владелец не
        // влияет — `О = Э · Мэ`.
        if mode == 0 {
            return e
                * me
                * if self.who == Who::Warrior(true) {
                    weights.flagship
                } else {
                    1.0
                };
        }
        if matches!(self.who, Who::Trader(2) | Who::Warrior(_))
            && i32::from(it.owner) == self.s.owner
        {
            me *= weights.domestic;
        }
        // Флагман: `Мэ` ×2 после шума.
        if self.who == Who::Warrior(true) {
            me *= weights.flagship;
        }
        let mv = nz(self.mv, sd.wrapping_add(id.wrapping_mul(5)));
        // Множитель хрупкости `Мх`: вдвое меньше для бака, радара, сканера, а у торговца — и для захвата.
        let (mut mx, light) = match self.who {
            Who::Trader(sub) => (
                [
                    weights.transport_wear,
                    weights.liner_wear,
                    weights.diplomat_wear,
                ][usize::from(sub)],
                matches!(it.kind, TANK | RADAR | SCANNER | HOOK),
            ),
            Who::Pirate(t) => (
                [
                    weights.pirate_wear_a,
                    weights.pirate_wear_b,
                    weights.pirate_wear_c,
                    weights.pirate_wear_d,
                ][usize::from(t)],
                matches!(it.kind, TANK | RADAR | SCANNER),
            ),
            Who::Ranger(pref) => (
                [
                    weights.ranger_wear_a,
                    weights.ranger_wear_b,
                    weights.ranger_wear_c,
                ][usize::from(pref)],
                matches!(it.kind, TANK | RADAR | SCANNER),
            ),
            Who::Warrior(_) => (weights.warrior_wear, matches!(it.kind, TANK | RADAR | HOOK)),
            Who::Dominator => (1.0, matches!(it.kind, TANK | RADAR | SCANNER)),
            Who::Drone | Who::Station(_) => (1.0, false),
        };
        if light {
            mx *= weights.light;
        }
        let frag = self.v.w.item_fragility(it);
        let price = match mode {
            4 => f64::from(it.price),
            3 => res as f64,
            1 => -f64::from(it.price),
            _ => 0.0,
        };
        // Рейнджер при режимах 3 и 4: `Мд · remap(Ч, 0, 1, 0,2, 1)`.
        let md = if matches!(self.who, Who::Ranger(_)) && matches!(mode, 3 | 4) {
            md * lerp_clamped(self.sense.get(), 0.0, weights.sensitivity, 1.0, 1.0)
        } else {
            md
        };
        // Корпус: `(вес·Мк / max(0,01, Ф) + Э)·Мэ + вес·Мв − Цена·0,25·Мд`, `Ф` — хрупкость корпуса по трём классам
        // урона с множителем серии.
        if it.kind == HULL {
            let mk = match self.who {
                Who::Trader(sub) => [
                    weights.transport_hull,
                    weights.liner_hull,
                    weights.diplomat_hull,
                ][usize::from(sub)],
                Who::Pirate(t) => [
                    weights.pirate_hull_a,
                    weights.pirate_hull_b,
                    weights.pirate_hull_c,
                    weights.pirate_hull_d,
                ][usize::from(t)],
                Who::Ranger(pref) => [
                    weights.ranger_hull_a,
                    weights.ranger_hull_b,
                    weights.ranger_hull_c,
                ][usize::from(pref)],
                Who::Dominator => weights.dominator_hull,
                Who::Warrior(_) | Who::Drone | Who::Station(_) => weights.hull_default,
            };
            let f = power::fragility(self.v.w, it);
            let w = f64::from(it.size);
            return (w * mk / f.max(0.01) + e) * me + w * mv - price * weights.hull_price * md;
        }
        e * me * (1.0 + (weights.durability - frag) * mx) - f64::from(it.size) * mv - price * md
    }
}

/// Выгода микромодуля на предмете `k`: оценка `О` предмета в режиме 1 с модулем (`with`) минус без него; снаряжение для оценки — с этим предметом на месте `k`.
/// `None` — корабль оценить нечем (нет корпуса).
pub(crate) fn module_gain(v: &View, s: &Ship, k: usize, with: &GearItem) -> Option<f64> {
    let smooth = Smooth {
        eff: s.ai.smooth[0],
        wealth: s.ai.wealth,
        money_share: s.ai.smooth[1],
        free_share: s.ai.smooth[2],
        price_sense: s.ai.smooth[3],
    };
    let j = Judge::new(v, s, &smooth)?;
    let o = |eq: &[GearItem]| j.score(&eq[k], 1, j.eff(&eq[k], eq, None), 0);
    let mut eq = s.gear.equipment.clone();
    let before = o(&eq);
    eq[k] = with.clone();
    Some(o(&eq) - before)
}

/// Правило (г) «стоит брать»: лежащий предмет `it`, годный (не сломан, годен по
/// технологии), лучше надетого по оценке `О` режима 1 с гладкими показателями из сейва. Виды
/// 43…49 — есть надетый того же вида (корпус не в счёт), у которого `вес + свободное > вес нового`, и оценка нового
/// выше; орудия — `Σ вес надетых орудий + свободное ≥ вес нового` и оценка нового за единицу веса выше суммы оценок
/// надетых орудий на их суммарный вес (сумма оценок копится в `f32`).
pub(crate) fn better_than_worn(v: &View, s: &Ship, it: &GearItem, free: i32) -> bool {
    let weapon = is_weapon(it.kind);
    if !(weapon || (43..=49).contains(&it.kind)) || it.broken || !v.w.usable_by_tech(s, it) {
        return false;
    }
    let smooth = Smooth {
        eff: s.ai.smooth[0],
        wealth: s.ai.wealth,
        money_share: s.ai.smooth[1],
        free_share: s.ai.smooth[2],
        price_sense: s.ai.smooth[3],
    };
    let Some(j) = Judge::new(v, s, &smooth) else {
        return false;
    };
    let eq = &s.gear.equipment;
    let o = |x: &GearItem| j.score(x, 1, j.eff(x, eq, None), 0);
    if weapon {
        let worn = eq.iter().filter(|w| is_weapon(w.kind) && w.installed);
        let w_sum: i32 = worn.clone().map(|w| w.size).sum();
        if w_sum + free < it.size {
            return false;
        }
        let o_sum = worn.fold(0f32, |a, w| a + o(w) as f32);
        o(it) / f64::from(it.size.max(1)) > f64::from(o_sum) / f64::from(w_sum.max(1))
    } else {
        let new = o(it);
        eq.iter().any(|e| {
            e.kind != HULL
                && e.installed
                && e.kind == it.kind
                && e.size + free > it.size
                && new > o(e)
        })
    }
}

/// Защищённый предмет: запрет выброса или именованная привязка к скрипту.
pub(crate) fn protected(w: &World, it: &GearItem) -> bool {
    it.no_drop || script_link(w, it) == Some(true)
}

/// Привязка предмета к скрипту: именованная — `true`, безымянная — `false`, нет — `None`. Перегруженный корабль оставляет надетым и безымянно привязанный, защищённым ([`protected`]) предмет делает только имя.
pub(crate) fn script_link(w: &World, it: &GearItem) -> Option<bool> {
    let mut items = w.ai.scripts.scripts.iter().flat_map(|r| &r.items);
    let link = items.find(|l| it.id != 0 && l.id == it.id)?;
    Some(!link.name.is_empty())
}

/// Раскладка «надеть лучшее» корабля ИИ, снаряжение:
/// оценка `О` с гладкими показателями корабля и свободным местом с начала шага; режим 3, если корабль
/// пристыкован (планета или станция) или перегружен, иначе 0; у орудий — 3 только пристыкованному. Орудия снимаются
/// все и надеваются по одному (все по порядку трюма, если их меньше мест; иначе на каждое место «лучшее свободное»:
/// защищённое впереди, вес ≤ 0,25 корпуса, `О` строго больше); затем виды 43…49 по порядку — лучший годный предмет
/// вида; затем артефакты ([`arrange_artifacts`]). Тяг нет.
/// `true` — снаряжение или артефакты изменились.
///
/// События скриптов 45 и 44 — на каждое «снять» и «надеть»: действия дописываются в
/// `ShipAi::wear_log`, события шлёт тот, кто заносит корабль в мир (`World::wear_replay`).
pub(crate) fn arrange(v: &View, s: &mut Ship) -> bool {
    let Some((eq, arts, log)) = arranged_gear(v, s) else {
        return false;
    };
    let mut log = log;
    s.ai.wear_log.append(&mut log);
    let changed = eq != s.gear.equipment || arts != s.gear.artifacts;
    s.gear.equipment = eq;
    s.gear.artifacts = arts;
    changed
}

/// Оценки используют исходный корабль до конца расчёта, меняются только два списка.
fn arranged_gear(v: &View, s: &Ship) -> Option<(Vec<GearItem>, Vec<GearItem>, WearLog)> {
    let mut eq = s.gear.equipment.clone();
    let mut arts = s.gear.artifacts.clone();
    let log = arrange_in(v, s, &mut eq, &mut arts)?;
    Some((eq, arts, log))
}

pub(crate) use crate::act_places::WearLog;

/// Меняются только признаки установки. До первого изменения оба среза —
/// копии снаряжения s. Оценки читают исходный корабль, как при покупке. Итог — действия «снять» и «надеть», пусто, если кодов этих событий нет.
pub(crate) fn arrange_in(
    v: &View,
    s: &Ship,
    eq: &mut [GearItem],
    arts: &mut [GearItem],
) -> Option<WearLog> {
    let hull = v.hull(s)?;
    let base = s;
    let smooth = Smooth {
        eff: base.ai.smooth[0],
        wealth: base.ai.wealth,
        money_share: base.ai.smooth[1],
        free_share: base.ai.smooth[2],
        price_sense: base.ai.smooth[3],
    };
    let j = Judge::new(v, base, &smooth)?;
    let trade = skill(v, base, 3);
    let docked = base.planet.is_some() || base.docked.is_some();
    let used: i32 = base
        .gear
        .equipment
        .iter()
        .filter(|i| i.kind != HULL)
        .chain(base.gear.artifacts.iter())
        .map(|i| i.size)
        .sum();
    let free = i64::from(hull.size - used) - i64::from(base.gear.cargo);
    let mode = if docked || free < 0 { 3 } else { 0 };
    let wmode = if docked { 3 } else { 0 };
    let o = |it: &GearItem, eq: &[GearItem], m: u8| {
        j.score(
            it,
            m,
            j.eff(it, eq, None),
            residual_with(&v.w.rules.balance.factors, it, trade),
        )
    };
    let guarded = |i: &GearItem| protected(v.w, i);
    let slots = v.w.slot_counts(base);
    let hull_w = f64::from(hull.size);
    let logged = v.w.wear_codes();
    let mut log = if logged {
        crate::act_places::strip_actions(eq).into()
    } else {
        WearLog::new()
    };
    let mut note = |id: u32, on: bool| {
        if logged {
            log.push((id, on));
        }
    };
    // Орудия.
    let ws: Vec<usize> = (0..eq.len()).filter(|&i| is_weapon(eq[i].kind)).collect();
    for &i in &ws {
        eq[i].installed = false;
    }
    let m = usize::from(slots.weapons);
    // Если мест хватает ровно, каждое орудие в итоге будет установлено, и оценка нужна лишь для выбора из лишних, тяг у неё
    // нет. Порядок «лучшее — в первое гнездо» до боя не доживает: раскладка кончается полным пересчётом, а он
    // раздаёт гнёзда заново по порядку списка, и бой берёт порядок списка.
    if ws.len() <= m {
        for &i in &ws {
            eq[i].installed = true;
            note(eq[i].id, true);
        }
    } else {
        let mut left = ws;
        for _ in 0..m {
            let mut best: Option<(usize, f64)> = None;
            for k in 0..left.len() {
                let n = &eq[left[k]];
                let on = o(n, eq, wmode);
                let Some((b, ob)) = best else {
                    best = Some((k, on));
                    continue;
                };
                let c = &eq[left[b]];
                let take = if guarded(n) && !guarded(c) {
                    true
                } else if guarded(c) && !guarded(n) {
                    false
                } else {
                    f64::from(n.size) <= v.w.rules.balance.purchase.mass * hull_w && on > ob
                };
                if take {
                    best = Some((k, on));
                }
            }
            if let Some((b, _)) = best {
                let i = left.remove(b);
                eq[i].installed = true;
                note(eq[i].id, true);
            }
        }
    }
    // Места 43…49 по порядку: предмет места снимается, надевается лучший годный.
    let hook_must = matches!(j.who, Who::Pirate(_) | Who::Ranger(_));
    // Проверка бака на прыжок: при приказе «прыжок» — расстояние до звезды цели; кандидат пропускается,
    // если у лучшего текущего топлива хватает, а у него нет.
    let jump = (base.order.kind == OrderKind::Jump)
        .then(|| v.w.star_dist(base.star, base.order.obj))
        .flatten()
        .map(|d| d.trunc());
    for kind in TANK..=DEFENSE {
        // Нет мест этого вида — признак снят пересборкой слотов, без события.
        let places = slots.gear[usize::from(kind - TANK)] != 0;
        for it in eq.iter_mut().filter(|i| i.kind == kind) {
            if std::mem::replace(&mut it.installed, false) && places {
                note(it.id, false);
            }
        }
        if !places {
            continue;
        }
        let mut best: Option<(usize, f64)> = None;
        for i in 1..eq.len() {
            let it = &eq[i];
            if it.kind != kind || best.is_some_and(|(b, _)| guarded(&eq[b]) && !guarded(it)) {
                continue;
            }
            if kind == TANK
                && let (Some(d), Some((b, _))) = (jump, best)
                && f64::from(eq[b].fuel) >= d
                && f64::from(it.fuel) < d
            {
                continue;
            }
            let oi = o(it, eq, mode);
            let fit = oi >= 0.0
                || matches!(kind, TANK | ENGINE)
                || (kind == HOOK && hook_must)
                || guarded(it)
                || script_link(v.w, it).is_some()
                || (free >= 0 && mode != 0 && o(it, eq, 0) >= 0.0);
            if !fit {
                continue;
            }
            let better = match best {
                None => true,
                Some((b, ob)) => {
                    oi > ob
                        || (oi == ob && it.size < eq[b].size)
                        || (guarded(it) && !guarded(&eq[b]))
                }
            };
            if better {
                best = Some((i, oi));
            }
        }
        if let Some((i, _)) = best {
            eq[i].installed = true;
            note(eq[i].id, true);
        }
    }
    arrange_artifacts(v, &j, base, eq, trade, arts, &mut note);
    Some(log)
}

/// Раскладка артефактов: все снимаются;
/// мест нет — конец; сначала защищённые видов 8…22, 26…34, 36…41 по порядку списка; затем до 4 кругов по таблице видов с
/// условиями по надетому снаряжению `eq` — на каждой строке, пока есть места, лучший по `О` в режиме 3 (остаточная цена;
/// строго больше, при равенстве — раньше в списке), кроме группы, уже надетой (без правила `DuplicateArts`). Свой
/// артефакт мода (8, 9) идёт строкой вида «считается за вид», группа — [`World::art_group`].
/// Модули не меняют класс урона орудия. `note` — каждое «снять» и «надеть».
///
/// Места орудий, генератора и форсажа в условиях строк — живые, с артефактами, уже надетыми этой раскладкой; число мест
/// артефактов берётся один раз, сразу после снятия всех.
fn arrange_artifacts(
    v: &View,
    j: &Judge,
    base: &Ship,
    eq: &[GearItem],
    trade: i32,
    arts: &mut [GearItem],
    note: &mut dyn FnMut(u32, bool),
) {
    let shop_rates = &v.w.rules.balance.purchase;
    for a in arts.iter_mut() {
        a.installed = false;
        note(a.id, false);
    }
    if arts.is_empty() {
        return;
    }
    // Корабль, каким он стал к этому месту раскладки: по нему — полный счёт мест.
    let mut live = base.clone();
    live.gear.equipment = eq.to_vec();
    live.gear.artifacts = arts.to_vec();
    let places = usize::from(v.w.slot_counts(&live).artifacts);
    if places == 0 {
        return;
    }
    let mut used = 0usize;
    for (i, art) in arts.iter_mut().enumerate() {
        if used >= places {
            break;
        }
        if protected(v.w, art) && matches!(art.kind, 8..=22 | 26..=34 | 36..=41) {
            art.installed = true;
            live.gear.artifacts[i].installed = true;
            note(art.id, true);
            used += 1;
        }
    }
    if used >= places {
        return;
    }
    let on = |k: u8| eq.iter().any(|i| i.installed && i.kind == k);
    let weapons: Vec<(Shot, u8, u8)> = eq
        .iter()
        .filter(|i| i.installed)
        .filter_map(|i| weapon_of(v.w, i))
        .collect();
    let energy = weapons.iter().any(|w| w.1 == 9);
    let splinter = weapons.iter().any(|w| w.1 == 10);
    let missile = weapons.iter().any(|w| w.0.missile());
    let label = base.look.label;
    let not_024 = !matches!(label, LABEL_DOMINATOR | LABEL_TRANSPORT | LABEL_MILITARY);
    // От артефактов слот форсажа не зависит.
    let forsage = forsage_slot(v.w, base);
    let short_jump = eq.iter().any(|i| {
        i.installed
            && i.kind == ENGINE
            && f64::from(i.jump_range()) * shop_rates.jump_bonus < shop_rates.jump_floor
    });
    let rows: [(u8, bool); 26] = [
        (22, true),
        (12, true),
        (10, true),
        (31, true),
        (28, true),
        (40, true),
        (27, energy),
        (29, splinter),
        (41, missile),
        (19, on(DEFENSE)),
        (16, on(DROID)),
        (30, splinter),
        (26, on(DEFENSE) && energy),
        (18, on(HOOK) && not_024),
        (21, not_024),
        (17, true),
        (13, true),
        (14, true),
        (15, true),
        (11, true),
        (39, true),
        // Места орудий и генератора — на этот момент, в самом круге.
        (36, true),
        (37, true),
        (33, true),
        (
            32,
            forsage && matches!(label, LABEL_RANGER | LABEL_PIRATE | LABEL_MILITARY),
        ),
        (34, short_jump),
    ];
    let dup = v.w.rule_on(34);
    let o = |it: &GearItem| {
        j.score(
            it,
            3,
            j.eff(it, eq, None),
            residual_with(&v.w.rules.balance.factors, it, trade),
        )
    };
    for _ in 0..v.w.rules.balance.conduct.art_tries {
        for &(kind, cond) in &rows {
            if !cond || used >= places {
                continue;
            }
            if matches!(kind, 33 | 36 | 37) {
                let c = v.w.slot_counts(&live);
                let conduct = &v.w.rules.balance.conduct;
                let ok = match kind {
                    33 => usize::from(c.weapons) > weapons.len(),
                    36 => c.weapons < conduct.art_one,
                    _ => c.gear[usize::from(DEFENSE - TANK)] > 0 && c.weapons < conduct.art_two,
                };
                if !ok {
                    continue;
                }
            }
            while used < places {
                let mut best: Option<(usize, f64)> = None;
                for (i, a) in arts.iter().enumerate() {
                    if a.installed || v.w.art_arrange_kind(a) != kind {
                        continue;
                    }
                    let g = v.w.art_group(a);
                    if !dup && arts.iter().any(|b| b.installed && v.w.art_group(b) == g) {
                        continue;
                    }
                    let x = o(a);
                    if best.is_none_or(|(_, b)| x > b) {
                        best = Some((i, x));
                    }
                }
                let Some((i, _)) = best else {
                    break;
                };
                arts[i].installed = true;
                live.gear.artifacts[i].installed = true;
                note(arts[i].id, true);
                used += 1;
            }
        }
    }
}

/// Сданная протоплазма и тренировка: новые значения полей корабля.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodesIn {
    pub nodes: u16,
    pub exp: i64,
    pub free_exp: i64,
    pub base_nodes: i32,
    pub skills: [u8; 6],
}

impl NodesIn {
    pub fn of(s: &Ship) -> Self {
        Self {
            nodes: s.ai.nodes,
            exp: s.ai.exp,
            free_exp: s.ai.free_exp,
            base_nodes: s.ai.base_nodes,
            skills: s.ai.skills,
        }
    }

    pub fn apply(&self, s: &mut Ship) {
        s.ai.nodes = self.nodes;
        s.ai.exp = self.exp;
        s.ai.free_exp = self.free_exp;
        s.ai.base_nodes = self.base_nodes;
        s.ai.skills = self.skills;
    }
}

/// Сдача протоплазмы кораблём ИИ вместо продажи: вся протоплазма трюма (с
/// последнего предмета ко второму) — запас узлов `+= m`, общий и свободный опыт `+= m` (флагман военных — `2·m`), у
/// рейнджера базовые узлы `+= m`, стопка удаляется; затем тренировка навыков ([`train_skills`]). Денег и тяг нет. Итог —
/// сданная масса (0 — протоплазмы нет, корабль не тронут).
pub(crate) fn surrender_nodes(v: &View, s: &mut Ship) -> i64 {
    let flag = s.look.label == LABEL_MILITARY && s.ai.sub_kind == 1;
    let mut total = 0i64;
    let mut i = s.gear.equipment.len();
    while i > 1 {
        i -= 1;
        if s.gear.equipment[i].kind != crate::item_look::PROTOPLASM {
            continue;
        }
        let m = i64::from(s.gear.equipment.remove(i).size.max(0));
        s.ai.nodes = s.ai.nodes.saturating_add(m.min(i64::from(u16::MAX)) as u16);
        let e = if flag {
            v.w.rules.balance.purchase.node_reward * m
        } else {
            m
        };
        s.ai.exp += e;
        s.ai.free_exp += e;
        if s.look.label == LABEL_RANGER {
            s.ai.base_nodes = s.ai.base_nodes.saturating_add(m as i32);
        }
        total += m;
    }
    if total > 0 {
        train_skills(v, s);
    }
    total
}

/// Тренировка навыков корабля ИИ: среди навыков с базой < 6 — наибольшая
/// `ОП(22 + s, 1)² / цена следующего уровня` (оценка своего вида корабля, `f32`; строго больше, при равенстве — меньший
/// `s`); свободного опыта на лучший не хватает — стоп (дешёвые не пробуются), иначе +1 уровень. Тяг нет. `true` —
/// что-то выучено.
pub(crate) fn train_skills(v: &View, s: &mut Ship) -> bool {
    let smooth = Smooth {
        eff: s.ai.smooth[0],
        wealth: s.ai.wealth,
        money_share: s.ai.smooth[1],
        free_share: s.ai.smooth[2],
        price_sense: s.ai.smooth[3],
    };
    let mut changed = false;
    for _ in 0..36 {
        let best = {
            let Some(j) = Judge::new(v, s, &smooth) else {
                break;
            };
            let mut best: Option<(usize, f32)> = None;
            for k in 0..6 {
                let b = s.ai.skills[k];
                if b >= 6 {
                    continue;
                }
                let op = j.skill_value(k, 1.0) as f32;
                let price = v.w.skill_price(k, b + 1).max(1) as f32;
                let x = op * op / price;
                if best.is_none_or(|(_, bx)| x > bx) {
                    best = Some((k, x));
                }
            }
            best
        };
        let Some((k, _)) = best else {
            break;
        };
        let price = i64::from(v.w.skill_price(k, s.ai.skills[k] + 1));
        if price > s.ai.free_exp {
            break;
        }
        s.ai.skills[k] += 1;
        s.ai.free_exp -= price;
        changed = true;
    }
    changed
}

/// Корабль `s` только что продал `it`, деньги уже в нём: запись для события 40.
pub(crate) fn note_sale(v: &View, s: &mut Ship, it: &GearItem) {
    let mut log = std::mem::take(&mut s.ai.wear_log);
    log.sold(v.w, s, i64::from(s.ai.money), it);
    s.ai.wear_log = log;
}

pub(crate) fn shed_excess(v: &View, s: &mut Ship) -> Vec<u32> {
    let mut sold = Vec::new();
    let per_weight = |i: &GearItem| f64::from(i.price) / f64::from(i.size.max(1));
    for _ in 0..32 {
        let Some(hull) = v.hull(s).cloned() else {
            break;
        };
        let smooth = Smooth {
            eff: s.ai.smooth[0],
            wealth: s.ai.wealth,
            money_share: s.ai.smooth[1],
            free_share: s.ai.smooth[2],
            price_sense: s.ai.smooth[3],
        };
        let Some((want, who)) = Judge::new(v, s, &smooth).map(|j| (j.want_free, j.who)) else {
            break;
        };
        let held: i32 = s
            .gear
            .equipment
            .iter()
            .filter(|i| i.kind != HULL)
            .chain(s.gear.artifacts.iter())
            .filter(|i| i.installed || protected(v.w, i))
            .map(|i| i.size)
            .sum();
        if want <= i64::from(hull.size - held) {
            break;
        }
        let eq = &s.gear.equipment;
        let weapons_on = eq
            .iter()
            .filter(|i| i.installed && is_weapon(i.kind))
            .count();
        let hooker = matches!(who, Who::Pirate(_) | Who::Ranger(_));
        let hook_slot = v.w.slot_counts(s).gear[usize::from(HOOK - TANK)] > 0;
        let needed = |i: &GearItem| {
            protected(v.w, i)
                || matches!(i.kind, HULL | TANK | ENGINE)
                || (is_weapon(i.kind) && weapons_on <= 1)
                || (i.kind == HOOK && hooker && hook_slot)
        };
        let optional =
            |i: &GearItem| matches!(i.kind, RADAR | SCANNER) || (i.kind == HOOK && !hooker);
        let mut pick: Option<usize> = None;
        for n in 1..eq.len() {
            let it = &eq[n];
            if !it.installed || needed(it) {
                continue;
            }
            pick = match pick {
                Some(c)
                    if !(per_weight(it) < per_weight(&eq[c])
                        || (optional(it) && !optional(&eq[c]))) =>
                {
                    Some(c)
                }
                _ => Some(n),
            };
        }
        let Some(n) = pick else {
            break;
        };
        let trade = skill(v, s, 3);
        let it = s.gear.equipment.remove(n);
        s.ai.money = (i64::from(s.ai.money) + residual_with(&v.w.rules.balance.factors, &it, trade))
            .clamp(0, i64::from(u32::MAX)) as u32;
        sold.push(it.id);
        note_sale(v, s, &it);
        arrange(v, s);
    }
    for _ in 0..32 {
        let Some(hull) = v.hull(s).cloned() else {
            break;
        };
        let smooth = Smooth {
            eff: s.ai.smooth[0],
            wealth: s.ai.wealth,
            money_share: s.ai.smooth[1],
            free_share: s.ai.smooth[2],
            price_sense: s.ai.smooth[3],
        };
        let Some(want) = Judge::new(v, s, &smooth).map(|j| j.want_free) else {
            break;
        };
        let held: i32 = s
            .gear
            .equipment
            .iter()
            .filter(|i| i.kind != HULL)
            .chain(s.gear.artifacts.iter())
            .filter(|i| i.installed || protected(v.w, i))
            .map(|i| i.size)
            .sum();
        if s.gear.artifacts.is_empty() || want <= i64::from(hull.size - held) {
            break;
        }
        let arts = &s.gear.artifacts;
        let mut pick: Option<usize> = None;
        for n in 1..arts.len() {
            if !arts[n].installed || protected(v.w, &arts[n]) {
                continue;
            }
            if pick.is_none_or(|c| per_weight(&arts[n]) < per_weight(&arts[c])) {
                pick = Some(n);
            }
        }
        let Some(n) = pick else {
            break;
        };
        let trade = skill(v, s, 3);
        let it = s.gear.artifacts.remove(n);
        s.ai.money = (i64::from(s.ai.money) + residual_with(&v.w.rules.balance.factors, &it, trade))
            .clamp(0, i64::from(u32::MAX)) as u32;
        sold.push(it.id);
        note_sale(v, s, &it);
        arrange(v, s);
    }
    sold
}

/// Эффективность предмета `Э_п` для дрона `s`: режим 0 — `О = Э_п · Мэ`, `Мэ > 0`,
/// поэтому выбор лучшего идёт по `Э_п`. Без корпуса — 0.
pub(crate) fn drone_eff(v: &View, s: &Ship, it: &GearItem) -> f64 {
    drone_eff_in(v, s, &s.gear.equipment, it)
}

/// То же при снаряжении `eq` — каким дрон стал к этому месту раскладки.
pub(crate) fn drone_eff_in(v: &View, s: &Ship, eq: &[GearItem], it: &GearItem) -> f64 {
    Judge::new(v, s, &drone_smooth(&v.w.rules.balance.purchase))
        .map_or(0.0, |j| j.eff(it, eq, None))
}

/// Параметры оценки дрона.
fn drone_smooth(rates: &crate::balance::Purchase) -> Smooth {
    Smooth {
        eff: rates.drone_eff,
        wealth: 0,
        money_share: rates.drone_money,
        free_share: rates.drone_space,
        price_sense: 0.0,
    }
}

/// Раскладка артефактов дрона `s` при надетом снаряжении `eq`: та же
/// процедура, что у кораблей ИИ ([`arrange_artifacts`]), оценка — дрона, всегда режим 3 (остаточная цена с
/// навыком торговли `trade`). Без корпуса — артефакты как есть.
pub(crate) fn drone_arrange_artifacts(
    v: &View,
    s: &Ship,
    eq: &[GearItem],
    trade: i32,
) -> Vec<GearItem> {
    let mut arts = s.gear.artifacts.clone();
    if let Some(j) = Judge::new(v, s, &drone_smooth(&v.w.rules.balance.purchase)) {
        arrange_artifacts(v, &j, s, eq, trade, &mut arts, &mut |_, _| ());
    }
    arts
}

/// Коэффициент расы пилота 0…4 по навыкам (меткость, манёвренность, техника, торговля, обаяние, лидерство) в оценке
/// бонуса навыка.
pub(crate) const RACE_SKILL: [[f64; 6]; 5] = [
    [1.2, 1.1, 0.9, 0.8, 1.0, 1.0],
    [1.0, 1.2, 0.8, 1.1, 1.0, 0.9],
    [0.9, 0.8, 1.0, 1.2, 1.0, 1.1],
    [1.1, 1.0, 1.2, 0.8, 0.9, 1.0],
    [0.8, 0.9, 1.1, 1.0, 1.2, 1.0],
];

/// Процент защиты генератора для оценки: `k' = k − p/100` при бонусе защиты `p ≠ 0`, в пределах
/// 0,01…1; процент — `Round(100 − k'·100)`.
fn shield_percent(it: &GearItem, p: f64) -> f64 {
    let k = it.defense.unwrap_or(1.0);
    let k = if p != 0.0 { k - p / 100.0 } else { k };
    // `Round` в `Э_п` — банкирское.
    rd(100.0 - k.clamp(0.01, 1.0) * 100.0) as f64
}

/// Гладкие показатели корабля.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Smooth {
    pub eff: f64,
    pub wealth: i32,
    pub money_share: f64,
    pub free_share: f64,
    /// Чувствительность к цене `Ч`.
    pub price_sense: f64,
}

/// Число одинарной точности, как в записи корабля.
fn single(x: f64) -> f64 {
    f64::from(x as f32)
}

/// `remap` с зажимом по действиям в `f32`: `(зн − а)` → `/(б − а)` → `·(в − н)` → `+ н`.
fn lerp32(x: f64, x0: f64, y0: f64, x1: f64, y1: f64) -> f64 {
    if x <= x0 {
        single(y0)
    } else if x >= x1 {
        single(y1)
    } else {
        single(single(single(single(x - x0) / single(x1 - x0)) * single(y1 - y0)) + single(y0))
    }
}

/// Итог покупок корабля за посадку.
#[derive(Clone, Debug, PartialEq)]
pub struct Bought {
    pub equipment: Vec<GearItem>,
    /// Только при изменении в ходе покупки. Ремонт и раскладка до неё учитываются в Patch.
    pub artifacts: Option<Vec<GearItem>>,
    /// Сдача протоплазмы при оптимизации в самой покупке (например, воином гарнизона).
    pub(crate) nodes_in: Option<NodesIn>,
    pub money: u32,
    pub wealth: i32,
    /// `Э`, `Д`, `С`, `Ч`.
    pub smooth: [f64; 4],
    /// Счётчик номеров предметов после покупок.
    pub next_item_id: u32,
    /// Куплено и продано (номера предметов) — для отладки.
    pub bought: Vec<u32>,
    pub sold: Vec<u32>,
    /// Взято из настоящего магазина продавца (правило «ИИ покупает в магазинах», байт 32): номера предметов, которые
    /// уходят из магазина.
    pub taken: Vec<u32>,
    /// Действия раскладок этих вызовов ([`WearLog`]).
    pub(crate) wear_log: WearLog,
}

/// До оценки и изменения чувствительности к цене.
/// В обычном наборе часть проверок уже сделал генератор, но у общего магазина
/// и у особого корпуса с заменённым модулем такой гарантии нет.
/// Слоты 45…49 — полным счётом корабля с собственными бонусами `own`.
fn compatible(w: &World, hull: &GearItem, own: [i32; 5], station: bool, item: &GearItem) -> bool {
    if !(HULL..=WEAPON_LAST).contains(&item.kind) || protected(w, item) {
        return false;
    }
    if (RADAR..=DEFENSE).contains(&item.kind) {
        let k = usize::from(item.kind - RADAR);
        return crate::shopdata::gear_slot(w, hull, own[k], k) != Some(false);
    }
    if item.kind != HULL {
        return true;
    }
    if station || item.hull_kind != hull.hull_kind || item.owner != hull.owner {
        return false;
    }
    match (&hull.special, &item.special) {
        (None, None) => true,
        (Some(a), Some(b)) => a == b || w.kind_graph(a) == w.kind_graph(b),
        _ => false,
    }
}

/// В гарнизоне выплата сама по себе не пересчитывает показатели. В первой
/// покупке воина после посадки знаменатель ещё прежний.
/// Между вызовами внутри покупки показатели уже пересчитаны.
fn garrison_wealth(s: &Ship, seller: Seller) -> Option<i32> {
    if s.look.label == LABEL_MILITARY && matches!(seller, Seller::Planet(_)) {
        s.ai.measures.map(|m| m.wealth)
    } else {
        None
    }
}

fn smooth_funds(smooth: &mut Smooth, money: i64, wealth: i64, rates: &crate::balance::Purchase) {
    smooth.wealth = if smooth.wealth == 0 {
        wealth as i32
    } else {
        ((wealth + i64::from(smooth.wealth)) / 2) as i32
    };
    let share = single(money as f64 / wealth.max(1) as f64);
    smooth.money_share = if smooth.money_share == 0.0 {
        share
    } else {
        let prev = single(rates.memory * smooth.money_share);
        single(single(share + prev) * rates.smoothing)
    };
}

/// Поля последнего полного пересчёта корабля, которые вызов читает вместо свежих: богатство и свободное
/// место.
#[derive(Clone, Copy)]
struct Stored {
    wealth: i32,
    free: Option<i32>,
}

impl Stored {
    fn wealth(wealth: i32) -> Self {
        Self { wealth, free: None }
    }
}

/// Обновление гладких показателей `Э, Б, Д, С`: богатство — `stored` или свежая сумма.
fn smooth_update(v: &View, ship: &Ship, money: i64, smooth: &mut Smooth, stored: Option<Stored>) {
    let Some(hull) = v.hull(ship) else {
        return;
    };
    let shop_rates = &v.w.rules.balance.purchase;
    let eq = &ship.gear.equipment;
    let wealth_now = stored.map(|x| x.wealth).map_or_else(
        || {
            money
                + eq.iter()
                    .chain(&ship.gear.artifacts)
                    .map(|i| i64::from(i.price))
                    .sum::<i64>()
                + ship.ai.cargo.iter().map(|c| i64::from(c.cost)).sum::<i64>()
        },
        i64::from,
    );
    smooth_funds(smooth, money, wealth_now, shop_rates);
    // `Э` — эффективности предметов, множители оценки в них не участвуют.
    if let Some(j) = Judge::new(v, ship, smooth) {
        let worn: Vec<(usize, &GearItem)> = eq
            .iter()
            .enumerate()
            .filter(|(_, i)| i.installed && i.kind != HULL)
            .collect();
        // Сумма — `f32` по одному прибавлению, среднее — `f32`; `Э := (4·Э + Эср)·0,2` — три округления до `f32`.
        let mut sum = 0f32;
        for (n, i) in &worn {
            sum += j.eff(i, eq, is_weapon(i.kind).then_some(*n)) as f32;
        }
        let avg = f64::from(sum / worn.len().max(1) as f32);
        smooth.eff = if smooth.eff != 0.0 {
            single(single(single(shop_rates.memory * smooth.eff) + avg) * shop_rates.smoothing)
        } else {
            avg
        };
    }
    let worn_w: i32 = eq
        .iter()
        .filter(|i| i.installed && i.kind != HULL)
        .chain(ship.gear.artifacts.iter().filter(|i| i.installed))
        .map(|i| i.size)
        .sum();
    let free = (f64::from(hull.size - worn_w) / f64::from(hull.size.max(1))).max(0.0);
    smooth.free_share = single(if smooth.free_share != 0.0 {
        (shop_rates.memory * smooth.free_share + free) * shop_rates.smoothing
    } else {
        free
    });
}

/// Гладкие показатели пирата, собранного на базе доминиона: прежние — нули, поэтому `Э, Б, Д, С` равны текущим;
/// чувствительность к цене не меняется.
pub(crate) fn first_smooth(v: &View, s: &mut Ship) {
    let mut smooth = Smooth {
        eff: s.ai.smooth[0],
        wealth: s.ai.wealth,
        money_share: s.ai.smooth[1],
        free_share: s.ai.smooth[2],
        price_sense: s.ai.smooth[3],
    };
    smooth_update(v, s, i64::from(s.ai.money), &mut smooth, None);
    s.ai.wealth = smooth.wealth;
    s.ai.smooth = [
        smooth.eff,
        smooth.money_share,
        smooth.free_share,
        smooth.price_sense,
    ];
}

/// Один вызов покупки торговца или пирата по предложениям `offers` (предметы набора или настоящего
/// магазина; `None` — предложение без значений): меняет снаряжение, деньги и гладкие показатели; возвращает номер
/// купленного предложения.
fn call(
    v: &View,
    ship: &mut Ship,
    money: &mut i64,
    smooth: &mut Smooth,
    offers: &[Option<GearItem>],
    log: &mut Bought,
    stored: Option<Stored>,
) -> Option<usize> {
    let shop_rates = &v.w.rules.balance.purchase;
    let sold_before = log.sold.len();
    let hull = v.hull(ship).cloned()?;
    // 1. Гладкие показатели.
    smooth_update(v, ship, *money, smooth, stored);
    // 2. Сдать бесполезное.
    'sell: loop {
        let j = Judge::new(v, ship, smooth)?;
        let eq = &ship.gear.equipment;
        let weapons = eq
            .iter()
            .filter(|i| i.installed && is_weapon(i.kind))
            .count();
        for n in (0..eq.len()).rev() {
            let it = &eq[n];
            let must = protected(v.w, it)
                || it.kind == HULL
                || matches!(it.kind, TANK | ENGINE)
                || (is_weapon(it.kind) && weapons <= 1)
                || (it.kind == HOOK && matches!(j.who, Who::Pirate(_) | Who::Ranger(_)));
            if !it.installed || must {
                continue;
            }
            let e = j.eff(it, eq, is_weapon(it.kind).then_some(n));
            if j.score(it, 2, e, 0) <= 0.0 {
                let trade = sale_skill(v, ship, it);
                *money += residual_with(&v.w.rules.balance.factors, it, trade);
                let it = ship.gear.equipment.remove(n);
                log.sold.push(it.id);
                log.wear_log.sold(v.w, ship, *money, &it);
                continue 'sell;
            }
        }
        break;
    }
    let j = Judge::new(v, ship, smooth)?;
    let eq = &ship.gear.equipment;
    // 3. Заменяемое орудие: навык торговли — со всеми надетыми.
    let trade = skill(v, ship, 3);
    let worn_weapons: Vec<usize> = (0..eq.len())
        .filter(|&n| eq[n].installed && is_weapon(eq[n].kind))
        .collect();
    let mut repl: Option<(usize, f64)> = None;
    if usize::from(v.w.slot_counts(ship).weapons) <= worn_weapons.len() {
        for &n in &worn_weapons {
            let it = &eq[n];
            let o = j.score(
                it,
                3,
                j.eff(it, eq, Some(n)),
                residual_with(&v.w.rules.balance.factors, it, trade),
            );
            if repl.is_none_or(|(_, b)| o < b) {
                repl = Some((n, o));
            }
        }
    }
    // 4. Свободный вес.
    let used: i32 = eq
        .iter()
        .filter(|i| i.kind != HULL)
        .chain(ship.gear.artifacts.iter())
        .map(|i| i.size)
        .sum();
    let cargo = i64::from(ship.gear.cargo);
    // «Свободное место корабля» — поле последнего полного пересчёта. Отличается от свежего, когда
    // корпус переделал скрипт (`ItemSize`, `SpecialToEquipment` не пересчитывают); продажа в этом вызове пересчитывает.
    let free = stored
        .and_then(|x| x.free)
        .filter(|_| log.sold.len() == sold_before)
        .map_or_else(|| i64::from(hull.size - used) - cargo, i64::from);
    let free = free - (j.want_free - cargo).max(0);
    // 5. Просмотр предложений.
    let mut best: Option<(usize, Option<usize>, f64)> = None;
    let items = offers;
    for (k, new) in items.iter().enumerate() {
        let Some(new) = new else {
            continue;
        };
        #[cfg(feature = "rngtrace")]
        let note = |old: Option<usize>, eo: f64, en: f64, g: f64, why: u8| {
            crate::ai::rng::trace::push_buy((
                ship.id,
                k,
                new.kind,
                new.tech,
                new.size,
                old,
                eo,
                en,
                g,
                why,
                [
                    i64::from(new.speed),
                    i64::from(new.jump),
                    i64::from(new.price),
                    new.condition.round_ties_even() as i64,
                    i64::from(new.id),
                    new.series.map_or(-1, |s| i64::from(s.0)),
                    i64::from(new.dmg_min),
                    i64::from(new.dmg_max),
                    i64::from(new.range),
                ],
            ))
        };
        if !compatible(
            v.w,
            &hull,
            crate::shopdata::own_slot_bonuses(ship),
            ship.is_station(),
            new,
        ) {
            #[cfg(feature = "rngtrace")]
            note(None, 0.0, 0.0, f64::NAN, 1);
            continue;
        }
        let old = if is_weapon(new.kind) {
            repl.map(|r| r.0)
        } else {
            eq.iter().position(|i| i.installed && i.kind == new.kind)
        };
        let price = i64::from(new.price);
        let w_new = i64::from(new.size);
        if matches!(new.kind, TANK | ENGINE) && old.is_none() && *money >= price {
            best = Some((k, None, f64::INFINITY));
            break;
        }
        let gain = match old {
            Some(o) => {
                let old_it = &eq[o];
                if protected(v.w, old_it) {
                    continue;
                }
                let trade = sale_skill(v, ship, old_it);
                let res = residual_with(&v.w.rules.balance.factors, old_it, trade);
                // У корпуса знак обратный: новый корпус прибавляет место, старый его уносит.
                let room = if new.kind == HULL {
                    free - i64::from(old_it.size) + w_new
                } else {
                    free + i64::from(old_it.size) - w_new
                };
                if room < 0 {
                    #[cfg(feature = "rngtrace")]
                    note(old, 0.0, 0.0, f64::NAN, 2);
                    continue;
                }
                let e_old = j.eff(old_it, eq, Some(o));
                let mut e_new = j.eff(new, eq, Some(o));
                // Чувствительность к цене рейнджера: новое в режиме 2 ·1,2 лучше старого — `Ч` к 1, если денег
                // меньше цены нового, иначе к 0.
                if matches!(j.who, Who::Ranger(_))
                    && shop_rates.ranger_factor * j.score(new, 2, e_new, 0)
                        > j.score(old_it, 2, e_old, 0)
                {
                    let c = j.sense.get();
                    j.sense.set(single(if *money < price {
                        shop_rates.retain * c + shop_rates.sense_step
                    } else {
                        shop_rates.retain * c
                    }));
                }
                if res + *money - price < 0 {
                    #[cfg(feature = "rngtrace")]
                    note(old, e_old, e_new, f64::NAN, 3);
                    continue;
                }
                if e_new < e_old {
                    e_new -= shop_rates.worse * e_new.abs();
                }
                let g = j.score(new, 4, e_new, 0) - j.score(old_it, 3, e_old, res);
                #[cfg(feature = "rngtrace")]
                note(old, e_old, e_new, g, 0);
                g
            }
            None => {
                if free - w_new < 0 || *money < price {
                    #[cfg(feature = "rngtrace")]
                    note(None, 0.0, 0.0, f64::NAN, 4);
                    continue;
                }
                let e = j.eff(new, eq, None);
                let g = j.score(new, 4, e, 0);
                #[cfg(feature = "rngtrace")]
                note(None, 0.0, e, g, 0);
                g
            }
        };
        if gain > 0.0 && best.is_none_or(|b| gain > b.2) {
            best = Some((k, old, gain));
        }
    }
    smooth.price_sense = j.sense.get();
    // 6. Сделка.
    let Some((k, old, _)) = best else {
        optimize_in_call(v, ship, money, smooth, log);
        return None;
    };
    let new = items[k].clone()?;
    if let Some(o) = old {
        let trade = sale_skill(v, ship, &ship.gear.equipment[o]);
        let it = ship.gear.equipment.remove(o);
        *money += residual_with(&v.w.rules.balance.factors, &it, trade);
        log.sold.push(it.id);
        log.wear_log.sold(v.w, ship, *money, &it);
    }
    *money -= i64::from(new.price);
    log.bought.push(new.id);
    if new.kind == HULL {
        ship.gear.equipment.insert(0, new);
        crate::model::World::sync_hull_look(ship);
    } else {
        ship.gear.equipment.push(new);
    }
    optimize_in_call(v, ship, money, smooth, log);
    Some(k)
}

fn optimize_in_call(v: &View, ship: &mut Ship, money: &mut i64, smooth: &Smooth, log: &mut Bought) {
    if !matches!(
        ship.look.label,
        LABEL_RANGER | LABEL_PIRATE | LABEL_TRANSPORT | LABEL_MILITARY
    ) {
        return;
    }
    ship.ai.money = (*money).clamp(0, i64::from(u32::MAX)) as u32;
    let (keep_smooth, keep_wealth) = (ship.ai.smooth, ship.ai.wealth);
    ship.ai.smooth = [
        smooth.eff,
        smooth.money_share,
        smooth.free_share,
        smooth.price_sense,
    ];
    ship.ai.wealth = smooth.wealth;
    arrange(v, ship);
    log.sold.extend(shed_excess(v, ship));
    // Гарнизон не проходит обычную оптимизацию при посадке. Сдача нужна здесь, чтобы повтор
    // покупки видел освободившийся трюм и выученные навыки.
    if super::stay::surrender_removed(v, ship) {
        log.nodes_in = Some(NodesIn::of(ship));
    }
    log.sold.extend(super::stay::sell_removed(v, ship));
    log.wear_log.append(&mut ship.ai.wear_log);
    (ship.ai.smooth, ship.ai.wealth) = (keep_smooth, keep_wealth);
    *money = i64::from(ship.ai.money);
}

#[allow(clippy::too_many_arguments)]
fn calls(
    v: &View,
    seller: Seller,
    ship: &mut Ship,
    money: &mut i64,
    smooth: &mut Smooth,
    log: &mut Bought,
    draws: &mut shop::Draws,
    next_id: &mut u32,
    sets: &mut Vec<OfferSet>,
    stored: &mut Option<i32>,
) {
    let mut stored = stored.take();
    for _ in 0..v.w.rules.balance.purchase.attempts {
        let Some(set) = seller.offer_set(v, ship, draws, *next_id) else {
            break;
        };
        *draws = set.draws();
        let before = *money;
        if call(
            v,
            ship,
            money,
            smooth,
            &set_items(v, &set),
            log,
            stored.take().map(Stored::wealth),
        )
        .is_some()
        {
            *next_id = next_id.wrapping_add(set.offers.len() as u32);
        }
        sets.push(set);
        if *money <= before {
            break;
        }
    }
}

/// Нужен ли «необходимый комплект»: расчётная скорость корабля 0 (нет двигателя или бака,
/// перегруз), нет ни одного надетого орудия или (рейнджер и пират) у корабля есть слот захвата, а захвата нет.
pub(crate) fn kit_needed(v: &View, s: &Ship) -> bool {
    let eq = &s.gear.equipment;
    let weapon = eq.iter().any(|i| i.installed && is_weapon(i.kind));
    let grab_slot = matches!(s.look.label, LABEL_RANGER | LABEL_PIRATE)
        && v.w.slot_counts(s).gear[usize::from(GRAB - TANK)] > 0;
    let grab = eq.iter().any(|i| i.installed && i.kind == GRAB);
    !weapon || (grab_slot && !grab) || v.w.formula_speed(s) <= 0.0
}

/// Желаемое свободное место корабля по его оценке; `None` — оценки нет.
pub(crate) fn want_free(v: &View, s: &Ship) -> Option<i64> {
    let smooth = Smooth {
        eff: s.ai.smooth[0],
        wealth: s.ai.wealth,
        money_share: s.ai.smooth[1],
        free_share: s.ai.smooth[2],
        price_sense: s.ai.smooth[3],
    };
    Judge::new(v, s, &smooth).map(|j| j.want_free)
}

/// Предметы набора с значениями.
fn set_items(v: &View, set: &OfferSet) -> Vec<Option<GearItem>> {
    set.offers.iter().map(|o| offer_item(v, o)).collect()
}

/// Покупка из настоящего магазина продавца:
/// набор не создаётся (тяг генераторов нет), предложения — не надетые предметы магазина планеты или станции, кроме
/// взятых раньше в эти сутки; купленное уходит из магазина (`Bought::taken`), снятое старое уничтожается (за остаточную
/// цену, как без правила). Повтор — пока вызов делает корабль богаче.
fn shop_purchase(v: &View, s: &Ship, seller: Seller, mut stored: Option<i32>) -> Option<Bought> {
    let shop = match seller {
        Seller::Planet(p) => &p.shop,
        Seller::Station(st) => &v.ship(st.id).unwrap_or(st).shop,
    };
    let mut offers: Vec<Option<GearItem>> = shop
        .iter()
        .filter(|i| !v.shop_taken(i.id))
        .map(|i| {
            // Как предмет набора: «надет» — купленное встаёт на место (`offer_item`).
            let mut it = i.clone();
            it.installed = true;
            Some(it)
        })
        .collect();
    let mut ship = s.clone();
    // Прежние дела корабля остаются в его записи: в итоге покупки — только её действия и продажи, иначе событие 40
    // проданному приходило дважды.
    ship.ai.wear_log = Default::default();
    let mut money = i64::from(s.ai.money);
    let mut smooth = Smooth {
        eff: s.ai.smooth[0],
        wealth: s.ai.wealth,
        money_share: s.ai.smooth[1],
        free_share: s.ai.smooth[2],
        price_sense: s.ai.smooth[3],
    };
    let mut log = Bought {
        equipment: Vec::new(),
        artifacts: None,
        nodes_in: None,
        money: 0,
        wealth: 0,
        smooth: s.ai.smooth,
        next_item_id: v.next_item_id(),
        bought: Vec::new(),
        sold: Vec::new(),
        taken: Vec::new(),
        wear_log: Default::default(),
    };
    for _ in 0..v.w.rules.balance.purchase.attempts {
        let before = money;
        if let Some(k) = call(
            v,
            &mut ship,
            &mut money,
            &mut smooth,
            &offers,
            &mut log,
            stored.take().map(Stored::wealth),
        ) && let Some(it) = offers[k].take()
        {
            log.taken.push(it.id);
        }
        if money <= before {
            break;
        }
    }
    let gear = ship.gear.into_owned();
    log.equipment = gear.equipment;
    log.artifacts = (gear.artifacts != s.gear.artifacts).then_some(gear.artifacts);
    log.money = money.clamp(0, i64::from(u32::MAX)) as u32;
    log.wealth = smooth.wealth;
    log.smooth = [
        smooth.eff,
        smooth.money_share,
        smooth.free_share,
        smooth.price_sense,
    ];
    Some(log)
}

/// Покупка снаряжения на планете или у станции `seller`: `s` — корабль после
/// торговли товарами. Возвращает наборы предложений по порядку (тяги генераторов) и итог; без покупок и продаж итог —
/// только новые гладкие показатели.
pub fn purchase(v: &View, s: &Ship, seller: Seller, kit: bool) -> (Vec<OfferSet>, Option<Bought>) {
    purchase_impl(
        v,
        s,
        seller,
        true,
        kit,
        garrison_wealth(s, seller),
        (v.next_item_id(), seller.draws(v)),
    )
}

/// [`purchase`] на стоянке: `stored` — богатство последнего пересчёта, если после него корабль платил —
/// рейнджер за заправку после продажи груза; платы не было — `None`.
pub(super) fn purchase_stored(
    v: &View,
    s: &Ship,
    seller: Seller,
    stored: Option<i32>,
    first_id: u32,
    draws: shop::Draws,
) -> (Vec<OfferSet>, Option<Bought>) {
    let stored = stored.or_else(|| garrison_wealth(s, seller));
    purchase_impl(v, s, seller, true, true, stored, (first_id, draws))
}

/// «Необходимый комплект» в отдельном действии, без предварительной обычной покупки.
pub(super) fn purchase_kit(v: &View, s: &Ship, seller: Seller) -> (Vec<OfferSet>, Option<Bought>) {
    if !kit_needed(v, s) {
        return (Vec::new(), None);
    }
    purchase_impl(
        v,
        s,
        seller,
        false,
        true,
        garrison_wealth(s, seller),
        (v.next_item_id(), seller.draws(v)),
    )
}

fn purchase_impl(
    v: &View,
    s: &Ship,
    seller: Seller,
    regular: bool,
    kit: bool,
    mut stored: Option<i32>,
    (first_id, mut draws): (u32, shop::Draws),
) -> (Vec<OfferSet>, Option<Bought>) {
    let shop_rates = &v.w.rules.balance.purchase;
    // Без таблиц предметов (слепок снят без папки игры) значений предложений нет — только тяги набора.
    if v.w.rules.shop.item_levels.is_empty() {
        let set = seller.offer_set(v, s, &draws, first_id);
        return (set.into_iter().collect(), None);
    }
    // «ИИ покупает в магазинах» (байт 32): из настоящего магазина; флагман военных — из набора всегда.
    // Флагман — по подвиду военного, а не по типу корпуса: с особым модулем тот 9.
    let flagship = s.is_military_flagship();
    let mut sets = Vec::new();
    let mut ship = s.clone();
    // Прежние дела корабля остаются в его записи: в итоге покупки — только её действия и продажи, иначе событие 40
    // проданному приходило дважды.
    ship.ai.wear_log = Default::default();
    let mut money = i64::from(s.ai.money);
    let mut smooth = Smooth {
        eff: s.ai.smooth[0],
        wealth: s.ai.wealth,
        money_share: s.ai.smooth[1],
        free_share: s.ai.smooth[2],
        price_sense: s.ai.smooth[3],
    };
    let mut log = Bought {
        equipment: Vec::new(),
        artifacts: None,
        nodes_in: None,
        money: 0,
        wealth: 0,
        smooth: s.ai.smooth,
        next_item_id: v.next_item_id(),
        bought: Vec::new(),
        sold: Vec::new(),
        taken: Vec::new(),
        wear_log: Default::default(),
    };
    let mut next_id = v
        .buy_bind
        .get(&(s.id, v.day()))
        .copied()
        .unwrap_or(first_id);
    let from_shop = regular && v.w.rule_on(32) && !flagship;
    if from_shop {
        let Some(b) = shop_purchase(v, s, seller, stored.take()) else {
            return (Vec::new(), None);
        };
        if !kit
            || !kit_needed(v, &{
                let mut x = s.clone();
                x.gear.equipment = b.equipment.clone();
                if let Some(a) = &b.artifacts {
                    x.gear.artifacts.clone_from(a);
                }
                x
            })
        {
            return (Vec::new(), Some(b));
        }
        ship.gear.equipment = b.equipment.clone();
        if let Some(n) = &b.nodes_in {
            n.apply(&mut ship);
        }
        if let Some(a) = &b.artifacts {
            ship.gear.artifacts.clone_from(a);
        }
        money = i64::from(b.money);
        smooth.wealth = b.wealth;
        [
            smooth.eff,
            smooth.money_share,
            smooth.free_share,
            smooth.price_sense,
        ] = b.smooth;
        log = b;
        log.next_item_id = next_id;
    } else if regular {
        // Повтор — пока вызов делает корабль богаче; предел — от зацикливания.
        calls(
            v,
            seller,
            &mut ship,
            &mut money,
            &mut smooth,
            &mut log,
            &mut draws,
            &mut next_id,
            &mut sets,
            &mut stored,
        );
    }
    // «Необходимый комплект»: обычные вызовы с повтором по наборам генератора (и при байте 32),
    // между ними — вливание 1000·1,3ⁿ, пока меньше 1 000 000; в конце деньги не больше начальных.
    if kit && kit_needed(v, &ship) {
        let m0 = money;
        let mut add = shop_rates.aid;
        while add < shop_rates.aid_limit {
            calls(
                v,
                seller,
                &mut ship,
                &mut money,
                &mut smooth,
                &mut log,
                &mut draws,
                &mut next_id,
                &mut sets,
                &mut stored,
            );
            if !kit_needed(v, &ship) {
                break;
            }
            money = (money + add).min(100_000_000);
            add = (add as f64 * shop_rates.aid_growth).round_ties_even() as i64;
        }
        money = money.min(m0);
    }
    if sets.is_empty() && !from_shop {
        return (sets, None);
    }
    let gear = ship.gear.into_owned();
    log.equipment = gear.equipment;
    log.artifacts = (gear.artifacts != s.gear.artifacts).then_some(gear.artifacts);
    log.money = money.clamp(0, i64::from(u32::MAX)) as u32;
    log.wealth = smooth.wealth;
    log.smooth = [
        smooth.eff,
        smooth.money_share,
        smooth.free_share,
        smooth.price_sense,
    ];
    log.next_item_id = next_id;
    (sets, Some(log))
}

/// Вызовы покупки новорождённого: `calls` вызовов подряд по наборам планеты `p`
/// от генераторов `rngs` (планета, галактика) и счётчика номеров `next_id`; гладкие показатели — с нуля. Вызов
/// повторяется, пока к его концу денег больше, чем в начале. «Принудительный» режим — набор здесь всегда выдуманный.
pub(crate) fn newborn(
    v: &View,
    ship: &mut Ship,
    p: &Planet,
    rngs: &mut (u32, u32),
    next_id: &mut u32,
    calls: usize,
) -> WearLog {
    let mut d = shop::Draws::from([rngs.0, 0, rngs.1]);
    let log = newborn_from(v, ship, shop::Seller::Planet(p), &mut d, next_id, calls);
    (rngs.0, rngs.1) = (d[0], d[2]);
    log
}

/// То же у любого продавца:
/// генераторы продавца `d` — свой, звезды (у планеты 0), галактики. Итог — действия раскладок ([`WearLog`]).
pub(crate) fn newborn_from(
    v: &View,
    ship: &mut Ship,
    seller: shop::Seller,
    d: &mut shop::Draws,
    next_id: &mut u32,
    calls: usize,
) -> WearLog {
    // Без таблиц предметов (слепок без папки игры) значений предложений нет — покупок тоже.
    if v.w.rules.shop.item_levels.is_empty() {
        return WearLog::new();
    }
    let mut money = i64::from(ship.ai.money);
    // Гладкие показатели — поля корабля: у новорождённого они нулевые, а каждый следующий `ShipRefit` продолжает с
    // прежних. С нуля корабль после переделки корпуса скриптом сдавал исправные орудия.
    let mut smooth = Smooth {
        eff: ship.ai.smooth[0],
        wealth: ship.ai.wealth,
        money_share: ship.ai.smooth[1],
        free_share: ship.ai.smooth[2],
        price_sense: ship.ai.smooth[3],
    };
    // Хранимые богатство и место: первый вызов `ShipRefit` читает поля прошлого пересчёта, дальше
    // корабль пересчитан. У новорождённого полей ещё нет.
    let mut stored = ship.ai.measures.map(|m| Stored {
        wealth: m.wealth,
        free: m.free,
    });
    let mut log = Bought {
        equipment: Vec::new(),
        artifacts: None,
        nodes_in: None,
        money: 0,
        wealth: 0,
        smooth: ship.ai.smooth,
        next_item_id: *next_id,
        bought: Vec::new(),
        sold: Vec::new(),
        taken: Vec::new(),
        wear_log: Default::default(),
    };
    for _ in 0..calls {
        // Повтор внутри вызова: пока к концу вызова денег больше, чем в его начале, — новый набор и
        // вызов ещё раз; предел — от зацикливания.
        for _ in 0..v.w.rules.balance.purchase.attempts {
            let Some(set) = seller.offer_set(v, ship, d, *next_id) else {
                break;
            };
            *d = set.draws();
            let before = money;
            if call(
                v,
                ship,
                &mut money,
                &mut smooth,
                &set_items(v, &set),
                &mut log,
                stored.take(),
            )
            .is_some()
            {
                *next_id = next_id.wrapping_add(set.offers.len() as u32);
            }
            if money <= before {
                break;
            }
        }
    }
    ship.ai.money = money.clamp(0, i64::from(u32::MAX)) as u32;
    ship.ai.wealth = smooth.wealth;
    ship.ai.smooth = [
        smooth.eff,
        smooth.money_share,
        smooth.free_share,
        smooth.price_sense,
    ];
    log.wear_log
}

impl World {
    /// Снять с магазинов планет и станций предметы `ids`, купленные ИИ из настоящего магазина.
    pub(crate) fn take_from_shops(&mut self, ids: &[u32]) {
        if ids.is_empty() {
            return;
        }
        for p in self.planets.values_mut() {
            p.shop.retain(|i| !ids.contains(&i.id));
        }
        self.ships.remove_offers(ids);
    }
}

/// Доход лайнера и дипломата за посадку: «мини» владельца планеты
/// `x = Round(К·0,01·Ф[o])`, выше 250 — `Round((x − 250)·0,3) + 250`; дипломат — × `(обаяние + 1) shr 1`.
pub fn income(v: &View, s: &Ship, p: &Planet) -> u32 {
    let shop_rates = &v.w.rules.balance.purchase;
    if s.look.label != LABEL_TRANSPORT || s.ai.sub_kind == 0 {
        return 0;
    }
    let o = usize::try_from(p.owner).unwrap_or(6).min(7);
    // «Мини», 24 бита на действие. `Round` — к чётному (лайнеры 500 и 582 `r007tape_A` 341 у планет
    // владельца 2 при `К` 30 527: `x` = 305, `(305 − 250) · 0,3` = 16,5 → 16, доход 266).
    let m = crate::money::capped_money(
        f64::from(v.w.ai.avg_capital),
        shop_rates.capital_share,
        v.w.rules.balance.economy.owner_price[o],
        shop_rates.income_edge as f64,
        shop_rates.excess,
    );
    let m = if s.ai.sub_kind == 2 {
        m * i64::from((skill(v, s, 4) + 1) >> 1)
    } else {
        m
    };
    m.clamp(0, i64::from(u32::MAX)) as u32
}
