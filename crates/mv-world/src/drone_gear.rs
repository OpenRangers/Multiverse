use crate::ai::buy::{drone_eff, drone_eff_in, residual_with, skill_of};
use crate::ai::items::free_space;
use crate::ai::view::{HOOK, View};
use crate::model::*;
use crate::speed::{ENGINE, HULL, TANK, WEAPON_FIRST, WEAPON_LAST};

/// Маска номера места в байте «ячейка» (как в `shipcmd.rs`).
const PLACE: u8 = 0x7F;

fn is_weapon(k: u8) -> bool {
    (WEAPON_FIRST..=WEAPON_LAST).contains(&k)
}

/// Цена за единицу веса (вес 0 — цена).
fn per_weight(i: &GearItem) -> f64 {
    f64::from(i.price) / f64::from(i.size.max(1))
}

/// Надеть предмет `i` в место `pos` (бывший предмет этого вида уже снят).
fn wear(eq: &mut [GearItem], i: usize, pos: u8) {
    eq[i].installed = true;
    eq[i].cell = (eq[i].cell & !PLACE) | pos;
}

/// Что сбросить при перегрузе.
pub(crate) enum Drop {
    Goods(usize, u32),
    Art(usize),
    Item(usize),
}

impl World {
    /// Снаряжение дрона за сутки, п. 1: бак и двигатель, автоукладка (`arrange`), починка двигателя и бака.
    pub(crate) fn drone_gear_day(&mut self, id: ShipId, arrange: bool) {
        let Some(s) = self.ships.get(&id) else {
            return;
        };
        let worn = |k: u8| s.gear.equipment.iter().any(|i| i.installed && i.kind == k);
        let mut changed = false;
        if !worn(TANK) || !worn(ENGINE) {
            changed |= self.drone_wear_basic(id);
        }
        if arrange {
            changed |= self.drone_arrange(id);
        }
        if let Some(s) = self.ships.get_mut(&id) {
            for it in s
                .gear
                .equipment
                .iter_mut()
                .filter(|i| i.installed && matches!(i.kind, TANK | ENGINE))
            {
                if it.broken || it.condition < 1.0 {
                    it.condition = 1.0;
                    it.broken = false;
                    changed = true;
                }
            }
        }
        if changed {
            self.refresh(id);
        }
    }

    /// Надеть годные бак и двигатель из трюма (со второго предмета). `true` — что-то надето.
    fn drone_wear_basic(&mut self, id: ShipId) -> bool {
        let s = self.ships[&id].clone();
        let v = View::new(self);
        let mut eq = s.gear.equipment.clone();
        let mut changed = false;
        for i in 1..eq.len() {
            let kind = eq[i].kind;
            if eq[i].installed || !matches!(kind, TANK | ENGINE) {
                continue;
            }
            let cur = eq.iter().position(|x| x.installed && x.kind == kind);
            let better = match cur {
                None => true,
                Some(c) if kind == TANK => eq[i].size < eq[c].size,
                Some(c) => drone_eff(&v, &s, &eq[i]) > drone_eff(&v, &s, &eq[c]),
            };
            if better {
                if let Some(c) = cur {
                    eq[c].installed = false;
                }
                wear(&mut eq, i, 0);
                changed = true;
            }
        }
        if changed && let Some(x) = self.ships.get_mut(&id) {
            x.gear.equipment = eq;
        }
        changed
    }

    /// Автоукладка «надеть лучшее». `true` — снаряжение изменилось.
    fn drone_arrange(&mut self, id: ShipId) -> bool {
        let s = self.ships[&id].clone();
        let slots = self.slot_counts(&s);
        let hull_w = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == HULL)
            .map_or(0.0, |h| f64::from(h.size));
        let v = View::new(self);
        // Защищённый: запрет выброса или именной предмет скрипта.
        let guarded = |i: &GearItem| crate::ai::buy::protected(self, i);
        // Счёт по надетым — у дрона, каким он стал к этому месту раскладки.
        let o = |it: &GearItem, eq: &[GearItem]| drone_eff_in(&v, &s, eq, it);
        let mut eq = s.gear.equipment.clone();
        // Орудия: все, если их меньше мест; иначе на каждое место — лучшее свободное.
        let ws: Vec<usize> = (0..eq.len()).filter(|&i| is_weapon(eq[i].kind)).collect();
        for &i in &ws {
            eq[i].installed = false;
        }
        let m = usize::from(slots.weapons);
        if ws.len() < m {
            for (n, &i) in ws.iter().enumerate() {
                wear(&mut eq, i, n as u8);
            }
        } else {
            let mut free = ws;
            for slot in 0..m {
                let mut best: Option<usize> = None;
                for k in 0..free.len() {
                    let Some(b) = best else {
                        best = Some(k);
                        continue;
                    };
                    let (c, n) = (&eq[free[b]], &eq[free[k]]);
                    let take = if guarded(n) && !guarded(c) {
                        true
                    } else if guarded(c) && !guarded(n) {
                        false
                    } else {
                        f64::from(n.size) <= self.rules.balance.stores.weight * hull_w
                            && o(n, &eq) > o(c, &eq)
                    };
                    if take {
                        best = Some(k);
                    }
                }
                if let Some(b) = best {
                    let i = free.remove(b);
                    wear(&mut eq, i, slot as u8);
                }
            }
        }
        // Места 43…49 по порядку.
        for kind in TANK..=49 {
            for it in eq.iter_mut().filter(|i| i.kind == kind) {
                it.installed = false;
            }
            if slots.gear[usize::from(kind - TANK)] == 0 {
                continue;
            }
            let mut best: Option<(usize, f64)> = None;
            for i in 1..eq.len() {
                let it = &eq[i];
                if it.kind != kind {
                    continue;
                }
                if best.is_some_and(|(b, _)| guarded(&eq[b]) && !guarded(it)) {
                    continue;
                }
                let e = o(it, &eq);
                // Годен и привязанный к скрипту без имени.
                let bound = guarded(it) || crate::ai::buy::script_link(self, it).is_some();
                if !(e >= 0.0 || matches!(kind, TANK | ENGINE) || bound) {
                    continue;
                }
                let better = match best {
                    None => true,
                    Some((b, be)) => {
                        e > be
                            || (e == be && it.size < eq[b].size)
                            || (guarded(it) && !guarded(&eq[b]))
                    }
                };
                if better {
                    best = Some((i, e));
                }
            }
            if let Some((i, _)) = best {
                wear(&mut eq, i, 0);
            }
        }
        // Артефакты: общая раскладка, оценка дрона в режиме 3.
        let trade = skill_of(self, &s, 3);
        let arts = crate::ai::buy::drone_arrange_artifacts(&v, &s, &eq, trade);
        let changed = eq != s.gear.equipment || arts != s.gear.artifacts;
        // «Снять» и «надеть» раскладки — и вхолостую.
        let log = if self.wear_codes() {
            crate::act_places::wear_actions((&s.gear.equipment, &eq), (&s.gear.artifacts, &arts))
                .into()
        } else {
            crate::act_places::WearLog::new()
        };
        if changed && let Some(x) = self.ships.get_mut(&id) {
            x.gear.equipment = eq;
            x.gear.artifacts = arts;
        }
        self.wear_replay(id, &s, &log);
        changed
    }

    /// Сброс лишнего при перегрузе: пока свободное место < 0 — шаг; в обычном космосе — выброс, как у любого
    /// корабля, иначе — продажа. `true` — перегруз снят.
    pub(crate) fn drone_overload(&mut self, id: ShipId) -> bool {
        let mut previous = None;
        loop {
            let Some(s) = self.ships.get(&id) else {
                return true;
            };
            let lack = -free_space(s);
            if lack <= 0 {
                return true;
            }
            // Число продаж не ограничено. Если сделка не состоялась (например, нет рынка),
            // не повторяем её с тем же перегрузом и тем же числом вещей.
            let items = s.gear.equipment.len() + s.gear.artifacts.len();
            if previous.is_some_and(|(l, n)| lack >= l && items >= n) {
                return false;
            }
            previous = Some((lack, items));
            let space = s.planet.is_none() && s.docked.is_none() && !s.hyper;
            // «Запрет выброса» корабля (`NoDropToShip`) — в космосе ничего не делается, как у всех кораблей.
            if space && s.ai.no_drop {
                return false;
            }
            // С «запретом выброса» вне космоса — только товары и тяжёлое орудие или захват.
            let pick = if space {
                self.overload_pick(s, lack)
            } else {
                crate::ai::overload::landed_pick(&View::new(self), s, lack)
            };
            let Some(d) = pick else {
                if crate::death::stalled_at_dock(self.rules.balance.aftermath.idle_days, s)
                    && let Some(ship) = self.ships.get_mut(&id)
                {
                    ship.ai.to_destroy = true;
                }
                return false;
            };
            match d {
                Drop::Goods(g, n) if space => self.drone_throw_goods(id, g, n),
                Drop::Goods(g, n) => self.drone_sell_goods(id, g, n),
                Drop::Art(i) => self.drone_shed(id, true, i, space, lack),
                Drop::Item(i) => self.drone_shed(id, false, i, space, lack),
            }
            self.refresh(id);
        }
    }

    /// Шаг сброса у любого корабля: товар, артефакт, наименее ценный предмет — первое подходящее; потом
    /// тяжёлое орудие или захват, а нет его — сам наименее ценный предмет, если он орудие или захват; `None` — стоп.
    pub(crate) fn overload_pick(&self, s: &Ship, lack: i32) -> Option<Drop> {
        let eq = &s.gear.equipment;
        let weapons_on = eq
            .iter()
            .filter(|i| i.installed && is_weapon(i.kind))
            .count();
        // Захват «нужный» у рейнджера и пирата с местом захвата, у прочих (и у дрона) — «необязательный».
        let hooker = matches!(
            s.look.label,
            crate::ai::view::LABEL_RANGER | crate::ai::view::LABEL_PIRATE
        ) && s.ai.drone.is_none();
        let hook_slot = self.slot_counts(s).gear[usize::from(HOOK - TANK)] > 0;
        let kept = |i: &GearItem| crate::ai::buy::protected(self, i);
        let needed = |i: &GearItem| {
            if kept(i) {
                return true;
            }
            if !i.installed && i.kind != HULL {
                return false;
            }
            matches!(i.kind, HULL | TANK | ENGINE)
                || (is_weapon(i.kind) && weapons_on <= 1)
                || (i.kind == HOOK && hooker && hook_slot)
        };
        let optional = |i: &GearItem| matches!(i.kind, 45 | 46) || (i.kind == HOOK && !hooker);
        // Наименее ценный предмет: от корпуса, «лучшая» цена 10⁸, проходы, пока выбор меняется.
        let mut p = eq.iter().position(|i| i.kind == HULL).unwrap_or(0);
        let mut best = 1e8;
        for _ in 0..eq.len().max(1) {
            let mut moved = false;
            for i in 1..eq.len() {
                if i == p {
                    continue;
                }
                let (a, b) = (&eq[i], &eq[p]);
                // Именной предмет скрипта — «нужный», но не пропускается: пропуск только по «запрету выброса».
                if (needed(a) && !needed(b)) || (a.installed && !b.installed) || a.no_drop {
                    continue;
                }
                let take = if (needed(b) && !needed(a)) || (b.installed && !a.installed) {
                    true
                } else {
                    !(a.installed && optional(b) && !optional(a)) && per_weight(a) < best
                };
                if take {
                    p = i;
                    best = per_weight(a);
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        let item = eq.get(p).filter(|i| i.kind != HULL).map(|i| (p, i));
        // Артефакт с наименьшей ценой за вес (надетый ×10), со второго в списке.
        let art = s
            .gear
            .artifacts
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, a)| !a.no_drop)
            .map(|(i, a)| {
                (
                    i,
                    a,
                    per_weight(a)
                        * if a.installed {
                            self.rules.balance.stores.installed
                        } else {
                            1.0
                        },
                )
            })
            .fold(None::<(usize, &GearItem, f64)>, |b, x| match b {
                Some(b) if b.2 <= x.2 => Some(b),
                _ => Some(x),
            });
        // Товар с наименьшей средней ценой галактики.
        let mids = self.price_bounds();
        let goods = (0..8usize)
            .filter(|&g| s.ai.cargo[g].count > 0)
            .fold(None::<usize>, |b, g| match b {
                Some(b) if mids[b].mid <= mids[g].mid => Some(b),
                _ => Some(g),
            })
            .map(|g| {
                let n = (lack as u32).min(s.ai.cargo[g].count);
                (g, n, f64::from(mids[g].mid) * f64::from(n))
            });
        let v_item = item.map_or(0.0, |(_, i)| per_weight(i));
        let cheaper = |vt: f64| {
            item.is_some_and(|(_, i)| f64::from(i.price) < vt)
                || art.is_some_and(|(_, a, _)| f64::from(a.price) < vt)
        };
        if let Some((g, n, vt)) = goods
            && !cheaper(vt)
        {
            return Some(Drop::Goods(g, n));
        }
        if let Some((i, _, va)) = art
            && va <= v_item
        {
            return Some(Drop::Art(i));
        }
        if let Some((i, it)) = item
            && !it.installed
            && goods.is_none_or(|(_, _, vt)| f64::from(it.price) < vt)
        {
            return Some(Drop::Item(i));
        }
        if let Some((g, n, _)) = goods {
            return Some(Drop::Goods(g, n));
        }
        if let Some((i, _, _)) = art {
            return Some(Drop::Art(i));
        }
        if let Some((i, it)) = item
            && !needed(it)
        {
            return Some(Drop::Item(i));
        }
        let hull_w = eq.iter().find(|i| i.kind == HULL).map_or(0, |h| h.size);
        eq.iter()
            .enumerate()
            .skip(1)
            .find(|(_, i)| {
                !i.no_drop
                    && (is_weapon(i.kind) || i.kind == HOOK)
                    && f64::from(i.size) > self.rules.balance.conduct.heavy * f64::from(hull_w)
            })
            .map(|(i, _)| i)
            .or_else(|| {
                item.filter(|(_, it)| is_weapon(it.kind) || it.kind == HOOK)
                    .map(|(i, _)| i)
            })
            .map(Drop::Item)
    }

    /// Выбросить (в космосе) или продать предмет `i` из снаряжения или артефактов дрона; `lack` — недостача места.
    /// Стопка, у которой `вес − недостача > 0`, — отделяется `lack` единиц новой стопкой.
    fn drone_shed(&mut self, id: ShipId, art: bool, i: usize, space: bool, lack: i32) {
        let trade = self.ships.get(&id).map_or(0, |s| skill_of(self, s, 3));
        let part = {
            let Some(s) = self.ships.get(&id) else {
                return;
            };
            s.gear
                .equipment
                .get(i)
                .filter(|it| {
                    space && !art && crate::countables::is_stack(it.kind) && it.size > lack
                })
                .cloned()
        };
        let part = part.map(|mut whole| {
            let p = self.split_stack(&mut whole, lack);
            (whole, p)
        });
        let Some(s) = self.ships.get_mut(&id) else {
            return;
        };
        let list = if art {
            &mut s.gear.artifacts
        } else {
            &mut s.gear.equipment
        };
        if i >= list.len() {
            return;
        }
        let mut it = match part {
            Some((rest, p)) => {
                list[i] = rest;
                p
            }
            None => list.remove(i),
        };
        it.target = (0, 0);
        if space {
            self.throw_flying(id, crate::ai::overload::gear_item(&it), Some(it));
        } else {
            let money =
                u32::try_from(residual_with(&self.rules.balance.factors, &it, trade)).unwrap_or(0);
            s.ai.money = s.ai.money.saturating_add(money);
        }
    }

    /// Выбросить `n` единиц товара `g` в космос — как при перегрузе корабля ([`crate::ai::overload`]): новая
    /// стопка, цена `Round(средняя стоимость · n)`.
    fn drone_throw_goods(&mut self, id: ShipId, g: usize, n: u32) {
        let number = self.take_item_id();
        let Some(s) = self.ships.get_mut(&id) else {
            return;
        };
        let c = &mut s.ai.cargo[g];
        let n = n.min(c.count);
        let price = crate::death::drop_price(c, n);
        crate::death::take_cargo(c, n);
        s.gear.cargo = s.gear.cargo.saturating_sub(n);
        let item = crate::aidata::AiItem {
            id: number,
            kind: g as u8,
            x: 0.0,
            y: 0.0,
            size: n as i32,
            price: price.max(0),
            count: n as i32,
        };
        self.throw_flying(id, item, None);
    }

    /// Продать `n` единиц товара `g` на рынке места посадки; выручка поступает дрону.
    fn drone_sell_goods(&mut self, id: ShipId, g: usize, n: u32) {
        let Some(d) = self.ships.get(&id) else {
            return;
        };
        let n = n.min(d.ai.cargo[g].count);
        // Место сделки: планета посадки или станция стыковки.
        let level = crate::ai::trade::trade_level(&View::new(self), d);
        let (planet, docked) = (d.planet, d.docked);
        let unit = match (planet, docked) {
            (Some(p), _) => self.planets.get_mut(&p).map(|p| &mut p.econ.market[g]),
            (None, Some(st)) => self
                .ships
                .get_mut(&st)
                .and_then(|x| x.market.as_mut())
                .map(|m| &mut m[g]),
            _ => None,
        }
        .map(|slot| {
            slot.count = slot.count.saturating_add(n as i32);
            crate::ai::trade::sale_price_with(&self.rules.balance.factors, slot, level)
        });
        let (Some(mid), Some(s)) = (unit, self.ships.get_mut(&id)) else {
            return;
        };
        let c = &mut s.ai.cargo[g];
        let n = n.min(c.count);
        if n == 0 {
            return;
        }
        let keep = f64::from(c.count - n) / f64::from(c.count);
        c.paid = (f64::from(c.paid) * keep).round_ties_even() as u32;
        crate::death::take_cargo(c, n);
        s.gear.cargo = s.gear.cargo.saturating_sub(n);
        s.ai.money =
            s.ai.money
                .saturating_add((mid * i64::from(n)).clamp(0, i64::from(u32::MAX)) as u32);
    }
}
