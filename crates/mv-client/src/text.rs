//! Текст: строка растрируется системным шрифтом в картинку (белые буквы с альфой), цвет задаёт рендер.
//!
//! Шрифт берётся из Windows у игрока и не распространяется. Нет их — свой: DejaVu Sans Condensed, шириной почти как Tahoma (`data/fonts`, там же лицензия).

use mv_media::Rgba;
use std::path::Path;

const OWN: &[u8] = include_bytes!("../data/fonts/DejaVuSansCondensed.ttf");
const OWN_BOLD: &[u8] = include_bytes!("../data/fonts/DejaVuSansCondensed-Bold.ttf");

/// Шрифт строк табло, чата, панелей и окна отчёта: Tahoma, запасные — Segoe UI, Arial.
pub fn regular() -> fontdue::Font {
    load(&windows(), &["tahoma.ttf", "segoeui.ttf", "arial.ttf"], OWN)
}

/// Полужирный к [`regular`].
pub fn bold() -> fontdue::Font {
    load(
        &windows(),
        &["tahomabd.ttf", "segoeuib.ttf", "arialbd.ttf"],
        OWN_BOLD,
    )
}

fn windows() -> String {
    std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into())
}

/// Первый годный из `names` в папке `Fonts` системы `windir`, иначе свой `own`.
fn load(windir: &str, names: &[&str], own: &[u8]) -> fontdue::Font {
    let open = |b: &[u8]| fontdue::Font::from_bytes(b, fontdue::FontSettings::default());
    let dir = Path::new(windir).join("Fonts");
    names
        .iter()
        .find_map(|n| open(&std::fs::read(dir.join(n)).ok()?).ok())
        .unwrap_or_else(|| open(own).expect("свой шрифт цел"))
}

pub struct Fonts {
    font: fontdue::Font,
}

impl Fonts {
    pub fn load() -> Self {
        let names = ["segoeui.ttf", "tahoma.ttf", "arial.ttf"];
        Self {
            font: load(&windows(), &names, OWN),
        }
    }

    pub fn render(&self, text: &str, px: f32) -> Rgba {
        let lm = self.font.horizontal_line_metrics(px);
        let (ascent, descent) = lm.map_or((px * 0.8, -px * 0.2), |m| (m.ascent, m.descent));
        let h = (ascent - descent).ceil().max(1.0) as u32 + 2;
        let glyphs: Vec<_> = text.chars().map(|c| self.font.rasterize(c, px)).collect();
        let w = glyphs
            .iter()
            .map(|(m, _)| m.advance_width)
            .sum::<f32>()
            .ceil()
            .max(1.0) as u32
            + 2;
        let mut im = Rgba::new(w, h);
        let mut x = 1.0f32;
        for (m, bmp) in &glyphs {
            let gx = (x + m.xmin as f32).round() as i64;
            let gy = (1.0 + ascent - m.height as f32 - m.ymin as f32).round() as i64;
            for yy in 0..m.height {
                for xx in 0..m.width {
                    let a = bmp[yy * m.width + xx];
                    if a > 0 {
                        im.put(gx + xx as i64, gy + yy as i64, [255, 255, 255, a]);
                    }
                }
            }
            x += m.advance_width;
        }
        im
    }
}
