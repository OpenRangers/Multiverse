/// Подпись файла `abwm`.
pub const MAGIC: u32 = 0x6D77_6261;

/// Точка: долгота и полярный угол в градусах, радиус.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub lon: f32,
    pub polar: f32,
    pub r: f32,
}

/// Стена-дуга между двумя точками; у видимой — смещения цветов начала и конца в блоке цветов.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wall {
    pub a: i32,
    pub b: i32,
    pub visible: bool,
    pub solid: bool,
    pub colors: Option<(i32, i32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub lon: f32,
    pub polar: f32,
    /// Радиус в градусах дуги.
    pub radius: f32,
    pub kind: i32,
    pub name: String,
    pub barrier_hp: i32,
    /// Знак — притяжение или отталкивание.
    pub gravity: i32,
    /// Урон за такт; меньше 0 — лечение.
    pub damage: i32,
    /// Младшие 8 бит — виды бонусов, бит 31 — значок скрыт.
    pub bonuses: u32,
    pub bonus_class: i32,
}

/// Связь двух зон: режим 1 — стена между барьерами.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub a: i32,
    pub b: i32,
    pub mode: i32,
}

/// Треугольник заливки: значение и три вершины (точка, смещение цвета).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tri {
    pub value: i32,
    pub v: [(i32, i32); 3],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    pub version: u32,
    /// Радиус шара `R`.
    pub radius: f32,
    /// Блок анимированных цветов с вариантами — как в файле.
    pub colors: Vec<u8>,
    pub points: Vec<Point>,
    pub walls: Vec<Wall>,
    pub zones: Vec<Zone>,
    pub links: Vec<Link>,
    pub tris: Vec<Tri>,
    pub fallback: bool,
}

/// Ошибка разбора.
#[derive(Debug, PartialEq, Eq)]
pub enum MapError {
    /// Не `abwm`.
    Magic(u32),
    /// Файл кончился на этом месте.
    Short(usize),
    /// Отрицательное число записей.
    Count(i32),
    /// Неконечная долгота точки или зоны.
    Longitude(usize),
    /// Ссылка вне списка: что, номер записи, значение.
    Index(&'static str, usize, i32),
    /// После треугольников остались байты.
    Tail(usize),
    /// Нет зоны вида 0 или 1: кораблям негде появиться.
    NoZones,
}

impl std::fmt::Display for MapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MapError::Magic(m) => write!(f, "не карта арены: подпись {m:#x}"),
            MapError::Short(at) => write!(f, "файл кончился на {at}"),
            MapError::Longitude(at) => write!(f, "неверная долгота на {at}"),
            MapError::Count(n) => write!(f, "число записей {n}"),
            MapError::Index(what, i, v) => write!(f, "{what} {i}: ссылка {v} вне списка"),
            MapError::Tail(n) => write!(f, "после треугольников ещё {n} байт"),
            MapError::NoZones => write!(f, "нет зон появления кораблей"),
        }
    }
}

impl std::error::Error for MapError {}

struct Rd<'a> {
    b: &'a [u8],
    at: usize,
}

impl Rd<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], MapError> {
        let s = self
            .b
            .get(self.at..self.at + n)
            .ok_or(MapError::Short(self.at))?;
        self.at += n;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, MapError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("4")))
    }
    fn i32(&mut self) -> Result<i32, MapError> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().expect("4")))
    }
    fn f32(&mut self) -> Result<f32, MapError> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().expect("4")))
    }
    fn longitude(&mut self) -> Result<f32, MapError> {
        let at = self.at;
        let lon = self.f32()?;
        if !lon.is_finite() {
            return Err(MapError::Longitude(at));
        }
        // Сохраняем обычные координаты карт, включая отрицательные долготы.
        Ok(if lon.abs() > 360.0 { lon % 360.0 } else { lon })
    }
    fn bool(&mut self) -> Result<bool, MapError> {
        Ok(self.take(1)?[0] != 0)
    }
    /// Число записей не короче `size` байт: в остаток файла они должны поместиться.
    fn count(&mut self, size: usize) -> Result<usize, MapError> {
        let n = self.i32()?;
        let n = usize::try_from(n).map_err(|_| MapError::Count(n))?;
        if n > (self.b.len() - self.at) / size {
            return Err(MapError::Short(self.b.len()));
        }
        Ok(n)
    }
    /// UTF-16LE до нулевого слова.
    fn wstr(&mut self) -> Result<String, MapError> {
        let mut units = Vec::new();
        loop {
            let c = u16::from_le_bytes(self.take(2)?.try_into().expect("2"));
            if c == 0 {
                break;
            }
            units.push(c);
        }
        Ok(String::from_utf16_lossy(&units))
    }
}

impl Map {
    pub fn parse(b: &[u8]) -> Result<Map, MapError> {
        if b.len() < 32 {
            return Err(MapError::Short(b.len()));
        }
        let mut r = Rd { b, at: 0 };
        let magic = r.u32()?;
        if magic != MAGIC {
            return Err(MapError::Magic(magic));
        }
        let version = r.u32()?;
        let radius = r.f32()?;
        let n = r.count(1)?;
        let colors = r.take(n)?.to_vec();
        let n = r.count(12)?;
        let mut points = Vec::with_capacity(n);
        for _ in 0..n {
            points.push(Point {
                lon: r.longitude()?,
                polar: r.f32()?,
                r: r.f32()?,
            });
        }
        let n = r.count(10)?;
        let mut walls = Vec::with_capacity(n);
        for _ in 0..n {
            let (a, b) = (r.i32()?, r.i32()?);
            let (visible, solid) = (r.bool()?, r.bool()?);
            let colors = if visible {
                Some((r.i32()?, r.i32()?))
            } else {
                None
            };
            walls.push(Wall {
                a,
                b,
                visible,
                solid,
                colors,
            });
        }
        let n = r.count(38)?;
        let mut zones = Vec::with_capacity(n);
        for _ in 0..n {
            zones.push(Zone {
                lon: r.longitude()?,
                polar: r.f32()?,
                radius: r.f32()?,
                kind: r.i32()?,
                name: r.wstr()?,
                barrier_hp: r.i32()?,
                gravity: r.i32()?,
                damage: r.i32()?,
                bonuses: r.u32()?,
                bonus_class: r.i32()?,
            });
        }
        let n = r.count(12)?;
        let mut links = Vec::with_capacity(n);
        for _ in 0..n {
            links.push(Link {
                a: r.i32()?,
                b: r.i32()?,
                mode: r.i32()?,
            });
        }
        let n = r.count(28)?;
        let mut tris = Vec::with_capacity(n);
        for _ in 0..n {
            let value = r.i32()?;
            let mut v = [(0, 0); 3];
            for x in &mut v {
                *x = (r.i32()?, r.i32()?);
            }
            tris.push(Tri { value, v });
        }
        if !zones.iter().any(|z| matches!(z.kind, 0 | 1)) {
            return Err(MapError::NoZones);
        }
        // Разбор доходит ровно до конца файла.
        if r.at != b.len() {
            return Err(MapError::Tail(b.len() - r.at));
        }
        let m = Map {
            version,
            radius,
            fallback: tris.is_empty(),
            colors,
            points,
            walls,
            zones,
            links,
            tris,
        };
        m.check()?;
        Ok(m)
    }

    /// Ссылки на точки, зоны и цвета — в пределах своих списков.
    fn check(&self) -> Result<(), MapError> {
        let pt = |what, i, v: i32| {
            usize::try_from(v)
                .ok()
                .filter(|&v| v < self.points.len())
                .map(|_| ())
                .ok_or(MapError::Index(what, i, v))
        };
        let col = |what, i, v: i32| {
            usize::try_from(v)
                .ok()
                .filter(|&v| v < self.colors.len())
                .map(|_| ())
                .ok_or(MapError::Index(what, i, v))
        };
        for (i, w) in self.walls.iter().enumerate() {
            pt("стена", i, w.a)?;
            pt("стена", i, w.b)?;
            if let Some((c0, c1)) = w.colors {
                col("цвет стены", i, c0)?;
                col("цвет стены", i, c1)?;
            }
        }
        for (i, l) in self.links.iter().enumerate() {
            for z in [l.a, l.b] {
                usize::try_from(z)
                    .ok()
                    .filter(|&z| z < self.zones.len())
                    .ok_or(MapError::Index("связь", i, z))?;
            }
        }
        for (i, t) in self.tris.iter().enumerate() {
            for (p, c) in t.v {
                pt("треугольник", i, p)?;
                col("цвет треугольника", i, c)?;
            }
        }
        Ok(())
    }
}
