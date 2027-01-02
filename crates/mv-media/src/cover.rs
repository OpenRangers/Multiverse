//! «Вырезка и растяжка» больших фонов под экран: кусок с пропорцией экрана, линейная
//! растяжка до `W×H`, итог — 565 и на экране с повтором старших бит.

use crate::Rgba;
use crate::gi::{repack, repeat_bits};

/// Кусок картинки `w×h` под экран `W×H`: `(x, y, ширина, высота)` — во всю ширину высотой `round(H / W · w)`, выше
/// картинки — во всю высоту шириной `round(W / H · h)`; по центру, `bottom` — прижат к низу (ключи с `BKbg`).
fn piece((w, h): (u32, u32), (tw, th): (u32, u32), bottom: bool) -> (u32, u32, u32, u32) {
    let (tw, th) = (f64::from(tw.max(1)), f64::from(th.max(1)));
    let mut ch = (th / tw * f64::from(w)).round_ties_even() as u32;
    let mut cw = w;
    if ch > h {
        ch = h;
        cw = ((tw / th * f64::from(h)).round_ties_even() as u32).min(w);
    }
    let y = if bottom { h - ch } else { (h - ch) / 2 };
    ((w - cw) / 2, y, cw, ch)
}

/// Откуда берётся точка `x` из `d` по оси: две соседние исходные и вес второй из 256. Кусок начинается в `a`, длина —
/// `s`, у картинки `n` точек. При увеличении кусок короче на `1 − s/d`.
fn taps(a: u32, s: u32, d: u32, n: u32) -> Vec<(usize, usize, u32)> {
    let (sf, df) = (f64::from(s), f64::from(d));
    let span = sf - (1.0 - sf / df).max(0.0);
    let last = i64::from(n) - 1;
    (0..d)
        .map(|x| {
            let at = f64::from(a) + (f64::from(x) + 0.5) * span / df - 0.5;
            let k = (at * 256.0).round() as i64;
            let (i, w) = (k.div_euclid(256), k.rem_euclid(256));
            let edge = |i: i64| i.clamp(0, last) as usize;
            (edge(i), edge(i + 1), w as u32)
        })
        .collect()
}

/// Фон `im` под экран `size`: `None` — у картинки есть прозрачность или она пуста (такие игра хранит иначе). Точки
/// `im` — раскрытые из 565 с нулями в младших битах; итог сведён к 565 отбрасыванием и раскрыт с повтором.
pub fn cover(im: &Rgba, size: (u32, u32), bottom: bool) -> Option<Rgba> {
    if im.px.as_chunks::<4>().0.iter().any(|p| p[3] != 255) {
        return None;
    }
    let mut out = stretch(im, size, bottom, [0xF8, 0xFC, 0xF8, 0xFF])?;
    repeat_bits(&mut out);
    Some(out)
}

/// Фон с прозрачностью под экран: та же вырезка и растяжка вместе с альфой,
/// затем точки пакуются заново ([`repack`]). `None` — картинка пуста.
pub fn cover_alpha(im: &Rgba, size: (u32, u32), bottom: bool) -> Option<Rgba> {
    let mut out = stretch(im, size, bottom, [0xFF; 4])?;
    repack(&mut out);
    Some(out)
}

/// Кусок картинки, линейно растянутый до `size`; `masks` — какие биты канала остаются.
fn stretch(im: &Rgba, size: (u32, u32), bottom: bool, masks: [u8; 4]) -> Option<Rgba> {
    if im.w == 0 || im.h == 0 || size.0 == 0 || size.1 == 0 {
        return None;
    }
    let (x0, y0, cw, ch) = piece((im.w, im.h), size, bottom);
    let cols = taps(x0, cw, size.0, im.w);
    let rows = taps(y0, ch, size.1, im.h);
    let mut out = Rgba::new(size.0, size.1);
    let (stride, src) = (im.w as usize, im.px.as_chunks::<4>().0);
    let lines = out.px.chunks_exact_mut(size.0 as usize * 4);
    for (line, &(y, y1, wy)) in lines.zip(&rows) {
        let (top, low) = (&src[y * stride..][..stride], &src[y1 * stride..][..stride]);
        for (p, &(x, x1, wx)) in line.as_chunks_mut::<4>().0.iter_mut().zip(&cols) {
            for (k, mask) in masks.into_iter().enumerate() {
                let mix = |a: u8, b: u8| u32::from(a) * (256 - wx) + u32::from(b) * wx;
                let v = mix(top[x][k], top[x1][k]) * (256 - wy) + mix(low[x][k], low[x1][k]) * wy;
                p[k] = ((v + 0x8000) >> 16) as u8 & mask;
            }
        }
    }
    Some(out)
}
