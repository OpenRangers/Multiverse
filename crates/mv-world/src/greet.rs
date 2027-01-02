/// Полосы рейтинга 1…5 (`PlayerRating`).
const RATING: [&str; 5] = ["Mini", "Small", "Average", "Big", "Huge"];

use crate::ai::ranger::planet_relation;
use crate::ai::view::{
    FORBIDDEN_CONSTELLATION, LABEL_DOMINATOR, LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER,
    LABEL_TRANSPORT, OWNER_PIRATES, SIDE_COALITION, SIDE_DOMINATORS, View,
};
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Правило `GovGreetings.<number>`: условия как в `Lang.dat` (без `Text`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GreetingRule {
    pub number: u32,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
}

/// Выбранное приветствие: номер правила, планета-цель и числа товара правила (запас, цена покупки игроком, цена продажи
/// игроком) у текущей планеты и у цели.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Greeting {
    pub rule: u32,
    pub to_planet: Option<PlanetId>,
    pub goods: Option<[i64; 3]>,
    pub to_goods: Option<[i64; 3]>,
}

const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
const GOODS: [&str; 8] = [
    "Food",
    "Medicine",
    "Technics",
    "Luxury",
    "Minerals",
    "Alcohol",
    "Arms",
    "Narcotics",
];
const SIZES: [&str; 5] = ["Zero", "Mini", "Small", "Average", "Big"];
const ECONOMY: [&str; 3] = ["Agriculture", "Mixed", "Industrial"];
const GOVERNMENT: [&str; 5] = [
    "Anarchy",
    "Dictatorship",
    "Monarchy",
    "Republic",
    "Democracy",
];
const RANKS: [&str; 8] = [
    "Rookie",
    "Cadet",
    "Pilot",
    "Wingman",
    "Leader",
    "Ace",
    "Commander",
    "Admiral",
];
const PIRATE_RANKS: [&str; 8] = [
    "Noobie", "Kid", "Rader", "Skipper", "Rough", "Ataman", "Khan", "Baron",
];

/// `Si[a, b](z)`.
fn si(a: i64, b: i64, z: i64) -> i64 {
    a + (z as u32 % (b - a + 1).max(1) as u32) as i64
}

/// Имя размера `0…5` (`Huge` — 5).
fn size_name(i: usize) -> &'static str {
    SIZES.get(i).copied().unwrap_or("Huge")
}

/// Ближайший из пяти уровней (при равенстве — больший); 0 — всегда `Zero`.
fn size_of(x: i64, levels: [i64; 5]) -> usize {
    if x == 0 {
        return 0;
    }
    let mut best = 0;
    for (i, l) in levels.iter().enumerate() {
        if (x - l).abs() <= (x - levels[best]).abs() {
            best = i;
        }
    }
    best + 1
}

/// Уровень отношения (`War` 0…9, `Bad` 10…29, `Normal` 30…59, `Good` 60…79, `Best` 80…100).
fn relation_name(r: i32) -> &'static str {
    match r {
        ..=9 => "War",
        10..=29 => "Bad",
        30..=59 => "Normal",
        60..=79 => "Good",
        _ => "Best",
    }
}

/// Уровень отношения планеты `p` к игроку `s` в условиях правил: на главной пиратской для стоящего на
/// ней 0…9 — `Bad`, а не `War`.
fn relation_word(v: &View, p: &Planet, s: &Ship) -> &'static str {
    match relation_name(planet_relation(v, p, s)) {
        "War" if p.ai.main_pirate && s.planet == Some(p.id) => "Bad",
        n => n,
    }
}

/// Условия одного правила.
struct Rule<'a>(&'a BTreeMap<String, String>);

impl Rule<'_> {
    fn get(&self, k: &str) -> Option<&str> {
        self.0.get(k).map(|v| v.trim())
    }

    /// Список «подстрокой»: нет поля — всё равно.
    fn list(&self, k: &str, name: &str) -> bool {
        self.get(k).is_none_or(|v| v.contains(name))
    }

    /// `Yes` — должно быть, `No` — не должно, иначе — всё равно.
    fn yes_no(&self, k: &str, fact: bool) -> bool {
        match self.get(k) {
            Some("Yes") => fact,
            Some("No") => !fact,
            _ => true,
        }
    }

    /// Бой: `Any` — всё равно, `Yes` — должен быть, иначе (и без поля) — не должно быть.
    fn battle(&self, k: &str, fact: bool) -> bool {
        match self.get(k) {
            Some("Any") => true,
            Some("Yes") => fact,
            _ => !fact,
        }
    }

    /// Число кораблей: цифра подстрокой, `Many` — 10 и больше.
    fn count(&self, k: &str, n: usize) -> bool {
        self.get(k).is_none_or(|v| {
            if n >= 10 {
                v.contains("Many")
            } else {
                v.contains(&n.to_string())
            }
        })
    }

    fn priority(&self) -> i64 {
        self.get("Priority")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(10)
    }

    fn goods(&self) -> Option<usize> {
        let g = self.get("Goods")?;
        GOODS.iter().position(|x| *x == g)
    }
}

impl World {
    /// Приветствие правительства планеты `planet` кораблю `sid`; не подошло ни одно правило — `None`.
    pub fn greeting(&self, sid: ShipId, planet: PlanetId) -> Option<Greeting> {
        let rules = &self.rules.greetings;
        let n = rules.len() as i64;
        if n == 0 {
            return None;
        }
        let s = self.ships.get(&sid)?;
        let p = self.planets.get(&planet)?;
        let v = View::new(self);
        let (id, day) = (i64::from(planet), i64::from(self.day));
        let mut order: Vec<usize> = (0..rules.len()).collect();
        for i in 0..=((n - 1) / 2) {
            let j = si(0, n - 1, id + 7 * i + day / 7) as usize;
            order.swap(i as usize, j);
        }
        let start = si(0, n - 1, (id * day) / 20);
        let mut best: Option<(i64, Greeting)> = None;
        for step in 1..=n {
            let slot = (start + step) % n;
            let rule = &rules[order[slot as usize]];
            let r = Rule(&rule.fields);
            let p_new = r.priority();
            if let Some((p_old, _)) = &best {
                let k = slot * (day / 20);
                if p_new * si(1, 100, id + k) < p_old * si(1, 100, id + k * 3) {
                    continue;
                }
            }
            if let Some(g) = self.rule_fits(&v, s, p, rule, &r) {
                best = Some((p_new, g));
                if p_new >= 50 {
                    break;
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Запас, цена покупки игроком, цена продажи игроком товара `k` планеты `p`.
    fn goods_numbers(&self, s: &Ship, p: &Planet, k: usize) -> [i64; 3] {
        let slot = &p.econ.market[k];
        let level = self.trade_skill(s) as usize;
        [
            i64::from(slot.count),
            i64::from(slot.buy.max(1)),
            crate::ai::trade::sale_price_with(&self.rules.balance.factors, slot, level),
        ]
    }

    /// Товарные условия с приставкой `pre` (`CurPlanet` / `ToPlanet`): законность, запас, цены.
    fn goods_fit(&self, r: &Rule, pre: &str, s: &Ship, p: &Planet, k: usize) -> bool {
        let b = self.price_bounds()[k];
        let z = f64::from(b.stock);
        let stock = [0.1, 0.5, 1.0, 1.5, 2.0].map(|f| (z * f).round_ties_even() as i64);
        let (lo, hi) = (i64::from(b.min), i64::from(b.max));
        let mid = (lo + hi) / 2;
        let price = [lo, (lo + mid) / 2, mid, (mid + hi) / 2, hi];
        let [cnt, sale, buy] = self.goods_numbers(s, p, k);
        r.yes_no(
            &format!("{pre}GoodsPermit"),
            crate::planetcmd::legal_by_table(p, k),
        ) && r.list(&format!("{pre}GoodsCnt"), size_name(size_of(cnt, stock)))
            && r.list(&format!("{pre}GoodsSale"), size_name(size_of(sale, price)))
            && r.list(&format!("{pre}GoodsBuy"), size_name(size_of(buy, price)))
    }

    /// Корабли списка звезды по метке, где бы они ни были, и летящие в неё гипером, кроме кораблей с
    /// особым ключом названия типа и кораблей скрипта с текстом состояния, не больше 10.
    fn star_count(&self, star: StarId, label: u8) -> usize {
        self.ships
            .in_star(star)
            .filter(|s| {
                // У игрока на панели метка 255, но в счёте звезды он рейнджер.
                (if s.human { LABEL_RANGER } else { s.look.label }) == label
                    && s.ai.type_key.is_empty()
                    && !self.script_text_set(s.id)
            })
            .take(10)
            .count()
    }

    /// Поля `<Вид><pre>` правила (`…InCurStar`, `…InToStar`): счёт кораблей каждого вида в звезде.
    fn kinds_count(&self, r: &Rule, pre: &str, star: StarId) -> bool {
        [
            ("Kling", LABEL_DOMINATOR),
            ("Pirate", LABEL_PIRATE),
            ("Ranger", LABEL_RANGER),
            ("Transport", LABEL_TRANSPORT),
            ("Warrior", LABEL_MILITARY),
        ]
        .into_iter()
        .all(|(kind, label)| {
            let field = format!("{kind}{pre}");
            r.get(&field).is_none() || r.count(&field, self.star_count(star, label))
        })
    }

    /// Бой с доминаторами и с пиратами в звезде: признак «бой» звезды и итог расчёта
    /// сторон со всеми поправками и гарнизонами.
    fn battles(&self, star: StarId) -> (bool, bool) {
        if !self.stars.get(&star).is_some_and(|st| st.ai.battle) {
            return (false, false);
        }
        let p = self.presence(star);
        (p.dominators, p.pirates)
    }

    /// Полоса рейтинга игрока 1…5: `p = Round(remap_clamped(N − место; 0 → 0, N − 1 →
    /// 100))` по всем рейнджерам списка; 0…10 → 1, 11…40 → 2, 41…60 → 3, 61…90 → 4, 91…100 → 5.
    fn rating_band(&self, sid: ShipId) -> usize {
        let (place, n) = self.rating_place_all(sid);
        let p = crate::speed::lerp_clamped(
            n.saturating_sub(place) as f64,
            0.0,
            0.0,
            n.saturating_sub(1) as f64,
            100.0,
        )
        .round_ties_even() as i64;
        match p {
            ..=10 => 1,
            11..=40 => 2,
            41..=60 => 3,
            61..=90 => 4,
            _ => 5,
        }
    }

    /// Правило подходит: игрок, планета, товар, звезда, галактика, планета-цель.
    fn rule_fits(
        &self,
        v: &View,
        s: &Ship,
        p: &Planet,
        rule: &GreetingRule,
        r: &Rule,
    ) -> Option<Greeting> {
        let name = |t: &[&'static str], i: i64| {
            usize::try_from(i)
                .ok()
                .and_then(|i| t.get(i).copied())
                .unwrap_or("-")
        };
        let career = crate::gov::main_career(s);
        let (dom, pir) = self.battles(p.star);
        let t = &self.ai.boss_turns;
        // Рейтинг: пустое поле и `Any` — всё равно, иначе полоса подстрокой (`Zero` не распознаётся).
        let rating = r
            .get("PlayerRating")
            .filter(|x| !x.is_empty() && *x != "Any")
            .is_none_or(|x| x.contains(RATING[self.rating_band(s.id) - 1]));
        let turn = |i: usize| t.get(i).copied().unwrap_or(0);
        let ok = rating
            && r.list("PlayerRace", name(&RACES, i64::from(s.race)))
            && r.list("PlayerStatus", career)
            && r.list("PlayerRank", name(&RANKS, i64::from(s.ai.rank)))
            && r.list(
                "PlayerPirateRank",
                name(&PIRATE_RANKS, i64::from(s.ai.pirate_rank)),
            )
            && r.list("CurPlanetRace", name(&RACES, i64::from(p.race)))
            && r.yes_no("CurPlanetPirateClan", p.owner == OWNER_PIRATES)
            && r.yes_no("CurPlanetRaceIsPlayerRace", p.race == s.race)
            && r.list("CurPlanetRelations", relation_word(v, p, s))
            && r.list(
                "CurPlanetEconomy",
                name(&ECONOMY, i64::from(p.econ.economy)),
            )
            && r.list(
                "CurPlanetGoverment",
                name(&GOVERNMENT, i64::from(p.econ.government)),
            )
            && r.battle("CurStarInBattle", dom)
            && r.battle("CurStarInBattlePirates", pir)
            && self.kinds_count(r, "InCurStar", p.star)
            && r.yes_no("CoalitionAlreadyDefeated", turn(13) != 0)
            && r.yes_no(
                "DominatorsAlreadyDefeated",
                turn(8) != 0 && turn(9) != 0 && turn(10) != 0,
            );
        if !ok {
            return None;
        }
        let k = r.goods();
        if let Some(k) = k
            && !self.goods_fit(r, "CurPlanet", s, p, k)
        {
            return None;
        }
        let to_planet = match r.get("ToPlanetRace") {
            Some(_) => Some(self.target_planet(v, s, p, r, k)?),
            None => None,
        };
        Some(Greeting {
            rule: rule.number,
            to_planet: to_planet.map(|t| t.id),
            goods: k.map(|k| self.goods_numbers(s, p, k)),
            to_goods: k.zip(to_planet).map(|(k, t)| self.goods_numbers(s, t, k)),
        })
    }

    /// Планета-цель: первые 8 звёзд списка расстояний, условия звезды, планеты по порядку кроме текущей.
    fn target_planet<'w>(
        &'w self,
        v: &View<'w>,
        s: &Ship,
        cur: &Planet,
        r: &Rule,
        k: Option<usize>,
    ) -> Option<&'w Planet> {
        let any_race = r.get("ToPlanetRace") == Some("Any");
        for star in v.stars_by_dist(cur.star).into_iter().take(8) {
            let st = self.stars.get(&star)?;
            let c = st.ai.constellation;
            let visible = self
                .ai
                .constellations
                .iter()
                .find(|x| x.id == c)
                .is_none_or(|x| self.constellation_open_for(Some(s.id), x));
            let place = match r.get("ToPlanetInCurStar") {
                Some("Any") => true,
                Some("No") => star != cur.star,
                _ => star == cur.star,
            };
            // Поля нет — как `No`: именно коалиция и без признака боя. Бой —
            // признак звезды, кто в нём участвует, не смотрится.
            let control = match r.get("ToStarControlByKling") {
                Some("Any") => true,
                Some("Yes") => st.ai.control[0] == SIDE_DOMINATORS,
                _ => st.ai.control[0] == SIDE_COALITION,
            };
            if !visible
                || c == FORBIDDEN_CONSTELLATION
                || st.ai.faction
                || !place
                || !control
                || !r.battle("ToStarInBattle", st.ai.battle)
                || !self.kinds_count(r, "InToStar", star)
            {
                continue;
            }
            let found = v.planets_of(star).into_iter().find(|t| {
                t.id != cur.id
                    && ((0..=4).contains(&t.owner) || t.owner == OWNER_PIRATES)
                    && self.target_fits(v, s, cur, t, r, k, any_race)
            });
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// Условия планеты-цели.
    #[allow(clippy::too_many_arguments)]
    fn target_fits(
        &self,
        v: &View,
        s: &Ship,
        cur: &Planet,
        t: &Planet,
        r: &Rule,
        k: Option<usize>,
        any_race: bool,
    ) -> bool {
        let race = usize::try_from(t.race).ok().and_then(|i| RACES.get(i));
        let relation_ok = match r.get("ToPlanetRelations") {
            None => true,
            Some(_) if t.owner == OWNER_PIRATES => false,
            Some(_) => r.list("ToPlanetRelations", relation_name(planet_relation(v, t, s))),
        };
        (any_race || race.is_some_and(|x| r.list("ToPlanetRace", x)))
            && race.is_some()
            && r.yes_no("ToPlanetRaceIsPlayerRace", t.race == s.race)
            && r.yes_no("ToPlanetRaceIsCurPlanetRace", t.race == cur.race)
            && relation_ok
            && k.is_none_or(|k| self.goods_fit(r, "ToPlanet", s, t, k))
            && r.list(
                "ToPlanetEconomy",
                ECONOMY
                    .get(usize::from(t.econ.economy))
                    .copied()
                    .unwrap_or("-"),
            )
            && r.list(
                "ToPlanetGoverment",
                GOVERNMENT
                    .get(usize::from(t.econ.government))
                    .copied()
                    .unwrap_or("-"),
            )
    }
}
