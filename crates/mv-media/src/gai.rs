use crate::{Error, Result, Rgba};
use flate2::read::ZlibDecoder;
use std::io::Read;

fn u32_at(d: &[u8], off: usize) -> Option<u32> {
    d.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn i32_at(d: &[u8], off: usize) -> Option<i32> {
    u32_at(d, off).map(|v| v as i32)
}

#[derive(Clone, Debug)]
pub struct Gai<'a> {
    data: &'a [u8],
    pub l: i32,
    pub t: i32,
    pub w: u32,
    pub h: u32,
    /// Кадры накапливаются (разностные).
    pub accumulate: bool,
    entries: Vec<(u32, u32)>,
    /// Последовательности: (номер кадра, задержка мс).
    pub seqs: Vec<Vec<(u32, u32)>>,
}

impl<'a> Gai<'a> {
    pub fn parse(d: &'a [u8]) -> Result<Self> {
        if d.len() < 48 || &d[..4] != b"gai\0" {
            return Err(Error::Bad("не GAI: нет метки".into()));
        }
        let l = i32_at(d, 8).unwrap_or(0);
        let t = i32_at(d, 12).unwrap_or(0);
        let r = i32_at(d, 16).unwrap_or(0);
        let b = i32_at(d, 20).unwrap_or(0);
        let (w, h) = crate::gi::canvas([l, t, r, b])
            .ok_or_else(|| Error::Bad(format!("GAI: холст {l},{t},{r},{b}")))?;
        let n = u32_at(d, 24).unwrap_or(0) as usize;
        if n > 100_000 || n > (d.len() - 48) / 8 {
            return Err(Error::Bad(format!("GAI: {n} кадров")));
        }
        let accumulate = u32_at(d, 28).unwrap_or(0) != 0;
        let seq_off = u32_at(d, 32).unwrap_or(0) as usize;
        let mut entries = Vec::with_capacity(n);
        for i in 0..n {
            let e = 48 + i * 8;
            let off = u32_at(d, e).ok_or_else(|| Error::Bad("GAI: каталог за концом".into()))?;
            let size = u32_at(d, e + 4).unwrap_or(0);
            entries.push((off, size));
        }
        let mut seqs = Vec::new();
        if seq_off != 0 {
            let m = u32_at(d, seq_off).unwrap_or(0) as usize;
            for i in 0..m.min(64) {
                let data_off = u32_at(d, seq_off + 4 + i * 8 + 4).unwrap_or(0) as usize;
                let base = seq_off + data_off;
                let c = u32_at(d, base).unwrap_or(0) as usize;
                // Число — из файла: записей не больше, чем в него влезает.
                let c = c.min(100_000).min(d.len().saturating_sub(base + 4) / 8);
                let mut s = Vec::with_capacity(c);
                for k in 0..c {
                    let p = base + 4 + k * 8;
                    let (Some(f), Some(ms)) = (u32_at(d, p), u32_at(d, p + 4)) else {
                        break;
                    };
                    s.push((f, ms));
                }
                seqs.push(s);
            }
        }
        Ok(Self {
            data: d,
            l,
            t,
            w,
            h,
            accumulate,
            entries,
            seqs,
        })
    }

    pub fn frames(&self) -> usize {
        self.entries.len()
    }

    /// Байты GI кадра `i` (распакованные из `ZL01`); `None` — пустой кадр.
    pub fn frame_gi(&self, i: usize) -> Result<Option<Vec<u8>>> {
        let &(off, size) = self
            .entries
            .get(i)
            .ok_or_else(|| Error::Bad(format!("GAI: нет кадра {i}")))?;
        if off == 0 || size == 0 {
            return Ok(None);
        }
        let raw = self
            .data
            .get(off as usize..off as usize + size as usize)
            .ok_or_else(|| Error::Bad(format!("GAI: кадр {i} за концом")))?;
        if raw.starts_with(b"ZL01") {
            // ZL01 хранит размер распакованного кадра. Ограничиваем также сам поток.
            let bad_size = || Error::Bad(format!("GAI: кадр {i}: неверный размер ZL01"));
            let size = u32_at(raw, 4).ok_or_else(bad_size)? as usize;
            if !(64..=256 << 20).contains(&size) || size > raw.len().saturating_mul(1032) {
                return Err(bad_size());
            }
            let mut out = Vec::with_capacity(size.min(1 << 20));
            ZlibDecoder::new(&raw[8..])
                .take(size as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|e| Error::Bad(format!("GAI: кадр {i}: zlib {e}")))?;
            if out.len() != size {
                return Err(bad_size());
            }
            Ok(Some(out))
        } else {
            Ok(Some(raw.to_vec()))
        }
    }

    /// Кадр `i` и его место на холсте; `None` — пустой кадр.
    pub fn frame(&self, i: usize) -> Result<Option<(Rgba, i32, i32)>> {
        let Some(gi) = self.frame_gi(i)? else {
            return Ok(None);
        };
        let im = crate::gi::decode(&gi)?;
        let fl = i32_at(&gi, 8).unwrap_or(0);
        let ft = i32_at(&gi, 12).unwrap_or(0);
        Ok(Some((im, fl.wrapping_sub(self.l), ft.wrapping_sub(self.t))))
    }

    /// Наложить кадр `i` на буфер, левый верхний угол холста `.gai` — в точке `(x, y)` буфера: обычные
    /// кадры заменяют непрозрачные точки, разностные (вид 5) правят стоящие. Пустой кадр — ничего.
    pub fn overlay_frame(&self, i: usize, buf: &mut Rgba, x: i64, y: i64) -> Result<()> {
        let Some(gi) = self.frame_gi(i)? else {
            return Ok(());
        };
        let fl = i32_at(&gi, 8).unwrap_or(0);
        let ft = i32_at(&gi, 12).unwrap_or(0);
        crate::gi::overlay(
            &gi,
            buf,
            x + i64::from(fl) - i64::from(self.l),
            y + i64::from(ft) - i64::from(self.t),
        )
    }

    /// Заголовок GI кадра `i` (из `ZL01` распаковывается только он); `None` — пустой или испорченный кадр.
    fn frame_head(&self, i: usize) -> Option<Vec<u8>> {
        let &(off, size) = self.entries.get(i)?;
        let raw = self
            .data
            .get(off as usize..off as usize + size as usize)
            .filter(|r| off != 0 && !r.is_empty())?;
        if !raw.starts_with(b"ZL01") {
            return raw.get(..64).map(<[u8]>::to_vec);
        }
        let mut head = Vec::new();
        ZlibDecoder::new(raw.get(8..)?)
            .take(64)
            .read_to_end(&mut head)
            .ok()?;
        (head.len() == 64).then_some(head)
    }

    /// Есть ли кадр, для которого верно `f` (по заголовку GI).
    pub fn any_frame(&self, f: impl Fn(&[u8]) -> bool) -> bool {
        (0..self.frames()).any(|i| self.frame_head(i).is_some_and(|h| f(&h)))
    }

    /// Кадр `i`, положенный на свой холст (для независимых кадров; обрезка по холсту). Точки копируются как есть, и с
    /// альфой 0.
    pub fn canvas_frame(&self, i: usize) -> Result<Rgba> {
        let mut out = Rgba::new(self.w, self.h);
        if let Some((im, x, y)) = self.frame(i)? {
            for yy in 0..im.h {
                for xx in 0..im.w {
                    out.put(
                        i64::from(x) + i64::from(xx),
                        i64::from(y) + i64::from(yy),
                        im.get(xx, yy),
                    );
                }
            }
        }
        Ok(out)
    }

    /// Кадр `i` на холсте для прямого показа: кадр вида 0 без альфы — с повтором старших бит. У анимаций с накоплением кадры ложатся в 32-битный буфер — там без повтора.
    pub fn shown_frame(&self, i: usize) -> Result<Rgba> {
        let mut im = self.canvas_frame(i)?;
        if !self.accumulate && self.frame_head(i).is_some_and(|h| crate::gi::plain565(&h)) {
            crate::gi::repeat_bits(&mut im);
        }
        Ok(im)
    }
}
