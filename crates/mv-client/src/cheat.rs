//! Чит-коды у клиента — то, чему не нужны ни партия, ни меню: клавиши набора, экран
//! кода, текст окна, карты `HOLE`, файл `PlayerFit.txt`, зерно `SEED`. Условия и действия кодов — у мира, «только
//! хозяин партии» проверяет сервер. Партия — `game/cheats.rs`, главное меню — `screens/main_menu.rs`.

use crate::forms::build;
use mv_core::cheat::{CODES, Place};
use mv_data::cfg::Cfg;
use std::path::{Path, PathBuf};

/// Цвет подстановок окна.
const VALUE: &str = "255,240,100";
/// Файл снаряжения `FITNESS` в папке клиента: имя постоянное, из сети не берётся.
const FIT_FILE: &str = "PlayerFit.txt";
/// Строк кода в журнал клиента — не больше.
pub const LOG_MAX: usize = 20_000;
/// Последняя строка окна `HOLE`: в блоке `Data.ABMap` этой карты нет.
const BOSS_MAP: &str = "ABMap.map_boss";
/// Окно `SUDO`: заголовок — в коде, без перевода; предел строки, знаков.
pub const SUDO_TITLE: &str = "Enter script command";
pub const SUDO_LEN: i32 = 255;
/// Окно `SEED`: заголовок и предел, знаков.
pub const SEED_TITLE: &str = "SEED";
pub const SEED_LEN: i32 = 30;

/// `BV.CheatsDisabled` в `Main.dat` с модами: в партии коды не набираются.
pub fn disabled(cfg: &Cfg) -> bool {
    switched_off(cfg.main.get("BV.CheatsDisabled"))
}

/// «Да» — ровно эти слова, пробелы по краям отбрасываются.
fn switched_off(v: Option<&str>) -> bool {
    matches!(
        v.map(str::trim),
        Some("Yes" | "yes" | "True" | "true" | "TRUE" | "1")
    )
}

/// Набирают ли код с этими зажатыми клавишами: `Ctrl` и `Shift` без `Alt`.
pub fn armed(ctrl: bool, shift: bool, alt: bool) -> bool {
    ctrl && shift && !alt
}

/// Виртуальный код клавиши по физической (`KeyA` — `A`): раскладка и регистр не важны; у не-букв — 0, не буква.
pub fn vk(code: &str) -> u8 {
    match code.as_bytes() {
        [b'K', b'e', b'y', c @ b'A'..=b'Z'] => *c,
        _ => 0,
    }
}

/// Физические клавиши слова — для шага без рук `cheat:<слово>`.
pub fn keys(word: &str) -> impl Iterator<Item = (String, String)> {
    word.chars().map(|c| {
        let c = c.to_ascii_uppercase();
        (format!("Key{c}"), c.to_string())
    })
}

/// Слово шага без рук: `cheat:GOD` или `cheat GOD`.
pub fn step_word(step: &str) -> Option<&str> {
    let word = step.strip_prefix("cheat")?;
    word.strip_prefix([':', ' ']).map(str::trim)
}

/// Экран кода по имени верхнего экрана планеты, станции или корабля. Экрана системы здесь нет: формы у него нет.
pub fn place(screen: &str) -> Place {
    match screen {
        "Planet" => Place::Planet,
        "PlanetNO" => Place::DeadPlanet,
        "EquipmentShop" => Place::Shop,
        "GoodsShop" => Place::Market,
        "Hangar" => Place::Hangar,
        "Ship" => Place::Ship,
        "Scaner" => Place::Scan,
        _ => Place::Other,
    }
}

/// Текст окна: `Cheat.Info` и с новой строки `Cheat.Ok`; `total` — всего очков партии.
pub fn window_text(info: &str, ok: &str, code: u8, total: i32) -> Option<String> {
    let c = CODES.get(usize::from(code))?;
    let blue = |v: &str| format!("<color={VALUE}>{v}</color>");
    Some(
        format!("{info}\n{ok}")
            .replace("<br>", "\n")
            .replace("<Name>", &blue(c.word))
            .replace("<CheatPoints>", &blue(&c.price.to_string()))
            .replace("<AllPoints>", &blue(&total.to_string())),
    )
}

/// Строки окна `HOLE`: `Path` блоков `Data.ABMap` по порядку, последней — карта босса. Подписи — эти же ключи.
pub fn maps(cfg: &Cfg) -> Vec<String> {
    let mut keys: Vec<String> = (cfg.main.block("Data.ABMap").into_iter())
        .flat_map(|b| b.blocks().map(|(_, m)| m).collect::<Vec<_>>())
        .filter_map(|m| m.get("Path"))
        .map(|p| p.trim().to_string())
        .collect();
    keys.push(BOSS_MAP.into());
    keys
}

/// Заголовок выбора карты.
pub fn maps_title(cfg: &Cfg) -> String {
    build::lang(cfg, "Cheat.SelectABMap").unwrap_or_default()
}

/// `FITNESS`: снаряжение — в `PlayerFit.txt` папки `dir`, прежний файл заменяется; концы строк CRLF.
pub fn write_fitness(dir: &Path, lines: &[String]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(FIT_FILE);
    let mut text = lines.join("\r\n");
    text.push_str("\r\n");
    std::fs::write(&path, ansi(&text, ansi_page()))?;
    Ok(path)
}

fn ansi(text: &str, page: u32) -> Vec<u8> {
    encoding_rs::Encoding::for_label(format!("windows-{page}").as_bytes())
        .map(|e| e.encode(text))
        .filter(|(_, _, lost)| !lost)
        .map_or_else(|| text.as_bytes().to_vec(), |(b, _, _)| b.into_owned())
}

/// Кодовая страница ANSI машины; 65001 — UTF-8.
#[cfg(windows)]
fn ansi_page() -> u32 {
    unsafe extern "system" {
        fn GetACP() -> u32;
    }
    // SAFETY: без аргументов и состояния.
    unsafe { GetACP() }
}

#[cfg(not(windows))]
fn ansi_page() -> u32 {
    65_001
}

/// Зерно из текста окна `SEED`: все цифры подряд, минус не учитывается; цифр нет — 0, больше 2³² — по модулю.
pub fn seed(text: &str) -> u32 {
    (text.chars().filter_map(|c| c.to_digit(10)))
        .fold(0u32, |n, d| n.wrapping_mul(10).wrapping_add(d))
}

/// Случайное зерно, которое окно `SEED` показывает, пока своего нет: 100 000…2 147 483 647; тяга — от часов.
pub fn random_seed(clock: u32) -> u32 {
    mv_core::Rng::new(clock).range(100_000, i32::MAX) as u32
}
