use crate::ai::buy::{hull_repair_price_with, repair_price_with};
use crate::cmd::{Command, Reject};
use crate::model::*;
use crate::speed::{ENGINE, HULL, TANK, WEAPON_FIRST, WEAPON_LAST};

pub mod exchange;
pub(crate) mod hand;
pub mod implant;
pub mod on_item;
pub mod refill;
pub mod stack_part;
pub mod station_screen;
pub mod store_all;
pub mod store_cell;
pub mod store_goods;
pub mod use_item;

/// Артефакты.
pub const ARTIFACTS: std::ops::RangeInclusive<u8> = 8..=41;

/// Артефакт надевается щелчком по месту: передатчик, бомба,
/// транклюкатор и «Чёрная дыра» — нет.
pub fn wearable_art(kind: u8) -> bool {
    ARTIFACTS.contains(&kind) && !matches!(kind, 23 | 24 | 25 | 35)
}

/// Свой корпус корабля — первый корпус списка снаряжения: он на корабле и без отметки «надет»;
/// второй корпус — запасной, груз трюма.
pub fn own_hull(equipment: &[GearItem]) -> Option<u32> {
    equipment.iter().find(|i| i.kind == HULL).map(|i| i.id)
}

/// «Полный ремонт» своего корабля и корабля на экране станции.
/// Из корпусов чинится только тот, который показан на корабле.
fn repair_equipment(
    equipment: &[GearItem],
    hand: Option<u32>,
) -> impl Iterator<Item = (usize, &GearItem)> {
    let hull = own_hull(equipment);
    equipment.iter().enumerate().filter(move |(_, it)| {
        if it.kind == HULL {
            Some(it.id) == hull
        } else {
            Some(it.id) != hand
        }
    })
}

pub(crate) fn is_weapon(kind: u8) -> bool {
    (WEAPON_FIRST..=WEAPON_LAST).contains(&kind)
}

/// Где лежит предмет игрока: в списке снаряжения, в артефактах, на складе места (номер записи склада).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    Gear(usize),
    Art(usize),
    Store(usize),
}

/// Число мест каждого вида по корпусу: бак, двигатель, радар, сканер, дроид, захват, генератор
/// защиты (0 или 1), орудия 1…5, артефакты 0…4.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlotCounts {
    pub gear: [u8; 7],
    pub weapons: u8,
    pub artifacts: u8,
}

/// Куда шлюз кладёт выброшенное.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    /// В звезду.
    Space,
    /// Экран корабля открыт во время боя аркады — на арену.
    Arena,
    /// На планете, у станции и на карте перелёта — уничтожается.
    Nowhere,
}

/// Вид предмета `item` в космосе, без места: у стопки — число и «россыпь». Так же он выглядит и
/// на арене.
pub fn space_look(item: &GearItem) -> crate::look::SpaceItem {
    let stack = crate::countables::is_stack(item.kind);
    crate::look::SpaceItem {
        id: item.id,
        kind: item.kind,
        size: item.size,
        owner: item.owner,
        count: if stack { item.stack_n() } else { 1 },
        flag: item.space_flag(),
        dom_series: item.dom_series,
        config_name: item.name.clone(),
        ..Default::default()
    }
}

impl World {
    /// Места корабля `s`: места корпуса, бонусы самого корабля (виды 13…19) и поправки артефактов; без корпуса — ни одного.
    pub fn slot_counts(&self, s: &Ship) -> SlotCounts {
        const DROID: usize = 4;
        const DEFENSE: usize = 6;
        let Some(h) = s.gear.equipment.iter().find(|i| i.kind == HULL) else {
            return SlotCounts::default();
        };
        let hull = self.hull_slots(h);
        let mut c = hull;
        let own = |kind| {
            let row = s.gear.bonuses.iter().find(|b| b.0 == kind);
            row.map_or(0, |b| b.1)
        };
        for (kind, n) in (13..).zip(&mut c.gear[2..]) {
            *n = i32::from(*n).saturating_add(own(kind)).clamp(0, 1) as u8;
        }
        c.weapons = i32::from(c.weapons).saturating_add(own(18)).clamp(1, 5) as u8;
        if let Some(&(_, n)) = s.gear.bonuses.iter().find(|b| b.0 == 19) {
            c.artifacts = i32::from(c.artifacts)
                .saturating_add(n)
                .clamp(0, i32::from(self.max_art_slots())) as u8;
        }
        if s.gear.artifacts.is_empty() {
            return c;
        }
        let n = |kind| self.active_artifacts(s, kind) as i32;
        // Границы вида — после каждого шага.
        let guns = |x: i32| x.clamp(1, 5);
        let mut w = i32::from(c.weapons);
        let to_speed = n(33);
        if to_speed > 0 && !self.amplifies(h, 33) {
            w = guns(w - to_speed);
        }
        let to_arms = n(36);
        if to_arms > 0 && (s.gear.equipment.iter()).any(|i| i.kind == 49 && i.installed) {
            w = guns(w + to_arms);
        }
        let instead = n(37);
        if instead > 0 {
            if hull.gear[DEFENSE] > 0 {
                w = guns(w + 1 + instead);
            }
            c.gear[DEFENSE] = 0;
        }
        c.weapons = w as u8;
        if n(38) > 0 {
            if c.artifacts > 0 && hull.gear[DROID] > 0 {
                c.artifacts = (c.artifacts + 3).min(self.max_art_slots());
            }
            c.gear[DROID] = 0;
        }
        c
    }

    /// Места корпуса `h`.
    pub fn hull_slots(&self, h: &GearItem) -> SlotCounts {
        let mut gear = [1u8; 7];
        for (v, g) in gear.iter_mut().enumerate().skip(2) {
            *g = u8::from(crate::shopdata::gear_slot(self, h, 0, v - 2) != Some(false));
        }
        SlotCounts {
            gear,
            weapons: crate::shopdata::gun_slots(self, h, 0) as u8,
            artifacts: self.hull_art_slots(h),
        }
    }

    /// Имя серии корпуса `h` (`HullType.<n>.Name`); без серии — `None`.
    pub fn hull_series_name(&self, h: &GearItem) -> Option<String> {
        let n = usize::try_from(h.series?.0).ok()?;
        let key = self.rules.shop.hull_series.get(n)?.lang_key();
        self.lines_opt(&format!("HullType.{key}.Name"))
    }

    /// Строка серии корпуса `h` под названием (`HullType.SeriesName` с `<Name>` = `HullType.<n>.Name`) и абзац серии
    /// `HullType.<n>.Text` перед строками характеристик; без серии — `None`.
    pub fn hull_series_texts(&self, h: &GearItem) -> Option<(String, String)> {
        let n = usize::try_from(h.series?.0).ok()?;
        self.series_texts(&self.rules.shop.hull_series.get(n)?.lang_key())
    }

    /// Строка и абзац блока `HullType.<key>`.
    fn series_texts(&self, key: &str) -> Option<(String, String)> {
        let name = self.lines_opt(&format!("HullType.{key}.Name"))?;
        let line = self
            .lines_opt("HullType.SeriesName")
            .map_or(name.clone(), |t| t.replace("<Name>", &name));
        let text = self
            .lines_opt(&format!("HullType.{key}.Text"))
            .unwrap_or_default();
        Some((line, text))
    }

    /// Свой корпус рейнджера-NPC с обликом ветерана: «старая серия» вместо своей — и когда серии нет;
    /// у прочих — `None`.
    pub fn veteran_series_texts(&self, s: &Ship) -> Option<(String, String)> {
        self.series_texts("HullOldfag")
            .filter(|_| self.veteran_look(s))
    }

    /// Место надетого орудия или артефакта (0…): младшие 7 бит байта «ячейка»; между местами
    /// возможны пустые.
    pub fn item_place(&self, _s: &Ship, it: &GearItem) -> Option<u8> {
        (it.installed && (ARTIFACTS.contains(&it.kind) || is_weapon(it.kind)))
            .then_some(it.cell & PLACE)
    }

    /// Нормализация мест — при входе игрока и после каждой смены снаряжения: надетые
    /// орудия и артефакты по порядку списка; номер вне мест корпуса или занятый — первое свободное место (старший бит
    /// сохраняется); свободного нет — предмет снимается. Виды 43…49 — так же, по числу мест вида (0 или 1): второй
    /// надетый предмет вида снимается. Затем не надетые предметы снаряжения с одинаковой ячейкой трюма разводятся (п. 4):
    /// с конца списка, повтор — в наименьшую свободную ячейку.
    pub(crate) fn normalize_places(&mut self, sid: ShipId) {
        self.normalize_worn(sid);
        if let Some(s) = self.ships.get_mut(&sid) {
            spread_hold_cells(&mut s.gear.equipment);
        }
    }

    /// После смены корпуса не перенумеровываем ячейки снятых предметов.
    pub(crate) fn normalize_worn(&mut self, sid: ShipId) {
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        let c = self.slot_counts(s);
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        for (v, &n) in c.gear.iter().enumerate() {
            let kind = 43 + v as u8;
            normalize(&mut s.gear.equipment, &|k| k == kind, n);
        }
        normalize(&mut s.gear.equipment, &|k| is_weapon(k), c.weapons);
        normalize(
            &mut s.gear.artifacts,
            &|k| ARTIFACTS.contains(&k),
            c.artifacts,
        );
    }

    /// Ждущий бой аркады владельца запрещает команду: вживление
    /// микромодуля в предмет трюма, а без правила «смена снаряжения в боях» — и в надетый, и сама смена снаряжения; заправка бака или цистерны в трюме. Сервер зовёт это для заявок, которые видит только
    /// он (своя очередь и идущий бой); заявки мира проверяет сам мир.
    pub fn arcade_locks(&self, player: PlayerId, cmd: &Command) -> bool {
        let Some(s) = self
            .players
            .get(&player)
            .and_then(|p| self.ships.get(&p.ship))
        else {
            return false;
        };
        // Свой корпус и без отметки «надет» — не в трюме: вживить в него можно, проверки нет; запасной —
        // груз, как прочее.
        let hull = own_hull(&s.gear.equipment);
        let in_hold = |id: u32| {
            s.gear
                .equipment
                .iter()
                .find(|i| i.id == id)
                .filter(|i| !i.installed && Some(i.id) != hull)
        };
        match *cmd {
            Command::Install { id, .. } | Command::Place { id, .. } => {
                !self.rule_on(implant::EQUIP_IN_BATTLE)
                    && (s.gear.equipment.iter()).any(|i| i.id == id && i.kind != HULL)
            }
            Command::Implant { item, .. } => {
                in_hold(item).is_some()
                    || !self.rule_on(implant::EQUIP_IN_BATTLE)
                        && (s.gear.equipment.iter())
                            .any(|i| i.id == item && i.installed && i.kind != HULL)
            }
            Command::Refill { id, .. } => in_hold(id)
                .and_then(refill::refill_of)
                .is_some_and(|(what, _)| what == refill::Refill::Fuel),
            _ => false,
        }
    }

    /// Команда экрана корабля; `None` — команда не отсюда.
    pub(crate) fn ship_command(
        &mut self,
        sid: ShipId,
        cmd: &Command,
    ) -> Option<Result<(), Reject>> {
        let r = match *cmd {
            Command::Place { id, slot } => self.place(sid, id, slot),
            Command::Drop { id } => {
                let pile = (self.find(sid, id, None)).is_some_and(|spot| {
                    let it = self.item_at(sid, spot);
                    crate::countables::is_stack(it.kind) && it.stack_n() > 1
                });
                self.drop_item(sid, id, pile)
            }
            Command::StackPart { id, count, op } => self.stack_part(sid, sid, id, count, op),
            Command::DropGoods { kind, count } => self.drop_goods(sid, kind, count),
            Command::UseItem { id, hand } => self.use_with_hand(sid, id, hand),
            Command::Implant { module, item } => self.implant(sid, sid, module, item),
            Command::ToStorage { id } => self.put_to_storage(sid, id),
            Command::FromStorage { id } => self.take_from_storage(sid, id),
            Command::SwapHull { id } => self.swap_hull(sid, id),
            Command::GoodsToStorage { kind, count } => self.goods_to_storage(sid, kind, count),
            Command::StoreAt { id, cell } => self.store_at(sid, sid, id, cell),
            Command::PlaceStored { id, slot } => self.place_stored(sid, sid, id, slot),
            Command::StoreShift { cell } => self.store_shift(sid, cell),
            Command::GoodsStoreAt { kind, count, cell } => {
                self.goods_store_at(sid, sid, kind, count, cell)
            }
            Command::StoredGoodsAt { kind, cell } => self.stored_goods_at(sid, kind, cell),
            Command::HandPut { id, hold } => self.hand_put(sid, id, hold),
            Command::SortStorage(key) => self.sort_storage_cells(sid, key),
            Command::GoodsFromStorage { kind, count } => self.goods_from_storage(sid, kind, count),
            Command::SellStoredGoods { kind, count } => self.sell_stored_goods(sid, kind, count),
            Command::DropStoredGoods { kind, count } => {
                self.take_stored_goods(sid, kind, count).map(|_| ())
            }
            Command::ProbeToOrbit { item, orbit } => self.probe_to_orbit(sid, item, orbit),
            Command::ProbeFromOrbit { orbit } => self.probe_from_orbit(sid, orbit),
            Command::ProbeSwap { from, to } => self.probe_swap(sid, from, to),
            Command::ProbeLay { item } => self.probe_lay(sid, item),
            Command::TakeFind { col, row } => self.take_find(sid, col, row),
            Command::SellItem { id } => self.sell_any(sid, id, false),
            Command::SellAllItem { id } => self.sell_any(sid, id, true),
            Command::RepairAll { nodes, hand } => self.repair_all(sid, nodes, hand),
            Command::Refill { id, n } => self.refill(sid, sid, id, n),
            Command::LoadAll { hold, except } => self.load_all(sid, sid, hold, except),
            Command::Chameleon { series } => self.set_chameleon(sid, series),
            Command::ItemOnItem { hand, target } => self.item_on_item(sid, hand, target),
            Command::HoldPut { hand, target } => self.hold_put(sid, sid, hand, target),
            Command::HandBack { id, slot } => {
                self.hand_back(self.hand_ship(sid, sid, id), id, slot)
            }
            Command::AllFromStorage { hand } => self.all_from_storage(sid, sid, hand),
            Command::AllToStorage { hand } => self.all_to_storage(sid, sid, hand),
            Command::SellHandGoods { kind, count, store } => {
                self.sell_hand_goods(sid, sid, kind, count, store)
            }
            Command::GoodsOnItem {
                kind,
                count,
                target,
                store,
            } => self.goods_on_item(sid, sid, kind, count, target, store),
            _ => return None,
        };
        // Смена корпуса под маскировкой — облик заново.
        if r.is_ok() && matches!(cmd, Command::SwapHull { .. } | Command::ItemOnItem { .. }) {
            self.chameleon_relook(sid);
        }
        if r.is_ok() {
            self.storage_changed(sid, cmd);
        }
        Some(r)
    }

    pub(crate) fn storage_changed(&mut self, sid: ShipId, cmd: &Command) {
        match cmd {
            Command::ToStorage { .. }
            | Command::StoreAt { .. }
            | Command::PlaceStored { .. }
            | Command::StackPart {
                op: crate::cmd::StackOp::ToStorageAt(_),
                ..
            }
            | Command::GoodsToStorage { .. }
            | Command::GoodsStoreAt { .. }
            | Command::StoredGoodsAt { .. }
            | Command::AllFromStorage { .. }
            | Command::AllToStorage { .. }
            | Command::SwapHull { .. }
            | Command::SellAllItem { .. }
            | Command::ProbeToOrbit { .. }
            | Command::ProbeFromOrbit { .. }
            | Command::ProbeSwap { .. }
            | Command::ProbeLay { .. } => self.rebuild_storage(sid),
            Command::TakeFind { .. }
            | Command::ItemOnItem { .. }
            | Command::HoldPut { .. }
            | Command::Place { .. }
            | Command::Implant { .. }
            | Command::RepairItem { .. }
            | Command::RepairAll { .. }
            | Command::GoodsOnItem { store: true, .. }
            | Command::SellHandGoods { store: true, .. }
            | Command::FromStorage { .. }
            | Command::Drop { .. }
            | Command::GoodsFromStorage { .. }
            | Command::SellStoredGoods { .. }
            | Command::DropStoredGoods { .. }
            | Command::SellItem { .. }
            | Command::StackPart { .. } => self.refresh_storage_pages(sid),
            _ => {}
        }
    }

    /// Корабль не в гипере, и экран корабля открыт не из боя аркады: сервисный центр, склад и ангар есть только тогда. Правило «смена снаряжения в боях» их не возвращает.
    pub(crate) fn ship_free(&self, sid: ShipId) -> Result<&Ship, Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if s.hyper || self.arcade_equip.contains_key(&sid) {
            return Err(Reject::InHyper);
        }
        Ok(s)
    }

    /// Места снаряжения и орудий корабля экрана `sid` доступны игроку корабля `me`: не в гипере и не перед боем аркады
    /// либо с правилом партии «смена снаряжения в боях». Места артефактов и ячейки трюма этого
    /// не проверяют.
    pub(crate) fn gear_slots_free(&self, me: ShipId, sid: ShipId) -> Result<(), Reject> {
        if self.module_slots_locked(me, sid) {
            return Err(Reject::InHyper);
        }
        Ok(())
    }

    /// Куда шлюз кладёт выброшенное.
    fn gate(&self, sid: ShipId) -> Result<Gate, Reject> {
        match self.arcade_equip.get(&sid) {
            Some(true) => return Ok(Gate::Nowhere),
            Some(false) => return Ok(Gate::Arena),
            None => {}
        }
        let s = self.ship_free(sid)?;
        Ok(if s.planet.is_none() && s.docked.is_none() {
            Gate::Space
        } else {
            Gate::Nowhere
        })
    }

    /// Место услуг: станция, к которой корабль пристыкован
    /// (вид места 1), или обитаемая планета с рынком, на которой он стоит (вид 0). На мостике флагмана услуг нет, где бы
    /// его ни открыли: игрок там — у станции-двойника.
    pub(crate) fn service_place(&self, sid: ShipId) -> Result<Place, Reject> {
        let s = self.ship_free(sid)?;
        if self.bridge_mode(sid) > 0 && self.bridge_shown(sid) {
            return Err(Reject::NotLanded);
        }
        if let Some(st) = s
            .docked
            .filter(|d| self.ships.get(d).is_some_and(Ship::is_station))
        {
            return Ok(Place { kind: 1, id: st });
        }
        self.place_planet(sid).map(|p| Place { kind: 0, id: p.id })
    }

    /// Обитаемая планета с рынком, на которой стоит корабль (склад и продажа).
    fn place_planet(&self, sid: ShipId) -> Result<&Planet, Reject> {
        let s = self.ship_free(sid)?;
        let p = s
            .planet
            .and_then(|p| self.planets.get(&p))
            .ok_or(Reject::NotLanded)?;
        if !p.has_market() {
            return Err(Reject::NoMarket);
        }
        Ok(p)
    }

    /// Плохое отношение планеты (не главной пиратской) к кораблю — отказ продажи, починки и зарядки ракет; у станции отношение не проверяется.
    pub(crate) fn bad_relation(&self, sid: ShipId) -> Result<(), Reject> {
        let at = self.service_place(sid)?;
        if at.kind != 0 || self.planets.get(&at.id).is_some_and(|p| p.ai.main_pirate) {
            return Ok(());
        }
        if self
            .desk(sid)
            .is_some_and(|d| d.relation < self.rules.balance.stores.relation)
        {
            return Err(Reject::BadRelation);
        }
        Ok(())
    }

    /// Предмет игрока: на корабле или (если задано место `store`) на складе этого места.
    fn find(&self, sid: ShipId, id: u32, store: Option<Place>) -> Option<Spot> {
        let s = self.ships.get(&sid)?;
        if let Some(i) = s.gear.equipment.iter().position(|x| x.id == id) {
            return Some(Spot::Gear(i));
        }
        if let Some(i) = s.gear.artifacts.iter().position(|x| x.id == id) {
            return Some(Spot::Art(i));
        }
        let at = store?;
        let mates = self.store_mates(sid);
        self.stored_items
            .iter()
            .position(|x| {
                mates.contains(&x.ship)
                    && x.place_kind == at.kind
                    && x.place == at.id
                    && x.item.id == id
            })
            .map(Spot::Store)
    }

    /// Предмет руки игрока `me` на экране корабля `ship` (своего, станции, транклюкатора): на этом корабле или на складе
    /// игрока в его месте услуг.
    fn find_held(&self, me: ShipId, ship: ShipId, id: u32) -> Option<Spot> {
        self.find(ship, id, None).or_else(|| {
            self.find(me, id, self.service_place(me).ok())
                .filter(|s| matches!(s, Spot::Store(_)))
        })
    }

    /// Карточка предмета допускает также корпус. У сканера нет доступа к складу.
    pub(crate) fn screen_item(&self, me: ShipId, ship: ShipId, id: u32) -> Option<&GearItem> {
        let spot = if ship == me || self.station_screen(me) == Some(ship) {
            self.find_held(me, ship, id)?
        } else {
            self.find(ship, id, None)?
        };
        Some(self.item_at(ship, spot))
    }

    /// Слоты сервисного центра и предмет руки со склада: в игре он в руке, а не на складе, поэтому на время действия
    /// `act` лежит в трюме корабля экрана `ship`. Не встал на место — запись склада прежняя (рука держит его).
    pub(crate) fn with_stored<T>(
        &mut self,
        me: ShipId,
        ship: ShipId,
        id: u32,
        act: impl FnOnce(&mut World) -> T,
    ) -> T {
        let Some(Spot::Store(i)) = self.find_held(me, ship, id) else {
            return act(self);
        };
        let mut row = self.stored_items.remove(i);
        let cell = row.item.cell;
        self.put_in_hold(ship, row.item.clone());
        let r = act(self);
        match self.find(ship, id, None) {
            Some(spot) if !self.item_at(ship, spot).installed => {
                row.item = self.take(ship, spot);
                row.item.cell = cell;
                let i = i.min(self.stored_items.len());
                self.stored_items.insert(i, row);
                self.refresh_without_slots(ship);
            }
            _ => self.refresh_storage_pages(me),
        }
        r
    }

    fn item_at(&self, sid: ShipId, spot: Spot) -> &GearItem {
        match spot {
            Spot::Gear(i) => &self.ships[&sid].gear.equipment[i],
            Spot::Art(i) => &self.ships[&sid].gear.artifacts[i],
            Spot::Store(i) => &self.stored_items[i].item,
        }
    }

    /// Признак «надет» предмета корабля; `false` — такого нет. Снятое орудие теряет цель.
    fn set_worn(&mut self, sid: ShipId, id: u32, on: bool) -> bool {
        let it = (self.ships.get_mut(&sid)).and_then(|s| {
            let g = &mut *s.gear;
            (g.equipment.iter_mut().chain(&mut g.artifacts)).find(|i| i.id == id)
        });
        let Some(it) = it else {
            return false;
        };
        it.installed = on;
        if !on {
            it.target = (0, 0);
        }
        true
    }

    /// Предмет `it` корабля снят (если был надет, `was`) и надет: события 45 и 44, каждое — после своей записи признака.
    fn off_and_on(&mut self, sid: ShipId, it: &GearItem, was: bool) {
        if was {
            self.set_worn(sid, it.id, false);
            self.equip_event(it, false);
        }
        if self.set_worn(sid, it.id, true) {
            self.equip_event(it, true);
        }
    }

    /// Предмет корабля `sid` берут с места: признак «надет» снят, затем событие 45, пока предмет
    /// ещё в списке и числа корабля прежние. Итог — где предмет теперь; `None` — код события его
    /// убрал.
    fn taken_off(&mut self, sid: ShipId, spot: Spot) -> Option<Spot> {
        let it = match spot {
            Spot::Store(_) => return Some(spot),
            _ => self.item_at(sid, spot),
        };
        if !it.installed {
            return Some(spot);
        }
        let it = it.clone();
        self.set_worn(sid, it.id, false);
        self.equip_event(&it, false);
        self.find(sid, it.id, None)
    }

    /// Вынуть предмет оттуда, где он лежит; цель орудия снимается.
    fn take(&mut self, sid: ShipId, spot: Spot) -> GearItem {
        let mut it = match spot {
            Spot::Store(i) => self.stored_items.remove(i).item,
            Spot::Gear(i) => self
                .ships
                .get_mut(&sid)
                .map(|s| s.gear.equipment.remove(i))
                .unwrap_or_default(),
            Spot::Art(i) => self
                .ships
                .get_mut(&sid)
                .map(|s| s.gear.artifacts.remove(i))
                .unwrap_or_default(),
        };
        it.target = (0, 0);
        it
    }

    /// Положить предмет на склад игрока в месте `at` в следующую свободную ячейку.
    ///
    /// Стопка сливается с первой годной записью склада игрока в этом месте:
    /// новой записи нет (события 35 нет), слитая уничтожена (40). Итог — номер записи склада с предметом.
    ///
    /// Хозяин дрона внутри транклюкатора не меняется: «нет» он становится только у артефакта, положенного
    /// в ячейку склада из руки ([`World::hand_put`], [`World::store_at`]).
    pub(crate) fn store(&mut self, sid: ShipId, at: Place, item: GearItem) -> u32 {
        self.store_by(sid, sid, at, item)
    }

    /// [`World::store`] от имени корабля `by`: ему событие 35.
    pub(crate) fn store_by(
        &mut self,
        by: ShipId,
        sid: ShipId,
        at: Place,
        mut item: GearItem,
    ) -> u32 {
        item.installed = false;
        if crate::countables::is_stack(item.kind) {
            item.scatter = false;
            let unit = self.unit_size(&item);
            let mates = self.store_mates(sid);
            if let Some(r) = self.stored_items.iter_mut().find(|r| {
                mates.contains(&r.ship)
                    && (r.place_kind, r.place) == (at.kind, at.id)
                    && crate::countables::can_merge(&r.item, &item)
            }) {
                crate::countables::merge(&mut r.item, &item, unit);
                let into = r.item.id;
                self.destroyed_gear(&item);
                return into;
            }
        }
        self.store_new_by(by, sid, at, item)
    }

    /// Новая запись склада игрока в месте `at`, без слияния стопок.
    pub(crate) fn store_new(&mut self, sid: ShipId, at: Place, item: GearItem) -> u32 {
        self.store_new_by(sid, sid, at, item)
    }

    fn store_new_by(&mut self, by: ShipId, sid: ShipId, at: Place, mut item: GearItem) -> u32 {
        item.installed = false;
        self.store_as_is(by, sid, at, item)
    }

    /// Новая запись склада, отметка «надет» прежняя: снятый и купленный корпус её сохраняет.
    pub(crate) fn store_hull(&mut self, sid: ShipId, at: Place, hull: GearItem) -> u32 {
        self.store_as_is(sid, sid, at, hull)
    }

    fn store_as_is(&mut self, by: ShipId, sid: ShipId, at: Place, item: GearItem) -> u32 {
        let rid = item.id;
        let cell = self.free_cell_at(sid, at.kind, at.id);
        let ev = self.act_ready().then(|| item.clone());
        self.stored_items.push(StoredItem {
            order: self.next_storage_order(),
            ship: sid,
            place_kind: at.kind,
            place: at.id,
            cell,
            item,
        });
        // Новая запись склада — событие 35.
        if let Some(it) = ev {
            self.storage_event(by, (at.kind, at.id), Some(&it));
        }
        rid
    }

    /// Транклюкатор `id` положен из руки в ячейку трюма экрана корабля (`hold`) или склада места: хозяин дрона внутри —
    /// игрок (чей бы трюм ни был открыт) или «нет».
    pub(crate) fn hand_put(&mut self, sid: ShipId, id: u32, hold: bool) -> Result<(), Reject> {
        let found = if hold {
            let ship = self.station_screen(sid).unwrap_or(sid);
            let s = self.ships.get(&ship).ok_or(Reject::NoPlayer)?;
            s.gear.artifacts.iter().find(|a| a.id == id)
        } else {
            let at = self.service_place(sid)?;
            self.find(sid, id, Some(at))
                .filter(|s| matches!(s, Spot::Store(_)))
                .map(|s| self.item_at(sid, s))
        };
        let item = found
            .filter(|a| a.kind == crate::loot::TRANCLUCATOR)
            .cloned()
            .ok_or(Reject::NoItem)?;
        self.packed_master(&item, if hold { sid } else { 0 });
        Ok(())
    }

    /// Положить в трюм не надетым (артефакт — в список артефактов).
    fn put_in_hold(&mut self, sid: ShipId, mut item: GearItem) {
        item.installed = false;
        if let Some(s) = self.ships.get_mut(&sid) {
            if ARTIFACTS.contains(&item.kind) {
                s.gear.artifacts.push(item);
            } else {
                s.gear.equipment.push(item);
            }
        }
    }

    /// Свободное место корабля `s` для предмета `it`: `want` — если оно в пределах корпуса и
    /// свободно, иначе первое свободное. Сам `it` мест не занимает. Второй артефакт той же группы — только с правилом «повтор артефактов» (байт 34).
    fn free_place(&self, s: &Ship, it: &GearItem, want: Option<u8>) -> Option<u8> {
        let (art, weapon) = (ARTIFACTS.contains(&it.kind), is_weapon(it.kind));
        let slots = self.slot_counts(s);
        let (list, limit) = if art {
            (&s.gear.artifacts, slots.artifacts)
        } else if weapon {
            (&s.gear.equipment, slots.weapons)
        } else if (43..=49).contains(&it.kind) {
            (&s.gear.equipment, slots.gear[usize::from(it.kind - TANK)])
        } else {
            return None;
        };
        let worn = || list.iter().filter(|i| i.installed && i.id != it.id);
        if art && self.art_twin(s, it) {
            return None;
        }
        let free = |p: u8| {
            p < limit
                && !worn().any(|i| {
                    if art || weapon {
                        is_weapon(i.kind) == weapon && i.cell & PLACE == p
                    } else {
                        i.kind == it.kind
                    }
                })
        };
        want.filter(|&p| free(p))
            .or_else(|| (0..limit).find(|&p| free(p)))
    }

    /// Надет другой артефакт той же группы, а правила «повтор артефактов» (байт 34) нет.
    fn art_twin(&self, s: &Ship, it: &GearItem) -> bool {
        let group = self.art_group(it);
        !self.rule_on(34)
            && (s.gear.artifacts.iter())
                .any(|i| i.installed && i.id != it.id && self.art_group(i) == group)
    }

    /// Предмет `id` корабля `sid` побывал в руке и вернулся: вынут и
    /// положен в конец своего списка, орудие теряет цель. Надетый остаётся на своём месте; снятый — в трюме, а с `slot`
    /// (место, откуда он взят) — на это место, если оно ещё свободно. Нет предмета или менять снаряжение нельзя — ничего: рука уже пуста, отказывать не в чем.
    pub(crate) fn hand_back(
        &mut self,
        sid: ShipId,
        id: u32,
        slot: Option<u8>,
    ) -> Result<(), Reject> {
        let Some(spot) = self.find(sid, id, None) else {
            return Ok(());
        };
        let it = self.item_at(sid, spot);
        let on = it.installed;
        let locked = matches!(spot, Spot::Gear(_)) && self.gear_slots_free(sid, sid).is_err();
        if it.kind == HULL || (on && locked) {
            return Ok(());
        }
        // Место уже было его: вид артефакта не проверяется, гипер — только у снаряжения.
        if !on
            && let Some(p) = slot
            && self.free_place(&self.ships[&sid], it, slot) == slot
            && !locked
        {
            self.wear_at(sid, spot, p);
            return Ok(());
        }
        let item = self.take(sid, spot);
        let list = &mut self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?.gear;
        match spot {
            Spot::Art(_) => list.artifacts.push(item.clone()),
            _ => list.equipment.push(item.clone()),
        }
        // Снят и надет снова.
        if on {
            self.off_and_on(sid, &item, true);
        }
        Ok(())
    }

    /// Предмет `id` из руки после починки или зарядки сам встаёт на место: снаряжение — в
    /// первое свободное место своего вида, артефакт — на прежний номер, если он свободен, иначе на первое свободное, и
    /// только если не надет артефакт той же группы (или включён повтор). Мест нет — остаётся в руке. Вид артефакта не
    /// проверяется. Снятый с места предмет в мире ещё надет: он вынимается и встаёт заново.
    pub(crate) fn wear_from_hand(&mut self, sid: ShipId, id: u32) {
        self.wear_held(sid, id);
    }

    /// Предмет руки игрока `me` после «Полного ремонта» и «зарядить все» корабля экрана `ship`:
    /// как [`World::wear_from_hand`], но и со склада, а артефакт надевается без проверки свободного места.
    pub(crate) fn wear_after_all(&mut self, me: ShipId, ship: ShipId, id: u32) {
        let Some(spot) = self.find_held(me, ship, id) else {
            return;
        };
        let it = self.item_at(ship, spot);
        if !ARTIFACTS.contains(&it.kind) || self.art_twin(&self.ships[&ship], it) {
            return self.with_stored(me, ship, id, |w| w.wear_held(ship, id));
        }
        // Номер 0, конец списка надетых; нормализация переводит в первое свободное место, а без мест снимает — тогда
        // артефакт в трюме корабля экрана, откуда бы ни был взят.
        let was = it.installed;
        let mut item = self.take(ship, spot);
        item.installed = true;
        item.cell &= !PLACE;
        if let Some(s) = self.ships.get_mut(&ship) {
            s.gear.artifacts.push(item.clone());
        }
        self.refresh(ship);
        if matches!(spot, Spot::Store(_)) {
            self.refresh_storage_pages(me);
        }
        let on = (self.ships.get(&ship))
            .and_then(|s| s.gear.artifacts.iter().find(|i| i.id == id))
            .is_some_and(|i| i.installed);
        if on {
            self.off_and_on(ship, &item, was);
        } else if was {
            self.equip_event(&item, false);
        }
    }

    fn wear_held(&mut self, sid: ShipId, id: u32) {
        let Some(spot) = self.find(sid, id, None) else {
            return;
        };
        let it = self.item_at(sid, spot).clone();
        if it.kind == HULL {
            return;
        }
        let want = matches!(spot, Spot::Art(_)).then_some(it.cell & PLACE);
        let place = self.free_place(&self.ships[&sid], &it, want);
        let Some(p) = place else {
            let _ = self.hand_back(sid, id, None);
            return;
        };
        self.wear_at(sid, spot, p);
    }

    /// Предмет корабля из `spot` — в конец своего списка надетым на место `p` (его свободу проверил вызывающий).
    fn wear_at(&mut self, sid: ShipId, spot: Spot, p: u8) {
        let mut item = self.take(sid, spot);
        let was = std::mem::replace(&mut item.installed, true);
        item.cell = (item.cell & !PLACE) | p;
        if let Some(s) = self.ships.get_mut(&sid) {
            match spot {
                Spot::Art(_) => s.gear.artifacts.push(item.clone()),
                _ => s.gear.equipment.push(item.clone()),
            }
        }
        // Событие — до пересчёта.
        self.off_and_on(sid, &item, was);
        self.refresh(sid);
    }

    /// Предмет `id`, бывший в руке, больше не надет, если его место занял другой: вернётся он уже в трюм.
    pub(crate) fn yield_place(&mut self, sid: ShipId, id: u32) {
        let Some(spot @ (Spot::Gear(_) | Spot::Art(_))) = self.find(sid, id, None) else {
            return;
        };
        let it = self.item_at(sid, spot);
        let place = Some(it.cell & PLACE);
        if !it.installed || it.kind == HULL {
            return;
        }
        let own = if ARTIFACTS.contains(&it.kind) || is_weapon(it.kind) {
            place
        } else {
            Some(0)
        };
        if self.free_place(&self.ships[&sid], it, own) == own {
            return;
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            let it = match spot {
                Spot::Art(i) => &mut s.gear.artifacts[i],
                Spot::Gear(i) => &mut s.gear.equipment[i],
                Spot::Store(_) => return,
            };
            it.installed = false;
            it.target = (0, 0);
        }
        self.refresh(sid);
    }
}

impl World {
    /// Поставить предмет из трюма или со склада места в место `slot`: виды 43…49 — в своё
    /// место (`slot` не важен), орудие — в место орудий `slot`, артефакт — в место артефактов `slot`. Место должно быть
    /// в корпусе; занятое — замена: бывший предмет места не надет, в трюме. Не надеваются щелчком передатчик, бомба,
    /// транклюкатор и «Чёрная дыра» ([`wearable_art`]); два артефакта одной группы — нет; надетый артефакт с запретом
    /// выброса не заменить (снять можно). Снаряжение в гипере и в бою аркады — только с правилом партии
    /// ([`World::gear_slots_free`]), артефакт — всегда.
    fn place(&mut self, sid: ShipId, id: u32, slot: u8) -> Result<(), Reject> {
        let store = self.service_place(sid).ok();
        let spot = self.find(sid, id, store).ok_or(Reject::NoItem)?;
        let it = self.item_at(sid, spot);
        if !ARTIFACTS.contains(&it.kind) {
            self.gear_slots_free(sid, sid)?;
        }
        if it.kind == HULL || !(wearable_art(it.kind) || (43..=WEAPON_LAST).contains(&it.kind)) {
            return Err(Reject::NoSlot);
        }
        let stands = it.installed.then_some(it.cell & PLACE);
        // Сломанный поставить можно: место проверяет только вид.
        let (kind, art) = (it.kind, ARTIFACTS.contains(&it.kind));
        let group = self.art_group(it);
        self.normalize_places(sid);
        let s = &self.ships[&sid];
        let slots = self.slot_counts(s);
        let limit = if art {
            slots.artifacts
        } else if is_weapon(kind) {
            slots.weapons
        } else {
            slots.gear[usize::from(kind - 43)]
        };
        let pos = if art || is_weapon(kind) { slot } else { 0 };
        if pos >= limit {
            return Err(Reject::NoSlot);
        }
        // Уже надет: команда пришла второй раз, экран игрока отстал от мира. То же место — делать нечего; другое — сперва снять, как шлёт экран корабля.
        if let Some(cell) = stands {
            if pos == cell || !(art || is_weapon(kind)) {
                return Ok(());
            }
            self.install(sid, id, false)?;
            return self.place(sid, id, slot);
        }
        let list = if art {
            &s.gear.artifacts
        } else {
            &s.gear.equipment
        };
        let same = |k: u8| {
            if art || is_weapon(kind) {
                ARTIFACTS.contains(&k) == art && is_weapon(k) == is_weapon(kind)
            } else {
                k == kind
            }
        };
        let numbered = art || is_weapon(kind);
        let occupant = list
            .iter()
            .find(|i| i.installed && same(i.kind) && (!numbered || i.cell & PLACE == pos));
        // Место артефакта с запретом выброса не подсвечено: заменить нельзя.
        if art && occupant.is_some_and(|i| i.no_drop) {
            return Err(Reject::NoSlot);
        }
        let occupant = occupant.map(|i| i.id);
        // Второй артефакт той же группы — нельзя; правило «повтор артефактов» — можно.
        if art
            && !self.rule_on(34)
            && list
                .iter()
                .any(|i| i.installed && self.art_group(i) == group && Some(i.id) != occupant)
        {
            return Err(Reject::NoSlot);
        }
        // Порядок: 45 старому, пока новый ещё не на месте, — новый
        // надетым в конец списка — 44 ему — старый вынут из списка (в руку, у мира — в трюм, дальше нового) — пересчёт.
        let old = occupant.and_then(|o| self.find(sid, o, None));
        if let Some(old) = old {
            self.taken_off(sid, old);
        }
        // Код события мог убрать и новый.
        let Some(spot) = self.find(sid, id, store) else {
            self.refresh(sid);
            return Ok(());
        };
        let mut item = self.take(sid, spot);
        item.installed = true;
        item.cell = (item.cell & !PLACE) | pos;
        let on = item.clone();
        let g = &mut self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?.gear;
        if art {
            g.artifacts.push(item);
        } else {
            g.equipment.push(item);
        }
        self.equip_event(&on, true);
        if let Some(old) = occupant.and_then(|o| self.find(sid, o, None))
            && !self.item_at(sid, old).installed
        {
            let old = self.take(sid, old);
            self.put_in_hold(sid, old);
        }
        self.refresh(sid);
        Ok(())
    }

    /// Пересчёт после смены снаряжения: места, скорость.
    pub(crate) fn refresh(&mut self, sid: ShipId) {
        self.normalize_places(sid);
        self.refresh_without_slots(sid);
    }

    /// Подбор ИИ вне экранов игрока не меняет ячейки предметов.
    pub(crate) fn refresh_without_slots(&mut self, sid: ShipId) {
        // Снятое без мест бонусов уже не даёт — до скорости.
        self.recount_gear(sid);
        let speed = self.ships.get(&sid).map(|s| self.formula_speed(s));
        if let (Some(v), Some(s)) = (speed, self.ships.get_mut(&sid)) {
            s.speed = v;
        }
        self.refresh_ship_measures(sid);
        // Достижение `BEST` проверяется при каждом пересчёте показателей корабля игрока.
        self.ach_best(sid);
    }

    /// Выброс товара трюма станции с её экрана: станция стоит, выброшенное
    /// уничтожается; сумма стоимости убывает так же, как у своего корабля.
    pub(crate) fn drop_station_goods(
        &mut self,
        st: ShipId,
        kind: u8,
        count: u32,
    ) -> Result<(), Reject> {
        let k = usize::from(kind);
        let s = self.ships.get_mut(&st).ok_or(Reject::NoTarget)?;
        let Some(c) = s.ai.cargo.get_mut(k) else {
            return Err(Reject::NoGoods);
        };
        let q = count.min(c.count);
        if q == 0 {
            return Err(Reject::NoGoods);
        }
        crate::death::take_cargo(c, q);
        s.gear.cargo = s.gear.cargo.saturating_sub(q);
        self.refresh(st);
        Ok(())
    }

    /// Товар в шлюз: `count` единиц (не больше, чем в трюме) уходят из трюма, стоимость —
    /// пропорционально. История закупок сохраняется. На планете или у станции — уничтожается; в космосе — стопка в 100 от корабля: угол
    /// `Si[0, 360](зерно звезды · день · (вид + i))`, `i` = 0…20, первая точка без предмета звезды ближе 10. При выбросе не
    /// сгорает и в радиусе урона звезды — это дело её ближайших суток.
    fn drop_goods(&mut self, sid: ShipId, kind: u8, count: u32) -> Result<(), Reject> {
        let gate = self.gate(sid)?;
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let k = usize::from(kind);
        let have = s.ai.cargo.get(k).map_or(0, |c| c.count);
        let q = count.min(have);
        if q == 0 {
            return Err(Reject::NoGoods);
        }
        let (star, x, y) = (s.star, s.x, s.y);
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        let c = &mut s.ai.cargo[k];
        let price = crate::death::take_cargo(c, q) as i32;
        s.gear.cargo = s.gear.cargo.saturating_sub(q);
        self.refresh(sid);
        if gate == Gate::Arena {
            // Владелец — «без расы», как у куч узла.
            let item = GearItem {
                kind,
                size: q as i32,
                price,
                owner: 6,
                ..Default::default()
            };
            self.arcade_out.push((sid, item));
        }
        if gate != Gate::Space {
            return Ok(());
        }
        let id = self.take_item_id();
        let day = self.day;
        let Some(st) = self.stars.get_mut(&star) else {
            return Ok(());
        };
        // Место: угол по `вид + i`, первая точка, где рядом (ближе 10) нет предмета звезды;
        // такой нет — последняя.
        let point = |i: u32| {
            let seed = (st.seed as u32)
                .wrapping_mul(day)
                .wrapping_mul(u32::from(kind) + i);
            let a = f64::from(seed % 361).to_radians();
            (x + a.sin() * 100.0, y - a.cos() * 100.0)
        };
        let free = |p: &(f64, f64)| {
            (st.items.iter()).all(|i| (i.x - p.0).powi(2) + (i.y - p.1).powi(2) >= 100.0)
        };
        let at = (0..=20).map(point).find(free).unwrap_or_else(|| point(20));
        st.ai.items.push(crate::aidata::AiItem {
            id,
            kind,
            x: at.0,
            y: at.1,
            size: q as i32,
            price,
            count: q as i32,
        });
        st.items.push(crate::look::SpaceItem {
            id,
            kind,
            x: at.0,
            y: at.1,
            size: q as i32,
            count: q as i32,
            ..Default::default()
        });
        // Товар через шлюз события 34 не шлёт и у звезды лежит до конца суток.
        Ok(())
    }

    /// Предмет лёг из шлюза в звезду: событие 34, затем при итоге 0 — сгорание, если точка внутри радиуса урона звезды; `quiet` — без события.
    fn dropped_near(&mut self, sid: ShipId, star: StarId, it: GearItem, quiet: bool) {
        let r = if quiet {
            0
        } else {
            self.drop_event(
                crate::scripts::events::ON_DROP_ITEM_FIXED,
                sid,
                (it.kind, &it.name, it.id),
            )
        };
        let Some(st) = self.stars.get(&star) else {
            return;
        };
        let Some(here) = st.items.iter().find(|i| i.id == it.id) else {
            return;
        };
        if r == 0 {
            if here.x.hypot(here.y) < st.damage_radius {
                self.burn_star_item(star, it.id);
            }
            return;
        }
        let it = self.unstar_item(star, it.id).unwrap_or(it);
        self.drop_result(r, it);
    }

    /// Предмет звезды сгорел: убран, событие 40. Спасательная капсула не горит.
    fn burn_star_item(&mut self, star: StarId, id: u32) {
        if self.is_capsule(id) {
            return;
        }
        let Some(it) = (self.stars.get(&star)).and_then(|st| st.items.iter().find(|i| i.id == id))
        else {
            return;
        };
        let (kind, name) = (it.kind, it.config_name.clone());
        let gear = self.unstar_item(star, id);
        self.destroyed_event(kind, gear.as_ref().map_or(name.as_str(), |it| &it.name), id);
    }

    /// Конец суток звезды, до удаления погибших кораблей: второй раз за сутки, без вспышки.
    pub(crate) fn burn_star_items(&mut self, star: StarId) {
        let Some(st) = self.stars.get(&star) else {
            return;
        };
        let hot: Vec<_> = st
            .items
            .iter()
            .filter(|it| it.x.hypot(it.y) < st.damage_radius)
            .map(|it| it.id)
            .collect();
        for id in hot {
            self.burn_star_item(star, id);
        }
    }

    /// Убрать предмет `id` из звезды `star` (и запись снаряжения в космосе); запись снаряжения, если была.
    pub(crate) fn unstar_item(&mut self, star: StarId, id: u32) -> Option<GearItem> {
        if let Some(st) = self.stars.get_mut(&star) {
            st.items.retain(|i| i.id != id);
            st.ai.items.retain(|i| i.id != id);
        }
        self.stop_flight(id);
        self.ai.space_gear.remove(&id)
    }

    /// Выбросить через шлюз: нельзя корпус, предмет с запретом выброса, последний надетый бак или
    /// двигатель. На планете или у станции предмет исчезает; в космосе ложится в звезду в 100 от корабля под углом
    /// `Si[0, 360](зерно_звезды · N · id)`; внутри радиуса урона звезды предмет сгорает.
    /// Из руки выбрасывается и взятое со склада места: склад бывает только на планете и у станции, там всё исчезает.
    ///
    /// `quiet` — без события 34: часть стопки и стопка больше одной штуки; функции скриптов шлют
    /// его всегда.
    pub(crate) fn drop_item(&mut self, sid: ShipId, id: u32, quiet: bool) -> Result<(), Reject> {
        self.drop_item_as(sid, id, true, quiet)
    }

    /// То же; `recount` — пересчитать показатели корабля: скрипт у игрока их не меняет.
    pub(crate) fn drop_item_as(
        &mut self,
        sid: ShipId,
        id: u32,
        recount: bool,
        quiet: bool,
    ) -> Result<(), Reject> {
        let gate = self.gate(sid)?;
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let spot = self.find_held(sid, sid, id).ok_or(Reject::NoItem)?;
        let it = self.item_at(sid, spot);
        // Надетое сперва берут в руку, а с места снаряжения в гипере не взять.
        if it.installed && matches!(spot, Spot::Gear(_)) {
            self.gear_slots_free(sid, sid)?;
        }
        if it.kind == HULL {
            return Err(Reject::Hull);
        }
        if it.no_drop {
            return Err(Reject::NoDrop);
        }
        if matches!(it.kind, TANK | ENGINE)
            && !s
                .gear
                .equipment
                .iter()
                .any(|i| i.installed && i.kind == it.kind && i.id != it.id)
        {
            return Err(if it.kind == ENGINE {
                Reject::LastEngine
            } else {
                Reject::LastTank
            });
        }
        let (star, x, y) = (s.star, s.x, s.y);
        let Some(spot) = self.taken_off(sid, spot) else {
            if recount {
                self.refresh(sid);
            }
            return Ok(());
        };
        let mut item = self.take(sid, spot);
        item.installed = false;
        match gate {
            Gate::Space => self.item_to_space(sid, star, (x, y), item, quiet),
            Gate::Arena => self.arcade_out.push((sid, item)),
            Gate::Nowhere => self.destroyed_gear(&item),
        }
        if recount {
            self.refresh(sid);
        }
        Ok(())
    }

    /// Выброс предмета `id` корабля `sid` функцией скрипта — `DropItem`, `DropScriptItem`; запрет выброса самого предмета на это время снят, итог — был ли он.
    ///
    /// - Игрок — как через шлюз: предмет сразу в 100 от корабля, без тяг мира, событие 34 (внутри радиуса урона звезды
    ///   сгорает); лёг в звезду — запрет возвращается. Показатели прежние.
    /// - Прочие — обычный выброс: пары тяг, событие 33, полёт; запрет остаётся снятым. При
    ///   `NoDropToShip` предмет только снимается с места и остаётся в трюме.
    /// - Корпус корабля остаётся на месте у всех, лежащий в трюме не
    ///   выбрасывает только не игрок.
    pub(crate) fn script_drop(&mut self, sid: ShipId, id: u32) -> bool {
        let Some(spot) = self.find(sid, id, None) else {
            return false;
        };
        let it = self.item_at(sid, spot);
        let (hull, s) = (it.kind == HULL, &self.ships[&sid]);
        let own = own_hull(&s.gear.equipment) == Some(id);
        let (player, held) = (self.is_player_ship(s) || s.human, s.ai.no_drop);
        let (star, from) = (s.star, (s.x, s.y));
        let ban = std::mem::take(&mut self.item_at_mut(sid, spot).no_drop);
        if own {
            return ban;
        }
        let drops = player || !(held || hull);
        // Сначала все пары тяг, затем снятие и события.
        let to = (drops && !player).then(|| self.drop_draw(sid));
        let Some(spot) = self.taken_off(sid, spot).filter(|_| drops) else {
            if !player {
                self.refresh(sid);
            }
            return ban;
        };
        let mut item = self.take(sid, spot);
        item.installed = false;
        match to {
            None => self.drop_with_ban(sid, star, from, item, ban),
            Some(to) => {
                self.refresh(sid);
                let mut fly = crate::ai::overload::gear_item(&item);
                (fly.x, fly.y) = to;
                self.launch_flying(sid, fly, Some(item));
            }
        }
        ban
    }

    /// `DropItem` со ссылкой на предмет `item`, которого у корабля игрока `sid` нет: вынутый из прежнего места, он ложится в звезду так же, как свой.
    pub(crate) fn script_drop_foreign(&mut self, sid: ShipId, mut item: GearItem) {
        let Some((star, from)) = self.ships.get(&sid).map(|s| (s.star, (s.x, s.y))) else {
            return;
        };
        item.installed = false;
        item.target = (0, 0);
        let ban = std::mem::take(&mut item.no_drop);
        self.drop_with_ban(sid, star, from, item, ban);
    }

    /// Предмет — в звезду; лёг — запрет выброса `ban` возвращается к нему.
    fn drop_with_ban(
        &mut self,
        sid: ShipId,
        star: StarId,
        from: (f64, f64),
        item: GearItem,
        ban: bool,
    ) {
        let id = item.id;
        self.item_to_space(sid, star, from, item, false);
        if (self.stars.get(&star)).is_some_and(|z| z.items.iter().any(|i| i.id == id))
            && let Some(it) = self.ai.space_gear.get_mut(&id)
        {
            it.no_drop = ban;
        }
    }

    fn item_at_mut(&mut self, sid: ShipId, spot: Spot) -> &mut GearItem {
        if let Spot::Store(i) = spot {
            return &mut self.stored_items[i].item;
        }
        let gear = &mut self.ships.get_mut(&sid).expect("корабль есть").gear;
        match spot {
            Spot::Art(i) => &mut gear.artifacts[i],
            Spot::Gear(i) | Spot::Store(i) => &mut gear.equipment[i],
        }
    }

    /// Выброшенный предмет `item` корабля `sid` из точки `(x, y)` — в звезду `star` ([`World::drop_item`]).
    fn item_to_space(
        &mut self,
        sid: ShipId,
        star: StarId,
        (x, y): (f64, f64),
        item: GearItem,
        quiet: bool,
    ) {
        let Some(st) = self.stars.get_mut(&star) else {
            return;
        };
        let seed = (st.seed as u32)
            .wrapping_mul(self.day)
            .wrapping_mul(item.id);
        // `Si[0, 360](z) = z mod 361`.
        let a = f64::from(seed % 361).to_radians();
        let at = (x + a.sin() * 100.0, y - a.cos() * 100.0);
        // Спасательную капсулу NPC не видят.
        let capsule = self
            .dead_pending
            .values()
            .any(|d| d.capsule == Some(item.id));
        let look = crate::look::SpaceItem {
            x: at.0,
            y: at.1,
            ..space_look(&item)
        };
        let Some(st) = self.stars.get_mut(&star) else {
            return;
        };
        if !capsule {
            st.ai.items.push(crate::aidata::AiItem {
                id: item.id,
                kind: item.kind,
                x: at.0,
                y: at.1,
                size: item.size,
                price: item.price,
                count: look.count,
            });
        }
        st.items.push(look);
        self.packed_master(&item, 0);
        self.ai.space_gear.insert(item.id, item.clone());
        self.dropped_near(sid, star, item, quiet);
    }

    /// На склад места: обитаемая планета; свой надетый корпус — нельзя (замена — [`World::swap_hull`]).
    fn put_to_storage(&mut self, sid: ShipId, id: u32) -> Result<(), Reject> {
        self.put_to_storage_rec(sid, id, true).map(|_| ())
    }

    /// [`World::put_to_storage`] с номером записи склада, где оказался предмет (стопка могла слиться с другой); `renew` —
    /// стопка ложится новой записью ([`World::renew_stack`]).
    pub(crate) fn put_to_storage_rec(
        &mut self,
        sid: ShipId,
        id: u32,
        renew: bool,
    ) -> Result<u32, Reject> {
        let pid = self.service_place(sid)?;
        let spot = self.find(sid, id, None).ok_or(Reject::NoItem)?;
        if self.item_at(sid, spot).kind == HULL {
            return Err(Reject::Hull);
        }
        // Предмет с запретом выброса на склад не положить.
        if self.item_at(sid, spot).no_drop {
            return Err(Reject::NoDrop);
        }
        let spot = self.taken_off(sid, spot).ok_or(Reject::NoItem)?;
        let item = self.take(sid, spot);
        let rid = self.store_from_hand(sid, pid, item, renew);
        self.refresh(sid);
        Ok(rid)
    }

    /// Предмет из руки — на склад игрока в месте `at`; стопка при `renew` — делением, прежняя запись уничтожена.
    pub(crate) fn store_from_hand(
        &mut self,
        sid: ShipId,
        at: Place,
        item: GearItem,
        renew: bool,
    ) -> u32 {
        let (item, old) = if renew {
            self.renew_stack(item)
        } else {
            (item, None)
        };
        let rid = self.store(sid, at, item);
        if let Some(old) = old {
            self.destroyed_gear(&old);
        }
        rid
    }

    /// Со склада места в трюм не надетым: корпус — только на склад, в трюм нельзя.
    fn take_from_storage(&mut self, sid: ShipId, id: u32) -> Result<(), Reject> {
        let pid = self.service_place(sid)?;
        let spot = self
            .find(sid, id, Some(pid))
            .filter(|s| matches!(s, Spot::Store(_)))
            .ok_or(Reject::NoItem)?;
        if self.item_at(sid, spot).kind == HULL {
            return Err(Reject::Hull);
        }
        // Из руки и сокращением — та же запись в конец трюма, без слияния.
        let item = self.take(sid, spot);
        self.put_in_hold(sid, item);
        Ok(())
    }

    /// Предмет склада в трюм корабля `sid` при «забрать всё» (`store_all.rs`): стопка сливается с первой годной стопкой
    /// трюма, прочее — в конец.
    fn stored_to_hold(&mut self, sid: ShipId, item: GearItem) {
        match self.stack_to_hold(sid, item) {
            Ok(Some(m)) => self.destroyed_gear(&m),
            Ok(None) => {}
            Err(item) => self.put_in_hold(sid, *item),
        }
    }

    /// Номера вещей набора со склада места, с последней записи к первой.
    pub(crate) fn storage_for_set(&self, sid: ShipId, ids: &[u32]) -> Vec<u32> {
        let Ok(pid) = self.service_place(sid) else {
            return Vec::new();
        };
        self.storage_recs(sid, (pid.kind, pid.id))
            .into_iter()
            .rev()
            .filter_map(|r| match r {
                store_cell::Rec::Item(i) => Some(self.stored_items[i].item.id),
                store_cell::Rec::Goods(_) => None,
            })
            .filter(|id| ids.contains(id))
            .collect()
    }

    /// После каждого события ищем следующую вещь на складе заново.
    pub(crate) fn storage_take(&mut self, sid: ShipId, id: u32) -> Option<GearItem> {
        let pid = self.service_place(sid).ok()?;
        let spot = self
            .find(sid, id, Some(pid))
            .filter(|s| matches!(s, Spot::Store(_)))?;
        (self.item_at(sid, spot).kind != HULL).then(|| self.take(sid, spot))
    }

    /// Замена корпуса со склада места: новый надет первым в списке, старый — на склад этого
    /// места; места снаряжения пересчитаны (лишнее снимается в трюм). Свой корпус с запретом выброса не заменяется, событий
    /// нет.
    pub(crate) fn swap_hull(&mut self, sid: ShipId, id: u32) -> Result<(), Reject> {
        let pid = self.service_place(sid)?;
        let spot = self
            .find(sid, id, Some(pid))
            .filter(|s| matches!(s, Spot::Store(_)))
            .ok_or(Reject::NoItem)?;
        let fixed = |s: &Ship| s.gear.equipment.iter().any(|i| i.kind == HULL && i.no_drop);
        if self.item_at(sid, spot).kind != HULL || self.ships.get(&sid).is_some_and(fixed) {
            return Err(Reject::NoSlot);
        }
        // Событие 41: К до смены, затем 35 (старый корпус на склад), затем П нового корпуса.
        let ev = self.act_ready().then(|| {
            let old = self
                .ships
                .get(&sid)
                .and_then(|s| s.gear.equipment.iter().find(|i| i.kind == HULL));
            let refs = |i: u32| {
                mv_script::Value::Dword(if i == 0 {
                    0
                } else {
                    crate::scripts::REF_ITEM | i
                })
            };
            (id, refs(id), refs(old.map_or(0, |o| o.id)))
        });
        let spot = match &ev {
            Some((_, o1, o2)) => {
                self.ship_note(
                    sid,
                    crate::scripts::events::ON_PLAYER_CHANGE_HULL,
                    o1.clone(),
                    o2.clone(),
                    0,
                );
                self.find(sid, id, Some(pid))
                    .filter(|s| matches!(s, Spot::Store(_)))
                    .ok_or(Reject::NoItem)?
            }
            None => spot,
        };
        let mut new = self.take(sid, spot);
        new.installed = true;
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        let old = s
            .gear
            .equipment
            .iter()
            .position(|i| i.kind == HULL)
            .map(|i| s.gear.equipment.remove(i));
        s.gear.equipment.insert(0, new);
        if let Some(mut old) = old {
            old.target = (0, 0);
            self.store_hull(sid, pid, old);
        }
        // Код нового корпуса — до нормализации мест и пересчёта.
        if let Some((id, o1, o2)) = ev {
            let f = crate::scripts::events::Fire::new(
                crate::scripts::events::ON_PLAYER_CHANGE_HULL,
                o1,
                o2,
                0,
            );
            self.link_event(id, sid, f);
        }
        self.fit_gear(sid);
        Ok(())
    }
}

impl World {
    /// Слот «продажа» у предмета: без привязки к скрипту — открыт, если
    /// нет запрета выброса; с привязкой — если стоит её флаг «можно продать», запрет
    /// выброса здесь не смотрят (он проверяется при продаже).
    pub fn sale_slot(&self, it: &GearItem) -> bool {
        self.ai
            .scripts
            .scripts
            .iter()
            .flat_map(|r| &r.items)
            .find(|l| it.id != 0 && l.id == it.id)
            .map_or(!it.no_drop, |l| l.sellable)
    }

    /// Предмет привязан к скрипту: за такой корпус зачёта при покупке нового нет.
    pub fn script_item(&self, id: u32) -> bool {
        (self.ai.scripts.scripts.iter()).any(|r| r.items.iter().any(|l| l.id == id))
    }

    /// Корабль — рейнджер: у него есть характер по карьере.
    pub fn is_ranger_ship(&self, s: &Ship) -> bool {
        crate::death::is_ranger(s)
    }

    /// Продажа: предмет корабля (надетый тоже) или склада места; свой надетый корпус — нельзя
    /// (корпус продаётся только со склада); запрет выброса — отказ; плохое отношение планеты — отказ. Деньги +=
    /// остаточная цена с навыком торговли. Снаряжение 42…68 владельцев 0…4 и 7 (кроме орудий «за узлы» и особого
    /// корпуса) уходит в конец магазина места, прочее исчезает.
    ///
    /// Слот «продажа» закрыт — тоже отказ: у предмета с привязкой к скрипту решает её флаг
    /// `CanSellItem`, а запрет выброса проверяется отдельно.
    fn sell_any(&mut self, sid: ShipId, id: u32, all: bool) -> Result<(), Reject> {
        let pid = self.service_place(sid)?;
        let spot = self.find(sid, id, Some(pid)).ok_or(Reject::NoItem)?;
        let it = self.item_at(sid, spot);
        if all && (self.bridge_mode(sid) > 0 || (it.installed && !matches!(spot, Spot::Store(_)))) {
            return Err(Reject::NoItem);
        }
        if it.kind == HULL && !matches!(spot, Spot::Store(_)) {
            return Err(Reject::Hull);
        }
        if it.no_drop || !self.sale_slot(it) {
            return Err(Reject::NoDrop);
        }
        self.bad_relation(sid)?;
        let it = self.item_at(sid, spot);
        let price = self.sell_price(&self.ships[&sid], it);
        let to_shop = (HULL..=WEAPON_LAST).contains(&it.kind)
            && matches!(it.owner, 0..=4 | 7)
            && !self.node_weapon(it)
            && !(it.kind == HULL && it.hull_kind == 9);
        let spot = self.taken_off(sid, spot).ok_or(Reject::NoItem)?;
        let mut item = self.take(sid, spot);
        // Корпус продаётся со склада с той отметкой, что была.
        item.installed &= item.kind == HULL;
        if !crate::countables::is_stack(item.kind) {
            self.trade_event(false, &item, price, (!all).then_some((pid.kind, pid.id)));
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.money = (i64::from(s.ai.money) + price).clamp(0, i64::from(u32::MAX)) as u32;
        }
        if to_shop {
            let shop = match pid.kind {
                0 => self.planets.get_mut(&pid.id).map(|p| &mut p.shop),
                _ => self.ships.get_mut(&pid.id).map(|s| &mut s.shop),
            };
            if let Some(shop) = shop {
                shop.push(item);
            }
            self.shop_regrid((pid.kind, pid.id));
        } else {
            // Продан и уничтожен — событие 40.
            self.destroyed_gear(&item);
        }
        // На экране станции и транклюкатора у игрока сменились только деньги.
        if self.station_screen(sid).is_none() {
            self.refresh(sid);
        }
        Ok(())
    }

    fn repair_all(
        &mut self,
        sid: ShipId,
        nodes: Option<bool>,
        hand: Option<u32>,
    ) -> Result<(), Reject> {
        // Место ремонта — планета с рынком или станция, к которой пристыкован.
        let at = self.service_place(sid)?;
        let place = (at.kind, at.id);
        self.bad_relation(sid)?;
        let licensed = self.repair_licensed(sid);
        let s = &self.ships[&sid];
        let mut total = 0i64;
        let mut fix = Vec::new();
        // Орудия «за узлы»: место в списке и цена.
        let mut node_fix: Vec<(usize, i64)> = Vec::new();
        for (i, it) in repair_equipment(&s.gear.equipment, hand) {
            let price = if it.kind == HULL {
                hull_repair_price_with(&self.rules.balance.factors, it)
            } else if it.installed
                && (43..=WEAPON_LAST).contains(&it.kind)
                && crate::planetcmd::needs_repair_with(&self.rules.balance.stores, it)
                && self.repair_known(s, it)
                && (licensed || !self.node_weapon(it))
            {
                repair_price_with(&self.rules.balance.factors, it)
            } else {
                0
            };
            if price <= 0 {
                continue;
            }
            total += price;
            if self.node_weapon(it) {
                node_fix.push((i, price));
            } else {
                fix.push(i);
            }
        }
        if fix.is_empty() && node_fix.is_empty() {
            return Err(Reject::NotNeeded);
        }
        if total > i64::from(s.ai.money) {
            return Err(Reject::NoMoney);
        }
        // Узлы — один расчёт на сумму цен этих орудий `У`: `max(1, Round(У · 0,0025))`, половина к чётному.
        let node_sum: i64 = node_fix.iter().map(|&(_, p)| p).sum();
        let need = ((node_sum as f64 * self.rules.balance.factors.workshop.nodes).round_ties_even()
            as i64)
            .max(1);
        let mut with_nodes = false;
        if !node_fix.is_empty() {
            let short = need > self.service_nodes(sid, place);
            let count = need;
            match nodes {
                None if short => return Err(Reject::AllNeedNodes(count)),
                None => return Err(Reject::AskAllNodes(count)),
                Some(yes) => with_nodes = yes && !short,
            }
        }
        if with_nodes {
            fix.extend(node_fix.iter().map(|&(i, _)| i));
        } else {
            total -= node_sum;
        }
        if fix.is_empty() {
            return Ok(());
        }
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        s.ai.money = (i64::from(s.ai.money) - total) as u32;
        for i in fix {
            let it = &mut s.gear.equipment[i];
            if it.kind == HULL {
                it.hp = it.size;
            } else {
                (it.condition, it.broken) = (100.0, false);
            }
        }
        if with_nodes {
            self.spend_service_nodes(sid, place, need);
        }
        if let Some(id) = hand {
            self.wear_after_all(sid, sid, id);
        }
        Ok(())
    }

    /// Лицензия на починку: без неё не чинятся артефакты и орудия 13…15. Лицензия есть на главной
    /// пиратской планете, у пиратской и научной базы, у кораблей с `_licensed` в ключе вида и у пристыкованных к ним.
    pub fn repair_licensed(&self, sid: ShipId) -> bool {
        let Some(s) = self.ships.get(&sid) else {
            return false;
        };
        let licensed = |ship: &Ship| {
            ship.ai.type_key.contains("_licensed")
                || (ship.is_station() && matches!(self.station_kind(ship.id), "PB" | "SB"))
        };
        licensed(s)
            || s.docked
                .and_then(|id| self.ships.get(&id))
                .is_some_and(licensed)
            || s.planet
                .and_then(|p| self.planets.get(&p))
                .is_some_and(|p| p.ai.main_pirate)
    }

    /// Узлы за починку орудия «за узлы»: `max(1, Round(ремонт · 0,0025))`; у прочих — 0. Орудие
    /// «за узлы» — по доступности описания, и своё орудие мода тоже.
    pub fn repair_nodes(&self, it: &GearItem) -> i64 {
        if !self.node_weapon(it) {
            return 0;
        }
        let cfg = &self.rules.balance.factors;
        ((repair_price_with(cfg, it) as f64 * cfg.workshop.nodes).round_ties_even() as i64).max(1)
    }
}

/// Место услуг игрока: вид места склада (0 — планета, 1 — станция) и номер планеты или станции.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub kind: u8,
    pub id: u32,
}

/// Маска номера места в байте «ячейка».
const PLACE: u8 = 0x7F;

/// Нормализация мест одного рода, см. [`World::normalize_places`].
fn normalize(list: &mut [GearItem], class: &dyn Fn(u8) -> bool, limit: u8) {
    let mut taken = vec![false; usize::from(limit)];
    for it in list.iter_mut().filter(|i| i.installed && class(i.kind)) {
        let k = usize::from(it.cell & PLACE);
        if k < taken.len() && !taken[k] {
            taken[k] = true;
            continue;
        }
        match taken.iter().position(|t| !t) {
            Some(j) => {
                taken[j] = true;
                it.cell = (it.cell & !PLACE) | j as u8;
            }
            None => {
                it.installed = false;
                it.target = (0, 0);
            }
        }
    }
}

/// Пункт 4 нормализации: не надетые предметы снаряжения с одинаковой ячейкой трюма — с конца
/// списка; ячейка, уже взятая предметом ближе к концу, меняется на наименьшую свободную. Артефакты не разводятся.
///
/// Корпус со снятым флагом «надет» сам не переезжает, но свою ячейку занимает.
pub(crate) fn spread_hold_cells(list: &mut [GearItem]) {
    let used: std::collections::BTreeSet<u8> = list
        .iter()
        .filter(|i| !i.installed)
        .map(|i| i.cell)
        .collect();
    let mut taken: std::collections::BTreeSet<u8> = (list.iter())
        .filter(|i| !i.installed && i.kind == HULL)
        .map(|i| i.cell)
        .collect();
    let mut moved = Vec::new();
    for (n, it) in list.iter().enumerate().rev() {
        if it.installed || it.kind == HULL {
            continue;
        }
        if !taken.insert(it.cell) {
            moved.push(n);
        }
    }
    for n in moved {
        let Some(free) = (0..=u8::MAX).find(|c| !used.contains(c) && !taken.contains(c)) else {
            return;
        };
        taken.insert(free);
        list[n].cell = free;
    }
}
