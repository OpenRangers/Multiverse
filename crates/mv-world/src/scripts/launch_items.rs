//! Предметы скрипта при запуске: по записям предметов файла по порядку, кроме
//! безымянных, — предмет по виду и типу записи и место по значению переменной места после начального кода: номер группы
//! (< 255), планета (магазин снаряжения), точка (космос звезды-начала точки со сдвигом от предметов звезды).

use super::tutorial::REF_PLACE;
use super::{REF_ITEM, REF_MASK, REF_PLANET};
use crate::ai::items::free_space;
use crate::model::*;
use mv_script::Value;
use mv_script::file::ScrItem;

/// `Si(a, b, з) = a + з mod (b − a + 1)`.
fn si(a: i32, b: i32, z: u32) -> i32 {
    a + (z % (b - a + 1).max(1) as u32) as i32
}

impl World {
    /// П. 11 запуска: предметы скрипта номер `script` по записям `defs`.
    pub(crate) fn launch_items(&mut self, script: usize, defs: &[ScrItem]) {
        for (i, d) in defs.iter().enumerate() {
            if d.name.is_empty() || d.kind == 5 {
                continue;
            }
            let Some(id) = self.launch_item(d) else {
                continue;
            };
            if let Some(r) = self
                .ai
                .scripts
                .scripts
                .get_mut(script)
                .and_then(|r| r.items.get_mut(i))
            {
                r.id = id;
            }
            let place = self.ai.scripts.scripts.get(script).and_then(|r| {
                r.init_vars
                    .iter()
                    .find(|v| v.name.eq_ignore_ascii_case(&d.place))
                    .map(|v| v.value.clone())
            });
            self.launch_item_place(script, i, d, id, place);
        }
    }

    /// Предмет записи `d` — вне кораблей (`AiWorld::script_items`); ошибка записи — строка журнала.
    fn launch_item(&mut self, d: &ScrItem) -> Option<u32> {
        let owner = if (0..=7).contains(&d.owner) {
            d.owner
        } else {
            6
        };
        let int = |v: i32| Value::Int(v);
        let made = match (d.kind, d.typ) {
            (0, t @ 0..=6) => self.script_call(
                "CreateEquipment",
                &[int(43 + t), int(d.weight), int(d.level), int(owner)],
            ),
            (1, t @ 0..=17) => self.script_call(
                "CreateEquipment",
                &[int(50 + t), int(d.weight), int(d.level), int(owner)],
            ),
            // Товар `t` при `t ≤ 4`, иначе `t − 1`; тип 5 — природные минералы.
            (2, t @ 0..=8) => self.script_call(
                "CreateGoods",
                &[
                    int(if t <= 4 { t } else { t - 1 }),
                    int(d.weight),
                    int(i32::from(t == 5)),
                ],
            ),
            (3, t @ 0..=31) => self.script_call("CreateArt", &[int(10 + t), int(owner)]),
            (4, _) => {
                let id = self.take_item_id();
                self.ai.script_items.insert(
                    id,
                    GearItem {
                        id,
                        kind: crate::item_look::USELESS,
                        size: 1,
                        owner: owner as u8,
                        name: d.config.clone(),
                        condition: 100.0,
                        ..GearItem::default()
                    },
                );
                Some(Value::Dword(REF_ITEM | id))
            }
            (k, t) => {
                self.script_log.push(format!(
                    "ScriptRun: предмет «{}» вида {k} типа {t} — ошибка записи{}",
                    d.name,
                    if (k, t) == (2, 9) {
                        " (протоплазма)"
                    } else {
                        ""
                    }
                ));
                None
            }
        };
        match made {
            Some(Value::Dword(x)) if x & REF_MASK == REF_ITEM && x & !REF_MASK != 0 => {
                Some(x & !REF_MASK)
            }
            _ => None,
        }
    }

    /// Место предмета `id` записи номер `i` по значению переменной места.
    fn launch_item_place(
        &mut self,
        script: usize,
        i: usize,
        d: &ScrItem,
        id: u32,
        place: Option<Value>,
    ) {
        let item = Value::Dword(REF_ITEM | id);
        match place {
            Some(Value::Dword(x)) if x & REF_MASK == REF_PLANET => {
                self.script_call("AddItemToShop", &[Value::Dword(x), item]);
            }
            Some(Value::Dword(x)) if x & REF_MASK == REF_PLACE => {
                if !matches!(d.kind, 0 | 1 | 3) {
                    self.script_log.push(format!(
                        "ScriptRun: предмет «{}» вида {} в точку — ошибка",
                        d.name, d.kind
                    ));
                    return;
                }
                let k = (x & !REF_MASK) as usize;
                let radius = self.place_def(script, k).map_or(0, |p| p.radius);
                let Some((star, x0, y0)) = self.script_place(script, k) else {
                    return;
                };
                let (x, y) = self.launch_spot(star, (x0, y0), i as u32, radius);
                self.script_call(
                    "DropItemInSystem",
                    &[
                        Value::Dword(super::REF_STAR | star),
                        item,
                        Value::Float(x),
                        Value::Float(y),
                    ],
                );
            }
            Some(v) if (0..255).contains(&v.as_i64()) => {
                self.launch_to_group(script, v.as_i64() as i32, id);
            }
            _ => self.script_log.push(format!(
                "ScriptRun: предмет «{}» — место «{}» не группа, не планета и не точка",
                d.name, d.place
            )),
        }
    }

    /// Точка в космосе: до 4 попыток `k`; предмет звезды ближе `√(16 − 2k)` — сдвиг от исходной точки на угол
    /// `Si(0, 360, G·D·(i + k + 1))` и радиус `Si(0, R, G·D·(i + k + 1 + 457)·341)`; после последней — без проверки.
    fn launch_spot(&self, star: StarId, (x0, y0): (f64, f64), i: u32, radius: i32) -> (f64, f64) {
        let items: Vec<(f64, f64)> = self
            .stars
            .get(&star)
            .map(|s| s.items.iter().map(|it| (it.x, it.y)).collect())
            .unwrap_or_default();
        let (g, d) = (self.ai.seed as u32, self.day);
        let (mut x, mut y) = (x0, y0);
        for k in 0..4u32 {
            let lim = f64::from(16 - 2 * k as i32).sqrt();
            if !items.iter().any(|&(a, b)| (a - x).hypot(b - y) < lim) {
                break;
            }
            let a = si(0, 360, g.wrapping_mul(d).wrapping_mul(i + k + 1));
            let r = si(
                0,
                radius.max(0),
                g.wrapping_mul(d)
                    .wrapping_mul(i + k + 1 + 457)
                    .wrapping_mul(341),
            );
            let t = f64::from(a).to_radians();
            x = x0 + t.sin() * f64::from(r);
            y = y0 - t.cos() * f64::from(r);
        }
        (x, y)
    }

    fn launch_to_group(&mut self, script: usize, g: i32, id: u32) {
        let ships: Vec<ShipId> = self
            .ai
            .scripts
            .scripts
            .get(script)
            .map(|r| {
                r.ships
                    .iter()
                    .filter(|x| x.group == g)
                    .map(|x| x.ship)
                    .filter(|k| self.ships.contains_key(k))
                    .collect()
            })
            .unwrap_or_default();
        let Some(&first) = ships.first() else {
            return;
        };
        let Some(it) = self.ai.script_items.get(&id).cloned() else {
            return;
        };
        let free = |w: &World, k: ShipId| w.ships.get(&k).map_or(0, free_space);
        if it.kind <= 7 {
            let n = it.size.max(0);
            if let Some(&k) = ships.iter().find(|&&k| n <= free(self, k)) {
                self.script_call("AddItemToShip", &[ship(k), Value::Dword(REF_ITEM | id)]);
                return;
            }
            self.ai.script_items.remove(&id);
            let mut rest = n;
            for &k in &ships {
                let part = free(self, k).max(0);
                self.give_goods(k, it.kind, part);
                rest += part;
            }
            self.give_goods(first, it.kind, rest);
            return;
        }
        let to = ships
            .iter()
            .copied()
            .find(|&k| free(self, k) >= it.size)
            .unwrap_or(first);
        self.script_call("AddItemToShip", &[ship(to), Value::Dword(REF_ITEM | id)]);
        if !(8..=41).contains(&it.kind) {
            self.launch_wear(to, id);
        }
    }

    /// `n` единиц товара `kind` в трюм корабля `k` по текущей средней цене галактики.
    fn give_goods(&mut self, k: ShipId, kind: u8, n: i32) {
        if n <= 0 {
            return;
        }
        let price = i64::from(self.price_bounds()[usize::from(kind)].mid) * i64::from(n);
        if let Some(s) = self.ships.get_mut(&k) {
            let c = &mut s.ai.cargo[usize::from(kind)];
            c.count = c.count.saturating_add(n as u32);
            c.cost = c.cost.wrapping_add(price as i32);
            s.gear.cargo = s.gear.cargo.saturating_add(n as u32);
        }
    }

    /// «Надевается»: предмет `id` в трюме корабля `k` — на место, если для него есть свободный слот (корпус —
    /// когда корпуса нет, снаряжение 43…49 — когда такого не надето, орудие — когда есть свободное гнездо).
    fn launch_wear(&mut self, k: ShipId, id: u32) {
        let slots = self
            .ships
            .get(&k)
            .map(|s| usize::from(self.slot_counts(s).weapons));
        let Some(s) = self.ships.get_mut(&k) else {
            return;
        };
        let Some(pos) = s.gear.equipment.iter().position(|i| i.id == id) else {
            return;
        };
        let kind = s.gear.equipment[pos].kind;
        let on = |f: &dyn Fn(u8) -> bool| {
            s.gear
                .equipment
                .iter()
                .filter(|i| i.installed && f(i.kind))
                .count()
        };
        let free = match kind {
            crate::speed::HULL => false,
            43..=49 => on(&|x| x == kind) == 0,
            50..=68 => on(&|x| (50..=68).contains(&x)) < slots.unwrap_or(0),
            _ => false,
        };
        if free {
            s.gear.equipment[pos].installed = true;
            self.fit_gear(k);
        }
    }
}

fn ship(k: ShipId) -> Value {
    Value::Dword(super::REF_SHIP | k)
}
