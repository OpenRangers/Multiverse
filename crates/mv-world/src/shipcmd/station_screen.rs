//! Экран корабля станции: после взноса модернизации (или у
//! спонсированной станции) игрок открывает обычный экран корабля на корабле станции. Склад — игрока у этой станции,
//! деньги — игрока; перенос игрок ↔ станция — только через склад.
//!
//! Команды экрана — те же, что у своего корабля, адресат — станция ([`World::station_screen`]):
//! - поставить в место (из трюма станции или со склада игрока у неё), снять с места в трюм станции;
//! - на склад игрока, со склада — в трюм станции;
//! - продать (станции же по остаточной цене с навыком игрока, деньги — игроку; снаряжение рас и пиратов — в её
//!   магазин), выбросить (предмет исчезает);
//! - починка предмета и полный ремонт снаряжения станции — платит игрок;
//! - «+» навыка (точность, манёвренность, техника) — за свободный опыт игрока: после подъёма опыт игрока := опыт
//!   станции.
//!
//! Запреты (`FormShip.RuinMoveItemInvalid`, [`Reject::RuinItem`]): снять с места двигатель и бак, у базы `CB` — ещё
//! захват; положить на склад, продать или выбросить предмет вида, которого у станции после этого не останется (бак,
//! двигатель, дроид, генератор защиты, любое орудие — по своему виду орудия). Корпус станции не продаётся и не
//! выбрасывается.
//!
//! Кооператив: экран станции открыт у одного игрока — у второго «занято» ([`Reject::TalkBusy`]).
//!
//! Лицо капитана станции: у станций лицо −1; при открытии экрана мир выбирает его
//! (`World::station_face`) и записывает в корабль.
//!
//! Зарядка и заправка станции — `super::refill`, платит игрок.
//!
//! Товар между трюмом станции и складом игрока у неё — как на своём корабле. Микромодуль
//! вживляется и в корпус. Корпус станции не снимается и не заменяется, «использовать» на экране станции нет, отношение станции экран не проверяет,
//! свой свободный опыт станции после «+» прежний.
//!
//! Выброс товара трюма станции в шлюз — уничтожается, как у своего корабля на месте.
//!
//! Вход и выход — события скриптов 24 / 25 станции и 27 / 28 игроку, как у экрана корабля.

use super::Place;
use crate::ai::buy::{artifact_repair_price_with, hull_repair_price_with, repair_price_with};
use crate::cmd::{Command, Reject};
use crate::model::*;
use crate::planetcmd::needs_repair_with;
use crate::speed::{ENGINE, HULL, TANK, WEAPON_FIRST, WEAPON_LAST};

/// Дроид, захват, генератор защиты.
const DROID: u8 = 47;
const HOOK: u8 = 48;
const DEFENSE: u8 = 49;
/// Знаков в имени транклюкатора.
const DRONE_NAME: usize = 30;

impl World {
    /// Имя своего транклюкатора, чей экран открыт: весь введённый
    /// текст, не больше 30 знаков; из одних пробелов — нельзя, перед аркадным боем — тоже.
    pub(crate) fn rename_drone(&mut self, sid: ShipId, name: &str) -> Result<(), Reject> {
        let st = (self.station_screen(sid))
            .filter(|&st| self.own_drone_here(sid, st))
            .ok_or(Reject::NoItem)?;
        if self.waits_for_arcade(sid) {
            return Err(Reject::InHyper);
        }
        let name: String = (name.chars())
            .filter(|c| !c.is_control())
            .take(DRONE_NAME)
            .collect();
        if name.trim().is_empty() {
            return Err(Reject::NoUse);
        }
        self.ships.get_mut(&st).ok_or(Reject::NoItem)?.name = name;
        Ok(())
    }

    fn own_drone_here(&self, sid: ShipId, id: ShipId) -> bool {
        let (Some(me), Some(d)) = (self.ships.get(&sid), self.ships.get(&id)) else {
            return false;
        };
        !me.hyper
            && !d.hyper
            && me.star == d.star
            && sid != id
            && d.look.dominator.is_none()
            && !d.ai.no_scan
            && d.ai.drone.as_ref().is_some_and(|a| a.master == sid)
            && ((me.planet.is_some() && me.planet == d.planet)
                || (me.docked.is_some() && me.docked == d.docked))
    }

    pub(crate) fn hangar_drone(
        &mut self,
        sid: ShipId,
        id: ShipId,
        pack: bool,
    ) -> Result<(), Reject> {
        self.ship_free(sid)?;
        if !self.own_drone_here(sid, id) {
            return Err(Reject::NoItem);
        }
        if self.station_screen(sid).is_some() {
            return Err(Reject::TalkBusy);
        }
        if pack {
            let at = self.service_place(sid)?;
            self.pack_drone_at(id, sid, Some(at));
            self.rebuild_storage(sid);
            self.refresh(sid);
            Ok(())
        } else {
            self.open_station_screen(sid, id)
        }
    }

    /// Станция у причала, свой транклюкатор в том же ангаре или корабль, показанный скриптом
    /// ([`World::script_shown_ship`]).
    pub fn station_screen(&self, sid: ShipId) -> Option<ShipId> {
        if let Some(x) = self.script_shown_ship(sid) {
            return Some(x);
        }
        let st = self.players.values().find(|p| p.ship == sid)?.ship_screen?;
        self.ships
            .get(&sid)
            .is_some_and(|s| s.docked == Some(st) || self.own_drone_here(sid, st))
            .then_some(st)
    }

    /// Корабль, чей предмет `id` возвращается из руки: экрана `screen`, а закрылся он раньше ответа сервера — свой, станция последнего экрана или свой транклюкатор рядом.
    pub(crate) fn hand_ship(&self, sid: ShipId, screen: ShipId, id: u32) -> ShipId {
        let has = |s: ShipId| self.find(s, id, None).is_some();
        if has(screen) || has(sid) {
            return if has(screen) { screen } else { sid };
        }
        let was = (self.players.values().find(|p| p.ship == sid))
            .and_then(|p| p.ship_screen_was)
            .filter(|&st| self.ships.get(&sid).is_some_and(|s| s.docked == Some(st)));
        was.into_iter()
            .chain(
                self.ships
                    .values()
                    .filter(|s| s.ai.drone.is_some())
                    .map(|s| s.id),
            )
            .find(|&s| has(s) && (Some(s) == was || self.own_drone_here(sid, s)))
            .unwrap_or(screen)
    }

    /// Другой игрок, который сейчас за экраном корабля станции `st`: он в сети и стоит у неё.
    pub(crate) fn screen_holder(&self, sid: ShipId, st: ShipId) -> Option<&Player> {
        (self.players.values()).find(|p| {
            p.ship != sid
                && p.ship_screen == Some(st)
                && !self.absent(p.ship)
                && self.station_screen(p.ship) == Some(st)
        })
    }

    /// Открыть экран корабля станции `st` игроку корабля `sid`: у другого игрока он уже открыт —
    /// «занято».
    pub(crate) fn open_station_screen(&mut self, sid: ShipId, st: ShipId) -> Result<(), Reject> {
        let me = self
            .players
            .iter()
            .find(|(_, p)| p.ship == sid)
            .map(|(id, _)| *id)
            .ok_or(Reject::NoPlayer)?;
        if self.screen_holder(sid, st).is_some() {
            return Err(Reject::TalkBusy);
        }
        if let Some(p) = self.players.get_mut(&me) {
            p.ship_screen = Some(st);
            p.ship_screen_was = Some(st);
        }
        self.station_face(st, sid);
        Ok(())
    }

    /// Портрет корабля `ship` в рейтинге показан игроку `player`: лицо −1 выбирается в
    /// момент, когда экран впервые берёт портрет, — при открытии у трёх выдающихся (торговец, воин, пират), потом у
    /// раскрытой строки; правило выбора — `World::pick_face`. `true` — лицо поставлено.
    pub fn rating_face(&mut self, player: crate::PlayerId, ship: ShipId) -> bool {
        let Some(sid) = self.players.get(&player).map(|p| p.ship) else {
            return false;
        };
        let before = self.ships.get(&ship).map(|s| s.ai.face);
        self.pick_face(ship, sid);
        self.ships.get(&ship).map(|s| s.ai.face) != before
    }

    /// Лицо капитана станции `st` при открытии её экрана игроком корабля `sid`.
    pub(crate) fn station_face(&mut self, st: ShipId, sid: ShipId) {
        self.pick_face(st, sid);
    }

    /// Лицо капитана корабля `st` при первом показе его портрета игроку корабля `sid`: лицо < 0 — роль по виду (рейнджер `R`, военный
    /// `W`, пират `P`, транспорт `T`, лайнер `L`, дипломат `D`, станция и прочие `L`; доминатор, дрон и игрок — без
    /// лица); кандидаты — портреты `Data.StyleFace<раса пилота>` с буквой роли по порядку, без лица игрока той
    /// же расы; у каждого — сколько кораблей той же расы уже носят его лицо (корабль — первому совпавшему); берётся
    /// наименьший счёт, при равенстве — первый. Тяг нет. Корабли — все корабли мира: списки звёзд и военные списков
    /// воинов планет у нас одни и те же корабли.
    pub(crate) fn pick_face(&mut self, st: ShipId, sid: ShipId) {
        use crate::ai::view::{
            LABEL_DOMINATOR, LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT,
        };
        let Some(s) = self
            .ships
            .get(&st)
            .filter(|s| s.ai.face < 0 && !s.human && s.player.is_none())
        else {
            return;
        };
        let role = if s.is_station() {
            'L'
        } else {
            match s.look.label {
                LABEL_RANGER => 'R',
                LABEL_MILITARY => 'W',
                LABEL_PIRATE => 'P',
                LABEL_TRANSPORT => ['T', 'L', 'D'][usize::from(s.ai.sub_kind.min(2))],
                LABEL_DOMINATOR | crate::drone::LABEL_TRANCLUCATOR => return,
                _ => 'L',
            }
        };
        let race = s.race;
        let Some(list) = usize::try_from(race)
            .ok()
            .and_then(|r| self.rules.faces.get(r))
        else {
            return;
        };
        let mine = self
            .ships
            .get(&sid)
            .filter(|m| m.race == race)
            .map(|m| m.ai.face);
        let cands: Vec<i32> = list
            .iter()
            .filter(|(n, roles)| roles.contains(role) && Some(*n) != mine)
            .map(|(n, _)| *n)
            .collect();
        let mut count = vec![0u32; cands.len()];
        for x in self.ships.values().filter(|x| x.race == race) {
            if let Some(i) = cands.iter().position(|&c| c == x.ai.face) {
                count[i] += 1;
            }
        }
        let Some(i) = (0..cands.len()).min_by_key(|&i| count[i]) else {
            return;
        };
        if let Some(s) = self.ships.get_mut(&st) {
            s.ai.face = cands[i];
        }
    }

    /// Команда экрана корабля станции `st` игрока `sid`; `None` — не команда экрана корабля.
    pub(crate) fn station_ship_command(
        &mut self,
        sid: ShipId,
        st: ShipId,
        cmd: &Command,
    ) -> Option<Result<(), Reject>> {
        let r = match *cmd {
            Command::Place { id, slot } => self.st_place(sid, st, id, slot),
            Command::Install { id, on } => self.st_install(sid, st, id, on),
            Command::ToStorage { id } => self.st_to_storage(sid, st, id, true).map(|_| ()),
            // Из руки в ячейку склада, часть стопки и товар на предмет: трюм — корабля экрана, склад — игрока.
            Command::StoreAt { id, cell } => self.store_at(sid, st, id, cell),
            Command::PlaceStored { id, slot } => self.place_stored(sid, st, id, slot),
            Command::StoreShift { cell } => self.store_shift(sid, cell),
            Command::GoodsStoreAt { kind, count, cell } => {
                self.goods_store_at(sid, st, kind, count, cell)
            }
            Command::StackPart { id, count, op } => self.stack_part(sid, st, id, count, op),
            Command::GoodsOnItem {
                kind,
                count,
                target,
                store,
            } => self.goods_on_item(sid, st, kind, count, target, store),
            Command::FromStorage { id } => self.st_from_storage(sid, st, id),
            // Из руки продаётся и взятое со склада игрока.
            Command::SellItem { id } => self.st_sell_held(sid, st, id),
            Command::SellHoldItem { ship, id } if ship == st => self.st_sell(sid, st, id, true),
            Command::SellHoldItem { .. } => Err(Reject::NoItem),
            Command::SellGoods { kind, count } => self.sell_goods_from(sid, st, kind, count),
            // Товар из руки продаёт трюм игрока, там же остаток.
            Command::SellHandGoods { kind, count, store } => {
                self.sell_hand_goods(sid, st, kind, count, store)
            }
            Command::HandBack { id, slot } => self.hand_back(self.hand_ship(sid, st, id), id, slot),
            // Предмет из руки на предмет станции: события 19 и 20 — кораблю экрана, перелив — и со
            // склада игрока.
            Command::ItemOnItem { hand, target } => self.item_onto(sid, st, hand, target, false),
            Command::HoldPut { hand, target } => self.hold_put(sid, st, hand, target),
            // «Всё» — только на корабле игрока и его транклюкаторе.
            Command::AllFromStorage { hand } if self.own_drone_here(sid, st) => {
                self.all_from_storage(sid, st, hand)
            }
            Command::AllToStorage { hand } if self.own_drone_here(sid, st) => {
                self.all_to_storage(sid, st, hand)
            }
            Command::Drop { id } => self.st_drop(sid, st, id),
            Command::RepairItem { id, nodes } => {
                self.with_stored(sid, st, id, |w| w.st_repair_item(sid, st, id, nodes))
            }
            Command::RepairAll { hand, nodes } => self.st_repair_all(sid, st, nodes, hand),
            Command::RaiseSkill { skill } => self.st_raise(sid, st, skill),
            // Зарядка и заправка станции — за деньги игрока.
            Command::Refill { id, n } => self.refill(sid, st, id, n),
            Command::LoadAll { hold, except } => self.load_all(sid, st, hold, except),
            // Товар между трюмом станции и складом игрока — как на своём корабле.
            Command::GoodsToStorage { kind, count } => {
                self.goods_to_storage_from(sid, st, kind, count)
            }
            Command::GoodsFromStorage { kind, count } => {
                self.goods_from_storage_to(sid, st, kind, count)
            }
            Command::DropGoods { kind, count } => self.drop_station_goods(st, kind, count),
            // Микромодуль из руки — в предмет или корпус корабля экрана.
            Command::Implant { module, item } => self.implant(sid, st, module, item),
            // Склад — игрока, чей бы экран ни был открыт; в режиме мостика продажи со склада нет.
            Command::SellStoredGoods { kind, count } if self.bridge_mode(sid) == 0 => {
                self.sell_stored_goods(sid, kind, count)
            }
            Command::SwapHull { .. }
            | Command::UseItem { .. }
            | Command::AllFromStorage { .. }
            | Command::AllToStorage { .. }
            | Command::SellStoredGoods { .. } => Err(Reject::NoSlot),
            _ => return None,
        };
        if r.is_ok() {
            self.refresh(st);
            self.storage_changed(sid, cmd);
        }
        Some(r)
    }

    /// «+» навыка станции: станция тратит свободный опыт игрока — подъём по правилам
    /// корабля (у станции только точность, манёвренность, техника) с опытом игрока, затем опыт игрока := оставшийся;
    /// свой опыт станции прежний.
    fn st_raise(&mut self, sid: ShipId, st: ShipId, skill: u8) -> Result<(), Reject> {
        let exp = self.ships.get(&sid).ok_or(Reject::NoPlayer)?.ai.free_exp;
        let own = {
            let s = self.ships.get_mut(&st).ok_or(Reject::NoItem)?;
            std::mem::replace(&mut s.ai.free_exp, exp)
        };
        let r = self.raise_skill(st, skill);
        let left = self
            .ships
            .get_mut(&st)
            .map_or(exp, |s| std::mem::replace(&mut s.ai.free_exp, own));
        if r.is_ok()
            && let Some(s) = self.ships.get_mut(&sid)
        {
            s.ai.free_exp = left;
        }
        r
    }

    /// У транклюкатора и корабля, показанного скриптом, склад общий с игроком в месте стоянки.
    fn st_at(&self, sid: ShipId, st: ShipId) -> Result<Place, Reject> {
        if self.own_drone_here(sid, st) || self.script_shown_ship(sid) == Some(st) {
            self.service_place(sid)
        } else {
            Ok(Place { kind: 1, id: st })
        }
    }

    /// Номер записи склада игрока `sid` у станции `st` с предметом `id`.
    fn st_stored(&self, sid: ShipId, st: ShipId, id: u32) -> Option<usize> {
        let at = self.st_at(sid, st).ok()?;
        let mates = self.store_mates(sid);
        self.stored_items.iter().position(|x| {
            mates.contains(&x.ship)
                && x.place_kind == at.kind
                && x.place == at.id
                && x.item.id == id
        })
    }

    /// Предмет станции по номеру: (вид, надет, артефакт).
    fn st_item(&self, st: ShipId, id: u32) -> Option<&GearItem> {
        let s = self.ships.get(&st)?;
        s.gear
            .equipment
            .iter()
            .chain(&s.gear.artifacts)
            .find(|i| i.id == id)
    }

    /// Запрет «не останется ни одного»: бак, двигатель, дроид, генератор защиты, орудие любого вида — других
    /// у станции нет; имя предмета — для окна `RuinMoveItemInvalid`.
    fn st_last_of_kind(&self, st: ShipId, id: u32) -> Result<(), Reject> {
        let Some(it) = self.st_item(st, id) else {
            return Ok(());
        };
        let kind = it.kind;
        let drone = self.st_is_drone(st);
        if it.installed
            && (matches!(kind, TANK | ENGINE)
                || (!drone && kind == HOOK && self.station_kind(st) == "CB"))
        {
            return Err(Reject::RuinItem(self.item_name(it)));
        }
        self.st_needs_kind(st, it)
    }

    fn st_is_drone(&self, st: ShipId) -> bool {
        self.ships[&st].look.label == crate::drone::LABEL_TRANCLUCATOR
    }

    /// Предмет руки `it` нужен кораблю экрана `st`: других такого вида у него нет, ни надетых, ни в трюме.
    fn st_needs_kind(&self, st: ShipId, it: &GearItem) -> Result<(), Reject> {
        let (kind, id, drone) = (it.kind, it.id, self.st_is_drone(st));
        let weapon = (WEAPON_FIRST..=WEAPON_LAST).contains(&kind);
        let guarded = matches!(kind, TANK | ENGINE)
            || (!drone && (matches!(kind, DROID | DEFENSE) || weapon));
        if !guarded {
            return Ok(());
        }
        let others = self.ships[&st].gear.equipment.iter().any(|i| {
            i.id != id
                && (i.kind == kind || (weapon && (WEAPON_FIRST..=WEAPON_LAST).contains(&i.kind)))
        });
        if others {
            Ok(())
        } else {
            Err(Reject::RuinItem(self.item_name(it)))
        }
    }

    /// Вынуть предмет станции (снаряжение или артефакт); надетому — событие 45 ([`World::taken_off`]).
    fn st_take(&mut self, st: ShipId, id: u32) -> Option<GearItem> {
        let spot = self.find(st, id, None)?;
        self.taken_off(st, spot)?;
        let s = self.ships.get_mut(&st)?;
        let mut it = if let Some(i) = s.gear.equipment.iter().position(|x| x.id == id) {
            s.gear.equipment.remove(i)
        } else {
            let i = s.gear.artifacts.iter().position(|x| x.id == id)?;
            s.gear.artifacts.remove(i)
        };
        it.installed = false;
        it.target = (0, 0);
        Some(it)
    }

    /// Поставить в место станции: предмет со склада игрока сначала кладётся в трюм станции; место — как у своего корабля
    /// (`place`). Отказ — на склад возвращается та же запись: свой хозяин (общий склад партии), ячейка и порядок.
    pub(super) fn st_place(
        &mut self,
        sid: ShipId,
        st: ShipId,
        id: u32,
        slot: u8,
    ) -> Result<(), Reject> {
        let row = (self.st_stored(sid, st, id)).map(|i| (i, self.stored_items.remove(i)));
        if let Some((_, row)) = &row {
            self.put_in_hold(st, row.item.clone());
        } else if self.st_item(st, id).is_none() {
            return Err(Reject::NoItem);
        }
        let r = self.place(st, id, slot);
        if r.is_err()
            && let Some((i, mut row)) = row
            && let Some(it) = self.st_take(st, id)
        {
            row.item = it;
            let i = i.min(self.stored_items.len());
            self.stored_items.insert(i, row);
        }
        r
    }

    /// С места корабля экрана `st` не снимаются двигатель и бак, у базы `CB` ещё и захват.
    pub(super) fn st_fixed(&self, st: ShipId, it: &GearItem) -> Result<(), Reject> {
        let cb = self.station_kind(st) == "CB";
        if matches!(it.kind, ENGINE | TANK) || (cb && it.kind == HOOK) {
            return Err(Reject::RuinItem(self.item_name(it)));
        }
        Ok(())
    }

    /// Надеть (в первое подходящее место) или снять с места в трюм станции: двигатель, бак, у базы `CB` захват — не
    /// снимаются.
    pub(super) fn st_install(
        &mut self,
        sid: ShipId,
        st: ShipId,
        id: u32,
        on: bool,
    ) -> Result<(), Reject> {
        let it = self.st_item(st, id).ok_or(Reject::NoItem)?;
        if it.kind == HULL {
            return Err(Reject::Hull);
        }
        if on {
            return self.st_place(sid, st, id, 0);
        }
        if !it.installed {
            return Err(Reject::NotNeeded);
        }
        self.st_fixed(st, it)?;
        // Прошедшее через руку — в конец списка.
        let art = super::ARTIFACTS.contains(&it.kind);
        let it = self.st_take(st, id).ok_or(Reject::NoItem)?;
        let g = &mut self.ships.get_mut(&st).ok_or(Reject::NoPlayer)?.gear;
        if art {
            g.artifacts.push(it);
        } else {
            g.equipment.push(it);
        }
        Ok(())
    }

    /// Предмет станции — на склад игрока у неё; с запретом выброса — нельзя. Итог — номер записи склада
    /// (стопка могла слиться с другой); `renew` — стопка ложится новой записью ([`World::renew_stack`]).
    pub(super) fn st_to_storage(
        &mut self,
        sid: ShipId,
        st: ShipId,
        id: u32,
        renew: bool,
    ) -> Result<u32, Reject> {
        let it = self.st_item(st, id).ok_or(Reject::NoItem)?;
        if it.kind == HULL {
            return Err(Reject::Hull);
        }
        if it.no_drop {
            return Err(Reject::NoDrop);
        }
        self.st_last_of_kind(st, id)?;
        let at = self.st_at(sid, st)?;
        let it = self.st_take(st, id).ok_or(Reject::NoItem)?;
        Ok(self.store_from_hand(sid, at, it, renew))
    }

    /// Со склада игрока у станции — в трюм станции.
    pub(super) fn st_from_storage(
        &mut self,
        sid: ShipId,
        st: ShipId,
        id: u32,
    ) -> Result<(), Reject> {
        let i = self.st_stored(sid, st, id).ok_or(Reject::NoItem)?;
        if self.stored_items[i].item.kind == HULL {
            return Err(Reject::Hull);
        }
        let it = self.stored_items.remove(i).item;
        self.put_in_hold(st, it);
        Ok(())
    }

    /// Продать предмет руки: корабля экрана — [`World::st_sell`], взятый со склада игрока — как на своём экране, но нужное
    /// кораблю экрана не продаётся.
    pub(super) fn st_sell_held(&mut self, sid: ShipId, st: ShipId, id: u32) -> Result<(), Reject> {
        if self.st_item(st, id).is_none()
            && let Some(i) = self.st_stored(sid, st, id)
        {
            self.st_needs_kind(st, &self.stored_items[i].item)?;
            return self.sell_any(sid, id, false);
        }
        self.st_sell(sid, st, id, false)
    }

    /// Продать предмет станции ей же: остаточная цена с навыком торговли игрока, деньги — игроку; снаряжение
    /// 42…68 рас и пиратов (кроме орудий «за узлы» и особого корпуса) — в магазин станции.
    fn st_sell(&mut self, sid: ShipId, st: ShipId, id: u32, all: bool) -> Result<(), Reject> {
        let it = self.st_item(st, id).ok_or(Reject::NoItem)?;
        if it.kind == HULL {
            return Err(Reject::Hull);
        }
        if it.no_drop || !self.sale_slot(it) {
            return Err(Reject::NoDrop);
        }
        if all {
            if it.installed {
                return Err(Reject::NoItem);
            }
        } else {
            self.st_last_of_kind(st, id)?;
        }
        let at = self.service_place(sid)?;
        self.bad_relation(sid)?;
        let me = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let it = self.st_item(st, id).ok_or(Reject::NoItem)?;
        let price = self.sell_price(me, it);
        let to_shop = (HULL..=WEAPON_LAST).contains(&it.kind)
            && matches!(it.owner, 0..=4 | 7)
            && !self.node_weapon(it);
        let item = self.st_take(st, id).ok_or(Reject::NoItem)?;
        if !crate::countables::is_stack(item.kind) {
            self.trade_event(false, &item, price, (!all).then_some((at.kind, at.id)));
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.money = (i64::from(s.ai.money) + price).clamp(0, i64::from(u32::MAX)) as u32;
        }
        if to_shop {
            let shop = match at.kind {
                0 => self.planets.get_mut(&at.id).map(|p| &mut p.shop),
                _ => self.ships.get_mut(&at.id).map(|s| &mut s.shop),
            };
            if let Some(shop) = shop {
                shop.push(item);
            }
            self.shop_regrid((at.kind, at.id));
        } else {
            // Продан и уничтожен — событие 40.
            self.destroyed_gear(&item);
        }
        Ok(())
    }

    /// Выбросить предмет руки: станции — или взятый со склада игрока `sid` у неё. Здесь он
    /// уничтожается (событие 40).
    pub(super) fn st_drop(&mut self, sid: ShipId, st: ShipId, id: u32) -> Result<(), Reject> {
        if self.st_item(st, id).is_none()
            && let Some(i) = self.st_stored(sid, st, id)
        {
            return self.st_drop_stored(st, i);
        }
        let it = self.st_item(st, id).ok_or(Reject::NoItem)?;
        if it.kind == HULL {
            return Err(Reject::Hull);
        }
        if it.no_drop {
            return Err(Reject::NoDrop);
        }
        self.st_last_of_kind(st, id)?;
        if let Some(it) = self.st_take(st, id) {
            self.destroyed_gear(&it);
        }
        Ok(())
    }

    /// Выбросить запись склада `i` с экрана корабля `st`: правила корабля экрана — вид, которого у него нет ни одного, не
    /// выбросить.
    fn st_drop_stored(&mut self, st: ShipId, i: usize) -> Result<(), Reject> {
        let it = &self.stored_items[i].item;
        if it.kind == HULL {
            return Err(Reject::Hull);
        }
        if it.no_drop {
            return Err(Reject::NoDrop);
        }
        self.st_needs_kind(st, it)?;
        let it = self.stored_items.remove(i).item;
        self.destroyed_gear(&it);
        Ok(())
    }

    /// Слот «починка», артефакт `k` корабля экрана — отказы и цена, как у своего; знание и
    /// деньги — игрока.
    fn st_repair_artifact(&mut self, sid: ShipId, st: ShipId, k: usize) -> Result<(), Reject> {
        let me = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let it = &self.ships[&st].gear.artifacts[k];
        if !needs_repair_with(&self.rules.balance.stores, it) {
            return Err(Reject::NotNeeded);
        }
        if !self.repair_known(me, it) {
            return Err(Reject::TooAdvanced);
        }
        if !self.repair_licensed(sid) {
            return Err(Reject::NoLicense);
        }
        let price = artifact_repair_price_with(&self.rules.balance.factors, it);
        let money = i64::from(me.ai.money);
        if price > money {
            return Err(Reject::NoMoney);
        }
        let id = it.id;
        if let Some(me) = self.ships.get_mut(&sid) {
            me.ai.money = (money - price) as u32;
        }
        if let Some(s) = self.ships.get_mut(&st) {
            let it = &mut s.gear.artifacts[k];
            (it.condition, it.broken) = (100.0, false);
        }
        self.wear_from_hand(st, id);
        Ok(())
    }

    /// Слот «починка», снаряжение `id` корабля экрана: отказы, цена и орудия «за узлы» — как у
    /// своего корабля. Платит и знает технику игрок; узлы — протоплазма трюма
    /// корабля экрана и склада игрока у этого места. Починенный предмет сам встаёт на место.
    fn st_repair_item(
        &mut self,
        sid: ShipId,
        st: ShipId,
        id: u32,
        nodes: bool,
    ) -> Result<(), Reject> {
        self.bad_relation(sid)?;
        let s = self.ships.get(&st).ok_or(Reject::NoPlayer)?;
        if let Some(k) = s.gear.artifacts.iter().position(|a| a.id == id) {
            return self.st_repair_artifact(sid, st, k);
        }
        let me = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let (i, it) = (s.gear.equipment.iter().enumerate())
            .find(|(_, i)| i.id == id)
            .ok_or(Reject::NotNeeded)?;
        let factors = &self.rules.balance.factors;
        let price = if it.kind == HULL {
            hull_repair_price_with(factors, it)
        } else if ((43..=WEAPON_LAST).contains(&it.kind)
            || it.kind == crate::storage_page::SATELLITE)
            && needs_repair_with(&self.rules.balance.stores, it)
        {
            if !self.repair_known(me, it) {
                return Err(Reject::TooAdvanced);
            }
            repair_price_with(factors, it)
        } else {
            0
        };
        if price <= 0 {
            return Err(Reject::NotNeeded);
        }
        if self.node_weapon(it) && !self.repair_licensed(st) {
            return Err(Reject::NoLicense);
        }
        let money = i64::from(me.ai.money);
        if price > money {
            return Err(Reject::NoMoney);
        }
        let need = self.repair_nodes(it);
        let at = self.service_place(sid)?;
        let place = (at.kind, at.id);
        let have = self.service_nodes_of(st, sid, place);
        if i64::from(need) > have {
            let short = (i64::from(need) - have).clamp(0, i64::from(u16::MAX));
            return Err(Reject::NeedNodes(short as u16));
        }
        if need > 0 && !nodes {
            return Err(Reject::AskNodes(need, id));
        }
        self.st_repaired(sid, st, &[i], price);
        self.spend_service_nodes_of(st, sid, place, i64::from(need));
        self.wear_from_hand(st, id);
        Ok(())
    }

    /// «Полный ремонт» корабля экрана, как у своего корабля:
    /// надетое и корпус; знание техники — корабля экрана, деньги — игрока, орудия «за узлы» — при лицензии места, их
    /// узлы — одним вопросом. Предмет в руке `hand` не чинится, а после починки надевается.
    fn st_repair_all(
        &mut self,
        sid: ShipId,
        st: ShipId,
        nodes: Option<bool>,
        hand: Option<u32>,
    ) -> Result<(), Reject> {
        self.bad_relation(sid)?;
        let licensed = self.repair_licensed(st);
        let s = self.ships.get(&st).ok_or(Reject::NoPlayer)?;
        let factors = &self.rules.balance.factors;
        let mut total = 0i64;
        let mut fix = Vec::new();
        let (mut node_fix, mut node_sum) = (Vec::new(), 0i64);
        for (i, it) in s.gear.equipment.iter().enumerate() {
            if it.kind != HULL && Some(it.id) == hand {
                continue;
            }
            let price = if it.kind == HULL {
                hull_repair_price_with(factors, it)
            } else if (43..=WEAPON_LAST).contains(&it.kind)
                && it.installed
                && needs_repair_with(&self.rules.balance.stores, it)
                && self.repair_known(s, it)
                && (licensed || !self.node_weapon(it))
            {
                repair_price_with(factors, it)
            } else {
                0
            };
            if price <= 0 {
                continue;
            }
            total += price;
            if self.node_weapon(it) {
                node_sum += price;
                node_fix.push(i);
            } else {
                fix.push(i);
            }
        }
        if fix.is_empty() && node_fix.is_empty() {
            return Err(Reject::NotNeeded);
        }
        if total > i64::from(self.ships.get(&sid).ok_or(Reject::NoPlayer)?.ai.money) {
            return Err(Reject::NoMoney);
        }
        if !node_fix.is_empty() {
            let at = self.service_place(sid)?;
            let place = (at.kind, at.id);
            let need = ((node_sum as f64 * factors.workshop.nodes).round_ties_even() as i64).max(1);
            let short = need > self.service_nodes_of(st, sid, place);
            let count = need.clamp(0, i64::from(u16::MAX)) as u16;
            match nodes {
                None if short => return Err(Reject::AllNeedNodes(count)),
                None => return Err(Reject::AskAllNodes(count)),
                Some(true) if !short => {
                    fix.append(&mut node_fix);
                    self.st_repaired(sid, st, &fix, total);
                    self.spend_service_nodes_of(st, sid, place, need);
                    fix.clear();
                    total = 0;
                    if let Some(id) = hand {
                        self.wear_after_all(sid, st, id);
                    }
                }
                Some(_) => total -= node_sum,
            }
        }
        if fix.is_empty() {
            return Ok(());
        }
        self.st_repaired(sid, st, &fix, total);
        if let Some(id) = hand {
            self.wear_after_all(sid, st, id);
        }
        Ok(())
    }

    /// Предметы `fix` (номера в списке снаряжения) корабля экрана починены, `price` снято у игрока.
    fn st_repaired(&mut self, sid: ShipId, st: ShipId, fix: &[usize], price: i64) {
        if let Some(me) = self.ships.get_mut(&sid) {
            me.ai.money = (i64::from(me.ai.money) - price).max(0) as u32;
        }
        let Some(s) = self.ships.get_mut(&st) else {
            return;
        };
        for &i in fix {
            let it = &mut s.gear.equipment[i];
            if it.kind == HULL {
                it.hp = it.size;
            } else {
                (it.condition, it.broken) = (100.0, false);
            }
        }
    }
}
