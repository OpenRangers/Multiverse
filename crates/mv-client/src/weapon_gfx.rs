//! Данные показа боя из конфигурации игры: палитры и анимации выстрелов,
//! звуки, наборы вспышек попадания, картинки взрывов. Всё — из `CFG\Main.dat` и `CacheData.dat` копии игрока.

use crate::assets::GfxDb;
use mv_data::cfg::{parse_res_ref, resolve_key, resolve_param};
use mv_data::sav::by_digits;

/// Вид блока выстрела `Data.SE.Weapon.<блок>` с палитрой `p`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeaponLook {
    /// `Color0…N` палитры: R, G, B 0…1.
    pub colors: Vec<[f32; 3]>,
    /// Радиус волны RadialEffect в единицах системы.
    pub radius: Option<f32>,
    /// Анимация палитры (`GAI`), путь в пакетах.
    pub gai: Option<String>,
    /// Кадров в ней; 0 — нет её или не читали.
    pub frames: u32,
    /// Звук выстрела и взрыва (`SoundShot`, `SoundExpl`; палитра заменяет блок), путь в пакетах.
    pub shot: Option<String>,
    pub expl: Option<String>,
}

/// Запись набора вспышки: картинка у цели (`D`) или у источника (`S`) и её движение.
#[derive(Clone, Debug, PartialEq)]
pub struct HitEntry {
    pub at_source: bool,
    pub path: String,
    /// Направление сдвига, градусы: 0 — вверх, по часовой.
    pub angle: f32,
    pub start: f32,
    pub speed: f32,
    pub accel: f32,
    /// Сколько тиков запись ждёт скрытой.
    pub skip: u32,
    pub life: Option<u32>,
}

/// Набор вспышки `Data.Weapon.<v>`: начинается, когда у снаряда осталось не больше `left` тиков.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HitSet {
    pub left: u32,
    /// `AnimTakt`: жизнь записи без `LifeTime` — столько тиков на кадр картинки.
    pub takt: u32,
    pub entries: Vec<HitEntry>,
}

/// Число данных: дробные — по цифрам, у целых итог тот же.
fn num(s: Option<&str>) -> Option<f32> {
    s.map(|s| by_digits(s) as f32)
}

fn rgb(s: &str) -> Option<[f32; 3]> {
    let v: Vec<f32> = s.split(',').map(|x| by_digits(x) as f32).collect();
    (v.len() >= 3).then(|| [v[0], v[1], v[2]])
}

impl GfxDb {
    /// Путь в пакетах параметра со ссылкой на ресурс.
    fn res(&self, param: &str) -> Option<String> {
        resolve_param(&self.cfg.main, &self.cfg.cache, param).and_then(|r| r.vfs_path())
    }

    /// Путь в пакетах по ключу CacheData (`Bm.Weapon.Expl0`).
    pub fn key_path(&self, key: &str) -> Option<String> {
        resolve_key(&self.cfg.cache, key)
    }

    /// Вид блока `block` (`0`…`17`, `Nine`, `NoGraph`) с палитрой `pal`; палитры с таким номером нет — 0.
    pub fn weapon_look(&self, block: &str, pal: u16) -> WeaponLook {
        let base = format!("Data.SE.Weapon.{block}");
        let has = |p: u16| {
            self.cfg
                .main
                .block(&format!("{base}.Palettes.{p}"))
                .is_some()
        };
        let p = if has(pal) { pal } else { 0 };
        let pb = format!("{base}.Palettes.{p}");
        let colors = (0..32)
            .map_while(|i| self.cfg.main.get(&format!("{pb}.Color{i}")))
            .filter_map(rgb)
            .collect();
        let sound = |name: &str| {
            self.res(&format!("{pb}.{name}"))
                .or_else(|| self.res(&format!("{base}.{name}")))
        };
        WeaponLook {
            colors,
            radius: num(self.cfg.main.get(&format!("{pb}.Radius")))
                .filter(|r| r.is_finite() && *r > 0.),
            gai: self.res(&format!("{pb}.GAI")),
            frames: 0,
            shot: sound("SoundShot"),
            expl: sound("SoundExpl"),
        }
    }

    /// Наборы вспышек `Data.Weapon.1…HitCount`; набора нет — пустой на его месте.
    pub fn hit_sets(&self) -> Vec<HitSet> {
        let count = num(self.cfg.main.get("Data.Weapon.HitCount")).map_or(5, |v| v as u32);
        (1..=count.min(16))
            .map(|v| self.hit_set(&format!("Data.Weapon.{v}")))
            .collect()
    }

    fn hit_set(&self, path: &str) -> HitSet {
        let Some(b) = self.cfg.main.block(path) else {
            return HitSet::default();
        };
        let left = num(b.get("LeftTime")).map_or(30, |v| v as u32);
        let entries = b
            .blocks()
            .filter_map(|(name, e)| {
                let at_source = match name.chars().next() {
                    Some('S') => true,
                    Some('D') => false,
                    _ => return None,
                };
                let key = parse_res_ref(e.get("Image")?).key;
                Some(HitEntry {
                    at_source,
                    path: self.key_path(key)?,
                    angle: num(e.get("Angle")).unwrap_or(0.0),
                    start: num(e.get("StartPos")).unwrap_or(0.0),
                    speed: num(e.get("Speed")).unwrap_or(0.0),
                    accel: num(e.get("Accel")).unwrap_or(0.0),
                    skip: num(e.get("SkipTime")).map_or(0, |v| v.max(0.0) as u32),
                    life: num(e.get("LifeTime")).map(|v| v.max(0.0) as u32),
                })
            })
            .collect();
        let takt = num(b.get("AnimTakt")).map_or(1, |v| v.max(1.0) as u32);
        HitSet {
            left,
            takt,
            entries,
        }
    }
}
