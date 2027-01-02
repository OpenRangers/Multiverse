//! Хвост суток жилой планеты после технологии: недельное обновление магазина и гарнизон.
//!
//! Недельное обновление: в недельный день — целевое число, удаление, решение о добавлении, вид нового предмета,
//! предмет «для игрока» и выброс похожего. Гарнизон: у каждого воина (по убыванию `id`) — `U1` и
//! набор с покупкой, `U2`, редкие проверки при малой доле звёзд коалиции, в патрульный день — ещё два набора.
//!
//! В партии:
//! - «игрок» — корабль `local_ship`, иначе первый корабль игрока по номеру;
//! - патрульный день — две покупки.

use super::buy::{offer_item, purchase, purchase_kit};
use super::rng::ShipRng;
use super::shop::{
    GEAR_TOKENS, OFFER_HULL, OFFER_WEAPON, Offer, Seller, TECH_CONSTELLATION, hull_type, level,
    main_pirate_special, maker_owner, ordinary_module, planet_base, weapon_special,
};
use super::view::{OWNER_PIRATES, View};
use crate::model::*;
use crate::shopdata::{ModuleItem, SpecialPlace, pick_series_with};
use crate::speed::{WEAPON_FIRST, WEAPON_LAST, lerp_clamped};

/// `Si(a, b, s) = a + s mod (b − a + 1)`.
fn si(a: i32, b: i32, s: u32) -> i32 {
    a + (s % (b - a + 1).max(1) as u32) as i32
}

/// `SU(шаг(x))`, `шаг(x) = x·7981 + 567`.
fn su_step(x: u32) -> f64 {
    f64::from(si(1, 1000, x.wrapping_mul(7981).wrapping_add(567))) / 1000.0
}

/// Квота вида `t` (42…52) расы `r`: для 51, 52 — первые числа следующей строки (у гаал — 4 и 2).
fn quota_with(supply: &crate::balance::Supply, r: usize, t: u8) -> usize {
    let i = usize::from(t - 42);
    if i < 9 {
        return usize::from(supply.quota[r][i]);
    }
    match supply.quota.get(r + 1) {
        Some(row) => usize::from(row[i - 9]),
        None => supply.tail[i - 9],
    }
}

/// Для 50 считают все орудия. Обычная игра для 51 и 52 считает ровно этот вид,
/// SRU — все орудия и здесь. Сами квоты остаются раздельными.
fn count_kind(shop: &[GearItem], t: u8, sru: bool) -> usize {
    shop.iter()
        .filter(|i| {
            if t == OFFER_WEAPON || (sru && matches!(t, 51 | 52)) {
                (WEAPON_FIRST..=WEAPON_LAST).contains(&i.kind)
            } else {
                i.kind == t
            }
        })
        .count()
}

/// Целевое число магазина `Ц`.
fn target_with(
    supply: &crate::balance::Supply,
    p: &Planet,
    n: u32,
    cfg: &crate::balance::Weekly,
) -> usize {
    let r = p.race.clamp(0, 4) as usize;
    let sum: u32 = supply.quota[r].iter().map(|&x| u32::from(x)).sum();
    let k = lerp_clamped(
        f64::from(p.econ.population),
        cfg.pop_min,
        cfg.small,
        cfg.pop_max,
        cfg.large,
    );
    let delta = si(
        -cfg.spread,
        cfg.spread,
        (p.seed as u32).wrapping_sub(n).wrapping_mul(1_011_011),
    );
    let mut c = (k * f64::from(sum)).round_ties_even() as i32 + delta;
    match p.econ.economy {
        0 => c -= cfg.cut,
        2 => c += cfg.add,
        _ => {}
    }
    c.clamp(cfg.minimum, cfg.maximum) as usize
}

/// Недельный день магазина: `(N + зерно) mod 7 = 0` по знаковой сумме —
/// у беззнаковой `2³² mod 7 = 4` сдвигает день у планет с отрицательным зерном.
fn weekly_day_with(period: i32, n: u32, seed: i32) -> bool {
    (n as i32).wrapping_add(seed) % period == 0
}

/// Недельное обновление магазина планеты `p`; `rng` — генератор планеты, `n` — номер дня. Итог — убранные
/// предметы: они уничтожены, событие 40 им шлёт вызывающий.
pub(crate) fn weekly_shop(
    w: &mut World,
    p: &mut Planet,
    n: u32,
    rng: &mut ShipRng,
) -> Vec<GearItem> {
    let mut gone = Vec::new();
    let mode = p.ai.flags & 0b11;
    // Доминаторская (владелец 5) зовёт сюда сама после проб `U < 0,7` и `U < 0,2`, пиратская
    // (владелец 7) — после пробы `U < 0,5`.
    if (!(0..=5).contains(&p.owner) && p.owner != OWNER_PIRATES) || (mode != 0 && mode != 2) {
        return gone;
    }
    let seed = p.seed as u32;
    if !weekly_day_with(w.rules.balance.supply.period, n, p.seed) {
        return gone;
    }
    let main = p.ai.main_pirate;
    let cfg = &w.rules.balance.weekly;
    let c = target_with(&w.rules.balance.supply, p, n, cfg);
    if c <= p.shop.len() && (main || su_step(n.wrapping_add(seed).wrapping_add(17)) < cfg.remove) {
        let i = si(0, p.shop.len() as i32 - 1, n.wrapping_mul(seed)) as usize;
        if p.shop.get(i).is_some_and(|x| !scripted(w, x)) {
            gone.push(p.shop.remove(i));
        }
    }
    let add = (c >= p.shop.len() && su_step(n.wrapping_add(seed)) < cfg.supply)
        || rng.int(1, 100) < cfg.roll
        || main;
    if !add {
        return gone;
    }
    let r = p.race.clamp(0, 4) as usize;
    let mut t = OFFER_HULL;
    for a in 1u32.. {
        t = si(
            42,
            52,
            n.wrapping_mul(seed).wrapping_mul(175).wrapping_add(a),
        ) as u8;
        if a > cfg.tries
            || count_kind(&p.shop, t, w.sru_shop) < quota_with(&w.rules.balance.supply, r, t)
        {
            break;
        }
    }
    let Some(mut item) = player_item(w, p, t, rng) else {
        w.script_log.push(format!(
            "недельный магазин {}: предмет вида {t} не создан",
            p.id
        ));
        return gone;
    };
    item.installed = false;
    item.cell = 0;
    let new_id = item.id;
    p.shop.push(item);
    let len = p.shop.len();
    let new = &p.shop[len - 1];
    let mut i = rng.int(0, len as i32 - 1) as usize;
    for _ in 0..len {
        i = (i + 1) % len;
        let x = &p.shop[i];
        if x.id != new_id && similar(w, x, new) {
            gone.push(p.shop.remove(i));
            break;
        }
    }
    gone
}

/// Предмет магазина защищён от удаления именованной привязкой к скрипту; имя блока, безымянная привязка, запрет выброса и
/// своя фракция не защищают.
pub(crate) fn scripted(w: &World, it: &GearItem) -> bool {
    it.id != 0 && crate::aim::named_script_item(w, it.id)
}

pub(crate) fn similar(w: &World, x: &GearItem, new: &GearItem) -> bool {
    x.kind == new.kind && x.tech == new.tech && !scripted(w, x)
}

/// Корабль «игрока», от которого считается предмет.
fn player_ship(w: &World) -> Option<&Ship> {
    w.local_ship
        .and_then(|id| w.ships.get(&id))
        .or_else(|| w.ships.values().find(|s| s.player.is_some()))
}

fn player_item(w: &mut World, p: &Planet, t: u8, rng: &mut ShipRng) -> Option<GearItem> {
    let id = w.take_item_id();
    let mut grng = ShipRng(w.ai.rng);
    let mut v = View::new(w);
    v.tech = crate::shopdata::tech_level(w);
    let tables = &v.w.rules.shop;
    let tech = v.tech;
    let r = p.race.clamp(0, 4) as usize;
    let inv = |i: usize| i32::from(p.econ.inventions[i]);
    let in20 =
        v.w.stars
            .get(&p.star)
            .is_some_and(|st| st.ai.constellation == TECH_CONSTELLATION);
    let fix = |m: i32| if in20 { m.max(tech) } else { m };
    let pirate = p.owner == OWNER_PIRATES;
    let main = pirate && p.ai.main_pirate;
    let maker = maker_owner(p, r);
    let mut o = Offer {
        kind: t.min(OFFER_WEAPON),
        weapon: 0,
        level: 1,
        size: 1,
        owner: r as u8,
        hull_type: 0,
        hull_special: None,
        series: -1,
        special: None,
        upgrade: 100,
        mm: None,
        id,
        station: 0,
        condition: 100,
        pirate_built: pirate,
    };
    let item = if t == OFFER_HULL {
        let x = hull_type(&v.w.rules.balance.stock, rng, p);
        let main_hull = p.ai.main_pirate;
        if rng.unit() < w.rules.balance.weekly.random_owner || main_hull {
            o.owner = rng.int(0, 4) as u8;
        }
        let modules = if main_hull {
            super::shop::pirate_hull_module
        } else {
            super::shop::planet_hull_module
        };
        let (module, skip_series) = modules(&v, p, rng, o.owner, pirate);
        o.hull_special = module;
        let base = player_ship(v.w)
            .and_then(|s| v.hull(s))
            .cloned()
            .unwrap_or(GearItem {
                kind: crate::speed::HULL,
                size: tables
                    .item_avg_size
                    .get("Hull")
                    .copied()
                    .unwrap_or(500.0)
                    .round_ties_even() as i32,
                ..GearItem::default()
            });
        if !skip_series {
            o.series = pick_series_with(
                (tables, &v.w.rules.balance.economy.market),
                &mut grng,
                o.owner,
                x,
                tech,
                1,
                100,
            );
        }
        o.hull_type = x;
        o.level = level(&v.w.rules.balance.stock, rng, inv(0));
        o.size = super::shop::hull_size(rng, &v, &base, x, false, tech);
        o.upgrade = super::shop::improve_roll(tables, rng, o.hull_special);
        if main_hull {
            o.mm = ordinary_module(
                &v.w.rules.balance.stock,
                rng,
                tables,
                tech,
                (
                    &["Hull"],
                    ModuleItem {
                        pirate_built: pirate,
                        ..v.w.module_offer(o.owner, o.hull_special)
                    },
                ),
                planet_base(p),
            );
        }
        offer_item(&v, &o)
    } else if t < OFFER_WEAPON {
        let gi = usize::from(t - 43);
        let block = super::shop::GEAR_BLOCKS[gi];
        let base = tables.item_avg_size.get(block).copied().unwrap_or(40.0);
        o.owner = maker;
        o.level = level(&v.w.rules.balance.stock, rng, fix(inv(usize::from(t - 42))));
        o.size = super::shop::size(&v.w.rules.balance.stock, rng, base, false);
        o.special = Some(if main {
            let pick = main_pirate_special(
                &v.w.rules.balance.stock,
                rng,
                tables,
                &[GEAR_TOKENS[gi]],
                maker,
                false,
                inv(7),
            );
            (0, pick.map(|m| m as i32))
        } else {
            let tokens = &[GEAR_TOKENS[gi]];
            let (roll, pick) = super::shop::planet_special(v.w, rng, tokens, maker, false, inv(7));
            (roll, pick.map(|m| m as i32))
        });
        let place = o.special.and_then(|(_, m)| m);
        o.upgrade = super::shop::improve_roll(tables, rng, place.map(ModRef::at_place));
        o.mm = main
            .then(|| {
                ordinary_module(
                    &v.w.rules.balance.stock,
                    rng,
                    tables,
                    tech,
                    (
                        &[GEAR_TOKENS[gi]],
                        v.w.module_offer_at(maker, o.special.and_then(|(_, m)| m)),
                    ),
                    planet_base(p),
                )
            })
            .flatten();
        offer_item(&v, &o)
    } else {
        // Допуск орудий как у рейнджера: на пиратской планете — и пиратские 16…18.
        let access = super::shop::planet_access(p.owner, crate::ai::view::LABEL_RANGER);
        let k = v.w.weapon_pool().pick(access, 1, inv(7), rng.0);
        let _ = rng.int(0, 1);
        let lv = level(
            &v.w.rules.balance.stock,
            rng,
            fix(inv(7).min(inv(v.w.weapon_invention(k)))),
        );
        let base = v.w.weapon_avg_size(k);
        o.owner = maker;
        o.weapon = k;
        o.level = lv;
        o.size = super::shop::size(&v.w.rules.balance.stock, rng, base, false);
        o.special = Some(if main {
            // Главная пиратская — без пробы, сразу выбор.
            let pick = weapon_special(v.w, rng, SpecialPlace::MainPirate, k, maker, inv(7));
            (0, pick)
        } else {
            let a = rng.int(1, 100);
            let pick = (a <= v.w.akrin())
                .then(|| weapon_special(v.w, rng, SpecialPlace::Planet, k, maker, inv(7)));
            (a, pick.flatten())
        });
        let place = o.special.and_then(|(_, m)| m);
        o.upgrade = super::shop::improve_roll(tables, rng, place.map(ModRef::at_place));
        let tokens = v.w.weapon_tokens(k);
        let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
        o.mm = main
            .then(|| {
                ordinary_module(
                    &v.w.rules.balance.stock,
                    rng,
                    tables,
                    tech,
                    (
                        &tokens,
                        v.w.module_offer_at(maker, o.special.and_then(|(_, m)| m)),
                    ),
                    planet_base(p),
                )
            })
            .flatten();
        offer_item(&v, &o)
    };
    w.ai.rng = grng.0;
    item
}

/// Гарнизон планеты `p`: в звезде без враждебных — тяги и покупки воинов с конца списка планеты,
/// затем взлёт в патруль; у флагмана сразу после него — выбор родной планеты ([`super::flag_home::rebind`]). У воина,
/// севшего сегодня, `U1` и `U2` нет. Редкое событие `U2 < 0,02` — [`garrison_rare`].
pub(crate) fn garrison_day(w: &mut World, p: &mut Planet, n: u32, rng: &mut ShipRng) {
    let mut ids: Vec<ShipId> = w
        .garrison
        .get(&p.id)
        .map(|l| {
            l.iter()
                .filter(|s| super::galaxy::free_guard(w, s, p.id))
                .map(|s| s.id)
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() || super::galaxy::alarm(w, p.star, p) {
        return;
    }
    ids.reverse();
    // Целый процент от всех звёзд, и со своей фракцией.
    let pct = super::galaxy::coalition_percent(w);
    for id in ids {
        let today = w.garrisoned_today.remove(&id) == Some(w.day);
        if !today && rng.unit() < w.rules.balance.garrison.buy {
            garrison_buy(w, p, id, rng);
        }
        if !today && rng.unit() < w.rules.balance.garrison.rare {
            garrison_rare(w, p, id, pct, rng);
        }
        // Две независимые проверки после редкого события.
        if pct <= w.rules.balance.garrison.weak_share
            && rng.unit() < w.rules.balance.garrison.rare_chance
        {
            support_guard(w, p, id, rng, false);
        }
        if pct <= w.rules.balance.garrison.last_share
            && rng.unit() < w.rules.balance.garrison.last_chance
        {
            support_guard(w, p, id, rng, true);
        }
        if garrison_ship(w, p.id, id).is_some_and(|s| super::galaxy::patrol_here(w, s, p, n)) {
            garrison_buy(w, p, id, rng);
            garrison_buy(w, p, id, rng);
            super::galaxy::launch_patrol(w, p, id);
        }
    }
}

fn garrison_rare(w: &mut World, p: &mut Planet, id: ShipId, pct: f64, rng: &mut ShipRng) {
    let Some(mut s) = garrison_ship(w, p.id, id).cloned() else {
        return;
    };
    let before = guard_codes(w, &s);
    let measures = w.measure_ship(&s);
    s.ai.measures = Some(measures);
    let to_avg = f64::from(measures.average_share);
    let wealth = f64::from(measures.wealth_share);
    let k = i64::from(w.ai.max_capital);
    let mut money = 0i64;
    if wealth < w.rules.balance.garrison.wealth || to_avg < w.rules.balance.garrison.average {
        money += if rng.unit() < w.rules.balance.garrison.small_grant {
            (k / w.rules.balance.garrison.small_div).clamp(
                w.rules.balance.garrison.small_min,
                w.rules.balance.garrison.small_max,
            )
        } else {
            (k / w.rules.balance.garrison.large_div).clamp(
                w.rules.balance.garrison.large_min,
                w.rules.balance.garrison.large_max,
            )
        };
    }
    if pct <= w.rules.balance.garrison.weak_share && wealth < w.rules.balance.garrison.poor {
        money += (k / w.rules.balance.garrison.extra_div).clamp(
            w.rules.balance.garrison.extra_min,
            w.rules.balance.garrison.extra_max,
        );
    }
    s.ai.money = (i64::from(s.ai.money) + money).clamp(0, i64::from(u32::MAX)) as u32;
    buy_garrison_equipment(w, p, &mut s, rng, true);
    // Доля силы сейчас: её меняют покупка комплекта, лишнее орудие и микромодуль (раскладки снаряжения).
    let share = |s: &Ship| s.ai.measures.map_or(0.0, |m| f64::from(m.strength_share));
    let strength = share(&s);
    let extra = s.ai.sub_kind != 1
        && (strength < w.rules.balance.garrison.weak
            || rng.unit() < w.rules.balance.garrison.bonus);
    if extra {
        garrison_extra_weapon(w, p, &mut s, strength);
        s.ai.measures = Some(w.measure_ship(&s));
    }
    let improve = share(&s) < w.rules.balance.garrison.upgrade
        && rng.unit() < w.rules.balance.garrison.improve;
    // Само улучшение доли не меняет — только поставленный при нём микромодуль.
    if improve && improve_guard(w, p, &mut s) {
        s.ai.measures = Some(w.measure_ship(&s));
    }
    let exp = if share(&s) < w.rules.balance.garrison.teach
        && rng.unit() < w.rules.balance.garrison.training
    {
        i64::from(rng.int(
            w.rules.balance.garrison.experience_min,
            w.rules.balance.garrison.experience_max,
        ))
    } else {
        0
    };
    if exp > 0 {
        s.ai.exp += exp;
        s.ai.free_exp += exp;
        let v = View::new(w);
        super::buy::train_skills(&v, &mut s);
    }
    s.ai.measures = Some(w.measure_ship(&s));
    w.script_log.push(format!(
        "гарнизон {}: редкое событие воина {id}: +{money} денег, опыт {exp}, улучшение {improve}, лишнее орудие {extra}",
        p.id
    ));
    store_guard(w, p.id, s, before);
}

/// Воин до дел гарнизона — если в мире есть коды действий предметов.
fn guard_codes(w: &World, s: &Ship) -> Option<Ship> {
    w.act_ready().then(|| s.clone())
}

/// Воин `s` после дел — на место в гарнизон планеты `p`; события его раскладок.
fn store_guard(w: &mut World, p: PlanetId, mut s: Ship, before: Option<Ship>) {
    let log = std::mem::take(&mut s.ai.wear_log);
    let now = before.is_some().then(|| s.clone());
    if let Some(guard) = w
        .garrison
        .get_mut(&p)
        .and_then(|list| list.iter_mut().find(|x| x.id == s.id))
    {
        *guard = s;
    }
    if let (Some(b), Some(n)) = (before, now) {
        w.wear_events(&b, &n, &log);
    }
}

/// `true` — поставлен микромодуль.
fn improve_guard(w: &World, p: &mut Planet, s: &mut Ship) -> bool {
    let v = View::new(w);
    let mut srng = ShipRng(s.ai.rng);
    let module = super::progress::improve_pass(&v, s, &mut srng);
    if module {
        super::buy::arrange(&v, s);
        if let Some(sale) = super::overload::sell_at(&v, s, Seller::Planet(p), None) {
            apply_garrison_sale(p, s, sale);
        }
        World::sync_hull_look(s);
    }
    s.ai.rng = srng.0;
    module
}

fn support_guard(w: &mut World, p: &mut Planet, id: ShipId, rng: &mut ShipRng, restock: bool) {
    let Some(mut s) = garrison_ship(w, p.id, id).cloned() else {
        return;
    };
    let before = guard_codes(w, &s);
    if restock {
        buy_garrison_equipment(w, p, &mut s, rng, false);
        buy_garrison_equipment(w, p, &mut s, rng, true);
    }
    // Одно улучшение запомненную силу не меняет — только покупка и раскладка после модуля.
    if improve_guard(w, p, &mut s) || restock {
        s.ai.measures = Some(w.measure_ship(&s));
    }
    store_guard(w, p.id, s, before);
}

fn garrison_extra_weapon(w: &mut World, planet: &mut Planet, ship: &mut Ship, strength: f64) {
    let id = w.take_item_id();
    let view = View::new(w);
    let player_share = player_ship(w).map_or(0.0, |s| f64::from(w.ship_measures(s).strength_share));
    let mut rng = ShipRng(ship.ai.rng);
    if super::progress::build_extra_weapon(&view, ship, &mut rng, player_share, strength, id) {
        super::buy::arrange(&view, ship);
        if let Some(sale) = super::overload::sell_at(&view, ship, Seller::Planet(planet), None) {
            apply_garrison_sale(planet, ship, sale);
        }
    }
    super::buy::arrange(&view, ship);
    super::progress::sell_excess_equipment(&view, ship);
    if let Some(sale) = super::trade::sell_overload(&view, ship, Some(Seller::Planet(planet)), None)
    {
        apply_garrison_sale(planet, ship, sale);
    }
    World::sync_hull_look(ship);
    ship.ai.rng = rng.0;
}

fn apply_garrison_sale(planet: &mut Planet, ship: &mut Ship, sale: super::trade::Trade) {
    ship.ai.money = sale.money;
    ship.ai.cargo = sale.cargo;
    ship.gear.cargo = sale.weight;
    for (slot, delta) in planet.econ.market.iter_mut().zip(sale.stock) {
        slot.count = slot.count.saturating_add(delta);
    }
}

fn garrison_ship(w: &World, planet: PlanetId, id: ShipId) -> Option<&Ship> {
    w.garrison.get(&planet)?.iter().find(|s| s.id == id)
}

/// Набор предложений воину гарнизона с повтором по выручке: генератор планеты — `rng`, галактики — мира.
fn garrison_buy(w: &mut World, p: &mut Planet, id: ShipId, rng: &mut ShipRng) {
    let Some(mut s) = garrison_ship(w, p.id, id).cloned() else {
        return;
    };
    let before = guard_codes(w, &s);
    buy_garrison_equipment(w, p, &mut s, rng, false);
    store_guard(w, p.id, s, before);
}

fn buy_garrison_equipment(
    w: &mut World,
    p: &mut Planet,
    s: &mut Ship,
    rng: &mut ShipRng,
    kit_only: bool,
) {
    p.ai.rng = rng.0;
    let (sets, bought) = {
        let mut v = View::new(w);
        v.tech = crate::shopdata::tech_level(w).max(1);
        if kit_only {
            purchase_kit(&v, s, Seller::Planet(p))
        } else {
            purchase(&v, s, Seller::Planet(p), false)
        }
    };
    if let Some(last) = sets.last() {
        rng.0 = last.planet_rng;
        w.ai.rng = last.galaxy_rng;
    }
    let Some(b) = bought else {
        return;
    };
    w.ai.next_item_id = w.ai.next_item_id.max(b.next_item_id);
    // «ИИ покупает в магазинах»: вызов планеты не принудительный — купленное уходит из её магазина.
    p.shop.retain(|i| !b.taken.contains(&i.id));
    s.gear.equipment = b.equipment;
    if let Some(a) = b.artifacts {
        s.gear.artifacts = a;
    }
    let mut log = b.wear_log;
    s.ai.wear_log.append(&mut log);
    World::sync_hull_look(s);
    s.ai.money = b.money;
    s.ai.wealth = b.wealth;
    s.ai.smooth = b.smooth;
    if let Some(n) = b.nodes_in {
        n.apply(s);
    }
    s.ai.measures = Some(w.measure_ship(s));
}
