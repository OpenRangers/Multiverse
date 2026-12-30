mod check;
mod item;
mod json;
pub mod model;
mod motion_cfg;
pub mod raw;
mod reader;
mod ship;
mod shot;

mod walk;

pub use check::{CheckReport, check_dir};
pub use json::{extended_hull_series, to_p0_json, to_p0_json_cfg};
pub use model::*;
pub(crate) use motion_cfg::name_lists;
pub use motion_cfg::{
    GoodsCfg, LetterCfg, MicroTemplate, MotionCfg, QuestCfg, UselessCfg, akrin_bonuses,
    balance_tables, by_digits,
};
pub use shot::{ShotTypes, custom_shot_has_ammo, shot_name_has_ammo};

use crate::cfg::{crc32, is_zl01, xor_keystream};
use flate2::{Decompress, FlushDecompress, Status};
use reader::Reader;
use std::path::{Path, PathBuf};

/// Единственная поддерживаемая версия формата.
pub const VERSION: u32 = 167;

/// Предел заявленного размера ZL01 — защита от мусора в заголовке.
const MAX_UNPACKED: usize = 256 << 20;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("не сейв Space Rangers: {0}")]
    NotSave(String),
    #[error("версия сейва {0}, поддерживается только {VERSION}")]
    Version(u32),
    /// Оболочка: CRC, ZL01, длины.
    #[error("оболочка сейва: {0}")]
    Shell(String),
    /// Ошибка формата внутри `part` по смещению `offset` этого куска.
    #[error("{part}, смещение {offset}: {msg}")]
    Format {
        part: &'static str,
        offset: usize,
        msg: String,
    },
    #[error("{0}")]
    Config(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<Error> for crate::Error {
    fn from(e: Error) -> Self {
        crate::Error::Other(e.to_string())
    }
}

impl From<crate::Error> for Error {
    fn from(e: crate::Error) -> Self {
        Error::Config(e.to_string())
    }
}

/// Файл с оболочкой снятой: заголовок, раскладка, расшифрованный блок, состояние, фильм.
#[derive(Clone, Debug)]
pub struct Unpacked {
    pub header: Header,
    pub layout: Layout,
    /// Расшифрованный конверт целиком (ещё со `ZL01`).
    pub plain: Vec<u8>,
    /// Состояние.
    pub state: Vec<u8>,
    pub film: Film,
}

/// Распакованное превью: пиксели R, G, B, строки сверху вниз.
#[derive(Clone, Debug)]
pub struct Preview {
    pub width: u32,
    pub height: u32,
    /// Шаг строки в байтах.
    pub stride: u32,
    pub pixels: Vec<u8>,
}

/// Весь сейв: заголовок, раскладка, галактика и сведения разбора.
#[derive(Clone, Debug)]
pub struct Save {
    pub header: Header,
    pub layout: Layout,
    pub film: Film,
    pub galaxy: Galaxy,
    pub sections: Sections,
    pub counters: Counters,
}

impl Save {
    pub fn parse(bytes: &[u8], shots: &ShotTypes) -> Result<Save> {
        Self::from_unpacked(unpack(bytes)?, shots)
    }

    fn from_unpacked(un: Unpacked, shots: &ShotTypes) -> Result<Save> {
        let mut w = walk::Walker::new(&un.state, shots);
        let galaxy = w.state()?;
        Ok(Save {
            header: un.header,
            layout: un.layout,
            film: un.film,
            galaxy,
            sections: w.s,
            counters: w.c,
        })
    }

    /// То же для файла на диске.
    pub fn read(path: &Path, shots: &ShotTypes) -> Result<Save> {
        let bytes = std::fs::read(path).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::parse(&bytes, shots)
    }

    /// Корабли игроков (метка 255) из списков звёзд, в порядке звёзд и кораблей.
    pub fn players(&self) -> impl Iterator<Item = &Ship> {
        self.galaxy
            .stars
            .iter()
            .flat_map(|s| s.ships.iter())
            .filter(|s| s.is_player())
    }
}

fn shell_err(msg: impl Into<String>) -> Error {
    Error::Shell(msg.into())
}

/// Распаковка ZL01 строже `cfg::unzl01`: байты после конца потока zlib — ошибка.
pub(crate) fn unzl01_strict(plain: &[u8]) -> Result<Vec<u8>> {
    if plain.len() < 8 || !is_zl01(plain) {
        return Err(shell_err("ZL01: нет магии или заголовок короче 8 байт"));
    }
    let size = u32::from_le_bytes([plain[4], plain[5], plain[6], plain[7]]) as usize;
    if size > MAX_UNPACKED {
        return Err(shell_err(format!("ZL01: заявлен размер {size} байт")));
    }
    // Запас в один байт: поток длиннее заявленного не уместится, и это будет видно по статусу.
    let mut out = Vec::with_capacity(size + 1);
    let mut z = Decompress::new(true);
    let st = z
        .decompress_vec(&plain[8..], &mut out, FlushDecompress::Finish)
        .map_err(|e| shell_err(format!("ZL01: поток zlib испорчен: {e}")))?;
    if st != Status::StreamEnd {
        return Err(shell_err(format!(
            "ZL01: поток zlib не закончился (распаковано {}, заявлено {size})",
            out.len()
        )));
    }
    if z.total_in() as usize != plain.len() - 8 {
        return Err(shell_err(format!(
            "ZL01: после конца потока zlib лишние байты ({})",
            plain.len() - 8 - z.total_in() as usize
        )));
    }
    if out.len() != size {
        return Err(shell_err(format!(
            "ZL01: распаковано {} байт, заявлено {size}",
            out.len()
        )));
    }
    Ok(out)
}

fn read_header(r: &mut Reader<'_>) -> Result<Header> {
    const SIG: &[u8] = &[b'R', 0, b'S', 0, b'G', 0, 0, 0];
    // Первые байты — подпись `RSG`; иначе это не сейв.
    if r.peek(SIG.len()) != SIG {
        return Err(Error::NotSave("в начале нет подписи RSG".into()));
    }
    let not_save = |e: Error| Error::NotSave(format!("заголовок не читается: {e}"));
    let signature = r.wstr().map_err(not_save)?;
    let version_text = r.wstr().map_err(not_save)?;
    let description = r.wstr().map_err(not_save)?;
    let day_text = r.wstr().map_err(not_save)?;
    let money_text = r.wstr().map_err(not_save)?;
    let player_name = r.wstr().map_err(not_save)?;
    let race = r.wstr().map_err(not_save)?;
    let end = r.wstr().map_err(not_save)?;
    if end != "EZ" {
        return Err(Error::NotSave(format!(
            "восьмая строка заголовка «{end}», нужна EZ"
        )));
    }
    // Версия — все цифры строки, склеенные в одно число.
    let digits: String = version_text.chars().filter(char::is_ascii_digit).collect();
    let version: u32 = digits
        .parse()
        .map_err(|_| Error::NotSave(format!("версия «{version_text}» не число")))?;
    let day = day_text
        .trim()
        .parse::<i64>()
        .map_err(|_| Error::NotSave(format!("номер дня «{day_text}» не число")))?;
    let money = money_text
        .trim()
        .parse::<i64>()
        .map_err(|_| Error::NotSave(format!("деньги «{money_text}» не число")))?;
    if version != VERSION {
        return Err(Error::Version(version));
    }
    Ok(Header {
        signature,
        version_text,
        version,
        description,
        day,
        money,
        player_name,
        race,
        end,
    })
}

/// Снять оболочку: заголовок, превью по длине, конверт (CRC, гамма, ZL01), блок фильма.
pub fn unpack(bytes: &[u8]) -> Result<Unpacked> {
    let mut r = Reader::new(bytes, "файл");
    let header = read_header(&mut r)?;
    let mut layout = Layout {
        file_len: bytes.len(),
        ..Layout::default()
    };
    for span in &mut layout.previews {
        let len_offset = r.pos();
        let len = r.u32()? as usize;
        r.skip(len)?;
        *span = Span { len_offset, len };
    }
    layout.envelope_offset = r.pos();
    layout.crc = r.u32()?;
    layout.seed = r.i32()?;
    let n = r.u32()? as usize;
    let cipher = r.take(n)?;
    layout.cipher_len = n;
    layout.film_offset = r.pos();
    let film_bytes = &bytes[r.pos()..];
    layout.film_len = film_bytes.len();

    let mut plain = cipher.to_vec();
    xor_keystream(&mut plain, layout.seed);
    let got = crc32(&plain);
    if got != layout.crc {
        return Err(shell_err(format!(
            "CRC-32 расшифрованного {got:08X}, в конверте {:08X}",
            layout.crc
        )));
    }
    let state = if is_zl01(&plain) {
        let st = unzl01_strict(&plain)?;
        layout.state_declared = Some(st.len());
        st
    } else {
        plain.clone()
    };
    layout.state_len = state.len();
    let film = read_film(film_bytes)?;
    Ok(Unpacked {
        header,
        layout,
        plain,
        state,
        film,
    })
}

/// Блок фильма: тело записей пропускается по длине.
fn read_film(bytes: &[u8]) -> Result<Film> {
    if bytes.is_empty() {
        return Ok(Film::default());
    }
    let zl01 = is_zl01(bytes);
    let data = if zl01 {
        unzl01_strict(bytes)?
    } else {
        bytes.to_vec()
    };
    let mut r = Reader::new(&data, "фильм");
    let k = r.u32()? as usize;
    let mut records = Vec::new();
    for _ in 0..k {
        let l = r.u32()? as usize;
        let rec = r.take(l)?;
        let mut rr = Reader::new(rec, "запись фильма");
        let day = rr.i32()?;
        let body = rr.blob()?;
        if rr.remaining() != 0 {
            return rr.fail("длина записи не сходится с телом");
        }
        records.push(FilmRecord {
            day,
            body_len: body.len(),
        });
    }
    if r.remaining() != 0 {
        return r.fail(format!("после записей осталось {} байт", r.remaining()));
    }
    Ok(Film {
        zl01,
        unpacked_len: data.len(),
        records,
    })
}

/// Заголовок и два блока превью — без конверта и галактики: для списка сейвов.
/// Пустой блок — превью нет.
pub fn peek(bytes: &[u8]) -> Result<(Header, [&[u8]; 2])> {
    let mut r = Reader::new(bytes, "файл");
    let header = read_header(&mut r)?;
    let mut blocks: [&[u8]; 2] = [&[], &[]];
    for b in &mut blocks {
        let len = r.u32()? as usize;
        let start = r.pos();
        r.skip(len)?;
        *b = &bytes[start..start + len];
    }
    Ok((header, blocks))
}

/// Распаковать блок превью. Блок без `ZL01` берётся как есть; размер должен сойтись с «12 + шаг × высота».
pub fn decode_preview(block: &[u8]) -> Result<Preview> {
    let data = if is_zl01(block) {
        unzl01_strict(block)?
    } else {
        block.to_vec()
    };
    let mut r = Reader::new(&data, "превью");
    let width = r.u32()?;
    let height = r.u32()?;
    let stride = r.u32()?;
    if !(1..=4096).contains(&width)
        || !(1..=4096).contains(&height)
        || u64::from(width) * 3 > u64::from(stride)
    {
        return r.fail(format!(
            "неверные размеры превью {width}x{height}, шаг {stride}"
        ));
    }
    let want = u64::from(stride) * u64::from(height);
    if want != r.remaining() as u64 {
        return r.fail(format!(
            "превью {width}x{height}, шаг {stride}: пикселей {} байт, нужно {want}",
            r.remaining()
        ));
    }
    let pixels = data[12..].to_vec();
    Ok(Preview {
        width,
        height,
        stride,
        pixels,
    })
}
