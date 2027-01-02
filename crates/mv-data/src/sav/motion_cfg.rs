//! Конфигурация движения кораблей из `Lang.dat`: средний размер корпуса,
//! коэффициент форсажа и таблица шаблонов микромодулей; заодно постоянные экономики планет — множители возраста
//! галактики для границ цен и запаса.
//!
//! Слепок мира (схема 3) несёт эти числа вместе с кораблями, чтобы мир считал скорость без чтения файлов.
//!
//! Для магазина и покупок отсюда же берутся серии
//! корпусов `HullType`, особые модули планет из `MicroModuls` и уровни параметров предметов `Items.*.m*`.

use crate::cfg::{BlockPar, crc32};
use crate::{Error, Install, Result};
use std::collections::BTreeMap;

/// Шаблон микромодуля: бонусы вида `bonSpeed`, `bonMass`, ….
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicroTemplate {
    /// Номер в сейве: с 1, по возрастанию числового имени блока.
    pub index: i32,
    /// `CRC32` имени блока в UTF-16LE — второе число `module` сейва.
    pub hash: u32,
    /// Только числовые ключи `bon*`.
    pub bon: BTreeMap<String, i32>,
    /// Параметр `WeaponMods` как есть: метки урона орудия, имена — подстрокой.
    pub mods: String,
}

/// Серия корпусов — блок `HullType.<ключ>`. Номер серии в сейве — место в списке
/// блоков, отсортированном по числу в имени, без `HullOldfag`.
#[derive(Clone, Debug, PartialEq)]
pub struct HullSeries {
    /// Число в имени блока.
    pub number: u32,
    /// Ключ текстового блока мода. Для обычных числовых имён пуст.
    pub key: String,
    /// `CRC32` имени блока в UTF-16LE — контрольная сумма серии в записи корпуса.
    pub crc: u32,
    /// `Race`: допустимые владельцы, как в `Lang.dat` (`Maloc`, `Peleng`, `People`, `Fei`, `Gaal`, `Pirate`, `Any`).
    pub races: Vec<String>,
    /// `ShipType`: допустимые типы корпуса (`Ranger`, `Warrior`, `Pirate`, `Transport`, `Liner`, `Diplomat`).
    pub ship_types: Vec<String>,
    pub year: i32,
    /// `Probability` — вес вероятности (редкость).
    pub probability: i32,
    /// Бонусы слотов `Radar`, `Scaner`, `Droid`, `Hook`, `Def` (пусто — 0).
    pub slots: [i32; 5],
    /// Прочие числовые поля: `Weapon`, `Artefact`, `Forsage`, `Size`, `Cost`, `Fragility` (нет — 0).
    pub weapon: i32,
    pub artefact: i32,
    pub forsage: i32,
    pub size: i32,
    pub cost: i32,
    pub fragility: i32,
}

/// Особый модуль планет — блок `MicroModuls.<число>` с `Special` и `OnPlanets` не 0.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanetModule {
    /// Номер шаблона в сейве (как у [`MicroTemplate`]: с 1 по возрастанию числового имени среди всех блоков).
    pub index: i32,
    pub hash: u32,
    /// `Equipments` (`W01`, …), `Owner` (пусто — по умолчанию), `Priority`, `Size`, `Cost`.
    pub equipments: Vec<String>,
    pub owners: Vec<String>,
    pub priority: i32,
    pub size: i32,
    pub cost: i32,
}

/// Блок `MicroModuls.<число>` для выбора обычного микромодуля на предмет. Список
/// [`MotionCfg::modules`] — все блоки по возрастанию числа в имени: номер шаблона в сейве — место в списке плюс 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    pub hash: u32,
    /// `Name` (без внешних кавычек) — для `FindBonusByName` скриптов.
    pub name: String,
    /// `Text:0`, `Text:1`… подряд — описание модуля.
    pub text: String,
    /// `Special` не 0: модуль только особый, обычным на предмет не ставится.
    pub special: bool,
    pub block_imp: bool,
    /// Есть бонус акрина: `bonExtraAkrinEff` или `bonExtraAkrinPenalty` не 0.
    pub akrin: bool,
    /// `Priority` (нет — 100).
    pub priority: i32,
    /// `Equipments` (виды предметов) и `Owner` (производители) как в `Lang.dat`.
    pub equipments: Vec<String>,
    pub owners: Vec<String>,
    /// `Size`, `Cost` — проценты (нет — 100).
    pub size: i32,
    pub cost: i32,
    /// `CustomTag` и `KindGraph` — номер картинки особого корпуса
    /// `Ship.Akrin.<n>` (нет — 0).
    pub custom_tag: String,
    pub kind_graph: i32,
    /// `Ruins` — виды станций, у которых модуль бывает особым в магазине; нет — пусто.
    pub ruins: Vec<String>,
    /// `TextReplace` — текст особого модуля вместо строк предмета; нет — пусто.
    pub text_replace: String,
    /// `RacialRestriction` не 0 — у шаблона расовое ограничение; нет — 0.
    pub racial: bool,
    /// `Fragility` — множитель хрупкости предмета в процентах.
    pub fragility: i32,
    /// Энергия, ракеты, осколки. Нет поля — общий процент.
    pub fragility_by_class: [Option<i32>; 3],
}

/// Квест на доставку — запись `Quest.SendLetter.<номер>`: строки рас и карьеры, имя блока
/// посылки. Номера без блока — пустые записи (не подходят никогда).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LetterCfg {
    pub from_race: String,
    pub to_race: String,
    /// `PlayerRace` (нет ключа — `None`).
    pub player_race: Option<String>,
    pub status: String,
    pub sys_name: String,
}

/// Номер задания видов 1, 3, 4 — запись `Quest.KillShip` / `DefSystem` / `DefShip.<номер>`:
/// строки годности. Номера без блока — пустые записи (не подходят никогда).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestRecCfg {
    pub planet_race: String,
    /// `PlayerRace` (нет ключа — `None`).
    pub player_race: Option<String>,
    pub status: String,
    pub ship_type: String,
    pub ship_race: String,
    /// `InThisSystem` (нет ключа — `None`).
    pub in_this_system: Option<String>,
}

/// Бесполезный предмет `UselessItems.<имя>`: производитель, размер, слово цены.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UselessCfg {
    pub owner: String,
    pub size: i32,
    pub cost: String,
}

/// Таблицы заданий правительств: базовые числа видов 0…4 и записи доставки по номерам
/// (`Quest.SendLetter.Count` штук), бесполезные предметы посылок.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestCfg {
    pub turns: Vec<i32>,
    pub money_base: Vec<i32>,
    pub money_perc: Vec<i32>,
    pub points: Vec<i32>,
    pub letters: Vec<LetterCfg>,
    /// Номера видов 1 (`KillShip`), 3 (`DefSystem`), 4 (`DefShip`) по порядку.
    pub kill: Vec<QuestRecCfg>,
    pub def_system: Vec<QuestRecCfg>,
    pub def_ship: Vec<QuestRecCfg>,
    pub useless: BTreeMap<String, UselessCfg>,
    /// `Quest.Info.*` — строки сообщений заданий: путь без `Quest.Info.` → текст.
    pub info: BTreeMap<String, String>,
}

/// Поля отбора карт планетарных боёв.
const ROBOT_FIELDS: [&str; 11] = [
    "Map",
    "PlanetRace",
    "PlayerRace",
    "PlayerStatus",
    "MinWins",
    "MaxWins",
    "AfterLiberation",
    "ReinforcementsDisabled",
    "Demo",
    "Terron",
    "Reiteration",
];

/// Карты `RobotsMap.<id>` по порядку блоков: имя блока и поля [`ROBOT_FIELDS`], какие заданы.
fn robots(lang: &BlockPar) -> Vec<(String, BTreeMap<String, String>)> {
    let Some(b) = lang.block("RobotsMap") else {
        return Vec::new();
    };
    b.blocks()
        .map(|(name, e)| {
            let fields = ROBOT_FIELDS
                .iter()
                .filter_map(|k| Some((k.to_string(), e.get(k)?.trim().to_string())))
                .collect();
            (name.to_string(), fields)
        })
        .collect()
}

/// Правила приветствия правительства: блоки `GovGreetings.<n>` по номерам до `CountGovGreetings`
/// (нет — 120), поля без `Text`.
fn greetings(lang: &BlockPar) -> Vec<(u32, BTreeMap<String, String>)> {
    let Some(g) = lang.block("GovGreetings") else {
        return Vec::new();
    };
    let count = g
        .get("CountGovGreetings")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .unwrap_or(120);
    // Даже у разреженного списка с ошибочно огромным Count перебираем
    // только существующие номера. Как у поиска по имени, первый блок выигрывает.
    let mut present = BTreeMap::new();
    for (key, block) in g.blocks() {
        if let Ok(n) = key.parse::<u32>()
            && n < count
            && key == n.to_string()
        {
            present.entry(n).or_insert(block);
        }
    }
    present
        .into_iter()
        .map(|(n, b)| {
            let fields = b
                .items
                .iter()
                .filter(|it| !it.name.starts_with("Text"))
                .filter_map(|it| Some((it.name.clone(), it.value.as_param()?.trim().to_string())))
                .collect();
            (n, fields)
        })
        .collect()
}

/// Имена навыков в `Lang.dat` по порядку.
const SKILL_NAMES: [&str; 6] = [
    "sAccuracy",
    "sMobility",
    "sTechnical",
    "sTrader",
    "sCharm",
    "sLeadership",
];

/// Строгое целое: слева допустимы пробелы, внутри и справа — нет.
fn strict_int(path: &str, text: &str) -> Result<i32> {
    let err = || Error::Other(format!("Lang.dat: {path} = «{text}» — нужно целое число"));
    let s = text.trim_start();
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    if let Some(hex) = body
        .strip_prefix('$')
        .or_else(|| body.strip_prefix("0x"))
        .or_else(|| body.strip_prefix("0X"))
    {
        if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(err());
        }
        let n = u32::from_str_radix(hex, 16).map_err(|_| err())?;
        return Ok(if s.starts_with('-') {
            n.wrapping_neg()
        } else {
            n
        } as i32);
    }
    s.parse::<i32>().map_err(|_| err())
}

fn integers(lang: &BlockPar, path: &str) -> Result<Vec<i32>> {
    let Some(value) = lang.get(path) else {
        return Ok(Vec::new());
    };
    value.split(',').map(|v| strict_int(path, v)).collect()
}

/// Таблицы заданий из `Lang.dat`; нет блока `Quest` — пусто.
fn quest_cfg(lang: &BlockPar) -> Result<QuestCfg> {
    let nums = |k: &str| integers(lang, &format!("Quest.{k}"));
    let mut q = QuestCfg {
        turns: nums("QuestTurns")?,
        money_base: nums("QuestMoneyBase")?,
        money_perc: nums("QuestMoneyPerc")?,
        points: nums("QuestPoints")?,
        ..QuestCfg::default()
    };
    if let Some(info) = lang.block("Quest.Info") {
        for it in &info.items {
            if let Some(v) = it.value.as_param() {
                q.info.insert(it.name.clone(), v.to_string());
            } else if let Some(b) = it.value.as_block() {
                for sub in &b.items {
                    if let Some(v) = sub.value.as_param() {
                        q.info
                            .insert(format!("{}.{}", it.name, sub.name), v.to_string());
                    }
                }
            }
        }
    }
    q.kill = quest_recs(lang, "KillShip");
    q.def_system = quest_recs(lang, "DefSystem");
    q.def_ship = quest_recs(lang, "DefShip");
    // Обломки доминаторов `UselessItems.Remains_0…`: «производитель» — серии, размер, слово цены.
    let cnt = lang.block("UselessItems").map_or(0, |b| {
        counter("UselessItems.CntRemains", b.get("CntRemains"))
    });
    for k in 0..cnt {
        let name = format!("Remains_{k}");
        if let Some(u) = lang.block(&format!("UselessItems.{name}")) {
            let g = |x: &str| u.get(x).map_or(String::new(), |v| v.trim().to_string());
            q.useless.insert(
                name,
                UselessCfg {
                    owner: g("Owner"),
                    size: int(u.get("Size").map(str::trim)),
                    cost: g("Cost"),
                },
            );
        }
    }
    let Some(letters) = lang.block("Quest.SendLetter") else {
        return Ok(q);
    };
    let count = counter("Quest.SendLetter.Count", letters.get("Count"));
    for n in 0..count {
        let Some(b) = letters.block(&n.to_string()) else {
            q.letters.push(LetterCfg::default());
            continue;
        };
        let p = |k: &str| b.get(k).map_or(String::new(), |v| v.trim().to_string());
        let l = LetterCfg {
            from_race: p("FromRace"),
            to_race: p("ToRace"),
            player_race: b.get("PlayerRace").map(|v| v.trim().to_string()),
            status: p("Status"),
            sys_name: p("SysName"),
        };
        if let Some(u) = lang.block(&format!("UselessItems.{}", l.sys_name)) {
            let g = |k: &str| u.get(k).map_or(String::new(), |v| v.trim().to_string());
            q.useless.insert(
                l.sys_name.clone(),
                UselessCfg {
                    owner: g("Owner"),
                    size: int(u.get("Size").map(str::trim)),
                    cost: g("Cost"),
                },
            );
        }
        q.letters.push(l);
    }
    Ok(q)
}

/// Больше записей в блоке `Lang.dat` не бывает: лишние нули в счётчике мода съедали всю память.
const RECORDS: i32 = 10_000;

/// Счётчик записей `name` из текста: не меньше 0 и не больше [`RECORDS`].
fn counter(name: &str, v: Option<&str>) -> i32 {
    let n = int(v.map(str::trim)).max(0);
    if n > RECORDS {
        eprintln!("Lang.dat: {name} = {n} — взято {RECORDS}");
    }
    n.min(RECORDS)
}

/// Номера `Quest.<блок>.0 … Count − 1` видов 1, 3, 4; нет блока — пусто.
fn quest_recs(lang: &BlockPar, block: &str) -> Vec<QuestRecCfg> {
    let Some(b) = lang.block(&format!("Quest.{block}")) else {
        return Vec::new();
    };
    let count = counter(&format!("Quest.{block}.Count"), b.get("Count"));
    (0..count)
        .map(|n| {
            let Some(r) = b.block(&n.to_string()) else {
                return QuestRecCfg::default();
            };
            let p = |k: &str| r.get(k).map_or(String::new(), |v| v.trim().to_string());
            QuestRecCfg {
                planet_race: p("PlanetRace"),
                player_race: r.get("PlayerRace").map(|v| v.trim().to_string()),
                status: p("Status"),
                ship_type: p("ShipType"),
                ship_race: p("ShipRace"),
                in_this_system: r.get("InThisSystem").map(|v| v.trim().to_string()),
            }
        })
        .collect()
}

/// Возраст галактики в ценах и запасе товаров: `k_цена = remap(T; start, end; inflation)`,
/// `k_запас = remap(T; start, end; stock)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GoodsCfg {
    /// `Items.Goods.kInflationMin`, `kInflationMax`.
    pub inflation: (f64, f64),
    /// `Items.Goods.kStockMin`, `kStockMax`.
    pub stock: (f64, f64),
    /// Рубежи по номеру дня (`Items.Goods.InflationStartTurn`, `InflationEndTurn`; в `Lang.dat` эталона их нет).
    pub turns: (f64, f64),
}

impl GoodsCfg {
    pub fn vanilla() -> Self {
        Self {
            inflation: (1.0, 4.0),
            stock: (1.0, 3.0),
            turns: (1000.0, 10000.0),
        }
    }
}

impl Default for GoodsCfg {
    fn default() -> Self {
        Self::vanilla()
    }
}

/// Константы и таблицы, от которых зависит скорость корабля, и постоянные экономики.
#[derive(Clone, Debug, PartialEq)]
pub struct MotionCfg {
    /// `Items.Hull.AverageSize`.
    pub hull_average_size: f64,
    pub forsage_coef: f64,
    /// Шаблоны, у которых есть хотя бы один бонус `bon*`.
    pub micromodules: Vec<MicroTemplate>,
    /// Возраст галактики в ценах и запасе.
    pub goods: GoodsCfg,
    /// Серии корпусов по порядку номера серии.
    pub hull_series: Vec<HullSeries>,
    /// Особые модули планет по порядку номера.
    pub planet_modules: Vec<PlanetModule>,
    /// Все блоки `MicroModuls` по порядку номера.
    pub modules: Vec<Module>,
    /// Уровни параметров предметов: `"<блок>.<параметр>"` → значения по
    /// уровням 1…8.
    pub item_levels: BTreeMap<String, Vec<f64>>,
    /// `Items.<блок>.AverageSize`.
    pub item_avg_size: BTreeMap<String, f64>,
    /// `ShotType` и `DamageSet` обычных орудий `Items.Weapon.Stats.<1…18>`, как в файле.
    pub guns: BTreeMap<u8, [Option<String>; 2]>,
    /// Имена кораблей `ShipName.<вид>[.<раса>]`: ключ — путь без `ShipName.`, имена — в порядке параметров блока.
    pub ship_names: BTreeMap<String, Vec<String>>,
    /// Защищаемые звёзды скриптов: имя файла `DATA\Script\<имя>.scr` в нижнем регистре →
    /// имена звёзд с признаком «защищать».
    pub script_protect: BTreeMap<String, Vec<String>>,
    /// Таблицы заданий правительств.
    pub quests: QuestCfg,
    /// Цены уровней 1…6 навыков `Skills.<имя>.Points` в порядке точность, манёвренность, техника, торговля, обаяние,
    /// лидерство; нет ключа — пустой список навыка.
    pub skill_points: Vec<Vec<i32>>,
    /// Правила приветствия `GovGreetings.<n>` для `n = 0 … CountGovGreetings − 1`, только существующие: номер и
    /// поля без `Text`.
    pub greetings: Vec<(u32, BTreeMap<String, String>)>,
    /// Карты планетарных боёв `RobotsMap.<id>` по порядку блоков: имя блока и поля отбора
    /// (без текстов).
    pub robots: Vec<(String, BTreeMap<String, String>)>,
    /// Портреты рас `Data.StyleFace<раса>` `Main.dat` в порядке рас Maloc, Peleng,
    /// People, Fei, Gaal: первые 100 ключей по порядку — номер лица (цифры имени ключа) и значение (буквы ролей).
    /// Пусто — `Main.dat` не прочитан.
    pub faces: Vec<Vec<(i32, String)>>,
}

impl MotionCfg {
    pub fn vanilla() -> Self {
        Self {
            hull_average_size: 500.0,
            forsage_coef: 2.0,
            micromodules: Vec::new(),
            goods: GoodsCfg::vanilla(),
            hull_series: Vec::new(),
            planet_modules: Vec::new(),
            modules: Vec::new(),
            item_levels: BTreeMap::new(),
            item_avg_size: BTreeMap::new(),
            guns: BTreeMap::new(),
            ship_names: BTreeMap::new(),
            script_protect: BTreeMap::new(),
            quests: QuestCfg::default(),
            skill_points: Vec::new(),
            greetings: Vec::new(),
            robots: Vec::new(),
            faces: Vec::new(),
        }
    }

    /// По разобранному `Lang.dat` (с модами).
    pub fn from_lang(lang: &BlockPar) -> Result<Self> {
        let num = |path: &str, default: f64| -> Result<f64> {
            match lang.get(path) {
                None => Ok(default),
                Some(v) => v
                    .trim()
                    .parse::<f64>()
                    .map_err(|_| Error::Other(format!("Lang.dat: {path} = «{v}» не число"))),
            }
        };
        // Дробные — по цифрам, рубежи — цифры без знака: ошибки у обоих способов не бывает.
        let real = |path: &str, default: f64| lang.get(path).map_or(default, by_digits);
        let turn = |path: &str, default: f64| {
            (lang.get(path)).map_or(default, |v| f64::from(digits(v) as i32))
        };
        let v = GoodsCfg::vanilla();
        let goods = GoodsCfg {
            inflation: (
                real("Items.Goods.kInflationMin", v.inflation.0),
                real("Items.Goods.kInflationMax", v.inflation.1),
            ),
            stock: (
                real("Items.Goods.kStockMin", v.stock.0),
                real("Items.Goods.kStockMax", v.stock.1),
            ),
            turns: (
                turn("Items.Goods.InflationStartTurn", v.turns.0),
                turn("Items.Goods.InflationEndTurn", v.turns.1),
            ),
        };
        let mut cfg = Self {
            hull_average_size: num("Items.Hull.AverageSize", 500.0)?,
            forsage_coef: real("Items.Engine.ForsageCoef", 2.0),
            micromodules: Vec::new(),
            goods,
            hull_series: hull_series(lang),
            planet_modules: Vec::new(),
            modules: Vec::new(),
            item_levels: BTreeMap::new(),
            item_avg_size: BTreeMap::new(),
            guns: (1..=18)
                .map(|k| {
                    let text = |field: &str| {
                        let path = format!("Items.Weapon.Stats.{k}.{field}");
                        lang.get(&path).map(str::to_owned)
                    };
                    (k, ["ShotType", "DamageSet"].map(text))
                })
                .collect(),
            ship_names: BTreeMap::new(),
            script_protect: BTreeMap::new(),
            quests: quest_cfg(lang)?,
            skill_points: SKILL_NAMES
                .iter()
                .map(|n| integers(lang, &format!("Skills.{n}.Points")))
                .collect::<Result<Vec<_>>>()?,
            greetings: greetings(lang),
            robots: robots(lang),
            faces: Vec::new(),
        };
        item_tables(lang, &mut cfg.item_levels, &mut cfg.item_avg_size)?;
        if let Some(b) = lang.block("ShipName") {
            name_lists(b, "", &mut cfg.ship_names);
        }
        if let Some(block) = lang.block("MicroModuls") {
            let mut numbered: Vec<(i32, &str, &BlockPar)> = (block.blocks())
                .map(|(name, b)| {
                    let mut n = digits(name) as i32;
                    if name.starts_with('-') {
                        n = n.wrapping_neg();
                    }
                    (n, name, b)
                })
                .collect();
            numbered.sort_by_key(|t| t.0);
            for (i, (_, name, b)) in numbered.into_iter().enumerate() {
                let utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
                let p = |k: &str| b.get(k).map(str::trim).filter(|s| !s.is_empty());
                let flag = |k: &str| p(k).is_some_and(|v| digits(v) != 0);
                let number = |k: &str| {
                    b.get(k)
                        .filter(|v| !v.trim().is_empty())
                        .map(|v| strict_int(&format!("MicroModuls.{name}.{k}"), v))
                        .transpose()
                };
                let priority = number("Priority")?.unwrap_or(100);
                let size = number("Size")?.unwrap_or(100);
                let cost = number("Cost")?.unwrap_or(100);
                let title = p("Name").unwrap_or("");
                let title = title
                    .strip_prefix('"')
                    .and_then(|t| t.strip_suffix('"'))
                    .unwrap_or(title);
                // Повторы Text — отдельные строки описания и бонусов в карточке.
                let text = b
                    .items
                    .iter()
                    .filter(|it| it.name == "Text")
                    .filter_map(|it| it.value.as_param())
                    .collect::<Vec<_>>()
                    .join("\n");
                cfg.modules.push(Module {
                    hash: crc32(&utf16),
                    name: title.to_string(),
                    text,
                    special: flag("Special"),
                    block_imp: flag("BlockImp"),
                    akrin: ["bonExtraAkrinEff", "bonExtraAkrinPenalty"]
                        .iter()
                        .filter_map(|k| p(k).map(by_digits))
                        .any(|x| x != 0.0),
                    priority,
                    equipments: list(p("Equipments")),
                    owners: list(p("Owner")),
                    size,
                    cost,
                    custom_tag: p("CustomTag").unwrap_or("").to_string(),
                    kind_graph: int(p("KindGraph")),
                    ruins: list(p("Ruins")),
                    racial: flag("RacialRestriction"),
                    fragility: number("Fragility")?.unwrap_or(100),
                    fragility_by_class: [
                        number("FragilityEnergy")?,
                        number("FragilityMissile")?,
                        number("FragilitySplinter")?,
                    ],
                    text_replace: b
                        .items
                        .iter()
                        .filter(|it| it.name == "TextReplace")
                        .filter_map(|it| it.value.as_param())
                        .collect(),
                });
                if flag("Special") && flag("OnPlanets") {
                    cfg.planet_modules.push(PlanetModule {
                        index: i as i32 + 1,
                        hash: crc32(&utf16),
                        equipments: list(p("Equipments")),
                        owners: list(p("Owner")),
                        priority,
                        size,
                        cost,
                    });
                }
                let mut bon = BTreeMap::new();
                // Бонусы `bon*` и палитра выстрела `ShotVisual`.
                for it in &b.items {
                    if !it.name.starts_with("bon") && it.name != "ShotVisual" {
                        continue;
                    }
                    let Some(v) = it.value.as_param() else {
                        continue;
                    };
                    if it.name.starts_with("bonExtraAkrin") {
                        bon.insert(it.name.clone(), akrin_bonus(v));
                    } else if !v.trim().is_empty() {
                        let path = format!("MicroModuls.{name}.{}", it.name);
                        bon.insert(it.name.clone(), strict_int(&path, v)?);
                    }
                }
                let mods = p("WeaponMods").unwrap_or("").to_string();
                if bon.is_empty() && mods.is_empty() {
                    continue;
                }
                cfg.micromodules.push(MicroTemplate {
                    index: i as i32 + 1,
                    hash: crc32(&utf16),
                    bon,
                    mods,
                });
            }
        }
        Ok(cfg)
    }

    /// `Lang.dat` установки (язык из `Install::lang`, со слоями активных модов).
    pub fn from_install(inst: &Install) -> Result<Self> {
        let lang = inst.lang.as_deref().ok_or_else(|| {
            Error::Other(format!(
                "{}: язык установки не найден — не знаю, где Lang.dat",
                inst.dir.display()
            ))
        })?;
        let tree = crate::cfg::load_layers(inst, &format!("{lang}\\Lang.dat"))?;
        let mut cfg = Self::from_lang(&tree)?;
        cfg.script_protect = script_protect(inst);
        if let Ok(main) = crate::cfg::load_layers(inst, "Main.dat") {
            cfg.faces = style_faces(&main);
        }
        Ok(cfg)
    }
}

/// Значение бонуса акрина в таблице: поправки силы особого модуля — дробные, в сотых.
fn akrin_bonus(v: &str) -> i32 {
    (by_digits(v) * 100.0).round_ties_even() as i32
}

pub fn akrin_bonuses(lang: &BlockPar) -> Vec<(u32, String, i32)> {
    let Some(block) = lang.block("MicroModuls") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for it in &block.items {
        let Some(b) = it.value.as_block() else {
            continue;
        };
        for p in b
            .items
            .iter()
            .filter(|p| p.name.starts_with("bonExtraAkrin"))
        {
            if let Some(v) = p.value.as_param() {
                let name: Vec<u8> = it.name.encode_utf16().flat_map(u16::to_le_bytes).collect();
                out.push((crc32(&name), p.name.clone(), akrin_bonus(v)));
            }
        }
    }
    out
}

/// Портреты рас `Data.StyleFace<раса>`: первые 100 параметров блока по порядку — номер лица из
/// цифр имени ключа и значение; ключ без цифр пропускается.
pub fn style_faces(main: &BlockPar) -> Vec<Vec<(i32, String)>> {
    ["Maloc", "Peleng", "People", "Fei", "Gaal"]
        .iter()
        .map(|r| {
            main.block(&format!("Data.StyleFace{r}"))
                .map_or_else(Vec::new, |b| {
                    b.params()
                        .take(100)
                        .filter_map(|(k, v)| {
                            let d: String = k.chars().filter(char::is_ascii_digit).collect();
                            Some((d.parse::<i32>().ok()?, v.trim().to_string()))
                        })
                        .collect()
                })
        })
        .collect()
}

/// Защищаемые звёзды всех файлов скриптов установки: файл, который не читается или не
/// разбирается, пропускается.
fn script_protect(inst: &Install) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    let Ok(vfs) = crate::Vfs::open_install(inst) else {
        return out;
    };
    let files: Vec<String> = vfs
        .list("DATA/Script/")
        .filter(|p| p.to_lowercase().ends_with(".scr"))
        .map(str::to_string)
        .collect();
    for path in files {
        let Ok(stars) = vfs.read(&path).and_then(|b| crate::scr::stars(&b)) else {
            continue;
        };
        let names: Vec<String> = stars.into_iter().filter(|s| s.1).map(|s| s.0).collect();
        let stem = path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&path)
            .to_lowercase()
            .trim_end_matches(".scr")
            .to_string();
        if !names.is_empty() {
            out.insert(stem, names);
        }
    }
    out
}

/// Имена блока `b` (путь `path`): кораблей, а в файле мода и станций и его вложенных блоков. Сохраняем порядок числовых ключей
/// в Lang после наложения модов (1, 10, 100, 101, …). Индекс имени — позиция в блоке. В `r007tape_A`
/// на 343-е сутки доминатор 1346 с индексом 7 получает имя «Троянец» (ключ 105). Числовая сортировка
/// дала бы «Байт» (ключ 8).
pub(crate) fn name_lists(b: &BlockPar, path: &str, out: &mut BTreeMap<String, Vec<String>>) {
    for (name, sub) in b.blocks() {
        let p = if path.is_empty() {
            name.to_string()
        } else {
            format!("{path}.{name}")
        };
        name_lists(sub, &p, out);
    }
    let names: Vec<String> = (b.params())
        .filter(|(name, _)| name.parse::<u32>().is_ok())
        .map(|(_, v)| v.trim().to_string())
        .collect();
    if !names.is_empty() {
        out.insert(path.to_string(), names);
    }
}

/// Список через запятую (пустой — нет).
fn list(v: Option<&str>) -> Vec<String> {
    v.map_or_else(Vec::new, |v| {
        v.split(',')
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect()
    })
}

/// Цифры без знака: все цифры строки одним числом по модулю 2³², прочее пропускается.
fn digits(s: &str) -> u32 {
    (s.bytes().filter(u8::is_ascii_digit)).fold(0, |n, c| {
        n.wrapping_mul(10).wrapping_add(u32::from(c - b'0'))
    })
}

/// Целое поле (нет или не число — 0).
fn int(v: Option<&str>) -> i32 {
    v.and_then(|v| v.parse::<f64>().ok())
        .map_or(0, |x| x.round() as i32)
}

/// Серии по числу в имени. Именованные серии модов попадают к нулевой в порядке
/// таблицы. Служебный HullOldfag не серия. Проверено по номерам и CRC в сохранениях
/// с ExpBlackMarket.
pub(super) fn hull_series(lang: &BlockPar) -> Vec<HullSeries> {
    let Some(block) = lang.block("HullType") else {
        return Vec::new();
    };
    let mut v: Vec<(u32, &str, &BlockPar)> = (block.blocks())
        .filter(|(name, _)| !name.eq_ignore_ascii_case("HullOldfag"))
        .map(|(name, b)| (name.parse().unwrap_or(0), name, b))
        .collect();
    v.sort_by_key(|&(number, name, _)| (number, name.parse::<u32>().is_err()));
    v.into_iter()
        .map(|(number, name, b)| {
            let p = |k: &str| b.get(k).map(str::trim);
            let utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            HullSeries {
                number,
                key: if number.to_string() == name {
                    String::new()
                } else {
                    name.to_owned()
                },
                crc: crc32(&utf16),
                races: list(p("Race")),
                ship_types: list(p("ShipType")),
                year: int(p("Year")),
                probability: int(p("Probability")),
                slots: [
                    int(p("Radar")),
                    int(p("Scaner")),
                    int(p("Droid")),
                    int(p("Hook")),
                    int(p("Def")),
                ],
                weapon: int(p("Weapon")),
                artefact: int(p("Artefact")),
                forsage: int(p("Forsage")),
                size: int(p("Size")),
                cost: int(p("Cost")),
                fragility: int(p("Fragility")),
            }
        })
        .collect()
}

/// Параметры Lang.dat, которые входят в баланс до наложения MVRules.
/// Нужны и при подключении установки к партии со старой таблицей предметов.
pub fn balance_tables(lang: &BlockPar) -> BTreeMap<String, Vec<f64>> {
    let mut levels = BTreeMap::new();
    if let Err(e) = item_tables(lang, &mut levels, &mut BTreeMap::new()) {
        eprintln!("{e}");
        return BTreeMap::new();
    }
    levels.retain(|k, _| {
        k.starts_with("Hull.mFragilityBy")
            || k == "GalaxyNews.MaxCntPlanetNews"
            || k.starts_with("Artefacts.")
            || k.ends_with(".TechLevel")
    });
    levels
}

/// Дробное «по цифрам»: каждое действие округляется до `f32`, поэтому итог — не всегда
/// ближайшее к записи число. Минус в любом месте делает число отрицательным, прочие знаки пропускаются.
pub fn by_digits(s: &str) -> f64 {
    let (mut v, mut div) = (0f32, 0f32);
    for c in s.chars() {
        match c.to_digit(10) {
            Some(d) if div == 0.0 => v = v * 10.0 + d as f32,
            Some(d) => {
                v += d as f32 / div;
                div *= 10.0;
            }
            None if div == 0.0 && matches!(c, '.' | ',') => div = 10.0,
            None => {}
        }
    }
    f64::from(if s.contains('-') { -v } else { v })
}

/// Уровни параметров `Items.<блок>.m<Имя>` (списки чисел через запятую) и `Items.<блок>.AverageSize`.
fn item_tables(
    lang: &BlockPar,
    levels: &mut BTreeMap<String, Vec<f64>>,
    avg: &mut BTreeMap<String, f64>,
) -> Result<()> {
    if let Some(n) = lang
        .get("GalaxyNews.MaxCntPlanetNews")
        .and_then(|s| s.trim().parse::<u32>().ok())
    {
        levels.insert("GalaxyNews.MaxCntPlanetNews".into(), vec![f64::from(n)]);
    }
    if let Some(b) = lang.block("Artefacts.NumericValues") {
        for key in [
            "MinTransmitterPower",
            "AverageTransmitterPower",
            "MaxTransmitterPower",
            "kTransmitterPenaltySameSystem",
            "kTransmitterPenaltySameSystemDuration",
            "kTransmitterPenaltyAnySystem",
            "kTransmitterPenaltyAnySystemDuration",
        ] {
            if let Some(x) = b.get(key).and_then(|s| s.trim().parse::<u32>().ok()) {
                levels.insert(format!("Artefacts.{key}"), vec![f64::from(x)]);
            }
        }
    }
    let Some(items) = lang.block("Items") else {
        return Ok(());
    };
    for it in &items.items {
        let Some(b) = it.value.as_block() else {
            continue;
        };
        // Орудия: `Items.Weapon.Stats.<k>.AverageSize` → `Weapon.<k>`, `kCost` → уровни `Weapon.<k>.kCost`.
        if it.name == "Weapon"
            && let Some(stats) = b.block("Stats")
        {
            for w in &stats.items {
                let Some(wb) = w.value.as_block() else {
                    continue;
                };
                let num = |k: &str| wb.get(k).and_then(|v| v.trim().parse::<f64>().ok());
                if let Some(x) = num("AverageSize") {
                    avg.insert(format!("Weapon.{}", w.name), x);
                }
                if let Some(x) = wb.get("kCost").map(by_digits) {
                    levels.insert(format!("Weapon.{}.kCost", w.name), vec![x]);
                }
                // Урон, дальность, доп. радиус и множители урона по уровню: параметры предложения;
                // скорость выстрела — шаг выстрела в сутках; скорости, срок и шанс быть сбитым
                // снаряда.
                for k in [
                    "MinDamage",
                    "MaxDamage",
                    "AverageRadius",
                    "SecondaryDamageRadius",
                    "Speed",
                    "MissileMinSpeed",
                    "MissileMaxSpeed",
                    "MissileRadius",
                    "MissileChanceToBeHit",
                    "TechLevel",
                ] {
                    if let Some(x) = num(k) {
                        levels.insert(format!("Weapon.{}.{k}", w.name), vec![x]);
                    }
                }
                // Множители урона игра читает по цифрам: `1.35` — это 1,3499999.
                if let Some(v) = wb.get("mWeaponDamage") {
                    let nums = v.split(',').map(by_digits).collect();
                    levels.insert(format!("Weapon.{}.mWeaponDamage", w.name), nums);
                }
            }
        }
        for p in &b.items {
            let Some(v) = p.value.as_param() else {
                continue;
            };
            if p.name == "AverageSize" {
                if let Ok(x) = v.trim().parse::<f64>() {
                    avg.insert(it.name.clone(), x);
                }
                continue;
            }
            let mut ch = p.name.chars();
            if ch.next() != Some('m') || !ch.next().is_some_and(|c| c.is_ascii_uppercase()) {
                continue;
            }
            // Дробные таблицы игра читает по цифрам, целые — строго.
            let real = p.name == "mDef"
                || p.name.starts_with("mFragility")
                || p.name.starts_with("mSpeed") && it.name == "CargoHook";
            let key = format!("{}.{}", it.name, p.name);
            let nums = if real {
                v.split(',').map(by_digits).collect()
            } else {
                let path = format!("Items.{key}");
                v.split(',')
                    .map(|t| strict_int(&path, t).map(f64::from))
                    .collect::<Result<_>>()?
            };
            levels.insert(key, nums);
        }
    }
    Ok(())
}

impl Default for MotionCfg {
    fn default() -> Self {
        Self::vanilla()
    }
}
