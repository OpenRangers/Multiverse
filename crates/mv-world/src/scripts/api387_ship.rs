//! Функции скриптов «корабль и игрок»: `ShipCanUseEq`, `DeleteEquipment`,
//! `GiveReward`, `AddJournalRecord`, `MsgAdd`, `FirstGiveMoney`, `SeriesCount`,
//! `BlinkingWarning`. Тяг генераторов нет ни у одной.
//!
//! В партии журнал, сообщение и мигание — у игрока скриптов ([`script_player`]).

use super::{Host, REF_SHIP, script_player};
use crate::model::*;
use crate::speed::HULL;
use mv_script::Value;

type Res = Result<Value, String>;

/// Виды наград 0…5 — `Reward.<n>.Type`.
pub(super) const REWARD_KINDS: [&str; 6] = [
    "ForLiberationSystem",
    "ForAccomplishment",
    "ForSecretMission",
    "ForCowardice",
    "ForPerfidy",
    "ForPlanetBattle",
];

fn text(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        v => v.as_i64().to_string(),
    }
}

impl Host<'_> {
    /// `None` — вызов не отсюда.
    pub(super) fn api387_ship(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        // Наименьшее и наибольшее число аргументов и имя в исключении.
        let (min, max, error) = match name {
            "ShipCanUseEq" => (2, usize::MAX, name),
            "DeleteEquipment" => (2, 2, "SF_DeleteEquipment"),
            "GiveReward" => (3, usize::MAX, "SF_GiveReward"),
            "AddJournalRecord" => (1, usize::MAX, name),
            // Так исключение названо в игре.
            "MsgAdd" => (2, 2, "NewsAdd"),
            "FirstGiveMoney" | "SeriesCount" => (0, usize::MAX, name),
            "BlinkingWarning" => (1, 1, name),
            _ => return None,
        };
        if !(min..=max).contains(&a.len()) {
            return Some(Err(format!("Error.Script {error}")));
        }
        Some(match name {
            "ShipCanUseEq" => Ok(self.ship_can_use(a)),
            "DeleteEquipment" => self.delete_equipment(a),
            "GiveReward" => self.give_reward(a),
            "AddJournalRecord" => Ok(self.add_journal(a)),
            "MsgAdd" => Ok(self.msg_add(a)),
            "FirstGiveMoney" => Ok(self.first_give_money()),
            "SeriesCount" => Ok(Value::Int(self.w.rules.shop.hull_series.len() as i32)),
            _ => {
                let money = match &a[0] {
                    Value::Str(k) if k == "Money" => true,
                    Value::Str(k) if k == "Space" => false,
                    _ => return Some(Ok(Value::Empty)),
                };
                self.ui_event(crate::modal::ScriptUi::Blink { money });
                Ok(Value::Empty)
            }
        })
    }

    /// `ShipCanUseEq(корабль, предмет)`: 1 — знание техники корабля позволяет пользоваться снаряжением; поломка,
    /// место и надет ли предмет не смотрятся. Предмет — любой, кроме товара, или запись предмета скрипта;
    /// товар или 0 — 0.
    fn ship_can_use(&mut self, a: &[Value]) -> Value {
        let it = self
            .item_of3(a.get(1))
            .and_then(|id| self.item_mut(id))
            .filter(|i| i.kind > 7)
            .cloned();
        let ship = Self::obj(&a[0], REF_SHIP).and_then(|id| self.w.ships.get(&id));
        let yes = ship
            .zip(it)
            .is_some_and(|(s, it)| self.w.usable_by_tech(s, &it));
        Value::Int(i32::from(yes))
    }

    fn delete_equipment(&mut self, a: &[Value]) -> Res {
        let sid = Self::obj(&a[0], REF_SHIP)
            .filter(|id| self.w.ships.contains_key(id))
            .ok_or("Error.Script SF_DeleteEquipment: обращение к пустому")?;
        let kind = a[1].as_i64() as u8;
        let bound: Vec<u32> = (self.w.ai.scripts.scripts.iter())
            .flat_map(|r| r.items.iter().map(|i| i.id))
            .collect();
        let gone: Vec<GearItem> = (self.w.ships[&sid].gear.equipment.iter())
            .filter(|i| i.kind == kind && kind != HULL && !bound.contains(&i.id))
            .cloned()
            .collect();
        for it in gone {
            if let Some(s) = self.w.ships.get_mut(&sid) {
                s.gear.equipment.retain(|i| i.id != it.id);
            }
            self.w.destroyed_gear(&it);
        }
        self.w.refresh_without_slots(sid);
        Ok(Value::Empty)
    }

    /// `GiveReward(корабль, раса, вид)`: выбрать награду вида `вид` (0…5) и дать её; итог — номер. Не «обычный»
    /// корабль или нет кандидатов — исключение.
    fn give_reward(&mut self, a: &[Value]) -> Res {
        let sid = Self::obj(&a[0], REF_SHIP)
            .filter(|id| self.w.ships.get(id).is_some_and(super::api17::ordinary))
            .ok_or("Error.Script SF_GiveReward: не обычный корабль")?;
        let kind = usize::try_from(a[2].as_i64())
            .ok()
            .and_then(|k| REWARD_KINDS.get(k));
        let n = kind
            .and_then(|k| self.w.choose_reward(sid, a[1].as_i64() as u8, &[k]))
            .ok_or("Error RewardNumber=255")?;
        self.w.add_reward(sid, n);
        Ok(Value::Int(i32::from(n)))
    }

    /// `AddJournalRecord(текст[, день])`: без дня — сегодняшним в конец журнала; с днём — после последней записи
    /// с днём не больше, нет такой — в начало. Записей и знаков в записи — не больше наших пределов
    /// ([`crate::journal::trim_records`]): лишней уходит самая старая.
    fn add_journal(&mut self, a: &[Value]) -> Value {
        let today = self.w.day as i32;
        if let Some(s) = script_player(self.w).and_then(|id| self.w.ships.get_mut(&id)) {
            let journal = &mut s.ai.journal;
            let text = text(&a[0]);
            match a.get(1).map(|d| d.as_i64() as i32) {
                None => journal.push((today, text)),
                Some(day) => {
                    let at = journal
                        .iter()
                        .rposition(|r| r.0 <= day)
                        .map_or(0, |i| i + 1);
                    journal.insert(at, (day, text));
                }
            }
            crate::journal::trim_records(journal);
        }
        Value::Empty
    }

    /// `MsgAdd(текст, группа)`: сообщение игроку вида 1 о первом корабле группы, если тот в звезде игрока вне
    /// гипера; такой же текст уже есть — меняется только корабль 1. Итог — 1, иначе 0.
    fn msg_add(&mut self, a: &[Value]) -> Value {
        let g = a[1].as_i64() as i32;
        let first = self
            .rec()
            .and_then(|r| r.ships.iter().find(|s| s.group == g))
            .map(|s| s.ship);
        let me = script_player(self.w).and_then(|id| self.w.ships.get(&id));
        let (Some(id), Some(me)) = (first, me) else {
            return Value::Int(0);
        };
        let here = !me.hyper && self.w.ships.get(&id).is_some_and(|s| s.star == me.star);
        let me = me.id;
        if !here {
            return Value::Int(0);
        }
        let (day, text) = (self.w.day as i32, text(&a[0]));
        if let Some(i) = self.w.upsert_message(me, "", 1, day, text)
            && let Some(m) = (self.w.ships.get_mut(&me)).and_then(|s| s.ai.messages.get_mut(i))
        {
            m.ships[0] = id;
        }
        Value::Int(1)
    }

    /// `FirstGiveMoney()`: `Round(300 · к_арк)` по уровню сложности «торговля».
    fn first_give_money(&self) -> Value {
        let level = self.w.ai.difficulty[1];
        let money = self.w.rules.balance.script_events.first_money
            * self.w.rules.balance.difficulty.arcade(level);
        Value::Int(crate::econ::rd(money))
    }
}
