use crate::ai::view::{
    OWNER_DOMINATORS, OWNER_PIRATES, SIDE_COALITION, SIDE_DOMINATORS, SIDE_PIRATES, View, coalition,
};
use crate::model::*;
use crate::speed::{ENGINE, HULL, TANK};

/// Стоимость предмета в поиске: цена минус цена ремонта, не меньше 1, как в магазине.
fn search_cost(cfg: &crate::balance::Factors, it: &GearItem) -> u64 {
    crate::planetcmd::buy_price_with(cfg, it) as u64
}

/// Виды станций категории 10.
const STATION_TYPES: [&str; 7] = ["RC", "PB", "WB", "SB", "BK", "MC", "CB"];

/// Цена удачного поиска.
pub const SEARCH_PRICE: u32 = 3;
/// Предел выдачи вне центра рейнджеров.
pub const SEARCH_LIMIT: usize = 30;
/// Созвездие, которое поиск пропускает.
const SKIP_CONSTELLATION: u32 = 20;
/// Звёзды, которые пропускает поиск товаров.
const SKIP_GOODS_STARS: [StarId; 2] = [71, 72];

/// Виды записей выдачи.
pub mod kind {
    pub const STATION: u8 = 0;
    pub const SHIP: u8 = 1;
    pub const PLANET: u8 = 2;
    pub const STAR: u8 = 3;
    pub const ITEM: u8 = 4;
    pub const HULL: u8 = 5;
}

/// Исход поиска.
pub mod outcome {
    pub const NO_MONEY: u8 = 0;
    pub const NOTHING: u8 = 1;
    pub const FOUND: u8 = 2;
    pub const BROKEN: u8 = 3;
}

/// Запрос поиска.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchQuery {
    /// Категория 0…15 (0 — общий поиск по тексту).
    pub cat: u8,
    /// Текст `TextSearch`.
    pub text: String,
    /// Поля фильтров: имя узла и текст.
    pub fields: Vec<(String, String)>,
    /// Нажатые кнопки страницы фильтров.
    pub pressed: Vec<String>,
    /// `MaxSearchResult` клиента — берётся только в центре рейнджеров.
    pub limit: u32,
}

/// Запись выдачи.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchEntry {
    pub kind: u8,
    /// Заголовок плашки с метками цвета.
    pub title: String,
    /// Текст блока с метками цвета (`255,240,100` — имена и числа).
    pub text: String,
    /// Графика: корабль и станция — `graph` корабля, звезда — `graph` звезды, планета — `graph` планеты, предмет —
    /// «вид,номер картинки + 1,раса-изготовитель,вид корпуса[,ключ значка]».
    pub graph: String,
    /// Размер планеты (для рисования).
    pub size: i32,
    /// Эмблема `Bm.Race.Emblem.2<имя>` у правого края блока; пусто — без эмблемы.
    pub emblem: String,
    /// Корпус: места и есть ли место форсажа — для схемы мест у правого края; прочие — `None`.
    pub slots: Option<(crate::shipcmd::SlotCounts, bool)>,
    /// Ссылка «запомнить» `GOODS <n>`: планета — её id, станция с посадкой — id + 2³¹; прочие — 0.
    pub goods: u32,
}

/// Ответ поиска.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchReply {
    pub outcome: u8,
    pub entries: Vec<SearchEntry>,
}

const YELLOW: &str = "255,240,100";
const RED: &str = "255,0,0";

/// Имена рас по номеру (эмблемы `Race.Emblem.2<раса>`).
const EMBLEM_RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];

impl World {
    /// Поиск орудий: поправка к штатной дальности уровня ограничена параметром `MissileRadius`.
    pub(crate) fn search_weapon_range(&self, it: &GearItem, extra: i64) -> i64 {
        let range = i64::from(it.range) + extra;
        if !self.missile_gun(it) {
            return range;
        }
        // У своего орудия модов обе дальности — из описания.
        let economy = &self.rules.balance.economy;
        let (fresh, missile) = match self.custom_of(it) {
            Some(c) => (
                crate::loot::custom_weapon_item(economy, c, it.tech, it.size, it.owner, it.id),
                c.missile_range.into(),
            ),
            None => (
                crate::loot::equipment_with(
                    (&self.rules.shop, economy),
                    crate::ai::shop::OFFER_WEAPON,
                    it.kind - 49,
                    i32::from(it.tech),
                    it.size,
                    it.owner,
                    it.id,
                ),
                crate::combat::weapon_param(self, it.kind, "MissileRadius", &[0.0; 18]),
            ),
        };
        let missile = missile.round_ties_even() as i64;
        (range - i64::from(fresh.range) + missile).min(missile)
    }

    /// Эмблема планеты — `<имя>` ключа `Race.Emblem.2<имя>`: особая фракция
    /// планеты, затем звезды; звезда под доминаторами — серия (`Blazer`, `Keller`, `Terron`);
    /// главная пиратская у пиратов — `PirateClan`, после захвата — герб владельца.
    /// Прочая пиратская — `PirateClan<раса жителей>`, иначе раса владельца, без владельца —
    /// `None`.
    pub fn planet_emblem(&self, pid: PlanetId) -> Option<String> {
        let p = self.planets.get(&pid)?;
        let st = self.stars.get(&p.star)?;
        for f in [&p.ai.faction_name, &st.ai.faction_name] {
            if !f.is_empty() {
                return Some(f.clone());
            }
        }
        if p.ai.faction || st.ai.faction {
            return None;
        }
        if st.ai.control[0] == SIDE_DOMINATORS {
            return ["Blazer", "Keller", "Terron"]
                .get(usize::from(st.ai.control[2]))
                .map(|s| s.to_string());
        }
        if p.ai.main_pirate && p.owner == OWNER_PIRATES {
            return Some("PirateClan".into());
        }
        let race = |r: i32| {
            usize::try_from(r)
                .ok()
                .and_then(|i| EMBLEM_RACES.get(i))
                .copied()
        };
        match p.owner {
            7 => race(p.race).map(|r| format!("PirateClan{r}")),
            o => Some(race(o).unwrap_or("None").to_string()),
        }
    }

    /// Картинка эмблемы планеты для окна звезды: правило — [`World::planet_emblem`], у особой
    /// фракции — ресурс её ключа (нет ключа — нет картинки).
    pub fn planet_emblem_image(&self, pid: PlanetId) -> Option<String> {
        let name = self.search_planet_emblem(pid)?;
        Some(match name.strip_prefix("resource:") {
            Some(key) => key.to_string(),
            None => format!("Bm.Race.Emblem.2{name}"),
        })
    }

    /// Описание планеты для карты: ключ — первое подходящее (главная
    /// пиратская, своя фракция звезды у обитаемой, по владельцу), строки ключа `:0…` через перевод строки, подстановки
    /// жёлтым; без оценки клада. У пиратской планеты, пока коалиция не побеждена, — красная строка
    /// `Planet.Civil.Info.TextPlanetControlledByPirates`. Своя фракция планеты — правило 2, звезды — 3 (имена — из
    /// сейва или скрипта).
    pub fn planet_map_text(&self, pid: PlanetId, me: &Ship) -> String {
        let mut s = self.planet_screen_text(pid, me);
        let coalition_defeated = self.ai.boss_turns.get(13).is_some_and(|d| *d != 0);
        let pirates =
            (self.planets.get(&pid)).is_some_and(|p| p.owner == OWNER_PIRATES && p.has_market());
        if pirates && !coalition_defeated {
            let red = self.sl("Planet.Civil.Info.TextPlanetControlledByPirates");
            if !red.is_empty() {
                s.push_str(&format!("\n<color=255,0,0>{red}</color>"));
            }
        }
        s
    }

    /// Описание планеты в варианте экрана планеты — без красной строки пиратов.
    fn planet_screen_text(&self, pid: PlanetId, me: &Ship) -> String {
        let Some(p) = self.planets.get(&pid) else {
            return String::new();
        };
        let st = self.stars.get(&p.star);
        let inhabited = p.has_market();
        let key = if p.ai.main_pirate {
            if p.owner == OWNER_PIRATES {
                "Planet.MainPiratePlanet.Info.TextAboutPlanet".to_string()
            } else {
                "Planet.MainPiratePlanet.Info.TextAboutPlanetAlt".to_string()
            }
        } else if inhabited && p.ai.faction && !p.ai.faction_name.is_empty() {
            format!("Planet.{}.Info.TextAboutPlanet", p.ai.faction_name)
        } else if let Some(f) = st
            .filter(|s| inhabited && s.ai.faction && !s.ai.faction_name.is_empty())
            .map(|s| s.ai.faction_name.clone())
        {
            format!("Planet.{f}.Info.TextAboutPlanet")
        } else if p.owner == 5 {
            "Planet.Kling.Info.TextAboutPlanet".to_string()
        } else if !inhabited {
            "Planet.NotCivil.Info.TextAboutPlanet".to_string()
        } else {
            "Planet.Civil.Info.TextAboutPlanet".to_string()
        };
        let text = self.lines_opt(&key).unwrap_or_default();
        let done = self.explored(me.id, pid);
        let cells = |i: usize| {
            let n = (i64::from(p.surface[i]) - i64::from(done[i / 2])).max(0);
            if n == 0 {
                "-".to_string()
            } else {
                y(&n.to_string())
            }
        };
        let who = if p.ai.main_pirate { p.owner } else { p.race };
        let race = usize::try_from(who)
            .ok()
            .and_then(|i| EMBLEM_RACES.get(i))
            .copied()
            .unwrap_or("None");
        let star_name = st.map_or("", |s| s.name.as_str());
        let relation = self
            .planet_relation_to(pid, me.id)
            .map(|r| {
                self.sl(&format!(
                    "Relations.Type.{}",
                    crate::infoship::relation_level(r).min(4)
                ))
            })
            .unwrap_or_default();
        text.replace("<Water>", &cells(0))
            .replace("<Land>", &cells(2))
            .replace("<Hill>", &cells(4))
            .replace("<Planet>", &y(&p.name))
            .replace("<Star>", &y(star_name))
            .replace("<Race>", &y(&self.sl(&format!("Race.Name.{race}"))))
            .replace(
                "<Population>",
                &y(&((f64::from(p.econ.population) / 1000.0).round_ties_even() as i64).to_string()),
            )
            .replace(
                "<Economy>",
                &y(&self.sl(&format!("Economy.Name.{}", p.econ.economy))),
            )
            .replace(
                "<Goverment>",
                &y(&self.sl(&format!("Goverment.Type.{}", p.econ.government))),
            )
            .replace("<Relation>", &y(&relation))
    }

    /// Эмблема звезды в выдаче: своя фракция — картинка из данных по имени фракции; под доминаторами — серия, под
    /// пиратами — `PirateClan`, под коалицией — `None`.
    fn star_emblem(&self, id: StarId) -> Option<String> {
        let st = self.stars.get(&id)?;
        if st.ai.faction {
            return self.search_faction_emblem(&st.ai.faction_name);
        }
        match st.ai.control[0] {
            SIDE_DOMINATORS => ["Blazer", "Keller", "Terron"]
                .get(usize::from(st.ai.control[2]))
                .map(|s| s.to_string()),
            SIDE_PIRATES => Some("PirateClan".into()),
            _ => Some("None".into()),
        }
    }

    fn search_faction_emblem(&self, faction: &str) -> Option<String> {
        let key = self.faction_emblem(faction)?;
        Some(match key.strip_prefix("Bm.Race.Emblem.2") {
            Some(suffix) => suffix.to_string(),
            None => format!("resource:{key}"),
        })
    }

    fn search_planet_emblem(&self, id: PlanetId) -> Option<String> {
        let p = self.planets.get(&id)?;
        let star = self.stars.get(&p.star)?;
        for name in [&p.ai.faction_name, &star.ai.faction_name] {
            if !name.is_empty() {
                return self.search_faction_emblem(name);
            }
        }
        self.planet_emblem(id)
    }

    /// Эмблема предмета: у корпуса нет (на её месте схема мест); своя фракция; у предмета доминаторов — серия;
    /// иначе изготовитель — раса, `PirateClan`, ничейный — `None`.
    fn search_item_emblem(&self, it: &GearItem) -> Option<String> {
        if it.kind == HULL {
            return None;
        }
        if !it.faction.is_empty() {
            return self.search_faction_emblem(&it.faction);
        }
        let name = match i32::from(it.owner) {
            OWNER_DOMINATORS => ["Blazer", "Keller", "Terron"]
                .get(usize::from(it.dom_series))
                .copied()
                .unwrap_or("Kling"),
            OWNER_PIRATES => "PirateClan",
            r => usize::try_from(r)
                .ok()
                .and_then(|i| EMBLEM_RACES.get(i))
                .copied()
                .unwrap_or("None"),
        };
        Some(name.to_string())
    }

    /// Текст записи звезды: сектор; контроль; положение и направление от звезды игрока — если это не она;
    /// «В системе идет сражение», если там бой.
    fn star_text(&self, id: StarId, me: &Ship) -> String {
        let st = &self.stars[&id];
        let mut lines = vec![self.sector_line(id)];
        let side = if st.ai.faction {
            Some(st.ai.faction_name.as_str()).filter(|name| !name.is_empty())
        } else {
            match st.ai.control[0] {
                SIDE_COALITION => Some("Coalition"),
                SIDE_DOMINATORS => Some("Dominators"),
                SIDE_PIRATES => Some("Pirates"),
                _ => None,
            }
        };
        // При отсутствии строки ControlledBy<фракция> в языковом файле получится пустая строка.
        lines.push(side.map_or_else(String::new, |k| {
            self.sl(&format!("FormInfo.StarInfo.ControlledBy{k}"))
        }));
        if id != me.star
            && let (Some(a), Some(b)) = (self.stars.get(&id), self.stars.get(&me.star))
        {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let dist = (dx * dx + dy * dy).sqrt().round_ties_even() as i64;
            lines.push(self.sl("FormInfo.StarInfo.RelativeLocation"));
            lines.push(
                self.sl("FormInfo.StarInfo.RelativeLocationDist")
                    .replace("<Dist>", &y(&dist.to_string())),
            );
            let h = clock_hour(dx, dy);
            let k = match h {
                1 => 0,
                2..=4 => 1,
                _ => 2,
            };
            lines.push(
                self.sl(&format!("FormInfo.StarInfo.RelativeLocationAngle{k}"))
                    .replace("<Angle>", &y(&h.to_string())),
            );
        }
        if st.ai.battle {
            lines.push(self.sl("FormInfo.StarInfo.BattleInSystem"));
        }
        lines.join("\n")
    }
}

impl World {
    /// Сводка предмета после цены: у видов 42…68 — «, » и показатели (`FormInfo.Equipment.<…>` со значением
    /// карточки магазина жёлтым); у снаряжения 43…68 и 73 — новой строкой надёжность по хрупкости.
    fn item_summary(&self, it: &GearItem) -> String {
        let v = View::new(self);
        let c = crate::card::view_card(&v, it);
        let adds = crate::card::module_adds(&v, it);
        let signed = |s: &str| {
            let color = if s.starts_with('-') {
                "255,0,0"
            } else {
                "0,255,0"
            };
            format!("<color={color}>{s}</color>")
        };
        let gun_add = |name: &str| {
            c.gun_add
                .iter()
                .find(|(n, _)| *n == name)
                .map_or_else(String::new, |(_, s)| signed(s))
        };
        let val = |label: &str| {
            c.stats
                .iter()
                .find(|s| s.label == label)
                .map_or(0, |s| s.value.round_ties_even() as i64)
        };
        let one = |key: &str, label: &str| {
            let (mm, special) = adds
                .iter()
                .find(|(n, _, _)| n == label)
                .map_or((0, 0), |(_, m, s)| (*m, *s));
            // Для сканера и защиты показатель карточки уже без обычного модуля.
            let value = val(label) - if label == "Percent" { 0 } else { i64::from(mm) };
            let mut text = y(&value.to_string());
            if (matches!(label, "Speed" | "Parsec") || key == "Defend")
                && let Some(level) = c
                    .stats
                    .iter()
                    .find(|s| s.label == label)
                    .and_then(|s| s.level)
            {
                let base = level.round_ties_even() as i64;
                if value != base {
                    let color = if value > base { "0,255,0" } else { "255,0,0" };
                    text = format!("<color={color}>{value}</color>");
                }
            }
            if mm != 0 {
                text.push_str(&signed(&format!("{mm:+}")));
            }
            if special != 0 {
                text.push_str(&format!("<color=255,167,84>{special:+}</color>"));
            }
            text.push_str(&gun_add(label));
            self.sl(&format!("FormInfo.Equipment.{key}"))
                .replace("<val>", &text)
        };
        let parts: Vec<String> = match it.kind {
            HULL => {
                let mut v = vec![
                    one("Protect", "HitProtect"),
                    format!(
                        "\n{}",
                        self.sl("FormInfo.Equipment.Susceptibility")
                            .replace("<FragilityE>", &y(&val("FragilityE").to_string()))
                            .replace("<FragilityS>", &y(&val("FragilityS").to_string()))
                            .replace("<FragilityM>", &y(&val("FragilityM").to_string()))
                    ),
                ];
                // У серийного — «Серия: <имя>» новой строкой.
                if let Some(name) = self.hull_series_name(it) {
                    v.push(format!(
                        "\n{}",
                        self.sl("FormInfo.Equipment.Series")
                            .replace("<val>", &y(&name))
                    ));
                }
                v
            }
            TANK => vec![one("Fuel", "Capacity")],
            ENGINE => vec![one("Speed", "Speed"), one("Jump", "Parsec")],
            45 => vec![one("Radar", "Radius")],
            46 => vec![one("Scaner", "Percent")],
            47 => vec![one("Droid", "RecoverHitPoints")],
            48 => vec![one("Hook", "PickUpSize"), one("HookRadius", "Radius")],
            49 => vec![one("Defend", "Percent")],
            k if (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&k) => {
                let (lo, hi) = (val("MinDamage"), val("MaxDamage"));
                let dmg = self.sl("FormInfo.Equipment.Damage");
                let top = format!("{}{}", y(&hi.to_string()), gun_add("Bonus"));
                let dmg = if self.gun_marks(it) & crate::combat_events::mark::NO_DELTA != 0 {
                    dmg.replace("<min>-<max>", &top)
                } else {
                    dmg.replace("<min>", &y(&lo.to_string()))
                        .replace("<max>", &top)
                };
                let mut v = vec![dmg, one("Radius", "Radius")];
                // Особый модуль без текста замены — «Модификация: <имя>» новой строкой.
                if let Some(t) = it.special.as_ref().and_then(|m| self.module_tpl(m))
                    && t.text_replace.is_empty()
                {
                    v.push(format!(
                        "\n{} {}",
                        self.sl("Items.Weapon.WSpecial"),
                        y(&t.name)
                    ));
                }
                v
            }
            _ => Vec::new(),
        };
        let mut s = String::new();
        if !parts.is_empty() {
            s.push_str(", ");
            // Строка восприимчивости корпуса — новой строкой, без «, » перед ней.
            s.push_str(&parts.join(", ").replace(", \n", "\n"));
        }
        if (43..=68).contains(&it.kind) || it.kind == 73 {
            const GRADES: [f64; 7] = [0.7, 0.8, 0.9, 1.0, 1.2, 1.4, 1.6];
            let f = c.fragility;
            let g = (0..GRADES.len())
                .min_by(|&a, &b| (GRADES[a] - f).abs().total_cmp(&(GRADES[b] - f).abs()))
                .unwrap_or(3);
            let word = self.sl(&format!("FormInfo.Equipment.QualityGrade{g}"));
            s.push('\n');
            s.push_str(
                &self
                    .sl("FormInfo.Equipment.Reliability")
                    .replace("<val>", &y(&word)),
            );
        }
        s
    }
}

/// «Часы» направления: азимут `θ` от найденной звезды к звезде игрока (0 — к меньшему `y`, по часовой),
/// `a = Round(θ) + 165` (≥ 360 — минус 360), `ч = a div 30 + 1`.
fn clock_hour(dx: f64, dy: f64) -> i64 {
    let mut t = dx.atan2(-dy).to_degrees();
    if t < 0.0 {
        t += 360.0;
    }
    let mut a = t.round_ties_even() as i64 + 165;
    if a >= 360 {
        a -= 360;
    }
    a / 30 + 1
}

fn y(s: &str) -> String {
    format!("<color={YELLOW}>{s}</color>")
}

/// Заголовок записи станции, корабля, планеты: `- имя -` в жёлтой метке, имя
/// внутри обёрнуто ею ещё раз. По этому тексту игра узнаёт заметку «запомнить».
fn title_of(name: &str) -> String {
    y(&format!("- {} -", y(name)))
}

/// Число из поля: цифры подряд, прочее пропускается; 0 — без ограничения.
pub fn field_num(s: &str) -> u64 {
    s.chars().filter(char::is_ascii_digit).fold(0u64, |a, c| {
        a.saturating_mul(10)
            .saturating_add(u64::from(c as u8 - b'0'))
    })
}

/// Текст поля: нижний регистр, края обрезаны.
fn field_text(s: &str) -> String {
    s.trim().to_lowercase()
}

/// Метки цвета и табуляции убраны — для сравнения строк.
pub(crate) fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out
}

const RACE_NAMES: [(&str, i32); 6] = [
    ("Maloc", 0),
    ("Peleng", 1),
    ("People", 2),
    ("Fei", 3),
    ("Gaal", 4),
    ("Pirate", OWNER_PIRATES),
];

/// Разобранный запрос.
struct Q<'a> {
    q: &'a SearchQuery,
    pre: String,
    /// Нажатые кнопки: их спрашивают у каждого предмета галактики.
    pressed: std::collections::HashSet<&'a str>,
}

impl<'a> Q<'a> {
    fn new(q: &'a SearchQuery, pre: String) -> Self {
        let pressed = q.pressed.iter().map(String::as_str).collect();
        Self { q, pre, pressed }
    }
}

impl Q<'_> {
    fn num(&self, name: &str) -> u64 {
        let key = format!("{}{name}", self.pre);
        self.q
            .fields
            .iter()
            .find(|(k, _)| *k == key)
            .map_or(0, |(_, v)| field_num(v))
    }

    fn text(&self, name: &str) -> String {
        let key = format!("{}{name}", self.pre);
        self.q
            .fields
            .iter()
            .find(|(k, _)| *k == key)
            .map_or_else(String::new, |(_, v)| field_text(v))
    }

    fn on(&self, name: &str) -> bool {
        let key = format!("{}{name}", self.pre);
        self.pressed.contains(key.as_str())
    }

    /// Набор рас `Р`: ненажатые гербы; пустой — пираты.
    fn races(&self) -> Vec<i32> {
        let v: Vec<i32> = RACE_NAMES
            .iter()
            .filter(|(n, r)| (self.q.cat != 11 || *r != OWNER_PIRATES) && !self.on(n))
            .map(|&(_, r)| r)
            .collect();
        if v.is_empty() { vec![OWNER_PIRATES] } else { v }
    }
}

/// Кандидат обхода.
#[derive(Clone, Copy)]
enum Cand<'a> {
    Star(StarId),
    Ship(ShipId),
    Planet(PlanetId),
    /// Предмет магазина: предмет и место (планета или станция).
    Item(&'a GearItem, Place),
}

#[derive(Clone, Copy)]
enum Place {
    Planet(PlanetId),
    Station(ShipId),
}

impl World {
    /// Строка `Lang.dat` или пусто.
    fn sl(&self, key: &str) -> String {
        self.lines_opt(key).unwrap_or_default()
    }

    fn sector_line(&self, star: StarId) -> String {
        self.sl("FormInfo.Sector")
            .replace("<SectorName>", &y(&self.sector_name(star)))
    }

    fn star_line(&self, star: StarId) -> String {
        let name = self.stars.get(&star).map_or("", |s| s.name.as_str());
        self.sl("FormInfo.Star").replace("<StarName>", &y(name))
    }

    /// Полное имя планеты: «Планета» и имя; главная пиратская — одно имя.
    fn planet_full(&self, p: &Planet) -> String {
        if p.ai.main_pirate {
            p.name.clone()
        } else {
            format!("{} {}", self.sl("Planet.Name"), p.name)
        }
    }

    /// Строки товаров: порядок показа, номер, имя (красное — запрещённое на планете), число, цены покупки и
    /// продажи игроком. `only` — номера (0…7 в порядке показа) товаров, которые выводятся.
    fn goods_lines(
        &self,
        market: &[MarketSlot; 8],
        banned: &dyn Fn(usize) -> bool,
        trade: usize,
        only: &dyn Fn(usize) -> bool,
    ) -> String {
        const SHOW: [usize; 8] = [0, 1, 5, 4, 3, 2, 6, 7];
        let mut out = String::new();
        for (i, &g) in SHOW.iter().enumerate() {
            if !only(i) {
                continue;
            }
            let slot = &market[g];
            let mut name = self.sl(&format!("Items.Goods.Name.{}", g + 1));
            if banned(g) {
                name = format!("<color={RED}>{name}</color>");
            }
            let sale = crate::ai::trade::sale_price_with(&self.rules.balance.factors, slot, trade);
            out.push_str(&format!(
                "\n<td=5><align=center>{}.</align><td=15>{name}<td=160><align=right>{}</align>\
                 <td=205><align=right>{}</align><td=215><align=center>/</align><td=255><align=right>{}</align>",
                i + 1,
                slot.count.max(0),
                slot.buy.max(1),
                sale.max(1)
            ));
        }
        out
    }

    /// Тот же навык с поправками здоровья, что и за прилавком.
    fn search_trade(&self, s: &Ship) -> usize {
        self.trade_skill(s) as usize
    }

    fn banned_on(&self, p: &Planet, g: usize, me: &Ship) -> bool {
        !crate::planetcmd::legal_for(p, g, me)
    }

    /// Значок в поиске. Для всей семёрки
    /// оборудования второе число — номер картинки плюс один. Уровень
    /// самого предмета и его характеристики при этом не меняются.
    fn search_item_graph(&self, it: &GearItem) -> String {
        let (icon, image) = match self.special_icon(it) {
            Some((_, Some(image))) => (None, image),
            Some((key, None)) => (Some(key), it.tech),
            None => (self.item_icon(it), it.tech),
        };
        let available = |key: &str| {
            self.resource_keys.is_empty() || self.resource_keys.contains(&format!("{key}i"))
        };
        let mut graph = format!("{},{},{},{}", it.kind, image, it.owner, it.hull_kind);
        // Старый клиент читает только числа и пропустит строковый ключ.
        if let Some(key) = icon.filter(|k| !k.contains(',') && available(k)) {
            graph.push(',');
            graph.push_str(&key);
        }
        graph
    }

    /// Запись по кандидату.
    fn search_entry(&self, c: Cand<'_>, me: &Ship) -> SearchEntry {
        match c {
            Cand::Star(id) => {
                let st = &self.stars[&id];
                let name = self
                    .sl("FormInfo.StarInfo.StarName")
                    .replace("<StarName>", &y(&st.name));
                let title = if name.is_empty() { y(&st.name) } else { name };
                SearchEntry {
                    slots: None,
                    goods: 0,
                    kind: kind::STAR,
                    title: format!("- {title} -"),
                    text: self.star_text(id, me),
                    graph: st.graph.clone(),
                    size: 0,
                    emblem: self.star_emblem(id).unwrap_or_default(),
                }
            }
            Cand::Ship(id) => {
                let s = self.search_ship(id);
                let mut text = format!("{}\n{}", self.sector_line(s.star), self.star_line(s.star));
                if let Some(p) = s.planet.and_then(|p| self.planets.get(&p)) {
                    text.push('\n');
                    text.push_str(
                        &self
                            .sl("FormInfo.Planet")
                            .replace("<PlanetName>", &y(&p.name)),
                    );
                }
                if s.ai.jailed() {
                    text.push('\n');
                    text.push_str(&self.sl("FormInfo.InPrison"));
                }
                let landing = s.is_station() && !s.ai.no_landing;
                if landing {
                    // Станция с посадкой — 8 строк товаров её рынка; с запретом посадки — запись корабля.
                    if let Some(m) = s.market.as_ref() {
                        let trade = self.search_trade(me);
                        text.push_str(&self.goods_lines(m, &|_| false, trade, &|_| true));
                    }
                }
                SearchEntry {
                    slots: None,
                    goods: if landing && s.market.is_some() {
                        s.id.wrapping_add(1 << 31)
                    } else {
                        0
                    },
                    kind: if s.is_station() {
                        kind::STATION
                    } else {
                        kind::SHIP
                    },
                    title: title_of(&self.card_name(s)),
                    text,
                    graph: s.graph.clone(),
                    size: 0,
                    emblem: String::new(),
                }
            }
            Cand::Planet(id) => {
                let p = &self.planets[&id];
                let mut text = format!("{}\n{}", self.sector_line(p.star), self.star_line(p.star));
                let about = self.planet_map_text(id, me);
                if !about.is_empty() {
                    text.push('\n');
                    text.push_str(&about);
                }
                let faction = self.stars.get(&p.star).is_some_and(|s| s.ai.faction);
                if (coalition(p.owner) || p.owner == OWNER_PIRATES) && !faction {
                    let trade = self.search_trade(me);
                    text.push_str(&self.goods_lines(
                        &p.econ.market,
                        &|g| self.banned_on(p, g, me),
                        trade,
                        &|_| true,
                    ));
                }
                SearchEntry {
                    slots: None,
                    goods: id,
                    kind: kind::PLANET,
                    title: title_of(&self.planet_full(p)),
                    text,
                    graph: p.graph.clone(),
                    size: p.size,
                    emblem: self.search_planet_emblem(p.id).unwrap_or_default(),
                }
            }
            Cand::Item(it, at) => {
                let where_ = match at {
                    Place::Planet(pid) => {
                        let p = &self.planets[&pid];
                        format!(
                            "{}\n{}\n{}",
                            self.sector_line(p.star),
                            self.star_line(p.star),
                            self.sl("FormInfo.Planet")
                                .replace("<PlanetName>", &y(&p.name))
                        )
                    }
                    Place::Station(sid) => {
                        let s = &self.ships[&sid];
                        format!(
                            "{}\n{}\n{}",
                            self.sector_line(s.star),
                            self.star_line(s.star),
                            y(&self.card_name(s))
                        )
                    }
                };
                let cost = self.sl("FormInfo.Equipment.Cost").replace(
                    "<val>",
                    &y(&search_cost(&self.rules.balance.factors, it).to_string()),
                ) + &self.item_summary(it);
                let name = plain(&self.item_name(it));
                SearchEntry {
                    kind: if it.kind == HULL {
                        kind::HULL
                    } else {
                        kind::ITEM
                    },
                    title: y(&format!(
                        "- {} [<color=0,255,0>{}</color>] -",
                        y(&name),
                        it.size
                    )),
                    text: format!("{where_}\n{cost}"),
                    graph: self.search_item_graph(it),
                    goods: 0,
                    slots: (it.kind == HULL).then(|| {
                        (
                            self.hull_slots(it),
                            crate::shopdata::hull_has_forsage(self, it, 0),
                        )
                    }),
                    size: it.size,
                    emblem: self.search_item_emblem(it).unwrap_or_default(),
                }
            }
        }
    }

    /// Подходит ли предмет к словам строки: каждое слово — подстрока названия без меток, имени серии корпуса или
    /// имени особого модуля орудия.
    fn item_words(&self, it: &GearItem, words: &[&str]) -> bool {
        let series = (it.kind == HULL)
            .then(|| self.hull_series_name(it))
            .flatten()
            .unwrap_or_default();
        let special = (it.special.as_ref())
            .filter(|_| (50..=68).contains(&it.kind))
            .and_then(|m| self.module_tpl(m))
            .map_or_else(String::new, |t| t.name.clone());
        let names: Vec<String> = [self.item_name(it), series, special]
            .iter()
            .map(|n| plain(n).to_lowercase())
            .filter(|n| !n.is_empty())
            .collect();
        !names.is_empty() && words.iter().all(|w| names.iter().any(|n| n.contains(w)))
    }

    /// Полное имя корабля или название его вида содержит `t`.
    fn ship_words(&self, s: &Ship, t: &str) -> bool {
        plain(&self.card_name(s)).to_lowercase().contains(t)
            || (self.type_name(s)).is_some_and(|n| plain(&n).to_lowercase().contains(t))
    }

    /// Совпадение общего поиска.
    fn match_text(&self, c: &Cand<'_>, t: &str) -> bool {
        match *c {
            Cand::Star(id) => self.stars[&id].name.to_lowercase().contains(t),
            Cand::Ship(id) => self.ship_words(self.search_ship(id), t),
            Cand::Planet(id) => self
                .planet_full(&self.planets[&id])
                .to_lowercase()
                .contains(t),
            Cand::Item(it, _) => {
                let words: Vec<&str> = t.split(' ').collect();
                self.item_words(it, &words)
            }
        }
    }

    /// Места корпуса: нажатые `M11S<nn>` — наименьшее число мест каждого вида: орудий — нажатых
    /// из `S01…S05`, сканер `S08`, радар `S09`, дроид `S10`, захват `S11`, генератор `S12`, артефактов — из `S13…S16`,
    /// форсаж `S17`.
    fn hull_places_ok(&self, hull: &GearItem, q: &Q<'_>) -> bool {
        use crate::shopdata::{gear_slot, hull_has_forsage};
        let c = self.hull_slots(hull);
        let pressed = |a: u8, b: u8| (a..=b).filter(|n| q.on(&format!("S{n:02}"))).count() as i32;
        if i32::from(c.weapons) < pressed(1, 5) || i32::from(c.artifacts) < pressed(13, 16) {
            return false;
        }
        // Слоты: 0 радар, 1 сканер, 2 дроид, 3 захват, 4 защита.
        for (n, v) in [(8, 1), (9, 0), (10, 2), (11, 3), (12, 4)] {
            if q.on(&format!("S{n:02}")) && gear_slot(self, hull, 0, v) != Some(true) {
                return false;
            }
        }
        !q.on("S17") || hull_has_forsage(self, hull, 0)
    }

    /// Совпадение категорий 1…12 и 15.
    fn match_cat(&self, c: &Cand<'_>, q: &Q<'_>, me_star: StarId) -> bool {
        let races = q.races();
        let dist = |st: StarId| -> u64 {
            let (a, b) = (self.stars.get(&me_star), self.stars.get(&st));
            match (a, b) {
                (Some(a), Some(b)) => {
                    ((a.x - b.x).hypot(a.y - b.y)).round_ties_even().max(0.0) as u64
                }
                _ => 0,
            }
        };
        let within = |st: StarId, f: &str| {
            let r = q.num(f);
            r == 0 || dist(st) <= r
        };
        let sub = |hay: &str, f: &str| {
            let t = q.text(f);
            t.is_empty() || hay.to_lowercase().contains(&t)
        };
        let cost_ok = |it: &GearItem| {
            q.num("Cost") == 0 || search_cost(&self.rules.balance.factors, it) <= q.num("Cost")
        };
        let item_ok = |it: &GearItem, k: u8| -> bool {
            it.kind == k
                && races.contains(&i32::from(it.owner))
                && (q.num("Size") == 0
                    || u64::try_from(it.size.max(0)).unwrap_or(0) <= q.num("Size"))
                && cost_ok(it)
        };
        let ge = |v: i64, f: &str| v >= q.num(f) as i64;
        match (q.q.cat, *c) {
            (1, Cand::Item(it, _)) => {
                item_ok(it, ENGINE)
                    && ge(i64::from(it.speed), "Speed")
                    && ge(i64::from(it.jump_range()), "Range")
            }
            (2, Cand::Item(it, _)) => item_ok(it, TANK) && ge(i64::from(it.cap), "Capacity"),
            (3, Cand::Item(it, _)) => item_ok(it, 45) && ge(i64::from(it.radar), "Range"),
            (4, Cand::Item(it, _)) => item_ok(it, 46) && ge(i64::from(it.scan_level()), "Power"),
            (5, Cand::Item(it, _)) => item_ok(it, 47) && ge(i64::from(it.droid), "Power"),
            (6, Cand::Item(it, _)) => item_ok(it, 48) && ge(i64::from(it.hook_power), "ObjSize"),
            (7, Cand::Item(it, _)) => {
                let block = it
                    .defense
                    .map_or(0, |k| ((1.0 - k) * 100.0).round_ties_even() as i64);
                item_ok(it, 49) && ge(block, "Block")
            }
            (8, Cand::Star(id)) => {
                let st = &self.stars[&id];
                let side = st.ai.control[0];
                let all = q.on("CtrlCol") && q.on("CtrlDom") && q.on("CtrlPirate");
                let ctrl = if st.ai.faction {
                    all
                } else {
                    match side {
                        SIDE_COALITION => q.on("CtrlCol"),
                        SIDE_DOMINATORS => q.on("CtrlDom"),
                        SIDE_PIRATES => q.on("CtrlPirate"),
                        _ => all,
                    }
                };
                ctrl && within(id, "Range")
            }
            (9, Cand::Planet(id)) => {
                let p = &self.planets[&id];
                let st = &self.stars[&p.star];
                let faction = st.ai.faction;
                let (hum, dom, no) = (q.on("CtrlCol"), q.on("CtrlDom"), q.on("CtrlNo"));
                let side = if faction {
                    hum && dom
                } else if p.owner == OWNER_DOMINATORS {
                    dom
                } else if coalition(p.owner) || p.owner == OWNER_PIRATES {
                    hum
                } else {
                    no
                };
                let race =
                    (p.owner == OWNER_PIRATES && !faction && races.contains(&OWNER_PIRATES) && hum)
                        || races.contains(&p.race)
                        || faction
                        || (!dom && !hum);
                side && race
                    && within(p.star, "Range")
                    && sub(&self.sector_name(p.star), "Const")
                    && sub(&st.name, "Star")
            }
            (10, Cand::Ship(id)) => {
                let s = self.search_ship(id);
                // Не доминаторская и без своей скриптовой фракции.
                if !s.is_station() || s.owner == OWNER_DOMINATORS || self.own_script_faction(id) {
                    return false;
                }
                let code = self.station_kind(id);
                // Особый ключ вида — только если не включён ни один вид.
                let kind_ok = if s.ai.type_key.is_empty() {
                    q.on(&format!("Type{code}"))
                } else {
                    !STATION_TYPES.iter().any(|t| q.on(&format!("Type{t}")))
                };
                within(s.star, "Range")
                    && kind_ok
                    && sub(&self.sector_name(s.star), "Const")
                    && sub(
                        &self
                            .stars
                            .get(&s.star)
                            .map_or(String::new(), |x| x.name.clone()),
                        "Star",
                    )
            }
            (11, Cand::Item(it, _)) => {
                const TYPES: [&str; 6] = [
                    "Ranger",
                    "Warrior",
                    "Pirat",
                    "Transport",
                    "Liner",
                    "Diplomat",
                ];
                // Нажаты все пять рас — остаются пиратские корпуса.
                let race_ok = races.contains(&i32::from(it.owner));
                let type_ok = TYPES
                    .get(usize::from(it.hull_kind))
                    .is_none_or(|t| q.on(&format!("Type{t}")));
                it.kind == HULL
                    && race_ok
                    && type_ok
                    && ge(i64::from(it.size), "Size")
                    && ge(i64::from(it.armor), "Def")
                    && cost_ok(it)
                    && self.hull_places_ok(it, q)
            }
            (12, Cand::Item(it, _)) => {
                let words_s = q.text("Name");
                let words: Vec<&str> = words_s.split(' ').collect();
                // Признаки орудия: энергетическое, осколочное (метки урона вида или описания), ракетное (вид выстрела
                // 5…7) — нужен свой квадратик, у орудия с несколькими признаками — все.
                let info = crate::ai::buy::weapon_of(self, it);
                let marks = self.gun_class_marks(it);
                let flags_ok = (marks & crate::combat_events::mark::ENERGY == 0 || q.on("TypeEne"))
                    && (marks & crate::combat_events::mark::SPLINTER == 0 || q.on("TypeOsk"))
                    && (!info.is_some_and(|(shot, ..)| shot.ammo()) || q.on("TypeRak"));
                let no_delta = self.gun_marks(it) & crate::combat_events::mark::NO_DELTA != 0;
                let dmg_min = if no_delta {
                    it.dmg_max.max(it.dmg_min)
                } else {
                    it.dmg_min
                };
                // Дальность — с бонусом «радиус оружия» дополнительных модулей.
                let radius: i64 = it
                    .extra
                    .iter()
                    .map(|(m, n)| {
                        i64::from(
                            self.template(m)
                                .and_then(|t| t.bon.get("bonWRadius"))
                                .copied()
                                .unwrap_or(0),
                        ) * i64::from(*n)
                    })
                    .sum();
                (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&it.kind)
                    && races.contains(&i32::from(it.owner))
                    && flags_ok
                    && ge(i64::from(dmg_min.max(0)), "DamageMin")
                    && ge(i64::from(it.dmg_max.max(0)), "DamageMax")
                    && ge(self.search_weapon_range(it, radius), "Range")
                    && (q.num("Size") == 0
                        || u64::try_from(it.size.max(0)).unwrap_or(0) <= q.num("Size"))
                    && cost_ok(it)
                    && (words_s.is_empty() || self.item_words(it, &words))
            }
            (15, Cand::Ship(id)) => {
                let s = self.search_ship(id);
                use crate::ai::view::{LABEL_MILITARY, LABEL_PIRATE, LABEL_TRANSPORT};
                // Особое имя типа — только при всех шести галочках. Текст скрипта
                // скрывает корабль от поиска по виду вовсе.
                if self.script_text_set(id)
                    || (!s.ai.type_key.is_empty()
                        && ![
                            "TypeRanger",
                            "TypeTransport",
                            "TypeLiner",
                            "TypeDiplomat",
                            "TypePirat",
                            "TypeWarrior",
                        ]
                        .iter()
                        .all(|k| q.on(k)))
                {
                    return false;
                }
                let type_ok = match s.look.label {
                    _ if s.is_station() => false,
                    _ if crate::death::is_ranger(s) => q.on("TypeRanger"),
                    LABEL_TRANSPORT => q.on(["TypeTransport", "TypeLiner", "TypeDiplomat"]
                        [usize::from(s.ai.sub_kind.min(2))]),
                    LABEL_PIRATE => q.on("TypePirat"),
                    LABEL_MILITARY => q.on("TypeWarrior"),
                    _ => return false,
                };
                let race_ok = races.contains(&s.owner)
                    && (races.contains(&s.race) || races == [OWNER_PIRATES]);
                type_ok
                    && race_ok
                    && sub(&self.sector_name(s.star), "Const")
                    && sub(
                        &self
                            .stars
                            .get(&s.star)
                            .map_or(String::new(), |x| x.name.clone()),
                        "Star",
                    )
                    && (sub(&plain(&self.card_name(s)), "Name")
                        || sub(&plain(&self.type_name(s).unwrap_or_default()), "Name"))
            }
            _ => false,
        }
    }

    /// Поиск инфоцентра игрока `player`: выдача и плата. Нет игрока — пусто.
    pub fn info_search(&mut self, player: PlayerId, q: &SearchQuery) -> SearchReply {
        let Some(sid) = self.players.get(&player).map(|p| p.ship) else {
            return SearchReply::default();
        };
        let Some(me) = self.ships.get(&sid).cloned() else {
            return SearchReply::default();
        };
        if me.ai.money < SEARCH_PRICE {
            return SearchReply {
                outcome: outcome::NO_MONEY,
                entries: Vec::new(),
            };
        }
        // Предел: в центре рейнджеров — настройка клиента 1…100.
        let rc = me.docked.is_some_and(|d| {
            self.ships
                .get(&d)
                .is_some_and(|x| x.is_station() && self.station_kind(d) == "RC")
        });
        let limit = if rc {
            (q.limit as usize).clamp(1, 100)
        } else {
            SEARCH_LIMIT
        };
        let (entries, ships, broken) = if q.cat == 13 {
            self.search_goods(q, &me, limit)
        } else {
            self.search_walk(q, &me, limit)
        };
        if entries.is_empty() {
            return SearchReply {
                outcome: if broken {
                    outcome::BROKEN
                } else {
                    outcome::NOTHING
                },
                entries,
            };
        }
        if !broken {
            if let Some(s) = self.ships.get_mut(&sid) {
                s.ai.money -= SEARCH_PRICE;
            }
            self.settle_accounts();
        }
        // «Дней без игрока» := 0 у кораблей, выданных записью корабля.
        for id in ships {
            let garrison = self.garrison.values_mut().flatten();
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.no_player_days = 0;
            } else if let Some(s) = garrison.into_iter().find(|s| s.id == id) {
                s.ai.no_player_days = 0;
            }
        }
        SearchReply {
            outcome: if broken {
                outcome::BROKEN
            } else {
                outcome::FOUND
            },
            entries,
        }
    }

    /// Обход всех категорий, кроме 13. Итог — записи, корабли записей «корабль», обрыв.
    fn search_walk(
        &self,
        q: &SearchQuery,
        me: &Ship,
        limit: usize,
    ) -> (Vec<SearchEntry>, Vec<ShipId>, bool) {
        let qq = Q::new(q, format!("M{:02}", q.cat));
        let mut t = field_text(&q.text);
        if t.is_empty() {
            t = "   ".into();
        }
        let view = View::new(self);
        let order = view.stars_by_dist(me.star);
        let mut out = Vec::new();
        let mut ships = Vec::new();
        let mut seen: std::collections::BTreeSet<(u8, u64)> = Default::default();
        let mut take = |c: Cand<'_>, out: &mut Vec<SearchEntry>, ships: &mut Vec<ShipId>| {
            if out.len() >= limit {
                return;
            }
            let ok = if q.cat == 0 {
                self.match_text(&c, &t)
            } else {
                self.match_cat(&c, &qq, me.star)
            };
            if !ok {
                return;
            }
            let key = match c {
                Cand::Star(id) => (0, u64::from(id)),
                Cand::Ship(id) => {
                    let s = self.search_ship(id);
                    if !(coalition(s.owner) || s.owner == OWNER_PIRATES) {
                        return;
                    }
                    (1, u64::from(id))
                }
                Cand::Planet(id) => (2, u64::from(id)),
                Cand::Item(it, _) => (3, u64::from(it.id)),
            };
            if !seen.insert(key) {
                return;
            }
            let e = self.search_entry(c, me);
            if let Cand::Ship(id) = c
                && (e.kind == kind::SHIP || self.search_ship(id).ai.no_landing)
            {
                ships.push(id);
            }
            out.push(e);
        };
        for st in order {
            let Some(star) = self.stars.get(&st) else {
                continue;
            };
            if star.ai.constellation == SKIP_CONSTELLATION {
                continue;
            }
            take(Cand::Star(st), &mut out, &mut ships);
            // В отличие от местных действий поиск видит и корабли, летящие в эту звезду.
            let mut ordered: Vec<_> = self.ships.in_star(st).collect();
            ordered.sort_unstable_by_key(|s| (s.list_pos, s.id));
            for s in ordered {
                if s.planet
                    .and_then(|p| self.planets.get(&p))
                    .is_some_and(|p| p.owner == 6)
                {
                    continue;
                }
                take(Cand::Ship(s.id), &mut out, &mut ships);
                // Магазин станции — у не доминаторской, без своей скриптовой фракции, с разрешённой посадкой.
                if s.is_station()
                    && s.owner != OWNER_DOMINATORS
                    && !s.ai.no_landing
                    && !self.own_script_faction(s.id)
                {
                    for it in &s.shop {
                        take(Cand::Item(it, Place::Station(s.id)), &mut out, &mut ships);
                    }
                }
            }
            for pid in &star.planets {
                let Some(p) = self.planets.get(pid) else {
                    continue;
                };
                take(Cand::Planet(*pid), &mut out, &mut ships);
                if coalition(p.owner) || p.owner == OWNER_PIRATES {
                    for it in &p.shop {
                        take(Cand::Item(it, Place::Planet(*pid)), &mut out, &mut ships);
                    }
                    // Гарнизон планеты — корабли не из списка звезды.
                    for g in self.garrison.get(pid).into_iter().flatten() {
                        take(Cand::Ship(g.id), &mut out, &mut ships);
                    }
                }
            }
        }
        (out, ships, false)
    }

    /// Корабль выдачи `id`: из списка кораблей мира, иначе из гарнизонов планет.
    fn search_ship(&self, id: ShipId) -> &Ship {
        self.ships.get(&id).unwrap_or_else(|| {
            self.garrison
                .values()
                .flatten()
                .find(|s| s.id == id)
                .expect("корабль выдачи есть в мире или гарнизоне")
        })
    }

    /// Категория 13 «Товары»: планеты и станции звёзд по расстоянию, подходящие строки товаров.
    fn search_goods(
        &self,
        q: &SearchQuery,
        me: &Ship,
        limit: usize,
    ) -> (Vec<SearchEntry>, Vec<ShipId>, bool) {
        let qq = Q::new(q, "M13".into());
        const SHOW: [usize; 8] = [0, 1, 5, 4, 3, 2, 6, 7];
        let trade = self.search_trade(me);
        let range = qq.num("Range");
        let fits = |m: &[MarketSlot; 8], i: usize| -> bool {
            let g = SHOW[i];
            let slot = &m[g];
            let sale = crate::ai::trade::sale_price_with(&self.rules.balance.factors, slot, trade);
            !qq.on(&format!("Goods{i}"))
                && slot.count.max(0) as u64 >= qq.num("Cnt")
                && (qq.num("PriceSell") == 0 || slot.buy.max(1) as u64 <= qq.num("PriceSell"))
                && sale.max(1) as u64 >= qq.num("PriceBuy")
        };
        let view = View::new(self);
        let order = view.stars_by_dist(me.star);
        let mut out = Vec::new();
        for st in order {
            if out.len() >= limit {
                break;
            }
            let Some(star) = self.stars.get(&st) else {
                continue;
            };
            if SKIP_GOODS_STARS.contains(&st) || star.ai.faction {
                continue;
            }
            let (a, b) = (self.stars.get(&me.star), star);
            let d = a
                .map_or(0.0, |a| (a.x - b.x).hypot(a.y - b.y))
                .round_ties_even() as u64;
            if range > 0 && d > range {
                continue;
            }
            for pid in &star.planets {
                if out.len() >= limit {
                    return (out, Vec::new(), false);
                }
                let Some(p) = self.planets.get(pid) else {
                    continue;
                };
                if !(coalition(p.owner) || p.owner == OWNER_PIRATES) {
                    continue;
                }
                let m = &p.econ.market;
                if !(0..8).any(|i| fits(m, i)) {
                    continue;
                }
                let mut text = format!("{}\n{}", self.sector_line(p.star), self.star_line(p.star));
                let about = self.planet_screen_text(p.id, me);
                if !about.is_empty() {
                    text.push('\n');
                    text.push_str(&about);
                }
                text.push_str(
                    &self.goods_lines(m, &|g| self.banned_on(p, g, me), trade, &|i| fits(m, i)),
                );
                out.push(SearchEntry {
                    slots: None,
                    goods: p.id,
                    kind: kind::PLANET,
                    title: title_of(&self.planet_full(p)),
                    text,
                    graph: p.graph.clone(),
                    size: p.size,
                    emblem: self.search_planet_emblem(p.id).unwrap_or_default(),
                });
            }
            // Станции — по списку кораблей звезды.
            let mut stations: Vec<&Ship> = (self.ships.in_star(st))
                .filter(|s| s.is_station())
                .collect();
            stations.sort_unstable_by_key(|s| (s.list_pos, s.id));
            for s in stations {
                // Станция доминаторов или со своей скриптовой фракцией обрывает весь поиск; с
                // запретом посадки — пропускается.
                if s.owner == OWNER_DOMINATORS || self.own_script_faction(s.id) {
                    return (out, Vec::new(), true);
                }
                if s.ai.no_landing {
                    continue;
                }
                let Some(m) = s.market.as_ref() else { continue };
                if !(0..8).any(|i| fits(m, i)) {
                    continue;
                }
                let text = format!(
                    "{}\n{}{}",
                    self.sector_line(s.star),
                    self.star_line(s.star),
                    self.goods_lines(m, &|_| false, trade, &|i| fits(m, i))
                );
                out.push(SearchEntry {
                    slots: None,
                    goods: s.id.wrapping_add(1 << 31),
                    kind: kind::STATION,
                    title: title_of(&self.card_name(s)),
                    text,
                    graph: s.graph.clone(),
                    size: 0,
                    emblem: String::new(),
                });
            }
        }
        (out, Vec::new(), false)
    }
}
