//! Часть стопки из руки: окна количества `ThrowItem` (выбросить),
//! `SellItem` (продать), `FromStorageItem` (со склада в трюм), `StorageItem` (из трюма в ячейку склада). От стопки
//! отделяется `count` единиц, и с частью делается то же, что с целым предметом: выброс через шлюз, продажа, перенос в трюм, на склад в
//! ячейку со вставкой. `count` ≥ числа — действие со всей стопкой: продажа и перенос в трюм — та же запись, а на склад
//! (всегда) и в шлюз (стопка больше одной единицы) — новая, полученная делением; старая уничтожена (событие 40). Остаток
//! стопки остаётся, где был: в своей ячейке склада или трюма.
//!
//! Со склада в трюм: предел — вся стопка, места не хватает — перегруз; отказ — только одной
//! единице при месте ≤ 0. На годную стопку под рукой (`StackOp::FromStorageOnto`) — слияние с ней одной. Иначе часть
//! встаёт в конец трюма и вбирает все прочие годные не надетые стопки, а вся стопка — отдельно, без слияния; на негодном
//! предмете — после событий 19 и 20.
//!
//! Проверки действия (запрет выброса, место услуг, отношение планеты) — до деления: отказ стопку не трогает.

use super::Spot;
use crate::cmd::{Reject, StackOp};
use crate::countables::{can_merge, is_stack, merge};
use crate::model::*;

impl World {
    /// `me` — корабль игрока: его склад и деньги; `sid` — корабль экрана (свой, станция, транклюкатор): его трюм.
    pub(crate) fn stack_part(
        &mut self,
        me: ShipId,
        sid: ShipId,
        id: u32,
        count: u32,
        op: StackOp,
    ) -> Result<(), Reject> {
        if op != StackOp::Drop {
            self.service_place(me)?;
        }
        let spot = self.find_held(me, sid, id).ok_or(Reject::NoItem)?;
        let it = self.item_at(sid, spot);
        if !is_stack(it.kind) || it.installed {
            return Err(Reject::NoItem);
        }
        let ok_spot = match op {
            StackOp::FromStorage | StackOp::FromStorageOnto(_) => matches!(spot, Spot::Store(_)),
            StackOp::ToStorageAt(_) => matches!(spot, Spot::Gear(_)),
            // Откуда бы стопка ни взята — трюм или склад.
            StackOp::Drop | StackOp::Sell => true,
        };
        if !ok_spot {
            return Err(Reject::NoItem);
        }
        if matches!(op, StackOp::Drop | StackOp::Sell | StackOp::ToStorageAt(_)) && it.no_drop {
            return Err(Reject::NoDrop);
        }
        if op == StackOp::Sell {
            if !self.sale_slot(it) {
                return Err(Reject::NoDrop);
            }
            self.bad_relation(me)?;
        }
        if op == StackOp::Drop {
            self.gate(me)?;
        }
        let n = i32::try_from(count).unwrap_or(i32::MAX);
        if n <= 0 {
            return Err(Reject::NoItem);
        }
        if matches!(op, StackOp::FromStorage | StackOp::FromStorageOnto(_))
            && it.stack_n() <= 1
            && crate::ai::items::free_space(&self.ships[&sid]) <= 0
        {
            return Err(Reject::NoSpace);
        }
        let whole = n >= it.stack_n();
        // В шлюз и вся стопка уходит новой записью; одна единица — той же.
        let renew = op == StackOp::Drop && it.stack_n() > 1;
        // Событие 34 — только у стопки из одной штуки, выброшенной целиком.
        let quiet = !whole || it.stack_n() > 1;
        let mut spent = None;
        let part_id = if whole && !renew {
            id
        } else {
            let mut a = it.clone();
            let b = self.split_stack(&mut a, n);
            let bid = b.id;
            match spot {
                Spot::Gear(i) if whole => {
                    if let Some(s) = self.ships.get_mut(&sid) {
                        s.gear.equipment.remove(i);
                        s.gear.equipment.push(b);
                    }
                    spent = Some(a);
                }
                Spot::Gear(i) => {
                    if let Some(s) = self.ships.get_mut(&sid) {
                        s.gear.equipment[i] = a;
                        s.gear.equipment.push(b);
                    }
                }
                Spot::Art(i) => {
                    if let Some(s) = self.ships.get_mut(&sid) {
                        s.gear.artifacts[i] = a;
                        s.gear.artifacts.push(b);
                    }
                }
                Spot::Store(i) if whole => {
                    self.stored_items[i].item = b;
                    spent = Some(a);
                }
                Spot::Store(i) => {
                    let mut rec = self.stored_items[i].clone();
                    self.stored_items[i].item = a;
                    rec.item = b;
                    rec.order = self.next_storage_order();
                    self.stored_items.push(rec);
                }
            }
            bid
        };
        let done = match op {
            StackOp::Drop if me != sid => self.st_drop(me, sid, part_id),
            StackOp::Drop => self.drop_item(sid, part_id, quiet),
            StackOp::Sell if me != sid => self.st_sell_held(me, sid, part_id),
            StackOp::Sell => self.sell_any(sid, part_id, false),
            StackOp::FromStorage => self.storage_part_to_end(me, sid, part_id, !whole),
            StackOp::FromStorageOnto(onto) => {
                self.storage_part_onto(me, sid, part_id, onto, !whole)
            }
            StackOp::ToStorageAt(cell) => self.store_part_at(me, sid, part_id, cell, whole),
        };
        if let Some(a) = spent {
            self.destroyed_gear(&a);
        }
        done
    }

    /// Стопка на склад из руки — всегда новой записью: деление на всё число. Вторая — прежняя
    /// запись без единиц: её уничтожает вызывающий, когда новая легла. Не стопка — как есть.
    pub(crate) fn renew_stack(&mut self, mut it: GearItem) -> (GearItem, Option<GearItem>) {
        if !is_stack(it.kind) {
            return (it, None);
        }
        let all = it.stack_n();
        let new = self.split_stack(&mut it, all);
        (new, Some(it))
    }

    /// Стопка или часть `part` со склада — на предмет трюма `onto`: годен — слияние (взятое уничтожено, событие 40);
    /// иначе часть (`split`) — в конец трюма, а вся стопка — как снаряжение: события 19 и 20, затем в конец трюма. О
    /// перестройке экрана сообщает мир ([`World::ship_form_rebuilt`]): при слиянии и итоге событий 1…3 её нет.
    fn storage_part_onto(
        &mut self,
        me: ShipId,
        sid: ShipId,
        part: u32,
        onto: u32,
        split: bool,
    ) -> Result<(), Reject> {
        let Some(Spot::Store(si)) = self.find_held(me, sid, part) else {
            return Err(Reject::NoItem);
        };
        let good = match self.find(sid, onto, None) {
            Some(Spot::Gear(gi)) => {
                let target = &self.ships[&sid].gear.equipment[gi];
                !target.installed && can_merge(target, &self.stored_items[si].item)
            }
            _ => false,
        };
        if !good {
            if !split {
                match self.hold_put(me, sid, part, onto) {
                    Err(Reject::NoTarget) => {}
                    r => return r,
                }
            }
            self.storage_part_to_end(me, sid, part, split)?;
            self.ship_form_rebuilt(me, sid);
            return Ok(());
        }
        let taken = self.take(sid, Spot::Store(si));
        let unit = self.unit_size(&taken);
        if let Some(Spot::Gear(i)) = self.find(sid, onto, None)
            && let Some(s) = self.ships.get_mut(&sid)
        {
            merge(&mut s.gear.equipment[i], &taken, unit);
        }
        self.destroyed_gear(&taken);
        self.refresh(sid);
        Ok(())
    }

    /// Стопка `part` со склада — в конец трюма. Отделённая часть (`absorb`) вбирает все прочие годные
    /// не надетые стопки трюма по порядку его ячеек: номер — её, поглощённые уничтожены (событие 40).
    fn storage_part_to_end(
        &mut self,
        me: ShipId,
        sid: ShipId,
        part: u32,
        absorb: bool,
    ) -> Result<(), Reject> {
        let Some(spot @ Spot::Store(_)) = self.find_held(me, sid, part) else {
            return Err(Reject::NoItem);
        };
        let mut it = self.take(sid, spot);
        it.installed = false;
        let unit = self.unit_size(&it);
        let mut gone = Vec::new();
        if let Some(s) = self.ships.get_mut(&sid) {
            if absorb {
                let cell = |id: u32| (s.ai.hold.iter()).position(|c| c.0 == 2 && c.2 == id);
                let mut same: Vec<(usize, u32)> = (s.gear.equipment.iter())
                    .filter(|x| !x.installed && can_merge(&it, x))
                    .map(|x| (cell(x.id).unwrap_or(usize::MAX), x.id))
                    .collect();
                same.sort_by_key(|x| x.0);
                for (_, id) in same {
                    if let Some(i) = s.gear.equipment.iter().position(|x| x.id == id) {
                        let x = s.gear.equipment.remove(i);
                        merge(&mut it, &x, unit);
                        gone.push(x);
                    }
                }
            }
            s.gear.equipment.push(it);
        }
        self.refresh(sid);
        for x in &gone {
            self.destroyed_gear(x);
        }
        Ok(())
    }
}
