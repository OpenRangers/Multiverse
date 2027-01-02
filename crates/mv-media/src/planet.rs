use crate::psd::{self, Psd};
use crate::{Error, Result, Rgba};
use std::sync::OnceLock;

/// Ширина карты-полосы у всех планет установки.
pub const MAP_W: u32 = 512;
/// Общий период всех допустимых ширин карт: степени двойки от 16.
const MAX_MAP_W: u32 = 2048;

fn bad(s: impl Into<String>) -> Error {
    Error::Bad(format!("планета: {}", s.into()))
}

/// Серая 8-битная картинка (карта света, образ и маска атмосферы).
#[derive(Clone, PartialEq, Eq)]
pub struct Gray {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl std::fmt::Debug for Gray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Gray({}x{})", self.w, self.h)
    }
}

impl Gray {
    /// У карты света каналы равны, у образа и маски атмосферы нужен красный.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let im = image::load_from_memory(bytes)?.to_rgb8();
        let (w, h) = im.dimensions();
        Ok(Self {
            w,
            h,
            px: im.pixels().map(|pixel| pixel[0]).collect(),
        })
    }

    pub fn get(&self, x: u32, y: u32) -> u8 {
        self.px[(y as usize) * (self.w as usize) + x as usize]
    }

    /// Центральный фрагмент поворота. Для маски атмосферы это середина увеличенного холста.
    pub fn rotated(&self, angle: u8, w: u32, h: u32, outside: Option<u8>) -> Gray {
        self.rotate_at(
            angle,
            w,
            h,
            (i64::from(w / 2), i64::from(h / 2)),
            outside.unwrap_or(0),
        )
    }

    /// Диск берёт свет со смещением 3 в уже повёрнутой карте.
    fn disk_light(&self, angle: u8, w: u32, h: u32) -> Gray {
        self.rotate_at(
            angle,
            w,
            h,
            (i64::from(self.w / 2) - 3, i64::from(self.h / 2) - 3),
            0,
        )
    }

    /// Поворот по строкам. Центр повёрнутого четырёхугольника на выходе — `center`.
    fn rotate_at(&self, angle: u8, w: u32, h: u32, center: (i64, i64), outside: u8) -> Gray {
        #[derive(Clone, Copy)]
        struct Point {
            x: i64,
            y: i64,
            u: i64,
            v: i64,
        }

        // Положительные половины — вверх, отрицательные числа — к нулю.
        fn round(x: f64) -> i64 {
            if x < 0.0 { x as i64 } else { (x + 0.5) as i64 }
        }

        fn edge(a: Point, b: Point, y: i64) -> Option<Point> {
            if y < a.y || y > b.y || a.y == b.y {
                return None;
            }
            let t = (y - a.y) as f64 / (b.y - a.y) as f64;
            Some(Point {
                x: a.x + ((b.x - a.x) as f64 * t) as i64,
                y,
                u: a.u + round((b.u - a.u) as f64 * t),
                v: a.v + round((b.v - a.v) as f64 * t),
            })
        }

        let mut px = vec![outside; w as usize * h as usize];
        let (sin, cos) = (f64::from(angle) / 256.0 * 360.0 * 0.01745329222).sin_cos();
        let corner = |u: i64, v: i64| {
            let x = (u - i64::from(self.w / 2)) as f64;
            let y = (v - i64::from(self.h / 2)) as f64;
            Point {
                x: center.0 + round(x * cos - y * sin),
                y: center.1 + round(y * cos + x * sin),
                u,
                v,
            }
        };
        let (r, b) = (i64::from(self.w) - 1, i64::from(self.h) - 1);
        let corners = [corner(0, 0), corner(r, 0), corner(r, b), corner(0, b)];
        let first = match angle {
            0..=64 => 0,
            65..=128 => 3,
            129..=192 => 2,
            _ => 1,
        };
        let [top, right, bottom, left] = std::array::from_fn(|i| corners[(first + i) % 4]);
        for y in 0..i64::from(h) {
            // Общую строку двух сторон заполняет нижняя сторона.
            let side = |mid| edge(mid, bottom, y).or_else(|| edge(top, mid, y));
            let (Some(a), Some(b)) = (side(left), side(right)) else {
                continue;
            };
            let n = b.x - a.x + 1;
            if n <= 0 {
                continue;
            }
            let du = ((b.u - a.u) << 16) / n;
            let dv = ((b.v - a.v) << 16) / n;
            for x in a.x.max(0)..=b.x.min(i64::from(w) - 1) {
                let i = x - a.x;
                let u = a.u + ((i * du) >> 16);
                let v = a.v + ((i * dv) >> 16);
                if (0..i64::from(self.w)).contains(&u) && (0..i64::from(self.h)).contains(&v) {
                    px[y as usize * w as usize + x as usize] = self.get(u as u32, v as u32);
                }
            }
        }
        Gray { w, h, px }
    }
}

/// Строка таблицы шара.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SphereRow {
    /// Размах: первый и последний пиксели строки с `a6 ≠ 0` — мягкий край входит.
    pub l: u32,
    pub r: u32,
    /// Краевых пикселей слева и справа: они рисуются с альфой `4 · a6`, остальные пиксели размаха — с 255.
    pub left: u32,
    pub right: u32,
    /// Столбец половины карты `0..W/2` для пикселей `l..=r` (`r − l + 1` значений).
    pub t: Vec<u16>,
}

/// Таблица шара по маске: на каждую строку маски — строка таблицы или `None` (строка целиком прозрачна). Строка у
/// полюса без полностью непрозрачного пикселя — из одних краевых и рисуется.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sphere {
    pub w: u32,
    pub h: u32,
    /// Ширина карты `W`, под которую построена таблица.
    pub map_w: u32,
    pub rows: Vec<Option<SphereRow>>,
    /// Шестибитная альфа маски (`альфа >> 2`), `w·h`.
    pub a6: Vec<u8>,
}

/// Столбцы `T[0..=span]` одной строки: `x = ⌊hw·(1 − cos θ) + 0,5⌋`, `θ = π·t/(W/2)`, `hw = span/2` вещественное;
/// позднее `t` перезаписывает раннее, пустой левый сосед получает то же `t`. `π` — константа библиотеки 3,1415926: она
/// решает, в какой из двух средних пикселей попадёт `t = 128`.
#[allow(clippy::approx_constant)]
pub fn sphere_columns(span: u32, map_w: u32) -> Vec<u16> {
    let half = map_w / 2;
    let hw = f64::from(span) / 2.0;
    let mut t = vec![0u16; span as usize + 1];
    for k in 0..half {
        let theta = 3.141_592_6 * f64::from(k) / f64::from(half);
        let x = (hw * (1.0 - theta.cos()) + 0.5)
            .floor()
            .clamp(0.0, f64::from(span)) as usize;
        t[x] = k as u16;
        if x > 0 && t[x - 1] == 0 {
            t[x - 1] = k as u16;
        }
    }
    t
}

/// Краевые пиксели строки, `alpha` — от края размаха внутрь: до первого `a6 = 63` или до спада альфы. Слева
/// пиксель перед спадом — ещё краевой; справа он и равные ему подряд — уже внутренние.
fn edge(alpha: impl DoubleEndedIterator<Item = u8> + Clone, right: bool) -> u32 {
    let mut n = 0u32;
    // Сколько последних пикселей подряд с одной альфой.
    let mut same = 0u32;
    let mut prev = None;
    for a in alpha {
        match prev {
            Some(p) if a < p => return if right { n - same } else { n },
            Some(p) if a == p => same += 1,
            _ => same = 1,
        }
        if a >> 2 == 63 {
            return n;
        }
        n += 1;
        prev = Some(a);
    }
    n
}

impl Sphere {
    /// Таблица по альфе маски (RGBA) для карты ширины `map_w`.
    pub fn from_mask(mask: &Rgba, map_w: u32) -> Sphere {
        let (w, h) = (mask.w, mask.h);
        let a6: Vec<u8> = mask
            .px
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[3] >> 2)
            .collect();
        let rows = (0..h)
            .map(|y| {
                let row = &a6[(y * w) as usize..((y + 1) * w) as usize];
                let l = row.iter().position(|&a| a != 0)? as u32;
                let r = row.iter().rposition(|&a| a != 0)? as u32;
                let alpha = (l..=r).map(|x| mask.get(x, y)[3]);
                Some(SphereRow {
                    l,
                    r,
                    left: edge(alpha.clone(), false),
                    right: edge(alpha.rev(), true),
                    t: sphere_columns(r - l, map_w),
                })
            })
            .collect();
        Sphere {
            w,
            h,
            map_w,
            rows,
            a6,
        }
    }

    /// Что рисуется в пикселе маски `(x, y)`: столбец половины карты и `None` для внутренней части (альфа 255) или
    /// `Some(a6)` для краевого пикселя. `None` целиком — пиксель не рисуется.
    pub fn pixel(&self, x: u32, y: u32) -> Option<(u16, Option<u8>)> {
        let row = self.rows.get(y as usize)?.as_ref()?;
        if !(row.l..=row.r).contains(&x) {
            return None;
        }
        // Столбец — из общей таблицы и у краевых пикселей.
        let t = row.t[(x - row.l) as usize];
        let edge = x - row.l < row.left || row.r - x < row.right;
        Some((t, edge.then(|| self.a6[(y * self.w + x) as usize])))
    }
}

/// Счётчик библиотеки: `A_k` — значение после `k` прибавлений `1/63` в двойной точности, `k = 0..=63`.
fn counter() -> [f64; 64] {
    let step = 1.0 / 63.0;
    let mut a = [0.0f64; 64];
    let mut acc = 0.0f64;
    for v in &mut a {
        *v = acc;
        acc += step;
    }
    a
}

/// Таблица `M`: `M[l][b] = trunc(63 · A_l · cos(1,5707963 · |A_l − A_b|))`, 64×64 байта, строка — `l`,
/// столбец — `b`.
// Константа библиотеки 1,5707963 — не точное π/2: на 21 клетку таблицы это даёт единицу разницы.
#[allow(clippy::approx_constant)]
pub fn table_m() -> &'static [u8; 4096] {
    static T: OnceLock<[u8; 4096]> = OnceLock::new();
    T.get_or_init(|| {
        let a = counter();
        let mut t = [0u8; 4096];
        for l in 0..64 {
            for b in 0..64 {
                let v = 63.0 * a[l] * (1.570_796_3 * (a[l] - a[b]).abs()).cos();
                t[l * 64 + b] = v as u8;
            }
        }
        t
    })
}

/// Таблица `E`: `E[a][c] = ⌊c · A_a + 0,5⌋`, 64×64 байта, строка — `a6`, столбец — `c`.
pub fn table_e() -> &'static [u8; 4096] {
    static T: OnceLock<[u8; 4096]> = OnceLock::new();
    T.get_or_init(|| {
        let a = counter();
        let mut t = [0u8; 4096];
        for (r, &ar) in a.iter().enumerate() {
            for c in 0..64 {
                t[r * 64 + c] = (c as f64 * ar + 0.5) as u8;
            }
        }
        t
    })
}

/// Таблица атмосферы: `round(m · o / 255)` с округлением половины вверх, 256×256 байт, строка — маска `m`, столбец —
/// образ `o`. Спецификация: совпадает с точным округлением во всех клетках — считается целыми числами.
pub fn table_atm() -> &'static [u8; 65536] {
    static T: OnceLock<Box<[u8; 65536]>> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = Box::new([0u8; 65536]);
        for m in 0..256usize {
            for o in 0..256usize {
                t[m * 256 + o] = ((2 * m * o + 255) / 510) as u8;
            }
        }
        t
    })
}

/// `M[l][b]` — яркость поверхности с двумя каналами; `l`, `b` — шестибитные.
pub fn m_lookup(l: u8, b: u8) -> u8 {
    table_m()[usize::from(l.min(63)) * 64 + usize::from(b.min(63))]
}

/// `E[a][c]` — край облака; `a`, `c` — шестибитные.
pub fn e_lookup(a: u8, c: u8) -> u8 {
    table_e()[usize::from(a.min(63)) * 64 + usize::from(c.min(63))]
}

/// Палитра света: для каждой из 256 записей — 64 цвета 565, уровень `l`: `c = trunc(цвет · l/63)`.
pub fn light_palette(palette: &[[u8; 3]]) -> Vec<u16> {
    let mut out = vec![0u16; 256 * 64];
    for (i, c) in palette.iter().take(256).enumerate() {
        for l in 0..64u32 {
            let f = f64::from(l) / 63.0;
            let [r, g, b] = c.map(|v| (f64::from(v) * f) as u32);
            out[i * 64 + l as usize] = ((r >> 3) << 11 | (g >> 2) << 5 | (b >> 3)) as u16;
        }
    }
    out
}

/// Слой планеты: карта PSD и её палитра света.
#[derive(Clone, Debug)]
pub struct MapLayer {
    pub map: Psd,
    /// `256 × 64` цветов 565.
    pub lit: Vec<u16>,
}

impl MapLayer {
    pub fn new(map: Psd) -> Self {
        let lit = light_palette(&map.palette);
        Self { map, lit }
    }
}

/// Образ и маска атмосферы, серые.
#[derive(Clone, Debug)]
pub struct Atmosphere {
    pub image: Gray,
    pub mask: Gray,
}

/// Всё, что нужно для рисования одной планеты: таблица шара, карта света, слои, атмосфера.
#[derive(Clone, Debug)]
pub struct PlanetAssets {
    /// Диаметр диска `D` (размер маски).
    pub diameter: u32,
    pub sphere: Sphere,
    /// Карта света `Light<D>` (квадрат `D+4`).
    pub light: Gray,
    pub surface: MapLayer,
    /// Облака `Cloud0..2` (до трёх), снизу вверх.
    pub clouds: Vec<MapLayer>,
    /// Образ и маска атмосферы, если файлы есть.
    pub atmosphere: Option<Atmosphere>,
}

/// Путь маски, карты света, образа и маски атмосферы для диаметра `D`.
pub fn mask_path(d: u32) -> String {
    format!("DATA/Planet/Mask{d}.png")
}

pub fn light_path(d: u32) -> String {
    format!("DATA/Planet/Light{d}.png")
}

pub fn atm_paths(d: u32) -> [String; 2] {
    [
        format!("DATA/Atm/2Atm{d}.png"),
        format!("DATA/Atm/2mask{d}.png"),
    ]
}

/// Файл карты по ключу ресурса конфигурации: `Bm.Planet2.T.<D>.<имя>` → `DATA/Planet2/<D>/<имя>.psd`,
/// `Bm.Planet2.C.<D>.<имя>` → `DATA/Planet2/<D>/cloud/<имя>.psd` (`<D>` может быть `Solar`).
pub fn resource_path(key: &str) -> Option<String> {
    let rest = key.strip_prefix("Bm.Planet2.")?;
    let mut it = rest.splitn(3, '.');
    let (kind, dir, name) = (it.next()?, it.next()?, it.next()?);
    if dir.is_empty() || name.is_empty() {
        return None;
    }
    match kind {
        "T" => Some(format!("DATA/Planet2/{dir}/{name}.psd")),
        "C" => Some(format!("DATA/Planet2/{dir}/cloud/{name}.psd")),
        _ => None,
    }
}

/// Диаметр `D = 2R` по радиусу из конфигурации.
pub fn diameter(radius: u32) -> u32 {
    radius * 2
}

/// Размер узла планеты для выбора мышью: `(R + 5)·2`.
pub fn pick_size(radius: u32) -> u32 {
    (radius + 5) * 2
}

fn read(vfs: &mv_data::Vfs, path: &str) -> Result<Vec<u8>> {
    vfs.read(path).map_err(|e| bad(e.to_string()))
}

/// Загрузить планету: карта поверхности `surface_path`, облака `clouds` (пути PSD) и файлы диаметра `diameter`
/// (маска, свет, атмосфера, если она есть).
pub fn load(
    vfs: &mv_data::Vfs,
    surface_path: &str,
    clouds: &[&str],
    diameter: u32,
) -> Result<PlanetAssets> {
    let map = |p: &str| psd::decode(&read(vfs, p)?).map_err(|e| bad(format!("{p}: {e}")));
    let mask = crate::decode("png", &read(vfs, &mask_path(diameter))?)?;
    let light = Gray::decode(&read(vfs, &light_path(diameter))?)?;
    let surface = map(surface_path)?;
    let clouds = clouds.iter().map(|p| map(p)).collect::<Result<Vec<_>>>()?;
    let [ai, am] = atm_paths(diameter);
    let atmosphere = if vfs.exists(&ai) && vfs.exists(&am) {
        Some(Atmosphere {
            image: Gray::decode(&read(vfs, &ai)?)?,
            mask: Gray::decode(&read(vfs, &am)?)?,
        })
    } else {
        None
    };
    PlanetAssets::new(&mask, light, surface, clouds, atmosphere)
}

impl PlanetAssets {
    pub fn new(
        mask: &Rgba,
        light: Gray,
        surface: Psd,
        clouds: Vec<Psd>,
        atmosphere: Option<Atmosphere>,
    ) -> Result<Self> {
        let (mw, mh) = (surface.w, surface.h);
        if !mw.is_power_of_two() || !(16..=MAX_MAP_W).contains(&mw) || mh > mw / 2 {
            return Err(bad(format!("карта {mw}x{mh}")));
        }
        if mh < mask.h {
            return Err(bad(format!("высота карты {mh}, а маски {}", mask.h)));
        }
        if let Some(c) = clouds.iter().find(|c| (c.w, c.h) != (mw, mh)) {
            return Err(bad(format!(
                "облако {}x{}, поверхность {mw}x{mh}",
                c.w, c.h
            )));
        }
        if light.w == 0 || light.h == 0 {
            return Err(bad("пустая карта света"));
        }
        Ok(Self {
            diameter: mask.w,
            sphere: Sphere::from_mask(mask, mw),
            light,
            surface: MapLayer::new(surface),
            clouds: clouds.into_iter().map(MapLayer::new).collect(),
            atmosphere,
        })
    }
}

/// «Поверх» для прямой альфы.
fn over(dst: &mut [u8], src: [u8; 4]) {
    let sa = u32::from(src[3]);
    if sa == 0 {
        return;
    }
    let da = u32::from(dst[3]);
    if sa == 255 || da == 0 {
        dst.copy_from_slice(&src);
        return;
    }
    // Всё в масштабе 255·255.
    let oa = sa * 255 + da * (255 - sa);
    for k in 0..3 {
        let c = u32::from(src[k]) * sa * 255 + u32::from(dst[k]) * da * (255 - sa);
        dst[k] = ((c + oa / 2) / oa) as u8;
    }
    dst[3] = ((oa + 127) / 255) as u8;
}

fn rgba565(c: u16, a: u8) -> [u8; 4] {
    let [r, g, b] = crate::gi::rgb565(c);
    [r, g, b, a]
}

/// Вид слоя: какая из трёх функций рисования игры.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    Surface,
    Cloud,
}

fn draw_layer(
    out: &mut Rgba,
    origin: u32,
    s: &Sphere,
    light: &Gray,
    layer: &MapLayer,
    offset: i32,
    pass: Pass,
) {
    let m = &layer.map;
    let mw = i64::from(m.w);
    let two_bytes = m.channels >= 2 && m.packing != psd::Packing::Png;
    for y in 0..s.h.min(m.h) {
        let Some(row) = s.rows[y as usize].as_ref() else {
            continue;
        };
        let map_row = (y as usize) * (m.w as usize);
        for x in row.l..=row.r {
            let Some((t, edge)) = s.pixel(x, y) else {
                continue;
            };
            let u = (i64::from(t) + i64::from(offset)).rem_euclid(mw) as usize;
            let i = usize::from(m.index[map_row + u]);
            let b = m.ch1.as_ref().map(|c| c[map_row + u]);
            let mut l = light.get(x, y) >> 2;
            let a = match pass {
                Pass::Surface => {
                    // Поверхность с двумя каналами (`Planet3`): `l' = M[l][b >> 2]`; канал 1 — «уровень света, при
                    // котором точка ярче всего», а не множитель. Один канал и PNG — `Planet2`, `l = L >> 2`.
                    if let (Some(b), true) = (b, two_bytes) {
                        l = m_lookup(l, b >> 2);
                    }
                    edge.map_or(255, |a6| a6 * 4)
                }
                Pass::Cloud => {
                    // Облако (`Planet4`): альфа внутри диска — канал 1 как есть, на мягком краю — `4 · E[a6][c]`.
                    let b = b.unwrap_or(255);
                    edge.map_or(b, |a6| e_lookup(a6, b >> 2) * 4)
                }
            };
            let c = rgba565(layer.lit[i * 64 + usize::from(l)], a);
            let (ox, oy) = (origin + x, origin + y);
            let k = ((oy as usize) * (out.w as usize) + ox as usize) * 4;
            match pass {
                Pass::Surface => out.px[k..k + 4].copy_from_slice(&c),
                Pass::Cloud => over(&mut out.px[k..k + 4], c),
            }
        }
    }
}

/// Атмосфера поверх всего холста: маска повёрнута на угол света, `v = round(образ·маска/255)` (таблица), цвет один —
/// `AtmColor & 0xF8`, альфа `v & 0xF8`.
fn draw_atmosphere(out: &mut Rgba, atm: &Atmosphere, angle: u8, color: [u8; 3]) {
    let (w, h) = (atm.image.w, atm.image.h);
    let mask = atm.mask.rotated(angle, w, h, Some(0));
    let table = table_atm();
    let [r, g, b] = color.map(|c| c & 0xF8);
    // Центр образа — центр холста.
    let ox = (i64::from(out.w) - i64::from(w)) / 2;
    let oy = (i64::from(out.h) - i64::from(h)) / 2;
    for y in 0..h {
        for x in 0..w {
            let v = table[usize::from(mask.get(x, y)) * 256 + usize::from(atm.image.get(x, y))];
            let a = v & 0xF8;
            let (tx, ty) = (i64::from(x) + ox, i64::from(y) + oy);
            if a == 0 || tx < 0 || ty < 0 || tx >= i64::from(out.w) || ty >= i64::from(out.h) {
                continue;
            }
            let k = ((ty as usize) * (out.w as usize) + tx as usize) * 4;
            over(&mut out.px[k..k + 4], [r, g, b, a]);
        }
    }
}

/// Отступ образа атмосферы от диска: холст с ней — `D+12`, без неё — `D+1`.
pub const ATM_PAD: u32 = 6;
/// Диск стоит на пиксель правее и ниже середины атмосферы: его левый верхний пиксель —
/// в точке планеты `+ 1 − D/2`, то есть 7 с атмосферой и 1 без неё.
pub const DISK_SHIFT: u32 = 1;

/// Нарисовать планету.
///
/// * `offset` — смещение карты поверхности в столбцах, со знаком;
/// * `cloud_offsets[k]` — смещение облака `k` (нет значения — 0);
/// * `light_angle` — угол света;
/// * `atm_color` — цвет атмосферы `AtmColor`; `None` — без атмосферы (её не рисуют и при отсутствии файлов).
///
/// Холст — `(D+1)×(D+1)` без атмосферы, `(D+12)×(D+12)` с ней; точка планеты — пиксель `⌊размер/2⌋`, диск — от
/// `+ 1 − D/2` до `+ D/2` от неё ([`DISK_SHIFT`]), атмосфера и кольца — без сдвига.
pub fn render(
    a: &PlanetAssets,
    offset: i32,
    cloud_offsets: &[i32],
    light_angle: u8,
    atm_color: Option<[u8; 3]>,
) -> Rgba {
    let s = &a.sphere;
    let atm = atm_color.zip(a.atmosphere.as_ref());
    let (pad, origin) = if atm.is_some() {
        (2 * ATM_PAD, ATM_PAD + DISK_SHIFT)
    } else {
        (1, DISK_SHIFT)
    };
    let mut out = Rgba::new(s.w + pad, s.h + pad);
    let light = a.light.disk_light(light_angle, s.w, s.h);
    draw_layer(
        &mut out,
        origin,
        s,
        &light,
        &a.surface,
        offset,
        Pass::Surface,
    );
    for (k, c) in a.clouds.iter().enumerate() {
        let off = cloud_offsets.get(k).copied().unwrap_or(0);
        draw_layer(&mut out, origin, s, &light, c, off, Pass::Cloud);
    }
    if let Some((color, at)) = atm {
        draw_atmosphere(&mut out, at, light_angle, color);
    }
    out
}

/// Угол света для планеты в точке `planet` и звезды в точке `star` (координаты системы, ось Y вниз):
/// `trunc(atan2(−(Px − Sx), Py − Sy) · 180/π · 256/360)` по модулю 256. Звезда сверху — 0, справа — 64, снизу — 128,
/// слева — 192.
pub fn light_angle(planet: (f64, f64), star: (f64, f64)) -> u8 {
    let a = (-(planet.0 - star.0)).atan2(planet.1 - star.1);
    let v = (a.to_degrees() * 256.0 / 360.0).trunc() as i64;
    v.rem_euclid(256) as u8
}

/// Такт сцены между сутками, мс; на плёнке суток такт — её шаг.
pub const TICK_MS: f64 = 18.0;

/// Срок из данных, мс, в тактах сцены: `max(1, Round(мс / 18))`, половина — к чётному.
pub fn scene_ticks(ms: f64) -> u32 {
    (ms / TICK_MS).round_ties_even().clamp(1.0, 1e9) as u32
}

/// Равномерное вращение слоя: каждые `period_ms` — в целых тактах сцены — к смещению прибавляется `step`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spin {
    pub period_ms: u32,
    pub step: i32,
}

impl Default for Spin {
    /// Поверхность по умолчанию: шаг −1 каждые 100 мс — 6 тактов (оборот между сутками ≈55,3 с).
    fn default() -> Self {
        Self {
            period_ms: 100,
            step: -1,
        }
    }
}

impl Spin {
    /// Поверхность с `SpeedRotate` (`T`, мс) и `StepRotate` (`d`) из данных планеты.
    pub fn surface(period_ms: u32, step: i32) -> Self {
        Self { period_ms, step }
    }

    /// Раз в сколько тактов сцены слой делает шаг.
    pub fn ticks(&self) -> u32 {
        scene_ticks(f64::from(self.period_ms))
    }

    /// Вращение облака с относительной скоростью `v` (`Cloud<i>=v,ключ`) при вращении поверхности `self`:
    /// `v > −1` — шаг +1 каждые `max(10, round(1000 / (1000/T · (1 + v))))` мс, `v < −1` — шаг −1 каждые
    /// `max(10, round(1000 / (1000/T · (−v − 1))))` мс, `v = −1` — слой стоит; при `d > 0` смещение облака растёт на
    /// его шаг, иначе убывает.
    pub fn cloud(&self, v: f64) -> Spin {
        let t = f64::from(self.period_ms.max(1));
        let (k, factor) = if v > -1.0 {
            (1, 1.0 + v)
        } else if v < -1.0 {
            (-1, -v - 1.0)
        } else {
            return Spin {
                period_ms: self.period_ms,
                step: 0,
            };
        };
        let period = (1000.0 / (1000.0 / t * factor))
            .round()
            .clamp(10.0, f64::from(u32::MAX)) as u32;
        Spin {
            period_ms: period,
            step: if self.step > 0 { k } else { -k },
        }
    }
}

/// Вращение одной планеты: смещение карты каждого слоя (поверхность, затем облака) и сколько тактов сцены
/// осталось до его шага. Новая планета и загруженный сейв — со смещений 0.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    layers: Vec<(i32, u32)>,
}

impl Turn {
    /// Счётчики заново, смещения прежние: планета появилась на сцене или началась плёнка суток — первый шаг каждого слоя
    /// на ближайшем такте.
    pub fn restart(&mut self) {
        for l in &mut self.layers {
            l.1 = 1;
        }
    }

    /// Прошло `ticks` тактов сцены; `spins` — слои по порядку.
    pub fn advance(&mut self, spins: &[Spin], ticks: u64) {
        self.layers.resize(spins.len(), (0, 1));
        for ((offset, left), s) in self.layers.iter_mut().zip(spins) {
            let first = u64::from(*left);
            if ticks < first {
                *left -= ticks as u32;
                continue;
            }
            let n = u64::from(s.ticks());
            let (more, rest) = ((ticks - first) / n, (ticks - first) % n);
            *left = (n - rest) as u32;
            let steps = ((1 + more) % u64::from(MAX_MAP_W)) as i64 * i64::from(s.step);
            *offset = (i64::from(*offset) + steps).rem_euclid(i64::from(MAX_MAP_W)) as i32;
        }
    }

    /// Смещения слоёв, `0..MAX_MAP_W`.
    pub fn offsets(&self) -> impl Iterator<Item = i32> + '_ {
        self.layers.iter().map(|l| l.0)
    }
}

/// Разбор скорости облачного слоя из значения `Cloud<layer>=v,ключ`. Слой 0 — десятичная дробь: цифры до первой `.` или `,` — целая часть, после неё — дробная, прочие знаки
/// пропускаются, `-` где угодно — минус. Слои 1 и 2 — все цифры подряд как одно целое (`1.00` → 100, `0.80` → 80),
/// знак не учитывается.
pub fn cloud_speed(layer: usize, s: &str) -> f64 {
    if layer > 0 {
        return s
            .chars()
            .filter_map(|c| c.to_digit(10))
            .fold(0.0, |acc, d| acc * 10.0 + f64::from(d));
    }
    let (mut int, mut frac, mut scale) = (0.0f64, 0.0f64, 1.0f64);
    let (mut after_point, mut neg) = (false, false);
    for c in s.chars() {
        match c {
            '.' | ',' => after_point = true,
            '-' => neg = true,
            _ => {
                let Some(d) = c.to_digit(10) else { continue };
                if after_point {
                    frac = frac * 10.0 + f64::from(d);
                    scale *= 10.0;
                } else {
                    int = int * 10.0 + f64::from(d);
                }
            }
        }
    }
    let v = int + frac / scale;
    if neg { -v } else { v }
}

/// Картинка с положением левого верхнего угла относительно центра планеты.
#[derive(Clone, Debug)]
pub struct Sprite {
    pub im: Rgba,
    pub dx: i32,
    pub dy: i32,
}

/// Кольца: `back` (часть 2, дальняя — под планетой), `front` (часть 1, ближняя — поверх планеты и атмосферы).
#[derive(Clone, Debug)]
pub struct Rings {
    pub back: Sprite,
    pub front: Sprite,
}

/// Пути частей колец `[часть 1 (ближняя), часть 2 (дальняя)]` для вида `RingKind` (0 — колец нет) и радиуса
/// планеты: `DATA/PlanetRing/2r<KK>_<S>_<P>.gi`, `KK = RingKind − 1`; `S` — 0..4 для радиусов 100, 90, 80, 70, 60, у
/// видов `KK ≥ 20` всегда 0.
pub fn ring_paths(ring_kind: u32, radius: u32) -> Option<[String; 2]> {
    let kk = ring_kind.checked_sub(1)?;
    if !(kk <= 8 || kk == 20 || kk == 21) {
        return None;
    }
    let s = if kk >= 20 {
        0
    } else {
        match radius {
            100 => 0,
            90 => 1,
            80 => 2,
            70 => 3,
            60 => 4,
            _ => return None,
        }
    };
    Some([1, 2].map(|p| format!("DATA/PlanetRing/2r{kk:02}_{s}_{p}.gi")))
}

/// Рамка GI `l, t, r, b`.
fn gi_frame(d: &[u8]) -> Result<[i32; 4]> {
    if d.len() < 64 || &d[..4] != b"gi\0\0" {
        return Err(Error::NotGi("нет метки gi".into()));
    }
    let v = |o: usize| i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    let f = [v(8), v(12), v(16), v(20)];
    if f.iter().any(|x| x.unsigned_abs() > 1 << 20) {
        return Err(Error::Bad(format!("рамка кольца {f:?}")));
    }
    Ok(f)
}

/// Точка рамки колец (в координатах рамок `.gi`), совпадающая с центром планеты: рамки частей объединяются
/// (`L = min l`, `T = min t`, `R = max r`, `B = max b`), `C = ((L + R) div 2, (T + B) div 2)`,
/// `O = (0, R div 2 − B div 2)` плюс ручная поправка по виду `RingKind` (8 — (+5, +10), 21 — (−8, +25), 22 — (−5, +15));
/// точка — `C − O`. Рамки — `[l, t, r, b]`; `div` — деление с отбрасыванием дробной части.
pub fn ring_anchor(front: [i32; 4], back: [i32; 4], ring_kind: u32) -> (i32, i32) {
    let l = front[0].min(back[0]);
    let t = front[1].min(back[1]);
    let r = front[2].max(back[2]);
    let b = front[3].max(back[3]);
    let c = ((l + r) / 2, (t + b) / 2);
    let (kx, ky) = match ring_kind {
        8 => (5, 10),
        21 => (-8, 25),
        22 => (-5, 15),
        _ => (0, 0),
    };
    let o = (kx, r / 2 - b / 2 + ky);
    (c.0 - o.0, c.1 - o.1)
}

/// Кольца из двух GI вида `ring_kind` (номер `RingKind`, не `KK`): точка привязки — [`ring_anchor`].
pub fn rings_from_gi(front: &[u8], back: &[u8], ring_kind: u32) -> Result<Rings> {
    let ff = gi_frame(front)?;
    let fb = gi_frame(back)?;
    let (ax, ay) = ring_anchor(ff, fb, ring_kind);
    Ok(Rings {
        front: Sprite {
            im: crate::gi::decode(front)?,
            dx: ff[0] - ax,
            dy: ff[1] - ay,
        },
        back: Sprite {
            im: crate::gi::decode(back)?,
            dx: fb[0] - ax,
            dy: fb[1] - ay,
        },
    })
}

/// Кольца планеты вида `ring_kind` и радиуса `radius`; `None` — колец нет (вид 0 или нет файлов).
pub fn load_rings(vfs: &mv_data::Vfs, ring_kind: u32, radius: u32) -> Result<Option<Rings>> {
    let Some([p1, p2]) = ring_paths(ring_kind, radius) else {
        return Ok(None);
    };
    if !vfs.exists(&p1) || !vfs.exists(&p2) {
        return Ok(None);
    }
    rings_from_gi(&read(vfs, &p1)?, &read(vfs, &p2)?, ring_kind).map(Some)
}

pub fn compose(planet: &Rgba, rings: Option<&Rings>) -> (Rgba, i32, i32) {
    let pc = ((planet.w / 2) as i32, (planet.h / 2) as i32);
    let mut parts: Vec<(&Rgba, i32, i32)> = Vec::with_capacity(3);
    if let Some(r) = rings {
        parts.push((&r.back.im, r.back.dx, r.back.dy));
    }
    parts.push((planet, -pc.0, -pc.1));
    if let Some(r) = rings {
        parts.push((&r.front.im, r.front.dx, r.front.dy));
    }
    let x0 = parts.iter().map(|p| p.1).min().unwrap_or(0);
    let y0 = parts.iter().map(|p| p.2).min().unwrap_or(0);
    let x1 = parts.iter().map(|p| p.1 + p.0.w as i32).max().unwrap_or(0);
    let y1 = parts.iter().map(|p| p.2 + p.0.h as i32).max().unwrap_or(0);
    let mut out = Rgba::new((x1 - x0) as u32, (y1 - y0) as u32);
    for (im, dx, dy) in parts {
        for y in 0..im.h {
            for x in 0..im.w {
                let c = im.get(x, y);
                let (tx, ty) = ((dx - x0) as u32 + x, (dy - y0) as u32 + y);
                let k = ((ty as usize) * (out.w as usize) + tx as usize) * 4;
                over(&mut out.px[k..k + 4], c);
            }
        }
    }
    (out, -x0, -y0)
}
