mod item;
mod ship;
mod state;

pub use item::*;
pub use ship::*;
pub use state::*;

use super::reader::{MAX_LIST, Reader};
use super::{Error, Result, ShotTypes, VERSION, unpack};
use crate::cfg::{crc32, xor_keystream, zl01};

/// Как записан размер списка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    /// `u8`.
    N8,
    /// `u16`.
    N16,
    /// `i32`, отрицательное — ошибка.
    N32,
    /// `u32`.
    N32u,
}

/// Что нужно описанию полей сверх самих байтов: правило боезапаса орудий и таблица своих орудий модов.
#[derive(Clone, Debug, Default)]
pub struct Ctx {
    pub shots: ShotTypes,
    pub custom: Vec<(String, u8)>,
}

impl Ctx {
    /// Есть ли боезапас у орудия вида `kind` (у своего орудия — по имени из таблицы корня).
    pub fn has_ammo(&self, kind: u8, name: &str) -> std::result::Result<bool, String> {
        if kind == super::shot::CUSTOM_WEAPON {
            return match self.custom.iter().find(|w| w.0 == name) {
                Some(w) => Ok(super::shot::custom_shot_has_ammo(w.1)),
                None => Err(format!(
                    "своё орудие «{name}» не найдено в таблице корня сейва"
                )),
            };
        }
        Ok(self.shots.has_ammo(kind))
    }
}

/// Направление обмена: чтение заполняет поля, запись выводит их.
pub trait Io {
    fn reading(&self) -> bool;
    fn u8(&mut self, v: &mut u8) -> Result<()>;
    fn u16(&mut self, v: &mut u16) -> Result<()>;
    fn u32(&mut self, v: &mut u32) -> Result<()>;
    fn wstr(&mut self, v: &mut String) -> Result<()>;
    /// `n` байт как есть (при записи — весь `v`, `n` не смотрится).
    fn raw(&mut self, v: &mut Vec<u8>, n: usize) -> Result<()>;
    /// Размер списка: при чтении — из файла (с проверкой предела), при записи — `n`.
    fn count(&mut self, n: &mut usize, kind: Count) -> Result<()>;
    fn ctx(&mut self) -> &mut Ctx;
    /// Ошибка формата в текущем месте.
    fn fail(&self, msg: String) -> Error;
}

/// Поле или запись, которые читаются и пишутся одним описанием.
pub trait Field {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()>;
}

impl Field for u8 {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        io.u8(self)
    }
}

impl Field for u16 {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        io.u16(self)
    }
}

impl Field for u32 {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        io.u32(self)
    }
}

impl Field for i32 {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        let mut v = *self as u32;
        io.u32(&mut v)?;
        *self = v as i32;
        Ok(())
    }
}

/// `f32` побитно: NaN остаётся NaN с тем же содержимым (разбор импорта заменяет его нулём — здесь нельзя).
impl Field for f32 {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        let mut v = self.to_bits();
        io.u32(&mut v)?;
        *self = f32::from_bits(v);
        Ok(())
    }
}

impl Field for f64 {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        let bits = self.to_bits();
        let mut lo = bits as u32;
        let mut hi = (bits >> 32) as u32;
        io.u32(&mut lo)?;
        io.u32(&mut hi)?;
        *self = f64::from_bits(u64::from(lo) | (u64::from(hi) << 32));
        Ok(())
    }
}

/// `bool` — байт 0 или 1; иной байт при чтении — ошибка (запись дала бы другой файл).
impl Field for bool {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        let mut b = u8::from(*self);
        io.u8(&mut b)?;
        if b > 1 {
            return Err(io.fail(format!("bool: байт {b}")));
        }
        *self = b != 0;
        Ok(())
    }
}

impl Field for String {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        io.wstr(self)
    }
}

impl<T: Field, const N: usize> Field for [T; N] {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        for x in self {
            x.io(io)?;
        }
        Ok(())
    }
}

macro_rules! tuple_field {
    ($($t:ident $i:tt),+) => {
        impl<$($t: Field),+> Field for ($($t,)+) {
            fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
                $(self.$i.io(io)?;)+
                Ok(())
            }
        }
    };
}
tuple_field!(A 0, B 1);
tuple_field!(A 0, B 1, C 2);
tuple_field!(A 0, B 1, C 2, D 3);
tuple_field!(A 0, B 1, C 2, D 3, E 4);

/// Список с размером вида `C`.
fn list_io<I: Io, T: Field + Default>(io: &mut I, v: &mut Vec<T>, kind: Count) -> Result<()> {
    let mut n = v.len();
    io.count(&mut n, kind)?;
    if io.reading() {
        v.clear();
        v.reserve(n);
        for _ in 0..n {
            let mut x = T::default();
            x.io(io)?;
            v.push(x);
        }
    } else {
        for x in v {
            x.io(io)?;
        }
    }
    Ok(())
}

macro_rules! list_type {
    ($(#[$m:meta])* $name:ident, $kind:expr) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name<T>(pub Vec<T>);

        impl<T> Default for $name<T> {
            fn default() -> Self {
                Self(Vec::new())
            }
        }

        impl<T: Field + Default> Field for $name<T> {
            fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
                list_io(io, &mut self.0, $kind)
            }
        }

        impl<T> std::ops::Deref for $name<T> {
            type Target = Vec<T>;
            fn deref(&self) -> &Vec<T> {
                &self.0
            }
        }

        impl<T> std::ops::DerefMut for $name<T> {
            fn deref_mut(&mut self) -> &mut Vec<T> {
                &mut self.0
            }
        }
    };
}
list_type!(
    /// `list8<T>`.
    L8,
    Count::N8
);
list_type!(
    /// `list16<T>`.
    L16,
    Count::N16
);
list_type!(
    /// `list32<T>` (знаковый размер).
    L32,
    Count::N32
);
list_type!(
    /// `list32u<T>`.
    L32u,
    Count::N32u
);

/// `optstr`: `bool`, и только если истина — `wstr` (пустая строка с признаком и «нет строки» различаются).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OptStr(pub Option<String>);

impl Field for OptStr {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        let mut has = self.0.is_some();
        has.io(io)?;
        if has {
            let s = self.0.get_or_insert_with(String::new);
            s.io(io)?;
        } else {
            self.0 = None;
        }
        Ok(())
    }
}

/// `blob`: `u32` длина и байты.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Blob(pub Vec<u8>);

impl Field for Blob {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        let mut n = self.0.len() as u32;
        io.u32(&mut n)?;
        io.raw(&mut self.0, n as usize)
    }
}

/// `N` байт подряд.
#[derive(Clone, Debug, PartialEq)]
pub struct Bytes<const N: usize>(pub [u8; N]);

impl<const N: usize> Default for Bytes<N> {
    fn default() -> Self {
        Self([0; N])
    }
}

impl<const N: usize> Field for Bytes<N> {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.0.io(io)
    }
}

/// `module`: `i32` номер и, только при номере > 0, `u32` хэш.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Module {
    pub index: i32,
    pub hash: u32,
}

impl Field for Module {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.index.io(io)?;
        if self.index > 0 {
            self.hash.io(io)?;
        } else if io.reading() {
            self.hash = 0;
        }
        Ok(())
    }
}

/// `target`: `u8` вид 0…4 и, при ненулевом виде, `u32` id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub kind: u8,
    pub id: u32,
}

impl Field for Target {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.kind.io(io)?;
        if self.kind > 4 {
            return Err(io.fail(format!("цель: вид {} больше 4", self.kind)));
        }
        if self.kind != 0 {
            self.id.io(io)?;
        } else if io.reading() {
            self.id = 0;
        }
        Ok(())
    }
}

/// Запись: структура с полями по порядку файла и описанием `io` по ним.
macro_rules! record {
    ($(#[$m:meta])* pub struct $name:ident { $($(#[$fm:meta])* $f:ident : $t:ty,)* }) => {
        $(#[$m])*
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct $name { $($(#[$fm])* pub $f: $t,)* }

        impl $crate::sav::raw::Field for $name {
            fn io<I: $crate::sav::raw::Io>(&mut self, io: &mut I) -> $crate::sav::Result<()> {
                $( $crate::sav::raw::Field::io(&mut self.$f, io)?; )*
                Ok(())
            }
        }
    };
}
pub(crate) use record;

pub struct In<'a> {
    r: Reader<'a>,
    ctx: Ctx,
}

impl<'a> In<'a> {
    pub fn new(buf: &'a [u8], part: &'static str, shots: &ShotTypes) -> Self {
        Self {
            r: Reader::new(buf, part),
            ctx: Ctx {
                shots: shots.clone(),
                custom: Vec::new(),
            },
        }
    }

    pub fn remaining(&self) -> usize {
        self.r.remaining()
    }
}

impl Io for In<'_> {
    fn reading(&self) -> bool {
        true
    }

    fn u8(&mut self, v: &mut u8) -> Result<()> {
        *v = self.r.u8()?;
        Ok(())
    }

    fn u16(&mut self, v: &mut u16) -> Result<()> {
        *v = self.r.u16()?;
        Ok(())
    }

    fn u32(&mut self, v: &mut u32) -> Result<()> {
        *v = self.r.u32()?;
        Ok(())
    }

    fn wstr(&mut self, v: &mut String) -> Result<()> {
        let start = self.r.pos();
        let mut units = Vec::new();
        loop {
            let u = self.r.u16().map_err(|_| Error::Format {
                part: "состояние",
                offset: start,
                msg: "строка wstr без завершающего нуля".into(),
            })?;
            if u == 0 {
                break;
            }
            units.push(u);
        }
        *v = String::from_utf16(&units)
            .map_err(|_| self.fail("строка wstr с одиночным суррогатом".into()))?;
        Ok(())
    }

    fn raw(&mut self, v: &mut Vec<u8>, n: usize) -> Result<()> {
        *v = self.r.take(n)?.to_vec();
        Ok(())
    }

    fn count(&mut self, n: &mut usize, kind: Count) -> Result<()> {
        *n = match kind {
            Count::N8 => self.r.n8()?,
            Count::N16 => self.r.n16()?,
            Count::N32 => self.r.n32()?,
            Count::N32u => self.r.n32u()?,
        };
        Ok(())
    }

    fn ctx(&mut self) -> &mut Ctx {
        &mut self.ctx
    }

    fn fail(&self, msg: String) -> Error {
        match self.r.fail::<()>(msg) {
            Err(e) => e,
            Ok(()) => unreachable!(),
        }
    }
}

pub struct Out {
    pub buf: Vec<u8>,
    ctx: Ctx,
}

impl Out {
    pub fn new(shots: &ShotTypes) -> Self {
        Self {
            buf: Vec::new(),
            ctx: Ctx {
                shots: shots.clone(),
                custom: Vec::new(),
            },
        }
    }
}

impl Io for Out {
    fn reading(&self) -> bool {
        false
    }

    fn u8(&mut self, v: &mut u8) -> Result<()> {
        self.buf.push(*v);
        Ok(())
    }

    fn u16(&mut self, v: &mut u16) -> Result<()> {
        self.buf.extend_from_slice(&v.to_le_bytes());
        Ok(())
    }

    fn u32(&mut self, v: &mut u32) -> Result<()> {
        self.buf.extend_from_slice(&v.to_le_bytes());
        Ok(())
    }

    fn wstr(&mut self, v: &mut String) -> Result<()> {
        if v.contains('\0') {
            return Err(self.fail(format!("строка с нулевым кодом внутри: «{v}»")));
        }
        for u in v.encode_utf16().chain([0]) {
            self.buf.extend_from_slice(&u.to_le_bytes());
        }
        Ok(())
    }

    fn raw(&mut self, v: &mut Vec<u8>, _n: usize) -> Result<()> {
        self.buf.extend_from_slice(v);
        Ok(())
    }

    fn count(&mut self, n: &mut usize, kind: Count) -> Result<()> {
        let max = match kind {
            Count::N8 => usize::from(u8::MAX),
            Count::N16 => usize::from(u16::MAX).min(MAX_LIST),
            Count::N32 | Count::N32u => MAX_LIST,
        };
        if *n > max {
            return Err(self.fail(format!("список из {n} записей, предел {max}")));
        }
        match kind {
            Count::N8 => self.buf.push(*n as u8),
            Count::N16 => self.buf.extend_from_slice(&(*n as u16).to_le_bytes()),
            Count::N32 | Count::N32u => self.buf.extend_from_slice(&(*n as u32).to_le_bytes()),
        }
        Ok(())
    }

    fn ctx(&mut self) -> &mut Ctx {
        &mut self.ctx
    }

    fn fail(&self, msg: String) -> Error {
        Error::Format {
            part: "запись состояния",
            offset: self.buf.len(),
            msg,
        }
    }
}

/// Состояние из байтов: должно кончиться ровно на последнем байте.
pub fn read_state(state: &[u8], shots: &ShotTypes) -> Result<RawState> {
    let mut io = In::new(state, "состояние", shots);
    let mut s = RawState::default();
    s.io(&mut io)?;
    if io.remaining() != 0 {
        return Err(io.fail(format!(
            "состояние разобрано не до конца: осталось {} байт",
            io.remaining()
        )));
    }
    Ok(s)
}

/// Байты состояния.
pub fn write_state(state: &RawState, shots: &ShotTypes) -> Result<Vec<u8>> {
    let mut io = Out::new(shots);
    let mut s = state.clone();
    s.io(&mut io)?;
    Ok(io.buf)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawSave {
    /// Восемь строк заголовка: `RSG`, версия, описание, день, деньги, имя игрока, раса, `EZ`.
    pub header: [String; 8],
    /// Два блока превью как в файле (обычно ZL01); пустой — превью нет.
    pub previews: [Vec<u8>; 2],
    /// Зерно гаммы конверта.
    pub seed: i32,
    /// Состояние сжато ZL01.
    pub zl01: bool,
    pub state: RawState,
    /// Блок фильма как в файле: всё после конверта.
    pub film: Vec<u8>,
}

impl RawSave {
    /// Разобрать файл. `shots` — правило боезапаса.
    pub fn parse(bytes: &[u8], shots: &ShotTypes) -> Result<RawSave> {
        // Оболочка проверяется разбором (подпись, версия, CRC, ZL01); строки заголовка — как в файле (день и деньги
        // разбор хранит числами).
        Self::from_unpacked(bytes, &unpack(bytes)?, shots)
    }

    fn from_unpacked(bytes: &[u8], un: &super::Unpacked, shots: &ShotTypes) -> Result<RawSave> {
        let mut io = In::new(bytes, "файл", shots);
        let mut header: [String; 8] = Default::default();
        for s in &mut header {
            io.wstr(s)?;
        }
        let l = &un.layout;
        let previews = [0, 1].map(|i| {
            let p = l.previews[i];
            bytes[p.len_offset + 4..p.len_offset + 4 + p.len].to_vec()
        });
        Ok(RawSave {
            header,
            previews,
            seed: l.seed,
            zl01: l.state_declared.is_some(),
            state: read_state(&un.state, shots)?,
            film: bytes[l.film_offset..].to_vec(),
        })
    }

    /// Собрать файл.
    pub fn to_bytes(&self, shots: &ShotTypes) -> Result<Vec<u8>> {
        let state = write_state(&self.state, shots)?;
        let mut plain = if self.zl01 { zl01(&state) } else { state };
        let crc = crc32(&plain);
        xor_keystream(&mut plain, self.seed);
        let mut out = Out::new(shots);
        for s in &self.header {
            let mut s = s.clone();
            out.wstr(&mut s)?;
        }
        for p in &self.previews {
            let mut b = Blob(p.clone());
            b.io(&mut out)?;
        }
        let mut buf = out.buf;
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(&self.seed.to_le_bytes());
        buf.extend_from_slice(&(plain.len() as u32).to_le_bytes());
        buf.extend_from_slice(&plain);
        buf.extend_from_slice(&self.film);
        Ok(buf)
    }
}

/// Версия формата, которую пишет [`RawSave::to_bytes`] (берётся из заголовка; другой разбор не примет).
pub const WRITE_VERSION: u32 = VERSION;

pub fn roundtrip(bytes: &[u8], shots: &ShotTypes) -> std::result::Result<(), String> {
    let un = unpack(bytes).map_err(|e| e.to_string())?;
    check_unpacked(bytes, un, shots)
}

fn check_unpacked(
    bytes: &[u8],
    un: super::Unpacked,
    shots: &ShotTypes,
) -> std::result::Result<(), String> {
    let raw = RawSave::from_unpacked(bytes, &un, shots).map_err(|e| e.to_string())?;
    let state = write_state(&raw.state, shots).map_err(|e| format!("запись: {e}"))?;
    if state != un.state {
        let at = state
            .iter()
            .zip(&un.state)
            .position(|(a, b)| a != b)
            .unwrap_or(state.len().min(un.state.len()));
        return Err(format!(
            "состояние не совпало: длина {} против {}, первое расхождение на байте {at}",
            state.len(),
            un.state.len()
        ));
    }
    drop(state);
    let file = raw.to_bytes(shots).map_err(|e| format!("сборка: {e}"))?;
    let again = unpack(&file).map_err(|e| format!("собранный файл: {e}"))?;
    let raw2 =
        RawSave::from_unpacked(&file, &again, shots).map_err(|e| format!("собранный файл: {e}"))?;
    if again.state != un.state || raw2.film != raw.film || raw2.header != raw.header {
        return Err("собранный файл: состояние, фильм или заголовок не те".into());
    }
    drop((raw, raw2, un));
    super::Save::from_unpacked(again, shots).map_err(|e| format!("собранный файл, разбор: {e}"))?;
    Ok(())
}

/// Итог [`roundtrip_dir`].
#[derive(Debug, Default)]
pub struct RoundtripReport {
    pub total: usize,
    pub ok: usize,
    pub not_save: usize,
    pub failed: Vec<(std::path::PathBuf, String)>,
}

/// [`roundtrip`] по всем `*.sav` под `dir` (рекурсивно) в несколько потоков.
pub fn roundtrip_dir(dir: &std::path::Path, shots: &ShotTypes) -> std::io::Result<RoundtripReport> {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let mut files = Vec::new();
    super::check::collect(dir, &mut files)?;
    let next = AtomicUsize::new(0);
    let rep = Mutex::new(RoundtripReport {
        total: files.len(),
        ..RoundtripReport::default()
    });
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = files.get(i) else { break };
                    let res = std::fs::read(path)
                        .map_err(|e| e.to_string())
                        .and_then(|b| match unpack(&b) {
                            Err(Error::NotSave(_)) => Ok(false),
                            Err(e) => Err(e.to_string()),
                            Ok(un) => check_unpacked(&b, un, shots).map(|()| true),
                        });
                    let mut r = rep.lock().expect("итог");
                    match res {
                        Ok(true) => r.ok += 1,
                        Ok(false) => r.not_save += 1,
                        Err(e) => r.failed.push((path.clone(), e)),
                    }
                }
            });
        }
    });
    let mut r = rep.into_inner().expect("итог");
    r.failed.sort();
    Ok(r)
}
