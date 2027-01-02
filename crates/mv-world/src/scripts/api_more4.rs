use super::api_more::REF_HOLE;
use super::api_more2::REF_CON;
use super::{Host, REF_ITEM, REF_PLANET, REF_SHIP, REF_STAR, script_player};
use crate::ai::rng::ShipRng;
use crate::ai::view::{OWNER_PIRATES, View};
use crate::birth::{Birth, CLAN_WARRIOR};
use crate::econ::{OWNER_EMPTY, rd};
use crate::model::*;
use crate::speed::{ENGINE, HULL, TANK};
use mv_script::Value;

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

fn empty_ref(name: &str) -> String {
    format!("{name}: обращение к пустому")
}

fn exactly(name: &str, n: usize) -> String {
    format!("Error.Script {name}: ровно {n} аргумент(а)")
}

/// Развитость планеты: `Σ уровней 20 изобретений + 2·Σ первых 8 + 8·[7] + 4·[0] + 2·[5]`.
pub(crate) fn advancement(p: &Planet) -> i32 {
    let inv = &p.econ.inventions;
    let all: i32 = inv.iter().map(|x| i32::from(*x)).sum();
    let first: i32 = inv[..8].iter().map(|x| i32::from(*x)).sum();
    all + 2 * first + 8 * i32::from(inv[7]) + 4 * i32::from(inv[0]) + 2 * i32::from(inv[5])
}

impl Host<'_> {
    pub(super) fn api_more4(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "BuyPirate" | "BuyWarrior" | "BuyBigWarrior" | "BuyTransport" => self.buy_ship(name, a),
            "FindPlanetByAdvancement" => Ok(self.planet_by_advancement(a)),
            "HoleCreate2" => self.hole_create2(a),
            "GalaxyRangers" => {
                let list = &self.w.ai.ranger_ids;
                Ok(match a.first() {
                    None => Value::Int(list.len() as i32),
                    Some(i) => usize::try_from(i.as_i64())
                        .ok()
                        .and_then(|i| list.get(i))
                        .map_or(Value::Dword(0), |id| Value::Dword(REF_SHIP | id)),
                })
            }
            "GalaxyDiffLevels" => {
                let d = &self.w.ai.difficulty;
                Ok(Value::Int(match a.first() {
                    Some(i) => usize::try_from(i.as_i64())
                        .ok()
                        .and_then(|i| d.get(i))
                        .map_or(0, |x| (i32::from(*x) + 1) * 50),
                    None => {
                        let sum: i32 = d.iter().map(|x| (i32::from(*x) + 1) * 50).sum();
                        rd(f64::from(sum) * 0.125)
                    }
                }))
            }
            "GalaxyShipId" => Ok(Value::Int(
                self.w.ai.next_ship_id.max(self.w.next_ship_id) as i32
            )),
            "StatusPlayer" => {
                let career = script_player(self.w)
                    .and_then(|id| self.w.ships.get(&id))
                    .map(crate::gov::main_career);
                Ok(Value::Int(match career {
                    Some("Trader") => 1,
                    Some("Pirate") => -1,
                    _ => 0,
                }))
            }
            "ConStars" | "ConStar" => self.con_star(name, a),
            "findsubstr" => Ok(find_substr(a)),
            "GetOwner" => {
                if a.len() != 1 {
                    return Some(Err(exactly(name, 1)));
                }
                self.ship4(a, name)
                    .map(|sid| Value::Int(self.w.ships[&sid].owner))
            }
            "GetShipHomePlanet" => self.ship4(a, name).map(|sid| {
                let home = self.w.ships[&sid].ai.home;
                Value::Dword(if home == 0 { 0 } else { REF_PLANET | home })
            }),
            "ShipPilotRace" => self.ship_pilot_race(a),
            "ShipFuel" => self.ship_fuel(a),
            "ShipArts" => self.ship_arts(a),
            "ShipPartners" => self.ship_partners(a),
            "ShipTurnBeforeEndOrder" => self
                .ship4(a, name)
                .map(|sid| Value::Int(self.turns_before_end(sid))),
            "OrderForsage" => self.order_forsage(a),
            "HullHP" => self.hull_hp(a),
            "ShipInCurScript" => {
                if a.len() != 1 {
                    return Some(Err(exactly(name, 1)));
                }
                let ship = Self::obj(&a[0], REF_SHIP).unwrap_or(0);
                let mine = self
                    .rec()
                    .is_some_and(|r| r.ships.iter().any(|s| s.ship == ship && ship != 0));
                Ok(Value::Int(i32::from(mine)))
            }
            // Привязка — как у `StateIs`: у корабля, кроме игрока, и к чужому скрипту.
            "ShipGroup" => {
                if a.len() != 1 {
                    return Some(Err(exactly(name, 1)));
                }
                Ok(Value::Int(
                    self.binding(Some(&a[0]))
                        .map_or(-1, |(s, k)| self.w.ai.scripts.scripts[s].ships[k].group),
                ))
            }
            "GetRelationPlanet" => {
                if a.len() != 2 {
                    return Some(Err(exactly(name, 2)));
                }
                let p = Self::obj(&a[0], REF_PLANET).unwrap_or(0);
                let s = Self::obj(&a[1], REF_SHIP).unwrap_or(0);
                // Без знака, как и вес ниже.
                let relation = self.w.planet_relation_to(p, s).unwrap_or(0);
                Ok(Value::Dword(relation as u32))
            }
            "ItemSize" => Ok(self.item_size(a)),
            _ => return None,
        })
    }

    /// Корабль аргумента 0: нет аргумента — «мало аргументов», ссылка 0 или не корабль — «обращение к пустому».
    fn ship4(&self, a: &[Value], name: &str) -> Result<ShipId, String> {
        let v = a.first().ok_or_else(|| few(name))?;
        Self::obj(v, REF_SHIP)
            .filter(|id| self.w.ships.contains_key(id))
            .ok_or_else(|| empty_ref(name))
    }

    /// `BuyPirate(планета[, деньги%])`, `BuyWarrior(планета[, деньги%])`, `BuyTransport(планета[, вид[,
    /// деньги%]])`: порождение корабля планетой — тяги генератора планеты и нового
    /// корабля, счётчик звезды «дней без порождения» := 0. У `BuyPirate` на время вызова признак «главная пиратская»
    /// планеты снят. Ссылка 0 — итог не ставится.
    fn buy_ship(&mut self, name: &str, a: &[Value]) -> Res {
        let v = a.first().ok_or_else(|| few(name))?;
        let Some(pid) = Self::obj(v, REF_PLANET).filter(|p| self.w.planets.contains_key(p)) else {
            return Ok(Value::Empty);
        };
        let mut p = self.w.planets[&pid].clone();
        let pirate = p.owner == OWNER_PIRATES;
        let pct = |i: usize| a.get(i).map_or(100, Value::as_i64);
        let (birth, limit) = match name {
            "BuyPirate" => {
                let percent = pct(1).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                let b = Birth::Pirate {
                    clan: pirate,
                    kind: 0,
                    percent,
                };
                (b, None)
            }
            "BuyWarrior" if pirate => {
                let percent = pct(1).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                let b = Birth::Pirate {
                    clan: true,
                    kind: CLAN_WARRIOR,
                    percent,
                };
                (b, None)
            }
            "BuyWarrior" | "BuyBigWarrior" => (
                Birth::Warrior {
                    flagship: name == "BuyBigWarrior",
                },
                Some((u32::MAX, pct(1))),
            ),
            _ => {
                let kind = a
                    .get(1)
                    .map(Value::as_i64)
                    .filter(|k| (0..=2).contains(k))
                    .map(|k| k as u8);
                let b = kind.map_or(Birth::Trader, Birth::TraderOf);
                (b, Some((self.w.rules.balance.scenarios.capital, pct(2))))
            }
        };
        let main = p.ai.main_pirate;
        if name == "BuyPirate" && main {
            p.ai.main_pirate = false;
            if let Some(x) = self.w.planets.get_mut(&pid) {
                x.ai.main_pirate = false;
            }
        }
        let mut rng = ShipRng(p.ai.rng);
        let id = self.w.birth_by_script(&p, &mut rng, birth, limit);
        if let Some(x) = self.w.planets.get_mut(&pid) {
            x.ai.rng = rng.0;
            x.ai.main_pirate = main;
        }
        self.log(format!("{name}({pid}) → {id}"));
        Ok(Value::Dword(REF_SHIP | id))
    }

    /// `FindPlanetByAdvancement(процент[, сторона])`: по обитаемым планетам звёзд стороны (`сторона` < 0 — все;
    /// иначе сторона звезды и без своей фракции; по умолчанию 0 — коалиция) мин. и макс. развитости; цель `мин +
    /// Round(процент · (макс − мин) / 100)` (процент 0…100); итог — первая планета с ближайшей развитостью, нет — 0.
    fn planet_by_advancement(&self, a: &[Value]) -> Value {
        let pct = a.first().map_or(0, Value::as_i64).clamp(0, 100);
        let side = a.get(1).map_or(0, Value::as_i64);
        let w = &*self.w;
        let list: Vec<(PlanetId, i32)> = w
            .stars
            .values()
            .filter(|st| side < 0 || (i64::from(st.ai.control[0]) == side && !st.ai.faction))
            .flat_map(|st| st.planets.iter())
            .filter_map(|id| w.planets.get(id))
            .filter(|p| p.owner != OWNER_EMPTY)
            .map(|p| (p.id, advancement(p)))
            .collect();
        let (Some(lo), Some(hi)) = (
            list.iter().map(|x| x.1).min(),
            list.iter().map(|x| x.1).max(),
        ) else {
            return Value::Dword(0);
        };
        let goal = lo + rd(pct as f64 * f64::from(hi - lo) / 100.0);
        let mut best: Option<(PlanetId, i32)> = None;
        for &(id, adv) in &list {
            let d = (adv - goal).abs();
            if best.is_none_or(|b| d < b.1) {
                best = Some((id, d));
            }
        }
        best.map_or(Value::Dword(0), |b| Value::Dword(REF_PLANET | b.0))
    }

    /// `HoleCreate2(звезда1, звезда2[, графика])`: новая дыра вида 1, день создания — сегодня. Концы — разовые
    /// величины `Si[0, 359]` (угол) и `Si[1000, 2000]` (радиус) от состояния генератора галактики, без тяг: у обоих
    /// концов точка одна. При «хаотичном случае» все четыре величины — свои случайные.
    fn hole_create2(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err(few("HoleCreate2"));
        }
        let star = |v: &Value| Self::obj(v, REF_STAR).filter(|s| self.w.stars.contains_key(s));
        let (Some(s1), Some(s2)) = (star(&a[0]), star(&a[1])) else {
            return Err(empty_ref("HoleCreate2"));
        };
        let graph = match a.get(2) {
            Some(Value::Str(g)) if !g.is_empty() => g.clone(),
            _ => crate::ai::galaxy::HOLE_GRAPH.to_string(),
        };
        let cfg = &self.w.rules.balance.script_events;
        let (lo, hi) = (cfg.hole_min, cfg.hole_max);
        let chaotic = self.w.rule_on(20);
        let state = self.w.ai.rng;
        let mut end = || {
            let mut pick = |a, b| {
                if chaotic {
                    self.w.process_r(a, b)
                } else {
                    crate::news::si(a, b, state)
                }
            };
            let a = f64::from(pick(0, 359)).to_radians();
            let r = f64::from(pick(lo, hi));
            (a.sin() * r, -a.cos() * r)
        };
        let (x1, y1) = end();
        let (x2, y2) = end();
        let id = self.w.take_hole_id();
        let day = self.w.day as i32;
        self.w.holes.insert(
            id,
            Hole {
                id,
                star1: s1,
                x1,
                y1,
                star2: s2,
                x2,
                y2,
                day,
                kind: 1,
                graph,
                map: String::new(),
            },
        );
        self.w.hole_made(id);
        self.log(format!("HoleCreate2({s1}, {s2}) → {id}"));
        Ok(Value::Dword(REF_HOLE | id))
    }

    /// `ConStars(созвездие)` — ровно 1, число звёзд; `ConStar(созвездие, i)` — ровно 2, `i`-я звезда (с 0), вне — 0.
    /// Ссылка 0 — «обращение к пустому».
    fn con_star(&self, name: &str, a: &[Value]) -> Res {
        let n = if name == "ConStars" { 1 } else { 2 };
        if a.len() != n {
            return Err(exactly(name, n));
        }
        let id = Self::obj(&a[0], REF_CON).ok_or_else(|| empty_ref(name))?;
        let c = self
            .w
            .ai
            .constellations
            .iter()
            .find(|c| c.id == id)
            .ok_or_else(|| empty_ref(name))?;
        Ok(match a.get(1) {
            None => Value::Int(c.stars.len() as i32),
            Some(i) => usize::try_from(i.as_i64())
                .ok()
                .and_then(|i| c.stars.get(i))
                .map_or(Value::Dword(0), |s| Value::Dword(REF_STAR | s)),
        })
    }

    /// `ShipPilotRace(к[, раса])`: раса пилота, запись — новая; ссылка 0 — −1.
    fn ship_pilot_race(&mut self, a: &[Value]) -> Res {
        let v = a.first().ok_or_else(|| few("ShipPilotRace"))?;
        let Some(s) = Self::obj(v, REF_SHIP).and_then(|id| self.w.ships.get_mut(&id)) else {
            return Ok(Value::Int(-1));
        };
        let old = s.race;
        if let Some(r) = a.get(1) {
            s.race = r.as_i64() as i32;
        }
        Ok(Value::Int(old))
    }

    /// `ShipFuel(к[, знач])`: топливо в баке; нет корабля или бака — 0; запись — не ниже 0.
    fn ship_fuel(&mut self, a: &[Value]) -> Res {
        let v = a.first().ok_or_else(|| few("ShipFuel"))?;
        let tank = Self::obj(v, REF_SHIP)
            .and_then(|id| self.w.ships.get_mut(&id))
            .and_then(|s| {
                s.gear
                    .equipment
                    .iter_mut()
                    .find(|i| i.kind == TANK && i.installed)
            });
        let Some(t) = tank else {
            return Ok(Value::Int(0));
        };
        let old = t.fuel;
        if let Some(x) = a.get(1) {
            t.fuel = x.as_i64().clamp(0, i64::from(u32::MAX)) as u32;
        }
        Ok(Value::Int(old as i32))
    }

    /// `ShipArts(к[, i])`: без `i` — число артефактов, с `i` — `i`-й (с 0), вне — 0; ссылка 0 — итог не
    /// ставится.
    fn ship_arts(&self, a: &[Value]) -> Res {
        let v = a.first().ok_or_else(|| few("ShipArts"))?;
        let Some(s) = Self::obj(v, REF_SHIP).and_then(|id| self.w.ships.get(&id)) else {
            return Ok(Value::Empty);
        };
        let arts = &s.gear.artifacts;
        Ok(match a.get(1) {
            None => Value::Int(arts.len() as i32),
            Some(i) => usize::try_from(i.as_i64())
                .ok()
                .and_then(|i| arts.get(i))
                .map_or(Value::Dword(0), |x| Value::Dword(REF_ITEM | x.id)),
        })
    }

    /// `ShipPartners(к[, номер])`: рейнджеры (по списку рейнджеров), у которых `к` — напарник; без номера — их
    /// число, с номером `i` — `i`-й (с 0), нет — 0.
    fn ship_partners(&self, a: &[Value]) -> Res {
        let v = a.first().ok_or_else(|| few("ShipPartners"))?;
        let k = Self::obj(v, REF_SHIP).unwrap_or(0);
        let list: Vec<ShipId> = self
            .w
            .ai
            .ranger_ids
            .iter()
            .copied()
            .filter(|r| k != 0 && self.w.ships.get(r).is_some_and(|s| s.ai.partner == k))
            .collect();
        Ok(match a.get(1) {
            None => Value::Int(list.len() as i32),
            Some(i) => usize::try_from(i.as_i64())
                .ok()
                .and_then(|i| list.get(i))
                .map_or(Value::Dword(0), |id| Value::Dword(REF_SHIP | id)),
        })
    }

    /// `ShipTurnBeforeEndOrder(к)`: `Round(d / (скорость + 1)) + 1`, `d` — до цели приказа: точка (лететь,
    /// прыжок, в дыру), планета или станция (посадка), корабль (следовать); прочие приказы — 0.
    fn turns_before_end(&self, sid: ShipId) -> i32 {
        let w = &*self.w;
        let s = &w.ships[&sid];
        let o = &s.order;
        let ship_at = |id: u32| w.ships.get(&id).map(|x| (x.x, x.y));
        let goal = match o.kind {
            OrderKind::Fly | OrderKind::Jump | OrderKind::Hole => Some((o.x, o.y)),
            OrderKind::Land if o.obj & OBJ_SHIP_BIT != 0 => ship_at(o.obj & !OBJ_SHIP_BIT),
            OrderKind::Land => w.planets.get(&o.obj).map(|p| View::new(w).planet_pos(p)),
            OrderKind::Follow => ship_at(o.obj),
            _ => None,
        };
        goal.map_or(0, |(x, y)| {
            let d = (x - s.x).hypot(y - s.y);
            rd(d / (s.speed + 1.0)) + 1
        })
    }

    /// `OrderForsage(к[, вкл])`: 1/0 форсаж; запись — включить, если есть место форсажа и двигатель годен, иначе выключить; пересчёт показателей корабля — без нормализации мест: снаряжение не
    /// менялось.
    fn order_forsage(&mut self, a: &[Value]) -> Res {
        let sid = self.ship4(a, "OrderForsage")?;
        let s = &self.w.ships[&sid];
        let old = i32::from(s.afterburner);
        if let Some(v) = a.get(1) {
            let engine_ok = s.gear.equipment.iter().any(|i| {
                i.kind == ENGINE && i.installed && !i.broken && self.w.usable_by_tech(s, i)
            });
            let on = v.truthy() && engine_ok && crate::shopdata::forsage_slot(self.w, s);
            let day = i32::try_from(self.w.day).unwrap_or(i32::MAX);
            let s = self.w.ships.get_mut(&sid).expect("проверено");
            s.afterburner = on;
            // Общая часть суток корабля ИИ уже прошла: признак держится до движения, скорость — с ним, как у включения из
            // его решений. Не прошла — она признак ещё снимет.
            if !s.human && s.player.is_none() && s.ai.last_day >= day {
                s.ai.speed_recalc = true;
            }
            self.w.refresh_without_slots(sid);
        }
        Ok(Value::Int(old))
    }

    /// `HullHP(объект[, знач])`: прочность корпуса корабля или корпуса-предмета; иначе 0. Запись числом —
    /// прочность := число; строкой — ключ (`UpTo`, `DownTo`, `To`, `Plus`, `Minus`) и проценты `v` веса корпуса, `a =
    /// Round(v · 0,01 · вес)`; иной ключ — ошибка кода. Корабль этого корпуса был жив, стал разбит и не в очереди на гибель
    /// — событие 61 без объектов, и при аргументе-корпусе тоже; посреди плёнки его звезды ссылки на
    /// него снимаются.
    fn hull_hp(&mut self, a: &[Value]) -> Res {
        let v = a.first().ok_or_else(|| few("HullHP"))?;
        let hull = match (Self::obj(v, REF_SHIP), Self::obj(v, REF_ITEM)) {
            (Some(sid), _) => self
                .w
                .ships
                .get_mut(&sid)
                .and_then(|s| s.gear.equipment.iter_mut().find(|i| i.kind == HULL)),
            (_, Some(id)) => self.item_mut(id).filter(|i| i.kind == HULL),
            _ => None,
        };
        let Some(h) = hull else {
            return Ok(Value::Int(0));
        };
        let old = h.hp;
        match a.get(1) {
            Some(Value::Str(t)) => {
                let digits: String = t.chars().filter(char::is_ascii_digit).collect();
                let mut pct = digits.parse::<i64>().unwrap_or(0);
                if t.trim_start().contains('-')
                    && t.find('-') < t.find(|c: char| c.is_ascii_digit())
                {
                    pct = -pct;
                }
                let x = rd(pct as f64 * 0.01 * f64::from(h.size));
                let lower = t.to_ascii_lowercase();
                h.hp = if lower.starts_with("upto") {
                    h.hp.max(x)
                } else if lower.starts_with("downto") {
                    h.hp.min(x)
                } else if lower.starts_with("to") {
                    x
                } else if lower.starts_with("plus") {
                    h.hp.max(h.size.min(h.hp + x))
                } else if lower.starts_with("minus") {
                    h.hp - x
                } else {
                    return Err(format!("HullHP: ключ {t}"));
                };
            }
            Some(x) => h.hp = x.as_i64() as i32,
            None => {}
        }
        let (now, hull) = (h.hp, h.id);
        let owner = Self::obj(v, REF_SHIP).or_else(|| {
            self.w
                .ships
                .values()
                .find(|s| crate::shipcmd::own_hull(&s.gear.equipment) == Some(hull))
                .map(|s| s.id)
        });
        if let Some(sid) = owner
            && a.len() > 1
            && now <= 0
            && self
                .w
                .ships
                .get(&sid)
                .is_some_and(|s| crate::combat::broken(s) && !crate::dom_program::doomed(s))
        {
            if old > 0 {
                let none = Value::Dword(0);
                self.w
                    .ship_event(sid, super::events::ON_DEATH, none.clone(), none, 0);
            }
            self.w.forget_broken(sid);
        }
        Ok(Value::Int(old))
    }

    /// Предмет `ItemSize`: транклюкатор-корабль — предмет, в который он упакован (`drone.rs`), иначе предмет.
    fn size_target(&mut self, a: &[Value]) -> Option<&mut GearItem> {
        match a.first().and_then(|v| Self::obj(v, REF_SHIP)) {
            Some(sid) => self
                .w
                .ships
                .get_mut(&sid)
                .and_then(|s| s.ai.drone.as_mut())
                .and_then(|d| d.item.as_deref_mut()),
            None => a
                .first()
                .and_then(|v| Self::obj(v, REF_ITEM))
                .and_then(|id| self.item_mut(id)),
        }
    }

    /// `ItemSize(предмет[, размер[, 'Count']])` / `ItemSize(предмет, 'Count')`: чтение —
    /// число у товара и стопки с `'Count'`, иначе вес; запись — по виду: стопка с `'Count'` — число (вес по числу, цена
    /// пропорционально числу), стопка без — вес (число `max(1, вес div вес единицы)`, цена пропорционально весу), товар
    /// — количество и вес, прочее — вес. Итог — прежнее значение.
    /// У товара с `'Count'` оба пересчёта используют вес.
    /// У протоплазмы поле `count` нужно только для результата `ItemSize(..., 'Count')` после записи веса меньше 1.
    /// У обычной стопки протоплазмы число равно весу.
    fn item_size(&mut self, a: &[Value]) -> Value {
        let is_count =
            |v: Option<&Value>| matches!(v, Some(Value::Str(t)) if t.eq_ignore_ascii_case("Count"));
        let unit = match self.size_target(a) {
            Some(it) => it.clone(),
            None => {
                if (a.len() == 1 || is_count(a.get(1)))
                    && let Some(id) = a.first().and_then(|v| Self::obj(v, REF_ITEM))
                    && let Some(i) = self.space_goods(id)
                {
                    let n = if is_count(a.get(1)) && i.count != 0 {
                        i.count
                    } else {
                        i.size
                    };
                    return Value::Dword(n as u32);
                }
                return Value::Empty;
            }
        };
        let unit = self.w.unit_size(&unit);
        let Some(it) = self.size_target(a) else {
            return Value::Empty;
        };
        let stack = crate::countables::is_stack(it.kind);
        let goods = it.kind <= 7;
        let nodes = it.kind == crate::countables::PROTOPLASM;
        let read_count = is_count(a.get(1)) && (stack || goods);
        let old = if read_count {
            if nodes && it.size < 1 && it.count == 1 {
                it.count
            } else if stack {
                it.stack_n()
            } else if it.count != 0 {
                it.count
            } else {
                // У старых записей товара количество хранилось в весе.
                it.size
            }
        } else {
            it.size
        };
        let Some(v) = a.get(1).filter(|v| !matches!(v, Value::Str(_))) else {
            return Value::Dword(old as u32);
        };
        let v = v.as_i64() as i32;
        let scale =
            // Произведение — 32 бита со знаком, с переполнением: цена может выйти отрицательной.
            |p: i32, d: i32| rd(f64::from(p.wrapping_mul(v)) / f64::from(d.max(1)));
        if stack && is_count(a.get(2)) {
            it.price = scale(it.price, it.stack_n());
            it.set_stack_n(v, unit);
            if nodes {
                it.count = 0;
            }
            return Value::Dword(old as u32);
        }
        if stack {
            it.price = scale(it.price, it.size);
            it.size = v;
            if it.kind == crate::countables::COUNTABLE {
                it.count = (v / unit.max(1)).max(1);
            } else if nodes {
                it.count = i32::from(v < 1);
            }
            return Value::Dword(old as u32);
        }
        if goods {
            it.price = scale(it.price, it.size);
            it.price = scale(it.price, it.size);
            it.count = v;
        }
        it.size = v;
        Value::Dword(old as u32)
    }
}

/// `findsubstr(текст, образец[, с])`: номер (с 0) первого вхождения с позиции `с`, с учётом регистра; нет —
/// −1; оба пустые — −1; пустой образец — `с`. Меньше двух аргументов — итога нет.
fn find_substr(a: &[Value]) -> Value {
    let (Some(Value::Str(t)), Some(Value::Str(p))) = (a.first(), a.get(1)) else {
        return if a.len() < 2 {
            Value::Empty
        } else {
            Value::Int(-1)
        };
    };
    let from = a.get(2).map_or(0, Value::as_i64).max(0) as usize;
    if t.is_empty() && p.is_empty() {
        return Value::Int(-1);
    }
    if p.is_empty() {
        return Value::Int(from as i32);
    }
    let chars: Vec<char> = t.chars().collect();
    let pat: Vec<char> = p.chars().collect();
    let at =
        (from..chars.len().saturating_sub(pat.len() - 1)).find(|&i| chars[i..].starts_with(&pat));
    Value::Int(at.map_or(-1, |i| i as i32))
}
