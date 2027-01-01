use super::*;

pub(super) fn known(name: &str) -> bool {
    matches!(
        name,
        "GetVariableName"
            | "min"
            | "max"
            | "newarray"
            | "arraychange"
            | "free"
            | "count"
            | "copy"
            | "abs"
            | "sqr"
            | "arctan"
            | "exp"
            | "ln"
            | "sin"
            | "cos"
            | "sqrt"
            | "frac"
            | "round"
            | "int"
            | "ord"
            | "rnd"
            | "randomize"
            | "randseed"
            | "substr"
            | "findsubstr"
            | "trim"
            | "toansi"
            | "tounicode"
            | "lowercase"
            | "uppercase"
            | "loadlibrary"
            | "freelibrary"
            | "libraryfunction"
            | "new"
            | "delete"
    )
}

// Ограничиваем также промежуточные массивы, чтобы ряд больших размерностей
// не переполнил произведение и не привёл к неограниченному выделению памяти.
const LIMIT: usize = 100_000;

fn new_array(dims: &[Value]) -> Value {
    let empty = || Value::array(Vec::new());
    if dims.is_empty() || dims.len() > DEPTH_LIMIT as usize {
        return empty();
    }
    let mut nodes = 0usize;
    let mut product = 1usize;
    for d in dims {
        if !matches!(d, Value::Int(1..) | Value::Dword(1..)) {
            return empty();
        }
        product = product.saturating_mul(d.as_i64() as usize);
        nodes = nodes.saturating_add(product);
        if nodes > LIMIT {
            return empty();
        }
    }
    dims.iter().rev().fold(Value::Empty, |value, n| {
        Value::array(vec![
            Var {
                name: String::new(),
                value
            };
            n.as_i64() as usize
        ])
    })
}

/// Пустая ячейка той же формы, что `v`: у массива — массив того же размера по первым элементам, и число ячеек в ней.
fn blank_like(v: &Value) -> (Value, usize) {
    let Value::Array(a) = v else {
        return (Value::Empty, 1);
    };
    let items = a.items();
    let (cell, inner) = items
        .first()
        .map_or((Value::Empty, 1), |x| blank_like(&x.value));
    let new = Array::default();
    let total = items.len().saturating_mul(inner);
    if total <= LIMIT {
        new.resize(items.len(), &cell);
    }
    (Value::Array(new), total.saturating_add(1))
}

pub fn array_change(slot: &mut Value, n: i32, dim: i32) -> Result<()> {
    let Value::Array(a) = slot else {
        return Ok(());
    };
    if n <= 0 {
        *slot = Value::array(Vec::new());
    } else if dim <= 0 {
        let n = n as usize;
        let items = a.items();
        let (blank, cells) = items
            .first()
            .map_or((Value::Empty, 1), |x| blank_like(&x.value));
        if n > items.len() && n.saturating_mul(cells) > LIMIT {
            return Err(ScriptError::Run(
                "arraychange: слишком большой массив".into(),
            ));
        }
        drop(items);
        a.resize(n, &blank);
    }
    Ok(())
}

/// `round(x[, шаг])`: шаг и всякое не дробное `x` — целые; умножение на шаг — целое, в 32 битах.
fn round(x: &Value, step: Option<&Value>) -> i32 {
    let step = step.map_or(1, to_int);
    if step == 0 {
        return 0;
    }
    let x = match x {
        Value::Float(x) => *x,
        v => f64::from(to_int(v)),
    };
    crate::value::float_int(r24(x / f64::from(step)).round_ties_even()).wrapping_mul(step)
}

/// `exp(x)` в игре — с округлением до 24 бит.
fn exp(x: f64) -> f64 {
    let t = r24(x * std::f64::consts::LOG2_E);
    let n = t.round_ties_even();
    if !n.is_finite() || n.abs() > 1000.0 {
        return x.exp();
    }
    r24(1.0 + ((t - n) * std::f64::consts::LN_2).exp_m1()) * 2f64.powi(n as i32)
}

/// `min` / `max`: вид по ходу; пустое первым — больше любого непустого, на другом месте — 0 или пустая
/// строка.
fn extreme(first: &Value, rest: &[Value], min: bool) -> Result<Value> {
    let mut result = first.share();
    for v in rest {
        if matches!(result, Value::Empty) {
            if min {
                result = v.share();
            }
            continue;
        }
        if matches!(
            (&result, v),
            (
                Value::Str(_),
                Value::Int(_) | Value::Dword(_) | Value::Float(_)
            ) | (Value::Int(_) | Value::Dword(_), Value::Float(_))
        ) {
            result = cast(v, result);
        }
        let more = binary(if min { ">" } else { "<" }, &result, v).map_err(|e| match e {
            ScriptError::Run(t) => {
                ScriptError::Run(format!("{t} в {}", ["max", "min"][usize::from(min)]))
            }
            e => e,
        })?;
        if more.truthy() {
            result = cast(&result, v.share());
        }
    }
    Ok(result)
}

fn string_part(name: &str, a: &[Value]) -> Value {
    let s = text(&a[0]);
    let units: Vec<u16> = ansi::words(&s).collect();
    if name == "findsubstr" {
        let needle: Vec<u16> = ansi::words(&text(&a[1])).collect();
        let from = a.get(2).map_or(0, to_int) as usize;
        if !units.is_empty()
            && let Some(rest) = units.get(from..)
        {
            if needle.is_empty() {
                return Value::Int(from as i32);
            }
            if let Some(i) = rest.windows(needle.len()).position(|w| w == needle) {
                return Value::Int((i + from) as i32);
            }
        }
        return Value::Int(-1);
    }
    let from = a.get(1).map_or(0, to_int) as usize;
    let count = a.get(2).map_or(units.len(), |v| to_int(v).max(0) as usize);
    let end = from.saturating_add(count).min(units.len());
    if from >= end {
        return Value::Str(if name == "substr" { String::new() } else { s });
    }
    if name == "substr" {
        return Value::Str(ansi::from_words(&units[from..end]));
    }
    // Не разрывать суррогатную пару на границе смены регистра.
    let mut i = 0;
    let mut out = String::new();
    for c in s.chars() {
        if i < from || i + c.len_utf16() > end {
            out.push(c);
        } else if name == "lowercase" {
            out.extend(c.to_lowercase());
        } else {
            out.extend(c.to_uppercase());
        }
        i += c.len_utf16();
    }
    Value::Str(out)
}

impl Ctx<'_> {
    pub(super) fn builtin(&mut self, name: &str, args: &[Expr]) -> Result<Value> {
        use Value::{Empty, Float, Int};
        // Имя хранится в Var, после вычисления аргумента остался бы только Value.
        if name == "GetVariableName" {
            let [arg] = args else {
                return Err(ScriptError::Run("Error.Script GetVariableName".into()));
            };
            let key = match arg {
                Expr::Name(n) if self.var_mut(n).is_some() => n.clone(),
                Expr::Index(parent, i) => {
                    let i = to_int(&self.eval(i)?);
                    let Value::Array(arr) = self.eval(parent)? else {
                        let name = match parent.as_ref() {
                            Expr::Name(n) => n.as_str(),
                            _ => "<выражение>",
                        };
                        return Err(ScriptError::Run(format!("индекс не у массива {name}")));
                    };
                    arr.items()
                        .get(i as usize)
                        .ok_or_else(|| ScriptError::Run(format!("индекс {i} вне массива")))?
                        .name
                        .clone()
                }
                _ => {
                    self.eval(arg)?;
                    String::new()
                }
            };
            return Ok(Value::Str(key));
        }
        // Адресат вычисляем ровно один раз, включая вызовы в индексах.
        if matches!(name, "copy" | "arraychange" | "delete") {
            let Some((dst, rest)) = args.split_first() else {
                return Ok(Empty);
            };
            let values = rest
                .iter()
                .map(|a| self.eval(a))
                .collect::<Result<Vec<_>>>()?;
            if name != "delete" && values.is_empty() {
                return Ok(Empty);
            }
            if name == "delete" {
                if rest.is_empty() {
                    let old = if matches!(dst, Expr::Name(_) | Expr::Member(..) | Expr::Index(..)) {
                        self.edit_place(dst, |slot| {
                            Ok(if matches!(slot, Value::Instance(_)) {
                                std::mem::take(slot)
                            } else {
                                Empty
                            })
                        })?
                    } else {
                        self.eval(dst)?
                    };
                    if let Value::Instance(obj) = old {
                        obj.delete();
                    }
                }
                return Ok(Empty);
            }
            self.edit_place(dst, |slot| {
                if name == "copy" && no_target(slot) {
                    return Err(ScriptError::Run("Type error: copy, ссылка без цели".into()));
                }
                match (name, values.as_slice()) {
                    // Единственная отдельная копия массива: обычный `clone`, а не `share`.
                    ("copy", [v, ..]) => *slot = super::deep_copy(v)?,
                    ("arraychange", [n, tail @ ..]) => {
                        array_change(slot, to_int(n), tail.first().map_or(0, to_int))?;
                    }
                    _ => {}
                }
                Ok(())
            })?;
            return Ok(Empty);
        }
        if name == "free" {
            let mut first = Empty;
            for (i, a) in args.iter().enumerate() {
                // Переменная остаётся массивом без хранилища; прочим владельцам прежний массив не портим — в игре
                // у них висячая ссылка.
                let old = if matches!(a, Expr::Name(_) | Expr::Index(..)) {
                    self.edit_place(a, |slot| {
                        Ok(if matches!(slot, Value::Array(_)) {
                            std::mem::replace(slot, Value::array(Vec::new()))
                        } else {
                            slot.clone()
                        })
                    })?
                } else {
                    self.eval(a)?
                };
                if i == 0 {
                    first = old;
                }
            }
            return Ok(first);
        }
        let values = args
            .iter()
            .map(|a| self.eval(a))
            .collect::<Result<Vec<_>>>()?;
        let a = values.as_slice();
        Ok(match (name, a) {
            ("min" | "max", [first, rest @ ..]) => extreme(first, rest, name == "min")?,
            ("newarray", _) => new_array(a),
            ("count", [Value::Array(v), ..]) => Int(v.len() as i32),
            ("count", [Value::Str(s), ..]) => Int(ansi::words(s).count() as i32),
            ("abs", [Int(n), ..]) => Int(n.wrapping_abs()),
            ("sqr", [Int(n), ..]) => Int(n.wrapping_mul(*n)),
            ("abs", [v, ..]) => Float(number(v).abs()),
            ("sqr", [v, ..]) => Float(r24(number(v).powi(2))),
            ("arctan", [v, ..]) => Float(number(v).atan()),
            ("exp", [v, ..]) => Float(exp(number(v))),
            ("ln", [v, ..]) => Float(number(v).ln()),
            ("sin", [v, ..]) => Float(number(v).sin()),
            ("cos", [v, ..]) => Float(number(v).cos()),
            ("sqrt", [v, ..]) => Float(r24(number(v).sqrt())),
            ("frac", [v, ..]) => Float(number(v).fract()),
            ("int", [v, ..]) => Int(to_int(v)),
            ("round", [v, rest @ ..]) => Int(round(v, rest.first())),
            ("ord", [v, ..]) => ansi::words(&text(v))
                .next()
                .map_or(Empty, |c| Int(i32::from(c))),
            ("randseed", _) => {
                let seed = self.host.system_seed();
                let old = *seed;
                if let Some(v) = a.first() {
                    *seed = to_int(v) as u32;
                }
                Int(old as i32)
            }
            // Вместо часов randomize сдвигает системный поток мира. У сервера и зеркала
            // он одинаковый. Галактический Rnd на эти вызовы не расходуется.
            ("randomize", _) | ("rnd", [_, ..]) => {
                let seed = self.host.system_seed();
                *seed = seed.wrapping_mul(0x0808_8405).wrapping_add(1);
                if name == "randomize" {
                    Empty
                } else {
                    Int(((u64::from(*seed) * u64::from(to_int(&a[0]) as u32)) >> 32) as i32)
                }
            }
            ("substr" | "findsubstr", [_, _, ..]) | ("lowercase" | "uppercase", [_, ..]) => {
                string_part(name, a)
            }
            ("loadlibrary" | "freelibrary" | "libraryfunction", [_, ..]) => {
                return Err(ScriptError::Run(format!(
                    "{name}: внешние DLL не поддерживаются"
                )));
            }
            ("trim", [v, ..]) => Value::Str(
                text(v)
                    .trim_matches([' ', '\t', '\r', '\n', '\0'])
                    .to_owned(),
            ),
            ("toansi", [v, ..]) => Value::Str(ansi::pack(&text(v))),
            ("tounicode", [v, ..]) => Value::Str(ansi::unpack(&text(v))),
            ("new", [v]) => self.instantiate(&text(v))?,
            _ => Empty,
        })
    }
}
