use super::rng::ShipRng;
use super::shop::{
    Draws, GEAR_BLOCKS, GEAR_TOKENS, OFFER_HULL, OFFER_WEAPON, Offer, OfferSet, SeriesCall,
    StationDraws, can_special, draw_special, module_attempts, size, weapon_special,
};
use super::view::*;
use crate::custom_weapons::{Access, COALITION, FREE, NODES, PIRATE, RACES};
use crate::model::*;
use crate::shopdata::{
    ModuleItem, SpecialFor, SpecialPlace, gear_slot, own_slot_bonuses, pick_series_with,
};

/// Квоты набора по виду станции 6…13: корпус, бак, двигатель, радар, сканер, дроид, захват, генератор защиты, орудие.
pub const STATION_QUOTA: [[u8; 9]; 8] = [
    [4, 2, 2, 2, 2, 2, 2, 2, 4],
    [3, 2, 2, 2, 3, 2, 2, 2, 4],
    [4, 2, 2, 2, 2, 2, 2, 2, 6],
    [3, 2, 2, 2, 2, 2, 2, 2, 2],
    [5, 2, 2, 2, 2, 2, 2, 2, 2],
    [2, 1, 2, 1, 2, 1, 2, 2, 1],
    [3, 2, 2, 2, 3, 2, 2, 2, 4],
    [4, 2, 2, 2, 2, 2, 2, 2, 4],
];

/// Надбавка к верху уровня оборудования 43…49 по виду станции 6…13.
pub(crate) const GEAR_BONUS: [[i32; 7]; 8] = [
    [1, 0, 1, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 1, 0],
    [0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 1, 0, 1, 0],
    [0, 0, 0, 0, 0, 1, 0],
    [0, 0, 0, 0, 0, 1, 0],
    [0, 0, 0, 0, 0, 1, 0],
    [0, 0, 0, 0, 0, 0, 0],
];

/// Надбавка к верху уровня орудия по виду станции 6…13.
pub(crate) const WEAPON_BONUS: [i32; 8] = [1, 1, 2, 1, 1, 1, 2, 1];

/// Типы корпусов станции 6…12.
const HULL_TYPES: [&[u8]; 7] = [
    &[0],
    &[2, 3],
    &[0, 1],
    // Научная база — все шесть типов.
    &[0, 1, 2, 3, 4, 5],
    &[3, 4],
    &[3, 4, 5],
    &[2],
];

/// «Редкие» типы корпусов по виду станции 6…12: у них граница вероятности серии
/// 1…100, у остальных 1…30.
const RARE_HULL_TYPES: [&[u8]; 7] = [&[0], &[2], &[1], &[0, 3, 4, 5], &[3, 4], &[3, 4, 5], &[2]];

fn series_top_with(rates: &crate::balance::Stock, kind: usize, x: u8) -> i32 {
    if RARE_HULL_TYPES.get(kind).is_some_and(|t| t.contains(&x)) {
        rates.rare_series
    } else {
        rates.ordinary_series
    }
}

/// Орудия станции сверх «свободных» по положению `standing` и стороне звезды `side`, и пиратское ли положение. Коалиционное положение — 2…6, пиратское — 4…8; в 4…6 они пересекаются, и решает
/// сторона звезды: у медцентра (5) и пиратской базы (6) пиратские орудия есть только в звезде пиратов.
fn station_guns(side: u8, standing: u8) -> (Access, bool) {
    let coalition = (2..=6).contains(&standing);
    let pirate = (4..=8).contains(&standing);
    let mut access = 0;
    if pirate && (side == SIDE_PIRATES || !coalition) {
        access |= PIRATE;
    }
    if coalition && (side == SIDE_COALITION || !pirate) {
        access |= COALITION | RACES;
    }
    (access, pirate)
}

/// Выдумывание набора: генераторы, корабль, станция, накопленные предложения.
struct Ctx<'a, 'w> {
    v: &'a View<'w>,
    hull: &'a GearItem,
    /// Собственные бонусы покупателя «слот вида» 0 радар … 4 защита.
    own_slots: [i32; 5],
    /// Вид станции минус 6.
    kind: usize,
    /// Скриптовое имя вида станции для таблицы модулей.
    type_key: &'a str,
    /// Обитаемые планеты звезды по списку звезды.
    planets: Vec<&'w Planet>,
    rng: ShipRng,
    star: ShipRng,
    galaxy: ShipRng,
    next_id: u32,
    /// Звезда под пиратами и положение станции пиратское: поправка владельца предмета.
    pirate_owner: bool,
    /// Корпуса станции «построены пиратами»: звезда под пиратами и без своей фракции. Допускает и модули
    /// `PirateClan`, независимо от расы.
    pirate_built: bool,
    /// Опора общего выбора микромодуля — «хозяин станции по положению»; `None` — без проверки.
    base: Option<std::ops::RangeInclusive<u8>>,
    /// Коалиция разбита: пиратская проба всегда даёт владельца 7 (тяга остаётся).
    beaten: bool,
    /// Доступность орудий.
    access: Access,
    special_ship: bool,
    /// Порог пробы особого модуля, %.
    akrin: i32,
    flagship: bool,
    offers: Vec<Offer>,
    series: Vec<SeriesCall>,
    tact: bool,
    /// Особый модуль, выбранный пробой такта: место в [`crate::shopdata::ShopTables::modules`].
    tact_mod: Option<usize>,
    /// Генераторы опорных планет, сдвинутые корпусами вида 13: с прежних наборов вызова и этого.
    ref_rngs: Vec<(PlanetId, u32)>,
    #[cfg(feature = "rngtrace")]
    trace_pair: Option<(ShipId, ShipId)>,
}

impl<'a, 'w> Ctx<'a, 'w> {
    /// Опорная планета предложения: `I[1, n]` генератора звезды.
    fn reference(&mut self) -> Option<&'w Planet> {
        let k = self.star.int(1, self.planets.len() as i32);
        usize::try_from(k - 1)
            .ok()
            .and_then(|i| self.planets.get(i).copied())
    }

    /// Уровень `I[max(1, M div 2 − 1), min(8, M + надбавка)]`, `M` — изобретение опорной планеты.
    fn level(&mut self, m: i32, bonus: i32) -> i32 {
        self.rng.int(
            (m / self.v.w.rules.balance.stock.level_div - 1).max(1),
            (m + bonus).min(8),
        )
    }

    /// Владелец предмета: `seeded(0…4, состояние)` без сдвига; у пиратской станции в звезде пиратов —
    /// `I[1,100] < 70` или разбитая коалиция → 7 (тяга есть и при разбитой).
    fn owner(&mut self) -> u8 {
        let mut o = (self.rng.0 % 5) as u8;
        if self.pirate_owner
            && (self.rng.int(1, 100) < self.v.w.rules.balance.stock.pirate_owner || self.beaten)
        {
            o = OWNER_PIRATES as u8;
        }
        o
    }

    /// Проба особого модуля в такте: `I[1, 100] > 30` — нет; иначе кандидаты — особые
    /// шаблоны `MicroModuls` с видом станции в `Ruins`, предметом в `Equipments` (`tokens`), владельцем в `Owner` и
    /// `Priority ≤ Round(изобр[7] · 100 / 8)`; нет — без тяг; есть — до 11 тяг `I[0, n − 1]`, первый с приоритетом ≥
    /// `max(0, наибольший − 40)`.
    fn tact_special(&mut self, tokens: &[&str], owner: u8, inv7: i32) -> Option<usize> {
        let roll = self.rng.int(1, 100);
        self.pick_special(roll, tokens, owner, inv7)
    }

    fn pick_special(&mut self, roll: i32, tokens: &[&str], owner: u8, inv7: i32) -> Option<usize> {
        if roll > self.akrin {
            return None;
        }
        let place = self.place()?;
        let v = self.v;
        let tables = &v.w.rules.shop;
        let cands = tables.specials(&SpecialFor {
            place,
            tokens,
            maker: owner,
            pirate_built: self.pirate_built && tokens == ["Hull"],
            inv7,
        });
        let cfg = &v.w.rules.balance.stock;
        draw_special(
            &mut self.rng,
            tables,
            &cands,
            cfg.special_width,
            cfg.special_tries,
        )
    }

    /// Станция в списке `Ruins` модуля: имя вида 6…12, у станции мода — её имя.
    fn place(&self) -> Option<SpecialPlace<'a>> {
        const TAGS: [&str; 7] = ["RC", "PB", "WB", "SB", "BK", "MC", "CB"];
        Some(SpecialPlace::Station(if self.type_key.is_empty() {
            TAGS.get(self.kind)?
        } else {
            self.type_key
        }))
    }

    fn take_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = id.wrapping_add(1);
        id
    }

    /// После непустого предложения: состояние по виду станции, проба улучшения, у вида 12 — обычный микромодуль.
    fn finish(&mut self, mut o: Offer, tokens: &[&str]) {
        o.condition = match self.kind + 6 {
            10 => self.rng.int(self.v.w.rules.balance.stock.bank_min, 100),
            11 => self.rng.int(1, 100),
            7 | 12 => self.rng.int(0, self.v.w.rules.balance.stock.worn_max),
            8 => self.rng.int(self.v.w.rules.balance.stock.war_min, 100),
            _ => 100,
        };
        // Особый модуль предложения (в такте он отдельно).
        let special = (self.tact_mod.map(|m| m as i32))
            .or(o.special.and_then(|(_, m)| m))
            .map(ModRef::at_place)
            .or(o.hull_special);
        // Орудие флагмана — «подвид 3», тяги улучшения нет, как у планеты.
        o.upgrade = if self.flagship && o.kind == super::shop::OFFER_WEAPON {
            super::shop::UPGRADE_FLAGSHIP
        } else {
            super::shop::improve_roll(&self.v.w.rules.shop, &mut self.rng, special)
        };
        if self.kind + 6 == 12 {
            let v = self.v;
            let tables = &v.w.rules.shop;
            let rates = &v.w.rules.balance.stock;
            let base = &self.base;
            // Особый модуль может запретить обычный.
            o.mm = module_attempts(
                rates,
                &mut self.rng,
                tables,
                v.tech,
                (
                    tokens,
                    ModuleItem {
                        pirate_built: self.pirate_built && tokens == ["Hull"],
                        ..v.w.module_offer(o.owner, special)
                    },
                ),
                |m| base.clone().is_none_or(|mut r| r.any(|o| m.base_fits(o))),
                |b, k| {
                    (
                        b + k / rates.bank_divisor,
                        (b + rates.bank_span + rates.bank_growth * k).min(100),
                    )
                },
            );
        }
        o.id = self.take_id();
        self.offers.push(o);
    }

    fn blank(&self, kind: u8) -> Offer {
        Offer {
            kind,
            weapon: 0,
            level: 1,
            size: 1,
            owner: 0,
            hull_type: 0,
            hull_special: None,
            series: -1,
            special: None,
            upgrade: -1,
            mm: None,
            id: 0,
            station: (self.kind + 6) as u8,
            condition: 100,
            pirate_built: kind == OFFER_HULL && self.pirate_built,
        }
    }
}

impl Ctx<'_, '_> {
    #[cfg(feature = "rngtrace")]
    fn trace_offer(&self, kind: u8, planet: PlanetId, seed: u32, id: u32) {
        let Some((station, buyer)) = self.trace_pair else {
            return;
        };
        let day = self.v.w.day;
        let after = self.rng.0;
        let offer = self.offers.last().filter(|o| o.id == id);
        eprintln!(
            "STOFFER {day} {station} {buyer} {kind} {planet} {seed:08X} {after:08X} {offer:?}"
        );
    }

    /// Предложения корпуса (виды 6…12): тип `I[1, k]` по списку станции (флагману — 10), совпадение типа, уровень (надбавка 1 у
    /// военной базы), размер, владелец `seeded` без сдвига (должен совпасть с владельцем корпуса), серия.
    fn hulls(&mut self) {
        for _ in 0..self.v.w.rules.balance.station_shop.station_quota[self.kind][0] {
            let Some(p) = self.reference() else {
                continue;
            };
            #[cfg(feature = "rngtrace")]
            let (seed, id) = (self.rng.0, self.next_id);
            self.hull_one(p);
            #[cfg(feature = "rngtrace")]
            self.trace_offer(42, p.id, seed, id);
        }
    }

    /// Одно предложение корпуса с опорной планетой `p`; вид 13 — как планета ([`Self::hull_like_planet`]). В такте — две пробы особого модуля; сам модуль (размер, цена, тип 9) применяет
    /// `station_tact::tact_item`; модуль корпуса игрока не копируется.
    fn hull_one(&mut self, p: &Planet) {
        if self.kind + 6 == 13 && !self.tact {
            self.hull_like_planet(p);
            return;
        }
        let Some(types) = HULL_TYPES.get(self.kind).copied() else {
            return;
        };
        let x = types[(self.rng.int(1, types.len() as i32) - 1) as usize];
        if self.tact {
            self.hull_tact(p, x);
            return;
        }
        let x = if self.flagship { 10 } else { x };
        if self.hull.hull_kind != 9 && self.hull.hull_kind != x {
            return;
        }
        // Порядок тяг: владелец `S(0, 4)` от состояния сразу после тяги типа; не тот —
        // конец, ровно одна тяга станции. Уровень и размер — только у прошедшего владельца, после проб модуля и серии.
        let owner = (self.rng.0 % 5) as u8;
        if owner != self.hull.owner {
            return;
        }
        // Пробы особого модуля (п. 6) — покупателю с особым модулем корпуса, без оглядки на вид корабля, долю особых
        // модулей и ТУ: первая; не выпал — вторая и серия.
        // Модуль с первой пробы — серии нет (тяг генератора галактики нет).
        let inv7 = i32::from(p.econ.inventions[7]);
        let mut found = None;
        let mut first = false;
        if self.hull.special.is_some() {
            let roll = self.rng.int(1, 100);
            found = self.pick_special(roll, &["Hull"], owner, inv7);
            first = found.is_some();
            if !first {
                let roll = self.rng.int(1, 100);
                found = self.pick_special(roll, &["Hull"], owner, inv7);
            }
        }
        let v = self.v;
        let tables = &v.w.rules.shop;
        let mut ser = -1;
        if !first {
            let before = self.galaxy.0;
            let top = series_top_with(&v.w.rules.balance.stock, self.kind, x);
            ser = pick_series_with(
                (tables, &v.w.rules.balance.economy.market),
                &mut self.galaxy,
                owner,
                x,
                self.v.tech,
                1,
                top,
            );
            self.series.push(SeriesCall {
                rng: before,
                owner,
                hull_type: x,
                series: ser,
            });
        }
        let bonus = i32::from(self.kind + 6 == 8);
        let lv = self.level(i32::from(p.econ.inventions[0]), bonus);
        let mode = self.v.w.rule(35).unwrap_or(0);
        let w = super::shop::hull_basis(&self.v.w.rules.shop, mode, self.hull);
        let w = if self.flagship { w / 2 } else { w };
        let seller = (self.kind + 6 != 13).then_some(self.kind + 6 == 10);
        let (lo, hi) =
            super::shop::hull_bounds_with(&self.v.w.rules.balance, mode, w, x, self.v.tech, seller);
        let k = if self.flagship {
            self.v.w.rules.balance.stock.flagship_mass
        } else {
            1
        };
        let sz = self.rng.int(k * lo, k * hi);
        let mut o = self.blank(OFFER_HULL);
        (o.level, o.size, o.owner, o.hull_type, o.series) = (lv, sz, owner, x, ser);
        // Выпавший модуль — новому корпусу; не выпал — модуль корпуса покупателя без тяг (п. 9).
        o.hull_special = found
            .and_then(|m| {
                tables.modules.get(m).map(|t| ModRef {
                    index: m as i32 + 1,
                    hash: t.hash,
                })
            })
            .or(self.hull.special);
        self.finish(o, &["Hull"]);
    }

    /// Корпус станции вида 13: предложение корпуса самой опорной планеты `p` её генератором (тип,
    /// владелец, пробы модуля, уровень и размер по планете, серия — генератор галактики), без пробы улучшения планеты.
    /// Модуль покупателю п. 2 — только игроку или при особом модуле корпуса: у ИИ модуль уже дан п. 1. Дальше — общее
    /// «после предложения» (`finish`: состояние 100, улучшение генератором станции).
    fn hull_like_planet(&mut self, p: &Planet) {
        let v = self.v;
        let at = self.ref_rngs.iter().position(|(id, _)| *id == p.id);
        let mut prng = ShipRng(at.map_or_else(|| v.planet_rng(p), |i| self.ref_rngs[i].1));
        let made = super::shop::planet_hull_one(
            v,
            self.hull,
            p,
            &mut prng,
            &mut self.galaxy,
            false,
            self.flagship,
        );
        match at {
            Some(i) => self.ref_rngs[i].1 = prng.0,
            None => self.ref_rngs.push((p.id, prng.0)),
        }
        let Some((mut o, call)) = made else {
            return;
        };
        self.series.push(call);
        o.station = (self.kind + 6) as u8;
        self.finish(o, &["Hull"]);
    }

    /// Предложения оборудования 43…49: владелец, уровень от изобретения опорной планеты с надбавкой станции, размер как
    /// у планеты, проба особого модуля. Вид 45…49 без слота — пусто (тяга звезды есть).
    fn gear(&mut self) {
        for i in 0..GEAR_BLOCKS.len() {
            for _ in 0..self.v.w.rules.balance.station_shop.station_quota[self.kind][1 + i] {
                let Some(p) = self.reference() else {
                    continue;
                };
                #[cfg(feature = "rngtrace")]
                let (seed, id) = (self.rng.0, self.next_id);
                self.gear_one(i, p);
                #[cfg(feature = "rngtrace")]
                self.trace_offer(43 + i as u8, p.id, seed, id);
            }
        }
    }

    fn hull_tact(&mut self, p: &Planet, x: u8) {
        let owner = (self.rng.0 % 5) as u8;
        let inv7 = i32::from(p.econ.inventions[7]);
        let mut m = self.tact_special(&["Hull"], owner, inv7);
        let mut ser = -1;
        if m.is_none() {
            m = self.tact_special(&["Hull"], owner, inv7);
            let v = self.v;
            let tables = &v.w.rules.shop;
            let before = self.galaxy.0;
            let top = series_top_with(&v.w.rules.balance.stock, self.kind, x);
            ser = pick_series_with(
                (tables, &v.w.rules.balance.economy.market),
                &mut self.galaxy,
                owner,
                x,
                self.v.tech,
                1,
                top,
            );
            self.series.push(SeriesCall {
                rng: before,
                owner,
                hull_type: x,
                series: ser,
            });
        }
        let bonus = i32::from(self.kind + 6 == 8);
        let lv = self.level(i32::from(p.econ.inventions[0]), bonus);
        let mode = self.v.w.rule(35).unwrap_or(0);
        let w = super::shop::hull_basis(&self.v.w.rules.shop, mode, self.hull);
        let (lo, hi) = super::shop::hull_bounds_with(
            &self.v.w.rules.balance,
            mode,
            w,
            x,
            self.v.tech,
            Some(self.kind + 6 == 10),
        );
        let sz = self.rng.int(lo, hi.max(lo));
        self.tact_mod = m;
        let mut o = self.blank(OFFER_HULL);
        (o.level, o.size, o.owner, o.hull_type, o.series) = (lv, sz, owner, x, ser);
        self.finish(o, &["Hull"]);
    }

    /// Одно предложение оборудования вида `43 + i` с опорной планетой `p` (в такте — и без слота, проба модуля всегда).
    fn gear_one(&mut self, i: usize, p: &Planet) {
        let v = self.v;
        let tables = &v.w.rules.shop;
        let kind = 43 + i as u8;
        // Слот — полным счётом корабля.
        let slot = kind < RADAR || {
            let k = usize::from(kind - RADAR);
            gear_slot(v.w, self.hull, self.own_slots[k], k) != Some(false)
        };
        if !slot && !self.tact {
            return;
        }
        let base = tables
            .item_avg_size
            .get(GEAR_BLOCKS[i])
            .copied()
            .unwrap_or(40.0);
        let owner = self.owner();
        let lv = self.level(
            i32::from(p.econ.inventions[1 + i]),
            self.v.w.rules.balance.station_shop.gear_bonus[self.kind][i],
        );
        let sz = size(
            &self.v.w.rules.balance.stock,
            &mut self.rng,
            base,
            self.flagship,
        );
        let special = if self.tact {
            self.tact_mod =
                self.tact_special(&[GEAR_TOKENS[i]], owner, i32::from(p.econ.inventions[7]));
            None
        } else {
            self.special_ship.then(|| {
                let roll = self.rng.int(1, 100);
                let index = self.pick_special(
                    roll,
                    &[GEAR_TOKENS[i]],
                    owner,
                    i32::from(p.econ.inventions[7]),
                );
                (roll, index.map(|i| i as i32))
            })
        };
        let mut o = self.blank(kind);
        (o.level, o.size, o.owner, o.special) = (lv, sz, owner, special);
        self.finish(o, &[GEAR_TOKENS[i]]);
    }

    /// Предложения орудия: выбор по таблице орудий с изобретением опорной планеты (состояние генератора станции,
    /// затем сдвиг), владелец, уровень, размер, проба особого модуля (не у флагмана).
    fn weapons(&mut self) {
        for _ in 0..self.v.w.rules.balance.station_shop.station_quota[self.kind][8] {
            let Some(p) = self.reference() else {
                continue;
            };
            #[cfg(feature = "rngtrace")]
            let (seed, id) = (self.rng.0, self.next_id);
            self.weapon_one(p);
            #[cfg(feature = "rngtrace")]
            self.trace_offer(50, p.id, seed, id);
        }
    }

    /// Одно предложение орудия с опорной планетой `p` (в такте проба модуля всегда, кроме флагмана).
    fn weapon_one(&mut self, p: &Planet) {
        let v = self.v;
        {
            let inv = |i: usize| i32::from(p.econ.inventions[i]);
            let l7 = inv(7);
            let k = v.w.weapon_pool().pick(self.access, 1, l7, self.rng.0);
            let _ = self.rng.int(0, 1);
            let mut owner = self.owner();
            // Изготовитель — по доступности орудия, без тяг: расовое — своя
            // раса, пиратское (и 16…18) — пираты, «за узлы» — доминаторы. Пиратская проба выше тянется всё равно.
            let availability = v.w.custom_numbered(k).map_or_else(
                || crate::custom_weapons::stock_availability(k),
                |c| c.availability,
            );
            match availability {
                a @ 5..=9 => owner = a - 5,
                2 => owner = OWNER_PIRATES as u8,
                4 => owner = OWNER_DOMINATORS as u8,
                _ => {}
            }
            let lv = self.level(
                l7.min(inv(v.w.weapon_invention(k))),
                self.v.w.rules.balance.station_shop.weapon_bonus[self.kind],
            );
            let base = v.w.weapon_avg_size(k);
            let sz = size(
                &self.v.w.rules.balance.stock,
                &mut self.rng,
                base,
                self.flagship,
            );
            let tokens = v.w.weapon_tokens(k);
            let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
            if self.tact {
                self.tact_mod = self.tact_special(&tokens, owner, l7);
            }
            let special = (!self.tact && self.special_ship && !self.flagship).then(|| {
                let a = self.rng.int(1, 100);
                let place = self.place().filter(|_| a <= self.akrin);
                let pick =
                    place.and_then(|place| weapon_special(v.w, &mut self.rng, place, k, owner, l7));
                (a, pick)
            });
            let mut o = self.blank(OFFER_WEAPON);
            (o.weapon, o.level, o.size, o.owner, o.special) = (k, lv, sz, owner, special);
            self.finish(o, &tokens);
        }
    }
}

/// Набор станции `st` кораблю `s` от генераторов `d` (станции, звезды, галактики) и первого номера предмета.
/// Корабль без корпуса или станция не вида 6…13 набора не получают.
pub fn offer_set_at(v: &View, s: &Ship, st: &Ship, d: &Draws, first_id: u32) -> Option<OfferSet> {
    let hull = v.hull(s)?;
    let kind = usize::try_from(st.ship_type - 6).ok().filter(|k| *k < 8)?;
    let star = v.w.stars.get(&st.star)?;
    let planets: Vec<&Planet> = star
        .planets
        .iter()
        .filter_map(|p| v.w.planets.get(p))
        .filter(|p| p.owner != crate::econ::OWNER_EMPTY)
        .collect();
    let pirate_star = star.ai.control[0] == SIDE_PIRATES;
    // Орудия: что есть у станции — тому, кому это продают.
    let (guns, pirate_pos) = station_guns(star.ai.control[0], st.ai.standing);
    let mut access = FREE;
    if matches!(s.look.label, LABEL_RANGER | LABEL_PIRATE) {
        access |= guns & PIRATE;
    }
    if s.look.label == LABEL_DOMINATOR && st.owner == OWNER_DOMINATORS {
        access |= NODES;
    }
    if (LABEL_RANGER..=LABEL_MILITARY).contains(&s.look.label) {
        access |= guns & (COALITION | RACES);
    }
    let mut c = Ctx {
        v,
        hull,
        own_slots: own_slot_bonuses(s),
        kind,
        planets,
        type_key: &st.ai.type_key,
        rng: ShipRng(d[0]),
        star: ShipRng(d[1]),
        galaxy: ShipRng(d[2]),
        next_id: first_id,
        pirate_built: pirate_star && !star.ai.faction,
        base: super::ranger::station_owners(st.ai.standing, star.ai.control[0]),
        pirate_owner: pirate_star && pirate_pos,
        beaten: v.w.coalition_beaten(),
        access,
        special_ship: can_special(s, v.tech),
        akrin: v.w.akrin(),
        // По подвиду военного, как у планеты.
        flagship: s.is_military_flagship(),
        offers: Vec::new(),
        series: Vec::new(),
        tact: false,
        tact_mod: None,
        ref_rngs: d.planets.clone(),
        #[cfg(feature = "rngtrace")]
        trace_pair: std::env::var("MV_TRACE_STATION")
            .ok()
            .and_then(|x| x.parse::<ShipId>().ok())
            .filter(|&id| id == st.id)
            .map(|id| (id, s.id)),
    };
    c.hulls();
    c.gear();
    c.weapons();
    Some(OfferSet {
        planet: 0,
        planet_rng: 0,
        galaxy_rng: c.galaxy.0,
        offers: c.offers,
        series: c.series,
        station: Some(StationDraws {
            ship: st.id,
            rng: c.rng.0,
            star: st.star,
            star_rng: c.star.0,
        }),
        ref_planets: c.ref_rngs,
    })
}

/// Одно предложение недельного такта магазина станции `st`: вид `t` (42 корпус,
/// 43…49 оборудование, 50 орудие), покупатель — игрок `buyer`, опорная планета `p` без тяги звезды; генераторы
/// станции и галактики — `rng`, `galaxy`, номер предмета — `id`. Пусто — `None` (тяги сделаны); с предложением — особый
/// модуль пробы такта (место в `modules`).
#[allow(clippy::too_many_arguments)]
pub fn tact_offer(
    v: &View,
    buyer: &Ship,
    st: &Ship,
    p: &Planet,
    t: u8,
    rng: &mut ShipRng,
    galaxy: &mut ShipRng,
    id: u32,
) -> Option<(Offer, Option<usize>)> {
    let hull = v.hull(buyer)?;
    let kind = usize::try_from(st.ship_type - 6).ok().filter(|k| *k < 8)?;
    let star = v.w.stars.get(&st.star)?;
    let pirate_star = star.ai.control[0] == SIDE_PIRATES;
    let (guns, pirate_pos) = station_guns(star.ai.control[0], st.ai.standing);
    let mut c = Ctx {
        v,
        hull,
        own_slots: own_slot_bonuses(buyer),
        kind,
        planets: Vec::new(),
        type_key: &st.ai.type_key,
        rng: *rng,
        star: ShipRng(0),
        galaxy: *galaxy,
        next_id: id,
        pirate_built: pirate_star && !star.ai.faction,
        base: super::ranger::station_owners(st.ai.standing, star.ai.control[0]),
        pirate_owner: pirate_star && pirate_pos,
        beaten: v.w.coalition_beaten(),
        access: FREE | guns,
        special_ship: true,
        akrin: v.w.akrin(),
        flagship: false,
        offers: Vec::new(),
        series: Vec::new(),
        tact: true,
        tact_mod: None,
        ref_rngs: Vec::new(),
        #[cfg(feature = "rngtrace")]
        trace_pair: None,
    };
    match t {
        42 => c.hull_one(p),
        43..=49 => c.gear_one(usize::from(t - 43), p),
        _ => c.weapon_one(p),
    }
    *rng = c.rng;
    *galaxy = c.galaxy;
    let m = c.tact_mod;
    c.offers.pop().map(|o| (o, m))
}
