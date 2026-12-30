//! Рука существует только внутри команды экрана.
//! В снимке партии взятое остаётся у владельца. На время кода ссылка
//! доступна через script_items, но сам предмет не входит в ShipItems/ShipArts.
use super::{ARTIFACTS, HULL, Spot};
use crate::model::{ShipId, StoredItem, World};
use mv_core::ml::{HandChange, ShipHand};

#[derive(Debug, Clone)]
pub(crate) struct Held {
    /// Корабль экрана.
    pub ship: ShipId,
    /// Корабль игрока: склад, откуда взято, — его.
    me: ShipId,
    pub hand: ShipHand,
    spot: Option<Spot>,
    stored: Option<Box<StoredItem>>,
}

impl Held {
    /// Чей это товар: запись склада — игрока, трюм — корабля экрана.
    pub(crate) fn goods_owner(&self, store: bool) -> ShipId {
        if store { self.me } else { self.ship }
    }
}

impl World {
    pub(crate) fn with_hand<T>(
        &mut self,
        ship: ShipId,
        requested: ShipHand,
        run: impl FnOnce(&mut World) -> T,
    ) -> T {
        self.with_hand_of(ship, ship, requested, run)
    }

    /// Рука игрока корабля `me` над экраном корабля `ship` (своего, станции, транклюкатора): склад и ответ экрана — его.
    pub(crate) fn with_hand_of<T>(
        &mut self,
        me: ShipId,
        ship: ShipId,
        requested: ShipHand,
        run: impl FnOnce(&mut World) -> T,
    ) -> T {
        let mut held = Held {
            ship,
            me,
            hand: ShipHand::Empty,
            spot: None,
            stored: None,
        };
        match requested {
            ShipHand::Item(id) if id != 0 && !self.ai.script_items.contains_key(&id) => {
                if let Some(spot) = self.find_held(me, ship, id)
                    && !matches!(spot,Spot::Gear(_) if self.item_at(ship,spot).kind==HULL)
                {
                    let it = match spot {
                        Spot::Store(i) => {
                            let row = self.stored_items.remove(i);
                            let it = row.item.clone();
                            held.stored = Some(Box::new(row));
                            it
                        }
                        Spot::Gear(i) => {
                            self.ships.get_mut(&ship).unwrap().gear.equipment.remove(i)
                        }
                        Spot::Art(i) => self.ships.get_mut(&ship).unwrap().gear.artifacts.remove(i),
                    };
                    self.ai.script_items.insert(id, it);
                    held.spot = Some(spot);
                    held.hand = requested;
                }
            }
            ShipHand::Goods { kind, count, store }
                if self
                    .hand_cost(held.goods_owner(store), kind, count, store)
                    .is_some() =>
            {
                held.hand = requested
            }
            _ => {}
        }
        let before = held.hand;
        let saved = self.ui_hand.replace(held);
        let r = run(self);
        let after = self.return_hand();
        self.ui_hand = saved;
        if before != after {
            let replace = match after {
                ShipHand::Item(i) => Some(i),
                _ => None,
            };
            self.script_ui.push((
                me,
                crate::modal::ScriptUi::ShipUpdate(Some(HandChange { before, replace })),
            ));
        }
        r
    }

    /// Возврат идёт в ту же запись. Новому предмету Replace соответствует трюм.
    pub(crate) fn return_hand(&mut self) -> ShipHand {
        let Some(h) = self.ui_hand.as_mut() else {
            return ShipHand::Empty;
        };
        let hand = std::mem::take(&mut h.hand);
        let ShipHand::Item(id) = hand else {
            return hand;
        };
        let Some(it) = self.ai.script_items.remove(&id) else {
            return ShipHand::Empty;
        };
        let ship = h.ship;
        match h.spot.take() {
            Some(Spot::Store(i)) => {
                let mut row = *h.stored.take().unwrap();
                row.item = it;
                self.stored_items
                    .insert(i.min(self.stored_items.len()), row);
            }
            Some(spot) => {
                let Some(s) = self.ships.get_mut(&ship) else {
                    self.ai.script_items.insert(id, it);
                    return ShipHand::Empty;
                };
                let (list, i) = match spot {
                    Spot::Gear(i) => (&mut s.gear.equipment, i),
                    Spot::Art(i) => (&mut s.gear.artifacts, i),
                    _ => unreachable!(),
                };
                list.insert(i.min(list.len()), it);
            }
            None => {
                self.put_in_hold(ship, it);
                self.refresh(ship);
            }
        }
        hand
    }

    pub(crate) fn detach_hand(&mut self, destroy: bool, replace: Option<u32>) {
        let Some(h) = self.ui_hand.as_mut() else {
            return;
        };
        let (ship, me) = (h.ship, h.me);
        let old = std::mem::replace(&mut h.hand, replace.map_or(ShipHand::Empty, ShipHand::Item));
        h.spot = None;
        let store = h.stored.take().is_some();
        match old {
            ShipHand::Item(id) => {
                if let Some(it) = self.ai.script_items.get_mut(&id) {
                    it.installed = false;
                    it.target = (0, 0);
                }
                if destroy && let Some(it) = self.ai.script_items.remove(&id) {
                    self.destroyed_gear(&it);
                }
                if store {
                    self.refresh_storage_pages(me);
                }
            }
            ShipHand::Goods { kind, count, store } => {
                let owner = if store { me } else { ship };
                self.remove_hand_goods(owner, kind, count, store)
            }
            _ => return,
        }
        self.refresh(ship);
    }

    pub(crate) fn hand_move_type(&self, hand: ShipHand) -> i32 {
        match hand {
            ShipHand::Empty => 0,
            ShipHand::Goods { .. } => 1,
            ShipHand::Item(id) => self
                .ai
                .script_items
                .get(&id)
                .map_or(0, |it| if ARTIFACTS.contains(&it.kind) { 3 } else { 2 }),
        }
    }
}
