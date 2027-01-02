use super::{Host, REF_MASK, REF_PLANET, REF_SHIP, REF_STAR, ScriptHost, Value, Var, World};
use crate::ai::rng::ShipRng;
use crate::cfgtree::{CfgNode, CfgTree};

mod pure;
mod search;
pub(crate) use search::Search;

mod world;

pub(super) const CLIENT: &[&str] = &[
    "GetParFromTxt",
    "SetParFromTxt",
    "IsShiftCtrlPressed",
    "OpenExternalLink",
    "GetStringFromClipboard",
    "SendStringToClipboard",
];

/// Число аргументов проверяется и относительно манифеста, и относительно
/// встроенного обработчика. Ошибочная подпись не должна ронять сервер.
fn arity(name: &str) -> Option<usize> {
    Some(match name {
        "IsShiftCtrlPressed" | "GetStringFromClipboard" => 0,
        "UtilityFunctionsLibInit"
        | "TrimNumbers"
        | "CustomArtCostCalc"
        | "CustomArtSizeCalc"
        | "OpenExternalLink"
        | "SendStringToClipboard" => 1,
        "Power" | "FloatToString" | "ParsCountFromString" | "GetParFromTxt" => 2,
        "RoundTo" | "RndFloat" | "RndObject" | "SetParFromTxt" => 3,
        "GetParFromString" | "SetParFromString" | "DistCoords" => 4,
        "PortionInDiapason" => 5,
        "GetSectorAdjacentToDicea" => 0,
        "GetObjectGenerationSeed"
        | "IdToHole"
        | "ShipPrevStar"
        | "GetScriptNoKlingMarksFromStar" => 1,
        "AdvancedAdjustmentSet"
        | "SetRangersCapital"
        | "HoleStatus"
        | "ShipSubrace"
        | "GetShipScriptName"
        | "ShipJoinToScript"
        | "GetShipPath" => 2,
        "SetShipExpByType"
        | "GetPlanetOrbitProbe"
        | "SetPlanetOrbitProbe"
        | "HullExtraSettings"
        | "SetShipPath"
        | "ShipExchangeToShip"
        | "ShipVisibility" => 3,
        "PlanetItemsHiddency" | "AdjustRuinsGoodsPricesToStorage" => 4,
        "ShipNearbyShips" => 6,
        _ => return search::arity(name),
    })
}

pub fn supported(name: &str) -> bool {
    arity(name).is_some()
}

fn library<'a>(tree: &'a CfgTree, lib: &str) -> Result<&'a CfgTree, String> {
    let entry = tree
        .block("Data.ScriptLibs")
        .and_then(|b| {
            b.items.iter().find_map(|(n, v)| match v {
                CfgNode::Block(t) if n == lib => Some(t),
                _ => None,
            })
        })
        .ok_or_else(|| {
            format!("Error.Script ImportedFunction - нет библиотеки {lib} (Data.ScriptLibs)")
        })?;
    let file = entry
        .get("Path")
        .unwrap_or_default()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default();
    if !matches!(lib, "UtilityFunctions" | "AutoSearch")
        && !["UtilityFunctions.dll", "AutoSearch.dll"]
            .iter()
            .any(|n| file.eq_ignore_ascii_case(n))
    {
        return Err(format!("Failed to load library {lib}"));
    }
    Ok(entry)
}

struct Signature<'a> {
    result: &'a str,
    export: &'a str,
    args: Vec<&'a str>,
}
fn signature<'a>(tree: &'a CfgTree, lib: &str, name: &str) -> Result<Signature<'a>, String> {
    let b = library(tree, lib)?;
    let bad = || format!("Failed to init library function {name} from {lib}");
    let mut parts = b.get(name).ok_or_else(bad)?.split(',').map(str::trim);
    let result = parts.next().ok_or_else(bad)?;
    let export = parts.next().ok_or_else(bad)?;
    let mut args = vec![];
    for ty in parts {
        if !matches!(ty, "int" | "dword" | "float" | "str" | "ref" | "code") {
            return Err(format!("{} - unknown type {ty}", bad()));
        }
        args.push(ty);
    }
    let search_lib = b
        .get("Path")
        .and_then(|p| p.rsplit(['\\', '/']).next())
        .is_some_and(|name| name.eq_ignore_ascii_case("AutoSearch.dll"))
        || lib == "AutoSearch";
    if !supported(export) || search_lib != search::arity(export).is_some() {
        return Err(format!("Failed to find library function {name} in {lib}"));
    }
    Ok(Signature {
        result,
        export,
        args,
    })
}

pub(super) fn import(tree: &CfgTree, lib: &str, name: &str) -> Result<Value, String> {
    signature(tree, lib, name)?;
    Ok(Value::Lib(format!("{lib},{name}")))
}
pub(super) fn all(tree: &CfgTree, lib: &str) -> Result<Vec<Var>, String> {
    let b = library(tree, lib)?;
    b.params()
        .filter(|(n, _)| *n != "Path")
        .map(|(name, _)| {
            Ok(Var {
                name: name.to_string(),
                value: import(tree, lib, name)?,
            })
        })
        .collect()
}

pub(super) fn auto(tree: &CfgTree, file: &str, vars: &mut Vec<Var>) -> Result<(), String> {
    let script = file
        .strip_prefix("Script.")
        .unwrap_or(file)
        .split('.')
        .next()
        .unwrap_or("");
    if let Some(libs) = tree.get(&format!("Data.ScriptLibs.{script}")) {
        for lib in libs.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            for v in all(tree, lib)? {
                if !vars.iter().any(|x| x.name == v.name) {
                    vars.push(v);
                }
            }
        }
    }
    Ok(())
}

impl World {
    /// Переменные импорта в .sav — вид 6 без подписи. В снимке или
    /// .mvsave у них уже есть подписи. Освободить только места под
    /// повторный импорт перед самим инициализатором, в порядке BV.
    pub(super) fn prepare_utility_import(&mut self) {
        if let Ok(lib) = library(&self.cfg_main, "UtilityFunctions") {
            for var in &mut self.ai.scripts.globals {
                if matches!(var.value, Value::Kind(6) | Value::Lib(_))
                    && lib.get(&var.name).is_some()
                {
                    var.value = Value::Empty;
                }
            }
        }
    }

    /// Переподключение из подписи сохранения. Повторный вызов идемпотентен.
    pub fn restore_libraries(&mut self) {
        let cfg = &self.cfg_main;
        let log = &mut self.script_log;
        let check = |vars: &mut [Var], log: &mut crate::script_log::ScriptLog| {
            for v in vars {
                if let Value::Lib(desc) = &v.value
                    && !desc
                        .split_once(',')
                        .is_some_and(|(l, n)| signature(cfg, l, n).is_ok())
                {
                    log.push(format!("Failed to load function {}", v.name));
                    v.value = Value::Empty;
                }
            }
        };
        check(&mut self.ai.scripts.globals, log);
        for rec in &mut self.ai.scripts.scripts {
            check(&mut rec.init_vars, log);
            check(&mut rec.turn_vars, log);
            if let Err(e) = auto(cfg, &rec.file, &mut rec.init_vars) {
                log.push(e);
            }
        }
    }
}

fn rnd_float(r: &mut ShipRng, lo: f64, hi: f64) -> f64 {
    let bound = |v: f64| {
        let n = (v * 1e7).trunc();
        if (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&n) {
            n as i32
        } else {
            i32::MIN
        }
    };
    f64::from(r.int(bound(lo), bound(hi)) as f32 * 1e-7_f32)
}

fn cast(ty: &str, v: Value) -> Result<Value, String> {
    Ok(match ty {
        "int" => Value::Int(mv_script::run::to_int(&v)),
        "dword" => Value::Dword(mv_script::run::to_int(&v) as u32),
        "float" => Value::Float(f64::from(v.as_f64() as f32)),
        "str" if !matches!(v, Value::Str(_)) => return Err("Variable not string".into()),
        "str" | "ref" | "code" => v,
        _ => Value::Empty,
    })
}

impl Host<'_> {
    pub(super) fn invoke_library(&mut self, desc: &str, args: &[Value]) -> Result<Value, String> {
        let (lib, name) = desc
            .split_once(',')
            .ok_or_else(|| format!("Failed to load function {desc}"))?;
        let tree = self.w.cfg_main.clone();
        let sig = signature(&tree, lib, name)?;
        if args.len() != sig.args.len() || arity(sig.export) != Some(args.len()) {
            return Err(format!("Count variable : {name}"));
        }
        let a = args
            .iter()
            .cloned()
            .zip(sig.args)
            .map(|(v, t)| cast(t, v))
            .collect::<Result<Vec<_>, _>>()?;
        let result = match sig.export {
            "UtilityFunctionsLibInit" => Value::Empty,
            "RndObject" | "RndFloat" => {
                let id = a[2].as_i64() as u32;
                let row = match id & REF_MASK {
                    REF_STAR => self.w.stars.get_mut(&(id & !REF_MASK)).map(|x| &mut x.rng),
                    REF_PLANET => self
                        .w
                        .planets
                        .get_mut(&(id & !REF_MASK))
                        .map(|x| &mut x.ai.rng),
                    REF_SHIP => self
                        .w
                        .ships
                        .get_mut(&(id & !REF_MASK))
                        .map(|x| &mut x.ai.rng),
                    _ if id == 0 => Some(&mut self.w.ai.rng),
                    _ => None,
                }
                .ok_or("RndObject Error! Wrong type of object was received!")?;
                let mut r = ShipRng(*row);
                let v = if sig.export == "RndObject" {
                    Value::Int(r.int(a[0].as_i64() as i32, a[1].as_i64() as i32))
                } else {
                    Value::Float(rnd_float(&mut r, a[0].as_f64(), a[1].as_f64()))
                };
                *row = r.0;
                v
            }
            "CustomArtCostCalc" => {
                let base = a[0].as_i64() as i32;
                let c = self.rnd(
                    base.saturating_sub(self.w.rules.balance.scenarios.random),
                    base.saturating_add(self.w.rules.balance.scenarios.random),
                );
                let k = 1.
                    + self.w.rules.balance.scenarios.slope
                        * (f64::from(crate::shopdata::tech_level(self.w))
                            - self.w.rules.balance.scenarios.threshold)
                            .max(0.);
                let m = self.w.rules.balance.scenarios.cost
                    + self.w.rules.balance.scenarios.difficulty
                        * f64::from(self.w.ai.difficulty[1]);
                let price = (m * k * f64::from(c)).round_ties_even() as i32;
                Value::Int(
                    price
                        .saturating_add(self.rnd(
                            -self.w.rules.balance.scenarios.down,
                            self.w.rules.balance.scenarios.up,
                        ))
                        .max(1),
                )
            }
            "CustomArtSizeCalc" => {
                let k =
                    (f64::from(self.w.ai.difficulty[4]) + 1.) * self.w.rules.balance.scenarios.mass;
                Value::Int(
                    ((k * a[0].as_f64()).round_ties_even() as i32)
                        .saturating_add(self.rnd(0, self.w.rules.balance.scenarios.added))
                        .max(1),
                )
            }
            "GetParFromTxt"
                if self.w.start_background.is_some()
                    && matches!(&a[0], Value::Str(v) if v.eq_ignore_ascii_case(r"SpaceRangersHD\ModsCFG.txt"))
                    && matches!(&a[1], Value::Str(v) if v == "CharacterBackground") =>
            {
                Value::Str(self.w.start_background.unwrap_or_default().into())
            }
            f if CLIENT.contains(&f) => {
                if !self.w.modal.can_wait() || super::script_player(self.w).is_none() {
                    self.log(format!("{f}: нет клиента для ответа"));
                    return Ok(Value::Empty);
                }
                let v = self.ui_ask(f, &a)?;
                if v == Value::Empty && f != "SendStringToClipboard" {
                    self.log(format!("{f}: клиент не ответил"));
                    return Ok(Value::Empty);
                }
                v
            }
            f if search::arity(f).is_some() => self.search_call(f, &a)?,
            f => self.world_function(f, &a)?,
        };
        cast(sig.result, result)
    }
}
