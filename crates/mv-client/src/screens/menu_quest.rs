//! Квест из главного меню: клиент сам ведёт квест движком `mv-tq` — партии и сервера
//! нет — и показывает его экраном `ML.PlanetQuest` (`pquest`). Отличия от квеста в партии: подстановки — строки
//! `FormLoadQuest.P*`, даты ходов 1500 и 300, награда 10000; деньги не задаются; дней мира нет; победа — только отметка
//! «пройден» в `QuestComplate.dat`; поражение и гибель — назад в список.

use crate::forms::{build, res::Res};
pub use mv_server::menu_tq::End;
use mv_server::menu_tq::{MenuTexts, MenuTq};
use std::sync::Arc;

/// Идущий квест из меню — исполнитель режима «из меню» сервера.
pub type MenuQuest = MenuTq;

/// Старт квеста `id`: файл — по ключу `PlanetQuest.PlanetQuest.<id>`; `seed` — генератор квеста.
pub fn start(res: &Res, id: &str, seed: u32) -> Option<MenuQuest> {
    let path = build::lang(&res.cfg, &format!("PlanetQuest.PlanetQuest.{id}"))?;
    let bytes = res.read_path(path.trim())?;
    let q = Arc::new(mv_tq::Quest::parse(&bytes).ok()?);
    MenuTq::start(q, id, seed, &MenuTexts::from_lang(&res.cfg.lang))
}

/// Отметка «пройден»: номер `i` (`0 ≤ i < 10000`), значение `v`, признак `s` — новые байты файла
/// `QuestComplate.dat` (CRC-32 остатка, `n`, `n` целых; пара `(2i, 2i+1)`).
pub fn mark(old: &[u8], i: usize, v: i32, s: i32) -> Option<Vec<u8>> {
    if i >= 10_000 {
        return None;
    }
    let mut ints = read_ints(old);
    if ints.len() < 2 * (i + 1) {
        ints.resize(2 * (i + 1), 0);
    }
    let (val, flag) = (ints[2 * i], ints[2 * i + 1]);
    if flag > s {
        return Some(write_ints(&ints));
    }
    ints[2 * i] = if val == 0 || flag < s { v } else { val.min(v) };
    ints[2 * i + 1] = s;
    Some(write_ints(&ints))
}

/// Файл прохождений цел: CRC-32 остатка сошлась.
fn ints_ok(d: &[u8]) -> bool {
    d.len() >= 8 && u32::from_le_bytes([d[0], d[1], d[2], d[3]]) == mv_data::cfg::crc32(&d[4..])
}

/// Целые файла прохождений: CRC-32 остатка, `n`, `n` целых; не сошлось — пусто.
pub(crate) fn read_ints(d: &[u8]) -> Vec<i32> {
    let word = |o: usize| {
        d.get(o..o + 4)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let Some(n) = word(4).filter(|_| ints_ok(d)) else {
        return vec![];
    };
    (0..n.max(0) as usize)
        .map_while(|k| word(8 + 4 * k))
        .collect()
}

pub(crate) fn write_ints(ints: &[i32]) -> Vec<u8> {
    let mut rest = (ints.len() as u32).to_le_bytes().to_vec();
    for v in ints {
        rest.extend(v.to_le_bytes());
    }
    let mut d = mv_data::cfg::crc32(&rest).to_le_bytes().to_vec();
    d.extend(rest);
    d
}

/// Победа в квесте с номером: `v = 0`, `s = 1` — в файл папки пользователя игры.
pub fn save_win(number: usize) -> std::io::Result<()> {
    let Some(dir) = super::main_menu::profile_dir() else {
        return Ok(());
    };
    let path = dir.join("QuestComplate.dat");
    update_wins(&path, |old| mark(old, number, 0, 1))
}

/// Файл заменяется целиком. Блокируем постоянный соседний файл от чтения до замены,
/// иначе два окна с одним профилем будут затирать победы друг друга.
pub(super) fn update_wins(
    path: &std::path::Path,
    change: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_added_extension("lock"))?;
    lock.lock()?;
    if let Some(d) = change(&read_file(path)?) {
        crate::safe_file::write(path, &d)?;
    }
    Ok(())
}

/// Файл прохождений `path` для дозаписи: нет — пусто; не читается — ошибка; испорчен (сумма не сошлась) — отложен, иначе
/// новая запись стёрла бы его.
pub(crate) fn read_file(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    let Some(d) = crate::safe_file::read(path)? else {
        return Ok(vec![]);
    };
    if ints_ok(&d) {
        return Ok(d);
    }
    crate::safe_file::keep_bad(path)?;
    Ok(vec![])
}
