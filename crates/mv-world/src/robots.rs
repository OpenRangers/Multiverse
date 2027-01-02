//! Планетарные бои в партии: предложение боя
//! правительством, бой с Терроном, заказ скрипта `StartRobots`, итог боя в мир. Сам бой идёт у клиента владельца
//! отдельным процессом (модуль MatrixGame); сервер выдаёт задание ([`RobotCall`] → описание) и принимает итог
//! ([`World::robot_result`]). Пока бой идёт, сутки у всей партии стоят (сервер).
//!
//! Значения уровней отношения: война 5, плохо 20, норма 45, хорошо 70, отлично 90. Множители денег —
//! столбцы `к_арк` (поражение) и `к_деньги` (победа) таблицы уровней сложности по `L5`, опыт — `к_срок` по `L7`.
//!
//! Итог боя:
//! - сдача «в тюрьму» — отношение «война», текст и ответ «в тюрьму»: арест и тюремный квест — `prison.rs`;
//! - запись истории — id карты, поиск по id.

use crate::gov::{Line, Talk, floor_to, round, sf};
use crate::model::*;
use crate::money::Size;
use serde::{Deserialize, Serialize};

/// Карта `RobotsMap.<id>` — поля отбора.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RobotMap {
    /// Имя блока (`01` … `74`).
    pub id: String,
    /// Файл карты (`Desert1_3e.cmap`).
    pub map: String,
    pub planet_race: String,
    pub player_race: String,
    pub status: String,
    pub min_wins: i32,
    pub max_wins: i32,
    pub after_liberation: bool,
    pub no_reinforcements: bool,
    pub demo: bool,
    pub terron: bool,
    pub reiteration: i32,
}

impl RobotMap {
    /// Из полей блока (`Yes` / `No`, числа).
    pub fn from_fields(id: &str, f: &std::collections::BTreeMap<String, String>) -> Self {
        let s = |k: &str| f.get(k).cloned().unwrap_or_default();
        let n = |k: &str| f.get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        let yes = |k: &str| {
            f.get(k).is_some_and(|v| {
                let v = v.trim();
                !v.is_empty()
                    && v != "0"
                    && !v.eq_ignore_ascii_case("no")
                    && !v.eq_ignore_ascii_case("false")
            })
        };
        Self {
            id: id.to_string(),
            map: s("Map"),
            planet_race: s("PlanetRace"),
            player_race: s("PlayerRace"),
            status: s("PlayerStatus"),
            min_wins: n("MinWins"),
            max_wins: n("MaxWins"),
            after_liberation: yes("AfterLiberation"),
            no_reinforcements: yes("ReinforcementsDisabled"),
            demo: yes("Demo"),
            terron: yes("Terron"),
            reiteration: f
                .get("Reiteration")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(1),
        }
    }

    /// Номер блока — цифры имени (`07` → 7).
    pub fn number(&self) -> i32 {
        self.id
            .chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .unwrap_or(0)
    }
}

/// Запись истории боёв: карта, 6 показателей боя, итог (вид поддержки `П`; у отказа и Террона — 1), режим (код
/// итога; у отказа 0), день.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RobotRec {
    pub map: i32,
    pub stats: [i32; 6],
    pub result: i32,
    pub mode: i32,
    pub day: i32,
}

impl RobotRec {
    pub fn from_raw(r: [i32; 10]) -> Self {
        Self {
            map: r[0],
            stats: [r[1], r[2], r[3], r[4], r[5], r[6]],
            result: r[7],
            mode: r[8],
            day: r[9],
        }
    }
}

/// История планетарных боёв игрока: записи, побед в боях, день последнего боя, «отказ от всех боёв».
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RobotHistory {
    #[serde(default)]
    pub recs: Vec<RobotRec>,
    #[serde(default)]
    pub wins: i32,
    #[serde(default)]
    pub last_day: i32,
    #[serde(default)]
    pub reject_all: bool,
}

impl RobotHistory {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Откуда бой.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RobotEntry {
    /// Задание правительства планеты `planet`: карта — номер в [`Rules::robots`], вид поддержки 1…3.
    Gov {
        planet: PlanetId,
        map: usize,
        support: u8,
    },
    /// Стыковка к Террону `terron`.
    Terron { terron: ShipId, map: usize },
    /// Заказ скрипта `StartRobots(карта, начало, успех, провал, место [, три знака])`.
    Script {
        script: usize,
        /// Сколько скриптов было удалено, когда номер был верен ([`World::live_script`]).
        #[serde(default)]
        mark: usize,
        map: String,
        start: String,
        win: String,
        loss: String,
        place: String,
        digits: String,
    },
}

/// Заявка на планетарный бой: владелец (корабль игрока) и вход. Её забирает сервер.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RobotCall {
    pub owner: ShipId,
    pub entry: RobotEntry,
}

/// Описание боя для модуля: что клиент кладёт в задание.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RobotTask {
    /// Блок `RobotsMap` (у скрипта — пусто).
    pub map_id: String,
    /// Файл карты.
    pub map_file: String,
    /// Три знака впереди текста начала: значок расы 1…6, ключ сложности (`11` … `43`).
    pub race: u8,
    pub difficulty: u8,
    /// Тексты: ключи `Lang.dat` (`RobotsMap.<id>.RobotsStart` …) или, у скрипта, строки скрипта.
    pub start: String,
    pub win: String,
    pub loss: String,
    /// Подстановки `<Star>`, `<Planet>` (у Террона и скрипта — пусто).
    pub star: StarId,
    pub planet: Option<PlanetId>,
    /// Место: планета (с именем звезды), Террон (`Some(id)`) или строка скрипта.
    pub place_ship: Option<ShipId>,
    pub place: String,
}

/// Итог боя для ответа: деньги, опыт, реплика правительства после боя.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RobotOutcome {
    pub money: i64,
    pub exp: i64,
    /// Текст после боя: `RobotsMap.<id>.GovTextWin` / `GovTextLoss` (`<Money>`), у сдачи —
    /// `FormGov.PlanetBattle.GovAfterCancel` (ответы — [`crate::cmd::Command::RobotSurrender`]).
    pub line: Option<Line>,
    pub surrender: bool,
    /// У сдачи — зёрна вариантов ответов `PlayerAfterCancelPrison` и `PlayerGoToPrison`.
    pub answers: [u32; 2],
    /// Строки дополнительной награды победы.
    pub award: Vec<String>,
}

/// Константы вариантов текстов.
const C_BEFORE: i32 = 81_263;
const C_CANCEL: i32 = 124;
const C_CANCEL_PRISON: i32 = 123;
const C_PRISON: i32 = 81_263;
const C_GO_PRISON: i32 = 61_253;
/// Значения уровней отношения.
const REL_WAR: u8 = 5;
const REL_BAD: u8 = 20;

const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];

fn fits(rule: &str, what: &str) -> bool {
    let r = rule.trim();
    r.is_empty() || r.eq_ignore_ascii_case("Any") || r.contains(what)
}

impl World {
    /// Ступень сложности галактики: `Э` — сумма восьми уровней; границы 6, 14, 22, дальше через 8; не больше 9.
    pub fn difficulty_step(&self) -> u8 {
        let rates = &self.rules.balance.campaign;
        let sum = self.effective_level();
        if sum < rates.first_step {
            0
        } else {
            ((sum - rates.first_step) / rates.step + 1).min(9) as u8
        }
    }

    /// Вариант текста `Si((N div 10) · зерно планеты + c)`.
    fn robot_pick_line(&self, planet: PlanetId, key: &str, c: i32) -> Line {
        let seed = self.planets.get(&planet).map_or(0, |p| p.seed);
        let z = (self.day as i32 / self.rules.balance.campaign.line_period)
            .wrapping_mul(seed)
            .wrapping_add(c);
        Line {
            key: key.to_string(),
            pick: z as u32,
        }
    }

    /// Выбор карты боя правительства: номер в [`Rules::robots`] или `None`. Корабль `sid` должен
    /// стоять на планете `planet`.
    pub fn robot_map_for(&self, sid: ShipId, planet: PlanetId) -> Option<usize> {
        let rates = &self.rules.balance.campaign;
        let maps = &self.rules.robots;
        let s = self.ships.get(&sid)?;
        let p = self.planets.get(&planet)?;
        if maps.is_empty() || s.planet != Some(planet) {
            return None;
        }
        // Серии доминаторов: хотя бы одна не закрыта (дни завершения — поля 8…10 итогов).
        let closed = |i: usize| self.ai.boss_turns.get(i).copied().unwrap_or(0) != 0;
        if (8..=10).all(closed) {
            return None;
        }
        let h = &s.ai.robots;
        let n = self.day as i32;
        let big_h = h.recs.len() as i32;
        let m = maps.len() as f64;
        let pause = crate::econ::remap(
            f64::from(big_h - 1),
            0.0,
            m - 1.0,
            rates.pause_min,
            rates.pause_max,
        );
        if f64::from(h.last_day) > f64::from(n) - pause {
            return None;
        }
        let star = self.stars.get(&p.star)?;
        let planet_race = usize::try_from(p.race).ok().and_then(|r| RACES.get(r));
        let player_race = usize::try_from(s.race).ok().and_then(|r| RACES.get(r));
        let career = crate::gov::main_career(s);
        let mut best: Option<i32> = None;
        let mut cands: Vec<usize> = Vec::new();
        for (i, r) in maps.iter().enumerate() {
            let played = h.recs.iter().filter(|x| x.map == r.number()).count() as i32;
            let race_ok = |rule: &str, race: Option<&&str>| {
                let t = rule.trim();
                t.is_empty() || t.eq_ignore_ascii_case("Any") || race.is_some_and(|x| t.contains(x))
            };
            if !race_ok(&r.planet_race, planet_race)
                || !race_ok(&r.player_race, player_race)
                || !fits(&r.status, career)
            {
                continue;
            }
            if big_h == 0 {
                if r.min_wins != 0 || r.max_wins != 0 {
                    continue;
                }
            } else {
                if (r.min_wins != 0 && r.min_wins > big_h)
                    || (r.max_wins != 0 && r.max_wins < big_h)
                {
                    continue;
                }
                let ok = if r.after_liberation {
                    n - star.ai.rewards_day <= rates.liberated
                        && star.ai.rewards_day <= star.ai.seen_days[0]
                } else {
                    (rates.seen_min..=rates.seen_max).contains(&(n - star.ai.seen_days[0]))
                };
                if !ok {
                    continue;
                }
            }
            if played >= r.reiteration || r.terron || r.demo {
                continue;
            }
            match best {
                Some(b) if played > b => continue,
                Some(b) if played < b => cands.clear(),
                _ => {}
            }
            best = Some(played);
            cands.push(i);
        }
        if cands.is_empty() {
            return None;
        }
        let k = cands.len() as u32;
        Some(cands[(p.seed as u32 % k) as usize])
    }

    /// Предложение боя правительства, если оно есть: «отказ от всех боёв» — нет.
    pub(crate) fn robot_offer(&self, sid: ShipId, planet: PlanetId) -> Option<Talk> {
        let s = self.ships.get(&sid)?;
        if s.ai.robots.reject_all
            || s.order.kind == OrderKind::TakeOff
            || self.stars.get(&self.planets.get(&planet)?.star)?.ai.battle
        {
            return None;
        }
        let map = self.robot_map_for(sid, planet)?;
        let r = &self.rules.robots[map];
        let key = if r.no_reinforcements {
            "FormGov.PlanetBattle.GovBeforeBattleNoReinforcements"
        } else {
            "FormGov.PlanetBattle.GovBeforeBattle"
        };
        Some(Talk::Robot {
            map,
            id: r.id.clone(),
            before: self.robot_pick_line(planet, key, C_BEFORE),
            no_reinforcements: r.no_reinforcements,
        })
    }

    /// Запись истории игрока `sid`; победа — побед в боях +1 и `IRONMAN` +1.
    fn robot_record(
        &mut self,
        sid: ShipId,
        map: i32,
        stats: [i32; 6],
        result: i32,
        mode: i32,
        government: bool,
    ) {
        let day = self.day as i32;
        if let Some(s) = self.ships.get_mut(&sid) {
            let h = &mut s.ai.robots;
            h.recs.push(RobotRec {
                map,
                stats,
                result,
                mode,
                day,
            });
            if government {
                h.last_day = day;
            }
            if mode == 3 {
                h.wins += 1;
            }
        }
        if mode == 3 {
            self.ach_add(sid, "IRONMAN", 1);
        }
    }

    /// «Я берусь» с видом поддержки `support` 1…3: заявка на бой. Предложение пересчитывается.
    pub(crate) fn robot_take(
        &mut self,
        sid: ShipId,
        planet: PlanetId,
        support: u8,
    ) -> Result<(), crate::Reject> {
        let Some(Talk::Robot { map, .. }) = self.robot_offer(sid, planet) else {
            return Err(crate::Reject::NoQuest);
        };
        let no_help = self.rules.robots[map].no_reinforcements;
        if !(1..=3).contains(&support) || (support == 2 && no_help) {
            return Err(crate::Reject::NoQuest);
        }
        if self.robot_calls.iter().any(|c| c.owner == sid) {
            return Err(crate::Reject::NoQuest);
        }
        self.robot_calls.push(RobotCall {
            owner: sid,
            entry: RobotEntry::Gov {
                planet,
                map,
                support,
            },
        });
        Ok(())
    }

    /// Отказ от этого боя: запись «карта, нули, итог 1, режим 0», день последнего боя := N.
    pub(crate) fn robot_close(
        &mut self,
        sid: ShipId,
        planet: PlanetId,
    ) -> Result<Talk, crate::Reject> {
        let Some(Talk::Robot { map, .. }) = self.robot_offer(sid, planet) else {
            return Err(crate::Reject::NoQuest);
        };
        let n = self.rules.robots[map].number();
        self.robot_record(sid, n, [0; 6], 1, 0, true);
        Ok(Talk::Refuse(Line {
            key: "FormGov.GovAfterBattlePlanetQuestClose".into(),
            pick: 0,
        }))
    }

    /// Отказ от всех боёв, подтверждённый: признак := да.
    pub(crate) fn robot_reject_all(&mut self, sid: ShipId) -> Result<Talk, crate::Reject> {
        let s = self.ships.get_mut(&sid).ok_or(crate::Reject::NoPlayer)?;
        s.ai.robots.reject_all = true;
        Ok(Talk::Refuse(Line {
            key: "FormGov.I_PlanetBattleRejectAllConfirmAfterYes".into(),
            pick: 0,
        }))
    }

    /// Ответ после сдачи: «нормально» — текст `GovBeforeNormal`; «в тюрьму» — отношение «война», текст
    /// `GovBeforePrison` (у пиратской планеты — `…PirateClan`).
    pub(crate) fn robot_surrender(&mut self, sid: ShipId, planet: PlanetId, prison: bool) -> Talk {
        if !prison {
            return Talk::Refuse(self.robot_pick_line(
                planet,
                "FormGov.PlanetBattle.GovBeforeNormal",
                C_PRISON,
            ));
        }
        if let Some(r) = self.raw_relation(planet, sid) {
            *r = REL_WAR;
        }
        let pirate = self
            .planets
            .get(&planet)
            .is_some_and(|p| p.owner == crate::ai::view::OWNER_PIRATES);
        let key = if pirate {
            "FormGov.PlanetBattle.GovBeforePrisonPirateClan"
        } else {
            "FormGov.PlanetBattle.GovBeforePrison"
        };
        Talk::Refuse(self.robot_pick_line(planet, key, C_PRISON))
    }

    /// Ответ «в тюрьму» после сдачи: `FormGov.PlanetBattle.PlayerGoToPrison` (у пиратской
    /// планеты — `…PirateClan`), вариант — зерно `61 253`.
    pub(crate) fn robot_prison_answer(&self, planet: PlanetId) -> Line {
        let pirate = self
            .planets
            .get(&planet)
            .is_some_and(|p| p.owner == crate::ai::view::OWNER_PIRATES);
        let key = if pirate {
            "FormGov.PlanetBattle.PlayerGoToPrisonPirateClan"
        } else {
            "FormGov.PlanetBattle.PlayerGoToPrison"
        };
        self.robot_pick_line(planet, key, C_GO_PRISON)
    }

    /// Описание боя для клиента.
    pub fn robot_task(&self, call: &RobotCall) -> Option<RobotTask> {
        let s = self.ships.get(&call.owner)?;
        let step = self.difficulty_step().min(3) + 1;
        Some(match &call.entry {
            RobotEntry::Gov {
                planet,
                map,
                support,
            } => {
                let r = self.rules.robots.get(*map)?;
                let p = self.planets.get(planet)?;
                let key = |f: &str| format!("RobotsMap.{}.{f}", r.id);
                RobotTask {
                    map_id: r.id.clone(),
                    map_file: r.map.clone(),
                    race: (p.race.clamp(0, 4) + 1) as u8,
                    difficulty: step * 10 + support,
                    start: key("RobotsStart"),
                    win: key("RobotsWin"),
                    loss: key("RobotsLoss"),
                    star: p.star,
                    planet: Some(p.id),
                    place_ship: None,
                    place: String::new(),
                }
            }
            RobotEntry::Terron { terron, map } => {
                let r = self.rules.robots.get(*map)?;
                let key = |f: &str| format!("RobotsMap.{}.{f}", r.id);
                RobotTask {
                    map_id: r.id.clone(),
                    map_file: r.map.clone(),
                    race: 6,
                    difficulty: step * 10 + 1,
                    start: key("RobotsStart"),
                    win: key("RobotsWin"),
                    loss: key("RobotsLoss"),
                    star: s.star,
                    planet: None,
                    place_ship: Some(*terron),
                    place: String::new(),
                }
            }
            RobotEntry::Script {
                map,
                start,
                win,
                loss,
                place,
                digits,
                ..
            } => {
                let d: Vec<u8> = digits
                    .bytes()
                    .filter(u8::is_ascii_digit)
                    .map(|b| b - b'0')
                    .collect();
                let (race, dif) = if d.len() >= 3 {
                    (d[0], d[1] * 10 + d[2])
                } else {
                    (6, 21)
                };
                RobotTask {
                    map_id: String::new(),
                    map_file: map.clone(),
                    race,
                    difficulty: dif,
                    start: start.clone(),
                    win: win.clone(),
                    loss: loss.clone(),
                    star: s.star,
                    planet: None,
                    place_ship: None,
                    place: place.clone(),
                }
            }
        })
    }

    /// Бой не начался или кончился без исхода: окно закрыли, вышли в меню, модуль боя не запустился, хозяин не в сети. В
    /// игре после этого партии уже нет, у нас она идёт дальше. Заказ
    /// скрипта ждёт решения игрока ([`World::robot_held_by`]) с прежним `GRobotStatus` 1: снятая заявка останавливала
    /// сюжет навсегда. Корабль у Террона отчаливает: иначе он стоял бы там без приказа и без боя.
    pub fn robot_skip(&mut self, call: &RobotCall) {
        match &call.entry {
            RobotEntry::Gov { planet, map, .. } => {
                // При закрытии без итога можно повторить выбор в том же разговоре.
                if let Some(t @ Talk::Robot { map: now, .. }) =
                    self.robot_offer(call.owner, *planet)
                    && now == *map
                    && let Some(player) = self.players.values_mut().find(|p| p.ship == call.owner)
                    && player.talk.as_ref().is_none_or(|old| {
                        old.planet == *planet
                            && old.talk.is_none()
                            && old.greeting.is_none()
                            && old.prison.is_none()
                            && old.ceremony.is_none()
                            && old.handed.is_none()
                    })
                {
                    player.talk = Some(crate::gov::GovTalk {
                        planet: *planet,
                        talk: Some(t),
                        handed: None,
                        greeting: None,
                        ceremony: None,
                        prison: None,
                    });
                }
            }
            RobotEntry::Terron { terron, .. } => self.leave_terron(call.owner, *terron),
            RobotEntry::Script { script, mark, .. } => {
                let live = self.live_script(*script, *mark);
                // Один владелец может ждать исхода боёв нескольких разных скриптов.
                if live == usize::MAX {
                    return;
                }
                let mut held = call.clone();
                if let RobotEntry::Script { script, mark, .. } = &mut held.entry {
                    (*script, *mark) = (live, self.removed_scripts.len());
                }
                self.robot_held.push(held);
            }
        }
    }

    /// Корабль, стоящий у Террона, получает приказ «взлёт»; день высадки прежний — пристыковаться можно снова.
    fn leave_terron(&mut self, sid: ShipId, terron: ShipId) {
        if !(self.ships.get(&sid)).is_some_and(|s| s.docked == Some(terron)) {
            return;
        }
        let order = Order {
            kind: OrderKind::TakeOff,
            ..Order::none()
        };
        self.give_order(sid, order);
        let text = if self.terron_waits(terron) {
            "Бой с Терроном не состоялся: корабль отчаливает. Чтобы начать его снова, причальте к Террону ещё раз."
        } else {
            "Бой с Терроном уже закончил другой игрок: ваш корабль отчаливает."
        };
        self.robot_note(sid, text.into());
    }

    /// Террон `id` ждёт боя: цел и день высадки не 0.
    fn terron_waits(&self, id: ShipId) -> bool {
        self.terron_landable(id) && self.ships.get(&id).is_some_and(|t| !t.ai.to_destroy)
    }

    /// Пока заявка ждала очереди или ответов, Террона могли победить, а предложение правительства — измениться.
    pub fn robot_ready(&self, call: &RobotCall) -> bool {
        match call.entry {
            RobotEntry::Gov { planet, map, .. } => matches!(
                self.robot_offer(call.owner, planet),
                Some(Talk::Robot { map: now, .. }) if now == map
            ),
            RobotEntry::Terron { terron, .. } => {
                self.terron_waits(terron)
                    && self
                        .ships
                        .get(&call.owner)
                        .is_some_and(|s| s.docked == Some(terron))
            }
            RobotEntry::Script { .. } => true,
        }
    }

    pub(crate) fn robot_takeoff(&mut self, sid: ShipId) {
        self.robot_calls
            .retain(|c| c.owner != sid || !matches!(c.entry, RobotEntry::Gov { .. }));
    }

    /// Загрузка: корабль игрока у Террона без приказа и без заявки на бой — след боя без исхода.
    pub(crate) fn heal_terron_berth(&mut self) {
        let Some(t) = self.terron_id() else {
            return;
        };
        for sid in self.players.values().map(|p| p.ship).collect::<Vec<_>>() {
            let stuck = (self.ships.get(&sid))
                .is_some_and(|s| s.docked == Some(t) && s.order.kind == OrderKind::None);
            if stuck && !self.has_terron_call(sid, t) {
                self.leave_terron(sid, t);
            }
        }
    }

    /// Бой скрипта корабля `sid`, кончившийся без исхода: место боя — для вопроса игроку. Скрипта уже нет — заявка
    /// снимается.
    pub fn robot_held_by(&mut self, sid: ShipId) -> Option<&RobotCall> {
        self.robot_held.retain(|c| {
            !matches!(
                c.entry,
                RobotEntry::Script {
                    script: usize::MAX,
                    ..
                }
            )
        });
        self.robot_held.iter().find(|c| c.owner == sid)
    }

    /// Ответ игрока о таком бое: `again` — начать снова, нет — сдача (как код 4: `GRobotStatus` 3 и код суток скрипта).
    pub fn robot_held_answer(&mut self, sid: ShipId, again: bool) {
        let Some(i) = self.robot_held.iter().position(|c| c.owner == sid) else {
            return;
        };
        let call = self.robot_held.remove(i);
        if again {
            self.robot_calls.push(call);
        } else {
            self.robot_result(&call, 4, [0; 6]);
        }
    }

    /// Итог боя `code` со статистикой боя `stats` — в мир.
    /// Код 1 партию не закрывает (кооператив): как 0 — ничего.
    pub fn robot_result(&mut self, call: &RobotCall, code: i32, stats: [i32; 6]) -> RobotOutcome {
        self.robot_result_scaled(call, code, stats, 1)
    }

    /// Как [`World::robot_result`], но деньги и опыт победы и утешения боя правительства — × `k`; дополнительная награда предметами — без множителя.
    pub fn robot_result_scaled(
        &mut self,
        call: &RobotCall,
        code: i32,
        stats: [i32; 6],
        k: u32,
    ) -> RobotOutcome {
        if matches!(code, 2..=4) && !matches!(call.entry, RobotEntry::Script { .. }) {
            self.robot_restored(call.owner);
        }
        let out = match &call.entry {
            RobotEntry::Gov { .. } => self.robot_gov_result(call, code, stats, k),
            RobotEntry::Terron { terron, map } => {
                let n = self.rules.robots.get(*map).map_or(0, RobotMap::number);
                if matches!(code, 2..=4) {
                    self.robot_record(call.owner, n, stats, 1, code, false);
                    if code == 3 {
                        // Сначала взлёт, затем обычная очередь гибели в бою.
                        if let Some(t) = self.ships.get_mut(terron) {
                            t.ai.to_destroy = true;
                        }
                    } else if let Some(t) = self.ai.boss_turns.get_mut(2) {
                        *t = 0;
                    }
                    if self
                        .ships
                        .get(&call.owner)
                        .is_some_and(|s| s.docked == Some(*terron))
                    {
                        self.give_order(
                            call.owner,
                            Order {
                                kind: OrderKind::TakeOff,
                                ..Order::none()
                            },
                        );
                    }
                    self.after_terron.insert(call.owner);
                    if let Some(p) = self.players.values_mut().find(|p| p.ship == call.owner) {
                        p.ready = true;
                        p.one_day = true;
                        p.one_day_ready = false;
                    }
                    // Второго боя с этим Терроном нет ни после победы, ни после поражения: у прочих, кто к нему причалил,
                    // заявки снимаются, корабли отчаливают.
                    self.robot_calls.retain(|c| {
                        !matches!(c.entry, RobotEntry::Terron { terron: t, .. } if t == *terron)
                    });
                    for sid in self.players.values().map(|p| p.ship).collect::<Vec<_>>() {
                        if sid != call.owner {
                            self.leave_terron(sid, *terron);
                        }
                    }
                }
                RobotOutcome::default()
            }
            RobotEntry::Script { script, mark, .. } => {
                let script = self.live_script(*script, *mark);
                match code {
                    3 => self.set_script_status(script, "GRobotStatus", 2),
                    2 | 4 => self.set_script_status(script, "GRobotStatus", 3),
                    _ => {}
                }
                if matches!(code, 2..=4) && script != usize::MAX {
                    self.last_request = Some(script);
                    let old = self.script_speaker.replace(call.owner);
                    self.run_script_turn(script);
                    self.script_speaker = old;
                }
                RobotOutcome::default()
            }
        };
        self.settle_accounts();
        out
    }

    /// Личное сообщение игроку корабля `sid` о бое, который вёл не он: вид 0, как новость.
    pub fn robot_note(&mut self, sid: ShipId, text: String) {
        self.upsert_message(sid, "", 0, self.day as i32, text);
    }

    /// Мир возвращён из снимка после боя правительства или Террона: `OnSave`, снятие ждущих заявок скриптов, событие
    /// `SaveLoaded`, `OnLoad`; счётчики сохранений и загрузок не растут. Сам снимок не нужен: сутки партии на время боя
    /// стоят, — поэтому и `OnSave` исполняется здесь. Заявки снимаются только у игрока боя: у остальных партия шла без
    /// перерыва.
    fn robot_restored(&mut self, owner: ShipId) {
        self.scripts_on_save();
        self.drop_script_requests(owner);
        self.save_loaded_event();
        self.scripts_on_load();
    }

    /// Выплаты за победу для трёх ответов о поддержке.
    /// В предложении показываем возможные суммы до выбора ответа.
    fn robot_win_money(&self, s: &Ship, seed: i32) -> [i64; 3] {
        let rates = &self.rules.balance.campaign;
        let wealth = self.quest_wealth(s);
        let mut d = floor_to(
            (rates.wealth * wealth).max(self.galaxy_money(Size::Big, 2) as f64),
            10,
        );
        d = round(d as f64 * self.rules.balance.difficulty.money(self.ai.difficulty[5]));
        if s.gear.full_effect(23) {
            let z = (seed.wrapping_add(self.day as i32) / rates.bonus_period) as u32;
            d = round(sf(z, rates.bonus_min, rates.bonus_max) * d as f64);
        }
        let charm = f64::from(crate::ai::buy::skill_of(self, s, 4));
        d += round(d as f64 * charm * rates.money_charm);
        [rates.win_solo, rates.win_help, rates.win_full].map(|f| floor_to(d as f64 * f, 10))
    }

    pub fn robot_win_range(
        &self,
        player: PlayerId,
        planet: PlanetId,
        no_help: bool,
    ) -> Option<[i64; 2]> {
        let s = self.ships.get(&self.players.get(&player)?.ship)?;
        let [solo, help, full] = self.robot_win_money(s, self.planets.get(&planet)?.seed);
        let help = if no_help { solo } else { help };
        Some([solo.min(help).min(full), solo.max(help).max(full)])
    }

    /// Итог боя правительства.
    fn robot_gov_result(
        &mut self,
        call: &RobotCall,
        code: i32,
        stats: [i32; 6],
        k: u32,
    ) -> RobotOutcome {
        let RobotEntry::Gov {
            planet,
            map,
            support,
        } = call.entry
        else {
            return RobotOutcome::default();
        };
        let sid = call.owner;
        let scale = i64::from(k.max(1));
        let rates = self.rules.balance.campaign.clone();
        let Some(r) = self.rules.robots.get(map).cloned() else {
            return RobotOutcome::default();
        };
        let Some(s) = self.ships.get(&sid) else {
            return RobotOutcome::default();
        };
        let Some(p) = self.planets.get(&planet) else {
            return RobotOutcome::default();
        };
        let (seed, pirate) = (p.seed, p.owner == crate::ai::view::OWNER_PIRATES);
        let n = self.day as i32;

        let line = |key: String| Line { key, pick: 0 };
        let mut out = RobotOutcome::default();
        match code {
            2 => {
                let wealth = self.quest_wealth(s);
                let level = self.ai.difficulty[5];
                let money = |w: &World, size: Size| w.galaxy_money(size, 2) as f64;
                let mut d = floor_to(
                    (rates.wealth * wealth).min(
                        (rates.average_max * money(self, Size::Average))
                            .min(rates.huge_max * money(self, Size::Huge)),
                    ),
                    10,
                );
                d = round(d as f64 * self.rules.balance.difficulty.arcade(level));
                let f = match support {
                    1 => rates.loss_solo,
                    2 => rates.loss_help,
                    _ => rates.loss_full,
                };
                out.money = floor_to(d as f64 * f, 10) * scale;
                if let Some(rel) = self.raw_relation(planet, sid) {
                    *rel = rel.saturating_sub(rates.loss_relation);
                }
                out.line = Some(line(format!("RobotsMap.{}.GovTextLoss", r.id)));
                self.robot_record(sid, r.number(), stats, i32::from(support), 2, true);
            }
            3 => {
                let pay = self.robot_win_money(s, seed);
                out.money = scale
                    * pay[match support {
                        1 => 0,
                        2 => 1,
                        _ => 2,
                    }];
                // Опыт планетного квеста.
                let q = f64::from(
                    self.rules
                        .quests
                        .points
                        .get(usize::from(crate::planet_quest::PLANET_QUEST))
                        .copied()
                        .unwrap_or(300),
                );
                let t = f64::from(crate::shopdata::tech_level(self));
                let z = (seed.wrapping_add(n) / rates.exp_period).wrapping_add(7_372_123) as u32;
                let e = floor_to(
                    sf(z, rates.exp_min, rates.exp_max)
                        * crate::econ::remap(
                            t,
                            rates.tech_low,
                            rates.tech_high,
                            q,
                            rates.tech_bonus * q,
                        )
                        / self.rules.balance.difficulty.term(self.ai.difficulty[7]),
                    10,
                );
                out.exp = scale
                    * match support {
                        1 => e * rates.exp_solo,
                        2 => round(e as f64 * rates.exp_help),
                        _ => round(e as f64 * rates.exp_full),
                    };
                // Отношение планеты: прибавка `max(0, 70 − отношение)` с обаянием (`+ Round(обаяние · прибавка · 0,2)`),
                // потолок 100.
                let charm = f64::from(crate::ai::buy::skill_of(self, s, 4));
                if let Some(rel) = self.raw_relation(planet, sid) {
                    let add = (rates.win_relation - i32::from(*rel)).max(0);
                    let add = add + round(charm * f64::from(add) * rates.relation_charm) as i32;
                    *rel = (i32::from(*rel) + add).min(100) as u8;
                }
                if pirate {
                    self.reward_pirate_relations(sid);
                }
                out.line = Some(line(format!("RobotsMap.{}.GovTextWin", r.id)));
                // Дополнительная награда победы — все четыре ветви.
                out.award = self
                    .extra_award(sid, planet, crate::rewards::Place::Robot, [true; 4])
                    .map(|a| a.text)
                    .unwrap_or_default();
                self.galaxy_event(
                    "PlayerFinishesPlanetaryBattle",
                    vec![r.number(), out.money as i32, out.exp as i32],
                    Vec::new(),
                );
                self.robot_record(sid, r.number(), stats, i32::from(support), 3, true);
            }
            4 => {
                if let Some(rel) = self.raw_relation(planet, sid) {
                    *rel = REL_BAD;
                }
                out.line = Some(self.robot_pick_line(
                    planet,
                    "FormGov.PlanetBattle.GovAfterCancel",
                    C_CANCEL,
                ));
                out.surrender = true;
                out.answers = [
                    self.robot_pick_line(planet, "", C_CANCEL_PRISON).pick,
                    self.robot_pick_line(planet, "", C_GO_PRISON).pick,
                ];
                self.robot_record(sid, r.number(), stats, i32::from(support), 4, true);
            }
            _ => return out,
        }
        if let Some(p) = self
            .ships
            .get(&sid)
            .and_then(|s| s.player)
            .and_then(|p| self.players.get_mut(&p))
        {
            p.surrender_on = out.surrender.then_some(planet);
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.money = (i64::from(s.ai.money) + out.money).clamp(0, i64::from(u32::MAX)) as u32;
            s.ai.exp += out.exp;
            s.ai.free_exp += out.exp;
        }
        out
    }

    fn has_terron_call(&self, sid: ShipId, terron: ShipId) -> bool {
        self.robot_calls.iter().any(|c| {
            c.owner == sid && matches!(c.entry, RobotEntry::Terron { terron: t, .. } if t == terron)
        })
    }

    /// Корабль игрока пристыковался к Террону: заявка на бой; карты `Terron` нет — боя нет.
    pub(crate) fn robot_terron(&mut self, sid: ShipId, terron: ShipId) {
        let Some(map) = self.rules.robots.iter().position(|r| r.terron) else {
            self.leave_terron(sid, terron);
            return;
        };
        if self.has_terron_call(sid, terron) {
            return;
        }
        self.robot_calls.push(RobotCall {
            owner: sid,
            entry: RobotEntry::Terron { terron, map },
        });
    }

    /// Террон — третий босс (`AiWorld::bosses`).
    pub fn terron_id(&self) -> Option<ShipId> {
        self.ai
            .bosses
            .get(2)
            .copied()
            .filter(|id| *id != 0 && self.ships.contains_key(id))
    }

    /// Террон с днём высадки ≠ 0 (`boss_turns[2]`, ставит `TerronLandingLock`): к нему стыкуются.
    pub fn terron_landable(&self, id: ShipId) -> bool {
        self.terron_id() == Some(id) && self.ai.boss_turns.get(2).copied().unwrap_or(0) != 0
    }

    /// Щелчок по кораблю `id` стыкует: станция или Террон с днём высадки; иначе — как по
    /// обычному кораблю (цель, преследование).
    pub fn dockable(&self, id: ShipId) -> bool {
        self.ships.get(&id).is_some_and(|s| s.is_station()) || self.terron_landable(id)
    }
}
