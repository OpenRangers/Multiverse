use super::events::{REF_ASTEROID, REF_MISSILE};
use super::{Host, REF_ITEM, REF_MASK, REF_PLANET, REF_SHIP, REF_STAR, script_player};
use crate::ai::relation::{ST_ACTIVE_PIRATE, ST_DOMINATOR, ST_MIL_PIRATE, ST_SPECIAL};
use crate::ai::view::{SIDE_DOMINATORS, SIDE_PIRATES};
use crate::model::*;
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

fn i32_of(v: &Value) -> i32 {
    v.as_i64().clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

impl Host<'_> {
    pub(super) fn api2_p8(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        let ship = |a: &[Value], i: usize| a.get(i).and_then(|v| Self::obj(v, REF_SHIP));
        Some(match name {
            "PlayerDebtDate" | "PlayerDeposit" | "PlayerDepositDate" | "PlayerDepositDay"
            | "PlayerMedPolicy" => {
                let Some(s) = script_player(self.w).and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let b = &mut s.ai.bank;
                let f = match name {
                    "PlayerDebtDate" => &mut b.debt_day,
                    "PlayerDeposit" => &mut b.deposit,
                    "PlayerDepositDate" => &mut b.deposit_day,
                    "PlayerDepositDay" => &mut b.deposit_days,
                    _ => &mut s.ai.policies[crate::aidata::POLICY_MED],
                };
                let old = *f;
                if let Some(v) = a.first() {
                    *f = i32_of(v);
                }
                Ok(Value::Int(old))
            }
            "PlayerDepositPercent" => {
                let Some(s) = script_player(self.w).and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = (f64::from(s.ai.bank.rate) * 100.0).round_ties_even() as i32;
                if let Some(v) = a.first() {
                    // Процент — целый: дробная часть отбрасывается до деления.
                    s.ai.bank.rate = (f64::from(i32_of(v)) / 100.0) as f32;
                }
                Ok(Value::Int(old))
            }
            "PlayerPlanetaryBattlesCompleted" => Ok(Value::Int(
                script_player(self.w)
                    .and_then(|id| self.w.ships.get(&id))
                    .map_or(0, |s| s.ai.robots.recs.len() as i32),
            )),
            "PlayerQuestsCompleted" => {
                let kind = a.first().map(Value::as_i64);
                Ok(Value::Int(
                    script_player(self.w)
                        .and_then(|id| self.w.ships.get(&id))
                        .map_or(0, |s| {
                            s.ai.old_quests
                                .iter()
                                .filter(|q| {
                                    q.success && kind.is_none_or(|k| i64::from(q.kind) == k)
                                })
                                .count() as i32
                        }),
                ))
            }
            // Наборы снаряжения игрока скриптов: без аргумента — номер
            // выбранного 1…10; с набором — 2 выбран, 1 сохранён, 0 пуст — до действия: 2 — надеть и выбрать, 1 —
            // сохранить текущее снаряжение и выбрать. Правила — свои, не кнопок экрана.
            "PlayerEqSet" => {
                let Some(sid) = script_player(self.w) else {
                    return Some(Ok(Value::Int(0)));
                };
                let Some(n) = a.first() else {
                    let sel = self
                        .w
                        .ships
                        .get(&sid)
                        .map_or(0, |s| i32::from(s.ai.config_sel) + 1);
                    return Some(Ok(Value::Int(sel)));
                };
                let Some(k) = usize::try_from(n.as_i64() - 1).ok().filter(|&k| k < 10) else {
                    return Some(Ok(Value::Int(0)));
                };
                let Some(s) = self.w.ships.get(&sid) else {
                    return Some(Ok(Value::Int(0)));
                };
                let saved =
                    s.ai.configs
                        .get(k)
                        .is_some_and(|(e, r)| e.iter().chain(r).any(|i| *i != 0));
                let was = if usize::from(s.ai.config_sel) == k {
                    2
                } else {
                    i32::from(saved)
                };
                match a.get(1).map(Value::as_i64) {
                    Some(2) => {
                        let _ = self.w.config_script_pick(sid, k);
                    }
                    Some(1) => {
                        if self.w.config_save(sid, k).is_ok()
                            && let Some(s) = self.w.ships.get_mut(&sid)
                        {
                            s.ai.config_sel = k as u8;
                        }
                    }
                    _ => {}
                }
                Ok(Value::Int(was))
            }
            "ShipJump" | "ShipProtectability" => {
                let [s] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 1 аргумент")));
                };
                let Some(s) = Self::obj(s, REF_SHIP).and_then(|id| self.w.ships.get(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                Ok(Value::Int(if name == "ShipJump" {
                    // Только двигатель с бонусами, без бака и топлива; двигателя нет — 0.
                    self.w.engine_jump_range(s).unwrap_or(0) as i32
                } else {
                    let k = crate::ai::power::defense_k_of(self.w, s);
                    ((1.0 - k) * 100.0).round_ties_even() as i32
                }))
            }
            "ShipFind" => {
                let [k] = a else {
                    return Some(Err(format!("Error.Script {name}: ровно 1 аргумент")));
                };
                let k = k.as_i64();
                let star = script_player(self.w)
                    .and_then(|id| self.w.ships.get(&id))
                    .map(|s| s.star);
                // По порядку списка кораблей звезды, как у кандидатов запуска.
                let found = star.and_then(|st| {
                    self.w
                        .ships
                        .values()
                        .filter(|s| s.star == st && i64::from(super::api2_p2::ship_kind(s)) == k)
                        .min_by_key(|s| (s.list_pos, s.id))
                        .map(|s| s.id)
                });
                Ok(Value::Dword(found.map_or(0, |id| REF_SHIP | id)))
            }
            "ShipData" => {
                let Some((s, k)) = self.binding(None) else {
                    return Some(Ok(Value::Dword(0)));
                };
                let cell = &mut self.w.ai.scripts.scripts[s].ships[k].data[0];
                let old = *cell;
                if let Some(v) = a.first() {
                    *cell = v.as_i64() as u32;
                }
                Ok(Value::Dword(old))
            }
            "ShipHealthFactorStatus" => {
                let Ok(n @ 0..=24) = usize::try_from(a.get(1).map_or(-1, Value::as_i64)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let Some(s) = ship(a, 0).and_then(|id| self.w.ships.get_mut(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                if n == 0 {
                    let r = &mut s.ai.health.radiation.0;
                    let old = *r;
                    if let Some(v) = a.get(2)
                        && let Some(n) = super::finite_number(v)
                    {
                        *r = n;
                    }
                    return Some(Ok(Value::Float(old)));
                }
                if s.gear.health.len() < 24 {
                    s.gear.health.resize(24, 0.0);
                }
                let h = &mut s.gear.health[n - 1];
                let old = h.round_ties_even() as i32;
                if let Some(v) = a.get(2)
                    && let Some(n) = super::finite_number(v)
                {
                    *h = n;
                }
                Ok(Value::Int(old))
            }
            "ShipGoodsIllegalOnPlanet" => {
                let [s, g, p] = a else {
                    return Some(Err(few(name)));
                };
                let (Some(s), Some(p)) = (
                    Self::obj(s, REF_SHIP).and_then(|id| self.w.ships.get(&id)),
                    Self::obj(p, REF_PLANET).and_then(|id| self.w.planets.get(&id)),
                ) else {
                    return Some(Ok(Value::Int(0)));
                };
                let Some(g) = idx(Some(g)).filter(|&g| g <= 7) else {
                    return Some(Ok(Value::Int(0)));
                };
                Ok(Value::Int(i32::from(!crate::planetcmd::legal_for(p, g, s))))
            }
            "WeaponTarget" => {
                let Some(id) = a.first().and_then(|v| Self::obj(v, REF_ITEM)) else {
                    return Some(Ok(Value::Dword(0)));
                };
                let set = a.get(1).map(|v| match v {
                    Value::Dword(x) => {
                        let kind = match x & REF_MASK {
                            REF_SHIP => 1,
                            REF_ITEM => 2,
                            REF_ASTEROID => 3,
                            REF_MISSILE => 4,
                            _ => 0,
                        };
                        let id = x & !REF_MASK;
                        if kind == 0 || id == 0 {
                            (0, 0)
                        } else {
                            (kind, id)
                        }
                    }
                    _ => (0, 0),
                });
                let Some(it) = self
                    .w
                    .ships
                    .values_mut()
                    .flat_map(|s| s.gear.equipment.iter_mut())
                    .find(|i| i.id == id && i.installed && crate::shipcmd::is_weapon(i.kind))
                else {
                    return Some(Ok(Value::Dword(0)));
                };
                let (kind, tid) = it.target;
                if let Some(t) = set {
                    it.target = t;
                }
                let r = match kind {
                    1 => REF_SHIP,
                    2 => REF_ITEM,
                    3 => REF_ASTEROID,
                    4 => REF_MISSILE,
                    _ => 0,
                };
                Ok(Value::Dword(if r == 0 || tid == 0 { 0 } else { r | tid }))
            }
            "UseTranclucator" => self.use_drone(a),
            "StarItems" => {
                let Some(st) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_STAR))
                    .and_then(|id| self.w.stars.get(&id))
                else {
                    return Some(Ok(Value::Int(0)));
                };
                Ok(match a.get(1) {
                    None => Value::Int(st.items.len() as i32),
                    Some(n) => idx(Some(n))
                        .and_then(|i| st.items.get(i))
                        .map_or(Value::Dword(0), |it| Value::Dword(REF_ITEM | it.id)),
                })
            }
            "StarNearbyStarsDist" => {
                let [s, n] = a else {
                    return Some(Err(few(name)));
                };
                let Some(st) = Self::obj(s, REF_STAR).and_then(|id| self.w.stars.get(&id)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let mut d: Vec<f64> = self
                    .w
                    .stars
                    .values()
                    .map(|o| (o.x - st.x).hypot(o.y - st.y))
                    .collect();
                d.sort_by(f64::total_cmp);
                Ok(Value::Int(
                    idx(Some(n))
                        .and_then(|i| d.get(i))
                        .map_or(0, |x| x.round_ties_even() as i32),
                ))
            }
            "StarEnemyThreatLevel" => {
                let Some(id) = a.first().and_then(|v| Self::obj(v, REF_STAR)) else {
                    return Some(Ok(Value::Int(0)));
                };
                let pirates = a.get(1).is_some_and(|v| v.as_i64() == 1);
                Ok(Value::Int(self.threat_level(id, pirates)))
            }
            "SetRelationPlanet" => {
                if a.len() != 3 {
                    return Some(Err(format!("Error.Script {name}: ровно 3 аргумента")));
                }
                if let Some(p) = Self::obj(&a[0], REF_PLANET) {
                    let v =
                        super::group_rel::level_value_with(&self.w.rules.balance, a[2].as_i64());
                    self.w
                        .set_relation_planet(self.script, p, a[1].as_i64() as i32, v);
                }
                Ok(Value::Empty)
            }
            "ShowStaticEffect" => {
                if a.len() < 3 {
                    return Some(Err(few(name)));
                }
                self.ui_event(crate::modal::ScriptUi::Effect {
                    name: text(a.first()),
                    x: a[1].as_f64(),
                    y: a[2].as_f64(),
                    scale: a.get(3).map_or(100, |v| v.as_i64() as i32),
                });
                Ok(Value::Empty)
            }
            "RunChildForm" => self.ui_ask(name, a),
            _ => return None,
        })
    }

    /// `UseTranclucator(корабль[, артефакт])`: в гипере — 0; артефакт — указанный или первый несломанный
    /// транклюкатор; в космосе — на расстоянии 100 под углом `Si[0, 360]` от зерна `id дрона · (зерно звезды · день)`,
    /// на планете или в стыковке — туда же, без проверки мест ангара. Корабль пересчитывается, дрон сразу проживает свои
    /// сутки. Итог — дрон.
    fn use_drone(&mut self, a: &[Value]) -> Res {
        use crate::drone::ART_TRANCLUCATOR;
        let Some(sid) = a.first().and_then(|v| Self::obj(v, REF_SHIP)) else {
            return Ok(Value::Dword(0));
        };
        let Some(s) = self.w.ships.get(&sid).filter(|s| !s.hyper) else {
            return Ok(Value::Dword(0));
        };
        let want = a.get(1).and_then(|v| Self::obj(v, REF_ITEM));
        let Some(k) = s.gear.artifacts.iter().position(|i| match want {
            Some(id) => i.id == id && i.kind == ART_TRANCLUCATOR,
            None => i.kind == ART_TRANCLUCATOR && !i.broken,
        }) else {
            return Ok(Value::Dword(0));
        };
        let art = s.gear.artifacts[k].id;
        let open = s.planet.is_none() && s.docked.is_none();
        let done = if open {
            self.w.release_drone(sid, k)
        } else {
            self.w.release_drone_into(sid, k, false)
        };
        if done.is_err() {
            return Ok(Value::Dword(0));
        }
        let Some(did) = self
            .w
            .ships
            .values()
            .find(|d| {
                d.ai.drone
                    .as_ref()
                    .and_then(|i| i.item.as_ref())
                    .is_some_and(|i| i.id == art)
            })
            .map(|d| d.id)
        else {
            return Ok(Value::Dword(0));
        };
        self.w.refresh(sid);
        // В космосе место и первые сутки — те же, что у выпуска игроком: четыре дрона ИИ в игре SRU встали по его
        // формуле угла.
        if !open {
            self.w.drone_first_day(did);
        }
        Ok(Value::Dword(REF_SHIP | did))
    }

    /// Угроза звезде `StarEnemyThreatLevel`: 3 — доминаторы, своя фракция или (с пиратами) пираты; 2 — бой;
    /// 1 — цель Келлера, враг в списке звезды — и летящий к ней в гипере — не на необитаемой планете, или враг во
    /// враждебной звезде, у которого объект приказа — эта звезда (вид приказа любой), либо станция, летящая к ней; иначе 0.
    fn threat_level(&self, id: StarId, pirates: bool) -> i32 {
        let Some(st) = self.w.stars.get(&id) else {
            return 0;
        };
        let pirate_star = |c: u8| pirates && c == SIDE_PIRATES;
        if st.ai.control[0] == SIDE_DOMINATORS || st.ai.faction || pirate_star(st.ai.control[0]) {
            return 3;
        }
        if st.ai.battle {
            return 2;
        }
        if self.w.ai.keller_star == id && id != 0 {
            return 1;
        }
        let enemy = |s: &Ship| {
            matches!(s.ai.standing, ST_DOMINATOR | ST_SPECIAL)
                || (pirates && matches!(s.ai.standing, ST_ACTIVE_PIRATE | ST_MIL_PIRATE))
        };
        let on_empty = |s: &Ship| {
            s.planet
                .and_then(|p| self.w.planets.get(&p))
                .is_some_and(|p| p.owner == crate::econ::OWNER_EMPTY)
        };
        if self
            .w
            .ships
            .values()
            .any(|s| s.star == id && enemy(s) && !on_empty(s))
        {
            return 1;
        }
        let hostile = |z: StarId| {
            self.w.stars.get(&z).is_some_and(|o| {
                o.ai.control[0] == SIDE_DOMINATORS || o.ai.faction || pirate_star(o.ai.control[0])
            })
        };
        let flying = self.w.ships.values().any(|s| {
            // Объект-звезда бывает только у прыжка и телепорта.
            let to_it = (s.order.obj == id
                && matches!(s.order.kind, OrderKind::Jump | OrderKind::Teleport))
                || (s.is_station() && s.ai.station_fly_to.0 == id);
            to_it && s.star != id && enemy(s) && hostile(s.star)
        });
        i32::from(flying)
    }
}
