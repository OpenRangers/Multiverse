//! Видимость арены `.opt`: `ZL01`, размер распакованного, поток zlib. Внутри — сетка ячеек
//! «долгота × полярный угол» (во всех картах 72 × 37), группы треугольников (номера треугольников карты и 4 угла
//! прямоугольника обновления) и ячейки (точки для проекции и номера групп). В бою рисуются группы ячейки точки
//! наблюдения — по порядку, без сортировки по глубине.

use std::io::Read;

/// Группа треугольников: номера по порядку и четыре угла (точки пространства шара).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub tris: Vec<u16>,
    pub corners: [[f32; 3]; 4],
}

/// Ячейка: номера точек карты для проекции и номера групп для рисования.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub points: Vec<u16>,
    pub groups: Vec<u16>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opt {
    pub n_lon: usize,
    pub n_polar: usize,
    pub groups: Vec<Group>,
    pub cells: Vec<Cell>,
}

struct Rd<'a> {
    b: &'a [u8],
    at: usize,
}

impl Rd<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let s = self
            .b
            .get(self.at..self.at + n)
            .ok_or_else(|| format!("видимость кончилась на {}", self.at))?;
        self.at += n;
        Ok(s)
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().expect("4")))
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().expect("2")))
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().expect("4")))
    }
    fn count(&mut self) -> Result<usize, String> {
        let n = self.i32()?;
        usize::try_from(n).map_err(|_| format!("число {n}"))
    }
    /// `n` записей не короче `size` байт помещаются в остаток.
    fn fits(&self, n: Option<usize>, size: usize) -> Result<usize, String> {
        n.filter(|&n| n <= (self.b.len() - self.at) / size)
            .ok_or_else(|| "видимость: записей больше, чем байт".into())
    }
    fn list(&mut self) -> Result<Vec<u16>, String> {
        let n = usize::from(self.u16()?);
        (0..n).map(|_| self.u16()).collect()
    }
}

impl Opt {
    /// Разбор файла `.opt`: обёртка, распаковка, сетка; разбор доходит до конца распакованного.
    pub fn parse(file: &[u8]) -> Result<Opt, String> {
        if file.get(..4) != Some(b"ZL01".as_slice()) {
            return Err("видимость: нет подписи ZL01".into());
        }
        let size = u32::from_le_bytes(
            file.get(4..8)
                .ok_or("видимость: нет размера")?
                .try_into()
                .expect("4"),
        ) as usize;
        // Сжатие zlib — не больше 1032 раз; распаковывается не больше обещанного.
        let mut raw = Vec::with_capacity(size.min(file.len().saturating_mul(1032)));
        flate2::read::ZlibDecoder::new(&file[8..])
            .take(size as u64 + 1)
            .read_to_end(&mut raw)
            .map_err(|e| format!("видимость: zlib: {e}"))?;
        if raw.len() != size {
            return Err(format!("видимость: распаковано {} из {size}", raw.len()));
        }
        let mut r = Rd { b: &raw, at: 0 };
        let n_lon = r.count()?;
        let n_polar = r.count()?;
        let ng = r.count()?;
        let ng = r.fits(Some(ng), 50)?;
        let mut groups = Vec::with_capacity(ng);
        for _ in 0..ng {
            let tris = r.list()?;
            let mut corners = [[0.0f32; 3]; 4];
            for c in &mut corners {
                for x in c.iter_mut() {
                    *x = r.f32()?;
                }
            }
            groups.push(Group { tris, corners });
        }
        let n = r.fits(n_lon.checked_mul(n_polar), 4)?;
        let mut cells = Vec::with_capacity(n);
        for _ in 0..n {
            cells.push(Cell {
                points: r.list()?,
                groups: r.list()?,
            });
        }
        if r.at != raw.len() {
            return Err(format!("видимость: лишние {} байт", raw.len() - r.at));
        }
        Ok(Opt {
            n_lon,
            n_polar,
            groups,
            cells,
        })
    }

    /// Ячейка точки наблюдения: `i_λ = Round(λ/360·N_λ)` (при `N_λ` — 0), `i_φ = Round(φ/180·(N_φ − 1))`.
    pub fn cell(&self, lon: f64, polar: f64) -> Option<&Cell> {
        if self.n_lon == 0 || self.n_polar == 0 {
            return None;
        }
        let mut il = (lon / 360.0 * self.n_lon as f64).round_ties_even() as i64;
        if il >= self.n_lon as i64 {
            il = 0;
        }
        let ip = (polar / 180.0 * (self.n_polar - 1) as f64).round_ties_even() as i64;
        let il = usize::try_from(il.max(0)).ok()?;
        let ip = usize::try_from(ip.clamp(0, self.n_polar as i64 - 1)).ok()?;
        self.cells.get(il * self.n_polar + ip)
    }
}
