use crate::ai::buy;
use crate::ai::rng::ShipRng;
use crate::ai::shop::{OFFER_WEAPON, Offer};
use crate::ai::view::{
    HOOK, LABEL_DOMINATOR, LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT,
    OWNER_DOMINATORS, OWNER_PIRATES, RADAR, SIDE_COALITION, SIDE_DOMINATORS, SIDE_PIRATES, View,
};
use crate::aidata::AiShip;
use crate::econ::{SpawnDraws, rd, remap};
use crate::look::{HullLook, ShipLook};
use crate::model::*;
use crate::shopdata::{artifact_slots, hull_forsage, hull_slot, weapon_slots};
use crate::speed::{ENGINE, HULL, TANK};

/// Сканер (вид 46).
pub(crate) const SCANNER: u8 = 46;

/// Имена рас 0…4 в блоках `ShipName` и картинках кораблей.
pub(crate) const RACE_NAMES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];

/// Относительная частота пиратов по расе планеты.
pub(crate) const PIRATE_REL: [f64; 5] = [1.1, 1.5, 0.9, 0.7, 0.6];

/// Серии доминаторов 0 Блазер, 1 Келлер, 2 Террон: имя в картинке, буква вида, база шанса, база предела.
pub(crate) const SERIES: [(&str, &str, f64, f64); 3] = [
    ("Blazer", "B", 40.0, 13.0),
    ("Keller", "K", 20.0, 15.0),
    ("Terron", "T", 60.0, 11.0),
];

/// Веса видов доминаторов 1…7 по уровню 1…5.
pub(crate) const DOMINATOR_WEIGHTS: [[i32; 7]; 5] = [
    [50, 50, 100, 200, 600, 0, 0],
    [50, 50, 150, 250, 500, 2, 0],
    [50, 100, 200, 250, 400, 10, 0],
    [100, 100, 250, 250, 300, 20, 0],
    [100, 150, 300, 250, 200, 30, 0],
];

/// Доля наибольшего капитала в деньгах доминатора видов 1…7.
pub(crate) const DOMINATOR_MONEY: [f64; 7] = [0.7, 0.6, 0.5, 0.3, 0.2, 2.0, 0.15];

/// База запаса узлов доминатора видов 1…7.
pub(crate) const DOMINATOR_NODES: [f64; 7] = [100.0, 50.0, 30.0, 15.0, 10.0, 200.0, 5.0];

/// Вид пирата «воин пиратов»: тянется после бюджета.
pub(crate) const CLAN_WARRIOR: u8 = u8::MAX;

/// Кого порождает планета.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Birth {
    /// Рейнджер-NPC.
    Ranger,
    /// Торговец: транспорт, лайнер или дипломат.
    Trader,
    /// Торговец заданного подвида 0…2: подвид не тянется.
    TraderOf(u8),
    /// Пират: клана (владелец 7) или независимый (владелец — раса), вид пирата 0…3 (`CLAN_WARRIOR` — тянется
    /// после бюджета), доля бюджета в процентах.
    Pirate { clan: bool, kind: u8, percent: i32 },
    /// Воин или флагман.
    Warrior { flagship: bool },
    /// Доминатор вида 1…7 серии 0…2.
    Dominator { kind: u8, series: u8 },
}

/// Величины проверки порождения доминатора.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DominatorCheck {
    pub series: u8,
    pub chance: i32,
    pub delay: i32,
    pub limit: i32,
    pub count: usize,
}

/// Шанс, задержка и предел порождения доминатора по долям звёзд: `k` — доля звёзд доминаторов, %, `ks` —
/// доля звёзд серии, %, `share` — доля серии `Д`, `day` — номер дня, `levels` — сумма восьми уровней сложности,
/// `spread` — разброс предела, `count` — кораблей серии в обычном пространстве звезды, `battle` — бой в звезде.
#[allow(clippy::too_many_arguments)]
pub fn dominator_numbers(
    series: u8,
    k: f64,
    ks: f64,
    share: f64,
    day: u32,
    levels: i32,
    spread: i32,
    count: usize,
    battle: bool,
    dom_level: u8,
) -> DominatorCheck {
    dominator_values(
        &Default::default(),
        &Default::default(),
        series,
        k,
        ks,
        share,
        day,
        levels,
        spread,
        count,
        battle,
        dom_level,
    )
}

#[allow(clippy::too_many_arguments)]
fn dominator_values(
    rules: &crate::balance::BirthScale,
    cfg: &crate::balance::Spawn,
    series: u8,
    k: f64,
    ks: f64,
    share: f64,
    day: u32,
    levels: i32,
    spread: i32,
    count: usize,
    battle: bool,
    dom_level: u8,
) -> DominatorCheck {
    let (base, limit_base) = cfg.series[usize::from(series.min(2))];
    let p = f64::from(rd(remap(
        f64::from(day),
        cfg.window.0,
        cfg.window.1,
        cfg.threshold.0,
        cfg.threshold.1,
    )));
    let mut chance = rd(remap(k, 0.0, p, base / rules.chance_div, 0.0)
        + remap(k, p, 100.0, base / rules.chance_div, 1.0));
    if battle {
        chance += cfg.battle;
    }
    let b = f64::from(rd(
        cfg.delay * cfg.decay.powf(f64::from(levels) / rules.decay_scale)
    ));
    let delay =
        rd(remap(k, 0.0, p, 1.0, b / rules.delay_div)
            + remap(k, p, 100.0, 0.0, b / rules.delay_div));
    let limit = rd(remap(ks, 0.0, rules.plateau, limit_base, cfg.limit)) + spread
        - rd(remap(ks, rules.decline, 100.0, 0.0, cfg.deduction))
        + rd(remap(share, 0.0, 1.0, cfg.addition, 0.0));
    // С 666-х суток правило «уровень доминаторов» 1/2/3 заменяет всё на шанс 70/85/100, задержку 3/2/1, предел 15; звезда
    // без кораблей серии — множитель 0,2 уже после замены: 14/17/20.
    let (mut chance, delay, limit) = match dom_level {
        1 => (rules.chance_one, rules.delay_one, rules.fixed_limit),
        2 => (rules.chance_two, rules.delay_two, rules.fixed_limit),
        3 => (rules.chance_three, rules.delay_three, rules.fixed_limit),
        _ => (chance, delay, limit),
    };
    if count == 0 {
        chance = rd(f64::from(chance) * cfg.empty).max(1);
    }
    DominatorCheck {
        series,
        chance,
        delay,
        limit,
        count,
    }
}

/// Вид доминатора по тяге `x = I[0, Σ]`: первый вид 1…7, у которого накопленная сумма весов уровня `level`
/// не меньше `x`; Бертор (6) выпадает при `no_bertor`; не нашёлся — Штип (5).
pub fn dominator_kind_of(level: i32, no_bertor: bool, x: i32) -> u8 {
    let row = DOMINATOR_WEIGHTS[(level.clamp(1, 5) - 1) as usize];
    choose_kind(&row, no_bertor, x)
}

fn choose_kind(row: &[i32; 7], no_bertor: bool, x: i32) -> u8 {
    let mut sum = 0;
    for (i, w) in row.iter().enumerate() {
        if no_bertor && i == 5 {
            continue;
        }
        sum += w;
        if sum >= x {
            return i as u8 + 1;
        }
    }
    5
}

fn weight_sum(row: &[i32; 7], no_bertor: bool) -> i32 {
    row.iter()
        .enumerate()
        .filter(|(i, _)| !(no_bertor && *i == 5))
        .map(|(_, w)| w)
        .sum()
}

/// Подвид торговца по тяге `I[0, 100]`: 0…45 транспорт, 46…79 лайнер, 80…100 дипломат.
pub fn trader_sub_kind(x: i32) -> u8 {
    crate::balance::Spawn::default().trader_kind(x)
}

impl crate::balance::Spawn {
    fn trader_kind(&self, x: i32) -> u8 {
        if x <= self.trader[0] {
            0
        } else if x <= self.trader[1] {
            1
        } else {
            2
        }
    }
    pub(crate) fn draw_kind(&self, level: i32, no_bertor: bool, rng: &mut ShipRng) -> u8 {
        let row = &self.weights[(level.clamp(1, 5) - 1) as usize];
        let roll = rng.int(0, weight_sum(row, no_bertor));
        choose_kind(row, no_bertor, roll)
    }
}

/// Навыки рейнджера по карьере: (навык 0…5, `k`) по порядку тяг: `k < 1` —
/// тяга `U` ГПСЧ рейнджера, при `U < k` навык +1; `k = 1` — +1 без тяги, `k = 2` — +2 без тяги.
pub(crate) const RANGER_SKILLS: [&[(usize, f64)]; 3] = [
    &[(1, 0.5), (2, 1.0), (2, 0.5), (3, 1.0), (3, 0.5), (4, 0.5)],
    &[
        (0, 2.0),
        (1, 0.5),
        (1, 0.5),
        (3, 0.5),
        (3, 0.5),
        (4, 1.0),
        (4, 0.5),
        (5, 0.5),
    ],
    &[
        (1, 0.5),
        (1, 0.5),
        (3, 0.5),
        (0, 0.5),
        (2, 0.5),
        (2, 0.5),
        (5, 0.5),
        (5, 0.2),
    ],
];

/// Предмет снаряжения новорождённого вида `kind` (орудие — `OFFER_WEAPON` с номером `weapon`), уровня `level`,
/// размера `size`: значения — как у предмета набора без улучшения.
pub(crate) fn gear(
    v: &View,
    kind: u8,
    weapon: u8,
    level: i32,
    size: i32,
    owner: u8,
    id: u32,
) -> GearItem {
    let o = Offer {
        kind,
        weapon,
        level,
        size,
        owner,
        hull_type: 0,
        hull_special: None,
        series: -1,
        special: None,
        upgrade: 100,
        mm: None,
        id,
        station: 0,
        condition: 100,
        pirate_built: false,
    };
    buy::offer_item(v, &o).unwrap_or_default()
}

pub fn hull_item(
    v: &View,
    hull_type: u8,
    level: i32,
    size: i32,
    owner: u8,
    series: i32,
    id: u32,
) -> GearItem {
    let tables = &v.w.rules.shop;
    let lv = level.clamp(1, 8);
    let mut it = GearItem {
        kind: HULL,
        size,
        hp: size,
        owner,
        tech: lv as u8,
        installed: true,
        condition: 100.0,
        hull_kind: hull_type,
        id,
        ..GearItem::default()
    };
    let ser = usize::try_from(series)
        .ok()
        .and_then(|n| tables.hull_series.get(n));
    let rates = &v.w.rules.balance.hull_price;
    let ms = slot_mult(v, &it);
    it.series = ser.map(|s| (series, s.crc));
    let mut price = hull_price(rates, lv, ms, it.size);
    // Переполнение цены: вышла отрицательной — вес и прочность пополам и заново.
    while price < 0 {
        // У модифицированных правил цена может остаться отрицательной даже у
        // минимального целого корпуса. Дальше делить нельзя: останется 0 HP.
        if it.size <= 1 {
            price = SERIES_PRICE;
            break;
        }
        it.size = rd(f64::from(it.size) / 2.0);
        it.hp = it.size;
        price = hull_price(rates, lv, ms, it.size);
    }
    // Предел 100 000 000 — только в шаге серии.
    if let Some(s) = ser {
        let pct = |x: i32| if x == 0 { 100 } else { x };
        let size = it.size;
        let mut w = rd(crate::shopdata::percent(size.into(), pct(s.size)));
        if w < size {
            w = size.min(w.max(rates.series_min));
        }
        it.size = w;
        it.hp = w;
        // Вышла отрицательной — 100 000 000.
        let cost = rd10(crate::shopdata::percent(price.into(), pct(s.cost)));
        price = if cost < 0 {
            SERIES_PRICE
        } else {
            cost.min(SERIES_PRICE.into()) as i32
        };
    }
    it.price = price;
    it.armor = level_value(v, "Hull.mAlloy", lv).round_ties_even() as i32;
    it
}

/// Наибольшая цена корпуса с серией.
const SERIES_PRICE: i32 = 100_000_000;

/// Цена корпуса по формуле: `f32` после каждого
/// действия слева направо, `Round` и десятки — в 64 битах, итог — младшие 32 бита как знаковое целое.
pub(crate) fn hull_price(rates: &crate::balance::HullPrice, level: i32, ms: f64, size: i32) -> i32 {
    let s = |x: f64| f64::from(x as f32);
    let b = f64::from(size);
    let small = s(s(b.max(rates.small) * rates.small_rate) - rates.small_offset);
    let medium = s(s(b.max(rates.medium) * rates.medium_rate) - rates.medium_offset);
    let large = s(b.max(rates.large) * rates.large_rate);
    let base = s(s(f64::from(level) * rates.unit) * ms);
    rd10(s(s(s(base * small) * medium) * large)) as i32
}

/// `rd10(x) = ⌊Round(x)/10⌋·10`.
fn rd10(x: f64) -> i64 {
    (x.round_ties_even() as i64).div_euclid(10) * 10
}

/// Значение уровня `n` таблицы `Lang.dat` `key` (нет — 0).
fn level_value(v: &View, key: &str, n: i32) -> f64 {
    v.w.rules
        .shop
        .item_levels
        .get(key)
        .and_then(|x| x.get(usize::try_from(n - 1).ok()?))
        .copied()
        .unwrap_or(0.0)
}

/// Множитель слотов корпуса `Мс`: типы 0…5 — по слотам радара, сканера, дроида, захвата, защиты,
/// орудий, артефактов и форсажа, не меньше 0,2; флагман — 0,05; прочие — 1.
fn slot_mult(v: &View, hull: &GearItem) -> f64 {
    use crate::econ::remap24;
    use crate::path::r24;
    let rates = &v.w.rules.balance.hull_price;
    if hull.hull_kind == 10 {
        return rates.flagship;
    }
    if hull.hull_kind > 5 {
        return 1.0;
    }
    let tables = &v.w.rules.shop;
    let mut m = 1.0;
    for (slot, k) in [
        rates.radar,
        rates.scanner,
        rates.droid,
        rates.hook,
        rates.defense,
    ]
    .iter()
    .enumerate()
    {
        if hull_slot(tables, hull, slot) == Some(false) {
            m = r24(m * k);
        }
    }
    m = r24(m * remap24(
        f64::from(weapon_slots(tables, hull)),
        v.w.rules.balance.birth_scale.gun_min,
        v.w.rules.balance.birth_scale.gun_max,
        rates.weapon,
        1.0,
    ));
    m = r24(m * remap24(
        f64::from(artifact_slots(tables, hull)),
        0.0,
        v.w.rules.balance.birth_scale.artifact_slots,
        rates.artifact,
        1.0,
    ));
    if hull_forsage(tables, hull) == 0 {
        m = r24(m * rates.penalty);
    }
    m.max(rates.minimum)
}

pub(crate) fn pick_name(
    w: &World,
    (own, race): (&[&str], Option<&str>),
    srng: &mut ShipRng,
    label: u8,
    id: ShipId,
    suffix: bool,
) -> String {
    let path = |kind: &str| race.map_or_else(|| kind.to_string(), |r| format!("{kind}.{r}"));
    let mods = &w.rules.shop.mod_ship_names;
    let has = |kind: &str| {
        mods.keys()
            .any(|k| k.split('.').next().is_some_and(|k| k == kind))
    };
    if let Some(names) = own.iter().find(|k| has(k)).and_then(|k| mods.get(&path(k))) {
        let name = name_from(w, names, "", srng, (label, id, suffix));
        if !name.is_empty() {
            return name;
        }
    }
    // В `Lang.dat` доминаторы — блок `Kling`, а подвиды торговцев не различаются.
    let key = path(match own.last() {
        Some(&"Dominator") => "Kling",
        k => k.copied().unwrap_or_default(),
    });
    let names = w.rules.shop.ship_names.get(&key);
    let names = names.map_or(&[][..], |v| v.as_slice());
    name_from(w, names, &key, srng, (label, id, suffix))
}

/// Имя из списка `names` по правилам [`pick_name`].
fn name_from(
    w: &World,
    names: &[String],
    key: &str,
    srng: &mut ShipRng,
    (label, id, suffix): (u8, ShipId, bool),
) -> String {
    let i = srng.int(0, (names.len() as i32 - 1).max(0)) as usize;
    let tail = format!(" -{}-", id % 100 + 1);
    if names.is_empty() {
        return format!("{key} {id}");
    }
    if suffix {
        return format!("{}{tail}", names[i]);
    }
    let taken = |n: &str| {
        w.ships
            .values()
            .chain(w.garrison.values().flatten())
            .any(|s| s.look.label == label && s.name == n)
    };
    let free = (0..names.len())
        .map(|k| &names[(i + k) % names.len()])
        .find(|n| !taken(n));
    match free {
        Some(n) => n.clone(),
        // Заняты все — приписка к проверенному последним, перед вытянутым по кругу.
        None => format!("{}{tail}", names[(i + names.len() - 1) % names.len()]),
    }
}

/// Служебная «планета рождения» доминаторов не с планет: владелец 5, все 20 изобретений
/// уровня 8, в звезде `star`; в списки планет не входит (номер 0).
pub(crate) fn service_planet(star: StarId) -> Planet {
    Planet {
        id: 0,
        star,
        name: String::new(),
        orbit_r: 0.0,
        orbit_angle: 0.0,
        orbit_speed: 0.0,
        size: 0,
        graph: String::new(),
        race: OWNER_DOMINATORS,
        owner: OWNER_DOMINATORS,
        spin_ms: 0,
        spin_step: 0,
        ring: 0,
        seed: 0,
        graph_radius: 0,
        no_landing: true,
        surface: [0; 6],
        orbits: 0,
        sats: 0,
        moons: vec![],
        finds: Vec::new(),
        ai: crate::aidata::AiPlanet::default(),
        econ: crate::model::PlanetEcon {
            inventions: [8; 20],
            ..Default::default()
        },
        shop: Vec::new(),
    }
}

/// Раса 0…4 как индекс.
/// Полная стоимость обучения навыкам `ПНС`.
pub(crate) const SKILLS_COST: f64 = 499_200.0;

/// Звание и пиратское звание игрока 1 — того же, что `Player()` скриптов; игрока нет — `None`.
fn player_ranks(w: &World) -> Option<(u8, u8)> {
    let id = crate::scripts::script_player(w)?;
    w.ships.get(&id).map(|s| (s.ai.rank, s.ai.pirate_rank))
}

/// Очки звания новорождённого: `I[0, порог(звание) div 2]`.
fn birth_points(
    rules: &crate::balance::BirthScale,
    thresholds: &[u32; 7],
    srng: &mut ShipRng,
    rank: u8,
) -> u32 {
    let thr = thresholds.get(usize::from(rank)).copied().unwrap_or(0);
    srng.int(0, (thr / rules.rank_div) as i32).max(0) as u32
}

/// Опыт новорождённого — в опыт и свободный опыт.
fn give_exp(s: &mut Ship, exp: i64) {
    s.ai.exp = s.ai.exp.saturating_add(exp);
    s.ai.free_exp = s.ai.free_exp.saturating_add(exp);
}

fn round(x: f64) -> f64 {
    x.round_ties_even()
}

fn race_index(race: i32) -> usize {
    race.clamp(0, 4) as usize
}

#[derive(Clone, Copy)]
enum PirateTraining {
    Immediate,
    AtLanding,
    AfterBoost(f64),
}

impl World {
    /// Следующий номер корабля: счётчик сейва (поле 61) и счётчик мира для новых игроков растут вместе.
    pub(crate) fn take_ship_id(&mut self) -> ShipId {
        let id = self.ai.next_ship_id.max(self.next_ship_id);
        self.ai.next_ship_id = id + 1;
        self.next_ship_id = id + 1;
        id
    }

    /// Следующий номер дыры.
    pub(crate) fn take_hole_id(&mut self) -> u32 {
        let next = self.holes.keys().next_back().map_or(1, |x| x + 1);
        let id = self.ai.next_hole.max(next);
        self.ai.next_hole = id + 1;
        id
    }

    /// Следующий номер предмета (корень сейва, поле 62).
    pub(crate) fn take_item_id(&mut self) -> u32 {
        let id = self.ai.next_item_id;
        self.ai.next_item_id = id.wrapping_add(1);
        id
    }

    /// Звёзд всего, коалиции и доминаторов.
    pub(crate) fn star_sides(&self) -> (usize, usize, usize) {
        let live = || self.stars.values().filter(|s| !s.ai.faction);
        let coal = live().filter(|s| s.ai.control[0] == SIDE_COALITION).count();
        let dom = live()
            .filter(|s| s.ai.control[0] == SIDE_DOMINATORS)
            .count();
        (self.stars.len(), coal, dom)
    }

    /// Домашние корабли планеты с меткой `label` (родная планета `home`), в звёздах и гарнизонах.
    pub(crate) fn home_ships(&self, planet: PlanetId, label: u8) -> usize {
        self.ships
            .values()
            .chain(self.garrison.values().flatten())
            .filter(|s| s.look.label == label && s.ai.home == planet)
            .count()
    }

    pub fn home_transports(&self, planet: PlanetId) -> usize {
        self.home_ships(planet, LABEL_TRANSPORT)
    }

    pub(crate) fn coalition_births(&mut self, p: &mut Planet, rng: &mut ShipRng, d: &SpawnDraws) {
        let race = race_index(p.race);
        if d.ranger && rng.unit() < self.rules.balance.new_ship.ranger {
            self.birth(p, rng, Birth::Ranger);
            if let Some(home) = self.planets.get(&p.id) {
                p.ai.relations.clone_from(&home.ai.relations);
                p.ai.home_rangers = home.ai.home_rangers;
            }
        }
        if d.trader {
            let u = rng.unit();
            if u < self.rules.balance.new_ship.transport
                && self.home_ships(p.id, LABEL_TRANSPORT)
                    < self.rules.balance.new_ship.max_transport
            {
                self.birth(p, rng, Birth::Trader);
            }
        }
        if d.pirate
            && rng.unit()
                < (self.rules.balance.birth.pirate_rel[race]
                    / self.rules.balance.new_ship.pirate_scale)
                    .powi(2)
        {
            let b = Birth::Pirate {
                clan: false,
                kind: 0,
                percent: 100,
            };
            self.birth_with_training(p, rng, b, None, PirateTraining::AtLanding, true);
        }
        let (_, coal, _) = self.star_sides();
        let n = if coal > 1 {
            1.0
        } else {
            self.rules.balance.new_ship.last_star
        };
        if rng.unit() < self.rules.balance.new_ship.military * n {
            let cap = remap(
                f64::from(p.size),
                self.rules.balance.new_ship.size_min,
                self.rules.balance.new_ship.size_max,
                self.rules.balance.new_ship.capacity_min,
                self.rules.balance.new_ship.capacity_max,
            ) * n;
            if (self.home_ships(p.id, LABEL_MILITARY) as f64) < cap {
                self.birth(p, rng, Birth::Warrior { flagship: false });
            } else if self.ai.ranger_quotas[race] > 0
                && rng.unit() < self.rules.balance.new_ship.flagship
            {
                // Сутки планеты дают флагману двойной бюджет: тот же процент, что второй аргумент
                // `BuyBigWarrior`, где по умолчанию 100.
                let funds = rd(self.rules.balance.new_ship.flagship_budget * 100.0);
                self.birth_with(
                    p,
                    rng,
                    Birth::Warrior { flagship: true },
                    Some((u32::MAX, funds.into())),
                );
            }
        }
    }

    /// Проверки появления обычной пиратской планеты: пират клана `U < 0,02·Шп`, воин
    /// пиратов `U < 0,05·Шг` (вид по `I[0,9]` генератора планеты после бюджета), торговец `U < 0,02` при нуле
    /// домашних. Шансы `Шп`, `Шг` целиком (тип победы, сложность `L0`, соседи, сбитые пираты, бой, теснота) считает
    /// `World::spawn_draws` (`econ.rs`).
    pub(crate) fn pirate_planet_births(&mut self, p: &Planet, rng: &mut ShipRng, d: &SpawnDraws) {
        // Доля бюджета пирата пиратской планеты: `remap(С; −10, 20; 50, 200)`, в созвездии 20 — 200.
        let percent = if d.forbidden {
            self.rules.balance.new_ship.pirate_capital
        } else {
            rd(remap(
                f64::from(d.neighbourhood),
                -self.rules.balance.new_ship.hostile,
                self.rules.balance.new_ship.friendly,
                self.rules.balance.new_ship.pirate_min,
                self.rules.balance.new_ship.pirate_max,
            ))
        };
        if d.clan && rng.unit() < self.rules.balance.new_ship.clan * d.clan_chance {
            let b = Birth::Pirate {
                clan: true,
                kind: 0,
                percent,
            };
            let training = self.planet_pirate_training(d.forbidden, false);
            self.birth_with_training(p, rng, b, None, training, true);
        }
        if d.clan_warrior
            && rng.unit() < self.rules.balance.new_ship.clan_warrior * d.warrior_chance
        {
            let b = Birth::Pirate {
                clan: true,
                kind: CLAN_WARRIOR,
                percent,
            };
            let training = self.planet_pirate_training(d.forbidden, true);
            self.birth_with_training(p, rng, b, None, training, true);
        }
        if d.clan_trader {
            let u = rng.unit();
            let beaten = self.coalition_beaten();
            let rate = self.rules.balance.new_ship.clan_trader;
            let chance = if beaten && rate == crate::balance::NewShip::default().clan_trader {
                0.05
            } else {
                rate
            };
            if u < chance && self.home_transports(p.id) <= usize::from(beaten) {
                self.birth(p, rng, Birth::Trader);
            }
        }
    }

    /// Начальное Кп или Кг для усиления созвездия 20.
    fn planet_pirate_training(&self, forbidden: bool, warrior: bool) -> PirateTraining {
        let rates = &self.rules.balance.new_ship;
        let victory = self.boss_turn(12);
        if !forbidden || victory == 3 {
            return PirateTraining::AtLanding;
        }
        let (_, coalition, _) = self.star_sides();
        let pirates = self
            .stars
            .values()
            .filter(|s| !s.ai.faction && s.ai.control[0] == SIDE_PIRATES)
            .count();
        let ratio = if pirates == 0 {
            0.0
        } else {
            coalition as f64 / pirates.saturating_sub(1).max(1) as f64
        };
        let basic = match (victory, warrior) {
            (1, false) | (2, true) => 1.0 - rates.loss * ratio,
            (1, true) | (2, false) => 1.0 + rates.gain * ratio,
            (5, false) => rates.pirate_strength,
            (5, true) => rates.warrior_strength,
            _ => 1.0,
        };
        PirateTraining::AfterBoost(basic * (1.0 + rates.ratio * ratio * ratio).min(rates.ratio_cap))
    }

    /// Бюджет нового корабля: тяга U генератора планеты (у рейнджера — с хода 300), `remap` в долю
    /// наибольшего капитала, предел `L`, доля в процентах; воину — множители доли коалиции и войны (`U < 0,8`).
    fn budget(&self, rng: &mut ShipRng, b: Birth) -> u32 {
        let rates = &self.rules.balance.new_ship;
        let max = f64::from(self.ai.max_capital);
        let mut pick = |a: f64, z: f64| f64::from(rd(remap(rng.unit(), 0.0, 1.0, a, z) * max));
        let money = match b {
            // Предел рейнджера `L` = 500 000 — и до хода 300, где бюджет без тяги.
            Birth::Ranger if self.day < rates.early_days => max.min(rates.ranger_limit),
            Birth::Ranger => pick(rates.ranger_min, rates.ranger_max)
                .min(f64::from(self.ai.avg_capital))
                .min(rates.ranger_limit),
            Birth::Trader | Birth::TraderOf(_) => {
                pick(rates.trader_min, rates.trader_max).min(rates.trader_limit)
            }
            // Пират клана: предел, затем
            // `remap(доля доминаторов + доля коалиции; ×0,7 … ×1,2)`, множитель войны по итогу пиратов (второе число
            // поля 48, `war[1]`; вторая `U` тянется всегда), процент — после; `Round` после каждого шага. Без второй `U`
            // вид `I[0, 9]` и все тяги планеты после него сдвигались: вид 1 вместо 2…3, торговец пиратской планеты 213
            // `r007tape_A` 343 не рождался. На главной пиратской 331 `regress_menu_A` 306 у движка до
            // рождения есть своя лишняя тяга, там генератор галактики пока расходится.
            Birth::Pirate {
                clan: true,
                kind: CLAN_WARRIOR,
                percent,
            } => {
                let (all, coal, dom) = self.star_sides();
                let all = all.max(1) as f64;
                let share = (dom as f64 * 100.0 / all).round_ties_even()
                    + (coal as f64 * 100.0 / all).round_ties_even();
                let x = pick(rates.bandit_min, rates.bandit_max).min(rates.bandit_limit);
                let x = round(x * remap(share, 0.0, 100.0, rates.strong, rates.weak));
                let x = self.war_factor(rng, x, self.ai.war[1]);
                round(x * f64::from(percent) / 100.0)
            }
            // Пират независимый и пират клана `BuyPirate(%)` (тип 0): одна `U`, предел, процент.
            Birth::Pirate { percent, .. } => {
                pick(rates.bandit_min, rates.bandit_max).min(rates.bandit_limit)
                    * f64::from(percent)
                    / 100.0
            }
            // Воин и флагман: доля коалиции — `×1,2…×0,7`; множитель войны — по итогу **коалиции**
            // (третье число поля 48, у нас `war[2]`); `Round` после каждого шага. Процент (сутки планеты флагману — 200,
            // скрипт — свой аргумент) — после множителей, предел `birth_with`.
            Birth::Warrior { .. } => {
                let (all, coal, _) = self.star_sides();
                let share = (coal as f64 * 100.0 / all.max(1) as f64).round_ties_even();
                let x = pick(rates.military_min, rates.military_max).min(rates.military_limit);
                let x = round(x * remap(share, 0.0, 100.0, rates.weak, rates.strong));
                self.war_factor(rng, x, self.ai.war[2])
            }
            Birth::Dominator { kind, .. } => {
                max * self.rules.balance.birth.dominator_money[usize::from(kind.clamp(1, 7) - 1)]
            }
        };
        rd(money).max(0) as u32
    }

    /// Множитель войны бюджета: `U` тянется всегда; при `U > 1 − War` (0,2) —
    /// `× remap(итог, −5, 5, ×2, ×0,5)` с обрезкой, затем `Round`.
    fn war_factor(&self, rng: &mut ShipRng, x: f64, score: i32) -> f64 {
        let rates = &self.rules.balance.new_ship;
        if rng.unit() > 1.0 - rates.war {
            round(
                x * remap(
                    f64::from(score),
                    -rates.war_span,
                    rates.war_span,
                    rates.war_loss,
                    rates.war_win,
                ),
            )
        } else {
            x
        }
    }

    /// Порождение корабля `b` на планете `p`: бюджет (тяги планеты), номер, зерно, корабль по виду, покупки,
    /// место в мире; счётчик звезды «дней без порождения» := 0. Возвращает номер нового корабля.
    pub(crate) fn birth(&mut self, p: &Planet, rng: &mut ShipRng, b: Birth) -> ShipId {
        self.birth_with(p, rng, b, None)
    }

    /// Порождение для группы скрипта: то же, но тревога планеты воина не
    /// поднимает — приказа «взлёт» нет.
    pub(crate) fn birth_in_group(&mut self, p: &Planet, rng: &mut ShipRng, b: Birth) -> ShipId {
        self.birth_with_training(p, rng, b, None, PirateTraining::AtLanding, false)
    }

    /// Порождение функцией скрипта (`BuyPirate`, `BuyWarrior`): навыки нового пирата нулевые до первой посадки — сразу
    /// тренируется только клан налёта на базу.
    pub(crate) fn birth_by_script(
        &mut self,
        p: &Planet,
        rng: &mut ShipRng,
        b: Birth,
        limit: Option<(u32, i64)>,
    ) -> ShipId {
        self.birth_with_training(p, rng, b, limit, PirateTraining::AtLanding, true)
    }

    /// То же с пределом бюджета `limit` = (предел, процент): `BuyRanger` скрипта — бюджет не больше
    /// предела, затем × процент / 100.
    pub(crate) fn birth_with(
        &mut self,
        p: &Planet,
        rng: &mut ShipRng,
        b: Birth,
        limit: Option<(u32, i64)>,
    ) -> ShipId {
        self.birth_with_training(p, rng, b, limit, PirateTraining::Immediate, true)
    }

    fn birth_with_training(
        &mut self,
        p: &Planet,
        rng: &mut ShipRng,
        mut b: Birth,
        limit: Option<(u32, i64)>,
        pirate_training: PirateTraining,
        alarm: bool,
    ) -> ShipId {
        if let Birth::Dominator { series, .. } = &mut b {
            *series = self.newborn_series(p.star, *series);
        }
        let mut money = self.budget(rng, b);
        if let Some((cap, percent)) = limit {
            money = rd(f64::from(money.min(cap)) * percent as f64 / 100.0).max(0) as u32;
        }
        if let Birth::Pirate { kind, .. } = &mut b
            && *kind == CLAN_WARRIOR
        {
            *kind = match rng.int(0, self.rules.balance.birth_scale.clan_roll) {
                0..=3 => 1,
                4..=7 => 2,
                _ => 3,
            };
        }
        let id = self.take_ship_id();
        let seed = self.draw_seed();
        let mut srng = ShipRng(seed);
        let mut s = self.newborn(p, id, seed);
        s.ai.money = money;
        // Усиление пирата созвездия 20 — после покупок рождения.
        let mut boost = None;
        let calls = match b {
            Birth::Ranger => self.make_ranger(&mut s, p, &mut srng),
            Birth::Trader => self.make_trader(&mut s, p, &mut srng, None),
            Birth::TraderOf(k) => self.make_trader(&mut s, p, &mut srng, Some(k)),
            Birth::Pirate { clan, kind, .. } => {
                // Раса пилота: раса планеты; на главной пиратской —
                // `seeded(0…4, состояние генератора планеты)` без тяги.
                let race = if p.ai.main_pirate {
                    (rng.0 % 5) as i32
                } else {
                    p.race
                };
                let calls = self.make_pirate(&mut s, race, &mut srng, clan, kind);
                match pirate_training {
                    PirateTraining::Immediate => {
                        buy::train_skills(&View::new(self), &mut s);
                        calls
                    }
                    PirateTraining::AtLanding => calls,
                    PirateTraining::AfterBoost(strength) => {
                        boost = Some(strength);
                        calls
                    }
                }
            }
            Birth::Warrior { flagship } => self.make_warrior(&mut s, p, &mut srng, flagship),
            Birth::Dominator { kind, series } => {
                self.make_dominator(&mut s, &mut srng, kind, series);
                0
            }
        };
        s.ai.rng = srng.0;
        // Сглаженные скорости новорождённого — обе от начального снаряжения, до покупок
        // рождения; у доминатора 0.
        let start = if matches!(b, Birth::Dominator { .. }) {
            0
        } else {
            rd(self.formula_speed(&s))
        };
        (s.ai.smooth_speed, s.ai.enemy_speed) = (start, start);
        // События 45 и 44 раскладок этих покупок — когда корабль уже в мире.
        let codes = calls > 0 && self.act_ready();
        let before = codes.then(|| s.clone());
        let mut log = buy::WearLog::new();
        if calls > 0 {
            log = self.newborn_purchases(&mut s, p, rng, calls);
        }
        // Усиливаются уже купленные вещи, затем обучение и ещё три обычные покупки.
        if let Some(strength) = boost {
            let mut srng = ShipRng(s.ai.rng);
            self.boost_pirate_at_birth(&mut s, &mut srng, strength);
            s.ai.rng = srng.0;
            let calls = self.rules.balance.birth_scale.boost_calls;
            log.append(&mut self.newborn_purchases(&mut s, p, rng, calls));
        }
        let now = codes.then(|| s.clone());
        self.count_birth(&s, b);
        self.place_newborn(s, p, matches!(b, Birth::Warrior { .. }), alarm);
        if let (Some(b), Some(n)) = (before, now) {
            self.wear_events(&b, &n, &log);
        }
        id
    }

    /// Серия новорождённого доминатора в звезде `star`: сторона звезды — не доминаторы, и серия Террон при живом Терроне, дошедшем
    /// до звезды, или серия Блазер после дня его самоуничтожения (`[7]` поля 54) — Келлер.
    pub(crate) fn newborn_series(&self, star: StarId, series: u8) -> u8 {
        let home = self
            .stars
            .get(&star)
            .is_some_and(|st| st.ai.control[0] == SIDE_DOMINATORS);
        let terron = self.ai.bosses[2];
        let lost = match series {
            0 => self.boss_turn(7) != 0,
            2 => terron != 0 && self.ships.contains_key(&terron) && self.terron_phase() == 2,
            _ => false,
        };
        if lost && !home { 1 } else { series }
    }

    /// Зерно нового корабля: `I[100000, 2³¹ − 1]` генератора галактики.
    pub(crate) fn draw_seed(&mut self) -> u32 {
        let mut g = ShipRng(self.ai.rng);
        let seed = g.int(100_000, i32::MAX) as u32;
        self.ai.rng = g.0;
        seed
    }

    /// Общие поля новорождённого: на планете `p` в `(0, 0)`, без приказа, «последний обработанный день» −1,
    /// «дней без игрока» 100, родная планета — `p`, генератор корабля — зерно.
    pub(crate) fn newborn(&self, p: &Planet, id: ShipId, seed: u32) -> Ship {
        Ship {
            id,
            name: String::new(),
            ship_type: 0,
            owner: p.race,
            race: p.race,
            star: p.star,
            x: 0.0,
            y: 0.0,
            angle: 0.0,
            speed: 0.0,
            graph: String::new(),
            order: Order::none(),
            planet: Some(p.id),
            hyper: false,
            from_star: 0,
            seed,
            list_pos: 0,
            afterburner: false,
            collision_radius: self.rules.balance.birth_scale.radius,
            human: false,
            gear: Gear {
                health: vec![0.0; 24],
                ..Gear::default()
            }
            .into(),
            player: None,
            look: ShipLook::default(),
            docked: None,
            ai: AiShip {
                rng: seed,
                home: p.id,
                last_day: -1,
                no_player_days: self.rules.balance.birth_scale.unseen,
                birth_day: self.day,
                smooth: [0.0, 0.0, 0.0, 1.0],
                relations: p.ai.relations.clone(),
                face: -1,
                health: crate::health::Health {
                    days: vec![[0; 3]; 24],
                    ..crate::health::Health::default()
                },
                ..AiShip::default()
            },
            market: None,
            shop: Vec::new(),
        }
    }

    /// Метка, владелец, картинка и подпись корпуса новорождённого.
    pub(crate) fn set_kind(s: &mut Ship, label: u8, owner: i32, graph: String) {
        s.ship_type = i32::from(label);
        s.owner = owner;
        s.look.label = label;
        s.graph = graph;
    }

    /// Бесплатный корпус при рождении. Стартовый корпус
    /// флагмана сразу без серии. В магазине выбор серии вызывается и для него.
    pub(crate) fn give_hull(&mut self, s: &mut Ship, hull: (u8, i32, i32), owner: u8) {
        let (hull_type, level, size) = hull;
        let series = if hull_type == 10 {
            -1
        } else {
            let mut g = ShipRng(self.ai.rng);
            let series = crate::shopdata::pick_series_with(
                (&self.rules.shop, &self.rules.balance.economy.market),
                &mut g,
                owner,
                hull_type,
                crate::shopdata::tech_level(self),
                1,
                self.rules.balance.birth_scale.series,
            );
            self.ai.rng = g.0;
            series
        };
        let id = self.take_item_id();
        let v = View::new(self);
        s.gear.equipment = vec![hull_item(&v, hull_type, level, size, owner, series, id)];
        Self::sync_hull_look(s);
    }

    /// Подпись корпуса для вида на экране — по первому корпусу.
    pub(crate) fn sync_hull_look(s: &mut Ship) {
        s.look.hull = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == HULL)
            .map(|h| HullLook {
                weight: h.size,
                kind: h.hull_kind,
                owner: h.owner,
                flagship: h.flagship,
            });
    }

    /// Есть ли у корпуса корабля слот вида `v` (0 радар, 1 сканер, 2 дроид, 3 захват, 4 защита).
    pub(crate) fn has_slot(&self, s: &Ship, v: usize) -> bool {
        s.gear
            .equipment
            .iter()
            .find(|i| i.kind == HULL)
            .and_then(|h| hull_slot(&self.rules.shop, h, v))
            .unwrap_or(true)
    }

    fn make_trader(
        &mut self,
        s: &mut Ship,
        p: &Planet,
        srng: &mut ShipRng,
        sub: Option<u8>,
    ) -> usize {
        let race = race_index(p.race);
        // Подвид: при случайном — первая тяга корабля `I[0,100]`; заданный — без тяги.
        let sub = sub.unwrap_or_else(|| self.rules.balance.spawn.trader_kind(srng.int(0, 100)));
        let own = ["TransportTransport", "TransportLiner", "TransportDiplomat"];
        let own = [own[usize::from(sub)], "Transport"];
        let names = (&own[..], Some(RACE_NAMES[race]));
        s.name = pick_name(self, names, srng, LABEL_TRANSPORT, s.id, false);
        let kind = ["Transport", "Liner", "Diplomat"][usize::from(sub)];
        Self::set_kind(
            s,
            LABEL_TRANSPORT,
            p.race,
            format!("Ship.{}.{kind}", RACE_NAMES[race]),
        );
        s.ai.sub_kind = sub;
        s.ai.standing = 4;
        // Звание и опыт по званию игрока 1, только если игрок есть; «нулевой стартовый опыт» — без опыта и без тяги второй порции.
        let zero_exp = self.rule(25).is_some_and(|b| b != 0);
        if let Some((pr, _)) = player_ranks(self) {
            let rank = srng.int(0, i32::from(pr)).min(3) as u8;
            s.ai.rank = rank;
            s.ai.rank_points = birth_points(
                &self.rules.balance.birth_scale,
                &self.rules.balance.rank.thresholds,
                srng,
                rank,
            );
        }
        if let Some(rank) = player_ranks(self).filter(|_| !zero_exp).map(|_| s.ai.rank) {
            let tu = f64::from(crate::shopdata::tech_level(self));
            let first = rd(remap(
                f64::from(rank),
                0.0,
                self.rules.balance.birth_scale.rank_ceiling,
                self.rules.balance.birth.skills_cost / self.rules.balance.new_ship.merchant_start,
                self.rules.balance.birth.skills_cost / self.rules.balance.new_ship.merchant_end,
            ));
            let x = srng.int(
                (self.rules.balance.birth.skills_cost / self.rules.balance.new_ship.merchant_skill)
                    as i32,
                (self.rules.balance.birth.skills_cost / self.rules.balance.new_ship.merchant_extra)
                    as i32,
            );
            let second = rd(remap(
                tu,
                self.rules.balance.birth_scale.experience_tech,
                8.0,
                self.rules.balance.birth.skills_cost / self.rules.balance.new_ship.merchant_skill,
                f64::from(x),
            ));
            give_exp(s, i64::from(first) + i64::from(second));
        }
        let owner = p.owner.clamp(0, 7) as u8;
        let hook = srng.int(1, 10) > self.rules.balance.new_ship.trader_hook;
        let mut bits = vec![
            (TANK, 0, 1, self.rules.balance.new_ship.tank),
            (ENGINE, 0, 1, self.rules.balance.new_ship.engine),
            (OFFER_WEAPON, 1, 1, self.rules.balance.new_ship.weapon),
        ];
        let hull = (
            3 + sub,
            1,
            [
                self.rules.balance.new_ship.transport_hull,
                self.rules.balance.new_ship.liner_hull,
                self.rules.balance.new_ship.diplomat_hull,
            ][usize::from(sub)],
        );
        // Корпус торговца — владельца корабля (расы), не планеты: на пиратской планете серия выбирается по расе (в
        // сейвах у всех 1 069 торговцев владелец корпуса = владелец корабля; `regress_menu_A` 324 — 1272, серия 79).
        self.give_hull(s, hull, s.owner.clamp(0, 7) as u8);
        // На пиратской планете корпус «построен пиратами», как у рейнджера и пирата: в сейвах обеих партий 6 из 6
        // торговцев, рождённых на планетах владельца 7 (`r007tape_A` 343: 1350 на планете 213).
        if p.owner == OWNER_PIRATES
            && let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL)
        {
            h.pirate_built = true;
        }
        // Захват — сразу после двигателя, до орудия (номера предметов: `regress_menu_A` 305, торговец 1257 — бак 136016,
        // двигатель 136017, захват 136018, орудие 136019).
        if hook && self.has_slot(s, 3) {
            bits.insert(
                2,
                (HOOK, 0, srng.int(1, 1), self.rules.balance.new_ship.hook),
            );
        }
        bits.push((
            RADAR,
            0,
            1,
            self.rules.balance.spawn.radar[(srng.int(2, 4) - 2) as usize],
        ));
        self.add_gear(s, owner, &bits);
        // Навыки «автоматически»: тренировка по свободному опыту, тяг нет.
        crate::ai::buy::train_skills(&View::new(self), s);
        self.rules.balance.birth_scale.trader_calls
    }

    /// Добавить к снаряжению корабля предметы `bits` (вид, номер орудия, уровень, размер) с новыми номерами.
    pub(crate) fn add_gear(&mut self, s: &mut Ship, owner: u8, bits: &[(u8, u8, i32, i32)]) {
        let ids: Vec<u32> = bits.iter().map(|_| self.take_item_id()).collect();
        let v = View::new(self);
        for (&(kind, weapon, lv, sz), id) in bits.iter().zip(ids) {
            s.gear
                .equipment
                .push(gear(&v, kind, weapon, lv, sz, owner, id));
        }
    }

    /// Имя, вид, положение, звания и опыт пирата расы `race`: имя — первая тяга корабля; положение 5 —
    /// независимый, 7 — клана вида 0, 8 — клана видов 1…3; звание (у клана — и пиратское) по игроку 1, только
    /// если игрок есть; опыт без тяги. Итог — владелец корабля.
    fn pirate_identity(
        &self,
        s: &mut Ship,
        race: i32,
        srng: &mut ShipRng,
        clan: bool,
        kind: u8,
    ) -> i32 {
        let ri = race_index(race);
        let names = (&["Pirate"][..], Some(RACE_NAMES[ri]));
        s.name = pick_name(self, names, srng, LABEL_PIRATE, s.id, false);
        let owner = if clan { OWNER_PIRATES } else { race };
        let pic = if clan { "PirateClan" } else { "Pirate" };
        Self::set_kind(
            s,
            LABEL_PIRATE,
            owner,
            format!("Ship.{}.{pic}", RACE_NAMES[ri]),
        );
        s.look.pirate_kind = kind;
        s.ai.standing = match (clan, kind) {
            (false, _) => 5,
            (true, 0) => 7,
            _ => 8,
        };
        if let Some((pr, ppr)) = player_ranks(self) {
            let rank =
                srng.int(0, i32::from(pr))
                    .min(i32::from(self.rules.balance.new_ship.pirate_rank)) as u8;
            s.ai.rank = rank;
            s.ai.rank_points = birth_points(
                &self.rules.balance.birth_scale,
                &self.rules.balance.rank.thresholds,
                srng,
                rank,
            );
            if owner == OWNER_PIRATES {
                let prank = srng
                    .int(0, i32::from(ppr))
                    .min(i32::from(self.rules.balance.new_ship.pirate_rank))
                    as u8;
                s.ai.pirate_rank = prank;
                s.ai.pirate_points = birth_points(
                    &self.rules.balance.birth_scale,
                    &self.rules.balance.rank.pirate_thresholds,
                    srng,
                    prank,
                );
            }
            // «Нулевой стартовый опыт»: опыта нет (тяги у пирата и так нет).
            if !self.rule(25).is_some_and(|b| b != 0) {
                let exp = rd(remap(
                    f64::from(rank),
                    0.0,
                    self.rules.balance.birth_scale.rank_ceiling,
                    self.rules.balance.birth.skills_cost
                        / self.rules.balance.new_ship.pirate_skill_min,
                    self.rules.balance.birth.skills_cost
                        / self.rules.balance.new_ship.pirate_skill_max,
                ));
                give_exp(s, i64::from(exp));
            }
        }
        owner
    }

    /// Пират, собранный игроком на базе союзных доминаторов `base`: дом — планета `home`,
    /// пират клана вида 0 расы `race` (имя, звания, опыт — как у порождённого, [`World::pirate_identity`]); снаряжение
    /// — `parts` (корпус первым, всё надето, орудия по местам 0…4), своих покупок нет; деньги `сумма цен деталей div 10
    /// + 1000`; сразу пристыкован к базе; счётчик клановых пиратов +1. Итог — номер корабля.
    pub(crate) fn assembled_pirate(
        &mut self,
        base: ShipId,
        home: PlanetId,
        race: i32,
        mut parts: Vec<GearItem>,
    ) -> Option<ShipId> {
        let p = self.planets.get(&home)?.clone();
        let (star, x, y) = self.ships.get(&base).map(|b| (b.star, b.x, b.y))?;
        let id = self.take_ship_id();
        let seed = self.draw_seed();
        let mut srng = ShipRng(seed);
        let mut s = self.newborn(&p, id, seed);
        self.pirate_identity(&mut s, race, &mut srng, true, 0);
        s.race = race;
        s.ai.rng = srng.0;
        let sum: u64 = parts
            .iter()
            .map(|i| u64::try_from(i.price).unwrap_or(0))
            .sum();
        s.ai.money = (sum / self.rules.balance.new_ship.purse_divisor
            + self.rules.balance.new_ship.purse_base)
            .min(u64::from(u32::MAX)) as u32;
        parts.sort_by_key(|i| i.kind != HULL);
        for it in &mut parts {
            it.installed = true;
        }
        s.gear.equipment = parts;
        Self::sync_hull_look(&mut s);
        // Навыки — тренировкой ИИ по свободному опыту, без тяг.
        crate::ai::buy::train_skills(&View::new(self), &mut s);
        s.planet = None;
        s.docked = Some(base);
        s.star = star;
        (s.x, s.y) = (x, y);
        s.speed = self.formula_speed(&s);
        s.ai.smooth_speed = rd(s.speed);
        s.ai.enemy_speed = s.ai.smooth_speed;
        // Гладкие показатели — после стыковки и навыков, до отношения и напарничества.
        crate::ai::buy::first_smooth(&View::new(self), &mut s);
        s.list_pos = self.next_list_pos;
        self.next_list_pos += 1;
        self.ai.pirate_counts[1] += 1;
        self.newborn_relations(&mut s);
        self.ships.insert(id, s);
        Some(id)
    }

    /// Свой список отношений транспорта и пирата, рождённых позже заведения галактики: по
    /// рейнджерам списка — транспорт `ОВ[владелец][владелец рейнджера]`, пират `min(50, ОВ[владелец][владелец
    /// рейнджера] − 20)` одним байтом без знака: −20 к рейнджеру владельца 5 или 6 — это 236; копии отношений родной планеты нет (сейвы обеих партий: 24 транспорта — таблица, 7 пиратов — все
    /// 30; `r007tape_A` 347: транспорт 1357 малоков к рейнджеру-человеку — 70, у планеты 1 — 25).
    fn newborn_relations(&self, s: &mut Ship) {
        if !matches!(s.ship_type, 2 | 3) {
            return;
        }
        let table = &self.rules.balance.relations;
        let pirate = s.ship_type == 3;
        s.ai.relations = self
            .ai
            .ranger_ids
            .iter()
            .map(|j| match self.ships.get(j) {
                Some(r) if pirate => {
                    (i32::from(table.between(s.owner, r.owner)) - 20).min(50) as u8
                }
                Some(r) => table.between(s.owner, r.owner),
                None => 0,
            })
            .collect();
    }

    /// Пират: имя — первая тяга корабля; корпус 250 уровня 1, бак 20, двигатель `40·{2,0; 1,5}` уровня
    /// `I[1,2]`, захват уровня `I[1,2]` (если слот), орудие 1 размера 30, радар по `I[2,4]`; три вызова покупки и ещё
    /// два у вида ≠ 0. Положение: 5 — независимый, 7 — клана вида 0, 8 — клана видов 1…3.
    fn make_pirate(
        &mut self,
        s: &mut Ship,
        race: i32,
        srng: &mut ShipRng,
        clan: bool,
        kind: u8,
    ) -> usize {
        s.race = race;
        let owner = self.pirate_identity(s, race, srng, clan, kind);
        let item_owner = owner.clamp(0, 7) as u8;
        let hull_owner = if clan {
            race_index(s.race) as u8
        } else {
            item_owner
        };
        self.give_hull(
            s,
            (2, 1, self.rules.balance.new_ship.pirate_hull),
            hull_owner,
        );
        // У пирата с владельцем 7 корпус «построен пиратами», у независимого — нет.
        if clan && let Some(h) = s.gear.equipment.first_mut() {
            h.pirate_built = true;
        }
        // Двигатель: уровень первым, размер вторым.
        let rates = &self.rules.balance.new_ship;
        let engine_level = srng.int(1, rates.engine_level);
        let engine_size = if srng.int(0, 1) == 0 {
            rates.engine
        } else {
            rates.small_engine
        };
        let mut bits = vec![
            (TANK, 0, 1, rates.tank),
            (ENGINE, 0, engine_level, engine_size),
        ];
        if self.has_slot(s, 3) {
            bits.push((HOOK, 0, srng.int(1, rates.hook_level), rates.hook));
        }
        bits.push((OFFER_WEAPON, 1, 1, rates.weapon));
        bits.push((
            RADAR,
            0,
            1,
            self.rules.balance.spawn.radar[(srng.int(2, 4) - 2) as usize],
        ));
        self.add_gear(s, item_owner, &bits);
        if kind == 0 {
            self.rules.balance.birth_scale.pirate_calls
        } else {
            self.rules.balance.birth_scale.clan_calls
        }
    }

    /// Усиление при рождении на пиратской планете созвездия 20.
    fn boost_pirate_at_birth(&self, s: &mut Ship, rng: &mut ShipRng, mut strength: f64) {
        let rates = &self.rules.balance.new_ship;
        let view = View::new(self);
        while strength > 1.0 {
            let index = rng.int(0, s.gear.equipment.len() as i32 - 1) as usize;
            let item = &mut s.gear.equipment[index];
            buy::improve_any(&view, item, item.kind.saturating_sub(49));
            give_exp(s, s.ai.exp / rates.extra_exp);
            s.ai.money = (s.ai.money / rates.money_divisor).saturating_mul(rates.money_factor);
            strength *= rates.decay;
        }
        buy::train_skills(&view, s);
    }

    /// Воин или флагман: имя — первая тяга корабля, всегда с « -{номер mod 100 + 1}-».
    /// - Воин: корпус 250 уровня `min(Т, remap(Т; 1, 8; 1, 6) + I[−2, 2])` в 1…6, бак 20, двигатель 80, орудие 1,
    ///   орудие 3 (если слот), радар; нехватка места — корпус растёт на нехватку + 10; пять вызовов покупки.
    /// - Флагман: корпус 750 (тип 10) уровня `remap(Т; 1, 8; 3, 8) + I[−2, 2]` в 3…8, бак и двигатель вдвое, три
    ///   орудия 3 вдвое, радар и сканер вдвое; восемь вызовов покупки; квота рейнджеров расы −1.
    ///
    /// Навыки — «автоматически» по свободному опыту после снаряжения. «Технология сильнейшего
    /// рейнджера» — [`World::strongest_ranger_hull_level`]. У обычного воина базовое снаряжение уровня 1.
    /// Орудия берут средние размеры из таблицы, радар — размер по одной тяге при наличии места.
    fn make_warrior(
        &mut self,
        s: &mut Ship,
        p: &Planet,
        srng: &mut ShipRng,
        flagship: bool,
    ) -> usize {
        let race = race_index(p.race);
        let names = (&["Warrior"][..], Some(RACE_NAMES[race]));
        s.name = pick_name(self, names, srng, LABEL_MILITARY, s.id, true);
        Self::set_kind(
            s,
            LABEL_MILITARY,
            p.race,
            format!("Ship.{}.Warrior", RACE_NAMES[race]),
        );
        s.ai.standing = 2;
        s.ai.sub_kind = u8::from(flagship);
        let t = f64::from(crate::shopdata::tech_level(self));
        // Звание по игроку 1: `I[0, min(5, звание + 2)]`, у флагмана +1 и не ниже 4; опыт — две порции, тяга
        // второй есть всегда.
        if let Some((pr, _)) = player_ranks(self) {
            let mut rank = srng
                .int(
                    0,
                    (i32::from(pr) + self.rules.balance.new_ship.rank_bonus).min(5),
                )
                .min(5) as u8;
            if flagship {
                rank = (rank + 1).max(self.rules.balance.new_ship.flagship_rank);
            }
            s.ai.rank = rank;
            s.ai.rank_points = birth_points(
                &self.rules.balance.birth_scale,
                &self.rules.balance.rank.thresholds,
                srng,
                rank,
            );
            // «Нулевой стартовый опыт»: ни опыта, ни тяги второй порции.
            if !self.rule(25).is_some_and(|b| b != 0) {
                let first = rd(remap(
                    f64::from(rank),
                    0.0,
                    self.rules.balance.new_ship.military_age,
                    self.rules.balance.birth.skills_cost
                        / self.rules.balance.new_ship.military_start,
                    self.rules.balance.birth.skills_cost / self.rules.balance.new_ship.military_end,
                ));
                let x = srng.int(
                    0,
                    (self.rules.balance.birth.skills_cost
                        / self.rules.balance.new_ship.military_extra) as i32,
                );
                let second = rd(remap(
                    t,
                    self.rules.balance.birth_scale.experience_tech,
                    8.0,
                    0.0,
                    f64::from(x),
                ));
                give_exp(s, i64::from(first) + i64::from(second));
            }
        }
        let owner = race as u8;
        let jitter = srng.int(
            -self.rules.balance.new_ship.jitter,
            self.rules.balance.new_ship.jitter,
        );
        if flagship {
            let level = (rd(remap(
                t,
                1.0,
                8.0,
                self.rules.balance.birth_scale.flag_start,
                8.0,
            )) + jitter)
                .clamp(self.rules.balance.birth_scale.flag_floor, 8);
            self.give_hull(
                s,
                (10, level, self.rules.balance.new_ship.flagship_hull),
                owner,
            );
            self.flagship_gear(s, owner, srng);
            crate::ai::buy::train_skills(&View::new(self), s);
            self.ai.ranger_quotas[race] -= 1;
            return self.rules.balance.birth_scale.flag_calls;
        }
        let level = (rd(remap(
            t,
            1.0,
            8.0,
            1.0,
            self.rules.balance.birth_scale.ship_end,
        )) + jitter)
            .min(self.strongest_ranger_hull_level())
            .clamp(1, self.rules.balance.birth_scale.ship_cap);
        self.give_hull(
            s,
            (1, level, self.rules.balance.new_ship.military_hull),
            owner,
        );
        let mut bits = vec![
            (TANK, 0, 1, self.rules.balance.new_ship.tank),
            (ENGINE, 0, 1, self.rules.balance.new_ship.engine),
            (OFFER_WEAPON, 1, 1, self.birth_weapon_size(1, 30)),
        ];
        let slots = self.slot_counts(s);
        if slots.weapons >= 2 {
            bits.push((OFFER_WEAPON, 3, 1, self.birth_weapon_size(3, 50)));
        }
        if slots.gear[usize::from(RADAR - TANK)] != 0 {
            let index = srng.int(2, 4) as usize - 2;
            bits.push((RADAR, 0, 1, self.rules.balance.spawn.radar[index]));
        }
        self.add_gear(s, owner, &bits);
        self.grow_hull(s);
        crate::ai::buy::train_skills(&View::new(self), s);
        self.rules.balance.birth_scale.soldier_calls
    }

    fn flagship_gear(&mut self, s: &mut Ship, owner: u8, rng: &mut ShipRng) {
        let slots = self.slot_counts(s);
        let cfg = &self.rules.balance.new_ship;
        let mut bits = vec![
            (TANK, 0, 1, cfg.flagship_tank),
            (ENGINE, 0, 1, cfg.flagship_engine),
        ];
        let size = self
            .rules
            .shop
            .item_avg_size
            .get("Weapon.3")
            .map_or(cfg.flagship_weapon, |&avg| rd(2.0 * avg));
        for _ in 0..slots.weapons.min(3) {
            bits.push((OFFER_WEAPON, 3, 1, size));
        }
        for (kind, base) in [(RADAR, cfg.flagship_radar), (SCANNER, cfg.flagship_scanner)] {
            if slots.gear[usize::from(kind - TANK)] != 0 {
                let factor = self.rules.balance.economy.hull_factor[rng.int(2, 4) as usize - 1];
                bits.push((kind, 0, 1, rd(f64::from(base) * factor)));
            }
        }
        let first = s.gear.equipment.len();
        self.add_gear(s, owner, &bits);
        let v = View::new(self);
        for it in &mut s.gear.equipment[first..] {
            buy::improve_flagship_weapon(&v, it, 3);
        }
    }

    fn birth_weapon_size(&self, kind: u8, vanilla: i32) -> i32 {
        self.rules
            .shop
            .item_avg_size
            .get(&format!("Weapon.{kind}"))
            .map_or(vanilla, |&size| rd(size))
    }

    /// Корпус растёт на нехватку места + 10.
    fn grow_hull(&self, s: &mut Ship) {
        let used: i32 = s
            .gear
            .equipment
            .iter()
            .filter(|i| i.kind != HULL)
            .map(|i| i.size)
            .sum();
        if let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL)
            && used > h.size
        {
            h.size = used + self.rules.balance.new_ship.reserve;
            h.hp = h.size;
        }
        Self::sync_hull_look(s);
    }

    /// Карьера, начальные навыки и имя до выдачи снаряжения. Через это же
    /// заведение проходит игрок новой игры, пока он обычный рейнджер.
    pub(crate) fn init_ranger(&self, s: &mut Ship, owner: i32, srng: &mut ShipRng) {
        let race = race_index(owner);
        let career = srng.int(0, 100);
        let config = &self.rules.balance.spawn;
        let row = config.career.partition_point(|&end| career > end);
        // Выпавшая карьера — предпочитаемая на всю жизнь: 0 торговец, 1 пират, 2 воин.
        s.ai.preference = row as u8;
        s.ai.career = config.status[row];
        s.ai.advance = config.advance[row];
        for (&(skill, _), k) in RANGER_SKILLS[row]
            .iter()
            .zip(self.rules.balance.spawn.skills[row])
        {
            if k >= 1.0 || srng.unit() < k {
                let add = if k > 1.0 { 2 } else { 1 };
                s.ai.skills[skill] = (s.ai.skills[skill] + add).min(6);
            }
        }
        let names = (&["Ranger"][..], Some(RACE_NAMES[race]));
        s.name = pick_name(self, names, srng, LABEL_RANGER, s.id, false);
        Self::set_kind(
            s,
            LABEL_RANGER,
            owner,
            format!("Ship.{}.Ranger", RACE_NAMES[race]),
        );
        s.ai.standing = 3;
    }

    /// Рейнджер: карьера `I[0,100]` (0…39 торговец, 40…49 пират, 50…100 воин), статусы 90/5/5,
    /// 30/40/30, 30/30/40 и «выдающийся» прогресс 90/0/0, 0/70/0, 0/0/90; навыки по карьере — точный порядок тяг
    /// ([`RANGER_SKILLS`]); имя — `ShipName.Ranger`; корпус 250 уровня 1 («построен пиратами» на пиратской планете), бак
    /// 20, двигатель `40 · F[I[1, 2]]` уровня `I[1, 2]`, захват 40 уровня `I[1, 2]`, орудие 1, радар
    /// `Round(30 · F[I[2, 4]])` (захват, орудие и радар — при слоте); четыре вызова покупки; в список рейнджеров с
    /// отношениями к нему.
    fn make_ranger(&mut self, s: &mut Ship, p: &Planet, srng: &mut ShipRng) -> usize {
        let race = race_index(p.race);
        self.init_ranger(s, p.race, srng);
        // Базовые узлы заведённого рейнджера — 200.
        s.ai.base_nodes = self.rules.balance.new_ship.nodes;
        let owner = race as u8;
        self.give_hull(s, (0, 1, self.rules.balance.new_ship.ranger_hull), owner);
        if p.owner == OWNER_PIRATES
            && let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL)
        {
            h.pirate_built = true;
        }
        // Агрессия на всю жизнь — от зерна и суток рождения, без тяги; у
        // созданных в сутки 0 — 0.
        s.ai.aggression = (s.seed.wrapping_mul(self.day) % 101) as u8;
        // Двигатель: уровень `I[1, 2]`, затем размер `40 · F[I[1, 2]]` (80 или 60).
        let engine_level = srng.int(1, self.rules.balance.new_ship.engine_level);
        let engine_size = if srng.int(1, self.rules.balance.birth_scale.engine_roll) == 1 {
            self.rules.balance.new_ship.engine
        } else {
            self.rules.balance.new_ship.small_engine
        };
        let mut bits = vec![
            (TANK, 0, 1, self.rules.balance.new_ship.tank),
            (ENGINE, 0, engine_level, engine_size),
        ];
        if self.has_slot(s, 3) {
            bits.push((
                HOOK,
                0,
                srng.int(1, self.rules.balance.new_ship.hook_level),
                self.rules.balance.new_ship.hook,
            ));
        }
        bits.push((OFFER_WEAPON, 1, 1, self.birth_weapon_size(1, 30)));
        if self.has_slot(s, 0) {
            bits.push((
                RADAR,
                0,
                1,
                self.rules.balance.spawn.radar[(srng.int(2, 4) - 2) as usize],
            ));
        }
        self.add_gear(s, owner, &bits);
        self.join_rangers(s);
        if let Some(home) = self.planets.get_mut(&p.id) {
            home.ai.home_rangers = home.ai.home_rangers.saturating_add(1);
        }
        self.rules.balance.birth_scale.ranger_calls
    }

    /// Новый рейнджер `s` (ещё не в списке кораблей) — в конец списка рейнджеров с отношениями к нему:
    /// планетам `ОВ[раса планеты][раса пилота]`, кораблям видов 1…3 и станциям `ОВ[раса пилота корабля][раса пилота]`,
    /// свой список `ОВ[раса пилота][раса пилота рейнджера j]`, себе 100. ГПСЧ не трогается.
    fn join_rangers(&mut self, s: &mut Ship) {
        let race = s.race;
        for p in self.planets.values_mut() {
            p.ai.relations
                .push(self.rules.balance.relations.between(p.race, race));
        }
        for x in self.ships.values_mut() {
            if crate::party::keeps_relations(x) {
                x.ai.relations
                    .push(self.rules.balance.relations.between(x.race, race));
            }
        }
        self.ai.ranger_ids.push(s.id);
        s.ai.relations = self
            .ai
            .ranger_ids
            .iter()
            .map(|j| match self.ships.get(j) {
                _ if *j == s.id => 100,
                Some(r) => self.rules.balance.relations.between(race, r.race),
                None => 0,
            })
            .collect();
    }

    /// Вызовы покупки новорождённого по наборам планеты: генератор планеты — `rng`, галактики — мира. Итог — действия
    /// раскладок; события по ним шлёт зовущий ([`World::wear_events`]).
    pub(crate) fn newborn_purchases(
        &mut self,
        s: &mut Ship,
        p: &Planet,
        rng: &mut ShipRng,
        calls: usize,
    ) -> buy::WearLog {
        let mut rngs = (rng.0, self.ai.rng);
        let mut next = self.ai.next_item_id;
        let log = {
            let mut v = View::new(self);
            v.tech = crate::shopdata::tech_level(self);
            buy::newborn(&v, s, p, &mut rngs, &mut next, calls)
        };
        rng.0 = rngs.0;
        self.ai.rng = rngs.1;
        self.ai.next_item_id = next;
        Self::sync_hull_look(s);
        log
    }

    /// Те же вызовы по наборам станции `station`: генераторы —
    /// станции, её звезды и галактики. Нет станции — ничего.
    pub(crate) fn station_purchases(
        &mut self,
        s: &mut Ship,
        station: ShipId,
        calls: usize,
    ) -> buy::WearLog {
        let Some(st) = self.ships.get(&station).filter(|x| x.is_station()).cloned() else {
            return buy::WearLog::new();
        };
        let star_rng = self.stars.get(&st.star).map_or(0, |z| z.rng);
        let mut d = crate::ai::shop::Draws::from([st.ai.rng, star_rng, self.ai.rng]);
        let mut next = self.ai.next_item_id;
        let log = {
            let mut v = View::new(self);
            v.tech = crate::shopdata::tech_level(self);
            buy::newborn_from(
                &v,
                s,
                crate::ai::shop::Seller::Station(&st),
                &mut d,
                &mut next,
                calls,
            )
        };
        if let Some(x) = self.ships.get_mut(&station) {
            x.ai.rng = d[0];
        }
        if let Some(z) = self.stars.get_mut(&st.star) {
            z.rng = d[1];
        }
        // Генераторы опорных планет корпусов вида 13.
        for &(pid, r) in &d.planets {
            if let Some(p) = self.planets.get_mut(&pid) {
                p.ai.rng = r;
            }
        }
        self.ai.rng = d[2];
        self.ai.next_item_id = next;
        Self::sync_hull_look(s);
        log
    }

    /// Счётчики галактики: пиратов из рас, пиратов клана, транспортов.
    fn count_birth(&mut self, s: &Ship, b: Birth) {
        match b {
            Birth::Pirate { clan: false, .. } => self.ai.pirate_counts[0] += 1,
            Birth::Pirate { clan: true, .. } => self.ai.pirate_counts[1] += 1,
            Birth::Trader | Birth::TraderOf(_) if s.look.label == LABEL_TRANSPORT => {
                self.ai.pirate_counts[2] += 1
            }
            _ => {}
        }
    }

    /// Новорождённого — в мир: скорость по формуле, конец списка звезды; звезда
    /// обнуляет счётчик «дней без порождения». `alarm` — проверять тревогу: у порождённого для группы скрипта — нет.
    fn place_newborn(&mut self, mut s: Ship, p: &Planet, warrior: bool, alarm: bool) {
        s.speed = self.formula_speed(&s);
        self.newborn_relations(&mut s);
        // Последняя покупка рождения кончается полным пересчётом: скрипт, который потом
        // переделает корпус, оставит эти числа до следующего пересчёта.
        s.ai.measures = Some(self.measure_ship(&s));
        if let Some(st) = self.stars.get_mut(&s.star) {
            st.days_without_birth = 0;
        }
        if s.look.label == LABEL_DOMINATOR {
            self.count_newborn_dominator(s.star);
        }
        let Some(pid) = s.planet else {
            return;
        };
        if warrior {
            let id = s.id;
            // Новый военный — в конец списка «своих военных» родной планеты.
            let home = if s.ai.home != 0 { s.ai.home } else { pid };
            let order = self.military_order.entry(home).or_default();
            if !order.contains(&id) {
                order.push(id);
            }
            let list = self.garrison.entry(pid).or_default();
            s.list_pos = list.len() as u32;
            list.push(s);
            if alarm && crate::ai::galaxy::alarm(self, p.star, p) {
                crate::ai::galaxy::release_from_garrison(self, pid, id);
            }
        } else {
            s.list_pos = self.next_list_pos;
            self.next_list_pos += 1;
            let ranger = s.look.label == crate::ai::view::LABEL_RANGER;
            if s.look.label == LABEL_DOMINATOR {
                self.count_born_dominator(s.star);
            }
            self.ships.insert(s.id, s);
            if ranger {
                self.recount_rating();
            }
        }
    }
}

impl World {
    /// Величины проверки порождения доминатора на планете `p` или `None`, если условий боссов нет (тогда нет
    /// и тяг). «Блазер уничтожается» — гибель в очереди. «Планета посадки
    /// Блазера» — `[6]` поля 54; Террон дошёл до звезды (`[3]` поля 54, вторая фаза; пока идёт — рождают) или
    /// размножение испорчено (`TerronGrowLock`, `[1]`) — планеты его серии не рождают. Правило партии «уровень доминаторов» — поле 56 сейва ([`World::dom_level`]).
    pub fn dominator_check(&self, p: &Planet) -> Option<DominatorCheck> {
        let st = self.stars.get(&p.star)?;
        let series = st.ai.control[2].min(2);
        let boss = |i: usize| {
            let id = self.ai.bosses[i];
            self.ships.get(&id).filter(|_| id != 0)
        };
        let ok = match series {
            0 => boss(0).is_some_and(|s| !crate::dom_program::doomed(s)) && self.boss_turn(6) == 0,
            2 => boss(2).is_some() && self.boss_turn(1) == 0 && self.terron_phase() != 2,
            _ => true,
        };
        if !ok {
            return None;
        }
        let (all, _, dom) = self.star_sides();
        let dom_series = self
            .stars
            .values()
            .filter(|s| {
                !s.ai.faction && s.ai.control[0] == SIDE_DOMINATORS && s.ai.control[2] == series
            })
            .count();
        let pct = |n: usize| f64::from(rd(n as f64 * 100.0 / all.max(1) as f64));
        let alive = (0..3).filter(|&i| boss(i).is_some()).count();
        let share = (alive * dom_series) as f64 / dom.max(1) as f64;
        // Появление доминаторов: выключены — `Э`, сумма восьми уровней.
        let levels: i32 = self.dom_spawn();
        let spread = (p.seed as u32)
            .wrapping_add(self.day / self.rules.balance.birth_scale.spread_cycle)
            % self.rules.balance.birth_scale.spread;
        let count = self
            .ships
            .in_star(p.star)
            .filter(|s| s.planet.is_none() && !s.hyper && s.docked.is_none())
            .filter(|s| s.owner == OWNER_DOMINATORS && s.ai.standing != 9)
            .filter(|s| !self.ai.bosses.contains(&s.id))
            .filter(|s| matches!(s.look.dominator, Some((1..=5, x)) if x == series))
            .count();
        Some(dominator_values(
            &self.rules.balance.birth_scale,
            &self.rules.balance.spawn,
            series,
            pct(dom),
            pct(dom_series),
            share,
            self.day,
            levels,
            spread as i32,
            count,
            st.ai.battle,
            self.dom_level(),
        ))
    }

    /// Проверка порождения доминатора планеты `p`: при `дней без порождения > задержка` — тяга `I[1, 100]`
    /// генератора планеты; порождение при `I ≤ шанс` и `число < предел`, вид — тяга `I[0, Σ]`.
    pub(crate) fn dominator_birth(&mut self, p: &Planet, rng: &mut ShipRng) {
        let Some(c) = self.dominator_check(p) else {
            return;
        };
        let days = self.stars.get(&p.star).map_or(0, |s| s.days_without_birth);
        if days <= c.delay {
            return;
        }
        let roll = rng.int(1, 100);
        if roll > c.chance || c.count as i32 >= c.limit {
            return;
        }
        let (_, _, dom) = self.star_sides();
        let level = rd(remap(
            dom as f64,
            0.0,
            self.rules.balance.birth_scale.strength_scale,
            self.rules.balance.birth_scale.top_level,
            1.0,
        ));
        let no_bertor = self.bertor_in_constellation(p.star, c.series);
        let kind = self.rules.balance.spawn.draw_kind(level, no_bertor, rng);
        let series = c.series;
        self.birth(p, rng, Birth::Dominator { kind, series });
    }

    pub(crate) fn buy_dominator(
        &mut self,
        pid: PlanetId,
        kind: Option<u8>,
        series: Option<u8>,
    ) -> Option<(ShipId, u8, u8)> {
        let p = self.planets.get(&pid)?.clone();
        let series = series.unwrap_or(self.stars.get(&p.star)?.ai.control[2]);
        let mut rng = ShipRng(p.ai.rng);
        let kind = kind.unwrap_or_else(|| {
            let (_, _, dom) = self.star_sides();
            let level = rd(remap(
                dom as f64,
                0.0,
                100.0,
                self.rules.balance.scenarios.dom_level,
                1.0,
            ));
            let no_bertor = self.bertor_in_constellation(p.star, series);
            (self.rules.balance.spawn).draw_kind(level, no_bertor, &mut rng)
        });
        let id = self.birth(&p, &mut rng, Birth::Dominator { kind, series });
        if let Some(x) = self.planets.get_mut(&pid) {
            x.ai.rng = rng.0;
        }
        Some((id, kind, series))
    }

    /// Есть ли Бертор (вид 6) серии `series` где-либо в созвездии звезды `star`.
    pub(crate) fn bertor_in_constellation(&self, star: StarId, series: u8) -> bool {
        let Some(c) = self.stars.get(&star).map(|s| s.ai.constellation) else {
            return false;
        };
        self.ships.values().any(|s| {
            s.look.dominator == Some((6, series))
                && self
                    .stars
                    .get(&s.star)
                    .is_some_and(|x| x.ai.constellation == c)
        })
    }

    pub fn dominator_from_seed(
        &mut self,
        planet: PlanetId,
        seed: u32,
        kind: u8,
        series: u8,
    ) -> Option<Ship> {
        let p = self.planets.get(&planet)?.clone();
        let mut s = self.newborn(&p, 0, seed);
        let mut srng = ShipRng(seed);
        self.make_dominator(&mut s, &mut srng, kind, series);
        s.ai.rng = srng.0;
        Some(s)
    }

    /// Доминатор вида `kind` серии `series`: метка 0, владелец 5, раса 0, родной планеты нет; деньги — доля
    /// наибольшего капитала (в бюджете); тяга U запаса узлов и имя `ShipName.Kling` с « -{номер mod 100 + 1}-» — из
    /// генератора корабля, дальше навыки и снаряжение. Запас узлов — в `ai.nodes`. Картинка — по серии и виду.
    fn make_dominator(&mut self, s: &mut Ship, srng: &mut ShipRng, kind: u8, series: u8) {
        let k = usize::from(kind.clamp(1, 7) - 1);
        let nodes = rd((srng.unit() + self.rules.balance.birth_scale.nodes)
            * self.rules.balance.birth.dominator_nodes[k]);
        s.name = pick_name(
            self,
            (&["Dominator"], None),
            srng,
            LABEL_DOMINATOR,
            s.id,
            true,
        );
        let (name, letter, _, _) = SERIES[usize::from(series.min(2))];
        Self::set_kind(
            s,
            LABEL_DOMINATOR,
            OWNER_DOMINATORS,
            format!("Ship.{name}.{letter}{kind}"),
        );
        s.race = 0;
        s.ai.home = 0;
        s.ai.relations.clear();
        s.look.dominator = Some((kind, series));
        s.ai.nodes = nodes.clamp(0, i32::from(u16::MAX)) as u16;
        self.dominator_kit(s, srng, kind, series);
        Self::sync_hull_look(s);
    }

    /// Доминатор не с планеты: номер — следующий, зерно `seed` (уже вытянуто из генератора галактики), деньги,
    /// узлы, имя и снаряжение — как у доминатора планеты. «Планета рождения» — служебная (владелец 5, все
    /// изобретения уровня 8) в звезде `star`; в мир корабль не ставится — это делает [`World::add_to_star`]. Серия — после
    /// замены ([`World::newborn_series`]), запасённый счёт доминаторов звезды +1. Корабль не на планете; счётчик звезды «дней без порождения» не трогается.
    pub(crate) fn spawn_dominator(
        &mut self,
        star: StarId,
        seed: u32,
        kind: u8,
        series: u8,
    ) -> Ship {
        let p = service_planet(star);
        let series = self.newborn_series(star, series);
        self.count_newborn_dominator(star);
        let id = self.take_ship_id();
        let mut srng = ShipRng(seed);
        let mut s = self.newborn(&p, id, seed);
        s.ai.money = self.budget(&mut ShipRng(seed), Birth::Dominator { kind, series });
        self.make_dominator(&mut s, &mut srng, kind, series);
        s.ai.rng = srng.0;
        s.planet = None;
        s.speed = self.formula_speed(&s);
        // Сглаженные скорости новорождённого доминатора — 0 (как у доминаторов с планеты, см. выше).
        (s.ai.smooth_speed, s.ai.enemy_speed) = (0, 0);
        self.count_born_dominator(star);
        s
    }

    /// Поставить новый корабль в конец списка его звезды.
    pub(crate) fn add_to_star(&mut self, mut s: Ship) {
        s.list_pos = self.next_list_pos;
        self.next_list_pos += 1;
        s.ai.measures = Some(self.measure_ship(&s));
        self.ships.insert(s.id, s);
    }

    /// Уровень корпуса сильнейшего рейнджера: наибольшая сила среди рейнджеров списка, не исключённых
    /// из рейтинга, первый при равенстве; нет такого — 4. У старого слепка уровень появится при пересчёте силы.
    pub(crate) fn strongest_ranger_hull_level(&self) -> i32 {
        if let Some(level) = self.ai.strongest_hull_level {
            return level;
        }
        let v = View::new(self);
        let mut best: Option<(f64, &Ship)> = None;
        for s in self
            .ai
            .ranger_ids
            .iter()
            .filter_map(|id| self.ships.get(id))
            .filter(|s| !s.ai.unrated)
        {
            let x = crate::ai::power::strength(&v, s);
            if best.is_none_or(|(b, _)| x > b) {
                best = Some((x, s));
            }
        }
        best.and_then(|(_, s)| s.gear.equipment.iter().find(|i| i.kind == HULL))
            .map_or(self.rules.balance.birth_scale.default_hull, |h| {
                i32::from(h.tech)
            })
    }

    /// Взлёт на доминаторской планете: если в обычном пространстве звезды есть враждебный корабль, все
    /// корабли на планете получают приказ «взлёт». Враждебен любой не-доминатор: отношение доминаторской планеты к нему
    /// меньше 10 — станции и игрок тоже. В звезде особой фракции дружественны корабли её скрипта.
    pub(crate) fn dominator_takeoff(&mut self, p: &Planet) {
        let faction = self.stars.get(&p.star).filter(|star| star.ai.faction);
        let hostile = self.ships.in_star(p.star).any(|s| {
            s.planet.is_none()
                && !s.hyper
                && s.docked.is_none()
                && match faction {
                    Some(star) => {
                        self.script_state_text(s.id) != Some(star.ai.faction_name.as_str())
                    }
                    None => s.ship_type != i32::from(LABEL_DOMINATOR),
                }
        });
        if !hostile {
            return;
        }
        for s in self
            .ships
            .values_mut()
            .filter(|s| s.planet == Some(p.id) && !s.hyper && !s.human && s.player.is_none())
        {
            s.order = Order {
                kind: OrderKind::TakeOff,
                ..Order::default()
            };
            // Получивший приказ «взлёт» стоит уже на месте планеты.
            (s.x, s.y) = p.pos_at(0.0);
        }
    }
}
