//! Заготовка спутника для окна звезды на карте.

use std::sync::mpsc;

use mv_data::Vfs;
use mv_media::Rgba;
use mv_media::planet::{self, Gray, MapLayer, PlanetAssets, Sphere};
use mv_media::psd::{self, Psd};

const DIAMETER: u32 = 50;
const MAP_WIDTH: u32 = 128;
const PADDING: u32 = 2;

pub(super) struct StarCards {
    tx: mpsc::Sender<(String, String, String, String)>,
    rx: mpsc::Receiver<(String, Option<Rgba>)>,
}

impl StarCards {
    pub(super) fn start(vfs: Vfs) -> Self {
        let (tx, req) = mpsc::channel::<(String, String, String, String)>();
        let (ready, rx) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok((key, path, mask, light)) = req.recv() {
                let image = load(&vfs, &path, &mask, &light);
                if ready.send((key, image)).is_err() {
                    break;
                }
            }
        });
        Self { tx, rx }
    }

    pub(super) fn request(&self, key: String, surface: String, mask: String, light: String) {
        let _ = self.tx.send((key, surface, mask, light));
    }

    pub(super) fn ready(&self) -> impl Iterator<Item = (String, Option<Rgba>)> + '_ {
        self.rx.try_iter()
    }
}

fn load(vfs: &Vfs, surface: &str, mask: &str, light: &str) -> Option<Rgba> {
    let mask = mv_media::decode("png", &vfs.read(mask).ok()?).ok()?;
    let light = Gray::decode(&vfs.read(light).ok()?).ok()?;
    let surface = psd::decode(&vfs.read(surface).ok()?).ok()?;
    if (mask.w, mask.h) != (DIAMETER, DIAMETER) || surface.w < MAP_WIDTH || surface.h < DIAMETER {
        return None;
    }
    Some(render(&mask, light, surface))
}

fn render(mask: &Rgba, light: Gray, surface: Psd) -> Rgba {
    let assets = PlanetAssets {
        diameter: DIAMETER,
        sphere: Sphere::from_mask(mask, MAP_WIDTH),
        light,
        surface: MapLayer::new(surface),
        clouds: vec![],
        atmosphere: None,
    };
    let globe = planet::render(&assets, 0, &[], 224, None);
    let mut thumbnail = Rgba::new(DIAMETER + 2 * PADDING, DIAMETER + 2 * PADDING);
    // Шар в заготовке — с пикселя (3, 3).
    let (row_bytes, shift) = (DIAMETER as usize * 4, planet::DISK_SHIFT as usize);
    for y in 0..DIAMETER as usize {
        let src = ((y + shift) * globe.w as usize + shift) * 4;
        let at = PADDING as usize + shift;
        let dst = ((y + at) * thumbnail.w as usize + at) * 4;
        thumbnail.px[dst..dst + row_bytes].copy_from_slice(&globe.px[src..src + row_bytes]);
    }
    thumbnail
}
