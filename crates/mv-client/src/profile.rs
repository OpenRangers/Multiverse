//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.
//!
//! Профиль игрока для мультиплеера из главного меню: имя и портрет виджета игрока в левом верхнем углу
//! главного меню ([`crate::screens::badge`]). Ими игрок виден в лобби и боях планетарных боёв (MatrixNet), текстовых
//! квестов и аркадных боёв, запущенных из главного меню; к рейнджеру партии (кампания, кооператив) они не относятся.
//!
//! - Имя — по правилам лаунчера MatrixNet v1.1.2 (`LauncherPlayer.cs`, `Sanitize` в `LauncherLobby.cs`): до 16 знаков;
//!   `|` → `/`, `;` и `,` → `.`, перевод строки → пробел, управляющие и знаки меток выпадают; пробелы по краям
//!   обрезаются. Пустое имя не принимается (остаётся прежнее), при первом запуске — `Guest` и пять цифр. Сервер
//!   MatrixNet сам режет имя до 20 знаков и отличает тёзок цифрой; в бою движок режет его до 15.
//! - Портрет — один из портретов рейнджера игры (`Data.StyleFace<раса>`, как в «Новой игре»): раса и номер. По сети
//!   аркады и квеста идёт кодом `<раса><номер>` (`People03`), в комнаты MatrixNet — картинкой 48×48 PNG, как у
//!   лаунчера (`AVATAR` / `AV`).
//! - Файл — `profile.txt` папки пользователя: `name=`, `face=<раса>,<номер>`, `folded=0|1` (виджет задвинут).
//!   Нет файла — имя берётся из прежних мест (настройки мультиплеера планетарных боёв, `mv_arena.txt`), иначе гость.
//!   `MV_PLAYER_NAME` и `MV_PLAYER_FACE` (код) задают их сразу (проверки без рук).

use crate::screens::new_game::RACES;
use std::path::PathBuf;
use std::sync::Mutex;

/// Длина имени (`NAME_MAX` лаунчера).
pub const NAME_MAX: usize = 16;
/// Сторона картинки портрета для комнат MatrixNet (`AvatarB64` лаунчера).
pub const AVATAR_SIDE: u32 = 48;
/// Предел текста картинки в строке `AV` (`AVATAR_B64_MAX` лаунчера, `AvatarMaxB64` сервера).
pub const AVATAR_B64_MAX: usize = 24_000;

/// Имя, портрет и вид виджета.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    /// Раса портрета 0…4 ([`RACES`]) и номер портрета в `Data.StyleFace<раса>`.
    pub race: usize,
    pub face: usize,
    /// Виджет задвинут.
    pub folded: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: String::new(),
            race: 2,
            face: 0,
            folded: false,
        }
    }
}

/// Знак при вводе имени (`Sanitize` лаунчера): замена или `None` — знак не вводится.
pub fn name_char(c: char) -> Option<char> {
    match c {
        '|' => Some('/'),
        ';' | ',' => Some('.'),
        '\n' => Some(' '),
        '<' | '>' | '{' | '}' => None,
        c if c.is_control() => None,
        c => Some(c),
    }
}

/// Имя по правилам MatrixNet: замены, без управляющих, без пробелов по краям, до [`NAME_MAX`] знаков.
pub fn clean_name(s: &str) -> String {
    let mapped: String = s.chars().filter_map(name_char).collect();
    let cut: String = mapped.trim().chars().take(NAME_MAX).collect();
    cut.trim_end().to_string()
}

/// Имя гостя (`GuestName` лаунчера): `Guest` и пять цифр.
pub fn guest_name(seed: u64) -> String {
    crate::matrixnet::kit::guest_name(seed)
}

/// Код портрета по сети: `<раса><номер>` (`People03`).
pub fn face_code(race: usize, face: usize) -> String {
    format!("{}{face:02}", RACES[race.min(RACES.len() - 1)])
}

/// Раса и номер из кода портрета; чужое — `None`.
pub fn parse_face(code: &str) -> Option<(usize, usize)> {
    let code = code.trim();
    RACES.iter().enumerate().find_map(|(r, name)| {
        let digits = code.strip_prefix(name)?;
        (!digits.is_empty() && digits.len() <= 3 && digits.chars().all(|c| c.is_ascii_digit()))
            .then(|| digits.parse().ok().map(|f| (r, f)))
            .flatten()
    })
}

/// Картинка портрета в данных игры.
pub fn face_key(race: usize, face: usize) -> String {
    format!("Bm.Captain.2{}{face}i", RACES[race.min(RACES.len() - 1)])
}

/// Картинка портрета по коду; чужой код — `None`.
pub fn face_key_of(code: &str) -> Option<String> {
    parse_face(code).map(|(r, f)| face_key(r, f))
}

impl Profile {
    pub fn parse(text: &str) -> Self {
        let mut p = Self::default();
        for l in text.trim_start_matches('\u{feff}').lines() {
            let Some((k, v)) = l.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "name" => p.name = clean_name(v),
                "face" => {
                    let mut it = v.split(',').map(str::trim);
                    let race = it.next().and_then(|r| {
                        RACES
                            .iter()
                            .position(|n| n.eq_ignore_ascii_case(r))
                            .or_else(|| r.parse().ok().filter(|&n: &usize| n < RACES.len()))
                    });
                    let face = it.next().and_then(|f| f.parse().ok());
                    if let (Some(r), Some(f)) = (race, face) {
                        p.race = r;
                        p.face = f;
                    }
                }
                "folded" => p.folded = v == "1",
                _ => {}
            }
        }
        p
    }

    pub fn render(&self) -> String {
        format!(
            "name={}\nface={},{}\nfolded={}\n",
            self.name,
            RACES[self.race.min(RACES.len() - 1)],
            self.face,
            u8::from(self.folded)
        )
    }

    /// Код портрета по сети.
    pub fn code(&self) -> String {
        face_code(self.race, self.face)
    }

    /// Картинка портрета в данных игры.
    pub fn key(&self) -> String {
        face_key(self.race, self.face)
    }
}

fn file() -> Option<PathBuf> {
    crate::screens::main_menu::profile_dir().map(|p| p.join("profile.txt"))
}

/// Имя из прежних мест: настройки мультиплеера планетарных боёв, затем `mv_arena.txt` (не «Игрок» по умолчанию).
fn old_name() -> Option<String> {
    let mn = clean_name(&crate::matrixnet::kit::Settings::load().name);
    if !mn.is_empty() {
        return Some(mn);
    }
    let arena = crate::screens::main_menu::profile_dir()
        .and_then(|p| std::fs::read_to_string(p.join("mv_arena.txt")).ok())
        .unwrap_or_default();
    let n = clean_name(arena.lines().nth(1).unwrap_or(""));
    (!n.is_empty() && n != "Игрок").then_some(n)
}

/// С диска (нет файла — из прежних мест или гость, и сразу на диск: гость один на все лобби, как у лаунчера).
fn load() -> Profile {
    if cfg!(test) {
        return Profile {
            name: "Игрок".into(),
            ..Profile::default()
        };
    }
    let read = file().map_or(Ok(None), |f| crate::safe_file::read(&f));
    // Файл есть, но не прочитался: гость — только на этот запуск, настоящее имя в файле остаётся.
    let readable = read.is_ok();
    let mut p = (read.ok().flatten()).map(|d| Profile::parse(&String::from_utf8_lossy(&d)));
    if p.as_ref().is_none_or(|p| p.name.is_empty()) {
        let mut fresh = p.take().unwrap_or_default();
        fresh.name = old_name().unwrap_or_else(|| {
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(7, |d| u64::from(d.subsec_nanos()) ^ d.as_secs());
            guest_name(seed)
        });
        if readable {
            write(&fresh);
        }
        p = Some(fresh);
    }
    p.unwrap_or_default()
}

fn write(p: &Profile) {
    if cfg!(test) {
        return;
    }
    if let Some(f) = file()
        && let Err(e) = crate::safe_file::write(&f, p.render().as_bytes())
    {
        println!("профиль: {}: {e}", f.display());
    }
}

static CURRENT: Mutex<Option<Profile>> = Mutex::new(None);

/// Профиль сейчас (первый раз — с диска); переменные `MV_PLAYER_NAME` и `MV_PLAYER_FACE` — поверх.
pub fn get() -> Profile {
    let mut g = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    let mut p = g.get_or_insert_with(load).clone();
    drop(g);
    if let Ok(n) = std::env::var("MV_PLAYER_NAME") {
        let n = clean_name(&n);
        if !n.is_empty() {
            p.name = n;
        }
    }
    if let Some((r, f)) = std::env::var("MV_PLAYER_FACE")
        .ok()
        .and_then(|c| parse_face(&c))
    {
        p.race = r;
        p.face = f;
    }
    p
}

/// Имя игрока в мультиплеере из меню.
pub fn name() -> String {
    get().name
}

/// Обновлять только поле, которое изменил игрок. В виджете могут оставаться имя гостя
/// после ошибки чтения, временный портрет из окружения или замена отсутствующего портрета.
pub fn update(change: impl FnOnce(&mut Profile)) {
    if cfg!(test) {
        return;
    }
    let mut g = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    let current = g.get_or_insert_with(load);
    let read = file().map_or(Ok(None), |f| crate::safe_file::read(&f));
    if merge_change(current, read, change) {
        write(current);
    }
}

fn merge_change(
    current: &mut Profile,
    read: std::io::Result<Option<Vec<u8>>>,
    change: impl FnOnce(&mut Profile),
) -> bool {
    let readable = read.is_ok();
    if let Ok(Some(data)) = read {
        *current = Profile::parse(&String::from_utf8_lossy(&data));
    }
    change(current);
    readable
}

/// Портрет 48×48 PNG для комнат MatrixNet (`AvatarB64` лаунчера): квадрат от верха портрета (лицо — вверху), в base64.
pub fn avatar_b64(im: &mv_media::Rgba) -> Option<String> {
    let side = im.w.min(im.h);
    if side == 0 || im.px.len() < (im.w * im.h * 4) as usize {
        return None;
    }
    let src = image::RgbaImage::from_raw(im.w, im.h, im.px.clone())?;
    let x0 = (im.w - side) / 2;
    let sq = image::imageops::crop_imm(&src, x0, 0, side, side).to_image();
    let small = image::imageops::resize(
        &sq,
        AVATAR_SIDE,
        AVATAR_SIDE,
        image::imageops::FilterType::Triangle,
    );
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(small)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    let b = b64_encode(&png);
    (b.len() <= AVATAR_B64_MAX).then_some(b)
}

/// Чужой портрет из строки `AV`: только небольшой PNG не больше 48×48 (`AvatarProblem` лаунчера), иначе `None`.
pub fn avatar_from_b64(b64: &str) -> Option<image::RgbaImage> {
    if b64.is_empty() || b64.len() > AVATAR_B64_MAX {
        return None;
    }
    let raw = b64_decode(b64)?;
    if !raw.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]) || raw.len() < 8 + 25 + 12 {
        return None;
    }
    // Размер — из IHDR до разбора картинки: заголовок не должен заказать большую.
    let (w, h) = (
        u32::from_be_bytes(raw[16..20].try_into().ok()?),
        u32::from_be_bytes(raw[20..24].try_into().ok()?),
    );
    if &raw[12..16] != b"IHDR" || w == 0 || h == 0 || w > AVATAR_SIDE || h > AVATAR_SIDE {
        return None;
    }
    image::load_from_memory_with_format(&raw, image::ImageFormat::Png)
        .ok()
        .map(|i| i.to_rgba8())
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let s = s.trim_end_matches('=');
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = B64.iter().position(|&b| b == c)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}
