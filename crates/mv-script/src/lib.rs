//! Скрипты `.scr`.
//!
//! Крейт чист, как мир: без файлов, сети и часов. Байты файла даёт `mv-data` (`scripts.pkg`), игровой API — хост через
//! трейт [`host::ScriptHost`]. Первая волна: разбор файла [`mod@file`], ядро языка — разбор [`lang`] и
//! исполнение [`run`], значения [`value`].

pub mod file;
pub mod host;
pub mod lang;
pub mod run;
pub mod state;
pub mod value;

pub use file::{ScrFile, parse_scr};
pub use host::{ScriptHost, StubHost};
pub use value::{Value, Var};

/// Ошибка разбора файла, компиляции или исполнения кода.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ScriptError {
    #[error(".scr: {0}")]
    File(String),
    #[error("компиляция: {0}")]
    Compile(String),
    #[error("исполнение: {0}")]
    Run(String),
    #[error("{1}")]
    Thrown(Value, String),
    /// Хост молча прервал код: остаток кода и функций, которые его вызвали, не
    /// исполняется; наверху — обычный выход, без ошибки.
    #[error("{STOP}")]
    Stop,
}

/// Ошибка вызова хоста, которая значит «прервать код молча» ([`ScriptError::Stop`]).
pub const STOP: &str = "\u{2}";

/// Ошибка вызова хоста — ошибкой исполнения.
pub(crate) fn host_error(e: String) -> ScriptError {
    if e == STOP {
        ScriptError::Stop
    } else {
        ScriptError::Run(e)
    }
}

pub type Result<T> = std::result::Result<T, ScriptError>;
