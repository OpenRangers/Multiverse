//! Карточка корабля при наведении в космосе `InfoShip`: готовые значения для
//! клиента — имя целиком, эмблема, строка типа, скорость, «открыто» (скан), корпус, защита и броня, уровень отношения
//! к игроку, ширина полосы прочности, напарник.
//!
//! Оформление:
//! - эмблема: особая фракция корабля (текст состояния скрипта) — ресурс ключа
//!   `Race.Emblem.2<фракция>` после первой запятой (нет ключа — без картинки), иначе серия доминатора или владелец;
//! - особый ключ вида корабля (`ai.type_key`, запись `ShipType(к, ключ)`) — в имени и строке типа; блок характера
//!   рейнджера — по обычному;
//!   броня учитывает кислоту через armor_of.

use crate::ai::power::{armor_of, defense_k_of, fragility};
use crate::ai::relation::relation;
use crate::ai::view::{
    LABEL_DOMINATOR, LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT, View,
};
use crate::model::*;
use crate::speed::{HULL, WEAPON_FIRST, WEAPON_LAST};

/// Метка транклюкатора в списке звезды.
const LABEL_TRANCLUCATOR: u8 = 5;
/// Имена рас 0…4 (`ShipType.<раса>`, `Race.Emblem.2<имя>`).
const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
/// Серии доминаторов 0…2 — имя эмблемы.
const SERIES: [&str; 3] = ["Blazer", "Keller", "Terron"];

/// Показания артефакта-сканера для карточки корабля.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShipScan {
    pub accuracy: i32,
    pub repair: i32,
    pub mobility: i32,
    pub damage: (i32, i32),
    /// Есть ли орудие хоть в одном гнезде: без орудий урон — просто «0».
    pub armed: bool,
}

/// Карточка корабля для игрока.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShipCard {
    /// Полное имя (части через пробел).
    pub name: String,
    /// Корабль — напарник игрока.
    pub partner: bool,
    /// Ключ картинки эмблемы `Bm.Race.Emblem.2<имя>`; `None` — нет.
    pub emblem: Option<String>,
    /// Строка типа: у рейнджера — характер, у прочих — название вида; у станции — нет.
    pub kind: Option<String>,
    pub speed: i32,
    /// Виден сканером игрока, или это сам игрок, напарник, транклюкатор.
    pub open: bool,
    pub hull: i32,
    pub hull_max: i32,
    /// Процент защиты `Round((1 − К) · 100)`.
    pub defense: i32,
    /// Броня корпуса с бонусами — только при «открыто».
    pub armor: Option<i32>,
    /// Подробности сканера и независимая оценка анализатора.
    pub scan: Option<ShipScan>,
    pub win: Option<i32>,
    /// Уровень отношения к игроку 0…4 (пороги 10, 30, 60, 80); у самого игрока — нет.
    pub relation: Option<u8>,
    /// Ширина полосы прочности (не открыто — 64).
    pub bar: i32,
    /// Действующая программа 6…11 на доминаторе — красная строка `Programms.<имя>.AddToShipInfo`.
    pub program: Option<u8>,
    /// Строки эффектов по порядку — усиление, кислота, шок, магнит
    /// при `Round(сила) ≥ 1`: вид состояния (`effects::BOOST` …) и сила в скобках, если у игрока годный надетый
    /// артефакт-сканер (вид 15).
    pub effects: Vec<(u8, Option<i32>)>,
    /// Строки состояния особых сведений скриптов: у вида со строкой `StatusEffect`
    /// при `Data1 ≥ 1` — её текст, по порядку сведений.
    pub status: Vec<String>,
}

/// Артефакт-сканер.
const ART_SCANNER: u8 = 15;

fn card_effects(w: &World, me: &Ship, k: &Ship) -> Vec<(u8, Option<i32>)> {
    use crate::effects::{ACID, BOOST, MAGNET, SHOCK, effect_round};
    let detail = w.active_artifacts(me, ART_SCANNER) != 0;
    [BOOST, ACID, SHOCK, MAGNET]
        .into_iter()
        .filter_map(|e| {
            let n = effect_round(k, e);
            (n >= 1).then_some((e, detail.then_some(n)))
        })
        .collect()
}

/// Уровень отношения 0…4 по порогам 10 / 30 / 60 / 80; вне 0…100 — «нормально».
pub fn relation_level(r: i32) -> u8 {
    match r {
        0..=9 => 0,
        10..=29 => 1,
        60..=79 => 3,
        80..=100 => 4,
        _ => 2,
    }
}

impl World {
    /// Портрет на панели напарников. Имя графики уже учитывает
    /// особый корпус J и ветерана. У мода — свой ключ.
    pub fn partner_portrait(&self, s: &Ship) -> String {
        if let Some(key) = self.panel_partner_image(&s.graph) {
            return key.to_owned();
        }
        if s.graph.eq_ignore_ascii_case("Ship.AkrinFemale.J") {
            return "Female".into();
        }
        if s.graph.eq_ignore_ascii_case("Ship.People.RangerOldFag") {
            return "PeopleO".into();
        }
        let race = RACES.get(s.race as usize).copied().unwrap_or("People");
        let suffix = match (s.look.label, s.look.pirate_kind) {
            (LABEL_PIRATE, 0) => "P",
            (LABEL_PIRATE, _) => "PC",
            _ => "",
        };
        format!("{race}{suffix}")
    }

    fn scan_detail(&self, k: &Ship) -> ShipScan {
        let damage = k
            .gear
            .equipment
            .iter()
            .filter(|g| crate::ai::power::weapon_usable(self, k, g))
            .map(|g| crate::combat::damage_bounds(self, k, g))
            .fold((0_i32, 0_i32), |(lo, hi), (a, b)| {
                (lo.saturating_add(a), hi.saturating_add(b))
            });
        ShipScan {
            repair: self.ship_droid_repair(k),
            accuracy: crate::ai::buy::skill_of(self, k, 0),
            mobility: crate::ai::buy::skill_of(self, k, 1),
            damage,
            armed: (k.gear.equipment.iter())
                .any(|g| g.installed && (WEAPON_FIRST..=WEAPON_LAST).contains(&g.kind)),
        }
    }

    /// Карточка корабля `id` для корабля игрока `me`; нет кого-то из них — `None`.
    pub fn ship_card(&self, me: ShipId, id: ShipId) -> Option<ShipCard> {
        self.ship_card_of(me, self.ships.get(&id)?)
    }

    /// Карточка корабля `k`, которого может не быть в общем списке: военные гарнизона планеты лежат в
    /// [`World::garrison`].
    pub fn ship_card_of(&self, me: ShipId, k: &Ship) -> Option<ShipCard> {
        self.ships.get(&me)?;
        self.card_in(&View::new(self), me, k)
    }

    /// Карточки кораблей `ids` для корабля игрока `me` одним видом мира — вид звезды сервера: [`World::ship_card`]
    /// строит вид (обход всех кораблей) на каждую карточку. Нет корабля — `None` на его месте.
    pub fn ship_cards(&self, me: ShipId, ids: &[ShipId]) -> Vec<Option<ShipCard>> {
        if !self.ships.contains_key(&me) {
            return ids.iter().map(|_| None).collect();
        }
        let v = View::new(self);
        ids.iter()
            .map(|id| self.ships.get(id).and_then(|k| self.card_in(&v, me, k)))
            .collect()
    }

    /// Карточки для плёнки суток: снимаются до расчёта суток. «Структура» и
    /// полоса открыты у́же — только «виден сканером» или сам игрок: напарник и транклюкатор без годного сканера дают
    /// `???` и полосу 64, а броня и урон — как в приказах.
    pub fn film_cards(&self, me: ShipId, ids: &[ShipId]) -> Vec<Option<ShipCard>> {
        let mut out = self.ship_cards(me, ids);
        let power = self.ships.get(&me).and_then(|s| self.scan_power(s));
        for (id, c) in ids.iter().zip(&mut out) {
            if let Some(c) = c
                && *id != me
                && !power.is_some_and(|p| f64::from(c.defense) <= p)
            {
                c.open = false;
                c.bar = 64;
            }
        }
        out
    }

    /// Пишется ли плёнка этих суток в историю полётов корабля `id` — по миру до расчёта: он в
    /// обычном космосе, взлетает (и сам, и с улетающей базы) или в последних сутках гипера.
    pub fn film_kept(&self, id: ShipId) -> bool {
        self.ships.get(&id).is_some_and(|s| {
            if s.hyper {
                s.order.state & 0xFFFF <= 1
            } else {
                (s.planet.is_none() && s.docked.is_none())
                    || s.order.kind == OrderKind::TakeOff
                    || self.locked_takeoff(id)
                    || self.wb_forced_takeoff(id)
            }
        })
    }

    /// Карточка корабля `k` для `me` по готовому виду мира `v`.
    fn card_in(&self, v: &View, me: ShipId, k: &Ship) -> Option<ShipCard> {
        let i = self.ships.get(&me)?;
        let partner = k.ai.partner == me && k.id != me;
        let tranclucator = k.look.label == LABEL_TRANCLUCATOR;
        let defense = ((1.0 - defense_k_of(self, k)) * 100.0).round_ties_even() as i32;
        let scanned = self.scan_power(i).is_some_and(|p| f64::from(defense) <= p);
        let open = k.id == me || partner || tranclucator || scanned;
        // Открытая структура у напарника не заменяет скан для оценки победы.
        let win = (k.id != me && !k.is_station() && scanned && self.active_artifacts(i, 20) != 0)
            .then(|| {
                crate::ai::power::chance_percent_with(
                    &self.rules.balance.strength,
                    crate::ai::power::chance(v, i, k),
                ) as i32
            });
        // Числа закрытого корабля клиенту не идут: на их месте «???».
        let scan = (self.active_artifacts(i, ART_SCANNER) != 0).then(|| {
            if open {
                self.scan_detail(k)
            } else {
                ShipScan::default()
            }
        });
        let hull = k.gear.equipment.iter().find(|x| x.kind == HULL);
        let (hp, size) = hull.map_or((0, 0), |h| (h.hp, h.size));
        let bar = match hull.filter(|_| open) {
            Some(h) => {
                let avg = self.rules.hull_average_size.max(1.0);
                let w = (f64::from(h.size) / avg / fragility(self, h).max(1e-6)).sqrt() * 64.0;
                (w.round_ties_even() as i32).clamp(32, 192)
            }
            None => 64,
        };
        let relation = (k.id != me).then(|| {
            // Отношение дрона к кораблю определяется по хозяину.
            let speaker =
                k.ai.drone
                    .as_ref()
                    .and_then(|d| self.ships.get(&d.master))
                    .unwrap_or(k);
            let r = relation(v, speaker, i);
            let r = match v.ranger_index(me) {
                Some(n) if k.is_station() && r >= 10 => {
                    k.ai.relations.get(n).map_or(r, |x| i32::from(*x))
                }
                _ => r,
            };
            relation_level(r)
        });
        Some(ShipCard {
            name: self.card_name(k),
            partner,
            emblem: match self.ship_faction_name(k.id) {
                Some(f) => self.faction_emblem(f),
                None => emblem_name(k).map(|n| format!("Bm.Race.Emblem.2{n}")),
            },
            kind: self.card_kind(k),
            speed: k.speed.round_ties_even() as i32,
            open,
            hull: hp,
            hull_max: size,
            defense,
            armor: open.then(|| armor_of(self, k) as i32),
            scan,
            win,
            relation,
            bar,
            program: crate::dom_program::program_on(k).filter(|p| (6..=11).contains(p)),
            effects: card_effects(self, i, k),
            status: k
                .ai
                .infos
                .iter()
                .filter_map(|x| self.info_status_text(x))
                .collect(),
        })
    }

    /// Знак `Bm.Items.WeaponTarget` у цели орудия `gun` корабля `s`: цель — корабль или станция, у
    /// орудия с модулями есть сканерная метка, годный сканер цель пробивает; напарник и транклюкатор — всегда. Дальность
    /// радара не проверяется.
    pub fn pierces_target(&self, s: &Ship, gun: &GearItem) -> bool {
        use crate::combat_events::mark;
        if !gun.installed || gun.target.0 != crate::targets::TARGET_SHIP {
            return false;
        }
        let Some((k, p)) = self.ships.get(&gun.target.1).zip(self.scan_power(s)) else {
            return false;
        };
        self.gun_marks(gun) & mark::SCAN != 0
            && (k.ai.partner == s.id
                || k.look.label == LABEL_TRANCLUCATOR
                || ((1.0 - defense_k_of(self, k)) * 100.0).round_ties_even() <= p)
    }

    pub(crate) fn scan_power(&self, s: &Ship) -> Option<f64> {
        let sc = s
            .gear
            .equipment
            .iter()
            .find(|x| x.kind == 46 && x.installed && !x.broken && self.usable_by_tech(s, x))?;
        let art = self.artifact_bonus(
            s,
            15,
            ("kArtefactScaner", 10.0),
            ("kArtefactScanerEx", 10.0),
        );
        let power =
            (f64::from(sc.scan_level()) + f64::from(self.ship_bonus(s, "bonScan")) + art).max(0.0);
        let extra = if crate::health::full(s, 21) {
            self.rules.balance.judgement.scanner_boost
        } else {
            0.0
        };
        Some(power + extra)
    }

    pub(crate) fn card_text(&self, key: &str) -> Option<String> {
        self.ai.texts.get(key).filter(|t| !t.is_empty()).cloned()
    }

    /// Ключ вида для `ShipType.*`: рейнджер (и игрок), пират, транспорт / лайнер / дипломат, военный / флагман.
    fn kind_key(k: &Ship) -> Option<&'static str> {
        Some(match k.look.label {
            LABEL_RANGER | 255 => "Ranger",
            LABEL_PIRATE => "Pirate",
            LABEL_TRANSPORT => {
                ["Transport", "Liner", "Diplomat"][usize::from(k.ai.sub_kind.min(2))]
            }
            LABEL_MILITARY if k.ai.sub_kind == 1 || k.look.hull.is_some_and(|h| h.flagship > 0) => {
                "WarriorBig"
            }
            LABEL_MILITARY => "Warrior",
            _ => return None,
        })
    }

    /// Полное имя корабля `id` — `<FullShip>` заданий; нет корабля
    /// — пусто.
    pub fn full_ship_name(&self, id: ShipId) -> String {
        self.ships
            .get(&id)
            .map(|k| self.card_name(k))
            .unwrap_or_default()
    }

    pub fn save_place(&self, player: crate::PlayerId) -> String {
        let Some(s) = self
            .players
            .get(&player)
            .and_then(|p| self.ships.get(&p.ship))
        else {
            return String::new();
        };
        let text = |k: &str| self.card_text(&format!("FormSaveManager.{k}"));
        if let Some(p) = s.planet.and_then(|id| self.planets.get(&id)) {
            return text("SaveInPlanet")
                .map_or_else(String::new, |t| t.replace("<Planet>", &p.name));
        }
        if let Some(st) = s.docked.and_then(|id| self.ships.get(&id)) {
            let name = self.card_name(st);
            return text("SaveInShip").map_or_else(String::new, |t| t.replace("<ShipName>", &name));
        }
        let star = self
            .stars
            .get(&s.star)
            .map(|z| z.name.clone())
            .unwrap_or_default();
        text("SaveInSpace").map_or_else(String::new, |t| t.replace("<Star>", &star))
    }

    pub(crate) fn card_name(&self, k: &Ship) -> String {
        self.name_with(k, " ")
    }

    /// Имя собеседника в космосе: полное имя, между видом и именем
    /// — перевод строки.
    pub(crate) fn talk_name(&self, k: &Ship) -> String {
        self.name_with(k, "\n")
    }

    pub(crate) fn talk_kind(&self, k: &Ship) -> Option<String> {
        if k.is_station() {
            self.card_text("ShipType.TypeName.Ruins")
        } else {
            self.card_kind(k)
        }
    }

    fn name_with(&self, k: &Ship, gap: &str) -> String {
        let join = |pre: Option<String>| match pre {
            Some(p) if !k.name.is_empty() => format!("{p}{gap}{}", k.name),
            Some(p) => p,
            None => k.name.clone(),
        };
        if k.is_station() {
            return join(self.card_text(&format!("ShipType.TypeName.{}", self.station_kind(k.id))));
        }
        match k.look.label {
            // Доминатор: `ShipType.Dominator.<серия>.<вид>` + имя; босс (вид 0) —
            // одна эта строка.
            LABEL_DOMINATOR => {
                let (kind, series) = k.look.dominator.unwrap_or((1, 0));
                // Особый ключ вида от скрипта: `ShipType.Dominator.<серия>.<ключ>`, иначе `ShipType.TypeName.<ключ>`.
                let own = &k.ai.type_key;
                let class = if own.is_empty() {
                    SERIES
                        .get(usize::from(series))
                        .and_then(|s| self.card_text(&format!("ShipType.Dominator.{s}.{kind}")))
                        .or_else(|| self.card_text("ShipType.TypeName.Kling"))
                } else {
                    SERIES
                        .get(usize::from(series))
                        .and_then(|s| self.card_text(&format!("ShipType.Dominator.{s}.{own}")))
                        .or_else(|| self.card_text(&format!("ShipType.TypeName.{own}")))
                };
                if kind == 0 || self.ai.bosses.contains(&k.id) {
                    class.unwrap_or_else(|| k.name.clone())
                } else {
                    join(class)
                }
            }
            LABEL_TRANCLUCATOR if k.name.is_empty() => {
                let base = self
                    .card_text("Artefacts.ArtTranclucator.Name")
                    .unwrap_or_else(|| "Транклюкатор".into());
                format!("{base}-{}", k.id)
            }
            LABEL_TRANCLUCATOR => k.name.clone(),
            _ => {
                let Some(key) = Self::type_word(k) else {
                    return k.name.clone();
                };
                let race = usize::try_from(k.race).ok().and_then(|r| RACES.get(r));
                let pre = race
                    .and_then(|r| self.card_text(&format!("ShipType.{r}.{key}")))
                    .or_else(|| self.card_text(&format!("ShipType.TypeName.{key}")));
                join(pre)
            }
        }
    }

    /// Название вида корабля `ShipType.TypeName.<ключ>`: станция — по виду станции, прочие — особый ключ
    /// скрипта, доминатор, транклюкатор или обычный ключ вида.
    pub(crate) fn type_name(&self, k: &Ship) -> Option<String> {
        let key = self.type_name_key(k)?;
        self.card_text(&format!("ShipType.TypeName.{key}"))
    }

    /// Ключ `ShipType.TypeName.<ключ>` вида корабля.
    pub fn type_name_key<'a>(&'a self, k: &'a Ship) -> Option<&'a str> {
        if k.is_station() {
            return Some(self.station_kind(k.id));
        }
        match k.look.label {
            _ if !k.ai.type_key.is_empty() => Some(k.ai.type_key.as_str()),
            LABEL_DOMINATOR => Some("Kling"),
            LABEL_TRANCLUCATOR => Some("Tranclucator"),
            _ => Self::kind_key(k),
        }
    }

    /// Строка типа: рейнджер (и игрок) — характер по карьере; станция — нет; особый ключ вида — `ShipType.TypeName.<ключ>`;
    /// доминатор — `Kling`; транклюкатор — `Tranclucator`; прочие — `ShipType.TypeName.<вид>`.
    fn card_kind(&self, k: &Ship) -> Option<String> {
        if k.is_station() {
            return None;
        }
        match k.look.label {
            LABEL_RANGER | 255 => Some(self.character(k)).filter(|c| !c.is_empty()),
            _ if !k.ai.type_key.is_empty() => {
                self.card_text(&format!("ShipType.TypeName.{}", k.ai.type_key))
            }
            LABEL_DOMINATOR => self.card_text("ShipType.TypeName.Kling"),
            LABEL_TRANCLUCATOR => self.card_text("ShipType.TypeName.Tranclucator"),
            _ => Self::kind_key(k)
                .and_then(|key| self.card_text(&format!("ShipType.TypeName.{key}"))),
        }
    }

    /// Ключ вида для имени: особый ключ скрипта (`ai.type_key`, `ShipType(к, ключ)`), иначе обычный [`Self::kind_key`].
    fn type_word(k: &Ship) -> Option<&str> {
        if k.ai.type_key.is_empty() {
            Self::kind_key(k)
        } else {
            Some(k.ai.type_key.as_str())
        }
    }

    /// Характер по карьере: строка `ShipCharacter.NN` (у женщины-человека —
    /// `ShipCharacterFemale.NN`) с наибольшим сходством `Σ (100 − |статус − столбец|) div 3`, при равенстве — первая.
    pub fn character(&self, s: &Ship) -> String {
        let block = if s.race == 2 && (25..=32).contains(&s.ai.face) {
            "ShipCharacterFemale"
        } else {
            "ShipCharacter"
        };
        let mut best: Option<(i32, String)> = None;
        for n in 0..100 {
            let Some(line) = self.ai.texts.get(&format!("{block}.{n:02}")) else {
                break;
            };
            let parts: Vec<&str> = line.split(',').map(str::trim).collect();
            let v: Vec<i32> = parts
                .iter()
                .take(3)
                .filter_map(|x| x.parse().ok())
                .collect();
            if parts.len() < 4 || v.len() < 3 {
                continue;
            }
            let sim = (0..3)
                .map(|c| 100 - (i32::from(s.ai.career[c]) - v[c]).abs())
                .sum::<i32>()
                / 3;
            if best.as_ref().is_none_or(|b| sim > b.0) {
                best = Some((sim, parts[3..].join(",")));
            }
        }
        best.filter(|b| b.0 > 0).map(|b| b.1).unwrap_or_default()
    }
}

impl World {
    /// Эмблема груза корабля `k`: фракция корабля — своя у скриптовой, серия у доминатора,
    /// иначе владелец; «никто» — `None`.
    pub fn cargo_emblem(&self, k: &Ship) -> String {
        match self.ship_faction_name(k.id) {
            Some(f) => self.faction_emblem(f).unwrap_or_default(),
            None => format!("Bm.Race.Emblem.2{}", emblem_name(k).unwrap_or("None")),
        }
    }

    /// Картинка эмблемы особой фракции `f`: ключ `Data.Race.Emblem.2<f>` — «вид,ресурс», берётся
    /// часть после первой запятой; нет ключа — нет картинки.
    pub(crate) fn faction_emblem(&self, f: &str) -> Option<String> {
        let v = self.cfg_main.get(&format!("Data.Race.Emblem.2{f}"))?;
        let res = v.split_once(',').map_or(v, |(_, r)| r).trim();
        (!res.is_empty()).then(|| res.to_string())
    }
}

/// Имя эмблемы корабля: доминатор — его серия, иначе владелец (`Maloc`…`Gaal`, `Kling`, `PirateClan`); владелец 6
/// («никто») — нет.
fn emblem_name(k: &Ship) -> Option<&'static str> {
    if let Some((_, series)) = k.look.dominator {
        return SERIES.get(usize::from(series)).copied().or(Some("Kling"));
    }
    match k.owner {
        0..=4 => Some(RACES[k.owner as usize]),
        5 => Some("Kling"),
        7 => Some("PirateClan"),
        _ => None,
    }
}
