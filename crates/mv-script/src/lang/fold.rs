use super::{Expr, LEVELS, Result, ScriptError, Tok};

/// Единица ряда свёртки: значение, оператор (одноместный ли), скобки (вызова ли), член, запятая.
#[derive(Clone, Debug)]
enum Unit {
    /// Готовое значение; у итога присваивания — ещё переменная, в которую писали: `x = y = 0` пишет в `x` дважды.
    Val(Expr, Option<Expr>),
    Op(&'static str, bool),
    Open(bool),
    Close,
    IndexOpen,
    IndexClose,
    Dot(String),
    Comma,
}

/// Построитель выражения игры: ряд единиц сворачивается по одной операции — индекс, вызов,
/// одноместный оператор, двухместный (по уровням, слева направо, если правее до закрывающей скобки нет открывающей),
/// присваивание. Порядок свёртки — порядок исполнения.
pub(super) struct Fold {
    units: Vec<Unit>,
    /// Исполняемые действия по порядку: одноместные, двухместные, вызовы, присваивания; операнд-действие —
    /// [`Expr::Tmp`]. Индекс и член действиями не считаются: это место, его читает тот, кто берёт значение.
    steps: Vec<Expr>,
}

impl Fold {
    pub(super) fn new(toks: &[Tok]) -> Result<Self> {
        let bad = |s: String| Err(ScriptError::Compile(s));
        let mut u: Vec<Unit> = Vec::with_capacity(toks.len());
        let mut it = toks.iter();
        while let Some(t) = it.next() {
            let after_value = matches!(
                u.last(),
                Some(Unit::Val(..) | Unit::Close | Unit::IndexClose | Unit::Dot(_))
            );
            // Минус перед числом входит в литерал, если слева нет значения.
            let minus = matches!(u.last(), Some(Unit::Op("-", true)));
            let value = match t {
                Tok::Int(v) if minus => Expr::Int(v.wrapping_neg()),
                Tok::Dword(v) if minus => Expr::Dword(v.wrapping_neg()),
                Tok::Float(v) if minus => Expr::Float(-v),
                Tok::Int(v) => Expr::Int(*v),
                Tok::Dword(v) => Expr::Dword(*v),
                Tok::Float(v) => Expr::Float(*v),
                Tok::Str(s) => Expr::Str(s.clone()),
                Tok::Name(n) => Expr::Name(n.clone()),
                Tok::Op(op) => {
                    u.push(match *op {
                        "(" => Unit::Open(after_value),
                        ")" => Unit::Close,
                        "[" => Unit::IndexOpen,
                        "]" => Unit::IndexClose,
                        "," => Unit::Comma,
                        "." | "->" => match it.next() {
                            Some(Tok::Name(n)) => Unit::Dot(n.clone()),
                            _ => return bad("нет имени члена".into()),
                        },
                        "+" if !after_value => continue,
                        "!" | "~" => Unit::Op(op, true),
                        "-" => {
                            let unary = !after_value
                                || matches!(u.last(), Some(Unit::Val(Expr::Str(_), _)));
                            if unary
                                && !matches!(
                                    it.as_slice().first(),
                                    Some(
                                        Tok::Int(_)
                                            | Tok::Dword(_)
                                            | Tok::Float(_)
                                            | Tok::Name(_)
                                            | Tok::Op("(")
                                    )
                                )
                            {
                                return bad("нет операнда унарного минуса".into());
                            }
                            Unit::Op(op, unary)
                        }
                        o if o == "=" || LEVELS.iter().any(|l| l.contains(&o)) => {
                            Unit::Op(op, false)
                        }
                        o => return bad(format!("знак «{o}» в выражении")),
                    });
                    continue;
                }
            };
            if minus && matches!(value, Expr::Int(_) | Expr::Dword(_) | Expr::Float(_)) {
                u.pop();
            }
            u.push(Unit::Val(value, None));
        }
        let mut me = Self {
            units: u,
            steps: Vec::new(),
        };
        if me
            .units
            .windows(3)
            .any(|w| matches!(w, [Unit::Open(false), Unit::Val(..), Unit::Close]))
        {
            return bad("скобки вокруг одиночного значения".into());
        }
        let mut i = 0;
        while i < me.units.len() {
            if matches!(me.units[i], Unit::Val(..)) {
                i = me.settle(i);
            }
            i += 1;
        }
        Ok(me)
    }

    /// Готовое значение на месте `i`: член за ним — часть места, скобки вокруг (не вызова) снимаются. Итог — новое место.
    fn settle(&mut self, mut i: usize) -> usize {
        loop {
            if let Some(Unit::Dot(n)) = self.units.get(i + 1)
                && let Unit::Val(e, _) = &self.units[i]
            {
                self.units[i] = Unit::Val(Expr::Member(Box::new(e.clone()), n.clone()), None);
                self.units.remove(i + 1);
            } else if i > 0
                && matches!(self.units[i - 1], Unit::Open(false))
                && matches!(self.units.get(i + 1), Some(Unit::Close))
            {
                self.units.remove(i + 1);
                self.units.remove(i - 1);
                i -= 1;
            } else {
                return i;
            }
        }
    }

    /// Готовое значение на месте `i`, не имя вызова, массива или объекта.
    fn ready(&self, i: usize) -> Option<&Expr> {
        match (self.units.get(i), self.units.get(i + 1)) {
            (Some(Unit::Val(..)), Some(Unit::Open(_) | Unit::IndexOpen | Unit::Dot(_))) => None,
            (Some(Unit::Val(e, _)), _) => Some(e),
            _ => None,
        }
    }

    /// Самая левая пара скобок `open` за значением, внутри которой только готовые значения и запятые: место значения,
    /// место закрывающей скобки и значения внутри.
    fn group(&self, index: bool) -> Option<(usize, usize, Vec<Expr>)> {
        for i in 1..self.units.len() {
            let open = match self.units[i] {
                Unit::Open(true) => !index,
                Unit::IndexOpen => index,
                _ => false,
            };
            if !open || !matches!(self.units[i - 1], Unit::Val(..)) {
                continue;
            }
            let mut inner = Vec::new();
            for (j, u) in self.units.iter().enumerate().skip(i + 1) {
                match u {
                    Unit::Val(e, _) => inner.push(e.clone()),
                    Unit::Comma => {}
                    Unit::Close if !index => return Some((i - 1, j, inner)),
                    Unit::IndexClose if index => return Some((i - 1, j, inner)),
                    _ => break,
                }
            }
        }
        None
    }

    /// Двухместный оператор, который сворачивается следующим.
    fn operator(&self) -> Option<usize> {
        let mut found = [None; LEVELS.len()];
        let mut blocked = false;
        for (i, u) in self.units.iter().enumerate().rev() {
            match u {
                Unit::Close => blocked = false,
                Unit::Open(_) => blocked = true,
                Unit::Op(op, false)
                    if !blocked
                        && i > 0
                        && matches!(self.units[i - 1], Unit::Val(..))
                        && self.ready(i + 1).is_some() =>
                {
                    if let Some(level) = LEVELS.iter().position(|l| l.contains(op)) {
                        found[level] = Some(i);
                    }
                }
                _ => {}
            }
        }
        found.into_iter().rev().flatten().next()
    }

    /// Действие вместо единиц `from..=to`.
    fn step(&mut self, from: usize, to: usize, e: Expr, place: Option<Expr>) {
        let tmp = Expr::Tmp(self.steps.len());
        self.steps.push(e);
        self.units.splice(from..=to, [Unit::Val(tmp, place)]);
        self.settle(from);
    }

    fn once(&mut self) -> Result<bool> {
        if let Some((at, end, inner)) = self.group(true) {
            if inner.is_empty() {
                return Err(ScriptError::Compile("пустой индекс".into()));
            }
            let Unit::Val(base, _) = self.units[at].clone() else {
                return Ok(false);
            };
            let e = inner
                .into_iter()
                .fold(base, |e, i| Expr::Index(Box::new(e), Box::new(i)));
            self.units.splice(at..=end, [Unit::Val(e, None)]);
            self.settle(at);
            return Ok(true);
        }
        if let Some((at, end, args)) = self.group(false) {
            let Unit::Val(head, _) = self.units[at].clone() else {
                return Ok(false);
            };
            self.step(at, end, Expr::Call(Box::new(head), args), None);
            return Ok(true);
        }
        for i in 0..self.units.len() {
            if let Unit::Op(op, true) = self.units[i]
                && let Some(e) = self.ready(i + 1)
            {
                let e = Expr::Unary(op, Box::new(e.clone()));
                self.step(i, i + 1, e, None);
                return Ok(true);
            }
        }
        if let Some(i) = self.operator()
            && let (Unit::Val(a, _), Unit::Op(op, _), Some(b)) =
                (&self.units[i - 1], &self.units[i], self.ready(i + 1))
        {
            let e = Expr::Binary(op, Box::new(a.clone()), Box::new(b.clone()));
            self.step(i - 1, i + 1, e, None);
            return Ok(true);
        }
        for i in 1..self.units.len() {
            if let (Unit::Val(a, place), Unit::Op("=", _), Some(b)) =
                (&self.units[i - 1], &self.units[i], self.ready(i + 1))
            {
                let place = place.as_ref().unwrap_or(a).clone();
                let e = Expr::Assign(Box::new(place.clone()), Box::new(b.clone()));
                self.step(i - 1, i + 1, e, Some(place));
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn run(mut self) -> Result<Expr> {
        while self.units.len() > 1 {
            if !self.once()? {
                return Err(ScriptError::Compile("выражение не сворачивается".into()));
            }
        }
        let Some(Unit::Val(last, _)) = self.units.pop() else {
            return Err(ScriptError::Compile("нет значения в выражении".into()));
        };
        // Без вызовов и присваиваний порядок действий ничего не меняет.
        let pure = !(self.steps.iter()).any(|e| matches!(e, Expr::Call(..) | Expr::Assign(..)));
        let mut order = Vec::with_capacity(self.steps.len());
        natural(&last, &self.steps, &mut order);
        if pure || order.iter().copied().eq(0..self.steps.len()) {
            return Ok(inline(last, &mut self.steps));
        }
        if !matches!(last, Expr::Tmp(k) if k + 1 == self.steps.len()) {
            self.steps.push(last);
        }
        Ok(Expr::Steps(self.steps))
    }
}

/// Место или литерал, уже посчитанное: читается тогда, когда исполняется взявшее его действие.
pub(crate) fn lazy(e: &Expr) -> bool {
    match e {
        Expr::Int(_)
        | Expr::Dword(_)
        | Expr::Float(_)
        | Expr::Str(_)
        | Expr::Name(_)
        | Expr::Tmp(_) => true,
        Expr::Index(a, i) => lazy(a) && lazy(i),
        Expr::Member(a, _) => lazy(a),
        _ => false,
    }
}

/// В каком порядке действия `steps` исполнит обычный обход дерева (`run::Ctx::eval`).
fn natural(e: &Expr, steps: &[Expr], out: &mut Vec<usize>) {
    match e {
        Expr::Tmp(k) => {
            natural(&steps[*k], steps, out);
            out.push(*k);
        }
        Expr::Binary(_, a, b) => {
            natural(a, steps, out);
            natural(b, steps, out);
        }
        Expr::Assign(target, value) | Expr::Index(target, value) => {
            natural(value, steps, out);
            natural(target, steps, out);
        }
        Expr::Unary(_, a) | Expr::Member(a, _) => natural(a, steps, out),
        Expr::Call(f, args) => {
            natural(f, steps, out);
            for a in args {
                natural(a, steps, out);
            }
        }
        _ => {}
    }
}

/// Дерево из действий: порядок обхода совпал с порядком свёртки.
fn inline(e: Expr, steps: &mut [Expr]) -> Expr {
    let mut go = |e: Box<Expr>| Box::new(inline(*e, steps));
    match e {
        Expr::Tmp(k) => {
            let e = std::mem::replace(&mut steps[k], Expr::Int(0));
            inline(e, steps)
        }
        Expr::Unary(op, a) => Expr::Unary(op, go(a)),
        Expr::Binary(op, a, b) => Expr::Binary(op, go(a), go(b)),
        Expr::Assign(a, b) => Expr::Assign(go(a), go(b)),
        Expr::Index(a, b) => Expr::Index(go(a), go(b)),
        Expr::Member(a, n) => Expr::Member(go(a), n),
        Expr::Call(f, args) => {
            let f = go(f);
            Expr::Call(f, args.into_iter().map(|a| inline(a, steps)).collect())
        }
        e => e,
    }
}
