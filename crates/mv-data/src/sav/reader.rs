//! Курсор по байтам с примитивами формата.

use super::{Error, Result};

/// Предел числа записей любого списка.
pub const MAX_LIST: usize = 10_000;
/// Записей всех списков файла вместе: пустая строка — два байта в файле и десятки в памяти.
const MAX_TOTAL: usize = 2_000_000;

pub(crate) struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
    part: &'static str,
    /// Записей всех списков, прочитанных до сих пор ([`MAX_TOTAL`]).
    total: usize,
}

impl<'a> Reader<'a> {
    /// `part` — как называть читаемый кусок в тексте ошибки («файл», «состояние», «фильм»).
    pub fn new(buf: &'a [u8], part: &'static str) -> Self {
        Self {
            buf,
            pos: 0,
            part,
            total: 0,
        }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    /// До `n` ближайших байт без сдвига курсора.
    pub fn peek(&self, n: usize) -> &'a [u8] {
        &self.buf[self.pos..self.buf.len().min(self.pos + n)]
    }

    pub fn fail<T>(&self, msg: impl Into<String>) -> Result<T> {
        Err(Error::Format {
            part: self.part,
            offset: self.pos,
            msg: msg.into(),
        })
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.remaining() {
            return self.fail(format!(
                "нужно {n} байт, осталось {} (конец данных)",
                self.remaining()
            ));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn skip(&mut self, n: usize) -> Result<()> {
        self.take(n).map(|_| ())
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn bool(&mut self) -> Result<bool> {
        Ok(self.u8()? != 0)
    }

    pub fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }

    /// `id`: 0 — «нет объекта».
    pub fn id(&mut self) -> Result<u32> {
        self.u32()
    }

    /// `f32`; NaN игра при чтении заменяет нулём — здесь так же.
    pub fn f32(&mut self) -> Result<f32> {
        let v = f32::from_bits(self.u32()?);
        Ok(if v.is_nan() { 0.0 } else { v })
    }

    /// `f64` как есть.
    pub fn f64(&mut self) -> Result<f64> {
        let lo = u64::from(self.u32()?);
        let hi = u64::from(self.u32()?);
        Ok(f64::from_bits(lo | (hi << 32)))
    }

    /// `wstr`: коды UTF-16LE до нулевого кода; строка без нуля до конца данных — ошибка.
    pub fn wstr(&mut self) -> Result<String> {
        let rest = &self.buf[self.pos..];
        let mut units = Vec::new();
        let mut i = 0;
        loop {
            if i + 2 > rest.len() {
                return self.fail("строка wstr без завершающего нуля");
            }
            let u = u16::from_le_bytes([rest[i], rest[i + 1]]);
            i += 2;
            if u == 0 {
                break;
            }
            units.push(u);
        }
        self.pos += i;
        Ok(String::from_utf16_lossy(&units))
    }

    /// `optstr`: `bool`, и только если истина — `wstr`.
    pub fn optstr(&mut self) -> Result<String> {
        if self.bool()? {
            self.wstr()
        } else {
            Ok(String::new())
        }
    }

    pub fn skip_wstr(&mut self) -> Result<()> {
        self.wstr().map(|_| ())
    }

    /// `module`: `i32` номер и (при номере > 0) `u32` хэш; номер ≤ 0 — модуля нет.
    pub fn module(&mut self) -> Result<Option<super::model::Module>> {
        let index = self.i32()?;
        if index > 0 {
            let hash = self.u32()?;
            Ok(Some(super::model::Module { index, hash }))
        } else {
            Ok(None)
        }
    }

    /// `target`: `u8` вид (0–4), при ненулевом — `u32` id.
    /// Ссылка «с видом»: вид 0…4 и id (0 — нет).
    pub fn target(&mut self) -> Result<(u8, u32)> {
        let k = self.u8()?;
        if k > 4 {
            return self.fail(format!("цель: вид {k} больше 4"));
        }
        let id = if k != 0 { self.u32()? } else { 0 };
        Ok((k, id))
    }

    fn check_count(&mut self, n: usize, what: &str) -> Result<usize> {
        if n > MAX_LIST {
            return self.fail(format!("{what}: число записей {n} больше {MAX_LIST}"));
        }
        self.total += n;
        if self.total > MAX_TOTAL {
            return self.fail(format!("записей в списках файла больше {MAX_TOTAL}"));
        }
        Ok(n)
    }

    /// Число записей `list16`.
    pub fn n16(&mut self) -> Result<usize> {
        let n = usize::from(self.u16()?);
        self.check_count(n, "list16")
    }

    /// Число записей `list32` (знаковое; отрицательное — ошибка).
    pub fn n32(&mut self) -> Result<usize> {
        let n = self.i32()?;
        if n < 0 {
            return self.fail(format!("list32: отрицательное число записей {n}"));
        }
        self.check_count(n as usize, "list32")
    }

    /// Число записей `list32u`.
    pub fn n32u(&mut self) -> Result<usize> {
        let n = self.u32()? as usize;
        self.check_count(n, "list32u")
    }

    /// Число записей `list8`.
    pub fn n8(&mut self) -> Result<usize> {
        Ok(usize::from(self.u8()?))
    }

    /// `blob`: `u32` длина и байты.
    pub fn blob(&mut self) -> Result<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }

    /// `list16<u8>`.
    pub fn bytes16(&mut self) -> Result<Vec<u8>> {
        let n = self.n16()?;
        Ok(self.take(n)?.to_vec())
    }
}
