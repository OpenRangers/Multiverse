use crate::forms::{Rect, draw::push_clipped, res::Res};
use crate::gfx::{Draw, Gfx, TexId};
use mv_data::cfg::BlockPar;
use mv_media::Rgba;

/// Заставка из блока `Intro.<n>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Ключ картинки `CacheData` (`Bm.FormLoad2.2Warning`).
    pub key: String,
    pub frames: u32,
    /// Длительность, мс.
    pub time: u64,
    /// Место: прямоугольник `Size` по центру экрана, сдвинутый на `Sme`.
    pub size: (i32, i32),
    pub sme: (i32, i32),
    /// Категория музыки (`Music.<Sound>`).
    pub sound: Option<String>,
    /// Видео: `key` — путь файла от папки установки (`data\1c.vdo`), кадр — на весь экран.
    pub video: bool,
}

fn pair(v: Option<&str>) -> Option<(i32, i32)> {
    let n = crate::forms::build::ints(v?);
    (n.len() >= 2).then(|| (n[0], n[1]))
}

/// Заставки по порядку.
pub fn items(main: &BlockPar) -> Vec<Item> {
    let mut out = Vec::new();
    for n in 1.. {
        let Some(b) = main.block(&format!("Intro.{n}")) else {
            break;
        };
        let img = b.get("Image").unwrap_or("").trim();
        if img.is_empty() {
            continue;
        }
        let num = |k: &str| b.get(k).and_then(|v| v.trim().parse::<u64>().ok());
        out.push(Item {
            key: img.to_string(),
            frames: num("Frames").unwrap_or(1).max(1) as u32,
            time: num("Time").unwrap_or(1000).max(1),
            size: pair(b.get("Size")).unwrap_or((1024, 768)),
            sme: pair(b.get("Sme")).unwrap_or((0, 0)),
            sound: b
                .get("Sound")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            video: img.to_lowercase().ends_with(".vdo"),
        });
    }
    out
}

/// Кадр на `el` мс заставки длиной `time` из `frames` кадров: `round((кадров − 1) · t)`, `t ≤ 1`.
pub fn frame_at(frames: u32, time: u64, el: u64) -> u32 {
    let t = (el as f64 / time.max(1) as f64).min(1.0);
    (f64::from(frames.saturating_sub(1)) * t).round() as u32
}

/// Показ заставок.
pub struct Intro {
    items: Vec<Item>,
    cur: usize,
    t0: Option<u64>,
    gai: Option<Vec<u8>>,
    /// Открытое видео идущей заставки.
    vid: Option<crate::video::Video>,
    buf: Option<Rgba>,
    applied: Option<u32>,
    tex: Option<TexId>,
    black: Option<TexId>,
    /// Смена музыки для владельца: `Some(None)` — тишина, `Some(Some(категория))` — дорожка категории.
    cue: Option<Option<String>>,
    pub done: bool,
}

impl Intro {
    pub fn new(items: Vec<Item>) -> Self {
        let first = items.first().map(|i| i.sound.clone());
        Self {
            done: items.is_empty(),
            items,
            cur: 0,
            t0: None,
            gai: None,
            vid: None,
            buf: None,
            applied: None,
            tex: None,
            black: None,
            cue: first,
        }
    }

    /// Следующая заставка (щелчок, клавиша).
    pub fn next(&mut self) {
        self.cur += 1;
        self.t0 = None;
        self.gai = None;
        self.vid = None;
        self.buf = None;
        self.applied = None;
        if self.cur >= self.items.len() {
            self.finish();
        } else {
            self.cue = Some(self.items[self.cur].sound.clone());
        }
    }

    /// Пропустить все (`Esc`).
    pub fn finish(&mut self) {
        self.cur = self.items.len();
        self.done = true;
        self.cue = Some(None);
    }

    /// Смена музыки, если была.
    pub fn take_cue(&mut self) -> Option<Option<String>> {
        self.cue.take()
    }

    /// Кадр: чёрный экран и кадр заставки.
    pub fn draw(&mut self, res: &Res, gfx: &mut Gfx, size: (i32, i32), now: u64) -> Vec<Draw> {
        let full = Rect::new(0, 0, size.0, size.1);
        let black = *self.black.get_or_insert_with(|| {
            let mut im = Rgba::new(1, 1);
            im.put(0, 0, [0, 0, 0, 255]);
            gfx.upload(&im)
        });
        let mut out = Vec::new();
        push_clipped(&mut out, black, full, [0.0, 0.0, 1.0, 1.0], &full, 1.0);
        loop {
            if self.done {
                return out;
            }
            let t0 = *self.t0.get_or_insert(now);
            if now.saturating_sub(t0) >= self.items[self.cur].time {
                self.next();
                continue;
            }
            if self.items[self.cur].video {
                if self.vid.is_none() {
                    self.vid = crate::screens::settings::game_dir()
                        .and_then(|d| crate::video::film_path(&d, &self.items[self.cur].key))
                        .and_then(|p| crate::video::Video::open(&p));
                    if self.vid.is_none() {
                        self.next();
                        continue;
                    }
                }
                break;
            }
            if self.gai.is_none() {
                match res.bytes(&self.items[self.cur].key) {
                    Some((_, d)) if mv_media::gai::Gai::parse(&d).is_ok() => self.gai = Some(d),
                    _ => {
                        self.next();
                        continue;
                    }
                }
            }
            break;
        }
        let it = &self.items[self.cur];
        let k = frame_at(
            it.frames,
            it.time,
            now.saturating_sub(self.t0.unwrap_or(now)),
        );
        // Видео идёт вперёд. Размер для вписывания берём из самого кадра.
        if let Some(v) = self.vid.as_mut() {
            if self.applied != Some(k)
                && let Some((index, im)) = v.take_frame(k)
            {
                self.applied = Some(index);
                self.tex = Some(gfx.video_frame(self.tex, im));
            }
            return self.put(gfx, out, size);
        }
        let (Some(d), true) = (self.gai.as_ref(), self.applied != Some(k)) else {
            return self.put(gfx, out, size);
        };
        let Ok(g) = mv_media::gai::Gai::parse(d) else {
            return out;
        };
        let last = (g.frames().max(1) - 1) as u32;
        let k = k.min(last);
        if g.accumulate {
            // Разностные кадры: накладывать по порядку от последнего наложенного (с нуля — с чистого холста).
            let from = match (self.applied, self.buf.is_some()) {
                (Some(a), true) if a < k => a + 1,
                _ => {
                    self.buf = Some(Rgba::new(g.w, g.h));
                    0
                }
            };
            let buf = self.buf.as_mut().expect("буфер заставки");
            for f in from..=k {
                let _ = g.overlay_frame(f as usize, buf, 0, 0);
            }
        } else if let Ok(im) = g.shown_frame(k as usize) {
            self.buf = Some(im);
        }
        self.applied = Some(k);
        if let Some(b) = &self.buf {
            self.tex = Some(match self.tex {
                Some(t) => gfx.update(t, b),
                None => gfx.upload(b),
            });
        }
        self.put(gfx, out, size)
    }

    /// Кадр в прямоугольник заставки: `Size` по центру экрана, сдвиг `+Sme`, картинка по центру прямоугольника.
    fn put(&self, gfx: &Gfx, mut out: Vec<Draw>, size: (i32, i32)) -> Vec<Draw> {
        let (Some(tex), Some(it)) = (self.tex, self.items.get(self.cur)) else {
            return out;
        };
        let ex = (size.0 - it.size.0) / 2 + it.sme.0;
        let ey = (size.1 - it.size.1) / 2 + it.sme.1;
        let full = Rect::new(0, 0, size.0, size.1);
        // Поля оставляют видимым чёрный фон.
        let dst = if it.video {
            let (w, h) = gfx.tex_size(tex);
            super::script_video::fit(size, (w as i32, h as i32))
        } else {
            let Some(b) = self.buf.as_ref() else {
                return out;
            };
            let (w, h) = (b.w as i32, b.h as i32);
            Rect::new(ex + (it.size.0 - w) / 2, ey + (it.size.1 - h) / 2, w, h)
        };
        push_clipped(&mut out, tex, dst, [0.0, 0.0, 1.0, 1.0], &full, 1.0);
        out
    }

    /// Номер идущей заставки и её ключ (журнал шагов).
    pub fn current(&self) -> Option<&str> {
        self.items.get(self.cur).map(|i| i.key.as_str())
    }
}
