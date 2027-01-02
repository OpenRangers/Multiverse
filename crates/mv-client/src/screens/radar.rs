use crate::forms::{Form, Kind, NodeId, Rect, build, res::Res};
use mv_data::cfg::BlockPar;
use mv_media::Rgba;

/// Сторона буфера без ключа `Data.MiniMapBufSize`.
pub const BUF: i32 = 156;

/// Места радара на экране 1024×768; на экране `W` — `x + (W − 1024)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Geom {
    /// Сторона буфера `B`.
    pub buf: i32,
    /// Прямоугольник `MapPanel` экрана системы и его точка (центр звезды) — `Sme`.
    pub panel: Rect,
    pub sme: (i32, i32),
    /// Рамка: прямоугольник и картинка как в данных (`GI,…`, у модов `Alpha,…`).
    pub frame: Option<(Rect, String)>,
    /// Кнопка `CenterShip`: прямоугольник и картинки — обычная и под мышью.
    pub center: Option<(Rect, String, String)>,
    /// Правый край и верх MapPartner при исходном разрешении.
    pub partner: (i32, i32),
    pub jam: Option<(Rect, String)>,
}

impl Default for Geom {
    fn default() -> Self {
        Self {
            buf: BUF,
            partner: (1024, 164),
            panel: Rect::new(864, 11, 149, 149),
            sme: (74, 74),
            frame: Some((
                Rect::new(860, 0, 164, 204),
                "GI,Bm.PanelSpace2.2RadarF".into(),
            )),
            center: Some((
                Rect::new(987, 139, 30, 30),
                "GI,Bm.PanelSpace2.2CenterN".into(),
                "GI,Bm.PanelSpace2.2CenterA".into(),
            )),
            jam: Some((
                Rect::new(864, 11, 149, 149),
                "GI,Bm.PanelSpace2.2RadarA".into(),
            )),
        }
    }
}

impl Geom {
    /// Масштаб `м = Size.X / D`.
    pub fn scale(&self, diameter: f32) -> f32 {
        self.panel.w as f32 / diameter.max(1.0)
    }

    /// Центр звезды в буфере `c = B div 2`.
    pub fn mid(&self) -> i32 {
        self.buf / 2
    }
}

/// Два слоя RGBA и две текстуры вместе занимают не более 16 МиБ.
fn layer_bytes(side: i32) -> Option<usize> {
    let n = usize::try_from(side).ok()?;
    let bytes = n.checked_mul(n)?.checked_mul(4)?;
    (1..=4 * 1024 * 1024).contains(&bytes).then_some(bytes)
}

/// Сторона буфера: цифры значения `Data.MiniMapBufSize`, без ключа или без цифр — [`BUF`].
pub fn buf_side(main: &BlockPar) -> i32 {
    let Some(value) = main.get("Data.MiniMapBufSize") else {
        return BUF;
    };
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    digits
        .parse::<i32>()
        .ok()
        .filter(|&b| layer_bytes(b).is_some())
        .unwrap_or_else(|| {
            eprintln!("Некорректный размер MiniMapBufSize, использую {BUF}");
            BUF
        })
}

pub fn geom(res: &Res) -> Geom {
    let mut g = Geom {
        buf: buf_side(&res.cfg.main),
        ..Geom::default()
    };
    let Some(mut f) = build::build(&res.cfg, "StarMap") else {
        return g;
    };
    f.layout(1024, 768, &|k| res.frame(k));
    let Some(mp) = f.find("MapPanel") else {
        return g;
    };
    g.panel = f.nodes[mp].rect;
    g.sme = f.nodes[mp].sme;
    g.jam = f.find("MapPanelA").and_then(|a| {
        let n = &f.nodes[a];
        Some((n.rect, n.param("Image")?.trim().to_string()))
    });
    g.frame = f
        .find("MapPanelA")
        .and_then(|a| f.next_sibling(a))
        .and_then(|id| {
            let n = &f.nodes[id];
            Some((n.rect, n.param("Image")?.trim().to_string()))
        });
    if let Some(id) = f.find("MapPartner") {
        let r = f.nodes[id].rect;
        g.partner = (r.x + r.w, r.y);
    }
    if let Some(id) = f.find("CenterShip") {
        let n = &f.nodes[id];
        let img = |k: &str, def: &str| n.param(k).map_or(def.to_string(), |v| v.trim().to_string());
        let normal = img("ImageNormal", "GI,Bm.PanelSpace2.2CenterN");
        let hover = img("ImageNormalA", "GI,Bm.PanelSpace2.2CenterA");
        let mut r = n.rect;
        if let Some((_, _, w, h)) = res.frame(crate::forms::layout::key_of(&normal)) {
            r.w = r.w.max(w as i32);
            r.h = r.h.max(h as i32);
        }
        g.center = Some((r, normal, hover));
    }
    g
}

/// Значок на радаре: картинка (значение как в данных — `GI,…`, `Alpha,…` или голый ключ), мировая точка и опорная
/// точка картинки — `SmeImageMap` (звёзды, планеты) или середина картинки.
#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    pub image: String,
    pub x: f32,
    pub y: f32,
    pub sme: Option<(i32, i32)>,
}

/// Пара чисел `a,b`.
fn pair(v: &str) -> Option<(i32, i32)> {
    let mut it = v.split(',').map(|s| s.trim().parse::<i32>().ok());
    Some((it.next()??, it.next()??))
}

/// Значок блока графики `Data.SE.<graph>`: `ImageMap` и `SmeImageMap`.
pub fn map_icon(main: &BlockPar, graph: &str) -> Option<(String, Option<(i32, i32)>)> {
    let img = main.get(&format!("Data.SE.{graph}.ImageMap"))?.trim();
    let sme = main
        .get(&format!("Data.SE.{graph}.SmeImageMap"))
        .and_then(pair);
    (!img.is_empty()).then(|| (img.to_string(), sme))
}

/// «Другая картинка» графики `graph`: непустой ключ `ImageI` блока `Data.SE.<graph>`; состояние
/// корабля и сейв не участвуют.
pub fn other_pic(main: &BlockPar, graph: &str) -> bool {
    main.get(&format!("Data.SE.{graph}.ImageI"))
        .is_some_and(|v| !v.trim().is_empty())
}

/// Владельцы планет 0…7 — имена значков `Bm.Planet.M.<имя>`.
const OWNERS: [&str; 8] = [
    "Maloc",
    "Peleng",
    "People",
    "Fei",
    "Gaal",
    "Kling",
    "None",
    "PirateClan",
];

/// Значок планеты: по владельцу `Bm.Planet.M.<владелец>`, опорная точка — `SmeImageMap` блока графики
/// планеты. Владелец вне 0…7 — `ImageMap` блока (`Bm.Planet.M.0`).
pub fn planet_icon(main: &BlockPar, graph: &str, owner: i32) -> (String, Option<(i32, i32)>) {
    let (img, sme) =
        map_icon(main, graph).unwrap_or_else(|| ("Bm.Planet.M.0".to_string(), Some((4, 4))));
    let img = usize::try_from(owner)
        .ok()
        .and_then(|o| OWNERS.get(o))
        .map_or(img, |o| format!("Bm.Planet.M.{o}"));
    (img, sme.or(Some((4, 4))))
}

/// Значение картинки для узла: с видом загрузки как есть, голый ключ — `GI,<ключ>`.
fn image_value(v: &str) -> String {
    if v.contains(',') {
        v.to_string()
    } else {
        format!("GI,{v}")
    }
}

/// Кнопка «к своему кораблю» под мышью — картинка «под мышью», иначе обычная.
pub fn center_hover(f: &mut Form) {
    let (mx, my) = f.mouse;
    let Some(id) = f.find("MvCenterShip") else {
        return;
    };
    let n = &mut f.nodes[id];
    let key = if n.rect.has(mx, my) {
        "MvImageA"
    } else {
        "MvImageN"
    };
    let Some(img) = n.p.get(key).cloned() else {
        return;
    };
    if n.p.get("Image") != Some(&img) {
        n.p.insert("Image".into(), img);
    }
}

/// Щелчок по кнопке «к своему кораблю» на форме, где радар построен [`fill`].
pub fn on_center(f: &Form, x: i32, y: i32) -> bool {
    f.find("MvCenterShip")
        .is_some_and(|id| f.nodes[id].active && f.nodes[id].rect.has(x, y))
}

/// Квадрат узла значка: картинка ставится по центру или от левого верха — больше любого значка карты.
const CELL: i32 = 64;

/// Что показать на радаре: диаметр карты звезды `D`, точки планет, значки, свой корабль.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RadarView {
    /// Кнопки напарников на панели системы, отдельно от точек самого радара.
    pub partners: Vec<mv_proto::PartnerInfo>,
    pub diameter: f32,
    /// Точки планет — для орбит с хвостами.
    pub planets: Vec<(f32, f32)>,
    /// Направление обращения планет (по порядку `planets`): `true` — угол растёт (на экране — по часовой стрелке).
    pub forward: Vec<bool>,
    /// Значок звезды.
    pub star: Option<Icon>,
    /// Значки планет по владельцу — только при работающем радаре.
    pub planet_icons: Vec<Icon>,
    /// Корабли, станции, астероиды, контейнеры, дыры.
    pub ships: Vec<Icon>,
    /// Ракеты — зелёные точки.
    pub dots: Vec<(f32, f32)>,
    /// Свой корабль.
    pub me: Option<(f32, f32)>,
    /// Дальность радара (0 — радара нет или он сломан: ни планет с орбитами, ни круга).
    pub range: f32,
    /// Круг действия в режиме приказов: радиус и цвет; нет — дальность радара, зелёный.
    pub circle: Option<(f32, [u8; 3])>,
    /// Видимая часть экрана: центр камеры и размер в мировых единицах.
    pub view: Option<(f32, f32, f32, f32)>,
    /// Пути: ломаные в мировых точках — путь своего или чужого корабля и астероида под мышью.
    pub paths: Vec<Vec<(f32, f32)>>,
    pub jam: bool,
}

/// Цвета пути на радаре: отрезки `#C33100`, каждые [`PATH_CHUNK`] точек цвет сменяется на `#8FC100` и обратно.
const PATH_COLORS: [[u8; 3]; 2] = [[0xC3, 0x31, 0x00], [0x8F, 0xC1, 0x00]];
const PATH_CHUNK: usize = 199;

/// Затенение снаружи круга дальности: чёрный с прозрачностью 128 — всё вдвое темнее.
const SHADE: u8 = 128;

/// Хвост орбиты: полного круга нет, только хвост от точки планеты назад по ходу вращения; яркость
/// 255 у планеты и −510/n за точку круга из n точек — до нуля на половине круга. Цвет точки — палитра[Round(я)]:
/// (8, 32, 255), смешанный с (200, 128, 128) с альфой i; в буфер — смешением с альфой Round(я) поверх того, что уже
/// нарисовано (хвосты — по очереди в порядке планет, без суммы и максимума), цвет — 565, как у текста.
///
/// Яркость на угле `back` градусов позади планеты; дальше половины круга — нет.
fn tail_bright(back: f32) -> Option<u8> {
    if !(0.0..180.0).contains(&back) {
        return None;
    }
    let y = (255.0 * (1.0 - back / 180.0)).round();
    (y > 0.0).then_some(y as u8)
}

/// Палитра хвоста: (8, 32, 255), смешанный с (200, 128, 128) с альфой `i`.
fn tail_palette(i: u8) -> [u8; 3] {
    let (a, b) = ([8.0f32, 32.0, 255.0], [200.0f32, 128.0, 128.0]);
    let t = f32::from(i) / 255.0;
    [0, 1, 2].map(|k| (a[k] + (b[k] - a[k]) * t).round() as u8)
}

/// Канал 8 бит → 565 с отбрасыванием дроби и обратно на экран сдвигом без младших бит.
fn to_565(c: f32, bits: u32) -> u8 {
    let max = ((1u32 << bits) - 1) as f32;
    let v = (c.clamp(0.0, 255.0) / 255.0 * max).trunc() as u8;
    v << (8 - bits)
}

/// Точка хвоста: цвет `c` с непрозрачностью `alpha` поверх буфера (прозрачные точки слоя — смешение на экране тем же
/// правилом).
fn blend(im: &mut Rgba, x: i32, y: i32, c: [u8; 3], alpha: u8) {
    let (w, h) = (im.w as i32, im.h as i32);
    if !(0..w).contains(&x) || !(0..h).contains(&y) {
        return;
    }
    let i = ((y * w + x) * 4) as usize;
    let a2 = f32::from(alpha) / 255.0;
    let a1 = f32::from(im.px[i + 3]) / 255.0;
    let out_a = a2 + a1 * (1.0 - a2);
    if out_a <= 0.0 {
        return;
    }
    for (k, bits) in [(0, 5), (1, 6), (2, 5)] {
        let v = (f32::from(c[k]) * a2 + f32::from(im.px[i + k]) * a1 * (1.0 - a2)) / out_a;
        im.px[i + k] = to_565(v, bits);
    }
    im.px[i + 3] = (out_a * 255.0).round() as u8;
}

/// Точки кольца орбиты радиуса `r` вокруг 0,0, без повторов: обход начинается с `y = r − 1`, а
/// счётчик — как для `r`, поэтому кольцо на точку уже.
fn circle(r: i32) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    if r <= 0 {
        return out;
    }
    let (mut x, mut y, mut d) = (0, r - 1, 3 - 2 * r);
    while x <= y {
        out.extend(mirrored(x, y));
        if d < 0 {
            d += 4 * x + 6;
        } else {
            d += 4 * (x - y) + 10;
            y -= 1;
        }
        x += 1;
    }
    // Точки на стыках октантов повторяются — каждая один раз (хвост смешивается с альфой, повтор дал бы плотнее).
    out.sort_unstable();
    out.dedup();
    out
}

fn mirrored(x: i32, y: i32) -> [(i32, i32); 8] {
    [
        (x, y),
        (y, x),
        (-y, x),
        (-x, y),
        (-x, -y),
        (-y, -x),
        (y, -x),
        (x, -y),
    ]
}

/// Сглаженная окружность дальности: точки по порядку смешения и их альфа.
fn smooth_circle(r: i32) -> Vec<(i32, i32, u8)> {
    if r <= 0 {
        return Vec::new();
    }
    let mut out: Vec<(i32, i32, u8)> = [(r, 0), (-r, 0), (0, r), (0, -r)]
        .map(|(x, y)| (x, y, 255))
        .to_vec();
    let (mut x, mut y, mut prev) = (r, 0, 0.0);
    while x > y {
        y += 1;
        let v = f64::from(r * r - y * y).max(0.0).sqrt();
        let d = v.ceil() - v;
        let step = d < prev;
        if step {
            x -= 1;
        }
        if x < y || (x == y && !step) {
            break;
        }
        let mut put = |x: i32, a: f64| {
            let a = (a * 255.0) as u8;
            if a > 0 {
                out.extend(mirrored(x, y).map(|(x, y)| (x, y, a)));
            }
        };
        put(x, 1.0 - d);
        if x > y {
            put(x - 1, d);
        }
        prev = d;
    }
    out
}

/// Отрезок от `a` до `b` (Брезенхэм); концы зажаты около буфера — дальние точки не гоняют цикл.
fn line(im: &mut Rgba, a: (i32, i32), b: (i32, i32), c: [u8; 3]) {
    let side = im.w as i32;
    let cl = |p: (i32, i32)| (p.0.clamp(-side, 2 * side), p.1.clamp(-side, 2 * side));
    let (a, b) = (cl(a), cl(b));
    let (mut x, mut y) = a;
    let (dx, dy) = ((b.0 - a.0).abs(), -(b.1 - a.1).abs());
    let (sx, sy) = (
        if a.0 < b.0 { 1 } else { -1 },
        if a.1 < b.1 { 1 } else { -1 },
    );
    let mut err = dx + dy;
    loop {
        put(im, x, y, c);
        if (x, y) == b {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

fn put(im: &mut Rgba, x: i32, y: i32, c: [u8; 3]) {
    let (w, h) = (im.w as i32, im.h as i32);
    if (0..w).contains(&x) && (0..h).contains(&y) {
        let i = ((y * w + x) * 4) as usize;
        im.px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
    }
}

fn blank(side: i32) -> Rgba {
    Rgba {
        w: side as u32,
        h: side as u32,
        px: vec![0; layer_bytes(side).expect("размер проверен в buf_side")],
    }
}

/// Буферы радара `B × B`: под значками — орбиты с хвостами (только при работающем радаре), поверх — затенение
/// снаружи круга действия, его окружность вокруг своего корабля и белая рамка видимой части `Round(ширина·м) × Round(высота·м)`. Без радара нет ни
/// круга, ни затенения.
pub fn layers(v: &RadarView, g: &Geom) -> (Rgba, Rgba) {
    let (side, mid) = (g.buf, g.mid());
    let m = g.scale(v.diameter);
    let at = |x: f32, y: f32| {
        (
            mid.saturating_add((x * m).round() as i32),
            mid.saturating_add((y * m).round() as i32),
        )
    };
    let mut under = blank(side);
    if v.range > 0.0 {
        for (i, &(x, y)) in v.planets.iter().enumerate() {
            let (px, py) = ((x * m).round() as i32, (y * m).round() as i32);
            let r = f64::from(px).hypot(f64::from(py)).round() as i32;
            if r > side * 2 {
                continue;
            }
            let pa = f64::from(py).atan2(f64::from(px)).to_degrees();
            let forward = v.forward.get(i).copied().unwrap_or(true);
            for (cx, cy) in circle(r) {
                let a = f64::from(cy).atan2(f64::from(cx)).to_degrees();
                let back = if forward { pa - a } else { a - pa }.rem_euclid(360.0);
                if let Some(y) = tail_bright(back as f32) {
                    blend(&mut under, mid + cx, mid + cy, tail_palette(y), y);
                }
            }
        }
    }
    let mut over = blank(side);
    // Ракеты — точка `0,255,0`.
    for &(x, y) in &v.dots {
        let (px, py) = at(x, y);
        put(&mut over, px, py, [0, 255, 0]);
    }
    // Пути — поверх значков, под затенением дальности.
    for path in &v.paths {
        for (i, w) in path.windows(2).enumerate() {
            let c = PATH_COLORS[(i / PATH_CHUNK) % 2];
            line(&mut over, at(w[0].0, w[0].1), at(w[1].0, w[1].1), c);
        }
    }
    let (radius, color) = v.circle.unwrap_or((v.range, [0, 255, 0]));
    let ring =
        v.me.filter(|_| v.range > 0.0)
            .map(|(x, y)| (at(x, y), (radius * m).round() as i32));
    let dist2 = |a: i32, b: i32| u64::from(a.abs_diff(b)).pow(2);
    // Далёкий центр и огромный радиус могут дать видимую дугу. В этом случае
    // обходим только буфер, без вектора всех точек внешней окружности.
    let large = ring.filter(|&(_, r)| r > 2 * side);
    for y in 0..side {
        for x in 0..side {
            let outside =
                ring.is_some_and(|((sx, sy), r)| dist2(x, sx) + dist2(y, sy) > dist2(r, 0));
            if outside {
                let i = ((y * side + x) * 4) as usize;
                if over.px[i + 3] == 255 {
                    // Путь под затенением — вдвое темнее.
                    for k in 0..3 {
                        over.px[i + k] /= 2;
                    }
                } else {
                    over.px[i + 3] = SHADE;
                }
            }
            if let Some(((sx, sy), r)) = large {
                let d2 = dist2(x, sx) + dist2(y, sy);
                let delta = ((d2 as f64).sqrt() - f64::from(r)).abs();
                if delta < 1.0 {
                    blend(&mut over, x, y, color, ((1.0 - delta) * 255.0) as u8);
                }
            }
        }
    }
    if let Some(((sx, sy), r)) = ring
        && r <= 2 * side
        && r > 0
        && (-r..side + r).contains(&sx)
        && (-r..side + r).contains(&sy)
    {
        for (cx, cy, a) in smooth_circle(r) {
            if a == 255 {
                put(&mut over, sx + cx, sy + cy, color);
            } else {
                blend(&mut over, sx + cx, sy + cy, color, a);
            }
        }
    }
    if let Some((cx, cy, w, h)) = v.view {
        let (sx, sy) = at(cx, cy);
        let (w, h) = ((w * m).round() as i32, (h * m).round() as i32);
        let (l, t) = (sx - w / 2, sy - h / 2);
        // Рамка ровно `w × h` точек вместе с линиями (снимок: 37×21 при 37,25×20,95).
        let (w, h) = (w - 1, h - 1);
        for x in l..=l + w {
            put(&mut over, x, t, [255, 255, 255]);
            put(&mut over, x, t + h, [255, 255, 255]);
        }
        for y in t..=t + h {
            put(&mut over, l, y, [255, 255, 255]);
            put(&mut over, l + w, y, [255, 255, 255]);
        }
    }
    (under, over)
}

/// Объект ближе дальности радара `range` к своему кораблю `me` (радара нет — `range` 0, не виден никто).
pub fn in_range(me: Option<(f32, f32)>, range: f32, x: f32, y: f32) -> bool {
    range > 0.0 && me.is_some_and(|(mx, my)| (x - mx).hypot(y - my) <= range)
}

/// Значок корабля без `ImageMap` в данных: `Ship.<Раса>.<вид>` → `Bm.Ship.<Раса>Map`; станции и боссы `Ruins.<вид>` →
/// `Bm.Ruins.Map<вид>`.
pub fn ship_icon(graph: &str) -> Option<String> {
    let mut it = graph.split('.');
    match (it.next(), it.next()) {
        (Some("Ship"), Some(race)) => Some(format!("Bm.Ship.{race}Map")),
        (Some("Ruins"), Some(kind)) => Some(format!("Bm.Ruins.Map{kind}")),
        _ => None,
    }
}

/// Ребёнок номер `k` панели радара: прежний узел (радар строится каждый кадр — узлы переиспользуются, форма не растёт;
/// отцепленные узлы остались бы в списке формы и находились бы по имени раньше новых) или новый.
fn slot(f: &mut Form, panel: NodeId, k: usize, kind: Kind, r: Rect, depth: f64) -> NodeId {
    let id = match f.nodes[panel].children.get(k) {
        Some(&id) => id,
        None => f.add_child(panel, kind.clone(), r, depth),
    };
    let n = &mut f.nodes[id];
    n.kind = kind;
    n.pos = (r.x, r.y);
    n.size = (r.w, r.h);
    n.depth = depth;
    n.active = true;
    n.name.clear();
    n.p.clear();
    n.buf = None;
    id
}

/// Значок в точке `pt` панели: от опорной точки `SmeImageMap` — картинка от левого верха квадрата, иначе по его центру
/// (середина картинки в `pt`: левый край `pt − ширина div 2`).
fn icon(f: &mut Form, panel: NodeId, k: usize, ic: &Icon, pt: (i32, i32), depth: f64) {
    let r = match ic.sme {
        Some((sx, sy)) => Rect::new(pt.0 - sx, pt.1 - sy, CELL, CELL),
        None => Rect::new(pt.0 - CELL / 2, pt.1 - CELL / 2, CELL, CELL),
    };
    let id = slot(f, panel, k, Kind::Image, r, depth);
    let n = &mut f.nodes[id];
    n.p.insert("Image".into(), image_value(&ic.image));
    if ic.sme.is_some() {
        n.p.insert("KindX".into(), "Left".into());
        n.p.insert("KindY".into(), "Top".into());
    }
}

/// Радар на экране: прямоугольник `MapPanel`, его точка (центр звезды) и масштаб `м` — для [`world_at`].
pub type At = (Rect, (i32, i32), f32);

/// Мировая точка под экранной `(x, y)`, если она на радаре: `Round((мышь − точка MapPanel) / м)`.
pub fn world_at(at: At, x: i32, y: i32) -> Option<(f32, f32)> {
    let (r, p, m) = at;
    r.has(x, y).then(|| {
        (
            ((x - p.0) as f32 / m).round(),
            ((y - p.1) as f32 / m).round(),
        )
    })
}

/// Панель напарников прижата к правому краю внешней панели `MapPartner` (163) и не шире её без 10 точек. Начиная с
/// шестого корабля портреты стоят плотнее.
fn partner_rect(edge: (i32, i32), count: usize, i: usize, (pw, ph): (i32, i32)) -> (Rect, Rect) {
    let w = (34 + 25 * count as i32).min(153);
    let panel = Rect::new(edge.0 - w, edge.1, w, 55);
    let cx = if count > 5 {
        18 + 21 * i as i32
    } else {
        23 + 25 * i as i32
    };
    (panel, Rect::new(cx - pw / 2, 20 - ph / 2, pw, ph))
}

pub fn fill_partners(
    f: &mut Form,
    edge: (i32, i32),
    crew: &[mv_proto::PartnerInfo],
    mut size: impl FnMut(&str) -> Option<(i32, i32)>,
) {
    let prev = f.find("MvPartners");
    if crew.is_empty() {
        if let Some(id) = prev {
            f.nodes[id].active = false;
        }
        return;
    }
    let (panel, _) = partner_rect(edge, crew.len(), 0, (0, 0));
    let id = prev.unwrap_or_else(|| {
        let id = f.add_child(0, Kind::Panel, panel, -9.0);
        f.nodes[id].name = "MvPartners".into();
        f.nodes[id].added = false;
        f.nodes[id].p.insert("MouseBlocking".into(), "True".into());
        id
    });
    let n = &mut f.nodes[id];
    n.active = true;
    n.pos = (panel.x, panel.y);
    n.size = (panel.w, panel.h);
    for j in f.nodes[id].children.clone() {
        f.nodes[j].active = false;
    }
    // Два края одной подложки из ML.StarMap, правая часть шириной 32.
    for (k, r) in [
        Rect::new(0, 0, panel.w - 32, 55),
        Rect::new(panel.w - 32, 0, 32, 55),
    ]
    .into_iter()
    .enumerate()
    {
        let bg = slot(f, id, k, Kind::Image, r, 101. - k as f64);
        let n = &mut f.nodes[bg];
        n.p.insert("Image".into(), "GI,Bm.PanelSpace2.2PartnerPanel".into());
        n.p.insert("KindX".into(), if k == 0 { "Left" } else { "Right" }.into());
        n.p.insert("KindY".into(), "Top".into());
    }
    // Значок `2Duty` — на 5 точек левее края панели.
    let duty = slot(f, id, 2, Kind::Image, Rect::new(-5, 5, 16, 12), -1.);
    f.nodes[duty].name = "MvPartnerDuty".into();
    f.nodes[duty]
        .p
        .insert("Image".into(), "GI,Bm.PanelSpace2.2Duty".into());
    for (i, q) in crew.iter().enumerate() {
        // У рас разные размеры значка. У мода они зависят от PanelPartnerImage.
        let base = format!("Bm.PanelSpace2.2{}", q.portrait);
        let dims = size(&format!("{base}N")).unwrap_or((20, 20));
        let (_, r) = partner_rect(edge, crew.len(), i, dims);
        let button = slot(f, id, i + 3, Kind::Button, r, 0.);
        let n = &mut f.nodes[button];
        n.name = format!("MvPartner{}", q.id);
        for (param, key) in [
            ("ImageNormal", "N"),
            ("ImageNormalA", "A"),
            ("ImageDown", "D"),
            ("ImageDisable", "H"),
        ] {
            n.p.insert(param.into(), format!("GI,{base}{key}"));
        }
        n.btn.disable = q.spot == mv_proto::PartnerSpot::Away;
        if n.btn.disable {
            n.btn.down = false;
            n.btn.hover = false;
        }
    }
}

/// Значок под курсором. При повторной заливке скрытые места остаются для
/// следующего найма и не участвуют в выборе.
pub fn partner_at(f: &Form, x: i32, y: i32) -> Option<(u32, Rect)> {
    let p = &f.nodes[f.find("MvPartners")?];
    if !p.active || !p.rect.has(x, y) {
        return None;
    }
    p.children.iter().find_map(|&j| {
        let n = &f.nodes[j];
        if !n.active || !n.rect.has(x, y) {
            return None;
        }
        Some((n.name.strip_prefix("MvPartner")?.parse().ok()?, n.rect))
    })
}

/// Построить радар на форме нижней панели космоса (или плёнки) по местам `g`: панель `MvRadar` на месте
/// `MapPanel`, рамка `MvRadarF`, кнопка `MvCenterShip` — `x + ΔW` от 1024×768.
pub fn fill(f: &mut Form, v: &RadarView, g: &Geom) -> At {
    let dw = f.size.0 - 1024;
    let shift = |r: Rect| Rect::new(r.x + dw, r.y, r.w, r.h);
    let panel = match f.find("MvRadar") {
        Some(p) => p,
        None => {
            let p = f.add_child(0, Kind::Panel, shift(g.panel), -10.0);
            f.nodes[p].name = "MvRadar".into();
            f.nodes[p].added = false;
            // Помехи — над радаром, под рамкой.
            if let Some((r, img)) = &g.jam {
                let id = f.add_child(0, Kind::Image, shift(*r), -10.5);
                let n = &mut f.nodes[id];
                n.name = "MvRadarA".into();
                n.added = false;
                n.p.insert("Image".into(), img.clone());
                n.p.insert("KindX".into(), "Left".into());
                n.p.insert("KindY".into(), "Top".into());
            }
            if let Some((r, img)) = &g.frame {
                let id = f.add_child(0, Kind::Image, shift(*r), -11.0);
                let n = &mut f.nodes[id];
                n.name = "MvRadarF".into();
                n.added = false;
                n.p.insert("Image".into(), img.clone());
                n.p.insert("KindX".into(), "Left".into());
                n.p.insert("KindY".into(), "Top".into());
            }
            // Кнопка «к своему кораблю» `CenterShip`.
            if let Some((r, normal, hover)) = &g.center {
                let id = f.add_child(0, Kind::Image, shift(*r), -12.0);
                let n = &mut f.nodes[id];
                n.name = "MvCenterShip".into();
                n.added = false;
                n.p.insert("Image".into(), normal.clone());
                n.p.insert("MvImageN".into(), normal.clone());
                // Картинка под мышью — загрузить заранее ([`center_hover`]).
                n.p.insert("MvImageA".into(), hover.clone());
                n.p.insert("KindX".into(), "Left".into());
                n.p.insert("KindY".into(), "Top".into());
            }
            p
        }
    };
    let m = fill_panel(f, panel, v, g);
    f.set_active("MvRadarA", v.jam);
    let r = f.nodes[panel].rect;
    (r, (r.x + g.sme.0, r.y + g.sme.1), m)
}

/// Содержимое радара в панели `panel`: подложка на весь прямоугольник, буферы слоёв `MvRadarUnder` /
/// `MvRadarOver` (`B × B` по центру прямоугольника, лишнее обрезается), звезда, планеты, корабли. Итог — масштаб. Тем
/// же наполняется малый радар окна разговора: буфер и масштаб — общие с экраном системы, прямоугольник —
/// свой.
pub fn fill_panel(f: &mut Form, panel: NodeId, v: &RadarView, g: &Geom) -> f32 {
    let (size, sme) = (f.nodes[panel].size, f.nodes[panel].sme);
    // Дети — от точки панели: левый верх прямоугольника — `−Sme`, буфер — ещё `Size div 2 − B div 2`.
    let full = Rect::new(-sme.0, -sme.1, size.0, size.1);
    let o = (
        size.0 / 2 - g.buf / 2 - sme.0,
        size.1 / 2 - g.buf / 2 - sme.1,
    );
    let bg = slot(f, panel, 0, Kind::Image, full, 5.0);
    f.nodes[bg]
        .p
        .insert("Image".into(), "GI,Bm.PanelSpace2.2RadarT".into());
    // Буферы слоёв — их текстуры ставит `planet_ui` по именам `MvRadarUnder` / `MvRadarOver`.
    let bufr = Rect::new(o.0, o.1, g.buf, g.buf);
    for (k, name, depth) in [(1, "MvRadarUnder", 4.5), (2, "MvRadarOver", 1.0)] {
        let id = slot(f, panel, k, Kind::GraphBuf, bufr, depth);
        f.nodes[id].name = name.into();
    }
    let m = g.scale(v.diameter);
    let c = g.mid();
    // Значки — `c + Trunc(x·м)`.
    let at = |x: f32, y: f32| (o.0 + c + (x * m) as i32, o.1 + c + (y * m) as i32);
    let mut k = 3;
    let layers = v
        .star
        .iter()
        .map(|s| (s, 4.0))
        .chain(v.planet_icons.iter().map(|s| (s, 3.0)))
        .chain(v.ships.iter().map(|s| (s, 2.0)));
    for (ic, depth) in layers {
        icon(f, panel, k, ic, at(ic.x, ic.y), depth);
        k += 1;
    }
    // Лишние узлы прошлых кадров — выключить.
    for &id in f.nodes[panel].children.clone().iter().skip(k) {
        f.nodes[id].active = false;
    }
    f.relayout();
    m
}
