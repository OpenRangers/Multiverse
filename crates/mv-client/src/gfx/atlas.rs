//! Ленивый атлас. Номер рисунка остаётся у формы, даже если страница уже ушла
//! из видеопамяти. Текстуры помещаем в порядке первого показа, чтобы соседи
//! в списке команд чаще попадали в один вызов. Порядок смешивания не меняем.
use super::{Draw, Gfx, Tex, TexId};

const SIDE: u32 = 2048;
const LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rect {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

// Ограничиваем обновление уже загруженной текстуры изменившимся прямоугольником.
// Один пиксель по краю атласа повторяет противоположную сторону по горизонтали.
pub(super) fn change(t: &Tex, new: &[u8]) -> Option<Rect> {
    let stride = t.w as usize * 4;
    let rows = t.pixels.chunks_exact(stride).zip(new.chunks_exact(stride));
    let (mut x, mut y, mut end, mut bottom) = (t.w, t.h, 0, 0);
    for (j, (a, b)) in rows.enumerate() {
        if a == b {
            continue;
        }
        let j = j as u32;
        y = y.min(j);
        bottom = j + 1;
        let (a, b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
        if a[..x as usize] != b[..x as usize] {
            x = a.iter().zip(b).position(|(a, b)| a != b)? as u32;
        }
        if a[end as usize..] != b[end as usize..] {
            end = a.iter().zip(b).rposition(|(a, b)| a != b)? as u32 + 1;
        }
    }
    if x >= end || y >= bottom {
        return None;
    }
    Some(Rect {
        x,
        y,
        w: end - x,
        h: bottom - y,
    })
}

fn take(free: &mut Vec<Rect>, w: u32, h: u32) -> Option<Rect> {
    let (i, _) = free
        .iter()
        .enumerate()
        .filter(|(_, r)| r.w >= w && r.h >= h)
        .min_by_key(|(_, r)| (r.w - w).min(r.h - h))?;
    let r = free.swap_remove(i);
    if r.w > w {
        free.push(Rect {
            x: r.x + w,
            w: r.w - w,
            h: if r.w - w > r.h - h { r.h } else { h },
            ..r
        })
    }
    if r.h > h {
        free.push(Rect {
            y: r.y + h,
            h: r.h - h,
            w: if r.w - w > r.h - h { w } else { r.w },
            ..r
        })
    }
    Some(Rect { w, h, ..r })
}

struct Page {
    texture: wgpu::Texture,
    bind: wgpu::BindGroup,
    bytes: u64,
    last: u64,
    count: usize,
    free: Vec<Rect>,
}

#[derive(Clone, Copy)]
pub(super) struct Slot {
    pub page: usize,
    rect: Rect,
    pub uv: [f32; 4],
}

/// На одном листе корабля десятки кадров, одновременно видны единицы.
/// Не держим весь лист на видеокарте. У границы нужны пиксели соседних
/// кадров (включая повтор по X), как при выборке из целого листа.
pub(super) struct Tile {
    source: Rect,
    slot: Slot,
}
/// Лист длинной анимации (`assets::LONG_PIXELS`) — тоже по кадрам: целиком он не помещается ни в текстуру, ни в запас.
const LONG: u64 = 16_000_000;
fn frame(t: &Tex, d: &Draw) -> Option<Rect> {
    let long = || d.pipe == super::Pipe::Sprite && u64::from(t.w) * u64::from(t.h) > LONG;
    if d.pipe != super::Pipe::Ship && !long() {
        return None;
    }
    let [x, y, u, v] = d.inst.uv;
    if !(0. <= x && x < u && u <= 1.00001 && 0. <= y && y < v && v <= 1.00001) {
        return None;
    }
    let [l, r] = [x, u].map(|q| (q * t.w as f32).round() as u32);
    let [top, b] = [y, v].map(|q| (q * t.h as f32).round() as u32);
    let (w, h) = (r - l, b - top);
    if w == 0 || h == 0 || r > t.w || b > t.h || (w == t.w && h == t.h) || w > 1024 || h > 1024 {
        return None;
    }
    // Кадры обычного листа идут слева направо. Соседние четыре забираем
    // одной пересылкой. UV относительно всего листа, поля остаются родными.
    let (x, w) = if w <= 256 && l.is_multiple_of(w) && t.w.is_multiple_of(w) {
        let x = l / (4 * w) * (4 * w);
        (x, (t.w - x).min(4 * w))
    } else {
        (l, w)
    };
    Some(Rect { x, y: top, w, h })
}

fn crop<'a>(t: &Tex, r: Rect, buf: &'a mut Vec<u8>) -> &'a [u8] {
    buf.clear();
    buf.reserve(((r.w + 2) * (r.h + 2) * 4) as usize);
    let l = r.x.checked_sub(1).unwrap_or(t.w - 1);
    let end = r.x + r.w;
    let right = if end == t.w { 0 } else { end };
    for dy in 0..r.h + 2 {
        let y = (r.y + dy).saturating_sub(1).min(t.h - 1);
        let i = |x: u32| ((y * t.w + x) * 4) as usize;
        buf.extend_from_slice(&t.pixels[i(l)..i(l + 1)]);
        buf.extend_from_slice(&t.pixels[i(r.x)..i(end)]);
        buf.extend_from_slice(&t.pixels[i(right)..i(right + 1)]);
    }
    buf
}

#[derive(Default)]
pub(super) struct Atlas {
    pages: Vec<Option<Page>>,
    frame: u64,
    bytes: u64,
    pub peak: u64,
    pub separate: bool,
    pub uploads: u64,
    scratch: Vec<u8>,
    rows: Vec<u8>,
}

impl Atlas {
    pub fn bind(&self, id: usize) -> &wgpu::BindGroup {
        &self.pages[id].as_ref().unwrap().bind
    }
    pub fn clear_tiles(&mut self, tiles: Vec<Tile>) {
        for f in tiles {
            self.release(Some(f.slot))
        }
    }
    pub fn release(&mut self, slot: Option<Slot>) {
        let Some(s) = slot else { return };
        let page = self.pages[s.page].as_mut().unwrap();
        page.count -= 1;
        if page.count == 0 {
            self.bytes -= page.bytes;
            self.pages[s.page] = None;
        } else {
            page.free.push(s.rect);
        }
    }
    fn evict(&mut self, texes: &mut [Option<Tex>], need: u64) {
        while self.bytes + need > LIMIT {
            let Some((i, page)) = self
                .pages
                .iter()
                .enumerate()
                .filter_map(|(n, p)| p.as_ref().filter(|p| p.last != self.frame).map(|p| (n, p)))
                .min_by_key(|(_, p)| p.last)
            else {
                break;
            };
            self.bytes -= page.bytes;
            self.pages[i] = None;
            for t in texes.iter_mut().flatten() {
                t.tiles.retain(|f| f.slot.page != i);
                if t.slot.is_some_and(|s| s.page == i) {
                    t.slot = None;
                }
            }
        }
    }
    fn find(&mut self, w: u32, h: u32) -> Option<Slot> {
        for (id, p) in self.pages.iter_mut().enumerate().rev() {
            if let Some(p) = p
                && let Some(r) = take(&mut p.free, w + 2, h + 2)
            {
                p.count += 1;
                p.last = self.frame;
                return Some(slot(id, r, true));
            }
        }
        None
    }
}

fn slot(page: usize, r: Rect, pad: bool) -> Slot {
    let uv = if pad {
        [r.x + 1, r.y + 1, r.w - 2, r.h - 2].map(|v| v as f32 / SIDE as f32)
    } else {
        [0., 0., 1., 1.]
    };
    Slot { page, rect: r, uv }
}

// Рамка под линейную фильтрацию. Как у отдельной текстуры:
// повтор по ширине (планета), крайний пиксель по высоте.
fn padded<'a>(raw: &[u8], w: u32, h: u32, tmp: &'a mut Vec<u8>) -> &'a [u8] {
    let row = w as usize * 4;
    let stride = row + 8;
    tmp.clear();
    tmp.reserve(stride * (h as usize + 2));
    for y in 0..h + 2 {
        let i = y.saturating_sub(1).min(h - 1) as usize * row;
        let line = &raw[i..i + row];
        tmp.extend_from_slice(&line[row - 4..]);
        tmp.extend_from_slice(line);
        tmp.extend_from_slice(&line[..4]);
    }
    tmp
}

/// Негодную страницу не регистрируем. Повтор только один, после вытеснения.
fn allocate_page<T>(mut attempt: impl FnMut(bool) -> Option<T>) -> Option<T> {
    attempt(false).or_else(|| attempt(true))
}

impl Gfx {
    fn place(&mut self, w: u32, h: u32, tile: bool) -> Option<Slot> {
        // У вырезки листа в UV входят координаты на общей странице и поле
        // из соседних пикселей. Ограничение площади только для целых картинок.
        let pad =
            tile || (!self.atlas.separate && w + 2 <= SIDE && h + 2 <= SIDE && w * h <= 384 * 384);
        debug_assert!(!tile || (w + 2 <= SIDE && h + 2 <= SIDE));
        if pad && let Some(s) = self.atlas.find(w, h) {
            return Some(s);
        }
        let (pw, ph) = if pad { (SIDE, SIDE) } else { (w, h) };
        let bytes = u64::from(pw) * u64::from(ph) * 4;
        let (texture, bind) = allocate_page(|retry| {
            // LIMIT вытеснит все старые страницы, оставив только используемые в этом кадре.
            self.atlas
                .evict(&mut self.texes, if retry { LIMIT } else { bytes });
            self.make_page(pw, ph)
        })?;
        let mut free = vec![Rect {
            x: 0,
            y: 0,
            w: pw,
            h: ph,
        }];
        let rect = if pad {
            take(&mut free, w + 2, h + 2).unwrap()
        } else {
            free.pop().unwrap()
        };
        let page = Page {
            texture,
            bind,
            bytes,
            last: self.atlas.frame,
            count: 1,
            free,
        };
        self.atlas.bytes += bytes;
        self.atlas.peak = self.atlas.peak.max(self.atlas.bytes);
        let idx = if let Some(i) = self.atlas.pages.iter().position(Option::is_none) {
            self.atlas.pages[i] = Some(page);
            i
        } else {
            self.atlas.pages.push(Some(page));
            self.atlas.pages.len() - 1
        };
        Some(slot(idx, rect, pad))
    }
    fn lookup(&self, d: &Draw) -> Option<Slot> {
        let t = self.texes.get(d.tex)?.as_ref()?;
        if !self.atlas.separate
            && let Some(src) = frame(t, d)
        {
            t.tiles.iter().find(|f| f.source == src).map(|f| f.slot)
        } else {
            t.slot
        }
    }
    fn ensure(&mut self, d: &Draw) -> Option<Slot> {
        let id = d.tex;
        let t = self.texes.get(id)?.as_ref()?;
        if t.w == 0 || t.h == 0 {
            return None;
        }
        let at = self.lookup(d);
        if at.is_some() && (!t.dirty || (!self.atlas.separate && frame(t, d).is_some())) {
            return at;
        }
        self.texes[id].as_mut()?.wake();
        let t = self.texes[id].as_ref()?;
        let source = if self.atlas.separate {
            None
        } else {
            frame(t, d)
        };
        let (mut w, mut h) = source.map_or((t.w, t.h), |r| (r.w, r.h));
        let limit = self.device.limits().max_texture_dimension_2d;
        let scaled = if source.is_none() && (t.reduce || w.max(h) > limit) {
            if w.max(h) > limit && super::GpuLimits::current() == super::GpuLimits::Old {
                eprintln!("текстура превышает предел старой видеокарты: {w}×{h}, предел {limit}");
            }
            while w.max(h) > limit || (w == t.w && h == t.h && w.max(h) > 1) {
                w = w.div_ceil(2);
                h = h.div_ceil(2);
            }
            Some(shrink(t, w, h))
        } else {
            None
        };
        let mut s = at.or_else(|| self.place(w, h, source.is_some()))?;
        let t = self.texes[id].as_mut().unwrap();
        let mut r = s.rect;
        let mut stride = r.w;
        let data = if let Some(src) = source {
            s.uv = [
                (r.x + 1) as f32 - src.x as f32,
                (r.y + 1) as f32 - src.y as f32,
                t.w as f32,
                t.h as f32,
            ]
            .map(|a| a / SIDE as f32);
            t.tiles.push(Tile {
                source: src,
                slot: s,
            });
            crop(t, src, &mut self.atlas.scratch)
        } else {
            t.slot = Some(s);
            t.dirty = false;
            let patch = t.patch.take().filter(|p| {
                at.is_some()
                    && scaled.is_none()
                    && (w == r.w || (p.x > 0 && p.y > 0 && p.x + p.w < t.w && p.y + p.h < t.h))
            });
            let px = scaled.as_deref().unwrap_or(&t.pixels);
            if let Some(p) = patch {
                let pad = u32::from(w != r.w);
                r = Rect {
                    x: r.x + p.x + pad,
                    y: r.y + p.y + pad,
                    ..p
                };
                stride = t.w;
                let start = (p.y * stride + p.x) * 4;
                let end = start + ((p.h - 1) * stride + p.w) * 4;
                &px[start as usize..end as usize]
            } else if w == r.w {
                px
            } else {
                padded(px, w, h, &mut self.atlas.scratch)
            }
        };
        if let Some(stats) = &mut self.timing {
            *stats.uploads.entry((r.w, r.h)).or_default() += 1;
        }
        // Выравнивание строк на стороне клиента позволяет отдать
        // сплошной буфер очереди за одну операцию.
        let data = if r.w >= 128 && (stride != r.w || !stride.is_multiple_of(64)) {
            let dst = r.w.next_multiple_of(64);
            let rows = &mut self.atlas.rows;
            rows.resize((dst * r.h * 4) as usize, 0);
            for (dst, src) in rows
                .chunks_exact_mut((dst * 4) as usize)
                .zip(data.chunks((stride * 4) as usize))
            {
                let n = (r.w * 4) as usize;
                dst[..n].copy_from_slice(&src[..n]);
            }
            stride = dst;
            &rows[..]
        } else {
            data
        };
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.atlas.pages[s.page].as_ref().unwrap().texture,
                origin: wgpu::Origin3d {
                    x: r.x,
                    y: r.y,
                    z: 0,
                },
                mip_level: 0,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * stride),
                rows_per_image: Some(r.h),
            },
            wgpu::Extent3d {
                width: r.w,
                height: r.h,
                depth_or_array_layers: 1,
            },
        );
        self.atlas.uploads += 1;
        Some(s)
    }
    pub(super) fn prepare(&mut self, draws: &[Draw]) -> Vec<Option<Slot>> {
        self.atlas.frame += 1;
        self.mark(draws);
        // Сначала пометить ВСЕ страницы кадра. Поздние слои нельзя вытеснять
        // при загрузке первого, даже если кадр целиком превысил бюджет.
        for d in draws {
            if let Some(s) = self.lookup(d) {
                self.atlas.pages[s.page].as_mut().unwrap().last = self.atlas.frame;
            }
        }
        self.atlas.evict(&mut self.texes, 0);
        draws.iter().map(|d| self.ensure(d)).collect()
    }
    pub(super) fn slot(&self, t: TexId) -> Option<Slot> {
        self.texes.get(t)?.as_ref()?.slot
    }
}

// Усреднение с учётом прозрачности, без тёмной каймы у портретов и планет.
// Размер элемента, шаг анимации и маски попадания остаются исходными.
fn shrink(t: &Tex, w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let ys = y * t.h / h..(y + 1) * t.h / h;
        for x in 0..w {
            let xs = x * t.w / w..(x + 1) * t.w / w;
            let n = xs.len() as u32 * ys.len() as u32;
            let mut rgb = [0u32; 3];
            let mut a = 0;
            for j in ys.clone() {
                for i in xs.clone() {
                    let at = ((j * t.w + i) * 4) as usize;
                    let px = &t.pixels[at..at + 4];
                    let alpha = u32::from(px[3]);
                    for k in 0..3 {
                        rgb[k] += u32::from(px[k]) * alpha;
                    }
                    a += alpha;
                }
            }
            out.extend(rgb.map(|v| ((v + a / 2) / a.max(1)) as u8));
            out.push(((a + n / 2) / n) as u8);
        }
    }
    out
}
