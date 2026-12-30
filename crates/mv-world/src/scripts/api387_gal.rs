//! Функции скриптов «галактика»: дыры `HoleCreate`, `HoleMamaCreate`, `HoleGraph`, созвездия и звёзды `ConNear`, `StarAngleBetween`, `StarMapLabel`, справки звезды
//! `StarCustomStarInfosCount`, `StarFindCustomStarInfoByType`, `StarCustomStarInfoData`, корабли
//! `NearestGroup`, `DomikKilledInCurSystem`, планета `PlanetCurInvention`, итоги войны `DeltaWin`.
//!
//! Тяг генераторов нет ни у одной. Дыра кладётся в список так же, как у `HoleCreate2`.

use super::api_more::REF_HOLE;
use super::api_more2::REF_CON;
use super::tutorial::REF_PLACE;
use super::{Host, REF_PLANET, REF_SHIP, REF_STAR, script_player};
use crate::ai::galaxy::HOLE_GRAPH;
use crate::model::*;
use crate::news::si;
use mv_script::Value;

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}")
}

fn empty_ref(name: &str) -> String {
    format!("{name}: обращение к пустому")
}

fn text(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        v => v.as_i64().to_string(),
    }
}

/// Точка на расстоянии `r` под углом `deg` градусов: 0 — вверх, по часовой стрелке.
fn polar(r: f64, deg: i32) -> (f64, f64) {
    let a = f64::from(deg).to_radians();
    (a.sin() * r, -a.cos() * r)
}

/// Угол 0…180° между направлениями из `v` на `a` и на `b`.
fn angle_between(a: (f64, f64), v: (f64, f64), b: (f64, f64)) -> f64 {
    let dir = |p: (f64, f64)| crate::path::dir(v, p);
    let d = (dir(a) - dir(b)).rem_euclid(360.0);
    d.min(360.0 - d)
}

impl Host<'_> {
    /// `None` — вызов не отсюда.
    pub(super) fn api387_gal(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        let min = match name {
            "HoleMamaCreate" | "DomikKilledInCurSystem" => 0,
            "HoleGraph"
            | "PlanetCurInvention"
            | "StarMapLabel"
            | "StarCustomStarInfosCount"
            | "DeltaWin" => 1,
            "HoleCreate" | "ConNear" | "StarFindCustomStarInfoByType" => 2,
            "NearestGroup" | "StarCustomStarInfoData" => 3,
            "StarAngleBetween" => 5,
            _ => return None,
        };
        let exact = matches!(name, "HoleCreate" | "StarAngleBetween");
        if a.len() < min || (exact && a.len() != min) {
            return Some(Err(few(name)));
        }
        Some(match name {
            "HoleCreate" => self.hole_create(a),
            "HoleMamaCreate" => self.hole_mama_create(),
            "HoleGraph" => Ok(self.hole_graph(a)),
            "ConNear" => self.con_near(a),
            "NearestGroup" => self.nearest_group(a),
            "StarAngleBetween" => self.star_angle_between(a),
            "DeltaWin" => self.delta_win(a),
            "DomikKilledInCurSystem" => {
                let sid = match a.first() {
                    Some(v) => Self::obj(v, REF_SHIP),
                    None => script_player(self.w),
                };
                sid.and_then(|id| self.w.ships.get(&id))
                    .map(|s| Value::Int(s.ai.system_wins[0].into()))
                    .ok_or_else(|| empty_ref(name))
            }
            "PlanetCurInvention" => self.planet_cur_invention(a),
            "StarMapLabel" => self.star_ai(name, &a[0]).map(|s| {
                let old = s.map_label.clone();
                if let Some(v) = a.get(1) {
                    s.map_label = text(v);
                }
                Value::Str(old)
            }),
            "StarCustomStarInfosCount" => self
                .star_ai(name, &a[0])
                .map(|s| Value::Int(s.custom_infos.len() as i32)),
            "StarFindCustomStarInfoByType" => self.star_ai(name, &a[0]).map(|s| {
                let key = text(&a[1]);
                let at = s.custom_infos.iter().position(|i| i.key == key);
                Value::Int(at.map_or(-1, |i| i as i32))
            }),
            _ => self.star_info_data(a),
        })
    }

    fn star_ai(&mut self, name: &str, v: &Value) -> Result<&mut crate::aidata::AiStar, String> {
        Self::obj(v, REF_STAR)
            .and_then(|id| self.w.stars.get_mut(&id))
            .map(|s| &mut s.ai)
            .ok_or_else(|| empty_ref(name))
    }

    /// `StarCustomStarInfoData(звезда, номер, поле[, новое])`.
    fn star_info_data(&mut self, a: &[Value]) -> Res {
        const NAME: &str = "StarCustomStarInfoData";
        let s = self.star_ai(NAME, &a[0])?;
        let Some(i) = usize::try_from(a[1].as_i64())
            .ok()
            .and_then(|i| s.custom_infos.get_mut(i))
        else {
            return Ok(Value::Str(String::new()));
        };
        let new = a.get(3);
        let field = match text(&a[2]).as_str() {
            "Name" => &mut i.name,
            "Icon" => &mut i.icon,
            "Info" => &mut i.text,
            "Dist" => {
                let old = i.place;
                if let Some(v) = new {
                    i.place = v.as_i64() as i32;
                }
                return Ok(Value::Int(old));
            }
            _ => return Err(format!("Error.Script {NAME} 2")),
        };
        let old = field.clone();
        if let Some(v) = new {
            *field = text(v);
        }
        Ok(Value::Str(old))
    }

    /// Следующий номер дыры; счётчик сдвигается сразу, даже если дыру потом бросают.
    fn take_hole_id(&mut self) -> u32 {
        self.w.take_hole_id()
    }

    fn put_hole(
        &mut self,
        id: u32,
        kind: i32,
        (star1, p1): (StarId, (f64, f64)),
        (star2, p2): (StarId, (f64, f64)),
    ) {
        let day = self.w.day as i32;
        self.w.holes.insert(
            id,
            Hole {
                id,
                star1,
                x1: p1.0,
                y1: p1.1,
                star2,
                x2: p2.0,
                y2: p2.1,
                day,
                kind,
                graph: HOLE_GRAPH.to_string(),
                map: String::new(),
            },
        );
    }

    /// `HoleCreate(место1, место2)`: дыра вида 1 между местами скрипта; концы — на окружности радиуса места под
    /// разовым углом `Si[0, 359](номер дыры · зерно звезды)`.
    fn hole_create(&mut self, a: &[Value]) -> Res {
        let id = self.take_hole_id();
        let mut ends = Vec::with_capacity(2);
        for (n, v) in a.iter().enumerate() {
            let place = Self::obj(v, REF_PLACE).map(|i| i as usize).and_then(|i| {
                let def = self.w.place_def(self.script, i)?;
                matches!(def.kind, 0 | 1 | 3 | 5 | 6)
                    .then(|| self.place_pos(i))
                    .flatten()
                    .map(|p| (p, def.radius))
            });
            let Some(((star, x, y), r)) = place else {
                return Err(format!("Error.Script HoleCreate place {}", n + 1));
            };
            let seed = self.w.stars.get(&star).map_or(0, |s| s.seed);
            let z = (id as i32).wrapping_mul(seed) as u32;
            let d = polar(f64::from(r), si(0, 359, z));
            ends.push((star, (x + d.0, y + d.1)));
        }
        self.put_hole(id, 1, ends[0], ends[1]);
        self.w.hole_made(id);
        self.log(format!("HoleCreate({}, {}) → {id}", ends[0].0, ends[1].0));
        Ok(Value::Empty)
    }

    /// `HoleMamaCreate()`: дыра вида 2 у Блазера и в ближайшей к нему звезде.
    fn hole_mama_create(&mut self) -> Res {
        const NAME: &str = "HoleMamaCreate";
        let w = &*self.w;
        let boss = (w.ships.get(&w.ai.bosses[0])).ok_or_else(|| empty_ref(NAME))?;
        let me = script_player(w)
            .and_then(|id| w.ships.get(&id))
            .ok_or_else(|| empty_ref(NAME))?;
        let star = w.stars.get(&boss.star).ok_or_else(|| empty_ref(NAME))?;
        let (dx, dy) = (boss.x - me.x, boss.y - me.y);
        let len = dx.hypot(dy);
        let d = if len > 0.0 {
            (dx / len, dy / len)
        } else {
            (0.0, 0.0)
        };
        let at = |v: (f64, f64)| (boss.x + 200.0 * v.0, boss.y + 200.0 * v.1);
        let close = |p: (f64, f64)| p.0.hypot(p.1) < star.safe_radius;
        let mut p1 = at(d);
        if close(p1) {
            p1 = at((-d.1, d.0));
            if close(p1) {
                p1 = at((d.1, -d.0));
            }
        }
        // Ближайшая звезда с квадратом расстояния > 5; при равенстве — первая по списку.
        let mut second: Option<(StarId, f64)> = None;
        for s in w.stars.values() {
            let q = (s.x - star.x).powi(2) + (s.y - star.y).powi(2);
            if q > 5.0 && second.is_none_or(|b| q < b.1) {
                second = Some((s.id, q));
            }
        }
        let (second, _) = second.ok_or_else(|| empty_ref(NAME))?;
        let (first, g) = (star.id, w.ai.rng);
        let events = &w.rules.balance.script_events;
        let r = si(events.hole_min, events.hole_max, g);
        let p2 = polar(f64::from(r), si(0, 359, g));
        let id = self.take_hole_id();
        self.put_hole(id, 2, (first, p1), (second, p2));
        self.log(format!("HoleMamaCreate({first}, {second}) → {id}"));
        Ok(Value::Empty)
    }

    /// `HoleGraph(дыра [, имя])`: дыра 0 — пустая строка; итог — прежнее имя.
    fn hole_graph(&mut self, a: &[Value]) -> Value {
        let hole = Self::obj(&a[0], REF_HOLE).and_then(|id| self.w.holes.get_mut(&id));
        Value::Str(hole.map_or_else(String::new, |h| {
            let old = h.graph.clone();
            if let Some(v) = a.get(1) {
                h.graph = text(v);
            }
            old
        }))
    }

    /// `ConNear(созвездие, созвездие2 [, …])`: есть ли хоть одно в списке соседей первого.
    fn con_near(&self, a: &[Value]) -> Res {
        let con = |v: &Value| Self::obj(v, REF_CON);
        let first = con(&a[0])
            .and_then(|id| self.w.ai.constellations.iter().find(|c| c.id == id))
            .ok_or_else(|| empty_ref("ConNear"))?;
        let near = a[1..]
            .iter()
            .filter_map(con)
            .any(|id| first.neighbors.contains(&id));
        Ok(Value::Int(near.into()))
    }

    /// `NearestGroup(корабль, группа, группа [, …])`: группа ближайшего корабля текущего скрипта в той же
    /// звезде в обычном космосе; никого — первая названная.
    fn nearest_group(&self, a: &[Value]) -> Res {
        let k = Self::obj(&a[0], REF_SHIP)
            .and_then(|id| self.w.ships.get(&id))
            .ok_or_else(|| empty_ref("NearestGroup"))?;
        let groups: Vec<i64> = a[1..].iter().map(Value::as_i64).collect();
        let mut best: Option<(i32, f64)> = None;
        for r in self.rec().map_or(&[][..], |r| &r.ships[..]) {
            if !groups.contains(&i64::from(r.group)) {
                continue;
            }
            let Some(s) = self.w.ships.get(&r.ship).filter(|s| {
                s.star == k.star && !s.hyper && s.planet.is_none() && s.docked.is_none()
            }) else {
                continue;
            };
            let d = (s.x - k.x).powi(2) + (s.y - k.y).powi(2);
            if best.is_none_or(|b| d < b.1) {
                best = Some((r.group, d));
            }
        }
        Ok(Value::Int(best.map_or(groups[0] as i32, |b| b.0)))
    }

    /// `StarAngleBetween(звезда1, вершина, звезда2, мин, макс)`.
    fn star_angle_between(&self, a: &[Value]) -> Res {
        let at = |v: &Value| {
            Self::obj(v, REF_STAR)
                .and_then(|id| self.w.stars.get(&id))
                .map(|s| (s.x, s.y))
                .ok_or_else(|| empty_ref("StarAngleBetween"))
        };
        let d = angle_between(at(&a[0])?, at(&a[1])?, at(&a[2])?);
        let inside = d >= a[3].as_f64() && d <= a[4].as_f64();
        Ok(Value::Int(inside.into()))
    }

    /// `DeltaWin(сторона [, v])`: 0 коалиция, 1 доминаторы, 2 пираты; в мире — порядок сейва (доминаторы, пираты,
    /// коалиция).
    fn delta_win(&mut self, a: &[Value]) -> Res {
        let i = match a[0].as_i64() as u8 {
            0 => 2,
            1 => 0,
            2 => 1,
            k => return Err(format!("DeltaWin: сторона {k}")),
        };
        let slot = &mut self.w.ai.war[i];
        let old = *slot;
        if let Some(v) = a.get(1) {
            *slot = v.as_i64() as i32;
        }
        Ok(Value::Int(old))
    }

    /// `PlanetCurInvention(планета [, k])`: накопленные очки запись не сбрасывает.
    fn planet_cur_invention(&mut self, a: &[Value]) -> Res {
        const NAME: &str = "PlanetCurInvention";
        let p = Self::obj(&a[0], REF_PLANET)
            .and_then(|id| self.w.planets.get_mut(&id))
            .ok_or_else(|| empty_ref(NAME))?;
        let old = p.econ.invention_current;
        if let Some(v) = a.get(1) {
            // Номера — 0…19; прочее сорвало бы суточный шаг исследований.
            p.econ.invention_current = u8::try_from(v.as_i64())
                .ok()
                .filter(|k| usize::from(*k) < p.econ.inventions.len())
                .ok_or_else(|| format!("{NAME}: изобретение {}", v.as_i64()))?;
        }
        Ok(Value::Int(old.into()))
    }
}
