//! Планеты HD в клиенте: сборка картинки планеты в своём потоке.
//!
//! Планета HD — не спрайт: её круг закрашивается заново при повороте карты и при смене угла света, когда
//! планета идёт по орбите. Поток держит загруженные карты планет и по заказу «смещение, угол» отдаёт картинку;
//! окно обновляет ею текстуру планеты. Кольца сводятся с диском в ту же картинку: дальняя часть под планетой,
//! ближняя — поверх; вместе с картинкой приходит положение центра планеты в ней.
//!
//! Какая карта у планеты (`Planet.NNN` → `Planet2/<D>/<имя>.psd`, облака, цвет атмосферы), задаёт конфигурация игры; без неё — выбор по номеру среди карт нужного размера.

use mv_data::Vfs;
use mv_media::Rgba;
use mv_media::planet::{self, PlanetAssets, Rings};
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Загруженная планета: карты, цвет атмосферы, кольца.
type Loaded = Option<(PlanetAssets, Option<[u8; 3]>, Option<Rings>)>;

/// Готовая картинка планеты и положение центра диска в ней (пиксели от левого верхнего угла).
pub struct Ready {
    pub key: String,
    pub im: Rgba,
    pub center: (i32, i32),
}

/// Что нужно знать о планете, чтобы её загрузить.
#[derive(Clone, Debug)]
pub struct PlanetSpec {
    pub graph: String,
    /// Радиус картинки (60..100).
    pub radius: i32,
    /// По конфигурации игры (`assets::GfxDb::planet`): карта поверхности, облака, цвет атмосферы. Нет — выбор по номеру.
    pub surface: Option<String>,
    pub clouds: Vec<String>,
    pub fallback_clouds: bool,
    pub atm: Option<[u8; 3]>,
    /// Вид колец из данных планеты (0 — нет).
    pub ring: i32,
}

enum Req {
    Forget(String),
    Load {
        key: String,
        spec: PlanetSpec,
    },
    Render {
        key: String,
        offset: i32,
        clouds: Vec<i32>,
        angle: u8,
    },
}

pub struct Renderer {
    tx: mpsc::Sender<Req>,
    rx: mpsc::Receiver<Ready>,
    /// Ключи, чьи части не собрались (нет файлов, карта не того размера) — рисуется старая картинка.
    failed: mpsc::Receiver<String>,
}

/// Номер из имени `Planet.NNN`.
fn graph_no(graph: &str) -> u32 {
    graph
        .chars()
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

/// Карта поверхности и облако для планеты — выбор по номеру среди файлов размера `d` (до разбора конфигурации).
fn pick(vfs: &Vfs, graph: &str, d: u32) -> Option<(String, Vec<String>)> {
    let mut maps: Vec<String> = vfs
        .list(&format!("DATA/Planet2/{d}/"))
        .filter(|p| p.to_lowercase().ends_with(".psd") && !p.to_lowercase().contains("/cloud/"))
        .map(str::to_string)
        .collect();
    maps.sort();
    let mut clouds: Vec<String> = vfs
        .list(&format!("DATA/Planet2/{d}/cloud/"))
        .filter(|p| p.to_lowercase().ends_with(".psd"))
        .map(str::to_string)
        .collect();
    clouds.sort();
    if maps.is_empty() {
        return None;
    }
    let n = graph_no(graph) as usize;
    let surface = maps[n % maps.len()].clone();
    let cloud = if clouds.is_empty() {
        vec![]
    } else {
        vec![clouds[(n * 7 + 3) % clouds.len()].clone()]
    };
    Some((surface, cloud))
}

/// Ближайший размер карт HD к диаметру `2R`.
pub fn hd_diameter(radius: i32) -> u32 {
    let d = (radius * 2).max(0) as u32;
    *[120u32, 140, 160, 180, 200]
        .iter()
        .min_by_key(|s| (i64::from(d) - i64::from(**s)).abs())
        .unwrap_or(&160)
}

fn load(vfs: &Vfs, spec: &PlanetSpec) -> Loaded {
    if spec.graph.starts_with("Sputnik.") {
        let d = spec.radius.clamp(10, 60) as u32;
        let path = spec.surface.as_deref()?;
        let mask = mv_media::decode(
            "png",
            &vfs.read(&format!("DATA/Planet/Mask{d:03}.png")).ok()?,
        )
        .ok()?;
        let light = planet::Gray::decode(&vfs.read("DATA/Planet/Light094.png").ok()?).ok()?;
        let surface = mv_media::psd::decode(&vfs.read(path).ok()?).ok()?;
        if mask.w != d || mask.h != d || surface.w < 128 || surface.h < d {
            return None;
        }
        let a = PlanetAssets {
            diameter: d,
            sphere: planet::Sphere::from_mask(&mask, 128),
            light,
            surface: planet::MapLayer::new(surface),
            clouds: vec![],
            atmosphere: None,
        };
        return Some((a, None, None));
    }
    let d = hd_diameter(spec.radius);
    let (surface, clouds) = match &spec.surface {
        Some(s) => (s.clone(), spec.clouds.clone()),
        None => {
            let (path, clouds) = pick(vfs, &spec.graph, d)?;
            (path, if spec.fallback_clouds { clouds } else { vec![] })
        }
    };
    let cs: Vec<&str> = clouds.iter().map(String::as_str).collect();
    let a = planet::load(vfs, &surface, &cs, d).ok()?;
    let atm = spec.atm;
    let rings = match u32::try_from(spec.ring) {
        Ok(k) if k > 0 => planet::load_rings(vfs, k, spec.radius.max(0) as u32)
            .ok()
            .flatten(),
        _ => None,
    };
    Some((a, atm, rings))
}

/// Сколько держать карты планеты, которую не заказывают.
const KEEP_MAPS: Duration = Duration::from_secs(120);

impl Renderer {
    pub fn start(vfs: Vfs) -> Self {
        let (tx, req) = mpsc::channel::<Req>();
        let (res, rx) = mpsc::channel();
        let (fail, failed) = mpsc::channel();
        std::thread::spawn(move || {
            // Карты планет, которых давно не заказывали (прежние звёзды), уходят, а понадобятся — грузятся снова по
            // описанию.
            let mut assets: HashMap<String, (Loaded, Instant)> = HashMap::new();
            let mut specs: HashMap<String, PlanetSpec> = HashMap::new();
            while let Ok(r) = req.recv() {
                // Из очереди заказов на отрисовку одной планеты берётся последний — устаревшие пропускаются.
                let mut batch = vec![r];
                batch.extend(req.try_iter());
                let mut last: HashMap<String, (i32, Vec<i32>, u8)> = HashMap::new();
                for r in batch {
                    match r {
                        Req::Forget(key) => {
                            last.remove(&key);
                            assets.remove(&key);
                            specs.remove(&key);
                        }
                        Req::Load { key, spec } => {
                            let l = load(&vfs, &spec);
                            if l.is_none() && fail.send(key.clone()).is_err() {
                                return;
                            }
                            specs.insert(key.clone(), spec);
                            assets.insert(key, (l, Instant::now()));
                        }
                        Req::Render {
                            key,
                            offset,
                            clouds,
                            angle,
                        } => {
                            last.insert(key, (offset, clouds, angle));
                        }
                    }
                }
                for (key, (offset, clouds, angle)) in last {
                    if !assets.contains_key(&key)
                        && let Some(spec) = specs.get(&key)
                    {
                        assets.insert(key.clone(), (load(&vfs, spec), Instant::now()));
                    }
                    let Some((l, used)) = assets.get_mut(&key) else {
                        continue;
                    };
                    *used = Instant::now();
                    if let Some((a, atm, rings)) = l {
                        let disk = planet::render(a, offset, &clouds, angle, *atm);
                        let (im, cx, cy) = match rings {
                            Some(r) => planet::compose(&disk, Some(r)),
                            None => {
                                let c = ((disk.w / 2) as i32, (disk.h / 2) as i32);
                                (disk, c.0, c.1)
                            }
                        };
                        if res
                            .send(Ready {
                                key,
                                im,
                                center: (cx, cy),
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                }
                assets.retain(|_, (l, used)| l.is_none() || used.elapsed() < KEEP_MAPS);
            }
        });
        Self { tx, rx, failed }
    }

    pub fn forget(&self, key: String) {
        let _ = self.tx.send(Req::Forget(key));
    }

    pub fn load(&self, key: &str, spec: PlanetSpec) {
        let _ = self.tx.send(Req::Load {
            key: key.to_string(),
            spec,
        });
    }

    pub fn render(&self, key: &str, offset: i32, clouds: Vec<i32>, angle: u8) {
        let _ = self.tx.send(Req::Render {
            key: key.to_string(),
            offset,
            clouds,
            angle,
        });
    }

    pub fn ready(&self) -> Vec<Ready> {
        self.rx.try_iter().collect()
    }

    /// Ключи, чьи части не собрались, — с прошлого вызова.
    pub fn failed(&self) -> Vec<String> {
        self.failed.try_iter().collect()
    }
}
