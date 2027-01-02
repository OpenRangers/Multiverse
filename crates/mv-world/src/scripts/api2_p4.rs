use super::tutorial::REF_PLACE;
use super::{Host, REF_ITEM, REF_MASK, REF_PLANET, REF_SHIP, REF_STAR, script_player};
use crate::ai::view::LABEL_RANGER;
use crate::model::*;
use mv_script::Value;
use mv_script::lang::{FuncDef, Stmt};
use mv_script::run::Ctx;
use std::sync::Arc;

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

/// `ceil(путь / max(1, скорость))`.
fn days(path: f64, speed: f64) -> i64 {
    (path / speed.max(1.0)).ceil() as i64
}

/// Направление от `p` на `q` в целых градусах: 0 — вверх по экрану, по часовой стрелке.
fn angle_deg(p: (f64, f64), q: (f64, f64)) -> i32 {
    let a = (q.0 - p.0).atan2(-(q.1 - p.1)).to_degrees();
    a.rem_euclid(360.0).round_ties_even() as i32
}

impl World {
    /// Функция `имя` верхнего уровня начального кода, затем кода дня скрипта номер `script`.
    fn script_func(&self, script: usize, name: &str) -> Option<Arc<FuncDef>> {
        let file = &self.ai.scripts.scripts.get(script)?.file;
        let code = self.script_code.get(file)?;
        code.init.iter().chain(&code.turn).find_map(|s| match s {
            Stmt::Func(f) if f.name == name => Some(f.clone()),
            _ => None,
        })
    }

    /// Вызвать функцию `f` скрипта номер `script`: общие переменные — галактики, свои — того скрипта, хост — с
    /// ним как текущим; `names` — имена переданных переменных. Итог и значения параметров после вызова — и при ошибке.
    fn run_script_func(
        &mut self,
        script: usize,
        f: &FuncDef,
        args: Vec<Value>,
        names: &[String],
    ) -> (Result<Value, String>, Vec<Value>) {
        let file = self.ai.scripts.scripts[script].file.clone();
        let Some(code) = self.script_code.get(&file).cloned() else {
            return (Err(format!("нет кода скрипта {file}")), Vec::new());
        };
        let own = self.own_enter(script);
        let mut locals = std::mem::take(&mut self.ai.scripts.scripts[script].init_vars);
        let mut globals = std::mem::take(&mut self.ai.scripts.globals);
        let cur = locals
            .iter()
            .find(|v| v.name == "CurShip")
            .and_then(|v| Host::obj(&v.value, REF_SHIP))
            .unwrap_or(0);
        // Внешние вызовы внутри g_* смотрят на current_script, в том
        // числе при вызове из уже выполняющегося блока.
        let previous = self.current_script.replace(script);
        let mut host = Host {
            w: self,
            script,
            code,
            pending: Vec::new(),
            cur,
            pending_code: Vec::new(),
            dialog: None,
            grun: false,
            form_req: None,
        };
        host.w.script_running.push(script);
        let compiled = host.code.clone();
        let mut ctx = Ctx::new(&mut globals, &mut locals, &mut host);
        ctx.bind_init(&compiled.init);
        let (r, params) = ctx.call_func(f, args, names);
        self.current_script = previous;
        self.ai.scripts.globals = globals;
        if let Some(rec) = self.ai.scripts.scripts.get_mut(script) {
            rec.init_vars = locals;
        }
        self.own_leave(own);
        if let Some(k) = self.script_running.iter().rposition(|&s| s == script) {
            self.script_running.remove(k);
        }
        let r = match r {
            // Код функции прерван молча — и код, который её вызвал.
            Err(mv_script::ScriptError::Stop) => {
                self.script_flow.stop = true;
                Ok(Value::Empty)
            }
            r => r.map_err(|e| e.to_string()),
        };
        (r, params)
    }
}

impl Host<'_> {
    pub(super) fn api2_p4(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "RunFunctionFromScript" => {
                let names = std::mem::take(&mut self.w.script_names);
                let Some(t) = a.first() else {
                    return Some(Err(few(name)));
                };
                let t = text(Some(t));
                let f = text(a.get(1));
                let Some(i) = self.running(a.first()) else {
                    return Some(Ok(Value::Empty));
                };
                let Some(def) = self.w.script_func(i, &format!("g_{f}")) else {
                    return Some(Err(format!(
                        "Error.Script RunFunctionFromScript - function g_{f} not found in script {t}"
                    )));
                };
                let args: Vec<Value> = a.iter().skip(2).map(Value::share).collect();
                let n = args.len();
                let names = names.get(2..).unwrap_or_default();
                let (r, params) = self.w.run_script_func(i, &def, args, names);
                for (k, (p, x)) in def.params.iter().zip(params).enumerate().take(n) {
                    if p.by_ref() {
                        self.w.script_out.push((k + 2, x));
                    }
                }
                r.map_err(|e| format!("Error in function g_{f} ({e})"))
            }
            "PutItemInVault" => {
                let [n, it] = a else {
                    return Some(Err(few(name)));
                };
                let n = text(Some(n));
                if let Some(i) = self.vault_pos(&n) {
                    let (_, old) = self.w.ai.vault.remove(i);
                    self.w.destroyed_event(old.kind, &old.name, old.id);
                }
                if let Some(id) = Self::obj(it, REF_ITEM)
                    && let Some(mut it) = self.take_anywhere(id)
                {
                    it.installed = false;
                    it.target = (0, 0);
                    self.w.packed_master(&it, 0);
                    if let Some(sat) = &mut it.satellite {
                        sat.planet = 0;
                    }
                    self.w.ai.vault.push((n, it));
                }
                Ok(Value::Empty)
            }
            "GetItemFromVault" => {
                let n = text(a.first());
                let take = a.get(1).is_none_or(|v| v.as_i64() != 0);
                let Some(i) = self.vault_pos(&n) else {
                    return Some(Ok(Value::Dword(0)));
                };
                let id = self.w.ai.vault[i].1.id;
                if take {
                    let (_, it) = self.w.ai.vault.remove(i);
                    self.w.ai.script_items.insert(id, it);
                }
                Ok(Value::Dword(REF_ITEM | id))
            }
            "FindItemInStorage" => {
                let id = a.first().and_then(|v| Self::obj(v, REF_ITEM));
                Ok(Value::Int(
                    id.and_then(|id| self.find_storage_ref(id)).unwrap_or(-1),
                ))
            }
            "CustomArtData" => {
                let n = a.get(1).map_or(0, Value::as_i64);
                if !(1..=3).contains(&n) {
                    return Some(Err("Error.Script CustomArtData no".into()));
                }
                let Some(it) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_ITEM))
                    .and_then(|id| self.item_mut(id))
                    .filter(|i| matches!(i.kind, 8 | 9))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let k = (n - 1) as usize;
                let old = it.data[k];
                if let Some(v) = a.get(2) {
                    it.data[k] = v.as_i64() as i32;
                }
                Ok(Value::Int(old))
            }
            "ArtefactTypeInUse" | "ArtefactTypeBoosted" => {
                let [s, x] = a else {
                    return Some(Err(few(name)));
                };
                // Вид — действующий: у своего артефакта с `SharedEffect` — засчитанный.
                let by: Option<(u8, Option<String>)> = match x {
                    Value::Str(b) => Some((8, Some(b.clone()))),
                    v => match Self::obj(v, REF_ITEM).and_then(|id| self.item_mut(id).cloned()) {
                        Some(it) => match self.w.art_effect_kind(&it) {
                            k @ (8 | 9) => Some((k, Some(it.name))),
                            k => Some((k, None)),
                        },
                        None => u8::try_from(v.as_i64()).ok().map(|k| (k, None)),
                    },
                };
                let n = Self::obj(s, REF_SHIP)
                    .and_then(|id| self.w.ships.get(&id))
                    .zip(by)
                    .map_or(0, |(s, (kind, block))| {
                        if name == "ArtefactTypeBoosted" {
                            return usize::from(
                                self.w.active_artifacts(s, kind) > 0
                                    && self.w.art_amplified(s, kind),
                            );
                        }
                        match &block {
                            Some(b) => (s.gear.artifacts.iter())
                                .filter(|i| i.installed && !i.broken)
                                .filter(|i| matches!(i.kind, 8 | 9) && i.name == *b)
                                .count(),
                            None => self.w.active_artifacts(s, kind),
                        }
                    });
                Ok(Value::Int(n as i32))
            }
            "BonusCount" => Ok(Value::Int(self.w.rules.shop.modules.len() as i32)),
            "BonusIsSpecial" => {
                let n = a.first().map_or(-1, Value::as_i64);
                match usize::try_from(n)
                    .ok()
                    .and_then(|i| self.w.rules.shop.modules.get(i))
                {
                    Some(m) => Ok(Value::Int(i32::from(m.special))),
                    None => Err("Error.Script BonusIsSpecial - number out of range".into()),
                }
            }
            // Имя — параметр `Name` блока `HullType.<серия>` в `Lang.dat`: моды ищут по `CT('HullType.….Name')`.
            "FindSeriesByName" => {
                let n = text(a.first());
                let n = n.trim();
                let w = &*self.w;
                let named = |h: &crate::shopdata::HullSeries| {
                    let key = format!("HullType.{}.Name", h.lang_key());
                    let name =
                        (w.cfg_lang.get(&key)).or_else(|| w.ai.texts.get(&key).map(String::as_str));
                    name.is_some_and(|x| !n.is_empty() && x.trim() == n)
                };
                let at = w.rules.shop.hull_series.iter().position(named);
                Ok(Value::Int(at.map_or(-1, |p| p as i32)))
            }
            "RuinsMicromoduleChain" => {
                let st = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_SHIP))
                    .filter(|id| self.w.ships.get(id).is_some_and(Ship::is_station));
                let Some(st) = st else {
                    return Some(Err(
                        "Error.Script RuinsMicromoduleChain - not a ruins".into()
                    ));
                };
                let kind = a.get(1).map_or(0, Value::as_i64);
                let k = a.get(2).map(Value::as_i64);
                let invert = a.get(3).is_some_and(|v| v.as_i64() != 0);
                let me = script_player(self.w);
                Ok(Value::Int(
                    self.w
                        .nod_chain(me, st, kind, k, invert)
                        .map_or(-1, |p| p as i32),
                ))
            }
            "GoodsBuyPrice" => {
                if a.len() < 2 {
                    return Some(Err("Error.Script GoodsSellPrice".into()));
                }
                let Ok(g) = usize::try_from(a[1].as_i64()) else {
                    return Some(Ok(Value::Int(0)));
                };
                if g > 7 {
                    return Some(Ok(Value::Int(0)));
                }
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
                let old = slot.buy;
                if let Some(v) = a.get(2) {
                    slot.buy = v.as_i64().clamp(0, i64::from(i32::MAX)) as i32;
                }
                Ok(Value::Int(old))
            }
            "GoodsDrop" => self.goods_drop(a),
            "IdToItem" => {
                let [id] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 1 аргумент")));
                };
                // Предмет вне всех списков — у скрипта или в руке игрока на открытом экране — не находится; прочие функции по ссылке на него работают.
                let id = id.as_i64() as u32;
                let hand = mv_core::ml::ShipHand::Item(id);
                let found = id != 0
                    && !self.w.ai.script_items.contains_key(&id)
                    && (self.w.ui_hand.as_ref()).is_none_or(|h| h.hand != hand)
                    && (self.w.ai.space_gear.contains_key(&id)
                        || self.w.ai.vault.iter().any(|(_, i)| i.id == id)
                        || self.item_mut(id).is_some());
                Ok(Value::Dword(if found { REF_ITEM | id } else { 0 }))
            }
            "CreatePlanet" => self.create_planet(a),
            "PlanetOrbitRadius" => {
                let id = a.first().and_then(|v| Self::obj(v, REF_PLANET));
                let radius = a.get(1).and_then(super::finite_number);
                if let Some(id) = id.filter(|_| radius.is_some()) {
                    self.w.keep_diameter_of(id);
                }
                let Some(p) = id.and_then(|id| self.w.planets.get_mut(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = p.orbit_r.round_ties_even() as i32;
                if let Some(v) = radius {
                    p.orbit_r = v;
                }
                Ok(Value::Int(old))
            }
            "PlanetTerrain" => {
                let t = a.get(1).map_or(-1, Value::as_i64);
                if !(0..=2).contains(&t) {
                    return Some(Err("Error.Script PlanetTerrain ttype".into()));
                }
                let Some(p) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_PLANET))
                    .and_then(|id| self.w.planets.get_mut(&id))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let k = (t * 2) as usize;
                let old = p.surface[k];
                if let Some(v) = a.get(2) {
                    let v = v.as_i64().clamp(0, i64::from(i32::MAX)) as i32;
                    p.surface[k] = v;
                    for f in p.finds.iter_mut().filter(|f| i64::from(f.terrain) == t) {
                        f.cell = f.cell.min(v);
                    }
                }
                Ok(Value::Int(old))
            }
            "ConChangeRelationToRanger" => {
                let [c, r, d] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 3 аргумента")));
                };
                let cid = match c {
                    Value::Dword(x) if x & REF_MASK != 0 => x & !REF_MASK,
                    v => v.as_i64() as u32,
                };
                let Some(r) = Self::obj(r, REF_SHIP) else {
                    return Some(Ok(Value::Empty));
                };
                let d = d.as_i64() as i32;
                let planets: Vec<PlanetId> = self
                    .w
                    .ai
                    .constellations
                    .iter()
                    .find(|c| c.id == cid)
                    .map(|c| c.stars.clone())
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|s| self.w.stars.get(s))
                    .flat_map(|s| s.planets.iter().copied())
                    .filter(|p| {
                        self.w
                            .planets
                            .get(p)
                            .is_some_and(|p| p.owner != crate::econ::OWNER_EMPTY)
                    })
                    .collect();
                for p in planets {
                    self.w.player_relation_add(p, r, d);
                }
                Ok(Value::Empty)
            }
            "RangersCapital" => Ok(Value::Int(self.w.ai.avg_capital)),
            "RangerStatus" => {
                let Some(s) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_SHIP))
                    .and_then(|id| self.w.ships.get(&id))
                    .filter(|s| s.look.label == LABEL_RANGER || self.w.is_player_ship(s))
                else {
                    return Some(Err("Error.Script RangerStatus 2".into()));
                };
                let Some(word) = a.get(1) else {
                    let c = s.ai.career;
                    let mut best = 0;
                    for i in 1..3 {
                        if c[i] > c[best] {
                            best = i;
                        }
                    }
                    return Some(Ok(Value::Int(best as i32)));
                };
                // Выдающиеся — торговец, пират, воин.
                let k = match text(Some(word)).as_str() {
                    "EminentTrader" => 0,
                    "EminentPirate" => 1,
                    "EminentWarrior" => 2,
                    w => {
                        return Some(Err(format!(
                            "Error.Script RangerStatus - unknown keyword {w}"
                        )));
                    }
                };
                Ok(Value::Int(i32::from(self.w.ai.outstanding[k] == s.id)))
            }
            "PlayerImmunity" => {
                let Some(s) = script_player(self.w).and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = s.ai.health.immunity;
                if let Some(v) = a.first() {
                    // Младший байт, без зажима: −1 — 255.
                    s.ai.health.immunity = v.as_i64() as u8;
                }
                Ok(Value::Int(i32::from(old)))
            }
            "GetProgramm" => {
                let n = a.first().map_or(-1, Value::as_i64);
                let Ok(n) = usize::try_from(n)
                    .map_err(|_| ())
                    .and_then(|n| if n < 12 { Ok(n) } else { Err(()) })
                else {
                    return Some(Err("Error.Script GetProgramm - number out of range".into()));
                };
                Ok(Value::Int(
                    script_player(self.w)
                        .and_then(|id| self.w.ships.get(&id))
                        .map_or(0, |s| s.ai.programs[n]),
                ))
            }
            "ShipCntWeapon" => {
                let [s] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 1 аргумент")));
                };
                Ok(Value::Int(
                    Self::obj(s, REF_SHIP)
                        .and_then(|id| self.w.ships.get(&id))
                        .map_or(0, |s| {
                            s.gear
                                .equipment
                                .iter()
                                .filter(|i| i.installed && (50..=68).contains(&i.kind))
                                .count() as i32
                        }),
                ))
            }
            "Angle" => {
                let [x, y] = a else {
                    return Some(Err("Error.Script Dist 1".into()));
                };
                if x.as_i64() == 0 || y.as_i64() == 0 {
                    return Some(Ok(Value::Int(0)));
                }
                let (Some(p), Some(q)) = (self.point(x), self.point(y)) else {
                    return Some(Err("Error.Script Dist 2".into()));
                };
                // Направление от второго объекта к первому.
                Ok(Value::Int(angle_deg(q, p)))
            }
            "CountTurn" => self.count_turn(a),
            "ButtonClick" => {
                if a.len() < 2 {
                    return Some(Err(few(name)));
                }
                self.button_press(a)
            }
            "InterfacePos" => {
                let [f, p, x, y, z] = a else {
                    return Some(Err(few(name)));
                };
                let (f, p) = (text(Some(f)), text(Some(p)));
                let v = [x.as_i64() as i32, y.as_i64() as i32, z.as_i64() as i32];
                self.w.ui_for_all(|u| &mut u.pos, &f, &p);
                let personal = self
                    .w
                    .ui_owner
                    .map(|p| &mut self.w.ai.player_ui.entry(p).or_default().pos);
                crate::uiform::interface(
                    &mut self.w.ai.interface_pos,
                    personal,
                    f,
                    p,
                    Some((v != [0, 0, 0]).then_some(v)),
                    true,
                );
                Ok(Value::Empty)
            }
            "EtherDelete" => {
                let [k] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 1 аргумент")));
                };
                let k = text(Some(k));
                if let Some(s) = script_player(self.w).and_then(|id| self.w.ships.get_mut(&id)) {
                    // Одно, первое; с пустым ключом — первое без ключа.
                    if let Some(i) = s.ai.messages.iter().position(|m| m.key == k) {
                        s.ai.messages.remove(i);
                    }
                }
                Ok(Value::Empty)
            }
            "arraychange" => {
                if a.len() < 2 {
                    return Some(Ok(Value::Empty));
                }
                // Обычно вызов до мира не доходит.
                let mut v = a[0].share();
                let dim = a.get(2).map_or(0, Value::as_i64) as i32;
                match mv_script::run::array_change(&mut v, a[1].as_i64() as i32, dim) {
                    Ok(()) => self.w.script_out.push((0, v)),
                    Err(e) => return Some(Err(e.to_string())),
                }
                Ok(Value::Empty)
            }
            _ => return None,
        })
    }

    /// Запись хранилища галактики с этим именем (имена — с учётом регистра).
    fn vault_pos(&self, n: &str) -> Option<usize> {
        self.w.ai.vault.iter().position(|(k, _)| k == n)
    }

    /// Забрать предмет откуда угодно: вне корабля, со склада, из космоса, с корабля (надетый корпус — нет).
    pub(super) fn take_anywhere(&mut self, id: u32) -> Option<GearItem> {
        if let Some(it) = self.w.ai.script_items.remove(&id) {
            return Some(it);
        }
        if let Some(i) = self.w.stored_items.iter().position(|s| s.item.id == id) {
            let row = self.w.stored_items.remove(i);
            self.w.rebuild_storage(row.ship);
            return Some(row.item);
        }
        if let Some(i) = (self.w.storage.iter()).position(|g| g.id == id && g.id != 0) {
            self.w.ai.stored_goods_items.remove(&id);
            let row = self.w.storage.remove(i);
            self.w.rebuild_storage(row.ship);
            return Some(row.item());
        }
        if let Some(it) = self.w.ai.space_gear.remove(&id) {
            let mut at = Vec::new();
            for (z, st) in self.w.stars.iter_mut() {
                if st.items.iter().any(|x| x.id == id) {
                    at.push(*z);
                }
                st.items.retain(|x| x.id != id);
                st.ai.items.retain(|x| x.id != id);
            }
            self.w.stop_flight(id);
            // Посреди суток звезды бой его больше не видит.
            for z in at {
                self.w.detach_battle_item(z, id);
            }
            return Some(it);
        }
        let sid = self
            .w
            .ships
            .values()
            .find(|s| {
                let hull = crate::shipcmd::own_hull(&s.gear.equipment);
                (s.gear.equipment.iter()).any(|i| i.id == id && Some(id) != hull)
                    || s.gear.artifacts.iter().any(|i| i.id == id)
            })
            .map(|s| s.id)?;
        let s = self.w.ships.get_mut(&sid)?;
        let it = match s.gear.equipment.iter().position(|i| i.id == id) {
            Some(i) => s.gear.equipment.remove(i),
            None => {
                let i = s.gear.artifacts.iter().position(|i| i.id == id)?;
                s.gear.artifacts.remove(i)
            }
        };
        self.w.refresh(sid);
        Some(it)
    }

    /// `GoodsDrop(корабль, товар, n[, предмет скрипта])`: `min(n, есть)` единиц; нечего — 0.
    ///
    /// - **Не игрок** — выброс, как выпадение в бою: точка — пары `I[0, 360]`, `I[100, 200]`
    ///   генератора корабля (до 17, близость к предметам звезды), событие 33 выброса, номер — в «недавно выброшенные»;
    ///   цена — `Round(средняя цена груза · n)`. Отменённый событием выброс не летит и не привязывается к записи. Предмет летит шаги суток звезды — идущих
    ///   или следующих ([`World::let_fly`]).
    /// - **Игрок** — звук `Sound.Drop`; товар сразу в космосе звезды в 100 от корабля, угол `Si[0, 360]` от
    ///   `товар · (день · зерно звезды)` — остаток от деления, без генератора; цена — средняя цена товара галактики · `n`.
    ///
    /// Затем из трюма списывается `n` единиц у обоих; корабль не игрока пересчитывается.
    fn goods_drop(&mut self, a: &[Value]) -> Res {
        if a.len() < 3 {
            return Err(few("GoodsDrop"));
        }
        let Some(sid) = Self::obj(&a[0], REF_SHIP) else {
            return Ok(Value::Int(0));
        };
        let Ok(g) = usize::try_from(a[1].as_i64()) else {
            return Ok(Value::Int(0));
        };
        let want = a[2].as_i64().clamp(0, i64::from(u32::MAX)) as u32;
        let Some(s) = self.w.ships.get(&sid).filter(|_| g < 8) else {
            return Ok(Value::Int(0));
        };
        let cg = s.ai.cargo[g];
        let n = want.min(cg.count);
        if n == 0 {
            return Ok(Value::Int(0));
        }
        let player = s.player.is_some() || s.human;
        let own = (f64::from(cg.cost) / f64::from(cg.count.max(1)) * f64::from(n)).round_ties_even()
            as i32;
        let (star, x, y) = (s.star, s.x, s.y);
        let id = self.w.take_item_id();
        let mut item = crate::aidata::AiItem {
            id,
            kind: g as u8,
            x,
            y,
            size: n as i32,
            price: own.max(0),
            count: n as i32,
        };
        let landed = if player {
            item.price = (f64::from(self.w.price_bounds()[g].mid) * f64::from(n)) as i32;
            let day = self.w.day;
            let seed = self.w.stars.get(&star).map_or(0, |st| {
                (g as u32).wrapping_mul(day.wrapping_mul(st.seed as u32))
            });
            // Остаток от деления, без генератора.
            let ang = f64::from(crate::news::si(0, 360, seed)).to_radians();
            (item.x, item.y) = (x + ang.sin() * 100.0, y - ang.cos() * 100.0);
            self.w.set_talk_sound(sid, "Sound.Drop");
            true
        } else {
            let s = &self.w.ships[&sid];
            let mut rng = crate::ai::rng::ShipRng(s.ai.rng);
            let p = crate::ai::extort::drop_point(&crate::ai::view::View::new(self.w), s, &mut rng);
            (item.x, item.y) = p;
            if let Some(s) = self.w.ships.get_mut(&sid) {
                s.ai.rng = rng.0;
            }
            let flies = !self.w.flying_cancelled(sid, &mut item, None);
            if flies
                && let Some(s) = self.w.ships.get_mut(&sid)
                && crate::ai::remembers_drops(s)
            {
                s.ai.dropped.push(id);
            }
            flies
        };
        if landed && !player {
            self.w.let_fly(star, item.clone(), (x, y));
        } else if landed && let Some(st) = self.w.stars.get_mut(&star) {
            st.ai.items.push(item.clone());
            st.items.push(crate::look::SpaceItem {
                id,
                kind: g as u8,
                x: item.x,
                y: item.y,
                size: item.size,
                count: n as i32,
                ..Default::default()
            });
        }
        if let Some(s) = self.w.ships.get_mut(&sid) {
            let cg = &mut s.ai.cargo[g];
            let n = n.min(cg.count);
            if n >= cg.count {
                cg.count = 0;
                cg.cost = 0;
            } else {
                cg.cost = cg.cost.wrapping_sub(own);
                cg.count -= n;
            }
            s.gear.cargo = s.gear.cargo.saturating_sub(n);
            s.ai.speed_recalc |= !player;
        }
        if !player {
            self.w.refresh(sid);
        }
        if landed && let Some((k, _)) = self.script_item_id(a.get(3)) {
            let old = self.rec().and_then(|r| r.items.get(k)).map_or(0, |r| r.id);
            if old != 0 {
                self.unlink_any(old);
            }
            if let Some(r) = self
                .w
                .ai
                .scripts
                .scripts
                .get_mut(self.script)
                .and_then(|r| r.items.get_mut(k))
            {
                r.id = id;
            }
        }
        Ok(Value::Int(1))
    }

    /// Снять привязку предмета во всех скриптах.
    pub(super) fn unlink_any(&mut self, item: u32) {
        for r in self
            .w
            .ai
            .scripts
            .scripts
            .iter_mut()
            .flat_map(|r| r.items.iter_mut())
            .filter(|r| r.id == item)
        {
            r.id = 0;
        }
    }

    /// `CreatePlanet(звезда[, радиус])`: копия необитаемой планеты с новым id; без радиуса — в конец списка
    /// планет звезды (орбита дальше последней на 600), с радиусом — по возрастанию радиуса.
    fn create_planet(&mut self, a: &[Value]) -> Res {
        let Some(star) = a.first().and_then(|v| Self::obj(v, REF_STAR)) else {
            return Err(few("CreatePlanet"));
        };
        if !self.w.stars.contains_key(&star) {
            return Ok(Value::Dword(0));
        }
        let id = self.create_planet_api(star, a.get(1).map(Value::as_f64))?;
        Ok(Value::Dword(REF_PLANET | id))
    }

    /// Точка объекта для `Angle` и `CountTurn`: звезда — на карте галактики, прочее — в системе.
    pub(super) fn point(&self, v: &Value) -> Option<(f64, f64)> {
        if let Some(p) = self.position(v) {
            return Some((p.1, p.2));
        }
        let Value::Dword(x) = v else {
            return None;
        };
        let (kind, id) = (x & REF_MASK, x & !REF_MASK);
        match kind {
            REF_ITEM => self
                .w
                .stars
                .values()
                .flat_map(|s| s.items.iter())
                .find(|i| i.id == id)
                .map(|i| (i.x, i.y))
                .or_else(|| {
                    self.w
                        .ships
                        .values()
                        .find(|s| {
                            s.gear
                                .equipment
                                .iter()
                                .chain(&s.gear.artifacts)
                                .any(|i| i.id == id)
                        })
                        .map(|s| (s.x, s.y))
                }),
            // Ракета и астероид: ссылки событий боя (`combat_events.rs`).
            super::events::REF_MISSILE => self
                .w
                .stars
                .values()
                .flat_map(|s| s.missiles.iter())
                .find(|m| m.id == id)
                .map(|m| (f64::from(m.x), f64::from(m.y))),
            super::events::REF_ASTEROID => self
                .w
                .stars
                .values()
                .flat_map(|s| s.asteroids.iter())
                .find(|a| a.id == id)
                .map(crate::Asteroid::pos),
            _ => None,
        }
    }

    /// `CountTurn(корабль, цель)`: оценка суток пути.
    fn count_turn(&mut self, a: &[Value]) -> Res {
        let [s, t] = a else {
            return Err("Error.Script CountTurn 1".into());
        };
        let Some(s) = Self::obj(s, REF_SHIP).and_then(|id| self.w.ships.get(&id)) else {
            return Err("Error.Script CountTurn 1".into());
        };
        // Цель: звезда, точка, планета цели и «сесть ли на неё»: посадка — только у места вида 2 и у
        // корабля, стоящего на планете; у планеты-объекта и места вида 1 — лишь её точка.
        type Aim = (StarId, (f64, f64), Option<PlanetId>, bool);
        let (star, pt, planet, land): Aim = match t {
            Value::Dword(x) if x & REF_MASK == REF_PLACE => {
                let i = (x & !REF_MASK) as usize;
                let kind = self.w.place_def(self.script, i).map(|p| p.kind);
                match (self.w.script_place_planet(self.script, i))
                    .and_then(|p| self.w.planets.get(&p))
                {
                    Some(p) => (p.star, p.pos_at(0.0), Some(p.id), kind == Some(2)),
                    None => {
                        let p = self
                            .place_pos(i)
                            .ok_or_else(|| "Error.Script CountTurn 1".to_string())?;
                        (p.0, (p.1, p.2), None, false)
                    }
                }
            }
            Value::Dword(x) if x & REF_MASK == REF_PLANET => {
                let p = self
                    .w
                    .planets
                    .get(&(x & !REF_MASK))
                    .ok_or_else(|| "Error.Script CountTurn 1".to_string())?;
                (p.star, p.pos_at(0.0), Some(p.id), false)
            }
            Value::Dword(x) if x & REF_MASK == REF_SHIP => {
                let mut o = self
                    .w
                    .ships
                    .get(&(x & !REF_MASK))
                    .ok_or_else(|| "Error.Script CountTurn 1".to_string())?;
                for _ in 0..8 {
                    let Some(st) = o.docked.and_then(|d| self.w.ships.get(&d)) else {
                        break;
                    };
                    o = st;
                }
                match o.planet.and_then(|p| self.w.planets.get(&p)) {
                    Some(p) => (p.star, p.pos_at(0.0), Some(p.id), true),
                    // Цель в гипере уже в списке звезды назначения: точка — её приход.
                    None if o.hyper => {
                        let r = self
                            .w
                            .stars
                            .get(&o.star)
                            .map_or(0.0, |z| self.w.map_diameter(z) / 2.0);
                        let p = crate::path::polar(o.angle, -r);
                        (o.star, (p.0.trunc(), p.1.trunc()), None, false)
                    }
                    None => (o.star, (o.x, o.y), None, false),
                }
            }
            _ => return Err("Error.Script CountTurn 1".into()),
        };
        let there = planet.is_some() && s.planet == planet;
        if land && there {
            return Ok(Value::Int(0));
        }
        let mut n = 0i64;
        let from = match s.planet.and_then(|p| self.w.planets.get(&p)) {
            Some(p) => {
                n += 1;
                p.pos_at(0.0)
            }
            None => (s.x, s.y),
        };
        n += i64::from(land);
        if there {
            return Ok(Value::Int(n as i32));
        }
        let speed = s.speed;
        if s.star == star {
            n += days((pt.0 - from.0).hypot(pt.1 - from.1), speed);
            return Ok(Value::Int(n as i32));
        }
        let dep = self.w.departure_point(s, star).unwrap_or(from);
        n += days((dep.0 - from.0).hypot(dep.1 - from.1), speed);
        n += i64::from(self.w.hyper_days(s.star, star));
        // Точка прибытия в звезду цели: направление из её центра на звезду корабля, половина диаметра её карты, `trunc`.
        if let (Some(a), Some(b)) = (self.w.stars.get(&s.star), self.w.stars.get(&star)) {
            let r = self.w.map_diameter(b) / 2.0;
            let p = crate::path::polar(crate::path::dir((b.x, b.y), (a.x, a.y)), r);
            let arr = (p.0.trunc(), p.1.trunc());
            n += days((pt.0 - arr.0).hypot(pt.1 - arr.1), speed);
        }
        Ok(Value::Int(n as i32))
    }
}
