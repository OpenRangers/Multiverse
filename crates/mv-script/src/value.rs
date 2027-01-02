//! Значения языка и переменные: 11 видов, как у переменных в `.scr` и в сейве.

use serde::{Deserialize, Serialize};
mod array;
pub use array::{Array, Items};
pub(crate) use array::{keep_links, named_mut};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Value {
    #[default]
    Empty,
    Int(i32),
    Dword(u32),
    Float(#[serde(with = "float")] f64),
    Str(String),
    /// Виды 5…8 и 10: номер вида, значения нет.
    Kind(u8),
    /// Вид 6 у локальной переменной скрипта в сейве: имя библиотечной функции.
    Lib(String),
    Array(Array),
    /// Экземпляр живёт только в памяти скрипта.
    #[serde(untagged, skip_deserializing)]
    Instance(crate::run::classes::Instance),
}

/// Дробное в файле партии. Деление на ноль даёт бесконечность, а JSON её не пишет: файл сохранялся и
/// больше не читался. Такие числа — словами.
mod float {
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    pub fn serialize<S: Serializer>(x: &f64, s: S) -> Result<S::Ok, S::Error> {
        if x.is_finite() {
            x.serialize(s)
        } else {
            s.serialize_str(&x.to_string())
        }
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Read {
        Number(f64),
        Word(String),
        Null(()),
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
        match Read::deserialize(d)? {
            Read::Number(x) => Ok(x),
            Read::Word(s) => s.parse().map_err(Error::custom),
            // Файлы, записанные раньше.
            Read::Null(()) => Ok(f64::INFINITY),
        }
    }
}

/// Переменная: имя и значение.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Var {
    pub name: String,
    pub value: Value,
}

impl Var {
    /// Та же переменная ещё у одного владельца: массив не копируется ([`Value::share`]).
    pub(crate) fn share(&self) -> Self {
        Self {
            name: self.name.clone(),
            value: self.value.share(),
        }
    }
}

/// Точность дробных в скриптах: игра считает их словом x87 с мантиссой 24 бита — итог каждого
/// действия округляется к ближайшему, при равенстве — к чётному, как у `f32`, но порядок числа не ограничен.
pub fn r24(x: f64) -> f64 {
    let bits = x.to_bits();
    let (tail, half) = (bits & ((1 << 29) - 1), 1 << 28);
    let base = bits - tail;
    f64::from_bits(if tail > half || (tail == half && base >> 29 & 1 == 1) {
        base + (1 << 29)
    } else {
        base
    })
}

/// Степень десяти литерала — возведением через квадраты, каждое действие с округлением.
fn pow10(mut n: u32) -> f64 {
    let (mut p, mut b) = (1.0, 10.0);
    while n > 0 {
        if n & 1 == 1 {
            p = r24(p * b);
        }
        b = r24(b * b);
        n >>= 1;
    }
    p
}

/// `x · 10ⁿ` при записи дробного: точные степени, 32 и больше — отдельными
/// действиями.
fn scale10(mut x: f64, n: i32) -> f64 {
    let mut left = n.unsigned_abs();
    while left > 0 {
        let k = if !left.is_multiple_of(32) {
            left % 32
        } else {
            left.min(288)
        };
        let p: f64 = format!("1e{k}").parse().unwrap_or(1.0);
        x = r24(if n > 0 { x * p } else { x / p });
        left -= k;
    }
    x
}

/// Дробный литерал: цифры дробной части набираются с округлением до 24 бит на каждом шаге, затем
/// делятся на степень десяти и складываются с целой частью. `None` — не литерал.
pub(crate) fn literal(s: &str) -> Option<f64> {
    let exact: f64 = s.parse().ok()?;
    let (num, exp) = match s.split_once(['e', 'E']) {
        Some((n, e)) => (n, e.parse::<i32>().ok()?),
        None => (s, 0),
    };
    let (int, frac) = num.split_once('.')?;
    if !exact.is_finite() || exp.abs() > 400 {
        return Some(exact);
    }
    let digits = frac.bytes().fold(0.0, |d, c| {
        r24(r24(d * 10.0) + f64::from(c.wrapping_sub(b'0')))
    });
    let v = r24(r24(digits / pow10(frac.len() as u32)) + int.parse::<f64>().ok()?);
    Some(match exp {
        0 => v,
        1.. => r24(v * pow10(exp.unsigned_abs())),
        _ => r24(v / pow10(exp.unsigned_abs())),
    })
}

/// Дробное из строки: цифры, первая точка и минус в любом месте; каждое действие —
/// с округлением до 24 бит.
fn text_float(s: &str) -> f64 {
    let (mut v, mut unit) = (0.0, 0.0);
    for c in s.bytes() {
        match c {
            b'.' if unit == 0.0 => unit = 10.0,
            b'0'..=b'9' => {
                let d = f64::from(c - b'0');
                if unit == 0.0 {
                    v = r24(r24(v * 10.0) + d);
                } else {
                    v = r24(r24(d / unit) + v);
                    unit = r24(unit * 10.0);
                }
            }
            _ => {}
        }
    }
    if s.contains('-') { -v } else { v }
}

/// Целое из строки: все её цифры подряд, прочие знаки пропущены; минус — только первым знаком.
pub fn text_int(s: &str) -> i32 {
    let n = s.bytes().filter(u8::is_ascii_digit).fold(0i32, |a, c| {
        a.wrapping_mul(10).wrapping_add(i32::from(c - b'0'))
    });
    if s.starts_with('-') {
        n.wrapping_neg()
    } else {
        n
    }
}

/// Дробное как текст: до 15 знаков, счёт с мантиссой 24 бита, поэтому верны первые
/// 7–8 цифр: 0,5 — `0.499999992153375`.
pub fn float_text(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    if !x.is_finite() {
        return if x.is_nan() {
            "NAN"
        } else if x > 0.0 {
            "INF"
        } else {
            "-INF"
        }
        .into();
    }
    let v = x.abs();
    let e = ((v.to_bits() >> 52) & 0x7FF) as i32 - 1023;
    let mut p = (e * 19728).div_euclid(65536) + 1;
    let mut n = scale10(v, 18 - p).round_ties_even();
    if n >= 1e18 {
        n = r24(n / 10.0).round_ties_even();
        p += 1;
    }
    // 18 цифр, остаются 15; шестнадцатая округляет.
    let mut m = (n as u64 + 500) / 1000;
    if m >= 1_000_000_000_000_000 {
        m /= 10;
        p += 1;
    }
    let all = format!("{m:015}");
    let digits = all.trim_end_matches('0');
    let point = |d: &str, at: usize| {
        let (a, b) = d.split_at(at.min(d.len()));
        let dot = if b.is_empty() { "" } else { "." };
        format!("{a:0<at$}{dot}{b}")
    };
    let sign = if x < 0.0 { "-" } else { "" };
    let body = match p {
        1..=15 => point(digits, p as usize),
        -3..=0 => format!("0.{}{digits}", "0".repeat(-p as usize)),
        _ => format!("{}E{}", point(digits, 1), p - 1),
    };
    format!("{sign}{body}")
}

/// Дробное → целое: младшие 32 бита после перевода в знаковое 64-битное число.
/// При переполнении и для NaN игра получает i64::MIN, у которого они нулевые.
pub(crate) fn float_int(x: f64) -> i32 {
    float_int64(x) as i32
}

pub(crate) fn float_int64(x: f64) -> i64 {
    if x.abs() < -(i64::MIN as f64) {
        x as i64
    } else {
        i64::MIN
    }
}

impl Value {
    /// Значение для ещё одного владельца: массив остаётся тем же самым, а обычный
    /// `clone` даёт отдельный глубокий.
    pub fn share(&self) -> Self {
        match self {
            Self::Array(a) => Self::Array(a.share()),
            v => v.clone(),
        }
    }

    pub fn array(vars: Vec<Var>) -> Self {
        Self::Array(vars.into())
    }

    /// Номер вида.
    pub fn kind(&self) -> u8 {
        match self {
            Value::Empty => 0,
            Value::Int(_) => 1,
            Value::Dword(_) => 2,
            Value::Float(_) => 3,
            Value::Str(_) => 4,
            Value::Kind(k) => *k,
            Value::Lib(_) => 6,
            Value::Array(_) => 9,
            Value::Instance(_) => 8,
        }
    }

    /// Логическое преобразование для действий: число и ссылка — не ноль, строка — непустая
    /// (`'0'` тоже истина), массив — непустой; пусто, вид, библиотека — ложь.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Empty | Value::Kind(_) | Value::Lib(_) => false,
            Value::Int(x) => *x != 0,
            Value::Dword(x) => *x != 0,
            Value::Float(x) => *x != 0.0,
            Value::Str(s) => !s.is_empty(),
            Value::Array(a) => !a.is_empty(),
            Value::Instance(i) => i.alive(),
        }
    }

    /// Целое значение: dword и float — приведением, строка — её цифры ([`text_int`]: моды SRU передают числа строками из
    /// `CT`), пусто — 0.
    pub fn as_i64(&self) -> i64 {
        match self {
            Value::Int(x) => i64::from(*x),
            Value::Dword(x) => i64::from(*x),
            Value::Float(x) => i64::from(float_int(*x)),
            Value::Str(s) => i64::from(text_int(s)),
            _ => 0,
        }
    }

    /// Дробное значение: число — как есть, строка — с точностью 24 бита.
    pub fn as_f64(&self) -> f64 {
        match self {
            Value::Float(x) => *x,
            Value::Str(s) => text_float(s),
            v => v.as_i64() as f64,
        }
    }
}
