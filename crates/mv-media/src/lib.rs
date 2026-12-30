pub mod aft;
pub mod cover;
pub mod gai;
pub mod gi;
pub mod hai;
pub mod planet;
pub mod psd;

use std::fmt;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("не картинка GI: {0}")]
    NotGi(String),
    #[error("GI вида {0}/{1} пока не поддерживается")]
    GiKind(u32, u32),
    #[error("испорченная картинка: {0}")]
    Bad(String),
    #[error("формат «{0}» пока не поддерживается")]
    Unsupported(String),
    #[error("PNG/JPG: {0}")]
    Image(#[from] image::ImageError),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Картинка RGBA, 8 бит на канал, без предумножения альфы, строки сверху вниз.
#[derive(Clone, PartialEq, Eq)]
pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl fmt::Debug for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Rgba({}x{})", self.w, self.h)
    }
}

impl Rgba {
    pub fn new(w: u32, h: u32) -> Self {
        Self {
            w,
            h,
            px: vec![0; (w as usize) * (h as usize) * 4],
        }
    }

    pub fn put(&mut self, x: i64, y: i64, c: [u8; 4]) {
        if x < 0 || y < 0 || x >= i64::from(self.w) || y >= i64::from(self.h) {
            return;
        }
        let i = ((y as usize) * (self.w as usize) + x as usize) * 4;
        self.px[i..i + 4].copy_from_slice(&c);
    }

    pub fn get(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y as usize) * (self.w as usize) + x as usize) * 4;
        [self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]]
    }

    /// Сколько точек с ненулевой альфой.
    pub fn opaque_count(&self) -> usize {
        self.px.chunks(4).filter(|p| p[3] != 0).count()
    }
}

/// Картинка по расширению имени: `gi`, `png`, `jpg`.
pub fn decode(name: &str, bytes: &[u8]) -> Result<Rgba> {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "gi" => gi::decode(bytes),
        // Анимация — первый кадр на холсте.
        "gai" => gai::Gai::parse(bytes)?.canvas_frame(0),
        "png" | "jpg" | "jpeg" => {
            let im = image::load_from_memory(bytes)?.to_rgba8();
            let (w, h) = im.dimensions();
            Ok(Rgba {
                w,
                h,
                px: im.into_raw(),
            })
        }
        other => Err(Error::Unsupported(other.to_string())),
    }
}

/// Картинка для прямого показа: как [`decode`], но вид 0 без альфы — с повтором старших бит. [`decode`] — для буферов: накопление кадров, перестройка под экран.
pub fn decode_shown(name: &str, bytes: &[u8]) -> Result<Rgba> {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "gi" => gi::decode_shown(bytes),
        "gai" => gai::Gai::parse(bytes)?.shown_frame(0),
        _ => decode(name, bytes),
    }
}
