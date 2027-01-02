pub(crate) mod cache;
use mv_data::Vfs;
use mv_media::Rgba;

/// На первом входе читаются каталоги всех пакетов. Отображения независимы,
/// но при совпадении пути первым должен остаться пакет из списка установки.
pub(crate) fn open_packages(dir: &std::path::Path, lang: &str) -> mv_data::Result<Vfs> {
    let install = mv_data::Install::open(dir, lang)?;
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(4);
    if workers < 2 || install.packages.len() < 4 {
        return Vfs::open_install(&install);
    }
    let packages = std::thread::scope(|scope| {
        let tasks: Vec<_> = install
            .packages
            .chunks(install.packages.len().div_ceil(workers))
            .map(|paths| {
                scope.spawn(move || {
                    paths
                        .iter()
                        .map(mv_data::Pkg::open)
                        .collect::<mv_data::Result<Vec<_>>>()
                })
            })
            .collect();
        let mut packages = Vec::with_capacity(install.packages.len());
        for task in tasks {
            packages.extend(
                task.join()
                    .unwrap_or_else(|e| std::panic::resume_unwind(e))?,
            );
        }
        Ok::<_, mv_data::Error>(packages)
    })?;
    Ok(Vfs::from_pkgs(packages).with_root(install.dir))
}

const RACE_KINDS: [(&str, &str); 7] = [
    ("Ranger", "R"),
    ("Transport", "T"),
    ("Liner", "L"),
    ("Warrior", "W"),
    ("Pirate", "P"),
    ("Diplomat", "D"),
    ("BigWarrior", "BW"),
];

/// Портрет корабля по имени картинки (`Ship.Fei.Ranger`, `Ship.Blazer.B5`, `Ruins.SB`).
pub fn ship_paths(graph: &str) -> Vec<String> {
    let parts: Vec<&str> = graph.split('.').collect();
    let mut out = Vec::new();
    match parts.as_slice() {
        ["Ship", "Blazer" | "Keller" | "Terron", k] => {
            let n: String = k.chars().filter(char::is_ascii_digit).collect();
            out.push(format!("DATA/ShipP/2{}{n}.gi", parts[1].to_lowercase()));
        }
        ["Ship", race, "PirateClan"] => out.push(format!("DATA/ShipP/{race}PC.gi")),
        ["Ship", race, kind] => {
            if let Some((_, l)) = RACE_KINDS.iter().find(|(k, _)| k == kind) {
                out.push(format!("DATA/ShipP/2{race}{l}.gi"));
            }
            out.push(format!("DATA/ShipP/2{race}R.gi"));
        }
        ["Ruins", x] => {
            out.push(format!("DATA/Ship/Map{x}.png"));
            out.push("DATA/Ship/MapSpecial.png".into());
        }
        _ => {}
    }
    out.push("DATA/ShipP/2PeopleR.gi".into());
    out
}

pub struct GfxDb {
    pub(crate) cfg: std::sync::Arc<mv_data::cfg::Cfg>,
}

/// Корабль: анимации (полная и сокращённая), логический квадрат, центр поворота, кадры обычной анимации.
#[derive(Clone, Debug, Default)]
pub struct ShipGfx {
    pub geometry: ShipGeometry,
    /// Точки в исходном кадре и ключи обычного хода и форсажа.
    pub tails: Vec<(f32, f32)>,
    pub tail_keys: [String; 2],
    pub image: Option<String>,
    pub image_s: Option<String>,
    pub size: (f32, f32),
    pub sme: (f32, f32),
    pub normal: Vec<(u32, u32, u32)>,
    pub states: Vec<AnimState>,
    pub states_s: Vec<AnimState>,
    /// Раз в столько мс выбирается следующее состояние (`StateTime`, обычно 2000).
    pub state_time: u32,
}

impl ShipGfx {
    /// Состояния того файла, из которого лист в `n` кадров: полного (`Anim`) или сокращённого (`AnimS`).
    pub fn states_of(&self, n: u32) -> Option<&[AnimState]> {
        [&self.states, &self.states_s]
            .into_iter()
            .find(|v| !v.is_empty() && v.iter().all(|a| a.max_frame() < n))
            .map(Vec::as_slice)
    }
}

/// Ключи шаблона корабля.
#[derive(Clone, Debug, Default)]
pub struct ShipGeometry {
    pub angle: Option<u8>,
    pub ports: Vec<(f32, f32)>,
    pub target_size: Option<f32>,
}

impl ShipGeometry {
    fn read<'a>(param: impl Fn(&str) -> Option<&'a str>) -> Self {
        let angle = param("AngleOverride").and_then(|s| {
            s.chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .ok()
        });
        let ports = (1..=10)
            .filter_map(|n| {
                let v = nums(param(&format!("WeaponPort{n}"))?);
                Some((*v.first()?, *v.get(1)?))
            })
            .collect();
        let target_size = param("TargetSizeK")
            // Дробное — по цифрам.
            .map(|s| mv_data::sav::by_digits(s) as f32);
        Self {
            angle,
            ports,
            target_size,
        }
    }

    pub fn weapon_port(&self, seed: u32) -> Option<(f32, f32)> {
        let n = self.ports.len() as u64;
        if n == 0 {
            return None;
        }
        let i = u64::from(seed).pow(2) / 11 % n;
        Some(self.ports[i as usize])
    }
}

/// Список состояний — `Normal`, затем `0`, `1`, …: в `Main.dat` записи блока отсортированы, и `Normal`
/// в нём последний, а автомат считает последнюю анимацию списка особой.
fn sort_states(mut v: Vec<AnimState>) -> Vec<AnimState> {
    v.sort_by_key(|s| {
        if s.name.trim().eq_ignore_ascii_case("Normal") {
            0
        } else {
            (s.name.trim().parse::<u32>()).map_or(u64::MAX, |n| u64::from(n) + 1)
        }
    });
    v
}

/// Состояние анимации корабля: имя (`Normal`, `0`, `1`, …), вес выбора, кадры с задержками.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnimState {
    pub name: String,
    pub weight: u32,
    /// Кадры по порядку показа с задержкой каждого, мс.
    pub frames: Vec<(u32, u32)>,
}

impl AnimState {
    /// Длительность проигрывания один раз, мс.
    pub fn duration(&self) -> u64 {
        self.frames.iter().map(|f| u64::from(f.1.max(1))).sum()
    }

    /// Кадр через `t` мс от начала (за концом — последний).
    pub fn frame_at(&self, t: u64) -> u32 {
        let mut t = t;
        for &(f, ms) in &self.frames {
            let ms = u64::from(ms.max(1));
            if t < ms {
                return f;
            }
            t -= ms;
        }
        self.frames.last().map_or(0, |f| f.0)
    }

    /// Наибольший номер кадра — чтобы проверить, хватает ли кадров в файле.
    pub fn max_frame(&self) -> u32 {
        self.frames.iter().map(|f| f.0).max().unwrap_or(0)
    }
}

/// Кадров в одном диапазоне — не больше, чем бывает в листе: лишние нули в тексте мода занимали всю память.
pub const FRAMES_MAX: u32 = 2048;

/// Диапазон кадров `a-b` из текста `name`, не длиннее [`FRAMES_MAX`].
pub fn frame_span(name: &str, a: u32, b: u32) -> (u32, u32) {
    if a.abs_diff(b) < FRAMES_MAX {
        return (a, b);
    }
    let cut = if a <= b {
        a + (FRAMES_MAX - 1)
    } else {
        a - (FRAMES_MAX - 1)
    };
    eprintln!("{name}: кадры {a}-{b} — взято до {cut}");
    (a, cut)
}

/// `вес,[задержка,первый-последний][…]` → состояние: диапазоны развёрнуты в кадры (убывающий диапазон — назад).
fn anim_state(name: &str, s: &str) -> AnimState {
    let weight = s
        .split(',')
        .next()
        .and_then(|w| w.trim().parse().ok())
        .unwrap_or(1);
    // Диапазоны — текст мода: их сумма тоже не без предела.
    const FRAMES: usize = 4096;
    let mut frames = Vec::new();
    for (d, a, b) in anim_ranges(s) {
        let left = FRAMES.saturating_sub(frames.len());
        let (a, b) = frame_span(name, a, b);
        if a <= b {
            frames.extend((a..=b).map(|f| (f, d)).take(left));
        } else {
            frames.extend((b..=a).rev().map(|f| (f, d)).take(left));
        }
    }
    AnimState {
        name: name.to_string(),
        weight,
        frames,
    }
}

/// Планета: карта поверхности, облака (скорость, путь), цвет атмосферы, радиус.
#[derive(Clone, Debug)]
pub struct PlanetGfx {
    pub surface: String,
    pub clouds: Vec<(f64, String)>,
    pub atm: Option<[u8; 3]>,
    pub radius: i32,
}

/// Годные строки `List` щита у колец: место и вес с роликами строки.
pub struct Adverts {
    pub offset: (f32, f32),
    pub rows: Vec<(u32, Vec<String>)>,
}

/// Встроенный в кольцо экран: строка — случайно по весам, её ролики подряд, каждый — один круг с кадра 0, потом новый
/// выбор. Меняет только картинку на клиенте, не ГПСЧ мира.
pub struct PlanetScreen {
    pub offset: (f32, f32),
    pub start_ms: Option<u64>,
    rows: Vec<(u32, Vec<String>)>,
    queue: std::collections::VecDeque<String>,
    rng: mv_core::Rng,
}

impl PlanetScreen {
    pub fn new(a: Adverts, seed: u32) -> Self {
        let mut s = Self {
            offset: a.offset,
            start_ms: None,
            rows: a.rows,
            queue: Default::default(),
            rng: mv_core::Rng::new(seed),
        };
        s.fill();
        s
    }

    /// В очереди — ролик на экране и следующий: его картинка заказывается заранее.
    fn fill(&mut self) {
        while self.queue.len() < 2 {
            let total = self.rows.iter().map(|r| r.0).sum::<u32>();
            if total == 0 {
                return;
            }
            let mut n = self.rng.below(total);
            let row = self.rows.iter().find(|r| {
                let hit = n < r.0;
                n = n.saturating_sub(r.0);
                hit
            });
            self.queue
                .extend(row.into_iter().flat_map(|r| r.1.iter().cloned()));
        }
    }

    /// Сколько роликов во всех строках.
    pub fn clips(&self) -> usize {
        self.rows.iter().map(|r| r.1.len()).sum()
    }

    pub fn current(&self) -> Option<&str> {
        self.queue.front().map(String::as_str)
    }

    pub fn following(&self) -> Option<&str> {
        self.queue.get(1).map(String::as_str)
    }

    /// Ролик кончился (или не прочитался): следующий — с кадра 0.
    pub fn advance(&mut self) {
        self.queue.pop_front();
        self.start_ms = None;
        self.fill();
    }
}

pub fn screen_kind(ring: i32, radius: i32) -> Option<u8> {
    match (ring, radius) {
        (1, 100) => Some(0),
        (4, 100) => Some(1),
        (5, 100) => Some(2),
        _ => None,
    }
}

/// Числа через запятую — по цифрам.
fn nums(s: &str) -> Vec<f32> {
    s.split(',')
        .map(|v| mv_data::sav::by_digits(v) as f32)
        .collect()
}

/// `вес,[задержка,первый-последний][…]` → диапазоны.
fn anim_ranges(s: &str) -> Vec<(u32, u32, u32)> {
    s.split('[')
        .skip(1)
        .filter_map(|r| {
            let r = r.split(']').next()?;
            let (d, range) = r.split_once(',')?;
            let (a, b) = range.split_once('-')?;
            Some((
                d.trim().parse().ok()?,
                a.trim().parse().ok()?,
                b.trim().parse().ok()?,
            ))
        })
        .collect()
}

impl GfxDb {
    pub fn load(dir: &std::path::Path, lang: &str) -> Option<Self> {
        let inst = mv_data::Install::open(dir, lang).ok()?;
        mv_data::cfg::Cfg::load(&inst).ok().map(|cfg| Self {
            cfg: std::sync::Arc::new(cfg),
        })
    }

    fn param(&self, name: &str, p: &str) -> Option<&str> {
        self.cfg.main.get(&format!("Data.SE.{name}.{p}"))
    }

    fn path(&self, name: &str, p: &str) -> Option<String> {
        mv_data::cfg::resolve_graphic_param(&self.cfg.main, &self.cfg.cache, name, p)
            .and_then(|r| r.vfs_path())
    }

    pub fn ship(&self, graph: &str) -> Option<ShipGfx> {
        Self::ship_in(&self.cfg, graph)
    }

    pub(crate) fn ship_in(cfg: &mv_data::cfg::Cfg, graph: &str) -> Option<ShipGfx> {
        let path = |p: &str| {
            mv_data::cfg::resolve_graphic_param(&cfg.main, &cfg.cache, graph, p)
                .and_then(|r| r.vfs_path())
        };
        let param = |p: &str| cfg.main.get(&format!("Data.SE.{graph}.{p}"));
        let image = path("Image");
        let image_s = path("ImageS");
        if image.is_none() && image_s.is_none() {
            return None;
        }
        let pair = |p: &str, d: (f32, f32)| {
            param(p)
                .map(nums)
                .filter(|v| v.len() >= 2)
                .map_or(d, |v| (v[0], v[1]))
        };
        let size = pair("SizeImage", (128.0, 128.0));
        let states = |block: &str| -> Vec<AnimState> {
            sort_states(
                cfg.main
                    .block(&format!("Data.SE.{graph}.{block}"))
                    .map(|b| {
                        b.items
                            .iter()
                            .filter_map(|it| Some(anim_state(&it.name, it.value.as_param()?)))
                            .filter(|s| !s.frames.is_empty())
                            .collect()
                    })
                    .unwrap_or_default(),
            )
        };
        let prefix = param("TailPrefix").unwrap_or("").trim();
        Some(ShipGfx {
            geometry: ShipGeometry::read(param),
            tails: (1..=10)
                .map(|n| pair(&format!("Tail{n}"), (0., 0.)))
                .filter(|p| p.1 > 0.)
                .collect(),
            tail_keys: [0, 1].map(|n| format!("Bm.Tail.{prefix}0{n}")),
            image,
            image_s,
            size,
            sme: pair("SmeImage", (size.0 / 2.0, size.1 / 2.0)),
            normal: param("Anim.Normal").map(anim_ranges).unwrap_or_default(),
            states: states("Anim"),
            states_s: states("AnimS"),
            state_time: param("StateTime")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(2000),
        })
    }

    pub fn comets(&self, bg: i32) -> Option<(Vec<Vec<String>>, [u32; 2])> {
        let raw = self.cfg.main.get(&format!("Data.StyleComet.{bg:02}"))?;
        let mut groups = Vec::new();
        let mut pairs = raw.split(',').map(str::trim);
        while let (Some(color), Some(n)) = (pairs.next(), pairs.next()) {
            if let Ok(n @ 1..) = n.parse::<u8>() {
                groups.push(
                    (0..n)
                        .map(|i| format!("DATA/Comet/{color}{i:02}.gai"))
                        .collect(),
                );
            }
        }
        let counts = self
            .cfg
            .main
            .get("Data.SE.Anim.BGO_HS.Objects.CometCount")
            .and_then(|s| s.split_once(','))
            .and_then(|(a, b)| Some([a.trim().parse().ok()?, b.trim().parse().ok()?]))
            .unwrap_or([15, 30]);
        (!groups.is_empty()).then_some((groups, counts))
    }

    /// Образы глубокого космоса для номера фона `bg`: виды из `Data.StyleNebula.<NN>`,
    /// у каждого вида — образы `(вес, путь)` из `Data.SpaceImg.<вид>`. Виды без образов пропущены.
    pub fn nebulae(&self, bg: i32) -> Vec<Vec<(u32, String)>> {
        let Some(kinds) = self.cfg.main.get(&format!("Data.StyleNebula.{bg:02}")) else {
            return vec![];
        };
        let Some(table) = self.cfg.main.block("Data.SpaceImg") else {
            return vec![];
        };
        kinds
            .split(',')
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(|k| {
                table
                    .items_named(k)
                    .filter_map(|it| {
                        let (w, key) = it.value.as_param()?.split_once(',')?;
                        let p = mv_data::cfg::resolve_key(&self.cfg.cache, key.trim())?;
                        Some((w.trim().parse().unwrap_or(1), mv_data::cfg::to_vfs_path(&p)))
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|v| !v.is_empty())
            .collect()
    }

    /// Картинка описания графики (параметр `Image`): астероиды (`Asteroid.Blue12`), станции (`Ruins.RC`).
    pub fn image_path(&self, graph: &str) -> Option<String> {
        self.path(graph, "Image")
    }

    /// Статичная картинка станции `ImageI` (`Ruins/RC.GI` и т. п.) — при «Сокращенной» анимации кораблей.
    pub fn image_i_path(&self, graph: &str) -> Option<String> {
        self.path(graph, "ImageI")
    }

    /// Глубина объекта сцены — `PosZ` блока `Data.SE.<graph>`: имя из таблицы `ZPos` или число.
    pub fn depth(&self, graph: &str) -> Option<f32> {
        let s = self.param(graph, "PosZ")?.trim();
        let z = self.cfg.main.get(&format!("ZPos.{s}")).unwrap_or(s);
        z.trim().parse().ok()
    }

    /// Анимация эффекта `Effect.<name>` (`ShowStaticEffect`, телепорт, похищение): параметр `GAI` блока
    /// `Data.SE.Effect.<name>`.
    pub fn effect_path(&self, name: &str) -> Option<String> {
        self.path(&format!("Effect.{name}"), "GAI")
    }

    /// Свои картинки ухода и прихода станции телепортом: ключи
    /// CacheData `<картинка>To` и `<картинка>From` от ключа параметра `Image`. Обе есть — пути `[уход, приход]`.
    pub fn transition_paths(&self, graph: &str) -> Option<[String; 2]> {
        let r =
            mv_data::cfg::resolve_graphic_param(&self.cfg.main, &self.cfg.cache, graph, "Image")?;
        let path = |s: &str| {
            mv_data::cfg::resolve_key(&self.cfg.cache, &format!("{}{s}", r.key))
                .map(|p| mv_data::cfg::to_vfs_path(&p))
        };
        Some([path("To")?, path("From")?])
    }

    /// Предмет в космосе: картинка HD — параметр `2Image` блока `Data.SE.Item.<имя>`;
    /// если блок `first` есть в `Data.SE.Item`, берётся он, иначе `block`.
    pub fn item_image(&self, block: &str, first: Option<&str>) -> Option<String> {
        self.path(&format!("Item.{}", self.item_block(block, first)), "2Image")
    }

    /// Какой блок `Data.SE.Item` рисует предмет: `first`, если такой блок есть, иначе `block`.
    pub fn item_block(&self, block: &str, first: Option<&str>) -> String {
        let has = |n: &str| self.cfg.main.block(&format!("Data.SE.Item.{n}")).is_some();
        first.filter(|f| has(f)).unwrap_or(block).to_string()
    }

    /// Сколько шаблонов в блоке `Data.SpaceImg`.
    pub fn space_templates(&self) -> i32 {
        (self.cfg.main.block("Data.SpaceImg")).map_or(0, |b| b.items.len() as i32)
    }

    /// Файл сохранённого фонового образа по номеру шаблона из сейва.
    /// Показывается шаблон `номер mod число_записей` блока: сейв с другим набором модов рисуется всегда.
    pub fn space_image(&self, template: i32) -> Option<String> {
        let template = template.checked_rem_euclid(self.space_templates())?;
        mv_data::cfg::space_img_path(&self.cfg.main, &self.cfg.cache, template).map(|r| r.1)
    }

    /// Анимация звезды и её неподвижная картинка.
    pub fn star(&self, graph: &str) -> (Option<String>, Option<String>) {
        (self.path(graph, "Anim"), self.path(graph, "Image"))
    }

    /// Экран необитаемой планеты: фон `Bm.PlanetBG.<BG>` и карта
    /// поверхности `Bm.PUMaps.<последняя часть ключа Image>`.
    pub fn planet_screen(&self, graph: &str) -> (Option<String>, Option<String>) {
        let bg = self
            .param(graph, "BG")
            .map(|b| format!("Bm.PlanetBG.{}", b.trim()));
        let map = self.param(graph, "Image").and_then(|k| {
            k.trim()
                .rsplit('.')
                .next()
                .map(|n| format!("Bm.PUMaps.{n}"))
        });
        (bg, map)
    }

    /// Щиты планет звезды в миг построения экрана системы: до следующего построения набор не меняется, даже если
    /// начался бой или сменились цены. `now` — часы клиента, зерно выбора роликов.
    pub fn star_adverts(
        &self,
        planets: &[mv_proto::PlanetInfo],
        war: bool,
        now: u64,
    ) -> std::collections::HashMap<u32, PlanetScreen> {
        let set = |p: &mv_proto::PlanetInfo| {
            let kind = screen_kind(p.ring, p.draw_r())?;
            let a = self.planet_adverts(kind, p.owner, war, p.ad_goods)?;
            let seed = now as u32 ^ p.id.wrapping_mul(2_654_435_761);
            Some((p.id, PlanetScreen::new(a, seed)))
        };
        planets.iter().filter_map(set).collect()
    }

    /// Годные строки щита `kind` на планете владельца `owner`: условия — по первой записи строки; `goods` — товар
    /// щита от сервера, `war` — бой в звезде. Набор пуст — щита нет.
    pub fn planet_adverts(
        &self,
        kind: u8,
        owner: i32,
        war: bool,
        goods: Option<u8>,
    ) -> Option<Adverts> {
        const GOODS: [&str; 8] = [
            "Food",
            "Medicine",
            "Technics",
            "Luxury",
            "Minerals",
            "Alcohol",
            "Arms",
            "Narcotics",
        ];
        let race = ["Maloc", "Peleng", "People", "Fei", "Gaal"].get(owner as usize)?;
        let root = format!("Data.PlanetAdvt.{kind}");
        let data = &self.cfg.main;
        let xy = nums(data.get(&format!("{root}.Info.Pos"))?);
        let &[dx, dy] = xy.as_slice() else {
            return None;
        };
        let fits = |id: &str| {
            let attr = |name: &str| data.get(&format!("{root}.{id}.{name}")).map(str::trim);
            let war = match attr("War").and_then(|v| v.parse().ok()) {
                Some(-1) => !war,
                Some(1) => war,
                _ => true,
            };
            war && attr("Goods").is_none_or(|g| {
                goods.is_some_and(|k| {
                    GOODS
                        .get(usize::from(k))
                        .is_some_and(|n| n.eq_ignore_ascii_case(g))
                })
            }) && attr("Owner")
                .is_none_or(|s| s.split(',').any(|r| r.trim().eq_ignore_ascii_case(race)))
        };
        let picture = |id: &str| {
            mv_data::cfg::resolve_param(data, &self.cfg.cache, &format!("{root}.{id}.Image2"))
                .and_then(|r| r.vfs_path())
        };
        // Имя параметра — вес, значение — записи через запятую; действуют первые 24 строки.
        let rows: Vec<(u32, Vec<String>)> = data
            .block(&format!("{root}.List"))?
            .items
            .iter()
            .take(24)
            .filter_map(|row| {
                let ids: Vec<&str> = row.value.as_param()?.split(',').map(str::trim).collect();
                if !fits(ids.first()?) {
                    return None;
                }
                let clips: Vec<String> = ids.iter().filter_map(|id| picture(id)).collect();
                let weight = row.name.trim().parse().ok().filter(|w| *w > 0)?;
                (!clips.is_empty()).then_some((weight, clips))
            })
            .collect();
        (!rows.is_empty()).then_some(Adverts {
            offset: (dx, dy),
            rows,
        })
    }

    pub fn planet(&self, graph: &str) -> Option<PlanetGfx> {
        let surface = self.path(graph, "Image")?;
        let mut clouds = Vec::new();
        for i in 0..3 {
            let Some(v) = self.param(graph, &format!("Cloud{i}")) else {
                continue;
            };
            let Some((speed, key)) = v.split_once(',') else {
                continue;
            };
            if let Some(p) = mv_data::cfg::resolve_key(&self.cfg.cache, key.trim()) {
                clouds.push((
                    mv_media::planet::cloud_speed(i, speed),
                    mv_data::cfg::to_vfs_path(&p),
                ));
            }
        }
        let atm = self
            .param(graph, "AtmColor")
            .map(nums)
            .and_then(|v| (v.len() >= 3).then(|| [v[0] as u8, v[1] as u8, v[2] as u8]));
        let radius = self
            .param(graph, "Radius")
            .and_then(|r| r.trim().parse().ok())
            .unwrap_or(60);
        Some(PlanetGfx {
            surface,
            clouds,
            atm,
            radius,
        })
    }
}

/// Анимация корабля HD по имени картинки: сокращённая, потом полная. Пусто — корабля HD нет (станции), остаётся портрет.
/// Точное соответствие «корабль → файл» — поле `Image` конфигурации; здесь — по именам файлов.
pub fn ship_hai_paths(graph: &str) -> Vec<String> {
    let parts: Vec<&str> = graph.split('.').collect();
    let base = match parts.as_slice() {
        ["Ship", "Blazer" | "Keller" | "Terron", k] => {
            let n: String = k.chars().filter(char::is_ascii_digit).collect();
            format!("DATA/Ship/{}{n}", parts[1].to_lowercase())
        }
        ["Ship", race, "PirateClan"] => format!("DATA/Ship/{race}PC"),
        ["Ship", race, kind] => match RACE_KINDS.iter().find(|(k, _)| k == kind) {
            Some((_, l)) => format!("DATA/Ship/{race}{l}"),
            None => return vec![],
        },
        _ => return vec![],
    };
    vec![format!("{base}s.hai"), format!("{base}.hai")]
}

/// Картинка звезды.
pub fn star_paths(graph: &str) -> Vec<String> {
    let k = graph.trim_start_matches("Star.");
    let mut out = Vec::new();
    if k.chars().all(|c| c.is_ascii_digit()) {
        out.push(format!("DATA/Star/Star{k}.gi"));
    } else if k.eq_ignore_ascii_case("Terron") {
        out.push("DATA/Star/Terron.gi".into());
    } else if k.eq_ignore_ascii_case("TerronAfter") {
        out.push("DATA/Star/Terron_After.gi".into());
    } else {
        out.push(format!("DATA/Star/Star{k}.gi"));
    }
    out.push("DATA/Star/Star00.gi".into());
    out
}

/// Размер картинок планет HD (`PUMaps/NNx<размер>`): ближайший к диаметру.
pub fn planet_px(size: i32) -> i32 {
    let d = size * 2;
    *[120, 140, 160, 180, 200]
        .iter()
        .min_by_key(|s| (d - **s).abs())
        .unwrap_or(&160)
}

/// Карта поверхности планеты (`Planet.NNN`); соответствие `NNN` → номер карты в П0 — `NNN mod 49 + 1`.
pub fn planet_paths(graph: &str, size: i32) -> Vec<String> {
    let n: u32 = graph
        .chars()
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0);
    let px = planet_px(size);
    vec![
        format!("DATA/PUMaps/{:02}x{px}.jpg", n % 49 + 1),
        format!("DATA/PUMaps/01x{px}.jpg"),
    ]
}

/// Предел листа кадров, пикселей: больше — кадры уменьшаются вдвое (звезда 430×430×150 кадров).
const SHEET_PIXELS: u64 = 16_000_000;
/// Обычный предел для тяжёлых листов и анимаций с накоплением.
const SHEET_FRAMES: usize = 256;
/// Предел листа длинной анимации `.gai` (больше [`SHEET_FRAMES`] кадров), пикселей: станция ExpSSB — 220×220×600.
/// Видеокарте такой лист уходит отдельными кадрами (`gfx/atlas.rs`), а не целиком.
const LONG_PIXELS: u64 = 32_000_000;

/// Лист кадров анимации в одной текстуре: `cols` × `rows`, кадров `n`; родной холст кадра и описание хода анимации.
#[derive(Clone, Debug)]
pub struct Sheet {
    pub cols: u32,
    pub rows: u32,
    pub n: u32,
    /// Родной размер холста кадра, пикселей: на экране при масштабе 1 кадр занимает ровно столько (лист мог быть
    /// уменьшен, тогда кадр листа меньше холста).
    pub canvas: (u32, u32),
    /// Последовательность 0 из `.gai`: `(кадр, задержка мс)`; пусто — кадры по порядку с задержкой по умолчанию.
    pub seq: std::sync::Arc<Vec<(u32, u32)>>,
}

/// Начало шага последовательности `(кадр, пауза мс)`, который идёт через `t` мс от её начала (по кругу).
pub fn step_start(seq: &[(u32, u32)], t: u64) -> u64 {
    let period: u64 = seq.iter().map(|s| u64::from(s.1.max(1))).sum();
    let mut left = t % period.max(1);
    for &(_, ms) in seq {
        let ms = u64::from(ms.max(1));
        if left < ms {
            break;
        }
        left -= ms;
    }
    t - left
}

impl Sheet {
    /// Начало кадра, который показан через `t` мс хода (см. [`Sheet::frame_at`]).
    pub fn step_start(&self, t: u64, default_ms: u64) -> u64 {
        if self.seq.is_empty() {
            t - t % default_ms.max(1)
        } else {
            step_start(&self.seq, t)
        }
    }

    /// Прямоугольник кадра `f` в текстуре листа: `u0, v0, u1, v1`.
    pub fn uv(&self, f: u32) -> [f32; 4] {
        let f = f.min(self.n.saturating_sub(1));
        let (cw, ch) = (1.0 / self.cols as f32, 1.0 / self.rows as f32);
        let (u0, v0) = ((f % self.cols) as f32 * cw, (f / self.cols) as f32 * ch);
        [u0, v0, u0 + cw, v0 + ch]
    }

    /// Кадр через `t_ms` мс после начала хода анимации, начиная с позиции `start` в последовательности (по задержкам
    /// `.gai`; без них — по `default_ms` на кадр).
    pub fn frame_at(&self, start: u32, t_ms: u64, default_ms: u64) -> u32 {
        let n = u64::from(self.n.max(1));
        if self.seq.is_empty() {
            return ((u64::from(start) + t_ms / default_ms.max(1)) % n) as u32;
        }
        let len = self.seq.len() as u64;
        let k0 = (u64::from(start) % len) as usize;
        let before: u64 = self.seq[..k0].iter().map(|s| u64::from(s.1.max(1))).sum();
        let period: u64 = self.seq.iter().map(|s| u64::from(s.1.max(1))).sum();
        let mut t = (before + t_ms) % period.max(1);
        for &(f, ms) in self.seq.iter() {
            let ms = u64::from(ms.max(1));
            if t < ms {
                return f.min(self.n - 1);
            }
            t -= ms;
        }
        self.seq[0].0.min(self.n - 1)
    }

    /// Позиция в последовательности (с 0) через `t_ms` мс от позиции `start` — `CurFrame`; без
    /// последовательности — номер кадра.
    pub fn pos_at(&self, start: u32, t_ms: u64, default_ms: u64) -> u32 {
        if self.seq.is_empty() {
            let n = u64::from(self.n.max(1));
            return ((u64::from(start) + t_ms / default_ms.max(1)) % n) as u32;
        }
        let len = self.seq.len() as u64;
        let k0 = (u64::from(start) % len) as usize;
        let before: u64 = self.seq[..k0].iter().map(|s| u64::from(s.1.max(1))).sum();
        let period: u64 = self.seq.iter().map(|s| u64::from(s.1.max(1))).sum();
        let mut t = (before + t_ms) % period.max(1);
        for (i, &(_, ms)) in self.seq.iter().enumerate() {
            let ms = u64::from(ms.max(1));
            if t < ms {
                return i as u32;
            }
            t -= ms;
        }
        0
    }

    /// Число позиций анимации: длина последовательности, без неё — число кадров.
    pub fn positions(&self) -> u32 {
        if self.seq.is_empty() {
            self.n.max(1)
        } else {
            self.seq.len() as u32
        }
    }

    /// Длина круга анимации, мс: по задержкам `.gai`, без них — `default_ms` на кадр.
    pub fn period(&self, default_ms: u64) -> u64 {
        if self.seq.is_empty() {
            return u64::from(self.n.max(1)) * default_ms.max(1);
        }
        self.seq
            .iter()
            .map(|s| u64::from(s.1.max(1)))
            .sum::<u64>()
            .max(1)
    }

    /// Кадр анимации, проигрываемой один раз, через `t_ms` мс от начала (по задержкам `.gai`, без них — 50 мс на
    /// кадр); `None` — анимация кончилась.
    pub fn frame_once(&self, t_ms: u64) -> Option<u32> {
        if self.seq.is_empty() {
            let f = t_ms / 50;
            return (f < u64::from(self.n)).then_some(f as u32);
        }
        let mut t = t_ms;
        for &(f, ms) in self.seq.iter() {
            let ms = u64::from(ms.max(1));
            if t < ms {
                return Some(f.min(self.n.saturating_sub(1)));
            }
            t -= ms;
        }
        None
    }
}

/// Готовая загрузка: картинка и, для анимации, раскладка листа.
pub type Loaded = (String, Option<(Rgba, Option<Sheet>)>);

/// Загрузчик картинок в своём потоке: чтение из пакетов и декодирование не тормозят кадр.
/// Пути на `.hai` дают лист кадров, прочие — картинку.
pub struct Loader {
    tx: std::sync::mpsc::Sender<(String, Vec<String>)>,
    rx: std::sync::mpsc::Receiver<Loaded>,
}

/// Испорченный ресурс оставляет запрос без картинки. Работник возвращает ответ и берёт следующий файл.
fn decode_safely<T>(paths: &[String], decode: impl FnOnce() -> Option<T>) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(decode)).unwrap_or_else(|_| {
        eprintln!("Сбой при загрузке картинки {paths:?}");
        None
    })
}

pub(crate) fn load_any(vfs: &Vfs, paths: &[String]) -> Option<(Rgba, Option<Sheet>)> {
    decode_safely(paths, || decode_any(vfs, paths))
}

fn decode_any(vfs: &Vfs, paths: &[String]) -> Option<(Rgba, Option<Sheet>)> {
    // Карточка дыры: один GI со своим прямоугольником, без полей холста GAI.
    if let [tag, index, path] = paths
        && tag == "giframe"
    {
        let data = vfs.read(path).ok()?;
        let gai = mv_media::gai::Gai::parse(&data).ok()?;
        let (pic, _, _) = gai.frame(index.parse().ok()?).ok()??;
        return Some((pic, None));
    }
    // Большой фон под экран: `["cover", "WxH", ключ, путь]` (`forms::draw::cover_key`).
    if let [tag, size, key, path] = paths
        && tag == "cover"
    {
        return load_cover(vfs, size, key, path);
    }
    // Перестроенная под экран картинка: `["pack", "WxH", путь]` (`forms::draw::pack_key`).
    if let [tag, size, path] = paths
        && tag == "pack"
    {
        let (mut im, sheet) = decode_any(vfs, std::slice::from_ref(path))?;
        if sheet.is_none() && format!("{}x{}", im.w, im.h) != *size {
            mv_media::gi::repack(&mut im);
        }
        return Some((im, sheet));
    }
    // Анимация с накоплением: `["pbuf", путь .gai, путь стартовой картинки]` (`Res::pic`, ключ `pbuf:…`).
    if let [tag, gai, first] = paths
        && tag == "pbuf"
    {
        return pbuf_sheet(vfs, gai, first).map(|(im, s)| (im, Some(s)));
    }
    paths.iter().find_map(|p| {
        let d = vfs.read(p).ok()?;
        let lower = p.to_lowercase();
        cache::get(&lower, recoded(&lower, &d), &d, || {
            if lower.ends_with(".hai") {
                // Все кадры: состояния анимации берут и последние. Лист больше [`SHEET_PIXELS`] — кадры вдвое мельче.
                let hd = mv_media::hai::head(&d).ok()?;
                let frame = |i| mv_media::hai::frame(&d, &hd, i).ok();
                pack(hd.frames.max(1), (hd.w, hd.h), &frame, vec![], SHEET_PIXELS)
                    .map(|(im, s)| (im, Some(s)))
            } else if lower.ends_with(".gai") {
                let g = mv_media::gai::Gai::parse(&d).ok()?;
                gai_sheet(&g).map(|(im, s)| (im, Some(s)))
            } else {
                mv_media::decode_shown(p, &d).ok().map(|im| (im, None))
            }
        })
    })
}

/// Есть ли в картинке виды, которые раскрываются иначе, чем в прежних записях кэша: вид 0 без альфы и вид 4; у `.hai` — больше 128 кадров, прежний лист их обрезал, или лист больше [`SHEET_PIXELS`]. У них свой ключ кэша,
/// прочие записи остаются годными: 0 — разбор прежний, 1 — изменился, 2 — ещё раз: длинная `.gai`, лист которой прежде
/// обрывался на [`SHEET_FRAMES`] кадрах.
fn recoded(name: &str, d: &[u8]) -> u8 {
    if name.ends_with(".hai") {
        return u8::from(mv_media::hai::head(d).is_ok_and(|h| {
            h.frames > 128 || u64::from(h.frames) * u64::from(h.w) * u64::from(h.h) > SHEET_PIXELS
        }));
    }
    let changed =
        |h: &[u8]| mv_media::gi::plain565(h) || mv_media::gi::kind(h).is_some_and(|k| k.0 == 4);
    if name.ends_with(".gai") {
        mv_media::gai::Gai::parse(d).map_or(0, |g| {
            if long_gai(&g) {
                2
            } else {
                u8::from(!g.accumulate && g.any_frame(changed))
            }
        })
    } else {
        u8::from(changed(d))
    }
}

/// Анимация длиннее [`SHEET_FRAMES`], не помещающаяся в обычный лист.
fn long_gai(g: &mv_media::gai::Gai) -> bool {
    // У барьеров 320 независимых кадров. По длине листа выбирается кольцо, поэтому небольшой лист берём целиком, если он помещается.
    let count = g.frames();
    let side = (count as f64).sqrt().ceil() as u64;
    let fits = count <= 1024
        && side * u64::from(g.w.max(g.h)) <= 4096
        && side * side * u64::from(g.w) * u64::from(g.h) <= SHEET_PIXELS;
    count > SHEET_FRAMES && !fits
}

/// Фон под экран `WxH`: вырезка, растяжка и 565 ([`mv_media::cover`]), с прозрачностью — и
/// упаковка точек заново. Уже размером с экран, `PlanetBG` не больше 1024×768 или анимация — картинка как есть.
fn load_cover(vfs: &Vfs, size: &str, key: &str, path: &str) -> Option<(Rgba, Option<Sheet>)> {
    let (w, h) = size.split_once('x')?;
    let to: (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
    let plain = || load_any(vfs, &[path.to_string()]);
    if path.to_lowercase().ends_with(".gai") {
        return plain();
    }
    let im = mv_media::decode(path, &vfs.read(path).ok()?).ok()?;
    let small = key.starts_with("Bm.PlanetBG.") && im.w <= 1024 && im.h <= 768;
    if small || (im.w, im.h) == to {
        return plain();
    }
    let bottom = key.contains("BKbg");
    mv_media::cover::cover(&im, to, bottom)
        .or_else(|| mv_media::cover::cover_alpha(&im, to, bottom))
        .map(|out| (out, None))
}

/// Кадры GAI на своём холсте в один лист (последовательность 0) — все, до [`FRAMES_MAX`]; у длинной анимации предел листа
/// больше ([`LONG_PIXELS`]).
fn gai_sheet(g: &mv_media::gai::Gai) -> Option<(Rgba, Sheet)> {
    let n = g.frames().clamp(1, FRAMES_MAX as usize) as u32;
    let limit = if long_gai(g) {
        LONG_PIXELS
    } else {
        SHEET_PIXELS
    };
    let seq: Vec<(u32, u32)> = g
        .seqs
        .first()
        .map(|s| s.iter().copied().filter(|&(f, _)| f < n).collect())
        .unwrap_or_default();
    let frame = |i: u32| g.shown_frame(i as usize).ok();
    pack(n, (g.w, g.h), &frame, seq, limit)
}

/// Анимация с накоплением: буфер размером со стартовую картинку; на
/// кадре 0 — копия стартовой картинки, затем по порядку последовательности 0 на неё накладываются кадры `.gai` (их
/// место — от рамки стартовой картинки). Лист — уже накопленные кадры в порядке последовательности.
fn pbuf_sheet(vfs: &Vfs, gai_path: &str, first_path: &str) -> Option<(Rgba, Sheet)> {
    let gd = vfs.read(gai_path).ok()?;
    let g = mv_media::gai::Gai::parse(&gd).ok()?;
    let fd = vfs.read(first_path).ok()?;
    let start = mv_media::decode(first_path, &fd).ok()?;
    let (sl, st) = mv_media::gi::frame(&fd).map_or((g.l, g.t), |r| (r.0, r.1));
    let (ox, oy) = (g.l - sl, g.t - st);
    let order: Vec<(u32, u32)> = g
        .seqs
        .first()
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| (0..g.frames() as u32).map(|f| (f, 50)).collect())
        .into_iter()
        .take(pbuf_frames(start.w, start.h))
        .collect();
    let mut buf = start.clone();
    let mut frames = Vec::with_capacity(order.len());
    for &(f, _) in &order {
        if f == 0 {
            buf = start.clone();
        }
        // Обычные кадры заменяют точки, разностные (вид 5) правят накопленное.
        let _ = g.overlay_frame(f as usize, &mut buf, i64::from(ox), i64::from(oy));
        frames.push(buf.clone());
    }
    let seq = order
        .iter()
        .enumerate()
        .map(|(k, &(_, ms))| (k as u32, ms))
        .collect();
    let n = frames.len().max(1) as u32;
    pack(
        n,
        (start.w, start.h),
        &|i| frames.get(i as usize).cloned(),
        seq,
        SHEET_PIXELS,
    )
}

/// Сколько накопленных кадров брать в лист: столько, чтобы он влез в [`SHEET_PIXELS`] без уменьшения (портрет 394×634 —
/// 64 кадра). Это запасной путь `Res::pic` с ключом `pbuf:`: элементы форм рисуют анимации с накоплением живым буфером
/// по всей последовательности (`Res::pbuf_pic`, `forms::draw`), так что круг портретов правителей и станций — полный.
fn pbuf_frames(w: u32, h: u32) -> usize {
    let one = u64::from(w.max(1)) * u64::from(h.max(1));
    ((SHEET_PIXELS / one) as usize).clamp(1, SHEET_FRAMES)
}

/// Кадры `frame(0…n)` размером `w × h` в один лист. Лист в родном размере, пока он умещается в `limit` пикселей, иначе
/// кадры уменьшаются вдвое (среднее по квадрату) столько раз, сколько нужно.
fn pack(
    n: u32,
    (w, h): (u32, u32),
    frame: &dyn Fn(u32) -> Option<Rgba>,
    seq: Vec<(u32, u32)>,
    limit: u64,
) -> Option<(Rgba, Sheet)> {
    if w == 0 || h == 0 {
        return None;
    }
    let mut down = 1;
    while u64::from(n) * u64::from(w / down) * u64::from(h / down) > limit {
        down *= 2;
    }
    let (fw, fh) = (w / down, h / down);
    if fw == 0 || fh == 0 {
        return None;
    }
    let cols = (f64::from(n)).sqrt().ceil() as u32;
    let rows = n.div_ceil(cols);
    let mut out = Rgba::new(cols * fw, rows * fh);
    for i in 0..n {
        let f = frame(i)?;
        let (ox, oy) = ((i % cols) * fw, (i / cols) * fh);
        if down == 1 {
            for y in 0..fh {
                let src = &f.px[(y * fw * 4) as usize..((y + 1) * fw * 4) as usize];
                let dst = (((oy + y) * out.w + ox) * 4) as usize;
                out.px[dst..dst + src.len()].copy_from_slice(src);
            }
            continue;
        }
        for y in 0..fh {
            for x in 0..fw {
                let mut acc = [0u32; 4];
                for dy in 0..down {
                    for dx in 0..down {
                        let c = f.get(x * down + dx, y * down + dy);
                        // Цвет — с весом альфы, чтобы прозрачный край не темнил.
                        for k in 0..3 {
                            acc[k] += u32::from(c[k]) * u32::from(c[3]);
                        }
                        acc[3] += u32::from(c[3]);
                    }
                }
                let a = acc[3];
                let px = match (
                    acc[0].checked_div(a),
                    acc[1].checked_div(a),
                    acc[2].checked_div(a),
                ) {
                    (Some(r), Some(g), Some(b)) => {
                        [r as u8, g as u8, b as u8, (a / (down * down)) as u8]
                    }
                    _ => [0, 0, 0, 0],
                };
                out.put(i64::from(ox + x), i64::from(oy + y), px);
            }
        }
    }
    Some((
        out,
        Sheet {
            cols,
            rows,
            n,
            canvas: (w, h),
            seq: std::sync::Arc::new(seq),
        },
    ))
}

/// Анимация звезды.
pub fn star_gai_paths(graph: &str) -> Vec<String> {
    let k = graph.trim_start_matches("Star.");
    if k.eq_ignore_ascii_case("Terron") {
        vec!["DATA/Star/Terron.gai".into()]
    } else if k.eq_ignore_ascii_case("TerronAfter") {
        vec!["DATA/Star/Terron_After.gai".into()]
    } else {
        vec![format!("DATA/Star/Star{k}.gai")]
    }
}

impl Loader {
    pub fn start(vfs: Vfs) -> Self {
        Self::start_with(vfs, load_any)
    }

    fn start_with(
        vfs: Vfs,
        decode: impl Fn(&Vfs, &[String]) -> Option<(Rgba, Option<Sheet>)> + Clone + Send + 'static,
    ) -> Self {
        let (tx, req) = std::sync::mpsc::channel::<(String, Vec<String>)>();
        let (res, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // Один поток читает очередь и объединяет близкие диапазоны пакета.
            // Работники делят индекс и отображения, распаковывают независимо.
            let (jobs, work) = std::sync::mpsc::sync_channel::<(String, Vec<String>)>(16);
            let work = std::sync::Arc::new(std::sync::Mutex::new(work));
            let threads = std::thread::available_parallelism()
                .map_or(2, usize::from)
                .clamp(2, 4);
            for _ in 0..threads {
                let (vfs, work, res, decode) =
                    (vfs.clone(), work.clone(), res.clone(), decode.clone());
                std::thread::spawn(move || {
                    loop {
                        let msg = work.lock().unwrap().recv();
                        let Ok((key, paths)) = msg else { return };
                        let art = decode(&vfs, &paths);
                        if res.send((key, art)).is_err() {
                            return;
                        }
                    }
                });
            }
            // Если окно закрылось, последний декодер освободит приёмник.
            // Иначе диспетчер мог бы навсегда остаться в jobs.send на полной очереди.
            drop(work);
            while let Ok(first) = req.recv() {
                let mut batch = std::iter::once(first)
                    .chain(req.try_iter().take(127))
                    .map(|job| {
                        let location = job.1.iter().find_map(|p| vfs.entry(p));
                        (location, job)
                    })
                    .collect::<Vec<_>>();
                batch.sort_by_key(|(at, _)| at.map(|(p, e)| (p.path(), e.offset)));
                #[cfg(windows)]
                if batch.len() > 1 {
                    let mut ranges: Vec<(&mv_data::Pkg, usize, usize)> = Vec::new();
                    for &(at, _) in &batch {
                        if let Some((p, e)) = at {
                            let start = e.offset as usize;
                            let end = start.saturating_add(e.packed as usize).saturating_add(4);
                            if let Some((prev, lo, hi)) = ranges.last_mut()
                                && std::ptr::eq(*prev, p)
                                && start <= hi.saturating_add(64 * 1024)
                                && end.saturating_sub(*lo) <= 4 * 1024 * 1024
                            {
                                *hi = (*hi).max(end);
                            } else {
                                ranges.push((p, start, end))
                            }
                        }
                    }
                    for (p, lo, hi) in ranges {
                        p.prefetch(lo, hi)
                    }
                }
                for (_, job) in batch {
                    if jobs.send(job).is_err() {
                        return;
                    }
                }
            }
        });
        Self { tx, rx }
    }

    pub fn request(&self, key: String, paths: Vec<String>) {
        let _ = self.tx.send((key, paths));
    }

    /// Готовые картинки.
    pub fn ready(&self) -> Vec<Loaded> {
        self.rx.try_iter().collect()
    }
}
