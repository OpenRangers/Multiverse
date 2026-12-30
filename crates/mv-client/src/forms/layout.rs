//! Раскладка: абсолютные точки и прямоугольники, обрезка по родителю, `Auto` картинок и кнопок по
//! рамке `.gi`, привязки HD.

use super::{Form, Kind, NodeId, Rect};

/// Рамка картинки по ключу CacheData: левый верхний угол на экране 1024×768 и размер.
pub type FrameOf<'a> = &'a dyn Fn(&str) -> Option<(i32, i32, u32, u32)>;

/// Ключ CacheData из значения «вид,ключ»: часть после последней запятой.
pub fn key_of(v: &str) -> &str {
    v.rsplit(',').next().unwrap_or(v).trim()
}

/// Картинки кнопки по состояниям.
pub const BUTTON_IMAGES: [&str; 6] = [
    "ImageNormal",
    "ImageNormalA",
    "ImageDown",
    "ImageDownA",
    "ImageDisable",
    "ImageDisableA",
];

impl Form {
    /// Пересчитать абсолютные точки и видимые области всего дерева.
    pub fn relayout(&mut self) {
        if self.nodes.is_empty() {
            return;
        }
        let full = Rect::new(0, 0, self.size.0, self.size.1);
        self.place(0, (0, 0), full);
    }

    fn place(&mut self, id: NodeId, pa: (i32, i32), pclip: Rect) {
        let n = &mut self.nodes[id];
        n.abs = (pa.0 + n.pos.0, pa.1 + n.pos.1);
        n.rect = Rect::new(n.abs.0 - n.sme.0, n.abs.1 - n.sme.1, n.size.0, n.size.1);
        n.clip = pclip.cut(&n.rect);
        let (abs, clip) = (n.abs, n.clip);
        for i in 0..self.nodes[id].children.len() {
            let c = self.nodes[id].children[i];
            if self.nodes[c].active {
                self.place(c, abs, clip);
            }
        }
    }

    /// Корень и слой содержимого — во весь экран.
    fn fill_roots(&mut self) {
        let s = self.size;
        for id in 0..self.nodes.len().min(2) {
            self.nodes[id].pos = (0, 0);
            self.nodes[id].size = s;
        }
    }

    /// Раскладка экрана под `W × H`: сначала основа 1024×768 и `Auto` по рамкам, затем привязки HD.
    /// Повторная начинает с мест по данным: привязки — прибавка, и сдвиги двух раскладок складывались бы. Перестановки,
    /// которые код экрана сделал после первой, она отменяет — такой экран собирают заново.
    pub fn layout(&mut self, w: i32, h: i32, frame: FrameOf) {
        for n in &mut self.nodes {
            let base = *n.base.get_or_insert((n.pos, n.size, n.depth));
            (n.pos, n.size, n.depth) = base;
        }
        self.size = (1024, 768);
        self.fill_roots();
        self.relayout();
        for id in 0..self.nodes.len() {
            self.auto(id, frame);
        }
        self.size = (w.max(1024), h.max(600));
        self.fill_roots();
        self.relayout();
        super::hd::apply(self);
        self.relayout();
    }

    /// `Auto = Pos` / `Size`: точка — левый верхний угол рамки в координатах родителя, размер — размер
    /// картинки; у кнопки — объединение рамок её шести картинок.
    fn auto(&mut self, id: NodeId, frame: FrameOf) {
        let n = &self.nodes[id];
        let Some(a) = n.param("Auto") else { return };
        let (want_pos, want_size) = (a.contains("Pos"), a.contains("Size"));
        let keys: Vec<String> = match n.kind {
            Kind::Button => BUTTON_IMAGES
                .iter()
                .filter_map(|k| n.param(k).map(|v| key_of(v).to_string()))
                .collect(),
            _ => n
                .param("Image")
                .map(|v| key_of(v).to_string())
                .into_iter()
                .collect(),
        };
        let mut r: Option<Rect> = None;
        for k in keys {
            let Some((l, t, w, h)) = frame(&k) else {
                continue;
            };
            let f = Rect::new(l, t, w as i32, h as i32);
            r = Some(match r {
                None => f,
                Some(u) => {
                    let (x0, y0) = (u.x.min(f.x), u.y.min(f.y));
                    let x1 = (u.x + u.w).max(f.x + f.w);
                    let y1 = (u.y + u.h).max(f.y + f.h);
                    Rect::new(x0, y0, x1 - x0, y1 - y0)
                }
            });
        }
        let Some(r) = r else { return };
        let pa = n.parent.map_or((0, 0), |p| self.nodes[p].abs);
        let n = &mut self.nodes[id];
        if want_pos {
            n.pos = (r.x - pa.0, r.y - pa.1);
        }
        if want_size {
            n.size = (r.w, r.h);
        }
    }
}
