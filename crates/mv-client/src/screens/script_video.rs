//! Ролик заявки скрипта: финал — `outro.vdo`
//! из `PC_final` в разговоре на станции. Экран залит чёрным, кадр вписан целиком по центру с сохранением пропорций;
//! кадр — по часам, `Round(3 449 · t / 138 000)` (длина 138 с и 3 449 кадров зашиты в игру одни на все ролики заявок),
//! при `t ≥ 138 000` ролик кончается; своего звука нет — музыка категории заявки; любая клавиша или кнопка мыши —
//! конец показа (итог 2, как показан до конца). Файл не открылся или видео выключено — итог 3 (решает вызывающий).
//!
//! Решение движка: кадры читаются по порядку ([`crate::video`]), опрос — каждый кадр окна, а не каждые 5 мс.

use crate::forms::{Rect, draw::push_clipped};
use crate::gfx::{Draw, Gfx, OwnTex};
use mv_media::Rgba;
use std::path::Path;

/// Длина показа, мс, и число кадров по часам (зашиты в игру).
const SHIP_MS: u64 = 30000;
fn ship_frame(t: u64) -> u32 {
    (749. * t.min(SHIP_MS) as f64 / SHIP_MS as f64).round_ties_even() as u32
}

pub const LEN_MS: u64 = 138_000;
pub const FRAMES: u32 = 3_449;

/// Кадр через `t` мс от начала: `Round(3 449 · t / 138 000)`, доля не больше 1; `Round` Delphi — половина к чётному.
pub fn frame_at(t: u64) -> u32 {
    let share = t.min(LEN_MS) as f64 / LEN_MS as f64;
    (f64::from(FRAMES) * share).round_ties_even() as u32
}

/// Место кадра `video` на экране `screen`: ширина — во весь экран, высота по пропорции; не влезла — высота во весь
/// экран, ширина по пропорции; по центру.
pub fn fit(screen: (i32, i32), video: (i32, i32)) -> Rect {
    let (sw, sh) = screen;
    let (vw, vh) = (video.0.max(1), video.1.max(1));
    let (mut w, mut h) = (sw, (i64::from(sw) * i64::from(vh) / i64::from(vw)) as i32);
    if h > sh {
        h = sh;
        w = (i64::from(sh) * i64::from(vw) / i64::from(vh)) as i32;
    }
    Rect::new((sw - w) / 2, (sh - h) / 2, w, h)
}

/// В перелёте ролик закрывает весь экран. Отрицательные координаты
/// срежет push_clipped с соответствующей поправкой текстурных координат.
pub(super) fn cover((sw, sh): (i32, i32), (vw, vh): (i32, i32)) -> Rect {
    let (vw, vh) = (i64::from(vw.max(1)), i64::from(vh.max(1)));
    let w = sw.max((i64::from(sh) * vw / vh) as i32);
    let h = sh.max((i64::from(sw) * vh / vw) as i32);
    Rect::new((sw - w) / 2, (sh - h) / 2, w, h)
}

/// Идущий ролик заявки.
pub struct ScriptVideo {
    vid: crate::video::Video,
    pub ship: bool,
    t0: Option<u64>,
    tex: OwnTex,
    black: OwnTex,
    applied: Option<u32>,
    size: (i32, i32),
}

impl ScriptVideo {
    /// Файл `file` (как в заявке, `data/outro.vdo`) от папки установки `dir`; `None` — не открылся.
    pub fn open(file: &str, dir: &Path) -> Option<Self> {
        let vid = crate::video::Video::open(&crate::video::film_path(dir, file)?)?;
        Some(Self {
            vid,
            ship: false,
            t0: None,
            tex: OwnTex::default(),
            black: OwnTex::default(),
            applied: None,
            size: (0, 0),
        })
    }

    /// Показ кончился: `t ≥ 138 000` мс (до первого кадра — нет).
    pub fn over(&self, now: u64) -> bool {
        self.t0
            .is_some_and(|t0| now.saturating_sub(t0) >= if self.ship { SHIP_MS } else { LEN_MS })
    }

    /// Чёрный экран и кадр, вписанный по центру.
    pub fn draw(&mut self, gfx: &mut Gfx, full: Rect, now: u64) -> Vec<Draw> {
        let t0 = *self.t0.get_or_insert(now);
        let elapsed = now.saturating_sub(t0);
        let k = if self.ship {
            ship_frame(elapsed)
        } else {
            frame_at(elapsed)
        };
        if self.applied != Some(k)
            && let Some((index, im)) = self.vid.take_frame(k)
        {
            self.size = (im.w as i32, im.h as i32);
            self.tex.0 = Some(gfx.video_frame(self.tex.0, im));
            self.applied = Some(index);
        }
        let black = *self.black.0.get_or_insert_with(|| {
            gfx.upload(&Rgba {
                w: 1,
                h: 1,
                px: vec![0, 0, 0, 255],
            })
        });
        let mut out = Vec::new();
        push_clipped(&mut out, black, full, [0.0, 0.0, 1.0, 1.0], &full, 1.0);
        if let Some(t) = self.tex.0 {
            let mut r = fit((full.w, full.h), self.size);
            r.x += full.x;
            r.y += full.y;
            push_clipped(&mut out, t, r, [0.0, 0.0, 1.0, 1.0], &full, 1.0);
        }
        out
    }
}
