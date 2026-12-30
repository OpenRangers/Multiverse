use crate::{Error, Result, Rgba};

const MAGIC: u32 = 0x0421_0420;

fn u32_at(d: &[u8], off: usize) -> Option<u32> {
    d.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HaiHead {
    pub w: u32,
    pub h: u32,
    pub frames: u32,
    pub step: u32,
}

pub fn head(d: &[u8]) -> Result<HaiHead> {
    if u32_at(d, 0) != Some(MAGIC) {
        return Err(Error::Bad("не HAI: нет метки".into()));
    }
    let w = u32_at(d, 4).unwrap_or(0);
    let h = u32_at(d, 8).unwrap_or(0);
    let frames = u32_at(d, 16).unwrap_or(0);
    let step = u32_at(d, 20).unwrap_or(0);
    if w == 0 || h == 0 || w > 1024 || h > 1024 || step != w * h + 1024 {
        return Err(Error::Bad(format!("HAI: кадр {w}x{h}, шаг {step}")));
    }
    // Длина файла может быть больше: число кадров — из заголовка.
    let need = 52 + u64::from(frames) * u64::from(step);
    if (d.len() as u64) < need {
        return Err(Error::Bad(format!(
            "HAI: {frames} кадров не помещаются в {} байт",
            d.len()
        )));
    }
    Ok(HaiHead { w, h, frames, step })
}

/// Кадр `i` в RGBA.
pub fn frame(d: &[u8], hd: &HaiHead, i: u32) -> Result<Rgba> {
    if i >= hd.frames {
        return Err(Error::Bad(format!("HAI: нет кадра {i}")));
    }
    let base = 52 + (i as usize) * (hd.step as usize);
    let n = (hd.w * hd.h) as usize;
    let idx = &d[base..base + n];
    let pal = &d[base + n..base + n + 1024];
    let mut px = Vec::with_capacity(n * 4);
    for &k in idx {
        let e = &pal[k as usize * 4..k as usize * 4 + 4];
        px.extend_from_slice(&[e[0], e[1], e[2], e[3]]);
    }
    Ok(Rgba {
        w: hd.w,
        h: hd.h,
        px,
    })
}

/// Все кадры.
pub fn frames(d: &[u8]) -> Result<Vec<Rgba>> {
    let hd = head(d)?;
    (0..hd.frames).map(|i| frame(d, &hd, i)).collect()
}

/// Кадры, сложенные в лист `cols` × строк (для одной текстуры); возвращает лист и размер кадра.
pub fn sheet(d: &[u8], max_frames: u32) -> Result<(Rgba, u32, u32, u32)> {
    let hd = head(d)?;
    let n = hd.frames.min(max_frames).max(1);
    let cols = (n as f64).sqrt().ceil() as u32;
    let rows = n.div_ceil(cols);
    let mut out = Rgba::new(cols * hd.w, rows * hd.h);
    for i in 0..n {
        let f = frame(d, &hd, i)?;
        let (ox, oy) = ((i % cols) * hd.w, (i / cols) * hd.h);
        for y in 0..hd.h {
            let src = &f.px[(y * hd.w * 4) as usize..((y + 1) * hd.w * 4) as usize];
            let dst0 = (((oy + y) * out.w + ox) * 4) as usize;
            out.px[dst0..dst0 + src.len()].copy_from_slice(src);
        }
    }
    Ok((out, cols, rows, n))
}
