//! Общие кирпичи разбора `CFG\*.dat`: числа little-endian, строки UTF-16LE с нулём, сравнение имён.

use crate::{Error, Result};
use std::cmp::Ordering;

/// Ошибка формата с пометкой «CFG».
pub(crate) fn bad(msg: impl std::fmt::Display) -> Error {
    Error::Other(format!("CFG: {msg}"))
}

pub(crate) fn cmp_utf16(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        return a.as_bytes().cmp(b.as_bytes());
    }
    a.encode_utf16().cmp(b.encode_utf16())
}

/// Строка в формате файла: коды UTF-16LE и 16-битный ноль.
pub(crate) fn put_str(out: &mut Vec<u8>, s: &str) {
    for u in s.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out.extend_from_slice(&[0, 0]);
}

pub(crate) fn put_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Последовательное чтение буфера; выход за конец — ошибка.
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.remaining() < n {
            return Err(bad(format!(
                "позиция {}: нужно {n} байт, до конца {}",
                self.pos,
                self.remaining()
            )));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn i32(&mut self) -> Result<i32> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Число записей: int32, отрицательное — ошибка.
    pub fn count(&mut self) -> Result<usize> {
        let at = self.pos;
        let n = self.i32()?;
        usize::try_from(n)
            .map_err(|_| bad(format!("позиция {at}: отрицательное число записей {n}")))
    }

    /// Строка UTF-16LE до 16-битного нуля. Нет нуля до конца буфера — ошибка. Непарный суррогат — ошибка: в данных суррогатов нет.
    pub fn string(&mut self) -> Result<String> {
        let at = self.pos;
        let rest = &self.data[self.pos..];
        let (pairs, _) = rest.as_chunks::<2>();
        let Some(len) = pairs.iter().position(|p| *p == [0, 0]) else {
            return Err(bad(format!("позиция {at}: строка без завершающего нуля")));
        };
        let units: Vec<u16> = pairs[..len]
            .iter()
            .map(|p| u16::from_le_bytes(*p))
            .collect();
        self.pos += 2 * (len + 1);
        String::from_utf16(&units)
            .map_err(|_| bad(format!("позиция {at}: непарный суррогат UTF-16")))
    }
}
