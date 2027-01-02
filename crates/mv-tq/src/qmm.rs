//! Формат `.qmm` версий 126 и 127: чтение файла в модель квеста и чистка после загрузки.

use crate::expr::{Prepared, Range, prepare_full, prepare_short};
use thiserror::Error;

/// Ошибка формата с местом в файле.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum FormatError {
    #[error("байт {at}: файл кончился, нужно ещё {need}")]
    Eof { at: usize, need: usize },
    #[error("байт {at}: версия {version} не поддерживается (только 1111111126 и 1111111127)")]
    Version { at: usize, version: i32 },
    #[error("байт {at}: {what} — недопустимо: {value}")]
    Bad {
        at: usize,
        what: &'static str,
        value: i64,
    },
    #[error("после разбора остались байты: {left} с байта {at}")]
    Tail { at: usize, left: usize },
}

/// Версии формата.
pub const V126: i32 = 1_111_111_126;
pub const V127: i32 = 1_111_111_127;

/// Событие: текст, картинка, звук, музыка.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Event {
    pub text: String,
    pub image: String,
    pub sound: String,
    pub music: String,
}

/// Строка показа параметра: значения `от…до` и текст с `<>`.
#[derive(Clone, Debug, PartialEq)]
pub struct ShowLine {
    pub from: i32,
    pub to: i32,
    pub text: String,
}

/// Критичность параметра.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Crit {
    None,
    Fail,
    Win,
    Death,
}

/// Параметр квеста.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub min: i32,
    pub max: i32,
    pub crit: Crit,
    pub show_zero: bool,
    /// Критичен на минимуме (иначе на максимуме).
    pub crit_on_min: bool,
    pub enabled: bool,
    pub money: bool,
    pub name: String,
    pub lines: Vec<ShowLine>,
    pub crit_event: Event,
    /// Начальное значение — диапазон.
    pub start: Range,
}

impl Param {
    /// Некритичные границы.
    pub fn safe_bounds(&self) -> (i64, i64) {
        let c = !matches!(self.crit, Crit::None | Crit::Win);
        let lo = i64::from(self.min) + i64::from(c && self.crit_on_min);
        let hi = i64::from(self.max) - i64::from(c && !self.crit_on_min);
        (lo, hi)
    }
}

/// Вид изменения параметра.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Set,
    Add,
    Percent,
    Expr,
}

/// Список значений или кратных: пустой пропускает всё.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ValueList {
    pub accept: bool,
    pub values: Vec<i32>,
}

impl ValueList {
    /// Значение подходит (`multiple` — список кратных).
    pub fn passes(&self, v: i32, multiple: bool) -> bool {
        if self.values.is_empty() {
            return true;
        }
        let hit = self.values.iter().any(|&x| {
            if multiple {
                x != 0 && i64::from(v) % i64::from(x) == 0
            } else {
                v == x
            }
        });
        hit == self.accept
    }
}

/// Изменение параметра `param` (номер от 1) — у локации; у перехода ещё и ограничение.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub param: usize,
    pub value: i32,
    /// 0 — не трогать, 1 — показать, 2 — скрыть.
    pub show: u8,
    pub kind: ChangeKind,
    pub expr: String,
    /// Выражение вида 3 — короткая подготовка.
    pub prepared: Prepared,
    pub event: Event,
    /// Ограничение перехода: границы и списки (у локации — границы параметра, списки пусты).
    pub min: i32,
    pub max: i32,
    pub values: ValueList,
    pub multiples: ValueList,
}

/// Вид локации.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocKind {
    Normal,
    Start,
    Empty,
    Win,
    Fail,
    Death,
}

/// Локация.
#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub days: i32,
    pub id: i32,
    pub limit: i32,
    pub kind: LocKind,
    pub changes: Vec<Change>,
    /// Не меньше одного события.
    pub events: Vec<Event>,
    pub by_expr: bool,
    pub expr: String,
    /// Выражение выбора события — полная подготовка, параметр по умолчанию 1.
    pub prepared: Prepared,
}

/// Переход.
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub priority: f64,
    pub days: i32,
    pub id: i32,
    pub from: i32,
    pub to: i32,
    pub always_show: bool,
    pub limit: i32,
    pub order: i32,
    pub changes: Vec<Change>,
    pub cond: String,
    /// Условие — полная подготовка, параметр по умолчанию 0.
    pub prepared: Prepared,
    pub label: String,
    pub event: Event,
}

/// Квест: заголовок, параметры (с добавочным `P + 1`), локации, переходы.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quest {
    /// Сертификат внешнего задания. None — нет блока PlanetQuestLic.
    pub certificate: Option<bool>,
    pub version: i32,
    pub races: u8,
    pub immediate: bool,
    pub target_owners: u8,
    pub careers: u8,
    pub player_races: u8,
    pub relation_bonus: i32,
    pub difficulty: i32,
    pub params: Vec<Param>,
    pub success: String,
    pub description: String,
    pub locations: Vec<Location>,
    pub transitions: Vec<Transition>,
}

/// Чтение little-endian полей с местом.
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        if self.at + n > self.b.len() {
            return Err(FormatError::Eof {
                at: self.at,
                need: n,
            });
        }
        let s = &self.b[self.at..self.at + n];
        self.at += n;
        Ok(s)
    }

    fn i32(&mut self) -> Result<i32, FormatError> {
        let s = self.take(4)?;
        Ok(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn u8(&mut self) -> Result<u8, FormatError> {
        Ok(self.take(1)?[0])
    }

    fn f64(&mut self) -> Result<f64, FormatError> {
        let s = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(s);
        Ok(f64::from_le_bytes(a))
    }

    /// Счётчик (не меньше 0 и не больше остатка файла).
    fn count(&mut self, what: &'static str) -> Result<usize, FormatError> {
        let at = self.at;
        let n = self.i32()?;
        if n < 0 || n as usize > self.b.len() {
            return Err(FormatError::Bad {
                at,
                what,
                value: i64::from(n),
            });
        }
        Ok(n as usize)
    }

    /// Текст: строки UTF-16LE, обрезка, склейка через CRLF, обрезка.
    fn text(&mut self) -> Result<String, FormatError> {
        let n = self.count("строк текста")?;
        let mut lines = Vec::with_capacity(n);
        for _ in 0..n {
            let k = self.count("знаков строки")?;
            let raw = self.take(k * 2)?;
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            lines.push(trim(&String::from_utf16_lossy(&units)).to_string());
        }
        Ok(trim(&lines.join("\r\n")).to_string())
    }

    fn event(&mut self) -> Result<Event, FormatError> {
        Ok(Event {
            text: self.text()?,
            image: self.text()?,
            sound: self.text()?,
            music: self.text()?,
        })
    }

    fn list(&mut self) -> Result<ValueList, FormatError> {
        let n = self.count("значений списка")?;
        let accept = self.u8()? != 0;
        let mut values = Vec::with_capacity(n);
        for _ in 0..n {
            values.push(self.i32()?);
        }
        Ok(ValueList { accept, values })
    }
}

/// Обрезка Delphi `Trim`: знаки не больше пробела по краям.
pub fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// Изменение без номера параметра.
fn read_change(r: &mut Reader, param: usize) -> Result<Change, FormatError> {
    let value = r.i32()?;
    let show = r.u8()?;
    let at = r.at;
    let kind = match r.u8()? {
        0 => ChangeKind::Set,
        1 => ChangeKind::Add,
        2 => ChangeKind::Percent,
        3 => ChangeKind::Expr,
        k => {
            return Err(FormatError::Bad {
                at,
                what: "вид изменения",
                value: i64::from(k),
            });
        }
    };
    let expr = r.text()?;
    let event = r.event()?;
    Ok(Change {
        param,
        value,
        show,
        kind,
        prepared: prepare_short(&expr),
        expr,
        event,
        min: 0,
        max: 0,
        values: ValueList::default(),
        multiples: ValueList::default(),
    })
}

fn read_param(r: &mut Reader) -> Result<Param, FormatError> {
    let min = r.i32()?;
    let max = r.i32()?;
    let at = r.at;
    let crit = match r.i32()? {
        0 => Crit::None,
        1 => Crit::Fail,
        2 => Crit::Win,
        3 => Crit::Death,
        c => {
            return Err(FormatError::Bad {
                at,
                what: "критичность",
                value: i64::from(c),
            });
        }
    };
    let show_zero = r.u8()? != 0;
    let crit_on_min = r.u8()? != 0;
    let enabled = r.u8()? != 0;
    let v = r.count("строк показа")?;
    let money = r.u8()? != 0;
    let name = r.text()?;
    let mut lines = Vec::with_capacity(v.max(1));
    for _ in 0..v {
        let from = r.i32()?;
        let to = r.i32()?;
        lines.push(ShowLine {
            from,
            to,
            text: r.text()?,
        });
    }
    if lines.is_empty() {
        lines.push(ShowLine {
            from: min,
            to: max,
            text: String::new(),
        });
    }
    let crit_event = r.event()?;
    let start = Range::parse(&r.text()?);
    Ok(Param {
        min,
        max,
        crit,
        show_zero,
        crit_on_min,
        enabled,
        money,
        name,
        lines,
        crit_event,
        start,
    })
}

fn read_location(r: &mut Reader) -> Result<Location, FormatError> {
    let days = r.i32()?;
    r.i32()?;
    r.i32()?;
    let id = r.i32()?;
    let limit = r.i32()?;
    let at = r.at;
    let kind = match r.u8()? {
        0 => LocKind::Normal,
        1 => LocKind::Start,
        2 => LocKind::Empty,
        3 => LocKind::Win,
        4 => LocKind::Fail,
        5 => LocKind::Death,
        k => {
            return Err(FormatError::Bad {
                at,
                what: "вид локации",
                value: i64::from(k),
            });
        }
    };
    let c = r.count("изменений локации")?;
    let mut changes: Vec<Change> = Vec::new();
    for _ in 0..c {
        let p = r.i32()?;
        let ch = read_change(r, p.max(0) as usize)?;
        // Повтор номера перезаписывает прежнее.
        if let Some(old) = changes.iter_mut().find(|x| x.param == ch.param) {
            *old = ch;
        } else {
            changes.push(ch);
        }
    }
    let e = r.count("событий локации")?;
    let mut events = Vec::with_capacity(e.max(1));
    for _ in 0..e {
        events.push(r.event()?);
    }
    if events.is_empty() {
        events.push(Event::default());
    }
    let by_expr = r.u8()? != 0;
    let expr = r.text()?;
    Ok(Location {
        days,
        id,
        limit,
        kind,
        changes,
        events,
        by_expr,
        prepared: prepare_full(&expr, 1),
        expr,
    })
}

/// Запись параметра `p` перехода: первая встреча создаёт её с границами параметра.
fn record<'c>(changes: &'c mut Vec<Change>, params: &[Param], p: usize) -> &'c mut Change {
    if let Some(i) = changes.iter().position(|x| x.param == p) {
        return &mut changes[i];
    }
    let (min, max) = params
        .get(p.wrapping_sub(1))
        .map_or((0, 0), |x| (x.min, x.max));
    changes.push(Change {
        param: p,
        value: 0,
        show: 0,
        kind: ChangeKind::Add,
        expr: String::new(),
        prepared: Prepared::Empty,
        event: Event::default(),
        min,
        max,
        values: ValueList::default(),
        multiples: ValueList::default(),
    });
    changes.last_mut().unwrap()
}

fn read_transition(r: &mut Reader, params: &[Param]) -> Result<Transition, FormatError> {
    let mut priority = r.f64()?;
    if priority.is_nan() {
        priority = 0.0;
    }
    let days = r.i32()?;
    let id = r.i32()?;
    let from = r.i32()?;
    let to = r.i32()?;
    let always_show = r.u8()? != 0;
    let limit = r.i32()?;
    let order = r.i32()?;
    let mut changes: Vec<Change> = Vec::new();
    let k = r.count("ограничений перехода")?;
    for _ in 0..k {
        let p = r.i32()?.max(0) as usize;
        let min = r.i32()?;
        let max = r.i32()?;
        let values = r.list()?;
        let multiples = r.list()?;
        let rec = record(&mut changes, params, p);
        rec.min = min;
        rec.max = max;
        rec.values = values;
        rec.multiples = multiples;
    }
    let c = r.count("изменений перехода")?;
    for _ in 0..c {
        let p = r.i32()?.max(0) as usize;
        let ch = read_change(r, p)?;
        let rec = record(&mut changes, params, p);
        rec.value = ch.value;
        rec.show = ch.show;
        rec.kind = ch.kind;
        rec.expr = ch.expr;
        rec.prepared = ch.prepared;
        rec.event = ch.event;
    }
    let cond = r.text()?;
    let label = r.text()?;
    let event = r.event()?;
    Ok(Transition {
        priority,
        days,
        id,
        from,
        to,
        always_show,
        limit,
        order,
        changes,
        prepared: prepare_full(&cond, 0),
        cond,
        label,
        event,
    })
}

impl Quest {
    /// Разбор файла `.qmm` с чисткой; байты после разбора — ошибка.
    pub fn parse(b: &[u8]) -> Result<Quest, FormatError> {
        let mut r = Reader { b, at: 0 };
        let version = r.i32()?;
        if version != V126 && version != V127 {
            return Err(FormatError::Version { at: 0, version });
        }
        if version >= V127 {
            r.i32()?;
            r.i32()?;
            r.text()?;
        }
        let races = r.u8()?;
        let immediate = r.u8()? != 0;
        let target_owners = r.u8()?;
        let careers = r.u8()?;
        let player_races = r.u8()?;
        let relation_bonus = r.i32()?;
        for _ in 0..5 {
            r.i32()?;
        }
        let difficulty = r.i32()?;
        let p = r.count("параметров")?;
        let mut params = Vec::with_capacity(p + 1);
        for _ in 0..p {
            params.push(read_param(&mut r)?);
        }
        for _ in 0..7 {
            r.text()?;
        }
        let l = r.count("локаций")?;
        let t = r.count("переходов")?;
        let success = r.text()?;
        let description = r.text()?;
        // Добавочный параметр `P + 1` — пустой и выключенный.
        params.push(Param {
            min: 0,
            max: 0,
            crit: Crit::None,
            show_zero: false,
            crit_on_min: false,
            enabled: false,
            money: false,
            name: String::new(),
            lines: vec![ShowLine {
                from: 0,
                to: 0,
                text: String::new(),
            }],
            crit_event: Event::default(),
            start: Range::default(),
        });
        let mut locations = Vec::with_capacity(l);
        for _ in 0..l {
            locations.push(read_location(&mut r)?);
        }
        let mut transitions = Vec::with_capacity(t);
        for _ in 0..t {
            transitions.push(read_transition(&mut r, &params)?);
        }
        if r.at != b.len() {
            return Err(FormatError::Tail {
                at: r.at,
                left: b.len() - r.at,
            });
        }
        let mut q = Quest {
            certificate: None,
            version,
            races,
            immediate,
            target_owners,
            careers,
            player_races,
            relation_bonus,
            difficulty,
            params,
            success,
            description,
            locations,
            transitions,
        };
        q.clean();
        Ok(q)
    }

    /// Чистка после загрузки.
    fn clean(&mut self) {
        let n = self.params.len();
        let params = &self.params;
        let noop = |c: &Change| {
            c.show == 0
                && match c.kind {
                    ChangeKind::Expr => c.expr.is_empty(),
                    ChangeKind::Add | ChangeKind::Percent => c.value == 0,
                    ChangeKind::Set => false,
                }
        };
        for l in &mut self.locations {
            l.changes.retain(|c| (1..=n).contains(&c.param) && !noop(c));
        }
        for t in &mut self.transitions {
            t.changes.retain(|c| {
                if !(1..=n).contains(&c.param) {
                    return false;
                }
                let (lo, hi) = params[c.param - 1].safe_bounds();
                let open = i64::from(c.min) <= lo
                    && i64::from(c.max) >= hi
                    && c.values.values.is_empty()
                    && c.multiples.values.is_empty();
                !(noop(c) && open)
            });
        }
    }

    /// Локация по id.
    pub fn location(&self, id: i32) -> Option<usize> {
        self.locations.iter().position(|l| l.id == id)
    }
}
