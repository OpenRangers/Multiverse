//! Пакет `.pkg` — архив данных игры.
//!
//! Раскладка:
//! - `u32` — смещение корневого каталога (4);
//! - каталог: `u32` (не используется), `u32` число записей, `u32` размер записи (158), затем записи;
//! - запись: `u32` размер в пакете, `u32` размер файла, имя прописными (63 байта, cp1251, с нулём),
//!   имя как есть (63 байта), `u32` вид, `u32` вид (повтор), два `u32` нуля, `u32` смещение, `u32` ноль;
//! - вид 3 — каталог (смещение — его таблица); вид 1 — файл без сжатия: `u32` размер и байты;
//!   вид 2 — сжатый: `u32` длина остатка записи, затем куски `[u32 длина куска]["ZL01"|"ZL02"][u32 размер
//!   распакованного куска][zlib]` (длина куска считает метку, размер и zlib), куски по 64 КБ распакованных до
//!   конца записи.

use crate::{Error, Result};
use flate2::read::ZlibDecoder;
use memmap2::Mmap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

const REC_NAME: usize = 71;
const REC_NAME_LEN: usize = 63;
const REC_KIND: usize = 134;
const REC_OFFSET: usize = 150;
const MIN_REC: usize = 158;

pub const KIND_STORED: u32 = 1;
pub const KIND_ZLIB: u32 = 2;
pub const KIND_DIR: u32 = 3;

/// Пределы против злонамеренного пакета: байт имён всего оглавления и
/// размер одного файла.
const NAMES_MAX: usize = 256 << 20;
const FILE_MAX: usize = 1 << 30;

/// Файл внутри пакета.
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: String,
    /// Размер в пакете.
    pub packed: u32,
    /// Размер файла.
    pub size: u32,
    pub kind: u32,
    pub offset: u32,
}

impl Entry {
    /// Расширение в нижнем регистре, без точки (`gi`, `gai`, …).
    pub fn ext(&self) -> String {
        let name = self.path.rsplit('/').next().unwrap_or("");
        match name.rfind('.') {
            Some(i) => name[i + 1..].to_ascii_lowercase(),
            None => String::new(),
        }
    }
}

pub struct Pkg {
    path: PathBuf,
    map: Mmap,
    entries: Vec<Entry>,
}

fn u32_at(d: &[u8], off: usize) -> Option<u32> {
    d.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn cp1251(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let (s, _, _) = encoding_rs::WINDOWS_1251.decode(&bytes[..end]);
    s.into_owned()
}

impl Pkg {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let file = File::open(&path).map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })?;
        // SAFETY: файл установки только читается; его не меняют, пока движок работает.
        let map = unsafe { Mmap::map(&file) }.map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })?;
        let mut entries = Vec::new();
        let mut left = Limits {
            records: map.len() / MIN_REC,
            names: NAMES_MAX,
        };
        let root =
            u32_at(&map, 0).ok_or_else(|| Error::BadPkg(path.clone(), "короткий файл".into()))?;
        walk(&map, root as usize, "", &mut entries, 0, &mut left)
            .map_err(|e| Error::BadPkg(path.clone(), e))?;
        Ok(Self { path, map, entries })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Подсказка ОС для группы близких файлов, уже упорядоченных по смещению.
    /// Ограничиваем диапазон отображением даже при ошибке в каталоге пакета.
    #[cfg(windows)]
    pub fn prefetch(&self, offset: usize, end: usize) {
        use std::ffi::c_void;
        #[repr(C)]
        struct Range {
            start: *const u8,
            length: usize,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut c_void;
            fn PrefetchVirtualMemory(
                process: *mut c_void,
                count: usize,
                ranges: *const Range,
                flags: u32,
            ) -> i32;
        }
        if let Some(bytes) = self.map.get(offset..end.min(self.map.len()))
            && bytes.len() >= 64 * 1024
        {
            let range = Range {
                start: bytes.as_ptr(),
                length: bytes.len(),
            };
            // SAFETY: только чтение своего отображения. ОС получает один
            // диапазон байт внутри него, файл живёт на протяжении вызова.
            unsafe {
                let _ = PrefetchVirtualMemory(GetCurrentProcess(), 1, &range, 0);
            }
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Содержимое файла.
    pub fn read(&self, e: &Entry) -> Result<Vec<u8>> {
        read_entry(&self.map, e)
            .map_err(|m| Error::BadPkg(self.path.clone(), format!("{}: {m}", e.path)))
    }
}

/// Сколько ещё можно прочесть оглавления. Каждая запись занимает своё место в файле: пройдено больше, чем в него
/// влезает, — каталоги ссылаются на одну таблицу по нескольку раз, и обход рос бы как 2 в степени глубины.
struct Limits {
    records: usize,
    names: usize,
}

fn walk(
    d: &[u8],
    off: usize,
    prefix: &str,
    out: &mut Vec<Entry>,
    depth: u32,
    left: &mut Limits,
) -> std::result::Result<(), String> {
    if depth > 32 {
        return Err("слишком глубокие каталоги".into());
    }
    let n = u32_at(d, off + 4).ok_or("каталог за концом файла")? as usize;
    let rs = u32_at(d, off + 8).ok_or("каталог за концом файла")? as usize;
    if rs < MIN_REC {
        return Err(format!("размер записи {rs} меньше {MIN_REC}"));
    }
    for i in 0..n {
        let r = off + 12 + i * rs;
        let rec = d.get(r..r + MIN_REC).ok_or("запись за концом файла")?;
        let packed = u32_at(rec, 0).unwrap_or(0);
        let size = u32_at(rec, 4).unwrap_or(0);
        let name = cp1251(&rec[REC_NAME..REC_NAME + REC_NAME_LEN]);
        let kind = u32_at(rec, REC_KIND).unwrap_or(0);
        let offset = u32_at(rec, REC_OFFSET).unwrap_or(0);
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        left.records = (left.records.checked_sub(1)).ok_or("каталоги повторяются")?;
        left.names = (left.names.checked_sub(path.len())).ok_or("слишком длинное оглавление")?;
        if kind == KIND_DIR {
            walk(d, offset as usize, &path, out, depth + 1, left)?;
        } else {
            out.push(Entry {
                path,
                packed,
                size,
                kind,
                offset,
            });
        }
    }
    Ok(())
}

fn read_entry(d: &[u8], e: &Entry) -> std::result::Result<Vec<u8>, String> {
    let size = e.size as usize;
    let mut o = e.offset as usize;
    match e.kind {
        KIND_STORED => {
            let n = u32_at(d, o).ok_or("за концом пакета")? as usize;
            if n != size {
                return Err(format!("размер {n} вместо {size}"));
            }
            d.get(o + 4..o + 4 + n)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| "данные за концом пакета".into())
        }
        KIND_ZLIB => {
            if size > FILE_MAX {
                return Err(format!("размер {size} больше {FILE_MAX}"));
            }
            let rest = u32_at(d, o).ok_or("запись за концом пакета")? as usize;
            // Размер — слово оглавления: место сразу — не больше разумного для сжатых байтов.
            let packed = rest.min(d.len().saturating_sub(o));
            let mut out = Vec::with_capacity(size.min(packed.saturating_mul(16)));
            let end = o + 4 + rest;
            o += 4;
            while o < end && out.len() < size {
                let b = u32_at(d, o).ok_or("кусок за концом пакета")? as usize;
                let magic = d.get(o + 4..o + 8).ok_or("кусок за концом пакета")?;
                if magic != b"ZL01" && magic != b"ZL02" {
                    return Err(format!("нет ZL01/ZL02 на 0x{o:x}"));
                }
                if b < 8 || o + 4 + b > end {
                    return Err(format!("кусок неверной длины {b} на 0x{o:x}"));
                }
                let z = d.get(o + 12..o + 4 + b).ok_or("кусок за концом пакета")?;
                let before = out.len();
                ZlibDecoder::new(z)
                    .take((size - out.len()) as u64 + 1)
                    .read_to_end(&mut out)
                    .map_err(|err| format!("zlib на 0x{o:x}: {err}"))?;
                if out.len() > size {
                    return Err(format!("распаковано больше {size}"));
                }
                if out.len() == before {
                    return Err(format!("пустой кусок на 0x{o:x}"));
                }
                o += 4 + b;
            }
            if out.len() != size {
                return Err(format!("распаковано {} вместо {size}", out.len()));
            }
            Ok(out)
        }
        k => Err(format!("неизвестный вид записи {k}")),
    }
}
