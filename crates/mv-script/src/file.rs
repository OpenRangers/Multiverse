//! Файл скрипта `.scr`: шапка, пролог (общие переменные и код), тело — локальные переменные,
//! созвездия, звёзды, точки, предметы, группы, отношения групп, три блока кода, состояния, диалоги, реплики, ответы.
//! Версии 5…8; у 5 и 6 в нескольких записях лишние поля, у 5 нет третьего блока кода. Код хранится текстом.

use crate::value::{Value, Var};
use crate::{Result, ScriptError};
use serde::{Deserialize, Serialize};

/// Звезда скрипта: имя-переменная, созвездие, флаги, условия расстояний, планеты, число требований к кораблям.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScrStar {
    pub name: String,
    pub constellation: i32,
    pub no_enemies: bool,
    pub protect: bool,
    /// Условия расстояний: другая звезда, мин., макс., «нужна чёрная дыра».
    pub distances: Vec<(i32, i32, i32, bool)>,
    pub planets: Vec<ScrPlanet>,
    pub ship_needs: usize,
    /// Требования к кораблям в звезде (их `ship_needs`).
    #[serde(default)]
    pub needs: Vec<ScrNeed>,
}

/// Отбор кораблей: число, маски владельцев и видов,
/// «только игрок», скорость, оружие (1 — есть, 2 — нет), мин. уровень захвата, мин. свободное место, статусы торговца,
/// воина, пирата (мин., макс.), сила «в лучшем рейнджере», имена станций.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScrNeed {
    pub count: i32,
    pub owners: u32,
    pub kinds: u32,
    pub only_player: bool,
    pub speed: (i32, i32),
    pub weapon: i32,
    pub hook: i32,
    pub free: i32,
    pub statuses: [i32; 6],
    pub strength: (f32, f32),
    pub stations: String,
}

/// Точка скрипта: имя, звезда-начало (переменная), вид 0…6 и данные по виду — угол, масштаб, радиус, цель
/// (планета, звезда, предмет, группа или переменная X) и переменная Y.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScrPlace {
    pub name: String,
    pub star: String,
    pub kind: i32,
    pub angle: f32,
    pub scale: f32,
    pub radius: i32,
    pub target: String,
    pub var_y: String,
}

/// Предмет скрипта: имя, переменная места, вид описания, тип, вес, уровень, ещё одно значение, владелец, блок
/// конфигурации.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScrItem {
    pub name: String,
    pub place: String,
    pub kind: i32,
    pub typ: i32,
    pub weight: i32,
    pub level: i32,
    pub extra: i32,
    pub owner: i32,
    pub config: String,
}

/// Планета звезды скрипта: имя, маски расы, владельца, экономики, правления, орбита в процентах, текст.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScrPlanet {
    pub name: String,
    pub masks: [u32; 4],
    pub orbit: (i32, i32),
    pub text: String,
}

/// Группа кораблей: имя, планета, начальное состояние, маски, число кораблей, «в группе игрок», описание.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScrGroup {
    pub name: String,
    pub planet: String,
    pub state: i32,
    pub owners: u32,
    pub kinds: u32,
    pub count: (i32, i32),
    pub player: bool,
    pub text: String,
    pub stations: String,
    /// Отбор кораблей группы: скорость, оружие, захват, место, статусы, сила (`count`, `owners`, `kinds`, `stations`
    /// — те же, что выше; `only_player` не используется).
    #[serde(default)]
    pub need: ScrNeed,
    /// Наибольшее удаление корабля от планеты группы.
    #[serde(default)]
    pub max_dist: i32,
}

/// Состояние: вид (0 стоит … 5 обычный ИИ), цель, враги, предмет, четыре блока кода.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScrState {
    pub name: String,
    pub kind: i32,
    pub target: String,
    pub enemies: Vec<String>,
    pub item: String,
    pub pick_near: bool,
    /// Текст состояния (код) или имя диалога.
    pub text: String,
    pub action: String,
    pub enter: String,
    pub day: String,
}

/// Диалог, реплика или ответ: имя и код; у ответа ещё код по выбору.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScrDialog {
    pub name: String,
    pub code: String,
    pub choose: String,
}

/// Запись отношений групп: номера групп, отношения 1 → 2 и 2 → 1 (уровни 0…4; 5 — «не задавать»), границы
/// баланса сил.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScrRelation {
    pub g1: i32,
    pub g2: i32,
    pub rel12: i32,
    pub rel21: i32,
    pub min: f32,
    pub max: f32,
}

/// Разобранный файл.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScrFile {
    pub version: u32,
    pub globals: Vec<Var>,
    pub global_code: String,
    pub locals: Vec<Var>,
    pub constellations: i32,
    pub stars: Vec<ScrStar>,
    /// Точки и предметы — имена (данные первой волне не нужны); отношения групп — число записей.
    pub places: Vec<String>,
    pub items: Vec<String>,
    /// Описания предметов по порядку `items`.
    #[serde(default)]
    pub item_defs: Vec<ScrItem>,
    /// Описания точек по порядку `places`.
    #[serde(default)]
    pub place_defs: Vec<ScrPlace>,
    pub groups: Vec<ScrGroup>,
    pub relations: usize,
    /// Записи отношений групп по порядку файла.
    #[serde(default)]
    pub relation_defs: Vec<ScrRelation>,
    /// Начальный код, код дня, третий блок (с версии 6).
    pub init: String,
    pub turn: String,
    pub third: String,
    pub states: Vec<ScrState>,
    pub dialogs: Vec<ScrDialog>,
    pub replies: Vec<ScrDialog>,
    pub answers: Vec<ScrDialog>,
}

/// Служебные переменные, дописываемые к локальным после начального кода: имя и вид.
pub const SERVICE_VARS: [(&str, u8); 7] = [
    ("EndState", 1),
    ("CurShip", 2),
    ("GABStatus", 1),
    ("GQuestStatus", 1),
    ("GRobotStatus", 1),
    ("GVideoStatus", 1),
    ("GAnswerData", 2),
];

impl ScrFile {
    /// Все блоки кода по порядку: общий, три блока скрипта (у версии 5 — два), по четыре у состояния (текст, действие,
    /// вход, день), диалоги, реплики, по два у ответа. Имя — для журнала.
    pub fn code_blocks(&self) -> Vec<(String, &str)> {
        let mut v: Vec<(String, &str)> = vec![
            ("Global".into(), &self.global_code[..]),
            ("Init".into(), &self.init[..]),
            ("Turn".into(), &self.turn[..]),
        ];
        if self.version > 5 {
            v.push(("Third".into(), &self.third));
        }
        for s in &self.states {
            let dialog = self.is_dialog(&s.text);
            let text = if dialog { "" } else { &s.text[..] };
            for (k, c) in [
                ("Text", text),
                ("Action", self.action_code(s)),
                ("Enter", &s.enter[..]),
                ("Day", &s.day[..]),
            ] {
                v.push((format!("{}.{k}", s.name), c));
            }
        }
        for d in self.dialogs.iter().chain(&self.replies) {
            v.push((d.name.clone(), &d.code));
        }
        for a in &self.answers {
            v.push((a.name.clone(), &a.code));
            v.push((format!("{}.Choose", a.name), &a.choose));
        }
        v
    }

    /// Текст состояния — имя диалога (ссылка на диалог), а не код.
    pub fn is_dialog(&self, text: &str) -> bool {
        let t = text.trim();
        !t.is_empty() && self.dialogs.iter().any(|d| d.name == t)
    }

    /// Код действия состояния без префикса `[события|шаги]`; отброшен, если строка короче 32 знаков, а текст состояния —
    /// имя диалога.
    pub fn action_code<'a>(&self, s: &'a ScrState) -> &'a str {
        if self.is_dialog(&s.text) && s.action.chars().count() < 32 {
            return "";
        }
        let a = s.action.trim_start();
        match a.strip_prefix('[').and_then(|r| r.split_once(']')) {
            Some((_, code)) => code,
            None => &s.action,
        }
    }

    /// Локальные переменные скрипта с 7 служебными.
    pub fn locals_with_service(&self) -> Vec<Var> {
        let mut v = self.locals.clone();
        v.extend(SERVICE_VARS.iter().map(|(n, k)| Var {
            name: (*n).to_string(),
            value: if *k == 1 {
                Value::Int(0)
            } else {
                Value::Dword(0)
            },
        }));
        v
    }
}

struct R<'a> {
    b: &'a [u8],
    at: usize,
}

impl R<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.b.len());
        let Some(end) = end else {
            return Err(ScriptError::File(format!("конец файла на {}", self.at)));
        };
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn skip(&mut self, n: usize) -> Result<()> {
        self.take(n).map(|_| ())
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn bool(&mut self) -> Result<bool> {
        Ok(self.u8()? != 0)
    }
    fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn f64(&mut self) -> Result<f64> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(f64::from_le_bytes(a))
    }
    /// Число записей `i32` (меньше 0 — 0).
    fn count(&mut self) -> Result<usize> {
        Ok(usize::try_from(self.i32()?).unwrap_or(0))
    }
    /// UTF-16LE до нулевого слова.
    fn wstr(&mut self) -> Result<String> {
        let mut u = Vec::new();
        loop {
            let c = self.u16()?;
            if c == 0 {
                break;
            }
            u.push(c);
        }
        Ok(String::from_utf16_lossy(&u))
    }
    /// Переменная: имя, вид, значение по виду.
    fn var(&mut self) -> Result<Var> {
        let name = self.wstr()?;
        let kind = self.u8()?;
        let value = match kind {
            0 => Value::Empty,
            1 => Value::Int(self.i32()?),
            2 => Value::Dword(self.u32()?),
            3 => Value::Float(self.f64()?),
            4 => Value::Str(self.wstr()?),
            9 => Value::array(self.vars()?),
            5..=8 | 10 => Value::Kind(kind),
            k => return Err(ScriptError::File(format!("переменная {name}: вид {k}"))),
        };
        Ok(Var { name, value })
    }
    fn vars(&mut self) -> Result<Vec<Var>> {
        let n = self.count()?;
        (0..n).map(|_| self.var()).collect()
    }
}

/// Разобрать файл `.scr` (версии 5…8). Конец пролога должен совпасть со смещением тела, файл — кончиться ровно на
/// последнем ответе.
pub fn parse_scr(bytes: &[u8]) -> Result<ScrFile> {
    let mut r = R { b: bytes, at: 0 };
    let version = r.u32()?;
    if !(5..=8).contains(&version) {
        return Err(ScriptError::File(format!("версия {version}")));
    }
    let body = usize::from(r.u16()?);
    r.skip(2)?;
    let n = r.u32()? as usize;
    let globals = (0..n).map(|_| r.var()).collect::<Result<Vec<_>>>()?;
    let global_code = r.wstr()?;
    if r.at != body {
        return Err(ScriptError::File(format!(
            "конец пролога {} ≠ смещению тела {body}",
            r.at
        )));
    }
    let mut f = ScrFile {
        version,
        globals,
        global_code,
        locals: r.vars()?,
        constellations: r.i32()?,
        ..ScrFile::default()
    };
    for _ in 0..r.count()? {
        let s = star(&mut r, version)?;
        f.stars.push(s);
    }
    body_objects(&mut r, &mut f)?;
    code_and_states(&mut r, &mut f)?;
    if r.at != bytes.len() {
        return Err(ScriptError::File(format!(
            "остаток {} байт",
            bytes.len() - r.at
        )));
    }
    Ok(f)
}

/// Звезда скрипта.
fn star(r: &mut R, version: u32) -> Result<ScrStar> {
    let name = r.wstr()?;
    let constellation = r.i32()?;
    if version < 7 {
        r.skip(1)?;
    }
    let mut s = ScrStar {
        name,
        constellation,
        no_enemies: r.bool()?,
        protect: r.bool()?,
        ..ScrStar::default()
    };
    for _ in 0..r.count()? {
        let d = if version >= 7 {
            (r.i32()?, r.i32()?, r.i32()?, r.bool()?)
        } else {
            let other = r.i32()?;
            r.skip(4)?;
            let (lo, hi) = (r.i32()?, r.i32()?);
            r.skip(12)?;
            (other, lo, hi, r.bool()?)
        };
        s.distances.push(d);
    }
    for _ in 0..r.count()? {
        let name = r.wstr()?;
        let masks = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        let orbit = (r.i32()?, r.i32()?);
        s.planets.push(ScrPlanet {
            name,
            masks,
            orbit,
            text: r.wstr()?,
        });
    }
    s.ship_needs = r.count()?;
    for _ in 0..s.ship_needs {
        let mut n = ScrNeed {
            count: r.i32()?,
            owners: r.u32()?,
            kinds: r.u32()?,
            only_player: r.bool()?,
            speed: (r.i32()?, r.i32()?),
            weapon: r.i32()?,
            hook: r.i32()?,
            free: r.i32()?,
            ..ScrNeed::default()
        };
        if version < 7 {
            r.skip(8)?;
        }
        for x in &mut n.statuses {
            *x = r.i32()?;
        }
        if version < 7 {
            r.skip(8)?;
        }
        n.strength = (r.f32()?, r.f32()?);
        n.stations = r.wstr()?;
        s.needs.push(n);
    }
    Ok(s)
}

/// Точки, предметы, группы, отношения групп.
fn body_objects(r: &mut R, f: &mut ScrFile) -> Result<()> {
    for _ in 0..r.count()? {
        let mut p = ScrPlace {
            name: r.wstr()?,
            star: r.wstr()?,
            kind: r.i32()?,
            ..ScrPlace::default()
        };
        match p.kind {
            0 => {
                p.angle = r.f32()?;
                p.scale = r.f32()?;
                p.radius = r.i32()?;
            }
            1 | 4 => {
                p.target = r.wstr()?;
                p.radius = r.i32()?;
            }
            2 => p.target = r.wstr()?,
            3 | 5 => {
                p.target = r.wstr()?;
                p.scale = r.f32()?;
                p.radius = r.i32()?;
                p.angle = r.f32()?;
            }
            6 => {
                p.target = r.wstr()?;
                p.var_y = r.wstr()?;
                p.radius = r.i32()?;
            }
            k => return Err(ScriptError::File(format!("точка {}: вид {k}", p.name))),
        }
        f.places.push(p.name.clone());
        f.place_defs.push(p);
    }
    for _ in 0..r.count()? {
        let it = ScrItem {
            name: r.wstr()?,
            place: r.wstr()?,
            kind: r.i32()?,
            typ: r.i32()?,
            weight: r.i32()?,
            level: r.i32()?,
            extra: r.i32()?,
            owner: r.i32()?,
            config: r.wstr()?,
        };
        f.items.push(it.name.clone());
        f.item_defs.push(it);
    }
    for _ in 0..r.count()? {
        let g = group(r, f.version)?;
        f.groups.push(g);
    }
    if !group_sizes_valid(&f.groups) {
        return Err(ScriptError::File(
            "неверное число кораблей в группах".into(),
        ));
    }
    f.relations = r.count()?;
    for _ in 0..f.relations {
        f.relation_defs.push(ScrRelation {
            g1: r.i32()?,
            g2: r.i32()?,
            rel12: r.i32()?,
            rel21: r.i32()?,
            min: r.f32()?,
            max: r.f32()?,
        });
    }
    Ok(())
}

/// Группа кораблей.
/// Предел для одного запуска, включая добор по балансу.
pub const MAX_GROUP_SHIPS: usize = 1024;

pub fn group_sizes_valid(groups: &[ScrGroup]) -> bool {
    let mut left = MAX_GROUP_SHIPS;
    groups.iter().all(|g| {
        let (lo, hi) = g.count;
        if lo < 0 || hi < lo || hi as usize > left {
            return false;
        }
        left -= hi as usize;
        true
    })
}

fn group(r: &mut R, version: u32) -> Result<ScrGroup> {
    let name = r.wstr()?;
    let planet = r.wstr()?;
    let state = r.i32()?;
    let (owners, kinds) = (r.u32()?, r.u32()?);
    let count = (r.i32()?, r.i32()?);
    let mut need = ScrNeed {
        count: count.0,
        owners,
        kinds,
        speed: (r.i32()?, r.i32()?),
        weapon: r.i32()?,
        hook: r.i32()?,
        free: r.i32()?,
        ..ScrNeed::default()
    };
    if version < 7 {
        r.skip(4)?;
    }
    let player = r.bool()?;
    if version < 7 {
        r.skip(16)?;
    }
    for x in &mut need.statuses {
        *x = r.i32()?;
    }
    let max_dist = r.i32()?;
    let text = r.wstr()?;
    need.strength = (r.f32()?, r.f32()?);
    let stations = r.wstr()?;
    need.stations = stations.clone();
    Ok(ScrGroup {
        name,
        planet,
        state,
        owners,
        kinds,
        count,
        player,
        text,
        stations,
        need,
        max_dist,
    })
}

/// Три блока кода, состояния, диалоги, реплики, ответы.
fn code_and_states(r: &mut R, f: &mut ScrFile) -> Result<()> {
    f.init = r.wstr()?;
    f.turn = r.wstr()?;
    if f.version > 5 {
        f.third = r.wstr()?;
    }
    for _ in 0..r.count()? {
        let name = r.wstr()?;
        let kind = r.i32()?;
        let target = if matches!(kind, 0 | 5) {
            String::new()
        } else {
            r.wstr()?
        };
        let n = r.count()?;
        let enemies = (0..n).map(|_| r.wstr()).collect::<Result<Vec<_>>>()?;
        f.states.push(ScrState {
            name,
            kind,
            target,
            enemies,
            item: r.wstr()?,
            pick_near: r.bool()?,
            text: r.wstr()?,
            action: r.wstr()?,
            enter: r.wstr()?,
            day: r.wstr()?,
        });
    }
    let dialog = |r: &mut R, answer: bool| -> Result<ScrDialog> {
        Ok(ScrDialog {
            name: r.wstr()?,
            code: r.wstr()?,
            choose: if answer { r.wstr()? } else { String::new() },
        })
    };
    for list in 0..3 {
        let n = r.count()?;
        let v = (0..n)
            .map(|_| dialog(r, list == 2))
            .collect::<Result<Vec<_>>>()?;
        match list {
            0 => f.dialogs = v,
            1 => f.replies = v,
            _ => f.answers = v,
        }
    }
    Ok(())
}
