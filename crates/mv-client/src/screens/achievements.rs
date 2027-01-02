//! «Достижения» `ML.Achievements`: 82 достижения в порядке игры, состояние — из
//! `achievements.dat` папки пользователя, строка — фон, значок, название, описание, прогресс или
//! дата получения; прокрутка — колесо (строка), `PgUp` / `PgDn` (окно); `Esc` и крестик — назад.
//!
//! Дата получения — местное время Windows: так и лежит в файле, без поправки на пояс, и так же показывается.
//!
//! Передняя полоса — счётчик партии (`MeView::achievements`): из главного меню партии нет, полоса в нуле.
//!
//! Профиль пишет партия: событие сервера [`profile_apply`] применяется к файлу сразу (занят —
//! ждёт его, [`profile_retry`]), файл
//! пишется целиком.
//!
//! Передняя полоса — `2TrackRightAlt` до доли, `2TrackLeftAlt` на остатке и ползунок над ними.

use super::textscroll::Sb;
use crate::forms::SplitNl;
use crate::forms::{Form, Kind, NodeId, Rect, build, res::Res};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

pub use mv_core::achievements::{KEYS, Op, State, apply, goal};

/// Шифр файлов профиля: зерно `z` из байтов 4…7 (6, 7 — младшие,
/// 4, 5 — старшие), с байта 8 каждый байт `XOR (z − 1) & 0xFF`, затем шаг Лемера `16807`. Шифрует и расшифровывает.
pub fn crypt(b: &mut [u8]) {
    if b.len() < 8 {
        return;
    }
    let mut z: i64 =
        i64::from(b[6]) | i64::from(b[7]) << 8 | i64::from(b[4]) << 16 | i64::from(b[5]) << 24;
    for x in b.iter_mut().skip(8) {
        *x ^= ((z - 1) & 0xFF) as u8;
        z = 16807 * (z % 127_773) - 2836 * (z / 127_773);
        if z <= 0 {
            z += 2_147_483_647;
        }
    }
}

/// Сумма файла профиля: `(байт XOR 0xFF)` с 12-го байта до конца, 32 бита.
pub fn checksum(b: &[u8]) -> u32 {
    b.get(12..)
        .unwrap_or(&[])
        .iter()
        .fold(0u32, |s, &x| s.wrapping_add(u32::from(x ^ 0xFF)))
}

/// Расшифровать `achievements.dat`: версия 0, зерно, XOR с байта 8 по генератору Лемера, сумма `(b ^ 0xFF)` с
/// байта 12, `n` записей (ключ UTF-16, «получено», дата, значение). Не та версия или сумма — `None`.
pub fn decode(d: &[u8]) -> Option<BTreeMap<String, State>> {
    if d.len() < 16 || u32::from_le_bytes([d[0], d[1], d[2], d[3]]) != 0 {
        return None;
    }
    let mut b = d.to_vec();
    crypt(&mut b);
    if u32::from_le_bytes([b[8], b[9], b[10], b[11]]) != checksum(&b) {
        return None;
    }
    let word = |o: usize| {
        b.get(o..o + 4)
            .map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
    };
    let n = word(12)? as usize;
    let mut o = 16;
    let mut out = BTreeMap::new();
    for _ in 0..n {
        let mut units = Vec::new();
        loop {
            let u = u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?]);
            o += 2;
            if u == 0 {
                break;
            }
            units.push(u);
        }
        let key = String::from_utf16_lossy(&units);
        let got = *b.get(o)? != 0;
        let date = word(o + 1)?;
        let value = word(o + 5)?;
        o += 9;
        out.insert(key, State { got, date, value });
    }
    Some(out)
}

/// Зашифровать профиль: все 82 записи в порядке игры, зерно `seed` (31 бит, не 0).
pub fn encode(states: &BTreeMap<String, State>, seed: u32) -> Vec<u8> {
    let mut body = (KEYS.len() as u32).to_le_bytes().to_vec();
    for k in KEYS {
        let st = states.get(k).copied().unwrap_or_default();
        for u in k.encode_utf16() {
            body.extend(u.to_le_bytes());
        }
        body.extend([0, 0]);
        body.push(u8::from(st.got));
        body.extend(st.date.to_le_bytes());
        body.extend(st.value.to_le_bytes());
    }
    let z = (seed & 0x7FFF_FFFF).max(1);
    let mut d = vec![
        0,
        0,
        0,
        0,
        (z >> 16) as u8,
        (z >> 24) as u8,
        z as u8,
        (z >> 8) as u8,
    ];
    d.extend([0; 4]);
    d.extend(body);
    let sum = checksum(&d);
    d[8..12].copy_from_slice(&sum.to_le_bytes());
    crypt(&mut d);
    d
}

/// Применить события партии к профилю `states`: новый файл, если запись изменилась, и ключи, полученные сейчас.
fn apply_states(
    states: &mut BTreeMap<String, State>,
    events: &[(String, Op)],
    now: u32,
    seed: u32,
) -> (Option<Vec<u8>>, Vec<String>) {
    let (mut changed, mut reached) = (false, Vec::new());
    for (key, op) in events {
        let (c, r) = apply(states.entry(key.clone()).or_default(), key, *op, now);
        changed |= c;
        if r {
            reached.push(key.clone());
        }
    }
    (changed.then(|| encode(states, seed)), reached)
}

/// События, которые ждут файла профиля: он не прочитался или не записался.
static WAITING: std::sync::Mutex<Vec<(String, Op)>> = std::sync::Mutex::new(Vec::new());

// Повторно проверяем диск только до успешного чтения очереди при запуске.
static RESTORE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
const DEFERRED: &str = "achievements.pending";

fn backup_queue() -> Option<std::path::PathBuf> {
    // Не переносим события в чужой профиль (в частности, из тестового профиля).
    if std::env::var_os("MV_PROFILE_DIR").is_some() {
        return None;
    }
    std::env::var_os("LOCALAPPDATA")
        .filter(|p| !p.is_empty())
        .map(|p| {
            std::path::PathBuf::from(p)
                .join("Multiverse")
                .join(DEFERRED)
        })
}

fn queue_bytes(events: &[(String, Op)]) -> Vec<u8> {
    let mut data = String::new();
    for (key, op) in events {
        let (tag, value) = match *op {
            Op::Once => ("once", 0),
            Op::Add(v) => ("add", v),
            Op::Max(v) => ("max", v),
        };
        data.push_str(&format!("{key} {tag} {value}\n"));
    }
    data.into_bytes()
}

/// Отложенные события. Испорченный файл — в сторону, как и `achievements.dat`: целые строки из него берём, а отказ навсегда
/// остановил бы запись достижений.
fn read_queue(
    path: &std::path::Path,
    wait: std::time::Duration,
) -> std::io::Result<Vec<(String, Op)>> {
    let Some(data) = crate::safe_file::read_within(path, wait)? else {
        return Ok(vec![]);
    };
    let text = String::from_utf8_lossy(&data);
    let rows: Vec<_> = text.lines().map(queue_row).collect();
    if rows.iter().any(Option::is_none) {
        crate::safe_file::keep_bad(path)?;
    }
    Ok(rows.into_iter().flatten().collect())
}

fn queue_row(line: &str) -> Option<(String, Op)> {
    let mut row = line.split_ascii_whitespace();
    let key = row.next().filter(|k| KEYS.contains(k))?;
    let tag = row.next()?;
    let value = row.next()?.parse().ok()?;
    if row.next().is_some() {
        return None;
    }
    let op = match tag {
        "once" => Op::Once,
        "add" => Op::Add(value),
        "max" => Op::Max(value),
        _ => return None,
    };
    Some((key.to_string(), op))
}

fn defer(path: &std::path::Path, events: &[(String, Op)]) -> std::io::Result<()> {
    let wait = crate::safe_file::BUSY;
    let mut all = read_queue(path, wait)?;
    all.extend_from_slice(events);
    crate::safe_file::write_within(path, &queue_bytes(&all), wait)
}

/// Перед записью заменяем прибавления в очереди достигнутыми значениями.
/// Обрыв между записью профиля и очисткой очереди не должен удвоить счётчики.
fn replay(
    path: &std::path::Path,
    queue: &std::path::Path,
    now: u32,
    seed: u32,
    wait: std::time::Duration,
) -> std::io::Result<Vec<String>> {
    let mut events = read_queue(queue, wait)?;
    if events.is_empty() {
        return Ok(vec![]);
    }
    let mut states = read_states(path, wait)?;
    let (new, reached) = apply_states(&mut states, &events, now, seed);
    if let Some(data) = new {
        for (key, op) in &mut events {
            if matches!(op, Op::Add(_)) {
                *op = Op::Max(states[&*key].value);
            }
        }
        crate::safe_file::write_within(queue, &queue_bytes(&events), wait)?;
        crate::safe_file::write_within(path, &data, wait)?;
    }
    crate::safe_file::write_within(queue, b"", wait)?;
    Ok(reached)
}

fn read_states(
    path: &std::path::Path,
    wait: std::time::Duration,
) -> std::io::Result<BTreeMap<String, State>> {
    let old = crate::safe_file::read_within(path, wait)?;
    Ok(match old.as_deref().map(decode) {
        Some(Some(s)) => s,
        None => BTreeMap::new(),
        Some(None) => {
            crate::safe_file::keep_bad(path)?;
            BTreeMap::new()
        }
    })
}

/// События `events` — в файл профиля `path`; записаны — список пуст, иначе ждут следующего раза. Файл есть, но не
/// читается — не трогаем его, испорченный — откладываем: пустой профиль поверх прежнего стёр бы все достижения.
/// Занятый файл ждём не дольше `wait`. Итог — ключи, полученные сейчас, по порядку событий.
fn apply_file(
    path: &std::path::Path,
    events: &mut Vec<(String, Op)>,
    now: u32,
    seed: u32,
    wait: std::time::Duration,
) -> std::io::Result<Vec<String>> {
    let mut states = read_states(path, wait)?;
    let (new, reached) = apply_states(&mut states, events, now, seed);
    if let Some(d) = new {
        crate::safe_file::write_within(path, &d, wait)?;
    }
    events.clear();
    Ok(reached)
}

/// Событие партии — в `achievements.dat` папки профиля, файл пишется сразу. Итог — ключи, полученные сейчас
/// (уведомления): этого события и тех, что ждали файла.
pub fn profile_apply(key: &str, op: Op) -> Vec<String> {
    let mut events = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    events.push((key.to_string(), op));
    profile_flush(&mut events, crate::safe_file::BUSY).unwrap_or_else(|e| {
        eprintln!("достижения: {e}");
        Vec::new()
    })
}

/// Ждущие события — ещё раз в файл: раз в секунду в партии (занятый файл не ждём, кадр не стоит) и при выходе из
/// программы (`last`). Итог — как у [`profile_apply`].
pub fn profile_retry(last: bool) -> Vec<String> {
    let mut events = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    if events.is_empty() && !RESTORE.load(Relaxed) {
        return Vec::new();
    }
    let wait = if last {
        crate::safe_file::BUSY
    } else {
        std::time::Duration::ZERO
    };
    match profile_flush(&mut events, wait) {
        Ok(got) => got,
        Err(e) if last && !events.is_empty() => {
            let path = super::main_menu::profile_dir()
                .map(|d| d.join(DEFERRED))
                .or_else(backup_queue);
            let saved = path
                .ok_or_else(|| std::io::Error::other("нет папки профиля"))
                .and_then(|p| defer(&p, &events).map(|()| p));
            let warning = match saved {
                Ok(path) => {
                    events.clear();
                    RESTORE.store(true, Relaxed);
                    format!(
                        "Не удалось обновить достижения ({e}). События отложены до следующего запуска.\nФайл очереди — {}",
                        path.display()
                    )
                }
                Err(err) => format!(
                    "Не удалось обновить достижения ({e}) или сохранить очередь ({err}). Осталось событий: {}.",
                    events.len()
                ),
            };
            eprintln!(
                "Не удалось обновить достижения: {e}. События в памяти: {}.",
                events.len()
            );
            #[cfg(windows)]
            crate::warning_box(&warning);
            #[cfg(not(windows))]
            eprintln!("{warning}");
            vec![]
        }
        Err(_) => vec![],
    }
}

/// События `events` — в файл профиля; папки профиля нет — событиям некуда.
fn profile_flush(
    events: &mut Vec<(String, Op)>,
    wait: std::time::Duration,
) -> std::io::Result<Vec<String>> {
    let dir = super::main_menu::profile_dir()
        .ok_or_else(|| std::io::Error::other("нет папки профиля"))?;
    let path = dir.join("achievements.dat");
    let utc = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let now = file_time(utc, super::save_load::local_shift(utc));
    let seed = now ^ std::process::id().rotate_left(16);
    let mut got = vec![];
    if RESTORE.load(Relaxed) {
        if let Some(backup) = backup_queue() {
            got.extend(replay(&path, &backup, now, seed, wait)?);
        }
        got.extend(replay(&path, &dir.join(DEFERRED), now, seed, wait)?);
        RESTORE.store(false, Relaxed);
    }
    if !events.is_empty() {
        got.extend(apply_file(&path, events, now, seed, wait)?);
    }
    Ok(got)
}

/// Ключи, полученные в профиле, — серверу при входе; папки профиля нет или файл не читается —
/// `None`.
pub fn profile_got() -> Option<Vec<String>> {
    profile_retry(false);
    let dir = super::main_menu::profile_dir()?;
    let old = crate::safe_file::read(&dir.join("achievements.dat")).ok()?;
    Some(got_keys(old.as_deref()))
}

/// Полученные ключи файла профиля `old`; файла нет или он не читается — пусто.
pub fn got_keys(old: Option<&[u8]>) -> Vec<String> {
    (old.and_then(decode).unwrap_or_default().into_iter())
        .filter(|(_, st)| st.got)
        .map(|(k, _)| k)
        .collect()
}

/// Время для файла: местное, записанное как секунды от 1970 года, — `utc` и сдвиг пояса `shift`
/// ([`super::save_load::local_shift`]).
fn file_time(utc: u64, shift: i64) -> u32 {
    (utc as i64 + shift).clamp(0, i64::from(u32::MAX)) as u32
}

/// Дата и время по секундам от 1970 года, без поправки на пояс: «дд.мм.гггг ч:мм:сс».
pub fn date_time(secs: u32) -> String {
    let days = i64::from(secs / 86_400);
    let rem = secs % 86_400;
    // Гражданская дата из числа дней от 1970-01-01.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{d:02}.{m:02}.{y} {}:{:02}:{:02}",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

/// Строка списка: размер и видимая высота списка.
const ROW_W: i32 = 831;
const ROW_H: i32 = 135;
const LIST_H: i32 = 540;
/// Полоса прогресса: место и размер в строке.
const BAR: Rect = Rect {
    x: 630,
    y: 60,
    w: 145,
    h: 20,
};

/// Место списка: помнится до выхода из программы.
static TOP: AtomicI32 = AtomicI32::new(0);

/// Экран достижений поверх формы `ML.Achievements`.
pub struct Achievements {
    rows: Vec<NodeId>,
    scroll: i32,
    pol_w: i32,
    /// Размеры концов бегунка полосы (`Bm.SB.2V1_*`).
    caps: BTreeMap<String, (i32, i32, u32, u32)>,
    /// Нажатая часть полосы.
    sb: Sb,
}

impl Achievements {
    /// `party` — достижения игрока в партии (из меню игры), `None` — из главного меню.
    pub fn open(form: &mut Form, res: &mut Res, party: Option<&mv_proto::AchView>) -> Self {
        let states = super::main_menu::profile_dir()
            .and_then(|p| std::fs::read(p.join("achievements.dat")).ok())
            .and_then(|d| decode(&d))
            .unwrap_or_default();
        Self::with_profile(form, res, party, &states, TOP.load(Relaxed))
    }

    fn with_profile(
        form: &mut Form,
        res: &Res,
        party: Option<&mv_proto::AchView>,
        states: &BTreeMap<String, State>,
        scroll: i32,
    ) -> Self {
        let party_got = |k: &str| party.is_some_and(|p| p.got.iter().any(|g| g == k));
        let party_val = |k: &str| {
            party.map_or(0, |p| {
                p.progress
                    .iter()
                    .find(|(g, _)| g == k)
                    .map_or(0, |(_, v)| *v)
            })
        };
        let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
        let of = lang("Achievements.Of");
        let achieved = lang("Achievements.Achieved");
        let pol_w = res
            .frame("Bm.FormOptions2.2TrackPol")
            .map_or(3, |r| r.2 as i32);
        let mut me = Self {
            rows: vec![],
            scroll,
            pol_w,
            sb: Sb::default(),
            caps: ["Bm.SB.2V1_TopN", "Bm.SB.2V1_BottomN"]
                .iter()
                .filter_map(|k| res.frame(k).map(|r| (k.to_string(), r)))
                .collect(),
        };
        let Some(slot) = form.find("PanelSlot") else {
            return me;
        };
        let mut i = 0;
        for key in KEYS {
            let st = states.get(key).copied().unwrap_or_default();
            let g = goal(key);
            let got = st.got || (g > 0 && st.value >= g) || party_got(key);
            if key == "HULL" && !got {
                continue;
            }
            let row = form.add_child(
                slot,
                Kind::Panel,
                Rect::new(0, ROW_H * i, ROW_W, ROW_H),
                1.0,
            );
            i += 1;
            let slot_key = if got { "Slot.Active" } else { "Slot.Inactive" };
            image(
                form,
                row,
                &format!("GI,Bm.FormAchievements.{slot_key}"),
                Rect::new(0, 0, ROW_W, ROW_H),
                10.0,
                false,
            );
            let icon = format!(
                "GI,Bm.FormAchievements.Img.{key}{}",
                if got { "" } else { "D" }
            );
            image(form, row, &icon, Rect::new(30, 34, 64, 64), 5.0, false);
            label(
                form,
                row,
                &lang(&format!("Achievements.{key}.Name")),
                Rect::new(122, 13, 793, 25),
                &[
                    ("Font", "Font.2NormalBold"),
                    ("TextColor", "255,255,255"),
                    ("AlignX", "Left"),
                    ("AlignY", "Top"),
                ],
            );
            label(
                form,
                row,
                &lang(&format!("Achievements.{key}.Description")),
                Rect::new(120, 40, 440, 53),
                &[
                    ("Font", "Font.2Small"),
                    ("TextColor", "0,0,0"),
                    ("AlignX", "Center"),
                    ("AlignY", "Center"),
                    ("WordWrap", "True"),
                ],
            );
            if got {
                let when = format!("{achieved}{}", date_time(st.date));
                label(
                    form,
                    row,
                    &when,
                    Rect::new(300, 102, 505, 20),
                    &[
                        ("Font", "Font.2Small"),
                        ("TextColor", "0,0,0"),
                        ("AlignX", "Right"),
                        ("AlignY", "Center"),
                    ],
                );
            } else if g > 0 {
                let v = st.value.min(g);
                label(
                    form,
                    row,
                    &format!("{}{of}{g}", st.value),
                    Rect::new(600, 45, 205, 20),
                    &[
                        ("Font", "Font.2Small"),
                        ("TextColor", "0,0,0"),
                        ("AlignX", "Center"),
                        ("AlignY", "Center"),
                    ],
                );
                // Задняя полоса — значение из файла: заливка до доли,
                // остаток — `2TrackLeft`; передняя (партия) — заливка `2TrackRightAlt` до доли и ползунок на ней.
                let fill = (i64::from(BAR.w) * i64::from(v) / i64::from(g)) as i32;
                image(
                    form,
                    row,
                    "GI,Bm.FormOptions2.2TrackRight",
                    Rect::new(BAR.x, BAR.y, fill, BAR.h),
                    4.0,
                    true,
                );
                image(
                    form,
                    row,
                    "GI,Bm.FormOptions2.2TrackLeft",
                    Rect::new(BAR.x + fill, BAR.y, BAR.w - fill, BAR.h),
                    4.0,
                    true,
                );
                // Счётчик партии, равный значению файла, — передняя полоса в нуле.
                let pv = match party_val(key) {
                    p if p == st.value => 0,
                    p => p.min(g),
                };
                let pfill = (i64::from(BAR.w) * i64::from(pv) / i64::from(g)) as i32;
                if pfill > 0 {
                    image(
                        form,
                        row,
                        "GI,Bm.FormOptions2.2TrackRightAlt",
                        Rect::new(BAR.x, BAR.y, pfill, BAR.h),
                        3.5,
                        true,
                    );
                }
                if pfill < BAR.w {
                    image(
                        form,
                        row,
                        "GI,Bm.FormOptions2.2TrackLeftAlt",
                        Rect::new(BAR.x + pfill, BAR.y, BAR.w - pfill, BAR.h),
                        3.5,
                        true,
                    );
                }
                let px = BAR.x + pfill.min(BAR.w - me.pol_w).max(0);
                image(
                    form,
                    row,
                    "GI,Bm.FormOptions2.2TrackPol",
                    Rect::new(px, BAR.y, me.pol_w, BAR.h),
                    3.0,
                    false,
                );
            }
            me.rows.push(row);
        }
        me.place(form);
        me
    }

    fn content(&self) -> i32 {
        ROW_H * self.rows.len() as i32
    }

    /// Строки по прокрутке и полоса.
    fn place(&mut self, form: &mut Form) {
        self.scroll = self.scroll.clamp(0, (self.content() - LIST_H).max(0));
        TOP.store(self.scroll, Relaxed);
        for (i, &row) in self.rows.iter().enumerate() {
            form.nodes[row].pos.1 = ROW_H * i as i32 - self.scroll;
        }
        if let Some(panel) = form.find("MainPanel") {
            let caps = &self.caps;
            super::textscroll::bar(
                form,
                panel,
                (903, 116, 923, 629),
                (LIST_H, self.content(), self.scroll),
                &|k| caps.get(k).copied(),
                "Ach",
            );
        }
        form.relayout();
    }

    /// Прокрутка: колесо — строка, `PgUp` / `PgDn` — окно.
    pub fn scroll_by(&mut self, form: &mut Form, dy: i32) {
        self.scroll += dy;
        self.place(form);
    }

    /// Клавиша: `true` — назад в меню.
    pub fn key(&mut self, form: &mut Form, code: &str) -> bool {
        match code {
            "Escape" => return true,
            "PageUp" => self.scroll_by(form, -LIST_H),
            "PageDown" => self.scroll_by(form, LIST_H),
            _ => {}
        }
        false
    }

    /// Колесо мыши на строку.
    pub fn wheel(&mut self, form: &mut Form, lines: i32) {
        self.scroll_by(form, -lines * ROW_H);
    }

    /// Нажатие мыши: полосы прокрутки; `true` — полоса взяла мышь.
    pub fn mouse_down(&mut self, form: &mut Form) -> bool {
        if let Some(dy) = self.sb.down(form, "Ach", self.scroll, (ROW_H, LIST_H)) {
            self.scroll_by(form, dy);
            super::textscroll::look(form, "Ach", &self.sb);
            return true;
        }
        false
    }

    /// Отпускание: `true` — была нажата полоса.
    pub fn sb_up(&mut self) -> bool {
        self.sb.up()
    }

    /// Кадр: повтор нажатия, таскание бегунка, картинки полос по состоянию.
    pub fn sb_tick(&mut self, form: &mut Form, now: u64) {
        let content = (self.content()).max(LIST_H);
        if let Some(t) = self.sb.tick(
            form,
            "Ach",
            now,
            (LIST_H, content, self.scroll),
            (ROW_H, LIST_H),
        ) {
            self.scroll = t;
            self.place(form);
        }
        super::textscroll::look(form, "Ach", &self.sb);
    }
}

fn image(form: &mut Form, parent: NodeId, key: &str, r: Rect, depth: f64, stretch: bool) {
    let id = form.add_child(parent, Kind::Image, r, depth);
    let n = &mut form.nodes[id];
    n.p.insert("Image".into(), key.into());
    if stretch {
        n.p.insert("MvStretch".into(), "True".into());
    } else {
        n.p.insert("KindX".into(), "Left".into());
        n.p.insert("KindY".into(), "Top".into());
    }
}

fn label(form: &mut Form, parent: NodeId, text: &str, r: Rect, params: &[(&str, &str)]) {
    let id = form.add_child(parent, Kind::Label, r, 1.0);
    let n = &mut form.nodes[id];
    n.text = text.split_nl().map(str::to_string).collect();
    n.p.insert("WordWrap".into(), "False".into());
    for (k, v) in params {
        n.p.insert((*k).into(), (*v).into());
    }
}
