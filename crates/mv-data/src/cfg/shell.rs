//! Оболочка форматов A и B: внешний заголовок с длиной и суммой O, внутренний заголовок с CRC-32 и зерном,
//! шифр XOR с гаммой ГПСЧ Парка–Миллера, сжатие ZL01.
//!
//! Раскладка нового файла HD: `L′`, `O`, `C`, `S′`, шифротекст. Старый файл без внешнего заголовка
//! начинается сразу с `C`, `S′`. Какой из двух — решает условие длины `L′ ^ K1 ^ K2 == размер − 8`.

use super::bin::bad;
use crate::Result;
use flate2::write::ZlibEncoder;
use flate2::{Compression, Decompress, FlushDecompress, Status};
use std::io::Write;

/// Маска длины хвоста и внешней суммы.
pub const K1: u32 = 0x7DB6_C99D;
/// Вторая маска.
pub const K2: u32 = 0xC83F_CBF3;
/// Маска зерна формата A — `Main.dat`, `Lang.dat`.
pub const KSEED_A: u32 = 0xB1E8_C689;
/// Маска зерна формата B — `CacheData.dat`.
pub const KSEED_B: u32 = 0xEA8F_3F37;
/// Магия сжатого груза.
pub const ZL01: &[u8; 4] = b"ZL01";

/// Предел заявленного размера ZL01 — защита от мусора в заголовке (у эталона самый большой груз 4,5 МБ).
const MAX_UNPACKED: usize = 256 << 20;

/// Какой ключ зерна у файла. Формат по содержимому не угадывается: с чужим ключом CRC не сходится.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Формат A: `Main.dat`, `<Lang>\Lang.dat` — дерево блоков и параметров.
    BlockPar,
    /// Формат B: `CacheData.dat` — каталог ресурсов.
    Cache,
}

impl Kind {
    /// Маска зерна `Kseed`.
    pub fn seed_key(self) -> u32 {
        match self {
            Kind::BlockPar => KSEED_A,
            Kind::Cache => KSEED_B,
        }
    }

    /// По имени файла: `CacheData.dat` (без учёта регистра) — B, остальные — A.
    pub fn from_file_name(name: &str) -> Self {
        let base = name.rsplit(['\\', '/']).next().unwrap_or(name);
        if base.eq_ignore_ascii_case("CacheData.dat") {
            Kind::Cache
        } else {
            Kind::BlockPar
        }
    }
}

/// ГПСЧ «минимальный стандарт» Парка–Миллера (16807 по модулю 2³¹−1), метод Шраге в знаковой 32-битной арифметике. Шаг — до выдачи байта, поэтому зерно в гамму не попадает.
#[derive(Clone, Copy, Debug)]
pub struct Lehmer {
    state: i32,
}

impl Lehmer {
    pub fn new(seed: i32) -> Self {
        Self { state: seed }
    }

    pub fn state(&self) -> i32 {
        self.state
    }

    /// Следующий байт гаммы: младший байт числа (новое состояние − 1).
    pub fn next_byte(&mut self) -> u8 {
        let s = self.state;
        let mut n = 16807 * (s % 127_773) - 2836 * (s / 127_773);
        // Именно «≤ 0», а не «< 0».
        if n <= 0 {
            n += 0x7FFF_FFFF;
        }
        self.state = n;
        n.wrapping_sub(1) as u8
    }
}

/// XOR буфера с гаммой от зерна `seed`; шифрование и расшифровка — одно и то же.
pub fn xor_keystream(data: &mut [u8], seed: i32) {
    let mut g = Lehmer::new(seed);
    for b in data {
        *b ^= g.next_byte();
    }
}

const fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static CRC_TABLE: [u32; 256] = crc_table();

/// CRC-32 IEEE, как в zlib, с подачей по частям.
#[derive(Clone, Copy, Debug)]
pub struct Crc32(u32);

impl Default for Crc32 {
    fn default() -> Self {
        Self::new()
    }
}

impl Crc32 {
    pub const fn new() -> Self {
        Self(0xFFFF_FFFF)
    }

    pub fn update(&mut self, data: &[u8]) {
        let mut c = self.0;
        for &b in data {
            c = CRC_TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
        }
        self.0 = c;
    }

    pub fn finish(self) -> u32 {
        !self.0
    }
}

/// CRC-32 буфера целиком.
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = Crc32::new();
    c.update(data);
    c.finish()
}

/// Внешняя сумма O по байтам `t` — всему, что лежит в файле после внешнего заголовка.
pub fn outer_sum(t: &[u8]) -> u32 {
    let c1 = crc32(t) ^ K1;
    let mut c = Crc32::new();
    c.update(&c1.to_le_bytes());
    c.update(t);
    c.finish() ^ K2
}

/// Снятая оболочка: заголовки и расшифрованный текст (ещё со `ZL01`).
#[derive(Clone, Debug)]
pub struct Shell {
    /// Есть внешний заголовок.
    pub outer: bool,
    pub outer_sum_ok: bool,
    /// Внутренняя сумма C — CRC-32 расшифрованного текста.
    pub crc: u32,
    /// Зерно гаммы: `S′ ^ Kseed` как int32.
    pub seed: i32,
    /// Расшифрованный текст целиком, вместе с заголовком `ZL01`.
    pub plain: Vec<u8>,
}

impl Shell {
    /// Груз — вход разбора дерева: распакованный ZL01 или, без магии `ZL01`, текст как есть.
    pub fn payload(self) -> Result<Vec<u8>> {
        if is_zl01(&self.plain) {
            unzl01(&self.plain)
        } else {
            Ok(self.plain)
        }
    }
}

fn word(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

pub fn open_shell(bytes: &[u8], kind: Kind) -> Result<Shell> {
    if bytes.len() < 8 {
        return Err(bad(format!("файл короче 8 байт ({})", bytes.len())));
    }
    let outer = u64::from(word(bytes, 0) ^ K1 ^ K2) == (bytes.len() - 8) as u64;
    let start = if outer { 8 } else { 0 };
    if bytes.len() < start + 8 {
        return Err(bad(format!(
            "файл {} байт: нет внутреннего заголовка",
            bytes.len()
        )));
    }
    let outer_sum_ok = outer && outer_sum(&bytes[8..]) == word(bytes, 4);
    let crc = word(bytes, start);
    let seed = (word(bytes, start + 4) ^ kind.seed_key()) as i32;
    let mut plain = bytes[start + 8..].to_vec();
    xor_keystream(&mut plain, seed);
    let got = crc32(&plain);
    if got != crc {
        return Err(bad(format!(
            "CRC-32 расшифрованного {got:08X}, в заголовке {crc:08X}: файл испорчен или не тот формат ({kind:?})"
        )));
    }
    Ok(Shell {
        outer,
        outer_sum_ok,
        crc,
        seed,
        plain,
    })
}

/// Груз файла: снять оболочку и распаковать ZL01. Без `ZL01` груз — расшифрованный текст как есть;
/// `ZL01` с испорченным потоком или чужим размером — ошибка.
pub fn decrypt(bytes: &[u8], kind: Kind) -> Result<Vec<u8>> {
    open_shell(bytes, kind)?.payload()
}

pub fn is_zl01(plain: &[u8]) -> bool {
    plain.starts_with(ZL01)
}

/// Распаковка ZL01: магия, u32 размер, поток zlib (RFC 1950). Распакованный размер обязан совпасть с заявленным.
pub fn unzl01(plain: &[u8]) -> Result<Vec<u8>> {
    if plain.len() < 8 || !is_zl01(plain) {
        return Err(bad("ZL01: нет магии или заголовок короче 8 байт"));
    }
    let size = word(plain, 4) as usize;
    if size > MAX_UNPACKED {
        return Err(bad(format!("ZL01: заявлен размер {size} байт")));
    }
    // Запас в один байт: поток длиннее заявленного не уместится, и это будет видно по статусу.
    let mut out = Vec::with_capacity(size + 1);
    let mut z = Decompress::new(true);
    let st = z
        .decompress_vec(&plain[8..], &mut out, FlushDecompress::Finish)
        .map_err(|e| bad(format!("ZL01: поток zlib испорчен: {e}")))?;
    if st != Status::StreamEnd {
        return Err(bad(format!(
            "ZL01: поток zlib не закончился (распаковано {}, заявлено {size})",
            out.len()
        )));
    }
    if out.len() != size {
        return Err(bad(format!(
            "ZL01: распаковано {} байт, заявлено {size}",
            out.len()
        )));
    }
    Ok(out)
}

/// Сжатие груза в ZL01 (zlib с наилучшим сжатием, заголовок `78 DA`, как в данных игры).
pub fn zl01(payload: &[u8]) -> Vec<u8> {
    let mut head = ZL01.to_vec();
    head.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    let mut z = ZlibEncoder::new(head, Compression::best());
    z.write_all(payload).expect("запись в Vec не отказывает");
    z.finish().expect("запись в Vec не отказывает")
}

/// Обратная операция к [`open_shell`]: зашифровать текст `plain` (уже со `ZL01`, если нужен) зерном `seed` и
/// собрать файл — с внешним заголовком HD (`outer`) или старый, без него.
pub fn seal(plain: &[u8], kind: Kind, seed: i32, outer: bool) -> Vec<u8> {
    let mut inner = Vec::with_capacity(plain.len() + 8);
    inner.extend_from_slice(&crc32(plain).to_le_bytes());
    inner.extend_from_slice(&((seed as u32) ^ kind.seed_key()).to_le_bytes());
    inner.extend_from_slice(plain);
    xor_keystream(&mut inner[8..], seed);
    if !outer {
        return inner;
    }
    let mut out = Vec::with_capacity(inner.len() + 8);
    out.extend_from_slice(&((inner.len() as u32) ^ K1 ^ K2).to_le_bytes());
    out.extend_from_slice(&outer_sum(&inner).to_le_bytes());
    out.extend_from_slice(&inner);
    out
}

/// Файл из груза: сжать ZL01 (если `compress`) и зашифровать ([`seal`]).
pub fn encode(payload: &[u8], kind: Kind, seed: i32, compress: bool, outer: bool) -> Vec<u8> {
    if compress {
        seal(&zl01(payload), kind, seed, outer)
    } else {
        seal(payload, kind, seed, outer)
    }
}
