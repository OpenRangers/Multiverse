use crate::ai::view::{LABEL_PIRATE, OWNER_DOMINATORS, OWNER_PIRATES, RADAR};
use crate::drone::LABEL_TRANCLUCATOR;
use crate::model::*;

/// Артефакт-радар.
const ART_RADAR: u8 = 14;
/// Сканер.
const SCANNER: u8 = 46;
/// Владелец «необитаемо».
const OWNER_NONE: i32 = 6;
/// Положение «своя фракция».
const STANDING_FACTION: u8 = 9;

/// Цвета групп: коалиция, Блазер, Келлер, Террон, пираты, своя фракция звезды, прочие фракции.
const COLORS: [&str; 7] = [
    "255,240,100",
    "255,0,0",
    "0,128,255",
    "0,255,0",
    "255,255,254",
    "127,127,127",
    "127,127,127",
];
/// Буквы боссов (`FormGalaxy.Boss1…3`), если ключей нет.
const BOSS_LETTERS: [&str; 3] = ["Б", "К", "Т"];

/// В обычном космосе звезды: не на планете, не в стыковке, не в гипере.
fn open(s: &Ship) -> bool {
    s.planet.is_none() && s.docked.is_none() && !s.hyper
}

impl World {
    /// Радиус круга радара игрока `sid` в единицах галактики; нет радара или
    /// действующего артефакта-радара — `None`.
    pub fn map_radar(&self, sid: ShipId) -> Option<f64> {
        let s = self.ships.get(&sid)?;
        let mut eq = s.gear.equipment.iter();
        if !eq.any(|i| i.kind == RADAR && i.installed) || self.active_artifacts(s, ART_RADAR) == 0 {
            return None;
        }
        // Дальность — общая: негодный радар — 0, у игрока —
        // эффект 21 и сверхсканер.
        Some((self.radar_reach(s) / 150.0).round_ties_even())
    }

    /// Строка сил звезды `star` для игрока `sid` (с разметкой цвета); вне радиуса или без условия — пусто.
    pub fn map_forces(&self, sid: ShipId, star: StarId) -> String {
        let (Some(r), Some(me), Some(st)) = (
            self.map_radar(sid),
            self.ships.get(&sid),
            self.stars.get(&star),
        ) else {
            return String::new();
        };
        let Some(home) = self.stars.get(&me.star) else {
            return String::new();
        };
        if (st.x - home.x).hypot(st.y - home.y).round_ties_even() > r {
            return String::new();
        }
        // Распознаёт босса `b`: сканер исправен, технология не ниже 7 / 5 / 3 (Блазер, Келлер, Террон),
        // годен по технологии игрока, мощность (с `bonScan`) не меньше процента защиты босса.
        let scanner = me
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == SCANNER && i.installed && !i.broken);
        let power = self.scan_power(me);
        let recognizes = |b: usize, boss: &Ship| {
            scanner.is_some_and(|sc| sc.tech >= [7, 5, 3][b] && self.usable_by_tech(me, sc))
                && power.is_some_and(|p| {
                    let def = ((1.0 - crate::ai::power::defense_k_of(self, boss)) * 100.0)
                        .round_ties_even();
                    def <= p
                })
        };
        let bosses = self.ai.bosses;
        let mut n = [0u32; 7];
        let star_faction = st.ai.faction_name.as_str();
        // Имя прочих фракций: одно у всех — `Some(имя)`, разные — `None`.
        let mut other_name: Option<Option<String>> = None;
        let mut letters = Vec::new();
        for s in self.ships.values().filter(|s| s.star == star) {
            if let Some(b) = bosses.iter().position(|&b| b != 0 && b == s.id) {
                if open(s) {
                    if recognizes(b, s) {
                        letters.push(b);
                    } else {
                        n[1 + b] += 1;
                    }
                }
                continue;
            }
            let faction = s.ai.standing == STANDING_FACTION;
            if faction {
                if open(s) {
                    let text = self.faction_text(s.id).unwrap_or("");
                    let own = !star_faction.is_empty() && text == star_faction;
                    if !own {
                        other_name = match other_name {
                            None => Some(Some(text.to_string())),
                            Some(Some(o)) if o == text => Some(Some(o)),
                            _ => Some(None),
                        };
                    }
                    n[if own { 5 } else { 6 }] += 1;
                }
                continue;
            }
            if s.owner == OWNER_DOMINATORS {
                if open(s)
                    && s.ai.dom_program.0 == 0
                    && let Some(k) = crate::combat::dom_series(s).filter(|k| *k < 3)
                {
                    n[1 + usize::from(k)] += 1;
                }
                continue;
            }
            if s.owner == OWNER_PIRATES {
                if open(s) && (s.look.label == LABEL_PIRATE || s.human) {
                    n[4] += 1;
                }
                continue;
            }
            let wild_planet = s
                .planet
                .and_then(|p| self.planets.get(&p))
                .is_some_and(|p| p.owner == OWNER_NONE);
            if !s.hyper && !wild_planet && (!s.human || open(s)) {
                n[0] += 1;
            }
        }
        // Защитники планет звезды, которых нет в списке звезды.
        for (pid, list) in &self.garrison {
            let Some(p) = self.planets.get(pid).filter(|p| p.star == star) else {
                continue;
            };
            if p.owner == OWNER_NONE {
                continue;
            }
            n[0] += list
                .iter()
                .filter(|g| {
                    g.star == star
                        && !g.hyper
                        && !self.ships.contains_key(&g.id)
                        && g.owner != OWNER_DOMINATORS
                        && g.owner != OWNER_PIRATES
                        && g.ai.standing != STANDING_FACTION
                })
                .count() as u32;
        }
        let mut colors = COLORS.map(str::to_string);
        colors[5] = self.faction_color(star_faction);
        if let Some(Some(o)) = other_name.filter(|o| o.as_ref().is_some_and(|o| !o.is_empty())) {
            colors[6] = self.faction_color(&o);
        }
        let mut parts: Vec<String> = n
            .iter()
            .zip(&colors)
            .filter(|(c, _)| **c > 0)
            .map(|(c, col)| format!("<color={col}>{c}</color>"))
            .collect();
        letters.sort_unstable();
        for b in letters {
            let l = self
                .lines_opt(&format!("FormGalaxy.Boss{}", b + 1))
                .and_then(|t| t.chars().next().map(String::from))
                .unwrap_or_else(|| BOSS_LETTERS[b].to_string());
            parts.push(format!("<color={}>{l}</color>", COLORS[1 + b]));
        }
        parts.join("-")
    }

    /// Цвет особой фракции `name`: `Data.Race.Color.<имя>` из `Main.dat` — первые три части
    /// `r,g,b`; нет ключа — пурпурный `255,0,255`.
    pub fn faction_color(&self, name: &str) -> String {
        self.cfg_main
            .get(&format!("Data.Race.Color.{name}"))
            .map(|v| v.split(',').map(str::trim).collect::<Vec<_>>())
            .filter(|p| p.len() >= 3)
            .map_or_else(|| "255,0,255".to_string(), |p| p[..3].join(","))
    }

    /// Цвет стороны корабля `k` названной фракции — чисел урона по нему;
    /// `None` — по владельцу.
    pub fn ship_side_color(&self, k: ShipId) -> Option<[u8; 3]> {
        let color = self.faction_color(self.ship_faction_name(k)?);
        let mut parts = color.split(',').map(|x| x.parse().unwrap_or(0));
        Some(std::array::from_fn(|_| parts.next().unwrap_or(0)))
    }

    /// Текст состояния корабля скрипта (`ShipCustomFaction`); нет скрипта или пусто — `None`.
    fn faction_text(&self, k: ShipId) -> Option<&str> {
        self.ai.scripts.scripts.iter().find_map(|r| {
            r.ships
                .iter()
                .find(|s| s.ship == k && !s.text.is_empty())
                .map(|s| s.text.as_str())
        })
    }

    /// Звезда `star` в радиусе радара игрока `sid` при действующем артефакте-радаре.
    fn in_radar(&self, sid: ShipId, star: StarId) -> bool {
        let (Some(r), Some(me)) = (self.map_radar(sid), self.ships.get(&sid)) else {
            return false;
        };
        let (Some(st), Some(home)) = (self.stars.get(&star), self.stars.get(&me.star)) else {
            return false;
        };
        (st.x - home.x).hypot(st.y - home.y).round_ties_even() <= r
    }

    /// Буква или имя `FormGalaxy.<ключ>`; нет ключа — `dflt`.
    fn galaxy_word(&self, key: &str, dflt: &str) -> String {
        self.lines_opt(&format!("FormGalaxy.{key}"))
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| dflt.to_string())
    }

    /// Сводка кораблей окна звезды `star` для игрока `sid`: строки с разметкой цвета,
    /// каждая с `\r\n` в конце; без артефакта-радара или вне радиуса — пусто.
    ///
    /// Станции — по положению и стороне звезды; военные гарнизонов планет вне списка
    /// звезды — после списка. «Своя» фракция — её цветом, «прочие» — цветом их имени, если оно одно, иначе
    /// `127,127,127`.
    pub fn map_summary(&self, sid: ShipId, star: StarId) -> String {
        if !self.in_radar(sid, star) {
            return String::new();
        }
        let (Some(me), Some(st)) = (self.ships.get(&sid), self.stars.get(&star)) else {
            return String::new();
        };
        let scanner = me
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == SCANNER && i.installed && !i.broken);
        let power = self.scan_power(me);
        let pirate_me = me.owner == OWNER_PIRATES;
        let mut coal = [0u32; 7];
        let (mut coal_script, mut coal_st, mut coal_dr) = (0u32, 0u32, 0u32);
        let mut pir = [0u32; 3];
        let (mut pir_script, mut pir_st, mut pir_dr) = (0u32, 0u32, 0u32);
        let (mut own_faction, mut others) = (0u32, 0u32);
        // Имя прочих фракций: одно у всех — `Some(имя)`, разные — `None`.
        let mut other_name: Option<Option<String>> = None;
        let mut dom = [[0u32; 8]; 3];
        let mut bosses = [false; 3];
        let mut unknown = 0u32;
        let mut list: Vec<&Ship> = self.ships.values().filter(|s| s.star == star).collect();
        list.sort_by_key(|s| s.list_pos);
        // Затем по планетам звезды — их военные (гарнизон), которых нет в списке звезды.
        for (pid, g) in &self.garrison {
            if self.planets.get(pid).is_some_and(|p| p.star == star) {
                list.extend(
                    g.iter()
                        .filter(|x| x.star == star && !self.ships.contains_key(&x.id)),
                );
            }
        }
        for s in list {
            if s.hyper
                || s.planet
                    .and_then(|p| self.planets.get(&p))
                    .is_some_and(|p| p.owner == OWNER_NONE)
            {
                continue;
            }
            let partner = s.ai.partner == sid || me.ai.partner == s.id;
            let boss = self.ai.bosses.iter().position(|&b| b != 0 && b == s.id);
            let known = scanner.is_some_and(|sc| {
                let def =
                    ((1.0 - crate::ai::power::defense_k_of(self, s)) * 100.0).round_ties_even();
                (s.id == sid
                    || partner
                    || s.look.label == LABEL_TRANCLUCATOR
                    || power.is_some_and(|p| def <= p))
                    && boss.is_none_or(|b| sc.tech >= [7, 5, 3][b])
            });
            if !known {
                unknown += 1;
                continue;
            }
            let text = self
                .ai
                .scripts
                .scripts
                .iter()
                .flat_map(|r| r.ships.iter())
                .find(|x| x.ship == s.id)
                .map(|x| x.text.clone())
                .filter(|t| !t.is_empty());
            if s.ai.standing == STANDING_FACTION {
                match text {
                    Some(t) if t == st.ai.faction_name => own_faction += 1,
                    t => {
                        let t = t.unwrap_or_default();
                        other_name = match other_name {
                            None => Some(Some(t)),
                            Some(Some(o)) if o == t => Some(Some(o)),
                            _ => Some(None),
                        };
                        others += 1;
                    }
                }
                continue;
            }
            if let Some(b) = boss {
                bosses[b] = true;
                continue;
            }
            if s.owner == OWNER_DOMINATORS && !s.is_station() {
                if let Some((class, series)) = s.look.dominator
                    && series < 3
                {
                    dom[usize::from(series)][usize::from(class.min(7))] += 1;
                }
                continue;
            }
            let scripted = text.is_some();
            if s.is_station() {
                match station_column(st.ai.control[0], s.ai.standing) {
                    Some(false) => coal_st += 1,
                    Some(true) => pir_st += 1,
                    None => {}
                }
                continue;
            }
            let pirate_side = |x: &Ship| x.owner == OWNER_PIRATES;
            match s.look.label {
                1 => {
                    let mine = (s.id == sid || partner) && pirate_me;
                    if s.ai.unrated || scripted {
                        if mine {
                            pir_script += 1;
                        } else {
                            coal_script += 1;
                        }
                    } else if mine {
                        pir[0] += 1;
                    } else {
                        coal[0] += 1;
                    }
                }
                LABEL_PIRATE => {
                    if scripted {
                        if pirate_side(s) {
                            pir_script += 1;
                        } else {
                            coal_script += 1;
                        }
                    } else if !pirate_side(s) {
                        coal[3] += 1;
                    } else if s.ai.sub_kind != 0 {
                        pir[1] += 1;
                    } else {
                        pir[2] += 1;
                    }
                }
                4 => {
                    if scripted {
                        coal_script += 1;
                    } else if s.look.hull.as_ref().is_some_and(|h| h.flagship != 0) {
                        coal[2] += 1;
                    } else {
                        coal[1] += 1;
                    }
                }
                2 => {
                    if scripted {
                        coal_script += 1;
                    } else {
                        coal[4 + usize::from(s.ai.sub_kind.min(2))] += 1;
                    }
                }
                LABEL_TRANCLUCATOR => {
                    let pirate =
                        s.ai.drone
                            .as_ref()
                            .and_then(|d| self.ships.get(&d.master))
                            .is_some_and(pirate_side);
                    match (scripted, pirate) {
                        (true, true) => pir_script += 1,
                        (true, false) => coal_script += 1,
                        (false, true) => pir_dr += 1,
                        (false, false) => coal_dr += 1,
                    }
                }
                _ if s.human => {
                    if pirate_me {
                        pir[0] += 1;
                    } else {
                        coal[0] += 1;
                    }
                }
                _ => {}
            }
        }
        let gray = |t: &str| format!("<color=127,127,127>{t}</color>");
        let num = |n: u32| format!("<color=255,255,254>{n}</color>");
        let paren = |n: u32, c: &str| format!("{}<color={c}>{n}</color>{}", gray("("), gray(")"));
        let groups = |letters: &[(String, u32)], col: &str, script: u32| -> String {
            let mut parts: Vec<String> = letters
                .iter()
                .filter(|(_, n)| *n > 0)
                .map(|(l, n)| format!("<color={col}>{l}</color>{}", num(*n)))
                .collect();
            if script > 0 {
                parts.push(format!("<color={col}>?</color>{}", num(script)));
            }
            parts.join(&gray("-"))
        };
        let tail = |stations: u32, drones: u32| -> String {
            let mut t = String::new();
            if stations > 0 || drones > 0 {
                t.push_str("     ");
                if stations > 0 {
                    t.push_str(&paren(stations, "255,0,255"));
                }
                if drones > 0 {
                    t.push_str(&paren(drones, "0,255,255"));
                }
            }
            t
        };
        let mut out = String::new();
        let coal_letters: Vec<(String, u32)> = ["Р", "В", "Ф", "П", "Т", "Л", "Д"]
            .iter()
            .enumerate()
            .map(|(i, d)| {
                (
                    self.galaxy_word(&format!("FriendShip{}", i + 1), d),
                    coal[i],
                )
            })
            .collect();
        let line1 = groups(&coal_letters, "254,217,7", coal_script) + &tail(coal_st, coal_dr);
        if !line1.is_empty() {
            out.push_str(&line1);
            out.push_str("\r\n");
        }
        let pir_letters: Vec<(String, u32)> = ["Р", "В", "П"]
            .iter()
            .enumerate()
            .map(|(i, d)| {
                (
                    self.galaxy_word(&format!("PirateClanShip{}", i + 1), d),
                    pir[i],
                )
            })
            .collect();
        let line2 = groups(&pir_letters, "255,255,254", pir_script) + &tail(pir_st, pir_dr);
        let mut line3 = String::new();
        if own_faction > 0 {
            line3.push_str(&paren(
                own_faction,
                &self.faction_color(&st.ai.faction_name),
            ));
        }
        if others > 0 {
            let col = match other_name {
                Some(Some(o)) if !o.is_empty() => self.faction_color(&o),
                _ => "127,127,127".to_string(),
            };
            line3.push_str(&paren(others, &col));
        }
        if !line2.is_empty() {
            out.push_str(&line2);
            out.push_str("\r\n");
        }
        if !line2.is_empty() || !line3.is_empty() {
            out.push_str(&line3);
            out.push_str("\r\n");
        }
        // Доминаторы: классы по порядку Бертор, Эквентор, Ургант, Смерш, Менок, Штип, Клиг (номера 6, 1…5, 7).
        const DOM_COLORS: [&str; 3] = ["255,0,0", "0,128,255", "0,255,0"];
        const DOM_LETTERS: [&str; 8] = ["", "Э", "У", "С", "М", "Ш", "Б", "К"];
        for (series, counts) in dom.iter().enumerate() {
            let letters: Vec<(String, u32)> = [6usize, 1, 2, 3, 4, 5, 7]
                .iter()
                .map(|&c| {
                    (
                        self.galaxy_word(&format!("DomikShip{c}"), DOM_LETTERS[c]),
                        counts[c],
                    )
                })
                .collect();
            let line = groups(&letters, DOM_COLORS[series], 0);
            if !line.is_empty() {
                out.push_str(&line);
                out.push_str("\r\n");
            }
        }
        let names: Vec<String> = ["Блазер", "Келлер", "Террон"]
            .iter()
            .enumerate()
            .filter(|(i, _)| bosses[*i])
            .map(|(i, d)| {
                format!(
                    "<color={}>{}</color>",
                    DOM_COLORS[i],
                    self.galaxy_word(&format!("Boss{}", i + 1), d)
                )
            })
            .collect();
        if !names.is_empty() {
            out.push_str(&names.join(&gray(", ")));
            out.push_str("\r\n");
        }
        if unknown > 0 {
            let w = self.galaxy_word("UnknowShip", "Нераспознано");
            out.push_str(&format!("{}{}\r\n", gray(&format!("{w}: ")), num(unknown)));
        }
        out
    }
}

/// Столбец станции в сводке окна звезды: `Some(false)` — «станции коалиции», `Some(true)` —
/// «станции пиратов», `None` — нигде. Положения: 2 военное, 3 активное, 4 пассивное коалиции,
/// 5 нейтральное, 6 пассивное, 7 активное, 8 военное пиратов; прочие (доминатор, безучастный) — нигде. Сторона звезды
/// `side`: 0 коалиция, 2 пираты, иначе прочие.
pub fn station_column(side: u8, standing: u8) -> Option<bool> {
    let pirate_from = match side {
        0 => 7,
        2 => 4,
        _ => 6,
    };
    (2..=8)
        .contains(&standing)
        .then_some(standing >= pirate_from)
}
