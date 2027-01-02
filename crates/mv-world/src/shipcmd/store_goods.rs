//! Товар на складе игрока: команды экрана корабля «товар на склад места» и «товар со склада в трюм».
//!
//! - **На склад** `n` штук вида из трюма (не больше, чем есть): цена партии — доля второго числа записи трюма, «суммы
//!   стоимости»: вся пачка — вся сумма, часть — `Round(n / Q · сумма)`; сумма трюма уменьшается на столько же,
//!   «куплено» и «сумма покупки» не меняются. Партия сливается с **первой** записью этого вида на складе места
//!   (количество и цена складываются), иначе — новая запись в первой свободной ячейке. Во **второй** — только сдача груза
//!   транклюкатором и
//!   возврат товара из руки в занятую ячейку; взятый в руку товар у нас остаётся в своей записи, второго случая нет.
//! - **Со склада** `n` штук (не больше записи): в трюм `n`, сумма стоимости трюма += `Round(n / количество · цена)`;
//!   запись уменьшается на то же, пустая удаляется. Место трюма не проверяется — перегруз возможен.
//! - Место — как у предметов склада: станция стыковки или обитаемая планета с рынком; не в гипере.
//! - Товар-предмет скрипта сливается так же.
//! - Экран корабля станции: трюм — станции, склад — игрока у неё.
//!
//! - **Продать со склада**: `n` штук снимаются с
//!   записи так же, как «со склада», и продаются рынку места; трюм не меняется.
//!
//! Цена записи — второе число трюма, «сумма стоимости». Обычный перенос сохраняет ячейку
//! слитой записи. Номер ячейки принимает `GoodsStoreAt` (`store_cell.rs`, там же починка повторных номеров).
//! При новой записи склада вызывается событие 35.
//! - **Выбросить со склада**: `n` штук снимаются с записи, как «со склада»; склад бывает только на
//!   планете и у станции, там выброшенное уничтожается (`Command::DropStoredGoods`).

use super::Place;
use crate::cmd::Reject;
use crate::model::*;
use crate::speed::round_even;

/// Видов товара.
const GOODS: u8 = 8;

/// Доля `n` из `q` суммы `sum`: всё — вся сумма, иначе `Round(n / q · sum)`.
fn share(sum: i32, n: u32, q: u32) -> i32 {
    if n >= q {
        sum
    } else {
        round_even(f64::from(n) / f64::from(q) * f64::from(sum)) as i32
    }
}

/// Запись товара `kind` склада места `at`, общего для кораблей `mates` (склад партии).
fn here(g: &StoredGoods, mates: &[ShipId], at: Place, kind: u8) -> bool {
    mates.contains(&g.ship) && g.place_kind == at.kind && g.place == at.id && g.kind == kind
}

impl World {
    /// Цена именно взятой части записи, из данных владельца, а не из пакета клиента.
    pub(crate) fn hand_cost(&self, ship: ShipId, kind: u8, count: u32, store: bool) -> Option<i32> {
        if kind >= GOODS || count == 0 {
            return None;
        }
        let (have, cost) = if store {
            let at = self.service_place(ship).ok()?;
            let mates = self.store_mates(ship);
            let g = self
                .storage
                .iter()
                .find(|g| here(g, &mates, at, kind) && g.count > 0)?;
            (g.count as u32, g.price as i32)
        } else {
            let g = &self.ships.get(&ship)?.ai.cargo[usize::from(kind)];
            (g.count, g.cost)
        };
        (count <= have).then(|| share(cost, count, have))
    }

    pub(crate) fn remove_hand_goods(&mut self, ship: ShipId, kind: u8, count: u32, store: bool) {
        let Some(price) = self.hand_cost(ship, kind, count, store) else {
            return;
        };
        if store {
            let _ = self.take_stored_goods(ship, kind, count);
            self.refresh_storage_pages(ship);
        } else if let Some(s) = self.ships.get_mut(&ship) {
            let g = &mut s.ai.cargo[usize::from(kind)];
            g.cost = g.cost.wrapping_sub(price);
            g.count -= count;
            s.gear.cargo = s.gear.cargo.saturating_sub(count);
        }
    }

    /// Товар `kind` из трюма на склад места: `count` штук, не больше, чем в трюме.
    pub(crate) fn goods_to_storage(
        &mut self,
        sid: ShipId,
        kind: u8,
        count: u32,
    ) -> Result<(), Reject> {
        self.goods_to_storage_from(sid, sid, kind, count)
    }

    /// Товар из трюма корабля `hold` (свой или станции на её экране) на склад игрока `sid` у его места.
    pub(crate) fn goods_to_storage_from(
        &mut self,
        sid: ShipId,
        hold: ShipId,
        kind: u8,
        count: u32,
    ) -> Result<(), Reject> {
        self.goods_to_storage_by(sid, sid, hold, kind, count)
    }

    /// [`World::goods_to_storage_from`] от имени корабля `by` — ему событие 35 новой записи.
    pub(super) fn goods_to_storage_by(
        &mut self,
        by: ShipId,
        sid: ShipId,
        hold: ShipId,
        kind: u8,
        count: u32,
    ) -> Result<(), Reject> {
        let at = self.service_place(sid)?;
        if kind >= GOODS {
            return Err(Reject::NoGoods);
        }
        let mates = self.store_mates(sid);
        let existing = self.storage.iter().find(|g| here(g, &mates, at, kind));
        let s = self.ships.get_mut(&hold).ok_or(Reject::NoPlayer)?;
        let c = &mut s.ai.cargo[usize::from(kind)];
        let n = count.min(c.count);
        if n == 0 {
            return Err(Reject::NoGoods);
        }
        let price = share(c.cost, n, c.count);
        let add = i32::try_from(n).map_err(|_| Reject::NoSpace)?;
        if existing.is_some_and(|g| {
            g.count.checked_add(add).is_none() || (g.price as i32).checked_add(price).is_none()
        }) {
            return Err(Reject::NoSpace);
        }
        c.count -= n;
        c.cost -= price;
        s.gear.cargo = s.gear.cargo.saturating_sub(n);
        self.put_stored_goods_by(by, sid, (at.kind, at.id), kind, add, price);
        self.refresh(hold);
        Ok(())
    }

    /// Партия товара `kind` — `count` штук ценой `price` — на склад игрока `sid` у места `at` (вид, номер): слияние с
    /// первой записью этого вида (количество и цена складываются), иначе новая запись в наименьшей свободной ячейке.
    pub(crate) fn put_stored_goods(
        &mut self,
        sid: ShipId,
        at: (u8, u32),
        kind: u8,
        count: i32,
        price: i32,
    ) {
        self.put_goods((sid, sid), at, (kind, count, price), false);
    }

    fn put_stored_goods_by(
        &mut self,
        by: ShipId,
        sid: ShipId,
        at: (u8, u32),
        kind: u8,
        count: i32,
        price: i32,
    ) {
        self.put_goods((by, sid), at, (kind, count, price), false);
    }

    /// То же при сдаче груза транклюкатором: новая запись — во второй свободной ячейке.
    pub(crate) fn put_drone_goods(
        &mut self,
        sid: ShipId,
        at: (u8, u32),
        kind: u8,
        count: i32,
        price: i32,
    ) {
        self.put_goods((sid, sid), at, (kind, count, price), true);
    }

    /// `by` — кто кладёт (событие 35 — его кораблю), `sid` — чей склад.
    fn put_goods(
        &mut self,
        (by, sid): (ShipId, ShipId),
        at: (u8, u32),
        (kind, count, price): (u8, i32, i32),
        second: bool,
    ) {
        if count <= 0 {
            return;
        }
        let (pk, pid) = at;
        let mates = self.store_mates(sid);
        let same = |g: &&mut StoredGoods| {
            mates.contains(&g.ship) && g.place_kind == pk && g.place == pid && g.kind == kind
        };
        // Для поступления не из трюма (например, от скрипта) сохраняем остаток отдельной записью.
        match self.storage.iter_mut().find(same) {
            Some(g)
                if g.count.checked_add(count).is_some()
                    && (g.price as i32).checked_add(price).is_some() =>
            {
                g.count += count;
                g.price = g.price.wrapping_add_signed(price);
            }
            _ => {
                let cell = if second {
                    self.second_free_cell_at(sid, pk, pid)
                } else {
                    self.free_cell_at(sid, pk, pid)
                };
                self.storage.push(StoredGoods {
                    order: self.next_storage_order(),
                    ship: sid,
                    place_kind: pk,
                    place: pid,
                    cell,
                    kind,
                    count,
                    price: price as u32,
                    id: 0,
                });
                // Новая запись товара — событие 35, только К.
                self.storage_event(by, (pk, pid), None);
            }
        }
    }

    /// Слить записи одного товара на одном месте у тех, кто делит склад:
    /// команды знают только вид, и вторая стопка была бы им не видна. `true` — было что сливать.
    pub(crate) fn merge_stored_goods(&mut self) -> bool {
        let mut rep = std::collections::BTreeMap::new();
        for g in &self.storage {
            rep.entry(g.ship)
                .or_insert_with(|| self.store_mates(g.ship).into_iter().min().unwrap_or(g.ship));
        }
        let before = self.storage.len();
        let mut out: Vec<StoredGoods> = Vec::with_capacity(before);
        for g in std::mem::take(&mut self.storage) {
            let same = |x: &&mut StoredGoods| {
                rep[&x.ship] == rep[&g.ship]
                    && (x.place_kind, x.place, x.kind) == (g.place_kind, g.place, g.kind)
            };
            match out.iter_mut().find(same) {
                Some(x)
                    if x.count.checked_add(g.count).is_some()
                        && (x.price as i32).checked_add(g.price as i32).is_some() =>
                {
                    x.count += g.count;
                    x.price = x.price.wrapping_add(g.price);
                    // Скрипт знает запись по номеру предмета — номер переживает слияние.
                    if x.id == 0 {
                        x.id = g.id;
                    }
                }
                _ => out.push(g),
            }
        }
        self.storage = out;
        self.storage.len() < before
    }

    /// Товар `kind` со склада места в трюм: `count` штук, не больше первой записи этого вида.
    pub(crate) fn goods_from_storage(
        &mut self,
        sid: ShipId,
        kind: u8,
        count: u32,
    ) -> Result<(), Reject> {
        self.goods_from_storage_to(sid, sid, kind, count)
    }

    /// Товар со склада игрока `sid` у его места в трюм корабля `hold` (свой или станции на её экране).
    pub(crate) fn goods_from_storage_to(
        &mut self,
        sid: ShipId,
        hold: ShipId,
        kind: u8,
        count: u32,
    ) -> Result<(), Reject> {
        let at = self.service_place(sid)?;
        if kind >= GOODS {
            return Err(Reject::NoGoods);
        }
        let mates = self.store_mates(sid);
        let g = self
            .storage
            .iter()
            .find(|g| here(g, &mates, at, kind) && g.count > 0)
            .ok_or(Reject::NoGoods)?;
        let n = count.min(g.count as u32);
        let price = share(g.price as i32, n, g.count as u32);
        let s = self.ships.get(&hold).ok_or(Reject::NoPlayer)?;
        let c = &s.ai.cargo[usize::from(kind)];
        if c.count.checked_add(n).is_none()
            || c.cost.checked_add(price).is_none()
            || s.gear.cargo.checked_add(n).is_none()
        {
            return Err(Reject::NoSpace);
        }
        let (n, price) = self.take_stored_goods(sid, kind, count)?;
        let s = self.ships.get_mut(&hold).ok_or(Reject::NoPlayer)?;
        let c = &mut s.ai.cargo[usize::from(kind)];
        c.count += n;
        c.cost += price;
        s.gear.cargo += n;
        self.refresh(hold);
        Ok(())
    }

    /// Сколько штук товара `kind` в первой записи этого вида на складе игрока `sid` у его места (без снятия).
    pub(crate) fn stored_goods_have(&self, sid: ShipId, kind: u8) -> Result<u32, Reject> {
        let at = self.service_place(sid)?;
        if kind >= GOODS {
            return Err(Reject::NoGoods);
        }
        let mates = self.store_mates(sid);
        self.storage
            .iter()
            .find(|g| here(g, &mates, at, kind) && g.count > 0)
            .map(|g| g.count.max(0) as u32)
            .ok_or(Reject::NoGoods)
    }

    /// Снять со склада игрока `sid` у его места до `count` штук товара `kind` (первая запись этого вида): сколько
    /// снято и доля цены записи; пустая запись удаляется.
    pub(crate) fn take_stored_goods(
        &mut self,
        sid: ShipId,
        kind: u8,
        count: u32,
    ) -> Result<(u32, i32), Reject> {
        let at = self.service_place(sid)?;
        if kind >= GOODS {
            return Err(Reject::NoGoods);
        }
        let mates = self.store_mates(sid);
        let i = self
            .storage
            .iter()
            .position(|g| here(g, &mates, at, kind) && g.count > 0)
            .ok_or(Reject::NoGoods)?;
        let g = &mut self.storage[i];
        let have = g.count.max(0) as u32;
        let n = count.min(have);
        if n == 0 {
            return Err(Reject::NoGoods);
        }
        let price = share(g.price as i32, n, have);
        g.count -= n as i32;
        g.price = g.price.wrapping_sub(price as u32);
        if g.count <= 0 {
            self.storage.remove(i);
        }
        Ok((n, price))
    }
}
