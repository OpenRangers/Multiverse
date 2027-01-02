//! Счётные предметы и протоплазма — стопки: у записи есть число в стопке, вес и
//! цена выводятся из него.
//!
//! - **Вес** = вес единицы · число после любой операции. Вес единицы: протоплазма (69) — 1, счётный (75) —
//!   цифры строки `Items.CustomCountables.<блок>.UnitSize`; нет строки или цифр — 1. У протоплазмы число и есть
//!   вес — отдельного поля движок не ведёт (равносильно: вес единицы у неё всегда 1).
//! - **Цена** — своя сумма стопки: новая — счётный 1, протоплазма 10 за единицу; слияние складывает, деление —
//!   `max(1, Round(цена / число · m))` новой части, `max(1, цена − новая)` остатку.
//! - **Слияние**: тот же вид и блок, не сам предмет; у протоплазмы — и та же серия. Слитая запись уничтожается.
//! - **Деление**: `m = min(число, k)` единиц — новая стопка с новым номером, без «россыпи»; у безымянного предмета
//!   скрипта новая часть — тоже безымянный предмет того же скрипта (свободная безымянная запись без предмета или
//!   новая; «можно продать», тексты, числа и строки — копия).

use crate::econ::rd;
use crate::model::*;

/// Протоплазма и счётный предмет по конфигу (`t_UselessCountableItem`).
pub use crate::item_look::{COUNTABLE, PROTOPLASM};
/// Владелец новой стопки: доминаторы у протоплазмы, «необитаемо» у счётного.
const OWNER_DOM: u8 = 5;
const OWNER_EMPTY: u8 = 6;

/// Стопка: протоплазма или счётный предмет.
pub fn is_stack(kind: u8) -> bool {
    kind == PROTOPLASM || kind == COUNTABLE
}

impl GearItem {
    /// Дальность прыжка двигателя: байт предмета — со знаком.
    pub fn jump_range(&self) -> i32 {
        i32::from(self.jump as i8)
    }

    /// Мощность сканера: байт предмета — со знаком.
    pub fn scan_level(&self) -> i32 {
        i32::from(self.scanner as i8)
    }

    /// Запрет выброса числом: 0 — нет, 1 — обычный, больше — со своим текстом окна.
    pub fn drop_ban(&self) -> u8 {
        if self.no_drop {
            self.no_drop_n.max(1)
        } else {
            0
        }
    }

    pub fn set_drop_ban(&mut self, n: u8) {
        self.no_drop = n != 0;
        self.no_drop_n = if n > 1 { n } else { 0 };
    }

    /// Флаг предмета в космосе (`look::SpaceItem::flag`): «россыпь» стопки или «естественный» товара.
    pub fn space_flag(&self) -> bool {
        (is_stack(self.kind) || self.kind <= 7) && self.scatter
    }

    /// Число в стопке: у счётного — своё поле, у протоплазмы — вес (вес единицы 1).
    pub fn stack_n(&self) -> i32 {
        if self.kind == COUNTABLE {
            self.count
        } else {
            self.size
        }
    }

    /// Число := `n`, вес := `unit · n`.
    pub fn set_stack_n(&mut self, n: i32, unit: i32) {
        if self.kind == COUNTABLE {
            self.count = n;
        }
        self.size = unit.saturating_mul(n);
    }
}

/// Можно ли слить стопку `b` в `a`.
pub fn can_merge(a: &GearItem, b: &GearItem) -> bool {
    is_stack(a.kind)
        && a.id != b.id
        && a.kind == b.kind
        && a.name == b.name
        && (a.kind != PROTOPLASM || a.dom_series == b.dom_series)
}

/// Слить `b` в `a`: число и цена складываются, вес — по числу. `b` уничтожает вызывающий.
pub fn merge(a: &mut GearItem, b: &GearItem, unit: i32) {
    let n = a.stack_n().saturating_add(b.stack_n());
    a.set_stack_n(n, unit);
    a.price = a.price.saturating_add(b.price);
}

/// Отделить `k` единиц от `a` новой стопкой с номером `id`: цена пропорционально, обе части не меньше 1. Своё имя,
/// запрет выброса и признак уничтожения новой части не переходят.
pub fn split(a: &mut GearItem, k: i32, unit: i32, id: u32) -> GearItem {
    let n = a.stack_n();
    let m = n.min(k).max(0);
    let mut b = a.clone();
    b.id = id;
    b.scatter = false;
    b.installed = false;
    b.target = (0, 0);
    b.custom_name.clear();
    b.set_drop_ban(0);
    b.destroy = 0;
    b.price = rd(f64::from(a.price) / f64::from(n.max(1)) * f64::from(m)).max(1);
    b.set_stack_n(m, unit);
    a.price = (i64::from(a.price) - i64::from(b.price)).max(1) as i32;
    a.set_stack_n(n - m, unit);
    b
}

/// Слить стопку `it` с первой годной записью `list`; `true` — слито (`it` уничтожает вызывающий).
pub fn merge_first(list: &mut [GearItem], it: &GearItem, unit: i32) -> bool {
    match list.iter_mut().find(|x| !x.installed && can_merge(x, it)) {
        Some(x) => {
            merge(x, it, unit);
            true
        }
        None => false,
    }
}

/// Вес единицы по строке `UnitSize`: цифры строки; нет цифр — 1.
fn unit_of(s: Option<&str>) -> i32 {
    let digits: String = s
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    digits.parse::<i32>().ok().filter(|n| *n > 0).unwrap_or(1)
}

impl World {
    /// Вес единицы стопки: протоплазма — 1, счётный — `UnitSize` блока (нет — 1); не стопка — 1.
    pub fn unit_size(&self, it: &GearItem) -> i32 {
        if it.kind != COUNTABLE {
            return 1;
        }
        unit_of(
            self.lines_opt(&format!("Items.CustomCountables.{}.UnitSize", it.name))
                .as_deref(),
        )
    }

    /// Новая стопка счётного предмета блока `block`: `n` единиц, цена `n`,
    /// «необитаемо», состояние 0, сломан; новый номер.
    pub(crate) fn new_countable(&mut self, block: &str, n: i32, scatter: bool) -> GearItem {
        let mut it = GearItem {
            id: self.take_item_id(),
            kind: COUNTABLE,
            name: block.to_string(),
            owner: OWNER_EMPTY,
            price: n.max(0),
            broken: true,
            scatter,
            ..GearItem::default()
        };
        let unit = self.unit_size(&it);
        it.set_stack_n(n, unit);
        it
    }

    /// Новая стопка протоплазмы: `n` единиц серии `series`, цена `10 · n`, доминаторы.
    pub(crate) fn new_nodes(&mut self, n: i32, series: u8, scatter: bool) -> GearItem {
        GearItem {
            id: self.take_item_id(),
            kind: PROTOPLASM,
            size: n,
            price: n.max(0).saturating_mul(10),
            owner: OWNER_DOM,
            dom_series: series,
            broken: true,
            scatter,
            ..GearItem::default()
        }
    }

    /// Отделить `k` единиц от стопки `a`: новый номер из общего счётчика; у безымянного предмета скрипта новая
    /// часть — безымянный предмет того же скрипта.
    pub(crate) fn split_stack(&mut self, a: &mut GearItem, k: i32) -> GearItem {
        let unit = self.unit_size(a);
        let id = self.take_item_id();
        let b = split(a, k, unit, id);
        self.split_script_link(a.id, b.id);
        b
    }

    /// Связь скрипта у отделённой части: `from` — безымянный предмет скрипта.
    pub(crate) fn split_script_link(&mut self, from: u32, to: u32) {
        if from == 0 {
            return;
        }
        for rec in &mut self.ai.scripts.scripts {
            let Some(src) = rec
                .items
                .iter()
                .find(|l| l.id == from && l.name.is_empty())
                .cloned()
            else {
                continue;
            };
            let copy = mv_script::state::ScriptItemRec { id: to, ..src };
            match rec
                .items
                .iter_mut()
                .find(|l| l.id == 0 && l.name.is_empty())
            {
                Some(free) => *free = copy,
                None => rec.items.push(copy),
            }
            return;
        }
    }

    /// Стопку `it` в трюм корабля `sid`: «россыпь» снимается; слить с первой годной
    /// стопкой трюма, нет — в конец трюма. `Ok(Some(слитая))` — слитая запись, её уничтожение (событие 40) шлёт
    /// вызывающий; не стопка или нет корабля — `Err(it)`.
    pub(crate) fn stack_to_hold(
        &mut self,
        sid: ShipId,
        mut it: GearItem,
    ) -> Result<Option<GearItem>, Box<GearItem>> {
        if !is_stack(it.kind) {
            return Err(Box::new(it));
        }
        it.scatter = false;
        it.installed = false;
        it.target = (0, 0);
        let unit = self.unit_size(&it);
        let Some(s) = self.ships.get_mut(&sid) else {
            return Err(Box::new(it));
        };
        if merge_first(&mut s.gear.equipment, &it, unit) {
            Ok(Some(it))
        } else {
            s.gear.equipment.push(it);
            Ok(None)
        }
    }
}
