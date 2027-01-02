//! Функции стока, девятая партия: шаблоны микромодулей
//! (`FindBonusByNameInCfg`, `FindBonusByCustomTag`, `BuildListOfMMByPriority`), снаряжение с особым модулем
//! (`CreateEquipmentWithSpecial`), узлы рейнджера (`RangerBaseNodes`), программы игрока (`SetProgramm`), запуски шаблона
//! (`GCntRun`), отладочный вывод (`SFT`) и описание модуля (`BonusText`).
//!
//! Номер шаблона микромодуля — с 0, место в таблице шаблонов; в предмете хранится номер + 1.
//!
//! `CreateEquipmentWithSpecial` читает имена и классы урона в `Equipments`; пусто или `Any` — виды 42…68. Для своего орудия 68 нужен шаблон, а `CreateEquipment` его не создаёт.
//! `BonusText` читает `SeparatedNumbers`; формат поля цвета текста шаблона требует уточнения.

use super::{Host, REF_ITEM, REF_SHIP, script_player};
use crate::ai::view::LABEL_RANGER;
use crate::combat_events::mark;
use crate::stock_guns::StockGuns;
use mv_script::Value;
use mv_script::host::ScriptHost;
use mv_script::value::Var;

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

/// CRC-32 (IEEE, как в zlib) — сумма имени блока шаблона в UTF-16 (`MicroModule::hash`).
fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// Сумма имени блока `MicroModuls.<имя>`, как у загрузчика данных.
pub(crate) fn module_block_hash(name: &str) -> u32 {
    let utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    crc32(&utf16)
}

/// Виды снаряжения из `Equipments` шаблона (по возрастанию, без повторов).
fn template_kinds(guns: &StockGuns, list: &[String]) -> Vec<u8> {
    // Пусто или `Any` — виды 42…68, со «своим орудием» 68.
    if list.is_empty() || list.iter().any(|t| t == "Any") {
        return (42..=68).collect();
    }
    let class = |c: u32| -> Vec<u8> { (50..=67).filter(|&k| guns.marks(k) & c != 0).collect() };
    let mut out: Vec<u8> = list
        .iter()
        .flat_map(|t| match t.as_str() {
            "Hull" => vec![42],
            "FuelTank" => vec![43],
            "Engine" => vec![44],
            "Radar" => vec![45],
            "Scaner" => vec![46],
            "Droid" => vec![47],
            "Hook" => vec![48],
            "DefGenerator" => vec![49],
            "WEnergy" => class(mark::ENERGY),
            "WMissile" => class(mark::MISSILE),
            "WSplinter" => class(mark::SPLINTER),
            w => w
                .strip_prefix('W')
                .and_then(|n| n.parse::<u8>().ok())
                .filter(|n| (1..=18).contains(n))
                .map(|n| vec![49 + n])
                .unwrap_or_default(),
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

impl Host<'_> {
    pub(super) fn api_more6(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "FindBonusByNameInCfg" => {
                let Some(Value::Str(n)) = a.first() else {
                    return Some(if a.is_empty() {
                        Err(few(name))
                    } else {
                        Ok(Value::Int(-1))
                    });
                };
                let h = module_block_hash(n);
                let mods = &self.w.rules.shop.modules;
                Ok(Value::Int(
                    mods.iter()
                        .position(|m| m.hash == h)
                        .map_or(-1, |i| i as i32),
                ))
            }
            "FindBonusByCustomTag" => {
                let Some(Value::Str(tag)) = a.first() else {
                    return Some(Ok(Value::Int(-1)));
                };
                let k = a.get(1).map_or(0, Value::as_i64);
                let found = self
                    .w
                    .rules
                    .shop
                    .modules
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| m.custom_tag == *tag)
                    .nth(usize::try_from(k).unwrap_or(usize::MAX));
                Ok(Value::Int(found.map_or(-1, |(i, _)| i as i32)))
            }
            "BuildListOfMMByPriority" => self.mm_by_priority(a),
            "CreateEquipmentWithSpecial" => self.equipment_with_special(a),
            "RangerBaseNodes" => {
                let v = a.first().ok_or_else(|| few(name));
                let s = v.ok().and_then(|v| Self::obj(v, REF_SHIP)).and_then(|id| {
                    self.w
                        .ships
                        .get_mut(&id)
                        .filter(|s| s.human || s.look.label == LABEL_RANGER)
                });
                let Some(s) = s else {
                    return Some(Err(format!("{name}: обращение к пустому")));
                };
                let old = s.ai.base_nodes;
                if let Some(n) = a.get(1) {
                    s.ai.base_nodes =
                        n.as_i64().clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                }
                Ok(Value::Int(old))
            }
            "SetProgramm" => {
                if a.len() < 2 {
                    return Some(Err(few(name)));
                }
                let k = usize::try_from(a[0].as_i64()).ok().filter(|k| *k < 12);
                let s = script_player(self.w).and_then(|id| self.w.ships.get_mut(&id));
                let (Some(k), Some(s)) = (k, s) else {
                    return Some(Ok(Value::Int(0)));
                };
                let had = s.ai.programs[k] > 0;
                // Число — как есть, и отрицательное.
                s.ai.programs[k] = a[1].as_i64() as i32;
                Ok(Value::Int(i32::from(had)))
            }
            "GAllCntRun" => {
                let [class] = a else {
                    return Some(Err("Error.Script GAllCntRun: ровно 1 аргумент".into()));
                };
                let class = class.as_i64() as i32;
                Ok(Value::Int(
                    self.w
                        .ai
                        .scripts
                        .scripts
                        .iter()
                        .filter(|s| s.launch_class == class)
                        .count() as i32,
                ))
            }
            "GCntRun" => {
                let (1, Some(Value::Str(n))) = (a.len(), a.first()) else {
                    return Some(Err("Error.Script GCntRun: ровно 1 аргумент".into()));
                };
                let full = format!("Script.{n}");
                let t = self
                    .w
                    .ai
                    .scripts
                    .templates
                    .iter()
                    .find(|t| t.name == *n || t.name == full);
                match t {
                    Some(t) => Ok(Value::Int(i32::from(t.runs))),
                    None => Err(format!("Error.Script.NotFound {n}")),
                }
            }
            "SFT" => Ok(Value::Empty),
            "BonusText" => Ok(Value::Str(self.bonus_text(a))),
            _ => return None,
        })
    }

    /// `BonusText(n[, k])`: `n` вне списка — пусто. Без `k` — карточка модуля `MicroModuls.<блок>.Text` (числа
    /// бонусов — по правилам карточки, `bonus_number`); с `k` — `MicroModuls.<блок>.ExText`, `<ExCount>` := `k` жёлтым;
    /// метки `<bon…>` := `k · бонус` только у шаблона с «раздельными числами».
    fn bonus_text(&self, a: &[Value]) -> String {
        let n = a.first().map_or(-1, Value::as_i64);
        let Some(m) = usize::try_from(n)
            .ok()
            .and_then(|i| self.w.rules.shop.modules.get(i))
        else {
            return String::new();
        };
        let block = self.w.ai.texts.keys().find_map(|k| {
            let rest = k.strip_prefix("MicroModuls.")?;
            let (b, _) = rest.split_once('.')?;
            (module_block_hash(b) == m.hash).then_some(b)
        });
        let yellow = crate::talk::yellow;
        match (a.get(1), block) {
            (Some(k), Some(b)) => {
                let k = k.as_i64();
                let mut t = self
                    .w
                    .lines(&format!("MicroModuls.{b}.ExText"))
                    .replace("<ExCount>", &yellow(&k.to_string()));
                let separate = self
                    .w
                    .cfg_lang
                    .get(&format!("MicroModuls.{b}.SeparatedNumbers"))
                    .and_then(|flag| flag.trim().parse::<i32>().ok())
                    .is_some_and(|flag| flag != 0);
                if separate && let Some(tpl) = self.w.micro.iter().find(|tpl| tpl.hash == m.hash) {
                    for (key, value) in &tpl.bon {
                        let value = k.saturating_mul(i64::from(*value));
                        let number = if value == 0 {
                            "--".into()
                        } else {
                            format!("{value:+}")
                        };
                        t = t.replace(&format!("<{key}>"), &yellow(&number));
                    }
                }
                crate::talk::prep_text(&t)
            }
            _ => self.w.module_text(n as usize),
        }
    }

    /// `BuildListOfMMByPriority(массив, п1, п2[, без_расовых])`: номера шаблонов с приоритетом в `[min, max]`
    /// из `п1`, `п2`, кроме «только особых»; `без_расовых` (по умолчанию 1) — ещё кроме расовых (RacialRestriction не 0). Итог — число; пусто — один пустой элемент.
    fn mm_by_priority(&mut self, a: &[Value]) -> Res {
        let name = "BuildListOfMMByPriority";
        match a.first() {
            None => return Err(few(name)),
            Some(Value::Empty | Value::Array(_)) => {}
            Some(_) => return Err(format!("{name}: аргумент 1 — не массив")),
        }
        if a.len() < 3 {
            return Err(few(name));
        }
        let (p1, p2) = (a[1].as_i64(), a[2].as_i64());
        let (lo, hi) = (p1.min(p2), p1.max(p2));
        let no_race = a.get(3).is_none_or(Value::truthy);
        let list: Vec<Value> = self
            .w
            .rules
            .shop
            .modules
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                !m.special && (lo..=hi).contains(&i64::from(m.priority)) && !(no_race && m.racial)
            })
            .map(|(i, _)| Value::Int(i as i32))
            .collect();
        let n = list.len() as i32;
        let cells = if list.is_empty() {
            vec![Var::default()]
        } else {
            list.into_iter()
                .map(|value| Var {
                    name: String::new(),
                    value,
                })
                .collect()
        };
        self.w.script_out.push((0, Value::array(cells)));
        Ok(Value::Int(n))
    }

    /// `CreateEquipmentWithSpecial(n[, вес, уровень, владелец])`: шаблон `n` — «только особый», иначе ошибка
    /// кода; вид — одна тяга `I[1, число видов]` генератора галактики, `i`-й из разрешённых шаблоном; с тремя числами —
    /// предмет как `CreateEquipment`, иначе вес 20, уровень 1, владелец 6, у корпуса — вес 250 и раса пилота игрока; затем `SpecialToEquipment(n, предмет)`.
    fn equipment_with_special(&mut self, a: &[Value]) -> Res {
        let name = "CreateEquipmentWithSpecial";
        let n = a.first().ok_or_else(|| few(name))?.as_i64();
        let m = usize::try_from(n)
            .ok()
            .and_then(|i| self.w.rules.shop.modules.get(i))
            .cloned()
            .ok_or_else(|| format!("{name}: шаблона {n} нет"))?;
        if !m.special {
            return Err(format!("{name}({n}) - not special"));
        }
        let kinds = template_kinds(&self.w.rules.shop.guns, &m.equipments);
        if kinds.is_empty() {
            return Err(format!("{name}({n}): у шаблона нет видов снаряжения"));
        }
        let i = self.rnd(1, kinds.len() as i32) as usize;
        let kind = kinds[(i - 1).min(kinds.len() - 1)];
        let (size, level, owner) = if a.len() >= 4 {
            (a[1].as_i64(), a[2].as_i64(), a[3].as_i64())
        } else if kind == crate::speed::HULL {
            // Корпус «по умолчанию» — вес 250, владелец — раса пилота игрока.
            let race = script_player(self.w)
                .and_then(|id| self.w.ships.get(&id))
                .map_or(6, |s| i64::from(s.race));
            (self.w.rules.balance.scenarios.hull_size, 1, race)
        } else {
            (self.w.rules.balance.scenarios.size, 1, 6)
        };
        let item = self.create_equipment(&[
            Value::Int(i32::from(kind)),
            Value::Int(size as i32),
            Value::Int(level as i32),
            Value::Int(owner as i32),
        ]);
        // «Своё орудие» (68) так не создаётся: дальше — ошибка `SpecialToEquipment`, тяга вида уже сделана.
        if !matches!(item, Value::Dword(x) if x & 0xF000_0000 == REF_ITEM && x != REF_ITEM) {
            return Err("Error.Script SpecialToEquipment".into());
        }
        self.special_to_equipment(&[Value::Int(n as i32), item.clone()])?;
        Ok(item)
    }
}
