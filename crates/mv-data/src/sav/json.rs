use super::model::{
    Asteroid, BlackHole, Equip, Item, MarketSlot, Module, Planet, Projectile, Ship, SpaceImage,
    Star,
};
use super::{MotionCfg, Save};
use serde_json::{Map, Value, json};

/// Схема слепка.
pub const SCHEMA: &str = "mv-p0-world-7";

/// Множитель перевода «физических» координат астероида в единицы системы.
const ASTEROID_SCALE: f64 = 6e-9;

/// Рынок: 8 записей в порядке видов товара 0–7.
fn market(m: &[MarketSlot; 8]) -> Vec<Value> {
    m.iter()
        .map(|s| {
            json!({
                "count": s.count,
                "price_state": f64::from(s.price_state),
                "buy": s.buy,
                "sale": s.sale,
                "scarcity_days": s.scarcity_days,
                "surplus_days": s.surplus_days,
            })
        })
        .collect()
}

fn planet(p: &Planet, bosses: &[u32; 3]) -> Value {
    let mut out = json!({
        "id": p.id,
        "name": p.name,
        "home_rangers": p.home_counters[0],
        "orbit_r": f64::from(p.orbit_radius),
        "orbit_angle": f64::from(p.orbit_angle),
        "orbit_speed": f64::from(p.orbit_speed),
        "size": p.graph_radius,
        "graph": p.graph,
        "race": p.race,
        "owner": p.owner,
        "spin_ms": p.spin_ms,
        "spin_step": p.spin_step,
        "ring": p.ring,
        "seed": p.seed,
        "rng": p.rng,
        "relations": p.relation_list,
        "graph_radius": p.graph_radius,
        "no_landing": p.no_landing,
        "flags": p.flags,
        "main_pirate": p.main_pirate,
        "text_quest": p.text_quest,
        "surface": p.surface,
        "orbits": p.orbits,
        "sats": p.satellites.len().min(255),
        "moons": p.satellites.iter().filter(|m| m.state.len()==37)
            .map(|m|(&m.graph,&m.state,m.angle)).collect::<Vec<_>>(),
        "landed": p.landed,
        "finds": p.finds.iter().map(|f| {
            let mut it = gear(&f.item);
            if f.item.kind <= 7 {
                it["count"] = f.item.count.into();
            }
            json!({"col": f.col, "row": f.row, "terrain": f.terrain, "cell": f.cell, "blocked": f.blocked, "item": it})
        }).collect::<Vec<_>>(),
        "faction": p.faction,
        "faction_name": p.faction_name,
        "garrison": p.garrison.iter().enumerate().map(|(i, x)| ship(x, i, bosses)).collect::<Vec<_>>(),
        "economy": p.economy,
        "government": p.government,
        "population": p.population,
        "money": p.money,
        "market": market(&p.market),
        "inventions": p.inventions,
        "invention_current": p.invention_current,
        "invention_points": f64::from(p.invention_points),
        "research_ceiling": p.research_ceiling,
        "research_step": p.research_step,
        "shop": p.shop.iter().map(gear).collect::<Vec<_>>(),
    });
    // Поле size по схеме снимка — радиус картинки.
    // Созданные модом планеты могут иметь иной размер по конфигу.
    if p.size != i32::from(p.graph_radius) {
        out["config_size"] = p.size.into();
    }
    out
}

fn module(m: &Module) -> Value {
    json!({"index": m.index, "hash": m.hash})
}

/// Предмет корабля: поля для скорости, масс и бонусов.
pub(super) fn gear(it: &Item) -> Value {
    let mut o = Map::new();
    if let Some(d) = &it.drone {
        o.insert("drone".into(), ship(d, 0, &[0; 3]));
    }
    o.insert("id".into(), it.id.into());
    o.insert("kind".into(), it.kind.into());
    o.insert("size".into(), it.size.into());
    o.insert("owner".into(), it.owner.into());
    o.insert("tech".into(), it.tech.into());
    o.insert("price".into(), it.price.into());
    if it.destroy != 0 {
        o.insert("destroy".into(), it.destroy.into());
    }
    if it.no_drop {
        o.insert("no_drop".into(), true.into());
        if it.no_drop_n > 1 {
            o.insert("no_drop_n".into(), it.no_drop_n.into());
        }
    }
    if let Some(name) = &it.custom_weapon {
        o.insert("name".into(), name.clone().into());
    }
    if let Some((planet, source, pages)) = &it.treasure {
        o.insert(
            "treasure".into(),
            json!({"planet":planet,"source":source,"pages":pages}),
        );
    }
    if !it.custom_name.is_empty() {
        o.insert("custom_name".into(), it.custom_name.clone().into());
    }
    let empty = Equip::default();
    let e = it.equip.as_ref().unwrap_or(&empty);
    o.insert("installed".into(), e.installed.into());
    o.insert("broken".into(), e.broken.into());
    // Имя блока бесполезного предмета (`UselessItems.<имя>`): по нему сдаётся посылка; у
    // счётного (75) — блок `Items.CustomCountables.<имя>`.
    // Свои блоки есть и у модовых артефактов. У оружия 68
    // поле name занято именем самого оружия (см. выше).
    if it.kind != 68 && !e.config_name.is_empty() {
        o.insert("name".into(), e.config_name.clone().into());
    }
    // Свой текст и три числа бесполезного предмета; числа и три
    // строки своего артефакта мода.
    if !it.useless_text.is_empty() {
        o.insert("text".into(), it.useless_text.clone().into());
    }
    if it.useless_data != [0; 3] {
        o.insert("data".into(), json!(it.useless_data));
    }
    if it.art_text.iter().any(|s| !s.is_empty()) {
        o.insert("art_text".into(), json!(it.art_text));
    }
    // Товар (0…7): признак «естественный».
    if it.kind <= 7 && it.flag {
        o.insert("flag".into(), true.into());
    }
    // Стопка: число и «россыпь».
    if matches!(it.kind, 69 | 75) {
        o.insert("count".into(), it.count.into());
        if it.flag {
            o.insert("flag".into(), true.into());
        }
    }
    // Серия доминаторов и своя фракция.
    if e.dom_series != 0 {
        o.insert("dom_series".into(), e.dom_series.into());
    }
    if !e.faction.is_empty() {
        o.insert("faction".into(), e.faction.clone().into());
    }
    if e.slot != 0 {
        o.insert("cell".into(), e.slot.into());
    }
    o.insert("condition".into(), f64::from(e.condition).into());
    if let Some(m) = &e.mm {
        o.insert("mm".into(), module(m));
    }
    if let Some(m) = &e.special {
        o.insert("special".into(), module(m));
    }
    if !e.extra.is_empty() {
        let v: Vec<Value> = e
            .extra
            .iter()
            .map(|(m, n)| json!({"index": m.index, "hash": m.hash, "count": n}))
            .collect();
        o.insert("extra".into(), v.into());
    }
    if let Some(en) = &it.engine {
        o.insert("speed".into(), en.speed.into());
        o.insert("jump".into(), en.jump.into());
        o.insert("out".into(), en.out.into());
    }
    if let Some(t) = &it.tank {
        o.insert("fuel".into(), t.fuel.into());
        o.insert("cap".into(), t.cap.into());
    }
    if let Some(w) = &it.weapon {
        o.insert("range".into(), w.range.into());
        o.insert("dmg_min".into(), w.dmg_min.into());
        o.insert("dmg_max".into(), w.dmg_max.into());
        if let Some((cur, max)) = w.ammo {
            o.insert("ammo".into(), json!([cur, max]));
        }
        if w.target.0 != 0 {
            o.insert("target".into(), json!([w.target.0, w.target.1]));
        }
    }
    if let Some(p) = it.scanner {
        o.insert("scanner".into(), p.into());
    }
    if it.kind == 23 {
        o.insert("power".into(), it.transmitter_power.into());
    }
    if let Some((power, range)) = it.hook {
        o.insert("hook_power".into(), power.into());
        o.insert("hook_range".into(), range.into());
    }
    if let Some((lo, hi)) = it.hook_speed {
        o.insert("hook_min".into(), f64::from(lo).into());
        o.insert("hook_max".into(), f64::from(hi).into());
    }
    if let Some(r) = it.radar {
        o.insert("radar".into(), r.into());
    }
    if let Some(l) = it.droid {
        o.insert("droid".into(), l.into());
    }
    if let Some(k) = it.defense {
        o.insert("defense".into(), f64::from(k).into());
    }
    if let Some(s) = &it.satellite {
        o.insert(
            "satellite".into(),
            json!({"kind": s.kind, "place": s.place, "planet": s.planet, "speed": s.speed, "wear": f64::from(s.wear)}),
        );
    }
    if let Some(h) = &it.hull {
        o.insert("hp".into(), h.durability.into());
        o.insert("armor".into(), h.armor.into());
        o.insert("hull_kind".into(), h.hull_kind.into());
        o.insert("pirate_built".into(), h.pirate_built.into());
        o.insert("flagship".into(), h.flagship.into());
        // Признака флагмана достаточно для входа на мостик даже с пустой батареей.
        if h.flagship > 0
            || h.shields
            || h.interceptors
            || h.energy != 0
            || h.energy_max != 0
            || h.icpt != (0, 0, 0)
        {
            o.insert(
                "capital".into(),
                json!({"shields": h.shields, "interceptors": h.interceptors, "energy": h.energy,
                       "energy_max": h.energy_max, "target": h.icpt.0, "strategy": h.icpt.1, "passes": h.icpt.2}),
            );
        }
        if h.series != -1 {
            o.insert("series".into(), h.series.into());
            o.insert("series_crc".into(), h.series_crc.into());
        }
    }
    Value::Object(o)
}

fn black_hole(b: &BlackHole) -> Value {
    json!({
        "id": b.id,
        "star1": b.star1,
        "x1": f64::from(b.x1),
        "y1": f64::from(b.y1),
        "star2": b.star2,
        "x2": f64::from(b.x2),
        "y2": f64::from(b.y2),
        "day": b.day,
        "kind": b.kind,
        "graph": b.graph,
        "map": b.map,
    })
}

fn micromodules(cfg: &MotionCfg) -> Vec<Value> {
    cfg.micromodules
        .iter()
        .map(|t| json!({"index": t.index, "hash": t.hash, "bon": t.bon, "mods": t.mods}))
        .collect()
}

/// Корпус корабля: первый предмет оборудования с корпусом. Вес — «размер» предмета.
fn hull(s: &Ship) -> Value {
    s.equipment
        .iter()
        .find_map(|it| it.hull.as_ref().map(|h| (it, h)))
        .map_or(Value::Null, |(it, h)| {
            json!({
                "weight": it.size,
                "kind": h.hull_kind,
                "owner": it.owner,
                "flagship": h.flagship,
                "pirate_built": h.pirate_built,
            })
        })
}

/// Поля решений ИИ корабля.
/// Звёзды под защитой идущих скриптов: звезда скрипта сейва, чьё имя в файле скрипта
/// отмечено «защищать» (`MotionCfg::script_protect`), по возрастанию id.
fn script_protected(g: &super::model::Galaxy, cfg: &MotionCfg) -> Vec<u32> {
    let mut out: Vec<u32> = g
        .script_stars
        .iter()
        .filter(|s| {
            let stem = s
                .script
                .strip_prefix("Script.")
                .unwrap_or(&s.script)
                .to_lowercase();
            cfg.script_protect
                .get(&stem)
                .is_some_and(|names| names.contains(&s.name))
        })
        .map(|s| s.star)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn ship_ai(s: &Ship) -> Value {
    json!({
        "rng": s.rng,
        "system_wins": s.system_wins,
        "wins": s.wins,
        "home": s.home_planet,
        "last_planet": s.last_planet,
        "tribute_day": s.tribute_day,
        "last_station": s.last_station,
        "bank": s.player.as_ref().map(|p| json!({
            "debt": p.bank.debt, "debt_day": p.bank.debt_day, "overdue": p.bank.overdue,
            "deposit": p.bank.deposit, "deposit_day": p.bank.deposit_day, "deposit_days": p.bank.deposit_days,
            "rate": p.bank.rate,
        })),
        "base_nodes": s.base_nodes,
        "programs": s.programs,
        "rewards": s.rewards,
        "rewards_visible": s.rewards_visible,
        "ceremony": [s.ceremony_planet, s.ceremony_stake],
        "policies": s.player.as_ref().map(|p| p.policies),
        "route_star": s.player.as_ref().map_or(0, |p| p.route_star),
        "service_days": s.player.as_ref().map(|p| p.service_days),
        "health_sources": s.player.as_ref().map(|p| p.sources.clone()),
        "immunity": s.player.as_ref().map(|p| p.immunity),
        "health_counts": s.player.as_ref().map(|p| [p.ill_count, p.stim_count]),
        "player_prison": s.player.as_ref().map(|p| (p.in_prison, p.prison_stays)),
        "scan_closed": s.player.as_ref().is_some_and(|p| p.scan_closed),
        "talk_closed": s.player.as_ref().is_some_and(|p| p.talk_closed),
        "achievements": s.player.as_ref().map(|p| json!({
            "got": p.achievements.iter().map(|k| (k.clone(), 0)).collect::<std::collections::BTreeMap<_, _>>(),
            "stats": p.ach_stats,
            "cells": p.cells,
            "sides": p.side_changes,
        })),
        "nation_changes": s.player.as_ref().map_or(0, |p| p.nation_changes),
        "enemy": s.enemy,
        "truce": s.truce,
        "partner": s.partner,
        "partner_days": s.partner_days,
        "script_absolute": s.script_absolute,
        "kidnapped": s.kidnapped,
        "days_docked": s.days_docked,
        "no_player_days": s.no_player_days,
        "group_step": s.group_step,
        "last_day": s.last_day,
        "money": s.money,
        "wealth": s.wealth,
        "enemy_speed": s.enemy_speed,
        "smooth": [f64::from(s.smooth_eff), f64::from(s.money_share), f64::from(s.free_share), f64::from(s.price_sens)],
        "cargo": s.cargo,
        "prison": s.prison,
        "unrated": s.unrated,
        "pressure": f64::from(s.pressure),
        "career": s.career,
        "advance": s.advance,
        "activity": s.activity,
        "trade": s.trade,
        "preference": s.preference,
        "aggression": s.aggression,
        "pickups": s.pickups,
        "dropped": s.dropped,
        "nodes": s.nodes,
        "dom_program": [s.dom_program.0, i32::from(s.dom_program.1)],
        "station": s.station.as_ref().map(|st| json!({
            "age": st.age,
            "fly_to": [st.fly_to.0, st.fly_to.1],
            "market": market(&st.market),
            "shop": st.shop.iter().map(gear).collect::<Vec<_>>(),
            "probe": st.probe.as_ref().map(gear),
            "special": st.special,
            "sponsored": st.sponsored,
            "no_landing": st.no_landing,
            "shop_mode": st.shop_mode,
        })),
        "satellites": s.player.as_ref().map(|p| p.satellites.iter().map(gear).collect::<Vec<_>>()),
        "journal": s.player.as_ref().map(|p| p.journal.clone()),
        "own_news": s.player.as_ref().map(|p| p.news.iter().map(|(day, kind, id, text)| json!({
            "id": id, "day": day, "kind": kind, "text": text,
        })).collect::<Vec<_>>()),
        "special_wins": s.player.as_ref().map(|p| p.wins),
        "dom_wins": s.player.as_ref().map(|p| p.dom_wins),
        "prog_rewards": s.player.as_ref().map(|p| (p.prog_rewards, p.prog_day, p.dom_mass)),
        "chameleon_charges": s.chameleon_charges,
        "chameleon_revealed": s.chameleon_revealed,
        "chameleon_logic": s.player.as_ref().map(|p| p.chameleon_logic),
        "exp_src": s.player.as_ref().map(|p| p.exp_src),
        "configs": s.player.as_ref().map(|p| p.configs.clone()),
        "config_sel": s.player.as_ref().map(|p| p.config_selected),
        "pirate_partners": s.player.as_ref().map(|p| p.pirate_partners.clone()),
        "robots": s.player.as_ref().map(|p| json!({
            "recs": p.robots, "wins": p.robot_wins, "last_day": p.robot_day, "reject_all": p.robot_reject,
        })),
        "no_jump": s.player.as_ref().is_some_and(|p| p.no_jump),
        "true_clan": s.player.as_ref().is_some_and(|p| p.true_clan),
    })
}

fn ship(s: &Ship, pos: usize, bosses: &[u32; 3]) -> Value {
    let cargo_units: u64 = s.cargo.iter().map(|c| u64::from(c.0)).sum();
    json!({
        "id": s.id,
        "name": s.name,
        "ship_type": s.kind,
        "label": s.label,
        "owner": s.owner,
        "race": s.pilot_race,
        "type_key": s.type_key,
        "x": f64::from(s.x),
        "y": f64::from(s.y),
        "angle": f64::from(s.course),
        "speed": f64::from(s.smooth_speed),
        "graph": s.graph,
        "planet": s.planet,
        "docked": s.docked_to,
        "is_player": s.is_player(),
        "hyper": s.hyper,
        "order": {
            "type": s.order.kind,
            "obj": s.order.obj,
            "x": f64::from(s.order.x),
            "y": f64::from(s.order.y),
            "state": s.order.state,
        },
        "alpha": s.alpha,
        "chameleon": s.chameleon,
        "chameleon_series": s.chameleon_series,
        "chameleon_kind": s.chameleon_kind,
        "script_chameleon": s.script_chameleon,
        "dominator": s.dominator.map(|(kind, series)| json!({"kind": kind, "series": series})),
        "trancluc": s.trancluc.as_ref().map(|t| json!({
            "master": t.master, "follow": t.follow, "seek": t.seek, "arrange": t.arrange,
            "art_size": t.art_size, "art_name": t.art_name, "collect": t.collect, "land": t.land,
            "store": t.store,
        })),
        "pirate_kind": s.pirate_kind,
        "sub_kind": s.sub_kind,
        "relations": s.relations,
        "face": s.face,
        "standing": s.standing,
        "scratches": s.scratches,
        "swarm": (s.swarm.0 > 0).then_some([i64::from(s.swarm.0), i64::from(s.swarm.1)]),
        "no_drop": s.no_drop,
        "cargo_pact": s.cargo_pact,
        "target_limit": s.target_limit,
        "no_talk": s.no_talk,
        "no_scan": s.no_scan,
        "skills": s.skills,
        "rank": s.rank,
        "rank_points": s.rank_points,
        "pirate_rank": s.pirate_rank,
        "pirate_points": s.pirate_points,
        "exp": s.exp,
        "free_exp": s.free_exp,
        "hull": hull(s),
        "list_pos": pos,
        "seed": s.seed,
        "afterburner": s.afterburner,
        "collision_radius": f64::from(s.collision_radius),
        "from_star": s.from_star,
        "order_absolute": s.order_absolute,
        "tech_knowledge": s.tech_knowledge,
        "bonuses": s.bonuses.iter().map(|(k, v)| json!({"kind": k, "value": v})).collect::<Vec<_>>(),
        "effects": s.effects.iter().map(|(k, p, src)| json!({"kind": k, "power": f64::from(*p), "source": src})).collect::<Vec<_>>(),
        "infos": s.infos.iter().map(|(k, d, n, t)| json!({"kind": k, "desc": d, "data": n, "texts": t})).collect::<Vec<_>>(),
        "health": s.health.iter().map(|h| f64::from(*h)).collect::<Vec<_>>(),
        "health_days": s.health_days,
        "birth_day": s.birth_day,
        "radiation": {"progress": f64::from(s.radiation.0), "days": s.radiation.1},
        "cargo": cargo_units,
        "to_destroy": s.to_destroy,
        "ai": ship_ai(s),
        "bridge": s.player.as_ref().and_then(|p| p.service_station.as_ref().map(|st|
            (ship(st, 0, bosses),p.station_mode,p.station_place,&p.station_text)
        )),
        "boss": s.id != 0 && bosses.contains(&s.id),
        "equipment": s.equipment.iter().map(gear).collect::<Vec<_>>(),
        "artifacts": s.artifacts.iter().map(gear).collect::<Vec<_>>(),
        "sure_drop": s.drop.iter().map(gear).collect::<Vec<_>>(),
        "storage": s.player.as_ref().map(|p| p.storage.iter().enumerate().filter(|(_, x)| x.item.kind <= 7).map(|(order, x)| json!({
            "order": order,
            "id": x.item.id,
            "place_kind": x.place_kind,
            "place": x.place,
            "cell": x.cell,
            "kind": x.item.kind,
            "count": x.item.count,
            "price": x.item.price,
        })).collect::<Vec<_>>()),
        "quests": s.quests.iter().map(|q| json!({
            "kind": q.kind, "number": q.number, "deadline": q.deadline, "reward": q.reward,
            "planet": q.planet, "target": q.target, "done": q.done, "text": q.text,
            "end": q.end, "special": q.special,
        })).collect::<Vec<_>>(),
        "storage_items": s.player.as_ref().map(|p| p.storage.iter().enumerate().filter(|(_, x)| x.item.kind > 7).map(|(order, x)| json!({
            "order": order,
            "place_kind": x.place_kind,
            "place": x.place,
            "cell": x.cell,
            "item": gear(&x.item),
        })).collect::<Vec<_>>()),
    })
}

fn asteroid(a: &Asteroid) -> Value {
    json!({
        "id": a.id,
        "graph": a.graph,
        "x": f64::from(a.x) * ASTEROID_SCALE,
        "y": f64::from(a.y) * ASTEROID_SCALE,
        // физические значения как в сейве: движение считается в них
        "px": f64::from(a.x),
        "py": f64::from(a.y),
        "vx": f64::from(a.vx),
        "vy": f64::from(a.vy),
        "mass": f64::from(a.mass),
        "minerals": a.minerals,
    })
}

/// Снаряд: все поля записи (модуля нет — `null`).
fn missile(m: &Projectile) -> Value {
    let mut v = json!({
        "id": m.id,
        "weapon": m.weapon,
        "kind": m.kind,
        "tech": m.tech,
        "damage": [m.damage.0, m.damage.1],
        "mm": m.mm.as_ref().map(module),
        "special": m.special.as_ref().map(module),
        "x": f64::from(m.x),
        "y": f64::from(m.y),
        "heading": f64::from(m.heading),
        "turn": f64::from(m.turn),
        "owner": m.owner,
        "target": [m.target.0, m.target.1],
        "prev_target": [m.prev_target.0, m.prev_target.1],
        "shot": m.shot,
        "ticks": m.ticks,
        "src_heading": f64::from(m.src_heading),
        "speed": f64::from(m.speed),
        "max_speed": f64::from(m.max_speed),
        "last": [f64::from(m.last.0), f64::from(m.last.1), f64::from(m.last.2)],
    });
    // Имя — только у ракеты своего орудия мода.
    if !m.name.is_empty() {
        v["name"] = json!(m.name);
    }
    v
}

/// Предмет в космосе: поля для выбора картинки.
fn item(it: &Item) -> Value {
    let (faction, config_name, dom_series) = it.equip.as_ref().map_or(("", "", 0), |e| {
        (&e.faction[..], &e.config_name[..], e.dom_series)
    });
    json!({
        "id": it.id,
        "kind": it.kind,
        "x": f64::from(it.x),
        "y": f64::from(it.y),
        "size": it.size,
        "owner": it.owner,
        "price": it.price,
        "count": it.count,
        "flag": it.flag,
        "faction": faction,
        "config_name": config_name,
        "dom_series": dom_series,
        // У товара тоже бывает признак уничтожения. Его нулевое значение в слепке подразумевается.
        "gear": (it.kind > 7 || it.destroy != 0).then(|| gear(it)),
    })
}

fn star(s: &Star, bosses: &[u32; 3]) -> Value {
    json!({
        "id": s.id,
        "name": s.name,
        "x": f64::from(s.x),
        "y": f64::from(s.y),
        "graph": s.graph,
        "bg": s.bg,
        "radius": s.radius,
        "seed": s.seed,
        "rng": s.rng,
        "safe_radius": f64::from(s.safe_radius),
        "sys_radius": s.system_radius,
        "damage_radius": f64::from(s.damage_radius),
        "constellation": s.constellation,
        "battle": s.battle,
        "control": s.control,
        "faction": s.faction,
        "faction_name": s.faction_name,
        "custom_infos": s.custom_infos.iter().map(|(name,icon,text,key,place)|serde_json::json!({
            "name":name,"icon":icon,"text":text,"key":key,"place":place
        })).collect::<Vec<_>>(),
        "map_label": s.map_label,
        "dominion": s.dominion,
        "no_dominators": s.no_dominators,
        "counters": s.counters,
        "planets": s.planets.iter().map(|p| planet(p, bosses)).collect::<Vec<_>>(),
        "ships": s.ships.iter().enumerate().map(|(i, x)| ship(x, i, bosses)).collect::<Vec<_>>(),
        "asteroids": s.asteroids.iter().map(asteroid).collect::<Vec<_>>(),
        "items": s.items.iter().map(item).collect::<Vec<_>>(),
        "flying": s.flying.iter().map(|f| {
            let mut v = item(&f.item);
            // Точка выброса — пока предмет не встал в звезду; `x`, `y` — назначения.
            if !f.flag {
                v["from"] = json!([v["x"].clone(), v["y"].clone()]);
            }
            v["x"] = f64::from(f.x).into();
            v["y"] = f64::from(f.y).into();
            v["source"] = f.source.into();
            v
        }).collect::<Vec<_>>(),
        "missiles": s.missiles.iter().map(missile).collect::<Vec<_>>(),
    })
}

/// Таблицы заданий правительств.
fn quests_json(q: &super::motion_cfg::QuestCfg) -> Value {
    json!({
        "turns": q.turns, "money_base": q.money_base, "money_perc": q.money_perc, "points": q.points,
        "letters": q.letters.iter().map(|l| json!({
            "from_race": l.from_race, "to_race": l.to_race, "player_race": l.player_race,
            "status": l.status, "sys_name": l.sys_name,
        })).collect::<Vec<_>>(),
        "kill": q.kill.iter().map(quest_rec_json).collect::<Vec<_>>(),
        "def_system": q.def_system.iter().map(quest_rec_json).collect::<Vec<_>>(),
        "def_ship": q.def_ship.iter().map(quest_rec_json).collect::<Vec<_>>(),
        "info": q.info,
        "useless": q.useless.iter().map(|(k, u)| (k.clone(), json!({
            "owner": u.owner, "size": u.size, "cost": u.cost,
        }))).collect::<serde_json::Map<_, _>>(),
    })
}

/// Номер задания вида 1, 3, 4.
fn quest_rec_json(r: &super::motion_cfg::QuestRecCfg) -> Value {
    json!({
        "planet_race": r.planet_race, "player_race": r.player_race, "status": r.status,
        "ship_type": r.ship_type, "ship_race": r.ship_race, "in_this_system": r.in_this_system,
    })
}

fn space_image(i: &SpaceImage) -> Value {
    json!({
        "template": i.template,
        "center": i.center.map(f64::from),
        "point": i.point.map(f64::from),
        "step": f64::from(i.step),
        "frame": i.frame,
    })
}

pub fn to_p0_json(save: &Save, source: &str) -> Value {
    to_p0_json_cfg(save, source, &MotionCfg::vanilla())
}

/// То же с константами и таблицей микромодулей из `Lang.dat` установки.
pub fn to_p0_json_cfg(save: &Save, source: &str, cfg: &MotionCfg) -> Value {
    let g = &save.galaxy;
    json!({
        "schema": SCHEMA,
        "source": source,
        "day": g.day,
        "stars": g.stars.iter().map(|s| star(s, &g.bosses)).collect::<Vec<_>>(),
        "black_holes": g.black_holes.iter().map(black_hole).collect::<Vec<_>>(),
        "in_transit": g.in_transit,
        "day_prepared": g.day_prepared,
        "tips": g.tips,
        "hold": g.hold,
        "iron_will": g.iron_will,
        "rules": {
            "hull_average_size": cfg.hull_average_size,
            "forsage_coef": cfg.forsage_coef,
            "goods": {
                "inflation": [cfg.goods.inflation.0, cfg.goods.inflation.1],
                "stock": [cfg.goods.stock.0, cfg.goods.stock.1],
                "turns": [cfg.goods.turns.0, cfg.goods.turns.1],
            },
            "hull_series": hull_series_json(&cfg.hull_series),
            "planet_modules": cfg.planet_modules.iter().map(|m| json!({
                "index": m.index, "hash": m.hash, "equipments": m.equipments, "owners": m.owners,
                "priority": m.priority, "size": m.size, "cost": m.cost,
            })).collect::<Vec<_>>(),
            "modules": cfg.modules.iter().map(|m| json!({
                "hash": m.hash, "special": m.special, "block_imp": m.block_imp, "akrin": m.akrin, "priority": m.priority, "equipments": m.equipments,
                "owners": m.owners, "size": m.size, "cost": m.cost, "name": m.name, "text": m.text,
                "custom_tag": m.custom_tag, "kind_graph": m.kind_graph, "ruins": m.ruins,
                "text_replace": m.text_replace, "racial": m.racial, "fragility": m.fragility, "fragility_by_class": m.fragility_by_class,
            })).collect::<Vec<_>>(),
            "item_levels": cfg.item_levels,
            "item_avg_size": cfg.item_avg_size,
            "guns": cfg.guns,
            "ship_names": cfg.ship_names,
            "quests": quests_json(&cfg.quests),
            "skill_points": cfg.skill_points,
            "greetings": cfg.greetings.iter().map(|(n, f)| json!({"number": n, "fields": f})).collect::<Vec<_>>(),
            "robots": cfg.robots.iter().map(|(id, f)| json!({"id": id, "fields": f})).collect::<Vec<_>>(),
            "faces": cfg.faces,
        },
        "micromodules": micromodules(cfg),
        "galaxy": {
            "seed": g.seed,
            "rng": g.rng,
            "bosses": g.bosses,
            "piece_star": g.piece_star,
            "ranger_ids": g.ranger_ids,
            "avg_strength": f64::from(g.avg_strength),
            "avg_capital": g.avg_capital,
            "max_capital": g.max_capital,
            "max_strength": f64::from(g.max_strength),
            "keller_star": g.keller_star,
            "difficulty": g.difficulty,
            "war": g.war,
            "game_rules": g.rules,
            "loads": g.loads,
            "protection": {
                "flags": g.protect_flags,
                "cheat_points": g.cheat_points,
                "values": g.protect_values,
                "fine_tune": g.fine_tune,
                "dump_name": g.dump_name,
            },
            "pirate_counts": [g.pirate_counts.0, g.pirate_counts.1, g.pirate_counts.2],
            "keller_state": g.keller_state,
            "ranger_quotas": g.ranger_quotas,
            "research": g.research.iter().map(|r| json!([f64::from(r.0), r.1])).collect::<Vec<_>>(),
            "boss_turns": g.boss_turns,
            "next_special_day": g.next_special_day,
            "outstanding": g.outstanding,
            "jump_effect": g.jump_effect,
            "cheat_modes": g.cheat_modes,
            "next_ship_id": g.next_ship_id,
            "next_item_id": g.next_item_id,
            "scripts_state": serde_json::to_value(&g.scripts).unwrap_or_default(),
            "old_quests": g.old_quests.iter().map(|q| json!({
                "planet": q.planet, "kind": q.kind, "number": q.number, "success": q.success, "text": q.text,
                "rejected": q.rejected,
            })).collect::<Vec<_>>(),
            "planet_order": g.planet_ids,
            "custom_weapons": g.custom_weapons.iter().map(|c|json!({
                "name":c.name,"kind":68,"hash":0,
                "shot": (["Normal","Chain","Splash","Exploder","AreaDamage","Torpedo","Missile","Rocket"].get(usize::from(c.shot_kind)).unwrap_or(&"Normal")),
                "tech":c.tech,
                "invention":c.invention,
                "k_cost":c.k_cost,
                "dmg_min":c.dmg_min,
                "dmg_max":c.dmg_max,
                "avg_size":c.avg_size,
                "avg_range":c.avg_range,
                "shot_speed":c.shot_speed,
                "missile_range":c.missile_range,
                "missile_vmax":c.missile_vmax,
                "missile_vmin":c.missile_vmin,
                "missile_hit":c.missile_hit,
                "flags":c.flags,
                "shots":c.shots,
                "attacks":c.attacks,
                "radius2":c.radius2,
                "drop":c.drop,
                "levels":c.levels,
                "graphics":c.graphics,
                "palette":c.palette,
                "availability":c.availability,
                "planet_kind":c.planet_kind,
            })).collect::<Vec<_>>(),
            "events": g.events.iter().map(|e| json!({"kind": e.kind, "day": e.day, "data": e.data, "texts": e.texts})).collect::<Vec<_>>(),
            "ui": {"original": (g.ui.original != Default::default()).then(|| json!({
                "state": g.ui.original.state, "text": g.ui.original.text, "image": g.ui.original.image,
                "pos": g.ui.original.pos, "size": g.ui.original.size
            })), "state": g.ui.state, "text": g.ui.text, "image": g.ui.image, "pos": g.ui.pos, "size": g.ui.size},
            "vault": g.vault.iter().map(|(n, it)| json!({"name": n, "item": gear(it)})).collect::<Vec<_>>(),
            "news": g.news,
            "news_days": g.news_days,
            "news_ids": g.news_ids,
            "news_texts": g.news_texts,
            "next_news_id": g.next_news_id,
            "script_ships": g.script_ships.iter().map(|c| json!({
                "script": c.script, "group": c.group, "ship": c.ship, "state": c.state,
            })).collect::<Vec<_>>(),
            "script_protected": script_protected(g, cfg),
            "constellations": g.constellations.iter().map(|c| json!({
                "id": c.id, "visible": c.visible, "stars": c.star_ids, "neighbors": c.neighbor_ids,
                "center": c.center, "edges": c.edges, "hidden_edges": c.hidden_edges, "links": c.links,
                "polygons": c.polygons, "hidden_polygons": c.hidden_polygons,
            })).collect::<Vec<_>>(),
            "groups": g.group_list.iter().map(|gr| json!({
                "day": gr.day,
                "seed": gr.seed,
                "rng": gr.rng,
                "ships": gr.ships,
                "route": gr.route.iter().map(|p| json!({
                    "kind": p.kind, "obj": p.obj, "x": f64::from(p.x), "y": f64::from(p.y),
                    "wait_mode": p.wait_mode, "wait_day": p.wait_day,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        },
        "players": save.players().map(|s| s.id).collect::<Vec<_>>(),
        "local_ship": g.player_ship,
        "msg_counters": g.msg_counters,
        "player_follow": g.player_follow,
        "messages": g.messages.iter().map(|m| json!({
            "key": m.key, "kind": m.kind, "day": m.day, "text": m.text, "read": m.read,
            "sound": m.sound, "ships": m.ships, "planets": m.planets, "pic": m.pic,
        })).collect::<Vec<_>>(),
        "return_screen": g.return_screen,
        "camera": {"x": g.camera.x, "y": g.camera.y, "follow": g.camera.follow, "panel": g.camera.panel},
        "space_images": g.space_images.iter().map(space_image).collect::<Vec<_>>(),
        "gates": g.gates.iter().map(|q| json!({
            "x": q.x, "y": q.y, "angle": q.angle, "side": q.side, "text": q.text,
        })).collect::<Vec<_>>(),
    })
}

fn hull_series_json(list: &[super::motion_cfg::HullSeries]) -> Vec<Value> {
    list.iter().map(|h| json!({
                "number": h.number, "key":h.key, "crc": h.crc, "races": h.races, "ship_types": h.ship_types,
                "year": h.year, "probability": h.probability, "slots": h.slots, "weapon": h.weapon,
                "artefact": h.artefact, "forsage": h.forsage, "size": h.size, "cost": h.cost,
                "fragility": h.fragility,
            })).collect::<Vec<_>>()
}

/// Для старого сохранения с таблицей без имён. В обычной установке
/// повторно строить и передавать таблицу не требуется.
pub fn extended_hull_series(lang: &crate::cfg::BlockPar) -> Option<Value> {
    if !lang.block("HullType")?.items.iter().any(|i| {
        i.value.as_block().is_some()
            && !i.name.eq_ignore_ascii_case("HullOldfag")
            && i.name.parse::<u32>().is_err()
    }) {
        return None;
    }
    Some(Value::Array(hull_series_json(
        &super::motion_cfg::hull_series(lang),
    )))
}
