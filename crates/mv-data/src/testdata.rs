use std::env::VarError;
use std::ffi::OsString;
use std::io::Write;
use std::path::Path;

/// Переменная `name` с данными проверки; нет или пуста — пропуск записан.
pub fn var_os(name: &str) -> Option<OsString> {
    let v = std::env::var_os(name).filter(|v| !v.is_empty());
    if v.is_none() {
        missing(name);
    }
    v
}

/// То же строкой, как `std::env::var`.
pub fn var(name: &str) -> Result<String, VarError> {
    match var_os(name) {
        Some(v) => v.into_string().map_err(VarError::NotUnicode),
        None => Err(VarError::NotPresent),
    }
}

/// Проверка этого потока осталась без данных `name`.
pub(crate) fn missing(name: &str) {
    let log = std::env::var_os("MV_SKIP_LOG").filter(|v| !v.is_empty());
    let strict = std::env::var("MV_TEST_STRICT").as_deref() == Ok("1");
    note(name, log.as_deref().map(Path::new), strict);
}

fn note(name: &str, log: Option<&Path>, strict: bool) {
    let thread = std::thread::current();
    let test = thread.name().unwrap_or("?");
    if let Some(log) = log {
        let file = std::fs::File::options().create(true).append(true).open(log);
        // Одной записью: проверки идут разом.
        let done = file.and_then(|mut f| f.write_all(format!("{test}\t{name}\n").as_bytes()));
        if let Err(e) = done {
            eprintln!("{}: {e}", log.display());
        }
    }
    assert!(!strict, "{test}: нет данных {name} (MV_TEST_STRICT=1)");
}
