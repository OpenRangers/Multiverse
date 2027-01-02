//! Дрон-транклюкатор игрока в мире: выпуск из
//! артефакта вида 25 в космосе, сутки дрона, приказы из разговора, возврат в хозяина.
//!
//! - **Выпуск**: в обычном космосе — запись дрона из предмета, в 100 от хозяина, приказ «следование за хозяином», флаги сняты; на обитаемой планете или у станции — в
//!   ангар места ([`World::hangar_takes_drone`]), иначе, как и в гипере, отказ «FormShip.NotUseTranclucator».
//! - **Сутки** (после решений ИИ звезды): хозяин ушёл из звезды — «следовать» снимается; с «следовать» и хозяином
//!   ближе 5 — возврат в хозяина (артефакт в трюм хозяина, свободный груз — тоже); на планете или у станции — сдача
//!   груза и взлёт (дрон без хозяина-игрока стоит); в космосе — «искать» (подбор: в радиусе захвата — в список подбора, дальний — полёт к нему, абсолютно), «следовать»
//!   (за хозяином, режим 0), иначе свободный полёт (за врагом, за хозяином или его целью, к планете хозяина, в
//!   случайную точку — тяги ГПСЧ дрона).
//! - **Разговор**: «атакуй <цель>» и «атакуй вместе» (дрон всегда согласен —
//!   совместная атака), «искать предметы» / «прекратить», «настройки», «сбросить груз», «садись на …» и «сдай груз на
//!   …» (цель посадки игрока), «ко мне», «вернись»; ответ дрона и строка «всем» (другие дроны игрока в звезде в
//!   обычном космосе получают те же флаги и приказ).
//! - **Настройки**: права сбора 1…6, места сдачи (планеты, станции), автоукладка — переключатели с экраном заново.
//! - **На планете или у станции** (планета рас 0…4 или пиратов, станция): «сдавать при посадке» — дрон артефактом на
//!   склад игрока в этом месте вместе со свободным грузом; иначе свободный груз — на склад и взлёт. В космосе «искать»
//!   с грузом и без подбора — посадка на ближайшее разрешённое место с отношением к хозяину ≥ 30, абсолютно.
//!
//! Порядок расчёта в партии:
//! - снаряжение, автоукладка и перегруз — `drone_gear.rs`;
//! - дрон, чья запись есть в предмете сейва — из записи
//!   (`World::drone_records`, загрузчик или генерация предмета). Для старых слепков без записи дрон создаётся при выпуске;
//! - сутки дрона проходят во всех звёздах после решений ИИ;
//! - событие 46 «упаковка» при сдаче на месте — второму кораблю, хозяину, если он игрок;
//!   иначе — игроку скриптов.

use crate::ai::items::{free_space, hook_power, pickup_point};
use crate::ai::rng::ShipRng;
use crate::ai::view::View;
use crate::cmd::Reject;
use crate::model::*;
use crate::ship_talk::{ShipAct, ShipLine, ShipTalk};
use serde::{Deserialize, Serialize};

/// Метка корабля «транклюкатор».
pub const LABEL_TRANCLUCATOR: u8 = 5;
/// Вид артефакта-транклюкатора.
pub const ART_TRANCLUCATOR: u8 = 25;
/// Мест ангара для других кораблей.
pub(crate) const HANGAR_PLACES: usize = 8;
/// Захват.
const HOOK: u8 = 48;

/// Дрон-транклюкатор: хозяин, флаги, права сбора (0 прочее, 1 артефакты, 2 микромодули, 3 снаряжение,
/// 4 хлам, 5 товары, 6 счётные) и сдачи (планеты, станции); предмет, из которого выпущен (вернётся при упаковке).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DroneInfo {
    pub master: ShipId,
    pub follow: bool,
    pub seek: bool,
    pub collect: [bool; 7],
    pub land: [bool; 2],
    /// Автоукладка («разрешено менять оборудование»).
    #[serde(default)]
    pub arrange: bool,
    /// «Сдавать при посадке»: на планете или у станции — артефактом на склад игрока.
    #[serde(default)]
    pub store: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<Box<GearItem>>,
}

impl Default for DroneInfo {
    fn default() -> Self {
        DroneInfo {
            master: 0,
            follow: false,
            seek: false,
            collect: [false; 7],
            land: [true, false],
            arrange: false,
            store: false,
            item: None,
        }
    }
}

/// Право сбора для вида предмета в космосе: товар 5, артефакт 1 (транклюкатор — никогда), микромодуль 2,
/// счётный 6, хлам 4, снаряжение 3, прочее 0.
fn right_of(kind: u8) -> Option<usize> {
    use crate::item_look::{MODULE, USELESS};
    match kind {
        0..=7 => Some(5),
        ART_TRANCLUCATOR => None,
        8..=41 => Some(1),
        MODULE => Some(2),
        k if crate::countables::is_stack(k) => Some(6),
        USELESS => Some(4),
        crate::speed::TANK..=68 => Some(3),
        _ => Some(0),
    }
}

/// Коды ответов дрону ([`crate::ship_talk::ShipAct::Drone`]).
pub const SEEK: u8 = 0;
pub const STOP: u8 = 1;
pub const TO_ME: u8 = 2;
pub const RETURN: u8 = 3;
pub const DROP: u8 = 4;
pub const LAND: u8 = 5;
pub const STORE: u8 = 6;
pub const OPTIONS: u8 = 7;
pub const FOR_ALL: u8 = 8;
/// Переключатели настроек: право сбора `COLLECT + 1…6`, место сдачи `LAND_AT + 0…1`, автоукладка.
pub const COLLECT: u8 = 10;
pub const LAND_AT: u8 = 20;
pub const ARRANGE: u8 = 30;

/// Ответ показывает экран настроек — вход или переключатель: прокрутка ответов остаётся.
pub(crate) fn shows_options(n: u8) -> bool {
    n == OPTIONS || n > COLLECT
}

/// Цвета строк настроек: «запретить» — красная, «разрешить» — зелёная.
const RED: &str = "255,0,0";
const GREEN: &str = "45,105,45";

/// Строка цвета `c` с подстановкой `name` жёлтым вместо метки `tag`.
fn paint(c: &str, text: &str, tag: &str, name: &str) -> String {
    let Some((pre, post)) = text.split_once(tag).filter(|_| !tag.is_empty()) else {
        return format!("<color={c}>{text}</color>");
    };
    let name = crate::talk::yellow(name);
    let part = |s: &str| {
        if s.is_empty() {
            String::new()
        } else {
            format!("<color={c}>{s}</color>")
        }
    };
    format!("{}{name}{}", part(pre), part(post))
}

/// Первый предмет снаряжения — корпус.
pub(crate) fn has_hull(s: &Ship) -> bool {
    let first = s.gear.equipment.first();
    first.is_some_and(|i| i.kind == crate::speed::HULL)
}

/// Свободный груз дрона: предметы и артефакты по порядку сдачи, товары (вид, число, сумма).
type Loose = (Vec<GearItem>, Vec<GearItem>, Vec<(u8, u32, i32)>);

/// Снять с дрона весь груз для сдачи на склад: не надетые предметы и не надетые
/// артефакты — с конца списков к началу, скриптовые и с «запретом выброса» тоже; товары 0…7.
fn take_loose(s: &mut Ship) -> Loose {
    let hull = has_hull(s);
    let gear = &mut *s.gear;
    let pull = |list: &mut Vec<GearItem>, first: usize| {
        let (mut keep, mut gone) = (Vec::new(), Vec::new());
        for (i, it) in list.drain(..).enumerate() {
            if it.installed || i < first {
                keep.push(it);
            } else {
                gone.push(it);
            }
        }
        *list = keep;
        gone.reverse();
        gone
    };
    let items = pull(&mut gear.equipment, usize::from(hull));
    let arts = pull(&mut gear.artifacts, 0);
    let mut goods = Vec::new();
    for (g, c) in s.ai.cargo.iter_mut().enumerate() {
        if c.count > 0 {
            goods.push((g as u8, c.count, c.cost));
            s.gear.cargo = s.gear.cargo.saturating_sub(c.count);
            *c = crate::CargoSlot::default();
        }
    }
    (items, arts, goods)
}

/// Захват надет.
fn has_hook(s: &Ship) -> bool {
    s.gear
        .equipment
        .iter()
        .any(|i| i.kind == HOOK && i.installed)
}

/// Есть «свободный груз» дрона: не надетый предмет или артефакт без именованной привязки к скрипту либо товар.
/// Безымянная привязка не мешает, запрет выброса не смотрится. Корпус — не груз, как в
/// [`take_loose`].
fn has_loose(w: &World, s: &Ship) -> bool {
    s.gear
        .equipment
        .iter()
        .skip(usize::from(has_hull(s)))
        .chain(&s.gear.artifacts)
        .any(|i| !i.installed && !crate::aim::named_script_item(w, i.id))
        || s.ai.cargo.iter().any(|c| c.count > 0)
}

/// Планета, куда дрон сдаёт груз: рас 0…4 или пиратов.
fn store_planet(p: &Planet) -> bool {
    (0..=4).contains(&p.owner) || p.owner == crate::ai::view::OWNER_PIRATES
}

/// Хозяин — корабль игрока.
fn is_player(s: &Ship) -> bool {
    s.human || s.player.is_some()
}

fn follow(obj: ShipId, mode: u32) -> Order {
    Order {
        kind: OrderKind::Follow,
        obj,
        state: mode,
        ..Order::none()
    }
}

/// В обычном космосе звезды.
fn open(s: &Ship) -> bool {
    s.planet.is_none() && s.docked.is_none() && !s.hyper
}

impl World {
    /// Выпуск дрона из артефакта номер `k` корабля `sid` в обычном космосе.
    pub(crate) fn release_drone(&mut self, sid: ShipId, k: usize) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if !open(s) {
            return Err(Reject::OnlyInSpace);
        }
        let (star, x, y) = (s.star, s.x, s.y);
        let item = self
            .ships
            .get_mut(&sid)
            .expect("проверено")
            .gear
            .artifacts
            .remove(k);
        let mut d = match self.drone_records.remove(&item.id) {
            Some(d) => self.record_drone(d),
            None => self.new_drone(star, item.owner),
        };
        d.star = star;
        let seed =
            d.id.wrapping_mul(self.day)
                .wrapping_mul(self.stars[&star].seed as u32);
        let angle = f64::from(crate::news::si(0, 360, seed)).to_radians();
        d.x = x + self.rules.balance.stores.radius * angle.sin();
        d.y = y - self.rules.balance.stores.radius * angle.cos();
        d.planet = None;
        d.docked = None;
        d.hyper = false;
        d.order = follow(sid, 0);
        d.ai.absolute = false;
        d.ai.drone = Some(DroneInfo {
            master: sid,
            item: Some(Box::new(item)),
            ..d.ai.drone.take().unwrap_or_default()
        });
        if let Some(info) = d.ai.drone.as_mut() {
            info.follow = false;
            info.seek = false;
        }
        self.script_log
            .push(format!("дрон {}: выпущен кораблём {sid}", d.id));
        let id = d.id;
        // У неполной старой записи без корпуса нет вместимости. Расчёт
        // перегруза на выпуске выбросил бы всё сохранившееся снаряжение.
        let has_hull = d
            .gear
            .equipment
            .iter()
            .any(|it| it.kind == crate::speed::HULL);
        self.add_to_star(d);
        self.settle_standing(id);
        if has_hull {
            self.drone_first_day(id);
        }
        // Свой транклюкатор при включённой маскировке раскрывает серии доминаторов звезды.
        self.reveal_on_drone(sid);
        Ok(())
    }

    /// Выпуск транклюкатора в ангар на планете или станции: дрон
    /// получает хозяина — игрока и становится «на планете» / «пристыкован к» там же, без приказа; артефакт удаляется.
    /// Место его не принимает ([`World::hangar_takes_drone`]) — `NoHangarPlace`.
    pub(crate) fn release_drone_hangar(&mut self, sid: ShipId, k: usize) -> Result<(), Reject> {
        self.release_drone_into(sid, k, true)
    }

    /// Выпуск из артефакта на складе текущего места. `None` — предмет не подходит.
    pub(crate) fn release_stored_drone(
        &mut self,
        sid: ShipId,
        id: u32,
    ) -> Option<Result<(), Reject>> {
        use crate::shipcmd::{store_cell::Rec, use_item::ART_TRANCLUCATOR};
        let place = self.service_place(sid).ok()?;
        let found = self
            .storage_recs(sid, (place.kind, place.id))
            .iter()
            .any(|&rec| {
                let Rec::Item(index) = rec else {
                    return false;
                };
                let item = &self.stored_items[index].item;
                item.id == id && item.kind == ART_TRANCLUCATOR
            });
        if !found {
            return None;
        }
        if !self.hangar_takes_drone(sid) {
            return Some(Err(Reject::NoHangarPlace));
        }
        let item = self.storage_take(sid, id).ok_or(Reject::NoItem);
        Some(item.map(|item| {
            self.add_drone_in_hangar(sid, item);
            self.rebuild_storage(sid);
        }))
    }

    /// Выпуск в ангар; `places` — с проверкой места и ангара (кнопка выпуска). Скрипт ставит дрон «туда же» без проверки.
    pub(crate) fn release_drone_into(
        &mut self,
        sid: ShipId,
        k: usize,
        places: bool,
    ) -> Result<(), Reject> {
        if !self.ships.contains_key(&sid) {
            return Err(Reject::NoPlayer);
        }
        if places && !self.hangar_takes_drone(sid) {
            return Err(Reject::NoHangarPlace);
        }
        let item = self
            .ships
            .get_mut(&sid)
            .expect("проверено")
            .gear
            .artifacts
            .remove(k);
        self.add_drone_in_hangar(sid, item);
        Ok(())
    }

    /// Свободно ли одно из 8 мест ангара: заняты кораблями на той же планете с гарнизоном или пристыкованными к той же
    /// станции, кроме игрока.
    pub(crate) fn drone_hangar_has_room(&self, s: &Ship) -> bool {
        let (star, planet, docked) = (s.star, s.planet, s.docked);
        let here = |o: &Ship| match docked {
            Some(st) => o.docked == Some(st),
            None => o.star == star && o.planet == planet,
        };
        let ships = self
            .ships
            .values()
            .filter(|o| o.id != s.id && !o.hyper && here(o))
            .count();
        let garrison = match (docked, planet) {
            (None, Some(p)) => self.garrison.get(&p).map_or(0, |g| g.len()),
            _ => 0,
        };
        ships + garrison < HANGAR_PLACES
    }

    fn add_drone_in_hangar(&mut self, sid: ShipId, item: GearItem) {
        let s = &self.ships[&sid];
        let (star, x, y, planet, docked) = (s.star, s.x, s.y, s.planet, s.docked);
        let mut d = match self.drone_records.remove(&item.id) {
            Some(d) => self.record_drone(d),
            None => self.new_drone(star, item.owner),
        };
        d.star = star;
        d.x = x;
        d.y = y;
        d.planet = planet;
        d.docked = docked;
        d.hyper = false;
        d.order = Order::none();
        d.ai.absolute = false;
        d.ai.drone = Some(DroneInfo {
            master: sid,
            item: Some(Box::new(item)),
            ..d.ai.drone.take().unwrap_or_default()
        });
        if let Some(info) = d.ai.drone.as_mut() {
            info.follow = false;
            info.seek = false;
        }
        self.script_log
            .push(format!("дрон {}: выпущен в ангар кораблём {sid}", d.id));
        let id = d.id;
        self.add_to_star(d);
        self.settle_standing(id);
    }

    /// Положение выпущенного дрона — по хозяину сразу: у записи оно прежнее, у нового дрона его ещё нет.
    fn settle_standing(&mut self, id: ShipId) {
        let v = self.ships.get(&id).and_then(|s| self.standing_of(s));
        if let (Some(v), Some(s)) = (v, self.ships.get_mut(&id)) {
            s.ai.standing = v;
        }
    }

    /// Новый дрон: номер — счётчик, зерно — тяга ГПСЧ галактики, снаряжение — тяги дрона.
    pub(crate) fn new_drone(&mut self, star: StarId, owner: u8) -> Ship {
        use crate::speed::HULL;
        let id = self.take_ship_id();
        let seed = self.draw_seed();
        let mut s = Ship {
            id,
            name: String::new(),
            ship_type: 0,
            owner: i32::from(owner),
            // Расу пилота игра дрону не ставит.
            race: 0,
            star,
            x: 0.0,
            y: 0.0,
            angle: 0.0,
            speed: 0.0,
            graph: String::new(),
            order: Order::none(),
            planet: None,
            hyper: false,
            from_star: 0,
            seed,
            list_pos: 0,
            afterburner: false,
            collision_radius: self.rules.balance.birth_scale.radius,
            human: false,
            gear: Gear {
                health: vec![0.0; 24],
                ..Gear::default()
            }
            .into(),
            player: None,
            look: crate::look::ShipLook::default(),
            docked: None,
            ai: crate::aidata::AiShip {
                rng: seed,
                last_day: -1,
                no_player_days: self.rules.balance.stores.alone,
                birth_day: self.day,
                smooth: [0.0, 0.0, 0.0, 1.0],
                face: -1,
                ..crate::aidata::AiShip::default()
            },
            market: None,
            shop: Vec::new(),
        };
        Self::set_kind(
            &mut s,
            LABEL_TRANCLUCATOR,
            i32::from(owner),
            "Ship.Tranclucator".to_string(),
        );
        let mut r = ShipRng(s.ai.rng);
        let (hull, bits, skills) = self.drone_kit(&mut r, false);
        if let Some(sk) = skills {
            s.ai.skills[..3].copy_from_slice(&sk);
        }
        s.ai.rng = r.0;
        let hid = self.take_item_id();
        let v = View::new(self);
        let h = crate::birth::hull_item(&v, 7, hull.1, hull.0, owner, -1, hid);
        s.gear.equipment = vec![h];
        self.add_gear(&mut s, owner, &bits);
        s.gear.tech_knowledge = 8;
        let free = free_space(&s);
        if free < 0
            && let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL)
        {
            h.size -= free;
        }
        Self::sync_hull_look(&mut s);
        // Хозяина нет — «без стороны»; сглаженная скорость растёт только в сутках самого корабля.
        s.ai.standing = 1;
        s.speed = self.formula_speed(&s);
        s.ai.drone = Some(DroneInfo::default());
        s
    }

    pub fn with_packed_drones(&self) -> std::borrow::Cow<'_, World> {
        let mut missing = std::collections::BTreeMap::new();
        let mut check = |id, kind, owner, master| {
            if kind == ART_TRANCLUCATOR && !self.drone_records.contains_key(&id) {
                missing.entry(id).or_insert((owner, master));
            }
        };
        for s in self.ships.values().chain(self.garrison.values().flatten()) {
            for it in s.gear.artifacts.iter().chain(&s.gear.equipment) {
                check(it.id, it.kind, it.owner, s.id);
            }
            for it in s.shop.iter().chain(&s.ai.sure_drop) {
                check(it.id, it.kind, it.owner, 0);
            }
        }
        for p in self.planets.values() {
            for it in p.shop.iter().chain(p.finds.iter().map(|f| &f.item)) {
                check(it.id, it.kind, it.owner, 0);
            }
        }
        for (_, it) in &self.ai.vault {
            check(it.id, it.kind, it.owner, 0);
        }
        for t in &self.stored_items {
            check(t.item.id, t.item.kind, t.item.owner, t.ship);
        }
        for it in self.stars.values().flat_map(|s| &s.items) {
            check(it.id, it.kind, it.owner, 0);
        }
        let mut result = std::borrow::Cow::Borrowed(self);
        for (id, (owner, master)) in missing {
            let w = result.to_mut();
            let mut d = w.new_drone(0, owner);
            d.ai.drone.get_or_insert_with(Default::default).master = master;
            w.drone_records.insert(id, d);
        }
        result
    }

    /// Записи дронов, чей предмет-транклюкатор пропал: сгорел с кораблём, расстрелян, исчез из списка. Остаются записи предметов, которые есть в мире (и внутри таких дронов), и кораблей, на которые ссылаются
    /// скрипты. Идёт бой — уборка ждёт: выброшенное на арене лежит у сервера.
    pub(crate) fn drop_lost_drones(&mut self) {
        let b = &self.autosave.battles;
        if self.drone_records.is_empty()
            || !b.is_empty()
            || b.holds.is_some()
            || !self.busy.is_empty()
        {
            return;
        }
        let records = std::mem::take(&mut self.drone_records);
        let mut keep = std::collections::BTreeSet::new();
        self.each_item(&mut |it| {
            if records.contains_key(&it.id) {
                keep.insert(it.id);
            }
        });
        for st in self.stars.values() {
            keep.extend(st.items.iter().map(|i| i.id));
            keep.extend(st.ai.items.iter().chain(&st.ai.flying).map(|i| i.id));
        }
        let named = self.script_named_ships();
        keep.extend(
            (records.iter())
                .filter(|(_, s)| named.contains(&s.id))
                .map(|(id, _)| *id),
        );
        let mut look: Vec<u32> = keep.iter().copied().collect();
        while let Some(id) = look.pop() {
            let Some(s) = records.get(&id) else {
                continue;
            };
            let inner = (s.gear.equipment.iter())
                .chain(&s.gear.artifacts)
                .chain(&s.shop)
                .chain(&s.ai.sure_drop)
                .filter(|it| records.contains_key(&it.id));
            for it in inner {
                if keep.insert(it.id) {
                    look.push(it.id);
                }
            }
        }
        let lost: Vec<u32> = (records.keys().copied())
            .filter(|id| !keep.contains(id))
            .collect();
        self.drone_records = records;
        for item in lost {
            self.drone_lost(item);
        }
    }

    /// Артефакт-транклюкатор `item` уничтожен, и упакованный в нём дрон вместе с ним: ссылки на дрона снимаются, как при
    /// гибели. У дрона новой игры номер бывает занят другим кораблём
    /// ([`World::record_drone`]) — ссылки тогда не на него.
    pub(crate) fn drone_lost(&mut self, item: u32) {
        let Some(id) = self.drone_records.remove(&item).map(|d| d.id) else {
            return;
        };
        if !self.drone_id_taken(id) {
            self.forget_refs(id);
        }
    }

    // Вызывать после изъятия самой записи из drone_records.
    fn drone_id_taken(&self, id: ShipId) -> bool {
        id == 0
            || self.ships.contains_key(&id)
            || self.packed_drone(id)
            || self.garrison.values().flatten().any(|s| s.id == id)
    }

    /// Корабль `id` — дрон, упакованный в артефакт: ни в одной звезде его нет, и враг он — «в другой звезде».
    pub(crate) fn packed_drone(&self, id: ShipId) -> bool {
        id != 0 && !self.ships.contains_key(&id) && self.drone_records.values().any(|d| d.id == id)
    }

    /// Приказ `o` — следование за упакованным дроном или посадка на него: снимается в начале суток, как приказ к кораблю
    /// другой звезды.
    pub(crate) fn order_on_packed(&self, o: &Order) -> bool {
        match o.kind {
            OrderKind::Follow => self.packed_drone(o.obj),
            OrderKind::Land if o.obj & OBJ_SHIP_BIT != 0 => {
                self.packed_drone(o.obj & !OBJ_SHIP_BIT)
            }
            _ => false,
        }
    }

    /// Корабли, на которые ссылаются скрипты: привязки и переменные.
    fn script_named_ships(&self) -> std::collections::BTreeSet<ShipId> {
        fn named(v: &mv_script::Value, out: &mut std::collections::BTreeSet<ShipId>) {
            use crate::scripts::{REF_MASK, REF_SHIP};
            use mv_script::Value;
            let raw = match v {
                Value::Dword(x) => *x,
                Value::Int(x) => *x as u32,
                Value::Array(a) => return a.items().iter().for_each(|c| named(&c.value, out)),
                _ => return,
            };
            if raw & REF_MASK == REF_SHIP {
                out.insert(raw & !REF_MASK);
            }
        }
        let mut out = std::collections::BTreeSet::new();
        let list = &self.ai.scripts;
        for r in &list.scripts {
            out.extend(r.ships.iter().map(|s| s.ship));
            (r.init_vars
                .iter()
                .chain(&r.turn_vars)
                .chain(r.block_vars.values().flatten()))
            .for_each(|v| named(&v.value, &mut out));
        }
        (list.globals.iter())
            .chain(list.data_vars.values().flatten())
            .for_each(|v| named(&v.value, &mut out));
        out
    }

    /// Доля находки: сохраняем состояние упакованных кораблей, меняем номера кораблей и их вещей.
    pub(crate) fn copy_packed_drone(&mut self, original: u32, copy: u32) {
        let mut pending = vec![(original, copy, 0)];
        let mut seen = std::collections::BTreeSet::new();
        while let Some((src, dst, master)) = pending.pop() {
            if !seen.insert(src) {
                continue;
            }
            let Some(mut drone) = self.drone_records.get(&src).cloned() else {
                continue;
            };
            drone.id = self.take_ship_id();
            let mut drone = self.record_drone(drone);
            let id = drone.id;
            drone.ai.drone.get_or_insert_with(Default::default).master = master;
            crate::load_fix::ship_items(&mut drone, &mut |item| {
                let old = item.id;
                item.id = self.take_item_id();
                if item.kind == ART_TRANCLUCATOR {
                    pending.push((old, item.id, id));
                }
            });
            self.drone_records.insert(dst, drone);
        }
    }

    pub(crate) fn packed_master(&mut self, it: &GearItem, master: ShipId) {
        if it.kind != crate::loot::TRANCLUCATOR {
            return;
        }
        if master != 0 && !self.drone_records.contains_key(&it.id) {
            let d = self.new_drone(0, it.owner);
            self.drone_records.insert(it.id, d);
        }
        if let Some(s) = self.drone_records.get_mut(&it.id) {
            s.ai.drone.get_or_insert_with(Default::default).master = master;
        }
    }

    /// Дрон из записи предмета: запись ставится в звезду как есть. Номер корабля в записи сейва
    /// может совпасть с номером корабля мира (находки новой игры созданы раньше нумерации кораблей) — тогда новый.
    fn record_drone(&mut self, mut d: Ship) -> Ship {
        while self.drone_id_taken(d.id) {
            d.id = self.take_ship_id();
        }
        d
    }

    pub(crate) fn drones_return(&mut self, star: StarId) {
        let near: Vec<(ShipId, ShipId)> = self
            .ships
            .in_star(star)
            .filter(|s| !s.hyper)
            .filter_map(|s| {
                let master = s.ai.drone.as_ref().filter(|d| d.follow)?.master;
                let m = self.ships.get(&master).filter(|m| m.id != s.id)?;
                if m.star != star || m.hyper {
                    return None;
                }
                let (x, y) = if let Some(p) = m.planet.and_then(|p| self.planets.get(&p)) {
                    p.pos_at(0.0)
                } else if let Some(t) = m.docked.and_then(|t| self.ships.get(&t)) {
                    (t.x, t.y)
                } else {
                    (m.x, m.y)
                };
                let d2 = (s.x - x).powi(2) + (s.y - y).powi(2);
                (d2 < self.rules.balance.stores.arrived2).then_some((s.id, master))
            })
            .collect();
        for (id, master) in near {
            self.pack_drone(id, master);
        }
    }

    /// Дроны звезды `star`, которые в эти сутки долетят до хозяина и уйдут в него: приказ «следовать», отметка «следовать за хозяином», конец пути ближе 5 к точке хозяина в конце суток.
    /// Без пути прозрачность не меняется — такого дрона здесь нет.
    pub(crate) fn drones_arriving(
        &self,
        star: StarId,
        plans: &std::collections::BTreeMap<ShipId, crate::plan::Plan>,
    ) -> Vec<ShipId> {
        let way = |id: ShipId| plans.get(&id).filter(|p| !p.nodes.is_empty());
        let end = |s: &Ship| way(s.id).map_or((s.x, s.y), |p| (p.finish().x, p.finish().y));
        self.ships
            .in_star(star)
            .filter(|s| !s.hyper && s.order.kind == OrderKind::Follow && way(s.id).is_some())
            .filter(|s| {
                let master = (s.ai.drone.as_ref().filter(|d| d.follow))
                    .and_then(|d| self.ships.get(&d.master))
                    .filter(|m| m.id != s.id && m.star == star && !m.hyper);
                let Some(m) = master else {
                    return false;
                };
                let (x, y) = if let Some(p) = m.planet.and_then(|p| self.planets.get(&p)) {
                    p.pos_at(1.0)
                } else if let Some(t) = m.docked.and_then(|t| self.ships.get(&t)) {
                    (t.x, t.y)
                } else {
                    end(m)
                };
                let (a, b) = end(s);
                (a - x).powi(2) + (b - y).powi(2) < self.rules.balance.stores.arrived2
            })
            .map(|s| s.id)
            .collect()
    }

    /// Сутки дронов звезды `star` одним проходом — у обработчика решений без общего прохода
    /// кораблей; ИИ ведёт их на месте списка звезды ([`crate::ai::AiBrain`]).
    pub(crate) fn drones_day(&mut self, star: StarId) {
        self.drones_return(star);
        let ids: Vec<ShipId> = self
            .ships
            .in_star(star)
            .filter(|s| !s.hyper && s.ai.drone.is_some())
            .map(|s| s.id)
            .collect();
        for id in ids {
            self.drone_day(id);
        }
    }

    /// Общая часть суток дронов звезды, раз в сутки, до решений: у каждого —
    /// свой генератор, порядок между кораблями не важен. В гипере её ведёт хвост прохода решений.
    pub(crate) fn drones_common_day(&mut self, star: StarId) {
        let ids: Vec<ShipId> = (self.ships.in_star(star))
            .filter(|s| !s.hyper && s.ai.drone.is_some())
            .map(|s| s.id)
            .collect();
        for id in ids {
            self.drone_common_day(id);
        }
    }

    /// Общая часть суток дрона: ремонтный дроид, утечка бака, износ артефактов `F[0,1; 0,3]` в космосе, форсаж
    /// заново, сглаженные скорости и дни у причала. Выход двигателя, артефакты и боевые статусы — общие для всех кораблей.
    pub(crate) fn drone_common_day(&mut self, id: ShipId) {
        let day = i32::try_from(self.day).unwrap_or(i32::MAX);
        let Some(s) = self.ships.get_mut(&id).filter(|s| s.ai.last_day < day) else {
            return;
        };
        s.ai.last_day = day;
        s.ai.days_docked = if s.planet.is_some() || s.docked.is_some() {
            s.ai.days_docked.saturating_add(1)
        } else {
            0
        };
        let s = &self.ships[&id];
        if open(s) && s.ai.script_absolute == 0 && self.order_on_packed(&s.order) {
            let s = self.ships.get_mut(&id).expect("есть");
            s.order = Order::none().keeping_point(&s.order);
            s.ai.absolute = false;
        }
        self.common_ship_day(id);
        let v = View::light(self);
        let s = &self.ships[&id];
        if open(s) {
            let on = crate::ai::afterburner::wanted(&v, s);
            let s = self.ships.get_mut(&id).expect("есть");
            s.afterburner = on;
            s.ai.speed_recalc = true;
        }
    }

    /// Сутки только что выпущенного дрона — сразу после выпуска.
    /// День без игрока в них тоже считается: у новых дронов в игре SRU счётчик 101, а не 100.
    pub(crate) fn drone_first_day(&mut self, id: ShipId) {
        if let Some(s) = self.ships.get_mut(&id) {
            s.ai.no_player_days = s.ai.no_player_days.saturating_add(1);
        }
        self.drone_common_day(id);
        self.drone_day(id);
        // Выпущен между сутками: в его следующие сутки цели назначаются заново.
        if !self.script_flow.in_day {
            self.ai.aimed.remove(&id);
        }
    }

    /// Сутки одного дрона.
    pub(crate) fn drone_day(&mut self, id: ShipId) {
        let Some(s) = self.ships.get(&id) else {
            return;
        };
        let Some(d) = s.ai.drone.clone() else {
            return;
        };
        let star = s.star;
        let master = self
            .ships
            .get(&d.master)
            .filter(|m| m.id != id)
            .map(|m| (m.star, m.hyper));
        let here = master == Some((star, false));
        // Хозяин ушёл из звезды: «следовать» снимается, следование за ним — тоже.
        if !here {
            let s = self.ships.get_mut(&id).expect("есть");
            if let Some(info) = s.ai.drone.as_mut() {
                info.follow = false;
            }
            if s.order.kind == OrderKind::Follow && s.order.obj == d.master {
                s.order = Order::none();
                s.ai.absolute = false;
            }
        }
        // П. 1: бак и двигатель, автоукладка (флаг или нет хозяина), починка (`drone_gear.rs`).
        self.drone_gear_day(id, d.arrange || master.is_none());
        let s = &self.ships[&id];
        if s.planet.is_some() || s.docked.is_some() {
            self.drone_landed(id, &d);
            return;
        }
        // П. 3: цели орудий — после раскладки и починки: надетое сегодня стреляет, снятое цели не берёт. Общее назначение звезды дрона больше не трогает.
        self.assign_targets_where(star, false, |_, s| s.id == id);
        self.ai.aimed.insert(id);
        // Перегружен — сброс лишнего, и только он.
        let s = &self.ships[&id];
        if free_space(s) < 0 {
            self.drone_overload(id);
            return;
        }
        if d.seek && free_space(s) > 0 && self.drone_seek(id, &d) {
            return;
        }
        if d.seek
            && has_loose(self, &self.ships[&id])
            && self.ships.get(&d.master).is_some_and(is_player)
            && self.drone_deliver(id, &d)
        {
            return;
        }
        if d.follow && here {
            self.give_order(id, follow(d.master, 0));
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.absolute = false;
            }
            return;
        }
        if !self.ships[&id].ai.absolute {
            self.drone_free_flight(id, d.master, here);
        }
    }

    /// Сутки дрона на планете или у станции: «сдавать при посадке» — в артефакт на складе
    /// игрока, не вышло — только сдача; иначе сдача, а перегружен после неё — сброс лишнего (продажа): помог — взлёт,
    /// нет — в артефакт. Дрон без хозяина-игрока груз не сдаёт и потому сам не взлетает.
    fn drone_landed(&mut self, id: ShipId, d: &DroneInfo) {
        if d.store && self.drone_to_artifact(id) {
            return;
        }
        let takeoff = Order {
            kind: OrderKind::TakeOff,
            ..Order::none()
        };
        if self.ships.get(&d.master).is_some_and(is_player) {
            if let Some(at) = self.drone_place(id) {
                self.drone_unload(id, d.master, at);
            }
            // Взлёт — часть сдачи: нет перегруза, а станция — в обычном космосе (нет — приказа нет).
            let s = &self.ships[&id];
            if free_space(s) >= 0 {
                let away = s.docked.and_then(|t| self.ships.get(&t));
                let closed = away.is_some_and(Ship::in_hyper);
                self.give_order(id, if closed { Order::none() } else { takeoff });
            }
        }
        if d.store || free_space(&self.ships[&id]) >= 0 {
            return;
        }
        if self.drone_overload(id) {
            self.give_order(id, takeoff);
        } else {
            self.drone_to_artifact(id);
        }
    }

    /// «Превращение в артефакт» в сутках дрона: флаги снимаются до проверок; хозяин есть, а место — станция или
    /// планета рас и пиратов — дрон артефактом на склад хозяина (хозяин не игрок — на склад игрока скриптов).
    fn drone_to_artifact(&mut self, id: ShipId) -> bool {
        let Some(info) = self.ships.get_mut(&id).and_then(|s| s.ai.drone.as_mut()) else {
            return false;
        };
        (info.store, info.seek, info.follow) = (false, false, false);
        let master = info.master;
        let Some(m) = self.ships.get(&master).filter(|m| m.id != id) else {
            return false;
        };
        let to = if is_player(m) {
            Some(master)
        } else {
            crate::scripts::script_player(self)
        };
        let (Some(at), Some(to)) = (self.drone_place(id), to) else {
            return false;
        };
        self.pack_drone_at(id, to, Some(at));
        true
    }

    /// Подбор: захват годен, скорость ≥ 1; в радиусе захвата — в список подбора; дальний — ближайший в
    /// пределах 10 000 единиц и 50 суток пути (при равенстве — поздний): полёт к точке подхода, абсолютно. `true` — приказ «полёт».
    fn drone_seek(&mut self, id: ShipId, d: &DroneInfo) -> bool {
        let s = self.ships[&id].clone();
        let Some(hook) = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == HOOK && i.installed && !i.broken && self.usable_by_tech(&s, i))
        else {
            return false;
        };
        if s.speed < 1.0 {
            return false;
        }
        let v = View::new(self);
        let power = hook_power(&v, &s);
        let range = f64::from(v.hook_range(&s).unwrap_or(i32::from(hook.hook_range)));
        let busy: Vec<u32> = self
            .ships
            .values()
            .filter(|o| o.id != id)
            .flat_map(|o| o.ai.pickups.iter().copied())
            .collect();
        let mut list = s.ai.pickups.clone();
        let mut best: Option<(f64, (f64, f64))> = None;
        let items = self
            .stars
            .get(&s.star)
            .map(|st| st.ai.items.clone())
            .unwrap_or_default();
        // Свободное место — за вычетом уже намеченного.
        let planned = items.iter().filter(|it| list.contains(&it.id));
        let mut free = free_space(&s) - planned.map(|it| it.size).sum::<i32>();
        for it in &items {
            // Именной предмет скрипта, «пример астероида» и помеченный «уничтожить» не берётся, как и у прочих NPC.
            let ok = it.size <= power
                && self
                    .ai
                    .space_gear
                    .get(&it.id)
                    .is_none_or(|g| g.destroy <= 0)
                && !crate::aim::named_script_item(self, it.id)
                && !crate::aim::example_asteroid(self, s.star, it.id, it.kind)
                && right_of(it.kind).is_some_and(|r| d.collect[r])
                && !busy.contains(&it.id)
                && !list.contains(&it.id)
                && it.size <= free;
            if !ok {
                continue;
            }
            let dist = (it.x - s.x).hypot(it.y - s.y);
            if dist <= range {
                list.push(it.id);
                free -= it.size;
            } else if dist <= self.rules.balance.stores.deliver2
                && dist / s.speed <= self.rules.balance.stores.duration
                && best.is_none_or(|(b, _)| dist <= b)
            {
                best = Some((dist, pickup_point((it.x, it.y), (s.x, s.y), range as i32)));
            }
        }
        let fly = best.map(|(_, p)| p);
        let s = self.ships.get_mut(&id).expect("есть");
        s.ai.pickups = list;
        match fly {
            Some((x, y)) => {
                self.give_order(id, Order::fly(x, y));
                if let Some(s) = self.ships.get_mut(&id) {
                    s.ai.absolute = true;
                }
                true
            }
            None => {
                if s.order.kind == OrderKind::Fly {
                    s.order = Order::none();
                    s.ai.absolute = false;
                }
                false
            }
        }
    }

    /// Свободный полёт: приказ не абсолютный; при скорости 0 вместо полёта — «нет».
    fn drone_free_flight(&mut self, id: ShipId, master: ShipId, here: bool) {
        let s = &self.ships[&id];
        let e = s.ai.enemy;
        let order = if e != 0
            && self
                .ships
                .get(&e)
                .is_some_and(|x| x.star == s.star && open(x))
        {
            follow(e, 1)
        } else if here && self.ships.get(&master).is_some_and(open) {
            let m = &self.ships[&master];
            let chase = m.order.kind == OrderKind::Follow
                && m.order.obj != 0
                && m.order.obj == m.ai.enemy
                && m.order.obj != id;
            if chase {
                follow(m.order.obj, 1)
            } else {
                follow(master, 0)
            }
        } else if let Some(p) = here
            .then(|| self.ships[&master].planet)
            .flatten()
            .and_then(|p| self.planets.get(&p))
        {
            // Место планеты сейчас, до движения дня.
            let (x, y) = p.pos_at(0.0);
            Order::fly(x, y)
        } else {
            let Some(st) = self.stars.get(&s.star) else {
                return;
            };
            let diameter = self.map_diameter(st);
            let mut r = ShipRng(s.ai.rng);
            let rad = f64::from(r.int(
                (st.sys_radius + self.rules.balance.conduct.outer) as i32,
                diameter as i32,
            ));
            let a = (r.unit() * 360.0).to_radians();
            self.ships.get_mut(&id).expect("есть").ai.rng = r.0;
            Order::fly(rad * a.sin(), -rad * a.cos())
        };
        let stuck = order.kind == OrderKind::Fly && self.ships[&id].speed <= 0.0;
        self.give_order(id, if stuck { Order::none() } else { order });
        if let Some(s) = self.ships.get_mut(&id) {
            s.ai.absolute = false;
        }
    }

    /// Возврат дрона `id` в хозяина `master`: дрон уходит из звезды, свободный груз и
    /// артефакт с записью дрона — в трюм хозяина.
    fn pack_drone(&mut self, id: ShipId, master: ShipId) {
        self.pack_drone_at(id, master, None);
    }

    /// Место сдачи дрона на планете или у станции: планета рас 0…4 или пиратов, станция стыковки.
    fn drone_place(&self, id: ShipId) -> Option<crate::shipcmd::Place> {
        let s = self.ships.get(&id)?;
        if let Some(st) = s
            .docked
            .filter(|t| self.ships.get(t).is_some_and(Ship::is_station))
        {
            return Some(crate::shipcmd::Place { kind: 1, id: st });
        }
        let p = s.planet.and_then(|p| self.planets.get(&p))?;
        store_planet(p).then_some(crate::shipcmd::Place { kind: 0, id: p.id })
    }

    /// Свободный груз дрона — на склад игрока `master` в месте `at`.
    fn drone_unload(&mut self, id: ShipId, master: ShipId, at: crate::shipcmd::Place) {
        let Some(s) = self.ships.get_mut(&id) else {
            return;
        };
        let loose = take_loose(s);
        if loose.0.is_empty() && loose.1.is_empty() && loose.2.is_empty() {
            return;
        }
        self.store_loose(master, at, loose);
        self.refresh(id);
        self.script_log.push(format!(
            "дрон {id}: груз на склад хозяина {master} (место {} {})",
            at.kind, at.id
        ));
    }

    /// Порядок сдачи на склад: каждый предмет и артефакт — новая запись в первой свободной ячейке (стопки не
    /// сливаются), товары — слиянием с записью вида (цена — сумма стоимости трюма).
    fn store_loose(&mut self, master: ShipId, at: crate::shipcmd::Place, loose: Loose) {
        for it in loose.0.into_iter().chain(loose.1) {
            self.store_new(master, at, it);
        }
        for (g, n, price) in loose.2 {
            let n = i32::try_from(n).unwrap_or(i32::MAX);
            self.put_drone_goods(master, (at.kind, at.id), g, n, price);
        }
    }

    /// Сдача в космосе: ближайшее разрешённое место не дальше 10 000 — планеты (рас 0…4 или пиратов),
    /// потом станции, с отношением к хозяину ≥ 30; при равенстве — позднее. Посадка, абсолютно. `true` — приказ дан.
    pub(crate) fn drone_deliver(&mut self, id: ShipId, d: &DroneInfo) -> bool {
        let s = &self.ships[&id];
        let Some(m) = self.ships.get(&d.master) else {
            return false;
        };
        let v = View::new(self);
        let mut best: Option<(f64, u32)> = None;
        let mut take = |x: f64, y: f64, obj: u32| {
            let dist = (x - s.x).hypot(y - s.y);
            if dist <= self.rules.balance.stores.deliver2 && best.is_none_or(|(b, _)| dist <= b) {
                best = Some((dist, obj));
            }
        };
        if d.land[0] {
            for p in self.planets.values().filter(|p| p.star == s.star) {
                // Запрет посадки планеты дрона не держит, как и прочие корабли ИИ.
                if store_planet(p)
                    && crate::ai::ranger::planet_relation(&v, p, m)
                        >= self.rules.balance.stores.landing
                {
                    let (x, y) = p.pos_at(0.0);
                    take(x, y, p.id);
                }
            }
        }
        if d.land[1] {
            for st in self.ships.in_star(s.star).filter(|x| x.is_station()) {
                // Станция принимает дрон: отношение к хозяину ≥ «нормально» и стыковка, как у игрока — обычный космос, нет запрета скрипта, дрон ей не враг, пиратская — только пиратскому
                // (положение дрона — по хозяину).
                let pirate_ok =
                    !(7..=8).contains(&st.ai.standing) || (6..=8).contains(&m.ai.standing);
                if crate::ai::relation::relation(&v, st, m) >= self.rules.balance.stores.landing
                    && !st.ai.no_landing
                    && !st.in_hyper()
                    && s.ai.enemy != st.id
                    && pirate_ok
                {
                    take(st.x, st.y, OBJ_SHIP_BIT | st.id);
                }
            }
        }
        let Some((_, obj)) = best else {
            return false;
        };
        self.give_order(
            id,
            Order {
                kind: OrderKind::Land,
                obj,
                ..Order::none()
            },
        );
        if let Some(s) = self.ships.get_mut(&id) {
            s.ai.absolute = true;
        }
        true
    }

    /// Упаковка дрона `id` в артефакт: `at` нет — возврат в хозяина; `at` есть — «превращение в артефакт» на планете или у станции (свободный
    /// груз и артефакт — на склад игрока `master` в этом месте). Артефакт — новый предмет со своей ценой: при возврате груз ещё у дрона и в цену входит, на складе — уже сдан. Хозяин дрона в записи прежний.
    pub(crate) fn pack_drone_at(
        &mut self,
        id: ShipId,
        master: ShipId,
        at: Option<crate::shipcmd::Place>,
    ) {
        if !self.ships.contains_key(&id) {
            return;
        }
        self.drone_leaves(id, at.is_none());
        // Событие 46 может заново принять упакованный дрон в группу.
        for rec in &mut self.ai.scripts.scripts {
            rec.ships.retain(|b| b.ship != id);
        }
        let Some(mut d) = self.ships.remove(&id) else {
            return;
        };
        let mut info = d.ai.drone.take().unwrap_or_default();
        d.ai.enemy = 0;
        d.ai.clear_truces();
        d.ai.partner = 0;
        d.order = Order::none();
        d.ai.absolute = false;
        d.afterburner = false;
        d.ai.pickups.clear();
        for it in &mut d.gear.equipment {
            it.target = (0, 0);
            // Выход надетого двигателя; состояние (износ) и поломка прежние.
            if it.kind == crate::speed::ENGINE && it.installed {
                it.out = 100;
            }
        }
        info.follow = false;
        // Дрон без артефакта (куплен скриптом) — с размером по умолчанию.
        let bare = (self.rules.balance.stores.size, String::new());
        let (size, name) = info.item.take().map_or(bare, |b| (b.size, b.name));
        if let Some(at) = at {
            (info.store, info.seek) = (false, false);
            d.ai.drone = Some(info);
            let loose = take_loose(&mut d);
            self.store_loose(master, at, loose);
            let item = self.packed_drone_item(&d, size, name, master);
            let item_id = item.id;
            self.store_new(master, at, item);
            self.script_log.push(format!(
                "дрон {id}: артефактом на склад хозяина {master} (место {} {})",
                at.kind, at.id
            ));
            self.keep_packed(d, master, Some(at), item_id);
            return;
        }
        d.ai.drone = Some(info);
        let item = self.packed_drone_item(&d, size, name, master);
        let item_id = item.id;
        // Свободный груз — в трюм хозяина (с конца списка к началу, в конец списков хозяина).
        let cargo = std::mem::take(&mut d.ai.cargo);
        let units = std::mem::take(&mut d.gear.cargo);
        let (free_eq, free_art, _) = take_loose(&mut d);
        if let Some(m) = self.ships.get_mut(&master) {
            m.gear.equipment.extend(free_eq);
            m.gear.artifacts.extend(free_art);
            for (dst, src) in m.ai.cargo.iter_mut().zip(&cargo) {
                dst.count = dst.count.saturating_add(src.count);
                dst.cost = dst.cost.wrapping_add(src.cost);
                dst.bought = dst.bought.saturating_add(src.bought);
                dst.paid = dst.paid.saturating_add(src.paid);
            }
            m.gear.cargo = m.gear.cargo.saturating_add(units);
            m.gear.artifacts.push(item);
            self.refresh(master);
        }
        self.script_log
            .push(format!("дрон {id}: в трюме хозяина {master}"));
        self.keep_packed(d, master, None, item_id);
    }

    /// Дрон `id` уходит из звезды в артефакт. Он не погиб:
    /// «враг», «перемирие» и «напарник» у других остаются, полная чистка — только с артефактом ([`World::drone_lost`]).
    /// Возврат в хозяина (`home`) — как уход из звезды: следование, посадка и цели орудий на него сняты. На планете и у
    /// станции чужого не снимает: приказ снимет проверка начала суток, цели орудий — чистка их конца.
    fn drone_leaves(&mut self, id: ShipId, home: bool) {
        if home && let Some(star) = self.ships.get(&id).map(|s| s.star) {
            self.leave_star(star, &[id]);
        }
        for s in self.ships.values_mut().filter(|s| s.docked == Some(id)) {
            s.docked = None;
        }
        self.ai.script_ships.retain(|s| s.ship != id);
        // Оклик от него или о нём показать уже нельзя, а игрока он держал бы «не готовым».
        (self.ai.hails).retain(|h| h.answer.is_some() || (h.from != id && h.target != id));
    }

    /// Запись упакованного дрона `d` — к артефакту `item`. Событие 46 — последним, после трюма хозяина или склада (35):
    /// на его время дрон снова в мире, а запись уже есть — `ArtTranclucatorToShip(артефакт)` в нём даёт дрон.
    fn keep_packed(
        &mut self,
        d: Ship,
        master: ShipId,
        at: Option<crate::shipcmd::Place>,
        item: u32,
    ) {
        if !self.act_codes_exist() {
            self.drone_records.insert(item, d);
            return;
        }
        let id = d.id;
        self.drone_records.insert(item, d.clone());
        self.ships.insert(id, d);
        self.pack_event(id, master, at, item);
        if self.drone_records.contains_key(&item) {
            match self.ships.remove(&id) {
                Some(d) => self.drone_records.insert(item, d),
                None => self.drone_records.remove(&item),
            };
            return;
        }
        // Записи нет: код тут же выпустил дрон — он остаётся в мире — или уничтожил артефакт вместе с ним.
        let info = self.ships.get(&id).and_then(|d| d.ai.drone.as_ref());
        if info.is_none_or(|i| i.item.is_none()) {
            self.ships.remove(&id);
        }
    }

    /// Событие 46 `OnTrancPacking`: объект 1 — артефакт дрона, объект 2 — место
    /// (хозяин при возврате, планета или станция при сдаче); сначала дрону, затем хозяину (возврат) или игроку
    /// (сдача на месте). Итог отбрасывается — упаковку скрипт не отменяет.
    fn pack_event(
        &mut self,
        id: ShipId,
        master: ShipId,
        at: Option<crate::shipcmd::Place>,
        art: u32,
    ) {
        use crate::scripts::{REF_ITEM, REF_PLANET, REF_SHIP, events::ON_TRANC_PACKING};
        use mv_script::Value;
        if !self.act_codes_exist() {
            return;
        }
        let o1 = Value::Dword(if art == 0 { 0 } else { REF_ITEM | art });
        let o2 = Value::Dword(match at {
            None => REF_SHIP | master,
            Some(p) if p.kind == 0 => REF_PLANET | p.id,
            Some(p) => REF_SHIP | p.id,
        });
        self.ship_event(id, ON_TRANC_PACKING, o1.clone(), o2.clone(), 0);
        let second = match at {
            None => Some(master),
            Some(_)
                if self
                    .ships
                    .get(&master)
                    .is_some_and(|m| self.is_player_ship(m)) =>
            {
                Some(master)
            }
            Some(_) => crate::scripts::script_player(self),
        };
        if let Some(k) = second {
            self.ship_event(k, ON_TRANC_PACKING, o1, o2, 0);
        }
    }

    /// Приказ дрону из разговора: «искать», «прекратить», «ко мне», «вернись», «сбросить груз»,
    /// «садись на …», «сдай груз на …» (коды [`SEEK`] … [`STORE`]).
    pub(crate) fn drone_command(&mut self, me: ShipId, k: ShipId, act: u8) {
        let land = self
            .ships
            .get(&me)
            .filter(|m| m.order.kind == OrderKind::Land)
            .map(|m| m.order);
        let Some(s) = self.ships.get_mut(&k) else {
            return;
        };
        let Some(d) = s.ai.drone.as_mut() else {
            return;
        };
        d.follow = act == RETURN;
        d.seek = act == SEEK;
        match act {
            LAND => d.store = false,
            STORE => d.store = true,
            _ => {}
        }
        let info = d.clone();
        let master = info.master;
        let here = self
            .ships
            .get(&master)
            .is_some_and(|m| m.star == self.ships[&k].star && !m.hyper);
        match act {
            SEEK => {
                if free_space(&self.ships[&k]) > 0 {
                    self.drone_seek(k, &info);
                }
            }
            STOP | DROP => {
                if act == DROP {
                    self.dump_loose_cargo(k);
                }
                if let Some(s) = self.ships.get_mut(&k) {
                    s.ai.absolute = false;
                }
                self.drone_free_flight(k, master, here);
            }
            LAND | STORE => {
                if let Some(o) = land {
                    let state = self.ships[&k].order.state;
                    self.give_order(
                        k,
                        Order {
                            state,
                            ..Order::land(o.obj)
                        },
                    );
                    if let Some(s) = self.ships.get_mut(&k) {
                        s.ai.absolute = true;
                    }
                }
            }
            TO_ME => {
                self.give_order(k, follow(me, 0));
                if let Some(s) = self.ships.get_mut(&k) {
                    s.ai.absolute = true;
                }
            }
            _ => {
                let mut order = follow(master, 1);
                // При возврате первая точка лежит посередине между кораблями.
                // У сопровождения (режим 0) и при выпуске этих координат нет.
                if act == RETURN && here {
                    let (drone, owner) = (&self.ships[&k], &self.ships[&master]);
                    order.x = (drone.x + owner.x) * 0.5;
                    order.y = (drone.y + owner.y) * 0.5;
                }
                self.give_order(k, order);
                if let Some(s) = self.ships.get_mut(&k) {
                    s.ai.absolute = false;
                }
            }
        }
    }
}

/// Разговор с дроном.
impl World {
    /// `k` — дрон корабля `me`.
    pub(crate) fn is_my_drone(&self, me: ShipId, k: ShipId) -> bool {
        self.ships
            .get(&k)
            .and_then(|s| s.ai.drone.as_ref())
            .is_some_and(|d| d.master == me)
    }

    /// Цель посадки игрока для «садись на …» / «сдай груз на …»: приказ игрока — посадка на планету рас 0…4 или пиратов
    /// либо на станцию, у дрона цель другая. Номер объекта приказа, имя с коротким видом станции и одно имя; у планеты оба — её имя.
    fn drone_land_target(&self, me: &Ship, k: &Ship) -> Option<(u32, String, String)> {
        if me.order.kind != OrderKind::Land
            || (k.order.kind == OrderKind::Land && k.order.obj == me.order.obj)
        {
            return None;
        }
        let obj = me.order.obj;
        if obj & OBJ_SHIP_BIT != 0 {
            let st = self
                .ships
                .get(&(obj & !OBJ_SHIP_BIT))
                .filter(|s| s.is_station())?;
            Some((obj, self.land_place(obj)?, st.name.clone()))
        } else {
            let p = self.planets.get(&obj).filter(|p| store_planet(p))?;
            Some((obj, p.name.clone(), p.name.clone()))
        }
    }

    /// Другие дроны игрока `me` в звезде дрона `k`, в обычном космосе.
    fn other_drones(&self, me: ShipId, k: ShipId) -> Vec<ShipId> {
        let Some(star) = self.ships.get(&k).map(|s| s.star) else {
            return Vec::new();
        };
        self.ships
            .values()
            .filter(|s| s.id != k && s.star == star && open(s))
            .filter(|s| s.ai.drone.as_ref().is_some_and(|d| d.master == me))
            .map(|s| s.id)
            .collect()
    }

    /// Меню своего дрона, по порядку: атаки, «искать» / «прекратить» (есть захват), «настройки», «сбросить груз»
    /// (есть свободный груз), «садись на …» и «сдай груз на …», «ко мне» (приказ не на игрока), «вернись». Чужому — пусто.
    pub(crate) fn drone_lines(&self, me: &Ship, k: &Ship) -> Vec<ShipLine> {
        let Some(d) = k.ai.drone.as_ref().filter(|d| d.master == me.id) else {
            return Vec::new();
        };
        let say = |key: &str| self.player_says(me, k, key);
        let line = |key: &str, n: u8| ShipLine {
            text: say(&format!("Talk.Tranclucator.{key}")),
            act: ShipAct::Drone(n),
        };
        let mut out: Vec<ShipLine> = self
            .attack_targets(me, k)
            .into_iter()
            .map(|t| {
                let target = &self.ships[&t];
                // У прямого приказа значок стоит после всей реплики, включая точку.
                let text =
                    say("Talk.Attack.PlayerSend").replace("<Target>", &self.card_name(target));
                ShipLine {
                    text: text + &crate::talk::ship_link(me, target),
                    act: ShipAct::Attack(t),
                }
            })
            .collect();
        out.push(ShipLine {
            text: say("Talk.Attack.PlayerOffersAttack"),
            act: ShipAct::Together,
        });
        if has_hook(k) {
            out.push(if d.seek {
                line("SeekItems.PlayerCancel", STOP)
            } else {
                line("SeekItems.PlayerSend", SEEK)
            });
        }
        out.push(line("Options.PlayerSend", OPTIONS));
        if has_loose(self, k) {
            out.push(line("DropCargo.PlayerSend", DROP));
        }
        if let Some((_, name, _)) = self.drone_land_target(me, k) {
            for (key, n) in [("LandingToObject", LAND), ("LandingToStorage", STORE)] {
                let mut l = line(key, n);
                l.text = l.text.replace("<ObjectName>", &crate::talk::yellow(&name));
                out.push(l);
            }
        }
        if !(k.order.kind == OrderKind::Follow && k.order.obj == me.id) || d.follow {
            out.push(line("FlyToMe.PlayerSend", TO_ME));
        }
        out.push(line("Return.PlayerSend", RETURN));
        out
    }

    /// Ответ дрону: приказ — ответ дрона и, если в звезде есть другие дроны игрока, строка
    /// «всем»; «сбросить груз» — только «выход»; «всем» — копия и конец разговора; настройки — экран заново.
    pub(crate) fn drone_answer(&mut self, me: ShipId, k: ShipId, n: u8) -> Option<ShipTalk> {
        match n {
            FOR_ALL => {
                self.drone_for_all(me, k);
                return None;
            }
            _ if shows_options(n) => {
                if let Some(d) = self.ships.get_mut(&k).and_then(|s| s.ai.drone.as_mut()) {
                    match n {
                        OPTIONS => {}
                        ARRANGE => d.arrange = !d.arrange,
                        _ if n >= LAND_AT => {
                            let j = usize::from(n - LAND_AT).min(1);
                            d.land[j] = !d.land[j];
                        }
                        _ => {
                            let j = usize::from(n - COLLECT).min(6);
                            d.collect[j] = !d.collect[j];
                        }
                    }
                }
                return Some(self.drone_options(me, k));
            }
            _ => {}
        }
        // «Садись на» — с коротким видом станции, «сдай груз на» — одно имя.
        let name = self
            .drone_land_target(&self.ships[&me], &self.ships[&k])
            .map(|(_, short, plain)| if n == LAND { short } else { plain })
            .map(|x| crate::talk::yellow(&x))
            .unwrap_or_default();
        self.drone_command(me, k, n);
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let key = match n {
            SEEK => "SeekItems.Ok",
            STOP => "SeekItems.Cancel",
            TO_ME => "FlyToMe.Ok",
            RETURN => "Return.Ok",
            DROP => "DropCargo.Ok",
            LAND => "AgreeLandingToObject",
            _ => "AgreeLandingToStorage",
        };
        let text = self
            .ship_says(i, s, &format!("Talk.Tranclucator.{key}"))
            .replace("<ObjectName>", &name);
        if n == DROP {
            return Some(self.say_exit(me, k, text));
        }
        let mut answers = Vec::new();
        if !self.other_drones(me, k).is_empty() {
            answers.push(ShipLine {
                text: self.player_says(i, s, "Talk.Tranclucator.OrderForAll"),
                act: ShipAct::Drone(FOR_ALL),
            });
        }
        answers.push(ShipLine {
            text: self.player_says(i, s, "Talk.Exit"),
            act: ShipAct::Exit,
        });
        Some(ShipTalk {
            ship: k,
            text,
            answers,
            ..ShipTalk::default()
        })
    }

    /// «Всем»: другим дронам игрока в звезде в обычном космосе — флаги, приказ, абсолютность и враг (если
    /// объект приказа — он; нет ни врага, ни объекта — враг стирается) говорившего; у искателя — подбор (есть место у говорившего), иначе свободный полёт.
    fn drone_for_all(&mut self, me: ShipId, k: ShipId) {
        let Some(src) = self.ships.get(&k).cloned() else {
            return;
        };
        let Some(d) = src.ai.drone.clone() else {
            return;
        };
        let room = free_space(&src) > 0;
        // Корабль — объект приказа; приказ без объекта (полёт, «нет») — 0, иной объект — не совпадает.
        let aim = match src.order.kind {
            OrderKind::None | OrderKind::Fly => Some(0),
            OrderKind::Follow => Some(src.order.obj),
            OrderKind::Land if src.order.obj & OBJ_SHIP_BIT != 0 => {
                Some(src.order.obj & !OBJ_SHIP_BIT)
            }
            _ => None,
        };
        let enemy = aim.filter(|&x| x == src.ai.enemy);
        for x in self.other_drones(me, k) {
            let Some(s) = self.ships.get_mut(&x) else {
                continue;
            };
            if let Some(info) = s.ai.drone.as_mut() {
                info.follow = d.follow;
                info.seek = d.seek;
                info.store = d.store;
            }
            if let Some(e) = enemy {
                s.ai.enemy = e;
            }
            self.give_order(x, src.order);
            let Some(s) = self.ships.get_mut(&x) else {
                continue;
            };
            s.ai.absolute = src.ai.absolute;
            if d.seek {
                let info = s.ai.drone.clone().unwrap_or_default();
                let master = info.master;
                if room {
                    self.drone_seek(x, &info);
                } else {
                    let here = self
                        .ships
                        .get(&master)
                        .is_some_and(|m| m.star == src.star && !m.hyper);
                    self.drone_free_flight(x, master, here);
                }
            }
        }
    }

    /// Экран настроек: что собирает, куда сдаёт, автоукладка; переключатели (при захвате — права
    /// сбора и места сдачи), автоукладка, «назад».
    fn drone_options(&self, me: ShipId, k: ShipId) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let d = s.ai.drone.clone().unwrap_or_default();
        let hook = has_hook(s);
        let opt = |key: &str| self.ship_says(i, s, &format!("Talk.Tranclucator.Options.{key}"));
        let ans = |key: &str| self.player_says(i, s, &format!("Talk.Tranclucator.Options.{key}"));
        let names = |pre: &str, keys: &[(usize, bool)]| {
            let v: Vec<String> = keys
                .iter()
                .filter(|(_, on)| *on)
                .map(|(n, _)| opt(&format!("{pre}{n}")))
                .collect();
            // Весь список выделен целиком, включая запятые и пустую строку «---».
            let list = v.join(", ");
            crate::talk::yellow(if list.is_empty() { "---" } else { &list })
        };
        let collect: Vec<(usize, bool)> = (1..=6).map(|n| (n, hook && d.collect[n])).collect();
        let land: Vec<(usize, bool)> = (1..=2).map(|n| (n, d.land[n - 1])).collect();
        let mut lines = vec![opt("CollectText").replace("<List>", &names("Collect", &collect))];
        lines.push(if hook && d.land.iter().any(|x| *x) {
            opt("LandText").replace("<List>", &names("Land", &land))
        } else {
            opt("LandBad")
        });
        lines.push(opt(if d.arrange {
            "ArrangeText"
        } else {
            "ArrangeBad"
        }));
        let colored = |on: bool, text: &str, tag: &str, name: &str| {
            paint(if on { RED } else { GREEN }, text, tag, name)
        };
        let mut answers = Vec::new();
        if hook {
            for n in 1..=6 {
                let on = d.collect[n];
                let key = if on { "CollectNo" } else { "CollectYes" };
                answers.push(ShipLine {
                    text: colored(on, &ans(key), "<Item>", &opt(&format!("Collect{n}"))),
                    act: ShipAct::Drone(COLLECT + n as u8),
                });
            }
            for j in 0..2 {
                let on = d.land[j];
                let key = if on { "LandNo" } else { "LandYes" };
                answers.push(ShipLine {
                    text: colored(on, &ans(key), "<Land>", &opt(&format!("Land{}", j + 1))),
                    act: ShipAct::Drone(LAND_AT + j as u8),
                });
            }
        }
        answers.push(ShipLine {
            text: colored(
                d.arrange,
                &ans(if d.arrange { "ArrangeNo" } else { "ArrangeYes" }),
                "",
                "",
            ),
            act: ShipAct::Drone(ARRANGE),
        });
        answers.push(ShipLine {
            text: ans("PlayerBack"),
            act: ShipAct::Cancel,
        });
        ShipTalk {
            ship: k,
            text: lines.join("<br>"),
            answers,
            ..ShipTalk::default()
        }
    }

    /// «Атакуй вместе» дрону: «укажи цель» и корабли в радаре игрока (кроме своих дронов), «отмена»,
    /// «выход».
    pub(crate) fn drone_together(&self, me: ShipId, k: ShipId) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let mut answers: Vec<ShipLine> = self
            .radar_ships(i, s)
            .into_iter()
            .filter(|x| !self.is_my_drone(me, *x))
            .map(|x| ShipLine {
                text: self.full_ship_link(i, &self.ships[&x]),
                act: ShipAct::TogetherOn(x),
            })
            .collect();
        answers.push(ShipLine {
            text: self.player_says(i, s, "Talk.Cancel"),
            act: ShipAct::Cancel,
        });
        answers.push(ShipLine {
            text: self.player_says(i, s, "Talk.Exit"),
            act: ShipAct::Exit,
        });
        ShipTalk {
            ship: k,
            text: self.ship_says(i, s, "Talk.Tranclucator.Attack.Ask"),
            answers,
            ..ShipTalk::default()
        }
    }

    /// Атака дрона по цели `t`: дрон всегда согласен — совместная атака, «следовать» и
    /// «искать» сняты. Цель ушла — приветствие и меню.
    pub(crate) fn drone_attack(&mut self, me: ShipId, k: ShipId, t: ShipId) -> ShipTalk {
        let star = self.ships[&k].star;
        if !self
            .ships
            .get(&t)
            .is_some_and(|x| x.star == star && open(x))
        {
            return self.greet_menu(me, k);
        }
        if let Some(d) = self.ships.get_mut(&k).and_then(|s| s.ai.drone.as_mut()) {
            d.follow = false;
            d.seek = false;
        }
        self.joint_attack(k, me, t);
        let text = self.ship_says(
            &self.ships[&me],
            &self.ships[&k],
            "Talk.Tranclucator.Attack.Ok",
        );
        self.say_exit(me, k, text)
    }
}
