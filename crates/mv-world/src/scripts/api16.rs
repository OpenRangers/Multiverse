use super::{Host, REF_ITEM, REF_SHIP, REF_STAR};
use crate::model::*;
use mv_script::Value;

type Res = Result<Value, String>;

/// Имена навыков `ShipSkill` по номеру 0…5.
const SKILLS: [&str; 6] = [
    "Accuracy",
    "Mobility",
    "Technical",
    "Trader",
    "Charm",
    "Leadership",
];
/// Бак.
const TANK: u8 = 43;
/// Корпус.
const HULL: u8 = 42;
/// Владелец «пираты».
const OWNER_PIRATES: i32 = 7;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

impl Host<'_> {
    pub(super) fn api16(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "ShipGetBad" => self.ship_get_bad(a),
            "ShipType" => self.ship_type_word(a),
            "ShipSkill" => self.ship_skill(a),
            "ShipFace" => self.ship_face(a),
            "ShipIsPartner" | "ShipInPirateClan" | "ShipFreeSpace" | "ShipRefuel"
            | "ShipInHyperSpace" | "ShipRepairEq" | "ShipInFear" | "ShipSpeed" | "ShipWealth"
            | "PirateType" => self.ship_misc(name, a),
            "ItemSubrace" | "ItemFullName" | "NoDropItem" | "ItemIsBroken" | "ItemOwner" => {
                self.item_misc(name, a)
            }
            "GameDateTxtByTurn" if a.len() == 1 => Ok(Value::Str(self.w.date_text(a[0].as_i64()))),
            "GameDateTxtByTurn" => Err("Error.Script GameDateTxtByTurn: ровно 1 аргумент".into()),
            "StarBattle" => Ok(Value::Int(
                a.first()
                    .and_then(|v| Self::obj(v, REF_STAR))
                    .and_then(|s| self.w.stars.get(&s))
                    .map_or(0, |s| i32::from(s.ai.battle)),
            )),
            "abs" => Ok(match a.first() {
                Some(Value::Int(x)) => Value::Int(x.wrapping_abs()),
                Some(v @ (Value::Dword(_) | Value::Float(_))) => Value::Float(v.as_f64().abs()),
                _ => Value::Empty,
            }),
            _ => return None,
        })
    }

    /// Корабль аргумента `i`: `Ok(None)` — ссылка 0 или не корабль; нет аргумента — «мало аргументов».
    fn ship_opt(&self, a: &[Value], i: usize, name: &str) -> Result<Option<ShipId>, String> {
        let v = a.get(i).ok_or_else(|| few(name))?;
        Ok(Self::obj(v, REF_SHIP).filter(|id| self.w.ships.contains_key(id)))
    }

    /// `ShipType(к[, ключ])`: ссылка 0 — `PlayerBridge` и для двойника игрока тоже;
    /// у корабля есть свой ключ названия типа — он; корабль группы `GroupFem` скрипта `PC_fem_rangers` — `FemRanger`; иначе ключ вида
    /// [`Self::ship_kind_word`]. Запись (второй аргумент — строка): ключ, равный ключу вида, снимает свой ключ, иначе
    /// свой ключ := он. Итог — прежний,
    /// запись — после него.
    fn ship_type_word(&mut self, a: &[Value]) -> Res {
        if let Some(id) = a.first().and_then(|v| Self::obj(v, REF_SHIP))
            && self.w.bridges.values().any(|b| b.station.id == id)
        {
            return Ok(Value::Str("PlayerBridge".into()));
        }
        let Some(sid) = self.ship_opt(a, 0, "ShipType")? else {
            return if a.len() > 1 {
                Err("Error.Script ShipType: запись в пустой корабль".into())
            } else {
                Ok(Value::Str("PlayerBridge".into()))
            };
        };
        let kind = self.ship_kind_word(sid);
        let res = self.ship_type_now(sid, kind);
        if let Some(Value::Str(key)) = a.get(1)
            && let Some(s) = self.w.ships.get_mut(&sid)
        {
            s.ai.type_key = if key == kind {
                String::new()
            } else {
                key.clone()
            };
        }
        Ok(Value::Str(res))
    }

    /// Нынешний итог `ShipType` корабля `sid` с ключом вида `kind`: свой ключ, `FemRanger` или ключ вида.
    pub(super) fn ship_type_now(&self, sid: ShipId, kind: &str) -> String {
        let own = &self.w.ships[&sid].ai.type_key;
        if !own.is_empty() {
            return own.clone();
        }
        let fem = self.w.ai.scripts.scripts.iter().any(|r| {
            r.file == "Script.PC_fem_rangers"
                && r.ships.iter().any(|x| {
                    x.ship == sid
                        && self
                            .w
                            .script_code
                            .get(&r.file)
                            .and_then(|c| c.file.groups.get(usize::try_from(x.group).ok()?))
                            .is_some_and(|g| g.name == "GroupFem")
                })
        });
        if fem { "FemRanger" } else { kind }.to_string()
    }

    /// Ключ вида корабля для `ShipType`: `Kling`, `Ranger` (и игрок), транспорт по подвиду `Transport` / `Liner` /
    /// `Diplomat`, `Pirate`, `Warrior` (и флагман), `Tranclucator`, станции — `RC`, `PB`, `WB`, `SB`, `BK`, `MC`, `CB`,
    /// `UB`.
    pub(super) fn ship_kind_word(&self, sid: ShipId) -> &'static str {
        let s = &self.w.ships[&sid];
        if s.is_station() {
            return self.w.station_kind(sid);
        }
        match s.look.label {
            0 => "Kling",
            1 => "Ranger",
            2 => match s.ai.sub_kind {
                1 => "Liner",
                2 => "Diplomat",
                _ => "Transport",
            },
            3 => "Pirate",
            4 => "Warrior",
            5 => "Tranclucator",
            _ if s.human => "Ranger",
            _ => "",
        }
    }

    /// `ShipGetBad(к)`: враг корабля — ссылка или 0; ссылка 0 — итог не ставится.
    fn ship_get_bad(&mut self, a: &[Value]) -> Res {
        let Some(sid) = self.ship_opt(a, 0, "ShipGetBad")? else {
            return Ok(Value::Empty);
        };
        let e = self.w.ships[&sid].ai.enemy;
        Ok(Value::Dword(if e != 0 && self.w.ships.contains_key(&e) {
            REF_SHIP | e
        } else {
            0
        }))
    }

    /// Портрет капитана. Выбор без тяг, как в разговоре.
    fn ship_face(&mut self, a: &[Value]) -> Res {
        let Some(id) = self.ship_opt(a, 0, "ShipFace")? else {
            return Ok(Value::Empty);
        };
        let old = self.w.ships[&id].ai.face;
        let keyword = match a.get(1) {
            None => return Ok(Value::Int(old)),
            Some(Value::Str(k)) => k.as_str(),
            Some(v) => {
                self.w.ships.get_mut(&id).expect("проверено").ai.face = mv_script::run::to_int(v);
                return Ok(Value::Int(old));
            }
        };
        match keyword {
            "New" => self.w.ships.get_mut(&id).expect("проверено").ai.face = -1,
            "Init" | "Path" => {}
            _ => return Err(format!("Error.Script ShipFace unknown keyword - {keyword}")),
        }
        let player = super::script_player(self.w).unwrap_or_default();
        self.w.pick_face(id, player);
        let s = &self.w.ships[&id];
        if keyword != "Path" {
            return Ok(Value::Int(s.ai.face));
        }
        // Когда лицо выбирается прямо сейчас, путь берётся по расе. При следующем
        // запросе возможна своя картинка состояния скрипта.
        if old < 0
            && s.ai.face >= 0
            && let Some(race) = crate::cmd::RACES.get(s.race as usize)
        {
            return Ok(Value::Str(format!("Bm.Captain.2{race}{}", s.ai.face)));
        }
        Ok(Value::Str(self.w.captain_key(s)))
    }

    /// `ShipSkill(к, навык[, знач])`: навык 0…5 или имя (`…Cur` — эффективный); запись — в
    /// базовый, 0…6; итог — прежнее значение.
    fn ship_skill(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err(few("ShipSkill"));
        }
        let Some(sid) = self.ship_opt(a, 0, "ShipSkill")? else {
            return Ok(Value::Empty);
        };
        let (i, cur) = match &a[1] {
            Value::Str(n) => {
                let (base, cur) = match n.strip_suffix("Cur") {
                    Some(b) => (b, true),
                    None => (n.as_str(), false),
                };
                let i = SKILLS
                    .iter()
                    .position(|s| *s == base)
                    .ok_or_else(|| format!("ShipSkill: нет навыка {n}"))?;
                (i, cur)
            }
            v => (
                usize::try_from(v.as_i64())
                    .ok()
                    .filter(|i| *i < 6)
                    .ok_or_else(|| format!("ShipSkill: навык {} вне 0…5", v.as_i64()))?,
                false,
            ),
        };
        let s = &self.w.ships[&sid];
        let old = if cur {
            crate::ai::buy::skill_of(self.w, s, i)
        } else {
            i32::from(s.ai.skills[i])
        };
        if let Some(v) = a.get(2) {
            self.w.ships.get_mut(&sid).expect("проверено").ai.skills[i] =
                v.as_i64().clamp(0, 6) as u8;
        }
        Ok(Value::Int(old))
    }

    fn ship_misc(&mut self, name: &str, a: &[Value]) -> Res {
        let exact = matches!(name, "ShipFreeSpace" | "ShipSpeed" | "ShipWealth");
        if exact && a.len() != 1 {
            return Err(format!("Error.Script {name}: ровно 1 аргумент"));
        }
        let Some(sid) = self.ship_opt(a, 0, name)? else {
            return Ok(Value::Empty);
        };
        let flag = a.get(1).is_some_and(Value::truthy);
        let w = &mut *self.w;
        Ok(match name {
            "ShipIsPartner" => {
                let s = &w.ships[&sid];
                if flag {
                    Value::Int(s.ai.partner_days.min(i32::MAX as u32) as i32)
                } else {
                    let p = s.ai.partner;
                    Value::Dword(if p != 0 && w.ships.contains_key(&p) {
                        REF_SHIP | p
                    } else {
                        0
                    })
                }
            }
            // У игрока — признак «настоящий член клана»,
            // у прочих — владелец пираты.
            "ShipInPirateClan" => {
                let s = &w.ships[&sid];
                Value::Dword(u32::from(if s.human || s.player.is_some() {
                    s.ai.true_clan
                } else {
                    s.owner == OWNER_PIRATES
                }))
            }
            // Запомненное последним пересчётом.
            "ShipFreeSpace" => Value::Int(crate::ai::items::noted_space(&w.ships[&sid])),
            "ShipRefuel" => {
                if let Some(t) = w.ships.get_mut(&sid).and_then(|s| {
                    s.gear
                        .equipment
                        .iter_mut()
                        .find(|i| i.installed && i.kind == TANK)
                }) {
                    t.fuel = u32::from(t.cap);
                }
                Value::Empty
            }
            "ShipInHyperSpace" => {
                let mut s = &w.ships[&sid];
                if flag {
                    let mut hops = 0;
                    while let Some(d) = s.docked.and_then(|d| w.ships.get(&d)) {
                        s = d;
                        hops += 1;
                        if hops > 8 {
                            break;
                        }
                    }
                }
                Value::Int(i32::from(s.hyper))
            }
            "ShipRepairEq" => {
                if let Some(s) = w.ships.get_mut(&sid) {
                    let gear = &mut *s.gear;
                    for it in gear
                        .equipment
                        .iter_mut()
                        .filter(|i| i.installed && i.kind != HULL)
                        .chain(gear.artifacts.iter_mut().filter(|i| i.installed))
                    {
                        it.broken = false;
                        it.condition = 100.0;
                    }
                }
                Value::Empty
            }
            // Признак последнего пересчёта корабля, а не новый счёт; после загрузки сейва — 0.
            "ShipInFear" => Value::Int(i32::from(w.ships[&sid].ai.in_fear)),
            "ShipSpeed" => Value::Int(w.ships[&sid].speed as i32),
            // Запомненное богатство, а не сглаженное.
            "ShipWealth" => Value::Int(w.ship_measures(&w.ships[&sid]).wealth),
            _ => {
                let s = &w.ships[&sid];
                Value::Int(if s.look.label == crate::ai::view::LABEL_PIRATE {
                    i32::from(s.look.pirate_kind)
                } else {
                    0
                })
            }
        })
    }

    /// Предмет первого аргумента: `ItemSubrace` (серия доминаторов, запись), `ItemFullName`, `NoDropItem`
    /// (запись), `ItemIsBroken`, `ItemOwner` (запись); не предмет — 0 (имя — пусто).
    fn item_misc(&mut self, name: &str, a: &[Value]) -> Res {
        let Some(v) = a.first() else {
            return Err(few(name));
        };
        let new = a.get(1).map(Value::as_i64);
        // Владелец и серия — без знака.
        let number = |x: i32| match name {
            "ItemOwner" | "ItemSubrace" => Value::Dword(x as u32),
            _ => Value::Int(x),
        };
        let Some(id) = Self::obj(v, REF_ITEM) else {
            return Ok(if name == "ItemFullName" {
                Value::Str(String::new())
            } else {
                number(0)
            });
        };
        if name == "ItemFullName" {
            let it = self.item_mut(id).map(|i| i.clone());
            return Ok(Value::Str(
                it.map(|i| self.w.item_name(&i)).unwrap_or_default(),
            ));
        }
        let Some(it) = self.item_mut(id) else {
            return Ok(number(0));
        };
        Ok(number(match name {
            "ItemSubrace" => {
                let old = i32::from(it.dom_series);
                if let Some(n) = new {
                    it.dom_series = n.clamp(0, 2) as u8;
                }
                old
            }
            "NoDropItem" => {
                let old = i32::from(it.drop_ban());
                if let Some(n) = new {
                    it.set_drop_ban(n as u8);
                }
                old
            }
            "ItemIsBroken" => i32::from(it.broken),
            _ => {
                let old = i32::from(it.owner);
                if let Some(n) = new {
                    it.owner = n.clamp(0, 255) as u8;
                }
                old
            }
        }))
    }
}
