//! Гибель корабля в космосе: что делается при смертельном попадании, что выпадает, разлёт,
//! награды и отношения, конец суток звезды и воскрешение игрока.
//!
//! Смертельное попадание исполняется сразу, внутри выстрела: опыт убийце (тяга генератора
//! галактики), снятие ссылок звезды, выпадение — цистерна, снаряжение, узлы или обломки доминатора, сброс груза,
//! артефакты, бесполезные предметы, каждый предмет — в разлёт на 100…200 от точки гибели; у корабля без выпадения —
//! только расчёт. Погибший с корпусом 0
//! остаётся в звезде до конца её суток: тогда он уходит из мира и по всей галактике
//! снимаются ссылки на него и счётчики его вида. Корабль человека не выпадает ничем и не удаляется: в конце суток он
//! переносится к центру рейнджеров (пират — к пиратской базе) с корпусом 1 и ждёт `Respawn`.
//!
//! Очередь гибели учитывает сценарий, программу 10, предмет в трюме и остановку сброса после долгой стоянки.
//! Спасение вдали от игроков проверяет цели заданий и имя рейнджера в последнем описании.

use crate::ai::relation::relation;
use crate::ai::rng::ShipRng;
use crate::ai::view::{
    LABEL_DOMINATOR, LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT, OWNER_DOMINATORS,
    OWNER_PIRATES, SIDE_COALITION, SIDE_DOMINATORS, SIDE_PIRATES, View,
};
use crate::aidata::AiItem;
use crate::combat::{Fight, dom_series, rd};
use crate::look::SpaceItem;
use crate::model::*;
use crate::money::Size;
use crate::speed::{ENGINE, HULL, TANK, lerp_clamped};
use crate::targets::TARGET_SHIP;

/// Поправка оценки доминатора по виду 0…7: дешёвое и ценное.
pub(crate) const DOM_CHEAP: [f64; 8] = [0.1, 0.85, 0.9, 1.0, 1.2, 1.5, 0.7, 4.0];
pub(crate) const DOM_VALUE: [f64; 8] = [0.1, 0.8, 0.9, 1.0, 2.0, 4.0, 0.7, 8.0];
/// Артефакт вида 21: у стрелка — больше снаряжения с погибшего.
const ART_MORE_DROP: u8 = 21;
/// Вид станции «центр рейнджеров» и «пиратская база».
const RANGER_CENTER: i32 = 6;
const PIRATE_BASE: i32 = 7;

/// Выпавший предмет: шаг появления, предмет в космосе, цена, точка гибели и точка назначения; `gone` — уничтожен в
/// радиусе урона звезды по пути.
#[derive(Clone, Debug, PartialEq)]
pub struct Dropped {
    pub step: usize,
    pub item: SpaceItem,
    pub price: i32,
    pub from: (f64, f64),
    pub to: (f64, f64),
    pub gone: bool,
    /// Полная запись выпавшего снаряжения (для подбора в трюм).
    pub gear: Option<GearItem>,
}

/// Убийство рейнджером — для отношений: убийца, его место в списке рейнджеров, жертва, сила.
#[derive(Clone, Debug, PartialEq)]
pub struct Kill {
    pub killer: ShipId,
    pub ranger: usize,
    pub victim: ShipId,
    pub strength: f64,
}

/// Корабль человека: не выпадает ничем и не удаляется.
pub(crate) fn human(s: &Ship) -> bool {
    s.human || s.player.is_some()
}

/// «Обычный» корабль: рейнджер (в том числе игрок), транспорт, пират, военный.
pub(crate) fn ordinary(s: &Ship) -> bool {
    human(s)
        || matches!(
            s.look.label,
            LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE | LABEL_MILITARY
        )
}

/// Рейнджер — и корабль человека: метка вида у него своя.
pub(crate) fn is_ranger(s: &Ship) -> bool {
    s.look.label == LABEL_RANGER || human(s)
}

/// Активность карьеры убийце-рейнджеру за жертву `v`: карьера и прибавка — игроку
/// (`player`) или NPC; после разгрома коалиции за сторону сценария и доминатора не получает никто. Станция — по её
/// положению, ниже.
fn kill_activity(
    cfg: &crate::balance::Aftermath,
    v: &Ship,
    player: bool,
    coalition_defeated: bool,
    pirate_base: bool,
) -> Option<(usize, u8)> {
    use crate::rank::{PIRATE, WARRIOR};
    let pick = |k: usize, p: u8, n: u8| Some((k, if player { p } else { n }));
    // Жертва своей фракции (положение 9) — первой строкой, какого бы вида ни была.
    if v.ai.standing == 9 {
        return if coalition_defeated {
            None
        } else {
            pick(WARRIOR, cfg.dominator, cfg.dominator_npc)
        };
    }
    // Станция — по положению: 2 — пиратская +8/+2, 3 — +4/+1, 4…6 — пиратская +4/+1 (за
    // пиратскую базу — военная), 7, 8 — военная +4/+1; 0, 1, 9 — ничего.
    if v.is_station() {
        return match v.ai.standing {
            2 => pick(PIRATE, cfg.major, cfg.major_npc),
            3 => pick(PIRATE, cfg.minor, cfg.minor_npc),
            4..=6 if pirate_base => pick(WARRIOR, cfg.station, cfg.station_npc),
            4..=6 => pick(PIRATE, cfg.minor, cfg.minor_npc),
            7 | 8 => pick(WARRIOR, cfg.station, cfg.station_npc),
            _ => None,
        };
    }
    match v.look.label {
        LABEL_DOMINATOR if coalition_defeated => None,
        LABEL_DOMINATOR => pick(WARRIOR, cfg.dominator, cfg.dominator_npc),
        LABEL_PIRATE => pick(WARRIOR, cfg.pirate, cfg.pirate_npc),
        LABEL_MILITARY => pick(PIRATE, cfg.major, cfg.major_npc),
        LABEL_TRANSPORT => pick(PIRATE, cfg.minor, cfg.minor_npc),
        _ if is_ranger(v) && crate::gov::main_career(v) == "Pirate" => {
            pick(WARRIOR, cfg.pirate, cfg.pirate_npc)
        }
        _ if is_ranger(v) => pick(PIRATE, cfg.major, cfg.major_npc),
        _ => None,
    }
}

fn remains_variant_with(
    cfg: &crate::balance::Training,
    seed: u32,
    day: u32,
    series: u8,
    n: usize,
    owner: impl Fn(usize) -> Option<String>,
) -> usize {
    const NAMES: [&str; 3] = ["Blazer", "Keller", "Terron"];
    let n = if n == 0 { 24 } else { n } as u32;
    let s = usize::from(series.min(2));
    let fits = |k: usize| match owner(k) {
        Some(o) => o.contains(NAMES[s]),
        None => k <= 8 || (k - 9) / 5 == s,
    };
    let z = seed.wrapping_add(day / cfg.wreck_period);
    (0..n)
        .map(|i| (z.wrapping_add(i) % n) as usize)
        .find(|k| fits(*k))
        .unwrap_or((z % n) as usize)
}

/// Масса обломков: `max(1, Round(Si(0, S; Id · 71621723) · remap(Т; 4 → 0,5, 8 → 3) + S))`.
fn remains_mass(cfg: &crate::balance::Aftermath, id: u32, size: i32, tech: i32) -> i32 {
    let s = size.max(0) as u32;
    let si = id.wrapping_mul(71_621_723) % (s + 1);
    let k = lerp_clamped(
        f64::from(tech),
        cfg.wreck_min,
        cfg.mass_min,
        cfg.wreck_max,
        cfg.mass_max,
    );
    (f64::from(si) * k + f64::from(s))
        .round_ties_even()
        .max(1.0) as i32
}

/// Цена обломков: `ц₀ = Round(деньги размера · Sf(Id · 13567157; 0,5…1,2))`, `ц = Десятки(Si(150, 200;
/// Id · 13567157) · remap(Т; 4 → 1, 8 → 3) · remap(м; 10 → 1, 100 → 6) · А + ц₀)`; `money` — деньги размера
/// (масштаб 2), `a` — множитель «баланса» `к_арк`.
fn remains_price(
    cfg: &crate::balance::Aftermath,
    id: u32,
    mass: i32,
    tech: i32,
    money: i64,
    a: f64,
) -> i64 {
    let z = id.wrapping_mul(13_567_157);
    let c0 = (money as f64 * crate::gov::sf(z, cfg.price_min, cfg.price_max)).round_ties_even();
    let si = f64::from(cfg.base + z % cfg.spread);
    let t = lerp_clamped(
        f64::from(tech),
        cfg.wreck_min,
        1.0,
        cfg.wreck_max,
        cfg.price_tech,
    );
    let m = lerp_clamped(
        f64::from(mass),
        cfg.size_min,
        1.0,
        cfg.size_max,
        cfg.price_size,
    );
    crate::career::tens(si * t * m * a + c0)
}

/// Опыт за доминатора вида 0…7 до поправки на сложность и пиратские очки за него (`П`).
pub(crate) const DOM_EXP: [f64; 8] = [5000.0, 1000.0, 500.0, 300.0, 150.0, 100.0, 2000.0, 50.0];
pub(crate) const DOM_PIRATE: [u32; 8] = [0, 16, 8, 4, 2, 1, 24, 1];

fn kill_exp_with(
    v: &Ship,
    x: &Ship,
    i: i32,
    pirate_victim: bool,
    cfg: &crate::balance::Training,
) -> i64 {
    use crate::path::r24;
    if v.ai.standing == 9 {
        return i64::from(i);
    }
    let ranked = |rank: u8| {
        rd(r24(
            f64::from(i) * r24(r24(f64::from(rank) * cfg.rank) + 1.0)
        ))
    };
    let (r, pr) = (v.ai.rank, v.ai.pirate_rank);
    let e = match v.look.label {
        LABEL_PIRATE if x.owner == OWNER_PIRATES => ranked(pr) / cfg.pirate_div,
        LABEL_PIRATE => ranked(pr),
        LABEL_MILITARY if v.ai.sub_kind == 1 => cfg.military.saturating_mul(ranked(r)),
        LABEL_MILITARY => ranked(r),
        _ if is_ranger(v) && pirate_victim => ranked(pr),
        _ if x.owner == OWNER_PIRATES => rd(f64::from(ranked(r)) * cfg.clan),
        _ => ranked(r),
    };
    i64::from(e)
}

/// Пиратские очки `П` за жертву `v`: сторона сценария 8, транспорт 8, рейнджер не
/// пиратской карьеры 24, военный 16 (флагман 60), доминатор — по виду; прочие и станции — 0.
fn kill_pirate_points(balance: &crate::balance::Balance, v: &Ship, pirate_victim: bool) -> u32 {
    if v.ai.standing == 9 {
        return balance.aftermath.other;
    }
    // Станция: положение 2 — 32, 3 — 24, иначе нет.
    if v.is_station() {
        return match v.ai.standing {
            2 => balance.aftermath.base_two,
            3 => balance.aftermath.base_three,
            _ => 0,
        };
    }
    match v.look.label {
        LABEL_DOMINATOR => v
            .look
            .dominator
            .map_or(0, |d| balance.salvage.pirate[usize::from(d.0).min(7)]),
        LABEL_TRANSPORT => balance.aftermath.transport,
        _ if is_ranger(v) && !pirate_victim => balance.aftermath.ranger,
        LABEL_MILITARY if v.ai.sub_kind == 1 => balance.aftermath.flag,
        LABEL_MILITARY => balance.aftermath.soldier,
        _ => 0,
    }
}

/// Опыт `e` кораблю: `Round(e / (1 + опыт · 10⁻⁶))` в «опыт всего» и «свободный опыт»; у игрока делитель — по
/// его счётчику опыта рода `src` (доминаторы, пираты, прочие), и этот счётчик растёт; `plain` — без деления (сторона
/// сценария).
pub(crate) fn give_exp(fade: f64, s: &mut Ship, e: i64, src: usize, plain: bool) {
    let player = human(s);
    // Игроку делитель — по роду опыта: за пиратов и прочих — сумма обоих счётчиков.
    let base = match src {
        _ if !player => s.ai.exp,
        1 | 2 => s.ai.exp_src[1] + s.ai.exp_src[2],
        _ => s.ai.exp_src[src],
    };
    let g = if plain {
        e
    } else {
        (e as f64 / (1.0 + base as f64 * fade)).round_ties_even() as i64
    };
    s.ai.exp += g;
    s.ai.free_exp += g;
    // Опыт без деления счётчиков рода не меняет.
    if player && !plain {
        s.ai.exp_src[src] += g;
    }
}

/// Жертва — пират клана (владелец 7).
fn clan_pirate(s: &Ship) -> bool {
    s.look.label == LABEL_PIRATE && s.owner == OWNER_PIRATES
}

/// Счётчик «побед в текущей системе» (доминаторов, пиратов, «обычных», своих), который растёт у убийцы `x` и его
/// помощников за жертву `v`: сторона сценария (положение 9) — своих; доминатор —
/// доминаторов; пират клана — пиратов; военный и транспорт — «обычных»; рейнджер — «обычных», если убийца рейнджер, а
/// жертва не пиратской карьеры, или убийца пират; станция — по положению: 2, 3 — «обычных»; 4…6 —
/// под коалицией «обычных», под пиратами «пиратов», под доминаторами ничего; 7, 8 — под пиратами «пиратов»; 0, 1 —
/// ничего.
pub(crate) fn wins_slot(x: &Ship, v: &Ship) -> Option<usize> {
    if v.ai.standing == 9 {
        return Some(3);
    }
    if v.is_station() {
        return match (v.ai.standing, v.owner) {
            (2 | 3, _) | (4..=6, 0..=4) => Some(2),
            (4..=8, OWNER_PIRATES) => Some(1),
            _ => None,
        };
    }
    match v.look.label {
        LABEL_DOMINATOR => Some(0),
        LABEL_PIRATE => clan_pirate(v).then_some(1),
        LABEL_MILITARY | LABEL_TRANSPORT => Some(2),
        _ if is_ranger(v) => {
            let pirate_career = crate::gov::main_career(v) == "Pirate";
            let ok = if is_ranger(x) {
                !pirate_career
            } else {
                x.look.label == LABEL_PIRATE && !pirate_career
            };
            ok.then_some(2)
        }
        _ => None,
    }
}

/// Счётчик «побед в текущей системе» помощника за жертву `v` в звезде стороны `side`: рейнджер
/// пиратской карьеры — как пират, «обычные» — только владельца 0…4, станция — если её положение в маске стороны звезды.
fn helper_wins_slot(v: &Ship, side: u8) -> Option<usize> {
    use crate::ai::view::{SIDE_DOMINATORS, SIDE_PIRATES};
    if v.ai.standing == 9 {
        return Some(3);
    }
    if v.is_station() {
        return crate::ai::ranger::standing_in_side_mask(v.ai.standing, side).then_some(
            match side {
                SIDE_DOMINATORS => 0,
                SIDE_PIRATES => 1,
                _ => 2,
            },
        );
    }
    let pirate = v.look.label == LABEL_PIRATE
        || v.look.label == LABEL_RANGER && crate::gov::main_career(v) == "Pirate";
    match v.look.label {
        LABEL_DOMINATOR => Some(0),
        _ if pirate => (v.owner == OWNER_PIRATES).then_some(1),
        _ => (0..=4).contains(&v.owner).then_some(2),
    }
}

/// Счётчик побед по виду жертвы `v`: 1 пиратов —
/// пират, 2 доминаторов — доминатор, 4 мирных — транспорт не клана, 5 военных — военный, 6 рейнджеров — рейнджер не
/// пиратской карьеры, не клана и в рейтинге (`rated`). Сторона сценария (положение 9) и станции — нет.
pub(crate) fn wins_kind(v: &Ship, rated: bool) -> Option<usize> {
    if v.ai.standing == 9 {
        return None;
    }
    victim_kind(v, rated)
}

/// Счётчик вида жертвы `v` без оглядки на её положение.
fn victim_kind(v: &Ship, rated: bool) -> Option<usize> {
    if v.is_station() {
        return None;
    }
    match v.look.label {
        LABEL_DOMINATOR => Some(2),
        LABEL_PIRATE => Some(1),
        LABEL_MILITARY => Some(5),
        LABEL_TRANSPORT => (v.owner != OWNER_PIRATES).then_some(4),
        _ if is_ranger(v) => {
            let ok = crate::gov::main_career(v) != "Pirate" && v.owner != OWNER_PIRATES && rated;
            ok.then_some(6)
        }
        _ => None,
    }
}

pub(crate) fn helper_wins_kind(v: &Ship, rated: bool) -> Option<usize> {
    let pirate_ranger = is_ranger(v) && crate::gov::main_career(v) == "Pirate";
    let kind = if pirate_ranger && !v.is_station() {
        Some(1)
    } else {
        victim_kind(v, rated)
    };
    kind.filter(|k| v.ai.standing != 9 || (4..=6).contains(k))
}

fn hull_size(s: &Ship) -> i32 {
    s.gear
        .equipment
        .iter()
        .find(|i| i.kind == HULL)
        .map_or(0, |h| h.size)
}

/// Предмет в космосе из предмета снаряжения.
fn space_item(it: &GearItem) -> SpaceItem {
    SpaceItem {
        id: it.id,
        kind: it.kind,
        size: it.size,
        owner: it.owner,
        dom_series: it.dom_series,
        // У квестового предмета в космосе может быть своя картинка.
        config_name: it.name.clone(),
        ..SpaceItem::default()
    }
}

/// Нижняя граница приоритета микромодуля с погибшего: `clamp(1, 100)` суммы `Round(remap(Б; 0,5 → 10,
/// 2 → 0))`, `Round(remap(место; 1 → 0, рейнджеров → 10))`, `Round(remap(звание; 0 → 10, 7 → 0))`, `Round(remap(Т;
/// 2 → 20, 7 → 0))` (все — с зажимом) и `Si[−10, 10](з)`.
fn module_floor(
    cfg: &crate::balance::Aftermath,
    share: f64,
    (place, n): (usize, usize),
    rank: u8,
    tech: i32,
    z: u32,
) -> i32 {
    let sum = rd(lerp_clamped(
        share,
        cfg.share_min,
        cfg.share,
        cfg.share_max,
        0.0,
    )) + rd(lerp_clamped(place as f64, 1.0, 0.0, n as f64, cfg.place))
        + rd(lerp_clamped(
            f64::from(rank),
            0.0,
            cfg.rank,
            cfg.rank_max,
            0.0,
        ))
        + rd(lerp_clamped(
            f64::from(tech),
            cfg.tier_min,
            cfg.tech,
            cfg.tier_max,
            0.0,
        ))
        + (z % cfg.options) as i32
        - cfg.offset;
    sum.clamp(1, 100)
}

/// Фильтр опоры «погибший корабль»: у доминатора серии `dominator` — серия в списке серий шаблона (`Blazer`,
/// `Keller`, `Terron` в `Owner`; ни одной — все) и нет `NonKling`, а шаблон без расового ограничения
/// (`RacialRestriction` = 0) — только если его владельцы — только доминаторы или все (расы 0…4 и `PirateClan`; пусто
/// или `Any` — все); у пирата шаблон с расовым ограничением — раса пилота `race` в списке владельцев, без ограничения
/// — годен. «Только особые» отсекает сам выбор.
pub(crate) fn module_ok(m: &crate::shopdata::MicroModule, dominator: Option<u8>, race: u8) -> bool {
    let has = |name: &str| m.owners.iter().any(|t| t.trim() == name);
    match dominator {
        Some(series) => {
            let listed: Vec<u8> = ["Blazer", "Keller", "Terron"]
                .iter()
                .zip(0u8..)
                .filter(|(n, _)| has(n))
                .map(|(_, i)| i)
                .collect();
            let all = m.owners.is_empty()
                || has("Any")
                || ["Maloc", "Peleng", "People", "Fei", "Gaal", "PirateClan"]
                    .iter()
                    .all(|n| has(n));
            let only_dom = ![
                "Maloc",
                "Peleng",
                "People",
                "Fei",
                "Gaal",
                "PirateClan",
                "None",
            ]
            .iter()
            .any(|n| has(n));
            (listed.is_empty() || listed.contains(&series))
                && !has("NonKling")
                && (m.racial || all || only_dom)
        }
        None => !m.racial || m.owner_fits(race),
    }
}

/// Цель сброса груза: «средняя сумма» `К · 0,025 · Ф` с порогом 5000 или «огромная» `К / 15` с порогом
/// 25 000.
fn cargo_goal(balance: &crate::balance::Balance, capital: f64, owner: i32, station: bool) -> f64 {
    let (k, cap) = if station {
        (
            1.0 / balance.aftermath.station_share,
            balance.aftermath.station_cap,
        )
    } else {
        (
            balance.aftermath.cargo_share * balance.economy.owner_price[owner.clamp(0, 7) as usize],
            balance.aftermath.cargo_cap,
        )
    };
    let x = f64::from(rd(capital * k));
    if x > cap {
        cap + f64::from(rd(balance.aftermath.excess * (x - cap)))
    } else {
        x
    }
}

/// Сброс груза к цели `goal`: товар и количество по порядку, не больше трёх. `mid` — текущие средние
/// цены галактики ([`World::goods_mid`]).
pub fn cargo_dump_with(
    balance: &crate::balance::Balance,
    mid: &[f64; 8],
    cargo: &[crate::model::CargoSlot; 8],
    goal: f64,
) -> Vec<(u8, u32)> {
    let mut left: Vec<u32> = cargo.iter().map(|c| c.count).collect();
    let (mut cost, mut dumps) = (0.0, 0);
    let mut out = Vec::new();
    for _ in 0..balance.aftermath.heaps {
        for (t, remaining) in left.iter_mut().enumerate() {
            let c = *remaining;
            if c == 0 {
                continue;
            }
            let f = lerp_clamped(
                f64::from(c) * mid[t],
                (goal / balance.aftermath.cheap).floor(),
                1.0,
                balance.aftermath.dear * goal,
                balance.aftermath.pile,
            );
            let q = (rd(f64::from(c) / f).max(1) as u32).min(c);
            cost += f64::from(q) * mid[t];
            *remaining -= q;
            out.push((t as u8, q));
            dumps += 1;
            if cost > goal || dumps >= balance.aftermath.heaps {
                return out;
            }
        }
    }
    out
}

/// Цена `q` единиц из записи трюма `c`: `Round(f32(f32(сумма
/// стоимости / число) · q))`.
pub fn drop_price(c: &crate::model::CargoSlot, q: u32) -> i32 {
    let unit = (f64::from(c.cost) / f64::from(c.count.max(1))) as f32;
    ((f64::from(unit) * f64::from(q)) as f32).round_ties_even() as i32
}

/// Стопка `q` уходит из записи трюма `c` — выпала или продана: количество −= `q`, сумма
/// стоимости −= цена стопки (округляется списываемое, а не остаток; весь остаток — обе := 0); «куплено» и сумма покупки не трогаются. Итог — цена стопки ([`drop_price`]).
pub fn take_cargo(c: &mut crate::model::CargoSlot, q: u32) -> u32 {
    let price = drop_price(c, q);
    if q >= c.count {
        c.count = 0;
        c.cost = 0;
    } else {
        c.count -= q;
        c.cost = c.cost.wrapping_sub(price);
    }
    price.max(0) as u32
}

impl World {
    /// Средние цены товаров галактики сейчас — `сред[t]` с поправкой на возраст партии.
    pub fn goods_mid(&self) -> [f64; 8] {
        self.price_bounds().map(|b| f64::from(b.mid))
    }

    /// Вид корабля 0…13: станция — 6 + вид станции, игрок — 1, иначе метка списка звезды.
    pub(crate) fn ship_type_n(&self, s: &Ship) -> i32 {
        if s.is_station() {
            let kind = self.station_kind(s.id);
            6 + crate::talk::STATION_KINDS
                .iter()
                .position(|k| *k == kind)
                .unwrap_or(0) as i32
        } else if s.human {
            1
        } else {
            i32::from(s.look.label.min(5))
        }
    }
}

/// Сброс остановлен при оставшемся перегрузе. У дрона нет предела стоянки.
pub(crate) fn stalled_at_dock(days: i32, s: &Ship) -> bool {
    (s.planet.is_some() || s.docked.is_some()) && s.ai.days_docked > days && s.ai.drone.is_none()
}

impl Fight<'_> {
    /// Предмет с признаком уничтожения > 0 губит свой корабль: только корабль в обычном космосе на этом шаге
    /// (взлетевший за сутки — уже там) и только предмет списка снаряжения — трюм и надетое, без артефактов.
    /// Пристыкованный и стоящий на планете пропускаются, носителю из-за гостя ничего нет.
    pub(crate) fn mark_cargo_deaths(&mut self, ids: &[ShipId]) {
        for id in ids.iter().copied().chain(self.order.clone()) {
            // Игроку признак ставится только в сутки, начатые с экрана системы.
            if self.at(id, self.step.get()).is_none() || self.off_map(id) {
                continue;
            }
            if let Some(s) = self.work.get_mut(&id)
                && s.gear.equipment.iter().any(|it| it.destroy > 0)
            {
                s.ai.to_destroy = true;
            }
        }
    }

    /// Погиб напарник игрока или его дрон: кому, кто и ключ текста; корабль
    /// другого вида — ничего. Зовут все гибели, кроме гибели в очереди.
    pub(crate) fn companion_lost(&mut self, t: ShipId) {
        let Some(v) = self.work.get(&t) else {
            return;
        };
        let (to, key) = if let Some(d) = &v.ai.drone {
            (d.master, "GalaxyNews.DeadShip.Tranclucator")
        } else if is_ranger(v) {
            (v.ai.partner, "GalaxyNews.DeadShip.Partner")
        } else if v.look.label == LABEL_PIRATE {
            (v.ai.partner, "GalaxyNews.DeadShip.Pirate")
        } else {
            return;
        };
        if to != 0 && to != t && self.now(to).is_some_and(|p| self.w.is_player_ship(p)) {
            self.out.lost_companions.push((to, t, key));
        }
    }

    /// Событие галактики об убийстве: «хвост жертвы» `v` вокруг данных `mid` о стрелке или
    /// помощнике (`nums`, `names`): числа — вид, звезда, id, владелец жертвы, `mid`, сила % (младший байт), подвид;
    /// тексты — имя жертвы, `names`, полное имя, ключ особого названия вида.
    fn kill_event(&mut self, kind: &str, v: &Ship, nums: &[i32], names: &[String]) {
        let full = {
            let mut f = v.clone();
            if let Some(h) = f.gear.equipment.iter_mut().find(|i| i.kind == HULL) {
                h.hp = h.size;
            }
            crate::ai::power::strength(&View::new(self.w), &f)
        };
        let avg = self.w.ai.avg_strength;
        let pct = if avg > 0.0 { rd(full * 100.0 / avg) } else { 0 };
        let sub = match v.look.dominator {
            Some((k, _)) => i32::from(k),
            None if matches!(
                v.look.label,
                LABEL_TRANSPORT | LABEL_MILITARY | LABEL_PIRATE
            ) =>
            {
                i32::from(v.ai.sub_kind)
            }
            None => 0,
        };
        let mut data = vec![self.w.ship_type_n(v), v.star as i32, v.id as i32, v.owner];
        data.extend_from_slice(nums);
        data.push((pct as u32 & 0xFF) as i32);
        data.push(sub);
        let mut texts = vec![v.name.clone()];
        texts.extend_from_slice(names);
        texts.push(self.w.card_name(v));
        texts.push(v.ai.type_key.clone());
        self.out.galaxy_events.push(crate::aidata::GalaxyEvent {
            kind: kind.into(),
            day: self.w.day as i32,
            data,
            texts,
        });
    }

    /// События убийцы `a`: `PlayerKillsShip` — убийца-игрок, `PlayerCompanionKillsShip` — его
    /// напарник-игрок, `PlayerTranclucatorKillsShip` — стрелок-дрон игрока; `assist` — то же для помощника (`…Assist…`).
    fn kill_events_of(&mut self, a: ShipId, t: ShipId, assist: bool) {
        if a == t {
            return;
        }
        let (Some(x), Some(v)) = (self.work.get(&a).cloned(), self.work.get(&t).cloned()) else {
            return;
        };
        let player = |f: &Self, id: ShipId| {
            f.work
                .get(&id)
                .or_else(|| f.w.ships.get(&id))
                .is_some_and(human)
        };
        let tag = if assist { "Assist" } else { "" };
        if let Some(m) = x.ai.drone.as_ref().map(|d| d.master) {
            if player(self, m) {
                let k = format!("PlayerTranclucator{tag}KillsShip");
                self.kill_event(
                    &k,
                    &v,
                    &[x.id as i32, x.owner],
                    std::slice::from_ref(&x.name),
                );
            }
            return;
        }
        if !ordinary(&x) {
            return;
        }
        if human(&x) {
            self.kill_event(&format!("Player{tag}KillsShip"), &v, &[], &[]);
        }
        if x.ai.partner != 0 && player(self, x.ai.partner) {
            let k = format!("PlayerCompanion{tag}KillsShip");
            let nums = [self.w.ship_type_n(&x), x.id as i32, x.owner];
            self.kill_event(&k, &v, &nums, std::slice::from_ref(&x.name));
        }
    }

    /// Что получает убивший: события, награды, отношения, достижения. `blast` — убил взрыв предмета: ключи убийств и отношения — только самому источнику, без напарника и хозяина
    /// дрона.
    pub(crate) fn kill_credit(&mut self, a: ShipId, t: ShipId, blast: bool) {
        let helpers = self.helpers(a, t);
        self.kill_achievements(a, t, blast);
        // События игроку об убийстве: убийцы — до наград, помощников — после, дрона — после отношений.
        let drone = self.work.get(&a).is_some_and(|x| x.ai.drone.is_some());
        if !drone {
            self.kill_events_of(a, t, false);
        }
        let paid: Vec<ShipId> = (helpers.iter().copied())
            .filter(|h| self.work.get(h).is_some_and(ordinary))
            .collect();
        if self.rewards(a, t, &paid, blast) {
            for h in &helpers {
                self.kill_events_of(*h, t, true);
            }
        }
        // `BERTORSLAYER` (П↑): профиль поднимается до собственного счётчика игрока, когда бертората убил он сам, его
        // напарник или дрон, — после учёта убийства; помощь постороннему ждёт следующего такого раза.
        let bertor = (self.work.get(&t))
            .is_some_and(|v| v.look.dominator.is_some_and(|d| d.0 == 6) && v.ai.standing != 9);
        if bertor {
            for id in self.credited(a, blast) {
                let n = self.now(id).map_or(0, |s| s.ai.dom_wins[6].max(0) as u32);
                self.out.bertor.push((id, n));
            }
        }
        self.blame(a, t, blast);
        if drone && !blast {
            self.kill_events_of(a, t, false);
        }
    }

    /// Смертельное попадание стрелка `a` по `t` на шаге `k`: награды, снятие ссылок звезды, выпадение.
    /// `more_drop` — у смертельного попадания сканерная метка MoreDrop и сканер годен.
    pub(crate) fn on_kill(&mut self, a: ShipId, t: ShipId, k: usize, more_drop: bool) {
        self.kill_credit(a, t, false);
        self.companion_lost(t);
        self.clear_refs(t);
        let Some(mut v) = self.work.remove(&t) else {
            return;
        };
        let pos = self.last_pos_of(&v, k);
        // В момент события 33 погибшего вернёт в бой drop_cancelled, уже без выброшенной вещи.
        self.dropper = t;
        self.falling.push(t);
        if !v.ai.no_drop {
            let mut rng = ShipRng(v.ai.rng);
            for it in std::mem::take(&mut v.ai.sure_drop) {
                self.throw_gear(&mut v, it, pos, k, &mut rng);
            }
            v.ai.rng = rng.0;
        }
        if !human(&v) {
            let killer = self.work.get(&a).is_some_and(crate::combat::dominator);
            // Карта сокровищ — только если стрелок — игрок.
            let player = self.work.get(&a).filter(|s| human(s)).map(|s| s.id);
            // В пороге ценного снаряжения усиленный артефакт стрелка считается дважды.
            let arts = self.work.get(&a).map_or(0, |s| {
                self.w.active_artifacts(s, ART_MORE_DROP)
                    * (1 + usize::from(self.w.art_amplified(s, ART_MORE_DROP)))
            });
            self.drop_all(&mut v, killer, player, (arts, more_drop), pos, k);
        }
        self.dropper = 0;
        self.falling.pop();
        if self.w.ships.contains_key(&t) {
            self.work.insert(t, v);
        }
    }

    /// Положение корабля на шаге `k` (из плана), когда корабль уже вынут из копий.
    fn last_pos_of(&self, v: &Ship, k: usize) -> (f64, f64) {
        match self.plans.get(&v.id) {
            Some(p) => {
                let n = k.min(p.stop.min(p.nodes.len()));
                if n == 0 {
                    (p.start.x, p.start.y)
                } else {
                    (p.nodes[n - 1].x, p.nodes[n - 1].y)
                }
            }
            None => (v.x, v.y),
        }
    }

    fn drop_all(
        &mut self,
        v: &mut Ship,
        by_dominator: bool,
        player: Option<ShipId>,
        extra: (usize, bool),
        pos: (f64, f64),
        k: usize,
    ) {
        let mut rng = ShipRng(v.ai.rng);
        self.cistern(v, pos, k, &mut rng);
        let dominator = v.owner == OWNER_DOMINATORS;
        let capital = f64::from(self.w.ai.avg_capital);
        let mute = v.ai.no_drop;
        if v.is_station() {
            if !mute {
                let goal = cargo_goal(&self.w.rules.balance, capital, v.owner, true);
                self.drop_cargo(v, goal, pos, k, &mut rng);
            }
        } else if self.node_item_count(k) < self.w.rules.balance.aftermath.items
            || dominator
            || self.w.own_script_faction(v.id)
        {
            self.equipment(v, by_dominator, extra, pos, k, &mut rng);
            // Микромодуль пирата клана — после снаряжения.
            if v.look.label == LABEL_PIRATE
                && v.owner == OWNER_PIRATES
                && (u64::from(rng.0) + u64::from(self.w.day))
                    % self.w.rules.balance.aftermath.item_roll
                    == 0
            {
                self.drop_module(v, player, pos, k, &mut rng);
            }
            if dominator {
                self.dominator_drop(v, player, pos, k, &mut rng);
            } else if !mute && matches!(v.look.label, LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE)
            {
                let goal = cargo_goal(&self.w.rules.balance, capital, v.owner, false);
                self.drop_cargo(v, goal, pos, k, &mut rng);
            }
        }
        if mute {
            v.ai.rng = rng.0;
            return;
        }
        // Карта сокровищ — после груза и снаряжения, до артефактов.
        if let Some(pl) = player
            && let Some(map) = self.treasure_map(v, pl)
        {
            self.throw_gear(v, map, pos, k, &mut rng);
        }
        // Артефакты и бесполезные предметы — с последнего к первому.
        // Код может забрать следующую вещь или вернуть выбрасываемую на корабль.
        // Каждый исходный номер рассматриваем один раз, саму вещь берём из свежего списка.
        for arts in [true, false] {
            let eligible = |x: &GearItem| (arts || x.kind == 70) && x.destroy <= 0 && !x.no_drop;
            let items = if arts {
                &v.gear.artifacts
            } else {
                &v.gear.equipment
            };
            let ids: Vec<_> = items
                .iter()
                .rev()
                .filter(|x| eligible(x))
                .map(|x| x.id)
                .collect();
            for id in ids {
                let items = if arts {
                    &mut v.gear.artifacts
                } else {
                    &mut v.gear.equipment
                };
                if let Some(i) = items.iter().rposition(|x| x.id == id && eligible(x)) {
                    let it = items.remove(i);
                    self.throw_gear(v, it, pos, k, &mut rng);
                }
            }
        }
        v.ai.rng = rng.0;
    }

    /// Новый предмет с номером из счётчика «следующий id предмета».
    pub(crate) fn new_item(&mut self, kind: u8, size: i32, owner: u8, count: i32) -> SpaceItem {
        let id = self.out.next_item;
        self.out.next_item = id.wrapping_add(1);
        SpaceItem {
            id,
            kind,
            size,
            owner,
            count,
            ..SpaceItem::default()
        }
    }

    /// Цистерна: `U < 0,5`; `M = I[10, Round(remap(масса корпуса; 200 → 10, 2000 → 150))]`, топливо
    /// `I[1, M]`, ёмкость и масса `5 · ⌊M/5⌋`, цена `10 · ёмкость`.
    fn cistern(&mut self, v: &mut Ship, pos: (f64, f64), k: usize, rng: &mut ShipRng) {
        if rng.unit() >= self.w.rules.balance.aftermath.fuel || self.w.script_text_set(v.id) {
            return;
        }
        let top = rd(lerp_clamped(
            f64::from(hull_size(v)),
            self.w.rules.balance.aftermath.hull_min,
            self.w.rules.balance.aftermath.tank_min,
            self.w.rules.balance.aftermath.hull_max,
            self.w.rules.balance.aftermath.tank_max,
        ))
        .max(self.w.rules.balance.aftermath.tank_floor);
        let m = rng.int(self.w.rules.balance.aftermath.tank_floor, top);
        let fuel = rng.int(1, m);
        let cap = self.w.rules.balance.aftermath.capacity_step
            * (m / self.w.rules.balance.aftermath.capacity_step);
        // У цистерны топливо хранится в собственной записи, а не в количестве
        // стопки. Тяга идёт до M, но после округления ёмкости вмещается лишь cap.
        let mut it = self.new_item(72, cap, v.owner.clamp(0, 255) as u8, 0);
        if v.ai.no_drop {
            return;
        }
        it.dom_series = dom_series(v).unwrap_or(0);
        let gear = GearItem {
            id: it.id,
            kind: it.kind,
            size: cap,
            price: (self.w.rules.balance.aftermath.fuel_price * cap).max(0),
            owner: it.owner,
            dom_series: it.dom_series,
            cap: cap.clamp(0, 255) as u8,
            fuel: fuel.min(cap).max(0) as u32,
            condition: 100.0,
            ..Default::default()
        };
        self.throw_any(v, (it, gear.price), pos, k, rng, Some(gear));
    }

    /// Снаряжение: `Б = U`; при `Б < 0,1` одно ценное (доминатору от доминатора — при `Б < 0,1 / k`),
    /// иначе `n` дешёвых (1 при `Б < 0,85`, иначе 2). Перед дешёвыми — `a` артефактов вида 21 стрелка: `U > 0,6` →
    /// `n + 1`, иначе `U > 0,8 − 0,2 · a · (1 + усиление)` → одно ценное, иначе при MoreDrop `U > 0,9` → одно ценное; затем метка
    /// MoreDrop: `U > 0,6` → `n + 1`. Ценное выбирается сразу, на месте своей тяги.
    fn equipment(
        &mut self,
        v: &mut Ship,
        by_dominator: bool,
        (arts, more_drop): (usize, bool),
        pos: (f64, f64),
        k: usize,
        rng: &mut ShipRng,
    ) {
        let b = rng.unit();
        // Множитель сложности по элементу 7: 0,85 / 1 / 1,15 / 1,3, выше — линейно.
        let dk = self
            .w
            .rules
            .balance
            .difficulty
            .term(self.w.ai.difficulty[7]);
        // Доминатор, убитый доминатором, — оба по виду корабля.
        let dom = crate::combat::dominator(v);
        if b < self.w.rules.balance.aftermath.no_drop
            && (!(dom && by_dominator) || b < self.w.rules.balance.aftermath.no_drop / dk)
        {
            // Без игрока в галактике ценное не выбирается.
            if self.w.ships.values().any(human) {
                self.drop_one(v, true, pos, k, rng);
            }
            return;
        }
        let mut n = if b < self.w.rules.balance.aftermath.double {
            1
        } else {
            self.w.rules.balance.aftermath.double_count
        };
        let players = self.w.ships.values().any(human);
        if arts > 0 {
            let valuable = if rng.unit() > self.w.rules.balance.aftermath.quality {
                n += 1;
                false
            } else {
                rng.unit()
                    > self.w.rules.balance.aftermath.rarity
                        - self.w.rules.balance.aftermath.artifact * arts as f64
                    || (more_drop && rng.unit() > self.w.rules.balance.aftermath.more_rare)
            };
            if valuable && players {
                self.drop_one(v, true, pos, k, rng);
            }
        }
        if more_drop && rng.unit() > self.w.rules.balance.aftermath.more {
            n += 1;
        }
        for _ in 0..n {
            self.drop_one(v, false, pos, k, rng);
        }
    }

    /// Выбор одного предмета снаряжения и выброс.
    fn drop_one(
        &mut self,
        v: &mut Ship,
        valuable: bool,
        pos: (f64, f64),
        k: usize,
        rng: &mut ShipRng,
    ) {
        let m = v.gear.equipment.len();
        if m <= 1 || v.ai.no_drop {
            return;
        }
        let (div, f, c0, c1) = if valuable {
            (
                self.w.rules.balance.aftermath.valuable,
                &self.w.rules.balance.salvage.dom_value,
                self.w.rules.balance.aftermath.value_base,
                self.w.rules.balance.aftermath.value_slope,
            )
        } else {
            (
                self.w.rules.balance.aftermath.common,
                &self.w.rules.balance.salvage.dom_cheap,
                self.w.rules.balance.aftermath.common_base,
                self.w.rules.balance.aftermath.common_slope,
            )
        };
        // Ценность выпадения: `Round(м · К) div 25` (ценное — `div 12`).
        let capital = f64::from(self.w.ai.avg_capital) * self.w.rule_mult(12);
        let unit = f64::from((rd(capital) / div).max(1));
        let dom_k = v.look.dominator.map_or(1.0, |d| f[usize::from(d.0.min(7))]);
        let mut i = rng.int(1, m as i32 - 1) as usize;
        let mut sel: Option<(usize, f64)> = None;
        for _ in 0..m - 1 {
            i = if i >= m - 1 { 1 } else { i + 1 };
            let it = &v.gear.equipment[i];
            if it.destroy > 0 || it.no_drop || it.kind == HULL {
                continue;
            }
            let price = f64::from(it.price);
            let est = price / unit * dom_k;
            if price > self.w.rules.balance.aftermath.price_floor
                && rng.int(1, 100) > rd(100.0 * (c0 - c1 * est).exp())
            {
                continue;
            }
            let take = match sel {
                None => true,
                Some((_, p)) => {
                    let x = rng.real(self.w.rules.balance.aftermath.condition, 1.0) * p;
                    if valuable { price > x } else { price < x }
                }
            };
            if take {
                sel = Some((i, price));
            }
        }
        if let Some((i, _)) = sel {
            let it = v.gear.equipment.remove(i);
            self.throw_gear(v, it, pos, k, rng);
        }
    }

    /// Доминатор: узлы (запас + 1), если `(s + d) mod 2 = 0` или босс, иначе обломки `Remains`;
    /// ещё микромодуль, если `(s + d) mod 47 = 0` — на том же состоянии генератора (узлы и обломки тяг не берут).
    fn dominator_drop(
        &mut self,
        v: &mut Ship,
        player: Option<ShipId>,
        pos: (f64, f64),
        k: usize,
        rng: &mut ShipRng,
    ) {
        let sd = u64::from(rng.0) + u64::from(self.w.day);
        let series = dom_series(v).unwrap_or(0);
        let it = if sd % self.w.rules.balance.aftermath.nodes_roll == 0
            || self.w.ai.bosses.contains(&v.id)
        {
            let n = i32::from(v.ai.nodes) + 1;
            let mut it = self.new_item(69, n, OWNER_DOMINATORS as u8, n);
            it.dom_series = series;
            // Выпавшая из доминатора стопка — «россыпь» 1.
            it.flag = true;
            (it, (self.w.rules.balance.aftermath.node_price * n))
        } else {
            self.remains(v, series)
        };
        if !v.ai.no_drop {
            self.throw_any(v, it, pos, k, rng, None);
        }
        if sd % self.w.rules.balance.aftermath.module_roll == 0 {
            self.drop_module(v, player, pos, k, rng);
        }
    }

    /// Микромодуль с доминатора или пирата клана: шаблон — общим выбором с зерном
    /// `з = id + зерно галактики` и границами `[P, 100]` ([`module_floor`]), фильтр опоры — [`module_ok`]; предмет —
    /// как у награды, владелец 5 и серия погибшего или 7 и «Блазер». «Игрок» для `P` — игрок-убийца,
    /// иначе игрок с наименьшим номером; игроков нет — модуля нет.
    fn drop_module(
        &mut self,
        v: &mut Ship,
        player: Option<ShipId>,
        pos: (f64, f64),
        k: usize,
        rng: &mut ShipRng,
    ) {
        let w = &*self.w;
        let Some(p) = player
            .or_else(|| w.players.values().next().map(|p| p.ship))
            .and_then(|id| w.ships.get(&id))
        else {
            return;
        };
        let dominator = v.owner == OWNER_DOMINATORS;
        let share = f64::from(w.ship_measures(v).wealth_share);
        let (place, n) = w.rating_place(p.id);
        let rank = if dominator {
            p.ai.rank
        } else {
            p.ai.pirate_rank
        };
        let z = v.id.wrapping_add(w.ai.seed as u32);
        let lo = module_floor(
            &self.w.rules.balance.aftermath,
            share,
            (place, n),
            rank,
            crate::shopdata::tech_level(w),
            z,
        );
        let series = dom_series(v).unwrap_or(0);
        let texted = w.script_text_set(v.id);
        let race = v.race.clamp(0, 4) as u8;
        let Some(i) = crate::shopdata::pick_module_by_with(
            &w.rules.balance.stock,
            &w.rules.shop.modules,
            z,
            lo,
            100,
            // Доминатор с непустым текстом фракции скрипта — без отбора по серии.
            |m| dominator && texted || module_ok(m, dominator.then_some(series), race),
        ) else {
            return;
        };
        let id = self.new_item(71, 1, 0, 1).id;
        if v.ai.no_drop {
            return;
        }
        let w = &*self.w;
        let (owner, series) = if dominator {
            (OWNER_DOMINATORS as u8, series)
        } else {
            (OWNER_PIRATES as u8, 0)
        };
        let mut it = w.module_item_id(i, owner, id);
        it.dom_series = series;
        let s = space_item(&it);
        let price = it.price;
        self.throw_any(v, (s, price), pos, k, rng, Some(it));
    }

    /// Обломки доминатора `Remains_<v>`: вариант по зерну погибшего, суткам и серии, масса и цена по номеру
    /// предмета, технологическому уровню галактики и «балансу». Тяг нет.
    fn remains(&mut self, v: &Ship, series: u8) -> (SpaceItem, i32) {
        let w = &*self.w;
        let table = &w.rules.quests.useless;
        let n = (0..)
            .take_while(|k| table.contains_key(&format!("Remains_{k}")))
            .count();
        let var = remains_variant_with(&w.rules.balance.training, v.seed, w.day, series, n, |k| {
            table.get(&format!("Remains_{k}")).map(|u| u.owner.clone())
        });
        let u = table.get(&format!("Remains_{var}"));
        let size = u.map_or(self.w.rules.balance.aftermath.unknown_size, |u| {
            u.size.max(0)
        });
        let cost = match u.map_or("", |u| u.cost.as_str()) {
            "Mini" => Size::Mini,
            "Average" => Size::Average,
            "Big" => Size::Big,
            "Huge" => Size::Huge,
            _ => Size::Small,
        };
        let tech = crate::shopdata::tech_level(w);
        let mut it = self.new_item(70, 0, OWNER_DOMINATORS as u8, 0);
        let w = &*self.w;
        let m = remains_mass(&self.w.rules.balance.aftermath, it.id, size, tech);
        let price = remains_price(
            &self.w.rules.balance.aftermath,
            it.id,
            m,
            tech,
            w.galaxy_money(cost, 2),
            w.rules.balance.difficulty.arcade(w.ai.difficulty[7]),
        );
        it.size = m;
        it.dom_series = series;
        it.config_name = format!("Remains_{var}");
        (it, price.clamp(0, i64::from(i32::MAX)) as i32)
    }

    /// Сброс груза к цели: товар `t` количеством `q`, цена — [`drop_price`]: средняя по сумме стоимости · `q`; трюм — [`take_cargo`].
    fn drop_cargo(
        &mut self,
        v: &mut Ship,
        goal: f64,
        pos: (f64, f64),
        k: usize,
        rng: &mut ShipRng,
    ) {
        let mid = self.w.goods_mid();
        for (t, q) in cargo_dump_with(&self.w.rules.balance, &mid, &v.ai.cargo, goal) {
            let slot = &mut v.ai.cargo[usize::from(t)];
            let q = q.min(slot.count);
            if q == 0 {
                continue;
            }
            let price = take_cargo(slot, q);
            v.gear.cargo = v.gear.cargo.saturating_sub(q);
            let it = self.new_item(t, q as i32, 0, q as i32);
            self.throw_any(v, (it, price as i32), pos, k, rng, None);
        }
    }

    /// Разлёт: точка назначения `x₀ + р·sin а`, `y₀ − р·cos а`, `а = I[0, 360]`, `р = I[100, 200]`; ближе
    /// 10 к предмету звезды (кроме последнего) — новая пара, не больше 17. Путь по шагам до конца суток; внутри
    /// радиуса урона звезды предмет уничтожается.
    /// Когда точка выбрана, источник на время события 33 возвращается в бой.
    fn throw_any(
        &mut self,
        source: &mut Ship,
        (mut item, mut price): (SpaceItem, i32),
        from: (f64, f64),
        k: usize,
        rng: &mut ShipRng,
        mut gear: Option<GearItem>,
    ) {
        let mut to = from;
        let near = self.items.len().saturating_sub(1);
        for _ in 0..self.w.rules.balance.aftermath.throws {
            let a = f64::from(rng.int(0, 360)).to_radians();
            let r = f64::from(rng.int(
                self.w.rules.balance.aftermath.radius_min,
                self.w.rules.balance.aftermath.radius_max,
            ));
            to = (from.0 + r * a.sin(), from.1 - r * a.cos());
            let close = self.items[..near].iter().any(|p| {
                (p.0 - to.0).powi(2) + (p.1 - to.1).powi(2)
                    < self.w.rules.balance.aftermath.distance_sq
            });
            if !close {
                break;
            }
        }
        if self.dropper != 0 && self.drop_cancelled(source, rng, &mut item, &mut price, &mut gear) {
            return;
        }
        // Только после допуска OnDropItem.
        if crate::ai::remembers_drops(source) {
            source.ai.dropped.push(item.id);
        }
        self.fly(item, price, from, to, k);
        if gear.is_some()
            && let Some(d) = self.out.drops.last_mut()
        {
            d.gear = gear;
        }
    }

    /// Событие 33 `OnDropItem` предмета `item`: К корабля [`Fight::dropper`], Д, П. Итог ≠ 0 —
    /// предмет не летит: < 0 — уничтожен (событие 40), > 0 — жив вне корабля и звезды. Что код поменял в предмете, летит с
    /// ним ([`World::dropping`]).
    fn drop_cancelled(
        &mut self,
        source: &mut Ship,
        rng: &mut ShipRng,
        item: &mut SpaceItem,
        price: &mut i32,
        gear: &mut Option<GearItem>,
    ) -> bool {
        let owner = self.dropper;
        let name = gear
            .as_ref()
            .map_or_else(|| item.config_name.clone(), |g| g.name.clone());
        let (kind, id) = (item.kind, item.id);
        let ev = crate::scripts::events::ON_DROP_ITEM;
        if !(self.w.act_takes(source, ev, 0) || self.w.item_takes(kind, &name, id, ev, 0)) {
            return false;
        }
        let was = gear.clone().unwrap_or_else(|| GearItem {
            id,
            kind,
            size: item.size,
            price: *price,
            owner: item.owner,
            dom_series: item.dom_series,
            name: item.config_name.clone(),
            ..GearItem::default()
        });
        let mut now = was.clone();
        // Корабль уже отдал этот предмет. Обработчик может изменить его оставшийся
        // трюм, даже если отменит сам выброс. Продолжаем с состоянием после кода.
        source.ai.rng = rng.0;
        let aboard = self.work.insert(owner, source.clone()).is_some();
        let cancelled = self.with_world(|w| w.act_ready() && w.dropping(ev, owner, &mut now));
        let after = if aboard {
            self.work.get(&owner).cloned()
        } else {
            self.work.remove(&owner)
        };
        if let Some(ship) = after {
            *source = ship;
            rng.0 = source.ai.rng;
        }
        if cancelled {
            return true;
        }
        if now.size != was.size {
            item.size = now.size;
        }
        if now.owner != was.owner {
            item.owner = now.owner;
        }
        if now.name != was.name {
            item.config_name.clone_from(&now.name);
        }
        if now.price != was.price {
            *price = now.price;
        }
        if let Some(g) = gear {
            *g = now;
        }
        false
    }

    /// Предмет, выброшенный на шаге `k`, летит из `from` в `to` до конца суток: на первом проходе
    /// разлёта он только встаёт в точку выброса, дальше сдвигается каждый шаг. Первый проход — последний шаг суток:
    /// остаётся в точке выброса; проходов больше нет — ложится в точку назначения в конце суток. Путь задел радиус урона
    /// звезды — предмет уничтожается (`gone`).
    pub(crate) fn fly(
        &mut self,
        item: SpaceItem,
        price: i32,
        from: (f64, f64),
        to: (f64, f64),
        k: usize,
    ) {
        let first = self.passes.get().max(k);
        let r2 = self.radius * self.radius;
        let (mut to, mut burn) = (to, None);
        if first < self.steps {
            let n = self.steps - 1 - first;
            if n == 0 {
                to = from;
            }
            burn = (0..=n).find(|&j| {
                let f = j as f64 / n.max(1) as f64;
                let p = (from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
                p.0 * p.0 + p.1 * p.1 < r2
            });
        }
        self.node_flights.push((first, burn.map(|j| first + j)));
        let gone = burn.is_some();
        if !gone {
            self.items.push(to);
        }
        self.out.drops.push(Dropped {
            step: k,
            item,
            price,
            from,
            to,
            gone,
            gear: None,
        });
    }

    /// Выброс предмета снаряжения `it` — с полной записью для подбора.
    fn throw_gear(
        &mut self,
        v: &mut Ship,
        it: GearItem,
        from: (f64, f64),
        k: usize,
        rng: &mut ShipRng,
    ) {
        let price = it.price;
        self.throw_any(v, (space_item(&it), price), from, k, rng, Some(it));
    }

    pub(crate) fn drop_cargo_hit(&mut self, t: ShipId, k: usize) {
        let Some(mut v) = self.work.get(&t).cloned() else {
            return;
        };
        let mut rng = ShipRng(v.ai.rng);
        if rng.unit() > self.w.rules.balance.aftermath.cargo_hit && !v.ai.no_drop {
            let goal = self.w.galaxy_money(crate::money::Size::Mini, 2) as f64;
            let pos = self.last_pos(t, k);
            self.dropper = t;
            self.drop_cargo(&mut v, goal, pos, k, &mut rng);
            self.dropper = 0;
        }
        v.ai.rng = rng.0;
        if let Some(s) = self.work.get_mut(&t) {
            s.ai.cargo = v.ai.cargo;
            s.ai.dropped = v.ai.dropped;
            s.gear.cargo = v.gear.cargo;
            s.ai.rng = v.ai.rng;
        }
    }

    /// Длина списка предметов звезды в этот момент: сбитый ракетой или выстрелом предмет уходит
    /// из него сразу, отмеченный взрывом или скриптом — в уборке следующего шага, подобранный крюком — после выстрелов
    /// шага. В items лежат конечные позиции выживших. Обратная поправка нужна только для разлёта.
    pub(crate) fn node_item_count(&self, k: usize) -> usize {
        let mut n = self.items.len();
        let passes = self.passes.get().max(k);
        for &(step, burn) in &self.node_flights {
            match burn {
                None if step >= passes => n = n.saturating_sub(1),
                Some(at) if step < passes && passes <= at => n += 1,
                _ => {}
            }
        }
        n.saturating_sub(self.gone.len())
    }

    /// Куски узлов при несмертельном попадании по доминатору: при `(s + d) mod 4 = 0`
    /// и меньше 25 предметов в звезде — `I[⌊З/8⌋, ⌊З/4⌋] + 1` узлов в разлёт; при сканерной метке DropCargo (`drop`) —
    /// `U > 0,95` и ещё `I[⌊З/4⌋, ⌊З/2⌋] + 1`, без счёта предметов звезды. Запас не уменьшается; `s` — генератор цели.
    /// Запрет сброса (`NoDropToShip`) — кусок остаётся в трюме цели, без разлёта ([`Fight::shed_nodes`]).
    pub(crate) fn node_chunks(&mut self, t: ShipId, k: usize, drop: bool) {
        let Some(mut v) = self.work.get(&t).cloned() else {
            return;
        };
        let mut rng = ShipRng(v.ai.rng);
        let z = i32::from(v.ai.nodes);
        let sd = u64::from(v.ai.rng) + u64::from(self.w.day);
        self.dropper = t;
        if sd % self.w.rules.balance.aftermath.hit_roll == 0
            && self.node_item_count(k) < self.w.rules.balance.aftermath.hit_limit
        {
            let n = rng.int(
                z / self.w.rules.balance.aftermath.divisor_max,
                z / self.w.rules.balance.aftermath.divisor_middle,
            ) + 1;
            self.shed_nodes(&mut v, n, k, &mut rng);
        }
        if drop && rng.unit() > self.w.rules.balance.aftermath.bonus {
            let n = rng.int(
                z / self.w.rules.balance.aftermath.divisor_middle,
                z / self.w.rules.balance.aftermath.divisor_min,
            ) + 1;
            self.shed_nodes(&mut v, n, k, &mut rng);
        }
        self.dropper = 0;
        if let Some(s) = self.work.get_mut(&t) {
            s.ai.rng = rng.0;
        }
    }

    /// Кусок в `n` узлов доминатора `v`: вылетает обычным разлётом, а под запретом сброса остаётся в его трюме —
    /// без тяг разлёта и события 33, с тем же новым номером; вес учтёт следующий пересчёт показателей.
    fn shed_nodes(&mut self, v: &mut Ship, n: i32, k: usize, rng: &mut ShipRng) {
        let mut it = self.new_item(69, n, OWNER_DOMINATORS as u8, n);
        it.dom_series = dom_series(v).unwrap_or(0);
        // Выпавшая из доминатора стопка — «россыпь» 1.
        it.flag = true;
        let price = self.w.rules.balance.aftermath.node_price * n;
        if v.ai.no_drop {
            let gear = GearItem {
                id: it.id,
                kind: it.kind,
                size: n,
                price,
                owner: it.owner,
                dom_series: it.dom_series,
                scatter: true,
                condition: 100.0,
                ..GearItem::default()
            };
            if let Some(s) = self.work.get_mut(&v.id) {
                s.gear.equipment.push(gear.clone());
            }
            self.out.kept_nodes.push((v.id, gear));
            return;
        }
        let pos = self.last_pos(v.id, k);
        self.throw_any(v, (it, price), pos, k, rng, None);
    }

    /// Ключи убийств, «профиль +» 1: `WARRIORKILLS` (военный), `TERRORIST` (центр рейнджеров,
    /// военная, научная, бизнес-станция; медцентр — не в пиратской звезде), `COUNTERTERRORIST` (пиратская база),
    /// `REDKILLS` / `BLUEKILLS` / `GREENKILLS` (доминатор серии Блазера 0, Келлера 1, Террона 2) — убийце-игроку,
    /// игроку-лидеру убийцы и игроку-хозяину дрона-убийцы ([`Self::credited`]), кроме цели в положении сценария (9);
    /// `BLACKHEAD` и `SHIELD` — в учёте убийств ([`Self::rewards`]).
    fn kill_achievements(&mut self, a: ShipId, t: ShipId, blast: bool) {
        let Some(v) = self.work.get(&t) else {
            return;
        };
        let who = self.credited(a, blast);
        if who.is_empty() {
            return;
        }
        let mut keys: Vec<&'static str> = Vec::new();
        if v.ai.standing != 9 {
            if v.look.label == LABEL_MILITARY {
                keys.push("WARRIORKILLS");
            }
            if v.is_station() {
                let pirate_star = self
                    .w
                    .stars
                    .get(&self.star)
                    .is_some_and(|s| s.ai.control[0] == crate::ai::view::SIDE_PIRATES);
                match self.w.station_kind(t) {
                    "PB" => keys.push("COUNTERTERRORIST"),
                    "RC" | "WB" | "SB" | "BK" => keys.push("TERRORIST"),
                    "MC" if !pirate_star => keys.push("TERRORIST"),
                    _ => {}
                }
            }
            if v.look.label == LABEL_DOMINATOR
                && let Some((_, series)) = v.look.dominator
                && let Some(key) = ["REDKILLS", "BLUEKILLS", "GREENKILLS"].get(usize::from(series))
            {
                keys.push(key);
            }
        }
        for id in who {
            for &key in &keys {
                self.out.ach.push((id, key, 1));
            }
        }
    }

    /// Игроки, которым засчитан убитый кораблём `a`: он сам, его напарник и хозяин дрона; у
    /// взрыва предмета (`blast`) — только он сам.
    fn credited(&self, a: ShipId, blast: bool) -> Vec<ShipId> {
        let Some(x) = self.work.get(&a) else {
            return Vec::new();
        };
        let master = x.ai.drone.as_ref().map_or(0, |d| d.master);
        let mut who = Vec::new();
        for id in [a, x.ai.partner, master] {
            if (id == a || !blast) && !who.contains(&id) && self.now(id).is_some_and(human) {
                who.push(id);
            }
        }
        who
    }

    /// Кому отношения за убийство: стрелку-рейнджеру и хозяину-рейнджеру дрона — с силой 1,
    /// напарнику-рейнджеру стрелка — 0,5; за взрыв предмета — только стрелку-рейнджеру. Жертва
    /// привязана к сценарию — никому. Привязки жертвы-игрока здесь считаются, и
    /// достаточно записей любого игрока партии: у вошедших своих нет. Игроку-убийце — по-прежнему, как за рейнджера.
    fn blame(&mut self, a: ShipId, t: ShipId, blast: bool) {
        let (Some(x), Some(v)) = (self.work.get(&a), self.work.get(&t)) else {
            return;
        };
        if self.w.script_bound(v) {
            return;
        }
        // Записи — и в самих скриптах: у партий, сохранённых раньше, гибель игрока стирала их из сводного списка.
        let excused = self.w.is_player_ship(v)
            && (self.w.ships.values())
                .filter(|s| self.w.is_player_ship(s))
                .any(|s| {
                    self.w.script_bound_to(s.id)
                        || self.w.ai.script_ships.iter().any(|b| b.ship == s.id)
                });
        let master = x.ai.drone.as_ref().map_or(0, |d| d.master);
        let all = [(a, 1.0), (x.ai.partner, 0.5), (master, 1.0)];
        for &(id, strength) in &all[..if blast { 1 } else { 3 }] {
            let ranger = self
                .w
                .ai
                .ranger_ids
                .iter()
                .position(|r| id != 0 && *r == id);
            if let Some(i) = ranger
                && let Some(x) = self.w.ships.get(&id).filter(|x| is_ranger(x))
                && (!excused || human(x))
            {
                self.out.kills.push(Kill {
                    killer: id,
                    ranger: i,
                    victim: t,
                    strength,
                });
            }
        }
    }

    /// Помощники: другие «обычные» корабли звезды и дроны-транклюкаторы, которые атакуют погибшего: орудие
    /// с целью на нём, его перехватчики, источник его шока или кислоты. Дрону — только событие, наград нет.
    fn helpers(&self, a: ShipId, t: ShipId) -> Vec<ShipId> {
        use crate::effects::{ACID, SHOCK};
        let hurt = |id: ShipId| {
            self.work.get(&t).is_some_and(|v| {
                v.ai.swarm.1 == id
                    || (v.ai.effects.iter())
                        .any(|e| e.source == id && matches!(e.kind, SHOCK | ACID))
            })
        };
        self.order
            .iter()
            .copied()
            .filter(|&id| id != a && id != t)
            .filter(|id| {
                self.work.get(id).is_some_and(|s| {
                    (ordinary(s) || s.ai.drone.is_some())
                        && crate::ship_talk::in_open_space(s)
                        // Разбитый раньше на этих сутках ещё в звезде, посадка снимает помощь.
                        && self.place(*id, self.step.get(), false).is_some()
                        && (hurt(*id)
                            || s.gear
                                .equipment
                                .iter()
                                .any(|i| i.target == (TARGET_SHIP, t)))
                })
            })
            .collect()
    }

    /// Награды: опыт убийце — одна тяга `I` генератора галактики по виду жертвы (за доминатора и без опыта —
    /// нет); очки звания `Р` убийце, помощникам — `Р div 2 + 1`;
    /// пирату-убийце и пиратам-помощникам давление набега := 0; убийство рейнджером — в отношения; счётчики
    /// побед: «всего» +1 и счётчик вида жертвы ([`wins_kind`]) — убийце и помощникам (убийце — сторона
    /// сценария — только «всего»); опыт `E` и пиратские очки `П` (пирату клана) — убийце, помощникам `div 2 + 1`;
    /// лидеру убийцы в той же звезде в космосе — `Round(E · л / 100)`, `л` = 5 · лидерство, и «+1 в
    /// системе», если там 0. Жертва своей фракции (положение 9) — первая строка таблицы при любом виде корабля, опыт за неё
    /// идёт без деления. `BLACKHEAD` и `SHIELD` — игроку-убийце и игроку-помощнику: первый
    /// растёт вместе с «мирных», второй — за корабль вида «пират» не своей фракции. `true` — награда была: только тогда
    /// обходятся помощники.
    fn rewards(&mut self, a: ShipId, t: ShipId, helpers: &[ShipId], blast: bool) -> bool {
        let (Some(x), Some(v)) = (self.work.get(&a), self.work.get(&t)) else {
            return false;
        };
        if !ordinary(x) {
            return false;
        }
        if x.ai.standing == 9 {
            if let Some(s) = self.work.get_mut(&a) {
                s.ai.wins[0] = s.ai.wins[0].saturating_add(1);
            }
            return false;
        }
        let own = v.ai.standing == 9;
        let points = crate::rank::kill_points_with(v, is_ranger(x), &self.w.rules.balance.rank);
        let base = v.is_station() && self.w.station_kind(t) == "WB";
        let div = match v.look.label {
            // За жертву своей фракции денег лицензии нет.
            _ if own => 0.0,
            _ if base => self.w.rules.balance.aftermath.war_base,
            LABEL_MILITARY if v.ai.sub_kind == 1 => self.w.rules.balance.aftermath.war_base,
            LABEL_MILITARY => self.w.rules.balance.aftermath.military,
            _ => 0.0,
        };
        // Цель задания «уничтожить корабль» не идёт в счёт «в системе», только если попаданием её добил сам игрок, чьё
        // это задание: у взрыва задание засчитано раньше наград. У него самого — кроме военного, у
        // помощников — и военный, у напарника — кроме военного и транспорта.
        let wanted = !blast
            && human(x)
            && !v.is_station()
            && (x.ai.quests.iter())
                .any(|q| q.kind == crate::gov_kinds::KILL && q.target == t && !q.done);
        let own_slot = wins_slot(x, v);
        let counts = |k: &usize, kept: bool| !wanted || kept || !matches!(k, 1 | 2);
        let slot = own_slot.filter(|k| counts(k, v.look.label == LABEL_MILITARY));
        let leader_slot = own_slot.filter(|k| {
            let kept = matches!(v.look.label, LABEL_MILITARY | LABEL_TRANSPORT);
            *k != 3 && counts(k, kept)
        });
        let side = self
            .w
            .stars
            .get(&self.star)
            .map_or(crate::ai::view::SIDE_COALITION, |s| s.ai.control[0]);
        let helper_slot = helper_wins_slot(v, side).filter(|k| counts(k, false));
        let rated = self.w.ai.ranger_ids.contains(&t);
        let kind = wins_kind(v, rated);
        let dom_kind = v.look.dominator.map(|d| usize::from(d.0));
        // Программы-награды военной базы: убийца-игрок (не помощник), любой доминатор.
        if human(x)
            && v.look.label == LABEL_DOMINATOR
            && let Some(d) = dom_kind
        {
            self.out.dom_kills.push((a, d as u8, hull_size(v)));
        }
        let coalition_defeated = self.w.ai.boss_turns.get(13).is_some_and(|d| *d != 0);
        let pirate_base = v.is_station() && self.w.station_kind(t) == "PB";
        let activity = is_ranger(x)
            .then(|| {
                kill_activity(
                    &self.w.rules.balance.aftermath,
                    v,
                    human(x),
                    coalition_defeated,
                    pirate_base,
                )
            })
            .flatten();
        let pirate_victim = is_ranger(v) && crate::gov::main_career(v) == "Pirate";
        let helper_kind = helper_wins_kind(v, rated);
        let exp = match v.look.label {
            _ if own => Some((
                self.w.rules.balance.aftermath.exp_min,
                self.w.rules.balance.aftermath.exp_max,
            )),
            _ if is_ranger(x) && pirate_victim => Some((
                self.w.rules.balance.aftermath.exp_min,
                self.w.rules.balance.aftermath.exp_max,
            )),
            _ if is_ranger(x) && (v.look.label == LABEL_TRANSPORT || is_ranger(v)) => Some((
                self.w.rules.balance.aftermath.peace_min,
                self.w.rules.balance.aftermath.peace_max,
            )),
            LABEL_PIRATE => Some((
                self.w.rules.balance.aftermath.exp_min,
                self.w.rules.balance.aftermath.exp_max,
            )),
            LABEL_MILITARY if x.owner == OWNER_PIRATES => Some((
                self.w.rules.balance.aftermath.exp_min,
                self.w.rules.balance.aftermath.exp_max,
            )),
            _ => None,
        };
        // Опыт `E`: тяга `I` генератора галактики с поправками по жертве; за доминатора — без тяги.
        let mut e = 0;
        if v.look.label == LABEL_DOMINATOR && !own {
            if let Some(d) = dom_kind.filter(|&d| d < 8) {
                // `Э` — сумма уровней или «сила доминаторов» при своих правилах.
                let sum = f64::from(self.w.effective_level());
                e = i64::from(rd(self.w.rules.balance.experience.dom_exp[d]
                    * (self.w.rules.balance.training.base
                        + self.w.rules.balance.training.skill * sum)));
            }
        } else if let Some((lo, hi)) = exp {
            let mut g = ShipRng(self.out.galaxy_rng);
            let i = g.int(lo, hi);
            self.out.galaxy_rng = g.0;
            e = kill_exp_with(v, x, i, pirate_victim, &self.w.rules.balance.training);
        }
        // Облучение: доминатора убил игрок с облучением — `E := Round(прогресс ·
        // E)` до всех раздач (убийце, лидеру, помощникам); при прогрессе 0,5 — вдвое меньше.
        let rad = x.ai.health.radiation.0;
        if e > 0 && human(x) && v.look.label == LABEL_DOMINATOR && rad > 0.0 {
            e = i64::from(rd(rad * e as f64));
        }
        // Род опыта игрока: доминаторы, пираты, прочие.
        let src = match v.look.label {
            LABEL_DOMINATOR => 0,
            LABEL_PIRATE => 1,
            _ if pirate_victim => 1,
            _ => 2,
        };
        // Пиратские очки `П` — только за убийство пиратом клана.
        let pp = if x.owner == OWNER_PIRATES {
            kill_pirate_points(&self.w.rules.balance, v, pirate_victim)
        } else {
            0
        };
        let leader = x.ai.partner;
        // Помощников обходят, только если у убийцы была награда.
        let rewarded = points > 0 || e > 0 || pp > 0;
        let helpers: &[ShipId] = if rewarded { helpers } else { &[] };
        let dominator = v.look.label == LABEL_DOMINATOR;
        let pirate = v.look.label == LABEL_PIRATE && !own;
        for id in std::iter::once(a).chain(helpers.iter().copied()) {
            let Some(s) = self.work.get_mut(&id) else {
                continue;
            };
            if s.look.label == LABEL_PIRATE {
                s.ai.pressure = 0.0;
            }
            // Активность карьеры убийце.
            if id == a
                && let Some((k, n)) = activity
            {
                crate::rank::add_activity(s, k, n);
            }
            // Опыт и пиратские очки: убийце `E` и `П`, помощникам `div 2 + 1`.
            if e > 0 {
                let ei = if id == a {
                    e
                } else {
                    e / self.w.rules.balance.aftermath.assist_exp + 1
                };
                give_exp(self.w.rules.balance.aftermath.fade, s, ei, src, own);
            }
            if pp > 0 && s.owner == OWNER_PIRATES {
                self.w.rules.balance.rank.add_pirate_points(
                    s,
                    if id == a {
                        pp
                    } else {
                        (pp / self.w.rules.balance.aftermath.pirate_divisor)
                            .saturating_add(self.w.rules.balance.aftermath.pirate_extra)
                    },
                );
            }
            // «Победы в текущей системе» — убийце и каждому «обычному» помощнику.
            if let Some(k) = if id == a { slot } else { helper_slot } {
                s.ai.system_wins[k] = s.ai.system_wins[k].saturating_add(1);
            }
            // Счётчики побед: «всего» и по виду жертвы.
            s.ai.wins[0] = s.ai.wins[0].saturating_add(1);
            let kind = if id == a { kind } else { helper_kind };
            if human(s) {
                if kind == Some(4) {
                    self.out.ach.push((id, "BLACKHEAD", 1));
                }
                if pirate {
                    self.out.ach.push((id, "SHIELD", 1));
                }
            }
            if let Some(k) = kind {
                s.ai.wins[k] = s.ai.wins[k].saturating_add(1);
                // Вероломство: сразу после +1, на точном пороге; за рейнджеров — только рейнджеру; раса
                // — владелец корабля; игроку — пузырь.
                if (4..=6).contains(&k) && !coalition_defeated {
                    let (first, mul, kill) = [
                        (
                            self.w.rules.balance.founding.trades,
                            self.w.rules.balance.founding.trades_mul,
                            "Transport",
                        ),
                        (
                            self.w.rules.balance.founding.army,
                            self.w.rules.balance.founding.army_mul,
                            "Warrior",
                        ),
                        (
                            self.w.rules.balance.founding.ranger,
                            self.w.rules.balance.founding.ranger_mul,
                            "Ranger",
                        ),
                    ][k - 4];
                    if (k != 6 || is_ranger(s))
                        && crate::rewards::bad_threshold(
                            s.ai.wins[k],
                            first,
                            mul,
                            self.w.rules.balance.founding.number,
                        )
                        && let Some(m) = self.w.choose_reward_of(
                            s,
                            s.owner.clamp(0, 255) as u8,
                            &["ForPerfidy"],
                            Some(kill),
                        )
                    {
                        crate::rewards::push_reward(s, m);
                        if human(s) {
                            self.out.bad_rewards.push((
                                id,
                                format!("GalaxyNews.BadReward.Kill{kill}"),
                                m,
                            ));
                        }
                    }
                }
                // Игроку — и победа над доминатором его вида.
                if k == 2
                    && human(s)
                    && let Some(d) = dom_kind.filter(|&d| d < 8)
                {
                    s.ai.dom_wins[d] = s.ai.dom_wins[d].saturating_add(1);
                }
            }
        }
        // Деньги пиратской лицензии убийце-игроку: военный — `К / 6000`, военная база —
        // и флагман — `К / 2000`.
        let capital = f64::from(self.w.ai.avg_capital);
        if div > 0.0
            && let Some(s) = self.work.get_mut(&a).filter(|s| s.pirate_licensed())
        {
            let m = &mut s.ai.policies[crate::aidata::LICENSE_MONEY];
            *m = (i64::from(*m) + rd(capital / div) as i64).min(100_000_000) as i32;
        }
        if points > 0 {
            for id in std::iter::once(a).chain(helpers.iter().copied()) {
                let p = if id == a {
                    points
                } else {
                    points / self.w.rules.balance.aftermath.assist_rank + 1
                };
                if let Some(s) = self.work.get_mut(&id) {
                    // «Пора на базу» — при переносе итога боя в мир (`apply_combat`).
                    let _ = self.w.rules.balance.rank.add_rank_points(s, p);
                }
            }
        }
        // Лидеру убийцы в той же звезде в космосе: тот же счётчик «в системе», если там 0 (кроме жертвы
        // своей фракции), очки звания — за доминатора и жертву своей фракции; владелец лидера здесь не проверяется: их получает и пират клана.
        if leader != 0
            && leader != a
            && let Some(l) = self.work.get_mut(&leader)
            && ordinary(l)
            && crate::ship_talk::in_open_space(l)
        {
            if let Some(k) = leader_slot
                && l.ai.system_wins[k] == 0
            {
                l.ai.system_wins[k] = 1;
            }
            if points > 0 && (dominator || own) {
                let p = points / self.w.rules.balance.aftermath.assist_rank + 1;
                self.w.rules.balance.rank.add_leader_points(l, p);
            }
        }
        // Доля опыта лидеру убийцы: он в той же звезде в космосе — `Round(E · л / 100)`,
        // `л` = 0, 5, …, 30 по лидерству 0…6; у лидера-игрока — его счётчиком рода.
        if e > 0 && leader != 0 && leader != a {
            let lead = self
                .work
                .get(&leader)
                .filter(|l| crate::ship_talk::in_open_space(l))
                .map(|l| crate::ai::buy::skill_of(self.w, l, 5).clamp(0, 6));
            if let Some(lv) = lead {
                let share = i64::from(rd(e as f64 * f64::from(5 * lv) / 100.0));
                if share > 0
                    && let Some(l) = self.work.get_mut(&leader)
                {
                    let before = l.ai.exp_src[src];
                    give_exp(self.w.rules.balance.aftermath.fade, l, share, src, own);
                    // Лидер-игрок — событие галактики.
                    if human(l) {
                        let gain = l.ai.exp_src[src] - before;
                        self.out.galaxy_events.push(crate::aidata::GalaxyEvent {
                            texts: Vec::new(),
                            kind: "PlayerGotExpFromPartner".into(),
                            day: self.w.day as i32,
                            data: vec![a as i32, lv, src as i32 + 1, share as i32, gain as i32],
                        });
                    }
                }
            }
        }
        rewarded
    }

    /// Ссылки звезды на погибшего снимаются сразу: цели орудий на него и его собственные, приказ и путь летящих
    /// к нему на стыковку.
    pub(crate) fn clear_refs(&mut self, t: ShipId) {
        self.unplan((TARGET_SHIP, t));
        self.docking_lost(t);
        for (id, s) in self.work.iter_mut() {
            for it in &mut s.gear.equipment {
                if *id == t || it.target == (TARGET_SHIP, t) {
                    it.target = (0, 0);
                }
            }
        }
    }
}

impl World {
    /// Выпавшее — в предметы звезды в точке назначения, в плёнку — «предмет выпал».
    pub(crate) fn put_drops(
        &mut self,
        star: StarId,
        drops: &[Dropped],
        frame_of: &impl Fn(usize) -> u16,
        events: &mut Vec<mv_film::Event>,
    ) {
        // Сгоревшие в радиусе урона звезды — событие 40.
        for d in drops.iter().filter(|d| d.gone) {
            let name = d
                .gear
                .as_ref()
                .map_or(&d.item.config_name, |g| &g.name)
                .clone();
            self.destroyed_event(d.item.kind, &name, d.item.id);
        }
        let Some(st) = self.stars.get_mut(&star) else {
            return;
        };
        for d in drops.iter().filter(|d| !d.gone) {
            if let Some(g) = &d.gear {
                if let Some(d) = self
                    .drone_records
                    .get_mut(&g.id)
                    .and_then(|s| s.ai.drone.as_mut())
                {
                    d.master = 0;
                }
                self.ai.space_gear.insert(g.id, g.clone());
            }
            let mut it = d.item.clone();
            (it.x, it.y) = d.to;
            st.ai.items.push(AiItem {
                id: it.id,
                kind: it.kind,
                x: it.x,
                y: it.y,
                size: it.size,
                price: d.price,
                count: it.count,
            });
            events.push(mv_film::Event {
                frame: frame_of(d.step),
                kind: mv_film::EventKind::ItemDropped {
                    item: it.id,
                    kind: it.kind,
                    from: (d.from.0 as f32, d.from.1 as f32),
                    to: (d.to.0 as f32, d.to.1 as f32),
                },
            });
            st.items.push(it);
        }
    }

    pub(crate) fn kill_relations(&mut self, kill: &Kill, dead: &[ShipId]) {
        let (Some(x), Some(v)) = (self.ships.get(&kill.killer), self.ships.get(&kill.victim))
        else {
            return;
        };
        let npc = !human(x);
        let mut base = kill.strength;
        if v.owner == OWNER_DOMINATORS || v.owner == OWNER_PIRATES {
            base *= self.rules.balance.aftermath.enemy;
        } else if npc {
            base *= self.rules.balance.aftermath.neutral;
        }
        if v.is_station() {
            base *= self.rules.balance.aftermath.base_relation;
        } else if v.look.hull.is_some_and(|h| h.flagship > 0) {
            base *= self.rules.balance.aftermath.other_relation;
        }
        let (stars, taken) = self.kill_stars(x.star, npc);
        let victim_ranger = self.ai.ranger_ids.iter().position(|r| *r == v.id);
        let last = taken.saturating_sub(1).max(1) as f64;
        let mut ship_d: Vec<(ShipId, i32)> = Vec::new();
        let mut planet_d: Vec<(PlanetId, i32)> = Vec::new();
        {
            let view = View::new(self);
            for &(i, sid) in &stars {
                let e = lerp_clamped(
                    i as f64,
                    0.0,
                    self.rules.balance.aftermath.proximity,
                    last,
                    self.rules.balance.aftermath.far,
                ) * base;
                for s in self
                    .ships
                    .in_star(sid)
                    .filter(|s| s.id != v.id && !dead.contains(&s.id))
                {
                    if matches!(s.look.label, LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE) {
                        let d = rd(f64::from(50 - relation(&view, s, v)) * e);
                        ship_d.push((s.id, d));
                    }
                }
                for p in self.planets.values().filter(|p| p.star == sid) {
                    if (0..=4).contains(&p.owner) && !p.ai.faction {
                        let r = self.planet_to_victim(p, v, victim_ranger);
                        planet_d.push((p.id, rd(f64::from(50 - r) * e)));
                    }
                }
            }
            // Главная пиратская: свой вес, владелец не проверяется.
            if let Some(m) = self.planets.values().find(|p| p.ai.main_pirate) {
                let mut e = self.rules.balance.aftermath.pirate_relation * kill.strength;
                let pirate_star = |s: StarId| {
                    self.stars
                        .get(&s)
                        .is_some_and(|st| st.ai.control[0] == SIDE_PIRATES)
                };
                if !pirate_star(v.star) {
                    e *= self.rules.balance.aftermath.outside;
                }
                if v.is_station() {
                    e *= self.rules.balance.aftermath.loss_base;
                } else if v.owner != OWNER_PIRATES {
                    e *= self.rules.balance.aftermath.loss_ship;
                }
                if npc {
                    e *= self.rules.balance.aftermath.npc;
                }
                let calm = self.stars.get(&x.star).is_none_or(|st| !st.ai.battle);
                if self.ai.boss_turns.get(13).is_some_and(|d| *d != 0) && calm {
                    e *= self.rules.balance.aftermath.calm;
                }
                let r = self.planet_to_victim(m, v, victim_ranger);
                planet_d.push((m.id, rd(f64::from(50 - r) * e)));
            }
            // Родная планета жертвы (коалиции, звезда без своей фракции) — без веса.
            if let Some(h) = self.planets.get(&v.ai.home)
                && (0..=4).contains(&h.owner)
                && !h.ai.faction
            {
                let r = self.planet_to_victim(h, v, victim_ranger);
                planet_d.push((
                    h.id,
                    rd(f64::from(50 - r) / self.rules.balance.founding.relation_div),
                ));
            }
        }
        // Изменения — обычным правилом: корабли — правилом корабля (обаяние убийцы
        // при Δ > 0, зажим, враг при < 10), планеты — правилом планеты.
        let Some(to) = self.ai.ranger_ids.get(kill.ranger).copied() else {
            return;
        };
        for (id, d) in ship_d {
            self.bump_relation(id, to, d);
        }
        for (id, d) in planet_d {
            self.player_relation_add(id, to, d);
        }
    }

    /// Штраф репутации за вымогательство: вымогатель-рейнджер
    /// `ext` получил выкуп от `victim`. Пиратская активность вымогателя +8 (игрок) или +1 (NPC); звёзды — первые
    /// `n div 3 + 1` по расстоянию от его звезды (своя первая), годна звезда коалиции без своей фракции или звезда в бою;
    /// вес `э = remap(i; 0 → 0,3, последняя → 0,05)`, ×0,1 у NPC, `i` — номер среди всех взятых. Рейнджеры, транспорты
    /// и пираты звезды (в его звезде — кроме вымогателя и жертвы): отношение к вымогателю `+= Round((50 − отношение к
    /// жертве) · э)` правилом корабля; планеты коалиции без своей фракции — так же правилом планеты; в конце главная
    /// пиратская +1.
    pub(crate) fn extortion_relations(&mut self, ext: ShipId, victim: ShipId) {
        let (Some(x), Some(v)) = (self.ships.get(&ext), self.ships.get(&victim)) else {
            return;
        };
        let npc = !human(x);
        let home = x.star;
        let mut all: Vec<(f64, StarId)> = self
            .stars
            .keys()
            .map(|&s| (self.star_dist(home, s).unwrap_or(f64::MAX), s))
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let take = (all.len() / self.rules.balance.aftermath.reach + 1).min(all.len());
        let last = take.saturating_sub(1).max(1) as f64;
        let k = if npc {
            self.rules.balance.aftermath.extortion_npc
        } else {
            1.0
        };
        let mut ship_d: Vec<(ShipId, i32)> = Vec::new();
        let mut planet_d: Vec<(PlanetId, i32)> = Vec::new();
        {
            let view = View::new(self);
            for (i, (_, sid)) in all.into_iter().take(take).enumerate() {
                let good = self.stars.get(&sid).is_some_and(|st| {
                    (st.ai.control[0] == crate::ai::view::SIDE_COALITION && !st.ai.faction)
                        || st.ai.battle
                });
                if !good {
                    continue;
                }
                let e = lerp_clamped(
                    i as f64,
                    0.0,
                    self.rules.balance.aftermath.near_ext,
                    last,
                    self.rules.balance.aftermath.far_ext,
                ) * k;
                for s in self.ships.in_star(sid) {
                    if sid == home && (s.id == ext || s.id == victim) {
                        continue;
                    }
                    if matches!(s.look.label, LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE) {
                        ship_d.push((s.id, rd(f64::from(50 - relation(&view, s, v)) * e)));
                    }
                }
                for p in self.planets.values().filter(|p| p.star == sid) {
                    if (0..=4).contains(&p.owner) && !p.ai.faction {
                        let r = self.planet_to_victim(p, v, None);
                        planet_d.push((p.id, rd(f64::from(50 - r) * e)));
                    }
                }
            }
        }
        if let Some(a) = self.ships.get_mut(&ext) {
            crate::rank::add_activity(
                a,
                crate::rank::PIRATE,
                if npc {
                    1
                } else {
                    self.rules.balance.aftermath.extortion
                },
            );
        }
        for (id, d) in ship_d {
            self.bump_relation(id, ext, d);
        }
        for (id, d) in planet_d {
            self.player_relation_add(id, ext, d);
        }
        if let Some(m) = self
            .planets
            .values()
            .find(|p| p.ai.main_pirate)
            .map(|p| p.id)
        {
            self.player_relation_add(m, ext, 1);
        }
    }

    /// Отношение планеты к жертве убийства: видимое отношение планеты к кораблю любого вида — с проверкой положения в звезде и правилами вида.
    fn planet_to_victim(&self, p: &Planet, v: &Ship, _victim_ranger: Option<usize>) -> i32 {
        crate::ai::ranger::planet_relation_any(&crate::ai::view::View::new(self), p, v)
    }

    /// Звёзды для отношений по расстоянию от `from` (своя первая), без доминаторских не в бою, с номером среди
    /// всех взятых; второе — сколько звёзд взято.
    fn kill_stars(&self, from: StarId, npc: bool) -> (Vec<(usize, StarId)>, usize) {
        let mut all: Vec<(f64, StarId)> = self
            .stars
            .keys()
            .map(|&s| (self.star_dist(from, s).unwrap_or(f64::MAX), s))
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let take = (if npc {
            all.len() / self.rules.balance.aftermath.reach + 1
        } else {
            all.len()
        })
        .min(all.len());
        let stars = all
            .into_iter()
            .take(take)
            .enumerate()
            .map(|(i, (_, s))| (i, s))
            .filter(|(_, s)| {
                self.stars
                    .get(s)
                    .is_some_and(|st| st.ai.control[0] != SIDE_DOMINATORS || st.ai.battle)
            })
            .collect();
        (stars, take)
    }

    /// Конец суток звезды: пристыкованные к погибшим погибают; погибшие уходят из мира со снятием
    /// ссылок галактики; корабль человека переносится к месту воскрешения.
    /// Спасённые (п. 5) не уходят из мира: итог — их переходы в звёзды назначения (переносятся в конце суток, как
    /// ушедшие в гипер).
    pub(crate) fn star_deaths(
        &mut self,
        star: StarId,
        dead: &[(ShipId, usize)],
    ) -> Vec<(ShipId, StarId)> {
        if dead.is_empty() {
            return Vec::new();
        }
        // Спасение погибших рейнджеров (п. 5): игрок есть, но не в этой звезде; по порядку списка звезды.
        let mut rescued: Vec<(ShipId, StarId)> = Vec::new();
        let any_player = self.ships.values().any(|s| self.is_player_ship(s));
        let here = self.ships.in_star(star).any(|s| self.is_player_ship(s));
        if any_player && !here {
            let mut order: Vec<ShipId> = dead.iter().map(|d| d.0).collect();
            order.sort_by_key(|id| self.ships.get(id).map(|s| s.list_pos));
            for id in order {
                if let Some(to) = self.rescue_ranger(id) {
                    rescued.push((id, to));
                }
            }
        }
        let mut gone: Vec<ShipId> = dead
            .iter()
            .map(|d| d.0)
            .filter(|id| !rescued.iter().any(|r| r.0 == *id))
            .collect();
        // Цепочки стыковок: обход сначала после каждого нового погибшего.
        loop {
            let Some(id) = self
                .ships
                .in_star(star)
                .filter(|s| !gone.contains(&s.id))
                .find(|s| s.docked.is_some_and(|d| gone.contains(&d)))
                .map(|s| s.id)
            else {
                break;
            };
            // Событие 61 без объектов до `прочность := 0`.
            let none = mv_script::Value::Dword(0);
            self.ship_event(id, crate::scripts::events::ON_DEATH, none.clone(), none, 0);
            if let Some(h) = self
                .ships
                .get_mut(&id)
                .and_then(|s| s.gear.equipment.iter_mut().find(|i| i.kind == HULL))
            {
                h.hp = 0;
            }
            // Причина гибели игрока — «погибла станция».
            if let Some(s) = self.ships.get_mut(&id)
                && s.ai.death_cause == 0
            {
                s.ai.death_cause = crate::aidata::DEATH_STATION;
            }
            gone.push(id);
        }
        // Кто погиб у причала или на планете: гибель станции снимет стыковку раньше, чем дойдёт очередь до игрока.
        let berthed: std::collections::BTreeSet<ShipId> = (gone.iter().copied())
            .filter(|id| {
                (self.ships.get(id)).is_some_and(|s| s.planet.is_some() || s.docked.is_some())
            })
            .collect();
        let mut storage = false;
        for id in gone {
            let Some(is_human) = self.ships.get(&id).map(human) else {
                continue;
            };
            // Задания игроков: цель уничтожения, охраняемый корабль, транспорт в охраняемой звезде.
            self.quest_ship_died(id);
            // День высадки снимает только гибель Террона от урона.
            // После победы в планетарном бою работает очередь уничтожения.
            if id != 0
                && id == self.ai.bosses[2]
                && self.ai.boss_turns.len() > 2
                && !self.ships.get(&id).is_some_and(crate::dom_program::doomed)
            {
                self.ai.boss_turns[2] = 0;
            }
            self.forget_refs(id);
            // Перехватчики от него и на него.
            self.swarm_forget(id);
            if is_human {
                self.player_dies(id, !berthed.contains(&id));
            } else {
                self.forget_kind(id);
                // Предметы погибшего уничтожены вместе с ним — событие 40.
                if let Some(s) = self.ships.remove(&id) {
                    self.ship_items_gone(&s);
                    if s.is_station() {
                        self.ruins_destroyed_event(&s);
                    }
                    storage |= self.storage_lost(id)
                        || s.is_station()
                        || s.ai.drone.as_ref().is_some_and(|d| {
                            self.ships
                                .get(&d.master)
                                .is_some_and(|owner| self.is_player_ship(owner))
                        });
                }
            }
        }
        // Один раз после всех погибших звезды: сортировка списка и страницы.
        if storage {
            self.sort_storage();
            self.rebuild_party_storage();
        }
        rescued
    }

    /// Игроки звезды `star`, чьи сутки идут на планете или у станции (не взлетают).
    pub(crate) fn seated_players(&self, star: StarId) -> Vec<ShipId> {
        (self.ships.in_star(star))
            .filter(|s| self.is_player_ship(s) && (s.planet.is_some() || s.docked.is_some()))
            .filter(|s| s.order.kind != OrderKind::TakeOff)
            .map(|s| s.id)
            .collect()
    }

    /// [`World::star_deaths`] конца суток звезды. Игроку, который разбит скриптом и простоял эти сутки на планете или у
    /// станции (`seated`), без записанной причины — `PlanetCaptured`, текст `LossInPlanet`; `<Planet>` — его планета, у станции пусто.
    pub(crate) fn star_day_deaths(
        &mut self,
        star: StarId,
        dead: &[(ShipId, usize)],
        seated: &[ShipId],
    ) -> Vec<(ShipId, StarId)> {
        let mut lost = Vec::new();
        for &id in seated.iter().filter(|id| dead.iter().any(|d| d.0 == **id)) {
            let Some(s) = self.ships.get_mut(&id).filter(|s| s.ai.death_cause == 0) else {
                continue;
            };
            s.ai.death_cause = crate::aidata::DEATH_PLANET;
            let planet = s.planet.and_then(|p| self.planets.get(&p));
            let name = planet.map_or_else(String::new, |p| p.name.clone());
            let factions = planet.map_or_else(Vec::new, |p| {
                let star = self.stars.get(&p.star);
                vec![
                    p.ai.faction_name.clone(),
                    star.map(|s| s.ai.faction_name.clone()).unwrap_or_default(),
                ]
            });
            lost.push((id, name, factions));
        }
        let rescued = self.star_deaths(star, dead);
        for (id, name, factions) in lost {
            for p in self.players.values_mut().filter(|p| p.ship == id) {
                p.death_planet.clone_from(&name);
                p.death_factions.clone_from(&factions);
            }
        }
        rescued
    }

    /// Склад игроков у убранного корабля или станции `id`: записи снимаются с
    /// последней к первой, предметы уничтожаются без возмещения. `true` — записи были.
    fn storage_lost(&mut self, id: ShipId) -> bool {
        let here = |kind: u8, place: u32| kind != 0 && place == id;
        let goods = self.storage.len();
        self.storage.retain(|g| !here(g.place_kind, g.place));
        let mut lost = Vec::new();
        for i in (0..self.stored_items.len()).rev() {
            let (kind, place) = (self.stored_items[i].place_kind, self.stored_items[i].place);
            if here(kind, place) {
                lost.push(self.stored_items.remove(i).item);
            }
        }
        for it in &lost {
            // Дрон, упакованный в артефакт, пропадает вместе с ним.
            self.drone_lost(it.id);
            self.destroyed_gear(it);
        }
        goods != self.storage.len() || !lost.is_empty()
    }

    /// Прежние сохранения движка: склад у станций, которых уже нет, и доминион погибшей базы.
    pub(crate) fn forget_lost_stations(&mut self) {
        let known: std::collections::BTreeSet<ShipId> = (self.ships.keys().copied())
            .chain(self.garrison.values().flatten().map(|s| s.id))
            .chain(self.drone_records.values().map(|s| s.id))
            .chain(self.bridges.values().map(|b| b.station.id))
            .collect();
        let lost = |kind: u8, place: u32| kind != 0 && !known.contains(&place);
        let rows = self.storage.len() + self.stored_items.len();
        self.storage.retain(|g| !lost(g.place_kind, g.place));
        let mut items = Vec::new();
        self.stored_items.retain(|s| {
            let gone = lost(s.place_kind, s.place);
            if gone {
                items.push(s.item.id);
            }
            !gone
        });
        for id in items {
            // Дрон, упакованный в артефакт, пропадает вместе с ним.
            self.drone_lost(id);
        }
        // Страницы склада уже построены при подключении текстов — заново, без убранных записей.
        if rows != self.storage.len() + self.stored_items.len() {
            self.sort_storage();
            self.rebuild_party_storage();
        }
        for st in self.stars.values_mut() {
            if st.ai.dominion != 0 && !known.contains(&st.ai.dominion) {
                st.ai.dominion = 0;
            }
        }
    }

    /// Спасение погибшего рейнджера `id`. Спасению мешают задание игрока, напарник-игрок,
    /// привязка к скрипту, абсолютный приказ или очередь гибели. Дальше проверяются `U < 0,002` (ГПСЧ
    /// рейнджера); «дней без игрока» < 20; `звёзд коалиции · 2,5 < рейнджеров рейтинга` и место > 10. Звезда — по
    /// порядку: не своя, коалиция, без фракции и боя, без игроков, рейнджеров в космосе < 3; ближе прежней лучшей — при `I[0, 1]
    /// = 0` (первая годная — без тяги). Планета — первая с владельцем 0…4 или 7. Перенос: приказ «нет», цель приказа —
    /// звезда, ссылки кораблей звезды (следование, посадка, цели орудий) сняты, на планете, корпус — вес div 2, деньги
    /// `+ (К − богатство) div 2` при `К div 2 > богатство`.
    pub(crate) fn rescue_ranger(&mut self, id: ShipId) -> Option<StarId> {
        let s = self.ships.get(&id)?;
        if s.look.label != LABEL_RANGER || self.is_player_ship(s) {
            return None;
        }
        let held = self
            .ships
            .values()
            .filter(|p| self.is_player_ship(p))
            .any(|p| {
                p.ai.quests
                    .iter()
                    .any(|q| matches!(q.kind, 1 | 4) && q.target == id)
                    || (!s.name.is_empty()
                        && p.ai
                            .old_quests
                            .last()
                            .is_some_and(|q| q.text.contains(&s.name)))
            });
        let partner = self
            .ships
            .get(&s.ai.partner)
            .is_some_and(|p| self.is_player_ship(p));
        let script = s.ai.script_absolute != 0 || self.script_bound(s) || self.script_bound_to(id);
        if held || partner || script || s.ai.to_destroy {
            return None;
        }
        let from = s.star;
        let no_player_days = s.ai.no_player_days;
        let mut rng = ShipRng(s.ai.rng);
        let lucky = rng.unit() < self.rules.balance.aftermath.luck;
        let coalition = self
            .stars
            .values()
            .filter(|st| st.ai.control[0] == SIDE_COALITION)
            .count();
        let (place, rated) = self.rating_place(id);
        let mut to = None;
        if !lucky
            && no_player_days >= self.rules.balance.aftermath.away
            && !((coalition as f64) * self.rules.balance.aftermath.density < rated as f64
                && place > self.rules.balance.aftermath.rating)
        {
            let fs = self.stars.get(&from)?;
            let (fx, fy) = (fs.x as f32, fs.y as f32);
            let mut best_d = 1e20f32;
            for st in self.stars.values() {
                if st.id == from
                    || st.ai.control[0] != SIDE_COALITION
                    || st.ai.faction
                    || st.ai.battle
                {
                    continue;
                }
                // Счётчик рейнджеров звезды (с игроками) — только корабли в космосе: не на планете, не пристыкованные,
                // не в гипере.
                let mut rangers = 0;
                let mut player = false;
                for x in self.ships.in_star(st.id) {
                    let p = self.is_player_ship(x);
                    player |= p;
                    let in_space = x.planet.is_none() && x.docked.is_none() && !x.hyper;
                    if in_space && (p || x.look.label == LABEL_RANGER) {
                        rangers += 1;
                    }
                }
                if player || rangers >= self.rules.balance.aftermath.max_rangers {
                    continue;
                }
                let d = (st.x as f32 - fx).powi(2) + (st.y as f32 - fy).powi(2);
                if d < best_d && (to.is_none() || rng.int(0, 1) == 0) {
                    to = Some(st.id);
                    best_d = d;
                }
            }
        }
        if let Some(s) = self.ships.get_mut(&id) {
            s.ai.rng = rng.0;
        }
        let to = to?;
        let planet = self.stars.get(&to)?.planets.iter().copied().find(|p| {
            self.planets
                .get(p)
                .is_some_and(|p| (0..=4).contains(&p.owner) || p.owner == OWNER_PIRATES)
        })?;
        self.ships.get_mut(&id)?.order = Order::none();
        for (kind, factor) in [
            (TANK, self.rules.balance.aftermath.tank),
            (ENGINE, self.rules.balance.aftermath.engine),
        ] {
            let ship = &self.ships[&id];
            if ship
                .gear
                .equipment
                .iter()
                .any(|it| it.kind == kind && it.installed)
            {
                continue;
            }
            let owner = ship.owner.clamp(0, 7) as u8;
            let block = crate::ai::shop::GEAR_BLOCKS[usize::from(kind - TANK)];
            let base = self
                .rules
                .shop
                .item_avg_size
                .get(block)
                .copied()
                .unwrap_or(40.0);
            let item_id = self.take_item_id();
            let mut item = crate::birth::gear(
                &View::new(self),
                kind,
                0,
                1,
                rd(base * factor),
                owner,
                item_id,
            );
            item.installed = true;
            let ship = self.ships.get_mut(&id)?;
            ship.gear.equipment.push(item);
            ship.ai.speed_recalc = true;
        }
        // Уход из звезды — его и тех, кто в него сел: они живы, стыковка остаётся, и
        // звезду они сменят вместе с ним ([`World::move_to_star`]). Точка и режим снятых приказов прежние.
        let riders = self.whole_riders(from, id);
        self.leave_star(from, &[vec![id], riders].concat());
        let k = i64::from(self.ai.avg_capital);
        let s = self.ships.get_mut(&id)?;
        s.order.obj = 0;
        s.ai.absolute = false;
        // Погиб в те же сутки, когда уходил в гипер: на планете он уже не в гипере.
        s.hyper = false;
        s.docked = None;
        s.planet = Some(planet);
        if let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL) {
            h.hp = h.size / self.rules.balance.aftermath.hull;
        }
        let wealth = crate::ai::items::current_wealth(s) as i64;
        if k / self.rules.balance.aftermath.aid > wealth {
            s.ai.money = (i64::from(s.ai.money) + (k - wealth) / self.rules.balance.aftermath.aid)
                .clamp(0, i64::from(u32::MAX)) as u32;
        }
        Some(to)
    }

    /// Пузырь вида 0 игроку `sid` о гибели напарника или дрона `dead`: вариант
    /// текста — с офсетом `зерно погибшего + N div 11`, подстановки жёлтым.
    pub(crate) fn companion_lost_message(&mut self, sid: ShipId, dead: ShipId, key: &str) {
        let Some(v) = self.ships.get(&dead) else {
            return;
        };
        let offset = v
            .seed
            .wrapping_add(self.day / self.rules.balance.aftermath.companion_period)
            as i32;
        let subs = [
            ("Date", self.date_text(i64::from(self.day))),
            ("Star", self.star_name(v.star)),
            ("Name", v.name.clone()),
            ("FullName", self.card_name(v)),
        ];
        let text = self.news_text(key, offset, &subs);
        self.upsert_message(sid, "", 0, self.day as i32, text);
    }

    /// Ссылки галактики на погибшего: «враг», «перемирие», напарник, «пристыкован к», цель приказа, цели
    /// орудий, группы, сценарии, последняя стыковка у босса и станции, доминион звёзд у станции.
    pub(crate) fn forget_refs(&mut self, id: ShipId) {
        let boss = self.ai.bosses.contains(&id);
        let station = self.ships.get(&id).is_some_and(Ship::is_station);
        // Игрок остаётся в мире и возвращается к своим дронам.
        let stays = self.ships.get(&id).is_some_and(human);
        if !stays {
            for s in self
                .ships
                .values_mut()
                .chain(self.drone_records.values_mut())
            {
                if let Some(d) = s.ai.drone.as_mut().filter(|d| d.master == id) {
                    d.master = 0;
                    d.follow = false;
                }
            }
        }
        // Без этого созвездие навсегда считается занятым базой `CB`.
        if station {
            for st in self.stars.values_mut().filter(|st| st.ai.dominion == id) {
                st.ai.dominion = 0;
            }
        }
        for s in self.ships.values_mut().filter(|s| s.id != id) {
            let ai = &mut s.ai;
            ai.player_truces.retain(|&other| other != id);
            for r in [&mut ai.enemy, &mut ai.truce] {
                if *r == id {
                    *r = 0;
                }
            }
            if ai.partner == id {
                ai.partner = 0;
                ai.partner_days = 0;
            }
            // Погибший пират-напарник уходит из списка игрока.
            ai.pirate_partners.retain(|p| *p != id);
            if (boss || station) && ai.last_station == id {
                ai.last_station = 0;
            }
            if s.docked == Some(id) {
                s.docked = None;
            }
            let o = s.order;
            let on_ship = match o.kind {
                OrderKind::Follow => o.obj == id,
                OrderKind::Land => o.obj == (OBJ_SHIP_BIT | id),
                _ => false,
            };
            // Приказ к погибшему снимается: вид и объект — 0; состояние и точка остаются.
            // Снятый приказ теряет и признак «абсолютный» (сейвы: приказ к погибшему, ставший «нет», — 8 из 8 без признака;
            // `r007tape_A` 350: пираты 412, 698, 751 следовали за погибшими 1354 и 1350).
            if on_ship {
                s.order.kind = OrderKind::None;
                s.order.obj = 0;
                s.ai.absolute = false;
            }
            for it in &mut s.gear.equipment {
                if it.target == (TARGET_SHIP, id) {
                    it.target = (0, 0);
                }
            }
        }
        // Ракеты всех звёзд: пустивший, цель и прежняя цель.
        for m in self.stars.values_mut().flat_map(|s| s.missiles.iter_mut()) {
            m.forget_ship(id);
        }
        for g in &mut self.ai.groups {
            g.ships.retain(|s| *s != id);
        }
        // Записи игрока в группах скриптов остаются, как и в самих скриптах: он вернётся в мир.
        if !stays {
            self.ai.script_ships.retain(|s| s.ship != id);
        }
        // Оклик без ответа, чей автор или цель исчезли, показать нельзя, а игрока он держал бы «не готовым».
        (self.ai.hails).retain(|h| h.answer.is_some() || (h.from != id && h.target != id));
    }

    /// Списки и счётчики по виду погибшего: рейнджер — из списка рейнджеров и из массивов отношений;
    /// транспорт и пират — счётчики галактики (поля 32–34 корня).
    pub(crate) fn forget_kind(&mut self, id: ShipId) {
        // Выдающийся торговец, пират или воин — место освобождается.
        for k in self.ai.outstanding.iter_mut().filter(|k| **k == id) {
            *k = 0;
        }
        let Some(s) = self.ships.get(&id) else {
            return;
        };
        match s.look.label {
            LABEL_RANGER => {
                if let Some(i) = self.ai.ranger_ids.iter().position(|r| *r == id) {
                    if let Some(home) = self.planets.get_mut(&s.ai.home) {
                        home.ai.home_rangers = home.ai.home_rangers.saturating_sub(1);
                    }
                    self.ai.ranger_ids.remove(i);
                    self.recount_rating();
                    self.recount_without(id);
                    for x in self.ships.values_mut() {
                        if i < x.ai.relations.len() {
                            x.ai.relations.remove(i);
                        }
                    }
                    for p in self.planets.values_mut() {
                        if i < p.ai.relations.len() {
                            p.ai.relations.remove(i);
                        }
                    }
                }
            }
            LABEL_TRANSPORT => {
                self.ai.pirate_counts[2] = self.ai.pirate_counts[2].saturating_sub(1);
            }
            LABEL_PIRATE => {
                let i = usize::from(s.owner == OWNER_PIRATES);
                self.ai.pirate_counts[i] = self.ai.pirate_counts[i].saturating_sub(1);
            }
            _ => {}
        }
    }

    /// Гибель корабля человека: ничего не выпало; в конце суток — к месту воскрешения с корпусом 1,
    /// у игрока признак «погиб» с номером суток.
    pub(crate) fn player_death(&mut self, id: ShipId) {
        let in_space = self.ships.get(&id).is_some_and(crate::targets::in_space);
        self.player_dies(id, in_space);
    }

    /// То же; `in_space` — погиб в космосе, а не на планете и не вместе со станцией. Корабль уже погибшего и ждущего
    /// спасения гибнет ещё раз (у него отняли место воскрешения) — его только переносят: капсула, штраф, причина и день
    /// первой гибели прежние.
    fn player_dies(&mut self, id: ShipId, in_space: bool) {
        let again = (self.players.values()).any(|p| p.ship == id && p.dead.is_some());
        // Мостик погибшего закрыт: режим, оставшийся открытым, глотал бы «конец хода» после воскрешения.
        self.bridge_landed(id);
        // При захвате планеты forget_refs не вызывается. Договоры найма заканчиваются
        // при любой гибели лидера, места пиратов освобождаются.
        for s in self.ships.values_mut().filter(|s| s.ai.partner == id) {
            s.ai.partner = 0;
            s.ai.partner_days = 0;
        }
        // Собственный корпус — первый до разбора обломков, у купленного нет флага installed.
        let own_hull = self
            .ships
            .get(&id)
            .and_then(|s| crate::shipcmd::own_hull(&s.gear.equipment));
        // Штраф партии: обломки, капсула, сумма — пока корабль на месте гибели.
        if !again {
            self.death_penalty_at_death(
                id,
                in_space && self.ships.get(&id).is_some_and(|s| !s.hyper),
            );
        }
        self.end_hunt(None, id);
        // Сбит в космосе в те же сутки, когда ушёл в дыру: боя в ней нет — иначе игрок выигрывал его уже погибшим и после
        // победы видел экран гибели.
        self.arcade_calls.retain(|c| c.owner != id);
        let place = self.ships.get(&id).and_then(|s| self.respawn_place(s));
        let day = self.day;
        // Причина и медполис — для экрана гибели; причина корабля снимается.
        let death = self.ships.get_mut(&id).map_or((0, false), |s| {
            let cause = std::mem::take(&mut s.ai.death_cause);
            s.ai.to_destroy = false;
            s.ai.route_star = 0;
            s.ai.pirate_partners.clear();
            (cause, s.ai.policies[crate::aidata::POLICY_MED] > 0)
        });
        // Экран гибели с медполисом (выплата 20 000) — `INSURANCE`.
        if death.1 && !again {
            self.ach_once(id, "INSURANCE");
        }
        for p in self.players.values_mut().filter(|p| p.ship == id) {
            if !again {
                p.dead = Some(day);
                p.death = death;
                p.death_planet.clear();
                p.death_factions.clear();
            }
            p.ready = false;
            p.auto = false;
        }
        let pos = place.map(|pl| match pl {
            Place::Station(st) => self.ships.get(&st).map(|x| (x.star, x.x, x.y)),
            Place::Planet(p) => self.planets.get(&p).map(|x| (x.star, 0.0, 0.0)),
        });
        let Some(s) = self.ships.get_mut(&id) else {
            return;
        };
        // После разбора обломков в трюме мог остаться один запасной корпус.
        if let Some(h) = s
            .gear
            .equipment
            .iter_mut()
            .find(|i| i.kind == HULL && Some(i.id) == own_hull)
        {
            h.hp = 1;
        }
        s.order = Order::none();
        s.hyper = false;
        if let (Some(pl), Some(Some((star, x, y)))) = (place, pos) {
            s.star = star;
            match pl {
                Place::Station(st) => {
                    s.docked = Some(st);
                    s.planet = None;
                    (s.x, s.y) = (x, y);
                }
                Place::Planet(p) => {
                    s.planet = Some(p);
                    s.docked = None;
                }
            }
        }
    }

    /// Место воскрешения: ближайший по расстоянию между звёздами центр рейнджеров в звезде не под
    /// властью доминаторов (пирату — пиратская база, нет её — центр рейнджеров); нет ни одного — жилая планета
    /// коалиции в такой звезде, выбор от номера суток.
    fn respawn_place(&self, s: &Ship) -> Option<Place> {
        let free = |star: StarId| {
            self.stars
                .get(&star)
                .is_some_and(|st| st.ai.control[0] != SIDE_DOMINATORS)
        };
        let nearest = |kind: i32| {
            self.ships
                .values()
                .filter(|x| x.ship_type == kind && x.is_station() && !x.hyper && free(x.star))
                .filter(|x| crate::targets::hull_hp(x).is_some_and(|hp| hp > 0))
                .min_by(|a, b| {
                    let d = |x: &Ship| self.star_dist(s.star, x.star).unwrap_or(f64::MAX);
                    d(a).total_cmp(&d(b)).then(a.id.cmp(&b.id))
                })
                .map(|x| x.id)
        };
        let pirate = s.owner == OWNER_PIRATES;
        let station = if pirate { nearest(PIRATE_BASE) } else { None };
        if let Some(st) = station.or_else(|| nearest(RANGER_CENTER)) {
            return Some(Place::Station(st));
        }
        let planets: Vec<PlanetId> = self
            .planets
            .values()
            .filter(|p| (0..=4).contains(&p.owner) && !p.no_landing && free(p.star))
            .map(|p| p.id)
            .collect();
        (!planets.is_empty()).then(|| Place::Planet(planets[self.day as usize % planets.len()]))
    }
}

/// Место воскрешения: станция (корабль пристыкован) или планета.
#[derive(Clone, Copy)]
enum Place {
    Station(ShipId),
    Planet(PlanetId),
}

/// Сброс без модов, по справочным ценам.
pub fn cargo_dump(cargo: &[crate::model::CargoSlot; 8], goal: f64) -> Vec<(u8, u32)> {
    let balance = crate::balance::Balance::default();
    let mid = balance.economy.base.map(|b| b.2);
    cargo_dump_with(&balance, &mid, cargo, goal)
}
