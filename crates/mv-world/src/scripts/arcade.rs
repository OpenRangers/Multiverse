//! Заказ боя аркады скриптом: `StartAB`, `CreateABShip`, `ConvertToABShip`,
//! `ABShipModifiers`. Очередь заказов — `ai.ab` (`crate::arcade`); бой открывает сервер, итог — `World::arcade_result`.

use super::*;
use crate::arcade::{AbOrder, AbShip, MODIFIERS};

/// Ссылка на корабль заказа (номер в наборе собирающего скрипта).
pub const REF_ABSHIP: u32 = 0x7000_0000;

impl Host<'_> {
    /// Набор кораблей заказа этого скрипта: собирал другой — набор очищается.
    fn ab_building(&mut self) -> &mut Vec<AbShip> {
        let me = self.script;
        let b = &mut self.w.ai.ab.building;
        if b.as_ref().is_none_or(|(s, _)| *s != me) {
            *b = Some((me, Vec::new()));
        }
        &mut b.as_mut().expect("набор").1
    }

    /// Необязательные аргументы `[команда, %прочности, %урона, метка, награда]` с места `from`.
    fn ab_options(a: &[Value], from: usize, mut s: AbShip) -> AbShip {
        if let Some(v) = a.get(from) {
            s.team = v.as_i64() as i32;
        }
        if let Some(v) = a.get(from + 1) {
            s.hp_pct = v.as_i64() as i32;
        }
        if let Some(v) = a.get(from + 2) {
            s.dmg_pct = v.as_i64() as i32;
        }
        if let Some(v) = a.get(from + 3) {
            s.label = text_of(v);
        }
        match a.get(from + 4) {
            Some(Value::Dword(x)) => s.reward = Some(*x),
            Some(v) if v.as_i64() == -1 => s.random = true,
            Some(v) if v.as_i64() != 0 => s.reward = Some(v.as_i64() as u32),
            _ => {}
        }
        s
    }

    /// Функции заказа боя; `None` — не они.
    pub(super) fn arcade_api(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        Some(match name {
            // Запрет прыжков игрока: итог — признак до изменения; с аргументом — признак := v ≠ 0.
            "NoJump" => {
                let v = a.first().map(|v| v.as_i64() != 0);
                Value::Int(i32::from(self.w.script_no_jump(v)))
            }
            "StartAB" if a.is_empty() => Value::Int(self.w.ai.ab.orders.len() as i32),
            "StartAB" => {
                let map = text_of(&a[0]);
                let bg = match a.get(1) {
                    Some(Value::Str(s)) => s.clone(),
                    Some(v) => format!("Bm.FormAB2.2bg{}", v.as_i64()),
                    None => String::new(),
                };
                let me = self.script;
                let ships = match self.w.ai.ab.building.take() {
                    Some((s, ships)) if s == me => ships,
                    _ => Vec::new(),
                };
                self.w.ai.ab.orders.push(AbOrder {
                    owner: super::script_player(self.w),
                    script: me,
                    map,
                    bg,
                    ships,
                    hole: None,
                });
                self.w.set_ab_status(me, 1);
                Value::Int(1)
            }
            // Планетарный бой по заказу скрипта: `GRobotStatus` := 1, итог — сервер.
            "StartRobots" if a.len() >= 5 => {
                let me = self.script;
                let owner = crate::scripts::script_player(self.w)?;
                self.w.robot_calls.push(crate::robots::RobotCall {
                    owner,
                    entry: crate::robots::RobotEntry::Script {
                        script: me,
                        mark: self.w.removed_scripts.len(),
                        map: text_of(&a[0]),
                        start: text_of(&a[1]),
                        win: text_of(&a[2]),
                        loss: text_of(&a[3]),
                        place: text_of(&a[4]),
                        digits: a.get(5).map_or_else(|| "621".into(), text_of),
                    },
                });
                self.w.set_script_status(me, "GRobotStatus", 1);
                Value::Int(1)
            }
            "CreateABShip" => {
                let s = Self::ab_options(
                    a,
                    1,
                    AbShip {
                        image: a.first().map(text_of).unwrap_or_default(),
                        ..AbShip::default()
                    },
                );
                let list = self.ab_building();
                list.push(s);
                Value::Dword(REF_ABSHIP | (list.len() as u32 - 1))
            }
            "ConvertToABShip" => {
                let id = a.first().and_then(|v| Self::obj(v, REF_SHIP))?;
                let image = self.w.ships.get(&id).map(|s| s.graph.clone())?;
                self.w.normalize_places(id);
                let copy = self.w.arcade_ship(id);
                let s = Self::ab_options(
                    a,
                    1,
                    AbShip {
                        image,
                        game_ship: Some(id),
                        copy,
                        ..AbShip::default()
                    },
                );
                let list = self.ab_building();
                list.push(s);
                Value::Dword(REF_ABSHIP | (list.len() as u32 - 1))
            }
            "ABShipModifiers" => {
                let k = MODIFIERS.iter().position(|m| {
                    m.eq_ignore_ascii_case(&a.get(1).map(text_of).unwrap_or_default())
                })?;
                let set = a.get(2).map(|v| v.as_i64() as i32);
                let me = self.script;
                let player = crate::scripts::script_player(self.w);
                let mods = match a.first() {
                    Some(v) if Self::obj(v, REF_ABSHIP).is_some() => {
                        let i = Self::obj(v, REF_ABSHIP)? as usize;
                        match self.w.ai.ab.building.as_mut() {
                            Some((s, list)) if *s == me => &mut list.get_mut(i)?.mods,
                            _ => return Some(Value::Int(0)),
                        }
                    }
                    Some(v) if Self::obj(v, REF_SHIP).is_some_and(|id| Some(id) == player) => {
                        let Some(mods) = self.w.ai.ab.player_mods.get_mut(&player?) else {
                            return Some(Value::Int(0));
                        };
                        mods
                    }
                    _ => return Some(Value::Int(0)),
                };
                let old = mods[k];
                if let Some(v) = set {
                    mods[k] = v;
                }
                Value::Int(old)
            }
            _ => return None,
        })
    }
}

impl Host<'_> {
    /// Конец игры скриптом: `EndGame(n)` — причина `n` (финалы сюжета 5…18);
    /// `CustomWin(текст [, картинка])` / `CustomLose(…)` — причина 0 со своим текстом. Итог — пусто.
    pub(super) fn end_api(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        let custom = |win: bool| crate::aidata::CustomEnd {
            win,
            text: a.first().map(text_of).unwrap_or_default(),
            pic: a.get(1).map(text_of).unwrap_or_default(),
        };
        match name {
            "EndGame" => {
                let n = a.first().map_or(0, Value::as_i64) as i32;
                self.w.end_game(n, None);
            }
            "CustomWin" => self.w.end_game(0, Some(custom(true))),
            "CustomLose" => self.w.end_game(0, Some(custom(false))),
            _ => return None,
        }
        Some(Value::Empty)
    }
}

fn text_of(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        v => v.as_i64().to_string(),
    }
}
