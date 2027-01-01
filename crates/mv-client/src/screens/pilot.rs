//! Пилот игрока на экранах планеты (протокол 14, `MeView.pilot`): портрет капитана, имя корабля, звание, навыки,
//! «новый опыт», портрет корабля.
//!
//! Карточка `RankWnd` при наведении — звание, навыки, строки `PanelAddInfo`: [`card_src_at`],
//! [`fill_card`].
//!
//! Портрет капитана — анимация `…a` поверх первого кадра `…i`; строка персонажа `CharName` — характер по карьере.
//!
//! Портрет при выключенной настройке «Анимация капитанов» (`AnimCaptain`) — только первый кадр.
//!
//! Звание — коалиции (`RankI`, «+» `RankAdd`) или у пирата (владелец 7) пиратское.

use crate::forms::{Form, Kind, Rect};
use mv_proto::PilotInfo;

/// Шрифты для расчёта строк двух форм, заполняемых до отрисовки. Картинки и звук не загружаются.
pub(super) struct LayoutFonts {
    pub small: Option<std::sync::Arc<mv_media::aft::Font>>,
    pub fixed: Option<std::sync::Arc<mv_media::aft::Font>>,
}

pub(super) fn layout_fonts() -> Option<std::sync::Arc<LayoutFonts>> {
    use std::sync::{Arc, Mutex};
    struct Cached {
        dir: std::path::PathBuf,
        fonts: Arc<LayoutFonts>,
    }
    static CACHE: Mutex<Option<Cached>> = Mutex::new(None);
    let dir = super::settings::game_dir().or_else(mv_data::game_dir_from_env)?;
    let mut cache = CACHE.lock().ok()?;
    if let Some(c) = cache.as_ref()
        && c.dir == dir
    {
        return Some(c.fonts.clone());
    }
    // Клиент получает язык из тех же аргументов, что и при открытии основного каталога ресурсов.
    use clap::Parser;
    let lang = crate::Args::try_parse().map_or_else(|_| "Rus".to_string(), |args| args.lang);
    let install = mv_data::Install::open(&dir, &lang).ok()?;
    let cfg = mv_data::cfg::Cfg::load(&install).ok()?;
    let vfs = mv_data::Vfs::open_install(&install).ok()?;
    let font = |key: &str| {
        let path = mv_data::cfg::resolve_key(&cfg.cache, key)?;
        mv_media::aft::Font::parse(&vfs.read(&path).ok()?)
            .ok()
            .map(Arc::new)
    };
    let fonts = Arc::new(LayoutFonts {
        small: font("Font.2Small"),
        fixed: font("Font.2Fix"),
    });
    *cache = Some(Cached {
        dir,
        fonts: fonts.clone(),
    });
    Some(fonts)
}

const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
/// Цена уровня навыка 1…6: точность и манёвренность, техника и торговля, обаяние и
/// лидерство.
const COSTS: [[i64; 6]; 3] = [
    [2_000, 4_000, 7_500, 14_000, 26_500, 50_000],
    [1_600, 3_200, 6_000, 11_200, 21_200, 40_000],
    [1_200, 2_400, 4_500, 8_400, 15_900, 30_000],
];
/// Высота деления столбика навыка.
const STEP: i32 = 7;

pub(crate) fn race(r: i32) -> &'static str {
    RACES.get(r.max(0) as usize).copied().unwrap_or("People")
}

/// Анимация портрета капитана в узле `node` по ключу первого кадра `first` (`…i`): ключ `…a`; кадры — накладки в своём буфере без стартовой картинки: её рисует элемент под анимацией, а
/// новый круг ложится поверх прошлого (`MvCarry`). Без накопления на лице видна рябь кадров. Настройка «Анимация капитанов» выключена — только первый
/// кадр (`Stop`, [`captain_still`]).
pub fn captain_anim(f: &mut Form, node: &str, first: &str) {
    let Some(base) = first.strip_suffix('i') else {
        return;
    };
    if let Some(id) = f.find(node) {
        let n = &mut f.nodes[id];
        n.kind = Kind::Gai;
        n.p.insert("Image".into(), format!("GI,{base}a"));
        n.p.insert("PBuf".into(), "True".into());
        n.p.insert("MvCarry".into(), "True".into());
        captain_still(n);
    }
}

/// «Анимация капитанов» (`AnimCaptain`) выключена: анимация портрета стоит на первом кадре (`Stop`).
pub fn captain_still(n: &mut crate::forms::Node) {
    if !super::settings::live().anim_captain {
        n.p.insert("Stop".into(), "True".into());
    }
}

/// Портрет капитана `Bm.Captain.2<Раса пилота><лицо>i`.
pub fn captain_key(p: &PilotInfo) -> String {
    if p.graph == "Ship.Tranclucator" {
        return if p.face < 0 {
            "Bm.Captain.2Tranclucatori".into()
        } else {
            format!("Bm.Captain.2Tranclucator{}i", p.face)
        };
    }
    format!("Bm.Captain.2{}{}i", race(p.race), p.face)
}

/// Без пары первого кадра и анимации берём общий портрет робота.
pub(super) fn resolve_portrait(key: &str, exists: impl Fn(&str) -> bool) -> &str {
    if key.starts_with("Bm.Captain.2Tranclucator")
        && let Some(base) = key.strip_suffix('i')
        && (!exists(key) || !exists(&format!("{base}a")))
    {
        return "Bm.Captain.2Tranclucatori";
    }
    key
}

/// Полное имя корабля с переводом строки между частями: вид корабля по графике
/// (`ShipType.People.Ranger` — «Рейнджер») и имя персонажа. Особое имя вида:
/// `ShipType.<раса>.<ключ>`, иначе `ShipType.TypeName.<ключ>`; вид пуст — одно имя, без перевода строки.
pub fn ship_name(p: &PilotInfo, lang: &dyn Fn(&str) -> Option<String>) -> String {
    if p.graph == "Ship.Tranclucator" {
        // В карточке штатного робота дефис относится к номеру. Свои имена не разбиваем.
        if let Some(kind) = lang("Artefacts.ArtTranclucator.Name")
            && !kind.is_empty()
            && let Some(number) = p
                .char_name
                .strip_prefix(&kind)
                .and_then(|s| s.strip_prefix('-'))
            && !number.is_empty()
            && number.bytes().all(|c| c.is_ascii_digit())
        {
            return format!("{kind}\n-{number}");
        }
        return p.char_name.clone();
    }
    let kind = if p.type_key.is_empty() {
        lang(&format!("ShipType.{}", p.graph.trim_start_matches("Ship.")))
    } else {
        lang(&format!("ShipType.{}.{}", race(p.race), p.type_key))
            .or_else(|| lang(&format!("ShipType.TypeName.{}", p.type_key)))
    };
    match kind.filter(|k| !k.is_empty()) {
        Some(k) if !p.char_name.is_empty() => format!("{k}\n{}", p.char_name),
        Some(k) => k,
        None => p.char_name.clone(),
    }
}

/// Характер по карьере: строка таблицы `ShipCharacter` (у женщины-человека —
/// `ShipCharacterFemale`) с наибольшим сходством `((100 − |Т − т|) + (100 − |П − п|) + (100 − |В − в|)) div 3`, при
/// равенстве — первая; `Т, П, В` — статусы карьеры (торговец, пират, воин). Блок: особое имя вида корабля
/// (`PilotInfo::type_key`, протокол 102) и в `Lang.dat` есть `ShipCharacter<ключ>` — он, даже у женщины-человека; иначе
/// у женщины-человека — `ShipCharacterFemale`; иначе `ShipCharacter`. Есть ли блок — по его строке `00`.
pub fn character(p: &PilotInfo, lang: &dyn Fn(&str) -> Option<String>) -> String {
    if p.careers.len() < 3 {
        return String::new();
    }
    let own = (!p.type_key.is_empty())
        .then(|| format!("ShipCharacter{}", p.type_key))
        .filter(|b| lang(&format!("{b}.00")).is_some());
    // Женщина-человек — портреты 25…32.
    let block = match own {
        Some(b) => b,
        None if p.race == 2 && (25..=32).contains(&p.face) => "ShipCharacterFemale".into(),
        None => "ShipCharacter".into(),
    };
    let mut best: Option<(i32, String)> = None;
    for k in 0..100 {
        let Some(line) = lang(&format!("{block}.{k:02}")) else {
            break;
        };
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        if parts.len() < 4 {
            continue;
        }
        let v: Vec<i32> = parts[..3].iter().filter_map(|x| x.parse().ok()).collect();
        if v.len() < 3 {
            continue;
        }
        let sim = (0..3)
            .map(|i| 100 - (i32::from(p.careers[i]) - v[i]).abs())
            .sum::<i32>()
            / 3;
        if best.as_ref().is_none_or(|b| sim > b.0) {
            best = Some((sim, parts[3..].join(",")));
        }
    }
    best.filter(|b| b.0 > 0).map(|b| b.1).unwrap_or_default()
}

/// Портрет корабля — ключ параметра `Data.SE.<графика>.2ImageP` (`Bm.ShipP.2PeopleR`).
pub fn ship_portrait(p: &PilotInfo, main: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let v = main(&format!("Data.SE.{}.2ImageP", p.graph))?;
    Some(v.rsplit(',').next().unwrap_or(&v).trim().to_string())
}

fn skill_cost(p: &PilotInfo, i: usize) -> Option<i64> {
    let b = usize::from(*p.skills.get(i)?);
    let fallback = *COSTS.get(i / 2)?.get(b)?;
    Some(
        p.skill_prices
            .as_ref()
            .map_or(fallback, |prices| i64::from(prices.next[i])),
    )
}

/// «+» навыка `i`: базовый уровень меньше 6 и свободный опыт не меньше цены следующего уровня.
pub fn can_raise(p: &PilotInfo, i: usize) -> bool {
    skill_cost(p, i).is_some_and(|cost| p.free_exp >= cost)
}

/// Правая панель экрана корабля.
pub fn fill_ship(
    f: &mut Form,
    p: &PilotInfo,
    lang: &dyn Fn(&str) -> Option<String>,
    main: &dyn Fn(&str) -> Option<String>,
) {
    f.set_image("CaptainI", &captain_key(p));
    f.set_active("CaptainI", true);
    // Анимация портрета `…a`, последовательность 0 — поверх первого кадра `…i` (нет картинки — виден он).
    captain_anim(f, "CaptainA", &captain_key(p));
    f.set_active("CaptainA", p.face >= 0 || p.graph == "Ship.Tranclucator");
    f.set_text("ShipName", &ship_name(p, lang));
    f.set_text("CharName", &character(p, lang));
    f.set_image("RankI", &format!("Bm.FormRating2.2Rank{}", p.rank + 1));
    // Пират: вместо `RankI` — пиратское `RankI2` на том же месте, вместо «+»
    // `RankAdd` — `RankAdd2` (код ставит его в 193,58, на место `RankAdd`) по пиратским порогам.
    if p.pirate {
        f.set_image(
            "RankI2",
            &format!("Bm.FormShip2.PRank{}", u32::from(p.pirate_rank) + 1),
        );
        if let Some(id) = f.find("RankAdd2") {
            f.nodes[id].pos = (193, 58);
        }
    }
    // Здоровье капитана по бокам портрета — только с действующим био-артефактом.
    for n in ["LifeLeft", "LifeRight"] {
        if let Some(k) = p.life {
            let pic = ["2LifeGreen", "2LifeYellow", "2LifeRed"][usize::from(k.min(2))];
            f.set_image(n, &format!("Bm.FormShip2.{pic}"));
        }
        f.set_active(n, p.life.is_some());
    }
    f.set_active("RankI", !p.pirate);
    f.set_active("RankI2", p.pirate);
    // «+» звания: очки набраны — пора на военную базу.
    f.set_active("RankAdd", !p.pirate && p.rank_add);
    f.set_active(
        "RankAdd2",
        p.pirate && p.pirate_rank < 7 && p.pirate_need == 0,
    );
    if let Some(k) = ship_portrait(p, main) {
        f.set_image("Ship3D", &k);
        f.set_active("Ship3D", true);
    }
    for i in 0..6 {
        let b = i32::from(p.skills.get(i).copied().unwrap_or(0));
        let e = i32::from(p.skills_now.get(i).copied().unwrap_or(b as u8));
        // Низ столбика — место по данным + 43; исходное место запоминается при первом заполнении.
        let base = |f: &mut Form, name: &str| -> Option<(usize, i32)> {
            let id = f.find(name)?;
            let y = match f.nodes[id].p.get("MvBaseY") {
                Some(v) => v.parse().unwrap_or(0),
                None => {
                    let y = f.nodes[id].pos.1;
                    f.nodes[id].p.insert("MvBaseY".into(), y.to_string());
                    y
                }
            };
            Some((id, y + 43))
        };
        let low = STEP * b.min(e);
        if let Some((id, bottom)) = base(f, &format!("Skill{i}")) {
            let n = &mut f.nodes[id];
            n.pos.1 = bottom - low;
            n.size.1 = low;
            n.active = low > 0;
            n.p.insert("KindY".into(), "Bottom".into());
        }
        // Зелёная добавка над столбиком при `e > b`, красная — при `e < b`.
        let diff = STEP * (e - b).abs();
        if let Some((id, bottom)) = base(f, &format!("Skill{i}c")) {
            let n = &mut f.nodes[id];
            n.pos.1 = bottom - STEP * b.max(e);
            n.size.1 = diff;
            n.active = diff > 0;
        }
        // Картинка добавки — полный цветной столбик на своём обычном месте, окошко `Skill<i>c` вырезает из него кусок.
        for (s, on) in [("p", e > b), ("n", e < b)] {
            if let Some(id) = f.find(&format!("Skill{i}{s}")) {
                let n = &mut f.nodes[id];
                n.pos.1 = -STEP * (6 - b.max(e)) - 1;
                n.p.insert("KindY".into(), "Top".into());
                n.active = on;
            }
        }
        let add = format!("Skill{i}Add");
        if let Some(id) = f.find(&add) {
            f.nodes[id].active = can_raise(p, i);
        }
        // Компактная панель навыков `PanelDS`: число навыка — `e`, под ним значок прогресса `2DSGreen`
        // (`e > b`), `2DSRed` (`e < b`), иначе `2DSBlue`.
        f.set_text(&format!("PDS_Skill{i}v"), &e.to_string());
        let icon = match e.cmp(&b) {
            std::cmp::Ordering::Greater => "2DSGreen",
            std::cmp::Ordering::Less => "2DSRed",
            std::cmp::Ordering::Equal => "2DSBlue",
        };
        let pi = format!("PDS_Skill{i}i");
        f.set_image(&pi, &format!("Bm.FormShip2.{icon}"));
        f.set_active(&pi, true);
        // Свечение `2DSGlow` под значком — только при праве поднять навык, как «+» большой панели.
        f.set_active(&format!("PDS_Skill{i}g"), can_raise(p, i));
    }
    f.set_text("SkillFreePoints", &p.free_exp.to_string());
    f.set_text("PDS_Exp", &p.free_exp.to_string());
    fill_add_info(f, p);
    f.relayout();
}

/// Ключи званий коалиции 0…7.
const RANK_KEYS: [&str; 8] = [
    "Rookie",
    "Cadet",
    "Pilot",
    "Wingman",
    "Leader",
    "Ace",
    "Commander",
    "Admiral",
];

/// Ключи пиратских званий 0…7.
const PIRATE_RANK_KEYS: [&str; 8] = [
    "Noobie", "Kid", "Rader", "Skipper", "Rough", "Ataman", "Khan", "Baron",
];
/// Навыки по порядку столбиков.
const SKILL_KEYS: [&str; 6] = [
    "sAccuracy",
    "sMobility",
    "sTechnical",
    "sTrader",
    "sCharm",
    "sLeadership",
];

/// Источник карточки `RankWnd`: звание (значок или «+»), навык `i`, строка `k` панели `PanelAddInfo`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardSrc {
    Rank,
    Skill(usize),
    AddInfo(usize),
    Forsage,
}

/// Узел и все его предки включены.
fn shown(f: &Form, id: usize) -> bool {
    let mut cur = Some(id);
    while let Some(i) = cur {
        if !f.nodes[i].active {
            return false;
        }
        cur = f.nodes[i].parent;
    }
    true
}

/// Источник карточки под мышью и его прямоугольник на экране: «+» `RankAdd`, значок `RankI`, зоны `Skill<i>z`,
/// строки `PanelAddInfo` в пределах панели.
pub fn card_src_at(f: &Form) -> Option<(CardSrc, Rect)> {
    let (mx, my) = f.mouse;
    let inside = |r: &Rect| mx >= r.x && mx < r.x + r.w && my >= r.y && my < r.y + r.h;
    let at = |name: &str| {
        f.find(name)
            .filter(|&id| shown(f, id))
            .map(|id| f.nodes[id].rect)
            .filter(|r| inside(r))
    };
    if let Some(r) = ["RankAdd", "RankAdd2", "RankI", "RankI2"]
        .into_iter()
        .find_map(at)
    {
        return Some((CardSrc::Rank, r));
    }
    for i in 0..6 {
        if let Some(r) = at(&format!("Skill{i}z")) {
            return Some((CardSrc::Skill(i), r));
        }
    }
    if let Some(r) = at("ForsageBut") {
        return Some((CardSrc::Forsage, r));
    }
    let panel = at("PanelAddInfo")?;
    for k in 0.. {
        let (Some(icon), Some(label)) = (
            f.find(&format!("MvAddInfoI{k}")),
            f.find(&format!("MvAddInfo{k}")),
        ) else {
            break;
        };
        let (a, b) = (f.nodes[icon].rect, f.nodes[label].rect);
        let row = Rect::new(a.x, b.y, b.x + b.w - a.x, b.h);
        if inside(&row) && inside(&panel) {
            return Some((CardSrc::AddInfo(k), row));
        }
    }
    None
}

/// Описание пиратского звания на сканере: всегда с новой строки
/// «сколько очков до следующего» — у высшего звания и у набравшего очки 0.
fn scan_pirate_text(p: &PilotInfo, lang: &dyn Fn(&str) -> Option<String>) -> String {
    let get = |k: &str| lang(k).unwrap_or_default();
    let key = PIRATE_RANK_KEYS[usize::from(p.pirate_rank.min(7))];
    let next = get("RankPirate.NextRankText").replace(
        "<WarPoints>",
        &format!("<color=255,240,100>{}</color>", p.pirate_need),
    );
    format!("{}\n{next}", get(&format!("RankPirate.{key}.Text")))
}

/// Картинка, заголовок и описание карточки; подстановки — цветом 255,240,100. Звание: `Rank.<ключ>.NameBig`,
/// `.Text` и (звание < 7) `Rank.NextRankText` или `NextRankGetText`. Навык — по действующему уровню, у `b < 6` — цена
/// следующего уровня. Строка `PanelAddInfo` — готовые тексты сервера. Пиратское звание — блок `RankPirate` (протокол
/// 114). `<N>` техники — предел зондов `2 + уровень + бонус зондов`.
pub fn card_text(
    src: CardSrc,
    p: &PilotInfo,
    lang: &dyn Fn(&str) -> Option<String>,
) -> Option<(String, String, String)> {
    let get = |k: &str| lang(k).unwrap_or_default();
    let y = |s: String| format!("<color=255,240,100>{s}</color>");
    match src {
        // Пиратское звание: блок `RankPirate`, свои строки «следующего звания» (в
        // `NextRankText` подстановки `<NextRank>` нет), картинка `PRank<r + 1>s`.
        CardSrc::Rank if p.pirate => {
            let r = usize::from(p.pirate_rank.min(7));
            let key = PIRATE_RANK_KEYS[r];
            let mut text = get(&format!("RankPirate.{key}.Text"));
            if r < 7 {
                let next = y(get(&format!("RankPirate.{}.Name", PIRATE_RANK_KEYS[r + 1])));
                let add = if p.pirate_need > 0 {
                    get("RankPirate.NextRankText")
                        .replace("<NextRank>", &next)
                        .replace("<WarPoints>", &y(p.pirate_need.to_string()))
                } else {
                    get("RankPirate.NextRankGetText").replace("<NextRank>", &next)
                };
                text.push(' ');
                text.push_str(&add);
            }
            Some((
                format!("Bm.FormShip2.PRank{}s", r + 1),
                get(&format!("RankPirate.{key}.NameBig")),
                text,
            ))
        }
        CardSrc::Rank => {
            let r = usize::from(p.rank.min(7));
            let key = RANK_KEYS[r];
            let mut text = get(&format!("Rank.{key}.Text"));
            if r < 7 {
                let next = y(get(&format!("Rank.{}.Name", RANK_KEYS[r + 1])));
                let add = if p.rank_need > 0 {
                    get("Rank.NextRankText")
                        .replace("<NextRank>", &next)
                        .replace("<WarPoints>", &y(p.rank_need.to_string()))
                } else {
                    get("Rank.NextRankGetText").replace("<NextRank>", &next)
                };
                text.push(' ');
                text.push_str(&add);
            }
            Some((
                format!("Bm.FormShip2.2Rank{}", r + 1),
                get(&format!("Rank.{key}.NameBig")),
                text,
            ))
        }
        CardSrc::Skill(i) => {
            let name = SKILL_KEYS.get(i)?;
            let e = usize::from(p.skills_now.get(i).copied().unwrap_or(0).min(6));
            let (v1, v2) = match i {
                0 | 1 | 4 => (f64::from([0, 17, 33, 50, 67, 83, 100][e]), None),
                2 => (f64::from([0, 8, 17, 25, 33, 42, 50][e]), None),
                3 => match &p.skill_prices {
                    Some(prices) => (prices.residual, Some(prices.trade)),
                    None => (
                        f64::from([30, 38, 47, 55, 63, 72, 80][e]),
                        Some(f64::from([0, 8, 16, 25, 33, 41, 50][e])),
                    ),
                },
                _ => (e as f64, Some(f64::from([0, 5, 10, 15, 20, 25, 30][e]))),
            };
            let mut text = get(&format!("Skills.{name}.Text"))
                .replace("<SkillValue>", &y(v1.to_string()))
                .replace("<SkillLevel>", &y(e.to_string()))
                .replace("<N>", &y((2 + e as i32 + p.probe_bonus).to_string()));
            if let Some(v2) = v2 {
                text = text.replace("<SkillValue2>", &y(v2.to_string()));
            }
            if let Some(cost) = skill_cost(p, i) {
                // Между описанием и ценой следующего уровня нет пустой строки.
                text.push('\n');
                text.push_str(
                    &get("Skills.PointForNextLevel")
                        .replace("<PointForNextLevel>", &y(cost.to_string())),
                );
            }
            Some((
                format!("Bm.FormShip2.2Skill{}", i + 1),
                get(&format!("Skills.{name}.Name")),
                text,
            ))
        }
        CardSrc::Forsage => Some((
            "Bm.FormShip2.2ForsageIcon".into(),
            get("ShipInfo.Forsage.Name"),
            get("ShipInfo.Forsage.Text").replace("<br>", "\n"),
        )),
        CardSrc::AddInfo(k) => {
            let a = p.add_info.get(k)?;
            Some((
                format!("Bm.FormShip2.2AI_{}L", a.icon),
                a.name.clone(),
                a.text.replace("<br>", "\n"),
            ))
        }
    }
}

/// Ссылка особых сведений скриптов строки панели доп. сведений под мышью — событие 49 ей; прочие источники — `None`.
pub fn info_ref(p: &PilotInfo, src: CardSrc) -> Option<u32> {
    match src {
        CardSrc::AddInfo(k) => p.add_info.get(k).map(|a| a.info).filter(|&i| i != 0),
        _ => None,
    }
}

/// Карточка `RankWnd` по источнику `src` (`None` — спрятать): заголовок 57,239,255 в 60,10 шириной `ш − 72`,
/// описание в 16,65 на `ш − 28`, картинка по центру места 12,10 43×43 без масштаба; размер — правило карточки `2Simple`
/// ([`super::infoship::std_size`]); правый край — `680 + ΔW div 2`, верх — `max(10, верх − высота div 3 − 60)`.
/// `measure(текст, ширина)` — (строк, высота строки) `Font.2Small`. `scan` — экран сканера.
pub fn fill_card(
    f: &mut Form,
    src: Option<(CardSrc, Rect)>,
    p: &PilotInfo,
    scan: bool,
    lang: &dyn Fn(&str) -> Option<String>,
    frame: &super::shop_form::Frame<'_>,
    measure: &super::shop_form::Measure<'_>,
) {
    let Some(win) = f.find("RankWnd") else {
        return;
    };
    f.clear_added_of(win);
    let card = src.and_then(|(s, r)| {
        let mut t = card_text(s, p, lang)?;
        if scan && p.pirate && matches!(s, CardSrc::Rank) {
            t.2 = scan_pirate_text(p, lang);
        }
        Some((t, r))
    });
    let Some(((img, name, text), r)) = card else {
        f.nodes[win].active = false;
        f.relayout();
        return;
    };
    let plain = super::infoship::plain(&text);
    let (w, h) = super::infoship::std_size(&|tw| {
        let (n, lh) = measure(&plain, tw);
        n * lh
    });
    f.set_text("RankName", &super::infoship::card_name(&name));
    f.move_to("RankName", 60, 10);
    f.resize("RankName", w - 72, 43);
    f.set_text("RankText", &text);
    f.move_to("RankText", 16, 65);
    f.resize("RankText", w - 28, h - 80);
    if let Some((_, _, iw, ih)) = frame(&img) {
        let (iw, ih) = (iw as i32, ih as i32);
        let id = f.add_child(
            win,
            Kind::Image,
            Rect::new(12 + (43 - iw) / 2, 10 + (43 - ih) / 2, iw, ih),
            7.0,
        );
        f.nodes[id].p.insert("Image".into(), format!("GI,{img}"));
    }
    let (x, y) = if matches!(src, Some((CardSrc::Forsage, _))) {
        super::shop_form::tip_position(
            super::settings::live().dynamic_tips_pos,
            (r.x - 10, r.y + r.h + 10),
        )
    } else {
        (
            680 + (f.size.0 - 1024) / 2 - w,
            (r.y - r.h / 3 - 60).max(10),
        )
    };
    f.nodes[win].size = (w, h);
    let pa = f.nodes[win].parent.map_or((0, 0), |q| f.nodes[q].abs);
    f.nodes[win].pos = (x - pa.0, y - pa.1);
    f.nodes[win].active = true;
    f.relayout();
}

/// Высота строки `PanelAddInfo`: значок 25×20 (HD).
const ADD_ROW: i32 = 20;

/// Метка узлов полосы панели доп. сведений (`MvSbAddInfo…`).
const ADD_TAG: &str = "AddInfo";

/// Панель доп. сведений `PanelAddInfo`: строка — значок `Bm.FormShip2.2AI_<n>` 25×20 и название
/// мелким шрифтом, с переносом и местом для значка в первой строке. RankWnd работает по card_src_at. Пересборка —
/// прокрутка в начало, кроме пересборки по сообщению сервера с теми же данными ([`keep_add_info`]); полосу
/// ставит первый кадр ([`add_info_tick`]).
fn fill_add_info(f: &mut Form, p: &PilotInfo) {
    let Some(panel) = f.find("PanelAddInfo") else {
        return;
    };
    f.clear_added_of(panel);
    let sig: String = (p.add_info.iter())
        .map(|a| format!("{}\t{}\n", a.icon, a.name))
        .collect();
    let n = &mut f.nodes[panel].p;
    let kept = n.remove("MvKeep").is_some();
    let top = match n.insert("MvInfoSig".into(), sig.clone()) {
        Some(old) if kept && old == sig => n.get("MvTop").and_then(|v| v.parse().ok()).unwrap_or(0),
        _ => 0,
    };
    let w = f.nodes[panel].size.0;
    let fonts = (!p.add_info.is_empty()).then(layout_fonts).flatten();
    let font = fonts.as_ref().and_then(|fonts| fonts.small.as_deref());
    let mut y = 0;
    for (k, a) in p.add_info.iter().enumerate() {
        let title = format!(
            "<Object={},25,20,0>{}",
            a.icon,
            a.name.replace("<br>", "\n")
        );
        let height = font.map_or(ADD_ROW, |ft| {
            super::info::extent(ft, &title, w).max(ADD_ROW) + 2
        });
        let id = f.add_child(panel, Kind::Image, Rect::new(0, y, 25, 20), 1.0);
        f.nodes[id]
            .p
            .insert("Image".into(), format!("GI,Bm.FormShip2.2AI_{}", a.icon));
        f.nodes[id].name = format!("MvAddInfoI{k}");
        f.nodes[id].p.insert("MvY".into(), y.to_string());
        let id = f.add_child(panel, Kind::Label, Rect::new(0, y, w, height), 1.0);
        let n = &mut f.nodes[id];
        n.name = format!("MvAddInfo{k}");
        n.p.insert("MvY".into(), y.to_string());
        n.text = title.lines().map(str::to_string).collect();
        y += height;
        for (key, v) in [
            ("Font", "Font.2Small"),
            ("TextColor", "0,0,0"),
            ("AlignX", "Left"),
            ("AlignY", "Top"),
            ("WordWrap", "True"),
        ] {
            n.p.insert(key.into(), v.into());
        }
    }
    let line = font.map_or(ADD_ROW, |ft| ft.line_height());
    let n = &mut f.nodes[panel];
    for (key, v) in [
        ("MvContent", y),
        ("MvTop", top),
        ("MvLine", line),
        ("MvDirty", 1),
    ] {
        n.p.insert(key.into(), v.to_string());
    }
}

/// Следующая пересборка панели доп. сведений — не действие игрока, а сообщение сервера с теми же данными: тот же список
/// остаётся там, где его прокрутили.
pub fn keep_add_info(f: &mut Form) {
    if let Some(panel) = f.find("PanelAddInfo") {
        f.nodes[panel].p.insert("MvKeep".into(), "True".into());
    }
}

/// Шаг строки и страницы.
type Steps = (i32, i32);

/// Размер картинки по ключу (`Res::frame`).
type Frame<'a> = &'a dyn Fn(&str) -> Option<(i32, i32, u32, u32)>;

/// Панель доп. сведений: узел, высота окна, содержимого и сдвиг; шаг — строка мелкого шрифта, страница — высота
/// панели.
fn add_info_dims(f: &Form) -> Option<(usize, (i32, i32, i32), Steps)> {
    let panel = f.find("PanelAddInfo")?;
    let n = &f.nodes[panel];
    if !n.active {
        return None;
    }
    let num = |k: &str| n.param(k).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
    let view = n.size.1;
    Some((
        panel,
        (view, num("MvContent"), num("MvTop")),
        (num("MvLine").max(1), view),
    ))
}

/// Сдвиг строк на `top` (в пределах) и внешняя полоса по `RectBarY` панели от её родителя. Содержимое не выше панели — полосы нет.
fn add_info_apply(f: &mut Form, top: i32, frame: Frame<'_>) {
    let Some((panel, (view, content, _), _)) = add_info_dims(f) else {
        return;
    };
    let top = top.clamp(0, (content - view).max(0));
    let n = &mut f.nodes[panel];
    n.p.insert("MvTop".into(), top.to_string());
    n.p.remove("MvDirty");
    let rect = n
        .param("RectBarY")
        .map(crate::forms::build::ints)
        .filter(|v| v.len() >= 4)
        .map_or((265, 399, 282, 542), |v| (v[0], v[1], v[2], v[3]));
    let style = n
        .param("StyleBarY")
        .map(|s| s.trim().trim_start_matches("Style.ScrollBar.").to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "2V1".into());
    let Some(parent) = n.parent else {
        return;
    };
    for c in &mut f.nodes {
        if c.parent == Some(panel)
            && let Some(y) = c.param("MvY").and_then(|v| v.parse::<i32>().ok())
        {
            c.pos.1 = y - top;
        }
    }
    super::textscroll::bar_styled(
        f,
        parent,
        rect,
        (view, content, top),
        frame,
        ADD_TAG,
        &style,
    );
}

/// Нажатие над полосой панели доп. сведений: кнопка — строка, дорожка — страница, сразу и с повтором; бегунок
/// тащится. `true` — полоса взяла мышь.
pub fn add_info_down(f: &mut Form, sb: &mut super::textscroll::Sb, frame: Frame<'_>) -> bool {
    let Some((_, (_, _, top), steps)) = add_info_dims(f) else {
        return false;
    };
    let Some(d) = sb.down(f, ADD_TAG, top, steps) else {
        return false;
    };
    add_info_apply(f, top + d, frame);
    super::textscroll::look(f, ADD_TAG, sb);
    true
}

/// Колесо над панелью доп. сведений — 5 высот строки.
pub fn add_info_wheel(f: &mut Form, down: bool, frame: Frame<'_>) {
    if let Some((_, (_, _, top), (line, _))) = add_info_dims(f) {
        add_info_apply(f, top + if down { 5 * line } else { -5 * line }, frame);
    }
}

/// Кадр: полоса после пересборки, повтор нажатия, таскание бегунка, картинки частей.
pub fn add_info_tick(f: &mut Form, sb: &mut super::textscroll::Sb, now: u64, frame: Frame<'_>) {
    let Some((panel, dims, steps)) = add_info_dims(f) else {
        return;
    };
    if f.nodes[panel].param("MvDirty").is_some() {
        add_info_apply(f, dims.2, frame);
    }
    if let Some(t) = sb.tick(f, ADD_TAG, now, dims, steps) {
        add_info_apply(f, t, frame);
    }
    super::textscroll::look(f, ADD_TAG, sb);
}

/// Звание на экране сканера не по званию пилота: `n` ключа `Bm.FormRating2.2Rank<n>`
/// по графике — руины (любая станция) и боссы (`Ruins.*`) 7, транклюкатор 4; доминатор `Ship.<серия>.<буква><вид>`
/// — по виду: Эквентор (1) 5, Ургант (2) 4, Смерш (3) 3, Менок (4) 2, Штип (5) 1, Бертор (6) 7, Клиг (7) 1. Прочие —
/// `None` (звание пилота).
pub fn scan_rank(graph: &str) -> Option<u32> {
    if graph.starts_with("Ruins.") {
        return Some(7);
    }
    if graph == "Ship.Tranclucator" {
        return Some(4);
    }
    let rest = graph.strip_prefix("Ship.")?;
    let (series, kind) = rest.split_once('.')?;
    if !matches!(series, "Blazer" | "Keller" | "Terron") {
        return None;
    }
    let k: u32 = kind.get(1..)?.parse().ok()?;
    [5, 4, 3, 2, 1, 7, 1]
        .get(usize::try_from(k).ok()?.checked_sub(1)?)
        .copied()
}

pub fn scan_fixed_rank(s: &mv_proto::ScanView) -> Option<u32> {
    match &s.identity {
        Some(i) => i.fixed_rank.map(u32::from),
        None => scan_rank(&s.pilot.graph),
    }
}

/// Правая панель экрана сканера: как у экрана корабля, но у не рейнджера вместо характера —
/// название вида, у пирата вместо звания `RankI` — пиратское `RankI2` (`Bm.FormShip2.PRank<n + 1>`), кнопок «+» нет;
/// `IDef` — «защита% + броня». Вид и особое звание определяет мир. Для старого снимка без этих полей
/// остаётся разбор графики ([`scan_rank`]). Портрет и анимация заполняются как у своего корабля.
pub fn fill_scan(
    f: &mut Form,
    s: &mv_proto::ScanView,
    lang: &dyn Fn(&str) -> Option<String>,
    main: &dyn Fn(&str) -> Option<String>,
) {
    let p = &s.pilot;
    fill_ship(f, p, lang, main);
    f.set_active("Forsage", s.slots.forsage);
    // Лицо −1 (пираты, транспорты, военные мира) — портрета капитана нет.
    f.set_active("CaptainI", p.face >= 0 || p.graph == "Ship.Tranclucator");
    let kind = p.graph.trim_start_matches("Ship.");
    if let Some(identity) = &s.identity {
        if let Some(text) = &identity.kind {
            f.set_text("CharName", text);
        }
        if !s.name.is_empty() {
            let name = s
                .name
                .strip_suffix(&p.char_name)
                .and_then(|prefix| prefix.strip_suffix(' '))
                .filter(|_| !p.char_name.is_empty())
                .map(|prefix| format!("{prefix}\n{}", p.char_name));
            f.set_text("ShipName", name.as_deref().unwrap_or(&s.name));
        }
    } else if !p.graph.ends_with(".Ranger") {
        f.set_text(
            "CharName",
            &lang(&format!("ShipType.{kind}")).unwrap_or_default(),
        );
    }
    let rank = scan_fixed_rank(s);
    let pirate = rank.is_none()
        && if s.identity.is_some() {
            p.pirate
        } else {
            kind.contains("Pirate")
        };
    f.set_active("RankI", !pirate);
    if let Some(n) = rank {
        f.set_image("RankI", &format!("Bm.FormRating2.2Rank{n}"));
    }
    if pirate {
        f.set_image(
            "RankI2",
            &format!("Bm.FormShip2.PRank{}", u32::from(p.pirate_rank) + 1),
        );
    }
    f.set_active("RankI2", pirate);
    // У сканера «+» звания нет.
    f.set_active("RankAdd", false);
    f.set_active("RankAdd2", false);
    for i in 0..6 {
        f.set_active(&format!("Skill{i}Add"), false);
    }
    f.set_text("IDef", &format!("{}% + {}", s.defense, s.armor));
    f.relayout();
}

/// Свой корабль на месте 0 ангара: портрет `SE.<графика>.2ImageP`, не больше 128, центром масс
/// непрозрачных точек в точке места.
pub fn fill_hangar_ship(f: &mut Form, p: &PilotInfo, main: &dyn Fn(&str) -> Option<String>) {
    let Some(key) = ship_portrait(p, main) else {
        return;
    };
    place_ship(f, "Ship0", Some(&key), 128);
}

/// Место запоминает корабль, даже когда список сдвинулся или ангар открыли заново.
/// Новым достаются только свободные места. Ноль — ждём, пока растает ушедший корабль.
pub fn hangar_places(
    ships: &[mv_proto::HangarShip],
    priority: &[usize; 8],
    slots: &mut [Option<mv_proto::ShipId>; 8],
    fade: &[(Option<String>, i32); 9],
) -> [usize; 8] {
    for slot in slots.iter_mut() {
        if slot.is_some_and(|id| !ships.iter().any(|s| s.id == id)) {
            *slot = None;
        }
    }
    let mut places = [0; 8];
    for (place, ship) in places.iter_mut().zip(ships) {
        if let Some(i) = slots.iter().position(|&id| id == Some(ship.id)) {
            *place = i + 1;
        } else if let Some(&k) = priority
            .iter()
            .find(|&&k| slots[k - 1].is_none() && fade[k].0.is_none())
        {
            slots[k - 1] = Some(ship.id);
            *place = k;
        }
    }
    places
}

/// Корабли 1…8 ангара: `i`-й корабль списка — на месте
/// `order[i]` ([`hangar_places`]); портрет `SE.<графика>.2ImageP`, не больше [`hangar_side`] (у доминатора — с
/// коэффициентом [`dominator_scale`]), центр масс непрозрачных точек — в точке места; проявление и таяние —
/// [`hangar_fade`].
pub fn fill_hangar_others(
    f: &mut Form,
    ships: &[mv_proto::HangarShip],
    order: &[usize; 8],
    main: &dyn Fn(&str) -> Option<String>,
) {
    for k in 1..=8usize {
        let ship = order
            .iter()
            .position(|&p| p == k)
            .and_then(|i| ships.get(i));
        let key = ship.and_then(|s| {
            let v = main(&format!("Data.SE.{}.2ImageP", s.graph))?;
            Some(v.rsplit(',').next().unwrap_or(&v).trim().to_string())
        });
        let scale = ship
            .and_then(|s| s.dominator)
            .map_or(1.0, |(kind, series)| dominator_scale(kind, series));
        let fit = (hangar_side(k) as f32 * scale).round() as i32;
        place_ship(f, &format!("Ship{k}"), key.as_deref(), fit);
    }
}

/// Проявление и таяние кораблей ангара: прозрачность ±10 каждые 20 мс, 0 → 255 → 0. У мест
/// 1…8 — показанная картинка: сменилась или появилась при открытом ангаре (прилетел корабль) — с 0; место опустело
/// (корабль улетел или погиб) — прежняя картинка тает до 0 (метка `MvGone`, её снимает новый корабль места). `t == 0`
/// — открыли ангар без анимации, корабли видны сразу. При обычном входе время задаёт открытие ангара.
/// Возвращает число шагов.
pub fn hangar_fade(
    f: &mut Form,
    st: &mut [(Option<String>, i32); 9],
    t: &mut u64,
    now: u64,
) -> i32 {
    let fresh = *t == 0;
    if fresh {
        *t = now;
    }
    let steps = fade_tick(t, now);
    // Место 0 — свой корабль: прозрачность ведёт PlanetUi, в том числе при возврате из трюма.
    for (k, (shown, a)) in st.iter_mut().enumerate().skip(1) {
        let name = format!("MvShip{k}");
        let Some(id) = f.nodes.iter().rposition(|n| n.name == name) else {
            *shown = None;
            continue;
        };
        let n = &mut f.nodes[id];
        let gone = n.p.contains_key("MvGone");
        let img = if n.active && !gone {
            n.param("Image").map(str::to_string)
        } else {
            None
        };
        if fresh {
            *shown = img.clone();
            *a = 255;
        }
        let (alpha, draw) = fade_step(shown, a, img, steps);
        match draw {
            Some(im) if gone || !n.active => {
                n.active = true;
                n.p.insert("Image".into(), im);
                n.p.insert("MvGone".into(), "1".into());
            }
            None if gone => {
                n.active = false;
                n.p.remove("MvGone");
            }
            _ => {}
        }
        n.p.insert("MvAlpha".into(), format!("{alpha:.3}"));
    }
    steps
}

/// За один проход — один шаг, без догона после задержки.
fn fade_tick(last: &mut u64, now: u64) -> i32 {
    if now.saturating_sub(*last) < 20 {
        return 0;
    }
    *last = now;
    1
}

/// Шаг одного места: картинка `img` сменилась или появилась — прозрачность с 0, дальше +10 за шаг до 255;
/// место опустело (`img = None`) — прежняя картинка тает, −10 за шаг до 0. Возвращает долю 0…1 и картинку, которую
/// рисовать (`None` — ничего).
pub fn fade_step(
    shown: &mut Option<String>,
    a: &mut i32,
    img: Option<String>,
    steps: i32,
) -> (f32, Option<String>) {
    if img.is_none() && shown.is_some() {
        *a = (*a - 10 * steps).max(0);
        if *a == 0 {
            *shown = None;
        }
    } else {
        if *shown != img {
            *shown = img;
            *a = 0;
        }
        // Пустое место — прозрачность 0.
        *a = if shown.is_some() {
            (*a + 10 * steps).min(255)
        } else {
            0
        };
    }
    (*a as f32 / 255.0, shown.clone())
}

/// Наибольший размер портрета на месте `k` ангара: 128 у места 0, 100 у мест 1…3, 80 у мест 4…8.
pub fn hangar_side(k: usize) -> i32 {
    match k {
        0 => 128,
        1..=3 => 100,
        _ => 80,
    }
}

/// Коэффициент наибольшего размера портрета доминатора в ангаре: по серии (0 — Блазер, 1 — Келлер,
/// 2 — Террон) и виду 0…7; прочее — 1.
pub fn dominator_scale(kind: u8, series: u8) -> f32 {
    const T: [[f32; 8]; 3] = [
        [1.0, 1.1, 1.1, 0.7, 0.7, 0.3, 1.0, 0.5],
        [1.0, 1.2, 0.9, 0.9, 0.8, 0.7, 1.0, 0.5],
        [1.0, 1.1, 0.9, 0.7, 0.6, 0.5, 1.0, 0.5],
    ];
    T.get(usize::from(series))
        .and_then(|r| r.get(usize::from(kind)))
        .copied()
        .unwrap_or(1.0)
}

/// Порядок мест 1…8 ангара: 11 обменов случайных пар интерфейсным случайным числом (`rand(n)` — `0…n−1`);
/// в этом порядке заполняются свободные места. На мир не влияет.
pub fn hangar_order(rand: &mut dyn FnMut(u32) -> u32) -> [usize; 8] {
    let mut o = [1, 2, 3, 4, 5, 6, 7, 8];
    for _ in 0..11 {
        let (a, b) = (rand(8) as usize, rand(8) as usize);
        o.swap(a, b);
    }
    o
}

/// Портрет корабля в месте `slot` ангара (центр — точка места; буфер места начинается в этой точке, поэтому картинка —
/// в его родителе); `key = None` — место пустое.
fn place_ship(f: &mut Form, slot: &str, key: Option<&str>, fit: i32) {
    let name = format!("Mv{slot}");
    let Some((parent, (x, y), depth)) = f.find(slot).and_then(|s| {
        let n = &f.nodes[s];
        n.parent.map(|p| (p, n.pos, n.depth))
    }) else {
        return;
    };
    const SIDE: i32 = 164;
    let r = crate::forms::Rect::new(x - SIDE / 2, y - SIDE / 2, SIDE, SIDE);
    let found = f
        .nodes
        .iter()
        .rposition(|n| n.name == name && n.parent == Some(parent));
    let Some(key) = key else {
        if let Some(id) = found {
            f.nodes[id].active = false;
        }
        return;
    };
    let id = match found {
        Some(id) => id,
        None => {
            let id = f.add_child(parent, crate::forms::Kind::Image, r, depth);
            f.nodes[id].name = name;
            id
        }
    };
    let n = &mut f.nodes[id];
    n.pos = (r.x, r.y);
    n.active = true;
    n.p.insert("Image".into(), format!("GI,{key}"));
    n.p.insert("MvFit".into(), fit.to_string());
    n.p.insert("MvMass".into(), "1".into());
    n.p.remove("MvGone");
    f.relayout();
}

/// Портрет своего корабля на торговле: `GraphBufCaptain` — `2ImageP`, вписанный в 52×52 с
/// сохранением сторон, по центру.
pub fn fill_goods_ship(f: &mut Form, p: &PilotInfo, main: &dyn Fn(&str) -> Option<String>) {
    // Рамки портретов: у места — `2PlanetL` (планета), у своего корабля — `2AllR`.
    f.set_image("ImageFace", "Bm.FormGoods2.2PlanetL");
    f.set_active("ImageFace", true);
    f.set_image("ImageCaptain", "Bm.FormGoods2.2AllR");
    f.set_active("ImageCaptain", true);
    let (Some(key), Some(buf)) = (ship_portrait(p, main), f.find("GraphBufCaptain")) else {
        return;
    };
    let (w, h) = f.nodes[buf].size;
    let id = match f
        .nodes
        .iter()
        .rposition(|n| n.name == "MvShipFace" && n.parent == Some(buf))
    {
        Some(id) => id,
        None => {
            let r = crate::forms::Rect::new(0, 0, w, h);
            let id = f.add_child(buf, crate::forms::Kind::Image, r, 0.0);
            f.nodes[id].name = "MvShipFace".into();
            id
        }
    };
    let n = &mut f.nodes[id];
    n.p.insert("Image".into(), format!("GI,{key}"));
    n.p.insert("MvFitAny".into(), "52".into());
    f.relayout();
}

/// Капитан на торговле и в ангаре: анимация поверх первого кадра, как на корабле; на торговле — ещё имя корабля.
pub fn fill_captain(f: &mut Form, p: &PilotInfo, lang: &dyn Fn(&str) -> Option<String>) {
    f.set_image("CaptainI", &captain_key(p));
    f.set_active("CaptainI", true);
    captain_anim(f, "CaptainA", &captain_key(p));
    f.set_active("CaptainA", p.face >= 0);
    f.set_text("NameCaptain", &ship_name(p, lang));
    f.set_text("CharCaptain", &character(p, lang));
}
