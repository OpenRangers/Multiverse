use super::settings::{WHEEL, image, label, set_img, slider_repeat, text_h, track_pos};
use super::textscroll::{self, Sb};
use crate::forms::{Event, Form, Kind, NodeId, Rect, build, res::Res};
use mv_media::aft::Font;
use std::collections::BTreeMap;
use std::sync::Arc;

const W: i32 = 569;
const SWITCH_X: i32 = W - 17 - 50;
const OPT_W: i32 = W - 50 - 17 - 10;
const SL_X: i32 = W - 199;
const TRACK_X: i32 = SL_X + 27;
const TRACK_W: i32 = 144;
const PLUS_X: i32 = TRACK_X + TRACK_W;
const NORMAL: &str = "205,205,205";
const PICKED: &str = "255,234,118";
const VALUE: &str = "255,240,100";
const HOT: &str = "255,166,0";
const BAR: (i32, i32, i32, i32) = (867, 50, 888, 578);
const TAG: &str = "Rules";
const NAMES: &str = "FormGameSet2.Extended.ParameterNames.";

/// Вид значения ползунка.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Show {
    /// 0 — «Авто», иначе `50 + round((p − 1)·6,25)` %; в файле — позиция − 1.
    Auto,
    /// `50 + round(p·6,25)` % (8 → 100 %).
    Pct,
    /// Число.
    Num,
    /// `p` %.
    Percent,
}

#[derive(Clone, Copy, Debug)]
enum Ui {
    /// Ползунок 0…max.
    Slider(i32, Show),
    /// Варианты: окончания ключей подписей (`<подпись><окончание>`), значение — номер.
    Radio(&'static [&'static str]),
}

/// Пункт: ключ файла, имя подписи (`Extended.ParameterNames.*`), вкладка, вид, значение по умолчанию.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub key: &'static str,
    cap: &'static str,
    tab: usize,
    ui: Ui,
    def: i32,
}

const YN: &[&str] = &["No", "Yes"];

const fn sl(key: &'static str, tab: usize, max: i32, show: Show, def: i32) -> Rule {
    Rule {
        key,
        cap: key,
        tab,
        ui: Ui::Slider(max, show),
        def,
    }
}

const fn rd(key: &'static str, cap: &'static str, tab: usize, o: &'static [&'static str]) -> Rule {
    Rule {
        key,
        cap,
        tab,
        ui: Ui::Radio(o),
        def: 0,
    }
}

/// Байты правил партии по значениям пунктов `vals` (порядок [`RULES`]) — см. [`Rules::party_bytes`].
pub fn party_bytes(vals: &[i32; 38], levels: &[u8; 8]) -> Vec<u8> {
    let mut b = vec![0u8; 44];
    b[0] = 1;
    for (i, r) in RULES.iter().enumerate() {
        if let Some(&(_, at)) = PARTY_BYTE.iter().find(|(k, _)| *k == r.key) {
            let auto = matches!(r.ui, Ui::Slider(_, Show::Auto));
            b[at] = match (auto, vals[i]) {
                (true, 0) if r.key == "PirateAggro" => 8 * levels[0],
                (true, 0) => levels.iter().sum(),
                (true, v) => (v - 1).clamp(0, 255) as u8,
                (false, v) => v.clamp(0, 255) as u8,
            };
        }
    }
    b
}

/// Ключ пункта → номер байта правил партии: 1…19 — сила, агрессия и появление
/// доминаторов, агрессия пиратов и коалиции, астероиды, урон звезды, доп. изобретения, акрин, дроп узлов, ценность дропа
/// в боях, ценность дропа, доли планет, доп. рейнджеры, прочность и урон в боях, терпимость к хламу; 20…34 — признаки;
/// 35 — рост корпуса; 36…38 — признаки.
pub const PARTY_BYTE: [(&str, usize); 38] = [
    ("KlingStrength", 1),
    ("KlingAggro", 2),
    ("KlingSpawn", 3),
    ("PirateAggro", 4),
    ("CoalAggro", 5),
    ("AsteroidMod", 6),
    ("SunDamageMod", 7),
    ("ExtraInventions", 8),
    ("AkrinMod", 9),
    ("NodeDropMod", 10),
    ("ABDropValueMod", 11),
    ("DropValueMod", 12),
    ("AgPlanets", 13),
    ("MiPlanets", 14),
    ("InPlanets", 15),
    ("ExtraRangers", 16),
    ("ABHitpointsMod", 17),
    ("ABDamageMod", 18),
    ("AITolerateJunk", 19),
    ("RndChaotic", 20),
    ("EqKnowledgeUnRestricted", 21),
    ("RuinsNearStars", 22),
    ("RuinsTargettingFull", 23),
    ("SpecialShipsInGame", 24),
    ("ZeroStartExp", 25),
    ("ABattleRoyale", 26),
    ("KlingRacialWeapons", 27),
    ("StartCenter", 28),
    ("MaxRangeMissiles", 29),
    ("OldHyper", 30),
    ("PirateNodes", 31),
    ("AIUseShops", 32),
    ("RuinsUseShop", 33),
    ("DuplicateArts", 34),
    ("HullGrowth", 35),
    ("ABChangeEq", 36),
    ("OldSpeedCalc", 37),
    ("OldMissileBonuses", 38),
];

/// Пункты в порядке списка.
pub const RULES: [Rule; 38] = [
    sl("KlingStrength", 0, 73, Show::Auto, 0),
    sl("KlingAggro", 0, 73, Show::Auto, 0),
    sl("KlingSpawn", 0, 73, Show::Auto, 0),
    sl("PirateAggro", 0, 73, Show::Auto, 0),
    sl("CoalAggro", 0, 24, Show::Pct, 8),
    sl("ExtraInventions", 0, 255, Show::Num, 0),
    sl("ExtraRangers", 0, 50, Show::Num, 0),
    rd("ZeroStartExp", "ZeroStartExp", 0, YN),
    rd("KlingRacialWeapons", "KlingRacialWeapons", 0, YN),
    rd("MaxRangeMissiles", "MaxRangeMissiles", 0, YN),
    rd(
        "HullGrowth",
        "HullGrowth",
        0,
        &["Normal", "Slow", "TechOnly"],
    ),
    sl("AsteroidMod", 1, 24, Show::Pct, 8),
    sl("SunDamageMod", 1, 24, Show::Pct, 8),
    Rule {
        cap: "PlanetsAg",
        ..sl("AgPlanets", 1, 10, Show::Num, 5)
    },
    Rule {
        cap: "PlanetsMi",
        ..sl("MiPlanets", 1, 10, Show::Num, 5)
    },
    Rule {
        cap: "PlanetsIn",
        ..sl("InPlanets", 1, 10, Show::Num, 5)
    },
    rd("StartCenter", "StartCenter", 1, YN),
    rd("RndChaotic", "Rnd", 2, &["Determined", "Chaotic"]),
    rd("RuinsNearStars", "RuinsPosition", 2, &["Normal", "Near"]),
    rd(
        "RuinsTargettingFull",
        "RuinsTargetting",
        2,
        &["Limited", "Full"],
    ),
    rd("RuinsUseShop", "RuinsUseShop", 2, YN),
    rd("SpecialShipsInGame", "SpecialShips", 2, YN),
    sl("AkrinMod", 2, 100, Show::Percent, 30),
    sl("NodeDropMod", 2, 24, Show::Pct, 8),
    rd(
        "EqKnowledgeUnRestricted",
        "EqKnowledge",
        2,
        &["Restricted", "UnRestricted"],
    ),
    sl("DropValueMod", 2, 24, Show::Pct, 8),
    sl("ABDropValueMod", 2, 24, Show::Pct, 8),
    sl("ABHitpointsMod", 2, 24, Show::Pct, 8),
    sl("ABDamageMod", 2, 24, Show::Pct, 8),
    rd("ABattleRoyale", "ABattleRoyale", 2, YN),
    rd("ABChangeEq", "ABChangeEq", 2, YN),
    sl("AITolerateJunk", 2, 50, Show::Num, 7),
    rd("OldHyper", "OldHyper", 2, YN),
    rd("PirateNodes", "PirateNodes", 2, YN),
    rd("AIUseShops", "AIUseShops", 2, YN),
    rd("DuplicateArts", "DuplicateArts", 2, YN),
    rd("OldSpeedCalc", "SpeedCalc", 2, &["NonLinear", "Linear"]),
    rd(
        "OldMissileBonuses",
        "MissileBonuses",
        2,
        &["Split", "NotSplit"],
    ),
];

/// Порядок ключей в блоке файла на чистом профиле.
const FILE_ORDER: [&str; 38] = [
    "KlingStrength",
    "KlingAggro",
    "KlingSpawn",
    "PirateAggro",
    "CoalAggro",
    "ExtraInventions",
    "ExtraRangers",
    "ZeroStartExp",
    "KlingRacialWeapons",
    "MaxRangeMissiles",
    "HullGrowth",
    "AsteroidMod",
    "SunDamageMod",
    "AgPlanets",
    "MiPlanets",
    "InPlanets",
    "StartCenter",
    "RndChaotic",
    "EqKnowledgeUnRestricted",
    "RuinsNearStars",
    "RuinsTargettingFull",
    "RuinsUseShop",
    "SpecialShipsInGame",
    "AkrinMod",
    "NodeDropMod",
    "DropValueMod",
    "ABDropValueMod",
    "ABHitpointsMod",
    "ABDamageMod",
    "ABattleRoyale",
    "ABChangeEq",
    "AITolerateJunk",
    "OldHyper",
    "PirateNodes",
    "AIUseShops",
    "DuplicateArts",
    "OldSpeedCalc",
    "OldMissileBonuses",
];

/// Значение пункта из строки файла.
fn read(r: &Rule, v: &str) -> Option<i32> {
    let v = v.trim();
    match r.ui {
        Ui::Radio(o) if o.len() == 2 => Some(i32::from(v.eq_ignore_ascii_case("true"))),
        Ui::Radio(o) => v
            .parse::<i32>()
            .ok()
            .map(|n| n.clamp(0, o.len() as i32 - 1)),
        Ui::Slider(max, show) => {
            let n = v.parse::<i32>().ok()?;
            Some(if show == Show::Auto { n + 1 } else { n }.clamp(0, max))
        }
    }
}

/// Строка файла для значения пункта.
fn write(r: &Rule, v: i32) -> String {
    match r.ui {
        Ui::Radio(o) if o.len() == 2 => if v != 0 { "True" } else { "False" }.into(),
        Ui::Slider(_, Show::Auto) => (v - 1).to_string(),
        _ => v.to_string(),
    }
}

/// Значение ползунка на экране и его цвет.
fn shown(show: Show, p: i32, auto: &str) -> (String, &'static str) {
    let pct = |x: f64| format!("{}%", 50 + (x * 6.25).round_ties_even() as i32);
    match show {
        Show::Auto if p == 0 => (auto.to_string(), VALUE),
        Show::Auto => (pct(f64::from(p - 1)), if p > 25 { HOT } else { VALUE }),
        Show::Pct => (pct(f64::from(p)), VALUE),
        Show::Num => (p.to_string(), VALUE),
        Show::Percent => (format!("{p}%"), VALUE),
    }
}

/// Бегунок от левого края списка (как у настроек: `x + 1 + round(143 · доля)`).
fn thumb_x(pos: i32, max: i32) -> i32 {
    let k = f64::from(pos.clamp(0, max.max(1))) / f64::from(max.max(1));
    TRACK_X + 1 + (f64::from(TRACK_W - 1) * k).round_ties_even() as i32
}

#[derive(Clone, Copy, Debug)]
struct SliderNodes {
    minus: NodeId,
    plus: NodeId,
    lit: NodeId,
    dim: NodeId,
    pol: NodeId,
    mark: NodeId,
}

#[derive(Clone, Debug)]
struct Row {
    item: usize,
    label: NodeId,
    opts: Vec<(NodeId, NodeId)>,
    slider: Option<SliderNodes>,
}

/// Панель тонкой настройки на форме `ML.GameSettings`.
pub struct Rules {
    pub vals: [i32; 38],
    /// Значения при открытии экрана: по ним — цвет надписей вариантов, выбор его не меняет.
    init: [i32; 38],
    tab: usize,
    rows: Vec<Row>,
    content: i32,
    scroll: i32,
    hover: Option<(usize, usize)>,
    sl_hover: Option<(usize, i32)>,
    sl_pressed: Option<(usize, i32)>,
    /// Когда следующий шаг удерживаемой кнопки ползунка.
    sl_next: Option<u64>,
    drag: Option<usize>,
    font: Option<Arc<Font>>,
    frames: BTreeMap<String, (i32, i32, u32, u32)>,
    sb: Sb,
    caps: Vec<String>,
    opts: Vec<Vec<String>>,
    auto: String,
    /// Панель открыта.
    pub shown: bool,
}

impl Rules {
    /// Значения — из строк блока `CustomRules` (`ключ`, `значение`); нет ключа — по умолчанию.
    pub fn open(res: &mut Res, block: &[(String, String)]) -> Self {
        let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
        let caps = RULES
            .iter()
            .map(|r| lang(&format!("{NAMES}{}", r.cap)))
            .collect();
        let opts = RULES
            .iter()
            .map(|r| match r.ui {
                Ui::Radio(o) => o
                    .iter()
                    .map(|s| lang(&format!("{NAMES}{}{s}", r.cap)))
                    .collect(),
                Ui::Slider(..) => vec![],
            })
            .collect();
        let auto = lang("FormGameSet2.Extended.HelpAuto");
        let mut vals = RULES.map(|r| r.def);
        for (i, r) in RULES.iter().enumerate() {
            if let Some(v) = block
                .iter()
                .find(|(k, _)| k == r.key)
                .and_then(|(_, v)| read(r, v))
            {
                vals[i] = v;
            }
        }
        Self {
            vals,
            init: vals,
            tab: 0,
            rows: vec![],
            content: 0,
            scroll: 0,
            hover: None,
            sl_hover: None,
            sl_pressed: None,
            sl_next: None,
            drag: None,
            font: res.font("Font.2Normal"),
            frames: ["Bm.SB.2V2_TopN", "Bm.SB.2V2_BottomN"]
                .iter()
                .filter_map(|k| res.frame(k).map(|r| (k.to_string(), r)))
                .collect(),
            sb: Sb::default(),
            caps,
            opts,
            auto,
            shown: false,
        }
    }

    /// Правила партии: 44 байта, байт 0 — «включены»; дальше 19 чисел,
    /// 15 признаков, рост корпуса, 3 признака и 5 нулей — по [`PARTY_BYTE`]. Ползунки доминаторов и пиратов — позиция
    /// − 1, позиция 0 («Авто») — сумма восьми уровней сложности `levels` (пираты — `8 · L0`); прочее — позиция или номер.
    pub fn party_bytes(&self, levels: &[u8; 8]) -> Vec<u8> {
        party_bytes(&self.vals, levels)
    }

    /// Строки блока `CustomRules` по пунктам: (ключ, значение).
    pub fn file_block(&self) -> Vec<(&'static str, String)> {
        FILE_ORDER
            .iter()
            .filter_map(|k| {
                let i = RULES.iter().position(|r| r.key == *k)?;
                Some((*k, write(&RULES[i], self.vals[i])))
            })
            .collect()
    }

    /// Открыть или закрыть панель: рейнджер, сложность и бонусы скрываются.
    pub fn show(&mut self, form: &mut Form, on: bool) {
        self.shown = on;
        for n in ["PanelChar", "PanelLevels", "PanelSkills"] {
            form.set_active(n, !on);
        }
        form.set_active("PanelExtended", on);
        if on {
            self.set_tab(form, self.tab);
        } else {
            form.relayout();
        }
    }

    fn set_tab(&mut self, form: &mut Form, t: usize) {
        self.tab = t;
        self.drag = None;
        self.sl_pressed = None;
        self.sl_next = None;
        self.scroll = 0;
        for k in 0..3 {
            if let Some(id) = form.find(&format!("ButGroup{k}")) {
                form.nodes[id].btn.down = k == t;
            }
        }
        self.build(form);
    }

    /// «Сбросить все»: по умолчанию, кроме «Размера корпусов».
    pub fn reset(&mut self, form: &mut Form) {
        for (i, r) in RULES.iter().enumerate() {
            if r.key != "HullGrowth" {
                self.vals[i] = r.def;
            }
        }
        self.restyle(form);
    }

    fn caption(&self, i: usize) -> (Vec<String>, Option<&'static str>) {
        let cap = &self.caps[i];
        match RULES[i].ui {
            Ui::Slider(_, show) => {
                let (v, c) = shown(show, self.vals[i], &self.auto);
                let t = format!("{cap} <color={c}>{v}</color>");
                (t.split("<br>").map(str::to_string).collect(), Some(c))
            }
            Ui::Radio(_) => (cap.split("<br>").map(str::to_string).collect(), None),
        }
    }

    fn build(&mut self, form: &mut Form) {
        form.clear_added("PanelSet");
        self.rows.clear();
        self.hover = None;
        self.sl_hover = None;
        let (Some(set), Some(font)) = (form.find("PanelSet"), self.font.clone()) else {
            return;
        };
        let list = form.add_child(set, Kind::Panel, Rect::new(0, 0, W, 0), 0.0);
        form.nodes[list].name = "MvRulesList".into();
        let mut y = 0;
        let items: Vec<usize> = (0..RULES.len())
            .filter(|&i| RULES[i].tab == self.tab)
            .collect();
        for (n, &i) in items.iter().enumerate() {
            if n > 0 {
                let l = image(form, list, "Line", Rect::new(0, y + 1, W, 14), 2.0);
                // Разделитель — во всю ширину списка повтором (снимок s13).
                form.nodes[l].p.insert("KindX".into(), "LeftFill".into());
                y += 16;
            }
            let (lines, _) = self.caption(i);
            let h = text_h(&font, &lines) + 4 + 1;
            let cap = label(
                form,
                list,
                &lines,
                Rect::new(0, y, W, h),
                "Left",
                "Top",
                NORMAL,
            );
            y += 2;
            let mut row = Row {
                item: i,
                label: cap,
                opts: vec![],
                slider: None,
            };
            match RULES[i].ui {
                Ui::Radio(_) => {
                    for name in self.opts[i].clone() {
                        let oh = (text_h(&font, std::slice::from_ref(&name)) + 4).max(17);
                        let sw = image(form, list, "SwitchN", Rect::new(SWITCH_X, y, 17, 17), 1.0);
                        let l = label(
                            form,
                            list,
                            std::slice::from_ref(&name),
                            Rect::new(1, y, OPT_W, oh),
                            "Right",
                            "CenterEx",
                            NORMAL,
                        );
                        row.opts.push((sw, l));
                        y += oh + 5;
                    }
                }
                Ui::Slider(..) => {
                    let mut im = |k: &str, x: i32, w: i32, kx: &str, depth: f64| {
                        let id = image(form, list, k, Rect::new(x, y, w, 20), depth);
                        form.nodes[id].p.insert("KindX".into(), kx.into());
                        id
                    };
                    row.slider = Some(SliderNodes {
                        minus: im("TrackLeftN", SL_X, 27, "Left", 1.0),
                        plus: im("TrackRightN", PLUS_X, 28, "Left", 1.0),
                        lit: im("TrackRight", TRACK_X, TRACK_W, "Left", 1.0),
                        dim: im("TrackLeft", TRACK_X, TRACK_W, "Right", 1.0),
                        pol: im("TrackPol", TRACK_X, 1, "Left", 0.5),
                        mark: im("TrackUp", TRACK_X, 7, "Left", 0.0),
                    });
                    y += 26;
                }
            }
            self.rows.push(row);
        }
        self.content = y;
        form.nodes[list].size.1 = y;
        self.restyle(form);
    }

    fn view_h(form: &Form) -> i32 {
        form.find("PanelSet")
            .map_or(524, |id| form.nodes[id].size.1)
    }

    /// Кружки, ползунки, подписи, прокрутка и полоса.
    fn restyle(&mut self, form: &mut Form) {
        let view = Self::view_h(form);
        self.scroll = self.scroll.clamp(0, (self.content - view).max(0));
        for (r, row) in self.rows.clone().iter().enumerate() {
            let v = self.vals[row.item];
            for (k, &(sw, l)) in row.opts.iter().enumerate() {
                let key = if v == k as i32 {
                    "SwitchD"
                } else if self.hover == Some((r, k)) {
                    "SwitchA"
                } else {
                    "SwitchN"
                };
                set_img(form, sw, key);
                let c = if self.init[row.item] == k as i32 {
                    PICKED
                } else {
                    NORMAL
                };
                form.nodes[l].p.insert("TextColor".into(), c.into());
            }
            if let (Some(s), Ui::Slider(max, _)) = (row.slider, RULES[row.item].ui) {
                let t = thumb_x(v, max);
                let state = |side: i32, at_end: bool| {
                    if at_end {
                        "H"
                    } else if self.sl_pressed == Some((r, side)) && self.sl_hover == Some((r, side))
                    {
                        "D"
                    } else if self.sl_hover == Some((r, side)) {
                        "A"
                    } else {
                        "N"
                    }
                };
                set_img(form, s.minus, &format!("TrackLeft{}", state(-1, v <= 0)));
                set_img(form, s.plus, &format!("TrackRight{}", state(1, v >= max)));
                let y = form.nodes[s.lit].pos.1;
                form.nodes[s.lit].size.0 = t - TRACK_X;
                form.nodes[s.dim].pos = (t + 1, y);
                form.nodes[s.dim].size.0 = PLUS_X - t - 1;
                form.nodes[s.pol].pos = (t, y);
                form.nodes[s.mark].pos = (t - 3, y);
                form.nodes[row.label].text = self.caption(row.item).0;
            }
        }
        if let Some(list) = form.find("MvRulesList") {
            form.nodes[list].pos.1 = -self.scroll;
        }
        if let Some(panel) = form.find("PanelSet").and_then(|s| form.nodes[s].parent) {
            let frames = &self.frames;
            textscroll::bar_styled(
                form,
                panel,
                BAR,
                (view, self.content, self.scroll),
                &|k| frames.get(k).copied(),
                TAG,
                "2V2",
            );
        }
        textscroll::look(form, TAG, &self.sb);
        form.relayout();
    }

    fn option_at(&self, form: &Form, x: i32, y: i32) -> Option<(usize, usize)> {
        let view = form.find("PanelSet").map(|id| form.nodes[id].clip)?;
        if !view.has(x, y) {
            return None;
        }
        self.rows.iter().enumerate().find_map(|(r, row)| {
            row.opts
                .iter()
                .position(|&(sw, l)| form.nodes[sw].clip.has(x, y) || form.nodes[l].clip.has(x, y))
                .map(|k| (r, k))
        })
    }

    fn slider_btn_at(&self, form: &Form, x: i32, y: i32) -> Option<(usize, i32)> {
        self.rows.iter().enumerate().find_map(|(r, row)| {
            let s = row.slider?;
            if form.nodes[s.minus].clip.has(x, y) {
                Some((r, -1))
            } else if form.nodes[s.plus].clip.has(x, y) {
                Some((r, 1))
            } else {
                None
            }
        })
    }

    fn track_at(&self, form: &Form, x: i32, y: i32) -> Option<usize> {
        let view = form.find("PanelSet").map(|id| form.nodes[id].clip)?;
        if !view.has(x, y) {
            return None;
        }
        self.rows.iter().position(|row| {
            row.slider.is_some_and(|s| {
                let lit = &form.nodes[s.lit];
                Rect::new(lit.rect.x, lit.rect.y, TRACK_W, 20).has(x, y)
            })
        })
    }

    fn can_step(&self, r: usize, side: i32) -> bool {
        let Some(row) = self.rows.get(r) else {
            return false;
        };
        let v = self.vals[row.item];
        match RULES[row.item].ui {
            Ui::Slider(max, _) => (side < 0 && v > 0) || (side > 0 && v < max),
            Ui::Radio(_) => false,
        }
    }

    fn drag_to(&mut self, form: &mut Form, r: usize, x: i32) {
        let Some(row) = self.rows.get(r) else {
            return;
        };
        let Ui::Slider(max, _) = RULES[row.item].ui else {
            return;
        };
        let x0 = row.slider.map_or(0, |s| form.nodes[s.lit].rect.x);
        let v = track_pos(x - x0, 0, max);
        if v != self.vals[row.item] {
            self.vals[row.item] = v;
            self.restyle(form);
        }
    }

    fn sound(form: &mut Form, k: &str) {
        form.events.push(Event::Sound(format!("Sound.{k}")));
    }

    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        if let Some(r) = self.drag {
            self.drag_to(form, r, x);
            return;
        }
        // Увели мышь с нажатой кнопки ползунка — повтор кончается.
        if self.sl_pressed.is_some() && self.slider_btn_at(form, x, y) != self.sl_pressed {
            self.sl_pressed = None;
        }
        let h = self.option_at(form, x, y);
        let sb = self
            .slider_btn_at(form, x, y)
            .filter(|&(r, side)| self.can_step(r, side));
        if sb != self.sl_hover {
            Self::sound(
                form,
                if sb.is_some() {
                    "ButtonEnter"
                } else {
                    "ButtonLeave"
                },
            );
        }
        if (h, sb) != (self.hover, self.sl_hover) {
            self.hover = h;
            self.sl_hover = sb;
            self.restyle(form);
        }
    }

    /// Шаг кнопки ползунка; на краю кнопка запрещается — наведение с неё снято.
    fn slider_step(&mut self, form: &mut Form, (r, side): (usize, i32)) {
        if !self.can_step(r, side) {
            return;
        }
        self.vals[self.rows[r].item] += side;
        let (x, y) = form.mouse;
        self.sl_hover = self
            .slider_btn_at(form, x, y)
            .filter(|&(r, s)| self.can_step(r, s));
        self.restyle(form);
    }

    /// Нажатие (после формы): вкладка, вариант, кнопка и дорожка ползунка, полоса прокрутки.
    pub fn mouse_down(&mut self, form: &mut Form) {
        let (x, y) = form.mouse;
        if let Some(b) = form.hover
            && let Some(t) = form.nodes[b]
                .name
                .strip_prefix("ButGroup")
                .and_then(|t| t.parse::<usize>().ok())
                .filter(|&t| t < 3)
        {
            let name = form.nodes[b].name.clone();
            form.events.retain(|e| *e != Event::Click(name.clone()));
            if t == self.tab {
                form.nodes[b].btn.down = true;
            } else {
                self.set_tab(form, t);
            }
            return;
        }
        if let Some((r, k)) = self.option_at(form, x, y) {
            self.vals[self.rows[r].item] = k as i32;
            Self::sound(form, "ButtonClick");
            self.restyle(form);
            return;
        }
        if let Some((r, side)) = self.slider_btn_at(form, x, y) {
            if self.can_step(r, side) {
                self.sl_pressed = Some((r, side));
                self.sl_next = None;
                Self::sound(form, "ButtonClick");
                self.slider_step(form, (r, side));
            }
            return;
        }
        if let Some(r) = self.track_at(form, x, y) {
            self.drag = Some(r);
            self.drag_to(form, r, x);
            return;
        }
        if let Some(dy) = self
            .sb
            .down(form, TAG, self.scroll, (WHEEL, Self::view_h(form)))
        {
            self.scroll += dy;
            self.restyle(form);
        }
    }

    /// Отпускание: ползунок и полоса отпускают мышь.
    pub fn mouse_up(&mut self, form: &mut Form) {
        self.drag = None;
        self.sb.up();
        let (x, y) = form.mouse;
        if self.sl_pressed.take().is_some() {
            self.sl_hover = self
                .slider_btn_at(form, x, y)
                .filter(|&(r, s)| self.can_step(r, s));
        }
        self.restyle(form);
    }

    /// Колесо и кнопки полосы — 28 точек: две строки `Font.2Ranger`, а не шрифта списка.
    pub fn wheel(&mut self, form: &mut Form, lines: i32) {
        self.scroll -= lines * WHEEL;
        self.restyle(form);
    }

    /// Кадр: повтор нажатия полосы и кнопки ползунка, таскание бегунка.
    pub fn tick(&mut self, form: &mut Form, now: u64) {
        if let Some(b) = self.sl_pressed
            && slider_repeat(&mut self.sl_next, now)
        {
            self.slider_step(form, b);
        }
        let view = Self::view_h(form);
        if let Some(t) = self.sb.tick(
            form,
            TAG,
            now,
            (view, self.content.max(view), self.scroll),
            (WHEEL, view),
        ) {
            self.scroll = t;
            self.restyle(form);
        } else {
            textscroll::look(form, TAG, &self.sb);
        }
    }

    /// Состояние для журнала шагов: вкладка, прокрутка, значения, отличные от умолчания.
    pub fn state(&self) -> String {
        let diff: Vec<String> = RULES
            .iter()
            .zip(self.vals)
            .filter(|(r, v)| *v != r.def)
            .map(|(r, v)| format!("{}={}", r.key, write(r, v)))
            .collect();
        format!(
            "тонкая настройка: вкладка {}, прокрутка {}/{}{}",
            self.tab,
            self.scroll,
            self.content,
            if diff.is_empty() {
                String::new()
            } else {
                format!(", {}", diff.join(" "))
            }
        )
    }
}
