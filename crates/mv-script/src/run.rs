mod ansi;
mod builtins;
pub mod classes;
pub use builtins::array_change;

/// Встроенные вызовы для описи: до обработчика мира они не доходят.
pub fn known_builtin(name: &str) -> bool {
    builtins::known(name) || name == "ExecuteCodeFromString"
}
use crate::host::ScriptHost;
use crate::lang::{Expr, FuncDef, Stmt, lazy};
use crate::value::{Array, Value, Var, float_text, named_mut, r24};
use crate::{Result, ScriptError};
use std::sync::Arc;

/// Чем кончился оператор.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Normal,
    Break,
    Continue,
    Exit,
}

const LOOP_LIMIT: u32 = 1_000_000;

/// Пределы одной единицы работы — кода вместе со всем, что он вызвал через мир (события предметов, запуск функций): у
/// каждого такого вызова свой [`Ctx`], и своих счётчиков ему мало. Вложенность, число исполнений, витки и память строк.
const UNIT_DEPTH: u32 = 64;
/// Вложенность функций, состояний и кода из строк по всей единице работы: предел [`DEPTH_LIMIT`] каждый [`Ctx`] считает от
/// нуля.
const UNIT_CALLS: u32 = 128;
const UNIT_RUNS: u32 = 1_000_000;
const UNIT_STEPS: u64 = 20_000_000;
const UNIT_BYTES: usize = 256 << 20;
/// Длина строки скрипта, не больше.
const STR_MAX: usize = 1 << 20;

#[derive(Clone, Copy, Default)]
struct Unit {
    depth: u32,
    calls: u32,
    runs: u32,
    steps: u64,
    bytes: usize,
}

thread_local! {
    static UNIT: std::cell::Cell<Unit> = const {
        std::cell::Cell::new(Unit { depth: 0, calls: 0, runs: 0, steps: 0, bytes: 0 })
    };
}

/// Исполнение внутри единицы работы; снимается и при ошибке, и при панике.
struct Nest;

/// Работа встроенной функции тоже входит в лимит вызвавшего её кода.
/// Прямой вызов вне интерпретатора ограничен наравне с единицей работы.
pub fn charge_native_steps(steps: u64) -> bool {
    let mut u = UNIT.get();
    if u.depth == 0 {
        return steps <= UNIT_STEPS;
    }
    if steps > UNIT_STEPS.saturating_sub(u.steps) {
        return false;
    }
    u.steps += steps;
    UNIT.set(u);
    true
}

impl Nest {
    fn enter() -> Result<Self> {
        let mut u = UNIT.get();
        if u.depth == 0 {
            u = Unit::default();
        }
        if u.depth >= UNIT_DEPTH || u.runs >= UNIT_RUNS || u.steps > UNIT_STEPS {
            return Err(ScriptError::Run(
                "код вызывает сам себя слишком глубоко или слишком много раз".into(),
            ));
        }
        u.depth += 1;
        u.runs += 1;
        UNIT.set(u);
        Ok(Self)
    }
}

impl Drop for Nest {
    fn drop(&mut self) {
        let mut u = UNIT.get();
        u.depth -= 1;
        UNIT.set(u);
    }
}

/// Вложенный код внутри единицы работы ([`UNIT_CALLS`]).
struct Call;

impl Call {
    fn enter() -> Option<Self> {
        let mut u = UNIT.get();
        if u.calls >= UNIT_CALLS {
            return None;
        }
        u.calls += 1;
        UNIT.set(u);
        Some(Self)
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        let mut u = UNIT.get();
        u.calls = u.calls.saturating_sub(1);
        UNIT.set(u);
    }
}

/// Новая строка скрипта длиной `n` байт — можно ли.
fn str_fits(n: usize) -> Result<()> {
    let mut u = UNIT.get();
    // Короткие строки не считаются: память держат длинные.
    if n > 1024 {
        u.bytes = u.bytes.saturating_add(n);
        UNIT.set(u);
    }
    if n > STR_MAX || u.bytes > UNIT_BYTES {
        return Err(ScriptError::Run("слишком длинная строка".into()));
    }
    Ok(())
}

fn array_index(vars: &Array, index: &Value) -> Result<usize> {
    match index {
        Value::Str(s) => vars.index_of(s),
        _ => usize::try_from(to_int(index))
            .ok()
            .filter(|&i| i < vars.len()),
    }
    .ok_or_else(|| ScriptError::Run(format!("индекс {} вне массива", text(index))))
}

/// Массив `v`, вставленный в `owner` или внутрь него самого, замкнул бы круг: такой вставляется копией.
fn no_cycle(v: Value, owner: Option<&Array>) -> Result<Value> {
    let (Value::Array(a), Some(o)) = (&v, owner) else {
        return Ok(v);
    };
    let copy = if a.holds(o) {
        Some(deep_copy(&v)?)
    } else {
        None
    };
    let v = copy.unwrap_or(v);
    match &v {
        Value::Array(a) if !a.nest(o) => {
            Err(ScriptError::Run("слишком глубоко вложенный массив".into()))
        }
        _ => Ok(v),
    }
}

/// Отдельная копия значения; массив, который развернулся бы в миллионы ячеек, не копируется.
fn deep_copy(v: &Value) -> Result<Value> {
    match v {
        Value::Array(a) if a.heavy() => {
            Err(ScriptError::Run("слишком большой массив для копии".into()))
        }
        v => Ok(v.clone()),
    }
}

/// Откуда взят аргумент вызова.
enum Origin<'e> {
    Var(&'e str),
    Cell(Array, usize),
    Field(classes::Member),
    /// Итог выражения: возвращать некуда.
    Temp,
}

/// Следить за ячейками аргументов на время вызова; `on` — за какими по счёту.
fn pin_cells(from: &[Origin], on: impl Fn(usize) -> bool) -> Vec<Option<u32>> {
    (from.iter().enumerate())
        .map(|(k, to)| match to {
            Origin::Cell(arr, i) if on(k) => Some(arr.pin(*i)),
            _ => None,
        })
        .collect()
}

/// Снять метки [`pin_cells`]: у ячеек — нынешний номер; ячейки больше нет — возвращать некуда.
fn unpin_cells(from: &mut [Origin], pins: Vec<Option<u32>>) {
    for (to, pin) in from.iter_mut().zip(pins) {
        if let (Origin::Cell(arr, i), Some(pin)) = (&mut *to, pin) {
            match arr.unpin(pin) {
                Some(now) => *i = now,
                None => *to = Origin::Temp,
            }
        }
    }
}

/// Предел вложенности вызовов функций языка и кода из строки (решение движка: без него код из строки, который зовёт
/// сам себя, обрушил бы стек сервера).
const DEPTH_LIMIT: u32 = 64;

/// Сохранённые ячейки и объявления одного кода сопоставляем по имени и номеру среди одноимённых.
fn merge_slots(dst: &mut Vec<Var>, src: Vec<Var>, replace: bool) {
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for v in src {
        let count = counts.entry(v.name.clone()).or_default();
        match dst.iter_mut().filter(|x| x.name == v.name).nth(*count) {
            Some(slot) if replace => slot.value = v.value,
            Some(_) => {}
            None => dst.push(v),
        }
        *count += 1;
    }
}

/// Контекст исполнения блока: общие переменные шаблона, локальные скрипта, переменные блока, корабль `CurShip`, хост.
pub struct Ctx<'a> {
    pub globals: &'a mut Vec<Var>,
    pub locals: &'a mut Vec<Var>,
    pub block: Vec<Var>,
    pub host: &'a mut dyn ScriptHost,
    /// Функции исполняемого кода: объявленные в нём на любой вложенности.
    funcs: Vec<Arc<FuncDef>>,
    init_funcs: Vec<Arc<FuncDef>>,
    /// Первые ячейки пар и объявлений кода из строки, видимость локальных скрипта.
    string_scope: Option<(usize, usize, bool)>,
    caught: Option<ScriptError>,
    classes: classes::Classes,
    steps: u32,
    depth: u32,
    temps: Option<std::collections::HashMap<usize, Value>>,
    /// Последний самостоятельный блок в контексте без хранилища у хоста.
    last_kinds: Option<(Option<usize>, Vec<Stmt>, Vec<u8>)>,
    /// Итоги действий выражений ([`Expr::Steps`]) и начало текущего выражения в них.
    slots: Vec<Value>,
    frame: usize,
    /// Параметры `ref` идущей функции и имена переданных им переменных.
    refs: Vec<(String, String)>,
    /// Ключ переменных идущего кода у хоста ([`ScriptHost::load_vars`]).
    key: Option<usize>,
    /// С какого номера в таблице идущего кода лежат переменные кода из строки: они не его.
    own_from: Option<usize>,
}

impl<'a> Ctx<'a> {
    pub fn new(
        globals: &'a mut Vec<Var>,
        locals: &'a mut Vec<Var>,
        host: &'a mut dyn ScriptHost,
    ) -> Self {
        Self {
            globals,
            locals,
            block: Vec::new(),
            host,
            funcs: Vec::new(),
            init_funcs: Vec::new(),
            string_scope: None,
            caught: None,
            classes: Default::default(),
            steps: 0,
            depth: 0,
            temps: None,
            last_kinds: None,
            slots: Vec::new(),
            frame: 0,
            refs: Vec::new(),
            key: None,
            own_from: None,
        }
    }

    pub fn bind_init(&mut self, init: &[Stmt]) {
        self.init_funcs.clear();
        crate::lang::funcs(init, &mut self.init_funcs);
        let block = std::mem::take(&mut self.block);
        self.declare(init);
        merge_slots(
            self.locals,
            std::mem::replace(&mut self.block, block),
            false,
        );
    }

    pub fn run_init(&mut self, code: &[Stmt]) -> Result<Flow> {
        self.bind_init(code);
        self.classes.init = true;
        self.block.clear();
        self.funcs.clear();
        let result = self.execute(code);
        self.classes.init = false;
        result
    }

    fn open_scope(&mut self, code: &[Stmt], saved: Vec<Var>) {
        self.block.clear();
        self.declare(code);
        merge_slots(&mut self.block, saved, true);
        self.funcs.clear();
        crate::lang::funcs(code, &mut self.funcs);
    }

    /// Код дня хранится в записи скрипта, состояния и диалоги — до загрузки. Переменные `vars` без объявления в коде
    /// заведены снаружи: они в той же таблице и видны коду из строки.
    pub fn run_saved(&mut self, code: &[Stmt], vars: &mut Vec<Var>) -> Result<Flow> {
        let saved = std::mem::take(vars);
        let (saved, given): (Vec<Var>, Vec<Var>) = {
            self.block.clear();
            self.declare(code);
            saved
                .into_iter()
                .partition(|v| self.block.iter().any(|x| x.name == v.name))
        };
        self.open_scope(code, saved);
        self.block.splice(0..0, given);
        let result = self.execute(code);
        *vars = std::mem::take(&mut self.block);
        result
    }

    pub fn run(&mut self, code: &[Stmt]) -> Result<Flow> {
        self.run_keyed(code, None)
    }

    /// То же с ключом переменных `key`: один текст кода бывает у нескольких привязок, а переменные у каждой свои.
    /// Без него ключ — в самом коде ([`Stmt::Scope`]).
    pub fn run_keyed(&mut self, code: &[Stmt], key: Option<usize>) -> Result<Flow> {
        let key = key.or(scope_key(code));
        let vars = key.map_or_else(Vec::new, |k| self.host.load_vars(k));
        self.open_scope(code, vars);
        self.key = key;
        let r = self.execute(code);
        self.key = None;
        if let Some(k) = key {
            let vars = std::mem::take(&mut self.block);
            self.host.store_vars(k, vars);
        }
        r
    }

    /// Перед вызовом мира: переменные идущего кода — хосту, вложенный запуск этого же кода начнёт с них и поправит их. Итог — переменные кода из строки, они
    /// остаются здесь; `None` — отдавать нечего. Вернуть — [`Self::unpark`].
    fn park(&mut self) -> Option<Vec<Var>> {
        let key = self.key?;
        let own_from = self.own_from;
        let table = self.code_table();
        let own = own_from.map_or_else(Vec::new, |n| table.split_off(n.min(table.len())));
        let vars = std::mem::take(table);
        match self.host.park_vars(key, vars) {
            Ok(()) => Some(own),
            Err(mut vars) => {
                vars.extend(own);
                *self.code_table() = vars;
                None
            }
        }
    }

    fn unpark(&mut self, parked: Option<Vec<Var>>) {
        if let Some(own) = parked {
            let mut vars = self.host.unpark_vars();
            vars.extend(own);
            *self.code_table() = vars;
        }
    }

    /// Таблица переменных самого кода: внутри функции `block` — её собственная.
    fn code_table(&mut self) -> &mut Vec<Var> {
        match &mut self.classes.top {
            Some((vars, _)) => vars,
            None => &mut self.block,
        }
    }

    fn execute(&mut self, code: &[Stmt]) -> Result<Flow> {
        let _nest = Nest::enter()?;
        self.caught = None;
        self.steps = 0;
        let sites = self.start_operators(code);
        let result = self.statements(code);
        self.finish_operators(code, sites);
        let mut u = UNIT.get();
        u.steps += u64::from(self.steps);
        UNIT.set(u);
        match result {
            Err(ScriptError::Stop) => Ok(Flow::Exit),
            result => result,
        }
    }

    fn declare(&mut self, code: &[Stmt]) {
        for stmt in code {
            match stmt {
                Stmt::Decl(ty, names) => {
                    for (name, _) in names {
                        self.block.push(Var {
                            name: name.clone(),
                            value: default_of(ty),
                        });
                    }
                }
                Stmt::Block(b) => self.declare(b),
                Stmt::Catch(a, _, b) | Stmt::Finally(a, b) => {
                    self.declare(std::slice::from_ref(a));
                    if let Stmt::Catch(_, Some((name, _)), _) = stmt {
                        self.block.push(Var {
                            name: name.clone(),
                            value: Value::Empty,
                        });
                    }
                    self.declare(std::slice::from_ref(b));
                }
                Stmt::If(_, a, b) => {
                    self.declare(std::slice::from_ref(a));
                    if let Some(b) = b {
                        self.declare(std::slice::from_ref(b));
                    }
                }
                Stmt::While(_, b) | Stmt::For(_, _, _, b) => self.declare(std::slice::from_ref(b)),
                _ => {}
            }
        }
    }

    fn statements(&mut self, code: &[Stmt]) -> Result<Flow> {
        for s in code {
            let f = self.stmt(s)?;
            if f != Flow::Normal {
                return Ok(f);
            }
        }
        Ok(Flow::Normal)
    }

    fn stmt(&mut self, s: &Stmt) -> Result<Flow> {
        match s {
            Stmt::Empty | Stmt::Scope(_) => Ok(Flow::Normal),
            Stmt::Decl(ty, names) => {
                for (n, init) in names {
                    if let Some(e) = init {
                        let value = assigned(&default_of(ty), self.eval(e)?)?;
                        if let Some(slot) = self.declared_slot(n, 0) {
                            *slot = value;
                        }
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Expr(e) => self.eval(e).map(|_| Flow::Normal),
            Stmt::Block(v) => {
                for s in v {
                    let f = self.stmt(s)?;
                    if f != Flow::Normal {
                        return Ok(f);
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::If(c, a, b) => {
                if self.condition(c)? {
                    self.stmt(a)
                } else if let Some(b) = b {
                    self.stmt(b)
                } else {
                    Ok(Flow::Normal)
                }
            }
            Stmt::While(c, body) => self.looped(&[], Some(c), &[], body),
            Stmt::For(i, c, st, body) => self.looped(i, c.as_ref(), st, body),
            Stmt::Throw(e) => {
                if let Some(e) = e {
                    let v = self.eval(e)?;
                    let msg = format!("ExceptionExpressionEC Exception: {}", text(&v));
                    Err(ScriptError::Thrown(v, msg))
                } else {
                    self.caught.take().map_or(Ok(Flow::Normal), Err)
                }
            }
            Stmt::Catch(body, name, handler) => {
                // Ловится только `throw`: ошибка исполнения проходит насквозь.
                let err = match self.stmt(body) {
                    Err(err @ ScriptError::Thrown(..)) => err,
                    other => return other,
                };
                if let Some((name, index)) = name
                    && let ScriptError::Thrown(v, _) = &err
                {
                    // В функции catch пишет туда же, куда связано имя, в блоке — в свою ячейку.
                    let slot = if self.classes.top.is_some() && self.string_scope.is_none() {
                        self.var_mut(name)
                    } else {
                        self.declared_slot(name, *index)
                    };
                    if let Some(slot) = slot {
                        *slot = assigned(slot, v.share())?;
                    }
                }
                self.caught = Some(err);
                self.stmt(handler)
            }
            Stmt::Finally(body, cleanup) => {
                let result = self.stmt(body);
                if !matches!(result, Ok(Flow::Normal) | Err(ScriptError::Thrown(..))) {
                    return result;
                }
                let flow = self.stmt(cleanup)?;
                if flow == Flow::Normal || result.is_err() {
                    result
                } else {
                    Ok(flow)
                }
            }
            Stmt::Break => Ok(Flow::Break),
            Stmt::Continue => Ok(Flow::Continue),
            Stmt::Exit => Ok(Flow::Exit),
            // Функция заведена в таблицу кода с начала его исполнения.
            Stmt::Func(_) => Ok(Flow::Normal),
        }
    }

    /// Операторы подряд до первого не обычного конца (`exit;`, `break;` вне цикла) — исполнение тела функции или кода
    /// из строки.
    fn body(&mut self, code: &[Stmt]) -> Result<()> {
        let outer = self.temps.replace(Default::default());
        self.declare(code);
        let caught = self.caught.take();
        let r = self.inner_body(code);
        self.caught = caught;
        self.temps = outer;
        r
    }

    fn inner_body(&mut self, code: &[Stmt]) -> Result<()> {
        self.depth += 1;
        let call = Call::enter();
        let mut r = if self.depth > DEPTH_LIMIT || call.is_none() {
            Err(ScriptError::Run(
                "слишком глубокая вложенность функций, состояний и кода из строки".into(),
            ))
        } else {
            Ok(())
        };
        if r.is_ok() {
            for st in code {
                match self.stmt(st) {
                    Ok(Flow::Normal) => {}
                    Ok(_) => break,
                    Err(e) => {
                        r = Err(e);
                        break;
                    }
                }
            }
        }
        self.depth -= 1;
        r
    }

    /// Функция кода по имени (последняя объявленная заслоняет прежние).
    fn func(&self, name: &str) -> Option<Arc<FuncDef>> {
        if let Some(f) = self.funcs.iter().rev().find(|f| f.name == name) {
            return Some(f.clone());
        }
        if self.block.iter().any(|v| v.name == name) {
            return None;
        }
        if self.classes.receiver.is_some()
            && let Some((_, funcs)) = &self.classes.top
            && let Some(f) = funcs.iter().rev().find(|f| f.name == name)
        {
            return Some(f.clone());
        }
        self.init_funcs
            .iter()
            .rev()
            .find(|f| f.name == name)
            .cloned()
    }

    /// Вызвать функцию языка со значениями аргументов: итог (`result`) и значения параметров после вызова (для
    /// параметров `ref`) — и у вызова, прерванного ошибкой. Переменные вызывающего кода функции не видны; общие и
    /// локальные скрипта — видны. `names` — имена переменных, переданных аргументами ([`ScriptHost::arg_names`]).
    pub fn call_func(
        &mut self,
        f: &FuncDef,
        vals: Vec<Value>,
        names: &[String],
    ) -> (Result<Value>, Vec<Value>) {
        // Функция другого скрипта — такой же вход в код, как блок: общий предел единицы работы.
        let _nest = match Nest::enter() {
            Ok(n) => n,
            Err(e) => return (Err(e), Vec::new()),
        };
        let names = (f.params.iter().zip(names))
            .filter(|(p, n)| p.by_ref() && !n.is_empty())
            .map(|(p, n)| (p.name.clone(), n.clone()))
            .collect();
        let names = std::mem::replace(&mut self.refs, names);
        let r = self.call_refs(f, vals);
        self.refs = names;
        let mut u = UNIT.get();
        u.steps += u64::from(self.steps);
        UNIT.set(u);
        r
    }

    /// То же; значения параметров — и у вызова, прерванного ошибкой. Не начался — их нет.
    fn call_refs(&mut self, f: &FuncDef, vals: Vec<Value>) -> (Result<Value>, Vec<Value>) {
        match self.param_table(f, vals) {
            Ok(table) => self.run_func(f, table),
            Err(e) => (Err(e), Vec::new()),
        }
    }

    /// Таблица переменных вызова: параметры и `result`.
    fn param_table(&mut self, f: &FuncDef, vals: Vec<Value>) -> Result<Vec<Var>> {
        if vals.len() > f.params.len() {
            return Err(ScriptError::Run(format!(
                "функция {}: аргументов {}, параметров {}",
                f.name,
                vals.len(),
                f.params.len()
            )));
        }
        let mut table = Vec::with_capacity(f.params.len() + 1);
        let mut vals = vals.into_iter();
        for p in &f.params {
            let value = match (vals.next(), &p.default) {
                // Значение приводится к объявленному виду.
                (Some(v), _) if p.by_ref() => v,
                (Some(v), _) => assigned(&default_of(&p.ty), v)?,
                (None, Some(e)) => cast(&default_of(&p.ty), self.eval(e)?),
                (None, None) if p.by_ref() => Value::Kind(10),
                (None, None) => default_of(&p.ty),
            };
            table.push(Var {
                name: p.name.clone(),
                value: if p.by_ref() {
                    value
                } else {
                    cast(&default_of(&p.ty), value)
                },
            });
        }
        table.push(Var {
            name: "result".into(),
            value: Value::Empty,
        });
        Ok(table)
    }

    fn run_func(&mut self, f: &FuncDef, table: Vec<Var>) -> (Result<Value>, Vec<Value>) {
        let n = f.params.len();
        let saved_block = std::mem::replace(&mut self.block, table);
        let mut own = Vec::new();
        crate::lang::funcs(&f.body, &mut own);
        let saved_funcs = std::mem::replace(&mut self.funcs, own);
        let mut saved = Some((saved_block, saved_funcs));
        let old_init = self.classes.init;
        let top = self.classes.top.is_none();
        if top {
            self.classes.top = saved.take();
        }
        if self.init_funcs.iter().any(|d| std::ptr::eq(d.as_ref(), f)) {
            self.classes.init = true;
        }
        let scope = self.string_scope.take();
        let r = self.body(&f.body);
        self.string_scope = scope;
        self.classes.init = old_init;
        let (saved_block, saved_funcs) = saved.unwrap_or_else(|| self.classes.top.take().unwrap());
        let table = std::mem::replace(&mut self.block, saved_block);
        self.funcs = saved_funcs;
        // Выход из функции стирает массивы её переменных и параметров без `ref` — у всех их владельцев.
        for (i, v) in table.iter().enumerate() {
            if let Value::Array(a) = &v.value
                && i != n
                && !f.params.get(i).is_some_and(|p| p.by_ref())
            {
                a.wipe();
            }
        }
        let r = r.map_err(|err| match err {
            ScriptError::Thrown(v, msg) => {
                ScriptError::Thrown(v, format!("Error in function {} ({msg})", f.name))
            }
            _ => err,
        });
        let mut vals: Vec<Value> = table.into_iter().map(|v| v.value).collect();
        let result = vals.swap_remove(n);
        vals.truncate(n);
        (r.map(|_| result), vals)
    }

    /// `ExecuteCodeFromString(текст [, имя, знач …] [, итог])`: код из строки — в таблице вызывающего
    /// кода, пары — свои переменные после связывания; нечётный хвост — имя переменной-итога.
    fn exec_string(&mut self, src: &Value, rest: &[Value]) -> Result<Value> {
        let src = text(src);
        let fail = |e: &ScriptError| {
            let head: String = src.chars().take(256).collect();
            let more = if src.chars().count() > 256 {
                " ..."
            } else {
                ""
            };
            ScriptError::Run(format!(
                "{e}\nError while executing code from string: {head}{more}"
            ))
        };
        let code = crate::lang::compile(&src).map_err(|e| fail(&e))?;
        let result = rest.last().filter(|_| rest.len() % 2 == 1).map(text);
        let (base, base_funcs) = (self.block.len(), self.funcs.len());
        for [n, v] in rest.as_chunks::<2>().0 {
            self.block.push(Var {
                name: text(n),
                value: v.share(),
            });
        }
        crate::lang::funcs(&code, &mut self.funcs);
        let visible = rest.is_empty() || (self.classes.init && self.depth == 0);
        let prev = self.string_scope.replace((base, self.block.len(), visible));
        let own_from = self.own_from;
        if self.classes.top.is_none() {
            self.own_from = own_from.or(Some(base));
        }
        let r = match self.body(&code) {
            Err(ScriptError::Stop) => Ok(()),
            r => r,
        };
        self.own_from = own_from;
        let value = r.and_then(|()| match result {
            Some(n) => self.block[base..]
                .iter()
                .rev()
                .find(|v| v.name == n)
                .map(|v| v.value.share())
                .ok_or_else(|| ScriptError::Run(format!("Var not found:{n}"))),
            None => Ok(Value::Empty),
        });
        self.string_scope = prev;
        self.block.truncate(base);
        self.funcs.truncate(base_funcs);
        value.map_err(|e| fail(&e))
    }

    /// Условие `if`, `while`, `for`; ссылка без цели — ошибка.
    fn condition(&mut self, e: &Expr) -> Result<bool> {
        let v = self.eval(e)?;
        if no_target(&v) {
            return Err(no_target_error("в условии"));
        }
        Ok(match v {
            Value::Array(_) => false,
            // Подключённые функции хост возвращает как Lib. У неподключённых остаётся Kind(6).
            Value::Lib(_) => true,
            _ => v.truthy(),
        })
    }

    fn looped(
        &mut self,
        init: &[Expr],
        cond: Option<&Expr>,
        step: &[Expr],
        body: &Stmt,
    ) -> Result<Flow> {
        for i in init {
            self.eval(i)?;
        }
        loop {
            self.steps += 1;
            if self.steps > LOOP_LIMIT {
                return Err(ScriptError::Run("слишком много витков цикла".into()));
            }
            if let Some(c) = cond
                && !self.condition(c)?
            {
                return Ok(Flow::Normal);
            }
            match self.stmt(body)? {
                Flow::Break => return Ok(Flow::Normal),
                Flow::Exit => return Ok(Flow::Exit),
                _ => {}
            }
            for s in step {
                self.eval(s)?;
            }
        }
    }

    fn declared_slot(&mut self, name: &str, index: usize) -> Option<&mut Value> {
        let vars = if let Some((_, start, _)) = self.string_scope {
            self.block.get_mut(start..)?
        } else if self.classes.init && self.classes.top.is_none() {
            self.locals.as_mut_slice()
        } else {
            self.block.as_mut_slice()
        };
        vars.iter_mut()
            .filter(|v| v.name == name)
            .nth(index)
            .map(|v| &mut v.value)
    }

    /// Переменная по имени: блок → локальные → общие (встроенные функции переменных не дают).
    fn var_mut(&mut self, name: &str) -> Option<&mut Value> {
        if let Some((base, _, visible)) = self.string_scope {
            let i = base.min(self.block.len());
            let (outer, own) = self.block.split_at_mut(i);
            if let Some(v) = own.iter_mut().rev().find(|v| v.name == name) {
                return Some(&mut v.value);
            }
            if visible && let Some(v) = self.locals.iter_mut().rev().find(|v| v.name == name) {
                return Some(&mut v.value);
            }
            return outer
                .iter_mut()
                .rev()
                .chain(self.globals.iter_mut().rev())
                .find(|v| v.name == name)
                .map(|v| &mut v.value);
        }
        if let Some(slot) = named_mut(&mut self.block, name) {
            return Some(slot);
        }
        if self.classes.receiver.is_some()
            && let Some((vars, _)) = &mut self.classes.top
            && let Some(v) = vars.iter_mut().find(|v| v.name == name)
        {
            return Some(&mut v.value);
        }
        if let Some(slot) = named_mut(self.locals, name) {
            return Some(slot);
        }
        self.globals
            .iter_mut()
            .find(|v| v.name == name)
            .map(|v| &mut v.value)
    }

    /// Вычислить выражение.
    pub fn eval(&mut self, e: &Expr) -> Result<Value> {
        Ok(match e {
            Expr::Int(v) => Value::Int(*v),
            Expr::Dword(v) => Value::Dword(*v),
            Expr::Float(v) => Value::Float(r24(*v)),
            Expr::Str(s) => Value::Str(s.clone()),
            Expr::Name(n) if let Some(m) = self.bound(n) => m.read()?,
            Expr::Name(n) if let Some(f) = self.func(n) => {
                Value::Kind(if f.bases.is_some() { 7 } else { 5 })
            }
            Expr::Name(n) => match self.var_mut(n).map(|v| v.share()) {
                Some(v) => v,
                // Переменная вида «функция» значения не хранит.
                None if n == "pi" => Value::Float(std::f64::consts::PI),

                None => self
                    .host
                    .constant(n)
                    .ok_or_else(|| ScriptError::Run(format!("нет связи с переменной {n}")))?,
            },
            Expr::Unary(op, a) => {
                let v = self.eval(a)?;
                if no_target(&v) {
                    return Err(no_target_error(&format!("под «{op}»")));
                }
                let v = unary(op, v);
                self.temporary(e, v, false)?
            }
            Expr::Binary(op, a, b) => {
                // Переменная слева читается, когда исполняется оператор, — после вызовов справа.
                let (x, y) = if lazy(a) {
                    let y = self.eval(b)?;
                    (self.eval(a)?, y)
                } else {
                    (self.eval(a)?, self.eval(b)?)
                };
                let r = binary(op, &x, &y).map_err(|r| match r {
                    // Само выражение — в журнал: по одному знаку действия место в моде не найти.
                    ScriptError::Run(t) if matches!(x, Value::Empty) => {
                        let left: String = format!("{a:?}").chars().take(160).collect();
                        ScriptError::Run(format!("{t}: {left}"))
                    }
                    r => r,
                })?;
                self.temporary(e, r, false)?
            }
            Expr::Steps(v) => self.steps_of(v)?,
            Expr::Tmp(k) => self.slots[self.frame + k].share(),
            Expr::Assign(target, value) => {
                let v = self.eval(value)?;
                self.edit_cell(target, |slot, owner| {
                    *slot = no_cycle(assigned(slot, v)?, owner)?;
                    Ok(slot.share())
                })?
            }
            Expr::Call(f, args) => {
                if let Expr::Name(name) = f.as_ref()
                    && builtins::known(name)
                    && self.bound(name).is_none()
                    && self.func(name).is_none()
                    && self.var_mut(name).is_none()
                {
                    // У функций ядра перед каждым вызовом итог пуст.
                    self.builtin(name, args)?
                } else {
                    self.call(e, f, args)?
                }
            }
            Expr::Index(a, i) => {
                let (arr, i) = self.cell(a, i)?;
                arr.items()[i].value.share()
            }
            Expr::Member(a, n) => self.member(a, n)?.1.read()?,
        })
    }

    /// Ячейка `a[i]`: сам массив и номер в нём; индекс считается первым.
    fn cell(&mut self, a: &Expr, i: &Expr) -> Result<(Array, usize)> {
        let index = self.eval(i)?;
        let Value::Array(v) = self.eval(a)? else {
            let name = match a {
                Expr::Name(n) => n.as_str(),
                _ => "<выражение>",
            };
            return Err(ScriptError::Run(format!("индекс не у массива {name}")));
        };
        let i = array_index(&v, &index)?;
        Ok((v, i))
    }

    /// Действия выражения в порядке свёртки; итог — последнее.
    fn steps_of(&mut self, steps: &[Expr]) -> Result<Value> {
        let outer = std::mem::replace(&mut self.frame, self.slots.len());
        let mut r = Ok(Value::Empty);
        for s in steps {
            r = self.eval(s);
            match &r {
                Ok(v) => self.slots.push(v.share()),
                Err(_) => break,
            }
        }
        self.slots.truncate(self.frame);
        self.frame = outer;
        r
    }

    /// Аргументы вызова: сперва посчитанные вызовами и операторами, переменные — последними.
    /// Вторым — откуда каждый взят: туда вернётся итог (`ref`, массив функции игры), индексы считаются один раз.
    fn args<'e>(&mut self, args: &'e [Expr]) -> Result<(Vec<Value>, Vec<Origin<'e>>)> {
        let mut vals = vec![Value::Empty; args.len()];
        let mut from: Vec<Origin<'e>> = args.iter().map(|_| Origin::Temp).collect();
        for late in [false, true] {
            for (i, e) in args.iter().enumerate() {
                if lazy(e) == late {
                    (vals[i], from[i]) = self.arg(e)?;
                }
            }
        }
        Ok((vals, from))
    }

    fn arg<'e>(&mut self, e: &'e Expr) -> Result<(Value, Origin<'e>)> {
        let member = match e {
            Expr::Index(a, i) => {
                let (arr, i) = self.cell(a, i)?;
                let v = arr.items()[i].value.share();
                return Ok((v, Origin::Cell(arr, i)));
            }
            Expr::Member(a, n) => self.member(a, n)?.1,
            Expr::Name(n) => match self.bound(n) {
                Some(m) => m,
                None => return Ok((self.eval(e)?, Origin::Var(n))),
            },
            _ => return Ok((self.eval(e)?, Origin::Temp)),
        };
        Ok((member.clone().read()?, Origin::Field(member)))
    }

    /// Имя переменной, переданной аргументом `e`: у параметра `ref` — исходной; не переменная — `None`.
    fn passed_name(&self, e: &Expr) -> Option<String> {
        let Expr::Name(n) = e else {
            return None;
        };
        let known = self.refs.iter().rev().find(|(q, _)| q == n);
        Some(known.map_or(n, |(_, s)| s).clone())
    }

    /// Вернуть в место аргумента значение `v`; `was` — каким оно ушло в вызов: не сменилось — место не трогается, его
    /// могли поправить внутри вызова напрямую. Ячейки или поля после вызова уже нет — ничего.
    fn put_back(&mut self, to: &Origin, was: &Value, v: Value) {
        let kept = match (was, &v) {
            (Value::Array(a), Value::Array(b)) => a.same(b),
            (a, b) => a == b,
        };
        if kept {
            return;
        }
        match to {
            Origin::Var(n) => {
                if let Some(slot) = self.var_mut(n) {
                    *slot = v;
                }
            }
            Origin::Cell(arr, i) if *i < arr.len() => {
                if let Ok(v) = no_cycle(v, Some(arr)) {
                    arr.edit_value(*i, |slot| *slot = v);
                }
            }
            Origin::Field(m) => m.set(v),
            Origin::Cell(..) | Origin::Temp => {}
        }
    }

    /// Вычислить индексы адресата по одному разу. Присваивание не расширяет массив.
    fn place(&mut self, target: &Expr) -> Result<&mut Value> {
        match target {
            Expr::Name(n) => {
                if self.func(n).is_some() {
                    return Err(ScriptError::Run(format!("Error assigning to function {n}")));
                }
                let var = self.var_mut(n);
                if matches!(var, Some(Value::Lib(_) | Value::Kind(5 | 6)))
                    || (var.is_none() && (builtins::known(n) || n == "Rnd"))
                {
                    return Err(ScriptError::Run(format!("Error assigning to function {n}")));
                }
                var.ok_or_else(|| ScriptError::Run(format!("нет связи с переменной {n}")))
            }
            _ => Err(ScriptError::Run("присваивание не переменной".into())),
        }
    }

    fn start_operators(&mut self, code: &[Stmt]) -> Vec<usize> {
        let mut sites = Vec::new();
        crate::lang::visit(code, false, &mut |e| {
            if matches!(e, Expr::Binary(..) | Expr::Unary(..)) {
                sites.push(std::ptr::from_ref(e).addr());
            }
        });
        let mut table = std::collections::HashMap::new();
        if !sites.is_empty() {
            let saved = self
                .host
                .operator_kinds(self.key, code)
                .map(|v| v.as_slice())
                .or_else(|| {
                    self.last_kinds.as_ref().and_then(|(key, block, kinds)| {
                        (*key == self.key && block == code).then_some(kinds.as_slice())
                    })
                })
                .unwrap_or_default();
            for (&site, &kind) in sites.iter().zip(saved) {
                let value = match kind {
                    1 => Value::Int(0),
                    2 => Value::Dword(0),
                    3 => Value::Float(0.0),
                    4 => Value::Str(String::new()),
                    _ => continue,
                };
                table.insert(site, value);
            }
        }
        self.temps = Some(table);
        sites
    }

    fn finish_operators(&mut self, code: &[Stmt], sites: Vec<usize>) {
        let table = self.temps.take().unwrap();
        if sites.is_empty() {
            return;
        }
        let kinds = sites
            .iter()
            .map(|site| table.get(site).map_or(0, Value::kind));
        if let Some(saved) = self.host.operator_kinds(self.key, code) {
            saved.clear();
            saved.extend(kinds);
        } else if !self.classes.init {
            self.last_kinds = Some((self.key, code.to_vec(), kinds.collect()));
        }
    }

    /// Храним результат на время исполнения данного дерева выражений. У вложенного кода
    /// своя таблица, адреса узлов не переживают код. У массивов хранить копию не требуется.
    fn temporary(&mut self, e: &Expr, v: Value, retain: bool) -> Result<Value> {
        let Some(table) = &mut self.temps else {
            return Ok(v);
        };
        let slot = table.entry(std::ptr::from_ref(e).addr()).or_default();
        if matches!(v, Value::Empty) {
            if retain {
                return Ok(slot.share());
            }
            if !matches!(slot, Value::Empty) {
                return Err(ScriptError::Run(
                    "пустой операнд после непустого результата".into(),
                ));
            }
        }
        let result = cast(slot, v);
        if retain {
            *slot = result.share();
        } else {
            *slot = match result {
                Value::Int(_) => Value::Int(0),
                Value::Dword(_) => Value::Dword(0),
                Value::Float(_) => Value::Float(0.0),
                Value::Str(_) => Value::Str(String::new()),
                _ => Value::Empty,
            };
        }
        Ok(result)
    }

    fn call(&mut self, site: &Expr, f: &Expr, args: &[Expr]) -> Result<Value> {
        let (name, receiver, function) = match f {
            Expr::Member(a, n) => {
                let (obj, m) = self.member(a, n)?;
                let classes::Member::Method(def) = m else {
                    return Err(ScriptError::Run(format!("Not fun:{n}")));
                };
                (n, Some(obj), Some(def))
            }
            Expr::Name(n) => match self.bound(n) {
                Some(classes::Member::Method(def)) => (n, self.classes.receiver.clone(), Some(def)),
                Some(_) => return Err(ScriptError::Run(format!("Not fun:{n}"))),
                None => (n, None, self.func(n)),
            },
            _ => return Err(ScriptError::Run("вызов не по имени".into())),
        };
        if function.is_none()
            && let Some(Value::Lib(desc)) = self.var_mut(name)
        {
            let desc = desc.clone();
            let (a, _) = self.args(args)?;
            let parked = self.park();
            let r = self.host.library_call(&desc, &a);
            self.unpark(parked);
            return r.map_err(ScriptError::Run);
        }
        if function.is_none()
            && self
                .var_mut(name)
                .is_some_and(|v| !matches!(v, Value::Lib(_) | Value::Kind(6)))
        {
            return Err(ScriptError::Run(format!("Not fun:{name}")));
        }
        if function.is_none()
            && let Some(v) = self.array_call(name, args)?
        {
            return Ok(v);
        }
        let (vals, mut from) = self.args(args)?;
        if let Some(f) = function {
            if f.bases.is_some() {
                return Ok(Value::Empty);
            }
            let mut names = Vec::new();
            for (p, x) in f.params.iter().zip(args).filter(|(p, _)| p.by_ref()) {
                if let Some(n) = self.passed_name(x) {
                    names.push((p.name.clone(), n));
                }
            }
            let names = std::mem::replace(&mut self.refs, names);
            // Значение параметра `ref` после вызова возвращается в место аргумента: переменную, ячейку, поле. Ячейка — сам элемент: его номер за время вызова мог смениться.
            let refs: Vec<_> = (f.params.iter().zip(&vals))
                .map(|(p, v)| p.by_ref().then(|| v.share()))
                .collect();
            let pins = pin_cells(&from, |i| refs.get(i).is_some_and(Option::is_some));
            let old = std::mem::replace(&mut self.classes.receiver, receiver);
            let (r, params) = self.call_refs(&f, vals);
            self.classes.receiver = old;
            self.refs = names;
            unpin_cells(&mut from, pins);
            for ((to, was), x) in from.iter().zip(refs).zip(params) {
                if let Some(was) = was {
                    self.put_back(to, &was, x);
                }
            }
            let v = r?;
            // Если функция не присвоила result, остаётся предыдущее значение
            // именно этого вызова. Для функций API это правило не действует.
            return self.temporary(site, v, true);
        }
        match (name.as_str(), vals.as_slice()) {
            ("Rnd", [a, b, seed]) => Ok(Value::Int(lcg_int(
                &mut (seed.as_i64() as u32),
                a.as_i64() as i32,
                b.as_i64() as i32,
            ))),
            ("Rnd", [a, b]) => Ok(Value::Int(
                self.host.rnd(a.as_i64() as i32, b.as_i64() as i32),
            )),
            ("ArrayDim", [Value::Array(a), ..]) => Ok(Value::Int(a.len() as i32)),
            ("ArrayDim", [_, ..]) => {
                Err(ScriptError::Run("Error.Script ArrayDim - not array".into()))
            }
            ("ChangeState", [n, rest @ ..]) => {
                let ship = match rest.first() {
                    Some(s) => s.as_i64() as u32,
                    None => self.var_mut("CurShip").map_or(0, |v| v.as_i64() as u32),
                };
                self.host
                    .try_change_state(ship, n)
                    .map_err(ScriptError::Run)?;
                self.run_nested()?;
                Ok(Value::Empty)
            }
            ("ImportedFunction", [Value::Str(lib), Value::Str(name)]) => {
                let mut vars = self
                    .host
                    .library_import(lib, Some(name))
                    .map_err(ScriptError::Run)?;
                Ok(vars.pop().map_or(Value::Empty, |v| v.value))
            }
            ("ImportAll", [Value::Str(lib)]) => {
                for v in self
                    .host
                    .library_import(lib, None)
                    .map_err(ScriptError::Run)?
                {
                    if !self.block.iter().any(|x| x.name == v.name) {
                        self.block.push(v);
                    }
                }
                Ok(Value::Empty)
            }
            ("ImportAll" | "ImportedFunction", _) => {
                Err(ScriptError::Run(format!("Count variable : {name}")))
            }
            ("ExecuteCodeFromString", [src, rest @ ..]) => self.exec_string(src, rest),
            ("ExecuteCodeFromString", []) => Err(ScriptError::Run(
                "ExecuteCodeFromString: нет текста кода".into(),
            )),
            _ => {
                // Параметр `ref` чужой функции — как у своей: присваивание (прежний массив
                // цел), ячейка — сам элемент, новое значение остаётся и после ошибки внутри.
                let by_ref = name == "RunFunctionFromScript";
                if by_ref {
                    let names = args.iter().map(|x| self.passed_name(x).unwrap_or_default());
                    let names = names.collect();
                    self.host.arg_names(names);
                }
                let pins = pin_cells(&from, |_| by_ref);
                let parked = self.park();
                let r = (self.host)
                    .try_call_vars(name, &vals, self.globals, self.locals)
                    .map_err(crate::host_error)
                    .and_then(|v| v.ok_or_else(|| ScriptError::Run(format!("нет функции {name}"))));
                self.unpark(parked);
                unpin_cells(&mut from, pins);
                for (i, x) in self.host.out_args() {
                    if !by_ref && vals.get(i).is_some_and(no_target) {
                        return Err(ScriptError::Run(format!(
                            "Type error: {name}, ссылка без цели"
                        )));
                    }
                    // Функция игры заполняет сам массив-аргумент, где бы он ни лежал: видно всем его владельцам.
                    if !by_ref
                        && let (Some(Value::Array(old)), Value::Array(new)) = (vals.get(i), &x)
                    {
                        old.refill(new);
                    } else if let Some(to) = from.get(i) {
                        // Пустое место становится массивом.
                        self.put_back(to, &vals[i], x);
                    }
                }
                let v = r?;
                self.run_nested()?;
                Ok(v)
            }
        }
    }
}

impl Ctx<'_> {
    /// Исполнить код, который велел хост (`ChangeState`, `ShipJoin`), сразу: свой `CurShip` и свои переменные блока,
    /// после — прежние. `exit;` кончает только вложенный код.
    fn run_nested(&mut self) -> Result<()> {
        // Код состояния — не часть кода из строки, который его вызвал: локальные скрипта ему видны.
        let scope = self.string_scope.take();
        let r = self.run_nested_codes();
        self.string_scope = scope;
        r
    }

    fn run_nested_codes(&mut self) -> Result<()> {
        for (cur, code) in self.host.nested() {
            let parked = self.park();
            // Код входа идёт с кораблём вызвавшего кода.
            let own = !matches!(cur, Value::Empty);
            let saved_ship = own.then(|| self.host.switch_ship(&cur));
            let saved_cur =
                (self.var_mut("CurShip").filter(|_| own)).map(|v| std::mem::replace(v, cur));
            // Перед кодом дня — «состояние выполнено» нет.
            let saved_end = (self.var_mut("EndState").filter(|_| own))
                .map(|v| std::mem::replace(v, Value::Int(0)));
            let outer = self.temps.take();
            let saved_block = std::mem::take(&mut self.block);
            let saved_funcs = std::mem::take(&mut self.funcs);
            let saved_refs = std::mem::take(&mut self.refs);
            let classes = std::mem::take(&mut self.classes);
            let saved_error = self.caught.take();
            let key = scope_key(&code);
            let saved_key = std::mem::replace(&mut self.key, key);
            let saved_from = self.own_from.take();
            let vars = key.map_or_else(Vec::new, |k| self.host.load_vars(k));
            self.open_scope(&code, vars);
            // ChangeState может снова войти в код дня до возврата из предыдущего.
            // Учитываем и его в общем пределе глубины исполнения.
            let sites = self.start_operators(&code);
            let r = self.inner_body(&code);
            self.finish_operators(&code, sites);
            self.temps = outer;
            if let Some(k) = key {
                let vars = std::mem::take(&mut self.block);
                self.host.store_vars(k, vars);
            }
            self.key = saved_key;
            self.own_from = saved_from;
            self.caught = saved_error;
            self.classes = classes;
            self.block = saved_block;
            self.unpark(parked);
            self.funcs = saved_funcs;
            self.refs = saved_refs;
            if let (Some(v), Some(slot)) = (saved_cur, self.var_mut("CurShip")) {
                *slot = v;
            }
            if let (Some(v), Some(slot)) = (saved_end, self.var_mut("EndState")) {
                *slot = v;
            }
            if let Some(old) = saved_ship {
                self.host.switch_ship(&old);
            }
            r?;
        }
        Ok(())
    }

    /// Функции API игры, меняющие массив-переменную (`ArrayAdd(массив, значение)`, `ArrayDelete(массив, номер)`);
    /// `None` — не они. Имена ядра отдельно в builtins.
    fn array_call(&mut self, name: &str, args: &[Expr]) -> Result<Option<Value>> {
        if matches!(name, "ArrayFind" | "ArrayFindInSorted") {
            return self.array_find(name, args).map(Some);
        }
        if matches!(name, "ArraySort" | "ArraySortPartial" | "ArrayRandomize") {
            return self.array_order(name, args).map(Some);
        }
        // Все три — только над массивом: иначе исключение `… - not array`, и пустая переменная (вид 0) — тоже не массив;
        // массивом переменную делает только присваивание (`newarray`, копия), не `ArrayAdd`. Мало аргументов — исключение раньше всего. Аргумент — само место (переменная, элемент, поле);
        // у временного итога выражения правка ни на что не влияет.
        let not_array = || ScriptError::Run(format!("Error.Script {name} - not array"));
        let place = |e: &Expr| matches!(e, Expr::Name(_) | Expr::Index(..) | Expr::Member(..));
        if name == "ArrayClear" {
            let Some(target) = args.first() else {
                return Err(ScriptError::Run("Error.Script ArrayClear".into()));
            };
            let clear = |slot: &mut Value| {
                let Value::Array(a) = slot else {
                    return Err(not_array());
                };
                a.wipe();
                a.push(Var::default());
                Ok(())
            };
            if place(target) {
                self.edit_place(target, clear)?;
            } else {
                clear(&mut self.eval(target)?)?;
            }
            return Ok(Some(Value::Empty));
        }
        if !matches!(name, "ArrayAdd" | "ArrayDelete") {
            return Ok(None);
        }
        let (Some(target), Some(arg)) = (args.first(), args.get(1)) else {
            return Err(ScriptError::Run(format!("Error.Script {name}")));
        };
        // Без третьего аргумента имя элемента — имя источника.
        let (v, source) = self.eval_named(arg)?;
        let field = match args.get(2) {
            Some(arg) if name == "ArrayAdd" => text(&self.eval(arg)?),
            _ => source,
        };
        let edit = |slot: &mut Value| {
            let Value::Array(a) = slot else {
                return Err(not_array());
            };
            if name == "ArrayAdd" {
                let value = no_cycle(v, Some(a))?;
                a.push(Var { name: field, value });
            } else if let Ok(i) = array_index(a, &v) {
                a.remove(i);
            }
            Ok(Some(Value::Int(a.len() as i32)))
        };
        if place(target) {
            self.edit_place(target, edit)
        } else {
            edit(&mut self.eval(target)?)
        }
    }
}

impl Ctx<'_> {
    /// Значение `e` и имя его источника: переменной, постоянной, поля; у параметра `ref` — исходной
    /// переменной; у элемента массива — его имя. У литерала и итога вызова или выражения имени нет.
    fn eval_named(&mut self, e: &Expr) -> Result<(Value, String)> {
        match e {
            Expr::Name(n) => {
                let v = self.eval(e)?;
                let own = self.block.iter().any(|x| x.name == *n);
                let source = (self.refs.iter().rev()).find(|(p, _)| own && p == n);
                Ok((v, source.map_or_else(|| n.clone(), |(_, s)| s.clone())))
            }
            Expr::Member(_, n) => Ok((self.eval(e)?, n.clone())),
            Expr::Index(a, i) => {
                let index = self.eval(i)?;
                let parent = self.eval(a)?;
                let Value::Array(v) = parent else {
                    // Ошибку «индекс не у массива» даёт обычное чтение.
                    return Ok((self.eval(e)?, String::new()));
                };
                let i = array_index(&v, &index)?;
                let x = &v.items()[i];
                Ok((x.value.share(), x.name.clone()))
            }
            _ => Ok((self.eval(e)?, String::new())),
        }
    }

    /// `ArrayFind(м, знач)` — номер первого равного значения, нет — −1: вид сравнения задаёт `знач` (целое, dword, строка,
    /// дробное), каждый элемент приводится к нему, пустой — 0 и пустая строка; `знач` другого вида — всегда −1. `ArrayFindInSorted(м, знач)` — в отсортированном массиве целых: три
    /// шага интерполяции, затем поиск в оставшемся интервале; пустой массив — ошибка.
    fn array_find(&mut self, name: &str, args: &[Expr]) -> Result<Value> {
        let (Some(a), Some(b)) = (args.first(), args.get(1)) else {
            return Err(ScriptError::Run(format!(
                "Error.Script {name}: мало аргументов"
            )));
        };
        let arr = self.eval(a)?;
        let v = self.eval(b)?;
        let Value::Array(list) = arr else {
            return Err(ScriptError::Run(format!("Error.Script {name} - not array")));
        };
        if name == "ArrayFindInSorted" && list.is_empty() {
            return Err(ScriptError::Run("ArrayFindInSorted: пустой массив".into()));
        }
        if name == "ArrayFindInSorted" {
            return Ok(Value::Int(find_sorted(&list.items(), to_int(&v).into())));
        }
        let same = |x: &Value| match &v {
            Value::Int(q) => to_int(x) == *q,
            Value::Dword(q) => to_int(x) as u32 == *q,
            Value::Str(q) => text(x) == *q,
            Value::Float(q) => number(x) == *q,
            _ => false,
        };
        let at = list.items().iter().position(|x| same(&x.value));
        Ok(Value::Int(at.map_or(-1, |i| i as i32)))
    }

    fn array_order(&mut self, name: &str, args: &[Expr]) -> Result<Value> {
        let lead = usize::from(name != "ArraySort");
        let first = match (lead, args.first()) {
            (0, _) => 0,
            (_, Some(e)) => self.eval(e)?.as_i64(),
            (_, None) => {
                return Err(ScriptError::Run(format!(
                    "Error.Script {name}: мало аргументов"
                )));
            }
        };
        // В том числе ArraySort(t['keys'], t['values']). До проверки всех аргументов исходные массивы не трогаем.
        let mut arrs: Vec<Array> = Vec::new();
        let mut seed = None;
        let mut mismatch = false;
        for (i, a) in args.iter().enumerate().skip(lead) {
            let may_seed = name == "ArrayRandomize" && i + 1 == args.len() && !arrs.is_empty();
            if !matches!(a, Expr::Name(_) | Expr::Index(_, _)) && may_seed {
                seed = Some(self.eval(a)?.as_i64() as u32);
                continue;
            }
            // Значение — сам массив: перестановка сразу видна в переменной.
            match self.eval(a)? {
                Value::Array(values) => arrs.push(values),
                v if may_seed => seed = Some(v.as_i64() as u32),
                _ if arrs.is_empty() => {
                    return Err(ScriptError::Run(format!("Error.Script {name} - not array")));
                }
                _ => mismatch = true,
            }
        }
        if arrs.is_empty() {
            return Err(ScriptError::Run(format!(
                "Error.Script {name}: мало аргументов"
            )));
        }
        let len = arrs[0].len();
        if len < 2 {
            return Ok(Value::Empty);
        }
        if mismatch {
            return Err(ScriptError::Run(format!(
                "Error.Script {name} - type mismatch"
            )));
        }
        let ok = arrs.iter().all(|a| a.len() == len);
        if ok {
            let key = |a: &[Array], i: usize| to_int(&a[0].items()[i].value);
            let swap = |a: &[Array], i: usize, j: usize| {
                for x in a {
                    x.swap(i, j);
                }
            };
            match name {
                "ArraySort" => {
                    for i in 0..len {
                        for j in 0..len.saturating_sub(1 + i) {
                            if key(&arrs, j) > key(&arrs, j + 1) {
                                swap(&arrs, j, j + 1);
                            }
                        }
                    }
                }
                "ArraySortPartial" => {
                    let from = usize::try_from(first.max(1)).unwrap_or(1);
                    for i in (from..len).rev() {
                        if key(&arrs, i) < key(&arrs, i - 1) {
                            swap(&arrs, i, i - 1);
                        }
                    }
                }
                _ => {
                    let hi = (len - 1) as i32;
                    let mut own = seed;
                    for _ in 0..first.max(0) {
                        let (i, j) = match own.as_mut() {
                            Some(s) => (lcg_int(s, 0, hi), lcg_int(s, 0, hi)),
                            None => (self.host.rnd(0, hi), self.host.rnd(0, hi)),
                        };
                        if i != j {
                            swap(&arrs, i as usize, j as usize);
                        }
                    }
                }
            }
        }
        if !ok {
            return Err(ScriptError::Run(format!(
                "Error.Script {name} - size mismatch"
            )));
        }
        Ok(Value::Empty)
    }
}

/// Тяга `I[a, b]` генератора игры от состояния `s`: `s' = s·7981 + 567 + ⌊s / 7981⌋`.
fn lcg_int(s: &mut u32, a: i32, b: i32) -> i32 {
    let s0 = *s;
    let mut n = s0
        .wrapping_mul(7981)
        .wrapping_add(567)
        .wrapping_add(s0 / 7981);
    if n == s0 {
        n = n
            .wrapping_mul(7281)
            .wrapping_add(517)
            .wrapping_add(n / 7181);
    }
    *s = n;
    seeded_int(n, a, b)
}

fn seeded_int(n: u32, a: i32, b: i32) -> i32 {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let span = (i64::from(hi) - i64::from(lo) + 1) as u64;
    (i64::from(lo) + (u64::from(n) % span) as i64) as i32
}

/// Строка из значения (числа — десятичной записью, прочее — пусто).
fn text(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Int(x) => x.to_string(),
        Value::Dword(x) => x.to_string(),
        Value::Float(x) => float_text(*x),
        _ => String::new(),
    }
}

/// Ссылка без цели: параметр `ref`, которому аргумент не передан, и местная `ref x;`.
fn no_target(v: &Value) -> bool {
    matches!(v, Value::Kind(10))
}

fn no_target_error(place: &str) -> ScriptError {
    ScriptError::Run(format!("ссылка без цели {place}"))
}

/// Присваивание `value` в `slot` ([`cast`]); ссылка без цели виду не научит: в пустую переменную — ошибка.
fn assigned(slot: &Value, value: Value) -> Result<Value> {
    if matches!(slot, Value::Empty) && no_target(&value) {
        return Err(no_target_error("в пустую переменную"));
    }
    Ok(cast(slot, value))
}

/// Ключ переменных кода из него самого.
fn scope_key(code: &[Stmt]) -> Option<usize> {
    match code.first() {
        Some(Stmt::Scope(k)) => Some(*k),
        _ => None,
    }
}

fn cast(slot: &Value, value: Value) -> Value {
    match slot {
        Value::Kind(10) => Value::Kind(10),
        Value::Array(_) if !matches!(value, Value::Array(_)) => Value::array(Vec::new()),
        Value::Instance(_) | Value::Kind(8) if !matches!(value, Value::Instance(_)) => {
            Value::Kind(8)
        }
        Value::Int(_) => Value::Int(to_int(&value)),
        Value::Dword(_) => Value::Dword(to_int(&value) as u32),
        Value::Float(_) => Value::Float(number(&value)),
        Value::Str(_) => Value::Str(text(&value)),
        _ => value,
    }
}

fn number(v: &Value) -> f64 {
    v.as_f64()
}

fn default_of(ty: &str) -> Value {
    match ty {
        "int" => Value::Int(0),
        "dword" => Value::Dword(0),
        "ref" => Value::Kind(10),
        "float" => Value::Float(0.0),
        "str" => Value::Str(String::new()),
        "array" => Value::array(Vec::new()),
        _ => Value::Empty,
    }
}

fn unary(op: &str, v: Value) -> Value {
    match (op, v) {
        ("-", Value::Float(x)) => Value::Float(-x),
        ("-", Value::Dword(x)) => Value::Dword(x.wrapping_neg()),
        // Вид итога — вид операнда: `!строка` — пустая строка, то есть ложь и у пустой.
        ("-", v @ Value::Str(_)) | (_, v @ Value::Empty) => v,
        ("!" | "~", Value::Str(_)) => Value::Str(String::new()),
        ("!", v @ (Value::Dword(_) | Value::Float(_))) => flag_like(&v, !v.truthy()),
        ("~", Value::Float(_)) => Value::Float(0.0),
        ("-", v) => Value::Int((v.as_i64() as i32).wrapping_neg()),
        ("!", v) => Value::Int(i32::from(!v.truthy())),
        ("~", Value::Dword(x)) => Value::Dword(!x),
        (_, v) => Value::Int(!(v.as_i64() as i32)),
    }
}

/// Значение 0 / 1 вида левого операнда: у строки — `'0'` / `'1'`.
fn flag_like(x: &Value, v: bool) -> Value {
    match x {
        Value::Dword(_) => Value::Dword(u32::from(v)),
        Value::Float(_) => Value::Float(f64::from(u8::from(v))),
        Value::Str(_) => Value::Str(if v { "1" } else { "0" }.into()),
        _ => Value::Int(i32::from(v)),
    }
}

/// Значение как текст для склейки со строкой (int и dword — цифры, float — запись числа).
fn as_text(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Int(x) => x.to_string(),
        Value::Dword(x) => x.to_string(),
        Value::Float(x) => float_text(*x),
        _ => String::new(),
    }
}

/// Бинарный оператор: оператор считает по виду левого операнда ([`operate`]); итог `+ - * /` —
/// вида левого, у прочих (сравнения, `%`, битовые, сдвиги, `&&`, `||`) — целое: строка `'0'` / `'1'` → 0 / 1, пустая —
/// 0, дробное — без дробной части.
fn binary(op: &str, x: &Value, y: &Value) -> Result<Value> {
    if no_target(x) {
        return Err(no_target_error(&format!("слева от «{op}»")));
    }
    if matches!(x, Value::Empty) {
        return match op {
            "+" | "-" | "*" | "/" => Ok(Value::Empty),
            _ => Err(ScriptError::Run(format!("пустой операнд слева от «{op}»"))),
        };
    }
    let v = operate(op, x, y)?;
    Ok(if matches!(op, "+" | "-" | "*" | "/") {
        v
    } else {
        Value::Int(to_int(&v))
    })
}

/// Приведение итога оператора к целому временному результату.
/// Целое скрипта, в том числе из строки с посторонними знаками.
pub fn to_int(v: &Value) -> i32 {
    v.as_i64() as i32
}

/// Сам оператор по виду левого операнда: правый приводится к нему; `&&` и `||` получают оба вычисленных операнда.
fn operate(op: &str, x: &Value, y: &Value) -> Result<Value> {
    use std::cmp::Ordering;
    if matches!(op, "&&" | "||") {
        let right = match (x, y) {
            (Value::Float(_), Value::Str(_)) => number(y) != 0.0,
            (Value::Int(_) | Value::Dword(_), Value::Str(_) | Value::Float(_)) => to_int(y) != 0,
            _ => y.truthy(),
        };
        let v = if op == "&&" {
            x.truthy() && right
        } else {
            x.truthy() || right
        };
        return Ok(match x {
            Value::Str(_) => Value::Str(String::new()),
            _ => flag_like(x, v),
        });
    }
    if matches!(x, Value::Instance(_) | Value::Kind(8)) {
        return Ok(match op {
            "==" => Value::Int(i32::from(x == y)),
            "!=" => Value::Int(i32::from(x != y)),
            "<" | ">" | "<=" | ">=" => Value::Int(0),
            _ => Value::Kind(8),
        });
    }
    let cmp = |o: Ordering| match op {
        "==" => Some(o == Ordering::Equal),
        "!=" => Some(o != Ordering::Equal),
        "<" => Some(o == Ordering::Less),
        ">" => Some(o == Ordering::Greater),
        "<=" => Some(o != Ordering::Greater),
        ">=" => Some(o != Ordering::Less),
        _ => None,
    };
    match x {
        Value::Str(a) => {
            let b = as_text(y);
            if matches!(op, "+" | "-" | "*" | "/") {
                str_fits(a.len() + b.len())?;
                return Ok(Value::Str(format!("{a}{b}")));
            }
            Ok(match cmp(a.as_str().cmp(b.as_str())) {
                Some(v) => flag_like(x, v),
                None => Value::Str(String::new()),
            })
        }
        Value::Float(a) => {
            let b = number(y);
            if let Some(v) = cmp(a.partial_cmp(&b).unwrap_or_else(|| a.total_cmp(&b))) {
                return Ok(flag_like(x, v));
            }
            Ok(Value::Float(match op {
                "+" => r24(a + b),
                "-" => r24(a - b),
                "*" => r24(a * b),
                "/" => r24(a / b),
                "%" => {
                    let (ta, tb) = (a.trunc() as i64, b.trunc() as i64);
                    if tb == 0 {
                        return Err(ScriptError::Run("остаток на ноль".into()));
                    }
                    ta.wrapping_rem(tb) as f64
                }
                "<<" | ">>" => {
                    let bits = crate::value::float_int64(*a) as u64;
                    let count = crate::value::float_int64(b) as u8;
                    let shifted = match count {
                        64..=127 => 0,
                        _ => {
                            let n = if count >= 128 { count & 31 } else { count };
                            if op == "<<" { bits << n } else { bits >> n }
                        }
                    };
                    f64::from(shifted as i32)
                }
                _ => int_op(op, i64::from(to_int(x)), i64::from(to_int(y)))? as i32 as f64,
            }))
        }
        Value::Dword(a) => {
            let b = to_int(y) as u32;
            if let Some(v) = cmp(a.cmp(&b)) {
                return Ok(flag_like(x, v));
            }
            int_op(op, i64::from(*a), i64::from(b)).map(|r| Value::Dword(r as u32))
        }
        _ => {
            // int (и пусто как 0): правый dword — целое со знаком, float — без дробной части.
            let a = x.as_i64() as i32;
            let b = to_int(y);
            if let Some(v) = cmp(a.cmp(&b)) {
                return Ok(flag_like(&Value::Int(0), v));
            }
            int_op(op, i64::from(a), i64::from(b)).map(|r| Value::Int(r as i32))
        }
    }
}

/// Целочисленная операция.
fn int_op(op: &str, a: i64, b: i64) -> Result<i64> {
    if matches!(op, "/" | "%") && b == 0 {
        return Err(ScriptError::Run("деление на ноль".into()));
    }
    Ok(match op {
        "+" => a.wrapping_add(b),
        "-" => a.wrapping_sub(b),
        "*" => a.wrapping_mul(b),
        "/" => a / b,
        "%" => a % b,
        "&" => a & b,
        "|" => a | b,
        "^" => a ^ b,
        "<<" => i64::from((a as u32).wrapping_shl(b as u32)),
        // Логический сдвиг: знак не тянется.
        ">>" => i64::from((a as u32).wrapping_shr(b as u32)),
        _ => return Err(ScriptError::Run(format!("оператор «{op}»"))),
    })
}

fn find_sorted(list: &[Var], needle: i64) -> i32 {
    let val = |i: usize| i64::from(to_int(&list[i].value));
    let (mut lo, mut hi) = (0, list.len() - 1);
    let mut last = lo;
    for step in 0..=3 {
        let (lv, hv) = (val(lo), val(hi));
        if needle < lv || needle > hv {
            return -1;
        }
        if needle == hv {
            return hi as i32;
        }
        if needle == lv {
            return lo as i32;
        }
        if step == 3 {
            break;
        }
        let offset = (needle as f64 - lv as f64) * (hi - lo) as f64 / (hv as f64 - lv as f64);
        last = (lo as f64 + offset).round_ties_even() as usize;
        if val(last) > needle {
            hi = last;
        } else {
            lo = last;
        }
    }
    if last == hi {
        (lo..hi)
            .rev()
            .take_while(|&i| val(i) >= needle)
            .find(|&i| val(i) == needle)
            .map_or(-1, |i| i as i32)
    } else {
        (lo + 1..=hi)
            .take_while(|&i| val(i) <= needle)
            .find(|&i| val(i) == needle)
            .map_or(-1, |i| i as i32)
    }
}
