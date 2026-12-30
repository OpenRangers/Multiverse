//! Язык выражений текстовых квестов: короткая и полная подготовка, вычисление по главному знаку,
//! значения (целое, дробь, диапазон), операции с насыщением.

use crate::rng::TqRng;

/// Насыщение целых итогов и перевода дроби в целое.
const SAT: i64 = 2_000_000_000;

/// Подготовленное выражение.
#[derive(Clone, Debug, PartialEq)]
pub enum Prepared {
    /// Не задано: пусто (сравнение с `[pK]` места вызова идёт по обёрнутому тексту и на деле не срабатывает).
    Empty,
    /// Подготовка не удалась — у места вызова «ошибка».
    Error,
    Ok(String),
}

/// Ошибка вычисления.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvalError;

/// Итог дробного действия — 24 значащих бита, как у `f32`: к ближайшему, при равенстве — к чётному.
pub(crate) fn r24(x: f64) -> f64 {
    f64::from(x as f32)
}

/// Дробь литерала: по цифрам, каждое действие — в `f32`; запятые после первой пропускаются.
fn literal(s: &[char]) -> f32 {
    let mut v = 0f32;
    let mut div = 0f32;
    for c in s {
        match c.to_digit(10) {
            Some(d) if div == 0.0 => v = v * 10.0 + d as f32,
            Some(d) => {
                v += d as f32 / div;
                div *= 10.0;
            }
            None if div == 0.0 => div = 10.0,
            None => {}
        }
    }
    v
}

/// Диапазон — список отрезков; пустой — 0 без тяг.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Range(pub Vec<(i64, i64)>);

/// Значение.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i32),
    Float(f64),
    Range(Range),
}

impl Range {
    /// Текст `[a..b;c;d..e]` (`..` или `h`, скобки не обязательны): числа со знаком, `..` объединяет числа в отрезок
    /// от наименьшего до наибольшего, `;` и конец закрывают отрезок.
    pub fn parse(text: &str) -> Range {
        let t = text.replace("..", "h");
        let mut segs = Vec::new();
        let mut nums: Vec<i64> = Vec::new();
        let mut cur: Option<i64> = None;
        let mut neg = false;
        let close_num = |cur: &mut Option<i64>, neg: &mut bool, nums: &mut Vec<i64>| {
            if let Some(v) = cur.take() {
                nums.push(if *neg { -v } else { v });
            }
            *neg = false;
        };
        for c in t.chars() {
            match c {
                '0'..='9' => {
                    let d = i64::from(c as u8 - b'0');
                    cur = Some(cur.unwrap_or(0).saturating_mul(10).saturating_add(d));
                }
                '-' => {
                    close_num(&mut cur, &mut neg, &mut nums);
                    neg = !neg;
                }
                'h' => close_num(&mut cur, &mut neg, &mut nums),
                ';' | ']' => {
                    close_num(&mut cur, &mut neg, &mut nums);
                    if let (Some(&a), Some(&b)) = (nums.iter().min(), nums.iter().max()) {
                        segs.push((a, b));
                    }
                    nums.clear();
                }
                _ => {}
            }
        }
        close_num(&mut cur, &mut neg, &mut nums);
        if let (Some(&a), Some(&b)) = (nums.iter().min(), nums.iter().max()) {
            segs.push((a, b));
        }
        Range(segs)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Случайное значение: `r = Random(S)`, отрезок по `r`, `a + Random(b − a + 1)`; пусто — 0 без тяг.
    pub fn random(&self, rng: &mut dyn TqRng) -> i64 {
        if self.0.is_empty() {
            return 0;
        }
        let total: i64 = self.0.iter().map(|(a, b)| b - a + 1).sum();
        let mut r = i64::from(rng.below(total.clamp(0, i64::from(u32::MAX)) as u32));
        let mut pick = *self.0.last().unwrap();
        for &(a, b) in &self.0 {
            let n = b - a + 1;
            if r < n {
                pick = (a, b);
                break;
            }
            r -= n;
        }
        let (a, b) = pick;
        a + i64::from(rng.below((b - a + 1).clamp(0, i64::from(u32::MAX)) as u32))
    }

    /// Принадлежность `Round(x)` (половина к чётному) хотя бы одному отрезку.
    pub fn contains(&self, x: f64) -> bool {
        let v = x.round_ties_even() as i64;
        self.0.iter().any(|&(a, b)| a <= v && v <= b)
    }

    fn min(&self) -> i64 {
        self.0.iter().map(|s| s.0).min().unwrap_or(0)
    }

    fn max(&self) -> i64 {
        self.0.iter().map(|s| s.1).max().unwrap_or(0)
    }

    /// Запись после полной подготовки: `[a]` или `[ahb]` через `;`.
    fn write(&self) -> String {
        let parts: Vec<String> = self
            .0
            .iter()
            .map(|&(a, b)| {
                if a == b {
                    a.to_string()
                } else {
                    format!("{a}h{b}")
                }
            })
            .collect();
        format!("[{}]", parts.join(";"))
    }
}

/// Приведение слов — обе подготовки.
fn words(text: &str) -> String {
    const REPL: [(&str, &str); 13] = [
        ("pct", "%"),
        ("div", "f"),
        ("mod", "g"),
        ("in", "#"),
        ("to", "$"),
        ("or", "|"),
        ("and", "&"),
        ("<>", "e"),
        (">=", "c"),
        ("<=", "b"),
        ("..", "h"),
        (".", ","),
        ("  ", " "),
    ];
    let mut s = crate::qmm::trim(text).to_lowercase();
    loop {
        let before = s.clone();
        for (a, b) in REPL {
            s = s.replace(a, b);
        }
        s.retain(|c| !"dmotian".contains(c));
        if s == before {
            break;
        }
    }
    const NEAR: &str = "%fg#$|&ecbh*+/-()><=[]{}";
    loop {
        let c: Vec<char> = s.chars().collect();
        let mut out = String::with_capacity(s.len());
        for (i, &ch) in c.iter().enumerate() {
            let prev = i.checked_sub(1).map(|j| c[j]);
            let next = c.get(i + 1).copied();
            let near = |x: Option<char>| x.is_some_and(|x| NEAR.contains(x));
            if ch == ' ' && (near(prev) || near(next)) {
                continue;
            }
            out.push(ch);
        }
        if out == s {
            break;
        }
        s = out;
    }
    format!("({s})")
}

/// Короткая подготовка: изменения вида 3. Пустой текст — не задано.
pub fn prepare_short(text: &str) -> Prepared {
    if crate::qmm::trim(text).is_empty() {
        return Prepared::Empty;
    }
    Prepared::Ok(words(text))
}

/// Знаки операций.
const OPS: &str = "^+-*/#%$cbefg=><&|";

/// Ранг знака: больше — слабее.
fn rank(c: char) -> u8 {
    match c {
        '^' | '/' | 'f' | 'g' => 1,
        '*' | '%' => 2,
        '-' => 3,
        '+' => 4,
        '$' => 5,
        '#' => 6,
        '<' | '>' | '=' | 'b' | 'c' | 'e' => 7,
        '&' => 8,
        '|' => 9,
        _ => 0,
    }
}

/// Серия знаков подряд — один знак: минусы по чётности, из прочих — самый слабый, при равенстве левый.
fn squash_run(run: &[char]) -> char {
    let mut cand: Vec<(char, usize)> = Vec::new();
    if let Some(first) = run.iter().position(|c| *c == '+' || *c == '-') {
        let minus = run.iter().filter(|c| **c == '-').count();
        cand.push((if minus % 2 == 1 { '-' } else { '+' }, first));
    }
    for (i, &c) in run.iter().enumerate() {
        if c != '+' && c != '-' {
            cand.push((c, i));
        }
    }
    cand.sort_by_key(|&(c, i)| (std::cmp::Reverse(rank(c)), i));
    cand[0].0
}

/// Один проход правил куска вне скобок `[ ]`.
fn outside_pass(s: &[char]) -> Vec<char> {
    let digit = |c: char| c.is_ascii_digit();
    // Неявное умножение и запятые.
    let mut a: Vec<char> = Vec::with_capacity(s.len() + 4);
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let n = s.get(i + 1).copied();
        match (c, n) {
            (',', Some(',')) => {
                i += 1;
                continue;
            }
            ('(', Some(',')) => {
                a.extend(['(', '0']);
                i += 1;
                continue;
            }
            (')', Some(',')) => {
                a.extend([')', '*', '0']);
                i += 1;
                continue;
            }
            _ => {}
        }
        a.push(c);
        if let Some(n) = n {
            let star = (c == ')' && n == '(')
                || (digit(c) && n == '(')
                || (c == ')' && digit(n))
                || (c == ',' && n == '(');
            if star {
                a.push('*');
            }
        }
        i += 1;
    }
    // Серии знаков.
    let mut b: Vec<char> = Vec::with_capacity(a.len());
    let mut i = 0;
    while i < a.len() {
        if OPS.contains(a[i]) {
            let j = (i..a.len())
                .find(|&k| !OPS.contains(a[k]))
                .unwrap_or(a.len());
            if j - i > 1 {
                b.push(squash_run(&a[i..j]));
            } else {
                b.push(a[i]);
            }
            i = j;
        } else {
            b.push(a[i]);
            i += 1;
        }
    }
    // Знаки после `(` и перед `)`.
    const AFTER_OPEN: &str = "+*/&|#$%cbefg<>=";
    const BEFORE_CLOSE: &str = "-+*/&%|$#cbefg><=";
    let mut out: Vec<char> = Vec::with_capacity(b.len());
    for (i, &c) in b.iter().enumerate() {
        if i > 0 && b[i - 1] == '(' && AFTER_OPEN.contains(c) {
            continue;
        }
        if b.get(i + 1) == Some(&')') && BEFORE_CLOSE.contains(c) {
            continue;
        }
        out.push(c);
    }
    out
}

/// Кусок вне `[ ]`: фильтр знаков и правила до неподвижности.
fn tidy_outside(piece: &[char]) -> Vec<char> {
    let mut s: Vec<char> = piece
        .iter()
        .copied()
        .filter(|c| OPS.contains(*c) || c.is_ascii_digit() || ",() ".contains(*c))
        .collect();
    loop {
        let next = outside_pass(&s);
        if next == s {
            return s;
        }
        s = next;
    }
}

/// Кусок внутри `[ ]` (без скобок): ссылка на параметр или диапазон. `None` — ошибка.
fn tidy_inside(piece: &[char]) -> Option<String> {
    if piece.contains(&'p') {
        let start = piece.iter().position(|c| c.is_ascii_digit())?;
        let n: String = piece[start..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .take(3)
            .collect();
        let n: u32 = n.parse().ok()?;
        return (n != 0).then(|| format!("[p{n}]"));
    }
    if !piece
        .iter()
        .all(|c| c.is_ascii_digit() || "-h;".contains(*c))
    {
        return None;
    }
    let mut s: String = piece.iter().collect();
    loop {
        let before = s.clone();
        for (a, b) in [
            ("--", ""),
            (";;", ";"),
            ("h;", ";"),
            (";h", ";"),
            ("-;", ";"),
            ("-h", "h"),
            ("hh", "h"),
        ] {
            s = s.replace(a, b);
        }
        if s == before {
            break;
        }
    }
    if s.is_empty() {
        return None;
    }
    Some(Range::parse(&s).write())
}

/// Полная подготовка: `k` — параметр по умолчанию места вызова (условие и `{…}` — 0, выбор события и
/// `[dN:…]` — 1).
pub fn prepare_full(text: &str, k: u32) -> Prepared {
    if crate::qmm::trim(text).is_empty() {
        return Prepared::Empty;
    }
    let w: Vec<char> = words(text).chars().collect();
    // 1. Куски вне и внутри `[ ]`.
    let mut s = String::new();
    let mut i = 0;
    while i < w.len() {
        if w[i] == '[' {
            let Some(end) = w[i + 1..].iter().position(|c| *c == ']') else {
                break;
            };
            let Some(inner) = tidy_inside(&w[i + 1..i + 1 + end]) else {
                return Prepared::Error;
            };
            s.push_str(&inner);
            i += end + 2;
        } else {
            let end = w[i..]
                .iter()
                .position(|c| *c == '[')
                .map_or(w.len(), |p| i + p);
            s.extend(tidy_outside(&w[i..end]));
            i = end;
        }
    }
    // 2. Неявное умножение со скобками `[ ]`.
    let s = brackets_pass(&s);
    // 3. Числа.
    let Some(s) = numbers_pass(&s) else {
        return Prepared::Error;
    };
    // 4. Скобки `( )`.
    let mut depth = 0i32;
    for c in s.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return Prepared::Error;
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Prepared::Error;
    }
    // 5. Не задано.
    let inner = s
        .strip_prefix('(')
        .and_then(|x| x.strip_suffix(')'))
        .unwrap_or(&s);
    // Игра сравнивает с `[pK]` уже обёрнутый текст: `([p1])` не равно `[p1]` — номер параметра «не
    // задано» не даёт, остаётся только пусто.
    if s.is_empty() || inner.is_empty() || s == format!("[p{k}]") {
        return Prepared::Empty;
    }
    Prepared::Ok(s)
}

fn brackets_pass(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 4);
    for (i, &ch) in c.iter().enumerate() {
        out.push(ch);
        let Some(&n) = c.get(i + 1) else {
            continue;
        };
        let star = (ch == ')' && n == '[')
            || (ch == ']' && n == '(')
            || (ch == ']' && n == '[')
            || (ch == ']' && n.is_ascii_digit())
            || (ch.is_ascii_digit() && n == '[')
            || (ch == ',' && n == '[');
        if star {
            out.push('*');
        }
        if (ch == '-' || ch == ']') && n == ',' {
            if ch == ']' {
                out.push('*');
            }
            out.push('0');
        }
    }
    out
}

fn numbers_pass(s: &str) -> Option<String> {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut inside = false;
    while i < c.len() {
        let ch = c[i];
        if ch == '[' {
            inside = true;
        } else if ch == ']' {
            inside = false;
        }
        if !inside && (ch.is_ascii_digit() || ch == ',') {
            let j = (i..c.len())
                .find(|&k| !(c[k].is_ascii_digit() || c[k] == ','))
                .unwrap_or(c.len());
            let num: String = c[i..j].iter().collect();
            let x: f64 = num.replace(',', ".").parse().ok()?;
            if x > 999_999_999.0 {
                out.push_str("999999999");
            } else if x != 0.0 && x < 0.0001 {
                out.push_str("0.0001");
            } else {
                out.push_str(&num);
            }
            i = j;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    Some(out)
}

/// Подстановка параметров: `[pN]` → значение (отрицательное — `(0-5)`); номера, которых нет, остаются.
fn substitute(s: &str, params: &[i32]) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find("[p") {
        out.push_str(&rest[..p]);
        let tail = &rest[p + 2..];
        let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
        let close = tail[digits.len()..].starts_with(']');
        let value = digits
            .parse::<usize>()
            .ok()
            .filter(|n| close && *n >= 1)
            .and_then(|n| params.get(n - 1));
        match value {
            Some(&v) if v < 0 => {
                out.push_str(&format!("(0-{})", -i64::from(v)));
                rest = &tail[digits.len() + 1..];
            }
            Some(&v) => {
                out.push_str(&v.to_string());
                rest = &tail[digits.len() + 1..];
            }
            None => {
                out.push_str("[p");
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Кусок как значение; `None` — не значение.
fn as_value(s: &[char]) -> Option<Value> {
    if s.is_empty() {
        return Some(Value::Int(0));
    }
    if s.iter().all(|c| c.is_ascii_digit()) {
        let v = s.iter().fold(0i32, |a, c| {
            a.wrapping_mul(10).wrapping_add(*c as i32 - '0' as i32)
        });
        return Some(Value::Int(v));
    }
    if s.iter().all(|c| c.is_ascii_digit() || *c == ',') {
        return Some(Value::Float(f64::from(literal(s))));
    }
    if s[0] == '[' && *s.last().unwrap() == ']' && s.iter().all(|c| "0123456789[]h;-".contains(*c))
    {
        let t: String = s.iter().collect();
        return Some(Value::Range(Range::parse(&t)));
    }
    None
}

/// Число операнда: целое или дробь; диапазон — случайное значение.
#[derive(Clone, Copy, Debug)]
enum Num {
    I(i64),
    F(f64),
}

impl Num {
    fn f(self) -> f64 {
        match self {
            Num::I(x) => x as f64,
            Num::F(x) => x,
        }
    }
}

fn num(v: &Value, rng: &mut dyn TqRng) -> Num {
    match v {
        Value::Int(x) => Num::I(i64::from(*x)),
        Value::Float(x) => Num::F(*x),
        Value::Range(r) => Num::I(r.random(rng)),
    }
}

/// Целый итог с насыщением: сравнение с пределом — по округлённому до 24 бит, сам итог точный.
fn sat(x: i64) -> Value {
    let r = r24(x as f64);
    Value::Int(if r > SAT as f64 {
        SAT as i32
    } else if r < -SAT as f64 {
        -SAT as i32
    } else {
        x as i32
    })
}

fn sat_f(x: f64) -> Value {
    Value::Int(x.clamp(-SAT as f64, SAT as f64) as i32)
}

fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// Отрезки операнда склейки and/or: диапазон — его отрезки, число — `[x]`, дробь — `Trunc`.
fn segments(v: &Value) -> Vec<(i64, i64)> {
    match v {
        Value::Range(r) => r.0.clone(),
        Value::Int(x) => vec![(i64::from(*x), i64::from(*x))],
        Value::Float(x) => vec![(x.trunc() as i64, x.trunc() as i64)],
    }
}

/// Граница операнда `to`: у диапазона — мин или макс, у дроби — `Round`.
fn bound(v: &Value, lo: bool) -> i64 {
    match v {
        Value::Range(r) => {
            if lo {
                r.min()
            } else {
                r.max()
            }
        }
        Value::Int(x) => i64::from(*x),
        Value::Float(x) => x.round_ties_even() as i64,
    }
}

/// Операция `op`; тяги — левый операнд, потом правый.
fn apply(op: char, l: &Value, r: &Value, rng: &mut dyn TqRng) -> Value {
    let both_range = matches!(l, Value::Range(_)) && matches!(r, Value::Range(_));
    match op {
        '$' => {
            let (mut a, mut b) = (bound(l, true), bound(r, false));
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            return Value::Range(Range(vec![(a, b)]));
        }
        '#' => {
            let hit = match (l, r) {
                (Value::Range(_), Value::Range(rr)) => {
                    let x = num(l, rng).f();
                    rr.contains(x)
                }
                (Value::Range(lr), _) => lr.contains(num(r, rng).f()),
                (_, Value::Range(rr)) => rr.contains(num(l, rng).f()),
                _ => num(l, rng).f() == num(r, rng).f(),
            };
            return Value::Int(i32::from(hit));
        }
        '&' | '|' if matches!(l, Value::Range(_)) || matches!(r, Value::Range(_)) => {
            let mut s = segments(l);
            s.extend(segments(r));
            return Value::Range(Range(s));
        }
        _ => {}
    }
    let _ = both_range;
    let a = num(l, rng);
    let b = num(r, rng);
    let ints = matches!((a, b), (Num::I(_), Num::I(_)));
    let (x, y) = (a.f(), b.f());
    let b01 = |v: bool| Value::Int(i32::from(v));
    match op {
        '+' | '-' | '*' => {
            if let (Num::I(p), Num::I(q)) = (a, b) {
                sat(match op {
                    '+' => p + q,
                    '-' => p - q,
                    _ => p.saturating_mul(q),
                })
            } else {
                Value::Float(r24(match op {
                    '+' => x + y,
                    '-' => x - y,
                    _ => x * y,
                }))
            }
        }
        '/' => match (a, b) {
            (Num::I(p), Num::I(0)) => sat(if p < 0 { -SAT } else { SAT }),
            (Num::I(p), Num::I(q)) if p % q == 0 => sat(p / q),
            _ if !ints && y == 0.0 => Value::Int(0),
            _ => Value::Float(r24(x / y)),
        },
        'f' => match (a, b) {
            (Num::I(p), Num::I(0)) => sat(if p < 0 { -SAT } else { SAT }),
            (Num::I(p), Num::I(q)) => sat(p / q),
            _ if y == 0.0 => Value::Int(0),
            _ => sat_f(r24(x / y).trunc()),
        },
        'g' => match (a, b) {
            (Num::I(p), Num::I(0)) => sat(if p < 0 { -SAT } else { SAT }),
            (Num::I(p), Num::I(q)) => sat(p.signum() * (p.abs() % q.abs())),
            _ => {
                let yt = y.trunc();
                if yt == 0.0 {
                    Value::Int(0)
                } else {
                    let ax = x.abs();
                    let ay = yt.abs();
                    Value::Float(sign(x) * r24(ax - r24(r24(ax / ay).trunc() * ay)).trunc())
                }
            }
        },
        '^' => {
            let p = r24(x.abs().powf(y));
            if ints {
                if p > SAT as f64 {
                    sat_f(sign(x) * SAT as f64)
                } else {
                    sat_f((sign(x) * p).round_ties_even())
                }
            } else {
                Value::Float(sign(x) * p)
            }
        }
        '%' => Value::Float(r24(x * r24(1.0 + r24(y * 0.01)))),
        '<' => b01(x < y),
        '>' => b01(x > y),
        '=' => b01(x == y),
        'b' => b01(x <= y),
        'c' => b01(x >= y),
        'e' => b01(x != y),
        '&' => b01(x != 0.0 && y != 0.0),
        '|' => b01(x != 0.0 || y != 0.0),
        _ => Value::Int(0),
    }
}

/// Разбор и вычисление куска: значение, скобки, главный знак (наибольший ранг, при равенстве правый), правая
/// часть первой.
fn eval_chars(s: &[char], rng: &mut dyn TqRng, depth: u32) -> Result<Value, EvalError> {
    if depth > 400 {
        return Err(EvalError);
    }
    if let Some(v) = as_value(s) {
        return Ok(v);
    }
    if s.first() == Some(&'(') && s.last() == Some(&')') {
        let mut d = 0i32;
        let mut wraps = true;
        for (i, &c) in s.iter().enumerate() {
            match c {
                '(' => d += 1,
                ')' => d -= 1,
                _ => {}
            }
            if d == 0 && i + 1 < s.len() {
                wraps = false;
                break;
            }
        }
        if wraps {
            let inner = &s[1..s.len() - 1];
            if inner.is_empty() {
                return Err(EvalError);
            }
            return eval_chars(inner, rng, depth + 1);
        }
    }
    let (mut round, mut square) = (0i32, 0i32);
    let mut main: Option<(usize, u8)> = None;
    for (i, &c) in s.iter().enumerate() {
        match c {
            '(' => round += 1,
            ')' => round -= 1,
            '[' => square += 1,
            ']' => square -= 1,
            _ if round == 0 && square == 0 => {
                let r = rank(c);
                if r > 0 && main.is_none_or(|(_, m)| r >= m) {
                    main = Some((i, r));
                }
            }
            _ => {}
        }
    }
    let (i, _) = main.ok_or(EvalError)?;
    let right = eval_chars(&s[i + 1..], rng, depth + 1)?;
    let left = eval_chars(&s[..i], rng, depth + 1)?;
    Ok(apply(s[i], &left, &right, rng))
}

/// Вычислить подготовленное выражение при значениях параметров `params` (номер `N` — `params[N − 1]`).
pub fn eval(p: &str, params: &[i32], rng: &mut dyn TqRng) -> Result<Value, EvalError> {
    let s: Vec<char> = substitute(p, params).chars().collect();
    eval_chars(&s, rng, 0)
}

/// Перевод в целое: дробь — зажим ±2·10⁹ или `Round(f32(x + 10⁻¹¹))` к чётному; диапазон — случайное значение.
pub fn to_int(v: &Value, rng: &mut dyn TqRng) -> i32 {
    match v {
        Value::Int(x) => *x,
        Value::Float(x) => {
            if *x < -(SAT as f64) {
                -(SAT as i32)
            } else if *x > SAT as f64 {
                SAT as i32
            } else {
                r24(x + 1e-11).round_ties_even() as i32
            }
        }
        Value::Range(r) => r.random(rng).clamp(-SAT, SAT) as i32,
    }
}

/// Вычислить и перевести в целое; `Err` — ошибка вычисления.
pub fn eval_int(
    p: &Prepared,
    params: &[i32],
    rng: &mut dyn TqRng,
) -> Option<Result<i32, EvalError>> {
    match p {
        Prepared::Empty => None,
        Prepared::Error => Some(Err(EvalError)),
        Prepared::Ok(s) => Some(eval(s, params, rng).map(|v| to_int(&v, rng))),
    }
}
