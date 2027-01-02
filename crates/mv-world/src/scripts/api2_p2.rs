use super::api_more::REF_HOLE;
use super::api_more2::REF_CON;
use super::events::{REF_ASTEROID, REF_MISSILE};
use super::tutorial::{REF_PLACE, REF_SITEM};
use super::{Host, REF_ITEM, REF_MASK, REF_PLANET, REF_SHIP, REF_STAR, script_player};
use crate::ai::view::{
    LABEL_DOMINATOR, LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT,
};
use crate::drone::LABEL_TRANCLUCATOR;
use crate::model::*;
use crate::shipcmd::store_cell::Rec;
use mv_script::{Value, Var};
use std::collections::{BTreeMap, BTreeSet};

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::Str(s)) => s.clone(),
        Some(Value::Int(x)) => x.to_string(),
        Some(Value::Dword(x)) => x.to_string(),
        Some(Value::Float(x)) => mv_script::value::float_text(*x),
        _ => String::new(),
    }
}

pub(super) fn ship_kind(s: &Ship) -> u32 {
    if s.is_station() {
        return s.ship_type.clamp(6, 13) as u32;
    }
    match s.look.label {
        l @ 0..=LABEL_TRANCLUCATOR => u32::from(l),
        _ => s.ship_type.clamp(0, 13) as u32,
    }
}

/// Бит маски `ChangeGlobalRelationsShips`.
pub(super) fn relations_ship_kind(s: &Ship) -> Option<u8> {
    if s.is_station() {
        return Some(8);
    }
    match s.look.label {
        LABEL_RANGER | 255 => Some(0),
        LABEL_MILITARY => Some(1),
        LABEL_PIRATE => Some(2),
        LABEL_TRANSPORT if s.ai.sub_kind <= 2 => Some(3 + s.ai.sub_kind),
        LABEL_DOMINATOR => Some(6),
        LABEL_TRANCLUCATOR => Some(7),
        _ => None,
    }
}

/// Блок `путь` текстов мира строкой: значения параметров подряд, вложенные блоки —
/// в `{…}`; нет блока — `None`.
fn block_code(texts: &BTreeMap<String, String>, path: &str) -> Option<String> {
    let prefix = format!("{path}.");
    let mut out = String::new();
    let mut found = false;
    let mut subs = BTreeSet::new();
    for (k, v) in texts.range(prefix.clone()..) {
        let Some(rest) = k.strip_prefix(&prefix) else {
            break;
        };
        found = true;
        match rest.split_once('.') {
            None => out.push_str(v),
            Some((sub, _)) => {
                if subs.insert(sub.to_string()) {
                    out.push('{');
                    out.push_str(&block_code(texts, &format!("{prefix}{sub}")).unwrap_or_default());
                    out.push('}');
                }
            }
        }
    }
    found.then_some(out)
}

/// Срок по умолчанию записи здоровья `n`: облучение — 30 суток, болезни
/// и стимуляторы — по таблицам.
fn health_len(cfg: &crate::balance::Medicine, n: usize) -> i32 {
    match n {
        0 => cfg.radiation_days,
        1..=12 => cfg.illnesses[n - 1].len,
        _ => cfg.stimulants[n - 13].0,
    }
}

/// Условие «корабль в месте» ([`Host::inside`]).
type InPlace<'a> = Box<dyn Fn(&Ship) -> bool + 'a>;

impl Host<'_> {
    pub(super) fn api2_p2(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "ObjectType" => Ok(Value::Int(self.object_type(a.first()))),
            "StarName" | "PlanetName" => {
                let [v] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 1 аргумент")));
                };
                let n = if name == "StarName" {
                    Self::obj(v, REF_STAR)
                        .and_then(|id| self.w.stars.get(&id))
                        .map(|s| s.name.clone())
                } else {
                    Self::obj(v, REF_PLANET)
                        .and_then(|id| self.w.planets.get(&id))
                        .map(|p| p.name.clone())
                };
                Ok(Value::Str(n.unwrap_or_default()))
            }
            "ShipSubType" => Ok(self.ship_sub_type(a)),
            "HullSeries" => Ok(self.hull_series(a)),
            "ShipAngle" => {
                let Some(s) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_SHIP))
                    .and_then(|id| self.w.ships.get_mut(&id))
                else {
                    return Some(Ok(Value::Empty));
                };
                let old = s.angle;
                // Деление на ноль в коде мода даёт бесконечность, а в файл партии угол пишется числом.
                if let Some(v) = a.get(1).map(Value::as_f64).filter(|v| v.is_finite()) {
                    s.angle = v;
                }
                Ok(Value::Float(old))
            }
            "ArtTranclucatorToShip" => {
                let id = self.item_ref(a.first());
                Ok(id
                    .and_then(|id| self.w.drone_records.get(&id))
                    .map_or(Value::Empty, |s| Value::Dword(REF_SHIP | s.id)))
            }
            "GetShipExpByType" => {
                let Some(s) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_SHIP))
                    .and_then(|id| self.w.ships.get(&id))
                else {
                    return Some(Ok(Value::Empty));
                };
                let player = s.human || s.player.is_some();
                let src = s.ai.exp_src;
                let exp = match a.get(1).map(Value::as_i64) {
                    Some(k @ 1..=4) if player => src[(k - 1) as usize],
                    Some(5) if player => s.ai.exp - src.iter().sum::<i64>(),
                    _ => s.ai.exp,
                };
                Ok(Value::Int(
                    exp.clamp(i32::MIN.into(), i32::MAX.into()) as i32
                ))
            }
            "NewsAdd" => {
                let [t] = a else {
                    return Some(Err("Error.Script NewsAdd: ровно 1 аргумент".into()));
                };
                let t = text(Some(t));
                let day = self.w.day as i32;
                let own = self.w.own_news();
                let ships: Vec<ShipId> = (self.w.players.values().map(|p| p.ship))
                    .filter(|&s| own.is_none_or(|o| o == s))
                    .collect();
                for sid in ships {
                    self.w.upsert_message(sid, "", 0, day, t.clone());
                }
                Ok(Value::Empty)
            }
            "GalaxyEventsTextData" => {
                let ev = a
                    .first()
                    .and_then(|v| usize::try_from(v.as_i64()).ok())
                    .and_then(|n| self.w.ai.events.get(n));
                Ok(match (ev, a.get(1)) {
                    (None, _) => Value::Int(0),
                    (Some(e), None) => Value::Int(e.texts.len() as i32),
                    (Some(e), Some(k)) => Value::Str(
                        usize::try_from(k.as_i64())
                            .ok()
                            .and_then(|k| e.texts.get(k))
                            .cloned()
                            .unwrap_or_default(),
                    ),
                })
            }
            "CountBox" => {
                if a.len() < 4 {
                    return Some(Err(few(name)));
                }
                let int = |i: usize, d: i32| a.get(i).map_or(d, |v| v.as_i64() as i32);
                let (min, max) = (int(2, 0), int(3, 0));
                self.modal(crate::modal::Ask::Count {
                    title: text(a.first()),
                    text: text(a.get(1)),
                    min,
                    max,
                    price: int(4, 0),
                    limit: int(6, max),
                    avail: int(7, max),
                    total: int(8, 100_000_000),
                    start: int(9, min),
                })
            }
            "InterfaceState" => self.interface_state(a),
            "InterfaceText" | "InterfaceImage" | "InterfaceSize" => self.interface_field(name, a),
            "SwitchToMirrorImage" => self.switch_mirror(a),
            "HullDamageSuspectibility" => self.hull_damage(a),
            "ShipNearbyShips" => {
                self.log("ShipNearbyShips: функция DLL SRU недоступна, пустая ссылка".into());
                Ok(Value::Dword(0))
            }
            "FormChange" => {
                let want = match a.first() {
                    Some(Value::Str(s)) => s.clone(),
                    _ => String::new(),
                };
                if want.is_empty()
                    && let Some(r) = &self.form_req
                {
                    return Some(Ok(Value::Str(r.clone())));
                }
                // Событие показа или закрытия экрана: следующий экран знает один клиент, а меню игры — не экран партии. Отвечает
                // мир: по ответу `GameMenu` мод ExpBK оставлял бы служебный предмет в трюме.
                if want.is_empty() && self.w.form_now.is_some() {
                    return Some(Ok(Value::Str(String::new())));
                }
                // Код реплики и ответа разговора в космосе: закрывается только окно разговора, заказанный экран не
                // открывается; ответы-переходы правительства сами ставят следующий экран.
                use super::flow::TalkCode;
                let v = match self.w.script_flow.talk_code {
                    TalkCode::Space if !want.is_empty() => {
                        self.w.script_flow.leave_talk = true;
                        Ok(Value::Str(String::new()))
                    }
                    // Экран корабля не «следующий»: он открывается поверх и при них — если код ещё не закрыл экран
                    // места другим переходом.
                    TalkCode::OwnScreen
                        if !want.is_empty()
                            && (want != "Ship"
                                || self.form_req.as_ref().is_some_and(|r| r != "Ship")) =>
                    {
                        Ok(Value::Str(String::new()))
                    }
                    // Экран корабля поверх экрана места при ждущих заявках скрипта не открывается.
                    _ if want == "Ship" && self.ship_screen_waits() => {
                        Ok(Value::Str(String::new()))
                    }
                    _ => {
                        let v = self.ui_ask(name, a);
                        if v.is_ok()
                            && want == "Galaxy"
                            && let Some(ship) = script_player(self.w)
                        {
                            self.w.modal.map_teleport.insert(ship);
                        }
                        v
                    }
                };
                if want.is_empty() && matches!(v, Ok(Value::Empty)) {
                    // Закрываем форму без клиента (например при восстановлении).
                    // Вопрос FormChange() возвращает строку и при отсутствии перехода.
                    return Some(Ok(Value::Str(String::new())));
                }
                if v.is_ok() && !want.is_empty() {
                    if want == "EquipmentShop"
                        && let Some(sid) = super::script_player(self.w)
                        && let Some(b) = self.w.bridges.get_mut(&sid).filter(|b| b.mode > 0)
                    {
                        b.shop_requested = true;
                    }
                    self.form_req = Some(want);
                }
                v
            }
            "CanSellItem" => Ok(self.can_sell(a)),
            "EqCustomFaction" => {
                let id = self.item_ref(a.first());
                let Some(it) = id
                    .and_then(|id| self.item_mut(id))
                    .filter(|i| (42..=68).contains(&i.kind))
                else {
                    return Some(Ok(Value::Str(String::new())));
                };
                let old = it.faction.clone();
                if let Some(v) = a.get(1) {
                    it.faction = text(Some(v));
                }
                Ok(Value::Str(old))
            }
            "CreateCustomWeapon" => {
                let [n, size, level, owner] = a else {
                    return Some(Err("Error.Script CreateEquipment".into()));
                };
                let n = text(Some(n));
                let Some(cw) = self
                    .w
                    .ai
                    .custom_weapons
                    .iter()
                    .find(|c| c.name == n)
                    .cloned()
                else {
                    return Some(Err(format!("Cant find custom weapon info = {n}")));
                };
                let id = self.w.take_item_id();
                let it = crate::loot::custom_weapon_item(
                    &self.w.rules.balance.economy,
                    &cw,
                    level.as_i64() as u8,
                    size.as_i64().clamp(0, i64::from(i32::MAX)) as i32,
                    owner.as_i64().clamp(0, 255) as u8,
                    id,
                );
                self.w.ai.script_items.insert(id, it);
                Ok(Value::Dword(REF_ITEM | id))
            }
            "ItemExtraSpecialsAddByType"
            | "ItemExtraSpecialsDeleteByType"
            | "ItemExtraSpecialsCountByType" => self.extra_specials(name, a),
            "StorageItems" => {
                let list = self.storage_list();
                let Some(n) = a.first() else {
                    return Some(Ok(Value::Int(list.len() as i32)));
                };
                let rec = usize::try_from(n.as_i64()).ok().and_then(|n| list.get(n));
                Ok(Value::Dword(
                    rec.map_or(0, |&r| REF_ITEM | self.storage_item(r)),
                ))
            }
            "StorageItemLocation" => {
                let list = self.storage_list();
                let rec = a
                    .first()
                    .and_then(|n| usize::try_from(n.as_i64()).ok())
                    .and_then(|n| list.get(n))
                    .map(|&r| match r {
                        Rec::Item(i) => {
                            let x = &self.w.stored_items[i];
                            (x.place_kind, x.place)
                        }
                        Rec::Goods(i) => {
                            let g = &self.w.storage[i];
                            (g.place_kind, g.place)
                        }
                    });
                Ok(Value::Dword(match rec {
                    None => 0,
                    Some((0, place)) => REF_PLANET | place,
                    Some((_, place)) => REF_SHIP | place,
                }))
            }
            "GetItemFromStorage" => {
                let Some(r) = a.first().and_then(|n| self.storage_selection(n.as_i64())) else {
                    return Some(Ok(Value::Dword(0)));
                };
                let id = self.storage_item(r);
                let (owner, it) = match r {
                    Rec::Item(i) => {
                        let row = self.w.stored_items.remove(i);
                        (row.ship, row.item)
                    }
                    // Товар — вся партия записи.
                    Rec::Goods(i) => {
                        self.w.ai.stored_goods_items.remove(&id);
                        let row = self.w.storage.remove(i);
                        (row.ship, row.item())
                    }
                };
                self.w.ai.script_items.insert(id, it);
                // Список склада сортируется.
                self.w.rebuild_storage(owner);
                Ok(Value::Dword(REF_ITEM | id))
            }
            "GroupIn" => {
                let [g, place] = a else {
                    return Some(Err("Error.Script GroupIn: ровно 2 аргумента".into()));
                };
                Ok(Value::Int(i32::from(
                    self.group_in(g.as_i64() as i32, place),
                )))
            }
            "BuildListOfNewShips" => self.build_new_ships(a),
            "GenerateCodeStringFromBlock" => {
                let path = text(a.first());
                let main = a.get(1).is_some_and(|m| m.as_i64() != 0);
                let tree = if main {
                    &self.w.cfg_main
                } else {
                    &self.w.cfg_lang
                };
                let code = if !tree.is_empty() {
                    tree.block(&path).map(crate::cfgtree::CfgTree::code)
                } else if main {
                    None
                } else {
                    block_code(&self.w.ai.texts, &path)
                };
                match &code {
                    None => self.log(format!(
                        "Warning.Script SF_GenerateCodeStringFromBlock - cant find block {path}"
                    )),
                    Some(c) if c.is_empty() => self.log(format!(
                        "Warning.Script SF_GenerateCodeStringFromBlock - no code at {path}"
                    )),
                    _ => {}
                }
                Ok(Value::Str(code.unwrap_or_default()))
            }
            "ChangeGlobalRelationsPlanets" => {
                let [r, area, mode, x, owners] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 5 аргументов")));
                };
                self.global_relations(r, area, mode, x, None, owners);
                Ok(Value::Empty)
            }
            "ChangeGlobalRelationsShips" => {
                let [r, area, mode, x, kinds, owners] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 6 аргументов")));
                };
                self.global_relations(r, area, mode, x, Some(kinds), owners);
                Ok(Value::Empty)
            }
            "ShipHealthFactor" => self.health_factor(a),
            _ => return None,
        })
    }

    /// Вид объекта по ссылке.
    fn object_type(&self, v: Option<&Value>) -> i32 {
        let Some(Value::Dword(x)) = v else {
            return 0;
        };
        let id = x & !REF_MASK;
        if id == 0 {
            return 0;
        }
        match x & REF_MASK {
            REF_STAR => 1,
            REF_HOLE => 2,
            REF_PLANET => 3,
            REF_SHIP if self.w.ships.get(&id).is_some_and(Ship::is_station) => 4,
            REF_SHIP => 5,
            REF_ITEM => 6,
            REF_MISSILE => 7,
            REF_ASTEROID => 8,
            _ => 0,
        }
    }

    /// Партия хранит только явные замены. Исходный вид запоминает клиент
    /// при первом наложении на конкретную форму.
    fn interface_field(&mut self, name: &str, a: &[Value]) -> Res {
        let [form, path, rest @ ..] = a else {
            return Err(few(name));
        };
        let (form, path) = (text(Some(form)), text(Some(path)));
        let size = name == "InterfaceSize";
        if size && rest.len() < 2 {
            return Err(few(name));
        }
        let missing = if size {
            Value::Empty
        } else {
            Value::Str(String::new())
        };
        let Some(tree) = crate::uiform::FormTree::build(&self.w.cfg_main, &self.w.cfg_lang, &form)
        else {
            return Err(format!("Error.Script {name}: ML not found {form}"));
        };
        let Some(i) = tree.find(&path.replace('.', ":")) else {
            self.log(format!("{name}: Object not found {form}.{path}"));
            return Ok(missing);
        };
        let kind = tree.nodes[i].kind.as_str();
        if size {
            let value = [rest[0].as_i64() as i32, rest[1].as_i64() as i32];
            self.w.ui_for_all(|u| &mut u.size, &form, &path);
            let personal = self
                .w
                .ui_owner
                .map(|p| &mut self.w.ai.player_ui.entry(p).or_default().size);
            crate::uiform::interface(
                &mut self.w.ai.interface_size,
                personal,
                form,
                path,
                Some((value != [0, 0]).then_some(value)),
                true,
            );
            return Ok(Value::Empty);
        }
        if !rest.is_empty() {
            if name == "InterfaceText" {
                self.w.ui_for_all(|u| &mut u.text, &form, &path);
            } else {
                self.w.ui_for_all(|u| &mut u.image, &form, &path);
            }
        }
        let list = if name == "InterfaceText" {
            if kind != "Label" {
                return Err(format!(
                    "Error.Script {name}: Object is not a label {form}.{path}"
                ));
            }
            &mut self.w.ai.interface_text
        } else {
            if !rest.is_empty()
                && !matches!(
                    kind,
                    "Image"
                        | "SimpleImage"
                        | "TransImage"
                        | "AlphaImage"
                        | "AImage"
                        | "GI"
                        | "InfiniteImage"
                )
            {
                return Err(format!(
                    "Error.Script {name}: Object is not an image {form}.{path}"
                ));
            }
            &mut self.w.ai.interface_image
        };
        let personal = self.w.ui_owner.map(|p| {
            let ui = self.w.ai.player_ui.entry(p).or_default();
            if name == "InterfaceText" {
                &mut ui.text
            } else {
                &mut ui.image
            }
        });
        let write = rest.first().map(|v| {
            let value = text(Some(v));
            (!value.is_empty()).then_some(value)
        });
        let old =
            crate::uiform::interface(list, personal, form, path, write, false).unwrap_or_default();
        Ok(Value::Str(old))
    }

    fn hull_damage(&mut self, a: &[Value]) -> Res {
        let [v, c, ..] = a else {
            return Err(few("HullDamageSuspectibility"));
        };
        // API: энергия, осколки, ракеты. В бою два последних класса наоборот.
        let class = match c.as_i64() {
            0 => 0,
            1 => 2,
            2 => 1,
            _ => return Ok(Value::Int(0)),
        };
        let h = if let Some(id) = Self::obj(v, REF_SHIP) {
            self.w.ships.get(&id).and_then(|s| {
                s.gear
                    .equipment
                    .iter()
                    .find(|h| h.kind == crate::speed::HULL)
            })
        } else {
            let id = self.item_ref(Some(v));
            id.and_then(|id| self.item_mut(id))
                .filter(|h| h.kind == crate::speed::HULL)
                .map(|h| &*h)
        }
        .cloned();
        let Some(h) = h else {
            return Ok(Value::Int(0));
        };
        let k = crate::ai::power::hull_susceptibility(self.w, &h, class);
        Ok(Value::Int(crate::speed::round_even(k * 100.) as i32))
    }

    fn switch_mirror(&mut self, a: &[Value]) -> Res {
        let [ship, x, ..] = a else {
            return Err(few("SwitchToMirrorImage"));
        };
        let id = Self::obj(ship, REF_SHIP).or_else(|| {
            (ship.as_i64() == 0)
                .then(|| script_player(self.w))
                .flatten()
        });
        let Some(s) = id.and_then(|id| self.w.ships.get_mut(&id)) else {
            return Ok(Value::Empty);
        };
        if s.look.script_chameleon
            && let Value::Str(key) = x
        {
            s.graph = key.clone();
            return Ok(Value::Empty);
        }
        let Some(h) = s
            .gear
            .equipment
            .iter_mut()
            .find(|h| h.kind == crate::speed::HULL && h.hull_kind == 9)
        else {
            return Err("Error.Script SwitchToMirrorImage: Not a special hull".into());
        };
        let n = x.as_i64();
        let module = usize::try_from(n)
            .ok()
            .and_then(|i| self.w.rules.shop.modules.get(i));
        h.special = (n >= 0).then(|| ModRef {
            index: (n as i32).saturating_add(1),
            hash: module.map_or(0, |m| m.hash),
        });
        if !s.look.script_chameleon && !s.look.chameleon && s.look.label != LABEL_DOMINATOR {
            let id = s.id;
            // KindGraph бывает буквой. Числовое поле шаблона её не сохраняет.
            let graph = module
                .and_then(|m| self.w.module_look_block(m.hash))
                .and_then(|b| b.get("KindGraph"))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("1");
            self.w.ships.get_mut(&id).unwrap().graph = format!("Ship.Akrin.{graph}");
        }
        Ok(Value::Empty)
    }

    /// Предмет по прямой ссылке или записи предмета скрипта (её предмет).
    pub(super) fn item_ref(&self, v: Option<&Value>) -> Option<u32> {
        let id = match v? {
            Value::Dword(x) if x & REF_MASK == REF_SITEM => self.script_item_id(v)?.1,
            v => Self::obj(v, REF_ITEM)?,
        };
        (id != 0).then_some(id)
    }

    /// `ShipSubType(корабль[, v])`.
    fn ship_sub_type(&mut self, a: &[Value]) -> Value {
        let Some(s) = a
            .first()
            .and_then(|v| Self::obj(v, REF_SHIP))
            .and_then(|id| self.w.ships.get_mut(&id))
        else {
            return Value::Int(0);
        };
        let v = a.get(1).map(|v| v.as_i64().clamp(0, 255) as u8);
        if s.is_station() || s.look.label == LABEL_TRANCLUCATOR {
            return Value::Int(0);
        }
        let old = match s.look.label {
            0 => {
                let d = s.look.dominator.get_or_insert((0, 0));
                let old = d.0;
                if let Some(v) = v {
                    d.0 = v;
                }
                old
            }
            // У рейнджера игрока своя метка, карьера общая.
            LABEL_RANGER | 255 => {
                let old = s.ai.preference;
                if let Some(v) = v {
                    s.ai.preference = v;
                }
                old
            }
            // У пиратов вид клана хранится отдельно от подвида транспорта и военного.
            LABEL_PIRATE => {
                let old = s.look.pirate_kind;
                if let Some(v) = v {
                    s.look.pirate_kind = v;
                }
                old
            }
            LABEL_TRANSPORT | LABEL_MILITARY => {
                let old = s.ai.sub_kind;
                if let Some(v) = v {
                    s.ai.sub_kind = v;
                }
                old
            }
            _ => 0,
        };
        Value::Int(i32::from(old))
    }

    /// `HullSeries(x[, v])`: корабль — его надетый корпус; предмет или запись — корпус. Нет серии — −1.
    fn hull_series(&mut self, a: &[Value]) -> Value {
        let v = a.get(1).map(Value::as_i64);
        let crc = v
            .and_then(|n| usize::try_from(n).ok())
            .and_then(|n| self.w.rules.shop.hull_series.get(n))
            .map_or(0, |h| h.crc);
        let hull = match a.first() {
            Some(x) if Self::obj(x, REF_SHIP).is_some() => {
                let sid = Self::obj(x, REF_SHIP).unwrap_or(0);
                self.w.ships.get_mut(&sid).and_then(|s| {
                    s.gear
                        .equipment
                        .iter_mut()
                        .find(|i| i.kind == crate::speed::HULL)
                })
            }
            x => {
                let id = self.item_ref(x);
                id.and_then(|id| self.item_mut(id))
                    .filter(|i| i.kind == crate::speed::HULL)
            }
        };
        let Some(h) = hull else {
            return Value::Int(0);
        };
        let old = h.series.map_or(-1, |s| s.0);
        if let Some(n) = v {
            h.series = (n >= 0).then_some((n as i32, crc));
        }
        Value::Int(old)
    }

    /// `InterfaceState(форма, путь[, v])`: запись списка переопределений партии.
    fn interface_state(&mut self, a: &[Value]) -> Res {
        let [form, path, rest @ ..] = a else {
            return Err(few("InterfaceState"));
        };
        let key = (text(Some(form)), text(Some(path)));
        if !rest.is_empty() {
            self.w.ui_for_all(|u| &mut u.state, &key.0, &key.1);
        }
        let personal = self
            .w
            .ui_owner
            .map(|p| &mut self.w.ai.player_ui.entry(p).or_default().state);
        let write = rest
            .first()
            .map(|v| v.as_i64() as i32)
            .map(|v| (v >= 0).then_some(v));
        let old = crate::uiform::interface(
            &mut self.w.ai.interface_state,
            personal,
            key.0,
            key.1,
            write,
            false,
        )
        .unwrap_or(-1);
        Ok(Value::Int(old))
    }

    /// `CanSellItem(предмет[, v])`: флаг записи предмета скрипта; записи нет — 1.
    fn can_sell(&mut self, a: &[Value]) -> Value {
        let at = match a.first() {
            Some(Value::Dword(x)) if x & REF_MASK == REF_SITEM => {
                let k = (x & !REF_MASK) as usize;
                self.w
                    .ai
                    .scripts
                    .scripts
                    .get(self.script)
                    .filter(|r| k < r.items.len())
                    .map(|_| (self.script, k))
            }
            Some(v) => Self::obj(v, REF_ITEM).filter(|&id| id != 0).and_then(|id| {
                self.w
                    .ai
                    .scripts
                    .scripts
                    .iter()
                    .enumerate()
                    .find_map(|(s, r)| r.items.iter().position(|i| i.id == id).map(|k| (s, k)))
            }),
            None => None,
        };
        let Some((s, k)) = at else {
            return Value::Int(1);
        };
        let rec = &mut self.w.ai.scripts.scripts[s].items[k];
        let old = rec.sellable;
        if let Some(v) = a.get(1) {
            rec.sellable = v.as_i64() != 0;
        }
        Value::Int(i32::from(old))
    }

    /// `ItemExtraSpecials…ByType(предмет, модуль[, n])`: пары «модуль, число» любого предмета, кроме товара.
    /// Модуля нет (номер −1 — итог поиска мода, которого нет в партии) — исключение только у `Add`; `Delete` — ничего,
    /// `Count` — 0.
    fn extra_specials(&mut self, name: &str, a: &[Value]) -> Res {
        let count = name == "ItemExtraSpecialsCountByType";
        let [item, m, rest @ ..] = a else {
            return Err(few(name));
        };
        let m = m.as_i64();
        let hash = usize::try_from(m)
            .ok()
            .and_then(|i| self.w.rules.shop.modules.get(i))
            .map(|t| t.hash);
        let it = Self::obj(item, REF_ITEM)
            .filter(|&id| id != 0)
            .and_then(|id| self.item_mut(id))
            // У артефактов тоже есть запись снаряжения и список extra.
            // ShuDomiks снимает модули инфестации и с них при выбросе.
            .filter(|i| i.kind > 7);
        let Some(it) = it else {
            return if count {
                Ok(Value::Int(0))
            } else {
                Err(format!("Error.Script {name}: не снаряжение"))
            };
        };
        let Some(hash) = hash else {
            return match name {
                "ItemExtraSpecialsAddByType" => {
                    Err(format!("Error.Script SF_{name} invalid bonus"))
                }
                _ if count => Ok(Value::Int(0)),
                _ => Ok(Value::Empty),
            };
        };
        let index = m as i32 + 1;
        let at = it.extra.iter().position(|(r, _)| r.index == index);
        if count {
            return Ok(Value::Int(at.map_or(0, |i| it.extra[i].1)));
        }
        let add = name == "ItemExtraSpecialsAddByType";
        let n = rest.first().map_or(1, |v| v.as_i64() as i32);
        match at {
            Some(i) => {
                let old = it.extra[i].1;
                let new = if add {
                    old.checked_add(n)
                } else {
                    old.checked_sub(n)
                };
                let Some(new) = new else {
                    return Err(format!(
                        "Error.Script {name}: переполнение количества модулей"
                    ));
                };
                if new <= 0 {
                    it.extra.remove(i);
                } else {
                    it.extra[i].1 = new;
                }
            }
            None if add && (n > 0 || !it.extra.is_empty()) => {
                it.extra.push((ModRef { index, hash }, n));
            }
            None => {}
        }
        Ok(Value::Empty)
    }

    fn storage_owner_item(&self, r: Rec) -> (ShipId, u32) {
        match r {
            Rec::Item(i) => {
                let row = &self.w.stored_items[i];
                (row.ship, row.item.id)
            }
            Rec::Goods(i) => {
                let row = &self.w.storage[i];
                (row.ship, row.id)
            }
        }
    }

    pub(super) fn find_storage_ref(&mut self, id: u32) -> Option<i32> {
        if id == 0 {
            return None;
        }
        if let Some(pos) = self
            .storage_list()
            .into_iter()
            .position(|r| self.storage_owner_item(r).1 == id)
        {
            return i32::try_from(pos).ok();
        }
        let (owner, _) = self
            .w
            .storage_where(|_| true)
            .into_iter()
            .map(|r| self.storage_owner_item(r))
            .find(|&(_, item)| item == id)?;
        let key = (self.script, owner, id);
        let gifts = &mut self.w.ai.storage_gifts;
        let pos = gifts.iter().position(|v| *v == key).unwrap_or_else(|| {
            gifts.push(key);
            gifts.len() - 1
        });
        i32::MAX.checked_sub(i32::try_from(pos).ok()?)
    }

    /// Индекс списка относится только к своему складу. Подарок гостя ExpRC
    /// выдаётся по ссылке своего скрипта, пока тот же предмет у того же хозяина.
    fn storage_selection(&self, n: i64) -> Option<Rec> {
        let n = usize::try_from(n).ok()?;
        if let Some(&r) = self.storage_list().get(n) {
            return Some(r);
        }
        let pos = (i32::MAX as usize).checked_sub(n)?;
        let &(script, owner, id) = self.w.ai.storage_gifts.get(pos)?;
        if script != self.script {
            return None;
        }
        self.w
            .storage_where(|ship| ship == owner)
            .into_iter()
            .find(|&r| self.storage_owner_item(r) == (owner, id))
    }

    /// Записи склада игрока скриптов — предметы и товары одним списком; при общем складе
    /// партии — всего склада.
    pub(super) fn storage_list(&self) -> Vec<Rec> {
        script_player(self.w).map_or_else(Vec::new, |me| self.w.storage_all(me))
    }

    /// Номер предмета записи склада; у товара он появляется здесь, а сам товар виден функциям предметов копией записи
    /// ([`Host::item_mut`]).
    pub(super) fn storage_item(&mut self, r: Rec) -> u32 {
        let i = match r {
            Rec::Item(i) => return self.w.stored_items[i].item.id,
            Rec::Goods(i) => i,
        };
        if self.w.storage[i].id == 0 {
            self.w.storage[i].id = self.w.take_item_id();
        }
        let it = self.w.storage[i].item();
        self.w.ai.stored_goods_items.insert(it.id, it);
        self.w.storage[i].id
    }

    /// `GroupIn(группа, место)`: в группе текущего скрипта есть корабли, и все они в месте. У планеты и станции
    /// игрок на мостике проверяется по месту, где он вошёл в режим, но «найденным» не считается: группа из него одного
    /// — 0.
    fn group_in(&self, g: i32, place: &Value) -> bool {
        let Some(rec) = self.w.ai.scripts.scripts.get(self.script) else {
            return false;
        };
        let ships: Vec<&Ship> = rec
            .ships
            .iter()
            .filter(|x| x.group == g)
            .filter_map(|x| self.w.ships.get(&x.ship))
            .collect();
        let berth =
            matches!(place, Value::Dword(x) if matches!(x & REF_MASK, REF_PLANET | REF_SHIP));
        ships
            .iter()
            .any(|s| !berth || self.w.bridge_mode(s.id) <= 0)
            && self
                .inside(place)
                .is_some_and(|inside| ships.iter().all(|s| inside(s)))
    }

    /// Условие «корабль в месте» по ссылке: созвездие, звезда, планета, станция (пристыкован к ней), место скрипта; иной
    /// вид и 0 — `None`.
    pub(super) fn inside(&self, place: &Value) -> Option<InPlace<'_>> {
        let Value::Dword(x) = place else {
            return None;
        };
        let id = x & !REF_MASK;
        Some(match x & REF_MASK {
            REF_CON => {
                let c = self.w.ai.constellations.iter().find(|c| c.id == id)?;
                Box::new(move |s| c.stars.contains(&s.star))
            }
            REF_STAR => Box::new(move |s| s.star == id),
            REF_PLANET => Box::new(move |s| s.planet == Some(id)),
            REF_SHIP => Box::new(move |s| s.docked == Some(id)),
            // «Корабль в точке».
            REF_PLACE => {
                let (w, script) = (&*self.w, self.script);
                Box::new(move |s| w.ship_in_place(script, id as usize, s))
            }
            _ => return None,
        })
    }

    /// `BuildListOfNewShips(массив, от id[, виды[, владельцы[, скриптовые[, фракции[, типы]]]]])`. Гостей партии в
    /// списке нет: моды отсеивают в нём `Player()`, а остальных снаряжают как NPC ([`World::party_guest`]).
    fn build_new_ships(&mut self, a: &[Value]) -> Res {
        let [arr, from, rest @ ..] = a else {
            return Err(few("BuildListOfNewShips"));
        };
        if !matches!(arr, Value::Empty | Value::Array(_)) {
            return Err("Error.Script BuildListOfNewShips - not array".into());
        }
        let from = from.as_i64();
        let kinds = match rest.first().map_or(0, |v| v.as_i64() as u32) {
            0 => !(1 << 5),
            m => m,
        };
        let scripted = rest.get(2).is_some_and(|v| v.as_i64() != 0);
        let factions = rest.get(3).map(|v| text(Some(v)));
        let types = rest
            .get(4)
            .map(|v| text(Some(v)))
            .filter(|_| factions.is_some());
        let in_list = |list: &Option<String>, own: &str| match list {
            None => true,
            Some(l) if l.is_empty() => own.is_empty(),
            Some(l) => l.split(',').any(|x| x == own),
        };
        let script_ships: BTreeSet<ShipId> = self
            .w
            .ai
            .scripts
            .scripts
            .iter()
            .flat_map(|r| r.ships.iter().map(|x| x.ship))
            .chain(self.w.ai.script_ships.iter().map(|x| x.ship))
            .collect();
        let ok = |s: &Ship| {
            i64::from(s.id) >= from
                && kinds & (1 << ship_kind(s)) != 0
                && self.w.party_guest(s.id).is_none()
                && (scripted
                    || (s.ai.script_absolute == 0
                        && (self.w.is_player_ship(s) || !script_ships.contains(&s.id))))
                && in_list(
                    &factions,
                    self.w.script_state_text(s.id).unwrap_or_default(),
                )
                && in_list(&types, &s.ai.type_key)
        };
        // Обход: звёзды по порядку, корабли звезды по её списку; при бите 4 — гарнизоны планет
        // звезды по порядку планет; при бите 5 — дроны в артефактах (у кораблей звезды, в гарнизонах, в космосе звезды,
        // в летящих выброшенных), после звёзд — на складах игроков.
        let w = &*self.w;
        let drone = |item: u32| w.drone_records.get(&item).filter(|d| ok(d)).map(|d| d.id);
        let drones = kinds & (1 << 5) != 0;
        let mut found: Vec<ShipId> = Vec::new();
        // После загрузки в списке своих военных планеты сначала её гарнизон,
        // затем военные из списков всех звёзд.
        let mut flying = std::collections::BTreeMap::<_, Vec<&Ship>>::new();
        if kinds & (1 << 4) != 0 {
            for s in w
                .ships
                .values()
                .filter(|s| ship_kind(s) == 4 && w.planets.contains_key(&s.ai.home))
            {
                flying.entry(s.ai.home).or_default().push(s);
            }
            for group in flying.values_mut() {
                group.sort_by_key(|s| (s.star, s.list_pos, s.id));
            }
        }
        for (&z, star) in &w.stars {
            let mut here: Vec<&Ship> = w.ships.values().filter(|s| s.star == z).collect();
            here.sort_by_key(|s| (s.list_pos, s.id));
            // Без родной планеты у корабля остаётся только место в звезде.
            found.extend(
                here.iter()
                    .filter(|s| (ship_kind(s) != 4 || !w.planets.contains_key(&s.ai.home)) && ok(s))
                    .map(|s| s.id),
            );
            let garrisons: Vec<&Ship> = star
                .planets
                .iter()
                .filter_map(|p| w.garrison.get(p))
                .flatten()
                .collect();
            if kinds & (1 << 4) != 0 {
                for p in &star.planets {
                    let stationed = w.garrison.get(p).into_iter().flatten();
                    let deployed = flying.get(p).into_iter().flatten().copied();
                    found.extend(stationed.chain(deployed).filter(|s| ok(s)).map(|s| s.id));
                }
            }
            if drones {
                for s in here.iter().chain(&garrisons) {
                    found.extend(s.gear.artifacts.iter().filter_map(|i| drone(i.id)));
                }
                found.extend(star.items.iter().filter_map(|i| drone(i.id)));
                found.extend(star.ai.flying.iter().filter_map(|i| drone(i.id)));
            }
        }
        if drones {
            found.extend(w.stored_items.iter().filter_map(|i| drone(i.item.id)));
        }
        let n = found.len() as i32;
        let items: Vec<Var> = if found.is_empty() {
            vec![Var {
                name: String::new(),
                value: Value::Empty,
            }]
        } else {
            found
                .into_iter()
                .map(|id| Var {
                    name: String::new(),
                    value: Value::Int((REF_SHIP | id) as i32),
                })
                .collect()
        };
        self.w.script_out.push((0, Value::array(items)));
        Ok(Value::Int(n))
    }

    /// Звёзды области отношений: объект — созвездие или звезда; число 1…254 — место в списке
    /// созвездий, считая с нуля; 0 и объект другого рода ничего не отбирают — вся галактика.
    pub(super) fn area_stars(&self, area: &Value) -> Vec<StarId> {
        let list = &self.w.ai.constellations;
        let con = match area {
            Value::Dword(v) if v & REF_MASK == REF_STAR => return vec![v & !REF_MASK],
            Value::Dword(v) if v & REF_MASK == REF_CON => {
                list.iter().find(|c| c.id == v & !REF_MASK)
            }
            v => match v.as_i64() {
                n @ 1..=254 => list.get(n as usize),
                _ => return self.w.stars.keys().copied().collect(),
            },
        };
        con.map_or_else(Vec::new, |c| c.stars.clone())
    }

    /// `ChangeGlobalRelationsPlanets` / `…Ships`; `kinds` — маска
    /// видов кораблей (нет — планеты).
    fn global_relations(
        &mut self,
        r: &Value,
        area: &Value,
        mode: &Value,
        x: &Value,
        kinds: Option<&Value>,
        owners: &Value,
    ) {
        let Some(r) = Self::obj(r, REF_SHIP).filter(|id| self.w.ai.ranger_ids.contains(id)) else {
            return;
        };
        let Some(ri) = self.w.ai.ranger_ids.iter().position(|id| *id == r) else {
            return;
        };
        // Режим вне 0…3 — как 0.
        let mode = Some(mode.as_i64())
            .filter(|m| (0..=3).contains(m))
            .unwrap_or(0);
        let x = i32::from(x.as_i64() as u8);
        let owners = owners.as_i64() as u32;
        // Область: звёзды по порядку; одна планета — только у планет, один корабль — только у кораблей.
        let stars = self.area_stars(area);
        let one_planet = Self::obj(area, REF_PLANET).filter(|_| kinds.is_none());
        let one_ship = Self::obj(area, REF_SHIP).filter(|_| kinds.is_some());
        let galaxy = area.as_i64() == 0;
        match kinds {
            None => {
                let planets: Vec<PlanetId> = match one_planet {
                    Some(p) => vec![p],
                    None => stars
                        .iter()
                        .filter_map(|s| self.w.stars.get(s))
                        .flat_map(|s| s.planets.iter().copied())
                        .collect(),
                };
                for p in planets {
                    let owner = self.w.planets.get(&p).map_or(99, |p| p.owner);
                    if !(0..=4).contains(&owner) || owners & (1 << owner) == 0 {
                        continue;
                    }
                    match mode {
                        0 | 1 => {
                            if let Some(rel) = self.w.raw_relation(p, r) {
                                let now = i32::from(*rel);
                                *rel = if mode == 0 { now.min(x) } else { now.max(x) } as u8;
                            }
                        }
                        2 => self.w.player_relation_add(p, r, x),
                        _ => self.w.player_relation_add(p, r, -x),
                    }
                }
                let player = self.w.players.values().any(|p| p.ship == r);
                if player {
                    self.w.ach_hater(r);
                    if galaxy && one_planet.is_none() {
                        let day = self.w.day as i32;
                        self.w.ai.events.push(crate::aidata::GalaxyEvent {
                            kind: "GlobalChangeToPlayerReputation".into(),
                            day,
                            data: vec![mode as i32, x, owners as i32],
                            texts: Vec::new(),
                        });
                    }
                }
            }
            Some(kinds) => {
                let kinds = kinds.as_i64() as u16;
                let mut ships: Vec<ShipId> = Vec::new();
                match one_ship {
                    Some(s) => ships.push(s),
                    None => {
                        for &st in &stars {
                            for s in self.w.ships.values() {
                                // Пропускается только привязанный под управлением скрипта.
                                if s.star == st
                                    && !s.ai.relations.is_empty()
                                    && !self.w.script_led(s)
                                {
                                    ships.push(s.id);
                                }
                            }
                        }
                    }
                }
                for sid in ships {
                    let Some(s) = self.w.ships.get_mut(&sid) else {
                        continue;
                    };
                    // У военных, доминаторов и транклюкаторов своего списка отношений нет: названный прямо не меняется, и
                    // родная планета военного — тоже.
                    if s.ai.relations.is_empty()
                        || !(0..=7).contains(&s.owner)
                        || owners & (1 << s.owner) == 0
                        || relations_ship_kind(s).is_none_or(|kind| kinds & (1 << kind) == 0)
                    {
                        continue;
                    }
                    match mode {
                        0 | 1 => {
                            if let Some(rel) = s.ai.relations.get_mut(ri) {
                                let now = i32::from(*rel);
                                *rel = if mode == 0 { now.min(x) } else { now.max(x) } as u8;
                            }
                        }
                        2 => self.w.bump_relation(sid, r, x),
                        _ => self.w.bump_relation(sid, r, -x),
                    }
                }
            }
        }
    }

    /// `ShipHealthFactor(корабль, n[, сутки])`: итог — сколько суток осталось (до записи), у
    /// просроченной записи меньше 0. Действует только запись с силой ровно 100 (лучевая — больше 0): начинающейся болезни
    /// «нет». Запись по остатку: 0 — начать, больше — сменить срок, меньше — ничего; день начала не пишется.
    fn health_factor(&mut self, a: &[Value]) -> Res {
        let [ship, n, rest @ ..] = a else {
            return Err(few("ShipHealthFactor"));
        };
        let Ok(n @ 0..=24) = usize::try_from(n.as_i64()) else {
            return Ok(Value::Int(0));
        };
        let today = self.w.day as i32;
        let Some(s) = Self::obj(ship, REF_SHIP)
            .filter(|&id| id != 0)
            .and_then(|id| self.w.ships.get_mut(&id))
        else {
            return Ok(Value::Int(health_len(&self.w.rules.balance.medicine, n)));
        };
        s.ai.health.fill();
        if s.gear.health.len() < 24 {
            s.gear.health.resize(24, 0.0);
        }
        let (progress, rec) = if n == 0 {
            let r = &mut s.ai.health.radiation;
            (&mut r.0, &mut r.1)
        } else {
            (&mut s.gear.health[n - 1], &mut s.ai.health.days[n - 1])
        };
        let active = *progress == 100.0 || n == 0 && *progress > 0.0;
        let left = if active { rec[1] - today } else { 0 };
        if let Some(d) = rest.first().map(|v| v.as_i64() as i32) {
            let d = if d == -1 {
                health_len(&self.w.rules.balance.medicine, n)
            } else {
                d
            };
            if d == 0 {
                *progress = 0.0;
                rec[1] = 0;
            } else if d > 0 && left >= 0 {
                if left == 0 {
                    *progress = if n == 0 { 0.5 } else { 100.0 };
                }
                rec[1] = today.saturating_add(d);
            }
        }
        Ok(Value::Int(left))
    }
}
