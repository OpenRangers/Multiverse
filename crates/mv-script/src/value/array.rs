//! Два способа обращения к одному массиву.
//! Числовой индекс идёт по порядку элементов. Для строк есть отдельный
//! указатель по именам, включая пустые. При повторе имени существенен
//! порядок вставок и удалений.

use super::{Value, Var};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    cmp::Ordering,
    collections::HashMap,
    ops::Deref,
    sync::{Arc, Mutex},
};

/// Массив скрипта — ссылка: присваивание, передача в функцию и вставка в другой
/// массив дают второго владельца того же массива ([`Array::share`]), правки одного видны другому.
///
/// `Clone` — отдельная глубокая копия (функция `copy`, копия мира): мир, снятый на откат, с живым ничего не делит.
/// Содержимое до первой записи общее (`Arc` внутри), поэтому и чтение, и копия дёшевы.
#[derive(Default)]
pub struct Array(Arc<Mutex<Body>>);

#[derive(Default)]
struct Body {
    cells: Arc<Cells>,
    /// Ячейки, отданные параметрам `ref` идущих вызовов ([`Array::pin`]): метка и нынешний номер.
    pins: Vec<(u32, usize)>,
    /// Самая длинная цепочка владельцев над массивом ([`Array::nest`]).
    rank: u8,
}

const NEST_MAX: u8 = 32;
/// Ячеек в одной копии или записи массива вместе с вложенными, не больше: общий массив разворачивается у каждого
/// владельца.
const WEIGHT_MAX: usize = 4_000_000;

thread_local! {
    /// Запись массива ([`Serialize`]): вложенность сейчас и сколько ячеек уже записано.
    static WRITTEN: std::cell::Cell<(u32, usize)> = const { std::cell::Cell::new((0, 0)) };
}

#[derive(Default, PartialEq)]
struct Cells {
    vars: Vec<Var>,
    names: Vec<usize>,
}

/// Перед записью в снятое содержимое: вложенные массивы остаются общими.
impl Clone for Cells {
    fn clone(&self) -> Self {
        Self {
            vars: self.vars.iter().map(Var::share).collect(),
            names: self.names.clone(),
        }
    }
}

/// Содержимое массива на миг взятия; дальнейшие правки массива его не меняют.
pub struct Items(Arc<Cells>);

impl Deref for Items {
    type Target = [Var];
    fn deref(&self) -> &[Var] {
        &self.0.vars
    }
}

thread_local! {
    /// Массивы, уже скопированные этой копией состояния скриптов: адрес прежнего → новый ([`keep_links`]).
    static COPIES: RefCell<Option<HashMap<usize, Array>>> = const { RefCell::new(None) };
}

/// Копирование `f` как одно целое: два владельца одного массива и в копии владеют одним массивом.
pub(crate) fn keep_links<T>(f: impl FnOnce() -> T) -> T {
    let outer = COPIES.with(|c| c.replace(Some(HashMap::new())));
    let r = f();
    COPIES.with(|c| *c.borrow_mut() = outer);
    r
}

impl Clone for Array {
    fn clone(&self) -> Self {
        let key = Arc::as_ptr(&self.0).addr();
        let done = COPIES.with(|c| {
            c.borrow()
                .as_ref()
                .and_then(|m| m.get(&key).map(Self::share))
        });
        if let Some(a) = done {
            return a;
        }
        let items = self.items();
        let cells = if items.iter().any(|v| matches!(v.value, Value::Array(_))) {
            Arc::new(Cells {
                vars: items.to_vec(),
                names: items.0.names.clone(),
            })
        } else {
            items.0
        };
        let new = Self::own(cells);
        COPIES.with(|c| {
            if let Some(m) = c.borrow_mut().as_mut() {
                m.insert(key, new.share());
            }
        });
        new
    }
}

impl PartialEq for Array {
    fn eq(&self, other: &Self) -> bool {
        self.same(other) || self.items().0 == other.items().0
    }
}

impl std::fmt::Debug for Array {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.items().fmt(f)
    }
}

// При совпадении останавливаемся именно на проверенной середине.
// Для нового элемента это позиция вставки ПЕРЕД найденным.
fn position(vars: &[Var], names: &[usize], key: &str) -> Result<usize, usize> {
    let (mut lo, mut hi) = (0, names.len());
    while lo < hi {
        let mid = lo + (hi - lo - 1) / 2;
        match vars[names[mid]].name.as_str().cmp(key) {
            Ordering::Less => lo = mid + 1,
            Ordering::Greater => hi = mid,
            Ordering::Equal => return Ok(mid),
        }
    }
    Err(lo)
}

fn build_index(vars: &[Var]) -> Vec<usize> {
    if vars.is_empty() {
        return Vec::new();
    }
    // newarray может содержать до миллиона безымянных элементов.
    // Вставка в нижнюю середину для одинаковых имён даёт слева
    // чётные индексы по возрастанию, справа нечётные в обратном
    // порядке, за ними первый элемент. Строим это за один проход.
    let n = vars.len();
    if vars.iter().all(|v| v.name == vars[0].name) {
        return (2..n)
            .step_by(2)
            .chain((1..n).step_by(2).rev())
            .chain([0])
            .collect();
    }
    let mut names = Vec::with_capacity(n);
    for (i, v) in vars.iter().enumerate() {
        let at = position(vars, &names, &v.name).unwrap_or_else(|at| at);
        names.insert(at, i);
    }
    names
}

/// Переменная кода при совпадении имён ищется по тому же порядку, что и элемент массива.
pub(crate) fn named_mut<'a>(vars: &'a mut [Var], name: &str) -> Option<&'a mut Value> {
    let mut matches = vars.iter().enumerate().filter(|(_, v)| v.name == name);
    let (mut i, _) = matches.next()?;
    if matches.next().is_some() {
        let index = build_index(vars);
        i = index[position(vars, &index, name).ok()?];
    }
    Some(&mut vars[i].value)
}

impl From<Vec<Var>> for Array {
    fn from(vars: Vec<Var>) -> Self {
        let names = build_index(&vars);
        Self::own(Arc::new(Cells { vars, names }))
    }
}

impl FromIterator<Var> for Array {
    fn from_iter<I: IntoIterator<Item = Var>>(it: I) -> Self {
        Vec::from_iter(it).into()
    }
}

impl Array {
    /// Включая корень с рангом 0, как при записи.
    pub(crate) const MAX_LEVELS: usize = NEST_MAX as usize + 1;

    fn own(cells: Arc<Cells>) -> Self {
        let new = Self(Arc::new(Mutex::new(Body {
            cells,
            pins: Vec::new(),
            rank: 0,
        })));
        new.raise_cells(1);
        new
    }

    /// Массив вставляется в `owner`: `false` — вложенность вышла бы за [`NEST_MAX`].
    pub(crate) fn nest(&self, owner: &Self) -> bool {
        let rank = owner.0.lock().unwrap().rank;
        self.raise(rank + 1)
    }

    fn raise(&self, rank: u8) -> bool {
        if rank > NEST_MAX {
            return false;
        }
        if self.0.lock().unwrap().rank >= rank {
            return true;
        }
        // Не помечаем недопустимую вставку как проверенную при следующей попытке.
        if !self.raise_cells(rank + 1) {
            return false;
        }
        let mut b = self.0.lock().unwrap();
        b.rank = b.rank.max(rank);
        true
    }

    fn raise_cells(&self, rank: u8) -> bool {
        (self.items().iter()).all(|v| match &v.value {
            Value::Array(a) => a.raise(rank),
            _ => true,
        })
    }

    /// Ячеек вместе с вложенными, каждая у каждого владельца, больше [`WEIGHT_MAX`].
    pub(crate) fn heavy(&self) -> bool {
        let (mut n, mut todo) = (0, vec![self.share()]);
        while let Some(a) = todo.pop() {
            let items = a.items();
            n += items.len() + 1;
            if n > WEIGHT_MAX {
                return true;
            }
            todo.extend(items.iter().filter_map(|v| match &v.value {
                Value::Array(a) => Some(a.share()),
                _ => None,
            }));
        }
        false
    }

    /// Ещё один владелец того же массива.
    pub fn share(&self) -> Self {
        Self(self.0.clone())
    }

    /// Тот же самый массив, а не равный.
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn items(&self) -> Items {
        Items(self.0.lock().unwrap().cells.clone())
    }

    pub fn len(&self) -> usize {
        self.0.lock().unwrap().cells.vars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    // Блокировка — только на саму правку ячеек: ни кода скрипта, ни других массивов под ней нет.
    fn edit<T>(&self, f: impl FnOnce(&mut Cells) -> T) -> T {
        f(Arc::make_mut(&mut self.0.lock().unwrap().cells))
    }

    /// Следить за ячейкой `i`: ссылка на элемент идёт за ним, когда его номер сменился.
    pub(crate) fn pin(&self, i: usize) -> u32 {
        let pins = &mut self.0.lock().unwrap().pins;
        let id = pins.last().map_or(0, |p| p.0 + 1);
        pins.push((id, i));
        id
    }

    /// Снять метку [`Array::pin`]; `None` — элемента больше нет.
    pub(crate) fn unpin(&self, id: u32) -> Option<usize> {
        let pins = &mut self.0.lock().unwrap().pins;
        let at = pins.iter().position(|p| p.0 == id)?;
        Some(pins.remove(at).1)
    }

    /// Номера ячеек сменились: `f` — новый номер, `None` — ячейки больше нет.
    fn move_pins(&self, f: impl Fn(usize) -> Option<usize>) {
        self.0.lock().unwrap().pins.retain_mut(|p| {
            f(p.1).is_some_and(|i| {
                p.1 = i;
                true
            })
        });
    }

    pub fn index_of(&self, key: &str) -> Option<usize> {
        let a = self.items().0;
        position(&a.vars, &a.names, key).ok().map(|i| a.names[i])
    }

    /// Правка одной ячейки `i`: `f` идёт вне блокировки, ей можно читать и этот массив.
    pub(crate) fn edit_value<T>(&self, i: usize, f: impl FnOnce(&mut Value) -> T) -> T {
        let mut v = self.items()[i].value.share();
        let r = f(&mut v);
        self.edit(|a| a.vars[i].value = v);
        r
    }

    /// Достижим ли `other` из этого массива (он сам или вложенный).
    pub(crate) fn holds(&self, other: &Self) -> bool {
        // Общий массив проверяется один раз, сколько бы владельцев у него ни было.
        let (mut seen, mut todo) = (std::collections::HashSet::new(), vec![self.share()]);
        while let Some(a) = todo.pop() {
            if a.same(other) {
                return true;
            }
            if seen.insert(Arc::as_ptr(&a.0).addr()) {
                todo.extend(a.items().iter().filter_map(|v| match &v.value {
                    Value::Array(a) => Some(a.share()),
                    _ => None,
                }));
            }
        }
        false
    }

    /// Содержимое берётся у `other`, владельцы прежние: функция API заполнила массив-аргумент.
    pub fn refill(&self, other: &Self) {
        if !self.same(other) {
            let cells = other.items().0;
            let rank = {
                let mut b = self.0.lock().unwrap();
                b.cells = cells;
                b.rank
            };
            self.raise_cells(rank + 1);
            self.move_pins(|_| None);
        }
    }

    /// Стереть содержимое вместе с вложенными массивами — у всех их владельцев.
    pub(crate) fn wipe(&self) {
        let old = std::mem::take(&mut *self.0.lock().unwrap()).cells;
        for v in &old.vars {
            if let Value::Array(a) = &v.value {
                a.wipe();
            }
        }
    }

    pub(crate) fn push(&self, v: Var) {
        self.edit(|a| {
            let at = position(&a.vars, &a.names, &v.name).unwrap_or_else(|at| at);
            a.names.insert(at, a.vars.len());
            a.vars.push(v);
        });
    }

    pub(crate) fn remove(&self, i: usize) {
        self.edit(|a| {
            a.vars.remove(i);
            // Нельзя строить заново, иначе повторяющиеся имена переедут.
            a.names.retain_mut(|n| match (*n).cmp(&i) {
                Ordering::Less => true,
                Ordering::Equal => false,
                Ordering::Greater => {
                    *n -= 1;
                    true
                }
            });
        });
        self.move_pins(|n| (n != i).then(|| n - usize::from(n > i)));
    }

    /// Размер внешнего уровня; новые ячейки — отдельные копии `blank`.
    pub(crate) fn resize(&self, len: usize, blank: &Value) {
        let cell = || Var {
            name: String::new(),
            value: blank.clone(),
        };
        if len == self.len() {
            return;
        }
        self.move_pins(|i| (i < len).then_some(i));
        let named = self.edit(|a| {
            if len < a.vars.len() {
                a.vars.truncate(len);
                a.names.retain(|&i| i < len);
            } else if a.vars.iter().all(|v| v.name.is_empty()) {
                a.vars.resize_with(len, cell);
                a.names = build_index(&a.vars);
            } else {
                return true;
            }
            false
        });
        if named {
            while self.len() < len {
                self.push(cell());
            }
        }
    }
    // ArraySort и ArraySortPartial меняют элементы местами, но оставляют
    // указатель имён привязанным к прежним позициям.
    pub(crate) fn swap(&self, i: usize, j: usize) {
        self.edit(|a| a.vars.swap(i, j));
        self.move_pins(|n| {
            Some(if n == i {
                j
            } else if n == j {
                i
            } else {
                n
            })
        });
    }
}

impl Serialize for Array {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        #[derive(Serialize)]
        struct Entry<'a> {
            name: &'a str,
            value: &'a Value,
            #[serde(skip_serializing_if = "Option::is_none")]
            name_order: Option<&'a [usize]>,
        }
        // Общий массив пишется у каждого владельца целиком: после загрузки массивы раздельны.
        let items = self.items();
        let (depth, n) = WRITTEN.get();
        // Включая массивы из внешнего слепка, не прошедшие nest. На уровень массива
        // уходит три уровня JSON, у чтения сохранений предел 128.
        if depth > u32::from(NEST_MAX) {
            return Err(serde::ser::Error::custom("слишком глубокий массив скрипта"));
        }
        let n = if depth == 0 { 0 } else { n } + items.len() + 1;
        if n > WEIGHT_MAX {
            return Err(serde::ser::Error::custom("массив скрипта слишком велик"));
        }
        WRITTEN.set((depth + 1, n));
        // Вложенность снимается и при ошибке посреди записи.
        struct Up;
        impl Drop for Up {
            fn drop(&mut self) {
                let (depth, n) = WRITTEN.get();
                WRITTEN.set((depth - 1, n));
            }
        }
        let _up = Up;
        let names = &items.0.names;
        let mut seq = s.serialize_seq(Some(items.len()))?;
        let mut order = (*names != build_index(&items)).then_some(names.as_slice());
        for v in items.iter() {
            // Ссылка на экземпляр после загрузки пуста.
            let value = if matches!(v.value, Value::Instance(_)) {
                &Value::Kind(8)
            } else {
                &v.value
            };
            seq.serialize_element(&Entry {
                name: &v.name,
                value,
                name_order: order.take(),
            })?;
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for Array {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Entry {
            name: String,
            value: Value,
            name_order: Option<Vec<usize>>,
        }
        let mut entries = Vec::<Entry>::deserialize(d)?;
        let order = entries.first_mut().and_then(|e| e.name_order.take());
        let vars: Vec<_> = entries
            .into_iter()
            .map(|e| Var {
                name: e.name,
                value: e.value,
            })
            .collect();
        let Some(names) = order else {
            return Ok(vars.into());
        };
        // После ArraySort важна именно перестановка, даже если имена уже не упорядочены.
        let mut seen = vec![false; vars.len()];
        if names.len() != vars.len()
            || names
                .iter()
                .any(|&i| i >= vars.len() || std::mem::replace(&mut seen[i], true))
        {
            return Err(serde::de::Error::custom("нарушен порядок имён массива"));
        }
        Ok(Self::own(Arc::new(Cells { vars, names })))
    }
}
