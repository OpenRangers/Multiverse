//! Данные установки для генератора: из уже разобранных `Main.dat` и `Lang.dat`, файлов
//! генератор не читает. Порядок списков — порядок блоков в файле: от него зависят тяги (вид звезды, шаблон планеты,
//! имена).

use mv_data::cfg::BlockPar;

/// Вид звезды `Data.Star.<имя>` (`Main.dat`).
#[derive(Clone, Debug, Default)]
pub struct StarKind {
    pub name: String,
    pub priority: i32,
    /// `Radius` — он же «радиус системы».
    pub radius: i32,
    pub safe_radius: i32,
    pub damage_radius: i32,
    pub graph: String,
}

/// Шаблон планеты `Data.SE.Planet.<номер>` (`Main.dat`).
#[derive(Clone, Debug, Default)]
pub struct PlanetTemplate {
    pub name: String,
    /// `Style = a, b` (у планет Солнца — `1, k+1`).
    pub style: Option<(i32, i32)>,
    pub radius: i32,
    /// Клетки поверхности: вода, суша, горы (`Space`).
    pub space: [i32; 3],
    /// Шаблон разрешает текстовый квест.
    pub quest: bool,
}

/// Дерево конфига для мира.
pub fn cfg_tree(b: &mv_data::cfg::BlockPar) -> mv_world::cfgtree::CfgTree {
    use mv_data::cfg::Value;
    use mv_world::cfgtree::{CfgNode, CfgTree};
    // Порядок добавления, если он другой, — последней записью ([`CfgNode::Added`]).
    let added = Some(b.added()).filter(|v| !v.is_empty());
    CfgTree {
        items: b
            .items
            .iter()
            .map(|it| {
                let v = match &it.value {
                    Value::Param(s) => CfgNode::Param(s.clone()),
                    Value::Block(sub) => CfgNode::Block(cfg_tree(sub)),
                };
                (it.name.clone(), v)
            })
            .chain(added.map(|v| (String::new(), CfgNode::Added(v))))
            .collect(),
    }
}

/// Всё, что генератор берёт из установки.
#[derive(Clone, Debug, Default)]
pub struct Data {
    pub generation: mv_world::balance::Generation,
    pub treasures: mv_world::loot::TreasurePool,
    pub economy: mv_world::balance::Economy,
    /// Имена звёзд `Star` (`Lang.dat`) по порядку, часть до первой запятой.
    pub star_names: Vec<String>,
    /// Имя звезды Террона после создания босса — `Star.Terron`.
    pub terron_name: Option<String>,
    pub star_kinds: Vec<StarKind>,
    /// `StyleStar.<фон>` — строка видов звёзд фона.
    pub style_star: Vec<(u8, String)>,
    /// `StyleAsteroid.<фон>` — пары «цвет, число вариантов».
    pub style_asteroid: Vec<(u8, Vec<(String, i32)>)>,
    pub planet_templates: Vec<PlanetTemplate>,
    /// Списки `PlanetName.<раздел>` (`Maloc` … `Gaal`, `None`, `Solar`, `PirateClan`) по порядку.
    pub planet_names: Vec<(String, Vec<String>)>,
    /// Имена блоков `Data.SE.Sputnik` по порядку: вид спутника `I[0, 21]` — номер в этом списке.
    pub sputniks: Vec<String>,
}

/// Параметры блока по порядку перебора игры: (имя, значение).
fn params(b: &BlockPar) -> impl Iterator<Item = (&str, &str)> {
    b.params()
}

/// Вложенные блоки по порядку перебора игры: (имя, блок).
fn blocks(b: &BlockPar) -> impl Iterator<Item = (&str, &BlockPar)> {
    b.blocks()
}

/// Дробное по цифрам, целая часть.
fn real(b: &BlockPar, key: &str) -> i32 {
    b.get(key).map_or(0, |v| mv_data::sav::by_digits(v) as i32)
}

fn unsigned_digits(s: &str) -> i32 {
    s.bytes().filter(u8::is_ascii_digit).fold(0i32, |n, d| {
        n.wrapping_mul(10).wrapping_add(i32::from(d - b'0'))
    })
}

fn num(b: &BlockPar, key: &str) -> i32 {
    b.get(key)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .map_or(0, |v| v as i32)
}

fn ints(s: &str) -> Vec<i32> {
    if s.is_empty() {
        return Vec::new();
    }
    s.split(',').map(unsigned_digits).collect()
}

impl Data {
    /// Из разобранных `Main.dat` и `Lang.dat` установки (с модами — как их видит игра).
    pub fn from_cfg(main: &BlockPar, lang: &BlockPar) -> Self {
        let star_names = lang
            .block("Star")
            .map(|b| {
                params(b)
                    .map(|(_, v)| v.split(',').next().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default();
        let terron_name = lang
            .block("Star")
            .and_then(|b| b.get("Terron"))
            .map(|v| v.split(',').next().unwrap_or("").to_string());
        let star_kinds = main
            .block("Data.Star")
            .map(|b| {
                blocks(b)
                    .map(|(name, k)| StarKind {
                        name: name.to_string(),
                        priority: k.get("Priority").map_or(0, unsigned_digits),
                        radius: num(k, "Radius"),
                        safe_radius: real(k, "SafeRadius"),
                        damage_radius: real(k, "DamageRadius"),
                        graph: k.get("SEGraph").unwrap_or("").to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let style_star = main
            .block("Data.StyleStar")
            .map(|b| {
                params(b)
                    .filter_map(|(n, v)| n.parse::<u8>().ok().map(|n| (n, v.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        let style_asteroid = main
            .block("Data.StyleAsteroid")
            .map(|b| {
                params(b)
                    .filter_map(|(n, v)| {
                        let parts: Vec<&str> = v.split(',').map(str::trim).collect();
                        let pairs = parts
                            .chunks(2)
                            .filter_map(|c| match c {
                                [col, k] => k.parse::<i32>().ok().map(|k| (col.to_string(), k)),
                                _ => None,
                            })
                            .collect();
                        n.parse::<u8>().ok().map(|n| (n, pairs))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let planet_templates = main
            .block("Data.SE.Planet")
            .map(|b| {
                blocks(b)
                    .map(|(name, t)| {
                        let space = ints(t.get("Space").unwrap_or(""));
                        PlanetTemplate {
                            name: name.to_string(),
                            style: t.get("Style").map(ints).and_then(|v| match v[..] {
                                [a, b, ..] => Some((a, b)),
                                [a] => Some((a, 0)),
                                _ => None,
                            }),
                            radius: num(t, "Radius"),
                            quest: num(t, "Quest") == 1,
                            space: [
                                space.first().copied().unwrap_or(0),
                                space.get(1).copied().unwrap_or(0),
                                space.get(2).copied().unwrap_or(0),
                            ],
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let planet_names = lang
            .block("PlanetName")
            .map(|b| {
                blocks(b)
                    .map(|(name, l)| {
                        (
                            name.to_string(),
                            params(l).map(|(_, v)| v.to_string()).collect(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let sputniks = main
            .block("Data.SE.Sputnik")
            .map(|b| blocks(b).map(|(name, _)| name.to_string()).collect())
            .unwrap_or_default();
        Self {
            generation: Default::default(),
            treasures: mv_world::loot::TreasurePool::from_cfg(&cfg_tree(lang)),
            economy: Default::default(),
            star_names,
            terron_name,
            star_kinds,
            style_star,
            style_asteroid,
            planet_templates,
            planet_names,
            sputniks,
        }
    }

    /// Строка `StyleStar` фона `bg`.
    pub fn style_star(&self, bg: u8) -> &str {
        self.style_star
            .iter()
            .find(|(n, _)| *n == bg)
            .map_or("", |(_, s)| s.as_str())
    }

    /// Пары `StyleAsteroid` фона `bg`.
    pub fn style_asteroid(&self, bg: u8) -> &[(String, i32)] {
        self.style_asteroid
            .iter()
            .find(|(n, _)| *n == bg)
            .map_or(&[], |(_, v)| v.as_slice())
    }

    /// Список имён `PlanetName.<раздел>`.
    pub fn names(&self, section: &str) -> &[String] {
        self.planet_names
            .iter()
            .find(|(n, _)| n == section)
            .map_or(&[], |(_, v)| v.as_slice())
    }

    /// Вид звезды по имени блока (`Terron`, `04`).
    pub fn star_kind(&self, name: &str) -> Option<&StarKind> {
        self.star_kinds.iter().find(|k| k.name == name)
    }
}
