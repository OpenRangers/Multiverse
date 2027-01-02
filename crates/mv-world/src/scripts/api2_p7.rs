use super::api_more::REF_HOLE;
use super::{Host, REF_ITEM, REF_MASK, REF_PLANET, REF_SHIP, script_player};
use crate::ai::view::View;

use mv_script::Value;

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

fn idx(v: Option<&Value>) -> Option<usize> {
    v.and_then(|v| usize::try_from(v.as_i64()).ok())
}

fn int(x: u32) -> Value {
    Value::Int(x.min(i32::MAX as u32) as i32)
}

impl Host<'_> {
    pub(super) fn api2_p7(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        let planet = |a: &[Value]| a.first().and_then(|v| Self::obj(v, REF_PLANET));
        Some(match name {
            "PlanetPopulation" => {
                let Some(p) = planet(a).and_then(|id| self.w.planets.get_mut(&id)) else {
                    return Some(Ok(Value::Empty));
                };
                let old = p.econ.population;
                if let Some(v) = a.get(1) {
                    p.econ.population = v.as_i64().clamp(0, i64::from(u32::MAX)) as u32;
                }
                Ok(int(old))
            }
            "PlanetSize" => {
                if let Some(id) = planet(a).filter(|_| a.len() > 1) {
                    self.w.keep_diameter_of(id);
                }
                let Some(p) = planet(a).and_then(|id| self.w.planets.get_mut(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = p.size;
                if let Some(v) = a.get(1) {
                    p.size = v.as_i64() as i32;
                }
                Ok(Value::Int(old))
            }
            "PlanetWarriors" => {
                // Свои военные планеты, включая находящихся в космосе.
                // При построении мира порядок может быть ещё не заполнен.
                let pid = planet(a).unwrap_or(0);
                let n = a.get(1);
                let (count, ship) = if let Some(ids) = self.w.military_order.get(&pid) {
                    // Порядок чистится на следующие сутки. Учтём гибель и смену
                    // родной планеты уже в коде дня, не нарушая порядок остальных.
                    let mut live = ids.iter().copied().filter(|id| {
                        self.w
                            .ships
                            .get(id)
                            .or_else(|| self.w.garrison.values().flatten().find(|s| s.id == *id))
                            .is_some_and(|s| s.ai.home == pid)
                    });
                    if n.is_none() {
                        (live.count(), None)
                    } else {
                        (0, idx(n).and_then(|i| live.nth(i)))
                    }
                } else {
                    let mut g = self
                        .w
                        .garrison
                        .get(&pid)
                        .into_iter()
                        .flatten()
                        .filter(|s| s.ai.home == pid);
                    if n.is_none() {
                        (g.count(), None)
                    } else {
                        (0, idx(n).and_then(|i| g.nth(i)).map(|s| s.id))
                    }
                };
                Ok(if n.is_none() {
                    Value::Int(count as i32)
                } else {
                    Value::Dword(ship.map_or(0, |id| REF_SHIP | id))
                })
            }
            "PlanetItems" => {
                let Some(p) = planet(a).and_then(|id| self.w.planets.get(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                Ok(match a.get(1) {
                    None => Value::Int(p.finds.len() as i32),
                    Some(n) => idx(Some(n))
                        .and_then(|i| p.finds.get(i))
                        .map_or(Value::Dword(0), |f| Value::Dword(REF_ITEM | f.item.id)),
                })
            }
            "GetItemFromPlanet" => {
                let [_, n] = a else {
                    return Some(Err(few(name)));
                };
                let Some(p) = planet(a).and_then(|id| self.w.planets.get_mut(&id)) else {
                    return Some(Ok(Value::Dword(0)));
                };
                let Some(i) = idx(Some(n)).filter(|&i| i < p.finds.len()) else {
                    return Some(Ok(Value::Dword(0)));
                };
                let it = p.finds.remove(i).item;
                let id = it.id;
                self.w.ai.script_items.insert(id, it);
                Ok(Value::Dword(REF_ITEM | id))
            }
            "PlanetTerrainExplored" => {
                let kind = a.get(1).map_or(-1, Value::as_i64);
                if !(0..=2).contains(&kind) {
                    return Some(Err(format!("Error.Script {name} - wrong ttype {kind}")));
                }
                let Some(id) = planet(a).filter(|id| self.w.planets.contains_key(id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = self.w.planets[&id].surface[kind as usize * 2 + 1];
                if let Some(v) = a.get(2) {
                    self.w.set_explored(id, kind as usize, v.as_i64() as i32);
                }
                Ok(Value::Int(old))
            }
            "PlanetGetGraph" => Ok(Value::Str(
                planet(a)
                    .and_then(|id| self.w.planets.get(&id))
                    .map(|p| p.graph.clone())
                    .unwrap_or_default(),
            )),
            "PlanetSetGraph" => {
                let [_, x] = a else {
                    return Some(Err(few(name)));
                };
                let Some(id) = planet(a) else {
                    return Some(Ok(Value::Empty));
                };
                match x {
                    Value::Str(g) => {
                        // Радиус графики — с новой картинки.
                        let radius = (self.w.cfg_main.get(&format!("Data.SE.{g}.Radius")))
                            .and_then(|v| v.trim().parse::<i32>().ok());
                        if let Some(p) = self.w.planets.get_mut(&id) {
                            p.graph = g.clone();
                            if let Some(r) = radius {
                                p.graph_radius = r;
                            }
                            p.ring = 0;
                            p.spin_step = -1;
                        }
                    }
                    v => {
                        // Шаблон номер `v` блока `Data.SE.Planet`; вне таблицы — исключение.
                        let tpl = usize::try_from(v.as_i64()).ok().and_then(|n| {
                            self.w
                                .cfg_main
                                .block("Data.SE.Planet")
                                .and_then(|b| b.blocks().nth(n))
                                .map(|(key, t)| (key.to_string(), t.clone()))
                        });
                        let Some((key, t)) = tpl else {
                            return Some(Err(format!("Error.Script {name}: нет шаблона планеты")));
                        };
                        let num = |k: &str| t.get(k).and_then(|v| v.trim().parse::<i32>().ok());
                        if let Some(p) = self.w.planets.get_mut(&id) {
                            p.graph = format!("Planet.{key}");
                            if let Some(r) = num("Radius") {
                                p.graph_radius = r;
                            }
                            p.ring = num("Ring").unwrap_or(0);
                            p.spin_ms = num("SpeedRotate").unwrap_or(100);
                            p.spin_step = num("StepRotate").unwrap_or(-1);
                        }
                    }
                }
                Ok(Value::Empty)
            }
            "NoShopUpdate" => {
                if let Some(p) = planet(a).and_then(|id| self.w.planets.get_mut(&id)) {
                    let old = p.ai.flags & 3;
                    if let Some(v) = a.get(1) {
                        p.ai.flags = (p.ai.flags & !3) | (v.as_i64() as u8 & 3);
                    }
                    return Some(Ok(Value::Int(i32::from(old))));
                }
                // Станция: байт «режим обновления магазина» флагов станции.
                if let Some(s) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_SHIP))
                    .and_then(|id| self.w.ships.get_mut(&id))
                    .filter(|s| s.is_station())
                {
                    let old = s.ai.shop_mode;
                    if let Some(v) = a.get(1) {
                        s.ai.shop_mode = v.as_i64() as u8 & 3;
                    }
                    return Some(Ok(Value::Int(i32::from(old))));
                }
                Ok(Value::Int(0))
            }
            "GoodsSellPrice" => {
                if a.len() < 2 {
                    return Some(Err("Error.Script GoodsSellPrice".into()));
                }
                let Some(g) = idx(a.get(1)).filter(|&g| g <= 7) else {
                    return Some(Ok(Value::Int(0)));
                };
                let slot = match a[0] {
                    Value::Dword(x) if x & REF_MASK == REF_PLANET => self
                        .w
                        .planets
                        .get_mut(&(x & !REF_MASK))
                        .map(|p| &mut p.econ.market[g]),
                    ref v => Self::obj(v, REF_SHIP)
                        .and_then(|id| self.w.ships.get_mut(&id))
                        .and_then(|s| s.market.as_mut())
                        .map(|m| &mut m[g]),
                };
                let Some(slot) = slot else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = slot.sale;
                if let Some(v) = a.get(2) {
                    slot.sale = v.as_i64().clamp(0, i64::from(i32::MAX)) as i32;
                }
                Ok(Value::Int(old))
            }
            "PlanetNews" => Ok(Value::Int(self.w.ai.news.len() as i32)),
            "PlanetNewsDate" => Ok(idx(a.first())
                .and_then(|i| self.w.ai.news_days.get(i))
                .map_or(Value::Int(0), |&d| int(d))),
            "PlanetNewsType" => Ok(idx(a.first())
                .and_then(|i| self.w.ai.news.get(i))
                .map_or(Value::Int(0), |&k| Value::Int(i32::from(k)))),
            "PlanetNewsText" => {
                let Some(i) = idx(a.first()).filter(|&i| i < self.w.ai.news.len()) else {
                    return Some(Ok(Value::Str(String::new())));
                };
                let texts = &mut self.w.ai.news_texts;
                let old = texts.get(i).cloned().unwrap_or_default();
                if let Some(t) = a.get(1) {
                    if texts.len() <= i {
                        texts.resize(i + 1, String::new());
                    }
                    texts[i] = text(Some(t));
                }
                Ok(Value::Str(old))
            }
            "ItemName" => {
                let it = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_ITEM))
                    .and_then(|id| self.item_for_text(id));
                Ok(Value::Str(
                    it.map(|i| self.w.short_item_name(&i)).unwrap_or_default(),
                ))
            }
            "HullSpecial" => {
                let n = a.get(1).map(Value::as_i64);
                let hash = n
                    .and_then(|n| usize::try_from(n).ok())
                    .and_then(|i| self.w.rules.shop.modules.get(i))
                    .map_or(0, |m| m.hash);
                let Some(h) = a.first().and_then(|v| self.hull_of(v)) else {
                    return Some(Ok(Value::Int(0)));
                };
                Ok(Value::Int(super::script_module(&mut h.special, n, hash)))
            }
            "MissilesToRearm" => {
                // Ссылка на предмет или на запись предмета скрипта; только орудия с видом выстрела «торпеда», «снаряд-ракета»
                // и «ракета»; недостача — со знаком.
                let id = self.item_ref(a.first());
                let shoots = id
                    .and_then(|id| self.item_mut(id).map(|i| (i.kind, i.name.clone())))
                    .is_some_and(|(kind, name)| {
                        let w = &*self.w;
                        if kind == crate::custom_weapons::KIND {
                            w.ai.custom_weapons
                                .iter()
                                .any(|c| c.name == name && c.ammo())
                        } else {
                            w.rules.shop.guns.shot(kind).is_some_and(|s| s.ammo())
                        }
                    });
                let Some(it) = id.filter(|_| shoots).and_then(|id| self.item_mut(id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let Some((cur, cap)) = it.ammo else {
                    return Some(Ok(Value::Int(0)));
                };
                let lack = (i64::from(cap) - i64::from(cur))
                    .clamp(i64::from(i32::MIN), i64::from(i32::MAX))
                    as i32;
                if let Some(n) = a.get(1) {
                    let v = (i64::from(cur) + n.as_i64()).clamp(0, i64::from(cap));
                    it.ammo = Some((v as u32, cap));
                }
                Ok(Value::Int(lack))
            }
            "GetCustomWeaponPrimaryDamageType" => {
                let first = |marks: u32| (0..3).find(|b| marks & (1 << b) != 0).unwrap_or(0);
                let class = match a.first() {
                    Some(Value::Str(s)) => self
                        .w
                        .ai
                        .custom_weapons
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case(s))
                        .map(|c| first(c.flags)),
                    Some(v) => u8::try_from(v.as_i64())
                        .ok()
                        .map(|kind| first(self.w.rules.shop.guns.marks(kind))),
                    None => None,
                };
                Ok(Value::Int(class.unwrap_or(0)))
            }
            "GlobalRelationsShips" => self.global_relations_ships(a),
            "GalaxyHoles" => {
                let holes = &self.w.holes;
                Ok(match a.first() {
                    None => Value::Int(holes.len() as i32),
                    Some(n) => idx(Some(n))
                        .and_then(|i| holes.keys().nth(i))
                        .map_or(Value::Dword(0), |&h| Value::Dword(REF_HOLE | h)),
                })
            }
            "PlayerChameleonCurType" => {
                let Some(s) = script_player(self.w).and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Some(Ok(Value::Int(-1)));
                };
                let old = if s.look.chameleon {
                    i32::from(s.look.chameleon_series)
                } else {
                    -1
                };
                if let Some(v) = a.first().map(Value::as_i64) {
                    // Картинка в космосе — прежняя, пока её не построят заново.
                    s.look.mask_by_script(v >= 0, (v >= 0).then_some(v as u8));
                }
                Ok(Value::Int(old))
            }
            "PlayerChameleonCharges" | "PlayerChameleonDetected" | "PlayerLogicChameleon" => {
                let Some(k) = idx(a.first()).filter(|&k| k < 3) else {
                    return Some(Err(format!(
                        "Error.Script {name} - wrong series {}",
                        text(a.first())
                    )));
                };
                let Some(s) = script_player(self.w).and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                if name != "PlayerChameleonDetected" {
                    let field = if name == "PlayerLogicChameleon" {
                        &mut s.ai.chameleon_logic[k]
                    } else {
                        &mut s.ai.chameleon_charges[k]
                    };
                    let old = *field;
                    if let Some(v) = a.get(1) {
                        *field = if name == "PlayerLogicChameleon" {
                            // Байт.
                            i32::from(v.as_i64() as u8)
                        } else {
                            v.as_i64() as i32
                        };
                    }
                    Ok(Value::Int(old))
                } else {
                    let old = s.ai.chameleon_revealed[k];
                    if let Some(v) = a.get(1) {
                        s.ai.chameleon_revealed[k] = v.as_i64() != 0;
                    }
                    Ok(Value::Int(i32::from(old)))
                }
            }
            "ImportedFunction" => {
                let [lib, f] = a else {
                    return Some(Err(few(name)));
                };
                super::libraries::import(&self.w.cfg_main, &text(Some(lib)), &text(Some(f)))
            }
            "GalaxyPtr" => match a.first() {
                None => Ok(Value::Dword(0)),
                Some(Value::Str(s)) if s == "StarCnt" => Ok(Value::Dword(0)),
                Some(v) => Err(format!(
                    "Error.Script GalaxyPtr, unknown value {}",
                    text(Some(v))
                )),
            },
            "OpenCustomForm" => self.ui_ask(name, a),
            _ => return None,
        })
    }

    fn global_relations_ships(&mut self, a: &[Value]) -> Res {
        let [r, area, kinds, owners] = a else {
            return Err("Error.Script GlobalRelationsShips: ровно 4 аргумента".into());
        };
        let Some(r) = Self::obj(r, REF_SHIP).and_then(|id| self.w.ships.get(&id)) else {
            return Ok(Value::Empty);
        };
        let v = View::new(self.w);
        if let Some(o) = Self::obj(area, REF_SHIP).and_then(|id| self.w.ships.get(&id)) {
            return Ok(Value::Int(crate::ai::relation::relation(&v, o, r)));
        }
        let stars = self.area_stars(area);
        let (kinds, owners) = (kinds.as_i64() as u32, owners.as_i64() as u32);
        let mut sum = 0i64;
        let mut n = 0i64;
        for s in self.w.ships.values() {
            if s.id == r.id || !stars.contains(&s.star) || !(0..32).contains(&s.owner) {
                continue;
            }
            let kind = super::api2_p2::relations_ship_kind(s).filter(|k| !matches!(k, 1 | 6 | 7));
            if owners & (1 << s.owner) == 0 || kind.is_none_or(|k| kinds & (1 << k) == 0) {
                continue;
            }
            sum += i64::from(crate::ai::relation::relation(&v, s, r));
            n += 1;
        }
        Ok(Value::Int(if n == 0 { 50 } else { (sum / n) as i32 }))
    }
}
