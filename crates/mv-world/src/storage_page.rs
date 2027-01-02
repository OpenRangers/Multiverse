//! Склад игрока в сообщениях: страницы `sys_storage<N>` вида 9. Имя предмета и
//! строка состояния — общие, как в карточке предмета.
//!
//! Обновление страниц:
//! - перестраивается при сдаче на склад и взятии, замене корпуса, продаже, покупке корпуса на склад и в начале новой
//!   игры, при работе с зондами и после загрузки с текстами игры;
//! - порядок звёзд и планет — списки корня сейва;
//! - имя из блока конфига читается; имя-замена скрипта — «своё имя» предмета (`GearItem::custom_name`, `SetName`);
//! - товар, положенный на склад в новой игре, стоит 0.
//!
//! Склад у партии общий: записи хранят своего владельца, но любой корабль
//! партии людей видит, берёт и пополняет записи всех кораблей партии у этого места ([`World::store_mates`]); страницы
//! склада у всех игроков партии одинаковые. Богатство корабля для наград (`ai/items.rs`) считает только свои записи.
//! Настройка хоста «Склад: личный» — каждый видит и берёт только своё.

use crate::ai::shop::GEAR_BLOCKS;
use crate::model::*;
use crate::speed::{ENGINE, HULL, TANK};

/// Ключ страницы склада и вид сообщения.
const KEY: &str = "sys_storage";
const KIND: u8 = 9;
/// Строк на странице, после которых начинается новая.
const PAGE_LINES: usize = 40;

const YELLOW: &str = "255,240,100";
const GRAY: &str = "127,127,127";
const RED: &str = "255,0,0";
const AMBER: &str = "254,217,7";
/// Особый модуль.
const SPECIAL: &str = "255,167,84";

/// Модули — особый и обычный — входят в название только у корпуса, оборудования и орудий; у артефактов и прочего — своё имя, имя вида или блока.
pub fn module_in_name(kind: u8) -> bool {
    (HULL..=crate::speed::WEAPON_LAST).contains(&kind)
}

/// Имена видов артефактов 8…41.
pub(crate) const ART_NAMES: [&str; 34] = [
    "Artefact",
    "Artefact2",
    "ArtHull",
    "ArtFuel",
    "ArtSpeed",
    "ArtPower",
    "ArtRadar",
    "ArtScaner",
    "ArtDroid",
    "ArtNano",
    "ArtHook",
    "ArtDef",
    "ArtAnalyzer",
    "ArtMiniExpl",
    "ArtAntigrav",
    "ArtTransmitter",
    "ArtBomb",
    "ArtTranclucator",
    "ArtDefToEnergy",
    "ArtEnergyPulse",
    "ArtEnergyDef",
    "ArtSplinter",
    "ArtDecelerate",
    "ArtMissileDef",
    "ArtForsage",
    "ArtWeaponToSpeed",
    "ArtGiperJump",
    "ArtBlackHole",
    "ArtDefToArms1",
    "ArtDefToArms2",
    "ArtArtefactor",
    "ArtBio",
    "ArtPDTurret",
    "ArtFastRacks",
];

/// Вид корпуса 0…6 → `Items.Hull.ShipType.<…>`; вне 0…6 — пусто.
const SHIP_TYPES: [&str; 7] = [
    "Ranger",
    "Warrior",
    "Pirate",
    "Transport",
    "Liner",
    "Diplomat",
    "Kling",
];

/// Коды видов станций 6…13 (`ShipType.TypeName.<код>`).
const STATION_CODES: [&str; 8] = ["RC", "PB", "WB", "SB", "BK", "MC", "CB", "UB"];

/// Вид зонда.
pub const SATELLITE: u8 = 73;

fn color(c: &str, s: &str) -> String {
    format!("<color={c}>{s}</color>")
}

/// Запись склада одного места: звезда, вид места, место, имя, «снаряжение» (пробел и состояние), вес, стоимость.
struct Entry {
    star: StarId,
    place_kind: u8,
    place: u32,
    name: String,
    weight: i32,
    cost: u32,
}

impl World {
    /// Строка `Lang.dat` (нет — пусто).
    fn lang(&self, key: &str) -> String {
        self.lines_opt(key).unwrap_or_default()
    }

    /// Шаблон модуля по ссылке (хэш имени, иначе номер).
    pub(crate) fn module_tpl(&self, m: &ModRef) -> Option<&crate::shopdata::MicroModule> {
        self.rules.shop.module_by(m)
    }

    /// Описание награды. В карточке предмета остаётся отдельный ключ Text.
    pub(crate) fn reward_item_text(&self, it: &GearItem, player: &str) -> String {
        let key = match it.kind {
            8 | 9 if !it.name.is_empty() => {
                format!("Artefacts.CustomArtefacts.{}.Description", it.name)
            }
            10..=41 => format!(
                "Artefacts.{}.Description",
                ART_NAMES[usize::from(it.kind - 8)]
            ),
            crate::item_look::USELESS if !it.name.is_empty() => {
                format!("UselessItems.{}.Description", it.name)
            }
            _ => return String::new(),
        };
        let text = self.lang(&key);
        let text = if it.kind == crate::item_look::USELESS {
            text.replace("<br>", "\r\n").replace("<ll>", "\r\n \r\n")
        } else {
            crate::talk::prep_text(&text)
        };
        text.replace("<Player>", &crate::talk::yellow(player))
    }

    /// ItemName: в перечнях показывают вид снаряжения
    /// без уровня, серии и названий установленных микромодулей.
    pub(crate) fn short_item_name(&self, it: &GearItem) -> String {
        let key = match it.kind {
            HULL => "Items.Hull.ShortName".to_owned(),
            43..=49 => format!("Items.{}.ShortName", GEAR_BLOCKS[usize::from(it.kind - 43)]),
            50..=67 => format!("Items.Weapon.Name.{}", it.kind - 49),
            68 if !it.name.is_empty() => format!("Items.Weapon.Name.{}", it.name),
            _ => return self.item_name(it),
        };
        self.lines_opt(&key)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.item_name(it))
    }

    /// Общее имя предмета.
    pub fn item_name(&self, it: &GearItem) -> String {
        // «Своё имя», заданное скриптом (`SetName`), — вместо любого другого.
        if !it.custom_name.is_empty() {
            return self.with_module_name(it, it.custom_name.clone());
        }
        let k = it.kind;
        if k == crate::item_look::MODULE
            && let Some(name) = self.item_look_name(it)
        {
            return name;
        }
        let typed = |base: &str| {
            self.lang(&format!("{base}.Name"))
                .replace("<Type>", &self.lang(&format!("{base}.Type.{}", it.tech)))
        };
        // Имя особого модуля вместо названия — только у видов 42…68.
        let special = (it.special.as_ref())
            .filter(|_| module_in_name(k))
            .and_then(|m| self.module_tpl(m));
        if let Some(tpl) = special {
            let tinted = |n: &str| {
                let tint = self
                    .module_look_block(tpl.hash)
                    .and_then(|b| b.get("Color"))
                    .filter(|s| !s.is_empty())
                    .unwrap_or(SPECIAL);
                color(tint, n)
            };
            let own = match k {
                // Корпус: `<Type>` в имени — уровень корпуса; пустое имя остаётся пустым.
                HULL if tpl.name.is_empty() => Some(String::new()),
                HULL => {
                    let level = self.lang(&format!("Items.Hull.Type.{}", it.tech));
                    Some(tinted(&tpl.name.replace("<Type>", &level)))
                }
                // Оборудование с пустым именем модуля называется как обычно.
                43..=49 => (!tpl.name.is_empty()).then(|| tinted(&tpl.name)),
                // Орудие: только при `TextReplace`, без своего цвета, и пустое имя остаётся пустым.
                _ => (!tpl.text_replace.is_empty()).then(|| tpl.name.clone()),
            };
            if let Some(own) = own {
                return self.with_module_name(it, own);
            }
        }
        let base = match k {
            0..=7 => self.lang(&format!("Items.Goods.Name.{}", k + 1)),
            crate::drone::ART_TRANCLUCATOR if self.drone_records.contains_key(&it.id) => {
                let drone = &self.drone_records[&it.id];
                if drone.name.is_empty() {
                    format!(
                        "{}-{}",
                        self.lang("Artefacts.ArtTranclucator.Name"),
                        drone.id
                    )
                } else {
                    drone.name.clone()
                }
            }
            8 | 9 if !it.name.is_empty() => {
                self.lang(&format!("Artefacts.CustomArtefacts.{}.Name", it.name))
            }
            crate::item_look::PROTOPLASM => self.item_look_name(it).unwrap_or_default(),
            8..=41 => self.lang(&format!("Artefacts.{}.Name", ART_NAMES[usize::from(k - 8)])),
            HULL => {
                let ship = SHIP_TYPES
                    .get(usize::from(it.hull_kind))
                    .map(|t| self.lang(&format!("Items.Hull.ShipType.{t}")))
                    .unwrap_or_default();
                typed("Items.Hull").replace("<ShipType>", &ship)
            }
            43..=49 => {
                let block = format!("Items.{}", GEAR_BLOCKS[usize::from(k - 43)]);
                // Своя фракция (моды) — `Items.<вид>.<фракция>Name`.
                // С особым модулем, даже безымянным, — обычное название.
                let own = (!it.faction.is_empty() && special.is_none())
                    .then(|| self.lang(&format!("{block}.{}Name", it.faction)))
                    .filter(|n| !n.is_empty());
                if let Some(own) = own {
                    own
                } else if it.owner == 5 {
                    self.lang(&format!("{block}.KlingName"))
                } else {
                    typed(&block)
                }
            }
            50..=67 => self.lang(&format!("Items.Weapon.Name.{}", k - 49)),
            // Своё орудие мода — по имени описания.
            crate::custom_weapons::KIND => self.lang(&format!("Items.Weapon.Name.{}", it.name)),
            71 => self.lang("MicroModuls.Name"),
            72 => self.lang("Items.Cistern.Name"),
            SATELLITE => {
                format!(
                    "{} {}",
                    self.lang("Items.Satellite.Name"),
                    self.probe_name(it)
                )
            }
            74 => self.lang("Items.TreasureMap.Name"),
            // Бесполезный и счётный предмет — по имени блока.
            70 if !it.name.is_empty() => self.lang(&format!("UselessItems.{}.Name", it.name)),
            75 if !it.name.is_empty() => {
                self.lang(&format!("Items.CustomCountables.{}.Name", it.name))
            }
            _ => String::new(),
        };
        self.with_module_name(it, base)
    }

    pub(crate) fn probe_name(&self, it: &GearItem) -> String {
        let t = it.satellite.map_or(0, |s| s.kind);
        format!(
            "{}-{}",
            self.lang(&format!("Items.Satellite.{t}.Name")),
            it.id % 100 + 1
        )
    }

    /// Название с припиской обычного модуля — тоже только у видов 42…68.
    fn with_module_name(&self, it: &GearItem, base: String) -> String {
        let Some(m) = it
            .mm
            .as_ref()
            .and_then(|r| self.module_tpl(r))
            .filter(|m| module_in_name(it.kind) && !m.name.is_empty())
        else {
            return base;
        };
        let tint = self
            .module_look_block(m.hash)
            .and_then(|b| b.get("Color"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                crate::item_look::tier_color(crate::item_look::module_tier(m.priority))
            });
        let name = if m.name.contains('"') {
            m.name.clone()
        } else {
            format!("\"{}\"", m.name)
        };
        format!("{base} {}", color(tint, &name))
    }

    /// Строка состояния предмета склада игрока `sid`: текст с цветом или пусто.
    pub fn item_state(&self, sid: ShipId, it: &GearItem) -> String {
        let k = it.kind;
        let checked = matches!(k, 8 | 10..=22 | 26..=34 | 39..=41 | 43..=68 | SATELLITE);
        if !checked {
            return String::new();
        }
        let tk = self.ships.get(&sid).map_or(0, |s| s.gear.tech_knowledge);
        let can_use = self
            .ships
            .get(&sid)
            .is_none_or(|s| self.usable_by_tech(s, it));
        let cant_repair = !self.repair_tech(it, i32::from(tk));
        // П. 1–3 кончают выбор сразу: ни «сломано», ни «ремонт недоступен» этот текст не заменяют.
        if !can_use || (it.broken && cant_repair && k != TANK && k != ENGINE) {
            return color(RED, &self.lang("Items.Equpments.CanNotBeUsed"));
        }
        let text = if it.broken {
            let key = match k {
                43..=49 => format!("Items.{}.Broken", GEAR_BLOCKS[usize::from(k - 43)]),
                50..=68 => "Items.Weapon.Broken".to_string(),
                SATELLITE => "Items.Satellite.Broken".to_string(),
                _ => format!("Artefacts.{}.Broken", ART_NAMES[usize::from(k - 8)]),
            };
            color(RED, &self.lang(&key))
        } else if (8..=41).contains(&k) {
            String::new()
        } else if it.condition < 20.0 {
            color(AMBER, &self.lang("Items.Equpments.SmallDuration"))
        } else if it.condition < 50.0 {
            color(GRAY, &self.lang("Items.Equpments.AverageDuration"))
        } else {
            String::new()
        };
        // П. 7: пользоваться умеет, чинить — ещё нет (любой износ; из сломанных сюда доходят только бак и двигатель).
        if cant_repair {
            return color(GRAY, &self.lang("Items.Equpments.CanNotBeRepaired"));
        }
        text
    }

    /// Полное имя места склада: планета — «Планета» и имя (главная пиратская — только имя), станция — вид и имя.
    fn storage_place_name(&self, kind: u8, place: u32) -> String {
        if kind == 0 {
            return self.planets.get(&place).map_or_else(String::new, |p| {
                if p.ai.main_pirate {
                    p.name.clone()
                } else {
                    format!("{} {}", self.lang("Planet.Name"), p.name)
                }
            });
        }
        self.ships.get(&place).map_or_else(String::new, |s| {
            if !s.ai.type_key.is_empty() {
                let prefix = self.lang(&format!("ShipType.TypeName.{}", s.ai.type_key));
                return if prefix.is_empty() {
                    s.name.clone()
                } else {
                    format!("{prefix} {}", s.name)
                };
            }
            match STATION_CODES.get(usize::from(s.look.label.wrapping_sub(6))) {
                Some(code) => format!(
                    "{} {}",
                    self.lang(&format!("ShipType.TypeName.{code}")),
                    s.name
                ),
                None => s.name.clone(),
            }
        })
    }

    fn storage_star(&self, kind: u8, place: u32) -> StarId {
        if kind == 0 {
            self.planets.get(&place).map_or(0, |p| p.star)
        } else {
            self.ships.get(&place).map_or(0, |s| s.star)
        }
    }

    /// Корабль партии людей: у игрока, человека слепка (метка 255) или свободный корабль игрока слепка.
    pub(crate) fn party_ship(&self, id: ShipId) -> bool {
        self.player_ships_free.contains(&id)
            || self
                .ships
                .get(&id)
                .is_some_and(|s| s.human || s.player.is_some())
    }

    /// Чьи записи склада видит и берёт корабль `sid`: у корабля партии — всех кораблей партии, у прочих и при личном складе — только свои.
    pub fn store_mates(&self, sid: ShipId) -> Vec<ShipId> {
        if !self.party_ship(sid) || self.private_storage {
            return vec![sid];
        }
        let mut v: Vec<ShipId> = self
            .ships
            .keys()
            .copied()
            .filter(|&id| self.party_ship(id))
            .collect();
        for &f in &self.player_ships_free {
            if !v.contains(&f) {
                v.push(f);
            }
        }
        v
    }

    /// Перестроить страницы склада у всех, кто делит склад с `sid` (партия — общий склад): записи по порядку
    /// склада, места с чертами, перенос страницы после 40 строк, лишние страницы и голый ключ удаляются. День
    /// сообщений — текущий, даже если текст прежний.
    pub fn rebuild_storage(&mut self, sid: ShipId) {
        let order = self.storage_sort_order();
        self.update_storage_pages(sid, &order, true);
        self.apply_storage_order(&order);
    }

    /// Экран корабля закрыт или перестроен, экран необитаемой планеты закрыт: склад сортируется всегда, даже если ничего не тронули.
    pub(crate) fn storage_screen_closed(&mut self, sid: ShipId) {
        if self.ai.texts.is_empty() {
            self.sort_storage();
        } else {
            self.rebuild_storage(sid);
        }
    }

    /// Перестроить страницы склада у каждого корабля партии людей по его доле склада. Без текстов `Lang.dat` — ничего: страница вышла бы с пустыми подписями.
    pub(crate) fn rebuild_party_storage(&mut self) {
        if self.ai.texts.is_empty() {
            return;
        }
        let ids: Vec<ShipId> = self
            .ships
            .keys()
            .copied()
            .filter(|&id| self.party_ship(id))
            .collect();
        if ids.is_empty() {
            return;
        }
        let order = self.storage_sort_order();
        for id in ids {
            let mates = self.store_mates(id);
            self.rebuild_storage_of(id, &mates, &order, false);
        }
        self.apply_storage_order(&order);
    }

    pub(crate) fn storage_at_landing(&mut self, sid: ShipId) -> bool {
        let Some(s) = self.ships.get(&sid) else {
            return false;
        };
        let station = s
            .docked
            .and_then(|id| self.ships.get(&id))
            .is_some_and(|t| (6..=13).contains(&t.ship_type));
        let planet = s.planet.is_some_and(|id| {
            self.planets
                .get(&id)
                .is_some_and(|p| matches!(p.owner, 0..=4 | 7))
                && self
                    .planet_relation_to(id, sid)
                    .is_some_and(|r| crate::infoship::relation_level(r) > 0)
        });
        if station || planet {
            self.storage_screen_closed(sid);
        }
        station || planet
    }

    /// Обновить текст страниц при переносе предмета. Список склада в этот момент сохраняет порядок добавления.
    pub(crate) fn refresh_storage_pages(&mut self, sid: ShipId) {
        let order = self.storage_sort_order();
        self.update_storage_pages(sid, &order, false);
    }

    fn update_storage_pages(
        &mut self,
        sid: ShipId,
        order: &[crate::shipcmd::store_cell::Rec],
        touch: bool,
    ) {
        let mates = self.store_mates(sid);
        for &m in &mates {
            if self.ships.contains_key(&m) {
                self.rebuild_storage_of(m, &mates, order, touch);
            }
        }
    }

    fn rebuild_storage_of(
        &mut self,
        sid: ShipId,
        mates: &[ShipId],
        order: &[crate::shipcmd::store_cell::Rec],
        touch: bool,
    ) {
        use crate::shipcmd::store_cell::Rec;
        let mut list = Vec::new();
        for &rec in order {
            let entry = match rec {
                Rec::Goods(i) => {
                    let g = &self.storage[i];
                    if g.count <= 0 || !mates.contains(&g.ship) {
                        continue;
                    }
                    Entry {
                        star: self.storage_star(g.place_kind, g.place),
                        place_kind: g.place_kind,
                        place: g.place,
                        name: format!(
                            "- {}",
                            self.lang(&format!("Items.Goods.Name.{}", g.kind + 1))
                        ),
                        weight: g.count,
                        cost: g.price,
                    }
                }
                Rec::Item(i) => {
                    let x = &self.stored_items[i];
                    if !mates.contains(&x.ship) {
                        continue;
                    }
                    let it = &x.item;
                    Entry {
                        star: self.storage_star(x.place_kind, x.place),
                        place_kind: x.place_kind,
                        place: x.place,
                        name: format!("- {} {}", self.item_name(it), self.item_state(sid, it)),
                        weight: it.size,
                        cost: it.price.max(0) as u32,
                    }
                }
            };
            list.push(entry);
        }
        let pages = self.storage_pages(sid, &list);
        let day = self.day as i32;
        let n = pages.len();
        for (i, text) in pages.into_iter().enumerate() {
            let key = format!("{KEY}{}", i + 1);
            // Перестройка по событию ставит нынешний день и при том же тексте (`touch`). Без неё страница не менялась: день
            // остаётся.
            let same = !touch
                && self.ships.get(&sid).is_some_and(|s| {
                    s.ai.messages
                        .iter()
                        .any(|m| m.key == key && m.kind == KIND && m.text == text)
                });
            if !same {
                self.upsert_message(sid, &key, KIND, day, text);
            }
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.messages.retain(|m| {
                let rest = m.key.strip_prefix(KEY);
                match rest {
                    Some("") => false,
                    Some(r) => r.parse::<usize>().map_or(true, |p| p <= n),
                    None => true,
                }
            });
        }
    }

    pub fn drop_coop_storage_pages(&mut self) -> usize {
        let mut n = 0;
        for s in self.ships.values_mut() {
            let before = s.ai.messages.len();
            s.ai.messages.retain(|m| !m.key.starts_with("sys_storagP"));
            n += before - s.ai.messages.len();
        }
        let owner = self
            .stored_items
            .iter()
            .map(|x| x.ship)
            .chain(self.storage.iter().map(|g| g.ship))
            .chain(
                self.ships
                    .values()
                    .filter(|s| !s.ai.satellites.is_empty())
                    .map(|s| s.id),
            )
            .chain(
                self.ships
                    .values()
                    .filter_map(|s| s.ai.drone.as_ref().map(|d| d.master)),
            )
            .find(|&s| self.party_ship(s));
        // Без текстов `Lang.dat` страница вышла бы с пустыми подписями и затёрла бы страницу сейва: загрузчик зовёт это
        // до подключения текстов, сервер — ещё раз после ([`World::attach_texts`] в `host::attach_scripts`).
        if let Some(s) = owner
            && !self.ai.texts.is_empty()
        {
            if self.private_storage {
                self.rebuild_party_storage();
            } else {
                // Загрузка сортирует список, но день страницы с тем же текстом не трогает.
                let order = self.storage_sort_order();
                self.update_storage_pages(s, &order, false);
                self.apply_storage_order(&order);
            }
        }
        n
    }

    /// Сводки по орбитам и звёздам: заголовок места и каждая запись считаются за одну строку.
    fn storage_summaries(&self, sid: ShipId, dash: &str) -> ((String, usize), (String, usize)) {
        use std::fmt::Write;
        let mut probes = (String::new(), 0);
        let mut drones = (String::new(), 0);
        let me = &self.ships[&sid];
        let mut fleet = std::collections::BTreeMap::<_, Vec<_>>::new();
        for s in self.ships.values().filter(|s| {
            !s.hyper
                && s.ai.drone.as_ref().is_some_and(|d| d.master == sid)
                && crate::targets::hull_hp(s).is_some_and(|hp| hp > 0)
        }) {
            fleet.entry(s.star).or_default().push(s);
        }
        if fleet.is_empty() && me.ai.satellites.is_empty() {
            return (probes, drones);
        }
        let speeds = ["0,128,255", "0,255,0", AMBER];
        let number = |v: i64, c: &str| {
            if v > 0 {
                color(c, &v.to_string())
            } else {
                color(GRAY, "-")
            }
        };
        let mut stars: Vec<_> = self.stars.values().collect();
        let order = |ids: &[u32]| {
            ids.iter()
                .enumerate()
                .map(|(i, &id)| (id, i))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let star_order = order(&self.ai.star_order);
        let planet_order = order(&self.ai.planet_order);
        stars.sort_by_key(|s| star_order.get(&s.id).copied().unwrap_or(usize::MAX));
        for star in stars {
            let system = self
                .lang("FormShip.StorageInfo.Star")
                .replace("<Star>", &star.name);
            let mut planets = star.planets.clone();
            planets.sort_by_key(|id| planet_order.get(id).copied().unwrap_or(usize::MAX));
            for pid in &planets {
                let Some(p) = self.planets.get(pid) else {
                    continue;
                };
                let mut first = true;
                for it in &me.ai.satellites {
                    let Some(t) = it.satellite.filter(|t| t.planet == *pid) else {
                        continue;
                    };
                    if first {
                        let done = self.explored(sid, *pid);
                        let mut terrain = self.lang("FormShip.StorageInfo.PlanetNO");
                        for (i, tag) in ["<Water>", "<Land>", "<Hill>"].iter().enumerate() {
                            terrain = terrain.replace(
                                tag,
                                &number(
                                    i64::from(p.surface[i * 2]) - i64::from(done[i]),
                                    speeds[i],
                                ),
                            );
                        }
                        let _ = write!(
                            probes.0,
                            "\r\n{dash}<td=250><align=center>{}{} {terrain}</align>\r\n{dash}",
                            color(YELLOW, &format!("{system}. ")),
                            color(YELLOW, &format!("{}.", self.storage_place_name(0, *pid)))
                        );
                        probes.1 += 1;
                        first = false;
                    }
                    let speed = [0, 1, 2]
                        .map(|i| number(i64::from(t.speed[i]), speeds[i]))
                        .join("/");
                    let whole = it.condition.max(0.0) as i32;
                    let tenth = (it.condition.max(0.0) * 10.0) as i32 % 10;
                    let c = match whole {
                        76.. => "0,255,0",
                        51..=75 => YELLOW,
                        26..=50 => AMBER,
                        _ => RED,
                    };
                    let status = if it.broken
                        || crate::planet_finds::probe_days(self.terrain_days(sid, *pid), t.speed)
                            == 0
                    {
                        format!(" {}", color(RED, &self.lang("Items.Satellite.WorkEnd")))
                    } else {
                        String::new()
                    };
                    let _ = write!(
                        probes.0,
                        "- {}<td=200><align=right>{}</align><td=280><align=right>{speed}</align><td=370><align=right>{}</align><td=390>{status}\r\n",
                        self.item_name(it),
                        color("0,255,0", &it.size.to_string()),
                        color(c, &format!("{whole}.{tenth}%"))
                    );
                    probes.1 += 1;
                }
            }
            if let Some(group) = fleet.get_mut(&star.id) {
                group.sort_by_key(|s| (s.list_pos, s.id));
                let _ = write!(
                    drones.0,
                    "\r\n{dash}<td=240><align=center>{}</align>\r\n{dash}",
                    color(YELLOW, &system)
                );
                drones.1 += 1;
                for d in group {
                    let _ = write!(drones.0, "- {}\r\n", d.name);
                    drones.1 += 1;
                }
            }
        }
        (probes, drones)
    }

    /// Тексты страниц склада по записям.
    fn storage_pages(&self, sid: ShipId, list: &[Entry]) -> Vec<String> {
        let main = self.lang("FormShip.StorageInfo.Main");
        let header = |label: &str| {
            format!(
                "<color=0,255,0>{main}{label}<color={YELLOW}><td=400><align=right>{}</align><td=490><align=right>{}</align></color></color>\r\n",
                self.lang("FormShip.StorageInfo.Size"),
                self.lang("FormShip.StorageInfo.Cost"),
            )
        };
        let label = |n: usize| {
            format!(
                " ({} {})",
                self.lang("FormShip.StorageInfo.Page"),
                color("255,0,255", &n.to_string())
            )
        };
        let dash = format!("{}\r\n", color(GRAY, &"-".repeat(98)));
        // Страницы — тело без заголовка; заголовок с меткой ставится в конце, когда известно их число.
        let mut bodies: Vec<String> = vec![String::new()];
        let mut lines = 1;
        let mut place = None;
        for e in list {
            if lines > PAGE_LINES {
                bodies.push(String::new());
                lines = 1;
                place = None;
            }
            let body = bodies.last_mut().expect("страница");
            if place != Some((e.place_kind, e.place)) {
                place = Some((e.place_kind, e.place));
                let star = self
                    .stars
                    .get(&e.star)
                    .map_or_else(String::new, |z| z.name.clone());
                let star = self
                    .lang("FormShip.StorageInfo.Star")
                    .replace("<Star>", &star);
                body.push_str(&dash);
                body.push_str(&format!(
                    "<td=250><align=center>{}{}</align>\r\n",
                    color(YELLOW, &format!("{star}. ")),
                    color(
                        YELLOW,
                        &format!("{}.", self.storage_place_name(e.place_kind, e.place))
                    )
                ));
                body.push_str(&dash);
                lines += 3;
            }
            body.push_str(&format!(
                "{}<td=400><align=right>{}</align><td=490><align=right>{}</align>\r\n",
                e.name,
                color("0,255,0", &e.weight.to_string()),
                color("0,255,255", &e.cost.to_string())
            ));
            lines += 1;
        }
        let record_pages = if list.is_empty() { 0 } else { bodies.len() };
        let (probes, drones) = self.storage_summaries(sid, &dash);
        if list.is_empty() && probes.1 == 0 && drones.1 == 0 {
            return Vec::new();
        }
        for (text, count) in [probes, drones] {
            if count == 0 {
                continue;
            }
            if !list.is_empty() && lines + count > 45 {
                bodies.push(String::new());
            }
            bodies.last_mut().expect("страница").push_str(&text);
        }
        let many = bodies.len() > 1;
        bodies
            .into_iter()
            .enumerate()
            .map(|(i, b)| {
                let l = if many { label(i + 1) } else { String::new() };
                if i < record_pages {
                    header(&l) + &b
                } else {
                    format!("{}\r\n{b}", color("0,255,0", &format!("{main}{l}")))
                }
            })
            .collect()
    }
}
