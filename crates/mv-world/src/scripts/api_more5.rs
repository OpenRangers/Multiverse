//! Функции стока, восьмая партия: предметы-награды заданий (`CreateArt`,
//! `CreateMM`), привязки предметов к скрипту (`LinkItemToScript`, `ReleaseItemFromScript`, `ItemInScript`), артефакт с
//! корабля (`GetArtFromShip`), пересчёт корабля (`ShipCalcParam`), дни боссов (`TerronWeaponLock`, `TerronGrowLock`,
//! `TerronLandingLock`, `TerronToStar`, `KellerLeave`, `KellerNewResearch`, `BlazerLanding`,
//! `BlazerSelfDestruction`), достижения и `IsFilm`.
//!
//! Предмет вне корабля лежит в [`AiWorld::script_items`](crate::aidata::AiWorld), как у `CreateEquipment`. Привязка —
//! запись `ScriptItemRec` скрипта: именованная (из файла скрипта, ссылка `REF_SITEM`) или безымянная (её заводит
//! `LinkItemToScript` без привязки).

use super::tutorial::REF_SITEM;
use super::{Host, REF_ITEM, REF_MASK, REF_PLANET, REF_SHIP, REF_STAR};
use mv_script::Value;
use mv_script::state::ScriptItemRec;

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

/// Номер дня боссов по имени функции, которая ставит его сегодняшним днём.
fn boss_day_index(name: &str) -> Option<usize> {
    Some(match name {
        "TerronWeaponLock" => 0,
        "TerronGrowLock" => 1,
        "TerronLandingLock" => 2,
        "TerronToStar" => 3,
        "KellerLeave" => 4,
        "BlazerSelfDestruction" => 7,
        _ => return None,
    })
}

impl Host<'_> {
    pub(super) fn api_more5(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        if let Some(i) = boss_day_index(name) {
            let day = i64::from(self.w.day);
            self.boss_turn_set(i, day);
            return Some(Ok(Value::Empty));
        }
        Some(match name {
            // Признак «добить» Келлера: аргументов не смотрит, проверок нет.
            "KellerKill" => {
                self.w.ai.keller_kill = true;
                Ok(Value::Empty)
            }
            "CreateArt" => {
                let kind = a.first().map_or(0, Value::as_i64);
                if !(10..=41).contains(&kind) {
                    self.log(format!("CreateArt: вид {kind} не артефакт — 0"));
                    return Some(Ok(Value::Dword(0)));
                }
                let owner = a.get(1).map_or(6, |v| v.as_i64().clamp(0, 7)) as u8;
                let it = self.w.artifact(kind as u8, owner, None);
                let id = it.id;
                self.w.ai.script_items.insert(id, it);
                Ok(Value::Dword(REF_ITEM | id))
            }
            "CreateMM" => {
                let Some(n) = a.first().map(Value::as_i64) else {
                    return Some(Err(few(name)));
                };
                let count = self.w.rules.shop.modules.len();
                let Some(pos) = usize::try_from(n).ok().filter(|p| *p < count) else {
                    return Some(Err(format!(
                        "CreateMM: шаблон {n} вне 0…{}",
                        count as i64 - 1
                    )));
                };
                let it = self.w.module_item(pos, 6);
                let id = it.id;
                self.w.ai.script_items.insert(id, it);
                Ok(Value::Dword(REF_ITEM | id))
            }
            "LinkItemToScript" => self.link_item(a),
            "ReleaseItemFromScript" => {
                let item = self.item_or_record(a.first()).ok_or_else(|| few(name));
                match item {
                    Ok(item) => {
                        if self.unlink_item(item) {
                            Ok(Value::Empty)
                        } else {
                            Err(format!("{name}: обращение к пустому"))
                        }
                    }
                    Err(e) => Err(e),
                }
            }
            "ItemInScript" => {
                let item = self.item_or_record(a.first()).unwrap_or(0);
                let rec = self
                    .w
                    .ai
                    .scripts
                    .scripts
                    .iter()
                    .flat_map(|r| r.items.iter())
                    .find(|r| item != 0 && r.id == item);
                Ok(Value::Int(match rec {
                    None => 0,
                    Some(r) if r.name.is_empty() => 2,
                    Some(_) => 1,
                }))
            }
            "GetArtFromShip" => self.art_from_ship(a),
            "ShipCalcParam" => {
                if let Some(sid) = a
                    .first()
                    .and_then(|v| Self::obj(v, REF_SHIP))
                    .filter(|id| self.w.ships.contains_key(id))
                {
                    self.w.refresh(sid);
                }
                Ok(Value::Empty)
            }
            "KellerNewResearch" => {
                let star = a.first().map_or(0, |v| match v {
                    Value::Dword(x) if x & REF_MASK == REF_STAR => x & !REF_MASK,
                    v => v.as_i64().max(0) as u32,
                });
                self.boss_turn_set(5, i64::from(star));
                Ok(Value::Empty)
            }
            "BlazerLanding" => {
                if a.len() != 1 {
                    return Some(Err("Error.Script BlazerLanding: ровно 1 аргумент".into()));
                }
                let planet = match &a[0] {
                    Value::Dword(x) if x & REF_MASK == REF_PLANET => x & !REF_MASK,
                    v => v.as_i64().max(0) as u32,
                };
                self.boss_turn_set(6, i64::from(planet));
                let blazer = self.w.ai.bosses[0];
                // Живой Блазер — пересчёт положения.
                let standing = self
                    .w
                    .ships
                    .get(&blazer)
                    .and_then(|s| self.w.standing_of(s));
                if let Some(s) = self.w.ships.get_mut(&blazer) {
                    if let Some(v) = standing {
                        s.ai.standing = v;
                    }
                    s.ai.enemy = 0;
                    for it in &mut s.gear.equipment {
                        it.target = (0, 0);
                    }
                }
                Ok(Value::Empty)
            }
            "GetAchievementHULL"
            | "GetAchievementCOALLITION"
            | "GetAchievementPIRATEWIN"
            | "GetAchievementGIRLSHIRE"
            | "GetAchievementGIRLSQUEST"
            | "GetAchievementSHU" => {
                self.w.ach_world(&name["GetAchievement".len()..]);
                Ok(Value::Empty)
            }
            "IsFilm" => Ok(Value::Int(i32::from(self.w.ui_film))),
            _ => return None,
        })
    }

    /// Поле `i` дней боссов := `v`.
    fn boss_turn_set(&mut self, i: usize, v: i64) {
        let t = &mut self.w.ai.boss_turns;
        if t.len() < 14 {
            t.resize(14, 0);
        }
        t[i] = v;
    }

    /// Снять привязку предмета `item` во всех скриптах; `false` — привязки не было.
    fn unlink_item(&mut self, item: u32) -> bool {
        let mut found = false;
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
            found = true;
        }
        found
    }

    /// `LinkItemToScript(предмет[, привязка])`: старая привязка предмета снимается; с привязкой — эта (своего
    /// скрипта), без — первая безымянная пустая привязка текущего скрипта или новая («можно продать» — да, код действия
    /// стирается). Вне скрипта без привязки — ошибка кода.
    fn link_item(&mut self, a: &[Value]) -> Res {
        let name = "LinkItemToScript";
        let item = a
            .first()
            .and_then(|v| Self::obj(v, REF_ITEM))
            .ok_or_else(|| few(name))?;
        let slot = a.get(1).and_then(|v| Self::obj(v, REF_SITEM));
        if slot.is_none() && self.rec().is_none() {
            return Err(format!("{name}: вне скрипта без привязки"));
        }
        self.unlink_item(item);
        let Some(rec) = self.w.ai.scripts.scripts.get_mut(self.script) else {
            return Ok(Value::Empty);
        };
        let r = match slot {
            Some(k) => rec.items.get_mut(k as usize),
            None => {
                let free = rec
                    .items
                    .iter()
                    .position(|r| r.name.is_empty() && r.id == 0);
                let k = match free {
                    Some(k) => k,
                    None => {
                        rec.items.push(ScriptItemRec::default());
                        rec.items.len() - 1
                    }
                };
                // Код применения, числа и строки у взятой повторно остаются от прежнего предмета.
                let r = &mut rec.items[k];
                r.sellable = true;
                r.action_text.clear();
                Some(r)
            }
        };
        if let Some(r) = r {
            r.id = item;
        }
        Ok(Value::Empty)
    }

    /// `GetArtFromShip(к, арт)`: `арт` — ссылка или номер в списке артефактов; нашёлся — снимается и убирается
    /// из списка (лежит вне корабля), итог — он; иначе 0. Событие 45 — всегда, пока он ещё в списке. Показатели корабля прежние.
    fn art_from_ship(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err(few("GetArtFromShip"));
        }
        let ship = Self::obj(&a[0], REF_SHIP).unwrap_or(0);
        let Some(s) = self.w.ships.get_mut(&ship) else {
            return Ok(Value::Dword(0));
        };
        let pos = match &a[1] {
            Value::Dword(x) if x & REF_MASK == REF_ITEM => {
                let id = x & !REF_MASK;
                s.gear.artifacts.iter().position(|i| i.id == id)
            }
            v => usize::try_from(v.as_i64())
                .ok()
                .filter(|i| *i < s.gear.artifacts.len()),
        };
        let Some(pos) = pos else {
            return Ok(Value::Dword(0));
        };
        let it = &mut s.gear.artifacts[pos];
        it.installed = false;
        let off = it.clone();
        self.w.equip_event(&off, false);
        let id = off.id;
        self.take_out(ship, id);
        Ok(Value::Dword(REF_ITEM | id))
    }
}
