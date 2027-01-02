use crate::ai::ranger::planet_relation;
use crate::ai::view::{FORBIDDEN_CONSTELLATION, OWNER_PIRATES, View};
use crate::cmd::{Command, Reject};
use crate::econ::remap;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const GOV_SHARE_CHECK: bool = true;
/// Вид «доставка».
pub const DELIVERY: u8 = 0;
/// Вид предмета «бесполезный» (посылка).
pub const USELESS: u8 = 70;

const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
const CAREERS: [&str; 3] = ["Trader", "Pirate", "Warrior"];
/// Число `c` вариантов текста: «у вас уже есть», «не доверяем», «война в системе», «нет заданий».
const C_HAVE: i32 = 165_856;
const C_DISTRUST: i32 = 23_236;
const C_WAR: i32 = 118_123;
const C_NONE: i32 = 1_895_643;
/// Сдвиг вариантов ответа на согласие.
const C_TAKEN: i32 = 902_983;

/// Задание в списке рейнджера: вид, номер `Quest.<…>.<номер>`, срок (день),
/// награда, заказчик, цель (у доставки — планета), «выполнено», готовые
/// тексты: описание и сдача — собраны при согласии, особый — при гибели охраняемого после успеха.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quest {
    pub kind: u8,
    pub number: u16,
    pub deadline: i32,
    pub reward: i32,
    pub planet: PlanetId,
    pub target: u32,
    #[serde(default)]
    pub done: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Текст сдачи; пусто — задание из старого сохранения, клиент собирает его по ключу.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub end: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub special: String,
    /// День взятия.
    #[serde(default)]
    pub taken: u32,
    /// Планетный квест этого задания первым прошёл товарищ и снял номер с планеты, а владелец задания свой ещё не играл:
    /// номер квеста — из задания.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
}

/// Цели игрока для ИИ: цель уничтожения (вид 1), охраняемый корабль (вид 4) и охраняемая звезда. Запомненные значения у корабля игрока: пересчитываются из **невыполненных** заданий
/// списка только при запросе задания, уходе записи в старый список, гибели цели вида 1 и охраняемого после успеха и при
/// загрузке (`World::refresh_aims`); согласие и успех охраны по сроку их не трогают — поэтому охота ИИ начинается со
/// следующего пересчёта, а после успеха идёт до него.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestAims {
    #[serde(default)]
    pub kill: ShipId,
    #[serde(default)]
    pub guard: ShipId,
    #[serde(default)]
    pub star: StarId,
}

impl QuestAims {
    pub fn is_empty(&self) -> bool {
        self.kill == 0 && self.guard == 0 && self.star == 0
    }
}

/// Новость игроку при провале задания: по сроку или гибелью корабля.
pub(crate) enum FailNews {
    Time,
    /// Ключ `GalaxyNews.Quest.Failure.<…>`, полное имя погибшего и звезда гибели.
    Dead(&'static str, String, StarId),
}

/// Запись старого списка: заказчик, вид, номер, успех, отвергнуто навсегда.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldQuest {
    /// Описание при согласии; у отказа навсегда служебная метка PlanetQuestClose.
    #[serde(default)]
    pub text: String,
    pub planet: PlanetId,
    pub kind: u8,
    pub number: u16,
    #[serde(default)]
    pub success: bool,
    #[serde(default)]
    pub rejected: bool,
}

/// Запись доставки `Quest.SendLetter.<номер>`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Letter {
    #[serde(default)]
    pub from_race: String,
    #[serde(default)]
    pub to_race: String,
    #[serde(default)]
    pub player_race: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub sys_name: String,
}

/// Номер задания видов 1, 3, 4 `Quest.<KillShip|DefSystem|DefShip>.<номер>`: строки годности.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestRec {
    #[serde(default)]
    pub planet_race: String,
    #[serde(default)]
    pub player_race: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub ship_type: String,
    #[serde(default)]
    pub ship_race: String,
    #[serde(default)]
    pub in_this_system: Option<String>,
}

/// Бесполезный предмет `UselessItems.<имя>`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Useless {
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub size: i32,
    #[serde(default)]
    pub cost: String,
}

/// Таблицы заданий из `Lang.dat`: базовые числа видов 0…4, записи доставки по номерам, посылки.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestRules {
    #[serde(default)]
    pub turns: Vec<i32>,
    #[serde(default)]
    pub money_base: Vec<i32>,
    #[serde(default)]
    pub money_perc: Vec<i32>,
    #[serde(default)]
    pub points: Vec<i32>,
    #[serde(default)]
    pub letters: Vec<Letter>,
    /// Номера видов 1 (`KillShip`), 3 (`DefSystem`), 4 (`DefShip`).
    #[serde(default)]
    pub kill: Vec<QuestRec>,
    #[serde(default)]
    pub def_system: Vec<QuestRec>,
    #[serde(default)]
    pub def_ship: Vec<QuestRec>,
    #[serde(default)]
    pub useless: BTreeMap<String, Useless>,
    /// Строки сообщений заданий `Quest.Info.*`: ключ без `Quest.Info.` → текст.
    #[serde(default)]
    pub info: BTreeMap<String, String>,
}

/// Реплика правительства: ключ `Lang.dat` и зерно варианта — вариант `ключ`, `ключ1`, … выбирается как
/// `pick mod число_вариантов`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Line {
    pub key: String,
    pub pick: u32,
}

/// Предложение доставки: задание до торга, звезда цели, расстояние до неё и шаги торга.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Offer {
    pub quest: Quest,
    pub star: StarId,
    pub dist: i64,
    pub step_reward: i32,
    pub step_days: i32,
}

/// Ответ на запрос или согласие.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Talk {
    /// Отказ: текст и снова главное меню.
    Refuse(Line),
    Offer(Offer),
    /// Согласие: задание записано, посылка в трюме.
    Taken {
        quest: Quest,
        parcel: u32,
        line: Line,
    },
    /// «Мне надо подумать» — мир не меняется.
    Declined,
    /// Предложение планетарного боя: карта — номер в `Rules::robots` и блок `RobotsMap`,
    /// реплика перед выбором поддержки (`GovBeforeBattle` / `…NoReinforcements`), подкрепления нет.
    Robot {
        map: usize,
        id: String,
        before: Line,
        no_reinforcements: bool,
    },
}

/// Сданное задание: запись, ключ текста сдачи, опыт.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Handed {
    pub quest: Quest,
    pub key: String,
    pub points: i64,
    /// Готовый текст сдачи, собранный при согласии (особый — при гибели охраняемого); у вида 2 из старого сохранения —
    /// сообщение правительства из квеста. Пусто — текст по ключу.
    pub text: String,
    /// Строки дополнительной награды: пусто — награды нет.
    pub award: Vec<String>,
}

/// Последний экран разговора с правительством для ответа сервера и сохранения.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GovTalk {
    pub planet: PlanetId,
    pub handed: Option<Handed>,
    /// Приветствие — при открытии экрана.
    pub greeting: Option<crate::greet::Greeting>,
    /// Церемония освобождения при входе: готовый текст.
    pub ceremony: Option<String>,
    pub talk: Option<Talk>,
    /// Приветствие «тюрьма» или «после тюрьмы»: реплика и единственный ответ; других
    /// ответов нет.
    pub prison: Option<crate::prison::PrisonTalk>,
}

/// `Si[a, b](z)`.
fn si(a: i32, b: i32, z: u32) -> i32 {
    if b < a {
        return a;
    }
    (z % (b - a + 1) as u32) as i32 + a
}

/// `Sf(z; a, b)`.
pub(crate) fn sf(z: u32, a: f64, b: f64) -> f64 {
    f64::from(si((1000.0 * a + 1.0) as i32, (1000.0 * b + 1.0) as i32, z)) / 1000.0
}

pub(crate) fn round(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// `Сотни(x)` и `Десятки(x)`.
pub(crate) fn floor_to(x: f64, step: i64) -> i64 {
    round(x) / step * step
}

/// «Деньги размера» посылки по слову и среднему капиталу.
fn money_of_size(cfg: &crate::balance::Delivery, word: &str, k: f64) -> f64 {
    let (x, cap) = match word {
        "Mini" => (k * cfg.mini, cfg.mini_cap),
        "Small" => (k / cfg.small_div, cfg.small_cap),
        "Average" => (k * cfg.average, cfg.average_cap),
        "Big" => (k * cfg.big, cfg.big_cap),
        "Huge" => (k / cfg.huge_div, cfg.huge_cap),
        _ => return 0.0,
    };
    let x = round(x) as f64;
    if x > cap {
        cap + round((x - cap) * cfg.over) as f64
    } else {
        x
    }
}

/// Производитель посылки по имени расы (`Pirate…` — пираты).
fn owner_of(name: &str) -> u8 {
    if name.starts_with("Pirate") {
        return OWNER_PIRATES as u8;
    }
    RACES.iter().position(|r| *r == name).unwrap_or(0) as u8
}

/// Главная карьера: наибольший статус, при равенстве — торговец, затем пират.
pub(crate) fn main_career(s: &Ship) -> &'static str {
    let c = s.ai.career;
    let mut best = 0;
    for i in 1..3 {
        if c[i] > c[best] {
            best = i;
        }
    }
    CAREERS[best]
}

/// Расовые условия строки `FromRace` / `ToRace` для планеты.
pub(crate) fn race_fits(rule: &str, p: &Planet) -> bool {
    let pirate = p.owner == OWNER_PIRATES;
    let race = usize::try_from(p.race).ok().and_then(|r| RACES.get(r));
    race.is_some_and(|r| rule.contains(r))
        && !(rule.contains("OnlyPirate") && !pirate)
        && !(rule.contains("OnlyNonPirate") && pirate)
}

/// Поиск предложения одного вида.
type OfferFn = fn(&World, &View, &Ship, &Planet) -> Option<Offer>;

impl World {
    /// Номер суток как знаковое 32-битное.
    fn n(&self) -> i32 {
        self.day as i32
    }

    /// Зерно варианта текста: `(N + зерно · (N div d) + c) div 10`.
    fn pick(&self, seed: i32, d: i32, c: i32) -> u32 {
        let n = self.n();
        (n.wrapping_add(seed.wrapping_mul(n / d).wrapping_add(c))
            / self.rules.balance.delivery.pick_period) as u32
    }

    fn refuse(&self, p: &Planet, key: &str, c: i32) -> Talk {
        Talk::Refuse(Line {
            key: format!("FormGov.DontQuest.{key}"),
            pick: self.pick(p.seed, 5, c),
        })
    }

    /// Ответ на «Есть ли для меня специальное задание?» корабля `sid` у планеты `planet`: отказ или предложение.
    /// Корабль не обязан стоять на планете.
    pub fn gov_offer(&self, sid: ShipId, planet: PlanetId) -> Option<Talk> {
        let s = self.ships.get(&sid)?;
        let p = self.planets.get(&planet)?;
        let war = self.stars.get(&p.star).is_some_and(|st| st.ai.battle);
        let war_key = if p.owner == OWNER_PIRATES {
            "WarInSystemPirate"
        } else {
            "WarInSystem"
        };
        if war {
            return Some(self.refuse(p, war_key, C_WAR));
        }
        // Планетарный бой: до обычных заданий.
        if let Some(t) = self.robot_offer(sid, planet) {
            return Some(t);
        }
        // Заказчик занят, пока взявший в сети. Задания ушедших сохраняются.
        let taken = self
            .ships
            .values()
            .filter(|x| {
                x.id == sid
                    || x.player
                        .is_some_and(|id| self.online.is_empty() || self.online.contains(&id))
            })
            .any(|x| x.ai.quests.iter().any(|q| q.planet == planet));
        if taken {
            return Some(self.refuse(p, "YouHaveQuest", C_HAVE));
        }
        let v = View::new(self);
        if planet_relation(&v, p, s) < self.rules.balance.delivery.offer_relation {
            return Some(self.refuse(p, "Distrust", C_DISTRUST));
        }
        let has = |k: u8| s.ai.quests.iter().any(|q| q.kind == k);
        if !has(DELIVERY)
            && self.share_passes(p)
            && let Some(o) = self.delivery(&v, s, p)
        {
            return Some(Talk::Offer(o));
        }
        // Виды 1, 2, 3, 4 по порядку.
        use crate::gov_kinds::{DEF_SHIP, DEF_SYSTEM, KILL};
        use crate::planet_quest::PLANET_QUEST;
        let kinds: [(u8, OfferFn); 4] = [
            (KILL, World::kill_offer),
            (PLANET_QUEST, World::tq_offer),
            (DEF_SYSTEM, World::def_system_offer),
            (DEF_SHIP, World::def_ship_offer),
        ];
        for (kind, find) in kinds {
            if !has(kind)
                && self.kind_share(p, kind)
                && let Some(o) = find(self, &v, s, p)
            {
                return Some(Talk::Offer(o));
            }
        }
        Some(self.refuse(p, "WeDontHaveQuest", C_NONE))
    }

    /// «Доля правления» вида 0: `Frac(f32(зерно / ((N + 111) div 10))) < 0,2`.
    fn share_passes(&self, p: &Planet) -> bool {
        let delivery = &self.rules.balance.delivery;
        if !GOV_SHARE_CHECK {
            return true;
        }
        crate::gov_kinds::share_frac(p.seed, (self.n() + 111) / delivery.chance_period)
            < delivery.chance
    }

    /// Звезда годится для цели: без доминаторов, не созвездие 20, созвездие открыто на карте.
    fn target_star_ok(&self, sid: ShipId, star: StarId) -> bool {
        let Some(st) = self.stars.get(&star) else {
            return false;
        };
        let c = st.ai.constellation;
        st.ai.quest_counts.dominators == 0
            && c != FORBIDDEN_CONSTELLATION
            && self
                .ai
                .constellations
                .iter()
                .find(|x| x.id == c)
                .is_none_or(|x| self.constellation_open_for(Some(sid), x))
    }

    fn delivery(&self, v: &View, s: &Ship, from: &Planet) -> Option<Offer> {
        let delivery = &self.rules.balance.delivery;
        let list = v.stars_by_dist(from.star);
        let n = list.len() as i32;
        for a in 1..=delivery.attempts {
            let i = si(
                n / delivery.near_div,
                n / delivery.far_div,
                ((a + self.n()) / delivery.delivery_period) as u32,
            );
            let Some(&star) = list.get(i as usize) else {
                continue;
            };
            if !self.target_star_ok(s.id, star) {
                continue;
            }
            for p in v.planets_of(star) {
                let owner_ok = (0..=4).contains(&p.owner) || p.owner == OWNER_PIRATES;
                if !owner_ok || p.no_landing || planet_relation(v, p, s) < delivery.destination {
                    continue;
                }
                if let Some(q) = self.letter_number(s, from, p) {
                    return Some(self.offer(s, from, p, q, v.dist_round(from.star, star)));
                }
            }
        }
        None
    }

    /// Номер доставки: `Q₀`, ещё раз `Q₀`, затем `Si[0, C − 1](z + 37k)`, `k = 1…C − 2`.
    fn letter_number(&self, s: &Ship, from: &Planet, to: &Planet) -> Option<u16> {
        let c = self.rules.quests.letters.len() as i32;
        if c == 0 {
            return None;
        }
        let z = from.seed.wrapping_add(self.n()) / self.rules.balance.delivery.letter_period;
        let at = |z: i32| si(0, c - 1, z as u32) as u16;
        let q0 = at(z);
        [q0, q0]
            .into_iter()
            .chain((1..=c - 2).map(|k| at(z.wrapping_add(37 * k))))
            .find(|&q| self.letter_fits(s, from, to, q))
    }

    /// Номер годится: расы заказчика и цели, раса игрока, старый список игрока, карьера.
    fn letter_fits(&self, s: &Ship, from: &Planet, to: &Planet, q: u16) -> bool {
        let Some(l) = self.rules.quests.letters.get(usize::from(q)) else {
            return false;
        };
        let player_race = usize::try_from(s.race).ok().and_then(|r| RACES.get(r));
        let status = l.status.trim();
        race_fits(&l.from_race, from)
            && race_fits(&l.to_race, to)
            && l.player_race
                .as_deref()
                .is_none_or(|pr| player_race.is_some_and(|r| pr.contains(r)))
            && !s
                .ai
                .old_quests
                .iter()
                .any(|o| o.kind == DELIVERY && o.number == q)
            && (status.is_empty() || status == "Any" || status.contains(main_career(s)))
    }

    /// Богатство игрока при последнем пересчёте.
    pub(crate) fn quest_wealth(&self, s: &Ship) -> f64 {
        f64::from(self.ship_measures(s).wealth)
    }

    /// Срок и награда предложения и шаги торга.
    fn offer(&self, s: &Ship, from: &Planet, to: &Planet, q: u16, d: i64) -> Offer {
        let n = i64::from(self.n());
        let diff = self.ai.difficulty;
        let mut t = (self.rules.balance.quests.delivery_base
            + self.rules.balance.quests.delivery_days
                * (d / self.rules.balance.quests.delivery_step + 1)) as f64;
        if s.gear.full_effect(24) {
            t = round(t * self.rules.balance.quests.health_term) as f64;
        }
        let deadline = n + round(t / self.rules.balance.difficulty.term(diff[5]));
        let reward = self.quest_reward(s, from, DELIVERY, 1.0);
        Offer {
            quest: Quest {
                kind: DELIVERY,
                number: q,
                deadline: deadline as i32,
                reward: reward as i32,
                planet: from.id,
                target: to.id,
                done: false,
                text: String::new(),
                end: String::new(),
                special: String::new(),
                taken: 0,
                open: false,
            },
            star: to.star,
            dist: d,
            step_reward: round(reward as f64 * self.rules.balance.quests.bargain_money) as i32,
            step_days: round((deadline - n) as f64 * self.rules.balance.quests.bargain_days) as i32,
        }
    }

    pub(crate) fn quest_reward(&self, s: &Ship, from: &Planet, kind: u8, m: f64) -> i64 {
        let r = &self.rules.quests;
        let i = usize::from(kind);
        let base = f64::from(r.money_base.get(i).copied().unwrap_or(1200));
        let perc = f64::from(r.money_perc.get(i).copied().unwrap_or(7));
        let k = f64::from(self.ai.avg_capital);
        let diff = self.ai.difficulty;
        let single = |x: f64| f64::from(x as f32);
        let cap = single(k * 0.01).min(single(self.quest_wealth(s) * 0.01));
        let mut x = base + round(single(single(perc * cap) * m)) as f64;
        x = round(single(x * self.rules.balance.difficulty.money(diff[5]))) as f64;
        if s.gear.full_effect(23) {
            let z = from.seed.wrapping_add(self.n()) / self.rules.balance.delivery.reward_period;
            x = round(
                x * sf(
                    z as u32,
                    self.rules.balance.quests.health_min,
                    self.rules.balance.quests.health_max,
                ),
            ) as f64;
        }
        let charm = f64::from(crate::ai::buy::skill_of(self, s, 4));
        x += round(single(x * charm * self.rules.balance.quests.charm)) as f64;
        floor_to(x, self.rules.balance.quests.payment_step)
    }

    /// Опыт за сдачу: `Десятки(Sf((с + N) div 100 + 123; 0,7, 1,5) · Round(remap(T; 2 → Б, 7 → 2Б)) / к)`.
    pub(crate) fn quest_points(&self, seed: i32, base: i32) -> i64 {
        let delivery = &self.rules.balance.delivery;
        let t = f64::from(crate::shopdata::tech_level(self));
        let z = (seed.wrapping_add(self.n()) / 100).wrapping_add(123) as u32;
        let b = f64::from(base);
        let base = round(remap(
            t,
            delivery.early_tech,
            delivery.late_tech,
            b,
            self.rules.balance.quests.experience_high * b,
        )) as f64;
        floor_to(
            sf(
                z,
                self.rules.balance.quests.experience_min,
                self.rules.balance.quests.experience_max,
            ) * base
                / self.rules.balance.difficulty.term(self.ai.difficulty[7]),
            self.rules.balance.quests.experience_step,
        )
    }

    /// Отношения после сдачи: заказчику `+ max(0, 70 − видимое отношение)` обычным
    /// правилом [`World::player_relation_add`]; у
    /// пиратского заказчика главная пиратская — шагами по видимому уровню (обычно до 90).
    pub(crate) fn reward_relations(&mut self, sid: ShipId, planet: PlanetId, pirate: bool) {
        let up = self
            .planet_relation_to(planet, sid)
            .map_or(0, |o| (self.rules.balance.quests.relation - o).max(0));
        if up > 0 {
            self.player_relation_add(planet, sid, up);
        }
        if pirate {
            self.reward_pirate_relations(sid);
        }
    }

    pub(crate) fn reward_pirate_relations(&mut self, sid: ShipId) {
        if let Some(m) = self.main_pirate_planet() {
            let on_m = self.ships.get(&sid).is_some_and(|s| s.planet == Some(m));
            for (from, to) in [
                (0, self.rules.balance.quests.pirate_hostile),
                (1, self.rules.balance.quests.pirate_bad),
                (2, self.rules.balance.quests.pirate_normal),
                (3, self.rules.balance.quests.pirate_good),
            ] {
                let Some(o) = self.planet_relation_to(m, sid) else {
                    break;
                };
                let mut lvl = crate::ship_talk::level(o);
                if lvl == 0 && on_m {
                    lvl = 1;
                }
                if lvl == from
                    && let Some(r) = self.raw_relation(m, sid)
                {
                    *r = to;
                }
            }
        }
    }

    /// Посылка: новый бесполезный предмет блока `sys` со следующим номером предмета галактики.
    fn parcel(&mut self, sys: &str) -> GearItem {
        let id = self.ai.next_item_id;
        self.ai.next_item_id = id.wrapping_add(1);
        self.parcel_item(sys, id)
    }

    /// Блок `UselessItems.<sys>`. Правила партии знают только посылки заданий и обломки; остальные предметы — у модов
    /// (бомбы и контейнеры ExpArts, «Hyperlink») — из данных игры. Без них цена бомбы была около нуля, прибавка мода
    /// уводила её в минус, и продавший её бот получал миллиарды.
    fn useless_block(&self, sys: &str) -> Useless {
        if let Some(u) = self.rules.quests.useless.get(sys) {
            return u.clone();
        }
        let Some(b) = self.cfg_lang.block(&format!("UselessItems.{sys}")) else {
            return Useless::default();
        };
        let g = |k: &str| b.get(k).unwrap_or_default().trim();
        Useless {
            owner: g("Owner").into(),
            size: g("Size").parse().unwrap_or(0),
            cost: g("Cost").into(),
        }
    }

    /// Наименьший размер предмета блока `sys`; блока нет — 0.
    pub(crate) fn useless_size(&self, sys: &str) -> i32 {
        self.useless_block(sys).size
    }

    /// Посылка блока `sys` с номером `id`: размер и цена от номера предмета, `T` и среднего капитала;
    /// множитель цены — `к_арк` по уровню «баланс».
    pub fn parcel_item(&self, sys: &str, id: u32) -> GearItem {
        let delivery = &self.rules.balance.delivery;
        let u = self.useless_block(sys);
        let t = f64::from(crate::shopdata::tech_level(self));
        let s = u.size;
        let w = (round(
            f64::from(si(0, s, id.wrapping_mul(71_621_723)))
                * remap(
                    t,
                    delivery.tech_low,
                    delivery.tech_high,
                    delivery.size_min,
                    delivery.size_max,
                )
                + f64::from(s),
        ))
        .max(1);
        let z = id.wrapping_mul(13_567_157);
        let k = f64::from(self.ai.avg_capital);
        let c0 = round(
            money_of_size(&self.rules.balance.delivery, &u.cost, k)
                * sf(z, delivery.cost_min, delivery.cost_max),
        );
        let price = floor_to(
            f64::from(si(delivery.add_min, delivery.add_max, z))
                * remap(
                    t,
                    delivery.tech_low,
                    delivery.tech_high,
                    1.0,
                    delivery.growth,
                )
                * remap(
                    w as f64,
                    delivery.light,
                    delivery.heavy,
                    1.0,
                    delivery.weight,
                )
                * self.rules.balance.difficulty.arcade(self.ai.difficulty[7])
                + c0 as f64,
            10,
        );
        GearItem {
            kind: USELESS,
            size: w as i32,
            price: price.max(0) as i32,
            owner: owner_of(&u.owner),
            condition: 100.0,
            id,
            name: sys.to_string(),
            ..GearItem::default()
        }
    }

    /// Команда разговора с правительством; `None` — команда не отсюда.
    pub(crate) fn gov_command(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        cmd: &Command,
    ) -> Option<Result<(), Reject>> {
        // За время разговора могли смениться карта или обстановка в звезде.
        // Вместо ответа на чужое предложение показываем новое.
        let cmd = if matches!(cmd, Command::RobotTake { .. } | Command::RobotClose)
            && let Ok(planet) = self.gov_planet(sid)
            && !self.players.get(&player).and_then(|p| p.talk.as_ref()).is_some_and(|t| {
                t.planet == planet && matches!(
                    (&t.talk, self.robot_offer(sid, planet)),
                    (Some(Talk::Robot { map, .. }), Some(Talk::Robot { map: now, .. })) if *map == now
                )
            })
        {
            &Command::QuestAsk
        } else {
            cmd
        };
        let r = match *cmd {
            Command::GovOpen => self.gov_open(player, sid),
            Command::QuestAsk => self.gov_planet(sid).and_then(|p| {
                let talk = self.gov_offer(sid, p).ok_or(Reject::NoPlanet)?;
                Ok(GovTalk {
                    planet: p,
                    handed: None,
                    greeting: None,
                    ceremony: None,
                    prison: None,
                    talk: Some(talk),
                })
            }),
            Command::QuestAccept { haggle } => self.quest_accept(sid, haggle),
            Command::QuestDecline => self.gov_planet(sid).map(|p| GovTalk {
                planet: p,
                handed: None,
                greeting: None,
                ceremony: None,
                prison: None,
                talk: Some(Talk::Declined),
            }),
            Command::QuestClose => self.gov_planet(sid).and_then(|p| {
                let t = self.quest_close(sid, p)?;
                Ok(GovTalk {
                    planet: p,
                    handed: None,
                    greeting: None,
                    ceremony: None,
                    prison: None,
                    talk: Some(t),
                })
            }),
            Command::RobotTake { support } => self.gov_planet(sid).and_then(|p| {
                self.robot_take(sid, p, support)?;
                Ok(GovTalk {
                    planet: p,
                    handed: None,
                    greeting: None,
                    ceremony: None,
                    prison: None,
                    talk: None,
                })
            }),
            Command::RobotClose => self.gov_planet(sid).and_then(|p| {
                let t = self.robot_close(sid, p)?;
                Ok(GovTalk {
                    planet: p,
                    handed: None,
                    greeting: None,
                    ceremony: None,
                    prison: None,
                    talk: Some(t),
                })
            }),
            Command::RobotRejectAll => self.gov_planet(sid).and_then(|p| {
                let t = self.robot_reject_all(sid)?;
                Ok(GovTalk {
                    planet: p,
                    handed: None,
                    greeting: None,
                    ceremony: None,
                    prison: None,
                    talk: Some(t),
                })
            }),
            // Приветствие «тюрьма» и тюремный квест меню не ждут: выход из них один.
            Command::GovMenu => self.gov_planet(sid).and_then(|p| {
                let jailed = self.ships.get(&sid).is_some_and(|s| s.ai.in_prison)
                    || (self.players.get(&player)).is_some_and(|p| p.prison_offer.is_some());
                if jailed {
                    return Err(Reject::NotLanded);
                }
                Ok(GovTalk {
                    planet: p,
                    handed: None,
                    greeting: None,
                    ceremony: None,
                    prison: None,
                    talk: None,
                })
            }),
            Command::GoToPrison => self.go_to_prison(player, sid),
            Command::PrisonContinue => self.prison_continue(player, sid),
            Command::GovBribe | Command::GovBuyMap { .. } | Command::GovBail { .. } => {
                self.gov_planet(sid).and_then(|p| {
                    match *cmd {
                        Command::GovBribe => self.gov_bribe(sid, p)?,
                        Command::GovBuyMap { place, price } => {
                            self.gov_buy_map(sid, p, (place, price))?
                        }
                        Command::GovBail { ship, price } => self.gov_bail(sid, p, ship, price)?,
                        _ => {}
                    }
                    Ok(GovTalk {
                        planet: p,
                        handed: None,
                        greeting: None,
                        ceremony: None,
                        prison: None,
                        talk: None,
                    })
                })
            }
            Command::RobotSurrender { prison } => self.gov_planet(sid).and_then(|p| {
                let pl = self.players.get_mut(&player).ok_or(Reject::NoPlayer)?;
                if pl.surrender_on != Some(p) {
                    return Err(Reject::NoTalk);
                }
                pl.surrender_on = None;
                let t = self.robot_surrender(sid, p, prison);
                // «В тюрьму»: текст `…GovBeforePrison` и единственный ответ «в тюрьму».
                let (talk, prison) = match t {
                    Talk::Refuse(line) if prison => (
                        None,
                        Some(crate::prison::PrisonTalk {
                            line,
                            answer: self.robot_prison_answer(p),
                            freed: false,
                        }),
                    ),
                    t => (Some(t), None),
                };
                Ok(GovTalk {
                    planet: p,
                    handed: None,
                    greeting: None,
                    ceremony: None,
                    prison,
                    talk,
                })
            }),
            _ => return None,
        };
        // Найденное задание — цели игрока для ИИ пересчитываются по списку без него; отказ и предложение планетарного боя
        // их не трогают.
        if matches!(cmd, Command::QuestAsk)
            && r.as_ref()
                .is_ok_and(|t| matches!(t.talk, Some(Talk::Offer(_))))
        {
            self.refresh_aims(sid);
        }
        // «Далее» после тюрьмы — главное меню тем же построением, что вход: диалоги скриптов тоже.
        let open = matches!(cmd, Command::GovOpen | Command::PrisonContinue);
        Some(r.map(|t| {
            let planet = t.planet;
            // Приветствие «тюрьма»: диалогов скриптов нет.
            // Церемония — тоже без них: прежний разговор в правительстве только снимается.
            let ceremony = t.ceremony.is_some();
            let open = open && t.prison.is_none();
            let refused = t.prison.is_none() && matches!(t.talk, Some(Talk::Refuse(_)));
            let refuse = refused.then(|| t.talk.clone()).flatten();
            if let Some(pl) = self.players.get_mut(&player) {
                pl.prison_offer = t.prison.clone();
                if matches!(t.talk, Some(Talk::Offer(_))) {
                    pl.offer_day = Some(self.day);
                }
                pl.talk = Some(t);
                pl.talk_handed = false;
            }
            // Привязки диалогов скриптов к планете; прежний разговор в правительстве —
            // долой.
            if open
                && let Some(pl) = self.players.get_mut(&player)
                && pl.station.as_ref().is_some_and(|s| s.planet.is_some())
            {
                pl.station = None;
            }
            // Севший без идущего квеста сразу уходит в тюремный квест: сдачи и
            // диалогов скриптов нет.
            let jailed = self.ships.get(&sid).is_some_and(|s| s.ai.in_prison);
            if open && !ceremony && !jailed {
                // Порядок входа, тот же, что у возврата в меню
                // ([`World::gov_again`]): диалоги привязок, сдача готового задания, показ реплики привязки; реплики нет —
                // третий блок всех скриптов: перехват или вставки.
                let bound = self.bind_find(sid, planet, 0);
                if let Some(h) = self.hand_ready(sid, planet)
                    && let Some(t) = (self.players.get_mut(&player)).and_then(|pl| pl.talk.as_mut())
                {
                    // Текст сдачи — вместо `GovAfterPrisonNext`.
                    (t.handed, t.talk) = (Some(h), None);
                }
                if let Some(b) = bound {
                    let t = self.bind_show(sid, planet, b, false, String::new());
                    self.set_talk(player, t);
                } else {
                    let t = self.gov_menu3(sid, planet, false, true, "");
                    if !t.is_bare_overlay()
                        && let Some(pl) = self.players.get_mut(&player)
                    {
                        pl.station = Some(t);
                    }
                }
            }
            // Отказ — возврат в главное меню правительства: третий блок заново: строки вставок «с сохранённым текстом» (текст окна — отказ), перехват — разговор скрипта. Пустые
            // вставки тоже ставятся — клиент снимает прежние строки.
            // Возврат, который показал сам клиент, — та же сборка под его текстом.
            if !open && (refused || matches!(cmd, Command::GovMenu)) {
                let bound = self.bind_find(sid, planet, 0);
                self.gov_hand(sid, planet);
                let t3 = match bound {
                    Some(b) => self.bind_show(sid, planet, b, false, String::new()),
                    None => self.gov_menu3(sid, planet, true, true, ""),
                };
                if let Some(pl) = self.players.get_mut(&player) {
                    // Сдача на возврате: её текст — вместо текста отказа, оба уходят одним ответом.
                    if pl.talk_handed
                        && let Some(t) = pl.talk.as_mut()
                    {
                        t.talk = refuse;
                    }
                    pl.station = Some(t3);
                }
            }
        }))
    }

    /// Планета с правительством, на которой стоит корабль: жилая или пиратская (владелец 0…4 или 7).
    pub(crate) fn gov_planet(&self, sid: ShipId) -> Result<PlanetId, Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if s.hyper {
            return Err(Reject::InHyper);
        }
        let p = s
            .planet
            .and_then(|p| self.planets.get(&p))
            .ok_or(Reject::NotLanded)?;
        if !p.has_market() {
            return Err(Reject::NoMarket);
        }
        Ok(p.id)
    }

    /// Открытие экрана правительства: после сброса «разговора после хода» — первое
    /// подходящее: «война» — приветствие «тюрьма» (больше ничего: задание и церемония ждут); церемония освобождения
    /// (задание ждёт); иначе приветствие. Готовое задание сдаёт вызывающий — после диалогов привязок
    /// ([`World::gov_command`]).
    fn gov_open(&mut self, player: PlayerId, sid: ShipId) -> Result<GovTalk, Reject> {
        let planet = self.gov_planet(sid)?;
        // Диалог строится синхронно после пролога этого игрока.
        self.first_visit_launch(sid, None);
        // «Разговор после хода» 1 — одноразовый: вход в правительство его сбрасывает.
        self.goto_gov_shown(sid);
        // Флаг «в тюрьме» без идущего квеста: тюремный квест заново —
        // новый срок, без шагов ареста, а не выход даром.
        if self.ships.get(&sid).is_some_and(|s| s.ai.in_prison) && !self.in_prison_quest(player) {
            return Ok(self.prison_quest(player, sid, planet));
        }
        if self.prison_due(sid, planet) {
            return Ok(GovTalk {
                planet,
                handed: None,
                greeting: None,
                ceremony: None,
                talk: None,
                prison: Some(self.prison_greeting(sid, planet)),
            });
        }
        // Церемония освобождения — при входе в правительство планеты церемонии; приветствия,
        // сдачи и диалогов скриптов в этот вход нет.
        let ceremony = self.ceremony(sid, planet).filter(|t| !t.trim().is_empty());
        if ceremony.is_some() {
            return Ok(GovTalk {
                planet,
                handed: None,
                greeting: None,
                ceremony,
                talk: None,
                prison: None,
            });
        }
        // Приветствие строится до диалогов и сдачи: текст сдачи потом заменяет его.
        let greeting = self.greeting(sid, planet);
        Ok(GovTalk {
            planet,
            ceremony: None,
            handed: None,
            greeting,
            talk: None,
            prison: None,
        })
    }

    /// Отказ от планетного квеста навсегда: текущее предложение — планетный квест; запись в
    /// старый список «отвергнуто навсегда» (номер квеста больше не предлагается, `tq_header_ok`), текст
    /// `FormGov.GovAfterPlanetQuestClose`, снова главное меню.
    fn quest_close(&mut self, sid: ShipId, planet: PlanetId) -> Result<Talk, Reject> {
        let o = match self.answered_offer(sid, planet) {
            (Some(Talk::Offer(o)), true) => o,
            (Some(new @ Talk::Offer(_)), false) => return Ok(new),
            _ => return Err(Reject::NoQuest),
        };
        if o.quest.kind != crate::planet_quest::PLANET_QUEST {
            return Err(Reject::NoQuest);
        }
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        s.ai.old_quests.push(OldQuest {
            text: "PlanetQuestClose".into(),
            planet: o.quest.planet,
            kind: o.quest.kind,
            number: o.quest.number,
            success: false,
            rejected: true,
        });
        Ok(Talk::Refuse(Line {
            key: "FormGov.GovAfterPlanetQuestClose".into(),
            pick: 0,
        }))
    }

    /// Предложение, на которое отвечает игрок: прочитанное, пока оно в силе ([`World::offer_held`]), иначе нынешнее.
    /// Второе — отвечают ли на него: `false` — вместо ответа показать другое предложение или отказ (война, недоверие,
    /// задание взял напарник).
    fn answered_offer(&self, sid: ShipId, planet: PlanetId) -> (Option<Talk>, bool) {
        let now = self.gov_offer(sid, planet);
        let denied =
            matches!(&now, Some(Talk::Refuse(l)) if l.key != "FormGov.DontQuest.WeDontHaveQuest");
        if !denied && let Some(o) = self.offer_held(sid, planet) {
            return (Some(Talk::Offer(o)), true);
        }
        let read = matches!(&now, Some(Talk::Offer(o)) if self.offer_shown(sid, o));
        (now, read)
    }

    fn offer_held(&self, sid: ShipId, planet: PlanetId) -> Option<Offer> {
        let p = self.players.values().find(|p| p.ship == sid)?;
        let day = p.offer_day?;
        let Some(Talk::Offer(o)) = &p.talk.as_ref()?.talk else {
            return None;
        };
        let q = &o.quest;
        let s = self.ships.get(&sid)?;
        let from = self.planets.get(&planet)?;
        if q.planet != planet || s.ai.quests.iter().any(|x| x.kind == q.kind) {
            return None;
        }
        let v = View::new(self);
        let alive = if q.kind == DELIVERY {
            self.planets.get(&q.target).is_some_and(|to| {
                ((0..=4).contains(&to.owner) || to.owner == OWNER_PIRATES)
                    && !to.no_landing
                    && self.target_star_ok(sid, to.star)
                    && planet_relation(&v, to, s) >= self.rules.balance.delivery.destination
            })
        } else if q.kind == crate::planet_quest::PLANET_QUEST {
            self.tq_offer_alive(&v, s, from, q)
        } else {
            self.kind_offer_alive(&v, sid, from, q)
        };
        alive.then(|| {
            let mut o = o.clone();
            o.quest.deadline += self.day.saturating_sub(day) as i32;
            o
        })
    }

    /// Нынешнее предложение — то самое, которое игрок прочитал (вид, номер, планета и цель). Прочитанное больше не в
    /// силе — подобранное заново он ещё не видел: его надо показать, а не записать в журнал.
    fn offer_shown(&self, sid: ShipId, now: &Offer) -> bool {
        let key = |q: &Quest| (q.kind, q.number, q.planet, q.target);
        let shown = (self.players.values().find(|p| p.ship == sid))
            .and_then(|p| p.talk.as_ref())
            .and_then(|t| t.talk.as_ref());
        match shown {
            Some(Talk::Offer(o)) => key(&o.quest) == key(&now.quest),
            _ => true,
        }
    }

    /// Согласие с уровнем торга −1…+1.
    fn quest_accept(&mut self, sid: ShipId, haggle: i8) -> Result<GovTalk, Reject> {
        let planet = self.gov_planet(sid)?;
        if !(-1..=1).contains(&haggle) {
            return Err(Reject::NoQuest);
        }
        let own =
            (self.ships.get(&sid)).is_some_and(|s| s.ai.quests.iter().any(|q| q.planet == planet));
        let o = match self.answered_offer(sid, planet) {
            (Some(Talk::Offer(o)), true) => o,
            // Предложение уже другое — показать его и ждать ответа заново.
            (Some(new @ Talk::Offer(_)), false) => {
                return Ok(GovTalk {
                    planet,
                    handed: None,
                    greeting: None,
                    ceremony: None,
                    talk: Some(new),
                    prison: None,
                });
            }
            // Пока игрок думал, задание взял напарник или сменились сутки: обычный отказ и меню заново, а не ошибка у
            // предложения, которого уже нет.
            (Some(no @ Talk::Refuse(_)), _) if !own => {
                return Ok(GovTalk {
                    planet,
                    handed: None,
                    greeting: None,
                    ceremony: None,
                    talk: Some(no),
                    prison: None,
                });
            }
            _ => return Err(Reject::NoQuest),
        };
        let h = i32::from(haggle);
        let parsec = o.dist;
        let mut quest = o.quest;
        quest.taken = self.day;
        // Торг: у охраны (виды 3, 4) срок в обратную сторону — «потруднее» охранять дольше.
        let guard = matches!(
            quest.kind,
            crate::gov_kinds::DEF_SYSTEM | crate::gov_kinds::DEF_SHIP
        );
        quest.deadline += if guard { h } else { -h } * o.step_days;
        quest.reward += h * o.step_reward;
        // Описание — текст предложения с подстановками: его показывают сообщение задания и новость
        // о провале (`<Quest>`).
        // В тот же миг — текст сдачи: к сдаче цели на свете может уже не быть.
        quest.end = self.quest_end_text(sid, &quest, parsec);
        quest.text = self.quest_description(sid, &quest, parsec);
        // Посылка — только у доставки.
        let item = (quest.kind == DELIVERY).then(|| {
            let sys = self
                .rules
                .quests
                .letters
                .get(usize::from(quest.number))
                .map(|l| l.sys_name.clone())
                .unwrap_or_default();
            self.parcel(&sys)
        });
        let parcel = item.as_ref().map_or(0, |i| i.id);
        let seed = self.planets.get(&planet).map_or(0, |p| p.seed);
        let line = Line {
            key: "FormGov.AfterPlayerTakeQuest".into(),
            pick: self.pick(seed, 10, C_TAKEN),
        };
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        s.ai.quests.push(quest.clone());
        if let Some(item) = item {
            s.gear.equipment.push(item);
            // Полученный груз показателей не пересчитывает.
            self.keep_measures = true;
        }
        // Сообщение задания, вид 3.
        self.quest_message(sid, &quest, 3);
        Ok(GovTalk {
            planet,
            handed: None,
            greeting: None,
            ceremony: None,
            prison: None,
            talk: Some(Talk::Taken {
                quest,
                parcel,
                line,
            }),
        })
    }

    /// Описание задания: `Quest.<блок>.<номер>.Start` (строки склеены), `<br>`, `<ll>`, `<clr>`;
    /// метки жёлтым — `<Player>`, цель (`<ToPlanet>`, `<ToStar>`; у кораблей-целей `<Ship>`, `<FullShip>`, `<InStar>` —
    /// звезда цели сейчас; у охраны звезды — звезда), заказчик (`<FromPlanet>`, `<FromStar>`), `<Date>` — дата срока,
    /// `<Day>` — дней до срока, `<Money>`, `<Parsec>` — расстояние предложения. Нет текста — пусто.
    pub(crate) fn quest_description(&self, sid: ShipId, q: &Quest, parsec: i64) -> String {
        let mut raw = if q.kind == crate::planet_quest::PLANET_QUEST {
            q.text.clone()
        } else {
            self.quest_lines(q, "Start")
        };
        if q.kind == crate::gov_kinds::DEF_SHIP
            && crate::shopdata::tech_level(self) < self.rules.balance.delivery.extra_text
            && let Some(extra) = self.lines_opt("Quest.DefShip.AddText")
        {
            raw.push_str("\r\n");
            raw.push_str(&extra);
        }
        self.quest_filled(sid, q, parsec, &raw)
    }

    /// Текст сдачи с подстановками на этот миг: `Quest.<блок>.<номер>.End`, у планетного квеста — из его файла. Нет текста —
    /// пусто.
    pub(crate) fn quest_end_text(&self, sid: ShipId, q: &Quest, parsec: i64) -> String {
        let raw = if q.kind == crate::planet_quest::PLANET_QUEST {
            self.tq_success_text(q.number)
        } else {
            self.quest_lines(q, "End")
        };
        self.quest_filled(sid, q, parsec, &raw)
    }

    /// Особый текст: охраняемый погиб после успеха; зовётся, пока корабль ещё есть.
    pub(crate) fn quest_special_text(&self, sid: ShipId, q: &Quest) -> String {
        let star = |id: ShipId| self.ships.get(&id).map(|s| s.star);
        let dist = (star(q.target).zip(star(sid))).and_then(|(a, b)| self.star_dist(a, b));
        let parsec = dist.unwrap_or(0.0).round_ties_even() as i64;
        self.quest_filled(sid, q, parsec, &self.quest_lines(q, "Special"))
    }

    /// Строки `Quest.<блок>.<номер>.<part>`, склеенные; нет — пусто.
    fn quest_lines(&self, q: &Quest, part: &str) -> String {
        use crate::gov_kinds::{DEF_SHIP, DEF_SYSTEM, KILL};
        let block = match q.kind {
            KILL => "KillShip",
            DEF_SYSTEM => "DefSystem",
            DEF_SHIP => "DefShip",
            _ => "SendLetter",
        };
        self.lines_opt(&format!("Quest.{block}.{}.{part}", q.number))
            .unwrap_or_default()
    }

    /// Метки задания `q` в тексте `raw` — значениями на этот миг.
    fn quest_filled(&self, sid: ShipId, q: &Quest, parsec: i64, raw: &str) -> String {
        use crate::gov_kinds::{DEF_SHIP, DEF_SYSTEM, KILL};
        let text_quest = q.kind == crate::planet_quest::PLANET_QUEST;
        let y = crate::talk::yellow;
        let planet = |id: PlanetId| {
            self.planets
                .get(&id)
                .map_or((String::new(), 0), |p| (p.name.clone(), p.star))
        };
        let (from, from_star) = planet(q.planet);
        let (target, target_star, full) = match q.kind {
            DEF_SYSTEM => (self.star_name(q.target), q.target, String::new()),
            KILL | DEF_SHIP => self
                .ships
                .get(&q.target)
                .map_or((String::new(), 0, String::new()), |s| {
                    (s.name.clone(), s.star, self.full_ship_name(s.id))
                }),
            _ => {
                let (n, s) = planet(q.target);
                (n, s, String::new())
            }
        };
        let me = self
            .ships
            .get(&sid)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let source_star = if q.kind == DEF_SYSTEM {
            q.target
        } else {
            from_star
        };
        let description = raw
            .replace(if text_quest { "<Ranger>" } else { "<Player>" }, &y(&me))
            .replace("<Ship>", &y(&target))
            .replace("<FullShip>", &y(&full))
            .replace("<InStar>", &y(&self.star_name(target_star)))
            .replace("<ToPlanet>", &y(&target))
            .replace("<ToStar>", &y(&self.star_name(target_star)))
            .replace("<FromPlanet>", &y(&from))
            .replace("<FromStar>", &y(&self.star_name(source_star)))
            .replace("<Date>", &y(&self.date_text(i64::from(q.deadline))))
            .replace(
                "<Day>",
                &y(&(i64::from(q.deadline) - i64::from(self.day)).to_string()),
            )
            .replace("<Money>", &y(&q.reward.to_string()))
            .replace("<Parsec>", &y(&parsec.to_string()));
        if text_quest {
            crate::talk::prep_text(&description.replace("<ll>", "\r\n\r\n"))
        } else {
            crate::talk::prep_text(&description)
        }
    }

    /// Отношение планеты `planet` к кораблю `sid` по списку планеты (место в списке рейнджеров); нет — `None`.
    pub(crate) fn raw_relation(&mut self, planet: PlanetId, sid: ShipId) -> Option<&mut u8> {
        let i = self.ai.ranger_ids.iter().position(|r| *r == sid)?;
        self.planets.get_mut(&planet)?.ai.relations.get_mut(i)
    }

    pub(crate) fn main_pirate_planet(&self) -> Option<PlanetId> {
        self.planets
            .values()
            .find(|p| p.ai.main_pirate)
            .map(|p| p.id)
    }

    /// Сдача первого готового задания на планете `planet` со всеми следствиями.
    pub(crate) fn hand_ready(&mut self, sid: ShipId, planet: PlanetId) -> Option<Handed> {
        let handed = self.hand_in(sid, planet);
        // Запись ушла в старый список — цели игрока для ИИ пересчитываются.
        if let Some(h) = &handed {
            self.refresh_aims(sid);
            self.ach_quest_handed(sid, h.quest.kind);
            // Изъятое уже сосчитано, награда — до ближайшего пересчёта нет.
            self.keep_measures = true;
        }
        handed
    }

    /// Сдача готового задания при возврате в меню правительства: её
    /// текст становится текстом окна. Одно на каждую сборку меню: их в одном ответе бывает несколько (реплика скрипта сама
    /// возвращает в меню), в окне — текст последней. `true` — эта сборка сдала.
    pub(crate) fn gov_hand(&mut self, sid: ShipId, planet: PlanetId) -> bool {
        let Some(h) = self.hand_ready(sid, planet) else {
            return false;
        };
        if let Some(p) = self.players.values_mut().find(|p| p.ship == sid) {
            p.talk_handed = true;
            p.talk = Some(GovTalk {
                planet,
                handed: Some(h),
                greeting: None,
                ceremony: None,
                talk: None,
                prison: None,
            });
        }
        true
    }

    /// Сдача: сперва выбираем одну запись по порядку списка, затем изымаем
    /// только её посылку или доказательство и выдаём награду.
    pub(crate) fn hand_in(&mut self, sid: ShipId, planet: PlanetId) -> Option<Handed> {
        let letters = &self.rules.quests.letters;
        let s = self.ships.get(&sid)?;
        self.planets.get(&planet)?;
        let (qi, item) = s.ai.quests.iter().enumerate().find_map(|(i, q)| {
            let name = match q.kind {
                DELIVERY if q.target == planet && !q.done => {
                    &letters.get(usize::from(q.number))?.sys_name
                }
                DELIVERY => return None,
                _ if q.planet != planet => return None,
                _ if q.done => return Some((i, None)),
                crate::planet_quest::PLANET_QUEST => match self.tq_proof(q)? {
                    Some(item) => item,
                    None => return Some((i, None)),
                },
                _ => return None,
            };
            let j = s
                .gear
                .equipment
                .iter()
                .position(|it| it.kind == USELESS && !it.installed && it.name == name)?;
            Some((i, Some(j)))
        })?;
        if let Some(ii) = item {
            self.ships.get_mut(&sid)?.gear.equipment.remove(ii);
            // Изъятое сразу влияет на показатели, награда — после следующего пересчёта.
            self.refresh_without_slots(sid);
        }
        let q = &mut self.ships.get_mut(&sid)?.ai.quests[qi];
        if q.kind != DELIVERY {
            q.done = true;
            return self.hand_in_kind(sid, planet);
        }
        let number = q.number;
        let p = self.planets.get(&planet)?;
        let (seed, pirate) = (p.seed, p.owner == OWNER_PIRATES);
        let to_race = self
            .rules
            .quests
            .letters
            .get(usize::from(number))
            .map(|l| l.to_race.clone())
            .unwrap_or_default();
        let points = self.quest_points(seed, self.rules.balance.delivery.points);
        let s = self.ships.get_mut(&sid)?;
        let mut quest = s.ai.quests.remove(qi);
        quest.done = true;
        s.ai.money =
            (i64::from(s.ai.money) + i64::from(quest.reward)).clamp(0, i64::from(u32::MAX)) as u32;
        // Опыт задания — в общий и свободный опыт, без деления.
        s.ai.exp += points;
        s.ai.free_exp += points;
        s.ai.old_quests.push(OldQuest {
            text: quest.text.clone(),
            planet: quest.planet,
            kind: quest.kind,
            number: quest.number,
            success: true,
            rejected: false,
        });
        self.quest_event(sid, &quest, points);
        self.reward_relations(sid, planet, pirate);
        let (key, text) = if to_race.contains("OnlyNonPirate") && pirate {
            ("Quest.GenericCongratPirate".to_string(), String::new())
        } else if to_race.contains("OnlyPirate") && !pirate {
            ("Quest.GenericCongratCoal".to_string(), String::new())
        } else {
            let key = format!("Quest.SendLetter.{}.End", quest.number);
            (key, quest.end.clone())
        };
        self.quest_message(sid, &quest, 4);
        let award = self.quest_award(sid, planet, &quest);
        Some(Handed {
            quest,
            key,
            points,
            text,
            award,
        })
    }

    /// Событие о задании, сданном кораблём `sid`: вид, номер, награда, опыт.
    pub(crate) fn quest_event(&mut self, sid: ShipId, q: &Quest, points: i64) {
        let data = vec![
            i32::from(q.kind),
            i32::from(q.number),
            q.reward,
            points as i32,
        ];
        let day = self.day as i32;
        self.ai.quests_done.retain(|q| q.day + 1 >= day);
        self.ai.quests_done.push(crate::aidata::QuestDone {
            day,
            data: data.clone(),
            ship: sid,
        });
        self.galaxy_event("PlayerFinishesQuest", data, Vec::new());
    }

    /// Проход по заданиям в сутках игрока `sid`: сроки, затем сообщения. Номер суток — тот,
    /// что идёт; в подготовке следующих у стоящего — прежний ([`Self::quest_day`]): так в партии последний день срока
    /// такой же, как у одного игрока, у которого на стоянке подготовки нет.
    pub(crate) fn quests_day(&mut self, sid: ShipId) {
        let turning = self.preparing.is_some() || !self.has_player_day(sid);
        let n = if turning {
            self.quest_day(sid)
        } else {
            i64::from(self.day)
        };
        self.quest_deadlines(sid, self.quest_open(sid), n);
        self.quest_messages(sid, n);
    }

    /// Экран текстового квеста открыт — задание вида 2 с целью на планете игрока ждёт, какой бы квест ни
    /// шёл.
    fn quest_open(&self, sid: ShipId) -> Option<PlanetId> {
        let s = self.ships.get(&sid)?;
        s.planet.filter(|_| self.quest_screen_open(s))
    }

    /// Номер суток, в которые после смены даты проверяются сроки корабля `sid`:
    /// у ждущего хода в космосе новые сутки уже прошли в подготовке; у стоящего на планете, у станции и у летящего в
    /// гипере — ещё прежние, и весь последний день срока задание можно сдать.
    pub(crate) fn quest_day(&self, sid: ShipId) -> i64 {
        let stays = (self.ships.get(&sid)).is_some_and(|s| !crate::targets::in_space(s));
        i64::from(self.day) - i64::from(stays)
    }

    /// Проход по заданиям игрока при закрытии экрана текстового квеста — тот же, что каждые
    /// сутки: сроки, затем сообщения. Экран ещё считается открытым: задание вида 2 с целью на планете `open` ждёт.
    pub(crate) fn quest_pass(&mut self, sid: ShipId, open: PlanetId) {
        self.quest_deadlines(sid, Some(open), i64::from(self.day));
        self.quest_messages(sid, i64::from(self.day));
    }

    /// Сроки заданий корабля `sid` на сутки `n` — с конца списка, у которых `N ≥ D`. Посылка остаётся в трюме. `open` —
    /// планета игрока, пока открыт экран текстового квеста.
    fn quest_deadlines(&mut self, sid: ShipId, open: Option<PlanetId>, n: i64) {
        let main = self.main_pirate_planet();
        let count = self.ships.get(&sid).map_or(0, |s| s.ai.quests.len());
        for i in (0..count).rev() {
            let Some(s) = self.ships.get_mut(&sid) else {
                return;
            };
            let Some(q) = s.ai.quests.get_mut(i) else {
                continue;
            };
            if q.done
                || n < i64::from(q.deadline)
                || (q.kind == crate::planet_quest::PLANET_QUEST && open == Some(q.target))
            {
                continue;
            }
            // При провале архивирование пересчитывает цели ИИ. Более ранняя охрана
            // до своего шага ещё не выполнена и должна участвовать в этом пересчёте.
            if matches!(
                q.kind,
                crate::gov_kinds::DEF_SYSTEM | crate::gov_kinds::DEF_SHIP
            ) {
                q.done = true;
                let q = q.clone();
                self.guard_success_news(sid, &q);
                self.quest_message(sid, &q, 3);
            } else {
                let q = s.ai.quests.remove(i);
                if q.kind == DELIVERY {
                    self.ach_add(sid, "POSTMAN", 1);
                }
                self.fail_quest_news(sid, &q, main, FailNews::Time);
            }
        }
    }

    /// Пересчёт целей игрока для ИИ у корабля `sid` из невыполненных заданий его списка.
    pub(crate) fn refresh_aims(&mut self, sid: ShipId) {
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        let mut a = QuestAims::default();
        for q in s.ai.quests.iter().filter(|q| !q.done) {
            match q.kind {
                crate::gov_kinds::KILL if a.kill == 0 => a.kill = q.target,
                crate::gov_kinds::DEF_SHIP if a.guard == 0 => a.guard = q.target,
                crate::gov_kinds::DEF_SYSTEM if a.star == 0 => a.star = q.target,
                _ => {}
            }
        }
        s.ai.aims = a;
    }

    /// Пересчёт целей для ИИ у всех кораблей игроков — при загрузке сейва.
    pub fn refresh_all_aims(&mut self) {
        self.recount_ship_types();
        self.recount_rating();
        self.recount_quest_ships();
        let ids: Vec<ShipId> = self
            .ships
            .values()
            .filter(|s| s.human || s.player.is_some())
            .map(|s| s.id)
            .collect();
        for id in ids {
            self.refresh_aims(id);
        }
    }

    /// Новость игроку о его задании — сообщение вида 0 с текстом `GalaxyNews.Quest.*`, только взявшему.
    pub(crate) fn quest_news(&mut self, sid: ShipId, key: &str, subs: &[(&str, String)]) {
        // Вариант: `Si[0, n − 1]((N + офсет) div 10)`, офсет — у провалов `ЗК игрока · (N div 10)`,
        // у успехов `ЗГ · (N div 10)`; 32 бита по кругу.
        let base = if key.contains(".Failure.") {
            self.ships.get(&sid).map_or(0, |s| s.seed)
        } else {
            self.ai.seed as u32
        };
        let offset = base.wrapping_mul(self.day / self.rules.balance.delivery.news_cycle) as i32;
        let text = self.news_text(key, offset, subs);
        self.upsert_message(sid, "", 0, self.day as i32, text);
    }

    /// Уровень отношения заказчика к игроку словами `Relations.Type.<0…4>` (пороги 10, 30, 60, 80).
    pub(crate) fn relation_word(&self, planet: PlanetId, sid: ShipId) -> String {
        let r = self.planet_relation_to(planet, sid).unwrap_or(50);
        let level = [10, 30, 60, 80].iter().filter(|&&t| r >= t).count();
        self.lines(&format!("Relations.Type.{level}"))
    }

    pub(crate) fn planet_name(&self, planet: PlanetId) -> String {
        self.planets
            .get(&planet)
            .map(|p| p.name.clone())
            .unwrap_or_default()
    }

    /// Успех охраны по сроку: `Successful.DefSystem` — `<Star>`, `<Player>`, `<Planet>`;
    /// `Successful.DefShip` — `<Ship>`, `<Player>`, `<Planet>`.
    fn guard_success_news(&mut self, sid: ShipId, q: &Quest) {
        let planet = self.planet_name(q.planet);
        let player = self
            .ships
            .get(&sid)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        if q.kind == crate::gov_kinds::DEF_SYSTEM {
            let star = self.star_name(q.target);
            self.quest_news(
                sid,
                "GalaxyNews.Quest.Successful.DefSystem",
                &[("Star", star), ("Player", player), ("Planet", planet)],
            );
        } else {
            let ship = self
                .ships
                .get(&q.target)
                .map(|s| s.name.clone())
                .unwrap_or_default();
            self.quest_news(
                sid,
                "GalaxyNews.Quest.Successful.DefShip",
                &[("Ship", ship), ("Player", player), ("Planet", planet)],
            );
        }
    }

    /// Главная пиратская планета после провала задания пиратского заказчика: видимое отношение к игроку выше
    /// «плохо» — её запись на ступень ниже.
    fn main_pirate_step(&mut self, sid: ShipId, q: &Quest, main: Option<PlanetId>) {
        let pirate = self
            .planets
            .get(&q.planet)
            .is_some_and(|p| p.owner == OWNER_PIRATES);
        let Some(m) = main.filter(|_| pirate) else {
            return;
        };
        let delivery = &self.rules.balance.delivery;
        let value = match self.planet_relation_to(m, sid) {
            Some(r) if r < i32::from(delivery.failure_from) => return,
            Some(30..=59) => delivery.failure_bad,
            Some(60..=79) => delivery.failure_neutral,
            Some(_) => delivery.failure_good,
            None => return,
        };
        if let Some(r) = self.raw_relation(m, sid) {
            *r = value;
        }
    }

    /// Заказчик после провала: видимое отношение выше «плохо» — его собственная запись := 20.
    fn customer_drop(&mut self, sid: ShipId, q: &Quest) {
        let (from, bad) = {
            let d = &self.rules.balance.delivery;
            (i32::from(d.failure_from), d.failure_bad)
        };
        if self
            .planet_relation_to(q.planet, sid)
            .is_some_and(|r| r >= from)
            && let Some(r) = self.raw_relation(q.planet, sid)
        {
            *r = bad;
        }
    }

    /// Проваленное задание `q` — в старый список, цели игрока для ИИ — заново.
    pub(crate) fn archive_failed(&mut self, sid: ShipId, q: &Quest) {
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.old_quests.push(OldQuest {
                text: q.text.clone(),
                planet: q.planet,
                kind: q.kind,
                number: q.number,
                success: false,
                rejected: false,
            });
        }
        self.refresh_aims(sid);
    }

    /// Последствия провала: отношения (по сроку — сначала главная пиратская, потом заказчик;
    /// гибелью — наоборот), новость `news` с уже новым отношением, старый список, сообщение вида 5, пересчёт целей
    /// игрока для ИИ.
    pub(crate) fn fail_quest_news(
        &mut self,
        sid: ShipId,
        q: &Quest,
        main: Option<PlanetId>,
        news: FailNews,
    ) {
        if matches!(news, FailNews::Time) {
            self.main_pirate_step(sid, q, main);
            self.customer_drop(sid, q);
        } else {
            self.customer_drop(sid, q);
            self.main_pirate_step(sid, q, main);
        }
        let star = self.planets.get(&q.planet).map_or(0, |p| p.star);
        let subs = |w: &World| (w.planet_name(q.planet), w.relation_word(q.planet, sid));
        match news {
            FailNews::Time => {
                let (planet, rel) = subs(self);
                let star = self.star_name(star);
                self.quest_news(
                    sid,
                    "GalaxyNews.Quest.Failure.Time",
                    &[
                        ("Quest", q.text.clone()),
                        ("Planet", planet),
                        ("Star", star),
                        ("Relation", rel),
                    ],
                );
                self.cowardice(sid, q);
            }
            FailNews::Dead(key, ship, at) => {
                let (planet, rel) = subs(self);
                let star = self.star_name(at);
                self.quest_news(
                    sid,
                    key,
                    &[
                        ("Planet", planet),
                        ("Relation", rel),
                        ("Ship", ship),
                        ("Star", star),
                    ],
                );
            }
        }
        self.quest_message(sid, q, 5);
        self.archive_failed(sid, q);
    }
}
