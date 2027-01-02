use crate::ai::rng::ShipRng;
use crate::ai::shop::{OFFER_HULL, Offer};
use crate::ai::station_shop::tact_offer;
use crate::ai::view::View;
use crate::econ::OWNER_EMPTY;
use crate::model::*;
use crate::speed::{HULL, WEAPON_FIRST, WEAPON_LAST};

/// Итог такта: новый магазин, состояние генератора галактики, следующий номер предмета.
pub(crate) struct Tact {
    pub shop: Vec<GearItem>,
    /// Убранное из магазина — уничтожено.
    pub gone: Vec<GearItem>,
    pub galaxy: u32,
    pub next_id: u32,
}

/// Номер квоты предмета: 0 корпус, 1…7 оборудование 43…49, 8 — все орудия.
fn quota_slot(kind: u8) -> Option<usize> {
    match kind {
        HULL => Some(0),
        43..=49 => Some(usize::from(kind - 42)),
        k if (WEAPON_FIRST..=WEAPON_LAST).contains(&k) => Some(8),
        _ => None,
    }
}

/// Вид добавления: для `a = 1, 2, …` — `S(42, 50, З·N·175 + a)`, первый вид, которого в магазине меньше
/// квоты (`a = 21` — без проверки).
fn tact_kind(rules: &crate::balance::Balance, shop: &[GearItem], quota: &[u8; 9], zn: u32) -> u8 {
    let mut t = 42;
    for a in 1..=rules.deployment.attempts {
        t = 42 + (zn.wrapping_mul(175).wrapping_add(a) % 9) as u8;
        let slot = usize::from(t - 42);
        let have = shop
            .iter()
            .filter(|x| quota_slot(x.kind) == Some(slot))
            .count();
        if a == rules.deployment.attempts || have < usize::from(quota[slot]) {
            break;
        }
    }
    t
}

fn similar(w: &World, x: &GearItem, new: &GearItem) -> bool {
    quota_slot(x.kind).is_some() && crate::ai::shop_week::similar(w, x, new)
}

/// Предмет предложения такта: оборудование и орудия — как у набора (`buy::offer_item`), корпус — `birth::hull_item`
/// с состоянием, наценкой бизнес-центра и улучшением; особый модуль пробы такта `m` — до наценки и улучшения; в магазине — не надет.
pub(crate) fn tact_item(v: &View, o: &Offer, m: Option<usize>) -> Option<GearItem> {
    if let Some(i) = m
        && let Some(md) = v.w.rules.shop.modules.get(i)
    {
        let mut it = if o.kind == OFFER_HULL {
            // Серия (если вытянута), потом модуль; с особым модулем тип корпуса — 9 «особый».
            let mut h =
                crate::birth::hull_item(v, o.hull_type, o.level, o.size, o.owner, o.series, o.id);
            h.hull_kind = 9;
            h
        } else {
            let mut e =
                v.w.new_gear(o.kind, o.weapon, o.level, o.size, o.owner, o.id);
            e.condition = f64::from(o.condition);
            e
        };
        it.condition = f64::from(o.condition);
        it.size = crate::shopdata::module_weight(it.size, md.size);
        if it.kind == HULL {
            it.hp = it.size;
        }
        let floor = v.w.rules.balance.deployment.floor;
        let mut price = crate::shopdata::special_price(it.price.into(), md.cost, floor) as f64;
        if o.station == 10 {
            price = (price * v.w.rules.balance.deployment.trade).round_ties_even();
        }
        it.price = price.min(v.w.rules.balance.deployment.cap) as i32;
        let link = ModRef {
            index: i as i32 + 1,
            hash: md.hash,
        };
        it.special = Some(link);
        let gun = crate::ai::buy::weapon_of(v.w, &it);
        crate::ai::buy::special_gun_edit(&mut it, gun, v.w.template(&link), 1);
        if let Some(g) = o.grade_with(&v.w.rules.balance.economy) {
            crate::ai::buy::improve(v, &mut it, o.weapon, g);
        }
        if let Some(pos) = o.mm
            && let Some(module) = v.w.rules.shop.modules.get(pos)
        {
            crate::ai::buy::install(v, &mut it, pos, module);
        }
        it.installed = false;
        return Some(it);
    }
    let mut it = if o.kind == OFFER_HULL {
        let mut h =
            crate::birth::hull_item(v, o.hull_type, o.level, o.size, o.owner, o.series, o.id);
        h.condition = f64::from(o.condition);
        if o.station == 10 {
            h.price = (f64::from(h.price) * v.w.rules.balance.deployment.trade)
                .round_ties_even()
                .min(v.w.rules.balance.deployment.cap) as i32;
        }
        if let Some(g) = o.grade_with(&v.w.rules.balance.economy) {
            crate::ai::buy::improve(v, &mut h, 0, g);
        }
        if let Some(pos) = o.mm
            && let Some(module) = v.w.rules.shop.modules.get(pos)
        {
            crate::ai::buy::install(v, &mut h, pos, module);
        }
        h
    } else {
        crate::ai::buy::offer_item(v, o)?
    };
    it.installed = false;
    Some(it)
}

impl World {
    /// Покупатель такта: корабль игрока с наименьшим номером; партия пуста — первый корабль человека слепка.
    fn tact_buyer(&self) -> Option<&Ship> {
        self.players
            .values()
            .find_map(|p| self.ships.get(&p.ship))
            .or_else(|| self.ships.values().find(|s| s.human))
    }

    /// Такт магазина станции `id` в сутки `N` = номер дня мира с генератором станции `rng`; не день такта или
    /// станция не вида 6…13 — `None` без тяг.
    pub(crate) fn station_tact(&self, id: ShipId, rng: &mut ShipRng) -> Option<Tact> {
        self.station_tact_at(self.ships.get(&id)?, rng, self.ai.rng, self.ai.next_item_id)
    }

    /// Счётчики ко времени хода станции, включая уже принятое снаряжение старших по очереди кораблей.
    pub(crate) fn station_tact_at(
        &self,
        s: &Ship,
        rng: &mut ShipRng,
        galaxy: u32,
        mut next_id: u32,
    ) -> Option<Tact> {
        if matches!(s.ai.shop_mode, 1 | 3) {
            return None;
        }
        let n = self.day;
        // Первые двое суток после создания — такт каждый день.
        let fresh = n <= s.ai.birth_day.saturating_add(1);
        if !fresh
            && (i64::from(s.seed as i32) + i64::from(n))
                .rem_euclid(self.rules.balance.deployment.shop_period)
                != 0
        {
            return None;
        }
        let kind = usize::try_from(s.ship_type - 6).ok().filter(|k| *k < 8)?;
        let quota = &self.rules.balance.station_shop.station_quota[kind];
        let sum: i32 = quota.iter().map(|&q| i32::from(q)).sum();
        // Целевое число: каждый расчёт — своя тяга.
        let target = |r: &mut ShipRng| {
            (sum + r.int(
                -self.rules.balance.deployment.spread,
                self.rules.balance.deployment.spread,
            ))
            .clamp(
                self.rules.balance.deployment.items_min,
                self.rules.balance.deployment.items_max,
            )
        };
        let star = self.stars.get(&s.star)?;
        let planets: Vec<&Planet> = star
            .planets
            .iter()
            .filter_map(|p| self.planets.get(p))
            .collect();
        let k = rng.int(0, planets.len() as i32 - 1);
        let mut planet = usize::try_from(k)
            .ok()
            .and_then(|i| planets.get(i).copied())
            .filter(|p| p.owner != OWNER_EMPTY);
        let mut shop = s.shop.clone();
        let mut gone = Vec::new();
        // Защищает только именованная привязка к скрипту.
        let scripted = |x: &GearItem| crate::ai::shop_week::scripted(self, x);
        let zn = s.seed.wrapping_mul(n);
        let c = target(rng);
        if !shop.is_empty() && shop.len() as i32 >= c && planet.is_some() {
            let i = (zn % shop.len() as u32) as usize;
            if !scripted(&shop[i]) {
                gone.push(shop.remove(i));
            }
        }
        let mut v = View::new(self);
        v.tech = crate::shopdata::tech_level(self).max(1);
        let buyer = self.tact_buyer();
        let mut galaxy = ShipRng(galaxy);
        let mut added = 0;
        loop {
            let len = shop.len() as i32;
            let c1 = target(rng);
            let go = f64::from(len) <= self.rules.balance.deployment.stock * f64::from(c1) || {
                let c2 = target(rng);
                len <= c2 && planet.is_some()
            };
            if !go {
                break;
            }
            if planet.is_none() {
                planet = planets
                    .iter()
                    .copied()
                    .find(|p| p.owner != OWNER_EMPTY)
                    .or(planets.last().copied());
            }
            added += 1;
            if added > self.rules.balance.deployment.limit {
                break;
            }
            let t = tact_kind(&self.rules.balance, &shop, quota, zn);
            let (Some(p), Some(b)) = (planet, buyer) else {
                continue;
            };
            let Some((o, m)) = tact_offer(&v, b, s, p, t, rng, &mut galaxy, next_id) else {
                continue;
            };
            next_id = next_id.max(o.id.wrapping_add(1));
            let Some(mut it) = tact_item(&v, &o, m) else {
                continue;
            };
            if it.kind == HULL {
                it.pirate_built = o.pirate_built;
            }
            shop.push(it);
            let len = shop.len() as i32;
            let last = shop.len() - 1;
            let mut drop = None;
            for j in 0..last {
                if !similar(self, &shop[j], &shop[last]) {
                    continue;
                }
                let c = target(rng);
                if len < c
                    && (shop[j].size - shop[last].size).abs()
                        >= shop[j].size / self.rules.balance.deployment.difference
                {
                    continue;
                }
                drop = Some(j);
                break;
            }
            if let Some(j) = drop {
                gone.push(shop.remove(j));
            }
        }
        Some(Tact {
            shop,
            gone,
            galaxy: galaxy.0,
            next_id,
        })
    }
}
