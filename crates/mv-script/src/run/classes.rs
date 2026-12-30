//! Класс в скрипте — определение с полями и вложенными базами.
//! Доступ к ссылке берёт блокировку только для чтения или записи данных.
//! Вызовы скрипта и вычисление индексов всегда выполняются вне блокировки.
use super::*;
use std::sync::Mutex;

#[derive(Clone)]
pub struct Instance(Arc<Mutex<Option<Object>>>);
impl std::fmt::Debug for Instance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Instance")
    }
}
impl PartialEq for Instance {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl serde::Serialize for Instance {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        serde::Serialize::serialize(&Value::Empty, s)
    }
}
#[derive(Clone)]
struct Object {
    vars: Vec<Var>,
    methods: Vec<Arc<FuncDef>>,
    bases: Vec<(String, Instance)>,
}
#[derive(Clone)]
pub(super) enum Member {
    Field(Instance, usize),
    Method(Arc<FuncDef>),
    Base(Instance),
}
impl Instance {
    fn new(data: Object) -> Self {
        Self(Arc::new(Mutex::new(Some(data))))
    }
    pub(crate) fn alive(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }
    pub(super) fn delete(&self) {
        self.0.lock().unwrap().take();
    }
    fn duplicate(&self) -> Self {
        let Some(mut data) = self.0.lock().unwrap().clone() else {
            return self.clone();
        };
        for (_, base) in &mut data.bases {
            *base = base.duplicate();
        }
        Self::new(data)
    }
    pub(super) fn find(&self, n: &str) -> Option<Member> {
        let children = {
            let guard = self.0.lock().unwrap();
            let data = guard.as_ref()?;
            if let Some(i) = data.vars.iter().position(|v| v.name == n) {
                return Some(Member::Field(self.clone(), i));
            }
            if let Some(f) = data.methods.iter().find(|f| f.name == n) {
                return Some(Member::Method(f.clone()));
            }
            if let Some((_, child)) = data.bases.iter().find(|(name, _)| name == n) {
                return Some(Member::Base(child.clone()));
            }
            data.bases
                .iter()
                .map(|(_, b)| b.clone())
                .collect::<Vec<_>>()
        };
        children.iter().find_map(|b| b.find(n))
    }
}

impl Member {
    fn edit<T>(self, f: impl FnOnce(&mut Value) -> Result<T>) -> Result<T> {
        if let Member::Field(obj, i) = self
            && let Some(data) = obj.0.lock().unwrap().as_mut()
        {
            return f(&mut data.vars[i].value);
        }
        Err(ScriptError::Run("присваивание не полю".into()))
    }
    /// Записать в поле; не поле или экземпляр уже удалён — ничего.
    pub(super) fn set(&self, v: Value) {
        let _ = self.clone().edit(|slot| {
            *slot = v;
            Ok(())
        });
    }
    pub(super) fn read(self) -> Result<Value> {
        match self {
            Member::Field(..) => self.edit(|v| Ok(v.share())),
            Member::Base(b) => Ok(Value::Instance(b)),
            Member::Method(_) => Ok(Value::Kind(7)),
        }
    }
}

#[derive(Default)]
pub(super) struct Classes {
    pub receiver: Option<Instance>,
    defs: Vec<(Arc<FuncDef>, Instance)>,
    pub top: Option<(Vec<Var>, Vec<Arc<FuncDef>>)>,
    pub init: bool,
}
fn link_error(parent: &Expr, n: &str) -> ScriptError {
    fn name(e: &Expr) -> String {
        match e {
            Expr::Name(n) => n.clone(),
            Expr::Member(a, b) => format!("{}.{b}", name(a)),
            _ => String::new(),
        }
    }
    ScriptError::Run(format!("Not link var :{}.{n}", name(parent)))
}
impl Ctx<'_> {
    fn object(&mut self, f: &FuncDef, depth: u32, remaining: &mut usize) -> Result<Instance> {
        if depth > DEPTH_LIMIT || *remaining == 0 {
            return Err(ScriptError::Run("слишком много вложенных баз".into()));
        }
        *remaining -= 1;
        let old = std::mem::take(&mut self.block);
        self.declare(&f.body);
        let vars = std::mem::replace(&mut self.block, old);
        let mut methods = vec![];
        crate::lang::funcs(&f.body, &mut methods);
        let mut bases = vec![];
        for b in f
            .bases
            .iter()
            .flatten()
            .chain(methods.iter().filter(|m| m.bases.is_some()))
        {
            bases.push((b.name.clone(), self.object(b, depth + 1, remaining)?));
        }
        methods.retain(|m| m.bases.is_none());
        Ok(Instance::new(Object {
            vars,
            methods,
            bases,
        }))
    }
    fn definition(&mut self, def: Arc<FuncDef>) -> Result<Instance> {
        if let Some((_, obj)) = self.classes.defs.iter().find(|(d, _)| Arc::ptr_eq(d, &def)) {
            return Ok(obj.clone());
        }
        let obj = self.object(&def, 0, &mut 4096)?;
        self.classes.defs.push((def, obj.clone()));
        Ok(obj)
    }
    pub(super) fn instantiate(&mut self, n: &str) -> Result<Value> {
        let (vars, funcs) = if self.classes.init {
            (&*self.locals, &self.init_funcs)
        } else if let Some((vars, funcs)) = &self.classes.top {
            (vars, funcs)
        } else {
            (&self.block, &self.funcs)
        };
        if let Some(f) = funcs.iter().find(|f| f.name == n).cloned() {
            if f.bases.is_none() {
                return Ok(Value::Empty);
            }
            return Ok(Value::Instance(self.definition(f)?.duplicate()));
        }
        if vars.iter().any(|v| v.name == n) {
            return Ok(Value::Empty);
        }
        Err(ScriptError::Run(format!("Var not found:{n}")))
    }
    pub(super) fn bound(&self, n: &str) -> Option<Member> {
        let obj = self.classes.receiver.as_ref()?;
        if self.block.iter().any(|v| v.name == n) {
            return None;
        }
        obj.find(n)
    }
    pub(super) fn member(&mut self, a: &Expr, n: &str) -> Result<(Instance, Member)> {
        let obj = if let Expr::Name(name) = a
            && let Some(f) = self.func(name)
            && f.bases.is_some()
        {
            self.definition(f)?
        } else if let Value::Instance(obj) = self.eval(a)? {
            obj
        } else {
            return Err(link_error(a, n));
        };
        let member = obj.find(n).ok_or_else(|| link_error(a, n))?;
        Ok((obj, member))
    }

    pub(super) fn edit_place<T>(
        &mut self,
        target: &Expr,
        edit: impl FnOnce(&mut Value) -> Result<T>,
    ) -> Result<T> {
        self.edit_cell(target, |v, _| edit(v))
    }

    /// Правка адресата; у ячейки массива вторым — сам массив. Все индексы один раз до захвата ссылки, в прежнем порядке
    /// (справа налево).
    pub(super) fn edit_cell<T>(
        &mut self,
        mut target: &Expr,
        edit: impl FnOnce(&mut Value, Option<&Array>) -> Result<T>,
    ) -> Result<T> {
        let mut indices = vec![];
        while let Expr::Index(a, i) = target {
            indices.push(self.eval(i)?);
            target = a;
        }
        // Массив — ссылка: меняется ячейка самого массива, видимая всем его владельцам.
        let apply = |v: &mut Value| {
            let array = |v: &Value| match v {
                Value::Array(a) => Ok(a.share()),
                _ => {
                    let name = match target {
                        Expr::Name(n) => n.as_str(),
                        _ => "<выражение>",
                    };
                    Err(ScriptError::Run(format!("индекс не у массива {name}")))
                }
            };
            let Some((last, path)) = indices.split_first() else {
                return edit(v, None);
            };
            let mut arr = array(v)?;
            for i in path.iter().rev() {
                let index = array_index(&arr, i)?;
                let next = array(&arr.items()[index].value)?;
                arr = next;
            }
            let index = array_index(&arr, last)?;
            arr.edit_value(index, |v| edit(v, Some(&arr)))
        };
        match target {
            Expr::Member(a, n) => self.member(a, n)?.1.edit(apply),
            Expr::Name(n) if let Some(m) = self.bound(n) => m.edit(apply),
            _ => apply(self.place(target)?),
        }
    }
}
