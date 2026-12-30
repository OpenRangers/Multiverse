//! Карта галактики `ML.Galaxy`, первая версия: рамка и кнопки формы с привязкой HD, поле
//! 768×527; звёзды — значок `Data.GalaxyStar` и имя под ним; «я здесь» `PathCurPos` на своей звезде; выбранная цель —
//! `PathDesPos`, путь точками `Bm.PI.Path1` через каждые 10 точек поля и число расстояния; «прыжок» — к выбранной
//! звезде, если она в дальности (`MeView.jump_targets`) и карта открыта с вида системы (режим 2).
//!
//! С протокола 18: только звёзды видимых созвездий, значок — по зерну, имя — частями цветами владельцев обитаемых
//! планет, круг дальности прыжка с топливом,
//! число расстояния — красным дальше дальности двигателя.
//!
//! Созвездия (протокол 18, `Snapshot.constellations`): масштаб — по вершинам многоугольников всех созвездий;
//! туман `HideBuf` — картинка `Bm.FormGalaxy2.2img`, из которой вырезаны многоугольники видимых созвездий; контур
//! видимых — жёлтым на границе с туманом и тёмно-синим (0,0,144) между двумя видимыми, невидимых — бирюзой (0,128,128);
//! связи звёзд видимых — жёлтым; имена созвездий `Constellations.Name.<место + 1>`
//! крупным шрифтом в среднем точек сетки 10×10 внутри контура.
//!
//! Связи «бегут»: сглаженные отрезки (способ Ву) с волной яркости `Trunc(cos(ф°)·127 + 128)`, фаза
//! +20 за точку вдоль главной оси; фаза карты `Ф` растёт на 30 каждые 100 мс — 12 слоёв [`links_layer`], экран ставит
//! слой текущей фазы в буфер `MvLinksBuf` слоя `Map` на глубине 10 (под значками звёзд, над именами созвездий). Блока
//! `StyleConstellation` в `Main.dat` нет — связи всегда жёлтые; ключи `DrawLines` и `LinesColor` не читаются.
//!
//! Окно звезды `InfoStar` — пока зажата кнопка мыши на звезде: шапка (картинка и имя
//! звезды), строки планет и станций — имя, картинка, вид станции или эмблема, лицо отношения и экономика планеты.
//!
//! Маршрут — только рисунок клиента: левая с `Ctrl`, `Shift`, `Alt` или в режиме `ButCreate` (кнопка стоит
//! нажатой — [не проверено]) при выбранной чужой цели ставит звезду в конец, повторный щелчок по последней точке её
//! убирает; `ButUndo` — убрать последнюю, `ButDel` — очистить; обычный выбор цели маршрут очищает. Путь дальше цели —
//! точками `Bm.PI.Path2`, число — у последней точки: сумма шагов, красным — если цель или любой шаг дальше двигателя.
//!
//! Бой и дыра у звезды: кольцо `RedRing` 32×32 по центру звезды и значок сторон (`Battle*` 20×20,
//! `Defend` 16×16) в (+11, −11); дыра — `BlackHole` 16×16 в (+11, +11). Что рисовать, решает сервер.
//!
//! Мир передаёт активные контуры. После `SectorVisible` у главной пиратской планеты запасные контуры
//! приходят в тех же полях, из которых строятся границы, вырезы тумана и места подписей. При пустом списке контуров
//! масштаб берётся по звёздам.
//! Фон — снимок предыдущего экрана с панелью. Шар окна звезды собирает game::star_card с маской спутника. Радиус радара и строку сил под именем передаёт сервер.

use crate::forms::{Form, Kind, Rect};
use mv_media::Rgba;
use mv_proto::{ConstellationInfo, StarId, StarInfo, StarObjectKind};

/// Цвета контуров: видимое у тумана, между двумя видимыми, невидимое; связи звёзд.
const EDGE_FOG: [u8; 3] = [255, 255, 0];
const EDGE_INNER: [u8; 3] = [0, 0, 144];
const EDGE_HIDDEN: [u8; 3] = [0, 128, 128];
const LINK: [u8; 3] = [255, 255, 0];

/// Цвета владельцев: малоки, пеленги, люди, фэяне, гаальцы, доминаторы, нет, пираты.
const OWNER_COLORS: [[u8; 3]; 8] = [
    [255, 0, 0],
    [0, 255, 0],
    [0, 148, 255],
    [255, 147, 241],
    [237, 247, 62],
    [97, 167, 190],
    [255, 0, 255],
    [255, 255, 255],
];

/// Имя звезды частями цветами владельцев: длина части — `длина имени div число частей`, последняя —
/// остаток; без владельцев — белым.
pub fn owner_name(name: &str, owners: &[u8]) -> String {
    let chars: Vec<char> = name.chars().collect();
    if owners.is_empty() || chars.is_empty() {
        return name.to_string();
    }
    let n = owners.len().min(chars.len());
    let part = chars.len() / n;
    let mut out = String::new();
    for (i, &o) in owners.iter().take(n).enumerate() {
        let (a, b) = (
            i * part,
            if i + 1 == n {
                chars.len()
            } else {
                (i + 1) * part
            },
        );
        let c = OWNER_COLORS
            .get(usize::from(o))
            .copied()
            .unwrap_or([255; 3]);
        let part: String = chars[a..b].iter().collect();
        out.push_str(&format!("<color={},{},{}>{part}</color>", c[0], c[1], c[2]));
    }
    out
}

/// Имя звезды на карте: по владельцам, за ним подпись скрипта (`StarMapLabel`) как есть.
fn map_name(s: &StarInfo) -> String {
    owner_name(&s.name, &s.owners) + &s.label
}

/// Поле карты.
const FIELD: (i32, i32) = (768, 527);
/// Размер буфера поля (слои тумана, дальности, связей).
pub const FIELD_SIZE: (u32, u32) = (FIELD.0 as u32, FIELD.1 as u32);
/// Записей в блоке `Data.GalaxyStar` (`Bm.FormGalaxy.s00…s19`).
const ICONS: u32 = 20;
/// Квадрат значка звезды (значок по центру).
const ICON: i32 = 40;

/// Перевод точки галактики в точку поля: `round((x − начало) / размах · (поле + 1))`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    x0: f32,
    y0: f32,
    sx: f32,
    sy: f32,
}

impl Scale {
    /// Масштаб по звёздам с полем 5 % с каждой стороны.
    pub fn of(stars: &[StarInfo]) -> Scale {
        if stars.is_empty() {
            return Scale {
                x0: 0.0,
                y0: 0.0,
                sx: 1.0,
                sy: 1.0,
            };
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for s in stars {
            (x0, y0, x1, y1) = (x0.min(s.x), y0.min(s.y), x1.max(s.x), y1.max(s.y));
        }
        let (mx, my) = ((x1 - x0) * 0.05, (y1 - y0) * 0.05);
        Scale {
            x0: x0 - mx,
            y0: y0 - my,
            sx: (x1 - x0 + 2.0 * mx).max(1.0),
            sy: (y1 - y0 + 2.0 * my).max(1.0),
        }
    }

    pub fn at(&self, x: f32, y: f32) -> (i32, i32) {
        (
            ((x - self.x0) / self.sx * (FIELD.0 + 1) as f32).round() as i32,
            ((y - self.y0) / self.sy * (FIELD.1 + 1) as f32).round() as i32,
        )
    }

    /// По вершинам многоугольников всех созвездий: начало — наименьшие, размах — разность наибольших и наименьших;
    /// без созвездий — [`Scale::of`] по звёздам.
    pub fn of_map(consts: &[ConstellationInfo], stars: &[StarInfo]) -> Scale {
        let mut pts = consts.iter().flat_map(|c| c.polygons.iter().flatten());
        let Some(first) = pts.next() else {
            return Scale::of(stars);
        };
        let (mut x0, mut y0, mut x1, mut y1) = (first[0], first[1], first[0], first[1]);
        for p in pts {
            (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
        }
        Scale {
            x0,
            y0,
            sx: (x1 - x0).max(1.0),
            sy: (y1 - y0).max(1.0),
        }
    }

    /// Точка галактики под точкой поля.
    pub fn back(&self, px: i32, py: i32) -> (f32, f32) {
        (
            self.x0 + px as f32 / (FIELD.0 + 1) as f32 * self.sx,
            self.y0 + py as f32 / (FIELD.1 + 1) as f32 * self.sy,
        )
    }
}

/// Звезда под точкой поля: ближайшая в пределах 0,1 размера галактики; иначе — своя (сброс выбора).
pub fn pick(
    stars: &[StarInfo],
    sc: &Scale,
    px: i32,
    py: i32,
    me: Option<StarId>,
) -> Option<StarId> {
    hit(stars, sc, px, py).or(me)
}

/// Звезда под точкой поля: ближайшая из звёзд видимых созвездий, если квадрат расстояния в единицах галактики
/// меньше `(0,1 · размер галактики по y)²`.
pub fn hit(stars: &[StarInfo], sc: &Scale, px: i32, py: i32) -> Option<StarId> {
    let (x, y) = sc.back(px, py);
    let r = 0.1 * sc.sy;
    stars
        .iter()
        .filter(|s| s.visible)
        .map(|s| (s.id, (s.x - x).powi(2) + (s.y - y).powi(2)))
        .filter(|&(_, d2)| d2 < r * r)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// Что показать на карте.
pub struct View<'a> {
    pub stars: &'a [StarInfo],
    pub me: Option<StarId>,
    pub sel: Option<StarId>,
    /// Звёзды в дальности прыжка.
    pub targets: &'a [StarId],
    /// Режим 2 «прыжок» (открыта с вида системы); иначе — «смотреть», кнопка прыжка выключена.
    pub jump: bool,
    /// Дальности прыжка в единицах галактики: с топливом (круг) и двигателя (цвет числа расстояния).
    pub jump_fuel: f32,
    pub jump_engine: f32,
    /// Круг радара: радиус в единицах галактики, 0 — нет.
    pub radar: f32,
    /// Созвездия по порядку списка галактики (протокол 18).
    pub consts: &'a [ConstellationInfo],
    /// Точки маршрута после цели — только рисунок.
    pub route: &'a [StarId],
}

/// Попадает ли точка в многоугольник (чётность пересечений луча вправо) — вырезка тумана.
fn inside(poly: &[[f32; 2]], x: f32, y: f32) -> bool {
    let mut odd = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            odd = !odd;
        }
    }
    odd
}

/// Точка сетки имени внутри многоугольника: он выпуклый, граница — внутри; обойдённый наоборот
/// внутренних точек не имеет.
fn in_convex(poly: &[[f32; 2]], x: f32, y: f32) -> bool {
    let within =
        |k: usize, v: f32| poly.iter().any(|p| p[k] <= v) && poly.iter().any(|p| p[k] >= v);
    let next = poly.iter().cycle().skip(1);
    within(0, x)
        && within(1, y)
        && (poly.iter().zip(next))
            .all(|(a, b)| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]) >= 0.0)
}

/// Поле имени — 200×40 у видимого созвездия, 250×40 у скрытого, серединой в точке сетки. Аппаратный вывод
/// ставит по центру сами буквы, программный — размер надписи: высота + 2 и у скрытого обводка с тенью 1 + max(1,3) по
/// обеим осям.
fn constellation_label(x: i32, y: i32, visible: bool, hardware: bool) -> Rect {
    let w = if visible { 200 } else { 250 };
    let (dx, dy) = match (hardware, visible) {
        (true, _) => (0, 0),
        (false, true) => (0, 1),
        (false, false) => (2, 3),
    };
    Rect::new(x - w / 2 - dx, y - 20 - dy, w, 40)
}

/// Место имени созвездия: рамка — по началам отрезков контура, сетка 10 × 10 с шагом рамка / 10 от левого
/// верхнего угла (строго внутри правого и нижнего края), среднее точек внутри многоугольников; нет таких — `None`.
pub fn name_spot(c: &ConstellationInfo) -> Option<(f32, f32)> {
    let (x0, y0, x1, y1) = c.edges.iter().fold(
        (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
        |(a, b, cc, d), e| (a.min(e[0]), b.min(e[1]), cc.max(e[0]), d.max(e[1])),
    );
    if x0 > x1 {
        return None;
    }
    let (dx, dy) = ((x1 - x0) / 10.0, (y1 - y0) / 10.0);
    let (mut sx, mut sy, mut n) = (0.0, 0.0, 0);
    for i in 0..10 {
        for j in 0..10 {
            let (x, y) = (x0 + dx * i as f32, y0 + dy * j as f32);
            if x < x1 && y < y1 && c.polygons.iter().any(|p| in_convex(p, x, y)) {
                (sx, sy, n) = (sx + x, sy + y, n + 1);
            }
        }
    }
    (n > 0).then(|| (sx / n as f32, sy / n as f32))
}

fn line(im: &mut Rgba, (mut x0, mut y0): (i32, i32), (x1, y1): (i32, i32), c: [u8; 3]) {
    let (w, h) = (im.w as i32, im.h as i32);
    let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
    let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
    let mut err = dx + dy;
    loop {
        if (0..w).contains(&x0) && (0..h).contains(&y0) {
            let i = ((y0 * w + x0) * 4) as usize;
            im.px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}

/// Фаз «бега» связей за круг.
pub const LINK_PHASES: usize = 12;

/// Слой связей для времени `now_ms`: номер фазы `Ф / 30`.
pub fn link_phase(now_ms: u64) -> usize {
    ((now_ms / 100) % LINK_PHASES as u64) as usize
}

/// Яркость волны связи: `Т[k] = Trunc(cos(k°) · 127 + 128)` — 255 при 0°, 128 при 90°, 1 при 180°.
fn wave(k: u32) -> f64 {
    (f64::from(k % 360).to_radians().cos() * 127.0 + 128.0).trunc()
}

/// Точка цвета `c` с прозрачностью `a` поверх картинки.
fn put_over(im: &mut Rgba, x: i32, y: i32, c: [u8; 3], a: u8) {
    if a == 0 || !(0..im.w as i32).contains(&x) || !(0..im.h as i32).contains(&y) {
        return;
    }
    let i = ((y * im.w as i32 + x) * 4) as usize;
    let (sa, da) = (f32::from(a) / 255.0, f32::from(im.px[i + 3]) / 255.0);
    let oa = sa + da * (1.0 - sa);
    for (k, &ck) in c.iter().enumerate() {
        let v = (f32::from(ck) * sa + f32::from(im.px[i + k]) * da * (1.0 - sa)) / oa;
        im.px[i + k] = v.round().clamp(0.0, 255.0) as u8;
    }
    im.px[i + 3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn wu_line(im: &mut Rgba, a: (i32, i32), b: (i32, i32), c: [u8; 3], phase: Option<u32>) {
    wu_points(a, b, phase, |x, y, al| put_over(im, x, y, c, al));
}

/// Точки сглаженного отрезка ([`wu_line`]) и их прозрачность — по порядку рисования.
pub(crate) fn wu_points(
    a: (i32, i32),
    b: (i32, i32),
    phase: Option<u32>,
    mut put: impl FnMut(i32, i32, u8),
) {
    let steep = (b.1 - a.1).abs() >= (b.0 - a.0).abs();
    let (p, q) = if steep {
        ((a.1, a.0), (b.1, b.0))
    } else {
        (a, b)
    };
    let (p, q) = if p.0 <= q.0 { (p, q) } else { (q, p) };
    let n = q.0 - p.0;
    let k = if n == 0 {
        0.0
    } else {
        f64::from(q.1 - p.1) / f64::from(n)
    };
    for i in 0..=n {
        let y = f64::from(p.1) + k * f64::from(i);
        let fl = y.floor();
        let fr = y - fl;
        let end = if i == 0 || i == n { 0.5 } else { 1.0 };
        let t = phase.map_or(255.0, |f| wave(f + 20 * i as u32));
        for (d, cov) in [(0, 1.0 - fr), (1, fr)] {
            let cov = cov * end;
            if cov <= 0.0 {
                continue;
            }
            let al = (t * cov).ceil().min(255.0) as u8;
            let (m, s) = (p.0 + i, fl as i32 + d);
            let (x, yy) = if steep { (s, m) } else { (m, s) };
            put(x, yy, al);
        }
    }
}

/// Слой связей звёзд видимых созвездий для фазы номер `k`: прозрачная картинка поля.
pub fn links_layer(v: &View, sc: &Scale, k: usize) -> Rgba {
    let (w, h) = FIELD;
    let mut im = Rgba {
        w: w as u32,
        h: h as u32,
        px: vec![0; (w * h * 4) as usize],
    };
    let phase = (30 * k as u32) % 360;
    for c in v.consts.iter().filter(|c| c.visible) {
        for e in &c.links {
            let a = sc.at(e[0], e[1]);
            let b = sc.at(e[2], e[3]);
            wu_line(&mut im, a, b, LINK, Some(phase));
        }
    }
    im
}

/// Отрезок `e` есть у созвездия `c` (в любую сторону).
fn shares(c: &ConstellationInfo, e: &[f32; 4]) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    c.edges.iter().any(|o| {
        (near(o[0], e[0]) && near(o[1], e[1]) && near(o[2], e[2]) && near(o[3], e[3]))
            || (near(o[0], e[2]) && near(o[1], e[3]) && near(o[2], e[0]) && near(o[3], e[1]))
    })
}

/// Туман поля: картинка `fog` по центру в исходном размере. Многоугольники видимых созвездий прозрачны; поверх —
/// контуры (связи звёзд — свой слой [`links_layer`]).
pub fn fog_layer(fog: &Rgba, v: &View, sc: &Scale) -> Rgba {
    let (w, h) = FIELD;
    let mut im = Rgba {
        w: w as u32,
        h: h as u32,
        px: vec![0; (w * h * 4) as usize],
    };
    // Картинка — в родном размере по центру поля, лишнее обрезано (снимок `v4_10`: 800×600 со сдвигом −16, −37,
    // совпадение 0,87, яркость 0,99 — без растяжения и без затенения).
    let (ox, oy) = ((w - fog.w as i32) / 2, (h - fog.h as i32).div_euclid(2));
    for y in 0..h {
        let fy = y - oy;
        if !(0..fog.h as i32).contains(&fy) {
            continue;
        }
        for x in 0..w {
            let fx = x - ox;
            if !(0..fog.w as i32).contains(&fx) {
                continue;
            }
            let (i, j) = (
                ((y * w + x) * 4) as usize,
                ((fy * fog.w as i32 + fx) * 4) as usize,
            );
            im.px[i..i + 4].copy_from_slice(&fog.px[j..j + 4]);
        }
    }
    let field = |p: [f32; 2]| sc.at(p[0], p[1]);
    for c in v.consts.iter().filter(|c| c.visible) {
        for poly in &c.polygons {
            let pts: Vec<(i32, i32)> = poly.iter().map(|&p| field(p)).collect();
            let (ymin, ymax) = pts
                .iter()
                .fold((i32::MAX, i32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
            let fp: Vec<[f32; 2]> = pts.iter().map(|p| [p.0 as f32, p.1 as f32]).collect();
            for y in ymin.max(0)..=ymax.min(h - 1) {
                for x in 0..w {
                    if inside(&fp, x as f32 + 0.5, y as f32 + 0.5) {
                        im.px[((y * w + x) * 4 + 3) as usize] = 0;
                    }
                }
            }
        }
    }
    let seg = |e: &[f32; 4]| (field([e[0], e[1]]), field([e[2], e[3]]));
    for c in v.consts.iter().filter(|c| !c.visible) {
        for e in &c.edges {
            let (a, b) = seg(e);
            line(&mut im, a, b, EDGE_HIDDEN);
        }
    }
    let visible: Vec<&ConstellationInfo> = v.consts.iter().filter(|c| c.visible).collect();
    for c in &visible {
        for e in &c.edges {
            let inner = visible.iter().any(|o| o.id != c.id && shares(o, e));
            let (a, b) = seg(e);
            // Сглаженные, непрозрачные: тот же отрезок Ву, что у связей, без волны.
            let color = if inner { EDGE_INNER } else { EDGE_FOG };
            wu_line(&mut im, a, b, color, None);
        }
    }
    im
}

/// Щелчок маршрута — только при выбранной чужой цели:
/// звезда под мышью — в конец маршрута, повторный щелчок по последней точке её убирает, цель первой точкой не ставится;
/// `false` — чужой цели нет (щелчок выбирает цель, как обычный).
pub fn route_click(
    route: &mut Vec<StarId>,
    sel: Option<StarId>,
    me: Option<StarId>,
    star: Option<StarId>,
) -> bool {
    if sel.is_none() || sel == me {
        return false;
    }
    if let Some(s) = star {
        if route.last() == Some(&s) {
            route.pop();
        } else if !(route.is_empty() && Some(s) == sel) {
            route.push(s);
        }
    }
    true
}

/// Длина пути: от своей звезды к цели и дальше по точкам маршрута — сумма **округлённых** шагов; второе — цель или любой шаг маршрута дальше дальности
/// двигателя. Без чужой цели — `None`.
pub fn route_length(v: &View) -> Option<(i64, bool)> {
    let star = |id: StarId| v.stars.iter().find(|s| s.id == id);
    let m = star(v.me?)?;
    let t = star(v.sel?).filter(|s| s.id != m.id)?;
    let (mut prev, mut sum, mut far) = (t, 0.0f32, false);
    let mut step = |a: &StarInfo, b: &StarInfo| {
        let d = (b.x - a.x).hypot(b.y - a.y).round();
        far |= d > v.jump_engine;
        sum += d;
    };
    step(m, t);
    for s in v.route.iter().filter_map(|id| star(*id)) {
        step(prev, s);
        prev = s;
    }
    Some((sum.round() as i64, far))
}

/// Точки пути `key` через каждые 10 точек поля от `a` к `b` (без самих концов).
fn dots(f: &mut Form, map: usize, key: &str, (ax, ay): (i32, i32), (bx, by): (i32, i32)) {
    let len = f64::from((bx - ax).pow(2) + (by - ay).pow(2)).sqrt();
    let n = (len / 10.0) as i32;
    for k in 1..n {
        let t = f64::from(k * 10) / len;
        let (x, y) = (
            ax + (f64::from(bx - ax) * t).round() as i32,
            ay + (f64::from(by - ay) * t).round() as i32,
        );
        image(f, map, key, Rect::new(x - 8, y - 8, 16, 16), 3.0);
    }
}

/// Значок боя на карте по коду сервера: картинка `Bm.FormGalaxy.<имя>` и размер.
pub fn battle_icon(code: u8) -> Option<(&'static str, i32)> {
    Some(match code {
        1 => ("BattleRoyale", 20),
        2 => ("BattleNormalsVsPirates", 20),
        3 => ("BattleNormalsVsDominators", 20),
        4 => ("BattlePiratesVsDominators", 20),
        5 => ("Defend", 16),
        _ => return None,
    })
}

/// Чужую звезду можно выбрать и за пределами дальности. Тогда кнопка
/// прыжка покажет ошибку и мир снимет прежний приказ.
pub fn jump_enabled(v: &View) -> bool {
    v.jump && v.sel.is_some() && v.sel != v.me
}

pub fn can_jump(v: &View) -> Option<StarId> {
    v.sel.filter(|s| jump_enabled(v) && v.targets.contains(s))
}

fn image(f: &mut Form, panel: usize, key: &str, r: Rect, depth: f64) {
    let id = f.add_child(panel, Kind::Image, r, depth);
    f.nodes[id].p.insert("Image".into(), format!("GI,{key}"));
}

/// Буфер поля карты: зелёная окружность дальности вокруг своей звезды (`JampMaxColor`) и круг радара. Затенения вне круга
/// нет: `JampMaxShr` (`MulLight`) ничего не рисует.
pub fn jump_layer(v: &View, sc: &Scale) -> Rgba {
    let (w, h) = FIELD;
    let mut im = Rgba {
        w: w as u32,
        h: h as u32,
        px: vec![0; (w * h * 4) as usize],
    };
    let me = v.stars.iter().find(|s| Some(s.id) == v.me);
    let (cx, cy) = me.map_or((-10_000, -10_000), |s| sc.at(s.x, s.y));
    let r = (f64::from(v.jump_fuel) / f64::from(sc.sx) * f64::from(FIELD.0 + 1)).round() as i32;
    // Круг радара: контур 255,255,0 без заливки, тонкая линия.
    let rr = (v.radar > 0.0)
        .then(|| (f64::from(v.radar) / f64::from(sc.sx) * f64::from(FIELD.0 + 1)).round() as i32);
    // Окружности толщиной в точку, сглаженные.
    if me.is_some() {
        wu_circle(&mut im, (cx, cy), r, [0, 255, 0]);
        if let Some(rr) = rr {
            wu_circle(&mut im, (cx, cy), rr, [255, 255, 0]);
        }
    }
    im
}

/// Тот же буфер для превью сохранения: круга дальности и затенения нет, круг радара — по обычному
/// условию.
pub fn radar_layer(v: &View, sc: &Scale) -> Rgba {
    let (w, h) = FIELD;
    let mut im = Rgba {
        w: w as u32,
        h: h as u32,
        px: vec![0; (w * h * 4) as usize],
    };
    if let Some(s) = v.stars.iter().find(|s| Some(s.id) == v.me)
        && v.radar > 0.0
    {
        let r = (f64::from(v.radar) / f64::from(sc.sx) * f64::from(FIELD.0 + 1)).round() as i32;
        wu_circle(&mut im, sc.at(s.x, s.y), r, [255, 255, 0]);
    }
    im
}

/// Сглаженная окружность радиуса `r` (способ Ву): на верхней и нижней дугах шаг по `x`, на боковых — по `y`; точная
/// вторая координата делит покрытие между двумя соседними точками (`1 − дробь` и `дробь`).
fn wu_circle(im: &mut Rgba, (cx, cy): (i32, i32), r: i32, c: [u8; 3]) {
    if r <= 0 {
        return;
    }
    let rf = f64::from(r);
    for i in -r..=r {
        let o = (rf * rf - f64::from(i * i)).max(0.0).sqrt();
        let fi = f64::from(i.abs());
        for p in [-o, o] {
            let base = p.floor();
            let frac = p - base;
            for (d, cov) in [(0, 1.0 - frac), (1, frac)] {
                let a = (255.0 * cov).round() as u8;
                // Дуга, где `x` — главная ось (`|x| ≤ |y|`), и боковая, где главная — `y` (без двойной точки на 45°).
                if fi <= o {
                    put_over(im, cx + i, cy + base as i32 + d, c, a);
                }
                if fi < o {
                    put_over(im, cx + base as i32 + d, cy + i, c, a);
                }
            }
        }
    }
}

fn label(f: &mut Form, panel: usize, text: &str, r: Rect) {
    let id = f.add_child(panel, Kind::Label, r, 1.0);
    let n = &mut f.nodes[id];
    n.text = vec![text.to_string()];
    // Имя звезды — шрифт по `FontGalaxy`.
    for (k, v) in [
        ("Font", super::settings::galaxy_font()),
        ("TextColor", "255,255,255"),
        ("AlignX", "Center"),
        ("AlignY", "Top"),
    ] {
        n.p.insert(k.into(), v.into());
    }
}

/// Верх имени звезды: `низ значка − 5`; значок высотой `h` стоит серединой в точке звезды. Высоты
/// значков разные — и место имени тоже (снимок рядом с игрой, `t348p`: 20, 25 и 30 точек — `y + 5`, `y + 7`, `y + 10`).
fn name_top(y: i32, h: i32) -> i32 {
    y + h / 2 - 5
}

/// Высоты значков `Bm.FormGalaxy.s00…s19` по заголовкам картинок.
pub fn icon_heights(res: &crate::forms::res::Res) -> Vec<i32> {
    (0..ICONS)
        .map(|i| {
            res.frame(&format!("Bm.FormGalaxy.s{i:02}"))
                .map_or(25, |f| f.3 as i32)
        })
        .collect()
}

/// Высота строки сил под именем звезды (`Font.2Mini`).
const FORCES_H: i32 = 11;

/// Поставить узел `name` (значок формы) серединой в точку поля.
fn put_mid(f: &mut Form, name: &str, p: Option<(i32, i32)>) {
    let Some(id) = f.find(name) else {
        return;
    };
    let (w, h) = f.nodes[id].size;
    match p {
        Some((x, y)) => {
            f.nodes[id].pos = (x - w / 2, y - h / 2);
            f.nodes[id].active = true;
        }
        None => f.nodes[id].active = false,
    }
}

/// Заполнить поле карты: звёзды видимых созвездий, свой корабль, цель с путём и расстоянием; кнопка прыжка. Буфер
/// круга дальности — [`jump_layer`], его ставит экран (`MvJumpBuf`). `icon_h` — высоты значков звёзд ([`icon_heights`]).
pub fn fill(f: &mut Form, v: &View, icon_h: &[i32], lang: &dyn Fn(&str) -> Option<String>) {
    let Some(map) = f.find("Map") else {
        return;
    };
    f.clear_added_of(map);
    // Буфер круга дальности — над подложкой, под туманом.
    if f.find("MvJumpBuf").is_none()
        && let Some(field) = f.nodes[map].parent
    {
        let id = f.add_child(
            field,
            Kind::GraphBuf,
            Rect::new(0, 0, FIELD.0, FIELD.1),
            20.0,
        );
        f.nodes[id].name = "MvJumpBuf".into();
        f.nodes[id].added = false;
    }
    // Связи звёзд: элемент слоя `Map` на глубине 10 — под значками звёзд (5), над именами созвездий.
    if f.find("MvLinksBuf").is_none() {
        let id = f.add_child(map, Kind::GraphBuf, Rect::new(0, 0, FIELD.0, FIELD.1), 10.0);
        f.nodes[id].name = "MvLinksBuf".into();
        f.nodes[id].added = false;
    }
    let sc = Scale::of_map(v.consts, v.stars);
    let hardware = super::settings::live().hardware_render;
    // Имена созвездий: видимые — 55,66,6E; невидимые — DB,DA,9C с чёрной обводкой и тенью 3.
    for (i, c) in v.consts.iter().enumerate() {
        let (Some((x, y)), Some(name)) = (
            name_spot(c),
            lang(&format!("Constellations.Name.{}", i + 1)),
        ) else {
            continue;
        };
        let (px, py) = sc.at(x, y);
        let id = f.add_child(
            map,
            Kind::Label,
            constellation_label(px, py, c.visible, hardware),
            8.0,
        );
        let n = &mut f.nodes[id];
        n.text = vec![name];
        let (color, border, shadow) = if c.visible {
            ("85,102,110", "0", "0")
        } else {
            ("219,218,156", "1", "3")
        };
        for (k, val) in [
            ("Font", "Font.2Big"),
            ("TextColor", color),
            ("TextBorder", border),
            ("TextBorderColor", "0,0,0"),
            ("TextShadow", shadow),
            ("TextShadowColor", "0,0,0"),
            ("AlignX", "Center"),
            ("AlignY", "Center"),
        ] {
            n.p.insert(k.into(), val.into());
        }
    }
    for s in v.stars.iter().filter(|s| s.visible) {
        let (x, y) = sc.at(s.x, s.y);
        let kind = s.seed.rem_euclid(ICONS as i32);
        let icon = format!("Bm.FormGalaxy.s{kind:02}");
        image(
            f,
            map,
            &icon,
            Rect::new(x - ICON / 2, y - ICON / 2, ICON, ICON),
            5.0,
        );
        let top = name_top(y, icon_h.get(kind as usize).copied().unwrap_or(25));
        label(f, map, &map_name(s), Rect::new(x - 75, top, 150, 18));
        // Силы под именем: `Font.2Mini`, ширина 150 по центру, белый с цветными числами; `y` — верх имени плюс
        // высота строки сил плюс 2, глубина 6.
        if !s.forces.is_empty() {
            let id = f.add_child(
                map,
                Kind::Label,
                Rect::new(x - 75, top + FORCES_H + 2, 150, FORCES_H),
                6.0,
            );
            let n = &mut f.nodes[id];
            n.text = vec![s.forces.clone()];
            for (k, val) in [
                ("Font", "Font.2Mini"),
                ("TextColor", "255,255,255"),
                ("AlignX", "Center"),
                ("AlignY", "Top"),
            ] {
                n.p.insert(k.into(), val.into());
            }
        }
        // Бой: кольцо по центру звезды (глубина 4), значок сторон у его правого верхнего края (3).
        if let Some((icon, size)) = battle_icon(s.battle) {
            image(
                f,
                map,
                "Bm.FormGalaxy.RedRing",
                Rect::new(x - 16, y - 16, 32, 32),
                4.0,
            );
            let (cx, cy) = (x + 11, y - 11);
            image(
                f,
                map,
                &format!("Bm.FormGalaxy.{icon}"),
                Rect::new(cx - size / 2, cy - size / 2, size, size),
                3.0,
            );
        }
        // Дыра: `BlackHole` 16×16 справа снизу.
        if s.hole {
            let key = if s.hole_image.is_empty() {
                "GI,Bm.FormGalaxy.BlackHole"
            } else {
                &s.hole_image
            };
            let id = f.add_child(map, Kind::Image, Rect::new(x + 3, y + 3, 16, 16), 3.0);
            f.nodes[id].p.insert("Image".into(), key.into());
        }
    }
    let star = |id: Option<StarId>| v.stars.iter().find(|s| Some(s.id) == id);
    let me = star(v.me);
    let at_me = me.map(|s| sc.at(s.x, s.y));
    put_mid(f, "PathCurPos", at_me);
    let target = star(v.sel).filter(|s| Some(s.id) != v.me);
    put_mid(f, "PathDesPos", target.map(|s| sc.at(s.x, s.y)));
    let mut distance = None;
    if let (Some(t), Some(m)) = (target, me) {
        let at_t = sc.at(t.x, t.y);
        dots(f, map, "Bm.PI.Path1", at_t, sc.at(m.x, m.y));
        // Маршрут: от цели дальше по точкам — `Path2`; число — у последней точки.
        let mut last = at_t;
        for s in v.route.iter().filter_map(|id| star(Some(*id))) {
            let p = sc.at(s.x, s.y);
            dots(f, map, "Bm.PI.Path2", last, p);
            last = p;
        }
        distance = route_length(v).map(|(d, far)| (d, far, last));
    }
    if let Some(id) = f.find("Distance") {
        let n = &mut f.nodes[id];
        match distance {
            // Справа от последней точки (`+15`), по центру по высоте; цель или шаг дальше прыжка — красным.
            Some((d, far, (x, y))) => {
                n.active = true;
                n.text = vec![d.to_string()];
                n.pos = (x + 15, y - n.size.1 / 2);
                n.p.insert(
                    "TextColor".into(),
                    if far { "255,0,0" } else { "255,255,255" }.into(),
                );
            }
            None => n.active = false,
        }
    }
    f.set_disabled("ButJump", !jump_enabled(v));
    f.relayout();
}

/// Карта превью сохранения — поверх [`fill`]: точек пути и значка цели нет, число расстояния у
/// звезды-цели — всегда белым; рамка скрыта, «я здесь» — на кадре `here_mid` (середина анимации).
pub fn preview_fill(f: &mut Form, here_mid: Option<u32>) {
    f.set_active("ImagePanel", false);
    f.set_active("PathDesPos", false);
    if let (Some(id), Some(k)) = (f.find("PathCurPos"), here_mid) {
        f.nodes[id].p.insert("MvFrame".into(), k.to_string());
    }
    if let Some(map) = f.find("Map") {
        for id in f.nodes[map].children.clone() {
            if f.nodes[id]
                .param("Image")
                .is_some_and(|v| v.contains("Bm.PI.Path"))
            {
                f.nodes[id].active = false;
            }
        }
    }
    if let Some(id) = f.find("Distance") {
        f.nodes[id]
            .p
            .insert("TextColor".into(), "255,255,255".into());
    }
    f.relayout();
}

/// Последний кадр дверей табло `Anim` (`2Anim`, кадры 0…6) и тик таймера карты, мс.
const SIGN_LAST: u32 = 6;
const SIGN_TICK: u64 = 20;
/// Огоньки по порядку бега: `k = (счётчик div 5) mod 3` — 0 `Light3`, 1 `Light2`, 2 `Light1`.
const LIGHTS: [&str; 3] = ["Light3", "Light2", "Light1"];

/// Состояние табло «Прыжок в…».
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SignPhase {
    #[default]
    Closed,
    StartOpen,
    Opening,
    Open,
    StartClose,
    Closing,
}

/// Табло «Прыжок в…» на карте: двери `Anim`, подпись `LabelJumpTo`, огоньки `Light1…3`. Кадры ставит таймер
/// карты раз в 20 мс (своё проигрывание анимации формы выключено, `Frame = [50,0-6]` не используется); при открытии
/// карты — «закрыто» (`Default`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JumpSign {
    phase: SignPhase,
    frame: u32,
    /// Счётчик огоньков: +1 за тик, пока прыжок возможен.
    lights: u64,
    /// Мышь была над `ButJump` на прошлом кадре.
    hover: bool,
    /// Время последнего тика.
    tick: Option<u64>,
}

impl JumpSign {
    /// Вход мыши на `ButJump` (проверки режима прошли).
    fn enter(&mut self) {
        self.phase = match self.phase {
            SignPhase::Closed => SignPhase::StartOpen,
            SignPhase::Closing => SignPhase::Opening,
            SignPhase::StartClose => SignPhase::Open,
            p => p,
        };
    }

    /// Уход мыши — всегда, без проверок.
    fn leave(&mut self) {
        self.phase = match self.phase {
            SignPhase::StartOpen => SignPhase::Closed,
            SignPhase::Opening => SignPhase::Closing,
            SignPhase::Open => SignPhase::StartClose,
            p => p,
        };
    }

    /// Тик таймера: кадр дверей по состоянию; `lit` — прыжок возможен (огоньки бегут).
    fn step(&mut self, lit: bool) {
        match self.phase {
            SignPhase::Closed => self.frame = 0,
            SignPhase::StartOpen => {
                self.frame = 0;
                self.phase = SignPhase::Opening;
            }
            SignPhase::Opening => {
                self.frame = (self.frame + 1).min(SIGN_LAST);
                if self.frame == SIGN_LAST {
                    self.phase = SignPhase::Open;
                }
            }
            SignPhase::Open => self.frame = SIGN_LAST,
            SignPhase::StartClose => {
                self.frame = SIGN_LAST;
                self.phase = SignPhase::Closing;
            }
            SignPhase::Closing => {
                self.frame = self.frame.saturating_sub(1);
                if self.frame == 0 {
                    self.phase = SignPhase::Closed;
                }
            }
        }
        if lit {
            self.lights += 1;
        }
    }

    /// Подпись видна во всех состояниях, кроме «закрыто».
    fn label(&self) -> bool {
        self.phase != SignPhase::Closed
    }

    /// Горящий огонёк; `None` — погашены (кнопка выключена или цель вне дальности).
    fn light(&self, lit: bool) -> Option<&'static str> {
        lit.then(|| LIGHTS[((self.lights / 5) % 3) as usize])
    }
}

/// Кадр табло «Прыжок в…». `can` — прыжок возможен ([`can_jump`]: режим 2, цель выбрана и не своя, в дальности;
/// скорость — в дальности сервера): по нему огоньки; `sign` — отвечает ли табло на вход мыши на `ButJump` (в режимах 0
/// и 1 наведения нет, в режиме 3 — без проверок); `text` — подпись, ставится при входе. Без наведения двери закрыты; навёл — открываются один раз и стоят, подпись с первого
/// тика; увёл — закрываются обратным ходом, подпись до полного закрытия; вернул посреди закрытия — снова открываются.
pub fn jump_sign(
    f: &mut Form,
    now_ms: u64,
    s: &mut JumpSign,
    can: bool,
    sign: bool,
    text: impl FnOnce() -> String,
) {
    let hover = f.find("ButJump").is_some_and(|b| f.hover == Some(b));
    if hover && !s.hover && sign {
        f.set_text("LabelJumpTo", &text());
        f.set_text_color("LabelJumpTo", [55, 230, 255]);
        s.enter();
    } else if !hover && s.hover {
        s.leave();
    }
    s.hover = hover;
    let last = *s.tick.get_or_insert(now_ms);
    let ticks = now_ms.saturating_sub(last) / SIGN_TICK;
    // Долгий кадр (свёрнутое окно) — не больше секунды тиков: состояние за это время всё равно устоится.
    for _ in 0..ticks.min(50) {
        s.step(can);
    }
    s.tick = Some(last + ticks * SIGN_TICK);
    if let Some(id) = f.find("Anim") {
        let node = &mut f.nodes[id];
        if node.param("MvFrame").and_then(|v| v.parse().ok()) != Some(s.frame) {
            node.p.insert("MvFrame".into(), s.frame.to_string());
        }
    }
    let lit = s.light(can);
    let want = [
        ("LabelJumpTo", s.label()),
        ("Light1", lit == Some("Light1")),
        ("Light2", lit == Some("Light2")),
        ("Light3", lit == Some("Light3")),
    ];
    for (name, on) in want {
        if f.find(name).is_some_and(|id| f.nodes[id].active != on) {
            f.set_active(name, on);
        }
    }
}

/// Цвет подписи вида станции — стиль `StarInfoObjectType`.
const OBJECT_TYPE: &str = "40,237,245";

/// Готовая картинка: текстура и её размер.
pub type Pic = (crate::gfx::TexId, (u32, u32));

/// Что нужно окну звезды от экрана: тексты, ширина текста шрифтами, картинки.
pub struct InfoStarCtx<'a> {
    pub lang: &'a dyn Fn(&str) -> Option<String>,
    /// Ширина текста шрифтом `Font.2Normal` (колонка имён) и `Font.2Mini` (подписи хвоста).
    pub normal_w: &'a dyn Fn(&str) -> i32,
    pub mini_w: &'a dyn Fn(&str) -> i32,
    /// Шар планеты по графике (`Planet.<n>`): текстура и её размер, если уже собран.
    pub planet_pic: &'a dyn Fn(&str) -> Option<Pic>,
    /// Параметр `Main.dat` по пути (`Data.SE.<графика>.ImageI`).
    pub main: &'a dyn Fn(&str) -> Option<String>,
    /// Место окна `(ш, в)` у звезды с центром на экране: на карте — [`info_star_place`], в космосе — по третям экрана.
    pub place: &'a dyn Fn((i32, i32), (i32, i32)) -> (i32, i32),
    /// Окно экрана системы на плёнке дня: свой отбор строк.
    pub film: bool,
}

/// Хвост строки окна звезды.
enum Tail {
    /// Подпись мини-шрифтом: вид станции, «пиратская база».
    Label(String, &'static str),
    /// Эмблема владельца, лицо отношения, значок экономики.
    Icons {
        emblem: Option<String>,
        face: Option<String>,
        econ: Option<&'static str>,
    },
}

/// Отступ картинки планеты по радиусу.
fn indent(size: i32) -> i32 {
    match size {
        ..70 => 4,
        70..80 => 3,
        80..90 => 2,
        90..100 => 1,
        _ => 0,
    }
}

fn row_label(
    f: &mut Form,
    panel: usize,
    text: &str,
    r: Rect,
    font: &str,
    color: &str,
    align: &str,
) {
    let id = f.add_child(panel, Kind::Label, r, 1.0);
    let n = &mut f.nodes[id];
    n.text = vec![text.to_string()];
    for (k, v) in [
        ("Font", font),
        ("TextColor", color),
        ("AlignX", align),
        ("AlignY", "CenterEx"),
        ("WordWrap", "False"),
    ] {
        n.p.insert(k.into(), v.into());
    }
}

/// Картинка, вписанная в квадрат `r` по центру: `exact` — длинная сторона ровно `r.w`,
/// иначе — только уменьшение.
fn fit_image(f: &mut Form, panel: usize, image: &str, r: Rect, exact: bool) {
    let id = f.add_child(panel, Kind::Image, r, 1.0);
    let n = &mut f.nodes[id];
    n.p.insert("Image".into(), image.into());
    let fit = if exact { "MvFitAny" } else { "MvFit" };
    n.p.insert(fit.into(), r.w.to_string());
}

/// Короткий список на карте перелёта, без столбцов экономики и отношения.
pub fn transit_star(f: &mut Form, res: &crate::forms::res::Res, s: &StarInfo) {
    let Some(panel) = f.find("InfoStarPanel") else {
        return;
    };
    f.clear_added_of(panel);
    f.set_text("InfoStarName", &s.name);
    f.set_text_color("InfoStarName", [255, 240, 100]);
    let h = s.objects.len() as i32 * 20;
    let w = f.nodes[panel].size.0;
    f.nodes[panel].size.1 = h;
    if let Some(id) = f.find("InfoStar") {
        f.nodes[id].size.1 = h + 76;
    }
    for (i, o) in s.objects.iter().enumerate() {
        let y = 20 * i as i32;
        let x = w / 2 + 15;
        row_label(
            f,
            panel,
            &o.name,
            Rect::new(0, y, x, 20),
            "Font.2Small",
            "255,255,255",
            "Right",
        );
        if let Some(key) = res.cfg.main.get(&format!("Data.SE.{}.ImageI", o.graph)) {
            fit_image(f, panel, key, Rect::new(x + 4, y + 1, 18, 18), true);
        }
        if let StarObjectKind::Planet { emblem, .. } = &o.kind
            && !emblem.is_empty()
        {
            fit_image(
                f,
                panel,
                &format!("GI,{emblem}"),
                Rect::new(x + 24, y + 1, 18, 18),
                true,
            );
        }
    }
}

/// Место окна `w × h` у звезды в точке экрана `(cx, cy)`: первое из четырёх, что влезает в
/// `(экран − 100)`; не влезло ни одно — четвёртое.
pub fn info_star_place((cx, cy): (i32, i32), (w, h): (i32, i32), screen: (i32, i32)) -> (i32, i32) {
    let spots = [
        (cx - w - 50, cy - h - 50),
        (cx + 50, cy - h - 50),
        (cx + 50, cy + 50),
        (cx - w - 50, cy + 50),
    ];
    spots
        .into_iter()
        .find(|&(x, y)| x >= 0 && y >= 0 && x + w <= screen.0 - 100 && y + h <= screen.1 - 100)
        .unwrap_or(spots[3])
}

/// Окно звезды `InfoStar`: `star` — звезда и её центр на экране; `None` — спрятать.
pub fn info_star(f: &mut Form, star: Option<(&StarInfo, (i32, i32))>, c: &InfoStarCtx) {
    let Some(win) = f.find("InfoStar") else {
        return;
    };
    // В виде системы (`ML.StarMap`) у окна нет панели строк — она ставится кодом, как на карте (16,65).
    let panel = match f.find("InfoStarPanel") {
        Some(p) => p,
        None => {
            let p = f.add_child(win, Kind::Panel, Rect::new(16, 65, 260, 10), 8.0);
            f.nodes[p].name = "InfoStarPanel".into();
            f.nodes[p].added = false;
            p
        }
    };
    f.clear_added_of(panel);
    let Some((s, center)) = star else {
        f.nodes[win].active = false;
        return;
    };
    let lower = |k: &str| (c.lang)(k).unwrap_or_default().to_lowercase();
    let view = if c.film {
        mv_proto::STAR_ROW_FILM
    } else {
        mv_proto::STAR_ROW_ORDERS
    };
    let objects: Vec<&mv_proto::StarObject> = (s.objects.iter())
        .filter(|o| !matches!(o.kind, StarObjectKind::Station { views, .. } if views & view == 0))
        .collect();
    let tails: Vec<Option<Tail>> = objects
        .iter()
        .map(|o| match &o.kind {
            StarObjectKind::Station { kind, .. } => Some(Tail::Label(
                lower(&format!("ShipType.TypeName.{kind}")),
                OBJECT_TYPE,
            )),
            StarObjectKind::Planet {
                main_pirate: true, ..
            } => Some(Tail::Label(lower("ShipType.TypeName.PB"), OBJECT_TYPE)),
            StarObjectKind::Planet {
                holder: 6,
                unexplored: [0, 0, 0],
                ..
            } => Some(Tail::Label(
                lower("Planet.NotCivil.AllExplore"),
                "140,140,140",
            )),
            // Лицо и экономика — у рас и пиратов, эмблема — и у доминаторов.
            StarObjectKind::Planet {
                holder: 0..=5 | 7..,
                owner,
                economy,
                relation,
                emblem,
                ..
            } => {
                let emblem = (!emblem.is_empty()).then(|| format!("GI,{emblem}"));
                let live = !s.faction && owner.is_some();
                let face = live.then(|| {
                    let level = relation.filter(|l| *l <= 4).unwrap_or(2);
                    format!("GI,Bm.FormGalaxy2.Face{}", 4 - level)
                });
                let econ = live
                    .then_some(match economy {
                        0 => Some("GI,Bm.FormGalaxy.EconAgrar"),
                        2 => Some("GI,Bm.FormGalaxy.EconIndustr"),
                        _ => None,
                    })
                    .flatten();
                Some(Tail::Icons { emblem, face, econ })
            }
            StarObjectKind::Planet { .. } => None,
        })
        .collect();
    // Колонка имён и хвост: ширина надписи — текст + 4, не меньше 100; хвост — подпись + 35.
    let name_w = objects
        .iter()
        .map(|o| (c.normal_w)(&o.name) + 4)
        .fold(100, i32::max);
    let tail_w = tails
        .iter()
        .filter_map(|t| match t {
            Some(Tail::Label(l, _)) => Some((c.mini_w)(l) + 4 + 35),
            _ => None,
        })
        .fold(100, i32::max);
    let tail_x = name_w + 31;
    for (i, (o, t)) in objects.iter().zip(&tails).enumerate() {
        let y = 20 * i as i32;
        row_label(
            f,
            panel,
            &o.name,
            Rect::new(0, y, name_w, 20),
            "Font.2Normal",
            "255,255,255",
            "Right",
        );
        let off = match o.kind {
            StarObjectKind::Planet { size, .. } => indent(size),
            StarObjectKind::Station { .. } => 0,
        };
        let side = 18 - off;
        let r = Rect::new(name_w + 6 + off / 2, y + 1 + off / 2, side, side);
        match o.kind {
            StarObjectKind::Planet { .. } => {
                if let Some((t, size)) = (c.planet_pic)(&o.graph) {
                    let id = f.add_child(panel, Kind::GraphBuf, r, 1.0);
                    f.nodes[id].buf = Some((t, size));
                    f.nodes[id].p.insert("MvFitAny".into(), side.to_string());
                }
            }
            StarObjectKind::Station { .. } => {
                if let Some(img) = (c.main)(&format!("Data.SE.{}.ImageI", o.graph)) {
                    fit_image(f, panel, &img, r, true);
                }
            }
        }
        match t {
            Some(Tail::Label(l, color)) => row_label(
                f,
                panel,
                l,
                Rect::new(tail_x, y, tail_w - 31, 20),
                "Font.2Mini",
                color,
                "Left",
            ),
            Some(Tail::Icons { emblem, face, econ }) => {
                for (img, dx) in [(emblem.as_deref(), 0), (face.as_deref(), 22), (*econ, 42)] {
                    if let Some(img) = img {
                        fit_image(f, panel, img, Rect::new(tail_x + dx, y + 1, 18, 18), false);
                    }
                }
            }
            None => {}
        }
    }
    let rows = objects.len() as i32;
    // Сводка кораблей: одна надпись `Font.2Small`, белая, по центру, в `(0, 20 · объектов)`, по
    // строке на 20 точек; окно растёт на `20 · k`.
    let lines: Vec<String> = s
        .summary
        .split("\r\n")
        .map(str::to_string)
        .collect::<Vec<_>>();
    let k = s.summary.matches("\r\n").count() as i32;
    if k > 0 {
        let id = f.add_child(
            panel,
            Kind::Label,
            Rect::new(0, 20 * rows, name_w + tail_w, 20 * k),
            1.0,
        );
        let n = &mut f.nodes[id];
        n.text = lines.into_iter().take(k as usize).collect();
        for (key, val) in [
            ("Font", "Font.2Small"),
            ("TextColor", "255,255,255"),
            ("AlignX", "Center"),
            ("AlignY", "Top"),
        ] {
            n.p.insert(key.into(), val.into());
        }
    }
    let (w, h) = super::infoship::tiles(16 + name_w + tail_w + 12, 80 + 20 * (rows + k));
    f.nodes[panel].pos = (16, 65);
    f.nodes[panel].size = (name_w + tail_w, 20 * (rows + k));
    f.nodes[win].size = (w, h);
    // Место — в координатах экрана; окно стоит относительно родителя (в виде системы родитель сдвинут).
    let (x, y) = (c.place)(center, (w, h));
    let pa = f.nodes[win].parent.map_or((0, 0), |p| f.nodes[p].abs);
    f.nodes[win].pos = (x - pa.0, y - pa.1);
    f.nodes[win].active = true;
    f.set_text("InfoStarName", &super::infoship::card_name(&s.name));
    if let Some(id) = f.find("InfoStarName") {
        f.nodes[id].size = (w - 12 - 60 - 15, 43);
    }
    // Шапка: картинка графики звезды `Data.SE.<графика>.Image`, длинная сторона 43, по центру.
    if let Some(id) = f.find("InfoStarImage") {
        let n = &mut f.nodes[id];
        n.kind = Kind::Image;
        match (c.main)(&format!("Data.SE.{}.Image", s.graph)) {
            Some(img) => {
                n.p.insert("Image".into(), img);
                n.p.insert("MvFitAny".into(), "43".into());
            }
            None => {
                n.p.remove("Image");
            }
        }
    }
    f.relayout();
}

/// Центр звезды `id` на экране: точка поля карты + левый верх поля.
pub fn star_on_screen(f: &Form, stars: &[StarInfo], sc: &Scale, id: StarId) -> Option<(i32, i32)> {
    let s = stars.iter().find(|s| s.id == id)?;
    let r = f.nodes[f.find("Map")?].rect;
    let (x, y) = sc.at(s.x, s.y);
    Some((r.x + x, r.y + y))
}

/// Точка поля под экранной `(x, y)`, если мышь на поле.
pub fn field_point(f: &Form, x: i32, y: i32) -> Option<(i32, i32)> {
    let r = f.nodes[f.find("Map")?].rect;
    r.has(x, y).then_some((x - r.x, y - r.y))
}
