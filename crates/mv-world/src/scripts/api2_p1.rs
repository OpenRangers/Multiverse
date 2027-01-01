use super::tutorial::REF_SITEM;
use super::{Host, REF_ITEM, REF_MASK, REF_SHIP, script_player};
use crate::ai::buy::Shot;
use crate::ai::shop::OFFER_WEAPON;
use crate::ai::view::View;
use crate::model::*;
use crate::speed::HULL;
use mv_script::Value;

type Res = Result<Value, String>;

fn few(name: &str) -> String {
    format!("Error.Script {name}: мало аргументов")
}

/// Виды «только 42…68»: корпус … свои орудия — `ItemLevel` и величины `GetEquipmentStats`. Прочим
/// функциям снаряжение — любой предмет, кроме товара.
fn is_eq(kind: u8) -> bool {
    (42..=68).contains(&kind)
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

/// `x + d` в пределах `u8` / `u16`.
fn add_u8(x: u8, d: i64) -> u8 {
    (i64::from(x) + d).clamp(0, 255) as u8
}

fn add_u16(x: u16, d: i64) -> u16 {
    (i64::from(x) + d).clamp(0, i64::from(u16::MAX)) as u16
}

/// «Новый» предмет вида, размера и владельца `it` на уровне `level`: уровень не-орудия
/// выше 8 — как 8; своё орудие мода (68) генератора не имеет — сам предмет.
fn fresh(v: &View, it: &GearItem, level: i32) -> GearItem {
    if let Some(cw) = custom_of(v.w, it) {
        return crate::loot::custom_weapon_item(
            &v.w.rules.balance.economy,
            cw,
            level as u8,
            it.size,
            it.owner,
            it.id,
        );
    }
    let lv = if (50..=68).contains(&it.kind) {
        level
    } else {
        level.min(8)
    };
    match it.kind {
        HULL => crate::birth::hull_item(v, it.hull_kind, lv, it.size, it.owner, -1, it.id),
        50..=67 => crate::birth::gear(v, OFFER_WEAPON, it.kind - 49, lv, it.size, it.owner, it.id),
        43..=49 => crate::birth::gear(v, it.kind, 0, lv, it.size, it.owner, it.id),
        _ => it.clone(),
    }
}

/// Разница основных величин `b − a` — к предмету `it`.
fn add_level_diff(it: &mut GearItem, a: &GearItem, b: &GearItem) {
    let d = |x: i64, y: i64| y - x;
    match it.kind {
        // Корпус — броня; прочность и вес прежние.
        HULL => it.armor = (i64::from(it.armor) + d(a.armor.into(), b.armor.into())) as i32,
        43 => {
            it.cap = add_u8(it.cap, d(a.cap.into(), b.cap.into()));
            it.fuel = it.fuel.min(u32::from(it.cap));
        }
        44 => {
            it.speed = (i64::from(it.speed) + d(a.speed.into(), b.speed.into())) as i32;
            it.jump = (it.jump_range() + b.jump_range() - a.jump_range()) as u8;
        }
        45 => it.radar = add_u16(it.radar, d(a.radar.into(), b.radar.into())),
        46 => it.scanner = (it.scan_level() + b.scan_level() - a.scan_level()) as u8,
        47 => it.droid = add_u8(it.droid, d(a.droid.into(), b.droid.into())),
        48 => {
            it.hook_power = add_u16(it.hook_power, d(a.hook_power.into(), b.hook_power.into()));
            it.hook_range = add_u16(it.hook_range, d(a.hook_range.into(), b.hook_range.into()));
            it.hook_min += b.hook_min - a.hook_min;
            it.hook_max += b.hook_max - a.hook_max;
        }
        49 => {
            if let (Some(x), Some(y), Some(z)) = (it.defense.as_mut(), a.defense, b.defense) {
                *x += z - y;
            }
        }
        50..=68 => {
            it.range = add_u16(it.range, d(a.range.into(), b.range.into()));
            it.dmg_min = (i64::from(it.dmg_min) + d(a.dmg_min.into(), b.dmg_min.into())) as i32;
            it.dmg_max = (i64::from(it.dmg_max) + d(a.dmg_max.into(), b.dmg_max.into())) as i32;
            if let (Some((n, cap)), Some((_, ca)), Some((_, cb))) = (it.ammo, a.ammo, b.ammo) {
                let dc = d(ca.into(), cb.into());
                it.ammo = Some((
                    (i64::from(n) + dc).max(0) as u32,
                    (i64::from(cap) + dc).max(0) as u32,
                ));
            }
        }
        _ => {}
    }
}

/// Величина снаряжения `k`; `None` — неизвестная пара.
/// Число метки: целое без дробной части, иначе одна цифра после запятой (как в карточке клиента).
fn stat_number(v: f64) -> String {
    if (v - v.round()).abs() < 0.05 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

/// `GetEquipmentStats(предмет, строка)`: метки строк характеристик карточки —
/// числами карточки ([`crate::card::view_card`]). `<Fuel>`, `<Size>`, `<MaxSize>` остаются как есть. Число — без цвета, а
/// «лучше / хуже, чем по уровню» — зелёным / красным; у захвата `<SpeedMin>`, `<SpeedMax>` и дальность «по уровню» —
/// жёлтые. Приписки модулей — цветные; приписка корабля — только у брони корпуса, от его хозяина. `<CntShots>` —
/// снарядов за выстрел, `<CntAttacks>` — 1, у своего орудия — число атак описания. Прочие метки остаются как есть.
fn stats_string(w: &World, it: &GearItem, s: &str) -> String {
    use crate::card;
    const BETTER: &str = "0,255,0";
    const WORSE: &str = "255,0,0";
    const PLAIN: &str = "255,240,100";
    const ADDED: &str = "255,167,84";
    let paint = |c: &str, t: &str| format!("<color={c}>{t}</color>");
    let signed = |t: &str| paint(if t.starts_with('-') { WORSE } else { BETTER }, t);
    let v = View::new(w);
    let card = card::view_card(&v, it);
    let mut adds = card::module_adds(&v, it);
    let mut owner = Vec::new();
    if it.kind == HULL {
        let (mm, special) = (
            card::mm_bonus(&v, it, "bonHull"),
            w.item_bonus(it, "bonHull"),
        );
        adds.push(("HitProtect".into(), mm, special));
        owner = (w.ships.values())
            .find(|s| crate::shipcmd::own_hull(&s.gear.equipment) == Some(it.id))
            .map_or_else(Vec::new, |s| card::ship_adds(&v, s, it));
    }
    let gun_add = |label: &str| {
        (card.gun_add.iter())
            .find(|a| a.0 == label)
            .map_or_else(String::new, |a| signed(&a.1))
    };
    let weapon = (50..=68).contains(&it.kind);
    let mut t = s.to_string();
    for st in &card.stats {
        if matches!(st.label, "Fuel" | "Size" | "MaxSize") {
            continue;
        }
        let (mm, special) = (adds.iter())
            .find(|a| a.0 == st.label)
            .map_or((0, 0), |a| (a.1, a.2));
        // У сканера и защиты число уже без микромодуля.
        let value = if st.label == "Percent" {
            st.value
        } else {
            st.value - f64::from(mm)
        };
        let color = match (st.tone, st.level) {
            (Some(0), _) => None,
            (Some(t), _) => Some(if t > 0 { BETTER } else { WORSE }),
            (None, Some(l)) if (value - l).abs() >= 0.05 => {
                Some(if value > l { BETTER } else { WORSE })
            }
            _ => None,
        };
        let color = match (it.kind, st.label) {
            (48, "SpeedMin" | "SpeedMax") => Some(PLAIN),
            (48, "Radius") => color.or(Some(PLAIN)),
            _ => color,
        };
        let mut n = stat_number(value);
        if let Some(c) = color {
            n = paint(c, &n);
        }
        if mm != 0 {
            n.push_str(&signed(&format!("{mm:+}")));
        }
        if special != 0 {
            n.push_str(&paint(ADDED, &format!("{special:+}")));
        }
        n.push_str(&gun_add(st.label));
        if let Some((_, add)) = owner.iter().find(|a| a.0 == st.label) {
            n.push_str(&paint(ADDED, add));
        }
        t = t.replace(&format!("<{}>", st.label), &n);
    }
    if weapon {
        let shots = match w.rules.shop.guns.shot(it.kind) {
            Some(Shot::Rocket(n) | Shot::Missile(n)) => i64::from(n),
            _ => 1,
        };
        t = t
            .replace("<Bonus>", &gun_add("Bonus"))
            .replace("<CntShots>", &shots.to_string())
            .replace("<CntAttacks>", "1");
    }
    t
}

/// Описание своего орудия мода (вид 68) по имени предмета.
fn custom_of<'a>(w: &'a World, it: &GearItem) -> Option<&'a crate::custom_weapons::CustomWeapon> {
    (it.kind == crate::custom_weapons::KIND)
        .then(|| w.ai.custom_weapons.iter().find(|cw| cw.name == it.name))
        .flatten()
}

/// Бонус `key` модулей предмета — особого, обычного и дополнительных с их числом, значения шаблонов как есть.
fn modules_bonus(w: &World, it: &GearItem, key: &str) -> i64 {
    let number = crate::speed::bonus_number(key);
    let get = |m: &ModRef| i64::from(w.micro.bonus(m, key, number));
    let one: i64 = it.special.iter().chain(&it.mm).map(get).sum();
    let extra: i64 = it.extra.iter().map(|(m, n)| get(m) * i64::from(*n)).sum();
    one + extra
}

/// Величина `k` предмета; у вида такой нет — `None`.
pub(super) fn stat_of(w: &World, it: &GearItem, k: i64) -> Option<Value> {
    let int = |x: i64| Some(Value::Int(x.clamp(i32::MIN.into(), i32::MAX.into()) as i32));
    let custom = custom_of(w, it);
    let marks = custom.map_or_else(|| w.rules.shop.guns.marks(it.kind), |cw| cw.flags);
    match (it.kind, k) {
        (50..=68, 0) => int(it.dmg_max.into()),
        (50..=68, 1) => int(it.dmg_min.into()),
        (50..=68, 2) => int(it.range.into()),
        // Класс урона — по меткам вида, без модулей: ракетный 2, иначе осколочный 1, иначе 0.
        (50..=68, 3) => int(match crate::combat::marks_class(marks) {
            1 => 2,
            2 => 1,
            _ => 0,
        }),
        (50..=68, 4) => {
            let attacks = if it.kind == crate::custom_weapons::KIND {
                custom.map_or(1, |cw| i64::from(cw.attacks))
            } else {
                w.cfg_lang
                    .get(&format!("Items.Weapon.Stats.{}.AttackCount", it.kind - 49))
                    .and_then(|v| v.parse::<u8>().ok())
                    .map_or(1, i64::from)
            };
            int((attacks + modules_bonus(w, it, "bonAttacks")).max(1))
        }
        // Число вида; у цепных и ракетных — с `bonShots` модулей, не меньше 1.
        (50..=68, 5) => {
            let shot = custom.map_or_else(
                || w.rules.shop.guns.shot(it.kind),
                |cw| Some(Shot::named(&cw.shot, cw.shots)),
            );
            let n = match (custom, shot) {
                (Some(cw), _) => cw.shots.into(),
                (_, Some(Shot::Rocket(n) | Shot::Missile(n) | Shot::Chain(n))) => n.into(),
                _ => 1,
            };
            int(match shot {
                Some(Shot::Rocket(_) | Shot::Missile(_) | Shot::Chain(_)) => {
                    (n + modules_bonus(w, it, "bonShots")).max(1)
                }
                _ => n,
            })
        }
        // Метки вида и всех модулей предмета.
        (50..=68, 6) => {
            let mods: Vec<&str> = crate::custom_weapons::gun_modules(it)
                .filter_map(|m| w.template(m))
                .map(|t| t.mods.as_str())
                .collect();
            let all =
                crate::combat_events::weapon_marks(&w.rules.shop.guns, it.kind, &mods.join(","));
            Some(Value::Dword(marks | all))
        }
        // Броня предмета, а не прочность.
        (HULL, 0) => int(it.armor.into()),
        (HULL, 1..=8) => {
            let s = w.hull_slots(it);
            int(match k {
                1 => s.weapons.into(),
                2 => s.artifacts.into(),
                8 => i64::from(crate::shopdata::hull_has_forsage(w, it, 0)),
                // 3…7 — радар, сканер, дроид, захват, генератор: места снаряжения 2…6.
                _ => s.gear[(k - 1) as usize].into(),
            })
        }
        (43 | 72, 0) => int(it.cap.into()),
        (43 | 72, 1) => int(it.fuel.into()),
        (44, 0) => int(it.speed.into()),
        // Прыжок и сканер — байт со знаком.
        (44, 1) => int(it.jump_range().into()),
        (45, _) => int(it.radar.into()),
        (46, _) => int(it.scan_level().into()),
        (47, _) => int(it.droid.into()),
        (48, 0) => int(it.hook_power.into()),
        (48, 1) => int(it.hook_range.into()),
        (48, 2) => Some(Value::Float(it.hook_min)),
        (48, 3) => Some(Value::Float(it.hook_max)),
        (49, _) => int((100.0 - 100.0 * it.defense.unwrap_or(1.0)).round_ties_even() as i64),
        (73, 0..=2) => int(it.satellite.map_or(0, |s| s.speed[k as usize].into())),
        (73, 3) => Some(Value::Float(
            it.satellite.map_or(0.0, |s| f64::from(s.wear)),
        )),
        _ => None,
    }
}

fn set_stat(it: &mut GearItem, k: i64, v: &Value) {
    let n = mv_script::run::to_int(v);
    let u8v = n as u8;
    let u16v = n.clamp(0, i32::from(u16::MAX)) as u16;
    let single = |x: f64| f64::from(x as f32);
    match (it.kind, k) {
        (50..=68, 0) => it.dmg_max = n,
        (50..=68, 1) => it.dmg_min = n,
        (50..=68, 2) => it.range = u16v,
        (HULL, _) => it.armor = i32::from(n as i8),
        (43 | 72, 0) => it.cap = u8v,
        (43 | 72, 1) => it.fuel = n.max(0) as u32,
        (44, 0) => it.speed = n,
        (44, 1) => it.jump = u8v,
        (45, _) => it.radar = u16v,
        (46, _) => it.scanner = u8v,
        (47, _) => it.droid = u8v,
        (48, 0) => it.hook_power = u16v,
        (48, 1) => it.hook_range = u16v,
        (48, 2) => it.hook_min = single(v.as_f64()),
        (48, 3) => it.hook_max = single(v.as_f64()),
        (49, _) => it.defense = Some(single((100.0 - f64::from(n)) * 0.01)),
        (73, 0..=2) => {
            if let Some(s) = it.satellite.as_mut() {
                s.speed[k as usize] = u8v;
            }
        }
        (73, 3) => {
            if let Some(s) = it.satellite.as_mut() {
                s.wear = v.as_f64() as f32;
            }
        }
        _ => {}
    }
}

/// Значение `v` — дробное число шага `round` с округлением половины к чётному, целым.
fn round_even(x: f64) -> Value {
    Value::Int(
        x.round_ties_even()
            .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32,
    )
}

impl Host<'_> {
    pub(super) fn api2_p1(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "AddDialogBlock" => {
                let Some(t) = a.first() else {
                    return Some(Err(few(name)));
                };
                let t = text(Some(t));
                let mode = a.get(1).map_or(2, |v| v.as_i64() as i32);
                let script = self.script;
                match self
                    .w
                    .dialog_blocks
                    .iter_mut()
                    .find(|r| r.0 == script && r.1 == t)
                {
                    Some(r) => r.2 = mode,
                    None => self.w.dialog_blocks.push((script, t, mode)),
                }
                Ok(Value::Empty)
            }
            "InjectAnswer" => self.inject_answer(a),
            "CurrentMods" => Ok(self.current_mods(a)),
            "GetGameOptions" => {
                let o = script_player(self.w).and_then(|s| self.w.game_options.get(&s));
                let (rx, ry) = o.map_or((1280, 720), |o| o.res);
                match a {
                    [Value::Str(k)] if k == "ResolutionX" => Ok(Value::Int(rx)),
                    [Value::Str(k)] if k == "ResolutionY" => Ok(Value::Int(ry)),
                    [k] => {
                        let k = text(Some(k));
                        Ok(Value::Str(
                            o.and_then(|o| o.opts.get(&k)).cloned().unwrap_or_default(),
                        ))
                    }
                    _ => Err("Error.Script GetGameOptions: ровно 1 аргумент".into()),
                }
            }
            "GLastTurnRun" => {
                let Some(t) = self.template(a.first()) else {
                    return Some(Err("Error.Script.NotFound SF_GLastTurnRun".into()));
                };
                let t = &self.w.ai.scripts.templates[t];
                Ok(if t.runs == 0 {
                    a.get(1).cloned().unwrap_or(Value::Int(0))
                } else {
                    Value::Int(t.last_day)
                })
            }
            "IsScriptActive" => Ok(Value::Int(i32::from(self.running(a.first()).is_some()))),
            "GetValueFromScript" => self.value_from_script(a),
            "AllShipOut" => {
                if let Some(rec) = self.w.ai.scripts.scripts.get_mut(self.script) {
                    // У разных игроков могут быть разные экземпляры одного файла.
                    self.w.ai.script_ships.retain(|s| {
                        s.script != rec.file || !rec.ships.iter().any(|r| r.ship == s.ship)
                    });
                    rec.ships.clear();
                }
                Ok(Value::Empty)
            }
            "GetData" => {
                let n = a.first().map_or(0, Value::as_i64);
                let Ok(n @ 0..=3) = usize::try_from(n) else {
                    return Some(Err(format!("Error.Script GetData: номер {n} вне 0…3")));
                };
                Ok(self.binding(a.get(1)).map_or(Value::Empty, |(s, k)| {
                    Value::Dword(self.w.ai.scripts.scripts[s].ships[k].data[n])
                }))
            }
            "SetData" => {
                let Some(v) = a.first() else {
                    return Some(Err(few(name)));
                };
                let n = a.get(1).map_or(0, Value::as_i64);
                let Ok(n @ 0..=3) = usize::try_from(n) else {
                    return Some(Err(format!("Error.Script SetData: номер {n} вне 0…3")));
                };
                if let Some((s, k)) = self.binding(a.get(2)) {
                    self.w.ai.scripts.scripts[s].ships[k].data[n] = v.as_i64() as u32;
                }
                Ok(Value::Empty)
            }
            "Hit" => {
                let Some((s, k)) = self.binding(a.first()) else {
                    return Some(Ok(Value::Empty));
                };
                let r = &mut self.w.ai.scripts.scripts[s].ships[k];
                let Some(who) = a.get(1) else {
                    return Some(Ok(Value::Int(i32::from(r.hit || r.hit_player))));
                };
                let flag = if who.as_i64() != 0 {
                    &mut r.hit_player
                } else {
                    &mut r.hit
                };
                let old = *flag;
                if let Some(v) = a.get(2) {
                    *flag = v.as_i64() != 0;
                }
                Ok(Value::Int(i32::from(old)))
            }
            "ItemLevel" => Ok(self.item_level(a)),
            "ItemDurability" => {
                // Любой предмет, кроме товара: и артефакт, и узлы.
                let it = (self.item_of(a.first()))
                    .and_then(|id| self.item_any_mut(id))
                    .filter(|i| i.kind > 7);
                let Some(it) = it else {
                    return Some(Ok(Value::Int(100)));
                };
                let old = it.condition.round_ties_even() as i32;
                if let Some(v) = a.get(1) {
                    let v = v.as_i64();
                    it.condition = v.min(100) as f64;
                    it.broken = v <= 0;
                }
                Ok(Value::Int(old))
            }
            "GetEquipmentStats" => {
                let id = self.item_of(a.first());
                let it = id.and_then(|id| self.item_any_mut(id)).cloned();
                Ok(match (it, a.get(1)) {
                    // Не предмет — пусто при любом «что», и при строке.
                    (None, _) => Value::Empty,
                    (Some(it), Some(Value::Str(s))) if is_eq(it.kind) => {
                        Value::Str(stats_string(self.w, &it, s))
                    }
                    (Some(it), Some(Value::Str(s))) if it.kind > 7 => Value::Str(s.clone()),
                    (_, Some(Value::Str(_))) => Value::Str(String::new()),
                    // «Что» не задано, а величин у вида нет — тоже пусто; неизвестная пара — 0.
                    (Some(it), None) => stat_of(self.w, &it, 0).unwrap_or(Value::Empty),
                    (Some(it), Some(k)) => {
                        stat_of(self.w, &it, k.as_i64()).unwrap_or(Value::Int(0))
                    }
                })
            }
            "SetEquipmentStats" => {
                let Some(v) = a.get(1) else {
                    return Some(Err(few(name)));
                };
                let k = a.get(2).map_or(0, Value::as_i64);
                if let Some(id) = self.item_of(a.first())
                    && let Some(it) = self.item_any_mut(id)
                {
                    set_stat(it, k, v);
                }
                Ok(Value::Empty)
            }
            "EqModule" | "EqSpecial" => Ok(self.eq_mod(name == "EqModule", a)),
            "EquipmentImageName" => Ok(Value::Str(self.equipment_image_name(a))),
            "ShipEqInSlot" => {
                let (Some(s), Some(kind)) = (a.first(), a.get(1)) else {
                    return Some(Err(few(name)));
                };
                let kind = kind.as_i64();
                let n = a.get(2).map_or(1, Value::as_i64);
                let sid = Self::obj(s, REF_SHIP).filter(|id| self.w.ships.contains_key(id));
                let (weapon, art) = ((50..=68).contains(&kind), (8..=41).contains(&kind));
                // Место орудия или артефакта: перед поиском — нормализация мест, сам предмет может
                // быть другого вида этого рода.
                if let Some(sid) = sid.filter(|_| weapon || art) {
                    self.w.normalize_places(sid);
                }
                let found = sid.and_then(|sid| self.w.ships.get(&sid)).and_then(|s| {
                    let here = |i: &&GearItem| i.installed && i64::from(i.cell & 0x7F) + 1 == n;
                    let it = if weapon {
                        (s.gear.equipment.iter())
                            .filter(|i| (50..=68).contains(&i.kind))
                            .find(here)
                    } else if art {
                        s.gear.artifacts.iter().find(here)
                    } else if (42..=49).contains(&kind) {
                        // Корпус из магазина — без флага «надет».
                        s.gear.equipment.iter().find(|i| {
                            (i.installed || i.kind == crate::speed::HULL)
                                && i64::from(i.kind) == kind
                        })
                    } else {
                        None
                    };
                    it.map(|i| i.id)
                });
                Ok(Value::Dword(found.map_or(0, |id| REF_ITEM | id)))
            }
            "BonusNumInCfg" => {
                let n = a.first().map_or(-1, Value::as_i64);
                if n == -1 {
                    return Some(Ok(Value::Str(String::new())));
                }
                let Some(m) = usize::try_from(n)
                    .ok()
                    .and_then(|i| self.w.rules.shop.modules.get(i))
                else {
                    return Some(Err(
                        "Error.Script BonusNumInCfg - number out of range".into()
                    ));
                };
                let block = self
                    .w
                    .cfg_lang
                    .block("MicroModuls")
                    .and_then(|tree| {
                        tree.items.iter().find_map(|(key, _)| {
                            (super::api_more6::module_block_hash(key) == m.hash)
                                .then(|| key.clone())
                        })
                    })
                    .or_else(|| {
                        self.w.ai.texts.keys().find_map(|k| {
                            let rest = k.strip_prefix("MicroModuls.")?;
                            let (b, _) = rest.split_once('.')?;
                            (super::api_more6::module_block_hash(b) == m.hash)
                                .then(|| b.to_string())
                        })
                    });
                Ok(Value::Str(block.unwrap_or_else(|| m.name.clone())))
            }
            "UselessItemData" => {
                let n = a.get(1).map_or(0, Value::as_i64);
                let id = self.item_of(a.first());
                let Some(it) = id
                    .and_then(|id| self.item_any_mut(id))
                    .filter(|i| i.kind == crate::item_look::USELESS)
                else {
                    return Some(Ok(Value::Int(0)));
                };
                let Ok(k @ 1..=3) = usize::try_from(n) else {
                    return Some(Ok(Value::Int(0)));
                };
                let old = it.data[k - 1];
                if let Some(v) = a.get(2) {
                    it.data[k - 1] = v.as_i64() as i32;
                }
                Ok(Value::Int(old))
            }
            "DropScriptItem" => {
                let [s, item] = a else {
                    return Some(Err("Error.Script DropScriptItem: ровно 2 аргумента".into()));
                };
                if let (Some(sid), Some(id)) = (Self::obj(s, REF_SHIP), self.item_of(Some(item))) {
                    self.drop_script_item(sid, id);
                }
                Ok(Value::Empty)
            }
            "ShipOnSidePirateClan" => {
                let Some(s) = a.first() else {
                    return Some(Err(few(name)));
                };
                let pirate = Self::obj(s, REF_SHIP)
                    .and_then(|sid| self.w.ships.get(&sid))
                    .is_some_and(|s| s.owner == 7);
                Ok(Value::Dword(u32::from(pirate)))
            }
            "PlayerBridge" => {
                let sid = script_player(self.w)?;
                let old = self.w.bridge_mode(sid);
                if let Some(mode) = a.first()
                    && (old > 0 || mode.as_i64() > 0)
                {
                    self.w
                        .script_bridge(sid, mode.as_i64() as i32, String::new(), text(a.get(1)));
                    if let Some(st) = self.w.bridges.get_mut(&sid) {
                        st.pending = true;
                    }
                }
                Ok(Value::Int(old))
            }
            "CustomEther" => self.custom_ether(a),
            "round" => Ok(match a {
                [] => Value::Empty,
                [x] => round_even(x.as_f64()),
                [x, step, ..] => {
                    let step = step.as_f64();
                    if step == 0.0 {
                        return Some(Err("Error.Script round: шаг 0".into()));
                    }
                    round_even((x.as_f64() / step).round_ties_even() * step)
                }
            }),
            "int" => Ok(a.first().map_or(Value::Empty, |x| {
                Value::Int(
                    x.as_f64()
                        .trunc()
                        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32,
                )
            })),
            "sin" => Ok(a
                .first()
                .map_or(Value::Empty, |x| Value::Float(x.as_f64().sin()))),
            "cos" => Ok(a
                .first()
                .map_or(Value::Empty, |x| Value::Float(x.as_f64().cos()))),
            "substr" => Ok(match a {
                [s, from, rest @ ..] => {
                    let s: Vec<char> = text(Some(s)).chars().collect();
                    let from = from.as_i64();
                    let out = usize::try_from(from).ok().filter(|&f| f < s.len()).map_or(
                        String::new(),
                        |f| {
                            let len = rest.first().map_or(s.len() as i64, Value::as_i64).max(0);
                            let end = (f as i64 + len).min(s.len() as i64) as usize;
                            s[f..end].iter().collect()
                        },
                    );
                    Value::Str(out)
                }
                _ => Value::Empty,
            }),
            _ => return None,
        })
    }

    /// Шаблон скрипта по имени (`имя` или `Script.имя`): номер в списке шаблонов.
    fn template(&self, v: Option<&Value>) -> Option<usize> {
        let n = text(v);
        let full = format!("Script.{n}");
        self.w
            .ai
            .scripts
            .templates
            .iter()
            .position(|t| t.name == n || t.name == full)
    }

    /// Запущенный скрипт шаблона: номер в списке скриптов.
    pub(super) fn running(&self, v: Option<&Value>) -> Option<usize> {
        let t = self.template(v)?;
        usize::try_from(self.w.ai.scripts.templates[t].active)
            .ok()
            .filter(|&i| i < self.w.ai.scripts.scripts.len())
    }

    /// `CurrentMods([x])`.
    fn current_mods(&self, a: &[Value]) -> Value {
        let line = self.w.mods_line.trim();
        let parts: Vec<&str> = if line.is_empty() {
            Vec::new()
        } else {
            line.split(',').collect()
        };
        match a.first() {
            None => Value::Int(parts.len() as i32),
            Some(Value::Str(x)) => {
                Value::Int(i32::from(format!(", {line},").contains(&format!(", {x},"))))
            }
            Some(v) if v.as_i64() == -1 => Value::Str(line.to_string()),
            Some(v) => Value::Str(
                usize::try_from(v.as_i64())
                    .ok()
                    .and_then(|i| parts.get(i))
                    .map_or(String::new(), |p| p.to_string()),
            ),
        }
    }

    /// `GetValueFromScript(шаблон, имя[, ключ…])`.
    fn value_from_script(&self, a: &[Value]) -> Res {
        let [tpl, var, keys @ ..] = a else {
            return Err(few("GetValueFromScript"));
        };
        let name = text(Some(var));
        let builtin = || {
            // Встроенные номера — целые. Вид значения
            // сохраняется и в ячейках массивов после GetValueFromScript.
            super::item_kind(&name)
                .map(|k| Value::Int(i32::from(k)))
                .or_else(|| super::named_const(&name).map(Value::Int))
        };
        let mut v = if text(Some(tpl)).is_empty() {
            builtin()
                .ok_or_else(|| format!("Error.Script GetValueFromScript var {name} not found"))?
        } else {
            let Some(s) = self.running(Some(tpl)) else {
                return Ok(Value::Empty);
            };
            let rec = &self.w.ai.scripts.scripts[s];
            rec.init_vars
                .iter()
                .chain(rec.turn_vars.iter())
                .find(|x| x.name == name)
                .map(|x| x.value.clone())
                .or_else(builtin)
                .ok_or_else(|| {
                    format!(
                        "Error.Script GetValueFromScript var {name} not found in script {}",
                        rec.file
                    )
                })?
        };
        for k in keys {
            let Value::Array(items) = &v else {
                break;
            };
            let items = items.items();
            let next = match k {
                Value::Str(n) => items.iter().find(|x| x.name == *n),
                k => usize::try_from(k.as_i64()).ok().and_then(|i| items.get(i)),
            };
            v = next.map_or(Value::Empty, |x| x.value.share());
        }
        Ok(match v {
            Value::Array(items) => Value::Int(items.len() as i32),
            v => v,
        })
    }

    /// Привязка корабля к скрипту: (скрипт, запись). Без аргумента — текущий корабль; игрок —
    /// только привязка к текущему скрипту; иной корабль — к текущему, иначе к первому скрипту, где он есть.
    pub(super) fn binding(&self, v: Option<&Value>) -> Option<(usize, usize)> {
        let sid = match v {
            Some(v) => Self::obj(v, REF_SHIP)?,
            None => self.cur,
        };
        let in_rec = |s: usize| {
            self.w
                .ai
                .scripts
                .scripts
                .get(s)?
                .ships
                .iter()
                .position(|x| x.ship == sid)
                .map(|k| (s, k))
        };
        let player = self
            .w
            .ships
            .get(&sid)
            .is_some_and(|s| s.human || s.player.is_some());
        if player {
            return in_rec(self.script);
        }
        in_rec(self.script).or_else(|| (0..self.w.ai.scripts.scripts.len()).find_map(in_rec))
    }

    /// Предмет аргумента: ссылка на предмет или запись предмета скрипта (её предмет); иначе `None`.
    fn item_of(&self, v: Option<&Value>) -> Option<u32> {
        let id = match v? {
            Value::Dword(x) if x & REF_MASK == REF_SITEM => self.script_item_id(v)?.1,
            v => Self::obj(v, REF_ITEM)?,
        };
        (id != 0).then_some(id)
    }

    /// Предмет по id везде, где его знает [`Host::item_mut`], и в космосе.
    fn item_any_mut(&mut self, id: u32) -> Option<&mut GearItem> {
        if self.w.ai.space_gear.contains_key(&id) {
            return self.w.ai.space_gear.get_mut(&id);
        }
        self.item_mut(id)
    }

    /// Предмет видов 42…68 аргумента.
    fn eq_item(&mut self, v: Option<&Value>) -> Option<&mut GearItem> {
        let id = self.item_of(v)?;
        self.item_any_mut(id).filter(|i| is_eq(i.kind))
    }

    /// `ItemLevel(предмет[, уровень])`.
    fn item_level(&mut self, a: &[Value]) -> Value {
        let Some(it) = self.eq_item(a.first()).map(|i| i.clone()) else {
            return Value::Int(0);
        };
        let old = i32::from(it.tech);
        if let Some(lv) = a.get(1) {
            let new = lv.as_i64().clamp(1, 255) as i32;
            // Два временных предмета берут номера из счётчика галактики, назад он не возвращается.
            self.w.take_item_id();
            self.w.take_item_id();
            let (x, y) = {
                let v = View::new(self.w);
                (fresh(&v, &it, old.max(1)), fresh(&v, &it, new))
            };
            if let Some(it) = self.eq_item(a.first()) {
                it.tech = new as u8;
                add_level_diff(it, &x, &y);
            }
        }
        Value::Int(old)
    }

    /// `EqModule` / `EqSpecial(предмет[, номер])`: номер модуля с 0 (−1 — нет); запись — только номер. Предмет — любой,
    /// кроме товара (у него 0), или ракета в полёте (ссылка снаряда событий боя). У микромодуля это его номер: так его
    /// читают `EvoSB`, `ExpRC`, `ExpSSB` и `ShuDomiks`. Ноль вместо него портил предмет: `EvoSB` ради цены снимает
    /// модуль и ставит обратно «`EqModule` снятого».
    fn eq_mod(&mut self, micro: bool, a: &[Value]) -> Value {
        let n = a.get(1).map(Value::as_i64);
        let hash = n
            .and_then(|n| usize::try_from(n).ok())
            .and_then(|i| self.w.rules.shop.modules.get(i))
            .map_or(0, |m| m.hash);
        let missile = a
            .first()
            .and_then(|v| Self::obj(v, super::events::REF_MISSILE));
        let slot = if let Some(id) = missile {
            let Some(m) = self
                .w
                .stars
                .values_mut()
                .flat_map(|s| s.missiles.iter_mut())
                .find(|m| m.id == id)
            else {
                return Value::Int(0);
            };
            if micro { &mut m.mm } else { &mut m.special }
        } else {
            let it = (self.item_of(a.first()))
                .and_then(|id| self.item_any_mut(id))
                .filter(|i| i.kind > 7);
            let Some(it) = it else {
                return Value::Int(0);
            };
            if micro { &mut it.mm } else { &mut it.special }
        };
        let old = slot.map_or(-1, |m| m.index - 1);
        if let Some(n) = n {
            *slot = (n >= 0).then_some(ModRef {
                index: n as i32 + 1,
                hash,
            });
        }
        Value::Int(old)
    }

    /// `EquipmentImageName(x[, y])`: имя предмета и дрона — как записано, у обычных пустое; имя вида даёт только
    /// число меньше 256.
    fn equipment_image_name(&mut self, a: &[Value]) -> String {
        match a.first() {
            Some(Value::Str(x)) if x == "GetImagePath" => {
                let id = self.item_of(a.get(1));
                let it = id.and_then(|id| self.item_any_mut(id)).cloned();
                it.and_then(|it| self.w.item_icon(&it)).unwrap_or_default()
            }
            Some(v @ Value::Dword(x)) if matches!(x & REF_MASK, REF_ITEM | REF_SITEM) => {
                let y = a.get(1).map(|y| text(Some(y)));
                let id = self.item_of(Some(v));
                // Свой артефакт: вид по шаблону нового имени.
                let kind = y.as_deref().map(|y| self.w.art_kind_of(y));
                let Some(it) = id
                    .and_then(|id| self.item_any_mut(id))
                    .filter(|i| i.kind > 7)
                else {
                    return String::new();
                };
                let old = it.name.clone();
                if let Some(y) = y {
                    it.name = y;
                    if matches!(it.kind, 8 | 9)
                        && let Some(k) = kind
                    {
                        it.kind = k;
                    }
                }
                old
            }
            // Дрон: имя системы его артефакта-транклюкатора; с `y` — запись.
            Some(v @ Value::Dword(x)) if x & REF_MASK == REF_SHIP => {
                let y = a.get(1).map(|y| text(Some(y)));
                let Some(it) = Self::obj(v, REF_SHIP)
                    .and_then(|sid| self.w.ships.get_mut(&sid))
                    .and_then(|s| s.ai.drone.as_mut())
                    .and_then(|d| d.item.as_mut())
                else {
                    return String::new();
                };
                let old = it.name.clone();
                if let Some(y) = y {
                    it.name = y;
                }
                old
            }
            Some(v @ (Value::Int(_) | Value::Dword(_))) if (0..256).contains(&v.as_i64()) => {
                super::item_kind_name(v.as_i64() as u8).unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    /// `DropScriptItem(корабль, предмет)`: предмет корабля в обычном космосе — и надетый — выбрасывается как у
    /// `DropItem` ([`World::script_drop`]), и при запрете выброса; запрет возвращается предмету всегда.
    fn drop_script_item(&mut self, sid: ShipId, id: u32) {
        let own = self.w.ships.get(&sid).is_some_and(|s| {
            s.in_space() && (s.gear.equipment.iter().chain(&s.gear.artifacts)).any(|i| i.id == id)
        });
        if own
            && self.w.script_drop(sid, id)
            && let Some(it) = self.item_any_mut(id)
        {
            it.no_drop = true;
        }
    }

    /// `InjectAnswer(имя, ответ, данные[, код])`: строка-ответ в открытое меню игрока скриптов.
    fn inject_answer(&mut self, a: &[Value]) -> Res {
        if a.len() < 3 {
            return Err(few("InjectAnswer"));
        }
        let Some((script, dialog)) = self.dialog_target(&text(a.first())) else {
            return Ok(Value::Empty);
        };
        let code = text(a.get(3));
        let inj = crate::talk::third::Inject {
            script,
            dialog,
            text: String::new(),
            answer: text(a.get(1)),
            prio: 0,
            replace: false,
            data: a[2].as_i64() as u32,
            code: (!code.is_empty()).then_some((self.script, code)),
        };
        // Из третьего блока, при сборке меню: сразу строкой и ещё раз вставкой.
        if let Some(now) = &mut self.w.script_flow.third_now {
            now.push(inj.clone());
            self.w.dialog_injects.push(inj);
            return Ok(Value::Empty);
        }
        // При сборке новой реплики прежнее окно ещё открыто, но будет
        // заменено результатом блока. Вставка принадлежит новой реплике.
        if let Some(buf) = &mut self.dialog
            && buf.reply >= 0
        {
            buf.answers
                .push(crate::scripts::DialogChoice::Inject(Box::new(inj)));
        } else {
            self.w.inject_answer_now(inj);
        }
        Ok(Value::Empty)
    }

    /// `CustomEther(картинка, вид, ключ, текст[, о1[, о2[, о3]]])`: эфир со своей картинкой; итог 1 —
    /// сообщение поставлено.
    fn custom_ether(&mut self, a: &[Value]) -> Res {
        if a.len() < 3 {
            return Err(few("CustomEther"));
        }
        let pic = text(a.first());
        Ok(self.ether(Some(pic), &a[1..]))
    }
}
