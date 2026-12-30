use super::Place;
use crate::cmd::Reject;
use crate::model::*;

/// Запись склада: предмет (номер в [`World::stored_items`]) или товар (номер в [`World::storage`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rec {
    Item(usize),
    Goods(usize),
}

impl World {
    pub(crate) fn next_storage_order(&self) -> u64 {
        self.stored_items
            .iter()
            .map(|x| x.order)
            .chain(self.storage.iter().map(|g| g.order))
            .max()
            .map_or(0, |n| n.saturating_add(1))
    }

    /// Записи склада игрока `sid` у места `at` (вид, номер) по порядку общего списка.
    pub fn storage_recs(&self, sid: ShipId, at: (u8, u32)) -> Vec<Rec> {
        let mates = self.store_mates(sid);
        let here =
            |ship: ShipId, kind: u8, place: u32| mates.contains(&ship) && (kind, place) == at;
        let items = self
            .stored_items
            .iter()
            .enumerate()
            .filter(|(_, x)| here(x.ship, x.place_kind, x.place))
            .map(|(i, _)| Rec::Item(i));
        let goods = self
            .storage
            .iter()
            .enumerate()
            .filter(|(_, g)| here(g.ship, g.place_kind, g.place) && g.count > 0)
            .map(|(i, _)| Rec::Goods(i));
        let mut records: Vec<_> = items.chain(goods).collect();
        records.sort_by_key(|&r| match r {
            Rec::Item(i) => self.stored_items[i].order,
            Rec::Goods(i) => self.storage[i].order,
        });
        records
    }

    pub(crate) fn sort_storage_cells(
        &mut self,
        sid: ShipId,
        key: mv_core::ml::StorageSort,
    ) -> Result<(), Reject> {
        use mv_core::ml::StorageSort;
        let here = self.place_key(sid)?;
        let mut rows: Vec<_> = self
            .storage_recs(sid, here)
            .into_iter()
            .enumerate()
            .collect();
        // Номер в исходном списке разрешает равенство при обмене через третью запись.
        crate::newgame_start::exchange_sort_by_key(&mut rows, |&(index, rec)| {
            let (kind, size, price, item) = match rec {
                Rec::Goods(i) => {
                    let g = &self.storage[i];
                    (g.kind, g.count, i64::from(g.price), None)
                }
                Rec::Item(i) => {
                    let it = &self.stored_items[i].item;
                    (it.kind, it.size, i64::from(it.price), Some(it))
                }
            };
            let by_type = (key == StorageSort::Type).then(|| {
                let group = match kind {
                    0..=7 => 0,
                    crate::speed::HULL..=crate::speed::WEAPON_LAST => 1,
                    8..=41 => 2,
                    _ => 3,
                };
                let tier = item
                    .filter(|_| kind == crate::item_look::MODULE)
                    .and_then(|it| it.mm)
                    .and_then(|m| usize::try_from(m.index - 1).ok())
                    .and_then(|i| self.rules.shop.modules.get(i))
                    .map_or(3, |m| crate::item_look::module_tier(m.priority));
                (group, kind, tier, item.map(|it| self.item_name(it)))
            });
            (
                by_type,
                (key != StorageSort::Money).then_some(size),
                price,
                index,
            )
        });
        for (cell, (_, rec)) in rows.into_iter().enumerate() {
            self.set_rec_cell(rec, cell as i32);
        }
        Ok(())
    }

    fn rec_cell(&self, r: Rec) -> i32 {
        match r {
            Rec::Item(i) => self.stored_items[i].cell,
            Rec::Goods(i) => self.storage[i].cell,
        }
    }

    fn set_rec_cell(&mut self, r: Rec, c: i32) {
        match r {
            Rec::Item(i) => self.stored_items[i].cell = c,
            Rec::Goods(i) => self.storage[i].cell = c,
        }
    }

    pub(crate) fn storage_all(&self, sid: ShipId) -> Vec<Rec> {
        let mates = self.store_mates(sid);
        self.storage_where(|ship| mates.contains(&ship))
    }

    /// Записи складов кораблей `of` по порядку общего списка.
    pub(crate) fn storage_where(&self, of: impl Fn(ShipId) -> bool) -> Vec<Rec> {
        let items = (self.stored_items.iter().enumerate())
            .filter(|(_, x)| of(x.ship))
            .map(|(i, x)| (x.order, Rec::Item(i)));
        let goods = (self.storage.iter().enumerate())
            .filter(|(_, g)| of(g.ship) && g.count > 0)
            .map(|(i, g)| (g.order, Rec::Goods(i)));
        let mut records: Vec<_> = items.chain(goods).collect();
        records.sort_by_key(|r| r.0);
        records.into_iter().map(|r| r.1).collect()
    }

    /// Номера ячеек записей склада места после починки повторов, по порядку
    /// [`World::storage_recs`]: первая запись с номером его держит, следующая с тем же — наименьший номер, не занятый
    /// никакой записью места. Мир не меняется.
    pub fn storage_cells(&self, sid: ShipId, at: (u8, u32)) -> Vec<(Rec, i32)> {
        let recs = self.storage_recs(sid, at);
        let mut busy: std::collections::BTreeSet<i32> =
            recs.iter().map(|&r| self.rec_cell(r).max(0)).collect();
        let mut seen = std::collections::BTreeSet::new();
        recs.into_iter()
            .map(|r| {
                let c = self.rec_cell(r).max(0);
                if seen.insert(c) {
                    (r, c)
                } else {
                    let free = (0..).find(|x| !busy.contains(x)).unwrap_or(0);
                    busy.insert(free);
                    seen.insert(free);
                    (r, free)
                }
            })
            .collect()
    }

    /// Починить повторные номера ячеек склада места.
    fn fix_storage_cells(&mut self, sid: ShipId, at: (u8, u32)) {
        for (r, c) in self.storage_cells(sid, at) {
            self.set_rec_cell(r, c);
        }
    }

    /// Сжать номера ячеек после смены режима склада: у каждой доли склада (личный склад —
    /// корабль партии, общий — вся партия, прочие корабли — свои) в каждом месте записи после починки повторов
    /// по порядку номеров получают 0…k−1 — без дыр от записей, ушедших в чужую долю.
    pub(crate) fn compact_storage_cells(&mut self) {
        let places: Vec<(ShipId, u8, u32)> = self
            .stored_items
            .iter()
            .map(|x| (x.ship, x.place_kind, x.place))
            .chain(
                self.storage
                    .iter()
                    .filter(|g| g.count > 0)
                    .map(|g| (g.ship, g.place_kind, g.place)),
            )
            .collect();
        // Доля — по наименьшему кораблю из тех, чьи записи видит владелец ([`World::store_mates`]).
        let mut rep = std::collections::BTreeMap::new();
        let mut groups = std::collections::BTreeSet::new();
        for (ship, kind, place) in places {
            let r = *rep
                .entry(ship)
                .or_insert_with(|| self.store_mates(ship).into_iter().min().unwrap_or(ship));
            groups.insert((r, kind, place));
        }
        for (r, kind, place) in groups {
            let mut cells = self.storage_cells(r, (kind, place));
            cells.sort_by_key(|&(_, c)| c);
            for (n, (rec, _)) in cells.into_iter().enumerate() {
                self.set_rec_cell(rec, n as i32);
            }
        }
    }

    /// Запись `moved` склада места — в ячейку `s`: вставка со сдвигом и хвост.
    fn cell_insert(&mut self, sid: ShipId, at: (u8, u32), moved: Rec, s: i32) {
        let s = s.clamp(0, 10_000);
        let others: Vec<Rec> = self
            .storage_recs(sid, at)
            .into_iter()
            .filter(|&r| r != moved)
            .collect();
        if others.iter().any(|&r| self.rec_cell(r) == s) {
            for &r in &others {
                let c = self.rec_cell(r);
                if c >= s {
                    self.set_rec_cell(r, c.saturating_add(1));
                }
            }
        }
        self.set_rec_cell(moved, s);
        self.close_cell(sid, at, s.saturating_add(1));
    }

    /// Ячейка `s` склада места пуста — номера после неё на −1.
    fn close_cell(&mut self, sid: ShipId, at: (u8, u32), s: i32) {
        let all = self.storage_recs(sid, at);
        if all.iter().any(|&r| self.rec_cell(r) == s) {
            return;
        }
        for r in all {
            let c = self.rec_cell(r);
            if c > s {
                self.set_rec_cell(r, c - 1);
            }
        }
    }

    /// После правой кнопки по складу: опустевшая ячейка `cell` закрывается сдвигом.
    pub(crate) fn store_shift(&mut self, sid: ShipId, cell: i32) -> Result<(), Reject> {
        let at = self.place_key(sid)?;
        self.fix_storage_cells(sid, at);
        self.close_cell(sid, at, cell.clamp(0, 10_000));
        Ok(())
    }

    /// Правая кнопка по предмету склада: `id` — на место `slot` корабля экрана `hold`; прежний предмет места — на
    /// склад, в ячейку взятого. На склад его не положить (запрет выброса) — он в трюме, как снятый заменой.
    pub(crate) fn place_stored(
        &mut self,
        sid: ShipId,
        hold: ShipId,
        id: u32,
        slot: u8,
    ) -> Result<(), Reject> {
        let at = self.place_key(sid)?;
        self.fix_storage_cells(sid, at);
        let row = (self.storage_recs(sid, at).into_iter())
            .find_map(|r| match r {
                Rec::Item(i) if self.stored_items[i].item.id == id => Some(&self.stored_items[i]),
                _ => None,
            })
            .ok_or(Reject::NoItem)?;
        let (kind, cell) = (row.item.kind, row.cell);
        let single = (43..=49).contains(&kind);
        let art = super::ARTIFACTS.contains(&kind);
        let g = &self.ships.get(&hold).ok_or(Reject::NoPlayer)?.gear;
        let list = if art { &g.artifacts } else { &g.equipment };
        let old = (list.iter().filter(|i| i.installed))
            .find(|i| {
                if single {
                    i.kind == kind
                } else {
                    (art || super::is_weapon(i.kind)) && i.cell & super::PLACE == slot
                }
            })
            .map(|i| i.id);
        if hold == sid {
            self.place(sid, id, slot)?;
        } else {
            self.st_place(sid, hold, id, slot)?;
        }
        if let Some(old) = old {
            // Код событий мог его убрать, запрет выброса на склад не пускает: место уже занято новым, отказа нет.
            let _ = self.store_at(sid, hold, old, cell);
        }
        Ok(())
    }

    fn place_key(&self, sid: ShipId) -> Result<(u8, u32), Reject> {
        self.service_place(sid).map(|p: Place| (p.kind, p.id))
    }

    /// Предмет `id` — с корабля экрана `hold` (свой, станция, транклюкатор; как «на склад») или с этого же склада — в ячейку
    /// `cell` склада игрока `sid` в его месте.
    pub(crate) fn store_at(
        &mut self,
        sid: ShipId,
        hold: ShipId,
        id: u32,
        cell: i32,
    ) -> Result<(), Reject> {
        self.store_part_at(sid, hold, id, cell, true)
    }

    /// То же; `renew` — стопка ещё не отделена: новая запись — делением ([`World::renew_stack`]).
    pub(super) fn store_part_at(
        &mut self,
        sid: ShipId,
        hold: ShipId,
        id: u32,
        cell: i32,
        renew: bool,
    ) -> Result<(), Reject> {
        let at = self.place_key(sid)?;
        self.fix_storage_cells(sid, at);
        let on_store = |w: &World, id: u32| {
            let mates = w.store_mates(sid);
            w.stored_items.iter().position(|x| {
                mates.contains(&x.ship) && (x.place_kind, x.place) == at && x.item.id == id
            })
        };
        let idx = match on_store(self, id) {
            Some(i) if !crate::countables::is_stack(self.stored_items[i].item.kind) => i,
            at_store => {
                // Стопка могла слиться с записью склада — в ячейку переезжает та запись.
                let rid = if let Some(i) = at_store {
                    let row = self.stored_items.remove(i);
                    let owner = row.ship;
                    let (item, old) = self.renew_stack(row.item);
                    let new = item.id;
                    let place = Place {
                        kind: at.0,
                        id: at.1,
                    };
                    let rid = self.store(sid, place, item);
                    // Переложенная на общем складе вещь остаётся у того, кто её сдал; слитая — у хозяина записи.
                    if rid == new
                        && let Some(k) = on_store(self, rid)
                    {
                        self.stored_items[k].ship = owner;
                    }
                    if let Some(old) = old {
                        self.destroyed_gear(&old);
                    }
                    rid
                } else if hold == sid {
                    self.put_to_storage_rec(sid, id, renew)?
                } else {
                    self.st_to_storage(sid, hold, id, renew)?
                };
                on_store(self, rid).ok_or(Reject::NoItem)?
            }
        };
        self.cell_insert(sid, at, Rec::Item(idx), cell);
        // В ячейку склада кладут только из руки: у дрона внутри транклюкатора хозяина больше нет.
        if let Some(i) = on_store(self, id) {
            let item = self.stored_items[i].item.clone();
            self.packed_master(&item, 0);
        }
        Ok(())
    }

    /// Товар `kind` из трюма корабля экрана `hold` — `count` штук — в ячейку `cell` склада места игрока `sid` (слитая запись
    /// переезжает в `cell`).
    pub(crate) fn goods_store_at(
        &mut self,
        sid: ShipId,
        hold: ShipId,
        kind: u8,
        count: u32,
        cell: i32,
    ) -> Result<(), Reject> {
        let at = self.place_key(sid)?;
        self.fix_storage_cells(sid, at);
        self.goods_to_storage_from(sid, hold, kind, count)?;
        self.stored_goods_at(sid, kind, cell)
    }

    /// Запись товара `kind` склада места (первая этого вида) — в ячейку `cell`.
    pub(crate) fn stored_goods_at(
        &mut self,
        sid: ShipId,
        kind: u8,
        cell: i32,
    ) -> Result<(), Reject> {
        let at = self.place_key(sid)?;
        self.fix_storage_cells(sid, at);
        let mates = self.store_mates(sid);
        let idx = self
            .storage
            .iter()
            .position(|g| {
                mates.contains(&g.ship)
                    && (g.place_kind, g.place) == at
                    && g.kind == kind
                    && g.count > 0
            })
            .ok_or(Reject::NoGoods)?;
        self.cell_insert(sid, at, Rec::Goods(idx), cell);
        Ok(())
    }
}
