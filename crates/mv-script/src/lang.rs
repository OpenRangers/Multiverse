mod fold;
use crate::{Result, ScriptError};
use fold::Fold;
pub(crate) use fold::lazy;
use std::sync::Arc;

/// Лексема.
#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Int(i32),
    Dword(u32),
    Float(f64),
    Str(String),
    Name(String),
    /// Оператор или знак: `+`, `==`, `->`, `(`, `;` …
    Op(&'static str),
}

const OPS: [&str; 32] = [
    "->", "&&", "||", "<<", ">>", "==", "!=", "<=", ">=", "+", "-", "*", "/", "%", "&", "|", "^",
    "~", "!", "<", ">", "=", ".", "(", ")", "[", "]", "{", "}", ";", ":", ",",
];

fn word(s: String) -> Result<Tok> {
    let bad = || ScriptError::Compile(format!("число «{s}»"));
    for (suffix, base) in [('h', 16), ('b', 2)] {
        if let Some(digits) = s.strip_suffix([suffix, suffix.to_ascii_uppercase()])
            && !digits.is_empty()
            && digits.chars().all(|c| c.is_digit(base))
        {
            return u32::from_str_radix(digits, base)
                .map(Tok::Dword)
                .map_err(|_| bad());
        }
    }
    if s.bytes().all(|c| c.is_ascii_digit()) {
        return s
            .parse::<i64>()
            .map(|v| Tok::Int(v as i32))
            .map_err(|_| bad());
    }
    Ok(Tok::Name(s))
}

fn string(c: &[char], i: &mut usize) -> String {
    let mut units = Vec::new();
    while let Some(&ch) = c.get(*i) {
        *i += 1;
        if matches!(ch, '\'' | '"') {
            break;
        }
        if ch == '\\' {
            match c.get(*i).copied() {
                Some(x @ ('\'' | '"' | '\\')) => {
                    units.push(x as u16);
                    *i += 1;
                    continue;
                }
                Some('n') => {
                    units.extend([13, 10]);
                    *i += 1;
                    continue;
                }
                Some('x') => {
                    *i += 1;
                    let mut v = 0;
                    for _ in 0..4 {
                        let Some(d) = c.get(*i).and_then(|x| x.to_digit(16)) else {
                            break;
                        };
                        v = v * 16 + d;
                        *i += 1;
                    }
                    units.push(v as u16);
                    continue;
                }
                _ => {}
            }
        }
        units.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
    }
    String::from_utf16_lossy(&units)
}

fn is_word(ch: char) -> bool {
    ch > ' ' && !matches!(ch, '\'' | '"') && !"+-*/%&|^~!<>=.()[]{};:,".contains(ch)
}

fn skip_comment(c: &[char], mut i: usize) -> usize {
    let line = c[i + 1] == '/';
    let mut depth = 1;
    i += 2;
    while let Some(&ch) = c.get(i) {
        i += 1;
        match ch {
            '\'' | '"' => {
                string(c, &mut i);
            }
            '\n' | '\r' if line => break,
            '/' if !line && c.get(i) == Some(&'*') => {
                depth += 1;
                i += 1;
            }
            '*' if !line && c.get(i) == Some(&'/') => {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    i
}

/// Лексемы текста: без комментариев `//…`, `/*…*/`, пробелов и переводов строк.
pub fn lex(src: &str) -> Result<Vec<Tok>> {
    let c: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch <= ' ' {
            i += 1;
        } else if ch == '/' && matches!(c.get(i + 1), Some('/' | '*')) {
            i = skip_comment(&c, i);
        } else if ch == '\'' || ch == '"' {
            i += 1;
            out.push(Tok::Str(string(&c, &mut i)));
        } else if is_word(ch) {
            let start = i;
            while i < c.len() && is_word(c[i]) {
                i += 1;
            }
            if c.get(i) == Some(&'.')
                && c[start..i].iter().all(char::is_ascii_digit)
                && c.get(i + 1).is_some_and(char::is_ascii_digit)
            {
                let mut end = i + 1;
                while end < c.len() && is_word(c[end]) {
                    end += 1;
                }
                if matches!(c[end - 1], 'e' | 'E') && matches!(c.get(end), Some('+' | '-')) {
                    end += 1;
                    while end < c.len() && c[end].is_ascii_digit() {
                        end += 1;
                    }
                }
                if let Some(v) = crate::value::literal(&c[start..end].iter().collect::<String>()) {
                    out.push(Tok::Float(v));
                    i = end;
                    continue;
                }
            }
            out.push(word(c[start..i].iter().collect())?);
        } else {
            let rest: String = c[i..(i + 2).min(c.len())].iter().collect();
            let op = OPS
                .iter()
                .find(|o| rest.starts_with(**o))
                .ok_or_else(|| ScriptError::Compile(format!("знак «{ch}»")))?;
            out.push(Tok::Op(op));
            i += op.chars().count();
        }
    }
    Ok(out)
}

/// Выражение.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Int(i32),
    Dword(u32),
    Float(f64),
    Str(String),
    Name(String),
    Unary(&'static str, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Assign(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Member(Box<Expr>, String),
    /// Действия по порядку исполнения, когда он не совпадает с обходом дерева; итог — последнее.
    Steps(Vec<Expr>),
    /// Итог действия с этим номером внутри [`Expr::Steps`].
    Tmp(usize),
}

/// Оператор.
#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    /// Постоянный номер блока внутри скомпилированного шаблона. Остаётся при копировании кода.
    Scope(usize),
    Empty,
    /// Объявление переменных блока: тип и имена с начальными значениями.
    Decl(String, Vec<(String, Option<Expr>)>),
    Expr(Expr),
    Block(Vec<Stmt>),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    While(Expr, Box<Stmt>),
    For(Vec<Expr>, Option<Expr>, Vec<Expr>, Box<Stmt>),
    Throw(Option<Expr>),
    /// Имя и номер одноимённой ячейки обработчика.
    Catch(Box<Stmt>, Option<(String, usize)>, Box<Stmt>),
    Finally(Box<Stmt>, Box<Stmt>),
    Break,
    Continue,
    Exit,
    /// Объявление функции: функция — переменная вида «функция» кода, где объявлена.
    Func(Arc<FuncDef>),
}

/// Функция языка скриптов: `function имя(тип1 п1 [= литерал], ref п2, …) { тело }`.
#[derive(Clone, Debug, PartialEq)]
pub struct FuncDef {
    /// Some — определение класса. Базы уже найдены в том же коде, в порядке записи.
    pub bases: Option<Vec<Arc<FuncDef>>>,
    pub name: String,
    pub params: Vec<Param>,
    pub body: Vec<Stmt>,
}

/// Параметр функции: тип (без типа — `unknown`), имя, значение по умолчанию (литерал; у `ref` — нет).
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub ty: String,
    pub name: String,
    pub default: Option<Expr>,
}

impl Param {
    /// Параметр-ссылка: аргумент-переменная получает значение параметра после вызова.
    pub fn by_ref(&self) -> bool {
        self.ty == "ref"
    }
}

/// Функции кода на любой вложенности блоков;
/// тела функций — свой код, их функции сюда не идут.
pub fn funcs(code: &[Stmt], out: &mut Vec<Arc<FuncDef>>) {
    for s in code {
        match s {
            Stmt::Func(f) => out.push(f.clone()),
            Stmt::Block(b) => funcs(b, out),
            Stmt::Catch(a, _, b) | Stmt::Finally(a, b) => {
                funcs(std::slice::from_ref(a), out);
                funcs(std::slice::from_ref(b), out);
            }
            Stmt::If(_, a, b) => {
                funcs(std::slice::from_ref(a), out);
                if let Some(b) = b {
                    funcs(std::slice::from_ref(b), out);
                }
            }
            Stmt::While(_, b) | Stmt::For(_, _, _, b) => funcs(std::slice::from_ref(b), out),
            _ => {}
        }
    }
}

/// Имена всех вызываемых функций кода по порядку появления (для описи API).
pub fn calls(code: &[Stmt], out: &mut Vec<String>) {
    visit(code, true, &mut |e| {
        if let Expr::Call(f, _) = e
            && let Expr::Name(n) = f.as_ref()
        {
            out.push(n.clone());
        }
    });
}

/// Порядок выражений в дереве устойчив при копировании кода. У функций свои временные результаты.
pub(crate) fn visit(code: &[Stmt], functions: bool, out: &mut impl FnMut(&Expr)) {
    fn expr(e: &Expr, out: &mut impl FnMut(&Expr)) {
        out(e);
        match e {
            Expr::Call(f, args) => {
                expr(f, out);
                for a in args {
                    expr(a, out);
                }
            }
            Expr::Unary(_, a) | Expr::Member(a, _) => expr(a, out),
            Expr::Binary(_, a, b) | Expr::Assign(a, b) | Expr::Index(a, b) => {
                expr(a, out);
                expr(b, out);
            }
            Expr::Steps(v) => v.iter().for_each(|e| expr(e, out)),
            _ => {}
        }
    }
    for s in code {
        match s {
            Stmt::Decl(_, vars) => {
                for (_, e) in vars {
                    if let Some(e) = e {
                        expr(e, out);
                    }
                }
            }
            Stmt::Expr(e) | Stmt::Throw(Some(e)) => expr(e, out),
            Stmt::Catch(a, _, b) | Stmt::Finally(a, b) => {
                visit(std::slice::from_ref(a), functions, out);
                visit(std::slice::from_ref(b), functions, out);
            }
            Stmt::Block(b) => visit(b, functions, out),
            Stmt::If(c, a, b) => {
                expr(c, out);
                visit(std::slice::from_ref(a), functions, out);
                if let Some(b) = b {
                    visit(std::slice::from_ref(b), functions, out);
                }
            }
            Stmt::While(c, b) => {
                expr(c, out);
                visit(std::slice::from_ref(b), functions, out);
            }
            Stmt::For(a, b, c, d) => {
                for e in a.iter().chain(b).chain(c) {
                    expr(e, out);
                }
                visit(std::slice::from_ref(d), functions, out);
            }
            Stmt::Func(f) if functions => visit(&f.body, functions, out),
            _ => {}
        }
    }
}

/// Типы объявлений.
const TYPES: [&str; 7] = ["unknown", "int", "dword", "float", "str", "ref", "array"];

/// Уровни бинарных операторов от низшего к высшему.
const LEVELS: [&[&str]; 9] = [
    &["||"],
    &["&&"],
    &["|"],
    &["^"],
    &["&"],
    &["==", "!=", "<", ">", "<=", ">="],
    &["<<", ">>"],
    &["+", "-"],
    &["*", "/", "%"],
];

/// Разборщик.
pub struct Parser {
    t: Vec<Tok>,
    at: usize,
    /// Все занятые имена и число заведённых ячеек. Функции и классы хранятся отдельно.
    declared: std::collections::BTreeMap<String, usize>,
    defs: Vec<Arc<FuncDef>>,
    /// Вложенность операторов сейчас, сколько их разобрано (с повторами) и работа свёртки выражений.
    depth: u32,
    made: u32,
    work: u64,
}

const TEXT_MAX: usize = 4 << 20;
const DEPTH_MAX: u32 = 300;
const STMT_MAX: u32 = 200_000;
/// Свёртка проходит весь ряд на каждое действие: предел — на сумму квадратов длин выражений и на само выражение.
const WORK_MAX: u64 = 1 << 28;
const EXPR_MAX: usize = 4000;

fn too_big(what: &str) -> ScriptError {
    ScriptError::Compile(format!("код слишком велик: {what}"))
}

impl Parser {
    fn new(src: &str) -> Result<Self> {
        if src.len() > TEXT_MAX {
            return Err(too_big("длина текста"));
        }
        Ok(Self {
            t: lex(src)?,
            at: 0,
            declared: Default::default(),
            defs: Vec::new(),
            depth: 0,
            made: 0,
            work: 0,
        })
    }

    /// Ещё один вложенный оператор; пару снимает `self.depth -= 1`.
    fn deeper(&mut self) -> Result<()> {
        self.depth += 1;
        self.made += 1;
        if self.depth > DEPTH_MAX {
            return Err(too_big("вложенность"));
        }
        if self.made > STMT_MAX {
            return Err(too_big("число операторов"));
        }
        Ok(())
    }
}

/// Разобрать блок кода в список операторов.
pub fn compile(src: &str) -> Result<Vec<Stmt>> {
    let mut p = Parser::new(src)?;
    let mut v = Vec::new();
    while p.at < p.t.len() {
        if p.is_op("}") {
            break;
        }
        v.push(p.stmt()?);
    }
    Ok(v)
}

/// Разобрать одно выражение (для тестов).
pub fn expr(src: &str) -> Result<Expr> {
    let mut p = Parser::new(src)?;
    let e = p.assign()?;
    if p.at != p.t.len() {
        return Err(ScriptError::Compile("лишнее после выражения".into()));
    }
    Ok(e)
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.at)
    }

    fn is_op(&self, op: &str) -> bool {
        matches!(self.peek(), Some(Tok::Op(o)) if *o == op)
    }

    fn eat(&mut self, op: &str) -> bool {
        let yes = self.is_op(op);
        if yes {
            self.at += 1;
        }
        yes
    }

    fn need(&mut self, op: &str) -> Result<()> {
        if self.eat(op) {
            Ok(())
        } else {
            Err(ScriptError::Compile(format!(
                "ждали «{op}», а там {:?} (лексема {})",
                self.peek(),
                self.at
            )))
        }
    }

    fn word(&self) -> Option<&str> {
        match self.peek() {
            Some(Tok::Name(n)) => Some(n),
            _ => None,
        }
    }

    /// Оператор.
    fn stmt(&mut self) -> Result<Stmt> {
        self.deeper()?;
        let s = self.stmt_here();
        self.depth -= 1;
        s
    }

    fn stmt_here(&mut self) -> Result<Stmt> {
        if self.eat(";") {
            return Ok(Stmt::Empty);
        }
        if self.eat("{") {
            let mut v = Vec::new();
            while !self.eat("}") {
                if self.at >= self.t.len() {
                    return Err(ScriptError::Compile("нет «}»".into()));
                }
                v.push(self.stmt()?);
            }
            return Ok(Stmt::Block(v));
        }
        // Ключевые слова — без регистра, имена — с регистром.
        let w = self.word().map(str::to_ascii_lowercase);
        match w.as_deref() {
            Some("class") => self.class(),
            Some("if") => self.if_stmt(),
            Some("while") => {
                self.at += 1;
                self.need("(")?;
                let c = self.assign()?;
                self.need(")")?;
                Ok(Stmt::While(c, Box::new(self.body()?)))
            }
            Some("for") => self.for_stmt(),
            Some("throw") => {
                self.at += 1;
                let val = if self.is_op(";") {
                    None
                } else {
                    Some(self.assign()?)
                };
                self.need(";")?;
                Ok(Stmt::Throw(val))
            }
            Some("try") => {
                self.at += 1;
                let body = Box::new(self.stmt()?);
                match self.word() {
                    Some("catch") => {
                        self.at += 1;
                        let name = if self.eat("(") {
                            let n = self
                                .word()
                                .ok_or_else(|| ScriptError::Compile("нет имени в catch".into()))?
                                .to_owned();
                            let count = self.declared.entry(n.clone()).or_default();
                            let index = *count;
                            *count += 1;
                            self.at += 1;
                            self.need(")")?;
                            Some((n, index))
                        } else {
                            None
                        };
                        Ok(Stmt::Catch(body, name, Box::new(self.stmt()?)))
                    }
                    Some("finally") => {
                        self.at += 1;
                        Ok(Stmt::Finally(body, Box::new(self.stmt()?)))
                    }
                    _ => Err(ScriptError::Compile(
                        "после try нужен catch или finally".into(),
                    )),
                }
            }
            Some(k @ ("break" | "continue" | "exit")) => {
                self.at += 1;
                self.need(";")?;
                Ok(match k {
                    "break" => Stmt::Break,
                    "continue" => Stmt::Continue,
                    _ => Stmt::Exit,
                })
            }
            Some(t)
                if TYPES.contains(&t) && matches!(self.t.get(self.at + 1), Some(Tok::Name(_))) =>
            {
                self.decl()
            }
            Some("function") if matches!(self.t.get(self.at + 1), Some(Tok::Name(_))) => {
                self.func()
            }
            _ => {
                let e = self.assign()?;
                self.need(";")?;
                Ok(Stmt::Expr(e))
            }
        }
    }

    /// Тело `for`, `while`, `if`, `else`. Без фигурных скобок оно не кончается на `if`, у которого нет
    /// последнего `else`: следующий оператор — тоже тело, а перед `}` и концом текста тело разбирается ещё раз — уже как
    /// обычные операторы после своего хозяина.
    fn body(&mut self) -> Result<Stmt> {
        let start = self.at;
        let (declared, defs) = (self.declared.clone(), self.defs.len());
        let mut v = Vec::new();
        loop {
            let s = self.stmt()?;
            let mut last = &s;
            while let Stmt::If(_, _, Some(other)) = last {
                last = other;
            }
            let open = matches!(last, Stmt::If(_, _, None));
            v.push(s);
            if !open {
                break;
            }
            if self.at >= self.t.len() || self.is_op("}") {
                self.at = start;
                self.declared = declared;
                self.defs.truncate(defs);
                break;
            }
        }
        Ok(if v.len() == 1 {
            v.remove(0)
        } else {
            Stmt::Block(v)
        })
    }

    fn if_stmt(&mut self) -> Result<Stmt> {
        self.deeper()?;
        let s = self.if_here();
        self.depth -= 1;
        s
    }

    fn if_here(&mut self) -> Result<Stmt> {
        self.at += 1;
        self.need("(")?;
        let c = self.assign()?;
        self.need(")")?;
        let then = Box::new(self.body()?);
        let is = |p: &Self, k: &str| p.word().is_some_and(|w| w.eq_ignore_ascii_case(k));
        let other = if is(self, "else") {
            self.at += 1;
            // `else if` — та же цепочка, а не тело.
            Some(Box::new(if is(self, "if") {
                self.if_stmt()?
            } else {
                self.body()?
            }))
        } else {
            None
        };
        Ok(Stmt::If(c, then, other))
    }

    fn for_stmt(&mut self) -> Result<Stmt> {
        self.at += 1;
        self.need("(")?;
        let list = |p: &mut Parser, end: &str| -> Result<Vec<Expr>> {
            let mut out = Vec::new();
            if !p.eat(end) {
                loop {
                    out.push(p.assign()?);
                    if p.eat(end) {
                        break;
                    }
                    p.need(",")?;
                }
            }
            Ok(out)
        };
        // Инициализатор цикла может объявлять счётчик.
        let decl = self
            .word()
            .is_some_and(|ty| TYPES.contains(&ty.to_ascii_lowercase().as_str()))
            && matches!(self.t.get(self.at + 1), Some(Tok::Name(_)));
        let before = if decl { Some(self.decl()?) } else { None };
        let init = if decl { vec![] } else { list(self, ";")? };
        let cond = if self.eat(";") {
            None
        } else {
            let e = self.assign()?;
            self.need(";")?;
            Some(e)
        };
        let step = list(self, ")")?;
        let stmt = Stmt::For(init, cond, step, Box::new(self.body()?));
        Ok(match before {
            Some(d) => Stmt::Block(vec![d, stmt]),
            None => stmt,
        })
    }

    /// `function имя(тип1 п1 [= литерал], ref п2, …) { тело }`.
    fn class(&mut self) -> Result<Stmt> {
        self.at += 1;
        let name = self
            .word()
            .ok_or_else(|| ScriptError::Compile("нет имени класса".into()))?
            .to_owned();
        self.declared.entry(name.clone()).or_default();
        self.at += 1;
        let mut bases = Vec::new();
        if self.eat(":") {
            loop {
                let n = self
                    .word()
                    .ok_or_else(|| ScriptError::Compile("нет имени базы".into()))?;
                let base = self
                    .defs
                    .iter()
                    .rev()
                    .find(|f| f.name == n)
                    .ok_or_else(|| ScriptError::Compile(format!("нет базы {n} в этом коде")))?;
                bases.push(base.clone());
                self.at += 1;
                if !self.eat(",") {
                    break;
                }
            }
        }
        if !self.is_op("{") {
            return Err(ScriptError::Compile(format!("нет тела класса {name}")));
        }
        let outer = std::mem::take(&mut self.declared);
        let defs = std::mem::take(&mut self.defs);
        let Stmt::Block(body) = self.stmt()? else {
            unreachable!()
        };
        self.declared = outer;
        self.defs = defs;
        let def = Arc::new(FuncDef {
            name,
            params: vec![],
            body,
            bases: Some(bases),
        });
        self.defs.push(def.clone());
        Ok(Stmt::Func(def))
    }

    fn func(&mut self) -> Result<Stmt> {
        self.at += 1;
        let name = self.word().unwrap_or_default().to_string();
        self.declared.entry(name.clone()).or_default();
        self.at += 1;
        self.need("(")?;
        let outer = std::mem::take(&mut self.declared);
        let defs = std::mem::take(&mut self.defs);
        let mut params = Vec::new();
        if !self.eat(")") {
            loop {
                let Some(first) = self.word().map(str::to_string) else {
                    return Err(ScriptError::Compile(format!(
                        "нет имени параметра функции {name}"
                    )));
                };
                self.at += 1;
                let lower = first.to_ascii_lowercase();
                let (ty, pname) = match self.word() {
                    Some(n) if TYPES.contains(&lower.as_str()) => {
                        let n = n.to_string();
                        self.at += 1;
                        (lower, n)
                    }
                    _ => ("unknown".to_string(), first),
                };
                let default = if self.eat("=") {
                    let e = self.assign()?;
                    let literal = matches!(
                        e,
                        Expr::Int(_) | Expr::Dword(_) | Expr::Float(_) | Expr::Str(_)
                    );
                    if !literal || ty == "ref" {
                        return Err(ScriptError::Compile(format!(
                            "значение по умолчанию параметра {pname} функции {name}: только литерал и не у ref"
                        )));
                    }
                    Some(e)
                } else {
                    None
                };
                self.declare(&pname)?;
                params.push(Param {
                    ty,
                    name: pname,
                    default,
                });
                if self.eat(")") {
                    break;
                }
                self.need(",")?;
            }
        }
        if !self.is_op("{") {
            return Err(ScriptError::Compile(format!("нет тела функции {name}")));
        }
        let Stmt::Block(body) = self.stmt()? else {
            unreachable!("после «{{» — блок");
        };
        self.declared = outer;
        self.defs = defs;
        let def = Arc::new(FuncDef {
            name,
            params,
            body,
            bases: None,
        });
        self.defs.push(def.clone());
        Ok(Stmt::Func(def))
    }

    fn declare(&mut self, name: &str) -> Result<()> {
        if self.declared.insert(name.into(), 1).is_some() {
            return Err(ScriptError::Compile(format!("повторное объявление {name}")));
        }
        Ok(())
    }

    /// `<тип> имя [= выражение] [, имя …];`
    fn decl(&mut self) -> Result<Stmt> {
        let ty = self.word().unwrap_or_default().to_ascii_lowercase();
        self.at += 1;
        let mut names = Vec::new();
        loop {
            let Some(name) = self.word().map(str::to_string) else {
                return Err(ScriptError::Compile("нет имени в объявлении".into()));
            };
            self.at += 1;
            let init = if self.eat("=") {
                Some(self.assign()?)
            } else {
                None
            };
            self.declare(&name)?;
            names.push((name, init));
            if !self.eat(",") {
                break;
            }
        }
        self.need(";")?;
        Ok(Stmt::Decl(ty, names))
    }

    /// Выражение до `;`, `,` или закрывающей скобки своего уровня — свёрткой ([`Fold`]).
    fn assign(&mut self) -> Result<Expr> {
        let start = self.at;
        let mut depth = 0;
        while let Some(t) = self.t.get(self.at) {
            match t {
                Tok::Op("(" | "[") => depth += 1,
                Tok::Op(")" | "]") if depth > 0 => depth -= 1,
                Tok::Op(")" | "]" | ";" | "{" | "}") => break,
                Tok::Op(",") if depth == 0 => break,
                _ => {}
            }
            self.at += 1;
        }
        let n = self.at - start;
        self.work += (n * n) as u64;
        if n > EXPR_MAX || self.work > WORK_MAX {
            return Err(too_big("выражение"));
        }
        Fold::new(&self.t[start..self.at])?
            .run()
            .map_err(|e| match e {
                ScriptError::Compile(s) => {
                    ScriptError::Compile(format!("{s} (лексемы {start}…{})", self.at))
                }
                e => e,
            })
    }
}
