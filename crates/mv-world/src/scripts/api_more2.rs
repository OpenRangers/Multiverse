use super::{Host, REF_ITEM, REF_PLANET, REF_SHIP, REF_STAR};
use crate::model::*;
use mv_script::Value;

/// Вид ссылки «созвездие».
pub const REF_CON: u32 = 0xA000_0000;

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

/// Фильтры `FindPlanet` → владелец планеты.
const PLANET_FILTERS: [(&str, i32); 8] = [
    ("NotMaloc", 0),
    ("NotPeleng", 1),
    ("NotPeople", 2),
    ("NotFei", 3),
    ("NotGaal", 4),
    ("NotKling", 5),
    ("NotNone", 6),
    ("NotPirateClan", 7),
];

impl Host<'_> {
    /// Функции четвёртой партии; `None` — не отсюда.
    pub(super) fn api_more2(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "FindItemInShip" => self.find_item_in_ship(a),
            "ShipInScript" => self.ship_in_script(a),
            "MakeShipEnterStar" => self.make_ship_enter_star(a),
            "FindPlanet" => self.find_planet(a),
            "StarToCon" => self.star_to_con(a),
            "SectorVisible" => self.sector_visible(a),
            _ => return None,
        })
    }

    /// `FindItemInShip(к, предмет)`: номер в списке предметов корабля (`ShipItems`: корпус первым), иначе в
    /// списке артефактов, иначе −1. Ссылка 0 на корабль — обращение к пустому.
    fn find_item_in_ship(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err(few("FindItemInShip"));
        }
        let s = Self::obj(&a[0], REF_SHIP)
            .and_then(|id| self.w.ships.get(&id))
            .ok_or("FindItemInShip: обращение к пустому")?;
        let Some(it) = Self::obj(&a[1], REF_ITEM) else {
            return Ok(Value::Int(-1));
        };
        let k = super::ship_item_ids(s)
            .iter()
            .position(|&i| i == it)
            .or_else(|| s.gear.artifacts.iter().position(|x| x.id == it));
        Ok(Value::Int(k.map_or(-1, |k| k as i32)))
    }

    /// `ShipInScript(к[, флаг])`: 1, если корабль привязан к любому скрипту или (флага нет или он не 0) у него
    /// абсолютный приказ; иначе 0. Гость партии — как её хозяин ([`World::party_guest`]).
    fn ship_in_script(&mut self, a: &[Value]) -> Res {
        let Some(v) = a.first() else {
            return Err(few("ShipInScript"));
        };
        let Some(sid) = Self::obj(v, REF_SHIP).filter(|id| self.w.ships.contains_key(id)) else {
            return Ok(Value::Int(0));
        };
        let in_group = |id: ShipId| {
            let scripts = &self.w.ai.scripts.scripts;
            scripts.iter().any(|r| r.ships.iter().any(|x| x.ship == id))
        };
        let bound = in_group(sid) || self.w.party_guest(sid).is_some_and(in_group);
        let abs = a.get(1).is_none_or(Value::truthy) && self.w.ships[&sid].ai.script_absolute != 0;
        Ok(Value::Int(i32::from(bound || abs)))
    }

    /// `MakeShipEnterStar(к, звезда, откуда, сутки)`: корабль — в гипер к звезде (в её список, в конец),
    /// приказ «прыжок» к ней абсолютно, состояние приказа — сутки, звезда-источник — `откуда`, курс — оттуда к ней;
    /// планета и стыковка снимаются.
    fn make_ship_enter_star(&mut self, a: &[Value]) -> Res {
        if a.len() < 4 {
            return Err(few("MakeShipEnterStar"));
        }
        let ship = Self::obj(&a[0], REF_SHIP).filter(|id| self.w.ships.contains_key(id));
        let to = Self::obj(&a[1], REF_STAR).filter(|s| self.w.stars.contains_key(s));
        let (Some(sid), Some(to)) = (ship, to) else {
            return Ok(Value::Empty);
        };
        let from = Self::obj(&a[2], REF_STAR).unwrap_or(0);
        // Состояние приказа — младшие 16 бит.
        let days = u32::from(a[3].as_i64() as u16);
        let point = |w: &World, s: StarId| w.stars.get(&s).map(|s| (s.x, s.y));
        let course = (from != to)
            .then(|| point(self.w, from).zip(point(self.w, to)))
            .flatten()
            .map(|(a, b)| crate::missile::bearing(a, b));
        // Точка приказа — вылет, как у любого прыжка, но от звезды «откуда», а не от той, где корабль стоял: в гипере она
        // не нужна, но в сейве есть.
        let seed = self.w.ships[&sid].seed;
        let (x, y) = self.w.departure_from(from, seed, to).unwrap_or_default();
        let pos = self.w.next_list_pos;
        self.w.next_list_pos += 1;
        let s = self.w.ships.get_mut(&sid).expect("проверено");
        s.planet = None;
        s.docked = None;
        s.hyper = true;
        s.star = to;
        s.from_star = from;
        s.list_pos = pos;
        if let Some(h) = course {
            s.angle = h;
        }
        if s.ai.last_planet == 0 {
            s.ai.last_planet = s.ai.home;
        }
        // `звезда` = `откуда` — приказ прежний, меняется только состояние; без скорости — «нет приказа», точка прежняя.
        if from != to {
            let jump = s.speed > 0.0;
            s.order = if jump {
                Order {
                    kind: OrderKind::Jump,
                    obj: to,
                    x,
                    y,
                    ..Order::none()
                }
            } else {
                Order {
                    x: s.order.x,
                    y: s.order.y,
                    ..Order::none()
                }
            };
            s.ai.absolute = jump;
        }
        s.order.state = days;
        Ok(Value::Empty)
    }

    /// `FindPlanet(звезда, фильтры[, от%, до%])`: планеты звезды по порядку без исключённых владельцев; отрезок
    /// `[Round((n − 1) · от), Round((n − 1) · до)]` и в нём тяга ГПСЧ звезды `I[0, ширина]`. Нет годных — 0.
    fn find_planet(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err(few("FindPlanet"));
        }
        let Some(star) = Self::obj(&a[0], REF_STAR).filter(|s| self.w.stars.contains_key(s)) else {
            return Ok(Value::Dword(0));
        };
        let filters = match &a[1] {
            Value::Str(f) => f.clone(),
            _ => String::new(),
        };
        let banned: Vec<i32> = filters
            .split(',')
            .filter_map(|f| PLANET_FILTERS.iter().find(|(n, _)| *n == f.trim()))
            .map(|(_, o)| *o)
            .collect();
        let list: Vec<PlanetId> = self.w.stars[&star]
            .planets
            .iter()
            .copied()
            .filter(|p| {
                self.w
                    .planets
                    .get(p)
                    .is_some_and(|p| !banned.contains(&p.owner))
            })
            .collect();
        if list.is_empty() {
            return Ok(Value::Dword(0));
        }
        let n1 = (list.len() - 1) as f64;
        let lo_p = a.get(2).map_or(0.0, |v| v.as_f64() / 100.0);
        let hi_p = a.get(3).map_or(1.0, |v| v.as_f64() / 100.0);
        let lo = ((n1 * lo_p).round_ties_even() as i64).clamp(0, n1 as i64);
        let hi = ((n1 * hi_p).round_ties_even() as i64).clamp(lo, n1 as i64);
        let st = self.w.stars.get_mut(&star).expect("проверено");
        let mut r = crate::ai::rng::ShipRng(st.rng);
        let k = lo + i64::from(r.int(0, (hi - lo) as i32));
        st.rng = r.0;
        Ok(Value::Dword(REF_PLANET | list[k as usize]))
    }

    /// `StarToCon(звезда)`: ровно 1 аргумент → созвездие звезды.
    fn star_to_con(&mut self, a: &[Value]) -> Res {
        if a.len() != 1 {
            return Err("Error.Script StarToCon: ровно 1 аргумент".into());
        }
        Ok(Value::Dword(
            Self::obj(&a[0], REF_STAR)
                .and_then(|s| self.w.stars.get(&s))
                .map_or(0, |s| REF_CON | s.ai.constellation),
        ))
    }

    /// `SectorVisible(созв[, флаг])`: 1/0 «созвездие видимо»; запись — флаг ≠ 0; итог — прежнее.
    /// Единица для созвездия главной пиратской планеты включает запасные контуры.
    fn sector_visible(&mut self, a: &[Value]) -> Res {
        let Some(v) = a.first() else {
            return Err(few("SectorVisible"));
        };
        let Some(id) = Self::obj(v, REF_CON) else {
            return Ok(Value::Empty);
        };
        // Прежнее значение — на карте игрока скрипта; новое ставится всем.
        let old = self.w.sector_open_for(super::script_player(self.w), id);
        let Some(c) = self.w.ai.constellations.iter_mut().find(|c| c.id == id) else {
            return Ok(Value::Empty);
        };
        if let Some(f) = a.get(1) {
            c.visible = f.truthy();
            self.w.sector_set_all(id);
            if f.as_f64() == 1.0 {
                self.reveal_hidden_contours(id);
            }
        }
        Ok(Value::Int(i32::from(old)))
    }

    fn reveal_hidden_contours(&mut self, id: u32) {
        if !self.w.planets.values().any(|p| {
            p.ai.main_pirate
                && self
                    .w
                    .stars
                    .get(&p.star)
                    .is_some_and(|s| s.ai.constellation == id)
        }) {
            return;
        }
        // В сейве после открытия вторые списки пусты, а первые содержат новый контур. После замены
        // карта и сохранение используют эти первые списки. Повторный вызов уже ничего не меняет.
        let mut changed = 0;
        for c in &mut self.w.ai.constellations {
            let edges = !c.hidden_edges.is_empty();
            let polygons = !c.hidden_polygons.is_empty();
            if edges {
                c.edges = std::mem::take(&mut c.hidden_edges);
            }
            if polygons {
                c.polygons = std::mem::take(&mut c.hidden_polygons);
            }
            changed += usize::from(edges || polygons);
        }
        if changed > 0 {
            self.w.script_log.push(format!(
                "SectorVisible: скрытые контуры включены (созвездие {id}, заменено {changed})"
            ));
        }
    }
}
