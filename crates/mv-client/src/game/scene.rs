//! Предметы вида системы: станции, астероиды, предметы в космосе, сохранённые фоновые образы и корабли.
//!
//! Что рисовать и какими файлами — решает [`Game::build_scene`] при получении вида звезды (картинки заказываются
//! загрузчику заранее, в кадре только ищутся готовые); сам кадр — функции `draw_*`, они ничего не загружают и не
//! выделяют лишнего.

use super::new_hole::HoleShow;
use super::{Game, rgba};
use crate::assets::{self, Sheet, ShipGfx};
use crate::gfx::{Draw, Gfx, Inst, Pipe, TexId};
use mv_film::Pose;
use mv_proto::{ShipInfo, SpaceImageInfo};
use std::collections::HashMap;
use std::sync::Arc;

/// Картинка доминатора вместо картинки обычного корабля: не игрок,
/// не доминатор, не станция, не транклюкатор и не тот, кому облик дал скрипт; серия `id mod 3` (Блазер, Келлер, Террон),
/// вид `(id shr 1) mod 7 + 1`.
pub(crate) fn dom_graph(s: &ShipInfo) -> Option<String> {
    let rest = s.graph.strip_prefix("Ship.")?;
    if s.station
        || s.script_look
        || s.player.is_some()
        || s.owner == 5
        || ["Blazer.", "Keller.", "Terron.", "Tranclucator"]
            .iter()
            .any(|p| rest.starts_with(p))
    {
        return None;
    }
    let (series, letter) = [("Blazer", 'B'), ("Keller", 'K'), ("Terron", 'T')][(s.id % 3) as usize];
    Some(format!("Ship.{series}.{letter}{}", (s.id >> 1) % 7 + 1))
}

/// Чем рисуется корабль или станция.
pub struct ShipArt {
    /// Ключ текстуры.
    pub key: String,
    pub paths: Vec<String>,
    /// Анимация HAI (корабль); иначе портрет-запасной.
    pub hd: bool,
    /// Описание корабля в конфигурации: размер кадра, центр поворота, обычная анимация.
    pub gfx: ShipGfx,
    pub layer: Layer,
}

/// Когда рисуется станция или босс: по глубине `PosZ` блока графики — позади астероидов,
/// предметов и ракет, между ними и кораблями или перед кораблями.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Far,
    UnderShips,
    OverShips,
}

impl Layer {
    /// Ракеты — 14, корабли — 10; глубины нет — как у станции (30).
    pub fn of(z: Option<f32>) -> Self {
        match z.unwrap_or(30.0) {
            z if z >= 14.0 => Self::Far,
            z if z >= 10.0 => Self::UnderShips,
            _ => Self::OverShips,
        }
    }
}

/// Картинка астероида.
pub struct AstArt {
    pub id: u32,
    pub key: String,
}

/// Предмет в космосе: место и картинка.
pub struct ItemArt {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub key: String,
    /// К концу суток предмета нет ([`mv_proto::StarView::gone`]): виден только на плёнке и до своего кадра.
    pub gone: bool,
}

/// Всё, что рисуется в системе, кроме звезды и сферических планет.
#[derive(Default)]
pub struct Scene {
    star: Option<u32>,
    pub(super) trails: super::tails::Trails,
    /// Корабли и станции звезды: сведения от сервера и картинка.
    pub ships: HashMap<u32, (ShipInfo, Arc<ShipArt>)>,
    /// Планета с графикой станции (например, Роджерия). Номера планет и кораблей независимы.
    pub planet_stations: HashMap<u32, Arc<ShipArt>>,
    pub asteroids: Vec<AstArt>,
    pub items: Vec<ItemArt>,
    /// Станции со своими картинками ухода и прихода телепортом: ключи текстур `[уход, приход]`.
    pub trans: HashMap<u32, [String; 2]>,
}

/// Переход станции со своими картинками: с мгновения `t0` (шаг
/// события в плёнке) уход — обычная анимация доигрывает круг, затем картинка ухода один раз и станция убрана со сцены;
/// приход — картинка прихода один раз, затем обычная анимация с кадра 0. Точка `at` — из события.
pub struct Trans {
    pub star: u32,
    pub ship: u32,
    pub out: bool,
    pub at: (f32, f32),
    pub t0: u64,
    /// Сцену открыли посреди перехода (событие плёнки уже позади): уход сразу играет картинку ухода с кадра 0, без
    /// доигрывания круга.
    pub late: bool,
    /// «Сокращенная» анимация кораблей: вместо картинок — прозрачность ([`fade_alpha`]).
    pub fade: bool,
}

/// Переход станции при «упрощённой анимации»: уход — прозрачность 255 −5 каждые 20 мс, на 0 станция убрана;
/// приход — с 0, +5 каждые 20 мс до 255. Через `dt` мс от начала — непрозрачность 0…1; `None` — переход кончился.
pub fn fade_alpha(out: bool, dt: u64) -> Option<f32> {
    let k = i64::try_from(dt / 20).unwrap_or(i64::MAX).min(255);
    let a = if out { 255 - 5 * k } else { 5 * k };
    (k < 51).then(|| a as f32 / 255.0)
}

/// Сохранённый фоновой образ: орбита вокруг центра и глубина.
pub struct SpaceArt {
    pub key: String,
    point: (f32, f32),
    center: (f32, f32),
    pub depth: f32,
    /// Радиус орбиты и начальный угол (от «верха» по часовой), радианы.
    r: f32,
    a0: f32,
    /// Шаг, радианов за 10 мс.
    step: f32,
    pub frame: u32,
    info: SpaceImageInfo,
}

impl SpaceArt {
    pub fn new(i: &SpaceImageInfo) -> Self {
        let (dx, dy) = (i.point[0] - i.center[0], i.point[1] - i.center[1]);
        Self {
            key: format!("simg:{}", i.template),
            point: (i.point[0], i.point[1]),
            center: (i.center[0], i.center[1]),
            depth: i.point[2].max(0.1),
            r: dx.hypot(dy),
            a0: dx.atan2(-dy),
            step: i.step.to_radians(),
            frame: i.frame.max(0) as u32,
            info: *i,
        }
    }

    /// Запись образа на `t_ms` — нынешняя точка и кадр `frame`.
    pub fn info_at(&self, t_ms: u64, frame: u32) -> SpaceImageInfo {
        let (x, y) = self.point_at(t_ms);
        SpaceImageInfo {
            point: [x, y, self.info.point[2]],
            frame: frame as i32,
            ..self.info
        }
    }

    /// Точка образа через `t_ms` мс реального времени: каждые 10 мс он поворачивается вокруг центра на шаг.
    pub fn point_at(&self, t_ms: u64) -> (f32, f32) {
        if self.step == 0.0 {
            return self.point;
        }
        let a = self.a0 + self.step * (t_ms / 10) as f32;
        (
            self.center.0 + a.sin() * self.r,
            self.center.1 - a.cos() * self.r,
        )
    }
}

pub fn tele_late(frame: u16, ev: u16) -> bool {
    frame > ev.saturating_add(1)
}

pub(super) fn start_of(id: u32) -> u32 {
    id.wrapping_mul(2_654_435_761) >> 8
}

/// Конец круга обычной анимации станции (кадр `(start + t / 60) mod n`, без задержек `.gai`) после мгновения `t0`:
/// первое мгновение, когда номер кадра снова 0.
fn loop_end(start: u32, t0: u64, n: u32) -> u64 {
    let n = u64::from(n.max(1));
    let k = u64::from(start) + t0 / 60;
    (k / n + 1) * n * 60 - u64::from(start) * 60
}

/// Прозрачность из записи: ноль в записи у корабля, которого рисуют, — не «невидим», а непроставленный байт.
fn alpha_of(a: u8) -> f32 {
    if a == 0 { 1.0 } else { f32::from(a) / 255.0 }
}

pub(super) fn ship_alpha(info: &ShipInfo, frame: u16) -> f32 {
    info.script_visibility.map_or_else(
        || alpha_of(info.alpha),
        |(alpha, step)| (alpha + f32::from(frame) * step).clamp(0., 1.),
    )
}

fn ill_alpha(a: f32, jam: bool) -> f32 {
    if jam {
        f32::from(((a * 255.0).round() as u8) >> 2) / 255.0
    } else {
        a
    }
}

/// Угол корабля: байт `round(курс · 256 / 360)` по модулю 256, радианы.
pub fn byte_angle(deg: f32) -> f32 {
    let a = ((f64::from(deg) * 256.0 / 360.0).round() as i64).rem_euclid(256);
    a as f32 * std::f32::consts::TAU / 256.0
}

fn other_player_marker(
    own: Option<mv_proto::ShipId>,
    ship: mv_proto::ShipId,
    player: Option<mv_proto::PlayerId>,
) -> Option<mv_proto::PlayerId> {
    player.filter(|_| Some(ship) != own)
}

fn selected_ranges(mask: u8, range: impl Fn(u8) -> Option<(f32, bool)>) -> [f32; 3] {
    let (mut outer, mut inner, mut gun) = (0_f32, f32::INFINITY, 0_f32);
    for k in 0..5 {
        if mask & (1 << k) != 0
            && let Some((r, missile)) = range(k)
            && r > 0.
        {
            outer = outer.max(r);
            inner = inner.min(r);
            if !missile {
                gun = gun.max(r);
            }
        }
    }
    [
        outer,
        if inner < outer { inner } else { 0. },
        if gun > inner && gun < outer { gun } else { 0. },
    ]
}

/// Знак «сканер игрока эту цель пробивает» у значка орудия.
const SCAN_MARK: &str = "Bm.Items.WeaponTarget";

/// Отметка орудия у его цели: вид и номер цели, центр значка от неё (единицы системы), ключ значка, сканерный знак.
#[derive(Debug, PartialEq)]
struct AimMark {
    aim: (u8, u32),
    at: (f32, f32),
    icon: String,
    pierce: bool,
}

/// Отметки целей по порядку мест орудий: первая — `(−40, −40)` от цели, каждая следующая у той же
/// цели — на 32 правее.
fn aim_marks(gear: &[mv_proto::ItemInfo]) -> Vec<AimMark> {
    let mut guns: Vec<_> = (gear.iter())
        .filter(|i| i.installed)
        .filter_map(|i| Some((i, i.weapon.as_ref()?, i.weapon.as_ref()?.aim?)))
        .collect();
    guns.sort_by_key(|(i, ..)| i.place);
    let mut out: Vec<AimMark> = Vec::new();
    for (it, w, aim) in guns {
        let Some(key) = crate::screens::shop::icon_key(it) else {
            continue;
        };
        let n = out.iter().filter(|m| m.aim == aim).count() as f32;
        out.push(AimMark {
            aim,
            at: (32.0 * n - 40.0, -40.0),
            icon: format!("{key}s"),
            pierce: w.pierce,
        });
    }
    out
}

fn circle_center((x, y): (f32, f32), hardware: bool) -> (f32, f32) {
    if hardware { (x + 0.5, y + 0.5) } else { (x, y) }
}

fn dash_count(r: f32) -> u32 {
    ((std::f64::consts::TAU * f64::from(r) / 20.).round_ties_even() as u32).max(10)
}

/// Тип графики задаёт запись планеты, независимо от её нынешнего владельца.
fn planet_uses_station_art(graph: &str) -> bool {
    graph.strip_prefix("Ruins.").is_some_and(|s| !s.is_empty())
}

impl Game {
    /// Графика корабля или станции по имени из конфигурации; запасные пути — по именам файлов.
    pub(super) fn ship_art(&mut self, graph: &str, station: bool) -> Arc<ShipArt> {
        // «Сокращенная» анимация кораблей: станция — статичная картинка `ImageI`, если
        // она есть; лист — размер рамки `.gi`, центр — в точке станции.
        let still = (station && !crate::screens::settings::live().anim_ship)
            .then(|| self.db.as_ref().and_then(|d| d.image_i_path(graph)))
            .flatten();
        let memo = if still.is_some() {
            format!("{graph}#I")
        } else {
            graph.to_string()
        };
        if let Some(a) = self.art.get(&(memo.clone(), station)) {
            return a.clone();
        }
        let gfx = self
            .db
            .as_ref()
            .and_then(|d| d.ship(graph))
            .unwrap_or_default();
        let layer = Layer::of(self.db.as_ref().and_then(|d| d.depth(graph)));
        let art = if let Some(p) = still {
            ShipArt {
                key: format!("ruinI:{graph}"),
                paths: vec![p],
                hd: false,
                gfx,
                layer,
            }
        } else if station {
            let mut paths = Vec::new();
            if let Some(p) = self.db.as_ref().and_then(|d| d.image_path(graph)) {
                paths.push(p);
            }
            if let Some(k) = graph.strip_prefix("Ruins.") {
                paths.push(format!("DATA/Ruins/{k}.gai"));
            }
            ShipArt {
                key: format!("ruin:{graph}"),
                paths,
                hd: false,
                gfx,
                layer,
            }
        } else {
            let hai = self.ship_hd_paths(graph);
            if hai.is_empty() {
                ShipArt {
                    key: format!("ship:{graph}"),
                    paths: assets::ship_paths(graph),
                    hd: false,
                    gfx,
                    layer,
                }
            } else {
                ShipArt {
                    key: format!("hai:{graph}"),
                    paths: hai,
                    hd: true,
                    gfx,
                    layer,
                }
            }
        };
        let art = Arc::new(art);
        self.art.insert((memo, station), art.clone());
        art
    }

    /// Собрать то, что рисуется в системе, и заказать картинки: вызывается при каждом новом виде звезды.
    pub(super) fn build_scene(&mut self) {
        let Some(mut star) = self.star.take() else {
            return;
        };
        // «Графика доминаторов»: обычные корабли — доминаторы.
        if self.me.as_ref().is_some_and(|m| m.health_fx & 8 != 0) {
            for sh in &mut star.ships {
                if let Some(g) = dom_graph(sh) {
                    sh.graph = g;
                }
            }
        }
        let mut scene = Scene {
            star: Some(star.id),
            ..Default::default()
        };
        if self.scene.star == scene.star {
            scene.trails = std::mem::take(&mut self.scene.trails);
        } else {
            self.trans.clear();
        }
        for planet in &star.planets {
            if planet_uses_station_art(&planet.graph) {
                let art = self.ship_art(&planet.graph, true);
                self.want(&art.key, art.paths.clone());
                scene.planet_stations.insert(planet.id, art);
            }
        }
        for sh in &star.ships {
            let art = self.ship_art(&sh.graph, sh.station);
            self.want(&art.key, art.paths.clone());
            if !art.gfx.tails.is_empty() {
                let key = &art.gfx.tail_keys[usize::from(sh.tail_boost)];
                if let Some(p) = self.db.as_ref().and_then(|db| db.key_path(key)) {
                    self.want(key, vec![p]);
                }
            }
            if let Some([to, from]) = sh
                .station
                .then(|| self.db.as_ref().and_then(|d| d.transition_paths(&sh.graph)))
                .flatten()
            {
                let keys = [
                    format!("ruinTo:{}", sh.graph),
                    format!("ruinFrom:{}", sh.graph),
                ];
                self.want(&keys[0], vec![to]);
                self.want(&keys[1], vec![from]);
                scene.trans.insert(sh.id, keys);
            }
            scene.ships.insert(sh.id, (sh.clone(), art));
        }
        for a in &star.asteroids {
            let mut paths = Vec::new();
            if let Some(p) = self.db.as_ref().and_then(|d| d.image_path(&a.graph)) {
                paths.push(p);
            }
            if let Some(k) = a.graph.strip_prefix("Asteroid.") {
                paths.push(format!("DATA/Asteroid/{k}.gai"));
            }
            let key = format!("ast:{}", a.graph);
            self.want(&key, paths);
            scene.asteroids.push(AstArt { id: a.id, key });
        }
        let items = star.items.iter().map(|i| (i, false));
        for (i, gone) in items.chain(star.gone.iter().map(|i| (i, true))) {
            let Some(db) = self.db.as_ref() else { break };
            let name = db.item_block(&i.block, i.first.as_deref());
            let paths: Vec<String> = db
                .item_image(&i.block, i.first.as_deref())
                .into_iter()
                .collect();
            let key = format!("item:{name}");
            self.want(&key, paths);
            scene.items.push(ItemArt {
                id: i.id,
                x: i.x,
                y: i.y,
                key,
                gone,
            });
        }
        self.star = Some(star);
        self.scene = scene;
    }

    /// Сохранённые фоновые образы галактики: приготовить и заказать файлы.
    pub(super) fn build_space_images(&mut self, imgs: &[SpaceImageInfo]) {
        self.space_imgs = imgs.iter().map(SpaceArt::new).collect();
        for (info, art) in imgs.iter().zip(self.space_imgs.iter()) {
            let Some(path) = self.db.as_ref().and_then(|d| d.space_image(info.template)) else {
                continue;
            };
            if !self.tex.contains_key(&art.key) && self.pending.insert(art.key.clone()) {
                self.requests += 1;
                self.loader.request(art.key.clone(), vec![path]);
            }
        }
    }

    /// Текстура и лист кадров, если картинка уже загружена.
    pub(super) fn ship_hit(&self, id: u32) -> bool {
        let Some((_, art)) = self.scene.ships.get(&id) else {
            return false;
        };
        self.ship_frames
            .get(&id)
            .zip(self.ship_masks.get(&art.key))
            .is_some_and(|(frame, mask)| {
                mask.hit(
                    frame,
                    self.mouse,
                    crate::screens::settings::live().hardware_render,
                )
            })
    }

    pub(super) fn rock_hit(&self, id: u32) -> bool {
        self.rock_frames
            .get(&id)
            .is_some_and(|i| super::sprite_point(i, self.mouse).is_some())
    }

    pub(super) fn art_tex(&self, key: &str) -> Option<(TexId, Sheet)> {
        let t = (*self.tex.get(key)?)?;
        Some((t, self.sheets.get(key)?.clone()))
    }

    /// Кадр `f` листа родного размера; `lt` — левый верхний угол холста на экране (при нашем масштабе — пиксели).
    pub(super) fn blit(
        &self,
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        art: &(TexId, Sheet),
        f: u32,
        lt: (f32, f32),
        alpha: f32,
    ) {
        let (t, sh) = art;
        let z = self.zoom;
        let (cw, ch) = (sh.canvas.0 as f32 * z, sh.canvas.1 as f32 * z);
        let (w, h) = gfx.size();
        if lt.0 > w || lt.1 > h || lt.0 + cw < 0.0 || lt.1 + ch < 0.0 {
            return;
        }
        out.push(Draw {
            tex: *t,
            pipe: Pipe::Sprite,
            inst: Inst {
                center: [lt.0 + cw / 2.0, lt.1 + ch / 2.0],
                half: [cw / 2.0, ch / 2.0],
                rot: 0.0,
                color: [1.0, 1.0, 1.0, alpha],
                extra: [0.0; 4],
                uv: sh.uv(f),
            },
        });
    }

    /// Родной холст центром в экранной точке `a`.
    pub(super) fn blit_at(
        &self,
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        art: &(TexId, Sheet),
        f: u32,
        a: (f32, f32),
        alpha: f32,
    ) {
        let sh = &art.1;
        let z = self.zoom;
        let lt = (
            a.0 - (sh.canvas.0 / 2) as f32 * z,
            a.1 - (sh.canvas.1 / 2) as f32 * z,
        );
        self.blit(gfx, out, art, f, lt, alpha);
    }

    /// Образ глубокого космоса или сохранённый образ: точка `pt` с глубиной `depth` сдвигается на `1/глубина` камеры;
    /// левый верхний угол холста — в `P + (W/2, H/2)` от центра экрана.
    pub(super) fn draw_layer(
        &self,
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        key: &str,
        pt: (f32, f32),
        depth: f32,
        (start, elapsed): (u32, u64),
    ) {
        let Some(art) = self.art_tex(key) else {
            return;
        };
        let sh = &art.1;
        let (cx, cy) = self.screen_center(gfx);
        let (camx, camy) = self.cam();
        let z = self.zoom;
        let p = (
            ((pt.0 - camx) / depth).round(),
            ((pt.1 - camy) / depth).round(),
        );
        let lt = (
            cx + (p.0 + (sh.canvas.0 / 2) as f32) * z,
            cy + (p.1 + (sh.canvas.1 / 2) as f32) * z,
        );
        let f = sh.frame_at(start, elapsed, 50);
        self.blit(gfx, out, &art, f, lt, 1.0);
    }

    /// Слой образов космоса: не больше `limit` туманностей и сохранённые образы вперемешку, от
    /// дальних к ближним; при равной глубине поверх — добавленный позже.
    pub(super) fn draw_space_images(&self, gfx: &Gfx, out: &mut Vec<Draw>, limit: usize) {
        let mut layer = Vec::new();
        for n in self.nebulae.iter().take(limit) {
            let clock = ((n.phase_ms / 10) as u32, self.now_ms);
            layer.push((n.d, format!("neb:{}", n.path), (n.x, n.y), clock));
        }
        let ms = self.sky.image_ms;
        for s in &self.space_imgs {
            layer.push((s.depth, s.key.clone(), s.point_at(ms), (s.frame, ms)));
        }
        far_first(&mut layer, |l| l.0);
        for (depth, key, at, clock) in layer {
            self.draw_layer(gfx, out, &key, at, depth, clock);
        }
    }

    /// Не подменять загружающуюся анимацию шаром даже на один кадр. Для отсутствующей
    /// в установке графики оставляем обычное запасное изображение планеты. Анимация — с кадра 0, а при следующем показе — с
    /// того, на котором сцену закрыли.
    pub(super) fn draw_planet_station(
        &mut self,
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        id: u32,
        at: (f32, f32),
    ) -> bool {
        let Some(art) = self.scene.planet_stations.get(&id).cloned() else {
            return false;
        };
        let Some(img) = self.art_tex(&art.key) else {
            return self.pending.contains(&art.key);
        };
        let frame = img
            .1
            .frame_at(0, self.sky.planet_station_ms(id, self.now_ms), 60);
        self.blit_at(gfx, out, &img, frame, at, 1.0);
        true
    }

    /// Станции и боссы слоя `layer`: родной холст `.gai`, без поворота, центр холста в `Trunc(x, y)`. `ships` — по
    /// очереди появления: кто раньше, тот сверху.
    pub(super) fn draw_stations(
        &mut self,
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        ships: &[Pose],
        layer: Layer,
    ) {
        let tick = self.fx_tick();
        let dying = self
            .fx_tail
            .iter()
            .flat_map(|tail| tail.victims(tick))
            .filter(|(target, _)| !ships.iter().any(|live| live.id == target.id));
        for (p, old) in self.stage.back_to_front(ships, dying) {
            let ((info, art), fade) = if let Some(dying) = old {
                dying
            } else {
                let Some(hull) = self.scene.ships.get(&p.id) else {
                    continue;
                };
                (hull, self.ship_fade_now(p.id))
            };
            if !info.station || art.layer != layer {
                continue;
            }
            // Идёт переход со своими картинками — станцию рисует он (ниже).
            if self.trans.iter().any(|t| t.ship == p.id) || self.station_gone.contains_key(&p.id) {
                continue;
            }
            let Some(img) = self.art_tex(&art.key) else {
                continue;
            };
            let a = self.to_screen(gfx, p.x, p.y);
            // После картинки прихода — обычная анимация с кадра 0.
            let f = match self.station_anim0.get(&p.id) {
                Some(&t) => img.1.frame_at(0, self.now_ms.saturating_sub(t), 60),
                None => img.1.frame_at(start_of(p.id), self.now_ms, 60),
            };
            if fade > 0.0 {
                let jam = self.ship_blind();
                let start = out.len();
                self.blit_at(
                    gfx,
                    out,
                    &img,
                    f,
                    a,
                    ill_alpha(ship_alpha(info, self.frame()), jam) * fade,
                );
                if let Some(d) = out.get(start) {
                    self.ship_frames.insert(p.id, d.inst);
                }
            }
        }
    }

    /// Переходы станций со своими картинками ([`Trans`]): кадр на мгновение `now`; `None` — переход кончился (или
    /// картинки ещё нет). Уход до конца круга обычной анимации — её кадр (`Some((false, кадр))`), дальше — кадр
    /// картинки ухода (`true`); приход — кадр картинки прихода (`true`).
    pub(super) fn trans_frame(&self, t: &Trans, now: u64) -> Option<(bool, u32)> {
        let (_, art) = self.scene.ships.get(&t.ship)?;
        let keys = self.scene.trans.get(&t.ship)?;
        if t.fade {
            fade_alpha(t.out, now.saturating_sub(t.t0))?;
            let (_, sh) = self.art_tex(&art.key)?;
            return Some((false, sh.frame_at(start_of(t.ship), now, 60)));
        }
        if !t.out {
            let (_, sh) = self.art_tex(&keys[1])?;
            return sh.frame_once(now.saturating_sub(t.t0)).map(|f| (true, f));
        }
        let end = self.trans_loop_end(t);
        if now < end {
            let (_, sh) = self.art_tex(&art.key)?;
            return Some((false, sh.frame_at(start_of(t.ship), now, 60)));
        }
        let (_, sh) = self.art_tex(&keys[0])?;
        sh.frame_once(now - end).map(|f| (true, f))
    }

    /// Конец текущего круга обычной анимации станции после `t0`: картинка ухода — с него.
    pub(super) fn trans_loop_end(&self, t: &Trans) -> u64 {
        if t.late {
            return t.t0;
        }
        let Some((_, art)) = self.scene.ships.get(&t.ship) else {
            return t.t0;
        };
        let Some((_, sh)) = self.art_tex(&art.key) else {
            return t.t0;
        };
        if sh.seq.is_empty() {
            return loop_end(start_of(t.ship), t.t0, sh.n);
        }
        let period = sh.period(60);
        t.t0 + period - t.t0 % period
    }

    /// Картинки переходов станций поверх их места.
    pub(super) fn draw_transitions(&self, gfx: &Gfx, out: &mut Vec<Draw>) {
        let jam = self.ship_blind();
        for t in &self.trans {
            let Some((own, f)) = self.trans_frame(t, self.now_ms) else {
                continue;
            };
            let (Some((info, art)), Some(keys)) =
                (self.scene.ships.get(&t.ship), self.scene.trans.get(&t.ship))
            else {
                continue;
            };
            let key = match (own, t.out) {
                (false, _) => &art.key,
                (true, true) => &keys[0],
                (true, false) => &keys[1],
            };
            let Some(img) = self.art_tex(key) else {
                continue;
            };
            let a = self.to_screen(gfx, t.at.0, t.at.1);
            let fade = if t.fade {
                fade_alpha(t.out, self.now_ms.saturating_sub(t.t0)).unwrap_or(0.0)
            } else {
                1.0
            };
            self.blit_at(
                gfx,
                out,
                &img,
                f,
                a,
                ill_alpha(ship_alpha(info, self.frame()) * fade, jam),
            );
        }
    }

    /// Астероиды: положения из плёнки по кадру, родной холст, вращение — сама анимация; первый по списку — сверху.
    pub(super) fn draw_asteroids(&mut self, gfx: &Gfx, out: &mut Vec<Draw>) {
        let Some(film) = &self.film else { return };
        // Растянутая плёнка — между кадрами.
        let poses = match self.frame_f() {
            Some(f) => super::flow_film::asteroids(film, f),
            None => film.sample_asteroids(self.frame()),
        };
        for p in poses.into_iter().rev() {
            let Some(art) = self.scene.asteroids.iter().find(|a| a.id == p.id) else {
                continue;
            };
            let Some(img) = self.art_tex(&art.key) else {
                continue;
            };
            let a = self.to_screen(gfx, p.x, p.y);
            let f = img.1.frame_at(0, self.now_ms, 50);
            let start = out.len();
            self.blit_at(gfx, out, &img, f, a, 1.0);
            if let Some(d) = out.get(start) {
                self.rock_frames.insert(p.id, d.inst);
            }
        }
    }

    /// Предмет на экране: ещё не подобран и не взорван, а исчезнувший за сутки — только пока идёт их плёнка.
    pub(super) fn item_shown(&self, it: &ItemArt) -> bool {
        (!it.gone || self.playing() || self.replay.is_some())
            && !self.fx.item_removed(it.id, self.frame(), self.fx_tick())
    }

    /// Где предмет на этом кадре; `None` — его нет или он ещё не выпал.
    pub(super) fn item_spot(&self, it: &ItemArt) -> Option<(f32, f32)> {
        let frame = self.frame();
        if !self.item_shown(it) {
            return None;
        }
        self.fx
            .drop_at(it.id, frame)
            .unwrap_or_else(|| Some(self.fx.pull_at(it.id, frame).unwrap_or((it.x, it.y))))
    }

    /// Предметы в космосе: родной холст, случайный начальный кадр, центр в `Trunc(x, y)`; кто появился раньше — сверху.
    pub(super) fn draw_items(&self, gfx: &Gfx, out: &mut Vec<Draw>) {
        let mut items: Vec<_> = (self.scene.items.iter())
            .filter_map(|it| Some((it, self.item_spot(it)?)))
            .collect();
        self.stage.items.sort(&mut items, |i| i.0.id);
        for (it, (x, y)) in items.into_iter().rev() {
            let Some(img) = self.art_tex(&it.key) else {
                continue;
            };
            let a = self.to_screen(gfx, x, y);
            let f = img.1.frame_at(start_of(it.id), self.now_ms, 50);
            self.blit_at(gfx, out, &img, f, a, 1.0);
        }
    }

    /// Корабли (не станции): кадр HAI вписан в квадрат `Size × Size`, центр поворота — `SmeImage · Size / SizeImage`
    /// в точке `Trunc(x, y)`, поворот — байт курса, прозрачность — из записи. Поверх — наши значки: кольцо
    /// игрока и подпись.
    /// Дыры на конец суток и события плёнки. Снятая дыра остаётся до конца закрытия.
    pub(super) fn draw_holes(&self, gfx: &Gfx, out: &mut Vec<Draw>, star: &mv_proto::StarView) {
        use mv_film::EventKind::{HoleClosed, HoleOpened};
        let film = self
            .film
            .as_ref()
            .filter(|f| f.star == star.id && (self.playing() || self.replay.is_some()));
        let events = film.map_or(&[][..], |f| f.events.as_slice());
        let now = self.clock().max(0) as u64;
        let elapsed = self.played_ms();
        let start = now.saturating_sub(elapsed);
        let [a0, a1] = if self.fx.me_fight {
            [0, 0]
        } else {
            self.activity
        };
        let speed = crate::screens::settings::live().film_speed.clamp(0, 3) as u8;
        let event_ms = |frame: u16| {
            hole_event_ms(
                mv_film::act_tick_at(a0, a1, speed, u32::from(frame)),
                self.play_ms() as f64,
                self.stretch_now(),
            )
        };
        let gone = events.iter().filter_map(|e| match e.kind {
            HoleClosed { hole, at, .. } if !star.holes.iter().any(|h| h.id == hole) => {
                Some((hole, at, false, "Hole.00"))
            }
            _ => None,
        });
        let live = star.holes.iter().map(|h| {
            (
                h.id,
                (h.x, h.y),
                film.is_some_and(|f| h.day == f.day as i32),
                super::hole_graph(h),
            )
        });
        for (id, at, new_today, graph) in live.chain(gone) {
            // Созданная между сутками ждёт открытия экрана и появляется вне плёнки; в плёнке с нулевого шага —
            // в точке, где её поставил код.
            let show = self.new_hole.show(id);
            if show == HoleShow::Hidden {
                continue;
            }
            let at = events
                .iter()
                .find_map(|e| match e.kind {
                    HoleOpened { hole, at, .. } if hole == id => Some(at),
                    _ => None,
                })
                .unwrap_or(at);
            let image = self.art_tex(&format!("fx:Bm.{graph}"));
            let open = events
                .iter()
                .find_map(|e| match e.kind {
                    HoleOpened { hole, .. } if hole == id => Some(event_ms(e.frame)),
                    _ => None,
                })
                .or_else(|| new_today.then_some(0));
            let close = events.iter().find_map(|e| match e.kind {
                HoleClosed { hole, .. } if hole == id => Some(event_ms(e.frame)),
                _ => None,
            });
            let frame = match show {
                HoleShow::Since(from) if film.is_none() => {
                    hole_frame(from, now.saturating_sub(from), Some(0), None)
                }
                _ => hole_frame(start, elapsed, open, close),
            };
            let Some(frame) = frame else {
                continue;
            };
            let (sx, sy) = self.to_screen(gfx, at.0, at.1);
            if let Some(img) = &image {
                self.blit_at(
                    gfx,
                    out,
                    img,
                    frame.min(img.1.n.saturating_sub(1)),
                    (sx, sy),
                    1.0,
                );
                continue;
            }
            let scale = self.zoom.max(0.5);
            Self::ring(
                gfx,
                out,
                sx,
                sy,
                40.0 * scale,
                3.0,
                rgba(0.55, 0.2, 0.9, 0.9),
            );
            Self::ring(
                gfx,
                out,
                sx,
                sy,
                22.0 * scale,
                2.0,
                rgba(0.3, 0.05, 0.55, 0.9),
            );
        }
    }

    /// Предмет под мышью в режиме приказов и «можно взять» ли его (список сервера `MeView::takeable`).
    pub(super) fn pick_item_under(&self, gfx: &Gfx) -> Option<(u32, bool)> {
        if !self.orders_mode() {
            return None;
        }
        let (wx, wy) = self.to_world(gfx, self.mouse.0, self.mouse.1);
        let Some((2, id, _, _)) = self.thing_at(wx, wy) else {
            return None;
        };
        let take = self.me.as_ref().is_some_and(|m| m.takeable.contains(&id));
        Some((id, take))
    }

    pub(super) fn draw_pickup(&mut self, gfx: &Gfx, out: &mut Vec<Draw>, ships: &[Pose]) {
        if !self.orders_mode() {
            self.pick_t0 = None;
            self.circle_start = None;
            self.pick_hover = None;
            return;
        }
        let Some((ship, pickups, hook)) = self
            .me
            .as_ref()
            .map(|m| (m.ship, m.pickups.clone(), m.hook_radius))
        else {
            return;
        };
        let now = self.now_ms;
        let t0 = *self.pick_t0.get_or_insert(now);
        if let Some(img) = self.art_tex("fx:Bm.PI.ItemTakeAnim") {
            let n = u64::from(img.1.n.max(1));
            let f = ((now.saturating_sub(t0) / 50) % n) as u32;
            for id in &pickups {
                let Some((x, y)) = (self.scene.items.iter())
                    .find(|i| i.id == *id)
                    .and_then(|i| self.item_spot(i))
                else {
                    continue;
                };
                // Смещение — в единицах системы: при масштабе — вместе с ним.
                let (sx, sy) = self.to_screen(gfx, x - 20.0, y + 20.0);
                self.blit_at(gfx, out, &img, f, (sx, sy), 1.0);
            }
        }
        self.draw_aim_marks(gfx, out, ships);
        let modes = self.pick_mode != super::PickMode::None
            || self.weapon_sel != 0
            || self.custom_circle().is_some();
        let under = if modes {
            None
        } else {
            self.pick_item_under(gfx).map(|(id, _)| id)
        };
        let Some(id) = under else {
            self.pick_hover = None;
            if let Some(me) = ships.iter().find(|p| p.id == ship) {
                self.action_circles(gfx, out, self.to_screen(gfx, me.x, me.y));
            }
            return;
        };
        self.circle_start = None;
        let start = match self.pick_hover {
            Some((h, t)) if h == id => t,
            _ => {
                self.pick_hover = Some((id, now));
                now
            }
        };
        let Some(me) = ships.iter().find(|p| p.id == ship) else {
            return;
        };
        let (sx, sy) = circle_center(
            self.to_screen(gfx, me.x, me.y),
            crate::screens::settings::live().hardware_render,
        );
        let z = self.zoom;
        let ticks = now.saturating_sub(start) / 50;
        if let Some(r) = hook.filter(|&r| r > 0.0) {
            // Затенение вне главного круга: кольцо от круга до дальнего угла экрана.
            Self::shade_outside(gfx, out, (sx, sy), r * z);
            Self::dashed(gfx, out, (sx, sy), r, z, ticks, [0.0, 0.0, 1.0, 1.0]);
        }
        let radar = self.radar_range();
        if radar > 0.0 {
            Self::dashed(gfx, out, (sx, sy), radar, z, ticks, [0.0, 1.0, 0.0, 1.0]);
        }
    }

    /// Отметки целей орудий в режиме приказов: значок орудия у цели и поверх него — знак сканерного
    /// эффекта `Bm.Items.WeaponTarget`. Смещения — в единицах системы, как у отметки подбора.
    fn draw_aim_marks(&mut self, gfx: &Gfx, out: &mut Vec<Draw>, ships: &[Pose]) {
        let marks = match self.me.as_ref() {
            Some(m) => aim_marks(&m.gear),
            None => return,
        };
        if marks.is_empty() {
            return;
        }
        let keys: Vec<String> = (marks.iter().map(|m| m.icon.clone()))
            .chain([SCAN_MARK.to_string()])
            .collect();
        for k in keys {
            if let Some(p) = self.db.as_ref().and_then(|d| d.key_path(&k)) {
                self.want(&format!("fx:{k}"), vec![p]);
            }
        }
        let frame = self.frame();
        for m in &marks {
            let id = m.aim.1;
            let at = match m.aim.0 {
                1 => ships.iter().find(|p| p.id == id).map(|p| (p.x, p.y)),
                2 => (self.scene.items.iter())
                    .find(|i| i.id == id)
                    .and_then(|i| self.item_spot(i)),
                3 => (self.film.as_ref()).and_then(|f| {
                    let rocks = f.sample_asteroids(frame);
                    rocks.iter().find(|p| p.id == id).map(|p| (p.x, p.y))
                }),
                4 => (self.film.as_ref())
                    .and_then(|f| f.missiles.iter().find(|x| x.id == id))
                    .and_then(|x| x.at(frame))
                    .map(|p| (p.x, p.y)),
                _ => None,
            };
            let Some((x, y)) = at else {
                continue;
            };
            let center = (x + m.at.0, y + m.at.1);
            self.blit_still(gfx, out, &m.icon, center);
            if m.pierce {
                self.blit_still(gfx, out, SCAN_MARK, (center.0 - 10.0, center.1 + 10.0));
            }
        }
    }

    /// Неподвижная картинка `key` центром в точке системы `at`.
    fn blit_still(&self, gfx: &Gfx, out: &mut Vec<Draw>, key: &str, at: (f32, f32)) {
        let Some(tex) = self.tex.get(&format!("fx:{key}")).copied().flatten() else {
            return;
        };
        let (w, h) = gfx.tex_size(tex);
        let art = (
            tex,
            Sheet {
                cols: 1,
                rows: 1,
                n: 1,
                canvas: (w as u32, h as u32),
                seq: Default::default(),
            },
        );
        self.blit_at(gfx, out, &art, 0, self.to_screen(gfx, at.0, at.1), 1.0);
    }

    /// Пунктирный круг `SpaceCircle`: радиус `r` в единицах системы, `ticks` шагов вращения по 50 мс.
    fn action_circles(&mut self, gfx: &Gfx, out: &mut Vec<Draw>, center: (f32, f32)) {
        let selected = self.weapon_sel;
        let ranges = selected_ranges(selected, |k| {
            self.weapon_at(k).map(|w| (w.range, w.ammo.is_some()))
        });
        let radar = self.radar_range();
        // Режимы и особый выбор — кругом своего цвета, орудия — до трёх красных, над объектом — зелёный.
        let (ranges, color, key) = match super::mode_circle(
            self.pick_mode,
            self.custom_circle(),
            (selected != 0).then_some(ranges[0]),
            radar,
            self.icpt_range(),
        ) {
            Some((_, c)) if selected != 0 && c == [255, 0, 0] => (ranges, c, selected),
            Some((r, c)) => ([r, 0., 0.], c, 1 << 5 | self.pick_mode as u8),
            None if self.target_under(gfx).is_some() => ([radar, 0., 0.], [0, 255, 0], 0),
            None => {
                self.circle_start = None;
                return;
            }
        };
        let color = [
            f32::from(color[0]) / 255.,
            f32::from(color[1]) / 255.,
            f32::from(color[2]) / 255.,
            1.,
        ];
        let start = match self.circle_start {
            Some((was, t)) if was == key => t,
            _ => {
                self.circle_start = Some((key, self.now_ms));
                self.now_ms
            }
        };
        let ticks = self.now_ms.saturating_sub(start) / 50;
        let center = circle_center(center, crate::screens::settings::live().hardware_render);
        Self::shade_outside(gfx, out, center, ranges[0] * self.zoom);
        for r in ranges.into_iter().filter(|r| *r > 0.) {
            Self::dashed(gfx, out, center, r, self.zoom, ticks, color);
        }
    }

    fn shade_outside(gfx: &Gfx, out: &mut Vec<Draw>, (sx, sy): (f32, f32), inner: f32) {
        if inner <= 0. || !crate::screens::settings::live().shade_action_circle {
            return;
        }
        let (w, h) = gfx.size();
        let far = sx
            .abs()
            .max((w - sx).abs())
            .hypot(sy.abs().max((h - sy).abs()))
            + 2.;
        if far > inner {
            out.push(Draw {
                tex: gfx.white,
                pipe: Pipe::Ring,
                inst: Inst {
                    center: [sx, sy],
                    half: [far, far],
                    rot: 0.,
                    color: [0., 0., 0., 127. / 255.],
                    extra: [1. - inner / far, 1., 0., 0.],
                    uv: [0., 0., 1., 1.],
                },
            });
        }
    }

    fn dashed(
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        c: (f32, f32),
        r: f32,
        z: f32,
        ticks: u64,
        color: [f32; 4],
    ) {
        let smooth = crate::screens::settings::live().hardware_render;
        // Суммарное покрытие поперёк штриха по кадрам — около 0,89 пикселя.
        // Сохраняем шаг и длину, калибруем только ширину и яркость сглаживания.
        let mut color = color;
        if smooth {
            color[3] *= 0.95;
        }
        let n = dash_count(r);
        let step = std::f32::consts::TAU / n as f32;
        let turn = (ticks as f64 * 2.0 / f64::from(r)).rem_euclid(std::f64::consts::TAU) as f32;
        let pt = |a: f32| (c.0 + a.sin() * r * z, c.1 - a.cos() * r * z);
        for k in 0..n {
            let a0 = turn + step * k as f32;
            let (p0, p1) = (pt(a0), pt(a0 + step));
            let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
            let len = dx.hypot(dy) / 2.0;
            if len < 0.3 {
                continue;
            }
            // Половина хорды. Для сглаживания оставляем ещё по полпикселя с каждого края.
            let (pipe, half) = if smooth {
                (Pipe::Dash, [len / 2.0 + 0.5, 0.94])
            } else {
                (Pipe::Sprite, [len / 2.0, 0.5])
            };
            out.push(Draw {
                tex: gfx.white,
                pipe,
                inst: Inst {
                    center: [(p0.0 + p1.0) / 2.0, (p0.1 + p1.1) / 2.0],
                    half,
                    rot: dy.atan2(dx),
                    color,
                    extra: [half[0], 0., 0., 0.],
                    uv: [0.0, 0.0, 1.0, 1.0],
                },
            });
        }
    }

    pub(super) fn draw_ships(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>, ships: &[Pose]) {
        let me_ship = self.me.as_ref().map(|m| m.ship);
        let mut marks = Vec::new();
        let jam = self.ship_blind();
        let hw = crate::screens::settings::live().hardware_render;
        let frame_idx = self.frame();
        let tick = self.fx_tick();
        let dying = self
            .fx_tail
            .iter()
            .flat_map(|tail| tail.victims(tick))
            .filter(|(target, _)| !ships.iter().any(|live| live.id == target.id));
        // Кто появился на сцене раньше — сверху.
        for (s, old) in self.stage.back_to_front(ships, dying) {
            let ((info, art), fade) = if let Some(dying) = old {
                dying
            } else {
                let Some(hull) = self.scene.ships.get(&s.id) else {
                    continue;
                };
                (hull, self.ship_fade_now(s.id))
            };
            if info.station || fade <= 0.0 {
                continue;
            }
            let (sx, sy) = self.to_screen(gfx, s.x, s.y);
            // За краем экрана с запасом 10 % кадры анимации стоят.
            let (w, h) = gfx.size();
            let seen = (-0.1 * w..=1.1 * w).contains(&sx) && (-0.1 * h..=1.1 * h).contains(&sy);
            let alpha = ill_alpha(ship_alpha(info, frame_idx), jam) * fade;
            let start = out.len();
            let mut pivot = [0.; 4];
            let hd = if art.hd { self.art_tex(&art.key) } else { None };
            if let Some((t, sh)) = hd {
                let sg = &art.gfx;
                let ms = self.now_ms + u64::from(s.id) * 977;
                // Кадр: автомат состояний по состояниям того файла, из которого лист
                // (полный — `Anim`, сокращённый — `AnimS`); не хватает кадров — обычная анимация, иначе все по 70 мс.
                let states = sg.states_of(sh.n);
                let st = u64::from(sg.state_time);
                let now = self.now_ms;
                let f = match states {
                    Some(v) => self
                        .ship_anim
                        .entry(s.id)
                        .or_insert_with(|| super::anim::ShipAnim::new(s.id, v, now))
                        .frame(v, st, now, seen)
                        .min(sh.n - 1),
                    None => match sg.normal.first() {
                        Some(&(delay, a, b)) => {
                            let (lo, hi) = (a.min(b), a.max(b));
                            let len = u64::from(hi - lo + 1);
                            let k = (ms / u64::from(delay.max(10))) % len;
                            let k = if a <= b { k } else { len - 1 - k };
                            (lo + k as u32).min(sh.n - 1)
                        }
                        None => ((ms / 70) % u64::from(sh.n)) as u32,
                    },
                };
                let (szw, szh) = if sg.size.0 > 0.0 {
                    sg.size
                } else {
                    (128.0, 128.0)
                };
                let (smx, smy) = if sg.size.0 > 0.0 {
                    sg.sme
                } else {
                    (64.0, 64.0)
                };
                // Квадрат `Size × Size`; центр поворота — `SmeImage`, пересчитанный на новый размер и округлённый.
                let size = info.size.max(1) as f32;
                let (px, py) = ((smx * size / szw).round(), (smy * size / szh).round());
                // Наш масштаб не мельче 0,12: корабль на дальнем плане остаётся видимым.
                let z = self.zoom.max(0.12);
                let rot = sg.geometry.angle.map_or_else(
                    || byte_angle(s.angle),
                    |a| f32::from(a) * std::f32::consts::TAU / 256.,
                );
                pivot = [px * z, py * z, sx, sy];
                let (dx, dy) = (size / 2.0 - px, size / 2.0 - py);
                let (cs, sn) = (rot.cos(), rot.sin());
                let center = [sx + (dx * cs - dy * sn) * z, sy + (dx * sn + dy * cs) * z];
                let (w, h) = gfx.size();
                let reach = size * z * 1.5;
                if center[0] + reach >= 0.0
                    && center[1] + reach >= 0.0
                    && center[0] - reach <= w
                    && center[1] - reach <= h
                {
                    out.push(Draw {
                        tex: t,
                        pipe: Pipe::Sprite,
                        inst: Inst {
                            center,
                            half: [size / 2.0 * z, size / 2.0 * z],
                            rot,
                            color: [1.0, 1.0, 1.0, alpha],
                            extra: [0.0; 4],
                            uv: sh.uv(f),
                        },
                    });
                }
            } else if !art.hd
                && let Some(t) = self.tex.get(&art.key).copied().flatten()
            {
                // Запасной портрет (корабля HD в данных нет).
                let (tw, th) = gfx.tex_size(t);
                let k = if tw < 40.0 {
                    1.5
                } else {
                    0.45 * self.zoom.max(0.25) / 0.35
                };
                out.push(Draw {
                    tex: t,
                    pipe: Pipe::Sprite,
                    inst: Inst {
                        center: [sx, sy],
                        half: [tw / 2.0 * k, th / 2.0 * k],
                        rot: if tw < 40.0 {
                            0.0
                        } else {
                            (s.angle + 45.0).to_radians()
                        },
                        color: [1.0, 1.0, 1.0, alpha],
                        extra: [0.0; 4],
                        uv: [0.0, 0.0, 1.0, 1.0],
                    },
                });
            }
            if let Some(d) = out.get(start) {
                // Та же опора и холст у отрисовки и маски попадания.
                let mut frame = d.inst;
                frame.extra = pivot;
                self.ship_frames.insert(s.id, frame);
                if pivot != [0.; 4] && !info.station && hw {
                    out[start].pipe = Pipe::Ship;
                    out[start].inst = frame;
                }
            }
            // Подпись и сплошная обводка нужны только другим игрокам. Дальность своего
            // корабля показывает action_circles при выборе орудий, независимо от приказа атаки.
            if old.is_none()
                && let Some(pid) = other_player_marker(me_ship, s.id, info.player)
            {
                marks.push((sx, sy, pid, info.name.clone()));
            }
        }
        for (sx, sy, pid, name) in marks {
            Self::ring(gfx, out, sx, sy, 30.0, 2.0, rgba(1.0, 0.85, 0.2, 0.9));
            let n = self
                .players
                .iter()
                .find(|p| p.id == pid)
                .map_or(name, |p| p.name.clone());
            self.label(
                gfx,
                out,
                &n,
                13,
                sx,
                sy + 34.0,
                rgba(1.0, 0.9, 0.4, 1.0),
                true,
            );
        }
    }
}

/// Слой фона: от большей глубины к меньшей, при равной порядок прежний.
fn far_first<T>(layer: &mut [T], depth: impl Fn(&T) -> f32) {
    layer.sort_by(|a, b| depth(b).total_cmp(&depth(a)));
}

/// Начало эффекта растягивается вместе с плёнкой, а его собственные кадры — нет.
fn hole_event_ms(at: f64, duration: f64, stretch: f64) -> u64 {
    (at * duration * stretch / 2500.).round() as u64
}

/// Кадр 50 мс. Исчезновение ждёт границы круга, включая случай открытия в те же сутки.
fn hole_frame(start: u64, elapsed: u64, open: Option<u64>, close: Option<u64>) -> Option<u32> {
    const OPEN: u64 = 50 * 50;
    const LOOP: u64 = 51 * 50;
    let clock = start + elapsed;
    let origin = if let Some(at) = open {
        if elapsed < at {
            return None;
        }
        let since = elapsed - at;
        if since < OPEN {
            return Some((since / 50) as u32);
        }
        start + at + OPEN
    } else {
        0
    };
    if let Some(at) = close {
        let requested = start + at;
        let boundary = origin + requested.saturating_sub(origin).div_ceil(LOOP) * LOOP;
        if clock >= boundary {
            let step = (clock - boundary) / 50;
            return (step < 27).then_some(101 + step as u32);
        }
    }
    Some(50 + (((clock - origin) / 50) % 51) as u32)
}
