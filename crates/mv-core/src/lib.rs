//! Общие типы Multiverse: генератор случайных чисел и типизированные ID.
//!
//! Крейт без ввода-вывода: его используют и мир, и клиент.

pub mod achievements;
pub mod background;
pub mod cheat;
pub mod dialog;
pub mod id;
pub mod ml;
pub mod rng;

pub use id::Id;
pub use rng::Rng;
