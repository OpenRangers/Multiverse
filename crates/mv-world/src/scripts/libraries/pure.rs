use mv_script::Value;
pub(super) fn pure(name: &str, a: &[Value]) -> Result<Value, String> {
    let i = |k: usize| a[k].as_i64() as i32;
    let f = |k: usize| f64::from(a[k].as_f64() as f32);
    let s = |k: usize| match &a[k] {
        Value::Str(s) => s.as_str(),
        _ => "",
    };
    let float = |x: f64| Value::Float(f64::from(x as f32));
    let bad = || format!("Error.Script {name}: пустая строка");
    Ok(match name {
        "RoundTo" => {
            let step = f(1);
            let q = f(0) / step;
            let y = match i(2) {
                ..=-1 => q.floor(),
                0 => (q + 0.5).floor(),
                1 => q.ceil(),
                2 => q.round_ties_even(),
                _ if q.fract().abs() == 0.5 => 2.0 * (q / 2.).floor() + 1.,
                _ => q.round(),
            };
            float(step * y)
        }
        "PortionInDiapason" => {
            let (v, l, r, lo, hi) = (f(0), f(1), f(2), f(3), f(4));
            let t = if l == r {
                if v >= l { 0.0 } else { 1.0 }
            } else {
                ((v - l) / (r - l)).clamp(0., 1.)
            };
            float(lo + (hi - lo) * t)
        }
        "Power" => float(f(0).powf(f(1))),
        "DistCoords" => {
            let x = i(0).wrapping_sub(i(2));
            let y = i(1).wrapping_sub(i(3));
            Value::Int(
                f64::from(x.wrapping_mul(x).wrapping_add(y.wrapping_mul(y)))
                    .sqrt()
                    .round_ties_even() as i32,
            )
        }
        "FloatToString" => {
            let n = i(1).max(1) as usize;
            if n > 65536 {
                return Err("FloatToString: слишком много знаков".into());
            }
            Value::Str(format!("{:.n$}", f(0)))
        }
        "TrimNumbers" => {
            if s(0).is_empty() {
                return Err(bad());
            }
            Value::Str(s(0).chars().filter(|c| !c.is_ascii_digit()).collect())
        }
        "ParsCountFromString" => {
            if s(1).is_empty() {
                return Err(bad());
            }
            Value::Int(if s(0).is_empty() {
                0
            } else {
                s(0).split(s(1)).count() as i32
            })
        }
        "GetParFromString" => {
            let k = i(2).unsigned_abs() as usize;
            let value = if s(0).is_empty() {
                String::new()
            } else if s(1).is_empty() {
                let mut units = s(0).encode_utf16();
                match units.nth(k) {
                    None if k > s(0).encode_utf16().count() => {
                        return Err("GetParFromString: индекс вне строки".into());
                    }
                    None => String::new(),
                    Some(c) => String::from_utf16_lossy(&[c]),
                }
            } else {
                s(0).split(s(1)).nth(k).unwrap_or("").to_string()
            };
            Value::Str(match i(3) {
                1 => value.trim_matches([' ', '\t']).into(),
                2 => value.replace([' ', '\t'], ""),
                _ => value,
            })
        }
        "SetParFromString" => {
            let (input, sep, k, new) = (s(0), s(1), i(2), s(3));
            let units: Vec<u16> = input.encode_utf16().collect();
            let place = usize::try_from(k).ok().filter(|k| *k < units.len());
            let Some(k) = place.filter(|_| !input.is_empty()) else {
                return Ok(Value::Str(format!("{input}{new}")));
            };
            if sep.is_empty() {
                let (a, b) = (&units[..k], &units[k + 1..]);
                let text = String::from_utf16_lossy;
                return Ok(Value::Str(format!("{}{new}{}", text(a), text(b))));
            }
            let mut parts: Vec<_> = input.split(sep).collect();
            match parts.len() {
                1 if k == 0 => parts.insert(0, new),
                1 => parts.push(new),
                n => parts[k.min(n - 1)] = new,
            }
            Value::Str(parts.join(sep))
        }
        _ => return Err(format!("нет чистой функции {name}")),
    })
}
