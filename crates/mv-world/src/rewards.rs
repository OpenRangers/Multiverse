//! Дополнительная награда: орден, программы, предмет, модуль — при
//! сдаче задания правительства, после победы в планетарном бою и на церемонии освобождения; ордена у корабля.
//!
//! Выбор ветви и выдача — разовые случайности по зёрнам планеты, звезды и суток, без тяг ГПСЧ мира. Исключения —
//! транклюкатор и **общий генератор процесса**: у сервера — свой
//! явный генератор мира [`crate::aidata::AiWorld::process_rng`] (вес ветви модуля).
//!
//! Таблица наград (`Reward.<n>.Race`, `Type`, `Status`), строки `Quest.<блок>.<номер>.GovernmentAward` и тексты
//! `PlanetCongratulations.*` — из текстов `Lang.dat` мира (`World::attach_texts`; у сервера — блоки `Reward`, `Quest`,
//! `PlanetCongratulations`). Без текстов наград ордена не выдаются (кандидатов нет).
//!
//! После новой награды игрока проверяется «все награды». Событие предметам скриптов 57 «получен в награду» —
//! `World::reward_event`. У награды за освобождение дрон получает хозяина.

use crate::ai::rng::ShipRng;
use crate::ai::view::{LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT};
use crate::econ::remap;
use crate::model::*;
use crate::talk::yellow;

/// Место дополнительной награды.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Сдача задания правительства (виды 0…4).
    Quest,
    /// Победа в планетарном бою (итог 3).
    Robot,
    /// Церемония освобождения.
    Ceremony,
}

/// Ветвь награды.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Branch {
    Order,
    Programs,
    Item,
    Module,
}

const BRANCHES: [Branch; 4] = [
    Branch::Order,
    Branch::Programs,
    Branch::Item,
    Branch::Module,
];

/// Имена рас 0…4 (`Reward.<n>.Race`, ключи поздравлений).
const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];

/// Программы 6…11 — имена ключей `Programms.<имя>`.
const PROGRAM_NAMES: [&str; 12] = [
    "",
    "",
    "",
    "",
    "",
    "Intercom",
    "Shipwreck",
    "WeaponBlocking",
    "Insanity",
    "Shock",
    "SelfDestruction",
    "Disconnection",
];

/// Предел длины списка наград корабля.
const REWARDS_MAX: usize = 255;

/// Награда `n` в конец списка корабля `s`: не больше 255; видны все — видимых +1.
pub(crate) fn push_reward(s: &mut Ship, n: u8) {
    let list = &mut s.ai.rewards;
    if list.len() >= REWARDS_MAX {
        return;
    }
    if s.ai.rewards_visible == list.len() as i32 {
        s.ai.rewards_visible += 1;
    }
    list.push(n);
}

/// Точный порог позорной награды: `n` (младшие 16 бит; 65 535 — нет) равно одному из первых `count`
/// порогов `first`, `first · mul`, … не больше 10 000 000.
pub(crate) fn bad_threshold(n: i32, first: i64, mul: i64, count: usize) -> bool {
    let n = i64::from(n & 0xFFFF);
    if n == 0xFFFF {
        return false;
    }
    let mut t = first;
    for _ in 0..count {
        if t > 10_000_000 {
            break;
        }
        if n == t {
            return true;
        }
        t *= mul;
    }
    false
}
/// Зелёный строки опыта.
const GREEN: &str = "45,105,45";
/// Вид предмета-микромодуля.
pub(crate) const MODULE_ITEM: u8 = 71;

/// `Si[a, b](z)`.
fn si(a: i32, b: i32, z: u32) -> i32 {
    if b < a {
        return a;
    }
    (z % (b - a + 1) as u32) as i32 + a
}

/// `Su(z) = Si[1, 1000](z) / 1000`.
fn su(z: u32) -> f64 {
    f64::from(si(1, 1000, z)) / 1000.0
}

/// `Десятки(x)`.
fn tens(x: f64) -> i64 {
    crate::gov::floor_to(x, 10)
}

/// Слова ветвей строки `GovernmentAward`: `Reward`, `Programms`, `Artefact`, `Nod`.
pub fn award_mask(line: &str) -> [bool; 4] {
    let has = |w: &str| line.split(',').any(|t| t.trim() == w);
    [has("Reward"), has("Programms"), has("Artefact"), has("Nod")]
}

/// Выданная награда: ветвь и строки текста (у NPC — пусто).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Award {
    pub branch: Option<Branch>,
    pub text: Vec<String>,
}

impl World {
    /// Тяга `R(a, b)` общего генератора процесса.
    pub(crate) fn process_r(&mut self, a: i32, b: i32) -> i32 {
        let mut g = ShipRng(self.ai.process_rng);
        let v = g.int(a, b);
        self.ai.process_rng = g.0;
        v
    }

    /// Строка `Lang.dat` (нет — пусто).
    fn reward_lang(&self, key: &str) -> String {
        self.lines_opt(key).unwrap_or_default()
    }

    /// Преобладающая карьера корабля для `Reward.<n>.Status`: рейнджер — наибольший статус
    /// (при равенстве торговец, потом пират); пират — пират; военный, доминатор, транклюкатор — воин; транспорт,
    /// станция — торговец.
    fn main_career(&self, s: &Ship) -> &'static str {
        match s.look.label {
            LABEL_RANGER => self.ranger_career(s),
            _ if self.is_player_ship(s) => self.ranger_career(s),
            LABEL_PIRATE => "Pirate",
            LABEL_TRANSPORT => "Trader",
            l if l >= 6 && l != 255 => "Trader",
            _ => "Warrior",
        }
    }

    fn ranger_career(&self, s: &Ship) -> &'static str {
        let [t, p, w] = s.ai.career;
        if t >= p && t >= w {
            "Trader"
        } else if p >= w {
            "Pirate"
        } else {
            "Warrior"
        }
    }

    /// Выбор ордена: кандидаты 0…`Reward.Count` − 1 расы `race` (или «любой»), вида из `kinds`,
    /// с преобладающей карьерой корабля (или «любой»); номер — по зерну корабля и суткам, до трёх попыток против
    /// повтора. Кандидатов нет — `None`.
    pub fn choose_reward(&self, sid: ShipId, race: u8, kinds: &[&str]) -> Option<u8> {
        let s = self.ships.get(&sid)?;
        self.choose_reward_of(s, race, kinds, None)
    }

    /// Выбор ордена для корабля `s` (как [`World::choose_reward`]); `kill` — вид жертвы у вероломства: `Kill` награды
    /// пусто или равно ему; `None` — жертва любая.
    pub(crate) fn choose_reward_of(
        &self,
        s: &Ship,
        race: u8,
        kinds: &[&str],
        kill: Option<&str>,
    ) -> Option<u8> {
        let count: i32 = self.reward_lang("Reward.Count").trim().parse().unwrap_or(0);
        let race = RACES.get(usize::from(race)).copied().unwrap_or("");
        let career = self.main_career(s);
        let field = |n: i32, k: &str| {
            self.reward_lang(&format!("Reward.{n}.{k}"))
                .trim()
                .to_string()
        };
        let any = |v: &str| v.is_empty() || v == "Any";
        let cand: Vec<u8> = (0..count.min(255))
            .filter(|&n| {
                let r = field(n, "Race");
                let st = field(n, "Status");
                (any(&r) || r == race)
                    && kinds.contains(&field(n, "Type").as_str())
                    && (any(&st) || st.split(',').any(|x| x.trim() == career))
                    && kill.is_none_or(|k| {
                        let x = field(n, "Kill");
                        x.is_empty() || x == k
                    })
            })
            .map(|n| n as u8)
            .collect();
        if cand.is_empty() {
            return None;
        }
        let k = cand.len() as i32;
        let (z, n) = (s.seed as i32, self.day as i32);
        let pick =
            |m: i32| cand[si(0, k - 1, (z.wrapping_add(n.wrapping_mul(m)) / 101) as u32) as usize];
        let mut r = pick(1);
        for m in 2..=3 {
            if !s.ai.rewards.contains(&r) {
                break;
            }
            r = pick(m);
        }
        Some(r)
    }

    /// Награда `n` в конец списка корабля: не больше 255; видны все — видимых +1.
    pub fn add_reward(&mut self, sid: ShipId, n: u8) {
        if n == u8::MAX {
            return;
        }
        if let Some(s) = self.ships.get_mut(&sid)
            && s.ai.rewards.len() < REWARDS_MAX
        {
            push_reward(s, n);
            self.ach_brezhnev(sid);
        }
    }

    /// После позорной награды игроку — проверка «все награды» и пузырь: `GalaxyNews.BadReward.*`, вариант по зерну корабля и суткам
    /// (`(N + зерно) div 10`), `<Reward>` — название награды жёлтым.
    pub(crate) fn bad_reward_news(&mut self, sid: ShipId, key: &str, n: u8) {
        self.ach_brezhnev(sid);
        let seed = self.ships.get(&sid).map_or(0, |s| s.seed);
        let name = self.reward_lang(&format!("Reward.{n}.Name"));
        let text = self.news_text(key, seed as i32, &[("Reward", name)]);
        self.upsert_message(sid, "", 0, self.day as i32, text);
    }

    /// Трусость: провал по сроку задания `q` вида 0–2 у игрока `sid` — число провалов (старый список: не
    /// успех, не отказ, виды 0–2, текущий владелец планеты записи = владельцу планеты задания) + 1; на точном пороге
    /// 3, ×2 (до 10) — медаль «трусость» расы населения планеты задания и пузырь `GalaxyNews.BadReward.FailQuest`.
    /// Зовётся до переноса задания в старый список; после разгрома коалиции — нет.
    pub(crate) fn cowardice(&mut self, sid: ShipId, q: &crate::gov::Quest) {
        let prizes = &self.rules.balance.prizes;
        if q.kind > 2 || self.ai.boss_turns.get(13).is_some_and(|d| *d != 0) {
            return;
        }
        let Some(p) = self.planets.get(&q.planet) else {
            return;
        };
        let (owner, race) = (p.owner, p.race.clamp(0, 255) as u8);
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        let n =
            s.ai.old_quests
                .iter()
                .filter(|o| !o.success && !o.rejected && o.kind <= 2)
                .filter(|o| {
                    self.planets
                        .get(&o.planet)
                        .is_some_and(|x| x.owner == owner)
                })
                .count()
                + 1;
        if !bad_threshold(
            n as i32,
            prizes.coward_from,
            prizes.coward_mult,
            prizes.coward_count,
        ) {
            return;
        }
        let Some(m) = self.choose_reward_of(s, race, &["ForCowardice"], None) else {
            return;
        };
        self.add_reward(sid, m);
        self.bad_reward_news(sid, "GalaxyNews.BadReward.FailQuest", m);
    }

    /// Корабль — рейнджер (в списке рейнджеров).
    fn is_ranger(&self, sid: ShipId) -> bool {
        self.ai.ranger_ids.contains(&sid)
    }

    /// Дополнительная награда корабля `sid` на планете `planet` в месте `place`. `mask` —
    /// ветви строки `GovernmentAward` (у боя и церемонии — все). `None` — награды нет; иначе ветвь и строки текста
    /// (только у игрока).
    pub fn extra_award(
        &mut self,
        sid: ShipId,
        planet: PlanetId,
        place: Place,
        mask: [bool; 4],
    ) -> Option<Award> {
        let prizes = &self.rules.balance.prizes;
        let p = self.planets.get(&planet)?;
        let (z, n) = (p.seed, self.day as i32);
        let pirate = p.owner == crate::ai::view::OWNER_PIRATES;
        let t = f64::from(crate::shopdata::tech_level(self));
        if place == Place::Quest
            && su((z.wrapping_add(n) / prizes.period).wrapping_add(1767) as u32)
                < remap(
                    t,
                    prizes.tech_low,
                    prizes.tech_high,
                    self.rules.balance.rewards.none_low,
                    self.rules.balance.rewards.none_high,
                )
        {
            return None;
        }
        let s = self.ships.get(&sid)?;
        let player = self.is_player_ship(s);
        let rewards = s.ai.rewards.len() as f64;
        let progs: i32 = s.ai.programs[6..=11].iter().sum();
        let intercom = s.ai.programs[5] > 0;
        let arts = s.gear.artifacts.len() as f64;
        let ranger = self.is_ranger(sid) || player;
        let mut base = [0.0f64; 4];
        base[0] = match place {
            Place::Robot => remap(
                rewards,
                0.0,
                self.rules.balance.rewards.robot_limit,
                self.rules.balance.rewards.orders_high,
                self.rules.balance.rewards.orders_low,
            ),
            _ => remap(
                rewards,
                0.0,
                self.rules.balance.rewards.orders_limit,
                self.rules.balance.rewards.orders_high,
                self.rules.balance.rewards.orders_low,
            ),
        };
        base[1] = match (intercom, place) {
            (true, Place::Ceremony) if !ranger => 0.0,
            (true, _) => remap(
                f64::from(progs),
                0.0,
                self.rules.balance.rewards.program_limit,
                self.rules.balance.rewards.program_high,
                self.rules.balance.rewards.program_low,
            ),
            (false, Place::Robot) => self.rules.balance.rewards.robot_program,
            (false, _) => 0.0,
        };
        base[2] = match place {
            Place::Quest => remap(
                arts,
                1.0,
                prizes.quest_limit,
                self.rules.balance.rewards.quest_art_high,
                self.rules.balance.rewards.quest_art_low,
            ),
            Place::Robot => remap(
                arts,
                0.0,
                prizes.battle_limit,
                self.rules.balance.rewards.robot_art_high,
                self.rules.balance.rewards.robot_art_low,
            ),
            Place::Ceremony if player => remap(
                arts,
                0.0,
                prizes.ceremony_limit,
                self.rules.balance.rewards.ceremony_art_high,
                self.rules.balance.rewards.ceremony_art_low,
            ),
            Place::Ceremony => 0.0,
        };
        for (b, on) in base.iter_mut().zip(mask) {
            if !on {
                *b = 0.0;
            }
        }
        // Вес модуля — общий генератор процесса, только если база не 0.
        base[3] = match place {
            Place::Quest if mask[3] => f64::from(self.process_r(
                self.rules.balance.rewards.module_min,
                self.rules.balance.rewards.module_max,
            )),
            Place::Robot => f64::from(self.process_r(
                self.rules.balance.rewards.robot_module_min,
                self.rules.balance.rewards.robot_module_max,
            )),
            Place::Ceremony if player => f64::from(self.process_r(
                self.rules.balance.rewards.module_min,
                self.rules.balance.rewards.module_max,
            )),
            _ => 0.0,
        };
        if place == Place::Ceremony && base.iter().all(|b| *b == 0.0) {
            base[3] = 1.0;
        }
        let prizes = &self.rules.balance.prizes;
        let zn = |d: i32, c: i32| z.wrapping_add(n / d).wrapping_add(c) as u32;
        let seeds = match place {
            Place::Quest => [
                zn(prizes.order_cycle, 667),
                zn(prizes.program_cycle, 767),
                zn(prizes.artifact_cycle, 967),
                zn(prizes.module_cycle, 1967),
            ],
            Place::Robot => [
                zn(prizes.order_cycle, 667),
                zn(prizes.program_cycle, 767),
                zn(prizes.artifact_cycle, 149_671),
                zn(prizes.module_cycle, 1967),
            ],
            Place::Ceremony => [
                zn(prizes.celebration_cycle, 1667),
                zn(prizes.celebration_cycle, 197_673),
                zn(prizes.celebration_cycle, 719_671),
                zn(prizes.celebration_module, 1967),
            ],
        };
        let mut w = [0.0f32; 4];
        for i in 0..4 {
            if base[i] != 0.0 {
                w[i] =
                    (base[i] * f64::from(si(prizes.noise_min, prizes.noise_max, seeds[i]))) as f32;
            }
        }
        if place == Place::Ceremony && pirate {
            w[0] = 1.0;
        }
        let pick = (0..4).find(|&i| w[i] > 0.0 && (0..4).all(|j| w[i] >= w[j]))?;
        let branch = BRANCHES[pick];
        let mut award = Award {
            branch: Some(branch),
            text: Vec::new(),
        };
        let line = self.give_branch(sid, planet, place, branch, player)?;
        if player && let Some(l) = line {
            award.text.extend(l);
        }
        Some(award)
    }

    /// Выдача ветви и её строки текста; `None` — ордена не нашлось при сдаче или в бою (награды нет).
    fn give_branch(
        &mut self,
        sid: ShipId,
        planet: PlanetId,
        place: Place,
        branch: Branch,
        player: bool,
    ) -> Option<Option<Vec<String>>> {
        let p = self.planets.get(&planet)?.clone();
        let race = p.race.clamp(0, 4) as u8;
        let pirate = p.owner == crate::ai::view::OWNER_PIRATES;
        let pre = match place {
            Place::Ceremony if pirate => "PlanetCongratulations.LiberationAwardPirateClan.",
            Place::Ceremony => "PlanetCongratulations.LiberationAwardNormals.",
            _ => "PlanetCongratulations.Quest.",
        };
        let star = self.star_name(p.star);
        let me = self
            .ships
            .get(&sid)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let fill = |w: &World, key: &str, subs: &[(&str, String)]| {
            let mut t = w
                .reward_lang(&format!("{pre}{key}"))
                .replace("<Player>", &yellow(&me));
            for (k, v) in subs {
                t = t.replace(&format!("<{k}>"), &yellow(v));
            }
            t
        };
        match branch {
            Branch::Order => {
                let kinds: &[&str] = match place {
                    Place::Quest => &["ForAccomplishment", "ForSecretMission"],
                    Place::Robot => &["ForPlanetBattle"],
                    Place::Ceremony => &["ForLiberationSystem", "ForAccomplishment"],
                };
                let Some(r) = self.choose_reward(sid, race, kinds) else {
                    // Сдача и бой — награды нет; церемония — ничего не добавляется [решение сервера].
                    return if place == Place::Ceremony {
                        Some(None)
                    } else {
                        None
                    };
                };
                self.add_reward(sid, r);
                let name = self.reward_lang(&format!("Reward.{r}.Name"));
                Some(
                    player.then(|| {
                        vec![fill(self, "AddReward", &[("Reward", name), ("Star", star)])]
                    }),
                )
            }
            Branch::Programs => {
                let (k, count) = self.give_programs(sid)?;
                let name = self.reward_lang(&format!("Programms.{}.Name", PROGRAM_NAMES[k]));
                Some(player.then(|| {
                    vec![fill(
                        self,
                        "AddProgramms",
                        &[("Programm", name), ("Count", count.to_string())],
                    )]
                }))
            }
            Branch::Item => {
                let salt = if place == Place::Ceremony {
                    crate::loot::REWARD_CEREMONY_SALT
                } else {
                    crate::loot::REWARD_QUEST_SALT
                };
                let it = self.reward_artifact(planet, salt, Some(sid))?;
                if place == Place::Ceremony {
                    self.packed_master(&it, sid);
                }
                let (name, text) = (self.item_name(&it), self.reward_item_text(&it, &me));
                let id = it.id;
                if let Some(s) = self.ships.get_mut(&sid) {
                    if (8..=41).contains(&it.kind) {
                        s.gear.artifacts.push(it);
                    } else {
                        s.gear.equipment.push(it);
                    }
                }
                // Предмет лёг в корабль игрока — событие 57.
                if player {
                    self.reward_event(sid, id);
                }
                Some(player.then(|| vec![fill(self, "AddArtefact", &[("Artefact", name)]), text]))
            }
            Branch::Module => {
                let (it, pos) = self.reward_module(sid, &p, place)?;
                let m = self
                    .rules
                    .shop
                    .modules
                    .get(pos)
                    .cloned()
                    .unwrap_or_default();
                let key = if place != Place::Ceremony && pirate {
                    "AddNodPirate"
                } else {
                    "AddNod"
                };
                let day = self.day as i32;
                self.ai.events.push(crate::aidata::GalaxyEvent {
                    texts: Vec::new(),
                    kind: "PlayerReceivesMMAsReward".into(),
                    day,
                    data: vec![it.id as i32, pos as i32],
                });
                let it = if player {
                    let id = it.id;
                    self.ai.script_items.insert(id, it);
                    self.reward_event(sid, id);
                    self.ai.script_items.remove(&id)
                } else {
                    Some(it)
                };
                if let Some(s) = self.ships.get_mut(&sid)
                    && let Some(it) = it
                {
                    s.gear.equipment.push(it);
                }
                Some(player.then(|| {
                    vec![
                        fill(self, key, &[("Nod", m.name.clone())]),
                        self.module_text(pos),
                    ]
                }))
            }
        }
    }

    /// Событие 57 `OnGovItemReward` игроку `sid`: объект 1 — предмет-награда.
    fn reward_event(&mut self, sid: ShipId, id: u32) {
        use mv_script::Value;
        self.ship_note(
            sid,
            crate::scripts::events::ON_GOV_ITEM_REWARD,
            Value::Dword(crate::scripts::REF_ITEM | id),
            Value::Dword(0),
            0,
        );
    }

    /// Описание модуля шаблона `pos`, как в карточке: `MicroModuls.<блок>.Text` (нет — текст шаблона), бонусы шаблона
    /// `<bon…>` — числом жёлтым.
    /// Карточка модуля: `MicroModuls.<блок>.Text`, метки бонусов — числами карточки
    /// (`bonus_number`).
    pub(crate) fn module_text(&self, pos: usize) -> String {
        let Some(m) = self.rules.shop.modules.get(pos) else {
            return String::new();
        };
        let block = self.ai.texts.keys().find_map(|k| {
            let rest = k.strip_prefix("MicroModuls.")?;
            let (b, _) = rest.split_once('.')?;
            (crate::scripts::api_more6::module_block_hash(b) == m.hash).then_some(b)
        });
        let mut t = block
            .and_then(|b| self.lines_opt(&format!("MicroModuls.{b}.Text")))
            .unwrap_or_else(|| m.text.clone());
        if let Some(tpl) = self.micro.iter().find(|t| t.hash == m.hash) {
            tpl.fill_bonus_labels(&mut t);
        }
        crate::talk::prep_text(&t)
    }

    /// Программы: какая — первая `p` из 6…11 по `Si[0, 11](ЗЗ · (N div 65) + k)`; сколько —
    /// `Si[1, Round(remap(П; 2 → М, 10 → 1))](p + ЗЗ · (N div 25))`, `М` по `L7` (4, 3, 2, 2, дальше 1); счётчик `+ шт`.
    fn give_programs(&mut self, sid: ShipId) -> Option<(usize, i32)> {
        let prizes = &self.rules.balance.prizes;
        let s = self.ships.get(&sid)?;
        let zs = self.stars.get(&s.star).map_or(0, |st| st.seed as u32);
        let n = self.day;
        let k = (1..=self.rules.balance.voyage.trials)
            .map(|k| {
                si(
                    0,
                    11,
                    zs.wrapping_mul(n / prizes.type_cycle).wrapping_add(k),
                ) as usize
            })
            .find(|p| (6..=11).contains(p))?;
        let progs: i32 = s.ai.programs[6..=11].iter().sum();
        let m = match self.ai.difficulty[7] {
            0 => prizes.easy,
            1 => prizes.normal,
            2 | 3 => prizes.hard,
            _ => 1.0,
        };
        let top = remap(
            f64::from(progs),
            prizes.low_stock,
            prizes.high_stock,
            m,
            1.0,
        )
        .round_ties_even() as i32;
        let count = si(
            1,
            top,
            (k as u32).wrapping_add(zs.wrapping_mul(n / prizes.amount_cycle)),
        );
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.programs[k] += count;
        }
        Some((k, count))
    }

    /// Модуль нужен игроку `s`: есть предмет (надетый, в трюме, корпус), на который модуль ставится, и в трюме
    /// нет такого же предмета-микромодуля.
    fn reward_module_needed(&self, s: &Ship, pos: usize) -> bool {
        let index = pos as i32 + 1;
        let in_cargo = s
            .gear
            .equipment
            .iter()
            .any(|i| i.kind == MODULE_ITEM && i.mm.is_some_and(|r| r.index == index));
        // «Только особый» игроку не нужен никогда.
        let special = (self.rules.shop.modules.get(pos)).is_some_and(|m| m.special);
        let slot = !special && (s.gear.equipment.iter()).any(|i| self.module_fitter(i)(pos));
        slot && !in_cargo
    }

    /// Модуль: попытки `k = 0…50` общего выбора микромодуля с опорой — планетой (модуль с расовым ограничением —
    /// только если владелец планеты в его списке), зерно `N div 77 + 17·k + id планеты`; стоп, если модуль нужен
    /// игроку (50-я — как есть). Предмет: вид 71, шаблон `м + 1`, вес 1, владелец 6 (церемония — владелец планеты),
    /// цена `ц = Десятки(Si[150, 200](id · 13 567 157) · remap(Т; 4 → 1, 8 → 3) · к_деньги(L7) + ц₀)`,
    /// `ц₀ = Десятки(100 · малые деньги(2) / (Priority + 20) · Sf(id · 1367; 0,5, 1,2))`.
    fn reward_module(
        &mut self,
        sid: ShipId,
        p: &Planet,
        place: Place,
    ) -> Option<(GearItem, usize)> {
        let prizes = &self.rules.balance.prizes;
        let t = f64::from(crate::shopdata::tech_level(self));
        let lo = match place {
            Place::Robot => remap(
                t,
                prizes.tech_low,
                prizes.tech_high,
                prizes.start_priority,
                prizes.battle_priority,
            ),
            _ => remap(
                t,
                prizes.tech_low,
                prizes.tech_high,
                prizes.start_priority,
                prizes.end_priority,
            ),
        }
        .round_ties_even() as i32;
        let hi = (lo + prizes.width).min(100);
        let owner = p.owner.clamp(0, 7) as u8;
        let s = self.ships.get(&sid)?;
        let mods = &self.rules.shop.modules;
        let n = self.day;
        let mut found = None;
        for k in 0..=prizes.tries {
            let seed = (n / prizes.choice_cycle)
                .wrapping_add(17 * k)
                .wrapping_add(p.id);
            let Some(pos) = crate::shopdata::pick_module_by_with(
                &self.rules.balance.stock,
                mods,
                seed,
                lo,
                hi,
                |m| m.base_fits(owner),
            ) else {
                continue;
            };
            found = Some(pos);
            if k == prizes.tries || self.reward_module_needed(s, pos) {
                break;
            }
        }
        let pos = found?;
        let it = self.module_item(pos, if place == Place::Ceremony { owner } else { 6 });
        Some((it, pos))
    }

    /// Предмет-микромодуль шаблона `pos`: вид 71, шаблон
    /// `pos + 1`, вес 1, состояние 100 %, владелец `owner`, цена `ц = Десятки(Si[150, 200](id · 13 567 157) · remap(Т;
    /// 4 → 1, 8 → 3) · к_деньги(L7) + ц₀)`, `ц₀ = Десятки(100 · малые деньги(2) / (Priority + 20) · Sf(id · 1367; 0,5,
    /// 1,2))`; номер — следующий номер предмета.
    pub(crate) fn module_item(&mut self, pos: usize, owner: u8) -> GearItem {
        let id = self.take_item_id();
        self.module_item_id(pos, owner, id)
    }

    /// Предмет-микромодуль шаблона `pos` с готовым номером `id` (цена — как у [`World::module_item`]).
    pub(crate) fn module_item_id(&self, pos: usize, owner: u8, id: u32) -> GearItem {
        let prizes = &self.rules.balance.prizes;
        let t = f64::from(crate::shopdata::tech_level(self));
        let m = self
            .rules
            .shop
            .modules
            .get(pos)
            .cloned()
            .unwrap_or_default();
        let small = self.galaxy_money(crate::money::Size::Small, 2) as f64;
        let c0 = tens(
            prizes.cost * small / f64::from(m.priority + prizes.offset)
                * crate::gov::sf(id.wrapping_mul(1367), prizes.price_min, prizes.price_max),
        );
        let km = self.rules.balance.difficulty.money(self.ai.difficulty[7]);
        let price = tens(
            f64::from(si(
                prizes.add_min,
                prizes.add_max,
                id.wrapping_mul(13_567_157),
            )) * remap(
                t,
                prizes.price_from,
                prizes.price_to,
                1.0,
                prizes.price_growth,
            ) * km
                + c0 as f64,
        );
        GearItem {
            id,
            kind: MODULE_ITEM,
            size: 1,
            owner,
            mm: Some(ModRef {
                index: pos as i32 + 1,
                hash: m.hash,
            }),
            condition: 100.0,
            price: price.clamp(0, i64::from(i32::MAX)) as i32,
            ..GearItem::default()
        }
    }

    /// Опыт церемонии: `Десятки(Si[250, м]((з + N) div 100) + ln(вклад · 0,2 + 1) · 1000)`.
    /// Опыт церемонии: `м = Round(remap(Т; 2 → 500, 7 → 1000))` с зажимом.
    fn ceremony_points(&self, p: &Planet, stake: i32) -> i64 {
        let prizes = &self.rules.balance.prizes;
        let t = f64::from(crate::shopdata::tech_level(self));
        let m = remap(
            t,
            prizes.point_start,
            prizes.point_end,
            prizes.points_low,
            prizes.points_high,
        )
        .round_ties_even() as i32;
        let z = (p.seed.wrapping_add(self.day as i32) / 100) as u32;
        tens(
            f64::from(si(prizes.points_base, m.max(prizes.points_base), z))
                + (f64::from(stake.max(0)) * prizes.stake_factor + 1.0).ln() * prizes.stake_scale,
        )
    }

    /// Церемония освобождения корабля `sid` на планете `planet`: ветвь, опыт,
    /// планета церемонии и вклад := 0. У игрока — текст: поздравление по прежней стороне звезды, строки награды,
    /// пустая строка и опыт зелёным; у NPC — `None`. Не планета церемонии корабля — `None`.
    pub fn ceremony(&mut self, sid: ShipId, planet: PlanetId) -> Option<String> {
        let s = self.ships.get(&sid)?;
        let (cp, stake) = s.ai.ceremony;
        if cp == 0 || cp != planet || s.planet != Some(planet) {
            return None;
        }
        let player = self.is_player_ship(s);
        let p = self.planets.get(&planet)?.clone();
        let mask = if player {
            [true; 4]
        } else {
            [true, true, false, false]
        };
        let award = self.extra_award(sid, planet, Place::Ceremony, mask);
        let points = self.ceremony_points(&p, stake);
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.exp += points;
            s.ai.free_exp += points;
            s.ai.ceremony = (0, 0);
        }
        if !player {
            return None;
        }
        let pirate = p.owner == crate::ai::view::OWNER_PIRATES;
        let mut lines = vec![self.congratulation(sid, &p)];
        lines.extend(award.map(|a| a.text).unwrap_or_default());
        lines.push(" ".into());
        let side = if pirate { "PirateClan" } else { "Normals" };
        let pts = self
            .reward_lang(&format!(
                "PlanetCongratulations.LiberationAward{side}.AddPoints"
            ))
            .replace("<Points>", &points.to_string());
        lines.push(format!("<color={GREEN}>{pts}</color>"));
        let star = self.star_name(p.star);
        Some(
            lines
                .join("\r\n")
                .replace("<Star>", &yellow(&star))
                .replace("<Planet>", &yellow(&p.name)),
        )
    }

    /// Поздравление церемонии: по стороне и прежней стороне звезды; у коалиции — по расе планеты, у пиратов —
    /// вариант по весам `Priority` (нет — 10), `Si[1, сумма](S · ((S + N) div 20))`, `S` — зерно корабля.
    fn congratulation(&self, sid: ShipId, p: &Planet) -> String {
        let (side, prev) = self
            .stars
            .get(&p.star)
            .map_or((0, 0), |st| (st.ai.control[0], st.ai.control[1]));
        let from = |x: u8, alt: &'static str| match x {
            crate::ai::view::SIDE_DOMINATORS => "Kling",
            _ => alt,
        };
        let me = self
            .ships
            .get(&sid)
            .map(|s| (s.name.clone(), s.seed as i32))
            .unwrap_or_default();
        let text = if side == crate::ai::view::SIDE_PIRATES {
            let pre = format!(
                "PlanetCongratulations.LiberationStarPirateClanFrom{}",
                from(prev, "Normals")
            );
            let count: i32 = self
                .reward_lang(&format!("{pre}.CongratulationsCount"))
                .trim()
                .parse()
                .unwrap_or(0);
            let w: Vec<i32> = (0..count)
                .map(|i| {
                    self.reward_lang(&format!("{pre}.{i}.Priority"))
                        .trim()
                        .parse()
                        .unwrap_or(10)
                })
                .collect();
            let sum: i32 = w.iter().sum();
            let s = me.1;
            let mut r = si(
                1,
                sum.max(1),
                s.wrapping_mul(s.wrapping_add(self.day as i32) / self.rules.balance.voyage.greeting)
                    as u32,
            );
            let mut pick = 0;
            for (i, x) in w.iter().enumerate() {
                if r <= *x {
                    pick = i;
                    break;
                }
                r -= x;
            }
            self.reward_lang(&format!("{pre}.{pick}.Text"))
        } else {
            let race = RACES
                .get(p.race.clamp(0, 4) as usize)
                .copied()
                .unwrap_or("People");
            self.reward_lang(&format!(
                "PlanetCongratulations.LiberationStarNormalsFrom{}.{race}Text",
                from(prev, "PirateClan")
            ))
        };
        text.replace("<Player>", &yellow(&me.0))
    }

    /// Ветви награды задания вида `kind` с номером `number`: вид 2 — «орден, программы, предмет»; иначе — слова
    /// строки `Quest.<блок>.<номер>.GovernmentAward` (нет ключа — ни одной).
    pub fn quest_award_mask(&self, kind: u8, number: u16) -> [bool; 4] {
        if kind == crate::planet_quest::PLANET_QUEST {
            return [true, true, true, false];
        }
        let block = crate::gov_kinds::quest_block(kind);
        award_mask(&self.reward_lang(&format!("Quest.{block}.{number}.GovernmentAward")))
    }

    /// Дополнительная награда сдачи задания `quest`: вид 2 — «орден, программы, предмет»; иначе — по
    /// словам строки `Quest.<блок>.<номер>.GovernmentAward` (нет ключа — награды нет). Строки текста — у игрока.
    pub(crate) fn quest_award(
        &mut self,
        sid: ShipId,
        planet: PlanetId,
        quest: &crate::gov::Quest,
    ) -> Vec<String> {
        let mask = self.quest_award_mask(quest.kind, quest.number);
        if !mask.iter().any(|x| *x) {
            return Vec::new();
        }
        self.extra_award(sid, planet, Place::Quest, mask)
            .map(|a| a.text)
            .unwrap_or_default()
    }

    /// Церемонии NPC в их суточном шаге: корабль ИИ звезды `star`, стоящий на планете своей церемонии, получает её
    /// молча — орден или программы, опыт.
    pub(crate) fn npc_ceremonies(&mut self, star: StarId) {
        let ids: Vec<(ShipId, PlanetId)> = self
            .ships
            .in_star(star)
            .filter(|s| !self.is_player_ship(s) && !s.human)
            .filter(|s| {
                matches!(
                    s.look.label,
                    LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE | LABEL_MILITARY
                )
            })
            .filter_map(|s| {
                let p = s.planet?;
                (s.ai.ceremony.0 == p).then_some((s.id, p))
            })
            .collect();
        for (sid, p) in ids {
            self.ceremony(sid, p);
        }
    }
}

/// Число бонуса в карточке модуля: `+N`, `−N`, `--` при нуле; бонусы акрина
/// (`bonExtraAkrinEff`, `bonExtraAkrinPenalty`) — в сотых, `+1.5`.
pub(crate) fn bonus_number(key: &str, v: i32) -> String {
    if v == 0 {
        return "--".to_string();
    }
    let sign = if v > 0 { "+" } else { "−" };
    if key.starts_with("bonExtraAkrin") {
        let (whole, rest) = (v.unsigned_abs() / 100, v.unsigned_abs() % 100);
        return match rest {
            0 => format!("{sign}{whole}"),
            _ => format!("{sign}{whole}.{rest}"),
        };
    }
    format!("{sign}{}", v.unsigned_abs())
}
