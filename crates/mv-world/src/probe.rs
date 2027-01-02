//! Зонды: предложение зонда у каждой станции, смена
//! предложения в сутки станции при `I[1, 17] = 1` и после покупки, предел и число зондов игрока, покупка.
//!
//! Создание зонда: тип — тяга ГПСЧ станции `I[0, Round(remap(ТУ; 2 → 1, 7 → 5))]`, владелец —
//! `Si[0, 4]` от состояния после неё, дальше тяги `U`, `I`, `F`, `I` на копии; износ — «значение по уровню» без тяг от
//! копии после них. Число зондов в кооперативе — свои у каждого игрока: в трюме, на его складе и на орбитах.

use crate::ai::rng::ShipRng;
use crate::econ::{rd, remap};
use crate::model::*;
use crate::money::Size;
use crate::storage_page::SATELLITE;

/// Таблица типов 0…5 (`Items.Satellite.<t>`): скорости (вода, суша, горы), вес, «деньги размера» цены, уровень износа
/// (1 мини … 5 огромный).
pub(crate) const TYPES: [([u8; 3], i32, Size, i32); 6] = [
    ([1, 1, 1], 10, Size::Small, 3),
    ([0, 2, 0], 7, Size::Small, 2),
    ([0, 2, 2], 15, Size::Big, 3),
    ([3, 1, 0], 10, Size::Big, 5),
    ([2, 2, 2], 15, Size::Huge, 4),
    ([1, 1, 4], 25, Size::Huge, 1),
];

/// Предел зондов по навыку «техника» 0…6.
pub(crate) const LIMIT: [i32; 7] = [2, 3, 4, 5, 6, 7, 8];

/// `Si[a, b](z) = a + z mod (b − a + 1)` — без тяги.
fn si(a: i32, b: i32, z: u32) -> i32 {
    if b < a {
        return a;
    }
    a + (z % (b - a + 1) as u32) as i32
}

/// Значение по уровню `V(L; мин, макс, р %; z)`: уровень `l`, границы `[lo, hi]`, разброс `p` %,
/// зерно `z`; `Su(z) = Si[1, 1000](z) / 1000`.
pub(crate) fn level_value(l: i32, lo: i32, hi: i32, p: f64, z: u32) -> i32 {
    let mid = (lo + hi).div_euclid(2);
    let c = match l {
        0 => return 0,
        1 => lo,
        2 => (mid + lo).div_euclid(2),
        4 => (mid + hi).div_euclid(2),
        5 => hi,
        _ => mid,
    };
    let su = f64::from(si(1, 1000, z.wrapping_add(c as u32))) / 1000.0;
    let cf = f64::from(c);
    if su < 0.5 {
        si(c, hi.min(rd(cf * p / 100.0 + cf)), z)
    } else {
        si(lo.max(rd(cf - cf * p / 100.0)), c, z)
    }
}

impl World {
    /// Зонд номер `id` типа `t` по состоянию ГПСЧ станции `seed` сразу после тяги типа.
    pub(crate) fn make_probe(&self, id: u32, t: i32, seed: u32) -> GearItem {
        let cfg = &self.rules.balance.probe_offer;
        let tu = f64::from(crate::shopdata::tech_level(self));
        let owner = si(0, 4, seed) as u8;
        let mut r = ShipRng(seed);
        let t = t.clamp(0, 5) as usize;
        let service = &self.rules.balance.services;
        let (base, size, cost, wear) = (
            service.probe_speed[t],
            service.probe_size[t],
            match self.cfg_lang.get(&format!("Items.Satellite.{t}.Cost")) {
                Some("Mini") => Size::Mini,
                Some("Small") => Size::Small,
                Some("Average") => Size::Average,
                Some("Big") => Size::Big,
                Some("Huge") => Size::Huge,
                _ => TYPES[t].2,
            },
            service.probe_wear[t],
        );
        let mut speed = base;
        let u = r.unit();
        if u < cfg.first {
            speed[0] += 1;
        } else if u < cfg.second {
            speed[1] += 1;
        } else if u < cfg.third {
            speed[2] += 1;
        }
        let weight = rd(f64::from(r.int(0, size))
            * remap(tu, cfg.tech_low, cfg.tech_high, 1.0, cfg.mass)
            + f64::from(size / cfg.base_div));
        let price = f64::from(rd(
            self.galaxy_money(cost, 2) as f64 * r.real(1.0, cfg.price_spread)
        ));
        let add = f64::from(r.int(cfg.add_min, cfg.add_max))
            * remap(tu, cfg.tech_low, cfg.tech_high, 1.0, cfg.price_tech)
            * remap(
                f64::from(weight),
                cfg.light,
                cfg.heavy,
                cfg.light_extra,
                1.0,
            )
            / self.rules.balance.difficulty.money(self.ai.difficulty[5]);
        let price = (i64::from(rd(add + price)) / 10 * 10).max(0) as i32;
        let wear = level_value(
            wear,
            1,
            cfg.wear_max,
            cfg.wear_spread,
            r.0.wrapping_mul(0xE73F_E205),
        ) as f32
            * 0.1;
        GearItem {
            kind: SATELLITE,
            id,
            size: weight,
            price,
            owner,
            condition: 100.0,
            satellite: Some(Satellite {
                kind: t as u8,
                place: 0,
                planet: 0,
                speed,
                wear,
            }),
            ..GearItem::default()
        }
    }

    /// Тяга типа зонда: `I[0, Round(remap(ТУ; 2 → 1, 7 → 5))]` ГПСЧ станции.
    pub(crate) fn probe_type(&self, rng: &mut ShipRng) -> i32 {
        let cfg = &self.rules.balance.probe_offer;
        let tu = f64::from(crate::shopdata::tech_level(self));
        rng.int(
            0,
            rd(remap(tu, cfg.type_start, cfg.type_end, cfg.early, cfg.late)),
        )
    }

    /// Новое предложение станции `st` типа `t` по состоянию её ГПСЧ `seed` после тяги типа; `id` — номер предмета
    /// (суточная смена — прежний, после покупки — новый).
    pub(crate) fn set_probe_offer(&mut self, st: ShipId, t: i32, seed: u32, id: u32) {
        let p = self.make_probe(id, t, seed);
        let Some(s) = self.ships.get_mut(&st) else {
            return;
        };
        if s.ai.probe_offer.as_ref() == Some(&p) {
            return;
        }
        s.ai.probe_offer = Some(p);
        // В сутки станции зонд меняется под прежним номером. Уже открытое «плачу» должно показать новую цену.
        for (&id, pl) in &self.players {
            if let Some(t) = &pl.station
                && t.station == st
                && t.answers.iter().any(|l| {
                    matches!(
                        l.act,
                        crate::talk::Act::Section(crate::talk::menu::Sec::ProbeYes)
                    )
                })
            {
                self.talk_stale.insert(id);
            }
        }
    }

    /// Предел зондов игрока: таблица по навыку «техника» + бонус `bonZonds`.
    pub fn probe_limit(&self, sid: ShipId) -> i32 {
        let Some(s) = self.ships.get(&sid) else {
            return 0;
        };
        let tech = i32::from(s.ai.skills[2]) + self.ship_bonus(s, "bonSkill3");
        self.rules.balance.services.probe_limit[tech.clamp(0, 6) as usize]
            + self.ship_bonus(s, "bonZonds")
    }

    /// Зонды игрока: в снаряжении и трюме, на его складе, на орбитах.
    pub fn probe_count(&self, sid: ShipId) -> i32 {
        let Some(s) = self.ships.get(&sid) else {
            return 0;
        };
        let held = s
            .gear
            .equipment
            .iter()
            .chain(&s.gear.artifacts)
            .filter(|i| i.kind == SATELLITE)
            .count();
        let stored = self
            .stored_items
            .iter()
            .filter(|x| x.ship == sid && x.item.kind == SATELLITE)
            .count();
        (held + stored + s.ai.satellites.len()) as i32
    }

    /// Покупка зонда станции `st` игроком `sid`: зондов меньше предела и денег хватает — деньги −= цена, зонд
    /// в трюм без проверки места, у станции сразу новое предложение (тяга уровня ГПСЧ станции, новый номер). Итог —
    /// купленный зонд.
    pub fn buy_probe(&mut self, sid: ShipId, st: ShipId) -> Option<GearItem> {
        let offer = self.ships.get(&st)?.ai.probe_offer.clone()?;
        let money = self.ships.get(&sid)?.ai.money;
        if self.probe_count(sid) >= self.probe_limit(sid)
            || i64::from(money) < i64::from(offer.price)
        {
            return None;
        }
        let s = self.ships.get_mut(&sid)?;
        s.ai.money = s.ai.money.saturating_sub(offer.price.max(0) as u32);
        let mut item = offer.clone();
        item.installed = false;
        s.gear.equipment.push(item);
        // Покупка зонда показателей не пересчитывает.
        self.keep_measures = true;
        let mut rng = ShipRng(self.ships.get(&st)?.ai.rng);
        let t = self.probe_type(&mut rng);
        let id = self.take_item_id();
        if let Some(x) = self.ships.get_mut(&st) {
            x.ai.rng = rng.0;
        }
        self.set_probe_offer(st, t, rng.0, id);
        Some(offer)
    }
}
