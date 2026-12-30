use super::tutorial::REF_SITEM;
use super::{Host, REF_ITEM, REF_MASK, REF_PLANET, REF_SHIP, REF_STAR, script_player};
use crate::ai::view::View;
use crate::cfgtree::CfgTree;
use crate::model::*;
use crate::speed::HULL;
use mv_script::{Value, Var};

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

fn clamp_i32(x: i64) -> i32 {
    x.clamp(i32::MIN.into(), i32::MAX.into()) as i32
}

/// Пустой массив-итог: один пустой элемент.
fn empty_array() -> Vec<Var> {
    vec![Var {
        name: String::new(),
        value: Value::Empty,
    }]
}

/// Блок конфига массивом: сначала параметры (строки с именами), затем блоки (массивы с именами,
/// пустой блок — один пустой элемент).
fn block_array(b: &CfgTree) -> Vec<Var> {
    let mut out: Vec<Var> = (b.params())
        .map(|(n, s)| Var {
            name: n.to_string(),
            value: Value::Str(s.to_string()),
        })
        .collect();
    for (n, sub) in b.blocks() {
        let arr = block_array(sub);
        out.push(Var {
            name: n.to_string(),
            value: Value::array(if arr.is_empty() { empty_array() } else { arr }),
        });
    }
    out
}

/// Вызовы с выходным массивом читают и имена, и значения. Пустая
/// ячейка нужна лишь для представления пустого блока, в размер не входит.
pub(super) fn config_array(tree: &CfgTree, path: &str) -> (i32, Value) {
    let items = tree.block(path).map(block_array).unwrap_or_default();
    let n = items.len() as i32;
    (
        n,
        Value::array(if items.is_empty() {
            empty_array()
        } else {
            items
        }),
    )
}

/// `lowercase` / `uppercase(s[, начало[, длина]])`: участок с `начало` (с 0); вне строки или длина < 1 — без
/// изменений.
fn change_case(a: &[Value], upper: bool) -> Value {
    let Some(s) = a.first() else {
        return Value::Empty;
    };
    let chars: Vec<char> = text(Some(s)).chars().collect();
    let from = a.get(1).map_or(0, Value::as_i64);
    let len = a.get(2).map_or(chars.len() as i64, Value::as_i64);
    if from < 0 || from as usize >= chars.len() || len < 1 {
        return Value::Str(chars.into_iter().collect());
    }
    let end = (from + len).min(chars.len() as i64) as usize;
    let out: String = chars
        .iter()
        .enumerate()
        .flat_map(|(i, c)| {
            let inside = (from as usize..end).contains(&i);
            let s: Vec<char> = match (inside, upper) {
                (false, _) => vec![*c],
                (true, true) => c.to_uppercase().collect(),
                (true, false) => c.to_lowercase().collect(),
            };
            s
        })
        .collect();
    Value::Str(out)
}

impl Host<'_> {
    pub(super) fn api2_p3(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "IsPlayer" => {
                let [s] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 1 аргумент")));
                };
                let yes = Self::obj(s, REF_SHIP)
                    .and_then(|id| self.w.ships.get(&id))
                    .is_some_and(|s| s.human || s.player.is_some());
                Ok(Value::Int(i32::from(yes)))
            }
            "ShipInPlanet" => {
                let [s, p] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 2 аргумента")));
                };
                let p = Self::obj(p, REF_PLANET);
                let yes = Self::obj(s, REF_SHIP)
                    .and_then(|id| self.w.ships.get(&id))
                    .is_some_and(|s| p.is_some() && s.planet == p);
                Ok(Value::Int(i32::from(yes)))
            }
            "ShipWeapon" => {
                let [s, n] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 2 аргумента")));
                };
                let n = n.as_i64();
                let id = Self::obj(s, REF_SHIP)
                    .and_then(|id| self.w.ships.get(&id))
                    .and_then(|s| {
                        // В порядке трюма, а не мест.
                        (s.gear.equipment.iter())
                            .filter(|i| i.installed && (50..=68).contains(&i.kind))
                            .nth(usize::try_from(n - 1).ok()?)
                            .map(|i| i.id)
                    });
                Ok(Value::Dword(id.map_or(0, |id| REF_ITEM | id)))
            }
            "Hitpoints" => {
                let [x] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 1 аргумент")));
                };
                let hp = match Self::obj(x, REF_SHIP) {
                    Some(sid) => self.w.ships.get(&sid).and_then(|s| {
                        s.gear
                            .equipment
                            .iter()
                            .find(|i| i.kind == HULL)
                            .map(|h| h.hp)
                    }),
                    None => self
                        .item_of3(Some(x))
                        .and_then(|id| self.item_mut(id))
                        .filter(|i| i.kind == HULL)
                        .map(|h| h.hp),
                };
                Ok(Value::Int(hp.unwrap_or(0)))
            }
            "ShipRankPoints" => {
                let Some(s) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_SHIP))
                    .and_then(|id| self.w.ships.get_mut(&id))
                    .filter(|s| crate::death::ordinary(s) && !s.is_station())
                else {
                    return Some(Err("Error.Script ShipRankPoints".into()));
                };
                let old = s.ai.rank_points;
                if let Some(v) = a.get(1) {
                    s.ai.rank_points = v.as_i64().clamp(0, i64::from(u32::MAX)) as u32;
                }
                Ok(Value::Int(clamp_i32(old.into())))
            }
            "ShipFreeExp" => {
                let Some(s) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_SHIP))
                    .and_then(|id| self.w.ships.get_mut(&id))
                else {
                    return Some(Ok(Value::Empty));
                };
                let old = s.ai.free_exp;
                if let Some(v) = a.get(1) {
                    s.ai.free_exp = v.as_i64();
                }
                Ok(Value::Int(clamp_i32(old)))
            }
            "GiveRewardByNom" => {
                let [s, n] = a else {
                    return Some(Err(few(name)));
                };
                let n = n.as_i64() as u8;
                if n == 255 {
                    return Some(Err("Error RewardNumber=255".into()));
                }
                if let Some(sid) = Self::obj(s, REF_SHIP).filter(|id| self.w.ships.contains_key(id))
                {
                    self.w.add_reward(sid, n);
                    self.w.ach_brezhnev(sid);
                }
                Ok(Value::Empty)
            }
            "GroupSetBad" => {
                let [g, s] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 2 аргумента")));
                };
                let g = g.as_i64() as i32;
                let bad = Self::obj(s, REF_SHIP).unwrap_or(0);
                let ships: Vec<ShipId> = self
                    .w
                    .ai
                    .scripts
                    .scripts
                    .get(self.script)
                    .map(|r| {
                        r.ships
                            .iter()
                            .filter(|x| x.group == g)
                            .map(|x| x.ship)
                            .collect()
                    })
                    .unwrap_or_default();
                for sid in ships {
                    if let Some(s) = self.w.ships.get_mut(&sid) {
                        s.ai.enemy = bad;
                    }
                }
                Ok(Value::Empty)
            }
            "ArrangeItems" => {
                if let Some(sid) = a.first().and_then(|v| Self::obj(v, REF_SHIP)) {
                    self.w.arrange_items(sid);
                }
                Ok(Value::Empty)
            }
            "PlayerPirates" => {
                let me = script_player(self.w);
                // Список игрока: порядок найма, уволенный остаётся, нанятый заново — дважды.
                let list =
                    me.map_or_else(Vec::new, |m| crate::ship_deal::pirate_mate_list(self.w, m));
                Ok(match a.first() {
                    None => Value::Int(list.len() as i32),
                    Some(n) => Value::Dword(
                        usize::try_from(n.as_i64())
                            .ok()
                            .and_then(|n| list.get(n))
                            .map_or(0, |id| REF_SHIP | id),
                    ),
                })
            }
            "PlayerTranclucators" => {
                let me = script_player(self.w);
                // Все дроны игрока в списках звёзд — и на планете, у станции, в гипере; порядок — звёзды, список звезды.
                let mut list: Vec<(StarId, u32, ShipId)> = (self.w.ships.values())
                    .filter(|s| {
                        me.is_some_and(|m| s.ai.drone.as_ref().is_some_and(|d| d.master == m))
                    })
                    .map(|s| (s.star, s.list_pos, s.id))
                    .collect();
                list.sort_unstable();
                let list: Vec<ShipId> = list.into_iter().map(|x| x.2).collect();
                Ok(match a.first() {
                    None => Value::Int(list.len() as i32),
                    Some(n) => match usize::try_from(n.as_i64()).ok().and_then(|n| list.get(n)) {
                        Some(id) => Value::Dword(REF_SHIP | id),
                        None => Value::Int(list.len() as i32),
                    },
                })
            }
            "CustomWeaponTypes" => {
                let types = &self.w.ai.custom_weapons;
                match a {
                    [] => Ok(Value::Int(types.len() as i32)),
                    [index] => Ok(Value::Str(
                        types
                            .get(index.as_i64() as usize)
                            .map(|t| t.name.clone())
                            .unwrap_or_default(),
                    )),
                    _ => Err("Error.Script CustomWeaponTypes".into()),
                }
            }
            "CustomWeaponType" => {
                let id = self.item_of3(a.first());
                Ok(Value::Str(
                    id.and_then(|id| self.item_mut(id))
                        .filter(|i| i.kind == 68)
                        .map(|i| i.name.clone())
                        .unwrap_or_default(),
                ))
            }
            "CreateCustomArt" => {
                let [block, size, price, owner, ..] = a else {
                    return Some(Err(few(name)));
                };
                let id = self.w.take_item_id();
                let block = text(Some(block));
                let it = GearItem {
                    id,
                    kind: self.w.art_kind_of(&block),
                    name: block,
                    size: size.as_i64().clamp(0, i64::from(i32::MAX)) as i32,
                    price: price.as_i64().clamp(0, i64::from(i32::MAX)) as i32,
                    owner: owner.as_i64().clamp(0, 255) as u8,
                    condition: 100.0,
                    ..GearItem::default()
                };
                self.w.ai.script_items.insert(id, it);
                Ok(Value::Dword(REF_ITEM | id))
            }
            "UselessItemText" => {
                let id = self.item_of3(a.first());
                let Some(it) = id
                    .and_then(|id| self.item_mut(id))
                    .filter(|i| i.kind == crate::item_look::USELESS)
                else {
                    return Some(Ok(Value::Str(String::new())));
                };
                let old = it.text.clone();
                if let Some(v) = a.get(1) {
                    it.text = text(Some(v));
                }
                Ok(Value::Str(old))
            }
            "BonusPriority" => {
                let n = a.first().map_or(-1, Value::as_i64);
                match usize::try_from(n)
                    .ok()
                    .and_then(|i| self.w.rules.shop.modules.get(i))
                {
                    Some(m) => Ok(Value::Int(m.priority)),
                    None => Err("Error.Script BonusPriority - number out of range".into()),
                }
            }
            "BlockExist" => {
                let path = text(a.first());
                let tree = match a.get(1).map(|v| text(Some(v))).as_deref() {
                    None | Some("Lang") => Some(&self.w.cfg_lang),
                    Some("Main") => Some(&self.w.cfg_main),
                    Some("Config") => None,
                    Some(other) => {
                        return Some(Err(format!(
                            "Error.Script BlockExist - unknown type {other}"
                        )));
                    }
                };
                // Пустой путь — корень дерева, есть всегда: так моды проверяют и блок через `CT` (`CT` блока — пусто).
                Ok(Value::Int(i32::from(
                    path.is_empty() || tree.is_some_and(|t| t.block(&path).is_some()),
                )))
            }
            "GetMainData" => {
                let path = text(a.first());
                let Some(arr) = a.get(1) else {
                    return Some(Ok(Value::Str(
                        self.w.cfg_main.get(&path).unwrap_or_default().to_string(),
                    )));
                };
                if !matches!(arr, Value::Empty | Value::Array(_)) {
                    return Some(Err(
                        "Error.Script GetMainData - 2nd argument is not an array".into(),
                    ));
                }
                let (n, items) = config_array(&self.w.cfg_main, &path);
                self.w.script_out.push((1, items));
                Ok(Value::Int(n))
            }
            "MessageBox" => {
                let Some(t) = a.first() else {
                    return Some(Err(few(name)));
                };
                let int = |i: usize, d: i32| a.get(i).map_or(d, |v| v.as_i64() as i32);
                self.modal(crate::modal::Ask::Message {
                    text: text(Some(t)),
                    buttons: int(1, 2 | 4) as u32,
                    dx: int(2, 0),
                    dy: int(3, 0),
                })
            }
            "NumberBox" => {
                if a.len() < 4 {
                    return Some(Err(few(name)));
                }
                let int = |i: usize, d: i32| a.get(i).map_or(d, |v| v.as_i64() as i32);
                let (min, max) = (int(2, 0), int(3, 0));
                let variants = match a.get(7) {
                    Some(Value::Array(v)) => {
                        v.items().iter().map(|x| text(Some(&x.value))).collect()
                    }
                    Some(_) => a[7..].iter().map(|x| text(Some(x))).collect(),
                    None => Vec::new(),
                };
                self.modal(crate::modal::Ask::Number {
                    title: text(a.first()),
                    text: text(a.get(1)),
                    min,
                    max,
                    limit: int(4, max),
                    title2: text(a.get(5)),
                    start: int(6, min),
                    variants,
                })
            }
            "TextBox" => {
                if a.is_empty() {
                    return Some(Err(few(name)));
                }
                let int = |i: usize, d: i32| a.get(i).map_or(d, |v| v.as_i64() as i32);
                self.modal(crate::modal::Ask::Text {
                    title: text(a.first()),
                    text: text(a.get(1)),
                    len: int(2, 30),
                    dx: int(3, 0),
                    dy: int(4, 0),
                })
            }
            "StarMapCenterView" => {
                if a.len() < 2 {
                    return Some(Err(few(name)));
                }
                let n = |i: usize| a.get(i).map_or(0, |v| v.as_f64().trunc() as i32);
                self.ui_event(crate::modal::ScriptUi::MapCenter {
                    x: n(0),
                    y: n(1),
                    rings: n(2),
                });
                Ok(Value::Empty)
            }
            "count" => Ok(match a.first() {
                Some(Value::Array(v)) => Value::Int(v.len() as i32),
                Some(Value::Str(s)) => Value::Int(s.chars().count() as i32),
                _ => Value::Empty,
            }),
            "sqrt" => Ok(a
                .first()
                .map_or(Value::Empty, |x| Value::Float(x.as_f64().sqrt()))),
            "sqr" => Ok(match a.first() {
                Some(Value::Int(x)) => Value::Int(x.wrapping_mul(*x)),
                Some(Value::Dword(x)) => Value::Dword(x.wrapping_mul(*x)),
                Some(x @ Value::Float(_)) => Value::Float(x.as_f64() * x.as_f64()),
                _ => Value::Empty,
            }),
            "lowercase" => Ok(change_case(a, false)),
            "uppercase" => Ok(change_case(a, true)),
            "Dist2Star" => {
                let [x, y] = a else {
                    return Some(Err("Error.Script DistStar".into()));
                };
                let pos = |v: &Value| {
                    Self::obj(v, REF_STAR)
                        .and_then(|id| self.w.stars.get(&id))
                        .map(|s| (s.x, s.y))
                };
                Ok(match (pos(x), pos(y)) {
                    (Some(p), Some(q)) => {
                        let (dx, dy) = (p.0 - q.0, p.1 - q.1);
                        Value::Float(dx * dx + dy * dy)
                    }
                    _ => Value::Float(0.0),
                })
            }
            _ => return None,
        })
    }

    /// Предмет по прямой ссылке или записи предмета скрипта (её предмет).
    pub(super) fn item_of3(&self, v: Option<&Value>) -> Option<u32> {
        let id = match v? {
            Value::Dword(x) if x & REF_MASK == REF_SITEM => self.script_item_id(v)?.1,
            v => Self::obj(v, REF_ITEM)?,
        };
        (id != 0).then_some(id)
    }
}

impl World {
    pub(crate) fn arrange_items(&mut self, sid: ShipId) {
        let Some(mut c) = self.ships.get(&sid).cloned() else {
            return;
        };
        crate::ai::buy::arrange(&View::new(self), &mut c);
        let space = View::new(self).in_space(&c) && !c.is_station();
        let over = crate::ai::items::free_space(&c) < 0;
        if over && space && c.ai.no_drop {
            self.script_log.push(format!(
                "Warning! Ship {} is overloaded but cant drop anything with NoDrop flag",
                c.name
            ));
        }
        let shed = if over && space {
            let mut rng = crate::ai::rng::ShipRng(c.ai.rng);
            let o =
                crate::ai::overload::shed_any(&View::new(self), &c, &mut rng, self.ai.next_item_id);
            if let Some(o) = &o {
                o.apply(&mut c);
                c.ai.rng = rng.0;
            }
            o
        } else {
            None
        };
        // События 45 и 44 на каждое действие раскладки.
        let log = std::mem::take(&mut c.ai.wear_log);
        let before = self.ships.insert(sid, c);
        self.refresh(sid);
        if let Some(b) = before {
            self.wear_replay_shed(sid, &b, &log, shed.as_ref());
        }
        if let Some(o) = &shed {
            self.overload_out(sid, o);
        }
        if over && !space {
            self.drone_overload(sid);
        }
        self.fit_gear(sid);
        self.refresh(sid);
    }
}
