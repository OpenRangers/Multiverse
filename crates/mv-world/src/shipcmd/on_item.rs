use super::Spot;
use super::implant::MODULE as MODULE_KIND;
use crate::cmd::Reject;
use crate::modal::ScriptUi;
use crate::model::*;
use crate::scripts::REF_ITEM;
use crate::scripts::events::{Fire, ON_ANOTHER_GOODS, ON_ANOTHER_ITEM};
use crate::speed::HULL;
use mv_core::ml::{HandChange, ShipHand};
use mv_script::Value;

/// Куда отпущен предмет: надетое снаряжение, надетый артефакт, трюм, корпус.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Onto {
    Slot,
    ArtSlot,
    Hold,
    Hull,
}

fn iref(id: u32) -> Value {
    Value::Dword(REF_ITEM | id)
}

impl World {
    /// Предмет `hand` отпущен на предмет `target` корабля экрана `sid`. Свои действия — микромодуль на годный
    /// предмет (вживление) и предмет, совместимый с местом надетого (постановка), — без события. Иначе цепочка 19 → 20
    /// с 0: 1 или 3 — предмет в руке уничтожен; 2 — ничего; иное — в слотах ничего, в трюме — предмет в трюм, на
    /// корпусе — корпус со склада ставится, прочее — в трюм.
    pub(crate) fn item_on_item(
        &mut self,
        sid: ShipId,
        hand: u32,
        target: u32,
    ) -> Result<(), Reject> {
        self.item_onto(sid, sid, hand, target, false)
    }

    /// «Отмена» вопроса о переливе или вживлении над предметом трюма `target`: события 19 и
    /// 20, и если они действие не отменили — предмет `hand` в трюм. Цель не в трюме — ничего. `me` — корабль игрока, `sid`
    /// — корабль экрана.
    pub(crate) fn hold_put(
        &mut self,
        me: ShipId,
        sid: ShipId,
        hand: u32,
        target: u32,
    ) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if !(s.gear.equipment.iter().chain(&s.gear.artifacts))
            .any(|i| i.id == target && !i.installed && i.kind != HULL)
        {
            return Err(Reject::NoTarget);
        }
        self.item_onto(me, sid, hand, target, true)
    }

    /// `me` — корабль игрока: его склад и место; `sid` — корабль экрана: свой, станция или свой транклюкатор. `plain` —
    /// без перелива и вживления (игрок от них отказался).
    pub(super) fn item_onto(
        &mut self,
        me: ShipId,
        sid: ShipId,
        hand: u32,
        target: u32,
        plain: bool,
    ) -> Result<(), Reject> {
        let hspot = self.find_held(me, sid, hand).ok_or(Reject::NoItem)?;
        let tspot = self
            .find(sid, target, None)
            .filter(|s| !matches!(s, Spot::Store(_)))
            .ok_or(Reject::NoTarget)?;
        if hand == target {
            return Err(Reject::NoTarget);
        }
        let (h, t) = (
            self.item_at(sid, hspot).clone(),
            self.item_at(sid, tspot).clone(),
        );
        let onto = if t.kind == HULL {
            Onto::Hull
        } else if t.installed && matches!(tspot, Spot::Art(_)) {
            Onto::ArtSlot
        } else if t.installed {
            Onto::Slot
        } else {
            Onto::Hold
        };
        // Над трюмом в гипере и перед боем аркады событий и вживления нет:
        // предмет просто ложится в трюм. Перелив и слияние в трюме идут как всегда — его ячейки гипер не проверяют.
        let quiet =
            onto == Onto::Hold && (self.either_in_hyper(me, sid) || self.module_waits(me, sid));
        // Место снаряжения в гипере и перед боем аркады — отказ раньше всего прочего: перелива, вживления, установки и
        // событий 19 и 20; снимает его правило партии.
        if onto == Onto::Slot && self.module_slots_locked(me, sid) {
            return Err(Reject::InHyper);
        }
        // Корпус с запретом выброса не заменить, и событий нет.
        if onto == Onto::Hull && h.kind == HULL && t.no_drop {
            return Err(Reject::NoSlot);
        }
        // Стопка на годную стопку трюма — слияние: рука
        // уничтожена (событие 40), событий 19 и 20 нет.
        use super::refill::CISTERN;
        use crate::speed::TANK;
        if !plain
            && matches!(h.kind, TANK | CISTERN)
            && matches!(t.kind, TANK | CISTERN)
            && (onto == Onto::Hold || (h.kind == CISTERN && t.kind == TANK))
            && let Spot::Gear(dst) = tspot
        {
            let amount = h.fuel.min(u32::from(t.cap).saturating_sub(t.fuel));
            if amount > 0 {
                // Надетый бак — место схемы: в гипере и в бою аркады отказ без правила партии.
                if h.installed && matches!(hspot, Spot::Gear(_)) || onto == Onto::Slot {
                    self.gear_slots_free(me, sid)?;
                }
                let list = &mut self
                    .ships
                    .get_mut(&sid)
                    .ok_or(Reject::NoPlayer)?
                    .gear
                    .equipment;
                match hspot {
                    Spot::Gear(src) => list[src].fuel -= amount,
                    Spot::Store(src) => self.stored_items[src].item.fuel -= amount,
                    Spot::Art(_) => return Err(Reject::NoItem),
                }
                list[dst].fuel += amount;
                self.refresh_without_slots(sid);
                return Ok(());
            }
        }
        if onto == Onto::Hold && crate::countables::can_merge(&t, &h) {
            let unit = self.unit_size(&h);
            let taken = self.take(sid, hspot);
            if let Some(Spot::Gear(i)) = self.find(sid, target, None)
                && let Some(s) = self.ships.get_mut(&sid)
            {
                crate::countables::merge(&mut s.gear.equipment[i], &taken, unit);
            }
            self.destroyed_gear(&taken);
            self.refresh(sid);
            return Ok(());
        }
        if h.kind == MODULE_KIND && matches!(onto, Onto::Slot | Onto::Hold | Onto::Hull) {
            if !plain && !quiet && self.module_fits(&h, &t) {
                return self.implant(me, sid, hand, target);
            }
        } else if onto == Onto::Slot && self.same_slot(&h, &t) {
            let slot = t.cell & 0x7F;
            return if me == sid {
                self.place(sid, hand, slot)
            } else {
                self.st_place(me, sid, hand, slot)
            };
        }
        // Рука взята со схемы (свой корпус из списка не вынимается — он не снят): что не снимается, отказывает сразу.
        let worn = h.installed && h.kind != HULL && !matches!(hspot, Spot::Store(_));
        if worn && me != sid {
            self.st_fixed(sid, &h)?;
        } else if worn && matches!(hspot, Spot::Gear(_)) {
            self.gear_slots_free(me, sid)?;
        }
        if worn {
            // Взят с места: 45, затем пересчёт.
            let left = self.taken_off(sid, hspot);
            self.refresh(sid);
            if left.is_none() {
                return Ok(());
            }
        }
        // Цепочка с 0: 19 у предмета в руке (П, Д), затем 20 у цели (П, Д; у корпуса — без Д).
        let r = self.with_hand_of(me, sid, ShipHand::Item(hand), |w| {
            if quiet {
                return 0;
            }
            let f = Fire::new(ON_ANOTHER_ITEM, iref(target), Value::Dword(0), 0);
            let r = w.item_event((h.kind, &h.name, hand), sid, f, false);
            let f = Fire::new(ON_ANOTHER_ITEM + 1, iref(hand), Value::Dword(0), r);
            if onto == Onto::Hull {
                w.link_event(target, sid, f)
            } else {
                w.item_event((t.kind, &t.name, target), sid, f, false)
            }
        });
        let Some(hspot) = self.find_held(me, sid, hand) else {
            return Ok(());
        };
        if matches!(onto, Onto::Hold | Onto::Hull) && (1..=3).contains(&r) {
            let change = HandChange {
                before: ShipHand::Item(hand),
                replace: (r == 2).then_some(hand),
            };
            self.script_ui
                .push((me, ScriptUi::ShipUpdate(Some(change))));
        }
        let done = match r {
            1 | 3 => {
                // Уничтожен — 40, затем пересчёт.
                let it = self.take(sid, hspot);
                self.destroyed_gear(&it);
                self.refresh(sid);
                if matches!(hspot, Spot::Store(_)) {
                    self.refresh_storage_pages(me);
                }
                return Ok(());
            }
            _ if r == 2 || matches!(onto, Onto::Slot | Onto::ArtSlot) => {
                self.refresh_without_slots(sid);
                return Ok(());
            }
            _ => match (onto, hspot) {
                // Корпус у станции и транклюкатора не заменяется никогда — молча.
                (Onto::Hull, Spot::Store(_)) if me != sid && h.kind == HULL => return Ok(()),
                (_, Spot::Store(_)) if me != sid => self.st_from_storage(me, sid, hand),
                // В трюм — в конец списка; снятый со схемы — с пересчётом.
                (_, Spot::Gear(_) | Spot::Art(_)) => {
                    let r = self.hand_back(sid, hand, None);
                    if worn {
                        self.refresh(sid);
                    }
                    r
                }
                // Замена корпуса перестраивает экран — список склада сразу отсортирован.
                (Onto::Hull, Spot::Store(_)) if h.kind == HULL => {
                    self.swap_hull(sid, hand)?;
                    self.rebuild_storage(sid);
                    Ok(())
                }
                _ => self.take_from_storage(sid, hand),
            },
        };
        // Транклюкатор из руки в ячейку трюма — хозяин его дрона игрок, чей бы трюм ни был открыт.
        if done.is_ok() && onto == Onto::Hold {
            self.packed_master(&h, me);
        }
        if done.is_ok() {
            self.ship_form_rebuilt(me, sid);
        }
        done
    }

    /// Предмет `h` ставится на место надетого `t` (тот же вид снаряжения, орудие на орудие).
    fn same_slot(&self, h: &GearItem, t: &GearItem) -> bool {
        let weapon = super::is_weapon;
        !crate::shipcmd::ARTIFACTS.contains(&h.kind)
            && (43..=crate::speed::WEAPON_LAST).contains(&h.kind)
            && (h.kind == t.kind || (weapon(h.kind) && weapon(t.kind)))
    }

    /// Товар вида `kind` из трюма — `count` штук — отпущен на предмет `target` корабля экрана `sid`: код одной
    /// цели (надетое снаряжение и корпус — П; артефакт и трюм — П, если есть привязка, иначе Д), объект 1 — номер
    /// товара, объект 2 — число. Итог ≠ 0 — из трюма уходит `min(count, |итог|)` единиц, суммы — пропорционально.
    ///
    /// Товар со склада места:
    /// склад «открыт», рука — запись склада. На предмет трюма `count` — число из окна; итог 0 — эти `count` штук в трюм
    /// как обычно; в слоте, на надетом артефакте и на корпусе — весь товар руки, итог 0 — товар остаётся на складе.
    /// Итог ≠ 0 — `min(count, |итог|)` штук списываются со склада, в трюм ничего не кладётся.
    ///
    /// `me` — корабль игрока, склад — его; `sid` — корабль экрана (и события): свой, станция, транклюкатор.
    ///
    /// Экран после события: место схемы — перестройка
    /// при итоге ≥ 0, трюм — только при 0 (её даёт укладка), корпус — никогда; итог < 0 закрывает экран; код с
    /// `UpdateFormShip()` перестраивает экран всегда. В гипере и перед боем аркады место схемы — отказ без события.
    pub(crate) fn goods_on_item(
        &mut self,
        me: ShipId,
        sid: ShipId,
        kind: u8,
        count: u32,
        target: u32,
        store: bool,
    ) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let have = if store {
            self.stored_goods_have(me, kind)?
        } else {
            s.ai.cargo.get(usize::from(kind)).map_or(0, |c| c.count)
        };
        let count = count.min(have);
        if count == 0 {
            return Err(Reject::NoGoods);
        }
        let tspot = self
            .find(sid, target, None)
            .filter(|s| !matches!(s, Spot::Store(_)))
            .ok_or(Reject::NoTarget)?;
        let t = self.item_at(sid, tspot).clone();
        let slot = t.installed && t.kind != HULL && matches!(tspot, Spot::Gear(_));
        if slot && self.module_slots_locked(me, sid) {
            return Err(Reject::InHyper);
        }
        let link_only = t.kind == HULL || slot;
        let told = self.script_ui.len();
        let f = Fire::new(
            ON_ANOTHER_GOODS,
            Value::Int(i32::from(kind)),
            Value::Int(i32::try_from(count).unwrap_or(i32::MAX)),
            0,
        );
        let (r, consumed) = self.with_hand_of(
            me,
            sid,
            mv_core::ml::ShipHand::Goods { kind, count, store },
            |w| {
                let r = if link_only || w.link_act_code(target).is_some() {
                    w.link_event(target, sid, f)
                } else {
                    w.data_event((t.kind, &t.name, target), sid, f)
                };
                (
                    r,
                    w.ui_hand
                        .as_ref()
                        .is_none_or(|h| h.hand == mv_core::ml::ShipHand::Empty),
                )
            },
        );
        // `UpdateFormShip()` прервал код: итог — заданный до вызова, экран строится заново вместо «нет» и «закрывается».
        let updated = (self.script_ui.iter().skip(told))
            .any(|(to, e)| *to == me && matches!(e, ScriptUi::ShipUpdate(None)));
        let hold = !t.installed && t.kind != HULL;
        let used = count.min(r.unsigned_abs());
        let laid = !consumed && r == 0 && hold;
        if consumed {
            // Руку забрал сам код — списывать нечего.
        } else if laid && store {
            self.goods_from_storage_to(me, sid, kind, count)?;
        } else if r != 0 && store {
            self.take_stored_goods(me, kind, used)?;
        } else if r != 0 {
            self.spend_cargo(sid, kind, used)?;
        }
        let again = updated || (r == 0 && hold) || (r >= 0 && slot);
        if again {
            self.ship_form_rebuilt(me, sid);
        }
        let hand = if consumed {
            mv_core::ml::ShipHand::Empty
        } else {
            mv_core::ml::ShipHand::Goods { kind, count, store }
        };
        // Закрытый экран об остатке не спросит: рука возвращается сама.
        let left = if laid || consumed { 0 } else { have - used };
        self.script_ui.push(if r < 0 && !updated {
            (me, ScriptUi::ShipClose)
        } else {
            let e = ScriptUi::GoodsUsed {
                hand,
                left,
                laid,
                again,
            };
            (me, e)
        });
        Ok(())
    }

    /// Из трюма корабля `sid` израсходовано до `n` единиц товара `kind`: суммы — в доле остатка.
    fn spend_cargo(&mut self, sid: ShipId, kind: u8, n: u32) -> Result<(), Reject> {
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        let c = &mut s.ai.cargo[usize::from(kind)];
        let n = n.min(c.count);
        let keep = f64::from(c.count - n) / f64::from(c.count.max(1));
        c.cost = (f64::from(c.cost) * keep).round_ties_even() as i32;
        c.count -= n;
        s.gear.cargo = s.gear.cargo.saturating_sub(n);
        self.refresh(sid);
        Ok(())
    }
}
